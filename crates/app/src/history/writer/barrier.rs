//! A resumable, acknowledged barrier in the existing history writer's I/O order.

use super::{enqueue_checked, subscribe, Change, Source, IO_ORDER, STATE};
use crate::history::{database, BookPos, BOOKS, LAST, META};
use tokio::sync::Semaphore;

static BARRIER: Semaphore = Semaphore::const_new(1);

/// The exact supported reader position, captured from its current source.
#[derive(Clone, Debug, PartialEq)]
pub enum Locator {
    /// A fixed-layout or reflow page, with existing reflow restoration data if available.
    Page {
        page: u32,
        anchor: Option<String>,
        signature: Option<String>,
    },
    /// A finite scroll position in the existing scroll mode.
    Scroll(f64),
}

/// A captured source and position that must be acknowledged on disk.
pub struct Position {
    pub path: String,
    pub source: Source,
    pub locator: Locator,
}

/// Bounded failure categories without book paths or raw database errors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// Another checkpoint proof still owns the verification worker.
    Busy,
    /// The position or source was not valid for this writer.
    Rejected,
    /// The writer changed after the captured boundary.
    Changed,
    /// A preceding accepted update was not acknowledged.
    Uncommitted,
    /// The durable database or position could not be read back.
    Storage,
    /// A worker or completion channel is unavailable.
    Worker,
}

/// The writer generation at its successfully checked durable boundary.
#[derive(Clone, Copy)]
pub struct Receipt(u64);

impl Receipt {
    /// Check that no other mutation entered the writer after the acknowledged proof.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn current(self) -> bool {
        STATE.lock().is_ok_and(|state| {
            !state.closing && state.sequence == self.0 && state.unconfirmed_removals.is_empty()
        })
    }
}

/// Capture the requested position in the normal writer and wait for actual durable results.
/// Neither a stopped worker nor the accepted overlay is evidence of a commit.
///
/// # Errors
/// Refuses concurrent checkpoints, refused/changed sources or unreadable/uncommitted storage.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub async fn acknowledge(position: Option<Position>) -> Result<Receipt, Error> {
    let permit = BARRIER.try_acquire().map_err(|_| Error::Busy)?;
    let mut status = subscribe();
    let sequence = if let Some(position) = &position {
        let change = position.locator.change()?;
        enqueue_checked(&position.path, position.source, &change).ok_or(Error::Rejected)?
    } else {
        let state = STATE.lock().map_err(|_| Error::Worker)?;
        if state.closing {
            return Err(Error::Rejected);
        }
        state.sequence
    };
    loop {
        if !status.borrow_and_update().running {
            break;
        }
        status.changed().await.map_err(|_| Error::Worker)?;
    }
    tokio::task::spawn_blocking(move || {
        // If the caller times out, the slot follows the still-owned I/O readback.
        let _permit = permit;
        verify(sequence, position.as_ref())
    })
    .await
    .map_err(|_| Error::Worker)?
}

fn verify(sequence: u64, position: Option<&Position>) -> Result<Receipt, Error> {
    let _order = IO_ORDER.lock().map_err(|_| Error::Worker)?;
    let expected_last = {
        let state = STATE.lock().map_err(|_| Error::Worker)?;
        if state.closing || state.sequence != sequence {
            return Err(Error::Changed);
        }
        if !state.pending.is_empty()
            || !state.accepted.is_empty()
            || !state.unconfirmed_removals.is_empty()
            || state
                .last
                .as_ref()
                .is_some_and(|(sequence, _)| *sequence > state.last_committed)
        {
            return Err(Error::Uncommitted);
        }
        state.last.as_ref().map(|(_, path)| path.clone())
    };
    let read = database()
        .map_err(|_| Error::Storage)?
        .begin_read()
        .map_err(|_| Error::Storage)?;
    let last = match read.open_table(META) {
        Ok(table) => {
            let value = table.get(LAST).map_err(|_| Error::Storage)?;
            value.map(|path| path.value().to_owned())
        }
        Err(redb::TableError::TableDoesNotExist(_)) => None,
        Err(_) => return Err(Error::Storage),
    };
    if expected_last
        .as_ref()
        .is_some_and(|path| last.as_ref() != Some(path))
        || position.is_some_and(|position| last.as_ref() != Some(&position.path))
    {
        return Err(Error::Uncommitted);
    }
    if let Some(path) = last.as_deref() {
        {
            let state = STATE.lock().map_err(|_| Error::Worker)?;
            if state.forgotten.contains(path)
                || super::deletion::matches_removed(&state.removed_calibre, path)
            {
                return Err(Error::Uncommitted);
            }
        }
        let table = read.open_table(BOOKS).map_err(|_| Error::Storage)?;
        let found = table
            .get(path)
            .map_err(|_| Error::Storage)?
            .ok_or(Error::Storage)?;
        let actual: BookPos = serde_json::from_str(found.value()).map_err(|_| Error::Storage)?;
        if position.is_some_and(|position| !position.locator.matches(&actual)) {
            return Err(Error::Uncommitted);
        }
    }
    let receipt = Receipt(sequence);
    if receipt.current() {
        Ok(receipt)
    } else {
        Err(Error::Changed)
    }
}

impl Locator {
    fn change(&self) -> Result<Change, Error> {
        let (position, anchor) = match self {
            Self::Page {
                page,
                anchor,
                signature,
            } if *page > 0 => {
                let version = signature
                    .as_ref()
                    .map(|_| ebook_engine::linebreak::LAYOUT_VERSION);
                (
                    BookPos {
                        page: Some(*page),
                        text_anchor: anchor.clone(),
                        layout_version: version,
                        layout_sig: signature.clone(),
                        ..BookPos::default()
                    },
                    signature.is_some(),
                )
            }
            Self::Scroll(value) if value.is_finite() && *value >= 0.0 => (
                BookPos {
                    scroll: Some(*value),
                    ..BookPos::default()
                },
                false,
            ),
            _ => return Err(Error::Rejected),
        };
        Ok(Change {
            position,
            anchor,
            checked: true,
            ..Change::default()
        })
    }

    fn matches(&self, actual: &BookPos) -> bool {
        match self {
            Self::Page {
                page,
                anchor,
                signature,
            } => {
                actual.page == Some(*page)
                    && signature.as_ref().is_none_or(|value| {
                        actual.layout_sig.as_ref() == Some(value)
                            && &actual.text_anchor == anchor
                            && actual.layout_version
                                == Some(ebook_engine::linebreak::LAYOUT_VERSION)
                    })
            }
            Self::Scroll(value) => actual
                .scroll
                .is_some_and(|actual| actual.to_bits() == value.to_bits()),
        }
    }
}

//! Addressed Calibre navigation in library.redb; never physical `folder_pos` rows.

use crate::{
    library::backend::calibre::{
        categories::Cursor, error::Error, source::Source, tags::tree::Path,
    },
    settings::LibrarySort,
};
use dioxus::core::{spawn_forever, Task};
use dioxus::prelude::*;
use redb::{ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

const TABLE: TableDefinition<&str, &str> = TableDefinition::new("calibre_browse");
static COMMIT: GlobalSignal<Option<Task>> = Signal::global(|| None);
static FAILURE: GlobalSignal<Option<(String, Error)>> = Signal::global(|| None);

/// One concrete source-owned browse choice; query text and credentials are excluded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Choice {
    /// An ordinary server category, subcategory or exact value.
    Category(Cursor),
    /// Existing source-qualified dotted-tag cursor.
    Tags(String),
    /// Existing global opened-book shelf.
    Read,
}

impl Default for Choice {
    fn default() -> Self {
        Self::Tags(String::new())
    }
}

impl Choice {
    /// Adopt a legacy mode only for a pre-existing source without a new record.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn legacy(source: &Source, mode: LibrarySort, folder: &str) -> Self {
        match mode {
            LibrarySort::Author => Self::Category(Cursor::root(
                super::super::backend::calibre::categories::Kind::Authors,
            )),
            LibrarySort::Recent => Self::Read,
            LibrarySort::Title => Self::default(),
            LibrarySort::Folders => Path::decode(folder, source)
                .and_then(|path| path.encode(source))
                .map_or_else(|_| Self::default(), Self::Tags),
        }
    }

    /// Validate disk/UI navigation only against the canonical source owning it.
    ///
    /// # Errors
    /// Rejects malformed or foreign category and tag cursors.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn validate(&self, source: &Source) -> Result<(), Error> {
        match self {
            Self::Category(cursor) => cursor.validate(source),
            Self::Tags(value) => Path::decode(value, source).map(|_| ()),
            Self::Read => Ok(()),
        }
    }
}

/// Read only one URI's navigation on a blocking worker, distinguishing absence from failure.
///
/// # Errors
/// Reports invalid source, unavailable database or corrupt stored navigation.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn load(uri: &str) -> Result<Option<Choice>, Error> {
    let source = Source::parse(uri)?;
    let db = super::super::database().map_err(|_| Error::Storage)?;
    let read = db.begin_read().map_err(|_| Error::Storage)?;
    let table = match read.open_table(TABLE) {
        Ok(table) => table,
        Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
        Err(_) => return Err(Error::Storage),
    };
    let stored = table.get(uri).map_err(|_| Error::Storage)?;
    stored
        .map(|value| {
            if value.value().len() > 131_072 {
                return Err(Error::Navigation);
            }
            let choice: Choice =
                serde_json::from_str(value.value()).map_err(|_| Error::Navigation)?;
            choice.validate(&source).map_err(|_| Error::Navigation)?;
            Ok(choice)
        })
        .transpose()
}

/// Commit one validated URI-owned choice on a blocking worker; no shared sorting is changed.
///
/// # Errors
/// Reports invalid/oversized input or an unavailable/failed database transaction.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn save(uri: &str, choice: &Choice) -> Result<(), Error> {
    let source = Source::parse(uri)?;
    choice.validate(&source)?;
    let value = serde_json::to_string(choice).map_err(|_| Error::Storage)?;
    if value.len() > 131_072 {
        return Err(Error::Storage);
    }
    let write = super::super::database()
        .map_err(|_| Error::Storage)?
        .begin_write()
        .map_err(|_| Error::Storage)?;
    {
        let mut table = write.open_table(TABLE).map_err(|_| Error::Storage)?;
        table
            .insert(uri, value.as_str())
            .map_err(|_| Error::Storage)?;
    }
    write.commit().map_err(|_| Error::Storage)
}

/// Give newly added sources a Tags default without overwriting re-added source state.
///
/// # Errors
/// Reports the same addressed load/save failures before source configuration is changed.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn initialize(uri: &str) -> Result<(), Error> {
    match restore(uri, &Choice::default()) {
        // Preserve the unreadable row for explicit UI recovery; navigation is not source authority.
        Err(Error::Navigation) => Ok(()),
        result => result.map(|_| ()),
    }
}

/// Atomically adopt a default only when this URI has no existing navigation row.
/// A delayed initial read cannot overwrite a newer acknowledged user choice.
///
/// # Errors
/// Reports invalid defaults, corrupt stored choices and failed database transactions.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn restore(uri: &str, default: &Choice) -> Result<Choice, Error> {
    if let Some(existing) = load(uri)? {
        return Ok(existing);
    }
    let source = Source::parse(uri)?;
    default.validate(&source)?;
    let write = super::super::database()
        .map_err(|_| Error::Storage)?
        .begin_write()
        .map_err(|_| Error::Storage)?;
    let choice = {
        let mut table = write.open_table(TABLE).map_err(|_| Error::Storage)?;
        let existing = table
            .get(uri)
            .map_err(|_| Error::Storage)?
            .map(|value| value.value().to_owned());
        if let Some(existing) = existing {
            if existing.len() > 131_072 {
                return Err(Error::Navigation);
            }
            let choice: Choice = serde_json::from_str(&existing).map_err(|_| Error::Navigation)?;
            choice.validate(&source).map_err(|_| Error::Navigation)?;
            choice
        } else {
            let value = serde_json::to_string(default).map_err(|_| Error::Storage)?;
            if value.len() > 131_072 {
                return Err(Error::Storage);
            }
            table
                .insert(uri, value.as_str())
                .map_err(|_| Error::Storage)?;
            default.clone()
        }
    };
    write.commit().map_err(|_| Error::Storage)?;
    Ok(choice)
}

/// A root-owned navigation commit serializes writes even across panel unmounts.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn committing() -> bool {
    COMMIT.read().is_some()
}

/// Retain an addressed storage error even if the initiating panel was dismissed.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn last_error(uri: &str) -> Option<Error> {
    FAILURE
        .read()
        .as_ref()
        .filter(|(source, _)| source == uri)
        .map(|(_, error)| *error)
}

/// Acknowledge only this source's notice before explicitly retrying storage.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn retry_notice(uri: &str) {
    if FAILURE
        .peek()
        .as_ref()
        .is_some_and(|(source, _)| source == uri)
    {
        *FAILURE.write() = None;
    }
}

/// Commit an addressed navigation action independently of its UI waiter.
///
/// # Errors
/// Rejects overlapping commits; the receiver reports the actual worker/database result.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn persist(uri: String, choice: Choice) -> Result<oneshot::Receiver<Result<(), Error>>, Error> {
    if committing() {
        return Err(Error::Busy);
    }
    choice.validate(&Source::parse(&uri)?)?;
    *FAILURE.write() = None;
    let (send, receive) = oneshot::channel();
    let captured = uri.clone(); // The result notice retains only the addressed storage owner.
    let task = spawn_forever(async move {
        let result = tokio::task::spawn_blocking(move || save(&uri, &choice))
            .await
            .map_err(|_| Error::Storage)
            .and_then(|result| result);
        *COMMIT.write() = None;
        *FAILURE.write() = result.as_ref().err().map(|error| (captured, *error));
        if send.send(result).is_err() {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::debug!("Calibre navigation settled without a mounted waiter");
        }
    });
    *COMMIT.write() = Some(task);
    Ok(receive)
}

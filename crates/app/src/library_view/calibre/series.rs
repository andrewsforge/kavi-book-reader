//! Mount-owned nested series navigation, separate from remote category selection.

use dioxus::prelude::*;
use sha2::{Digest, Sha256};

/// A local drawer selection whose owner includes source, account epoch and author.
#[derive(Clone, PartialEq, Eq)]
pub struct Choice {
    owner: String,
    /// Validated source-qualified series route, never reconstructed from its name.
    pub key: String,
    /// Captured label survives a search that temporarily removes all matching books.
    pub name: String,
}

/// One mounted Calibre view's bounded local state; no network or persistence task.
#[derive(Clone, Copy, PartialEq)]
pub struct Navigation {
    owner: Memo<String>,
    blocked: Memo<bool>,
    choice: Signal<Option<Choice>>,
}

/// Provide nested navigation to author shelves and their enclosing breadcrumbs.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install(owner: Memo<String>, blocked: Memo<bool>) -> Navigation {
    let choice = use_signal(|| None);
    let navigation = Navigation {
        owner,
        blocked,
        choice,
    };
    use_context_provider(|| navigation);
    navigation
}

impl Navigation {
    /// Return no stale author label during a source/account/category transition.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn current(self) -> Option<Choice> {
        self.choice
            .read()
            .as_ref()
            .filter(|choice| choice.owner == (self.owner)())
            .cloned() // One bounded navigation value, never a book list or metadata payload.
    }

    /// Respect the enclosing navigation's write/access barrier.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn blocked(self) -> bool {
        (self.blocked)()
    }

    /// Open only a drawer from the currently accepted author's projection.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn open(mut self, key: &str, name: &str) {
        if self.blocked() {
            return;
        }
        self.choice.set(Some(Choice {
            owner: (self.owner)(),
            key: key.to_owned(),
            name: name.to_owned(),
        }));
    }

    /// Leave a local drawer without changing the acknowledged category cursor.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn close(mut self) {
        self.choice.set(None);
    }

    /// Isolate session scroll positions without putting category URLs in the key.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn position(self) -> String {
        self.current().map_or_else(String::new, |choice| {
            format!("{:x}", Sha256::digest(choice.key.as_bytes()))
        })
    }
}

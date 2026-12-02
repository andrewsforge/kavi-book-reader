//! Addressed PDF viewing preferences in the shared history database.

use redb::{TableDefinition, WriteTransaction};
use serde::{Deserialize, Serialize};

pub(super) const TABLE: TableDefinition<&str, &str> = TableDefinition::new("book_pdf_views");

/// The base fit policy, independent of manual zoom and book backdrops.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Display the complete source page, including its paper margins.
    #[default]
    FullPage,
    /// Fit conservatively detected visible content without stretching it.
    FitContent,
}

impl Mode {
    /// Stable bridge token; never a localized UI label.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::FullPage => "full",
            Self::FitContent => "content",
        }
    }
}

/// Load the exact book's accepted or persisted viewing mode.
///
/// # Errors
/// Reports unavailable storage, poisoned state or malformed saved metadata.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn load(path: &str) -> Result<Mode, String> {
    super::writer::pdf_view(path)
}

pub(super) fn disk_load(path: &str) -> Result<Mode, String> {
    let read = super::database()?.begin_read().map_err(|e| e.to_string())?;
    let table = match read.open_table(TABLE) {
        Ok(table) => table,
        Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Mode::default()),
        Err(error) => return Err(error.to_string()),
    };
    let value = table.get(path).map_err(|e| e.to_string())?;
    value.map_or_else(
        || Ok(Mode::default()),
        |value| serde_json::from_str(value.value()).map_err(|e| e.to_string()),
    )
}

pub(super) fn write(tx: &WriteTransaction, path: &str, mode: Mode) -> Result<(), String> {
    let mut table = tx.open_table(TABLE).map_err(|e| e.to_string())?;
    if mode == Mode::FullPage {
        table.remove(path).map_err(|e| e.to_string())?;
    } else {
        let json = serde_json::to_string(&mode).map_err(|e| e.to_string())?;
        table
            .insert(path, json.as_str())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(super) fn forget(tx: &WriteTransaction, path: &str) -> Result<(), String> {
    tx.open_table(TABLE)
        .map_err(|e| e.to_string())?
        .remove(path)
        .map_err(|e| e.to_string())?;
    Ok(())
}

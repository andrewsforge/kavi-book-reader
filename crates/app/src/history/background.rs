//! Addressed book appearance metadata; retain the legacy table and paper fields.

pub mod reading;

use redb::{TableDefinition, WriteTransaction};
use serde::{Deserialize, Serialize};

use crate::settings::Settings;

pub(super) const TABLE: TableDefinition<&str, &str> = TableDefinition::new("book_backgrounds");

/// A failed addressed backdrop lookup; storage details remain outside the UI.
#[derive(Debug)]
pub struct Error(String);

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// An explicit image decision, distinct from an absent inherited override.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Image {
    /// Do not display an image, even if a global image is selected later.
    None,
    /// A stored built-in/gallery identifier, never book bytes or credentials.
    Selected(String),
}

/// Only explicitly edited fields override the current global backdrop.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overrides {
    /// Optional reading fields extend old backdrop-only records without a migration.
    #[serde(default, flatten)]
    pub reading: reading::Reading,
    /// Override the global plain-paper color when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Override the dark-mode plain-paper color when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark_color: Option<String>,
    /// Override the global image choice, including explicit absence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<Image>,
    /// Override the global light/dark content presentation when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<bool>,
}

impl Overrides {
    /// Apply edited book fields only, leaving device preferences unchanged.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn apply(&self, settings: &mut Settings) {
        self.reading.apply(settings);
        if let Some(color) = &self.color {
            settings.bg_color.clone_from(color);
        }
        if let Some(color) = &self.dark_color {
            settings.bg_color_dark.clone_from(color);
        }
        if let Some(image) = &self.image {
            settings.bg_image = match image {
                Image::None => None,
                Image::Selected(path) => Some(path.clone()),
            };
        }
        if let Some(dark) = self.dark {
            settings.content_dark = dark;
        }
    }

    /// Whether all backdrop fields follow their current global defaults.
    #[must_use]
    pub(crate) const fn inherited(&self) -> bool {
        self.color.is_none()
            && self.dark_color.is_none()
            && self.image.is_none()
            && self.dark.is_none()
            && self.reading.inherited()
    }
}

/// Load one book, including accepted writes that have not reached disk yet.
///
/// # Errors
/// Reports unavailable storage, poisoned writer state or malformed metadata.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn load(path: &str) -> Result<Overrides, Error> {
    super::writer::background(path).map_err(Error)
}

pub(super) fn disk_load(path: &str) -> Result<Overrides, String> {
    let read = super::database()?.begin_read().map_err(|e| e.to_string())?;
    let table = match read.open_table(TABLE) {
        Ok(table) => table,
        Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Overrides::default()),
        Err(error) => return Err(error.to_string()),
    };
    let value = table.get(path).map_err(|e| e.to_string())?;
    value.map_or_else(
        || Ok(Overrides::default()),
        |value| serde_json::from_str(value.value()).map_err(|e| e.to_string()),
    )
}

pub(super) fn write(
    transaction: &WriteTransaction,
    path: &str,
    overrides: &Overrides,
) -> Result<(), String> {
    let mut table = transaction.open_table(TABLE).map_err(|e| e.to_string())?;
    if overrides.inherited() {
        table.remove(path).map_err(|e| e.to_string())?;
    } else {
        let json = serde_json::to_string(overrides).map_err(|e| e.to_string())?;
        table
            .insert(path, json.as_str())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(super) fn forget(transaction: &WriteTransaction, path: &str) -> Result<(), String> {
    transaction
        .open_table(TABLE)
        .map_err(|e| e.to_string())?
        .remove(path)
        .map_err(|e| e.to_string())?;
    Ok(())
}

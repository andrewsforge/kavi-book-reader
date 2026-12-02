//! Small durable deletion receipts in history.redb, never a replayable mutation queue.

use crate::library::backend::calibre::{deletion::Target, identity::Locator};
use redb::{ReadableTable, ReadableTableMetadata, TableDefinition, WriteTransaction};
use serde::{Deserialize, Serialize};

const TABLE: TableDefinition<&str, &str> = TableDefinition::new("calibre_deletions");
const MAX_PENDING: usize = 64;

/// Durable evidence, not a source permission or an instruction to resend POST.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    /// Intent persisted; the request may or may not have reached the server.
    Unknown,
    /// A validated success response was received; only local cleanup remains.
    Confirmed,
}

/// One bounded captured book and operation identity; no credentials or book payload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    /// Canonical UUID-backed logical key shared by every representation.
    pub logical: String,
    /// Numeric route captured by the confirmed user operation.
    pub routing_id: u64,
    /// App-owned attempt identity; used only to reject stale local completions.
    pub attempt: u64,
    /// Display-only confirmation title retained through offline cleanup.
    pub title: String,
    /// Evidence phase; never infer Confirmed from missing remote metadata.
    pub phase: Phase,
}

impl Receipt {
    /// Create a receipt from a validated target before sending its prepared command.
    ///
    /// # Errors
    /// Rejects an invalid logical identity or oversized display metadata.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn new(target: &Target, attempt: u64) -> Result<Self, String> {
        let record = target.record();
        let value = Self {
            logical: record.identity.locator().to_owned(),
            routing_id: record.id,
            attempt,
            title: record.card.title.clone(),
            phase: Phase::Unknown,
        };
        value.validate()?;
        Ok(value)
    }

    fn validate(&self) -> Result<(), String> {
        let key =
            Locator::parse(&self.logical).map_err(|_| "Invalid deletion identity".to_owned())?;
        if key.uuid.is_none()
            || key.format.is_some()
            || self.routing_id == 0
            || self.title.len() > 16_384
        {
            return Err("Invalid deletion receipt".to_owned());
        }
        Ok(())
    }
}

/// Read bounded pending recovery before Calibre history or a last-book restore is published.
/// Run on a blocking worker; this never reads credentials or sends requests.
///
/// # Errors
/// Fails closed on unavailable storage, malformed receipts or excessive pending operations.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn pending() -> Result<Vec<Receipt>, String> {
    let read = super::super::database()?
        .begin_read()
        .map_err(|e| e.to_string())?;
    let table = match read.open_table(TABLE) {
        Ok(value) => value,
        Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    let mut output = Vec::new();
    for row in table.iter().map_err(|e| e.to_string())? {
        let (key, value) = row.map_err(|e| e.to_string())?;
        if output.len() >= MAX_PENDING || value.value().len() > 24_576 {
            return Err("Deletion recovery limit exceeded".to_owned());
        }
        let receipt: Receipt = serde_json::from_str(value.value())
            .map_err(|_| "Invalid deletion recovery data".to_owned())?;
        receipt.validate()?;
        if key.value() != receipt.logical {
            return Err("Deletion recovery key mismatch".to_owned());
        }
        output.push(receipt);
    }
    Ok(output)
}

pub(in crate::history) fn intent(tx: &WriteTransaction, value: &Receipt) -> Result<(), String> {
    value.validate()?;
    if value.phase != Phase::Unknown {
        return Err("Deletion intent must be unresolved".to_owned());
    }
    let mut table = tx.open_table(TABLE).map_err(|e| e.to_string())?;
    if let Some(existing) = table
        .get(value.logical.as_str())
        .map_err(|e| e.to_string())?
    {
        let old: Receipt = serde_json::from_str(existing.value())
            .map_err(|_| "Invalid prior deletion receipt".to_owned())?;
        if old.phase == Phase::Confirmed {
            return Err("Confirmed deletion still needs cleanup".to_owned());
        }
    } else if table.len().map_err(|e| e.to_string())? >= MAX_PENDING as u64 {
        return Err("Deletion recovery limit exceeded".to_owned());
    }
    let json = serde_json::to_string(value).map_err(|e| e.to_string())?;
    table
        .insert(value.logical.as_str(), json.as_str())
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub(in crate::history) fn stored(
    tx: &WriteTransaction,
    value: &Receipt,
) -> Result<Receipt, String> {
    value.validate()?;
    let table = tx.open_table(TABLE).map_err(|e| e.to_string())?;
    let raw = table
        .get(value.logical.as_str())
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Deletion receipt is missing".to_owned())?;
    let old: Receipt =
        serde_json::from_str(raw.value()).map_err(|_| "Invalid deletion receipt".to_owned())?;
    old.validate()?;
    if old.logical != value.logical
        || old.routing_id != value.routing_id
        || old.attempt != value.attempt
    {
        return Err("Deletion receipt was replaced".to_owned());
    }
    Ok(old)
}

pub(in crate::history) fn confirm(tx: &WriteTransaction, value: &Receipt) -> Result<(), String> {
    let mut receipt = stored(tx, value)?;
    receipt.phase = Phase::Confirmed;
    let json = serde_json::to_string(&receipt).map_err(|e| e.to_string())?;
    tx.open_table(TABLE)
        .map_err(|e| e.to_string())?
        .insert(value.logical.as_str(), json.as_str())
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub(in crate::history) fn retire(
    tx: &WriteTransaction,
    value: &Receipt,
    confirmed: bool,
) -> Result<(), String> {
    let old = stored(tx, value)?;
    if (old.phase == Phase::Confirmed) != confirmed {
        return Err("Deletion receipt phase mismatch".to_owned());
    }
    tx.open_table(TABLE)
        .map_err(|e| e.to_string())?
        .remove(value.logical.as_str())
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub(in crate::history) fn cleanup(tx: &WriteTransaction, value: &Receipt) -> Result<usize, String> {
    if stored(tx, value)?.phase != Phase::Confirmed {
        return Err("Deletion is not confirmed".to_owned());
    }
    let mut removed = 0;
    // Each range is bounded by one exact logical identity plus its format delimiter.
    for definition in [
        super::super::BOOKS,
        super::super::background::TABLE,
        super::super::pdf_view::TABLE,
    ] {
        let mut table = tx.open_table(definition).map_err(|e| e.to_string())?;
        let prefix = format!("{}/format/", value.logical);
        let mut keys = Vec::new();
        for row in table.range(prefix.as_str()..).map_err(|e| e.to_string())? {
            let (key, _) = row.map_err(|e| e.to_string())?;
            if !key.value().starts_with(&prefix) {
                break;
            }
            let parsed = Locator::parse(key.value())
                .map_err(|_| "Invalid stored representation".to_owned())?;
            if parsed.logical != value.logical || parsed.format.is_none() {
                return Err("Stored representation mismatch".to_owned());
            }
            keys.push(key.value().to_owned());
        }
        keys.push(value.logical.clone());
        for key in keys {
            removed += usize::from(
                table
                    .remove(key.as_str())
                    .map_err(|e| e.to_string())?
                    .is_some(),
            );
        }
    }
    removed += usize::from(
        tx.open_table(super::RECORDS)
            .map_err(|e| e.to_string())?
            .remove(value.logical.as_str())
            .map_err(|e| e.to_string())?
            .is_some(),
    );
    let mut meta = tx
        .open_table(super::super::META)
        .map_err(|e| e.to_string())?;
    let clear = meta
        .get(super::super::LAST)
        .map_err(|e| e.to_string())?
        .is_some_and(|last| {
            Locator::parse(last.value()).is_ok_and(|key| key.logical == value.logical)
        });
    if clear {
        meta.remove(super::super::LAST).map_err(|e| e.to_string())?;
    }
    retire(tx, value, true)?;
    Ok(removed)
}

//! Bound the aggregate wire size of the residual image request without buffering it.

use crate::pagination_cache::snapshot::residual::{BlockRef, MAX_IMAGES};
use ebook_engine::html::measurement::Host;
use ebook_engine::source::SourceIndex;
use std::io::{self, Write};

const MAX_WIRE_BYTES: usize = 65_536;

/// Refuse unusually large host source trees before projecting their markup.
pub(in super::super) fn supported_source(index: &SourceIndex, block: BlockRef) -> bool {
    let Some(slot) = index.block_index(block.scope(), block.1) else {
        return false;
    };
    let source = &index.blocks[slot];
    let end = index
        .blocks
        .get(slot + 1)
        .map_or(index.elements.len(), |next| next.element);
    source.text.len() <= MAX_WIRE_BYTES && end.saturating_sub(source.element) <= 2_048
}

pub(in super::super) struct HostBudget {
    available: usize,
    images: usize,
}

impl Default for HostBudget {
    fn default() -> Self {
        // Reserve room for the command envelope and separators between hosts.
        Self {
            available: MAX_WIRE_BYTES - 512,
            images: 0,
        }
    }
}

impl HostBudget {
    pub(in super::super) fn charge(&mut self, host: &Host) -> Option<usize> {
        if !host.tables.is_empty()
            || host.images.is_empty()
            || host.images.iter().any(|image| image.kind != "block")
            || self.images.saturating_add(host.images.len()) > MAX_IMAGES
            || self.available == 0
        {
            return None;
        }
        self.available -= 1;
        serde_json::to_writer(&mut *self, host).ok()?;
        self.images += host.images.len();
        Some(host.images.len())
    }
}

impl Write for HostBudget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.available = self
            .available
            .checked_sub(bytes.len())
            .ok_or_else(|| io::Error::other("Residual image command exceeds byte limit"))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

//! Captured layout requests, the serial worker's latest-request mailbox and the
//! page owner's messages on the retained measurement channel.

mod measurement;

use crate::book_loader::LoadedBook;
use crate::settings::Settings;
use dioxus::prelude::*;
use std::sync::Arc;
use tokio::sync::watch;

/// Latest requested layout; replacement never starts a second calculation owner.
pub(in crate::paginator_bridge) struct LayoutQueue {
    /// Compact finalized ranges shared by the calculator and read-only consumers.
    pub(in crate::paginator_bridge) catalogue:
        Arc<tokio::sync::RwLock<ebook_engine::locator::pages::Catalogue>>,
    pub(in crate::paginator_bridge) generation: u64,
    pub(super) running: Option<u64>,
    pub(super) requested_epoch: Option<u64>,
    pub(super) sender: watch::Sender<Option<Request>>,
}

impl Default for LayoutQueue {
    fn default() -> Self {
        Self {
            catalogue: Arc::default(),
            generation: 0,
            running: None,
            requested_epoch: None,
            sender: watch::channel(None).0,
        }
    }
}

/// Immutable book and settings snapshot belonging to one request generation.
#[derive(Clone)]
pub(super) struct Request {
    /// One shared navigation catalogue, replaced with each layout generation.
    pub catalogue: Arc<tokio::sync::RwLock<ebook_engine::locator::pages::Catalogue>>,
    pub generation: u64,
    pub source_id: u64,
    pub settings: Settings,
    pub path: Option<String>,
    /// Document-specific key with validated content bytes, not the position key.
    pub cache_path: Option<String>,
    pub mtime: u64,
    /// Observed input byte length of the loaded source.
    pub size: u64,
    pub doc: Arc<ebook_engine::dom::Document>,
    pub reflow: Arc<crate::book_loader::ReflowBook>,
}

impl Request {
    /// Check live signals and the mailbox before accepting asynchronous work.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn is_current(
        &self,
        cfg: ReadSignal<Settings>,
        loaded: Signal<LoadedBook>,
        queue: Signal<LayoutQueue>,
    ) -> bool {
        queue.peek().generation == self.generation && self.matches(&cfg.peek(), &loaded.peek())
    }

    /// Compare source identity and layout inputs, excluding paint-only settings.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub fn matches(&self, settings: &Settings, book: &LoadedBook) -> bool {
        let old = &self.settings;
        settings.reading_mode_ready()
            && old.paged == settings.paged
            && old.two_col == settings.two_col
            && old.size_body == settings.size_body
            && old.line_height == settings.line_height
            && old.note_line_height == settings.note_line_height
            && old.font_body == settings.font_body
            && old.font_heading == settings.font_heading
            && old.font_note == settings.font_note
            && old.font_verse == settings.font_verse
            && old.scale_heading == settings.scale_heading
            && old.scale_note == settings.scale_note
            && old.scale_verse == settings.scale_verse
            && old.header_scale == settings.header_scale
            && old.margin_left == settings.margin_left
            && old.margin_right == settings.margin_right
            && old.margin_top == settings.margin_top
            && old.margin_bottom == settings.margin_bottom
            && old.gutter == settings.gutter
            && book.path == self.path
            && book.mtime == self.mtime
            && book.size == self.size
            && book
                .reflow_doc()
                .is_some_and(|doc| Arc::ptr_eq(&doc, &self.doc))
    }
}

/// A saved reading position carried once by a newly opened source.
#[derive(Clone, Debug, serde::Deserialize)]
pub(super) struct Saved {
    /// One-based saved page.
    pub page: u32,
    #[serde(default)]
    pub anchor: Option<String>,
    #[serde(default)]
    pub sig: Option<String>,
}

/// Canonical column geometry and document-root size of the mounted page host,
/// captured before any book content is measured, with the position to present.
#[derive(serde::Deserialize)]
pub(super) struct Geometry {
    pub token: serde_json::Value,
    pub col_w: f32,
    pub col_h: f32,
    pub root_size: f32,
    /// Native provider/configuration and mounted renderer inputs, absent if unidentifiable.
    pub environment: Option<String>,
    /// Renderer/configuration identity without the immutable native font requirement.
    pub residual_environment: Option<String>,
    /// Opening intent of a source that has not been revealed yet.
    #[serde(default)]
    pub opening: Option<Saved>,
    /// Body address `[block, atom]` of the page shown before this relayout.
    #[serde(default)]
    pub target: Option<[u32; 2]>,
}

/// A presentation request of the page owner. `applied` reports a spread the
/// owner already applied from its prepared window, so only the window moves.
#[derive(Clone, Debug, serde::Deserialize)]
pub(super) struct Want {
    /// Zero-based page to present.
    #[serde(default)]
    pub page: Option<usize>,
    /// Body address `[block, atom]` to present.
    #[serde(default)]
    pub address: Option<[u32; 2]>,
    /// Internal link resolved by `SourceIndex` on the existing calculation worker.
    #[serde(default)]
    pub href: Option<String>,
    /// A saved position of the current source.
    #[serde(default)]
    pub restore: Option<Saved>,
    #[serde(default)]
    pub applied: bool,
    /// The owner's request number, echoed with the spread presented for it.
    #[serde(default)]
    pub seq: u64,
}

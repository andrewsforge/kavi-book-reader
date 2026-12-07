//! Opt-in coarse performance records. File I/O runs on one owned writer thread.

mod browser;
pub use browser::use_browser;

mod overlay_dismiss;
mod pdf_view;
mod reader_lifecycle;

use serde::Serialize;
use std::io::{self, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use dioxus::desktop as platform;
#[cfg(any(target_os = "android", target_os = "ios"))]
use dioxus::mobile as platform;

static RECORDER: OnceLock<Recorder> = OnceLock::new();
static LOST: AtomicU64 = AtomicU64::new(0);

struct Recorder {
    sender: mpsc::SyncSender<Option<Record>>,
    origin: Instant,
}

/// Coarse lifecycle observations; no book text, paths or per-unit events are recorded.
#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// Rust-selected modal ownership, not a claim that the browser has painted the dialog.
    ModalOwnership {
        owner: Option<&'static str>,
        epoch: u64,
        queued: usize,
    },
    /// Actual installed Android package facts, without native metadata dumps.
    #[cfg(target_os = "android")]
    AppIdentity {
        #[serde(flatten)]
        details: crate::app_update::observations::Identity,
    },
    /// Updater storage acknowledgements and bounded caller outcomes.
    #[cfg(target_os = "android")]
    AppUpdateStorage {
        #[serde(flatten)]
        details: crate::app_update::observations::storage::Storage,
    },
    /// Foreground/manual admission decisions, never browser-supplied measurements.
    #[cfg(target_os = "android")]
    AppUpdateAdmission {
        #[serde(flatten)]
        details: crate::app_update::observations::admission::Admission,
    },
    /// Anonymous release discovery after its check-state acknowledgement.
    #[cfg(target_os = "android")]
    AppUpdateDiscovery {
        #[serde(flatten)]
        details: crate::app_update::observations::discovery::Discovery,
    },
    /// Trusted completed-layout snapshot outcomes for the parallel cold-restore workflow.
    LayoutSnapshot {
        generation: u64,
        outcome: &'static str,
        pages: usize,
    },
    /// Residual capture/comparison, not a publication or readiness observation.
    LayoutResidual {
        generation: u64,
        outcome: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        duration_us: Option<u128>,
        units: usize,
        struts: usize,
        hosts: usize,
    },
    CalibreSearch {
        phase: &'static str,
        operation: u64,
        records: usize,
        bytes: usize,
        duration_us: u64,
        complete: bool,
    },
    CalibreAuthorShelf {
        operation: u64,
        records: usize,
        series: usize,
        loose: usize,
        duration_us: u128,
    },
    OverlayDismiss {
        panel: String,
        reason: String,
        distance: f64,
    },
    WelcomeMedia {
        owner: u64,
        phase: String,
        eligible: bool,
    },
    ReaderLifecycle {
        phase: String,
        source: Option<u64>,
        duration_us: f64,
        #[serde(flatten)]
        state: reader_lifecycle::State,
    },
    FontCatalogFailure,
    FontCatalog {
        families: usize,
        faces: usize,
        revision: String,
    },
    FontResource {
        identity: String,
        bytes: usize,
        outcome: &'static str,
    },
    ImageHold {
        outcome: String,
        distance: f64,
        duration_us: f64,
    },
    PageGesture {
        direction: Option<String>,
        outcome: String,
        page: usize,
        columns: usize,
        distance: f64,
        duration_us: f64,
    },
    ReadingMode {
        width: f64,
        height: f64,
        paged: bool,
        two_col: bool,
    },
    SettingsStorage {
        operation: &'static str,
        success: bool,
        failure: Option<String>,
    },
    PdfView {
        phase: String,
        page: u32,
        rect: [f64; 4],
        width: f64,
        height: f64,
        scale: f64,
        cache_hit: Option<bool>,
        duration_us: f64,
    },
    LibraryCatalogOpen {
        success: bool,
        duration_us: u128,
    },
    LibraryGate {
        operation: &'static str,
        library: u32,
    },
    LibraryCatalog {
        operation: &'static str,
        rows: u64,
    },
    LibraryScanStarted {
        library: u32,
    },
    LibraryDeletion {
        phase: &'static str,
        outcome: &'static str,
        duration_us: u128,
    },
    LibraryGesture {
        outcome: String,
        distance: f64,
        duration_us: f64,
    },
    Build {
        layout_version: u32,
        debug: bool,
    },
    Opening {
        request: u64,
    },
    InputRead {
        bytes: usize,
        duration_us: u128,
    },
    InputParsed {
        bytes: u64,
        duration_us: u128,
    },
    SourcePrepared {
        source: u64,
        html_bytes: usize,
        nodes: usize,
        duration_us: u128,
    },
    ScrollMaterialized {
        source: u64,
        html_bytes: usize,
        duration_us: u128,
    },
    ReaderDom {
        source: Option<u64>,
        columns: usize,
        prepared: usize,
        hosts: usize,
        full_source: bool,
    },
    Measurement {
        source: Option<u64>,
        phase: String,
        entries: usize,
        bytes: usize,
        duration_us: f64,
        accepted: bool,
    },
    LayoutStarted {
        generation: u64,
    },
    LayoutOutcome {
        generation: u64,
        outcome: &'static str,
    },
    Geometry {
        generation: u64,
        width: f32,
        height: f32,
    },
    Publication {
        generation: u64,
        pages: usize,
        complete: bool,
        ready: bool,
    },
    CacheValidation {
        generation: u64,
        hit: bool,
        pages: usize,
    },
    Pages {
        source: u64,
        left: Option<u32>,
        right: Option<u32>,
        total: Option<u32>,
        over: Option<u32>,
        slack: Option<u32>,
    },
    Navigation {
        source: Option<u64>,
        duration_us: f64,
        accepted: bool,
    },
    PointerTurn {
        source: Option<u64>,
        duration_us: f64,
        accepted: bool,
    },
    Search {
        source: Option<u64>,
        duration_us: f64,
        matches: usize,
        accepted: bool,
    },
    SearchBatch {
        duration_us: u128,
        matches: usize,
        complete: bool,
    },
    SearchPlaced {
        matches: usize,
        notes: usize,
        first_note_page: Option<usize>,
        origin_page: Option<usize>,
        origin_occurrence: Option<usize>,
        duration_us: u128,
    },
    ScrollImages {
        source: Option<u64>,
        duration_us: f64,
        images: usize,
        accepted: bool,
    },
    ScrollRestore {
        source: u64,
        target: Option<f64>,
        applied: Option<f64>,
        superseded: bool,
        consumed: bool,
        duration_us: u128,
        accepted: bool,
    },
    Contents {
        duration_us: f64,
        entries: usize,
    },
    ContentsIndexed {
        duration_us: f64,
        entries: usize,
    },
    BrowserObservationRejected,
    Closed {
        lost: u64,
    },
}

#[derive(Serialize)]
struct Record {
    elapsed_us: u128,
    unix_us: u128,
    #[serde(flatten)]
    event: Event,
}

/// Queue one timestamped observation without waiting for disk or channel capacity.
/// A full/closed channel invalidates the run through the final lost-record count.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn record(event: Event) {
    if let Some(recorder) = RECORDER.get() {
        let row = timestamp(recorder.origin, event);
        if recorder.sender.try_send(Some(row)).is_err() {
            LOST.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn timestamp(origin: Instant, event: Event) -> Record {
    Record {
        elapsed_us: origin.elapsed().as_micros(),
        unix_us: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |value| value.as_micros()),
        event,
    }
}

struct Writer {
    sender: mpsc::SyncSender<Option<Record>>,
    worker: Option<std::thread::JoinHandle<io::Result<()>>>,
}

impl Drop for Writer {
    fn drop(&mut self) {
        // The event loop has ended; draining here cannot delay a measured interaction.
        if self.sender.send(None).is_err() {
            eprintln!("Performance writer disconnected before shutdown");
        }
        if let Some(worker) = self.worker.take() {
            match worker.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => eprintln!("Performance file write failed: {error}"),
                Err(_) => eprintln!("Performance writer thread failed"),
            }
        }
    }
}

/// Start file recording before launch and drain it when the platform loop ends.
/// `KAVI_PERF_FILE` selects a new JSONL file; the default is a unique profile file.
/// A valid observation requires the final `closed` record with `lost = 0`.
///
/// # Errors
/// Returns an error for unavailable storage, an existing file, thread creation failure,
/// or repeated initialization. Existing evidence is never overwritten.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn configure(config: platform::Config) -> io::Result<platform::Config> {
    let origin = Instant::now();
    let path = if let Some(path) = std::env::var_os("KAVI_PERF_FILE") {
        std::path::PathBuf::from(path)
    } else {
        let dir = crate::settings::profile_dir()
            .ok_or_else(|| io::Error::other("Missing performance profile directory"))?;
        std::fs::create_dir_all(&dir)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_micros();
        dir.join(format!("performance-{}-{stamp}.jsonl", std::process::id()))
    };
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    let (sender, receiver) = mpsc::sync_channel::<Option<Record>>(256);
    let worker = std::thread::Builder::new()
        .name("performance-file".into())
        .spawn(move || {
            let mut file = io::BufWriter::new(file);
            while let Ok(Some(row)) = receiver.recv() {
                serde_json::to_writer(&mut file, &row)?;
                file.write_all(b"\n")?;
                file.flush()?;
            }
            serde_json::to_writer(
                &mut file,
                &timestamp(
                    origin,
                    Event::Closed {
                        lost: LOST.load(Ordering::Relaxed),
                    },
                ),
            )?;
            file.write_all(b"\n")?;
            file.flush()
        })?;
    // The global producer shares the bounded queue with the event-loop shutdown owner.
    let writer = Writer {
        sender: sender.clone(),
        worker: Some(worker),
    };
    RECORDER
        .set(Recorder { sender, origin })
        .map_err(|_| io::Error::other("Performance recorder already initialized"))?;
    record(Event::Build {
        layout_version: ebook_engine::linebreak::LAYOUT_VERSION,
        debug: cfg!(debug_assertions),
    });
    let mut writer = Some(writer);
    Ok(config.with_custom_event_handler(move |event, _| {
        if matches!(event, platform::tao::event::Event::LoopDestroyed) {
            drop(writer.take());
        }
    }))
}

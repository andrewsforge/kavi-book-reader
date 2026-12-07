//! One serial native page owner. On an intact trusted EOF snapshot it seeks the requested
//! blocks; on a miss it advances the ordinary progressive cursor described below.
//!
//! One source traversal prepares encountered blocks and their referenced notes,
//! measures only their supplied hosts, paragraph struts and missing complete
//! units, generates addressed lines and advances the single page cursor. The
//! requested spread is presented as soon as its pages are final; continuation
//! to EOF follows as background work of the same cursor.

mod cache;
#[cfg(all(debug_assertions, feature = "trace_logs"))]
mod check;
mod measure;
mod present;
mod residual;
mod snapshot;
pub(super) use snapshot::Admission;

use super::request::{Request, Saved, Want};
use crate::pagination_cache::Completed;
use crate::reflow_resources::tables::Resolved;
use ebook_engine::html::measurement::Host;
use ebook_engine::html::units::UnitEmitter;
use ebook_engine::linebreak::Flow;
use ebook_engine::locator::restore::{Decision, Restore};
use ebook_engine::metrics::units::{UnitContext, UnitExtent, UnitMetrics, UnitReply};
use ebook_engine::paginate::{Cursor, PageState};
use ebook_engine::source::{Address, Scope, SourceIndex};
use ebook_engine::style::reader::{ReaderStyle, BASE_CSS, FOOT_CSS};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, watch};

/// Image geometry measured in a supplied host.
#[derive(Clone, Debug, serde::Deserialize)]
pub(super) struct Row {
    pub note: Option<u32>,
    pub element: usize,
    pub width: f32,
    pub above: f32,
    pub below: f32,
}

/// Host measurements of one batch: image rows, fitted image boxes by element
/// and the natively resolved tables.
pub(super) struct Hosted {
    pub images_ready: bool,
    pub images: Vec<Row>,
    pub fits: Vec<(usize, [f32; 2])>,
    pub tables: Vec<Resolved>,
}

/// Paragraph struts, the footer overhead and one complete-unit reply.
#[derive(serde::Deserialize)]
pub(super) struct Primitives {
    pub struts: Vec<UnitExtent>,
    pub footer: f32,
    #[serde(default)]
    pub units: Option<UnitReply>,
    /// Per-unit first-face indices, present only for a live residual seed.
    pub faces: Option<Vec<Option<u16>>>,
}

/// Only the UI owner accesses Eval and accepts these calculation events.
pub(super) enum Event {
    /// Measure supplied hosts, answering their resource packets.
    Hosts {
        hosts: Vec<Host>,
        reply: oneshot::Sender<Result<Hosted, String>>,
    },
    /// Measure new paragraph struts and at most one unit batch.
    Measure {
        struts: Vec<Arc<UnitContext>>,
        batch: Option<serde_json::Value>,
        capture: bool,
        reply: oneshot::Sender<Result<Primitives, String>>,
    },
    /// Publish catalogue entries and prepared pages; `present` waits until the
    /// page owner applied the spread and its matching header.
    Pages {
        packet: serde_json::Value,
        present: bool,
        reply: oneshot::Sender<Result<bool, String>>,
    },
    /// Confirm the already bound same-document face objects after residual measurement.
    ConfirmFaces(oneshot::Sender<bool>),
    /// A snapshot failed source-local reconstruction; restart with the ordinary owner.
    RejectSnapshot,
    /// Verified EOF: the completed record and whether it must be written.
    Finished {
        record: Box<Completed>,
        signature: Option<String>,
        write: bool,
    },
}

/// Captured geometry and identity of one calculation.
pub(super) struct Frame {
    pub col_w: f32,
    pub col_h: f32,
    pub root_size: f32,
    pub key: Option<String>,
    pub trusted: bool,
    pub proof: Option<crate::fonts::proof::Proof>,
}

/// What the page owner asked to present.
enum Target {
    Restore(Restore),
    Page(usize),
    Address(Address),
}

/// Initial presentation request of a calculation.
pub(super) enum Start {
    Opening(Saved),
    Address([u32; 2]),
    Page(usize),
}

/// Flow-line provenance, for composing finalized pages from the source.
#[derive(Clone, Copy)]
enum Origin {
    Line {
        block: u32,
        paragraph: u32,
        line: u32,
    },
    Object(usize),
    Leaf(usize),
    Table {
        model: u32,
        part: u32,
    },
}

/// Encounter-ordered state of one calculation.
struct Layout<'a> {
    request: &'a Request,
    index: &'a SourceIndex,
    emitter: UnitEmitter<'a, 'a>,
    frame: Frame,
    columns: usize,
    metrics: UnitMetrics,
    struts: HashMap<Arc<UnitContext>, UnitExtent>,
    footer: Option<f32>,
    /// Object extents by the start `(scope, block, atom)` of their source unit.
    objects: HashMap<(u64, u32, u32), UnitExtent>,
    fits: HashMap<usize, [f32; 2]>,
    images: Vec<Row>,
    tables: Vec<Resolved>,
    table_of: HashMap<usize, usize>,
    note_ids: HashMap<&'a str, u32>,
    notes_seen: Vec<bool>,
    flow: Flow,
    origins: Vec<Origin>,
    capture: Option<crate::pagination_cache::snapshot::Recipe>,
    seed: Option<residual::Seed>,
    verified_hosts: BTreeSet<crate::pagination_cache::snapshot::residual::BlockRef>,
    restored: Option<snapshot::Restored>,
    cursor: Cursor,
    next: u32,
    body: u32,
    eof: bool,
    /// Pages held by the page owner, their catalogue prefix and its spread.
    sent: BTreeSet<usize>,
    published: usize,
    presented: Option<usize>,
    contents: ebook_engine::locator::contents::Contents,
    toc_updates: std::collections::BTreeMap<String, usize>,
    requests: usize,
    bytes: usize,
}

fn scope_code(scope: Scope) -> u64 {
    match scope {
        Scope::Body => 0,
        Scope::Note(note) => u64::from(note) + 1,
    }
}

/// Continue one calculation without occupying a thread while awaiting the
/// `WebView`: measure, lay out and allocate encountered content, present the
/// requested spread, and after EOF serve presentation requests until closed.
///
/// The looked-up candidate is validated by this same calculation.
#[allow(
    clippy::too_many_lines,
    reason = "one linear ownership loop over targets, batches and EOF"
)]
pub(super) async fn compute(
    request: Request,
    families: [String; 4],
    mut frame: Frame,
    start: Start,
    admission: Admission,
    events: mpsc::Sender<Event>,
    mut wants: watch::Receiver<Option<Want>>,
) -> Result<(), String> {
    let settings = &request.settings;
    let description = ReaderStyle {
        font_size: f32::from(settings.size_body),
        line_height: f32::from(settings.line_height) / 100.0,
        note_line_height: f32::from(settings.note_line_height) / 100.0,
        heading_scale: f32::from(settings.scale_heading) / 100.0,
        note_scale: f32::from(settings.scale_note) / 100.0,
        verse_scale: f32::from(settings.scale_verse) / 100.0,
        root_size: frame.root_size,
    };
    let theme = description.theme_css(&families[1], &families[3], &families[2]);
    let reflow = Arc::clone(&request.reflow);
    let sheets = [BASE_CSS, theme.as_str(), FOOT_CSS, reflow.book_css.as_str()];
    let index = &reflow.source.index;
    let emitter = UnitEmitter::new(
        &reflow.source,
        &sheets,
        description.root(),
        &families[0],
        frame.col_w,
    );
    let body = u32::try_from(
        index
            .blocks
            .iter()
            .take_while(|block| block.scope == Scope::Body)
            .count(),
    )
    .map_err(|e| e.to_string())?;
    let col_h = frame.col_h;
    #[cfg(feature = "perf_metrics")]
    let contents_started = std::time::Instant::now();
    let contents = ebook_engine::locator::contents::Contents::new(index, &reflow.toc);
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::ContentsIndexed {
        duration_us: contents_started.elapsed().as_secs_f64() * 1_000_000.0,
        entries: reflow.toc.len(),
    });
    let mut layout = Layout {
        capture: None,
        seed: frame.proof.take().map(residual::Seed::new),
        verified_hosts: BTreeSet::new(),
        restored: None,
        request: &request,
        index,
        emitter,
        frame,
        columns: if settings.two_col { 2 } else { 1 },
        metrics: UnitMetrics::default(),
        struts: HashMap::new(),
        footer: None,
        objects: HashMap::new(),
        fits: HashMap::new(),
        images: Vec::new(),
        tables: Vec::new(),
        table_of: HashMap::new(),
        note_ids: reflow
            .doc
            .notes
            .iter()
            .enumerate()
            .filter_map(|(note, record)| Some((record.id.as_str(), u32::try_from(note).ok()?)))
            .collect(),
        notes_seen: vec![false; reflow.doc.notes.len()],
        flow: Flow::default(),
        origins: Vec::new(),
        cursor: Cursor::new(col_h),
        next: 0,
        body,
        eof: false,
        sent: BTreeSet::new(),
        published: 0,
        presented: None,
        contents,
        toc_updates: std::collections::BTreeMap::new(),
        requests: 0,
        bytes: 0,
    };
    let (mut candidate, mut signature) = layout.begin(admission, &events).await?;
    if layout.restored.is_none()
        && candidate.writable()
        && (layout.frame.trusted || layout.seed.is_some())
    {
        layout.capture = Some(crate::pagination_cache::snapshot::Recipe {
            notes: vec![None; reflow.doc.notes.len()],
            ..Default::default()
        });
    } else {
        layout.seed = None;
    }
    let mut target = Some(match start {
        Start::Opening(saved) => Target::Restore(Restore::new(
            saved.page,
            saved.anchor.as_deref(),
            saved.sig.as_deref(),
        )),
        Start::Address([block, atom]) => Target::Address(Address {
            scope: Scope::Body,
            block,
            atom,
            byte: 0,
        }),
        Start::Page(page) => Target::Page(page),
    });
    let mut applied = false;
    // Retain the original mutable restore decision only until the first spread.
    // An invalid early link must not strand or duplicate the opening operation.
    let mut opening = None;
    // Request number of the current target; 0 is the opening intent.
    let mut seq = 0;
    let mut finished = layout.restored.is_some();
    let mut completed = false;
    let mut woken = false;
    let mut announced = std::time::Instant::now();
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    let started = std::time::Instant::now();
    loop {
        if events.is_closed() {
            return Err("Layout owner closed".into());
        }
        // `changed()` below marks the newest request as seen; it is read here.
        if std::mem::take(&mut woken) || wants.has_changed().unwrap_or(false) {
            let newest = wants.borrow_and_update().clone();
            if let Some(want) = newest {
                let address = if let Some(href) = want.href.as_deref() {
                    let resolved = ebook_engine::locator::contents::target(layout.index, href);
                    let Some(resolved) = resolved else {
                        // An unknown link never cancels the one-time opening intent.
                        // It does supersede an older navigation request.
                        if seq != 0 {
                            target = if layout.presented.is_none() {
                                opening.take()
                            } else {
                                None
                            };
                            if layout.presented.is_none() {
                                seq = 0;
                                applied = false;
                            }
                        }
                        layout.reject(want.seq, &events).await?;
                        continue;
                    };
                    Some(resolved.range.start)
                } else {
                    want.address.map(|[block, atom]| Address {
                        scope: Scope::Body,
                        block,
                        atom,
                        byte: 0,
                    })
                };
                if layout.presented.is_none() && seq == 0 {
                    opening = target.take();
                }
                applied = want.applied;
                seq = want.seq;
                target = Some(match (&want.restore, address, want.page) {
                    (Some(saved), _, _) => Target::Restore(Restore::new(
                        saved.page,
                        saved.anchor.as_deref(),
                        saved.sig.as_deref(),
                    )),
                    (None, Some(address), _) => Target::Address(address),
                    (None, None, page) => Target::Page(page.unwrap_or(0)),
                });
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::trace!(
                    generation = request.generation,
                    ?want,
                    "Presentation requested"
                );
            }
        }
        if layout.eof && !finished {
            finished = true;
            let measured = layout.measured();
            let identity = measured.identity();
            signature = layout
                .frame
                .key
                .as_ref()
                .map(|key| format!("{key}|{identity:x}"));
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            {
                check::trace_uninterrupted(&layout.flow, col_h, layout.cursor.pages());
                tracing::trace!(
                    generation = request.generation,
                    pages = layout.cursor.pages().len(),
                    units = layout.metrics.len(),
                    requests = layout.requests,
                    bytes = layout.bytes,
                    elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
                    "Rust layout completed"
                );
            }
            let same = candidate.settle(request.generation, &measured, layout.cursor.pages());
            let residual = layout.capture.as_ref().and_then(|_| {
                layout
                    .seed
                    .take()?
                    .finish(&measured, layout.struts.len(), &layout.fits)
            });
            #[cfg(feature = "perf_metrics")]
            if let Some(witness) = &residual {
                crate::perf_metrics::record(crate::perf_metrics::Event::LayoutResidual {
                    generation: request.generation,
                    outcome: "captured",
                    duration_us: None,
                    units: witness.units.len(),
                    struts: witness.struts.len(),
                    hosts: witness.hosts.len(),
                });
            }
            // Do not replace an earlier sound snapshot with transient broken-image geometry.
            let write = candidate.writable()
                && (!same || residual.is_some())
                && (!layout.frame.trusted || layout.capture.is_some());
            let recipe = layout
                .capture
                .take()
                .filter(|_| layout.frame.trusted || residual.is_some());
            let record = Box::new(Completed {
                pages: layout.cursor.pages().to_vec(),
                measured,
                recipe,
                residual,
            });
            events
                .send(Event::Finished {
                    record,
                    signature: signature.clone(),
                    write,
                })
                .await
                .map_err(|_| "Layout owner closed")?;
        }
        if let Some(wanted) = target.as_mut() {
            if let Some(page) = layout.resolve(wanted, signature.as_deref()).await {
                target = None;
                layout
                    .present(page, applied, seq, signature.as_deref(), &events)
                    .await?;
                opening = None;
                layout.refresh(&events).await?;
                applied = false;
                announced = std::time::Instant::now();
            } else if layout.eof && matches!(wanted, Target::Address(_)) {
                // Known note content can remain undisplayed at verified EOF.
                let rejected = seq;
                target = if layout.presented.is_none() {
                    opening.take().or(Some(Target::Page(0)))
                } else {
                    None
                };
                if layout.presented.is_none() {
                    seq = 0;
                    applied = false;
                }
                layout.reject(rejected, &events).await?;
            }
        }
        if layout.eof {
            if target.is_some() {
                continue;
            }
            // The catalogue completes with its total and signature.
            if layout.published < layout.cursor.pages().len() || !completed {
                completed = true;
                layout.announce(signature.as_deref(), &events).await?;
            }
            tokio::select! {
                changed = wants.changed() => if changed.is_err() {
                    return Err("Layout owner closed".into());
                },
                () = events.closed() => return Err("Layout owner closed".into()),
            }
            woken = true;
            continue;
        }
        let budget = if layout.presented.is_some() {
            16_384
        } else {
            2_048
        };
        layout.step(budget, &events).await?;
        {
            let mut catalogue = request.catalogue.write().await;
            catalogue.extend(layout.cursor.pages(), layout.eof);
        }
        #[cfg(feature = "perf_metrics")]
        let contents_started = std::time::Instant::now();
        let updates = {
            let catalogue = request.catalogue.read().await;
            layout
                .contents
                .advance(layout.cursor.pages(), layout.eof, &catalogue)
        };
        #[cfg(feature = "perf_metrics")]
        if !updates.is_empty() {
            crate::perf_metrics::record(crate::perf_metrics::Event::Contents {
                duration_us: contents_started.elapsed().as_secs_f64() * 1_000_000.0,
                entries: updates.len(),
            });
        }
        layout.toc_updates.extend(updates);
        candidate.verify_prefix(request.generation, layout.cursor.pages());
        if target.is_none() && layout.refresh(&events).await? {
            announced = std::time::Instant::now();
        }
        if layout.presented.is_some()
            && target.is_none()
            && !layout.eof
            && layout.cursor.pages().len() > layout.published
            && announced.elapsed() >= std::time::Duration::from_millis(250)
        {
            layout.announce(None, &events).await?;
            announced = std::time::Instant::now();
        }
        tokio::task::yield_now().await;
    }
}

impl Layout<'_> {
    /// Resolve a presentation target against the finalized prefix.
    async fn resolve(&self, target: &mut Target, signature: Option<&str>) -> Option<usize> {
        let pages = self.cursor.pages();
        let count = pages.len();
        let page = match target {
            Target::Restore(restore) => {
                match restore.decide(
                    self.index,
                    pages,
                    self.eof,
                    self.frame.key.as_deref(),
                    signature,
                ) {
                    Decision::Pending => return None,
                    Decision::Page(page, via) => {
                        #[cfg(all(debug_assertions, feature = "trace_logs"))]
                        tracing::trace!(
                            generation = self.request.generation,
                            hint = restore.hint(),
                            page,
                            ?via,
                            "Restore decided"
                        );
                        #[cfg(not(all(debug_assertions, feature = "trace_logs")))]
                        let _ = via;
                        page
                    }
                }
            }
            Target::Page(page) => {
                if *page < count {
                    *page
                } else if self.eof && count > 0 {
                    count - 1
                } else {
                    return None;
                }
            }
            Target::Address(address) => {
                if let Some(staged) = self
                    .restored
                    .as_ref()
                    .and_then(|record| record.staged.as_ref())
                {
                    staged.page(*address)?
                } else {
                    self.request.catalogue.read().await.page(*address)?
                }
            }
        };
        let spread = page - page % self.columns;
        let ready = (spread..spread + self.columns).all(|index| {
            matches!(
                self.cursor.page(index),
                PageState::Ready(_) | PageState::End
            )
        });
        ready.then_some(page)
    }
}

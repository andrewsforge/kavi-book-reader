//! Library scan ownership, visible shelves and local PDF enrichment.

mod calibre;
mod recents;
use recents::load_recent;
pub(super) mod deletion;

use dioxus::prelude::*;
use std::collections::{HashMap, HashSet};

use crate::{book_loader, library, library_view, pdf_reader, settings};

/// Existing per-library signals shared by opening and the library surface.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Recovery {
    Loading,
    Ready,
    Failed,
}

/// Existing per-library signals shared by opening and the library surface.
#[derive(Clone, Copy)]
pub(super) struct State {
    pub books: Signal<Vec<library::BookEntry>>,
    pub recent: Signal<Vec<library::BookEntry>>,
    pub deleting: Signal<Option<String>>,
    pub skip_recent_refresh: Signal<bool>,
    pub recovery: Signal<Recovery>,
    scanning: Signal<HashSet<u32>>,
    error: Signal<HashMap<u32, String>>,
    progress: Signal<HashMap<u32, library::ScanProgress>>,
    folders: Signal<HashMap<u32, String>>,
    refresh: Signal<u32>,
    active: Signal<Option<u32>>,
    root: Memo<Option<(u32, String)>>,
}

/// Install the existing scan and enrichment hooks in their original App order.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install(
    cfg: Signal<settings::Settings>,
    loaded: Signal<book_loader::LoadedBook>,
) -> State {
    let mut lib_books = use_signal(Vec::<library::BookEntry>::new);
    let mut lib_recent = use_signal(Vec::<library::BookEntry>::new);
    let deleting = use_signal(|| None::<String>);
    let mut skip_recent_refresh = use_signal(|| false);
    let recovery = use_signal(|| Recovery::Loading);
    let lib_scanning = use_signal(HashSet::<u32>::new);
    let lib_error = use_signal(HashMap::<u32, String>::new);
    let lib_progress = use_signal(HashMap::<u32, library::ScanProgress>::new);
    // Per-library folders prevent a switched library from inheriting another's path.
    let mut lib_folders = use_signal(HashMap::<u32, String>::new);
    let lib_refresh = use_signal(|| 0u32);
    let lib_active = use_signal(|| settings::initial_library(&cfg.peek()));
    let definitions = use_memo(move || cfg.read().libraries.clone());
    // Global history follows source lifecycle, independently of the selected library.
    use_effect(move || {
        drop(definitions.read());
        drop(lib_refresh.read());
        let include_calibre = match recovery() {
            Recovery::Loading => return,
            Recovery::Ready => true,
            Recovery::Failed => false,
        };
        spawn(load_recent(cfg, lib_recent, include_calibre));
    });
    // Unrelated settings changes must not reset the visible library or its scan.
    let lib_root = use_memo(move || {
        let c = cfg();
        let id = lib_active()
            .filter(|id| c.libraries.iter().any(|l| l.id == *id))
            .or_else(|| c.libraries.first().map(|l| l.id));
        id.and_then(|id| c.library_root(id).map(|root| (id, root)))
    });
    let mut refresh_handled = use_signal(|| 0_u32);
    use_effect(move || {
        if let Some((id, _)) = lib_root() {
            if !lib_folders.peek().contains_key(&id) {
                let saved = library::folder_pos(id);
                lib_folders.with_mut(|m| {
                    m.insert(id, saved);
                });
            }
        }
    });
    // Scans remain owned by App, independent of library visibility and selection.
    let state = State {
        books: lib_books,
        recent: lib_recent,
        deleting,
        skip_recent_refresh,
        recovery,
        scanning: lib_scanning,
        error: lib_error,
        progress: lib_progress,
        folders: lib_folders,
        refresh: lib_refresh,
        active: lib_active,
        root: lib_root,
    };
    let start_scan = use_scan(cfg, &state);
    use_effect(move || {
        let refresh = lib_refresh();
        let dir = lib_root();
        let calibre = dir
            .as_ref()
            .is_some_and(|(_, root)| root.starts_with("calibre://"));
        lib_books.set(if calibre {
            Vec::new()
        } else {
            dir.as_ref()
                .map(|(_, root)| library::cached_list(root))
                .unwrap_or_default()
        });
        let force = refresh != *refresh_handled.peek();
        refresh_handled.set(refresh);
        if let Some((lib_id, root)) = dir {
            if !calibre && (force || !library::sync_done(&root)) {
                start_scan.call((lib_id, root));
            }
        }
    });
    // Recent history is global; refreshing it must not replace an in-progress scan's books.
    use_effect(move || {
        let book = loaded.read();
        let skip = *skip_recent_refresh.peek();
        if skip {
            skip_recent_refresh.set(false);
        }
        if skip && book.path.is_none() {
            return;
        }
        if book.calibre.is_some() {
            return;
        }
        let mut entries = library::cached_recent();
        entries.extend(
            lib_recent
                .peek()
                .iter()
                .filter_map(|entry| recents::configured(entry, &cfg.peek().libraries)),
        );
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.last_open));
        lib_recent.set(entries);
    });

    use_pdf_enrichment(lib_books, lib_recent, deleting);
    state
}

/// Keep the existing scan callback and its captures in the App scope.
fn use_scan(cfg: Signal<settings::Settings>, state: &State) -> Callback<(u32, String)> {
    let State {
        books: mut lib_books,
        recent: lib_recent,
        scanning: mut lib_scanning,
        error: mut lib_error,
        progress: mut lib_progress,
        root: lib_root,
        deleting,
        recovery,
        ..
    } = *state;
    let start_scan = use_callback(move |(lib_id, root): (u32, String)| {
        // A Calibre connection is not a filesystem/full-scan contract (P-040 T-001).
        if root.starts_with("calibre://") || lib_scanning.peek().contains(&lib_id) {
            return;
        }
        if deleting
            .peek()
            .as_deref()
            .is_some_and(|path| library::backend::path_under(&root, path))
        {
            #[cfg(feature = "perf_metrics")]
            crate::perf_metrics::record(crate::perf_metrics::Event::LibraryGate {
                operation: "scan_blocked",
                library: lib_id,
            });
            return;
        }
        #[cfg(feature = "perf_metrics")]
        crate::perf_metrics::record(crate::perf_metrics::Event::LibraryScanStarted {
            library: lib_id,
        });
        lib_scanning.with_mut(|s| {
            s.insert(lib_id);
        });
        lib_error.with_mut(|e| {
            e.remove(&lib_id);
        });
        spawn(async move {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let (ptx, mut prx) = tokio::sync::mpsc::unbounded_channel::<library::ScanProgress>();
            let scan_task = spawn_scan(cfg, lib_id, root.clone(), tx, ptx);
            spawn(async move {
                while let Some(p) = prx.recv().await {
                    lib_progress.with_mut(|m| {
                        m.insert(lib_id, p);
                    });
                }
            });
            let is_active = || {
                lib_root
                    .peek()
                    .as_ref()
                    .is_some_and(|(id, _)| *id == lib_id)
            };
            while let Some(first) = rx.recv().await {
                let mut batch = vec![first];
                while batch.len() < 16 {
                    match rx.try_recv() {
                        Ok(e) => batch.push(e),
                        Err(_) => break,
                    }
                }
                if is_active() {
                    lib_books.with_mut(|list| {
                        for e in batch {
                            if let Some(slot) = list.iter_mut().find(|x| x.path == e.path) {
                                *slot = e;
                            } else {
                                list.push(e);
                            }
                        }
                    });
                }
            }
            match scan_task.await {
                Ok(Ok(found)) => {
                    if is_active() {
                        lib_books.with_mut(|list| list.retain(|e| found.contains(&e.path)));
                    }
                    library::prune_cache(&root, &found);
                    library::sync_mark(&root);
                }
                Ok(Err(e)) => {
                    lib_error.with_mut(|m| {
                        m.insert(lib_id, e);
                    });
                }
                Err(_) => {}
            }
            load_recent(cfg, lib_recent, *recovery.peek() == Recovery::Ready).await;
            lib_scanning.with_mut(|s| {
                s.remove(&lib_id);
            });
            lib_progress.with_mut(|m| {
                m.remove(&lib_id);
            });
        });
    });
    start_scan
}

fn spawn_scan(
    cfg: Signal<settings::Settings>,
    lib_id: u32,
    root: String,
    tx: tokio::sync::mpsc::UnboundedSender<library::BookEntry>,
    progress: tokio::sync::mpsc::UnboundedSender<library::ScanProgress>,
) -> tokio::task::JoinHandle<Result<HashSet<String>, String>> {
    if root.starts_with("smb://") {
        let uri = cfg
            .peek()
            .libraries
            .iter()
            .find(|lib| lib.id == lib_id)
            .map_or_else(|| root.clone(), |lib| lib.uri.clone());
        tokio::task::spawn(async move {
            use crate::library::creds::CredentialStore as _;
            let creds = library::creds::store().get(&uri).unwrap_or_default();
            library::backend::smb::scan_smb(&root, &creds, lib_id, &tx, &progress).await
        })
    } else {
        drop(progress);
        tokio::task::spawn_blocking(move || Ok(library::scan::scan_stream(&root, lib_id, &tx)))
    }
}

/// Install local PDF enrichment without changing the owning component scope.
fn use_pdf_enrichment(
    mut lib_books: Signal<Vec<library::BookEntry>>,
    mut lib_recent: Signal<Vec<library::BookEntry>>,
    deleting: Signal<Option<String>>,
) {
    use_hook(move || {
        spawn(async move {
            let mut eval = document::eval(LIB_PDF_ENRICH_OBSERVER_JS);
            let mut queue = std::collections::VecDeque::<(String, u64, u64)>::new();
            let mut queued = HashSet::<(String, u64, u64)>::new();
            let mut done = HashSet::<(String, u64, u64)>::new();
            let mut in_flight = None::<(String, u64, u64)>;
            while let Ok(path) = eval.recv::<String>().await {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::trace!(%path, "pdf-enrich: observer reported a visible card");
                let key = lib_books
                    .peek()
                    .iter()
                    .find(|entry| entry.path == path)
                    .and_then(pdf_enrich_key);
                let Some(key) = key else {
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::trace!(%path, "pdf-enrich: no enrich key (not local pdf / already enriched / gone)");
                    continue;
                };
                if done.contains(&key)
                    || queued.contains(&key)
                    || in_flight.as_ref().is_some_and(|current| current == &key)
                {
                    continue;
                }
                queued.insert(key.clone());
                queue.push_back(key);
                while let Some(key) = queue.pop_front() {
                    queued.remove(&key);
                    if done.contains(&key) {
                        continue;
                    }
                    let still_current = lib_books
                        .peek()
                        .iter()
                        .find(|entry| entry.path.as_str() == key.0.as_str())
                        .and_then(pdf_enrich_key)
                        .is_some_and(|current| current == key);
                    if !still_current {
                        continue;
                    }
                    in_flight = Some(key.clone());
                    let enrich = pdf_reader::lib_enrich::enrich_local(&key.0).await;
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::trace!(
                        path = %key.0,
                        got_title = enrich.as_ref().and_then(|e| e.title.as_ref()).is_some(),
                        got_cover = enrich.as_ref().and_then(|e| e.cover_url.as_ref()).is_some(),
                        cover_len = enrich.as_ref().and_then(|e| e.cover_url.as_ref()).map_or(0, String::len),
                        "pdf-enrich: enrich_local returned"
                    );
                    if in_flight.as_ref().is_some_and(|current| current == &key) {
                        in_flight = None;
                    }
                    let mut updated = None;
                    if deleting.peek().as_deref() == Some(key.0.as_str()) {
                        continue;
                    }
                    lib_books.with_mut(|list| {
                        if let Some(entry) = list.iter_mut().find(|entry| {
                            entry.path.as_str() == key.0.as_str()
                                && entry.mtime == key.1
                                && entry.size == key.2
                                && !entry.pdf_enriched
                        }) {
                            apply_pdf_enrichment(entry, enrich.as_ref());
                            updated = Some(entry.clone());
                        }
                    });
                    let Some(entry) = updated else {
                        #[cfg(all(debug_assertions, feature = "trace_logs"))]
                        tracing::trace!(path = %key.0, "pdf-enrich: dropped (entry gone / already enriched in list)");
                        continue;
                    };
                    #[cfg(all(debug_assertions, feature = "trace_logs"))]
                    tracing::trace!(path = %key.0, has_cover = entry.cover_url.is_some(), "pdf-enrich: applied + cache_put");
                    done.insert(key.clone());
                    library::cache_put(&entry);
                    lib_recent.with_mut(|list| {
                        if let Some(slot) = list
                            .iter_mut()
                            .find(|item| item.path.as_str() == entry.path.as_str())
                        {
                            *slot = entry.clone();
                        }
                    });
                }
            }
        });
    });
    use_effect(move || {
        let _ = lib_books.read();
        document::eval(
            "window.__kaviLibEnrichObserver&&window.__kaviLibEnrichObserver.refresh&&window.__kaviLibEnrichObserver.refresh();",
        );
    });
}

/// Render the library with its existing App-owned callbacks; installs no hooks.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn view(
    mut state: State,
    mut cfg: Signal<settings::Settings>,
    sort: settings::LibrarySort,
    mut open: Signal<bool>,
    mut resume_attempt: Signal<bool>,
    open_book: Callback<String>,
    deletion: deletion::Control,
) -> Element {
    let refresh_blocked = (state.root)().is_some_and(|(_, root)| {
        (state.deleting)()
            .as_deref()
            .is_some_and(|path| library::backend::path_under(&root, path))
    });
    let folder_owner = (state.root)();
    let folder = folder_owner
        .as_ref()
        .and_then(|(id, _)| (state.folders)().get(id).cloned())
        .unwrap_or_default();
    // A retired Calibre ID may be reused by a physical source; its cursor is never a file path.
    let folder = if folder_owner
        .as_ref()
        .is_some_and(|(_, root)| !library::backend::calibre::is_locator(root))
        && library::backend::calibre::tags::tree::Path::is_cursor(&folder)
    {
        String::new()
    } else {
        folder
    };
    rsx! {
        library_view::LibraryView {
            books: (state.books)(), recent: (state.recent)(),
            error: (state.root)().and_then(|(id, _)| (state.error)().get(&id).cloned()),
            progress: (state.root)().and_then(|(id, _)| (state.progress)().get(&id).copied()),
            folder,
            on_folder: move |f: String| {
                if *state.root.peek() != folder_owner { return; }
                if let Some((id, _)) = state.root.peek().clone() {
                    state.folders.with_mut(|m| { m.insert(id, f.clone()); });
                    library::folder_pos_set(id, &f);
                }
            },
            libs: cfg().libraries.iter().map(|l| library_view::LibTab {
                id: l.id, name: library::backend::uri_display_name(&l.uri), uri: l.uri.clone(),
                available: library::backend::uri_root(&l.uri).is_some(),
            }).collect::<Vec<_>>(),
            active: (state.root)().map(|(id, _)| id),
            on_switch: move |id: u32| state.active.set(Some(id)),
            scanning: (state.root)().is_some_and(|(id, _)| (state.scanning)().contains(&id)),
            refresh_blocked,
            catalogue_pending: (state.root)().is_some_and(|(_, root)| root.starts_with("calibre://")),
            catalogue: (state.root)().and_then(|(id, root)| root.starts_with("calibre://")
                .then(|| cfg.peek().libraries.iter().find(|lib| lib.id == id).cloned()).flatten()),
            on_delete: deletion.select,
            sort,
            on_open: move |path: String| { resume_attempt.set(false); open_book.call(path); },
            on_close: move |()| open.set(false),
            on_refresh: move |()| {
                let blocked = state.root.peek().as_ref().and_then(|(id, root)| {
                    state.deleting.peek().as_deref()
                        .filter(|path| library::backend::path_under(root, path))
                        .map(|_| *id)
                });
                if blocked.is_some() {
                    #[cfg(feature = "perf_metrics")]
                    if let Some(library) = blocked {
                        crate::perf_metrics::record(crate::perf_metrics::Event::LibraryGate {
                            operation: "refresh_blocked", library,
                        });
                    }
                    return;
                }
                if let Some((id, root)) = state.root.peek().as_ref() {
                    if library::backend::calibre::is_locator(root) {
                        library::calibre_catalogue::refresh(*id);
                        return;
                    }
                }
                state.refresh.set((state.refresh)() + 1);
            },
            on_sort: move |v| cfg.with_mut(|c| c.lib_sort = v),
        }
    }
}

pub use calibre::read_search as calibre_read_search;
pub use calibre::recent_view as calibre_recent_view;
pub use calibre::selection as calibre_selection;

const LIB_PDF_ENRICH_OBSERVER_JS: &str = r"
(function(){
  if (window.__kaviLibEnrichObserver && window.__kaviLibEnrichObserver.refresh) {
    window.__kaviLibEnrichObserver.refresh();
    return;
  }
  var state = window.__kaviLibEnrichObserver = {};
  var observer = null;
  function send(path) {
    try {
      dioxus.send(path);
    } catch (_) {}
  }
  function refresh() {
    if (!observer) {
      observer = new IntersectionObserver(function(entries) {
        entries.forEach(function(entry) {
          if (!entry.isIntersecting) {
            return;
          }
          var path = entry.target.getAttribute('data-pdf-enrich');
          if (path) {
            observer.unobserve(entry.target);
            send(path);
          }
        });
      }, {
        root: document.querySelector('.library') || null,
        threshold: 0.01
      });
    }
    observer.disconnect();
    document.querySelectorAll('[data-pdf-enrich]').forEach(function(node) {
      observer.observe(node);
    });
  }
  state.refresh = refresh;
  refresh();
})();
";

fn is_local_pdf_path(path: &str) -> bool {
    !book_loader::is_remote(path)
        && path
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("pdf"))
}

fn pdf_enrich_key(entry: &library::BookEntry) -> Option<(String, u64, u64)> {
    (is_local_pdf_path(&entry.path) && !entry.pdf_enriched)
        .then(|| (entry.path.clone(), entry.mtime, entry.size))
}

fn apply_pdf_enrichment(
    entry: &mut library::BookEntry,
    enrich: Option<&pdf_reader::lib_enrich::PdfEnrich>,
) {
    entry.pdf_enriched = true;
    if let Some(title) = enrich
        .and_then(|data| data.title.as_deref())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        title.clone_into(&mut entry.title);
    }
    if let Some(author) = enrich
        .and_then(|data| data.author.as_deref())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        author.clone_into(&mut entry.authors);
    }
    if let Some(cover) = enrich
        .and_then(|data| data.cover_url.as_deref())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        entry.cover_url = Some(cover.to_owned());
    }
}

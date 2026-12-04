//! Application composition. Hook installers run in this scope, never as components.

mod assets;
mod library;
pub use library::calibre_read_search;
pub use library::calibre_recent_view;
pub use library::calibre_selection;
pub mod modal;
mod overlays;
mod platform;
mod reader;

use dioxus::prelude::*;

use crate::{
    book_loader, book_open, fonts, history, i18n, orientation, paginator_bridge, settings, styles,
    toc, welcome,
};

/// Retry an initial asset-registry borrow collision within the existing error boundary.
#[component]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub(crate) fn Root() -> Element {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    platform::history_close();
    modal::install();
    crate::app_update::install();
    let retries = use_signal(|| 0u32);
    #[cfg(target_os = "android")]
    let updates = rsx! { crate::app_update::UpdatePresentation {} };
    #[cfg(not(target_os = "android"))]
    let updates = rsx! {};
    rsx! {
        ErrorBoundary {
            handle_error: move |errors: ErrorContext| {
                let mut r = retries;
                let n = *r.peek();
                if n < 5 {
                    r.set(n + 1);
                    spawn(async move { errors.clear_errors(); });
                    rsx! {}
                } else {
                    rsx! {
                        div { style: "padding:2rem;font:1rem sans-serif;color:#888",
                            {i18n::tr("error.relaunch")} }
                    }
                }
            },
            App {}
        }
        {updates}
    }
}

#[component]
fn App() -> Element {
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    let render_started = std::time::Instant::now();
    // Registration must precede the entire hook/effect chain to avoid startup races.
    assets::install();
    let cfg = use_signal(settings::load);
    settings::reading_mode::install(cfg);
    #[cfg(target_os = "android")]
    let saved_settings = crate::app_update::checkpoint::use_settings(cfg);
    #[cfg(not(target_os = "android"))]
    use_effect(move || {
        // Ordinary desktop saving has already reported its own result.
        let _reported = settings::save(&cfg());
    });
    use_effect(move || i18n::apply(cfg().language.as_deref()));
    use_effect(move || orientation::apply(cfg().orientation));
    let platform = platform::install(cfg);
    #[cfg(target_os = "android")]
    let font_catalog = fonts::use_catalog((platform.files_access)());
    #[cfg(not(target_os = "android"))]
    let font_catalog = fonts::use_catalog(true);
    let fonts_ready = font_catalog == Some(true);
    #[cfg(target_os = "android")]
    crate::app_update::use_bootstrap(fonts_ready && (platform.files_access)());
    let overlay_alpha = platform.overlay_alpha;

    let toc_open = use_signal(|| false);
    let mut menu_open = use_signal(|| false);
    let mut settings_open = use_signal(|| false);
    let mut lib_open = use_signal(|| false);
    let mut resume_attempt = use_signal(|| false);
    let closing_book = use_signal(|| false);
    let toc_pages = use_signal(toc::TocPages::new);
    let cur_pages = use_signal(paginator_bridge::CurPages::new);
    let ready_page_source = use_signal(|| None::<u64>);
    let fixed_page = use_signal(|| 1_u32);
    let fixed_page_count = use_signal(|| None::<u32>);
    let pdf_find_open = use_signal(|| false);
    let pdf_meta_title = use_signal(|| None::<String>);
    let pdf_meta_author = use_signal(|| None::<String>);
    let pdf_has_text = use_signal(|| true);

    let loaded = use_signal(book_loader::placeholder);
    let backdrop = crate::book_backdrop::install(cfg, loaded);
    crate::book_pdf_view::install(loaded);
    let effective = use_memo(move || backdrop.effective());
    let reader_cfg = use_hook(move || ReadSignal::from(effective));
    let s = reader_cfg();
    let bg_data = use_memo(move || {
        backdrop
            .effective()
            .bg_image
            .as_deref()
            .map(settings::bg_url)
    });
    let mut save_warning = use_signal(|| false);
    use_future(move || async move {
        let mut history = history::writer::subscribe();
        let mut remote = crate::library::backend::smb::cache::writer::subscribe();
        let mut warned = false;
        loop {
            let history_failed = history.borrow_and_update().failures > 0;
            let remote_failed = *remote.borrow_and_update() > 0;
            if (history_failed || remote_failed) && !warned {
                warned = true;
                save_warning.set(true);
            }
            let changed = tokio::select! {
                changed = history.changed() => changed,
                changed = remote.changed() => changed,
            };
            if changed.is_err() {
                break;
            }
        }
    });
    let loading_book = use_signal(|| None::<(String, String)>);
    let load_error = use_signal(|| None::<(String, String)>);
    let pending_page = use_signal(|| book_loader::restore_position(&loaded.peek()).page);
    let pending_scroll = use_signal(|| book_loader::restore_position(&loaded.peek()).scroll);
    let pending_anchor = use_signal(|| book_loader::restore_position(&loaded.peek()).text_anchor);
    let pending_sig = use_signal(|| book_loader::restore_position(&loaded.peek()).layout_sig);
    // Capture restore intent before page events can publish new history.
    let initial_position = use_memo(move || {
        let current = loaded.read();
        let Some(book_loader::BookContent::Reflow(reflow)) = current.content.as_ref() else {
            return None;
        };
        Some((
            reflow.source_id,
            serde_json::json!({
                "source": reflow.source_id.to_string(),
                "page": pending_page.peek().unwrap_or(1).max(1),
                "anchor": pending_anchor.peek().clone(),
                "sig": pending_sig.peek().clone(),
            })
            .to_string(),
        ))
    });
    let book = loaded();
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    {
        use std::sync::atomic::{AtomicU64, Ordering};
        static RENDERS: AtomicU64 = AtomicU64::new(0);
        tracing::trace!(
            render = RENDERS.fetch_add(1, Ordering::Relaxed),
            html_bytes = book.body_html().len(),
            css_bytes = book.book_css().len(),
            payload = ?match book.content.as_ref() {
                Some(book_loader::BookContent::Reflow(reflow)) => Some(std::sync::Arc::as_ptr(reflow)),
                _ => None,
            },
            "App payload snapshot"
        );
    }

    let shelves = library::install(cfg, loaded);
    let opening = book_open::use_open(book_open::Signals {
        settings: cfg,
        loaded,
        loading: loading_book,
        error: load_error,
        page: pending_page,
        fixed_page,
        fixed_page_count,
        scroll: pending_scroll,
        anchor: pending_anchor,
        signature: pending_sig,
        library_open: lib_open,
        books: shelves.books,
        recent: shelves.recent,
        deleting: shelves.deleting,
        skip_recent_refresh: shelves.skip_recent_refresh,
    });
    let open_book = opening.open;
    let cancel_open = opening.cancel;
    let deletion = library::deletion::install(&shelves, cfg, opening.cancel_path);
    let mut startup_opened = use_signal(|| false);
    #[cfg(target_os = "android")]
    let update_wait = crate::app_update::recovery::use_reader_wait();
    use_effect(use_reactive!(|(fonts_ready)| {
        if fonts_ready && !*startup_opened.peek() {
            #[cfg(target_os = "android")]
            if update_wait() || modal::checkpoint_pending() {
                return;
            }
            let target = book_loader::start_target();
            if target
                .as_deref()
                .is_some_and(crate::library::backend::calibre::is_locator)
                && (shelves.recovery)() != library::Recovery::Ready
            {
                return;
            }
            startup_opened.set(true);
            if let Some(path) = target {
                open_book.call(path);
            }
        }
    }));
    #[cfg(target_os = "android")]
    crate::app_update::checkpoint::use_reader(
        cfg,
        loaded,
        loading_book,
        closing_book,
        startup_opened,
        saved_settings,
    );
    let reading = reader::Signals {
        loaded,
        loading_book,
        load_error,
        pending_page,
        pending_scroll,
        pending_anchor,
        pending_sig,
        initial_position,
        toc_pages,
        cur_pages,
        ready_page_source,
        fixed_page,
        fixed_page_count,
        pdf_find_open,
        pdf_meta_title,
        pdf_meta_author,
        pdf_has_text,
    };
    let panels = overlays::Signals {
        toc_open,
        menu_open,
        settings_open,
        lib_open,
        resume_attempt,
        closing_book,
        save_warning,
    };
    let mounted_reflow = reader::install(reader_cfg, &reading, &shelves);
    let source = reader::source::use_source(reader_cfg, &reading, mounted_reflow);

    let is_reflow = book.is_reflow();
    let is_fixed = book.is_fixed();
    let effective_paged = s.paged || is_fixed;
    let effective_two = s.two_col && is_reflow;
    let display_title = if is_fixed {
        pdf_meta_title()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| book.title.clone())
    } else {
        book.title.clone()
    };
    let book_css = use_memo(move || {
        let book = loaded.read();
        let css = book.book_css();
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::trace!(css_bytes = css.len(), "Source CSS materialized");
        rsx! { style { {css} } }
    });
    let mut cls = String::from("reader");
    if s.ui_dark {
        cls.push_str(" ui-dark");
    }
    if s.content_dark {
        cls.push_str(" content-dark");
    }
    if effective_paged {
        cls.push_str(if effective_two {
            " paged cols2"
        } else {
            " paged cols1"
        });
    } else {
        cls.push_str(" scroll");
    }
    let reader_vars = reader::settings_vars(&s, bg_data().as_deref());
    let show_welcome = (!is_reflow && !is_fixed)
        || ((loading_book().is_some() || load_error().is_some()) && !(opening.retaining)())
        || backdrop.loading();
    if show_welcome {
        cls.push_str(" welcome-screen");
    }
    use_effect(use_reactive!(|(show_welcome)| {
        if show_welcome {
            menu_open.set(false);
        }
    }));
    let on_welcome_library = move |()| {
        if loading_book.peek().is_some() {
            cancel_open.call(());
        }
        menu_open.set(false);
        lib_open.set(true);
    };
    let on_welcome_settings = move |()| {
        if loading_book.peek().is_some() {
            cancel_open.call(());
        }
        menu_open.set(false);
        settings_open.set(true);
    };
    let on_welcome_resume = move |()| {
        if loading_book.peek().is_some() || *settings_open.peek() || *lib_open.peek() {
            return;
        }
        match welcome::resume::destination(history::last_book(), !cfg.peek().libraries.is_empty()) {
            welcome::resume::Destination::Book(path) => {
                if crate::library::backend::calibre::is_locator(&path)
                    && *shelves.recovery.peek() != library::Recovery::Ready
                {
                    deletion.select.call(path);
                    return;
                }
                resume_attempt.set(true);
                open_book.call(path);
            }
            welcome::resume::Destination::Library => lib_open.set(true),
            welcome::resume::Destination::Settings => settings_open.set(true),
        }
    };
    #[cfg(target_os = "android")]
    if !(platform.files_access)() {
        return platform::access_gate();
    }
    if !fonts_ready {
        return rsx! { div { style: "position:fixed;inset:0;display:grid;place-items:center;background:#211b14;color:#f4dca0;font:1rem sans-serif;",
            {i18n::tr(if font_catalog == Some(false) { "font.catalog_failed" } else { "font.catalog_loading" })}
        } };
    }

    let view = rsx! {
        style { {styles::READER_CSS.as_str()} }
        style { {styles::CSS} }
        style { {welcome::background_css()} }
        style { {fonts::font_faces()} }
        {book_css()}
        div { class: "bright-overlay", style: "opacity:{overlay_alpha}" }
        div { class: "{cls}", style: "{reader_vars}",
            if !show_welcome {
                {reader::view(&s, &book, &reading, source, toc_open, &display_title)}
            }
            welcome::Welcome {
                active: show_welcome,
                loading: loading_book(), error: load_error().map(|(text, _)| text),
                resume_error: resume_attempt(), blocked: settings_open() || lib_open(),
                on_settings: on_welcome_settings, on_library: on_welcome_library,
                on_resume: on_welcome_resume,
                on_dismiss: move |()| { resume_attempt.set(false); cancel_open.call(()); },
            }
            {overlays::view((cfg, backdrop), &s, &book, &reading, panels, opening, (show_welcome, &display_title))}
            crate::library_view::formats::Overlay { opening, loading: loading_book, error: load_error }
            if backdrop.failed() && !show_welcome {
                div { role: "status", style: "position:fixed;bottom:1rem;left:50%;transform:translateX(-50%);z-index:20;max-width:90%;padding:.6rem;border-radius:.5rem;background:var(--sheet-bg);color:var(--ui-fg);",
                    span { {i18n::tr("book_backdrop.load_failed")} }
                    button { onclick: move |_| backdrop.retry(), {i18n::tr("book_backdrop.retry")} }
                }
            }
            if lib_open() {
                {library::view(shelves, cfg, s.lib_sort, lib_open, resume_attempt, open_book, deletion)}
            }
            library::deletion::Surface { control: deletion }
            library::deletion::calibre::Surface { library_open: lib_open }
        }
    };
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::trace!(
        elapsed_us = render_started.elapsed().as_micros(),
        "App render built"
    );
    view
}

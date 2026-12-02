//! Existing fixed-document opening hooks, installed in the App scope.
use super::super::library;
use super::Signals;
use crate::{book_loader, paginator_anim, pdf_reader, settings};
use dioxus::prelude::*;

#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install(
    cfg: ReadSignal<settings::Settings>,
    signals: &Signals,
    shelves: &library::State,
) {
    let Signals {
        loaded,
        load_error,
        mut pending_page,
        mut fixed_page,
        mut fixed_page_count,
        mut pdf_find_open,
        mut pdf_meta_title,
        mut pdf_meta_author,
        mut pdf_has_text,
        ..
    } = *signals;
    let lib_books = shelves.books;
    let lib_recent = shelves.recent;
    // Subscribe only to readiness, not every paint/animation edit, when opening a PDF.
    let ready = use_memo(move || cfg.read().reading_mode_ready());
    let mut opened_source = use_signal(|| None::<std::sync::Weak<[u8]>>);
    use_effect(move || {
        if !ready() {
            return;
        }
        let loaded_book = loaded();
        let Some(book_loader::BookContent::Fixed(pdf)) = loaded_book.content.as_ref() else {
            opened_source.set(None);
            return;
        };
        // Ready -> Pending -> Ready after a global reset is not a new PDF.
        if opened_source
            .peek()
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
            .is_some_and(|previous| std::sync::Arc::ptr_eq(&previous, &pdf.bytes))
        {
            return;
        }
        let Some(path) = loaded_book.path.clone() else {
            return;
        };
        // A weak allocation identity avoids retaining PDF bytes or accepting a reused address.
        opened_source.set(Some(std::sync::Arc::downgrade(&pdf.bytes)));
        document::eval(pdf_reader::pdfjs_glue_js());
        document::eval(pdf_reader::geometry::GEOMETRY_JS);
        document::eval(pdf_reader::content_bounds::BOUNDS_JS);
        document::eval(pdf_reader::render::RENDER_JS);
        document::eval(pdf_reader::bridge::BRIDGE_JS);
        document::eval(pdf_reader::page_cache::PAGE_CACHE_JS);
        document::eval(pdf_reader::text::TEXT_JS);
        document::eval(pdf_reader::find::FIND_JS);
        document::eval(pdf_reader::zoom::ZOOM_JS);
        document::eval(pdf_reader::find::clear_script());
        document::eval(paginator_anim::PAGINATOR_ANIM_JS);
        document::eval(paginator_anim::gesture::GESTURE_JS);
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        document::eval(paginator_anim::gesture::GESTURE_DEBUG_TRACE_JS);
        document::eval(paginator_anim::slide::SLIDE_JS);
        #[cfg(target_os = "android")]
        document::eval(paginator_anim::curl::CURL_JS);
        // Fixed PDFs have no curl renderer; Curl uses Slide instead.
        let cache_id = pdf_reader::source::cache_id(&path);
        pdf_reader::source::register(cache_id.clone(), pdf.bytes.clone());
        let url = pdf_reader::source::url(&cache_id);
        let requested_page = pdf_reader::bridge::normalize_page(
            (*pending_page.peek()).unwrap_or(1),
            loaded_book.fixed_page_count(),
        );
        pending_page.set(None);
        fixed_page_count.set(None);
        fixed_page.set(requested_page);
        pdf_find_open.set(false);
        pdf_meta_title.set(None);
        pdf_meta_author.set(None);
        pdf_has_text.set(true);
        pdf_reader::open::spawn_open(
            pdf_reader::open::Request {
                path,
                url,
                bytes: pdf.bytes.clone(),
                requested_page,
            },
            pdf_reader::open::Signals {
                settings: cfg,
                loaded,
                load_error,
                fixed_page,
                fixed_page_count,
                pdf_find_open,
                pdf_meta_title,
                pdf_meta_author,
                pdf_has_text,
                lib_books,
                lib_recent,
            },
        );
    });
}

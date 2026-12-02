//! `WebView` asset registration, installed before every other application hook.

use crate::{fonts, pdf_reader, settings, welcome};

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use dioxus::desktop::{use_asset_handler, wry};
#[cfg(any(target_os = "android", target_os = "ios"))]
use dioxus::mobile::{use_asset_handler, wry};

/// Register the existing handlers in their startup order in the App scope.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub(super) fn install() {
    welcome::video::install();
    // Short asset URLs work for large images on Android, unlike CSS data URLs.
    use_asset_handler("kavi-bg", move |request, responder| {
        let asset = if request.uri().path() == welcome::PULL_BACKGROUND_URL {
            Some(("image/png", welcome::PULL_BACKGROUND.to_vec()))
        } else if request.uri().path() == welcome::BANNER_URL {
            Some(("image/png", welcome::BANNER.to_vec()))
        } else {
            settings::bg_asset_response(request.uri().path())
        };
        let Some((mime, bytes)) = asset else {
            responder.respond(
                wry::http::Response::builder()
                    .status(404)
                    .body(Vec::new())
                    .unwrap_or_default(),
            );
            return;
        };
        responder.respond(
            wry::http::Response::builder()
                .header("Content-Type", mime)
                .body(bytes)
                .unwrap_or_default(),
        );
    });
    use_asset_handler("kavi-image", move |request, responder| {
        let response = crate::reflow_resources::response(request.uri().path()).map_or_else(
            || {
                wry::http::Response::builder()
                    .status(404)
                    .header("Cache-Control", "no-store")
                    .body(Vec::new())
            },
            |(mime, bytes)| {
                wry::http::Response::builder()
                    .header("Content-Type", mime)
                    .header("X-Content-Type-Options", "nosniff")
                    .header(
                        "Content-Security-Policy",
                        "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:",
                    )
                    .header("Cache-Control", "no-store")
                    .body(bytes)
            },
        );
        responder.respond(response.unwrap_or_default());
    });
    fonts::install();
    use_asset_handler("kavi-pdfjs", move |request, responder| {
        let resp = pdf_reader::asset::pdfjs_asset_response(request.uri().path()).map_or_else(
            || wry::http::Response::builder().status(404).body(Vec::new()),
            |(mime, bytes)| {
                wry::http::Response::builder()
                    .header("Content-Type", mime)
                    .body(bytes)
            },
        );
        responder.respond(resp.unwrap_or_default());
    });
    use_asset_handler("kavi-pdf", move |request, responder| {
        let resp = pdf_reader::source::response(request.uri().path()).map_or_else(
            || wry::http::Response::builder().status(404).body(Vec::new()),
            |(mime, bytes)| {
                wry::http::Response::builder()
                    .header("Content-Type", mime)
                    .body(bytes)
            },
        );
        responder.respond(resp.unwrap_or_default());
    });
    use_asset_handler("kavi-libpdf", move |request, responder| {
        let resp = pdf_reader::source::lib_response(request.uri().path()).map_or_else(
            || wry::http::Response::builder().status(404).body(Vec::new()),
            |(mime, bytes)| {
                wry::http::Response::builder()
                    .header("Content-Type", mime)
                    // A modified PDF reuses its path-based ID.
                    .header("Cache-Control", "no-store")
                    .body(bytes)
            },
        );
        responder.respond(resp.unwrap_or_default());
    });
    crate::reflow_resources::transport::install();
}

//! kavi-reader — cross-platform reader built on Dioxus.
//!
//! The entry point configures tracing, language and the platform window.
//! Application hooks and surfaces live in [`app`].
//!
//! Run: `cargo run -p kavi-reader-app -- path/to/book.fb2`.
//! Without an argument, resume the last book or show the welcome screen.

mod app;
mod app_update;
mod book_backdrop;
mod book_loader;
mod book_open;
mod book_pdf_view;
mod book_search;
mod font_metrics;
mod fonts;
mod gestures;
mod history;
mod i18n;
mod image_preview;
mod library;
mod library_view;
mod orientation;
mod overlay_dismiss;
mod pagination_cache;
mod paginator;
mod paginator_anim;
mod paginator_bridge;
mod pdf_reader;
#[cfg(feature = "perf_metrics")]
mod perf_metrics;
mod reflow_resources;
mod screen;
mod settings;
mod settings_panel;
mod status_bar;
#[cfg(target_os = "android")]
mod storage;
mod styles;
mod toc;
#[cfg(all(debug_assertions, feature = "trace_logs"))]
mod viewport_probe;
mod welcome;

// Embed translations from `locales/` into the binary (compile time).
rust_i18n::i18n!("locales");

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn main() -> std::io::Result<()> {
    init_tracing();
    // Initial UI language: forced from settings if set, else OS auto-detect.
    i18n::apply(settings::load().language.as_deref());

    // Disable the problematic WebKit DMABUF path, preserving hardware acceleration.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }

    let cfg = dioxus::desktop::Config::new()
        .with_window(
            dioxus::desktop::WindowBuilder::new()
                .with_title("kavi-reader")
                .with_inner_size(dioxus::desktop::LogicalSize::new(1600.0, 900.0))
                .with_resizable(true),
        )
        .with_menu(None);
    #[cfg(feature = "perf_metrics")]
    let cfg = perf_metrics::configure(cfg)?;
    dioxus::LaunchBuilder::desktop()
        .with_cfg(cfg)
        .launch(app::Root);
    Ok(())
}

/// Mobile launch uses the activity's full screen and the existing resize path.
#[cfg(any(target_os = "android", target_os = "ios"))]
fn main() -> std::io::Result<()> {
    init_tracing();
    i18n::apply(settings::load().language.as_deref());
    #[cfg(feature = "perf_metrics")]
    dioxus::LaunchBuilder::mobile()
        .with_cfg(perf_metrics::configure(dioxus::mobile::Config::new())?)
        .launch(app::Root);
    #[cfg(not(feature = "perf_metrics"))]
    dioxus::launch(app::Root);
    Ok(())
}

/// Initialize tracing only in a debug build with `trace_logs`.
#[cfg(all(debug_assertions, feature = "trace_logs"))]
fn init_tracing() {
    let builder = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new("kavi_reader_app=trace,ebook_engine=trace")
            }),
        )
        .with_target(true);
    // Android stdout is block-buffered; stderr delivers sparse traces immediately.
    #[cfg(target_os = "android")]
    builder.with_writer(std::io::stderr).init();
    #[cfg(not(target_os = "android"))]
    builder.init();
    tracing::info!("kavi-reader started (debug + trace_logs)");
}

#[cfg(not(all(debug_assertions, feature = "trace_logs")))]
const fn init_tracing() {}

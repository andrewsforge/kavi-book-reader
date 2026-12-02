//! App localization: translations are embedded at compile time (rust-i18n,
//! see `i18n!` in `main`), and the UI language is auto-detected from the OS
//! (sys-locale) or forced from settings. No per-platform hacks.

/// Translate `key` into the active language, owned. Dioxus nodes/attributes
/// want `String`/`&str`, not the `t!` macro's `Cow`, so we materialize it here
/// and call `i18n::tr("key")` from rsx.
#[must_use]
pub fn tr(key: &str) -> String {
    rust_i18n::t!(key).into_owned()
}

/// UI languages shipped now; more are added later by extending `locales/`.
pub const SUPPORTED: &[&str] = &["en", "ru"];
/// Used when the system language is none of the supported ones.
const FALLBACK: &str = "en";

/// The OS language reduced to a supported locale code, or [`FALLBACK`].
/// `sys-locale` returns tags like `ru-RU`/`en_US`; we keep the primary subtag.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
fn system_locale() -> String {
    sys_locale::get_locale()
        .and_then(|tag| {
            let lang = tag
                .split(['-', '_'])
                .next()
                .unwrap_or_default()
                .to_lowercase();
            SUPPORTED.contains(&lang.as_str()).then_some(lang)
        })
        .unwrap_or_else(|| FALLBACK.to_owned())
}

/// Set the active UI language: the explicit code if it is supported, otherwise
/// auto-detect from the OS. Called at startup and whenever the user changes the
/// language in settings.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn apply(forced: Option<&str>) {
    let locale = forced
        .filter(|code| SUPPORTED.contains(code))
        .map_or_else(system_locale, str::to_owned);
    rust_i18n::set_locale(&locale);
}

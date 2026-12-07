//! Process-scoped fonts shared by the picker, `WebView` and layout.

mod assets;
mod catalog;
mod css;
mod metadata;
pub mod proof;
mod runtime;
mod sfnt;

pub use assets::install;
pub use catalog::Family;
pub use runtime::use_catalog;

use std::sync::OnceLock;

/// Existing persisted preset IDs, kept compatible with previous installations.
pub const PRESETS: &[(&str, &str)] = &[
    ("serif", "font.preset.serif"),
    ("sans", "font.preset.sans"),
    ("mono", "font.preset.mono"),
];

static CATALOG: OnceLock<catalog::Catalog> = OnceLock::new();

/// Available source-specific families, loaded by the startup worker, never here.
#[must_use]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn system_fonts() -> &'static [Family] {
    CATALOG
        .get()
        .map_or(&[], |catalog| catalog.families.as_slice())
}

/// Resolve stable IDs or old names without rewriting saved preferences.
/// Legacy duplicates prefer user fonts, then bundled, then system fonts.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn resolve(id: &str) -> Option<&'static Family> {
    // Persisted preset IDs take precedence over a user family named Serif/Sans/Mono.
    if PRESETS.iter().any(|(preset, _)| *preset == id) {
        return None;
    }
    let families = system_fonts();
    families.iter().find(|family| family.id == id).or_else(|| {
        families
            .iter()
            .filter(|family| family.name.eq_ignore_ascii_case(id))
            .min_by_key(|family| family.source)
    })
}

/// Internal aliases encode the observed font revision and cannot inject CSS.
/// Unknown names retain their stored value but render a safe generic font.
#[must_use]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn stack(id: &str) -> String {
    match id {
        "serif" => preset_stack(&[
            "Georgia",
            "PT Serif",
            "Noto Serif",
            "Times New Roman",
            "serif",
        ]),
        "sans" => preset_stack(&[
            "Helvetica Neue",
            "Arial",
            "Roboto",
            "Noto Sans",
            "-apple-system",
            "Segoe UI",
            "sans-serif",
        ]),
        "mono" => preset_stack(&[
            "DejaVu Sans Mono",
            "Roboto Mono",
            "Menlo",
            "Courier New",
            "monospace",
        ]),
        _ => resolve(id).map_or_else(
            || "serif".into(),
            |family| format!("\"{}\", serif", family.alias),
        ),
    }
}

fn preset_stack(names: &[&str]) -> String {
    names
        .iter()
        .map(|name| {
            if matches!(
                *name,
                "serif" | "sans-serif" | "monospace" | "-apple-system"
            ) {
                (*name).to_owned()
            } else {
                format!(
                    "\"{}\"",
                    resolve(name).map_or(*name, |family| family.alias.as_str())
                )
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Face declarations are computed once with separate descriptors for every face.
#[must_use]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn font_faces() -> &'static str {
    CATALOG.get().map_or("", |catalog| catalog.css.as_str())
}

/// Font environment revision, including native fallback faces, for pagination.
#[must_use]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn revision() -> &'static str {
    CATALOG
        .get()
        .map_or("unavailable", |catalog| catalog.revision.as_str())
}

/// Complete native fallback inventory for snapshot admission, never directory-scan guesses.
#[must_use]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn snapshot_inventory() -> Option<&'static str> {
    CATALOG.get()?.native_inventory.as_deref()
}

/// Whether a persisted selection resolves in the current process.
#[must_use]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn available(id: &str) -> bool {
    PRESETS.iter().any(|(preset, _)| *preset == id) || resolve(id).is_some()
}

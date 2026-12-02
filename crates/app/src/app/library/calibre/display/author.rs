//! Existing drawer and card visuals for one accepted author-local projection.

use super::{grouping::Author, shelf};
use crate::{
    i18n::tr,
    library::backend::calibre::{catalogue::Page, error::Error},
    library_view::CalibreSeriesNavigation,
};
use dioxus::prelude::*;
use std::sync::Arc;

/// Show drawers or the selected series without changing remote membership.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn Body(
    page: Arc<Page>,
    author: Arc<Author>,
    ratio: Option<Result<f64, Error>>,
    show_empty: bool,
    complete: bool,
    filtered: bool,
) -> Element {
    let navigation = use_context::<CalibreSeriesNavigation>();
    let current = navigation.current();
    let selected = current
        .as_ref()
        .and_then(|choice| author.series.iter().find(|series| series.key == choice.key));
    let expired = (!filtered && selected.is_none())
        .then(|| current.clone())
        .flatten();
    use_effect(use_reactive!(|(expired)| {
        if let Some(choice) = expired {
            if navigation.current().as_ref() == Some(&choice) {
                navigation.close();
            }
        }
    }));
    rsx! {
        div { "data-calibre-author-series": author.series.len(),
            if current.is_some() {
                div { "data-calibre-series-books": selected.map_or(0, |series| series.books.len()),
                    if let Some(series) = selected {
                        {shelf(&page, &series.books, ratio, false)}
                    } else {
                        div { class: "lib-empty", role: "status",
                            {tr(if !complete { "calibre.search.incomplete" } else if filtered { "calibre.search.empty" } else { "lib.empty" })}
                        }
                    }
                }
            } else {
                if !author.series.is_empty() {
                    h2 { class: "lib-author-name", {tr("calibre.category.series")} }
                    div { class: "lib-drawers",
                        for series in &author.series {
                            { let key = series.key.clone();
                              let name = series.name.clone();
                              rsx! { button { key: "{series.key}", class: "lib-drawer", r#type: "button",
                                disabled: navigation.blocked(), title: "{series.name}",
                                "data-calibre-series-drawer": true,
                                onclick: move |_| navigation.open(&key, &name),
                                div { class: "lib-drawer-label", span { "{series.name} · {series.books.len()}" } }
                                div { class: "lib-drawer-knob" }
                              } }
                            }
                        }
                    }
                }
                {shelf(&page, &author.books, ratio, show_empty && author.series.is_empty())}
            }
        }
    }
}

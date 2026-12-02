//! API value navigation reuses the existing atomic metadata selection owner.

use super::state::State;
use crate::{
    app::calibre_selection::{self, Snapshot, State as Selection},
    i18n::tr,
    library::{
        backend::calibre::categories::{Cursor, Kind},
        calibre_catalogue::browse::Choice,
    },
};
use dioxus::prelude::*;
use std::sync::Arc;

/// Validate saved selection before showing names or fetching its exact book membership.
#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn Category(cursor: Cursor, selection: Selection, navigation: State) -> Element {
    let state = selection;
    let requested = use_memo(use_reactive!(|(cursor)| calibre_selection::View::Category(
        cursor
    )));
    use_effect(move || {
        if let Some(data) = state.navigation_for(&requested()) {
            if let Some((_, normalized)) = &data.category {
                if navigation.choice.peek().as_ref() != Some(&Choice::Category(normalized.clone()))
                {
                    navigation.select(Choice::Category(normalized.clone()));
                }
            }
        }
    });
    rsx! { div { class: "lib-body", style: "flex-direction:column", "aria-busy": state.loading().to_string(),
        "data-library-unavailable": (state.data().is_none() && !state.loading()).to_string(),
        {state.notice()}
        div { hidden: state.pending(),
            if let Some(data) = state.data() { Contents { data, navigation } }
        }
    } }
}

#[component]
fn Contents(data: Arc<Snapshot>, navigation: State) -> Element {
    let series_navigation = use_context::<super::series::Navigation>();
    let Some((list, cursor)) = &data.category else {
        return rsx! {};
    };
    let parent = cursor.parent();
    let nested = (cursor.kind == Kind::Authors && cursor.value.is_some())
        .then(|| series_navigation.current())
        .flatten();
    let inside_series = nested.is_some();
    let caption = cursor
        .path
        .strip_prefix(cursor.kind.key())
        .unwrap_or_default()
        .trim_start_matches('.');
    rsx! {
        div { class: "lib-folders", "data-calibre-category": cursor.kind.key(),
            div { class: "lib-path",
                if let Some(parent) = parent { button { class: "lib-up", disabled: navigation.blocked(),
                    onclick: move |_| {
                        if inside_series { series_navigation.close(); }
                        else { navigation.select(Choice::Category(parent.clone())); }
                    }, "↑ ", {tr("lib.up")} }
                }
                span { class: "lib-crumb", {cursor.kind.label()},
                    if !caption.is_empty() { " / {caption}" }
                    if let Some(value) = &cursor.value { " / {value.name}" }
                    if let Some(series) = &nested { " / ", {tr("calibre.category.series")}, " / {series.name}" }
                }
            }
            if cursor.value.is_none() {
                if data.matches.is_none() && list.items.is_empty() && list.children.is_empty() { div { class: "lib-empty", {tr("calibre.category.empty")} } }
                div { class: "lib-drawers",
                    for child in &list.children {
                        if data.matches.as_ref().is_none_or(|matches| matches.category_branches.contains(&child.path)) {
                        { let next = Cursor { kind: cursor.kind, path: child.path.clone(), value: None };
                        rsx! { button { key: "{child.path}", class: "lib-drawer", disabled: navigation.blocked(),
                            onclick: move |_| navigation.select(Choice::Category(next.clone())),
                            div { class: "lib-drawer-label", span { "{child.name}" } } div { class: "lib-drawer-knob" }
                        } } } }
                    }
                    for item in &list.items {
                        if data.matches.as_ref().is_none_or(|matches| item_count(matches, cursor.kind, item) > 0) {
                        { let next = Cursor { value: Some(item.value.clone()), ..cursor.clone() };
                        rsx! { button { key: "{item.value.url}:{item.value.name}", class: "lib-drawer", disabled: navigation.blocked(),
                            onclick: move |_| navigation.select(Choice::Category(next.clone())),
                            div { class: "lib-drawer-label", span { "{item.value.name} · ", {data.matches.as_ref().map_or(item.count, |matches| item_count(matches, cursor.kind, item)).to_string()} } } div { class: "lib-drawer-knob" }
                        } } } }
                    }
                }
            }
            if cursor.value.is_some() { {calibre_selection::books(&data, data.matches.is_none())} }
        }
    }
}

fn item_count(
    matches: &crate::library::backend::calibre::catalogue::search::Matches,
    kind: crate::library::backend::calibre::categories::Kind,
    item: &crate::library::backend::calibre::categories::Item,
) -> u64 {
    use crate::library::backend::calibre::categories::Kind;
    match kind {
        Kind::Formats => matches
            .formats
            .get(&item.value.name.to_lowercase())
            .copied()
            .unwrap_or(0),
        Kind::Rating => item
            .score
            .and_then(|score| matches.ratings.get(&score))
            .copied()
            .unwrap_or(0),
        _ => matches.routes.get(&item.value.url).copied().unwrap_or(0),
    }
}

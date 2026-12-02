//! One transient source-owned field for remote scopes and the local Read shelf.

use crate::{i18n::tr, library::calibre_catalogue, settings::LibraryDef};
use dioxus::prelude::*;

/// Switching source/account synchronously yields an empty value, without trusting an effect.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Text {
    source: ReadSignal<LibraryDef>,
    value: Signal<(String, u64, String)>,
}

impl Text {
    pub(super) fn current(self) -> String {
        let source = (self.source)();
        let epoch = calibre_catalogue::revision(source.id).epoch;
        let value = self.value.read();
        if value.0 == source.uri && value.1 == epoch {
            value.2.clone()
        } else {
            String::new()
        }
    }
    pub(super) fn set(mut self, value: String) {
        let source = (self.source)();
        self.value.set((
            source.uri,
            calibre_catalogue::revision(source.id).epoch,
            value,
        ));
    }
}

pub(super) fn install(source: ReadSignal<LibraryDef>) -> Text {
    let mut value = use_signal(|| (String::new(), 0, String::new()));
    use_effect(move || {
        let current = source();
        let epoch = calibre_catalogue::revision(current.id).epoch;
        if value.peek().0 != current.uri || value.peek().1 != epoch {
            value.set((current.uri, epoch, String::new()));
        }
    });
    Text { source, value }
}

#[component]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn Field(text: Text, disabled: bool) -> Element {
    rsx! { div { class: "calibre-search", role: "search",
        label { r#for: "calibre-metadata-search", {tr("calibre.search.label")} }
        input { id: "calibre-metadata-search", r#type: "search", maxlength: "4096", value: text.current(),
            disabled, placeholder: tr("calibre.search.placeholder"), autocomplete: "off", enterkeyhint: "search",
            oninput: move |event| text.set(event.value()) }
        if !text.current().is_empty() { button { r#type: "button", class: "set-btn", disabled,
            onclick: move |_| {
                text.set(String::new());
                document::eval("document.getElementById('calibre-metadata-search')?.focus({'preventScroll':true});");
            }, {tr("calibre.search.clear")} } }
    } }
}

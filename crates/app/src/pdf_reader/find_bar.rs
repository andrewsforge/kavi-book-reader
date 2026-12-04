//! Search bar component for fixed-layout `PDF` documents.

use dioxus::prelude::*;

use crate::{i18n, pdf_reader};

fn highlight(query: &str, page: u32) {
    if let Ok(script) = pdf_reader::find::highlight_script(query, page) {
        document::eval(&script);
    }
}

fn apply_update(
    update: &pdf_reader::find::Update,
    query: &str,
    mut count: Signal<u32>,
    mut current: Signal<u32>,
    mut fixed_page: Signal<u32>,
    fixed_page_count: Signal<Option<u32>>,
    jump: bool,
) {
    count.set(update.count);
    current.set(update.current);
    if let Some(page) = update.page.filter(|_| jump) {
        let page = pdf_reader::bridge::normalize_page(page, *fixed_page_count.peek());
        fixed_page.set(page);
        highlight(query, page);
    }
}

fn start_search(
    query: &str,
    mut count: Signal<u32>,
    mut current: Signal<u32>,
    mut searching: Signal<bool>,
    fixed_page: Signal<u32>,
    fixed_page_count: Signal<Option<u32>>,
) {
    let epoch = crate::app::modal::input_epoch();
    if !crate::app::modal::allows_input(epoch) {
        return;
    }
    let query = query.trim().to_owned();
    if query.is_empty() {
        count.set(0);
        current.set(0);
        searching.set(false);
        document::eval(pdf_reader::find::clear_script());
        return;
    }
    spawn(async move {
        if !crate::app::modal::allows_input(epoch) {
            return;
        }
        count.set(0);
        current.set(0);
        searching.set(true);
        let Ok(script) = pdf_reader::find::search_script(&query) else {
            searching.set(false);
            return;
        };
        let mut eval = document::eval(&script);
        let mut jumped = false;
        while let Ok(reply) = eval.recv::<String>().await {
            if reply.is_empty() {
                break;
            }
            let Some(update) = pdf_reader::find::parse_update(&reply) else {
                continue;
            };
            let done = update.done;
            let should_jump = !jumped && update.page.is_some();
            apply_update(
                &update,
                &query,
                count,
                current,
                fixed_page,
                fixed_page_count,
                should_jump && crate::app::modal::allows_input(epoch),
            );
            if should_jump {
                jumped = true;
            }
            if done {
                break;
            }
        }
        searching.set(false);
    });
}

fn step_match(
    next: bool,
    query: String,
    count: Signal<u32>,
    current: Signal<u32>,
    fixed_page: Signal<u32>,
    fixed_page_count: Signal<Option<u32>>,
) {
    let epoch = crate::app::modal::input_epoch();
    if query.trim().is_empty() || !crate::app::modal::allows_input(epoch) {
        return;
    }
    spawn(async move {
        if !crate::app::modal::allows_input(epoch) {
            return;
        }
        let script = if next {
            pdf_reader::find::next_script()
        } else {
            pdf_reader::find::prev_script()
        };
        let mut eval = document::eval(script);
        while let Ok(reply) = eval.recv::<String>().await {
            if reply.is_empty() {
                break;
            }
            if let Some(update) = pdf_reader::find::parse_update(&reply) {
                apply_update(
                    &update,
                    &query,
                    count,
                    current,
                    fixed_page,
                    fixed_page_count,
                    crate::app::modal::allows_input(epoch),
                );
                break;
            }
        }
    });
}

/// Fixed-layout `PDF` search bar.
///
/// The component owns its transient search UI state and delegates page navigation
/// to the Rust fixed-page signal. Rendering remains driven by the existing fixed
/// page bridge.
#[component]
pub fn PdfFindBar(
    mut open: Signal<bool>,
    fixed_page: Signal<u32>,
    fixed_page_count: Signal<Option<u32>>,
) -> Element {
    let mut query = use_signal(String::new);
    let mut count = use_signal(|| 0_u32);
    let mut current = use_signal(|| 0_u32);
    let mut searching = use_signal(|| false);

    let query_text = query();
    let count_value = count();
    let status = if query_text.trim().is_empty() {
        String::new()
    } else if searching() {
        i18n::tr("search.searching")
    } else if count_value == 0 {
        i18n::tr("search.none")
    } else {
        format!("{} / {}", current(), count_value)
    };

    rsx! {
        div { class: "pdf-find-bar",
            input {
                class: "pdf-find-input",
                r#type: "search",
                value: "{query_text}",
                placeholder: i18n::tr("search.placeholder"),
                oninput: move |e| {
                    if crate::app::modal::allows_input(crate::app::modal::input_epoch()) { query.set(e.value()); }
                },
                onkeydown: move |e| {
                    if e.key() == Key::Enter {
                        start_search(
                            query.peek().as_str(),
                            count,
                            current,
                            searching,
                            fixed_page,
                            fixed_page_count,
                        );
                    }
                },
            }
            button {
                title: i18n::tr("search.run"),
                onclick: move |_| {
                    start_search(
                        query.peek().as_str(),
                        count,
                        current,
                        searching,
                        fixed_page,
                        fixed_page_count,
                    );
                },
                "↵"
            }
            button {
                title: i18n::tr("search.prev"),
                disabled: count_value == 0,
                onclick: move |_| {
                    step_match(
                        false,
                        query.peek().as_str().to_owned(),
                        count,
                        current,
                        fixed_page,
                        fixed_page_count,
                    );
                },
                "‹"
            }
            button {
                title: i18n::tr("search.next"),
                disabled: count_value == 0,
                onclick: move |_| {
                    step_match(
                        true,
                        query.peek().as_str().to_owned(),
                        count,
                        current,
                        fixed_page,
                        fixed_page_count,
                    );
                },
                "›"
            }
            span { class: "pdf-find-count", "{status}" }
            button {
                title: i18n::tr("search.close"),
                onclick: move |_| {
                    if !crate::app::modal::allows_input(crate::app::modal::input_epoch()) { return; }
                    open.set(false);
                    query.set(String::new());
                    count.set(0);
                    current.set(0);
                    searching.set(false);
                    document::eval(pdf_reader::find::clear_script());
                },
                "×"
            }
        }
    }
}

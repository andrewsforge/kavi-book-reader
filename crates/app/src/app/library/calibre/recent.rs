//! Recent cards show only metadata revalidated for the current source/account.

pub mod search;

use crate::{
    i18n::tr,
    library::{
        backend::calibre::{
            client::session::Session, covers, download, error::Error, identity::Locator,
            metadata::Record,
        },
        calibre_catalogue::{self, Revision},
        BookEntry,
    },
    library_view::shelf::BookCard,
    settings::LibraryDef,
};
use dioxus::prelude::*;
use std::sync::Arc;
use tokio::sync::Semaphore;

static ACCESS: Semaphore = Semaphore::const_new(4);
/// Same-session authorization and metadata; never persisted as an access grant.
pub struct Verified {
    owner: Owner,
    session: Session,
    record: Record,
    cached: Arc<crate::library::backend::calibre::metadata::search::cache::Cached>,
}
#[derive(Clone, PartialEq, Eq)]
struct Owner {
    source: LibraryDef,
    revision: Revision,
    path: String,
    retry: u64,
}

#[component]
/// Visible-only access checks; authorization errors never expose stored titles or covers.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn Card(
    entry: BookEntry,
    source: ReadSignal<LibraryDef>,
    #[props(default)] authorized: Option<Arc<Verified>>,
) -> Element {
    let opening = use_context::<crate::book_open::Actions>();
    let deletion = use_context::<crate::app::library::deletion::calibre::Control>();
    let mut visible = use_signal(|| false);
    let mut size = use_signal(|| None::<covers::Size>);
    let mut retry = use_signal(|| 0_u64);
    let path = use_memo(use_reactive!(|(entry)| entry.path));
    let owner = use_memo(move || Owner {
        source: source(),
        revision: calibre_catalogue::revision(source().id),
        path: path(),
        retry: retry(),
    });
    let metadata = use_resource(move || {
        let owner = owner();
        let visible = visible();
        let authorized = authorized
            .as_ref()
            .filter(|value| {
                value.owner.source == owner.source
                    && value.owner.revision == owner.revision
                    && value.owner.path == owner.path
            })
            .cloned();
        async move {
            let result = if !visible || owner.revision.changing {
                None
            } else if let Some(verified) = authorized {
                Some(Ok(verified))
            } else {
                Some(verify(&owner).await)
            };
            (owner, result)
        }
    });
    use_effect(move || {
        let now = owner();
        if let Some((captured, Some(Ok(verified)))) = metadata.read().as_ref() {
            if *captured == now && !now.revision.changing {
                crate::history::writer::save_calibre_search(
                    &now.path,
                    Arc::clone(&verified.cached),
                );
            }
        }
    });
    let cover = use_resource(move || {
        let current = owner();
        let size = size();
        let verified = metadata
            .read()
            .as_ref()
            .filter(|(captured, _)| *captured == current)
            .and_then(|(_, result)| result.as_ref())
            .and_then(|result| result.as_ref().ok())
            .map(Arc::clone);
        async move {
            let result = if let (Some(verified), Some(size)) = (verified, size) {
                covers::fetch(&verified.session, &verified.record, size).await
            } else {
                Ok(None)
            };
            (current, result)
        }
    });
    let current = owner();
    let read = metadata.read();
    let status = read
        .as_ref()
        .filter(|(captured, _)| *captured == current && !current.revision.changing)
        .and_then(|(_, result)| result.as_ref());
    let verified = status.and_then(|result| result.as_ref().ok());
    let error = status.and_then(|result| result.as_ref().err());
    let cover_failed = cover
        .read()
        .as_ref()
        .filter(|(captured, _)| *captured == current)
        .is_some_and(|(_, result)| result.is_err());
    let mut card = verified.map_or_else(
        || BookEntry {
            title: tr("calibre.book"),
            authors: String::new(),
            series: String::new(),
            series_num: None,
            cover_url: None,
            ..entry.clone()
        },
        |verified| verified.record.card.clone(),
    );
    card.last_open = entry.last_open;
    if verified.is_some() {
        if let Some((_, Ok(url))) = cover
            .read()
            .as_ref()
            .filter(|(captured, _)| *captured == current)
        {
            card.cover_url.clone_from(url);
        }
    }
    let caption = verified.map(|verified| {
        (
            verified.record.card.title.clone(),
            verified.record.card.authors.clone(),
        )
    });
    rsx! {
        div { class: "calibre-recent", "data-calibre-access": if verified.is_some() { "allowed" } else if error.is_some() { "unavailable" } else { "pending" },
            BookCard { entry: card, anchor: None, readonly: true, deletable: verified.is_some(), preview_active: visible(),
                opened: Some(crate::library_view::format_opened(entry.last_open)), cover_error: error.is_some() || cover_failed,
                on_cover_visible: move |value| { if value != *visible.peek() { visible.set(value); } },
                on_cover_size: move |(width, height)| {
                    spawn(async move {
                        let ratio = document::eval("return window.devicePixelRatio;").join::<f64>().await;
                        if let Ok(ratio) = ratio { size.set(covers::Size::from_css(width, height, ratio)); }
                    });
                },
                on_open: move |path: String| { if let Some((title, author)) = &caption { opening.open_named.call((path, title.clone(), author.clone())); } },
                on_delete: deletion.select
            }
            if let Some(error) = error {
                div { role: "alert", class: "lib-test-err", {error.message()} }
                button { class: "set-btn", onclick: move |_| retry.set(retry()+1), {tr("calibre.retry")} }
            } else if cover_failed {
                button { class: "set-btn", onclick: move |_| retry.set(retry()+1), {tr("calibre.retry")} }
            } else if verified.is_none() { div { role: "status", {tr("calibre.access_check")} } }
        }
    }
}

async fn verify(owner: &Owner) -> Result<Arc<Verified>, Error> {
    let key = Locator::parse(&owner.path)?;
    if key.uuid.is_none() || key.source.locator() != owner.source.uri {
        return Err(Error::SourceChanged);
    }
    let _permit = ACCESS.acquire().await.map_err(|_| Error::Busy)?;
    #[cfg(feature = "perf_metrics")]
    crate::perf_metrics::record(crate::perf_metrics::Event::LibraryCatalog {
        operation: "calibre_access_check",
        rows: 1,
    });
    let (session, record) = download::metadata(&key, std::slice::from_ref(&owner.source)).await?;
    let cached = record.search.cached();
    Ok(Arc::new(Verified {
        owner: owner.clone(),
        session,
        record,
        cached,
    }))
}

impl PartialEq for Verified {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

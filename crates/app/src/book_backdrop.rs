//! Current-book appearance ownership, inheritance and captured editing destination.

pub use crate::history::background::reading::Edit as ReadingEdit;

use dioxus::prelude::*;

use crate::{
    book_loader::LoadedBook,
    history::{
        background::{Image, Overrides},
        writer::Source,
    },
    settings::Settings,
};

type Identity = (String, Source);

#[derive(Clone, Default)]
struct Loaded {
    path: Option<String>,
    value: Overrides,
    failed: bool,
}

/// A captured editing destination guards asynchronous background imports.
#[derive(Clone, PartialEq, Eq)]
pub enum Destination {
    /// Edit the current shared defaults.
    Global,
    /// Edit one captured history path and source generation.
    Book(Identity),
}

impl Destination {
    // Refreshing the same book's bytes does not change its editing destination.
    fn same_scope(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Global, Self::Global) => true,
            (Self::Book((left, _)), Self::Book((right, _))) => left == right,
            _ => false,
        }
    }
}

/// One explicitly edited backdrop field.
pub enum Edit {
    /// A CSS paper color.
    Color(String),
    /// A gallery identifier or explicit no-image choice.
    Image(Option<String>),
    /// A light/dark content presentation choice.
    Dark(bool),
}

/// Copyable handles to the App-owned current-book settings, not a book catalogue.
#[derive(Clone, Copy, PartialEq)]
pub struct State {
    global: Signal<Settings>,
    identity: Memo<Option<Identity>>,
    loaded: Signal<Loaded>,
    scope: Signal<bool>,
    retry_lookup: Callback<()>,
    import_error: Signal<bool>,
}

/// Install one cancelable lookup per source identity, sharing the history writer.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn install(global: Signal<Settings>, book: Signal<LoadedBook>) -> State {
    let identity = use_memo(move || {
        let book = book.read();
        Some((
            book.appearance_key()?,
            crate::history::writer::source(&book)?,
        ))
    });
    let mut loaded = use_signal(Loaded::default);
    let mut scope = use_signal(|| true);
    let mut import_error = use_signal(|| false);
    let book_path = use_memo(move || identity().map(|(path, _)| path));
    use_effect(move || {
        scope.set(book_path().is_some());
        import_error.set(false);
    });
    let mut lookup = use_resource(move || {
        let path = book_path();
        async move {
            let owner = path?;
            let path = owner.clone(); // The blocking reader owns this captured key.
            let result =
                tokio::task::spawn_blocking(move || crate::history::background::load(&path))
                    .await
                    .map_err(|error| error.to_string())
                    .and_then(|result| result.map_err(|error| error.to_string()));
            Some((owner, result))
        }
    });
    use_effect(move || {
        let reply = lookup.read();
        let Some(Some((owner, result))) = reply.as_ref() else {
            return;
        };
        if book_path.peek().as_ref() != Some(owner) {
            return;
        }
        if loaded.peek().path.as_ref() == Some(owner) && !loaded.peek().failed {
            return;
        }
        loaded.set(Loaded {
            path: Some(owner.clone()), // Metadata belongs to the book, not a parsed generation.
            value: result.as_ref().cloned().unwrap_or_default(),
            failed: result.is_err(),
        });
    });
    let retry_lookup = use_callback(move |()| lookup.restart());
    State {
        global,
        identity,
        loaded,
        scope,
        retry_lookup,
        import_error,
    }
}

impl State {
    /// Effective reader settings; loading addressed metadata fences initial layout.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn effective(self) -> Settings {
        let mut value = (self.global)();
        let loaded = self.loaded.read();
        if loaded.path.is_some()
            && loaded.path == (self.identity)().map(|(path, _)| path)
            && !loaded.failed
        {
            loaded.value.apply(&mut value);
        }
        if self.loading() {
            value.reading_mode = crate::settings::reading_mode::Initialization::Pending;
        }
        value
    }

    /// Values displayed in the explicitly selected reading editing scope.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn editing(self) -> Settings {
        if self.editing_book() {
            self.effective()
        } else {
            (self.global)()
        }
    }

    /// Whether this source has an available loaded override record.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn ready(self) -> bool {
        let loaded = self.loaded.read();
        loaded.path.is_some()
            && loaded.path == (self.identity)().map(|(path, _)| path)
            && !loaded.failed
    }

    /// Only unresolved lookup fences initial reading; errors use explicit global fallback.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn loading(self) -> bool {
        self.has_book() && !self.ready() && !self.failed()
    }

    /// Whether a readable book is currently open, never the last closed book.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn has_book(self) -> bool {
        (self.identity)().is_some()
    }

    /// Whether the backdrop controls currently edit this book instead of globals.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn editing_book(self) -> bool {
        (self.scope)() && self.has_book()
    }

    /// Select an explicit backdrop editing scope without creating an override.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn set_scope(mut self, book: bool) {
        self.scope.set(book);
        self.import_error.set(false);
    }

    /// Report lookup failure without treating corrupted metadata as a new record.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn failed(self) -> bool {
        let loaded = self.loaded.read();
        loaded.path == (self.identity)().map(|(path, _)| path) && loaded.failed
    }

    /// Retry only the current addressed lookup after a storage failure.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn retry(self) {
        self.retry_lookup.call(());
    }

    /// Capture the identity and scope before opening an asynchronous file picker.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn destination(self) -> Option<Destination> {
        if !self.editing_book() {
            return Some(Destination::Global);
        }
        self.ready()
            .then(|| (self.identity)().map(Destination::Book))
            .flatten()
    }

    /// Apply an imported background only while its captured destination is current.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn imported(mut self, destination: &Destination, image: String) {
        if self
            .destination()
            .as_ref()
            .is_some_and(|current| destination.same_scope(current))
        {
            self.import_error.set(false);
            self.edit(Edit::Image(Some(image)));
        }
    }

    /// Surface import failure only to the editing destination that requested it.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn import_failed(mut self, destination: &Destination) {
        if self
            .destination()
            .as_ref()
            .is_some_and(|current| destination.same_scope(current))
        {
            self.import_error.set(true);
        }
    }

    /// Whether the active backdrop editor's last image import failed.
    #[must_use]
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn has_import_error(self) -> bool {
        (self.import_error)()
    }

    /// Apply one field immediately and enqueue only this book's metadata when scoped.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn edit(mut self, edit: Edit) {
        let dark = self.editing().content_dark;
        if !self.editing_book() {
            self.global.with_mut(|value| match edit {
                Edit::Color(color) => {
                    if dark {
                        value.bg_color_dark = color;
                    } else {
                        value.bg_color = color;
                    }
                }
                Edit::Image(image) => value.bg_image = image,
                Edit::Dark(dark) => value.content_dark = dark,
            });
            return;
        }
        let Some(Destination::Book(owner)) = self.destination() else {
            return;
        };
        let mut loaded = self.loaded.peek().clone(); // One owned changed record for the writer.
        match edit {
            Edit::Color(color) => {
                if dark {
                    loaded.value.dark_color = Some(color);
                } else {
                    loaded.value.color = Some(color);
                }
            }
            Edit::Image(image) => {
                loaded.value.image = Some(image.map_or(Image::None, Image::Selected));
            }
            Edit::Dark(dark) => loaded.value.dark = Some(dark),
        }
        crate::history::writer::save_background(&owner.0, owner.1, &loaded.value);
        self.loaded.set(loaded);
    }

    /// Edit one typed preference in the same captured scope as the backdrop controls.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn edit_reading(mut self, edit: ReadingEdit) {
        if !self.editing_book() {
            self.global.with_mut(|settings| edit.apply(settings));
            return;
        }
        let Some(Destination::Book(owner)) = self.destination() else {
            return;
        };
        let mut loaded = self.loaded.peek().clone(); // The writer owns this changed addressed record.
        edit.store(&mut loaded.value.reading);
        crate::history::writer::save_background(&owner.0, owner.1, &loaded.value);
        self.loaded.set(loaded);
    }

    /// Return this book's reading appearance to live defaults, retaining history and PDF fit.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(crate) fn inherit(mut self) {
        let Some(Destination::Book(owner)) = self.destination() else {
            return;
        };
        let mut loaded = self.loaded.peek().clone();
        loaded.value = Overrides::default();
        crate::history::writer::save_background(&owner.0, owner.1, &loaded.value);
        self.loaded.set(loaded);
    }
}

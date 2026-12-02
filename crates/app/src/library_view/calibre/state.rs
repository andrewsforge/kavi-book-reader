//! Mounted navigation acknowledges only completed root-owned source writes.

use crate::{
    library::{
        backend::calibre::{error::Error, source::Source},
        calibre_catalogue::{
            self,
            browse::{self, Choice},
        },
    },
    settings::{LibraryDef, LibrarySort},
};
use dioxus::core::Task;
use dioxus::prelude::*;

struct Restoration {
    uri: String,
    result: Option<Result<Choice, Error>>,
}

/// One mounted source's acknowledged choice, storage notice and owned UI waiter.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct State {
    pub choice: Signal<Option<Choice>>,
    pub error: Signal<Option<Error>>,
    pub source: ReadSignal<LibraryDef>,
    owner: Signal<String>,
    waiter: Signal<Option<Task>>,
    pending: Signal<bool>,
    generation: Signal<u64>,
    loaded: Resource<Restoration>,
}

/// Restore exactly one URI, never global physical sorting or another ID's cursor.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) fn install(
    source: ReadSignal<LibraryDef>,
    legacy: LibrarySort,
    folder: String,
) -> State {
    let mut choice = use_signal(|| None::<Choice>);
    let mut error = use_signal(|| None::<Error>);
    let mut waiter = use_signal(|| None::<Task>);
    let mut pending = use_signal(|| false);
    let mut generation = use_signal(|| 0_u64);
    let initial = use_memo(use_reactive!(|(legacy, folder)| (legacy, folder)));
    let mut owner = use_signal(|| source().uri);
    let loaded = use_resource(move || {
        let uri = source().uri;
        let waiting = browse::committing();
        let legacy = initial(); // The worker captures the current source's small migration input.
        async move {
            if waiting {
                return Restoration { uri, result: None };
            }
            let captured = uri.clone(); // The result carries its exact storage owner, independent of changed props.
            Restoration {
                uri: captured,
                result: Some(
                    tokio::task::spawn_blocking(move || {
                        let value = Choice::legacy(&Source::parse(&uri)?, legacy.0, &legacy.1);
                        browse::restore(&uri, &value)
                    })
                    .await
                    .map_err(|_| Error::Storage)
                    .and_then(|result| result),
                ),
            }
        }
    });
    use_effect(move || {
        let current = source().uri;
        if *owner.peek() != current {
            generation.with_mut(|value| *value = value.wrapping_add(1));
            pending.set(false);
            if let Some(task) = waiter.take() {
                task.cancel();
            }
            owner.set(current.clone());
            choice.set(None);
            error.set(None);
        }
        if choice.peek().is_some() {
            return;
        }
        if let Some(restored) = loaded
            .read()
            .as_ref()
            .filter(|restored| restored.uri == current)
        {
            let Some(result) = &restored.result else {
                return;
            };
            match result {
                Ok(value) => {
                    choice.set(Some(value.clone()));
                }
                Err(failure) => error.set(Some(*failure)),
            }
        }
    });
    let mut dropped = waiter;
    use_drop(move || {
        if let Some(task) = dropped.take() {
            task.cancel();
        }
    });
    State {
        choice,
        error,
        source,
        owner,
        waiter,
        pending,
        generation,
        loaded,
    }
}

impl State {
    /// Source changes hide old navigation synchronously, before reset effects run.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn current(self) -> Option<Choice> {
        let source = (self.source)();
        if *self.owner.read() != source.uri {
            return None;
        }
        (self.choice)()
    }
    /// Navigation stays disabled during storage failure, source changes or pending writes.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn blocked(self) -> bool {
        *self.owner.read() != (self.source)().uri
            || (self.current().is_none() && *self.error.read() != Some(Error::Navigation))
            || self.saving()
    }

    /// Retry and navigation share the complete write/acknowledgement barrier.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn saving(self) -> bool {
        *self.pending.read()
            || browse::committing()
            || calibre_catalogue::revision((self.source)().id).changing
    }

    /// Retry a failed initial read without destroying the stored row.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn retry(mut self) {
        if self.saving() {
            return;
        }
        browse::retry_notice(&self.source.peek().uri);
        self.error.set(None);
        self.loaded.restart();
    }

    /// Change the UI only after the addressed storage write has completed.
    #[cfg_attr(
        all(debug_assertions, feature = "trace_logs"),
        tracing::instrument(skip_all)
    )]
    pub(super) fn select(mut self, next: Choice) {
        if self.blocked() || self.choice.peek().as_ref() == Some(&next) {
            return;
        }
        let uri = self.source.peek().uri.clone();
        let result = browse::persist(uri.clone(), next.clone()); // Root and UI waiter own this small choice independently.
        let receive = match result {
            Ok(receive) => receive,
            Err(error) => {
                self.error.set(Some(error));
                return;
            }
        };
        self.error.set(None);
        if let Some(task) = self.waiter.take() {
            task.cancel();
        }
        self.generation
            .with_mut(|value| *value = value.wrapping_add(1));
        let generation = *self.generation.peek();
        self.pending.set(true);
        let task = spawn(async move {
            let result = receive.await.unwrap_or(Err(Error::Storage));
            if self.source.peek().uri != uri || *self.generation.peek() != generation {
                return;
            }
            match result {
                Ok(()) => {
                    self.choice.set(Some(next));
                    self.error.set(None);
                }
                Err(error) => self.error.set(Some(error)),
            }
            self.pending.set(false);
        });
        self.waiter.set(Some(task));
    }
}

//! Safe JNI bootstrap for the one ordered package and native-journal lane.

mod journal;

pub(super) use journal::JournalCommand;

use super::{error::Error, initialization::MAX_RESPONSE_BYTES};
use dioxus::mobile::wry::JniHandle;
use jni::{
    objects::{GlobalRef, JClass, JObject, JString, JValue, WeakRef},
    JNIEnv, JavaVM,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use tokio::sync::{oneshot, SemaphorePermit};

struct Handles {
    vm: JavaVM,
    context: GlobalRef,
    loader: GlobalRef,
    activity: Option<WeakRef>,
}

/// Commands admitted through the same bounded JNI lane.
pub(super) enum Query {
    Initialize,
    Journal(JournalCommand),
    /// A foreground continuation sample or an explicitly requested Android permission prompt.
    Continuation {
        request_permission: bool,
    },
}

/// Execute a typed package or journal command outside both UI threads.
///
/// The application root drains dispatch and worker joins even if the caller
/// cancels. The same permit follows queued dispatch, the JNI callback and the
/// package worker until actual completion; cancellation suppresses publication.
///
/// # Errors
/// Reports native/bootstrap/worker failure or invalid package metadata without
/// exposing raw JNI exception text. No raw NDK pointers or new unsafe code are used.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub(super) async fn execute<T: Send + 'static>(
    command: Query,
    decode: fn(&str) -> Result<T, Error>,
    current: Arc<AtomicBool>,
    permit: SemaphorePermit<'static>,
    deadline: Instant,
) -> Result<T, Error> {
    let window = matches!(command, Query::Continuation { .. });
    let (handles, permit) = bootstrap(Arc::clone(&current), permit, deadline, window).await?;
    tokio::task::spawn_blocking(move || {
        // Cancellation cannot interrupt an in-flight Binder call. Keep its slot
        // until the closure exits instead of allowing an unbounded retry queue.
        let _permit = permit;
        check_current(&current, deadline)?;
        let result = read(handles, &command, decode, deadline);
        check_current(&current, deadline)?;
        result
    })
    .await
    .map_err(|_| Error::Worker)?
}

async fn bootstrap(
    current: Arc<AtomicBool>,
    permit: SemaphorePermit<'static>,
    deadline: Instant,
    window: bool,
) -> Result<(Handles, SemaphorePermit<'static>), Error> {
    let deadline = deadline.min(Instant::now() + Duration::from_secs(5));
    let (send, receive) = oneshot::channel();
    // Wry's bounded dispatch pipe can block while enqueueing. The root owns this
    // dispatch join as well; the caller's admission deadline never blocks the UI.
    tokio::task::spawn_blocking(move || {
        if let Err(error) = check_current(&current, deadline) {
            if send.send(Err(error)).is_err() {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::debug!("Installed-package dispatch owner is no longer waiting");
            }
            return;
        }
        JniHandle.exec(move |env, activity, _webview| {
            let result = check_current(&current, deadline).and_then(|()| {
                let result = env
                    .with_local_frame(16, |env| handles(env, activity, window))
                    .map_err(Error::from);
                if result.is_err() {
                    env.exception_clear().map_err(Error::from).and(result)
                } else {
                    result
                }
            });
            // A timed-out receiver cannot release a still-queued callback's slot.
            // Successful delivery transfers the same permit into the native worker.
            let result = result.map(|handles| (handles, permit));
            if send.send(result).is_err() {
                #[cfg(all(debug_assertions, feature = "trace_logs"))]
                tracing::debug!("Installed-package bootstrap discarded after its deadline");
            }
        });
    })
    .await
    .map_err(|_| Error::Worker)?;
    let result = tokio::time::timeout_at(tokio::time::Instant::from_std(deadline), receive)
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(|_| Error::Bridge)?;
    if Instant::now() >= deadline {
        Err(Error::Timeout)
    } else {
        result
    }
}

fn check_current(current: &AtomicBool, deadline: Instant) -> Result<(), Error> {
    if !current.load(Ordering::Acquire) {
        Err(Error::Cancelled)
    } else if Instant::now() >= deadline {
        Err(Error::Timeout)
    } else {
        Ok(())
    }
}

fn handles(
    env: &mut JNIEnv<'_>,
    activity: &JObject<'_>,
    window: bool,
) -> Result<Handles, jni::errors::Error> {
    if activity.is_null() {
        return Err(jni::errors::Error::NullPtr("application activity"));
    }
    let context = env
        .call_method(
            activity,
            "getApplicationContext",
            "()Landroid/content/Context;",
            &[],
        )?
        .l()?;
    if context.is_null() {
        return Err(jni::errors::Error::NullPtr("application context"));
    }
    let loader = env
        .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
        .l()?;
    if loader.is_null() {
        return Err(jni::errors::Error::NullPtr("application context or loader"));
    }
    Ok(Handles {
        vm: env.get_java_vm()?,
        context: env.new_global_ref(context)?,
        loader: env.new_global_ref(loader)?,
        activity: if window {
            env.new_weak_ref(activity)?
        } else {
            None
        },
    })
}

fn read<T>(
    handles: Handles,
    command: &Query,
    decode: fn(&str) -> Result<T, Error>,
    deadline: Instant,
) -> Result<T, Error> {
    let Handles {
        vm,
        context,
        loader,
        activity,
    } = handles;
    let mut env = vm.attach_current_thread()?;
    let result = env.with_local_frame(16, |env| {
        query(
            env,
            context.as_obj(),
            loader.as_obj(),
            activity.as_ref(),
            command,
            deadline,
        )
    });
    let result = if result.is_err() {
        env.exception_clear().map_err(Error::from).and(result)
    } else {
        result
    };
    // Release global handles while this worker is still attached to the VM.
    drop(activity);
    drop(loader);
    drop(context);
    decode(&result?)
}

fn query(
    env: &mut JNIEnv<'_>,
    context: &JObject<'_>,
    loader: &JObject<'_>,
    activity: Option<&WeakRef>,
    command: &Query,
    deadline: Instant,
) -> Result<String, Error> {
    let name = env.new_string("app.kavi.reader.update.UpdateBridge")?;
    let class: JClass = env
        .call_method(
            loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&name)],
        )?
        .l()?
        .into();
    let (value, limit) = match command {
        Query::Initialize => (
            env.call_static_method(
                &class,
                "initialize",
                "(Landroid/content/Context;)Ljava/lang/String;",
                &[JValue::Object(context)],
            )?
            .l()?,
            MAX_RESPONSE_BYTES,
        ),
        Query::Journal(command) => (
            journal::call(env, &class, context, command, deadline)?,
            9216,
        ),
        Query::Continuation { request_permission } => {
            let activity = activity
                .ok_or(Error::NotificationUnavailable)?
                .upgrade_local(env)?
                .ok_or(Error::NotificationUnavailable)?;
            if Instant::now() >= deadline {
                return Err(Error::Timeout);
            }
            (
                env.call_static_method(
                    &class,
                    "updateContinuation",
                    "(Landroid/app/Activity;Z)Ljava/lang/String;",
                    &[
                        JValue::Object(&activity),
                        JValue::Bool(u8::from(*request_permission)),
                    ],
                )?
                .l()?,
                1024,
            )
        }
    };
    if value.is_null() {
        return Err(Error::InvalidResponse);
    }
    let length = env.call_method(&value, "length", "()I", &[])?.i()?;
    if usize::try_from(length).map_or(true, |length| length == 0 || length > limit) {
        return Err(Error::InvalidResponse);
    }
    let value = JString::from(value);
    let payload: String = env.get_string(&value)?.into();
    if payload.len() > limit {
        return Err(Error::InvalidResponse);
    }
    Ok(payload)
}

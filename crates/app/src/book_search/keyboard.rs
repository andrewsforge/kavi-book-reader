//! Android keyboard dismissal for the search action.

/// Request dismissal using the reader activity's existing window token.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub(super) fn hide() -> Result<(), jni::errors::Error> {
    use jni::objects::{JObject, JValue};

    let context = ndk_context::android_context();
    // The VM and activity are owned by the active Android application.
    let vm = unsafe { jni::JavaVM::from_raw(context.vm().cast()) }?;
    let mut env = vm.attach_current_thread()?;
    let activity = unsafe { JObject::from_raw(context.context().cast()) };
    env.with_local_frame(16, |env| {
        let service = env.new_string("input_method")?;
        let manager = env
            .call_method(
                &activity,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(&service)],
            )?
            .l()?;
        let window = env
            .call_method(&activity, "getWindow", "()Landroid/view/Window;", &[])?
            .l()?;
        let view = env
            .call_method(&window, "getDecorView", "()Landroid/view/View;", &[])?
            .l()?;
        let token = env
            .call_method(&view, "getWindowToken", "()Landroid/os/IBinder;", &[])?
            .l()?;
        env.call_method(
            &manager,
            "hideSoftInputFromWindow",
            "(Landroid/os/IBinder;I)Z",
            &[JValue::Object(&token), JValue::Int(0)],
        )?;
        Ok(())
    })
}

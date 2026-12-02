//! Device file access on Android (local library).
//!
//! Side-load path without SAF: the `MANAGE_EXTERNAL_STORAGE` permission ("all
//! files access") lets ordinary `std::fs` read `/storage/emulated/0/...` — the
//! whole existing library scanner works unchanged. If the permission is not
//! granted, we open the system screen where the user enables it manually.

/// Whether "manage all files" is granted (`Environment.isExternalStorageManager`).
#[cfg(target_os = "android")]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn has_all_files_access() -> bool {
    fn check() -> Result<bool, jni::errors::Error> {
        let ctx = ndk_context::android_context();
        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }?;
        let mut env = vm.attach_current_thread()?;
        let ok = env
            .call_static_method(
                "android/os/Environment",
                "isExternalStorageManager",
                "()Z",
                &[],
            )?
            .z()?;
        Ok(ok)
    }
    check().unwrap_or(false)
}

/// Open the system "All files access" setting for our package.
#[cfg(target_os = "android")]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn request_all_files_access() {
    fn open_settings() -> Result<(), jni::errors::Error> {
        let ctx = ndk_context::android_context();
        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }?;
        let mut env = vm.attach_current_thread()?;
        let activity = unsafe { jni::objects::JObject::from_raw(ctx.context().cast()) };

        let action = env.new_string("android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION")?;
        let pkg = env
            .call_method(&activity, "getPackageName", "()Ljava/lang/String;", &[])?
            .l()?;
        let scheme = env.new_string("package")?;
        let uri = env
            .call_static_method(
                "android/net/Uri",
                "fromParts",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Landroid/net/Uri;",
                &[
                    jni::objects::JValue::Object(&scheme),
                    jni::objects::JValue::Object(&pkg),
                    jni::objects::JValue::Object(&jni::objects::JObject::null()),
                ],
            )?
            .l()?;
        let intent = env.new_object(
            "android/content/Intent",
            "(Ljava/lang/String;Landroid/net/Uri;)V",
            &[
                jni::objects::JValue::Object(&action),
                jni::objects::JValue::Object(&uri),
            ],
        )?;
        env.call_method(
            activity,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[jni::objects::JValue::Object(&intent)],
        )?;
        Ok(())
    }
    if let Err(e) = open_settings() {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::warn!("all-files-access screen did not open: {e}");
        let _ = &e;
    }
}

/// Root of user storage to start the folder browser from.
#[cfg(target_os = "android")]
#[must_use]
pub fn storage_root() -> String {
    "/storage/emulated/0".to_owned()
}

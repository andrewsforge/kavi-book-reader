//! Cheap device-network inspection before accessing a remote library.

/// Whether the OS positively reports that no usable IP network exists.
/// A missing probe is not evidence of an offline device; target access remains authoritative.
#[must_use]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[cfg(target_os = "android")]
pub fn is_offline() -> bool {
    match has_android_network() {
        Ok(available) => !available,
        Err(error) => {
            #[cfg(all(debug_assertions, feature = "trace_logs"))]
            tracing::warn!(%error, "Network-state query unavailable; using bounded target access");
            let _ = error;
            false
        }
    }
}

ebook_engine::traceable_const! {
    /// Targets without a network probe leave availability to the actual operation.
    #[must_use]
    #[cfg(not(target_os = "android"))]
    #[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
    pub fn is_offline() -> bool { false }
}

#[cfg(target_os = "android")]
fn has_android_network() -> Result<bool, jni::errors::Error> {
    use jni::objects::{JObject, JObjectArray, JValue};
    let context = ndk_context::android_context();
    // The application owns the VM and activity for the lifetime of this request.
    let vm = unsafe { jni::JavaVM::from_raw(context.vm().cast()) }?;
    let mut env = vm.attach_current_thread()?;
    let activity = unsafe { JObject::from_raw(context.context().cast()) };
    env.with_local_frame(16, |env| {
        let name = env.new_string("connectivity")?;
        let manager = env
            .call_method(
                &activity,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(&name)],
            )?
            .l()?;
        let networks = JObjectArray::from(
            env.call_method(&manager, "getAllNetworks", "()[Landroid/net/Network;", &[])?
                .l()?,
        );
        for index in 0..env.get_array_length(&networks)? {
            let available = env.with_local_frame(8, |env| -> Result<bool, jni::errors::Error> {
                let network = env.get_object_array_element(&networks, index)?;
                let caps = env
                    .call_method(
                        &manager,
                        "getNetworkCapabilities",
                        "(Landroid/net/Network;)Landroid/net/NetworkCapabilities;",
                        &[JValue::Object(&network)],
                    )?
                    .l()?;
                if caps.is_null() {
                    return Ok(false);
                }
                let links = env
                    .call_method(
                        &manager,
                        "getLinkProperties",
                        "(Landroid/net/Network;)Landroid/net/LinkProperties;",
                        &[JValue::Object(&network)],
                    )?
                    .l()?;
                if links.is_null() {
                    return Ok(false);
                }
                let addresses = env
                    .call_method(&links, "getLinkAddresses", "()Ljava/util/List;", &[])?
                    .l()?;
                Ok(!env.call_method(&addresses, "isEmpty", "()Z", &[])?.z()?)
            })?;
            if available {
                return Ok(true);
            }
        }
        Ok(false)
    })
}

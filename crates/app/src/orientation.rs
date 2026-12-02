//! Applying the screen-orientation setting to the operating system.
//!
//! Android — via JNI: `Activity.setRequestedOrientation(int)`. The
//! `ActivityInfo` constants: `SCREEN_ORIENTATION_LANDSCAPE = 0`, `PORTRAIT = 1`,
//! `FULL_SENSOR = 10` (all four sides driven by the rotation sensor).
//! On other platforms the function is a no-op: desktop does not control window
//! orientation, and there is no separate iOS implementation in this plan.

use crate::settings::Orientation;

/// Apply the orientation to the device screen (Android).
///
/// JNI errors do not crash the app: a debug build with `trace_logs` writes a
/// warning, and in release the call is silently ignored.
#[cfg(target_os = "android")]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn apply(orientation: Orientation) {
    let value = match orientation {
        Orientation::Landscape => 0_i32,
        Orientation::Portrait => 1_i32,
        Orientation::Auto => 10_i32, // FULL_SENSOR
    };
    if let Err(e) = set_requested_orientation(value) {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::warn!("setRequestedOrientation({value}) did not apply: {e}");
        let _ = &e;
    }
}

/// JNI call `Activity.setRequestedOrientation(value)` on the application's activity
/// (the global activity reference comes from `ndk-context`, which tao populates).
#[cfg(target_os = "android")]
fn set_requested_orientation(value: i32) -> Result<(), jni::errors::Error> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }?;
    let mut env = vm.attach_current_thread()?;
    let activity = unsafe { jni::objects::JObject::from_raw(ctx.context().cast()) };
    env.call_method(
        activity,
        "setRequestedOrientation",
        "(I)V",
        &[jni::objects::JValue::Int(value)],
    )?;
    Ok(())
}

/// Stub for non-Android platforms: window orientation is not controlled.
#[cfg(not(target_os = "android"))]
pub const fn apply(_orientation: Orientation) {}

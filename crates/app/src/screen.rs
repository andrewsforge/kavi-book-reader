//! Screen-dimming control on mobile OSes (P-011): keep the screen on
//! while the user is reading, overriding the system timeout; dim after a configured
//! idle period. Desktop — not needed (a `cfg` stub).
//!
//! The Android implementation uses the window flag `FLAG_KEEP_SCREEN_ON` via the Kotlin
//! `ScreenControl.setKeepScreenOn` (it toggles the flag on the UI thread). The idle
//! timer itself lives in the webview (JS), and only "keep/not" arrives here.

/// Keep the screen on (`true`) or release it to the system timeout (`false`).
#[cfg(target_os = "android")]
pub fn keep_on(on: bool) {
    if let Err(e) = set_keep_screen_on(on) {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::warn!("keep_screen_on({on}) did not apply: {e}");
        let _ = &e;
    }
}

/// JNI call `ScreenControl.setKeepScreenOn(activity, on)`.
///
/// The class is loaded via the APPLICATION's `ClassLoader`: `keep_on` is called from a
/// tokio thread (native, not Java), and `FindClass` on such a thread uses the
/// system `ClassLoader`, which does not see app classes (`ClassNotFoundException`).
#[cfg(target_os = "android")]
fn set_keep_screen_on(on: bool) -> Result<(), jni::errors::Error> {
    use jni::objects::{JClass, JObject, JValue};

    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }?;
    let mut env = vm.attach_current_thread()?;
    let activity = unsafe { JObject::from_raw(ctx.context().cast()) };

    let loader = env
        .call_method(
            &activity,
            "getClassLoader",
            "()Ljava/lang/ClassLoader;",
            &[],
        )?
        .l()?;
    let name = env.new_string("app.kavi.reader.ScreenControl")?;
    let class: JClass = env
        .call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&name)],
        )?
        .l()?
        .into();
    env.call_static_method(
        &class,
        "setKeepScreenOn",
        "(Landroid/app/Activity;Z)V",
        &[JValue::Object(&activity), JValue::Bool(u8::from(on))],
    )?;
    Ok(())
}

/// Set the reader window's hardware brightness (Android). `v` in 0.0..=1.0
/// (0.0 = panel minimum backlight); `v < 0` hands brightness back to the system.
#[cfg(target_os = "android")]
pub fn set_brightness(v: f32) {
    if let Err(e) = call_set_brightness(v) {
        #[cfg(all(debug_assertions, feature = "trace_logs"))]
        tracing::warn!("set_brightness({v}) did not apply: {e}");
        let _ = &e;
    }
}

/// Current Android system brightness mapped to the reader's 50..=100 hardware range.
#[cfg(target_os = "android")]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn system_brightness_level() -> u8 {
    let hardware = call_system_brightness().unwrap_or(0.5);
    hardware_brightness_level(hardware)
}

/// JNI call `ScreenControl.setBrightness(activity, v)` (same app-ClassLoader
/// dance as [`set_keep_screen_on`] — runs from a tokio thread).
#[cfg(target_os = "android")]
fn call_set_brightness(v: f32) -> Result<(), jni::errors::Error> {
    use jni::objects::{JClass, JObject, JValue};

    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }?;
    let mut env = vm.attach_current_thread()?;
    let activity = unsafe { JObject::from_raw(ctx.context().cast()) };

    let loader = env
        .call_method(
            &activity,
            "getClassLoader",
            "()Ljava/lang/ClassLoader;",
            &[],
        )?
        .l()?;
    let name = env.new_string("app.kavi.reader.ScreenControl")?;
    let class: JClass = env
        .call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&name)],
        )?
        .l()?
        .into();
    env.call_static_method(
        &class,
        "setBrightness",
        "(Landroid/app/Activity;F)V",
        &[JValue::Object(&activity), JValue::Float(v)],
    )?;
    Ok(())
}

/// JNI call `ScreenControl.getSystemBrightness(activity)`.
#[cfg(target_os = "android")]
fn call_system_brightness() -> Result<f32, jni::errors::Error> {
    use jni::objects::{JClass, JObject, JValue};

    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }?;
    let mut env = vm.attach_current_thread()?;
    let activity = unsafe { JObject::from_raw(ctx.context().cast()) };

    let loader = env
        .call_method(
            &activity,
            "getClassLoader",
            "()Ljava/lang/ClassLoader;",
            &[],
        )?
        .l()?;
    let name = env.new_string("app.kavi.reader.ScreenControl")?;
    let class: JClass = env
        .call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&name)],
        )?
        .l()?
        .into();
    env.call_static_method(
        &class,
        "getSystemBrightness",
        "(Landroid/app/Activity;)F",
        &[JValue::Object(&activity)],
    )?
    .f()
}

#[cfg(target_os = "android")]
fn hardware_brightness_level(v: f32) -> u8 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "brightness is clamped to 50..=100 before conversion"
    )]
    {
        v.clamp(0.0, 1.0).mul_add(50.0, 50.0).round() as u8
    }
}

/// Read the system clipboard (Android). Native workaround: the Chromium `WebView`
/// selection toolbar (copy/paste) does not start in the Dioxus+wry stack, so the
/// form provides explicit paste buttons that call this.
#[cfg(target_os = "android")]
#[must_use]
pub fn clipboard_get() -> String {
    call_clipboard(None).unwrap_or_default()
}

/// Write `text` to the system clipboard (Android).
#[cfg(target_os = "android")]
pub fn clipboard_set(text: &str) {
    let _ = call_clipboard(Some(text));
}

/// One JNI helper for both clipboard ops: `Some(text)` → setClipText, `None` →
/// getClipText (same app-ClassLoader dance as the other calls here).
#[cfg(target_os = "android")]
fn call_clipboard(set: Option<&str>) -> Result<String, jni::errors::Error> {
    use jni::objects::{JClass, JObject, JValue};

    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }?;
    let mut env = vm.attach_current_thread()?;
    let activity = unsafe { JObject::from_raw(ctx.context().cast()) };

    let loader = env
        .call_method(
            &activity,
            "getClassLoader",
            "()Ljava/lang/ClassLoader;",
            &[],
        )?
        .l()?;
    let name = env.new_string("app.kavi.reader.ScreenControl")?;
    let class: JClass = env
        .call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[JValue::Object(&name)],
        )?
        .l()?
        .into();
    if let Some(text) = set {
        let jtext = env.new_string(text)?;
        env.call_static_method(
            &class,
            "setClipText",
            "(Landroid/app/Activity;Ljava/lang/String;)V",
            &[JValue::Object(&activity), JValue::Object(&jtext)],
        )?;
        Ok(String::new())
    } else {
        let res = env
            .call_static_method(
                &class,
                "getClipText",
                "(Landroid/app/Activity;)Ljava/lang/String;",
                &[JValue::Object(&activity)],
            )?
            .l()?;
        let jstr: jni::objects::JString = res.into();
        let text = env.get_string(&jstr)?.to_string_lossy().into_owned();
        Ok(text)
    }
}

/// Desktop/iOS: screen dimming and brightness are not controlled (iOS is a separate phase).
/// The stubs are called only from mobile code (on plain desktop they are dead).
#[cfg(not(target_os = "android"))]
#[allow(dead_code)]
pub const fn keep_on(_on: bool) {}
/// Desktop/iOS: we don't control window brightness.
#[cfg(not(target_os = "android"))]
#[allow(dead_code)]
pub const fn set_brightness(_v: f32) {}
/// Desktop/iOS: the webview handles the system clipboard itself.
#[cfg(not(target_os = "android"))]
#[allow(dead_code)]
#[must_use]
pub const fn clipboard_get() -> String {
    String::new()
}
#[cfg(not(target_os = "android"))]
#[allow(dead_code)]
pub const fn clipboard_set(_text: &str) {}

/// Split a 0..=100 brightness level into `(hardware screenBrightness, overlay
/// alpha)` — the two-part regulator. 50..100 → hardware backlight 0.0→1.0 with
/// no overlay (saves battery by lowering the panel); 0..50 → backlight stays at
/// the floor (0.0) while a darkening overlay grows 0.0→0.85 (below the hardware
/// minimum). Never fully black — 0.85 keeps the page barely visible.
#[must_use]
pub fn brightness_split(level: u8) -> (f32, f32) {
    let l = f32::from(level.min(100));
    if l >= 50.0 {
        ((l - 50.0) / 50.0, 0.0)
    } else {
        (0.0, (50.0 - l) / 50.0 * 0.85)
    }
}

/// Unified webview input JS (mobile): ONE pointer-listener set feeding ONE eval
/// channel — multiple `document::eval`s can cross their `dioxus.send` wires on
/// mobile, so brightness and screen-activity share a channel here. A vertical
/// swipe in a ~1cm zone at the LEFT edge changes the 0..100 brightness: sends
/// `"b:NN"`, shows the HUD bar, and captures the pointer (preventDefault) so
/// list/scroll in the centre stays untouched (TODO #1, #5). Any other
/// interaction sends `"tap"` (throttled ~2s) to feed the Rust idle timer.
/// `start` is the current brightness level.
#[cfg(any(target_os = "android", target_os = "ios"))]
#[must_use]
pub fn input_js(start: u8) -> String {
    format!(
        r"(function(){{
  if (window.__kaviInputStop) window.__kaviInputStop();
  var probe = document.createElement('div');
  probe.style.cssText = 'position:absolute;width:1cm;height:0;visibility:hidden';
  document.body.appendChild(probe);
  var ZONE = probe.offsetWidth || 38;        // 1cm in px on this screen
  document.body.removeChild(probe);
  // A real zone element at the left edge with touch-action:none + pointer-capture.
  // Without capture the browser, after ~1cm of movement, decides 'this is a scroll' and sends
  // pointercancel — the gesture breaks even though the button is held. Capture keeps the pointer
  // on the zone until release → we drag continuously. touch-action:none silences
  // the browser's gesture detection within the zone itself (the page center is untouched — the zone is narrow).
  var zone = document.createElement('div');
  zone.style.cssText = 'position:fixed;left:0;top:0;width:' + ZONE + 'px;height:100%;z-index:310;touch-action:none;background:transparent';
  document.body.appendChild(zone);
  var hud = document.createElement('div'); hud.className = 'bright-hud';
  var fill = document.createElement('div'); fill.className = 'bright-hud-fill';
  hud.appendChild(fill); document.body.appendChild(hud);
  var bri = false, startY = 0, startLevel = {start}, level = {start}, tmr = null, last = 0;
  function send(m) {{ try {{ dioxus.send(m); }} catch (e) {{}} }}
  function ping() {{ var n = Date.now(); if (n - last < 2000) return; last = n; send('tap'); }}
  function showHud() {{
    fill.style.height = level + '%'; hud.classList.add('on');
    if (tmr) clearTimeout(tmr);
    tmr = setTimeout(function(){{ hud.classList.remove('on'); }}, 900);
  }}
  function onDown(e) {{
    bri = true; startY = e.clientY; startLevel = level;
    try {{ zone.setPointerCapture(e.pointerId); }} catch (err) {{}}
    e.preventDefault();
  }}
  function onMove(e) {{
    if (!bri) return;
    // Full 0..100 range over roughly 0.8 of the screen height (mult = 100/0.8).
    var h = window.innerHeight || 800;
    level = Math.max(0, Math.min(100, Math.round(startLevel + (startY - e.clientY) / h * 125)));
    showHud(); send('b:' + level);
    e.preventDefault();
  }}
  function onUp(e) {{ bri = false; try {{ zone.releasePointerCapture(e.pointerId); }} catch (err) {{}} }}
  zone.addEventListener('pointerdown', onDown);
  zone.addEventListener('pointermove', onMove);
  zone.addEventListener('pointerup', onUp);
  zone.addEventListener('pointercancel', onUp);
  // Screen activity (a tap for the idle timer) — on the WHOLE document. PASSIVE +
  // capture so we only OBSERVE interaction (page turns, taps, swipes) and NEVER
  // preventDefault/stopPropagation — page turning, scrolling and the text-selection
  // toolbar are untouched (that is why these were disabled before; passive fixes it).
  // ping() is throttled (~2s), so frequent pointermove is cheap. Without this, reading
  // interactions were invisible to the Rust idle timer, so FLAG_KEEP_SCREEN_ON was
  // released after one screen_timeout and never re-acquired while reading → the device
  // then slept by its OWN system timeout. Now any interaction resets the timer and
  // re-acquires the hold (like Cool Reader); release happens only after real idle.
  function activity() {{ ping(); }}
  var ACT = {{ passive: true, capture: true }};
  document.addEventListener('pointerdown', activity, ACT);
  document.addEventListener('pointermove', activity, ACT);
  // visibilitychange: when the webview is paused (screen-off) and resumed
  // (screen-on) WITHOUT being destroyed, the eval channel stays open and no
  // 'tap' fires — so Rust never re-asserts FLAG_KEEP_SCREEN_ON. This listener
  // sends 'wake' on visibility restore, which Rust treats as activity and
  // re-acquires the hold + restarts the idle countdown.
  function onVisible() {{ if (!document.hidden) send('wake'); }}
  document.addEventListener('visibilitychange', onVisible);
  window.__kaviInputStop = function() {{
    document.removeEventListener('pointerdown', activity, ACT);
    document.removeEventListener('pointermove', activity, ACT);
    document.removeEventListener('visibilitychange', onVisible);
    if (zone.parentNode) zone.parentNode.removeChild(zone);
    if (hud.parentNode) hud.parentNode.removeChild(hud);
  }};
  ping();
}})();"
    )
}

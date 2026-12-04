//! Layout/appearance settings and their persistence in the embedded `redb` database.
//!
//! [`Settings`] is the source of truth; the UI and layout read from it, and changes
//! are saved immediately. The database lives in the user's config directory.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use redb::TableDefinition;
mod persistence;
#[cfg(target_os = "android")]
pub use persistence::fingerprint;
pub use persistence::Receipt as SaveReceipt;
mod preferences;
pub mod reading_mode;

#[cfg(target_os = "android")]
pub use preferences::automatic_update;
pub use preferences::{LibraryDef, LibrarySort, Orientation, PageAnim, Settings};

const TABLE: TableDefinition<&str, &str> = TableDefinition::new("settings");
const KEY: &str = "current";

/// Cache of the last mirrored background (key = hex path, value = PNG bytes).
/// Holds a single entry — only one background is active at a time — so switching
/// the image recomputes it, while page turns reuse it.
static BG_MIRROR_CACHE: Mutex<Option<(String, Vec<u8>)>> = Mutex::new(None);

/// Pick a library folder via the native dialog (returns the path).
/// Desktop only: rfd has no file dialogs on mobile OSes.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn pick_library_dir() -> Option<String> {
    rfd::FileDialog::new()
        .pick_folder()
        .map(|p| p.display().to_string())
}

/// Application profile in the OS config directory: Linux `~/.config/kavi-reader`,
/// Windows `%APPDATA%\kavi-reader`, macOS `~/Library/Application Support/kavi-reader`,
/// Android — the app's private directory (`Context.getFilesDir()`, JNI:
/// `dirs::config_dir()` is empty on Android, without which settings don't persist).
/// The directory is created if needed.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn profile_dir() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    let base = android_files_dir()?;
    #[cfg(not(target_os = "android"))]
    let base = dirs::config_dir()?;
    let dir = base.join("kavi-reader");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// JNI call to `Context.getFilesDir().getAbsolutePath()` — the app's private
/// data directory (the activity comes from `ndk-context`, populated by tao).
#[cfg(target_os = "android")]
fn android_files_dir() -> Option<PathBuf> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let activity = unsafe { jni::objects::JObject::from_raw(ctx.context().cast()) };
    let file = env
        .call_method(activity, "getFilesDir", "()Ljava/io/File;", &[])
        .ok()?
        .l()
        .ok()?;
    let path = env
        .call_method(file, "getAbsolutePath", "()Ljava/lang/String;", &[])
        .ok()?
        .l()
        .ok()?;
    let s: String = env.get_string(&path.into()).ok()?.into();
    Some(PathBuf::from(s))
}

/// Path to the settings database file in the profile.
fn db_path() -> Option<PathBuf> {
    Some(profile_dir()?.join("settings.redb"))
}

/// Gallery directory for background images in the profile (created if needed).
#[must_use]
pub fn backgrounds_dir() -> Option<PathBuf> {
    let dir = profile_dir()?.join("backgrounds");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// The gallery file with the same content, if one already exists (dedup of repeated
/// additions of the same image: first a cheap size comparison, then the bytes).
fn existing_duplicate(dir: &Path, bytes: &[u8]) -> Option<String> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        if entry
            .metadata()
            .is_ok_and(|m| m.len() == bytes.len() as u64)
            && std::fs::read(&p).is_ok_and(|d| d == bytes)
        {
            return Some(p.to_string_lossy().into_owned());
        }
    }
    None
}

/// Copy the selected image into the profile gallery and return the path of the copy.
/// Re-adding the same content returns the already-existing file; on a name collision
/// with different content a numeric suffix is appended.
/// Desktop only: a background is added via the rfd dialog (the mobile picker is a separate plan).
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn import_background(src: &Path) -> Option<String> {
    let bytes = std::fs::read(src).ok()?;
    let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("bg.png");
    store_background(name, &bytes)
}

/// Shared write of image bytes into the gallery: content dedup + name anti-collision.
fn store_background(file_name: &str, bytes: &[u8]) -> Option<String> {
    let dir = backgrounds_dir()?;
    if let Some(existing) = existing_duplicate(&dir, bytes) {
        return Some(existing);
    }
    let name = Path::new(file_name);
    let stem = name
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("bg")
        .to_owned();
    let ext = name.extension().and_then(|e| e.to_str()).map_or_else(
        || ".png".to_owned(),
        |e| format!(".{}", e.to_ascii_lowercase()),
    );
    let mut dst = dir.join(format!("{stem}{ext}"));
    let mut i = 1u32;
    while dst.exists() {
        dst = dir.join(format!("{stem}-{i}{ext}"));
        i += 1;
    }
    std::fs::write(&dst, bytes).ok()?;
    Some(dst.to_string_lossy().into_owned())
}

/// Save the provided image bytes into the profile gallery and return the path of
/// the copy (dedup/anti-collision are in [`store_background`]). Used by the mobile
/// "Add…": the webview picker hands back the file content, not a path.
#[cfg(any(target_os = "android", target_os = "ios"))]
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(bytes))
)]
pub fn save_background_bytes(file_name: &str, bytes: &[u8]) -> Option<String> {
    store_background(file_name, bytes)
}

/// Built-in (binary-embedded) backgrounds — always available, permanent, with no
/// deletion. The identifier path is `builtin:<id>`; they are shown FIRST in the
/// gallery, with user backgrounds from disk appended to the right.
const BUILTIN_BG: &[(&str, &[u8])] = &[
    ("bg-01", include_bytes!("../../../pics/bg-01.png")),
    ("bg-02", include_bytes!("../../../pics/bg-02.png")),
    ("bg-03", include_bytes!("../../../pics/bg-03.png")),
    ("bg-04", include_bytes!("../../../pics/bg-04.png")),
    ("bg-05", include_bytes!("../../../pics/bg-05.png")),
    ("bg-06", include_bytes!("../../../pics/bg-06.png")),
];

/// Identifier-path prefix of a built-in background.
const BUILTIN_PREFIX: &str = "builtin:";

/// Welcome-screen backgrounds (binary-embedded): separate ones for landscape and
/// portrait orientation — `main` supplies both, and CSS picks the right one by
/// `orientation` (each fits its own format → fills without margins or distortion).
/// NOT in [`BUILTIN_BG`] — they are not shown in the settings gallery.
const WELCOME_BG_LAND: &[u8] = include_bytes!("../../../pics/rishi-lanscape.png");
const WELCOME_BG_PORT: &[u8] = include_bytes!("../../../pics/rishi-portrait.png");
/// Identifier paths of the welcome backgrounds: served by the asset handler, but not in the gallery.
pub const WELCOME_BG_LAND_PATH: &str = "builtin:welcome-rishi-land";
pub const WELCOME_BG_PORT_PATH: &str = "builtin:welcome-rishi-port";

/// Is this a built-in (embedded) background? — those have no delete button.
#[must_use]
pub fn is_builtin_bg(path: &str) -> bool {
    path.starts_with(BUILTIN_PREFIX)
}

/// List of gallery image paths: built-in ones first, user ones (from disk, sorted)
/// to the right.
#[must_use]
pub fn list_backgrounds() -> Vec<String> {
    let mut paths: Vec<String> = BUILTIN_BG
        .iter()
        .map(|(id, _)| format!("{BUILTIN_PREFIX}{id}"))
        .collect();
    if let Some(dir) = backgrounds_dir() {
        let mut files: Vec<String> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| e.path().to_string_lossy().into_owned())
            .collect();
        files.sort();
        paths.extend(files);
    }
    paths
}

/// Delete an image from the gallery (a local cache file).
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
pub fn delete_background(path: &str) {
    let _ = std::fs::remove_file(path);
}

/// Gallery image URL for the webview: a short link to the asset handler
/// (`/kavi-bg/<hex-path>`), with the file served by [`bg_asset_response`].
///
/// Previously the background was passed as a `data:` URL in an inline style, but
/// Chromium (Android `WebView`) does not apply megabyte-sized `data:` URLs as a
/// CSS image — the background silently failed to render. Hex-encoding the path
/// avoids unicode/percent-encoding issues in the URL.
#[must_use]
pub fn bg_url(path: &str) -> String {
    use std::fmt::Write as _;
    let mut hex = String::with_capacity(path.len() * 2);
    for b in path.as_bytes() {
        let _ = write!(hex, "{b:02x}");
    }
    format!("/kavi-bg/{hex}")
}

/// The `/kavi-bg/` asset handler response. Decodes the hex path from the URL and
/// returns (mime, bytes). A trailing `/m` (`/kavi-bg/<hex>/m`) requests the
/// horizontally-mirrored variant, used by the right half of a two-page spread so
/// the texture meets the spine symmetrically instead of being a flat duplicate.
/// The mirror is computed once per image and cached (see [`bg_mirror_bytes`]),
/// never recomputed on a page turn.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn bg_asset_response(uri_path: &str) -> Option<(&'static str, Vec<u8>)> {
    let raw = uri_path.trim_start_matches("/kavi-bg/").trim_matches('/');
    let (hex, mirror) = raw.strip_suffix("/m").map_or((raw, false), |h| (h, true));
    let (mime, bytes) = bg_original_response(hex)?;
    if mirror {
        // Fall back to the unmirrored bytes if the raster cannot be decoded.
        if let Some(mirrored) = bg_mirror_bytes(hex, &bytes) {
            return Some(("image/png", mirrored));
        }
    }
    Some((mime, bytes))
}

/// Decodes the hex path and returns the original (mime, bytes) of a background:
/// the embedded welcome/built-in images, or a file from the profile gallery
/// (arbitrary paths outside the gallery are rejected).
fn bg_original_response(hex: &str) -> Option<(&'static str, Vec<u8>)> {
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for i in (0..hex.len()).step_by(2) {
        bytes.push(u8::from_str_radix(hex.get(i..i + 2)?, 16).ok()?);
    }
    let path_str = String::from_utf8(bytes).ok()?;
    // Welcome-screen backgrounds are embedded, outside the gallery.
    if path_str == WELCOME_BG_LAND_PATH {
        return Some(("image/png", WELCOME_BG_LAND.to_vec()));
    }
    if path_str == WELCOME_BG_PORT_PATH {
        return Some(("image/png", WELCOME_BG_PORT.to_vec()));
    }
    // Built-in background — serve the binary-embedded bytes.
    if let Some(id) = path_str.strip_prefix(BUILTIN_PREFIX) {
        return BUILTIN_BG
            .iter()
            .find(|(bid, _)| *bid == id)
            .map(|(_, b)| ("image/png", b.to_vec()));
    }
    let path = PathBuf::from(path_str);
    // Serve only files from the profile gallery — no arbitrary paths.
    let dir = backgrounds_dir()?;
    if !path.starts_with(&dir) {
        return None;
    }
    let media = match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("bmp") => "image/bmp",
        _ => "image/png",
    };
    Some((media, std::fs::read(path).ok()?))
}

/// Horizontally-mirrored (left↔right, across the vertical centerline) PNG of a
/// background, computed once per image and cached. The right half of a two-page
/// spread uses it so the texture meets the spine symmetrically. Recomputed only
/// when the background changes (cache key = the hex path), never per page turn.
/// Returns `None` if the bytes cannot be decoded as an image.
fn bg_mirror_bytes(hex: &str, original: &[u8]) -> Option<Vec<u8>> {
    if let Ok(guard) = BG_MIRROR_CACHE.lock() {
        if let Some((key, cached)) = guard.as_ref() {
            if key == hex {
                return Some(cached.clone());
            }
        }
    }
    let mirrored = image::load_from_memory(original).ok()?.fliph();
    let mut out = Vec::new();
    mirrored
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .ok()?;
    if let Ok(mut guard) = BG_MIRROR_CACHE.lock() {
        *guard = Some((hex.to_string(), out.clone()));
    }
    Some(out)
}

/// Load settings, preserving stored modes and refusing autosave after read failure.
/// Absent settings await mounted viewport geometry before their first save.
#[cfg_attr(all(debug_assertions, feature = "trace_logs"), tracing::instrument)]
#[must_use]
pub fn load() -> Settings {
    let loaded = match persistence::read() {
        Ok(Some(loaded)) => loaded,
        Ok(None) => Settings::default(),
        Err(error) => {
            persistence::report("load", false, Some(error));
            Settings {
                reading_mode: reading_mode::Initialization::ReadOnly,
                save_blocked: true,
                ..Settings::default()
            }
        }
    };
    let mut loaded: Settings = loaded;
    // P-010 migration: the single legacy library_dir folder becomes the first
    // library (id=1). The field itself is kept in the file (rollback to an older
    // build doesn't break), but the code no longer accesses it.
    if loaded.libraries.is_empty() {
        if let Some(dir) = loaded.library_dir.clone() {
            loaded.libraries.push(LibraryDef {
                id: 1,
                uri: crate::library::backend::local::uri_from_path(&dir),
            });
        }
    }
    #[cfg(target_os = "android")]
    if !loaded.brightness_manual {
        if loaded.brightness == preferences::default_brightness() {
            loaded.brightness = crate::screen::system_brightness_level();
        } else {
            loaded.brightness_manual = true;
        }
    }
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(
        body_spacing = loaded.line_height,
        note_spacing = loaded.note_line_height,
        "settings load: bg_image={:?}",
        loaded.bg_image
    );
    loaded
}

/// The initial active library (P-010): the library of the
/// LAST opened book (`history::last_book` → the `library_id` of the cache entry);
/// if nothing has been opened or the library was deleted — the first one by date
/// of addition.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip(s))
)]
#[must_use]
pub fn initial_library(s: &Settings) -> Option<u32> {
    if let Some(last) = crate::history::last_book() {
        if let Ok(key) = crate::library::backend::calibre::identity::Locator::parse(&last) {
            let root = key.source.locator();
            if let Some(library) = s.libraries.iter().find(|lib| lib.uri == root) {
                return Some(library.id);
            }
        }
        if let Some(entry) = crate::library::cache_get_any(&last) {
            if s.libraries.iter().any(|l| l.id == entry.library_id) {
                return Some(entry.library_id);
            }
        }
    }
    s.libraries.first().map(|l| l.id)
}

/// Save initialized settings without overwriting an unreadable profile.
/// Returns the exact value's receipt only after commit; a refusal or failure returns `None`.
#[cfg_attr(
    all(debug_assertions, feature = "trace_logs"),
    tracing::instrument(skip_all)
)]
pub fn save(settings: &Settings) -> Option<SaveReceipt> {
    #[cfg(all(debug_assertions, feature = "trace_logs"))]
    tracing::debug!(
        body_spacing = settings.line_height,
        note_spacing = settings.note_line_height,
        "settings save: bg_image={:?}",
        settings.bg_image
    );
    if settings.reading_mode != reading_mode::Initialization::Ready || settings.save_blocked {
        return None;
    }
    match persistence::write(settings) {
        Ok(receipt) => {
            persistence::report("save", true, None);
            Some(receipt)
        }
        Err(error) => {
            persistence::report("save", false, Some(error));
            None
        }
    }
}

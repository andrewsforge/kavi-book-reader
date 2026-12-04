#!/usr/bin/env bash
# Build the kavi-reader Android apk with the branded icon and "Kavi Reader" name.
#
# dx 0.7.9 cannot set the launcher icon: it overwrites the mipmap resources with
# the built-in green robot on every scaffold generation. Therefore:
#   1) dx build --platform android — scaffold + apk (name taken from the custom
#      AndroidManifest.xml, see Dioxus.toml [application].android_manifest);
#   2) replace mipmap-*/ic_launcher.webp with ours (pics/android/, from pics/icon.png)
#      and remove the adaptive icon (mipmap-anydpi-v26 would override the webp);
#   3) rebuild the apk with gradle, now with our icon.
# The resulting apk is printed as the last line.
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
if [ -L "$ROOT/tmp" ]; then echo "Project tmp must not be a symbolic link" >&2; exit 2; fi
mkdir -p "$ROOT/tmp/android-build"
export TMPDIR="$ROOT/tmp/android-build"
export JAVA_TOOL_OPTIONS="${JAVA_TOOL_OPTIONS:-} -Djava.io.tmpdir=$TMPDIR"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
export JAVA_HOME="${JAVA_HOME:-$HOME/android-studio/jbr}"
# apksigner is a shell wrapper that calls `java` from PATH.
export PATH="$JAVA_HOME/bin:$PATH"
# The system profile may carry a broken apt-provided ANDROID_NDK_HOME
# (/usr/lib/android-sdk/...) — override it with the working NDK from $ANDROID_HOME.
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/28.2.13676358"

# Match the manifest's minimum API for native code; dx can otherwise link at API 28.
NDK_BIN="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CC_aarch64_linux_android="$NDK_BIN/aarch64-linux-android24-clang"
export CXX_aarch64_linux_android="$NDK_BIN/aarch64-linux-android24-clang++"
export AR_aarch64_linux_android="$NDK_BIN/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
export CC_x86_64_linux_android="$NDK_BIN/x86_64-linux-android24-clang"
export CXX_x86_64_linux_android="$NDK_BIN/x86_64-linux-android24-clang++"
export AR_x86_64_linux_android="$NDK_BIN/llvm-ar"
export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$CC_x86_64_linux_android"
if [ ! -x "$CC_aarch64_linux_android" ] || [ ! -x "$CC_x86_64_linux_android" ]; then
    echo "The pinned Linux Android NDK toolchain is missing" >&2
    exit 2
fi

# Keep host account/workspace paths out of panic locations and native metadata.
# Apply to dependencies as well as the application; source paths retain neutral
# identities for diagnostics without exposing the build machine's user name.
if [ -n "${CARGO_ENCODED_RUSTFLAGS:-}" ]; then
    REMAP_SEPARATOR="$(printf '\037')"
    export CARGO_ENCODED_RUSTFLAGS="$CARGO_ENCODED_RUSTFLAGS${REMAP_SEPARATOR}--remap-path-prefix=$HOME=/build-home${REMAP_SEPARATOR}--remap-path-prefix=$ROOT=/kavi-reader"
else
    export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build-home --remap-path-prefix=$ROOT=/kavi-reader"
fi

# Profile: debug by default; `./android-build.sh release` does a release build.
PROFILE="${1:-debug}"
SIGN_RELEASE=true
case "${2:-}" in
    "") ;;
    --unsigned) SIGN_RELEASE=false ;;
    *) echo "Unknown Android build option: $2" >&2; exit 2 ;;
esac
case "$PROFILE" in release|debug) ;; *) echo "Unknown profile: $PROFILE" >&2; exit 2 ;; esac
APP_DIR="$ROOT/target/dx/kavi-reader-app/$PROFILE/android/app"
RES="$APP_DIR/app/src/main/res"
APK="$APP_DIR/app/build/outputs/apk/$PROFILE/app-$PROFILE.apk"
APK_UNSIGNED="$APP_DIR/app/build/outputs/apk/release/app-release-unsigned.apk"
DX_FLAGS=""
GRADLE_TASK="assembleDebug"
if [ "$PROFILE" = "release" ]; then DX_FLAGS="--release"; GRADLE_TASK="assembleRelease"; fi
if [ "$PROFILE" = "release" ] && [ "$SIGN_RELEASE" = true ]; then
    # Fail before compilation if the existing external signing identity is absent.
    python3 "$ROOT/scripts/android-sign.py" --check
fi

# The fullscreen activity theme must be in res BEFORE the dx build (the manifest
# references it, otherwise aapt won't link the initial apk).
mkdir -p "$RES/values" "$RES/xml"
cp "$ROOT/crates/app/android/kavi_theme.xml" "$RES/values/kavi_theme.xml"
# Descriptor of the system authenticator (P-011: credentials in AccountManager).
cp "$ROOT/crates/app/android/kavi_authenticator.xml" "$RES/xml/kavi_authenticator.xml"

# Suppress the WebView's NATIVE selection/insertion floating toolbar — it appears
# on long-press in addition to our own copy/paste/cut/select-all menu (a visible
# duplicate). The modern Android toolbar (incl. the insertion "Paste" popup) is an
# ActionMode, so returning null from startActionMode kills it. wry's build.rs
# injects this into the {{class-extension}} slot of RustWebView.
export WRY_RUSTWEBVIEW_CLASS_EXTENSION='
    override fun startActionMode(callback: android.view.ActionMode.Callback?): android.view.ActionMode? {
        return null
    }
    override fun startActionMode(callback: android.view.ActionMode.Callback?, type: Int): android.view.ActionMode? {
        return null
    }'

echo "— dx build $DX_FLAGS (scaffold + initial apk)"
# Release is universal: real devices (arm64) + emulator (x86_64); both runs drop
# their own libmain.so into the scaffold's jniLibs, and gradle packs them together.
# Both profiles are universal: arm64 (real devices) + x86_64 (emulator); each run
# drops its own libmain.so into the scaffold's jniLibs, and gradle packs them
# together. Debug additionally enables `trace_logs` so the debug APK emits the
# cfg(all(debug_assertions, trace_logs)) traces to logcat (the android runtime
# mirrors Rust stdout/stderr under RustStdoutStderr) -- and, being universal, a
# debug build can be tested on a physical arm64 tablet, not just the emulator.
if [ "$PROFILE" = "release" ]; then
    ( cd "$ROOT/crates/app" && dx --locked build --platform android $DX_FLAGS --target aarch64-linux-android )
    ( cd "$ROOT/crates/app" && dx --locked build --platform android $DX_FLAGS --target x86_64-linux-android )
else
    ( cd "$ROOT/crates/app" && dx --locked build --platform android $DX_FLAGS --features trace_logs --target aarch64-linux-android )
    ( cd "$ROOT/crates/app" && dx --locked build --platform android $DX_FLAGS --features trace_logs --target x86_64-linux-android )
fi

# Override the generated scaffold's placeholder version for Android updates.
# Derive both values from the git tag (vMAJOR.MINOR.PATCH):
# versionCode = MAJOR*10000 + MINOR*100 + PATCH (monotonic), versionName = tag.
VER="$(git -C "$ROOT" describe --tags --abbrev=0 2>/dev/null | sed 's/^v//' || echo 0.0.0)"
IFS=. read -r VMAJ VMIN VPAT <<EOF
$VER
EOF
VCODE=$(( ${VMAJ:-0} * 10000 + ${VMIN:-0} * 100 + ${VPAT:-0} ))
GRADLE="$APP_DIR/app/build.gradle.kts"
echo "— versionCode=$VCODE versionName=$VER (from release tag)"
sed -i "s/versionCode = .*/versionCode = $VCODE/" "$GRADLE"
sed -i "s/versionName = .*/versionName = \"$VER\"/" "$GRADLE"

echo "— replacing launcher icon with pics/icon.png (mipmap from pics/android/)"
for dpi in mdpi hdpi xhdpi xxhdpi xxxhdpi; do
    cp "$ROOT/pics/android/mipmap-$dpi/ic_launcher.webp" "$RES/mipmap-$dpi/ic_launcher.webp"
done
rm -f "$RES/mipmap-anydpi-v26/ic_launcher.xml" \
      "$RES/drawable/ic_launcher_background.xml" \
      "$RES/drawable-v24/ic_launcher_foreground.xml"

echo "— Kotlin authenticator (system account storage, P-011)"
mkdir -p "$APP_DIR/app/src/main/kotlin/app/kavi/reader/auth"
cp "$ROOT/crates/app/android/auth/"*.kt "$APP_DIR/app/src/main/kotlin/app/kavi/reader/auth/"
# JNI-only installed package identity for the application update workflow.
mkdir -p "$APP_DIR/app/src/main/kotlin/app/kavi/reader/update"
cp "$ROOT/crates/app/android/update/"*.kt "$APP_DIR/app/src/main/kotlin/app/kavi/reader/update/"
# Screen-blanking control (FLAG_KEEP_SCREEN_ON on the UI thread).
cp "$ROOT/crates/app/android/ScreenControl.kt" "$APP_DIR/app/src/main/kotlin/app/kavi/reader/"
# WebView visual-state callback for fixed-layout (PDF) presentation readiness.
cp "$ROOT/crates/app/android/VisualState.kt" "$APP_DIR/app/src/main/kotlin/app/kavi/reader/"
# Whole-interface quarter turns inside the system's unchanged orientation.
cp "$ROOT/crates/app/android/UiRotation.kt" "$APP_DIR/app/src/main/kotlin/app/kavi/reader/"
cp "$ROOT/crates/app/android/FontCatalog.kt" "$APP_DIR/app/src/main/kotlin/app/kavi/reader/"
# MainActivity with an onCreate override (native text-selection floating toolbar:
# setHandleNativeActionModesEnabled(false)) — on top of the bare dx-generated one.
cp "$ROOT/crates/app/android/MainActivity.kt" "$APP_DIR/app/src/main/kotlin/dev/dioxus/main/MainActivity.kt"
# R8 keep rules for JNI-called classes (release minify would otherwise strip them;
# build.gradle.kts picks up all *.pro from the scaffold via fileTree).
cp "$ROOT/crates/app/android/kavi.pro" "$APP_DIR/app/kavi.pro"
cp "$ROOT/crates/app/android/kavi_authenticator.xml" "$RES/xml/kavi_authenticator.xml"

echo "— rebuilding apk with our icon"
mkdir -p "$APP_DIR/app/src/main/assets/licenses"
cp "$ROOT/NOTICE" "$ROOT/LICENSE-MIT" "$ROOT/LICENSE-APACHE" "$APP_DIR/app/src/main/assets/licenses/"
( cd "$APP_DIR" && ./gradlew --quiet "$GRADLE_TASK" )

# A release build from gradle comes out unsigned — we sign it with the project's
# PERMANENT key (side-load: the device warns about an unknown source but installs;
# what matters is a stable signature, otherwise an in-place update won't install).
# The existing key and credentials live in ../kavi-reader-secrets, never in Git.
# Missing credentials fail closed; this workflow never creates a signing identity.
if [ "$PROFILE" = "release" ] && [ "$SIGN_RELEASE" = true ]; then
    # The signer refuses overwriting an existing artifact.
    APK="$APP_DIR/kavi-release-$(date +%s%N).apk"
    python3 "$ROOT/scripts/android-sign.py" "$APK_UNSIGNED" "$APK"
fi
if [ "$PROFILE" = "release" ] && [ "$SIGN_RELEASE" = false ]; then APK="$APK_UNSIGNED"; fi

# Place the finished APK flat in ./dist, with the git-tag version in the name
# (the tag is the source of truth for the version; with no tags — "dev").
DIST="$ROOT/dist"
mkdir -p "$DIST"
VERSION="$(git -C "$ROOT" describe --tags --abbrev=0 2>/dev/null || echo dev)"
DEST="$DIST/kavi-reader-$VERSION-$PROFILE.apk"
if [ "$PROFILE" = "release" ] && [ "$SIGN_RELEASE" = false ]; then DEST="$DIST/kavi-reader-$VERSION-release-unsigned.apk"; fi
cp -f "$APK" "$DEST"
echo "$DEST"

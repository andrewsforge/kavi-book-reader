# Building Kavi Reader

This source tree supports local Linux and Android builds. Signed Android APKs
are attached to separately approved GitHub releases; signing keys are not included.
Keep Cargo.lock and rust-toolchain.toml unchanged. Rust 1.96.0, Dioxus CLI 0.7.9,
Android NDK 28.2.13676358 and OpenJDK 21 are the current build tools.

## Linux

On Debian-compatible systems install the native dependencies:

```sh
sudo apt install build-essential pkg-config libssl-dev libwebkit2gtk-4.1-dev libxdo-dev libgtk-3-dev libsoup-3.0-dev
cargo build --locked --release -p kavi-reader-app
```

The executable is target/release/kavi-reader-app. No sample books are bundled;
supply a path to your own book. Building does not launch an application window.

## Android

Install the pinned Android SDK/NDK and OpenJDK 21, then install Dioxus CLI:

```sh
cargo +1.96.0 install dioxus-cli --version 0.7.9 --locked
export ANDROID_HOME=/absolute/path/to/android-sdk
export JAVA_HOME=/absolute/path/to/openjdk-21
bash scripts/android-build.sh release --unsigned
```

On Linux the build script compiles arm64 and x86_64 in release mode with the
pinned native API 24, matching the Android manifest. It customizes the generated
scaffold with the application icons, native classes and notices,
and places the unsigned APK in dist/. No project signing credentials are read
in unsigned mode. An unsigned APK cannot be installed over a signed application.
Project signing is a separate private workflow; its existing identity is retained.

Choose CARGO_BUILD_JOBS, MAKEFLAGS, CMAKE_BUILD_PARALLEL_LEVEL and Gradle workers
according to available CPU/RAM. Keep temporary files under project tmp/.
Release builds omit perf_metrics and trace_logs. Debug traces are only for
logical analysis; performance measurements require an optimized perf_metrics build.

## Release identity

release.json records versionName and versionCode for the next source snapshot.
Tags use vMAJOR.MINOR.PATCH and must agree with that record. Android versionCode
is MAJOR * 10000 + MINOR * 100 + PATCH. Publication/tagging is not automatic;
each external commit or push requires separate owner approval.

The Android updater discovers only the official published stable GitHub Release,
not this branch or release.json alone. Its universal signed APK is named
`kavi-reader-vMAJOR.MINOR.PATCH-release.apk` and accompanied by `SHA256SUMS`.
The ordinary signed release must keep the existing signing identity. A local or
differently signed build is not an update to an official APK.

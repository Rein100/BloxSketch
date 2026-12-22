# BloxSketch on Android

**Status: written, not built.** The session that wrote this had no Android target, SDK or NDK (the hosts that serve them were blocked), so nothing in this file has produced an APK yet. What was checked there is listed at the end.

## Build an APK

Install once (the environment variables and the `cargo apk` commands are the ones in Slint 1.16.1's `slint::android` documentation; `cargo-apk` is the tool Slint recommends):

```
rustup target add aarch64-linux-android        # phones; add x86_64-linux-android for an emulator
cargo install cargo-apk

# Android SDK + NDK (Android Studio's SDK Manager), then:
export ANDROID_HOME=$HOME/Android/Sdk
export ANDROID_NDK_ROOT=$ANDROID_HOME/ndk/<installed NDK version>
export JAVA_HOME=<a JDK>                       # or have javac on PATH; Slint compiles a small Java helper
```

Build, install on a connected phone (USB debugging on) and start it:

```
cd crates/app
cargo apk build --target aarch64-linux-android --lib      # prints where the .apk was written
cargo apk run   --target aarch64-linux-android --lib      # builds, installs through adb, launches
```

Debug builds are signed with `~/.android/debug.keystore` (cargo-apk creates it if missing). A release build needs a keystore: set `CARGO_APK_RELEASE_KEYSTORE` and `CARGO_APK_RELEASE_KEYSTORE_PASSWORD`, or a `[package.metadata.android.signing.release]` table, then `cargo apk build --release ...`.

The package id (`dev.bloxsketch.app`), the target SDK (35), the minimum SDK (23) and the activity settings are in `crates/app/Cargo.toml` under `[package.metadata.android...]`. Their key names were checked against cargo-apk's README and `manifest.rs` on GitHub; the values are choices, not requirements.

## How design mode rotates the screen

- The activity starts in `portrait` (home screen). Opening a project calls `Activity.setRequestedOrientation(SCREEN_ORIENTATION_SENSOR_LANDSCAPE)`, going back calls it with `SCREEN_ORIENTATION_PORTRAIT` (`src/orientation/activity.rs`, JNI through the `jni` crate 0.22). The integer values are read from `android.content.pm.ActivityInfo` on the device, none is written into the source.
- `config_changes` lists `orientation|screenSize|...` so Android reports the rotation to the running activity instead of recreating it; recreating would lose the open project.
- After the rotation the canvas gets its new size and the view is fitted again, until you first touch the canvas.
- If the JNI call fails (or the pointers are null) design mode still opens, a notice is shown, and the screen simply stays as it is.

## Where projects are kept

`src/android.rs` opens the project store in `AndroidApp::internal_data_path()` (the app's private files folder; the method exists in android-activity 0.6.2, which Slint 1.16.1's Android backend uses). Nothing else is requested from Android, so no storage permission is needed. If that path is missing the app runs without keeping projects and says so. There is no pause/stop hook yet: changes are written 2 s after the first unsaved edit, so an edit made in the last 2 s before the system kills the app can be lost.

## What was checked, and what was not

| Checked | How |
|---|---|
| The JNI code compiles against jni 0.22.5 and runs: it reads the constants from a class, calls `setRequestedOrientation` with them, turns a Java exception into an error and keeps working afterwards | `cargo test -p pocketframe-app --test orientation_jvm -- --ignored`, a real JVM with a fake `ActivityInfo` and Activity (needs a JDK) |
| The whole UI logic, the Slint screens, touch/pinch/wheel handling, rotation requests | `cargo test -p pocketframe-app` on the desktop, Slint software renderer, synthetic input |
| Every package in `Cargo.lock` declares a `rust-version` of 1.90 or lower, or none | crates.io index, 599 registry packages |

| Not checked | Why it matters |
|---|---|
| `src/android.rs` (the `android_main` entry, now also the project folder) compiles | it is only built for `target_os = "android"` |
| The APK builds, installs and starts; the Slint Android backend draws with **Skia**, not the software renderer used by the tests | no NDK in the authoring session |
| `setRequestedOrientation` called from the native thread (not the Java UI thread) really rotates the screen | the fake JVM activity accepts any thread; Android may be stricter. If nothing rotates, this is the first suspect |
| Android 16 and large screens (sw >= 600 dp): orientation requests may be ignored for apps targeting API 36; the target is pinned to 35 for now | not tested, the Android 16 behaviour is from memory |
| Real fingers: tap slop, the pinch feel, and that the leftover finger after a pinch is ignored | only synthetic touches were used |
| The hardware Back button | not wired; the in-app back arrow works |
| Speed: every frame is drawn by the CPU renderer into an RGBA image | never measured on a phone; the GPU backend is a later step |

# BloxSketch on Android

**Status:** a *debug* APK built with the GitHub workflow runs on the owner's phone (their report: picking an object was slow and the file was about 200 MB). The **release** build described here, and the drawing changes that go with it, have not been built for Android or run on a device yet. The session that wrote this has no Android target, SDK or NDK.

## Debug or release

Always put a **release** APK on a phone. A debug build carries the debug info of every crate, which is why it is so large, and leaves the CPU rasterizer unoptimised, which is why it lags. On the x86 machine this was written on, drawing one 2400 x 1080 frame took about 340 ms in a debug build and under 60 ms in a release build, before any of the drawing changes; phone timings and the size of the release APK are unmeasured.

## Build without a computer (GitHub Actions)

1. Put `.github/workflows/android-apk.yml` in the repository (keep the repository private, see below).
2. Either commit the source files, or upload `bloxsketch-src.zip` to the root of the repository. While that zip is there it is built **instead of** the loose files, so delete it once you edit files directly.
3. Actions tab, **Android APK**, **Run workflow**. The log step *APK size* prints the size; the artifact `BloxSketch-apk` holds `BloxSketch.apk`.

The workflow signs with a test key that is written into the file, so that every run produces an APK that installs over the previous one and keeps the projects. Anyone who can read the repository can sign an APK with it: do not publish the repository with it, and make a new key before a store release.

An APK signed with another key (for example the earlier debug build, which got a new key on every cloud run) cannot be updated: uninstall it first. Uninstalling also removes the projects made in it.

## Build on a computer

Install once (the environment variables and the `cargo apk` commands are the ones in Slint 1.16.1's `slint::android` documentation; `cargo-apk` is the tool Slint recommends):

```
rustup target add aarch64-linux-android        # phones; add x86_64-linux-android for an emulator
cargo install cargo-apk --version 0.10.0 --locked

# Android SDK + NDK (Android Studio's SDK Manager), then:
export ANDROID_HOME=$HOME/Android/Sdk
export ANDROID_NDK_ROOT=$ANDROID_HOME/ndk/<installed NDK version>
export JAVA_HOME=<a JDK>                       # or have javac on PATH; Slint compiles a small Java helper
```

A release build needs a keystore with one key in it. Make one once and keep it:

```
keytool -genkeypair -keystore ~/bloxsketch.p12 -storetype PKCS12 -alias bloxsketch -keyalg RSA -keysize 2048 -validity 10000
export CARGO_APK_RELEASE_KEYSTORE=$HOME/bloxsketch.p12
export CARGO_APK_RELEASE_KEYSTORE_PASSWORD=<the password you typed>
```

Build, or build and install on a connected phone (USB debugging on) and start it:

```
cd crates/app
cargo apk build --release --target aarch64-linux-android --lib   # target/release/apk/BloxSketch.apk
cargo apk run   --release --target aarch64-linux-android --lib   # builds, installs through adb, launches
```

The release settings are `[profile.release]` in the workspace `Cargo.toml`. The package id (`dev.bloxsketch.app`), the target SDK (35), the minimum SDK (23), the stripping of packed libraries and the activity settings are in `crates/app/Cargo.toml` under `[package.metadata.android...]`. The key names, the signing variables and the output path were read in the cargo-apk 0.10.0 and ndk-build 0.10.0 sources; the values are choices, not requirements.

## How the canvas is drawn

The design is drawn by the CPU rasterizer into one picture; the selection outlines, handles and marquee are ordinary Slint rectangles on top of it.

- Selecting, or dragging a marquee, moves only those rectangles: the picture is not drawn again.
- The picture is drawn again only when the design, the camera or the canvas size changes.
- While a finger is dragging or pinching it is drawn at half resolution (`DRAG_RENDER_SCALE` in `src/controller.rs`, 0.5, untuned) and sharpened when the finger lifts.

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
| `src/android.rs` (the `android_main` entry and the project folder) behaves as intended on the device | the owner's debug APK runs, so it compiles; whether projects survive closing the app on the phone has not been reported |
| The Slint Android backend draws with **Skia**, not the software renderer used by the tests | the overlay rectangles were only seen with the software renderer |
| `setRequestedOrientation` called from the native thread (not the Java UI thread) really rotates the screen | the fake JVM activity accepts any thread; Android may be stricter. If nothing rotates, this is the first suspect |
| Android 16 and large screens (sw >= 600 dp): orientation requests may be ignored for apps targeting API 36; the target is pinned to 35 for now | not tested, the Android 16 behaviour is from memory |
| Real fingers: tap slop, the pinch feel, and that the leftover finger after a pinch is ignored | only synthetic touches were used |
| The hardware Back button | not wired; the in-app back arrow works |
| The release APK: it builds, installs over a previous release build, starts, and how large it is | the workflow was only checked for valid YAML and shell syntax; it has not been run in this form |
| Speed: the picture is drawn by the CPU renderer into an RGBA image | timed only on an x86 machine; a full redraw while a finger is down may still be slow on a phone. The GPU backend is a later step |

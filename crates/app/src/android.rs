// Rust 2021 | crates/app/src/android.rs | Android entry point (NativeActivity through android-activity) | Android only
//! `android_main` is what the NativeActivity loads from the cdylib. Written from Slint 1.16.1's own
//! example (slint/android.rs) and android-activity 0.6.2's `vm_as_ptr` / `activity_as_ptr`; it could not
//! be compiled where this code was written (no Android target installed there).
use crate::orientation::activity::ActivityOrientation;
use crate::orientation::{NoOrientation, OrientationControl};
use crate::shell::AppShell;
use crate::storage::Storage;

#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    // Both pointers belong to `app` and stay valid while it (and so this function) lives.
    let (vm, activity) = (app.vm_as_ptr(), app.activity_as_ptr());
    // The app's private folder (Context.getFilesDir); `internal_data_path` is from android-activity 0.6.2.
    let data_dir = app.internal_data_path();
    slint::android::init(app).expect("the Slint Android backend must start");

    // Safety: the pointers come from `AndroidApp` and are used only before `android_main` returns.
    let orientation: Box<dyn OrientationControl> =
        match unsafe { ActivityOrientation::from_raw(vm, activity) } {
            Ok(control) => Box::new(control),
            Err(error) => {
                eprintln!("bloxsketch: {error}; design mode will not rotate the screen");
                Box::new(NoOrientation)
            }
        };
    let storage = match data_dir {
        Some(dir) => Storage::open_dir(&dir),
        None => Storage::unavailable("Projects cannot be kept: Android gave no data folder."),
    };
    let shell = AppShell::new(orientation, storage).expect("the window must open");
    shell.run().expect("the event loop must run");
}

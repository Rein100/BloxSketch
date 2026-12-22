// Rust 2021 | crates/app/src/orientation/activity.rs | Activity.setRequestedOrientation over JNI | Android (compiles and is tested against a JVM on hosts)
//! The constant values come from the platform at run time (`android.content.pm.ActivityInfo` static
//! fields), so no numeric orientation value is written down here.
use std::ffi::c_void;

use jni::objects::{Global, JObject, JValue};
use jni::{jni_sig, jni_str, JavaVM};

use super::{OrientationControl, OrientationError, ScreenOrientation};

/// Fields of `android.content.pm.ActivityInfo` (documented platform constants, `int`).
const ACTIVITY_INFO_CLASS: &jni::strings::JNIStr = jni_str!("android/content/pm/ActivityInfo");
const FIELD_LANDSCAPE: &jni::strings::JNIStr = jni_str!("SCREEN_ORIENTATION_SENSOR_LANDSCAPE");
const FIELD_PORTRAIT: &jni::strings::JNIStr = jni_str!("SCREEN_ORIENTATION_PORTRAIT");
/// `void Activity.setRequestedOrientation(int)`.
const SET_REQUESTED_ORIENTATION: &jni::strings::JNIStr = jni_str!("setRequestedOrientation");

pub struct ActivityOrientation {
    vm: JavaVM,
    /// Global reference to the activity, owned by `android-activity` (not released here).
    activity: jni::sys::jobject,
}

impl ActivityOrientation {
    /// # Safety
    /// `vm` must be the process's `JavaVM*` and `activity` a JNI global reference to the running
    /// `Activity` (on Android: `AndroidApp::vm_as_ptr()` and `AndroidApp::activity_as_ptr()`). Both must
    /// stay valid for as long as this value is used.
    pub unsafe fn from_raw(
        vm: *mut c_void,
        activity: *mut c_void,
    ) -> Result<ActivityOrientation, OrientationError> {
        if vm.is_null() || activity.is_null() {
            return Err(OrientationError(
                "the JavaVM or the activity pointer is null".to_string(),
            ));
        }
        // Safety: forwarded from this function's contract.
        let vm = unsafe { JavaVM::from_raw(vm.cast()) };
        Ok(ActivityOrientation {
            vm,
            activity: activity.cast(),
        })
    }
}

impl OrientationControl for ActivityOrientation {
    fn request(&self, orientation: ScreenOrientation) -> Result<(), OrientationError> {
        let field = match orientation {
            ScreenOrientation::Landscape => FIELD_LANDSCAPE,
            ScreenOrientation::Portrait => FIELD_PORTRAIT,
        };
        self.vm
            .attach_current_thread(|env| -> jni::errors::Result<()> {
                // Safety: `self.activity` is a live global reference, see `from_raw`.
                let activity = unsafe { env.as_cast_raw::<Global<JObject>>(&self.activity)? };
                let value = env
                    .get_static_field(ACTIVITY_INFO_CLASS, field, jni_sig!("I"))?
                    .i()?;
                env.call_method(
                    &*activity,
                    SET_REQUESTED_ORIENTATION,
                    jni_sig!("(I)V"),
                    &[JValue::Int(value)],
                )?;
                Ok(())
            })
            .map_err(|error| OrientationError(error.to_string()))
    }
}

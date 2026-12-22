// Rust 2021 | crates/app/tests/orientation_jvm.rs | ActivityOrientation against a real JVM with a fake Activity | host with a JDK (javac + libjvm)
//! Run with: cargo test -p pocketframe-app --test orientation_jvm -- --ignored
//!
//! The fake `android.content.pm.ActivityInfo` uses made-up constants (4242 / 1717) so the test proves the
//! values are read from the class and not written into the Rust code. What this cannot prove: that the
//! real Android runtime accepts `setRequestedOrientation` from the native thread (needs a device).
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use jni::objects::{Global, JObject, Reference};
use jni::{jni_sig, jni_str, InitArgsBuilder, JavaVM};
use pocketframe_app::orientation::activity::ActivityOrientation;
use pocketframe_app::orientation::{OrientationControl, ScreenOrientation};

const FAKE_LANDSCAPE: i32 = 4242;
const FAKE_PORTRAIT: i32 = 1717;

const ACTIVITY_INFO_JAVA: &str = "package android.content.pm;
public class ActivityInfo {
    public static final int SCREEN_ORIENTATION_SENSOR_LANDSCAPE = 4242;
    public static final int SCREEN_ORIENTATION_PORTRAIT = 1717;
}
";

const FAKE_ACTIVITY_JAVA: &str = "package fake;
public class FakeActivity {
    public int last = -1;
    public int calls = 0;
    public void setRequestedOrientation(int value) { last = value; calls++; }
}
";

const BROKEN_ACTIVITY_JAVA: &str = "package fake;
public class BrokenActivity {
    public void setRequestedOrientation(int value) { throw new IllegalStateException(\"not allowed here\"); }
}
";

fn compile_fakes() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bloxsketch-jni-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let src = dir.join("src");
    let out = dir.join("classes");
    for (path, text) in [
        ("android/content/pm/ActivityInfo.java", ACTIVITY_INFO_JAVA),
        ("fake/FakeActivity.java", FAKE_ACTIVITY_JAVA),
        ("fake/BrokenActivity.java", BROKEN_ACTIVITY_JAVA),
    ] {
        let file = src.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
    }
    fs::create_dir_all(&out).unwrap();
    let status = Command::new("javac")
        .arg("-d")
        .arg(&out)
        .args([
            "android/content/pm/ActivityInfo.java",
            "fake/FakeActivity.java",
            "fake/BrokenActivity.java",
        ])
        .current_dir(&src)
        .status()
        .expect("javac must be on PATH for this test");
    assert!(status.success(), "javac failed");
    out
}

fn new_global(vm: &JavaVM, class: &'static jni::strings::JNIStr) -> Global<JObject<'static>> {
    vm.attach_current_thread(|env| -> jni::errors::Result<_> {
        let local = env.new_object(class, jni_sig!("()V"), &[])?;
        env.new_global_ref(local)
    })
    .expect("create the fake activity")
}

fn read_int(
    vm: &JavaVM,
    object: &Global<JObject<'static>>,
    field: &'static jni::strings::JNIStr,
) -> i32 {
    vm.attach_current_thread(|env| -> jni::errors::Result<i32> {
        env.get_field(object, field, jni_sig!("I"))?.i()
    })
    .expect("read a field of the fake activity")
}

#[test]
#[ignore = "needs a JDK: javac on PATH and a JVM that java-locator finds (JAVA_HOME)"]
fn orientation_requests_reach_set_requested_orientation() {
    let classes = compile_fakes();
    let args = InitArgsBuilder::new()
        .option(format!("-Djava.class.path={}", classes.display()))
        .build()
        .expect("JVM arguments");
    let vm = JavaVM::new(args).expect("start a JVM");

    let activity = new_global(&vm, jni_str!("fake/FakeActivity"));
    let orientation =
        unsafe { ActivityOrientation::from_raw(vm.get_raw().cast(), activity.as_raw().cast()) }
            .expect("wrap the fake activity");

    assert_eq!(read_int(&vm, &activity, jni_str!("calls")), 0);
    orientation
        .request(ScreenOrientation::Landscape)
        .expect("landscape request");
    assert_eq!(read_int(&vm, &activity, jni_str!("last")), FAKE_LANDSCAPE);
    orientation
        .request(ScreenOrientation::Portrait)
        .expect("portrait request");
    assert_eq!(read_int(&vm, &activity, jni_str!("last")), FAKE_PORTRAIT);
    assert_eq!(read_int(&vm, &activity, jni_str!("calls")), 2);

    // The same value again is still a call (the platform decides what to do with it).
    orientation
        .request(ScreenOrientation::Portrait)
        .expect("repeat request");
    assert_eq!(read_int(&vm, &activity, jni_str!("calls")), 3);

    // A Java exception becomes an error and leaves the thread usable.
    let broken = new_global(&vm, jni_str!("fake/BrokenActivity"));
    let failing =
        unsafe { ActivityOrientation::from_raw(vm.get_raw().cast(), broken.as_raw().cast()) }
            .unwrap();
    let error = failing
        .request(ScreenOrientation::Landscape)
        .expect_err("the fake throws");
    assert!(
        error.0.contains("exception") || error.0.contains("Exception"),
        "{error}"
    );
    orientation
        .request(ScreenOrientation::Landscape)
        .expect("still works after a failed call");
    assert_eq!(read_int(&vm, &activity, jni_str!("last")), FAKE_LANDSCAPE);

    // Null pointers are refused before any JNI call.
    assert!(
        unsafe { ActivityOrientation::from_raw(std::ptr::null_mut(), std::ptr::null_mut()) }
            .is_err()
    );
}

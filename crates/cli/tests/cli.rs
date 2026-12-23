// Rust 2021 | crates/cli/tests/cli.rs | runs the real `pocketframe` binary | host
use std::path::PathBuf;
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pocketframe"))
        .args(args)
        .output()
        .expect("the pocketframe binary starts")
}

fn scratch_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pocketframe-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Width and height from the IHDR chunk of a PNG file.
fn png_size(bytes: &[u8]) -> (u32, u32) {
    assert!(
        bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "the output is a PNG file"
    );
    let read = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    (read(16), read(20))
}

/// Zip entry names are stored uncompressed, so a byte search finds them.
fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn sample_inspect_export_pipeline() {
    let dir = scratch_dir("pipeline");
    let project = dir.join("demo.pframe");
    let bundle = dir.join("demo.zip");
    let (project_arg, bundle_arg) = (project.to_str().unwrap(), bundle.to_str().unwrap());

    let out = run(&["sample", project_arg]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("2 screens, 21 nodes"));

    let out = run(&["inspect", project_arg]);
    assert!(out.status.success());
    let tree = text(&out.stdout);
    assert!(tree.contains("project 'Sample app': 2 screens, 21 nodes, 0 assets"));
    assert!(tree.contains("Login [frame] x=0 y=0 w=390 h=844"));
    assert!(tree.contains("  Logo [ellipse] x=147 y=231 w=96 h=96"));

    let out = run(&[
        "export",
        project_arg,
        bundle_arg,
        "--screen",
        "Home",
        "--pretty",
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let summary = text(&out.stdout);
    assert!(summary.contains("screens:      1"));
    assert!(summary.contains("warnings:     0"));
    let zip = std::fs::read(&bundle).unwrap();
    assert!(zip.starts_with(b"PK"), "the output is a zip file");

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn existing_outputs_are_not_overwritten_without_force() {
    let dir = scratch_dir("force");
    let project = dir.join("demo.pframe");
    let arg = project.to_str().unwrap();

    assert!(run(&["sample", arg]).status.success());
    let first = std::fs::read(&project).unwrap();
    std::fs::write(&project, b"keep me").unwrap();

    let out = run(&["sample", arg]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("already exists"));
    assert_eq!(std::fs::read(&project).unwrap(), b"keep me");

    assert!(run(&["sample", arg, "--force"]).status.success());
    assert_eq!(std::fs::read(&project).unwrap(), first);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn failures_and_misuse_use_different_exit_codes() {
    let dir = scratch_dir("codes");
    let project = dir.join("demo.pframe");
    let bundle = dir.join("demo.zip");
    let (project_arg, bundle_arg) = (project.to_str().unwrap(), bundle.to_str().unwrap());
    assert!(run(&["sample", project_arg]).status.success());

    let out = run(&["export", project_arg, bundle_arg, "--screen", "Nope"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("no screen named 'Nope' (available: Login, Home)"));
    assert!(!bundle.exists(), "nothing is written when the export fails");

    let out = run(&["inspect", dir.join("missing.pframe").to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));

    std::fs::write(&project, b"this is not a project").unwrap();
    assert_eq!(run(&["inspect", project_arg]).status.code(), Some(1));

    assert_eq!(run(&["frobnicate"]).status.code(), Some(2));
    assert_eq!(run(&["sample"]).status.code(), Some(2));
    assert_eq!(run(&["export", project_arg]).status.code(), Some(2));
    assert_eq!(
        run(&["export", project_arg, bundle_arg, "--bogus"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        run(&["export", project_arg, bundle_arg, "--screen"])
            .status
            .code(),
        Some(2)
    );

    assert!(run(&["--help"]).status.success());
    assert!(run(&[]).status.success());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn render_draws_a_screen_or_the_whole_canvas() {
    let dir = scratch_dir("render");
    let project = dir.join("demo.pframe");
    let project_arg = project.to_str().unwrap();
    assert!(run(&["sample", project_arg]).status.success());

    let home = dir.join("home.png");
    let out = run(&[
        "render",
        project_arg,
        home.to_str().unwrap(),
        "--screen",
        "Home",
        "--scale",
        "1",
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("(390x844,"));
    assert_eq!(png_size(&std::fs::read(&home).unwrap()), (390, 844));

    // two pixels per design pixel unless --scale says otherwise
    let login = dir.join("login.png");
    let out = run(&[
        "render",
        project_arg,
        login.to_str().unwrap(),
        "--screen",
        "Login",
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(png_size(&std::fs::read(&login).unwrap()), (780, 1688));

    // no --screen: both screens (x=0 and x=470, 390 wide) with a 40 unit margin on every side
    let canvas = dir.join("canvas.png");
    let out = run(&[
        "render",
        project_arg,
        canvas.to_str().unwrap(),
        "--scale",
        "1",
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(png_size(&std::fs::read(&canvas).unwrap()), (940, 924));

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn render_reports_bad_input_and_keeps_existing_files() {
    let dir = scratch_dir("render-errors");
    let project = dir.join("demo.pframe");
    let png = dir.join("out.png");
    let (project_arg, png_arg) = (project.to_str().unwrap(), png.to_str().unwrap());
    assert!(run(&["sample", project_arg]).status.success());

    let out = run(&["render", project_arg, png_arg, "--screen", "Nope"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("no screen named 'Nope' (available: Login, Home)"));
    let out = run(&["render", project_arg, png_arg, "--scale", "99"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("is not usable"));
    assert!(!png.exists(), "nothing is written when the render fails");

    assert_eq!(
        run(&["render", project_arg, png_arg, "--scale", "big"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        run(&[
            "render",
            project_arg,
            png_arg,
            "--screen",
            "Home",
            "--screen",
            "Login"
        ])
        .status
        .code(),
        Some(2)
    );
    assert_eq!(run(&["render", project_arg]).status.code(), Some(2));

    assert!(run(&["render", project_arg, png_arg, "--scale", "1"])
        .status
        .success());
    let first = std::fs::read(&png).unwrap();
    let out = run(&["render", project_arg, png_arg, "--scale", "2"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("already exists"));
    assert_eq!(std::fs::read(&png).unwrap(), first);
    assert!(
        run(&["render", project_arg, png_arg, "--scale", "2", "--force"])
            .status
            .success()
    );
    assert_ne!(std::fs::read(&png).unwrap(), first);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn export_bundles_a_preview_of_each_exported_screen() {
    let dir = scratch_dir("previews");
    let project = dir.join("demo.pframe");
    let project_arg = project.to_str().unwrap();
    assert!(run(&["sample", project_arg]).status.success());

    let all = dir.join("all.zip");
    let out = run(&["export", project_arg, all.to_str().unwrap()]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("previews:     2"));
    let zip = std::fs::read(&all).unwrap();
    assert!(contains(&zip, b"previews/Login.png") && contains(&zip, b"previews/Home.png"));

    let one = dir.join("one.zip");
    let out = run(&[
        "export",
        project_arg,
        one.to_str().unwrap(),
        "--screen",
        "Home",
        "--scale",
        "1",
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("previews:     1"));
    let zip = std::fs::read(&one).unwrap();
    assert!(contains(&zip, b"previews/Home.png") && !contains(&zip, b"previews/Login.png"));

    let bare = dir.join("bare.zip");
    let out = run(&[
        "export",
        project_arg,
        bare.to_str().unwrap(),
        "--no-previews",
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert!(text(&out.stdout).contains("previews:     0"));
    assert!(!contains(&std::fs::read(&bare).unwrap(), b"previews/"));

    // a scale the renderer rejects fails the export instead of silently dropping the previews
    let bad = dir.join("bad.zip");
    let out = run(&["export", project_arg, bad.to_str().unwrap(), "--scale", "0"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(!bad.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

// Rust 2021 | crates/cli/src/main.rs | command-line front end for pocketframe-core | host (Windows, macOS, Linux)
use std::collections::BTreeSet;
use std::fmt::Display;
use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::ExitCode;

use pocketframe_core::export::{write_bundle, ExportOptions, FramePreview};
use pocketframe_core::persist::{load_project_from_path, save_project};
use pocketframe_core::sample::sample_document;
use pocketframe_core::{Document, NodeId};
use pocketframe_render::render::DEFAULT_PREVIEW_SCALE;
use pocketframe_render::{frame_previews, render_canvas, render_screen, FontBook, RenderError};

const USAGE: &str = "\
pocketframe - PocketFrame command-line tool

USAGE:
    pocketframe sample  <out.pframe> [--force]
    pocketframe inspect <project.pframe>
    pocketframe render  <project.pframe> <out.png> [--screen <name>] [--scale <n>] [--force]
    pocketframe export  <project.pframe> <out.zip> [--screen <name>]... [--pretty]
                        [--no-previews] [--scale <n>] [--force]

COMMANDS:
    sample    write a demo project with two phone screens
    inspect   print the screens and the node tree of a project
    render    draw one screen, or every screen side by side, to a PNG
    export    write the bundle (PROMPT.md, design.json, previews, assets) to upload to an AI

OPTIONS:
    --screen <name>   render or export only this screen (export: repeatable)
    --scale <n>       PNG pixels per design pixel (default 2)
    --no-previews     export without the rendered PNG of each screen
    --pretty          indent design.json for reading (larger file)
    --force           overwrite an existing output file

EXIT CODES:
    0 success, 1 the command failed, 2 wrong usage
";

enum CliError {
    Usage(String),
    Failed(String),
}

fn usage(message: impl Into<String>) -> CliError {
    CliError::Usage(message.into())
}

fn fail(error: impl Display) -> CliError {
    CliError::Failed(error.to_string())
}

#[derive(Default)]
struct Parsed {
    positional: Vec<String>,
    force: bool,
    pretty: bool,
    screens: Vec<String>,
    /// PNG pixels per design pixel; `None` means `DEFAULT_PREVIEW_SCALE`. The renderer checks the range.
    scale: Option<f32>,
    no_previews: bool,
}

fn parse(args: &[String]) -> Result<Parsed, CliError> {
    let mut parsed = Parsed::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--force" => parsed.force = true,
            "--pretty" => parsed.pretty = true,
            "--no-previews" => parsed.no_previews = true,
            "--scale" => {
                let text = iter.next().ok_or_else(|| usage("--scale needs a number"))?;
                let value = text
                    .parse::<f32>()
                    .map_err(|_| usage(format!("--scale needs a number, got '{text}'")))?;
                parsed.scale = Some(value);
            }
            "--screen" => {
                let name = iter
                    .next()
                    .ok_or_else(|| usage("--screen needs a screen name"))?;
                parsed.screens.push(name.clone());
            }
            flag if flag.starts_with("--") => return Err(usage(format!("unknown option {flag}"))),
            _ => parsed.positional.push(arg.clone()),
        }
    }
    Ok(parsed)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(CliError::Usage(message)) => {
            eprintln!("{message}\n\n{USAGE}");
            ExitCode::from(2)
        }
        Err(CliError::Failed(message)) => {
            eprintln!("error: {message}");
            ExitCode::from(1)
        }
    }
}

fn run(args: &[String]) -> Result<(), CliError> {
    let Some((command, rest)) = args.split_first() else {
        print!("{USAGE}");
        return Ok(());
    };
    match command.as_str() {
        "sample" => cmd_sample(rest),
        "inspect" => cmd_inspect(rest),
        "render" => cmd_render(rest),
        "export" => cmd_export(rest),
        "help" | "--help" | "-h" => {
            print!("{USAGE}");
            Ok(())
        }
        other => Err(usage(format!("unknown command '{other}'"))),
    }
}

/// Creates the file, refusing to replace an existing one unless `force` is set.
fn write_output(path: &Path, bytes: &[u8], force: bool) -> Result<(), CliError> {
    let mut options = OpenOptions::new();
    options.write(true);
    if force {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    let mut file = options.open(path).map_err(|error| {
        if error.kind() == ErrorKind::AlreadyExists {
            fail(format!(
                "{} already exists (use --force to overwrite it)",
                path.display()
            ))
        } else {
            fail(format!("cannot write {}: {error}", path.display()))
        }
    })?;
    file.write_all(bytes)
        .map_err(|error| fail(format!("cannot write {}: {error}", path.display())))
}

fn kib(bytes: usize) -> String {
    format!("{:.1} KiB", bytes as f64 / 1024.0)
}

fn cmd_sample(args: &[String]) -> Result<(), CliError> {
    let parsed = parse(args)?;
    let [output] = parsed.positional.as_slice() else {
        return Err(usage("sample needs exactly one output path"));
    };
    let doc = sample_document().map_err(fail)?;
    let bytes = save_project(&doc).map_err(fail)?;
    write_output(Path::new(output), &bytes, parsed.force)?;
    println!(
        "wrote {output} ({}): {} screens, {} nodes",
        kib(bytes.len()),
        doc.roots().len(),
        doc.node_count()
    );
    Ok(())
}

fn print_tree(doc: &Document, id: NodeId, depth: usize) {
    let Some(node) = doc.node(id) else {
        return;
    };
    let rect = node.rect;
    println!(
        "{}{} [{}] x={} y={} w={} h={}",
        "  ".repeat(depth),
        node.name,
        node.kind.label(),
        rect.x,
        rect.y,
        rect.w,
        rect.h
    );
    for child in &node.children {
        print_tree(doc, *child, depth + 1);
    }
}

fn cmd_inspect(args: &[String]) -> Result<(), CliError> {
    let parsed = parse(args)?;
    let [input] = parsed.positional.as_slice() else {
        return Err(usage("inspect needs exactly one project path"));
    };
    let doc = load_project_from_path(Path::new(input)).map_err(fail)?;
    println!(
        "project '{}': {} screens, {} nodes, {} assets",
        doc.name(),
        doc.roots().len(),
        doc.node_count(),
        doc.assets().len()
    );
    for root in doc.roots() {
        print_tree(&doc, *root, 0);
    }
    Ok(())
}

fn resolve_screens(doc: &Document, names: &[String]) -> Result<Option<Vec<NodeId>>, CliError> {
    if names.is_empty() {
        return Ok(None);
    }
    let mut chosen = BTreeSet::new();
    for name in names {
        let found = doc
            .roots()
            .iter()
            .copied()
            .find(|id| doc.node(*id).is_some_and(|n| n.name == *name));
        match found {
            Some(id) => {
                chosen.insert(id);
            }
            None => {
                let available: Vec<&str> = doc
                    .roots()
                    .iter()
                    .filter_map(|id| doc.node(*id))
                    .map(|n| n.name.as_str())
                    .collect();
                return Err(fail(format!(
                    "no screen named '{name}' (available: {})",
                    available.join(", ")
                )));
            }
        }
    }
    Ok(Some(chosen.into_iter().collect()))
}

fn cmd_render(args: &[String]) -> Result<(), CliError> {
    let parsed = parse(args)?;
    let [input, output] = parsed.positional.as_slice() else {
        return Err(usage("render needs <project.pframe> <out.png>"));
    };
    if parsed.screens.len() > 1 {
        return Err(usage(
            "render writes one PNG: give --screen once, or leave it out to draw every screen",
        ));
    }
    let doc = load_project_from_path(Path::new(input)).map_err(fail)?;
    // Encode before touching the disk: a failed render leaves no file behind.
    let picture = render_png(
        &doc,
        &parsed.screens,
        parsed.scale.unwrap_or(DEFAULT_PREVIEW_SCALE),
    )?;
    write_output(Path::new(output), &picture.png, parsed.force)?;

    println!(
        "wrote {output} ({}x{}, {})",
        picture.width,
        picture.height,
        kib(picture.png.len())
    );
    for note in &picture.notes {
        eprintln!("note: {note}");
    }
    Ok(())
}

struct RenderedPng {
    png: Vec<u8>,
    width: u32,
    height: u32,
    /// Things the picture does not show faithfully (substituted fonts, undecodable images).
    notes: Vec<String>,
}

/// The picture for `render`: the named screen, or every screen side by side when no name is given.
fn render_png(doc: &Document, screens: &[String], scale: f32) -> Result<RenderedPng, CliError> {
    let fonts = FontBook::bundled();
    let rendered = match resolve_screens(doc, screens)? {
        Some(ids) => {
            let Some(&screen) = ids.first() else {
                return Err(usage("--screen needs a screen name"));
            };
            render_screen(doc, screen, scale, &fonts)
        }
        None => render_canvas(doc, scale, &fonts),
    }
    .map_err(fail)?;
    let png = rendered.encode_png().map_err(fail)?;
    Ok(RenderedPng {
        png,
        width: rendered.pixmap.width(),
        height: rendered.pixmap.height(),
        notes: rendered.warnings,
    })
}

/// One PNG per exported screen. PROMPT.md says "a PNG preview of each screen" whenever a bundle has
/// previews, so a screen that cannot be drawn (too many pixels at this scale, say) drops all of them
/// and is reported as a note instead of leaving a partial set. A scale outside the allowed range is a
/// mistake in the command line and fails the export.
fn render_previews(
    doc: &Document,
    screens: &[NodeId],
    scale: f32,
) -> Result<(Vec<FramePreview>, Vec<String>), CliError> {
    let fonts = FontBook::bundled();
    match frame_previews(doc, screens, scale, &fonts) {
        Ok(set) => Ok((set.previews, set.warnings)),
        Err(error @ RenderError::InvalidScale(_)) => Err(fail(error)),
        Err(error) => Ok((Vec::new(), vec![format!("previews skipped: {error}")])),
    }
}

fn cmd_export(args: &[String]) -> Result<(), CliError> {
    let parsed = parse(args)?;
    let [input, output] = parsed.positional.as_slice() else {
        return Err(usage("export needs <project.pframe> <out.zip>"));
    };
    let doc = load_project_from_path(Path::new(input)).map_err(fail)?;
    let screens = resolve_screens(&doc, &parsed.screens)?;
    let (previews, notes) = if parsed.no_previews {
        (Vec::new(), Vec::new())
    } else {
        let exported = screens.clone().unwrap_or_else(|| doc.roots().to_vec());
        render_previews(
            &doc,
            &exported,
            parsed.scale.unwrap_or(DEFAULT_PREVIEW_SCALE),
        )?
    };
    let options = ExportOptions {
        screens,
        pretty_json: parsed.pretty,
        ..ExportOptions::default()
    };
    let (bytes, report) = write_bundle(&doc, &options, &previews).map_err(fail)?;
    write_output(Path::new(output), &bytes, parsed.force)?;

    println!("wrote {output} ({})", kib(bytes.len()));
    println!("  screens:      {}", report.screens);
    println!("  nodes:        {}", report.nodes);
    println!(
        "  design.json:  {} (about {} tokens, rule of thumb)",
        kib(report.design_json_bytes),
        report.approx_tokens
    );
    println!("  previews:     {}", report.previews);
    println!("  warnings:     {}", report.warnings.len());
    for warning in &report.warnings {
        eprintln!("warning: {warning}");
    }
    for note in &notes {
        eprintln!("note: {note}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|text| (*text).to_owned()).collect()
    }

    fn parsed(list: &[&str]) -> Parsed {
        match parse(&args(list)) {
            Ok(parsed) => parsed,
            Err(_) => panic!("{list:?} should parse"),
        }
    }

    fn is_usage_error(list: &[&str]) -> bool {
        matches!(parse(&args(list)), Err(CliError::Usage(_)))
    }

    #[test]
    fn render_options_default_to_the_preview_scale_with_previews_on() {
        let parsed = parsed(&["a.pframe", "b.zip"]);
        assert_eq!(parsed.positional, ["a.pframe", "b.zip"]);
        assert_eq!(parsed.scale, None);
        assert!(!parsed.no_previews);
    }

    #[test]
    fn scale_and_no_previews_are_read_wherever_they_appear() {
        let parsed = parsed(&["--scale", "1.5", "a.pframe", "--no-previews", "b.zip"]);
        assert_eq!(parsed.positional, ["a.pframe", "b.zip"]);
        assert_eq!(parsed.scale, Some(1.5));
        assert!(parsed.no_previews);
    }

    #[test]
    fn a_missing_or_non_numeric_scale_is_a_usage_error() {
        assert!(is_usage_error(&["a", "b", "--scale"]));
        assert!(is_usage_error(&["a", "b", "--scale", "big"]));
        assert!(is_usage_error(&["a", "b", "--scale", "--force"]));
        // range problems (0, negative, 99) are the renderer's to report, not the parser's
        assert_eq!(parsed(&["--scale", "-1"]).scale, Some(-1.0));
    }

    fn sample() -> Document {
        match sample_document() {
            Ok(doc) => doc,
            Err(error) => panic!("the sample document should build: {error}"),
        }
    }

    fn message(error: CliError) -> String {
        match error {
            CliError::Usage(text) | CliError::Failed(text) => text,
        }
    }

    fn rendered(doc: &Document, names: &[&str], scale: f32) -> RenderedPng {
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        match render_png(doc, &names, scale) {
            Ok(picture) => picture,
            Err(error) => panic!("render failed: {}", message(error)),
        }
    }

    /// Width and height from the IHDR chunk, so the test does not trust the struct it checks.
    fn png_size(png: &[u8]) -> (u32, u32) {
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "not a PNG");
        let read = |at: usize| u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]);
        (read(16), read(20))
    }

    #[test]
    fn render_png_draws_one_screen_at_design_size_times_scale() {
        let doc = sample();
        let one_to_one = rendered(&doc, &["Home"], 1.0);
        assert_eq!((one_to_one.width, one_to_one.height), (390, 844));
        assert_eq!(png_size(&one_to_one.png), (390, 844));
        let retina = rendered(&doc, &["Login"], DEFAULT_PREVIEW_SCALE);
        assert_eq!(png_size(&retina.png), (780, 1688));
    }

    #[test]
    fn render_png_without_a_name_draws_every_screen_on_the_canvas() {
        // screens at x=0 and x=470 (390 wide, 844 high) plus a 40 unit margin on every side
        let picture = rendered(&sample(), &[], 1.0);
        assert_eq!(png_size(&picture.png), (940, 924));
    }

    #[test]
    fn render_png_reports_unknown_screens_and_unusable_scales() {
        let doc = sample();
        let names =
            |list: &[&str]| -> Vec<String> { list.iter().map(|name| (*name).to_owned()).collect() };
        let unknown = render_png(&doc, &names(&["Nope"]), 1.0)
            .err()
            .map(message)
            .unwrap_or_default();
        assert!(
            unknown.contains("no screen named 'Nope' (available: Login, Home)"),
            "{unknown}"
        );
        for scale in [0.0, -1.0, 99.0, f32::NAN, f32::INFINITY] {
            let text = render_png(&doc, &[], scale)
                .err()
                .map(message)
                .unwrap_or_default();
            assert!(text.contains("is not usable"), "scale {scale}: {text}");
        }
    }

    #[test]
    fn previews_cover_every_exported_screen_or_none() {
        let doc = sample();
        let screens = doc.roots().to_vec();
        let (previews, notes) = match render_previews(&doc, &screens, 1.0) {
            Ok(result) => result,
            Err(error) => panic!("previews failed: {}", message(error)),
        };
        assert_eq!(
            previews.iter().map(|p| p.screen).collect::<Vec<_>>(),
            screens
        );
        assert!(previews.iter().all(|p| png_size(&p.png) == (390, 844)));
        assert!(notes.is_empty(), "{notes:?}");

        // Too many pixels at this scale: drop every preview and say why, the export still works.
        let (previews, notes) = match render_previews(&doc, &screens, 16.0) {
            Ok(result) => result,
            Err(error) => panic!(
                "an oversized preview must not fail the export: {}",
                message(error)
            ),
        };
        assert!(previews.is_empty());
        assert!(
            notes.iter().any(|note| note.contains("previews skipped")),
            "{notes:?}"
        );

        // A scale the renderer rejects is a mistake in the command line and fails.
        let text = render_previews(&doc, &screens, 0.0)
            .err()
            .map(message)
            .unwrap_or_default();
        assert!(text.contains("is not usable"), "{text}");
    }
}

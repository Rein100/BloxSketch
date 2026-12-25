// Rust 2021 | crates/render/examples/render_sample.rs | renders the sample document to PNG files | desktop dev tool
//! Usage: `cargo run -p pocketframe-render --example render_sample -- <output dir> [scale]`
//!
//! Writes `login.png`, `home.png`, `canvas.png`, `editor_view.png` (canvas camera with a selection and
//! a marquee, as the editor draws it) and `zoom_card.png` (the balance card at 4x).
use std::path::PathBuf;
use std::process::ExitCode;

use pocketframe_core::geometry::Rect;
use pocketframe_core::node::NodeId;
use pocketframe_core::sample::{sample_document, HOME_SCREEN, LOGIN_SCREEN};
use pocketframe_core::Document;
use pocketframe_render::render::{
    render_canvas, render_screen, render_viewport, ViewportRequest, CANVAS_BACKGROUND,
};
use pocketframe_render::{Camera, FontBook, RenderOutput, Selection};

fn find(doc: &Document, name: &str) -> Result<NodeId, String> {
    doc.preorder()
        .into_iter()
        .find(|id| doc.node(*id).is_some_and(|n| n.name == name))
        .ok_or_else(|| format!("the sample document has no node named {name}"))
}

fn save(dir: &std::path::Path, name: &str, output: &RenderOutput) -> Result<(), String> {
    let png = output.encode_png().map_err(|e| e.to_string())?;
    let path = dir.join(name);
    std::fs::write(&path, png).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    println!(
        "{:<18} {}x{}",
        name,
        output.pixmap.width(),
        output.pixmap.height()
    );
    for warning in &output.warnings {
        println!("  note: {warning}");
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(
        args.next()
            .ok_or("usage: render_sample <output dir> [scale]")?,
    );
    let scale: f32 = match args.next() {
        Some(text) => text
            .parse()
            .map_err(|_| format!("'{text}' is not a number"))?,
        None => 2.0,
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;

    let doc = sample_document().map_err(|e| e.to_string())?;
    let fonts = FontBook::bundled();
    let login = find(&doc, LOGIN_SCREEN)?;
    let home = find(&doc, HOME_SCREEN)?;
    let card = find(&doc, "Card")?;

    let render_error = |e: pocketframe_render::RenderError| e.to_string();
    save(
        &dir,
        "login.png",
        &render_screen(&doc, login, scale, &fonts).map_err(render_error)?,
    )?;
    save(
        &dir,
        "home.png",
        &render_screen(&doc, home, scale, &fonts).map_err(render_error)?,
    )?;
    save(
        &dir,
        "canvas.png",
        &render_canvas(&doc, scale / 2.0, &fonts).map_err(render_error)?,
    )?;

    let selection = Selection::from_ids([card]);
    let editor_view = ViewportRequest {
        camera: Camera::new(400.0, 120.0, scale),
        width: (scale * 520.0) as u32,
        height: (scale * 420.0) as u32,
        background: CANVAS_BACKGROUND,
        selection: Some(&selection),
        marquee: Some(Rect::new(520.0, 400.0, 300.0, 120.0)),
        dpr: scale,
    };
    save(
        &dir,
        "editor_view.png",
        &render_viewport(&doc, &editor_view, &fonts).map_err(render_error)?,
    )?;

    let zoom = ViewportRequest {
        camera: Camera::new(495.0, 190.0, 4.0),
        width: 1360,
        height: 800,
        background: CANVAS_BACKGROUND,
        selection: None,
        marquee: None,
        dpr: 1.0,
    };
    save(
        &dir,
        "zoom_card.png",
        &render_viewport(&doc, &zoom, &fonts).map_err(render_error)?,
    )?;
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

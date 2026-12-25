// Rust 2021 | crates/core/tests/pipeline.rs | end to end: sample -> edit -> save -> load -> export | host
use pocketframe_core::command::PropChange;
use pocketframe_core::export::{write_bundle, ExportOptions};
use pocketframe_core::node::{NodeKind, SizeMode, TextData};
use pocketframe_core::persist::{load_project, save_project};
use pocketframe_core::sample::{sample_document, HOME_SCREEN};
use pocketframe_core::{Document, Editor, Node, NodeId, Rect, Rgba};

fn by_name(doc: &Document, name: &str) -> NodeId {
    doc.preorder()
        .into_iter()
        .find(|id| doc.node(*id).is_some_and(|n| n.name == name))
        .unwrap_or_else(|| panic!("no node named {name}"))
}

fn rect_of(doc: &Document, name: &str) -> Rect {
    doc.node(by_name(doc, name)).unwrap().rect
}

#[test]
fn a_saved_and_reloaded_project_exports_identical_bytes() {
    let doc = sample_document().unwrap();
    let reloaded = load_project(&save_project(&doc).unwrap()).unwrap();
    assert_eq!(reloaded, doc);

    let options = ExportOptions::default();
    let before = write_bundle(&doc, &options, &[]).unwrap().0;
    let after = write_bundle(&reloaded, &options, &[]).unwrap().0;
    assert_eq!(before, after);
}

#[test]
fn ids_are_never_reused_after_loading() {
    let doc = load_project(&save_project(&sample_document().unwrap()).unwrap()).unwrap();
    let highest = doc.preorder().iter().map(|id| id.0).max().unwrap();
    let mut editor = Editor::new(doc);
    let screen = editor.document().roots()[0];
    let fresh = editor
        .add_node(
            Some(screen),
            None,
            Node::rectangle("Extra", Rect::new(0.0, 0.0, 10.0, 10.0)),
        )
        .unwrap();
    assert!(fresh.0 > highest);
    assert!(editor.document().validate().is_ok());
}

#[test]
fn resizing_a_screen_moves_children_by_their_constraints() {
    let mut editor = Editor::new(sample_document().unwrap());
    let home = by_name(editor.document(), HOME_SCREEN);
    let before = editor.document().clone();

    editor
        .resize_node(home, Rect::new(470.0, 0.0, 430.0, 932.0))
        .unwrap();
    let doc = editor.document();
    assert_eq!(rect_of(doc, "TopBar"), Rect::new(0.0, 0.0, 430.0, 96.0));
    assert_eq!(rect_of(doc, "Card"), Rect::new(55.0, 200.0, 320.0, 180.0));
    assert_eq!(
        rect_of(doc, "AddButton"),
        Rect::new(350.0, 756.0, 56.0, 56.0)
    );
    assert_eq!(
        rect_of(doc, "BottomNav"),
        Rect::new(0.0, 852.0, 430.0, 80.0)
    );
    // BottomNav is an auto-layout row with space-between: three 88-wide tabs in 382 px of inner width
    assert_eq!(rect_of(doc, "TabHome"), Rect::new(24.0, 16.0, 88.0, 48.0));
    assert_eq!(
        rect_of(doc, "TabSearch"),
        Rect::new(171.0, 16.0, 88.0, 48.0)
    );
    assert_eq!(
        rect_of(doc, "TabProfile"),
        Rect::new(318.0, 16.0, 88.0, 48.0)
    );
    // children of nodes that did not change size stay put
    assert_eq!(rect_of(doc, "Heading"), Rect::new(24.0, 52.0, 200.0, 28.0));

    assert!(editor.undo().unwrap());
    assert_eq!(*editor.document(), before);
}

#[test]
fn exports_follow_edits_and_undo() {
    let mut editor = Editor::new(sample_document().unwrap());
    let title = by_name(editor.document(), "Title");
    let design_json = |doc: &Document| -> String {
        let (bytes, _) = write_bundle(doc, &ExportOptions::default(), &[]).unwrap();
        let archive = zip_entry(&bytes, "design.json");
        String::from_utf8(archive).unwrap()
    };

    assert!(design_json(editor.document()).contains("Welcome back"));
    let NodeKind::Text(old) = editor.document().node(title).unwrap().kind.clone() else {
        panic!("Title is a text node");
    };
    let new_text = TextData {
        content: "Hello again".to_owned(),
        ..old
    };
    editor
        .set(title, PropChange::Kind(NodeKind::Text(new_text)))
        .unwrap();
    let edited = design_json(editor.document());
    assert!(edited.contains("Hello again") && !edited.contains("Welcome back"));

    editor.undo().unwrap();
    assert!(design_json(editor.document()).contains("Welcome back"));
}

#[test]
fn switching_a_fill_child_to_fixed_changes_the_exported_size() {
    let mut editor = Editor::new(sample_document().unwrap());
    let button = by_name(editor.document(), "LoginButton");
    editor
        .resize_node(button, Rect::new(0.0, 0.0, 200.0, 52.0))
        .unwrap();
    let node = editor.document().node(button).unwrap();
    assert_eq!(node.sizing.horizontal, SizeMode::Fixed);
    assert_eq!(node.rect.w, 200.0);

    let (bytes, _) = write_bundle(editor.document(), &ExportOptions::default(), &[]).unwrap();
    let design: serde_json::Value =
        serde_json::from_slice(&zip_entry(&bytes, "design.json")).unwrap();
    let login = &design["screens"][0]["root"]["children"];
    let exported = login
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "LoginButton")
        .unwrap();
    assert_eq!(exported["size"]["xScale"], 0.0);
    assert_eq!(exported["size"]["xOffset"], 200);
}

#[test]
fn text_colour_alpha_survives_the_whole_pipeline() {
    let mut editor = Editor::new(sample_document().unwrap());
    let title = by_name(editor.document(), "Title");
    let NodeKind::Text(mut text) = editor.document().node(title).unwrap().kind.clone() else {
        panic!("Title is a text node");
    };
    text.color = Rgba::rgba(255, 0, 0, 51);
    editor
        .set(title, PropChange::Kind(NodeKind::Text(text)))
        .unwrap();
    let doc = load_project(&save_project(editor.document()).unwrap()).unwrap();
    let (bytes, _) = write_bundle(&doc, &ExportOptions::default(), &[]).unwrap();
    let design: serde_json::Value =
        serde_json::from_slice(&zip_entry(&bytes, "design.json")).unwrap();
    let title_json = design["screens"][0]["root"]["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Title")
        .unwrap();
    assert_eq!(title_json["text"]["color"], serde_json::json!([255, 0, 0]));
    assert_eq!(title_json["text"]["transparency"], 0.8);
}

/// Reads one entry of a zip without depending on crate internals.
fn zip_entry(zip: &[u8], name: &str) -> Vec<u8> {
    use std::io::Read;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
    let mut file = archive.by_name(name).unwrap();
    let mut out = Vec::new();
    file.read_to_end(&mut out).unwrap();
    out
}

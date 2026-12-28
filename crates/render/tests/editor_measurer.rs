// Rust 2021 | crates/render/tests/editor_measurer.rs | FontBook as the Editor's text measurer | all targets
use pocketframe_core::command::PropChange;
use pocketframe_core::layout::TextMeasurer;
use pocketframe_core::node::{NodeKind, SizeMode, Sizing, TextData};
use pocketframe_core::{Document, Editor, Node, NodeId, Rect, Rgba};
use pocketframe_render::FontBook;

fn editor_with_hugging_label(fonts: Option<&FontBook>, text: &TextData) -> (Editor, NodeId) {
    let mut editor = Editor::new(Document::new("measure"));
    editor.set_text_measurer(fonts.map(|book| Box::new(book.clone()) as Box<dyn TextMeasurer>));
    let screen = editor
        .add_node(
            None,
            None,
            Node::frame("Screen", Rect::new(0.0, 0.0, 300.0, 200.0)),
        )
        .unwrap();
    let label = editor
        .add_node(
            Some(screen),
            None,
            Node::text("Label", Rect::new(10.0, 12.0, 5.0, 5.0), text.clone())
                .with_sizing(Sizing::new(SizeMode::Hug, SizeMode::Hug)),
        )
        .unwrap();
    (editor, label)
}

#[test]
fn hugging_text_takes_the_size_the_bundled_font_measures() {
    let fonts = FontBook::bundled();
    let text = TextData::new("Log in", 16.0, Rgba::BLACK);
    let expected = fonts.measure(&text, None);
    assert!(
        expected.w.is_finite() && expected.w > 20.0 && expected.h >= 16.0,
        "a 16 px label should measure a plausible size, got {expected:?}"
    );

    let (editor, label) = editor_with_hugging_label(Some(&fonts), &text);
    let rect = editor.document().node(label).unwrap().rect;
    assert_eq!(
        (rect.x, rect.y),
        (10.0, 12.0),
        "the label keeps its top-left anchor"
    );
    assert_eq!((rect.w, rect.h), (expected.w, expected.h));
}

#[test]
fn wider_text_hugs_wider_and_the_edit_undoes_in_one_step() {
    let fonts = FontBook::bundled();
    let short = TextData::new("Hi", 16.0, Rgba::BLACK);
    let long = TextData::new("Hi there, friend", 16.0, Rgba::BLACK);
    let (mut editor, label) = editor_with_hugging_label(Some(&fonts), &short);
    let before = editor.document().node(label).unwrap().rect;

    editor
        .set(label, PropChange::Kind(NodeKind::Text(long.clone())))
        .unwrap();
    let after = editor.document().node(label).unwrap().rect;
    assert!(after.w > before.w, "{before:?} -> {after:?}");
    assert_eq!(after.w, fonts.measure(&long, None).w);

    assert!(editor.undo().unwrap());
    assert_eq!(editor.document().node(label).unwrap().rect, before);
}

#[test]
fn without_a_measurer_the_stored_size_is_kept() {
    let text = TextData::new("Log in", 16.0, Rgba::BLACK);
    let (editor, label) = editor_with_hugging_label(None, &text);
    let rect = editor.document().node(label).unwrap().rect;
    assert_eq!((rect.w, rect.h), (5.0, 5.0));
}

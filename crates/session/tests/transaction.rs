// Rust 2021 | crates/session/tests/transaction.rs | Editor transactions (one undo step per drag) | all targets
use pocketframe_core::command::PropChange;
use pocketframe_core::{Document, Editor, Node, NodeId, Rect};

fn editor_with_box() -> (Editor, NodeId) {
    let mut doc = Document::new("t");
    let screen = doc
        .add_node(
            None,
            None,
            Node::frame("S", Rect::new(0.0, 0.0, 400.0, 400.0)),
        )
        .unwrap();
    let node = doc
        .add_node(
            Some(screen),
            None,
            Node::rectangle("Box", Rect::new(10.0, 10.0, 50.0, 50.0)),
        )
        .unwrap();
    (Editor::new(doc), node)
}

fn rect_of(editor: &Editor, id: NodeId) -> Rect {
    editor.document().node(id).unwrap().rect
}

fn move_to(editor: &mut Editor, id: NodeId, x: f32) {
    editor
        .set(id, PropChange::Rect(Rect::new(x, 10.0, 50.0, 50.0)))
        .unwrap();
}

#[test]
fn a_transaction_is_one_undo_step() {
    let (mut editor, id) = editor_with_box();
    editor.begin_transaction();
    for x in [20.0, 30.0, 40.0] {
        move_to(&mut editor, id, x);
    }
    editor.commit_transaction();
    assert!(!editor.in_transaction());
    assert_eq!(rect_of(&editor, id).x, 40.0);

    assert!(editor.undo().unwrap());
    assert_eq!(rect_of(&editor, id).x, 10.0);
    assert!(!editor.can_undo(), "the three edits were one step");
    assert!(editor.redo().unwrap());
    assert_eq!(rect_of(&editor, id).x, 40.0);
    assert!(editor.undo().unwrap());
    assert_eq!(rect_of(&editor, id).x, 10.0);
}

#[test]
fn rollback_leaves_no_trace() {
    let (mut editor, id) = editor_with_box();
    move_to(&mut editor, id, 15.0);
    editor.begin_transaction();
    move_to(&mut editor, id, 99.0);
    move_to(&mut editor, id, 120.0);
    editor.rollback_transaction().unwrap();
    assert!(!editor.in_transaction());
    assert_eq!(rect_of(&editor, id).x, 15.0);
    assert!(editor.undo().unwrap());
    assert_eq!(rect_of(&editor, id).x, 10.0);
    assert!(!editor.can_undo());
}

#[test]
fn an_empty_or_single_edit_transaction_changes_nothing_else() {
    let (mut editor, id) = editor_with_box();
    editor.begin_transaction();
    editor.commit_transaction();
    assert!(!editor.can_undo());

    editor.begin_transaction();
    move_to(&mut editor, id, 33.0);
    editor.commit_transaction();
    assert!(editor.undo().unwrap());
    assert_eq!(rect_of(&editor, id).x, 10.0);
}

#[test]
fn undo_and_redo_wait_while_a_transaction_is_open() {
    let (mut editor, id) = editor_with_box();
    move_to(&mut editor, id, 20.0);
    editor.begin_transaction();
    assert!(!editor.undo().unwrap());
    assert!(!editor.redo().unwrap());
    editor.commit_transaction();
    assert!(editor.undo().unwrap());
}

#[test]
fn a_long_transaction_does_not_push_older_history_out() {
    let (mut editor, id) = editor_with_box();
    move_to(&mut editor, id, 11.0); // history entry before the transaction
    editor.begin_transaction();
    for step in 0..300 {
        move_to(&mut editor, id, 12.0 + step as f32 * 0.5);
    }
    editor.commit_transaction();

    assert!(editor.undo().unwrap());
    assert_eq!(rect_of(&editor, id).x, 11.0);
    assert!(editor.undo().unwrap());
    assert_eq!(rect_of(&editor, id).x, 10.0);
    assert!(!editor.can_undo());
}

#[test]
fn a_new_edit_after_a_commit_clears_redo_like_any_edit() {
    let (mut editor, id) = editor_with_box();
    editor.begin_transaction();
    move_to(&mut editor, id, 20.0);
    move_to(&mut editor, id, 30.0);
    editor.commit_transaction();
    editor.undo().unwrap();
    assert!(editor.can_redo());
    move_to(&mut editor, id, 77.0);
    assert!(!editor.can_redo());
}

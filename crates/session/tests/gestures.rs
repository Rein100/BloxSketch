// Rust 2021 | crates/session/tests/gestures.rs | EditorSession gesture state machine on a small document | all targets
use pocketframe_core::geometry::Size;
use pocketframe_core::node::{
    AutoLayout, CrossAlign, Direction, MainAlign, NodeKind, Padding, TextData,
};
use pocketframe_core::{Document, Editor, Node, NodeId, Rect, Rgba};
use pocketframe_render::camera::Camera;
use pocketframe_render::{FontBook, Point};
use pocketframe_session::{EditorSession, GestureConfig, InputEvent, Tool, ViewState};

const VIEW: Size = Size::new(1000.0, 900.0);

/// Screen S (0,0,400,800): A (50,50,100,100), B (200,50,100,100), group G (50,300,300,200) holding
/// Inner (20,20,100,50) and Label (150,20,100,30), and a row with an auto-layout list holding C1.
/// Screen T (500,0,400,800) is empty.
struct Scene {
    session: EditorSession,
    a: NodeId,
    b: NodeId,
    screen: NodeId,
    other_screen: NodeId,
    group: NodeId,
    inner: NodeId,
    label: NodeId,
    row: NodeId,
    c1: NodeId,
}

fn scene() -> Scene {
    let mut doc = Document::new("gestures");
    let screen = doc
        .add_node(
            None,
            None,
            Node::frame("S", Rect::new(0.0, 0.0, 400.0, 800.0)),
        )
        .unwrap();
    let other_screen = doc
        .add_node(
            None,
            None,
            Node::frame("T", Rect::new(500.0, 0.0, 400.0, 800.0)),
        )
        .unwrap();
    let a = doc
        .add_node(
            Some(screen),
            None,
            Node::rectangle("A", Rect::new(50.0, 50.0, 100.0, 100.0)),
        )
        .unwrap();
    let b = doc
        .add_node(
            Some(screen),
            None,
            Node::rectangle("B", Rect::new(200.0, 50.0, 100.0, 100.0)),
        )
        .unwrap();
    let group = doc
        .add_node(
            Some(screen),
            None,
            Node::frame("G", Rect::new(50.0, 300.0, 300.0, 200.0)),
        )
        .unwrap();
    let inner = doc
        .add_node(
            Some(group),
            None,
            Node::rectangle("Inner", Rect::new(20.0, 20.0, 100.0, 50.0)),
        )
        .unwrap();
    let label = doc
        .add_node(
            Some(group),
            None,
            Node::text(
                "Label",
                Rect::new(150.0, 20.0, 100.0, 30.0),
                TextData::new("Hello", 16.0, Rgba::BLACK),
            ),
        )
        .unwrap();
    let list = AutoLayout {
        direction: Direction::Horizontal,
        spacing: 4.0,
        padding: Padding::all(4.0),
        main_align: MainAlign::Start,
        cross_align: CrossAlign::Start,
    };
    let row = doc
        .add_node(
            Some(screen),
            None,
            Node::frame("Row", Rect::new(50.0, 600.0, 300.0, 100.0)).with_auto_layout(list),
        )
        .unwrap();
    let c1 = doc
        .add_node(
            Some(row),
            None,
            Node::rectangle("C1", Rect::new(0.0, 0.0, 50.0, 50.0)),
        )
        .unwrap();

    let mut session = EditorSession::new(Editor::new(doc), VIEW, GestureConfig::default());
    session.set_camera(Camera::new(0.0, 0.0, 1.0));
    Scene {
        session,
        a,
        b,
        screen,
        other_screen,
        group,
        inner,
        label,
        row,
        c1,
    }
}

fn p(x: f32, y: f32) -> Point {
    Point::new(x, y)
}

fn down(s: &mut EditorSession, id: u64, x: f32, y: f32, t: u64) -> pocketframe_session::Update {
    s.handle(InputEvent::PointerDown {
        id,
        pos: p(x, y),
        time_ms: t,
    })
}

fn mv(s: &mut EditorSession, id: u64, x: f32, y: f32) -> pocketframe_session::Update {
    s.handle(InputEvent::PointerMove {
        id,
        pos: p(x, y),
        time_ms: 0,
    })
}

fn up(s: &mut EditorSession, id: u64, x: f32, y: f32, t: u64) -> pocketframe_session::Update {
    s.handle(InputEvent::PointerUp {
        id,
        pos: p(x, y),
        time_ms: t,
    })
}

fn tap(s: &mut EditorSession, x: f32, y: f32, t: u64) -> pocketframe_session::Update {
    down(s, 1, x, y, t);
    up(s, 1, x, y, t + 40)
}

fn drag(s: &mut EditorSession, from: (f32, f32), to: (f32, f32)) {
    down(s, 1, from.0, from.1, 0);
    mv(s, 1, (from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
    mv(s, 1, to.0, to.1);
    up(s, 1, to.0, to.1, 50);
}

fn rect(s: &EditorSession, id: NodeId) -> Rect {
    s.document().node(id).unwrap().rect
}

fn selected(s: &EditorSession) -> Vec<NodeId> {
    s.selection().ids().to_vec()
}

fn sorted(mut ids: Vec<NodeId>) -> Vec<NodeId> {
    ids.sort();
    ids
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn tap_picks_the_screen_child_then_the_screen_then_nothing() {
    let mut sc = scene();
    let update = tap(&mut sc.session, 100.0, 100.0, 0);
    assert!(update.selection_changed && update.redraw);
    assert_eq!(selected(&sc.session), [sc.a]);

    tap(&mut sc.session, 380.0, 780.0, 1000);
    assert_eq!(
        selected(&sc.session),
        [sc.screen],
        "empty screen area selects the screen"
    );

    let update = tap(&mut sc.session, 450.0, 880.0, 2000);
    assert!(update.selection_changed);
    assert!(sc.session.selection().is_empty(), "empty canvas clears");
    assert!(!sc.session.editor().can_undo(), "selecting is not an edit");
}

#[test]
fn a_finger_that_lands_a_little_off_a_shape_still_picks_it() {
    let mut sc = scene();
    tap(&mut sc.session, 160.0, 100.0, 0); // 10 px right of A
    assert_eq!(selected(&sc.session), [sc.a]);
}

#[test]
fn tapping_inside_a_group_selects_the_group_and_a_double_tap_goes_deeper() {
    let mut sc = scene();
    tap(&mut sc.session, 100.0, 340.0, 0);
    assert_eq!(selected(&sc.session), [sc.group]);
    let update = tap(&mut sc.session, 100.0, 340.0, 150);
    assert_eq!(selected(&sc.session), [sc.inner]);
    assert_eq!(update.edit_text, None, "a rectangle has no text to edit");

    // a slow second tap is just another tap: it picks the group again
    tap(&mut sc.session, 100.0, 340.0, 5000);
    assert_eq!(selected(&sc.session), [sc.group]);
}

#[test]
fn double_tapping_text_asks_the_host_to_edit_it() {
    let mut sc = scene();
    tap(&mut sc.session, 250.0, 335.0, 0);
    assert_eq!(selected(&sc.session), [sc.group]);
    let update = tap(&mut sc.session, 250.0, 335.0, 120);
    assert_eq!(selected(&sc.session), [sc.label]);
    assert_eq!(update.edit_text, Some(sc.label));
}

#[test]
fn multi_select_mode_toggles_with_taps() {
    let mut sc = scene();
    sc.session.set_multi_select(true);
    tap(&mut sc.session, 100.0, 100.0, 0);
    tap(&mut sc.session, 250.0, 100.0, 1000);
    assert_eq!(sorted(selected(&sc.session)), sorted(vec![sc.a, sc.b]));
    tap(&mut sc.session, 100.0, 100.0, 2000);
    assert_eq!(selected(&sc.session), [sc.b]);
    tap(&mut sc.session, 450.0, 880.0, 3000);
    assert_eq!(
        selected(&sc.session),
        [sc.b],
        "an empty tap keeps the selection in multi mode"
    );
}

#[test]
fn dragging_a_node_selects_and_moves_it_as_one_undo_step() {
    let mut sc = scene();
    let update = {
        down(&mut sc.session, 1, 100.0, 100.0, 0);
        mv(&mut sc.session, 1, 120.0, 110.0)
    };
    assert!(update.document_changed && update.selection_changed);
    mv(&mut sc.session, 1, 140.0, 120.0);
    up(&mut sc.session, 1, 140.0, 120.0, 80);

    assert_eq!(selected(&sc.session), [sc.a]);
    assert_eq!(rect(&sc.session, sc.a), Rect::new(90.0, 70.0, 100.0, 100.0));

    let update = sc.session.undo();
    assert!(update.document_changed);
    assert_eq!(rect(&sc.session, sc.a), Rect::new(50.0, 50.0, 100.0, 100.0));
    assert!(
        !sc.session.editor().can_undo(),
        "the whole drag was one step"
    );
    sc.session.redo();
    assert_eq!(rect(&sc.session, sc.a), Rect::new(90.0, 70.0, 100.0, 100.0));
}

#[test]
fn moves_snap_to_whole_design_pixels_and_follow_the_zoom() {
    let mut sc = scene();
    drag(&mut sc.session, (100.0, 100.0), (110.4, 100.0));
    assert_eq!(rect(&sc.session, sc.a).x, 60.0);

    sc.session.set_camera(Camera::new(0.0, 0.0, 2.0));
    sc.session.undo();
    drag(&mut sc.session, (200.0, 200.0), (260.0, 200.0)); // 60 px at 2x = 30 design px
    assert_eq!(rect(&sc.session, sc.a).x, 80.0);
}

#[test]
fn moving_a_selected_group_moves_children_once() {
    let mut sc = scene();
    tap(&mut sc.session, 100.0, 340.0, 0); // group
    sc.session.set_multi_select(true);
    tap(&mut sc.session, 100.0, 100.0, 1000); // A
    drag(&mut sc.session, (100.0, 100.0), (130.0, 100.0));
    assert_eq!(rect(&sc.session, sc.a).x, 80.0);
    assert_eq!(rect(&sc.session, sc.group).x, 80.0);
    assert_eq!(
        rect(&sc.session, sc.inner).x,
        20.0,
        "children keep their position inside the group"
    );
}

#[test]
fn a_node_in_an_auto_layout_list_is_not_dragged() {
    let mut sc = scene();
    let before = rect(&sc.session, sc.c1);
    // (80, 630) is inside C1 and far from the row's resize handles
    tap(&mut sc.session, 80.0, 630.0, 0);
    assert_eq!(selected(&sc.session), [sc.row]);
    tap(&mut sc.session, 80.0, 630.0, 100);
    assert_eq!(selected(&sc.session), [sc.c1]);
    drag(&mut sc.session, (80.0, 630.0), (200.0, 650.0));
    assert_eq!(rect(&sc.session, sc.c1), before);
    assert!(!sc.session.editor().can_undo());
}

#[test]
fn dragging_a_screen_background_draws_a_marquee_but_a_selected_screen_moves() {
    let mut sc = scene();
    down(&mut sc.session, 1, 380.0, 200.0, 0);
    mv(&mut sc.session, 1, 120.0, 20.0);
    let marquee = sc.session.marquee().expect("marquee while dragging");
    assert!(
        near(marquee.x, 120.0)
            && near(marquee.y, 20.0)
            && near(marquee.w, 260.0)
            && near(marquee.h, 180.0)
    );
    assert_eq!(sorted(selected(&sc.session)), sorted(vec![sc.a, sc.b]));
    up(&mut sc.session, 1, 120.0, 20.0, 60);
    assert!(sc.session.marquee().is_none());
    assert_eq!(sorted(selected(&sc.session)), sorted(vec![sc.a, sc.b]));
    assert!(!sc.session.editor().can_undo());

    tap(&mut sc.session, 380.0, 780.0, 1000);
    assert_eq!(selected(&sc.session), [sc.screen]);
    drag(&mut sc.session, (380.0, 780.0), (380.0, 740.0));
    assert_eq!(rect(&sc.session, sc.screen).y, -40.0);
}

#[test]
fn a_marquee_on_empty_canvas_picks_screens() {
    let mut sc = scene();
    drag(&mut sc.session, (450.0, 850.0), (50.0, 20.0));
    assert_eq!(selected(&sc.session), [sc.screen]);
    assert!(!selected(&sc.session).contains(&sc.other_screen));

    // multi mode adds to what is already selected
    sc.session.set_multi_select(true);
    drag(&mut sc.session, (450.0, 850.0), (880.0, 20.0));
    assert_eq!(
        sorted(selected(&sc.session)),
        sorted(vec![sc.screen, sc.other_screen])
    );
}

#[test]
fn dragging_a_corner_handle_resizes_in_one_undo_step() {
    let mut sc = scene();
    tap(&mut sc.session, 100.0, 100.0, 0);
    drag(&mut sc.session, (150.0, 150.0), (180.0, 160.0)); // bottom-right handle
    assert_eq!(rect(&sc.session, sc.a), Rect::new(50.0, 50.0, 130.0, 110.0));
    sc.session.undo();
    assert_eq!(rect(&sc.session, sc.a), Rect::new(50.0, 50.0, 100.0, 100.0));
    assert!(!sc.session.editor().can_undo());

    drag(&mut sc.session, (50.0, 50.0), (40.0, 40.0)); // top-left grows up and left
    assert_eq!(rect(&sc.session, sc.a), Rect::new(40.0, 40.0, 110.0, 110.0));
}

#[test]
fn locked_aspect_keeps_the_ratio_on_corners() {
    let mut sc = scene();
    tap(&mut sc.session, 100.0, 100.0, 0);
    sc.session.set_lock_aspect(true);
    drag(&mut sc.session, (150.0, 150.0), (180.0, 150.0));
    let r = rect(&sc.session, sc.a);
    assert!(near(r.w, 130.0) && near(r.h, 130.0), "{r:?}");
}

#[test]
fn a_resize_never_flips_or_collapses() {
    let mut sc = scene();
    tap(&mut sc.session, 100.0, 100.0, 0);
    drag(&mut sc.session, (150.0, 150.0), (-200.0, -200.0));
    let r = rect(&sc.session, sc.a);
    assert!(
        r.w >= 1.0 && r.h >= 1.0 && r.x == 50.0 && r.y == 50.0,
        "{r:?}"
    );
}

#[test]
fn resizing_a_multi_selection_scales_every_node_about_the_box() {
    let mut sc = scene();
    sc.session.set_multi_select(true);
    tap(&mut sc.session, 100.0, 100.0, 0);
    tap(&mut sc.session, 250.0, 100.0, 1000);
    sc.session.set_multi_select(false);
    // combined box (50,50)-(300,150); drag its right-middle handle 50 px to the right
    drag(&mut sc.session, (300.0, 100.0), (350.0, 100.0));
    let (a, b) = (rect(&sc.session, sc.a), rect(&sc.session, sc.b));
    assert!(near(a.x, 50.0) && near(a.w, 120.0), "{a:?}");
    assert!(near(b.x, 230.0) && near(b.w, 120.0), "{b:?}");
    assert!(near(a.h, 100.0) && near(b.h, 100.0));
    sc.session.undo();
    assert_eq!(
        rect(&sc.session, sc.b),
        Rect::new(200.0, 50.0, 100.0, 100.0)
    );
    assert!(!sc.session.editor().can_undo());
}

#[test]
fn a_second_finger_cancels_the_edit_and_pinches() {
    let mut sc = scene();
    down(&mut sc.session, 1, 100.0, 100.0, 0);
    mv(&mut sc.session, 1, 140.0, 120.0);
    assert_eq!(rect(&sc.session, sc.a).x, 90.0);

    let update = down(&mut sc.session, 2, 500.0, 500.0, 10);
    assert!(update.document_changed, "the partial move was taken back");
    assert_eq!(rect(&sc.session, sc.a), Rect::new(50.0, 50.0, 100.0, 100.0));
    assert!(!sc.session.editor().can_undo());

    mv(&mut sc.session, 2, 700.0, 500.0);
    assert!(sc.session.camera().zoom > 1.0);
    up(&mut sc.session, 2, 700.0, 500.0, 90);
    up(&mut sc.session, 1, 140.0, 120.0, 100);
    assert!(!sc.session.editor().can_undo());
}

#[test]
fn pinch_zooms_about_the_midpoint() {
    let mut sc = scene();
    down(&mut sc.session, 1, 400.0, 300.0, 0);
    down(&mut sc.session, 2, 500.0, 300.0, 0);
    let anchor = sc.session.camera().screen_to_world(p(450.0, 300.0));
    mv(&mut sc.session, 1, 350.0, 300.0);
    mv(&mut sc.session, 2, 550.0, 300.0);
    let camera = sc.session.camera();
    assert!(near(camera.zoom, 2.0), "{camera:?}");
    let after = camera.screen_to_world(p(450.0, 300.0));
    assert!(near(after.x, anchor.x) && near(after.y, anchor.y));
}

#[test]
fn the_finger_left_after_a_pinch_pans_and_selects_nothing() {
    let mut sc = scene();
    down(&mut sc.session, 1, 400.0, 300.0, 0);
    down(&mut sc.session, 2, 500.0, 300.0, 0);
    up(&mut sc.session, 1, 400.0, 300.0, 50);
    let x = sc.session.camera().x;
    mv(&mut sc.session, 2, 470.0, 300.0);
    assert!(near(sc.session.camera().x, x + 30.0));
    up(&mut sc.session, 2, 470.0, 300.0, 90);
    assert!(sc.session.selection().is_empty());
    assert!(!sc.session.gesture_active());
}

#[test]
fn the_hand_tool_pans_with_one_finger_and_never_edits() {
    let mut sc = scene();
    sc.session.set_tool(Tool::Hand);
    assert_eq!(sc.session.tool(), Tool::Hand);
    drag(&mut sc.session, (500.0, 500.0), (450.0, 480.0));
    let camera = sc.session.camera();
    assert!(near(camera.x, 50.0) && near(camera.y, 20.0), "{camera:?}");
    assert!(sc.session.selection().is_empty());
    tap(&mut sc.session, 100.0, 100.0, 0);
    assert!(sc.session.selection().is_empty());
}

#[test]
fn the_camera_cannot_be_panned_away_from_the_design() {
    let mut sc = scene();
    sc.session.set_tool(Tool::Hand);
    drag(&mut sc.session, (900.0, 800.0), (-5000.0, -5000.0));
    let camera = sc.session.camera();
    let centre = camera.screen_to_world(p(VIEW.w / 2.0, VIEW.h / 2.0));
    assert!(
        centre.x >= 0.0 && centre.x <= 900.0 && centre.y >= 0.0 && centre.y <= 800.0,
        "{centre:?}"
    );
}

#[test]
fn cancel_takes_back_the_drag() {
    let mut sc = scene();
    down(&mut sc.session, 1, 100.0, 100.0, 0);
    mv(&mut sc.session, 1, 160.0, 130.0);
    assert_ne!(rect(&sc.session, sc.a).x, 50.0);
    let update = sc.session.handle(InputEvent::PointerCancel { id: 1 });
    assert!(update.document_changed);
    assert_eq!(rect(&sc.session, sc.a), Rect::new(50.0, 50.0, 100.0, 100.0));
    assert!(!sc.session.editor().can_undo());
    assert!(!sc.session.gesture_active());
}

#[test]
fn cancelling_a_marquee_restores_the_old_selection() {
    let mut sc = scene();
    tap(&mut sc.session, 250.0, 100.0, 0);
    down(&mut sc.session, 1, 380.0, 200.0, 1000);
    mv(&mut sc.session, 1, 20.0, 20.0);
    assert!(sc.session.selection().len() >= 2);
    sc.session.handle(InputEvent::PointerCancel { id: 1 });
    assert_eq!(selected(&sc.session), [sc.b]);
    assert!(sc.session.marquee().is_none());
}

#[test]
fn wheel_zooms_about_the_cursor_or_pans() {
    let mut sc = scene();
    let world = sc.session.camera().screen_to_world(p(300.0, 300.0));
    sc.session.handle(InputEvent::Wheel {
        pos: p(300.0, 300.0),
        delta: p(0.0, -2.0),
        zoom: true,
    });
    let camera = sc.session.camera();
    assert!(near(camera.zoom, 1.1 * 1.1), "{camera:?}");
    let after = camera.screen_to_world(p(300.0, 300.0));
    assert!(near(after.x, world.x) && near(after.y, world.y));

    let y = camera.y;
    sc.session.handle(InputEvent::Wheel {
        pos: p(0.0, 0.0),
        delta: p(0.0, 33.0),
        zoom: false,
    });
    assert!(near(sc.session.camera().y, y + 33.0 / camera.zoom));
}

#[test]
fn rotating_the_device_keeps_the_view_centre() {
    let mut sc = scene();
    sc.session.set_camera(Camera::new(100.0, 100.0, 1.0));
    let centre = sc.session.camera().screen_to_world(p(500.0, 450.0));
    let update = sc.session.set_viewport(Size::new(700.0, 500.0), 2.0);
    assert!(update.camera_changed);
    let after = sc.session.camera().screen_to_world(p(350.0, 250.0));
    assert!(
        near(after.x, centre.x) && near(after.y, centre.y),
        "{after:?} vs {centre:?}"
    );
    assert_eq!(sc.session.viewport(), Size::new(700.0, 500.0));
}

#[test]
fn view_state_round_trip_drops_ids_that_vanished_and_repairs_the_camera() {
    let mut sc = scene();
    tap(&mut sc.session, 100.0, 100.0, 0);
    sc.session.set_camera(Camera::new(30.0, 40.0, 1.5));
    let saved = sc.session.view_state();

    let mut other = scene();
    assert!(!other.session.restore_view(&saved));
    assert_eq!(selected(&other.session), [other.a]);
    assert_eq!(other.session.camera(), Camera::new(30.0, 40.0, 1.5));

    let broken = ViewState {
        camera: Camera {
            x: f32::NAN,
            y: 1.0,
            zoom: f32::INFINITY,
        },
        selection: pocketframe_render::Selection::from_ids([sc.a, NodeId(9999)]),
    };
    assert!(
        other.session.restore_view(&broken),
        "id 9999 does not exist"
    );
    assert_eq!(selected(&other.session), [other.a]);
    let camera = other.session.camera();
    assert!(
        camera.x.is_finite()
            && camera.y.is_finite()
            && camera.zoom.is_finite()
            && camera.zoom > 0.0
    );
}

#[test]
fn delete_and_duplicate_are_single_undo_steps() {
    let mut sc = scene();
    sc.session.set_multi_select(true);
    tap(&mut sc.session, 100.0, 100.0, 0);
    tap(&mut sc.session, 250.0, 100.0, 1000);
    let update = sc.session.delete_selection();
    assert!(update.document_changed && update.selection_changed);
    assert!(
        sc.session.document().node(sc.a).is_none() && sc.session.document().node(sc.b).is_none()
    );
    assert!(sc.session.selection().is_empty());
    sc.session.undo();
    assert!(
        sc.session.document().node(sc.a).is_some() && sc.session.document().node(sc.b).is_some()
    );
    assert!(!sc.session.editor().can_undo());

    sc.session.set_multi_select(false);
    tap(&mut sc.session, 100.0, 100.0, 5000);
    sc.session.duplicate_selection();
    let copy = selected(&sc.session);
    assert_eq!(copy.len(), 1);
    assert_ne!(copy[0], sc.a);
    assert!(sc
        .session
        .document()
        .node(copy[0])
        .unwrap()
        .name
        .starts_with('A'));
    sc.session.undo();
    assert!(sc.session.document().node(copy[0]).is_none());
    assert!(
        sc.session.selection().is_empty(),
        "the selection followed the undo"
    );
}

#[test]
fn locked_nodes_cannot_be_moved_deleted_or_resized() {
    use pocketframe_core::command::{Command, PropChange};
    let mut doc = Document::new("locked");
    let screen = doc
        .add_node(
            None,
            None,
            Node::frame("S", Rect::new(0.0, 0.0, 400.0, 400.0)),
        )
        .unwrap();
    let a = doc
        .add_node(
            Some(screen),
            None,
            Node::rectangle("A", Rect::new(50.0, 50.0, 100.0, 100.0)),
        )
        .unwrap();
    doc.apply(&Command::Set {
        id: a,
        change: PropChange::Locked(true),
    })
    .unwrap();
    let mut session = EditorSession::new(Editor::new(doc), VIEW, GestureConfig::default());
    session.set_camera(Camera::new(0.0, 0.0, 1.0));

    // a locked node is click-through: the tap lands on the screen instead
    tap(&mut session, 100.0, 100.0, 0);
    assert_eq!(selected(&session), [screen]);
    session.handle(InputEvent::PointerCancel { id: 1 });
    assert!(session.document().node(a).unwrap().locked);
    assert_eq!(
        session.document().node(a).unwrap().rect,
        Rect::new(50.0, 50.0, 100.0, 100.0)
    );
}

#[test]
fn the_session_renders_the_selection_overlay_at_the_viewport_size() {
    let mut sc = scene();
    let fonts = FontBook::bundled();
    tap(&mut sc.session, 100.0, 100.0, 0);
    let frame = sc.session.render(&fonts).expect("render");
    assert_eq!((frame.pixmap.width(), frame.pixmap.height()), (1000, 900));
    let [r, _, b, _] = frame.pixmap.pixel_rgba8(70, 50);
    assert!(
        b > r.saturating_add(60),
        "selection outline is blue: r={r} b={b}"
    );
}

#[test]
fn non_finite_input_is_ignored() {
    let mut sc = scene();
    let update = down(&mut sc.session, 1, f32::NAN, 10.0, 0);
    assert_eq!(update, Default::default());
    assert!(!sc.session.gesture_active());
    let update = sc.session.handle(InputEvent::Wheel {
        pos: p(1.0, 1.0),
        delta: p(f32::INFINITY, 0.0),
        zoom: true,
    });
    assert!(!update.redraw);
    assert!(matches!(
        sc.session.document().node(sc.label).unwrap().kind,
        NodeKind::Text(_)
    ));
}

#[test]
fn selecting_from_the_layers_panel_replaces_toggles_and_ignores_unknown_ids() {
    let mut sc = scene();
    let (a, b) = (sc.a, sc.b);

    let update = sc.session.select(a, false);
    assert!(update.redraw && update.selection_changed);
    assert_eq!(selected(&sc.session), vec![a]);

    assert_eq!(
        sc.session.select(a, false),
        pocketframe_session::Update::default(),
        "same selection: nothing to redraw"
    );

    sc.session.select(b, true);
    assert_eq!(sorted(selected(&sc.session)), sorted(vec![a, b]));
    sc.session.select(a, true);
    assert_eq!(selected(&sc.session), vec![b]);

    sc.session.select(a, false);
    assert_eq!(
        selected(&sc.session),
        vec![a],
        "without toggle the selection is replaced"
    );

    let unknown = pocketframe_core::NodeId(9_999_999);
    assert_eq!(
        sc.session.select(unknown, false),
        pocketframe_session::Update::default()
    );
    assert_eq!(selected(&sc.session), vec![a]);

    assert!(sc.session.clear_selection().selection_changed);
    assert!(selected(&sc.session).is_empty());
    assert_eq!(
        sc.session.clear_selection(),
        pocketframe_session::Update::default()
    );
}

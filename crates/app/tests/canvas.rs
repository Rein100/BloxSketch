// Rust 2021 | crates/app/tests/canvas.rs | when the canvas picture is drawn, and at what resolution | desktop
use pocketframe_app::controller::{AppController, PointerPhase, DRAG_RENDER_SCALE};
use pocketframe_app::orientation::NoOrientation;
use pocketframe_app::pinch::PinchScale;
use pocketframe_app::storage::Storage;
use pocketframe_render::scene::world_rect;

/// The demo project on a phone-sized landscape canvas: 800 x 360 logical at 3 pixels per point.
fn opened() -> AppController {
    let mut controller = AppController::new(Box::new(NoOrientation), Storage::none());
    controller.open_demo_project();
    controller.set_canvas_size(800.0, 360.0, 3.0);
    controller
}

/// Where the middle of a node is on the canvas, in logical pixels.
fn centre_of(controller: &AppController, name: &str) -> (f32, f32) {
    let session = controller.session().expect("a project is open");
    let document = session.document();
    let id = document
        .preorder()
        .into_iter()
        .find(|id| document.node(*id).is_some_and(|n| n.name == name))
        .expect("the node exists");
    let rect = world_rect(document, id).expect("it has a place");
    let camera = session.camera();
    (
        (rect.x + rect.w / 2.0 - camera.x) * camera.zoom / controller.dpr(),
        (rect.y + rect.h / 2.0 - camera.y) * camera.zoom / controller.dpr(),
    )
}

fn drawn_size(controller: &mut AppController) -> Option<(u32, u32)> {
    controller
        .render_frame()
        .expect("drawing works")
        .map(|frame| (frame.width, frame.height))
}

fn selected(controller: &AppController) -> usize {
    controller.session().unwrap().selection().ids().len()
}

const FULL: (u32, u32) = (2400, 1080);
const REDUCED: (u32, u32) = (
    (2400.0 * DRAG_RENDER_SCALE) as u32,
    (1080.0 * DRAG_RENDER_SCALE) as u32,
);

#[test]
fn tapping_an_object_changes_the_overlay_but_does_not_draw_the_picture_again() {
    let mut controller = opened();
    assert_eq!(drawn_size(&mut controller), Some(FULL));
    assert!(controller.overlay().is_empty());

    let (x, y) = centre_of(&controller, "AddButton");
    controller.pointer(PointerPhase::Down, x, y, 1_000);
    assert_eq!(drawn_size(&mut controller), None, "finger down");
    controller.pointer(PointerPhase::Up, x, y, 1_050);
    assert_eq!(selected(&controller), 1);
    assert_eq!(drawn_size(&mut controller), None, "selected");
    let boxes = controller.overlay();
    assert!(boxes.len() > 8, "outline and handles: {}", boxes.len());

    controller.clear_selection();
    assert_eq!(drawn_size(&mut controller), None, "deselected");
    assert!(controller.overlay().is_empty());
}

#[test]
fn panning_is_drawn_small_while_the_finger_is_down_and_sharp_after() {
    let mut controller = opened();
    assert_eq!(drawn_size(&mut controller), Some(FULL));
    controller.set_hand_tool(true);
    controller.pointer(PointerPhase::Down, 400.0, 180.0, 1_000);
    controller.pointer(PointerPhase::Move, 440.0, 200.0, 1_016);
    assert_eq!(drawn_size(&mut controller), Some(REDUCED));
    assert_eq!(drawn_size(&mut controller), None, "no new movement");

    controller.pointer(PointerPhase::Up, 440.0, 200.0, 1_100);
    assert!(controller.take_dirty().frame, "a sharp redraw is asked for");
    assert_eq!(drawn_size(&mut controller), Some(FULL));
    assert_eq!(drawn_size(&mut controller), None);
    assert!(!controller.take_dirty().frame);
}

#[test]
fn a_marquee_only_changes_the_overlay() {
    let mut controller = opened();
    assert_eq!(drawn_size(&mut controller), Some(FULL));
    controller.pointer(PointerPhase::Down, 5.0, 5.0, 1_000);
    controller.pointer(PointerPhase::Move, 200.0, 150.0, 1_016);
    assert_eq!(drawn_size(&mut controller), None);
    assert!(!controller.overlay().is_empty(), "the marquee is shown");
    controller.pointer(PointerPhase::Up, 200.0, 150.0, 1_100);
}

#[test]
fn a_pinch_is_drawn_small_and_sharp_when_it_ends() {
    let mut controller = opened();
    controller.set_pinch_scale(PinchScale::Relative);
    assert_eq!(drawn_size(&mut controller), Some(FULL));
    controller.pinch_started(400.0, 180.0, 1.0, 1_000);
    controller.pinch_updated(400.0, 180.0, 1.5, 1_016);
    assert_eq!(drawn_size(&mut controller), Some(REDUCED));
    controller.pinch_ended(1_100);
    assert_eq!(drawn_size(&mut controller), Some(FULL));
}

#[test]
fn closing_and_opening_again_draws_the_picture_again() {
    let mut controller = opened();
    assert_eq!(drawn_size(&mut controller), Some(FULL));
    controller.close_project();
    controller.open_demo_project();
    assert_eq!(drawn_size(&mut controller), Some(FULL));
}

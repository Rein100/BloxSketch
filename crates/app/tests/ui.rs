// Rust 2021 | crates/app/tests/ui.rs | the Slint shell on a headless software window: screens, input, rotation requests | host
//! Renders the real UI with Slint's software renderer into a buffer and drives it with synthetic
//! pointer and touch events. PNGs of what was drawn go to `target/tmp/ui-snapshots/`.
//! What this cannot show: the Skia renderer Android uses, a real touch screen, the real rotation.
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use i_slint_core::input::TouchPhase;
use i_slint_core::lengths::LogicalPoint;
use i_slint_core::window::WindowInner;
use pocketframe_app::controller::Screen;
use pocketframe_app::orientation::{RecordingOrientation, ScreenOrientation};
use pocketframe_app::pinch::PinchScale;
use pocketframe_app::shell::{AppShell, UiState};
use pocketframe_app::storage::Storage;
use pocketframe_core::persist::load_project_from_path;
use pocketframe_core::{Document, NodeId};
use pocketframe_render::scene::world_rect;
use pocketframe_store::ProjectStore;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::Model;
use slint::{ComponentHandle, LogicalPosition, PhysicalSize, PlatformError, Rgb8Pixel};

struct TestPlatform {
    window: Rc<MinimalSoftwareWindow>,
    clock: Rc<Cell<Duration>>,
}

impl Platform for TestPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.clock.get()
    }
}

struct Harness {
    window: Rc<MinimalSoftwareWindow>,
    clock: Rc<Cell<Duration>>,
    shell_slot: Option<AppShell>,
    orientation: RecordingOrientation,
    scale: f32,
    logical: (u32, u32),
    name: &'static str,
}

impl Harness {
    fn new(name: &'static str, logical: (u32, u32), scale: f32) -> Harness {
        Harness::with_storage(name, logical, scale, Storage::none())
    }

    fn with_storage(
        name: &'static str,
        logical: (u32, u32),
        scale: f32,
        storage: Storage,
    ) -> Harness {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let clock = Rc::new(Cell::new(Duration::ZERO));
        slint::platform::set_platform(Box::new(TestPlatform {
            window: window.clone(),
            clock: clock.clone(),
        }))
        .expect("one platform per test thread");
        let orientation = RecordingOrientation::new();
        let shell =
            AppShell::new(Box::new(orientation.clone()), storage).expect("the shell starts");
        let mut harness = Harness {
            window,
            clock,
            shell_slot: Some(shell),
            orientation,
            scale,
            logical,
            name,
        };
        harness.resize(logical, scale);
        harness
    }

    fn shell(&self) -> &AppShell {
        self.shell_slot.as_ref().expect("the shell is running")
    }

    /// Closes the app (the window is not asked to close) and starts a new one on the same window, as
    /// when the person leaves BloxSketch and opens it again.
    fn restart(&mut self, storage: Storage) {
        self.shell_slot = None;
        self.shell_slot = Some(
            AppShell::new(Box::new(self.orientation.clone()), storage).expect("the shell restarts"),
        );
        let (logical, scale) = (self.logical, self.scale);
        self.resize(logical, scale);
    }

    fn resize(&mut self, logical: (u32, u32), scale: f32) {
        self.logical = logical;
        self.scale = scale;
        self.window
            .window()
            .dispatch_event(WindowEvent::ScaleFactorChanged {
                scale_factor: scale,
            });
        self.window.set_size(PhysicalSize::new(
            (logical.0 as f32 * scale) as u32,
            (logical.1 as f32 * scale) as u32,
        ));
        self.settle();
    }

    /// Lets layout, change handlers and the frame timer run.
    fn settle(&self) {
        for _ in 0..4 {
            self.clock.set(self.clock.get() + Duration::from_millis(20));
            slint::platform::update_timers_and_animations();
            self.draw();
        }
    }

    fn advance(&self, ms: u64) {
        self.clock.set(self.clock.get() + Duration::from_millis(ms));
        slint::platform::update_timers_and_animations();
    }

    fn draw(&self) -> (Vec<u8>, u32, u32) {
        let size = self.window.size();
        let (w, h) = (size.width, size.height);
        let mut buffer = vec![Rgb8Pixel::new(0, 0, 0); (w * h) as usize];
        self.window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, w as usize);
        });
        let rgb: Vec<u8> = buffer.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        (rgb, w, h)
    }

    /// Draws a fresh frame, saves it and returns it.
    fn snapshot(&self, label: &str) -> Snapshot {
        self.settle();
        // A full draw: ask for a repaint so the buffer is not skipped as clean.
        self.window.window().request_redraw();
        let (rgb, width, height) = self.draw();
        let rgba: Vec<u8> = rgb
            .chunks(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect();
        let png = pocketframe_render::png::encode_png(width, height, &rgba).expect("encode png");
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ui-snapshots");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{}-{}.png", self.name, label)), png).unwrap();
        Snapshot { rgb, width, height }
    }

    fn state(&self) -> UiState<'_> {
        self.shell().window().global::<UiState>()
    }

    fn pos(&self, x: f32, y: f32) -> LogicalPosition {
        LogicalPosition::new(x, y)
    }

    fn press(&self, x: f32, y: f32) {
        self.window
            .window()
            .dispatch_event(WindowEvent::PointerMoved {
                position: self.pos(x, y),
            });
        self.window
            .window()
            .dispatch_event(WindowEvent::PointerPressed {
                position: self.pos(x, y),
                button: PointerEventButton::Left,
            });
    }

    fn drag_to(&self, x: f32, y: f32) {
        self.window
            .window()
            .dispatch_event(WindowEvent::PointerMoved {
                position: self.pos(x, y),
            });
        self.advance(10);
    }

    fn release(&self, x: f32, y: f32) {
        self.window
            .window()
            .dispatch_event(WindowEvent::PointerReleased {
                position: self.pos(x, y),
                button: PointerEventButton::Left,
            });
        self.settle();
    }

    fn click(&self, x: f32, y: f32) {
        self.press(x, y);
        self.advance(40);
        self.release(x, y);
    }

    fn touch(&self, id: u64, phase: TouchPhase, x: f32, y: f32) {
        WindowInner::from_pub(self.window.window()).process_touch_input(
            id,
            LogicalPoint::new(x, y),
            phase,
        );
        self.advance(10);
    }

    fn screen_of_node(&self, name: &str) -> (f32, f32) {
        self.shell().with_controller(|c| {
            let session = c.session().expect("a project is open");
            let doc = session.document();
            let id = find(doc, name);
            let rect = world_rect(doc, id).unwrap();
            let camera = session.camera();
            let centre =
                pocketframe_render::Point::new(rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
            let screen = camera.world_to_screen(centre);
            let dpr = c.dpr();
            (screen.x / dpr, screen.y / dpr)
        })
    }

    fn selected_names(&self) -> Vec<String> {
        self.shell().with_controller(|c| {
            let session = c.session().unwrap();
            let doc = session.document();
            session
                .selection()
                .ids()
                .iter()
                .map(|id| doc.node(*id).unwrap().name.clone())
                .collect()
        })
    }

    fn zoom(&self) -> f32 {
        self.shell()
            .with_controller(|c| c.session().unwrap().camera().zoom)
    }

    fn open_demo(&self) {
        self.shell().with_controller(|c| c.open_demo_project());
        self.settle();
    }
}

struct Snapshot {
    rgb: Vec<u8>,
    width: u32,
    height: u32,
}

impl Snapshot {
    fn at(&self, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * self.width + x) * 3) as usize;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }

    /// Separate boxes (x0, y0, x1, y1 inclusive) of pixels close to `colour` inside `region`
    /// (x0, y0, x1, y1 exclusive end): first split into bands of rows, then each band by gaps in x.
    fn colour_boxes(
        &self,
        colour: [u8; 3],
        tolerance: i32,
        region: (u32, u32, u32, u32),
    ) -> Vec<(u32, u32, u32, u32)> {
        let (rx0, ry0, rx1, ry1) = region;
        let near = |x: u32, y: u32| {
            let p = self.at(x, y);
            (0..3).all(|c| (p[c] as i32 - colour[c] as i32).abs() <= tolerance)
        };
        let (rx1, ry1) = (rx1.min(self.width), ry1.min(self.height));
        let mut boxes = Vec::new();
        let mut band_start: Option<u32> = None;
        for y in ry0..=ry1 {
            let hit = y < ry1 && (rx0..rx1).any(|x| near(x, y));
            match (hit, band_start) {
                (true, None) => band_start = Some(y),
                (false, Some(start)) => {
                    band_start = None;
                    let mut group: Option<(u32, u32)> = None;
                    for x in rx0..=rx1 {
                        let column_hit = x < rx1 && (start..y).any(|yy| near(x, yy));
                        group = match (column_hit, group) {
                            (true, None) => Some((x, x)),
                            (true, Some((x0, _))) => Some((x0, x)),
                            (false, Some((x0, last))) if x - last > 6 || x == rx1 => {
                                boxes.push((x0, start, last, y - 1));
                                None
                            }
                            (_, other) => other,
                        };
                    }
                }
                _ => {}
            }
        }
        boxes
    }

    fn non_black_pixels(&self) -> usize {
        self.rgb
            .chunks(3)
            .filter(|p| p[0] > 24 || p[1] > 24 || p[2] > 24)
            .count()
    }
}

fn find(doc: &pocketframe_core::Document, name: &str) -> NodeId {
    doc.preorder()
        .into_iter()
        .find(|id| doc.node(*id).is_some_and(|n| n.name == name))
        .unwrap_or_else(|| panic!("no node named {name}"))
}

const ACCENT: [u8; 3] = [0xF2, 0x9B, 0x45];
const DANGER: [u8; 3] = [0xEF, 0x6B, 0x6B];
/// The recent-list cards: white at 4 % over the black background.
const CARD: [u8; 3] = [10, 10, 10];

type PixelBox = (u32, u32, u32, u32);

/// Orange boxes wider than 200 px below the logo of the 400 x 800 portrait menu.
fn menu_buttons(shot: &Snapshot) -> Vec<PixelBox> {
    shot.colour_boxes(ACCENT, 4, (0, BELOW_LOGO, 400, 800))
        .into_iter()
        .filter(|b| b.2 - b.0 > 200)
        .collect()
}

fn centre_of(b: PixelBox) -> (f32, f32) {
    (((b.0 + b.2) / 2) as f32, ((b.1 + b.3) / 2) as f32)
}

/// Where the buttons of the main menu start in a 400 x 800 portrait window: below the logo (24 px
/// padding + 240 px wide logo * 983 / 1080 = 243 px).
const BELOW_LOGO: u32 = 250;

// ---------------------------------------------------------------------------------------------

#[test]
fn home_without_a_project_folder_offers_new_and_demo_and_says_nothing_is_kept() {
    let h = Harness::new("home", (400, 800), 1.0);
    let shot = h.snapshot("portrait");
    assert_eq!(h.state().get_screen(), 0);
    assert!(h.shell().with_controller(|c| c.screen()) == Screen::Home);
    assert!(!h.state().get_storage_available());
    assert!(!h.state().get_has_continue());

    // The filled button is one box; the outlined one shows as its top and bottom edge (the rounded
    // corners leave a gap in the sides), so three wide boxes in all.
    let wide = menu_buttons(&shot);
    assert_eq!(wide.len(), 3, "a filled and an outlined button: {wide:?}");
    assert!(
        wide[0].3 - wide[0].1 > 40,
        "the filled button is tall: {:?}",
        wide[0]
    );
    assert!(
        wide[2].1 - wide[1].1 > 40,
        "the outlined button is tall: {wide:?}"
    );
    assert!(
        shot.non_black_pixels() > 5_000,
        "the logo picture is drawn on the black background"
    );
    assert_eq!(
        shot.at(2, 2),
        [0, 0, 0],
        "the background is pure black like the logo"
    );
}

#[test]
fn tapping_demo_project_enters_design_mode_in_landscape_and_back_returns_to_portrait() {
    let mut h = Harness::new("flow", (400, 800), 1.0);
    let home = h.snapshot("1-home");
    let outlined = menu_buttons(&home)[1];
    h.click(centre_of(outlined).0, outlined.1 as f32 + 24.0);

    assert_eq!(h.state().get_screen(), 1, "design screen is showing");
    assert_eq!(h.orientation.requests(), vec![ScreenOrientation::Landscape]);

    // The host rotates: the window becomes landscape and the whole design is fitted again.
    h.resize((800, 400), 1.0);
    let design = h.snapshot("2-design-landscape");
    assert!(
        design.non_black_pixels() > 100_000,
        "the canvas shows the sample screens"
    );
    let (zoom, viewport) = h.shell().with_controller(|c| {
        let s = c.session().unwrap();
        (s.camera().zoom, s.viewport())
    });
    assert_eq!((viewport.w, viewport.h), (800.0, 400.0));
    // 860 x 844 of content plus padding in 800 x 400: height decides.
    assert!(zoom > 0.3 && zoom < 0.5, "fitted zoom {zoom}");
    assert_eq!(h.state().get_zoom_percent(), (zoom * 100.0).round() as i32);

    // Back button: first button of the top-left pill (12 + 4 padding, 12 + 4 padding, 48 square).
    h.click(12.0 + 4.0 + 24.0, 12.0 + 4.0 + 24.0);
    assert_eq!(h.state().get_screen(), 0);
    assert_eq!(
        h.orientation.requests(),
        vec![ScreenOrientation::Landscape, ScreenOrientation::Portrait]
    );
}

#[test]
fn a_failed_rotation_request_is_shown_as_a_notice_and_design_mode_still_opens() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let clock = Rc::new(Cell::new(Duration::ZERO));
    slint::platform::set_platform(Box::new(TestPlatform {
        window: window.clone(),
        clock: clock.clone(),
    }))
    .unwrap();
    let failing = RecordingOrientation::failing("setRequestedOrientation refused");
    let shell = AppShell::new(Box::new(failing.clone()), Storage::none()).unwrap();
    window.set_size(PhysicalSize::new(800, 400));
    shell.with_controller(|c| c.open_demo_project());
    shell.sync();
    let state = shell.window().global::<UiState>();
    assert_eq!(state.get_screen(), 1);
    assert!(
        state
            .get_notice()
            .contains("setRequestedOrientation refused"),
        "{}",
        state.get_notice()
    );
    assert_eq!(failing.requests(), vec![ScreenOrientation::Landscape]);

    // The notice goes away by itself.
    clock.set(clock.get() + Duration::from_millis(3500));
    slint::platform::update_timers_and_animations();
    assert_eq!(state.get_notice(), "");
}

fn selection_and_drag_at(scale: f32, name: &'static str) {
    let h = Harness::new(name, (800, 400), scale);
    h.open_demo();
    assert_eq!(h.window.size().width, (800.0 * scale) as u32);
    h.snapshot("1-opened");

    // Tap the round "AddButton" on the Home screen.
    let (x, y) = h.screen_of_node("AddButton");
    h.click(x, y);
    assert_eq!(h.selected_names(), vec!["AddButton".to_string()]);
    assert!(h.state().get_has_selection());
    assert_eq!(h.state().get_inspector_title(), "AddButton");
    assert_eq!(h.state().get_inspector_w(), "56");
    h.snapshot("2-selected");

    // Drag it 40 logical px left and 25 up; one undo step.
    let before = h.shell().with_controller(|c| {
        let s = c.session().unwrap();
        s.document()
            .node(find(s.document(), "AddButton"))
            .unwrap()
            .rect
    });
    let zoom_per_logical = h.zoom() / scale;
    h.press(x, y);
    for step in 1..=8 {
        h.drag_to(x - 5.0 * step as f32, y - 25.0 * step as f32 / 8.0);
    }
    h.release(x - 40.0, y - 25.0);
    let after = h.shell().with_controller(|c| {
        let s = c.session().unwrap();
        s.document()
            .node(find(s.document(), "AddButton"))
            .unwrap()
            .rect
    });
    let moved_x = (after.x - before.x).abs();
    let moved_y = (after.y - before.y).abs();
    assert!(
        (moved_x - 40.0 / zoom_per_logical).abs() <= 1.0,
        "moved {moved_x} design px"
    );
    assert!(
        (moved_y - 25.0 / zoom_per_logical).abs() <= 1.0,
        "moved {moved_y} design px"
    );
    assert!(after.x < before.x && after.y < before.y);
    assert!(h.shell().with_controller(|c| c.toolbar().can_undo));
    assert!(h.state().get_can_undo());

    // The undo button of the top-right pill: five 48 px buttons, undo first.
    let w = 800.0;
    let pill_width = 4.0 + 5.0 * 48.0 + 4.0 * 2.0 + 4.0;
    h.click(w - 12.0 - pill_width + 4.0 + 24.0, 12.0 + 4.0 + 24.0);
    let restored = h.shell().with_controller(|c| {
        let s = c.session().unwrap();
        s.document()
            .node(find(s.document(), "AddButton"))
            .unwrap()
            .rect
    });
    assert_eq!(
        restored, before,
        "one tap on undo takes the whole drag back"
    );
    assert!(h.state().get_can_redo());
}

#[test]
fn tap_select_drag_and_undo_work_through_real_pointer_events_at_scale_1() {
    selection_and_drag_at(1.0, "select-1x");
}

#[test]
fn the_same_works_on_a_2x_screen() {
    selection_and_drag_at(2.0, "select-2x");
}

#[test]
fn the_layers_list_selects_and_the_inspector_shows_the_numbers() {
    let h = Harness::new("layers", (800, 400), 1.0);
    h.open_demo();
    let rows = h.state().get_layers();
    use slint::Model;
    assert!(rows.row_count() > 10, "layers: {}", rows.row_count());
    assert_eq!(rows.row_data(0).unwrap().name, "Login");
    assert_eq!(rows.row_data(0).unwrap().depth, 0);
    assert!(
        rows.row_data(1).unwrap().depth >= 1,
        "children are indented"
    );
    h.snapshot("1-layers-open");

    // Panel: x = 800 - 12 - 248; list starts below the tab row. Row 0 centre.
    let panel_x = 800.0 - 12.0 - 248.0;
    let panel_y = 12.0 + 48.0 + 8.0 + 2.0 * 12.0 - 12.0;
    // Tab row is 36 high with 8 padding; first row centre is 8 + 36 + 6 + 19 below the panel top.
    h.click(panel_x + 100.0, panel_y + 8.0 + 36.0 + 6.0 + 19.0);
    assert_eq!(h.selected_names(), vec!["Login".to_string()]);
    assert!(h.state().get_layers().row_data(0).unwrap().selected);

    // Inspector tab (second tab).
    h.click(panel_x + 8.0 + 36.0 + 100.0 + 60.0, panel_y + 8.0 + 18.0);
    assert_eq!(h.state().get_panel_tab(), 1);
    assert_eq!(h.state().get_inspector_title(), "Login");
    assert_eq!(h.state().get_inspector_w(), "390");
    assert_eq!(h.state().get_inspector_h(), "844");
    h.snapshot("2-inspector");
}

#[test]
fn a_two_finger_pinch_zooms_and_the_leftover_finger_does_not_drag_anything() {
    let h = Harness::new("pinch", (800, 400), 1.0);
    h.shell()
        .with_controller(|c| c.set_pinch_scale(PinchScale::TouchIncrements));
    h.open_demo();
    let start_zoom = h.zoom();
    let selection_before = h.selected_names();

    // Two fingers on empty canvas left of the first screen, 100 px apart, centred at (150, 200).
    let (ax, bx, y) = (100.0, 200.0, 200.0);
    h.touch(1, TouchPhase::Started, ax, y);
    h.touch(2, TouchPhase::Started, bx, y);
    // Move finger 2 outwards in steps; Slint recognises the pinch after 8 px and measures from there.
    let mut recognised_distance = None;
    let mut distance = bx - ax;
    for step in 1..=12 {
        let new_bx = bx + 6.0 * step as f32;
        let new_distance = new_bx - ax;
        if recognised_distance.is_none() && (new_distance - (bx - ax)).abs() > 8.0 {
            recognised_distance = Some(new_distance);
        }
        distance = new_distance;
        h.touch(2, TouchPhase::Moved, new_bx, y);
    }
    let recognised = recognised_distance.expect("the fingers moved more than the threshold");
    let during = h.zoom();
    let expected = start_zoom * distance / recognised;
    assert!(
        (during / expected - 1.0).abs() < 0.02,
        "zoom {start_zoom} -> {during}, expected about {expected}"
    );
    assert!(during > start_zoom * 1.3);

    // Lift finger 2: finger 1 stays down and then moves across the canvas; nothing may be dragged.
    h.touch(2, TouchPhase::Ended, bx + 72.0, y);
    let zoom_after_pinch = h.zoom();
    h.touch(1, TouchPhase::Moved, ax + 150.0, y + 80.0);
    h.touch(1, TouchPhase::Moved, ax + 300.0, y + 100.0);
    h.touch(1, TouchPhase::Ended, ax + 300.0, y + 100.0);
    h.settle();
    assert_eq!(
        h.selected_names(),
        selection_before,
        "the pinch selected nothing"
    );
    assert!(
        !h.shell().with_controller(|c| c.toolbar().can_undo),
        "nothing was edited"
    );
    assert!((h.zoom() - zoom_after_pinch).abs() < 1e-4);
    assert!(
        !h.shell()
            .with_controller(|c| c.session().unwrap().gesture_active()),
        "no pointer is left down"
    );

    // A fresh touch afterwards works normally: bring everything back into view and tap a shape.
    h.shell().with_controller(|c| c.fit_all());
    h.settle();
    // The shell times presses with the real clock, not the test clock, and takes a press right after
    // a pinch for the leftover finger. An optimised build gets here sooner than any hand could.
    std::thread::sleep(Duration::from_millis(60));
    let (x, y) = h.screen_of_node("AddButton");
    assert!(
        x > 0.0 && x < 800.0 && y > 0.0 && y < 400.0,
        "the shape is on screen at ({x}, {y})"
    );
    h.touch(7, TouchPhase::Started, x, y);
    h.advance(30);
    h.touch(7, TouchPhase::Ended, x, y);
    h.settle();
    assert_eq!(h.selected_names(), vec!["AddButton".to_string()]);
    h.snapshot("1-after-pinch");
}

#[test]
fn the_wheel_pans_and_control_plus_wheel_zooms_about_the_cursor() {
    let h = Harness::new("wheel", (800, 400), 1.0);
    h.open_demo();
    let camera = h.shell().with_controller(|c| c.session().unwrap().camera());

    h.window
        .window()
        .dispatch_event(WindowEvent::PointerScrolled {
            position: h.pos(400.0, 200.0),
            delta_x: 0.0,
            delta_y: -60.0,
        });
    h.settle();
    let panned = h.shell().with_controller(|c| c.session().unwrap().camera());
    assert!((panned.zoom - camera.zoom).abs() < 1e-6);
    assert!(
        panned.y > camera.y,
        "scrolling down moves the view down the canvas: {camera:?} -> {panned:?}"
    );

    let anchor = panned.screen_to_world(pocketframe_render::Point::new(300.0, 150.0));
    let control = slint::platform::Key::Control;
    h.window.window().dispatch_event(WindowEvent::KeyPressed {
        text: control.into(),
    });
    h.window
        .window()
        .dispatch_event(WindowEvent::PointerScrolled {
            position: h.pos(300.0, 150.0),
            delta_x: 0.0,
            delta_y: 60.0,
        });
    h.window.window().dispatch_event(WindowEvent::KeyReleased {
        text: control.into(),
    });
    h.settle();
    let zoomed = h.shell().with_controller(|c| c.session().unwrap().camera());
    assert!(
        zoomed.zoom > panned.zoom * 1.05,
        "one notch up zooms in: {} -> {}",
        panned.zoom,
        zoomed.zoom
    );
    let under_cursor = zoomed.screen_to_world(pocketframe_render::Point::new(300.0, 150.0));
    assert!((under_cursor.x - anchor.x).abs() < 0.5 && (under_cursor.y - anchor.y).abs() < 0.5);
}

// ----- main menu and project store -----------------------------------------------------------------

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// A project folder under the test target directory, removed when the test ends.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("ui-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn store_clock(time: &Rc<Cell<u64>>) -> Box<dyn Fn() -> u64> {
    let time = Rc::clone(time);
    Box::new(move || time.get())
}

fn open_storage(dir: &TempDir, time: &Rc<Cell<u64>>) -> Storage {
    Storage::from_opened(ProjectStore::open(&dir.0, store_clock(time)).expect("the store opens"))
}

/// The store as the files say it is, read without going through the running app.
fn read_store(dir: &TempDir) -> ProjectStore {
    ProjectStore::open(&dir.0, Box::new(|| 0))
        .expect("the store opens")
        .store
}

fn stored_document(dir: &TempDir, index: usize) -> Document {
    let store = read_store(dir);
    let id = store.recents()[index].id.clone();
    load_project_from_path(
        &dir.0
            .join("projects")
            .join(format!("{}.pframe", id.as_str())),
    )
    .expect("the project file loads")
}

fn make_projects(dir: &TempDir, time: &Rc<Cell<u64>>, names: &[&str]) {
    let mut store = ProjectStore::open(&dir.0, store_clock(time)).unwrap().store;
    for name in names {
        time.set(time.get() + 60_000);
        store
            .create(&pocketframe_app::menu::blank_project(name).unwrap(), None)
            .unwrap();
    }
}

fn back_button(h: &Harness) {
    h.click(12.0 + 4.0 + 24.0, 12.0 + 4.0 + 24.0);
}

#[test]
fn a_new_project_is_kept_and_continue_brings_back_camera_and_selection() {
    let dir = TempDir::new("continue");
    let time = Rc::new(Cell::new(10 * DAY_MS));
    let mut h = Harness::with_storage("menu-continue", (400, 800), 1.0, open_storage(&dir, &time));
    assert!(h.state().get_storage_available());
    assert!(!h.state().get_has_continue());

    // First run: the big orange button is "New project".
    let first_run = h.snapshot("1-first-run");
    let boxes = first_run.colour_boxes(ACCENT, 4, (0, BELOW_LOGO, 400, 800));
    let (x, y) = centre_of(boxes[0]);
    h.click(x, y);
    assert_eq!(h.state().get_screen(), 1);
    assert_eq!(h.state().get_project_name(), "Untitled 1");
    h.resize((800, 400), 1.0);

    // Select the screen, zoom twice, pan a bit: the view the person leaves behind.
    let (sx, sy) = h.screen_of_node("Screen 1");
    h.click(sx, sy);
    assert_eq!(h.selected_names(), vec!["Screen 1".to_string()]);
    h.shell().with_controller(|c| {
        c.zoom_in();
        c.zoom_in();
        c.scroll(400.0, 200.0, 30.0, 20.0, false);
    });
    h.settle();
    let (camera, selection) = h.shell().with_controller(|c| {
        let s = c.session().unwrap();
        (s.camera(), s.selection().clone())
    });
    assert!(
        camera.zoom > 0.5,
        "zoomed in from the fitted view: {camera:?}"
    );
    assert!(h.shell().with_controller(|c| c.has_unsaved_changes()));

    // Nothing is written before the quiet period is over; after it the view is on disk.
    assert!(read_store(&dir).recents()[0].view.is_none());
    h.advance(2_100);
    h.settle();
    assert!(!h.shell().with_controller(|c| c.has_unsaved_changes()));
    let saved = read_store(&dir).recents()[0]
        .view
        .clone()
        .expect("the view was saved");
    assert_eq!(saved.camera, camera);
    assert_eq!(saved.selection.ids(), selection.ids());

    // Back to the menu: "Continue last project" is now the big button.
    back_button(&h);
    h.resize((400, 800), 1.0);
    assert!(h.state().get_has_continue());
    assert_eq!(h.state().get_continue_title(), "Untitled 1");
    assert!(h.state().get_continue_subtitle().starts_with("Opened"));
    let menu = h.snapshot("2-menu-with-continue");
    let boxes = menu.colour_boxes(ACCENT, 4, (0, BELOW_LOGO, 400, 800));
    let (x, y) = centre_of(boxes[0]);
    h.click(x, y);
    assert_eq!(h.state().get_screen(), 1);
    // The window turns landscape after the screen switch; the saved view must survive that.
    h.resize((800, 400), 1.0);
    let (restored, restored_selection) = h.shell().with_controller(|c| {
        let s = c.session().unwrap();
        (s.camera(), s.selection().clone())
    });
    assert_eq!(restored, camera, "the camera is where it was left");
    assert_eq!(restored_selection.ids(), selection.ids());
    assert_eq!(h.selected_names(), vec!["Screen 1".to_string()]);
    h.snapshot("3-continued");

    // And again after the app was closed and opened anew.
    back_button(&h);
    h.restart(open_storage(&dir, &time));
    assert!(h.state().get_has_continue());
    h.shell().with_controller(|c| c.continue_last());
    h.resize((800, 400), 1.0);
    let again = h.shell().with_controller(|c| c.session().unwrap().camera());
    assert_eq!(again, camera, "the camera survives a restart of the app");
}

#[test]
fn edits_reach_the_project_file_after_the_autosave_delay_and_when_the_window_closes() {
    let dir = TempDir::new("autosave");
    let time = Rc::new(Cell::new(10 * DAY_MS));
    let mut h = Harness::with_storage("menu-autosave", (800, 400), 1.0, open_storage(&dir, &time));
    h.open_demo();
    let original = stored_document(&dir, 0).node_count();
    assert_eq!(stored_document(&dir, 0).name(), "Demo project");

    let (x, y) = h.screen_of_node("AddButton");
    h.click(x, y);
    h.state().invoke_duplicate_selection();
    h.settle();
    let in_app = h
        .shell()
        .with_controller(|c| c.session().unwrap().document().node_count());
    assert_eq!(in_app, original + 1);
    assert_eq!(
        stored_document(&dir, 0).node_count(),
        original,
        "not written yet"
    );

    h.advance(2_100);
    h.settle();
    assert_eq!(
        stored_document(&dir, 0).node_count(),
        original + 1,
        "autosaved"
    );

    // An edit followed right away by closing the window is not lost.
    h.state().invoke_duplicate_selection();
    h.settle();
    assert_eq!(stored_document(&dir, 0).node_count(), original + 1);
    h.window
        .window()
        .dispatch_event(WindowEvent::CloseRequested);
    assert_eq!(
        stored_document(&dir, 0).node_count(),
        original + 2,
        "saved on close"
    );
    assert!(!h.shell().with_controller(|c| c.has_unsaved_changes()));

    // The demo is listed once; opening it again does not make a second copy.
    h.restart(open_storage(&dir, &time));
    h.shell().with_controller(|c| c.open_demo_project());
    h.settle();
    assert_eq!(read_store(&dir).recents().len(), 1);
    let reopened = h
        .shell()
        .with_controller(|c| c.session().unwrap().document().node_count());
    assert_eq!(reopened, original + 2, "the person's edits are still there");
}

#[test]
fn the_recent_list_opens_a_project_and_deletes_one_only_after_confirming() {
    let dir = TempDir::new("recents");
    let time = Rc::new(Cell::new(10 * DAY_MS));
    make_projects(&dir, &time, &["Alpha", "Bravo", "Charlie"]);
    time.set(time.get() + 5 * 60_000);
    let h = Harness::with_storage("menu-recents", (400, 800), 1.0, open_storage(&dir, &time));
    assert_eq!(h.state().get_recents().row_count(), 3);
    assert_eq!(
        h.state().get_recents().row_data(0).unwrap().name,
        "Charlie",
        "newest first"
    );
    assert_eq!(h.state().get_continue_title(), "Charlie");
    let shot = h.snapshot("1-list");

    let rows: Vec<PixelBox> = shot
        .colour_boxes(CARD, 1, (0, BELOW_LOGO, 400, 800))
        .into_iter()
        .filter(|b| b.2 - b.0 > 300 && b.3 - b.1 >= 60)
        .collect();
    assert!(rows.len() >= 2, "rows found by colour: {rows:?}");

    // Tap the trash can of the first row: the row asks, nothing is deleted yet.
    let first = rows[0];
    let trash = (first.2 as f32 - 32.0, centre_of(first).1);
    h.click(trash.0, trash.1);
    assert_eq!(h.state().get_confirm_delete(), 0);
    assert_eq!(read_store(&dir).recents().len(), 3);
    let asking = h.snapshot("2-asking");
    let danger = asking.colour_boxes(
        DANGER,
        6,
        (first.2 - 145, first.1, first.2 + 1, first.3 + 1),
    );
    // The card also gets a 1 px red outline while it asks; the button is the box that is tall.
    let delete = *danger
        .iter()
        .find(|b| b.3 - b.1 >= 30)
        .expect("the red Delete button is drawn");
    assert!(delete.2 - delete.0 >= 50, "button box {delete:?}");

    // Cancel (right of Delete): back to normal.
    let (dx, dy) = centre_of(delete);
    h.click(dx + 70.0, dy);
    assert_eq!(h.state().get_confirm_delete(), -1);
    assert_eq!(read_store(&dir).recents().len(), 3);

    // Ask again and confirm.
    h.click(trash.0, trash.1);
    assert_eq!(h.state().get_confirm_delete(), 0);
    h.click(dx, dy);
    assert_eq!(h.state().get_recents().row_count(), 2);
    assert_eq!(h.state().get_confirm_delete(), -1);
    assert!(
        h.state().get_notice().contains("Deleted \"Charlie\""),
        "{}",
        h.state().get_notice()
    );
    let names: Vec<String> = read_store(&dir)
        .recents()
        .iter()
        .map(|e| e.name.clone())
        .collect();
    assert_eq!(names, ["Bravo", "Alpha"]);
    let files = dir.0.join("projects").read_dir().unwrap().count();
    assert_eq!(files, 2, "the deleted project's file is gone");
    h.snapshot("3-after-delete");

    // Tapping a row opens that project.
    let shot = h.snapshot("4-list");
    let rows: Vec<PixelBox> = shot
        .colour_boxes(CARD, 1, (0, BELOW_LOGO, 400, 800))
        .into_iter()
        .filter(|b| b.2 - b.0 > 300 && b.3 - b.1 >= 60)
        .collect();
    let second = rows[1];
    h.click(second.0 as f32 + 60.0, centre_of(second).1);
    assert_eq!(h.state().get_screen(), 1);
    assert_eq!(h.state().get_project_name(), "Alpha");
}

#[test]
fn a_project_file_that_vanished_is_reported_and_dropped_from_the_list() {
    let dir = TempDir::new("vanished");
    let time = Rc::new(Cell::new(10 * DAY_MS));
    make_projects(&dir, &time, &["Alpha", "Bravo"]);
    let h = Harness::with_storage("menu-vanished", (400, 800), 1.0, open_storage(&dir, &time));
    let store = read_store(&dir);
    let bravo = store
        .recents()
        .iter()
        .find(|e| e.name == "Bravo")
        .unwrap()
        .id
        .clone();
    std::fs::remove_file(
        dir.0
            .join("projects")
            .join(format!("{}.pframe", bravo.as_str())),
    )
    .unwrap();

    h.state().invoke_continue_last();
    h.settle();
    assert_eq!(h.state().get_screen(), 0, "still on the menu");
    assert!(
        h.state().get_notice().contains("could not be opened"),
        "{}",
        h.state().get_notice()
    );
    assert_eq!(h.state().get_recents().row_count(), 1);
    assert_eq!(h.state().get_recents().row_data(0).unwrap().name, "Alpha");
    assert!(
        !h.state().get_has_continue(),
        "the project that was last opened is gone"
    );
}

#[test]
fn when_saving_fails_the_project_stays_open_once_and_leaving_again_gives_up_the_changes() {
    let dir = TempDir::new("failed-save");
    let time = Rc::new(Cell::new(10 * DAY_MS));
    let h = Harness::with_storage("menu-failed", (800, 400), 1.0, open_storage(&dir, &time));
    h.open_demo();
    let store = read_store(&dir);
    let file = dir
        .0
        .join("projects")
        .join(format!("{}.pframe", store.recents()[0].id.as_str()));
    // A directory where the file belongs: the atomic rename cannot succeed.
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();

    let (x, y) = h.screen_of_node("AddButton");
    h.click(x, y);
    h.state().invoke_duplicate_selection();
    h.settle();
    h.advance(2_100);
    h.settle();
    assert!(
        h.state().get_notice().contains("Autosave failed"),
        "{}",
        h.state().get_notice()
    );
    assert!(h.shell().with_controller(|c| c.has_unsaved_changes()));

    back_button(&h);
    assert_eq!(
        h.state().get_screen(),
        1,
        "the first back keeps the project open"
    );
    assert!(
        h.state().get_notice().contains("back again"),
        "{}",
        h.state().get_notice()
    );
    back_button(&h);
    assert_eq!(h.state().get_screen(), 0);
    assert!(
        h.state().get_notice().contains("without saving"),
        "{}",
        h.state().get_notice()
    );
}

#[test]
fn a_damaged_project_list_is_rebuilt_and_the_menu_says_so() {
    let dir = TempDir::new("damaged");
    let time = Rc::new(Cell::new(10 * DAY_MS));
    make_projects(&dir, &time, &["Alpha", "Bravo"]);
    std::fs::write(dir.0.join("index.json"), b"{ not json").unwrap();
    let h = Harness::with_storage("menu-damaged", (400, 800), 1.0, open_storage(&dir, &time));
    assert!(
        h.state().get_notice().contains("damaged"),
        "{}",
        h.state().get_notice()
    );
    assert_eq!(h.state().get_recents().row_count(), 2);
    h.snapshot("1-damaged-index");
}

#[test]
fn the_menu_uses_two_columns_on_a_wide_window() {
    let dir = TempDir::new("wide");
    let time = Rc::new(Cell::new(10 * DAY_MS));
    make_projects(&dir, &time, &["Alpha", "Bravo", "Charlie"]);
    let h = Harness::with_storage("menu-wide", (900, 500), 1.0, open_storage(&dir, &time));
    let shot = h.snapshot("1-wide");
    let rows: Vec<PixelBox> = shot
        .colour_boxes(CARD, 1, (0, 0, 900, 500))
        .into_iter()
        .filter(|b| b.2 - b.0 > 250 && b.3 - b.1 >= 60)
        .collect();
    assert!(rows.len() >= 3, "{rows:?}");
    assert!(
        rows.iter().all(|b| b.0 > 400),
        "the list is the right-hand column: {rows:?}"
    );
    let buttons = shot.colour_boxes(ACCENT, 4, (0, 220, 450, 500));
    assert!(
        buttons.iter().any(|b| b.2 - b.0 > 200),
        "the buttons are the left-hand column: {buttons:?}"
    );
}

#[test]
fn a_selected_object_gets_an_outline_and_handles_on_the_canvas() {
    const SELECTION_BLUE: [u8; 3] = [13, 153, 255];
    let h = Harness::new("selection", (800, 360), 1.0);
    h.open_demo();
    let region = (80, 0, 500, 360);
    let before = h.snapshot("1-nothing-selected");
    assert!(before.colour_boxes(SELECTION_BLUE, 3, region).is_empty());

    let (x, y) = h.screen_of_node("Card");
    h.click(x, y);
    assert_eq!(h.selected_names(), vec!["Card".to_string()]);
    let after = h.snapshot("2-selected");
    let blue = after.colour_boxes(SELECTION_BLUE, 3, region);
    assert!(!blue.is_empty(), "outline and handles are drawn");
}

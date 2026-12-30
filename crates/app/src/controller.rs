// Rust 2021 | crates/app/src/controller.rs | app state and input translation, no UI toolkit types | all targets
//! Everything the Slint shell does that is not drawing: which screen is showing, the open project,
//! the editor session, pointer/scroll/pinch translation, the data behind the layers list, the
//! inspector and the toolbar, and the portrait/landscape requests. It is plain Rust so it can be
//! tested without a window.
use pocketframe_core::geometry::Size;
use pocketframe_core::node::NodeId;
use pocketframe_core::sample::sample_document;
use pocketframe_core::{Document, Editor};
use pocketframe_render::render::CANVAS_BACKGROUND;
use pocketframe_render::{
    draw_scene, viewport_scene, Camera, DisplayList, FontBook, Pixmap, Point,
};
use pocketframe_session::{
    EditorSession, GestureConfig, InputEvent, PointerId, Tool, Update, ViewState,
};
use pocketframe_store::{ProjectId, ProjectStore, StoreError};

use crate::chrome::{overlay_boxes, OverlayBox};
use crate::menu::{blank_project, format_age, next_untitled_name, HomeData, HomeRow, DEMO_NAME};
use crate::orientation::{OrientationControl, ScreenOrientation};
use crate::pinch::{PinchBridge, PinchScale};
use crate::storage::Storage;

/// The canvas is never rendered larger than this on either side (device pixels); a bigger layout size
/// is clamped so a layout glitch cannot ask for a gigabyte pixmap.
pub const MAX_CANVAS_SIDE_PX: f32 = 8192.0;
/// The layers list stops here; deeper documents are cut off rather than building an unbounded model.
pub const MAX_LAYER_ROWS: usize = 4000;
/// While a finger is down and the picture changes from frame to frame (dragging, panning, pinching)
/// it is drawn at this fraction of the screen's resolution, a quarter of the pixels at 0.5, and drawn
/// sharp again when the finger lifts. Untuned.
pub const DRAG_RENDER_SCALE: f32 = 0.5;
const MIN_DPR: f32 = 0.5;
const MAX_DPR: f32 = 8.0;
/// The one real pointer (mouse or the first touch). Pinch uses the ids in `pinch::PINCH_POINTERS`.
const POINTER: PointerId = 0;
/// After a pinch ends Slint presses the finger that is still down as a fresh touch within the same
/// event dispatch; a press this soon after the pinch is that leftover finger. Uncalibrated.
const PINCH_TAIL_MS: u64 = 30;
/// winit reports one mouse-wheel notch as 60 logical pixels (`LineDelta * 60` in i-slint-backend-winit
/// 1.16.1, event_loop.rs). Touchpads report pixels directly, which this treats as fractions of a notch.
const SCROLL_PX_PER_NOTCH: f32 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Home,
    Design,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerPhase {
    Down,
    Move,
    Up,
    Cancel,
}

/// What the shell has to refresh; reading it clears it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Dirty {
    pub frame: bool,
    /// Layers, inspector or toolbar state changed.
    pub panels: bool,
    pub screen: bool,
    pub notice: bool,
    /// The main menu data (recent projects, continue) changed.
    pub home: bool,
    /// Something worth saving changed; the shell saves after a short quiet period.
    pub autosave: bool,
}

impl Dirty {
    pub fn any(&self) -> bool {
        self.frame || self.panels || self.screen || self.notice || self.home || self.autosave
    }
}

/// How the camera is placed when the canvas changes size, until the person moves it themselves.
#[derive(Debug, Clone, Copy, PartialEq)]
enum ViewLayout {
    /// Fit the whole design (a project that has no saved view).
    AutoFit,
    /// Put the camera back where it was saved. Applied again after every resize, so that the turn to
    /// landscape does not move what the person was looking at.
    Restore(Camera),
    /// The person has taken over; resizes keep the centre of the view.
    Free,
}

/// What the canvas shows at the moment, to know when it has to be drawn again.
struct Shown {
    list: DisplayList,
    camera: Camera,
    viewport: (u32, u32),
    /// Drawn at `DRAG_RENDER_SCALE`.
    reduced: bool,
}

/// One finished canvas picture: straight-alpha RGBA8, `width * height * 4` bytes.
#[derive(Debug)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayerRow {
    pub name: String,
    pub kind: &'static str,
    pub depth: u32,
    pub selected: bool,
    pub locked: bool,
    pub visible: bool,
}

/// Read-only numbers for the inspector panel; every field is display text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Inspector {
    pub has_selection: bool,
    pub title: String,
    pub subtitle: String,
    pub x: String,
    pub y: String,
    pub w: String,
    pub h: String,
    pub opacity: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Toolbar {
    pub hand_tool: bool,
    pub multi_select: bool,
    pub lock_aspect: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub has_selection: bool,
    pub zoom_percent: i32,
}

pub struct AppController {
    fonts: FontBook,
    orientation: Box<dyn OrientationControl>,
    screen: Screen,
    session: Option<EditorSession>,
    project_name: String,
    /// Canvas size in logical pixels and the device pixel ratio it is rendered at.
    canvas: (f32, f32),
    dpr: f32,
    /// Until the person touches the canvas, a resize (the turn to landscape, a window resize) puts the
    /// camera back where it should be instead of leaving it at the old centre.
    layout: ViewLayout,
    store: Option<ProjectStore>,
    /// The stored project that is open; none for a project that is not kept (no store).
    current: Option<ProjectId>,
    unsaved_document: bool,
    unsaved_view: bool,
    /// Set when closing failed to save once; the next close leaves without saving.
    close_unsaved_armed: bool,
    home_ids: Vec<ProjectId>,
    /// The pixel buffer of the last picture, kept so that a frame does not allocate one.
    surface: Option<Pixmap>,
    shown: Option<Shown>,
    multi_select: bool,
    lock_aspect: bool,
    pinch: PinchBridge,
    pinch_scale: PinchScale,
    pointer_down: bool,
    /// Events of the current press are dropped until it is released (leftover finger after a pinch).
    ignore_until_release: bool,
    last_pinch_end_ms: Option<u64>,
    dirty: Dirty,
    notice: Option<String>,
    layer_ids: Vec<NodeId>,
}

impl AppController {
    pub fn new(orientation: Box<dyn OrientationControl>, storage: Storage) -> AppController {
        let mut controller = AppController::bare(orientation, storage.store);
        if let Some(message) = storage.notice {
            controller.notify(message);
        }
        controller
    }

    fn bare(
        orientation: Box<dyn OrientationControl>,
        store: Option<ProjectStore>,
    ) -> AppController {
        AppController {
            fonts: FontBook::bundled(),
            orientation,
            screen: Screen::Home,
            session: None,
            project_name: String::new(),
            canvas: (1.0, 1.0),
            dpr: 1.0,
            layout: ViewLayout::Free,
            store,
            current: None,
            unsaved_document: false,
            unsaved_view: false,
            close_unsaved_armed: false,
            home_ids: Vec::new(),
            surface: None,
            shown: None,
            multi_select: false,
            lock_aspect: false,
            pinch: PinchBridge::new(PinchScale::for_target()),
            pinch_scale: PinchScale::for_target(),
            pointer_down: false,
            ignore_until_release: false,
            last_pinch_end_ms: None,
            dirty: Dirty {
                screen: true,
                home: true,
                ..Dirty::default()
            },
            notice: None,
            layer_ids: Vec::new(),
        }
    }

    // ----- screens and projects ----------------------------------------------------------------

    pub fn screen(&self) -> Screen {
        self.screen
    }

    pub fn project_name(&self) -> &str {
        &self.project_name
    }

    pub fn session(&self) -> Option<&EditorSession> {
        self.session.as_ref()
    }

    /// Which meaning of the gesture handler's scale to assume (see `pinch`). Defaults per platform.
    pub fn set_pinch_scale(&mut self, model: PinchScale) {
        self.pinch_scale = model;
        self.pinch = PinchBridge::new(model);
    }

    /// Device pixels per logical pixel of the canvas.
    pub fn dpr(&self) -> f32 {
        self.dpr
    }

    /// Opens the bundled sample project (two phone screens) in design mode. With a project store it is
    /// kept like any other project, and opened again from the list when it is already there.
    pub fn open_demo_project(&mut self) {
        if let Some(id) = self
            .store
            .as_ref()
            .and_then(|store| store.find_by_name(DEMO_NAME))
            .map(|entry| entry.id.clone())
        {
            self.open_stored(&id);
            return;
        }
        match sample_document() {
            Ok(mut document) => {
                document.set_name(DEMO_NAME);
                self.create_and_open(document);
            }
            Err(error) => self.notify(format!("The demo project could not be built: {error}")),
        }
    }

    /// A new project with one empty phone screen, named "Untitled N".
    pub fn new_project(&mut self) {
        let name = match self.store.as_ref() {
            Some(store) => next_untitled_name(store.recents().iter().map(|e| e.name.as_str())),
            None => next_untitled_name([]),
        };
        match blank_project(&name) {
            Ok(document) => self.create_and_open(document),
            Err(error) => self.notify(format!("The project could not be created: {error}")),
        }
    }

    /// Opens the project that was open last, with the camera and selection it was left with.
    pub fn continue_last(&mut self) {
        let id = self
            .store
            .as_ref()
            .and_then(|store| store.last_opened())
            .map(|entry| entry.id.clone());
        match id {
            Some(id) => self.open_stored(&id),
            None => self.notify("There is no last project to continue.".to_string()),
        }
    }

    /// Opens a row of the recent list (`index` as returned by the last `home()`).
    pub fn open_recent(&mut self, index: usize) {
        match self.home_ids.get(index).cloned() {
            Some(id) => self.open_stored(&id),
            None => self.notify("That project is not in the list any more.".to_string()),
        }
    }

    /// Deletes a project from the list and from disk. The menu asks for confirmation first.
    pub fn delete_recent(&mut self, index: usize) {
        let Some(id) = self.home_ids.get(index).cloned() else {
            return;
        };
        let Some(store) = self.store.as_mut() else {
            return;
        };
        let name = store.entry(&id).map(|e| e.name.clone()).unwrap_or_default();
        match store.delete(&id) {
            Ok(()) => self.notify(format!("Deleted \"{name}\".")),
            Err(error) => self.notify(format!("Could not delete \"{name}\": {error}")),
        }
        self.dirty.home = true;
    }

    /// Switches to design mode with a project that is not kept anywhere: landscape is requested and
    /// the whole design is fitted.
    pub fn open_document(&mut self, document: Document) {
        self.start_session(document, None, None);
    }

    fn create_and_open(&mut self, document: Document) {
        let created = self
            .store
            .as_mut()
            .map(|store| store.create(&document, None));
        match created {
            Some(Ok(id)) => self.start_session(document, Some(id), None),
            Some(Err(error)) => {
                self.notify(format!("The project could not be saved: {error}"));
            }
            None => self.start_session(document, None, None),
        }
    }

    fn open_stored(&mut self, id: &ProjectId) {
        let Some(store) = self.store.as_mut() else {
            return;
        };
        match store.open_project(id) {
            Ok((document, view)) => self.start_session(document, Some(id.clone()), view),
            Err(error) => {
                if matches!(error, StoreError::MissingFile(_)) {
                    let _ = store.forget(id);
                }
                self.dirty.home = true;
                self.notify(format!("The project could not be opened: {error}"));
            }
        }
    }

    /// Opens `document` in design mode. With a saved `view` the camera and selection come back as they
    /// were, otherwise the whole design is fitted.
    fn start_session(
        &mut self,
        document: Document,
        id: Option<ProjectId>,
        view: Option<ViewState>,
    ) {
        self.project_name = document.name().to_string();
        let mut editor = Editor::new(document);
        editor.set_text_measurer(Some(Box::new(self.fonts.clone())));
        let mut session = EditorSession::new(editor, self.viewport(), self.gesture_config());
        session.set_multi_select(self.multi_select);
        session.set_lock_aspect(self.lock_aspect);
        let mut selection_pruned = false;
        let layout = match view {
            Some(view) => {
                selection_pruned = session.restore_view(&view);
                // The saved camera itself, not the one clamped to today's (maybe not yet laid out)
                // viewport: every resize clamps it again.
                ViewLayout::Restore(view.camera.sanitized())
            }
            None => {
                session.fit_all();
                ViewLayout::AutoFit
            }
        };
        self.session = Some(session);
        self.layout = layout;
        self.current = id;
        self.unsaved_document = false;
        self.unsaved_view = selection_pruned && self.current.is_some();
        self.close_unsaved_armed = false;
        self.shown = None;
        self.reset_pointer_state();
        self.screen = Screen::Design;
        self.request_orientation(ScreenOrientation::Landscape);
        self.dirty.frame = true;
        self.dirty.panels = true;
        self.dirty.screen = true;
        self.dirty.home = true;
        if self.unsaved_view {
            self.dirty.autosave = true;
        }
    }

    /// Leaves design mode: the project is saved, portrait is requested and the main menu shows. When
    /// saving fails the project stays open once, so that nothing is lost unnoticed; asking again
    /// leaves without saving.
    pub fn close_project(&mut self) {
        if self.screen == Screen::Home {
            return;
        }
        if let Err(error) = self.try_save() {
            if !self.close_unsaved_armed {
                self.close_unsaved_armed = true;
                self.notify(format!(
                    "Could not save ({error}). Tap back again to leave without saving."
                ));
                return;
            }
            self.notify("Left without saving the last changes.".to_string());
        }
        self.reset_pointer_state();
        self.session = None;
        self.current = None;
        self.unsaved_document = false;
        self.unsaved_view = false;
        self.close_unsaved_armed = false;
        self.layer_ids.clear();
        self.shown = None;
        self.surface = None;
        self.screen = Screen::Home;
        self.request_orientation(ScreenOrientation::Portrait);
        self.dirty.screen = true;
        self.dirty.panels = true;
        self.dirty.home = true;
    }

    // ----- saving ---------------------------------------------------------------------------------

    fn mark_unsaved(&mut self, document: bool, view: bool) {
        if self.current.is_none() {
            return;
        }
        self.unsaved_document |= document;
        self.unsaved_view |= view;
        self.dirty.autosave = true;
    }

    /// Writes what changed: the whole project after an edit, only the saved view after a camera or
    /// selection change. Nothing happens when nothing changed or the project is not kept.
    fn try_save(&mut self) -> Result<(), StoreError> {
        let (Some(id), Some(store), Some(session)) = (
            self.current.as_ref(),
            self.store.as_mut(),
            self.session.as_ref(),
        ) else {
            return Ok(());
        };
        if !self.unsaved_document && !self.unsaved_view {
            return Ok(());
        }
        let view = session.view_state();
        if self.unsaved_document {
            store.save(id, session.document(), Some(&view))?;
            self.dirty.home = true;
        } else {
            store.save_view(id, &view)?;
        }
        self.unsaved_document = false;
        self.unsaved_view = false;
        self.close_unsaved_armed = false;
        Ok(())
    }

    /// Called by the shell after the quiet period that follows a change.
    pub fn autosave(&mut self) {
        if let Err(error) = self.try_save() {
            self.notify(format!("Autosave failed: {error}"));
        }
    }

    /// Called when the window is closed: saves what is pending and reports whether that worked.
    pub fn flush(&mut self) -> Result<(), String> {
        self.try_save().map_err(|e| e.to_string())
    }

    /// True while changes are waiting to be written.
    pub fn has_unsaved_changes(&self) -> bool {
        self.unsaved_document || self.unsaved_view
    }

    // ----- main menu data ----------------------------------------------------------------------------

    pub fn home(&mut self) -> HomeData {
        let Some(store) = self.store.as_ref() else {
            self.home_ids.clear();
            return HomeData::default();
        };
        let now = store.now_ms();
        let continue_row = store.last_opened().map(|entry| HomeRow {
            name: entry.name.clone(),
            subtitle: format!("Opened {}", format_age(now, entry.opened_ms)),
        });
        let mut ids = Vec::new();
        let mut recents = Vec::new();
        for entry in store.recents() {
            ids.push(entry.id.clone());
            recents.push(HomeRow {
                name: entry.name.clone(),
                subtitle: format!("Edited {}", format_age(now, entry.modified_ms)),
            });
        }
        self.home_ids = ids;
        HomeData {
            continue_row,
            recents,
            storage_available: true,
        }
    }

    fn request_orientation(&mut self, orientation: ScreenOrientation) {
        if let Err(error) = self.orientation.request(orientation) {
            self.notify(error.to_string());
        }
    }

    // ----- canvas size -------------------------------------------------------------------------

    /// Called when the canvas element is laid out (logical pixels) or the scale factor changes.
    pub fn set_canvas_size(&mut self, width: f32, height: f32, dpr: f32) {
        let dpr = if dpr.is_finite() {
            dpr.clamp(MIN_DPR, MAX_DPR)
        } else {
            1.0
        };
        let clamp = |v: f32| {
            if v.is_finite() {
                v.clamp(1.0, MAX_CANVAS_SIDE_PX / dpr)
            } else {
                1.0
            }
        };
        let canvas = (clamp(width), clamp(height));
        if canvas == self.canvas && dpr == self.dpr {
            return;
        }
        self.canvas = canvas;
        self.dpr = dpr;
        let viewport = self.viewport();
        let config = self.gesture_config();
        let layout = self.layout;
        if let Some(session) = self.session.as_mut() {
            session.set_viewport(viewport, config.dpr);
            match layout {
                ViewLayout::AutoFit => {
                    session.fit_all();
                }
                ViewLayout::Restore(camera) => session.set_camera(camera),
                ViewLayout::Free => {}
            }
            self.dirty.frame = true;
            self.dirty.panels = true;
        }
    }

    fn viewport(&self) -> Size {
        Size::new(self.canvas.0 * self.dpr, self.canvas.1 * self.dpr)
    }

    fn gesture_config(&self) -> GestureConfig {
        GestureConfig {
            dpr: self.dpr,
            ..GestureConfig::default()
        }
    }

    // ----- canvas input (logical pixels, origin top-left of the canvas) ------------------------

    pub fn pointer(&mut self, phase: PointerPhase, x: f32, y: f32, time_ms: u64) {
        if self.screen != Screen::Design || self.session.is_none() {
            return;
        }
        let pos = Point::new(x * self.dpr, y * self.dpr);
        if phase != PointerPhase::Cancel && !pos.is_finite() {
            return;
        }
        match phase {
            PointerPhase::Down => {
                if self.pinch.is_active() {
                    return;
                }
                let leftover = self
                    .last_pinch_end_ms
                    .is_some_and(|ended| time_ms.saturating_sub(ended) <= PINCH_TAIL_MS);
                if leftover {
                    self.ignore_until_release = true;
                    self.pointer_down = true;
                    return;
                }
                self.user_took_over();
                self.pointer_down = true;
                self.ignore_until_release = false;
                self.send(InputEvent::PointerDown {
                    id: POINTER,
                    pos,
                    time_ms,
                });
            }
            PointerPhase::Move => {
                if self.pointer_down && !self.ignore_until_release {
                    self.send(InputEvent::PointerMove {
                        id: POINTER,
                        pos,
                        time_ms,
                    });
                }
            }
            PointerPhase::Up => {
                let forward = self.pointer_down && !self.ignore_until_release;
                self.pointer_down = false;
                self.ignore_until_release = false;
                if forward {
                    self.send(InputEvent::PointerUp {
                        id: POINTER,
                        pos,
                        time_ms,
                    });
                }
            }
            PointerPhase::Cancel => {
                let forward = self.pointer_down && !self.ignore_until_release;
                self.pointer_down = false;
                self.ignore_until_release = false;
                if forward {
                    self.send(InputEvent::PointerCancel { id: POINTER });
                }
            }
        }
    }

    /// Mouse wheel / trackpad scroll in Slint's convention (positive y = content moves down). With
    /// `zoom` the wheel zooms about the cursor, otherwise it pans.
    pub fn scroll(&mut self, x: f32, y: f32, delta_x: f32, delta_y: f32, zoom: bool) {
        if self.screen != Screen::Design || self.session.is_none() {
            return;
        }
        self.user_took_over();
        let pos = Point::new(x * self.dpr, y * self.dpr);
        let delta = if zoom {
            Point::new(0.0, -delta_y / SCROLL_PX_PER_NOTCH)
        } else {
            Point::new(-delta_x * self.dpr, -delta_y * self.dpr)
        };
        self.send(InputEvent::Wheel { pos, delta, zoom });
    }

    pub fn pinch_started(&mut self, centre_x: f32, centre_y: f32, scale: f32, time_ms: u64) {
        if self.screen != Screen::Design || self.session.is_none() {
            return;
        }
        self.user_took_over();
        if self.pointer_down && !self.ignore_until_release {
            self.send(InputEvent::PointerCancel { id: POINTER });
        }
        self.pointer_down = false;
        self.ignore_until_release = false;
        let events = self.pinch.begin(
            Point::new(centre_x * self.dpr, centre_y * self.dpr),
            scale,
            time_ms,
        );
        self.send_all(events);
    }

    pub fn pinch_updated(&mut self, centre_x: f32, centre_y: f32, scale: f32, time_ms: u64) {
        let events = self.pinch.update(
            Point::new(centre_x * self.dpr, centre_y * self.dpr),
            scale,
            time_ms,
        );
        self.send_all(events);
    }

    pub fn pinch_ended(&mut self, time_ms: u64) {
        let events = self.pinch.end(time_ms);
        self.send_all(events);
        self.last_pinch_end_ms = Some(time_ms);
    }

    pub fn pinch_cancelled(&mut self) {
        let events = self.pinch.cancel();
        self.send_all(events);
    }

    fn send_all(&mut self, events: Vec<InputEvent>) {
        for event in events {
            self.send(event);
        }
    }

    fn send(&mut self, event: InputEvent) {
        let update = match self.session.as_mut() {
            Some(session) => session.handle(event),
            None => return,
        };
        self.apply(update);
    }

    fn apply(&mut self, update: Update) {
        if update.redraw {
            self.dirty.frame = true;
        }
        if update.selection_changed || update.document_changed || update.camera_changed {
            self.dirty.panels = true;
            self.mark_unsaved(
                update.document_changed,
                update.selection_changed || update.camera_changed,
            );
        }
        if update.edit_text.is_some() {
            self.notify("Text editing is not built yet.".to_string());
        }
        if let Some(error) = update.error {
            self.notify(error);
        }
    }

    /// From the first touch on the canvas (or zoom/fit button) the camera is the person's.
    fn user_took_over(&mut self) {
        self.layout = ViewLayout::Free;
    }

    fn reset_pointer_state(&mut self) {
        self.pinch = PinchBridge::new(self.pinch_scale);
        self.pointer_down = false;
        self.ignore_until_release = false;
        self.last_pinch_end_ms = None;
    }

    // ----- toolbar and layer actions ------------------------------------------------------------

    fn with_session(&mut self, action: impl FnOnce(&mut EditorSession) -> Update) {
        let update = match self.session.as_mut() {
            Some(session) => action(session),
            None => return,
        };
        self.apply(update);
    }

    pub fn undo(&mut self) {
        self.with_session(|s| s.undo());
    }

    pub fn redo(&mut self) {
        self.with_session(|s| s.redo());
    }

    pub fn delete_selection(&mut self) {
        self.with_session(|s| s.delete_selection());
    }

    pub fn duplicate_selection(&mut self) {
        self.with_session(|s| s.duplicate_selection());
    }

    pub fn zoom_in(&mut self) {
        self.user_took_over();
        self.with_session(|s| s.zoom_in());
    }

    pub fn zoom_out(&mut self) {
        self.user_took_over();
        self.with_session(|s| s.zoom_out());
    }

    pub fn fit_all(&mut self) {
        self.user_took_over();
        self.with_session(|s| s.fit_all());
    }

    pub fn fit_selection(&mut self) {
        self.user_took_over();
        self.with_session(|s| s.fit_selection());
    }

    pub fn set_hand_tool(&mut self, on: bool) {
        self.with_session(|s| {
            s.set_tool(if on { Tool::Hand } else { Tool::Select });
            Update {
                redraw: true,
                ..Update::default()
            }
        });
        self.dirty.panels = true;
    }

    pub fn set_multi_select(&mut self, on: bool) {
        self.multi_select = on;
        self.with_session(|s| {
            s.set_multi_select(on);
            Update::default()
        });
        self.dirty.panels = true;
    }

    pub fn set_lock_aspect(&mut self, on: bool) {
        self.lock_aspect = on;
        self.with_session(|s| {
            s.set_lock_aspect(on);
            Update::default()
        });
        self.dirty.panels = true;
    }

    /// A tap on a row of the layers list (`index` as returned by the last `layers()`).
    pub fn select_layer(&mut self, index: usize, toggle: bool) {
        let Some(&id) = self.layer_ids.get(index) else {
            return;
        };
        self.with_session(|s| s.select(id, toggle));
    }

    pub fn clear_selection(&mut self) {
        self.with_session(|s| s.clear_selection());
    }

    // ----- what the shell shows -----------------------------------------------------------------

    pub fn take_dirty(&mut self) -> Dirty {
        // A picture drawn at reduced resolution is drawn sharp once no finger is down.
        let sharpen = self.shown.as_ref().is_some_and(|shown| shown.reduced)
            && self
                .session
                .as_ref()
                .is_some_and(|session| !session.gesture_active());
        self.dirty.frame |= sharpen;
        std::mem::take(&mut self.dirty)
    }

    pub fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }

    fn notify(&mut self, message: String) {
        self.notice = Some(message);
        self.dirty.notice = true;
    }

    /// The picture of the screens, or `None` when the one the canvas already has is still right: a
    /// tap that only selects something changes the overlay, not the picture.
    pub fn render_frame(&mut self) -> Result<Option<Frame>, String> {
        let session = self
            .session
            .as_ref()
            .ok_or_else(|| "no project is open".to_string())?;
        let pixels = |v: f32| v.round().clamp(1.0, MAX_CANVAS_SIDE_PX) as u32;
        let viewport = session.viewport();
        let full = (pixels(viewport.w), pixels(viewport.h));
        let camera = session.camera();
        let list = viewport_scene(session.document(), &camera, full.0, full.1, &self.fonts);
        let touching = session.gesture_active();
        let up_to_date = self.shown.as_ref().is_some_and(|shown| {
            (touching || !shown.reduced)
                && shown.camera == camera
                && shown.viewport == full
                && shown.list == list
        });
        if up_to_date {
            return Ok(None);
        }
        // The first picture of a project is always sharp.
        let reduced = touching && self.shown.is_some();
        let scale = if reduced { DRAG_RENDER_SCALE } else { 1.0 };
        let (width, height) = (pixels(full.0 as f32 * scale), pixels(full.1 as f32 * scale));
        let mut surface = match self.surface.take() {
            Some(surface) if surface.width() == width && surface.height() == height => surface,
            _ => Pixmap::new(width, height).map_err(|e| e.to_string())?,
        };
        let drawn_with = Camera {
            zoom: camera.zoom * scale,
            ..camera
        };
        draw_scene(
            &mut surface,
            session.document(),
            &list,
            &drawn_with,
            CANVAS_BACKGROUND,
            &self.fonts,
        );
        let frame = Frame {
            width,
            height,
            rgba: surface.to_rgba8(),
        };
        self.surface = Some(surface);
        self.shown = Some(Shown {
            list,
            camera,
            viewport: full,
            reduced,
        });
        Ok(Some(frame))
    }

    /// Selection outlines, handles and marquee, in logical pixels inside the canvas.
    pub fn overlay(&self) -> Vec<OverlayBox> {
        match self.session.as_ref() {
            Some(session) => overlay_boxes(&session.overlay(), self.dpr),
            None => Vec::new(),
        }
    }

    /// The layers list, document order (screens first, children below their parent). Remembers the ids
    /// so that `select_layer` can map a row back to a node.
    pub fn layers(&mut self) -> Vec<LayerRow> {
        let mut ids = Vec::new();
        let mut rows = Vec::new();
        if let Some(session) = self.session.as_ref() {
            let document = session.document();
            let selection = session.selection();
            for id in document.preorder().into_iter().take(MAX_LAYER_ROWS) {
                let Some(node) = document.node(id) else {
                    continue;
                };
                rows.push(LayerRow {
                    name: node.name.clone(),
                    kind: node.kind.label(),
                    depth: document.depth_of(id).unwrap_or(0).min(32) as u32,
                    selected: selection.contains(id),
                    locked: node.locked,
                    visible: node.visible,
                });
                ids.push(id);
            }
        }
        self.layer_ids = ids;
        rows
    }

    pub fn inspector(&self) -> Inspector {
        let Some(session) = self.session.as_ref() else {
            return Inspector::default();
        };
        let document = session.document();
        let selection = session.selection();
        let (title, subtitle, rect, opacity) = match selection.ids() {
            [] => return Inspector::default(),
            [id] => match document.node(*id) {
                Some(node) => (
                    node.name.clone(),
                    node.kind.label().to_string(),
                    node.rect,
                    format_number(node.opacity * 100.0) + "%",
                ),
                None => return Inspector::default(),
            },
            ids => match selection.bounds(document) {
                Some(bounds) => (
                    format!("{} selected", ids.len()),
                    "group of layers".to_string(),
                    bounds,
                    "–".to_string(),
                ),
                None => return Inspector::default(),
            },
        };
        Inspector {
            has_selection: true,
            title,
            subtitle,
            x: format_number(rect.x),
            y: format_number(rect.y),
            w: format_number(rect.w),
            h: format_number(rect.h),
            opacity,
        }
    }

    pub fn toolbar(&self) -> Toolbar {
        let Some(session) = self.session.as_ref() else {
            return Toolbar::default();
        };
        Toolbar {
            hand_tool: session.tool() == Tool::Hand,
            multi_select: self.multi_select,
            lock_aspect: self.lock_aspect,
            can_undo: session.editor().can_undo(),
            can_redo: session.editor().can_redo(),
            has_selection: !session.selection().is_empty(),
            zoom_percent: zoom_percent(session.camera().zoom, self.dpr),
        }
    }
}

/// Zoom as shown to the person: device pixels per design pixel relative to the screen density, so a
/// design pixel at 100 % is one point on screen.
pub fn zoom_percent(zoom: f32, dpr: f32) -> i32 {
    if !zoom.is_finite() || !dpr.is_finite() || dpr <= 0.0 {
        return 100;
    }
    (zoom / dpr * 100.0).round().clamp(1.0, 100_000.0) as i32
}

/// Whole numbers without a decimal point, otherwise at most two decimals; "–" for anything not finite.
pub fn format_number(value: f32) -> String {
    if !value.is_finite() {
        return "–".to_string();
    }
    let rounded = (value * 100.0).round() / 100.0;
    if rounded == rounded.trunc() {
        format!("{}", rounded as i64)
    } else {
        let text = format!("{rounded:.2}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

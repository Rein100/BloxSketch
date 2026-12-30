// Rust 2021 | crates/app/src/shell.rs | binds the Slint window to AppController | desktop and Android
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use slint::{
    Color, ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString,
    Timer, TimerMode, VecModel,
};

use crate::chrome::OverlayBox;
use crate::controller::{AppController, Frame, Inspector, LayerRow, PointerPhase, Screen, Toolbar};
use crate::menu::{shorten, HomeData};
use crate::orientation::OrientationControl;
use crate::storage::Storage;

slint::include_modules!();

/// Input marks the window dirty and the next frame is drawn this long afterwards, so a burst of
/// pointer events costs one render. Uncalibrated.
const FRAME_DELAY: Duration = Duration::from_millis(8);
const NOTICE_DURATION: Duration = Duration::from_millis(3000);
/// The name in the "Continue last project" button is cut to this many characters.
const CONTINUE_NAME_CHARS: usize = 26;
/// Changes are written this long after the first one that is not saved yet, so a drag costs one write.
const AUTOSAVE_DELAY: Duration = Duration::from_millis(2000);

struct Inner {
    window: AppWindow,
    controller: RefCell<AppController>,
    layers: Rc<VecModel<LayerData>>,
    overlay: Rc<VecModel<OverlayData>>,
    recents: Rc<VecModel<RecentData>>,
    frame_timer: Timer,
    notice_timer: Timer,
    autosave_timer: Timer,
    started: Instant,
    me: Weak<Inner>,
}

/// The running app: one window, one controller.
pub struct AppShell {
    inner: Rc<Inner>,
}

impl AppShell {
    pub fn new(
        orientation: Box<dyn OrientationControl>,
        storage: Storage,
    ) -> Result<AppShell, slint::PlatformError> {
        let window = AppWindow::new()?;
        let layers = Rc::new(VecModel::<LayerData>::default());
        let recents = Rc::new(VecModel::<RecentData>::default());
        let overlay = Rc::new(VecModel::<OverlayData>::default());
        {
            let state = window.global::<UiState>();
            state.set_layers(ModelRc::from(layers.clone()));
            state.set_recents(ModelRc::from(recents.clone()));
            state.set_overlay(ModelRc::from(overlay.clone()));
        }
        let inner = Rc::new_cyclic(|me| Inner {
            window,
            controller: RefCell::new(AppController::new(orientation, storage)),
            layers,
            overlay,
            recents,
            frame_timer: Timer::default(),
            notice_timer: Timer::default(),
            autosave_timer: Timer::default(),
            started: Instant::now(),
            me: me.clone(),
        });
        inner.bind();
        inner.sync();
        Ok(AppShell { inner })
    }

    pub fn window(&self) -> &AppWindow {
        &self.inner.window
    }

    /// Runs `action` on the controller and schedules a refresh (tests and platform glue use this).
    pub fn with_controller<R>(&self, action: impl FnOnce(&mut AppController) -> R) -> R {
        let result = action(&mut self.inner.controller.borrow_mut());
        self.inner.kick();
        result
    }

    /// Applies pending changes to the window right now instead of waiting for the frame timer.
    pub fn sync(&self) {
        self.inner.sync();
    }

    pub fn run(&self) -> Result<(), slint::PlatformError> {
        self.inner.window.run()
    }
}

struct PanelData {
    project_name: String,
    layers: Vec<LayerRow>,
    inspector: Inspector,
    toolbar: Toolbar,
}

impl Inner {
    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Schedules one `sync` unless one is already waiting.
    fn kick(&self) {
        if self.frame_timer.running() {
            return;
        }
        let me = self.me.clone();
        self.frame_timer
            .start(TimerMode::SingleShot, FRAME_DELAY, move || {
                if let Some(inner) = me.upgrade() {
                    inner.sync();
                }
            });
    }

    fn act(me: &Weak<Inner>, action: impl FnOnce(&Inner, &mut AppController)) {
        if let Some(inner) = me.upgrade() {
            {
                let mut controller = inner.controller.borrow_mut();
                action(&inner, &mut controller);
            }
            inner.kick();
        }
    }

    fn bind(self: &Rc<Self>) {
        let state = self.window.global::<UiState>();
        let me = Rc::downgrade(self);

        state.on_open_demo({
            let me = me.clone();
            move || Inner::act(&me, |_, c| c.open_demo_project())
        });
        state.on_new_project({
            let me = me.clone();
            move || Inner::act(&me, |_, c| c.new_project())
        });
        state.on_continue_last({
            let me = me.clone();
            move || Inner::act(&me, |_, c| c.continue_last())
        });
        state.on_open_recent({
            let me = me.clone();
            move |index| {
                if let Ok(index) = usize::try_from(index) {
                    Inner::act(&me, |_, c| c.open_recent(index));
                }
            }
        });
        state.on_delete_recent({
            let me = me.clone();
            move |index| {
                if let Ok(index) = usize::try_from(index) {
                    Inner::act(&me, |_, c| c.delete_recent(index));
                }
            }
        });
        state.on_close_project({
            let me = me.clone();
            move || Inner::act(&me, |_, c| c.close_project())
        });
        state.on_canvas_resized({
            let me = me.clone();
            move |width, height| {
                Inner::act(&me, |inner, c| {
                    c.set_canvas_size(width, height, inner.window.window().scale_factor());
                })
            }
        });
        state.on_canvas_pointer({
            let me = me.clone();
            move |phase, x, y| {
                let phase = match phase {
                    0 => PointerPhase::Down,
                    1 => PointerPhase::Move,
                    2 => PointerPhase::Up,
                    _ => PointerPhase::Cancel,
                };
                Inner::act(&me, |inner, c| c.pointer(phase, x, y, inner.now_ms()));
            }
        });
        state.on_canvas_scroll({
            let me = me.clone();
            move |x, y, dx, dy, zoom| Inner::act(&me, |_, c| c.scroll(x, y, dx, dy, zoom))
        });
        state.on_pinch_started({
            let me = me.clone();
            move |x, y, scale| {
                Inner::act(&me, |inner, c| c.pinch_started(x, y, scale, inner.now_ms()))
            }
        });
        state.on_pinch_updated({
            let me = me.clone();
            move |x, y, scale| {
                Inner::act(&me, |inner, c| c.pinch_updated(x, y, scale, inner.now_ms()))
            }
        });
        state.on_pinch_ended({
            let me = me.clone();
            move || Inner::act(&me, |inner, c| c.pinch_ended(inner.now_ms()))
        });
        state.on_pinch_cancelled({
            let me = me.clone();
            move || Inner::act(&me, |_, c| c.pinch_cancelled())
        });

        state.on_undo({
            let me = me.clone();
            move || Inner::act(&me, |_, c| c.undo())
        });
        state.on_redo({
            let me = me.clone();
            move || Inner::act(&me, |_, c| c.redo())
        });
        state.on_delete_selection({
            let me = me.clone();
            move || Inner::act(&me, |_, c| c.delete_selection())
        });
        state.on_duplicate_selection({
            let me = me.clone();
            move || Inner::act(&me, |_, c| c.duplicate_selection())
        });
        state.on_zoom_in({
            let me = me.clone();
            move || Inner::act(&me, |_, c| c.zoom_in())
        });
        state.on_zoom_out({
            let me = me.clone();
            move || Inner::act(&me, |_, c| c.zoom_out())
        });
        state.on_fit_all({
            let me = me.clone();
            move || Inner::act(&me, |_, c| c.fit_all())
        });
        state.on_fit_selection({
            let me = me.clone();
            move || Inner::act(&me, |_, c| c.fit_selection())
        });
        state.on_set_hand_tool({
            let me = me.clone();
            move |on| Inner::act(&me, |_, c| c.set_hand_tool(on))
        });
        state.on_set_multi_select({
            let me = me.clone();
            move |on| Inner::act(&me, |_, c| c.set_multi_select(on))
        });
        state.on_set_lock_aspect({
            let me = me.clone();
            move |on| Inner::act(&me, |_, c| c.set_lock_aspect(on))
        });
        state.on_layer_tapped({
            let me = me.clone();
            move |index| {
                if let Ok(index) = usize::try_from(index) {
                    Inner::act(&me, |_, c| {
                        let toggle = c.toolbar().multi_select;
                        c.select_layer(index, toggle);
                    });
                }
            }
        });
        state.on_clear_selection({
            let me = me.clone();
            move || Inner::act(&me, |_, c| c.clear_selection())
        });

        // Closing the window saves what is still waiting for the autosave.
        self.window.window().on_close_requested({
            let me = me.clone();
            move || {
                if let Some(inner) = me.upgrade() {
                    if let Err(error) = inner.controller.borrow_mut().flush() {
                        eprintln!("bloxsketch: the last changes could not be saved: {error}");
                    }
                }
                slint::CloseRequestResponse::HideWindow
            }
        });
    }

    /// Moves what changed in the controller into the window. The controller is not borrowed while
    /// window properties are set, because setting a size can call straight back into a callback.
    fn sync(&self) {
        let (dirty, screen, frame, panels, home, notice) = {
            let mut controller = self.controller.borrow_mut();
            let dirty = controller.take_dirty();
            if !dirty.any() {
                return;
            }
            let screen = controller.screen();
            let design = screen == Screen::Design;
            let frame = if dirty.frame && design {
                Some((controller.render_frame(), controller.overlay()))
            } else {
                None
            };
            let panels = if dirty.panels {
                Some(PanelData {
                    project_name: controller.project_name().to_string(),
                    layers: controller.layers(),
                    inspector: controller.inspector(),
                    toolbar: controller.toolbar(),
                })
            } else {
                None
            };
            let home = if dirty.home || dirty.screen {
                Some(controller.home())
            } else {
                None
            };
            let notice = if dirty.notice {
                controller.take_notice()
            } else {
                None
            };
            (dirty, screen, frame, panels, home, notice)
        };

        let state = self.window.global::<UiState>();
        if dirty.screen {
            state.set_screen(if screen == Screen::Design { 1 } else { 0 });
            if screen == Screen::Home {
                state.set_canvas(Image::default());
                self.apply_overlay(Vec::new());
            }
        }
        let mut notice = notice;
        if let Some((picture, overlay)) = frame {
            match picture {
                Ok(Some(frame)) => {
                    if let Some(image) = image_from_frame(&frame) {
                        state.set_canvas(image);
                    }
                }
                // the picture on the canvas is still right
                Ok(None) => {}
                Err(error) => notice = Some(format!("Drawing failed: {error}")),
            }
            self.apply_overlay(overlay);
        }
        if let Some(panels) = panels {
            self.apply_panels(&state, panels);
        }
        if let Some(home) = home {
            self.apply_home(&state, home);
        }
        if dirty.autosave && !self.autosave_timer.running() {
            let me = self.me.clone();
            self.autosave_timer
                .start(TimerMode::SingleShot, AUTOSAVE_DELAY, move || {
                    if let Some(inner) = me.upgrade() {
                        inner.controller.borrow_mut().autosave();
                        inner.kick();
                    }
                });
        }
        if let Some(message) = notice {
            state.set_notice(SharedString::from(message));
            let me = self.me.clone();
            self.notice_timer
                .start(TimerMode::SingleShot, NOTICE_DURATION, move || {
                    if let Some(inner) = me.upgrade() {
                        inner
                            .window
                            .global::<UiState>()
                            .set_notice(SharedString::new());
                    }
                });
        }
    }

    /// Updates the selection rectangles, reusing the elements when their number did not change.
    fn apply_overlay(&self, boxes: Vec<OverlayBox>) {
        let data = |b: &OverlayBox| {
            let color = |c: [u8; 4]| Color::from_argb_u8(c[3], c[0], c[1], c[2]);
            OverlayData {
                left: b.left,
                top: b.top,
                box_width: b.width,
                box_height: b.height,
                radius: b.radius,
                border: b.border,
                border_color: color(b.border_color),
                fill: color(b.fill),
            }
        };
        if self.overlay.row_count() == boxes.len() {
            for (row, item) in boxes.iter().enumerate() {
                self.overlay.set_row_data(row, data(item));
            }
        } else {
            self.overlay
                .set_vec(boxes.iter().map(data).collect::<Vec<_>>());
        }
    }

    fn apply_home(&self, state: &UiState<'_>, home: HomeData) {
        state.set_storage_available(home.storage_available);
        state.set_has_continue(home.continue_row.is_some());
        if let Some(row) = home.continue_row {
            state.set_continue_title(SharedString::from(shorten(&row.name, CONTINUE_NAME_CHARS)));
            state.set_continue_subtitle(SharedString::from(row.subtitle));
        }
        self.recents.set_vec(
            home.recents
                .into_iter()
                .map(|row| RecentData {
                    name: SharedString::from(row.name),
                    subtitle: SharedString::from(row.subtitle),
                })
                .collect::<Vec<_>>(),
        );
        state.set_confirm_delete(-1);
    }

    fn apply_panels(&self, state: &UiState<'_>, panels: PanelData) {
        state.set_project_name(SharedString::from(panels.project_name));
        self.layers.set_vec(
            panels
                .layers
                .into_iter()
                .map(|row| LayerData {
                    name: SharedString::from(row.name),
                    kind: SharedString::from(row.kind),
                    depth: row.depth as i32,
                    selected: row.selected,
                    locked: row.locked,
                    visible: row.visible,
                })
                .collect::<Vec<_>>(),
        );
        let inspector = panels.inspector;
        state.set_has_selection(inspector.has_selection);
        state.set_inspector_title(SharedString::from(inspector.title));
        state.set_inspector_subtitle(SharedString::from(inspector.subtitle));
        state.set_inspector_x(SharedString::from(inspector.x));
        state.set_inspector_y(SharedString::from(inspector.y));
        state.set_inspector_w(SharedString::from(inspector.w));
        state.set_inspector_h(SharedString::from(inspector.h));
        state.set_inspector_opacity(SharedString::from(inspector.opacity));
        let toolbar = panels.toolbar;
        state.set_hand_tool(toolbar.hand_tool);
        state.set_multi_select(toolbar.multi_select);
        state.set_lock_aspect(toolbar.lock_aspect);
        state.set_can_undo(toolbar.can_undo);
        state.set_can_redo(toolbar.can_redo);
        state.set_zoom_percent(toolbar.zoom_percent);
    }
}

/// None when the byte count does not match the size (never expected; the frame is then skipped).
fn image_from_frame(frame: &Frame) -> Option<Image> {
    let expected = (frame.width as usize)
        .checked_mul(frame.height as usize)?
        .checked_mul(4)?;
    if frame.width == 0 || frame.height == 0 || frame.rgba.len() != expected {
        return None;
    }
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(frame.width, frame.height);
    buffer.make_mut_bytes().copy_from_slice(&frame.rgba);
    Some(Image::from_rgba8(buffer))
}

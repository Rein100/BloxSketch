// Rust 2021 | crates/session/src/session.rs | EditorSession: gesture state machine, camera, selection, undo | all targets
use std::collections::BTreeMap;

use pocketframe_core::command::{Command, PropChange};
use pocketframe_core::document::{Document, MAX_DEPTH};
use pocketframe_core::geometry::{Rect, Size, EPS};
use pocketframe_core::node::{NodeId, NodeKind};
use pocketframe_core::Editor;
use pocketframe_render::camera::{Camera, WHEEL_ZOOM_PER_NOTCH, ZOOM_STEP};
use pocketframe_render::hit::{
    hit_test_touch, nodes_in_rect, resolve_scope, HitScope, MarqueeMode,
};
use pocketframe_render::overlay::{
    selection_bounds_screen, selection_overlay, HANDLE_SIZE_PT, HANDLE_TOUCH_RADIUS_PT,
};
use pocketframe_render::render::{render_viewport, ViewportRequest, CANVAS_BACKGROUND};
use pocketframe_render::scene::world_rect;
use pocketframe_render::selection::{hit_handle, resize_rect, Handle, ResizeOptions, Selection};
use pocketframe_render::{DisplayList, FontBook, Point, RectExt, RenderError, RenderOutput};
use serde::{Deserialize, Serialize};

use crate::input::{GestureConfig, InputEvent, PointerId, Tool};

/// Space kept around the content by `fit_all`, in points. Uncalibrated.
const FIT_PADDING_PT: f32 = 24.0;
/// A resize never makes a node smaller than this (design pixels).
const MIN_NODE_SIZE: f32 = 1.0;

/// What a call changed, so the host can redraw, enable buttons and persist only when needed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Update {
    /// Anything visible changed: draw a new frame.
    pub redraw: bool,
    pub camera_changed: bool,
    pub selection_changed: bool,
    pub document_changed: bool,
    /// A double tap landed on a text or button node: open the text editor for it.
    pub edit_text: Option<NodeId>,
    /// An edit was refused by the model; the document is unchanged by that step.
    pub error: Option<String>,
}

impl Update {
    fn merge(&mut self, other: Update) {
        self.redraw |= other.redraw;
        self.camera_changed |= other.camera_changed;
        self.selection_changed |= other.selection_changed;
        self.document_changed |= other.document_changed;
        self.edit_text = other.edit_text.or(self.edit_text);
        self.error = other.error.or(self.error.take());
    }

    fn camera() -> Update {
        Update {
            redraw: true,
            camera_changed: true,
            ..Update::default()
        }
    }

    fn selection() -> Update {
        Update {
            redraw: true,
            selection_changed: true,
            ..Update::default()
        }
    }

    fn document() -> Update {
        Update {
            redraw: true,
            document_changed: true,
            ..Update::default()
        }
    }

    fn failed(error: impl ToString) -> Update {
        Update {
            error: Some(error.to_string()),
            ..Update::default()
        }
    }
}

/// What "Continue last project" restores: where the camera was and what was selected.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ViewState {
    pub camera: Camera,
    #[serde(default)]
    pub selection: Selection,
}

/// What the finger landed on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Target {
    Handle(Handle),
    /// The deepest node under the finger.
    Node(NodeId),
    Empty,
}

struct ResizeNode {
    id: NodeId,
    world: Rect,
    /// World position of the parent's top-left corner (zero for screens).
    origin: Point,
}

enum Gesture {
    Idle,
    /// Finger down and not yet moved beyond the tap slop.
    Pending {
        id: PointerId,
        start: Point,
        target: Target,
    },
    Moving {
        id: PointerId,
        start: Point,
        nodes: Vec<(NodeId, Rect)>,
        applied: (f32, f32),
    },
    Resizing {
        id: PointerId,
        handle: Handle,
        start: Point,
        start_bounds: Rect,
        nodes: Vec<ResizeNode>,
        applied: Option<Rect>,
    },
    Marquee {
        id: PointerId,
        start_world: Point,
        scope: Option<NodeId>,
        /// Kept in multi-select mode: the marquee adds to it.
        base: Vec<NodeId>,
        /// The selection before the drag, restored if the gesture is cancelled.
        before: Vec<NodeId>,
    },
    Panning {
        id: PointerId,
        last: Point,
    },
    Pinching {
        a: PointerId,
        b: PointerId,
        previous: (Point, Point),
    },
}

pub struct EditorSession {
    editor: Editor,
    camera: Camera,
    selection: Selection,
    viewport: Size,
    tool: Tool,
    multi_select: bool,
    lock_aspect: bool,
    config: GestureConfig,
    pointers: BTreeMap<PointerId, Point>,
    gesture: Gesture,
    last_tap: Option<(Point, u64)>,
    marquee: Option<Rect>,
}

impl EditorSession {
    /// The camera starts fitted to all screens. Install the text measurer on `editor` before this call.
    pub fn new(editor: Editor, viewport: Size, config: GestureConfig) -> EditorSession {
        let mut session = EditorSession {
            editor,
            camera: Camera::IDENTITY,
            selection: Selection::new(),
            viewport: sane_viewport(viewport),
            tool: Tool::Select,
            multi_select: false,
            lock_aspect: false,
            config: GestureConfig {
                dpr: sane_dpr(config.dpr),
                ..config
            },
            pointers: BTreeMap::new(),
            gesture: Gesture::Idle,
            last_tap: None,
            marquee: None,
        };
        session.fit_all();
        session
    }

    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    pub fn document(&self) -> &Document {
        self.editor.document()
    }

    pub fn camera(&self) -> Camera {
        self.camera
    }

    pub fn set_camera(&mut self, camera: Camera) {
        self.camera = camera.sanitized();
        self.clamp_camera();
    }

    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    pub fn tool(&self) -> Tool {
        self.tool
    }

    pub fn viewport(&self) -> Size {
        self.viewport
    }

    /// The marquee rectangle in world units while one is being dragged.
    pub fn marquee(&self) -> Option<Rect> {
        self.marquee
    }

    /// True while a finger is down on the canvas.
    pub fn gesture_active(&self) -> bool {
        !matches!(self.gesture, Gesture::Idle) || !self.pointers.is_empty()
    }

    pub fn set_tool(&mut self, tool: Tool) {
        if tool != self.tool {
            self.cancel_all();
            self.tool = tool;
        }
    }

    /// Taps add to or remove from the selection (the touch replacement for holding shift).
    pub fn set_multi_select(&mut self, on: bool) {
        self.multi_select = on;
    }

    /// Corner handles keep the aspect ratio while on.
    pub fn set_lock_aspect(&mut self, on: bool) {
        self.lock_aspect = on;
    }

    /// Selects `id` from outside the canvas (the layers panel). Without `toggle` it replaces the
    /// selection; with it the node is added or removed, like tapping in multi-select mode. Ids that are
    /// not in the document are ignored.
    pub fn select(&mut self, id: NodeId, toggle: bool) -> Update {
        if !self.editor.document().contains(id) {
            return Update::default();
        }
        self.cancel_all();
        let before = self.selection.clone();
        if toggle {
            self.selection.toggle(id);
        } else {
            self.selection.set(id);
        }
        if self.selection == before {
            return Update::default();
        }
        Update::selection()
    }

    /// Empties the selection.
    pub fn clear_selection(&mut self) -> Update {
        if self.selection.is_empty() {
            return Update::default();
        }
        self.cancel_all();
        self.selection.clear();
        Update::selection()
    }

    /// New view size or density (rotation to landscape included). The world point at the centre of the
    /// view stays at the centre.
    pub fn set_viewport(&mut self, viewport: Size, dpr: f32) -> Update {
        self.cancel_all();
        let centre = self
            .camera
            .screen_to_world(Point::new(self.viewport.w / 2.0, self.viewport.h / 2.0));
        self.viewport = sane_viewport(viewport);
        self.config.dpr = sane_dpr(dpr);
        self.camera.x = centre.x - self.viewport.w / (2.0 * self.camera.zoom);
        self.camera.y = centre.y - self.viewport.h / (2.0 * self.camera.zoom);
        self.clamp_camera();
        Update::camera()
    }

    pub fn handle(&mut self, event: InputEvent) -> Update {
        match event {
            InputEvent::PointerDown { id, pos, .. } => self.pointer_down(id, pos),
            InputEvent::PointerMove { id, pos, .. } => self.pointer_move(id, pos),
            InputEvent::PointerUp { id, pos, time_ms } => self.pointer_up(id, pos, time_ms),
            InputEvent::PointerCancel { id } => self.pointer_cancel(id),
            InputEvent::Wheel { pos, delta, zoom } => self.wheel(pos, delta, zoom),
        }
    }

    // ----- toolbar actions ---------------------------------------------------------------------

    pub fn undo(&mut self) -> Update {
        self.history_step(true)
    }

    pub fn redo(&mut self) -> Update {
        self.history_step(false)
    }

    fn history_step(&mut self, undo: bool) -> Update {
        self.cancel_all();
        let result = if undo {
            self.editor.undo()
        } else {
            self.editor.redo()
        };
        match result {
            Ok(true) => {
                let mut update = Update::document();
                if self.selection.prune(self.editor.document()) {
                    update.selection_changed = true;
                }
                update
            }
            Ok(false) => Update::default(),
            Err(error) => Update::failed(error),
        }
    }

    /// Removes the selected nodes in one undo step. Locked selections are left alone.
    pub fn delete_selection(&mut self) -> Update {
        self.cancel_all();
        if self.selection.is_empty() || !self.selection.is_editable(self.editor.document()) {
            return Update::default();
        }
        let ids = self.top_level_selected();
        self.editor.begin_transaction();
        let mut error = None;
        for id in ids {
            if let Err(e) = self.editor.remove_node(id) {
                error = Some(e);
                break;
            }
        }
        if let Some(e) = error {
            let _ = self.editor.rollback_transaction();
            return Update::failed(e);
        }
        self.editor.commit_transaction();
        self.selection.clear();
        let mut update = Update::document();
        update.selection_changed = true;
        update
    }

    /// Copies the selected nodes (screens move to the right of the original) and selects the copies.
    pub fn duplicate_selection(&mut self) -> Update {
        self.cancel_all();
        if self.selection.is_empty() || !self.selection.is_editable(self.editor.document()) {
            return Update::default();
        }
        let ids = self.top_level_selected();
        self.editor.begin_transaction();
        let mut copies = Vec::with_capacity(ids.len());
        for id in ids {
            match self.editor.duplicate_node(id) {
                Ok(copy) => copies.push(copy),
                Err(e) => {
                    let _ = self.editor.rollback_transaction();
                    return Update::failed(e);
                }
            }
        }
        self.editor.commit_transaction();
        self.selection = Selection::from_ids(copies);
        let mut update = Update::document();
        update.selection_changed = true;
        update
    }

    pub fn fit_all(&mut self) -> Update {
        if let Some(bounds) = self.content_bounds() {
            self.fit(&bounds);
        } else {
            self.camera = Camera::IDENTITY;
        }
        Update::camera()
    }

    /// Zooms to the selection (or to everything when nothing is selected).
    pub fn fit_selection(&mut self) -> Update {
        match self.selection.bounds(self.editor.document()) {
            Some(bounds) if bounds.is_finite() => {
                self.fit(&bounds);
                Update::camera()
            }
            _ => self.fit_all(),
        }
    }

    pub fn zoom_in(&mut self) -> Update {
        self.zoom_about_centre(ZOOM_STEP)
    }

    pub fn zoom_out(&mut self) -> Update {
        self.zoom_about_centre(1.0 / ZOOM_STEP)
    }

    fn zoom_about_centre(&mut self, factor: f32) -> Update {
        let centre = Point::new(self.viewport.w / 2.0, self.viewport.h / 2.0);
        self.camera.zoom_at(centre, factor);
        self.clamp_camera();
        Update::camera()
    }

    fn fit(&mut self, bounds: &Rect) {
        let dpr = self.config.dpr;
        self.camera = Camera::fit_rect(bounds, self.viewport, FIT_PADDING_PT * dpr, dpr);
        self.clamp_camera();
    }

    // ----- view state --------------------------------------------------------------------------

    pub fn view_state(&self) -> ViewState {
        ViewState {
            camera: self.camera,
            selection: self.selection.clone(),
        }
    }

    /// Applies a saved view. Selected ids that no longer exist are dropped; returns true when any
    /// were. A camera that is not finite or out of range is repaired, one that points away from all
    /// content is pulled back.
    pub fn restore_view(&mut self, state: &ViewState) -> bool {
        self.cancel_all();
        self.selection = state.selection.clone();
        let dropped = self.selection.prune(self.editor.document());
        self.camera = state.camera.sanitized();
        self.clamp_camera();
        dropped
    }

    // ----- drawing -----------------------------------------------------------------------------

    /// The frame the host shows: screens, selection overlay and marquee at the current camera.
    pub fn render(&self, fonts: &FontBook) -> Result<RenderOutput, RenderError> {
        let request = ViewportRequest {
            camera: self.camera,
            width: self.viewport.w.round().max(1.0) as u32,
            height: self.viewport.h.round().max(1.0) as u32,
            background: CANVAS_BACKGROUND,
            selection: Some(&self.selection),
            marquee: self.marquee,
            dpr: self.config.dpr,
        };
        render_viewport(self.editor.document(), &request, fonts)
    }

    /// Selection outlines, resize handles and the marquee in device pixels, for a host that draws
    /// them on top of the picture itself (so that selecting does not redraw the screens).
    pub fn overlay(&self) -> DisplayList {
        selection_overlay(
            self.editor.document(),
            &self.selection,
            &self.camera,
            self.config.dpr,
            self.marquee,
        )
    }

    // ----- pointer handling --------------------------------------------------------------------

    fn pointer_down(&mut self, id: PointerId, pos: Point) -> Update {
        if !pos.is_finite() {
            return Update::default();
        }
        self.pointers.insert(id, pos);
        match self.pointers.len() {
            1 => {
                self.cancel_gesture();
                self.start_one_finger(id, pos);
                Update::default()
            }
            2 => {
                let mut update = self.cancel_gesture();
                let mut fingers = self.pointers.iter();
                if let (Some((&a, &pa)), Some((&b, &pb))) = (fingers.next(), fingers.next()) {
                    self.gesture = Gesture::Pinching {
                        a,
                        b,
                        previous: (pa, pb),
                    };
                }
                self.last_tap = None;
                update.redraw = true;
                update
            }
            _ => Update::default(),
        }
    }

    fn start_one_finger(&mut self, id: PointerId, pos: Point) {
        self.gesture = match self.tool {
            Tool::Hand => Gesture::Panning { id, last: pos },
            Tool::Select => Gesture::Pending {
                id,
                start: pos,
                target: self.pick(pos),
            },
        };
    }

    fn pointer_move(&mut self, id: PointerId, pos: Point) -> Update {
        if !pos.is_finite() || !self.pointers.contains_key(&id) {
            return Update::default();
        }
        self.pointers.insert(id, pos);
        match &mut self.gesture {
            Gesture::Pending {
                id: gid,
                start,
                target,
            } if *gid == id => {
                let slop = self.config.tap_slop_pt * self.config.dpr;
                if pos.distance(*start) <= slop {
                    return Update::default();
                }
                let (start, target) = (*start, *target);
                self.begin_drag(id, start, target, pos)
            }
            Gesture::Moving { id: gid, .. } if *gid == id => self.update_move(pos),
            Gesture::Resizing { id: gid, .. } if *gid == id => self.update_resize(pos),
            Gesture::Marquee { id: gid, .. } if *gid == id => self.update_marquee(pos),
            Gesture::Panning { id: gid, last } if *gid == id => {
                let (dx, dy) = (pos.x - last.x, pos.y - last.y);
                *last = pos;
                self.camera.pan_by(dx, dy);
                self.clamp_camera();
                Update::camera()
            }
            Gesture::Pinching { a, b, previous } if *a == id || *b == id => {
                let (Some(&pa), Some(&pb)) = (self.pointers.get(a), self.pointers.get(b)) else {
                    return Update::default();
                };
                let before = *previous;
                *previous = (pa, pb);
                self.camera.pinch(before, (pa, pb));
                self.clamp_camera();
                Update::camera()
            }
            _ => Update::default(),
        }
    }

    fn pointer_up(&mut self, id: PointerId, pos: Point, time_ms: u64) -> Update {
        if self.pointers.remove(&id).is_none() {
            return Update::default();
        }
        let gesture = std::mem::replace(&mut self.gesture, Gesture::Idle);
        match gesture {
            Gesture::Pending {
                id: gid, target, ..
            } if gid == id => self.tap(pos, target, time_ms),
            Gesture::Moving { id: gid, .. } | Gesture::Resizing { id: gid, .. } if gid == id => {
                self.editor.commit_transaction();
                Update::document()
            }
            Gesture::Marquee { id: gid, .. } if gid == id => {
                self.marquee = None;
                Update {
                    redraw: true,
                    ..Update::default()
                }
            }
            Gesture::Panning { id: gid, .. } if gid == id => Update::default(),
            Gesture::Pinching { a, b, .. } if a == id || b == id => {
                // the remaining finger carries on as a pan, it must not select or move anything
                if let Some((&rest, &at)) = self.pointers.iter().next() {
                    self.gesture = Gesture::Panning { id: rest, last: at };
                }
                Update::default()
            }
            other => {
                self.gesture = other;
                Update::default()
            }
        }
    }

    fn pointer_cancel(&mut self, id: PointerId) -> Update {
        self.pointers.remove(&id);
        let mut update = self.cancel_gesture();
        if let Some((&rest, &at)) = self.pointers.iter().next() {
            if self.pointers.len() == 1 {
                self.gesture = Gesture::Panning { id: rest, last: at };
            }
        }
        update.redraw = true;
        update
    }

    fn wheel(&mut self, pos: Point, delta: Point, zoom: bool) -> Update {
        if !pos.is_finite() || !delta.is_finite() {
            return Update::default();
        }
        if zoom {
            self.camera
                .zoom_at(pos, WHEEL_ZOOM_PER_NOTCH.powf(-delta.y));
        } else {
            self.camera.pan_by(-delta.x, -delta.y);
        }
        self.clamp_camera();
        Update::camera()
    }

    /// Takes back an edit in progress and forgets the gesture. Returns what the undo changed.
    fn cancel_gesture(&mut self) -> Update {
        let gesture = std::mem::replace(&mut self.gesture, Gesture::Idle);
        let mut update = Update::default();
        match gesture {
            Gesture::Moving { .. } | Gesture::Resizing { .. } => {
                match self.editor.rollback_transaction() {
                    Ok(()) => update.merge(Update::document()),
                    Err(error) => update.merge(Update::failed(error)),
                }
            }
            Gesture::Marquee { before, .. } => {
                self.selection = Selection::from_ids(before);
                update.merge(Update::selection());
            }
            _ => {}
        }
        if self.marquee.take().is_some() {
            update.redraw = true;
        }
        update
    }

    fn cancel_all(&mut self) {
        let _ = self.cancel_gesture();
        self.pointers.clear();
    }

    // ----- picking -----------------------------------------------------------------------------

    fn pick(&self, pos: Point) -> Target {
        let doc = self.editor.document();
        if self.handles_active() {
            if let Some(bounds) = selection_bounds_screen(doc, &self.selection, &self.camera) {
                let dpr = self.config.dpr;
                if let Some(handle) = hit_handle(
                    &bounds,
                    pos,
                    HANDLE_TOUCH_RADIUS_PT * dpr,
                    HANDLE_SIZE_PT * dpr,
                ) {
                    return Target::Handle(handle);
                }
            }
        }
        let world = self.camera.screen_to_world(pos);
        let slop = self.config.hit_slop_pt * self.config.dpr / self.camera.zoom;
        match hit_test_touch(doc, world, slop, false, HitScope::Deepest) {
            Some(leaf) => Target::Node(leaf),
            None => Target::Empty,
        }
    }

    /// Handles are drawn for editable selections; they are only grabbable when something can resize.
    fn handles_active(&self) -> bool {
        let doc = self.editor.document();
        !self.selection.is_empty()
            && self.selection.is_editable(doc)
            && !self.movable_top_level().is_empty()
    }

    fn root_of(&self, mut id: NodeId) -> NodeId {
        let doc = self.editor.document();
        for _ in 0..=MAX_DEPTH + 1 {
            match doc.node(id).and_then(|n| n.parent) {
                Some(parent) => id = parent,
                None => break,
            }
        }
        id
    }

    /// The node a plain tap selects: the child of the screen under the finger, or the screen itself.
    fn candidate(&self, leaf: NodeId) -> NodeId {
        let root = self.root_of(leaf);
        resolve_scope(self.editor.document(), leaf, HitScope::Within(Some(root)))
    }

    fn selection_covers(&self, leaf: NodeId) -> bool {
        let doc = self.editor.document();
        let mut current = Some(leaf);
        for _ in 0..=MAX_DEPTH + 1 {
            let Some(id) = current else { return false };
            if self.selection.contains(id) {
                return true;
            }
            current = doc.node(id).and_then(|n| n.parent);
        }
        false
    }

    fn has_selected_ancestor(&self, id: NodeId) -> bool {
        let doc = self.editor.document();
        let mut current = doc.node(id).and_then(|n| n.parent);
        for _ in 0..=MAX_DEPTH + 1 {
            let Some(parent) = current else { return false };
            if self.selection.contains(parent) {
                return true;
            }
            current = doc.node(parent).and_then(|n| n.parent);
        }
        false
    }

    /// Selected nodes that are not inside another selected node (their descendants follow them).
    fn top_level_selected(&self) -> Vec<NodeId> {
        self.selection
            .ids()
            .iter()
            .copied()
            .filter(|id| !self.has_selected_ancestor(*id))
            .collect()
    }

    /// Top-level selected nodes that may be moved or resized by hand: children of an auto-layout frame
    /// are placed by the layout, so dragging them would only be undone by the next reflow.
    fn movable_top_level(&self) -> Vec<NodeId> {
        let doc = self.editor.document();
        self.top_level_selected()
            .into_iter()
            .filter(|id| {
                let parent = doc
                    .node(*id)
                    .and_then(|n| n.parent)
                    .and_then(|p| doc.node(p));
                !parent.is_some_and(|p| p.auto_layout.is_some())
            })
            .collect()
    }

    // ----- tap ---------------------------------------------------------------------------------

    fn tap(&mut self, pos: Point, target: Target, time_ms: u64) -> Update {
        let double = self.last_tap.is_some_and(|(at, when)| {
            time_ms.saturating_sub(when) <= self.config.double_tap_ms
                && at.distance(pos) <= self.config.double_tap_distance_pt * self.config.dpr
        });
        self.last_tap = if double { None } else { Some((pos, time_ms)) };
        let before = self.selection.clone();
        let mut update = Update::default();
        match target {
            Target::Handle(_) => {}
            Target::Empty => {
                if !self.multi_select {
                    self.selection.clear();
                }
            }
            Target::Node(leaf) => {
                if double {
                    self.selection.set(leaf);
                    let is_text =
                        self.editor.document().node(leaf).is_some_and(|n| {
                            matches!(n.kind, NodeKind::Text(_) | NodeKind::Button(_))
                        });
                    if is_text && !self.editor.document().node(leaf).is_some_and(|n| n.locked) {
                        update.edit_text = Some(leaf);
                    }
                } else {
                    let candidate = self.candidate(leaf);
                    if self.multi_select {
                        self.selection.toggle(candidate);
                    } else {
                        self.selection.set(candidate);
                    }
                }
            }
        }
        if self.selection != before {
            update.merge(Update::selection());
        }
        update
    }

    // ----- drag --------------------------------------------------------------------------------

    fn begin_drag(&mut self, id: PointerId, start: Point, target: Target, pos: Point) -> Update {
        self.last_tap = None;
        // Stays idle when nothing can be moved or resized, so later moves do not retry the drag.
        self.gesture = Gesture::Idle;
        let mut update = Update::default();
        match target {
            Target::Handle(handle) => self.begin_resize(id, handle, start),
            Target::Empty => self.begin_marquee(id, start, None),
            Target::Node(leaf) => {
                if self.selection_covers(leaf) {
                    self.begin_move(id, start);
                } else {
                    let candidate = self.candidate(leaf);
                    let screen_background = self
                        .editor
                        .document()
                        .node(candidate)
                        .is_some_and(|n| n.parent.is_none());
                    if screen_background {
                        // a screen is picked up by tapping it first; dragging its background draws a marquee
                        self.begin_marquee(id, start, Some(candidate));
                    } else {
                        if self.multi_select {
                            self.selection.add(candidate);
                        } else {
                            self.selection.set(candidate);
                        }
                        update.merge(Update::selection());
                        self.begin_move(id, start);
                    }
                }
            }
        }
        update.merge(self.continue_drag(pos));
        update.redraw = true;
        update
    }

    fn continue_drag(&mut self, pos: Point) -> Update {
        match self.gesture {
            Gesture::Moving { .. } => self.update_move(pos),
            Gesture::Resizing { .. } => self.update_resize(pos),
            Gesture::Marquee { .. } => self.update_marquee(pos),
            _ => Update::default(),
        }
    }

    fn begin_move(&mut self, id: PointerId, start: Point) {
        let doc = self.editor.document();
        if !self.selection.is_editable(doc) {
            return;
        }
        let nodes: Vec<(NodeId, Rect)> = self
            .movable_top_level()
            .into_iter()
            .filter_map(|n| doc.node(n).map(|node| (n, node.rect)))
            .collect();
        if nodes.is_empty() {
            return;
        }
        self.editor.begin_transaction();
        self.gesture = Gesture::Moving {
            id,
            start,
            nodes,
            applied: (0.0, 0.0),
        };
    }

    fn begin_resize(&mut self, id: PointerId, handle: Handle, start: Point) {
        let doc = self.editor.document();
        let Some(start_bounds) = self.selection.bounds(doc) else {
            return;
        };
        let nodes: Vec<ResizeNode> = self
            .movable_top_level()
            .into_iter()
            .filter_map(|n| {
                let node = doc.node(n)?;
                let world = world_rect(doc, n)?;
                let origin = node
                    .parent
                    .and_then(|p| world_rect(doc, p))
                    .map_or(Point::ZERO, |r| r.origin());
                Some(ResizeNode {
                    id: n,
                    world,
                    origin,
                })
            })
            .collect();
        if nodes.is_empty() {
            return;
        }
        self.editor.begin_transaction();
        self.gesture = Gesture::Resizing {
            id,
            handle,
            start,
            start_bounds,
            nodes,
            applied: None,
        };
    }

    fn begin_marquee(&mut self, id: PointerId, start: Point, scope: Option<NodeId>) {
        let base = if self.multi_select {
            self.selection.ids().to_vec()
        } else {
            Vec::new()
        };
        self.gesture = Gesture::Marquee {
            id,
            start_world: self.camera.screen_to_world(start),
            scope,
            base,
            before: self.selection.ids().to_vec(),
        };
    }

    /// Distance from the landing point in design pixels, whole pixels when snapping is on.
    fn world_delta(&self, start: Point, pos: Point) -> (f32, f32) {
        let zoom = self.camera.zoom;
        let (mut dx, mut dy) = ((pos.x - start.x) / zoom, (pos.y - start.y) / zoom);
        if self.config.snap_to_pixel {
            dx = dx.round();
            dy = dy.round();
        }
        (dx, dy)
    }

    fn update_move(&mut self, pos: Point) -> Update {
        let Gesture::Moving { start, .. } = &self.gesture else {
            return Update::default();
        };
        let (dx, dy) = self.world_delta(*start, pos);
        let Gesture::Moving { nodes, applied, .. } = &mut self.gesture else {
            return Update::default();
        };
        if (dx, dy) == *applied {
            return Update::default();
        }
        *applied = (dx, dy);
        let mut update = Update::document();
        // Each step replays the whole move from the start: rollback keeps the history at one entry.
        if let Err(error) = self.editor.rollback_transaction() {
            update.error = Some(error.to_string());
        }
        self.editor.begin_transaction();
        if (dx, dy) != (0.0, 0.0) {
            let commands: Vec<Command> = nodes
                .iter()
                .map(|(id, rect)| Command::Set {
                    id: *id,
                    change: PropChange::Rect(Rect::new(rect.x + dx, rect.y + dy, rect.w, rect.h)),
                })
                .collect();
            if let Err(error) = self.editor.exec(Command::Batch(commands)) {
                update.error = Some(error.to_string());
            }
        }
        update
    }

    fn update_resize(&mut self, pos: Point) -> Update {
        let Gesture::Resizing { start, .. } = &self.gesture else {
            return Update::default();
        };
        let (dx, dy) = self.world_delta(*start, pos);
        let options = ResizeOptions {
            min_size: MIN_NODE_SIZE,
            keep_aspect: self.lock_aspect,
        };
        let Gesture::Resizing {
            handle,
            start_bounds,
            nodes,
            applied,
            ..
        } = &mut self.gesture
        else {
            return Update::default();
        };
        let new_bounds = resize_rect(start_bounds, *handle, Point::new(dx, dy), &options);
        if new_bounds == applied.unwrap_or(*start_bounds) {
            return Update::default();
        }
        *applied = Some(new_bounds);
        let mut update = Update::document();
        if let Err(error) = self.editor.rollback_transaction() {
            update.error = Some(error.to_string());
        }
        self.editor.begin_transaction();
        if new_bounds == *start_bounds {
            return update;
        }
        let sx = if start_bounds.w > EPS {
            new_bounds.w / start_bounds.w
        } else {
            1.0
        };
        let sy = if start_bounds.h > EPS {
            new_bounds.h / start_bounds.h
        } else {
            1.0
        };
        let whole_box = nodes.len() == 1 && nodes[0].world == *start_bounds;
        for node in nodes.iter() {
            let world = if whole_box {
                new_bounds
            } else {
                Rect::new(
                    new_bounds.x + (node.world.x - start_bounds.x) * sx,
                    new_bounds.y + (node.world.y - start_bounds.y) * sy,
                    node.world.w * sx,
                    node.world.h * sy,
                )
            };
            let relative = Rect::new(
                world.x - node.origin.x,
                world.y - node.origin.y,
                world.w,
                world.h,
            );
            if let Err(error) = self.editor.resize_node(node.id, relative) {
                update.error = Some(error.to_string());
                let _ = self.editor.rollback_transaction();
                self.editor.begin_transaction();
                break;
            }
        }
        update
    }

    fn update_marquee(&mut self, pos: Point) -> Update {
        let current = self.camera.screen_to_world(pos);
        let Gesture::Marquee {
            start_world,
            scope,
            base,
            ..
        } = &self.gesture
        else {
            return Update::default();
        };
        let rect = Rect::from_corners(*start_world, current);
        let mut ids = base.clone();
        for hit in nodes_in_rect(
            self.editor.document(),
            &rect,
            MarqueeMode::Intersect,
            *scope,
            false,
        ) {
            if !ids.contains(&hit) {
                ids.push(hit);
            }
        }
        let next = Selection::from_ids(ids);
        let mut update = Update {
            redraw: true,
            ..Update::default()
        };
        if next != self.selection {
            self.selection = next;
            update.selection_changed = true;
        }
        self.marquee = Some(rect);
        update
    }

    // ----- camera helpers ----------------------------------------------------------------------

    fn content_bounds(&self) -> Option<Rect> {
        let doc = self.editor.document();
        doc.roots()
            .iter()
            .filter_map(|id| world_rect(doc, *id))
            .filter(|r| r.is_finite())
            .reduce(|a, b| a.union(&b))
    }

    /// The view centre may not leave the content, so the design cannot be lost off screen.
    fn clamp_camera(&mut self) {
        if let Some(content) = self.content_bounds() {
            self.camera.clamp_center_to(&content, self.viewport);
        }
    }
}

fn sane_viewport(size: Size) -> Size {
    if size.w.is_finite() && size.h.is_finite() && size.w >= 1.0 && size.h >= 1.0 {
        size
    } else {
        Size::new(1.0, 1.0)
    }
}

fn sane_dpr(dpr: f32) -> f32 {
    if dpr.is_finite() && dpr > 0.0 {
        dpr
    } else {
        1.0
    }
}

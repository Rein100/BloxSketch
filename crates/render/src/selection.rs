// Rust 2021 | crates/render/src/selection.rs | selection set, resize handles and resize math | all targets
//! The set is ordered (the last id is the primary selection) and serialisable so that "Continue last
//! project" can restore it together with the camera. Handle geometry works in screen pixels, resizing
//! in world units; both are pure functions.
use serde::{Deserialize, Serialize};

use pocketframe_core::document::Document;
use pocketframe_core::geometry::{Rect, MAX_COORD};
use pocketframe_core::node::NodeId;

use crate::geom::{Point, RectExt};
use crate::scene::world_rect;

/// Edge handles disappear when the edge is shorter than this many handle sizes (they would overlap).
const EDGE_HANDLE_MIN_SPAN: f32 = 3.0;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    ids: Vec<NodeId>,
}

impl Selection {
    pub fn new() -> Selection {
        Selection::default()
    }

    pub fn from_ids(ids: impl IntoIterator<Item = NodeId>) -> Selection {
        let mut selection = Selection::new();
        for id in ids {
            selection.add(id);
        }
        selection
    }

    pub fn ids(&self) -> &[NodeId] {
        &self.ids
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn contains(&self, id: NodeId) -> bool {
        self.ids.contains(&id)
    }

    /// The most recently added node.
    pub fn primary(&self) -> Option<NodeId> {
        self.ids.last().copied()
    }

    /// Replaces the selection with a single node.
    pub fn set(&mut self, id: NodeId) {
        self.ids.clear();
        self.ids.push(id);
    }

    pub fn add(&mut self, id: NodeId) {
        if !self.contains(id) {
            self.ids.push(id);
        }
    }

    pub fn remove(&mut self, id: NodeId) {
        self.ids.retain(|existing| *existing != id);
    }

    /// Shift-tap: removes the node when selected, adds it otherwise.
    pub fn toggle(&mut self, id: NodeId) {
        if self.contains(id) {
            self.remove(id);
        } else {
            self.add(id);
        }
    }

    pub fn clear(&mut self) {
        self.ids.clear();
    }

    /// Drops ids that no longer exist (after delete or undo). Returns true when something changed.
    pub fn prune(&mut self, doc: &Document) -> bool {
        let before = self.ids.len();
        self.ids.retain(|id| doc.contains(*id));
        self.ids.len() != before
    }

    /// Union of the world rectangles of the selected nodes.
    pub fn bounds(&self, doc: &Document) -> Option<Rect> {
        self.ids
            .iter()
            .filter_map(|id| world_rect(doc, *id))
            .reduce(|a, b| a.union(&b))
    }

    /// False when any selected node (or one of its ancestors) is locked: such a selection has no handles.
    pub fn is_editable(&self, doc: &Document) -> bool {
        self.ids.iter().all(|id| {
            let mut current = Some(*id);
            let mut steps = 0;
            while let Some(node_id) = current {
                steps += 1;
                if steps > pocketframe_core::document::MAX_DEPTH + 2 {
                    return false;
                }
                match doc.node(node_id) {
                    Some(node) if node.locked => return false,
                    Some(node) => current = node.parent,
                    None => return false,
                }
            }
            true
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl Handle {
    pub const ALL: [Handle; 8] = [
        Handle::TopLeft,
        Handle::Top,
        Handle::TopRight,
        Handle::Right,
        Handle::BottomRight,
        Handle::Bottom,
        Handle::BottomLeft,
        Handle::Left,
    ];

    pub fn is_corner(self) -> bool {
        matches!(
            self,
            Handle::TopLeft | Handle::TopRight | Handle::BottomRight | Handle::BottomLeft
        )
    }

    fn moves_left(self) -> bool {
        matches!(self, Handle::TopLeft | Handle::Left | Handle::BottomLeft)
    }

    fn moves_right(self) -> bool {
        matches!(self, Handle::TopRight | Handle::Right | Handle::BottomRight)
    }

    fn moves_top(self) -> bool {
        matches!(self, Handle::TopLeft | Handle::Top | Handle::TopRight)
    }

    fn moves_bottom(self) -> bool {
        matches!(
            self,
            Handle::BottomLeft | Handle::Bottom | Handle::BottomRight
        )
    }
}

pub fn handle_point(bounds: &Rect, handle: Handle) -> Point {
    let c = bounds.center();
    match handle {
        Handle::TopLeft => Point::new(bounds.x, bounds.y),
        Handle::Top => Point::new(c.x, bounds.y),
        Handle::TopRight => Point::new(bounds.right(), bounds.y),
        Handle::Right => Point::new(bounds.right(), c.y),
        Handle::BottomRight => Point::new(bounds.right(), bounds.bottom()),
        Handle::Bottom => Point::new(c.x, bounds.bottom()),
        Handle::BottomLeft => Point::new(bounds.x, bounds.bottom()),
        Handle::Left => Point::new(bounds.x, c.y),
    }
}

/// Handles worth showing for a selection of this on-screen size: corners always, an edge handle only
/// when its edge is long enough that it does not collide with the corner handles.
pub fn visible_handles(bounds_screen: &Rect, handle_size: f32) -> Vec<Handle> {
    let span = EDGE_HANDLE_MIN_SPAN * handle_size;
    Handle::ALL
        .into_iter()
        .filter(|handle| match handle {
            Handle::Top | Handle::Bottom => bounds_screen.w >= span,
            Handle::Left | Handle::Right => bounds_screen.h >= span,
            _ => true,
        })
        .collect()
}

/// The visible handle closest to `point` within `radius` (all in screen pixels). Corners win ties,
/// which matters on tiny selections where handles overlap.
pub fn hit_handle(
    bounds_screen: &Rect,
    point: Point,
    radius: f32,
    handle_size: f32,
) -> Option<Handle> {
    if !point.is_finite() || !bounds_screen.is_finite() || !radius.is_finite() {
        return None;
    }
    visible_handles(bounds_screen, handle_size)
        .into_iter()
        .map(|handle| (handle, handle_point(bounds_screen, handle).distance(point)))
        .filter(|(_, distance)| *distance <= radius)
        .min_by(|a, b| {
            let tie = (a.1 - b.1).abs() < 1.0e-3;
            if tie {
                b.0.is_corner().cmp(&a.0.is_corner())
            } else {
                a.1.total_cmp(&b.1)
            }
        })
        .map(|(handle, _)| handle)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResizeOptions {
    /// Smallest width/height a resize may produce (world units); a node already smaller keeps its size.
    pub min_size: f32,
    /// Corner handles keep the aspect ratio of the starting rectangle.
    pub keep_aspect: bool,
}

impl Default for ResizeOptions {
    fn default() -> Self {
        ResizeOptions {
            min_size: 1.0,
            keep_aspect: false,
        }
    }
}

/// New rectangle after dragging `handle` by `delta` (world units) from `start`. The opposite edge or
/// corner stays put and the rectangle never flips. Invalid input or a result outside the model's
/// coordinate range returns `start` unchanged.
pub fn resize_rect(start: &Rect, handle: Handle, delta: Point, options: &ResizeOptions) -> Rect {
    if !start.is_valid() || !delta.is_finite() {
        return *start;
    }
    let min_w = options.min_size.max(0.0).min(start.w);
    let min_h = options.min_size.max(0.0).min(start.h);
    let (mut x0, mut y0, mut x1, mut y1) = (start.x, start.y, start.right(), start.bottom());
    if handle.moves_left() {
        x0 += delta.x;
    }
    if handle.moves_right() {
        x1 += delta.x;
    }
    if handle.moves_top() {
        y0 += delta.y;
    }
    if handle.moves_bottom() {
        y1 += delta.y;
    }

    if handle.is_corner() && options.keep_aspect && start.w > 0.0 && start.h > 0.0 {
        let floor = (min_w / start.w).max(min_h / start.h);
        let scale = ((x1 - x0) / start.w).max((y1 - y0) / start.h).max(floor);
        let (w, h) = (start.w * scale, start.h * scale);
        // the corner opposite to the dragged one stays fixed
        if handle.moves_left() {
            x0 = start.right() - w;
            x1 = start.right();
        } else {
            x0 = start.x;
            x1 = start.x + w;
        }
        if handle.moves_top() {
            y0 = start.bottom() - h;
            y1 = start.bottom();
        } else {
            y0 = start.y;
            y1 = start.y + h;
        }
    } else {
        if x1 - x0 < min_w {
            if handle.moves_left() {
                x0 = x1 - min_w;
            } else {
                x1 = x0 + min_w;
            }
        }
        if y1 - y0 < min_h {
            if handle.moves_top() {
                y0 = y1 - min_h;
            } else {
                y1 = y0 + min_h;
            }
        }
    }
    let resized = Rect::new(x0, y0, x1 - x0, y1 - y0);
    if resized.is_valid() && resized.x.abs() <= MAX_COORD && resized.y.abs() <= MAX_COORD {
        resized
    } else {
        *start
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pocketframe_core::color::Rgba;
    use pocketframe_core::command::{Command, PropChange};
    use pocketframe_core::node::Node;
    use pocketframe_core::sample::sample_document;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    fn assert_rect(actual: Rect, expected: Rect) {
        assert!(
            (actual.x - expected.x).abs() < 1e-3
                && (actual.y - expected.y).abs() < 1e-3
                && (actual.w - expected.w).abs() < 1e-3
                && (actual.h - expected.h).abs() < 1e-3,
            "{actual:?} != {expected:?}"
        );
    }

    #[test]
    fn selection_is_an_ordered_set() {
        let mut s = Selection::from_ids([NodeId(3), NodeId(5), NodeId(3)]);
        assert_eq!(s.ids(), &[NodeId(3), NodeId(5)]);
        assert_eq!(s.primary(), Some(NodeId(5)));
        s.toggle(NodeId(3));
        assert_eq!(s.ids(), &[NodeId(5)]);
        s.toggle(NodeId(9));
        s.set(NodeId(7));
        assert_eq!(s.len(), 1);
        s.add(NodeId(7));
        assert_eq!(s.len(), 1);
        s.clear();
        assert!(s.is_empty() && s.primary().is_none());
    }

    #[test]
    fn prune_bounds_and_editability_follow_the_document() {
        let mut doc = sample_document().unwrap();
        let find = |doc: &Document, name: &str| {
            doc.preorder()
                .into_iter()
                .find(|id| doc.node(*id).is_some_and(|n| n.name == name))
                .unwrap()
        };
        let card = find(&doc, "Card");
        let amount = find(&doc, "BalanceAmount");
        let top_bar = find(&doc, "TopBar");
        let mut s = Selection::from_ids([card, NodeId(9_999)]);
        assert!(s.prune(&doc));
        assert_eq!(s.ids(), &[card]);
        assert!(!s.prune(&doc));
        assert_eq!(s.bounds(&doc), Some(r(505.0, 200.0, 320.0, 180.0)));
        s.add(top_bar);
        assert_eq!(s.bounds(&doc), Some(r(470.0, 0.0, 390.0, 380.0)));
        assert!(Selection::new().bounds(&doc).is_none());

        let editable = Selection::from_ids([amount]);
        assert!(editable.is_editable(&doc));
        doc.apply(&Command::Set {
            id: card,
            change: PropChange::Locked(true),
        })
        .unwrap();
        assert!(
            !editable.is_editable(&doc),
            "a locked ancestor locks the selection"
        );
        assert!(Selection::from_ids([top_bar]).is_editable(&doc));
    }

    #[test]
    fn handle_points_and_visibility() {
        let b = r(10.0, 20.0, 100.0, 60.0);
        assert_eq!(handle_point(&b, Handle::TopLeft), Point::new(10.0, 20.0));
        assert_eq!(handle_point(&b, Handle::Right), Point::new(110.0, 50.0));
        assert_eq!(handle_point(&b, Handle::Bottom), Point::new(60.0, 80.0));
        assert_eq!(visible_handles(&b, 12.0).len(), 8);
        let thin = r(0.0, 0.0, 100.0, 20.0);
        let handles = visible_handles(&thin, 12.0);
        assert!(!handles.contains(&Handle::Left) && !handles.contains(&Handle::Right));
        assert!(handles.contains(&Handle::Top) && handles.contains(&Handle::TopLeft));
        let tiny = r(0.0, 0.0, 10.0, 10.0);
        assert_eq!(visible_handles(&tiny, 12.0).len(), 4, "corners only");
    }

    #[test]
    fn handle_hit_testing_prefers_the_closest_and_corners_on_ties() {
        let b = r(100.0, 100.0, 200.0, 100.0);
        assert_eq!(
            hit_handle(&b, Point::new(104.0, 97.0), 22.0, 12.0),
            Some(Handle::TopLeft)
        );
        assert_eq!(
            hit_handle(&b, Point::new(200.0, 110.0), 22.0, 12.0),
            Some(Handle::Top)
        );
        assert_eq!(
            hit_handle(&b, Point::new(200.0, 150.0), 22.0, 12.0),
            None,
            "centre is not a handle"
        );
        // a 10x10 selection: all corner handles are within the radius; the nearest corner wins
        let tiny = r(100.0, 100.0, 10.0, 10.0);
        assert_eq!(
            hit_handle(&tiny, Point::new(101.0, 101.0), 22.0, 12.0),
            Some(Handle::TopLeft)
        );
        assert_eq!(
            hit_handle(&tiny, Point::new(109.0, 109.0), 22.0, 12.0),
            Some(Handle::BottomRight)
        );
        // exact tie between a corner and an edge handle (zero-width rectangle): the corner wins
        let line = r(100.0, 100.0, 0.0, 0.0);
        assert!(
            hit_handle(&line, Point::new(100.0, 100.0), 22.0, 12.0).is_some_and(Handle::is_corner)
        );
        assert_eq!(hit_handle(&b, Point::new(f32::NAN, 0.0), 22.0, 12.0), None);
    }

    #[test]
    fn edge_and_corner_resizes_keep_the_opposite_side_fixed() {
        let start = r(100.0, 100.0, 200.0, 100.0);
        let opts = ResizeOptions::default();
        assert_rect(
            resize_rect(&start, Handle::Right, Point::new(50.0, 999.0), &opts),
            r(100.0, 100.0, 250.0, 100.0),
        );
        assert_rect(
            resize_rect(&start, Handle::Left, Point::new(-30.0, 0.0), &opts),
            r(70.0, 100.0, 230.0, 100.0),
        );
        assert_rect(
            resize_rect(&start, Handle::Top, Point::new(0.0, 40.0), &opts),
            r(100.0, 140.0, 200.0, 60.0),
        );
        assert_rect(
            resize_rect(&start, Handle::BottomRight, Point::new(20.0, 10.0), &opts),
            r(100.0, 100.0, 220.0, 110.0),
        );
        assert_rect(
            resize_rect(&start, Handle::TopLeft, Point::new(-20.0, -10.0), &opts),
            r(80.0, 90.0, 220.0, 110.0),
        );
    }

    #[test]
    fn resizing_never_flips_and_respects_the_minimum() {
        let start = r(100.0, 100.0, 200.0, 100.0);
        let opts = ResizeOptions {
            min_size: 8.0,
            keep_aspect: false,
        };
        assert_rect(
            resize_rect(&start, Handle::Right, Point::new(-500.0, 0.0), &opts),
            r(100.0, 100.0, 8.0, 100.0),
        );
        assert_rect(
            resize_rect(&start, Handle::Left, Point::new(500.0, 0.0), &opts),
            r(292.0, 100.0, 8.0, 100.0),
        );
        assert_rect(
            resize_rect(&start, Handle::Bottom, Point::new(0.0, -500.0), &opts),
            r(100.0, 100.0, 200.0, 8.0),
        );
        assert_rect(
            resize_rect(&start, Handle::Top, Point::new(0.0, 500.0), &opts),
            r(100.0, 192.0, 200.0, 8.0),
        );
        // a rectangle that is already smaller than the minimum is not forced to grow
        let small = r(0.0, 0.0, 3.0, 3.0);
        assert_rect(
            resize_rect(&small, Handle::Right, Point::new(-10.0, 0.0), &opts),
            r(0.0, 0.0, 3.0, 3.0),
        );
    }

    #[test]
    fn aspect_locked_corner_resizes_scale_uniformly_around_the_fixed_corner() {
        let start = r(100.0, 100.0, 200.0, 100.0);
        let opts = ResizeOptions {
            min_size: 1.0,
            keep_aspect: true,
        };
        // dragging right by 100 is a 1.5x scale; the height follows
        assert_rect(
            resize_rect(&start, Handle::BottomRight, Point::new(100.0, 0.0), &opts),
            r(100.0, 100.0, 300.0, 150.0),
        );
        // the larger relative change wins
        assert_rect(
            resize_rect(&start, Handle::BottomRight, Point::new(0.0, 100.0), &opts),
            r(100.0, 100.0, 400.0, 200.0),
        );
        // top-left keeps the bottom-right corner at (300, 200)
        assert_rect(
            resize_rect(&start, Handle::TopLeft, Point::new(-100.0, 0.0), &opts),
            r(0.0, 50.0, 300.0, 150.0),
        );
        // shrinking to nothing stops at the minimum on the smaller side
        let squeezed = resize_rect(
            &start,
            Handle::BottomRight,
            Point::new(-10_000.0, -10_000.0),
            &opts,
        );
        assert!(
            (squeezed.h - 1.0).abs() < 1e-3 && (squeezed.w - 2.0).abs() < 1e-3,
            "{squeezed:?}"
        );
        // edge handles ignore keep_aspect
        assert_rect(
            resize_rect(&start, Handle::Right, Point::new(50.0, 0.0), &opts),
            r(100.0, 100.0, 250.0, 100.0),
        );
    }

    #[test]
    fn invalid_resizes_return_the_start_rectangle() {
        let start = r(0.0, 0.0, 10.0, 10.0);
        let opts = ResizeOptions::default();
        assert_eq!(
            resize_rect(&start, Handle::Right, Point::new(f32::NAN, 0.0), &opts),
            start
        );
        assert_eq!(
            resize_rect(&start, Handle::Right, Point::new(1.0e9, 0.0), &opts),
            start
        );
        assert_eq!(
            resize_rect(
                &r(f32::NAN, 0.0, 1.0, 1.0),
                Handle::Right,
                Point::ZERO,
                &opts
            )
            .w,
            1.0
        );
        let _ = Node::frame("unused", start);
        let _ = Rgba::WHITE;
    }
}

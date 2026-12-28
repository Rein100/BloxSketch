// Rust 2021 | crates/render/src/hit.rs | hit-testing and marquee queries on a Document | all targets
//! Pure queries on the document, independent of the display list. Rules:
//! * topmost first (last child on top), children before their parent, hidden subtrees are skipped;
//! * a clipping node only lets children be hit inside its own outline;
//! * locked nodes and everything below them are click-through unless `include_locked` is set;
//! * root screens are hit by area; other frames only when they paint something (fill or stroke), and a
//!   stroke-only frame only along its stroke; every other node kind is hit by its whole outline;
//! * `tolerance` widens outlines (world units) so thin shapes can be tapped with a finger.
use pocketframe_core::document::{Document, MAX_DEPTH};
use pocketframe_core::geometry::Rect;
use pocketframe_core::node::{Node, NodeId, NodeKind};

use crate::geom::{Point, RectExt};
use crate::scene::{node_shape, world_rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitScope {
    /// The deepest node under the point.
    Deepest,
    /// The ancestor-or-self of the deepest hit whose parent is the given node (`None`: a root screen).
    /// Hits outside that node resolve to their own root screen.
    Within(Option<NodeId>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitOptions {
    /// Distance in world units by which outlines count as hit. 0 is an exact test.
    pub tolerance: f32,
    pub include_locked: bool,
    pub scope: HitScope,
}

impl Default for HitOptions {
    fn default() -> Self {
        HitOptions {
            tolerance: 0.0,
            include_locked: false,
            scope: HitScope::Deepest,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarqueeMode {
    /// Nodes whose rectangle overlaps the marquee.
    Intersect,
    /// Nodes whose rectangle lies completely inside the marquee.
    Contain,
}

pub fn hit_test(doc: &Document, point: Point, options: &HitOptions) -> Option<NodeId> {
    if !point.is_finite() {
        return None;
    }
    let tolerance = if options.tolerance.is_finite() {
        options.tolerance.max(0.0)
    } else {
        0.0
    };
    let leaf = deepest_hit(doc, point, tolerance, options.include_locked)?;
    Some(resolve_scope(doc, leaf, options.scope))
}

/// Finger-friendly variant: an exact hit on a real node wins; otherwise the nearest node within
/// `slop` world units is chosen; the root screen under the finger is the last resort.
pub fn hit_test_touch(
    doc: &Document,
    point: Point,
    slop: f32,
    include_locked: bool,
    scope: HitScope,
) -> Option<NodeId> {
    if !point.is_finite() {
        return None;
    }
    let slop = if slop.is_finite() { slop.max(0.0) } else { 0.0 };
    let is_real = |id: &NodeId| doc.node(*id).is_some_and(|n| n.parent.is_some());
    let exact = deepest_hit(doc, point, 0.0, include_locked);
    let leaf = if exact.as_ref().is_some_and(is_real) {
        exact
    } else {
        let loose = deepest_hit(doc, point, slop, include_locked);
        if loose.as_ref().is_some_and(is_real) {
            loose
        } else {
            exact.or(loose)
        }
    };
    leaf.map(|id| resolve_scope(doc, id, scope))
}

/// Maps a hit to the node the user would select under `scope`.
pub fn resolve_scope(doc: &Document, leaf: NodeId, scope: HitScope) -> NodeId {
    let HitScope::Within(parent) = scope else {
        return leaf;
    };
    let mut current = leaf;
    for _ in 0..=MAX_DEPTH + 1 {
        let Some(node) = doc.node(current) else {
            return leaf;
        };
        if node.parent == parent {
            return current;
        }
        match node.parent {
            Some(up) => current = up,
            None => return current,
        }
    }
    leaf
}

/// Children of `scope` (`None`: the root screens) that overlap or lie inside `rect`, back to front.
/// Only bounding rectangles are compared. Hidden nodes are never returned.
pub fn nodes_in_rect(
    doc: &Document,
    rect: &Rect,
    mode: MarqueeMode,
    scope: Option<NodeId>,
    include_locked: bool,
) -> Vec<NodeId> {
    if !rect.is_finite() {
        return Vec::new();
    }
    let candidates: Vec<NodeId> = match scope {
        None => doc.roots().to_vec(),
        Some(parent) => doc
            .node(parent)
            .map(|n| n.children.clone())
            .unwrap_or_default(),
    };
    candidates
        .into_iter()
        .filter(|id| {
            let Some(node) = doc.node(*id) else {
                return false;
            };
            if !node.visible || (node.locked && !include_locked) {
                return false;
            }
            let Some(world) = world_rect(doc, *id) else {
                return false;
            };
            match mode {
                MarqueeMode::Contain => rect.contains_rect(&world),
                MarqueeMode::Intersect => {
                    world.x < rect.right()
                        && rect.x < world.right()
                        && world.y < rect.bottom()
                        && rect.y < world.bottom()
                }
            }
        })
        .collect()
}

fn deepest_hit(
    doc: &Document,
    point: Point,
    tolerance: f32,
    include_locked: bool,
) -> Option<NodeId> {
    let walker = Walker {
        doc,
        point,
        tolerance,
        include_locked,
    };
    doc.roots()
        .iter()
        .rev()
        .find_map(|&root| walker.visit(root, Point::ZERO, 0))
}

struct Walker<'a> {
    doc: &'a Document,
    point: Point,
    tolerance: f32,
    include_locked: bool,
}

impl Walker<'_> {
    fn visit(&self, id: NodeId, origin: Point, depth: usize) -> Option<NodeId> {
        if depth > MAX_DEPTH {
            return None;
        }
        let node = self.doc.node(id)?;
        if !node.visible || (node.locked && !self.include_locked) || !node.rect.is_finite() {
            return None;
        }
        let world = Rect::new(
            origin.x + node.rect.x,
            origin.y + node.rect.y,
            node.rect.w.max(0.0),
            node.rect.h.max(0.0),
        );
        let shape = node_shape(node, world);
        let children_reachable = !node.clips_content || shape.contains(self.point, 0.0);
        if children_reachable {
            for &child in node.children.iter().rev() {
                if let Some(hit) = self.visit(child, world.origin(), depth + 1) {
                    return Some(hit);
                }
            }
        }
        self.hits_itself(node, &shape).then_some(id)
    }

    fn hits_itself(&self, node: &Node, shape: &crate::display::Shape) -> bool {
        let distance = shape.signed_distance(self.point);
        if !matches!(node.kind, NodeKind::Frame) || node.parent.is_none() {
            return distance <= self.tolerance;
        }
        match (&node.fill, &node.stroke) {
            (pocketframe_core::style::Fill::None, None) => false,
            (pocketframe_core::style::Fill::None, Some(stroke)) => {
                distance.abs() <= stroke.thickness.max(0.0) + self.tolerance
            }
            _ => distance <= self.tolerance,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pocketframe_core::color::Rgba;
    use pocketframe_core::command::{Command, PropChange};
    use pocketframe_core::node::TextData;
    use pocketframe_core::sample::sample_document;
    use pocketframe_core::style::Stroke;

    fn id_named(doc: &Document, name: &str) -> NodeId {
        doc.preorder()
            .into_iter()
            .find(|id| doc.node(*id).is_some_and(|n| n.name == name))
            .unwrap_or_else(|| panic!("no node named {name}"))
    }

    fn hit(doc: &Document, x: f32, y: f32) -> Option<String> {
        hit_test(doc, Point::new(x, y), &HitOptions::default())
            .and_then(|id| doc.node(id).map(|n| n.name.clone()))
    }

    #[test]
    fn deepest_node_wins_and_screens_catch_the_rest() {
        let doc = sample_document().unwrap();
        // Home is at x=470: the card is at (505,200,320,180); its amount text at (525,252,280,40)
        assert_eq!(hit(&doc, 600.0, 270.0).as_deref(), Some("BalanceAmount"));
        assert_eq!(hit(&doc, 700.0, 350.0).as_deref(), Some("Card"));
        assert_eq!(hit(&doc, 480.0, 400.0).as_deref(), Some("Home"));
        assert_eq!(hit(&doc, 20.0, 400.0).as_deref(), Some("Login"));
        assert_eq!(hit(&doc, 430.0, 400.0), None, "gap between the screens");
        assert_eq!(hit(&doc, -50.0, 10.0), None);
    }

    #[test]
    fn ellipse_and_rounded_corners_respect_the_shape() {
        let doc = sample_document().unwrap();
        // AddButton: circle at (470+310, 668) size 56, centre (808, 696)
        assert_eq!(hit(&doc, 808.0, 696.0).as_deref(), Some("AddButton"));
        assert_eq!(
            hit(&doc, 782.0, 670.0).as_deref(),
            Some("Home"),
            "square corner of the circle's box"
        );
        // Card radius 20: the very corner (505,200) is outside the rounded rectangle
        assert_eq!(hit(&doc, 505.5, 200.5).as_deref(), Some("Home"));
        assert_eq!(hit(&doc, 530.0, 205.0).as_deref(), Some("Card"));
    }

    #[test]
    fn tolerance_reaches_into_thin_and_nearby_shapes() {
        let mut doc = Document::new("thin");
        let s = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 200.0, 200.0)),
            )
            .unwrap();
        let line = doc
            .add_node(
                Some(s),
                None,
                Node::rectangle("Line", Rect::new(20.0, 100.0, 100.0, 1.0)).with_solid(Rgba::BLACK),
            )
            .unwrap();
        let near = Point::new(50.0, 106.0);
        assert_eq!(hit_test(&doc, near, &HitOptions::default()), Some(s));
        let loose = HitOptions {
            tolerance: 8.0,
            ..HitOptions::default()
        };
        assert_eq!(hit_test(&doc, near, &loose), Some(line));
        assert_eq!(
            hit_test_touch(&doc, near, 8.0, false, HitScope::Deepest),
            Some(line)
        );
        assert_eq!(
            hit_test_touch(&doc, Point::new(50.0, 140.0), 8.0, false, HitScope::Deepest),
            Some(s)
        );
    }

    #[test]
    fn exact_hits_beat_slop_for_neighbouring_nodes() {
        let mut doc = Document::new("slop");
        let s = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 300.0, 100.0)),
            )
            .unwrap();
        let under = doc
            .add_node(
                Some(s),
                None,
                Node::rectangle("Under", Rect::new(0.0, 0.0, 100.0, 100.0)).with_solid(Rgba::WHITE),
            )
            .unwrap();
        let top = doc
            .add_node(
                Some(s),
                None,
                Node::rectangle("Top", Rect::new(101.0, 40.0, 60.0, 20.0)).with_solid(Rgba::BLACK),
            )
            .unwrap();
        let touch = |x: f32, y: f32, slop: f32| {
            hit_test_touch(&doc, Point::new(x, y), slop, false, HitScope::Deepest)
        };
        // on Under, 3 units from Top (which is also above it in z-order): the exact hit keeps the tap
        assert_eq!(touch(98.0, 50.0, 8.0), Some(under));
        assert_eq!(touch(98.0, 50.0, 0.0), Some(under));
        // in the 1-unit gap nothing is hit exactly (only the screen), so slop picks the topmost neighbour
        assert_eq!(touch(100.5, 50.0, 8.0), Some(top));
        assert_eq!(touch(100.5, 50.0, 0.0), Some(s));
        // 10 units below Top: out of reach for slop 8, within reach for slop 12
        assert_eq!(touch(150.0, 70.0, 8.0), Some(s));
        assert_eq!(touch(150.0, 70.0, 12.0), Some(top));
    }

    #[test]
    fn hidden_and_locked_nodes_are_click_through() {
        let mut doc = Document::new("states");
        let s = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 200.0, 200.0)),
            )
            .unwrap();
        let base = doc
            .add_node(
                Some(s),
                None,
                Node::rectangle("Base", Rect::new(0.0, 0.0, 100.0, 100.0)).with_solid(Rgba::WHITE),
            )
            .unwrap();
        let locked_frame = doc
            .add_node(
                Some(s),
                None,
                Node::frame("Locked", Rect::new(0.0, 0.0, 100.0, 100.0)).with_solid(Rgba::BLACK),
            )
            .unwrap();
        let inner = doc
            .add_node(
                Some(locked_frame),
                None,
                Node::rectangle("Inner", Rect::new(10.0, 10.0, 50.0, 50.0)).with_solid(Rgba::WHITE),
            )
            .unwrap();
        let hidden = doc
            .add_node(
                Some(s),
                None,
                Node::rectangle("Hidden", Rect::new(0.0, 0.0, 100.0, 100.0))
                    .with_solid(Rgba::BLACK)
                    .hidden(),
            )
            .unwrap();
        doc.apply(&Command::Set {
            id: locked_frame,
            change: PropChange::Locked(true),
        })
        .unwrap();
        let point = Point::new(20.0, 20.0);
        assert_eq!(hit_test(&doc, point, &HitOptions::default()), Some(base));
        let with_locked = HitOptions {
            include_locked: true,
            ..HitOptions::default()
        };
        assert_eq!(hit_test(&doc, point, &with_locked), Some(inner));
        assert!(!doc.node(hidden).unwrap().visible);
    }

    #[test]
    fn clipping_frames_do_not_reveal_children_outside_their_outline() {
        let mut doc = Document::new("clip");
        let s = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 400.0, 400.0)),
            )
            .unwrap();
        let clip = doc
            .add_node(
                Some(s),
                None,
                Node::frame("Clip", Rect::new(100.0, 100.0, 100.0, 100.0))
                    .with_solid(Rgba::WHITE)
                    .with_clips(true),
            )
            .unwrap();
        let child = doc
            .add_node(
                Some(clip),
                None,
                Node::rectangle("Wide", Rect::new(-50.0, 40.0, 300.0, 20.0))
                    .with_solid(Rgba::BLACK),
            )
            .unwrap();
        assert_eq!(
            hit_test(&doc, Point::new(150.0, 150.0), &HitOptions::default()),
            Some(child)
        );
        assert_eq!(
            hit_test(&doc, Point::new(60.0, 150.0), &HitOptions::default()),
            Some(s),
            "outside the clip"
        );
        let loose = HitOptions {
            tolerance: 8.0,
            ..HitOptions::default()
        };
        assert_eq!(
            hit_test(&doc, Point::new(95.0, 150.0), &loose),
            Some(clip),
            "the clip frame itself is reachable by slop"
        );
    }

    #[test]
    fn unpainted_and_stroke_only_frames_are_not_selected_by_area() {
        let mut doc = Document::new("frames");
        let s = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 400.0, 400.0)),
            )
            .unwrap();
        let bare = doc
            .add_node(
                Some(s),
                None,
                Node::frame("Bare", Rect::new(10.0, 10.0, 100.0, 100.0)),
            )
            .unwrap();
        let ring = doc
            .add_node(
                Some(s),
                None,
                Node::frame("Ring", Rect::new(200.0, 10.0, 100.0, 100.0))
                    .with_stroke(Stroke::new(Rgba::BLACK, 4.0)),
            )
            .unwrap();
        assert_eq!(
            hit_test(&doc, Point::new(50.0, 50.0), &HitOptions::default()),
            Some(s)
        );
        assert_eq!(
            hit_test(&doc, Point::new(250.0, 60.0), &HitOptions::default()),
            Some(s)
        );
        assert_eq!(
            hit_test(&doc, Point::new(201.0, 60.0), &HitOptions::default()),
            Some(ring)
        );
        assert!(doc.node(bare).is_some());
    }

    #[test]
    fn scope_resolution_climbs_to_the_requested_level() {
        let doc = sample_document().unwrap();
        let screen = id_named(&doc, "Home");
        let card = id_named(&doc, "Card");
        let amount = id_named(&doc, "BalanceAmount");
        let point = Point::new(600.0, 270.0);
        let within = |scope| {
            hit_test(
                &doc,
                point,
                &HitOptions {
                    scope,
                    ..HitOptions::default()
                },
            )
        };
        assert_eq!(within(HitScope::Deepest), Some(amount));
        assert_eq!(within(HitScope::Within(Some(card))), Some(amount));
        assert_eq!(within(HitScope::Within(Some(screen))), Some(card));
        assert_eq!(within(HitScope::Within(None)), Some(screen));
        // a scope that does not contain the hit falls back to the hit's own screen
        let other = id_named(&doc, "Login");
        assert_eq!(within(HitScope::Within(Some(other))), Some(screen));
    }

    #[test]
    fn marquee_selects_siblings_by_overlap_or_containment() {
        let doc = sample_document().unwrap();
        let screen = id_named(&doc, "Home");
        let top_bar = id_named(&doc, "TopBar");
        let card = id_named(&doc, "Card");
        let nav = id_named(&doc, "BottomNav");
        let rect = Rect::new(470.0, 0.0, 390.0, 260.0);
        let overlap = nodes_in_rect(&doc, &rect, MarqueeMode::Intersect, Some(screen), false);
        assert_eq!(overlap, vec![top_bar, card]);
        let contained = nodes_in_rect(&doc, &rect, MarqueeMode::Contain, Some(screen), false);
        assert_eq!(contained, vec![top_bar]);
        assert!(!overlap.contains(&nav));
        let screens = nodes_in_rect(
            &doc,
            &Rect::new(-10.0, -10.0, 1000.0, 1000.0),
            MarqueeMode::Contain,
            None,
            false,
        );
        assert_eq!(screens.len(), 2);
        // touching edges do not count as overlap
        let touching = nodes_in_rect(
            &doc,
            &Rect::new(860.0, 0.0, 50.0, 50.0),
            MarqueeMode::Intersect,
            None,
            false,
        );
        assert!(touching.is_empty());
        assert!(nodes_in_rect(
            &doc,
            &Rect::new(f32::NAN, 0.0, 1.0, 1.0),
            MarqueeMode::Intersect,
            None,
            false
        )
        .is_empty());
    }

    #[test]
    fn invalid_points_and_empty_documents_are_harmless() {
        let doc = sample_document().unwrap();
        assert_eq!(
            hit_test(&doc, Point::new(f32::NAN, 1.0), &HitOptions::default()),
            None
        );
        assert_eq!(
            hit_test_touch(
                &doc,
                Point::new(1.0, f32::INFINITY),
                5.0,
                false,
                HitScope::Deepest
            ),
            None
        );
        let empty = Document::new("empty");
        assert_eq!(
            hit_test(&empty, Point::new(1.0, 1.0), &HitOptions::default()),
            None
        );
        let mut text_doc = Document::new("t");
        let s = text_doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 100.0, 100.0)),
            )
            .unwrap();
        let t = text_doc
            .add_node(
                Some(s),
                None,
                Node::text(
                    "T",
                    Rect::new(10.0, 10.0, 50.0, 20.0),
                    TextData::new("x", 12.0, Rgba::BLACK),
                ),
            )
            .unwrap();
        let weird = HitOptions {
            tolerance: f32::NAN,
            ..HitOptions::default()
        };
        assert_eq!(hit_test(&text_doc, Point::new(20.0, 20.0), &weird), Some(t));
    }
}

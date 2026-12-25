// Rust 2021 | crates/core/src/layout.rs | constraint resolution, auto layout and reflow planning (pure over &Document) | all targets
//
// Sizing rules (design decisions, covered by tests):
// * `Fill` only applies inside an auto-layout parent; elsewhere it behaves like `Fixed`.
// * `Hug` applies to auto-layout frames (size from content) and to text/button nodes (size from a
//   `TextMeasurer`; without one the stored size is kept). Elsewhere it behaves like `Fixed`.
// * A `Fill` child on the main axis of a parent that hugs that axis behaves like `Fixed`.
// * Hidden children take no space in an auto-layout parent.
// * Wrapped-text height is measured at the node's stored width; `Editor` re-runs reflow until stable.
use std::collections::BTreeMap;

use crate::document::Document;
use crate::geometry::{Rect, Size};
use crate::node::{
    AutoLayout, Constraints, CrossAlign, Direction, HConstraint, MainAlign, Node, NodeId, NodeKind,
    SizeMode, Sizing, TextData, VConstraint,
};

/// Provides text extents for `Hug` sizing. Implemented by the renderer; the core has no fonts.
pub trait TextMeasurer {
    /// Size of `text` laid out within `max_width` (unbounded when `None`).
    fn measure(&self, text: &TextData, max_width: Option<f32>) -> Size;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutChange {
    pub id: NodeId,
    pub rect: Rect,
}

/// One axis of a constraint, independent of orientation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisKind {
    /// Keep the distance to the start edge (left/top).
    Min,
    /// Keep the distance to the end edge (right/bottom).
    Max,
    /// Keep the offset from the parent's centre.
    Center,
    /// Keep both edge distances; the length follows the parent.
    Stretch,
    /// Scale start and length with the parent.
    Scale,
}

pub fn h_axis(constraint: HConstraint) -> AxisKind {
    match constraint {
        HConstraint::Left => AxisKind::Min,
        HConstraint::Right => AxisKind::Max,
        HConstraint::Center => AxisKind::Center,
        HConstraint::LeftRight => AxisKind::Stretch,
        HConstraint::Scale => AxisKind::Scale,
    }
}

pub fn v_axis(constraint: VConstraint) -> AxisKind {
    match constraint {
        VConstraint::Top => AxisKind::Min,
        VConstraint::Bottom => AxisKind::Max,
        VConstraint::Center => AxisKind::Center,
        VConstraint::TopBottom => AxisKind::Stretch,
        VConstraint::Scale => AxisKind::Scale,
    }
}

/// New `(start, length)` of a child on one axis after its parent changed from `old_parent` to `new_parent`.
pub fn resolve_axis(
    kind: AxisKind,
    start: f32,
    len: f32,
    old_parent: f32,
    new_parent: f32,
) -> (f32, f32) {
    match kind {
        AxisKind::Min => (start, len),
        AxisKind::Max => {
            let far_gap = old_parent - (start + len);
            (new_parent - far_gap - len, len)
        }
        AxisKind::Center => {
            let offset = (start + len / 2.0) - old_parent / 2.0;
            (new_parent / 2.0 + offset - len / 2.0, len)
        }
        AxisKind::Stretch => {
            let far_gap = old_parent - (start + len);
            (start, (new_parent - start - far_gap).max(0.0))
        }
        AxisKind::Scale => {
            if old_parent.abs() < f32::EPSILON {
                (start, len)
            } else {
                let ratio = new_parent / old_parent;
                (start * ratio, len * ratio)
            }
        }
    }
}

pub fn apply_constraints(rect: Rect, constraints: Constraints, old: Size, new: Size) -> Rect {
    let (x, w) = resolve_axis(h_axis(constraints.horizontal), rect.x, rect.w, old.w, new.w);
    let (y, h) = resolve_axis(v_axis(constraints.vertical), rect.y, rect.h, old.h, new.h);
    Rect::new(x, y, w, h)
}

/// What the auto-layout arranger needs to know about one visible child.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChildSpec {
    /// Preferred size: stored size, or the intrinsic size of a hugging child.
    pub size: Size,
    /// Effective sizing (see `effective_sizing`).
    pub sizing: Sizing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arranged {
    /// Equals the input frame size except on hugging axes.
    pub frame_size: Size,
    /// Child rectangles relative to the frame's top-left, in input order.
    pub rects: Vec<Rect>,
}

fn split(horizontal: bool, w: f32, h: f32) -> (f32, f32) {
    if horizontal {
        (w, h)
    } else {
        (h, w)
    }
}

/// Lays children out along `layout.direction`. `hug` says which frame axes (x, y) size to content.
pub fn arrange(
    layout: &AutoLayout,
    hug: (bool, bool),
    frame_size: Size,
    children: &[ChildSpec],
) -> Arranged {
    let horizontal = layout.direction == Direction::Horizontal;
    let pad = layout.padding;
    let (pad_main_a, pad_main_b, pad_cross_a, pad_cross_b) = if horizontal {
        (pad.left, pad.right, pad.top, pad.bottom)
    } else {
        (pad.top, pad.bottom, pad.left, pad.right)
    };
    let (hug_main, hug_cross) = if horizontal { hug } else { (hug.1, hug.0) };
    let (frame_main, frame_cross) = split(horizontal, frame_size.w, frame_size.h);

    let main_mode = |c: &ChildSpec| {
        if horizontal {
            c.sizing.horizontal
        } else {
            c.sizing.vertical
        }
    };
    let cross_mode = |c: &ChildSpec| {
        if horizontal {
            c.sizing.vertical
        } else {
            c.sizing.horizontal
        }
    };
    let main_len = |c: &ChildSpec| split(horizontal, c.size.w, c.size.h).0;
    let cross_len = |c: &ChildSpec| split(horizontal, c.size.w, c.size.h).1;
    let fills_main = |c: &ChildSpec| main_mode(c) == SizeMode::Fill && !hug_main;

    let count = children.len();
    let spacing_total = layout.spacing * count.saturating_sub(1) as f32;
    let fixed_main: f32 = children
        .iter()
        .filter(|c| !fills_main(c))
        .map(main_len)
        .sum();
    let fill_count = children.iter().filter(|c| fills_main(c)).count();

    let inner_main = if hug_main {
        fixed_main + spacing_total
    } else {
        (frame_main - pad_main_a - pad_main_b).max(0.0)
    };
    let frame_main_out = if hug_main {
        inner_main + pad_main_a + pad_main_b
    } else {
        frame_main
    };
    let fill_len = if fill_count > 0 {
        (inner_main - fixed_main - spacing_total).max(0.0) / fill_count as f32
    } else {
        0.0
    };

    let cross_content = children.iter().map(cross_len).fold(0.0_f32, f32::max);
    let inner_cross = if hug_cross {
        cross_content
    } else {
        (frame_cross - pad_cross_a - pad_cross_b).max(0.0)
    };
    let frame_cross_out = if hug_cross {
        inner_cross + pad_cross_a + pad_cross_b
    } else {
        frame_cross
    };

    let mains: Vec<f32> = children
        .iter()
        .map(|c| if fills_main(c) { fill_len } else { main_len(c) })
        .collect();
    let crosses: Vec<f32> = children
        .iter()
        .map(|c| {
            if cross_mode(c) == SizeMode::Fill {
                inner_cross
            } else {
                cross_len(c)
            }
        })
        .collect();

    let used: f32 = mains.iter().sum::<f32>() + spacing_total;
    let free = (inner_main - used).max(0.0);
    let (lead, gap) = match layout.main_align {
        MainAlign::Start => (0.0, layout.spacing),
        MainAlign::Center => (free / 2.0, layout.spacing),
        MainAlign::End => (free, layout.spacing),
        MainAlign::SpaceBetween if count > 1 => (0.0, layout.spacing + free / (count - 1) as f32),
        MainAlign::SpaceBetween => (0.0, layout.spacing),
    };

    let mut cursor = pad_main_a + lead;
    let mut rects = Vec::with_capacity(count);
    for (main, cross) in mains.iter().zip(&crosses) {
        let cross_pos = match layout.cross_align {
            CrossAlign::Start => pad_cross_a,
            CrossAlign::Center => pad_cross_a + (inner_cross - cross) / 2.0,
            CrossAlign::End => pad_cross_a + inner_cross - cross,
        };
        let rect = if horizontal {
            Rect::new(cursor, cross_pos, *main, *cross)
        } else {
            Rect::new(cross_pos, cursor, *cross, *main)
        };
        rects.push(rect);
        cursor += main + gap;
    }

    let frame_size = if horizontal {
        Size::new(frame_main_out, frame_cross_out)
    } else {
        Size::new(frame_cross_out, frame_main_out)
    };
    Arranged { frame_size, rects }
}

/// The sizing that actually applies to `node` given its context (see the module notes).
pub fn effective_sizing(doc: &Document, node: &Node) -> Sizing {
    let parent_has_layout = node
        .parent
        .and_then(|p| doc.node(p))
        .is_some_and(|p| p.auto_layout.is_some());
    let can_hug = match &node.kind {
        NodeKind::Frame => node.auto_layout.is_some(),
        NodeKind::Text(_) | NodeKind::Button(_) => true,
        _ => false,
    };
    let resolve = |mode: SizeMode| match mode {
        SizeMode::Fill if !parent_has_layout => SizeMode::Fixed,
        SizeMode::Hug if !can_hug => SizeMode::Fixed,
        other => other,
    };
    Sizing {
        horizontal: resolve(node.sizing.horizontal),
        vertical: resolve(node.sizing.vertical),
    }
}

/// Where a hugging child's start edge ends up when its length changes from `old_len` to `new_len`.
fn hug_start(kind: AxisKind, start: f32, old_len: f32, new_len: f32) -> f32 {
    match kind {
        AxisKind::Max => start + old_len - new_len,
        AxisKind::Center => start + (old_len - new_len) / 2.0,
        _ => start,
    }
}

fn sane(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        fallback
    }
}

struct Cx<'a> {
    doc: &'a Document,
    measurer: Option<&'a dyn TextMeasurer>,
    /// Size each node wants on its own (stored size, or content size for hugging nodes).
    intrinsic: BTreeMap<NodeId, Size>,
    planned: BTreeMap<NodeId, Rect>,
}

impl<'a> Cx<'a> {
    fn new(doc: &'a Document, measurer: Option<&'a dyn TextMeasurer>) -> Self {
        Self {
            doc,
            measurer,
            intrinsic: BTreeMap::new(),
            planned: BTreeMap::new(),
        }
    }

    fn visible_children(&self, node: &Node) -> (Vec<NodeId>, Vec<ChildSpec>) {
        let doc = self.doc;
        let mut ids = Vec::new();
        let mut specs = Vec::new();
        for &child_id in &node.children {
            let Some(child) = doc.node(child_id) else {
                continue;
            };
            if !child.visible {
                continue;
            }
            ids.push(child_id);
            specs.push(ChildSpec {
                size: self
                    .intrinsic
                    .get(&child_id)
                    .copied()
                    .unwrap_or_else(|| child.rect.size()),
                sizing: effective_sizing(doc, child),
            });
        }
        (ids, specs)
    }

    /// Bottom-up pass: fills `intrinsic` for the whole subtree.
    fn measure(&mut self, id: NodeId) -> Size {
        if let Some(size) = self.intrinsic.get(&id) {
            return *size;
        }
        let doc = self.doc;
        let Some(node) = doc.node(id) else {
            return Size::default();
        };
        for &child in &node.children {
            self.measure(child);
        }
        let stored = node.rect.size();
        let eff = effective_sizing(doc, node);
        let hug_x = eff.horizontal == SizeMode::Hug;
        let hug_y = eff.vertical == SizeMode::Hug;

        let size = if let (NodeKind::Frame, Some(layout)) = (&node.kind, &node.auto_layout) {
            if hug_x || hug_y {
                let (_, specs) = self.visible_children(node);
                arrange(layout, (hug_x, hug_y), stored, &specs).frame_size
            } else {
                stored
            }
        } else if let NodeKind::Text(text) | NodeKind::Button(text) = &node.kind {
            match self.measurer {
                Some(measurer) if hug_x || hug_y => {
                    let max_width = if hug_x { None } else { Some(stored.w) };
                    let measured = measurer.measure(text, max_width);
                    Size::new(
                        if hug_x {
                            sane(measured.w, stored.w)
                        } else {
                            stored.w
                        },
                        if hug_y {
                            sane(measured.h, stored.h)
                        } else {
                            stored.h
                        },
                    )
                }
                _ => stored,
            }
        } else {
            stored
        };
        self.intrinsic.insert(id, size);
        size
    }

    /// Top-down pass: gives `id` the final `size` and positions its children.
    /// `ignore_hug` is set for a node the user just resized explicitly.
    fn place(&mut self, id: NodeId, size: Size, ignore_hug: bool) {
        let doc = self.doc;
        let Some(node) = doc.node(id) else {
            return;
        };
        let stored = node.rect;
        let base = self.planned.get(&id).copied().unwrap_or(stored);
        self.planned
            .insert(id, Rect::new(base.x, base.y, size.w, size.h));
        if node.children.is_empty() {
            return;
        }

        if let Some(layout) = &node.auto_layout {
            let eff = effective_sizing(doc, node);
            let hug = if ignore_hug {
                (false, false)
            } else {
                (
                    eff.horizontal == SizeMode::Hug,
                    eff.vertical == SizeMode::Hug,
                )
            };
            let (ids, specs) = self.visible_children(node);
            let arranged = arrange(layout, hug, size, &specs);
            for (child_id, rect) in ids.iter().zip(&arranged.rects) {
                self.planned.insert(*child_id, *rect);
                self.place(*child_id, rect.size(), false);
            }
        } else {
            for &child_id in &node.children {
                let Some(child) = doc.node(child_id) else {
                    continue;
                };
                let mut rect =
                    apply_constraints(child.rect, child.constraints, stored.size(), size);
                let eff = effective_sizing(doc, child);
                let wanted = self
                    .intrinsic
                    .get(&child_id)
                    .copied()
                    .unwrap_or_else(|| child.rect.size());
                if eff.horizontal == SizeMode::Hug {
                    rect.x = hug_start(
                        h_axis(child.constraints.horizontal),
                        rect.x,
                        rect.w,
                        wanted.w,
                    );
                    rect.w = wanted.w;
                }
                if eff.vertical == SizeMode::Hug {
                    rect.y =
                        hug_start(v_axis(child.constraints.vertical), rect.y, rect.h, wanted.h);
                    rect.h = wanted.h;
                }
                self.planned.insert(child_id, rect);
                self.place(child_id, rect.size(), false);
            }
        }
    }

    fn finish(self, exclude: Option<NodeId>) -> Vec<LayoutChange> {
        let doc = self.doc;
        self.planned
            .into_iter()
            .filter(|(id, _)| Some(*id) != exclude)
            .filter_map(|(id, rect)| {
                let node = doc.node(id)?;
                if node.rect.approx_eq(&rect) {
                    None
                } else {
                    Some(LayoutChange { id, rect })
                }
            })
            .collect()
    }
}

/// Rectangles that differ from the stored ones after laying out the screen `root` from scratch.
/// Idempotent: applying the result and calling again returns nothing (without a text measurer).
pub fn reflow(
    doc: &Document,
    root: NodeId,
    measurer: Option<&dyn TextMeasurer>,
) -> Vec<LayoutChange> {
    if doc.node(root).is_none() {
        return Vec::new();
    }
    let mut cx = Cx::new(doc, measurer);
    let size = cx.measure(root);
    cx.place(root, size, false);
    cx.finish(None)
}

/// Rectangle changes for the descendants of `id` when `id` is resized to `new_size`
/// (constraints and auto layout applied). `id`'s own rectangle is not included.
pub fn plan_resize(
    doc: &Document,
    id: NodeId,
    new_size: Size,
    measurer: Option<&dyn TextMeasurer>,
) -> Vec<LayoutChange> {
    if doc.node(id).is_none() {
        return Vec::new();
    }
    let mut cx = Cx::new(doc, measurer);
    cx.measure(id);
    cx.place(id, new_size, true);
    cx.finish(Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, PropChange};
    use crate::node::Padding;

    fn spec(w: f32, h: f32) -> ChildSpec {
        ChildSpec {
            size: Size::new(w, h),
            sizing: Sizing::FIXED,
        }
    }

    fn list(
        direction: Direction,
        spacing: f32,
        padding: f32,
        main_align: MainAlign,
        cross_align: CrossAlign,
    ) -> AutoLayout {
        AutoLayout {
            direction,
            spacing,
            padding: Padding::all(padding),
            main_align,
            cross_align,
        }
    }

    fn apply_changes(doc: &mut Document, changes: &[LayoutChange]) {
        for change in changes {
            doc.apply(&Command::Set {
                id: change.id,
                change: PropChange::Rect(change.rect),
            })
            .unwrap();
        }
    }

    #[test]
    fn constraints_follow_figma_rules() {
        // child at x=10, width 20 inside a parent that grows from 100 to 200
        let (old, new) = (100.0, 200.0);
        assert_eq!(
            resolve_axis(AxisKind::Min, 10.0, 20.0, old, new),
            (10.0, 20.0)
        );
        assert_eq!(
            resolve_axis(AxisKind::Max, 10.0, 20.0, old, new),
            (110.0, 20.0)
        );
        assert_eq!(
            resolve_axis(AxisKind::Center, 10.0, 20.0, old, new),
            (60.0, 20.0)
        );
        assert_eq!(
            resolve_axis(AxisKind::Stretch, 10.0, 20.0, old, new),
            (10.0, 120.0)
        );
        assert_eq!(
            resolve_axis(AxisKind::Scale, 10.0, 20.0, old, new),
            (20.0, 40.0)
        );
        // shrinking below the child never produces a negative length
        assert_eq!(
            resolve_axis(AxisKind::Stretch, 10.0, 20.0, 100.0, 5.0).1,
            0.0
        );
        // a zero-sized old parent cannot be scaled
        assert_eq!(
            resolve_axis(AxisKind::Scale, 3.0, 4.0, 0.0, 50.0),
            (3.0, 4.0)
        );
    }

    #[test]
    fn vertical_list_start_center_end_and_space_between() {
        let children = [spec(100.0, 50.0), spec(100.0, 50.0), spec(100.0, 50.0)];
        let frame = Size::new(220.0, 400.0);
        let ys = |align: MainAlign| -> Vec<f32> {
            arrange(
                &list(Direction::Vertical, 10.0, 10.0, align, CrossAlign::Start),
                (false, false),
                frame,
                &children,
            )
            .rects
            .iter()
            .map(|r| r.y)
            .collect()
        };
        assert_eq!(ys(MainAlign::Start), vec![10.0, 70.0, 130.0]);
        // used = 150 + 20, inner = 380, free = 210
        assert_eq!(ys(MainAlign::Center), vec![115.0, 175.0, 235.0]);
        assert_eq!(ys(MainAlign::End), vec![220.0, 280.0, 340.0]);
        assert_eq!(ys(MainAlign::SpaceBetween), vec![10.0, 175.0, 340.0]);
    }

    #[test]
    fn cross_axis_alignment() {
        let children = [spec(100.0, 50.0)];
        let xs = |align: CrossAlign| {
            arrange(
                &list(Direction::Vertical, 0.0, 10.0, MainAlign::Start, align),
                (false, false),
                Size::new(220.0, 400.0),
                &children,
            )
            .rects[0]
                .x
        };
        assert_eq!(xs(CrossAlign::Start), 10.0);
        assert_eq!(xs(CrossAlign::Center), 60.0);
        assert_eq!(xs(CrossAlign::End), 110.0);
    }

    #[test]
    fn horizontal_list_swaps_the_axes() {
        let arranged = arrange(
            &list(
                Direction::Horizontal,
                8.0,
                0.0,
                MainAlign::Start,
                CrossAlign::Center,
            ),
            (false, false),
            Size::new(300.0, 100.0),
            &[spec(40.0, 20.0), spec(60.0, 30.0)],
        );
        assert_eq!(arranged.rects[0], Rect::new(0.0, 40.0, 40.0, 20.0));
        assert_eq!(arranged.rects[1], Rect::new(48.0, 35.0, 60.0, 30.0));
    }

    #[test]
    fn fill_children_share_the_free_space_equally() {
        let fill = ChildSpec {
            size: Size::new(1.0, 1.0),
            sizing: Sizing::new(SizeMode::Fixed, SizeMode::Fill),
        };
        let arranged = arrange(
            &list(
                Direction::Vertical,
                10.0,
                0.0,
                MainAlign::Start,
                CrossAlign::Start,
            ),
            (false, false),
            Size::new(100.0, 330.0),
            &[spec(100.0, 100.0), fill, fill],
        );
        // free = 330 - 100 - 20 = 210 -> 105 each
        assert_eq!(arranged.rects[1], Rect::new(0.0, 110.0, 1.0, 105.0));
        assert_eq!(arranged.rects[2], Rect::new(0.0, 225.0, 1.0, 105.0));
    }

    #[test]
    fn cross_fill_stretches_to_the_inner_size() {
        let fill_width = ChildSpec {
            size: Size::new(5.0, 40.0),
            sizing: Sizing::new(SizeMode::Fill, SizeMode::Fixed),
        };
        let arranged = arrange(
            &list(
                Direction::Vertical,
                0.0,
                12.0,
                MainAlign::Start,
                CrossAlign::Start,
            ),
            (false, false),
            Size::new(200.0, 200.0),
            &[fill_width],
        );
        assert_eq!(arranged.rects[0], Rect::new(12.0, 12.0, 176.0, 40.0));
    }

    #[test]
    fn hugging_frames_shrink_to_content() {
        let arranged = arrange(
            &list(
                Direction::Vertical,
                10.0,
                10.0,
                MainAlign::Start,
                CrossAlign::Start,
            ),
            (true, true),
            Size::new(999.0, 999.0),
            &[spec(100.0, 50.0), spec(80.0, 30.0)],
        );
        assert_eq!(arranged.frame_size, Size::new(120.0, 110.0));

        // hugging one axis keeps the other
        let arranged = arrange(
            &list(
                Direction::Vertical,
                10.0,
                10.0,
                MainAlign::Start,
                CrossAlign::Start,
            ),
            (false, true),
            Size::new(300.0, 999.0),
            &[spec(100.0, 50.0), spec(80.0, 30.0)],
        );
        assert_eq!(arranged.frame_size, Size::new(300.0, 110.0));
    }

    #[test]
    fn fill_on_a_hugging_main_axis_behaves_like_fixed() {
        let fill = ChildSpec {
            size: Size::new(100.0, 40.0),
            sizing: Sizing::new(SizeMode::Fixed, SizeMode::Fill),
        };
        let arranged = arrange(
            &list(
                Direction::Vertical,
                0.0,
                0.0,
                MainAlign::Start,
                CrossAlign::Start,
            ),
            (false, true),
            Size::new(100.0, 0.0),
            &[fill, fill],
        );
        assert_eq!(arranged.frame_size.h, 80.0);
        assert_eq!(arranged.rects[1].h, 40.0);
    }

    #[test]
    fn empty_frames_hug_to_their_padding() {
        let arranged = arrange(
            &list(
                Direction::Horizontal,
                8.0,
                5.0,
                MainAlign::Start,
                CrossAlign::Start,
            ),
            (true, true),
            Size::new(50.0, 50.0),
            &[],
        );
        assert_eq!(arranged.frame_size, Size::new(10.0, 10.0));
    }

    fn doc_with_list() -> (Document, NodeId, NodeId, NodeId) {
        let mut doc = Document::new("t");
        let root = doc
            .add_node(
                None,
                None,
                Node::frame("Root", Rect::new(0.0, 0.0, 200.0, 400.0)).with_auto_layout(list(
                    Direction::Vertical,
                    10.0,
                    10.0,
                    MainAlign::Start,
                    CrossAlign::Start,
                )),
            )
            .unwrap();
        let a = doc
            .add_node(
                Some(root),
                None,
                Node::rectangle("A", Rect::new(0.0, 0.0, 100.0, 50.0)),
            )
            .unwrap();
        let b = doc
            .add_node(
                Some(root),
                None,
                Node::rectangle("B", Rect::new(0.0, 0.0, 100.0, 50.0)),
            )
            .unwrap();
        (doc, root, a, b)
    }

    #[test]
    fn reflow_positions_children_and_is_idempotent() {
        let (mut doc, root, a, b) = doc_with_list();
        let changes = reflow(&doc, root, None);
        apply_changes(&mut doc, &changes);
        assert_eq!(
            doc.node(a).unwrap().rect,
            Rect::new(10.0, 10.0, 100.0, 50.0)
        );
        assert_eq!(
            doc.node(b).unwrap().rect,
            Rect::new(10.0, 70.0, 100.0, 50.0)
        );
        assert!(reflow(&doc, root, None).is_empty());
    }

    #[test]
    fn hidden_children_take_no_space() {
        let (mut doc, root, a, b) = doc_with_list();
        doc.apply(&Command::Set {
            id: a,
            change: PropChange::Visible(false),
        })
        .unwrap();
        let changes = reflow(&doc, root, None);
        apply_changes(&mut doc, &changes);
        assert_eq!(doc.node(b).unwrap().rect.y, 10.0);
        // the hidden child keeps its old rectangle
        assert_eq!(doc.node(a).unwrap().rect, Rect::new(0.0, 0.0, 100.0, 50.0));
    }

    #[test]
    fn plan_resize_applies_constraints_recursively() {
        let mut doc = Document::new("t");
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 100.0, 100.0)),
            )
            .unwrap();
        let panel = doc
            .add_node(
                Some(screen),
                None,
                Node::frame("Panel", Rect::new(10.0, 10.0, 80.0, 80.0)).with_constraints(
                    Constraints::new(HConstraint::LeftRight, VConstraint::TopBottom),
                ),
            )
            .unwrap();
        let badge = doc
            .add_node(
                Some(panel),
                None,
                Node::rectangle("Badge", Rect::new(60.0, 60.0, 20.0, 20.0))
                    .with_constraints(Constraints::new(HConstraint::Right, VConstraint::Bottom)),
            )
            .unwrap();

        let changes = plan_resize(&doc, screen, Size::new(200.0, 300.0), None);
        let find = |id: NodeId| changes.iter().find(|c| c.id == id).map(|c| c.rect);
        assert_eq!(find(panel), Some(Rect::new(10.0, 10.0, 180.0, 280.0)));
        // badge keeps its 0-px gap to the panel's right and bottom edge
        assert_eq!(find(badge), Some(Rect::new(160.0, 260.0, 20.0, 20.0)));
        assert!(
            find(screen).is_none(),
            "the resized node itself is not part of the plan"
        );
    }

    struct FixedMeasure(Size);

    impl TextMeasurer for FixedMeasure {
        fn measure(&self, _text: &TextData, _max_width: Option<f32>) -> Size {
            self.0
        }
    }

    #[test]
    fn hugging_text_uses_the_measurer_and_keeps_its_anchor() {
        use crate::color::Rgba;
        let mut doc = Document::new("t");
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 200.0, 200.0)),
            )
            .unwrap();
        let hugging = Sizing::new(SizeMode::Hug, SizeMode::Hug);
        let make = |name: &str, x: f32, horizontal: HConstraint| {
            Node::text(
                name,
                Rect::new(x, 0.0, 10.0, 10.0),
                TextData::new("hello", 12.0, Rgba::BLACK),
            )
            .with_sizing(hugging)
            .with_constraints(Constraints::new(horizontal, VConstraint::Top))
        };
        let left = doc
            .add_node(Some(screen), None, make("L", 5.0, HConstraint::Left))
            .unwrap();
        let right = doc
            .add_node(Some(screen), None, make("R", 100.0, HConstraint::Right))
            .unwrap();
        let centre = doc
            .add_node(Some(screen), None, make("C", 95.0, HConstraint::Center))
            .unwrap();

        let measurer = FixedMeasure(Size::new(60.0, 20.0));
        let changes = reflow(&doc, screen, Some(&measurer));
        let find = |id: NodeId| changes.iter().find(|c| c.id == id).unwrap().rect;
        assert_eq!(find(left), Rect::new(5.0, 0.0, 60.0, 20.0));
        assert_eq!(find(right), Rect::new(50.0, 0.0, 60.0, 20.0)); // right edge stays at 110
        assert_eq!(find(centre), Rect::new(70.0, 0.0, 60.0, 20.0)); // centre stays at 100

        // without a measurer nothing changes
        assert!(reflow(&doc, screen, None).is_empty());
    }

    #[test]
    fn hugging_auto_layout_frames_grow_with_their_children() {
        let mut doc = Document::new("t");
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 300.0, 300.0)),
            )
            .unwrap();
        let card = doc
            .add_node(
                Some(screen),
                None,
                Node::frame("Card", Rect::new(20.0, 20.0, 1.0, 1.0))
                    .with_sizing(Sizing::new(SizeMode::Hug, SizeMode::Hug))
                    .with_auto_layout(list(
                        Direction::Vertical,
                        4.0,
                        8.0,
                        MainAlign::Start,
                        CrossAlign::Start,
                    )),
            )
            .unwrap();
        doc.add_node(
            Some(card),
            None,
            Node::rectangle("A", Rect::new(0.0, 0.0, 50.0, 20.0)),
        )
        .unwrap();
        doc.add_node(
            Some(card),
            None,
            Node::rectangle("B", Rect::new(0.0, 0.0, 70.0, 30.0)),
        )
        .unwrap();

        let changes = reflow(&doc, screen, None);
        apply_changes(&mut doc, &changes);
        assert_eq!(
            doc.node(card).unwrap().rect,
            Rect::new(20.0, 20.0, 86.0, 70.0)
        );
        assert!(reflow(&doc, screen, None).is_empty());
    }
}

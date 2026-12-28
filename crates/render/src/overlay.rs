// Rust 2021 | crates/render/src/overlay.rs | selection outlines, resize handles and marquee as a screen-space display list | all targets
//! Coordinates in the returned list are device pixels (draw it with `Camera::IDENTITY`). Sizes are
//! given in logical points and multiplied by the device pixel ratio `dpr`. All style values are
//! uncalibrated until tried on a phone.
use pocketframe_core::document::Document;
use pocketframe_core::geometry::Rect;
use pocketframe_core::node::NodeId;
use pocketframe_core::style::StrokeAlign;

use crate::camera::Camera;
use crate::display::{Color, DisplayItem, DisplayList, Paint, Shape};
use crate::geom::{Point, RectExt};
use crate::scene::world_rect;
use crate::selection::{handle_point, visible_handles, Selection};

/// Accent colour of selection outlines, handles and the marquee (#0D99FF).
pub const SELECTION_COLOR: Color = Color::new(13.0 / 255.0, 153.0 / 255.0, 1.0, 1.0);
pub const HANDLE_FILL: Color = Color::WHITE;
pub const OUTLINE_WIDTH_PT: f32 = 1.5;
/// Visual size of a resize handle.
pub const HANDLE_SIZE_PT: f32 = 12.0;
/// How far from a handle's centre a finger still grabs it; larger than the handle on purpose.
pub const HANDLE_TOUCH_RADIUS_PT: f32 = 22.0;
const HANDLE_CORNER_RADIUS_PT: f32 = 3.0;
const MARQUEE_FILL_ALPHA: f32 = 0.10;
const MARQUEE_OUTLINE_WIDTH_PT: f32 = 1.0;

/// On-screen bounds of the selection (device pixels).
pub fn selection_bounds_screen(
    doc: &Document,
    selection: &Selection,
    camera: &Camera,
) -> Option<Rect> {
    selection
        .bounds(doc)
        .map(|b| camera.world_rect_to_screen(&b))
}

/// Outlines of the selected nodes, the combined box with handles (only for editable selections) and,
/// while dragging on the canvas, the marquee (given in world units).
pub fn selection_overlay(
    doc: &Document,
    selection: &Selection,
    camera: &Camera,
    dpr: f32,
    marquee: Option<Rect>,
) -> DisplayList {
    let dpr = if dpr.is_finite() && dpr > 0.0 {
        dpr
    } else {
        1.0
    };
    let mut list = DisplayList::new();
    let outline_width = OUTLINE_WIDTH_PT * dpr;

    let mut visible: Vec<NodeId> = Vec::new();
    for &id in selection.ids() {
        let Some(node) = doc.node(id) else { continue };
        let Some(world) = world_rect(doc, id) else {
            continue;
        };
        if !node.visible || !world.is_finite() {
            continue;
        }
        visible.push(id);
        list.push(DisplayItem::Stroke {
            node: id,
            shape: Shape::rect(camera.world_rect_to_screen(&world)),
            width: outline_width,
            align: StrokeAlign::Center,
            color: SELECTION_COLOR,
        });
    }

    if let Some(bounds) =
        selection_bounds_screen(doc, &Selection::from_ids(visible.iter().copied()), camera)
    {
        if visible.len() > 1 {
            list.push(DisplayItem::Stroke {
                node: NodeId::UNASSIGNED,
                shape: Shape::rect(bounds),
                width: outline_width,
                align: StrokeAlign::Center,
                color: SELECTION_COLOR,
            });
        }
        if selection.is_editable(doc) {
            push_handles(&mut list, &bounds, dpr);
        }
    }

    if let Some(world) = marquee.filter(|m| m.is_finite()) {
        let screen = camera.world_rect_to_screen(&world);
        list.push(DisplayItem::Fill {
            node: NodeId::UNASSIGNED,
            shape: Shape::rect(screen),
            paint: Paint::Solid(SELECTION_COLOR.with_opacity(MARQUEE_FILL_ALPHA)),
        });
        list.push(DisplayItem::Stroke {
            node: NodeId::UNASSIGNED,
            shape: Shape::rect(screen),
            width: MARQUEE_OUTLINE_WIDTH_PT * dpr,
            align: StrokeAlign::Inside,
            color: SELECTION_COLOR,
        });
    }
    list
}

fn push_handles(list: &mut DisplayList, bounds: &Rect, dpr: f32) {
    let size = HANDLE_SIZE_PT * dpr;
    for handle in visible_handles(bounds, size) {
        let center: Point = handle_point(bounds, handle);
        let square = Rect::new(center.x - size / 2.0, center.y - size / 2.0, size, size);
        let shape = Shape::Rect {
            rect: square,
            radius: HANDLE_CORNER_RADIUS_PT * dpr,
        };
        list.push(DisplayItem::Fill {
            node: NodeId::UNASSIGNED,
            shape,
            paint: Paint::Solid(HANDLE_FILL),
        });
        list.push(DisplayItem::Stroke {
            node: NodeId::UNASSIGNED,
            shape,
            width: OUTLINE_WIDTH_PT * dpr,
            align: StrokeAlign::Center,
            color: SELECTION_COLOR,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pocketframe_core::command::{Command, PropChange};
    use pocketframe_core::sample::sample_document;

    fn find(doc: &Document, name: &str) -> NodeId {
        doc.preorder()
            .into_iter()
            .find(|id| doc.node(*id).is_some_and(|n| n.name == name))
            .unwrap()
    }

    fn count(list: &DisplayList) -> (usize, usize) {
        let fills = list
            .items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Fill { .. }))
            .count();
        let strokes = list
            .items
            .iter()
            .filter(|i| matches!(i, DisplayItem::Stroke { .. }))
            .count();
        (fills, strokes)
    }

    #[test]
    fn single_selection_has_an_outline_and_eight_handles() {
        let doc = sample_document().unwrap();
        let card = find(&doc, "Card");
        let camera = Camera::new(470.0, 0.0, 1.0);
        let list = selection_overlay(&doc, &Selection::from_ids([card]), &camera, 2.0, None);
        assert_eq!(count(&list), (8, 1 + 8));
        match &list.items[0] {
            DisplayItem::Stroke { shape, width, .. } => {
                assert_eq!(shape.bounds(), Rect::new(35.0, 200.0, 320.0, 180.0));
                assert_eq!(*width, 3.0, "1.5pt at 2x");
            }
            other => panic!("{other:?}"),
        }
        assert!(list.clips_balanced());
    }

    #[test]
    fn multi_selection_adds_a_combined_box_and_locked_ones_lose_their_handles() {
        let mut doc = sample_document().unwrap();
        let card = find(&doc, "Card");
        let top_bar = find(&doc, "TopBar");
        let camera = Camera::IDENTITY;
        let both = Selection::from_ids([card, top_bar]);
        let list = selection_overlay(&doc, &both, &camera, 1.0, None);
        assert_eq!(count(&list), (8, 2 + 1 + 8));
        doc.apply(&Command::Set {
            id: card,
            change: PropChange::Locked(true),
        })
        .unwrap();
        let locked = selection_overlay(&doc, &both, &camera, 1.0, None);
        assert_eq!(count(&locked), (0, 3), "outlines only");
    }

    #[test]
    fn tiny_selections_show_corner_handles_only() {
        let doc = sample_document().unwrap();
        let add_button = find(&doc, "AddButton");
        let camera = Camera::new(470.0, 0.0, 0.1);
        let list = selection_overlay(&doc, &Selection::from_ids([add_button]), &camera, 1.0, None);
        assert_eq!(count(&list).0, 4);
    }

    #[test]
    fn marquee_and_invalid_inputs() {
        let doc = sample_document().unwrap();
        let camera = Camera::new(100.0, 100.0, 2.0);
        let list = selection_overlay(
            &doc,
            &Selection::new(),
            &camera,
            1.0,
            Some(Rect::new(110.0, 120.0, 50.0, 40.0)),
        );
        assert_eq!(count(&list), (1, 1));
        match &list.items[0] {
            DisplayItem::Fill {
                shape,
                paint: Paint::Solid(c),
                ..
            } => {
                assert_eq!(shape.bounds(), Rect::new(20.0, 40.0, 100.0, 80.0));
                assert!((c.a - MARQUEE_FILL_ALPHA).abs() < 1e-6);
            }
            other => panic!("{other:?}"),
        }
        let bad = selection_overlay(
            &doc,
            &Selection::from_ids([NodeId(12_345)]),
            &camera,
            f32::NAN,
            Some(Rect::new(f32::NAN, 0.0, 1.0, 1.0)),
        );
        assert!(bad.items.is_empty());
        let hidden_sel = Selection::from_ids([find(&doc, "Card")]);
        assert!(
            !selection_overlay(&doc, &hidden_sel, &camera, f32::NAN, None)
                .items
                .is_empty()
        );
    }
}

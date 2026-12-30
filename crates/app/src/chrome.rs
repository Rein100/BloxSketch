// Rust 2021 | crates/app/src/chrome.rs | turns the selection overlay into rectangles the UI toolkit draws | all targets
//! The selection outlines, handles and marquee are drawn by Slint on top of the canvas picture, not
//! rasterized into it. That way selecting something does not redraw the screens. The geometry still
//! comes from `pocketframe_render::overlay`, so what is drawn is what hit-testing uses.
use pocketframe_core::style::StrokeAlign;
use pocketframe_render::display::{Paint, Shape};
use pocketframe_render::{Color, DisplayItem, DisplayList, RectExt};

/// The most rectangles handed to the UI. With more (a very large multi-selection) some outlines are
/// left out; the combined box, the handles and the marquee are always kept.
pub const MAX_OVERLAY_BOXES: usize = 1000;
/// The items `selection_overlay` puts last: combined box, 8 handles (fill and edge), marquee (2).
const KEPT_TAIL: usize = 19;

/// One rectangle in logical pixels inside the canvas, border drawn inside its edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayBox {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub border: f32,
    /// Straight-alpha RGBA.
    pub border_color: [u8; 4],
    pub fill: [u8; 4],
}

fn rgba8(color: Color) -> [u8; 4] {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [byte(color.r), byte(color.g), byte(color.b), byte(color.a)]
}

/// `item` (device pixels) as a box in logical pixels; `None` for anything that is not a rectangle.
fn overlay_box(item: &DisplayItem, dpr: f32) -> Option<OverlayBox> {
    let (rect, radius, border, border_color, fill) = match item {
        DisplayItem::Stroke {
            shape: Shape::Rect { rect, radius },
            width,
            align,
            color,
            ..
        } => {
            let grow = match align {
                StrokeAlign::Inside => 0.0,
                StrokeAlign::Center => width / 2.0,
                StrokeAlign::Outside => *width,
            };
            let radius = if *radius > 0.0 { radius + grow } else { 0.0 };
            (rect.inflate(grow), radius, *width, rgba8(*color), [0; 4])
        }
        DisplayItem::Fill {
            shape: Shape::Rect { rect, radius },
            paint: Paint::Solid(color),
            ..
        } => (*rect, *radius, 0.0, [0; 4], rgba8(*color)),
        _ => return None,
    };
    rect.is_finite().then(|| OverlayBox {
        left: rect.x / dpr,
        top: rect.y / dpr,
        width: rect.w / dpr,
        height: rect.h / dpr,
        radius: radius / dpr,
        border: border / dpr,
        border_color,
        fill,
    })
}

/// The overlay list (device pixels) as UI rectangles, back to front.
pub fn overlay_boxes(list: &DisplayList, dpr: f32) -> Vec<OverlayBox> {
    let dpr = if dpr.is_finite() && dpr > 0.0 {
        dpr
    } else {
        1.0
    };
    let count = list.items.len();
    list.items
        .iter()
        .enumerate()
        .filter(|(index, _)| {
            count <= MAX_OVERLAY_BOXES
                || *index < MAX_OVERLAY_BOXES - KEPT_TAIL
                || *index >= count - KEPT_TAIL
        })
        .filter_map(|(_, item)| overlay_box(item, dpr))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pocketframe_core::sample::sample_document;
    use pocketframe_render::overlay::selection_overlay;
    use pocketframe_render::{Camera, Selection};

    #[test]
    fn one_selected_node_gives_an_outline_and_eight_handles_in_logical_pixels() {
        let document = sample_document().unwrap();
        let screen = document.roots()[0];
        let selection = Selection::from_ids([screen]);
        let camera = Camera {
            x: 0.0,
            y: 0.0,
            zoom: 3.0,
        };
        let list = selection_overlay(&document, &selection, &camera, 3.0, None);
        let boxes = overlay_boxes(&list, 3.0);
        assert_eq!(boxes.len(), 1 + 8 * 2);
        let outline = boxes[0];
        // 390 x 844 at zoom 3 and dpr 3 is 390 x 844 logical; a 1.5 pt centred stroke grows it
        // by half its width on each side.
        assert!((outline.width - 391.5).abs() < 1e-3, "{outline:?}");
        assert!((outline.height - 845.5).abs() < 1e-3, "{outline:?}");
        assert!((outline.left + 0.75).abs() < 1e-3);
        assert!((outline.border - 1.5).abs() < 1e-3);
        assert_eq!(outline.border_color, [13, 153, 255, 255]);
        assert_eq!(outline.fill, [0; 4]);
        let handle = boxes[1];
        assert!((handle.width - 12.0).abs() < 1e-3, "{handle:?}");
        assert_eq!(handle.fill, [255; 4]);
    }

    #[test]
    fn nothing_selected_gives_nothing_and_a_huge_selection_keeps_the_handles() {
        let document = sample_document().unwrap();
        let camera = Camera::IDENTITY;
        let empty = selection_overlay(&document, &Selection::new(), &camera, 1.0, None);
        assert!(overlay_boxes(&empty, 1.0).is_empty());

        let one = Selection::from_ids([document.roots()[0]]);
        let mut list = selection_overlay(&document, &one, &camera, 1.0, None);
        let outline = list.items[0].clone();
        let many = vec![outline; MAX_OVERLAY_BOXES * 3];
        list.items.splice(0..1, many);
        let boxes = overlay_boxes(&list, f32::NAN);
        assert_eq!(boxes.len(), MAX_OVERLAY_BOXES);
        assert_eq!(boxes.iter().filter(|b| b.fill == [255; 4]).count(), 8);
    }
}

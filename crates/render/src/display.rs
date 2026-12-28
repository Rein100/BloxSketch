// Rust 2021 | crates/render/src/display.rs | backend-independent display list | all targets
//! What to draw, back to front. The scene builder produces it in world space, the overlay builder in
//! screen space; the CPU rasterizer consumes it today and a GPU backend (wgpu/vello) can consume the
//! same list later. Colours are straight (not premultiplied) sRGB with the node opacity already folded
//! into alpha.
use pocketframe_core::color::Rgba;
use pocketframe_core::geometry::Rect;
use pocketframe_core::node::NodeId;
use pocketframe_core::style::StrokeAlign;

use crate::geom::{Point, RectExt};
use crate::sdf::{sd_ellipse, sd_round_rect};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Color = Color::new(0.0, 0.0, 0.0, 0.0);
    pub const WHITE: Color = Color::new(1.0, 1.0, 1.0, 1.0);

    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Color {
        Color { r, g, b, a }
    }

    pub fn from_rgba(color: Rgba) -> Color {
        Color::new(
            f32::from(color.r) / 255.0,
            f32::from(color.g) / 255.0,
            f32::from(color.b) / 255.0,
            f32::from(color.a) / 255.0,
        )
    }

    /// Multiplies alpha by `opacity` (clamped to 0..=1; NaN counts as opaque).
    pub fn with_opacity(self, opacity: f32) -> Color {
        let opacity = if opacity.is_nan() {
            1.0
        } else {
            opacity.clamp(0.0, 1.0)
        };
        Color {
            a: self.a * opacity,
            ..self
        }
    }

    pub fn premultiplied(self) -> [f32; 4] {
        [self.r * self.a, self.g * self.a, self.b * self.a, self.a]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorStop {
    pub pos: f32,
    pub color: Color,
}

/// Colour as a function of the projection onto the `start`..`end` line, clamped outside of it.
#[derive(Debug, Clone, PartialEq)]
pub struct LinearGradient {
    pub start: Point,
    pub end: Point,
    pub stops: Vec<ColorStop>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Paint {
    Solid(Color),
    Linear(LinearGradient),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// `radius` 0 is a sharp rectangle; it is clamped to half of the shorter side when drawn.
    Rect {
        rect: Rect,
        radius: f32,
    },
    Ellipse {
        rect: Rect,
    },
}

impl Shape {
    pub fn rect(rect: Rect) -> Shape {
        Shape::Rect { rect, radius: 0.0 }
    }

    pub fn bounds(&self) -> Rect {
        match *self {
            Shape::Rect { rect, .. } | Shape::Ellipse { rect } => rect,
        }
    }

    pub fn is_sharp_rect(&self) -> bool {
        matches!(*self, Shape::Rect { radius, .. } if radius <= 0.0)
    }

    /// Signed distance from `point` to the outline (negative inside).
    pub fn signed_distance(&self, point: Point) -> f32 {
        match *self {
            Shape::Rect { rect, radius } => sd_round_rect(point, &rect, radius),
            Shape::Ellipse { rect } => sd_ellipse(point, &rect),
        }
    }

    /// True when `point` lies within `grow` of the shape (`grow` 0 is an exact test; edges count as inside).
    pub fn contains(&self, point: Point, grow: f32) -> bool {
        self.signed_distance(point) <= grow
    }

    /// The outline moved outwards by `distance` (inwards when negative). A sharp rectangle grows round
    /// corners of that radius, which is the round line join Roblox applies to strokes by default.
    pub fn inflated(&self, distance: f32) -> Shape {
        match *self {
            Shape::Rect { rect, radius } => {
                let base = radius
                    .max(0.0)
                    .min((rect.w * 0.5).min(rect.h * 0.5).max(0.0));
                Shape::Rect {
                    rect: rect.inflate(distance),
                    radius: (base + distance).max(0.0),
                }
            }
            Shape::Ellipse { rect } => Shape::Ellipse {
                rect: rect.inflate(distance),
            },
        }
    }

    /// Scales positions and lengths by `zoom` and moves the origin; used for world -> screen.
    pub fn transformed(&self, origin: Point, zoom: f32) -> Shape {
        let map = |r: Rect| {
            Rect::new(
                (r.x - origin.x) * zoom,
                (r.y - origin.y) * zoom,
                r.w * zoom,
                r.h * zoom,
            )
        };
        match *self {
            Shape::Rect { rect, radius } => Shape::Rect {
                rect: map(rect),
                radius: radius * zoom,
            },
            Shape::Ellipse { rect } => Shape::Ellipse { rect: map(rect) },
        }
    }
}

/// Index of a face inside a `FontBook`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FaceId(pub u32);

/// One glyph ready to draw. `x`/`y` is the baseline origin in the list's coordinate space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphInstance {
    pub face: FaceId,
    pub glyph: u16,
    pub x: f32,
    pub y: f32,
    /// Font size in the list's units (design pixels in a scene list).
    pub size: f32,
    /// Horizontal shift per unit of height above the baseline (synthetic italic); 0 for real faces.
    pub shear: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImageItem {
    pub node: NodeId,
    pub asset: String,
    /// The node's own outline: the image is masked by it (rounded corners clip the picture).
    pub shape: Shape,
    /// Where the picture is placed (smaller than `shape` for `Fit`).
    pub dest: Rect,
    /// Visible part of the picture in 0..1 texture coordinates (`Crop` shows a centred sub-rectangle).
    pub src: Rect,
    pub tint: Option<Color>,
    pub opacity: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DisplayItem {
    Fill {
        node: NodeId,
        shape: Shape,
        paint: Paint,
    },
    Stroke {
        node: NodeId,
        shape: Shape,
        width: f32,
        align: StrokeAlign,
        color: Color,
    },
    Image(ImageItem),
    Text {
        node: NodeId,
        color: Color,
        glyphs: Vec<GlyphInstance>,
    },
    /// Everything until the matching `PopClip` is masked by `shape`.
    PushClip {
        shape: Shape,
    },
    PopClip,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DisplayList {
    pub items: Vec<DisplayItem>,
    /// Things the user should know about the picture (missing assets, substituted fonts, ...).
    pub warnings: Vec<String>,
}

impl DisplayList {
    pub fn new() -> DisplayList {
        DisplayList::default()
    }

    pub fn push(&mut self, item: DisplayItem) {
        self.items.push(item);
    }

    pub fn warn(&mut self, message: String) {
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }

    /// Removes `PushClip`/`PopClip` pairs that enclose nothing (clipping frames without visible content).
    pub fn remove_empty_clips(&mut self) {
        let mut out: Vec<DisplayItem> = Vec::with_capacity(self.items.len());
        for item in self.items.drain(..) {
            if matches!(item, DisplayItem::PopClip)
                && matches!(out.last(), Some(DisplayItem::PushClip { .. }))
            {
                out.pop();
            } else {
                out.push(item);
            }
        }
        self.items = out;
    }

    /// True when every `PushClip` has a `PopClip` and no pop comes first.
    pub fn clips_balanced(&self) -> bool {
        let mut depth = 0_usize;
        for item in &self.items {
            match item {
                DisplayItem::PushClip { .. } => depth += 1,
                DisplayItem::PopClip => {
                    if depth == 0 {
                        return false;
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        depth == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_conversion_and_opacity() {
        let c = Color::from_rgba(Rgba::rgba(255, 0, 51, 128));
        assert!((c.r - 1.0).abs() < 1e-6 && (c.b - 0.2).abs() < 1e-6);
        assert!((c.a - 128.0 / 255.0).abs() < 1e-6);
        assert!((c.with_opacity(0.5).a - 64.0 / 255.0).abs() < 1e-6);
        assert_eq!(c.with_opacity(f32::NAN).a, c.a);
        assert_eq!(c.with_opacity(7.0).a, c.a);
        assert_eq!(c.with_opacity(-1.0).a, 0.0);
        let p = Color::new(1.0, 0.5, 0.0, 0.5).premultiplied();
        assert_eq!(p, [0.5, 0.25, 0.0, 0.5]);
    }

    #[test]
    fn contains_uses_the_shape_and_the_tolerance() {
        let rr = Shape::Rect {
            rect: Rect::new(0.0, 0.0, 100.0, 100.0),
            radius: 30.0,
        };
        assert!(rr.contains(Point::new(50.0, 50.0), 0.0));
        assert!(
            !rr.contains(Point::new(2.0, 2.0), 0.0),
            "rounded corner is empty"
        );
        assert!(
            rr.contains(Point::new(2.0, 2.0), 12.0),
            "tolerance reaches into the corner"
        );
        assert!(
            rr.contains(Point::new(100.0, 50.0), 0.0),
            "edges are inside"
        );
        let circle = Shape::Ellipse {
            rect: Rect::new(0.0, 0.0, 100.0, 100.0),
        };
        assert!(!circle.contains(Point::new(5.0, 5.0), 0.0));
        assert!(circle.contains(Point::new(5.0, 5.0), 25.0));
    }

    #[test]
    fn inflate_offsets_the_outline() {
        let sharp = Shape::rect(Rect::new(10.0, 10.0, 80.0, 40.0));
        match sharp.inflated(4.0) {
            Shape::Rect { rect, radius } => {
                assert_eq!(rect, Rect::new(6.0, 6.0, 88.0, 48.0));
                assert_eq!(radius, 4.0);
            }
            other => panic!("{other:?}"),
        }
        match sharp.inflated(-100.0) {
            Shape::Rect { rect, radius } => {
                assert_eq!((rect.w, rect.h, radius), (0.0, 0.0, 0.0));
            }
            other => panic!("{other:?}"),
        }
        let rounded = Shape::Rect {
            rect: Rect::new(0.0, 0.0, 100.0, 100.0),
            radius: 20.0,
        };
        match rounded.inflated(-5.0) {
            Shape::Rect { radius, .. } => assert_eq!(radius, 15.0),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn transform_scales_lengths_too() {
        let shape = Shape::Rect {
            rect: Rect::new(110.0, 220.0, 30.0, 40.0),
            radius: 5.0,
        };
        match shape.transformed(Point::new(100.0, 200.0), 2.0) {
            Shape::Rect { rect, radius } => {
                assert_eq!(rect, Rect::new(20.0, 40.0, 60.0, 80.0));
                assert_eq!(radius, 10.0);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn empty_clip_pairs_are_removed_and_balance_is_checked() {
        let clip = Shape::rect(Rect::new(0.0, 0.0, 1.0, 1.0));
        let fill = DisplayItem::Fill {
            node: NodeId(1),
            shape: clip,
            paint: Paint::Solid(Color::WHITE),
        };
        let mut list = DisplayList::new();
        list.push(DisplayItem::PushClip { shape: clip });
        list.push(DisplayItem::PushClip { shape: clip });
        list.push(DisplayItem::PopClip);
        list.push(DisplayItem::PopClip);
        list.push(DisplayItem::PushClip { shape: clip });
        list.push(fill.clone());
        list.push(DisplayItem::PopClip);
        assert!(list.clips_balanced());
        list.remove_empty_clips();
        assert_eq!(list.items.len(), 3);
        assert!(list.clips_balanced());
        let mut broken = DisplayList::new();
        broken.push(DisplayItem::PopClip);
        assert!(!broken.clips_balanced());
    }
}

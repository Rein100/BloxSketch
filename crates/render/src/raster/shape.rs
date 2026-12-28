// Rust 2021 | crates/render/src/raster/shape.rs | per-pixel coverage of shapes and gradient evaluation | all targets
//! Coverage is the fraction (0..=1) of the 1x1 pixel `[x, x+1] x [y, y+1]` covered by a shape:
//! exact for sharp rectangles, a signed-distance estimate for rounded rectangles and ellipses (exact
//! along straight edges, within about one percent at curves) and a sample grid for shapes smaller
//! than `SMALL_SHAPE_PX`, where a single distance sample would over-estimate (8x8 samples: steps of 1/64).
use pocketframe_core::style::StrokeAlign;

use crate::display::{LinearGradient, Shape};
use crate::geom::{Point, RectExt};
use crate::sdf::coverage_from_distance;
use pocketframe_core::geometry::Rect;

/// Shapes whose shorter side is below this many device pixels are sampled on a grid.
pub const SMALL_SHAPE_PX: f32 = 2.0;
const GRID: usize = 8;

/// Length of the overlap of `[lo, lo + 1]` with `[a, b]`.
fn overlap(lo: f32, a: f32, b: f32) -> f32 {
    ((lo + 1.0).min(b) - lo.max(a)).clamp(0.0, 1.0)
}

pub fn rect_coverage(rect: &Rect, px: i32, py: i32) -> f32 {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return 0.0;
    }
    overlap(px as f32, rect.x, rect.right()) * overlap(py as f32, rect.y, rect.bottom())
}

pub fn shape_coverage(shape: &Shape, px: i32, py: i32) -> f32 {
    let rect = shape.bounds();
    if !(rect.w > 0.0 && rect.h > 0.0) {
        return 0.0;
    }
    if shape.is_sharp_rect() {
        return rect_coverage(&rect, px, py);
    }
    let (x, y) = (px as f32, py as f32);
    if rect.w.min(rect.h) < SMALL_SHAPE_PX {
        let mut inside = 0;
        for j in 0..GRID {
            for i in 0..GRID {
                let sample = Point::new(
                    x + (i as f32 + 0.5) / GRID as f32,
                    y + (j as f32 + 0.5) / GRID as f32,
                );
                if shape.signed_distance(sample) <= 0.0 {
                    inside += 1;
                }
            }
        }
        return inside as f32 / (GRID * GRID) as f32;
    }
    coverage_from_distance(shape.signed_distance(Point::new(x + 0.5, y + 0.5)))
}

/// `(outer, inner)`: the stroke is the part of `outer` that is not in `inner`.
pub fn stroke_bands(shape: &Shape, width: f32, align: StrokeAlign) -> (Shape, Shape) {
    match align {
        StrokeAlign::Inside => (*shape, shape.inflated(-width)),
        StrokeAlign::Center => (shape.inflated(width / 2.0), shape.inflated(-width / 2.0)),
        StrokeAlign::Outside => (shape.inflated(width), *shape),
    }
}

/// Part of the shape that is fully covered with a one pixel safety margin, used to skip the interior
/// of large stroked frames. `None` when the shape is too small to have one.
pub fn opaque_core(shape: &Shape) -> Option<Rect> {
    let core = match *shape {
        Shape::Rect { rect, radius } => {
            let r = radius.max(0.0).min((rect.w.min(rect.h) / 2.0).max(0.0));
            rect.inflate(-(r + 1.0))
        }
        Shape::Ellipse { rect } => {
            let (a, b) = (rect.w / 2.0, rect.h / 2.0);
            let c = rect.center();
            let (ha, hb) = (
                a / std::f32::consts::SQRT_2 - 1.0,
                b / std::f32::consts::SQRT_2 - 1.0,
            );
            Rect::new(c.x - ha, c.y - hb, (2.0 * ha).max(0.0), (2.0 * hb).max(0.0))
        }
    };
    (core.w > 0.0 && core.h > 0.0).then_some(core)
}

/// Gradient colour lookup in device space; stops are stored premultiplied because interpolating
/// premultiplied colours avoids dark fringes when alpha changes along the gradient.
pub struct GradientEval {
    start: Point,
    direction: Point,
    inverse_length_squared: f32,
    stops: Vec<(f32, [f32; 4])>,
}

impl GradientEval {
    /// `map` converts the gradient's points (and nothing else) into the space pixels are evaluated in.
    pub fn new(gradient: &LinearGradient, map: impl Fn(Point) -> Point) -> GradientEval {
        let start = map(gradient.start);
        let end = map(gradient.end);
        let direction = end - start;
        let length_squared = direction.x * direction.x + direction.y * direction.y;
        GradientEval {
            start,
            direction,
            inverse_length_squared: if length_squared > 1.0e-12 {
                1.0 / length_squared
            } else {
                0.0
            },
            stops: gradient
                .stops
                .iter()
                .map(|s| (s.pos, s.color.premultiplied()))
                .collect(),
        }
    }

    pub fn color_at(&self, x: f32, y: f32) -> [f32; 4] {
        let t = ((x - self.start.x) * self.direction.x + (y - self.start.y) * self.direction.y)
            * self.inverse_length_squared;
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        let Some(first) = self.stops.first() else {
            return [0.0; 4];
        };
        if t <= first.0 {
            return first.1;
        }
        for pair in self.stops.windows(2) {
            let (p0, c0) = pair[0];
            let (p1, c1) = pair[1];
            if t <= p1 {
                let span = p1 - p0;
                let f = if span > 1.0e-6 { (t - p0) / span } else { 1.0 };
                return [
                    c0[0] + (c1[0] - c0[0]) * f,
                    c0[1] + (c1[1] - c0[1]) * f,
                    c0[2] + (c1[2] - c0[2]) * f,
                    c0[3] + (c1[3] - c0[3]) * f,
                ];
            }
        }
        self.stops.last().map_or([0.0; 4], |s| s.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display::{Color, ColorStop};

    fn area(shape: &Shape, size: i32) -> f32 {
        let mut total = 0.0;
        for y in -2..size {
            for x in -2..size {
                total += shape_coverage(shape, x, y);
            }
        }
        total
    }

    #[test]
    fn sharp_rectangles_are_exact() {
        let shape = Shape::rect(Rect::new(1.25, 2.5, 3.5, 2.0));
        assert!(
            (shape_coverage(&shape, 1, 2) - 0.375).abs() < 1e-6,
            "0.75 * 0.5"
        );
        assert!((shape_coverage(&shape, 2, 3) - 1.0).abs() < 1e-6);
        assert!((shape_coverage(&shape, 4, 3) - 0.75).abs() < 1e-6);
        assert_eq!(shape_coverage(&shape, 0, 0), 0.0);
        assert!((area(&shape, 10) - 7.0).abs() < 1e-4);
        assert_eq!(
            shape_coverage(&Shape::rect(Rect::new(1.0, 1.0, 0.0, 5.0)), 1, 1),
            0.0
        );
    }

    #[test]
    fn rounded_shapes_have_the_right_area() {
        let circle = Shape::Ellipse {
            rect: Rect::new(3.3, 4.1, 40.0, 40.0),
        };
        let expected = std::f32::consts::PI * 400.0;
        assert!(
            (area(&circle, 60) - expected).abs() / expected < 0.005,
            "{}",
            area(&circle, 60)
        );
        let ellipse = Shape::Ellipse {
            rect: Rect::new(2.2, 2.7, 60.0, 30.0),
        };
        let expected = std::f32::consts::PI * 30.0 * 15.0;
        assert!(
            (area(&ellipse, 70) - expected).abs() / expected < 0.01,
            "{}",
            area(&ellipse, 70)
        );
        let rounded = Shape::Rect {
            rect: Rect::new(1.5, 1.5, 50.0, 30.0),
            radius: 8.0,
        };
        let expected = 50.0 * 30.0 - (4.0 - std::f32::consts::PI) * 64.0;
        assert!(
            (area(&rounded, 60) - expected).abs() / expected < 0.005,
            "{}",
            area(&rounded, 60)
        );
    }

    #[test]
    fn tiny_shapes_are_sampled_not_over_estimated() {
        // a single distance sample would give 0.8 for the 0.6 px dot (true area 0.283); the 8x8 grid is
        // within its own step of 1/64 per pixel, so allow a small absolute error
        for (diameter, tolerance) in [(1.0_f32, 0.02), (0.6, 0.02), (1.9, 0.06)] {
            let dot = Shape::Ellipse {
                rect: Rect::new(3.37, 3.21, diameter, diameter),
            };
            let expected = std::f32::consts::PI * diameter * diameter / 4.0;
            let got = area(&dot, 8);
            assert!(
                (got - expected).abs() < tolerance,
                "d={diameter}: {got} vs {expected}"
            );
        }
    }

    #[test]
    fn stroke_bands_have_the_right_area() {
        let (w, h, t) = (40.0_f32, 30.0_f32, 3.0_f32);
        let shape = Shape::rect(Rect::new(5.0, 5.0, w, h));
        let band = |align| {
            let (outer, inner) = stroke_bands(&shape, t, align);
            area(&outer, 80) - area(&inner, 80)
        };
        assert!((band(StrokeAlign::Inside) - (w * h - (w - 2.0 * t) * (h - 2.0 * t))).abs() < 1e-2);
        let pi = std::f32::consts::PI;
        let outside = 2.0 * t * (w + h) + pi * t * t;
        assert!(
            (band(StrokeAlign::Outside) - outside).abs() / outside < 0.01,
            "{}",
            band(StrokeAlign::Outside)
        );
        let half = t / 2.0;
        let center =
            ((w + 2.0 * half) * (h + 2.0 * half) - (4.0 - pi) * half * half) - (w - t) * (h - t);
        assert!(
            (band(StrokeAlign::Center) - center).abs() / center < 0.01,
            "{}",
            band(StrokeAlign::Center)
        );
        // a stroke thicker than half the shape swallows the inside completely
        let (outer, inner) = stroke_bands(
            &Shape::rect(Rect::new(0.0, 0.0, 4.0, 4.0)),
            3.0,
            StrokeAlign::Inside,
        );
        assert!((area(&outer, 8) - area(&inner, 8) - 16.0).abs() < 1e-4);
    }

    #[test]
    fn thin_strokes_keep_their_fractional_width() {
        // 0.3 px wide inside stroke on a pixel-aligned square edge: the edge pixels get 0.3 coverage
        let shape = Shape::rect(Rect::new(2.0, 2.0, 10.0, 10.0));
        let (outer, inner) = stroke_bands(&shape, 0.3, StrokeAlign::Inside);
        let edge = shape_coverage(&outer, 5, 2) - shape_coverage(&inner, 5, 2);
        assert!((edge - 0.3).abs() < 1e-5, "{edge}");
    }

    #[test]
    fn opaque_core_is_really_opaque() {
        let shapes = [
            Shape::Rect {
                rect: Rect::new(2.3, 3.7, 40.0, 25.0),
                radius: 9.0,
            },
            Shape::Ellipse {
                rect: Rect::new(2.3, 3.7, 40.0, 25.0),
            },
            Shape::rect(Rect::new(0.5, 0.5, 10.0, 10.0)),
        ];
        for shape in shapes {
            let core = opaque_core(&shape).expect("big enough");
            let (x0, y0) = (core.x.ceil() as i32, core.y.ceil() as i32);
            let (x1, y1) = (core.right().floor() as i32, core.bottom().floor() as i32);
            for y in y0..y1 {
                for x in x0..x1 {
                    assert!(shape_coverage(&shape, x, y) > 0.999, "{shape:?} at {x},{y}");
                }
            }
        }
        assert!(opaque_core(&Shape::rect(Rect::new(0.0, 0.0, 1.5, 1.5))).is_none());
    }

    #[test]
    fn gradients_interpolate_premultiplied_and_clamp() {
        let gradient = LinearGradient {
            start: Point::new(0.0, 0.0),
            end: Point::new(100.0, 0.0),
            stops: vec![
                ColorStop {
                    pos: 0.0,
                    color: Color::new(0.0, 0.0, 0.0, 1.0),
                },
                ColorStop {
                    pos: 0.5,
                    color: Color::new(1.0, 0.0, 0.0, 1.0),
                },
                ColorStop {
                    pos: 1.0,
                    color: Color::new(1.0, 1.0, 1.0, 0.0),
                },
            ],
        };
        let eval = GradientEval::new(&gradient, |p| p);
        assert_eq!(eval.color_at(-50.0, 7.0), [0.0, 0.0, 0.0, 1.0]);
        let quarter = eval.color_at(25.0, 0.0);
        assert!((quarter[0] - 0.5).abs() < 1e-5 && (quarter[3] - 1.0).abs() < 1e-5);
        let end = eval.color_at(500.0, 0.0);
        assert_eq!(
            end,
            [0.0, 0.0, 0.0, 0.0],
            "fully transparent white premultiplies to zero"
        );
        let three_quarter = eval.color_at(75.0, 0.0);
        assert!(
            (three_quarter[3] - 0.5).abs() < 1e-5 && (three_quarter[0] - 0.5).abs() < 1e-5,
            "{three_quarter:?}"
        );
        // vertical gradient ignores x
        let vertical = LinearGradient {
            start: Point::new(0.0, 0.0),
            end: Point::new(0.0, 10.0),
            stops: gradient.stops.clone(),
        };
        let eval = GradientEval::new(&vertical, |p| p);
        assert_eq!(eval.color_at(123.0, 0.0), eval.color_at(-5.0, 0.0));
        // zero-length gradient and hard stops do not produce NaN
        let flat = LinearGradient {
            start: Point::ZERO,
            end: Point::ZERO,
            stops: gradient.stops.clone(),
        };
        assert!(GradientEval::new(&flat, |p| p)
            .color_at(3.0, 3.0)
            .iter()
            .all(|v| v.is_finite()));
        let hard = LinearGradient {
            start: Point::ZERO,
            end: Point::new(10.0, 0.0),
            stops: vec![
                ColorStop {
                    pos: 0.0,
                    color: Color::new(1.0, 0.0, 0.0, 1.0),
                },
                ColorStop {
                    pos: 0.5,
                    color: Color::new(1.0, 0.0, 0.0, 1.0),
                },
                ColorStop {
                    pos: 0.5,
                    color: Color::new(0.0, 0.0, 1.0, 1.0),
                },
                ColorStop {
                    pos: 1.0,
                    color: Color::new(0.0, 0.0, 1.0, 1.0),
                },
            ],
        };
        let eval = GradientEval::new(&hard, |p| p);
        assert_eq!(eval.color_at(2.0, 0.0)[0], 1.0);
        assert_eq!(eval.color_at(8.0, 0.0)[2], 1.0);
    }
}

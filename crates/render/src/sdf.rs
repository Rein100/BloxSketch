// Rust 2021 | crates/render/src/sdf.rs | signed distance functions shared by hit-testing and the rasterizer | all targets
//! Negative inside, positive outside, in the units of the inputs. A GPU backend evaluates the same
//! formulas in a fragment shader, so CPU previews and device output agree on shape edges.
use crate::geom::Point;
use pocketframe_core::geometry::Rect;

/// Exact distance to a rounded rectangle. `radius` is clamped to half of the shorter side.
pub fn sd_round_rect(point: Point, rect: &Rect, radius: f32) -> f32 {
    let half_w = (rect.w * 0.5).max(0.0);
    let half_h = (rect.h * 0.5).max(0.0);
    let r = radius.max(0.0).min(half_w.min(half_h));
    let qx = (point.x - (rect.x + half_w)).abs() - (half_w - r);
    let qy = (point.y - (rect.y + half_h)).abs() - (half_h - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// First-order distance estimate to an axis-aligned ellipse inscribed in `rect` (exact for circles).
/// The estimate is accurate at the outline, which is all anti-aliasing and touch tolerance need.
pub fn sd_ellipse(point: Point, rect: &Rect) -> f32 {
    let a = rect.w * 0.5;
    let b = rect.h * 0.5;
    if a <= 0.0 || b <= 0.0 {
        return sd_round_rect(point, rect, 0.0);
    }
    let x = point.x - (rect.x + a);
    let y = point.y - (rect.y + b);
    let k0 = (x / a).hypot(y / b);
    let k1 = (x / (a * a)).hypot(y / (b * b));
    if k1 < 1.0e-12 {
        return -a.min(b);
    }
    k0 * (k0 - 1.0) / k1
}

/// Pixel coverage (0..=1) of a point at signed distance `distance` from an edge, for a box filter
/// one unit wide: exact for edges parallel to a pixel axis.
pub fn coverage_from_distance(distance: f32) -> f32 {
    (0.5 - distance).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_distance_matches_geometry() {
        let rect = Rect::new(0.0, 0.0, 100.0, 40.0);
        assert!((sd_round_rect(Point::new(50.0, 20.0), &rect, 0.0) + 20.0).abs() < 1e-4);
        assert!((sd_round_rect(Point::new(110.0, 20.0), &rect, 0.0) - 10.0).abs() < 1e-4);
        // outside a sharp corner the distance is euclidean
        assert!((sd_round_rect(Point::new(103.0, 44.0), &rect, 0.0) - 5.0).abs() < 1e-4);
    }

    #[test]
    fn rounded_corner_is_cut_by_the_radius() {
        let rect = Rect::new(0.0, 0.0, 100.0, 100.0);
        // the corner pixel of a sharp rect is inside, the same point is outside once rounded
        assert!(sd_round_rect(Point::new(1.0, 1.0), &rect, 0.0) < 0.0);
        assert!(sd_round_rect(Point::new(1.0, 1.0), &rect, 20.0) > 0.0);
        // radius larger than half the side behaves like a circle/stadium
        let stadium = sd_round_rect(Point::new(50.0, 50.0), &rect, 1.0e6);
        assert!((stadium + 50.0).abs() < 1e-3);
    }

    #[test]
    fn circle_distance_is_exact() {
        let rect = Rect::new(10.0, 10.0, 80.0, 80.0);
        assert!((sd_ellipse(Point::new(50.0, 50.0), &rect) + 40.0).abs() < 1e-4);
        assert!((sd_ellipse(Point::new(100.0, 50.0), &rect) - 10.0).abs() < 1e-4);
        assert!((sd_ellipse(Point::new(90.0, 50.0), &rect)).abs() < 1e-4);
    }

    #[test]
    fn ellipse_is_accurate_at_the_outline() {
        let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
        // axis points: exact distance is the offset along the axis
        assert!((sd_ellipse(Point::new(205.0, 50.0), &rect) - 5.0).abs() < 0.2);
        assert!((sd_ellipse(Point::new(100.0, 105.0), &rect) - 5.0).abs() < 0.2);
        assert!(sd_ellipse(Point::new(100.0, 50.0), &rect) < 0.0);
    }

    #[test]
    fn degenerate_rects_do_not_produce_nan() {
        let line = Rect::new(0.0, 0.0, 10.0, 0.0);
        assert!(sd_ellipse(Point::new(5.0, 3.0), &line).is_finite());
        assert!(sd_round_rect(Point::new(5.0, 3.0), &line, 4.0).is_finite());
        assert!(
            sd_round_rect(Point::new(5.0, 3.0), &Rect::new(0.0, 0.0, -4.0, -4.0), 4.0).is_finite()
        );
    }

    #[test]
    fn coverage_is_a_clamped_ramp() {
        assert_eq!(coverage_from_distance(-2.0), 1.0);
        assert_eq!(coverage_from_distance(2.0), 0.0);
        assert!((coverage_from_distance(0.0) - 0.5).abs() < 1e-6);
        assert!((coverage_from_distance(0.25) - 0.25).abs() < 1e-6);
    }
}

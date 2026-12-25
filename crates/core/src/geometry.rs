// Rust 2021 | crates/core/src/geometry.rs | pure geometry types, no I/O | all targets
use serde::{Deserialize, Serialize};

/// Largest absolute coordinate or length the model accepts (design pixels).
pub const MAX_COORD: f32 = 100_000.0;
/// Tolerance used when deciding whether two rectangles differ.
pub const EPS: f32 = 1e-3;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

impl Size {
    pub const fn new(w: f32, h: f32) -> Self {
        Self { w, h }
    }
}

/// Position is relative to the parent's top-left corner; top-level screens use canvas coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn size(&self) -> Size {
        Size {
            w: self.w,
            h: self.h,
        }
    }

    /// Finite, within +-MAX_COORD, and with non-negative width and height.
    pub fn is_valid(&self) -> bool {
        let finite = [self.x, self.y, self.w, self.h]
            .iter()
            .all(|v| v.is_finite());
        finite
            && self.x.abs() <= MAX_COORD
            && self.y.abs() <= MAX_COORD
            && (0.0..=MAX_COORD).contains(&self.w)
            && (0.0..=MAX_COORD).contains(&self.h)
    }

    pub fn approx_eq(&self, other: &Rect) -> bool {
        (self.x - other.x).abs() <= EPS
            && (self.y - other.y).abs() <= EPS
            && (self.w - other.w).abs() <= EPS
            && (self.h - other.h).abs() <= EPS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_validity_rejects_non_finite_and_negative_sizes() {
        assert!(Rect::new(0.0, 0.0, 10.0, 10.0).is_valid());
        assert!(!Rect::new(f32::NAN, 0.0, 10.0, 10.0).is_valid());
        assert!(!Rect::new(0.0, 0.0, -1.0, 10.0).is_valid());
        assert!(!Rect::new(0.0, 0.0, f32::INFINITY, 10.0).is_valid());
        assert!(!Rect::new(MAX_COORD + 1.0, 0.0, 1.0, 1.0).is_valid());
    }

    #[test]
    fn approx_eq_uses_tolerance() {
        let a = Rect::new(1.0, 2.0, 3.0, 4.0);
        assert!(a.approx_eq(&Rect::new(1.0004, 2.0, 3.0, 4.0)));
        assert!(!a.approx_eq(&Rect::new(1.01, 2.0, 3.0, 4.0)));
    }
}

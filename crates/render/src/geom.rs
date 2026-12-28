// Rust 2021 | crates/render/src/geom.rs | points and rectangle helpers on top of the core geometry types | all targets
use std::ops::{Add, Mul, Sub};

use pocketframe_core::geometry::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const ZERO: Point = Point { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    pub fn distance(self, other: Point) -> f32 {
        (self.x - other.x).hypot(self.y - other.y)
    }

    pub fn midpoint(self, other: Point) -> Point {
        Point::new((self.x + other.x) / 2.0, (self.y + other.y) / 2.0)
    }
}

impl Add for Point {
    type Output = Point;
    fn add(self, other: Point) -> Point {
        Point::new(self.x + other.x, self.y + other.y)
    }
}

impl Sub for Point {
    type Output = Point;
    fn sub(self, other: Point) -> Point {
        Point::new(self.x - other.x, self.y - other.y)
    }
}

impl Mul<f32> for Point {
    type Output = Point;
    fn mul(self, factor: f32) -> Point {
        Point::new(self.x * factor, self.y * factor)
    }
}

/// Rectangle operations the core type does not have. Edges are inclusive everywhere, so a finger
/// that lands exactly on an edge still counts as inside.
pub trait RectExt {
    fn origin(&self) -> Point;
    fn right(&self) -> f32;
    fn bottom(&self) -> f32;
    fn center(&self) -> Point;
    fn is_finite(&self) -> bool;
    fn contains_point(&self, point: Point) -> bool;
    fn contains_rect(&self, other: &Rect) -> bool;
    fn intersects(&self, other: &Rect) -> bool;
    fn intersection(&self, other: &Rect) -> Option<Rect>;
    fn union(&self, other: &Rect) -> Rect;
    /// Grows every side by `amount` (shrinks when negative; the size never goes below zero).
    fn inflate(&self, amount: f32) -> Rect;
    fn translate(&self, dx: f32, dy: f32) -> Rect;
    /// Normalised rectangle spanned by two opposite corners (marquee drags go in any direction).
    fn from_corners(a: Point, b: Point) -> Rect;
}

impl RectExt for Rect {
    fn origin(&self) -> Point {
        Point::new(self.x, self.y)
    }

    fn right(&self) -> f32 {
        self.x + self.w
    }

    fn bottom(&self) -> f32 {
        self.y + self.h
    }

    fn center(&self) -> Point {
        Point::new(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    fn is_finite(&self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.w.is_finite() && self.h.is_finite()
    }

    fn contains_point(&self, point: Point) -> bool {
        point.x >= self.x
            && point.x <= self.right()
            && point.y >= self.y
            && point.y <= self.bottom()
    }

    fn contains_rect(&self, other: &Rect) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }

    fn intersects(&self, other: &Rect) -> bool {
        self.x <= other.right()
            && other.x <= self.right()
            && self.y <= other.bottom()
            && other.y <= self.bottom()
    }

    fn intersection(&self, other: &Rect) -> Option<Rect> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        (x1 >= x0 && y1 >= y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
    }

    fn union(&self, other: &Rect) -> Rect {
        let x0 = self.x.min(other.x);
        let y0 = self.y.min(other.y);
        let x1 = self.right().max(other.right());
        let y1 = self.bottom().max(other.bottom());
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }

    fn inflate(&self, amount: f32) -> Rect {
        Rect::new(
            self.x - amount,
            self.y - amount,
            (self.w + 2.0 * amount).max(0.0),
            (self.h + 2.0 * amount).max(0.0),
        )
    }

    fn translate(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }

    fn from_corners(a: Point, b: Point) -> Rect {
        Rect::new(
            a.x.min(b.x),
            a.y.min(b.y),
            (a.x - b.x).abs(),
            (a.y - b.y).abs(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_are_inclusive() {
        let r = Rect::new(10.0, 20.0, 30.0, 40.0);
        assert!(r.contains_point(Point::new(10.0, 20.0)));
        assert!(r.contains_point(Point::new(40.0, 60.0)));
        assert!(!r.contains_point(Point::new(40.01, 60.0)));
    }

    #[test]
    fn intersection_union_and_containment() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(5.0, 5.0, 10.0, 10.0);
        assert_eq!(a.intersection(&b), Some(Rect::new(5.0, 5.0, 5.0, 5.0)));
        assert_eq!(a.union(&b), Rect::new(0.0, 0.0, 15.0, 15.0));
        assert!(a.intersects(&b));
        assert!(!a.intersects(&Rect::new(11.0, 0.0, 1.0, 1.0)));
        assert!(a.contains_rect(&Rect::new(1.0, 1.0, 2.0, 2.0)));
        assert!(!a.contains_rect(&b));
        assert_eq!(a.intersection(&Rect::new(20.0, 20.0, 1.0, 1.0)), None);
    }

    #[test]
    fn inflate_never_goes_negative_and_corners_normalise() {
        assert_eq!(Rect::new(0.0, 0.0, 4.0, 4.0).inflate(-5.0).w, 0.0);
        let r = Rect::from_corners(Point::new(30.0, 5.0), Point::new(10.0, 25.0));
        assert_eq!(r, Rect::new(10.0, 5.0, 20.0, 20.0));
    }
}

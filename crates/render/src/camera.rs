// Rust 2021 | crates/render/src/camera.rs | pan/zoom camera and touch gesture math (pure functions) | all targets
use serde::{Deserialize, Serialize};

use crate::geom::{Point, RectExt};
use pocketframe_core::geometry::{Rect, Size};

/// Zoom limits in device pixels per design pixel. Uncalibrated: pick final values on a device.
pub const MIN_ZOOM: f32 = 0.02;
pub const MAX_ZOOM: f32 = 64.0;
/// Zoom factor of one discrete zoom step (toolbar buttons, double tap). Uncalibrated.
pub const ZOOM_STEP: f32 = 1.25;
/// Zoom factor per wheel notch on desktop builds. Uncalibrated.
pub const WHEEL_ZOOM_PER_NOTCH: f32 = 1.1;
/// Two-finger distances below this (device pixels) are treated as "fingers together": no zoom update.
const MIN_PINCH_DISTANCE: f32 = 1.0;

/// `x`/`y` is the world point shown at the top-left corner of the viewport and `zoom` the number of
/// device pixels per world unit. Screen coordinates are device pixels with the origin top-left.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Camera::IDENTITY
    }
}

impl Camera {
    pub const IDENTITY: Camera = Camera {
        x: 0.0,
        y: 0.0,
        zoom: 1.0,
    };

    pub fn new(x: f32, y: f32, zoom: f32) -> Camera {
        Camera { x, y, zoom }.sanitized()
    }

    /// Replaces non-finite or out-of-range values; use on anything read from disk or a gesture.
    pub fn sanitized(self) -> Camera {
        let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
        let zoom = if self.zoom.is_finite() {
            self.zoom.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            1.0
        };
        Camera {
            x: finite(self.x),
            y: finite(self.y),
            zoom,
        }
    }

    pub fn world_to_screen(&self, world: Point) -> Point {
        Point::new(
            (world.x - self.x) * self.zoom,
            (world.y - self.y) * self.zoom,
        )
    }

    pub fn screen_to_world(&self, screen: Point) -> Point {
        Point::new(screen.x / self.zoom + self.x, screen.y / self.zoom + self.y)
    }

    pub fn world_rect_to_screen(&self, rect: &Rect) -> Rect {
        Rect::new(
            (rect.x - self.x) * self.zoom,
            (rect.y - self.y) * self.zoom,
            rect.w * self.zoom,
            rect.h * self.zoom,
        )
    }

    /// World-space rectangle visible in a viewport of `viewport` device pixels.
    pub fn visible_world_rect(&self, viewport: Size) -> Rect {
        Rect::new(
            self.x,
            self.y,
            viewport.w / self.zoom,
            viewport.h / self.zoom,
        )
    }

    /// Drag by `dx`/`dy` device pixels: the content follows the finger.
    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        if dx.is_finite() && dy.is_finite() {
            self.x -= dx / self.zoom;
            self.y -= dy / self.zoom;
        }
    }

    /// Multiplies the zoom by `factor`; the world point under `anchor` (screen) stays under it.
    pub fn zoom_at(&mut self, anchor: Point, factor: f32) {
        if !anchor.is_finite() || !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let world = self.screen_to_world(anchor);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        self.x = world.x - anchor.x / self.zoom;
        self.y = world.y - anchor.y / self.zoom;
    }

    pub fn set_zoom_at(&mut self, anchor: Point, zoom: f32) {
        if zoom.is_finite() && zoom > 0.0 {
            self.zoom_at(anchor, zoom / self.zoom);
        }
    }

    /// One two-finger update. The zoom follows the change of finger distance and the world point that
    /// was under the previous midpoint ends up under the new midpoint (so pinch also pans).
    pub fn pinch(&mut self, previous: (Point, Point), current: (Point, Point)) {
        let all = [previous.0, previous.1, current.0, current.1];
        if !all.iter().all(|p| p.is_finite()) {
            return;
        }
        let before = previous.0.midpoint(previous.1);
        let after = current.0.midpoint(current.1);
        let world = self.screen_to_world(before);
        let d_before = previous.0.distance(previous.1);
        let d_after = current.0.distance(current.1);
        if d_before >= MIN_PINCH_DISTANCE && d_after >= MIN_PINCH_DISTANCE {
            self.zoom = (self.zoom * d_after / d_before).clamp(MIN_ZOOM, MAX_ZOOM);
        }
        self.x = world.x - after.x / self.zoom;
        self.y = world.y - after.y / self.zoom;
    }

    /// Camera that shows `rect` centred in `viewport` with `padding` device pixels around it.
    /// `max_zoom` keeps a tiny object from being blown up to full screen.
    pub fn fit_rect(rect: &Rect, viewport: Size, padding: f32, max_zoom: f32) -> Camera {
        let usable_w = (viewport.w - 2.0 * padding).max(1.0);
        let usable_h = (viewport.h - 2.0 * padding).max(1.0);
        let zoom_x = if rect.w > 0.0 {
            usable_w / rect.w
        } else {
            f32::INFINITY
        };
        let zoom_y = if rect.h > 0.0 {
            usable_h / rect.h
        } else {
            f32::INFINITY
        };
        let fit = zoom_x.min(zoom_y);
        let zoom = if fit.is_finite() { fit } else { 1.0 };
        let zoom = zoom.min(max_zoom).clamp(MIN_ZOOM, MAX_ZOOM);
        let center = rect.center();
        Camera {
            x: center.x - viewport.w / (2.0 * zoom),
            y: center.y - viewport.h / (2.0 * zoom),
            zoom,
        }
        .sanitized()
    }

    /// Keeps the viewport centre inside `content` so the user cannot pan the design out of sight.
    pub fn clamp_center_to(&mut self, content: &Rect, viewport: Size) {
        if !content.is_finite() {
            return;
        }
        let half_w = viewport.w / (2.0 * self.zoom);
        let half_h = viewport.h / (2.0 * self.zoom);
        let center_x = (self.x + half_w).clamp(content.x, content.right().max(content.x));
        let center_y = (self.y + half_h).clamp(content.y, content.bottom().max(content.y));
        self.x = center_x - half_w;
        self.y = center_y - half_h;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    fn close_pt(a: Point, b: Point) -> bool {
        close(a.x, b.x) && close(a.y, b.y)
    }

    #[test]
    fn world_screen_round_trip() {
        let camera = Camera::new(-120.5, 33.25, 2.5);
        let world = Point::new(77.0, -10.0);
        assert!(close_pt(
            camera.screen_to_world(camera.world_to_screen(world)),
            world
        ));
        assert!(close_pt(
            camera.world_to_screen(Point::new(-120.5, 33.25)),
            Point::ZERO
        ));
    }

    #[test]
    fn pan_moves_content_with_the_finger() {
        let mut camera = Camera::new(0.0, 0.0, 2.0);
        let world = Point::new(10.0, 10.0);
        let before = camera.world_to_screen(world);
        camera.pan_by(30.0, -12.0);
        let after = camera.world_to_screen(world);
        assert!(close_pt(
            after,
            Point::new(before.x + 30.0, before.y - 12.0)
        ));
    }

    #[test]
    fn zoom_keeps_the_anchor_fixed_and_respects_limits() {
        let mut camera = Camera::new(50.0, 80.0, 1.0);
        let anchor = Point::new(200.0, 300.0);
        let world = camera.screen_to_world(anchor);
        camera.zoom_at(anchor, 3.0);
        assert!(close(camera.zoom, 3.0));
        assert!(close_pt(camera.world_to_screen(world), anchor));
        camera.zoom_at(anchor, 1.0e6);
        assert_eq!(camera.zoom, MAX_ZOOM);
        assert!(close_pt(camera.world_to_screen(world), anchor));
        camera.zoom_at(anchor, 1.0e-9);
        assert_eq!(camera.zoom, MIN_ZOOM);
    }

    #[test]
    fn invalid_gesture_input_is_ignored() {
        let mut camera = Camera::new(1.0, 2.0, 1.5);
        let snapshot = camera;
        camera.zoom_at(Point::new(f32::NAN, 0.0), 2.0);
        camera.zoom_at(Point::ZERO, f32::NAN);
        camera.zoom_at(Point::ZERO, -1.0);
        camera.pan_by(f32::INFINITY, 0.0);
        camera.pinch(
            (Point::new(f32::NAN, 0.0), Point::ZERO),
            (Point::ZERO, Point::ZERO),
        );
        assert_eq!(camera, snapshot);
    }

    #[test]
    fn pinch_scales_by_finger_distance_and_pans_with_the_midpoint() {
        let mut camera = Camera::new(0.0, 0.0, 1.0);
        let previous = (Point::new(100.0, 100.0), Point::new(200.0, 100.0));
        let current = (Point::new(120.0, 140.0), Point::new(320.0, 140.0));
        let world_a = camera.screen_to_world(previous.0.midpoint(previous.1));
        camera.pinch(previous, current);
        assert!(close(camera.zoom, 2.0));
        assert!(close_pt(
            camera.world_to_screen(world_a),
            current.0.midpoint(current.1)
        ));
    }

    #[test]
    fn pinch_with_fingers_together_only_pans() {
        let mut camera = Camera::new(0.0, 0.0, 2.0);
        let p = Point::new(50.0, 50.0);
        camera.pinch((p, p), (Point::new(60.0, 70.0), Point::new(60.0, 70.0)));
        assert_eq!(camera.zoom, 2.0);
        assert!(close_pt(
            camera.world_to_screen(Point::new(25.0, 25.0)),
            Point::new(60.0, 70.0)
        ));
    }

    #[test]
    fn fit_rect_centres_with_padding() {
        let viewport = Size::new(400.0, 800.0);
        let rect = Rect::new(100.0, 200.0, 390.0, 844.0);
        let camera = Camera::fit_rect(&rect, viewport, 20.0, 4.0);
        let screen = camera.world_rect_to_screen(&rect);
        assert!(screen.x >= 20.0 - 1e-2 && screen.right() <= 380.0 + 1e-2);
        assert!(screen.y >= 20.0 - 1e-2 && screen.bottom() <= 780.0 + 1e-2);
        assert!(close(screen.center().x, 200.0) && close(screen.center().y, 400.0));
        let tiny = Camera::fit_rect(&Rect::new(0.0, 0.0, 1.0, 1.0), viewport, 0.0, 4.0);
        assert_eq!(tiny.zoom, 4.0);
        let empty = Camera::fit_rect(&Rect::new(5.0, 5.0, 0.0, 0.0), viewport, 0.0, 4.0);
        assert_eq!(empty.zoom, 1.0);
    }

    #[test]
    fn clamp_center_keeps_content_reachable() {
        let content = Rect::new(0.0, 0.0, 1000.0, 1000.0);
        let viewport = Size::new(400.0, 800.0);
        let mut camera = Camera::new(50_000.0, -50_000.0, 1.0);
        camera.clamp_center_to(&content, viewport);
        let visible = camera.visible_world_rect(viewport);
        assert!(close(visible.center().x, 1000.0) && close(visible.center().y, 0.0));
        let mut inside = Camera::new(100.0, 100.0, 1.0);
        let snapshot = inside;
        inside.clamp_center_to(&content, viewport);
        assert_eq!(inside, snapshot);
    }

    #[test]
    fn sanitized_repairs_bad_values() {
        let camera = Camera {
            x: f32::NAN,
            y: f32::INFINITY,
            zoom: f32::NAN,
        }
        .sanitized();
        assert_eq!(camera, Camera::IDENTITY);
        assert_eq!(
            Camera {
                x: 0.0,
                y: 0.0,
                zoom: 1e9
            }
            .sanitized()
            .zoom,
            MAX_ZOOM
        );
        assert_eq!(
            Camera {
                x: 0.0,
                y: 0.0,
                zoom: -3.0
            }
            .sanitized()
            .zoom,
            MIN_ZOOM
        );
    }
}

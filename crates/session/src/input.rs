// Rust 2021 | crates/session/src/input.rs | input events, tools and gesture thresholds | all targets
use pocketframe_render::Point;

pub type PointerId = u64;

/// Positions are device pixels in the canvas view (the space `Camera::world_to_screen` produces);
/// times are milliseconds from any monotonic clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InputEvent {
    PointerDown {
        id: PointerId,
        pos: Point,
        time_ms: u64,
    },
    PointerMove {
        id: PointerId,
        pos: Point,
        time_ms: u64,
    },
    PointerUp {
        id: PointerId,
        pos: Point,
        time_ms: u64,
    },
    /// The system took the pointer away (palm rejection, app switch): undo the gesture in progress.
    PointerCancel { id: PointerId },
    /// Mouse wheel or trackpad. `delta` is in notches (positive y = scrolled down); with `zoom` set it
    /// zooms about `pos`, otherwise it pans (`delta` in device pixels).
    Wheel {
        pos: Point,
        delta: Point,
        zoom: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    /// Tap, drag, resize, marquee.
    #[default]
    Select,
    /// One finger pans.
    Hand,
}

/// Thresholds in points (1/dpr device pixels). All of them are untuned starting values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GestureConfig {
    /// Device pixels per point; the thresholds below scale with it.
    pub dpr: f32,
    /// A finger that stays within this distance of where it landed is a tap, not a drag.
    pub tap_slop_pt: f32,
    pub double_tap_ms: u64,
    pub double_tap_distance_pt: f32,
    /// How far from a thin shape a finger may land and still pick it.
    pub hit_slop_pt: f32,
    /// Moves and resizes change whole design pixels (Roblox offsets are integers).
    pub snap_to_pixel: bool,
}

impl Default for GestureConfig {
    fn default() -> Self {
        GestureConfig {
            dpr: 1.0,
            tap_slop_pt: 8.0,
            double_tap_ms: 300,
            double_tap_distance_pt: 24.0,
            hit_slop_pt: 10.0,
            snap_to_pixel: true,
        }
    }
}

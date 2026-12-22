// Rust 2021 | crates/app/src/pinch.rs | Slint two-finger gesture -> two virtual pointers for EditorSession | all targets
//! Slint's touch handling is single-pointer: with two fingers down it releases the first one and then
//! reports one cumulative `scale` and the midpoint (`ScaleRotateGestureHandler`). `EditorSession`
//! zooms and pans from two pointer positions, so the gesture is replayed as two virtual pointers that
//! sit at the midpoint, a distance apart that is proportional to the scale. The session then zooms by
//! the ratio between successive distances and pans with the midpoint, which is exactly the pinch.
//!
//! Slint's cumulative `scale` is `scale * (1 + delta)` per event. A platform pinch (macOS trackpad)
//! sends `delta` as a relative change, so `scale` is the true ratio. The touch path in
//! i-slint-core 1.16.1 (`input.rs`, `scale_delta = current_scale - last_scale`, unchanged in 1.17.0
//! and 1.19.1) sends `delta` as an absolute increase of `distance / initial distance`, so `scale`
//! drifts away from the true ratio (a measured 1.54x pinch reads 1.69x). [`PinchScale::TouchIncrements`]
//! inverts that: `delta = scale_now / scale_before - 1` and the true ratio is `1 + sum(delta)`.
use pocketframe_render::Point;
use pocketframe_session::{InputEvent, PointerId};

/// Ids that cannot clash with the real pointer (id 0).
pub const PINCH_POINTERS: (PointerId, PointerId) = (u64::MAX - 1, u64::MAX);
/// Distance between the virtual pointers at scale 1.0, in device pixels. Only ratios matter; it just has
/// to stay above the session's minimum pinch distance after the scale clamp.
const REFERENCE_SPAN_PX: f32 = 240.0;
/// Scales outside this range are clamped so the virtual pointers never coincide or fly apart.
const MIN_SCALE: f32 = 0.01;
const MAX_SCALE: f32 = 100.0;

/// What the `scale` of Slint's gesture handler means on this platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PinchScale {
    /// `scale` is the true ratio (trackpad pinch on desktop).
    #[default]
    Relative,
    /// `scale` was accumulated from absolute increments (two touching fingers); see the module docs.
    TouchIncrements,
}

impl PinchScale {
    /// Touch screens are the pinch source on phones and tablets; desktops pinch with a trackpad.
    pub fn for_target() -> PinchScale {
        if cfg!(any(target_os = "android", target_os = "ios")) {
            PinchScale::TouchIncrements
        } else {
            PinchScale::Relative
        }
    }
}

#[derive(Debug, Default)]
pub struct PinchBridge {
    model: PinchScale,
    last: Option<(Point, Point)>,
    /// The handler's `scale` at the previous event.
    last_handler_scale: f32,
    /// The ratio between the current and the initial finger distance.
    true_scale: f32,
}

impl PinchBridge {
    pub fn new(model: PinchScale) -> PinchBridge {
        PinchBridge {
            model,
            ..PinchBridge::default()
        }
    }

    pub fn is_active(&self) -> bool {
        self.last.is_some()
    }

    /// `centre` in device pixels; `scale` is Slint's cumulative scale (1.0 when the gesture starts).
    pub fn begin(&mut self, centre: Point, scale: f32, time_ms: u64) -> Vec<InputEvent> {
        if self.is_active() {
            return self.update(centre, scale, time_ms);
        }
        if !scale.is_finite() || scale <= 0.0 {
            return Vec::new();
        }
        self.last_handler_scale = scale;
        self.true_scale = scale;
        let Some((a, b)) = pair(centre, self.true_scale) else {
            return Vec::new();
        };
        self.last = Some((a, b));
        vec![
            InputEvent::PointerDown {
                id: PINCH_POINTERS.0,
                pos: a,
                time_ms,
            },
            InputEvent::PointerDown {
                id: PINCH_POINTERS.1,
                pos: b,
                time_ms,
            },
        ]
    }

    pub fn update(&mut self, centre: Point, scale: f32, time_ms: u64) -> Vec<InputEvent> {
        if !self.is_active() || !scale.is_finite() || scale <= 0.0 {
            return Vec::new();
        }
        let ratio = scale / self.last_handler_scale;
        self.last_handler_scale = scale;
        self.true_scale = match self.model {
            PinchScale::Relative => scale,
            PinchScale::TouchIncrements => self.true_scale + (ratio - 1.0),
        };
        let Some((a, b)) = pair(centre, self.true_scale) else {
            return Vec::new();
        };
        self.last = Some((a, b));
        vec![
            InputEvent::PointerMove {
                id: PINCH_POINTERS.0,
                pos: a,
                time_ms,
            },
            InputEvent::PointerMove {
                id: PINCH_POINTERS.1,
                pos: b,
                time_ms,
            },
        ]
    }

    /// The fingers lifted: the virtual pointers lift where they were last.
    pub fn end(&mut self, time_ms: u64) -> Vec<InputEvent> {
        match self.last.take() {
            Some((a, b)) => vec![
                InputEvent::PointerUp {
                    id: PINCH_POINTERS.0,
                    pos: a,
                    time_ms,
                },
                InputEvent::PointerUp {
                    id: PINCH_POINTERS.1,
                    pos: b,
                    time_ms,
                },
            ],
            None => Vec::new(),
        }
    }

    pub fn cancel(&mut self) -> Vec<InputEvent> {
        match self.last.take() {
            Some(_) => vec![
                InputEvent::PointerCancel {
                    id: PINCH_POINTERS.0,
                },
                InputEvent::PointerCancel {
                    id: PINCH_POINTERS.1,
                },
            ],
            None => Vec::new(),
        }
    }
}

fn pair(centre: Point, scale: f32) -> Option<(Point, Point)> {
    if !centre.is_finite() || !scale.is_finite() {
        return None;
    }
    let half = REFERENCE_SPAN_PX * scale.clamp(MIN_SCALE, MAX_SCALE) / 2.0;
    Some((
        Point::new(centre.x - half, centre.y),
        Point::new(centre.x + half, centre.y),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pocketframe_core::geometry::Size;
    use pocketframe_core::node::Node;
    use pocketframe_core::{Document, Editor, Rect};
    use pocketframe_render::camera::Camera;
    use pocketframe_session::{EditorSession, GestureConfig};

    fn session() -> EditorSession {
        let mut doc = Document::new("pinch");
        doc.add_node(
            None,
            None,
            Node::frame("S", Rect::new(0.0, 0.0, 4000.0, 4000.0)),
        )
        .unwrap();
        let mut session = EditorSession::new(
            Editor::new(doc),
            Size::new(1000.0, 800.0),
            GestureConfig::default(),
        );
        session.set_camera(Camera::new(100.0, 200.0, 1.0));
        session
    }

    fn feed(session: &mut EditorSession, events: Vec<InputEvent>) {
        for event in events {
            session.handle(event);
        }
    }

    #[test]
    fn the_scale_becomes_the_camera_zoom_and_the_anchor_stays_under_the_midpoint() {
        let mut s = session();
        let before = s.camera();
        let centre = Point::new(400.0, 300.0);
        let anchor = before.screen_to_world(centre);
        let mut bridge = PinchBridge::default();

        feed(&mut s, bridge.begin(centre, 1.0, 0));
        for (i, scale) in [1.1_f32, 1.4, 1.8, 2.0].into_iter().enumerate() {
            feed(&mut s, bridge.update(centre, scale, 10 * (i as u64 + 1)));
        }
        let after = s.camera();
        assert!(
            (after.zoom / before.zoom - 2.0).abs() < 1e-3,
            "zoom {} -> {}",
            before.zoom,
            after.zoom
        );
        let under_centre = after.screen_to_world(centre);
        assert!((under_centre.x - anchor.x).abs() < 0.1 && (under_centre.y - anchor.y).abs() < 0.1);

        feed(&mut s, bridge.end(100));
        assert!(!bridge.is_active());
        assert!(!s.gesture_active(), "no pointer is left down");
    }

    /// Slint's touch pinch: scale_n+1 = scale_n * (1 + (distance_n+1 - distance_n) / initial_distance).
    fn slint_touch_scales(distances: &[f32]) -> Vec<f32> {
        let initial = distances[0];
        let mut scale = 1.0_f32;
        let mut out = vec![scale];
        for pair in distances.windows(2) {
            scale *= 1.0 + (pair[1] - pair[0]) / initial;
            out.push(scale);
        }
        out
    }

    #[test]
    fn touch_increments_recover_the_true_distance_ratio_that_slint_reports_wrongly() {
        let distances: Vec<f32> = (0..=10).map(|i| 112.0 + 6.0 * i as f32).collect(); // 112 -> 172
        let reported = slint_touch_scales(&distances);
        let true_ratio = 172.0 / 112.0;
        assert!(
            (reported[10] - true_ratio).abs() > 0.1,
            "Slint's own scale is off: {}",
            reported[10]
        );

        for (model, expect_exact) in [
            (PinchScale::TouchIncrements, true),
            (PinchScale::Relative, false),
        ] {
            let mut s = session();
            let before = s.camera().zoom;
            let centre = Point::new(400.0, 300.0);
            let mut bridge = PinchBridge::new(model);
            feed(&mut s, bridge.begin(centre, reported[0], 0));
            for (i, scale) in reported.iter().enumerate().skip(1) {
                feed(&mut s, bridge.update(centre, *scale, 10 * i as u64));
            }
            let factor = s.camera().zoom / before;
            if expect_exact {
                assert!(
                    (factor - true_ratio).abs() < 1e-3,
                    "{model:?}: {factor} vs {true_ratio}"
                );
            } else {
                assert!(
                    (factor - reported[10]).abs() < 1e-3,
                    "{model:?}: {factor} vs {}",
                    reported[10]
                );
            }
        }
    }

    #[test]
    fn moving_the_midpoint_pans_while_pinching() {
        let mut s = session();
        let before = s.camera();
        let mut bridge = PinchBridge::default();
        feed(&mut s, bridge.begin(Point::new(400.0, 300.0), 1.0, 0));
        feed(&mut s, bridge.update(Point::new(450.0, 280.0), 1.0, 10));
        feed(&mut s, bridge.end(20));
        let after = s.camera();
        assert!((after.zoom - before.zoom).abs() < 1e-4);
        // The content follows the fingers: it moved 50 right and 20 up on screen.
        assert!(
            (after.x - (before.x - 50.0 / before.zoom)).abs() < 0.05,
            "{before:?} {after:?}"
        );
        assert!(
            (after.y - (before.y + 20.0 / before.zoom)).abs() < 0.05,
            "{before:?} {after:?}"
        );
    }

    #[test]
    fn extreme_or_broken_input_cannot_produce_coincident_or_non_finite_pointers() {
        let mut bridge = PinchBridge::default();
        assert!(bridge.begin(Point::new(f32::NAN, 0.0), 1.0, 0).is_empty());
        assert!(bridge
            .begin(Point::new(0.0, 0.0), f32::INFINITY, 0)
            .is_empty());
        assert!(!bridge.is_active());
        assert!(
            bridge.update(Point::new(1.0, 1.0), 1.0, 0).is_empty(),
            "update before begin does nothing"
        );
        assert!(bridge.end(0).is_empty());

        for scale in [0.0_f32, -3.0] {
            assert!(
                PinchBridge::default()
                    .begin(Point::new(500.0, 400.0), scale, 0)
                    .is_empty(),
                "{scale}"
            );
        }
        for scale in [1e-9_f32, 1e9] {
            let mut bridge = PinchBridge::default();
            let events = bridge.begin(Point::new(500.0, 400.0), scale, 0);
            let [InputEvent::PointerDown { pos: a, .. }, InputEvent::PointerDown { pos: b, .. }] =
                events[..]
            else {
                panic!("two pointer downs expected");
            };
            let span = b.x - a.x;
            let allowed =
                REFERENCE_SPAN_PX * MIN_SCALE - 1e-3..=REFERENCE_SPAN_PX * MAX_SCALE + 1e-3;
            assert!(allowed.contains(&span), "{scale} -> {span}");
        }
    }

    #[test]
    fn a_second_begin_is_an_update_and_cancel_releases_both_pointers() {
        let mut bridge = PinchBridge::default();
        bridge.begin(Point::new(10.0, 10.0), 1.0, 0);
        let events = bridge.begin(Point::new(12.0, 10.0), 1.5, 5);
        assert!(matches!(events[0], InputEvent::PointerMove { .. }));
        let cancel = bridge.cancel();
        assert_eq!(cancel.len(), 2);
        assert!(cancel
            .iter()
            .all(|e| matches!(e, InputEvent::PointerCancel { .. })));
        assert!(bridge.cancel().is_empty());
    }
}

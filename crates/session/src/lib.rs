// Rust 2021 | crates/session/src/lib.rs | crate root of the editor session | all targets (no platform code, no I/O)
//! The editor logic between a touch screen and the document.
//!
//! A host (Slint, Tauri, a test) feeds [`InputEvent`]s in device pixels of the canvas view and gets an
//! [`Update`] back that says what changed. The session owns the `Editor` (undo history), the `Camera`
//! and the `Selection`, and exposes what the renderer needs to draw a frame ([`EditorSession::render`]).
//!
//! Gestures (select tool): tap selects, double tap selects the deepest node (and asks to edit text),
//! dragging a selected or untouched node moves it, dragging a handle resizes, dragging empty canvas
//! draws a marquee, two fingers pinch-zoom and pan. The hand tool pans with one finger.
//! Every drag is one undo step.
mod input;
mod session;

pub use input::{GestureConfig, InputEvent, PointerId, Tool};
pub use session::{EditorSession, Update, ViewState};

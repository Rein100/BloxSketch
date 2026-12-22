// Rust 2021 | crates/app/src/orientation/mod.rs | screen orientation requests for design mode | all targets
//! Design mode wants landscape, the home screen portrait. The app asks through [`OrientationControl`];
//! the Android implementation (`activity`, JNI) calls `Activity.setRequestedOrientation`, every other
//! host uses [`NoOrientation`] (a desktop window is resized by the user).
use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

#[cfg(feature = "jni-orientation")]
pub mod activity;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenOrientation {
    Portrait,
    Landscape,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrientationError(pub String);

impl fmt::Display for OrientationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "screen orientation request failed: {}", self.0)
    }
}

impl std::error::Error for OrientationError {}

pub trait OrientationControl {
    fn request(&self, orientation: ScreenOrientation) -> Result<(), OrientationError>;
}

/// Desktop and tests without a rotating screen: requests are accepted and ignored.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoOrientation;

impl OrientationControl for NoOrientation {
    fn request(&self, _orientation: ScreenOrientation) -> Result<(), OrientationError> {
        Ok(())
    }
}

/// Remembers every request; the clones share one log. For tests and for hosts that want to observe
/// what the app asked for.
#[derive(Debug, Clone, Default)]
pub struct RecordingOrientation {
    requests: Rc<RefCell<Vec<ScreenOrientation>>>,
    fail_with: Option<String>,
}

impl RecordingOrientation {
    pub fn new() -> RecordingOrientation {
        RecordingOrientation::default()
    }

    /// Every request fails with `message` (it is still recorded).
    pub fn failing(message: &str) -> RecordingOrientation {
        RecordingOrientation {
            fail_with: Some(message.to_string()),
            ..RecordingOrientation::default()
        }
    }

    pub fn requests(&self) -> Vec<ScreenOrientation> {
        self.requests.borrow().clone()
    }
}

impl OrientationControl for RecordingOrientation {
    fn request(&self, orientation: ScreenOrientation) -> Result<(), OrientationError> {
        self.requests.borrow_mut().push(orientation);
        match &self.fail_with {
            Some(message) => Err(OrientationError(message.clone())),
            None => Ok(()),
        }
    }
}

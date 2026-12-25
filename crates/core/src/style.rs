// Rust 2021 | crates/core/src/style.rs | fills and strokes | all targets
use serde::{Deserialize, Serialize};

use crate::color::Rgba;

/// Roblox ColorSequence keypoint limit (documented by Roblox, not measured here).
pub const MAX_GRADIENT_STOPS: usize = 20;
pub const MAX_STROKE_THICKNESS: f32 = 1000.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    /// 0.0..=1.0 along the gradient line.
    pub pos: f32,
    pub color: Rgba,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Fill {
    #[default]
    None,
    Solid {
        color: Rgba,
    },
    /// `angle_deg` follows Roblox UIGradient.Rotation: 0 = left to right, 90 = top to bottom.
    LinearGradient {
        angle_deg: f32,
        stops: Vec<GradientStop>,
    },
}

impl Fill {
    pub fn solid(color: Rgba) -> Fill {
        Fill::Solid { color }
    }

    pub fn validate(&self) -> Result<(), String> {
        let Fill::LinearGradient { angle_deg, stops } = self else {
            return Ok(());
        };
        if !angle_deg.is_finite() {
            return Err("gradient angle must be finite".into());
        }
        if stops.len() < 2 || stops.len() > MAX_GRADIENT_STOPS {
            return Err(format!(
                "gradient needs 2..={MAX_GRADIENT_STOPS} stops, got {}",
                stops.len()
            ));
        }
        let mut previous = 0.0_f32;
        for stop in stops {
            if !stop.pos.is_finite() || !(0.0..=1.0).contains(&stop.pos) {
                return Err("gradient stop positions must be within 0..=1".into());
            }
            if stop.pos < previous {
                return Err("gradient stops must be in ascending order".into());
            }
            previous = stop.pos;
        }
        // Roblox ColorSequence rule: first keypoint at 0, last at 1.
        let first = stops.first().map_or(0.0, |s| s.pos);
        let last = stops.last().map_or(1.0, |s| s.pos);
        if first > 1e-6 || last < 1.0 - 1e-6 {
            return Err("gradient must start at 0 and end at 1".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrokeAlign {
    #[default]
    Inside,
    Center,
    Outside,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub color: Rgba,
    pub thickness: f32,
    #[serde(default)]
    pub align: StrokeAlign,
}

impl Stroke {
    pub fn new(color: Rgba, thickness: f32) -> Self {
        Self {
            color,
            thickness,
            align: StrokeAlign::Inside,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.thickness.is_finite() || !(0.0..=MAX_STROKE_THICKNESS).contains(&self.thickness) {
            return Err(format!(
                "stroke thickness must be within 0..={MAX_STROKE_THICKNESS}"
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(pos: f32) -> GradientStop {
        GradientStop {
            pos,
            color: Rgba::BLACK,
        }
    }

    #[test]
    fn gradient_rules() {
        let ok = Fill::LinearGradient {
            angle_deg: 90.0,
            stops: vec![stop(0.0), stop(0.4), stop(1.0)],
        };
        assert!(ok.validate().is_ok());

        let one_stop = Fill::LinearGradient {
            angle_deg: 0.0,
            stops: vec![stop(0.0)],
        };
        assert!(one_stop.validate().is_err());

        let unordered = Fill::LinearGradient {
            angle_deg: 0.0,
            stops: vec![stop(0.0), stop(0.8), stop(0.5), stop(1.0)],
        };
        assert!(unordered.validate().is_err());

        let not_anchored = Fill::LinearGradient {
            angle_deg: 0.0,
            stops: vec![stop(0.1), stop(1.0)],
        };
        assert!(not_anchored.validate().is_err());

        let nan = Fill::LinearGradient {
            angle_deg: f32::NAN,
            stops: vec![stop(0.0), stop(1.0)],
        };
        assert!(nan.validate().is_err());
    }

    #[test]
    fn stroke_thickness_is_bounded() {
        assert!(Stroke::new(Rgba::BLACK, 2.0).validate().is_ok());
        assert!(Stroke::new(Rgba::BLACK, -1.0).validate().is_err());
        assert!(Stroke::new(Rgba::BLACK, f32::INFINITY).validate().is_err());
    }
}

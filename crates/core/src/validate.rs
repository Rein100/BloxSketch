// Rust 2021 | crates/core/src/validate.rs | node-level value checks shared by commands and loading | all targets
use std::collections::BTreeMap;

use crate::assets::Asset;
use crate::error::ModelError;
use crate::geometry::MAX_COORD;
use crate::node::{AutoLayout, Node, NodeKind, TextData};

pub const MAX_NAME_LEN: usize = 100;
pub const MAX_TEXT_BYTES: usize = 10_000;
pub const MAX_FONT_SIZE: f32 = 1000.0;
pub const MAX_LINE_HEIGHT: f32 = 10.0;

fn invalid(message: impl Into<String>) -> ModelError {
    ModelError::InvalidValue(message.into())
}

pub fn check_name(name: &str) -> Result<(), ModelError> {
    if name.chars().count() > MAX_NAME_LEN {
        return Err(invalid(format!(
            "name is longer than {MAX_NAME_LEN} characters"
        )));
    }
    Ok(())
}

pub fn check_opacity(value: f32) -> Result<(), ModelError> {
    if value.is_finite() && (0.0..=1.0).contains(&value) {
        Ok(())
    } else {
        Err(invalid("opacity must be within 0..=1"))
    }
}

pub fn check_length(label: &str, value: f32) -> Result<(), ModelError> {
    if value.is_finite() && (0.0..=MAX_COORD).contains(&value) {
        Ok(())
    } else {
        Err(invalid(format!("{label} must be within 0..={MAX_COORD}")))
    }
}

pub fn check_text(text: &TextData) -> Result<(), ModelError> {
    if text.content.len() > MAX_TEXT_BYTES {
        return Err(invalid(format!(
            "text is longer than {MAX_TEXT_BYTES} bytes"
        )));
    }
    if text.font_family.is_empty() || text.font_family.chars().count() > MAX_NAME_LEN {
        return Err(invalid("font family must be 1..=100 characters"));
    }
    if !(100..=900).contains(&text.font_weight) {
        return Err(invalid("font weight must be within 100..=900"));
    }
    if !text.size.is_finite() || text.size <= 0.0 || text.size > MAX_FONT_SIZE {
        return Err(invalid(format!(
            "font size must be within (0, {MAX_FONT_SIZE}]"
        )));
    }
    if !text.line_height.is_finite()
        || text.line_height <= 0.0
        || text.line_height > MAX_LINE_HEIGHT
    {
        return Err(invalid(format!(
            "line height must be within (0, {MAX_LINE_HEIGHT}]"
        )));
    }
    Ok(())
}

pub fn check_kind(kind: &NodeKind, assets: &BTreeMap<String, Asset>) -> Result<(), ModelError> {
    match kind {
        NodeKind::Text(text) | NodeKind::Button(text) => check_text(text),
        NodeKind::Image(image) => {
            if assets.contains_key(&image.asset) {
                Ok(())
            } else {
                Err(ModelError::NoSuchAsset(image.asset.clone()))
            }
        }
        NodeKind::Frame | NodeKind::Rectangle | NodeKind::Ellipse => Ok(()),
    }
}

pub fn check_auto_layout(layout: &AutoLayout) -> Result<(), ModelError> {
    check_length("spacing", layout.spacing)?;
    check_length("padding left", layout.padding.left)?;
    check_length("padding top", layout.padding.top)?;
    check_length("padding right", layout.padding.right)?;
    check_length("padding bottom", layout.padding.bottom)
}

/// Everything that can be checked on one node without looking at the rest of the tree.
pub fn check_node(node: &Node, assets: &BTreeMap<String, Asset>) -> Result<(), ModelError> {
    check_name(&node.name)?;
    if !node.rect.is_valid() {
        return Err(invalid(format!(
            "rectangle of node {} is not valid",
            node.id
        )));
    }
    check_opacity(node.opacity)?;
    check_length("corner radius", node.corner_radius)?;
    node.fill.validate().map_err(ModelError::InvalidValue)?;
    if let Some(stroke) = &node.stroke {
        stroke.validate().map_err(ModelError::InvalidValue)?;
    }
    check_kind(&node.kind, assets)?;
    if let Some(layout) = &node.auto_layout {
        if !node.kind.is_container() {
            return Err(invalid("auto layout is only valid on frames"));
        }
        check_auto_layout(layout)?;
    }
    if !node.kind.is_container() && !node.children.is_empty() {
        return Err(ModelError::NotAContainer(node.id));
    }
    Ok(())
}

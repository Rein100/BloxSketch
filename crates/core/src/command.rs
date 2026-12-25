// Rust 2021 | crates/core/src/command.rs | undoable edit commands and property patches | all targets
use std::collections::BTreeMap;
use std::mem::{discriminant, replace};

use crate::assets::Asset;
use crate::error::ModelError;
use crate::geometry::Rect;
use crate::node::{AutoLayout, Constraints, Node, NodeId, NodeKind, Sizing};
use crate::style::{Fill, Stroke};
use crate::validate::{check_auto_layout, check_kind, check_length, check_name, check_opacity};

/// A node and all of its descendants in pre-order; `nodes[0]` is the subtree root.
#[derive(Debug, Clone, PartialEq)]
pub struct Subtree {
    pub nodes: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// `index` is the position in the parent's child list (or the screen list when `parent` is None).
    Insert {
        parent: Option<NodeId>,
        index: usize,
        subtree: Subtree,
    },
    Remove {
        id: NodeId,
    },
    /// `index` is the position in the new parent's list after the node has been taken out.
    Reparent {
        id: NodeId,
        new_parent: Option<NodeId>,
        index: usize,
    },
    Set {
        id: NodeId,
        change: PropChange,
    },
    /// Applied in order; all-or-nothing.
    Batch(Vec<Command>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PropChange {
    Name(String),
    Rect(Rect),
    Visible(bool),
    Locked(bool),
    Opacity(f32),
    Fill(Fill),
    Stroke(Option<Stroke>),
    CornerRadius(f32),
    ClipsContent(bool),
    Constraints(Constraints),
    Sizing(Sizing),
    AutoLayout(Option<AutoLayout>),
    /// Replaces the kind's payload (text content, image scale, ...); the variant itself cannot change.
    Kind(NodeKind),
}

impl PropChange {
    /// Applies the change after validating it and returns the change that undoes it.
    pub(crate) fn apply_to(
        &self,
        node: &mut Node,
        assets: &BTreeMap<String, Asset>,
    ) -> Result<PropChange, ModelError> {
        Ok(match self {
            PropChange::Name(value) => {
                check_name(value)?;
                PropChange::Name(replace(&mut node.name, value.clone()))
            }
            PropChange::Rect(value) => {
                if !value.is_valid() {
                    return Err(ModelError::InvalidValue(
                        "rectangle must be finite, within range and have non-negative size".into(),
                    ));
                }
                PropChange::Rect(replace(&mut node.rect, *value))
            }
            PropChange::Visible(value) => PropChange::Visible(replace(&mut node.visible, *value)),
            PropChange::Locked(value) => PropChange::Locked(replace(&mut node.locked, *value)),
            PropChange::Opacity(value) => {
                check_opacity(*value)?;
                PropChange::Opacity(replace(&mut node.opacity, *value))
            }
            PropChange::Fill(value) => {
                value.validate().map_err(ModelError::InvalidValue)?;
                PropChange::Fill(replace(&mut node.fill, value.clone()))
            }
            PropChange::Stroke(value) => {
                if let Some(stroke) = value {
                    stroke.validate().map_err(ModelError::InvalidValue)?;
                }
                PropChange::Stroke(replace(&mut node.stroke, value.clone()))
            }
            PropChange::CornerRadius(value) => {
                check_length("corner radius", *value)?;
                PropChange::CornerRadius(replace(&mut node.corner_radius, *value))
            }
            PropChange::ClipsContent(value) => {
                PropChange::ClipsContent(replace(&mut node.clips_content, *value))
            }
            PropChange::Constraints(value) => {
                PropChange::Constraints(replace(&mut node.constraints, *value))
            }
            PropChange::Sizing(value) => PropChange::Sizing(replace(&mut node.sizing, *value)),
            PropChange::AutoLayout(value) => {
                if let Some(layout) = value {
                    if !node.kind.is_container() {
                        return Err(ModelError::InvalidValue(
                            "auto layout is only valid on frames".into(),
                        ));
                    }
                    check_auto_layout(layout)?;
                }
                PropChange::AutoLayout(replace(&mut node.auto_layout, *value))
            }
            PropChange::Kind(value) => {
                if discriminant(value) != discriminant(&node.kind) {
                    return Err(ModelError::KindChange(node.id));
                }
                check_kind(value, assets)?;
                PropChange::Kind(replace(&mut node.kind, value.clone()))
            }
        })
    }
}

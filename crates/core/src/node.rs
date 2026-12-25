// Rust 2021 | crates/core/src/node.rs | scene-graph node types and builders | all targets
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::color::Rgba;
use crate::geometry::Rect;
use crate::style::{Fill, Stroke};

/// Identifier of a node inside one document. `0` is never a real id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(pub u64);

impl NodeId {
    /// Carried by nodes that have not been inserted into a document yet.
    pub const UNASSIGNED: NodeId = NodeId(0);
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// Figma-style horizontal constraint: how a child follows its parent when the parent is resized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HConstraint {
    #[default]
    Left,
    Right,
    Center,
    LeftRight,
    Scale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VConstraint {
    #[default]
    Top,
    Bottom,
    Center,
    TopBottom,
    Scale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Constraints {
    #[serde(default)]
    pub horizontal: HConstraint,
    #[serde(default)]
    pub vertical: VConstraint,
}

impl Constraints {
    pub const fn new(horizontal: HConstraint, vertical: VConstraint) -> Self {
        Self {
            horizontal,
            vertical,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeMode {
    /// Use the stored width/height.
    #[default]
    Fixed,
    /// Shrink to content (auto-layout frames and text).
    Hug,
    /// Share the free space of an auto-layout parent.
    Fill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Sizing {
    #[serde(default)]
    pub horizontal: SizeMode,
    #[serde(default)]
    pub vertical: SizeMode,
}

impl Sizing {
    pub const FIXED: Sizing = Sizing {
        horizontal: SizeMode::Fixed,
        vertical: SizeMode::Fixed,
    };

    pub const fn new(horizontal: SizeMode, vertical: SizeMode) -> Self {
        Self {
            horizontal,
            vertical,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Horizontal,
    #[default]
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MainAlign {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossAlign {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Padding {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Padding {
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn all(value: f32) -> Self {
        Self::new(value, value, value, value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoLayout {
    pub direction: Direction,
    pub spacing: f32,
    pub padding: Padding,
    pub main_align: MainAlign,
    pub cross_align: CrossAlign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlignH {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlignV {
    #[default]
    Top,
    Center,
    Bottom,
}

/// Default family; a Roblox font name so the export maps 1:1.
pub const DEFAULT_FONT_FAMILY: &str = "Gotham";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextData {
    pub content: String,
    pub font_family: String,
    /// CSS-style weight, 100..=900.
    pub font_weight: u16,
    #[serde(default)]
    pub italic: bool,
    /// Pixels.
    pub size: f32,
    pub color: Rgba,
    #[serde(default)]
    pub align_h: TextAlignH,
    #[serde(default)]
    pub align_v: TextAlignV,
    /// Multiplier of the font's natural line height (1.0 = natural).
    #[serde(default = "default_line_height")]
    pub line_height: f32,
    #[serde(default)]
    pub wrap: bool,
}

fn default_line_height() -> f32 {
    1.0
}

impl TextData {
    pub fn new(content: impl Into<String>, size: f32, color: Rgba) -> Self {
        Self {
            content: content.into(),
            font_family: DEFAULT_FONT_FAMILY.to_owned(),
            font_weight: 400,
            italic: false,
            size,
            color,
            align_h: TextAlignH::Left,
            align_v: TextAlignV::Top,
            line_height: 1.0,
            wrap: false,
        }
    }

    pub fn weight(mut self, weight: u16) -> Self {
        self.font_weight = weight;
        self
    }

    pub fn align(mut self, horizontal: TextAlignH, vertical: TextAlignV) -> Self {
        self.align_h = horizontal;
        self.align_v = vertical;
        self
    }

    pub fn wrapped(mut self, wrap: bool) -> Self {
        self.wrap = wrap;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageScale {
    Stretch,
    Fit,
    #[default]
    Crop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageData {
    /// File name of an asset stored in the document (e.g. `logo.png`).
    pub asset: String,
    #[serde(default)]
    pub scale: ImageScale,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<Rgba>,
}

impl ImageData {
    pub fn new(asset: impl Into<String>) -> Self {
        Self {
            asset: asset.into(),
            scale: ImageScale::Crop,
            tint: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum NodeKind {
    Frame,
    Rectangle,
    Ellipse,
    Text(TextData),
    Button(TextData),
    Image(ImageData),
}

impl NodeKind {
    /// Only frames can hold children.
    pub fn is_container(&self) -> bool {
        matches!(self, NodeKind::Frame)
    }

    pub fn label(&self) -> &'static str {
        match self {
            NodeKind::Frame => "frame",
            NodeKind::Rectangle => "rectangle",
            NodeKind::Ellipse => "ellipse",
            NodeKind::Text(_) => "text",
            NodeKind::Button(_) => "button",
            NodeKind::Image(_) => "image",
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_opacity() -> f32 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub name: String,
    pub kind: NodeKind,
    pub parent: Option<NodeId>,
    /// Back-to-front: the last child is drawn on top.
    pub children: Vec<NodeId>,
    /// Relative to the parent's top-left corner (canvas coordinates for screens).
    pub rect: Rect,
    #[serde(default)]
    pub constraints: Constraints,
    #[serde(default)]
    pub sizing: Sizing,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    /// Applies to this node's own paint (fill, stroke, text, image), not to its children.
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub fill: Fill,
    #[serde(default)]
    pub stroke: Option<Stroke>,
    /// Uniform corner radius in pixels (Roblox UICorner has a single radius).
    #[serde(default)]
    pub corner_radius: f32,
    #[serde(default)]
    pub clips_content: bool,
    #[serde(default)]
    pub auto_layout: Option<AutoLayout>,
}

impl Node {
    pub fn new(name: impl Into<String>, kind: NodeKind, rect: Rect) -> Self {
        Self {
            id: NodeId::UNASSIGNED,
            name: name.into(),
            kind,
            parent: None,
            children: Vec::new(),
            rect,
            constraints: Constraints::default(),
            sizing: Sizing::default(),
            visible: true,
            locked: false,
            opacity: 1.0,
            fill: Fill::None,
            stroke: None,
            corner_radius: 0.0,
            clips_content: false,
            auto_layout: None,
        }
    }

    pub fn frame(name: impl Into<String>, rect: Rect) -> Self {
        Self::new(name, NodeKind::Frame, rect)
    }

    pub fn rectangle(name: impl Into<String>, rect: Rect) -> Self {
        Self::new(name, NodeKind::Rectangle, rect)
    }

    pub fn ellipse(name: impl Into<String>, rect: Rect) -> Self {
        Self::new(name, NodeKind::Ellipse, rect)
    }

    pub fn text(name: impl Into<String>, rect: Rect, text: TextData) -> Self {
        Self::new(name, NodeKind::Text(text), rect)
    }

    pub fn button(name: impl Into<String>, rect: Rect, text: TextData) -> Self {
        Self::new(name, NodeKind::Button(text), rect)
    }

    pub fn image(name: impl Into<String>, rect: Rect, image: ImageData) -> Self {
        Self::new(name, NodeKind::Image(image), rect)
    }

    pub fn with_fill(mut self, fill: Fill) -> Self {
        self.fill = fill;
        self
    }

    pub fn with_solid(self, color: Rgba) -> Self {
        self.with_fill(Fill::solid(color))
    }

    pub fn with_stroke(mut self, stroke: Stroke) -> Self {
        self.stroke = Some(stroke);
        self
    }

    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = radius;
        self
    }

    pub fn with_constraints(mut self, constraints: Constraints) -> Self {
        self.constraints = constraints;
        self
    }

    pub fn with_sizing(mut self, sizing: Sizing) -> Self {
        self.sizing = sizing;
        self
    }

    pub fn with_auto_layout(mut self, layout: AutoLayout) -> Self {
        self.auto_layout = Some(layout);
        self
    }

    pub fn with_clips(mut self, clips: bool) -> Self {
        self.clips_content = clips;
        self
    }

    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    pub fn hidden(mut self) -> Self {
        self.visible = false;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_frames_are_containers() {
        assert!(NodeKind::Frame.is_container());
        assert!(!NodeKind::Rectangle.is_container());
        assert!(!NodeKind::Ellipse.is_container());
        let text = TextData::new("x", 12.0, Rgba::BLACK);
        assert!(!NodeKind::Text(text.clone()).is_container());
        assert!(!NodeKind::Button(text).is_container());
        assert!(!NodeKind::Image(ImageData::new("a.png")).is_container());
    }

    #[test]
    fn node_json_round_trips_with_defaults_filled_in() {
        let node = Node::text(
            "Label",
            Rect::new(1.0, 2.0, 3.0, 4.0),
            TextData::new("hi", 14.0, Rgba::WHITE).weight(700),
        )
        .with_corner_radius(4.0);
        let json = serde_json::to_string(&node).unwrap();
        let back: Node = serde_json::from_str(&json).unwrap();
        assert_eq!(back, node);

        // A minimal file written by an older version (fields with defaults missing) still loads.
        let minimal = r##"{"id":7,"name":"R","kind":{"type":"rectangle"},"parent":null,
            "children":[],"rect":{"x":0,"y":0,"w":5,"h":5}}"##;
        let loaded: Node = serde_json::from_str(minimal).unwrap();
        assert!(loaded.visible);
        assert_eq!(loaded.opacity, 1.0);
        assert_eq!(loaded.constraints, Constraints::default());
    }
}

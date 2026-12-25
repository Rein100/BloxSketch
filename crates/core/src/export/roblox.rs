// Rust 2021 | crates/core/src/export/roblox.rs | maps the scene graph to Roblox GuiObject values (UDim2, anchors, transparencies) | all targets
use std::collections::{BTreeSet, HashSet};
use std::fmt;

use crate::document::Document;
use crate::error::ExportError;
use crate::geometry::Size;
use crate::layout::{effective_sizing, h_axis, v_axis, AxisKind};
use crate::node::{
    AutoLayout, CrossAlign, Direction, ImageData, ImageScale, MainAlign, Node, NodeId, NodeKind,
    SizeMode, Sizing, TextAlignH, TextAlignV, TextData,
};
use crate::style::{Fill, StrokeAlign};

use super::schema::{
    round2, round4, ExportAsset, ExportBackground, ExportFile, ExportGradient, ExportGradientStop,
    ExportImage, ExportLayout, ExportNode, ExportPadding, ExportScreen, ExportSize, ExportStroke,
    ExportText, ScreenGuiSettings, UDim, UDim2, FORMAT_NAME, FORMAT_VERSION,
};

const MAX_EXPORT_NAME_LEN: usize = 100;
/// A design.json above this size is flagged (about 50k tokens by the bytes/4 rule of thumb;
/// a heuristic, not a measured limit of any particular AI service).
pub const LARGE_JSON_BYTES: usize = 200_000;

#[derive(Debug, Clone, PartialEq)]
pub struct ExportWarning {
    /// Slash-separated path of node names, e.g. `Login/LoginButton`.
    pub path: String,
    pub message: String,
}

impl fmt::Display for ExportWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

#[derive(Debug)]
pub struct DesignBuild {
    pub file: ExportFile,
    /// Screens in the same order as `file.screens`.
    pub screen_ids: Vec<NodeId>,
    pub warnings: Vec<ExportWarning>,
    pub node_count: usize,
    /// Asset file names referenced by the exported screens.
    pub used_assets: BTreeSet<String>,
}

/// Converts the selected screens (all when `screens` is `None`) into the design.json structure.
pub fn build_design_file(
    doc: &Document,
    screens: Option<&[NodeId]>,
    ignore_gui_inset: bool,
) -> Result<DesignBuild, ExportError> {
    if let Some(selection) = screens {
        if let Some(bad) = selection.iter().find(|id| !doc.roots().contains(id)) {
            return Err(ExportError::UnknownScreen(*bad));
        }
    }
    let selected: Vec<NodeId> = doc
        .roots()
        .iter()
        .copied()
        .filter(|id| screens.is_none_or(|s| s.contains(id)))
        .collect();
    if selected.is_empty() {
        return Err(ExportError::NoScreens);
    }

    let names = unique_names(
        selected
            .iter()
            .filter_map(|id| doc.node(*id))
            .map(|n| (n.name.as_str(), n.kind.label())),
    );

    let mut builder = Builder {
        doc,
        warnings: Vec::new(),
        node_count: 0,
        used_assets: BTreeSet::new(),
        reported_assets: BTreeSet::new(),
    };
    let mut exported = Vec::new();
    let mut screen_ids = Vec::new();
    for (id, name) in selected.iter().zip(names) {
        if let Some(screen) = builder.export_screen(*id, name) {
            exported.push(screen);
            screen_ids.push(*id);
        }
    }

    let assets = builder
        .used_assets
        .iter()
        .filter_map(|name| doc.asset(name))
        .map(|asset| ExportAsset {
            file: format!("assets/{}", asset.name),
            width: asset.width,
            height: asset.height,
            roblox_asset_id: asset.roblox_asset_id,
        })
        .collect();
    let notes = builder.warnings.iter().map(ToString::to_string).collect();

    Ok(DesignBuild {
        file: ExportFile {
            format: FORMAT_NAME,
            version: FORMAT_VERSION,
            project: doc.name().to_owned(),
            target: "roblox-screengui",
            screen_gui: ScreenGuiSettings {
                reset_on_spawn: false,
                z_index_behavior: "Sibling",
                ignore_gui_inset,
            },
            assets,
            screens: exported,
            notes,
        },
        screen_ids,
        warnings: builder.warnings,
        node_count: builder.node_count,
        used_assets: builder.used_assets,
    })
}

/// Sanitised, non-empty names that are unique within one list; `fallback` is used for blank names.
pub(crate) fn unique_names<'a>(items: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<String> {
    let mut used: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for (name, fallback) in items {
        let cleaned: String = name
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let trimmed = cleaned.trim();
        let base: String = if trimmed.is_empty() {
            fallback
        } else {
            trimmed
        }
        .chars()
        .take(MAX_EXPORT_NAME_LEN)
        .collect();
        let mut candidate = base.clone();
        let mut counter = 2_u32;
        while !used.insert(candidate.clone()) {
            candidate = format!("{base}_{counter}");
            counter += 1;
        }
        out.push(candidate);
    }
    out
}

#[derive(Clone, Copy)]
struct ParentCtx {
    size: Size,
    auto: Option<AutoLayout>,
    /// Which axes (x, y) of the parent size to content.
    hug: (bool, bool),
}

struct Builder<'a> {
    doc: &'a Document,
    warnings: Vec<ExportWarning>,
    node_count: usize,
    used_assets: BTreeSet<String>,
    reported_assets: BTreeSet<String>,
}

impl Builder<'_> {
    fn warn(&mut self, path: &str, message: impl Into<String>) {
        self.warnings.push(ExportWarning {
            path: path.to_owned(),
            message: message.into(),
        });
    }

    fn export_screen(&mut self, id: NodeId, name: String) -> Option<ExportScreen> {
        let node = self.doc.node(id)?;
        let root = self.export_node(id, None, 0, name.clone(), &name)?;
        Some(ExportScreen {
            name,
            design_size: ExportSize {
                width: round2(node.rect.w),
                height: round2(node.rect.h),
            },
            preview: None,
            root,
        })
    }

    fn export_node(
        &mut self,
        id: NodeId,
        parent: Option<ParentCtx>,
        index: usize,
        name: String,
        path: &str,
    ) -> Option<ExportNode> {
        let doc = self.doc;
        let node = doc.node(id)?;
        self.node_count += 1;
        let eff = effective_sizing(doc, node);
        self.lint(node, eff, path);

        let geometry = geometry(node, eff, parent, index);
        let (background, gradient) = background(node);
        let class = match node.kind {
            NodeKind::Frame | NodeKind::Rectangle | NodeKind::Ellipse => "Frame",
            NodeKind::Text(_) => "TextLabel",
            NodeKind::Button(_) => "TextButton",
            NodeKind::Image(_) => "ImageLabel",
        };
        let corner_radius = match node.kind {
            NodeKind::Ellipse => Some(UDim::new(0.5, 0.0)),
            _ if node.corner_radius > 0.0 => Some(UDim::offset_only(node.corner_radius)),
            _ => None,
        };
        let stroke = node
            .stroke
            .as_ref()
            .filter(|s| s.thickness > 0.0)
            .map(|s| ExportStroke {
                color: rgb(s.color.r, s.color.g, s.color.b),
                thickness: round2(s.thickness),
                transparency: transparency(s.color.a, node.opacity),
                apply_stroke_mode: "Border",
                align: match s.align {
                    StrokeAlign::Inside => "inside",
                    StrokeAlign::Center => "center",
                    StrokeAlign::Outside => "outside",
                },
            });
        let layout = node
            .auto_layout
            .as_ref()
            .filter(|_| node.kind.is_container())
            .map(export_layout);
        let text = match &node.kind {
            NodeKind::Text(t) | NodeKind::Button(t) => Some(export_text(t, node.opacity)),
            _ => None,
        };
        let image = match &node.kind {
            NodeKind::Image(i) => self.export_image(i, node.opacity, path),
            _ => None,
        };

        let kids: Vec<&Node> = node.children.iter().filter_map(|c| doc.node(*c)).collect();
        let names = unique_names(kids.iter().map(|k| (k.name.as_str(), k.kind.label())));
        let context = ParentCtx {
            size: node.rect.size(),
            auto: node.auto_layout.filter(|_| node.kind.is_container()),
            hug: (
                eff.horizontal == SizeMode::Hug,
                eff.vertical == SizeMode::Hug,
            ),
        };
        let mut children = Vec::with_capacity(kids.len());
        for (position, (kid, kid_name)) in kids.iter().zip(names).enumerate() {
            let kid_path = format!("{path}/{kid_name}");
            if let Some(exported) =
                self.export_node(kid.id, Some(context), position, kid_name, &kid_path)
            {
                children.push(exported);
            }
        }

        Some(ExportNode {
            name,
            class,
            visible: node.visible,
            anchor_point: geometry.anchor,
            position: geometry.position,
            size: geometry.size,
            automatic_size: geometry.automatic,
            layout_order: geometry.layout_order,
            z_index: index as u32 + 1,
            flex: geometry.flex,
            background,
            corner_radius,
            stroke,
            gradient,
            clips_descendants: node.clips_content,
            layout,
            text,
            image,
            children,
        })
    }

    fn lint(&mut self, node: &Node, eff: Sizing, path: &str) {
        let flat_width = node.rect.w <= 0.0 && eff.horizontal == SizeMode::Fixed;
        let flat_height = node.rect.h <= 0.0 && eff.vertical == SizeMode::Fixed;
        if flat_width || flat_height {
            self.warn(path, "has zero width or height and will not be visible");
        }
        if let NodeKind::Text(text) | NodeKind::Button(text) = &node.kind {
            if text.content.trim().is_empty() {
                self.warn(path, "text is empty");
            }
        }
    }

    fn export_image(&mut self, image: &ImageData, opacity: f32, path: &str) -> Option<ExportImage> {
        let doc = self.doc;
        let Some(asset) = doc.asset(&image.asset) else {
            self.warn(
                path,
                format!("image asset '{}' is missing from the project", image.asset),
            );
            return None;
        };
        self.used_assets.insert(asset.name.clone());
        if asset.roblox_asset_id.is_none() && self.reported_assets.insert(asset.name.clone()) {
            self.warn(
                path,
                format!(
                    "asset '{}' has no Roblox asset id yet; upload it to Roblox and record the id, or the script needs a placeholder",
                    asset.name
                ),
            );
        }
        Some(ExportImage {
            file: format!("assets/{}", asset.name),
            width: asset.width,
            height: asset.height,
            asset_id: asset.roblox_asset_id,
            asset_url: asset.roblox_url(),
            scale_type: match image.scale {
                ImageScale::Stretch => "Stretch",
                ImageScale::Fit => "Fit",
                ImageScale::Crop => "Crop",
            },
            tint: image.tint.map(|c| rgb(c.r, c.g, c.b)),
            transparency: transparency(255, opacity),
        })
    }
}

fn rgb(r: u8, g: u8, b: u8) -> [u8; 3] {
    [r, g, b]
}

/// Roblox transparency (0 = opaque) from an 8-bit alpha and the node's opacity.
fn transparency(alpha: u8, opacity: f32) -> f32 {
    round4((1.0 - (f32::from(alpha) / 255.0) * opacity).clamp(0.0, 1.0))
}

fn background(node: &Node) -> (ExportBackground, Option<ExportGradient>) {
    match &node.fill {
        Fill::None => (
            ExportBackground {
                color: [255, 255, 255],
                transparency: 1.0,
            },
            None,
        ),
        Fill::Solid { color } => (
            ExportBackground {
                color: rgb(color.r, color.g, color.b),
                transparency: transparency(color.a, node.opacity),
            },
            None,
        ),
        // UIGradient multiplies the background colour, so the base must be white.
        Fill::LinearGradient { angle_deg, stops } => (
            ExportBackground {
                color: [255, 255, 255],
                transparency: transparency(255, node.opacity),
            },
            Some(ExportGradient {
                angle_deg: round2(*angle_deg),
                stops: stops
                    .iter()
                    .map(|stop| ExportGradientStop {
                        pos: round4(stop.pos),
                        color: rgb(stop.color.r, stop.color.g, stop.color.b),
                        transparency: transparency(stop.color.a, 1.0),
                    })
                    .collect(),
            }),
        ),
    }
}

fn export_text(text: &TextData, opacity: f32) -> ExportText {
    ExportText {
        content: text.content.clone(),
        font_family: text.font_family.clone(),
        font_weight: text.font_weight,
        italic: text.italic,
        size: (text.size.round() as i32).max(1),
        color: rgb(text.color.r, text.color.g, text.color.b),
        transparency: transparency(text.color.a, opacity),
        align_x: match text.align_h {
            TextAlignH::Left => "Left",
            TextAlignH::Center => "Center",
            TextAlignH::Right => "Right",
        },
        align_y: match text.align_v {
            TextAlignV::Top => "Top",
            TextAlignV::Center => "Center",
            TextAlignV::Bottom => "Bottom",
        },
        line_height: round4(text.line_height),
        wrapped: text.wrap,
    }
}

fn export_layout(layout: &AutoLayout) -> ExportLayout {
    let horizontal = layout.direction == Direction::Horizontal;
    let main_h = match layout.main_align {
        MainAlign::Start | MainAlign::SpaceBetween => "Left",
        MainAlign::Center => "Center",
        MainAlign::End => "Right",
    };
    let main_v = match layout.main_align {
        MainAlign::Start | MainAlign::SpaceBetween => "Top",
        MainAlign::Center => "Center",
        MainAlign::End => "Bottom",
    };
    let cross_h = match layout.cross_align {
        CrossAlign::Start => "Left",
        CrossAlign::Center => "Center",
        CrossAlign::End => "Right",
    };
    let cross_v = match layout.cross_align {
        CrossAlign::Start => "Top",
        CrossAlign::Center => "Center",
        CrossAlign::End => "Bottom",
    };
    let (horizontal_alignment, vertical_alignment) = if horizontal {
        (main_h, cross_v)
    } else {
        (cross_h, main_v)
    };
    let pad = layout.padding;
    let ui_padding = ExportPadding {
        left: pad.left.round() as i32,
        top: pad.top.round() as i32,
        right: pad.right.round() as i32,
        bottom: pad.bottom.round() as i32,
    };
    let has_padding = [
        ui_padding.left,
        ui_padding.top,
        ui_padding.right,
        ui_padding.bottom,
    ]
    .iter()
    .any(|v| *v != 0);
    ExportLayout {
        fill_direction: if horizontal { "Horizontal" } else { "Vertical" },
        padding: UDim::offset_only(layout.spacing),
        horizontal_alignment,
        vertical_alignment,
        space_between: layout.main_align == MainAlign::SpaceBetween,
        ui_padding: has_padding.then_some(ui_padding),
    }
}

struct Geometry {
    anchor: [f32; 2],
    position: Option<UDim2>,
    size: UDim2,
    automatic: Option<&'static str>,
    flex: Option<&'static str>,
    layout_order: Option<u32>,
}

struct AxisSpec {
    anchor: f32,
    pos: UDim,
    size: UDim,
}

/// Position and size on one axis as Roblox anchor + UDim values for a given constraint.
fn axis_spec(kind: AxisKind, start: f32, len: f32, parent_len: f32) -> AxisSpec {
    match kind {
        AxisKind::Min => AxisSpec {
            anchor: 0.0,
            pos: UDim::offset_only(start),
            size: UDim::offset_only(len),
        },
        AxisKind::Max => AxisSpec {
            anchor: 1.0,
            pos: UDim::new(1.0, -(parent_len - (start + len))),
            size: UDim::offset_only(len),
        },
        AxisKind::Center => AxisSpec {
            anchor: 0.5,
            pos: UDim::new(0.5, (start + len / 2.0) - parent_len / 2.0),
            size: UDim::offset_only(len),
        },
        AxisKind::Stretch => AxisSpec {
            anchor: 0.0,
            pos: UDim::offset_only(start),
            size: UDim::new(1.0, -(start + (parent_len - (start + len)))),
        },
        AxisKind::Scale if parent_len.abs() < f32::EPSILON => AxisSpec {
            anchor: 0.0,
            pos: UDim::offset_only(start),
            size: UDim::offset_only(len),
        },
        AxisKind::Scale => AxisSpec {
            anchor: 0.0,
            pos: UDim::new(start / parent_len, 0.0),
            size: UDim::new(len / parent_len, 0.0),
        },
    }
}

/// Size of a child on one axis of an auto-layout parent: (size, hugs, flex-fill).
fn list_axis(
    mode: SizeMode,
    len: f32,
    is_main: bool,
    parent_hugs_axis: bool,
) -> (UDim, bool, bool) {
    match mode {
        SizeMode::Fixed => (UDim::offset_only(len), false, false),
        SizeMode::Hug => (UDim::ZERO, true, false),
        // a parent that hugs its main axis cannot hand out free space (same rule as the editor)
        SizeMode::Fill if is_main && parent_hugs_axis => (UDim::offset_only(len), false, false),
        SizeMode::Fill if is_main => (UDim::ZERO, false, true),
        SizeMode::Fill => (UDim::new(1.0, 0.0), false, false),
    }
}

fn automatic_size(x: bool, y: bool) -> Option<&'static str> {
    match (x, y) {
        (true, true) => Some("XY"),
        (true, false) => Some("X"),
        (false, true) => Some("Y"),
        (false, false) => None,
    }
}

fn geometry(node: &Node, eff: Sizing, parent: Option<ParentCtx>, index: usize) -> Geometry {
    let rect = node.rect;
    let Some(parent) = parent else {
        // A screen's root frame fills the ScreenGui.
        return Geometry {
            anchor: [0.0, 0.0],
            position: Some(UDim2::ZERO),
            size: UDim2::FULL,
            automatic: None,
            flex: None,
            layout_order: None,
        };
    };

    if let Some(layout) = parent.auto {
        let horizontal = layout.direction == Direction::Horizontal;
        let (size_x, auto_x, flex_x) = list_axis(eff.horizontal, rect.w, horizontal, parent.hug.0);
        let (size_y, auto_y, flex_y) = list_axis(eff.vertical, rect.h, !horizontal, parent.hug.1);
        return Geometry {
            anchor: [0.0, 0.0],
            position: None,
            size: UDim2::from_axes(size_x, size_y),
            automatic: automatic_size(auto_x, auto_y),
            flex: (flex_x || flex_y).then_some("fill"),
            layout_order: Some(index as u32),
        };
    }

    let x = axis_spec(
        h_axis(node.constraints.horizontal),
        rect.x,
        rect.w,
        parent.size.w,
    );
    let y = axis_spec(
        v_axis(node.constraints.vertical),
        rect.y,
        rect.h,
        parent.size.h,
    );
    let auto_x = eff.horizontal == SizeMode::Hug;
    let auto_y = eff.vertical == SizeMode::Hug;
    Geometry {
        anchor: [x.anchor, y.anchor],
        position: Some(UDim2::from_axes(x.pos, y.pos)),
        size: UDim2::from_axes(
            if auto_x { UDim::ZERO } else { x.size },
            if auto_y { UDim::ZERO } else { y.size },
        ),
        automatic: automatic_size(auto_x, auto_y),
        flex: None,
        layout_order: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::test_images::PNG_1X1;
    use crate::color::Rgba;
    use crate::geometry::Rect;
    use crate::node::{Constraints, HConstraint, VConstraint};
    use crate::sample::{sample_document, HOME_SCREEN, LOGIN_SCREEN};
    use serde_json::{json, Value};

    fn screen_json(doc: &Document, name: &str) -> Value {
        let id = doc
            .roots()
            .iter()
            .copied()
            .find(|id| doc.node(*id).is_some_and(|n| n.name == name))
            .unwrap();
        let build = build_design_file(doc, Some(&[id]), true).unwrap();
        serde_json::to_value(&build.file.screens[0]).unwrap()
    }

    fn child<'a>(node: &'a Value, name: &str) -> &'a Value {
        node["children"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("no child {name}"))
    }

    #[test]
    fn login_screen_maps_list_children_to_roblox_values() {
        let doc = sample_document().unwrap();
        let screen = screen_json(&doc, LOGIN_SCREEN);
        let root = &screen["root"];
        assert_eq!(
            screen["designSize"],
            json!({"width": 390.0, "height": 844.0})
        );
        assert_eq!(
            root["size"],
            json!({"xScale": 1.0, "xOffset": 0, "yScale": 1.0, "yOffset": 0})
        );
        assert_eq!(root["clipsDescendants"], true);
        assert_eq!(
            root["layout"],
            json!({
                "fillDirection": "Vertical",
                "padding": {"scale": 0.0, "offset": 16},
                "horizontalAlignment": "Center",
                "verticalAlignment": "Center",
                "spaceBetween": false,
                "uiPadding": {"left": 24, "top": 64, "right": 24, "bottom": 24}
            })
        );

        let logo = child(root, "Logo");
        assert_eq!(logo["class"], "Frame");
        assert!(
            logo.get("position").is_none(),
            "list children are placed by UIListLayout"
        );
        assert_eq!(
            logo["size"],
            json!({"xScale": 0.0, "xOffset": 96, "yScale": 0.0, "yOffset": 96})
        );
        assert_eq!(logo["cornerRadius"], json!({"scale": 0.5, "offset": 0}));
        assert_eq!(logo["layoutOrder"], 0);
        assert_eq!(logo["gradient"]["angleDeg"], 45.0);
        assert_eq!(
            logo["gradient"]["stops"][1]["color"],
            json!([203, 166, 247])
        );
        assert_eq!(
            logo["background"],
            json!({"color": [255, 255, 255], "transparency": 0.0})
        );

        // Fill width in a vertical list = scale 1; Hug height = automatic size on Y.
        let title = child(root, "Title");
        assert_eq!(title["class"], "TextLabel");
        assert_eq!(
            title["size"],
            json!({"xScale": 1.0, "xOffset": 0, "yScale": 0.0, "yOffset": 0})
        );
        assert_eq!(title["automaticSize"], "Y");
        assert_eq!(title["layoutOrder"], 1);
        assert_eq!(title["text"]["size"], 28);
        assert_eq!(title["text"]["fontWeight"], 700);
        assert_eq!(title["text"]["alignX"], "Center");
        assert_eq!(title["background"]["transparency"], 1.0);

        let button = child(root, "LoginButton");
        assert_eq!(button["class"], "TextButton");
        assert_eq!(button["cornerRadius"], json!({"scale": 0.0, "offset": 12}));

        let field = child(root, "EmailField");
        assert_eq!(field["stroke"]["thickness"], 1.0);
        assert_eq!(field["stroke"]["applyStrokeMode"], "Border");
        // a child of a plain frame uses constraints: Left + vertical Center
        let placeholder = child(field, "Placeholder");
        assert_eq!(placeholder["anchorPoint"], json!([0.0, 0.5]));
        assert_eq!(
            placeholder["position"],
            json!({"xScale": 0.0, "xOffset": 16, "yScale": 0.5, "yOffset": 0})
        );
    }

    #[test]
    fn home_screen_maps_constraints_to_anchors() {
        let doc = sample_document().unwrap();
        let root = &screen_json(&doc, HOME_SCREEN)["root"];

        let top_bar = child(root, "TopBar");
        assert_eq!(top_bar["anchorPoint"], json!([0.0, 0.0]));
        assert_eq!(
            top_bar["position"],
            json!({"xScale": 0.0, "xOffset": 0, "yScale": 0.0, "yOffset": 0})
        );
        assert_eq!(
            top_bar["size"],
            json!({"xScale": 1.0, "xOffset": 0, "yScale": 0.0, "yOffset": 96})
        );

        let card = child(root, "Card");
        assert_eq!(card["anchorPoint"], json!([0.5, 0.0]));
        assert_eq!(
            card["position"],
            json!({"xScale": 0.5, "xOffset": 0, "yScale": 0.0, "yOffset": 200})
        );
        assert_eq!(
            card["size"],
            json!({"xScale": 0.0, "xOffset": 320, "yScale": 0.0, "yOffset": 180})
        );

        let add = child(root, "AddButton");
        assert_eq!(add["anchorPoint"], json!([1.0, 1.0]));
        assert_eq!(
            add["position"],
            json!({"xScale": 1.0, "xOffset": -24, "yScale": 1.0, "yOffset": -120})
        );

        let amount = child(card, "BalanceAmount");
        assert_eq!(
            amount["size"],
            json!({"xScale": 1.0, "xOffset": -40, "yScale": 0.0, "yOffset": 40})
        );

        let nav = child(root, "BottomNav");
        assert_eq!(nav["anchorPoint"], json!([0.0, 1.0]));
        assert_eq!(nav["layout"]["fillDirection"], "Horizontal");
        assert_eq!(nav["layout"]["spaceBetween"], true);
        assert_eq!(nav["layout"]["verticalAlignment"], "Center");
        assert_eq!(nav["layout"]["horizontalAlignment"], "Left");
        assert_eq!(
            nav["layout"]["uiPadding"],
            json!({"left": 24, "top": 12, "right": 24, "bottom": 12})
        );
    }

    #[test]
    fn scale_constraints_become_scale_values() {
        let spec = axis_spec(AxisKind::Scale, 39.0, 78.0, 390.0);
        assert_eq!((spec.pos.scale, spec.pos.offset), (0.1, 0));
        assert_eq!((spec.size.scale, spec.size.offset), (0.2, 0));
        let stretch = axis_spec(AxisKind::Stretch, 10.0, 80.0, 100.0);
        assert_eq!((stretch.size.scale, stretch.size.offset), (1.0, -20));
        let degenerate = axis_spec(AxisKind::Scale, 5.0, 6.0, 0.0);
        assert_eq!((degenerate.pos.offset, degenerate.size.offset), (5, 6));
    }

    #[test]
    fn flex_fill_is_exported_on_the_main_axis_only() {
        let mut doc = Document::new("flex");
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 200.0, 200.0)).with_auto_layout(AutoLayout {
                    direction: Direction::Horizontal,
                    ..AutoLayout::default()
                }),
            )
            .unwrap();
        doc.add_node(
            Some(screen),
            None,
            Node::rectangle("Grow", Rect::new(0.0, 0.0, 10.0, 10.0))
                .with_sizing(Sizing::new(SizeMode::Fill, SizeMode::Fill)),
        )
        .unwrap();
        let root = &screen_json(&doc, "S")["root"];
        let grow = child(root, "Grow");
        assert_eq!(grow["flex"], "fill");
        assert_eq!(
            grow["size"],
            json!({"xScale": 0.0, "xOffset": 0, "yScale": 1.0, "yOffset": 0})
        );
    }

    #[test]
    fn fill_on_a_hugging_main_axis_is_exported_as_fixed() {
        let mut doc = Document::new("hug");
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 200.0, 200.0))
                    .with_sizing(Sizing::new(SizeMode::Fixed, SizeMode::Hug))
                    .with_auto_layout(AutoLayout::default()),
            )
            .unwrap();
        doc.add_node(
            Some(screen),
            None,
            Node::rectangle("Item", Rect::new(0.0, 0.0, 50.0, 40.0))
                .with_sizing(Sizing::new(SizeMode::Fixed, SizeMode::Fill)),
        )
        .unwrap();
        let item = child(&screen_json(&doc, "S")["root"], "Item").clone();
        assert!(item.get("flex").is_none());
        assert_eq!(item["size"]["yOffset"], 40);
    }

    #[test]
    fn opacity_and_alpha_fold_into_transparency() {
        let mut doc = Document::new("alpha");
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 100.0, 100.0)),
            )
            .unwrap();
        doc.add_node(
            Some(screen),
            None,
            Node::rectangle("Glass", Rect::new(0.0, 0.0, 10.0, 10.0))
                .with_solid(Rgba::rgba(10, 20, 30, 128))
                .with_opacity(0.5),
        )
        .unwrap();
        let root = &screen_json(&doc, "S")["root"];
        let glass = child(root, "Glass");
        let transparency = glass["background"]["transparency"].as_f64().unwrap();
        assert!((transparency - 0.749).abs() < 1e-3, "{transparency}");
        assert_eq!(glass["background"]["color"], json!([10, 20, 30]));
    }

    #[test]
    fn sibling_names_are_made_unique_and_never_empty() {
        let names = unique_names(
            [
                ("Box", "frame"),
                ("Box", "frame"),
                ("  ", "text"),
                ("Box_2", "frame"),
                ("\u{7}x", "frame"),
            ]
            .into_iter(),
        );
        assert_eq!(names, vec!["Box", "Box_2", "text", "Box_2_2", "x"]);
        let long = "n".repeat(300);
        assert_eq!(
            unique_names([(long.as_str(), "frame")].into_iter())[0].len(),
            MAX_EXPORT_NAME_LEN
        );
    }

    #[test]
    fn images_reference_assets_and_warn_once_without_an_id() {
        let mut doc = Document::new("img");
        let asset = doc.import_asset("logo.png", PNG_1X1.to_vec()).unwrap();
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 100.0, 100.0)),
            )
            .unwrap();
        for name in ["A", "B"] {
            doc.add_node(
                Some(screen),
                None,
                Node::image(
                    name,
                    Rect::new(0.0, 0.0, 10.0, 10.0),
                    ImageData::new(asset.clone()),
                ),
            )
            .unwrap();
        }
        let build = build_design_file(&doc, None, true).unwrap();
        assert_eq!(
            build.warnings.len(),
            1,
            "one warning per asset, not per node"
        );
        assert!(build.warnings[0].message.contains("no Roblox asset id"));
        assert_eq!(build.file.assets.len(), 1);
        assert_eq!(build.file.assets[0].file, "assets/logo.png");
        assert_eq!(build.file.notes.len(), 1);

        doc.set_roblox_asset_id("logo.png", Some(777)).unwrap();
        let build = build_design_file(&doc, None, true).unwrap();
        assert!(build.warnings.is_empty());
        let image = serde_json::to_value(&build.file.screens[0].root.children[0]).unwrap();
        assert_eq!(image["class"], "ImageLabel");
        assert_eq!(image["image"]["assetUrl"], "rbxassetid://777");
        assert_eq!(image["image"]["scaleType"], "Crop");
    }

    #[test]
    fn empty_text_and_flat_nodes_are_flagged() {
        let mut doc = Document::new("lint");
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 100.0, 100.0)),
            )
            .unwrap();
        doc.add_node(
            Some(screen),
            None,
            Node::text(
                "Empty",
                Rect::new(0.0, 0.0, 10.0, 10.0),
                TextData::new("  ", 12.0, Rgba::BLACK),
            ),
        )
        .unwrap();
        doc.add_node(
            Some(screen),
            None,
            Node::rectangle("Flat", Rect::new(0.0, 0.0, 0.0, 10.0)),
        )
        .unwrap();
        let build = build_design_file(&doc, None, true).unwrap();
        let messages: Vec<String> = build.warnings.iter().map(ToString::to_string).collect();
        assert!(messages
            .iter()
            .any(|m| m.starts_with("S/Empty:") && m.contains("empty")));
        assert!(messages
            .iter()
            .any(|m| m.starts_with("S/Flat:") && m.contains("zero")));
    }

    #[test]
    fn screen_selection_is_validated_and_ordered_like_the_document() {
        let doc = sample_document().unwrap();
        let (login, home) = (doc.roots()[0], doc.roots()[1]);
        let only_home = build_design_file(&doc, Some(&[home]), true).unwrap();
        assert_eq!(only_home.file.screens.len(), 1);
        assert_eq!(only_home.file.screens[0].name, HOME_SCREEN);

        let both = build_design_file(&doc, Some(&[home, login]), true).unwrap();
        assert_eq!(both.screen_ids, vec![login, home]);

        let not_a_screen = doc.node(login).unwrap().children[0];
        assert!(matches!(
            build_design_file(&doc, Some(&[not_a_screen]), true),
            Err(ExportError::UnknownScreen(_))
        ));
        assert!(matches!(
            build_design_file(&doc, Some(&[]), true),
            Err(ExportError::NoScreens)
        ));
        assert!(matches!(
            build_design_file(&Document::new("empty"), None, true),
            Err(ExportError::NoScreens)
        ));
    }

    #[test]
    fn hidden_nodes_stay_in_the_export_marked_invisible() {
        let mut doc = Document::new("hidden");
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 100.0, 100.0)),
            )
            .unwrap();
        doc.add_node(
            Some(screen),
            None,
            Node::rectangle("Ghost", Rect::new(0.0, 0.0, 10.0, 10.0))
                .hidden()
                .with_constraints(Constraints::new(HConstraint::Center, VConstraint::Center)),
        )
        .unwrap();
        let ghost = child(&screen_json(&doc, "S")["root"], "Ghost").clone();
        assert_eq!(ghost["visible"], false);
    }
}

// Rust 2021 | crates/core/src/export/schema.rs | serialisable shape of design.json (values already in Roblox terms) | all targets
use serde::Serialize;

pub const FORMAT_NAME: &str = "pocketframe-roblox-ui";
pub const FORMAT_VERSION: u32 = 1;

pub(crate) fn round_to(value: f32, decimals: i32) -> f32 {
    let factor = 10_f32.powi(decimals);
    let rounded = (value * factor).round() / factor;
    if rounded == 0.0 {
        0.0 // also turns -0.0 into 0.0
    } else {
        rounded
    }
}

pub(crate) fn round4(value: f32) -> f32 {
    round_to(value, 4)
}

pub(crate) fn round2(value: f32) -> f32 {
    round_to(value, 2)
}

/// Roblox `UDim`: offsets are integers in Roblox, so they are rounded here.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct UDim {
    pub scale: f32,
    pub offset: i32,
}

impl UDim {
    pub const ZERO: UDim = UDim {
        scale: 0.0,
        offset: 0,
    };

    pub fn new(scale: f32, offset: f32) -> UDim {
        UDim {
            scale: round4(scale),
            offset: offset.round() as i32,
        }
    }

    pub fn offset_only(offset: f32) -> UDim {
        UDim::new(0.0, offset)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UDim2 {
    pub x_scale: f32,
    pub x_offset: i32,
    pub y_scale: f32,
    pub y_offset: i32,
}

impl UDim2 {
    pub const ZERO: UDim2 = UDim2 {
        x_scale: 0.0,
        x_offset: 0,
        y_scale: 0.0,
        y_offset: 0,
    };

    pub const FULL: UDim2 = UDim2 {
        x_scale: 1.0,
        x_offset: 0,
        y_scale: 1.0,
        y_offset: 0,
    };

    pub fn from_axes(x: UDim, y: UDim) -> UDim2 {
        UDim2 {
            x_scale: x.scale,
            x_offset: x.offset,
            y_scale: y.scale,
            y_offset: y.offset,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ExportBackground {
    /// RGB 0-255, for `BackgroundColor3`.
    pub color: [u8; 3],
    /// 0 = opaque, 1 = invisible, for `BackgroundTransparency`.
    pub transparency: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportStroke {
    pub color: [u8; 3],
    pub thickness: f32,
    pub transparency: f32,
    pub apply_stroke_mode: &'static str,
    pub align: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExportGradientStop {
    pub pos: f32,
    pub color: [u8; 3],
    pub transparency: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportGradient {
    pub angle_deg: f32,
    pub stops: Vec<ExportGradientStop>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ExportPadding {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportLayout {
    pub fill_direction: &'static str,
    /// Spacing between items (`UIListLayout.Padding`).
    pub padding: UDim,
    pub horizontal_alignment: &'static str,
    pub vertical_alignment: &'static str,
    pub space_between: bool,
    /// Inner padding of the frame (`UIPadding`), omitted when all zero.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ui_padding: Option<ExportPadding>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportText {
    pub content: String,
    pub font_family: String,
    pub font_weight: u16,
    pub italic: bool,
    pub size: i32,
    pub color: [u8; 3],
    pub transparency: f32,
    pub align_x: &'static str,
    pub align_y: &'static str,
    pub line_height: f32,
    pub wrapped: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportImage {
    pub file: String,
    pub width: u32,
    pub height: u32,
    pub asset_id: Option<u64>,
    pub asset_url: Option<String>,
    pub scale_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tint: Option<[u8; 3]>,
    pub transparency: f32,
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportNode {
    pub name: String,
    pub class: &'static str,
    #[serde(skip_serializing_if = "is_true")]
    pub visible: bool,
    pub anchor_point: [f32; 2],
    /// Absent when a parent `UIListLayout` places the node.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<UDim2>,
    pub size: UDim2,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automatic_size: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout_order: Option<u32>,
    pub z_index: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flex: Option<&'static str>,
    pub background: ExportBackground,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<UDim>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke: Option<ExportStroke>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gradient: Option<ExportGradient>,
    #[serde(skip_serializing_if = "is_false")]
    pub clips_descendants: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<ExportLayout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<ExportText>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<ExportImage>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<ExportNode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ExportSize {
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportScreen {
    pub name: String,
    pub design_size: ExportSize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    pub root: ExportNode,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportAsset {
    pub file: String,
    pub width: u32,
    pub height: u32,
    pub roblox_asset_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenGuiSettings {
    pub reset_on_spawn: bool,
    pub z_index_behavior: &'static str,
    pub ignore_gui_inset: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportFile {
    pub format: &'static str,
    pub version: u32,
    pub project: String,
    pub target: &'static str,
    pub screen_gui: ScreenGuiSettings,
    pub assets: Vec<ExportAsset>,
    pub screens: Vec<ExportScreen>,
    pub notes: Vec<String>,
}

// Rust 2021 | crates/render/src/lib.rs | crate root: camera, display list, hit-testing, selection, CPU rasterizer | all targets
//! PocketFrame renderer. The pieces are independent of any GPU or UI toolkit:
//!
//! * [`camera`] pan/zoom/pinch math and [`hit`]/[`selection`] touch interaction are pure functions;
//! * [`scene`] turns a `Document` into a backend-neutral [`display::DisplayList`];
//! * [`raster`] is a dependency-free CPU reference rasterizer for that list (previews, export, tests).
//!   A wgpu/vello backend for phones is a separate step and consumes the same list.
pub mod camera;
pub mod display;
pub mod font;
pub mod geom;
pub mod hit;
pub mod image;
pub mod overlay;
pub mod png;
pub mod raster;
pub mod render;
pub mod scene;
pub mod sdf;
pub mod selection;
pub mod text;

pub use camera::Camera;
pub use display::{Color, DisplayItem, DisplayList};
pub use geom::{Point, RectExt};
pub use raster::Pixmap;
pub use render::{
    draw_scene, frame_previews, render_canvas, render_screen, render_viewport, viewport_scene,
    RenderError, RenderOutput,
};
pub use selection::Selection;
pub use text::FontBook;

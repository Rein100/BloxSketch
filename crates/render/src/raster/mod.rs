// Rust 2021 | crates/render/src/raster/mod.rs | CPU reference rasterizer for display lists | all targets
//! Draws a [`DisplayList`] into a premultiplied `f32` pixmap. Colours are blended in sRGB space, like
//! browsers and Figma do. This is the reference implementation (previews, exports, tests); it is not
//! meant to run per frame on a phone, where a GPU backend consumes the same list.
//!
//! Clipping multiplies coverages: sharp rectangular clips are intersected exactly, rounded clips
//! (frames with a corner radius) multiply their anti-aliased masks.
mod glyph;
pub(crate) mod shape;

use std::collections::HashMap;
use std::sync::Arc;

use pocketframe_core::geometry::Rect;

use crate::camera::Camera;
use crate::display::{Color, DisplayItem, DisplayList, GlyphInstance, ImageItem, Paint, Shape};
use crate::font::Outline;
use crate::geom::{Point, RectExt};
use crate::image::ImageCache;
use crate::png::{encode_png, PngError};
use crate::scene::PLACEHOLDER_IMAGE_COLOR;
use crate::text::FontBook;

use glyph::{flatten, segments_bounds, Accumulator};
use shape::{opaque_core, rect_coverage, shape_coverage, stroke_bands, GradientEval};

/// Largest pixmap (width x height) that is allocated: 16 bytes per pixel, so 256 MB at most.
pub const MAX_PIXMAP_PIXELS: u64 = 16_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixmapError {
    Empty,
    TooLarge,
}

impl std::fmt::Display for PixmapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PixmapError::Empty => write!(f, "image size must be at least 1x1"),
            PixmapError::TooLarge => write!(f, "image is larger than {MAX_PIXMAP_PIXELS} pixels"),
        }
    }
}

impl std::error::Error for PixmapError {}

/// Premultiplied RGBA, one `f32` per channel, row by row from the top left.
#[derive(Clone)]
pub struct Pixmap {
    width: u32,
    height: u32,
    data: Vec<f32>,
}

impl std::fmt::Debug for Pixmap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pixmap({}x{})", self.width, self.height)
    }
}

impl Pixmap {
    /// A fully transparent pixmap.
    pub fn new(width: u32, height: u32) -> Result<Pixmap, PixmapError> {
        if width == 0 || height == 0 {
            return Err(PixmapError::Empty);
        }
        if u64::from(width) * u64::from(height) > MAX_PIXMAP_PIXELS {
            return Err(PixmapError::TooLarge);
        }
        Ok(Pixmap {
            width,
            height,
            data: vec![0.0; width as usize * height as usize * 4],
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Replaces every pixel with `color` (straight alpha in, stored premultiplied).
    pub fn clear(&mut self, color: Color) {
        let premultiplied = color.premultiplied();
        for pixel in self.data.chunks_exact_mut(4) {
            pixel.copy_from_slice(&premultiplied);
        }
    }

    /// Premultiplied pixel; zeros outside the image.
    pub fn pixel(&self, x: u32, y: u32) -> [f32; 4] {
        if x >= self.width || y >= self.height {
            return [0.0; 4];
        }
        let at = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.data[at],
            self.data[at + 1],
            self.data[at + 2],
            self.data[at + 3],
        ]
    }

    /// Straight-alpha 8-bit RGBA of one pixel; zeros outside the image.
    pub fn pixel_rgba8(&self, x: u32, y: u32) -> [u8; 4] {
        let p = self.pixel(x, y);
        let alpha = p[3].clamp(0.0, 1.0);
        if alpha <= 0.0 {
            return [0; 4];
        }
        let channel = |c: f32| ((c / alpha).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        [
            channel(p[0]),
            channel(p[1]),
            channel(p[2]),
            (alpha * 255.0 + 0.5) as u8,
        ]
    }

    /// Straight-alpha 8-bit RGBA of the whole image.
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.data.len());
        for y in 0..self.height {
            for x in 0..self.width {
                out.extend_from_slice(&self.pixel_rgba8(x, y));
            }
        }
        out
    }

    pub fn encode_png(&self) -> Result<Vec<u8>, PngError> {
        encode_png(self.width, self.height, &self.to_rgba8())
    }

    fn blend(&mut self, x: usize, y: usize, source: [f32; 4], coverage: f32) {
        let at = (y * self.width as usize + x) * 4;
        let pixel = &mut self.data[at..at + 4];
        let inverse = 1.0 - source[3] * coverage;
        for channel in 0..4 {
            pixel[channel] = source[channel] * coverage + pixel[channel] * inverse;
        }
    }
}

/// Draws `list` with the given camera (world -> device: `(p - camera) * zoom`). An overlay list in
/// screen coordinates is drawn with `Camera::IDENTITY`.
pub fn draw_display_list(
    pixmap: &mut Pixmap,
    list: &DisplayList,
    camera: &Camera,
    fonts: &FontBook,
    images: &mut ImageCache<'_>,
) {
    let mut painter = Painter {
        pixmap,
        origin: Point::new(camera.x, camera.y),
        zoom: camera.zoom,
        fonts,
        images,
        clips: Vec::new(),
        outlines: HashMap::new(),
    };
    for item in &list.items {
        painter.item(item);
    }
}

struct ClipMask {
    bounds: Rect,
    sharp: Option<Rect>,
    rounded: Vec<Shape>,
}

impl ClipMask {
    fn new(clips: &[Shape]) -> ClipMask {
        let mut bounds = Rect::new(-1.0e9, -1.0e9, 2.0e9, 2.0e9);
        let mut sharp: Option<Rect> = None;
        let mut rounded = Vec::new();
        for clip in clips {
            let b = clip.bounds();
            bounds = bounds
                .intersection(&b)
                .unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
            if clip.is_sharp_rect() {
                sharp = Some(match sharp {
                    None => b,
                    Some(s) => s.intersection(&b).unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0)),
                });
            } else {
                rounded.push(*clip);
            }
        }
        ClipMask {
            bounds,
            sharp,
            rounded,
        }
    }

    fn coverage(&self, x: i32, y: i32) -> f32 {
        let mut coverage = 1.0;
        if let Some(rect) = &self.sharp {
            coverage *= rect_coverage(rect, x, y);
        }
        for shape in &self.rounded {
            if coverage <= 0.0 {
                return 0.0;
            }
            coverage *= shape_coverage(shape, x, y);
        }
        coverage
    }
}

/// Paint prepared for pixel evaluation.
enum DevicePaint {
    Solid([f32; 4]),
    Gradient(GradientEval),
}

impl DevicePaint {
    fn at(&self, x: f32, y: f32) -> [f32; 4] {
        match self {
            DevicePaint::Solid(color) => *color,
            DevicePaint::Gradient(eval) => eval.color_at(x, y),
        }
    }
}

/// Integer pixel range `(x0, y0, x1, y1)` (end exclusive) covering `rect` inside a `width` x `height` image.
fn pixel_range(rect: &Rect, width: u32, height: u32) -> Option<(usize, usize, usize, usize)> {
    let x0 = rect.x.floor().max(0.0);
    let y0 = rect.y.floor().max(0.0);
    let x1 = rect.right().ceil().min(width as f32);
    let y1 = rect.bottom().ceil().min(height as f32);
    (x1 > x0 && y1 > y0).then_some((x0 as usize, y0 as usize, x1 as usize, y1 as usize))
}

struct Painter<'a, 'd> {
    pixmap: &'a mut Pixmap,
    origin: Point,
    zoom: f32,
    fonts: &'a FontBook,
    images: &'a mut ImageCache<'d>,
    clips: Vec<Shape>,
    outlines: HashMap<(u32, u16), Option<Arc<Outline>>>,
}

impl Painter<'_, '_> {
    fn item(&mut self, item: &DisplayItem) {
        match item {
            DisplayItem::PushClip { shape } => {
                let device = shape.transformed(self.origin, self.zoom);
                self.clips.push(device);
            }
            DisplayItem::PopClip => {
                self.clips.pop();
            }
            DisplayItem::Fill { shape, paint, .. } => {
                let device = shape.transformed(self.origin, self.zoom);
                let paint = self.device_paint(paint);
                self.fill(&device, &paint);
            }
            DisplayItem::Stroke {
                shape,
                width,
                align,
                color,
                ..
            } => {
                let device = shape.transformed(self.origin, self.zoom);
                let (outer, inner) = stroke_bands(&device, width * self.zoom, *align);
                self.stroke(&outer, &inner, color.premultiplied());
            }
            DisplayItem::Image(image) => self.image(image),
            DisplayItem::Text { color, glyphs, .. } => self.text(glyphs, color.premultiplied()),
        }
    }

    fn device_point(&self, p: Point) -> Point {
        Point::new(
            (p.x - self.origin.x) * self.zoom,
            (p.y - self.origin.y) * self.zoom,
        )
    }

    fn device_paint(&self, paint: &Paint) -> DevicePaint {
        match paint {
            Paint::Solid(color) => DevicePaint::Solid(color.premultiplied()),
            Paint::Linear(gradient) => {
                DevicePaint::Gradient(GradientEval::new(gradient, |p| self.device_point(p)))
            }
        }
    }

    fn region(&self, rect: &Rect, clip: &ClipMask) -> Option<(usize, usize, usize, usize)> {
        let wanted = rect.inflate(1.0).intersection(&clip.bounds)?;
        pixel_range(&wanted, self.pixmap.width, self.pixmap.height)
    }

    fn fill(&mut self, shape: &Shape, paint: &DevicePaint) {
        let clip = ClipMask::new(&self.clips);
        let Some((x0, y0, x1, y1)) = self.region(&shape.bounds(), &clip) else {
            return;
        };
        for y in y0..y1 {
            for x in x0..x1 {
                let (xi, yi) = (x as i32, y as i32);
                let coverage = shape_coverage(shape, xi, yi);
                if coverage <= 0.0 {
                    continue;
                }
                let coverage = coverage * clip.coverage(xi, yi);
                if coverage <= 0.0 {
                    continue;
                }
                let source = paint.at(x as f32 + 0.5, y as f32 + 0.5);
                self.pixmap.blend(x, y, source, coverage);
            }
        }
    }

    /// Paints the part of `outer` that is not in `inner`.
    fn stroke(&mut self, outer: &Shape, inner: &Shape, color: [f32; 4]) {
        let clip = ClipMask::new(&self.clips);
        let Some((x0, y0, x1, y1)) = self.region(&outer.bounds(), &clip) else {
            return;
        };
        let hole = opaque_core(inner).map(|core| {
            (
                core.x.ceil() as i64,
                core.y.ceil() as i64,
                core.right().floor() as i64,
                core.bottom().floor() as i64,
            )
        });
        for y in y0..y1 {
            let mut x = x0;
            while x < x1 {
                if let Some((hx0, hy0, hx1, hy1)) = hole {
                    let (yy, xx) = (y as i64, x as i64);
                    if yy >= hy0 && yy < hy1 && xx >= hx0 && xx < hx1 {
                        x = hx1 as usize;
                        continue;
                    }
                }
                let (xi, yi) = (x as i32, y as i32);
                let coverage =
                    (shape_coverage(outer, xi, yi) - shape_coverage(inner, xi, yi)).max(0.0);
                if coverage > 0.0 {
                    let coverage = coverage * clip.coverage(xi, yi);
                    if coverage > 0.0 {
                        self.pixmap.blend(x, y, color, coverage);
                    }
                }
                x += 1;
            }
        }
    }

    fn image(&mut self, item: &ImageItem) {
        let mask = item.shape.transformed(self.origin, self.zoom);
        let dest = {
            let d = item.dest;
            Rect::new(
                (d.x - self.origin.x) * self.zoom,
                (d.y - self.origin.y) * self.zoom,
                d.w * self.zoom,
                d.h * self.zoom,
            )
        };
        let Some(texture) = self.images.get(&item.asset) else {
            self.fill(
                &mask,
                &DevicePaint::Solid(
                    PLACEHOLDER_IMAGE_COLOR
                        .with_opacity(item.opacity)
                        .premultiplied(),
                ),
            );
            return;
        };
        if !(dest.w > 0.0 && dest.h > 0.0) {
            return;
        }
        let clip = ClipMask::new(&self.clips);
        let Some(visible) = dest.intersection(&mask.bounds()) else {
            return;
        };
        let Some((x0, y0, x1, y1)) = self.region(&visible, &clip) else {
            return;
        };
        let (tex_w, tex_h) = (texture.width() as f32, texture.height() as f32);
        let texels_per_pixel = ((item.src.w * tex_w / dest.w) * (item.src.h * tex_h / dest.h))
            .max(0.0)
            .sqrt();
        let lod = texels_per_pixel.max(1.0).log2();
        let tint = item.tint.map(|c| (c.r * c.a, c.g * c.a, c.b * c.a, c.a));
        for y in y0..y1 {
            for x in x0..x1 {
                let (xi, yi) = (x as i32, y as i32);
                let coverage = shape_coverage(&mask, xi, yi) * rect_coverage(&dest, xi, yi);
                if coverage <= 0.0 {
                    continue;
                }
                let coverage = coverage * clip.coverage(xi, yi);
                if coverage <= 0.0 {
                    continue;
                }
                let cx = (x as f32 + 0.5).clamp(dest.x, dest.right());
                let cy = (y as f32 + 0.5).clamp(dest.y, dest.bottom());
                let u = item.src.x + (cx - dest.x) / dest.w * item.src.w;
                let v = item.src.y + (cy - dest.y) / dest.h * item.src.h;
                let mut color = texture.sample(u, v, lod);
                if let Some((tr, tg, tb, ta)) = tint {
                    color = [color[0] * tr, color[1] * tg, color[2] * tb, color[3] * ta];
                }
                let opacity = item.opacity.clamp(0.0, 1.0);
                let color = [
                    color[0] * opacity,
                    color[1] * opacity,
                    color[2] * opacity,
                    color[3] * opacity,
                ];
                self.pixmap.blend(x, y, color, coverage);
            }
        }
    }

    fn outline(&mut self, glyph: &GlyphInstance) -> Option<Arc<Outline>> {
        let fonts = self.fonts;
        self.outlines
            .entry((glyph.face.0, glyph.glyph))
            .or_insert_with(|| {
                let outline = fonts.face(glyph.face)?.outline(glyph.glyph).ok()?;
                (!outline.is_empty()).then(|| Arc::new(outline))
            })
            .clone()
    }

    fn text(&mut self, glyphs: &[GlyphInstance], color: [f32; 4]) {
        let clip = ClipMask::new(&self.clips);
        if clip.bounds.w <= 0.0 || clip.bounds.h <= 0.0 {
            return;
        }
        for instance in glyphs {
            let Some(outline) = self.outline(instance) else {
                continue;
            };
            let Some(face) = self.fonts.face(instance.face) else {
                continue;
            };
            let scale = instance.size / face.units_per_em();
            let (origin, zoom) = (self.origin, self.zoom);
            // font units (y up) -> device pixels (y down); `shear` leans the glyph right above the baseline
            let segments = flatten(&outline, |fx, fy| {
                (
                    (instance.x + fx * scale + instance.shear * fy * scale - origin.x) * zoom,
                    (instance.y - fy * scale - origin.y) * zoom,
                )
            });
            let Some((bx0, by0, bx1, by1)) = segments_bounds(&segments) else {
                continue;
            };
            let bounds = Rect::new(bx0, by0, bx1 - bx0, by1 - by0);
            let Some((x0, y0, x1, y1)) = self.region(&bounds, &clip) else {
                continue;
            };
            let mut accumulator = Accumulator::new(x1 - x0, y1 - y0);
            let shift = (x0 as f32, y0 as f32);
            for ((ax, ay), (bx, by)) in segments {
                accumulator.add_line((ax - shift.0, ay - shift.1), (bx - shift.0, by - shift.1));
            }
            let pixmap = &mut *self.pixmap;
            accumulator.for_each_coverage(|x, y, coverage| {
                let (px, py) = (x0 + x, y0 + y);
                let masked = coverage * clip.coverage(px as i32, py as i32);
                if masked > 0.0 {
                    pixmap.blend(px, py, color, masked);
                }
            });
        }
    }
}

#[cfg(all(test, feature = "bundled-fonts"))]
mod tests {
    use super::*;
    use crate::display::{ColorStop, LinearGradient};
    use pocketframe_core::document::Document;
    use pocketframe_core::node::NodeId;
    use pocketframe_core::style::StrokeAlign;

    fn solid(c: Color) -> Paint {
        Paint::Solid(c)
    }

    fn draw(pixmap: &mut Pixmap, items: Vec<DisplayItem>, camera: Camera) {
        let doc = Document::new("t");
        let mut cache = ImageCache::new(&doc);
        let list = DisplayList {
            items,
            warnings: Vec::new(),
        };
        draw_display_list(pixmap, &list, &camera, &FontBook::bundled(), &mut cache);
    }

    fn fill(shape: Shape, color: Color) -> DisplayItem {
        DisplayItem::Fill {
            node: NodeId(1),
            shape,
            paint: solid(color),
        }
    }

    fn alpha_sum(p: &Pixmap) -> f32 {
        let mut total = 0.0;
        for y in 0..p.height() {
            for x in 0..p.width() {
                total += p.pixel(x, y)[3];
            }
        }
        total
    }

    #[test]
    fn pixmap_limits_and_conversion() {
        assert_eq!(Pixmap::new(0, 5).unwrap_err(), PixmapError::Empty);
        assert_eq!(Pixmap::new(5000, 5000).unwrap_err(), PixmapError::TooLarge);
        let mut p = Pixmap::new(2, 1).unwrap();
        assert_eq!(p.to_rgba8(), vec![0; 8]);
        p.clear(Color::new(1.0, 0.5, 0.0, 0.5));
        let bytes = p.to_rgba8();
        assert_eq!(bytes[3], 128);
        assert_eq!(bytes[0], 255);
        assert_eq!(bytes[1], 128);
        assert_eq!(p.pixel(9, 9), [0.0; 4]);
    }

    #[test]
    fn rectangle_fills_are_exact_and_composite_over_each_other() {
        let mut p = Pixmap::new(10, 10).unwrap();
        draw(
            &mut p,
            vec![fill(
                Shape::rect(Rect::new(1.25, 2.5, 3.5, 2.0)),
                Color::new(1.0, 0.0, 0.0, 1.0),
            )],
            Camera::IDENTITY,
        );
        assert!((p.pixel(1, 2)[3] - 0.375).abs() < 1e-6);
        assert!((p.pixel(2, 3)[3] - 1.0).abs() < 1e-6);
        assert!((alpha_sum(&p) - 7.0).abs() < 1e-4);
        // opaque black, then 50% white on top -> mid gray, alpha stays 1
        let mut q = Pixmap::new(4, 4).unwrap();
        draw(
            &mut q,
            vec![
                fill(
                    Shape::rect(Rect::new(0.0, 0.0, 4.0, 4.0)),
                    Color::new(0.0, 0.0, 0.0, 1.0),
                ),
                fill(
                    Shape::rect(Rect::new(0.0, 0.0, 4.0, 4.0)),
                    Color::new(1.0, 1.0, 1.0, 0.5),
                ),
            ],
            Camera::IDENTITY,
        );
        let px = q.pixel(1, 1);
        assert!((px[0] - 0.5).abs() < 1e-6 && (px[3] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn camera_scales_and_translates_world_space() {
        let mut p = Pixmap::new(40, 40).unwrap();
        // world rect (110,220,10,5) seen with origin (100,200) at 2x -> device (20,40..) -> clipped to the 40x40 image
        draw(
            &mut p,
            vec![fill(
                Shape::rect(Rect::new(110.0, 205.0, 10.0, 5.0)),
                Color::WHITE,
            )],
            Camera::new(100.0, 200.0, 2.0),
        );
        assert_eq!(p.pixel(20, 10)[3], 1.0);
        assert_eq!(p.pixel(39, 19)[3], 1.0);
        assert_eq!(p.pixel(19, 10)[3], 0.0);
        assert_eq!(p.pixel(20, 9)[3], 0.0);
        assert!((alpha_sum(&p) - 20.0 * 10.0).abs() < 1e-3);
    }

    #[test]
    fn clips_mask_everything_inside_and_pop_restores() {
        let mut p = Pixmap::new(20, 20).unwrap();
        draw(
            &mut p,
            vec![
                DisplayItem::PushClip {
                    shape: Shape::Ellipse {
                        rect: Rect::new(2.0, 2.0, 16.0, 16.0),
                    },
                },
                fill(Shape::rect(Rect::new(0.0, 0.0, 20.0, 20.0)), Color::WHITE),
                DisplayItem::PopClip,
                fill(Shape::rect(Rect::new(0.0, 0.0, 1.0, 1.0)), Color::WHITE),
            ],
            Camera::IDENTITY,
        );
        let expected = std::f32::consts::PI * 64.0 + 1.0;
        assert!(
            (alpha_sum(&p) - expected).abs() / expected < 0.01,
            "{}",
            alpha_sum(&p)
        );
        assert_eq!(p.pixel(0, 0)[3], 1.0, "drawn after the clip was popped");
        assert_eq!(
            p.pixel(2, 2)[3],
            0.0,
            "square corner of the circle's box is outside the clip"
        );
        assert!(p.pixel(10, 10)[3] > 0.999);
    }

    #[test]
    fn nested_sharp_clips_intersect_exactly() {
        let mut p = Pixmap::new(20, 20).unwrap();
        draw(
            &mut p,
            vec![
                DisplayItem::PushClip {
                    shape: Shape::rect(Rect::new(2.5, 2.5, 10.0, 10.0)),
                },
                DisplayItem::PushClip {
                    shape: Shape::rect(Rect::new(6.0, 6.0, 10.0, 10.0)),
                },
                fill(Shape::rect(Rect::new(0.0, 0.0, 20.0, 20.0)), Color::WHITE),
                DisplayItem::PopClip,
                DisplayItem::PopClip,
            ],
            Camera::IDENTITY,
        );
        // intersection is x,y in 6..12.5
        assert!(
            (alpha_sum(&p) - 6.5 * 6.5).abs() < 1e-3,
            "{}",
            alpha_sum(&p)
        );
    }

    #[test]
    fn strokes_paint_only_the_band_and_skip_the_interior() {
        let mut p = Pixmap::new(60, 40).unwrap();
        draw(
            &mut p,
            vec![DisplayItem::Stroke {
                node: NodeId(1),
                shape: Shape::rect(Rect::new(5.0, 5.0, 50.0, 30.0)),
                width: 2.0,
                align: StrokeAlign::Inside,
                color: Color::WHITE,
            }],
            Camera::IDENTITY,
        );
        assert!((alpha_sum(&p) - (50.0 * 30.0 - 46.0 * 26.0)).abs() < 1e-2);
        assert_eq!(p.pixel(30, 20)[3], 0.0);
        assert_eq!(p.pixel(30, 5)[3], 1.0);
        assert_eq!(p.pixel(5, 20)[3], 1.0);
        assert_eq!(p.pixel(30, 7)[3], 0.0);
        // zoom scales the width: 2 world units at 3x = 6 px
        let mut q = Pixmap::new(200, 120).unwrap();
        draw(
            &mut q,
            vec![DisplayItem::Stroke {
                node: NodeId(1),
                shape: Shape::rect(Rect::new(0.0, 0.0, 50.0, 30.0)),
                width: 2.0,
                align: StrokeAlign::Inside,
                color: Color::WHITE,
            }],
            Camera::new(0.0, 0.0, 3.0),
        );
        assert!((alpha_sum(&q) - (150.0 * 90.0 - 138.0 * 78.0)).abs() < 1e-1);
    }

    #[test]
    fn gradient_fills_follow_the_camera() {
        let gradient = LinearGradient {
            start: Point::new(0.0, 0.0),
            end: Point::new(10.0, 0.0),
            stops: vec![
                ColorStop {
                    pos: 0.0,
                    color: Color::new(0.0, 0.0, 0.0, 1.0),
                },
                ColorStop {
                    pos: 1.0,
                    color: Color::new(1.0, 1.0, 1.0, 1.0),
                },
            ],
        };
        let mut p = Pixmap::new(20, 2).unwrap();
        draw(
            &mut p,
            vec![DisplayItem::Fill {
                node: NodeId(1),
                shape: Shape::rect(Rect::new(0.0, 0.0, 10.0, 2.0)),
                paint: Paint::Linear(gradient),
            }],
            Camera::new(0.0, 0.0, 2.0),
        );
        // world x 5 is device x 10; the pixel centre at device 10.5 is world 5.25 -> 0.525
        assert!(
            (p.pixel(10, 0)[0] - 0.525).abs() < 1e-4,
            "{}",
            p.pixel(10, 0)[0]
        );
        assert!(p.pixel(0, 0)[0] < 0.03 && p.pixel(19, 1)[0] > 0.97);
    }

    /// Signed area of the outline of a glyph by the shoelace formula (font units squared).
    fn outline_area(outline: &[crate::font::PathCmd]) -> f32 {
        let segments = flatten(outline, |x, y| (x, y));
        segments
            .iter()
            .map(|&((x0, y0), (x1, y1))| (x0 * y1 - x1 * y0) / 2.0)
            .sum::<f32>()
            .abs()
    }

    #[test]
    fn glyph_coverage_matches_the_outline_area() {
        let fonts = FontBook::bundled();
        let face_id = fonts.resolve("Poppins", 400, false).unwrap().face;
        let face = fonts.face(face_id).unwrap();
        for ch in ['O', 'g', 'a', '&', '8', 'W', 'é', 'i'] {
            let glyph = face.glyph_index(ch);
            let outline = face.outline(glyph).unwrap();
            let size = 120.0;
            let expected = outline_area(&outline) * (size / face.units_per_em()).powi(2);
            let mut p = Pixmap::new(200, 220).unwrap();
            let instance = GlyphInstance {
                face: face_id,
                glyph,
                x: 30.3,
                y: 150.7,
                size,
                shear: 0.0,
            };
            draw(
                &mut p,
                vec![DisplayItem::Text {
                    node: NodeId(1),
                    color: Color::WHITE,
                    glyphs: vec![instance],
                }],
                Camera::IDENTITY,
            );
            let got = alpha_sum(&p);
            assert!(
                (got - expected).abs() / expected < 0.01,
                "{ch:?}: {got} vs {expected}"
            );
        }
    }

    #[test]
    fn text_is_positioned_on_the_baseline_and_clipped_by_the_pixmap_and_clips() {
        let fonts = FontBook::bundled();
        let face_id = fonts.resolve("Poppins", 400, false).unwrap().face;
        let face = fonts.face(face_id).unwrap();
        let glyph = face.glyph_index('I');
        let instance = GlyphInstance {
            face: face_id,
            glyph,
            x: 10.0,
            y: 50.0,
            size: 40.0,
            shear: 0.0,
        };
        let mut p = Pixmap::new(80, 80).unwrap();
        draw(
            &mut p,
            vec![DisplayItem::Text {
                node: NodeId(1),
                color: Color::WHITE,
                glyphs: vec![instance],
            }],
            Camera::IDENTITY,
        );
        // find the ink rows/columns: bottom of an I sits on the baseline y=50, cap height ~0.7 em above it
        let rows: Vec<u32> = (0..80)
            .filter(|y| (0..80).any(|x| p.pixel(x, *y)[3] > 0.5))
            .collect();
        assert_eq!(
            *rows.last().unwrap(),
            49,
            "last full row is just above the baseline"
        );
        assert!(
            (rows[0] as f32) > 50.0 - 40.0 * 0.80 && (rows[0] as f32) < 50.0 - 40.0 * 0.6,
            "cap top at {}",
            rows[0]
        );
        // a clip that excludes the glyph hides it; a glyph partly outside the pixmap does not crash
        let mut q = Pixmap::new(80, 80).unwrap();
        draw(
            &mut q,
            vec![
                DisplayItem::PushClip {
                    shape: Shape::rect(Rect::new(60.0, 0.0, 10.0, 80.0)),
                },
                DisplayItem::Text {
                    node: NodeId(1),
                    color: Color::WHITE,
                    glyphs: vec![instance],
                },
                DisplayItem::PopClip,
            ],
            Camera::IDENTITY,
        );
        assert_eq!(alpha_sum(&q), 0.0);
        let mut r = Pixmap::new(16, 16).unwrap();
        let big = GlyphInstance {
            size: 4000.0,
            x: -1500.0,
            y: 1000.0,
            ..instance
        };
        draw(
            &mut r,
            vec![DisplayItem::Text {
                node: NodeId(1),
                color: Color::WHITE,
                glyphs: vec![big],
            }],
            Camera::IDENTITY,
        );
        draw(
            &mut r,
            vec![DisplayItem::Text {
                node: NodeId(1),
                color: Color::WHITE,
                glyphs: vec![GlyphInstance {
                    x: f32::NAN,
                    ..instance
                }],
            }],
            Camera::IDENTITY,
        );
    }

    #[test]
    fn synthetic_shear_leans_the_glyph_to_the_right() {
        let fonts = FontBook::bundled();
        let face_id = fonts.resolve("Poppins", 400, false).unwrap().face;
        let glyph = fonts.face(face_id).unwrap().glyph_index('I');
        let centre_of = |shear: f32, rows: std::ops::Range<u32>| {
            let mut p = Pixmap::new(80, 80).unwrap();
            let instance = GlyphInstance {
                face: face_id,
                glyph,
                x: 20.0,
                y: 60.0,
                size: 50.0,
                shear,
            };
            draw(
                &mut p,
                vec![DisplayItem::Text {
                    node: NodeId(1),
                    color: Color::WHITE,
                    glyphs: vec![instance],
                }],
                Camera::IDENTITY,
            );
            let (mut sum, mut weight) = (0.0, 0.0);
            for y in rows {
                for x in 0..80 {
                    let a = p.pixel(x, y)[3];
                    sum += a * (x as f32 + 0.5);
                    weight += a;
                }
            }
            sum / weight
        };
        let upright_top = centre_of(0.0, 25..30);
        let sheared_top = centre_of(0.2, 25..30);
        let sheared_bottom = centre_of(0.2, 55..60);
        assert!(
            sheared_top > upright_top + 5.0,
            "{sheared_top} vs {upright_top}"
        );
        assert!(sheared_top > sheared_bottom + 5.0);
    }
}

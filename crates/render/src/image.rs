// Rust 2021 | crates/render/src/image.rs | decoded textures, mip chain, bilinear sampling and the per-render asset cache | all targets
//! Textures are stored premultiplied, 8 bits per channel, with a box-filtered mip chain so that
//! zoomed-out previews do not shimmer. Only PNG is decoded; a JPEG asset is reported and drawn as a
//! placeholder until a JPEG decoder is added.
use std::collections::HashMap;
use std::sync::Arc;

use pocketframe_core::assets::{Asset, ImageFormat};
use pocketframe_core::document::Document;

use crate::png::decode_png;

struct Level {
    width: usize,
    height: usize,
    /// Premultiplied RGBA, 4 bytes per texel.
    data: Vec<u8>,
}

pub struct Texture {
    levels: Vec<Level>,
}

impl std::fmt::Debug for Texture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Texture")
            .field("width", &self.width())
            .field("height", &self.height())
            .field("levels", &self.levels.len())
            .finish()
    }
}

impl Texture {
    /// `rgba` is straight alpha, `width * height * 4` bytes. Returns `None` for an empty or mismatched buffer.
    pub fn from_rgba(width: usize, height: usize, rgba: &[u8]) -> Option<Texture> {
        if width == 0 || height == 0 || rgba.len() != width * height * 4 {
            return None;
        }
        let mut base = Vec::with_capacity(rgba.len());
        for pixel in rgba.chunks_exact(4) {
            let a = u32::from(pixel[3]);
            for &c in &pixel[..3] {
                base.push(((u32::from(c) * a + 127) / 255) as u8);
            }
            base.push(pixel[3]);
        }
        let mut levels = vec![Level {
            width,
            height,
            data: base,
        }];
        loop {
            let last = levels.last().expect("at least the base level");
            if last.width == 1 && last.height == 1 {
                break;
            }
            let next = halve(last);
            levels.push(next);
        }
        Some(Texture { levels })
    }

    pub fn width(&self) -> usize {
        self.levels[0].width
    }

    pub fn height(&self) -> usize {
        self.levels[0].height
    }

    pub fn level_count(&self) -> usize {
        self.levels.len()
    }

    /// Premultiplied colour (0..=1) at texture coordinates `u`/`v` in 0..1 (clamped at the edges);
    /// `lod` 0 is the full-size image, each step halves the resolution (trilinear between steps).
    pub fn sample(&self, u: f32, v: f32, lod: f32) -> [f32; 4] {
        let top = (self.levels.len() - 1) as f32;
        let lod = if lod.is_nan() {
            0.0
        } else {
            lod.clamp(0.0, top)
        };
        let lower = lod.floor() as usize;
        let upper = (lower + 1).min(self.levels.len() - 1);
        let blend = lod - lower as f32;
        let a = bilinear(&self.levels[lower], u, v);
        if blend <= 0.0 || lower == upper {
            return a;
        }
        let b = bilinear(&self.levels[upper], u, v);
        [
            a[0] + (b[0] - a[0]) * blend,
            a[1] + (b[1] - a[1]) * blend,
            a[2] + (b[2] - a[2]) * blend,
            a[3] + (b[3] - a[3]) * blend,
        ]
    }
}

fn halve(level: &Level) -> Level {
    let width = (level.width / 2).max(1);
    let height = (level.height / 2).max(1);
    let mut data = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let (x0, x1) = (
                (x * 2).min(level.width - 1),
                (x * 2 + 1).min(level.width - 1),
            );
            let (y0, y1) = (
                (y * 2).min(level.height - 1),
                (y * 2 + 1).min(level.height - 1),
            );
            for channel in 0..4 {
                let at = |xx: usize, yy: usize| {
                    u32::from(level.data[(yy * level.width + xx) * 4 + channel])
                };
                let sum = at(x0, y0) + at(x1, y0) + at(x0, y1) + at(x1, y1);
                data.push(((sum + 2) / 4) as u8);
            }
        }
    }
    Level {
        width,
        height,
        data,
    }
}

fn bilinear(level: &Level, u: f32, v: f32) -> [f32; 4] {
    let x = u * level.width as f32 - 0.5;
    let y = v * level.height as f32 - 0.5;
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let fetch = |xi: f32, yi: f32| -> [f32; 4] {
        let xc = (xi.max(0.0) as usize).min(level.width - 1);
        let yc = (yi.max(0.0) as usize).min(level.height - 1);
        let at = (yc * level.width + xc) * 4;
        [
            f32::from(level.data[at]) / 255.0,
            f32::from(level.data[at + 1]) / 255.0,
            f32::from(level.data[at + 2]) / 255.0,
            f32::from(level.data[at + 3]) / 255.0,
        ]
    };
    let (p00, p10) = (fetch(x0, y0), fetch(x0 + 1.0, y0));
    let (p01, p11) = (fetch(x0, y0 + 1.0), fetch(x0 + 1.0, y0 + 1.0));
    let mut out = [0.0_f32; 4];
    for c in 0..4 {
        let top = p00[c] + (p10[c] - p00[c]) * fx;
        let bottom = p01[c] + (p11[c] - p01[c]) * fx;
        out[c] = top + (bottom - top) * fy;
    }
    out
}

/// Decodes the asset's bytes into a texture.
pub fn decode_asset(asset: &Asset) -> Result<Texture, String> {
    match asset.format {
        ImageFormat::Png => {
            let image = decode_png(&asset.bytes).map_err(|e| e.to_string())?;
            Texture::from_rgba(image.width as usize, image.height as usize, &image.rgba)
                .ok_or_else(|| "decoded image is empty".to_owned())
        }
        ImageFormat::Jpeg => {
            Err("JPEG decoding is not implemented in the CPU renderer yet".to_owned())
        }
    }
}

/// Decodes each asset at most once per render and remembers failures (each is reported once).
pub struct ImageCache<'a> {
    doc: &'a Document,
    entries: HashMap<String, Option<Arc<Texture>>>,
    warnings: Vec<String>,
}

impl<'a> ImageCache<'a> {
    pub fn new(doc: &'a Document) -> ImageCache<'a> {
        ImageCache {
            doc,
            entries: HashMap::new(),
            warnings: Vec::new(),
        }
    }

    pub fn get(&mut self, name: &str) -> Option<Arc<Texture>> {
        if let Some(entry) = self.entries.get(name) {
            return entry.clone();
        }
        let texture = match self.doc.asset(name) {
            None => {
                self.warnings
                    .push(format!("image asset '{name}' is missing from the document"));
                None
            }
            Some(asset) => match decode_asset(asset) {
                Ok(texture) => Some(Arc::new(texture)),
                Err(reason) => {
                    self.warnings.push(format!(
                        "image '{name}' is drawn as a placeholder: {reason}"
                    ));
                    None
                }
            },
        };
        self.entries.insert(name.to_owned(), texture.clone());
        texture
    }

    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::png::encode_png;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1.0 / 200.0
    }

    #[test]
    fn mip_chain_and_box_filter() {
        // 4x2: left half white, right half black
        let mut rgba = Vec::new();
        for _y in 0..2 {
            for x in 0..4 {
                let v = if x < 2 { 255 } else { 0 };
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let texture = Texture::from_rgba(4, 2, &rgba).unwrap();
        assert_eq!(texture.level_count(), 3, "4x2 -> 2x1 -> 1x1");
        let half = texture.sample(0.5, 0.5, 2.0);
        assert!(close(half[0], 0.5) && close(half[3], 1.0), "{half:?}");
        let quarter = texture.sample(0.25, 0.5, 1.0);
        assert!(close(quarter[0], 1.0), "{quarter:?}");
        assert!(Texture::from_rgba(0, 1, &[]).is_none());
        assert!(Texture::from_rgba(2, 2, &[0; 15]).is_none());
    }

    #[test]
    fn bilinear_sampling_hits_texel_centres_and_blends_between_them() {
        let rgba = [255, 0, 0, 255, 0, 0, 255, 255];
        let texture = Texture::from_rgba(2, 1, &rgba).unwrap();
        let left = texture.sample(0.25, 0.5, 0.0);
        let right = texture.sample(0.75, 0.5, 0.0);
        assert!(close(left[0], 1.0) && close(left[2], 0.0));
        assert!(close(right[2], 1.0) && close(right[0], 0.0));
        let middle = texture.sample(0.5, 0.5, 0.0);
        assert!(close(middle[0], 0.5) && close(middle[2], 0.5));
        let outside = texture.sample(-3.0, 9.0, 0.0);
        assert!(close(outside[0], 1.0), "clamped to the edge");
        assert_eq!(
            texture.sample(0.5, 0.5, f32::NAN),
            texture.sample(0.5, 0.5, 0.0)
        );
    }

    #[test]
    fn colours_are_premultiplied_so_transparent_texels_do_not_bleed() {
        // opaque red next to fully transparent (but green) texel: the blend must stay red, half as strong
        let rgba = [255, 0, 0, 255, 0, 255, 0, 0];
        let texture = Texture::from_rgba(2, 1, &rgba).unwrap();
        let mid = texture.sample(0.5, 0.5, 0.0);
        assert!(
            close(mid[0], 0.5) && close(mid[1], 0.0) && close(mid[3], 0.5),
            "{mid:?}"
        );
    }

    #[test]
    fn cache_decodes_once_and_reports_failures_once() {
        let mut doc = Document::new("images");
        let png = encode_png(
            2,
            2,
            &[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 9, 9, 9, 255],
        )
        .unwrap();
        doc.import_asset("ok.png", png).unwrap();
        let jpeg: Vec<u8> = vec![
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00,
            0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x08, 0x00,
            0x08, 0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01, 0xFF, 0xD9,
        ];
        doc.import_asset("photo.jpg", jpeg).unwrap();
        let mut cache = ImageCache::new(&doc);
        let first = cache.get("ok.png").unwrap();
        let second = cache.get("ok.png").unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!((first.width(), first.height()), (2, 2));
        assert!(cache.get("photo.jpg").is_none());
        assert!(cache.get("photo.jpg").is_none());
        assert!(cache.get("gone.png").is_none());
        let warnings = cache.take_warnings();
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("photo.jpg") && warnings[0].contains("JPEG"));
        assert!(warnings[1].contains("gone.png"));
        assert!(cache.take_warnings().is_empty());
    }
}

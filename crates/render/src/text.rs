// Rust 2021 | crates/render/src/text.rs | font selection, line breaking, text layout and TextMeasurer | all targets
//! Layout runs in design units, so line breaks do not move when the camera zooms. Advances come from
//! `hmtx` only: there is no kerning, shaping or fallback font yet, and characters the face does not
//! contain are drawn as its `.notdef` glyph.
use std::borrow::Cow;
use std::sync::Arc;

use pocketframe_core::geometry::{Rect, Size};
use pocketframe_core::layout::TextMeasurer;
use pocketframe_core::node::{TextAlignH, TextAlignV, TextData};

use crate::display::{FaceId, GlyphInstance};
use crate::font::{Face, FontError};

/// Family used when a document asks for a font the book does not have.
pub const DEFAULT_FAMILY: &str = "Poppins";
/// Requested families (lower case) that are drawn with the default family without a warning. `gotham`
/// is the model's default font (a Roblox font that cannot be bundled); the substitution is documented.
const SILENT_ALIASES: &[&str] = &["gotham"];
/// Horizontal shift per unit of height for faces that have no italic: tan of about 11 degrees. Uncalibrated.
pub const SYNTHETIC_ITALIC_SHEAR: f32 = 0.2;
const TAB_SPACES: usize = 4;
/// Longest text laid out; the model allows 10 000 bytes, this only guards callers that skip validation.
const MAX_LAYOUT_CHARS: usize = 40_000;
const MAX_LINE_HEIGHT: f32 = 10.0;
/// Slack so that text that fits exactly is not wrapped because of float rounding.
const WRAP_EPSILON: f32 = 1.0e-3;

struct Entry {
    family: String,
    weight: u16,
    italic: bool,
    face: Face,
}

struct Inner {
    entries: Vec<Entry>,
    default_family: String,
}

/// Cheap to clone (shared); hand a clone to the editor as its `TextMeasurer` and keep another for drawing.
#[derive(Clone)]
pub struct FontBook {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for FontBook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontBook")
            .field("faces", &self.inner.entries.len())
            .field("default_family", &self.inner.default_family)
            .finish()
    }
}

#[derive(Default)]
pub struct FontBookBuilder {
    entries: Vec<Entry>,
    default_family: Option<String>,
}

impl FontBookBuilder {
    pub fn add_face(
        mut self,
        family: &str,
        weight: u16,
        italic: bool,
        data: impl Into<Cow<'static, [u8]>>,
    ) -> Result<FontBookBuilder, FontError> {
        let face = Face::from_bytes(data)?;
        self.entries.push(Entry {
            family: family.trim().to_lowercase(),
            weight,
            italic,
            face,
        });
        Ok(self)
    }

    /// Family used for unknown names; defaults to the family of the first face added.
    pub fn default_family(mut self, family: &str) -> FontBookBuilder {
        self.default_family = Some(family.trim().to_lowercase());
        self
    }

    pub fn build(self) -> FontBook {
        let default_family = self
            .default_family
            .or_else(|| self.entries.first().map(|e| e.family.clone()))
            .unwrap_or_default();
        FontBook {
            inner: Arc::new(Inner {
                entries: self.entries,
                default_family,
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub face: FaceId,
    /// The family has no italic face, so glyphs are sheared when drawn.
    pub synthetic_italic: bool,
    /// The requested family name when it was replaced by the default family (not set for silent aliases).
    pub substituted_from: Option<String>,
}

impl FontBook {
    pub fn empty() -> FontBook {
        FontBookBuilder::default().build()
    }

    pub fn builder() -> FontBookBuilder {
        FontBookBuilder::default()
    }

    /// Poppins Regular/Medium/Bold with italics (SIL OFL 1.1, see `assets/fonts`).
    #[cfg(feature = "bundled-fonts")]
    pub fn bundled() -> FontBook {
        const FACES: [(u16, bool, &[u8]); 6] = [
            (
                400,
                false,
                include_bytes!("../assets/fonts/Poppins-Regular.ttf"),
            ),
            (
                500,
                false,
                include_bytes!("../assets/fonts/Poppins-Medium.ttf"),
            ),
            (
                700,
                false,
                include_bytes!("../assets/fonts/Poppins-Bold.ttf"),
            ),
            (
                400,
                true,
                include_bytes!("../assets/fonts/Poppins-Italic.ttf"),
            ),
            (
                500,
                true,
                include_bytes!("../assets/fonts/Poppins-MediumItalic.ttf"),
            ),
            (
                700,
                true,
                include_bytes!("../assets/fonts/Poppins-BoldItalic.ttf"),
            ),
        ];
        let mut builder = FontBook::builder().default_family(DEFAULT_FAMILY);
        for (weight, italic, data) in FACES {
            builder = builder
                .add_face(DEFAULT_FAMILY, weight, italic, data)
                .expect("bundled Poppins faces are valid TrueType (covered by tests)");
        }
        builder.build()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.entries.is_empty()
    }

    pub fn face(&self, id: FaceId) -> Option<&Face> {
        self.inner.entries.get(id.0 as usize).map(|e| &e.face)
    }

    /// Picks the face for a family/weight/italic request: the family's face with the nearest weight
    /// (ties go to the heavier one); unknown families use the default family.
    pub fn resolve(&self, family: &str, weight: u16, italic: bool) -> Option<Resolved> {
        let entries = &self.inner.entries;
        if entries.is_empty() {
            return None;
        }
        let wanted = family.trim().to_lowercase();
        let mut substituted_from = None;
        let mut pool: Vec<usize> = indices_of(entries, &wanted);
        if pool.is_empty() {
            if !SILENT_ALIASES.contains(&wanted.as_str()) && wanted != self.inner.default_family {
                substituted_from = Some(family.trim().to_owned());
            }
            pool = indices_of(entries, &self.inner.default_family);
            if pool.is_empty() {
                pool = (0..entries.len()).collect();
            }
        }
        let same_style: Vec<usize> = pool
            .iter()
            .copied()
            .filter(|&i| entries[i].italic == italic)
            .collect();
        let (candidates, synthetic_italic) = if !same_style.is_empty() {
            (same_style, false)
        } else {
            (pool, italic)
        };
        let best = candidates.into_iter().min_by_key(|&i| {
            let distance = i32::from(entries[i].weight).abs_diff(i32::from(weight));
            // smaller distance first; on ties the heavier face wins
            (distance, std::cmp::Reverse(entries[i].weight))
        })?;
        Some(Resolved {
            face: FaceId(u32::try_from(best).unwrap_or(0)),
            synthetic_italic,
            substituted_from,
        })
    }

    /// Lays `text` out in design units. `max_width` only matters for `wrap` text. `None` when the book
    /// has no faces or the font size is not a positive finite number.
    pub fn layout(&self, text: &TextData, max_width: Option<f32>) -> Option<TextLayout> {
        if !(text.size.is_finite() && text.size > 0.0) {
            return None;
        }
        let resolved = self.resolve(&text.font_family, text.font_weight, text.italic)?;
        let face = self.face(resolved.face)?;
        let scale = text.size / face.units_per_em();
        let multiplier = if text.line_height.is_finite() && text.line_height > 0.0 {
            text.line_height.min(MAX_LINE_HEIGHT)
        } else {
            1.0
        };
        let natural = (face.ascent() + face.descent() + face.line_gap()) * scale;
        let line_height = natural * multiplier;
        let content = (face.ascent() + face.descent()) * scale;
        // CSS-style half-leading: the glyph area is centred inside the line box.
        let baseline_offset = (line_height - content) / 2.0 + face.ascent() * scale;

        let limit = match max_width {
            Some(w) if text.wrap && w.is_finite() => Some(w.max(0.0)),
            _ => None,
        };
        let mut lines = Vec::new();
        for paragraph in normalize_text(&text.content).split('\n') {
            let glyphs: Vec<(char, u16, f32)> = paragraph
                .chars()
                .map(|ch| {
                    let glyph = face.glyph_index(ch);
                    (ch, glyph, face.advance(glyph) * scale)
                })
                .collect();
            break_paragraph(&glyphs, limit, &mut lines);
        }
        let width = lines.iter().map(|l: &Line| l.width).fold(0.0, f32::max);
        let height = lines.len() as f32 * line_height;
        Some(TextLayout {
            face: resolved.face,
            synthetic_italic: resolved.synthetic_italic,
            substituted_from: resolved.substituted_from,
            size: text.size,
            line_height,
            baseline_offset,
            lines,
            width,
            height,
        })
    }
}

fn indices_of(entries: &[Entry], family: &str) -> Vec<usize> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.family == family)
        .map(|(i, _)| i)
        .collect()
}

impl TextMeasurer for FontBook {
    /// Whole-pixel size (rounded up) so a box sized from it never clips its own text.
    fn measure(&self, text: &TextData, max_width: Option<f32>) -> Size {
        match self.layout(text, max_width) {
            Some(layout) => Size::new(layout.width.ceil(), layout.height.ceil()),
            None => Size::new(f32::NAN, f32::NAN),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Glyph id and the x offset of its origin from the start of the line, in design units.
    pub glyphs: Vec<(u16, f32)>,
    pub width: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextLayout {
    pub face: FaceId,
    pub synthetic_italic: bool,
    pub substituted_from: Option<String>,
    pub size: f32,
    pub line_height: f32,
    /// Distance from the top of a line box to its baseline.
    pub baseline_offset: f32,
    pub lines: Vec<Line>,
    pub width: f32,
    pub height: f32,
}

impl TextLayout {
    fn block_origin(&self, rect: &Rect, align_v: TextAlignV) -> f32 {
        match align_v {
            TextAlignV::Top => rect.y,
            TextAlignV::Center => rect.y + (rect.h - self.height) / 2.0,
            TextAlignV::Bottom => rect.y + rect.h - self.height,
        }
    }

    fn line_origin(&self, rect: &Rect, align_h: TextAlignH, line: &Line) -> f32 {
        match align_h {
            TextAlignH::Left => rect.x,
            TextAlignH::Center => rect.x + (rect.w - line.width) / 2.0,
            TextAlignH::Right => rect.x + rect.w - line.width,
        }
    }

    /// Positions every glyph inside `rect` (the node's world rectangle).
    pub fn place(
        &self,
        rect: &Rect,
        align_h: TextAlignH,
        align_v: TextAlignV,
    ) -> Vec<GlyphInstance> {
        let top = self.block_origin(rect, align_v);
        let shear = if self.synthetic_italic {
            SYNTHETIC_ITALIC_SHEAR
        } else {
            0.0
        };
        let mut out = Vec::new();
        for (index, line) in self.lines.iter().enumerate() {
            let x0 = self.line_origin(rect, align_h, line);
            let baseline = top + index as f32 * self.line_height + self.baseline_offset;
            for &(glyph, offset) in &line.glyphs {
                out.push(GlyphInstance {
                    face: self.face,
                    glyph,
                    x: x0 + offset,
                    y: baseline,
                    size: self.size,
                    shear,
                });
            }
        }
        out
    }

    /// Box that surely contains all ink: used to skip text that is off screen.
    pub fn bounds(&self, rect: &Rect, align_h: TextAlignH, align_v: TextAlignV) -> Rect {
        let top = self.block_origin(rect, align_v);
        let mut x0 = f32::MAX;
        let mut x1 = f32::MIN;
        for line in &self.lines {
            let start = self.line_origin(rect, align_h, line);
            x0 = x0.min(start);
            x1 = x1.max(start + line.width);
        }
        if x0 > x1 {
            x0 = rect.x;
            x1 = rect.x;
        }
        // ascenders/descenders and the italic shear stay within one em around the glyph origins
        let pad = self.size;
        Rect::new(
            x0 - pad,
            top - pad,
            (x1 - x0) + 2.0 * pad,
            self.height + 2.0 * pad,
        )
    }
}

/// Unifies line endings, expands tabs and drops other control characters.
pub fn normalize_text(content: &str) -> String {
    let mut out = String::with_capacity(content.len().min(MAX_LAYOUT_CHARS));
    let mut chars = content.chars().peekable();
    let mut count = 0;
    while let Some(ch) = chars.next() {
        count += 1;
        if count > MAX_LAYOUT_CHARS {
            break;
        }
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('\n');
            }
            '\n' => out.push('\n'),
            '\t' => out.extend(std::iter::repeat_n(' ', TAB_SPACES)),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Greedy word wrap of one paragraph. Spaces that would end a line are dropped; a word wider than the
/// limit is split between glyphs, with at least one glyph per line so the loop always advances.
fn break_paragraph(glyphs: &[(char, u16, f32)], limit: Option<f32>, lines: &mut Vec<Line>) {
    let mut current = Line {
        glyphs: Vec::new(),
        width: 0.0,
    };
    let mut pending_spaces: Vec<(u16, f32)> = Vec::new();
    let mut pending_width = 0.0_f32;
    let mut index = 0;

    let finish = |current: &mut Line, lines: &mut Vec<Line>| {
        lines.push(std::mem::replace(
            current,
            Line {
                glyphs: Vec::new(),
                width: 0.0,
            },
        ));
    };

    while index < glyphs.len() {
        if glyphs[index].0 == ' ' {
            pending_spaces.push((glyphs[index].1, glyphs[index].2));
            pending_width += glyphs[index].2;
            index += 1;
            continue;
        }
        let word_start = index;
        let mut word_width = 0.0;
        while index < glyphs.len() && glyphs[index].0 != ' ' {
            word_width += glyphs[index].2;
            index += 1;
        }
        let word = &glyphs[word_start..index];

        let fits =
            |used: f32| limit.is_none_or(|l| used + pending_width + word_width <= l + WRAP_EPSILON);
        if !current.glyphs.is_empty() && !fits(current.width) {
            finish(&mut current, lines);
            pending_spaces.clear();
            pending_width = 0.0;
        }
        if current.glyphs.is_empty()
            && limit.is_some_and(|l| pending_width + word_width > l + WRAP_EPSILON)
        {
            // leading spaces are kept only while the whole word still fits next to them
            pending_spaces.clear();
        }
        for &(glyph, advance) in &pending_spaces {
            current.glyphs.push((glyph, current.width));
            current.width += advance;
        }
        pending_spaces.clear();
        pending_width = 0.0;

        for &(_, glyph, advance) in word {
            let overflow = limit.is_some_and(|l| current.width + advance > l + WRAP_EPSILON);
            if overflow && !current.glyphs.is_empty() {
                finish(&mut current, lines);
            }
            current.glyphs.push((glyph, current.width));
            current.width += advance;
        }
    }
    finish(&mut current, lines);
}

#[cfg(all(test, feature = "bundled-fonts"))]
mod tests {
    use super::*;
    use crate::geom::RectExt;
    use pocketframe_core::color::Rgba;

    fn td(content: &str, size: f32) -> TextData {
        TextData::new(content, size, Rgba::WHITE)
    }

    fn weight_of(book: &FontBook, request: &Resolved) -> (u16, bool) {
        let entry = &book.inner.entries[request.face.0 as usize];
        (entry.weight, entry.italic)
    }

    #[test]
    fn faces_are_chosen_by_nearest_weight_with_ties_going_heavier() {
        let book = FontBook::bundled();
        let pick = |family: &str, weight: u16, italic: bool| {
            let r = book.resolve(family, weight, italic).unwrap();
            (weight_of(&book, &r), r.synthetic_italic, r.substituted_from)
        };
        assert_eq!(pick("Poppins", 400, false).0, (400, false));
        assert_eq!(pick("Poppins", 300, false).0, (400, false));
        assert_eq!(pick("poppins", 500, false).0, (500, false));
        assert_eq!(
            pick("Poppins", 600, false).0,
            (700, false),
            "600 is equally far from 500 and 700"
        );
        assert_eq!(pick("Poppins", 900, false).0, (700, false));
        assert_eq!(pick("Poppins", 500, true).0, (500, true));
        assert!(!pick("Poppins", 500, true).1);
    }

    #[test]
    fn unknown_families_fall_back_and_only_gotham_is_silent() {
        let book = FontBook::bundled();
        assert_eq!(
            book.resolve("Gotham", 400, false).unwrap().substituted_from,
            None
        );
        assert_eq!(
            book.resolve(" GOTHAM ", 400, false)
                .unwrap()
                .substituted_from,
            None
        );
        assert_eq!(
            book.resolve("Comic Sans", 400, false)
                .unwrap()
                .substituted_from
                .as_deref(),
            Some("Comic Sans")
        );
        assert!(FontBook::empty().resolve("Poppins", 400, false).is_none());
    }

    #[test]
    fn faces_without_an_italic_are_sheared() {
        let regular_only = FontBook::builder()
            .add_face(
                "Solo",
                400,
                false,
                &include_bytes!("../assets/fonts/Poppins-Regular.ttf")[..],
            )
            .unwrap()
            .build();
        let r = regular_only.resolve("Solo", 700, true).unwrap();
        assert!(r.synthetic_italic);
        let layout = regular_only
            .layout(
                &TextData {
                    italic: true,
                    ..td("A", 20.0)
                },
                None,
            )
            .unwrap();
        let glyphs = layout.place(
            &Rect::new(0.0, 0.0, 100.0, 40.0),
            TextAlignH::Left,
            TextAlignV::Top,
        );
        assert_eq!(glyphs[0].shear, SYNTHETIC_ITALIC_SHEAR);
    }

    #[test]
    fn single_line_width_is_the_sum_of_advances() {
        let book = FontBook::bundled();
        // advances in font units (PIL/FreeType, Poppins-Regular, size 1000): H 692, i 246, space 267;
        // FreeType measured the whole string "Hi Hi" as 2143
        let layout = book.layout(&td("Hi Hi", 1000.0), None).unwrap();
        let expected = 692.0 + 246.0 + 267.0 + 692.0 + 246.0;
        assert_eq!(expected, 2143.0);
        assert!(
            (layout.width - expected).abs() < 1.0,
            "{} vs {expected}",
            layout.width
        );
        assert_eq!(layout.lines.len(), 1);
    }

    #[test]
    fn line_height_follows_the_hhea_metrics_and_the_multiplier() {
        let book = FontBook::bundled();
        let natural = book.layout(&td("x", 20.0), None).unwrap();
        assert!(
            (natural.line_height - 30.0).abs() < 1e-3,
            "(1050+350+100)/1000 em"
        );
        // half-leading is gap/2 = 1 px, so the baseline sits at 1 + 21
        assert!((natural.baseline_offset - 22.0).abs() < 1e-3);
        let tight = book
            .layout(
                &TextData {
                    line_height: 0.8,
                    ..td("x", 20.0)
                },
                None,
            )
            .unwrap();
        assert!((tight.line_height - 24.0).abs() < 1e-3);
        // glyph area 28 px centred in a 24 px line box: half-leading -2, ascent 21
        assert!((tight.baseline_offset - 19.0).abs() < 1e-3);
    }

    #[test]
    fn wrapping_breaks_between_words_and_never_loses_glyphs() {
        let book = FontBook::bundled();
        let text = TextData {
            wrap: true,
            ..td("alpha beta gamma delta", 20.0)
        };
        let wide = book.layout(&text, Some(10_000.0)).unwrap();
        assert_eq!(wide.lines.len(), 1);
        let narrow = book.layout(&text, Some(wide.width * 0.55)).unwrap();
        assert!(narrow.lines.len() >= 2);
        let glyph_total: usize = narrow.lines.iter().map(|l| l.glyphs.len()).sum();
        let letters = "alpha beta gamma delta"
            .chars()
            .filter(|c| *c != ' ')
            .count();
        assert!(
            glyph_total >= letters,
            "spaces may be dropped at breaks, letters never"
        );
        for line in &narrow.lines {
            assert!(
                line.width <= wide.width * 0.55 + 0.01,
                "line wider than the limit"
            );
        }
        // not wrapping: the limit is ignored
        let plain = book
            .layout(
                &TextData {
                    wrap: false,
                    ..text.clone()
                },
                Some(5.0),
            )
            .unwrap();
        assert_eq!(plain.lines.len(), 1);
    }

    #[test]
    fn exact_fit_does_not_wrap_and_long_words_are_split() {
        let book = FontBook::bundled();
        let text = TextData {
            wrap: true,
            ..td("Hello world", 18.0)
        };
        let single = book
            .layout(
                &TextData {
                    wrap: false,
                    ..text.clone()
                },
                None,
            )
            .unwrap();
        assert_eq!(
            book.layout(&text, Some(single.width)).unwrap().lines.len(),
            1
        );
        let giant = TextData {
            wrap: true,
            ..td("Supercalifragilistic", 18.0)
        };
        let split = book.layout(&giant, Some(60.0)).unwrap();
        assert!(split.lines.len() > 1);
        assert!(split
            .lines
            .iter()
            .all(|l| !l.glyphs.is_empty() && l.width <= 60.0 + 0.01));
        let tiny = book.layout(&giant, Some(0.0)).unwrap();
        assert_eq!(
            tiny.lines.len(),
            "Supercalifragilistic".len(),
            "one glyph per line when nothing fits"
        );
    }

    #[test]
    fn newlines_tabs_and_control_characters() {
        assert_eq!(normalize_text("a\r\nb\rc\td\u{7}e"), "a\nb\nc    de");
        let book = FontBook::bundled();
        let layout = book.layout(&td("one\ntwo\n\nfour", 16.0), None).unwrap();
        assert_eq!(layout.lines.len(), 4);
        assert!(layout.lines[2].glyphs.is_empty());
        let empty = book.layout(&td("", 16.0), None).unwrap();
        assert_eq!(empty.lines.len(), 1);
        assert_eq!(empty.width, 0.0);
        let trailing = book.layout(&td("hi   ", 16.0), None).unwrap();
        let bare = book.layout(&td("hi", 16.0), None).unwrap();
        assert_eq!(
            trailing.width, bare.width,
            "trailing spaces hang outside the line"
        );
    }

    #[test]
    fn measurer_agrees_with_the_layout_and_reports_missing_fonts_as_nan() {
        let book = FontBook::bundled();
        let text = TextData {
            wrap: true,
            ..td("The quick brown fox jumps over the lazy dog", 16.0)
        };
        let layout = book.layout(&text, Some(120.0)).unwrap();
        let size = book.measure(&text, Some(120.0));
        assert_eq!(size.w, layout.width.ceil());
        assert_eq!(size.h, layout.height.ceil());
        assert!(size.w <= 121.0);
        let nan = FontBook::empty().measure(&text, None);
        assert!(nan.w.is_nan() && nan.h.is_nan());
        assert!(book.layout(&td("x", 0.0), None).is_none());
        assert!(book.layout(&td("x", f32::NAN), None).is_none());
    }

    #[test]
    fn placement_honours_alignment() {
        let book = FontBook::bundled();
        let layout = book.layout(&td("MM", 20.0), None).unwrap();
        let rect = Rect::new(100.0, 50.0, 200.0, 60.0);
        let left = layout.place(&rect, TextAlignH::Left, TextAlignV::Top);
        let center = layout.place(&rect, TextAlignH::Center, TextAlignV::Center);
        let right = layout.place(&rect, TextAlignH::Right, TextAlignV::Bottom);
        assert_eq!(left[0].x, 100.0);
        assert!((center[0].x - (100.0 + (200.0 - layout.width) / 2.0)).abs() < 1e-3);
        assert!((right[1].x - (300.0 - layout.width + layout.lines[0].glyphs[1].1)).abs() < 1e-3);
        assert!((left[0].y - (50.0 + layout.baseline_offset)).abs() < 1e-3);
        assert!(
            (center[0].y - (50.0 + (60.0 - layout.height) / 2.0 + layout.baseline_offset)).abs()
                < 1e-3
        );
        assert!((right[0].y - (110.0 - layout.height + layout.baseline_offset)).abs() < 1e-3);
        let b = layout.bounds(&rect, TextAlignH::Left, TextAlignV::Top);
        assert!(b.x <= 100.0 && b.right() >= 100.0 + layout.width && b.y <= 50.0);
    }
}

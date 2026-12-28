// Rust 2021 | crates/render/src/font.rs | TrueType (glyf) parser: metrics, cmap, glyph outlines | all targets
//! Reads only what text layout and drawing need. Every read is bounds-checked and every loop is
//! bounded, so a damaged or hostile font yields an error instead of a panic.
//!
//! Not supported (documented limits, not silent failures): OpenType-CFF outlines, TrueType
//! collections, variable fonts (the default instance is used), kerning/GPOS/GSUB shaping, hinting,
//! composite glyphs positioned by point matching, colour glyphs.
use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

/// Upper bound on points per glyph; the format itself allows 65535.
const MAX_GLYPH_POINTS: usize = 20_000;
const MAX_COMPOSITE_DEPTH: usize = 8;
const MAX_COMPONENTS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontError {
    Truncated,
    MissingTable(&'static str),
    Unsupported(&'static str),
    Invalid(&'static str),
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FontError::Truncated => write!(f, "font data is truncated"),
            FontError::MissingTable(t) => write!(f, "font has no '{t}' table"),
            FontError::Unsupported(what) => write!(f, "unsupported font feature: {what}"),
            FontError::Invalid(what) => write!(f, "invalid font data: {what}"),
        }
    }
}

impl std::error::Error for FontError {}

/// Glyph outline commands in font units, y pointing up. Curves are quadratic (TrueType).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathCmd {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Close,
}

pub type Outline = Vec<PathCmd>;

fn u16_at(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn i16_at(data: &[u8], offset: usize) -> Option<i16> {
    u16_at(data, offset).map(|v| v as i16)
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

#[derive(Debug, Clone, Copy)]
struct Cmap {
    format: u16,
    /// Absolute offset of the subtable.
    offset: usize,
}

pub struct Face {
    data: Cow<'static, [u8]>,
    units_per_em: u16,
    num_glyphs: u16,
    long_loca: bool,
    ascent: i16,
    descent: i16,
    line_gap: i16,
    num_h_metrics: u16,
    glyf: Range<usize>,
    loca: Range<usize>,
    hmtx: Range<usize>,
    cmap: Cmap,
}

impl fmt::Debug for Face {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Face")
            .field("units_per_em", &self.units_per_em)
            .field("num_glyphs", &self.num_glyphs)
            .finish()
    }
}

impl Face {
    pub fn from_bytes(data: impl Into<Cow<'static, [u8]>>) -> Result<Face, FontError> {
        let data: Cow<'static, [u8]> = data.into();
        let bytes: &[u8] = &data;
        let version = u32_at(bytes, 0).ok_or(FontError::Truncated)?;
        match version {
            0x0001_0000 | 0x7472_7565 => {}
            0x4F54_544F => return Err(FontError::Unsupported("OpenType-CFF outlines")),
            0x7474_6366 => return Err(FontError::Unsupported("font collections")),
            _ => return Err(FontError::Invalid("not a TrueType font")),
        }
        let table_count = usize::from(u16_at(bytes, 4).ok_or(FontError::Truncated)?);
        let find = |tag: &'static str| -> Result<Range<usize>, FontError> {
            for index in 0..table_count {
                let record = 12 + index * 16;
                let tag_bytes = bytes.get(record..record + 4).ok_or(FontError::Truncated)?;
                if tag_bytes == tag.as_bytes() {
                    let offset = u32_at(bytes, record + 8).ok_or(FontError::Truncated)? as usize;
                    let length = u32_at(bytes, record + 12).ok_or(FontError::Truncated)? as usize;
                    let end = offset
                        .checked_add(length)
                        .ok_or(FontError::Invalid("table range"))?;
                    if end > bytes.len() {
                        return Err(FontError::Truncated);
                    }
                    return Ok(offset..end);
                }
            }
            Err(FontError::MissingTable(tag))
        };

        let head = find("head")?;
        let maxp = find("maxp")?;
        let hhea = find("hhea")?;
        let hmtx = find("hmtx")?;
        let loca = find("loca")?;
        let glyf = find("glyf").map_err(|e| match e {
            FontError::MissingTable(_) => FontError::Unsupported("fonts without a glyf table"),
            other => other,
        })?;
        let cmap_table = find("cmap")?;

        if head.len() < 54 || maxp.len() < 6 || hhea.len() < 36 {
            return Err(FontError::Truncated);
        }
        let units_per_em = u16_at(bytes, head.start + 18).ok_or(FontError::Truncated)?;
        if !(16..=16_384).contains(&units_per_em) {
            return Err(FontError::Invalid("unitsPerEm"));
        }
        let long_loca = match i16_at(bytes, head.start + 50).ok_or(FontError::Truncated)? {
            0 => false,
            1 => true,
            _ => return Err(FontError::Invalid("indexToLocFormat")),
        };
        let num_glyphs = u16_at(bytes, maxp.start + 4).ok_or(FontError::Truncated)?;
        if num_glyphs == 0 {
            return Err(FontError::Invalid("no glyphs"));
        }
        let ascent = i16_at(bytes, hhea.start + 4).ok_or(FontError::Truncated)?;
        let descent = i16_at(bytes, hhea.start + 6).ok_or(FontError::Truncated)?;
        let line_gap = i16_at(bytes, hhea.start + 8).ok_or(FontError::Truncated)?;
        let num_h_metrics = u16_at(bytes, hhea.start + 34).ok_or(FontError::Truncated)?;
        if num_h_metrics == 0 || hmtx.len() < usize::from(num_h_metrics) * 4 {
            return Err(FontError::Invalid("hmtx"));
        }
        let loca_entry = if long_loca { 4 } else { 2 };
        if loca.len() < (usize::from(num_glyphs) + 1) * loca_entry {
            return Err(FontError::Invalid("loca"));
        }
        let cmap = pick_cmap(bytes, cmap_table)?;

        Ok(Face {
            data,
            units_per_em,
            num_glyphs,
            long_loca,
            ascent,
            descent,
            line_gap,
            num_h_metrics,
            glyf,
            loca,
            hmtx,
            cmap,
        })
    }

    pub fn units_per_em(&self) -> f32 {
        f32::from(self.units_per_em)
    }

    pub fn glyph_count(&self) -> u16 {
        self.num_glyphs
    }

    /// Typographic ascent, positive, in font units (hhea).
    pub fn ascent(&self) -> f32 {
        f32::from(self.ascent)
    }

    /// Typographic descent, positive, in font units (hhea stores it negative).
    pub fn descent(&self) -> f32 {
        -f32::from(self.descent)
    }

    pub fn line_gap(&self) -> f32 {
        f32::from(self.line_gap.max(0))
    }

    /// Glyph index of `ch`, or 0 (`.notdef`) when the font has no glyph for it.
    pub fn glyph_index(&self, ch: char) -> u16 {
        let code = ch as u32;
        let found = match self.cmap.format {
            4 => lookup_format4(&self.data, self.cmap.offset, code),
            12 => lookup_format12(&self.data, self.cmap.offset, code),
            _ => None,
        };
        match found {
            Some(glyph) if glyph < self.num_glyphs => glyph,
            _ => 0,
        }
    }

    pub fn has_glyph(&self, ch: char) -> bool {
        self.glyph_index(ch) != 0
    }

    /// Horizontal advance in font units; 0 for glyph ids outside the font.
    pub fn advance(&self, glyph: u16) -> f32 {
        if glyph >= self.num_glyphs {
            return 0.0;
        }
        let index = glyph.min(self.num_h_metrics - 1);
        let offset = self.hmtx.start + usize::from(index) * 4;
        f32::from(u16_at(&self.data, offset).unwrap_or(0))
    }

    /// Outline of `glyph` in font units. Empty for blank glyphs such as the space.
    pub fn outline(&self, glyph: u16) -> Result<Outline, FontError> {
        let mut out = Outline::new();
        let mut budget = Budget {
            components: MAX_COMPONENTS,
            points: MAX_GLYPH_POINTS,
        };
        self.append_glyph(glyph, 0, &mut out, &mut budget)?;
        Ok(out)
    }

    fn glyph_data(&self, glyph: u16) -> Result<&[u8], FontError> {
        if glyph >= self.num_glyphs {
            return Err(FontError::Invalid("glyph id out of range"));
        }
        let loca = &self.data[self.loca.clone()];
        let (start, end) = if self.long_loca {
            let a = u32_at(loca, usize::from(glyph) * 4).ok_or(FontError::Truncated)? as usize;
            let b = u32_at(loca, usize::from(glyph) * 4 + 4).ok_or(FontError::Truncated)? as usize;
            (a, b)
        } else {
            let a =
                usize::from(u16_at(loca, usize::from(glyph) * 2).ok_or(FontError::Truncated)?) * 2;
            let b =
                usize::from(u16_at(loca, usize::from(glyph) * 2 + 2).ok_or(FontError::Truncated)?)
                    * 2;
            (a, b)
        };
        if start == end {
            return Ok(&[]);
        }
        let glyf = &self.data[self.glyf.clone()];
        if start > end || end > glyf.len() {
            return Err(FontError::Invalid("glyph range"));
        }
        Ok(&glyf[start..end])
    }

    fn append_glyph(
        &self,
        glyph: u16,
        depth: usize,
        out: &mut Outline,
        budget: &mut Budget,
    ) -> Result<(), FontError> {
        let data = self.glyph_data(glyph)?;
        if data.is_empty() {
            return Ok(());
        }
        let contours = i16_at(data, 0).ok_or(FontError::Truncated)?;
        if contours >= 0 {
            return parse_simple(data, usize::try_from(contours).unwrap_or(0), out, budget);
        }
        if depth >= MAX_COMPOSITE_DEPTH {
            return Err(FontError::Invalid("composite glyph nesting"));
        }
        let mut cursor = 10;
        loop {
            if budget.components == 0 {
                return Err(FontError::Invalid("too many glyph components"));
            }
            budget.components -= 1;
            let flags = u16_at(data, cursor).ok_or(FontError::Truncated)?;
            let component = u16_at(data, cursor + 2).ok_or(FontError::Truncated)?;
            cursor += 4;
            if flags & 0x0002 == 0 {
                return Err(FontError::Unsupported(
                    "composite glyphs placed by point matching",
                ));
            }
            let (dx, dy) = if flags & 0x0001 != 0 {
                let a = i16_at(data, cursor).ok_or(FontError::Truncated)?;
                let b = i16_at(data, cursor + 2).ok_or(FontError::Truncated)?;
                cursor += 4;
                (f32::from(a), f32::from(b))
            } else {
                let a = *data.get(cursor).ok_or(FontError::Truncated)? as i8;
                let b = *data.get(cursor + 1).ok_or(FontError::Truncated)? as i8;
                cursor += 2;
                (f32::from(a), f32::from(b))
            };
            let f2dot14 = |at: usize| i16_at(data, at).map(|v| f32::from(v) / 16_384.0);
            // x' = xx*x + xy*y + dx, y' = yx*x + yy*y + dy (file order: xx, yx, xy, yy)
            let (xx, yx, xy, yy) = if flags & 0x0008 != 0 {
                let s = f2dot14(cursor).ok_or(FontError::Truncated)?;
                cursor += 2;
                (s, 0.0, 0.0, s)
            } else if flags & 0x0040 != 0 {
                let sx = f2dot14(cursor).ok_or(FontError::Truncated)?;
                let sy = f2dot14(cursor + 2).ok_or(FontError::Truncated)?;
                cursor += 4;
                (sx, 0.0, 0.0, sy)
            } else if flags & 0x0080 != 0 {
                let a = f2dot14(cursor).ok_or(FontError::Truncated)?;
                let b = f2dot14(cursor + 2).ok_or(FontError::Truncated)?;
                let c = f2dot14(cursor + 4).ok_or(FontError::Truncated)?;
                let d = f2dot14(cursor + 6).ok_or(FontError::Truncated)?;
                cursor += 8;
                (a, b, c, d)
            } else {
                (1.0, 0.0, 0.0, 1.0)
            };

            let mut part = Outline::new();
            self.append_glyph(component, depth + 1, &mut part, budget)?;
            let map = |x: f32, y: f32| (xx * x + xy * y + dx, yx * x + yy * y + dy);
            for cmd in part {
                out.push(match cmd {
                    PathCmd::Move(x, y) => {
                        let (x, y) = map(x, y);
                        PathCmd::Move(x, y)
                    }
                    PathCmd::Line(x, y) => {
                        let (x, y) = map(x, y);
                        PathCmd::Line(x, y)
                    }
                    PathCmd::Quad(cx, cy, x, y) => {
                        let (cx, cy) = map(cx, cy);
                        let (x, y) = map(x, y);
                        PathCmd::Quad(cx, cy, x, y)
                    }
                    PathCmd::Close => PathCmd::Close,
                });
            }
            if flags & 0x0020 == 0 {
                return Ok(());
            }
        }
    }
}

struct Budget {
    components: usize,
    points: usize,
}

#[derive(Clone, Copy)]
struct Pt {
    x: f32,
    y: f32,
    on: bool,
}

fn parse_simple(
    data: &[u8],
    contours: usize,
    out: &mut Outline,
    budget: &mut Budget,
) -> Result<(), FontError> {
    if contours == 0 {
        return Ok(());
    }
    let mut ends = Vec::with_capacity(contours);
    let mut previous: Option<usize> = None;
    for index in 0..contours {
        let end = usize::from(u16_at(data, 10 + index * 2).ok_or(FontError::Truncated)?);
        if previous.is_some_and(|p| end <= p) {
            return Err(FontError::Invalid("contour end points are not ascending"));
        }
        previous = Some(end);
        ends.push(end);
    }
    let point_count = ends[contours - 1] + 1;
    if point_count > budget.points {
        return Err(FontError::Invalid("glyph has too many points"));
    }
    budget.points -= point_count;

    let instruction_length =
        usize::from(u16_at(data, 10 + contours * 2).ok_or(FontError::Truncated)?);
    let mut cursor = 10 + contours * 2 + 2 + instruction_length;

    let mut flags = Vec::with_capacity(point_count);
    while flags.len() < point_count {
        let flag = *data.get(cursor).ok_or(FontError::Truncated)?;
        cursor += 1;
        flags.push(flag);
        if flag & 0x08 != 0 {
            let repeat = usize::from(*data.get(cursor).ok_or(FontError::Truncated)?);
            cursor += 1;
            for _ in 0..repeat {
                if flags.len() >= point_count {
                    return Err(FontError::Invalid("flag repeat overruns the glyph"));
                }
                flags.push(flag);
            }
        }
    }

    let mut read_axis = |short: u8, same: u8| -> Result<Vec<f32>, FontError> {
        let mut values = Vec::with_capacity(point_count);
        let mut value = 0_i32;
        for flag in &flags {
            if flag & short != 0 {
                let delta = i32::from(*data.get(cursor).ok_or(FontError::Truncated)?);
                cursor += 1;
                value += if flag & same != 0 { delta } else { -delta };
            } else if flag & same == 0 {
                value += i32::from(i16_at(data, cursor).ok_or(FontError::Truncated)?);
                cursor += 2;
            }
            values.push(value as f32);
        }
        Ok(values)
    };
    let xs = read_axis(0x02, 0x10)?;
    let ys = read_axis(0x04, 0x20)?;

    let mut start = 0;
    for end in ends {
        let contour: Vec<Pt> = (start..=end)
            .map(|i| Pt {
                x: xs[i],
                y: ys[i],
                on: flags[i] & 0x01 != 0,
            })
            .collect();
        emit_contour(&contour, out);
        start = end + 1;
    }
    Ok(())
}

fn emit_contour(points: &[Pt], out: &mut Outline) {
    let count = points.len();
    if count < 2 {
        return;
    }
    let mid = |a: Pt, b: Pt| Pt {
        x: (a.x + b.x) * 0.5,
        y: (a.y + b.y) * 0.5,
        on: true,
    };
    let (start, mut rest): (Pt, Vec<Pt>) = if points[0].on {
        let mut rest = points[1..].to_vec();
        rest.push(points[0]);
        (points[0], rest)
    } else if points[count - 1].on {
        let mut rest = points[..count - 1].to_vec();
        rest.push(points[count - 1]);
        (points[count - 1], rest)
    } else {
        let start = mid(points[0], points[count - 1]);
        let mut rest = points.to_vec();
        rest.push(start);
        (start, rest)
    };
    out.push(PathCmd::Move(start.x, start.y));
    let mut pending: Option<Pt> = None;
    for point in rest.drain(..) {
        if point.on {
            match pending.take() {
                Some(control) => out.push(PathCmd::Quad(control.x, control.y, point.x, point.y)),
                None => out.push(PathCmd::Line(point.x, point.y)),
            }
        } else {
            if let Some(control) = pending {
                let m = mid(control, point);
                out.push(PathCmd::Quad(control.x, control.y, m.x, m.y));
            }
            pending = Some(point);
        }
    }
    out.push(PathCmd::Close);
}

fn pick_cmap(data: &[u8], table: Range<usize>) -> Result<Cmap, FontError> {
    let count = usize::from(u16_at(data, table.start + 2).ok_or(FontError::Truncated)?);
    let mut best: Option<(u8, Cmap)> = None;
    for index in 0..count {
        let record = table.start + 4 + index * 8;
        let platform = u16_at(data, record).ok_or(FontError::Truncated)?;
        let encoding = u16_at(data, record + 2).ok_or(FontError::Truncated)?;
        let offset = u32_at(data, record + 4).ok_or(FontError::Truncated)? as usize;
        let absolute = table
            .start
            .checked_add(offset)
            .ok_or(FontError::Invalid("cmap offset"))?;
        if absolute >= table.end {
            continue;
        }
        let format = u16_at(data, absolute).ok_or(FontError::Truncated)?;
        let score = match (platform, encoding, format) {
            (3, 10, 12) => 5,
            (0, 4 | 6, 12) => 4,
            (3, 1, 4) => 3,
            (0, _, 4) => 2,
            _ => continue,
        };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((
                score,
                Cmap {
                    format,
                    offset: absolute,
                },
            ));
        }
    }
    best.map(|(_, cmap)| cmap).ok_or(FontError::Unsupported(
        "no Unicode cmap subtable of format 4 or 12",
    ))
}

fn lookup_format4(data: &[u8], base: usize, code: u32) -> Option<u16> {
    if code > 0xFFFF {
        return None;
    }
    let code = code as u16;
    let seg_count = usize::from(u16_at(data, base + 6)? / 2);
    let end_codes = base + 14;
    let start_codes = end_codes + seg_count * 2 + 2;
    let deltas = start_codes + seg_count * 2;
    let range_offsets = deltas + seg_count * 2;
    let (mut low, mut high) = (0_usize, seg_count);
    while low < high {
        let mid = (low + high) / 2;
        if u16_at(data, end_codes + mid * 2)? < code {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    if low >= seg_count {
        return None;
    }
    let start = u16_at(data, start_codes + low * 2)?;
    if start > code {
        return None;
    }
    let delta = u16_at(data, deltas + low * 2)?;
    let range_offset = u16_at(data, range_offsets + low * 2)?;
    let glyph = if range_offset == 0 {
        code
    } else {
        let address =
            range_offsets + low * 2 + usize::from(range_offset) + usize::from(code - start) * 2;
        let raw = u16_at(data, address)?;
        if raw == 0 {
            return None;
        }
        raw
    };
    Some(glyph.wrapping_add(delta))
}

fn lookup_format12(data: &[u8], base: usize, code: u32) -> Option<u16> {
    let groups = u32_at(data, base + 12)? as usize;
    let first = base + 16;
    let (mut low, mut high) = (0_usize, groups);
    while low < high {
        let mid = (low + high) / 2;
        let record = first + mid * 12;
        let start = u32_at(data, record)?;
        let end = u32_at(data, record + 4)?;
        if code < start {
            high = mid;
        } else if code > end {
            low = mid + 1;
        } else {
            let glyph = u32_at(data, record + 8)?.checked_add(code - start)?;
            return u16::try_from(glyph).ok();
        }
    }
    None
}

#[cfg(all(test, feature = "bundled-fonts"))]
mod tests {
    use super::*;

    const REGULAR: &[u8] = include_bytes!("../assets/fonts/Poppins-Regular.ttf");
    const ALL: [&[u8]; 6] = [
        REGULAR,
        include_bytes!("../assets/fonts/Poppins-Medium.ttf"),
        include_bytes!("../assets/fonts/Poppins-Bold.ttf"),
        include_bytes!("../assets/fonts/Poppins-Italic.ttf"),
        include_bytes!("../assets/fonts/Poppins-MediumItalic.ttf"),
        include_bytes!("../assets/fonts/Poppins-BoldItalic.ttf"),
    ];

    fn bounds(outline: &Outline) -> (f32, f32, f32, f32) {
        let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        let mut add = |x: f32, y: f32| {
            b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
        };
        for cmd in outline {
            match *cmd {
                PathCmd::Move(x, y) | PathCmd::Line(x, y) => add(x, y),
                PathCmd::Quad(cx, cy, x, y) => {
                    add(cx, cy);
                    add(x, y);
                }
                PathCmd::Close => {}
            }
        }
        b
    }

    #[test]
    fn all_bundled_faces_parse_with_the_expected_metrics() {
        for data in ALL {
            let face = Face::from_bytes(data).expect("bundled face parses");
            assert_eq!(face.units_per_em(), 1000.0);
            // values measured from the hhea table with a separate script (see assets/fonts/README.md)
            assert_eq!(
                (face.ascent(), face.descent(), face.line_gap()),
                (1050.0, 350.0, 100.0)
            );
            assert_eq!(face.glyph_count(), 1060);
        }
    }

    #[test]
    fn cmap_maps_ascii_and_reports_missing_characters_as_notdef() {
        let face = Face::from_bytes(REGULAR).unwrap();
        assert!(face.has_glyph('A') && face.has_glyph('z') && face.has_glyph(' '));
        assert!(face.has_glyph('é') && face.has_glyph('€'));
        assert_ne!(face.glyph_index('A'), face.glyph_index('B'));
        assert_eq!(face.glyph_index('中'), 0);
        assert_eq!(face.glyph_index('\u{1F600}'), 0);
    }

    #[test]
    fn advances_match_freetype_measurements() {
        // PIL/FreeType (basic layout, size 1000) on Poppins-Regular.ttf: advance of each glyph in font units.
        let face = Face::from_bytes(REGULAR).unwrap();
        for (ch, expected) in [
            (' ', 267.0_f32),
            ('A', 674.0),
            ('i', 246.0),
            ('W', 976.0),
            ('0', 628.0),
            ('é', 620.0),
        ] {
            let got = face.advance(face.glyph_index(ch));
            assert!((got - expected).abs() <= 1.0, "{ch:?}: {got} vs {expected}");
        }
    }

    #[test]
    fn outlines_have_the_expected_structure() {
        let face = Face::from_bytes(REGULAR).unwrap();
        let space = face.outline(face.glyph_index(' ')).unwrap();
        assert!(space.is_empty());
        let o = face.outline(face.glyph_index('O')).unwrap();
        let closes = o.iter().filter(|c| matches!(c, PathCmd::Close)).count();
        assert_eq!(closes, 2, "an O has an outer and an inner contour");
        let (x0, y0, x1, y1) = bounds(&o);
        assert!(
            x0 >= 0.0 && x1 <= 1000.0 && y0 > -30.0 && y1 < 800.0,
            "{x0} {y0} {x1} {y1}"
        );
        // composite: e-acute is built from e plus an accent, so it is taller than a plain e
        let e = bounds(&face.outline(face.glyph_index('e')).unwrap());
        let eacute = bounds(&face.outline(face.glyph_index('é')).unwrap());
        assert!(
            eacute.3 > e.3 + 100.0,
            "accent missing: {eacute:?} vs {e:?}"
        );
        assert!(
            (eacute.0 - e.0).abs() < 60.0,
            "accent should not shift the base letter"
        );
    }

    #[test]
    fn every_glyph_of_every_face_parses_without_panicking() {
        for data in ALL {
            let face = Face::from_bytes(data).unwrap();
            let mut failures = 0;
            for glyph in 0..face.glyph_count() {
                if face.outline(glyph).is_err() {
                    failures += 1;
                }
            }
            assert_eq!(failures, 0, "bundled font should parse completely");
        }
    }

    #[test]
    fn truncated_and_corrupted_fonts_fail_cleanly() {
        let step = REGULAR.len() / 97;
        for cut in (0..REGULAR.len()).step_by(step.max(1)) {
            if let Ok(face) = Face::from_bytes(REGULAR[..cut].to_vec()) {
                for glyph in (0..face.glyph_count()).step_by(7) {
                    let _ = face.outline(glyph);
                }
            }
        }
        let mut seed = 0x9E37_79B9_u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for _ in 0..40 {
            let mut damaged = REGULAR.to_vec();
            for _ in 0..200 {
                let at = next() as usize % damaged.len();
                damaged[at] = next() as u8;
            }
            if let Ok(face) = Face::from_bytes(damaged) {
                for glyph in (0..face.glyph_count()).step_by(5) {
                    let _ = face.outline(glyph);
                }
                for ch in ['A', 'é', '€', 'z'] {
                    let _ = face.glyph_index(ch);
                    let _ = face.advance(face.glyph_index(ch));
                }
            }
        }
    }

    #[test]
    fn non_truetype_input_is_rejected_with_a_reason() {
        assert_eq!(
            Face::from_bytes(Vec::new()).unwrap_err(),
            FontError::Truncated
        );
        assert!(matches!(
            Face::from_bytes(b"OTTO\0\0\0\0\0\0\0\0".to_vec()),
            Err(FontError::Unsupported(_))
        ));
        assert!(matches!(
            Face::from_bytes(b"not a font at all".to_vec()),
            Err(FontError::Invalid(_))
        ));
    }
}

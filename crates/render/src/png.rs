// Rust 2021 | crates/render/src/png.rs | PNG decoder and encoder (zlib via flate2) | all targets
//! Decoder: every colour type and bit depth of the PNG specification, Adam7 interlacing, palette and
//! `tRNS` transparency; output is 8-bit straight-alpha RGBA (16-bit samples keep their high byte).
//! Gamma, ICC profiles and animation chunks are ignored. Output size and decompressed size are
//! bounded before anything is allocated. Encoder: 8-bit RGB (fully opaque input) or RGBA with
//! per-row adaptive filtering.
use std::fmt;
use std::io::{Read, Write};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;

/// Largest image the decoder accepts (width x height).
pub const MAX_DECODE_PIXELS: u64 = 36_000_000;
const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
/// Adam7 passes: x start, y start, x step, y step.
const ADAM7: [(usize, usize, usize, usize); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PngError {
    NotPng,
    Truncated,
    BadCrc,
    Invalid(&'static str),
    Unsupported(&'static str),
    TooLarge,
    Inflate(String),
}

impl fmt::Display for PngError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PngError::NotPng => write!(f, "not a PNG file"),
            PngError::Truncated => write!(f, "PNG data is truncated"),
            PngError::BadCrc => write!(f, "PNG chunk checksum mismatch"),
            PngError::Invalid(what) => write!(f, "invalid PNG: {what}"),
            PngError::Unsupported(what) => write!(f, "unsupported PNG feature: {what}"),
            PngError::TooLarge => write!(f, "PNG image is too large to decode"),
            PngError::Inflate(why) => write!(f, "cannot decompress PNG data: {why}"),
        }
    }
}

impl std::error::Error for PngError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    /// Straight (not premultiplied) RGBA, 4 bytes per pixel, row by row.
    pub rgba: Vec<u8>,
}

const fn crc_table() -> [u32; 256] {
    let mut table = [0_u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
}

const CRC_TABLE: [u32; 256] = crc_table();

pub fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for part in parts {
        for &byte in *part {
            crc = CRC_TABLE[((crc ^ u32::from(byte)) & 0xFF) as usize] ^ (crc >> 8);
        }
    }
    crc ^ 0xFFFF_FFFF
}

struct Header {
    width: usize,
    height: usize,
    depth: u8,
    color_type: u8,
    interlaced: bool,
}

impl Header {
    fn channels(&self) -> usize {
        match self.color_type {
            0 | 3 => 1,
            2 => 3,
            4 => 2,
            _ => 4,
        }
    }

    fn bits_per_pixel(&self) -> usize {
        self.channels() * usize::from(self.depth)
    }

    fn row_bytes(&self, width: usize) -> usize {
        (width * self.bits_per_pixel()).div_ceil(8)
    }
}

pub fn decode_png(bytes: &[u8]) -> Result<DecodedImage, PngError> {
    if bytes.len() < SIGNATURE.len() || bytes[..8] != SIGNATURE {
        return Err(PngError::NotPng);
    }
    let mut cursor = 8;
    let mut header: Option<Header> = None;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut transparency: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    let mut seen_end = false;
    while cursor + 12 <= bytes.len() && !seen_end {
        let length = u32::from_be_bytes([
            bytes[cursor],
            bytes[cursor + 1],
            bytes[cursor + 2],
            bytes[cursor + 3],
        ]) as usize;
        let kind: [u8; 4] = [
            bytes[cursor + 4],
            bytes[cursor + 5],
            bytes[cursor + 6],
            bytes[cursor + 7],
        ];
        let body_start = cursor + 8;
        let body_end = body_start.checked_add(length).ok_or(PngError::Truncated)?;
        let crc_end = body_end.checked_add(4).ok_or(PngError::Truncated)?;
        if crc_end > bytes.len() {
            return Err(PngError::Truncated);
        }
        let body = &bytes[body_start..body_end];
        let critical = kind[0] & 0x20 == 0;
        let stored = u32::from_be_bytes([
            bytes[body_end],
            bytes[body_end + 1],
            bytes[body_end + 2],
            bytes[body_end + 3],
        ]);
        if critical && crc32(&[&kind, body]) != stored {
            return Err(PngError::BadCrc);
        }
        match &kind {
            b"IHDR" => header = Some(parse_header(body)?),
            b"PLTE" => {
                if !body.len().is_multiple_of(3) || body.len() > 768 {
                    return Err(PngError::Invalid("palette length"));
                }
                palette = body.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
            }
            b"tRNS" => transparency = body.to_vec(),
            b"IDAT" => {
                if idat.len() + body.len() > 256 * 1024 * 1024 {
                    return Err(PngError::TooLarge);
                }
                idat.extend_from_slice(body);
            }
            b"IEND" => seen_end = true,
            _ => {
                if critical {
                    return Err(PngError::Unsupported("unknown critical chunk"));
                }
            }
        }
        cursor = crc_end;
    }
    let header = header.ok_or(PngError::Invalid("missing IHDR"))?;
    if idat.is_empty() {
        return Err(PngError::Invalid("missing image data"));
    }
    if header.color_type == 3 && palette.is_empty() {
        return Err(PngError::Invalid("palette image without PLTE"));
    }

    let passes = pass_layout(&header);
    let expected: usize = passes.iter().map(|p| p.rows * (1 + p.row_bytes)).sum();
    let mut raw = Vec::with_capacity(expected);
    ZlibDecoder::new(&idat[..])
        .take(expected as u64)
        .read_to_end(&mut raw)
        .map_err(|e| PngError::Inflate(e.to_string()))?;
    if raw.len() < expected {
        return Err(PngError::Truncated);
    }

    let mut rgba = vec![0_u8; header.width * header.height * 4];
    let mut offset = 0;
    for pass in &passes {
        if pass.rows == 0 || pass.columns == 0 {
            continue;
        }
        let size = pass.rows * (1 + pass.row_bytes);
        let mut data = raw[offset..offset + size].to_vec();
        offset += size;
        unfilter(
            &mut data,
            pass.rows,
            pass.row_bytes,
            header.bits_per_pixel().div_ceil(8).max(1),
        )?;
        for row in 0..pass.rows {
            let line = &data[row * (1 + pass.row_bytes) + 1..(row + 1) * (1 + pass.row_bytes)];
            for column in 0..pass.columns {
                let pixel = convert_pixel(&header, line, column, &palette, &transparency);
                let x = pass.x_start + column * pass.x_step;
                let y = pass.y_start + row * pass.y_step;
                let at = (y * header.width + x) * 4;
                rgba[at..at + 4].copy_from_slice(&pixel);
            }
        }
    }
    Ok(DecodedImage {
        width: header.width as u32,
        height: header.height as u32,
        rgba,
    })
}

fn parse_header(body: &[u8]) -> Result<Header, PngError> {
    if body.len() != 13 {
        return Err(PngError::Invalid("IHDR length"));
    }
    let width = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
    let height = u32::from_be_bytes([body[4], body[5], body[6], body[7]]);
    if width == 0 || height == 0 {
        return Err(PngError::Invalid("zero image size"));
    }
    if u64::from(width) * u64::from(height) > MAX_DECODE_PIXELS {
        return Err(PngError::TooLarge);
    }
    let (depth, color_type, compression, filter, interlace) =
        (body[8], body[9], body[10], body[11], body[12]);
    let allowed = match color_type {
        0 => [1, 2, 4, 8, 16].contains(&depth),
        2 | 4 | 6 => [8, 16].contains(&depth),
        3 => [1, 2, 4, 8].contains(&depth),
        _ => return Err(PngError::Invalid("colour type")),
    };
    if !allowed {
        return Err(PngError::Invalid("bit depth for this colour type"));
    }
    if compression != 0 || filter != 0 || interlace > 1 {
        return Err(PngError::Unsupported(
            "compression, filter or interlace method",
        ));
    }
    Ok(Header {
        width: width as usize,
        height: height as usize,
        depth,
        color_type,
        interlaced: interlace == 1,
    })
}

struct Pass {
    x_start: usize,
    y_start: usize,
    x_step: usize,
    y_step: usize,
    columns: usize,
    rows: usize,
    row_bytes: usize,
}

fn pass_layout(header: &Header) -> Vec<Pass> {
    if !header.interlaced {
        return vec![Pass {
            x_start: 0,
            y_start: 0,
            x_step: 1,
            y_step: 1,
            columns: header.width,
            rows: header.height,
            row_bytes: header.row_bytes(header.width),
        }];
    }
    ADAM7
        .iter()
        .map(|&(x_start, y_start, x_step, y_step)| {
            let columns = if header.width > x_start {
                (header.width - x_start).div_ceil(x_step)
            } else {
                0
            };
            let rows = if header.height > y_start {
                (header.height - y_start).div_ceil(y_step)
            } else {
                0
            };
            Pass {
                x_start,
                y_start,
                x_step,
                y_step,
                columns,
                rows,
                row_bytes: if columns == 0 {
                    0
                } else {
                    header.row_bytes(columns)
                },
            }
        })
        .collect()
}

/// Reverses the per-row filters in place; `data` holds `rows` rows of one filter byte plus `row_bytes`.
fn unfilter(data: &mut [u8], rows: usize, row_bytes: usize, bpp: usize) -> Result<(), PngError> {
    let stride = 1 + row_bytes;
    for row in 0..rows {
        let filter = data[row * stride];
        let (before, current) = data.split_at_mut(row * stride + 1);
        let current = &mut current[..row_bytes];
        let previous: &[u8] = if row == 0 {
            &[]
        } else {
            &before[(row - 1) * stride + 1..row * stride]
        };
        let up = |i: usize| previous.get(i).copied().unwrap_or(0);
        match filter {
            0 => {}
            1 => {
                for i in bpp..row_bytes {
                    current[i] = current[i].wrapping_add(current[i - bpp]);
                }
            }
            2 => {
                for (i, byte) in current.iter_mut().enumerate().take(row_bytes) {
                    *byte = byte.wrapping_add(up(i));
                }
            }
            3 => {
                for i in 0..row_bytes {
                    let left = if i >= bpp {
                        u16::from(current[i - bpp])
                    } else {
                        0
                    };
                    current[i] = current[i].wrapping_add(((left + u16::from(up(i))) / 2) as u8);
                }
            }
            4 => {
                for i in 0..row_bytes {
                    let left = if i >= bpp { current[i - bpp] } else { 0 };
                    let up_left = if i >= bpp { up(i - bpp) } else { 0 };
                    current[i] = current[i].wrapping_add(paeth(left, up(i), up_left));
                }
            }
            _ => return Err(PngError::Invalid("filter type")),
        }
    }
    Ok(())
}

fn paeth(left: u8, up: u8, up_left: u8) -> u8 {
    let (a, b, c) = (i32::from(left), i32::from(up), i32::from(up_left));
    let p = a + b - c;
    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
    if pa <= pb && pa <= pc {
        left
    } else if pb <= pc {
        up
    } else {
        up_left
    }
}

/// Sample `index` (0-based, in units of one channel) of a row, as a raw value of `depth` bits.
fn sample(header: &Header, line: &[u8], index: usize) -> u16 {
    match header.depth {
        16 => u16::from_be_bytes([line[index * 2], line[index * 2 + 1]]),
        8 => u16::from(line[index]),
        depth => {
            let depth = usize::from(depth);
            let bit = index * depth;
            let byte = line[bit / 8];
            let shift = 8 - depth - (bit % 8);
            u16::from((byte >> shift) & ((1_u8 << depth) - 1))
        }
    }
}

fn convert_pixel(
    header: &Header,
    line: &[u8],
    column: usize,
    palette: &[[u8; 3]],
    trns: &[u8],
) -> [u8; 4] {
    let channels = header.channels();
    let max = if header.depth == 16 {
        65_535_u32
    } else {
        (1_u32 << header.depth) - 1
    };
    let to8 = |v: u16| -> u8 {
        if header.depth == 16 {
            (v >> 8) as u8
        } else {
            ((u32::from(v) * 255 + max / 2) / max) as u8
        }
    };
    let s = |channel: usize| sample(header, line, column * channels + channel);
    let trns_value = |i: usize| -> Option<u16> {
        (trns.len() >= i * 2 + 2).then(|| u16::from_be_bytes([trns[i * 2], trns[i * 2 + 1]]))
    };
    match header.color_type {
        0 => {
            let v = s(0);
            let alpha = if trns_value(0) == Some(v) { 0 } else { 255 };
            let g = to8(v);
            [g, g, g, alpha]
        }
        2 => {
            let (r, g, b) = (s(0), s(1), s(2));
            let keyed =
                trns_value(0) == Some(r) && trns_value(1) == Some(g) && trns_value(2) == Some(b);
            [to8(r), to8(g), to8(b), if keyed { 0 } else { 255 }]
        }
        3 => {
            let index = usize::from(s(0));
            let [r, g, b] = palette.get(index).copied().unwrap_or([0, 0, 0]);
            [r, g, b, trns.get(index).copied().unwrap_or(255)]
        }
        4 => {
            let g = to8(s(0));
            [g, g, g, to8(s(1))]
        }
        _ => [to8(s(0)), to8(s(1)), to8(s(2)), to8(s(3))],
    }
}

/// Encodes straight-alpha RGBA. Fully opaque images are written as RGB (smaller files).
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, PngError> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 {
        return Err(PngError::Invalid("zero image size"));
    }
    if u64::from(width) * u64::from(height) > MAX_DECODE_PIXELS {
        return Err(PngError::TooLarge);
    }
    if rgba.len() != w * h * 4 {
        return Err(PngError::Invalid("pixel buffer length"));
    }
    let opaque = rgba.chunks_exact(4).all(|p| p[3] == 255);
    let (channels, color_type) = if opaque { (3, 2_u8) } else { (4, 6_u8) };
    let row_bytes = w * channels;
    let mut rows: Vec<u8> = Vec::with_capacity(h * (row_bytes + 1));
    let mut previous = vec![0_u8; row_bytes];
    let mut current = vec![0_u8; row_bytes];
    for y in 0..h {
        for x in 0..w {
            let src = &rgba[(y * w + x) * 4..(y * w + x) * 4 + 4];
            current[x * channels..x * channels + channels].copy_from_slice(&src[..channels]);
        }
        let (filter, filtered) = best_filter(&current, &previous, channels);
        rows.push(filter);
        rows.extend_from_slice(&filtered);
        std::mem::swap(&mut previous, &mut current);
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&rows)
        .map_err(|e| PngError::Inflate(e.to_string()))?;
    let compressed = encoder
        .finish()
        .map_err(|e| PngError::Inflate(e.to_string()))?;

    let mut out = Vec::with_capacity(compressed.len() + 64);
    out.extend_from_slice(&SIGNATURE);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, color_type, 0, 0, 0]);
    push_chunk(&mut out, b"IHDR", &ihdr);
    push_chunk(&mut out, b"IDAT", &compressed);
    push_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out.extend_from_slice(&crc32(&[kind, body]).to_be_bytes());
}

/// Tries the five PNG filters and keeps the one with the smallest sum of absolute (signed) values.
fn best_filter(current: &[u8], previous: &[u8], bpp: usize) -> (u8, Vec<u8>) {
    let mut best: Option<(u64, u8, Vec<u8>)> = None;
    for filter in 0..5_u8 {
        let mut out = Vec::with_capacity(current.len());
        for i in 0..current.len() {
            let left = if i >= bpp { current[i - bpp] } else { 0 };
            let up = previous[i];
            let up_left = if i >= bpp { previous[i - bpp] } else { 0 };
            let predicted = match filter {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                _ => paeth(left, up, up_left),
            };
            out.push(current[i].wrapping_sub(predicted));
        }
        let cost: u64 = out
            .iter()
            .map(|&b| u64::from((b as i8).unsigned_abs()))
            .sum();
        if best.as_ref().is_none_or(|(c, _, _)| cost < *c) {
            best = Some((cost, filter, out));
        }
    }
    let (_, filter, out) = best.expect("five filters were tried");
    (filter, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg(seed: &mut u32) -> u8 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*seed >> 24) as u8
    }

    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32(&[b"123456789"]), 0xCBF4_3926);
        assert_eq!(crc32(&[b"1234", b"56789"]), 0xCBF4_3926);
        assert_eq!(crc32(&[]), 0);
    }

    #[test]
    fn encode_decode_round_trip_rgba_and_rgb() {
        let mut seed = 7;
        for (w, h, opaque) in [
            (1_usize, 1_usize, true),
            (13, 7, false),
            (64, 33, true),
            (5, 40, false),
        ] {
            let mut rgba: Vec<u8> = (0..w * h * 4).map(|_| lcg(&mut seed)).collect();
            if opaque {
                rgba.chunks_exact_mut(4).for_each(|p| p[3] = 255);
            } else {
                rgba[3] = 0;
            }
            let png = encode_png(w as u32, h as u32, &rgba).unwrap();
            assert_eq!(&png[..8], &SIGNATURE);
            assert_eq!(
                png[25],
                if opaque { 2 } else { 6 },
                "colour type byte of IHDR"
            );
            let decoded = decode_png(&png).unwrap();
            assert_eq!((decoded.width as usize, decoded.height as usize), (w, h));
            assert_eq!(decoded.rgba, rgba);
        }
    }

    #[test]
    fn smooth_images_compress_and_use_filters() {
        let (w, h) = (128_usize, 128_usize);
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[x as u8 * 2, y as u8 * 2, 128, 255]);
            }
        }
        let png = encode_png(w as u32, h as u32, &rgba).unwrap();
        assert!(
            png.len() < w * h * 3 / 4,
            "gradient should compress well, got {}",
            png.len()
        );
        assert_eq!(decode_png(&png).unwrap().rgba, rgba);
    }

    #[test]
    fn encoder_rejects_bad_input() {
        assert!(encode_png(0, 4, &[]).is_err());
        assert!(encode_png(2, 2, &[0; 15]).is_err());
        assert_eq!(
            encode_png(10_000, 10_000, &[]).unwrap_err(),
            PngError::TooLarge
        );
    }

    #[test]
    fn decoder_rejects_damage_without_panicking() {
        let rgba: Vec<u8> = (0..16 * 16 * 4).map(|i| (i * 7) as u8).collect();
        let png = encode_png(16, 16, &rgba).unwrap();
        assert_eq!(decode_png(b"GIF89a").unwrap_err(), PngError::NotPng);
        assert_eq!(decode_png(&[]).unwrap_err(), PngError::NotPng);
        let iend_start = png.len() - 12;
        for cut in 0..iend_start {
            assert!(decode_png(&png[..cut]).is_err(), "cut at {cut} must fail");
        }
        for cut in iend_start..png.len() {
            // only the IEND marker is missing: the pixels are complete, so decoding may succeed
            let _ = decode_png(&png[..cut]);
        }
        let mut flipped = png.clone();
        flipped[20] ^= 0xFF;
        assert!(decode_png(&flipped).is_err(), "IHDR checksum");
        let mut seed = 99;
        for _ in 0..300 {
            let mut damaged = png.clone();
            for _ in 0..4 {
                let at = (lcg(&mut seed) as usize * 251 + lcg(&mut seed) as usize) % damaged.len();
                damaged[at] = lcg(&mut seed);
            }
            let _ = decode_png(&damaged);
        }
    }

    #[test]
    fn huge_dimensions_are_refused_before_allocating() {
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&100_000_u32.to_be_bytes());
        ihdr.extend_from_slice(&100_000_u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut png = SIGNATURE.to_vec();
        push_chunk(&mut png, b"IHDR", &ihdr);
        push_chunk(
            &mut png,
            b"IDAT",
            &[0x78, 0x9C, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01],
        );
        push_chunk(&mut png, b"IEND", &[]);
        assert_eq!(decode_png(&png).unwrap_err(), PngError::TooLarge);
    }

    /// Fixtures were written by tests/fixtures/generate_fixtures.py (Pillow decodes each of them to the
    /// bytes stored next to it) and cover every colour type, depths 1..16, tRNS and Adam7.
    #[test]
    fn decodes_the_reference_fixtures_like_pillow() {
        macro_rules! fixture {
            ($name:literal) => {
                (
                    $name,
                    &include_bytes!(concat!("../tests/fixtures/", $name, ".png"))[..],
                    &include_bytes!(concat!("../tests/fixtures/", $name, ".rgba"))[..],
                )
            };
        }
        let fixtures = [
            fixture!("rgb8"),
            fixture!("rgba8"),
            fixture!("gray8"),
            fixture!("graya8"),
            fixture!("gray1"),
            fixture!("gray2"),
            fixture!("gray4"),
            fixture!("palette8_trns"),
            fixture!("palette4"),
            fixture!("palette2"),
            fixture!("palette1"),
            fixture!("rgb16"),
            fixture!("rgba16"),
            fixture!("gray16"),
            fixture!("graya16"),
            fixture!("gray8_trns"),
            fixture!("rgb8_trns"),
            fixture!("rgb8_adam7"),
            fixture!("rgba8_adam7"),
            fixture!("palette4_adam7"),
            fixture!("gray1_adam7"),
            fixture!("rgb8_filters"),
        ];
        for (name, png, expected) in fixtures {
            let decoded = decode_png(png).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(decoded.rgba.len(), expected.len(), "{name}: size");
            assert_eq!(
                decoded.rgba, expected,
                "{name}: pixels differ from Pillow's decode"
            );
        }
    }
}

// Rust 2021 | crates/render/src/raster/glyph.rs | outline flattening and signed-area coverage accumulation | all targets
//! Signed-area accumulation (the method of font-rs/stb_truetype v2): every polygon edge adds the area
//! it sweeps to the cells of its row, and a running sum along the row gives exact coverage for
//! edges of any slope. The accumulator covers one region of the output; edges outside the region are
//! clipped (their winding contribution to the left is kept), so glyphs far larger than the screen
//! still cost only screen-sized memory.
//!
//! Coverage is |winding sum| clamped to 1: contours that overlap with the same orientation (accents
//! of composite glyphs) stay solid, holes of opposite orientation cancel.
use crate::font::PathCmd;

/// Largest deviation (device pixels) between a curve and its flattened polyline.
const FLATNESS: f32 = 0.05;
const MAX_CURVE_SEGMENTS: usize = 96;

pub struct Accumulator {
    width: usize,
    height: usize,
    stride: usize,
    cells: Vec<f32>,
}

impl Accumulator {
    pub fn new(width: usize, height: usize) -> Accumulator {
        let stride = width + 2;
        Accumulator {
            width,
            height,
            stride,
            cells: vec![0.0; stride * height],
        }
    }

    pub fn add_line(&mut self, p0: (f32, f32), p1: (f32, f32)) {
        if ![p0.0, p0.1, p1.0, p1.1].iter().all(|v| v.is_finite()) || p0.1 == p1.1 {
            return;
        }
        let (direction, top, bottom) = if p0.1 < p1.1 {
            (1.0, p0, p1)
        } else {
            (-1.0, p1, p0)
        };
        let h = self.height as f32;
        if bottom.1 <= 0.0 || top.1 >= h {
            return;
        }
        let dxdy = (bottom.0 - top.0) / (bottom.1 - top.1);
        let mut a = top;
        let mut b = bottom;
        if a.1 < 0.0 {
            a = (a.0 - a.1 * dxdy, 0.0);
        }
        if b.1 > h {
            b = (b.0 - (b.1 - h) * dxdy, h);
        }
        self.add_clipped_to_columns(direction, a, b);
    }

    /// Splits the edge at the left and right border of the region: parts left of it become vertical
    /// edges on the border (they still decide what is inside), parts right of it are dropped.
    fn add_clipped_to_columns(&mut self, direction: f32, a: (f32, f32), b: (f32, f32)) {
        let w = self.width as f32;
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let mut cuts = [0.0_f32, 1.0, 1.0, 1.0];
        let mut count = 1;
        if dx != 0.0 {
            for border in [0.0, w] {
                let t = (border - a.0) / dx;
                if t > 0.0 && t < 1.0 {
                    cuts[count] = t;
                    count += 1;
                }
            }
        }
        cuts[count] = 1.0;
        count += 1;
        cuts[..count].sort_by(|x, y| x.total_cmp(y));
        for pair in cuts[..count].windows(2) {
            let (t0, t1) = (pair[0], pair[1]);
            if t1 <= t0 {
                continue;
            }
            let p = (a.0 + dx * t0, a.1 + dy * t0);
            let q = (a.0 + dx * t1, a.1 + dy * t1);
            let middle = (p.0 + q.0) * 0.5;
            if middle <= 0.0 {
                self.add_inside(direction, (0.0, p.1), (0.0, q.1));
            } else if middle < w {
                self.add_inside(
                    direction,
                    (p.0.clamp(0.0, w), p.1),
                    (q.0.clamp(0.0, w), q.1),
                );
            }
        }
    }

    /// Edge with `p0.y < p1.y`, x within `0..=width`, y within `0..=height`.
    fn add_inside(&mut self, direction: f32, p0: (f32, f32), p1: (f32, f32)) {
        if p1.1 <= p0.1 {
            return;
        }
        let w = self.width as f32;
        let dxdy = (p1.0 - p0.0) / (p1.1 - p0.1);
        let mut x = p0.0;
        let first_row = p0.1.floor().max(0.0) as usize;
        let last_row = (p1.1.ceil() as usize).min(self.height);
        for y in first_row..last_row {
            let row = y * self.stride;
            let dy = ((y + 1) as f32).min(p1.1) - (y as f32).max(p0.1);
            let x_next = (x + dxdy * dy).clamp(0.0, w);
            let d = dy * direction;
            let (x0, x1) = if x < x_next { (x, x_next) } else { (x_next, x) };
            let x0_floor = x0.floor();
            let x0_index = x0_floor as usize;
            let x1_ceil = x1.ceil();
            let x1_index = x1_ceil as usize;
            if x1_index <= x0_index + 1 {
                let xmf = 0.5 * (x + x_next) - x0_floor;
                self.cells[row + x0_index] += d - d * xmf;
                self.cells[row + x0_index + 1] += d * xmf;
            } else {
                let s = 1.0 / (x1 - x0);
                let x0f = x0 - x0_floor;
                let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
                let x1f = x1 - x1_ceil + 1.0;
                let am = 0.5 * s * x1f * x1f;
                self.cells[row + x0_index] += d * a0;
                if x1_index == x0_index + 2 {
                    self.cells[row + x0_index + 1] += d * (1.0 - a0 - am);
                } else {
                    let a1 = s * (1.5 - x0f);
                    self.cells[row + x0_index + 1] += d * (a1 - a0);
                    for xi in x0_index + 2..x1_index - 1 {
                        self.cells[row + xi] += d * s;
                    }
                    let a2 = a1 + (x1_index - x0_index - 3) as f32 * s;
                    self.cells[row + x1_index - 1] += d * (1.0 - a2 - am);
                }
                self.cells[row + x1_index] += d * am;
            }
            x = x_next;
        }
    }

    /// Calls `f(x, y, coverage)` for every pixel of the region with non-zero coverage.
    pub fn for_each_coverage(&self, mut f: impl FnMut(usize, usize, f32)) {
        for y in 0..self.height {
            let mut sum = 0.0_f32;
            let row = &self.cells[y * self.stride..y * self.stride + self.width];
            for (x, cell) in row.iter().enumerate() {
                sum += cell;
                let coverage = sum.abs().min(1.0);
                if coverage > 1.0e-4 {
                    f(x, y, coverage);
                }
            }
        }
    }
}

/// An edge of a flattened outline in device pixels.
pub type Segment = ((f32, f32), (f32, f32));

/// Converts glyph commands to line segments. `map` turns font units into device pixels.
pub fn flatten(outline: &[PathCmd], map: impl Fn(f32, f32) -> (f32, f32)) -> Vec<Segment> {
    let mut segments = Vec::with_capacity(outline.len() * 2);
    let mut start = (0.0, 0.0);
    let mut current = (0.0, 0.0);
    let mut open = false;
    for command in outline {
        match *command {
            PathCmd::Move(x, y) => {
                if open && current != start {
                    segments.push((current, start));
                }
                start = map(x, y);
                current = start;
                open = true;
            }
            PathCmd::Line(x, y) => {
                let next = map(x, y);
                segments.push((current, next));
                current = next;
            }
            PathCmd::Quad(cx, cy, x, y) => {
                let control = map(cx, cy);
                let end = map(x, y);
                let deviation = ((current.0 - 2.0 * control.0 + end.0).powi(2)
                    + (current.1 - 2.0 * control.1 + end.1).powi(2))
                .sqrt();
                let steps = ((deviation / (4.0 * FLATNESS)).sqrt().ceil() as usize)
                    .clamp(1, MAX_CURVE_SEGMENTS);
                let mut previous = current;
                for step in 1..=steps {
                    let t = step as f32 / steps as f32;
                    let u = 1.0 - t;
                    let point = (
                        u * u * current.0 + 2.0 * u * t * control.0 + t * t * end.0,
                        u * u * current.1 + 2.0 * u * t * control.1 + t * t * end.1,
                    );
                    segments.push((previous, point));
                    previous = point;
                }
                current = end;
            }
            PathCmd::Close => {
                if current != start {
                    segments.push((current, start));
                }
                current = start;
                open = false;
            }
        }
    }
    if open && current != start {
        segments.push((current, start));
    }
    segments
}

pub fn segments_bounds(segments: &[Segment]) -> Option<(f32, f32, f32, f32)> {
    let mut bounds: Option<(f32, f32, f32, f32)> = None;
    for &(a, b) in segments {
        for p in [a, b] {
            if !p.0.is_finite() || !p.1.is_finite() {
                return None;
            }
            bounds = Some(match bounds {
                None => (p.0, p.1, p.0, p.1),
                Some((x0, y0, x1, y1)) => (x0.min(p.0), y0.min(p.1), x1.max(p.0), y1.max(p.1)),
            });
        }
    }
    bounds
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reference: exact-ish coverage by 16x16 point sampling with the non-zero winding rule.
    fn brute_force(polygons: &[Vec<(f32, f32)>], width: usize, height: usize) -> Vec<f32> {
        const N: usize = 16;
        let mut out = vec![0.0; width * height];
        for y in 0..height {
            for x in 0..width {
                let mut hits = 0;
                for j in 0..N {
                    for i in 0..N {
                        let p = (
                            x as f32 + (i as f32 + 0.5) / N as f32,
                            y as f32 + (j as f32 + 0.5) / N as f32,
                        );
                        let mut winding = 0;
                        for polygon in polygons {
                            for k in 0..polygon.len() {
                                let (a, b) = (polygon[k], polygon[(k + 1) % polygon.len()]);
                                if (a.1 <= p.1) != (b.1 <= p.1) {
                                    let t = (p.1 - a.1) / (b.1 - a.1);
                                    if a.0 + t * (b.0 - a.0) > p.0 {
                                        winding += if b.1 > a.1 { 1 } else { -1 };
                                    }
                                }
                            }
                        }
                        if winding != 0 {
                            hits += 1;
                        }
                    }
                }
                out[y * width + x] = hits as f32 / (N * N) as f32;
            }
        }
        out
    }

    fn accumulate(polygons: &[Vec<(f32, f32)>], width: usize, height: usize) -> Vec<f32> {
        let mut acc = Accumulator::new(width, height);
        for polygon in polygons {
            for k in 0..polygon.len() {
                acc.add_line(polygon[k], polygon[(k + 1) % polygon.len()]);
            }
        }
        let mut out = vec![0.0; width * height];
        acc.for_each_coverage(|x, y, c| out[y * width + x] = c);
        out
    }

    fn max_error(a: &[f32], b: &[f32]) -> f32 {
        a.iter()
            .zip(b)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn matches_supersampling_for_triangles_and_holes() {
        let triangle = vec![(2.3, 1.1), (17.6, 5.4), (6.2, 17.9)];
        let (w, h) = (20, 20);
        let polygons = std::slice::from_ref(&triangle);
        assert!(max_error(&accumulate(polygons, w, h), &brute_force(polygons, w, h)) < 0.02);
        // ring: clockwise outer square, counter-clockwise inner square (a hole)
        let outer = vec![(1.5, 1.5), (18.5, 1.5), (18.5, 18.5), (1.5, 18.5)];
        let inner = vec![(6.25, 6.25), (6.25, 13.75), (13.75, 13.75), (13.75, 6.25)];
        let polygons = [outer, inner];
        let got = accumulate(&polygons, w, h);
        assert!(max_error(&got, &brute_force(&polygons, w, h)) < 0.02);
        assert!(got[10 * w + 10] < 1e-3, "the hole is empty");
        assert!((got[3 * w + 3] - 1.0).abs() < 1e-3);
    }

    #[test]
    fn matches_supersampling_for_a_circle_like_polygon() {
        let polygon: Vec<(f32, f32)> = (0..64)
            .map(|i| {
                let a = i as f32 / 64.0 * std::f32::consts::TAU;
                (12.3 + 9.7 * a.cos(), 11.8 + 9.7 * a.sin())
            })
            .collect();
        let polygons = std::slice::from_ref(&polygon);
        let got = accumulate(polygons, 24, 24);
        assert!(max_error(&got, &brute_force(polygons, 24, 24)) < 0.02);
        let area: f32 = got.iter().sum();
        let expected = std::f32::consts::PI * 9.7 * 9.7;
        assert!((area - expected).abs() / expected < 0.01);
    }

    #[test]
    fn same_orientation_overlaps_stay_solid() {
        let a = vec![(2.0, 2.0), (12.0, 2.0), (12.0, 12.0), (2.0, 12.0)];
        let b = vec![(6.0, 6.0), (16.0, 6.0), (16.0, 16.0), (6.0, 16.0)];
        let got = accumulate(&[a, b], 20, 20);
        assert!(
            (got[8 * 20 + 8] - 1.0).abs() < 1e-4,
            "overlap region is 1, not 2"
        );
        assert!(got.iter().all(|c| *c <= 1.0));
    }

    #[test]
    fn clipping_a_big_shape_to_a_region_matches_the_crop_of_the_full_render() {
        let polygon: Vec<(f32, f32)> = (0..48)
            .map(|i| {
                let a = i as f32 / 48.0 * std::f32::consts::TAU;
                (30.0 + 25.7 * a.cos(), 28.0 + 23.1 * a.sin())
            })
            .collect();
        let full = accumulate(std::slice::from_ref(&polygon), 64, 64);
        // region: x 10..40, y 5..30 of the full image
        let (ox, oy, rw, rh) = (10.0, 5.0, 30, 25);
        let shifted: Vec<(f32, f32)> = polygon.iter().map(|p| (p.0 - ox, p.1 - oy)).collect();
        let cropped = accumulate(&[shifted], rw, rh);
        for y in 0..rh {
            for x in 0..rw {
                let expected = full[(y + 5) * 64 + (x + 10)];
                assert!(
                    (cropped[y * rw + x] - expected).abs() < 1e-3,
                    "at {x},{y}: {} vs {expected}",
                    cropped[y * rw + x]
                );
            }
        }
    }

    #[test]
    fn degenerate_input_is_ignored() {
        let mut acc = Accumulator::new(4, 4);
        acc.add_line((f32::NAN, 0.0), (1.0, 3.0));
        acc.add_line((1.0, 2.0), (3.0, 2.0));
        acc.add_line((1.0, -50.0), (1.0, -10.0));
        acc.add_line((500.0, 0.0), (500.0, 4.0));
        let mut touched = false;
        acc.for_each_coverage(|_, _, _| touched = true);
        assert!(!touched);
    }

    #[test]
    fn flatten_respects_the_flatness_tolerance_and_closes_contours() {
        // a quarter circle approximated by one quad is flattened into many tiny steps at large size
        let outline = [
            PathCmd::Move(0.0, 0.0),
            PathCmd::Quad(100.0, 0.0, 100.0, 100.0),
            PathCmd::Close,
        ];
        let segments = flatten(&outline, |x, y| (x, y));
        assert!(segments.len() > 8);
        let last = segments.last().unwrap();
        assert_eq!(last.1, (0.0, 0.0), "closed back to the start");
        // every vertex lies on the true curve within the tolerance
        for &(a, _) in segments.iter().take(segments.len() - 1) {
            let t = (1..=1000)
                .map(|i| i as f32 / 1000.0)
                .min_by(|s, t| {
                    let d = |u: f32| {
                        let v = 1.0 - u;
                        let (cx, cy) = (2.0 * v * u * 100.0 + u * u * 100.0, u * u * 100.0);
                        (cx - a.0).hypot(cy - a.1)
                    };
                    d(*s).total_cmp(&d(*t))
                })
                .unwrap();
            let v = 1.0 - t;
            let (cx, cy) = (2.0 * v * t * 100.0 + t * t * 100.0, t * t * 100.0);
            assert!((cx - a.0).hypot(cy - a.1) < 0.2);
        }
        assert_eq!(segments_bounds(&[]), None);
        assert!(segments_bounds(&segments).is_some());
    }
}

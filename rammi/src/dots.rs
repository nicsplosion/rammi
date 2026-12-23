//! Drawing with braille dots, two across and four down per cell, like btop's graphs: a
//! filled shape becomes an evenly spaced grid of small dots.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use serde::{Deserialize, Serialize};

use crate::color::{self, Rgb};

/// How a shape is filled: solid, or with braille dots. A config value (`"solid"`, `"dots"`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fill {
    #[default]
    Solid,
    Dots,
}

impl Fill {
    pub fn name(self) -> &'static str {
        match self {
            Fill::Solid => "solid",
            Fill::Dots => "dots",
        }
    }

    pub fn toggled(self) -> Fill {
        match self {
            Fill::Solid => Fill::Dots,
            Fill::Dots => Fill::Solid,
        }
    }
}

/// Braille bits for the dot at column `x` (0-1), row `y` (0-3) of a cell.
const BITS: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

/// A picture in dots; `None` is unlit.
#[derive(Clone, Debug, PartialEq)]
pub struct Dots {
    pub w: usize,
    pub h: usize,
    px: Vec<Option<Rgb>>,
}

impl Dots {
    pub fn new(w: usize, h: usize) -> Dots {
        Dots {
            w,
            h,
            px: vec![None; w * h],
        }
    }

    pub fn from_fn(w: usize, h: usize, f: impl Fn(usize, usize) -> Option<Rgb>) -> Dots {
        Dots {
            w,
            h,
            px: (0..w * h).map(|i| f(i % w, i / w)).collect(),
        }
    }

    /// RGBA pixels as dots: lit where alpha is at least `min_alpha`. Small antialiased
    /// text keeps its thin strokes with a low cutoff (about 64).
    pub fn from_rgba(w: usize, h: usize, rgba: &[u8], min_alpha: u8) -> Dots {
        Dots::from_fn(w, h, |x, y| {
            let p = &rgba[4 * (y * w + x)..][..4];
            (p[3] >= min_alpha).then_some((p[0], p[1], p[2]))
        })
    }

    pub fn get(&self, x: usize, y: usize) -> Option<Rgb> {
        if x < self.w && y < self.h {
            self.px[y * self.w + x]
        } else {
            None
        }
    }

    pub fn set(&mut self, x: usize, y: usize, c: Option<Rgb>) {
        if x < self.w && y < self.h {
            self.px[y * self.w + x] = c;
        }
    }

    /// Size in cells.
    pub fn cells(&self) -> (u16, u16) {
        (self.w.div_ceil(2) as u16, self.h.div_ceil(4) as u16)
    }

    /// A photo (`w`×`h` RGB, row-major) as a dot-matrix picture: brightness (the strongest
    /// channel, so saturated colors aren't sparse) becomes how many dots are lit (4×4 ordered
    /// dithering, levels stretched so dim pictures still show), and each lit dot keeps its
    /// pixel's hue, brightened since coverage already carries the light.
    pub fn picture(w: usize, h: usize, rgb: &[Rgb]) -> Dots {
        let value: Vec<f32> = rgb.iter().map(|&c| value(c)).collect();
        let (lo, hi) = levels(&value);
        Dots::from_fn(w, h, |x, y| {
            let i = y * w + x;
            let t = ((value[i] - lo) / (hi - lo)).clamp(0.0, 1.0);
            let threshold = (BAYER[y % 4][x % 4] as f32 + 0.5) / 16.0;
            (t > threshold).then(|| brighten(rgb[i]))
        })
    }

    /// Twice the size with diagonals smoothed (EPX / Scale2x), for pixel art.
    pub fn scale2x(&self) -> Dots {
        let mut out = Dots::new(self.w * 2, self.h * 2);
        let at = |x: isize, y: isize| {
            if x < 0 || y < 0 {
                None
            } else {
                self.get(x as usize, y as usize)
            }
        };
        for y in 0..self.h {
            for x in 0..self.w {
                let (xi, yi) = (x as isize, y as isize);
                let p = at(xi, yi);
                let (a, b, c, d) = (
                    at(xi, yi - 1),
                    at(xi + 1, yi),
                    at(xi - 1, yi),
                    at(xi, yi + 1),
                );
                let mut q = [p; 4];
                if c == a && c != d && a != b {
                    q[0] = a;
                }
                if a == b && a != c && b != d {
                    q[1] = b;
                }
                if d == c && d != b && c != a {
                    q[2] = c;
                }
                if b == d && b != a && d != c {
                    q[3] = d;
                }
                out.set(2 * x, 2 * y, q[0]);
                out.set(2 * x + 1, 2 * y, q[1]);
                out.set(2 * x, 2 * y + 1, q[2]);
                out.set(2 * x + 1, 2 * y + 1, q[3]);
            }
        }
        out
    }

    /// Draws with the top-left at `area`'s, clipped to `area`. A cell takes the most common
    /// color of its lit dots, or their average when none repeats (as down a gradient).
    pub fn draw(&self, buf: &mut Buffer, area: Rect) {
        let (cols, rows) = self.cells();
        for row in 0..rows.min(area.height) {
            for col in 0..cols.min(area.width) {
                let mut bits = 0u8;
                let mut lit: Vec<Rgb> = Vec::with_capacity(8);
                for (dy, line) in BITS.iter().enumerate() {
                    for (dx, bit) in line.iter().enumerate() {
                        let c = self.get(2 * col as usize + dx, 4 * row as usize + dy);
                        if let Some(c) = c {
                            bits |= bit;
                            lit.push(c);
                        }
                    }
                }
                if bits == 0 {
                    continue;
                }
                let Some(cell) = buf.cell_mut((area.x + col, area.y + row)) else {
                    continue;
                };
                let ch = char::from_u32(0x2800 + bits as u32).unwrap_or(' ');
                cell.set_char(ch).set_fg(color::color(cell_color(&lit)));
            }
        }
    }
}

/// 4×4 ordered-dither thresholds (Bayer), in sixteenths.
const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
/// How far a lit dot moves toward its hue at full brightness (0 keeps the pixel's color).
const BRIGHTEN: f32 = 0.6;

fn value((r, g, b): Rgb) -> f32 {
    r.max(g).max(b) as f32 / 255.0
}

/// Black and white points for the stretch: the 2nd and 98th percentiles, or the full range
/// for a nearly flat picture.
fn levels(value: &[f32]) -> (f32, f32) {
    let mut sorted = value.to_vec();
    sorted.sort_by(f32::total_cmp);
    let at = |q: f32| {
        sorted
            .get(((sorted.len() - 1) as f32 * q) as usize)
            .copied()
    };
    match (at(0.02), at(0.98)) {
        (Some(lo), Some(hi)) if hi - lo >= 0.03 => (lo, hi),
        _ => (0.0, 1.0),
    }
}

fn brighten(c: Rgb) -> Rgb {
    let max = c.0.max(c.1).max(c.2) as f32;
    if max == 0.0 {
        return c;
    }
    let up = |v: u8| {
        let v = v as f32;
        (v + (v * 255.0 / max - v) * BRIGHTEN).round() as u8
    };
    (up(c.0), up(c.1), up(c.2))
}

fn cell_color(lit: &[Rgb]) -> Rgb {
    let count = |c: &Rgb| lit.iter().filter(|o| *o == c).count();
    let best = lit
        .iter()
        .max_by_key(|c| count(c))
        .copied()
        .unwrap_or_default();
    if count(&best) > 1 {
        return best;
    }
    let n = lit.len() as u32;
    let sum = lit.iter().fold((0u32, 0u32, 0u32), |s, c| {
        (s.0 + c.0 as u32, s.1 + c.1 as u32, s.2 + c.2 as u32)
    });
    ((sum.0 / n) as u8, (sum.1 / n) as u8, (sum.2 / n) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Option<Rgb> = Some((255, 0, 0));

    #[test]
    fn a_full_cell_is_all_eight_dots() {
        let d = Dots::from_fn(4, 4, |x, _| (x < 2).then_some((255, 0, 0)));
        let mut buf = Buffer::empty(Rect::new(0, 0, 3, 2));
        let area = buf.area;
        d.draw(&mut buf, area);
        assert_eq!(buf[(0, 0)].symbol(), "⣿");
        assert_eq!(buf[(1, 0)].symbol(), " ");
        assert_eq!(d.cells(), (2, 1));
    }

    #[test]
    fn dots_map_to_braille_bits() {
        let mut d = Dots::new(2, 4);
        d.set(0, 0, R);
        d.set(1, 3, R);
        let mut buf = Buffer::empty(Rect::new(0, 0, 1, 1));
        let area = buf.area;
        d.draw(&mut buf, area);
        assert_eq!(buf[(0, 0)].symbol(), "\u{2881}");
    }

    #[test]
    fn cells_take_the_common_color_or_the_average() {
        assert_eq!(
            cell_color(&[(10, 0, 0), (10, 0, 0), (0, 0, 90)]),
            (10, 0, 0)
        );
        assert_eq!(cell_color(&[(10, 0, 0), (20, 0, 0)]), (15, 0, 0));
    }

    #[test]
    fn a_picture_lights_more_dots_where_it_is_brighter() {
        // Left half black, right half mid gray, bottom-right white.
        let (w, h) = (8, 8);
        let rgb: Vec<Rgb> = (0..w * h)
            .map(|i| match (i % w < 4, i / w < 4) {
                (true, _) => (0, 0, 0),
                (false, true) => (128, 128, 128),
                (false, false) => (255, 255, 255),
            })
            .collect();
        let d = Dots::picture(w, h, &rgb);
        let lit = |x0: usize, y0: usize| {
            (0..16)
                .filter(|i| d.get(x0 + i % 4, y0 + i / 4).is_some())
                .count()
        };
        assert_eq!(lit(0, 0), 0, "black stays dark");
        assert_eq!(lit(4, 4), 16, "white is every dot");
        let gray = lit(4, 0);
        assert!((6..=10).contains(&gray), "gray is about half: {gray}");
    }

    #[test]
    fn a_dim_picture_is_stretched_and_its_hues_brightened() {
        let rgb: Vec<Rgb> = (0..16)
            .map(|i| if i % 4 < 2 { (0, 0, 0) } else { (40, 10, 0) })
            .collect();
        let d = Dots::picture(4, 4, &rgb);
        assert_eq!(
            d.get(3, 3).map(|c| c.0 > 150),
            Some(true),
            "{:?}",
            d.get(3, 3)
        );
        assert!(d.get(0, 0).is_none());
        assert!(
            Dots::picture(2, 2, &[(7, 7, 7); 4]).get(0, 0).is_none(),
            "flat dark"
        );
    }

    #[test]
    fn scale2x_rounds_a_diagonal() {
        let mut d = Dots::new(2, 2);
        d.set(0, 0, R);
        d.set(1, 1, R);
        let s = d.scale2x();
        assert_eq!((s.w, s.h), (4, 4));
        assert_eq!(s.get(1, 1), R, "the corners join");
        assert_eq!(s.get(3, 0), None);
    }

    #[test]
    fn rgba_is_lit_from_the_cutoff() {
        let rgba = [1, 2, 3, 200, 9, 9, 9, 100];
        let d = Dots::from_rgba(2, 1, &rgba, 128);
        assert_eq!(d.get(0, 0), Some((1, 2, 3)));
        assert_eq!(d.get(1, 0), None);
    }
}

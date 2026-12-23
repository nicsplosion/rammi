//! The time on a 5×7 LED matrix, like a station clock or a pocket pager: round dots as a
//! picture, or braille dots where pictures don't work.

use rammi::color::Rgb;
use rammi::dots::Dots;
use rammi::image::dot_matrix_shaded;

const ROWS: usize = 7;
/// A dot's diameter as a share of the spacing.
const DOT: f32 = 0.8;
/// Opacity of the dots that are off.
const UNLIT: f32 = 0.13;
const LOW: f64 = 0.45;

const GLYPHS: [[u8; ROWS]; 10] = [
    [
        0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
    ],
    [
        0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
    ],
    [
        0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
    ],
    [
        0b01110, 0b10001, 0b00001, 0b00110, 0b00001, 0b10001, 0b01110,
    ],
    [
        0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
    ],
    [
        0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
    ],
    [
        0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
    ],
    [
        0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
    ],
    [
        0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
    ],
    [
        0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
    ],
];
const COLON: [u8; ROWS] = [0, 0, 1, 0, 1, 0, 0];

/// A character's dots, and how many across.
fn glyph(c: char) -> ([u8; ROWS], usize) {
    match c.to_digit(10) {
        Some(d) => (GLYPHS[d as usize], 5),
        None if c == ':' => (COLON, 1),
        None => ([0; ROWS], 1),
    }
}

/// Dots across `text`, with one free column between characters.
pub fn cols(text: &str) -> usize {
    let chars = text.chars().count();
    text.chars().map(|c| glyph(c).1).sum::<usize>() + chars.saturating_sub(1)
}

/// Row-major: lit, off, or no dot there (between characters).
fn grid(text: &str) -> Vec<Option<bool>> {
    let n = cols(text);
    let mut out = vec![None; n * ROWS];
    let mut x = 0;
    for c in text.chars() {
        let (rows, w) = glyph(c);
        for (y, bits) in rows.iter().enumerate() {
            for i in 0..w {
                out[y * n + x + i] = Some(bits & (1 << (w - 1 - i)) != 0);
            }
        }
        x += w + 1;
    }
    out
}

/// Where a row's color is on the gradient: 1.0 on the top row, and no lower than `LOW` on
/// the bottom one, so its lit dots stand out from the unlit.
fn height(row: usize) -> f64 {
    1.0 - (1.0 - LOW) * row as f64 / (ROWS - 1) as f64
}

/// Width in px of the largest `text` that fits `w`×`h` px.
pub fn width(text: &str, w: usize, h: usize) -> usize {
    (h * cols(text) / ROWS).min(w)
}

/// `text` centered in `w`×`h` RGBA, as large as fits; `unlit` shows the dots that are off.
pub fn render(
    text: &str,
    w: usize,
    h: usize,
    unlit: bool,
    color_at: impl Fn(f64) -> Rgb,
) -> Vec<u8> {
    let n = cols(text);
    let dots: Vec<Option<(Rgb, f32)>> = grid(text)
        .iter()
        .enumerate()
        .map(|(i, dot)| match dot {
            Some(true) => Some((color_at(height(i / n)), 1.0)),
            Some(false) if unlit => Some((color_at(0.5), UNLIT)),
            _ => None,
        })
        .collect();
    dot_matrix_shaded(n, ROWS, &dots, w, h, DOT)
}

/// `text` in braille dots within `cols`×`rows` cells: every other dot where that fits, so
/// they stay apart like LEDs. `None` if it doesn't fit at all.
pub fn braille(text: &str, cells: (u16, u16), color_at: impl Fn(f64) -> Rgb) -> Option<Dots> {
    let n = cols(text);
    let (w, h) = (cells.0 as usize * 2, cells.1 as usize * 4);
    let step = (1..=2).rev().find(|s| n * s < w + s && ROWS * s < h + s)?;
    let grid = grid(text);
    Some(Dots::from_fn(
        (n - 1) * step + 1,
        (ROWS - 1) * step + 1,
        |x, y| {
            let on = x % step == 0 && y % step == 0 && grid[y / step * n + x / step] == Some(true);
            on.then(|| color_at(height(y / step)))
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_dots_a_digit_and_one_between() {
        assert_eq!(cols("10:53"), 4 * 5 + 1 + 4);
        assert_eq!(width("10:53", 1000, 70), 250);
        assert_eq!(width("10:53", 100, 70), 100, "no wider than the room");
    }

    #[test]
    fn unlit_dots_are_faint_and_optional() {
        let alphas = |unlit| -> Vec<u8> {
            let px = render("1", 50, 70, unlit, |_| (255, 0, 0));
            px.chunks(4).map(|p| p[3]).collect()
        };
        // The middle of the top left dot, which a 1 leaves off, and of its top one.
        assert_eq!(alphas(false)[5 * 50 + 5], 0);
        assert!((1..80).contains(&alphas(true)[5 * 50 + 5]));
        assert_eq!(alphas(true)[5 * 50 + 25], 255);
    }

    #[test]
    fn braille_spreads_out_where_it_fits() {
        let d = braille("10:53", (36, 5), |_| (9, 9, 9)).unwrap();
        assert_eq!((d.w, d.h), (49, 13));
        let d = braille("10:53", (14, 2), |_| (9, 9, 9)).unwrap();
        assert_eq!((d.w, d.h), (25, 7));
        assert!(braille("10:53", (8, 2), |_| (9, 9, 9)).is_none());
    }
}

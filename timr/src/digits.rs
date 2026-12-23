//! The time left in big block digits: 3×5 pixels a digit, two pixels to a cell (▀ ▄ █), at
//! the largest whole scale that fits.

use rammi::color::{self, Rgb};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

/// tty-clock's 3×5 digits, as rows of three bits.
const GLYPHS: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b001, 0b001, 0b001, 0b001, 0b001],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b001, 0b001, 0b001],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

/// Width in glyph pixels: digits 3, `:` 1.
fn width(c: char) -> usize {
    if c.is_ascii_digit() { 3 } else { 1 }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pixels {
    pub w: usize,
    pub h: usize,
    on: Vec<bool>,
}

impl Pixels {
    fn get(&self, x: usize, y: usize) -> bool {
        x < self.w && y < self.h && self.on[y * self.w + x]
    }

    fn fill(&mut self, x: usize, y: usize, w: usize, h: usize) {
        for yy in y..(y + h).min(self.h) {
            for xx in x..(x + w).min(self.w) {
                self.on[yy * self.w + xx] = true;
            }
        }
    }

    /// Size in cells.
    pub fn cells(&self) -> (u16, u16) {
        (self.w as u16, self.h.div_ceil(2) as u16)
    }

    /// Draws centered in `area`; row colors come from `color_at(f)`, `f` 0.0 at the bottom
    /// to 1.0 at the top.
    pub fn draw(&self, buf: &mut Buffer, area: Rect, color_at: impl Fn(f64) -> Rgb) {
        let (w, h) = self.cells();
        let x0 = area.x + area.width.saturating_sub(w) / 2;
        let y0 = area.y + area.height.saturating_sub(h) / 2;
        let at = |y: usize| {
            let f = 1.0 - y as f64 / self.h.saturating_sub(1).max(1) as f64;
            color::color(color_at(f))
        };
        for row in 0..usize::from(h) {
            let (top, bottom) = (2 * row, 2 * row + 1);
            let (ct, cb) = (at(top), at(bottom));
            for x in 0..self.w {
                let Some(cell) = buf.cell_mut((x0 + x as u16, y0 + row as u16)) else {
                    continue;
                };
                match (self.get(x, top), self.get(x, bottom)) {
                    (true, true) if ct == cb => {
                        cell.set_char('█').set_fg(ct);
                    }
                    (true, true) => {
                        cell.set_char('▀').set_fg(ct).set_bg(cb);
                    }
                    (true, false) => {
                        cell.set_char('▀').set_fg(ct);
                    }
                    (false, true) => {
                        cell.set_char('▄').set_fg(cb);
                    }
                    (false, false) => {}
                }
            }
        }
    }
}

/// `text` (digits and `:`) at the largest scale that fits `cols` × `rows` cells; `None` if
/// none does.
pub fn block(text: &str, cols: u16, rows: u16) -> Option<Pixels> {
    let (max_w, max_h) = (usize::from(cols), usize::from(rows) * 2);
    let chars: Vec<char> = text.chars().collect();
    let units = chars.iter().map(|&c| width(c)).sum::<usize>() + chars.len().saturating_sub(1);
    let scale = (1..=max_h / 5).rev().find(|s| units * s <= max_w)?;
    let (w, h) = (units * scale, 5 * scale);
    let mut p = Pixels {
        w,
        h,
        on: vec![false; w * h],
    };
    let mut x = 0;
    for c in chars {
        match c.to_digit(10) {
            Some(d) => {
                for (row, bits) in GLYPHS[d as usize].iter().enumerate() {
                    for col in 0..3 {
                        if bits & (0b100 >> col) != 0 {
                            p.fill(x + col * scale, row * scale, scale, scale);
                        }
                    }
                }
            }
            None if c == ':' => {
                p.fill(x, scale, scale, scale);
                p.fill(x, 3 * scale, scale, scale);
            }
            None => {}
        }
        x += (width(c) + 1) * scale;
    }
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_largest_scale_that_fits() {
        // "25:00" is 17 pixels wide at scale 1.
        assert_eq!(block("25:00", 42, 5).unwrap().cells(), (34, 5));
        assert_eq!(block("25:00", 30, 5).unwrap().cells(), (17, 3));
        assert_eq!(block("25:00", 16, 5), None);
        assert_eq!(block("25:00", 42, 2), None);
    }
}

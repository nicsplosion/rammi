//! The time in big digits drawn with text cells: `block` and `segment` as pixels (two per
//! cell, stacked with ▀ ▄ █, or eight braille dots per cell), `thin` as box-drawing lines.
//! Each picks the largest size that fits.

use rammi::color::{self, Rgb};
use rammi::dots::{Dots, Fill};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::config::TimeFont;

/// A drawing of the time, sized in cells.
#[derive(Clone, Debug, PartialEq)]
pub enum Art {
    /// One pixel is one column by half a row.
    Pixels(Pixels),
    /// One pixel is one braille dot: half a column by a quarter row.
    Dots(Pixels),
    Lines(Lines),
}

impl Art {
    /// Size in cells.
    pub fn size(&self) -> (u16, u16) {
        match self {
            Art::Pixels(p) => (p.w as u16, p.h.div_ceil(2) as u16),
            Art::Dots(p) => (p.w.div_ceil(2) as u16, p.h.div_ceil(4) as u16),
            Art::Lines(l) => (l.w as u16, l.h as u16),
        }
    }

    /// Draws centered in `area`; row colors come from `color_at(f)`, `f` 0.0 at the bottom
    /// to 1.0 at the top.
    pub fn draw(&self, buf: &mut Buffer, area: Rect, color_at: impl Fn(f64) -> Rgb) {
        let (w, h) = self.size();
        let x0 = area.x + area.width.saturating_sub(w) / 2;
        let y0 = area.y + area.height.saturating_sub(h) / 2;
        match self {
            Art::Pixels(p) => p.draw(buf, x0, y0, color_at),
            Art::Dots(p) => p.dots(color_at).draw(buf, Rect::new(x0, y0, w, h)),
            Art::Lines(l) => l.draw(buf, x0, y0, color_at),
        }
    }
}

/// The largest drawing of `text` (digits, `:` and spaces) in `font` that fits in
/// `cols` × `rows` cells; `None` for the picture fonts, or if nothing fits. The thin font
/// is always lines.
pub fn render(font: TimeFont, fill: Fill, text: &str, cols: u16, rows: u16) -> Option<Art> {
    let (w, h) = (cols as usize * 2, rows as usize * 4);
    match (font, fill) {
        (TimeFont::Block, Fill::Dots) => block(text, w, h).map(Art::Dots),
        (TimeFont::Segment, Fill::Dots) => segment(text, w, h).map(Art::Dots),
        _ => render_solid(font, text, cols, rows),
    }
}

fn render_solid(font: TimeFont, text: &str, cols: u16, rows: u16) -> Option<Art> {
    match font {
        TimeFont::Block => block(text, cols as usize, rows as usize * 2).map(Art::Pixels),
        TimeFont::Segment => segment(text, cols as usize, rows as usize * 2).map(Art::Pixels),
        TimeFont::Thin => thin(text, cols as usize, rows as usize).map(Art::Lines),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pixels {
    pub w: usize,
    pub h: usize,
    on: Vec<bool>,
}

impl Pixels {
    fn new(w: usize, h: usize) -> Pixels {
        Pixels {
            w,
            h,
            on: vec![false; w * h],
        }
    }

    pub fn get(&self, x: usize, y: usize) -> bool {
        x < self.w && y < self.h && self.on[y * self.w + x]
    }

    fn fill(&mut self, x: usize, y: usize, w: usize, h: usize) {
        for yy in y..(y + h).min(self.h) {
            for xx in x..(x + w).min(self.w) {
                self.on[yy * self.w + xx] = true;
            }
        }
    }

    /// 1.0 on the top row to 0.0 on the bottom one.
    fn height_at(&self, y: usize) -> f64 {
        1.0 - y as f64 / (self.h.saturating_sub(1)).max(1) as f64
    }

    fn dots(&self, color_at: impl Fn(f64) -> Rgb) -> Dots {
        Dots::from_fn(self.w, self.h, |x, y| {
            self.get(x, y).then(|| color_at(self.height_at(y)))
        })
    }

    fn draw(&self, buf: &mut Buffer, x0: u16, y0: u16, color_at: impl Fn(f64) -> Rgb) {
        let rows = self.h.div_ceil(2);
        let f = |y: usize| self.height_at(y);
        for row in 0..rows {
            let (top, bottom) = (2 * row, 2 * row + 1);
            let (ct, cb) = (
                color::color(color_at(f(top))),
                color::color(color_at(f(bottom))),
            );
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

/// tty-clock's 3×5 digits, as rows of three bits.
const BLOCK_GLYPHS: [[u8; 5]; 10] = [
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

/// Width in glyph pixels: digits 3, `:` and space 1.
fn block_width(c: char) -> usize {
    if c.is_ascii_digit() { 3 } else { 1 }
}

fn block(text: &str, max_w: usize, max_h: usize) -> Option<Pixels> {
    let chars: Vec<char> = text.chars().collect();
    let units =
        chars.iter().map(|&c| block_width(c)).sum::<usize>() + chars.len().saturating_sub(1);
    let scale = (1..=max_h / 5).rev().find(|s| units * s <= max_w)?;
    let mut p = Pixels::new(units * scale, 5 * scale);
    let mut x = 0;
    for c in chars {
        match c.to_digit(10) {
            Some(d) => {
                for (row, bits) in BLOCK_GLYPHS[d as usize].iter().enumerate() {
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
        x += (block_width(c) + 1) * scale;
    }
    Some(p)
}

/// Lit segments a-g (top, top right, bottom right, bottom, bottom left, top left, middle)
/// as bits 0-6.
const SEGMENTS: [u8; 10] = [
    0b0111111, 0b0000110, 0b1011011, 0b1001111, 0b1100110, 0b1101101, 0b1111101, 0b0000111,
    0b1111111, 0b1101111,
];

/// Digit width, stroke and gap between characters for a digit `h` px tall.
fn segment_shape(h: usize) -> (usize, usize, usize) {
    let t = ((h as f64 / 9.0).round() as usize).max(1);
    let w = ((h as f64 * 0.55).round() as usize).max(3 * t + 1);
    (w, t, (w / 3).max(t))
}

fn segment(text: &str, max_w: usize, max_h: usize) -> Option<Pixels> {
    let chars: Vec<char> = text.chars().collect();
    let width = |h: usize| {
        let (w, t, gap) = segment_shape(h);
        chars
            .iter()
            .map(|c| if c.is_ascii_digit() { w } else { t })
            .sum::<usize>()
            + gap * chars.len().saturating_sub(1)
    };
    // Equal upper and lower halves need (h - t) even.
    let h = (5..=max_h)
        .rev()
        .filter(|&h| (h - segment_shape(h).1).is_multiple_of(2))
        .find(|&h| width(h) <= max_w)?;
    let (w, t, gap) = segment_shape(h);
    let mid = (h - t) / 2;
    let mut p = Pixels::new(width(h), h);
    let mut x = 0;
    for c in chars {
        match c.to_digit(10) {
            Some(d) => {
                let on = |seg: u8| SEGMENTS[d as usize] & (1 << seg) != 0;
                let long = w - 2 * t;
                let upper = mid - t;
                let lower = h - t - (mid + t);
                let parts = [
                    (0, x + t, 0, long, t),
                    (1, x + w - t, t, t, upper),
                    (2, x + w - t, mid + t, t, lower),
                    (3, x + t, h - t, long, t),
                    (4, x, mid + t, t, lower),
                    (5, x, t, t, upper),
                    (6, x + t, mid, long, t),
                ];
                for (seg, px, py, pw, ph) in parts {
                    if on(seg) {
                        p.fill(px, py, pw, ph);
                    }
                }
                x += w + gap;
            }
            None if c == ':' => {
                p.fill(x, h / 3 - t / 2, t, t);
                p.fill(x, 2 * h / 3 - t / 2, t, t);
                x += t + gap;
            }
            None => x += t + gap,
        }
    }
    Some(p)
}

/// Box-drawing art: each cell records which of its sides a line leaves through.
#[derive(Clone, Debug, PartialEq)]
pub struct Lines {
    pub w: usize,
    pub h: usize,
    cells: Vec<Cell>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Cell {
    #[default]
    Empty,
    /// Bits: up 1, down 2, left 4, right 8.
    Line(u8),
    Dot,
}

const UP: u8 = 1;
const DOWN: u8 = 2;
const LEFT: u8 = 4;
const RIGHT: u8 = 8;

impl Lines {
    fn new(w: usize, h: usize) -> Lines {
        Lines {
            w,
            h,
            cells: vec![Cell::Empty; w * h],
        }
    }

    fn link(&mut self, x: usize, y: usize, dirs: u8) {
        let cell = &mut self.cells[y * self.w + x];
        *cell = match *cell {
            Cell::Line(d) => Cell::Line(d | dirs),
            _ => Cell::Line(dirs),
        };
    }

    fn across(&mut self, x0: usize, x1: usize, y: usize) {
        for x in x0..=x1 {
            let dirs = if x > x0 { LEFT } else { 0 } | if x < x1 { RIGHT } else { 0 };
            self.link(x, y, dirs);
        }
    }

    fn down(&mut self, x: usize, y0: usize, y1: usize) {
        for y in y0..=y1 {
            let dirs = if y > y0 { UP } else { 0 } | if y < y1 { DOWN } else { 0 };
            self.link(x, y, dirs);
        }
    }

    pub fn char_at(&self, x: usize, y: usize) -> char {
        match self.cells[y * self.w + x] {
            Cell::Empty => ' ',
            Cell::Dot => '●',
            Cell::Line(d) => match d {
                0b0011 => '│',
                0b1100 => '─',
                0b1010 => '╭',
                0b0110 => '╮',
                0b1001 => '╰',
                0b0101 => '╯',
                0b1011 => '├',
                0b0111 => '┤',
                0b1110 => '┬',
                0b1101 => '┴',
                0b1111 => '┼',
                0b0001 => '╵',
                0b0010 => '╷',
                0b0100 => '╴',
                0b1000 => '╶',
                _ => ' ',
            },
        }
    }

    fn draw(&self, buf: &mut Buffer, x0: u16, y0: u16, color_at: impl Fn(f64) -> Rgb) {
        for y in 0..self.h {
            let fg = color::color(color_at(1.0 - y as f64 / (self.h - 1).max(1) as f64));
            for x in 0..self.w {
                let c = self.char_at(x, y);
                if c != ' '
                    && let Some(cell) = buf.cell_mut((x0 + x as u16, y0 + y as u16))
                {
                    cell.set_char(c).set_fg(fg);
                }
            }
        }
    }
}

fn thin_shape(h: usize) -> (usize, usize) {
    let w = ((h as f64 * 1.2).round() as usize).max(3);
    (w, (w / 3).max(1))
}

fn thin(text: &str, max_w: usize, max_h: usize) -> Option<Lines> {
    let chars: Vec<char> = text.chars().collect();
    let width = |h: usize| {
        let (w, gap) = thin_shape(h);
        chars
            .iter()
            .map(|c| if c.is_ascii_digit() { w } else { 1 })
            .sum::<usize>()
            + gap * chars.len().saturating_sub(1)
    };
    // Odd heights put the middle bar on a row of its own.
    let h = (3..=max_h)
        .rev()
        .filter(|h| h % 2 == 1)
        .find(|&h| width(h) <= max_w)?;
    let (w, gap) = thin_shape(h);
    let (mid, bottom, right) = (h / 2, h - 1, w - 1);
    let mut l = Lines::new(width(h), h);
    let mut x = 0;
    for c in chars {
        match c.to_digit(10) {
            Some(d) => {
                let on = |seg: u8| SEGMENTS[d as usize] & (1 << seg) != 0;
                if on(0) {
                    l.across(x, x + right, 0);
                }
                if on(6) {
                    l.across(x, x + right, mid);
                }
                if on(3) {
                    l.across(x, x + right, bottom);
                }
                if on(5) {
                    l.down(x, 0, mid);
                }
                if on(4) {
                    l.down(x, mid, bottom);
                }
                if on(1) {
                    l.down(x + right, 0, mid);
                }
                if on(2) {
                    l.down(x + right, mid, bottom);
                }
                x += w + gap;
            }
            None if c == ':' => {
                l.cells[(h / 3) * l.w + x] = Cell::Dot;
                l.cells[(h - 1 - h / 3) * l.w + x] = Cell::Dot;
                x += 1 + gap;
            }
            None => x += 1 + gap,
        }
    }
    Some(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels_text(p: &Pixels) -> String {
        (0..p.h)
            .map(|y| {
                (0..p.w)
                    .map(|x| if p.get(x, y) { '#' } else { '.' })
                    .collect::<String>()
                    + "\n"
            })
            .collect()
    }

    fn lines_text(l: &Lines) -> String {
        (0..l.h)
            .map(|y| (0..l.w).map(|x| l.char_at(x, y)).collect::<String>() + "\n")
            .collect()
    }

    #[test]
    fn block_matches_tty_clock_and_scales_to_fit() {
        let p = block("1:2", 20, 5).unwrap();
        assert_eq!(
            pixels_text(&p),
            "..#...###\n..#.#...#\n..#...###\n..#.#.#..\n..#...###\n"
        );
        let big = block("12:34", 40, 10).unwrap();
        assert_eq!(
            (big.w, big.h),
            (34, 10),
            "scale 2: tty-clock's 2-column pixels"
        );
        assert_eq!(block("12:34", 16, 10), None);
    }

    #[test]
    fn segment_eight_lights_all_segments_with_open_corners() {
        let p = segment("8", 20, 9).unwrap();
        let text = pixels_text(&p);
        println!("{text}");
        assert_eq!(p.h, 9);
        assert!(!p.get(0, 0), "corners are gaps");
        assert!(p.get(1, 0) && p.get(1, 4) && p.get(1, 8));
        assert!(p.get(0, 2) && p.get(p.w - 1, 6));
        let one = segment("1", 20, 9).unwrap();
        assert!(!one.get(1, 0) && one.get(one.w - 1, 2));
    }

    #[test]
    fn thin_joins_lines_with_rounded_corners() {
        let l = thin("80", 40, 5).unwrap();
        let text = lines_text(&l);
        println!("{text}");
        let rows: Vec<&str> = text.lines().collect();
        assert!(rows[0].starts_with("╭────╮"));
        assert!(rows[2].starts_with("├────┤"));
        assert!(rows[2].contains("│    │"), "0 has no middle bar");
        assert!(rows[4].starts_with("╰────╯"));
        let seven = lines_text(&thin("7", 10, 3).unwrap());
        assert_eq!(seven.lines().next().unwrap(), "╶──╮");
    }

    #[test]
    fn fonts_fit_the_area() {
        for fill in [Fill::Solid, Fill::Dots] {
            for font in [TimeFont::Block, TimeFont::Segment, TimeFont::Thin] {
                for (cols, rows) in [(36, 5), (54, 17), (24, 3)] {
                    let art = render(font, fill, "12:34", cols, rows).unwrap();
                    let (w, h) = art.size();
                    assert!(w <= cols && h <= rows, "{font:?} {cols}x{rows}: {w}x{h}");
                }
            }
            assert!(render(TimeFont::Sans, fill, "12:34", 40, 5).is_none());
        }
    }

    #[test]
    fn dots_are_as_large_as_solid_blocks() {
        let solid = render(TimeFont::Block, Fill::Solid, "12:34", 36, 5).unwrap();
        let dots = render(TimeFont::Block, Fill::Dots, "12:34", 36, 5).unwrap();
        assert!(matches!(dots, Art::Dots(_)));
        assert_eq!(solid.size(), dots.size());
        let thin = render(TimeFont::Thin, Fill::Dots, "12:34", 36, 5).unwrap();
        assert!(matches!(thin, Art::Lines(_)));
    }
}

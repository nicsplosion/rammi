//! Volume slider: ten segments with gaps, sent as an image with the kitty
//! graphics protocol so segments and dragging are pixel-exact. Without graphics (tmux,
//! most terminals) it is a column of eighth blocks instead, and `CellDrag` makes up for
//! a pointer reported only in cells.

pub use rammi::term::Grid;

use ratatui::layout::Position;

use rammi::color::{self, DIM, Rgb};
use ratatui::buffer::Buffer;

const SEGS: i64 = 10;
const GAP: i64 = 2; // px between segments
const PAD: i64 = 2; // px above and below
/// The slider picture, under image ids 7 and 9 in turn.
pub fn picture() -> rammi::image::Swap {
    rammi::image::Swap::new(7, 9)
}

/// The slider's place in the grid.
pub trait Slider {
    /// The slider's column (1-based): centred between the last bar and the right border.
    fn column(&self) -> u16;
    fn volume_at(&self, py: i64) -> f64;
    /// For pointers reported in cells: the top inside row is full, the bottom one 0.
    fn volume_at_row(&self, row: u16) -> f64;
    /// Hit test; one column either side counts, to make it easy to grab.
    fn hit(&self, px: i64, py: i64) -> bool;
    /// Escape codes that draw the slider at `volume` in `color` in place of `picture`'s last.
    fn image(&self, volume: f64, color: Rgb, picture: &mut rammi::image::Swap) -> String;
}

/// Slider pixel rows: (top, height, segment height). Segments are whole px, all equal.
fn area(g: &Grid) -> (i64, i64, i64) {
    let inside = (g.rows as i64 - 2) * g.ch;
    let seg = ((inside - 2 * PAD - (SEGS - 1) * GAP) / SEGS).max(1);
    let h = SEGS * seg + (SEGS - 1) * GAP;
    (g.ch + (inside - h) / 2, h, seg)
}

impl Slider for Grid {
    fn column(&self) -> u16 {
        self.cols - 2
    }

    fn volume_at(&self, py: i64) -> f64 {
        let (top, h, _) = area(self);
        ((top + h - py) as f64 / h as f64).clamp(0.0, 1.0)
    }

    fn volume_at_row(&self, row: u16) -> f64 {
        let n = self.rows.saturating_sub(2).max(2) as f64;
        ((n - row as f64) / (n - 1.0)).clamp(0.0, 1.0)
    }

    fn hit(&self, px: i64, py: i64) -> bool {
        let x = px / self.cw + 1;
        let col = self.column() as i64;
        (col - 1..=col + 1).contains(&x) && self.ch <= py && py < (self.rows as i64 - 1) * self.ch
    }

    fn image(&self, vol: f64, color: Rgb, picture: &mut rammi::image::Swap) -> String {
        let w = self.cw as usize;
        let (top, h, seg_h) = area(self);
        let height = (self.rows as i64 - 2) * self.ch; // the image covers the inside rows
        let bottom = top - self.ch + h; // slider bottom, in image rows
        let row = |c: Rgb| [c.0, c.1, c.2, 255].repeat(w);
        let (on, off, blank) = (row(color), row(DIM), vec![0u8; 4 * w]);
        let pitch = (seg_h + GAP) as f64;
        let seg_h = seg_h as f64;
        let lit = vol * SEGS as f64; // segments from the bottom; the top lit one may be partial

        let mut pixels = Vec::with_capacity(4 * w * height as usize);
        for y in 0..height {
            let up = (bottom - y) as f64 - 0.5; // px above the slider bottom
            let line = if !(0.0..h as f64).contains(&up) {
                &blank
            } else {
                let (seg, into) = ((up / pitch).floor(), up % pitch);
                if into >= seg_h {
                    &blank
                } else if seg + into / seg_h < lit {
                    &on
                } else {
                    &off
                }
            };
            pixels.extend_from_slice(line);
        }

        picture.show(self.column() - 1, 1, w, height as usize, &pixels)
    }
}

/// Volume per column of a sideways drag on the text slider.
const FINE_STEP: f64 = 0.01;

/// A press on the slider where the pointer is reported in cells (tmux, zellij), which
/// would only give one volume per row: released in the pressed cell it is a click, which
/// nudges the volume a step toward it (`nudge`); dragged, each row up or down sets the
/// volume by row and each column sideways adds or removes 1%.
pub struct CellDrag {
    col: u16,
    row: u16,
    /// The volume at `col` in `row`.
    base: f64,
    moved: bool,
}

impl CellDrag {
    pub fn new(at: Position, volume: f64) -> CellDrag {
        CellDrag {
            col: at.x,
            row: at.y,
            base: volume,
            moved: false,
        }
    }

    /// Left the pressed cell.
    pub fn moved(&self) -> bool {
        self.moved
    }

    /// The volume with the pointer at `at`; `None` while it is still in the pressed cell.
    pub fn volume_at(&mut self, at: Position, g: &Grid) -> Option<f64> {
        if !self.moved && (at.x, at.y) == (self.col, self.row) {
            return None;
        }
        self.moved = true;
        if at.y != self.row {
            (self.col, self.row) = (at.x, at.y);
            self.base = g.volume_at_row(at.y);
        }
        let fine = (at.x as i64 - self.col as i64) as f64 * FINE_STEP;
        Some((self.base + fine).clamp(0.0, 1.0))
    }
}

/// A click on slider row `row` (0-based from the top of the terminal): up (1) if the row's
/// middle is above the fill's top, else down (-1).
pub fn nudge(g: &Grid, row: u16, volume: f64) -> i8 {
    let n = g.rows.saturating_sub(2).max(1);
    let from_bottom = n.saturating_sub(row) as f64; // the bottom inside row is 0
    if (from_bottom + 0.5) / n as f64 > volume {
        1
    } else {
        -1
    }
}

const EIGHTHS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// The slider as text in its column of `buf` (`cols` × `rows` cells): lit eighths in
/// `color` over the rest in the dim color.
pub fn draw_text(buf: &mut Buffer, cols: u16, rows: u16, volume: f64, color: Rgb) {
    let n = rows.saturating_sub(2);
    if n == 0 || cols < 3 {
        return;
    }
    let x = cols - 3;
    let lit = (volume.clamp(0.0, 1.0) * (n * 8) as f64).round() as i32;
    let (on, off) = (color::color(color), color::color(DIM));
    for k in 0..n {
        let level = (lit - 8 * k as i32).clamp(0, 8) as usize;
        if let Some(cell) = buf.cell_mut((x, rows - 2 - k)) {
            match level {
                0 => cell.set_char('█').set_fg(off),
                8 => cell.set_char('█').set_fg(on),
                l => cell.set_char(EIGHTHS[l]).set_fg(on).set_bg(off),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 6 rows: inside rows 1..=4, so a row sets 100, 66, 33 or 0%.
    const G: Grid = Grid {
        cols: 73,
        rows: 6,
        cw: 10,
        ch: 20,
    };

    #[test]
    fn staying_in_the_pressed_cell_is_a_click() {
        let mut d = CellDrag::new(Position::new(70, 2), 0.5);
        assert_eq!(d.volume_at(Position::new(70, 2), &G), None);
        assert!(!d.moved());
    }

    #[test]
    fn sideways_fine_tunes_and_rows_jump() {
        let mut d = CellDrag::new(Position::new(70, 2), 0.5);
        assert_eq!(d.volume_at(Position::new(73, 2), &G), Some(0.53));
        assert_eq!(d.volume_at(Position::new(68, 2), &G), Some(0.48));
        assert!(d.moved());
        // Up a row: that row's volume, then fine-tuned from where the row changed.
        assert_eq!(d.volume_at(Position::new(68, 1), &G), Some(1.0));
        let v = d.volume_at(Position::new(60, 1), &G).unwrap();
        assert!((v - 0.92).abs() < 1e-9);
        // Back in the pressed cell after moving: a drag, not a click.
        assert!(d.volume_at(Position::new(70, 2), &G).is_some());
    }

    #[test]
    fn a_click_nudges_toward_the_clicked_row() {
        // 50%: the fill's top is between rows 2 and 3.
        assert_eq!(nudge(&G, 1, 0.5), 1);
        assert_eq!(nudge(&G, 2, 0.5), 1);
        assert_eq!(nudge(&G, 3, 0.5), -1);
        assert_eq!(nudge(&G, 4, 0.5), -1);
        assert_eq!(nudge(&G, 4, 0.0), 1);
        assert_eq!(nudge(&G, 1, 1.0), -1);
    }
}

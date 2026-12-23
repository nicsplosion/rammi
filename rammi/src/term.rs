//! The terminal: its cell grid in pixels, and pixel mouse reporting.

use std::io;

use ratatui::crossterm::event::MouseEvent;
use ratatui::crossterm::terminal::window_size;
use ratatui::layout::Position;

/// Mouse buttons, drags and plain moves (1003, for the menu button that shows on hover), SGR
/// encoding (1006), in pixels (1016); bracketed paste (2004) and focus in/out (1004) for
/// typing into fields.
pub const INPUT_ON: &str = "\x1b[?1003h\x1b[?1006h\x1b[?1016h\x1b[?2004h\x1b[?1004h";
pub const INPUT_OFF: &str = "\x1b[?1004l\x1b[?2004l\x1b[?1016l\x1b[?1006l\x1b[?1003l";

/// Terminal size in cells, and the cell size in px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub cols: u16,
    pub rows: u16,
    pub cw: i64,
    pub ch: i64,
}

impl Grid {
    /// From the pixel size the terminal reports.
    pub fn measure() -> io::Result<Grid> {
        let ws = window_size()?;
        Ok(Grid {
            cols: ws.columns,
            rows: ws.rows,
            cw: (ws.width / ws.columns.max(1)).max(1) as i64,
            ch: (ws.height / ws.rows.max(1)).max(1) as i64,
        })
    }

    pub fn cell(&self, (px, py): (i64, i64)) -> Position {
        Position::new((px / self.cw) as u16, (py / self.ch) as u16)
    }
}

/// The pointer in px. With 1016 on, crossterm's column/row carry pixels; past the window's
/// top or left edge kitty reports 0, which crossterm's 1-based conversion wraps to u16::MAX.
pub fn pixels(m: &MouseEvent) -> (i64, i64) {
    let signed = |v: u16| (v as i16).max(0) as i64;
    (signed(m.column), signed(m.row))
}

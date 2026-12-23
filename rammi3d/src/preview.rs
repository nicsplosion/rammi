//! A drawn buffer as a picture, for looking at a frame without a terminal: each braille
//! dot a small round dot in its cell's colour, on black, at kitty's 10 pt cell size.

use std::path::Path;

use ratatui::buffer::Buffer;
use ratatui::style::Color;

const CELL: (usize, usize) = (10, 22);
const BITS: [[u32; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

/// Writes a binary PPM (P6); turn it into a PNG with any image tool.
pub fn write(path: &Path, buf: &Buffer) -> std::io::Result<()> {
    let (cols, rows) = (buf.area.width as usize, buf.area.height as usize);
    let (w, h) = (cols * CELL.0, rows * CELL.1);
    let mut px = vec![0u8; w * h * 3];
    for row in 0..rows {
        for col in 0..cols {
            let cell = &buf[(col as u16, row as u16)];
            let Some(ch) = cell.symbol().chars().next() else {
                continue;
            };
            let rgb_of = |c: Color| match c {
                Color::Rgb(r, g, b) => Some([r, g, b]),
                _ => None,
            };
            if ch == '▀' || ch == '▄' {
                let (top, bottom) = if ch == '▀' {
                    (rgb_of(cell.fg), rgb_of(cell.bg))
                } else {
                    (None, rgb_of(cell.fg))
                };
                for (half, c) in [(0, top), (1, bottom)] {
                    let Some(c) = c else { continue };
                    for y in
                        row * CELL.1 + half * CELL.1 / 2..row * CELL.1 + (half + 1) * CELL.1 / 2
                    {
                        for x in col * CELL.0..(col + 1) * CELL.0 {
                            px[(y * w + x) * 3..][..3].copy_from_slice(&c);
                        }
                    }
                }
                continue;
            }
            let bits = ch as u32;
            if !(0x2800..=0x28ff).contains(&bits) {
                continue;
            }
            let bits = bits - 0x2800;
            let rgb = match cell.fg {
                Color::Rgb(r, g, b) => [r, g, b],
                _ => [200, 200, 200],
            };
            for (dy, line) in BITS.iter().enumerate() {
                for (dx, bit) in line.iter().enumerate() {
                    if bits & bit == 0 {
                        continue;
                    }
                    let cx = col * CELL.0 + 2 + dx * 5 + 1;
                    let cy = row * CELL.1 + 2 + dy * 5 + 2;
                    for y in cy.saturating_sub(1)..=cy + 1 {
                        for x in cx.saturating_sub(1)..=cx + 1 {
                            if (x as i32 - cx as i32).abs() + (y as i32 - cy as i32).abs() <= 1
                                && x < w
                                && y < h
                            {
                                px[(y * w + x) * 3..][..3].copy_from_slice(&rgb);
                            }
                        }
                    }
                }
            }
        }
    }
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    out.extend(px);
    std::fs::write(path, out)
}

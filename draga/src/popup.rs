//! The instruction popup: a small btop-style box of text next to the marks.

use std::collections::HashMap;
use std::process::Command;

use fontdue::{Font, FontSettings, Metrics};

use crate::marks::Rgb;

const FONT_PX: f32 = 12.0;
const PAD_X: f64 = 10.0;
const PAD_Y: f64 = 7.0;
const RADIUS: f64 = 6.0;
const FILL: Rgb = (8, 8, 8);
const FILL_ALPHA: f64 = 0.88;

/// A line of text in colored runs.
pub type Line = Vec<(String, Rgb)>;

pub struct Text {
    font: Font,
    /// Glyph bitmaps at the current device size.
    glyphs: HashMap<char, (Metrics, Vec<u8>)>,
    glyph_px: f32,
}

impl Text {
    /// `path`, or the system monospace font from fontconfig.
    pub fn load(path: Option<&str>) -> Result<Text, String> {
        let path = match path {
            Some(p) => p.to_string(),
            None => {
                let out = Command::new("fc-match")
                    .args(["-f", "%{file}", "monospace"])
                    .output()
                    .map_err(|e| format!("fc-match: {e}"))?;
                String::from_utf8_lossy(&out.stdout).trim().to_string()
            }
        };
        let bytes = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
        let font =
            Font::from_bytes(bytes, FontSettings::default()).map_err(|e| format!("{path}: {e}"))?;
        Ok(Text {
            font,
            glyphs: HashMap::new(),
            glyph_px: 0.0,
        })
    }

    fn advance(&self) -> f64 {
        self.font.metrics('M', FONT_PX).advance_width as f64
    }

    fn line_height(&self) -> f64 {
        self.font
            .horizontal_line_metrics(FONT_PX)
            .map_or(FONT_PX as f64 * 1.3, |m| m.new_line_size as f64)
            .ceil()
    }

    /// Logical size of a popup showing `lines`.
    pub fn size(&self, lines: &[Line]) -> (f64, f64) {
        let cols = lines
            .iter()
            .map(|l| l.iter().map(|(s, _)| s.chars().count()).sum::<usize>())
            .max()
            .unwrap_or(0);
        (
            (cols as f64 * self.advance() + 2.0 * PAD_X).ceil(),
            (lines.len() as f64 * self.line_height() + 2.0 * PAD_Y).ceil(),
        )
    }

    /// Draws the popup into `canvas` (premultiplied ARGB8888, `width`×`height` px at `scale`).
    pub fn draw(
        &mut self,
        canvas: &mut [u8],
        width: u32,
        height: u32,
        scale: f64,
        lines: &[Line],
        frame: Rgb,
    ) {
        background(canvas, width, height, scale, frame);
        let px = FONT_PX * scale as f32;
        if px != self.glyph_px {
            self.glyphs.clear();
            self.glyph_px = px;
        }
        let ascent = self
            .font
            .horizontal_line_metrics(px)
            .map_or(px * 0.8, |m| m.ascent) as f64;
        let advance = self.advance() * scale;
        let line_height = self.line_height() * scale;
        for (row, line) in lines.iter().enumerate() {
            let baseline = (PAD_Y * scale + row as f64 * line_height + ascent).round() as i64;
            let mut col = 0;
            for (s, color) in line {
                for c in s.chars() {
                    let pen = (PAD_X * scale + col as f64 * advance).round() as i64;
                    col += 1;
                    let font = &self.font;
                    let (m, bitmap) = self
                        .glyphs
                        .entry(c)
                        .or_insert_with(|| font.rasterize(c, px));
                    let top = baseline - (m.height as i64 + m.ymin as i64);
                    blit(
                        canvas,
                        width,
                        height,
                        pen + m.xmin as i64,
                        top,
                        m.width,
                        m.height,
                        bitmap,
                        *color,
                    );
                }
            }
        }
    }
}

/// Rounded box: translucent fill, 1 px border in the frame color.
fn background(canvas: &mut [u8], width: u32, height: u32, scale: f64, frame: Rgb) {
    let (w, h) = (width as f64 / scale, height as f64 / scale);
    for py in 0..height {
        for px in 0..width {
            let x = (px as f64 + 0.5) / scale;
            let y = (py as f64 + 0.5) / scale;
            // Signed distance to the rounded rectangle inset by half the border.
            let qx = (x - w / 2.0).abs() - (w / 2.0 - 0.5 - RADIUS);
            let qy = (y - h / 2.0).abs() - (h / 2.0 - 0.5 - RADIUS);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - RADIUS;
            let fill = ((-d) * scale + 0.5).clamp(0.0, 1.0) * FILL_ALPHA;
            let border = ((0.5 - d.abs()) * scale + 0.5).clamp(0.0, 1.0);
            let a = border + fill * (1.0 - border);
            let ch =
                |f: u8, b: u8| (b as f64 * border + f as f64 * fill * (1.0 - border)).round() as u8;
            let i = ((py * width + px) * 4) as usize;
            canvas[i..i + 4].copy_from_slice(&[
                ch(FILL.2, frame.2),
                ch(FILL.1, frame.1),
                ch(FILL.0, frame.0),
                (a * 255.0).round() as u8,
            ]);
        }
    }
}

/// Draws a coverage bitmap in `color` over the canvas.
#[allow(clippy::too_many_arguments)]
fn blit(
    canvas: &mut [u8],
    width: u32,
    height: u32,
    x: i64,
    y: i64,
    w: usize,
    h: usize,
    bitmap: &[u8],
    color: Rgb,
) {
    for gy in 0..h {
        let py = y + gy as i64;
        if py < 0 || py >= height as i64 {
            continue;
        }
        for gx in 0..w {
            let px = x + gx as i64;
            let cov = bitmap[gy * w + gx] as f64 / 255.0;
            if px < 0 || px >= width as i64 || cov == 0.0 {
                continue;
            }
            let i = ((py as u32 * width + px as u32) * 4) as usize;
            let dst = &mut canvas[i..i + 4];
            for (k, c) in [color.2, color.1, color.0, 255].into_iter().enumerate() {
                dst[k] = (c as f64 * cov + dst[k] as f64 * (1.0 - cov)).round() as u8;
            }
        }
    }
}

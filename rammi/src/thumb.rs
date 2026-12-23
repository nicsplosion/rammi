//! Thumbnails: a small square picture (an album cover, a headline's image), decoded once and
//! drawn as a dot matrix, as itself, or in text. Fetching the bytes is the app's.

use std::io::Cursor;

use ::image as decode;
use decode::imageops::FilterType;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use serde::{Deserialize, Serialize};

use crate::color::{self, Rgb};
use crate::dots::Dots;

/// Side of the stored square; drawing averages it down to the size shown (as a picture,
/// that is up to about this many device px).
const SOURCE: u32 = 256;
/// Pictures come from strangers: larger ones than this, or ones that decode to more, are
/// refused rather than read into memory.
const MAX_SIDE: u32 = 10_000;
const MAX_ALLOC: u64 = 256 << 20;
/// A dot's diameter as a share of the spacing.
const DOT_FILL: f32 = 0.78;

/// How a thumbnail is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    Off,
    /// Two pixels per cell (▀, top and bottom colors).
    Blocks,
    /// A dot-matrix picture: round dots in their own colors where the terminal shows
    /// pictures, else braille (2×4 dots per cell).
    #[default]
    Dots,
    /// The picture itself where the terminal shows pictures, else blocks.
    Photo,
}

impl Style {
    pub fn is_on(self) -> bool {
        self != Style::Off
    }

    /// Drawn as a picture where the terminal can.
    pub fn is_picture(self) -> bool {
        matches!(self, Style::Dots | Style::Photo)
    }

    pub const ALL: &[Style] = &[Style::Off, Style::Blocks, Style::Dots, Style::Photo];

    pub fn name(self) -> &'static str {
        match self {
            Style::Off => "off",
            Style::Blocks => "blocks",
            Style::Dots => "dots",
            Style::Photo => "photo",
        }
    }
}

/// A square picture, `SOURCE`×`SOURCE`, row-major.
pub struct Thumb {
    pixels: Vec<Rgb>,
}

impl Thumb {
    /// JPEG, PNG or WebP bytes, cropped to the middle square. `None` if they aren't.
    pub fn decode(bytes: &[u8]) -> Option<Thumb> {
        let mut reader = decode::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .ok()?;
        let mut limits = decode::Limits::default();
        limits.max_image_width = Some(MAX_SIDE);
        limits.max_image_height = Some(MAX_SIDE);
        limits.max_alloc = Some(MAX_ALLOC);
        reader.limits(limits);
        reader.decode().ok().map(Thumb::from_image)
    }

    fn from_image(img: decode::DynamicImage) -> Thumb {
        let (w, h) = (img.width(), img.height());
        let side = w.min(h);
        let square = img.crop_imm((w - side) / 2, (h - side) / 2, side, side);
        let small = square
            .resize_exact(SOURCE, SOURCE, FilterType::Triangle)
            .to_rgb8();
        Thumb {
            pixels: small.pixels().map(|p| (p[0], p[1], p[2])).collect(),
        }
    }

    /// A picture from a function of the place, 0..1 across and down (samples, tests).
    pub fn from_fn(f: impl Fn(f32, f32) -> Rgb) -> Thumb {
        let at = |v: u32| (v as f32 + 0.5) / SOURCE as f32;
        let pixels = (0..SOURCE * SOURCE)
            .map(|i| f(at(i % SOURCE), at(i / SOURCE)))
            .collect();
        Thumb { pixels }
    }

    /// The picture as `n`×`n` pixels, each the average of the source pixels it covers.
    pub fn sample(&self, n: usize) -> Vec<Rgb> {
        let src = SOURCE as usize;
        let mut out = Vec::with_capacity(n * n);
        for row in 0..n {
            let (y0, y1) = span(row, n, src);
            for col in 0..n {
                let (x0, x1) = span(col, n, src);
                let mut sum = [0u32; 3];
                for y in y0..y1 {
                    for &(r, g, b) in &self.pixels[y * src + x0..y * src + x1] {
                        sum[0] += r as u32;
                        sum[1] += g as u32;
                        sum[2] += b as u32;
                    }
                }
                let count = ((y1 - y0) * (x1 - x0)) as u32;
                out.push((
                    (sum[0] / count) as u8,
                    (sum[1] / count) as u8,
                    (sum[2] / count) as u8,
                ));
            }
        }
        out
    }

    /// RGBA for a `w`×`h` px picture, for kitty: `dots` round dots across, or for `Photo`
    /// (and the rest) the picture itself, the largest square in the middle.
    pub fn pixels(&self, style: Style, dots: usize, w: usize, h: usize) -> Vec<u8> {
        if style == Style::Dots {
            let n = dots.max(1);
            let lit: Vec<_> = self.sample(n).into_iter().map(Some).collect();
            return crate::image::dot_matrix(n, n, &lit, w, h, DOT_FILL);
        }
        let side = w.min(h);
        let (ox, oy) = ((w - side) / 2, (h - side) / 2);
        let px = self.sample(side);
        let mut out = vec![0u8; w * h * 4];
        for y in 0..side {
            for x in 0..side {
                let (r, g, b) = px[y * side + x];
                let i = 4 * ((y + oy) * w + x + ox);
                out[i..i + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
        out
    }

    /// In `area` (2h × h cells, about square) as text. Blocks (and photo): each cell is two
    /// pixels stacked (▀, top in the foreground, bottom in the background), a 2h × 2h
    /// image. Dots: a dithered braille picture, 4h × 4h dots.
    pub fn draw(&self, buf: &mut Buffer, area: Rect, style: Style) {
        if style == Style::Dots {
            let n = 2 * area.width as usize;
            Dots::picture(n, n, &self.sample(n)).draw(buf, area);
            return;
        }
        let n = area.width as usize;
        let px = self.sample(n);
        for row in 0..area.height as usize {
            for col in 0..n {
                let top = px.get(2 * row * n + col);
                let bottom = px.get((2 * row + 1) * n + col);
                if let (Some(&top), Some(&bottom), Some(cell)) = (
                    top,
                    bottom,
                    buf.cell_mut((area.x + col as u16, area.y + row as u16)),
                ) {
                    cell.set_char('▀')
                        .set_fg(color::color(top))
                        .set_bg(color::color(bottom));
                }
            }
        }
    }
}

/// Source range covered by output pixel `i` of `n`; never empty.
fn span(i: usize, n: usize, src: usize) -> (usize, usize) {
    let a = i * src / n;
    let b = ((i + 1) * src / n).max(a + 1).min(src);
    (a.min(src - 1), b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::image;

    fn quadrants() -> Thumb {
        let s = SOURCE as usize;
        let pixels = (0..s * s)
            .map(|i| {
                let (x, y) = (i % s, i / s);
                match (x < s / 2, y < s / 2) {
                    (true, true) => (255, 0, 0),
                    (false, true) => (0, 255, 0),
                    (true, false) => (0, 0, 255),
                    (false, false) => (255, 255, 255),
                }
            })
            .collect();
        Thumb { pixels }
    }

    #[test]
    fn sampling_keeps_the_layout_and_averages_edges() {
        let thumb = quadrants();
        assert_eq!(
            thumb.sample(2),
            vec![(255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 255)]
        );
        let three = thumb.sample(3);
        assert_eq!(three[0], (255, 0, 0));
        assert_eq!(three[8], (255, 255, 255));
        // The middle pixel straddles all four quadrants.
        let (r, g, b) = three[4];
        assert!(r > 100 && g > 100 && b > 100, "{:?}", three[4]);
        assert_eq!(thumb.sample(100).len(), 100 * 100);
    }

    #[test]
    fn wide_images_are_cropped_square() {
        let mut img = image::RgbImage::from_pixel(300, 100, image::Rgb([0, 0, 0]));
        for y in 0..100 {
            for x in 100..200 {
                img.put_pixel(x, y, image::Rgb([200, 200, 200]));
            }
        }
        let thumb = Thumb::from_image(image::DynamicImage::ImageRgb8(img));
        assert!(thumb.sample(4).iter().all(|&(r, _, _)| r > 150));
    }

    #[test]
    fn only_pictures_decode_and_huge_ones_are_refused() {
        let png = |w, h| {
            let mut out = Cursor::new(Vec::new());
            image::RgbImage::new(w, h)
                .write_to(&mut out, image::ImageFormat::Png)
                .unwrap();
            out.into_inner()
        };
        assert!(Thumb::decode(&png(20, 10)).is_some());
        assert!(Thumb::decode(&png(MAX_SIDE + 1, 1)).is_none());
        assert!(Thumb::decode(b"<html>not found</html>").is_none());
        assert!(Thumb::decode(b"").is_none());
    }
}

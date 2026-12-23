//! A frame shrunk onto the look's grid: each grid cell is the average of the frame's
//! pixels under it (in linear light, weighted by alpha), placed to fit or fill.

use rammi::color::Rgb;
use serde::{Deserialize, Serialize};

use crate::source::Frame;

/// How the picture meets the grid's shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scale {
    /// All of it, with empty bands at the sides or top and bottom (letterbox).
    #[default]
    Fit,
    /// The whole grid, cropping what sticks out.
    Fill,
    /// The panel takes the picture's shape (its height follows the width), so nothing is
    /// cropped or left empty; drawn as `Fit`.
    Frame,
}

impl Scale {
    pub const ALL: [Scale; 3] = [Scale::Fit, Scale::Fill, Scale::Frame];

    pub fn name(self) -> &'static str {
        match self {
            Scale::Fit => "fit",
            Scale::Fill => "fill",
            Scale::Frame => "frame to picture",
        }
    }
}

/// A frame on a `cols`×`rows` grid: `rgb` is the whole grid (`None` outside the picture
/// and where it's see-through), and the picture covers `w`×`h` cells from (`x`, `y`).
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub cols: usize,
    pub rows: usize,
    pub rgb: Vec<Option<Rgb>>,
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Placed {
    /// Just the picture's cells (a fitted picture without its empty bands): cols, rows
    /// and the cells.
    pub fn picture(&self) -> (usize, usize, Vec<Option<Rgb>>) {
        let mut out = Vec::with_capacity(self.w * self.h);
        for row in self.y..self.y + self.h {
            out.extend_from_slice(&self.rgb[row * self.cols + self.x..][..self.w]);
        }
        (self.w, self.h, out)
    }
}

/// Shrinks (or, for a small picture, enlarges) `f` onto a `cols`×`rows` grid of square
/// cells.
pub fn place(f: &Frame, cols: usize, rows: usize, scale: Scale) -> Placed {
    let (cols, rows) = (cols.max(1), rows.max(1));
    let (fw, fh) = (f.w as f64, f.h as f64);
    let (pic, grid) = (fw / fh, cols as f64 / rows as f64);
    // The picture's cells, and the part of the frame they show.
    let (w, h, src) = match scale {
        Scale::Fit | Scale::Frame if pic > grid => {
            let h = ((cols as f64 / pic).round() as usize).clamp(1, rows);
            (cols, h, (0.0, 0.0, fw, fh))
        }
        Scale::Fit | Scale::Frame => {
            let w = ((rows as f64 * pic).round() as usize).clamp(1, cols);
            (w, rows, (0.0, 0.0, fw, fh))
        }
        Scale::Fill if pic > grid => {
            let sw = fh * grid;
            (cols, rows, ((fw - sw) / 2.0, 0.0, sw, fh))
        }
        Scale::Fill => {
            let sh = fw / grid;
            (cols, rows, (0.0, (fh - sh) / 2.0, fw, sh))
        }
    };
    let (x, y) = ((cols - w) / 2, (rows - h) / 2);
    let cells = shrink(f, src, w, h);
    let mut rgb = vec![None; cols * rows];
    for row in 0..h {
        rgb[(y + row) * cols + x..][..w].copy_from_slice(&cells[row * w..][..w]);
    }
    Placed {
        cols,
        rows,
        rgb,
        x,
        y,
        w,
        h,
    }
}

/// The part of `f` from (`sx`, `sy`), `sw`×`sh` frame px, as `w`×`h` cells: each the
/// average of the pixels whose centers fall in it, or the nearest pixel when none do.
/// Cells mostly see-through are `None`.
fn shrink(
    f: &Frame,
    (sx, sy, sw, sh): (f64, f64, f64, f64),
    w: usize,
    h: usize,
) -> Vec<Option<Rgb>> {
    let lin = to_linear();
    // The frame px each cell edge falls on: pixels whose centers are in [a, b).
    let edges = |start: f64, len: f64, n: usize, max: usize| -> Vec<usize> {
        (0..=n)
            .map(|k| {
                let at = start + len * k as f64 / n as f64;
                ((at - 0.5).ceil().max(0.0) as usize).min(max)
            })
            .collect()
    };
    let xs = edges(sx, sw, w, f.w);
    let ys = edges(sy, sh, h, f.h);
    let mut out = vec![None; w * h];
    rammi::par::rows(&mut out, w, |first, band| {
        for (dy, line) in band.chunks_mut(w).enumerate() {
            let row = first + dy;
            let (mut y0, mut y1) = (ys[row], ys[row + 1]);
            if y1 <= y0 {
                let c = (sy + sh * (row as f64 + 0.5) / h as f64) as usize;
                (y0, y1) = (c.min(f.h - 1), c.min(f.h - 1) + 1);
            }
            for (col, cell) in line.iter_mut().enumerate() {
                let (mut x0, mut x1) = (xs[col], xs[col + 1]);
                if x1 <= x0 {
                    let c = (sx + sw * (col as f64 + 0.5) / w as f64) as usize;
                    (x0, x1) = (c.min(f.w - 1), c.min(f.w - 1) + 1);
                }
                let mut sum = [0f64; 3];
                let mut alpha = 0f64;
                for py in y0..y1 {
                    let line = &f.rgba[4 * (py * f.w + x0)..4 * (py * f.w + x1)];
                    for p in line.as_chunks::<4>().0 {
                        let a = p[3] as f64 / 255.0;
                        for k in 0..3 {
                            sum[k] += lin[p[k] as usize] * a;
                        }
                        alpha += a;
                    }
                }
                let count = ((y1 - y0) * (x1 - x0)) as f64;
                if alpha / count < 0.5 {
                    continue;
                }
                let c = |k: usize| to_srgb(sum[k] / alpha);
                *cell = Some((c(0), c(1), c(2)));
            }
        }
    });
    out
}

fn to_linear() -> [f64; 256] {
    let mut t = [0.0; 256];
    for (i, v) in t.iter_mut().enumerate() {
        let c = i as f64 / 255.0;
        *v = if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        };
    }
    t
}

fn to_srgb(l: f64) -> u8 {
    let c = if l <= 0.0031308 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `w`×`h` frame from a function of the pixel.
    pub fn frame(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 4]) -> Frame {
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&f(x, y));
            }
        }
        Frame { w, h, rgba }
    }

    #[test]
    fn shrinking_averages_the_pixels_not_picks_one() {
        // A fine black and white checkerboard: nearest would give pure black or white.
        let f = frame(64, 64, |x, y| {
            if (x + y) % 2 == 0 {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 255]
            }
        });
        let p = place(&f, 8, 8, Scale::Fit);
        assert_eq!((p.w, p.h, p.x, p.y), (8, 8, 0, 0));
        for c in &p.rgb {
            // Half the light, in linear terms, is sRGB 188.
            assert_eq!(*c, Some((188, 188, 188)));
        }
    }

    #[test]
    fn a_wide_picture_fits_with_bands_top_and_bottom() {
        let f = frame(200, 100, |x, _| {
            if x < 100 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        });
        let p = place(&f, 20, 20, Scale::Fit);
        assert_eq!((p.x, p.y, p.w, p.h), (0, 5, 20, 10));
        assert_eq!(p.rgb[0], None, "the band above is empty");
        assert_eq!(p.rgb[5 * 20], Some((255, 0, 0)));
        assert_eq!(p.rgb[5 * 20 + 19], Some((0, 0, 255)));
        assert_eq!(p.rgb[15 * 20], None, "and the band below");
        let (w, h, cells) = p.picture();
        assert_eq!((w, h, cells.len()), (20, 10, 200));
        assert!(cells.iter().all(Option::is_some));
    }

    #[test]
    fn a_tall_picture_fits_with_bands_at_the_sides() {
        let f = frame(50, 100, |_, _| [9, 9, 9, 255]);
        let p = place(&f, 20, 10, Scale::Fit);
        assert_eq!((p.x, p.y, p.w, p.h), (7, 0, 5, 10));
    }

    #[test]
    fn fill_crops_the_middle() {
        // Red, green, blue thirds; a square grid filled from it keeps the green middle.
        let f = frame(300, 100, |x, _| match x / 100 {
            0 => [255, 0, 0, 255],
            1 => [0, 255, 0, 255],
            _ => [0, 0, 255, 255],
        });
        let p = place(&f, 10, 10, Scale::Fill);
        assert_eq!((p.x, p.y, p.w, p.h), (0, 0, 10, 10));
        assert!(p.rgb.iter().all(|&c| c == Some((0, 255, 0))));
        let tall = frame(10, 40, |_, y| {
            if !(10..30).contains(&y) {
                [0, 0, 0, 255]
            } else {
                [255; 4]
            }
        });
        let p = place(&tall, 4, 2, Scale::Fill);
        assert!(
            p.rgb.iter().all(|&c| c == Some((255, 255, 255))),
            "{:?}",
            p.rgb
        );
    }

    #[test]
    fn a_small_picture_is_enlarged_cell_by_cell() {
        let f = frame(2, 1, |x, _| {
            if x == 0 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 255]
            }
        });
        let p = place(&f, 8, 4, Scale::Fit);
        assert_eq!(p.rgb[0], Some((255, 0, 0)));
        assert_eq!(p.rgb[7], Some((0, 255, 0)));
        assert!(p.rgb.iter().all(Option::is_some));
    }

    #[test]
    fn see_through_parts_stay_unlit() {
        let f = frame(20, 20, |x, _| {
            if x < 10 {
                [0, 0, 0, 0]
            } else {
                [200, 100, 50, 255]
            }
        });
        let p = place(&f, 2, 2, Scale::Fit);
        assert_eq!(p.rgb[0], None);
        assert_eq!(
            p.rgb[1],
            Some((200, 100, 50)),
            "alpha-weighted, so no dark fringe"
        );
    }
}

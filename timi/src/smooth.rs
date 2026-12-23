//! The time in a system font, rasterized with fontdue into an RGBA picture for the kitty
//! graphics protocol.

use std::collections::HashMap;
use std::process::Command;

use fontdue::{Font, FontSettings};
use rammi::color::Rgb;

/// Fonts by fontconfig pattern, loaded on first use; `None` if one couldn't be loaded.
#[derive(Default)]
pub struct Fonts {
    loaded: HashMap<String, Option<Font>>,
}

impl Fonts {
    pub fn get(&mut self, pattern: &str) -> Option<&Font> {
        self.loaded
            .entry(pattern.to_string())
            .or_insert_with(|| load(pattern))
            .as_ref()
    }
}

fn fc_match(format: &str, pattern: &str) -> Option<String> {
    let out = Command::new("fc-match")
        .args(["-f", format, pattern])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

/// fc-match's `file` and `index` lines: a file can hold several fonts (.ttc).
fn file_and_index(out: &str) -> Option<(&str, u32)> {
    let (file, index) = out.split_once('\n').unwrap_or((out, "0"));
    let file = file.trim();
    (!file.is_empty()).then(|| (file, index.trim().parse().unwrap_or(0)))
}

fn load(pattern: &str) -> Option<Font> {
    let out = fc_match("%{file}\n%{index}", pattern)?;
    let (path, index) = file_and_index(&out)?;
    let bytes = std::fs::read(path).ok()?;
    let settings = FontSettings {
        collection_index: index,
        // Curves are flattened for this size; at the default 40 a big clock shows corners.
        scale: 400.0,
        ..FontSettings::default()
    };
    Font::from_bytes(bytes, settings).ok()
}

/// The installed font fontconfig picks for `pattern`, e.g. "DejaVu Sans Bold": it always
/// picks one, so this shows whether the pattern was found.
pub fn matched(pattern: &str) -> Option<String> {
    fc_match("%{family[0]} %{style[0]}", pattern)
}

/// How much of the picture's width the time may fill.
const FILL_W: f32 = 0.96;

fn digit_height(font: &Font, px: f32) -> f32 {
    font.metrics('0', px).height as f32
}

/// A character's width; digits share the widest one's.
fn advance(font: &Font, c: char, px: f32) -> f32 {
    if c.is_ascii_digit() {
        ('0'..='9')
            .map(|d| font.metrics(d, px).advance_width)
            .fold(0.0, f32::max)
    } else {
        font.metrics(c, px).advance_width
    }
}

/// The font size at which `text` fills `w`×`h`, and its width then.
fn fit(font: &Font, text: &str, w: usize, h: usize) -> (f32, f32) {
    let width = |px: f32| text.chars().map(|c| advance(font, c, px)).sum::<f32>();
    let probe = 100.0;
    let px = probe * (h as f32 * 0.86) / digit_height(font, probe).max(1.0);
    let px = px * (w as f32 * FILL_W / width(px).max(1.0)).min(1.0);
    (px, width(px))
}

/// Width in px of a picture that holds the largest `text` that fits `w`×`h`.
pub fn width(font: &Font, text: &str, w: usize, h: usize) -> usize {
    ((fit(font, text, w, h).1 / FILL_W).ceil() as usize).min(w)
}

/// Px from the left of a `w`×`h` picture to where the first character's ink starts: a 1 sits
/// in the middle of a digit's width.
pub fn ink_left(font: &Font, text: &str, w: usize, h: usize) -> usize {
    let Some(c) = text.chars().next() else {
        return 0;
    };
    let (px, text_w) = fit(font, text, w, h);
    let ink = font.metrics(c, px).width as f32;
    ((w as f32 - text_w + advance(font, c, px) - ink) / 2.0).max(0.0) as usize
}

/// `text` as `w`×`h` RGBA, centered, as large as fits with a little margin. Digits share
/// one width so the time doesn't shift as it changes. `color_at(f)`: 0.0 at the bottom
/// of the digits, 1.0 at the top.
pub fn render(
    font: &Font,
    text: &str,
    w: usize,
    h: usize,
    color_at: impl Fn(f64) -> Rgb,
) -> Vec<u8> {
    let mut out = vec![0u8; 4 * w * h];
    if w == 0 || h == 0 {
        return out;
    }
    let (px, text_w) = fit(font, text, w, h);
    let cap = digit_height(font, px);
    let baseline = (h as f32 + cap) / 2.0;
    let mut pen = (w as f32 - text_w) / 2.0;
    for c in text.chars() {
        let cell = advance(font, c, px);
        let (m, coverage) = font.rasterize(c, px);
        let gx = (pen + (cell - m.width as f32) / 2.0).round() as i64;
        let gy = (baseline - m.height as f32 - m.ymin as f32).round() as i64;
        for y in 0..m.height {
            let iy = gy + y as i64;
            if !(0..h as i64).contains(&iy) {
                continue;
            }
            let f = ((baseline - iy as f32) / cap.max(1.0)).clamp(0.0, 1.0) as f64;
            let (r, g, b) = color_at(f);
            for x in 0..m.width {
                let ix = gx + x as i64;
                let a = coverage[y * m.width + x];
                if a == 0 || !(0..w as i64).contains(&ix) {
                    continue;
                }
                let i = 4 * (iy as usize * w + ix as usize);
                let a = a.max(out[i + 3]);
                out[i..i + 4].copy_from_slice(&[r, g, b, a]);
            }
        }
        pen += cell;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_fc_matchs_file_and_index() {
        assert_eq!(file_and_index("/f/Noto.ttc\n2"), Some(("/f/Noto.ttc", 2)));
        assert_eq!(file_and_index("/f/a.ttf"), Some(("/f/a.ttf", 0)));
        assert_eq!(file_and_index(""), None);
    }

    #[test]
    fn draws_centered_inside_the_picture() {
        let mut fonts = Fonts::default();
        let Some(font) = fonts.get("sans-serif:bold") else {
            eprintln!("no system font; skipped");
            return;
        };
        let (w, h) = (300, 100);
        let px = render(font, "12:34", w, h, |_| (255, 0, 0));
        let lit: Vec<(usize, usize)> = (0..w * h)
            .filter(|i| px[4 * i + 3] > 128)
            .map(|i| (i % w, i / w))
            .collect();
        assert!(!lit.is_empty());
        let (x0, x1) = (
            lit.iter().map(|p| p.0).min().unwrap(),
            lit.iter().map(|p| p.0).max().unwrap(),
        );
        let (y0, y1) = (
            lit.iter().map(|p| p.1).min().unwrap(),
            lit.iter().map(|p| p.1).max().unwrap(),
        );
        assert!(
            x0 > 0 && x1 < w - 1 && y0 > 0 && y1 < h - 1,
            "{x0}-{x1} {y0}-{y1}"
        );
        assert!(
            (x0 as i64 - (w - 1 - x1) as i64).abs() < 20,
            "about centered"
        );
        assert!(y1 - y0 > h * 3 / 4, "fills the height");
    }
}

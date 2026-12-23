//! Weather icons, 12×4 cells, or 6×2 for the forecast. LED dots (a picture) and braille
//! dots draw the shapes in `sky`; the small ones and half blocks draw pixel art, 12×8
//! pixels (doubled on large widgets, halved for the forecast).

use rammi::color::{self, Rgb};
use rammi::colors::Resolved;
use rammi::dots::Dots;
use rammi::image::dot_matrix_shaded;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::config::{IconFill, IconStyle};
use crate::sky::{self, Part};
use crate::weather::Condition;

pub const W: usize = 12;
pub const H: usize = 8;

const SUN: [&str; H] = [
    ".....SS.....",
    "..S......S..",
    "....SSSS....",
    "SS.SSSSSS.SS",
    "...SSSSSS...",
    "....SSSS....",
    "..S......S..",
    ".....SS.....",
];

const MOON: [&str; H] = [
    "....SSSS....",
    "..SSS.......",
    ".SSS........",
    ".SSS........",
    ".SSS........",
    ".SSSS.......",
    "..SSSSSSSS..",
    "....SSSS....",
];

const CLOUD: [&str; H] = [
    "............",
    ".....CCC....",
    "...CCCCCCC..",
    "..CCCCCCCCC.",
    ".CCCCCCCCCCC",
    "CCCCCCCCCCCC",
    ".DDDDDDDDDD.",
    "............",
];

const PARTLY_DAY: [&str; H] = [
    "..S..S......",
    "...SSSS.....",
    "S.SSS.CCC...",
    "..SS.CCCCCC.",
    "S.S.CCCCCCCC",
    "...CCCCCCCCC",
    "....DDDDDDD.",
    "............",
];

const PARTLY_NIGHT: [&str; H] = [
    "..SSS.......",
    ".SS.........",
    "SS....CCC...",
    "SS...CCCCCC.",
    "SS..CCCCCCCC",
    ".SSCCCCCCCCC",
    "....DDDDDDD.",
    "............",
];

const FOG: [&str; H] = [
    "............",
    "FFFFFFFFFF..",
    "............",
    "..FFFFFFFFFF",
    "............",
    "FFFFFFFFFF..",
    "............",
    "..FFFFFFFFFF",
];

/// The top of the cloud the precipitation icons share.
const CLOUD_TOP: [&str; 5] = [
    "....CCC.....",
    "..CCCCCCC...",
    ".CCCCCCCCCC.",
    "CCCCCCCCCCCC",
    ".DDDDDDDDDD.",
];

const RAIN: [&str; 3] = ["..R..R..R...", ".R..R..R....", "R..R..R....."];
const DRIZZLE: [&str; 3] = ["...R....R...", "............", "..R....R...."];
const SNOW: [&str; 3] = [".W...W...W..", "...W...W....", ".W...W...W.."];
const SLEET: [&str; 3] = [".R...W...R..", "...W...R....", ".R...W...W.."];
const THUNDER: [&str; 3] = ["......ZZ....", ".....ZZ.....", "....Z......."];

fn art(c: Condition, day: bool) -> Vec<&'static str> {
    let with = |below: [&'static str; 3]| CLOUD_TOP.iter().chain(below.iter()).copied().collect();
    match c {
        Condition::Clear if day => SUN.to_vec(),
        Condition::Clear => MOON.to_vec(),
        Condition::PartlyCloudy if day => PARTLY_DAY.to_vec(),
        Condition::PartlyCloudy => PARTLY_NIGHT.to_vec(),
        Condition::Cloudy => CLOUD.to_vec(),
        Condition::Fog => FOG.to_vec(),
        Condition::Drizzle => with(DRIZZLE),
        Condition::Rain => with(RAIN),
        Condition::Sleet => with(SLEET),
        Condition::Snow => with(SNOW),
        Condition::Thunder => with(THUNDER),
    }
}

/// Hand-drawn half-size icons for the forecast: halving the big ones blurs them.
fn mini(c: Condition, day: bool) -> [&'static str; H / 2] {
    match c {
        Condition::Clear if day => ["..SS..", ".SSSS.", ".SSSS.", "..SS.."],
        Condition::Clear => ["..SSS.", ".SS...", ".SS...", "..SSS."],
        Condition::PartlyCloudy if day => ["SS....", "SSCCC.", "SCCCCC", ".DDDDD"],
        Condition::PartlyCloudy => ["SS....", "S.CCC.", "SCCCCC", ".DDDDD"],
        Condition::Cloudy => ["..CC..", ".CCCC.", "CCCCCC", ".DDDD."],
        Condition::Fog => ["FFFFF.", ".FFFFF", "FFFFF.", ".FFFFF"],
        Condition::Drizzle => [".CCCC.", "CCCCCC", "R...R.", "..R..."],
        Condition::Rain => [".CCCC.", "CCCCCC", "R.R.R.", ".R.R.R"],
        Condition::Sleet => [".CCCC.", "CCCCCC", "R.W.R.", ".W.R.W"],
        Condition::Snow => [".CCCC.", "CCCCCC", "W.W.W.", ".W.W.W"],
        Condition::Thunder => [".CCCC.", "CCCCCC", "..ZZ..", ".ZZ..."],
    }
}

fn paint(key: u8, style: IconStyle, c: &Resolved) -> Option<Rgb> {
    let mix = |a: Rgb, b: Rgb, t: f64| color::gradient_at(&[a, b], t);
    Some(match (style, key) {
        (_, b'.') => return None,
        (IconStyle::Natural, b'S') => (0xff, 0xc5, 0x31),
        (IconStyle::Natural, b'C') => (0xdd, 0xe3, 0xea),
        (IconStyle::Natural, b'D') => (0x8f, 0x98, 0xa8),
        (IconStyle::Natural, b'R') => (0x48, 0x97, 0xd4),
        (IconStyle::Natural, b'W') => (0xff, 0xff, 0xff),
        (IconStyle::Natural, b'Z') => (0xff, 0xd2, 0x3f),
        (IconStyle::Natural, b'F') => (0xa0, 0xa8, 0xb0),
        (IconStyle::Theme, b'S' | b'Z') => c.accent,
        (IconStyle::Theme, b'C' | b'W') => c.text,
        (IconStyle::Theme, b'D' | b'F') => mix(c.text, color::DIM, 0.5),
        (IconStyle::Theme, _) => c.border,
        (IconStyle::Natural, _) => c.text,
    })
}

/// An icon's pixels at `scale` (2 doubles, -2 is the half-size one), as colors.
fn pixels(
    c: Condition,
    day: bool,
    scale: i8,
    style: IconStyle,
    colors: &Resolved,
) -> (usize, usize, Vec<Option<Rgb>>) {
    let rows = art(c, day);
    let at = |x: usize, y: usize| rows[y].as_bytes()[x];
    match scale {
        s if s > 0 => {
            let s = s as usize;
            let (w, h) = (W * s, H * s);
            let px = (0..w * h)
                .map(|i| paint(at(i % w / s, i / w / s), style, colors))
                .collect();
            (w, h, px)
        }
        _ => {
            let rows = mini(c, day);
            let (w, h) = (W / 2, H / 2);
            let px = (0..w * h)
                .map(|i| paint(rows[i / w].as_bytes()[i % w], style, colors))
                .collect();
            (w, h, px)
        }
    }
}

/// Size in cells at `scale`.
pub fn size(scale: i8) -> (u16, u16) {
    match scale {
        s if s > 0 => ((W * s as usize) as u16, (H * s as usize / 2) as u16),
        _ => ((W / 2) as u16, (H / 4) as u16),
    }
}

/// A shape's part in the pixel art's letters, which `paint` has colors for.
fn key(p: Part) -> u8 {
    match p {
        Part::Light => b'S',
        Part::Cloud => b'C',
        Part::Rain => b'R',
        Part::Snow => b'W',
        Part::Fog => b'F',
    }
}

/// The icon's LED dots at `scale`: columns, rows, and each one's color and brightness.
/// The forecast's use the pixel art, which is drawn for so few dots.
#[allow(clippy::type_complexity)]
fn leds(
    c: Condition,
    day: bool,
    scale: i8,
    style: IconStyle,
    colors: &Resolved,
) -> (usize, usize, Vec<Option<(Rgb, f32)>>) {
    if scale < 0 {
        let rows = art(c, day);
        let dots = (0..W * H).map(|i| {
            let k = rows[i / W].as_bytes()[i % W];
            // The underside is a dimmer cloud, not another color.
            let (k, light) = if k == b'D' { (b'C', 0.45) } else { (k, 1.0) };
            paint(k, style, colors).map(|p| (p, light))
        });
        return (W, H, dots.collect());
    }
    let s = scale as usize;
    let (w, h) = (sky::W * s, sky::H * s);
    let dots = (0..w * h).map(|i| {
        let at = |n: usize| (n as f32 + 0.5) / s as f32;
        let (part, light) = sky::at(c, day, at(i % w), at(i / w))?;
        paint(key(part), style, colors).map(|p| (p, light))
    });
    (w, h, dots.collect())
}

/// The icon as LED dots, `w`×`h` RGBA.
pub fn picture(
    c: Condition,
    day: bool,
    scale: i8,
    style: IconStyle,
    colors: &Resolved,
    (w, h): (usize, usize),
) -> Vec<u8> {
    let (cols, rows, dots) = leds(c, day, scale, style, colors);
    dot_matrix_shaded(cols, rows, &dots, w, h, 0.8)
}

/// The icon in braille dots, the same size in cells as `pixels` at `scale`: one per LED,
/// with every other one left out where the shape is dim.
fn dots(c: Condition, day: bool, scale: i8, style: IconStyle, colors: &Resolved) -> Dots {
    let (w, h, leds) = leds(c, day, scale, style, colors);
    Dots::from_fn(w, h, |x, y| {
        let (color, light) = leds[y * w + x]?;
        (light >= 0.6 || (x + y) % 2 == 0).then_some(color)
    })
}

/// Draws the icon in text with its top-left at `area`'s; clipped to `area`.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    buf: &mut Buffer,
    area: Rect,
    c: Condition,
    day: bool,
    scale: i8,
    style: IconStyle,
    fill: IconFill,
    colors: &Resolved,
) {
    if fill != IconFill::Solid {
        dots(c, day, scale, style, colors).draw(buf, area);
        return;
    }
    let (w, h, px) = pixels(c, day, scale, style, colors);
    for row in 0..(h / 2).min(area.height as usize) {
        for x in 0..w.min(area.width as usize) {
            let top = px[2 * row * w + x];
            let bottom = px[(2 * row + 1) * w + x];
            let Some(cell) = buf.cell_mut((area.x + x as u16, area.y + row as u16)) else {
                continue;
            };
            match (top, bottom) {
                (Some(t), Some(b)) if t == b => {
                    cell.set_char('█').set_fg(color::color(t));
                }
                (Some(t), Some(b)) => {
                    cell.set_char('▀')
                        .set_fg(color::color(t))
                        .set_bg(color::color(b));
                }
                (Some(t), None) => {
                    cell.set_char('▀').set_fg(color::color(t));
                }
                (None, Some(b)) => {
                    cell.set_char('▄').set_fg(color::color(b));
                }
                (None, None) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_twelve_by_eight() {
        use Condition::*;
        for c in [
            Clear,
            PartlyCloudy,
            Cloudy,
            Fog,
            Drizzle,
            Rain,
            Sleet,
            Snow,
            Thunder,
        ] {
            for day in [true, false] {
                let a = art(c, day);
                assert_eq!(a.len(), H, "{c:?}");
                assert!(a.iter().all(|r| r.len() == W), "{c:?}");
                assert!(mini(c, day).iter().all(|r| r.len() == W / 2), "{c:?}");
            }
        }
    }

    #[test]
    fn sizes() {
        assert_eq!(size(1), (12, 4));
        assert_eq!(size(2), (24, 8));
        assert_eq!(size(-2), (6, 2));
        let colors = rammi::colors::Colors::default().resolve();
        let (w, h, px) = pixels(Condition::Rain, true, -2, IconStyle::Theme, &colors);
        assert_eq!((w, h), (6, 4));
        assert!(px.iter().any(Option::is_some));
    }

    #[test]
    fn dots_keep_the_size_in_cells() {
        let colors = rammi::colors::Colors::default().resolve();
        for scale in [1, 2, -2] {
            let d = dots(Condition::Rain, true, scale, IconStyle::Theme, &colors);
            assert_eq!(d.cells(), size(scale), "scale {scale}");
        }
    }
}

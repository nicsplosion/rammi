//! How a grid of colors is drawn: the look (round LED dots, plain pixels, or braille dots
//! and half blocks where pictures don't work), its palette, and the settings rows for
//! both (Look, Palette, Resolution, Dot size, Pixel size). First written for rammi3d's
//! gallery; kvik draws photos the same way.
//!
//! The steps: `Settings::screen` says how big a grid to fill for an area of the screen
//! (and how big a picture to send), the app fills it (a render, a shrunk photo), the
//! palette recolors it (`Palette::paint`), and `Settings::rgba` turns it into the
//! picture. `draw_text` draws the text looks into a Ratatui buffer instead.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use serde::{Deserialize, Serialize};

use crate::color::{self, Rgb};
use crate::colors::Resolved;
use crate::dots::Dots;
use crate::list::{Kind, Row};

/// Picture px per LED dot sent to kitty before it stretches the picture over the cells:
/// enough for round dots, small enough to send ten times a second.
pub const DOT_PX: usize = 6;

/// The Resolution row's steps: LED dots across the area.
pub const DOTS_ACROSS: [u16; 8] = [32, 48, 64, 96, 128, 160, 192, 256];
/// The same with finer steps on top, for an app whose pictures have the detail for them
/// (`Settings::change_dots`). The picture sent is never wider than the area's own pixels,
/// so past one dot per few pixels the dots only get smaller.
pub const DOTS_ACROSS_FINE: [u16; 11] = [32, 48, 64, 96, 128, 160, 192, 256, 320, 384, 512];
/// The Dot size row's steps: a dot's diameter as a percentage of the spacing; `AUTO_DOT`
/// first.
pub const DOT_SIZES: [u8; 8] = [AUTO_DOT, 48, 50, 56, 65, 72, 78, 90];
/// The `dot_size` that follows the spacing on screen (`auto_fill`).
pub const AUTO_DOT: u8 = 0;

/// The share of its spacing an `AUTO_DOT` dot fills where dots are `pitch` screen px
/// apart: half where they're well apart, more as they close up, so a dot stays about two
/// px across and a dense picture doesn't thin out.
pub fn auto_fill(pitch: f32) -> f32 {
    if pitch <= 0.0 {
        return 0.5;
    }
    (2.0 / pitch).clamp(0.5, 0.9)
}
/// The Pixel size row's steps: screen px per grid pixel.
pub const PIXEL_SIZES: [u8; 4] = [1, 2, 3, 4];

/// How a grid is drawn. `Leds` and `Pixels` are pictures (kitty graphics); where pictures
/// don't work they become `Dots` and `Blocks` (`in_text`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    /// Spaced round dots, each its own color, like omr's album art.
    #[default]
    Leds,
    /// Square pixels with hard edges.
    Pixels,
    /// Braille dots, dithered by brightness (`Dots::picture`).
    Dots,
    /// Half blocks, two full-color pixels per cell.
    Blocks,
}

impl Look {
    pub const ALL: [Look; 4] = [Look::Leds, Look::Pixels, Look::Dots, Look::Blocks];
    /// The picture looks, for an app that only draws where pictures work.
    pub const PICTURES: [Look; 2] = [Look::Leds, Look::Pixels];

    pub fn is_picture(self) -> bool {
        matches!(self, Look::Leds | Look::Pixels)
    }

    /// The text look standing in where pictures don't work.
    pub fn in_text(self) -> Look {
        match self {
            Look::Leds => Look::Dots,
            Look::Pixels => Look::Blocks,
            l => l,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Look::Leds => "leds",
            Look::Pixels => "pixels",
            Look::Dots => "dots",
            Look::Blocks => "blocks",
        }
    }
}

/// The colors a grid is drawn in. Each but `Original` is five stops, dark to bright: a 3D
/// model puts its values on them, and `paint` maps a picture's brightness onto them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Palette {
    /// An amber monochrome screen.
    #[default]
    Amber,
    /// Green phosphor.
    Phosphor,
    /// Greys.
    Mono,
    /// Violet lows, hot middle, yellow highs.
    Infrared,
    /// The widget's gradient (Colors): its bottom dimmed, then up to its top.
    Theme,
    /// A picture's own colors, left as they are.
    Original,
}

impl Palette {
    /// The palettes with stops, for things colored by value (rammi3d's models).
    pub const RAMPS: [Palette; 5] = [
        Palette::Amber,
        Palette::Phosphor,
        Palette::Mono,
        Palette::Infrared,
        Palette::Theme,
    ];
    /// Every palette, `Original` first, for pictures.
    pub const ALL: [Palette; 6] = [
        Palette::Original,
        Palette::Amber,
        Palette::Phosphor,
        Palette::Mono,
        Palette::Infrared,
        Palette::Theme,
    ];

    /// The five stops, dark to bright; `c` gives `Theme` its gradient. `Original` has none
    /// of its own and gives `Mono`'s, for anything that needs stops anyway.
    pub fn stops(self, c: &Resolved) -> Vec<Rgb> {
        match self {
            Palette::Amber => vec![
                (108, 50, 8),
                (150, 72, 12),
                (255, 158, 28),
                (255, 190, 80),
                (255, 232, 176),
            ],
            Palette::Phosphor => vec![
                (16, 84, 34),
                (30, 128, 54),
                (96, 255, 124),
                (150, 255, 172),
                (222, 255, 228),
            ],
            Palette::Mono | Palette::Original => vec![
                (86, 86, 94),
                (130, 130, 138),
                (212, 212, 218),
                (232, 232, 238),
                (255, 255, 255),
            ],
            Palette::Infrared => vec![
                (68, 20, 114),
                (118, 34, 158),
                (255, 96, 44),
                (255, 160, 40),
                (255, 244, 150),
            ],
            Palette::Theme => {
                let (r, g, b) = c.gradient_at(0.0);
                let dim = |v: u8| (v as f32 * 0.5) as u8;
                vec![
                    (dim(r), dim(g), dim(b)),
                    c.gradient_at(0.0),
                    c.gradient_at(0.5),
                    c.gradient_at(0.75),
                    c.gradient_at(1.0),
                ]
            }
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Palette::Amber => "amber",
            Palette::Phosphor => "phosphor",
            Palette::Mono => "mono",
            Palette::Infrared => "infrared",
            Palette::Theme => "theme",
            Palette::Original => "original",
        }
    }

    /// Recolors a picture in place: each pixel's luminance picks its color along the
    /// stops (black the first, white the last). `Original` leaves it as it is; unlit
    /// (`None`) pixels stay unlit.
    pub fn paint(self, c: &Resolved, rgb: &mut [Option<Rgb>]) {
        if self == Palette::Original {
            return;
        }
        let stops = self.stops(c);
        let ramp: Vec<Rgb> = (0..256)
            .map(|l| color::gradient_at(&stops, l as f64 / 255.0))
            .collect();
        for p in rgb.iter_mut().flatten() {
            *p = ramp[luminance(*p) as usize];
        }
    }
}

/// Rec. 709 luminance of an sRGB color, 0-255 (on the encoded values, which is what a
/// brightness ramp wants).
pub fn luminance((r, g, b): Rgb) -> u8 {
    (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32)
        .round()
        .clamp(0.0, 255.0) as u8
}

/// The look and its sizes, as an app's config keeps them: put it in the app's config
/// struct with `#[serde(flatten)]` for the keys `look`, `palette`, `dots`, `dot_size` and
/// `pixel` at the top level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub look: Look,
    pub palette: Palette,
    /// Dots across the area in the `leds` look, shown as Resolution.
    pub dots: u16,
    /// A dot's diameter as a percentage of the spacing in the `leds` look; `AUTO_DOT` (0)
    /// follows the spacing on screen.
    pub dot_size: u8,
    /// Screen px per grid pixel in the `pixels` look: 1 is sharpest, more is softer and
    /// cheaper.
    pub pixel: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            look: Look::default(),
            palette: Palette::default(),
            dots: 96,
            dot_size: 78,
            pixel: 2,
        }
    }
}

/// One of the look's settings rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Look,
    Palette,
    /// Dots across, in the `leds` look.
    Resolution,
    DotSize,
    PixelSize,
}

/// A grid to fill and the picture to make of it: `cols`×`rows` grid cells drawn as `w`×`h`
/// px of RGBA.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub cols: usize,
    pub rows: usize,
    pub w: usize,
    pub h: usize,
    /// The width in screen px the picture is shown over.
    pub shown: usize,
}

impl Layout {
    /// The grid drawn `width` px wide at full size (a file, not a picture kitty
    /// stretches): square cells, so the height follows the grid's shape.
    pub fn sized(cols: usize, rows: usize, width: usize) -> Layout {
        let (cols, rows) = (cols.max(1), rows.max(1));
        let w = width.max(1);
        let h = ((w * rows) as f64 / cols as f64).round().max(1.0) as usize;
        Layout {
            cols,
            rows,
            w,
            h,
            shown: w,
        }
    }
}

impl Settings {
    /// The rows to show, in order: Look and Palette, then the current look's sizes.
    pub fn steps(&self) -> Vec<Step> {
        let mut out = vec![Step::Look, Step::Palette];
        match self.look {
            Look::Leds => out.extend([Step::Resolution, Step::DotSize]),
            Look::Pixels => out.push(Step::PixelSize),
            _ => {}
        }
        out
    }

    pub fn row(&self, s: Step) -> Row {
        let (label, value) = match s {
            Step::Look => ("Look", self.look.name().to_string()),
            Step::Palette => ("Palette", self.palette.name().to_string()),
            Step::Resolution => ("Resolution", format!("{} across", self.dots)),
            Step::DotSize if self.dot_size == AUTO_DOT => ("Dot size", "auto".to_string()),
            Step::DotSize => ("Dot size", format!("{}%", self.dot_size)),
            Step::PixelSize => ("Pixel size", format!("{} px", self.pixel)),
        };
        Row {
            label: label.into(),
            indent: false,
            child: false,
            kind: Kind::Value(value),
        }
    }

    /// ◀ ▶ on the Resolution row for an app with steps of its own (`DOTS_ACROSS_FINE`).
    pub fn change_dots(&mut self, dir: i8, steps: &[u16]) {
        self.dots = cycle(steps, self.dots, dir);
    }

    /// ◀ ▶ on a row: steps through `looks` and `palettes` (the app's choices) or the sizes.
    pub fn change(&mut self, s: Step, dir: i8, looks: &[Look], palettes: &[Palette]) {
        match s {
            Step::Look => self.look = cycle(looks, self.look, dir),
            Step::Palette => self.palette = cycle(palettes, self.palette, dir),
            Step::Resolution => self.dots = cycle(&DOTS_ACROSS, self.dots, dir),
            Step::DotSize => self.dot_size = cycle(&DOT_SIZES, self.dot_size, dir),
            Step::PixelSize => self.pixel = cycle(&PIXEL_SIZES, self.pixel, dir),
        }
    }

    /// For `px` (w, h) screen px: the grid to fill and the picture to send for kitty to
    /// stretch over them. `leds`: `dots` across, the rows to match, at most `DOT_PX` picture
    /// px per dot; otherwise one grid pixel per `pixel` screen px, sent at grid size.
    pub fn screen(&self, (sw, sh): (usize, usize)) -> Layout {
        if self.look == Look::Leds {
            let n = self.dots.max(2) as usize;
            let w = sw.min(n * DOT_PX).max(2);
            let h = (w * sh / sw.max(1)).max(2);
            let rows = (n * h / w).max(1);
            return Layout {
                cols: n,
                rows,
                w,
                h,
                shown: sw,
            };
        }
        let scale = self.pixel.max(1) as usize;
        let (cols, rows) = ((sw / scale).max(2), (sh / scale).max(2));
        Layout {
            cols,
            rows,
            w: cols,
            h: rows,
            shown: sw,
        }
    }

    /// `screen` for an area standing in for the main view (the preview behind the
    /// settings): `leds` keep the main view's dot spacing, so a narrower area shows fewer
    /// dots across instead of smaller ones. `main_px`: the main view's size, if known.
    pub fn screen_beside(&self, px: (usize, usize), main_px: Option<(usize, usize)>) -> Layout {
        match main_px {
            Some((mw, _)) if self.look == Look::Leds && mw > 0 && mw != px.0 => {
                let dots = (self.dots as usize * px.0 / mw).clamp(2, u16::MAX as usize);
                Settings {
                    dots: dots as u16,
                    ..*self
                }
                .screen(px)
            }
            _ => self.screen(px),
        }
    }

    /// The picture of `rgb` (`l.cols`×`l.rows`, row-major, `None` unlit): `leds` as
    /// `dot_matrix` on a transparent canvas, the rest as hard-edged pixels (`scaled`).
    pub fn rgba(&self, l: &Layout, rgb: &[Option<Rgb>]) -> Vec<u8> {
        if self.look == Look::Leds {
            let fill = match self.dot_size {
                AUTO_DOT => auto_fill(l.shown as f32 / l.cols.max(1) as f32),
                d => d as f32 / 100.0,
            };
            return crate::image::dot_matrix(l.cols, l.rows, rgb, l.w, l.h, fill);
        }
        scaled(rgb, l.cols, l.rows, l.w, l.h)
    }
}

/// `rgb` (`cols`×`rows`) as `w`×`h` RGBA, each output px taking the grid cell it falls in
/// (hard edges); unlit cells are transparent.
pub fn scaled(rgb: &[Option<Rgb>], cols: usize, rows: usize, w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    if cols == 0 || rows == 0 {
        return out;
    }
    crate::par::rows(&mut out, w * 4, |first, band| {
        for (dy, line) in band.chunks_mut(w * 4).enumerate() {
            let gy = (first + dy) * rows / h;
            for (x, px) in line.chunks_mut(4).enumerate() {
                if let Some(Some((r, g, b))) = rgb.get(gy * cols + x * cols / w) {
                    px.copy_from_slice(&[*r, *g, *b, 255]);
                }
            }
        }
    });
    out
}

/// Puts an RGBA picture over a solid `bg` (alpha blended), leaving it opaque.
pub fn flatten_onto(rgba: &mut [u8], bg: Rgb) {
    let bg = [bg.0, bg.1, bg.2];
    for px in rgba.chunks_mut(4) {
        let a = px[3] as u32;
        for k in 0..3 {
            px[k] = ((px[k] as u32 * a + bg[k] as u32 * (255 - a) + 127) / 255) as u8;
        }
        px[3] = 255;
    }
}

/// The grid size the text look `look` draws over `area`: `Dots` 2×4 per cell (braille),
/// `Blocks` 1×2 (half blocks).
pub fn text_grid(look: Look, area: Rect) -> (usize, usize) {
    let (w, h) = (area.width as usize, area.height as usize);
    match look.in_text() {
        Look::Blocks => (w, 2 * h),
        _ => (2 * w, 4 * h),
    }
}

/// Draws `rgb` (sized by `text_grid`) into `area` in a text look: `Dots` dithered like
/// omr's album art (unlit pixels count as black), `Blocks` as half blocks (unlit halves
/// left empty). A picture look draws as its text stand-in.
pub fn draw_text(look: Look, rgb: &[Option<Rgb>], buf: &mut Buffer, area: Rect) {
    let (w, h) = text_grid(look, area);
    if look.in_text() == Look::Blocks {
        draw_blocks(rgb, buf, area);
        return;
    }
    let flat: Vec<Rgb> = (0..w * h)
        .map(|i| rgb.get(i).copied().flatten().unwrap_or((0, 0, 0)))
        .collect();
    Dots::picture(w, h, &flat).draw(buf, area);
}

/// Half blocks: `rgb` is `area.width` × `2 * area.height` pixels.
pub fn draw_blocks(rgb: &[Option<Rgb>], buf: &mut Buffer, area: Rect) {
    let w = area.width as usize;
    for row in 0..area.height as usize {
        for col in 0..w {
            let top = rgb.get(2 * row * w + col).copied().flatten();
            let bottom = rgb.get((2 * row + 1) * w + col).copied().flatten();
            let Some(cell) = buf.cell_mut((area.x + col as u16, area.y + row as u16)) else {
                continue;
            };
            match (top, bottom) {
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

fn cycle<T: Copy + PartialEq>(all: &[T], now: T, dir: i8) -> T {
    if all.is_empty() {
        return now;
    }
    let i = all.iter().position(|&v| v == now).unwrap_or(0) as isize;
    all[(i + dir.signum() as isize).rem_euclid(all.len() as isize) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colors::Colors;

    fn resolved() -> Resolved {
        Colors::default().resolve()
    }

    #[test]
    fn fine_steps_go_past_the_shared_ones_and_still_lay_out() {
        let mut s = Settings {
            dots: 256,
            ..Settings::default()
        };
        s.change_dots(1, &DOTS_ACROSS_FINE);
        assert_eq!(s.dots, 320);
        s.change_dots(-1, &DOTS_ACROSS_FINE);
        s.change_dots(-1, &DOTS_ACROSS_FINE);
        assert_eq!(s.dots, 192);
        s.look = Look::Leds;
        s.dots = 512;
        let l = s.screen((600, 400));
        assert_eq!(l.cols, 512);
        assert!(l.w <= 600, "never wider than the area's pixels");
        let rgb = vec![Some((255, 0, 0)); l.cols * l.rows];
        assert_eq!(s.rgba(&l, &rgb).len(), l.w * l.h * 4);
    }

    #[test]
    fn original_keeps_the_pictures_colors() {
        let mut rgb = vec![Some((200, 10, 30)), None, Some((0, 0, 0))];
        let before = rgb.clone();
        Palette::Original.paint(&resolved(), &mut rgb);
        assert_eq!(rgb, before);
    }

    #[test]
    fn ramps_put_black_on_the_first_stop_and_white_on_the_last() {
        let c = resolved();
        for p in Palette::RAMPS {
            let stops = p.stops(&c);
            let mut rgb = vec![Some((0, 0, 0)), Some((255, 255, 255)), None];
            p.paint(&c, &mut rgb);
            assert_eq!(rgb[0], Some(stops[0]), "{p:?}");
            assert_eq!(rgb[1], Some(stops[4]), "{p:?}");
            assert_eq!(rgb[2], None, "unlit stays unlit");
        }
    }

    #[test]
    fn ramps_follow_luminance_not_hue() {
        let c = resolved();
        // Pure green is far brighter than pure blue.
        let mut rgb = vec![Some((0, 255, 0)), Some((0, 0, 255))];
        Palette::Amber.paint(&c, &mut rgb);
        let (g, b) = (rgb[0].unwrap(), rgb[1].unwrap());
        assert!(g.0 > b.0 && g.1 > b.1, "{g:?} brighter than {b:?}");
        assert_eq!(luminance((0, 255, 0)), 182);
        assert_eq!(luminance((255, 255, 255)), 255);
    }

    #[test]
    fn theme_uses_the_widgets_gradient() {
        let c = Colors {
            gradient: vec!["#ff0000".into(), "#00ff00".into(), "#0000ff".into()],
            ..Colors::default()
        }
        .resolve();
        let stops = Palette::Theme.stops(&c);
        assert_eq!(stops[1], (255, 0, 0));
        assert_eq!(stops[4], (0, 0, 255));
        assert_eq!(stops[0], (127, 0, 0), "the bottom dimmed");
        let mut rgb = vec![Some((255, 255, 255))];
        Palette::Theme.paint(&c, &mut rgb);
        assert_eq!(rgb[0], Some((0, 0, 255)));
    }

    #[test]
    fn rows_follow_the_look() {
        let mut s = Settings::default();
        assert_eq!(
            s.steps(),
            [Step::Look, Step::Palette, Step::Resolution, Step::DotSize]
        );
        assert_eq!(s.row(Step::Resolution).label, "Resolution");
        assert_eq!(
            s.row(Step::Resolution).kind,
            Kind::Value("96 across".into())
        );
        assert_eq!(s.row(Step::DotSize).kind, Kind::Value("78%".into()));
        s.change(Step::Look, 1, &Look::ALL, &Palette::RAMPS);
        assert_eq!(s.look, Look::Pixels);
        assert_eq!(s.steps(), [Step::Look, Step::Palette, Step::PixelSize]);
        assert_eq!(s.row(Step::PixelSize).kind, Kind::Value("2 px".into()));
        s.change(Step::Look, 1, &Look::PICTURES, &Palette::ALL);
        assert_eq!(s.look, Look::Leds, "round the app's own choices");
        s.change(Step::Palette, -1, &Look::ALL, &Palette::ALL);
        assert_eq!(s.palette, Palette::Original);
        s.change(Step::Resolution, 1, &Look::ALL, &Palette::ALL);
        assert_eq!(s.dots, 128);
    }

    #[test]
    fn settings_sit_flat_in_an_apps_config() {
        #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        struct App {
            name: String,
            #[serde(flatten)]
            look: Settings,
            other: u8,
        }
        let a: App =
            toml::from_str("name = \"x\"\nlook = \"pixels\"\ndots = 48\nother = 3\n").unwrap();
        assert_eq!(a.look.look, Look::Pixels);
        assert_eq!(a.look.dots, 48);
        assert_eq!(a.look.dot_size, 78, "missing keys get the defaults");
        assert_eq!(a.other, 3);
        let text = toml::to_string(&a).unwrap();
        assert!(text.contains("\ndots = 48\n"), "{text}");
        assert_eq!(toml::from_str::<App>(&text).unwrap(), a);
    }

    #[test]
    fn leds_are_sent_small_and_pixels_at_grid_size() {
        let s = Settings {
            dots: 48,
            ..Settings::default()
        };
        assert_eq!(
            s.screen((300, 300)),
            Layout {
                cols: 48,
                rows: 48,
                w: 288,
                h: 288,
                shown: 300
            }
        );
        assert_eq!(s.screen((100, 50)).w, 100, "never bigger than the screen");
        let p = Settings {
            look: Look::Pixels,
            pixel: 3,
            ..Settings::default()
        };
        assert_eq!(
            p.screen((300, 150)),
            Layout {
                cols: 100,
                rows: 50,
                w: 100,
                h: 50,
                shown: 300
            }
        );
    }

    #[test]
    fn an_auto_dot_fills_more_of_a_tighter_spacing() {
        assert_eq!(auto_fill(10.0), 0.5);
        assert!((auto_fill(3.0) - 2.0 / 3.0).abs() < 1e-6);
        assert_eq!(auto_fill(1.5), 0.9);
        let auto = Settings {
            dot_size: AUTO_DOT,
            dots: 4,
            ..Settings::default()
        };
        assert_eq!(auto.row(Step::DotSize).kind, Kind::Value("auto".into()));
        // The same grid shown over fewer screen px gets fuller dots.
        let rgb = vec![Some((255, 255, 255)); 16];
        let lit = |shown: usize| {
            let l = Layout {
                shown,
                ..Layout::sized(4, 4, 24)
            };
            (auto.rgba(&l, &rgb).chunks(4))
                .filter(|p| p[3] > 127)
                .count()
        };
        assert!(lit(10) > lit(40));
    }

    #[test]
    fn a_file_layout_keeps_the_grids_shape() {
        assert_eq!(
            Layout::sized(96, 54, 1920),
            Layout {
                cols: 96,
                rows: 54,
                w: 1920,
                h: 1080,
                shown: 1920
            }
        );
    }

    #[test]
    fn pixels_scale_with_hard_edges() {
        let rgb = vec![Some((10, 20, 30)), None, None, Some((1, 2, 3))];
        let out = scaled(&rgb, 2, 2, 4, 4);
        let at = |x: usize, y: usize| &out[4 * (y * 4 + x)..4 * (y * 4 + x) + 4];
        assert_eq!(at(1, 1), [10, 20, 30, 255]);
        assert_eq!(at(2, 0), [0, 0, 0, 0], "unlit is transparent");
        assert_eq!(at(3, 3), [1, 2, 3, 255]);
        let p = Settings {
            look: Look::Pixels,
            ..Settings::default()
        };
        let l = Layout::sized(2, 2, 4);
        assert_eq!(p.rgba(&l, &rgb), out);
    }

    #[test]
    fn flattening_blends_onto_the_background() {
        let mut px = vec![255, 0, 0, 255, 0, 0, 0, 0, 255, 255, 255, 128];
        flatten_onto(&mut px, (0, 0, 0));
        assert_eq!(px, [255, 0, 0, 255, 0, 0, 0, 255, 128, 128, 128, 255]);
    }

    #[test]
    fn text_looks_fill_their_cells() {
        let area = Rect::new(0, 0, 4, 2);
        assert_eq!(text_grid(Look::Leds, area), (8, 8));
        assert_eq!(text_grid(Look::Blocks, area), (4, 4));
        let mut buf = Buffer::empty(area);
        let rgb = vec![Some((255, 255, 255)); 16];
        draw_text(Look::Pixels, &rgb, &mut buf, area);
        assert_eq!(buf[(0, 0)].symbol(), "▀");
        let mut buf = Buffer::empty(area);
        draw_text(Look::Dots, &vec![Some((255, 255, 255)); 64], &mut buf, area);
        assert_eq!(buf[(3, 1)].symbol(), "⣿");
    }
    #[test]
    fn the_preview_keeps_the_main_views_dot_spacing() {
        let s = Settings {
            look: Look::Leds,
            dots: 96,
            ..Settings::default()
        };
        let main = (960, 600);
        assert_eq!(s.screen_beside(main, Some(main)).cols, 96);
        assert_eq!(
            s.screen_beside((480, 300), Some(main)).cols,
            48,
            "half as wide"
        );
        assert_eq!(
            s.screen_beside((480, 300), None).cols,
            96,
            "main view unknown"
        );
        assert_eq!(s.screen_beside((4, 4), Some(main)).cols, 2, "at least 2");
        let pixels = Settings {
            look: Look::Pixels,
            ..s
        };
        assert_eq!(
            pixels.screen_beside((480, 300), Some(main)),
            pixels.screen((480, 300)),
            "pixels keep their size anyway"
        );
    }
}

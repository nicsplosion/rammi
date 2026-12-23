//! 3D views of a load per lane (each core, for the cpu box), drawn with rammi3d: the shapes
//! and presets tuned in the cpuplane prototype (its SPEC.md).
//!
//! A shape is built as a triangle soup from the latest loads and the samples kept
//! (`shapes`), placed by its preset's camera (`camera`), rendered to a colour grid and
//! drawn in one of rammi's looks: LEDs or pixels as a kitty picture, braille or half blocks
//! as text where pictures don't work. Each shape's camera, form and effects come from its
//! preset; the box's settings choose the shape, the look and the brightness.

pub mod camera;
pub mod data;
pub mod geom;
pub mod shapes;

use std::time::{Duration, Instant};

use rammi::color::Rgb;
use rammi::colors::{Resolved, cycle};
use rammi::image::Swap;
use rammi::list::Row;
use rammi::look::{self, Look};
use rammi::shell::Cx;
use rammi3d::render::{self, Mode};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use serde::{Deserialize, Serialize};

use camera::Cam;
use data::{FALL, Lanes, Peaks, Snaps};
use geom::BarLook;
pub use shapes::{Floor, Shape};
use shapes::{Params, Scene};

/// Frames while a 3D view shows: it eases between samples, fades the newest row in and
/// turns the spinning shapes.
pub const FRAME: Duration = Duration::from_millis(40);
/// Samples kept: the deepest preset shows 60 rows; the rest are spare.
const KEEP: usize = 81;
/// Brightness at 100 %: 3× the renderer's own (what was 300 % in the prototype looked
/// right on every shape).
const GAIN: f32 = 3.0;
/// How much of a full-load peak a shape framed on its width is stretched to show when its
/// box is taller than it: all cores at full load is rare, and room for it left the top
/// of the box empty.
const RISE: f32 = 0.7;
/// Floor brightness under bars, so they stand out from it.
const FLOOR: f32 = 0.35;
/// Brightness, % of the preset gain.
pub const BRIGHTNESS: [u16; 7] = [60, 80, 100, 120, 150, 200, 250];
/// Contrast, %: 100 leaves the shading as rendered; more darkens the dim parts.
pub const CONTRAST: [u16; 5] = [100, 125, 150, 175, 200];

/// One shape's camera, form and look, as tuned in the prototype.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub look: Look,
    /// Dots across the box in the `leds` look (Resolution).
    pub dots: u16,
    /// A dot's diameter, % of the spacing (`leds`).
    pub dot_size: u8,
    /// Screen px per rendered pixel (`pixels`).
    pub pixel: u8,
    /// Degrees from edge-on (0) to straight down (90).
    pub tilt: i16,
    /// Degrees around the vertical.
    pub turn: i16,
    /// Full-load height, % of the model's width.
    pub height: u8,
    /// Steps between neighbouring cores, 1 = flat facets (plane).
    pub smooth: u8,
    /// %.
    pub zoom: u16,
    /// A bar's footprint, % of its cell.
    pub bar: u8,
    /// Far things smaller; off is orthographic.
    pub perspective: bool,
    /// History rows shown.
    pub rows: u8,
    /// Degrees the model is tipped about its width, front down.
    pub slope: i16,
    /// Perspective field of view, degrees.
    pub fov: u8,
    /// Model width, % of its depth.
    pub width: u16,
    /// How long the newest row takes to blend in, % of the sample interval (0 = snaps).
    pub fade: u8,
    /// Brightness lost toward the back, %.
    pub far_fade: u8,
    /// Peak caps over the bars.
    pub caps: bool,
    /// Bars stacked from this many segments (0 = solid).
    pub segments: u8,
    /// Unlit segments' brightness, % (0 = not drawn).
    pub ghost: u8,
    /// Reflection brightness on a glossy floor, % (0 = plain floor).
    pub mirror: u8,
    /// Fan opening, degrees.
    pub spread: u8,
    /// Degrees per second (carousel, tunnel).
    pub spin: i16,
    /// How far full load pushes the tunnel wall in, % of its radius.
    pub depth: u8,
    /// Frame on the width (the front spans the box, tall peaks may be cut at the top)
    /// instead of fitting the whole model.
    pub fit_width: bool,
    /// Brightness, % (×`GAIN`).
    pub brightness: u16,
    /// Contrast, %: the exponent of the brightness curve.
    pub contrast: u16,
    /// Under the shapes that stand on a floor.
    pub floor: Floor,
}

impl Style {
    pub fn preset(shape: Shape) -> Style {
        // cpu-plane: tuned (LEDs, 160 dots across, tilt 42°,
        // turn 50°, height 50 %, no smoothing).
        let plane = Style {
            look: Look::Leds,
            dots: 160,
            dot_size: look::AUTO_DOT,
            pixel: 2,
            tilt: 42,
            turn: 50,
            height: 50,
            smooth: 1,
            zoom: 100,
            bar: 60,
            perspective: false,
            rows: 24,
            slope: 0,
            fov: 60,
            width: 100,
            fade: 0,
            far_fade: 0,
            caps: false,
            segments: 0,
            ghost: 22,
            mirror: 0,
            spread: 70,
            spin: 0,
            depth: 55,
            fit_width: false,
            brightness: 100,
            contrast: 150,
            floor: Floor::Solid,
        };
        // cpu-3d-bars and cpu-3d-mesh share one camera, tuned: low,
        // straight on, steep slope, narrow FOV, widened and zoomed to fill the box.
        // Fade-in 40 % of the interval: a frame or two at 0.1-0.2 s.
        // Framed on the width (at zoom 140 the outer bars' bases were
        // cut off): the front row spans the box with its bottom on the bottom edge;
        // 106 % cancels rammi3d's 3 % margin each side.
        let receding = Style {
            tilt: 16,
            turn: 0,
            zoom: 106,
            fit_width: true,
            bar: 70,
            perspective: true,
            rows: 32,
            slope: 30,
            fov: 20,
            width: 160,
            fade: 40,
            ..plane.clone()
        };
        match shape {
            // Stretched 140 % across the screen to fill a wide box.
            Shape::Plane => Style {
                width: 140,
                ..plane
            },
            Shape::Bars => Style {
                turn: 30,
                width: 140,
                ..plane
            },
            Shape::History => receding.clone(),
            // The same camera as cpu-3d-bars, so the two compare at a glance.
            Shape::Stack => receding.clone(),
            // A mirror floor.
            Shape::Surface => Style {
                mirror: 30,
                ..receding.clone()
            },
            Shape::Fan => Style {
                fit_width: false,
                tilt: 34,
                slope: 0,
                zoom: 110,
                fov: 30,
                width: 100,
                rows: 20,
                bar: 80,
                spread: 80,
                far_fade: 45,
                caps: true,
                ..receding
            },
            // Zoomed past the near ring, so it reads as flying inside the tube.
            Shape::Tunnel => Style {
                fit_width: false,
                tilt: 0,
                turn: 0,
                slope: 0,
                zoom: 175,
                // Bigger dots read better on the tube's wall.
                dot_size: 72,
                fov: 70,
                width: 100,
                rows: 32,
                far_fade: 75,
                spin: 8,
                ..receding
            },
            // Framed on its ring; tilt 22° and 130 % wide fill a wide box and still show
            // the ring's inside.
            Shape::Carousel => Style {
                tilt: 22,
                turn: 0,
                perspective: true,
                fov: 35,
                width: 130,
                zoom: 100,
                bar: 70,
                height: 22,
                spin: 18,
                caps: true,
                segments: 8,
                mirror: 30,
                ..plane
            },
            // From the side, so each trace's rise and fall shows; no floor (a grid and corner
            // marks were tried).
            Shape::Ribbons => Style {
                floor: Floor::Off,
                fit_width: false,
                tilt: 24,
                turn: 35,
                slope: 0,
                zoom: 110,
                fov: 30,
                width: 140,
                far_fade: 75,
                ..receding
            },
        }
    }

    fn peak(&self) -> f32 {
        self.height as f32 / 100.0 * 2.0
    }

    fn cam(&self) -> Cam {
        Cam {
            yaw: (self.turn as f32).to_radians(),
            pitch: (self.tilt as f32).to_radians(),
            zoom: self.zoom as f32 / 100.0,
            perspective: self.perspective,
            fov: self.fov as f32,
            width: self.width as f32 / 100.0,
            slope: (self.slope as f32).to_radians(),
            fit_width: self.fit_width,
        }
    }

    fn params(&self, interval: Duration) -> Params {
        Params {
            bar: BarLook {
                peak: self.peak(),
                segments: self.segments,
                ghost: self.ghost as f32 / 100.0,
            },
            caps: self.caps,
            cap_fall: FALL * interval.as_secs_f32(),
            smooth: self.smooth as usize,
            fill: self.bar as f32 / 100.0,
            rows: self.rows as usize,
            far_fade: self.far_fade as f32 / 100.0,
            floor_look: self.floor,
            floor: FLOOR,
            mirror: self.mirror as f32 / 100.0,
            spread: (self.spread as f32).to_radians(),
            spin: (self.spin as f32).to_radians(),
            depth: self.depth as f32 / 100.0,
        }
    }
}

/// What a box saves for its 3D view: the shape, and the look over the shape's preset (a
/// key left out follows the preset; choosing another shape goes back to its preset).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub shape: Shape,
    pub look: Option<Look>,
    pub dots: Option<u16>,
    pub dot_size: Option<u8>,
    pub pixel: Option<u8>,
    pub brightness: Option<u16>,
    pub contrast: Option<u16>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            // The favourite of the prototype's shapes.
            shape: Shape::Surface,
            look: None,
            dots: None,
            dot_size: None,
            pixel: None,
            brightness: None,
            contrast: None,
        }
    }
}

/// The 3D view's settings rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Shape,
    Look,
    Resolution,
    DotSize,
    PixelSize,
    Brightness,
    Contrast,
}

impl Settings {
    /// The shape's preset with this box's choices over it.
    pub fn style(&self) -> Style {
        let p = Style::preset(self.shape);
        Style {
            look: self.look.unwrap_or(p.look),
            dots: self.dots.unwrap_or(p.dots),
            dot_size: self.dot_size.unwrap_or(p.dot_size),
            pixel: self.pixel.unwrap_or(p.pixel),
            brightness: self.brightness.unwrap_or(p.brightness),
            contrast: self.contrast.unwrap_or(p.contrast),
            ..p
        }
    }

    fn look_settings(&self) -> look::Settings {
        let st = self.style();
        look::Settings {
            look: st.look,
            dots: st.dots,
            dot_size: st.dot_size,
            pixel: st.pixel,
            ..look::Settings::default()
        }
    }

    pub fn steps(&self) -> Vec<Step> {
        let mut out = vec![Step::Shape, Step::Look];
        match self.style().look {
            Look::Leds => out.extend([Step::Resolution, Step::DotSize]),
            Look::Pixels => out.push(Step::PixelSize),
            _ => {}
        }
        out.extend([Step::Brightness, Step::Contrast]);
        out
    }

    pub fn row(&self, s: Step) -> Row {
        let st = self.style();
        match s {
            Step::Shape => crate::common::row("Shape", self.shape.name()),
            Step::Brightness => crate::common::row("Brightness", format!("{}%", st.brightness)),
            Step::Contrast => crate::common::row("Contrast", format!("{}%", st.contrast)),
            Step::Look => self.look_settings().row(look::Step::Look),
            Step::Resolution => self.look_settings().row(look::Step::Resolution).child(),
            Step::DotSize => self.look_settings().row(look::Step::DotSize).child(),
            Step::PixelSize => self.look_settings().row(look::Step::PixelSize).child(),
        }
    }

    pub fn change(&mut self, s: Step, dir: i8) {
        let st = self.style();
        match s {
            Step::Shape => {
                *self = Settings {
                    shape: cycle(&Shape::ALL, self.shape, dir),
                    ..Settings::default()
                }
            }
            Step::Look => self.look = Some(cycle(&Look::ALL, st.look, dir)),
            Step::Resolution => self.dots = Some(cycle(&look::DOTS_ACROSS, st.dots, dir)),
            Step::DotSize => self.dot_size = Some(cycle(&look::DOT_SIZES, st.dot_size, dir)),
            Step::PixelSize => self.pixel = Some(cycle(&look::PIXEL_SIZES, st.pixel, dir)),
            Step::Brightness => self.brightness = Some(cycle(&BRIGHTNESS, st.brightness, dir)),
            Step::Contrast => self.contrast = Some(cycle(&CONTRAST, st.contrast, dir)),
        }
    }
}

/// `p` at `gain`, then darkened by its own brightness to the power `curve` (0: as it
/// is), which keeps the hue and the brightest parts and deepens the dim ones.
fn lit(p: Rgb, gain: f32, curve: f32) -> Rgb {
    let lift = |v: u8| (v as f32 * gain).min(255.0);
    let (r, g, b) = (lift(p.0), lift(p.1), lift(p.2));
    let top = r.max(g).max(b) / 255.0;
    let f = if curve > 0.0 { top.powf(curve) } else { 1.0 };
    ((r * f) as u8, (g * f) as u8, (b * f) as u8)
}

/// A 3D view's running state: the loads and samples it draws, the animation clock and its
/// kitty picture.
pub struct View3d {
    lanes: Lanes,
    snaps: Snaps,
    /// The history by kind of load: user, system, iowait.
    parts: [Snaps; 3],
    peaks: Peaks,
    time: f32,
    /// How far into the sample interval: the receding shapes move a row back over it.
    frac: f32,
    last: Instant,
    sampled: Instant,
    next_frame: Instant,
    /// Where `draw` put the picture this frame, and its dots across.
    picture_area: Option<(Rect, u16)>,
    picture: Swap,
    /// The box's own area's width, cells: the settings' preview is narrower, and keeps
    /// the box's dot spacing rather than squeezing Resolution's dots into less room.
    main_width: u16,
}

impl View3d {
    /// `ids`: the kitty image ids to swap between (each process its own pair).
    pub fn new(ids: [u32; 2], now: Instant) -> View3d {
        View3d {
            lanes: Lanes::default(),
            snaps: Snaps::new(),
            parts: [Snaps::new(), Snaps::new(), Snaps::new()],
            peaks: Peaks::default(),
            time: 0.0,
            frac: 0.0,
            last: now,
            sampled: now,
            next_frame: now,
            picture_area: None,
            picture: Swap::new(ids[0], ids[1]),
            main_width: 0,
        }
    }

    /// A new sample: a load per lane (0-1), and per lane its user, system and iowait shares.
    pub fn push(&mut self, loads: &[f64], parts: &[[f64; 3]], now: Instant) {
        let loads: Vec<f32> = loads.iter().map(|&v| v as f32).collect();
        self.snaps.push(loads.clone(), KEEP);
        self.lanes.set(loads);
        if !parts.is_empty() {
            for (i, part) in self.parts.iter_mut().enumerate() {
                part.push(parts.iter().map(|p| p[i] as f32).collect(), KEEP);
            }
        }
        self.sampled = now;
    }

    /// The next frame.
    pub fn wake(&self) -> Instant {
        self.next_frame
    }

    /// Moves the animation on to `now`.
    pub fn frame(&mut self, now: Instant, interval: Duration) {
        let dt = now.duration_since(self.last).as_secs_f32().min(0.25);
        self.last = now;
        self.time += dt;
        self.lanes.ease(dt);
        self.peaks.update(&self.lanes.shown, dt);
        let iv = interval.as_secs_f32().max(0.001);
        self.frac = (now.duration_since(self.sampled).as_secs_f32() / iv).clamp(0.0, 1.0);
        while self.next_frame <= now {
            self.next_frame += FRAME;
        }
    }

    /// The shaded colour grid, `w`×`h`.
    fn image(
        &self,
        set: &Settings,
        interval: Duration,
        c: &Resolved,
        mode: Mode,
        w: usize,
        h: usize,
    ) -> Vec<Option<Rgb>> {
        let st = set.style();
        let p = st.params(interval);
        let ease = match st.fade {
            0 => 1.0,
            f => (self.frac / (f as f32 / 100.0)).clamp(0.0, 1.0),
        };
        let scene = Scene {
            loads: &self.lanes.shown,
            peaks: &self.peaks.v,
            snaps: &self.snaps,
            parts: &self.parts,
            frac: self.frac,
            ease,
            time: self.time,
        };
        let mut mesh = shapes::build(set.shape, &scene, &p).into_mesh();
        let cam = st.cam();
        cam.transform(&mut mesh);
        let mirrored = p.mirror > 0.0 && set.shape.has_floor();
        let extent = set.shape.extent(st.peak(), mirrored);
        let outline = set.shape.outline(st.peak(), mirrored);
        let aspect = h as f32 / w.max(1) as f32;
        let top = set.shape.outline(st.peak() * RISE, mirrored);
        cam.fill(&mut mesh, &outline, &top, extent, aspect);
        let view = cam.view(&outline, extent, mode, aspect);
        let mut rgb = render::image(&mesh, &view, &geom::banded(c), w, h);
        let k = st.brightness as f32 / 100.0 * GAIN;
        let curve = st.contrast as f32 / 100.0 - 1.0;
        for p in rgb.iter_mut().flatten() {
            *p = lit(*p, k, curve);
        }
        rgb
    }

    /// Draws the view in `area`: a text look now, a picture look kept for `drawn` (where
    /// pictures work; elsewhere its text stand-in). `main`: the box's own area, not the
    /// settings' preview.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        set: &Settings,
        interval: Duration,
        buf: &mut Buffer,
        area: Rect,
        c: &Resolved,
        graphics: bool,
        main: bool,
    ) {
        if area.is_empty() {
            return;
        }
        if main {
            self.main_width = area.width;
        }
        let st = set.style();
        let mut lk = st.look;
        if lk.is_picture() {
            if graphics {
                self.picture_area = Some((area, dots_in(st.dots, area.width, self.main_width)));
                return;
            }
            lk = lk.in_text();
        }
        let (w, h) = look::text_grid(lk, area);
        let mode = if lk.in_text() == Look::Blocks {
            Mode::Blocks
        } else {
            Mode::Picture
        };
        let rgb = self.image(set, interval, c, mode, w, h);
        look::draw_text(lk, &rgb, buf, area);
    }

    /// After a frame: shows the picture where `draw` put it this frame, or hides it.
    pub fn drawn(&mut self, set: &Settings, interval: Duration, c: &Resolved, cx: &mut Cx) {
        let Some((area, dots)) = self.picture_area.take() else {
            cx.escape(&self.picture.hide());
            return;
        };
        let ls = look::Settings {
            dots,
            ..set.look_settings()
        };
        let px = (
            area.width as usize * cx.grid.cw as usize,
            area.height as usize * cx.grid.ch as usize,
        );
        let l = ls.screen(px);
        let rgb = self.image(set, interval, c, Mode::Pixels, l.cols, l.rows);
        let rgba = ls.rgba(&l, &rgb);
        // Sent small; kitty stretches it over the cells.
        let cells = (area.width, area.height);
        cx.escape(
            &self
                .picture
                .show_in((area.x, area.y), cells, l.w, l.h, &rgba),
        );
    }

    /// Escape codes that remove the picture, on exit.
    pub fn clear(&self) -> String {
        self.picture.clear()
    }
}

/// Dots across `width` cells at the spacing `dots` have across the box's `main` width.
fn dots_in(dots: u16, width: u16, main: u16) -> u16 {
    if main == 0 || width >= main {
        return dots;
    }
    ((dots as u32 * width as u32 + main as u32 / 2) / main as u32).max(2) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_deepens_the_dim_parts_and_keeps_the_bright_and_the_hue() {
        assert_eq!(lit((40, 20, 10), 1.0, 0.0), (40, 20, 10));
        assert_eq!(lit((255, 100, 0), 1.0, 0.5), (255, 100, 0));
        let (r, g, b) = lit((64, 32, 16), 1.0, 0.5);
        assert!(r < 64 && r > 0, "{r}");
        assert!((r as i32 - 2 * g as i32).abs() <= 1 && (g as i32 - 2 * b as i32).abs() <= 1);
        assert_eq!(Settings::default().style().contrast, 150);
        assert!(Settings::default().steps().contains(&Step::Contrast));
    }

    #[test]
    fn the_preview_keeps_the_box_dot_spacing() {
        assert_eq!(dots_in(160, 40, 80), 80);
        assert_eq!(dots_in(160, 80, 80), 160);
        assert_eq!(dots_in(160, 30, 0), 160, "before the box was drawn");
    }

    #[test]
    fn settings_follow_the_preset_until_changed() {
        let mut s = Settings::default();
        assert_eq!(s.style(), Style::preset(Shape::Surface));
        assert_eq!(s.style().dot_size, look::AUTO_DOT);
        s.change(Step::DotSize, 1);
        assert_eq!(s.dot_size, Some(48));
        assert_eq!(s.style().dot_size, 48);
        s.change(Step::Shape, 1);
        assert_eq!(s.shape, Shape::Fan);
        assert_eq!(s.dot_size, None, "a new shape starts from its preset");
        let toml = toml::to_string(&Settings::default()).unwrap();
        assert_eq!(toml.trim(), "shape = \"3d-mesh\"");
        let old: Settings = toml::from_str("shape = \"cpu-ribbons\"").unwrap();
        assert_eq!(old.shape, Shape::Ribbons);
    }

    #[test]
    fn rows_follow_the_look() {
        let mut s = Settings::default();
        assert_eq!(
            s.steps(),
            [
                Step::Shape,
                Step::Look,
                Step::Resolution,
                Step::DotSize,
                Step::Brightness,
                Step::Contrast
            ]
        );
        let children: Vec<Step> = (s.steps().into_iter())
            .filter(|step| s.row(*step).child)
            .collect();
        assert_eq!(children, [Step::Resolution, Step::DotSize], "under Look");
        s.look = Some(Look::Dots);
        assert_eq!(
            s.steps(),
            [Step::Shape, Step::Look, Step::Brightness, Step::Contrast]
        );
    }

    #[test]
    fn every_shape_draws_in_text() {
        let now = Instant::now();
        let mut v = View3d::new([1, 2], now);
        for k in 0..12 {
            let loads: Vec<f64> = (0..16).map(|i| ((i + k) % 7) as f64 / 6.0).collect();
            let parts: Vec<[f64; 3]> = loads.iter().map(|l| [l / 2.0, l / 3.0, l / 6.0]).collect();
            v.push(&loads, &parts, now);
        }
        v.frame(now + Duration::from_millis(500), Duration::from_secs(1));
        let c = rammi::colors::Colors::default().resolve();
        let area = Rect::new(0, 0, 40, 12);
        for shape in Shape::ALL {
            let set = Settings {
                shape,
                look: Some(Look::Dots),
                ..Settings::default()
            };
            let mut buf = Buffer::empty(area);
            v.draw(&set, Duration::from_secs(1), &mut buf, area, &c, true, true);
            let lit = buf
                .content
                .iter()
                .filter(|c| c.symbol() != " " && c.symbol() != "⠀")
                .count();
            assert!(lit > 20, "{shape:?}: {lit} cells lit");
        }
    }
}

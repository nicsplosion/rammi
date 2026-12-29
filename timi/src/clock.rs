//! The clock widget: the date in the top edge and the time below, in one of the time fonts.
//!
//!   ╭─┐Saturday, December 19┌──────────────────╮
//!   │     █▀█ █▀█   █ █ █▀█                     │
//!   │     █▄█ ▀▀█ ▀ ▀▀█ █▄█  PM                 │
//!   ╰───────────────────────────────────────────╯

use std::time::{Duration, Instant};

use chrono::{Local, NaiveDateTime, Timelike};
use rammi::color::Rgb;
use rammi::colors::{Names, cycle};
use rammi::dots::{Dots, Fill};
use rammi::frame::edge_title;
use rammi::image;
use rammi::list::{Kind, Row};
use rammi::shell::{Click, Cx, Draw, Widget};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use unicode_width::UnicodeWidthStr;

use crate::config::{Config, DateStyle, SizePreset, TimeFont};
use crate::digits;
use crate::leds;
use crate::smooth;

/// The picture-font time's kitty image id.
/// Image ids of the picture-font time, used in turn so a new minute doesn't blink.
const TIME_IMAGES: [u32; 2] = [21, 22];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Size,
    Font,
    /// The `system` font's pattern.
    Family,
    /// What fontconfig picked for it.
    Using,
    Fill,
    /// The `leds` font's dots that are off.
    Unlit,
    Hours,
    Seconds,
    Date,
}

/// What a picture of the time is drawn in.
#[derive(Clone, Debug, PartialEq)]
pub enum Face {
    /// An installed font, by its fontconfig pattern.
    Font(String),
    Leds {
        unlit: bool,
    },
}

/// The picture-font time, as last asked for by the drawing code.
#[derive(Clone, Debug, PartialEq)]
pub struct TimeImage {
    pub area: Rect,
    pub text: String,
    pub face: Face,
    pub gradient: Vec<Rgb>,
}

pub struct Clock {
    pub config: Config,
    /// Shown instead of the current time (tests).
    pub fixed_now: Option<NaiveDateTime>,
    fonts: smooth::Fonts,
    /// Picture fonts that couldn't be loaded; drawn as blocks instead.
    /// Patterns whose font couldn't be loaded; the block font stands in.
    pub missing_fonts: Vec<String>,
    /// fontconfig's pick for the `system` font, for the Using row (asked when it changes,
    /// not on every draw).
    using: Option<String>,
    /// Set while drawing when the time should be a picture.
    pub time_image: Option<TimeImage>,
    shown_image: Option<TimeImage>,
    picture: image::Swap,
}

impl Clock {
    pub fn new(config: Config) -> Clock {
        let mut c = Clock {
            using: None,
            config,
            fixed_now: None,
            fonts: smooth::Fonts::default(),
            missing_fonts: Vec::new(),
            time_image: None,
            shown_image: None,
            picture: image::Swap::new(TIME_IMAGES[0], TIME_IMAGES[1]),
        };
        c.ask_using();
        c
    }

    fn ask_using(&mut self) {
        let c = &self.config.clock;
        self.using = (c.font == TimeFont::System)
            .then(|| c.font.pattern(&c.family))
            .flatten()
            .and_then(|p| smooth::matched(&p));
    }

    fn now(&self) -> NaiveDateTime {
        self.fixed_now.unwrap_or_else(|| Local::now().naive_local())
    }

    /// Time until the shown time changes.
    fn until_next_change(&self) -> Duration {
        let now = Local::now();
        let ms = now.timestamp_subsec_millis().min(999) as u64;
        let ms = if self.config.clock.seconds {
            1000 - ms
        } else {
            (60 - now.second() as u64) * 1000 - ms
        };
        Duration::from_millis(ms + 5)
    }

    /// Draws the time and returns the column it starts at.
    fn draw_time(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, ()>) -> u16 {
        let c = self.config.clock.clone();
        let s = d.styles;
        let (text, suffix) = time_text(self.now(), c.hour24, c.seconds);
        let pad = if area.width > 12 { 2 } else { 0 };
        let inner = Rect {
            x: area.x + pad,
            width: area.width.saturating_sub(2 * pad),
            ..area
        };
        let suffix_w = suffix.map_or(0, |x| x.len() as u16 + 1);
        let fit_w = inner.width.saturating_sub(suffix_w);
        let wanted = c.font.pattern(&c.family);
        let missing = wanted
            .as_ref()
            .is_some_and(|p| self.missing_fonts.contains(p));
        let font = if missing { TimeFont::Block } else { c.font };
        let suffix_at = |buf: &mut Buffer, x: u16| {
            if let Some(sfx) = suffix {
                buf.set_string(x, inner.bottom().saturating_sub(2), sfx, s.text);
            }
        };

        // Without kitty graphics a picture font can only be drawn in dots.
        let fill = if d.cx.host.caps.graphics {
            c.fill
        } else {
            Fill::Dots
        };
        // The time and AM/PM together in the middle.
        let placed = |w: u16| Rect {
            x: inner.x + fit_w.saturating_sub(w) / 2,
            width: w,
            ..inner
        };
        let face = match font.pattern(&c.family) {
            Some(p) => Some(Face::Font(p)),
            None => (font == TimeFont::Leds).then_some(Face::Leds { unlit: c.unlit }),
        };
        if let Some(face) = face.clone().filter(|_| fill == Fill::Solid) {
            let (cw, ch) = (d.cx.grid.cw.max(1) as usize, d.cx.grid.ch.max(1) as usize);
            let (w, h) = (fit_w as usize * cw, inner.height as usize * ch);
            let font = match &face {
                Face::Font(p) => self.fonts.get(p),
                Face::Leds { .. } => None,
            };
            let w = match (&face, font) {
                (Face::Leds { .. }, _) => leds::width(&text, w, h),
                (_, Some(f)) => smooth::width(f, &text, w, h),
                _ => w,
            };
            let img = placed(w.div_ceil(cw) as u16);
            let ink = font.map_or(0, |f| {
                smooth::ink_left(f, &text, img.width as usize * cw, h)
            });
            let left = img.x + ((ink + cw / 2) / cw) as u16;
            self.time_image = Some(TimeImage {
                area: img,
                text,
                face,
                gradient: d.colors.gradient.clone(),
            });
            suffix_at(buf, img.right() + 1);
            return left;
        }
        if let Some(Face::Font(pattern)) = face {
            let Some(f) = self.fonts.get(&pattern) else {
                self.missing_fonts.push(pattern);
                return inner.x;
            };
            let (w, h) = (fit_w as usize * 2, inner.height as usize * 4);
            let img = placed(smooth::width(f, &text, w, h).div_ceil(2) as u16);
            let w = img.width as usize * 2;
            let rgba = smooth::render(f, &text, w, h, |f| d.colors.gradient_at(f));
            Dots::from_rgba(w, h, &rgba, 64).draw(buf, img);
            suffix_at(buf, img.right() + 1);
            return img.x + smooth::ink_left(f, &text, w, h) as u16 / 2;
        }
        if font == TimeFont::Leds
            && let Some(dots) =
                leds::braille(&text, (fit_w, inner.height), |f| d.colors.gradient_at(f))
        {
            let (w, h) = dots.cells();
            let y = inner.y + (inner.height - h) / 2;
            let img = Rect {
                y,
                height: h,
                ..placed(w)
            };
            dots.draw(buf, img);
            if let Some(sfx) = suffix {
                buf.set_string(img.right() + 1, img.bottom() - 1, sfx, s.text);
            }
            return img.x;
        }
        let Some(art) = digits::render(font, c.fill, &text, fit_w, inner.height) else {
            let line = format!("{text} {}", suffix.unwrap_or_default());
            let x = inner.x + inner.width.saturating_sub(line.width() as u16) / 2;
            buf.set_string(x, inner.y + inner.height / 2, line.trim_end(), s.text);
            return x;
        };
        let (w, h) = art.size();
        let x0 = inner.x + inner.width.saturating_sub(w + suffix_w) / 2;
        let y0 = inner.y + inner.height.saturating_sub(h) / 2;
        art.draw(buf, Rect::new(x0, y0, w, h), |f| d.colors.gradient_at(f));
        if let Some(sfx) = suffix {
            buf.set_string(x0 + w + 1, y0 + h - 1, sfx, s.text);
        }
        x0
    }

    /// Sends, replaces or removes the picture-font time to match the last draw.
    fn update_image(&mut self, want: Option<TimeImage>, cx: &mut Cx) {
        if want == self.shown_image {
            return;
        }
        let Some(img) = want else {
            cx.escape(&self.picture.hide());
            self.shown_image = None;
            return;
        };
        let (w, h) = (
            img.area.width as usize * cx.grid.cw as usize,
            img.area.height as usize * cx.grid.ch as usize,
        );
        let color_at = |f| rammi::color::gradient_at(&img.gradient, f);
        let rgba = match &img.face {
            Face::Leds { unlit } => leds::render(&img.text, w, h, *unlit, color_at),
            Face::Font(pattern) => {
                let Some(font) = self.fonts.get(pattern) else {
                    self.missing_fonts.push(pattern.clone());
                    cx.escape(&self.picture.hide());
                    self.shown_image = None;
                    return;
                };
                smooth::render(font, &img.text, w, h, color_at)
            }
        };
        cx.escape(&self.picture.show(img.area.x, img.area.y, w, h, &rgba));
        self.shown_image = Some(img);
    }
}

impl Widget for Clock {
    type Msg = ();
    type Action = ();
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: None,
        alarm: None,
        gradient: Some("Time"),
    };

    rammi::config_plumbing!();

    fn panel_size(&self) -> Option<(u32, u32)> {
        Some(self.config.panel_px())
    }

    fn handle(&mut self, _: (), _: &mut Cx) {}

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, ()>) {
        self.time_image = None;
        let s = d.styles;
        ratatui::widgets::Widget::render(s.frame(), area, buf);
        let inside = area.inner(ratatui::layout::Margin::new(1, 1));
        let time_x = if inside.is_empty() {
            area.x
        } else {
            self.draw_time(buf, inside, d)
        };
        if let Some(fmt) = self.config.clock.date.format() {
            let date = self.now().format(fmt).to_string();
            // Without a frame the date starts where the time does; `edge_title` puts
            // it three columns in.
            let left = match self.config.frame {
                rammi::frame::FrameMode::Off => time_x.saturating_sub(3).max(area.x),
                _ => area.x,
            };
            // Leaves a little room before the corner.
            let room = (area.right() - left).saturating_sub(6);
            edge_title(buf, left, area.y, &date, room, s);
        }
    }

    fn drawn(&mut self, main: bool, cx: &mut Cx) {
        let want = if main && cx.host.caps.graphics {
            self.time_image.take()
        } else {
            None
        };
        self.update_image(want, cx);
    }

    fn act(&mut self, _: (), _: Click, _: &mut Cx) {}

    fn wake(&self) -> Option<Instant> {
        Some(Instant::now() + self.until_next_change())
    }

    fn resized(&mut self, _: &mut Cx) {
        // The picture is sized in px; send it again at the new cell size.
        self.shown_image = None;
    }

    fn clear(&self) -> String {
        self.picture.clear()
    }

    fn settings(&self, panel: bool) -> Vec<Setting> {
        let mut rows = Vec::new();
        if panel {
            rows.push(Setting::Size);
        }
        rows.push(Setting::Font);
        if self.config.clock.font == TimeFont::System {
            rows.extend([Setting::Family, Setting::Using]);
        }
        if self.config.clock.font != TimeFont::Thin {
            rows.push(Setting::Fill);
        }
        if self.config.clock.font == TimeFont::Leds {
            rows.push(Setting::Unlit);
        }
        rows.extend([Setting::Hours, Setting::Seconds, Setting::Date]);
        rows
    }

    fn row(&self, s: Setting) -> Row {
        let c = &self.config.clock;
        let on_off = |b: bool| if b { "on" } else { "off" }.to_string();
        let sub = |label: &str, kind| Row {
            label: label.into(),
            indent: false,
            child: true,
            kind,
        };
        let (label, value) = match s {
            Setting::Family => return sub("Family", Kind::Text(self.text(s))),
            Setting::Using => {
                let using = self.using.as_deref().unwrap_or("no fontconfig");
                return sub("Using", Kind::Info(using.into()));
            }
            Setting::Size => ("Size", self.config.size.name().to_string()),
            Setting::Font => ("Font", c.font.name().into()),
            Setting::Fill => ("Fill", c.fill.name().into()),
            Setting::Unlit => ("Unlit dots", on_off(c.unlit)),
            Setting::Hours => ("Hours", if c.hour24 { "24-hour" } else { "12-hour" }.into()),
            Setting::Seconds => ("Seconds", on_off(c.seconds)),
            Setting::Date => ("Date", c.date.name().into()),
        };
        Row {
            label: label.into(),
            indent: false,
            child: matches!(s, Setting::Fill | Setting::Unlit),
            kind: Kind::Value(value),
        }
    }

    fn change(&mut self, s: Setting, dir: i8, cx: &mut Cx) {
        let c = &mut self.config;
        match s {
            Setting::Size => {
                c.size = cycle(SizePreset::ALL, c.size, dir);
                cx.fit_panel();
            }
            Setting::Font => {
                c.clock.font = cycle(TimeFont::ALL, c.clock.font, dir);
                self.ask_using();
            }
            Setting::Family | Setting::Using => {}
            Setting::Fill => c.clock.fill = c.clock.fill.toggled(),
            Setting::Unlit => c.clock.unlit = !c.clock.unlit,
            Setting::Hours => c.clock.hour24 = !c.clock.hour24,
            Setting::Seconds => c.clock.seconds = !c.clock.seconds,
            Setting::Date => c.clock.date = cycle(DateStyle::ALL, c.clock.date, dir),
        }
    }

    fn text(&self, s: Setting) -> String {
        match s {
            Setting::Family => self.config.clock.family.clone(),
            _ => String::new(),
        }
    }

    fn set_text(&mut self, s: Setting, text: &str, _: &mut Cx) {
        if s == Setting::Family {
            self.config.clock.family = text.trim().to_string();
            // A new pattern may load where the last one didn't.
            self.missing_fonts.clear();
            self.ask_using();
        }
    }
}

/// `6:42` and `PM`, or `18:42` and nothing.
pub fn time_text(
    now: NaiveDateTime,
    hour24: bool,
    seconds: bool,
) -> (String, Option<&'static str>) {
    let mut fmt = String::from(if hour24 { "%H:%M" } else { "%-I:%M" });
    if seconds {
        fmt.push_str(":%S");
    }
    let suffix = (!hour24).then_some(if now.hour() < 12 { "AM" } else { "PM" });
    (now.format(&fmt).to_string(), suffix)
}

#[cfg(test)]
mod tests {
    use rammi::host::HostConfig;

    use chrono::NaiveDate;

    use rammi::host::Host;
    use rammi::panel::Place;
    use rammi::shell::{Screen, Shell};

    use super::*;

    fn at(h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 19)
            .unwrap()
            .and_hms_opt(h, m, 7)
            .unwrap()
    }

    fn shell(host: Host, cols: u16, rows: u16, panel: bool) -> Shell<Clock> {
        let mut clock = Clock::new(Config::default());
        clock.fixed_now = Some(at(18, 42));
        let place = panel.then_some(Place {
            x: 0,
            y: 0,
            width: 367,
            height: 129,
        });
        Shell::for_test(clock, host, cols, rows, place)
    }

    #[test]
    fn draws_the_date_time_and_menu() {
        let mut sh = shell(Host::plain(), 44, 7, false);
        let screen = sh.text();
        let top = screen.lines().next().unwrap();
        assert!(top.starts_with("╭─┐Saturday, December 19┌"), "{screen}");
        assert!(top.ends_with("───╮"), "{screen}");
        assert!(screen.contains("PM"), "{screen}");
        assert!(screen.contains('█') || screen.contains('▀'), "{screen}");
    }

    #[test]
    fn picture_fonts_are_images_with_graphics_and_dots_without() {
        let mut sh = shell(Host::panel(&HostConfig::default()), 44, 7, true);
        sh.w.config.clock.font = TimeFont::Sans;
        sh.text();
        let img = sh.w.time_image.clone().expect("asks for a picture");
        assert_eq!(img.text, "6:42");

        let mut sh = shell(Host::plain(), 44, 7, false);
        sh.w.config.clock.font = TimeFont::Sans;
        let screen = sh.text();
        assert!(sh.w.time_image.is_none());
        if sh.w.missing_fonts.is_empty() {
            assert!(
                screen
                    .chars()
                    .any(|c| ('\u{2801}'..='\u{28ff}').contains(&c))
            );
        }
    }

    #[test]
    fn leds_are_a_picture_with_graphics_and_braille_without() {
        let mut sh = shell(Host::panel(&HostConfig::default()), 44, 7, true);
        sh.w.config.clock.font = TimeFont::Leds;
        let screen = sh.text();
        let img = sh.w.time_image.clone().expect("asks for a picture");
        assert_eq!(img.face, Face::Leds { unlit: true });
        assert!(screen.contains("PM"), "{screen}");
        assert!(sh.w.settings(true).contains(&Setting::Unlit));

        let mut sh = shell(Host::plain(), 44, 7, false);
        sh.w.config.clock.font = TimeFont::Leds;
        let screen = sh.text();
        println!("{screen}");
        assert!(sh.w.time_image.is_none());
        assert!(
            screen
                .chars()
                .any(|c| ('\u{2801}'..='\u{28ff}').contains(&c))
        );
    }

    #[test]
    fn without_a_frame_the_date_starts_where_the_time_does() {
        let mut sh = shell(Host::plain(), 60, 7, false);
        sh.w.config.frame = rammi::frame::FrameMode::Off;
        let screen = sh.text();
        let start = |l: &str| l.chars().position(|c| c != ' ');
        let left = screen.lines().skip(1).filter_map(start).min();
        assert_eq!(start(screen.lines().next().unwrap()), left, "{screen}");
    }

    #[test]
    fn rows_the_font_reveals_are_its_children() {
        let mut sh = shell(Host::plain(), 44, 7, false);
        sh.w.config.clock.font = TimeFont::System;
        let rows = sh.w.settings(false);
        let font = rows.iter().position(|s| *s == Setting::Font).unwrap();
        assert_eq!(
            rows[font + 1..font + 4],
            [Setting::Family, Setting::Using, Setting::Fill]
        );
        assert!(rows[font + 1..font + 4].iter().all(|s| sh.w.row(*s).child));
        assert!(!sh.w.row(Setting::Font).child && !sh.w.row(Setting::Hours).child);
    }

    #[test]
    fn settings_hide_size_outside_a_panel_and_resize_inside() {
        let sh = shell(Host::plain(), 44, 7, false);
        assert!(!sh.w.settings(false).contains(&Setting::Size));
        let mut sh = shell(Host::panel(&HostConfig::default()), 44, 7, true);
        sh.toggle_settings();
        let screen = sh.text();
        assert!(
            screen.contains(rammi::frame::CLOSE) && screen.contains("Size"),
            "{screen}"
        );
        let i = sh
            .items()
            .iter()
            .position(|i| *i == rammi::shell::Item::App(Setting::Size))
            .unwrap();
        sh.handle(rammi::shell::Msg::Input(
            ratatui::crossterm::event::Event::Key(ratatui::crossterm::event::KeyEvent::from(
                ratatui::crossterm::event::KeyCode::Down,
            )),
        ));
        sh.selected = Some(i);
        sh.handle(rammi::shell::Msg::Input(
            ratatui::crossterm::event::Event::Key(ratatui::crossterm::event::KeyEvent::from(
                ratatui::crossterm::event::KeyCode::Right,
            )),
        ));
        assert_eq!(sh.w.config.size, SizePreset::Large);
        assert_eq!(
            sh.cx.panel.map(|p| p.height),
            Some(sh.w.config.panel_px().1)
        );
        assert!(sh.cx.take_escapes().contains("lines="));
        assert_eq!(sh.screen, Screen::Settings);
    }

    #[test]
    fn the_system_font_takes_a_family_and_shows_what_it_got() {
        let mut sh = shell(Host::panel(&HostConfig::default()), 44, 7, true);
        assert!(!sh.w.settings(true).contains(&Setting::Family));
        while sh.w.config.clock.font != TimeFont::System {
            sh.w.change(Setting::Font, 1, &mut sh.cx);
        }
        let rows = sh.w.settings(true);
        let at = rows.iter().position(|s| *s == Setting::Font).unwrap();
        assert_eq!(rows[at + 1..at + 3], [Setting::Family, Setting::Using]);
        assert_eq!(sh.w.row(Setting::Family).kind, Kind::Text(String::new()));
        assert!(sh.w.row(Setting::Using).child);

        sh.w.set_text(Setting::Family, "  monospace:bold ", &mut sh.cx);
        assert_eq!(sh.w.config.clock.family, "monospace:bold");
        assert_eq!(sh.w.text(Setting::Family), "monospace:bold");
        sh.text();
        let img = sh.w.time_image.clone().expect("a picture");
        assert_eq!(img.face, Face::Font("monospace:bold".into()));
        if let Kind::Info(using) = sh.w.row(Setting::Using).kind {
            assert!(!using.is_empty());
        } else {
            panic!("Using is an info row");
        }
        let saved = toml::to_string(&sh.w.config).unwrap();
        assert!(saved.contains("family = \"monospace:bold\""), "{saved}");
    }

    #[test]
    fn an_empty_family_is_sans_and_isnt_saved() {
        assert_eq!(
            TimeFont::System.pattern(" ").as_deref(),
            Some("sans-serif:bold")
        );
        assert_eq!(TimeFont::Block.pattern("x"), None);
        let saved = toml::to_string(&Config::default()).unwrap();
        assert!(!saved.contains("family"), "{saved}");
    }

    #[test]
    fn the_thin_font_has_no_fill() {
        let mut c = Clock::new(Config::default());
        assert!(c.settings(false).contains(&Setting::Fill));
        c.config.clock.font = TimeFont::Thin;
        assert!(!c.settings(false).contains(&Setting::Fill));
    }

    #[test]
    fn any_size_draws() {
        let mut sh = shell(Host::plain(), 1, 1, false);
        for font in TimeFont::ALL {
            sh.w.config.clock.font = *font;
            // Picture fonts rasterize at every size: a few sizes are enough for them.
            let cols: Vec<u16> = match font.pattern("") {
                None => (1..70).collect(),
                Some(_) => vec![1, 2, 5, 13, 44],
            };
            for &c in &cols {
                for rows in [1, 2, 3, 4, 5, 7, 9, 19, 24] {
                    (sh.cx.grid.cols, sh.cx.grid.rows) = (c, rows);
                    sh.text();
                }
            }
        }
    }

    #[test]
    fn noon_is_pm() {
        assert_eq!(
            time_text(at(12, 59), false, false),
            ("12:59".into(), Some("PM"))
        );
        assert_eq!(
            time_text(at(0, 5), false, true),
            ("12:05:07".into(), Some("AM"))
        );
        assert_eq!(time_text(at(9, 5), true, true), ("09:05:07".into(), None));
    }
}

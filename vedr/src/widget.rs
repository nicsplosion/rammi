//! The weather widget: the place in the top edge, current conditions, and as room allows
//! the next days beside or below and an hourly temperature chart; "updated h:mm" (or
//! offline) in the bottom edge. Click it, or press `r`, to fetch again.
//!
//!   ╭─┐Los Angeles┌────────────────────────╮
//!   │           65°F Clear                 │
//!   │ ...SS..   ↑68°  ↓51°                 │
//!   │ .SSSS..   feels 63°                  │
//!   │ ..SS...   rain 0%  wind 5 mph        │
//!   ╰──────────────────────┘updated 3:40└──╯

use std::cell::RefCell;

use chrono::{Local, NaiveDateTime, Timelike};
use rammi::color;
use rammi::colors::{Names, Resolved, cycle};
use rammi::frame::{Styles, cut, edge_label, edge_title};
use rammi::image;
use rammi::list::{Kind, Row};
use rammi::shell::{Click, Cx, Draw, Tx, Widget};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::Style;
use unicode_width::UnicodeWidthStr;

use crate::config::{Config, IconFill, IconStyle, SizePreset, Source, Units, WeatherConfig};
use crate::icons;
use crate::weather::{self, Condition, Day, Fetcher, Hour, Weather};

const BLOCKS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
/// Width of the current conditions: icon and text.
const CURRENT_W: u16 = 36;
const DAY_W: u16 = 6;
const REFRESH_MINUTES: &[u32] = &[10, 15, 20, 30, 60];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Size,
    /// The location, or the command for the command source.
    Place,
    Source,
    Units,
    Refresh,
    Hours,
    Icons,
    IconFill,
}

impl Setting {
    /// The weather needs fetching again after this setting changes.
    fn refetches(self) -> bool {
        matches!(
            self,
            Setting::Place | Setting::Source | Setting::Units | Setting::Refresh
        )
    }
}

/// The icons' first kitty image id; each uses two in turn (`image::Swap`).
const ICON_IMAGES: u32 = 31;

/// An icon to show as a picture, as last asked for by the drawing code.
#[derive(Clone, Debug, PartialEq)]
struct IconImage {
    area: Rect,
    condition: Condition,
    day: bool,
    scale: i8,
    style: IconStyle,
    colors: Resolved,
}

/// A place for an icon picture and what it shows now.
struct IconSlot {
    picture: image::Swap,
    shown: Option<IconImage>,
}

/// What the drawing helpers need from the widget.
struct View<'a> {
    cfg: &'a WeatherConfig,
    colors: &'a Resolved,
    /// Icons to show as pictures; `None` where they can't be.
    pictures: Option<RefCell<Vec<IconImage>>>,
}

impl View<'_> {
    /// Draws an icon at `area`, or asks for its picture.
    fn icon(&self, buf: &mut Buffer, area: Rect, condition: Condition, day: bool, scale: i8) {
        let (style, fill) = (self.cfg.icons, self.cfg.icon_fill);
        let whole = (area.width, area.height) == icons::size(scale);
        if let Some(pictures) = &self.pictures
            && fill == IconFill::Leds
            && whole
        {
            pictures.borrow_mut().push(IconImage {
                area,
                condition,
                day,
                scale,
                style,
                colors: self.colors.clone(),
            });
            return;
        }
        icons::draw(buf, area, condition, day, scale, style, fill, self.colors);
    }
}

pub struct Vedr {
    pub config: Config,
    pub weather: Option<Weather>,
    pub weather_at: Option<NaiveDateTime>,
    pub weather_error: Option<String>,
    fetcher: Option<Fetcher>,
    /// Set while drawing: the icons that should be pictures.
    icons: Vec<IconImage>,
    slots: Vec<IconSlot>,
}

impl Vedr {
    pub fn new(config: Config) -> Vedr {
        Vedr {
            config,
            weather: None,
            weather_at: None,
            weather_error: None,
            fetcher: None,
            icons: Vec::new(),
            slots: Vec::new(),
        }
    }

    fn refresh(&self) {
        if let Some(f) = &self.fetcher {
            f.refresh();
        }
    }

    /// Sends, replaces or removes the icon pictures to match `want`.
    fn update_icons(&mut self, want: Vec<IconImage>, cx: &mut Cx) {
        while self.slots.len() < want.len() {
            let id = ICON_IMAGES + 2 * self.slots.len() as u32;
            self.slots.push(IconSlot {
                picture: image::Swap::new(id, id + 1),
                shown: None,
            });
        }
        let mut want = want.into_iter();
        for slot in &mut self.slots {
            let icon = want.next();
            if icon == slot.shown {
                continue;
            }
            let escape = match &icon {
                None => slot.picture.hide(),
                Some(i) => {
                    let w = i.area.width as usize * cx.grid.cw as usize;
                    let h = i.area.height as usize * cx.grid.ch as usize;
                    let px =
                        icons::picture(i.condition, i.day, i.scale, i.style, &i.colors, (w, h));
                    slot.picture.show(i.area.x, i.area.y, w, h, &px)
                }
            };
            cx.escape(&escape);
            slot.shown = icon;
        }
    }

    fn refetch(&mut self) {
        self.weather = None;
        self.weather_error = None;
        if let Some(f) = &self.fetcher {
            f.reconfigure(self.config.weather.clone());
        }
    }

    /// The bottom-edge label: longest first; the first that fits is shown.
    fn status_labels(&self) -> Vec<String> {
        let at = self
            .weather_at
            .map(|t| short_time(t, self.config.weather.hour24));
        let no_place = self.weather_error.as_deref() == Some(weather::NO_LOCATION);
        match (at, &self.weather_error) {
            _ if no_place => vec![],
            (Some(t), None) => vec![format!("updated {t}"), t],
            (Some(t), Some(_)) => vec![format!("offline · {t}"), "offline".into()],
            (None, Some(_)) => vec!["offline".into()],
            (None, None) => vec![],
        }
    }
}

impl Widget for Vedr {
    type Msg = Result<Weather, String>;
    type Action = ();
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: Some("Weather"),
        alarm: None,
        gradient: Some("Chart"),
    };

    rammi::config_plumbing!();

    fn panel_size(&self) -> Option<(u32, u32)> {
        Some(self.config.panel_px())
    }

    fn start(&mut self, tx: Tx<Self::Msg>) {
        self.fetcher = Some(Fetcher::start(self.config.weather.clone(), move |r| {
            tx.send(r);
        }));
    }

    fn sample(&mut self) {
        // Never the cache: it holds the real place and forecast.
        self.weather = Some(sample_weather(self.config.weather.units));
        self.weather_at = Some(Local::now().naive_local());
    }

    fn handle(&mut self, msg: Result<Weather, String>, _: &mut Cx) {
        match msg {
            Ok(w) => {
                crate::cache::save(&self.config.weather, &w);
                self.weather = Some(w);
                self.weather_at = Some(Local::now().naive_local());
                self.weather_error = None;
            }
            Err(e) => self.weather_error = Some(e),
        }
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, ()>) {
        self.icons.clear();
        let s = d.styles;
        ratatui::widgets::Widget::render(s.frame(), area, buf);
        if let Some(w) = &self.weather
            && !w.place.is_empty()
        {
            // Leaves a little room before the corner.
            edge_title(
                buf,
                area.x,
                area.y,
                &w.place,
                area.width.saturating_sub(6),
                s,
            );
        }
        let inside = area.inner(ratatui::layout::Margin::new(1, 1));
        if inside.is_empty() {
            return;
        }
        let v = View {
            cfg: &self.config.weather,
            colors: d.colors,
            pictures: d.cx.host.caps.graphics.then(RefCell::default),
        };
        draw_weather(buf, inside, self, &v, s);
        let pictures = v.pictures.map(RefCell::into_inner).unwrap_or_default();
        self.icons = pictures;
        if let Some(label) = self
            .status_labels()
            .iter()
            .find(|l| l.width() as u16 + 4 <= inside.width)
        {
            edge_label(buf, inside, area.bottom() - 1, label, s);
        }
        d.hit(inside, ());
    }

    fn drawn(&mut self, main: bool, cx: &mut Cx) {
        let icons = std::mem::take(&mut self.icons);
        self.update_icons(if main { icons } else { Vec::new() }, cx);
    }

    fn resized(&mut self, _: &mut Cx) {
        // The pictures are sized in px; send them again at the new cell size.
        for slot in &mut self.slots {
            slot.shown = None;
        }
    }

    fn clear(&self) -> String {
        self.slots.iter().map(|s| s.picture.clear()).collect()
    }

    fn act(&mut self, _: (), _: Click, _: &mut Cx) {
        self.refresh();
    }

    fn key(&mut self, key: KeyEvent, _: &mut Cx) {
        if key.code == KeyCode::Char('r') {
            self.refresh();
        }
    }

    fn settings(&self, panel: bool) -> Vec<Setting> {
        let mut rows = Vec::new();
        if panel {
            rows.push(Setting::Size);
        }
        rows.extend([
            Setting::Place,
            Setting::Source,
            Setting::Units,
            Setting::Refresh,
            Setting::Hours,
            Setting::Icons,
            Setting::IconFill,
        ]);
        rows
    }

    fn row(&self, s: Setting) -> Row {
        let w = &self.config.weather;
        let (label, kind) = match s {
            Setting::Size => ("Size", Kind::Value(self.config.size.name().into())),
            Setting::Place if w.source == Source::Command => ("Command", Kind::Text(self.text(s))),
            Setting::Place => ("Location", Kind::Text(self.text(s))),
            Setting::Source => ("Source", Kind::Value(w.source.name().into())),
            Setting::Units => ("Units", Kind::Value(w.units.temp().into())),
            Setting::Refresh => ("Refresh", Kind::Value(format!("{} min", w.refresh_minutes))),
            Setting::Hours => (
                "Hours",
                Kind::Value(if w.hour24 { "24-hour" } else { "12-hour" }.into()),
            ),
            Setting::Icons => (
                "Icons",
                Kind::Value(
                    match w.icons {
                        IconStyle::Theme => "theme",
                        IconStyle::Natural => "natural",
                    }
                    .into(),
                ),
            ),
            Setting::IconFill => ("Icon fill", Kind::Value(w.icon_fill.name().into())),
        };
        Row {
            label: label.into(),
            indent: false,
            child: false,
            kind,
        }
    }

    fn change(&mut self, s: Setting, dir: i8, cx: &mut Cx) {
        let c = &mut self.config;
        let w = &mut c.weather;
        match s {
            Setting::Size => {
                c.size = cycle(SizePreset::ALL, c.size, dir);
                cx.fit_panel();
            }
            Setting::Source => w.source = cycle(Source::ALL, w.source, dir),
            Setting::Units => {
                w.units = match w.units {
                    Units::Imperial => Units::Metric,
                    Units::Metric => Units::Imperial,
                }
            }
            Setting::Refresh => w.refresh_minutes = cycle(REFRESH_MINUTES, w.refresh_minutes, dir),
            Setting::Hours => w.hour24 = !w.hour24,
            Setting::Icons => {
                w.icons = match w.icons {
                    IconStyle::Theme => IconStyle::Natural,
                    IconStyle::Natural => IconStyle::Theme,
                }
            }
            Setting::IconFill => w.icon_fill = cycle(IconFill::ALL, w.icon_fill, dir),
            Setting::Place => {}
        }
        if s.refetches() {
            self.refetch();
        }
    }

    fn text(&self, s: Setting) -> String {
        let w = &self.config.weather;
        match s {
            Setting::Place if w.source == Source::Command => w.command.clone(),
            Setting::Place => w.place_text(),
            _ => String::new(),
        }
    }

    fn set_text(&mut self, s: Setting, text: &str, _: &mut Cx) {
        if s != Setting::Place {
            return;
        }
        let w = &mut self.config.weather;
        match w.source {
            Source::Command => w.command = text.trim().to_string(),
            _ => w.set_place(text),
        }
        self.refetch();
    }
}

fn draw_weather(buf: &mut Buffer, inner: Rect, app: &Vedr, v: &View, s: &Styles) {
    let inner = Rect {
        x: inner.x + 1,
        width: inner.width.saturating_sub(2),
        ..inner
    };
    let Some(w) = &app.weather else {
        let (first, second) = match &app.weather_error {
            Some(e) if e == weather::NO_LOCATION => ("no location set", "settings (s): Location"),
            Some(e) => ("no weather", e.as_str()),
            None => ("loading…", ""),
        };
        let y = inner.y + inner.height.saturating_sub(2) / 2;
        buf.set_string(inner.x, y, cut(first, inner.width as usize), s.plain);
        if inner.height >= 2 {
            buf.set_string(inner.x, y + 1, cut(second, inner.width as usize), s.soft);
        }
        return;
    };
    let cur_rows = inner.height.min(5);
    draw_current(
        buf,
        Rect {
            height: cur_rows,
            ..inner
        },
        w,
        v,
        s,
    );

    let later = w.days.get(1..).unwrap_or_default();
    let block_w = CURRENT_W.min(inner.width);
    let beside = inner.width.saturating_sub(block_w + 2);
    let mut free = Rect {
        y: inner.y + cur_rows + 1,
        height: inner.height.saturating_sub(cur_rows + 1),
        ..inner
    };
    if beside / DAY_W >= 3 && inner.height >= 5 {
        let days = Rect::new(inner.x + block_w + 2, inner.y, beside, 5);
        draw_days(buf, days, later, v, s);
    } else if free.height >= 5 {
        draw_days(
            buf,
            Rect {
                y: free.bottom() - 5,
                height: 5,
                ..free
            },
            later,
            v,
            s,
        );
        free.height = free.height.saturating_sub(6);
    }
    if free.height >= 3 {
        draw_hours(buf, free, &w.hours, v, s);
    }
}

fn short_time(t: NaiveDateTime, hour24: bool) -> String {
    t.format(if hour24 { "%H:%M" } else { "%-I:%M" })
        .to_string()
}

/// Icon and current conditions, or on a narrow side just the icon and temperature.
fn draw_current(buf: &mut Buffer, area: Rect, w: &Weather, v: &View, s: &Styles) {
    let (iw, ih) = icons::size(1);
    let tx = area.x + iw + 2;
    let tw = area.right().saturating_sub(tx).min(CURRENT_W - iw - 2) as usize;
    // A spare row goes above the icon, away from the place in the top edge; on a narrow
    // side it goes below, for the temperature.
    let spare = area.height.saturating_sub(ih);
    let icon_y = area.y + if tw < 8 { spare / 2 } else { spare.div_ceil(2) };
    let icon = Rect::new(area.x, icon_y, iw.min(area.width), ih.min(area.height));
    v.icon(buf, icon, w.now.condition, w.now.is_day, 1);
    let units = v.cfg.units;
    let temp = format!("{:.0}{}", w.now.temp, units.temp());
    let accent = Style::new()
        .fg(color::color(v.colors.accent))
        .add_modifier(ratatui::style::Modifier::BOLD);

    if tw < 8 {
        let y = area.bottom().saturating_sub(1);
        let x = area.x + iw.saturating_sub(temp.width() as u16) / 2;
        buf.set_string(x, y, &temp, accent);
        return;
    }
    let today: Option<&Day> = w.days.first();
    let deg = |v: f64| format!("{v:.0}°");
    let mut lines: Vec<Vec<(String, Style)>> = Vec::new();
    lines.push(vec![
        (temp.clone(), accent),
        (format!(" {}", w.now.description), s.plain),
    ]);
    if let Some(d) = today {
        lines.push(vec![
            ("↑".into(), s.soft),
            (deg(d.high), s.plain),
            ("  ↓".into(), s.soft),
            (deg(d.low), s.plain),
        ]);
    }
    if let Some(v) = w.now.feels_like {
        lines.push(vec![("feels ".into(), s.soft), (deg(v), s.plain)]);
    }
    let mut extra = Vec::new();
    if let Some(p) = today.and_then(|d| d.precip) {
        extra.push(("rain ".to_string(), s.soft));
        extra.push((format!("{p:.0}% "), s.plain));
    }
    if let Some(v) = w.now.wind {
        extra.push(("wind ".to_string(), s.soft));
        extra.push((format!("{v:.0} {}", units.speed()), s.plain));
    }
    if !extra.is_empty() {
        lines.push(extra);
    }
    if let Some(h) = w.now.humidity {
        lines.push(vec![
            ("humidity ".into(), s.soft),
            (format!("{h:.0}%"), s.plain),
        ]);
    }
    let first = area.y + area.height.saturating_sub(lines.len() as u16) / 2;
    for (i, parts) in lines.iter().take(area.height as usize).enumerate() {
        let mut x = tx;
        let end = tx + tw as u16;
        for (text, style) in parts {
            let left = end.saturating_sub(x) as usize;
            if left == 0 {
                break;
            }
            let text = cut(text, left);
            buf.set_string(x, first + i as u16, &text, *style);
            x += text.width() as u16;
        }
    }
}

///   Sun   Mon   Tue
///   ▀█▀   ▄▄█   ...   (icons, 2 rows)
///   68°   70°   64°
///   51°   52°   49°
fn draw_days(buf: &mut Buffer, area: Rect, days: &[Day], v: &View, s: &Styles) {
    let n = days.len().min((area.width / (DAY_W + 1)) as usize);
    if n == 0 {
        return;
    }
    let col = area.width / n as u16;
    for (i, d) in days.iter().take(n).enumerate() {
        let x = area.x + i as u16 * col + col.saturating_sub(DAY_W) / 2;
        let centered = |buf: &mut Buffer, y: u16, text: &str, style: Style| {
            let tx = x + DAY_W.saturating_sub(text.width() as u16) / 2;
            buf.set_string(tx, y, text, style);
        };
        centered(buf, area.y, &d.date.format("%a").to_string(), s.text);
        v.icon(
            buf,
            Rect::new(x, area.y + 1, DAY_W, 2),
            d.condition,
            true,
            -2,
        );
        centered(buf, area.y + 3, &format!("{:.0}°", d.high), s.plain);
        centered(buf, area.y + 4, &format!("{:.0}°", d.low), s.soft);
    }
}

/// The next hours' temperatures as bars, high and low on the left, hours below.
fn draw_hours(buf: &mut Buffer, area: Rect, hours: &[Hour], v: &View, s: &Styles) {
    let chart_h = area.height - 1;
    let axis_w = 5;
    let chart_w = area.width.saturating_sub(axis_w);
    let n = hours.len().min(chart_w as usize);
    if n < 2 || chart_h == 0 {
        return;
    }
    let hours = &hours[..n];
    let (lo, hi) = hours.iter().fold((f64::MAX, f64::MIN), |(lo, hi), h| {
        (lo.min(h.temp), hi.max(h.temp))
    });
    let span = (hi - lo).max(1.0);
    buf.set_string(area.x, area.y, format!("{hi:.0}°"), s.plain);
    buf.set_string(area.x, area.y + chart_h - 1, format!("{lo:.0}°"), s.soft);

    // One bar per column, the temperature interpolated between hours.
    let cols = chart_w as usize;
    let x0 = area.x + axis_w;
    let levels = chart_h as f64 * 8.0;
    let point_x = |i: usize| (i * (cols - 1) / (n - 1)) as u16;
    for c in 0..cols {
        let t = c as f64 * (n - 1) as f64 / (cols - 1).max(1) as f64;
        let i = (t as usize).min(n - 2);
        let temp = hours[i].temp + (hours[i + 1].temp - hours[i].temp) * (t - i as f64);
        let level = (1.0 + (temp - lo) / span * (levels - 1.0)).round() as i32;
        for k in 0..chart_h as i32 {
            let fill = (level - k * 8).clamp(0, 8) as usize;
            if fill == 0 {
                continue;
            }
            let y = area.y + chart_h - 1 - k as u16;
            let fg = v
                .colors
                .gradient_at(k as f64 / (chart_h as f64 - 1.0).max(1.0));
            if let Some(cell) = buf.cell_mut((x0 + c as u16, y)) {
                cell.set_char(BLOCKS[fill]).set_fg(color::color(fg));
            }
        }
    }

    // Hour labels on whole steps of 3, 6 or 12 hours, wherever they don't overlap.
    let per_point = (hours[1].time - hours[0].time).num_hours().max(1) as u16;
    let step = [3, 6, 12, 24]
        .into_iter()
        .find(|&st| (st / per_point.min(st)) as usize * (cols - 1) / (n - 1) >= 4)
        .unwrap_or(24);
    let y = area.bottom() - 1;
    let mut free_from = 0;
    for (i, h) in hours.iter().enumerate() {
        if !(h.time.hour() as u16).is_multiple_of(step) {
            continue;
        }
        let x = x0 + point_x(i);
        if x < free_from || x + 2 > area.right() {
            continue;
        }
        let label = hour_label(h.time.hour(), v.cfg.hour24);
        buf.set_string(x, y, &label, s.soft);
        free_from = x + label.width() as u16 + 1;
    }
}

/// `6p`, `12a`; or `18`, `00`.
fn hour_label(h: u32, hour24: bool) -> String {
    if hour24 {
        return format!("{h:02}");
    }
    let (n, half) = match h {
        0 => (12, 'a'),
        1..=11 => (h, 'a'),
        12 => (12, 'p'),
        _ => (h - 12, 'p'),
    };
    format!("{n}{half}")
}

/// Made-up weather for `Widget::sample`.
fn sample_weather(units: Units) -> Weather {
    use crate::weather::{Condition, Day, Hour, Now};
    let t = |f: f64| match units {
        Units::Imperial => f,
        Units::Metric => ((f - 32.0) / 1.8).round(),
    };
    let start = Local::now().naive_local();
    let sky = [
        Condition::PartlyCloudy,
        Condition::Clear,
        Condition::Cloudy,
        Condition::Rain,
    ];
    Weather {
        place: "Los Angeles".into(),
        now: Now {
            temp: t(68.0),
            feels_like: Some(t(66.0)),
            humidity: Some(54.0),
            wind: Some(7.0),
            condition: Condition::PartlyCloudy,
            description: "Partly cloudy".into(),
            is_day: true,
        },
        hours: (0..12)
            .map(|h| Hour {
                time: start + chrono::Duration::hours(h),
                temp: t(68.0 - (h as f64 * 0.9)),
                precip: Some((h * 4) as f64),
                condition: sky[(h / 3) as usize % sky.len()],
            })
            .collect(),
        days: (0..5)
            .map(|d| Day {
                date: start.date() + chrono::Duration::days(d),
                high: t(70.0 - d as f64),
                low: t(54.0 + d as f64),
                precip: Some((d * 15) as f64),
                condition: sky[d as usize % sky.len()],
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use rammi::host::HostConfig;

    use chrono::NaiveDate;

    use rammi::host::Host;
    use rammi::panel::Place;
    use rammi::shell::{Item, Msg, Shell};

    use super::*;
    use crate::weather::{Condition, Now};

    fn at(h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 19)
            .unwrap()
            .and_hms_opt(h, m, 7)
            .unwrap()
    }

    fn sample() -> Weather {
        let hours = (0..24)
            .map(|i| Hour {
                time: at(15, 0) + chrono::Duration::hours(i),
                temp: 60.0 + 8.0 * ((i as f64) / 4.0).sin(),
                precip: Some(0.0),
                condition: Condition::Clear,
            })
            .collect();
        let days = (0..7)
            .map(|i| Day {
                date: NaiveDate::from_ymd_opt(2026, 12, 19 + i).unwrap(),
                high: 68.0 + i as f64,
                low: 51.0,
                precip: Some(10.0),
                condition: [Condition::Clear, Condition::Rain, Condition::PartlyCloudy]
                    [i as usize % 3],
            })
            .collect();
        Weather {
            place: "Los Angeles".into(),
            now: Now {
                temp: 65.0,
                feels_like: Some(63.0),
                humidity: Some(40.0),
                wind: Some(5.0),
                condition: Condition::PartlyCloudy,
                description: "Partly cloudy".into(),
                is_day: true,
            },
            hours,
            days,
        }
    }

    fn shell(size: SizePreset, panel: bool) -> Shell<Vedr> {
        let config = Config {
            size,
            ..Config::default()
        };
        let (cols, rows) = config.panel_cells();
        let mut v = Vedr::new(config);
        v.weather = Some(sample());
        v.weather_at = Some(at(18, 40));
        let host = if panel {
            Host::panel(&HostConfig::default())
        } else {
            Host::plain()
        };
        let place = panel.then_some(Place {
            x: 0,
            y: 0,
            width: 367,
            height: 129,
        });
        Shell::for_test(v, host, cols, rows, place)
    }

    #[test]
    fn the_icon_leaves_a_row_under_the_place() {
        for size in [SizePreset::Medium, SizePreset::Wide, SizePreset::Large] {
            let mut sh = shell(size, true);
            sh.w.config.weather.icon_fill = IconFill::Solid;
            let text = sh.text();
            let rows: Vec<&str> = text.lines().collect();
            let icon = |l: &str| l.chars().skip(1).take(13).any(|c| c != ' ');
            assert!(!icon(rows[1]), "a free row first:\n{text}");
            assert!(icon(rows[5]), "down to the last row:\n{text}");
        }
    }

    #[test]
    fn led_icons_are_pictures_with_graphics_and_braille_without() {
        let mut sh = shell(SizePreset::Wide, true);
        sh.text();
        let n = sh.w.icons.len();
        assert!(n >= 4, "now and the next days: {n}");
        let icons = std::mem::take(&mut sh.w.icons);
        sh.w.update_icons(icons.clone(), &mut sh.cx);
        assert_eq!(sh.cx.take_escapes().matches("a=T").count(), n);
        sh.w.update_icons(icons, &mut sh.cx);
        assert_eq!(sh.cx.take_escapes(), "", "nothing new to send");
        sh.w.update_icons(Vec::new(), &mut sh.cx);
        assert!(sh.w.clear().is_empty(), "all taken down");

        let braille = |c: char| ('\u{2801}'..='\u{28ff}').contains(&c);
        let mut sh = shell(SizePreset::Medium, false);
        let text = sh.text();
        assert!(sh.w.icons.is_empty() && text.chars().any(braille), "{text}");
    }

    #[test]
    fn each_preset_shows_what_fits() {
        let medium = shell(SizePreset::Medium, true).text();
        let top = medium.lines().next().unwrap();
        assert!(
            top.starts_with("╭─┐Los Angeles┌") && top.ends_with("───╮"),
            "{medium}"
        );
        assert!(
            medium.contains("65°F") && medium.contains("updated 6:40"),
            "{medium}"
        );
        assert!(!medium.contains("Sun"), "no days in medium:\n{medium}");

        let wide = shell(SizePreset::Wide, true).text();
        assert!(wide.contains("Sun") && wide.contains("Mon"), "{wide}");

        let large = shell(SizePreset::Large, true).text();
        assert!(large.contains("Sun") && large.contains("°"), "{large}");
        assert!(
            large.lines().any(|l| l.contains('█') || l.contains('▄')),
            "chart:\n{large}"
        );
    }

    #[test]
    fn errors_and_loading_show_in_place_of_the_weather() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w.weather = None;
        sh.w.weather_at = None;
        assert!(sh.text().contains("loading…"));
        sh.handle(Msg::App(Err("no network".into())));
        let screen = sh.text();
        assert!(
            screen.contains("no weather") && screen.contains("offline"),
            "{screen}"
        );
    }

    #[test]
    fn no_place_asks_for_one_and_isnt_offline() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w.weather = None;
        sh.w.weather_at = None;
        sh.handle(Msg::App(Err(weather::NO_LOCATION.into())));
        let screen = sh.text();
        assert!(
            screen.contains("no location set") && screen.contains("Location"),
            "{screen}"
        );
        assert!(
            !screen.contains("offline") && !screen.contains("no weather"),
            "{screen}"
        );
    }

    #[test]
    fn place_row_edits_the_location_or_the_command() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w.set_text(Setting::Place, "Berlin", &mut sh.cx);
        assert_eq!(sh.w.text(Setting::Place), "Berlin");
        assert!(sh.w.weather.is_none(), "a new place fetches again");
        sh.w.change(Setting::Source, -1, &mut sh.cx);
        assert_eq!(sh.w.config.weather.source, Source::Command);
        assert_eq!(sh.w.row(Setting::Place).label, "Command");
        sh.w.set_text(Setting::Place, " ~/bin/wx ", &mut sh.cx);
        assert_eq!(sh.w.config.weather.command, "~/bin/wx");
        assert_eq!(sh.w.config.weather.location, "Berlin");
    }

    #[test]
    fn size_only_in_a_panel() {
        let sh = shell(SizePreset::Medium, false);
        assert!(!sh.items().contains(&Item::App(Setting::Size)));
        let sh = shell(SizePreset::Medium, true);
        assert_eq!(sh.items()[0], Item::App(Setting::Size));
    }

    #[test]
    fn hours_follow_the_setting() {
        let mut sh = shell(SizePreset::Large, false);
        sh.w.config.weather.hour24 = true;
        assert!(sh.text().contains("updated 18:40"));
    }

    #[test]
    fn any_size_draws() {
        let mut sh = shell(SizePreset::Medium, false);
        for cols in 1..90 {
            for rows in [1, 2, 3, 4, 5, 6, 7, 8, 12, 19, 24] {
                (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, rows);
                sh.text();
            }
        }
    }
}

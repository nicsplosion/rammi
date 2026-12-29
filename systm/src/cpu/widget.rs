//! The cpu box on rammi::shell. The mirror view (the default):
//!
//!   ╭─┐cpu┌─────────────────────────┐23% 54°┌────╮
//!   │                     ⢀⣀    ⣠⣾⣿⣷⡀            │
//!   │⣀⣀⣀⣀⣀⣀⣀⣠⣤⣤⣤⣴⣶⣾⣿⣿⣷⣶⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣦⣤⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀│
//!   │⠉⠉⠉⠉⠉⠉⠉⠙⠛⠛⠛⠻⠿⢿⣿⣿⡿⠿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⠟⠛⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉│
//!   │                     ⠈⠉    ⠙⢿⣿⡿⠋            │
//!   │▁▂█▁▂▃▁▁▂▁▁▃▁▂▁▁   (per core, while one is pinned)
//!   ╰─┘Core Ultra X9 388H└─────────┘rustc 380%└──╯
//!
//! The grid view gives each core a tile (`3  45%` over its own graph); the graph view is
//! one graph of the total; the 3d view one of `view3d`'s shapes of the cores' loads.

use std::time::{Duration, Instant};

use rammi::color;
use rammi::colors::{Names, Resolved, cycle};
use rammi::dots::Dots;
use rammi::frame::Styles;
use rammi::list::Row;
use rammi::shell::{Cx, Draw, Tx, Widget};
use ratatui::buffer::Buffer;
use ratatui::layout::{Margin, Rect};
use ratatui::style::Style;

use super::cores::{self, Group};
use super::info;
use super::stat::{Field, Load, StatSampler};
use super::temp::{self, Sensor};
use super::{CpuConfig, PerCore, SPIKES, View};
use crate::common::{self, on_off};
use crate::config::{INTERVALS_MS, SizePreset, interval_label};
use crate::detail::{self, Bar, Detail, Line, Want};
use crate::edge;
use crate::graph::{self, Scale};
use crate::grid;
use crate::history::{History, SAMPLES, wave};
use crate::procs::{self, TopTracker};
use crate::sample::{Every, Sampler};
use crate::view3d::{self, View3d};

const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
/// The strip stays this long after the last pinned core, so it doesn't flicker.
const PINNED_HOLD: Duration = Duration::from_secs(3);
/// Samples kept: wider than any graph (two per column).
const HISTORY: usize = 1024;
/// The clock and uptime are read at most this often.
const INFO_EVERY: Duration = Duration::from_secs(1);
const FIXED: [Scale; 2] = [Scale::Fixed(1.0); 2];
/// Up to this many inside rows the 3d shape takes them all.
const SHAPE_FULL_H: u16 = 6;
/// The commands listed at full detail.
const LIST: usize = 5;
/// The detail column: its least and full width; the simple graph fills the medium box.
const COLUMN: Want = Want {
    min: 20,
    full: 30,
    reference: 44,
};
/// The list under the graph, in rows; the reference is the medium box's graph height.
const LIST_ROWS: Want = Want {
    min: 3,
    full: LIST as u16,
    reference: 10,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Size,
    Interval,
    View,
    Detail,
    Upper,
    Lower,
    Graph,
    PerCore,
    Spike,
    Temperature,
    Model,
    Clock,
    Uptime,
    /// The 3d view's shape, look and brightness.
    View3d(view3d::Step),
}

/// The 3d view's kitty image ids.
const IMAGE_IDS: [u32; 2] = [61, 62];

pub struct Cpu {
    pub config: CpuConfig,
    sampler: StatSampler,
    /// The whole CPU, by `Field::ALL`'s order.
    series: [History; 4],
    pub cores: Vec<f64>,
    core_history: Vec<History>,
    pub temp: Option<f64>,
    sensor: Option<Sensor>,
    every: Every,
    pub top: TopTracker,
    pinned_until: Option<Instant>,
    model: Option<String>,
    clock: Option<f64>,
    uptime: Option<f64>,
    info_at: Option<Instant>,
    /// More detail: P and E cores, a sensor and a reading per logical CPU (found when the
    /// detail first goes up), the load average and the clock.
    groups: Vec<Group>,
    core_sensors: Option<Vec<Option<std::path::PathBuf>>>,
    pub core_temps: Vec<Option<f64>>,
    pub loadavg: Option<[f64; 3]>,
    detail_clock: Option<f64>,
    view3d: View3d,
}

impl Cpu {
    pub fn new(config: CpuConfig) -> Cpu {
        let mut sampler = StatSampler::default();
        sampler.sample();
        let sensor = temp::find_default();
        let temp = sensor.as_ref().and_then(Sensor::read);
        Cpu {
            every: Every::new(config.interval(), Instant::now()),
            config,
            sampler,
            series: std::array::from_fn(|_| History::new(HISTORY)),
            cores: Vec::new(),
            core_history: Vec::new(),
            temp,
            sensor,
            top: TopTracker::default(),
            pinned_until: None,
            model: info::model(),
            clock: None,
            uptime: None,
            info_at: None,
            groups: cores::groups(std::path::Path::new(cores::DEVICES)),
            core_sensors: None,
            core_temps: Vec::new(),
            loadavg: None,
            detail_clock: None,
            view3d: View3d::new(IMAGE_IDS, Instant::now()),
        }
    }

    pub fn series(&self, field: Field) -> &History {
        let i = Field::ALL.iter().position(|&f| f == field).unwrap_or(0);
        &self.series[i]
    }

    fn history(&self) -> &History {
        self.series(Field::Total)
    }

    /// A new reading of the load.
    pub fn push(&mut self, load: Load, now: Instant) {
        for (h, &f) in self.series.iter_mut().zip(Field::ALL) {
            h.push(load.get(f));
        }
        self.core_history
            .resize_with(load.cores.len(), || History::new(HISTORY));
        for (h, &v) in self.core_history.iter_mut().zip(&load.cores) {
            h.push(v);
        }
        self.view3d.push(&load.cores, &load.core_parts, now);
        let pinned = self.config.part.cpu.pinned as f64 / 100.0;
        if load.cores.iter().any(|&c| c >= pinned) {
            self.pinned_until = Some(now + PINNED_HOLD);
        }
        self.cores = load.cores;
    }

    fn spiking(&self) -> bool {
        let spike = self.config.part.cpu.spike;
        spike > 0
            && self
                .history()
                .last()
                .is_some_and(|v| v * 100.0 >= spike as f64)
    }

    fn read(&mut self, now: Instant) {
        if let Some(load) = self.sampler.sample() {
            self.push(load, now);
        }
        self.temp = (self.config.part.cpu.temperature)
            .then(|| self.sensor.as_ref().and_then(Sensor::read))
            .flatten();
        let detail = self.config.detail;
        self.top.keep = if detail == Detail::Full { LIST } else { 1 };
        match self.sampler.last() {
            Some(stat) if self.spiking() || detail == Detail::Full => {
                self.top.update(now, stat.all.total, stat.cores.len())
            }
            _ => self.top.stop(),
        }
        if detail != Detail::Simple {
            let n = self.cores.len();
            let sensors = self.core_sensors.get_or_insert_with(|| {
                cores::core_sensors(
                    std::path::Path::new(temp::HWMON),
                    std::path::Path::new(cores::CPUS),
                    n,
                )
            });
            self.core_temps = cores::read_temps(sensors);
            self.loadavg = cores::loadavg();
        }
        let want = self.config.part.cpu.info;
        let more = detail != Detail::Simple;
        if (want.clock || want.uptime || more) && self.info_at.is_none_or(|t| now >= t + INFO_EVERY)
        {
            self.info_at = Some(now);
            let clock = (want.clock || more).then(info::clock_mhz).flatten();
            self.clock = clock.filter(|_| want.clock);
            self.detail_clock = clock.filter(|_| more);
            self.uptime = want.uptime.then(info::uptime).flatten();
        }
    }

    /// `1.1 GHz up 5h 12m`, for the bottom edge's right; empty when both are off.
    fn clock_uptime(&self) -> String {
        let want = self.config.part.cpu.info;
        let clock = (want.clock)
            .then_some(self.clock)
            .flatten()
            .map(info::clock_label);
        let up = (want.uptime)
            .then_some(self.uptime)
            .flatten()
            .map(info::uptime_label);
        [clock, up]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn show_cores(&self, now: Instant) -> bool {
        !self.cores.is_empty()
            && match self.config.part.cpu.per_core {
                PerCore::Always => true,
                PerCore::Never => false,
                PerCore::Auto => self.pinned_until.is_some_and(|t| now < t),
            }
    }

    /// The detail column: a meter per kind of core (P, E) with its hottest core, a bar per
    /// core (the kinds apart), the load average and the clock.
    fn lines(&self, d: &Draw<'_, ()>) -> Vec<Line> {
        let s = d.styles;
        let mut out = Vec::new();
        for g in &self.groups {
            let (mean, hot) = cores::group_reading(g, &self.cores, &self.core_temps);
            let mut value = format!("{:.0}%", mean * 100.0);
            if let Some(t) = hot {
                value.push_str(&format!(" {t:.0}°"));
            }
            out.push(Line {
                label: g.name.into(),
                label_style: s.soft,
                bar: Bar::Meter(mean),
                value,
                value_style: s.plain,
            });
        }
        let mut bars: Vec<Option<f64>> = Vec::new();
        if self.groups.is_empty() {
            bars.extend(self.cores.iter().map(|&v| Some(v)));
        } else {
            for (i, g) in self.groups.iter().enumerate() {
                if i > 0 {
                    bars.push(None);
                }
                bars.extend(g.cpus.iter().map(|&c| self.cores.get(c).copied()));
            }
        }
        if !bars.is_empty() {
            out.push(Line {
                label: "cores".into(),
                label_style: s.soft,
                bar: Bar::Columns(bars),
                value: String::new(),
                value_style: s.plain,
            });
        }
        let text = |label: &str, value: String| Line {
            label: label.into(),
            label_style: s.soft,
            bar: Bar::None,
            value,
            value_style: s.plain,
        };
        if let Some([a, b, c]) = self.loadavg {
            out.push(text("load", format!("{a:.1} {b:.1} {c:.1}")));
        }
        if let Some(mhz) = self.detail_clock {
            out.push(text("clock", info::clock_label(mhz)));
        }
        out
    }

    /// ` P 7% 46°` per kind of core, for the top edge; a part each, so a narrow box drops
    /// whole groups.
    fn group_parts(&self, d: &Draw<'_, ()>) -> Vec<(String, Style)> {
        self.groups
            .iter()
            .map(|g| {
                let (mean, hot) = cores::group_reading(g, &self.cores, &self.core_temps);
                let temp = hot
                    .filter(|_| self.config.part.cpu.temperature)
                    .map(|t| format!(" {t:.0}°"))
                    .unwrap_or_default();
                let text = format!("  {} {:.0}%{temp}", g.name, mean * 100.0);
                (text, d.styles.soft)
            })
            .collect()
    }

    /// Full detail's list: the top commands by CPU, a meter of the whole CPU.
    fn list_lines(&self, d: &Draw<'_, ()>) -> Vec<Line> {
        let cores = self.cores.len().max(1) as f64;
        self.top
            .list
            .iter()
            .map(|(name, pct)| Line {
                label: name.clone(),
                label_style: d.styles.plain,
                bar: Bar::Meter(pct / 100.0 / cores),
                value: format!("{pct:.0}%"),
                value_style: d.styles.plain,
            })
            .collect()
    }

    /// `23%` and `54°` for the top edge and `--status`.
    pub fn readings(&self) -> (Option<String>, Option<String>) {
        let pct = self.history().last().map(|v| format!("{:.0}%", v * 100.0));
        let temp = (self.config.part.cpu.temperature)
            .then_some(self.temp)
            .flatten()
            .map(|t| format!("{t:.0}°"));
        (pct, temp)
    }
}

impl Widget for Cpu {
    type Msg = ();
    type Action = ();
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: Some("Value"),
        alarm: None,
        gradient: Some("Graph"),
    };

    common::config_plumbing!(no_wake);

    fn wake(&self) -> Option<Instant> {
        let next = self.every.next();
        Some(match self.config.part.cpu.view {
            View::Shape3d => next.min(self.view3d.wake()),
            _ => next,
        })
    }

    fn start(&mut self, _tx: Tx<()>) {}

    fn sample(&mut self) {
        let now = Instant::now();
        // A hybrid CPU's 16 cores, whatever this machine has.
        let n = 16;
        self.groups = vec![
            Group {
                name: "P",
                cpus: (0..4).collect(),
            },
            Group {
                name: "E",
                cpus: (4..n).collect(),
            },
        ];
        for i in 0..SAMPLES {
            // Ends at 45%: over the lowest spike setting, under the default.
            let total = wave(i, 2.1);
            let cores: Vec<f64> = (0..n)
                .map(|c| (total * (0.4 + 1.6 * wave(i, 1.0 + c as f64 * 1.9))).min(1.0))
                .collect();
            let split = |v: f64| [v * 0.68, v * 0.24, v * 0.08];
            let [user, system, iowait] = split(total);
            let load = Load {
                total,
                user,
                system,
                iowait,
                core_parts: cores.iter().map(|&v| split(v)).collect(),
                cores,
            };
            self.push(load, now);
        }
        // Not `push`'s few seconds from now: a still picture doesn't change with the clock.
        let pinned = self.config.part.cpu.pinned as f64 / 100.0;
        self.pinned_until =
            (self.cores.iter().any(|&c| c >= pinned)).then(|| now + Duration::from_secs(86_400));
        self.temp = Some(54.0);
        self.model = Some("Core Ultra 9 285H".into());
        self.core_temps = (0..n).map(|c| Some(46.0 + 14.0 * self.cores[c])).collect();
        self.loadavg = Some([1.4, 1.1, 0.8]);
        (self.clock, self.detail_clock) = (Some(2400.0), Some(2400.0));
        self.uptime = Some(18_720.0);
        let top = [
            ("cargo", 182.0),
            ("firefox", 46.0),
            ("kitty", 12.0),
            ("pipewire", 5.0),
            ("btop", 2.0),
        ];
        self.top.list = top.map(|(name, pct)| (name.to_string(), pct)).into();
        self.top.current = self.top.list.first().cloned();
    }

    /// The 3d view keeps running in the settings screen's empty middle, so a change shows.
    fn preview(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, ()>) -> bool {
        if self.config.part.cpu.view != View::Shape3d {
            return false;
        }
        let iv = self.config.interval();
        let graphics = d.cx.host.caps.graphics;
        (self.view3d).draw(
            &self.config.part.cpu.view3d,
            iv,
            buf,
            area,
            d.colors,
            graphics,
            false,
        );
        true
    }

    fn drawn(&mut self, _main: bool, cx: &mut Cx) {
        let c = self.config.colors.resolve();
        let iv = self.config.interval();
        self.view3d.drawn(&self.config.part.cpu.view3d, iv, &c, cx);
    }

    fn clear(&self) -> String {
        self.view3d.clear()
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, ()>) {
        let s = d.styles;
        let detail = self.config.detail;
        // The 3d view at more detail keeps the whole inside: its P and E readings go in the
        // top edge instead of a column. A CPU with one kind of core keeps the column.
        let in_edge = self.config.part.cpu.view == View::Shape3d
            && detail == Detail::More
            && !self.groups.is_empty();
        let (pct, temp) = self.readings();
        let parts = [
            pct.map(|p| (p, common::value(d.colors))),
            temp.map(|t| (t, s.plain)),
        ];
        let mut parts = common::spaced(parts.into_iter().flatten().collect(), s.plain);
        if in_edge {
            parts.extend(self.group_parts(d));
        }
        common::frame(buf, area, "cpu", &parts, s);

        let inside = area.inner(Margin::new(1, 1));
        if inside.is_empty() {
            return;
        }
        let inside = match detail {
            Detail::Simple => inside,
            Detail::More if in_edge => inside,
            Detail::More => {
                let (graph, column) = detail::side(inside, COLUMN);
                if let Some(column) = column {
                    detail::draw_lines(buf, column, &self.lines(d), d.colors, s.soft);
                }
                graph
            }
            // The graph across the whole width; under it the command list at the left and
            // the column at the right, the band as tall as the taller of them allows.
            Detail::Full => {
                let column = self.lines(d);
                let want = Want {
                    full: LIST_ROWS.full.max(column.len() as u16),
                    ..LIST_ROWS
                };
                let (graph, bottom) = detail::band(inside, want);
                if let Some(bottom) = bottom {
                    let (list, side) = detail::side(bottom, COLUMN);
                    if let Some(side) = side {
                        detail::draw_lines(buf, side, &column, d.colors, s.soft);
                    }
                    detail::draw_lines(buf, list, &self.list_lines(d), d.colors, s.soft);
                }
                graph
            }
        };
        let cpu = &self.config.part.cpu;
        let mut body = inside;
        let strip = Rect {
            y: inside.bottom() - 1,
            height: 1,
            ..inside
        };
        // The grid and the 3d view already show every core, and so does the detail column.
        if !matches!(cpu.view, View::Grid | View::Shape3d)
            && detail == Detail::Simple
            && self.show_cores(Instant::now())
            && inside.height >= 3
        {
            body.height -= 1;
            draw_cores(buf, strip, &self.cores, cpu.pinned, d.colors);
        }
        match cpu.view {
            View::Mirror => {
                self.draw_mirror(buf, body, d.colors, s);
                d.grid(buf, body);
            }
            View::Grid => {
                if !self.draw_grid(buf, body, d.colors, s) {
                    draw_cores(buf, strip, &self.cores, cpu.pinned, d.colors);
                }
            }
            View::Graph => {
                let values = self.history().recent(body.width as usize * 2);
                let style = self.config.graph;
                graph::draw(buf, body, &values, style, Scale::Fixed(1.0), d.colors);
                d.grid(buf, body);
            }
            View::Shape3d => {
                let iv = self.config.interval();
                let graphics = d.cx.host.caps.graphics;
                let body = shape_area(body);
                (self.view3d).draw(&cpu.view3d, iv, buf, body, d.colors, graphics, true);
            }
        }

        let top = (self.spiking() && detail != Detail::Full)
            .then_some(self.top.current.as_ref())
            .flatten()
            .map(|(name, pct)| (procs::label(name, *pct), s.plain));
        let right = top.or_else(|| {
            let text = self.clock_uptime();
            (!text.is_empty()).then_some((text, s.soft))
        });
        let until = match right {
            Some((text, style)) => edge::bottom(buf, area, &text, style, s),
            None => area.right().saturating_sub(1),
        };
        if cpu.info.model
            && let Some(model) = &self.model
        {
            edge::bottom_left(buf, area, model, s.soft, s, until);
        }
    }

    fn tick(&mut self, _: &mut Cx) {
        let now = Instant::now();
        if self.every.due(now) {
            self.read(now);
        }
        if self.config.part.cpu.view == View::Shape3d {
            self.view3d.frame(now, self.config.interval());
        }
    }

    fn settings(&self, panel: bool) -> Vec<Setting> {
        let mut rows = Vec::new();
        if panel {
            rows.push(Setting::Size);
        }
        rows.extend([Setting::Interval, Setting::View]);
        let view = self.config.part.cpu.view;
        match view {
            View::Mirror => rows.extend([Setting::Upper, Setting::Lower]),
            View::Grid | View::Graph => rows.push(Setting::Graph),
            View::Shape3d => {
                let steps = self.config.part.cpu.view3d.steps();
                rows.extend(steps.into_iter().map(Setting::View3d));
            }
        }
        rows.push(Setting::Detail);
        if !matches!(view, View::Grid | View::Shape3d) && self.config.detail == Detail::Simple {
            rows.push(Setting::PerCore);
        }
        rows.extend([
            Setting::Spike,
            Setting::Temperature,
            Setting::Model,
            Setting::Clock,
            Setting::Uptime,
        ]);
        rows
    }

    fn row(&self, s: Setting) -> Row {
        let c = &self.config;
        let cpu = &c.part.cpu;
        if let Setting::View3d(step) = s {
            return cpu.view3d.row(step).child();
        }
        let (label, value) = match s {
            Setting::Size => ("Size", c.size.name().to_string()),
            Setting::Interval => ("Interval", interval_label(c.interval_ms)),
            Setting::View => ("View", cpu.view.name().to_string()),
            Setting::Detail => ("Detail", c.detail.name().to_string()),
            Setting::Upper => ("Upper", cpu.upper.name().to_string()),
            Setting::Lower => ("Lower", cpu.lower.name().to_string()),
            Setting::Graph => ("Style", c.graph.name().to_string()),
            Setting::PerCore => ("Per core", cpu.per_core.name().to_string()),
            Setting::Spike => ("Top process", common::over(cpu.spike)),
            Setting::Temperature => (
                "Temperature",
                match (cpu.temperature, &self.sensor) {
                    (false, _) => "off".to_string(),
                    (true, Some(_)) => "on".to_string(),
                    (true, None) => "on (no sensor)".to_string(),
                },
            ),
            Setting::Model => ("Model", on_off(cpu.info.model)),
            Setting::Clock => ("Clock", on_off(cpu.info.clock)),
            Setting::Uptime => ("Uptime", on_off(cpu.info.uptime)),
            Setting::View3d(_) => unreachable!("answered above"),
        };
        let row = common::row(label, value);
        match s {
            Setting::Upper | Setting::Lower | Setting::Graph | Setting::PerCore => row.child(),
            _ => row,
        }
    }

    fn change(&mut self, s: Setting, dir: i8, cx: &mut Cx) {
        let c = &mut self.config;
        let cpu = &mut c.part.cpu;
        match s {
            Setting::Size => {
                c.size = cycle(SizePreset::ALL, c.size, dir);
                cx.fit_panel();
            }
            Setting::Interval => {
                c.interval_ms = cycle(INTERVALS_MS, c.interval_ms, dir);
                self.every.set_period(c.interval(), Instant::now());
            }
            Setting::View => cpu.view = cycle(View::ALL, cpu.view, dir),
            Setting::Detail => {
                c.detail = cycle(Detail::ALL, c.detail, dir);
                self.info_at = None;
            }
            Setting::Upper => cpu.upper = cycle(Field::ALL, cpu.upper, dir),
            Setting::Lower => cpu.lower = cycle(Field::ALL, cpu.lower, dir),
            Setting::Graph => c.graph = cycle(graph::Style::ALL, c.graph, dir),
            Setting::PerCore => cpu.per_core = cycle(PerCore::ALL, cpu.per_core, dir),
            Setting::Spike => cpu.spike = cycle(SPIKES, cpu.spike, dir),
            Setting::Temperature => cpu.temperature = !cpu.temperature,
            Setting::Model => cpu.info.model = !cpu.info.model,
            Setting::Clock | Setting::Uptime => {
                if s == Setting::Clock {
                    cpu.info.clock = !cpu.info.clock;
                } else {
                    cpu.info.uptime = !cpu.info.uptime;
                }
                // Read them at the next sample rather than a second later.
                self.info_at = None;
            }
            Setting::View3d(step) => cpu.view3d.change(step, dir),
        }
    }
}

impl Cpu {
    /// btop's up/down graph: the upper field grows up from the middle of `area`, the lower
    /// down from it. Different fields get a row between the halves naming them
    /// (`user ▲▼ iowait`), as in btop.
    fn draw_mirror(&self, buf: &mut Buffer, area: Rect, colors: &Resolved, s: &Styles) {
        let cpu = &self.config.part.cpu;
        let n = area.width as usize * 2;
        let upper = self.series(cpu.upper).recent(n);
        let lower = self.series(cpu.lower).recent(n);
        let label = format!("{} ▲▼ {}", cpu.upper.name(), cpu.lower.name());
        let label = (cpu.upper != cpu.lower).then_some(label.as_str());
        graph::draw_mirror(buf, area, &upper, &lower, FIXED, label, colors, s.soft);
    }

    /// A tile per core: `3  45%` over the core's own graph (just the % when the tile is
    /// narrow, just the graph when it's one row). False when the cores don't fit.
    fn draw_grid(&self, buf: &mut Buffer, area: Rect, colors: &Resolved, s: &Styles) -> bool {
        let pinned = self.config.part.cpu.pinned;
        let series: Vec<_> = (self.core_history.iter().enumerate())
            .map(|(i, h)| (i.to_string(), h))
            .collect();
        grid::draw(buf, area, &series, self.config.graph, colors, s.dim, |v| {
            Style::new().fg(color::color(shade(v, pinned, colors)))
        })
    }
}

/// A core's color: along the gradient by load, the accent once pinned.
fn shade(v: f64, pinned: u8, colors: &Resolved) -> color::Rgb {
    if v >= pinned as f64 / 100.0 {
        colors.accent
    } else {
        colors.gradient_at(v)
    }
}

/// One bar per core (or a braille dot column per core when they don't fit), pinned cores
/// in the accent color.
fn draw_cores(buf: &mut Buffer, area: Rect, cores: &[f64], pinned: u8, colors: &Resolved) {
    let shade = |v: f64| shade(v, pinned, colors);
    if cores.len() <= area.width as usize {
        for (i, &v) in cores.iter().enumerate() {
            let level = ((v.clamp(0.0, 1.0) * 7.0).round()) as usize;
            if let Some(cell) = buf.cell_mut((area.x + i as u16, area.y)) {
                cell.set_char(BLOCKS[level]).set_fg(color::color(shade(v)));
            }
        }
        return;
    }
    let d = Dots::from_fn(cores.len(), 4, |x, y| {
        let v = cores[x].clamp(0.0, 1.0);
        let lit = ((v * 4.0).round() as usize).max(1);
        (y >= 4 - lit).then(|| shade(v))
    });
    d.draw(buf, area);
}

/// The 3d shape's part of the box's inside: clear of the left edge by a column, and of the
/// top edge's readings by a row once the box is taller than the medium one, which needs all
/// its rows.
fn shape_area(body: Rect) -> Rect {
    let top = u16::from(body.height > SHAPE_FULL_H);
    let left = u16::from(body.width > 8);
    Rect {
        x: body.x + left,
        y: body.y + top,
        width: body.width - left,
        height: body.height - top,
    }
}

#[cfg(test)]
mod tests {

    use rammi::host::{Host, HostConfig};
    use rammi::list::Kind;
    use rammi::panel::Place;
    use rammi::shell::{Item, Shell};

    use super::*;

    fn load(total: f64, cores: &[f64]) -> Load {
        Load {
            total,
            cores: cores.to_vec(),
            ..Load::default()
        }
    }

    fn shell(size: SizePreset, panel: bool) -> Shell<Cpu> {
        let config = CpuConfig {
            size,
            ..CpuConfig::default()
        };
        let (cols, mut rows) = config.panel_cells();
        if size == SizePreset::Medium {
            // The layouts below were written for the old medium height.
            rows = 12;
        }
        let mut cpu = Cpu::new(config);
        cpu.temp = Some(54.4);
        let host = if panel {
            Host::panel(&HostConfig::default())
        } else {
            Host::plain()
        };
        let place = panel.then_some(Place {
            x: 0,
            y: 0,
            width: 400,
            height: 240,
        });
        Shell::for_test(cpu, host, cols, rows, place)
    }

    #[test]
    fn the_shape_keeps_clear_of_the_top_and_left_edges() {
        assert_eq!(shape_area(Rect::new(1, 1, 40, 10)), Rect::new(2, 2, 39, 9));
        assert_eq!(shape_area(Rect::new(1, 1, 44, 6)), Rect::new(2, 1, 43, 6));
        assert_eq!(shape_area(Rect::new(1, 1, 6, 2)), Rect::new(1, 1, 6, 2));
    }

    #[test]
    fn sample_fills_every_view() {
        let mut sh = shell(SizePreset::Large, false);
        sh.w.sample();
        sh.w.config.part.cpu.info.uptime = true;
        for view in [View::Mirror, View::Grid, View::Graph] {
            sh.w.config.part.cpu.view = view;
            let screen = sh.text();
            assert!(screen.contains('⣿'), "{view:?}:\n{screen}");
            assert!(screen.contains("up 5h 12m"), "{screen}");
        }
        sh.w.config.detail = Detail::Full;
        let screen = sh.text();
        assert!(
            screen.contains("cargo") && screen.contains("load"),
            "{screen}"
        );
    }

    #[test]
    fn edges_show_title_percent_and_temperature() {
        let mut sh = shell(SizePreset::Medium, true);
        let now = Instant::now();
        for i in 0..100 {
            sh.w.push(load(i as f64 / 100.0, &[0.1; 4]), now);
        }
        sh.w.push(load(0.23, &[0.1; 4]), now);
        let screen = sh.text();
        let top = screen.lines().next().unwrap();
        assert!(top.starts_with("╭─┐cpu┌─"), "{screen}");
        assert!(top.ends_with("┐23% 54°┌────╮"), "{screen}");
        assert_eq!(screen.lines().count(), 12);
        assert!(screen.contains('⣿'), "graph:\n{screen}");
        assert!(
            !screen.contains('▁'),
            "no per-core strip while none is pinned"
        );
        assert!(!screen.contains('┘'), "no top process while calm");
    }

    #[test]
    fn pinned_cores_show_the_strip_until_they_cool_down() {
        let mut sh = shell(SizePreset::Medium, false);
        let now = Instant::now();
        sh.w.push(load(0.3, &[0.95, 0.1, 0.0, 0.5]), now);
        assert!(sh.text().contains("█▂▁▅"), "{}", sh.text());
        sh.w.pinned_until = Some(now);
        assert!(!sh.text().contains("█▂▁▅"));
        sh.w.config.part.cpu.per_core = PerCore::Always;
        assert!(sh.text().contains("█▂▁▅"));
        sh.w.config.part.cpu.per_core = PerCore::Never;
        sh.w.pinned_until = Some(now + PINNED_HOLD);
        assert!(!sh.text().contains("█▂▁▅"));
    }

    #[test]
    fn spikes_name_the_top_process() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w.push(load(0.82, &[0.8; 4]), Instant::now());
        sh.w.top.current = Some(("rustc".into(), 380.4));
        let screen = sh.text();
        assert!(
            screen.lines().last().unwrap().contains("┘rustc 380%└"),
            "{screen}"
        );
        sh.w.push(load(0.2, &[0.2; 4]), Instant::now());
        assert!(!sh.text().contains("rustc"), "hidden once it calms down");
        sh.w.config.part.cpu.spike = 0;
        sh.w.push(load(1.0, &[1.0; 4]), Instant::now());
        assert!(!sh.text().contains("rustc"), "spike: never");
    }

    #[test]
    fn temperature_can_be_hidden() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w.push(load(0.5, &[]), Instant::now());
        assert_eq!(sh.w.readings(), (Some("50%".into()), Some("54°".into())));
        sh.w.change(Setting::Temperature, 1, &mut sh.cx);
        assert_eq!(sh.w.readings().1, None);
        assert!(!sh.text().contains('°'));
    }

    #[test]
    fn settings_rows() {
        let sh = shell(SizePreset::Medium, false);
        assert!(!sh.items().contains(&Item::App(Setting::Size)));
        let mut sh = shell(SizePreset::Medium, true);
        assert_eq!(sh.items()[0], Item::App(Setting::Size));
        sh.w.change(Setting::Interval, 1, &mut sh.cx);
        assert_eq!(sh.w.config.interval_ms, 1000);
        assert_eq!(sh.w.every.period(), Duration::from_secs(1));
        sh.w.change(Setting::Spike, -1, &mut sh.cx);
        assert_eq!(
            sh.w.row(Setting::Spike).kind,
            Kind::Value("over 50%".into())
        );
        sh.w.change(Setting::Graph, 1, &mut sh.cx);
        assert_eq!(sh.w.config.graph, graph::Style::Line);
    }

    #[test]
    fn many_cores_fall_back_to_dots() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 4, 1));
        let colors = CpuConfig::default().colors.resolve();
        let area = buf.area;
        draw_cores(&mut buf, area, &[1.0; 8], 90, &colors);
        assert_eq!(buf[(0, 0)].symbol(), "⣿");
        assert_eq!(buf[(3, 0)].symbol(), "⣿");
    }

    fn lines(screen: &str) -> Vec<&str> {
        screen.lines().collect()
    }

    #[test]
    fn mirror_is_the_default_and_grows_both_ways() {
        let mut sh = shell(SizePreset::Medium, false);
        assert_eq!(sh.w.config.part.cpu.view, View::Mirror);
        let now = Instant::now();
        for _ in 0..100 {
            sh.w.push(load(0.05, &[0.05; 4]), now);
        }
        for _ in 0..10 {
            sh.w.push(load(1.0, &[0.5; 4]), now);
        }
        let screen = sh.text();
        let l = lines(&screen);
        // 10 inside rows: 5 up from the centre, 5 down.
        assert!(l[1].ends_with("⣿│") && l[10].ends_with("⣿│"), "{screen}");
        assert!(l[5].ends_with("⣿│") && l[6].ends_with("⣿│"), "{screen}");
        assert!(
            l[5].contains('⣀') && l[6].contains('⠉'),
            "quiet: a dot each side\n{screen}"
        );
        assert!(!l[1].contains('⣀') && !l[10].contains('⠉'), "{screen}");
    }

    #[test]
    fn mirror_with_two_fields_names_them() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w.config.part.cpu.upper = Field::User;
        sh.w.config.part.cpu.lower = Field::Iowait;
        for _ in 0..100 {
            let l = Load {
                user: 1.0,
                ..load(0.6, &[0.5; 4])
            };
            sh.w.push(l, Instant::now());
        }
        let screen = sh.text();
        let l = lines(&screen);
        assert!(l[6].contains("user ▲▼ iowait"), "{screen}");
        assert!(
            l[1].ends_with("⣿│") && l[5].ends_with("⣿│"),
            "user grows up\n{screen}"
        );
        assert!(
            l[7].ends_with(" │") && l[10].ends_with(" │"),
            "no iowait\n{screen}"
        );
    }

    #[test]
    fn grid_gives_each_core_a_tile_and_drops_the_strip() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w.config.part.cpu.view = View::Grid;
        let mut cores = [0.1; 16];
        cores[3] = 0.95;
        for _ in 0..20 {
            sh.w.push(load(0.4, &cores), Instant::now());
        }
        let screen = sh.text();
        let l = lines(&screen);
        assert!(
            l[1].starts_with("│ 0  10% 1  10% 2  10% 3  95%"),
            "{screen}"
        );
        assert!(l[7].contains("15 10%"), "{screen}");
        assert!(
            !screen.contains('▁') && !screen.contains('█'),
            "no strip\n{screen}"
        );
        // Core 3 is hot: its tile's graph is full, the others have a dot.
        assert!(l[2].contains(" ⣿⣿⣿⣿⣿⣿ "), "{screen}");
        assert!(l[3].starts_with("│ ⣀⣀⣀⣀⣀⣀ ⣀⣀⣀⣀⣀⣀ "), "{screen}");
        sh.w.config.part.cpu.view = View::Graph;
        assert!(
            sh.text().contains('█'),
            "the strip is back outside the grid"
        );
    }

    #[test]
    fn grid_falls_back_to_the_strip_when_cores_dont_fit() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w.config.part.cpu.view = View::Grid;
        sh.w.push(load(1.0, &[1.0; 64]), Instant::now());
        (sh.cx.grid.cols, sh.cx.grid.rows) = (12, 4);
        assert!(sh.text().contains('⣿'));
    }

    #[test]
    fn info_sits_in_the_bottom_edge_and_gives_way_to_the_top_process() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w.model = Some("Core Ultra X9 388H".into());
        (sh.w.clock, sh.w.uptime) = (Some(1088.0), Some(123_934.0));
        sh.w.push(load(0.2, &[0.2; 4]), Instant::now());
        assert!(!sh.text().contains("Core"), "off by default");
        for s in [Setting::Model, Setting::Clock, Setting::Uptime] {
            sh.w.change(s, 1, &mut sh.cx);
        }
        (sh.w.clock, sh.w.uptime) = (Some(1088.0), Some(123_934.0));
        let screen = sh.text();
        assert_eq!(
            screen.lines().last().unwrap(),
            "╰─┘Core Ultra X9 388H└───┘1.1 GHz up 1d 10h└─╯"
        );
        sh.w.push(load(0.9, &[0.9; 4]), Instant::now());
        sh.w.top.current = Some(("a-rather-long-command-name".into(), 380.0));
        let screen = sh.text();
        let last = screen.lines().last().unwrap();
        assert!(
            last.contains("┘a-rather-long-command-name 380%└"),
            "{screen}"
        );
        assert!(
            last.starts_with("╰─┘Core …└─┘a-rather"),
            "the model is cut\n{screen}"
        );
        sh.w.config.part.cpu.info.model = false;
        sh.w.top.current = None;
        assert!(
            sh.text()
                .lines()
                .last()
                .unwrap()
                .contains("┘1.1 GHz up 1d 10h└")
        );
    }

    fn hybrid(sh: &mut Shell<Cpu>) {
        sh.w.groups = vec![
            Group {
                name: "P",
                cpus: vec![0, 1],
            },
            Group {
                name: "E",
                cpus: vec![2, 3, 4, 5],
            },
        ];
        sh.w.cores = vec![0.9, 0.5, 0.1, 0.0, 0.2, 0.1];
        sh.w.core_temps = vec![Some(71.0), Some(66.0), Some(52.0), None, None, Some(55.0)];
        sh.w.loadavg = Some([1.5, 1.55, 1.77]);
        sh.w.detail_clock = Some(2400.0);
    }

    #[test]
    fn more_detail_is_a_column_of_p_and_e_cores_load_and_clock() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w.config.detail = Detail::More;
        hybrid(&mut sh);
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(
            l[1].contains(" P ") && l[1].ends_with("70% 71°│"),
            "{screen}"
        );
        assert!(
            l[2].contains(" E ") && l[2].ends_with("10% 55°│"),
            "{screen}"
        );
        assert!(
            l[3].contains(" cores █▄ ▁▁▂▁"),
            "a bar per core, P apart from E\n{screen}"
        );
        assert!(
            l[4].ends_with("1.5 1.6 1.8│") && l[5].ends_with("2.4 GHz│"),
            "{screen}"
        );
        assert!(
            !sh.w.settings(false).contains(&Setting::PerCore),
            "the column shows them"
        );
    }

    #[test]
    fn the_3d_view_at_more_detail_puts_p_and_e_in_the_top_edge() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w.config.detail = Detail::More;
        sh.w.config.part.cpu.view = View::Shape3d;
        hybrid(&mut sh);
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(l[0].contains("54°  P 70% 71°  E 10% 55°┌"), "{screen}");
        assert!(
            !screen.contains("cores") && !screen.contains("load"),
            "no column\n{screen}"
        );
        sh.w.config.part.cpu.temperature = false;
        assert!(sh.text().contains("P 70%  E 10%┌"));
        sh.w.groups.clear();
        let screen = sh.text();
        assert!(
            screen.contains("cores") && screen.contains("load"),
            "one kind of core: the column\n{screen}"
        );
    }

    #[test]
    fn full_detail_lists_the_top_commands() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w.config.detail = Detail::Full;
        hybrid(&mut sh);
        sh.w.top.list = vec![("rustc".into(), 380.0), ("zed".into(), 12.0)];
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        // 10 inside rows: the graph keeps 7 across the whole width, and the band under it
        // takes 3: the list at the left, the column (P and E first) at the right.
        assert!(
            l[8].starts_with("│ rustc ") && l[8].contains("380%"),
            "{screen}"
        );
        assert!(l[9].starts_with("│ zed "), "{screen}");
        assert!(l[8].contains("P ") && l[9].contains("E "), "{screen}");
        assert!(!l[1].contains("P "), "no column beside the graph\n{screen}");
    }

    #[test]
    fn settings_rows_follow_the_view() {
        let mut sh = shell(SizePreset::Medium, false);
        let rows = |sh: &Shell<Cpu>| sh.w.settings(false);
        assert!(rows(&sh).starts_with(&[
            Setting::Interval,
            Setting::View,
            Setting::Upper,
            Setting::Lower,
            Setting::Detail,
            Setting::PerCore
        ]));
        let children = |sh: &Shell<Cpu>| -> Vec<Setting> {
            let all = rows(sh).into_iter();
            all.filter(|s| sh.w.row(*s).child).collect()
        };
        assert_eq!(
            children(&sh),
            [Setting::Upper, Setting::Lower, Setting::PerCore]
        );
        assert!(rows(&sh).ends_with(&[Setting::Model, Setting::Clock, Setting::Uptime]));
        sh.w.change(Setting::View, 1, &mut sh.cx);
        assert_eq!(sh.w.config.part.cpu.view, View::Grid);
        assert!(rows(&sh).starts_with(&[
            Setting::Interval,
            Setting::View,
            Setting::Graph,
            Setting::Detail,
            Setting::Spike
        ]));
        assert_eq!(children(&sh), [Setting::Graph]);
        sh.w.config.part.cpu.view = View::Shape3d;
        let all = rows(&sh);
        let view = all.iter().position(|s| *s == Setting::View).unwrap();
        let detail = all.iter().position(|s| *s == Setting::Detail).unwrap();
        assert!(detail > view + 1, "the 3D rows sit between");
        assert_eq!(children(&sh), all[view + 1..detail], "all under View");
        sh.w.config.part.cpu.view = View::Grid;
        sh.w.change(Setting::View, 1, &mut sh.cx);
        assert!(rows(&sh).contains(&Setting::PerCore) && !rows(&sh).contains(&Setting::Upper));
        sh.w.change(Setting::Lower, -1, &mut sh.cx);
        assert_eq!(sh.w.row(Setting::Lower).kind, Kind::Value("iowait".into()));
        assert_eq!(sh.w.row(Setting::Clock).kind, Kind::Value("off".into()));
    }

    #[test]
    fn any_size_draws() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w.push(load(0.9, &[1.0; 16]), Instant::now());
        sh.w.top.current = Some(("a-very-long-process-name".into(), 1600.0));
        sh.w.model = Some("Core Ultra X9 388H".into());
        sh.w.clock = Some(4000.0);
        sh.w.config.part.cpu.info.model = true;
        sh.w.config.part.cpu.info.clock = true;
        sh.w.config.part.cpu.lower = Field::System;
        for view in View::ALL {
            sh.w.config.part.cpu.view = *view;
            for cols in 1..90 {
                for rows in [1, 2, 3, 4, 5, 8, 12, 18, 30] {
                    (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, rows);
                    sh.text();
                }
            }
        }
    }

    #[test]
    fn at_the_default_size_mirror_and_grid_fit() {
        let mut sh = shell(SizePreset::Medium, true);
        (sh.cx.grid.cols, sh.cx.grid.rows) = sh.w.config.panel_cells();
        let now = Instant::now();
        let cores: Vec<f64> = (0..16).map(|i| i as f64 / 15.0).collect();
        for i in 0..100 {
            sh.w.push(load((i % 10) as f64 / 10.0, &cores), now);
        }
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert_eq!(l.len(), 8);
        assert!(
            l[2].contains('⣿') && l[4].contains('⣿'),
            "both halves\n{screen}"
        );
        sh.w.config.part.cpu.view = View::Grid;
        let screen = sh.text();
        assert_eq!(
            screen.matches('%').count(),
            16 + 1,
            "16 tiles + the top edge\n{screen}"
        );
        assert!(screen.contains("100%"), "{screen}");
    }
}

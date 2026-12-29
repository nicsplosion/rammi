//! The gpu box on rammi::shell. The graph view (the default), busy alone:
//!
//!   ╭─┐gpu┌──────────────────────┐14% 2.1 GHz┌────╮
//!   │                              ⢀⣴⣦⡀          │
//!   │                             ⣰⣿⣿⣿⣷⡀         │
//!   │                           ⢀⣾⣿⣿⣿⣿⣿⣷⣄        │
//!   │⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣠⣤⣤⣴⣶⣶⣾⣿⣿⣿⣿⣿⣿⣿⣿⣷⣶⣦⣤⣤⣀⣀⣀⣀⣀⣀│
//!   ╰─┘Arc B390└──────────────────────┘mpv 34%└─╯
//!
//! The mirror view grows busy up from a centre line and the clock (or power) down.
//! The engines view gives each engine a band (`render ⣿⣿⣿⣿ 13%`).
//!
//! More detail (`detail::Detail`) adds a column beside the graph: the clock of its highest,
//! the memory the GPU's clients hold, temperature and power where the card has them, the
//! limits holding the clock down, and a meter per engine. The gpu box has no full level.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

use rammi::colors::{Names, cycle};
use rammi::list::Row;
use rammi::shell::{Cx, Draw, Tx, Widget};
use ratatui::buffer::Buffer;
use ratatui::layout::{Margin, Rect};
use ratatui::style::Style;

use super::card;
use super::fdinfo::engine_label;
use super::load::{GpuSampler, Reading};
use super::{GpuConfig, Lower, SPIKES, View};
use crate::common::{self, on_off};
use crate::config::{INTERVALS_MS, SizePreset, interval_label};
use crate::detail::{self, Bar, Detail, Line, Want};
use crate::edge;
use crate::graph::{self, Scale};
use crate::history::{History, SAMPLES, wave};
use crate::sample::Every;
use crate::units;

/// Samples kept: wider than any graph (two per column).
const HISTORY: usize = 1024;
/// The least top of the power scale, W.
const WATTS_FLOOR: f64 = 5.0;
/// The detail levels the gpu box has.
const DETAILS: &[Detail] = &[Detail::Simple, Detail::More];
/// The detail column: its least and full width; the simple graph fills the medium box.
const COLUMN: Want = Want {
    min: 22,
    full: 32,
    reference: 44,
};
/// Engines in the order they're listed.
const ENGINE_ORDER: [&str; 5] = ["render", "compute", "copy", "video", "enhance"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Size,
    Interval,
    View,
    Detail,
    Lower,
    Graph,
    Spike,
    Sensors,
    Model,
}

pub struct GpuWidget {
    pub config: GpuConfig,
    sampler: Option<GpuSampler>,
    /// Filled by `sample`: drawn as a card with every sensor, whatever the machine has.
    sampled: bool,
    /// The driver of a card systm can't read (nvidia's own), shown in place of a graph.
    unsupported: Option<String>,
    every: Every,
    busy: History,
    /// The clock, of its highest.
    freq: History,
    watts: History,
    engines: BTreeMap<String, History>,
    pub reading: Reading,
    model: Option<String>,
}

impl GpuWidget {
    pub fn new(config: GpuConfig) -> GpuWidget {
        let card = card::find(Path::new(card::DRM));
        let model = card.as_ref().and_then(card::Card::model);
        let unsupported = (card.as_ref())
            .filter(|c| !c.supported())
            .map(|c| c.driver.clone());
        let mut w = GpuWidget {
            every: Every::new(config.interval(), Instant::now()),
            config,
            sampler: card.map(GpuSampler::new),
            sampled: false,
            unsupported,
            busy: History::new(HISTORY),
            freq: History::new(HISTORY),
            watts: History::new(HISTORY),
            engines: BTreeMap::new(),
            reading: Reading::default(),
            model,
        };
        let more = w.more();
        if let Some(s) = &mut w.sampler {
            s.read(Instant::now(), more);
        }
        w
    }

    /// More detail is on (a config's `full` counts as more).
    fn more(&self) -> bool {
        self.config.detail != Detail::Simple
    }

    /// The engines with their histories, in `ENGINE_ORDER` (others after, by name).
    fn sorted_engines(&self) -> Vec<(&String, &History)> {
        let mut engines: Vec<_> = self.engines.iter().collect();
        engines.sort_by_key(|(e, _)| {
            let l = engine_label(e);
            (
                ENGINE_ORDER
                    .iter()
                    .position(|&o| o == l)
                    .unwrap_or(ENGINE_ORDER.len()),
                l.to_string(),
            )
        });
        engines
    }

    /// The detail column: clock, memory, temperature, power, throttling, then a meter per
    /// engine (not in the engines view, which shows them already). Rows the card can't
    /// read are left out.
    fn lines(&self, d: &Draw<'_, ()>) -> Vec<Line> {
        let s = d.styles;
        let r = &self.reading;
        let line = |label: &str, bar, value: String| Line {
            label: label.into(),
            label_style: s.soft,
            bar,
            value,
            value_style: s.plain,
        };
        let mut out = Vec::new();
        if let Some((act, max)) = r.freq.filter(|f| f.1 > 0.0) {
            out.push(line("clock", Bar::Meter(act / max), clock_of(act, max)));
        }
        match r.mem {
            Some((used, Some(total))) => out.push(line(
                "mem",
                Bar::Meter(used as f64 / total as f64),
                units::gb_of(used, total),
            )),
            Some((used, None)) => out.push(line("mem", Bar::None, units::bytes(used))),
            None => {}
        }
        if let Some(t) = r.temp {
            out.push(line("temp", Bar::Meter(t / 100.0), format!("{t:.0}°")));
        }
        if let Some(w) = r.watts {
            out.push(match r.power_limit {
                Some(cap) => line("power", Bar::Meter(w / cap), format!("{w:.0}/{cap:.0} W")),
                None => line("power", Bar::None, format!("{w:.0} W")),
            });
        }
        if !r.throttle.is_empty() {
            out.push(line("limit", Bar::None, r.throttle.join(" ")));
        }
        if self.config.part.gpu.view != View::Engines {
            for (engine, hist) in self.sorted_engines() {
                let v = hist.last().unwrap_or(0.0);
                out.push(line(
                    engine_label(engine),
                    Bar::Meter(v),
                    format!("{:.0}%", v * 100.0),
                ));
            }
        }
        out
    }

    pub fn push(&mut self, r: Reading) {
        if let Some(b) = r.busy {
            self.busy.push(b);
        }
        if let Some((act, max)) = r.freq {
            self.freq.push(if max > 0.0 { act / max } else { 0.0 });
        }
        if let Some(w) = r.watts {
            self.watts.push(w);
        }
        for (e, v) in &r.engines {
            (self.engines.entry(e.clone()))
                .or_insert_with(|| History::new(HISTORY))
                .push(*v);
        }
        self.reading = r;
    }

    fn has_power(&self) -> bool {
        self.sampled || self.sampler.as_ref().is_some_and(GpuSampler::has_power)
    }

    fn busy_now(&self) -> bool {
        let spike = self.config.part.gpu.spike;
        spike > 0 && (self.reading.busy).is_some_and(|b| b * 100.0 >= spike as f64)
    }

    /// `14% 2.1 GHz 45° 12 W` for the top edge.
    fn readings(&self, d: &Draw<'_, ()>) -> Vec<(String, Style)> {
        let s = d.styles;
        let r = &self.reading;
        let mut parts = Vec::new();
        if let Some(b) = r.busy {
            // `~`: estimated from the clock, there being no engine counters.
            let tilde = if r.freq_based { "~" } else { "" };
            parts.push((format!("{tilde}{:.0}%", b * 100.0), common::value(d.colors)));
        }
        // 0 while the GPU sleeps (RC6) between frames.
        if let Some((act, _)) = r.freq.filter(|f| f.0 > 0.0) {
            parts.push((units::mhz(act), s.plain));
        }
        if self.config.part.gpu.sensors {
            if let Some(t) = r.temp {
                parts.push((format!("{t:.0}°"), s.plain));
            }
            if let Some(w) = r.watts {
                parts.push((format!("{w:.0} W"), s.plain));
            }
        }
        common::spaced(parts, s.plain)
    }

    fn draw_mirror(&self, buf: &mut Buffer, area: Rect, d: &Draw<'_, ()>) {
        let n = area.width as usize * 2;
        let busy = self.busy.recent(n);
        let power = self.config.part.gpu.lower == Lower::Power && self.has_power();
        if self.reading.freq_based {
            // Busy is the clock already: one shape, mirrored.
            let scales = [Scale::Fixed(1.0); 2];
            graph::draw_mirror(
                buf,
                area,
                &busy,
                &busy,
                scales,
                None,
                d.colors,
                d.styles.soft,
            );
            d.grid(buf, area);
            return;
        }
        let (lower, scale, name) = if power {
            let w = self.watts.recent(n);
            let top = Scale::Auto { floor: WATTS_FLOOR }.top(&w);
            (w, Scale::Fixed(top), "power")
        } else {
            (self.freq.recent(n), Scale::Fixed(1.0), "clock")
        };
        let label = format!("busy ▲▼ {name}");
        let scales = [Scale::Fixed(1.0), scale];
        graph::draw_mirror(
            buf,
            area,
            &busy,
            &lower,
            scales,
            Some(&label),
            d.colors,
            d.styles.soft,
        );
        d.grid(buf, area);
    }
}

impl GpuWidget {
    /// A band per engine, `render ⣿⣿⣿⣿ 13%`: the label at the left, the engine's own graph,
    /// its % at the right; the bands share the rows evenly (spare rows split above and
    /// below). False when they don't fit.
    fn draw_engines(&self, buf: &mut Buffer, area: Rect, d: &Draw<'_, ()>) -> bool {
        let n = self.engines.len() as u16;
        let label_w = (self.engines.keys())
            .map(|e| engine_label(e).len() as u16)
            .max()
            .unwrap_or(0);
        const PCT_W: u16 = 4;
        if n == 0 || n > area.height || area.width < label_w + PCT_W + 4 {
            return false;
        }
        let band = area.height / n;
        let y0 = area.y + (area.height - band * n) / 2;
        let colors = d.colors;
        for (i, (engine, hist)) in self.sorted_engines().into_iter().enumerate() {
            let y = y0 + i as u16 * band;
            let v = hist.last().unwrap_or(0.0);
            buf.set_string(area.x, y, engine_label(engine), d.styles.dim);
            let pct = format!("{:>4}", format!("{:.0}%", v * 100.0));
            let style = Style::new().fg(rammi::color::color(colors.gradient_at(v)));
            buf.set_string(area.right() - PCT_W, y, &pct, style);
            let g = Rect {
                x: area.x + label_w + 1,
                y,
                width: area.width - label_w - PCT_W - 2,
                height: band,
            };
            let values = hist.recent(g.width as usize * 2);
            graph::draw(
                buf,
                g,
                &values,
                self.config.graph,
                Scale::Fixed(1.0),
                colors,
            );
            d.grid(buf, g);
        }
        true
    }
}

impl Widget for GpuWidget {
    type Msg = ();
    type Action = ();
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: Some("Value"),
        alarm: None,
        gradient: Some("Graph"),
    };

    common::config_plumbing!();

    fn start(&mut self, _tx: Tx<()>) {}

    fn sample(&mut self) {
        self.sampled = true;
        (self.busy, self.freq) = (History::new(HISTORY), History::new(HISTORY));
        self.watts = History::new(HISTORY);
        self.engines.clear();
        for i in 0..SAMPLES {
            let engines: BTreeMap<String, f64> = ["rcs", "ccs", "bcs", "vcs", "vecs"]
                .iter()
                .enumerate()
                .map(|(k, e)| {
                    let v = wave(i, 0.7 + k as f64 * 2.1) / (1 + k) as f64;
                    (e.to_string(), v)
                })
                .collect();
            let busy = engines.values().copied().fold(0.0, f64::max);
            self.push(Reading {
                busy: Some(busy),
                engines,
                freq: Some((2500.0 * (0.3 + 0.7 * wave(i, 3.1)), 2500.0)),
                watts: Some(4.0 + 24.0 * busy),
                temp: Some(44.0 + 22.0 * busy),
                top: Some(("kitty".into(), busy * 0.8)),
                mem: Some((3 << 29, Some(8 << 30))),
                power_limit: Some(45.0),
                ..Reading::default()
            });
        }
        self.model = Some("Arc B580".into());
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, ()>) {
        let s = d.styles;
        let parts = self.readings(d);
        common::frame(buf, area, "gpu", &parts, s);
        let inside = area.inner(Margin::new(1, 1));
        if inside.is_empty() {
            return;
        }
        if self.sampler.is_none() && !self.sampled {
            common::centred(buf, inside, "no GPU found", s.soft);
            return;
        }
        if let Some(driver) = self.unsupported.as_ref().filter(|_| !self.sampled) {
            let text = format!("{driver} driver: not supported");
            common::centred(buf, inside, &text, s.soft);
            return;
        }
        let inside = if self.more() {
            let (graph, column) = detail::side(inside, COLUMN);
            if let Some(column) = column {
                detail::draw_lines(buf, column, &self.lines(d), d.colors, s.soft);
            }
            graph
        } else {
            inside
        };
        let gpu = &self.config.part.gpu;
        let mut graph_view = gpu.view == View::Graph;
        match gpu.view {
            View::Mirror => self.draw_mirror(buf, inside, d),
            View::Engines => graph_view = !self.draw_engines(buf, inside, d),
            View::Graph => {}
        }
        if graph_view {
            let values = self.busy.recent(inside.width as usize * 2);
            graph::draw(
                buf,
                inside,
                &values,
                self.config.graph,
                Scale::Fixed(1.0),
                d.colors,
            );
            d.grid(buf, inside);
        }

        let top = (self.busy_now())
            .then_some(self.reading.top.as_ref())
            .flatten()
            .map(|(name, share)| format!("{name} {:.0}%", share * 100.0));
        let until = match top {
            Some(text) => edge::bottom(buf, area, &text, s.plain, s),
            None => area.right().saturating_sub(1),
        };
        if gpu.info.model
            && let Some(model) = &self.model
        {
            edge::bottom_left(buf, area, model, s.soft, s, until);
        }
    }

    fn tick(&mut self, _: &mut Cx) {
        let now = Instant::now();
        let more = self.more();
        if self.every.due(now)
            && let Some(s) = &mut self.sampler
        {
            let r = s.read(now, more);
            self.push(r);
        }
    }

    fn settings(&self, panel: bool) -> Vec<Setting> {
        let mut rows = Vec::new();
        if panel {
            rows.push(Setting::Size);
        }
        rows.extend([Setting::Interval, Setting::View]);
        rows.push(match self.config.part.gpu.view {
            View::Mirror => Setting::Lower,
            View::Engines | View::Graph => Setting::Graph,
        });
        rows.extend([
            Setting::Detail,
            Setting::Spike,
            Setting::Sensors,
            Setting::Model,
        ]);
        rows
    }

    fn row(&self, s: Setting) -> Row {
        let c = &self.config;
        let gpu = &c.part.gpu;
        match s {
            Setting::Size => common::row("Size", c.size.name()),
            Setting::Interval => common::row("Interval", interval_label(c.interval_ms)),
            Setting::View => common::row("View", gpu.view.name()),
            Setting::Detail => common::row(
                "Detail",
                if self.more() {
                    Detail::More
                } else {
                    Detail::Simple
                }
                .name(),
            ),
            Setting::Lower => common::row(
                "Lower",
                match (gpu.lower, self.has_power()) {
                    (Lower::Power, false) => "power (no sensor)".to_string(),
                    (l, _) => l.name().to_string(),
                },
            )
            .child(),
            Setting::Graph => common::row("Style", c.graph.name()).child(),
            Setting::Spike => common::row("Top client", common::over(gpu.spike)),
            Setting::Sensors => common::row(
                "Temp, power",
                match (gpu.sensors, self.reading.temp.or(self.reading.watts)) {
                    (false, _) => "off".to_string(),
                    (true, Some(_)) => "on".to_string(),
                    (true, None) => "on (no sensor)".to_string(),
                },
            ),
            Setting::Model => common::row("Model", on_off(gpu.info.model)),
        }
    }

    fn change(&mut self, s: Setting, dir: i8, cx: &mut Cx) {
        let c = &mut self.config;
        let gpu = &mut c.part.gpu;
        match s {
            Setting::Size => {
                c.size = cycle(SizePreset::ALL, c.size, dir);
                cx.fit_panel();
            }
            Setting::Interval => {
                c.interval_ms = cycle(INTERVALS_MS, c.interval_ms, dir);
                self.every.set_period(c.interval(), Instant::now());
            }
            Setting::View => gpu.view = cycle(View::ALL, gpu.view, dir),
            Setting::Detail => {
                let now = match c.detail {
                    Detail::Full => Detail::More,
                    d => d,
                };
                c.detail = cycle(DETAILS, now, dir);
            }
            Setting::Lower => gpu.lower = cycle(Lower::ALL, gpu.lower, dir),
            Setting::Graph => c.graph = cycle(graph::Style::ALL, c.graph, dir),
            Setting::Spike => gpu.spike = cycle(SPIKES, gpu.spike, dir),
            Setting::Sensors => gpu.sensors = !gpu.sensors,
            Setting::Model => gpu.info.model = !gpu.info.model,
        }
    }
}

/// `0.9/2.5G`: the clock and its highest, GHz.
fn clock_of(act: f64, max: f64) -> String {
    format!("{:.1}/{:.1}G", act / 1000.0, max / 1000.0)
}

#[cfg(test)]
mod tests {

    use rammi::host::Host;
    use rammi::shell::Shell;

    use super::*;

    fn shell(with_card: bool) -> Shell<GpuWidget> {
        let config = GpuConfig::default();
        // The layouts below were written for the old medium height.
        let (cols, rows) = (config.panel_cells().0, 10);
        let mut w = GpuWidget::new(config);
        if with_card && w.sampler.is_none() {
            let card = card::Card {
                path: "/nonexistent/card0".into(),
                driver: "xe".into(),
                pdev: "0000:00:02.0".into(),
                pci_id: None,
            };
            w.sampler = Some(GpuSampler::new(card));
        }
        if !with_card {
            w.sampler = None;
        }
        (w.busy, w.freq, w.engines) = (
            History::new(HISTORY),
            History::new(HISTORY),
            BTreeMap::new(),
        );
        w.reading = Reading::default();
        Shell::for_test(w, Host::plain(), cols, rows, None)
    }

    fn reading(busy: f64, act: f64) -> Reading {
        let engines = [("rcs".to_string(), busy), ("vcs".to_string(), busy / 2.0)].into();
        Reading {
            busy: Some(busy),
            engines,
            freq: Some((act, 2500.0)),
            ..Reading::default()
        }
    }

    #[test]
    fn sample_shows_a_card_where_there_is_none() {
        let mut sh = shell(false);
        sh.w.sample();
        sh.w.config.detail = Detail::More;
        for view in View::ALL {
            sh.w.config.part.gpu.view = *view;
            let screen = sh.text();
            assert!(!screen.contains("no GPU"), "{screen}");
            assert!(
                screen.contains('⣿') && screen.contains("power"),
                "{view:?}:\n{screen}"
            );
        }
        assert!(sh.text().contains("render"));
    }

    #[test]
    fn mirror_busy_up_clock_down() {
        let mut sh = shell(true);
        sh.w.config.part.gpu.view = View::Mirror;
        for _ in 0..100 {
            sh.w.push(reading(1.0, 2500.0));
        }
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(l[0].starts_with("╭─┐gpu┌"), "{screen}");
        assert!(l[0].ends_with("┐100% 2.5 GHz┌────╮"), "{screen}");
        assert!(l[5].contains("busy ▲▼ clock"), "{screen}");
        assert!(l[1].ends_with("⣿│") && l[8].ends_with("⣿│"), "{screen}");
    }

    #[test]
    fn freq_based_busy_is_marked() {
        let mut sh = shell(true);
        let mut r = reading(0.4, 1000.0);
        r.freq_based = true;
        sh.w.push(r);
        let screen = sh.text();
        assert!(
            screen.lines().next().unwrap().contains("┐~40% 1.0 GHz┌"),
            "{screen}"
        );
        assert!(!screen.contains('▲'), "{screen}");
    }

    #[test]
    fn engines_get_tiles() {
        let mut sh = shell(true);
        sh.w.config.part.gpu.view = View::Engines;
        for _ in 0..10 {
            sh.w.push(reading(0.5, 2000.0));
        }
        let screen = sh.text();
        assert!(
            screen.contains("render") && screen.contains("50%"),
            "{screen}"
        );
        assert!(
            screen.contains("video") && screen.contains("25%"),
            "{screen}"
        );
    }

    #[test]
    fn top_client_while_busy_and_sensors() {
        let mut sh = shell(true);
        let mut r = reading(0.8, 2000.0);
        r.top = Some(("mpv".into(), 0.34));
        r.temp = Some(51.0);
        r.watts = Some(12.4);
        sh.w.push(r);
        let screen = sh.text();
        assert!(
            screen.lines().last().unwrap().contains("┘mpv 34%└"),
            "{screen}"
        );
        assert!(
            screen
                .lines()
                .next()
                .unwrap()
                .contains("┐80% 2.0 GHz 51° 12 W┌"),
            "{screen}"
        );
        sh.w.change(Setting::Sensors, 1, &mut sh.cx);
        assert!(!sh.text().contains("51°"));
        sh.w.reading.busy = Some(0.2);
        assert!(!sh.text().contains("mpv"), "calm");
    }

    #[test]
    fn no_gpu_says_so() {
        let mut sh = shell(false);
        assert!(sh.text().contains("no GPU found"));
    }

    #[test]
    fn settings_rows_follow_the_view() {
        let mut sh = shell(true);
        assert_eq!(
            sh.w.settings(false)[..4],
            [
                Setting::Interval,
                Setting::View,
                Setting::Graph,
                Setting::Detail
            ]
        );
        assert!(sh.w.row(Setting::Graph).child, "under View");
        assert!(!sh.w.row(Setting::Detail).child);
        sh.w.change(Setting::View, 1, &mut sh.cx);
        assert_eq!(sh.w.settings(false)[2], Setting::Lower);
        assert!(sh.w.row(Setting::Lower).child);
    }

    fn more_reading() -> Reading {
        Reading {
            temp: Some(51.0),
            watts: Some(12.4),
            power_limit: Some(35.0),
            mem: Some((3 << 30, Some(8 << 30))),
            throttle: vec!["pl1".into()],
            ..reading(1.0, 1000.0)
        }
    }

    #[test]
    fn more_detail_is_a_column_of_clock_memory_sensors_and_engines() {
        let mut sh = shell(true);
        sh.w.config.detail = Detail::More;
        for _ in 0..100 {
            sh.w.push(more_reading());
        }
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(
            l[1].contains(" clock  ⣿⣿⣀") && l[1].ends_with("1.0/2.5G│"),
            "{screen}"
        );
        assert!(
            l[2].contains(" mem ") && l[2].ends_with("3.0/8 GB│"),
            "{screen}"
        );
        assert!(
            l[3].contains(" temp ") && l[3].ends_with("51°│"),
            "{screen}"
        );
        assert!(l[4].ends_with("12/35 W│"), "{screen}");
        assert!(
            l[5].contains(" limit ") && l[5].ends_with("pl1│"),
            "{screen}"
        );
        assert!(
            l[6].contains(" render ") && l[6].ends_with("100%│"),
            "{screen}"
        );
        assert!(
            l[7].contains(" video ") && l[7].ends_with("50%│"),
            "{screen}"
        );
        // The graph keeps the left half: 22 of 44 columns.
        assert!(l[8].starts_with("│⣿⣿⣿⣿"), "{screen}");
        assert_eq!(l[8].chars().nth(22), Some('⣿'), "{screen}");
        assert!(!l[8].chars().skip(23).any(|c| c == '⣿'), "{screen}");
    }

    #[test]
    fn more_detail_leaves_out_what_the_card_cannot_read() {
        let mut sh = shell(true);
        sh.w.config.detail = Detail::More;
        let mut r = reading(0.5, 1000.0);
        r.mem = Some((700 << 20, None));
        sh.w.push(r);
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(
            l[2].contains(" mem ") && l[2].ends_with("700 MB│"),
            "{screen}"
        );
        assert!(
            l[3].contains(" render "),
            "no temp, power or limit
{screen}"
        );
        sh.w.config.part.gpu.view = View::Engines;
        assert!(
            !sh.text().lines().nth(3).unwrap().contains(" render  "),
            "the engines view shows them already"
        );
    }

    #[test]
    fn detail_cycles_simple_and_more_only() {
        let mut sh = shell(true);
        sh.w.change(Setting::Detail, 1, &mut sh.cx);
        assert_eq!(sh.w.config.detail, Detail::More);
        sh.w.change(Setting::Detail, 1, &mut sh.cx);
        assert_eq!(sh.w.config.detail, Detail::Simple);
        sh.w.config.detail = Detail::Full;
        assert!(
            matches!(sh.w.row(Setting::Detail).kind, rammi::list::Kind::Value(v) if v == "more")
        );
        sh.w.change(Setting::Detail, 1, &mut sh.cx);
        assert_eq!(sh.w.config.detail, Detail::Simple);
    }

    #[test]
    fn more_detail_at_the_preset_sizes() {
        let mut sh = shell(true);
        sh.w.config.detail = Detail::More;
        for _ in 0..100 {
            sh.w.push(more_reading());
        }
        for (cols, rows) in <super::super::GpuPart as crate::config::Part>::SIZES {
            (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, rows);
            let screen = sh.text();
            assert!(screen.contains(" clock "), "{cols}x{rows}\n{screen}");
            assert!(
                screen
                    .lines()
                    .nth(rows as usize - 2)
                    .unwrap()
                    .starts_with("│⣿"),
                "{cols}x{rows}\n{screen}"
            );
        }
    }

    #[test]
    fn default_is_busy_alone_filling_the_box() {
        let mut sh = shell(true);
        for _ in 0..100 {
            sh.w.push(reading(1.0, 2500.0));
        }
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(l[0].ends_with("┐100% 2.5 GHz┌────╮"), "{screen}");
        assert!(!screen.contains("▲▼"), "{screen}");
        assert!(l[1].ends_with("⣿│") && l[8].ends_with("⣿│"), "{screen}");
    }

    #[test]
    fn any_size_draws() {
        let mut sh = shell(true);
        let mut r = reading(0.9, 2400.0);
        r.top = Some(("a-very-long-client-name".into(), 0.9));
        sh.w.push(r);
        sh.w.model = Some("Arc B390".into());
        sh.w.config.part.gpu.info.model = true;
        for detail in [Detail::Simple, Detail::More] {
            sh.w.config.detail = detail;
            for view in View::ALL {
                sh.w.config.part.gpu.view = *view;
                for cols in 1..90 {
                    for rows in [1, 2, 3, 4, 5, 8, 12, 30] {
                        (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, rows);
                        sh.text();
                    }
                }
            }
        }
    }

    #[test]
    fn at_the_default_size_busy_fills() {
        let mut sh = shell(true);
        (sh.cx.grid.cols, sh.cx.grid.rows) = sh.w.config.panel_cells();
        for i in 0..100 {
            sh.w.push(reading((i % 10) as f64 / 10.0, 2000.0));
        }
        let screen = sh.text();
        assert_eq!(screen.lines().count(), 8);
        assert!(screen.lines().nth(6).unwrap().contains('⣿'), "{screen}");
    }
}

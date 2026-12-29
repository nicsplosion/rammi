//! The battery box on rammi::shell. Discharging:
//!
//!   ╭─┐battery┌───────────────────┐87% ↓ 12 W┌────╮
//!   │⣿⣷⣶⣦⣤⣀                                       │
//!   │⣿⣿⣿⣿⣿⣿⣿⣷⣶⣦⣤⣀⣀                                │
//!   │⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣷⣶⣤⣤⣀⣀                         │
//!   │⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣷⣶⣤⣤⣀⣀⣀⣀⣀              │
//!   │⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣷⣶⣶⣤⣤⣤⣀⣀⣀⣀  │
//!   ╰─────────────────────────────┘2h 41m left└─╯
//!
//! Plugged in and full, the box goes quiet: `100% AC` and one thin line of charge.

use std::path::Path;
use std::time::{Duration, Instant};

use rammi::colors::{Names, cycle};
use rammi::list::Row;
use rammi::shell::{Cx, Draw, Tx, Widget};
use ratatui::buffer::Buffer;
use ratatui::layout::{Margin, Rect};
use ratatui::style::Style;

use super::supply::{self, Battery, Fields, State};
use super::{BatteryConfig, Shows};
use crate::common::{self, on_off};
use crate::config::{INTERVALS_MS, SizePreset, interval_label};
use crate::edge;
use crate::graph::{self, Scale};
use crate::history::{History, SAMPLES, wave};
use crate::sample::Every;
use crate::units;

/// Samples kept: wider than any graph (two per column).
const HISTORY: usize = 1024;
/// The charge graph's step: charge moves slowly, so a column is a minute or two.
const CHARGE_EVERY: Duration = Duration::from_secs(60);
/// The time-left estimate averages the watts over about this long.
const SMOOTH: Duration = Duration::from_secs(30);
/// The least top of the watts scale.
const WATTS_FLOOR: f64 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Size,
    Interval,
    Shows,
    Graph,
    Adapter,
    Health,
}

pub struct BatteryWidget {
    pub config: BatteryConfig,
    every: Every,
    pub battery: Option<Battery>,
    pub on_ac: bool,
    pub adapter: Option<f64>,
    charge: History,
    charge_at: Option<Instant>,
    watts: History,
    /// Watts averaged over `SMOOTH`, and when it was last updated.
    avg: Option<(f64, Instant)>,
}

impl BatteryWidget {
    pub fn new(config: BatteryConfig) -> BatteryWidget {
        let now = Instant::now();
        let mut w = BatteryWidget {
            every: Every::new(config.interval(), now),
            config,
            battery: None,
            on_ac: false,
            adapter: None,
            charge: History::new(HISTORY),
            charge_at: None,
            watts: History::new(HISTORY),
            avg: None,
        };
        let (all, b) = supply::read(Path::new(supply::DIR));
        w.update(&all, b, now);
        w
    }

    pub fn update(&mut self, all: &[Fields], b: Option<Battery>, now: Instant) {
        self.on_ac = supply::on_ac(all);
        self.adapter = supply::adapter_watts(all);
        let Some(b) = b else {
            self.battery = None;
            return;
        };
        if self.charge_at.is_none_or(|t| now >= t + CHARGE_EVERY) {
            self.charge_at = Some(now);
            self.charge.push(b.percent / 100.0);
        }
        let w = b.watts.unwrap_or(0.0);
        self.watts.push(w);
        let changed = self.battery.as_ref().is_none_or(|old| old.state != b.state);
        self.avg = match self.avg {
            Some((avg, at)) if !changed => {
                let k = (now.duration_since(at).as_secs_f64() / SMOOTH.as_secs_f64()).min(1.0);
                Some((avg + (w - avg) * k, now))
            }
            _ => Some((w, now)),
        };
        self.battery = Some(b);
    }

    /// Plugged in with nothing happening.
    fn quiet(&self) -> bool {
        self.on_ac && self.battery.as_ref().is_some_and(Battery::idle)
    }

    /// `2h 41m left`, `1h 5m to full`, `40m to 80%`.
    fn time_label(&self) -> Option<String> {
        let b = self.battery.as_ref()?;
        let secs = supply::time_left(b, self.avg?.0)?;
        let t = units::duration(secs);
        Some(match (b.state, b.limit) {
            (State::Charging, Some(l)) => format!("{t} to {l}%"),
            (State::Charging, None) => format!("{t} to full"),
            _ => format!("{t} left"),
        })
    }

    /// `90 W adapter health 103% 3 cycles`, for the bottom edge's left.
    fn info_label(&self) -> String {
        let want = self.config.part.battery.info;
        let mut parts = Vec::new();
        if want.adapter
            && self.on_ac
            && let Some(w) = self.adapter
        {
            parts.push(format!("{w:.0} W adapter"));
        }
        if want.health
            && let Some(b) = &self.battery
        {
            if let Some(h) = b.health {
                parts.push(format!("health {h:.0}%"));
            }
            if let Some(c) = b.cycles {
                parts.push(format!("{c} cycles"));
            }
        }
        parts.join(" ")
    }

    fn readings(&self, d: &Draw<'_, ()>) -> Vec<(String, Style)> {
        let s = d.styles;
        let Some(b) = &self.battery else {
            return Vec::new();
        };
        let mut parts = vec![(format!("{:.0}%", b.percent), common::value(d.colors))];
        if self.quiet() {
            parts.push(("AC".into(), s.soft));
        } else if let Some(w) = b.watts {
            let arrow = if b.state == State::Charging {
                "↑"
            } else {
                "↓"
            };
            parts.push((format!("{arrow} {w:.0} W"), s.plain));
        }
        common::spaced(parts, s.plain)
    }

    /// One row in the middle of `area`: the charge as a thin bar, the gradient up to it
    /// and dim beyond.
    fn draw_quiet(&self, buf: &mut Buffer, area: Rect, d: &Draw<'_, ()>) {
        let pct = self.battery.as_ref().map_or(0.0, |b| b.percent / 100.0);
        let y = area.y + area.height.saturating_sub(1) / 2;
        let lit = (pct * area.width as f64).round() as u16;
        for i in 0..area.width {
            let f = i as f64 / area.width.max(1) as f64;
            let style = if i < lit {
                Style::new().fg(rammi::color::color(d.colors.gradient_at(f)))
            } else {
                d.styles.dim
            };
            buf.set_string(area.x + i, y, "⠒", style);
        }
    }
}

impl Widget for BatteryWidget {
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
        (self.charge, self.watts) = (History::new(HISTORY), History::new(HISTORY));
        let (mut percent, mut watts) = (0.0, 0.0);
        for i in 0..SAMPLES {
            // Draining and charging in turn, ending on a charge.
            let (level, slope) = (i as f64 * 0.045 + 2.44).sin_cos();
            percent = 55.0 + 35.0 * level;
            watts = if slope > 0.0 {
                18.0 + 30.0 * slope
            } else {
                8.0 + 14.0 * wave(i, 1.0)
            };
            self.charge.push(percent / 100.0);
            self.watts.push(watts);
        }
        self.on_ac = true;
        self.adapter = Some(65.0);
        self.avg = Some((watts, Instant::now()));
        self.battery = Some(Battery {
            name: "BAT0".into(),
            state: State::Charging,
            percent,
            watts: Some(watts),
            wh_now: Some(0.57 * percent),
            wh_full: Some(57.0),
            limit: None,
            health: Some(96.0),
            cycles: Some(212),
        });
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, ()>) {
        let s = d.styles;
        let parts = self.readings(d);
        common::frame(buf, area, "battery", &parts, s);
        let inside = area.inner(Margin::new(1, 1));
        if inside.is_empty() {
            return;
        }
        if self.battery.is_none() {
            common::centred(buf, inside, "no battery", s.soft);
            return;
        }
        if self.quiet() {
            self.draw_quiet(buf, inside, d);
        } else {
            let n = inside.width as usize * 2;
            let (values, scale) = match self.config.part.battery.shows {
                Shows::Charge => (self.charge.recent(n), Scale::Fixed(1.0)),
                Shows::Watts => {
                    let v = self.watts.recent(n);
                    let top = Scale::Auto { floor: WATTS_FLOOR }.top(&v);
                    (v, Scale::Fixed(top))
                }
            };
            graph::draw(buf, inside, &values, self.config.graph, scale, d.colors);
            d.grid(buf, inside);
        }
        let until = match self.time_label().filter(|_| !self.quiet()) {
            Some(text) => edge::bottom(buf, area, &text, s.plain, s),
            None => area.right().saturating_sub(1),
        };
        let info = self.info_label();
        if !info.is_empty() {
            edge::bottom_left(buf, area, &info, s.soft, s, until);
        }
    }

    fn tick(&mut self, _: &mut Cx) {
        let now = Instant::now();
        if self.every.due(now) {
            let (all, b) = supply::read(Path::new(supply::DIR));
            self.update(&all, b, now);
        }
    }

    fn settings(&self, panel: bool) -> Vec<Setting> {
        let mut rows = Vec::new();
        if panel {
            rows.push(Setting::Size);
        }
        rows.extend([
            Setting::Interval,
            Setting::Shows,
            Setting::Graph,
            Setting::Adapter,
            Setting::Health,
        ]);
        rows
    }

    fn row(&self, s: Setting) -> Row {
        let c = &self.config;
        let b = &c.part.battery;
        match s {
            Setting::Size => common::row("Size", c.size.name()),
            Setting::Interval => common::row("Interval", interval_label(c.interval_ms)),
            Setting::Shows => common::row("Graph", b.shows.name()),
            Setting::Graph => common::row("Style", c.graph.name()),
            Setting::Adapter => common::row("Adapter", on_off(b.info.adapter)),
            Setting::Health => common::row("Health", on_off(b.info.health)),
        }
    }

    fn change(&mut self, s: Setting, dir: i8, cx: &mut Cx) {
        let c = &mut self.config;
        let b = &mut c.part.battery;
        match s {
            Setting::Size => {
                c.size = cycle(SizePreset::ALL, c.size, dir);
                cx.fit_panel();
            }
            Setting::Interval => {
                c.interval_ms = cycle(INTERVALS_MS, c.interval_ms, dir);
                self.every.set_period(c.interval(), Instant::now());
            }
            Setting::Shows => b.shows = cycle(Shows::ALL, b.shows, dir),
            Setting::Graph => c.graph = cycle(graph::Style::ALL, c.graph, dir),
            Setting::Adapter => b.info.adapter = !b.info.adapter,
            Setting::Health => b.info.health = !b.info.health,
        }
    }
}

#[cfg(test)]
mod tests {

    use rammi::host::Host;
    use rammi::shell::Shell;

    use super::*;

    fn shell() -> Shell<BatteryWidget> {
        let config = BatteryConfig::default();
        let (cols, rows) = config.panel_cells();
        let mut w = BatteryWidget::new(config);
        (w.battery, w.on_ac, w.adapter, w.avg) = (None, false, None, None);
        (w.charge, w.watts, w.charge_at) = (History::new(HISTORY), History::new(HISTORY), None);
        Shell::for_test(w, Host::plain(), cols, rows, None)
    }

    fn bat(state: State, percent: f64, watts: f64) -> Battery {
        Battery {
            name: "BAT1".into(),
            state,
            percent,
            watts: Some(watts),
            wh_now: Some(percent * 0.8),
            wh_full: Some(80.0),
            health: Some(103.0),
            cycles: Some(3),
            ..Battery::default()
        }
    }

    fn ac() -> Vec<Fields> {
        vec![supply::parse_uevent(
            "POWER_SUPPLY_TYPE=USB\nPOWER_SUPPLY_ONLINE=1\nPOWER_SUPPLY_VOLTAGE_MAX=20000000\nPOWER_SUPPLY_CURRENT_MAX=4500000\n",
        )]
    }

    #[test]
    fn sample_shows_a_charging_battery() {
        let mut sh = shell();
        sh.w.sample();
        for shows in Shows::ALL {
            sh.w.config.part.battery.shows = *shows;
            let screen = sh.text();
            assert!(screen.contains('⣿'), "{shows:?}:\n{screen}");
            assert!(
                screen.contains("65% ↑ 47 W") && screen.contains("to full"),
                "{screen}"
            );
        }
    }

    #[test]
    fn discharging_shows_watts_graph_and_time_left() {
        let mut sh = shell();
        let t0 = Instant::now();
        for i in 0..40 {
            let at = t0 + CHARGE_EVERY * i;
            sh.w.update(
                &[],
                Some(bat(State::Discharging, 90.0 - i as f64, 12.0)),
                at,
            );
        }
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(l[0].starts_with("╭─┐battery┌"), "{screen}");
        assert!(l[0].ends_with("┐51% ↓ 12 W┌────╮"), "{screen}");
        // 40.8 Wh at 12 W.
        assert!(l[7].ends_with("┘3h 24m left└─╯"), "{screen}");
        assert!(
            l[6].contains('⣿') && l[2].contains('⣿'),
            "the charge falls\n{screen}"
        );
        assert!(
            l[1].contains('⣀') && l[1].ends_with(" │"),
            "the top: the oldest, fullest samples only\n{screen}"
        );
    }

    #[test]
    fn plugged_in_and_full_is_quiet() {
        let mut sh = shell();
        sh.w.update(
            &ac(),
            Some(bat(State::NotCharging, 100.0, 0.0)),
            Instant::now(),
        );
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(l[0].ends_with("┐100% AC┌────╮"), "{screen}");
        assert!(l[3].contains("⠒⠒⠒"), "one thin line\n{screen}");
        assert!(
            !screen.contains('⣿') && !screen.contains("left"),
            "{screen}"
        );
        sh.w.config.part.battery.info.adapter = true;
        sh.w.config.part.battery.info.health = true;
        let last = sh.text().lines().last().unwrap().to_string();
        assert!(
            last.contains("┘90 W adapter health 103% 3 cycles└"),
            "{last}"
        );
    }

    #[test]
    fn charging_counts_to_full() {
        let mut sh = shell();
        sh.w.update(
            &ac(),
            Some(bat(State::Charging, 50.0, 40.0)),
            Instant::now(),
        );
        let screen = sh.text();
        assert!(
            screen.lines().next().unwrap().contains("┐50% ↑ 40 W┌"),
            "{screen}"
        );
        assert!(screen.contains("┘1h 0m to full└"), "{screen}");
        sh.w.config.part.battery.shows = Shows::Watts;
        assert!(sh.text().contains('⢸'), "one sample so far");
    }

    #[test]
    fn watts_are_smoothed_for_the_estimate() {
        let mut sh = shell();
        let t0 = Instant::now();
        sh.w.update(&[], Some(bat(State::Discharging, 50.0, 10.0)), t0);
        sh.w.update(
            &[],
            Some(bat(State::Discharging, 50.0, 40.0)),
            t0 + SMOOTH / 6,
        );
        let avg = sh.w.avg.unwrap().0;
        assert!(
            (avg - 15.0).abs() < 1e-9,
            "a spike moves it a little: {avg}"
        );
        sh.w.update(
            &ac(),
            Some(bat(State::Charging, 50.0, 30.0)),
            t0 + SMOOTH / 3,
        );
        assert_eq!(sh.w.avg.unwrap().0, 30.0, "a new state starts over");
    }

    #[test]
    fn no_battery_says_so() {
        let mut sh = shell();
        sh.w.update(&[], None, Instant::now());
        assert!(sh.text().contains("no battery"));
    }

    #[test]
    fn any_size_draws() {
        let mut sh = shell();
        sh.w.config.part.battery.info.health = true;
        for b in [
            bat(State::Discharging, 30.0, 15.0),
            bat(State::Full, 100.0, 0.0),
        ] {
            sh.w.update(&ac(), Some(b), Instant::now());
            for cols in 1..90 {
                for rows in [1, 2, 3, 4, 5, 8, 12] {
                    (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, rows);
                    sh.text();
                }
            }
        }
    }
}

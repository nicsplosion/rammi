//! The info box on rammi::shell:
//!
//!   ╭─┐info┌──────────────────────────────────╮
//!   │  kernel                    6.19.14-arch1-1 │
//!   │  uptime                             5h 12m │
//!   │  shell                                fish │
//!   │  mem                            3.0/8 GB │
//!   │  pkgs                                  873 │
//!   │  user                                 alex │
//!   │  host                                  box │
//!   │  distro                         Arch Linux │
//!   ╰────────────────────────────────────────────╯
//!
//! With `live`, cpu (load and temperature), gpu, net (down and up) and battery follow,
//! their numbers in the accent colour; wide puts them in a second column.

use std::path::Path;
use std::time::{Duration, Instant};

use rammi::colors::{Names, cycle};
use rammi::frame::cut;
use rammi::list::Row;
use rammi::shell::{Cx, Draw, Tx, Widget};
use ratatui::buffer::Buffer;
use ratatui::layout::{Margin, Rect};
use ratatui::style::Style;
use unicode_width::UnicodeWidthStr;

use super::facts;
use super::{InfoConfig, Line};
use crate::battery::supply::{self, Battery, State};
use crate::common::{self, on_off};
use crate::config::{INTERVALS_MS, SizePreset, interval_label};
use crate::cpu::stat::{Stat, StatSampler};
use crate::cpu::temp::{self, Sensor};
use crate::gpu::card;
use crate::gpu::load::GpuSampler;
use crate::mem::meminfo::Mem;
use crate::net::dev::{self, RateSampler, Rates};
use crate::net::route;
use crate::sample::Every;
use crate::units;

/// The package count changes rarely and costs a directory walk.
const PACKAGES_EVERY: Duration = Duration::from_secs(60);
/// The default route can change (wired plugged in, wifi dropped).
const IFACE_EVERY: Duration = Duration::from_secs(10);
/// Reading the GPU's clients costs more than the rest together (see the gpu box).
const GPU_EVERY: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Size,
    Interval,
    Live,
    Icons,
    Line(Line),
}

/// What doesn't change while the box runs, and the package count.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub kernel: Option<String>,
    pub shell: Option<String>,
    pub user: Option<String>,
    pub host: Option<String>,
    pub distro: Option<String>,
    pub packages: Option<usize>,
}

impl Facts {
    pub fn read() -> Facts {
        Facts {
            kernel: facts::kernel(),
            shell: facts::shell(),
            user: facts::user(),
            host: facts::host(),
            distro: facts::distro(),
            packages: facts::packages(),
        }
    }
}

/// A custom-sized box this wide inside puts the readings beside the facts.
const SPLIT_W: u16 = 70;

/// One row: icon, label, and its value (`–` when unknown) in plain text or the accent.
struct Item {
    icon: &'static str,
    line: Line,
    value: Option<String>,
    hot: bool,
}

fn item(icon: &'static str, line: Line, value: Option<String>) -> Item {
    Item {
        icon,
        line,
        value,
        hot: false,
    }
}

pub struct InfoWidget {
    pub config: InfoConfig,
    every: Every,
    pub facts: Facts,
    packages_at: Instant,
    pub uptime: Option<f64>,
    pub mem: Option<Mem>,
    stat: StatSampler,
    sensor: Option<Sensor>,
    /// Load 0-1 and °C.
    pub cpu: Option<(f64, Option<f64>)>,
    gpu: Option<GpuSampler>,
    gpu_at: Option<Instant>,
    pub gpu_busy: Option<f64>,
    net: RateSampler,
    iface: Option<String>,
    iface_at: Option<Instant>,
    pub rates: Option<Rates>,
    pub battery: Option<Battery>,
    pub on_ac: bool,
}

impl InfoWidget {
    pub fn new(config: InfoConfig) -> InfoWidget {
        let now = Instant::now();
        let mut w = InfoWidget {
            every: Every::new(config.interval(), now),
            config,
            facts: Facts::read(),
            packages_at: now,
            uptime: None,
            mem: None,
            stat: StatSampler::default(),
            sensor: temp::find_default(),
            cpu: None,
            gpu: card::find(Path::new(card::DRM)).map(GpuSampler::new),
            gpu_at: None,
            gpu_busy: None,
            net: RateSampler::default(),
            iface: None,
            iface_at: None,
            rates: None,
            battery: None,
            on_ac: false,
        };
        w.read(now);
        w
    }

    fn read(&mut self, now: Instant) {
        self.uptime = crate::cpu::info::uptime();
        self.mem = Mem::read();
        if now >= self.packages_at + PACKAGES_EVERY {
            self.packages_at = now;
            self.facts.packages = facts::packages();
        }
        if !self.config.part.info.live {
            return;
        }
        if let Some(cur) = Stat::read() {
            let t = self.sensor.as_ref().and_then(Sensor::read);
            if let Some(load) = self.stat.update(cur) {
                self.cpu = Some((load.total, t));
            }
        }
        if let Some(g) = &mut self.gpu
            && self.gpu_at.is_none_or(|t| now >= t + GPU_EVERY)
        {
            self.gpu_at = Some(now);
            self.gpu_busy = g.read(now, false).busy;
        }
        let all = dev::read();
        if self.iface_at.is_none_or(|t| now >= t + IFACE_EVERY) {
            self.iface_at = Some(now);
            let names: Vec<String> = all.iter().map(|(n, _)| n.clone()).collect();
            self.iface = route::auto(&names);
        }
        self.rates = self.iface.as_deref().and_then(|name| {
            let cur = dev::find(&all, name)?;
            self.net.update(name, cur, now)
        });
        let (supplies, b) = supply::read(Path::new(supply::DIR));
        self.on_ac = supply::on_ac(&supplies);
        self.battery = b;
    }

    fn facts_items(&self) -> Vec<Item> {
        let f = &self.facts;
        vec![
            item("\u{f013}", Line::Kernel, f.kernel.clone()),
            item("\u{f017}", Line::Uptime, self.uptime.map(units::duration)),
            item("\u{f120}", Line::Shell, f.shell.clone()),
            item(
                "\u{f2db}",
                Line::Mem,
                self.mem.map(|m| units::gb_of(m.used(), m.total)),
            ),
            item("\u{f187}", Line::Pkgs, f.packages.map(|n| n.to_string())),
            item("\u{f007}", Line::User, f.user.clone()),
            item("\u{f108}", Line::Host, f.host.clone()),
            item("\u{f17c}", Line::Distro, f.distro.clone()),
        ]
    }

    fn live_items(&self) -> Vec<Item> {
        let hot = |icon, line, value: Option<String>| Item {
            icon,
            line,
            value,
            hot: true,
        };
        let cpu = self.cpu.map(|(load, t)| match t {
            Some(t) => format!("{:.0}% {t:.0}°", load * 100.0),
            None => format!("{:.0}%", load * 100.0),
        });
        let gpu = self.gpu_busy.map(|b| format!("{:.0}%", b * 100.0));
        let net = self
            .rates
            .map(|r| format!("↓ {} ↑ {}", units::rate(r.down), units::rate(r.up)));
        let bat = self.battery.as_ref().map(|b| {
            if self.on_ac && b.idle() {
                format!("{:.0}% AC", b.percent)
            } else {
                let arrow = if b.state == State::Charging {
                    "↑"
                } else {
                    "↓"
                };
                match b.watts {
                    Some(w) => format!("{:.0}% {arrow} {w:.0} W", b.percent),
                    None => format!("{:.0}%", b.percent),
                }
            }
        });
        vec![
            hot("\u{f0e4}", Line::Cpu, cpu),
            hot("\u{f26c}", Line::Gpu, gpu),
            hot("\u{f1eb}", Line::Net, net),
            hot("\u{f240}", Line::Battery, bat),
        ]
    }

    /// Rows top-down in `area`, one item a row, values flush right.
    fn draw_items(&self, buf: &mut Buffer, area: Rect, items: &[Item], d: &Draw<'_, ()>) {
        let s = d.styles;
        let icons = self.config.part.info.icons;
        let accent = Style::new().fg(rammi::color::color(d.colors.accent));
        for (i, it) in items.iter().take(area.height as usize).enumerate() {
            let y = area.y + i as u16;
            let mut x = area.x + 1;
            if icons {
                buf.set_string(x, y, it.icon, accent);
                x += 2;
            }
            let label = it.line.name();
            buf.set_string(x, y, label, s.soft);
            let label_end = x + label.width() as u16;
            let end = area.right().saturating_sub(1);
            let room = end.saturating_sub(label_end + 2) as usize;
            let (text, style) = match &it.value {
                Some(v) if it.hot => (cut(v, room), common::value(d.colors)),
                Some(v) => (cut(v, room), s.plain),
                None => ("–".to_string(), s.dim),
            };
            let w = text.width() as u16;
            buf.set_string(end.saturating_sub(w), y, &text, style);
        }
    }
}

impl Widget for InfoWidget {
    type Msg = ();
    type Action = ();
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: Some("Values"),
        alarm: None,
        gradient: None,
    };

    common::config_plumbing!();

    fn start(&mut self, _tx: Tx<()>) {}

    fn sample(&mut self) {
        self.facts = Facts {
            kernel: Some("6.12.4-arch1-1".into()),
            shell: Some("fish".into()),
            user: Some("nicsplosion".into()),
            host: Some("workstation".into()),
            distro: Some("Arch Linux".into()),
            packages: Some(1204),
        };
        const GIB: u64 = 1 << 30;
        self.uptime = Some(18_720.0);
        self.mem = Some(Mem {
            total: 32 * GIB,
            available: 139 * GIB / 10,
            free: 9 * GIB,
            cache: 11 * GIB,
            swap_total: 8 * GIB,
            swap_free: 7 * GIB,
        });
        self.cpu = Some((0.23, Some(54.0)));
        self.gpu_busy = Some(0.14);
        self.rates = Some(Rates {
            down: 2.4e6,
            up: 1.8e5,
        });
        self.on_ac = false;
        self.battery = Some(Battery {
            name: "BAT0".into(),
            state: State::Discharging,
            percent: 82.0,
            watts: Some(11.0),
            wh_now: Some(46.7),
            wh_full: Some(57.0),
            limit: None,
            health: None,
            cycles: None,
        });
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, ()>) {
        common::frame(buf, area, "info", &[], d.styles);
        let inside = area.inner(Margin::new(1, 1));
        if inside.is_empty() {
            return;
        }
        let show = |items: Vec<Item>| -> Vec<Item> {
            let info = &self.config.part.info;
            items.into_iter().filter(|i| info.shows(i.line)).collect()
        };
        let facts = show(self.facts_items());
        let readings = show(self.live_items());
        // Two columns when wide, or when a custom size has the room.
        let beside = match self.config.size {
            SizePreset::Wide => true,
            SizePreset::Custom => inside.width >= SPLIT_W,
            _ => false,
        };
        if beside && !facts.is_empty() && !readings.is_empty() {
            let left = inside.width / 2;
            let a = Rect {
                width: left,
                ..inside
            };
            let b = Rect {
                x: inside.x + left + 1,
                width: inside.width - left - 1,
                ..inside
            };
            self.draw_items(buf, a, &facts, d);
            self.draw_items(buf, b, &readings, d);
        } else {
            let mut all = facts;
            all.extend(readings);
            self.draw_items(buf, inside, &all, d);
        }
    }

    fn tick(&mut self, _: &mut Cx) {
        let now = Instant::now();
        if self.every.due(now) {
            self.read(now);
        }
    }

    fn settings(&self, panel: bool) -> Vec<Setting> {
        let mut rows = Vec::new();
        if panel {
            rows.push(Setting::Size);
        }
        rows.push(Setting::Interval);
        rows.push(Setting::Icons);
        rows.extend(Line::FACTS.iter().map(|l| Setting::Line(*l)));
        rows.push(Setting::Live);
        if self.config.part.info.live {
            rows.extend(Line::LIVE.iter().map(|l| Setting::Line(*l)));
        }
        rows
    }

    fn row(&self, s: Setting) -> Row {
        let c = &self.config;
        let i = &c.part.info;
        match s {
            Setting::Size => common::row("Size", c.size.name()),
            Setting::Interval => common::row("Interval", interval_label(c.interval_ms)),
            Setting::Live => common::row("Live", on_off(i.live)),
            Setting::Icons => common::row("Icons", on_off(i.icons)),
            Setting::Line(l) => {
                let row = common::row(l.title(), on_off(i.shows(l)));
                if Line::LIVE.contains(&l) {
                    row.child()
                } else {
                    row
                }
            }
        }
    }

    fn change(&mut self, s: Setting, dir: i8, cx: &mut Cx) {
        let c = &mut self.config;
        match s {
            Setting::Size => {
                c.size = cycle(SizePreset::ALL, c.size, dir);
                cx.fit_panel();
            }
            Setting::Interval => {
                c.interval_ms = cycle(INTERVALS_MS, c.interval_ms, dir);
                self.every.set_period(c.interval(), Instant::now());
            }
            Setting::Live => {
                c.part.info.live = !c.part.info.live;
                cx.fit_panel();
                self.read(Instant::now());
            }
            Setting::Icons => c.part.info.icons = !c.part.info.icons,
            Setting::Line(l) => {
                c.part.info.toggle(l);
                cx.fit_panel();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rammi::host::Host;
    use rammi::shell::Shell;

    use super::*;

    fn shell(live: bool, size: SizePreset) -> Shell<InfoWidget> {
        let mut config = InfoConfig::default();
        config.part.info.live = live;
        config.size = size;
        let (cols, rows) = config.panel_cells();
        let mut w = InfoWidget::new(config);
        w.facts = Facts {
            kernel: Some("6.1.0-test".into()),
            shell: Some("fish".into()),
            user: Some("alex".into()),
            host: Some("box".into()),
            distro: Some("Arch Linux".into()),
            packages: Some(873),
        };
        w.uptime = Some(5.0 * 3600.0 + 12.0 * 60.0);
        w.mem = None;
        w.cpu = Some((0.12, Some(48.0)));
        w.gpu_busy = None;
        w.rates = Some(Rates {
            down: 2900.0,
            up: 1800.0,
        });
        (w.battery, w.on_ac) = (None, false);
        Shell::for_test(w, Host::plain(), cols, rows, None)
    }

    #[test]
    fn facts_with_values_flush_right() {
        let mut sh = shell(false, SizePreset::Medium);
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert_eq!(l.len(), 10, "{screen}");
        assert!(l[0].starts_with("╭─┐info┌"), "{screen}");
        assert!(
            l[1].contains("kernel") && l[1].ends_with("6.1.0-test │"),
            "{screen}"
        );
        assert!(l[2].ends_with("5h 12m │"), "{screen}");
        assert!(
            l[4].contains("mem") && l[4].ends_with("– │"),
            "unknown\n{screen}"
        );
        assert!(l[8].ends_with("Arch Linux │"), "{screen}");
        assert!(l[1].contains('\u{f013}'), "an icon\n{screen}");
        sh.w.config.part.info.icons = false;
        let screen = sh.text();
        assert!(
            screen.lines().nth(1).unwrap().starts_with("│ kernel"),
            "{screen}"
        );
    }

    #[test]
    fn sample_replaces_every_fact_and_reading() {
        let mut sh = shell(true, SizePreset::Medium);
        sh.w.facts = Facts::default();
        sh.w.sample();
        let screen = sh.text();
        assert!(
            screen.contains("nicsplosion") && screen.contains("workstation"),
            "{screen}"
        );
        assert!(!screen.contains('–'), "nothing left unknown\n{screen}");
    }

    #[test]
    fn each_line_can_be_hidden() {
        let mut sh = shell(true, SizePreset::Medium);
        assert!(sh.w.settings(false).contains(&Setting::Line(Line::Gpu)));
        sh.w.config.part.info.hide = vec![Line::Kernel, Line::Gpu];
        let screen = sh.text();
        assert!(
            !screen.contains("kernel") && !screen.contains("gpu"),
            "{screen}"
        );
        assert!(
            screen.lines().nth(1).unwrap().contains("uptime"),
            "the rest move up\n{screen}"
        );
        // Wide with no readings left: the facts take the whole width.
        let mut sh = shell(true, SizePreset::Wide);
        sh.w.config.part.info.hide = Line::LIVE.to_vec();
        let screen = sh.text();
        assert!(
            screen.lines().nth(1).unwrap().ends_with("6.1.0-test │"),
            "{screen}"
        );
    }

    #[test]
    fn live_adds_readings_below_or_beside() {
        let mut sh = shell(true, SizePreset::Medium);
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert_eq!(l.len(), 14, "{screen}");
        assert!(
            l[9].contains("cpu") && l[9].ends_with("12% 48° │"),
            "{screen}"
        );
        assert!(l[10].ends_with("– │"), "no gpu\n{screen}");
        assert!(l[11].ends_with("↓ 2.9 KB/s ↑ 1.8 KB/s │"), "{screen}");
        let mut sh = shell(true, SizePreset::Wide);
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert_eq!(l.len(), 10, "{screen}");
        assert!(l[1].contains("kernel") && l[1].contains("cpu"), "{screen}");
    }
}

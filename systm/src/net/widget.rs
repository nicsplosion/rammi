//! The net box on rammi::shell:
//!
//!   ╭─┐net┌────────────┐↓ 12 MB/s ↑ 0.4 MB/s┌────╮
//!   │20M                          ⢀⣀⣴⣿⣿⣦⡀        │
//!   │                       ⣀⣤⣶⣾⣿⣿⣿⣿⣿⣿⣿⣿⣿⣷⣄⣀⣀⣀⣀  │
//!   │⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣠⣴⣾⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿│
//!   │⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠛⠛⠿⠿⠿⠿⠿⠛⠛⠛⠛⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉⠉│
//!   │1M                                          │
//!   ╰─┘wlan0 203.0.113.227└──────┘Home -43 dBm└──╯
//!
//! Download grows up in the scheme's gradient, upload down in its complement (the hue turned
//! half way round), so the two read apart; the rates in the top edge take their half's
//! color. The scale is logarithmic by default (1 KB/s to each half's peak), so a trickle
//! keeps its shape beside a burst; the dim numbers are each half's top.
//!
//! More detail (`detail::Detail`) adds btop's numbers in a column beside the graph: per
//! direction the rate now (a meter of its peak), the peak since the box began watching the
//! interface and the total since boot; then the interface's address and gateway. Full
//! detail adds the established TCP connections to the column and a row per interface under
//! the graph, each with a sparkline of its traffic.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use rammi::colors::{Names, cycle};
use rammi::list::Row;
use rammi::shell::{Cx, Draw, Tx, Widget};
use ratatui::buffer::Buffer;
use ratatui::layout::{Margin, Rect};

use super::dev::{self, Counters, RateSampler, Rates};
use super::info::{self, Wifi};
use super::{AUTO, NetConfig, ScaleMode, Upload, route};
use crate::common::{self, on_off};
use crate::config::{INTERVALS_MS, SizePreset, interval_label};
use crate::detail::{self, Bar, Detail, Line, Want};
use crate::edge;
use crate::graph::{self, Scale};
use crate::history::{History, SAMPLES, wave};
use crate::sample::Every;
use crate::units;

/// How long the first `ip`/`iw` lookup may hold the panel up.
const FIRST_LOOKUP: Duration = Duration::from_millis(250);

/// Samples kept: wider than any graph (two per column).
const HISTORY: usize = 1024;
/// The default route is looked at again this often, to follow docking.
const ROUTE_EVERY: Duration = Duration::from_secs(3);
/// The least top of a scale, bytes/s: an idle link stays near the line.
const FLOOR: f64 = 10e3;
/// The log scale's bottom, bytes/s.
const LOG_BOTTOM: f64 = 1e3;
/// The detail column: its least and full width; the simple graph fills the medium box.
const COLUMN: Want = Want {
    min: 22,
    full: 32,
    reference: 44,
};
/// Interfaces listed at full detail, at most.
const LIST: usize = 5;
/// The medium box's graph height: the list's reference.
const LIST_REFERENCE: u16 = 6;
/// Samples of each listed interface's traffic kept for its sparkline.
const SPARK: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Size,
    Interval,
    Detail,
    Interface,
    Scale,
    Log,
    Upload,
    Name,
    Ip,
    Wifi,
}

pub struct NetWidget {
    pub config: NetConfig,
    sampler: RateSampler,
    down: History,
    up: History,
    pub last: Option<Rates>,
    every: Every,
    /// Interfaces in /proc/net/dev at the last sample, lo left out.
    names: Vec<String>,
    pub iface: Option<String>,
    route_at: Option<Instant>,
    pub ip: Option<String>,
    pub wifi: Option<Wifi>,
    info_at: Option<Instant>,
    /// `ip` and `iw` running for the interface, until they answer.
    lookup: Option<info::Lookup>,
    /// More detail: the interface's counters (totals since boot), its peak rates since it
    /// was picked, and its gateway.
    pub counters: Option<Counters>,
    pub peak: Rates,
    pub gateway: Option<String>,
    /// Full detail: every interface's counters at the last sample, the up interfaces (looked
    /// at every `ROUTE_EVERY`), each one's rates and traffic history, and the established
    /// TCP connections.
    all_prev: Option<(HashMap<String, Counters>, Instant)>,
    up_ifaces: Option<Vec<String>>,
    up_at: Option<Instant>,
    pub rates: HashMap<String, Rates>,
    traffic: HashMap<String, History>,
    pub tcp: Option<usize>,
}

impl NetWidget {
    pub fn new(config: NetConfig) -> NetWidget {
        let now = Instant::now();
        let mut w = NetWidget {
            every: Every::new(config.interval(), now),
            config,
            sampler: RateSampler::default(),
            down: History::new(HISTORY),
            up: History::new(HISTORY),
            last: None,
            names: Vec::new(),
            iface: None,
            route_at: None,
            ip: None,
            wifi: None,
            info_at: None,
            lookup: None,
            counters: None,
            peak: Rates::default(),
            gateway: None,
            all_prev: None,
            up_ifaces: None,
            up_at: None,
            rates: HashMap::new(),
            traffic: HashMap::new(),
            tcp: None,
        };
        w.read(now);
        w
    }

    pub fn push(&mut self, r: Rates) {
        self.down.push(r.down);
        self.up.push(r.up);
        self.peak.down = self.peak.down.max(r.down);
        self.peak.up = self.peak.up.max(r.up);
        self.last = Some(r);
    }

    fn pick(&mut self, now: Instant) {
        let want = match self.config.part.net.pinned() {
            Some(name) => Some(name.to_string()),
            None => {
                let stale = self.route_at.is_none_or(|t| now >= t + ROUTE_EVERY);
                let gone = self.iface.as_ref().is_some_and(|i| !self.names.contains(i));
                if !(stale || gone || self.iface.is_none()) {
                    return;
                }
                self.route_at = Some(now);
                route::auto(&self.names)
            }
        };
        if want != self.iface {
            self.iface = want;
            self.sampler.forget();
            (self.ip, self.wifi, self.info_at) = (None, None, None);
            self.lookup = None;
            (self.counters, self.peak, self.gateway) = (None, Rates::default(), None);
        }
    }

    fn read(&mut self, now: Instant) {
        let all = dev::read();
        self.names = all
            .iter()
            .map(|(n, _)| n.clone())
            .filter(|n| n != "lo")
            .collect();
        self.pick(now);
        let detail = self.config.detail;
        if detail == Detail::Full {
            self.sample_all(&all, now);
        } else if self.all_prev.is_some() {
            self.all_prev = None;
            (self.up_ifaces, self.up_at, self.tcp) = (None, None, None);
            self.rates.clear();
            self.traffic.clear();
        }
        let Some(name) = self.iface.clone() else {
            self.last = None;
            return;
        };
        self.counters = dev::find(&all, &name);
        match self.counters {
            Some(c) => {
                if let Some(r) = self.sampler.update(&name, c, now) {
                    self.push(r);
                }
            }
            None => {
                self.sampler.forget();
                self.last = None;
            }
        }
        let want = self.config.part.net.info;
        let more = detail != Detail::Simple;
        if (want.ip || want.wifi || more) && self.info_at.is_none_or(|t| now >= t + info::EVERY) {
            self.info_at = Some(now);
            self.gateway = more.then(|| route::read_gateway(&name)).flatten();
            if self.lookup.is_none() {
                self.lookup = Some(info::Lookup::start(&name, want.ip || more, want.wifi));
            }
        }
        // The first answer is worth one short wait, so the panel opens with it; after that
        // it is taken when it is in.
        let started = self.info_at == Some(now);
        let wait = if started && self.ip.is_none() && self.wifi.is_none() {
            FIRST_LOOKUP
        } else {
            Duration::ZERO
        };
        if let Some((ip, wifi)) = self.lookup.as_ref().and_then(|l| l.poll(wait)) {
            (self.ip, self.wifi, self.lookup) = (ip, wifi, None);
        }
    }

    /// Full detail: every interface's rates and traffic, which are up, and the TCP count.
    fn sample_all(&mut self, all: &[(String, Counters)], now: Instant) {
        let cur: HashMap<String, Counters> = all
            .iter()
            .filter(|(n, _)| n != "lo")
            .map(|(n, c)| (n.clone(), *c))
            .collect();
        if let Some((prev, at)) = &self.all_prev {
            let secs = now.duration_since(*at).as_secs_f64();
            self.rates = cur
                .iter()
                .filter_map(|(n, c)| Some((n.clone(), dev::rates(*prev.get(n)?, *c, secs))))
                .collect();
            for (n, r) in &self.rates {
                (self.traffic.entry(n.clone()))
                    .or_insert_with(|| History::new(SPARK))
                    .push(r.down + r.up);
            }
            self.traffic.retain(|n, _| cur.contains_key(n));
        }
        self.all_prev = Some((cur, now));
        if self.up_at.is_none_or(|t| now >= t + ROUTE_EVERY) {
            self.up_at = Some(now);
            let ifaces = route::describe(&self.names, "", std::path::Path::new(route::SYS_NET));
            self.up_ifaces = Some(
                ifaces
                    .into_iter()
                    .filter(|i| i.up)
                    .map(|i| i.name)
                    .collect(),
            );
            self.tcp = info::tcp_established();
        }
    }

    /// Full detail's interfaces: the shown one first, then the others that are up, busiest
    /// first.
    fn listed(&self) -> Vec<String> {
        let busy = |n: &String| self.rates.get(n).map_or(0.0, |r| r.down + r.up);
        let mut others: Vec<String> = self
            .names
            .iter()
            .filter(|n| Some(*n) != self.iface.as_ref())
            .filter(|n| self.up_ifaces.as_ref().is_none_or(|up| up.contains(n)))
            .cloned()
            .collect();
        others.sort_by(|a, b| busy(b).total_cmp(&busy(a)).then(a.cmp(b)));
        self.iface
            .iter()
            .cloned()
            .chain(others)
            .take(LIST)
            .collect()
    }

    /// A history of bytes/s as 0-1 of its top, on the box's scale (log or linear).
    fn fractions(&self, values: &[f64]) -> Vec<f64> {
        let top = Scale::Auto { floor: FLOOR }.top(values);
        let log = self.config.part.net.log;
        values
            .iter()
            .map(|&v| {
                let f = if log {
                    (v.max(LOG_BOTTOM) / LOG_BOTTOM).ln() / (top / LOG_BOTTOM).ln()
                } else {
                    v / top
                };
                f.clamp(0.0, 1.0)
            })
            .collect()
    }

    /// The detail column: btop's now, top and total per direction, then the address and
    /// gateway (and at full the TCP connections).
    fn lines(&self, d: &Draw<'_, ()>) -> Vec<Line> {
        let s = d.styles;
        let hot = d.colors.gradient_at(0.4);
        let fg = |c| ratatui::style::Style::new().fg(rammi::color::color(c));
        let line = |label: &str, label_style, bar, value: String| Line {
            label: label.into(),
            label_style,
            bar,
            value,
            value_style: s.plain,
        };
        let mut out = Vec::new();
        let now = self.last.unwrap_or_default();
        let totals = self.counters.map(|c| (c.rx, c.tx));
        let dirs = [
            ("↓", now.down, self.peak.down, totals.map(|t| t.0), fg(hot)),
            (
                "↑",
                now.up,
                self.peak.up,
                totals.map(|t| t.1),
                fg(self.config.part.net.upload.color(hot)),
            ),
        ];
        for (arrow, rate, peak, total, style) in dirs {
            let frac = if peak > 0.0 { rate / peak } else { 0.0 };
            if self.last.is_some() {
                out.push(line(
                    &format!("{arrow} now"),
                    style,
                    Bar::Meter(frac),
                    units::rate(rate),
                ));
                out.push(line(
                    &format!("{arrow} top"),
                    style,
                    Bar::None,
                    units::rate(peak),
                ));
            }
            if let Some(t) = total {
                out.push(line(
                    &format!("{arrow} total"),
                    style,
                    Bar::None,
                    units::bytes(t),
                ));
            }
        }
        if let Some(ip) = &self.ip {
            out.push(line("ip", s.soft, Bar::None, ip.clone()));
        }
        if let Some(gw) = &self.gateway {
            out.push(line("gw", s.soft, Bar::None, gw.clone()));
        }
        if self.config.detail == Detail::Full
            && let Some(n) = self.tcp
        {
            out.push(line("tcp", s.soft, Bar::None, format!("{n} open")));
        }
        out
    }

    /// Full detail's list: a row per interface, its traffic as a sparkline and its rates;
    /// the shown interface's name in the value color.
    fn list_lines(&self, d: &Draw<'_, ()>) -> Vec<Line> {
        let s = d.styles;
        self.listed()
            .into_iter()
            .map(|name| {
                let r = self.rates.get(&name).copied().unwrap_or_default();
                let spark = self
                    .traffic
                    .get(&name)
                    .map(|h| self.fractions(&h.recent(SPARK)))
                    .unwrap_or_default();
                Line {
                    label_style: if Some(&name) == self.iface.as_ref() {
                        common::value(d.colors)
                    } else {
                        s.soft
                    },
                    label: name,
                    bar: Bar::Spark(spark),
                    value: format!(
                        "↓{} ↑{}",
                        units::rate_brief(r.down),
                        units::rate_brief(r.up)
                    ),
                    value_style: s.plain,
                }
            })
            .collect()
    }

    /// Each half's top, bytes/s.
    fn tops(&self, down: &[f64], up: &[f64]) -> (f64, f64) {
        let auto = Scale::Auto { floor: FLOOR };
        let (d, u) = (auto.top(down), auto.top(up));
        match self.config.part.net.scale {
            ScaleMode::Separate => (d, u),
            ScaleMode::Shared => (d.max(u), d.max(u)),
        }
    }

    /// `wlan0 203.0.113.227`, for the bottom edge's left.
    fn name_ip(&self) -> String {
        let want = self.config.part.net.info;
        let name = want.name.then_some(self.iface.as_deref()).flatten();
        let ip = want.ip.then_some(self.ip.as_deref()).flatten();
        [name, ip]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// `Home -43 dBm`, for the bottom edge's right.
    fn wifi_label(&self) -> Option<String> {
        let w = self
            .wifi
            .as_ref()
            .filter(|_| self.config.part.net.info.wifi)?;
        Some(match w.dbm {
            Some(dbm) => format!("{} {dbm} dBm", w.ssid),
            None => w.ssid.clone(),
        })
    }
}

impl Widget for NetWidget {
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
        let name = self.config.part.net.pinned().unwrap_or("wlan0").to_string();
        self.names = vec![name.clone()];
        for other in ["eth0", "wlan0"] {
            if other != name {
                self.names.push(other.into());
            }
        }
        self.up_ifaces = Some(self.names.clone());
        (self.down, self.up) = (History::new(HISTORY), History::new(HISTORY));
        self.peak = Rates::default();
        self.rates.clear();
        self.traffic.clear();
        for i in 0..SAMPLES {
            for (k, n) in self.names.iter().enumerate() {
                let seed = k as f64 * 3.0;
                let r = Rates {
                    down: 2e3 + 14e6 * wave(i, seed).powi(3) / (1 + 40 * k) as f64,
                    up: 1e3 + 9e5 * wave(i, seed + 1.3).powi(2) / (1 + 40 * k) as f64,
                };
                if k == 0 {
                    self.down.push(r.down);
                    self.up.push(r.up);
                    self.peak.down = self.peak.down.max(r.down);
                    self.peak.up = self.peak.up.max(r.up);
                    self.last = Some(r);
                }
                self.rates.insert(n.clone(), r);
                (self.traffic.entry(n.clone()))
                    .or_insert_with(|| History::new(SPARK))
                    .push(r.down + r.up);
            }
        }
        self.iface = Some(name);
        self.ip = Some("192.168.1.20".into());
        self.gateway = Some("192.168.1.1".into());
        self.wifi = Some(Wifi {
            ssid: "Home".into(),
            dbm: Some(-52),
        });
        self.counters = Some(Counters {
            rx: 48_300_000_000,
            tx: 3_100_000_000,
        });
        self.tcp = Some(42);
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, ()>) {
        let s = d.styles;
        // The middle of each half's palette, where most of its dots sit.
        let hot = d.colors.gradient_at(0.4);
        let bold = |c| {
            ratatui::style::Style::new()
                .fg(rammi::color::color(c))
                .add_modifier(ratatui::style::Modifier::BOLD)
        };
        let parts = match self.last {
            Some(r) => vec![
                ("↓ ".to_string(), s.soft),
                (units::rate(r.down), bold(hot)),
                (" ↑ ".to_string(), s.soft),
                (
                    units::rate(r.up),
                    bold(self.config.part.net.upload.color(hot)),
                ),
            ],
            None => Vec::new(),
        };
        common::frame(buf, area, "net", &parts, s);

        let inside = area.inner(Margin::new(1, 1));
        if inside.is_empty() {
            return;
        }
        if self.iface.is_none() {
            common::centred(buf, inside, "no network", s.soft);
            return;
        }
        let detail = self.config.detail;
        let inside = if detail == Detail::Simple {
            inside
        } else {
            let (graph, column) = detail::side(inside, COLUMN);
            if let Some(column) = column {
                detail::draw_lines(buf, column, &self.lines(d), d.colors, s.soft);
            }
            let rows = match detail {
                Detail::Full => self.list_lines(d),
                _ => Vec::new(),
            };
            let n = rows.len() as u16;
            let want = Want {
                min: n.min(3),
                full: n,
                reference: LIST_REFERENCE,
            };
            let (graph, list) = match n {
                0 => (graph, None),
                _ => detail::band(graph, want),
            };
            if let Some(list) = list {
                detail::draw_lines(buf, list, &rows, d.colors, s.soft);
            }
            graph
        };
        let n = inside.width as usize * 2;
        let (down, up) = (self.down.recent(n), self.up.recent(n));
        let (top_d, top_u) = self.tops(&down, &up);
        let scale = |top: f64| match self.config.part.net.log {
            true => Scale::Log {
                bottom: LOG_BOTTOM,
                top,
            },
            false => Scale::Fixed(top),
        };
        let scales = [scale(top_d), scale(top_u)];
        let colors = d.colors;
        let download = |f: f64| colors.gradient_at(f);
        let upload = |f: f64| self.config.part.net.upload.color(colors.gradient_at(f));
        let h = inside.height as usize * 4;
        graph::mirror_in(
            &down,
            &up,
            inside.width,
            (h / 2, h - h / 2),
            scales,
            [&download, &upload],
        )
        .draw(buf, inside);
        if inside.height >= 2 && inside.width >= 10 {
            buf.set_string(inside.x, inside.y, units::rate_short(top_d), s.dim);
            let y = inside.bottom() - 1;
            buf.set_string(inside.x, y, units::rate_short(top_u), s.dim);
        }

        let until = match self.wifi_label() {
            Some(text) => edge::bottom(buf, area, &text, s.soft, s),
            None => area.right().saturating_sub(1),
        };
        let left = self.name_ip();
        if !left.is_empty() {
            edge::bottom_left(buf, area, &left, s.soft, s, until);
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
        rows.extend([
            Setting::Interval,
            Setting::Detail,
            Setting::Interface,
            Setting::Scale,
            Setting::Log,
            Setting::Upload,
            Setting::Name,
            Setting::Ip,
            Setting::Wifi,
        ]);
        rows
    }

    fn row(&self, s: Setting) -> Row {
        let c = &self.config;
        let net = &c.part.net;
        match s {
            Setting::Size => common::row("Size", c.size.name()),
            Setting::Interval => common::row("Interval", interval_label(c.interval_ms)),
            Setting::Detail => common::row("Detail", c.detail.name()),
            Setting::Interface => common::row(
                "Interface",
                match (net.pinned(), &self.iface) {
                    (Some(name), _) => name.to_string(),
                    (None, Some(now)) => format!("auto ({now})"),
                    (None, None) => AUTO.to_string(),
                },
            ),
            Setting::Scale => common::row("Scale", net.scale.name()),
            Setting::Log => common::row("Log scale", on_off(net.log)),
            Setting::Upload => common::row("Upload color", net.upload.name()),
            Setting::Name => common::row("Name", on_off(net.info.name)),
            Setting::Ip => common::row("Address", on_off(net.info.ip)),
            Setting::Wifi => common::row("Wi-Fi", on_off(net.info.wifi)),
        }
    }

    fn change(&mut self, s: Setting, dir: i8, cx: &mut Cx) {
        let c = &mut self.config;
        let net = &mut c.part.net;
        match s {
            Setting::Size => {
                c.size = cycle(SizePreset::ALL, c.size, dir);
                cx.fit_panel();
            }
            Setting::Interval => {
                c.interval_ms = cycle(INTERVALS_MS, c.interval_ms, dir);
                self.every.set_period(c.interval(), Instant::now());
            }
            Setting::Detail => {
                c.detail = cycle(Detail::ALL, c.detail, dir);
                // The address and gateway at the next sample.
                self.info_at = None;
            }
            Setting::Interface => {
                let mut options = vec![AUTO.to_string()];
                options.extend(self.names.iter().cloned());
                if !options.contains(&net.interface) {
                    options.push(net.interface.clone());
                }
                let i = options
                    .iter()
                    .position(|o| *o == net.interface)
                    .unwrap_or(0);
                let k = rammi::colors::step(Some(i), options.len(), dir);
                net.interface = options[k].clone();
                self.route_at = None;
                self.pick(Instant::now());
            }
            Setting::Scale => net.scale = cycle(ScaleMode::ALL, net.scale, dir),
            Setting::Log => net.log = !net.log,
            Setting::Upload => net.upload = cycle(Upload::ALL, net.upload, dir),
            Setting::Name => net.info.name = !net.info.name,
            Setting::Ip | Setting::Wifi => {
                if s == Setting::Ip {
                    net.info.ip = !net.info.ip;
                } else {
                    net.info.wifi = !net.info.wifi;
                }
                // Read them at the next sample rather than up to `info::EVERY` later.
                self.info_at = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {

    use rammi::host::Host;
    use rammi::shell::Shell;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;

    fn shell() -> Shell<NetWidget> {
        let config = NetConfig::default();
        // The layouts below were written for the old medium height.
        let (cols, rows) = (config.panel_cells().0, 10);
        let mut w = NetWidget::new(config);
        w.iface = Some("wlan0".into());
        w.last = None;
        w.down = History::new(HISTORY);
        w.up = History::new(HISTORY);
        Shell::for_test(w, Host::plain(), cols, rows, None)
    }

    fn rates(down: f64, up: f64) -> Rates {
        Rates { down, up }
    }

    #[test]
    fn upload_can_match_the_downloads_colors() {
        let red = (200, 20, 30);
        assert_ne!(Upload::Contrast.color(red), red);
        assert_eq!(Upload::Match.color(red), red);
    }

    #[test]
    fn sample_fills_the_graph_and_the_details() {
        let mut sh = shell();
        sh.w.sample();
        let screen = sh.text();
        assert!(
            screen.contains('⣿') && screen.contains("┘wlan0└"),
            "{screen}"
        );
        sh.w.config.detail = Detail::Full;
        sh.cx.grid.rows = 14;
        let screen = sh.text();
        for part in ["192.168.1.20", "42 open", "eth0", "↓ top"] {
            assert!(screen.contains(part), "{part}:\n{screen}");
        }
    }

    #[test]
    fn log_scale_keeps_a_trickle_visible_and_upload_has_its_own_hue() {
        let mut sh = shell();
        // A 50 KB/s trickle after a 10 MB/s burst: on the log scale it stands a row or more
        // above the line; on a linear one it's a single dot.
        for _ in 0..40 {
            sh.w.push(rates(10e6, 10e6));
        }
        for _ in 0..50 {
            sh.w.push(rates(50e3, 50e3));
        }
        assert!(sh.w.config.part.net.log, "log by default");
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(
            l[4].ends_with("⣿│"),
            "log: the trickle fills a row\n{screen}"
        );
        sh.w.config.part.net.log = false;
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(l[4].ends_with("⣀│"), "linear: one dot\n{screen}");

        let (cols, rows) = (sh.cx.grid.cols, sh.cx.grid.rows);
        let mut t = Terminal::new(TestBackend::new(cols, rows)).unwrap();
        t.draw(|f| sh.draw(f)).unwrap();
        let buf = t.backend().buffer();
        let x = cols - 2;
        let (down, up) = (buf[(x, 4)].fg, buf[(x, 5)].fg);
        assert_ne!(down, up, "download and upload in different colors");
    }

    #[test]
    fn rates_in_the_top_edge_and_scales_in_the_corners() {
        let mut sh = shell();
        for _ in 0..80 {
            sh.w.push(rates(1e3, 1e3));
        }
        for _ in 0..10 {
            sh.w.push(rates(12e6, 4e5));
        }
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(l[0].starts_with("╭─┐net┌"), "{screen}");
        assert!(l[0].ends_with("┐↓ 12 MB/s ↑ 0.4 MB/s┌────╮"), "{screen}");
        assert!(
            l[1].starts_with("│20M "),
            "download peaks at 12M: a 20M scale\n{screen}"
        );
        assert!(l[8].starts_with("│500K "), "{screen}");
        assert!(l[3].ends_with("⣿│") && l[7].ends_with("⣿│"), "{screen}");
        assert!(
            l[4].contains('⣀') && l[5].contains('⠉'),
            "idle: a dot each side\n{screen}"
        );
        assert!(
            l[9].starts_with("╰─┘wlan0└"),
            "the name by default\n{screen}"
        );
    }

    #[test]
    fn shared_scale_uses_the_larger_peak() {
        let mut sh = shell();
        sh.w.push(rates(12e6, 4e5));
        sh.w.config.part.net.scale = ScaleMode::Shared;
        let l = sh.text();
        assert!(l.lines().nth(8).unwrap().starts_with("│20M "), "{l}");
        assert!(
            !l.lines().nth(8).unwrap().contains('⣿'),
            "the upload is small now\n{l}"
        );
    }

    #[test]
    fn info_in_the_bottom_edge() {
        let mut sh = shell();
        sh.w.push(rates(0.0, 0.0));
        sh.w.config.part.net.info.ip = true;
        sh.w.config.part.net.info.wifi = true;
        sh.w.ip = Some("203.0.113.227".into());
        sh.w.wifi = Some(Wifi {
            ssid: "Home".into(),
            dbm: Some(-43),
        });
        let screen = sh.text();
        assert_eq!(
            screen.lines().last().unwrap(),
            "╰─┘wlan0 203.0.113.227└───────┘Home -43 dBm└─╯"
        );
        sh.w.config.part.net.info.name = false;
        sh.w.config.part.net.info.ip = false;
        let last = sh.text().lines().last().unwrap().to_string();
        assert!(
            last.starts_with("╰────") && last.contains("┘Home -43 dBm└"),
            "{last}"
        );
    }

    #[test]
    fn no_interface_says_so() {
        let mut sh = shell();
        sh.w.iface = None;
        assert!(sh.text().contains("no network"));
    }

    #[test]
    fn interface_setting_cycles_through_auto_and_names() {
        let mut sh = shell();
        sh.w.names = vec!["wlan0".into(), "eth0".into()];
        sh.w.change(Setting::Interface, 1, &mut sh.cx);
        assert_eq!(sh.w.config.part.net.interface, "wlan0");
        assert_eq!(sh.w.iface.as_deref(), Some("wlan0"));
        sh.w.change(Setting::Interface, 1, &mut sh.cx);
        sh.w.change(Setting::Interface, 1, &mut sh.cx);
        assert_eq!(sh.w.config.part.net.interface, AUTO);
        assert!(
            matches!(sh.w.row(Setting::Interface).kind, rammi::list::Kind::Value(v) if v.starts_with("auto"))
        );
    }

    fn with_detail(sh: &mut Shell<NetWidget>, detail: Detail) {
        sh.w.config.detail = detail;
        for _ in 0..40 {
            sh.w.push(rates(12e6, 4e5));
        }
        sh.w.push(rates(3e6, 1e5));
        sh.w.counters = Some(Counters {
            rx: 5 << 30,
            tx: 300 << 20,
        });
        sh.w.ip = Some("203.0.113.227".into());
        sh.w.gateway = Some("203.0.113.1".into());
        sh.w.tcp = Some(24);
    }

    #[test]
    fn more_detail_is_btops_now_top_total_then_address_and_gateway() {
        let mut sh = shell();
        with_detail(&mut sh, Detail::More);
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(
            l[1].contains(" ↓ now ") && l[1].ends_with(" 3.0 MB/s│"),
            "{screen}"
        );
        assert!(
            l[1].contains("⣿⣀⣀⣀"),
            "a meter of now against the peak\n{screen}"
        );
        assert!(
            l[2].contains(" ↓ top ") && l[2].ends_with(" 12 MB/s│"),
            "{screen}"
        );
        assert!(
            l[3].contains(" ↓ total ") && l[3].ends_with(" 5.0 GB│"),
            "{screen}"
        );
        assert!(l[4].contains(" ↑ now ") && l[4].ends_with(" 0.1 MB/s│"));
        assert!(l[5].contains(" ↑ top ") && l[5].ends_with(" 0.4 MB/s│"));
        assert!(l[6].contains(" ↑ total ") && l[6].ends_with(" 300 MB│"));
        assert!(
            l[7].contains(" ip ") && l[7].ends_with("203.0.113.227│"),
            "{screen}"
        );
        assert!(
            l[8].contains(" gw ") && l[8].ends_with("203.0.113.1│"),
            "{screen}"
        );
        assert!(!screen.contains("tcp"), "full only\n{screen}");
        assert!(
            l[9].starts_with("╰─┘wlan0└"),
            "the address stays out of the edge\n{screen}"
        );
        assert!(
            l[1].starts_with("│20M")
                && l[3].chars().nth(22) == Some('⣿')
                && l[3].chars().nth(23) == Some(' '),
            "the graph at the left half\n{screen}"
        );
    }

    #[test]
    fn peaks_start_over_on_another_interface() {
        let mut sh = shell();
        with_detail(&mut sh, Detail::More);
        assert_eq!(sh.w.peak.down, 12e6);
        sh.w.names = vec!["wlan0".into(), "eth0".into()];
        sh.w.config.part.net.interface = "eth0".into();
        sh.w.pick(Instant::now());
        assert_eq!(
            (sh.w.peak, sh.w.counters, sh.w.gateway.as_deref()),
            (Rates::default(), None, None)
        );
    }

    #[test]
    fn full_detail_lists_the_interfaces_under_the_graph() {
        let mut sh = shell();
        with_detail(&mut sh, Detail::Full);
        sh.w.names = vec![
            "docker0".into(),
            "wlan0".into(),
            "eth0".into(),
            "wg0".into(),
        ];
        sh.w.up_ifaces = Some(vec!["wlan0".into(), "eth0".into(), "wg0".into()]);
        sh.w.rates = [
            ("wlan0".to_string(), rates(3e6, 1e5)),
            ("eth0".to_string(), rates(0.0, 0.0)),
            ("wg0".to_string(), rates(2e4, 5e3)),
        ]
        .into();
        let mut h = History::new(SPARK);
        for i in 0..50 {
            h.push(1e3 * i as f64);
        }
        sh.w.traffic.insert("wg0".into(), h);
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        // 8 inside rows: the graph keeps 5, three interfaces under it, the shown one first.
        assert!(
            l[6].starts_with("│ wlan0 ") && l[6].contains("↓3.0M ↑0.1M"),
            "{screen}"
        );
        assert!(
            l[7].starts_with("│ wg0 ") && l[7].contains("↓20K ↑5.0K"),
            "busiest next\n{screen}"
        );
        assert!(l[8].starts_with("│ eth0 "), "{screen}");
        assert!(!screen.contains("docker0"), "down: left out\n{screen}");
        assert!(!l[7].contains('⣿'), "no room for sparklines\n{screen}");
        (sh.cx.grid.cols, sh.cx.grid.rows) = (80, 10);
        let screen = sh.text();
        let wg0 = screen.lines().find(|l| l.starts_with("│ wg0 ")).unwrap();
        assert!(wg0.contains('⣿'), "wg0's sparkline\n{screen}");
        // At this height the column keeps its first rows; the larger box shows tcp.
        (sh.cx.grid.cols, sh.cx.grid.rows) = (60, 14);
        assert!(sh.text().contains(" 24 open"), "{}", sh.text());
    }

    #[test]
    fn detail_at_the_preset_sizes() {
        let mut sh = shell();
        for detail in [Detail::More, Detail::Full] {
            with_detail(&mut sh, detail);
            for (cols, rows) in <super::super::NetPart as crate::config::Part>::SIZES {
                (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, rows);
                let screen = sh.text();
                assert!(screen.contains("↓ total"), "{cols}x{rows}\n{screen}");
                assert!(
                    screen.lines().nth(1).unwrap().starts_with("│20M"),
                    "{cols}x{rows}\n{screen}"
                );
            }
        }
    }

    #[test]
    fn any_size_draws() {
        let mut sh = shell();
        sh.w.push(rates(5e9, 1.0));
        sh.w.config.part.net.info.ip = true;
        sh.w.ip = Some("203.0.113.200".into());
        sh.w.wifi = Some(Wifi {
            ssid: "A rather long network name".into(),
            dbm: None,
        });
        sh.w.config.part.net.info.wifi = true;
        sh.w.gateway = Some("10.200.200.254".into());
        sh.w.names = vec!["wlan0".into(), "a-long-interface-name".into()];
        for detail in Detail::ALL {
            sh.w.config.detail = *detail;
            for cols in 1..90 {
                for rows in [1, 2, 3, 4, 5, 8, 12, 30] {
                    (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, rows);
                    sh.text();
                }
            }
        }
    }

    #[test]
    fn at_the_default_size_both_halves_show() {
        let mut sh = shell();
        (sh.cx.grid.cols, sh.cx.grid.rows) = sh.w.config.panel_cells();
        for i in 0..90 {
            sh.w.push(rates(1e4 * (i % 7) as f64 + 1e3, 3e3 * (i % 5) as f64));
        }
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(
            l[2].contains('⣿') && l[4].contains('⣿'),
            "both halves\n{screen}"
        );
        assert!(
            l[1].starts_with("│100K") && l[6].starts_with("│20K"),
            "{screen}"
        );
    }
}

//! The mem box on rammi::shell. The strata view (the default), at more detail:
//!
//!   ╭─┐mem┌──────────────────┐61% 18.8/31 GB┌────╮
//!   │⠠⠀⠠⠀⠠⠀⠠⠀⠠⠀⠠⠀⠠⠀⠠⠀⠠⠀⠠⠀⠠⠀⠠⠀⠠⠀⠠  used  18.8 GB│   free: a sparse stipple
//!   │⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤⣤  avail 12.2 GB│
//!   │⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿  cache  6.7 GB│   cache: its own color
//!   │⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿  free   5.5 GB│
//!   │⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿  swap   5.8 GB│   used: the bottom
//!   ╰──────────────────────────┘firefox 3.2 GB└─╯
//!
//! Used + cache + free is the total, so the strata fill the box and their borders move
//! with time. Cache here is what the kernel can hand back (available − free); the amounts'
//! labels take their stratum's color. The amounts column goes when the box is too narrow
//! for it; at simple detail the graph is alone. The graph view is used alone; the mirror view grows used up
//! from a centre line and swap (while in use) or buff/cache down.
//!
//! Running short shows at every detail level: `─┘swap 18.0 GB in 1.2 MB/s└` at the left of
//! the bottom edge in the accent color while much of the swap is in use or pages are being
//! read back from it (the swap amounts beside the graph take the color too), and the top
//! edge's % in the alarm color under memory pressure.
//!
//! Full detail (`detail::Detail`) turns the amounts into btop's rows, each with a sparkline
//! of its history, plus zram's compression, and lists the top commands by memory under the
//! graph.

use std::time::{Duration, Instant};

use rammi::colors::{Names, cycle};
use rammi::dots::Dots;
use rammi::list::Row;
use rammi::shell::{Cx, Draw, Tx, Widget};
use ratatui::buffer::Buffer;
use ratatui::layout::{Margin, Rect};

use super::meminfo::{self, Mem, MemSampler, SwapIn, Zram};
use super::{Lower, MemConfig, TOPS, View};
use crate::common;
use crate::config::{INTERVALS_MS, SizePreset, interval_label};
use crate::detail::{self, Bar, Detail, Line, Want};
use crate::edge;
use crate::graph::{self, Scale};
use crate::history::{History, SAMPLES, wave};
use crate::procs;
use crate::sample::{Every, Sampler};
use crate::units;

/// Samples kept: wider than any graph (two per column).
const HISTORY: usize = 1024;
/// Processes are scanned at most this often, and only while memory is short.
const TOP_EVERY: Duration = Duration::from_secs(2);
/// The swap-in rate stays up this long after the last reading over its level: reading
/// back comes in bursts.
const SWAP_IN_HOLD: Duration = Duration::from_secs(3);
const FIXED: [Scale; 2] = [Scale::Fixed(1.0); 2];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Size,
    Interval,
    View,
    Detail,
    Lower,
    Graph,
    Top,
}

/// The commands listed at full detail.
const LIST: usize = 5;
/// The detail column: its least and full width, and the graph's width beside the simple
/// view's amounts at the medium size.
const COLUMN: Want = Want {
    min: 22,
    full: 34,
    reference: 29,
};
/// The list under the graph, in rows; the reference is the medium box's graph height.
const LIST_ROWS: Want = Want {
    min: 3,
    full: LIST as u16,
    reference: 6,
};

pub struct MemWidget {
    pub config: MemConfig,
    sampler: MemSampler,
    pub mem: Option<Mem>,
    used: History,
    cache: History,
    swap: History,
    /// Strata: reclaimable cache and free, of the total.
    reclaim: History,
    free: History,
    every: Every,
    pub top: Option<(String, u64)>,
    top_at: Option<Instant>,
    /// Full detail's list: the top commands by memory.
    pub list: Vec<(String, u64)>,
    pub zram: Option<Zram>,
    swap_in: SwapIn,
    /// Bytes a second read back from swap, while at or over the level (and a moment after).
    pub swapping: Option<f64>,
    swapping_until: Option<Instant>,
    /// `some avg10`, %.
    pub pressure: Option<f64>,
}

impl MemWidget {
    pub fn new(config: MemConfig) -> MemWidget {
        let mut w = MemWidget {
            every: Every::new(config.interval(), Instant::now()),
            config,
            sampler: MemSampler,
            mem: None,
            used: History::new(HISTORY),
            cache: History::new(HISTORY),
            swap: History::new(HISTORY),
            reclaim: History::new(HISTORY),
            free: History::new(HISTORY),
            top: None,
            top_at: None,
            list: Vec::new(),
            zram: None,
            swap_in: SwapIn::default(),
            swapping: None,
            swapping_until: None,
            pressure: None,
        };
        if let Some(m) = w.sampler.sample() {
            w.push(m);
        }
        w
    }

    pub fn push(&mut self, m: Mem) {
        self.used.push(m.used_frac());
        self.cache.push(m.cache_frac());
        self.swap.push(m.swap_frac());
        let of_total = |b: u64| b as f64 / m.total.max(1) as f64;
        self.reclaim.push(of_total(m.reclaimable()));
        self.free.push(of_total(m.free));
        self.mem = Some(m);
    }

    fn short(&self) -> bool {
        let top = self.config.part.mem.top;
        top > 0 && self.used.last().is_some_and(|v| v * 100.0 >= top as f64)
    }

    fn read(&mut self, now: Instant) {
        if let Some(m) = self.sampler.sample() {
            self.push(m);
        }
        self.pressure = meminfo::read_pressure();
        if let Some(rate) = self.swap_in.read(now) {
            self.swapped_in(rate, now);
        }
        self.extras(now);
    }

    /// A reading of the swap-in rate, bytes a second.
    pub fn swapped_in(&mut self, rate: f64, now: Instant) {
        let level = self.config.part.mem.warn.swap_in as f64 * 1e3;
        if level > 0.0 && rate >= level {
            self.swapping = Some(rate);
            self.swapping_until = Some(now + SWAP_IN_HOLD);
        } else if self.swapping_until.is_none_or(|t| now >= t) {
            self.swapping = None;
            self.swapping_until = None;
        }
    }

    /// Much of the swap is in use.
    fn swap_high(&self, m: Mem) -> bool {
        let level = self.config.part.mem.warn.swap;
        level > 0 && m.swap_used() > 0 && m.swap_frac() * 100.0 >= level as f64
    }

    /// Tasks are waiting for memory.
    fn pressed(&self) -> bool {
        let level = self.config.part.mem.warn.pressure;
        level > 0 && self.pressure.is_some_and(|p| p >= level as f64)
    }

    /// The bottom edge's `swap 18.0 GB in 1.2 MB/s`, while either holds.
    fn swap_note(&self, m: Mem) -> Option<String> {
        let amount = format!("swap {}", units::bytes(m.swap_used()));
        match self.swapping {
            Some(rate) => Some(format!("{amount} in {}", units::rate(rate))),
            None => self.swap_high(m).then_some(amount),
        }
    }

    /// zram, the full list and the top process, by the detail level.
    fn extras(&mut self, now: Instant) {
        let detail = self.config.detail;
        let listing = detail == Detail::Full;
        self.zram = listing.then(Zram::read).flatten();
        if !self.short() && !listing {
            self.top = None;
            self.top_at = None;
            self.list.clear();
        } else if self.top_at.is_none_or(|t| now >= t + TOP_EVERY) {
            self.top_at = Some(now);
            let scan = procs::scan(std::path::Path::new(procs::PROC));
            self.list = if listing {
                procs::top_rss_n(&scan, LIST)
            } else {
                Vec::new()
            };
            self.top = if self.short() {
                procs::top_rss(&scan)
            } else {
                None
            };
        }
    }

    /// btop's rows: an amount with a sparkline of its history, swap on a machine with swap,
    /// zram while it holds anything.
    fn lines(&self, m: Mem, d: &Draw<'_, ()>) -> Vec<Line> {
        let s = d.styles;
        let palette = stratum_colors(d.colors);
        let fg = |k: usize| ratatui::style::Style::new().fg(rammi::color::color(palette[k]));
        let spark = |h: &History| Bar::Spark(h.recent(256));
        let line = |label: &str, style, bar, bytes: u64| Line {
            label: label.into(),
            label_style: style,
            bar,
            value: units::bytes(bytes),
            value_style: s.plain,
        };
        let avail: Vec<f64> = self.used.recent(256).iter().map(|u| 1.0 - u).collect();
        let mut out = vec![
            Line {
                value_style: common::value(d.colors),
                ..line("used", fg(0), spark(&self.used), m.used())
            },
            line("avail", s.soft, Bar::Spark(avail), m.available),
            line("cache", fg(1), spark(&self.reclaim), m.reclaimable()),
            line("free", fg(2), spark(&self.free), m.free),
        ];
        if m.swap_total > 0 {
            out.push(Line {
                value_style: self.swap_style(m, d).unwrap_or(s.plain),
                ..line("swap", s.soft, spark(&self.swap), m.swap_used())
            });
        }
        if let Some(z) = self.zram
            && let Some(ratio) = z.ratio()
        {
            out.push(Line {
                label: "zram".into(),
                label_style: s.soft,
                bar: Bar::None,
                value: format!("{ratio:.1}× {}", units::bytes(z.ram)),
                value_style: s.plain,
            });
        }
        out
    }

    /// The swap amount's style while much of the swap is in use.
    fn swap_style(&self, m: Mem, d: &Draw<'_, ()>) -> Option<ratatui::style::Style> {
        self.swap_high(m)
            .then(|| ratatui::style::Style::new().fg(rammi::color::color(d.colors.accent)))
    }

    /// The lower half's series and its label, or `None` when used gets the whole box.
    fn lower(&self) -> Option<(&History, String)> {
        let mem = &self.config.part.mem;
        let m = self.mem?;
        if mem.view != View::Mirror {
            return None;
        }
        match mem.lower {
            Lower::Swap if m.swap_used() > 0 => Some((
                &self.swap,
                format!("used ▲▼ swap {}", units::bytes(m.swap_used())),
            )),
            Lower::Swap => None,
            Lower::Cache => Some((
                &self.cache,
                format!("used ▲▼ cache {}", units::bytes(m.cache)),
            )),
        }
    }
}

impl Widget for MemWidget {
    type Msg = ();
    type Action = ();
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: Some("Value"),
        alarm: Some("Pressure"),
        gradient: Some("Graph"),
    };

    common::config_plumbing!();

    fn start(&mut self, _tx: Tx<()>) {}

    fn sample(&mut self) {
        const GIB: f64 = (1u64 << 30) as f64;
        for h in [
            &mut self.used,
            &mut self.cache,
            &mut self.swap,
            &mut self.reclaim,
            &mut self.free,
        ] {
            *h = History::new(HISTORY);
        }
        for i in 0..SAMPLES {
            // Ends at 57%: over the lowest top-process setting, under the default.
            let used = 10.0 + 14.0 * wave(i, 4.7);
            let free = 3.0 + 4.0 * wave(i, 2.2);
            self.push(Mem {
                total: (32.0 * GIB) as u64,
                available: ((32.0 - used) * GIB) as u64,
                free: (free * GIB) as u64,
                cache: ((33.0 - used - free) * GIB) as u64,
                swap_total: (8.0 * GIB) as u64,
                swap_free: ((7.0 - 3.0 * wave(i, 4.0)) * GIB) as u64,
            });
        }
        let top = [
            ("firefox", 3.2),
            ("cargo", 1.9),
            ("kitty", 0.6),
            ("pipewire", 0.2),
            ("btop", 0.1),
        ];
        self.list = top
            .map(|(name, gib)| (name.to_string(), (gib * GIB) as u64))
            .into();
        self.top = self.list.first().cloned();
        self.zram = Some(Zram {
            stored: (2.4 * GIB) as u64,
            ram: (0.7 * GIB) as u64,
        });
        self.swapping = None;
        self.pressure = None;
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, ()>) {
        let s = d.styles;
        let parts = match self.mem {
            Some(m) => common::spaced(
                vec![
                    (
                        format!("{:.0}%", m.used_frac() * 100.0),
                        if self.pressed() {
                            common::value(d.colors).fg(rammi::color::color(d.colors.alarm))
                        } else {
                            common::value(d.colors)
                        },
                    ),
                    (units::gb_of(m.used(), m.total), s.plain),
                ],
                s.plain,
            ),
            None => Vec::new(),
        };
        common::frame(buf, area, "mem", &parts, s);

        let inside = area.inner(Margin::new(1, 1));
        if inside.is_empty() {
            return;
        }
        let detail = self.config.detail;
        let inside = match (self.mem, detail) {
            (Some(m), Detail::Full) => {
                let (graph, column) = detail::side(inside, COLUMN);
                if let Some(column) = column {
                    detail::draw_lines(buf, column, &self.lines(m, d), d.colors, s.soft);
                }
                let (graph, list) = detail::band(graph, LIST_ROWS);
                if let Some(list) = list {
                    let rows: Vec<Line> = self
                        .list
                        .iter()
                        .map(|(name, bytes)| Line {
                            label: name.clone(),
                            label_style: s.plain,
                            bar: Bar::Meter(*bytes as f64 / m.total.max(1) as f64),
                            value: units::bytes(*bytes),
                            value_style: s.plain,
                        })
                        .collect();
                    detail::draw_lines(buf, list, &rows, d.colors, s.soft);
                }
                graph
            }
            (Some(m), Detail::More) => {
                let (graph, column) = split_amounts(inside, &amounts(m));
                if let Some((rect, rows)) = column {
                    draw_amounts(buf, rect, &rows, self.swap_style(m, d), d);
                }
                graph
            }
            _ => inside,
        };
        if inside.is_empty() {
            return;
        }
        let n = inside.width as usize * 2;
        let used = self.used.recent(n);
        if self.config.part.mem.view == View::Strata {
            let layers = [used.clone(), self.reclaim.recent(n), self.free.recent(n)];
            strata(&layers, inside.width, inside.height, d.colors).draw(buf, inside);
        }
        match self.lower() {
            Some((lower, label)) => {
                let lower = lower.recent(n);
                graph::draw_mirror(
                    buf,
                    inside,
                    &used,
                    &lower,
                    FIXED,
                    Some(&label),
                    d.colors,
                    self.mem
                        .and_then(|m| self.swap_style(m, d))
                        .filter(|_| self.config.part.mem.lower == Lower::Swap)
                        .unwrap_or(s.soft),
                );
            }
            None if self.config.part.mem.view == View::Strata => {}
            None => graph::draw(
                buf,
                inside,
                &used,
                self.config.graph,
                Scale::Fixed(1.0),
                d.colors,
            ),
        }
        d.grid(buf, inside);

        let mut until = area.right();
        if self.short()
            && let Some((name, bytes)) = &self.top
        {
            let text = format!("{name} {}", units::bytes(*bytes));
            until = edge::bottom(buf, area, &text, s.plain, s);
        }
        if let Some(m) = self.mem
            && let Some(note) = self.swap_note(m)
        {
            let style = ratatui::style::Style::new().fg(rammi::color::color(d.colors.accent));
            edge::bottom_left(buf, area, &note, style, s, until);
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
        rows.extend([Setting::Interval, Setting::View]);
        match self.config.part.mem.view {
            View::Mirror => rows.push(Setting::Lower),
            View::Graph => rows.push(Setting::Graph),
            View::Strata => {}
        }
        rows.push(Setting::Detail);
        rows.push(Setting::Top);
        rows
    }

    fn row(&self, s: Setting) -> Row {
        let c = &self.config;
        let mem = &c.part.mem;
        match s {
            Setting::Size => common::row("Size", c.size.name()),
            Setting::Interval => common::row("Interval", interval_label(c.interval_ms)),
            Setting::View => common::row("View", mem.view.name()),
            Setting::Detail => common::row("Detail", c.detail.name()),
            Setting::Lower => common::row(
                "Lower",
                match mem.lower {
                    Lower::Swap => format!("{} (when used)", mem.lower.name()),
                    Lower::Cache => mem.lower.name().to_string(),
                },
            )
            .child(),
            Setting::Graph => common::row("Style", c.graph.name()).child(),
            Setting::Top => common::row("Top process", common::over(mem.top)),
        }
    }

    fn change(&mut self, s: Setting, dir: i8, cx: &mut Cx) {
        let c = &mut self.config;
        let mem = &mut c.part.mem;
        match s {
            Setting::Size => {
                c.size = cycle(SizePreset::ALL, c.size, dir);
                cx.fit_panel();
            }
            Setting::Interval => {
                c.interval_ms = cycle(INTERVALS_MS, c.interval_ms, dir);
                self.every.set_period(c.interval(), Instant::now());
            }
            Setting::View => mem.view = cycle(View::ALL, mem.view, dir),
            Setting::Detail => {
                c.detail = cycle(Detail::ALL, c.detail, dir);
                self.top_at = None;
                self.extras(Instant::now());
            }
            Setting::Lower => mem.lower = cycle(Lower::ALL, mem.lower, dir),
            Setting::Graph => c.graph = cycle(graph::Style::ALL, c.graph, dir),
            Setting::Top => {
                mem.top = cycle(TOPS, mem.top, dir);
                self.top_at = None;
            }
        }
    }
}

/// Label width in the amounts column, and the column's width with its value and the gap
/// before it.
const LABEL_W: u16 = 5;
const AMOUNTS_W: u16 = LABEL_W + 1 + 7 + 2;
/// The graph keeps at least this many columns beside the amounts.
const GRAPH_MIN_W: u16 = 12;

/// A row of the amounts column: its label and bytes.
type Amount = (&'static str, u64);

/// The rows of the amounts column; swap only on a machine with swap.
fn amounts(m: Mem) -> Vec<Amount> {
    let mut rows = vec![
        ("used", m.used()),
        ("avail", m.available),
        ("cache", m.reclaimable()),
        ("free", m.free),
    ];
    if m.swap_total > 0 {
        rows.push(("swap", m.swap_used()));
    }
    rows
}

/// The graph's area and the amounts column (its area and rows, as many as fit), or the
/// whole area for the graph when the column doesn't fit.
fn split_amounts(area: Rect, rows: &[Amount]) -> (Rect, Option<(Rect, Vec<Amount>)>) {
    if area.width < AMOUNTS_W + GRAPH_MIN_W || area.height == 0 {
        return (area, None);
    }
    let graph = Rect {
        width: area.width - AMOUNTS_W,
        ..area
    };
    let n = (rows.len() as u16).min(area.height);
    let column = Rect {
        x: area.x + graph.width,
        y: area.y + (area.height - n) / 2,
        width: AMOUNTS_W,
        height: n,
    };
    (graph, Some((column, rows[..n as usize].to_vec())))
}

/// The strata's colors, bottom up: used the gradient's hot end, cache its cool end (the
/// two furthest apart in any scheme), free the text color (neutral, unlike the border,
/// which some schemes share with the gradient).
fn stratum_colors(colors: &rammi::colors::Resolved) -> [rammi::color::Rgb; 3] {
    [
        colors.gradient_at(1.0),
        colors.gradient_at(0.0),
        colors.text,
    ]
}

/// Which stratum (0 used, 1 cache, 2 free) dot row `level` (0 at the bottom, of `h`) is in,
/// for one sample's fractions of the total.
pub fn stratum(level: usize, h: usize, used: f64, reclaim: f64) -> usize {
    let dots = |f: f64| (f.clamp(0.0, 1.0) * h as f64).round() as usize;
    let u = dots(used);
    let c = dots(used + reclaim);
    if level < u {
        0
    } else if level < c {
        1
    } else {
        2
    }
}

/// The strata for `cols` × `rows` cells, the newest sample at the right: used and cache
/// solid, free a sparse stipple; nothing left of the oldest sample.
fn strata(layers: &[Vec<f64>; 3], cols: u16, rows: u16, colors: &rammi::colors::Resolved) -> Dots {
    let (w, h) = (cols as usize * 2, rows as usize * 4);
    let n = layers[0].len().min(w);
    let skip = layers[0].len() - n;
    let palette = stratum_colors(colors);
    Dots::from_fn(w, h, |x, y| {
        let i = (x + n).checked_sub(w)?;
        let (used, reclaim) = (layers[0][skip + i], layers[1][skip + i]);
        let level = h - 1 - y;
        let s = stratum(level, h, used, reclaim);
        if s == 2 && !(x % 2 == 0 && y % 4 == 2) {
            return None;
        }
        Some(palette[s])
    })
}

/// `  used  18.8 GB`: labels in their stratum's color (soft without one), values plain,
/// used in the value color, swap in `swap` when given.
fn draw_amounts(
    buf: &mut Buffer,
    area: Rect,
    rows: &[(&str, u64)],
    swap: Option<ratatui::style::Style>,
    d: &Draw<'_, ()>,
) {
    let s = d.styles;
    let palette = stratum_colors(d.colors);
    for (i, (label, bytes)) in rows.iter().enumerate() {
        let y = area.y + i as u16;
        let x = area.x + 2;
        let stratum = ["used", "cache", "free"].iter().position(|l| l == label);
        let label_style = match stratum {
            Some(k) => ratatui::style::Style::new().fg(rammi::color::color(palette[k])),
            None => s.soft,
        };
        buf.set_string(
            x,
            y,
            format!("{label:<w$}", w = LABEL_W as usize),
            label_style,
        );
        let value = format!("{:>7}", units::bytes(*bytes));
        let style = match *label {
            "used" => common::value(d.colors),
            "swap" => swap.unwrap_or(s.plain),
            _ => s.plain,
        };
        buf.set_string(x + LABEL_W + 1, y, value, style);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use rammi::host::Host;
    use rammi::shell::Shell;
    use rammi::term::Grid;

    use super::*;

    const GIB: u64 = 1 << 30;

    fn mem(used_gib: u64, swap_gib: u64) -> Mem {
        Mem {
            total: 32 * GIB,
            available: (32 - used_gib) * GIB,
            free: 2 * GIB,
            cache: 4 * GIB,
            swap_total: 8 * GIB,
            swap_free: (8 - swap_gib) * GIB,
        }
    }

    fn shell() -> Shell<MemWidget> {
        let config = MemConfig::default();
        // The layouts below were written for the old medium height.
        let (cols, rows) = (config.panel_cells().0, 10);
        let mut w = MemWidget::new(config);
        w.used = History::new(HISTORY);
        w.mem = None;
        let grid = Grid {
            cols,
            rows,
            cw: 10,
            ch: 22,
        };
        let cx = Cx::new(Host::plain(), grid, None);
        Shell::new(w, cx, "/dev/null".into(), mpsc::channel().0)
    }

    #[test]
    fn sample_fills_every_view() {
        let mut sh = shell();
        sh.w.sample();
        for view in View::ALL {
            sh.w.config.part.mem.view = *view;
            let screen = sh.text();
            assert!(screen.contains("57% 18.1/32 GB"), "{screen}");
            assert!(screen.contains('⣿'), "{view:?}:\n{screen}");
            let last = screen.lines().last().unwrap();
            assert!(!last.contains("swap"), "no marks\n{screen}");
        }
        sh.w.config.detail = Detail::Full;
        let screen = sh.text();
        assert!(
            screen.contains("firefox") && screen.contains("zram"),
            "{screen}"
        );
    }

    #[test]
    fn top_edge_and_full_box_without_swap() {
        let mut sh = shell();
        sh.w.config.part.mem.view = View::Graph;
        for _ in 0..100 {
            sh.w.push(mem(16, 0));
        }
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(l[0].starts_with("╭─┐mem┌"), "{screen}");
        assert!(l[0].ends_with("┐50% 16.0/32 GB┌────╮"), "{screen}");
        assert!(!screen.contains('▲'), "no swap, no lower half\n{screen}");
        assert!(l[8].ends_with("⣿│") && l[5].ends_with("⣿│"), "{screen}");
        assert!(l[4].ends_with(" │"), "half full\n{screen}");
    }

    #[test]
    fn swap_in_use_gets_the_lower_half() {
        let mut sh = shell();
        sh.w.config.part.mem.view = View::Mirror;
        for _ in 0..100 {
            sh.w.push(mem(16, 2));
        }
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        // 8 inside rows: 4 up, the label, 3 down.
        assert!(l[5].contains("used ▲▼ swap 2.0 GB"), "{screen}");
        assert!(l[4].ends_with("⣿│") && l[1].ends_with(" │"), "{screen}");
        assert!(
            l[6].ends_with("⠿│") && l[7].ends_with(" │"),
            "25% swap\n{screen}"
        );
        sh.w.config.part.mem.lower = Lower::Cache;
        assert!(sh.text().contains("used ▲▼ cache 4.0 GB"));
        sh.w.config.part.mem.view = View::Graph;
        assert!(!sh.text().contains('▲'));
    }

    #[test]
    fn more_detail_is_the_amounts_column() {
        let mut sh = shell();
        assert!(!sh.text().contains("avail"), "simple: the graph alone");
        sh.w.config.detail = Detail::More;
        for _ in 0..100 {
            sh.w.push(mem(16, 2));
        }
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        // 8 inside rows, 5 amounts centred: rows 2..=6.
        assert!(l[2].ends_with("  used  16.0 GB│"), "{screen}");
        assert!(l[3].ends_with("  avail 16.0 GB│"), "{screen}");
        assert!(
            l[4].ends_with("  cache 14.0 GB│"),
            "available − free\n{screen}"
        );
        assert!(l[5].ends_with("  free   2.0 GB│"), "{screen}");
        assert!(l[6].ends_with("  swap   2.0 GB│"), "{screen}");
        assert!(!screen.contains('▲'), "no centre label\n{screen}");
        // Strata left of the column: used and cache solid, free (2 of 32 GB) a stipple at
        // the very top.
        assert!(l[8].starts_with("│⣿") && l[3].starts_with("│⣿"), "{screen}");
        assert!(!l[1].starts_with("│⣿"), "{screen}");
        // No swap on the machine: no swap row.
        let mut m = mem(16, 0);
        m.swap_total = 0;
        m.swap_free = 0;
        sh.w.push(m);
        assert!(!sh.text().contains("swap"));
        // Too narrow for it: the graph takes the box.
        (sh.cx.grid.cols, sh.cx.grid.rows) = (24, 10);
        assert!(!sh.text().contains("used"));
    }

    #[test]
    fn strata_stack_used_cache_free_from_the_bottom() {
        // 32 dot rows; used 50%, cache 25%, free the rest.
        let at = |level| stratum(level, 32, 0.5, 0.25);
        assert_eq!(
            (at(0), at(15), at(16), at(23), at(24), at(31)),
            (0, 0, 1, 1, 2, 2)
        );
        assert_eq!(stratum(0, 32, 0.0, 0.0), 2, "all free");
    }

    #[test]
    fn top_process_while_memory_is_short() {
        let mut sh = shell();
        sh.w.push(mem(16, 0));
        sh.w.top = Some(("firefox".into(), 3 * GIB));
        assert!(!sh.text().contains("firefox"), "50%: not short");
        sh.w.push(mem(28, 0));
        let screen = sh.text();
        assert!(
            screen.lines().last().unwrap().contains("┘firefox 3.0 GB└"),
            "{screen}"
        );
        sh.w.change(Setting::Top, -1, &mut sh.cx);
        assert_eq!(sh.w.config.part.mem.top, 70);
        sh.w.config.part.mem.top = 0;
        assert!(!sh.text().contains("firefox"), "never");
    }

    #[test]
    fn swap_marks_in_the_bottom_edge() {
        let mut sh = shell();
        sh.w.push(mem(16, 3));
        let last = |sh: &mut Shell<MemWidget>| sh.text().lines().last().unwrap().to_string();
        assert!(!last(&mut sh).contains("swap"), "under half the swap");
        sh.w.push(mem(16, 4));
        assert!(
            last(&mut sh).starts_with("╰─┘swap 4.0 GB└─"),
            "{}",
            last(&mut sh)
        );
        // Reading back shows at any share, and stays a moment after a burst.
        sh.w.push(mem(16, 1));
        let t0 = Instant::now();
        sh.w.swapped_in(150e3, t0);
        assert!(!last(&mut sh).contains("swap"), "under 200 KB/s");
        sh.w.swapped_in(1.2e6, t0);
        assert!(
            last(&mut sh).starts_with("╰─┘swap 1.0 GB in 1.2 MB/s└─"),
            "{}",
            last(&mut sh)
        );
        sh.w.swapped_in(0.0, t0 + Duration::from_secs(1));
        assert!(last(&mut sh).contains("in 1.2 MB/s"), "held");
        sh.w.swapped_in(0.0, t0 + SWAP_IN_HOLD);
        assert!(!last(&mut sh).contains("swap"));
        // Beside the top process.
        sh.w.push(mem(28, 6));
        sh.w.top = Some(("firefox".into(), 3 * GIB));
        let line = last(&mut sh);
        assert!(
            line.starts_with("╰─┘swap 6.0 GB└─") && line.contains("┘firefox 3.0 GB└"),
            "{line}"
        );
        sh.w.config.part.mem.warn.swap = 0;
        sh.w.config.part.mem.warn.swap_in = 0;
        sh.w.swapped_in(9e6, t0);
        assert!(!last(&mut sh).contains("swap"), "never");
    }

    #[test]
    fn warning_colors() {
        use ratatui::style::Color;
        let mut sh = shell();
        sh.w.config.detail = Detail::More;
        sh.w.push(mem(16, 2));
        let colors = sh.w.config.colors.resolve();
        let (accent, alarm) = (
            rammi::color::color(colors.accent),
            rammi::color::color(colors.alarm),
        );
        // The fg of the first cell of `text` on the screen.
        let fg = |sh: &mut Shell<MemWidget>, text: &str| -> Color {
            let screen = sh.text();
            let (y, line) = screen
                .lines()
                .enumerate()
                .find(|(_, l)| l.contains(text))
                .unwrap_or_else(|| panic!("{text}\n{screen}"));
            let x = line[..line.find(text).unwrap()].chars().count();
            let (cols, rows) = (sh.cx.grid.cols, sh.cx.grid.rows);
            let mut t =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(cols, rows)).unwrap();
            t.draw(|f| sh.draw(f)).unwrap();
            t.backend().buffer()[(x as u16, y as u16)].fg
        };
        assert_eq!(fg(&mut sh, "50%"), accent);
        assert_ne!(fg(&mut sh, "2.0 GB"), accent);
        sh.w.pressure = Some(9.0);
        assert_eq!(fg(&mut sh, "50%"), accent);
        sh.w.pressure = Some(12.0);
        assert_eq!(fg(&mut sh, "50%"), alarm);
        sh.w.push(mem(16, 5));
        assert_eq!(fg(&mut sh, "5.0 GB"), accent, "the amounts' swap");
        sh.w.config.part.mem.warn.pressure = 0;
        assert_eq!(fg(&mut sh, "50%"), accent, "never");
    }

    #[test]
    fn settings_rows_follow_the_view() {
        let mut sh = shell();
        assert_eq!(
            sh.w.settings(false),
            [
                Setting::Interval,
                Setting::View,
                Setting::Detail,
                Setting::Top
            ]
        );
        assert!(!sh.w.row(Setting::Detail).child && !sh.w.row(Setting::Top).child);
        sh.w.change(Setting::View, 1, &mut sh.cx);
        assert_eq!(sh.w.settings(true)[2..4], [Setting::View, Setting::Graph]);
        assert!(sh.w.row(Setting::Graph).child, "under View");
        sh.w.change(Setting::View, 1, &mut sh.cx);
        assert_eq!(sh.w.settings(true)[2..4], [Setting::View, Setting::Lower]);
        assert!(sh.w.row(Setting::Lower).child);
        assert_eq!(sh.w.settings(true)[0], Setting::Size);
    }

    #[test]
    fn full_detail_is_btops_rows_with_sparklines_and_zram() {
        let mut sh = shell();
        sh.w.config.detail = Detail::Full;
        for _ in 0..100 {
            sh.w.push(mem(16, 2));
        }
        sh.w.zram = Some(Zram {
            stored: 7 * GIB,
            ram: 2 * GIB,
        });
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(
            l[1].contains(" used ") && l[1].ends_with("16.0 GB│"),
            "{screen}"
        );
        assert!(
            l[1].contains("used  ⣤⣤⣤"),
            "used's sparkline, half full\n{screen}"
        );
        assert!(l[5].contains(" swap "), "{screen}");
        assert!(
            l[6].contains(" zram ") && l[6].ends_with("3.5× 2.0 GB│"),
            "{screen}"
        );
        assert!(
            l[5].starts_with("│⣿"),
            "the strata stay at the left\n{screen}"
        );
    }

    #[test]
    fn full_detail_lists_the_top_commands_under_the_graph() {
        let mut sh = shell();
        sh.w.config.detail = Detail::Full;
        for _ in 0..100 {
            sh.w.push(mem(16, 2));
        }
        sh.w.list = vec![("firefox".into(), 4 * GIB), ("zed".into(), GIB)];
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        // 8 inside rows: the graph keeps 5, the list takes 3, beside the column.
        assert!(
            l[6].starts_with("│ firefox ") && l[6].contains("4.0 GB"),
            "{screen}"
        );
        assert!(l[7].starts_with("│ zed "), "{screen}");
        assert!(l[1].contains(" used "), "the column stays\n{screen}");
    }

    #[test]
    fn any_size_draws() {
        let mut sh = shell();
        sh.w.push(mem(30, 3));
        sh.w.top = Some(("a-very-long-process-name".into(), 30 * GIB));
        for view in View::ALL {
            sh.w.config.part.mem.view = *view;
            for cols in 1..90 {
                for rows in [1, 2, 3, 4, 5, 8, 12, 30] {
                    (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, rows);
                    sh.text();
                }
            }
        }
    }

    #[test]
    fn at_the_default_size_strata_and_amounts_fit() {
        let mut sh = shell();
        sh.w.config.detail = Detail::More;
        (sh.cx.grid.cols, sh.cx.grid.rows) = sh.w.config.panel_cells();
        for _ in 0..100 {
            sh.w.push(mem(16, 2));
        }
        let screen = sh.text();
        for label in ["used", "avail", "cache", "free", "swap"] {
            assert!(screen.contains(label), "{label}\n{screen}");
        }
        assert!(screen.lines().nth(6).unwrap().starts_with("│⣿"), "{screen}");
    }
}

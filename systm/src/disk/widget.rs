//! The disk box on rammi::shell:
//!
//!   ╭─┐disk┌───────────────┐r 1.2 MB/s w 30 KB/s┌────╮
//!   │root ⣿⣿⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀   5% 89G/1.9T│
//!   │boot ⣿⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀  6% 219M/4.0G│
//!   │                                            │
//!   │                    ⢀⣀  ⣀⡀                  │
//!   │⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣠⣴⣿⣿⣦⣴⣿⣿⣦⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀│
//!   ╰────────────────────────────────────────────╯
//!
//! A meter per filesystem (one per device), colored along the gradient; below them, read +
//! write as one graph scaled to its peak, when there are rows to spare.
//!
//! More detail (`detail::Detail`) gives each meter row its device's read and write rates
//! (`root ⣿⣀⣀ 5% 89G/1.9T r 1.2M w 30K`; the meter gives way first when the row is short)
//! and puts the hottest disk's temperature in the top edge. Full detail replaces the I/O
//! graph with one per physical disk, reads mirrored over writes (`draw_disks`).

use std::collections::BTreeMap;
use std::time::Instant;

use rammi::colors::{Names, cycle};
use rammi::list::Row;
use rammi::shell::{Cx, Draw, Tx, Widget};
use ratatui::buffer::Buffer;
use ratatui::layout::{Margin, Rect};
use ratatui::style::Style;
use unicode_width::UnicodeWidthStr;

use super::DiskConfig;
use super::mounts::{DiskSampler, Mount, Reading};
use crate::common::{self, on_off};
use crate::config::{INTERVALS_MS, SizePreset, interval_label};
use crate::detail::{self, Bar, Detail, Line};
use crate::graph::{self, Scale};
use crate::history::{History, SAMPLES, wave};
use crate::sample::{Every, Sampler};
use crate::units;

const HISTORY: usize = 1024;
/// The I/O graph's top is at least this (bytes a second), so a quiet disk looks quiet.
const IO_FLOOR: f64 = 1e6;
/// Names are cut to this.
const NAME_W: usize = 8;
/// The I/O graph needs this many rows to be worth drawing.
const IO_MIN_ROWS: u16 = 2;
/// Full detail: a disk's graph takes at least this many rows.
const DISK_ROWS: u16 = 2;
/// A disk's graph keeps at least this many columns, or goes.
const GRAPH_MIN: u16 = 4;
/// `units::rate_brief` gives at most four characters.
const RATE_W: u16 = 4;
/// `r 0.4M w 120K` at its widest (`units::rate_brief` gives at most four characters).
const RATES_W: u16 = 13;
/// Samples of each disk's reads and writes kept for its graph.
const SPARK: usize = HISTORY;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Size,
    Interval,
    Detail,
    Io,
    Graph,
}

pub struct DiskWidget {
    pub config: DiskConfig,
    sampler: DiskSampler,
    pub reading: Reading,
    io: History,
    every: Every,
    /// Full detail: each physical disk's reads and writes, bytes a second.
    disk_io: BTreeMap<String, (History, History)>,
}

impl DiskWidget {
    pub fn new(config: DiskConfig) -> DiskWidget {
        let mut w = DiskWidget {
            every: Every::new(config.interval(), Instant::now()),
            config,
            sampler: DiskSampler::new(),
            reading: Reading::default(),
            io: History::new(HISTORY),
            disk_io: BTreeMap::new(),
        };
        w.sampler.more = w.config.detail != Detail::Simple;
        if let Some(r) = w.sampler.sample() {
            w.push(r);
        }
        w
    }

    pub fn push(&mut self, r: Reading) {
        if let (Some(rd), Some(wr)) = (r.read, r.write) {
            self.io.push(rd + wr);
        }
        if self.config.detail == Detail::Full {
            for disk in &self.sampler.disks {
                let Some(&(rd, wr)) = r.devices.get(disk) else {
                    continue;
                };
                let (reads, writes) = (self.disk_io.entry(disk.clone()))
                    .or_insert_with(|| (History::new(SPARK), History::new(SPARK)));
                reads.push(rd);
                writes.push(wr);
            }
        } else {
            self.disk_io.clear();
        }
        self.reading = r;
    }

    /// `r 1.2M w 30K` for each mount's row; `None` without more detail. A mount whose
    /// device has no rates yet gets an empty string.
    fn mount_rates(&self) -> Option<Vec<String>> {
        if self.config.detail == Detail::Simple {
            return None;
        }
        Some(
            self.reading
                .mounts
                .iter()
                .map(|m| match self.reading.devices.get(&m.dev) {
                    Some(&(r, w)) => {
                        format!("r {} w {}", units::rate_brief(r), units::rate_brief(w))
                    }
                    None => String::new(),
                })
                .collect(),
        )
    }

    /// Full detail: the `fit` busiest disks over their newest `samples`, in name order; and
    /// how many are left out.
    fn pick_disks(&self, fit: usize, samples: usize) -> (Vec<&str>, usize) {
        let mut busy: Vec<(&str, f64)> = (self.disk_io.iter())
            .map(|(disk, (reads, writes))| {
                let sum = |h: &History| h.recent(samples).iter().sum::<f64>();
                (disk.as_str(), sum(reads) + sum(writes))
            })
            .collect();
        busy.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
        let hidden = busy.len().saturating_sub(fit);
        let mut shown: Vec<&str> = busy.into_iter().take(fit).map(|(d, _)| d).collect();
        shown.sort();
        (shown, hidden)
    }

    /// Full detail in place of the I/O graph: per physical disk a mirrored graph, reads up
    /// and writes down on the disk's scale, its name at the left and its rates at the right
    /// (`r` on the top row, `w` on the bottom). Disks that don't fit leave the busiest and a
    /// `+2` under the last name. Without the I/O graph, a row of rates per disk instead.
    fn draw_disks(&self, buf: &mut Buffer, area: Rect, d: &Draw<'_, ()>) {
        let s = d.styles;
        let io = self.config.part.disk.io;
        let rows = area.height as usize;
        let fit = match io {
            true => rows / DISK_ROWS as usize,
            // A row for the `+2` when they don't all fit.
            false if self.disk_io.len() > rows => rows.saturating_sub(1),
            false => rows,
        };
        let (shown, hidden) = self.pick_disks(fit, area.width as usize * 2);
        if shown.is_empty() {
            return;
        }
        let names: Vec<String> = shown.iter().map(|n| rammi::frame::cut(n, NAME_W)).collect();
        let more = (hidden > 0).then(|| format!("+{hidden}"));
        if !io {
            let mut lines: Vec<Line> = (shown.iter().zip(&names))
                .map(|(disk, name)| {
                    let (rd, wr) = self.disk_rates(disk);
                    Line {
                        label: name.clone(),
                        label_style: s.soft,
                        bar: Bar::None,
                        value: format!("r {} w {}", units::rate(rd), units::rate(wr)),
                        value_style: s.plain,
                    }
                })
                .collect();
            if let Some(more) = more {
                lines.push(Line {
                    label: more,
                    label_style: s.dim,
                    bar: Bar::None,
                    value: String::new(),
                    value_style: s.plain,
                });
            }
            detail::draw_lines(buf, area, &lines, d.colors, s.soft);
            return;
        }
        let name_w = (names.iter().chain(&more))
            .map(|n| n.width())
            .max()
            .unwrap_or(0) as u16;
        // A fixed width, so the graphs keep theirs as the rates change.
        let value_w = 2 + RATE_W;
        // Narrow boxes drop the rates first, then the names.
        let (name_w, value_w) = match area.width {
            w if w >= name_w + 1 + GRAPH_MIN + 1 + value_w => (name_w, value_w),
            w if w >= name_w + 1 + GRAPH_MIN => (name_w, 0),
            _ => (0, 0),
        };
        let graph_x = area.x + if name_w > 0 { name_w + 1 } else { 0 };
        let graph_w = (area.width + area.x)
            .saturating_sub(graph_x + if value_w > 0 { value_w + 1 } else { 0 });
        if graph_w < GRAPH_MIN {
            return;
        }
        // Rows to spare go to a blank row between disks, if there are enough, then to the
        // graphs, the first ones first.
        let k = shown.len() as u16;
        let spare = area.height - k * DISK_ROWS;
        let gaps = if spare >= k - 1 { k - 1 } else { 0 };
        let (each, extra) = ((area.height - gaps) / k, (area.height - gaps) % k);
        let colors = d.colors;
        let read = |f: f64| colors.gradient_at(f);
        let write = |f: f64| graph::complement(colors.gradient_at(f));
        let mut y = area.y;
        for (i, (disk, name)) in shown.iter().zip(&names).enumerate() {
            let h = each + u16::from((i as u16) < extra);
            let (reads, writes) = &self.disk_io[*disk];
            let n = graph_w as usize * 2;
            let (rd, wr) = (reads.recent(n), writes.recent(n));
            let both: Vec<f64> = rd.iter().chain(&wr).copied().collect();
            let top = Scale::Auto { floor: IO_FLOOR }.top(&both);
            let dots = h as usize * 4;
            graph::mirror_in(
                &rd,
                &wr,
                graph_w,
                (dots / 2, dots - dots / 2),
                [Scale::Fixed(top); 2],
                [&read, &write],
            )
            .draw(buf, Rect::new(graph_x, y, graph_w, h));
            if name_w > 0 {
                buf.set_string(area.x, y, name, s.soft);
                if let Some(more) = more.as_ref().filter(|_| i + 1 == shown.len()) {
                    buf.set_string(area.x, y + h - 1, more, s.dim);
                }
            }
            if value_w > 0 {
                let (r, w) = self.disk_rates(disk);
                let x = area.right() - value_w;
                for (row, what, v) in [(y, "r", r), (y + h - 1, "w", w)] {
                    buf.set_string(x, row, what, s.soft);
                    let v = format!("{:>w$}", units::rate_brief(v), w = RATE_W as usize);
                    buf.set_string(x + 2, row, v, s.plain);
                }
            }
            y += h + u16::from(gaps > 0);
        }
    }

    /// A disk's newest read and write rates.
    fn disk_rates(&self, disk: &str) -> (f64, f64) {
        match self.disk_io.get(disk) {
            Some((r, w)) => (r.last().unwrap_or(0.0), w.last().unwrap_or(0.0)),
            None => (0.0, 0.0),
        }
    }

    fn readings(&self, d: &Draw<'_, ()>) -> Vec<(String, Style)> {
        let s = d.styles;
        let (Some(r), Some(w)) = (self.reading.read, self.reading.write) else {
            return Vec::new();
        };
        let mut parts = vec![
            ("r ".into(), s.soft),
            (units::rate(r), common::value(d.colors)),
            (" w ".into(), s.soft),
            (units::rate(w), s.plain),
        ];
        if self.config.detail != Detail::Simple
            && let Some(t) = self.reading.hottest()
        {
            parts.push((format!(" {t:.0}°"), s.plain));
        }
        parts
    }
}

/// `  5% 89G/1.9T`: the right of a meter row.
fn amount(m: &Mount) -> String {
    format!(
        "{:>3.0}% {}/{}",
        m.used_frac() * 100.0,
        units::size_short(m.used),
        units::size_short(m.total)
    )
}

/// Meter rows for `mounts` in `area` (as many as fit): name, meter, amount, and with more
/// detail each one's rates. Returns the rows used.
fn draw_meters(
    buf: &mut Buffer,
    area: Rect,
    mounts: &[Mount],
    rates: Option<&[String]>,
    d: &Draw<'_, ()>,
) -> u16 {
    let s = d.styles;
    let rows = (mounts.len() as u16).min(area.height);
    let shown = &mounts[..rows as usize];
    let names: Vec<String> = shown
        .iter()
        .map(|m| rammi::frame::cut(&m.name, NAME_W))
        .collect();
    let amounts: Vec<String> = shown.iter().map(amount).collect();
    let name_w = names.iter().map(|n| n.width()).max().unwrap_or(0) as u16;
    let amount_w = amounts.iter().map(|a| a.width()).max().unwrap_or(0) as u16;
    let rates = rates.map(|r| &r[..rows as usize]);
    // A fixed width, so the meters keep theirs as the rates change.
    let rates_w = match rates {
        Some(_) => RATES_W,
        None => 0,
    };
    // The rates go before the amount when the row is too short for both.
    let rates_space = if rates_w > 0 && area.width >= name_w + 1 + amount_w + 1 + rates_w {
        rates_w + 1
    } else {
        0
    };
    for (i, m) in shown.iter().enumerate() {
        let y = area.y + i as u16;
        let mut x = area.x;
        let right = area.right() - rates_space;
        if rates_space > 0
            && let Some(r) = rates.and_then(|r| r.get(i))
        {
            let r = format!("{r:>w$}", w = rates_w as usize);
            buf.set_string(right + 1, y, r, s.plain);
        }
        // Narrow boxes drop the meter first, then the amount.
        let meter_w = area
            .width
            .saturating_sub(name_w + 1 + amount_w + 1 + rates_space);
        buf.set_string(x, y, &names[i], s.soft);
        x += name_w + 1;
        if meter_w >= 4 {
            crate::detail::meter(buf, x, y, meter_w, m.used_frac(), d.colors, s.soft);
        }
        if area.width >= name_w + 1 + amount_w + rates_space {
            let a = format!("{:>w$}", amounts[i], w = amount_w as usize);
            buf.set_string(right - amount_w, y, a, s.plain);
        }
    }
    rows
}

impl Widget for DiskWidget {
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
        const GB: u64 = 1 << 30;
        self.sampler.disks = vec!["nvme0n1".into(), "sda".into()];
        (self.io, self.disk_io) = (History::new(HISTORY), BTreeMap::new());
        let mount = |name: &str, path: &str, dev: &str, total: u64, used: u64| Mount {
            name: name.into(),
            path: path.into(),
            dev: dev.into(),
            total: total * GB,
            used: used * GB,
        };
        for i in 0..SAMPLES {
            let rate = |seed: f64, top: f64| top * wave(i, seed).powi(2);
            let (r, w) = (rate(0.6, 2.1e8), rate(2.9, 9e7));
            let (slow_r, slow_w) = (rate(4.4, 6e7), rate(1.7, 4e7));
            self.push(Reading {
                mounts: vec![
                    mount("root", "/", "nvme0n1p2", 930, 412),
                    mount("boot", "/boot", "nvme0n1p1", 4, 1),
                    mount("media", "/mnt/media", "sda1", 3726, 2870),
                ],
                read: Some(r + slow_r),
                write: Some(w + slow_w),
                devices: [
                    ("nvme0n1", (r, w)),
                    ("nvme0n1p2", (r, w)),
                    ("nvme0n1p1", (0.0, 0.0)),
                    ("sda", (slow_r, slow_w)),
                    ("sda1", (slow_r, slow_w)),
                ]
                .map(|(d, rates)| (d.to_string(), rates))
                .into(),
                temps: vec![("nvme0n1".into(), 43.0), ("sda".into(), 36.0)],
            });
        }
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, ()>) {
        let s = d.styles;
        let parts = self.readings(d);
        common::frame(buf, area, "disk", &parts, s);
        let inside = area.inner(Margin::new(1, 1));
        if inside.is_empty() {
            return;
        }
        if self.reading.mounts.is_empty() {
            common::centred(buf, inside, "no disks found", s.soft);
            return;
        }
        let rates = self.mount_rates();
        let used = draw_meters(buf, inside, &self.reading.mounts, rates.as_deref(), d);
        // A blank row between the meters and the graph.
        let top = used + 1;
        if inside.height <= top {
            return;
        }
        let rest = Rect {
            y: inside.y + top,
            height: inside.height - top,
            ..inside
        };
        let io = self.config.part.disk.io;
        if self.config.detail == Detail::Full && !self.disk_io.is_empty() {
            self.draw_disks(buf, rest, d);
            return;
        }
        if !io || rest.height < IO_MIN_ROWS {
            return;
        }
        let rect = rest;
        let values = self.io.recent(rect.width as usize * 2);
        graph::draw(
            buf,
            rect,
            &values,
            self.config.graph,
            Scale::Auto { floor: IO_FLOOR },
            d.colors,
        );
        d.grid(buf, rect);
    }

    fn tick(&mut self, _: &mut Cx) {
        self.sampler.more = self.config.detail != Detail::Simple;
        if self.every.due(Instant::now())
            && let Some(r) = self.sampler.sample()
        {
            self.push(r);
        }
    }

    fn settings(&self, panel: bool) -> Vec<Setting> {
        let mut rows = Vec::new();
        if panel {
            rows.push(Setting::Size);
        }
        rows.extend([Setting::Interval, Setting::Detail, Setting::Io]);
        // Full detail's per-disk graphs are mirrored, which has no line style.
        if self.config.part.disk.io && self.config.detail != Detail::Full {
            rows.push(Setting::Graph);
        }
        rows
    }

    fn row(&self, s: Setting) -> Row {
        let c = &self.config;
        match s {
            Setting::Size => common::row("Size", c.size.name()),
            Setting::Interval => common::row("Interval", interval_label(c.interval_ms)),
            Setting::Detail => common::row("Detail", c.detail.name()),
            Setting::Io => common::row("I/O graph", on_off(c.part.disk.io)),
            Setting::Graph => common::row("Style", c.graph.name()).child(),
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
            Setting::Detail => c.detail = cycle(Detail::ALL, c.detail, dir),
            Setting::Io => c.part.disk.io = !c.part.disk.io,
            Setting::Graph => c.graph = cycle(graph::Style::ALL, c.graph, dir),
        }
    }
}

#[cfg(test)]
mod tests {

    use rammi::host::Host;
    use rammi::shell::Shell;

    use super::*;

    const GIB: u64 = 1 << 30;

    fn shell() -> Shell<DiskWidget> {
        let config = super::super::defaults();
        let (cols, rows) = config.panel_cells();
        let mut w = DiskWidget::new(config);
        (w.reading, w.io) = (Reading::default(), History::new(HISTORY));
        Shell::for_test(w, Host::plain(), cols, rows, None)
    }

    fn reading(io: f64) -> Reading {
        Reading {
            mounts: vec![
                Mount {
                    name: "root".into(),
                    path: "/".into(),
                    dev: "nvme0n1p2".into(),
                    total: 1900 * GIB,
                    used: 950 * GIB,
                },
                Mount {
                    name: "boot".into(),
                    path: "/boot".into(),
                    dev: "nvme0n1p1".into(),
                    total: 4 * GIB,
                    used: GIB / 4,
                },
            ],
            read: Some(io),
            write: Some(io / 2.0),
            devices: [
                ("nvme0n1".to_string(), (io, io / 2.0)),
                ("nvme0n1p2".to_string(), (io, io / 2.0 - 3e4)),
                ("nvme0n1p1".to_string(), (0.0, 3e4)),
            ]
            .into(),
            temps: vec![("nvme0n1".into(), 41.2)],
        }
    }

    #[test]
    fn meters_per_filesystem_and_io_below() {
        let mut sh = shell();
        for _ in 0..100 {
            sh.w.push(reading(4e6));
        }
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(l[0].starts_with("╭─┐disk┌"), "{screen}");
        assert!(l[0].contains("┐r 4.0 MB/s w 2.0 MB/s┌"), "{screen}");
        assert!(
            l[1].starts_with("│root ⣿") && l[1].ends_with(" 50% 950G/1.9T│"),
            "{screen}"
        );
        assert!(
            l[2].starts_with("│boot ⣿⡇⣀") && l[2].ends_with("  6% 256M/4.0G│"),
            "{screen}"
        );
        // Half the root meter lit.
        let meter: String = l[1].chars().skip(6).take_while(|c| *c != ' ').collect();
        let lit = meter.chars().filter(|&c| c == '⣿').count();
        assert!(
            lit * 2 >= meter.chars().count() - 1 && lit * 2 <= meter.chars().count() + 1,
            "{meter}"
        );
        assert!(
            l[3].trim_matches('│').trim().is_empty(),
            "gap row\n{screen}"
        );
        assert!(
            l[6].ends_with("⣿│"),
            "io graph, 6 MB/s of a 10 MB/s top\n{screen}"
        );
        sh.w.config.part.disk.io = false;
        assert!(!sh.text().lines().nth(6).unwrap().contains('⣿'));
    }

    #[test]
    fn no_disks_says_so() {
        let mut sh = shell();
        assert!(sh.text().contains("no disks found"));
    }

    #[test]
    fn settings_rows_follow_io() {
        let mut sh = shell();
        assert_eq!(
            sh.w.settings(false),
            [
                Setting::Interval,
                Setting::Detail,
                Setting::Io,
                Setting::Graph
            ]
        );
        assert!(sh.w.row(Setting::Graph).child, "under I/O graph");
        assert!(!sh.w.row(Setting::Io).child);
        sh.w.change(Setting::Io, 1, &mut sh.cx);
        assert_eq!(
            sh.w.settings(true),
            [
                Setting::Size,
                Setting::Interval,
                Setting::Detail,
                Setting::Io
            ]
        );
    }

    #[test]
    fn simple_leaves_out_rates_and_temperature() {
        let mut sh = shell();
        sh.w.push(reading(4e6));
        let screen = sh.text();
        assert!(
            !screen.contains("41°") && !screen.contains("r 4.0M"),
            "{screen}"
        );
    }

    #[test]
    fn more_detail_gives_each_mount_its_rates_and_the_edge_the_temperature() {
        let mut sh = shell();
        sh.w.config.detail = Detail::More;
        for _ in 0..100 {
            sh.w.push(reading(4e6));
        }
        let screen = sh.text();
        let l: Vec<_> = screen.lines().collect();
        assert!(l[0].contains("┐r 4.0 MB/s w 2.0 MB/s 41°┌"), "{screen}");
        assert!(
            l[1].starts_with("│root ⣿") && l[1].ends_with(" 50% 950G/1.9T r 4.0M w 2.0M│"),
            "{screen}"
        );
        assert!(
            l[2].starts_with("│boot ⡇") && l[2].ends_with("  6% 256M/4.0G    r 0B w 30K│"),
            "{screen}"
        );
        // Narrow: the meter goes, then the rates.
        (sh.cx.grid.cols, sh.cx.grid.rows) = (36, 8);
        let l1 = sh.text().lines().nth(1).unwrap().to_string();
        assert_eq!(l1, "│root   50% 950G/1.9T r 4.0M w 2.0M│");
        (sh.cx.grid.cols, sh.cx.grid.rows) = (24, 8);
        let l1 = sh.text().lines().nth(1).unwrap().to_string();
        assert!(l1.ends_with(" 50% 950G/1.9T│"), "{l1}");
    }

    /// The shell at full detail with `disks`, each read at its rate (and written at half
    /// that) for 100 samples, every other one quiet.
    fn full(disks: &[(&str, f64)]) -> Shell<DiskWidget> {
        let mut sh = shell();
        sh.w.config.detail = Detail::Full;
        sh.w.sampler.disks = disks.iter().map(|(d, _)| d.to_string()).collect();
        for i in 0..100 {
            let mut r = reading(4e6);
            for (disk, rate) in disks {
                let rate = rate * (i % 2) as f64;
                r.devices.insert(disk.to_string(), (rate, rate / 2.0));
            }
            sh.w.push(r);
        }
        sh
    }

    fn at(sh: &mut Shell<DiskWidget>, cols: u16, rows: u16) -> Vec<String> {
        (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, rows);
        sh.text().lines().map(str::to_string).collect()
    }

    #[test]
    fn full_detail_puts_a_graph_per_disk_in_place_of_the_io_graph() {
        let mut sh = full(&[("nvme0n1", 4e6)]);
        for cols in [46, 80] {
            let l = at(&mut sh, cols, 8);
            let screen = l.join("\n");
            // 6 inside rows: 2 meters, a gap, the disk's graph in the other 3.
            assert!(
                l[1].ends_with(" r 4.0M w 2.0M│"),
                "more's rates stay\n{screen}"
            );
            assert!(
                l[4].starts_with("│nvme0n1 ") && l[4].ends_with(" r 4.0M│"),
                "{screen}"
            );
            assert!(l[6].starts_with("│        ") && l[6].ends_with(" w 2.0M│"));
            // Reads (4M of a 5M top) grow up into the top row, writes (2M) down a little.
            assert!(l[4].contains('⢰') && l[5].contains('⢸'), "{screen}");
            assert!(!l[6].contains('⢸'), "{screen}");
        }
        let l = at(&mut sh, 60, 14);
        let screen = l.join("\n");
        // 9 rows for the one disk: its name and reads at the top, writes at the bottom.
        assert!(
            l[4].starts_with("│nvme0n1 ") && l[4].ends_with(" r 4.0M│"),
            "{screen}"
        );
        assert!(l[12].ends_with(" w 2.0M│"), "{screen}");
        assert!(l[8].contains('⢸'), "{screen}");
    }

    #[test]
    fn full_detail_shows_the_busiest_disks_that_fit_and_counts_the_rest() {
        let disks = [
            ("nvme0n1", 1e6),
            ("nvme1n1", 8e6),
            ("sda", 3e6),
            ("sdb", 0.0),
            ("sdc", 2e6),
        ];
        let mut sh = full(&disks);
        for cols in [46, 80] {
            let l = at(&mut sh, cols, 8);
            let screen = l.join("\n");
            assert!(
                l[4].starts_with("│nvme1n1 ") && l[4].ends_with(" r 8.0M│"),
                "the busiest\n{screen}"
            );
            assert!(
                l[6].starts_with("│+4 ") && l[6].ends_with(" w 4.0M│"),
                "{screen}"
            );
        }
        // 9 rows: four disks of 2 rows, the first gets the odd one; sdb, the quietest, goes.
        let l = at(&mut sh, 60, 14);
        let screen = l.join("\n");
        let names: Vec<&str> = l[4..13]
            .iter()
            .map(|r| r.trim_start_matches('│').split(' ').next().unwrap())
            .collect();
        assert_eq!(
            names,
            ["nvme0n1", "", "", "nvme1n1", "", "sda", "", "sdc", "+1"],
            "{screen}"
        );
        assert!(l[6].ends_with(" w 0.5M│") && l[12].ends_with(" w 1.0M│"));
        // Two disks have room for a blank row between them.
        let mut sh = full(&disks[..2]);
        let l = at(&mut sh, 60, 14);
        let screen = l.join("\n");
        assert!(l[4].starts_with("│nvme0n1 ") && l[7].ends_with(" w 0.5M│"));
        assert!(l[8].trim_matches('│').trim().is_empty(), "{screen}");
        assert!(l[9].starts_with("│nvme1n1 ") && l[12].ends_with(" w 4.0M│"));
    }

    #[test]
    fn full_detail_without_the_io_graph_lists_the_disks_rates() {
        let mut sh = full(&[("nvme0n1", 4e6), ("sda", 1e6), ("sdb", 2e6), ("sdc", 0.0)]);
        sh.w.config.part.disk.io = false;
        let l = at(&mut sh, 46, 8);
        let screen = l.join("\n");
        assert!(
            l[4].starts_with("│ nvme0n1 ") && l[4].ends_with(" r 4.0 MB/s w 2.0 MB/s│"),
            "{screen}"
        );
        // Three rows: the two busiest and how many more.
        assert!(
            l[5].starts_with("│ sdb ") && l[5].ends_with(" r 2.0 MB/s w 1.0 MB/s│"),
            "{screen}"
        );
        assert!(l[6].starts_with("│ +2 "), "{screen}");
        assert!(
            !sh.w.settings(false).contains(&Setting::Graph),
            "no style for the disks' graphs"
        );
    }

    #[test]
    fn any_size_draws() {
        let mut sh = shell();
        let mut r = reading(1e9);
        r.mounts[0].name = "a-very-long-mount-name".into();
        sh.w.sampler.disks = vec!["nvme0n1".into(), "a-very-long-disk-name".into()];
        (r.devices).insert("a-very-long-disk-name".into(), (2e9, 0.0));
        for detail in Detail::ALL {
            sh.w.config.detail = *detail;
            sh.w.push(r.clone());
            for io in [true, false] {
                sh.w.config.part.disk.io = io;
                for cols in 1..90 {
                    for rows in [1, 2, 3, 4, 5, 8, 12, 30] {
                        (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, rows);
                        sh.text();
                    }
                }
            }
        }
    }
}

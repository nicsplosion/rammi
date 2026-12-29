//! The box: a row per symbol (symbol, price, change, the day's sparkline), or one ticker
//! line scrolling right to left; "updated h:mm" (or offline) in the bottom edge. Click it,
//! or press `r`, to fetch again. In a panel draga resizes it freely; rows that don't fit
//! step up one at a time (Scroll), and the wheel moves them too.
//!
//!   ╭─────────────────────────────────────────────────╮
//!   │ ^GSPC     6,032.38 +0.41%  ▁▂▂▃▅▄▅▆▆▇▇█▇▇▆▇  │
//!   │ AAPL        195.20 -1.20%  █▇▆▆▅▄▄▃▃▂▂▁▁▂▂▁  │
//!   │ BTC         97,012 +2.03%  ▁▁▂▃▃▄▅▅▆▇██▇▇██  │
//!   ╰───────────────────────────────┘updated 3:40└──╯

use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::{Local, TimeZone};
use rammi::color::{self, Rgb};
use rammi::colors::{Names, Resolved, cycle};
use rammi::frame::{Styles, cut, edge_label};
use rammi::list::{Kind, Row};
use rammi::shell::{Click, Cx, Draw, Tx, Widget};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent, MouseEventKind};
use ratatui::layout::{Margin, Rect};
use ratatui::style::Style;
use unicode_width::UnicodeWidthStr;

use crate::board::{self, Board, Entry};
use crate::config::{
    ChangeColors, Config, Display, Graph, MARKET_DOWN, MARKET_UP, SparkWidth, parse_symbols,
};
use crate::fetch::{Fetcher, Results};
use crate::format::{self, Dir, Part};
use crate::quotes::{BARS, spark_levels, stretched};

const REFRESH_MINUTES: &[u32] = &[2, 5, 10, 15, 30, 60];
const SPARK_WIDTHS: &[SparkWidth] = &[
    SparkWidth::Cols(0),
    SparkWidth::Cols(8),
    SparkWidth::Cols(12),
    SparkWidth::Cols(16),
    SparkWidth::Cols(24),
    SparkWidth::Cols(32),
    SparkWidth::Fill,
];
const CURRENCIES: &[&str] = &["usd", "eur", "gbp", "jpy", "cad", "aud", "chf", "btc"];
/// The Scroll row's steps: seconds per row, 0 off.
const SCROLL_SECONDS: &[u32] = &[0, 1, 2, 4, 8, 15, 30];
/// The ticker moves one column this often.
const TICKER_STEP: Duration = Duration::from_millis(150);
/// The ticker's sparklines are at most this wide.
const TICKER_SPARK: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Stocks,
    Crypto,
    Currency,
    Refresh,
    Display,
    SparkWidth,
    Graph,
    ChangeColors,
    Scroll,
}

pub struct Stok {
    pub config: Config,
    pub board: Board,
    /// Every symbol failed in the last fetch: the first reason.
    pub error: Option<String>,
    fetcher: Option<Fetcher>,
    ticker_start: Instant,
    scrolling: bool,
    /// Rows mode: when the rows started stepping, and how many the wheel moved them.
    rows_start: Instant,
    rows_moved: isize,
    /// Rows mode, more symbols than rows: how many there are.
    overflow: Option<usize>,
    /// Unix seconds, for the drawing; the clock unless a test sets it.
    pub now: Option<u64>,
    /// Where fetched quotes are saved; `None` in tests.
    pub cache_dir: Option<PathBuf>,
}

/// Gains, losses and unchanged, in the chosen colors.
pub struct Moves {
    up: Rgb,
    down: Rgb,
    flat: Rgb,
}

impl Moves {
    pub fn new(mode: ChangeColors, c: &Resolved) -> Moves {
        let (up, down) = match mode {
            ChangeColors::Market => (MARKET_UP, MARKET_DOWN),
            ChangeColors::Theme => {
                let (top, bottom) = (c.gradient_at(1.0), c.gradient_at(0.0));
                // A one-color gradient can't tell them apart.
                if top == bottom {
                    (c.accent, c.border)
                } else {
                    (top, bottom)
                }
            }
        };
        Moves {
            up,
            down,
            flat: c.text,
        }
    }

    pub fn get(&self, d: Dir) -> Rgb {
        match d {
            Dir::Up => self.up,
            Dir::Down => self.down,
            Dir::Flat => self.flat,
        }
    }
}

fn fg(c: Rgb) -> Style {
    Style::new().fg(color::color(c))
}

impl Stok {
    pub fn new(config: Config) -> Stok {
        let board = crate::cache::load(&config).unwrap_or_default();
        Stok {
            config,
            board,
            error: None,
            fetcher: None,
            ticker_start: Instant::now(),
            scrolling: false,
            rows_start: Instant::now(),
            rows_moved: 0,
            overflow: None,
            now: None,
            cache_dir: Some(crate::cache::dir()),
        }
    }

    fn now(&self) -> u64 {
        self.now.unwrap_or_else(crate::cache::now)
    }

    fn refresh(&self) {
        if let Some(f) = &self.fetcher {
            f.refresh();
        }
    }

    fn refetch(&mut self) {
        self.board.retain(&board::ids(&self.config));
        if let Some(f) = &self.fetcher {
            f.reconfigure(self.config.clone());
        }
    }

    /// Older than this (seconds), a quote is marked stale even if no fetch failed.
    fn max_age(&self) -> u64 {
        self.config.refresh_minutes as u64 * 120 + 60
    }

    /// The rows' interval, if they step on their own.
    fn row_step(&self) -> Option<Duration> {
        (self.config.scroll_seconds > 0)
            .then(|| Duration::from_secs(self.config.scroll_seconds as u64))
    }

    /// The first row shown of `n`, at `now`: the steps taken so far and the wheel's.
    fn first_row(&self, n: usize, now: Instant) -> usize {
        let steps = self.row_step().map_or(0, |d| {
            (now.saturating_duration_since(self.rows_start).as_millis() / d.as_millis()) as isize
        });
        (steps + self.rows_moved).rem_euclid(n.max(1) as isize) as usize
    }

    fn rows(&self) -> Vec<(String, Option<&Entry>)> {
        board::ids(&self.config)
            .into_iter()
            .map(|id| {
                let e = self.board.get(&id);
                (
                    e.map_or_else(|| board::id_label(&id), |e| e.quote.label.clone()),
                    e,
                )
            })
            .collect()
    }

    /// The bottom-edge label: longest first; the first that fits is shown.
    fn status_labels(&self) -> Vec<String> {
        let at = (self.board.updated > 0)
            .then(|| Local.timestamp_opt(self.board.updated as i64, 0).single())
            .flatten()
            .map(|t| t.format("%-I:%M").to_string());
        let failed = self.error.is_some()
            || (self.board.attempted > self.board.updated && self.board.updated > 0);
        match (at, failed) {
            (Some(t), false) => vec![format!("updated {t}"), t],
            (Some(t), true) => vec![format!("offline · {t}"), "offline".into()],
            (None, true) => vec!["offline".into()],
            (None, false) => vec![],
        }
    }

    fn draw_rows(
        &self,
        buf: &mut Buffer,
        area: Rect,
        s: &Styles,
        moves: &Moves,
        colors: &Resolved,
    ) {
        let now = self.now();
        let all = self.rows();
        let fits = all.len() <= area.height as usize;
        let first = if fits {
            0
        } else {
            self.first_row(all.len(), Instant::now())
        };
        // Column widths from every row, so they hold still as the rows step.
        let shown: Vec<_> = (0..all.len().min(area.height as usize))
            .map(|i| &all[(first + i) % all.len()])
            .collect();
        let prices: Vec<String> = all
            .iter()
            .map(|(_, e)| e.map_or("…".into(), |e| format::price(e.quote.price)))
            .collect();
        let changes: Vec<String> = all
            .iter()
            .map(|(_, e)| {
                e.map(|e| format::change(e.quote.change_pct))
                    .unwrap_or_default()
            })
            .collect();
        let w = |v: &[String]| v.iter().map(|t| t.width()).max().unwrap_or(0);
        let syms: Vec<String> = all.iter().map(|(l, _)| l.clone()).collect();
        let cols = format::columns(
            area.width as usize,
            w(&syms).min(10),
            w(&prices),
            w(&changes),
            self.config.spark_width.within(area.width as usize),
        );
        let (price_x, change_x, spark_x) = cols.xs(area.width as usize);
        for (i, (label, e)) in shown.iter().enumerate() {
            let y = area.y + i as u16;
            let k = (first + i) % all.len();
            let at = |x: usize| area.x + x as u16;
            buf.set_string(area.x, y, cut(label, cols.sym), s.text);
            let stale = e.is_some_and(|e| self.board.stale(e, now, self.max_age()));
            if cols.price > 0 {
                let p = &prices[k];
                let style = if stale || e.is_none() {
                    s.soft
                } else {
                    s.plain
                };
                buf.set_string(at(price_x + cols.price - p.width()), y, p, style);
            }
            let Some(e) = e else { continue };
            if cols.change > 0 {
                let c = &changes[k];
                let style = if stale {
                    s.soft
                } else {
                    fg(moves.get(format::dir(e.quote.change_pct)))
                };
                buf.set_string(at(change_x + cols.change - c.width()), y, c, style);
            }
            if cols.spark > 0 {
                let d = format::dir(e.quote.change_pct);
                let style =
                    |l| spark_style(l, d, stale, self.config.change_colors, moves, colors, s);
                match self.config.graph {
                    Graph::Bars => {
                        let series = stretched(&e.quote.series, cols.spark);
                        for (k, l) in spark_levels(&series, cols.spark).into_iter().enumerate() {
                            buf.set_string(at(spark_x + k), y, BARS[l].to_string(), style(l));
                        }
                    }
                    Graph::Dots => {
                        let series = stretched(&e.quote.series, cols.spark * 2);
                        let cells = dot_cells(&spark_levels(&series, cols.spark * 2));
                        // A short series ends at the right, as the bars would if wider.
                        let x0 = spark_x + cols.spark - cells.len();
                        for (k, (ch, l)) in cells.into_iter().enumerate() {
                            buf.set_string(at(x0 + k), y, ch.to_string(), style(l));
                        }
                    }
                }
            }
        }
    }

    fn draw_ticker(
        &mut self,
        buf: &mut Buffer,
        area: Rect,
        s: &Styles,
        moves: &Moves,
        colors: &Resolved,
    ) {
        let now = self.now();
        let rows = self.rows();
        let items: Vec<_> = rows
            .iter()
            .map(|(l, e)| {
                let stale = e.is_some_and(|e| self.board.stale(e, now, self.max_age()));
                (l.clone(), e.map(|e| &e.quote), stale)
            })
            .collect();
        let spark = self.config.spark_width.within(TICKER_SPARK);
        let strip = format::strip(&items, spark);
        let width = area.width as usize;
        self.scrolling = format::scrolls(&strip, width);
        let offset = if self.scrolling {
            (self.ticker_start.elapsed().as_millis() / TICKER_STEP.as_millis()) as usize
                % strip.len()
        } else {
            0
        };
        let y = area.y + area.height.saturating_sub(1) / 2;
        for (i, c) in format::window(&strip, offset, width).iter().enumerate() {
            let style = match c.part {
                Part::Symbol => s.text,
                Part::Price => s.plain,
                Part::Stale => s.soft,
                Part::Change(d) => fg(moves.get(d)),
                Part::Spark(l) => {
                    spark_style(l, Dir::Flat, false, ChangeColors::Theme, moves, colors, s)
                }
                Part::Gap => s.dim,
            };
            buf.set_string(area.x + i as u16, y, c.ch.to_string(), style);
        }
    }
}

/// Braille cells for sparkline levels (0..=7), two levels a cell, each a column of dots
/// filled from the bottom; the lowest level still shows one dot. With each cell, the higher
/// of its two levels, for the color.
fn dot_cells(levels: &[usize]) -> Vec<(char, usize)> {
    // Dot bits from the bottom up: the left column, then the right.
    const LEFT: [u32; 4] = [0x40, 0x04, 0x02, 0x01];
    const RIGHT: [u32; 4] = [0x80, 0x20, 0x10, 0x08];
    let column = |bits: &[u32; 4], l: usize| -> u32 {
        let h = 1 + (l * 3 + 3) / 7;
        bits[..h].iter().sum()
    };
    levels
        .chunks(2)
        .map(|pair| {
            let mut bits = column(&LEFT, pair[0]);
            let mut top = pair[0];
            if let Some(&r) = pair.get(1) {
                bits |= column(&RIGHT, r);
                top = top.max(r);
            }
            (char::from_u32(0x2800 + bits).unwrap_or(' '), top)
        })
        .collect()
}

fn spark_style(
    level: usize,
    d: Dir,
    stale: bool,
    mode: ChangeColors,
    moves: &Moves,
    colors: &Resolved,
    s: &Styles,
) -> Style {
    if stale {
        return s.dim;
    }
    match mode {
        ChangeColors::Market => fg(moves.get(d)),
        ChangeColors::Theme => fg(colors.gradient_at(level as f64 / 7.0)),
    }
}

impl Widget for Stok {
    type Msg = Results;
    type Action = ();
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: Some("Accent"),
        alarm: None,
        gradient: Some("Gains/losses"),
    };

    rammi::config_plumbing!();

    fn panel_size(&self) -> Option<(u32, u32)> {
        Some(self.config.panel_px())
    }

    fn start(&mut self, tx: Tx<Self::Msg>) {
        self.fetcher = Some(Fetcher::start(self.config.clone(), move |r| {
            tx.send(r);
        }));
    }

    fn sample(&mut self) {
        let results = (board::ids(&self.config).into_iter().enumerate())
            .map(|(n, id)| {
                let quote = sample_quote(&id, n);
                (id, Ok(quote))
            })
            .collect();
        self.board.merge(results, crate::cache::now());
    }

    fn handle(&mut self, results: Results, _: &mut Cx) {
        let all_failed = !results.is_empty() && results.iter().all(|(_, r)| r.is_err());
        self.error = all_failed
            .then(|| crate::fetch::errors(&results).into_iter().next())
            .flatten();
        self.board.merge(results, crate::cache::now());
        self.board.retain(&board::ids(&self.config));
        if let Some(dir) = &self.cache_dir {
            crate::cache::save_to(dir, &self.config, &self.board);
        }
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, ()>) {
        let s = d.styles;
        ratatui::widgets::Widget::render(s.frame(), area, buf);
        let inside = area.inner(Margin::new(1, 1));
        if inside.is_empty() {
            return;
        }
        let body = inside.inner(Margin::new(1, 0));
        let moves = Moves::new(self.config.change_colors, d.colors);
        self.scrolling = false;
        let n = self.config.symbol_count();
        self.overflow = (self.config.display == Display::Rows
            && !self.board.entries.is_empty()
            && n > body.height as usize)
            .then_some(n);
        if body.is_empty() {
        } else if self.config.symbol_count() == 0 {
            buf.set_string(
                body.x,
                body.y,
                cut("no symbols; add some in ≡", body.width as usize),
                s.soft,
            );
        } else if self.board.entries.is_empty() {
            let (first, second) = match &self.error {
                Some(e) => ("no quotes", e.as_str()),
                None => ("loading…", ""),
            };
            let y = body.y + body.height.saturating_sub(2) / 2;
            buf.set_string(body.x, y, cut(first, body.width as usize), s.plain);
            if body.height >= 2 {
                buf.set_string(body.x, y + 1, cut(second, body.width as usize), s.soft);
            }
        } else {
            match self.config.display {
                Display::Rows => self.draw_rows(buf, body, s, &moves, d.colors),
                Display::Ticker => self.draw_ticker(buf, body, s, &moves, d.colors),
            }
        }
        if let Some(label) = self
            .status_labels()
            .iter()
            .find(|l| l.width() as u16 + 4 <= inside.width)
        {
            edge_label(buf, inside, area.bottom() - 1, label, s);
        }
        d.hit(inside, ());
    }

    fn act(&mut self, _: (), _: Click, _: &mut Cx) {
        self.refresh();
    }

    fn key(&mut self, key: KeyEvent, _: &mut Cx) {
        if key.code == KeyCode::Char('r') {
            self.refresh();
        }
    }

    fn wake(&self) -> Option<Instant> {
        let now = Instant::now();
        let ticker = self.scrolling.then(|| now + TICKER_STEP);
        // The rows' next step.
        let rows = self.overflow.and(self.row_step()).map(|d| {
            let done = now.saturating_duration_since(self.rows_start).as_millis() / d.as_millis();
            self.rows_start + d * (done as u32 + 1)
        });
        ticker.into_iter().chain(rows).min()
    }

    fn resize(&self) -> Option<rammi::panel::Resize> {
        Some(self.config.resize())
    }

    fn mouse(&mut self, m: &MouseEvent, _px: (i64, i64), _cx: &mut Cx) -> bool {
        if self.overflow.is_none() {
            return false;
        }
        match m.kind {
            MouseEventKind::ScrollDown => self.rows_moved += 1,
            MouseEventKind::ScrollUp => self.rows_moved -= 1,
            _ => return false,
        }
        true
    }

    fn settings(&self, _panel: bool) -> Vec<Setting> {
        vec![
            Setting::Stocks,
            Setting::Crypto,
            Setting::Currency,
            Setting::Refresh,
            Setting::Display,
            Setting::SparkWidth,
            Setting::Graph,
            Setting::ChangeColors,
            Setting::Scroll,
        ]
    }

    fn row(&self, s: Setting) -> Row {
        let c = &self.config;
        let (label, kind) = match s {
            Setting::Stocks => ("Stocks", Kind::Text(self.text(s))),
            Setting::Crypto => ("Crypto", Kind::Text(self.text(s))),
            Setting::Currency => ("Currency", Kind::Value(c.currency.to_uppercase())),
            Setting::Refresh => ("Refresh", Kind::Value(format!("{} min", c.refresh_minutes))),
            Setting::Display => ("Display", Kind::Value(c.display.name().into())),
            Setting::SparkWidth => ("Sparkline", Kind::Value(c.spark_width.name())),
            Setting::Graph => ("Sparkline style", Kind::Value(c.graph.name().into())),
            Setting::ChangeColors => ("Changes", Kind::Value(c.change_colors.name().into())),
            Setting::Scroll => (
                "Scroll",
                Kind::Value(match c.scroll_seconds {
                    0 => "off".into(),
                    n => format!("every {n} s"),
                }),
            ),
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
        match s {
            Setting::Currency => {
                let at = CURRENCIES.iter().position(|x| *x == c.currency);
                let i = rammi::colors::step(at, CURRENCIES.len(), dir);
                c.currency = CURRENCIES[i].into();
                self.board = Board::default();
                self.refetch();
            }
            Setting::Refresh => {
                c.refresh_minutes = cycle(REFRESH_MINUTES, c.refresh_minutes, dir);
                self.refetch();
            }
            Setting::Display => {
                c.display = match c.display {
                    Display::Rows => Display::Ticker,
                    Display::Ticker => Display::Rows,
                };
                self.ticker_start = Instant::now();
                cx.fit_panel();
            }
            Setting::SparkWidth => c.spark_width = cycle(SPARK_WIDTHS, c.spark_width, dir),
            Setting::Scroll => {
                // The rows stay where they are; the new pace counts from now.
                let now = Instant::now();
                if let Some(n) = self.overflow {
                    self.rows_moved = self.first_row(n, now) as isize;
                }
                let c = &mut self.config;
                c.scroll_seconds = cycle(SCROLL_SECONDS, c.scroll_seconds, dir);
                self.rows_start = now;
            }
            Setting::Graph => {
                c.graph = match c.graph {
                    Graph::Dots => Graph::Bars,
                    Graph::Bars => Graph::Dots,
                }
            }
            Setting::ChangeColors => {
                c.change_colors = match c.change_colors {
                    ChangeColors::Theme => ChangeColors::Market,
                    ChangeColors::Market => ChangeColors::Theme,
                }
            }
            Setting::Stocks | Setting::Crypto => {}
        }
    }

    fn text(&self, s: Setting) -> String {
        match s {
            Setting::Stocks => self.config.stocks.join(", "),
            Setting::Crypto => self.config.crypto.join(", "),
            _ => String::new(),
        }
    }

    fn set_text(&mut self, s: Setting, text: &str, _cx: &mut Cx) {
        match s {
            Setting::Stocks => self.config.stocks = parse_symbols(text, true),
            Setting::Crypto => self.config.crypto = parse_symbols(text, false),
            _ => return,
        }
        self.refetch();
    }
}

/// A made-up quote for `id`, the `n`th symbol: a day's prices that wander up or down,
/// the same every time.
fn sample_quote(id: &str, n: usize) -> crate::quotes::Quote {
    let seed = id
        .bytes()
        .fold(n as u32 + 7, |h, b| h.wrapping_mul(31) + u32::from(b));
    let base = 20.0 + f64::from(seed % 480);
    let drift = if n % 3 == 1 { -0.00012 } else { 0.00016 };
    let series: Vec<f64> = (0..96)
        .map(|t| {
            let t = f64::from(t);
            let wave = (t / 9.0 + f64::from(seed % 13)).sin() * 0.012
                + (t / 3.5 + f64::from(seed % 7)).sin() * 0.005;
            base * (1.0 + drift * t + wave)
        })
        .collect();
    let (first, last) = (series[0], series[series.len() - 1]);
    crate::quotes::Quote {
        label: board::id_label(id),
        price: last,
        change_pct: Some((last - first) / first * 100.0),
        series,
        currency: "usd".into(),
    }
}

#[cfg(test)]
mod tests {
    use rammi::host::HostConfig;

    use rammi::host::Host;
    use rammi::panel::Place;
    use rammi::shell::{Msg, Shell};

    use super::*;
    use crate::quotes::Quote;

    fn quote(label: &str, price: f64, change: f64) -> Quote {
        Quote {
            label: label.into(),
            price,
            change_pct: Some(change),
            series: (0..30).map(|i| price + (i as f64 / 3.0).sin()).collect(),
            currency: "usd".into(),
        }
    }

    fn results() -> Results {
        vec![
            ("s:^GSPC".into(), Ok(quote("^GSPC", 6032.38, 0.41))),
            ("s:AAPL".into(), Ok(quote("AAPL", 195.2, -1.2))),
            ("s:NVDA".into(), Ok(quote("NVDA", 140.11, 2.5))),
            ("c:bitcoin".into(), Ok(quote("BTC", 97012.0, 2.03))),
            ("c:ethereum".into(), Ok(quote("ETH", 3612.5, -0.5))),
        ]
    }

    fn shell(display: Display, panel: bool) -> Shell<Stok> {
        let config = Config {
            display,
            ..Config::default()
        };
        let (cols, rows) = config.panel_cells();
        let mut w = Stok::new(config);
        w.cache_dir = None;
        w.board = Board::default();
        w.board.merge(results(), 1_000);
        w.now = Some(1_010);
        let host = if panel {
            Host::panel(&HostConfig::default())
        } else {
            Host::plain()
        };
        let place = panel.then_some(Place {
            x: 0,
            y: 0,
            width: 417,
            height: 129,
        });
        Shell::for_test(w, host, cols, rows, place)
    }

    #[test]
    fn rows_show_each_symbol() {
        let screen = shell(Display::Rows, true).text();
        let lines: Vec<&str> = screen.lines().collect();
        assert!(lines[0].ends_with("───╮"), "{screen}");
        assert!(
            lines[1].starts_with("│ ^GSPC") && lines[1].contains("6,032.38 +0.41%"),
            "{screen}"
        );
        assert!(
            lines[4].contains("BTC") && lines[4].contains("97,012"),
            "{screen}"
        );
        // The dot sparkline runs from after the change to the frame's padding.
        let spark_cols = lines[2]
            .trim_end_matches(['│', ' '])
            .chars()
            .rev()
            .take_while(|c| ('\u{2800}'..='\u{28ff}').contains(c))
            .count();
        assert!(spark_cols >= 20, "fills the row: {spark_cols}\n{screen}");
        assert!(lines[6].contains("updated"), "{screen}");
        let price_end = |l: &str| l.find("+0.41%").unwrap();
        assert_eq!(
            price_end(lines[1]),
            lines[4].find("+2.03%").unwrap(),
            "aligned:\n{screen}"
        );
    }

    #[test]
    fn narrow_rows_drop_the_sparkline_then_the_change() {
        let mut sh = shell(Display::Rows, false);
        sh.cx.grid.cols = 28;
        let screen = sh.text();
        assert!(
            screen.contains("+0.41%") && !screen.contains('█'),
            "{screen}"
        );
        sh.cx.grid.cols = 18;
        let screen = sh.text();
        assert!(
            screen.contains("6,032.38") && !screen.contains('%'),
            "{screen}"
        );
    }

    #[test]
    fn rows_that_dont_fit_step_up_on_a_timer_and_with_the_wheel() {
        let mut sh = shell(Display::Rows, true);
        sh.cx.grid.rows = 5;
        let first = |sh: &mut Shell<Stok>| {
            let screen = sh.text();
            screen.lines().nth(1).unwrap()[4..]
                .split(' ')
                .next()
                .unwrap()
                .to_string()
        };
        assert_eq!(first(&mut sh), "^GSPC");
        assert!(sh.w.wake().is_some(), "wakes for the next step");
        sh.w.rows_start = Instant::now() - Duration::from_millis(4100);
        assert_eq!(first(&mut sh), "AAPL", "one row on after 4 s");
        let wheel = MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 3,
            row: 2,
            modifiers: ratatui::crossterm::event::KeyModifiers::NONE,
        };
        assert!(sh.w.mouse(&wheel, (0, 0), &mut sh.cx));
        assert_eq!(first(&mut sh), "NVDA");
        let screen = sh.text();
        assert!(screen.lines().nth(3).unwrap().contains("ETH"), "{screen}");
        while sh.w.config.scroll_seconds != 0 {
            sh.w.change(Setting::Scroll, -1, &mut sh.cx);
        }
        assert_eq!(first(&mut sh), "NVDA", "off: only the wheel moved it");
        sh.cx.grid.rows = 7;
        sh.text();
        assert!(
            sh.w.wake().is_none() && !sh.w.mouse(&wheel, (0, 0), &mut sh.cx),
            "all fit"
        );
        assert!(sh.w.resize().is_some(), "draga resizes it");
    }

    #[test]
    fn failed_fetches_keep_the_quotes_and_say_offline() {
        let mut sh = shell(Display::Rows, false);
        let failed: Results = board::ids(&sh.w.config)
            .into_iter()
            .map(|id| (id, Err("offline".to_string())))
            .collect();
        sh.handle(Msg::App(failed));
        let screen = sh.text();
        assert!(
            screen.contains("6,032.38") && screen.contains("offline"),
            "{screen}"
        );
        let e = sh.w.board.get("s:AAPL").unwrap();
        assert!(sh.w.board.stale(e, crate::cache::now(), sh.w.max_age()));
    }

    #[test]
    fn loading_and_errors() {
        let mut sh = shell(Display::Rows, false);
        sh.w.board = Board::default();
        assert!(sh.text().contains("loading…"));
        sh.w.error = Some("AAPL: timeout".into());
        let screen = sh.text();
        assert!(
            screen.contains("no quotes") && screen.contains("AAPL: timeout"),
            "{screen}"
        );
    }

    #[test]
    fn ticker_scrolls_when_it_doesnt_fit() {
        let mut sh = shell(Display::Ticker, true);
        let screen = sh.text();
        let line = screen.lines().nth(2).unwrap();
        assert!(line.starts_with("│ ^GSPC 6,032.38 +0.41%"), "{screen}");
        assert!(sh.w.wake().is_some(), "too long for 72 columns: scrolls");
        sh.cx.grid.cols = 400;
        sh.text();
        assert!(sh.w.wake().is_none(), "fits: still");
    }

    #[test]
    fn settings_edit_the_symbol_lists() {
        let mut sh = shell(Display::Rows, false);
        sh.w.set_text(Setting::Stocks, "vti, aapl", &mut sh.cx);
        assert_eq!(sh.w.config.stocks, ["VTI", "AAPL"]);
        assert!(sh.w.board.get("s:NVDA").is_none(), "dropped");
        assert_eq!(sh.w.text(Setting::Stocks), "VTI, AAPL");
        sh.w.set_text(Setting::Crypto, "", &mut sh.cx);
        assert!(sh.w.config.crypto.is_empty());
        sh.w.change(Setting::Currency, 1, &mut sh.cx);
        assert_eq!(sh.w.row(Setting::Currency).kind, Kind::Value("EUR".into()));
        sh.w.change(Setting::SparkWidth, -1, &mut sh.cx);
        assert_eq!(sh.w.config.spark_width, SparkWidth::Cols(32));
        sh.w.change(Setting::SparkWidth, 1, &mut sh.cx);
        assert_eq!(sh.w.config.spark_width, SparkWidth::Fill);
        sh.w.change(Setting::Graph, 1, &mut sh.cx);
        assert_eq!(sh.w.config.graph, Graph::Bars);
        sh.w.change(Setting::Display, 1, &mut sh.cx);
        assert_eq!(sh.w.config.display, Display::Ticker);
    }

    #[test]
    fn any_size_draws() {
        for display in [Display::Rows, Display::Ticker] {
            let mut sh = shell(display, false);
            for cols in 1..90 {
                for rows in [1, 2, 3, 4, 5, 7, 12] {
                    (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, rows);
                    sh.text();
                }
            }
        }
    }
    #[test]
    fn sample_gives_every_configured_symbol_a_days_prices() {
        let config = Config::default();
        let ids = board::ids(&config);
        let mut w = Stok::new(config);
        w.cache_dir = None;
        w.board = Board::default();
        rammi::shell::Widget::sample(&mut w);
        assert_eq!(w.board.entries.len(), ids.len());
        assert!(!ids.is_empty());
        let again = sample_quote(&ids[0], 0);
        assert_eq!(w.board.entries[0].quote, again, "the same every time");
        assert!(again.series.len() > 30 && again.series.iter().all(|p| *p > 0.0));
    }
}

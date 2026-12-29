//! The news box: the enabled presets in the top edge; one headline at a time (rotate) or a
//! ticker (scroll); the position and the rotation's progress in the bottom edge. Click or
//! Enter opens the headline, the wheel or the arrow keys step through them, `r` checks
//! the feeds again.
//!
//!   ╭─┐linux + hacker┌─────────────────────────╮
//!   │ PHORONIX · 12m                           │
//!   │ Mesa 26.1 lands Xe3 ray-tracing fixes    │
//!   │ for Lunar Lake                           │
//!   ╰─────────────────────────┘3/24 ▰▰▰▱▱└─────╯
//!
//! With a picture, where the feed has one, at the left of the text.

use std::collections::{HashMap, HashSet};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use rammi::color;
use rammi::colors::{Names, cycle};
use rammi::frame::{Styles, cut, edge_parts, edge_title};
use rammi::image::Swap;
use rammi::list::{Kind, Row};
use rammi::shell::{Click, Cx, Draw, Tx, Widget};
use rammi::thumb::Style as Thumbnail;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent, MouseEventKind};
use ratatui::layout::{Margin, Rect};
use ratatui::style::{Modifier, Style};
use unicode_width::UnicodeWidthStr;

use crate::cache::{Cache, FeedState};
use crate::config::{Config, Mode, Order, SizePreset};
use crate::engine::{Engine, States};
use crate::fetch::{self, Headline};
use crate::pictures::{self, Fetched, Pictures};
use crate::presets::PRESETS;
use crate::view::{Part, Rotor, Strip, StripOptions, Ticker, wrap};

const ROTATE_SECONDS: &[u32] = &[5, 8, 10, 12, 15, 20, 30, 45, 60];
const SCROLL_SPEEDS: &[u32] = &[2, 3, 4, 6, 8, 10, 12, 16, 20];
const REFRESH_MINUTES: &[u32] = &[10, 15, 20, 30, 60, 120];
const MAX_AGE_HOURS: &[u32] = &[6, 12, 24, 48, 72, 168];
/// Cells of the rotation's progress bar.
const BAR: usize = 5;
/// Image ids of the picture, used in turn.
const PICTURE_IDS: [u32; 2] = [8, 10];
/// Dots across a dotted picture.
const PICTURE_DOTS: usize = 32;
/// The least room for a picture: rows, and the columns left for the text beside it.
const PICTURE_ROWS: u16 = 3;
const PICTURE_TEXT: u16 = 20;

pub enum Msg {
    Feeds(States),
    Picture(Fetched),
}

/// What the picture on screen shows: which, where, and how.
#[derive(Clone, PartialEq)]
struct Shown {
    picture: usize,
    area: Rect,
    style: Thumbnail,
    cell: (i64, i64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Size,
    Mode,
    Rotate,
    Speed,
    Order,
    Source,
    Age,
    Picture,
    Feeds,
    /// An index into `PRESETS`.
    Preset(usize),
    Custom,
    Refresh,
    MaxAge,
    RefreshNow,
    Open,
}

impl Setting {
    /// The feed thread needs the new feed settings after this changes.
    fn refeeds(self) -> bool {
        matches!(
            self,
            Setting::Preset(_) | Setting::Custom | Setting::Refresh
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Open,
}

/// Where the ticker was drawn last, to tell which headline a click hit.
#[derive(Clone, Copy, Debug, Default)]
struct Drawn {
    x: u16,
    width: u16,
    offset: usize,
}

pub struct Fregn {
    pub config: Config,
    /// By feed URL.
    states: HashMap<String, FeedState>,
    pub items: Vec<Headline>,
    rotor: Rotor,
    ticker: Ticker,
    drawn: Drawn,
    engine: Option<Engine>,
    pictures: Pictures,
    /// Set while drawing: where the picture goes, where the terminal shows them.
    place: Option<(String, Rect)>,
    shown: Option<Shown>,
    swap: Swap,
}

impl Fregn {
    pub fn new(config: Config) -> Fregn {
        Fregn::with_cache(config, &Cache::load())
    }

    pub fn with_cache(config: Config, cache: &Cache) -> Fregn {
        let now = Instant::now();
        let mut f = Fregn {
            states: HashMap::new(),
            items: Vec::new(),
            rotor: Rotor::new(now),
            ticker: Ticker::new(now),
            drawn: Drawn::default(),
            engine: None,
            pictures: Pictures::default(),
            place: None,
            shown: None,
            swap: Swap::new(PICTURE_IDS[0], PICTURE_IDS[1]),
            config,
        };
        let states = cache.states(&f.config.feeds.resolved());
        f.take(states);
        f
    }

    fn take(&mut self, states: States) {
        for (feed, st) in states {
            self.states.insert(feed.url, st);
        }
        self.rebuild();
    }

    /// Recomputes the headlines from the enabled feeds, keeping the current one in view.
    fn rebuild(&mut self) {
        let old = self.current().cloned();
        let feeds = self.config.feeds.resolved();
        let items = fetch::assemble(
            &self.config.feeds,
            self.config.display.order,
            feeds
                .iter()
                .filter_map(|f| self.states.get(&f.url))
                .map(|st| st.items.as_slice()),
            Utc::now(),
        );
        self.items = items;
        self.rotor.follow(old.as_ref(), &self.items);
    }

    fn period(&self) -> Duration {
        Duration::from_secs(self.config.display.rotate_seconds.max(2) as u64)
    }

    fn speed(&self) -> f64 {
        self.config.display.scroll_speed.max(1) as f64
    }

    /// Feed names whose last check failed.
    fn stale(&self) -> HashSet<String> {
        self.config
            .feeds
            .resolved()
            .into_iter()
            .filter(|f| self.states.get(&f.url).is_some_and(|st| st.error.is_some()))
            .map(|f| f.name)
            .collect()
    }

    /// Every enabled feed failed its last check.
    fn offline(&self) -> bool {
        let feeds = self.config.feeds.resolved();
        !feeds.is_empty()
            && feeds
                .iter()
                .all(|f| self.states.get(&f.url).is_some_and(|st| st.error.is_some()))
    }

    fn strip(&self, min: usize) -> Strip {
        let now = Utc::now();
        let ages: Vec<String> = self
            .items
            .iter()
            .map(|h| fetch::age(h.published, now))
            .collect();
        let stale = self.stale();
        let is_stale = |s: &str| stale.contains(s);
        let o = StripOptions {
            source: self.config.display.show_source,
            age: self.config.display.show_age,
            ages: &ages,
            stale: &is_stale,
        };
        Strip::build(&self.items, &o, min)
    }

    /// The headline Enter opens: rotate's, or the one under the ticker's middle.
    pub fn current(&self) -> Option<&Headline> {
        let i = match self.config.display.mode {
            Mode::Rotate => self.rotor.current(self.items.len())?,
            Mode::Scroll => {
                let strip = self.strip(self.drawn.width as usize);
                let at = self
                    .ticker
                    .offset(Instant::now(), self.speed(), strip.len());
                strip.item_at(at + self.drawn.width as usize / 2)?
            }
        };
        self.items.get(i)
    }

    fn step(&mut self, dir: i8) {
        let now = Instant::now();
        match self.config.display.mode {
            Mode::Rotate => self.rotor.step(dir, self.items.len(), now),
            Mode::Scroll => {
                let strip = self.strip(self.drawn.width as usize);
                let at = self.ticker.offset(now, self.speed(), strip.len());
                if let Some(col) = strip.neighbour(at, dir) {
                    self.ticker.jump(col, now);
                }
            }
        }
    }

    fn refresh(&self) {
        if let Some(e) = &self.engine {
            e.refresh();
        }
    }

    fn title(&self) -> String {
        let f = &self.config.feeds;
        let mut parts: Vec<&str> = f
            .presets
            .iter()
            .filter(|id| crate::presets::find(id).is_some())
            .map(String::as_str)
            .collect();
        if !f.custom.is_empty() {
            parts.push("custom");
        }
        parts.join(" + ")
    }
}

/// Opens a headline's link in the default browser; only http(s), whatever a feed says.
pub fn openable(link: &str) -> bool {
    link.starts_with("https://") || link.starts_with("http://")
}

fn open(link: &str) {
    if !openable(link) {
        return;
    }
    use std::os::unix::process::CommandExt;
    let child = Command::new("xdg-open")
        .arg(link)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    if let Ok(mut c) = child {
        std::thread::spawn(move || c.wait());
    }
}

fn on_off(b: bool) -> String {
    if b { "on" } else { "off" }.into()
}

impl Widget for Fregn {
    type Msg = Msg;
    type Action = Action;
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: Some("Source"),
        alarm: None,
        gradient: Some("Bar"),
    };

    rammi::config_plumbing!();

    fn panel_size(&self) -> Option<(u32, u32)> {
        Some(self.config.panel_px())
    }

    fn start(&mut self, tx: Tx<Msg>) {
        let feeds = tx.clone();
        self.engine = Some(Engine::start(self.config.feeds.clone(), move |s| {
            feeds.send(Msg::Feeds(s))
        }));
        self.pictures.start(move |p| tx.send(Msg::Picture(p)));
    }

    fn sample(&mut self) {
        let now = chrono::Utc::now();
        let feeds = self.config.feeds.resolved();
        let states = (feeds.into_iter().enumerate())
            .map(|(n, feed)| {
                let items = (SAMPLE_TITLES.iter().enumerate())
                    .filter(|(k, _)| k % 3 == n % 3)
                    .map(|(k, title)| Headline {
                        source: feed.name.clone(),
                        title: (*title).into(),
                        link: format!("https://example.com/{k}"),
                        published: Some(now - chrono::Duration::minutes(7 + 23 * k as i64)),
                        // Some feeds have none.
                        image: (k % 4 != 3).then(|| format!("sample:{k}")),
                    })
                    .collect();
                let state = FeedState {
                    items,
                    ..FeedState::default()
                };
                (feed, state)
            })
            .collect();
        for k in 0..SAMPLE_TITLES.len() {
            let picture = Some(Arc::new(pictures::sample(k)));
            self.pictures.take((format!("sample:{k}"), picture));
        }
        self.take(states);
    }

    fn handle(&mut self, msg: Msg, _: &mut Cx) {
        match msg {
            Msg::Feeds(states) => self.take(states),
            Msg::Picture(p) => self.pictures.take(p),
        }
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, Action>) {
        let s = d.styles;
        ratatui::widgets::Widget::render(s.frame(), area, buf);
        let title = self.title();
        if !title.is_empty() {
            edge_title(buf, area.x, area.y, &title, area.width.saturating_sub(6), s);
        }
        let inside = area.inner(Margin::new(1, 1));
        if inside.is_empty() {
            return;
        }
        self.place = None;
        let body = Rect {
            x: inside.x + 1,
            width: inside.width.saturating_sub(2),
            ..inside
        };
        let accent = Style::new()
            .fg(color::color(d.colors.accent))
            .add_modifier(Modifier::BOLD);
        let now = Instant::now();
        let mut label: Vec<(String, Style)> = Vec::new();
        if self.offline() {
            label.push(("offline".into(), s.soft));
        }
        if self.items.is_empty() {
            let (first, second) = if self.config.feeds.resolved().is_empty() {
                ("no feeds", "turn a preset on in ≡")
            } else if self.offline() {
                ("no headlines", "feeds unreachable")
            } else {
                ("loading…", "")
            };
            let y = body.y + body.height.saturating_sub(2) / 2;
            buf.set_string(body.x, y, cut(first, body.width as usize), s.plain);
            if body.height >= 2 {
                buf.set_string(body.x, y + 1, cut(second, body.width as usize), s.soft);
            }
        } else {
            let n = self.items.len();
            match self.config.display.mode {
                Mode::Rotate => {
                    let i = self.rotor.current(n).unwrap_or(0);
                    let next = self.items[(i + 1) % n].image.clone();
                    let body = self.beside_picture(buf, body, i, false, d.cx.host.caps.graphics);
                    self.want(next);
                    self.draw_rotate(buf, body, &self.items[i], accent, s);
                    let p = self.rotor.progress(now, self.period());
                    let filled = ((p * BAR as f64) as usize).min(BAR);
                    let mut bar_parts =
                        vec![(format!("{}/{n}", i + 1), s.plain), (" ".into(), s.plain)];
                    for k in 0..BAR {
                        let c = d.colors.gradient_at(k as f64 / (BAR - 1) as f64);
                        let (ch, style) = if k < filled {
                            ("▰", Style::new().fg(color::color(c)))
                        } else {
                            ("▱", s.dim)
                        };
                        bar_parts.push((ch.into(), style));
                    }
                    if !label.is_empty() {
                        label.push((" · ".into(), s.soft));
                    }
                    label.extend(bar_parts);
                }
                Mode::Scroll => {
                    let body = self.beside_ticker(buf, body, now, d.cx.host.caps.graphics);
                    let strip = self.strip(body.width as usize);
                    let offset = self.ticker.offset(now, self.speed(), strip.len());
                    let y = body.y + body.height.saturating_sub(1) / 2;
                    draw_strip(buf, body.x, y, body.width, &strip, offset, accent, s);
                    self.drawn = Drawn {
                        x: body.x,
                        width: body.width,
                        offset,
                    };
                    if let Some(i) = strip.item_at(offset + body.width as usize / 2) {
                        if !label.is_empty() {
                            label.push((" · ".into(), s.soft));
                        }
                        label.push((format!("{}/{n}", i + 1), s.plain));
                    }
                }
            }
        }
        let width: usize = label.iter().map(|(t, _)| t.width()).sum();
        if !label.is_empty() && width as u16 + 4 <= inside.width {
            edge_parts(buf, inside, area.bottom() - 1, &label, s);
        }
        d.hit(inside, Action::Open);
    }

    fn drawn(&mut self, main: bool, cx: &mut Cx) {
        if cx.host.caps.graphics {
            self.send_picture(main, cx);
        }
    }

    fn clear(&self) -> String {
        self.swap.clear()
    }

    fn act(&mut self, _: Action, click: Click, cx: &mut Cx) {
        let item = match self.config.display.mode {
            Mode::Rotate => self.current().cloned(),
            Mode::Scroll => {
                let col = cx.grid.cell(click.px).x.saturating_sub(self.drawn.x) as usize;
                let strip = self.strip(self.drawn.width as usize);
                strip
                    .item_at(self.drawn.offset + col)
                    .and_then(|i| self.items.get(i).cloned())
            }
        };
        if let Some(h) = item {
            open(&h.link);
        }
    }

    fn key(&mut self, key: KeyEvent, _: &mut Cx) {
        match key.code {
            KeyCode::Enter | KeyCode::Char('o') => {
                if let Some(h) = self.current() {
                    open(&h.link);
                }
            }
            KeyCode::Right | KeyCode::Down | KeyCode::Char('n' | 'j' | 'l') => self.step(1),
            KeyCode::Left | KeyCode::Up | KeyCode::Char('p' | 'k' | 'h') => self.step(-1),
            KeyCode::Char('r') => self.refresh(),
            _ => {}
        }
    }

    fn mouse(&mut self, m: &MouseEvent, _: (i64, i64), _: &mut Cx) -> bool {
        match m.kind {
            MouseEventKind::ScrollDown => self.step(1),
            MouseEventKind::ScrollUp => self.step(-1),
            _ => return false,
        }
        true
    }

    fn wake(&self) -> Option<Instant> {
        if self.items.is_empty() {
            return None;
        }
        let now = Instant::now();
        Some(match self.config.display.mode {
            // The bar fills in BAR steps; the headline changes at the last.
            Mode::Rotate => {
                let step = self.period() / BAR as u32;
                let done = now.duration_since(self.rotor.since).as_nanos() / step.as_nanos().max(1);
                self.rotor.since + step * (done as u32 + 1)
            }
            Mode::Scroll => now + Duration::from_secs_f64(1.0 / self.speed()),
        })
    }

    fn tick(&mut self, _: &mut Cx) {
        if self.config.display.mode == Mode::Rotate {
            let period = self.period();
            self.rotor.tick(Instant::now(), period, self.items.len());
        }
    }

    fn settings(&self, panel: bool) -> Vec<Setting> {
        let mut rows = Vec::new();
        if panel {
            rows.push(Setting::Size);
        }
        rows.push(Setting::Mode);
        rows.push(match self.config.display.mode {
            Mode::Rotate => Setting::Rotate,
            Mode::Scroll => Setting::Speed,
        });
        rows.extend([
            Setting::Order,
            Setting::Source,
            Setting::Age,
            Setting::Picture,
            Setting::Feeds,
        ]);
        rows.extend((0..PRESETS.len()).map(Setting::Preset));
        rows.extend([
            Setting::Custom,
            Setting::Refresh,
            Setting::MaxAge,
            Setting::RefreshNow,
            Setting::Open,
        ]);
        rows
    }

    fn row(&self, s: Setting) -> Row {
        let d = &self.config.display;
        let f = &self.config.feeds;
        let mut indent = false;
        let (label, kind): (String, Kind) = match s {
            Setting::Size => ("Size".into(), Kind::Value(self.config.size.name().into())),
            Setting::Mode => ("Mode".into(), Kind::Value(d.mode.name().into())),
            Setting::Rotate => (
                "Every".into(),
                Kind::Value(format!("{} s", d.rotate_seconds)),
            ),
            Setting::Speed => (
                "Speed".into(),
                Kind::Value(format!("{} cells/s", d.scroll_speed)),
            ),
            Setting::Order => ("Order".into(), Kind::Value(d.order.name().into())),
            Setting::Source => ("Source".into(), Kind::Value(on_off(d.show_source))),
            Setting::Age => ("Age".into(), Kind::Value(on_off(d.show_age))),
            Setting::Picture => ("Picture".into(), Kind::Value(d.picture.name().into())),
            Setting::Feeds => ("Feeds".into(), Kind::Heading),
            Setting::Preset(i) => {
                indent = true;
                let p = &PRESETS[i];
                (
                    p.title.into(),
                    Kind::Value(on_off(f.presets.iter().any(|id| id == p.id))),
                )
            }
            Setting::Custom => {
                indent = true;
                ("Custom".into(), Kind::Text(self.text(s)))
            }
            Setting::Refresh => {
                indent = true;
                (
                    "Refresh".into(),
                    Kind::Value(format!("{} min", f.refresh_minutes)),
                )
            }
            Setting::MaxAge => {
                indent = true;
                (
                    "Max age".into(),
                    Kind::Value(format!("{} h", f.max_age_hours)),
                )
            }
            Setting::RefreshNow => (
                "Feeds".into(),
                Kind::Action {
                    text: "check now".into(),
                    enabled: self.engine.is_some(),
                },
            ),
            Setting::Open => (
                "Headline".into(),
                Kind::Action {
                    text: "open".into(),
                    enabled: self.current().is_some_and(|h| openable(&h.link)),
                },
            ),
        };
        Row {
            label,
            indent,
            child: matches!(s, Setting::Rotate | Setting::Speed),
            kind,
        }
    }

    fn change(&mut self, s: Setting, dir: i8, cx: &mut Cx) {
        let c = &mut self.config;
        let d = &mut c.display;
        let f = &mut c.feeds;
        match s {
            Setting::Size => {
                c.size = cycle(SizePreset::ALL, c.size, dir);
                cx.fit_panel();
            }
            Setting::Mode => {
                d.mode = match d.mode {
                    Mode::Rotate => Mode::Scroll,
                    Mode::Scroll => Mode::Rotate,
                }
            }
            Setting::Rotate => d.rotate_seconds = cycle(ROTATE_SECONDS, d.rotate_seconds, dir),
            Setting::Speed => d.scroll_speed = cycle(SCROLL_SPEEDS, d.scroll_speed, dir),
            Setting::Order => {
                d.order = match d.order {
                    Order::Newest => Order::Interleave,
                    Order::Interleave => Order::Newest,
                }
            }
            Setting::Source => d.show_source = !d.show_source,
            Setting::Age => d.show_age = !d.show_age,
            Setting::Picture => d.picture = cycle(Thumbnail::ALL, d.picture, dir),
            Setting::Preset(i) => f.toggle_preset(PRESETS[i].id),
            Setting::Refresh => f.refresh_minutes = cycle(REFRESH_MINUTES, f.refresh_minutes, dir),
            Setting::MaxAge => f.max_age_hours = cycle(MAX_AGE_HOURS, f.max_age_hours, dir),
            Setting::Feeds | Setting::Custom | Setting::RefreshNow | Setting::Open => {}
        }
        self.settings_changed(s);
    }

    fn press(&mut self, s: Setting, _: &mut Cx) {
        match s {
            Setting::RefreshNow => self.refresh(),
            Setting::Open => {
                if let Some(h) = self.current() {
                    open(&h.link);
                }
            }
            _ => {}
        }
    }

    fn text(&self, s: Setting) -> String {
        match s {
            Setting::Custom => self.config.feeds.custom_text(),
            _ => String::new(),
        }
    }

    fn set_text(&mut self, s: Setting, text: &str, _: &mut Cx) {
        if s == Setting::Custom {
            self.config.feeds.set_custom_text(text);
            self.settings_changed(s);
        }
    }
}

impl Fregn {
    fn settings_changed(&mut self, s: Setting) {
        let now = Instant::now();
        self.rotor.since = now;
        self.ticker.jump(0, now);
        self.rebuild();
        if s.refeeds()
            && let Some(e) = &self.engine
        {
            e.reconfigure(self.config.feeds.clone());
        }
    }

    /// Fetches a picture, if they're on.
    fn want(&mut self, url: Option<String>) {
        if self.config.display.picture.is_on()
            && let Some(url) = url
        {
            self.pictures.want(&url);
        }
    }

    /// Draws headline `i`'s picture (or leaves its place) at the left of `body`; returns the
    /// rest. `keep`: the room stays when this headline has none.
    fn beside_picture(
        &mut self,
        buf: &mut Buffer,
        body: Rect,
        i: usize,
        keep: bool,
        graphics: bool,
    ) -> Rect {
        let style = self.config.display.picture;
        let w = 2 * body.height;
        if !style.is_on() || body.height < PICTURE_ROWS || body.width < w + 1 + PICTURE_TEXT {
            return body;
        }
        let url = self.items[i].image.clone();
        self.want(url.clone());
        let url = url.filter(|u| !self.pictures.failed(u));
        if url.is_none() && !keep {
            return body;
        }
        let area = Rect { width: w, ..body };
        if let Some(url) = url {
            if graphics && style.is_picture() {
                // Sent as a picture after the draw; the cells stay blank under it.
                self.place = Some((url, area));
            } else if let Some(p) = self.pictures.get(&url) {
                p.draw(buf, area, style);
            }
        }
        Rect {
            x: body.x + w + 1,
            width: body.width - w - 1,
            ..body
        }
    }

    /// The ticker's: the picture of the headline under its middle. The room is kept while
    /// any headline has one, so the text doesn't jump.
    fn beside_ticker(
        &mut self,
        buf: &mut Buffer,
        body: Rect,
        now: Instant,
        graphics: bool,
    ) -> Rect {
        if self.items.iter().all(|h| h.image.is_none()) {
            return body;
        }
        let width = match self.drawn.width {
            0 => body.width,
            w => w,
        } as usize;
        let strip = self.strip(width);
        let offset = self.ticker.offset(now, self.speed(), strip.len());
        let i = strip.item_at(offset + width / 2).unwrap_or(0);
        self.beside_picture(buf, body, i, true, graphics)
    }

    /// Show, replace or remove the picture to match the last draw.
    fn send_picture(&mut self, main: bool, cx: &mut Cx) {
        let picture = match &self.place {
            Some((url, area)) if main => self.pictures.get(url).map(|p| (p.clone(), *area)),
            _ => None,
        };
        let want = picture.as_ref().map(|(p, area)| Shown {
            picture: Arc::as_ptr(p) as usize,
            area: *area,
            style: self.config.display.picture,
            cell: (cx.grid.cw, cx.grid.ch),
        });
        if want == self.shown {
            return;
        }
        let escape = match picture {
            Some((p, area)) => {
                let w = area.width as usize * cx.grid.cw as usize;
                let h = area.height as usize * cx.grid.ch as usize;
                let rgba = p.pixels(self.config.display.picture, PICTURE_DOTS, w, h);
                self.swap.show(area.x, area.y, w, h, &rgba)
            }
            None => self.swap.hide(),
        };
        cx.escape(&escape);
        self.shown = want;
    }

    fn draw_rotate(&self, buf: &mut Buffer, body: Rect, h: &Headline, accent: Style, s: &Styles) {
        let d = &self.config.display;
        let w = body.width as usize;
        let mut meta: Vec<(String, Style)> = Vec::new();
        if d.show_source {
            let stale = self.stale().contains(&h.source);
            meta.push((h.source.to_uppercase(), if stale { s.dim } else { accent }));
        }
        let age = fetch::age(h.published, Utc::now());
        if d.show_age && !age.is_empty() {
            if !meta.is_empty() {
                meta.push((" · ".into(), s.dim));
            }
            meta.push((age, s.soft));
        }
        let meta_rows = u16::from(!meta.is_empty() && body.height >= 2);
        let lines = wrap(&h.title, w, (body.height - meta_rows) as usize);
        let block = meta_rows + lines.len() as u16;
        let mut y = body.y + body.height.saturating_sub(block) / 2;
        if meta_rows == 1 {
            let mut x = body.x;
            for (text, style) in &meta {
                let left = body.right().saturating_sub(x) as usize;
                let text = cut(text, left);
                buf.set_string(x, y, &text, *style);
                x += text.width() as u16;
            }
            y += 1;
        }
        for line in lines {
            buf.set_string(body.x, y, &line, s.plain);
            y += 1;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_strip(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    width: u16,
    strip: &Strip,
    offset: usize,
    accent: Style,
    s: &Styles,
) {
    for col in 0..width as usize {
        let Some(cell) = strip.cell(offset + col) else {
            return;
        };
        let style = match cell.part {
            Part::Mark => s.border,
            Part::Source => accent,
            Part::Stale => s.dim,
            Part::Age => s.soft,
            Part::Title | Part::Gap => s.plain,
        };
        let at = x + col as u16;
        // The right half of a wide character at the left edge, or its left half at the
        // right edge: a space keeps the columns in place.
        let text = if cell.text.is_empty() {
            if col == 0 { " " } else { continue }
        } else if cell.text.width() > 1 && col + 1 == width as usize {
            " "
        } else {
            cell.text.as_str()
        };
        if let Some(c) = buf.cell_mut((at, y)) {
            c.set_symbol(text).set_style(style);
        }
    }
}

/// Made-up headlines for `Widget::sample`, shared out among the enabled feeds.
const SAMPLE_TITLES: [&str; 12] = [
    "Night trains return on the coast route after forty years",
    "A terminal clock that draws itself in dots",
    "Study maps how cities cool down after sunset",
    "Open-source font adds a full set of box-drawing glyphs",
    "Small observatory catches a comet's second tail",
    "Why your status bar should fit in one line",
    "Port city tests quiet electric ferries",
    "The long history of the seven-segment display",
    "Library adds late hours after a reader survey",
    "A week with a keyboard-only desktop",
    "Weather balloons find a new use tracking smoke",
    "Notes on drawing graphs with braille characters",
];

#[cfg(test)]
mod tests {
    use rammi::host::HostConfig;

    use rammi::host::Host;
    use rammi::panel::Place;
    use rammi::shell::{Item, Shell};

    use super::*;
    use crate::config::CustomFeed;

    fn headline(src: &str, title: &str, mins: i64) -> Headline {
        Headline {
            image: None,
            source: src.into(),
            title: title.into(),
            link: format!("https://example.com/{}", title.len()),
            published: Some(Utc::now() - chrono::Duration::minutes(mins)),
        }
    }

    /// The default presets' first two feeds, with a few headlines each.
    fn cache() -> Cache {
        let feeds = Config::default().feeds.resolved();
        let mut c = Cache::default();
        let st = |items| FeedState {
            items,
            checked: 1,
            fetched: 1,
            ..Default::default()
        };
        c.feeds.insert(
            feeds[0].url.clone(),
            st(vec![
                headline(
                    &feeds[0].name,
                    "Mesa 26.1 lands Xe3 ray-tracing fixes for Lunar Lake and more",
                    12,
                ),
                headline(&feeds[0].name, "Linux 6.20 merge window opens", 90),
            ]),
        );
        c.feeds.insert(
            feeds[1].url.clone(),
            st(vec![headline(&feeds[1].name, "KDE Plasma 6.6 beta", 30)]),
        );
        c
    }

    fn shell(size: SizePreset, panel: bool) -> Shell<Fregn> {
        let config = Config {
            size,
            ..Config::default()
        };
        let (cols, rows) = config.panel_cells();
        let w = Fregn::with_cache(config, &cache());
        let host = if panel {
            Host::panel(&HostConfig::default())
        } else {
            Host::plain()
        };
        let place = panel.then_some(Place {
            x: 0,
            y: 0,
            width: 480,
            height: 132,
        });
        Shell::for_test(w, host, cols, rows, place)
    }

    #[test]
    fn rotate_shows_one_wrapped_headline() {
        let mut sh = shell(SizePreset::Medium, true);
        let screen = sh.text();
        let lines: Vec<&str> = screen.lines().collect();
        assert!(
            lines[0].starts_with("╭─┐linux + hacker┌") && lines[0].ends_with("───╮"),
            "{screen}"
        );
        assert!(screen.contains("PHORONIX · 12m"), "{screen}");
        assert!(
            screen.contains("Mesa 26.1 lands Xe3 ray-tracing fixes for"),
            "{screen}"
        );
        assert!(screen.contains("Lunar Lake and more"), "{screen}");
        assert!(lines[5].contains("┘1/3 ▱▱▱▱▱└"), "{screen}");
        assert!(
            lines.iter().all(|l| l.width() == 48),
            "fixed width:\n{screen}"
        );
    }

    #[test]
    fn steps_and_follows_the_order() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w.step(1);
        assert_eq!(sh.w.current().unwrap().title, "KDE Plasma 6.6 beta");
        sh.w.step(-1);
        sh.w.step(-1);
        assert_eq!(
            sh.w.current().unwrap().title,
            "Linux 6.20 merge window opens"
        );
        let cx = &mut sh.cx;
        sh.w.change(Setting::Order, 1, cx);
        assert_eq!(sh.w.config.display.order, Order::Interleave);
        let titles: Vec<_> = sh.w.items.iter().map(|h| h.title.as_str()).collect();
        assert_eq!(titles[1], "KDE Plasma 6.6 beta");
        assert_eq!(
            sh.w.current().unwrap().title,
            "Linux 6.20 merge window opens",
            "stays on it"
        );
    }

    #[test]
    fn scroll_draws_a_ticker_line() {
        let mut sh = shell(SizePreset::Wide, false);
        sh.w.config.display.mode = Mode::Scroll;
        let screen = sh.text();
        assert!(screen.contains("◆ PHORONIX 12m Mesa 26.1"), "{screen}");
        assert!(screen.contains("┘1/3└"), "{screen}");
        assert!(sh.w.wake().is_some());
        sh.w.step(1);
        let screen = sh.text();
        assert!(screen.contains("│ ◆ 9TO5LINUX 30m KDE Plasma"), "{screen}");
    }

    #[test]
    fn failed_feeds_keep_their_headlines() {
        let mut sh = shell(SizePreset::Medium, false);
        let feeds = sh.w.config.feeds.resolved();
        let states: States = feeds
            .iter()
            .map(|f| {
                let mut st = sh.w.states.get(&f.url).cloned().unwrap_or_default();
                st.error = Some("down".into());
                (f.clone(), st)
            })
            .collect();
        sh.w.take(states);
        assert!(sh.w.offline());
        let screen = sh.text();
        assert!(
            screen.contains("PHORONIX") && screen.contains("┘offline · 1/3"),
            "{screen}"
        );
    }

    #[test]
    fn empty_states() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w = Fregn::with_cache(Config::default(), &Cache::default());
        assert!(sh.text().contains("loading…"));
        sh.w.config.feeds.presets.clear();
        sh.w.rebuild();
        assert!(sh.text().contains("no feeds"));
        assert!(sh.w.wake().is_none());
    }

    #[test]
    fn settings_rows() {
        let mut sh = shell(SizePreset::Medium, true);
        let items = sh.items();
        assert_eq!(
            items[..2],
            [Item::App(Setting::Size), Item::App(Setting::Mode)]
        );
        assert!(
            items.contains(&Item::App(Setting::Rotate))
                && !items.contains(&Item::App(Setting::Speed))
        );
        let linux = PRESETS.iter().position(|p| p.id == "linux").unwrap();
        assert_eq!(
            sh.w.row(Setting::Preset(linux)).kind,
            Kind::Value("on".into())
        );
        let cx = &mut sh.cx;
        sh.w.change(Setting::Preset(linux), 1, cx);
        assert_eq!(sh.w.config.feeds.presets, ["hacker"]);
        assert!(sh.w.items.is_empty(), "the cached feeds were linux's");
        sh.w.set_text(Setting::Custom, "Mine https://example.com/f.xml", cx);
        assert_eq!(
            sh.w.config.feeds.custom,
            [CustomFeed {
                name: "Mine".into(),
                url: "https://example.com/f.xml".into()
            }]
        );
        assert_eq!(sh.w.title(), "hacker + custom");
        sh.w.change(Setting::Mode, 1, cx);
        assert!(sh.items().contains(&Item::App(Setting::Speed)));
    }

    #[test]
    fn the_row_the_mode_reveals_is_its_child() {
        let mut sh = shell(SizePreset::Medium, true);
        for revealed in [Setting::Rotate, Setting::Speed] {
            let rows = sh.w.settings(true);
            let mode = rows.iter().position(|s| *s == Setting::Mode).unwrap();
            assert_eq!(rows[mode + 1], revealed);
            assert!(sh.w.row(revealed).child && !sh.w.row(Setting::Mode).child);
            let cx = &mut sh.cx;
            sh.w.change(Setting::Mode, 1, cx);
        }
    }

    #[test]
    fn only_web_links_open() {
        assert!(openable("https://x/y") && openable("http://x"));
        assert!(!openable("file:///etc/passwd") && !openable("javascript:x") && !openable(""));
    }

    #[test]
    fn any_size_draws() {
        let mut sh = shell(SizePreset::Medium, false);
        for mode in [Mode::Rotate, Mode::Scroll] {
            sh.w.config.display.mode = mode;
            for cols in 1..60 {
                for rows in [1, 2, 3, 4, 5, 6, 9, 12] {
                    (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, rows);
                    sh.text();
                }
            }
        }
    }
    #[test]
    fn sample_gives_the_enabled_feeds_headlines_without_fetching() {
        let mut w = Fregn::with_cache(Config::default(), &Cache::default());
        rammi::shell::Widget::sample(&mut w);
        let feeds = Config::default().feeds.resolved();
        assert!(w.engine.is_none(), "nothing is started");
        assert!(feeds.iter().all(|f| w.states.contains_key(&f.url)));
        assert!(w.current().is_some());
    }

    #[test]
    fn a_picture_sits_left_of_the_headline() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.w = Fregn::with_cache(Config::default(), &Cache::default());
        rammi::shell::Widget::sample(&mut sh.w);
        let screen = sh.text();
        let row = screen.lines().nth(2).unwrap();
        let picture: String = row.chars().skip(2).take(8).collect();
        assert!(
            picture.chars().all(|c| ('⠀'..='⣿').contains(&c)),
            "{screen}"
        );
        sh.w.config.display.picture = Thumbnail::Blocks;
        assert!(sh.text().contains("▀▀▀▀▀▀▀▀ "));
        sh.w.config.display.picture = Thumbnail::Off;
        assert!(!sh.text().contains('▀'));
        // One without a picture has the whole width.
        sh.w.config.display.picture = Thumbnail::Blocks;
        while sh.w.current().unwrap().image.is_some() {
            sh.w.step(1);
        }
        assert!(!sh.text().contains('▀'));
        // The ticker keeps the room.
        sh.w.config.display.mode = Mode::Scroll;
        sh.w.ticker.jump(0, Instant::now());
        assert!(sh.text().contains("▀▀▀▀▀▀▀▀ "));
    }

    #[test]
    fn with_graphics_the_picture_is_sent_once_and_removed() {
        let mut sh = shell(SizePreset::Medium, false);
        sh.cx.host.caps = rammi::host::Caps::KITTY;
        rammi::shell::Widget::sample(&mut sh.w);
        assert!(sh.w.current().unwrap().image.is_some());
        sh.text();
        sh.w.drawn(true, &mut sh.cx);
        assert!(sh.cx.take_escapes().contains("a=T"));
        sh.text();
        sh.w.drawn(true, &mut sh.cx);
        assert!(sh.cx.take_escapes().is_empty(), "sent once");
        sh.w.drawn(false, &mut sh.cx);
        assert!(sh.cx.take_escapes().contains("a=d"), "removed in settings");
    }
}

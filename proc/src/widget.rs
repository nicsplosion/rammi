//! The process list: a header row and a process per row, sorted by CPU (or memory, pid,
//! name), or as a tree; columns drop as the box narrows. The filter sits in the top edge
//! (a funnel icon until something is typed, `/filter` with icons off),
//! the count in the bottom edge. The list is sampled again every `interval`. Signals to the
//! selected process are asked for and answered in the bottom edge too.
//!
//!   ╭─┐proc┌─┐/filter┌─────────────────────────────────────────────────────────────╮
//!   │   Pid Name            Command                 Thr User       Mem  Cpu%       │
//!   │› 4310 rustc           rustc --crate-name syn…   9 alice     1.0G  48.2 ⣿⣿⣿⣿⣀ │
//!   │  4200 cargo           cargo build --release     4 alice      80M  12.0 ⡇⣀⣀⣀⣀ │
//!   ╰──────────────────────────────────────────────────────────────────┘312 procs└─╯

use std::time::{Duration, Instant};

use rammi::color;
use rammi::colors::{Names, Resolved, cycle};
use rammi::frame::{Styles, cut, edge_parts};
use rammi::list::{Kind, Row};
use rammi::panel::Resize;
use rammi::shell::{Click, Cx, Draw, Widget};
use rammi::textfield::{self, TextField};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent, MouseEventKind};
use ratatui::layout::{Margin, Rect};
use ratatui::style::{Modifier, Style};
use unicode_width::UnicodeWidthStr;

use crate::config::{Config, INTERVALS, interval_label};
use crate::procs::{Proc, Sampler};
use crate::signal::{self, SIGNALS, Sig, Signaller, System, Target};
use crate::view::{self, Col, Line, SortBy};

/// The second sample comes sooner than the rest, so CPU % shows soon after starting.
const FIRST: Duration = Duration::from_millis(500);
/// The filter field's least width while typing.
const FIELD_W: u16 = 8;
/// The filter's mark with icons on: Nerd Font's funnel, which kitty and Ghostty draw
/// without the font.
const FUNNEL: &str = "\u{f0b0}";
/// How long a signal's result stays in the bottom edge.
const NOTE: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Sort,
    Tree,
    Interval,
    PerCore,
    Icons,
}

/// Clicks on the main screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// A process's row, by pid.
    Select(u32),
    /// A column's header.
    Sort(SortBy),
    /// The filter in the top edge.
    Filter,
    /// A signal in the bottom edge's list, by its place in `SIGNALS`.
    Signal(usize),
    /// The bottom edge's `y` and `n`.
    Yes,
    No,
}

/// The bottom edge when it isn't the count.
enum Edge {
    /// Picking a signal for the process; the highlighted one's place in `SIGNALS`.
    Pick(Target, usize),
    /// Asking before sending.
    Confirm(Target, Sig),
    /// A result or refusal, shown until the instant.
    Note(String, Instant),
}

pub struct ProcList {
    pub config: Config,
    sampler: Sampler,
    pub procs: Vec<Proc>,
    next: Instant,
    /// The selected process's pid; the selection follows it as the list re-sorts.
    selected: Option<u32>,
    scroll: usize,
    /// Scroll to the selection at the next draw.
    reveal: bool,
    filter: TextField,
    /// The filter field has the keys.
    typing: bool,
    /// Keys reach the box (a panel has them only after a click).
    focused: bool,
    /// Process rows at the last draw, for PgUp and PgDn.
    page: usize,
    edge: Option<Edge>,
    signals: Box<dyn Signaller>,
    /// The processes are made up (`--sample`): never read again.
    sampled: bool,
}

impl ProcList {
    pub fn new(config: Config) -> ProcList {
        let mut sampler = Sampler::default();
        let procs = sampler.sample(config.per_core);
        ProcList {
            config,
            sampler,
            procs,
            next: Instant::now() + FIRST,
            selected: None,
            scroll: 0,
            reveal: false,
            filter: TextField::default(),
            typing: false,
            focused: true,
            page: 10,
            edge: None,
            signals: Box::new(System),
            sampled: false,
        }
    }

    pub fn lines(&self) -> Vec<Line> {
        let c = &self.config;
        view::lines(&self.procs, &self.filter.text(), c.sort, c.tree)
    }

    fn pid_at(&self, l: &Line) -> u32 {
        self.procs[l.at].pid
    }

    /// Samples again. A selected process that went away leaves the selection at its place
    /// in the list.
    pub fn refresh(&mut self) {
        let before = self.lines();
        let at = self
            .selected
            .and_then(|pid| before.iter().position(|l| self.pid_at(l) == pid));
        if !self.sampled {
            self.procs = self.sampler.sample(self.config.per_core);
        }
        self.next = Instant::now() + self.config.every();
        let after = self.lines();
        if let (Some(pid), Some(i)) = (self.selected, at)
            && !after.iter().any(|l| self.pid_at(l) == pid)
        {
            self.selected = after
                .get(i.min(after.len().saturating_sub(1)))
                .map(|l| self.pid_at(l));
        }
    }

    fn select(&mut self, pid: Option<u32>, cx: &mut Cx) {
        self.selected = pid;
        self.reveal = true;
        self.want_keys(cx);
    }

    /// A panel takes keys only while there is a selection or a filter being typed.
    fn want_keys(&self, cx: &mut Cx) {
        cx.keyboard(self.selected.is_some() || self.typing || self.asking());
    }

    /// Moves the selection `d` rows (the first move selects the first or last row).
    fn step(&mut self, d: isize, cx: &mut Cx) {
        let lines = self.lines();
        if lines.is_empty() {
            return;
        }
        let at = self
            .selected
            .and_then(|pid| lines.iter().position(|l| self.pid_at(l) == pid));
        let i = match at {
            Some(i) => i.saturating_add_signed(d).min(lines.len() - 1),
            None if d < 0 => lines.len() - 1,
            None => 0,
        };
        let pid = self.pid_at(&lines[i]);
        self.select(Some(pid), cx);
    }

    /// A signal or the signal list is being asked for: the keys answer it.
    fn asking(&self) -> bool {
        matches!(self.edge, Some(Edge::Pick(..) | Edge::Confirm(..)))
    }

    fn note(&mut self, text: impl Into<String>) {
        self.edge = Some(Edge::Note(text.into(), Instant::now() + NOTE));
    }

    /// Asks to send `sig` to the selected process (or, without one, which signal), or
    /// refuses if it isn't this user's.
    fn ask(&mut self, sig: Option<Sig>, cx: &mut Cx) {
        let Some(p) = self
            .selected
            .and_then(|pid| self.procs.iter().find(|p| p.pid == pid))
        else {
            return;
        };
        let t = Target {
            pid: p.pid,
            start: p.start,
            uid: p.uid,
            name: p.name.clone(),
        };
        if !signal::allowed(&*self.signals, &t) {
            self.note("not yours");
            return;
        }
        self.edge = Some(match sig {
            Some(sig) => Edge::Confirm(t, sig),
            None => Edge::Pick(t, 0),
        });
        self.want_keys(cx);
    }

    /// The signal at `at` in the list is picked: ask before sending it.
    fn pick(&mut self, at: usize) {
        if let Some(Edge::Pick(t, _)) = self.edge.take() {
            self.edge = Some(Edge::Confirm(t, SIGNALS[at]));
        }
    }

    /// Sends the signal asked about (`yes`) or lets it go; a sent signal's result shows in
    /// the edge and the list is sampled again.
    fn answer(&mut self, yes: bool, cx: &mut Cx) {
        if let Some(Edge::Confirm(t, sig)) = self.edge.take()
            && yes
        {
            let said = signal::send(&mut *self.signals, &t, sig);
            self.note(said);
            self.refresh();
            // Again soon, so a process that exits leaves the list.
            self.next = Instant::now() + FIRST;
        }
        self.want_keys(cx);
    }

    /// Keys while asking.
    fn answer_key(&mut self, key: KeyEvent, cx: &mut Cx) {
        let n = SIGNALS.len();
        match (&mut self.edge, key.code) {
            (Some(Edge::Confirm(..)), KeyCode::Char('y' | 'Y') | KeyCode::Enter) => {
                self.answer(true, cx)
            }
            (Some(Edge::Confirm(..)), KeyCode::Char('n' | 'N' | 'q') | KeyCode::Esc)
            | (Some(Edge::Pick(..)), KeyCode::Char('q') | KeyCode::Esc) => self.answer(false, cx),
            (Some(Edge::Pick(_, at)), KeyCode::Left | KeyCode::Char('h')) => {
                *at = (*at + n - 1) % n
            }
            (Some(Edge::Pick(_, at)), KeyCode::Right | KeyCode::Char('l')) => *at = (*at + 1) % n,
            (Some(Edge::Pick(_, at)), KeyCode::Enter) => {
                let at = *at;
                self.pick(at)
            }
            (Some(Edge::Pick(..)), KeyCode::Char(c @ '1'..='9')) => {
                let at = c as usize - '1' as usize;
                if at < n {
                    self.pick(at)
                }
            }
            _ => {}
        }
    }

    /// The bottom edge's text in `inside`'s width at row `y`: a question, the signal list,
    /// a note or the count.
    fn draw_edge(&self, buf: &mut Buffer, inside: Rect, y: u16, d: &mut Draw<'_, Action>) {
        let s = d.styles;
        let accent = Style::new()
            .fg(color::color(d.colors.accent))
            .add_modifier(Modifier::BOLD);
        let room = inside.width.saturating_sub(4) as usize;
        let fits =
            |parts: &[(String, Style)]| parts.iter().map(|(t, _)| t.width()).sum::<usize>() <= room;
        let parts: Vec<(String, Style)> = match &self.edge {
            Some(Edge::Confirm(t, sig)) => {
                let tail = |q: String| {
                    vec![
                        (q, s.plain),
                        ("y".into(), accent),
                        ("/".into(), s.soft),
                        ("n".into(), accent),
                    ]
                };
                let pid = t.pid;
                let sig = sig.name();
                // The name is cut to fit, then left out, then the question shortened.
                let bare = format!("kill {pid}  ({sig})? ");
                let name_room = room.saturating_sub(bare.width() + 3);
                let mut parts = tail(if name_room >= 3 {
                    let name = cut(&t.name, name_room);
                    format!("kill {pid} {name} ({sig})? ")
                } else {
                    format!("kill {pid} ({sig})? ")
                });
                if !fits(&parts) {
                    parts = tail(format!("{sig} {pid}? "));
                }
                parts
            }
            Some(Edge::Pick(t, at)) => {
                let mut all = vec![(format!("signal {} ", t.pid), s.plain)];
                for (i, sig) in SIGNALS.iter().enumerate() {
                    if i > 0 {
                        all.push((" ".into(), s.plain));
                    }
                    all.push((sig.name().into(), if i == *at { accent } else { s.soft }));
                }
                if fits(&all) {
                    all
                } else {
                    vec![
                        (format!("signal {} ", t.pid), s.plain),
                        ("‹".into(), s.soft),
                        (SIGNALS[*at].name().into(), accent),
                        ("›".into(), s.soft),
                    ]
                }
            }
            Some(Edge::Note(text, _)) => vec![(cut(text, room), s.plain)],
            None => {
                let shown = self.lines().len();
                let label = if self.filter.text().trim().is_empty() {
                    format!("{} procs", self.procs.len())
                } else {
                    format!("{shown}/{} procs", self.procs.len())
                };
                vec![(label, s.plain)]
            }
        };
        if !fits(&parts) {
            return;
        }
        edge_parts(buf, inside, y, &parts, s);
        // Where `edge_parts` put them: `┘` and the parts end one cell before the right.
        let w: usize = parts.iter().map(|(t, _)| t.width()).sum();
        let mut x = inside.right() - w as u16 - 2;
        for (i, (text, _)) in parts.iter().enumerate() {
            let tw = text.width() as u16;
            let hit = Rect::new(x, y, tw, 1);
            match (&self.edge, i) {
                (Some(Edge::Confirm(..)), 1) => d.hit(hit, Action::Yes),
                (Some(Edge::Confirm(..)), 3) => d.hit(hit, Action::No),
                (Some(Edge::Pick(..)), 1..) => {
                    if let Some(k) = SIGNALS.iter().position(|g| g.name() == text) {
                        d.hit(hit, Action::Signal(k));
                    }
                }
                _ => {}
            }
            x += tw;
        }
    }

    fn sort_by(&mut self, by: SortBy, cx: &mut Cx) {
        self.config.sort = by;
        self.reveal = true;
        cx.save();
    }

    fn open_filter(&mut self, cx: &mut Cx) {
        self.typing = true;
        self.filter.focused = cx.panel.is_none() || self.focused;
        self.want_keys(cx);
    }

    fn close_filter(&mut self, clear: bool, cx: &mut Cx) {
        if clear {
            self.filter = TextField::default();
        }
        self.typing = false;
        self.filter.focused = false;
        self.reveal = true;
        self.want_keys(cx);
    }

    /// `┐/filter┌` after the title in the top edge (row `y`), from `x` up to `end`.
    fn draw_filter(
        &self,
        buf: &mut Buffer,
        (x, y): (u16, u16),
        end: u16,
        s: &Styles,
        d: &mut Draw<'_, Action>,
    ) {
        let text = self.filter.text();
        // What starts the field while it holds text, and what it shows empty.
        let (mark, idle) = if self.config.icons {
            (FUNNEL, FUNNEL)
        } else {
            ("/", "/filter")
        };
        let want = if self.typing {
            (self.filter.width() as u16 + 2).max(FIELD_W)
        } else if text.is_empty() {
            idle.width() as u16
        } else {
            text.width() as u16 + 1
        };
        // `─┐`, the field, `┌`.
        let room = end.saturating_sub(x + 3);
        // The funnel alone fits where `/filter` would not.
        if room < 4.min(want) {
            return;
        }
        let w = want.min(room);
        buf.set_string(x, y, "─┐", s.border);
        let field = Rect::new(x + 2, y, w, 1);
        buf.set_string(field.x, y, " ".repeat(w as usize), s.plain);
        if self.typing || !text.is_empty() {
            buf.set_string(field.x, field.y, mark, s.value);
            let rest = Rect {
                x: field.x + 1,
                width: w - 1,
                ..field
            };
            if self.typing {
                self.filter.draw(buf, rest, s.text, None);
            } else {
                buf.set_string(rest.x, rest.y, cut(&text, rest.width as usize), s.text);
            }
        } else {
            buf.set_stringn(field.x, field.y, idle, w as usize, s.soft);
        }
        buf.set_string(field.right(), field.y, "┌", s.border);
        d.hit(field, Action::Filter);
    }
}

impl Widget for ProcList {
    type Msg = ();
    type Action = Action;
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: Some("Selection"),
        alarm: None,
        gradient: Some("CPU"),
    };

    rammi::config_plumbing!();

    fn resize(&self) -> Option<Resize> {
        Some(self.config.resize())
    }

    fn handle(&mut self, _: (), _: &mut Cx) {}

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, Action>) {
        let s = d.styles;
        ratatui::widgets::Widget::render(s.frame(), area, buf);
        if area.width >= 11 {
            // `─┐proc┌`, then the filter straight after it, so the shell's menu button
            // follows both (`rammi::frame::buttons`).
            rammi::frame::edge_title(buf, area.x, area.y, crate::config::APP, 7, s);
            self.draw_filter(
                buf,
                (area.x + 4 + crate::config::APP.len() as u16, area.y),
                area.right().saturating_sub(5),
                s,
                d,
            );
        }
        let inside = area.inner(Margin::new(1, 1));
        if inside.height == 0 || inside.width < 3 {
            return;
        }
        let body = Rect {
            x: inside.x + 1,
            width: inside.width - 2,
            ..inside
        };
        let lines = self.lines();
        let cols = view::layout(
            body.width,
            view::pid_width(&self.procs),
            view::user_width(&self.procs),
            self.config.tree,
        );
        let header = Style::new()
            .fg(color::color(d.colors.accent))
            .add_modifier(Modifier::BOLD);
        let mut x = body.x;
        for &(c, w) in &cols {
            let sorted = c != Col::Bar && c.sort() == Some(self.config.sort);
            let style = if sorted { header } else { s.text };
            put(buf, x, body.y, w, c.header(), c.right(), style);
            if let Some(by) = c.sort() {
                d.hit(Rect::new(x, body.y, w, 1), Action::Sort(by));
            }
            x += w + 1;
        }

        let rows = body.height.saturating_sub(1) as usize;
        self.page = rows.max(1);
        let at = self
            .selected
            .and_then(|pid| lines.iter().position(|l| self.pid_at(l) == pid));
        if std::mem::take(&mut self.reveal)
            && let Some(i) = at
        {
            if i < self.scroll {
                self.scroll = i;
            } else if rows > 0 && i >= self.scroll + rows {
                self.scroll = i + 1 - rows;
            }
        }
        self.scroll = self.scroll.min(lines.len().saturating_sub(rows));
        if lines.is_empty() && rows > 0 {
            let text = if self.procs.is_empty() {
                "no processes"
            } else {
                "no match"
            };
            buf.set_string(body.x, body.y + 1, cut(text, body.width as usize), s.soft);
        }
        for (n, l) in lines.iter().skip(self.scroll).take(rows).enumerate() {
            let y = body.y + 1 + n as u16;
            let p = &self.procs[l.at];
            let selected = self.selected == Some(p.pid);
            draw_row(buf, body.x, y, &cols, p, &l.prefix, selected, d.colors, s);
            if selected {
                buf.set_string(inside.x, y, "›", header);
            }
            d.hit(
                Rect::new(inside.x, y, inside.width, 1),
                Action::Select(p.pid),
            );
        }

        self.draw_edge(buf, inside, area.bottom() - 1, d);
    }

    fn act(&mut self, action: Action, _: Click, cx: &mut Cx) {
        match action {
            Action::Signal(at) => return self.pick(at),
            Action::Yes | Action::No => return self.answer(action == Action::Yes, cx),
            // A click elsewhere lets a question go.
            _ if self.asking() => self.answer(false, cx),
            _ => {}
        }
        match action {
            Action::Select(pid) => {
                if self.typing {
                    self.close_filter(false, cx);
                }
                let again = self.selected == Some(pid);
                self.select((!again).then_some(pid), cx);
            }
            Action::Sort(by) => self.sort_by(by, cx),
            Action::Filter => self.open_filter(cx),
            Action::Signal(_) | Action::Yes | Action::No => {}
        }
    }

    fn typing(&self) -> bool {
        self.typing || self.asking()
    }

    fn paste(&mut self, text: &str, _: &mut Cx) {
        if self.typing {
            self.filter.paste(text);
            self.scroll = 0;
        }
    }

    fn focus(&mut self, on: bool) {
        self.focused = on;
        if self.typing {
            self.filter.focused = on;
        }
    }

    fn key(&mut self, key: KeyEvent, cx: &mut Cx) {
        let page = self.page as isize;
        if self.asking() {
            return self.answer_key(key, cx);
        }
        if self.typing {
            match self.filter.key(key) {
                textfield::Key::Submit => self.close_filter(false, cx),
                textfield::Key::Cancel => self.close_filter(true, cx),
                textfield::Key::Edited => {
                    self.scroll = 0;
                    self.reveal = true;
                }
                textfield::Key::Ignored => match key.code {
                    KeyCode::Down => self.step(1, cx),
                    KeyCode::Up => self.step(-1, cx),
                    KeyCode::PageDown => self.step(page, cx),
                    KeyCode::PageUp => self.step(-page, cx),
                    _ => {}
                },
            }
            return;
        }
        match key.code {
            KeyCode::Down | KeyCode::Char('j') => self.step(1, cx),
            KeyCode::Up | KeyCode::Char('k') => self.step(-1, cx),
            KeyCode::PageDown => self.step(page, cx),
            KeyCode::PageUp => self.step(-page, cx),
            KeyCode::Home | KeyCode::Char('g') => self.step(-isize::MAX, cx),
            KeyCode::End | KeyCode::Char('G') => self.step(isize::MAX, cx),
            KeyCode::Char('f' | '/') => self.open_filter(cx),
            KeyCode::Char('c') => self.sort_by(SortBy::Cpu, cx),
            KeyCode::Char('m') => self.sort_by(SortBy::Mem, cx),
            KeyCode::Char('p') => self.sort_by(SortBy::Pid, cx),
            KeyCode::Char('n') => self.sort_by(SortBy::Name, cx),
            KeyCode::Left => self.sort_by(cycle(SortBy::ALL, self.config.sort, -1), cx),
            KeyCode::Right => self.sort_by(cycle(SortBy::ALL, self.config.sort, 1), cx),
            KeyCode::Char('x') => self.ask(Some(Sig::Term), cx),
            KeyCode::Char('X') => self.ask(Some(Sig::Kill), cx),
            KeyCode::Char('S') => self.ask(None, cx),
            KeyCode::Char('t') => {
                self.config.tree = !self.config.tree;
                self.reveal = true;
                cx.save();
            }
            KeyCode::Esc if self.selected.is_some() => self.select(None, cx),
            KeyCode::Esc => self.close_filter(true, cx),
            _ => {}
        }
    }

    fn mouse(&mut self, m: &MouseEvent, _: (i64, i64), _: &mut Cx) -> bool {
        match m.kind {
            MouseEventKind::ScrollDown => self.scroll = self.scroll.saturating_add(3),
            MouseEventKind::ScrollUp => self.scroll = self.scroll.saturating_sub(3),
            _ => return false,
        }
        true
    }

    fn sample(&mut self) {
        self.sampled = true;
        self.procs = crate::procs::sample_list();
        self.signals = Box::new(signal::Nobody);
    }

    fn wake(&self) -> Option<Instant> {
        match self.edge {
            Some(Edge::Note(_, until)) => Some(self.next.min(until)),
            _ => Some(self.next),
        }
    }

    fn tick(&mut self, _: &mut Cx) {
        if let Some(Edge::Note(_, until)) = self.edge
            && Instant::now() >= until
        {
            self.edge = None;
        }
        if Instant::now() >= self.next {
            self.refresh();
        }
    }

    fn settings(&self, _panel: bool) -> Vec<Setting> {
        vec![
            Setting::Sort,
            Setting::Tree,
            Setting::Interval,
            Setting::PerCore,
            Setting::Icons,
        ]
    }

    fn row(&self, s: Setting) -> Row {
        let c = &self.config;
        let on = |b: bool| Kind::Value(if b { "on" } else { "off" }.into());
        let (label, kind) = match s {
            Setting::Sort => ("Sort by", Kind::Value(c.sort.name().into())),
            Setting::Tree => ("Tree", on(c.tree)),
            Setting::Interval => ("Refresh", Kind::Value(interval_label(c.interval))),
            Setting::PerCore => (
                "CPU %",
                Kind::Value(if c.per_core { "of a core" } else { "of all" }.into()),
            ),
            Setting::Icons => ("Icons", on(c.icons)),
        };
        Row {
            label: label.into(),
            indent: false,
            child: false,
            kind,
        }
    }

    fn change(&mut self, s: Setting, dir: i8, _: &mut Cx) {
        let c = &mut self.config;
        match s {
            Setting::Sort => c.sort = cycle(SortBy::ALL, c.sort, dir),
            Setting::Tree => c.tree = !c.tree,
            Setting::Interval => {
                c.interval = cycle(INTERVALS, c.interval, dir);
                self.next = self.next.min(Instant::now() + c.every());
            }
            // The next sample's CPU % is in the new unit.
            Setting::PerCore => c.per_core = !c.per_core,
            Setting::Icons => c.icons = !c.icons,
        }
    }
}

/// `text` in `w` cells at (`x`, `y`), cut to fit, at the right if `right`.
fn put(buf: &mut Buffer, x: u16, y: u16, w: u16, text: &str, right: bool, style: Style) {
    let text = cut(text, w as usize);
    let pad = if right {
        w.saturating_sub(text.width() as u16)
    } else {
        0
    };
    buf.set_string(x + pad, y, &text, style);
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    cols: &[(Col, u16)],
    p: &Proc,
    prefix: &str,
    selected: bool,
    c: &Resolved,
    s: &Styles,
) {
    let frac = (p.cpu / 100.0).clamp(0.0, 1.0);
    let pick = |st: Style| {
        if selected {
            Style::new()
                .fg(color::color(c.accent))
                .add_modifier(Modifier::BOLD)
        } else {
            st
        }
    };
    let cpu_style = if p.cpu > 0.0 {
        Style::new().fg(color::color(c.gradient_at(frac)))
    } else {
        s.dim
    };
    let mut x = x;
    for &(col, w) in cols {
        match col {
            Col::Pid => put(buf, x, y, w, &p.pid.to_string(), true, pick(s.soft)),
            Col::Name => {
                let pre = cut(prefix, w as usize);
                buf.set_string(x, y, &pre, s.dim);
                let pw = pre.width() as u16;
                put(buf, x + pw, y, w - pw, &p.name, false, pick(s.plain));
            }
            Col::Cmd => put(buf, x, y, w, &p.cmd, false, pick(s.soft)),
            Col::Threads => put(buf, x, y, w, &p.threads.to_string(), true, pick(s.soft)),
            Col::User => put(buf, x, y, w, &p.user, false, pick(s.soft)),
            Col::Mem => {
                let st = if p.rss == 0 { s.dim } else { s.plain };
                put(buf, x, y, w, &view::mem_text(p.rss), true, pick(st));
            }
            Col::Cpu => put(buf, x, y, w, &view::cpu_text(p.cpu), true, pick(cpu_style)),
            Col::Bar => meter(buf, x, y, w, frac, c, s.dim),
        }
        x += w + 1;
    }
}

/// A row of `w` cells filled to `frac` in half cells: lit `⣿` (a half `⡇`) along the
/// gradient, the rest a dim floor `⣀`. Systm's detail meter, but tiny shares stay dark.
fn meter(buf: &mut Buffer, x: u16, y: u16, w: u16, frac: f64, colors: &Resolved, floor: Style) {
    let halves = w as usize * 2;
    let mut lit = (frac.clamp(0.0, 1.0) * halves as f64).round() as usize;
    // Anything from 1% shows; less would light most rows of a busy machine's list.
    if frac >= 0.01 {
        lit = lit.max(1);
    }
    for i in 0..w as usize {
        let Some(cell) = buf.cell_mut((x + i as u16, y)) else {
            continue;
        };
        let color = color::color(colors.gradient_at(i as f64 / w.max(2) as f64));
        if 2 * i + 2 <= lit {
            cell.set_char('⣿').set_fg(color);
        } else if 2 * i < lit {
            cell.set_char('⡇').set_fg(color);
        } else {
            cell.set_char('⣀').set_style(floor);
        }
    }
}

#[cfg(test)]
mod tests {
    use rammi::host::Host;
    use rammi::shell::{Msg, Shell};
    use ratatui::crossterm::event::{Event, KeyModifiers, MouseButton};

    use super::*;
    use crate::signal::tests::{Fake, ME};
    use crate::view::tests::sample;

    fn shell(cols: u16, rows: u16) -> Shell<ProcList> {
        let mut w = ProcList::new(Config::default());
        w.procs = sample();
        Shell::for_test(w, Host::plain(), cols, rows, None)
    }

    fn key(sh: &mut Shell<ProcList>, code: KeyCode) {
        sh.handle(Msg::Input(Event::Key(KeyEvent::new(
            code,
            KeyModifiers::NONE,
        ))));
    }

    fn typed(sh: &mut Shell<ProcList>, text: &str) {
        for c in text.chars() {
            key(sh, KeyCode::Char(c));
        }
    }

    fn click() -> Click {
        Click {
            px: (0, 0),
            area: Rect::default(),
        }
    }

    #[test]
    fn a_wide_box_shows_every_column_sorted_by_cpu() {
        let screen = shell(80, 12).text();
        let l: Vec<&str> = screen.lines().collect();
        assert!(l[0].starts_with("╭─┐proc┌─┐\u{f0b0}┌─"), "{screen}");
        let mut sh = shell(80, 12);
        sh.w.change(Setting::Icons, 1, &mut sh.cx);
        assert!(sh.text().starts_with("╭─┐proc┌─┐/filter┌"), "icons off");
        assert!(l[0].ends_with("───╮"), "{screen}");
        for h in ["Pid", "Name", "Command", "Thr", "User", "Mem", "Cpu%"] {
            assert!(l[1].contains(h), "{h}: {screen}");
        }
        assert!(l[2].contains("430 rustc") && l[2].contains("/usr/bin/rustc --flag"));
        assert!(l[2].contains("1.0G  95.5 ⣿⣿⣿⣿⣿"), "{screen}");
        assert!(l[3].contains("cargo") && l[3].contains(" 80M  12.0 ⡇⣀⣀⣀⣀"));
        assert!(l[11].contains("┘8 procs└"), "{screen}");
    }

    #[test]
    fn a_narrow_box_keeps_name_memory_and_cpu() {
        let screen = shell(40, 10).text();
        let l: Vec<&str> = screen.lines().collect();
        assert!(
            l[1].contains("Pid Name") && l[1].contains("Mem  Cpu%"),
            "{screen}"
        );
        assert!(
            !screen.contains("Command") && !screen.contains("User"),
            "{screen}"
        );
        assert!(
            l[2].contains("430 rustc") && l[2].contains("95.5"),
            "{screen}"
        );
        let screen = shell(24, 6).text();
        assert!(
            screen.contains("rustc") && !screen.contains(" 430 "),
            "{screen}"
        );
    }

    #[test]
    fn keys_select_and_sort() {
        let mut sh = shell(80, 12);
        key(&mut sh, KeyCode::Down);
        key(&mut sh, KeyCode::Down);
        assert_eq!(sh.w.selected, Some(420));
        assert!(sh.text().lines().nth(3).unwrap().starts_with("│›"));
        key(&mut sh, KeyCode::Char('m'));
        assert_eq!(sh.w.config.sort, SortBy::Mem);
        let screen = sh.text();
        let l: Vec<&str> = screen.lines().collect();
        assert!(l[2].contains("firefox"), "{screen}");
        assert!(
            l[5].starts_with("│›") && l[5].contains("cargo"),
            "the selection follows"
        );
        key(&mut sh, KeyCode::Right);
        assert_eq!(sh.w.config.sort, SortBy::Pid);
        key(&mut sh, KeyCode::End);
        assert_eq!(sh.w.selected, Some(440));
        key(&mut sh, KeyCode::Esc);
        assert_eq!(sh.w.selected, None);
        sh.w.act(Action::Sort(SortBy::Cpu), click(), &mut sh.cx);
        assert_eq!(sh.w.config.sort, SortBy::Cpu);
    }

    #[test]
    fn typing_filters_where_q_and_s_are_letters() {
        let mut sh = shell(80, 12);
        key(&mut sh, KeyCode::Char('f'));
        typed(&mut sh, "sq");
        assert!(!sh.quit, "q is typed, not quit");
        assert!(sh.text().contains("no match"));
        key(&mut sh, KeyCode::Backspace);
        key(&mut sh, KeyCode::Backspace);
        typed(&mut sh, "fi");
        let screen = sh.text();
        assert!(screen.contains("┐\u{f0b0}fi"), "{screen}");
        assert!(
            screen.contains("firefox") && screen.contains("fish"),
            "{screen}"
        );
        assert!(
            !screen.contains("rustc") && screen.contains("┘2/8 procs└"),
            "{screen}"
        );
        key(&mut sh, KeyCode::Down);
        assert_eq!(sh.w.selected, Some(440), "arrows still move while typing");
        key(&mut sh, KeyCode::Enter);
        assert!(!sh.w.typing && sh.w.filter.text() == "fi", "Enter keeps it");
        assert!(sh.text().contains("─┐\u{f0b0}fi┌─"));
        key(&mut sh, KeyCode::Esc);
        key(&mut sh, KeyCode::Esc);
        assert!(sh.w.filter.text().is_empty(), "Esc lets go, then clears");
        assert!(sh.text().contains("┘8 procs└"));
    }

    #[test]
    fn tree_view_nests_under_parents() {
        let mut sh = shell(80, 12);
        key(&mut sh, KeyCode::Char('t'));
        let screen = sh.text();
        let l: Vec<&str> = screen.lines().collect();
        assert!(l[2].contains("systemd"), "{screen}");
        assert!(
            l[4].contains("└─kitty") && l[7].contains("      └─rustc"),
            "{screen}"
        );
        assert!(!l[1].contains("Command"), "{screen}");
    }

    #[test]
    fn clicks_select_and_a_second_click_lets_go() {
        let mut sh = shell(80, 12);
        sh.w.act(Action::Select(410), click(), &mut sh.cx);
        assert_eq!(sh.w.selected, Some(410));
        sh.w.act(Action::Select(410), click(), &mut sh.cx);
        assert_eq!(sh.w.selected, None);
        sh.w.act(Action::Filter, click(), &mut sh.cx);
        assert!(sh.w.typing);
    }

    #[test]
    fn a_selection_that_exits_stays_in_place() {
        let mut sh = shell(80, 12);
        sh.w.config.sort = SortBy::Pid;
        sh.w.selected = Some(410);
        // A sample of this machine has none of the test's pids but pid 1.
        sh.w.refresh();
        assert!(sh.w.selected.is_some());
        assert_ne!(sh.w.selected, Some(410));
    }

    #[test]
    fn the_menu_button_follows_the_filter_in_the_top_edge() {
        let mut sh = shell(80, 12);
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 12)).unwrap();
        t.draw(|f| sh.draw(f)).unwrap();
        let buf = t.backend().buffer();
        let border = Styles::new(&sh.w.config.colors.resolve()).border;
        // `╭─┐proc┌─┐` the funnel `┌─≡`.
        let at = rammi::frame::buttons(buf, buf.area, border);
        assert_eq!((at.menu.x, at.menu.y), (13, 0));
    }

    #[test]
    fn settings_change_sort_tree_and_interval() {
        let mut sh = shell(80, 12);
        sh.w.change(Setting::Sort, 1, &mut sh.cx);
        sh.w.change(Setting::Tree, 1, &mut sh.cx);
        sh.w.change(Setting::Interval, 1, &mut sh.cx);
        sh.w.change(Setting::PerCore, 1, &mut sh.cx);
        let c = &sh.w.config;
        assert_eq!(
            (c.sort, c.tree, c.interval, c.per_core),
            (SortBy::Mem, true, 3.0, true)
        );
        assert_eq!(sh.w.row(Setting::Interval).kind, Kind::Value("3 s".into()));
    }

    /// A box with rustc (pid 430, alex's) selected and a fake system where it still runs.
    fn signalling() -> (Shell<ProcList>, Fake) {
        let mut sh = shell(80, 12);
        let fake = Fake::default();
        fake.procs.borrow_mut().insert(430, (4300, ME));
        fake.procs.borrow_mut().insert(1, (10, 0));
        sh.w.signals = Box::new(fake.clone());
        sh.w.selected = Some(430);
        (sh, fake)
    }

    fn bottom(sh: &mut Shell<ProcList>) -> String {
        sh.text().lines().last().unwrap().to_string()
    }

    #[test]
    fn x_asks_and_y_sends() {
        let (mut sh, fake) = signalling();
        key(&mut sh, KeyCode::Char('x'));
        let edge = bottom(&mut sh);
        assert!(edge.contains("┘kill 430 rustc (TERM)? y/n└"), "{edge}");
        key(&mut sh, KeyCode::Char('q'));
        assert!(!sh.quit && !sh.w.asking(), "q lets the question go");
        key(&mut sh, KeyCode::Char('x'));
        key(&mut sh, KeyCode::Char('n'));
        key(&mut sh, KeyCode::Char('X'));
        key(&mut sh, KeyCode::Esc);
        assert!(fake.sent.borrow().is_empty());
        assert_eq!(sh.w.selected, Some(430), "Esc only cancels");
        assert!(bottom(&mut sh).contains("┘8 procs└"));

        key(&mut sh, KeyCode::Char('X'));
        assert!(bottom(&mut sh).contains("(KILL)? y/n"));
        key(&mut sh, KeyCode::Char('y'));
        assert_eq!(*fake.sent.borrow(), [(430, Sig::Kill)]);
        let edge = bottom(&mut sh);
        assert!(edge.contains("┘sent KILL to 430└"), "{edge}");
        assert!(!sh.w.typing());
        sh.w.note("sent KILL to 430");
        if let Some(Edge::Note(_, until)) = &mut sh.w.edge {
            *until = Instant::now();
        }
        sh.w.tick(&mut sh.cx);
        assert!(sh.w.edge.is_none(), "the note goes");

        sh.w.procs = sample();
        sh.w.selected = Some(430);
        key(&mut sh, KeyCode::Char('x'));
        key(&mut sh, KeyCode::Enter);
        assert_eq!(fake.sent.borrow().last(), Some(&(430, Sig::Term)));
    }

    #[test]
    fn others_processes_are_refused() {
        let (mut sh, fake) = signalling();
        sh.w.selected = Some(1);
        key(&mut sh, KeyCode::Char('X'));
        assert!(!sh.w.asking());
        assert!(bottom(&mut sh).contains("┘not yours└"));
        key(&mut sh, KeyCode::Char('y'));
        assert!(fake.sent.borrow().is_empty());
        // The owner is checked again when sending.
        sh.w.selected = Some(430);
        key(&mut sh, KeyCode::Char('x'));
        fake.procs.borrow_mut().insert(430, (4300, 0));
        key(&mut sh, KeyCode::Char('y'));
        assert!(fake.sent.borrow().is_empty());
        assert!(bottom(&mut sh).contains("┘not yours└"));
    }

    #[test]
    fn a_reused_pid_is_not_signalled() {
        let (mut sh, fake) = signalling();
        key(&mut sh, KeyCode::Char('x'));
        // rustc exited and its pid went to a new process.
        fake.procs.borrow_mut().insert(430, (9999, ME));
        key(&mut sh, KeyCode::Char('y'));
        assert!(fake.sent.borrow().is_empty());
        let edge = bottom(&mut sh);
        assert!(edge.contains("430 is a new process, not sent"), "{edge}");

        sh.w.procs = sample();
        sh.w.selected = Some(430);
        key(&mut sh, KeyCode::Char('x'));
        fake.procs.borrow_mut().clear();
        key(&mut sh, KeyCode::Char('y'));
        assert!(bottom(&mut sh).contains("┘no such process└"));
        assert!(fake.sent.borrow().is_empty());
    }

    #[test]
    fn the_signal_list_picks_then_asks() {
        let (mut sh, fake) = signalling();
        key(&mut sh, KeyCode::Char('S'));
        let edge = bottom(&mut sh);
        assert!(
            edge.contains("┘signal 430 TERM KILL INT HUP STOP CONT USR1 USR2└"),
            "{edge}"
        );
        key(&mut sh, KeyCode::Right);
        key(&mut sh, KeyCode::Right);
        key(&mut sh, KeyCode::Char('s'));
        assert!(sh.w.asking(), "s is not settings here");
        key(&mut sh, KeyCode::Enter);
        assert!(bottom(&mut sh).contains("kill 430 rustc (INT)? y/n"));
        key(&mut sh, KeyCode::Char('y'));
        assert_eq!(*fake.sent.borrow(), [(430, Sig::Int)]);

        sh.w.procs = sample();
        sh.w.selected = Some(430);
        key(&mut sh, KeyCode::Char('S'));
        key(&mut sh, KeyCode::Left);
        assert!(matches!(sh.w.edge, Some(Edge::Pick(_, 7))), "wraps to USR2");
        key(&mut sh, KeyCode::Char('5'));
        assert!(matches!(sh.w.edge, Some(Edge::Confirm(_, Sig::Stop))));
        key(&mut sh, KeyCode::Esc);
        key(&mut sh, KeyCode::Char('S'));
        key(&mut sh, KeyCode::Esc);
        assert!(!sh.w.asking() && fake.sent.borrow().len() == 1);

        // Narrow: only the highlighted one.
        let mut sh = shell(30, 8);
        sh.w.signals = Box::new(fake.clone());
        sh.w.selected = Some(430);
        key(&mut sh, KeyCode::Char('S'));
        let edge = bottom(&mut sh);
        assert!(edge.contains("┘signal 430 ‹TERM›└"), "{edge}");
    }

    /// A left click on the bottom edge's first `text`.
    fn click_edge(sh: &mut Shell<ProcList>, text: &str) {
        let edge = bottom(sh);
        let at = edge.find(text).unwrap_or_else(|| panic!("{text}: {edge}"));
        let col = edge[..at].chars().count() as u16;
        let row = sh.cx.grid.rows - 1;
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
        ] {
            sh.handle(Msg::Input(Event::Mouse(MouseEvent {
                kind,
                column: col,
                row,
                modifiers: KeyModifiers::NONE,
            })));
        }
    }

    #[test]
    fn clicks_answer_in_the_edge() {
        let (mut sh, fake) = signalling();
        key(&mut sh, KeyCode::Char('S'));
        click_edge(&mut sh, "HUP");
        assert!(bottom(&mut sh).contains("(HUP)? y/n"));
        click_edge(&mut sh, "n└");
        assert!(!sh.w.asking());
        key(&mut sh, KeyCode::Char('x'));
        sh.w.act(Action::Select(410), click(), &mut sh.cx);
        assert!(!sh.w.asking(), "a click elsewhere lets it go");
        assert_eq!(sh.w.selected, Some(410));
        sh.w.selected = Some(430);
        key(&mut sh, KeyCode::Char('x'));
        click_edge(&mut sh, "y/n");
        assert_eq!(*fake.sent.borrow(), [(430, Sig::Term)]);
    }

    #[test]
    fn any_size_draws() {
        let mut sh = shell(80, 12);
        sh.w.selected = Some(430);
        sh.w.open_filter(&mut sh.cx);
        sh.w.filter.paste("r");
        for tree in [false, true] {
            sh.w.config.tree = tree;
            for cols in 1..90 {
                for rows in [1, 2, 3, 4, 6, 10, 24] {
                    (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, rows);
                    sh.text();
                }
            }
        }
    }
    #[test]
    fn sample_shows_made_up_processes_and_keeps_them() {
        let mut w = ProcList::new(Config::default());
        Widget::sample(&mut w);
        let made_up = w.procs.clone();
        assert!(made_up.iter().any(|p| p.name == "rustc"));
        w.refresh();
        assert_eq!(w.procs, made_up, "nothing is read from /proc");
        assert_eq!(w.signals.look(4310), None, "and nothing can be signalled");
    }
}

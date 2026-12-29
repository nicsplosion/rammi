//! The todo box: the file's name (and filter) in the top edge, the sorted open tasks with
//! their priority in the scheme's colors and due dates at the right, how many are open in
//! the bottom edge. A watcher thread notices edits to the file and the list redraws.
//!
//! Editing: click a task (or ↑ ↓) to select it; its actions (done, edit, delete) take the
//! bottom edge. A click on the priority column ticks a task off (or reopens a done one).
//! `+` in the top edge (or `a`) adds a task, typed on a line at the top. Keys: `x` / Space
//! done, `e` / Enter edit, `d` / Delete delete (asks first), `o` opens the file in the
//! editor, Esc lets go.
//!
//!   ╭─┐todo┌────────────────────────────────╮
//!   │ A Ship fregn +rammi @desk       today │
//!   │ B Call the bank              2d late │
//!   │   Buy milk @shop                     │
//!   ╰───────────────────────────┘3 open└───╯

use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use chrono::{Local, NaiveDate};
use rammi::color;
use rammi::colors::{Names, Resolved, cycle};
use rammi::frame::{Styles, cut, edge_label, edge_title};
use rammi::list::{Kind, Row};
use rammi::panel::Resize;
use rammi::shell::{Click, Cx, Draw, Tx, Widget};
use rammi::textfield::{self, TextField};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent, MouseEventKind};
use ratatui::layout::{Margin, Rect};
use ratatui::style::{Modifier, Style};
use unicode_width::UnicodeWidthStr;

use crate::config::Config;
use crate::edit;
use crate::todo::{self, Due, SortBy, Task};
use crate::watch::Waker;

const MAX_ITEMS: &[usize] = &[0, 3, 5, 8, 10, 12, 15, 20, 30];
/// The fallback check of the file, for changes inotify can't see (network
/// folders, or a different file chosen in settings).
const POLL: Duration = Duration::from_secs(5);
/// How often to look at the date, for due labels after midnight.
const DATE_CHECK: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    File,
    Filter,
    Sort,
    ShowDone,
    ShowLater,
    MaxItems,
    Numbers,
}

/// Clicks on the main screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// A task's row, by line number.
    Select(usize),
    /// A task's priority column: done, or reopened.
    Check(usize),
    Add,
    Done,
    Edit,
    Delete,
    /// ✔ on the typed line, or yes to deleting.
    Yes,
    /// ✖ on the typed line, or no to deleting.
    No,
}

/// The line being typed: a new task (`line` none) or the task on `line`, rewritten.
struct Entry {
    line: Option<usize>,
    field: TextField,
}

pub struct Verk {
    pub config: Config,
    /// A made-up list in place of the file (`--sample`): edits change it, nothing is read
    /// or written.
    sample: Option<String>,
    pub tasks: Vec<Task>,
    pub error: Option<String>,
    pub today: NaiveDate,
    scroll: usize,
    watched: Arc<Mutex<PathBuf>>,
    next_check: Instant,
    /// The selected task's line number.
    selected: Option<usize>,
    /// Scroll to the selection at the next draw (it moved by key, not by the wheel).
    reveal: bool,
    entry: Option<Entry>,
    /// A task waiting for yes to being deleted.
    confirm: Option<usize>,
    /// What went wrong with the last edit, in the bottom edge until the next key or click.
    note: Option<String>,
    /// Keys reach the box (a panel has them only after a click).
    focused: bool,
}

impl Verk {
    pub fn new(config: Config) -> Verk {
        let watched = Arc::new(Mutex::new(config.path()));
        let mut v = Verk {
            config,
            tasks: Vec::new(),
            error: None,
            today: Local::now().date_naive(),
            scroll: 0,
            watched,
            next_check: Instant::now() + DATE_CHECK,
            selected: None,
            reveal: false,
            entry: None,
            confirm: None,
            note: None,
            focused: true,
            sample: None,
        };
        v.reload();
        v
    }

    pub fn reload(&mut self) {
        if let Some(text) = &self.sample {
            self.tasks = todo::parse(text);
            self.error = None;
            return;
        }
        let path = self.config.path();
        *self.watched.lock().unwrap() = path.clone();
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                self.tasks = todo::parse(&text);
                self.error = None;
            }
            Err(e) => {
                self.tasks.clear();
                self.error = Some(match e.kind() {
                    io::ErrorKind::NotFound => "no such file".into(),
                    _ => e.to_string(),
                });
            }
        }
    }

    pub fn shown(&self) -> Vec<Task> {
        let c = &self.config;
        todo::view(&self.tasks, c.show(), &c.filter, c.sort, self.today)
    }

    fn title(&self) -> String {
        let path = self.config.path();
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "todo".into());
        match self.config.filter.trim() {
            "" => name,
            f => format!("{name} {f}"),
        }
    }

    fn scroll_by(&mut self, d: isize) {
        self.scroll = self.scroll.saturating_add_signed(d);
    }

    /// Line numbers of the tasks on screen (and scrolled past), in order.
    fn listed(&self) -> Vec<usize> {
        let shown = self.shown();
        let limit = match self.config.max_items {
            0 => shown.len(),
            n => n.min(shown.len()),
        };
        shown[..limit].iter().map(|t| t.line).collect()
    }

    fn task(&self, line: usize) -> Option<Task> {
        self.tasks.iter().find(|t| t.line == line).cloned()
    }

    fn select(&mut self, line: Option<usize>, cx: &mut Cx) {
        self.selected = line;
        self.confirm = None;
        self.reveal = true;
        // A panel takes keys only while it has something to act on.
        cx.keyboard(line.is_some() || self.entry.is_some());
    }

    /// Moves the selection `d` tasks (the first move selects the first or last task).
    fn step(&mut self, d: isize, cx: &mut Cx) {
        let listed = self.listed();
        if listed.is_empty() {
            return;
        }
        let at = self
            .selected
            .and_then(|l| listed.iter().position(|&x| x == l));
        let i = match at {
            Some(i) => i.saturating_add_signed(d).min(listed.len() - 1),
            None if d < 0 => listed.len() - 1,
            None => 0,
        };
        self.select(Some(listed[i]), cx);
    }

    /// Reads the file, changes it with `f` and writes it back; the list reloads. `None`,
    /// with the reason in the bottom edge, if anything fails.
    fn edit_file<T>(&mut self, f: impl FnOnce(&str) -> Result<(String, T), String>) -> Option<T> {
        let path = self.config.path();
        let result = match self.sample.take() {
            // The made-up list is changed where it is.
            Some(text) => match f(&text) {
                Ok((new, v)) => {
                    self.sample = Some(new);
                    Ok(v)
                }
                Err(e) => {
                    self.sample = Some(text);
                    Err(e)
                }
            },
            None => std::fs::read_to_string(&path)
                .or_else(|e| match e.kind() {
                    io::ErrorKind::NotFound => Ok(String::new()),
                    _ => Err(e),
                })
                .map_err(|e| e.to_string())
                .and_then(|text| f(&text))
                .and_then(|(text, v)| {
                    edit::write(&path, &text)
                        .map(|_| v)
                        .map_err(|e| e.to_string())
                }),
        };
        // The selection stays at its place in the list when its task goes.
        let at = self
            .selected
            .and_then(|l| self.listed().iter().position(|&x| x == l));
        self.reload();
        let listed = self.listed();
        if let Some(i) = at
            && !self.selected.is_some_and(|l| listed.contains(&l))
        {
            self.selected = listed.get(i.min(listed.len().saturating_sub(1))).copied();
        }
        match result {
            Ok(v) => Some(v),
            Err(e) => {
                self.note = Some(e);
                None
            }
        }
    }

    /// Ticks the task on `line` off, or reopens it if it's done.
    fn toggle(&mut self, line: usize) {
        let Some(task) = self.task(line) else { return };
        let today = self.today;
        self.edit_file(|text| {
            edit::check(text, line, &task)?;
            let out = if task.done {
                edit::undone(text, line)?.0
            } else {
                edit::done(text, line, today)?.0
            };
            Ok((out, ()))
        });
    }

    fn delete(&mut self, line: usize) {
        self.confirm = None;
        let Some(task) = self.task(line) else { return };
        self.edit_file(|text| {
            edit::check(text, line, &task)?;
            Ok((edit::delete(text, line)?, ()))
        });
    }

    /// Opens the typed line: empty for a new task, or the task's whole line to rewrite.
    fn open_entry(&mut self, line: Option<usize>, cx: &mut Cx) {
        let text = match line {
            Some(n) => {
                let file = std::fs::read_to_string(self.config.path()).unwrap_or_default();
                match edit::line(&file, n) {
                    Some(l) => l.trim().to_string(),
                    None => return,
                }
            }
            None => String::new(),
        };
        let mut field = TextField::of(&text);
        field.focused = cx.panel.is_none() || self.focused;
        self.entry = Some(Entry { line, field });
        self.confirm = None;
        if line.is_none() {
            self.scroll = 0;
        }
        cx.keyboard(true);
    }

    fn close_entry(&mut self, cx: &mut Cx) {
        self.entry = None;
        cx.keyboard(self.selected.is_some());
    }

    fn submit(&mut self, cx: &mut Cx) {
        let Some(entry) = self.entry.take() else {
            return;
        };
        self.note = None;
        let typed = entry.field.text();
        let today = self.today;
        match entry.line {
            None if typed.trim().is_empty() => {}
            None => {
                if let Some(n) = self.edit_file(|text| edit::add(text, &typed, today)) {
                    self.selected = Some(n);
                    self.reveal = true;
                }
            }
            Some(n) => {
                let Some(task) = self.task(n) else { return };
                self.edit_file(|text| {
                    edit::check(text, n, &task)?;
                    Ok((edit::replace(text, n, &typed)?, ()))
                });
            }
        }
        if self.note.is_some() {
            // Keep what was typed so it isn't lost.
            self.entry = Some(entry);
            return;
        }
        self.close_entry(cx);
    }

    fn open_editor(&mut self, cx: &mut Cx) {
        if let Err(e) = crate::open::open(&self.config.path(), cx.panel.is_some()) {
            self.note = Some(e);
        }
    }
}

/// What the file looks like from outside: changes when it is written or replaced.
fn stamp(p: &Path) -> (PathBuf, Option<(Option<std::time::SystemTime>, u64, u64)>) {
    let meta = std::fs::metadata(p).ok();
    (
        p.to_path_buf(),
        meta.map(|m| (m.modified().ok(), m.len(), m.ino())),
    )
}

impl Widget for Verk {
    type Msg = ();
    type Action = Action;
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: Some("Priority A"),
        alarm: None,
        gradient: Some("Priorities"),
    };

    rammi::config_plumbing!();

    fn resize(&self) -> Option<Resize> {
        Some(self.config.resize())
    }

    fn start(&mut self, tx: Tx<()>) {
        let watched = self.watched.clone();
        thread::spawn(move || {
            let mut waker = Waker::new();
            let mut last = None;
            loop {
                let path = watched.lock().unwrap().clone();
                let now = stamp(&path);
                if last.as_ref() != Some(&now) {
                    if last.is_some() && !tx.send(()) {
                        return;
                    }
                    last = Some(now);
                }
                waker.wait(&path, POLL);
            }
        });
    }

    fn sample(&mut self) {
        self.sample = Some(
            "(A) Renew the car registration due:2030-01-15 +home\n\
             (B) Review the pipeline notes @work +tools\n\
             Call the dentist @phone\n\
             Back up the photo library +home\n\
             x 2030-01-02 Order printer paper\n"
                .into(),
        );
        self.reload();
    }

    fn handle(&mut self, _: (), _: &mut Cx) {
        self.reload();
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, Action>) {
        let s = d.styles;
        ratatui::widgets::Widget::render(s.frame(), area, buf);
        // `┐+┌` near the right end, when there's room for a title too.
        let plus = area.width >= 20;
        edge_title(
            buf,
            area.x,
            area.y,
            &self.title(),
            area.width.saturating_sub(if plus { 9 } else { 6 }),
            s,
        );
        if plus {
            let x = area.right() - 7;
            buf.set_string(x, area.y, "┐", s.border);
            buf.set_string(x + 1, area.y, "+", s.value);
            buf.set_string(x + 2, area.y, "┌", s.border);
            d.hit(Rect::new(x, area.y, 3, 1), Action::Add);
        }
        let inside = area.inner(Margin::new(1, 1));
        if inside.is_empty() {
            return;
        }
        let body = Rect {
            x: inside.x + 1,
            width: inside.width.saturating_sub(2),
            ..inside
        };
        let shown = self.shown();
        let open = shown.iter().filter(|t| !t.done).count();
        let adding = self.entry.as_ref().is_some_and(|e| e.line.is_none());
        let mut y = body.y;
        if adding {
            if let Some(e) = &self.entry {
                buf.set_string(inside.x, y, "+", s.value);
                e.field.draw(
                    buf,
                    Rect { height: 1, ..body },
                    s.plain,
                    Some(("new task", s.soft)),
                );
            }
            y += 1;
        }
        let rows = body.bottom().saturating_sub(y) as usize;
        if let Some(e) = &self.error {
            let file = self.config.file.clone();
            buf.set_string(body.x, y, cut(e, body.width as usize), s.plain);
            if rows >= 2 {
                buf.set_string(body.x, y + 1, cut(&file, body.width as usize), s.soft);
            }
        } else if shown.is_empty() && !adding && rows > 0 {
            let text = if self.tasks.is_empty() {
                "nothing to do"
            } else {
                "nothing here"
            };
            buf.set_string(body.x, y, cut(text, body.width as usize), s.soft);
        }

        let limit = match self.config.max_items {
            0 => shown.len(),
            n => n.min(shown.len()),
        };
        let at = self
            .selected
            .and_then(|l| shown[..limit].iter().position(|t| t.line == l));
        if std::mem::take(&mut self.reveal)
            && let Some(i) = at
        {
            if i < self.scroll {
                self.scroll = i;
            } else if rows > 0 && i >= self.scroll + rows {
                self.scroll = i + 1 - rows;
            }
        }
        self.scroll = self.scroll.min(limit.saturating_sub(rows));
        let cols = Columns::new(&shown[..limit], self.config.numbers, self.today);
        let editing = self.entry.as_ref().and_then(|e| e.line);
        for (i, t) in shown[..limit]
            .iter()
            .skip(self.scroll)
            .take(rows)
            .enumerate()
        {
            let row = y + i as u16;
            if editing == Some(t.line) {
                if let Some(e) = &self.entry {
                    buf.set_string(inside.x, row, "›", s.value);
                    e.field.draw(
                        buf,
                        Rect {
                            y: row,
                            height: 1,
                            ..body
                        },
                        s.plain,
                        None,
                    );
                }
                continue;
            }
            draw_task(
                buf, body.x, row, body.width, t, &cols, d.colors, s, self.today,
            );
            if self.selected == Some(t.line) {
                buf.set_string(inside.x, row, "›", s.value);
                for x in body.x..body.right() {
                    if let Some(c) = buf.cell_mut((x, row)) {
                        c.modifier.insert(Modifier::BOLD);
                    }
                }
            }
            d.hit(
                Rect::new(inside.x, row, inside.width, 1),
                Action::Select(t.line),
            );
            if cols.priority {
                let x = body.x
                    + if cols.number > 0 {
                        cols.number as u16 + 1
                    } else {
                        0
                    };
                d.hit(Rect::new(x, row, 2, 1), Action::Check(t.line));
            }
        }

        let hidden = shown.len() - (limit - self.scroll).min(rows);
        let bottom = area.bottom() - 1;
        if let Some(note) = &self.note {
            edge_label(buf, inside, bottom, note, s);
        } else if self.entry.is_some() {
            edge_actions(
                buf,
                inside,
                bottom,
                &[("✔", Action::Yes), ("✖", Action::No)],
                s,
                d,
            );
        } else if self.confirm.is_some() {
            edge_actions(
                buf,
                inside,
                bottom,
                &[("delete", Action::Yes), ("cancel", Action::No)],
                s,
                d,
            );
        } else if let Some(t) = self.selected.and_then(|l| self.task(l)) {
            let done = if t.done { "reopen" } else { "done" };
            edge_actions(
                buf,
                inside,
                bottom,
                &[
                    (done, Action::Done),
                    ("edit", Action::Edit),
                    ("delete", Action::Delete),
                ],
                s,
                d,
            );
        } else {
            let labels = match (open, hidden) {
                (0, _) if self.error.is_some() => vec![],
                (n, 0) => vec![format!("{n} open")],
                (n, h) => vec![format!("{n} open · {h} more"), format!("+{h}")],
            };
            if let Some(label) = labels.iter().find(|l| l.width() as u16 + 4 <= inside.width) {
                edge_label(buf, inside, bottom, label, s);
            }
        }
    }

    fn act(&mut self, action: Action, _: Click, cx: &mut Cx) {
        self.note = None;
        match action {
            Action::Select(line) => {
                if self.entry.is_some() {
                    self.close_entry(cx);
                }
                let again = self.selected == Some(line);
                self.select((!again).then_some(line), cx);
            }
            Action::Check(line) => self.toggle(line),
            Action::Add => self.open_entry(None, cx),
            Action::Done => {
                if let Some(l) = self.selected {
                    self.toggle(l);
                }
            }
            Action::Edit => {
                if let Some(l) = self.selected {
                    self.open_entry(Some(l), cx);
                }
            }
            Action::Delete => self.confirm = self.selected,
            Action::Yes => {
                if self.entry.is_some() {
                    self.submit(cx);
                } else if let Some(l) = self.confirm {
                    self.delete(l);
                }
            }
            Action::No => {
                if self.entry.is_some() {
                    self.close_entry(cx);
                }
                self.confirm = None;
            }
        }
    }

    fn typing(&self) -> bool {
        self.entry.is_some()
    }

    fn paste(&mut self, text: &str, _: &mut Cx) {
        if let Some(e) = &mut self.entry {
            e.field.paste(text);
        }
    }

    fn focus(&mut self, on: bool) {
        self.focused = on;
        if let Some(e) = &mut self.entry {
            e.field.focused = on;
        }
    }

    fn key(&mut self, key: KeyEvent, cx: &mut Cx) {
        self.note = None;
        if let Some(e) = &mut self.entry {
            match e.field.key(key) {
                textfield::Key::Submit => self.submit(cx),
                textfield::Key::Cancel => self.close_entry(cx),
                textfield::Key::Edited | textfield::Key::Ignored => {}
            }
            return;
        }
        if let Some(line) = self.confirm {
            match key.code {
                KeyCode::Char('y' | 'd') | KeyCode::Delete | KeyCode::Enter => self.delete(line),
                _ => self.confirm = None,
            }
            return;
        }
        match key.code {
            KeyCode::Char('r') => self.reload(),
            KeyCode::Down | KeyCode::Char('j') => self.step(1, cx),
            KeyCode::Up | KeyCode::Char('k') => self.step(-1, cx),
            KeyCode::PageDown => self.step(10, cx),
            KeyCode::PageUp => self.step(-10, cx),
            KeyCode::Home => self.step(-isize::MAX, cx),
            KeyCode::End => self.step(isize::MAX, cx),
            KeyCode::Char('a' | 'n' | '+') => self.open_entry(None, cx),
            KeyCode::Char('o') => self.open_editor(cx),
            KeyCode::Esc => self.select(None, cx),
            KeyCode::Char('x' | ' ') => {
                if let Some(l) = self.selected {
                    self.toggle(l);
                }
            }
            KeyCode::Char('e') | KeyCode::Enter => {
                if let Some(l) = self.selected {
                    self.open_entry(Some(l), cx);
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => self.confirm = self.selected,
            _ => {}
        }
    }

    fn mouse(&mut self, m: &MouseEvent, _: (i64, i64), _: &mut Cx) -> bool {
        match m.kind {
            MouseEventKind::ScrollDown => self.scroll_by(1),
            MouseEventKind::ScrollUp => self.scroll_by(-1),
            _ => return false,
        }
        true
    }

    fn wake(&self) -> Option<Instant> {
        Some(self.next_check)
    }

    fn tick(&mut self, _: &mut Cx) {
        self.today = Local::now().date_naive();
        self.next_check = Instant::now() + DATE_CHECK;
    }

    fn settings(&self, _panel: bool) -> Vec<Setting> {
        vec![
            Setting::File,
            Setting::Filter,
            Setting::Sort,
            Setting::ShowDone,
            Setting::ShowLater,
            Setting::MaxItems,
            Setting::Numbers,
        ]
    }

    fn row(&self, s: Setting) -> Row {
        let c = &self.config;
        let on = |b: bool| Kind::Value(if b { "on" } else { "off" }.into());
        let (label, kind) = match s {
            Setting::File => ("File", Kind::Text(self.text(s))),
            Setting::Filter => ("Filter", Kind::Text(self.text(s))),
            Setting::Sort => ("Sort by", Kind::Value(c.sort.name().into())),
            Setting::ShowDone => ("Show done", on(c.show_done)),
            Setting::ShowLater => ("Show later", on(c.show_later)),
            Setting::MaxItems => (
                "Max items",
                Kind::Value(match c.max_items {
                    0 => "all".into(),
                    n => n.to_string(),
                }),
            ),
            Setting::Numbers => ("Line numbers", on(c.numbers)),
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
            Setting::ShowDone => c.show_done = !c.show_done,
            Setting::ShowLater => c.show_later = !c.show_later,
            Setting::MaxItems => c.max_items = cycle(MAX_ITEMS, c.max_items, dir),
            Setting::Numbers => c.numbers = !c.numbers,
            Setting::File | Setting::Filter => {}
        }
    }

    fn text(&self, s: Setting) -> String {
        match s {
            Setting::File => self.config.file.clone(),
            Setting::Filter => self.config.filter.clone(),
            _ => String::new(),
        }
    }

    fn set_text(&mut self, s: Setting, text: &str, _: &mut Cx) {
        let text = text.trim().to_string();
        match s {
            Setting::File if !text.is_empty() => {
                self.config.file = text;
                self.reload();
            }
            Setting::Filter => self.config.filter = text,
            _ => {}
        }
        self.scroll = 0;
    }
}

/// Widths shared by all rows, so priorities and text line up.
struct Columns {
    number: usize,
    priority: bool,
    due: usize,
}

impl Columns {
    fn new(tasks: &[Task], numbers: bool, today: NaiveDate) -> Columns {
        let max_line = tasks.iter().map(|t| t.line).max().unwrap_or(0);
        Columns {
            number: if numbers {
                max_line.to_string().len()
            } else {
                0
            },
            priority: tasks.iter().any(|t| t.priority.is_some() || t.done),
            due: (tasks.iter())
                .filter_map(|t| t.due.map(|d| todo::due_label(d, today).width()))
                .max()
                .unwrap_or(0),
        }
    }
}

/// A's color is the accent; B onwards walk the gradient from its strong end down.
fn priority_color(p: char, c: &Resolved) -> color::Rgb {
    match p {
        'A' => c.accent,
        'B' => c.gradient_at(1.0),
        'C' => c.gradient_at(0.5),
        _ => c.gradient_at(0.0),
    }
}

fn due_style(d: Due, c: &Resolved, s: &Styles) -> Style {
    let accent = Style::new().fg(color::color(c.accent));
    match d {
        Due::Overdue(_) => accent.add_modifier(Modifier::BOLD),
        Due::Today => accent,
        Due::Tomorrow | Due::Soon(_) => s.plain,
        Due::Later => s.soft,
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_task(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    width: u16,
    t: &Task,
    cols: &Columns,
    c: &Resolved,
    s: &Styles,
    today: NaiveDate,
) {
    let mut parts: Vec<(String, Style)> = Vec::new();
    if cols.number > 0 {
        parts.push((format!("{:>w$} ", t.line, w = cols.number), s.dim));
    }
    if cols.priority {
        let mark = match (t.done, t.priority) {
            (true, _) => ("x ".to_string(), s.dim),
            (false, Some(p)) => (
                format!("{p} "),
                Style::new()
                    .fg(color::color(priority_color(p, c)))
                    .add_modifier(Modifier::BOLD),
            ),
            (false, None) => ("  ".to_string(), s.plain),
        };
        parts.push(mark);
    }
    let due = t.due.filter(|_| !t.done).map(|d| {
        (
            todo::due_label(d, today),
            due_style(todo::due_status(d, today), c, s),
        )
    });
    let lead: usize = parts.iter().map(|(p, _)| p.width()).sum();
    let due_w = if due.is_some() { cols.due + 1 } else { 0 };
    let room = (width as usize).saturating_sub(lead + due_w);

    let text_style = |w: &str| {
        if t.done {
            s.dim
        } else if ((w.starts_with('+') || w.starts_with('@')) && w.len() > 1)
            || (w.starts_with("rec:") && w.len() > 4)
        {
            s.soft
        } else {
            s.plain
        }
    };
    let text = todo::shown_text(t);
    let fitted = cut(&text, room);
    let originals: Vec<&str> = text.split(' ').collect();
    for (i, word) in fitted.split(' ').enumerate() {
        let sep = if i == 0 { "" } else { " " };
        let style = text_style(originals.get(i).copied().unwrap_or(word));
        parts.push((format!("{sep}{word}"), style));
    }

    let mut cx = x;
    let end = x + width;
    for (text, style) in &parts {
        let left = end.saturating_sub(cx) as usize;
        if left == 0 {
            break;
        }
        let text = cut(text, left);
        buf.set_string(cx, y, &text, *style);
        cx += text.width() as u16;
    }
    if let Some((label, style)) = due {
        let w = label.width() as u16;
        if lead as u16 + w < width {
            buf.set_string(end - w, y, &label, style);
        }
    }
}

/// `┘done · edit · delete└` at the right end of `region` in the bottom edge, each word a
/// click target; fewer words when it doesn't fit.
fn edge_actions(
    buf: &mut Buffer,
    region: Rect,
    y: u16,
    items: &[(&str, Action)],
    s: &Styles,
    d: &mut Draw<'_, Action>,
) {
    let mut items = items.to_vec();
    let width = |items: &[(&str, Action)]| -> u16 {
        items.iter().map(|(t, _)| t.width() as u16).sum::<u16>() + 3 * (items.len() as u16 - 1)
    };
    while items.len() > 1 && width(&items) + 4 > region.width {
        items.pop();
    }
    let w = width(&items) + 2;
    let Some(mut x) = region.right().checked_sub(w + 1) else {
        return;
    };
    buf.set_string(x, y, "┘", s.border);
    x += 1;
    for (i, (text, action)) in items.iter().enumerate() {
        if i > 0 {
            buf.set_string(x, y, " · ", s.soft);
            x += 3;
        }
        let tw = text.width() as u16;
        buf.set_string(x, y, *text, s.value);
        d.hit(Rect::new(x, y, tw, 1), *action);
        x += tw;
    }
    buf.set_string(x, y, "└", s.border);
}

#[cfg(test)]
mod tests {

    use rammi::host::Host;
    use rammi::shell::{Item, Msg, Shell};
    use ratatui::crossterm::event::{Event, KeyModifiers};

    use super::*;

    const TODO: &str = "\
(B) Call the bank due:2026-12-17
Buy milk @shop
(A) 2026-12-18 Ship fregn +rammi @desk due:2026-12-19
x 2026-12-18 Old thing
(C) Read +books due:2026-12-30
";

    fn shell(cols: u16, rows: u16) -> Shell<Verk> {
        let config = Config {
            file: "/nonexistent/verk-test/todo.txt".into(),
            ..Config::default()
        };
        let mut v = Verk::new(config);
        v.tasks = todo::parse(TODO);
        v.error = None;
        v.today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        Shell::for_test(v, Host::plain(), cols, rows, None)
    }

    #[test]
    fn shows_sorted_open_tasks_with_due_labels() {
        let screen = shell(44, 8).text();
        let lines: Vec<&str> = screen.lines().collect();
        assert!(
            lines[0].starts_with("╭─┐todo┌") && lines[0].ends_with("───╮"),
            "{screen}"
        );
        assert!(
            lines[1].contains("A Ship fregn +rammi @desk") && lines[1].contains("today"),
            "{screen}"
        );
        assert!(
            lines[2].contains("B Call the bank") && lines[2].contains("2d late"),
            "{screen}"
        );
        assert!(
            lines[3].contains("C Read +books") && lines[3].contains("Dec 30"),
            "{screen}"
        );
        assert!(lines[4].contains("  Buy milk @shop"), "{screen}");
        assert!(
            !screen.contains("Old thing") && !screen.contains("due:"),
            "{screen}"
        );
        assert!(lines[7].contains("┘4 open└"), "{screen}");
    }

    #[test]
    fn long_text_is_cut_before_the_due_date() {
        let mut sh = shell(30, 5);
        let screen = sh.text();
        let first = screen.lines().nth(1).unwrap();
        assert!(
            first.contains('…') && first.ends_with("today │"),
            "{screen}"
        );
    }

    #[test]
    fn settings_change_what_shows() {
        let mut sh = shell(44, 10);
        sh.w.change(Setting::ShowDone, 1, &mut sh.cx);
        sh.w.set_text(Setting::Filter, " -@shop ", &mut sh.cx);
        sh.w.change(Setting::Sort, 1, &mut sh.cx);
        sh.w.change(Setting::Numbers, 1, &mut sh.cx);
        assert_eq!(sh.w.config.sort, SortBy::Due);
        let screen = sh.text();
        let lines: Vec<&str> = screen.lines().collect();
        assert!(lines[0].contains("┐todo -@shop┌"), "{screen}");
        assert!(lines[1].contains("1 B Call the bank"), "{screen}");
        assert!(lines[4].contains("4 x Old thing"), "{screen}");
        assert!(!screen.contains("milk"), "{screen}");
    }

    #[test]
    fn max_items_cuts_the_list_and_says_so() {
        let mut sh = shell(44, 10);
        sh.w.config.max_items = 2;
        let screen = sh.text();
        assert!(!screen.contains("Read"), "{screen}");
        assert!(screen.contains("┘4 open · 2 more└"), "{screen}");
    }

    #[test]
    fn scrolls_within_the_box() {
        let mut sh = shell(44, 4);
        let screen = sh.text();
        assert!(
            screen.contains("Ship") && screen.contains("2 more"),
            "{screen}"
        );
        for _ in 0..9 {
            sh.w.scroll_by(1);
        }
        let screen = sh.text();
        assert!(
            screen.contains("Read") && screen.contains("Buy milk"),
            "{screen}"
        );
        assert!(!screen.contains("Ship"), "{screen}");
    }

    #[test]
    fn a_missing_file_says_so() {
        let mut sh = shell(44, 6);
        sh.w.reload();
        let screen = sh.text();
        assert!(
            screen.contains("no such file") && screen.contains("/nonexistent/"),
            "{screen}"
        );
    }

    #[test]
    fn rows_follow_position_then_the_widgets() {
        let sh = shell(44, 10);
        assert_eq!(sh.items()[0], Item::App(Setting::File));
    }

    #[test]
    fn reload_follows_the_file() {
        let dir = std::env::temp_dir().join(format!("verk-widget-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("list.txt");
        std::fs::write(&file, "(A) first\n").unwrap();
        let mut sh = shell(44, 6);
        sh.w.set_text(Setting::File, file.to_str().unwrap(), &mut sh.cx);
        assert_eq!(sh.w.tasks.len(), 1);
        assert!(sh.text().contains("┐list┌"));
        std::fs::write(&file, "(A) first\nsecond\n").unwrap();
        sh.w.handle((), &mut sh.cx);
        assert_eq!(sh.w.tasks.len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A shell on a copy of `TODO` in its own temp file.
    fn on_file(name: &str) -> (Shell<Verk>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("verk-edit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("todo.txt");
        std::fs::write(&file, TODO).unwrap();
        let mut sh = shell(44, 10);
        sh.w.config.file = file.display().to_string();
        sh.w.reload();
        (sh, file)
    }

    fn key(sh: &mut Shell<Verk>, code: KeyCode) {
        sh.handle(Msg::Input(Event::Key(KeyEvent::new(
            code,
            KeyModifiers::NONE,
        ))));
    }

    fn typed(sh: &mut Shell<Verk>, text: &str) {
        for c in text.chars() {
            key(sh, KeyCode::Char(c));
        }
    }

    fn file_line(file: &Path, n: usize) -> String {
        std::fs::read_to_string(file)
            .unwrap()
            .lines()
            .nth(n - 1)
            .unwrap_or("")
            .to_string()
    }

    fn click() -> Click {
        Click {
            px: (0, 0),
            area: Rect::default(),
        }
    }

    #[test]
    fn arrows_select_and_x_ticks_off() {
        let (mut sh, file) = on_file("tick");
        key(&mut sh, KeyCode::Down);
        let screen = sh.text();
        let lines: Vec<&str> = screen.lines().collect();
        assert!(lines[1].starts_with("│›A Ship"), "{screen}");
        assert!(lines[9].contains("┘done · edit · delete└"), "{screen}");
        key(&mut sh, KeyCode::Char('x'));
        assert!(file_line(&file, 3).starts_with("x 2026-12-19 2026-12-18 Ship fregn"));
        assert_eq!(sh.w.selected, Some(1), "the next task takes its place");
        assert!(sh.text().contains("›B Call the bank"));
        key(&mut sh, KeyCode::Esc);
        assert_eq!(sh.w.selected, None);
        assert!(sh.text().contains("┘3 open└"));
    }

    #[test]
    fn a_adds_a_line_where_q_and_s_are_letters() {
        let (mut sh, file) = on_file("add");
        key(&mut sh, KeyCode::Char('a'));
        assert!(sh.text().lines().nth(1).unwrap().starts_with("│+"));
        typed(&mut sh, "(B) quiz @desk");
        key(&mut sh, KeyCode::Tab);
        assert!(!sh.quit && sh.w.entry.is_some());
        key(&mut sh, KeyCode::Enter);
        assert_eq!(file_line(&file, 6), "(B) 2026-12-19 quiz @desk");
        assert_eq!(sh.w.selected, Some(6));
        assert!(sh.w.entry.is_none());
        key(&mut sh, KeyCode::Char('a'));
        typed(&mut sh, "never mind");
        key(&mut sh, KeyCode::Esc);
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 6);
    }

    #[test]
    fn e_rewrites_the_whole_line() {
        let (mut sh, file) = on_file("edit");
        key(&mut sh, KeyCode::Down);
        key(&mut sh, KeyCode::Char('e'));
        assert_eq!(
            sh.w.entry.as_ref().unwrap().field.text(),
            "(A) 2026-12-18 Ship fregn +rammi @desk due:2026-12-19"
        );
        key(&mut sh, KeyCode::End);
        typed(&mut sh, " now");
        key(&mut sh, KeyCode::Enter);
        assert_eq!(
            file_line(&file, 3),
            "(A) 2026-12-18 Ship fregn +rammi @desk due:2026-12-19 now"
        );
    }

    #[test]
    fn d_asks_before_deleting() {
        let (mut sh, file) = on_file("delete");
        key(&mut sh, KeyCode::Down);
        key(&mut sh, KeyCode::Char('d'));
        assert!(sh.text().contains("┘delete · cancel└"));
        key(&mut sh, KeyCode::Char('n'));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), TODO);
        key(&mut sh, KeyCode::Char('d'));
        key(&mut sh, KeyCode::Char('y'));
        assert!(!std::fs::read_to_string(&file).unwrap().contains("Ship"));
        assert_eq!(sh.w.selected, Some(1), "Call the bank, still line 1");
    }

    #[test]
    fn clicks_select_tick_and_reopen() {
        let (mut sh, file) = on_file("click");
        sh.w.act(Action::Select(5), click(), &mut sh.cx);
        assert_eq!(sh.w.selected, Some(5));
        sh.w.act(Action::Select(5), click(), &mut sh.cx);
        assert_eq!(sh.w.selected, None, "a second click lets go");
        sh.w.act(Action::Check(2), click(), &mut sh.cx);
        assert!(file_line(&file, 2).starts_with("x 2026-12-19 Buy milk"));
        sh.w.config.show_done = true;
        sh.w.act(Action::Check(2), click(), &mut sh.cx);
        assert_eq!(file_line(&file, 2), "Buy milk @shop");
        sh.w.act(Action::Check(4), click(), &mut sh.cx);
        assert_eq!(file_line(&file, 4), "Old thing");
    }

    #[test]
    fn an_edit_on_a_changed_file_says_so_and_keeps_the_typing() {
        let (mut sh, file) = on_file("stale");
        key(&mut sh, KeyCode::Down);
        key(&mut sh, KeyCode::Char('e'));
        std::fs::write(&file, "something else\n").unwrap();
        typed(&mut sh, "!");
        key(&mut sh, KeyCode::Enter);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "something else\n");
        assert!(sh.w.entry.is_some(), "the typing is kept");
        assert!(sh.text().contains("the file changed"));
    }

    #[test]
    fn any_size_draws() {
        let mut sh = shell(44, 10);
        sh.w.config.numbers = true;
        sh.w.selected = Some(1);
        sh.w.open_entry(None, &mut sh.cx);
        sh.w.entry
            .as_mut()
            .unwrap()
            .field
            .paste("a long new task to cut");
        for cols in 1..60 {
            for rows in [1, 2, 3, 4, 5, 8, 12] {
                (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, rows);
                sh.text();
            }
        }
    }
    #[test]
    fn sample_replaces_the_list_and_never_touches_the_file() {
        let dir = std::env::temp_dir().join(format!("verk-sample-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("todo.txt");
        std::fs::write(&file, "(A) a real task\n").unwrap();
        let mut v = Verk::new(Config {
            file: file.to_str().unwrap().into(),
            ..Config::default()
        });
        assert_eq!(v.tasks.len(), 1);
        Widget::sample(&mut v);
        assert!(v.tasks.len() > 1, "the made-up list, not the file's");
        assert!(!v.tasks.iter().any(|t| t.text.contains("a real task")));
        let before = v.tasks.len();
        v.edit_file(|text| Ok((format!("{text}One more\n"), ())));
        assert_eq!(v.tasks.len(), before + 1, "edits change the made-up list");
        v.reload();
        assert_eq!(v.tasks.len(), before + 1);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "(A) a real task\n",
            "the file is as it was"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}

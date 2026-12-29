//! The notes panel: a tab per note in the top edge, the open note below as Markdown, the
//! word count in the bottom edge.
//!
//!   ╭─┐ideas ✕┌─┐shopping┌─┐work┌─┐+┌──────────╮
//!   │ Panel ideas                              │
//!   │                                          │
//!   │ • a notes panel, with tabs               │
//!   │ ☑ pick a name                            │
//!   │ ☐ write the README                       │
//!   ╰────────────────────────────────┘14 words└╯
//!
//! A click in the text (or Enter) starts editing; Esc ends it. Changes are saved a moment
//! after the last one, and whenever the panel loses the keyboard or closes. A click on a
//! tab opens it, a second on the open one renames it, `✕` closes it and `+` adds one.
//! With Hints on, `?` at the right of the top edge shows a sheet of Markdown over the note
//! while the pointer is on it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rammi::color;
use rammi::colors::{Names, Resolved};
use rammi::frame::{Styles, cut, edge_parts, edge_title};
use rammi::list::{Kind, Row};
use rammi::panel::Resize;
use rammi::shell::{Click, Cx, Draw, Widget};
use rammi::textfield::{self, TextField};
use ratatui::buffer::Buffer as Screen;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Margin, Position, Rect};
use ratatui::style::{Modifier, Style};
use unicode_width::UnicodeWidthStr;

use crate::buffer::{Buffer, Pos};
use crate::config::Config;
use crate::layout::Layout;
use crate::markdown::{Look, width};
use crate::store::{self, Order, Stamp, Store};

/// How long after the last change a note is saved.
const SAVE_AFTER: Duration = Duration::from_millis(800);
/// How often the folder is looked at for changes made elsewhere.
const CHECK: Duration = Duration::from_secs(3);
/// Two clicks this close together are a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// A tab's title is cut to this many columns, fewer when the tabs don't fit.
const TITLE_CAP: u16 = 16;
const TITLE_CAP_MIN: u16 = 4;
/// What a first note is called, and each new one after it.
const FIRST: &str = "notes";
const NEW: &str = "note";
const CLOSE: &str = "✕";
const HINTS: &str = "?";
/// The hints go away by themselves this long after the pointer last moved on `?`: a
/// pointer that leaves the panel from there is never heard of again.
const HINTS_FOR: Duration = Duration::from_secs(20);
/// The sheet: what is typed, and (drawn from the same text) what it becomes.
const SHEET: &[&str] = &[
    "# Heading",
    "## Smaller",
    "**bold**",
    "*italic*",
    "~~struck~~",
    "`code`",
    "[link](address)",
    "- item",
    "1. item",
    "- [ ] task",
    "- [x] done",
    "> quote",
    "---",
];
/// The sheet's name, in its top edge.
const SHEET_TITLE: &str = "Markdown hints";
/// The sheet's columns: what is typed, what it becomes.
const SHEET_COLS: (u16, u16) = (17, 10);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Folder,
    Markdown,
    Words,
    Hints,
}

/// Clicks on the top edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// A tab's title: opens it; a double click on the open one renames it.
    Tab(usize),
    /// `✕` on the open tab.
    Close,
    /// `+`.
    New,
    /// `?`: shows the hints, or puts them away (for a terminal that doesn't report the
    /// pointer moving).
    Hints,
}

pub struct Tab {
    pub title: String,
    pub buf: Buffer,
    /// Changed since it was last saved.
    dirty: bool,
    /// The file as last read or written; `None`: not on disk (yet).
    stamp: Option<Stamp>,
    /// The first row shown.
    scroll: usize,
}

impl Tab {
    fn new(title: String, text: &str, stamp: Option<Stamp>) -> Tab {
        Tab {
            title,
            buf: Buffer::of(text),
            dirty: false,
            stamp,
            scroll: 0,
        }
    }
}

pub struct Blad {
    pub config: Config,
    store: Store,
    /// Never empty.
    pub tabs: Vec<Tab>,
    pub open: usize,
    /// Keys go into the text.
    pub editing: bool,
    /// Whether keys reach the panel, once the terminal has said; a terminal starts with
    /// them, a desktop panel gets them with a click.
    focused: Option<bool>,
    in_panel: bool,
    /// The open tab's title being typed.
    renaming: Option<TextField>,
    /// What went wrong last, in the bottom edge until the next key or click.
    pub note: Option<String>,
    save_at: Option<Instant>,
    check_at: Instant,
    /// Scroll to the cursor at the next draw.
    reveal: bool,
    /// The column Up and Down keep to.
    want_x: Option<u16>,
    /// The pointer is held down in the text: moving it selects.
    selecting: bool,
    last_click: Option<(Instant, Pos)>,
    last_tab_click: Option<(Instant, usize)>,
    /// Ctrl+C has copied the selection as it is; another one closes.
    copied: bool,
    /// Notes closed since the start, for `u`: where the file went and its title.
    closed: Vec<(PathBuf, String)>,
    /// Where the text was last drawn, and how.
    view: Rect,
    layout: Layout,
    /// The first tab shown when they don't all fit.
    first_tab: usize,
    /// The panel has been told it may take the keyboard.
    keyboard: bool,
    /// Where `?` was last drawn.
    hint_button: Option<Rect>,
    /// The hints are shown, until then.
    hinting: Option<Instant>,
}

fn base64(bytes: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for k in 0..4 {
            out.push(if k <= chunk.len() {
                SET[(n >> (18 - 6 * k) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

/// The escape code that puts `text` on the clipboard (OSC 52).
fn to_clipboard(text: &str) -> String {
    format!("\x1b]52;c;{}\x1b\\", base64(text.as_bytes()))
}

impl Blad {
    pub fn new(config: Config) -> Blad {
        let mut store = Store::new(config.folder());
        store.memory = rammi::cli::sampling();
        let mut b = Blad {
            store,
            config,
            tabs: Vec::new(),
            open: 0,
            editing: false,
            focused: None,
            in_panel: false,
            renaming: None,
            note: None,
            save_at: None,
            check_at: Instant::now() + CHECK,
            reveal: false,
            want_x: None,
            selecting: false,
            last_click: None,
            last_tab_click: None,
            copied: false,
            closed: Vec::new(),
            view: Rect::default(),
            layout: Layout::default(),
            first_tab: 0,
            keyboard: false,
            hint_button: None,
            hinting: None,
        };
        b.load();
        b
    }

    /// Reads the folder's notes as the tabs. With none there, one empty note that reaches
    /// the disk once something is written in it.
    fn load(&mut self) {
        self.tabs.clear();
        for title in self.store.titles() {
            match self.store.read(&title) {
                Ok((text, stamp)) => self.tabs.push(Tab::new(title, &text, stamp)),
                Err(e) => self.note = Some(format!("can't read {title}: {e}")),
            }
        }
        if self.tabs.is_empty() {
            self.tabs.push(Tab::new(FIRST.into(), "", None));
        }
        let open = self.store.order().open;
        self.open = self.tabs.iter().position(|t| t.title == open).unwrap_or(0);
        self.first_tab = 0;
        self.renaming = None;
    }

    fn tab(&mut self) -> &mut Tab {
        &mut self.tabs[self.open]
    }

    fn focused(&self) -> bool {
        self.focused.unwrap_or(!self.in_panel)
    }

    fn titles(&self) -> Vec<&str> {
        self.tabs.iter().map(|t| t.title.as_str()).collect()
    }

    /// The open note changed: it is saved shortly.
    fn touch(&mut self) {
        self.tab().dirty = true;
        self.save_at = Some(Instant::now() + SAVE_AFTER);
        self.copied = false;
    }

    /// Writes every changed note. One that is empty and was never on disk stays off it.
    pub fn save_all(&mut self) {
        self.save_at = None;
        for tab in &mut self.tabs {
            if !tab.dirty {
                continue;
            }
            tab.dirty = false;
            if tab.stamp.is_none() && tab.buf.is_empty() {
                continue;
            }
            match self.store.write(&tab.title, &tab.buf.text()) {
                Ok(stamp) => tab.stamp = stamp,
                Err(e) => {
                    tab.dirty = true;
                    self.note = Some(format!("can't save {}: {e}", tab.title));
                }
            }
        }
    }

    /// Keeps the tabs' order and the open one, once there is a note on disk to order.
    fn save_order(&mut self) {
        if !self.tabs.iter().any(|t| t.stamp.is_some()) {
            return;
        }
        let order = Order {
            open: self.tabs[self.open].title.clone(),
            tabs: self.tabs.iter().map(|t| t.title.clone()).collect(),
        };
        if let Err(e) = self.store.save_order(&order) {
            self.note = Some(format!("can't save the tabs: {e}"));
        }
    }

    /// Takes in what changed in the folder from outside: a note written elsewhere is read
    /// again (unless it has unsaved changes here, which win), a new file becomes a tab and
    /// a deleted one's tab goes.
    pub fn check(&mut self) {
        self.check_at = Instant::now() + CHECK;
        if self.store.memory {
            return;
        }
        let open = self.tabs[self.open].title.clone();
        let store = self.store.clone();
        self.tabs.retain_mut(|tab| {
            let disk = store.stamp(&tab.title);
            if tab.stamp.is_none() || disk == tab.stamp {
                return true;
            }
            if disk.is_none() {
                // Deleted or renamed elsewhere: unsaved changes are written back.
                tab.stamp = None;
                return tab.dirty;
            }
            if !tab.dirty
                && let Ok((text, stamp)) = store.read(&tab.title)
            {
                let cursor = tab.buf.cursor;
                tab.buf = Buffer::of(&text);
                tab.buf.cursor = tab.buf.clamp(cursor);
                tab.stamp = stamp;
            }
            true
        });
        for title in store.titles() {
            if !self.tabs.iter().any(|t| t.title == title)
                && let Ok((text, stamp)) = store.read(&title)
            {
                self.tabs.push(Tab::new(title, &text, stamp));
            }
        }
        if self.tabs.is_empty() {
            self.tabs.push(Tab::new(FIRST.into(), "", None));
        }
        let at = self.tabs.iter().position(|t| t.title == open);
        if at.is_none() {
            self.renaming = None;
        }
        self.open = at.unwrap_or(self.open.min(self.tabs.len() - 1));
    }

    fn switch(&mut self, to: usize) {
        self.end_rename();
        if to < self.tabs.len() && to != self.open {
            self.open = to;
            self.want_x = None;
            self.copied = false;
            self.save_order();
        }
    }

    /// The tab `d` after the open one, round the ends.
    fn step_tab(&mut self, d: isize) {
        let n = self.tabs.len() as isize;
        self.switch((self.open as isize + d).rem_euclid(n) as usize);
    }

    /// A new, empty note, its title ready to be typed over.
    fn new_tab(&mut self) {
        self.end_rename();
        let title = store::free_title(NEW, &self.titles());
        self.tabs.push(Tab::new(title, "", None));
        self.open = self.tabs.len() - 1;
        self.start_rename();
    }

    fn start_rename(&mut self) {
        let mut field = TextField::of(&self.tabs[self.open].title);
        field.focused = self.focused();
        self.renaming = Some(field);
    }

    /// Takes the typed title, if it is one and no other note has it.
    fn end_rename(&mut self) {
        let Some(field) = self.renaming.take() else {
            return;
        };
        let old = self.tabs[self.open].title.clone();
        let new = match store::title(&field.text()) {
            Ok(t) if t == old => return,
            Ok(t) => t,
            Err(e) => {
                self.note = Some(e);
                return;
            }
        };
        let taken = (self.tabs.iter().enumerate())
            .any(|(i, t)| i != self.open && t.title.to_lowercase() == new.to_lowercase());
        let renamed = match taken {
            true => Err(format!("there is a note called {new} already")),
            false => self.store.rename(&old, &new),
        };
        match renamed {
            Ok(()) => {
                self.tabs[self.open].title = new;
                self.save_order();
            }
            Err(e) => self.note = Some(e),
        }
    }

    /// Closes the open tab: the note leaves the tabs and its file moves to `closed/`.
    fn close_tab(&mut self) {
        self.renaming = None;
        self.save_all();
        let title = self.tabs[self.open].title.clone();
        match self.store.close(&title) {
            Ok(Some(to)) => self.closed.push((to, title)),
            Ok(None) => {}
            Err(e) => {
                self.note = Some(e);
                return;
            }
        }
        self.tabs.remove(self.open);
        if self.tabs.is_empty() {
            self.tabs.push(Tab::new(FIRST.into(), "", None));
        }
        self.open = self.open.min(self.tabs.len() - 1);
        self.want_x = None;
        self.save_order();
    }

    /// Brings back the note closed last.
    fn reopen(&mut self) {
        let Some((from, title)) = self.closed.pop() else {
            return;
        };
        let title = store::free_title(&title, &self.titles());
        let read = (self.store.reopen(&from, &title))
            .and_then(|()| self.store.read(&title).map_err(|e| e.to_string()));
        match read {
            Ok((text, stamp)) => {
                self.tabs.push(Tab::new(title, &text, stamp));
                self.open = self.tabs.len() - 1;
                self.save_order();
            }
            Err(e) => self.note = Some(e),
        }
    }

    fn start_editing(&mut self) {
        self.editing = true;
        self.reveal = true;
    }

    fn stop_editing(&mut self) {
        self.editing = false;
        self.selecting = false;
        self.tab().buf.anchor = None;
        self.save_all();
    }

    fn scroll_by(&mut self, d: isize) {
        let tab = self.tab();
        tab.scroll = tab.scroll.saturating_add_signed(d);
        self.reveal = false;
    }

    /// Up or Down by `d` rows as they are wrapped, keeping to a column.
    fn vertical(&mut self, d: isize, select: bool) {
        let cursor = self.tabs[self.open].buf.cursor;
        let (row, x) = self.layout.place(cursor);
        let x = *self.want_x.get_or_insert(x);
        let last = self.layout.rows.len().saturating_sub(1);
        let to = row.saturating_add_signed(d).min(last);
        let buf = &mut self.tabs[self.open].buf;
        match to == row {
            true if d < 0 => buf.top(select),
            true => buf.bottom(select),
            false => buf.go(self.layout.pos_at(to, x), select),
        }
    }

    /// A press in the text at `cell`: ticks a task's box, else puts the cursor there and
    /// starts editing. A second press on the same spot selects the word.
    fn press(&mut self, cell: Position, extend: bool, cx: &mut Cx) {
        self.end_rename();
        self.note = None;
        let row = self.tabs[self.open].scroll + usize::from(cell.y - self.view.y);
        let x = cell.x.saturating_sub(self.view.x);
        if let Some(line) = self.layout.task_at(row, x) {
            if self.tab().buf.toggle_task(line) {
                self.touch();
            }
            return;
        }
        let pos = self.layout.pos_at(row, x);
        let now = Instant::now();
        let double = (self.last_click)
            .is_some_and(|(at, p)| p == pos && now.duration_since(at) < DOUBLE_CLICK);
        self.last_click = (!double).then_some((now, pos));
        let buf = &mut self.tab().buf;
        match double {
            true => buf.select_word(pos),
            false => buf.go(pos, extend),
        }
        self.selecting = !double;
        self.want_x = None;
        self.copied = false;
        self.editing = true;
        cx.keyboard(true);
    }

    /// A key while the text is edited.
    fn edit_key(&mut self, key: KeyEvent, cx: &mut Cx) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let page = self.view.height.max(2) as isize - 1;
        let cursor = self.tabs[self.open].buf.cursor;
        let (row, _) = self.layout.place(cursor);
        let buf = &mut self.tabs[self.open].buf;
        let mut edited = false;
        let mut sideways = true;
        match key.code {
            KeyCode::Esc if buf.selection().is_some() => buf.anchor = None,
            KeyCode::Esc => return self.stop_editing(),
            KeyCode::F(2) => return self.start_rename(),
            KeyCode::Char('t') if ctrl => return self.new_tab(),
            KeyCode::Char('s') if ctrl => return self.save_all(),
            KeyCode::PageUp if ctrl => return self.step_tab(-1),
            KeyCode::PageDown if ctrl => return self.step_tab(1),
            KeyCode::Char(c @ '1'..='9') if alt => return self.switch(c as usize - '1' as usize),
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
                let d = match key.code {
                    KeyCode::Up => -1,
                    KeyCode::Down => 1,
                    KeyCode::PageUp => -page,
                    _ => page,
                };
                self.vertical(d, shift);
                sideways = false;
            }
            KeyCode::Left if ctrl => buf.word_left(shift),
            KeyCode::Right if ctrl => buf.word_right(shift),
            KeyCode::Left => buf.left(shift),
            KeyCode::Right => buf.right(shift),
            KeyCode::Home if ctrl => buf.top(shift),
            KeyCode::End if ctrl => buf.bottom(shift),
            KeyCode::Home => buf.go(self.layout.pos_at(row, 0), shift),
            KeyCode::End => buf.go(self.layout.pos_at(row, u16::MAX), shift),
            KeyCode::Char('a') if ctrl => buf.select_all(),
            KeyCode::Char('z' | 'Z') if ctrl && shift => edited = buf.redo(),
            KeyCode::Char('y') if ctrl => edited = buf.redo(),
            KeyCode::Char('z') if ctrl => edited = buf.undo(),
            KeyCode::Char('x') if ctrl => {
                if let Some(text) = buf.cut() {
                    cx.escape(&to_clipboard(&text));
                    edited = true;
                }
            }
            // Ctrl+Backspace, which many terminals send as Ctrl+H.
            KeyCode::Backspace if ctrl || alt => {
                buf.backspace_word();
                edited = true;
            }
            KeyCode::Char('h') if ctrl => {
                buf.backspace_word();
                edited = true;
            }
            KeyCode::Backspace => {
                buf.backspace();
                edited = true;
            }
            KeyCode::Delete => {
                buf.delete();
                edited = true;
            }
            KeyCode::Enter => {
                buf.newline();
                edited = true;
            }
            KeyCode::Tab => {
                buf.indent();
                edited = true;
            }
            KeyCode::BackTab => {
                buf.outdent();
                edited = true;
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                buf.insert(c);
                edited = true;
            }
            _ => return,
        }
        if sideways {
            self.want_x = None;
        }
        self.reveal = true;
        self.copied = false;
        if edited {
            self.touch();
        }
    }

    /// A key while the note is only shown.
    fn view_key(&mut self, key: KeyEvent) {
        let page = self.view.height.max(2) as isize - 1;
        match key.code {
            KeyCode::Enter | KeyCode::Char('e' | 'i') => self.start_editing(),
            KeyCode::Char('n' | '+') => self.new_tab(),
            KeyCode::Char('r') | KeyCode::F(2) => self.start_rename(),
            KeyCode::Char('x') => self.close_tab(),
            KeyCode::Char('u') => self.reopen(),
            KeyCode::Left | KeyCode::Char('h' | '[') => self.step_tab(-1),
            KeyCode::Right | KeyCode::Char('l' | ']') => self.step_tab(1),
            KeyCode::Char(c @ '1'..='9') => self.switch(c as usize - '1' as usize),
            KeyCode::Down | KeyCode::Char('j') => self.scroll_by(1),
            KeyCode::Up | KeyCode::Char('k') => self.scroll_by(-1),
            KeyCode::PageDown | KeyCode::Char(' ') => self.scroll_by(page),
            KeyCode::PageUp => self.scroll_by(-page),
            KeyCode::Home | KeyCode::Char('g') => self.scroll_by(isize::MIN),
            KeyCode::End | KeyCode::Char('G') => self.scroll_by(isize::MAX),
            _ => {}
        }
    }

    /// The tabs in the top edge, as many as fit round the open one, then `+`.
    fn draw_tabs(&mut self, buf: &mut Screen, area: Rect, d: &mut Draw<'_, Action>) {
        let s = d.styles;
        let y = area.y;
        // Past the corner; `≡` and the right corner keep four cells each, `─┐+┌` four more.
        let hints = if self.config.hints { 4 } else { 0 };
        let room = area.width.saturating_sub(14 + hints);
        self.hint_button = None;
        if area.width < 20 {
            return;
        }
        let field = self
            .renaming
            .as_ref()
            .map(|f| (f.width() as u16 + 1).clamp(8, 24));
        let open = self.open;
        let titles: Vec<u16> = self.tabs.iter().map(|t| t.title.width() as u16).collect();
        // A tab's width between `┐` and `┌`: the title, and ` ✕` on the open one.
        let inner = |i: usize, cap: u16| match field {
            Some(w) if i == open => w.min(room.saturating_sub(3)).max(1),
            _ => titles[i].min(cap) + if i == open { 2 } else { 0 },
        };
        let n = self.tabs.len();
        let total = |cap: u16| (0..n).map(|i| inner(i, cap) + 3).sum::<u16>();
        let cap = (TITLE_CAP_MIN..=TITLE_CAP)
            .rev()
            .find(|c| total(*c) <= room);
        let (cap, first, last) = match cap {
            Some(cap) => (cap, 0, n),
            None => {
                // They don't all fit: a run of them with the open one in it, between `‹`
                // and `›`.
                let cap = TITLE_CAP_MIN * 2;
                let room = room.saturating_sub(8);
                let fit = |first: usize| {
                    let mut used = 0;
                    (first..n)
                        .take_while(|i| {
                            used += inner(*i, cap) + 3;
                            *i == first || used <= room
                        })
                        .count()
                        + first
                };
                let mut first = self.first_tab.min(open);
                while fit(first) <= open {
                    first += 1;
                }
                (cap, first, fit(first))
            }
        };
        self.first_tab = first;
        let mut x = area.x + 1;
        let end = area.right().saturating_sub(5 + hints);
        let part = |buf: &mut Screen, x: &mut u16, w: u16| -> Option<Rect> {
            if *x + w + 3 > end {
                return None;
            }
            buf.set_string(*x, y, "─┐", s.border);
            buf.set_string(*x + 2 + w, y, "┌", s.border);
            let at = Rect::new(*x + 2, y, w, 1);
            *x += w + 3;
            Some(at)
        };
        if first > 0
            && let Some(at) = part(buf, &mut x, 1)
        {
            buf.set_string(at.x, y, "‹", s.soft);
            d.hit(at, Action::Tab(first - 1));
        }
        for i in first..last {
            let Some(at) = part(buf, &mut x, inner(i, cap)) else {
                break;
            };
            d.hit(at, Action::Tab(i));
            let title = &self.tabs[i].title;
            match &self.renaming {
                Some(f) if i == open => f.draw(buf, at, s.text, None),
                _ if i == open => {
                    let text = cut(title, usize::from(at.width - 2));
                    buf.set_string(at.x, y, &text, s.text);
                    let close = Rect::new(at.right() - 1, y, 1, 1);
                    buf.set_string(close.x - 1, y, " ", s.text);
                    buf.set_string(close.x, y, CLOSE, s.soft);
                    d.hit(close, Action::Close);
                }
                _ => {
                    buf.set_string(at.x, y, cut(title, usize::from(at.width)), s.soft);
                }
            }
        }
        if last < n
            && let Some(at) = part(buf, &mut x, 1)
        {
            buf.set_string(at.x, y, "›", s.soft);
            d.hit(at, Action::Tab(last));
        }
        if let Some(at) = part(buf, &mut x, 1) {
            buf.set_string(at.x, y, "+", s.value);
            d.hit(at, Action::New);
        }
        if self.config.hints {
            // `┐?┌` by the right corner.
            let at = Rect::new(area.right() - 5, y, 1, 1);
            buf.set_string(at.x - 1, y, "┐", s.border);
            let style = if self.hinting.is_some() {
                s.text
            } else {
                s.soft
            };
            buf.set_string(at.x, y, HINTS, style);
            buf.set_string(at.x + 1, y, "┌", s.border);
            let button = Rect::new(at.x - 1, y, 3, 1);
            d.hit(button, Action::Hints);
            self.hint_button = Some(button);
        }
    }

    /// The sheet of Markdown hints, over the note under `?`: each line as it is typed and,
    /// beside it, as it is shown. Cut to what fits.
    fn draw_sheet(&self, buf: &mut Screen, area: Rect, d: &Draw<'_, Action>) {
        let s = d.styles;
        let (typed, shown) = SHEET_COLS;
        let want = Rect::new(
            area.right().saturating_sub(typed + shown + 6),
            area.y + 1,
            typed + shown + 5,
            SHEET.len() as u16 + 2,
        );
        let at = want.intersection(area.inner(Margin::new(1, 1)));
        if at.width < 8 || at.height < 3 {
            return;
        }
        // Over the note: its cells are emptied first, so nothing shows through the box.
        ratatui::widgets::Widget::render(ratatui::widgets::Clear, at, buf);
        ratatui::widgets::Widget::render(s.frame(), at, buf);
        edge_title(buf, at.x, at.y, SHEET_TITLE, at.width.saturating_sub(2), s);
        let inside = at.inner(Margin::new(2, 1));
        let mut state = crate::markdown::State::default();
        for (y, text) in (inside.y..inside.bottom()).zip(SHEET) {
            buf.set_stringn(inside.x, y, text, usize::from(inside.width), s.soft);
            let x = inside.x + typed;
            let room = inside.right().saturating_sub(x);
            // The same text through the note's own Markdown, marks concealed.
            let line = crate::markdown::line(text, &mut state, true);
            if line.rule {
                buf.set_string(x, y, "─".repeat(usize::from(room.min(shown))), s.dim);
            }
            for (x, cell) in (x..inside.right()).zip(&line.cells) {
                let style = styled(cell.look, s, d.colors);
                buf.set_string(x, y, cell.ch.encode_utf8(&mut [0; 4]), style);
            }
        }
    }

    fn draw_text(&mut self, buf: &mut Screen, view: Rect, d: &mut Draw<'_, Action>) {
        let s = d.styles;
        let editing = self.editing;
        let cursor_shown = editing && self.focused() && self.renaming.is_none();
        let tab = &mut self.tabs[self.open];
        let marks_on = editing.then_some(tab.buf.cursor.line);
        self.layout = Layout::new(tab.buf.lines(), self.config.markdown, marks_on, view.width);
        let layout = &self.layout;
        let rows = usize::from(view.height);
        let (cursor_row, cursor_x) = layout.place(tab.buf.cursor);
        if self.reveal {
            self.reveal = false;
            tab.scroll = tab
                .scroll
                .clamp((cursor_row + 1).saturating_sub(rows), cursor_row);
        }
        tab.scroll = tab.scroll.min(layout.rows.len().saturating_sub(rows));
        if tab.buf.is_empty() && !editing {
            let hint = "Enter or a click to write";
            buf.set_stringn(view.x, view.y, hint, usize::from(view.width), s.dim);
            return;
        }
        let selection = tab.buf.selection();
        // The break's space may hang in the column kept clear beside the frame.
        let end = view.right() + 1;
        for (y, row) in (view.y..view.bottom()).zip(layout.rows.iter().skip(tab.scroll)) {
            let line = &layout.lines[row.line];
            if line.rule {
                let rule = "─".repeat(usize::from(view.width));
                buf.set_string(view.x, y, rule, s.dim);
                continue;
            }
            let mut x = view.x + row.indent;
            for cell in &line.cells[row.cells.clone()] {
                let w = width(cell.ch) as u16;
                if x + w > end {
                    break;
                }
                let at = Pos::new(row.line, cell.src);
                let mut style = styled(cell.look, s, d.colors);
                if selection.is_some_and(|(a, b)| a <= at && at < b) {
                    style = style.add_modifier(Modifier::REVERSED);
                }
                match cell.ch {
                    '\t' => buf.set_string(x, y, "    ", style),
                    ch if w > 0 => buf.set_string(x, y, ch.encode_utf8(&mut [0; 4]), style),
                    _ => {}
                }
                x += w;
            }
        }
        let shown = cursor_row.checked_sub(tab.scroll).filter(|r| *r < rows);
        if let Some(r) = shown.filter(|_| cursor_shown && selection.is_none()) {
            let at = (view.x + cursor_x.min(view.width), view.y + r as u16);
            if let Some(cell) = buf.cell_mut(at) {
                cell.modifier.insert(Modifier::REVERSED);
            }
        }
    }

    fn draw_bottom(&self, buf: &mut Screen, area: Rect, d: &Draw<'_, Action>) {
        let s = d.styles;
        let region = Rect::new(area.x + 1, area.bottom() - 1, area.width - 2, 1);
        let tab = &self.tabs[self.open];
        let parts = match &self.note {
            Some(note) => {
                let alarm = Style::new().fg(color::color(d.colors.alarm));
                vec![(
                    cut(note, usize::from(region.width.saturating_sub(4))),
                    alarm,
                )]
            }
            None if self.config.words => {
                let n = tab.buf.words();
                let words = format!("{n} word{}", if n == 1 { "" } else { "s" });
                let unsaved = Style::new().fg(color::color(d.colors.accent));
                let mut parts = vec![(words, s.soft)];
                if tab.dirty {
                    parts.insert(0, ("● ".to_string(), unsaved));
                }
                parts
            }
            None => return,
        };
        edge_parts(buf, region, region.y, &parts, s);
    }
}

/// How a cell of Markdown is drawn.
fn styled(look: Look, s: &Styles, colors: &Resolved) -> Style {
    let accent = Style::new().fg(color::color(colors.accent));
    if look.mark {
        return s.dim;
    }
    if look.bullet {
        return if look.done { s.dim } else { accent };
    }
    let mut style = match look.heading {
        0 => s.plain,
        1 => accent.add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        2 => accent.add_modifier(Modifier::BOLD),
        _ => s.text,
    };
    if look.quote {
        style = s.soft.add_modifier(Modifier::ITALIC);
    }
    if look.done {
        style = s.dim.add_modifier(Modifier::CROSSED_OUT);
    }
    if look.code {
        style = s.border;
    }
    if look.link {
        style = accent.add_modifier(Modifier::UNDERLINED);
    }
    if look.bold {
        style = style.add_modifier(Modifier::BOLD);
    }
    if look.italic {
        style = style.add_modifier(Modifier::ITALIC);
    }
    if look.strike {
        style = style.add_modifier(Modifier::CROSSED_OUT);
    }
    style
}

impl Widget for Blad {
    type Msg = ();
    type Action = Action;
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: Some("Headings"),
        alarm: None,
        gradient: None,
    };

    rammi::config_plumbing!();

    fn resize(&self) -> Option<Resize> {
        Some(self.config.resize())
    }

    fn sample(&mut self) {
        self.store.memory = true;
        self.tabs = [
            (
                "ideas",
                "# Panel ideas\n\n- a **notes** panel, with tabs\n- [x] pick a name\n\
                 - [ ] write the README\n- [ ] take the screenshots\n\n\
                 > Keep it *simple*: a few notes, always at hand.\n\n\
                 Markdown is `styled` as you type; see [the guide](https://commonmark.org/help/).\n",
            ),
            (
                "shopping",
                "## This week\n\n- [ ] coffee filters\n- [ ] oat milk\n- [x] lemons\n",
            ),
            (
                "work",
                "## Stand-up\n\n1. review the pipeline notes\n2. book the room\n\n---\n\n\
                 ```\nrammi notes --panel\n```\n",
            ),
        ]
        .into_iter()
        .map(|(title, text)| Tab::new(title.into(), text, None))
        .collect();
        self.open = 0;
        self.note = None;
    }

    fn handle(&mut self, _: (), _: &mut Cx) {}

    fn closing(&mut self, cx: &mut Cx) -> bool {
        // Ctrl+C is the shell's to close with: with text selected it copies first.
        let selected = self.tabs[self.open].buf.selected_text();
        if let Some(text) = selected.filter(|_| self.editing && !self.copied) {
            cx.escape(&to_clipboard(&text));
            self.copied = true;
            return false;
        }
        self.end_rename();
        self.save_all();
        self.save_order();
        true
    }

    fn draw(&mut self, buf: &mut Screen, area: Rect, d: &mut Draw<'_, Action>) {
        self.in_panel = d.cx.panel.is_some();
        let s = d.styles;
        ratatui::widgets::Widget::render(s.frame(), area, buf);
        self.draw_tabs(buf, area, d);
        let view = area.inner(Margin::new(2, 1));
        self.view = view;
        if view.is_empty() {
            return;
        }
        self.draw_text(buf, view, d);
        self.draw_bottom(buf, area, d);
        if self.hinting.is_some() && self.config.hints {
            self.draw_sheet(buf, area, d);
        }
    }

    fn drawn(&mut self, main: bool, cx: &mut Cx) {
        // The settings' text rows give the keyboard back when they close.
        if main && !self.keyboard {
            cx.keyboard(true);
        }
        self.keyboard = main;
    }

    fn act(&mut self, action: Action, _: Click, _: &mut Cx) {
        self.note = None;
        match action {
            Action::Tab(i) if i == self.open => {
                let now = Instant::now();
                let double = (self.last_tab_click)
                    .is_some_and(|(at, t)| t == i && now.duration_since(at) < DOUBLE_CLICK);
                self.last_tab_click = (!double).then_some((now, i));
                if double && self.renaming.is_none() {
                    self.start_rename();
                }
            }
            Action::Tab(i) => {
                self.last_tab_click = Some((Instant::now(), i));
                self.switch(i);
            }
            Action::Close => self.close_tab(),
            Action::New => self.new_tab(),
            Action::Hints => {
                self.hinting = match self.hinting {
                    Some(_) => None,
                    None => Some(Instant::now() + HINTS_FOR),
                }
            }
        }
    }

    fn typing(&self) -> bool {
        self.editing || self.renaming.is_some()
    }

    fn paste(&mut self, text: &str, _: &mut Cx) {
        if let Some(f) = &mut self.renaming {
            f.paste(text);
        } else if self.editing {
            self.tab().buf.insert_text(text);
            self.reveal = true;
            self.touch();
        }
    }

    fn focus(&mut self, on: bool) {
        self.focused = Some(on);
        if let Some(f) = &mut self.renaming {
            f.focused = on;
        }
        if on {
            return;
        }
        self.hinting = None;
        // On the desktop the note goes back to being shown; in a terminal the cursor
        // waits for the window to come back.
        if self.in_panel {
            self.end_rename();
            self.stop_editing();
        } else {
            self.save_all();
        }
    }

    fn key(&mut self, key: KeyEvent, cx: &mut Cx) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        self.note = None;
        self.hinting = None;
        if let Some(f) = &mut self.renaming {
            match f.key(key) {
                textfield::Key::Submit => {
                    self.end_rename();
                    // A new note: straight on to writing it.
                    if self.tabs[self.open].buf.is_empty() {
                        self.start_editing();
                    }
                }
                textfield::Key::Cancel => self.renaming = None,
                textfield::Key::Edited | textfield::Key::Ignored => {}
            }
        } else if self.editing {
            self.edit_key(key, cx);
        } else {
            self.view_key(key);
        }
    }

    fn mouse(&mut self, m: &MouseEvent, px: (i64, i64), cx: &mut Cx) -> bool {
        let cell = cx.grid.cell(px);
        // The text, and the column either side of it inside the frame.
        let v = self.view;
        let text = Rect::new(v.x.saturating_sub(1), v.y, v.width + 2, v.height);
        if m.kind == MouseEventKind::Moved {
            // The hints show while the pointer is on `?`; a redraw only when that changes.
            let was = self.hinting.is_some();
            let on = self.hint_button.is_some_and(|b| b.contains(cell));
            self.hinting = on.then(|| Instant::now() + HINTS_FOR);
            return on != was;
        }
        match m.kind {
            MouseEventKind::ScrollDown => self.scroll_by(3),
            MouseEventKind::ScrollUp => self.scroll_by(-3),
            MouseEventKind::Down(MouseButton::Left) if text.contains(cell) => {
                self.press(cell, m.modifiers.contains(KeyModifiers::SHIFT), cx);
            }
            MouseEventKind::Drag(MouseButton::Left) if self.selecting => {
                let y = cell.y.clamp(v.y, v.bottom().saturating_sub(1));
                let row = self.tabs[self.open].scroll + usize::from(y - v.y);
                let pos = self.layout.pos_at(row, cell.x.saturating_sub(v.x));
                self.tab().buf.go(pos, true);
                self.copied = false;
            }
            MouseEventKind::Up(MouseButton::Left) if self.selecting => self.selecting = false,
            _ => return false,
        }
        true
    }

    fn wake(&self) -> Option<Instant> {
        let next = [self.save_at, self.hinting, Some(self.check_at)];
        next.into_iter().flatten().min()
    }

    fn tick(&mut self, _: &mut Cx) {
        let now = Instant::now();
        if self.save_at.is_some_and(|t| now >= t) {
            self.save_all();
            self.save_order();
        }
        if now >= self.check_at {
            self.check();
        }
        if self.hinting.is_some_and(|t| now >= t) {
            self.hinting = None;
        }
    }

    fn settings(&self, _panel: bool) -> Vec<Setting> {
        vec![
            Setting::Folder,
            Setting::Markdown,
            Setting::Words,
            Setting::Hints,
        ]
    }

    fn row(&self, s: Setting) -> Row {
        let c = &self.config;
        let on = |b: bool| Kind::Value(if b { "on" } else { "off" }.into());
        let (label, kind) = match s {
            Setting::Hints => ("Hints button", on(c.hints)),
            Setting::Folder => ("Folder", Kind::Text(self.text(s))),
            Setting::Markdown => ("Markdown", Kind::Value(c.markdown.label().into())),
            Setting::Words => (
                "Word count",
                Kind::Value(if c.words { "on" } else { "off" }.into()),
            ),
        };
        Row {
            label: label.into(),
            indent: false,
            child: false,
            kind,
        }
    }

    fn change(&mut self, s: Setting, dir: i8, _: &mut Cx) {
        match s {
            Setting::Markdown => self.config.markdown = self.config.markdown.step(dir),
            Setting::Words => self.config.words = !self.config.words,
            Setting::Hints => {
                self.config.hints = !self.config.hints;
                self.hinting = None;
            }
            Setting::Folder => {}
        }
    }

    fn text(&self, s: Setting) -> String {
        match s {
            Setting::Folder => self.config.folder.clone(),
            _ => String::new(),
        }
    }

    /// Another folder: what is open is saved where it is, then that folder's notes are
    /// the tabs.
    fn set_text(&mut self, s: Setting, text: &str, _: &mut Cx) {
        let text = text.trim();
        if s != Setting::Folder || text.is_empty() || text == self.config.folder {
            return;
        }
        self.end_rename();
        self.save_all();
        self.save_order();
        self.config.folder = text.to_string();
        if !self.store.memory {
            self.store = Store::new(self.config.folder());
            self.closed.clear();
            self.load();
        }
    }
}

impl Drop for Blad {
    /// However it ends (a restart asked for from outside, say), nothing typed is lost.
    fn drop(&mut self) {
        self.save_all();
    }
}

#[cfg(test)]
mod tests {
    use rammi::host::Host;
    use rammi::panel::Place;
    use rammi::shell::{Msg, Shell};
    use ratatui::crossterm::event::Event;

    use super::*;
    use crate::config::Markdown;
    use crate::store::tests::scratch;

    /// A panel on a scratch folder holding `notes`, in a terminal 48 x 12.
    fn shell(name: &str, notes: &[(&str, &str)]) -> Shell<Blad> {
        let folder = scratch(name);
        let store = Store::new(folder.clone());
        for (title, text) in notes {
            store.write(title, text).unwrap();
        }
        let config = Config {
            folder: folder.to_str().unwrap().into(),
            ..Config::default()
        };
        Shell::for_test(Blad::new(config), Host::plain(), 48, 12, None)
    }

    fn done(sh: Shell<Blad>) {
        let folder = sh.w.store.folder.clone();
        drop(sh);
        let _ = std::fs::remove_dir_all(folder);
    }

    fn press(sh: &mut Shell<Blad>, code: KeyCode, modifiers: KeyModifiers) {
        sh.handle(Msg::Input(Event::Key(KeyEvent::new(code, modifiers))));
    }

    fn key(sh: &mut Shell<Blad>, code: KeyCode) {
        press(sh, code, KeyModifiers::NONE);
    }

    fn typed(sh: &mut Shell<Blad>, text: &str) {
        for c in text.chars() {
            match c {
                '\n' => key(sh, KeyCode::Enter),
                c => key(sh, KeyCode::Char(c)),
            }
        }
    }

    fn mouse(sh: &mut Shell<Blad>, kind: MouseEventKind, column: u16, row: u16) {
        sh.handle(Msg::Input(Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })));
    }

    fn click(sh: &mut Shell<Blad>, column: u16, row: u16) {
        mouse(sh, MouseEventKind::Down(MouseButton::Left), column, row);
        mouse(sh, MouseEventKind::Up(MouseButton::Left), column, row);
    }

    fn file(sh: &Shell<Blad>, title: &str) -> String {
        std::fs::read_to_string(sh.w.store.path(title)).unwrap_or_default()
    }

    /// Where `what` is on the screen: column and row.
    fn find(sh: &mut Shell<Blad>, what: &str) -> (u16, u16) {
        let screen = sh.text();
        let (row, line) = (screen.lines().enumerate())
            .find(|(_, l)| l.contains(what))
            .unwrap_or_else(|| panic!("no {what} in\n{screen}"));
        let column = line[..line.find(what).unwrap()].chars().count();
        (column as u16, row as u16)
    }

    #[test]
    fn draws_the_tabs_and_the_open_note_as_markdown() {
        let mut sh = shell(
            "draws",
            &[
                (
                    "ideas",
                    "# Panel ideas\n\n- a **notes** panel\n- [x] name\n- [ ] ship\n",
                ),
                ("work", "## Stand-up\n"),
            ],
        );
        let screen = sh.text();
        let top = screen.lines().next().unwrap();
        assert!(top.starts_with("╭─┐ideas ✕┌─┐work┌─┐+┌──"), "{screen}");
        assert!(screen.contains("│ Panel ideas "), "{screen}");
        assert!(screen.contains("│ • a notes panel "), "{screen}");
        assert!(
            screen.contains("│ ☑ name ") && screen.contains("│ ☐ ship "),
            "{screen}"
        );
        assert!(screen.contains("┘7 words└"), "{screen}");
        assert!(!screen.contains('#') && !screen.contains("**"), "{screen}");
        sh.w.config.markdown = Markdown::Marks;
        assert!(sh.text().contains("│ - a **notes** panel "));
        sh.w.config.markdown = Markdown::Plain;
        sh.w.config.words = false;
        let screen = sh.text();
        assert!(
            screen.contains("│ # Panel ideas ") && !screen.contains("words"),
            "{screen}"
        );
        done(sh);
    }

    #[test]
    fn typing_is_saved_to_the_notes_file() {
        let mut sh = shell("typing", &[]);
        assert!(sh.text().contains("Enter or a click to write"));
        assert!(
            !sh.w.store.folder.exists(),
            "nothing on disk for an empty first note"
        );
        typed(&mut sh, "\n# Title\n- one\ntwo");
        assert!(sh.w.editing && sh.w.typing());
        let screen = sh.text();
        assert!(
            screen.contains("│ Title ") && screen.contains("│ - two"),
            "{screen}"
        );
        assert!(
            screen.contains("┘● 3 words└"),
            "unsaved until the pause\n{screen}"
        );
        sh.w.save_all();
        assert_eq!(file(&sh, "notes"), "# Title\n- one\n- two\n");
        assert!(sh.text().contains("┘3 words└"));
        press(&mut sh, KeyCode::Char('z'), KeyModifiers::CONTROL);
        press(&mut sh, KeyCode::Char('z'), KeyModifiers::CONTROL);
        key(&mut sh, KeyCode::Esc);
        assert!(!sh.w.editing, "Esc ends editing");
        assert_eq!(file(&sh, "notes"), "# Title\n- one\n", "and saves");
        typed(&mut sh, "q");
        assert!(sh.quit, "q closes again once the text is let go");
        done(sh);
    }

    #[test]
    fn up_and_down_follow_the_wrapped_rows() {
        let mut sh = shell(
            "rows",
            &[(
                "a",
                "one two three four five six seven eight nine ten eleven\nend\n",
            )],
        );
        key(&mut sh, KeyCode::Enter);
        sh.text();
        key(&mut sh, KeyCode::End);
        assert_eq!(
            sh.w.tabs[0].buf.cursor,
            Pos::new(0, 44),
            "the row's end, not the line's"
        );
        key(&mut sh, KeyCode::Down);
        sh.text();
        assert_eq!(sh.w.tabs[0].buf.cursor, Pos::new(0, 55));
        key(&mut sh, KeyCode::Down);
        assert_eq!(sh.w.tabs[0].buf.cursor, Pos::new(1, 3));
        sh.text();
        key(&mut sh, KeyCode::Up);
        key(&mut sh, KeyCode::Home);
        assert_eq!(sh.w.tabs[0].buf.cursor, Pos::new(0, 45));
        press(&mut sh, KeyCode::End, KeyModifiers::SHIFT);
        typed(&mut sh, "X");
        sh.w.save_all();
        assert!(
            file(&sh, "a").ends_with("nine X\nend\n"),
            "{}",
            file(&sh, "a")
        );
        done(sh);
    }

    #[test]
    fn tabs_are_added_renamed_switched_closed_and_reopened() {
        let mut sh = shell("tabs", &[("first", "one\n")]);
        sh.text();
        key(&mut sh, KeyCode::Char('n'));
        assert!(sh.w.typing(), "the new tab's title is being typed");
        press(&mut sh, KeyCode::Char('u'), KeyModifiers::CONTROL);
        typed(&mut sh, "shopping\n- milk");
        sh.w.save_all();
        assert_eq!(file(&sh, "shopping"), "- milk\n");
        assert!(
            sh.text().starts_with("╭─┐first┌─┐shopping ✕┌─┐+┌"),
            "{}",
            sh.text()
        );
        key(&mut sh, KeyCode::Esc);
        key(&mut sh, KeyCode::Char('['));
        assert_eq!(sh.w.open, 0);
        // A name that is taken is refused, and said so.
        key(&mut sh, KeyCode::Char('r'));
        press(&mut sh, KeyCode::Char('u'), KeyModifiers::CONTROL);
        typed(&mut sh, "Shopping\n");
        assert_eq!(sh.w.tabs[0].title, "first");
        assert!(
            sh.text()
                .contains("there is a note called Shopping already")
        );
        key(&mut sh, KeyCode::Char('r'));
        typed(&mut sh, " note\n");
        assert_eq!(sh.w.store.titles(), ["first note", "shopping"]);
        assert_eq!(file(&sh, "first note"), "one\n");
        // Closed: out of the tabs, kept in closed/, and back with `u`.
        key(&mut sh, KeyCode::Char('x'));
        assert_eq!(sh.w.store.titles(), ["shopping"]);
        assert!(sh.w.store.folder.join("closed/first note.md").exists());
        key(&mut sh, KeyCode::Char('u'));
        assert_eq!(sh.w.store.titles(), ["shopping", "first note"]);
        assert_eq!((sh.w.open, sh.w.tabs[1].buf.text().as_str()), (1, "one\n"));
        // The order and the open tab come back in a new panel.
        let config = sh.w.config.clone();
        let again = Blad::new(config);
        assert_eq!(again.titles(), ["shopping", "first note"]);
        assert_eq!(again.open, 1);
        done(sh);
    }

    #[test]
    fn clicks_open_tabs_tick_tasks_and_place_the_cursor() {
        let mut sh = shell(
            "clicks",
            &[("a", "# Head\n- [ ] call **her** today\n"), ("b", "two\n")],
        );
        let (x, y) = find(&mut sh, "☐");
        click(&mut sh, x, y);
        sh.w.save_all();
        assert_eq!(file(&sh, "a"), "# Head\n- [x] call **her** today\n");
        assert!(!sh.w.editing, "ticking a box is not editing");
        let (x, y) = find(&mut sh, "her");
        click(&mut sh, x + 1, y);
        assert!(sh.w.editing);
        assert_eq!(
            sh.w.tabs[0].buf.cursor,
            Pos::new(1, 14),
            "past the concealed marks"
        );
        assert!(
            sh.text().contains("- [x] call **her** today"),
            "the edited line shows them"
        );
        // A drag selects; typing replaces what is selected.
        let (x, y) = find(&mut sh, "today");
        mouse(&mut sh, MouseEventKind::Down(MouseButton::Left), x, y);
        mouse(&mut sh, MouseEventKind::Drag(MouseButton::Left), x + 5, y);
        mouse(&mut sh, MouseEventKind::Up(MouseButton::Left), x + 5, y);
        assert_eq!(sh.w.tabs[0].buf.selected_text().as_deref(), Some("today"));
        typed(&mut sh, "now");
        let (x, y) = find(&mut sh, "┐b┌");
        click(&mut sh, x + 1, y);
        assert_eq!(sh.w.open, 1);
        let (x, y) = find(&mut sh, "+");
        click(&mut sh, x, y);
        assert_eq!((sh.w.tabs.len(), sh.w.open), (3, 2));
        key(&mut sh, KeyCode::Esc);
        let (x, y) = find(&mut sh, "✕");
        click(&mut sh, x, y);
        assert_eq!(sh.w.titles(), ["a", "b"]);
        sh.w.save_all();
        assert_eq!(file(&sh, "a"), "# Head\n- [x] call **her** now\n");
        done(sh);
    }

    #[test]
    fn ctrl_c_copies_a_selection_before_it_closes() {
        let mut sh = shell("copy", &[("a", "copy me\n")]);
        key(&mut sh, KeyCode::Enter);
        press(&mut sh, KeyCode::Char('a'), KeyModifiers::CONTROL);
        press(&mut sh, KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(!sh.quit);
        assert_eq!(sh.cx.take_escapes(), "\x1b]52;c;Y29weSBtZQ==\x1b\\");
        press(&mut sh, KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(sh.quit, "the second one closes");
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"abc"), "YWJj");
        done(sh);
    }

    #[test]
    fn changes_made_elsewhere_come_in() {
        let mut sh = shell("outside", &[("a", "old\n"), ("b", "stays\n")]);
        let store = sh.w.store.clone();
        store.write("a", "new text\n").unwrap();
        store.write("c", "added\n").unwrap();
        std::fs::remove_file(store.path("b")).unwrap();
        sh.w.check();
        assert_eq!(sh.w.titles(), ["a", "c"]);
        assert!(sh.text().contains("│ new text "));
        // Unsaved changes here win over a change there.
        typed(&mut sh, "\nmine ");
        store.write("a", "theirs\n").unwrap();
        sh.w.check();
        sh.w.save_all();
        assert_eq!(file(&sh, "a"), "mine new text\n");
        done(sh);
    }

    #[test]
    fn a_desktop_panel_edits_only_while_it_has_the_keyboard() {
        let folder = scratch("focus");
        let config = Config {
            folder: folder.to_str().unwrap().into(),
            ..Config::default()
        };
        let place = Place {
            x: 0,
            y: 0,
            width: 480,
            height: 264,
        };
        let mut sh = Shell::for_test(Blad::new(config), Host::plain(), 48, 12, Some(place));
        sh.text();
        click(&mut sh, 5, 3);
        sh.handle(Msg::Input(Event::FocusGained));
        typed(&mut sh, "hello");
        sh.handle(Msg::Input(Event::FocusLost));
        assert!(!sh.w.editing);
        assert_eq!(
            file(&sh, "notes"),
            "hello\n",
            "saved as the keyboard leaves"
        );
        done(sh);
    }

    #[test]
    fn sample_notes_touch_no_file() {
        let mut sh = shell("sample", &[("real", "a real note\n")]);
        Widget::sample(&mut sh.w);
        let screen = sh.text();
        assert!(
            screen.starts_with("╭─┐ideas ✕┌─┐shopping┌─┐work┌─┐+┌"),
            "{screen}"
        );
        assert!(!screen.contains("real"), "{screen}");
        typed(&mut sh, "\nmore");
        key(&mut sh, KeyCode::Esc);
        typed(&mut sh, "nx");
        assert_eq!(sh.w.store.titles(), Vec::<String>::new());
        let folder = sh.w.store.folder.clone();
        drop(sh);
        let left: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().collect();
        assert_eq!(left.len(), 1, "only the real note");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn many_tabs_show_a_run_round_the_open_one() {
        let notes: Vec<(String, &str)> = (1..=9)
            .map(|n| (format!("note number {n}"), "x\n"))
            .collect();
        let notes: Vec<(&str, &str)> = notes.iter().map(|(t, x)| (t.as_str(), *x)).collect();
        let mut sh = shell("many", &notes);
        let top = sh.text().lines().next().unwrap().to_string();
        assert!(
            top.starts_with("╭─┐note nu… ✕┌─┐note nu…┌") && top.contains("┐›┌─┐+┌"),
            "{top}"
        );
        for _ in 0..8 {
            key(&mut sh, KeyCode::Char(']'));
            let top = sh.text().lines().next().unwrap().to_string();
            assert!(top.contains('✕') && top.contains("┐+┌"), "{top}");
        }
        let top = sh.text().lines().next().unwrap().to_string();
        assert!(top.contains("┐‹┌") && !top.contains('›'), "{top}");
        done(sh);
    }

    #[test]
    fn the_hints_show_while_the_pointer_is_on_their_button() {
        let mut sh = shell("hints", &[("a", "text\n")]);
        sh.cx.grid.rows = 18;
        assert!(!sh.text().contains('?'), "off unless asked for");
        sh.w.change(Setting::Hints, 1, &mut sh.cx);
        let screen = sh.text();
        assert!(
            screen.lines().next().unwrap().ends_with("┐?┌──╮"),
            "{screen}"
        );
        assert!(!screen.contains("**bold**"));
        let (x, y) = find(&mut sh, "?");
        mouse(&mut sh, MouseEventKind::Moved, x, y);
        let screen = sh.text();
        assert!(screen.contains("╭─┐Markdown hints┌──"), "{screen}");
        for line in [
            "│ # Heading        Heading  ",
            "│ **bold**         bold  ",
            "│ [link](address)  link  ",
            "│ - item           • item  ",
            "│ - [x] done       ☑ done  ",
            "│ > quote          ▌ quote  ",
        ] {
            assert!(screen.contains(line), "{line}\n{screen}");
        }
        assert!(
            screen.contains("│ text "),
            "the note is still there beside it\n{screen}"
        );
        mouse(&mut sh, MouseEventKind::Moved, x, y + 3);
        assert!(
            !sh.text().contains("**bold**"),
            "gone when the pointer leaves"
        );
        // A click shows them where the pointer's moves aren't reported; a key puts them away.
        click(&mut sh, x, y);
        assert!(sh.text().contains("**bold**"));
        key(&mut sh, KeyCode::Down);
        assert!(!sh.text().contains("**bold**"));
        mouse(&mut sh, MouseEventKind::Moved, x, y);
        sh.w.hinting = Some(Instant::now());
        sh.w.tick(&mut sh.cx);
        assert!(sh.w.hinting.is_none(), "and they time out");
        done(sh);
    }

    #[test]
    fn any_size_draws() {
        let mut sh = shell(
            "sizes",
            &[(
                "a",
                "# Title\n\n- [ ] a task that is long enough to wrap\n\n---\n字字字\n",
            )],
        );
        for cols in 1..60 {
            for rows in 1..10 {
                sh.cx.grid.cols = cols;
                sh.cx.grid.rows = rows;
                sh.text();
                sh.w.editing = !sh.w.editing;
                sh.w.config.hints = true;
                sh.w.hinting = Some(Instant::now());
            }
        }
        done(sh);
    }
}

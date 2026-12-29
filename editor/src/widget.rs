//! The editor: one page at a time, chosen by the top row. Theme: the theme being made is
//! the editor's own colors, edited by the shell's Colors group, with a name, the eyedropper,
//! a picture to take colors from, variants made from those colors, Save (into rammi.toml,
//! restyling the running widgets) and Copy. Shared and each widget: `board`.
//!
//!   ╭──────────────────── ⠶⠶⠶⠶ ──────────────────────╮
//!   │Editing      ◀ theme ▶   cpu 42%   61°C  3.4 GHz│
//!   │Colors                   ⣿⣿⣷⣶⣦⣤⣀⣀⣠⣤⣶⣿⣿⣿⣿⣷⣦⣄⣀⣀⣀⣤⣴│
//!   │  Theme      ◀ dusk ▶    mem ■■■■■■■■■■■■■  70% │
//!   │  Border     ██          vol ━━━━━━━●────────── │
//!   ╰────────────────────────────────────────┘dusk└─╯

use std::time::{Duration, Instant};

use rammi::color::{self, FILL, Rgb};
use rammi::colors::{ColorSlot, Names, cycle};
use rammi::frame::edge_label;
use rammi::list::{Kind, Row};
use rammi::palette::{self, Variant};
use rammi::panel::Resize;
use rammi::shell::{Click, Cx, Draw, Tx, Widget};
use ratatui::buffer::Buffer;
use ratatui::layout::{Margin, Rect};

use crate::board::{self, Board};
use crate::config::Config;
use crate::{pick, preview, store};

/// How long a note (saved, copied, a failure) stays in the bottom edge.
const NOTE: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    /// Back to the list of every panel.
    Back,
    HomeWidgets,
    /// Entry `n` of the list: opens that instance's page.
    Open(usize),
    /// Line `n` of the notes under a page's rows.
    About(usize),
    /// Under a Theme row whose swatch was clicked: yes, edit that theme.
    EditTheme,
    /// And no.
    KeepTheme,
    NoneYet,
    HomeAdd,
    /// Which widget Add makes an instance of.
    AddType,
    AddGo,
    HomeAll,
    OpenShared,
    OpenTheme,
    /// A row of the Shared page or a widget's.
    Board(board::Item),
    Sources,
    Theme,
    Name,
    PickFor,
    Pick,
    Image,
    Variant,
    Save,
    Copy,
}

pub enum Msg {
    /// The editor's window or terminal is going away (SIGHUP, SIGTERM).
    Gone,
    Picked(Result<Rgb, String>),
    Picture(Result<Vec<(Rgb, f64)>, String>),
}

#[derive(Clone, Copy)]
pub enum Action {}

pub struct Editor {
    pub config: Config,
    board: Board,
    /// A still editor (`--sample`): its pages can be looked at, nothing can be changed.
    still: bool,
    /// The list of every widget is shown, not a page.
    home: bool,
    /// The page shown: 0 the theme, 1 Shared, then the widgets.
    page: usize,
    /// The widget `Setting::AddType` shows.
    add_type: usize,
    tx: Option<Tx<Msg>>,
    /// The colors variants are made from: a picture's, or the theme's own as they were when
    /// a variant was first asked for.
    source: Vec<(Rgb, f64)>,
    from_picture: bool,
    variant: Option<Variant>,
    pick_for: ColorSlot,
    picking: bool,
    loading: bool,
    note: Option<(String, Instant)>,
    /// A close was held back once for unsaved changes: the next one closes.
    close_warned: bool,
    /// Whether the editor's own kitty window was last told to ask before closing.
    guarded: bool,
    /// How many columns its own window was last sized to; `None` before any.
    wide: Option<u16>,
    /// A swatch of the page's Theme row was clicked: the theme it asks about editing.
    ask_theme: Option<String>,
    /// The page whose theme is being edited on the theme's page: a save under a new name
    /// moves it to that theme.
    theme_for: Option<board::Page>,
}

impl Editor {
    pub fn new(config: Config, board: Board) -> Editor {
        Editor {
            config,
            board,
            still: false,
            home: true,
            page: 0,
            add_type: 0,
            tx: None,
            source: Vec::new(),
            from_picture: false,
            variant: None,
            pick_for: ColorSlot::Accent,
            picking: false,
            loading: false,
            note: None,
            close_warned: false,
            guarded: false,
            wide: None,
            ask_theme: None,
            theme_for: None,
        }
    }

    /// The page as `board` knows it; `None` on the theme's and on the list.
    fn board_page(&self) -> Option<board::Page> {
        match self.page {
            _ if self.home => None,
            0 => None,
            1 => Some(board::Page::Shared),
            n => Some(board::Page::Widget(n - 2)),
        }
    }

    fn page_name(&self) -> String {
        match self.page {
            _ if self.home => "all panels".into(),
            0 => "theme".into(),
            1 => "shared".into(),
            n => self.board.shown_page(n - 2),
        }
    }

    /// Shows the page called `name`; false if there's none.
    pub fn open(&mut self, name: &str) -> bool {
        if name == "home" {
            self.go_home();
            return true;
        }
        let found = match name {
            "theme" => Some(0),
            "shared" => Some(1),
            _ => self
                .board
                .names()
                .iter()
                .position(|n| *n == name || rammi::names::purpose(n) == name)
                .map(|i| i + 2),
        };
        if let Some(p) = found {
            self.home = false;
            self.page = p;
            self.board.enter(self.board_page());
        }
        found.is_some()
    }

    /// In a still editor only the rows that lead from page to page work; says so for the
    /// others.
    fn held(&mut self, s: Setting) -> bool {
        let leads = matches!(
            s,
            Setting::Back
                | Setting::Open(_)
                | Setting::OpenShared
                | Setting::OpenTheme
                | Setting::AddType
        );
        if self.still && !leads {
            self.note("--sample: nothing is changed");
        }
        self.still && !leads
    }

    fn go_home(&mut self) {
        self.ask_theme = None;
        self.theme_for = None;
        self.home = true;
        self.board.enter(None);
    }

    /// Opens entry `n` of the list on its widget's page.
    fn open_listed(&mut self, n: usize) {
        if let Some(l) = self.board.instances().get(n) {
            self.home = false;
            self.page = l.widget + 2;
            self.board.open(l.widget, l.id);
        }
    }

    /// A new instance of the widget `Setting::AddType` shows, on its page: there it opens
    /// and is dropped in place, or run.
    fn add_listed(&mut self) {
        let i = self.add_type;
        if i >= self.board.names().len() {
            return;
        }
        self.home = false;
        self.page = i + 2;
        self.board.enter(self.board_page());
        self.board.press(board::Page::Widget(i), board::Item::Add);
    }

    /// The lines under the rows of the list or a panel's page: a blank one, what was just
    /// done or that changes wait, then how the list reads or where the panel lives. None on
    /// the pages with mockups, which show them there.
    fn notes(&self) -> Vec<String> {
        let about = match self.board_page() {
            Some(board::Page::Shared) => return Vec::new(),
            Some(page) => self.board.about(page),
            None if self.home => vec![
                "● running  ○ not running".to_string(),
                "Click a name to edit it, ✕ to remove it.".to_string(),
                "Changes show at once; Save keeps them.".to_string(),
            ],
            None => return Vec::new(),
        };
        let mut v = vec![String::new()];
        v.extend(self.status());
        v.extend(about);
        v
    }

    /// The window as wide as the page needs: room for mockups only where there are some.
    fn fit_window(&mut self, cx: &mut Cx) {
        if std::env::var_os(crate::OWN_WINDOW_ENV).is_none() {
            return;
        }
        let (shared, rows) = crate::WINDOW_CELLS;
        let cols = match self.page {
            _ if self.home => crate::NARROW_COLS,
            0 => crate::THEME_COLS,
            1 => shared,
            _ => crate::NARROW_COLS,
        };
        if self.wide != Some(cols) {
            self.wide = Some(cols);
            cx.escape(&rammi::panel::resize_window(cols, rows));
        }
    }

    /// What the editor has to say right now: the last note, else that changes wait.
    fn status(&self) -> Option<String> {
        match &self.note {
            Some((n, until)) if Instant::now() < *until => Some(n.clone()),
            _ if self.board.unsaved() > 0 => {
                Some("● unsaved: live on the panels, kept only by Save".into())
            }
            _ => None,
        }
    }

    /// The editor's own panel takes a shared look change as the widgets do.
    fn follow_look(&mut self, cx: &mut Cx) {
        if std::mem::take(&mut self.board.look_changed) && cx.panel.is_some() {
            let _ = rustix::process::kill_process(
                rustix::process::getpid(),
                rustix::process::Signal::USR2,
            );
        }
    }

    /// In the editor's own window (`--window`): kitty asks before closing it while there
    /// are unsaved changes, and not otherwise.
    fn guard_window(&mut self, cx: &mut Cx) {
        let dirty = self.board.unsaved() > 0;
        if dirty == self.guarded || std::env::var_os(crate::OWN_WINDOW_ENV).is_none() {
            return;
        }
        self.guarded = dirty;
        if !dirty {
            self.close_warned = false;
        }
        let ask = if dirty { -1 } else { 0 };
        cx.escape(&rammi::panel::load_config(
            &[format!("confirm_os_window_close={ask}")],
            false,
        ));
    }

    fn note(&mut self, text: impl Into<String>) {
        self.note = Some((text.into(), Instant::now() + NOTE));
    }

    fn slots(&self) -> Vec<ColorSlot> {
        let mut s = vec![ColorSlot::Border, ColorSlot::Text, ColorSlot::Accent];
        s.extend((0..self.config.colors.gradient.len()).map(ColorSlot::Gradient));
        s
    }

    fn slot_name(&self, slot: ColorSlot) -> String {
        slot.label(&self.config.colors, &Self::NAMES).to_lowercase()
    }

    /// The warnings for the theme as it is, against the panel's background.
    pub fn warnings(&self) -> Vec<String> {
        let r = self.config.colors.resolve();
        palette::check(r.border, r.text, r.accent, &r.gradient, FILL)
            .iter()
            .map(|w| w.text())
            .collect()
    }

    /// The colors from `made`, keeping the gradient's length.
    fn apply(&mut self, made: &palette::Made) {
        let c = &mut self.config.colors;
        c.theme.clear();
        c.border = color::to_hex(made.border);
        c.text = color::to_hex(made.text);
        c.accent = color::to_hex(made.accent);
        c.gradient = made.gradient.iter().map(|&g| color::to_hex(g)).collect();
    }

    fn own_colors(&self) -> Vec<(Rgb, f64)> {
        let r = self.config.colors.resolve();
        let mut v = vec![(r.accent, 0.3), (r.border, 0.25), (r.text, 0.15)];
        let share = 0.3 / r.gradient.len().max(1) as f64;
        v.extend(r.gradient.iter().map(|&g| (g, share)));
        v
    }

    fn make_variant(&mut self, dir: i8) {
        if self.source.is_empty() {
            self.source = self.own_colors();
            self.from_picture = false;
        }
        let next = match self.variant {
            None if dir < 0 => *Variant::ALL.last().expect("variants"),
            None => Variant::ALL[0],
            Some(v) => cycle(&Variant::ALL, v, dir),
        };
        self.variant = Some(next);
        let stops = self.config.colors.gradient.len();
        let made = palette::theme(&self.source, next, stops, FILL);
        self.apply(&made);
    }

    fn save_theme(&mut self) {
        let Some(name) = store::clean_name(&self.config.name) else {
            self.note("name the theme first");
            return;
        };
        // A built-in theme stays as it came, so there is always one to go back to.
        let built_in = rammi::colors::parse_themes(rammi::colors::BUILT_IN_THEMES)
            .is_ok_and(|ts| ts.iter().any(|t| t.name == name));
        if built_in {
            self.note(format!(
                "{name} is built in: give yours a new name, then save"
            ));
            return;
        }
        let mut colors = self.config.colors.clone();
        colors.theme.clear();
        // A theme is kept as soon as it is saved here. While rammi.toml has a draft the
        // widgets read that, so it goes there too.
        let file = self.board.shared_path().to_path_buf();
        let draft = rammi::config::current(&file);
        let saved = store::save_theme(&file, &name, &colors).and_then(|()| {
            if draft == file {
                Ok(())
            } else {
                store::save_theme(&draft, &name, &colors)
            }
        });
        match saved {
            Ok(()) => {
                rammi::colors::reload_themes();
                self.config.colors.theme = name.clone();
                // Edited for a page: that page now uses it.
                if let Some(page) = self.theme_for
                    && let Err(e) = self.board.set_theme(page, &name)
                {
                    self.note(e);
                    return;
                }
                let told = self.board.reload_all();
                let w = if told == 1 { "panel" } else { "panels" };
                self.note(format!("saved {name}, {told} {w} restyled"));
            }
            Err(e) => self.note(e),
        }
    }

    fn copy(&mut self) {
        let name = store::clean_name(&self.config.name).unwrap_or_else(|| "mine".into());
        let block = store::theme_block(&name, &self.config.colors);
        let sent = std::process::Command::new("wl-copy")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                use std::io::Write;
                child
                    .stdin
                    .take()
                    .expect("piped")
                    .write_all(block.as_bytes())?;
                child.wait()
            });
        match sent {
            Ok(st) if st.success() => self.note("copied as rammi.toml text"),
            _ => self.note("couldn't copy: is wl-copy installed?"),
        }
    }

    fn start_pick(&mut self) {
        let Some(tx) = self.tx.clone() else { return };
        self.picking = true;
        std::thread::spawn(move || {
            tx.send(Msg::Picked(pick::screen()));
        });
    }

    fn load_picture(&mut self) {
        let Some(tx) = self.tx.clone() else { return };
        let path = self.config.image.clone();
        if path.trim().is_empty() {
            return;
        }
        self.loading = true;
        std::thread::spawn(move || {
            tx.send(Msg::Picture(pick::picture(&path)));
        });
    }

    fn bottom_text(&self) -> String {
        match &self.note {
            Some((n, until)) if Instant::now() < *until => n.clone(),
            _ if self.board.unsaved() > 0 => format!("● unsaved changes · {}", self.page_name()),
            _ if self.picking => "pick a color on screen…".into(),
            _ if self.loading => "reading the picture…".into(),
            _ if self.home || self.page > 0 => self.page_name(),
            _ => self.config.name.clone(),
        }
    }
}

impl Widget for Editor {
    type Msg = Msg;
    type Action = Action;
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: Some("Accent"),
        alarm: Some("Alarm"),
        gradient: Some("Gradient"),
    };
    const EDITOR: bool = true;

    rammi::config_plumbing!();

    fn resize(&self) -> Option<Resize> {
        Some(self.config.resize())
    }

    fn columns(&self) -> u16 {
        // The theme's page: its three groups side by side, the mockups under them.
        if !self.home && self.page == 0 { 3 } else { 1 }
    }

    fn start(&mut self, tx: Tx<Msg>) {
        use signal_hook::consts::{SIGHUP, SIGTERM};
        if let Ok(mut signals) = signal_hook::iterator::Signals::new([SIGHUP, SIGTERM]) {
            let tx = tx.clone();
            std::thread::spawn(move || {
                if signals.forever().next().is_some() {
                    tx.send(Msg::Gone);
                }
            });
        }
        self.tx = Some(tx);
    }

    fn sample(&mut self) {
        self.still = true;
    }

    fn closing(&mut self, _: &mut Cx) -> bool {
        if self.board.unsaved() > 0 && !self.close_warned {
            self.close_warned = true;
            self.note("unsaved changes: close again to drop them");
            return false;
        }
        true
    }

    fn handle(&mut self, msg: Msg, cx: &mut Cx) {
        match msg {
            Msg::Gone => {
                // Nothing left to draw on: the unsaved changes go, as on any close.
                self.board.discard_all();
                std::process::exit(0);
            }
            Msg::Picked(Ok(rgb)) => {
                self.picking = false;
                self.config.colors.set(self.pick_for, rgb);
                self.config.colors.theme.clear();
                let name = self.slot_name(self.pick_for);
                self.note(format!("{name} {}", color::to_hex(rgb)));
                cx.save();
            }
            Msg::Picked(Err(e)) => {
                self.picking = false;
                self.note(e);
            }
            Msg::Picture(Ok(colors)) => {
                self.loading = false;
                self.source = colors;
                self.from_picture = true;
                self.variant = Some(Variant::Match);
                let stops = self.config.colors.gradient.len();
                let made = palette::theme(&self.source, Variant::Match, stops, FILL);
                self.apply(&made);
                self.note("colors from the picture");
                cx.save();
            }
            Msg::Picture(Err(e)) => {
                self.loading = false;
                self.note(e);
            }
        }
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, Action>) {
        let s = d.styles;
        ratatui::widgets::Widget::render(s.frame(), area, buf);
        let inside = area.inner(Margin::new(1, 1));
        let body = Rect {
            x: inside.x + 1,
            width: inside.width.saturating_sub(2),
            ..inside
        };
        preview::draw(buf, body, d.colors, s, &self.warnings(), None);
        if area.height >= 2 {
            let edge = Rect::new(area.x, area.bottom() - 1, area.width, 1);
            edge_label(buf, edge, edge.y, &self.bottom_text(), s);
        }
    }

    fn preview(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, Action>) -> bool {
        if !self.home && self.page == 0 {
            let note = self.bottom_text();
            let note = (note != self.config.name).then_some(note.as_str());
            return preview::draw(buf, area, d.colors, d.styles, &self.warnings(), note);
        }
        // Only the shared page has mockups; the others say their piece under the rows.
        if self.board_page() != Some(board::Page::Shared) {
            return false;
        }
        let about = self.board.about(board::Page::Shared);
        let status = self.status();
        let wanted = about.len() + usize::from(status.is_some());
        let lines = u16::try_from(wanted).unwrap_or(0).min(area.height / 2);
        let top = Rect {
            height: area.height - lines,
            ..area
        };
        let drawn = match self.board_page() {
            Some(board::Page::Shared) => match self.board.colors(board::Page::Shared) {
                Some(c) => {
                    let styles = rammi::frame::Styles::new(&c);
                    preview::draw(buf, top, &c, &styles, &[], None)
                }
                None => false,
            },
            // The running widget shows every change itself.
            _ => false,
        };
        let styled = (status.iter().map(|l| (l, d.styles.text)))
            .chain(about.iter().map(|l| (l, d.styles.soft)));
        for (n, (line, style)) in styled.take(usize::from(lines)).enumerate() {
            let y = top.bottom() + u16::try_from(n).unwrap_or(0);
            buf.set_stringn(area.x, y, line, usize::from(area.width), style);
        }
        drawn || lines > 0
    }

    fn editor_colors(&self) -> Option<usize> {
        (!self.home && self.page == 0).then_some(1)
    }

    fn act(&mut self, action: Action, _: Click, _: &mut Cx) {
        match action {}
    }

    fn wake(&self) -> Option<Instant> {
        let note = self.note.as_ref().map(|(_, until)| *until);
        // The widgets' state is only watched while a page shows it.
        let board = (self.home || self.page > 0).then(|| self.board.wake());
        note.into_iter().chain(board).min()
    }

    fn tick(&mut self, _: &mut Cx) {
        if self.home || self.page > 0 {
            self.board.tick();
        }
        if self
            .note
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() >= *until)
        {
            self.note = None;
        }
    }

    fn colors_changed(&mut self, _: &mut Cx) {
        if !self.from_picture {
            self.source.clear();
        }
        self.variant = None;
    }

    fn settings(&self, _panel: bool) -> Vec<Setting> {
        if self.home {
            let mut v = vec![
                Setting::Board(board::Item::Save),
                Setting::Board(board::Item::Discard),
                Setting::HomeWidgets,
            ];
            let n = self.board.instances().len();
            v.extend((0..n).map(Setting::Open));
            if n == 0 {
                v.push(Setting::NoneYet);
            }
            v.extend([
                Setting::HomeAdd,
                Setting::AddType,
                Setting::AddGo,
                Setting::HomeAll,
                Setting::OpenShared,
                Setting::OpenTheme,
            ]);
            v.extend((0..self.notes().len()).map(Setting::About));
            return v;
        }
        if let Some(page) = self.board_page() {
            let mut v = vec![Setting::Back];
            for item in self.board.items(page) {
                v.push(Setting::Board(item));
                if self.ask_theme.is_some() && self.board.is_theme(item) {
                    v.extend([Setting::EditTheme, Setting::KeepTheme]);
                }
            }
            v.extend((0..self.notes().len()).map(Setting::About));
            return v;
        }
        vec![
            Setting::Back,
            Setting::Sources,
            Setting::PickFor,
            Setting::Pick,
            Setting::Image,
            Setting::Variant,
            Setting::Theme,
            Setting::Name,
            Setting::Save,
            Setting::Copy,
        ]
    }

    fn row(&self, s: Setting) -> Row {
        if let Setting::Board(item) = s {
            // The list has the rows every page starts with: Save and Discard.
            let page = (self.board_page()).or(self.home.then_some(board::Page::Shared));
            return match page {
                Some(page) => self.board.row(page, item),
                None => Row {
                    label: String::new(),
                    indent: true,
                    child: false,
                    kind: Kind::Info(String::new()),
                },
            };
        }
        let action = |text: &str, enabled: bool| Kind::Action {
            text: text.into(),
            enabled,
        };
        let edit = || action("[ edit ]", true);
        if let Setting::Open(n) = s {
            let listed = self.board.instances();
            let label = listed.get(n).map_or(String::new(), |l| {
                format!("{} {}", if l.running { '●' } else { '○' }, l.name)
            });
            return Row {
                label,
                indent: true,
                child: false,
                kind: Kind::Entry {
                    remove: Some("✕".into()),
                },
            };
        }
        if let Setting::EditTheme | Setting::KeepTheme = s {
            let name = self.ask_theme.as_deref().unwrap_or("");
            let (label, text) = match s {
                Setting::EditTheme => ("Edit it for all?", format!("[ edit {name} ]")),
                _ => ("Leave it", "[ cancel ]".to_string()),
            };
            return Row {
                label: label.into(),
                indent: true,
                child: true,
                kind: action(&text, true),
            };
        }
        if let Setting::About(n) = s {
            return Row {
                label: self.notes().into_iter().nth(n).unwrap_or_default(),
                indent: false,
                child: false,
                kind: Kind::Note,
            };
        }
        if s == Setting::Back {
            return Row {
                label: format!("Editing: {}", self.page_name()),
                indent: false,
                child: false,
                kind: action("[ ‹ all panels ]", true),
            };
        }
        let (label, kind) = match s {
            Setting::Board(_)
            | Setting::Open(_)
            | Setting::About(_)
            | Setting::EditTheme
            | Setting::KeepTheme
            | Setting::Back => {
                unreachable!("returned above")
            }
            Setting::HomeWidgets => ("Your Panels", Kind::Heading),
            Setting::NoneYet => ("none yet", Kind::Info("add one below".into())),
            Setting::HomeAdd => ("Add a Panel", Kind::Heading),
            Setting::AddType => (
                "Panel",
                Kind::Value(
                    (self.board.shown_names().get(self.add_type))
                        .map_or(String::new(), |n| n.to_string()),
                ),
            ),
            Setting::AddGo => ("Add it", action("[ add ]", true)),
            Setting::HomeAll => ("All Panels", Kind::Heading),
            Setting::OpenShared => ("Shared settings", edit()),
            Setting::OpenTheme => ("Theme colors", edit()),
            Setting::Sources => ("Colors from", Kind::Heading),
            Setting::Theme => ("Theme", Kind::Heading),
            Setting::Name => ("Name", Kind::Text(self.config.name.clone())),
            Setting::PickFor => ("Pick into", Kind::Value(self.slot_name(self.pick_for))),
            Setting::Pick => ("Screen", action("[ pick ]", !self.picking)),
            Setting::Image => ("Picture", Kind::Text(self.config.image.clone())),
            Setting::Variant => (
                "Variant",
                Kind::Value(self.variant.map_or("as set", Variant::name).into()),
            ),
            Setting::Save => ("Save", action("[ into rammi.toml ]", true)),
            Setting::Copy => ("Share", action("[ copy ]", true)),
        };
        let indent = !matches!(kind, Kind::Heading);
        Row {
            label: label.into(),
            indent,
            child: s == Setting::AddGo,
            kind,
        }
    }

    fn change(&mut self, s: Setting, dir: i8, cx: &mut Cx) {
        if self.held(s) {
            return;
        }
        match s {
            Setting::AddType => {
                let n = self.board.names().len().max(1);
                self.add_type = (self.add_type + n).saturating_add_signed(isize::from(dir)) % n;
            }
            Setting::Board(item) => {
                if let Some(page) = self.board_page() {
                    self.board.change(page, item, dir);
                    self.follow_look(cx);
                    self.guard_window(cx);
                }
            }
            Setting::PickFor => {
                let slots = self.slots();
                self.pick_for = cycle(&slots, self.pick_for, dir);
            }
            Setting::Variant => self.make_variant(dir),
            _ => {}
        }
    }

    fn press(&mut self, s: Setting, cx: &mut Cx) {
        if self.held(s) {
            return;
        }
        match s {
            Setting::Back => {
                self.go_home();
                self.fit_window(cx);
            }
            Setting::Open(n) => {
                self.open_listed(n);
                self.fit_window(cx);
            }
            Setting::AddGo => {
                self.add_listed();
                self.guard_window(cx);
                self.fit_window(cx);
            }
            Setting::OpenShared => {
                self.open("shared");
                self.fit_window(cx);
            }
            Setting::OpenTheme => {
                self.open("theme");
                self.fit_window(cx);
            }
            Setting::Board(item) if self.board.is_theme(item) => {
                // A theme is shared: asked first, under the row.
                let theme = self.board_page().and_then(|p| self.board.theme(p));
                self.ask_theme = theme.map(|t| t.name);
                if let Some(name) = &self.ask_theme {
                    self.note(format!("{name} is shared: every panel using it follows"));
                }
            }
            Setting::KeepTheme => self.ask_theme = None,
            Setting::EditTheme => {
                self.ask_theme = None;
                let page = self.board_page();
                if let Some(t) = page.and_then(|p| self.board.theme(p)) {
                    self.config.colors = t.colors;
                    self.config.colors.theme = t.name.clone();
                    self.config.name = t.name;
                }
                self.open("theme");
                self.theme_for = page.map(|p| self.board.theme_owner(p));
                self.fit_window(cx);
            }
            Setting::Board(item) => {
                let page = (self.board_page()).or(self.home.then_some(board::Page::Shared));
                if let Some(page) = page {
                    self.board.press(page, item);
                    self.follow_look(cx);
                    self.guard_window(cx);
                }
            }
            Setting::Pick => self.start_pick(),
            Setting::Save => self.save_theme(),
            Setting::Copy => self.copy(),
            _ => {}
        }
    }

    fn remove(&mut self, s: Setting, cx: &mut Cx) {
        if self.held(Setting::AddGo) {
            return;
        }
        if let Setting::Open(n) = s
            && let Some(l) = self.board.instances().get(n).cloned()
        {
            self.board.remove_listed(l.widget, l.id);
            self.note(format!("{} removed: Discard brings it back", l.name));
            self.guard_window(cx);
        }
    }

    fn text(&self, s: Setting) -> String {
        match s {
            Setting::Board(item) => self.board.text(item),
            Setting::Name => self.config.name.clone(),
            Setting::Image => self.config.image.clone(),
            _ => String::new(),
        }
    }

    fn set_text(&mut self, s: Setting, text: &str, cx: &mut Cx) {
        if self.held(s) {
            return;
        }
        match s {
            Setting::Board(item) => {
                self.board.set_text(item, text);
                self.guard_window(cx);
            }
            Setting::Name => self.config.name = text.trim().to_string(),
            Setting::Image => {
                self.config.image = pick::expand(text);
                self.load_picture();
            }
            _ => {}
        }
    }

    fn headless(&self, s: Setting) -> bool {
        matches!(s, Setting::Name | Setting::PickFor | Setting::Variant)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rammi::host::Host;
    use rammi::shell::Shell;

    fn shell(dir: &std::path::Path, cols: u16, rows: u16) -> Shell<Editor> {
        Shell::for_test(editor(dir), Host::plain(), cols, rows, None)
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("editor-w-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("proc")).unwrap();
        d
    }

    fn editor(dir: &std::path::Path) -> Editor {
        let mut l = Editor::new(Config::default(), crate::board::tests::board(dir, &[]).0);
        // Most tests are about the theme's page; the editor itself opens on the list.
        l.open("theme");
        l
    }

    #[test]
    fn it_opens_on_the_list_and_each_entry_leads_to_its_page_and_back() {
        let d = scratch("pages");
        std::fs::create_dir_all(d.join("timi")).unwrap();
        std::fs::write(d.join("timi/config.toml"), crate::board::tests::TIMI).unwrap();
        let mut sh = shell(&d, 104, 40);
        sh.w.open("home");
        let text = sh.text();
        for want in [
            "Changes",
            "Your Panels",
            "○ clock",
            "✕",
            "Add a Panel",
            "All Panels",
            "Click a name to edit it",
            "Shared settings",
            "Theme colors",
        ] {
            assert!(text.contains(want), "{want} in\n{text}");
        }
        assert!(!text.contains("Border"), "no Colors group here:\n{text}");
        sh.w.press(Setting::OpenTheme, &mut sh.cx);
        let text = sh.text();
        for want in [
            "Editing: theme",
            "all panels",
            "Colors",
            "Border",
            "Colors from",
            "Save",
        ] {
            assert!(text.contains(want), "{want} in\n{text}");
        }
        sh.w.press(Setting::Back, &mut sh.cx);
        sh.w.press(Setting::OpenShared, &mut sh.cx);
        let text = sh.text();
        for want in ["shared", "Font size", "Pane", "Opacity", "Changes", "none"] {
            assert!(text.contains(want), "{want} in\n{text}");
        }
        assert!(!text.contains("Border"), "no Colors group here:\n{text}");
        sh.w.press(Setting::Back, &mut sh.cx);
        assert_eq!(sh.w.page_name(), "all panels");
        sh.w.press(Setting::Open(0), &mut sh.cx);
        assert_eq!(sh.w.page_name(), "clock");
        let text = sh.text();
        for want in [
            "Editing: clock",
            "State",
            "stopped",
            "nord",
            "Own colors",
            "Run",
            "[ start ]",
            "[ move ]",
        ] {
            assert!(text.contains(want), "{want} in\n{text}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn adding_from_the_list_makes_a_draft_instance_and_shows_its_page() {
        let d = scratch("addhome");
        let mut sh = shell(&d, 104, 40);
        sh.w.open("home");
        assert!(sh.text().contains("none yet"));
        while sh.w.row(Setting::AddType).kind != Kind::Value("music".into()) {
            sh.w.change(Setting::AddType, 1, &mut sh.cx);
        }
        sh.w.press(Setting::AddGo, &mut sh.cx);
        assert_eq!(sh.w.page_name(), "music");
        assert_eq!(sh.w.board.unsaved(), 1);
        assert!(!d.join("omr/config.toml").exists(), "a draft until Save");
        // Not saved: gone with the discard, and from the list.
        sh.w.press(Setting::Back, &mut sh.cx);
        assert!(sh.text().contains("music"));
        sh.w.press(Setting::Board(board::Item::Discard), &mut sh.cx);
        assert!(sh.text().contains("none yet"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_close_with_unsaved_changes_is_held_once() {
        let d = scratch("closing");
        let mut sh = shell(&d, 104, 40);
        sh.w.open("home");
        assert!(sh.w.closing(&mut sh.cx), "nothing to lose");
        sh.w.press(Setting::AddGo, &mut sh.cx);
        assert!(!sh.w.closing(&mut sh.cx));
        let text = sh.text();
        assert!(text.contains("close again to drop them"), "{text}");
        assert!(sh.w.closing(&mut sh.cx));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn save_writes_the_theme_and_names_the_draft_after_it() {
        let d = scratch("save");
        let mut sh = shell(&d, 72, 24);
        sh.w.config.name = " dusk ".into();
        sh.w.config.colors.accent = "#ff8800".into();
        sh.w.press(Setting::Save, &mut sh.cx);
        let text = std::fs::read_to_string(d.join("rammi.toml")).unwrap();
        let themes = rammi::colors::parse_themes(&text).unwrap();
        let dusk = themes.iter().find(|t| t.name == "dusk").expect("saved");
        assert_eq!(dusk.colors.accent, "#ff8800");
        assert_eq!(sh.w.config.colors.theme, "dusk");
        assert!(
            sh.w.bottom_text().starts_with("saved dusk, 0 panels"),
            "{}",
            sh.w.bottom_text()
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn save_needs_a_name() {
        let d = scratch("noname");
        let mut sh = shell(&d, 72, 24);
        sh.w.config.name = "  ".into();
        sh.w.press(Setting::Save, &mut sh.cx);
        assert!(!d.join("rammi.toml").exists());
        assert_eq!(sh.w.bottom_text(), "name the theme first");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn variants_step_from_the_colors_as_they_were() {
        let d = scratch("variants");
        let mut sh = shell(&d, 72, 24);
        let before = sh.w.config.colors.clone();
        sh.w.change(Setting::Variant, 1, &mut sh.cx);
        assert_eq!(sh.w.row(Setting::Variant).kind, Kind::Value("match".into()));
        for _ in 0..Variant::ALL.len() - 1 {
            sh.w.change(Setting::Variant, 1, &mut sh.cx);
        }
        let last = sh.w.config.colors.clone();
        sh.w.change(Setting::Variant, 1, &mut sh.cx);
        sh.w.change(Setting::Variant, -1, &mut sh.cx);
        assert_eq!(sh.w.config.colors, last, "the same source each time");
        assert_ne!(last, before);
        assert_eq!(last.gradient.len(), before.gradient.len(), "the stops stay");
        sh.w.colors_changed(&mut sh.cx);
        assert_eq!(
            sh.w.row(Setting::Variant).kind,
            Kind::Value("as set".into())
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_picked_color_goes_into_the_chosen_slot() {
        let d = scratch("pick");
        let mut sh = shell(&d, 72, 24);
        sh.w.change(Setting::PickFor, 1, &mut sh.cx);
        assert_eq!(
            sh.w.row(Setting::PickFor).kind,
            Kind::Value("gradient bottom".into())
        );
        sh.w.handle(Msg::Picked(Ok((1, 2, 3))), &mut sh.cx);
        assert_eq!(sh.w.config.colors.gradient[0], "#010203");
        assert!(
            sh.w.config.colors.theme.is_empty(),
            "no longer the theme it started from"
        );
        sh.w.handle(Msg::Picked(Err("cancelled".into())), &mut sh.cx);
        assert_eq!(sh.w.bottom_text(), "cancelled");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_picture_sets_every_color() {
        let d = scratch("picture");
        let mut sh = shell(&d, 72, 24);
        let colors = vec![
            ((20, 20, 30), 0.5),
            ((230, 120, 20), 0.3),
            ((40, 160, 220), 0.2),
        ];
        sh.w.handle(Msg::Picture(Ok(colors)), &mut sh.cx);
        assert_eq!(sh.w.row(Setting::Variant).kind, Kind::Value("match".into()));
        sh.w.colors_changed(&mut sh.cx);
        sh.w.change(Setting::Variant, 1, &mut sh.cx);
        assert_eq!(sh.w.row(Setting::Variant).kind, Kind::Value("match".into()));
        assert!(sh.w.from_picture, "edits keep the picture's colors to vary");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_preview_keeps_its_place_as_stops_change() {
        let d = scratch("stops");
        let mut sh = shell(&d, 110, 26);
        let start = |sh: &mut Shell<Editor>| {
            let t = sh.text();
            let line = t.lines().find(|l| l.contains("cpu")).unwrap().to_string();
            line.find("cpu").unwrap()
        };
        sh.w.config.colors.set_gradient_stops(3);
        let three = start(&mut sh);
        sh.w.config.colors.set_gradient_stops(7);
        let t = sh.text();
        assert_eq!(start(&mut sh), three, "{t}");
        let row = t.lines().find(|l| l.matches("███").count() == 7);
        assert!(row.is_some(), "seven swatches on a row\n{t}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_editor_is_the_screen_with_the_mockups_beside_it() {
        let d = scratch("draw");
        let mut sh = shell(&d, 110, 26);
        sh.w.config.name = "dusk".into();
        let t = sh.text();
        let first = t.lines().next().unwrap();
        assert!(
            !first.contains('≡') && !first.contains("settings"),
            "{first}"
        );
        let at = |part: &str| t.lines().position(|l| l.contains(part));
        for part in [
            "Colors",
            "Border",
            "Colors from",
            "Picture",
            "Theme",
            "Name",
            "cpu",
            "firefox",
            "dusk",
        ] {
            assert!(at(part).is_some(), "{part} in\n{t}");
        }
        assert!(
            at("Colors") < at("Colors from") && at("Colors from") < at("Name"),
            "{t}"
        );
        assert!(!t.contains("Frame"), "no Frame rows\n{t}");
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn a_listed_panel_is_removed_by_its_x_until_discard_or_save() {
        let d = scratch("x");
        std::fs::create_dir_all(d.join("timi")).unwrap();
        std::fs::write(d.join("timi/config.toml"), crate::board::tests::TIMI).unwrap();
        std::fs::write(d.join("timi/2.toml"), crate::board::tests::TIMI).unwrap();
        let mut sh = shell(&d, 62, 40);
        sh.w.open("home");
        assert!(sh.text().contains("clock 2"), "{}", sh.text());
        rammi::shell::Widget::remove(&mut sh.w, Setting::Open(1), &mut sh.cx);
        let text = sh.text();
        assert!(!text.contains("○ clock 2"), "off the list:\n{text}");
        assert!(text.contains("Unsaved (1)"), "{text}");
        assert!(d.join("timi/2.toml").exists(), "its file stays until Save");
        sh.w.press(Setting::Board(board::Item::Discard), &mut sh.cx);
        assert!(sh.text().contains("clock 2"), "back:\n{}", sh.text());
        rammi::shell::Widget::remove(&mut sh.w, Setting::Open(1), &mut sh.cx);
        sh.w.press(Setting::Board(board::Item::Save), &mut sh.cx);
        assert!(!d.join("timi/2.toml").exists());
        assert!(d.join("timi/config.toml").exists());
        assert!(!sh.text().contains("○ clock 2"));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_panel_takes_a_name_kept_in_rammi_toml_by_save() {
        let d = scratch("named");
        std::fs::create_dir_all(d.join("timi")).unwrap();
        std::fs::write(d.join("timi/config.toml"), crate::board::tests::TIMI).unwrap();
        std::fs::write(d.join("timi/2.toml"), crate::board::tests::TIMI).unwrap();
        let mut sh = shell(&d, 62, 40);
        sh.w.open("home");
        sh.w.press(Setting::Open(1), &mut sh.cx);
        let name = Setting::Board(board::Item::Name);
        assert_eq!(sh.w.text(name), "clock 2", "what it shows, until named");
        sh.w.set_text(name, " Tokyo ", &mut sh.cx);
        assert_eq!(sh.w.page_name(), "Tokyo");
        assert!(sh.text().contains("Unsaved (1)"), "{}", sh.text());
        sh.w.press(Setting::Back, &mut sh.cx);
        let text = sh.text();
        assert!(
            text.contains("○ Tokyo") && text.contains("○ clock"),
            "{text}"
        );
        sh.w.press(Setting::Board(board::Item::Save), &mut sh.cx);
        let saved = std::fs::read_to_string(d.join("rammi.toml")).unwrap();
        assert!(
            saved.contains("[names]") && saved.contains("timi-2 = \"Tokyo\""),
            "{saved}"
        );
        // Cleared: back to what it shows, and out of the file.
        sh.w.press(Setting::Open(1), &mut sh.cx);
        sh.w.set_text(name, "", &mut sh.cx);
        assert_eq!(sh.w.page_name(), "clock 2");
        sh.w.press(Setting::Board(board::Item::Save), &mut sh.cx);
        let saved = std::fs::read_to_string(d.join("rammi.toml")).unwrap();
        assert!(!saved.contains("Tokyo"), "{saved}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_shared_theme_is_edited_only_when_asked_and_saved_under_a_new_name() {
        let d = scratch("asktheme");
        std::fs::create_dir_all(d.join("timi")).unwrap();
        std::fs::write(d.join("timi/config.toml"), crate::board::tests::TIMI).unwrap();
        let mut sh = shell(&d, 76, 40);
        sh.w.open("home");
        sh.w.press(Setting::Open(0), &mut sh.cx);
        let theme = Setting::Board(board::Item::Own(0));
        assert!(!sh.text().contains("Edit it for all?"));
        sh.w.press(theme, &mut sh.cx);
        let text = sh.text();
        assert!(
            text.contains("Edit it for all?") && text.contains("[ edit nord ]"),
            "{text}"
        );
        assert_eq!(sh.w.page_name(), "clock", "asked first");
        sh.w.press(Setting::KeepTheme, &mut sh.cx);
        assert!(!sh.text().contains("Edit it for all?"));
        sh.w.press(theme, &mut sh.cx);
        sh.w.press(Setting::EditTheme, &mut sh.cx);
        assert_eq!(sh.w.page_name(), "theme");
        assert_eq!(sh.w.config.name, "nord");
        // A built-in keeps its colors: no save under its name.
        sh.w.config.colors.accent = "#ff8800".into();
        sh.w.press(Setting::Save, &mut sh.cx);
        assert!(
            sh.w.bottom_text().contains("built in"),
            "{}",
            sh.w.bottom_text()
        );
        assert!(!d.join("rammi.toml").exists());
        sh.w.config.name = "nord warm".into();
        sh.w.press(Setting::Save, &mut sh.cx);
        let saved = std::fs::read_to_string(d.join("rammi.toml")).unwrap();
        let themes = rammi::colors::parse_themes(&saved).unwrap();
        assert!(
            themes.iter().any(|t| t.colors.accent == "#ff8800"),
            "{saved}"
        );
        // The page it was edited for uses the new theme, unsaved until Save.
        let name = &sh.w.config.colors.theme;
        let draft = rammi::config::draft_path(&d.join("timi/config.toml"));
        let own = std::fs::read_to_string(draft).unwrap();
        assert!(own.contains(&format!("theme = \"{name}\"")), "{own}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_still_editor_turns_its_pages_and_changes_nothing() {
        let d = scratch("still");
        std::fs::create_dir_all(d.join("timi")).unwrap();
        std::fs::write(d.join("timi/config.toml"), crate::board::tests::TIMI).unwrap();
        let mut sh = shell(&d, 104, 40);
        sh.w.open("home");
        rammi::shell::Widget::sample(&mut sh.w);
        sh.w.press(Setting::AddGo, &mut sh.cx);
        assert_eq!(sh.w.page_name(), "all panels", "nothing is added");
        sh.w.press(Setting::Open(0), &mut sh.cx);
        assert_eq!(sh.w.page_name(), "clock");
        for item in [board::Item::Run, board::Item::Add, board::Item::Own(1)] {
            sh.w.press(Setting::Board(item), &mut sh.cx);
            sh.w.change(Setting::Board(item), 1, &mut sh.cx);
        }
        assert_eq!(sh.w.board.unsaved(), 0);
        assert!(sh.text().contains("nothing is changed"));
        std::fs::remove_dir_all(d).unwrap();
    }
}

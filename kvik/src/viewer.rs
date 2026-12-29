//! The widget: the picture in the box, drawn in the look, stepping through its folder,
//! and saving what it shows.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget as _;

use rammi::color::Rgb;
use rammi::colors::{Colors, Names, Resolved};
use rammi::frame::{FrameMode, cut};
use rammi::host::{Host, HostConfig, Mux};
use rammi::image::Swap;
use rammi::list::{Kind, Row};
use rammi::look::{self, Look, Palette};
use rammi::panel::{Panel, Resize};
use rammi::shell::{Click, Cx, Draw, Tx, Widget};

use crate::config::{Config, MIN_SIZE, expand};
use crate::grid::{self, Placed, Scale};
use crate::save::{self, Background, SaveWidth};
use crate::source::{self, Album, Source};

/// kitty image ids, used in turn so a new picture doesn't blink.
const IMAGE_IDS: [u32; 2] = [41, 42];
/// How long "saved …" stays in the bottom edge.
const NOTE_FOR: Duration = Duration::from_secs(6);

pub enum Msg {
    /// A save finished: where, or why not.
    Saved(Result<PathBuf, String>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Previous,
    Next,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    File,
    /// Look, Palette and the look's sizes.
    Look(look::Step),
    Scale,
    Arrows,
    PictureClicks,
    SaveHeading,
    SaveWidth,
    Background,
    Save,
}

/// The picture to save, ready to write.
pub struct SaveJob {
    pub source: PathBuf,
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

/// What a shown picture was drawn from: the same again needn't be sent again.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    area: Rect,
    px: (usize, usize),
    draw: look::Settings,
    scale: Scale,
    gradient: Vec<Rgb>,
    file: PathBuf,
    serial: u64,
}

/// What a grid was made from: file, frame, grid size, scale.
type GridKey = (PathBuf, u64, usize, usize, Scale);

/// The source for one file, or why it didn't open.
struct Loaded {
    path: PathBuf,
    source: Result<Box<dyn Source>, String>,
}

pub struct Viewer {
    pub config: Config,
    /// From `config.file`; `None` without one.
    album: Option<Result<Album, String>>,
    loaded: Option<Loaded>,
    /// The last grid made, for redraws at the same size.
    placed: Option<(GridKey, Placed)>,
    /// Where the picture goes after this draw (the box, or the preview in settings).
    target: Option<Rect>,
    /// The box's inside on screen, px, as last drawn: what a save matches.
    screen_px: Option<(usize, usize)>,
    shown: Option<Shown>,
    picture: Swap,
    /// A message in the bottom edge until it expires.
    note: Option<(String, Instant)>,
    tx: Option<Tx<Msg>>,
    /// `Scale::Frame`: the panel size the picture wants, and the picture size and grid
    /// width it was worked out for (a new picture or a resize works it out again).
    frame_size: Option<(u32, u32)>,
    fitted: Option<((usize, usize), u16)>,
    /// Drawn as a still picture in cells (`Widget::sample`), where no picture can go.
    sampled: bool,
}

/// Why there's no picture in this terminal, or `None` if it can show them.
pub fn no_pictures(host: &Host) -> Option<&'static str> {
    if host.caps.graphics {
        return None;
    }
    Some(match host.mux {
        Some(Mux::Tmux) => "No pictures inside tmux: run kvik --panel, or in a kitty window.",
        Some(Mux::Zellij) => "No pictures inside zellij: run kvik --panel, or in a kitty window.",
        Some(Mux::Screen) => "No pictures inside screen: run kvik --panel, or in a kitty window.",
        None => "This terminal can't show pictures: run kvik --panel, or in a kitty window.",
    })
}

impl Viewer {
    pub fn new(config: Config) -> Viewer {
        let mut v = Viewer {
            config,
            album: None,
            loaded: None,
            placed: None,
            target: None,
            screen_px: None,
            shown: None,
            picture: Swap::new(IMAGE_IDS[0], IMAGE_IDS[1]),
            note: None,
            tx: None,
            frame_size: None,
            fitted: None,
            sampled: false,
        };
        v.reopen();
        v
    }

    /// Reads `config.file` again (its folder's list); the picture loads when drawn.
    fn reopen(&mut self) {
        self.album = self.config.file.as_deref().map(Album::open);
        self.loaded = None;
    }

    fn album(&self) -> Option<&Album> {
        self.album.as_ref().and_then(|a| a.as_ref().ok())
    }

    pub fn current(&self) -> Option<&Path> {
        self.album().map(Album::current)
    }

    /// Opens the current picture if it isn't yet.
    fn load(&mut self) {
        let Some(path) = self.current().map(Path::to_path_buf) else {
            self.loaded = None;
            return;
        };
        if self.loaded.as_ref().is_some_and(|l| l.path == path) {
            return;
        }
        let source = source::open(&path);
        self.loaded = Some(Loaded { path, source });
    }

    fn source(&self) -> Option<&dyn Source> {
        self.loaded
            .as_ref()
            .and_then(|l| l.source.as_ref().ok())
            .map(|s| s.as_ref())
    }

    /// What's wrong instead of a picture: no file, a missing one, one that won't open.
    pub fn problem(&self) -> Option<String> {
        match &self.album {
            None => return Some("No picture yet: kvik FILE, or File in settings (s).".into()),
            Some(Err(e)) => return Some(e.clone()),
            Some(Ok(_)) => {}
        }
        match self.loaded.as_ref().map(|l| &l.source) {
            Some(Err(e)) => Some(e.clone()),
            _ => None,
        }
    }

    /// Steps `dir` pictures through the folder; a config naming a file follows along, so
    /// the next start opens where this one was.
    pub fn step(&mut self, dir: isize, cx: &mut Cx) {
        let moved = match &mut self.album {
            Some(Ok(a)) => a.step(dir),
            _ => false,
        };
        self.moved(moved, cx);
    }

    fn jump(&mut self, last: bool, cx: &mut Cx) {
        let moved = match &mut self.album {
            Some(Ok(a)) => a.jump(last),
            _ => false,
        };
        self.moved(moved, cx);
    }

    fn moved(&mut self, moved: bool, cx: &mut Cx) {
        if !moved {
            return;
        }
        let names_a_file = self.config.file.as_deref().is_some_and(|f| !f.is_dir());
        if names_a_file && let Some(p) = self.current() {
            self.config.file = Some(p.to_path_buf());
            cx.save();
        }
    }

    /// The grid for `px` screen px in the current look, before the palette.
    fn placed(&mut self, l: &look::Layout) -> Option<&Placed> {
        self.load();
        let path = self.current()?.to_path_buf();
        let source = self.source()?;
        let key = (path, source.serial(), l.cols, l.rows, self.config.scale);
        if self.placed.as_ref().is_none_or(|(k, _)| *k != key) {
            let p = grid::place(source.frame(), l.cols, l.rows, self.config.scale);
            self.placed = Some((key, p));
        }
        self.placed.as_ref().map(|(_, p)| p)
    }

    /// The picture for `px` screen px: the layout and its RGBA, for kitty to stretch. In
    /// the preview (`main` false) the dots keep the main view's spacing.
    pub fn picture_pixels(
        &mut self,
        px: (usize, usize),
        main: bool,
        c: &Resolved,
    ) -> Option<(look::Layout, Vec<u8>)> {
        let l = if main {
            self.config.draw.screen(px)
        } else {
            self.config.draw.screen_beside(px, self.screen_px)
        };
        let mut rgb = self.placed(&l)?.rgb.clone();
        self.config.draw.palette.paint(c, &mut rgb);
        Some((l, self.config.draw.rgba(&l, &rgb)))
    }

    /// The picture as a save makes it: the grid it shows on screen (a fitted picture
    /// without its empty bands), at the save width, on the background.
    pub fn save_job(&mut self) -> Result<SaveJob, String> {
        self.load();
        if let Some(p) = self.problem() {
            return Err(p);
        }
        let source = self.current().ok_or("nothing to save")?.to_path_buf();
        let px = self.screen_px.unwrap_or((
            self.config.panel.width as usize,
            self.config.panel.height as usize,
        ));
        let l = self.config.draw.screen(px);
        let (k, m, mut cells) = self.placed(&l).ok_or("nothing to save")?.picture();
        let c = self.config.colors.resolve();
        self.config.draw.palette.paint(&c, &mut cells);
        // A grid cell's size on screen (kitty stretches the picture over the box).
        let pitch = (px.0 as f64 / l.cols as f64).min(px.1 as f64 / l.rows as f64);
        let width = self
            .config
            .save_width
            .px((pitch * k as f64).round() as usize)
            .max(1);
        let out = look::Layout::sized(k, m, width);
        let mut rgba = self.config.draw.rgba(&out, &cells);
        if self.config.background == Background::Black {
            look::flatten_onto(&mut rgba, (0, 0, 0));
        }
        Ok(SaveJob {
            source,
            w: out.w,
            h: out.h,
            rgba,
        })
    }

    /// Saves in the background (from `start`'s thread), or here without one.
    fn save_now(&mut self) {
        let job = match self.save_job() {
            Ok(j) => j,
            Err(e) => return self.tell(format!("can't save: {e}")),
        };
        let write = move || save::write(&save::folder(), &job.source, job.w, job.h, job.rgba);
        match self.tx.clone() {
            Some(tx) => {
                self.tell("saving…".into());
                std::thread::spawn(move || tx.send(Msg::Saved(write())));
            }
            None => {
                let r = write();
                self.saved(r);
            }
        }
    }

    fn saved(&mut self, r: Result<PathBuf, String>) {
        match r {
            Ok(p) => self.tell(format!("saved {}", save::tilde(&p))),
            Err(e) => self.tell(format!("can't save: {e}")),
        }
    }

    fn tell(&mut self, text: String) {
        self.note = Some((text, Instant::now() + NOTE_FOR));
    }

    pub fn note(&self) -> Option<&str> {
        self.note.as_ref().map(|(t, _)| t.as_str())
    }

    /// The bottom edge: a note, else "3/12" in a folder, else the picture's size.
    fn caption(&self) -> String {
        if let Some(n) = self.note() {
            return n.to_string();
        }
        if let Some(p) = self.album().and_then(Album::position) {
            return p;
        }
        self.source()
            .map(|s| format!("{}×{}", s.frame().w, s.frame().h))
            .unwrap_or_default()
    }

    /// "◀ 3/12 ▶" for the bottom edge: with Arrows on, in a folder, and no note showing.
    fn arrows_label(&self) -> Option<String> {
        if !self.config.arrows || self.note().is_some() {
            return None;
        }
        let at = self.album().and_then(Album::position)?;
        Some(format!("◀ {at} ▶"))
    }

    /// `┘3/12└` or `┘◀ 3/12 ▶└` in the middle of the bottom edge, from `x`; the arrows (and a
    /// cell either side, to be easy to hit) step back and on.
    fn draw_middle(
        &self,
        buf: &mut Buffer,
        (x, y): (u16, u16),
        label: &str,
        arrows: bool,
        d: &mut Draw<'_, Action>,
    ) {
        let s = d.styles;
        let w = label.chars().count() as u16 + 2;
        buf.set_string(x, y, "┘", s.border);
        buf.set_string(x + 1, y, label, s.plain);
        buf.set_string(x + w - 1, y, "└", s.border);
        if arrows {
            buf.set_string(x + 1, y, "◀", s.value);
            buf.set_string(x + w - 2, y, "▶", s.value);
            d.hit(Rect::new(x, y, 3, 1), Action::Previous);
            d.hit(Rect::new(x + w - 3, y, 3, 1), Action::Next);
        }
    }

    /// `Scale::Frame`: asks the shell to resize the panel to the picture's shape when the
    /// picture or the grid's width changed since the last time.
    fn fit_frame(&mut self, cx: &mut Cx) {
        if self.config.scale != Scale::Frame {
            self.fitted = None;
            return;
        }
        let (Some(at), Some(pic)) = (cx.panel, self.source().map(|s| (s.frame().w, s.frame().h)))
        else {
            return;
        };
        let key = (pic, cx.grid.cols);
        if self.fitted == Some(key) {
            return;
        }
        self.fitted = Some(key);
        let want = frame_fit(pic, (at.width, at.height), (cx.grid.cols, cx.grid.rows));
        self.frame_size = Some(want);
        if want != (at.width, at.height) {
            cx.fit_panel();
        }
    }

    /// The picture's file name, or nothing before one loads.
    fn name(&self) -> String {
        self.current().map(source::name).unwrap_or_default()
    }
}

/// Where `┘label└` starts to sit in the middle of `area`'s bottom edge, if there's a label and
/// room for it clear of the corners.
fn middle_x(area: Rect, label: &str) -> Option<u16> {
    let w = label.chars().count() as u16 + 2;
    (area.height >= 2 && !label.is_empty() && w + 4 <= area.width)
        .then(|| area.x + (area.width - w) / 2)
}

/// `text` broken into lines of at most `width` columns, at spaces where it can.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(l) if l.chars().count() + 1 + word.chars().count() <= width => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines.into_iter().map(|l| cut(&l, width)).collect()
}

impl Widget for Viewer {
    type Msg = Msg;
    type Action = Action;
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: None,
        alarm: None,
        gradient: None,
    };

    fn colors(&self) -> &Colors {
        &self.config.colors
    }

    fn colors_mut(&mut self) -> &mut Colors {
        &mut self.config.colors
    }

    fn frame(&self) -> FrameMode {
        self.config.frame
    }

    fn frame_mut(&mut self) -> &mut FrameMode {
        &mut self.config.frame
    }

    fn frame_style(&self) -> Option<rammi::hud::FrameStyle> {
        Some(self.config.frame_style)
    }

    fn frame_style_mut(&mut self) -> Option<&mut rammi::hud::FrameStyle> {
        Some(&mut self.config.frame_style)
    }

    fn panel(&self) -> &Panel {
        &self.config.panel
    }

    fn panel_mut(&mut self) -> &mut Panel {
        &mut self.config.panel
    }

    fn host_config(&self) -> HostConfig {
        self.config.host
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        self.config.save(path)
    }

    fn panel_size(&self) -> Option<(u32, u32)> {
        (self.config.scale == Scale::Frame)
            .then_some(self.frame_size)
            .flatten()
    }

    fn resize(&self) -> Option<Resize> {
        Some(Resize {
            min: MIN_SIZE,
            step: None,
        })
    }

    fn start(&mut self, tx: Tx<Msg>) {
        self.tx = Some(tx);
    }

    fn sample(&mut self) {
        self.sampled = true;
        self.load();
        // No picture of its own to show: a made-up one.
        if self.problem().is_some() {
            let path = PathBuf::from("sample");
            self.album = Some(Ok(Album {
                files: vec![path.clone()],
                index: 0,
            }));
            self.loaded = Some(Loaded {
                path,
                source: Ok(Box::new(source::Still::sample())),
            });
        }
    }

    fn handle(&mut self, msg: Msg, _: &mut Cx) {
        match msg {
            Msg::Saved(r) => self.saved(r),
        }
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, Action>) {
        self.load();
        let s = d.styles;
        // The bottom edge: the count (or the arrows round it) in the middle, the picture's
        // name on the left, cut to end a cell before the middle.
        let arrows = self.arrows_label();
        let middle = match &arrows {
            Some(label) => label.clone(),
            None => self.caption(),
        };
        let at = middle_x(area, &middle);
        let room = match at {
            Some(x) => (x - area.x).saturating_sub(7) as usize,
            None => (area.width as usize).saturating_sub(8),
        };
        let mut block = s.frame();
        let name = self.name();
        if !name.is_empty() && room >= 4 {
            let gap = Span::styled("───", s.border);
            let name = s.bottom(cut(&name, room), s.plain);
            block = block.title_bottom(Line::from_iter(std::iter::once(gap).chain(name)));
        }
        block.render(area, buf);
        if let Some(x) = at {
            self.draw_middle(buf, (x, area.bottom() - 1), &middle, arrows.is_some(), d);
        }
        let inside = Rect {
            x: area.x + 1,
            y: area.y + 1,
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(2),
        };
        let message = if self.sampled && !d.cx.host.caps.graphics {
            Some("The picture shows in kvik itself.".to_string())
        } else {
            no_pictures(&d.cx.host)
                .map(str::to_string)
                .or_else(|| self.problem())
        };
        if let Some(m) = message {
            let lines = wrap(&m, inside.width.saturating_sub(2) as usize);
            let top = inside.y + inside.height.saturating_sub(lines.len() as u16) / 2;
            for (k, l) in lines.iter().enumerate().take(inside.height as usize) {
                let w = l.chars().count() as u16;
                let x = inside.x + inside.width.saturating_sub(w) / 2;
                buf.set_string(x, top + k as u16, l, s.plain);
            }
            return;
        }
        self.target = Some(inside);
        if self.config.picture_clicks && self.album().is_some_and(|a| a.files.len() > 1) {
            let half = inside.width / 2;
            d.hit(
                Rect {
                    width: half,
                    ..inside
                },
                Action::Previous,
            );
            d.hit(
                Rect {
                    x: inside.x + half,
                    width: inside.width - half,
                    ..inside
                },
                Action::Next,
            );
        }
    }

    fn preview(&mut self, _: &mut Buffer, area: Rect, d: &mut Draw<'_, Action>) -> bool {
        if no_pictures(&d.cx.host).is_some() {
            return false;
        }
        self.load();
        if self.problem().is_some() {
            return false;
        }
        self.target = Some(area);
        true
    }

    fn drawn(&mut self, main: bool, cx: &mut Cx) {
        let Some(area) = self.target.take() else {
            cx.escape(&self.picture.hide());
            self.shown = None;
            return;
        };
        let px = (
            area.width as usize * cx.grid.cw.max(1) as usize,
            area.height as usize * cx.grid.ch.max(1) as usize,
        );
        if main {
            self.screen_px = Some(px);
            self.fit_frame(cx);
        }
        let c = self.config.colors.resolve();
        let shown = Shown {
            area,
            px,
            draw: self.config.draw,
            scale: self.config.scale,
            gradient: c.gradient.clone(),
            file: self.current().map(Path::to_path_buf).unwrap_or_default(),
            serial: self.source().map_or(0, |s| s.serial()),
        };
        if self.picture.is_shown() && self.shown.as_ref() == Some(&shown) {
            return;
        }
        let Some((l, rgba)) = self.picture_pixels(px, main, &c) else {
            cx.escape(&self.picture.hide());
            self.shown = None;
            return;
        };
        let cells = (area.width, area.height);
        cx.escape(
            &self
                .picture
                .show_in((area.x, area.y), cells, l.w, l.h, &rgba),
        );
        self.shown = Some(shown);
    }

    fn clear(&self) -> String {
        self.picture.clear()
    }

    fn act(&mut self, a: Action, _: Click, cx: &mut Cx) {
        match a {
            Action::Previous => self.step(-1, cx),
            Action::Next => self.step(1, cx),
        }
    }

    fn key(&mut self, key: KeyEvent, cx: &mut Cx) {
        match key.code {
            KeyCode::Left | KeyCode::Char('p') | KeyCode::Backspace => self.step(-1, cx),
            KeyCode::Right | KeyCode::Char('n') | KeyCode::Char(' ') => self.step(1, cx),
            KeyCode::Home => self.jump(false, cx),
            KeyCode::End => self.jump(true, cx),
            KeyCode::Char('f') => {
                self.config.scale = cycle(&Scale::ALL, self.config.scale, 1);
                cx.save();
            }
            KeyCode::Char('w') => self.save_now(),
            _ => {}
        }
    }

    fn mouse(&mut self, m: &MouseEvent, _: (i64, i64), cx: &mut Cx) -> bool {
        if !self.config.picture_clicks {
            return false;
        }
        match m.kind {
            MouseEventKind::ScrollUp => self.step(-1, cx),
            MouseEventKind::ScrollDown => self.step(1, cx),
            _ => return false,
        }
        true
    }

    fn wake(&self) -> Option<Instant> {
        let note = self.note.as_ref().map(|(_, until)| *until);
        let frame = self.source().and_then(|s| s.due());
        match (note, frame) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn tick(&mut self, _: &mut Cx) {
        let now = Instant::now();
        if self.note.as_ref().is_some_and(|(_, until)| *until <= now) {
            self.note = None;
        }
        if let Some(Ok(s)) = self.loaded.as_mut().map(|l| &mut l.source) {
            s.advance(now);
        }
    }

    fn settings(&self, _panel: bool) -> Vec<Setting> {
        let mut out = vec![Setting::File];
        let mut look = self.config.draw.steps();
        // The rows Look's choice reveals go directly under it, before Palette.
        look.sort_by_key(|s| *s == look::Step::Palette);
        out.extend(look.into_iter().map(Setting::Look));
        out.extend([
            Setting::Scale,
            Setting::Arrows,
            Setting::PictureClicks,
            Setting::SaveHeading,
            Setting::SaveWidth,
            Setting::Background,
            Setting::Save,
        ]);
        out
    }

    fn row(&self, s: Setting) -> Row {
        let c = &self.config;
        let row = |label: &str, indent: bool, kind: Kind| Row {
            label: label.into(),
            indent,
            child: false,
            kind,
        };
        match s {
            Setting::File => row("File", false, Kind::Text(self.text(s))),
            Setting::Look(s) => {
                let mut row = c.draw.row(s);
                row.child = !matches!(s, look::Step::Look | look::Step::Palette);
                row
            }
            Setting::Scale => row("Scale", false, Kind::Value(c.scale.name().into())),
            Setting::Arrows => {
                let on = if c.arrows { "on" } else { "off" };
                row("Arrows", false, Kind::Value(on.into()))
            }
            Setting::PictureClicks => {
                let on = if c.picture_clicks { "step" } else { "ignored" };
                row("Picture clicks", false, Kind::Value(on.into()))
            }
            Setting::SaveHeading => row("Save", false, Kind::Heading),
            Setting::SaveWidth => row("Width", true, Kind::Value(c.save_width.name().into())),
            Setting::Background => row("Background", true, Kind::Value(c.background.name().into())),
            Setting::Save => row(
                "PNG",
                true,
                Kind::Action {
                    text: "[ save ]".into(),
                    enabled: self.album().is_some(),
                },
            ),
        }
    }

    fn change(&mut self, s: Setting, dir: i8, _: &mut Cx) {
        let c = &mut self.config;
        match s {
            Setting::Look(look::Step::Resolution) => {
                c.draw.change_dots(dir, &look::DOTS_ACROSS_FINE);
            }
            Setting::Look(s) => c.draw.change(s, dir, &Look::PICTURES, &Palette::ALL),
            Setting::Scale => c.scale = cycle(&Scale::ALL, c.scale, dir),
            Setting::Arrows => c.arrows = !c.arrows,
            Setting::PictureClicks => c.picture_clicks = !c.picture_clicks,
            Setting::SaveWidth => c.save_width = cycle(&SaveWidth::ALL, c.save_width, dir),
            Setting::Background => c.background = cycle(&Background::ALL, c.background, dir),
            Setting::File | Setting::SaveHeading | Setting::Save => {}
        }
    }

    fn press(&mut self, s: Setting, _: &mut Cx) {
        if s == Setting::Save {
            self.save_now();
        }
    }

    fn text(&self, s: Setting) -> String {
        match (s, &self.config.file) {
            (Setting::File, Some(f)) => save::tilde(f),
            _ => String::new(),
        }
    }

    fn set_text(&mut self, s: Setting, text: &str, _: &mut Cx) {
        if s != Setting::File {
            return;
        }
        let text = text.trim();
        self.config.file = (!text.is_empty()).then(|| expand(Path::new(text)));
        self.reopen();
    }
}

/// Tallest panel `Scale::Frame` makes, logical px; a taller picture narrows it instead.
const FRAME_MAX_H: f64 = 1200.0;

/// The panel size (logical px) whose inside has the shape of a `pic`-sized picture: the
/// width kept, in whole cells, and the height to match; too tall for `FRAME_MAX_H`, the
/// height is kept at that and the width narrows. `at`: the panel now; `grid`: its cells.
fn frame_fit(pic: (usize, usize), at: (u32, u32), grid: (u16, u16)) -> (u32, u32) {
    let (cols, rows) = (grid.0.max(3) as f64, grid.1.max(3) as f64);
    let (cw, ch) = (at.0 as f64 / cols, at.1 as f64 / rows);
    let tall = pic.1 as f64 / pic.0.max(1) as f64;
    let mut cols_in = cols - 2.0;
    let mut rows_in = (cols_in * cw * tall / ch).round().max(1.0);
    if (rows_in + 2.0) * ch > FRAME_MAX_H {
        rows_in = ((FRAME_MAX_H / ch).floor() - 2.0).max(1.0);
        cols_in = (rows_in * ch / tall / cw).round().max(1.0);
    }
    (
        (((cols_in + 2.0) * cw).round() as u32).max(MIN_SIZE.0),
        (((rows_in + 2.0) * ch).round() as u32).max(MIN_SIZE.1),
    )
}

fn cycle<T: Copy + PartialEq>(all: &[T], now: T, dir: i8) -> T {
    let i = all.iter().position(|&v| v == now).unwrap_or(0) as isize;
    all[(i + dir.signum() as isize).rem_euclid(all.len() as isize) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::tests::scratch;
    use rammi::host::Caps;
    use rammi::shell::Shell;
    use ratatui::crossterm::event::{KeyEventKind, KeyEventState, KeyModifiers};

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent {
            code: c,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    /// A folder with a few generated pictures: a red/blue split, a gradient, a grey.
    fn pictures(name: &str) -> PathBuf {
        let dir = scratch(name);
        image::RgbImage::from_fn(200, 100, |x, _| {
            if x < 100 {
                image::Rgb([255, 0, 0])
            } else {
                image::Rgb([0, 0, 255])
            }
        })
        .save(dir.join("a-split.png"))
        .unwrap();
        image::RgbImage::from_fn(64, 64, |x, y| {
            image::Rgb([(x * 4) as u8, (y * 4) as u8, 128])
        })
        .save(dir.join("b-gradient.png"))
        .unwrap();
        image::RgbImage::from_pixel(10, 10, image::Rgb([128, 128, 128]))
            .save(dir.join("c-grey.jpg"))
            .unwrap();
        dir
    }

    fn kitty() -> Host {
        Host::new(false, None, Caps::KITTY, &HostConfig::default())
    }

    fn viewer(file: Option<PathBuf>) -> Viewer {
        Viewer::new(Config {
            file,
            ..Config::default()
        })
    }

    #[test]
    fn without_kitty_graphics_it_says_so() {
        let dir = pictures("nographics");
        let tmux = Host::new(
            false,
            Some(Mux::Tmux),
            Caps::default(),
            &HostConfig::default(),
        );
        let mut sh = Shell::for_test(viewer(Some(dir.clone())), tmux, 40, 8, None);
        let text = sh.text();
        assert!(text.contains("No pictures inside"), "{text}");
        assert!(text.contains("tmux"), "{text}");
        sh.w.drawn(true, &mut sh.cx);
        assert!(!sh.cx.take_escapes().contains("_G"), "no picture sent");
        let plain = Shell::for_test(viewer(Some(dir)), Host::plain(), 80, 8, None).text();
        assert!(
            plain.contains("This terminal can't show pictures"),
            "{plain}"
        );
        assert_eq!(no_pictures(&kitty()), None);
    }

    #[test]
    fn with_no_file_it_says_how_to_pick_one() {
        let text = Shell::for_test(viewer(None), kitty(), 60, 8, None).text();
        assert!(text.contains("No picture yet"), "{text}");
        let gone = scratch("gone").join("gone.png");
        let text = Shell::for_test(viewer(Some(gone)), kitty(), 60, 8, None).text();
        assert!(text.contains("no such file"), "{text}");
    }

    #[test]
    fn in_kitty_it_sends_the_picture_once_and_names_it() {
        let dir = pictures("kitty");
        let mut sh = Shell::for_test(viewer(Some(dir)), kitty(), 40, 12, None);
        let text = sh.text();
        assert!(text.contains("a-split"), "{text}");
        assert!(text.contains("1/3"), "{text}");
        sh.w.drawn(true, &mut sh.cx);
        let sent = sh.cx.take_escapes();
        assert!(sent.contains("\x1b_Ga=T"), "a picture");
        assert!(
            sent.contains("c=38,r=10"),
            "stretched over the inside: {sent:?}"
        );
        sh.text();
        sh.w.drawn(true, &mut sh.cx);
        assert_eq!(
            sh.cx.take_escapes(),
            "",
            "the same picture isn't sent again"
        );
        // Settings without room for a preview hide it.
        sh.w.drawn(false, &mut sh.cx);
        assert!(sh.cx.take_escapes().contains("a=d"), "hidden");
    }

    #[test]
    fn nothing_to_show_leaves_the_bottom_edge_plain() {
        let mut sh = Shell::for_test(viewer(None), kitty(), 40, 12, None);
        let text = sh.text();
        let last = text.lines().last().unwrap();
        assert!(!last.contains('┘') && !last.contains('└'), "{text}");
    }

    #[test]
    fn the_name_sits_in_the_bottom_edge_left_of_the_count() {
        let dir = pictures("name");
        let mut sh = Shell::for_test(viewer(Some(dir)), kitty(), 48, 12, None);
        let text = sh.text();
        let (top, last) = (text.lines().next().unwrap(), text.lines().last().unwrap());
        assert!(
            top.starts_with("╭──────") && !top.contains(".png"),
            "{text}"
        );
        let chars: Vec<char> = last.chars().collect();
        let left = chars.iter().position(|&c| c == '◀').unwrap();
        let right = chars.iter().position(|&c| c == '▶').unwrap();
        let (before, after) = (left, chars.len() - 1 - right);
        assert!(
            last.starts_with("╰───┘a-split.png└") && before.abs_diff(after) <= 1,
            "the count sits in the middle: {text}"
        );
    }

    /// A left click at cell (`col`, `row`), through the shell like a real one.
    fn click_at(sh: &mut Shell<Viewer>, col: u16, row: u16) {
        let g = sh.cx.grid;
        let (column, row) = if sh.cx.host.caps.pixel_mouse {
            (col * g.cw as u16 + 1, row * g.ch as u16 + 1)
        } else {
            (col, row)
        };
        for kind in [
            MouseEventKind::Down(ratatui::crossterm::event::MouseButton::Left),
            MouseEventKind::Up(ratatui::crossterm::event::MouseButton::Left),
        ] {
            let m = MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            };
            sh.handle(rammi::shell::Msg::Input(
                ratatui::crossterm::event::Event::Mouse(m),
            ));
        }
    }

    #[test]
    fn the_picture_ignores_clicks_unless_picture_clicks_is_on() {
        let dir = pictures("clicks");
        let mut sh = Shell::for_test(viewer(Some(dir)), kitty(), 40, 12, None);
        let name = |sh: &Shell<Viewer>| source::name(sh.w.current().unwrap());
        assert!(!sh.w.config.picture_clicks, "off by default");
        assert_eq!(
            sh.w.row(Setting::PictureClicks).kind,
            Kind::Value("ignored".into())
        );
        let text = sh.text();
        click_at(&mut sh, 30, 5);
        click_at(&mut sh, 5, 5);
        assert_eq!(name(&sh), "a-split.png", "the picture ignores clicks");
        let wheel = MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 5,
            row: 5,
            modifiers: KeyModifiers::NONE,
        };
        assert!(!sh.w.mouse(&wheel, (50, 50), &mut sh.cx), "and the wheel");
        let last = text.lines().last().unwrap();
        let next = last.chars().position(|c| c == '▶').unwrap() as u16;
        click_at(&mut sh, next, 11);
        assert_eq!(name(&sh), "b-gradient.png", "the arrows still step");

        sh.w.change(Setting::PictureClicks, 1, &mut sh.cx);
        assert_eq!(
            sh.w.row(Setting::PictureClicks).kind,
            Kind::Value("step".into())
        );
        sh.text();
        click_at(&mut sh, 30, 5);
        assert_eq!(name(&sh), "c-grey.jpg", "on, the right half steps on");
    }

    #[test]
    fn arrows_sit_either_side_of_the_count_and_can_be_turned_off() {
        let dir = pictures("arrows");
        let mut sh = Shell::for_test(viewer(Some(dir)), kitty(), 40, 12, None);
        let text = sh.text();
        let last = text.lines().last().unwrap().to_string();
        assert!(last.contains("┘◀ 1/3 ▶└"), "{text}");
        sh.w.change(Setting::Arrows, 1, &mut sh.cx);
        assert!(!sh.w.config.arrows);
        let text = sh.text();
        let last = text.lines().last().unwrap();
        assert!(last.contains("┘1/3└") && !last.contains('◀'), "{text}");
    }

    #[test]
    fn the_frame_takes_the_pictures_shape() {
        // 10×20 px cells: a 2:1 picture keeps the width and asks for 12 rows inside.
        assert_eq!(frame_fit((200, 100), (480, 320), (48, 16)), (480, 280));
        // Too tall: the height stops at the limit and the width narrows to match.
        assert_eq!(frame_fit((100, 400), (480, 320), (48, 16)), (310, 1200));
        // Never below the smallest panel.
        assert_eq!(
            frame_fit((1000, 10), (480, 320), (48, 16)),
            (480, MIN_SIZE.1)
        );

        let dir = pictures("frame");
        let at = rammi::panel::Place {
            x: 0,
            y: 0,
            width: 480,
            height: 320,
        };
        let mut sh = Shell::for_test(viewer(Some(dir)), kitty(), 48, 16, Some(at));
        sh.w.config.scale = Scale::Frame;
        sh.text();
        sh.w.drawn(true, &mut sh.cx);
        assert_eq!(sh.w.panel_size(), Some((480, 280)), "a-split.png is 2:1");
        sh.w.config.scale = Scale::Fit;
        assert_eq!(sh.w.panel_size(), None, "only for frame");
    }

    #[test]
    fn keys_clicks_and_the_wheel_step_through_the_folder() {
        let dir = pictures("step");
        let mut sh = Shell::for_test(viewer(Some(dir.clone())), kitty(), 40, 12, None);
        sh.w.config.picture_clicks = true;
        let name = |sh: &Shell<Viewer>| source::name(sh.w.current().unwrap());
        sh.w.key(key(KeyCode::Right), &mut sh.cx);
        assert_eq!(name(&sh), "b-gradient.png");
        sh.w.key(key(KeyCode::Char('n')), &mut sh.cx);
        assert_eq!(name(&sh), "c-grey.jpg");
        sh.w.key(key(KeyCode::Char(' ')), &mut sh.cx);
        assert_eq!(name(&sh), "a-split.png", "round to the first");
        sh.w.key(key(KeyCode::End), &mut sh.cx);
        assert_eq!(name(&sh), "c-grey.jpg");
        sh.w.key(key(KeyCode::Home), &mut sh.cx);
        sh.w.key(key(KeyCode::Left), &mut sh.cx);
        assert_eq!(name(&sh), "c-grey.jpg");
        let click = Click {
            px: (0, 0),
            area: Rect::default(),
        };
        sh.w.act(Action::Previous, click, &mut sh.cx);
        assert_eq!(name(&sh), "b-gradient.png");
        let wheel = MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 5,
            row: 5,
            modifiers: KeyModifiers::NONE,
        };
        assert!(sh.w.mouse(&wheel, (50, 50), &mut sh.cx));
        assert_eq!(name(&sh), "c-grey.jpg");
        assert_eq!(
            sh.w.config.file.as_deref(),
            Some(dir.as_path()),
            "a folder stays the folder"
        );

        // Opened at a file, the config follows the steps.
        let mut v = viewer(Some(dir.join("b-gradient.png")));
        v.step(1, &mut sh.cx);
        assert_eq!(v.config.file, Some(dir.join("c-grey.jpg")));
    }

    #[test]
    fn the_original_palette_keeps_colors_and_amber_recolors() {
        let dir = pictures("palette");
        let mut v = viewer(Some(dir.join("a-split.png")));
        v.config.draw.look = Look::Pixels;
        v.config.draw.pixel = 1;
        let c = Colors::default().resolve();
        let (l, rgba) = v.picture_pixels((40, 40), true, &c).unwrap();
        assert_eq!((l.cols, l.rows), (40, 40));
        let at = |rgba: &[u8], x: usize, y: usize| rgba[4 * (y * l.w + x)..][..4].to_vec();
        assert_eq!(at(&rgba, 5, 20), [255, 0, 0, 255]);
        assert_eq!(at(&rgba, 35, 20), [0, 0, 255, 255]);
        assert_eq!(at(&rgba, 5, 2), [0, 0, 0, 0], "fitted: a band above");
        v.config.draw.palette = Palette::Amber;
        let (_, amber) = v.picture_pixels((40, 40), true, &c).unwrap();
        let red = rammi::color::gradient_at(&Palette::Amber.stops(&c), 54.0 / 255.0);
        assert_eq!(at(&amber, 5, 20), [red.0, red.1, red.2, 255]);
        v.config.scale = Scale::Fill;
        let (_, filled) = v.picture_pixels((40, 40), true, &c).unwrap();
        assert_eq!(at(&filled, 5, 2)[3], 255, "filled: no band");
    }

    #[test]
    fn the_preview_keeps_the_dot_spacing() {
        let dir = pictures("preview");
        let mut v = viewer(Some(dir.join("a-split.png")));
        v.config.draw.look = Look::Leds;
        v.config.draw.dots = 96;
        v.screen_px = Some((960, 600));
        let c = Colors::default().resolve();
        let (main, _) = v.picture_pixels((960, 600), true, &c).unwrap();
        let (preview, _) = v.picture_pixels((480, 400), false, &c).unwrap();
        assert_eq!((main.cols, preview.cols), (96, 48));
    }

    #[test]
    fn a_save_is_the_picture_at_the_save_width() {
        let dir = pictures("savejob");
        let mut v = viewer(Some(dir.join("a-split.png")));
        v.screen_px = Some((400, 400));
        let job = v.save_job().unwrap();
        assert_eq!(job.source, dir.join("a-split.png"));
        // 96 dots across a square box, the 2:1 picture 96×48 of them.
        assert_eq!((job.w, job.h), (1920, 960));
        assert!(job.rgba.chunks(4).all(|p| p[3] == 255), "on black");
        assert_eq!(&job.rgba[..4], [0, 0, 0, 255], "between dots");
        let middle = 4 * (10 * job.w + 10);
        assert_eq!(
            &job.rgba[middle..middle + 4],
            [255, 0, 0, 255],
            "a dot's middle"
        );

        v.config.background = Background::Transparent;
        v.config.save_width = SaveWidth::Panel;
        let job = v.save_job().unwrap();
        assert_eq!((job.w, job.h), (400, 200), "as big as on screen");
        assert_eq!(job.rgba[3], 0, "see-through between dots");

        v.config.draw.look = Look::Pixels;
        v.config.scale = Scale::Fill;
        v.config.save_width = SaveWidth::Uhd;
        let job = v.save_job().unwrap();
        assert_eq!((job.w, job.h), (3840, 3840), "filled: the box's shape");
        assert!(viewer(None).save_job().is_err());
    }

    #[test]
    fn saving_without_a_thread_writes_and_tells() {
        let dir = pictures("savenow");
        let mut v = viewer(Some(dir.join("c-grey.jpg")));
        v.screen_px = Some((200, 100));
        v.config.save_width = SaveWidth::Panel;
        // Into a scratch pictures folder.
        let out = dir.join("out");
        let job = v.save_job().unwrap();
        let p = save::write(&out, &job.source, job.w, job.h, job.rgba).unwrap();
        assert_eq!(p, out.join("c-grey.png"));
        v.saved(Ok(p));
        assert!(v.note().unwrap().starts_with("saved "));
        assert!(v.wake().is_some(), "the note goes away by itself");
        v.saved(Err("disk full".into()));
        assert_eq!(v.note(), Some("can't save: disk full"));
    }

    #[test]
    fn settings_rows() {
        let dir = pictures("rows");
        let mut v = viewer(Some(dir.clone()));
        let labels: Vec<String> = v
            .settings(true)
            .into_iter()
            .map(|s| v.row(s).label)
            .collect();
        assert_eq!(
            labels,
            [
                "File",
                "Look",
                "Resolution",
                "Dot size",
                "Palette",
                "Scale",
                "Arrows",
                "Picture clicks",
                "Save",
                "Width",
                "Background",
                "PNG"
            ]
        );
        assert_eq!(
            v.row(Setting::Look(look::Step::Palette)).kind,
            Kind::Value("original".into())
        );
        let children: Vec<String> = (v.settings(true).into_iter())
            .map(|s| v.row(s))
            .filter(|r| r.child)
            .map(|r| r.label)
            .collect();
        assert_eq!(children, ["Resolution", "Dot size"], "what Look reveals");
        let grid = rammi::term::Grid {
            cols: 40,
            rows: 12,
            cw: 10,
            ch: 22,
        };
        let mut cx = Cx::new(kitty(), grid, None);
        v.change(Setting::Look(look::Step::Look), 1, &mut cx);
        v.change(Setting::Look(look::Step::Look), 1, &mut cx);
        assert_eq!(
            v.config.draw.look,
            Look::Leds,
            "pictures only: leds and pixels"
        );
        for _ in 0..6 {
            v.change(Setting::Look(look::Step::Palette), 1, &mut cx);
        }
        assert_eq!(v.config.draw.palette, Palette::Original, "six palettes");
        v.change(Setting::SaveWidth, 1, &mut cx);
        assert_eq!(v.config.save_width, SaveWidth::Uhd);
        v.change(Setting::Background, 1, &mut cx);
        assert_eq!(v.config.background, Background::Transparent);
        assert!(
            !v.headless(Setting::Save),
            "saving needs the running viewer"
        );

        v.set_text(
            Setting::File,
            &dir.join("b-gradient.png").display().to_string(),
            &mut cx,
        );
        assert_eq!(v.current(), Some(dir.join("b-gradient.png").as_path()));
        v.set_text(Setting::File, "  ", &mut cx);
        assert_eq!(v.config.file, None);
        assert_eq!(v.text(Setting::File), "");
    }
}

//! omr on the rammi shell: the player state, its background threads, and what clicks, keys,
//! the wheel and settings do.

use std::sync::Arc;
use std::time::{Duration, Instant};

use rammi::colors::Names;
use rammi::image::Swap;
use rammi::list::Row;
use rammi::panel::Resize;
use rammi::shell::{Click, Cx, Draw, Tx, Widget};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

use crate::config::{ArtStyle, Config};
use crate::player::{self, Cmd, Meta};
use crate::settings::{self, Setting};
use crate::slider::{self, Slider};
use crate::{art, cava, sysvol, ui};

/// Players report a changed volume late; ignore their value this long after we set it.
const VOLUME_HOLD: Duration = Duration::from_millis(1500);
/// While dragging, tell the player at most this often (the slider itself updates at once).
const VOLUME_SEND_INTERVAL: Duration = Duration::from_millis(80);
/// Smallest panel draga may resize to, logical px.
const MIN_SIZE: (u32, u32) = (240, 60);

pub enum Msg {
    Bars(Vec<u16>),
    /// A fetched cover for this URL; `None` if it couldn't be loaded.
    Art(String, Option<Arc<art::Art>>),
    Meta(Meta),
    /// The system output volume, used when the player has none.
    SysVolume(Option<f64>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Previous,
    PlayPause,
    Next,
    /// Seek on the time track; the time block is this many cells wide.
    Seek(u16),
}

/// Image ids of the cover picture, used in turn (the slider's are 7 and 9).
const COVER_IDS: [u32; 2] = [8, 10];

/// What a cover picture shows: the cover, where, and how.
#[derive(Clone, PartialEq)]
struct CoverKey {
    art: usize,
    area: Rect,
    style: ArtStyle,
    dots: u16,
    cell: (i64, i64),
}

pub struct Omr {
    pub config: Config,
    pub meta: Meta,
    pub bars: Vec<u16>,
    /// The current track's cover, once loaded.
    pub art: Option<Arc<art::Art>>,
    art_loader: Option<art::Loader>,
    /// The cover URL last requested.
    art_requested: String,
    pub volume: Option<f64>,
    sys_volume: Option<f64>,
    tx: Option<Tx<Msg>>,
    cava: Option<cava::Cava>,
    /// Bar count and height range cava was started with.
    cava_shape: (usize, usize),
    /// Showing sample values (`Widget::sample`): nothing runs behind it.
    sampled: bool,
    dragging: bool,
    /// The press, while dragging with the pointer in cells.
    cell_drag: Option<slider::CellDrag>,
    volume_sent: Instant,
    volume_hold_until: Instant,
    /// The slider picture needs sending again.
    slider_dirty: bool,
    /// The main screen was shown at the last draw (the picture is only there).
    on_main: bool,
    /// The slider picture where the terminal shows pictures.
    slider_picture: Swap,
    /// Set while drawing: where the cover goes as a picture.
    pub cover: Option<Rect>,
    /// What the cover picture on screen shows, if one is.
    cover_sent: Option<CoverKey>,
    cover_picture: Swap,
    /// When the current title appeared; its scrolling starts from here.
    pub title_since: Instant,
    /// Set while drawing: the title doesn't fit and scrolls.
    pub title_scrolling: bool,
    next_step: Option<Instant>,
}

impl Omr {
    pub fn new(config: Config) -> Omr {
        let now = Instant::now();
        Omr {
            config,
            meta: Meta::default(),
            bars: Vec::new(),
            art: None,
            art_loader: None,
            art_requested: String::new(),
            volume: None,
            sys_volume: None,
            tx: None,
            cava: None,
            cava_shape: (0, 0),
            sampled: false,
            dragging: false,
            cell_drag: None,
            volume_sent: now,
            volume_hold_until: now,
            slider_dirty: true,
            on_main: false,
            slider_picture: slider::picture(),
            cover: None,
            cover_sent: None,
            cover_picture: Swap::new(COVER_IDS[0], COVER_IDS[1]),
            title_since: now,
            title_scrolling: false,
            next_step: None,
        }
    }

    /// Columns the cover takes (with its gap) in a `cols` × `rows` box; 0 when off or the
    /// box is too small.
    pub fn art_cells(&self, cols: u16, rows: u16) -> u16 {
        ui::art_cells(cols, rows, self.config.album_art.is_on())
    }

    /// (Re)start cava when the box needs a different bar count or height.
    pub fn fit_cava(&mut self, cols: u16, rows: u16) {
        let shape = ui::bar_shape(
            cols,
            rows,
            self.art_cells(cols, rows),
            self.config.bar_style,
        );
        if shape == self.cava_shape && self.cava.is_some() {
            return;
        }
        if self.sampled {
            // No cava: a fixed spectrum in the shape the options give.
            self.cava_shape = shape;
            self.bars = (0..shape.0)
                .map(|i| {
                    let x = i as f64;
                    let v = 0.55 + 0.3 * (x * 0.45).sin() + 0.15 * (x * 1.7 + 1.0).sin();
                    (v.clamp(0.05, 1.0) * shape.1 as f64) as u16
                })
                .collect();
            return;
        }
        let Some(tx) = &self.tx else { return };
        self.cava = None;
        self.bars.clear();
        self.cava_shape = shape;
        self.cava = Some(cava::start(shape.0, shape.1, tx.clone()));
    }

    fn request_art(&mut self) {
        let url = if self.config.album_art.is_on() {
            self.meta.art_url.clone()
        } else {
            String::new()
        };
        if url == self.art_requested {
            return;
        }
        self.art = None;
        if !url.is_empty()
            && let Some(l) = &self.art_loader
        {
            l.request(&url);
        }
        self.art_requested = url;
    }

    /// Show a reported volume, unless the slider is being dragged or was just set.
    fn show_volume(&mut self, v: Option<f64>) {
        if !self.dragging && Instant::now() >= self.volume_hold_until && v != self.volume {
            self.volume = v;
            self.slider_dirty = true;
        }
    }

    pub fn set_volume(&mut self, v: f64, send: bool) {
        let v = (v.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        self.volume = Some(v);
        self.slider_dirty = true;
        self.volume_hold_until = Instant::now() + VOLUME_HOLD;
        if send {
            self.volume_sent = Instant::now();
            if self.meta.volume.is_some() {
                player::command(Cmd::Volume(v));
            } else {
                sysvol::set(v);
            }
        }
    }

    /// One wheel notch or key press: up (`dir` 1) or down.
    fn step_volume(&mut self, dir: i8) {
        let step = self.config.volume_step as f64 / 100.0;
        if let Some(v) = self.volume {
            self.set_volume(v + step * dir as f64, true);
        }
    }

    fn end_drag(&mut self) {
        self.cell_drag = None;
        if std::mem::take(&mut self.dragging)
            && let Some(v) = self.volume
        {
            self.set_volume(v, true);
        }
    }

    /// A release with the pointer in cells: a click (still in the pressed cell) nudges
    /// the volume a step toward the clicked row.
    /// Show, replace or remove the cover picture to match the last draw.
    fn send_cover(&mut self, main: bool, cx: &mut Cx) {
        let want = match (main, self.cover, &self.art) {
            (true, Some(area), Some(art)) => Some(CoverKey {
                art: Arc::as_ptr(art) as usize,
                area,
                style: self.config.album_art,
                dots: self.config.cover_dots,
                cell: (cx.grid.cw, cx.grid.ch),
            }),
            _ => None,
        };
        if want == self.cover_sent {
            return;
        }
        match (&want, &self.art) {
            (Some(k), Some(art)) => {
                let (w, h) = (
                    k.area.width as usize * k.cell.0 as usize,
                    k.area.height as usize * k.cell.1 as usize,
                );
                let rgba = art.pixels(k.style, k.dots as usize, w, h);
                cx.escape(&self.cover_picture.show(k.area.x, k.area.y, w, h, &rgba));
            }
            _ => cx.escape(&self.cover_picture.hide()),
        }
        self.cover_sent = want;
    }

    /// Lock onto the shown player, or back to any player if locked.
    fn toggle_lock(&mut self, cx: &mut Cx) {
        let players = if settings::is_lock(&self.config.players) {
            "%any".to_string()
        } else if !self.meta.player.is_empty() {
            self.meta.player.clone()
        } else {
            return;
        };
        self.config.players = players;
        player::set_players(&self.config.players);
        cx.save();
    }

    fn end_cell_press(&mut self, px: (i64, i64), cx: &Cx) {
        let click = self.cell_drag.as_ref().is_some_and(|d| !d.moved());
        if click && let Some(v) = self.volume {
            self.cell_drag = None;
            self.dragging = false;
            self.step_volume(slider::nudge(&cx.grid, cx.grid.cell(px).y, v));
        } else {
            self.end_drag();
        }
    }
}

impl Widget for Omr {
    type Msg = Msg;
    type Action = Action;
    type Setting = Setting;

    const NAMES: Names = settings::NAMES;
    const BIG_ICONS: bool = true;

    rammi::config_plumbing!();

    fn resize(&self) -> Option<Resize> {
        Some(Resize {
            min: MIN_SIZE,
            step: None,
        })
    }

    fn start(&mut self, tx: Tx<Msg>) {
        player::set_players(&self.config.players);
        self.art_loader = Some(art::Loader::start(tx.clone()));
        player::watch(tx.clone());
        sysvol::watch(tx.clone());
        self.tx = Some(tx);
    }

    fn sample(&mut self) {
        self.sampled = true;
        self.meta = Meta {
            title: "Night Drive – Coastline".into(),
            playing: true,
            has_player: true,
            pos: 83,
            len: 214,
            volume: Some(0.6),
            player: "player".into(),
            players: vec!["player".into()],
            ..Meta::default()
        };
        self.volume = Some(0.6);
        if self.config.album_art.is_on() {
            self.art = Some(Arc::new(art::still()));
        }
    }

    fn handle(&mut self, msg: Msg, _cx: &mut Cx) {
        match msg {
            Msg::Bars(values) => self.bars = values,
            Msg::Art(url, art) => {
                if url == self.meta.art_url {
                    self.art = art;
                }
            }
            Msg::SysVolume(v) => {
                self.sys_volume = v;
                self.show_volume(self.meta.volume.or(v));
            }
            Msg::Meta(meta) => {
                self.show_volume(meta.volume.or(self.sys_volume));
                if meta.title != self.meta.title {
                    self.title_since = Instant::now();
                }
                self.meta = meta;
                self.request_art();
            }
        }
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, Action>) {
        self.fit_cava(area.width, area.height);
        ui::draw(self, buf, area, d);
        self.next_step = self
            .title_scrolling
            .then(|| Instant::now() + ui::SCROLL_STEP);
    }

    fn drawn(&mut self, main: bool, cx: &mut Cx) {
        if !cx.host.caps.graphics {
            return;
        }
        self.send_cover(main, cx);
        if main != self.on_main {
            self.on_main = main;
            self.slider_dirty = true;
        }
        if !std::mem::take(&mut self.slider_dirty) {
            return;
        }
        let accent = self.config.colors.resolve().accent;
        let image = match (main, self.volume) {
            (true, Some(v)) => cx.grid.image(v, accent, &mut self.slider_picture),
            _ => self.slider_picture.hide(),
        };
        cx.escape(&image);
    }

    fn act(&mut self, action: Action, click: Click, cx: &mut Cx) {
        match action {
            Action::Previous => player::command(Cmd::Previous),
            Action::PlayPause => player::command(Cmd::PlayPause),
            Action::Next => player::command(Cmd::Next),
            Action::Seek(block) => {
                // The block's center lands on the click.
                let cw = cx.grid.cw as f64;
                let area = click.area;
                let travel = (area.width.saturating_sub(block) as f64 * cw).max(1.0);
                let from = (area.x as f64 + block as f64 / 2.0) * cw;
                let f = ((click.px.0 as f64 - from) / travel).clamp(0.0, 1.0);
                player::command(Cmd::SeekTo(f * self.meta.len as f64));
            }
        }
    }

    fn key(&mut self, key: KeyEvent, cx: &mut Cx) {
        match key.code {
            KeyCode::Char('l') => self.toggle_lock(cx),
            KeyCode::Char(' ') | KeyCode::Enter => player::command(Cmd::PlayPause),
            KeyCode::Left | KeyCode::Char('p') => player::command(Cmd::Previous),
            KeyCode::Right | KeyCode::Char('n') => player::command(Cmd::Next),
            KeyCode::Up | KeyCode::Char('+' | '=') => self.step_volume(1),
            KeyCode::Down | KeyCode::Char('-') => self.step_volume(-1),
            _ => {}
        }
    }

    fn mouse(&mut self, m: &MouseEvent, px: (i64, i64), cx: &mut Cx) -> bool {
        let on_slider = self.volume.is_some() && cx.grid.hit(px.0, px.1);
        match m.kind {
            MouseEventKind::Down(button) => {
                // A drag whose release happened outside the panel never got its Up.
                self.end_drag();
                if button == MouseButton::Left
                    && on_slider
                    && let Some(v) = self.volume
                {
                    self.dragging = true;
                    if cx.host.caps.pixel_mouse {
                        self.set_volume(cx.grid.volume_at(px.1), true);
                    } else {
                        self.cell_drag = Some(slider::CellDrag::new(cx.grid.cell(px), v));
                    }
                    return true;
                }
                false
            }
            MouseEventKind::Drag(MouseButton::Left) if self.dragging => {
                let v = match &mut self.cell_drag {
                    Some(d) => d.volume_at(cx.grid.cell(px), &cx.grid),
                    None => Some(cx.grid.volume_at(px.1)),
                };
                if let Some(v) = v {
                    let send = self.volume_sent.elapsed() > VOLUME_SEND_INTERVAL;
                    self.set_volume(v, send);
                }
                true
            }
            MouseEventKind::Up(_) if self.dragging => {
                self.end_cell_press(px, cx);
                true
            }
            MouseEventKind::ScrollUp => {
                self.step_volume(1);
                true
            }
            MouseEventKind::ScrollDown => {
                self.step_volume(-1);
                true
            }
            _ => false,
        }
    }

    fn wake(&self) -> Option<Instant> {
        self.next_step
    }

    fn resized(&mut self, _cx: &mut Cx) {
        self.slider_dirty = true;
    }

    fn clear(&self) -> String {
        let mut out = String::new();
        out += &self.slider_picture.clear();
        out += &self.cover_picture.clear();
        out
    }

    fn settings(&self, _panel: bool) -> Vec<Setting> {
        settings::shown(&self.config)
    }

    fn row(&self, s: Setting) -> Row {
        s.row(&self.config, &self.meta.players)
    }

    fn change(&mut self, s: Setting, dir: i8, _cx: &mut Cx) {
        s.change(&mut self.config, dir, &self.meta.players);
        player::set_players(&self.config.players);
        self.request_art();
        self.slider_dirty = true;
    }

    fn colors_changed(&mut self, _cx: &mut Cx) {
        self.slider_dirty = true;
    }
}

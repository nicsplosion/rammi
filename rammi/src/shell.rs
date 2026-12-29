//! The app runtime the rammi widgets share: one event loop over a channel, the settings
//! screen (the widget's rows, then the Colors group), the color picker, text rows edited in
//! place, the `≡` button (click for settings, hold to move), draga, the kitty panel, keys,
//! and saving. A widget implements `Widget`: its own drawing, clicks, settings rows and
//! background work.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::{DefaultTerminal, Frame};

use crate::chip;
use crate::color::{self, Rgb};
use crate::colors::{ColorRow, ColorSlot, Colors, Names, Resolved, color_rows, editor_color_rows};
use crate::frame::{self, CLOSE, FrameMode, GRIP, GRIP_NAME, MENU, Styles};
use crate::hold::Hold;
use crate::host::{Host, HostConfig};
use crate::hud::{self, FrameStyle, Spacing, StyleRow};
use crate::list::{self, Kind, Row};
use crate::panel::{self, Panel, Place, Resize, Size};
use crate::picker::{self, Picker};
use crate::shaders;
use crate::term::Grid;
use crate::textfield::{self, TextField};

pub mod serve;
pub use serve::serve;

/// kitty picture ids for the solid buttons, kept clear of the widgets' own.
const CHIP_IDS: u32 = 0x7ffe_0001;
/// The buttons are white on black whatever the theme. Not `color::FILL`, which the panel
/// makes translucent.
const CHIP_BG: Rgb = (0, 0, 0);
const CHIP_FG: Rgb = (0xff, 0xff, 0xff);

/// A solid button as shown: its cell, icon and colors.
#[derive(Clone, Copy, PartialEq)]
struct Chip {
    at: Rect,
    icon: chip::Icon,
    bg: Rgb,
    fg: Rgb,
}

/// The `Widget` methods that only point at `self.config`: its `colors`, `frame`,
/// `frame_style`, `panel` and `host` fields and its `save(&Path)`. Use inside
/// `impl Widget for …`.
#[macro_export]
macro_rules! config_plumbing {
    () => {
        fn colors(&self) -> &$crate::colors::Colors {
            &self.config.colors
        }

        fn colors_mut(&mut self) -> &mut $crate::colors::Colors {
            &mut self.config.colors
        }

        fn frame(&self) -> $crate::frame::FrameMode {
            self.config.frame
        }

        fn frame_mut(&mut self) -> &mut $crate::frame::FrameMode {
            &mut self.config.frame
        }

        fn frame_style(&self) -> Option<$crate::hud::FrameStyle> {
            Some(self.config.frame_style)
        }

        fn frame_style_mut(&mut self) -> Option<&mut $crate::hud::FrameStyle> {
            Some(&mut self.config.frame_style)
        }

        fn panel(&self) -> &$crate::panel::Panel {
            &self.config.panel
        }

        fn panel_mut(&mut self) -> &mut $crate::panel::Panel {
            &mut self.config.panel
        }

        fn host_config(&self) -> $crate::host::HostConfig {
            self.config.host
        }

        fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
            self.config.save(path)
        }
    };
}

pub trait Widget {
    /// Messages from the widget's background threads.
    type Msg: Send + 'static;
    /// What a click on one of the widget's areas does.
    type Action: Copy;
    /// One of the widget's settings rows.
    type Setting: Copy + PartialEq;

    /// The user asked to close it (`q`, Ctrl+C, `✖`): false keeps it open, e.g. to warn of
    /// something unsaved first.
    fn closing(&mut self, _cx: &mut Cx) -> bool {
        true
    }

    /// What the settings call the accent and the gradient.
    const NAMES: Names;
    /// Double-size ✔ ✖ in the picker, where the terminal can draw them.
    const BIG_ICONS: bool = false;
    /// The settings are the app (the editor): the shell shows them from the
    /// start and never the main screen, with no `≡` or screen name, the Colors group
    /// (`editor_colors`) and no Frame rows; `preview` fills the space beside them. `draw`
    /// isn't called.
    const EDITOR: bool = false;

    /// An `EDITOR`'s Colors group: after how many of its own rows it comes (`Some(0)`, the
    /// default: first), or `None` to leave it out (a page that edits something else).
    fn editor_colors(&self) -> Option<usize> {
        Some(0)
    }

    fn colors(&self) -> &Colors;
    fn colors_mut(&mut self) -> &mut Colors;
    /// Whether the box is drawn (the shell's Frame row; `frame` in the config).
    fn frame(&self) -> FrameMode;
    fn frame_mut(&mut self) -> &mut FrameMode;
    /// The frame's HUD details (`hud::FrameStyle`, `frame_style` in the config): the rows
    /// under Frame. `None`: the widget doesn't keep them (they stay off).
    fn frame_style(&self) -> Option<FrameStyle> {
        None
    }
    fn frame_style_mut(&mut self) -> Option<&mut FrameStyle> {
        None
    }
    /// Live text for the bottom right corner of the frame (a timecode, a sample count),
    /// drawn where that stretch of the edge is free when the Readout row (under Frame) is on.
    /// `Some` also puts that row in the settings.
    fn readout(&self) -> Option<String> {
        None
    }
    /// Where the edge ticks and the grid's dots fall for the main screen in `area`, to line
    /// them up with the widget's axes.
    fn ticks(&self, _area: Rect) -> Spacing {
        Spacing::default()
    }
    fn panel(&self) -> &Panel;
    fn panel_mut(&mut self) -> &mut Panel;
    fn host_config(&self) -> HostConfig;
    fn save(&self, path: &Path) -> io::Result<()>;

    /// How draga may resize the panel; `None` moves it only.
    fn resize(&self) -> Option<Resize> {
        None
    }

    /// The panel size the widget wants (logical px), for widgets sized by presets.
    fn panel_size(&self) -> Option<(u32, u32)> {
        None
    }

    /// Start background work; messages sent on `tx` come back through `handle`.
    fn start(&mut self, _tx: Tx<Self::Msg>) {}

    /// Fills the widget with sample values in place of what its background work would
    /// bring: `--sample` (`cli::sampling`, for screenshots and demos) and `serve`'s `view`.
    /// Called once, on a widget that is never started.
    fn sample(&mut self) {}

    fn handle(&mut self, msg: Self::Msg, cx: &mut Cx);

    /// Draws the main screen into `area` (the whole terminal), frame included. The shell
    /// draws `≡` just inside the top left corner afterwards, while the pointer is near it.
    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, Self::Action>);

    /// While settings are shown, draws a live view into `area`, the empty middle between
    /// the labels and the values (`list::free_area`), each frame. Returns false to leave it
    /// empty (the default). A pure drawing hook: the shell may skip it (no room, a picker
    /// open, settings built without drawing), so keep state changes out of it. A picture
    /// for `area` is sent from `drawn` as usual.
    fn preview(&mut self, _buf: &mut Buffer, _area: Rect, _d: &mut Draw<'_, Self::Action>) -> bool {
        false
    }

    /// After each draw; `main` is false while settings are shown. For pictures sent
    /// outside Ratatui.
    fn drawn(&mut self, _main: bool, _cx: &mut Cx) {}

    /// A left click on an area recorded with `Draw::hit`.
    fn act(&mut self, action: Self::Action, click: Click, cx: &mut Cx);

    /// A key on the main screen the shell doesn't use (`q`, Ctrl+C, `s`, Tab); while
    /// `typing`, every key but Ctrl+C.
    fn key(&mut self, _key: KeyEvent, _cx: &mut Cx) {}

    /// The widget has its own text field open on the main screen: keys go to `key` (the
    /// shell's `q`, `s` and Tab are letters then) and pastes to `paste`. Ask for keyboard
    /// focus with `Cx::keyboard`.
    fn typing(&self) -> bool {
        false
    }

    /// Pasted text while `typing`.
    fn paste(&mut self, _text: &str, _cx: &mut Cx) {}

    /// Keyboard focus came or went (a panel gets it on a click once `Cx::keyboard` allows
    /// it), e.g. to show a text field's cursor only while typing reaches it.
    fn focus(&mut self, _on: bool) {}

    /// Any mouse event on the main screen, before the shell's own handling; return `true`
    /// to take it (drags, the wheel).
    fn mouse(&mut self, _m: &MouseEvent, _px: (i64, i64), _cx: &mut Cx) -> bool {
        false
    }

    /// When to redraw (and call `tick`) next without input.
    fn wake(&self) -> Option<Instant> {
        None
    }

    fn tick(&mut self, _cx: &mut Cx) {}

    /// The terminal changed size; `cx.grid` is new.
    fn resized(&mut self, _cx: &mut Cx) {}

    /// Escape codes that remove the widget's pictures, sent on exit.
    fn clear(&self) -> String {
        String::new()
    }

    /// The widget's settings rows in order; `panel`: running in its kitty panel.
    fn settings(&self, panel: bool) -> Vec<Self::Setting>;
    fn row(&self, s: Self::Setting) -> Row;
    /// ◀ ▶ on a value row. The shell saves afterwards.
    fn change(&mut self, s: Self::Setting, dir: i8, cx: &mut Cx);

    /// In how many columns the settings' groups are laid out (`list::draw_columns`), where
    /// there is the width for it; the live view (`preview`) then gets the room under them.
    /// 1: one list, the view beside it.
    fn columns(&self) -> u16 {
        1
    }

    /// A click on an action row, on an entry's label, or on a swatch of one of the
    /// widget's own rows (`Kind::Gradient`, `Kind::Swatches`).
    fn press(&mut self, _s: Self::Setting, _cx: &mut Cx) {}

    /// A click on an entry row's second button (`list::Kind::Entry`'s `remove`).
    fn remove(&mut self, _s: Self::Setting, _cx: &mut Cx) {}

    /// A text row's current text.
    fn text(&self, _s: Self::Setting) -> String {
        String::new()
    }

    /// A text row was edited. The shell saves afterwards.
    fn set_text(&mut self, _s: Self::Setting, _text: &str, _cx: &mut Cx) {}

    /// A color changed in the Colors group or the picker.
    fn colors_changed(&mut self, _cx: &mut Cx) {}

    /// Whether row `s` works without the running widget, from another program
    /// (`serve`, `--settings-serve`): the widget is built from its config but never
    /// started, drawn or given a terminal. Default: every row but actions, which act on
    /// what the running widget is doing (fetch now, open the shown item).
    fn headless(&self, s: Self::Setting) -> bool {
        !matches!(self.row(s).kind, Kind::Action { .. })
    }
}

pub enum Msg<M> {
    Input(Event),
    /// draga closed: the panel's new place, `None` if cancelled, or why it couldn't run.
    Placed(Result<Option<Place>, String>),
    App(M),
    /// Close the app to be started again (the screens changed: the panel's service starts
    /// it in the right place).
    Restart,
    /// Show the settings screen, as a click on `≡` would (`OPEN_SETTINGS`, sent by another
    /// program such as a settings panel).
    OpenSettings,
    /// Read the config files again and take their colors, and a panel their look
    /// (`RELOAD_PANEL`).
    ReloadPanel,
}

/// The signal that opens a running widget's settings screen from outside (`kill -USR1
/// <pid>`): the widget's own process, the one started `--in-panel`, never its kitty, which
/// reloads its config on SIGUSR1.
pub const OPEN_SETTINGS: i32 = signal_hook::consts::SIGUSR1;

/// The signal that tells a running widget its config files changed (`kill -USR2 <pid>`, the
/// same process as `OPEN_SETTINGS`): it reads rammi.toml's themes and its file over rammi.toml
/// again and takes the colors, and in a panel `[panel]`'s look keys (`panel::LOOK_KEYS`) at
/// once with `panel::apply`. In a terminal or pane only the colors change.
pub const RELOAD_PANEL: i32 = signal_hook::consts::SIGUSR2;

/// A word in `ask_path(pid)` turns the next `OPEN_SETTINGS` into another request: the
/// asking program writes the file, then sends the signal. This one starts a move of the
/// widget's panel with draga, as its grip does. A widget built before this opens its settings.
pub const ASK_MOVE: &str = "move";
/// Starts a move in which the panel follows the pointer and a click drops it: the first
/// placing of a panel just opened.
pub const ASK_PLACE: &str = "place";
/// Ends the widget as closing it from its own panel does (it stays closed).
pub const ASK_CLOSE: &str = "close";
/// Ends the widget to be started again (`Ended::Restart`): a panel's launcher runs the
/// program afresh, so the config and its saved place are read again, in the same place.
pub const ASK_RESTART: &str = "restart";
/// Starts the widget again where it is (`Ended::Reload`), so its whole config is read
/// again without its panel or pane closing: for a change made to its file from outside
/// that `RELOAD_PANEL` doesn't cover.
pub const ASK_RELOAD: &str = "reload";
/// Before a tab: one of the widget's own settings rows is worked as its settings screen
/// would, so the change shows at once: `row<TAB>label<TAB>nth<TAB>op<TAB>argument`, with
/// `nth` the row's place among those of that label, and `op` one of `change` (argument: 1
/// or -1), `press`, `text` (argument: the text). A row it doesn't have ends in `ASK_RELOAD`.
pub const ASK_ROW: &str = "row";
/// Shows which one this is: its whole frame lights up and fades back over `MARK_FOR`, even
/// where the Frame setting hides it. For an editor with several of a kind to choose from.
/// A widget built before this opens its settings.
pub const ASK_MARK: &str = "mark";
/// How long `ASK_MARK`'s highlight takes to fade.
pub const MARK_FOR: Duration = Duration::from_millis(1800);
/// The highlight's redraws while it fades.
const MARK_STEP: Duration = Duration::from_millis(60);
/// Set for the copy `Ended::Reload` starts: in a panel it sends its look to kitty, which
/// still has the one it opened with.
pub const RELOADED_ENV: &str = "RAMMI_RELOADED";

static SAMPLING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Has `run` call `Widget::sample` in place of `Widget::start`: made-up values, nothing
/// read or fetched (`cli`'s `--sample`).
pub fn set_sampling(on: bool) {
    SAMPLING.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the widget shows sample values (`set_sampling`).
pub fn sampling() -> bool {
    SAMPLING.load(std::sync::atomic::Ordering::Relaxed)
}

/// Where a request for the widget running as `pid` is left (`ASK_MOVE`).
pub fn ask_path(pid: u32) -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("rammi")
        .join(format!("ask-{pid}"))
}

/// Sends `Msg::OpenSettings` for each `OPEN_SETTINGS` signal and `Msg::ReloadPanel` for each
/// `RELOAD_PANEL` on `tx`, from a thread of its own, so the event loop wakes for them even
/// with nothing else to do.
fn watch_signals<M: Send + 'static>(tx: mpsc::Sender<Msg<M>>) -> io::Result<()> {
    let mut signals = signal_hook::iterator::Signals::new([OPEN_SETTINGS, RELOAD_PANEL])?;
    thread::spawn(move || {
        for sig in signals.forever() {
            let msg = if sig == RELOAD_PANEL {
                Msg::ReloadPanel
            } else {
                Msg::OpenSettings
            };
            if tx.send(msg).is_err() {
                break;
            }
        }
    });
    Ok(())
}

/// How `run` ended: closed by the user, closed to be started again, or to be started
/// again in place (the same panel or pane; `cli::run` does it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ended {
    Closed,
    Restart,
    Reload,
}

impl Ended {
    /// 0 for a close; 75 (EX_TEMPFAIL) for a restart.
    pub fn code(self) -> std::process::ExitCode {
        match self {
            Ended::Closed => std::process::ExitCode::SUCCESS,
            Ended::Restart | Ended::Reload => std::process::ExitCode::from(75),
        }
    }
}

/// Sends a widget's messages to the event loop.
pub struct Tx<M>(mpsc::Sender<Msg<M>>);

impl<M> Clone for Tx<M> {
    fn clone(&self) -> Self {
        Tx(self.0.clone())
    }
}

impl<M> Tx<M> {
    /// `false` once the app is closing.
    pub fn send(&self, m: M) -> bool {
        self.0.send(Msg::App(m)).is_ok()
    }
}

/// What a widget sees of the shell, and asks of it.
pub struct Cx {
    pub host: Host,
    pub grid: Grid,
    /// The panel's place when running in one (logical px).
    pub panel: Option<Place>,
    escapes: String,
    save: bool,
    fit: bool,
}

impl Cx {
    pub fn new(host: Host, grid: Grid, panel: Option<Place>) -> Cx {
        Cx {
            host,
            grid,
            panel,
            escapes: String::new(),
            save: false,
            fit: false,
        }
    }

    /// Escape codes to send after the next draw.
    pub fn escape(&mut self, s: &str) {
        self.escapes.push_str(s);
    }

    /// Save the config once this event is handled.
    pub fn save(&mut self) {
        self.save = true;
    }

    /// The widget's `panel_size` changed: resize the panel to it (and save).
    pub fn fit_panel(&mut self) {
        self.fit = true;
    }

    /// Lets the panel take keyboard focus on the next click (`on`), or gives it back; a
    /// terminal has it already.
    pub fn keyboard(&mut self, on: bool) {
        if self.panel.is_some() {
            self.escapes.push_str(&panel::keyboard(on));
        }
    }

    pub fn take_escapes(&mut self) -> String {
        std::mem::take(&mut self.escapes)
    }
}

/// Drawing the main screen.
pub struct Draw<'a, A> {
    pub styles: &'a Styles,
    pub colors: &'a Resolved,
    pub cx: &'a mut Cx,
    hits: &'a mut Vec<(Rect, Target<A>)>,
    style: FrameStyle,
    spacing: Spacing,
    /// The frame's area: what the ticks and the grid count from.
    frame: Rect,
}

impl<A> Draw<'_, A> {
    /// The frame's HUD details as set.
    pub fn frame_style(&self) -> FrameStyle {
        self.style
    }

    /// Where the ticks fall (`Widget::ticks`); also the grid's spacing.
    pub fn spacing(&self) -> Spacing {
        self.spacing
    }

    /// The faint dotted grid in `area`'s blank cells if Grid is on, in line with the ticks.
    /// Call it after drawing the graph there.
    pub fn grid(&self, buf: &mut Buffer, area: Rect) {
        if self.style.grid {
            hud::grid(buf, area, self.frame, self.spacing, self.colors.border);
        }
    }

    /// A clickable area, in cells; later areas win where they overlap.
    pub fn hit(&mut self, area: Rect, action: A) {
        self.hits.push((area, Target::App(action)));
    }
}

/// Where a click landed: the pointer in px and the area it hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Click {
    pub px: (i64, i64),
    pub area: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target<A> {
    Menu,
    /// The move button: draga.
    Move,
    /// The close button: ends the panel.
    Close,
    App(A),
    List(list::Hit),
    Picker(picker::Hit),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Main,
    Settings,
}

/// A settings row: the shell's Position row, the widget's, or the Colors group.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item<S> {
    Position,
    App(S),
    Frame,
    /// A HUD detail under Frame.
    Style(StyleRow),
    Color(ColorRow),
}

pub struct Shell<W: Widget> {
    pub w: W,
    pub cx: Cx,
    pub screen: Screen,
    pub config_path: PathBuf,
    hits: Vec<(Rect, Target<W::Action>)>,
    scroll: usize,
    pub selected: Option<usize>,
    pub picking: Option<(ColorRow, Picker)>,
    /// The area last clicked; `None` after a key. A picker opened by it shows beside it.
    clicked: Option<Rect>,
    /// Why the last save of the config failed; shown on the bottom edge until one works.
    save_error: Option<String>,
    /// The swatch that opened the picker, when a click did.
    picker_at: Option<Rect>,
    pub editing: Option<(W::Setting, TextField)>,
    pub moving: bool,
    /// Set by `for_test`: a move is marked as started without running draga, which would
    /// open on the desktop of whoever runs the tests.
    dry_moves: bool,
    /// Why the last move couldn't start draga; shown on the Position row.
    move_error: Option<String>,
    pressed: Option<Hold>,
    tx: mpsc::Sender<Msg<W::Msg>>,
    pub quit: bool,
    /// The app quits to be started again (`Ended::Restart`).
    pub restart: bool,
    /// The app quits to be started again in place (`Ended::Reload`).
    pub reload: bool,
    /// The cells the panel was last trimmed to (`snap_panel`).
    snapped: Option<(u16, u16)>,
    /// The panel's place as last recorded for the other panels (`record_place`).
    recorded: Option<Place>,
    /// When the pointer was last seen in the top left corner, where it shows `≡`.
    hover: Option<Instant>,
    /// When `ASK_MARK` came, while its highlight fades.
    marked: Option<Instant>,
    /// The solid buttons shown as pictures (kitty), to replace or delete as they change.
    chips: Vec<Chip>,
    /// The button under the pointer, which then shows its name beside it.
    over: Option<chip::Icon>,
    /// Where the buttons went on the last frame drawn (`frame::buttons`).
    buttons: Option<frame::Buttons>,
    /// The widget's own `─┐title┌` from its last main screen, kept in place on the settings
    /// screen (`frame::left_title`).
    title: Vec<(u16, ratatui::buffer::Cell)>,
    /// The area last drawn.
    area: Rect,
    /// The last input changed nothing to draw (a pointer move away from the corner).
    pub quiet: bool,
}

/// How long `≡` stays after the pointer was last seen near it: the pointer leaving the
/// window sends nothing, so it can't wait for that.
const HOVER_HOLD: Duration = Duration::from_secs(4);

/// Runs `w` until it quits: in its kitty panel at `panel` (started with `--in-panel`), or
/// in whatever terminal this is.
pub fn run<W: Widget>(w: W, config_path: PathBuf, panel: Option<Place>) -> io::Result<Ended> {
    // The probe needs raw mode and draws on the alternate screen, both from `init`.
    let mut terminal = ratatui::init();
    let host = match panel {
        Some(_) => Host::panel(&w.host_config()),
        None => Host::detect(&w.host_config()),
    };
    crate::image::use_shared_memory(host.caps.graphics && host.caps.shm);
    let result = event_loop(&mut terminal, w, host, config_path, panel);
    ratatui::restore();
    crate::image::clean_shared_memory();
    if panel.is_some() {
        crate::panel::forget_place();
    }
    if let (Ok(ended @ (Ended::Closed | Ended::Restart)), Some(file), true) = (
        &result,
        std::env::var_os(crate::panel::ENDED_ENV),
        panel.is_some(),
    ) {
        // Read by `panel::exec`, which waits for kitty. Unwritten, it counts as a crash.
        let _ = std::fs::write(
            file,
            match ended {
                Ended::Closed => "closed",
                _ => "restart",
            },
        );
    }
    result
}

fn event_loop<W: Widget>(
    terminal: &mut DefaultTerminal,
    w: W,
    host: Host,
    config_path: PathBuf,
    panel: Option<Place>,
) -> io::Result<Ended> {
    let mut out = io::stdout();
    write!(out, "{}", host.input_on())?;
    out.flush()?;
    let (tx, rx) = mpsc::channel();
    let mut sh = Shell::new(
        w,
        Cx::new(host, Grid::measure()?, panel),
        config_path,
        tx.clone(),
    );
    let input = tx.clone();
    thread::spawn(move || {
        while let Ok(ev) = event::read() {
            if input.send(Msg::Input(ev)).is_err() {
                break;
            }
        }
    });
    // The shaders need the screen's scale, known only in here; without any, the panel
    // already opened with the rest of its look.
    let reloaded = std::env::var_os(RELOADED_ENV).is_some();
    if panel.is_some() && (reloaded || sh.w.panel().shaded()) {
        sh.apply_look();
    }
    // The config may put it elsewhere, or at another size, than the panel it is still in.
    // At another size it is trimmed once that size arrives, not to the one it has now.
    let mut sized = false;
    if let (true, Some(at)) = (reloaded, panel) {
        sh.cx.escapes.push_str(&panel::move_to(at.x, at.y));
        let cells = panel::cells_in(sh.w.panel().font_size, at.width, at.height);
        if cells != (sh.cx.grid.cols, sh.cx.grid.rows) {
            sh.cx
                .escapes
                .push_str(&panel::resize(Size::Px(at.width, at.height)));
            sized = true;
        }
    }
    if !sized {
        sh.snap_panel();
    }
    if panel.is_some() && !sh.w.panel().places.is_empty() {
        watch_screens(sh.w.panel().clone(), tx.clone());
    }
    // Without it the signals' default ends the program, so a failure here only means
    // settings can't be opened, nor the look reloaded, from outside.
    let _ = watch_signals(tx.clone());
    if sampling() {
        sh.w.sample();
    } else {
        sh.w.start(Tx(tx));
    }
    let result = (|| {
        while !sh.quit {
            sh.record_place();
            // A pointer move that changed nothing skips the frame (and the widget's pictures).
            if !sh.quiet {
                terminal.draw(|f| sh.draw(f))?;
                sh.drawn();
            }
            let escapes = sh.cx.take_escapes();
            if !escapes.is_empty() {
                out.write_all(escapes.as_bytes())?;
                out.flush()?;
            }
            let msg = match sh.wait(Instant::now()) {
                Some(d) => match rx.recv_timeout(d) {
                    Ok(m) => m,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        sh.quiet = false;
                        sh.tick(Instant::now());
                        continue;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                },
                None => match rx.recv() {
                    Ok(m) => m,
                    Err(_) => break,
                },
            };
            sh.handle(msg);
            let mut quiet = sh.quiet;
            for m in rx.try_iter() {
                sh.handle(m);
                quiet &= sh.quiet;
            }
            sh.quiet = quiet;
        }
        Ok(if sh.restart {
            Ended::Restart
        } else if sh.reload {
            Ended::Reload
        } else {
            Ended::Closed
        })
    })();
    write!(out, "{}{}", sh.cx.host.input_off(), sh.w.clear())?;
    out.flush()?;
    result
}

/// Every 5 s, checks whether another of the panel's places (or another screen) should be
/// used now, and closes the app if so.
fn watch_screens<M: Send + 'static>(panel: Panel, tx: mpsc::Sender<Msg<M>>) {
    let now = |p: &Panel| (p.active, p.screen_output.clone());
    thread::spawn(move || {
        let start = now(&panel);
        loop {
            thread::sleep(Duration::from_secs(5));
            let mut p = panel.clone();
            p.pick_screen(&crate::screens::connected());
            if now(&p) != start {
                let _ = tx.send(Msg::Restart);
                break;
            }
        }
    });
}

impl<W: Widget> Shell<W> {
    /// A shell for an app's tests: `cols` x `rows` cells of 10 x 22 px, in a panel at
    /// `place` (or a terminal with `None`), saving to /dev/null, its messages dropped.
    pub fn for_test(w: W, host: Host, cols: u16, rows: u16, place: Option<Place>) -> Shell<W> {
        let grid = Grid {
            cols,
            rows,
            cw: 10,
            ch: 22,
        };
        let mut shell = Shell::new(
            w,
            Cx::new(host, grid, place),
            "/dev/null".into(),
            mpsc::channel().0,
        );
        shell.dry_moves = true;
        shell
    }

    /// Draws into a test terminal the grid's size and returns the text, a line per row.
    pub fn text(&mut self) -> String {
        let (cols, rows) = (self.cx.grid.cols, self.cx.grid.rows);
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(cols, rows))
            .expect("a test terminal");
        t.draw(|f| self.draw(f))
            .expect("drawing into a test terminal");
        let buf = t.backend().buffer();
        (0..rows)
            .map(|y| (0..cols).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n")
            .collect()
    }

    pub fn new(w: W, cx: Cx, config_path: PathBuf, tx: mpsc::Sender<Msg<W::Msg>>) -> Shell<W> {
        Shell {
            w,
            cx,
            screen: if W::EDITOR {
                Screen::Settings
            } else {
                Screen::Main
            },
            config_path,
            hits: Vec::new(),
            scroll: 0,
            selected: None,
            picking: None,
            clicked: None,
            save_error: None,
            picker_at: None,
            editing: None,
            moving: false,
            dry_moves: cfg!(test),
            move_error: None,
            pressed: None,
            tx,
            quit: false,
            restart: false,
            reload: false,
            snapped: None,
            recorded: None,
            hover: None,
            marked: None,
            chips: Vec::new(),
            over: None,
            buttons: None,
            title: Vec::new(),
            area: Rect::default(),
            quiet: false,
        }
    }

    /// Whether `≡` shows: in the settings, while held or moving, and while the pointer is
    /// in the top left corner.
    fn menu_shown(&self, now: Instant) -> bool {
        self.screen == Screen::Settings
            || self.pressed.is_some()
            || self.moving
            || self.hover.is_some_and(|t| now < t + HOVER_HOLD)
    }

    /// Keeps the record of where this panel is current (`panel::record_place`), for the
    /// other panels to snap to.
    fn record_place(&mut self) {
        if self.cx.panel != self.recorded {
            self.recorded = self.cx.panel;
            if let Some(at) = self.cx.panel {
                panel::record_place(self.w.panel().output_name(), at);
            }
        }
    }

    /// Trims the panel to a whole number of cells. A panel sized in px has a strip left
    /// over past the last cell, which kitty tints differently from the cells, so it shows as
    /// a square box inside the panel's rounded one. Trimming loses less than a cell; the
    /// config keeps the size asked for.
    fn snap_panel(&mut self) {
        let cells = (self.cx.grid.cols, self.cx.grid.rows);
        if !self.in_panel() || self.snapped == Some(cells) {
            return;
        }
        self.snapped = Some(cells);
        self.cx
            .escapes
            .push_str(&panel::resize(Size::Cells(cells.0, cells.1)));
        // draga starts from the panel as it is, not as it was asked for.
        let font = self.w.panel().font_size;
        if let Some(at) = &mut self.cx.panel {
            (at.width, at.height) = panel::cells_px(font, cells.0, cells.1);
        }
    }

    fn in_panel(&self) -> bool {
        self.cx.panel.is_some()
    }

    pub fn draw(&mut self, f: &mut Frame) {
        self.hits.clear();
        let colors = self.w.colors().resolve();
        let s = Styles::new(&colors).with_fill(self.cx.host.fill());
        let area = f.area();
        self.area = area;
        let style = self.w.frame_style().unwrap_or_default();
        let spacing = self.w.ticks(area);
        let buf = f.buffer_mut();
        match self.screen {
            Screen::Main => {
                let mut d = Draw {
                    styles: &s,
                    colors: &colors,
                    cx: &mut self.cx,
                    hits: &mut self.hits,
                    style,
                    spacing,
                    frame: area,
                };
                self.w.draw(buf, area, &mut d);
                if style.readout
                    && let Some(text) = self.w.readout()
                {
                    hud::readout(buf, area, &text, &s);
                }
                self.title = frame::left_title(buf, area, s.border);
            }
            Screen::Settings => self.draw_settings(buf, area, &s),
        }
        if let Some(why) = &self.save_error
            && area.width > 8
            && area.height > 1
        {
            let text = frame::cut(&format!(" not saved: {why} "), usize::from(area.width - 4));
            let style = Style::new()
                .fg(color::color(frame::CANCEL_COLOR))
                .add_modifier(Modifier::BOLD);
            buf.set_string(area.x + 2, area.bottom() - 1, text, style);
        }
        let mut drawn = self.w.frame().drawn(self.cx.host.mux.is_some());
        let mark = self
            .marked
            .map(|t| t.elapsed().as_secs_f64() / MARK_FOR.as_secs_f64());
        if mark.is_some_and(|f| f < 1.0) {
            drawn = frame::Drawn::Box;
        }
        // Before the HUD details change the edge it looks at. On the settings screen its
        // name follows `≡`, fixed where the pointer shows it on the main screen.
        let name = (self.screen == Screen::Settings && !W::EDITOR).then(|| self.settings_name());
        let mut name = name;
        let mut after = name.map_or(0, |n| n.chars().count() as u16 + 2);
        let mut at = frame::buttons_after(buf, area, s.border, after);
        // The grab bar stays on the frame: in a small panel the screen's name makes way for
        // it, then the end of the widget's title.
        let off = |at: &frame::Buttons| at.mv.y != area.y || at.menu.y != area.y;
        if self.in_panel() && self.screen == Screen::Settings && off(&at) {
            (name, after) = (None, 0);
            at = frame::buttons_after(buf, area, s.border, after);
            if off(&at) {
                frame::shorten_title(buf, area, s.border);
                at = frame::buttons_after(buf, area, s.border, after);
            }
        }
        self.buttons = Some(at);
        if let Some(name) = name
            && at.menu.y == area.y
        {
            // `┐name┌` from the cell after `≡`; the `─` it starts with is under `≡`.
            frame::edge_title(buf, at.menu.x - 1, area.y, name, after + 1, &s);
        }
        hud::apply(buf, area, style, spacing, &s, colors.accent, drawn);
        self.menu_button(buf, area, &s);
        match drawn {
            frame::Drawn::Box => {}
            frame::Drawn::Corners => frame::corners_only(buf, area, s.border),
            frame::Drawn::Nothing => frame::unframe(buf, area, s.border),
        }
        if let Some(f) = mark.filter(|f| *f < 1.0) {
            let lit = color::gradient_at(&[frame::MARK, colors.border], f);
            frame::light_ring(buf, area, lit);
        }
    }

    /// Whether the box is drawn here: the Frame setting, and whether this is a pane.
    pub fn framed(&self) -> bool {
        self.w.frame().shown(self.cx.host.mux.is_some())
    }

    /// `≡` in the top edge (`frame::buttons`): in the settings, and on the main screen while
    /// the pointer is near it. In a panel's settings the grab bar mid-edge moves and resizes
    /// the panel with draga, and `✖` by the top right corner closes it. While the pointer is
    /// on one its name shows beside it. On the main screen `≡` is a solid white-on-black
    /// chip, whatever the theme: a picture over the text where kitty can show one, so it
    /// stays solid over the widget's pictures, else the cell's background. With the
    /// settings open, `≡`, the bar and `✖` are plain white text on the frame.
    fn menu_button(&mut self, buf: &mut Buffer, area: Rect, s: &Styles) {
        let mut want = Vec::new();
        // Drawn as text on the frame, no chip: the grab bar, `✖`, and `≡` while the
        // settings are open.
        let mut plain: Vec<(Rect, &str)> = Vec::new();
        if area.width >= 6 && area.height >= 3 && self.menu_shown(Instant::now()) {
            let chip = |at: Rect, icon| Chip {
                at,
                icon,
                bg: CHIP_BG,
                fg: CHIP_FG,
            };
            let label = s.soft;
            let at = self.buttons.unwrap_or(frame::Buttons::inside(area));
            // A name on the button's row that fits between `x` and `end` (exclusive), a cell
            // clear of both.
            let name = |buf: &mut Buffer, x: u16, y: u16, end: u16, text: &str| {
                if x + (text.len() as u16) < end {
                    buf.set_string(x, y, text, label);
                }
            };
            let menu = at.menu;
            if self.screen == Screen::Main {
                want.push(chip(menu, chip::Icon::Menu));
            } else if !W::EDITOR {
                plain.push((menu, MENU));
            }
            if !W::EDITOR {
                self.hits.push((menu, Target::Menu));
            }
            let edge = area.right().saturating_sub(1);
            if self.over == Some(chip::Icon::Menu) && self.screen == Screen::Main {
                if menu.y == area.y {
                    // As the settings screen shows its name, brighter: white, bold.
                    let bright = s
                        .text
                        .fg(color::color(CHIP_FG))
                        .add_modifier(Modifier::BOLD);
                    let end = menu.x + 2 + "settings".len() as u16;
                    if end < edge {
                        buf.set_string(menu.x + 1, menu.y, "┐", s.border);
                        buf.set_string(menu.x + 2, menu.y, "settings", bright);
                        buf.set_string(end, menu.y, "┌", s.border);
                    }
                } else {
                    name(buf, menu.x + 1, menu.y, edge, " settings ");
                }
            }
            if self.in_panel() && self.screen == Screen::Settings {
                let mv = at.mv;
                let mut grip = GRIP;
                self.hits.push((mv, Target::Move));
                let close = at.close;
                let has_close = !close.intersects(mv) && close.x > menu.x + 2;
                if has_close {
                    plain.push((close, CLOSE));
                    self.hits.push((close, Target::Close));
                }
                match self.over {
                    Some(chip::Icon::Move) => {
                        let text = match self.w.resize() {
                            Some(_) => "move + resize",
                            None => "move",
                        };
                        let end = if has_close && close.y == mv.y {
                            close.x
                        } else {
                            edge
                        };
                        // Beside the bar, or with no room there over it.
                        if mv.right() + (text.len() as u16) + 1 < end {
                            name(buf, mv.right(), mv.y, end, &format!("{text} "));
                        } else {
                            grip = GRIP_NAME;
                        }
                    }
                    Some(chip::Icon::Close) if has_close => {
                        let x = close.x.saturating_sub(6);
                        if x > menu.x + 1 && (close.y != mv.y || x >= mv.right()) {
                            name(buf, x, close.y, close.x + 1, "close ");
                        }
                    }
                    _ => {}
                }
                plain.push((mv, grip));
            }
        }
        let bright = Style::new()
            .fg(color::color(CHIP_FG))
            .add_modifier(Modifier::BOLD);
        for (at, glyph) in plain {
            buf.set_string(at.x, at.y, glyph, bright);
        }
        for c in &want {
            let glyph = match c.icon {
                chip::Icon::Menu => MENU,
                chip::Icon::Move => GRIP,
                chip::Icon::Close => CLOSE,
            };
            let style = Style::new()
                .fg(color::color(c.fg))
                .bg(color::color(c.bg))
                .add_modifier(Modifier::BOLD);
            buf.set_string(c.at.x, c.at.y, glyph, style);
        }
        self.show_chips(want);
    }

    /// Shows `want` as pictures over the text (kitty), replacing what changed and deleting
    /// what went.
    fn show_chips(&mut self, want: Vec<Chip>) {
        let g = self.cx.grid;
        let pictures = self.cx.host.caps.graphics && g.cw > 0 && g.ch > 0;
        let want = if pictures { want } else { Vec::new() };
        for (n, old) in self.chips.iter().enumerate() {
            if !want.contains(old) {
                self.cx
                    .escapes
                    .push_str(&crate::image::delete(CHIP_IDS + n as u32));
            }
        }
        for (n, c) in want.iter().enumerate() {
            if self.chips.get(n) == Some(c) {
                continue;
            }
            let (w, h) = (g.cw as usize, g.ch as usize);
            let pixels = chip::pixels(c.icon, w, h, c.bg, c.fg);
            let id = CHIP_IDS + n as u32;
            let esc = crate::image::show_over(id, (c.at.x, c.at.y), (1, 1), w, h, &pixels);
            self.cx.escapes.push_str(&esc);
        }
        self.chips = want;
    }

    /// The settings screen's name, after `≡` in the top edge.
    fn settings_name(&self) -> &'static str {
        if self.picking.is_some() {
            "color"
        } else {
            "settings"
        }
    }

    fn draw_settings(&mut self, buf: &mut Buffer, area: Rect, s: &Styles) {
        // The widget's title stays where it was; `≡` and the screen's name follow it
        // (`Shell::draw`).
        let block = s.frame();
        let inside = block.inner(area);
        ratatui::widgets::Widget::render(block, area, buf);
        for (x, cell) in &self.title {
            if *x + 1 < area.right()
                && let Some(c) = buf.cell_mut((*x, area.y))
            {
                *c = cell.clone();
            }
        }
        // With the room for it the picker is a dialog over the settings, drawn last.
        let dialog = picker::place(inside, self.picker_at).filter(|_| self.picking.is_some());
        if dialog.is_none()
            && let Some((r, picker)) = &mut self.picking
        {
            let label = r.label(self.w.colors(), &W::NAMES);
            let current = r.color(self.w.colors());
            for (rect, h) in picker.draw(buf, inside, &label, current, s) {
                self.hits.push((rect, Target::Picker(h)));
            }
            return;
        }
        let rows = self.rows();
        let edge = area.right().saturating_sub(1);
        let columns = self.w.columns();
        let in_columns = (columns > 1)
            .then(|| list::draw_columns(buf, inside, &rows, columns, self.selected, s))
            .flatten();
        let free = match in_columns {
            Some((hits, rest)) => {
                self.scroll = 0;
                self.hits
                    .extend(hits.into_iter().map(|(r, h)| (r, Target::List(h))));
                let rest = rest.inner(ratatui::layout::Margin::new(1, 0));
                let room = rest.width >= 12 && rest.height >= 3;
                // A rule over the view, named, so it reads as a picture and not as controls.
                if room && rest.y > inside.y {
                    let y = rest.y - 1;
                    let rule = "─".repeat(usize::from(rest.width));
                    buf.set_string(rest.x, y, rule, s.border);
                    buf.set_string(rest.x + 2, y, " preview ", s.soft);
                }
                room.then_some(rest)
            }
            None => {
                let hits = list::draw_selected(
                    buf,
                    inside,
                    edge,
                    &rows,
                    &mut self.scroll,
                    self.selected,
                    s,
                );
                self.hits
                    .extend(hits.into_iter().map(|(r, h)| (r, Target::List(h))));
                // After the list, so the area matches the scroll it settled on.
                list::free_area(inside, &rows, self.scroll)
            }
        };
        if let Some(middle) = free {
            let colors = self.w.colors().resolve();
            let mut d = Draw {
                styles: s,
                colors: &colors,
                cx: &mut self.cx,
                hits: &mut self.hits,
                style: self.w.frame_style().unwrap_or_default(),
                spacing: self.w.ticks(middle),
                frame: middle,
            };
            self.w.preview(buf, middle, &mut d);
        }
        if let Some(at) = dialog
            && let Some((r, picker)) = &mut self.picking
        {
            let colors = self.w.colors();
            let label = r.label(colors, &W::NAMES);
            let current = r.color(colors);
            let c = colors.resolve();
            let theme: Vec<Rgb> = [c.border, c.text, c.accent]
                .into_iter()
                .chain(c.gradient)
                .collect();
            // Only the dialog and the frame's own buttons take clicks while it is up.
            self.hits
                .retain(|(_, t)| matches!(t, Target::Menu | Target::Move | Target::Close));
            for (rect, h) in picker.draw_dialog(buf, at, &label, current, &theme, s) {
                self.hits.push((rect, Target::Picker(h)));
            }
        }
    }

    fn drawn(&mut self) {
        let main = self.screen == Screen::Main;
        self.w.drawn(main, &mut self.cx);
        if let Some((_, p)) = &mut self.picking {
            self.cx.escapes.push_str(&p.take_escapes());
        }
        self.settle();
    }

    /// How long to wait for input before `tick`; `None`: until input comes.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        let wake = self.w.wake().map(|t| t.saturating_duration_since(now));
        let hold = self.pressed.map(|h| h.left(now));
        let hover = self
            .hover
            .map(|t| (t + HOVER_HOLD).saturating_duration_since(now));
        let mark = self.marked.map(|_| MARK_STEP);
        [wake, hold, hover, mark].into_iter().flatten().min()
    }

    pub fn tick(&mut self, now: Instant) {
        if self.hover.is_some_and(|t| now >= t + HOVER_HOLD) {
            self.hover = None;
        }
        if self.marked.is_some_and(|t| now >= t + MARK_FOR) {
            self.marked = None;
        }
        if self.pressed.is_some_and(|h| h.held(now)) {
            self.pressed = None;
            self.start_move();
        }
        self.w.tick(&mut self.cx);
        self.settle();
    }

    pub fn items(&self) -> Vec<Item<W::Setting>> {
        let mut items = Vec::new();
        if self.in_panel() {
            // ✥ in the corner moves the panel; this row only says why draga wouldn't start.
            if self.move_error.is_some() {
                items.push(Item::Position);
            }
        }
        if W::EDITOR {
            let mut own = self.w.settings(self.in_panel()).into_iter().map(Item::App);
            if let Some(n) = self.w.editor_colors() {
                items.extend(own.by_ref().take(n));
                items.extend(editor_color_rows(&W::NAMES).into_iter().map(Item::Color));
            }
            items.extend(own);
            return items;
        }
        items.extend(self.w.settings(self.in_panel()).into_iter().map(Item::App));
        items.push(Item::Frame);
        if self.w.frame_style().is_some() {
            let readout = self.w.readout().is_some();
            let rows = hud::ROWS.into_iter();
            items.extend(
                rows.filter(|r| readout || *r != StyleRow::Readout)
                    .map(Item::Style),
            );
        }
        items.extend(color_rows(&W::NAMES).into_iter().map(Item::Color));
        items
    }

    pub fn rows(&self) -> Vec<Row> {
        self.items()
            .into_iter()
            .map(|it| match it {
                Item::Position => Row {
                    label: "Position".into(),
                    indent: false,
                    child: false,
                    kind: Kind::Action {
                        text: match (self.moving, &self.move_error, self.w.resize()) {
                            (true, _, _) => "[ moving… ]".into(),
                            (false, Some(_), _) => "[ no draga: retry ]".into(),
                            (false, None, Some(_)) => "[ move + resize… ]".into(),
                            (false, None, None) => "[ move… ]".into(),
                        },
                        enabled: !self.moving,
                    },
                },
                Item::App(s) => {
                    let mut row = self.w.row(s);
                    if let Some((e, field)) = &self.editing
                        && *e == s
                    {
                        row.kind = Kind::Editing(field.clone());
                    }
                    row
                }
                Item::Frame => Row {
                    label: "Frame".into(),
                    indent: false,
                    child: false,
                    kind: Kind::Value(self.w.frame().label().into()),
                },
                Item::Style(r) => self.w.frame_style().unwrap_or_default().row(r),
                Item::Color(r) => r.row(self.w.colors(), &W::NAMES),
            })
            .collect()
    }

    pub fn handle(&mut self, msg: Msg<W::Msg>) {
        // A pointer move says for itself whether it changed anything (`mouse`).
        self.quiet = matches!(
            &msg,
            Msg::Input(Event::Mouse(MouseEvent {
                kind: MouseEventKind::Moved,
                ..
            }))
        );
        match msg {
            Msg::App(m) => self.w.handle(m, &mut self.cx),
            Msg::Placed(Ok(to)) => {
                self.move_error = None;
                self.placed(to);
            }
            Msg::Placed(Err(e)) => {
                self.moving = false;
                self.move_error = Some(e);
            }
            Msg::Restart => {
                self.restart = true;
                self.quit = true;
            }
            Msg::OpenSettings => self.asked(),
            Msg::ReloadPanel => self.reload_panel(),
            Msg::Input(Event::Key(key)) => self.key(key),
            Msg::Input(Event::Paste(text)) => {
                if let Some((_, p)) = &mut self.picking {
                    let r = p.paste(&text);
                    self.picker_result(r);
                } else if let Some((_, f)) = &mut self.editing {
                    f.paste(&text);
                } else if self.screen == Screen::Main && self.w.typing() {
                    self.w.paste(&text, &mut self.cx);
                }
            }
            Msg::Input(Event::FocusGained) => self.set_focus(true),
            Msg::Input(Event::FocusLost) => self.set_focus(false),
            Msg::Input(Event::Mouse(m)) => self.mouse(m),
            Msg::Input(Event::Resize(..)) => {
                if let Ok(g) = Grid::measure() {
                    self.cx.grid = g;
                }
                self.snap_panel();
                self.w.resized(&mut self.cx);
            }
        }
        self.settle();
    }

    /// Applies what the widget asked for while handling an event.
    fn settle(&mut self) {
        // A failed save leaves the old file; the change still applies to this run, and the
        // frame says it wasn't kept.
        match self.settle_saved() {
            Ok(true) => self.save_error = None,
            Ok(false) => {}
            Err(e) => self.save_error = Some(e.to_string()),
        }
    }

    /// `settle`, telling whether it saved (`Ok(true)`) and how a save failed.
    fn settle_saved(&mut self) -> io::Result<bool> {
        if std::mem::take(&mut self.cx.fit) {
            self.fit_panel();
        }
        if std::mem::take(&mut self.cx.save) {
            self.w.save(&self.config_path)?;
            return Ok(true);
        }
        Ok(false)
    }

    fn fit_panel(&mut self) {
        let (Some(at), Some((w, h))) = (&mut self.cx.panel, self.w.panel_size()) else {
            return;
        };
        (at.width, at.height) = (w, h);
        let p = self.w.panel_mut();
        (p.width, p.height) = (w, h);
        self.cx.escapes.push_str(&panel::resize(Size::Px(w, h)));
        // Trimmed again once the new size arrives.
        self.snapped = None;
        self.cx.save = true;
    }

    fn placed(&mut self, to: Option<Place>) {
        self.moving = false;
        let (Some(to), Some(at)) = (to, self.cx.panel) else {
            return;
        };
        let resizes = self.w.resize().is_some();
        let p = self.w.panel_mut();
        (p.x, p.y) = (to.x, to.y);
        if resizes {
            // Whole cells, so the tint has no strip past the last cell.
            let to = panel::whole_cells(p.font_size, to);
            (p.width, p.height) = (to.width, to.height);
            self.cx.panel = Some(to);
            self.cx.escapes.push_str(&panel::place(to));
            self.snapped = None;
        } else {
            self.cx.panel = Some(Place {
                x: to.x,
                y: to.y,
                ..at
            });
            self.cx.escapes.push_str(&panel::move_to(to.x, to.y));
        }
        self.w.panel_mut().remember_place();
        self.cx.save = true;
    }

    fn key(&mut self, key: KeyEvent) {
        self.clicked = None;
        if key.kind == KeyEventKind::Release {
            return;
        }
        if let Some((_, p)) = &mut self.picking {
            let r = p.key(key);
            self.picker_result(r);
            return;
        }
        if let Some((_, f)) = &mut self.editing {
            match f.key(key) {
                textfield::Key::Submit => self.submit_edit(),
                textfield::Key::Cancel => self.close_edit(),
                textfield::Key::Edited | textfield::Key::Ignored => {}
            }
            return;
        }
        let ctrl_c =
            key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
        if self.screen == Screen::Main && self.w.typing() && !ctrl_c {
            self.w.key(key, &mut self.cx);
            return;
        }
        if key.code == KeyCode::Char('q') || ctrl_c {
            self.quit = self.w.closing(&mut self.cx);
            return;
        }
        match (self.screen, key.code) {
            (Screen::Main, KeyCode::Char('s') | KeyCode::Tab)
            | (Screen::Settings, KeyCode::Char('s') | KeyCode::Tab | KeyCode::Esc) => {
                self.toggle_settings()
            }
            (Screen::Main, _) => self.w.key(key, &mut self.cx),
            // ✥ from the keyboard.
            (Screen::Settings, KeyCode::Char('m')) if self.in_panel() => self.start_move(),
            (Screen::Settings, _) => {
                let rows = self.rows();
                if let Some(hit) = list::key(&rows, &mut self.selected, key) {
                    self.list_hit(hit);
                }
            }
        }
    }

    fn mouse(&mut self, m: MouseEvent) {
        let px = self.cx.host.pointer(&m, &self.cx.grid);
        let now = Instant::now();
        let shown = self.menu_shown(now);
        // Before the first frame, the terminal's size.
        let area = match self.area {
            a if a.is_empty() => Rect::new(0, 0, self.cx.grid.cols, self.cx.grid.rows),
            a => a,
        };
        let at = self.buttons.unwrap_or(frame::Buttons::inside(area));
        let near = at.hot_area(area).contains(self.cx.grid.cell(px));
        self.hover = if near { Some(now) } else { None };
        if self.menu_shown(now) != shown {
            self.quiet = false;
        }
        let over = match self.target_at(px) {
            Some(Target::Menu) => Some(chip::Icon::Menu),
            Some(Target::Move) => Some(chip::Icon::Move),
            Some(Target::Close) => Some(chip::Icon::Close),
            _ => None,
        };
        if over != self.over {
            self.over = over;
            self.quiet = false;
        }
        let on_menu = matches!(
            self.target_at(px),
            Some(Target::Menu | Target::Move | Target::Close)
        );
        if self.screen == Screen::Main && !on_menu && self.w.mouse(&m, px, &mut self.cx) {
            self.quiet = false;
            return;
        }
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => self.click(px),
            MouseEventKind::Drag(MouseButton::Left) => {
                if self.pressed.is_some_and(|h| h.dragged(px)) {
                    self.pressed = None;
                    self.start_move();
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                if self.pressed.take().is_some() {
                    self.toggle_settings();
                }
            }
            MouseEventKind::ScrollUp => self.scroll(-1),
            MouseEventKind::ScrollDown => self.scroll(1),
            _ => {}
        }
    }

    fn target_at(&self, px: (i64, i64)) -> Option<Target<W::Action>> {
        self.hit_at(px).map(|(_, t)| t)
    }

    /// The topmost area under the pointer: `≡` and `✥` first, then the last drawn.
    fn hit_at(&self, px: (i64, i64)) -> Option<(Rect, Target<W::Action>)> {
        let cell = self.cx.grid.cell(px);
        let menu = (self.hits.iter()).find(|(r, t)| {
            matches!(t, Target::Menu | Target::Move | Target::Close) && r.contains(cell)
        });
        menu.or_else(|| self.hits.iter().rev().find(|(r, _)| r.contains(cell)))
            .copied()
    }

    fn click(&mut self, px: (i64, i64)) {
        let Some((area, target)) = self.hit_at(px) else {
            return;
        };
        self.clicked = Some(area);
        match target {
            Target::Menu if self.in_panel() => self.pressed = Some(Hold::start(px)),
            Target::Menu => self.toggle_settings(),
            Target::Move => self.start_move(),
            Target::Close => self.quit = self.w.closing(&mut self.cx),
            Target::App(a) => self.w.act(a, Click { px, area }, &mut self.cx),
            Target::List(h) => self.list_hit(h),
            Target::Picker(h) => self.picker_hit(h),
        }
    }

    fn scroll(&mut self, dir: i8) {
        if self.screen != Screen::Settings {
            return;
        }
        match &mut self.picking {
            Some((_, p)) => p.scroll(dir as isize),
            // The upper bound is applied when drawing, where the visible row count is known.
            None => self.scroll = self.scroll.saturating_add_signed(dir as isize),
        }
    }

    fn set_focus(&mut self, on: bool) {
        if let Some((_, p)) = &mut self.picking {
            p.focused = on;
        }
        if let Some((_, f)) = &mut self.editing {
            f.focused = on;
        }
        self.w.focus(on);
    }

    /// Reads the widget's file over rammi.toml again (`RELOAD_PANEL`): the themes and its
    /// colors (a theme was saved), and in a panel its look. A file that can't be read leaves
    /// both as they are.
    pub fn reload_panel(&mut self) {
        crate::colors::reload_themes();
        let Ok(mut t) = crate::config::peek(&self.config_path) else {
            return;
        };
        let colors = match t.remove("colors") {
            Some(v) => v.try_into::<Colors>().ok(),
            None => Some(Colors::default()),
        };
        if let Some(mut c) = colors {
            c.normalize();
            if &c != self.w.colors() {
                *self.w.colors_mut() = c;
                self.w.colors_changed(&mut self.cx);
            }
        }
        if !self.in_panel() {
            return;
        }
        let panel = match t.remove("panel") {
            Some(v) => v.try_into::<Panel>().ok(),
            None => Some(Panel::default()),
        };
        if let Some(p) = panel {
            self.set_look(&p);
        }
    }

    /// Gives the panel `from`'s look (`Panel::set_look`): kept for saves, and sent to kitty.
    /// Not in a panel: nothing.
    pub fn set_look(&mut self, from: &Panel) {
        if !self.in_panel() {
            return;
        }
        self.w.panel_mut().set_look(from);
        self.apply_look();
    }

    fn apply_look(&mut self) {
        let p = self.w.panel();
        let scale = shaders::scale(&self.cx.grid, p.font_size);
        self.cx.escape(&panel::apply(p, scale));
    }

    /// Works the own settings row an `ASK_ROW` request names; false if there is no such
    /// row or it isn't of that kind.
    fn ask_row(&mut self, word: &str) -> bool {
        let mut parts = word.splitn(5, '\t').skip(1);
        let (Some(label), Some(nth), Some(op)) = (parts.next(), parts.next(), parts.next()) else {
            return false;
        };
        let arg = parts.next().unwrap_or_default();
        let Some(s) = (self.w.settings(self.in_panel()).into_iter())
            .filter(|s| self.w.row(*s).label == label)
            .nth(nth.parse().unwrap_or(0))
        else {
            return false;
        };
        match (op, self.w.row(s).kind) {
            ("change", Kind::Value(_) | Kind::Color(_)) => {
                let dir = if arg.starts_with('-') { -1 } else { 1 };
                self.w.change(s, dir, &mut self.cx);
            }
            ("press", Kind::Action { enabled: true, .. }) => self.w.press(s, &mut self.cx),
            ("text", Kind::Text(_)) => self.w.set_text(s, arg, &mut self.cx),
            _ => return false,
        }
        self.cx.save = true;
        self.quiet = false;
        true
    }

    /// `OPEN_SETTINGS` came: what `ask_path` says (taken away once read), else the settings.
    fn asked(&mut self) {
        let path = ask_path(std::process::id());
        let word = std::fs::read_to_string(&path).unwrap_or_default();
        let _ = std::fs::remove_file(&path);
        self.asked_for(word.trim());
    }

    /// Does what the request `word` asks (`ASK_MOVE`, …); the settings for none.
    fn asked_for(&mut self, word: &str) {
        match word {
            ASK_MOVE => self.start_move(),
            ASK_PLACE => self.start_move_as(true),
            ASK_CLOSE => self.quit = true,
            ASK_MARK => self.marked = Some(Instant::now()),
            ASK_RESTART => {
                self.restart = true;
                self.quit = true;
            }
            ASK_RELOAD => {
                self.reload = true;
                self.quit = true;
            }
            w if w.split('\t').next() == Some(ASK_ROW) => {
                if !self.ask_row(w) {
                    self.reload = true;
                    self.quit = true;
                }
            }
            _ => self.open_settings(),
        }
    }

    pub fn open_settings(&mut self) {
        if self.screen == Screen::Main {
            self.toggle_settings();
        }
    }

    pub fn toggle_settings(&mut self) {
        self.close_picker();
        self.close_edit();
        self.selected = None;
        if W::EDITOR {
            return;
        }
        self.screen = match self.screen {
            Screen::Main => Screen::Settings,
            Screen::Settings => Screen::Main,
        };
    }

    fn list_hit(&mut self, hit: list::Hit) {
        let items = self.items();
        let item = |i: usize| items.get(i).copied();
        match hit {
            list::Hit::Step(i, dir) => match item(i) {
                Some(Item::App(s)) => {
                    self.w.change(s, dir, &mut self.cx);
                    self.cx.save = true;
                }
                Some(Item::Frame) => {
                    let f = self.w.frame_mut();
                    *f = f.step(dir);
                    self.cx.save = true;
                }
                Some(Item::Style(r)) => {
                    if let Some(st) = self.w.frame_style_mut() {
                        st.change(r, dir);
                        self.cx.save = true;
                    }
                }
                Some(Item::Color(r)) => {
                    r.change(self.w.colors_mut(), dir);
                    self.w.colors_changed(&mut self.cx);
                    self.cx.save = true;
                }
                _ => {}
            },
            list::Hit::Pick(i) => {
                if let Some(Item::Color(r)) = item(i) {
                    self.open_picker(r);
                }
            }
            list::Hit::PickStop(i, stop) => {
                match item(i) {
                    Some(Item::Color(ColorRow::Gradient | ColorRow::GradientSwatches)) => {
                        self.open_picker(ColorRow::Color(ColorSlot::Gradient(stop)));
                    }
                    // A widget's own row with swatches: they are its button.
                    Some(Item::App(s)) => self.w.press(s, &mut self.cx),
                    _ => {}
                }
            }
            list::Hit::Act(i) => match item(i) {
                Some(Item::Position) => self.start_move(),
                Some(Item::App(s)) => self.w.press(s, &mut self.cx),
                _ => {}
            },
            list::Hit::Remove(i) => {
                if let Some(Item::App(s)) = item(i) {
                    self.w.remove(s, &mut self.cx);
                }
            }
            list::Hit::Edit(i) => {
                if let Some(Item::App(s)) = item(i) {
                    self.open_edit(s);
                }
            }
            list::Hit::Submit(_) => self.submit_edit(),
            list::Hit::Cancel(_) => self.close_edit(),
        }
    }

    fn picker_hit(&mut self, hit: picker::Hit) {
        match hit {
            picker::Hit::Color(c, accept) => {
                self.preview(c);
                if let Some((_, p)) = &mut self.picking {
                    p.show(c);
                }
                if accept {
                    self.close_picker();
                }
            }
            picker::Hit::Page(dir) => {
                if let Some((_, p)) = &mut self.picking {
                    p.page(dir);
                }
            }
            picker::Hit::Accept => self.close_picker(),
            picker::Hit::Cancel => self.cancel_picker(),
        }
    }

    fn start_move(&mut self) {
        self.start_move_as(false);
    }

    /// `follow`: draga has the panel follow the pointer until a click.
    fn start_move_as(&mut self, follow: bool) {
        let Some(at) = self.cx.panel else { return };
        if self.moving {
            return;
        }
        self.moving = true;
        if self.dry_moves {
            return;
        }
        let (p, color, resize, tx) = (
            self.w.panel().clone(),
            self.w.colors().border.clone(),
            self.w.resize(),
            self.tx.clone(),
        );
        thread::spawn(move || {
            let placed = panel::pick_place(&p, at, &color, resize, follow);
            let _ = tx.send(Msg::Placed(placed));
        });
    }

    /// Keyboard focus for typing: a terminal has it already; a panel takes it on the next
    /// click once allowed.
    fn want_keyboard(&mut self, on: bool) {
        self.cx.keyboard(on);
    }

    pub fn open_edit(&mut self, s: W::Setting) {
        self.close_picker();
        let mut f = TextField::of(&self.w.text(s));
        f.focused = !self.in_panel();
        self.editing = Some((s, f));
        self.want_keyboard(true);
    }

    fn submit_edit(&mut self) {
        if let Some((s, f)) = &self.editing {
            let (s, text) = (*s, f.text());
            if text.trim() != self.w.text(s) {
                self.w.set_text(s, &text, &mut self.cx);
                self.cx.save = true;
            }
        }
        self.close_edit();
    }

    fn close_edit(&mut self) {
        if self.editing.take().is_some() {
            self.want_keyboard(false);
        }
    }

    pub fn open_picker(&mut self, r: ColorRow) {
        self.close_edit();
        let mut p = Picker::open(r.color(self.w.colors()));
        p.big_icons = W::BIG_ICONS && self.cx.host.caps.big_text;
        p.focused = !self.in_panel();
        if p.focused {
            // Typed digits overwrite the code from its start.
            p.hex.home();
        }
        self.picking = Some((r, p));
        self.picker_at = self.clicked.take();
        self.want_keyboard(true);
    }

    fn picker_result(&mut self, r: picker::Key) {
        match r {
            picker::Key::Accept => self.close_picker(),
            picker::Key::Cancel => self.cancel_picker(),
            picker::Key::Edited(Some(c)) => self.preview(c),
            picker::Key::Edited(None) | picker::Key::Ignored => {}
        }
    }

    fn set_color(&mut self, r: ColorRow, c: Rgb) {
        if r.color(self.w.colors()) != Some(c) {
            r.set_color(self.w.colors_mut(), c);
            self.w.colors_changed(&mut self.cx);
            self.cx.save = true;
        }
    }

    fn preview(&mut self, c: Rgb) {
        if let Some((r, _)) = self.picking {
            self.set_color(r, c);
        }
    }

    fn cancel_picker(&mut self) {
        if let Some((r, p)) = &self.picking
            && let Some(original) = p.original()
        {
            let r = *r;
            self.set_color(r, original);
        }
        self.close_picker();
    }

    fn close_picker(&mut self) {
        if self.picking.take().is_some() {
            self.want_keyboard(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colors::ColorSlot;
    use crate::host::Mux;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    #[derive(Default)]
    struct Toy {
        colors: Colors,
        panel: Panel,
        count: i32,
        name: String,
        pressed: u32,
        acted: Vec<Click>,
        big: bool,
        frame: FrameMode,
        /// Set: the toy has a text field open and collects keys and pastes here.
        typed: Option<String>,
        focused: Option<bool>,
        /// Fills the settings screen's middle with `░`.
        preview: bool,
        /// `Some`: keeps the HUD details (as `config_plumbing!` does).
        style: Option<FrameStyle>,
        readout: Option<String>,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Set {
        Count,
        Name,
        Big,
        Reset,
    }

    impl Widget for Toy {
        type Msg = i32;
        type Action = u8;
        type Setting = Set;
        const NAMES: Names = Names {
            accent: Some("Accent"),
            alarm: None,
            gradient: Some("Bar"),
        };

        fn colors(&self) -> &Colors {
            &self.colors
        }
        fn colors_mut(&mut self) -> &mut Colors {
            &mut self.colors
        }
        fn frame(&self) -> FrameMode {
            self.frame
        }
        fn frame_mut(&mut self) -> &mut FrameMode {
            &mut self.frame
        }
        fn frame_style(&self) -> Option<FrameStyle> {
            self.style
        }
        fn frame_style_mut(&mut self) -> Option<&mut FrameStyle> {
            self.style.as_mut()
        }
        fn readout(&self) -> Option<String> {
            self.readout.clone()
        }
        fn panel(&self) -> &Panel {
            &self.panel
        }
        fn panel_mut(&mut self) -> &mut Panel {
            &mut self.panel
        }
        fn host_config(&self) -> HostConfig {
            HostConfig::default()
        }
        fn save(&self, _: &Path) -> io::Result<()> {
            Ok(())
        }
        fn panel_size(&self) -> Option<(u32, u32)> {
            Some(if self.big { (400, 200) } else { (200, 100) })
        }
        fn handle(&mut self, msg: i32, _: &mut Cx) {
            self.count += msg;
        }
        fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, u8>) {
            ratatui::widgets::Widget::render(d.styles.frame(), area, buf);
            if self.style.is_some() {
                frame::edge_title(buf, area.x, area.y, "toy", 10, d.styles);
            }
            d.grid(
                buf,
                Rect::new(
                    area.x + 1,
                    area.y + 1,
                    area.width.saturating_sub(2),
                    area.height.saturating_sub(2),
                ),
            );
            d.hit(Rect::new(1, 1, 3, 1), 7);
        }
        fn preview(&mut self, buf: &mut Buffer, area: Rect, _: &mut Draw<'_, u8>) -> bool {
            if self.preview {
                for y in area.top()..area.bottom() {
                    buf.set_string(
                        area.x,
                        y,
                        "░".repeat(area.width as usize),
                        ratatui::style::Style::new(),
                    );
                }
            }
            self.preview
        }
        fn act(&mut self, _: u8, click: Click, _: &mut Cx) {
            self.acted.push(click);
        }
        fn typing(&self) -> bool {
            self.typed.is_some()
        }
        fn key(&mut self, key: KeyEvent, _: &mut Cx) {
            if let (Some(t), KeyCode::Char(c)) = (&mut self.typed, key.code) {
                t.push(c);
            }
        }
        fn paste(&mut self, text: &str, _: &mut Cx) {
            if let Some(t) = &mut self.typed {
                t.push_str(text);
            }
        }
        fn focus(&mut self, on: bool) {
            self.focused = Some(on);
        }
        fn settings(&self, panel: bool) -> Vec<Set> {
            let mut v = vec![Set::Count, Set::Name, Set::Reset];
            if panel {
                v.push(Set::Big);
            }
            v
        }
        fn row(&self, s: Set) -> Row {
            let kind = match s {
                Set::Count => Kind::Value(self.count.to_string()),
                Set::Name => Kind::Text(self.name.clone()),
                Set::Big => Kind::Value(self.big.to_string()),
                Set::Reset => Kind::Action {
                    text: "[ reset ]".into(),
                    enabled: true,
                },
            };
            Row {
                label: format!("{s:?}"),
                indent: false,
                child: false,
                kind,
            }
        }
        fn change(&mut self, s: Set, dir: i8, cx: &mut Cx) {
            match s {
                Set::Count => self.count += dir as i32,
                Set::Big => {
                    self.big = !self.big;
                    cx.fit_panel();
                }
                _ => {}
            }
        }
        fn press(&mut self, _: Set, _: &mut Cx) {
            self.pressed += 1;
        }
        fn text(&self, s: Set) -> String {
            match s {
                Set::Name => self.name.clone(),
                _ => String::new(),
            }
        }
        fn set_text(&mut self, _: Set, text: &str, _: &mut Cx) {
            self.name = text.trim().into();
        }
    }

    const GRID: Grid = Grid {
        cols: 60,
        rows: 12,
        cw: 10,
        ch: 20,
    };

    fn shell(panel: bool) -> Shell<Toy> {
        let mut toy = Toy::default();
        toy.panel.draga = "/nonexistent/draga".into();
        let host = if panel {
            Host::panel(&HostConfig::default())
        } else {
            Host::plain()
        };
        let at = panel.then_some(Place {
            x: 0,
            y: 0,
            width: 200,
            height: 100,
        });
        Shell::new(
            toy,
            Cx::new(host, GRID, at),
            "/dev/null".into(),
            mpsc::channel().0,
        )
    }

    #[test]
    fn the_menu_button_is_a_solid_picture_on_the_main_screen_only() {
        let mut sh = shell(true);
        sh.cx.host.caps.graphics = true;
        draw(&mut sh);
        assert!(!sh.cx.take_escapes().contains("i=2147352577"));
        hover(&mut sh);
        draw(&mut sh);
        let shown = sh.cx.take_escapes();
        assert!(shown.contains(&format!("i={CHIP_IDS},")), "{shown:?}");
        assert!(shown.contains("z=1"));
        draw(&mut sh);
        assert!(
            !sh.cx.take_escapes().contains("a=T"),
            "unchanged chips stay"
        );
        press(&mut sh, KeyCode::Char('s'));
        draw(&mut sh);
        let open = sh.cx.take_escapes();
        assert!(open.contains(&format!("a=d,d=i,i={CHIP_IDS},")), "{open:?}");
        assert!(
            !open.contains("a=T"),
            "open, the buttons are text: {open:?}"
        );
    }

    #[test]
    fn the_widgets_title_stays_and_settings_follows_the_menu_button() {
        let mut sh = shell(true);
        sh.w.style = Some(FrameStyle::default());
        draw(&mut sh);
        press(&mut sh, KeyCode::Char('s'));
        let top = draw(&mut sh).lines().next().unwrap().to_string();
        assert!(
            top.starts_with(&format!("╭─┐toy┌─{MENU}┐settings┌─")),
            "{top:?}"
        );
        press(&mut sh, KeyCode::Char('s'));
        let top = draw(&mut sh).lines().next().unwrap().to_string();
        assert!(top.starts_with("╭─┐toy┌─"), "{top:?}");
        assert!(!top.contains("settings"), "{top:?}");
    }

    #[test]
    fn without_pictures_the_button_is_a_solid_cell_until_the_settings_open() {
        let mut sh = shell(false);
        hover(&mut sh);
        let mut t = Terminal::new(TestBackend::new(GRID.cols, GRID.rows)).unwrap();
        t.draw(|f| sh.draw(f)).unwrap();
        let cell = &t.backend().buffer()[(2, 0)];
        assert_eq!(cell.symbol(), MENU);
        assert_eq!(cell.bg, color::color(CHIP_BG), "black");
        assert_eq!(cell.fg, color::color(CHIP_FG), "white");
        assert!(!sh.cx.take_escapes().contains("i=2147352577"));
        press(&mut sh, KeyCode::Char('s'));
        t.draw(|f| sh.draw(f)).unwrap();
        let cell = &t.backend().buffer()[(2, 0)];
        assert_eq!(cell.symbol(), MENU);
        assert_ne!(
            cell.bg,
            color::color(CHIP_BG),
            "on the frame's own background"
        );
        assert_eq!(cell.fg, color::color(CHIP_FG), "white");
    }

    fn draw(sh: &mut Shell<Toy>) -> String {
        let mut t = Terminal::new(TestBackend::new(sh.cx.grid.cols, sh.cx.grid.rows)).unwrap();
        t.draw(|f| sh.draw(f)).unwrap();
        sh.drawn();
        let buf = t.backend().buffer();
        (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
                    + "\n"
            })
            .collect()
    }

    fn press(sh: &mut Shell<Toy>, code: KeyCode) {
        sh.handle(Msg::Input(Event::Key(KeyEvent::new(
            code,
            KeyModifiers::NONE,
        ))));
    }

    /// The pointer in the top left corner, where it shows `≡`.
    fn hover(sh: &mut Shell<Toy>) {
        mouse(sh, MouseEventKind::Moved, 1, 1);
    }

    /// A mouse event on cell (`col`, `row`), sent in px when the host has pixel mouse.
    fn mouse(sh: &mut Shell<Toy>, kind: MouseEventKind, col: u16, row: u16) {
        let (column, row) = if sh.cx.host.caps.pixel_mouse {
            let g = sh.cx.grid;
            (col * g.cw as u16 + 1, row * g.ch as u16 + 1)
        } else {
            (col, row)
        };
        sh.handle(Msg::Input(Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })));
    }

    #[test]
    fn the_hud_rows_follow_frame_and_draw_their_details() {
        let mut sh = shell(false);
        assert!(!sh.items().iter().any(|i| matches!(i, Item::Style(_))));
        sh.w.style = Some(FrameStyle::default());
        let frame = row_of(&sh, Item::Frame);
        assert_eq!(
            sh.items()[frame + 1..frame + 4],
            hud::ROWS[..3]
                .iter()
                .map(|&r| Item::Style(r))
                .collect::<Vec<_>>()[..]
        );
        assert!(
            !sh.items().contains(&Item::Style(StyleRow::Readout)),
            "no readout"
        );
        sh.w.readout = Some("00:42".into());
        assert_eq!(sh.items()[frame + 1..frame + 5], hud::ROWS.map(Item::Style));
        let plain = draw(&mut sh);
        assert!(plain.contains("┐toy┌") && !plain.contains('·'), "{plain}");
        assert!(!plain.contains("00:42"), "the readout is off by default");
        for (r, steps) in [
            (StyleRow::Title, 1),
            (StyleRow::Ticks, 3),
            (StyleRow::Grid, 1),
            (StyleRow::Readout, 1),
        ] {
            let i = row_of(&sh, Item::Style(r));
            for _ in 0..steps {
                sh.list_hit(list::Hit::Step(i, 1));
            }
        }
        assert!(sh.cx.save);
        let st = sh.w.style.unwrap();
        assert_eq!(
            (st.title, st.ticks, st.grid, st.readout),
            (hud::Title::Chip, hud::Ticks::Both, true, true)
        );
        let text = draw(&mut sh);
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[0].starts_with("╭─ toy ─") && lines[0].ends_with('╮'),
            "{text}"
        );
        assert!(
            lines[11].starts_with('╰') && lines[11].contains('┴'),
            "{text}"
        );
        assert!(text.contains('·'), "{text}");
        assert!(lines[11].contains("┘00:42└"), "the readout keeps its place");
    }

    fn row_of(sh: &Shell<Toy>, it: Item<Set>) -> usize {
        sh.items().iter().position(|i| *i == it).unwrap()
    }

    #[test]
    fn messages_reach_the_widget() {
        let mut sh = shell(false);
        sh.handle(Msg::App(5));
        assert_eq!(sh.w.count, 5);
    }

    #[test]
    fn preview_fills_the_right_of_the_settings() {
        let mut sh = shell(false);
        // Wide enough for the preview beside the gradient's swatches.
        sh.cx.grid.cols = 80;
        sh.screen = Screen::Settings;
        assert!(!draw(&mut sh).contains('░'), "off by default");
        sh.w.preview = true;
        let text = draw(&mut sh);
        assert!(text.contains('░'), "{text}");
        for line in text.lines() {
            let cells: Vec<char> = line.chars().collect();
            let Some(first) = cells.iter().position(|c| *c == '░') else {
                continue;
            };
            let last = cells.iter().rposition(|c| *c == '░').unwrap();
            // Two blank columns each side: clear of ▶ and of the frame.
            assert!(cells[first - 2..first].iter().all(|c| *c == ' '), "{line}");
            assert!(
                cells[last + 1..last + 3].iter().all(|c| *c == ' '),
                "{line}"
            );
        }
    }

    #[test]
    fn frame_off_blanks_the_box_and_keeps_the_menu() {
        let mut sh = shell(false);
        assert!(draw(&mut sh).starts_with("╭"));
        let i = row_of(&sh, Item::Frame);
        sh.screen = Screen::Settings;
        sh.list_hit(list::Hit::Step(i, 1));
        assert_eq!(sh.w.frame, FrameMode::Corners);
        sh.screen = Screen::Main;
        let text = draw(&mut sh);
        assert!(text.starts_with("╭") && text.contains('╯'), "{text}");
        assert!(
            text.lines().nth(3).is_some_and(|l| !l.contains('│')),
            "{text}"
        );
        sh.screen = Screen::Settings;
        sh.list_hit(list::Hit::Step(i, 1));
        assert_eq!(sh.w.frame, FrameMode::Off);
        sh.screen = Screen::Main;
        hover(&mut sh);
        let text = draw(&mut sh);
        assert_eq!(
            text.lines().next().unwrap().trim(),
            "≡",
            "the menu where the edge was"
        );
        assert!(!text.contains('│') && !text.contains('╰'));
    }

    #[test]
    fn frame_auto_is_off_in_panes_only() {
        let mut sh = shell(false);
        sh.w.frame = FrameMode::Auto;
        assert!(sh.framed());
        sh.cx.host = Host::new(
            false,
            Some(Mux::Tmux),
            Default::default(),
            &HostConfig::default(),
        );
        assert!(!sh.framed());
    }

    #[test]
    fn rows_are_the_widgets_then_colors() {
        let sh = shell(true);
        let items = sh.items();
        assert_eq!(items[0], Item::App(Set::Count));
        assert!(items.contains(&Item::App(Set::Big)));
        let frame = items.iter().position(|i| *i == Item::Frame).unwrap();
        assert_eq!(items[frame + 1], Item::Color(ColorRow::Heading));
        let sh = shell(false);
        assert!(!sh.items().contains(&Item::Position));
        assert!(!sh.items().contains(&Item::App(Set::Big)));
    }

    #[test]
    fn the_settings_and_move_buttons_are_named_while_pointed_at() {
        let mut sh = shell(true);
        let row = |sh: &mut Shell<Toy>| draw(sh).lines().next().unwrap().to_string();
        hover(&mut sh);
        assert!(!row(&mut sh).contains("settings"), "near, not on it");
        mouse(&mut sh, MouseEventKind::Moved, 2, 0);
        let mut t = Terminal::new(TestBackend::new(GRID.cols, GRID.rows)).unwrap();
        t.draw(|f| sh.draw(f)).unwrap();
        let hovered = t.backend().buffer()[(4, 0)].clone();
        assert!(row(&mut sh).starts_with(&format!("╭─{MENU}┐settings┌─")));
        press(&mut sh, KeyCode::Char('s'));
        let top = row(&mut sh);
        assert!(top.starts_with(&format!("╭─{MENU}┐settings┌─")), "{top:?}");
        let mut t = Terminal::new(TestBackend::new(GRID.cols, GRID.rows)).unwrap();
        t.draw(|f| sh.draw(f)).unwrap();
        let open = &t.backend().buffer()[(4, 0)];
        assert_eq!(open.symbol(), "s");
        assert!(hovered.modifier.contains(Modifier::BOLD), "{hovered:?}");
        assert_eq!(hovered.fg, color::color(CHIP_FG), "hover is brighter");
        assert_ne!(open.fg, hovered.fg, "{open:?}");
        let bar = (GRID.cols - frame::GRIP_W) / 2;
        mouse(&mut sh, MouseEventKind::Moved, bar + 2, 0);
        let top = row(&mut sh);
        assert!(top.contains(&format!("─{GRIP}move ─")), "{top:?}");
        mouse(&mut sh, MouseEventKind::Moved, 30, 6);
        assert!(!row(&mut sh).contains("move"));
    }

    #[test]
    fn a_small_panel_keeps_the_grab_bar_on_the_frame_and_its_name_over_it() {
        let mut sh = shell(true);
        press(&mut sh, KeyCode::Char('s'));
        let mut named_over = 0;
        for cols in 16..=GRID.cols {
            for title in ["", "Artist – A Long Song Title", "日本語の長い曲名です"] {
                let s = Styles::new(&sh.w.colors.resolve());
                let area = Rect::new(0, 0, cols, 6);
                let mut buf = Buffer::empty(area);
                let title = frame::cut(title, cols.saturating_sub(8) as usize);
                let mut block = s.frame();
                if !title.is_empty() {
                    block = block.title_top(s.title(&title));
                }
                ratatui::widgets::Widget::render(block, area, &mut buf);
                sh.title = frame::left_title(&buf, area, s.border);
                (sh.cx.grid.cols, sh.cx.grid.rows) = (cols, 6);
                sh.over = None;
                let top = draw(&mut sh).lines().next().unwrap().to_string();
                assert!(top.contains(&format!("─{GRIP}─")), "{cols}: {top:?}");
                assert!(top.contains(MENU) && top.contains(CLOSE), "{cols}: {top:?}");
                sh.over = Some(chip::Icon::Move);
                let top = draw(&mut sh).lines().next().unwrap().to_string();
                assert!(top.contains("move"), "{cols}: {top:?}");
                named_over += u32::from(!top.contains(GRIP));
            }
        }
        assert!(named_over > 0);
    }

    #[test]
    fn close_ends_the_panel_for_good_and_a_screen_change_to_be_started_again() {
        let mut sh = shell(true);
        press(&mut sh, KeyCode::Char('s'));
        let text = draw(&mut sh);
        let top = text.lines().next().unwrap();
        assert!(top.ends_with(&format!("{CLOSE}╮")), "{top:?}");
        assert!(!top.contains("close"), "named only while pointed at");
        let x = GRID.cols - 2;
        mouse(&mut sh, MouseEventKind::Moved, x, 0);
        let top = draw(&mut sh).lines().next().unwrap().to_string();
        assert!(top.ends_with(&format!("close {CLOSE}╮")), "{top:?}");
        mouse(&mut sh, MouseEventKind::Moved, x - 10, 3);
        assert!(!draw(&mut sh).lines().next().unwrap().contains("close"));
        assert!(!sh.quit);
        mouse(&mut sh, MouseEventKind::Down(MouseButton::Left), x, 0);
        assert!(sh.quit && !sh.restart);
        let mut sh = shell(false);
        press(&mut sh, KeyCode::Char('s'));
        assert!(!draw(&mut sh).contains(CLOSE), "only a panel closes");
        let mut sh = shell(true);
        sh.handle(Msg::Restart);
        assert!(sh.quit && sh.restart);
        assert_eq!(Ended::Restart.code(), std::process::ExitCode::from(75));
    }

    #[test]
    fn keyboard_drives_settings() {
        let mut sh = shell(false);
        press(&mut sh, KeyCode::Char('s'));
        assert_eq!(sh.screen, Screen::Settings);
        press(&mut sh, KeyCode::Down);
        assert_eq!(sh.selected, Some(0));
        press(&mut sh, KeyCode::Right);
        assert_eq!(sh.w.count, 1);
        press(&mut sh, KeyCode::Down);
        press(&mut sh, KeyCode::Enter);
        assert!(sh.editing.is_some());
        for c in "toy".chars() {
            press(&mut sh, KeyCode::Char(c));
        }
        press(&mut sh, KeyCode::Enter);
        assert_eq!(sh.w.name, "toy");
        assert!(sh.editing.is_none());
        press(&mut sh, KeyCode::Down);
        press(&mut sh, KeyCode::Enter);
        assert_eq!(sh.w.pressed, 1);
        press(&mut sh, KeyCode::Esc);
        assert_eq!(sh.screen, Screen::Main);
        press(&mut sh, KeyCode::Char('q'));
        assert!(sh.quit);
    }

    #[test]
    fn q_types_into_fields_instead_of_quitting() {
        let mut sh = shell(false);
        sh.toggle_settings();
        sh.open_edit(Set::Name);
        press(&mut sh, KeyCode::Char('q'));
        assert!(!sh.quit);
        press(&mut sh, KeyCode::Esc);
        assert!(sh.editing.is_none() && sh.w.name.is_empty());
    }

    #[test]
    fn picker_previews_and_cancel_restores() {
        let mut sh = shell(false);
        sh.toggle_settings();
        let accent = ColorRow::Color(ColorSlot::Accent);
        sh.open_picker(accent);
        for c in "123456".chars() {
            press(&mut sh, KeyCode::Char(c));
        }
        assert_eq!(
            accent.color(&sh.w.colors),
            Some((0x12, 0x34, 0x56)),
            "typed over"
        );
        press(&mut sh, KeyCode::Esc);
        let before = accent.color(&sh.w.colors);
        sh.open_picker(accent);
        sh.picker_hit(picker::Hit::Color((1, 2, 3), false));
        assert_eq!(accent.color(&sh.w.colors), Some((1, 2, 3)));
        press(&mut sh, KeyCode::Esc);
        assert!(sh.picking.is_none());
        assert_eq!(accent.color(&sh.w.colors), before);
        assert_eq!(sh.screen, Screen::Settings, "Esc closed the picker only");
    }

    #[test]
    fn clicks_reach_the_widget_with_their_area() {
        let mut sh = shell(false);
        draw(&mut sh);
        mouse(&mut sh, MouseEventKind::Down(MouseButton::Left), 2, 1);
        assert_eq!(
            sh.w.acted,
            vec![Click {
                px: (25, 30),
                area: Rect::new(1, 1, 3, 1)
            }]
        );
    }

    #[test]
    fn the_move_button_shows_in_the_settings_and_starts_draga() {
        let mut sh = shell(true);
        hover(&mut sh);
        let screen = draw(&mut sh);
        assert!(
            screen.lines().next().unwrap().starts_with("╭─≡─"),
            "{screen}"
        );
        mouse(&mut sh, MouseEventKind::Down(MouseButton::Left), 4, 0);
        assert!(!sh.moving, "no move button on the main screen");
        sh.screen = Screen::Settings;
        let screen = draw(&mut sh);
        let top: Vec<char> = screen.lines().next().unwrap().chars().collect();
        let bar = ((GRID.cols - frame::GRIP_W) / 2) as usize;
        let at: String = top[bar - 1..bar + 7].iter().collect();
        assert_eq!(at, format!("─{GRIP}─"), "a grab bar mid-edge\n{screen}");
        assert!(!screen.contains('✥'), "{screen}");
        mouse(
            &mut sh,
            MouseEventKind::Down(MouseButton::Left),
            bar as u16 + 3,
            0,
        );
        assert!(sh.moving, "draga started");
    }

    #[test]
    fn the_menu_shows_while_the_pointer_is_near_and_leaves_the_frame_whole() {
        let mut sh = shell(false);
        let screen = draw(&mut sh);
        assert!(screen.lines().next().unwrap().ends_with("──╮"), "{screen}");
        assert!(
            !screen.contains('≡'),
            "hidden until the pointer comes\n{screen}"
        );
        mouse(&mut sh, MouseEventKind::Moved, 20, 6);
        assert!(sh.quiet, "a move elsewhere draws nothing");
        hover(&mut sh);
        assert!(!sh.quiet, "coming near shows it");
        let screen = draw(&mut sh);
        assert!(screen.lines().next().unwrap().ends_with("──╮"), "{screen}");
        assert!(
            screen.lines().next().unwrap().starts_with("╭─≡"),
            "{screen}"
        );
        let later = Instant::now() + HOVER_HOLD;
        assert!(sh.wait(Instant::now()).is_some_and(|d| d <= HOVER_HOLD));
        sh.tick(later);
        assert!(
            !draw(&mut sh).contains('≡'),
            "gone a while after the pointer"
        );
    }

    #[test]
    fn outside_a_panel_the_menu_opens_on_press() {
        let mut sh = shell(false);
        hover(&mut sh);
        draw(&mut sh);
        mouse(&mut sh, MouseEventKind::Down(MouseButton::Left), 2, 0);
        assert_eq!(sh.screen, Screen::Settings);
    }

    #[test]
    fn in_a_panel_a_short_click_opens_settings_and_a_hold_moves() {
        let mut sh = shell(true);
        hover(&mut sh);
        let screen = draw(&mut sh);
        assert!(
            screen.lines().next().unwrap().starts_with("╭─≡"),
            "{screen}"
        );
        mouse(&mut sh, MouseEventKind::Down(MouseButton::Left), 2, 0);
        assert_eq!(sh.screen, Screen::Main);
        assert!(sh.wait(Instant::now()).is_some());
        mouse(&mut sh, MouseEventKind::Up(MouseButton::Left), 2, 0);
        assert_eq!(sh.screen, Screen::Settings);

        let top = draw(&mut sh).lines().next().unwrap().to_string();
        // `≡` stays put, the screen's name fixed after it.
        assert!(top.starts_with(&format!("╭─{MENU}┐settings┌─")), "{top:?}");
        mouse(&mut sh, MouseEventKind::Down(MouseButton::Left), 2, 0);
        sh.tick(Instant::now() + crate::hold::HOLD);
        assert!(sh.moving, "draga started");
        mouse(&mut sh, MouseEventKind::Up(MouseButton::Left), 2, 0);
        assert_eq!(
            sh.screen,
            Screen::Settings,
            "the release after a hold is no click"
        );
    }

    #[test]
    fn placed_moves_the_panel_and_keeps_its_size() {
        let mut sh = shell(true);
        sh.moving = true;
        sh.handle(Msg::Placed(Ok(Some(Place {
            x: 300,
            y: 40,
            width: 1,
            height: 1,
        }))));
        assert!(!sh.moving);
        assert_eq!((sh.w.panel.x, sh.w.panel.y), (300, 40));
        assert_eq!(sh.cx.panel.map(|p| (p.width, p.height)), Some((200, 100)));
        assert!(sh.cx.take_escapes().contains("margin-left=300"));
    }

    #[test]
    fn fit_panel_resizes_to_the_widgets_size() {
        let mut sh = shell(true);
        let i = row_of(&sh, Item::App(Set::Big));
        sh.toggle_settings();
        sh.list_hit(list::Hit::Step(i, 1));
        sh.settle();
        assert_eq!(sh.cx.panel.map(|p| (p.width, p.height)), Some((400, 200)));
        assert_eq!((sh.w.panel.width, sh.w.panel.height), (400, 200));
        assert!(sh.cx.take_escapes().contains("columns=400px"));
    }

    #[test]
    fn a_typing_widget_gets_the_shells_keys_and_pastes() {
        let mut sh = shell(true);
        sh.w.typed = Some(String::new());
        for c in "quest".chars() {
            press(&mut sh, KeyCode::Char(c));
        }
        press(&mut sh, KeyCode::Tab);
        sh.handle(Msg::Input(Event::Paste(" s".into())));
        assert_eq!(sh.w.typed.as_deref(), Some("quest s"));
        assert!(
            !sh.quit && sh.screen == Screen::Main,
            "q, s and Tab were letters"
        );
        sh.handle(Msg::Input(Event::FocusLost));
        assert_eq!(sh.w.focused, Some(false));
        sh.handle(Msg::Input(Event::Key(KeyEvent::new(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL,
        ))));
        assert!(sh.quit, "Ctrl+C still quits");

        let mut idle = shell(false);
        press(&mut idle, KeyCode::Char('q'));
        assert!(idle.quit, "not typing: q quits");
    }

    #[test]
    fn cx_asks_a_panel_for_the_keyboard_only_in_a_panel() {
        let mut sh = shell(true);
        sh.cx.keyboard(true);
        assert_eq!(sh.cx.take_escapes(), panel::keyboard(true));
        let mut term = shell(false);
        term.cx.keyboard(true);
        assert_eq!(term.cx.take_escapes(), "");
    }

    #[test]
    fn panels_are_trimmed_to_whole_cells_once_per_size() {
        let mut sh = shell(true);
        sh.snap_panel();
        assert!(sh.cx.take_escapes().contains("\"columns=60\",\"lines=12\""));
        sh.snap_panel();
        assert_eq!(sh.cx.take_escapes(), "", "the same cells: nothing to send");
        // A new size in px leaves a strip again: trimmed once the new size arrives.
        sh.fit_panel();
        sh.cx.take_escapes();
        sh.snap_panel();
        assert!(sh.cx.take_escapes().contains("\"columns=60\""));

        let mut term = shell(false);
        term.snap_panel();
        assert_eq!(term.cx.take_escapes(), "", "not in a panel");
    }

    #[test]
    fn in_a_terminal_the_frame_keeps_the_terminal_background() {
        let mut sh = shell(false);
        let mut t = Terminal::new(TestBackend::new(20, 5)).unwrap();
        t.draw(|f| sh.draw(f)).unwrap();
        assert_eq!(
            t.backend().buffer()[(3, 2)].bg,
            ratatui::style::Color::Reset
        );
    }

    #[test]
    fn any_size_draws() {
        for panel in [false, true] {
            for cols in 1..40 {
                for rows in 1..8 {
                    let mut sh = shell(panel);
                    sh.cx.grid.cols = cols;
                    sh.cx.grid.rows = rows;
                    draw(&mut sh);
                    sh.toggle_settings();
                    draw(&mut sh);
                    sh.open_picker(ColorRow::Color(ColorSlot::Border));
                    draw(&mut sh);
                }
            }
        }
    }

    #[test]
    fn a_move_that_cant_start_draga_says_so_on_a_position_row() {
        let mut sh = shell(true);
        assert!(!sh.items().contains(&Item::Position));
        sh.handle(Msg::Placed(Err("can't run draga".into())));
        assert!(!sh.moving);
        let position = sh
            .rows()
            .into_iter()
            .find(|r| r.label == "Position")
            .unwrap();
        assert_eq!(
            position.kind,
            Kind::Action {
                text: "[ no draga: retry ]".into(),
                enabled: true
            }
        );
        sh.handle(Msg::Placed(Ok(None)));
        assert!(
            !sh.items().contains(&Item::Position),
            "gone once a move works"
        );
    }

    #[test]
    fn a_gradient_swatch_opens_its_stops_picker() {
        let mut sh = shell(false);
        sh.toggle_settings();
        let i = (sh.items().iter())
            .position(|it| *it == Item::Color(ColorRow::Gradient))
            .unwrap();
        sh.list_hit(list::Hit::PickStop(i, 1));
        let picking = sh.picking.as_ref().map(|(r, _)| *r);
        assert_eq!(picking, Some(ColorRow::Color(ColorSlot::Gradient(1))));
    }

    /// The next message on `rx` that `want` matches, skipping others (another test's
    /// signal reaches this process's watchers too).
    fn next_matching(rx: &mpsc::Receiver<Msg<i32>>, want: fn(&Msg<i32>) -> bool) -> Msg<i32> {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let msg = rx
                .recv_timeout(left)
                .expect("the signal arrives as a message");
            if want(&msg) {
                return msg;
            }
        }
    }

    #[test]
    fn the_signals_open_settings_and_reload_the_panel() {
        let (tx, rx) = mpsc::channel();
        watch_signals::<i32>(tx).expect("the signals are watched");
        signal_hook::low_level::raise(OPEN_SETTINGS).expect("raised");
        next_matching(&rx, |m| matches!(m, Msg::OpenSettings));
        let mut sh = shell(true);
        // Not through the ask file, which another test may be writing.
        sh.asked_for("");
        assert_eq!(sh.screen, Screen::Settings);
        sh.open_picker(ColorRow::Color(ColorSlot::Border));
        sh.handle(Msg::OpenSettings);
        assert_eq!(sh.screen, Screen::Settings, "stays open");
        assert!(sh.picking.is_some(), "the picker too");

        signal_hook::low_level::raise(RELOAD_PANEL).expect("raised, and caught");
        let msg = next_matching(&rx, |m| matches!(m, Msg::ReloadPanel));
        assert!(matches!(msg, Msg::ReloadPanel));
    }

    #[test]
    fn reloading_the_panel_applies_its_files_look_and_keeps_its_place() {
        let dir = std::env::temp_dir().join(format!("rammi-reload-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        // Every look key set, so rammi.toml's don't matter here.
        std::fs::write(
            &path,
            "[panel]\nx = 900\nlook = \"own\"\ntint = 0.8\nblur = 20\ncorner_radius = 0\n\
             aberration = 0\nshaders = []\n",
        )
        .unwrap();
        let mut sh = shell(true);
        sh.w.panel.x = 5;
        sh.config_path = path.clone();
        sh.handle(Msg::ReloadPanel);
        let p = sh.w.panel();
        assert_eq!((p.tint, p.blur, p.look), (0.8, 20, crate::panel::Look::Own));
        assert_eq!(p.x, 5, "the place stays the running one");
        let sent = sh.cx.take_escapes();
        assert!(sent.contains("\"cmd\":\"load-config\""), "{sent}");
        assert!(sent.contains("\"background_opacity=0.8\""), "{sent}");
        assert!(sent.contains("\"transparent_background_colors=#010101@0.8\""));
        assert!(sent.contains("\"background_blur=20\""));
        assert!(sent.contains("\"ignore_overrides\":true"));
        assert!(
            !sent.contains("custom_shaders"),
            "no shaders: none left over"
        );

        let mut term = shell(false);
        term.config_path = path;
        term.handle(Msg::ReloadPanel);
        assert_eq!(term.w.panel().tint, Panel::default().tint, "not in a panel");
        assert_eq!(term.cx.take_escapes(), "");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reloading_takes_the_files_colors_in_a_terminal_too() {
        let dir = std::env::temp_dir().join(format!("rammi-recolor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "[colors]\ntheme = \"nord\"\ntext = \"#010203\"\n").unwrap();
        let mut term = shell(false);
        term.config_path = path;
        term.handle(Msg::ReloadPanel);
        let c = term.w.colors();
        assert_eq!((c.theme.as_str(), c.text.as_str()), ("nord", "#010203"));
        let nord = &crate::colors::theme("nord").unwrap().colors;
        assert_eq!(c.border, nord.border, "the rest from the theme");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_move_left_in_the_ask_file_starts_a_move_instead_of_the_settings() {
        let mut sh = shell(true);
        sh.handle(Msg::OpenSettings);
        assert_eq!(sh.screen, Screen::Settings, "nothing asked: the settings");
        sh.toggle_settings();
        let path = ask_path(std::process::id());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, ASK_MOVE).unwrap();
        sh.handle(Msg::OpenSettings);
        assert!(sh.moving && sh.screen == Screen::Main);
        assert!(!path.exists(), "the request is taken");
        std::fs::write(&path, ASK_RESTART).unwrap();
        sh.handle(Msg::OpenSettings);
        assert!(sh.quit && sh.restart, "ends to be started again");
    }

    #[test]
    fn a_row_request_works_the_row_live_and_an_unknown_one_reloads() {
        let mut sh = shell(true);
        let ask = |sh: &mut Shell<Toy>, word: &str| sh.asked_for(word);
        ask(&mut sh, "row\tCount\t0\tchange\t-1");
        ask(&mut sh, "row\tName\t0\ttext\tnew name");
        ask(&mut sh, "row\tReset\t0\tpress");
        assert_eq!(
            (sh.w.count, sh.w.name.as_str(), sh.w.pressed),
            (-1, "new name", 1)
        );
        assert!(!sh.quit && sh.screen == Screen::Main);
        ask(&mut sh, "row\tNo such row\t0\tchange\t1");
        assert!(
            sh.quit && sh.reload && !sh.restart,
            "reads its file again instead"
        );
        let mut sh = shell(true);
        ask(&mut sh, ASK_RELOAD);
        assert!(sh.quit && sh.reload);
    }
}

//! Desktop panel: re-running the widget inside `kitten panel`, changing that panel, and
//! moving it with draga.

use std::io;
use std::os::unix::process::CommandExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use crate::color;
use crate::shaders::Aberration;

/// The `[panel]` table: where the panel sits and how kitty draws it. Sizes in logical px.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Panel {
    pub x: i32,
    pub y: i32,
    /// Used by widgets that size in px; preset-sized widgets ignore these.
    pub width: u32,
    pub height: u32,
    /// Monitor connector name, e.g. `DP-1`; empty for the focused one.
    pub output: String,
    pub font_size: f32,
    /// Opacity of the inside color, 0-1.
    pub tint: f32,
    /// Blur behind the panel, kitty's `background_blur`; 0 = off. On Wayland kitty only
    /// asks the compositor to blur (KWin's blur protocol), and the compositor's own setting
    /// decides how strong; the number is the radius only on macOS. kitty sets it when the
    /// panel opens: a change shows once the panel is started again.
    pub blur: u32,
    /// kitty config file for the panel; empty for kitty's own.
    pub kitty_config: String,
    /// Round the panel's corners, in logical px; 0 for square. Needs kitty's custom shaders
    /// (`shaders` module).
    pub corner_radius: f32,
    /// Chromatic aberration (`shaders` module): a number (the split, logical px) or a table.
    pub aberration: Aberration,
    /// More kitty custom shaders for the panel, e.g. `bloom` (kitty's names, or paths).
    pub shaders: Vec<String>,
    /// Whether the look (`LOOK_KEYS`) is this panel's own or follows rammi.toml. Own: saves
    /// keep those keys even where they match rammi.toml.
    #[serde(skip_serializing_if = "Look::is_shared")]
    pub look: Look,
    /// The draga binary used to move the panel.
    pub draga: String,
    /// Where to go by which screens are on: the first entry whose screen is connected
    /// and on wins (e.g. the ultrawide when docked, else the laptop's own screen). Moves
    /// are saved into the entry in use. Empty: `x`, `y` and `output` above.
    #[serde(rename = "place", skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<ScreenPlace>,
    /// The entry of `places` in use.
    #[serde(skip)]
    pub active: Option<usize>,
    /// The connector of the screen that entry matched.
    #[serde(skip)]
    pub screen_output: Option<String>,
}

/// The `[panel]` keys of the panel's look: what `apply` changes in a running panel (all but
/// `blur` live).
pub const LOOK_KEYS: &[&str] = &["tint", "blur", "corner_radius", "aberration", "shaders"];

/// `[panel] look`: `shared` (the default; rammi.toml's look, key by key under the widget's
/// own) or `own` (the widget's file keeps its look keys, so it no longer follows rammi.toml).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    #[default]
    Shared,
    Own,
}

impl Look {
    pub fn is_shared(&self) -> bool {
        *self == Look::Shared
    }
}

/// A position on one screen. `screen`: `builtin` (the laptop's own screen), a native
/// resolution such as `7680x2160` (connector names can swap between boots), or a
/// connector name such as `DP-1`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScreenPlace {
    pub screen: String,
    pub x: i32,
    pub y: i32,
    /// For widgets sized freely (draga resizes). A preset-sized widget usually leaves them
    /// out; given both, they win over its preset (`Panel::place_size`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

impl Panel {
    /// The monitor to open on: the screen the place in use matched, else `output`.
    pub fn output_name(&self) -> &str {
        self.screen_output.as_deref().unwrap_or(&self.output)
    }

    /// Takes the first place whose screen is in `screens`: its position (and size) and
    /// that screen's connector. Returns false when `places` is set but none matches.
    pub fn pick_screen(&mut self, screens: &[crate::screens::Screen]) -> bool {
        let found = self.places.iter().enumerate().find_map(|(i, p)| {
            screens
                .iter()
                .find(|s| s.matches(&p.screen))
                .map(|s| (i, p.clone(), s.name.clone()))
        });
        let Some((i, p, name)) = found else {
            (self.active, self.screen_output) = (None, None);
            return self.places.is_empty();
        };
        (self.x, self.y) = (p.x, p.y);
        if let (Some(w), Some(h)) = (p.width, p.height) {
            (self.width, self.height) = (w, h);
        }
        (self.active, self.screen_output) = (Some(i), Some(name));
        true
    }

    /// Like `pick_screen`, but waits (checking every 5 s) until a place's screen is on:
    /// after docking or a monitor waking, screens take a moment to come back.
    /// Says so once on stderr (the service's log), since nothing shows meanwhile.
    pub fn wait_for_screen(&mut self) {
        let mut said = false;
        while !self.pick_screen(&crate::screens::connected()) {
            if !said {
                let wanted: Vec<&str> = self.places.iter().map(|p| p.screen.as_str()).collect();
                eprintln!(
                    "rammi: waiting for a screen this panel has a place on ({}); none is connected",
                    wanted.join(", ")
                );
                said = true;
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
    }

    /// The size the place in use keeps, if it has both: a preset-sized widget opens its
    /// panel at this instead of its preset's size.
    pub fn place_size(&self) -> Option<(u32, u32)> {
        let p = self.places.get(self.active?)?;
        Some((p.width?, p.height?))
    }

    /// Takes the look (`LOOK_KEYS` and `look`) from `from`, keeping the rest.
    pub fn set_look(&mut self, from: &Panel) {
        self.tint = from.tint;
        self.blur = from.blur;
        self.corner_radius = from.corner_radius;
        self.aberration = from.aberration;
        self.shaders = from.shaders.clone();
        self.look = from.look;
    }

    /// Whether the look needs kitty's custom shaders.
    pub fn shaded(&self) -> bool {
        self.corner_radius > 0.0 || self.aberration.split > 0.0 || !self.shaders.is_empty()
    }

    /// Saves the position (and size, if the entry keeps one) into the place in use.
    pub fn remember_place(&mut self) {
        let (x, y, w, h) = (self.x, self.y, self.width, self.height);
        if let Some(p) = self.active.and_then(|i| self.places.get_mut(i)) {
            (p.x, p.y) = (x, y);
            if p.width.is_some() {
                (p.width, p.height) = (Some(w), Some(h));
            }
        }
    }
}

impl Default for Panel {
    fn default() -> Self {
        Panel {
            x: 40,
            y: 40,
            width: 540,
            height: 110,
            output: String::new(),
            font_size: 10.0,
            tint: 0.35,
            blur: 0,
            kitty_config: String::new(),
            corner_radius: 0.0,
            aberration: Aberration::default(),
            shaders: Vec::new(),
            look: Look::Shared,
            draga: "draga".into(),
            places: Vec::new(),
            active: None,
            screen_output: None,
        }
    }
}

/// A panel size: logical px, or terminal cells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Px(u32, u32),
    Cells(u16, u16),
}

impl Size {
    fn options(self) -> [String; 2] {
        match self {
            Size::Px(w, h) => [format!("columns={w}px"), format!("lines={h}px")],
            Size::Cells(c, l) => [format!("columns={c}"), format!("lines={l}")],
        }
    }
}

/// The file, named in this variable, where the panel's copy says how it ended
/// (`shell::Ended`): kitty's own exit code is always 0.
pub const ENDED_ENV: &str = "RAMMI_ENDED";

/// Names the record that keeps a new panel's spot until the panel records its own place
/// (`settle`).
const KEPT_ENV: &str = "RAMMI_PANEL_KEPT";
/// What the panel was opened with that only opening it again can change (`opened_as`),
/// for the copy inside to compare after a reload in place.
pub const OPENED_ENV: &str = "RAMMI_PANEL_OPENED";

/// The part of how a panel opens that kitty can't be told afterwards: its screen and
/// config file.
pub fn opened_as(p: &Panel) -> String {
    format!("{}|{}", p.output_name(), p.kitty_config)
}

/// Inside a panel: ends this copy for the launcher to open the panel again
/// (`shell::Ended::Restart`).
pub fn reopen() -> ! {
    if let Some(file) = std::env::var_os(ENDED_ENV) {
        let _ = std::fs::write(file, "restart");
    }
    std::process::exit(75)
}

/// How many times in a row the panel closed without saying so (`exec`).
const FAILS_ENV: &str = "RAMMI_PANEL_FAILS";

fn ended_file(app_id: &str) -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(|d| PathBuf::from(d).join("rammi"))
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("{app_id}-{}.ended", std::process::id()))
}

/// Runs a kitty panel (app id `app_id`) with this binary inside as `--in-panel <args>`, and
/// waits for it. Closed from its settings: exits 0. Closed to be started again (its screen
/// changed), or by kitty (its screen went away), or crashed: runs this program again from
/// the start, so the config and the screens are read afresh; a crash after 3 s, giving up
/// after 5 in a row. Only returns on failure.
pub fn exec(p: &Panel, app_id: &str, size: Size, args: &[String]) -> io::Error {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => return e,
    };
    let ended = ended_file(app_id);
    if let Some(dir) = ended.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::remove_file(&ended);
    let mut cmd = Command::new("kitten");
    cmd.env(ENDED_ENV, &ended);
    cmd.env(OPENED_ENV, opened_as(p));
    cmd.env(KEPT_ENV, places_dir().join(std::process::id().to_string()));
    cmd.args([
        "panel",
        "--edge=none",
        "--layer=bottom",
        "--focus-policy=not-allowed",
        &format!("--app-id={app_id}"),
        &format!("--margin-left={}", p.x),
        &format!("--margin-top={}", p.y),
    ]);
    cmd.args(size.options().map(|o| format!("--{o}")));
    if !p.output_name().is_empty() {
        cmd.arg(format!("--output-name={}", p.output_name()));
    }
    if !p.kitty_config.is_empty() {
        cmd.arg(format!("--config={}", p.kitty_config));
    }
    for o in options(p) {
        cmd.args(["-o", &o]);
    }
    cmd.arg(&exe).arg("--in-panel").args(args);
    // The panel closes with this process: stop signals (a service manager, the bench,
    // Ctrl+C) are caught and passed on to kitty. A parent-death signal doesn't work here,
    // kitty doesn't keep it, so a launcher killed outright (SIGKILL) leaves its panel; a
    // systemd unit still stops both, since it stops every process in the unit.
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [SIGTERM, SIGINT, SIGHUP] {
        if let Err(e) = signal_hook::flag::register(sig, Arc::clone(&stop)) {
            return e;
        }
    }
    let started = std::time::Instant::now();
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return e,
    };
    if let Err(e) = wait_or_stop(&mut child, &stop) {
        return e;
    }
    if stop.load(Ordering::Relaxed) {
        let _ = std::fs::remove_file(&ended);
        std::process::exit(0);
    }
    let how = std::fs::read_to_string(&ended).unwrap_or_default();
    let _ = std::fs::remove_file(&ended);
    let before = std::env::var(FAILS_ENV)
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    let fails = match after_panel(&how, started.elapsed(), before) {
        AfterPanel::Exit => std::process::exit(0),
        AfterPanel::GiveUp => return io::Error::other("the panel keeps closing"),
        AfterPanel::Again(0) => 0,
        AfterPanel::Again(n) => {
            std::thread::sleep(std::time::Duration::from_secs(3));
            n
        }
    };
    Command::new(exe)
        .args(std::env::args_os().skip(1))
        .env(FAILS_ENV, fails.to_string())
        .exec()
}

/// The kitty options a panel opens with (`-o`), and `apply` sends again.
fn options(p: &Panel) -> Vec<String> {
    vec![
        format!("font_size={}", p.font_size),
        // The whole panel is tinted, like a terminal's own background: the cells, and the
        // strip left over where the panel's size isn't a whole number of cells, so the
        // corners round as one piece instead of a square box inside a rounded one.
        format!("background={}", color::to_hex(color::FILL)),
        format!("background_opacity={}", p.tint),
        format!("background_blur={}", p.blur),
        "window_padding_width=0".into(),
        "cursor_blink_interval=0".into(),
        "confirm_os_window_close=0".into(),
        // Cells filled with `FILL` match the rest.
        format!(
            "transparent_background_colors={}@{}",
            color::to_hex(color::FILL),
            p.tint
        ),
        // Lets the app move its own panel (remote control over its tty).
        "allow_remote_control=yes".into(),
        // Ctrl+V pastes too (kitty's default is Ctrl+Shift+V), for typing into fields.
        "map ctrl+v paste_from_clipboard".into(),
    ]
}

/// Escape sequence that, sent from inside the panel, gives it `p`'s look at once: kitty
/// reloads its config with the options the panel opened with, at `p`'s values, plus its
/// custom shaders (`shaders::custom_shaders` at `scale`, device px per logical px).
/// Opacity, corners, aberration and shaders change live; blur doesn't (kitty asks the
/// compositor for it only when a window opens).
///
/// The reload drops the options of earlier reloads (and of the launch, sent again here), so
/// shaders turned off go away and the list doesn't grow; `font_size` is `p`'s, so pass the
/// panel the app started with, with only its look changed (`Panel::set_look`).
pub fn apply(p: &Panel, scale: f64) -> String {
    let mut o = options(p);
    // A failed write leaves the panel unshaded.
    if let Ok(Some(v)) = crate::shaders::custom_shaders(p, scale) {
        o.push(format!("custom_shaders={v}"));
    }
    load_config(&o, true)
}

/// Escape sequence asking kitty to reload its config with `overrides`; `replace`: instead
/// of the launch's and earlier reloads' overrides, not on top of them.
pub fn load_config(overrides: &[String], replace: bool) -> String {
    let list = overrides
        .iter()
        .map(|o| format!("\"{}\"", o.replace('\\', "\\\\").replace('"', "\\\"")))
        .collect::<Vec<_>>()
        .join(",");
    let ignore = if replace {
        ",\"ignore_overrides\":true"
    } else {
        ""
    };
    format!(
        "\x1bP@kitty-cmd{{\"cmd\":\"load-config\",\"version\":[0,51,0],\"no_response\":true,\
         \"payload\":{{\"paths\":[],\"override\":[{list}]{ignore}}}}}\x1b\\"
    )
}

/// Asks kitty (remote control over the terminal, which the window must allow) to make this
/// program's own OS window `cols` by `rows` cells. A window the desktop tiles stays as it is.
pub fn resize_window(cols: u16, rows: u16) -> String {
    format!(
        "\x1bP@kitty-cmd{{\"cmd\":\"resize-os-window\",\"version\":[0,51,0],\"no_response\":true,\
         \"payload\":{{\"self\":true,\"action\":\"resize\",\"unit\":\"cells\",\
         \"width\":{cols},\"height\":{rows}}}}}\x1b\\"
    )
}

/// Waits for kitty to exit. Once `stop` is set (a stop signal came), asks kitty to close
/// and, if it hasn't after `GRACE`, kills it.
fn wait_or_stop(child: &mut std::process::Child, stop: &AtomicBool) -> io::Result<()> {
    const GRACE: std::time::Duration = std::time::Duration::from_secs(2);
    let tick = std::time::Duration::from_millis(100);
    let mut asked: Option<std::time::Instant> = None;
    loop {
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        if stop.load(Ordering::Relaxed) {
            match asked {
                None => {
                    if let Some(pid) = rustix::process::Pid::from_raw(child.id() as i32) {
                        let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
                    }
                    asked = Some(std::time::Instant::now());
                }
                Some(t) if t.elapsed() > GRACE => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Ok(());
                }
                Some(_) => {}
            }
        }
        std::thread::sleep(tick);
    }
}

#[derive(Debug, PartialEq)]
enum AfterPanel {
    Exit,
    /// Start again; the count of closes in a row that weren't asked for.
    Again(u32),
    GiveUp,
}

/// What `exec` does once kitty closes: by what the panel's copy wrote (`how`), how long it
/// ran, and how many unasked-for closes came before.
fn after_panel(how: &str, ran: std::time::Duration, before: u32) -> AfterPanel {
    match how.trim() {
        "closed" => AfterPanel::Exit,
        "restart" => AfterPanel::Again(0),
        _ => match if ran.as_secs() > 60 { 1 } else { before + 1 } {
            n if n > 5 => AfterPanel::GiveUp,
            n => AfterPanel::Again(n),
        },
    }
}

/// Panel position and size, logical px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Where the running panels record their places (`record_place`), a file per process.
fn places_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("rammi")
        .join("panels")
}

/// Records where this process's panel is, on which output, for the other panels to snap
/// to while one of them is moved (`others`).
pub fn record_place(output: &str, at: Place) {
    let pid = std::process::id();
    let started = started(Path::new("/proc"), pid).unwrap_or_default();
    record_place_in(&places_dir(), pid, &started, output, at);
    if let Some(kept) = std::env::var_os(KEPT_ENV) {
        let _ = std::fs::remove_file(kept);
    }
}

/// Between new panels, and from the screen's edges, logical px.
const APART: i32 = 24;

/// A free spot for a panel that has never been placed: down from its default place, then in
/// further columns, clear of the panels that are open. The spot is saved in its config file
/// (`save`), so it opens there from now on, and kept from other panels starting now.
pub fn settle(p: &mut Panel, file: &Path, save: bool) {
    let dir = places_dir();
    let _ = std::fs::create_dir_all(&dir);
    // One at a time: panels enabled together start together. Released when dropped.
    let lock = std::fs::File::create(dir.join("lock"));
    let _held = lock.as_ref().map(|f| f.lock());
    let screens = crate::screens::connected();
    let name = p.output_name().to_string();
    let screen = screens.iter().find(|s| s.name == name).or(screens.first());
    let screen = screen.map_or((1280, 720), |s| logical(s.mode));
    let at = Place {
        x: p.x,
        y: p.y,
        width: p.width,
        height: p.height,
    };
    let at = free_spot(at, &others(&name), screen);
    (p.x, p.y) = (at.x, at.y);
    record_place(&name, at);
    if save && let Err(e) = crate::config::save_place(file, at.x, at.y) {
        eprintln!("can't save the panel's place: {e}");
    }
}

/// A screen's size in logical px, or less: the scale isn't known here, but large screens
/// are likely scaled up.
fn logical((w, h): (u32, u32)) -> (i32, i32) {
    let by = if h >= 1600 { 2 } else { 1 };
    ((w / by) as i32, (h / by) as i32)
}

/// `want`, or the first place right of or below it where it is `APART` from all of `taken`
/// and on the screen, by columns; `want` if there is none.
fn free_spot(want: Place, taken: &[Place], screen: (i32, i32)) -> Place {
    let (w, h) = (want.width as i32, want.height as i32);
    let far = |at: &Place| (at.x + at.width as i32, at.y + at.height as i32);
    let mut xs = vec![want.x];
    let mut ys = vec![want.y];
    for t in taken {
        let (right, bottom) = far(t);
        xs.push(right + APART);
        ys.push(bottom + APART);
    }
    for list in [&mut xs, &mut ys] {
        list.sort_unstable();
        list.dedup();
    }
    let clear = |x: i32, y: i32| {
        taken.iter().all(|t| {
            let (right, bottom) = far(t);
            x >= right + APART
                || x + w + APART <= t.x
                || y >= bottom + APART
                || y + h + APART <= t.y
        })
    };
    let fits = |x: i32, y: i32| x + w <= screen.0 && y + h <= screen.1;
    let spots = xs.iter().flat_map(|&x| ys.iter().map(move |&y| (x, y)));
    spots
        .filter(|&(x, y)| x >= want.x && y >= want.y)
        .find(|&(x, y)| fits(x, y) && clear(x, y))
        .map_or(want, |(x, y)| Place { x, y, ..want })
}

/// When process `pid` started, as `proc`'s stat has it (clock ticks after boot): with the
/// pid it names one process, however pids are reused.
fn started(proc: &Path, pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(proc.join(pid.to_string()).join("stat")).ok()?;
    // The fields after the command, which is in parentheses and may hold spaces.
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(19).map(str::to_string)
}

fn record_place_in(dir: &Path, pid: u32, started: &str, output: &str, at: Place) {
    let text = format!(
        "{output}\n{} {} {} {}\n{started}\n",
        at.x, at.y, at.width, at.height
    );
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join(pid.to_string()), text);
}

/// Takes this process's panel off the record: it is closing.
pub fn forget_place() {
    let _ = std::fs::remove_file(places_dir().join(std::process::id().to_string()));
}

/// The other panels now on `output`, as they recorded themselves.
pub fn others(output: &str) -> Vec<Place> {
    others_in(
        &places_dir(),
        Path::new("/proc"),
        std::process::id(),
        output,
    )
}

/// `others`, with the folders named; a record whose process is gone from `proc` (or whose
/// pid is another process's by now) is removed. A panel on the default output (no name)
/// counts as on any: which monitor that is isn't known here.
fn others_in(dir: &Path, proc: &Path, me: u32, output: &str) -> Vec<Place> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        if pid == me {
            continue;
        }
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        let mut lines = text.lines();
        let (on, place, was) = (lines.next(), lines.next(), lines.next());
        // A record without a start time (an older build's) names no process for sure.
        let now = started(proc, pid);
        if now.is_none() || now.as_deref() != was {
            let _ = std::fs::remove_file(e.path());
            continue;
        }
        let on = on.unwrap_or_default();
        if on != output && !on.is_empty() && !output.is_empty() {
            continue;
        }
        found.extend(place.and_then(parse_place));
    }
    found.sort_by_key(|p| (p.x, p.y));
    found
}

/// Escape sequence asking kitty to change the panel this app runs in; `options` use
/// `kitten panel`'s names without the dashes.
fn update_panel(options: &[String]) -> String {
    let list = options
        .iter()
        .map(|o| format!("\"{o}\""))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "\x1bP@kitty-cmd{{\"cmd\":\"resize-os-window\",\"version\":[0,51,0],\"no_response\":true,\
         \"payload\":{{\"action\":\"os-panel\",\"incremental\":true,\"os_panel\":[{list}]}}}}\x1b\\"
    )
}

/// Move and resize the panel.
pub fn place(to: Place) -> String {
    update_panel(&[
        format!("margin-left={}", to.x),
        format!("margin-top={}", to.y),
        format!("columns={}px", to.width),
        format!("lines={}px", to.height),
    ])
}

/// Move the panel, keeping its size.
pub fn move_to(x: i32, y: i32) -> String {
    update_panel(&[format!("margin-left={x}"), format!("margin-top={y}")])
}

pub fn resize(size: Size) -> String {
    update_panel(&size.options())
}

/// Let the panel take keyboard focus when clicked (for typing), or never.
pub fn keyboard(on: bool) -> String {
    let policy = if on { "on-demand" } else { "not-allowed" };
    update_panel(&[format!("focus-policy={policy}")])
}

/// How draga may resize: no smaller than `min` (logical px), and in whole `step`s if given
/// (e.g. `cell_size`, so the panel is always whole cells).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Resize {
    pub min: (u32, u32),
    pub step: Option<(f64, f64)>,
}

/// kitty's cell size in logical px at `font_size` (pt), measured with the widgets' font at
/// 120 % output scale: 8⅓ × 18⅓ at 10 pt. kitty's cells are whole device px, so at other
/// scales the real cell can differ by a fraction of a px.
pub fn cell_size(font_size: f32) -> (f64, f64) {
    let f = font_size as f64 / 10.0;
    (25.0 / 3.0 * f, 55.0 / 3.0 * f)
}

/// The panel size in logical px for `cols` × `rows` cells: rounded up, so kitty fits all of
/// them.
pub fn cells_px(font_size: f32, cols: u16, rows: u16) -> (u32, u32) {
    let (cw, ch) = cell_size(font_size);
    let px = |n: u16, c: f64| (n as f64 * c - 1e-6).ceil() as u32;
    (px(cols, cw), px(rows, ch))
}

/// The whole cells that fit `width` x `height` logical px, at least one each way.
pub fn cells_in(font_size: f32, width: u32, height: u32) -> (u16, u16) {
    let (cw, ch) = cell_size(font_size);
    let n = |px: u32, c: f64| ((px as f64 + 1e-6) / c).floor().max(1.0) as u16;
    (n(width, cw), n(height, ch))
}

/// `at` with its size cut to whole cells, as the panel is trimmed to be.
pub fn whole_cells(font_size: f32, at: Place) -> Place {
    let (cols, rows) = cells_in(font_size, at.width, at.height);
    let (width, height) = cells_px(font_size, cols, rows);
    Place {
        width,
        height,
        ..at
    }
}

/// The draga to run: the configured one if that file is there or the name is on `PATH`; else
/// (also for a path that went stale) its file name on `PATH`, one next to this program, or
/// the rammi checkout's own build (`<rammi>/draga/target/release/draga`, from
/// `<rammi>/<app>/target/release/<app>`).
pub fn draga_path(p: &Panel) -> PathBuf {
    let named = PathBuf::from(&p.draga);
    if named.is_file() || (!p.draga.contains('/') && on_path(&p.draga)) {
        return named;
    }
    // A path that went stale (a moved checkout) falls back to its file name.
    let name = named.file_name().map_or("draga".into(), PathBuf::from);
    if on_path(&name.to_string_lossy()) {
        return name;
    }
    let exe = std::env::current_exe().ok();
    let dir = exe.as_deref().and_then(Path::parent);
    let beside = dir.map(|d| d.join(&name));
    // A checkout's draga beside the app's, however deep the app sits under it
    // (`rammi/<app>/target/release`, `rammi/dev/mockups/<app>/target/release`).
    let checkout = dir
        .into_iter()
        .flat_map(Path::ancestors)
        .skip(1)
        .map(|up| up.join("draga/target/release").join(&name));
    beside
        .into_iter()
        .chain(checkout)
        .find(|c| c.is_file())
        .unwrap_or(named)
}

fn on_path(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|ps| std::env::split_paths(&ps).any(|d| d.join(name).is_file()))
}

/// Runs draga so the user can move the panel from `at`, and resize it if `resize` is given.
/// With `follow` it follows the pointer and a click places it (a new panel's first place).
/// Blocks until it closes; returns the new place, `None` if cancelled, or why draga
/// couldn't run.
pub fn pick_place(
    p: &Panel,
    at: Place,
    color: &str,
    resize: Option<Resize>,
    follow: bool,
) -> Result<Option<Place>, String> {
    let draga = draga_path(p);
    let mut cmd = Command::new(&draga);
    cmd.arg(format!(
        "--rect={},{},{},{}",
        at.x, at.y, at.width, at.height
    ))
    .arg(format!("--color={color}"))
    .stdin(Stdio::null())
    .stderr(Stdio::null());
    if follow {
        cmd.arg("--follow");
    }
    if let Some(r) = resize {
        cmd.arg("--resize")
            .arg(format!("--min-size={},{}", r.min.0, r.min.1));
        if let Some((w, h)) = r.step {
            cmd.arg(format!("--step={w},{h}"));
        }
    }
    if !p.output_name().is_empty() {
        cmd.arg(format!("--output={}", p.output_name()));
    }
    // The other panels on its screen: draga snaps to their edges and centers.
    for o in others(p.output_name()) {
        cmd.arg(format!(
            "--snap-to={},{},{},{}",
            o.x, o.y, o.width, o.height
        ));
    }
    let out = cmd
        .output()
        .map_err(|e| format!("can't run {} ({e})", draga.display()))?;
    Ok(out
        .status
        .success()
        .then(|| parse_place(&String::from_utf8_lossy(&out.stdout)))
        .flatten())
}

/// draga's `x y width height`.
fn parse_place(s: &str) -> Option<Place> {
    let v = s
        .split_whitespace()
        .map(str::parse::<f64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    match v[..] {
        [x, y, w, h] if w >= 1.0 && h >= 1.0 => Some(Place {
            x: x.round() as i32,
            y: y.round() as i32,
            width: w.round() as u32,
            height: h.round() as u32,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_panel_stays_closed_and_others_start_again_until_they_keep_failing() {
        use std::time::Duration;
        let s = Duration::from_secs(2);
        assert_eq!(after_panel("closed", s, 3), AfterPanel::Exit);
        assert_eq!(after_panel("restart\n", s, 3), AfterPanel::Again(0));
        assert_eq!(after_panel("", s, 0), AfterPanel::Again(1));
        assert_eq!(after_panel("", s, 5), AfterPanel::GiveUp);
        assert_eq!(
            after_panel("", Duration::from_secs(600), 5),
            AfterPanel::Again(1)
        );
    }

    #[test]
    fn blur_is_a_number_passed_at_launch_and_in_reloads() {
        let p: Panel = toml::from_str("blur = 20\ntint = 0.5").unwrap();
        assert_eq!(p.blur, 20);
        assert_eq!(Panel::default().blur, 0, "off by default");
        let o = options(&p);
        assert!(o.contains(&"background_blur=20".to_string()), "{o:?}");
        assert!(o.contains(&"background_opacity=0.5".to_string()));
        assert!(o.contains(&"transparent_background_colors=#010101@0.5".to_string()));
        let off = options(&Panel::default());
        assert!(
            off.contains(&"background_blur=0".to_string()),
            "always set: {off:?}"
        );
        let sent = apply(&p, 1.2);
        for o in &o {
            assert!(sent.contains(&format!("\"{o}\"")), "{o} in {sent}");
        }
    }

    #[test]
    fn apply_sends_the_shaders_and_set_look_keeps_the_place() {
        let mut p = Panel {
            corner_radius: 9.0,
            ..Panel::default()
        };
        assert!(p.shaded());
        let sent = apply(&p, 1.2);
        assert!(sent.contains("\"custom_shaders="), "{sent}");
        assert!(sent.contains("rammi-r11-"), "corners in device px: {sent}");
        let from = Panel {
            x: 1,
            tint: 0.9,
            blur: 5,
            look: Look::Own,
            shaders: vec!["bloom".into()],
            ..Panel::default()
        };
        p.x = 300;
        p.set_look(&from);
        assert_eq!((p.x, p.tint, p.blur, p.corner_radius), (300, 0.9, 5, 0.0));
        assert_eq!(
            (p.look, p.shaders.clone()),
            (Look::Own, vec!["bloom".to_string()])
        );
        let text = toml::to_string(&p).unwrap();
        assert!(text.contains("look = \"own\""), "{text}");
        assert!(!toml::to_string(&Panel::default()).unwrap().contains("look"));
    }

    #[test]
    fn load_config_escapes_quotes_and_replaces_only_when_asked() {
        let e = load_config(&["map a \"b\\c\"".into()], false);
        assert!(
            e.contains("\"override\":[\"map a \\\"b\\\\c\\\"\"]}"),
            "{e}"
        );
        assert!(!e.contains("ignore_overrides"));
        assert!(load_config(&[], true).contains("\"override\":[],\"ignore_overrides\":true}"));
    }

    #[test]
    fn parses_dragas_output() {
        assert_eq!(
            parse_place("3120 410 450 94\n"),
            Some(Place {
                x: 3120,
                y: 410,
                width: 450,
                height: 94
            })
        );
        assert_eq!(parse_place(""), None);
        assert_eq!(parse_place("3120 410"), None);
        assert_eq!(parse_place("a b c d"), None);
        assert_eq!(parse_place("1 2 0 4"), None);
    }

    #[test]
    fn cells_round_up_to_whole_px() {
        assert_eq!(cells_px(10.0, 80, 7), (667, 129));
        assert_eq!(cells_px(10.0, 72, 7), (600, 129));
        assert_eq!(cells_px(10.0, 54, 6), (450, 110));
        assert_eq!(cells_px(20.0, 1, 1), (17, 37));
    }

    #[test]
    fn a_place_with_a_size_gives_it() {
        let text = r#"
            [[place]]
            screen = "builtin"
            x = 1
            y = 2
            width = 600
            height = 120
        "#;
        let mut p: Panel = toml::from_str(text).unwrap();
        assert_eq!(p.place_size(), None, "no place picked yet");
        let laptop = crate::screens::Screen {
            name: "eDP-1".into(),
            mode: (2880, 1920),
        };
        assert!(p.pick_screen(&[laptop]));
        assert_eq!(p.place_size(), Some((600, 120)));
        p.places[0].height = None;
        assert_eq!(p.place_size(), None, "both or neither");
    }

    #[test]
    fn places_pick_the_first_screen_that_is_on() {
        use crate::screens::Screen;
        let text = r#"
            x = 5
            output = "DP-1"
            [[place]]
            screen = "7680x2160"
            x = 2828
            y = 345
            [[place]]
            screen = "builtin"
            x = 828
            y = 39
        "#;
        let mut p: Panel = toml::from_str(text).unwrap();
        let laptop = Screen {
            name: "eDP-1".into(),
            mode: (2880, 1920),
        };
        let g9 = Screen {
            name: "DP-2".into(),
            mode: (7680, 2160),
        };
        assert!(p.pick_screen(&[laptop.clone(), g9.clone()]));
        assert_eq!((p.x, p.y, p.output_name()), (2828, 345, "DP-2"));
        assert_eq!(p.place_size(), None);
        assert!(p.pick_screen(std::slice::from_ref(&laptop)));
        assert_eq!((p.x, p.y, p.output_name()), (828, 39, "eDP-1"));
        (p.x, p.y) = (900, 50);
        p.remember_place();
        assert_eq!((p.places[1].x, p.places[1].y), (900, 50));
        assert_eq!(p.places[0].x, 2828);
        assert!(!p.pick_screen(&[]));
        assert_eq!(p.output_name(), "DP-1");
        let saved = toml::to_string(&p).unwrap();
        assert!(
            saved.contains("[[place]]") && saved.contains("x = 900"),
            "{saved}"
        );
    }

    #[test]
    fn sizes_in_cells_or_px() {
        assert!(resize(Size::Cells(72, 7)).contains("\"columns=72\",\"lines=7\""));
        assert!(resize(Size::Px(540, 110)).contains("\"columns=540px\",\"lines=110px\""));
    }

    #[test]
    fn places_trim_to_whole_cells() {
        let at = Place {
            x: 1,
            y: 2,
            width: 613,
            height: 126,
        };
        assert_eq!(cells_in(10.0, 613, 126), (73, 6));
        let t = whole_cells(10.0, at);
        assert_eq!((t.x, t.y, t.width, t.height), (1, 2, 609, 110));
        assert_eq!(whole_cells(10.0, t), t, "already whole");
        assert_eq!(cells_in(10.0, 0, 0), (1, 1));
    }

    #[test]
    fn a_draga_path_is_used_as_given() {
        let p = Panel {
            draga: "/opt/draga/bin/draga".into(),
            ..Panel::default()
        };
        // Missing, it falls back to a draga found beside or above this exe, if any.
        let got = draga_path(&p);
        assert!(
            got == Path::new("/opt/draga/bin/draga") || got.is_file(),
            "{got:?}"
        );
        let p = Panel {
            draga: "no-such-draga-anywhere".into(),
            ..Panel::default()
        };
        assert_eq!(draga_path(&p), PathBuf::from("no-such-draga-anywhere"));
    }
    #[test]
    fn the_other_panels_on_the_output_are_found_and_the_dead_forgotten() {
        let dir = std::env::temp_dir().join(format!("rammi-places-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (places, proc) = (dir.join("panels"), dir.join("proc"));
        let at = |x| Place {
            x,
            y: 40,
            width: 384,
            height: 147,
        };
        let stat = |pid: u32, started: u32| {
            let d = proc.join(pid.to_string());
            std::fs::create_dir_all(&d).unwrap();
            let fields = "S 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0";
            std::fs::write(
                d.join("stat"),
                format!("{pid} (a b) {fields} {started} 0\n"),
            )
            .unwrap();
        };
        for pid in [10, 11, 12, 14, 15] {
            stat(pid, 100 + pid);
        }
        assert_eq!(started(&proc, 10).as_deref(), Some("110"));
        record_place_in(&places, 10, "110", "DP-1", at(40));
        record_place_in(&places, 11, "111", "DP-1", at(500));
        record_place_in(&places, 12, "112", "DP-2", at(900));
        record_place_in(&places, 13, "113", "DP-1", at(1300));
        // A pid that is another process's by now.
        record_place_in(&places, 14, "7", "DP-1", at(1700));
        // An older build's, with no start time, whose process is gone too.
        std::fs::write(places.join("16"), "DP-1\n2100 40 384 147\n").unwrap();
        // Not itself, not another output's, not one whose process is gone.
        assert_eq!(others_in(&places, &proc, 10, "DP-1"), [at(500)]);
        assert!(
            !places.join("13").exists(),
            "the dead one's record is removed"
        );
        assert!(!places.join("14").exists(), "and the reused pid's");
        assert!(!places.join("16").exists(), "and the older build's");
        assert_eq!(others_in(&places, &proc, 99, "DP-1"), [at(40), at(500)]);
        // On the default output: counted with any.
        record_place_in(&places, 15, "115", "", at(2000));
        assert_eq!(others_in(&places, &proc, 99, "DP-2"), [at(900), at(2000)]);
        assert_eq!(others_in(&places, &proc, 99, "").len(), 4);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn new_panels_stack_down_then_across_without_touching() {
        let screen = (1440, 960);
        let want = |width, height| Place {
            x: 40,
            y: 40,
            width,
            height,
        };
        let mut open: Vec<Place> = Vec::new();
        for (w, h) in [(400, 110), (560, 90), (420, 300), (380, 300), (500, 240)] {
            open.push(free_spot(want(w, h), &open, screen));
        }
        assert_eq!((open[0].x, open[0].y), (40, 40));
        assert_eq!((open[1].x, open[1].y), (40, 174), "under the first");
        assert!(open.iter().any(|p| p.x > 40), "a second column: {open:?}");
        for (i, a) in open.iter().enumerate() {
            assert!(a.x + a.width as i32 <= 1440 && a.y + a.height as i32 <= 960);
            for b in &open[i + 1..] {
                let beside = a.x + a.width as i32 <= b.x || b.x + b.width as i32 <= a.x;
                let below = a.y + a.height as i32 <= b.y || b.y + b.height as i32 <= a.y;
                assert!(beside || below, "{a:?} {b:?}");
            }
        }
        let full = [Place {
            x: 0,
            y: 0,
            width: 1440,
            height: 960,
        }];
        let at = want(400, 110);
        assert_eq!(free_spot(at, &full, screen), at, "nowhere free");
    }
}

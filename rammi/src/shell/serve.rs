//! Settings from outside: a widget's own settings rows over JSON lines, for another program
//! (rada) to show and edit without the widget's screen. The widget is built from its config
//! as usual but never started (no background work), drawn or given a terminal; `--settings-serve`
//! (`cli`) runs it.
//!
//! On start, and after each request, one line with the rows (`Reply`). Requests, one per line,
//! by a row's index in the last reply:
//!
//! ```text
//! {"change": 2, "dir": -1}     ◀ ▶ on a value or color row
//! {"press": 5}                 an action row
//! {"text": 1, "value": "…"}    a text row's new text
//! {}                           the rows again
//! ```
//!
//! Any request may add `"view": [cols, rows]`: the reply then carries a still picture of
//! the widget's main screen as it is set now (`View`), no larger than that and no larger
//! than its panel, with sample values (`Widget::sample`). It is drawn in cells, as where
//! the terminal shows no pictures, unless the request also says where on a kitty screen
//! it goes: `"at": [col, row]`, the top left of the room `view` gives, and `"cell": [w, h]`,
//! a cell's size in px. The widget is then drawn as in its panel, centered in that room
//! (`View::x`, `View::y`), and what it shows as pictures comes as the escape codes that
//! put them there (`View::pictures`), to be written to that screen in the order received.
//!
//! Each change is saved as the settings screen saves it (`config::save`, only the keys it
//! changed). Ends at the end of its input. Only the widget's own rows (`Widget::settings`
//! as in its panel): the shell's Position, Frame and Colors rows aren't served.

use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc;

use serde::{Deserialize, Serialize};

use super::{Cx, Shell, Widget};
use crate::color;
use crate::host::{Host, HostConfig};
use crate::list::{Kind, Row};
use crate::panel::Place;
use crate::term::Grid;

/// What the widget says after each request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub rows: Vec<ServedRow>,
    /// The request changed the config and it was saved.
    #[serde(default)]
    pub saved: bool,
    /// Why the request did nothing, or the save failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The widget's picture, if the request asked for one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<View>,
}

/// A still picture of the widget's main screen, in cells: each line as runs of one style.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub cols: u16,
    pub lines: Vec<Vec<Run>>,
    /// Where its top left goes on the asker's screen, when the request said (`at`).
    #[serde(default)]
    pub x: u16,
    #[serde(default)]
    pub y: u16,
    /// kitty escape codes that show the widget's pictures over those cells; empty when
    /// nothing changed since the last reply.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pictures: String,
}

/// Text in one style. Colors are `#rrggbb`; none is the terminal's own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub t: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    /// `ratatui::style::Modifier` bits.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub m: u16,
}

fn is_zero(m: &u16) -> bool {
    *m == 0
}

impl View {
    /// Draws it with its top left at `area`'s, cut to `area`.
    pub fn draw(&self, buf: &mut ratatui::buffer::Buffer, area: ratatui::layout::Rect) {
        use ratatui::style::{Color, Modifier, Style};
        let rgb = |c: &Option<String>| {
            c.as_deref()
                .and_then(color::hex)
                .map_or(Color::Reset, |(r, g, b)| Color::Rgb(r, g, b))
        };
        for (line, y) in self.lines.iter().zip(area.y..area.bottom()) {
            let mut x = area.x;
            for run in line {
                let style = Style::new()
                    .fg(rgb(&run.fg))
                    .bg(rgb(&run.bg))
                    .add_modifier(Modifier::from_bits_truncate(run.m));
                for ch in run.t.chars() {
                    if x >= area.right() {
                        break;
                    }
                    buf[(x, y)].set_char(ch).set_style(style);
                    x += 1;
                }
            }
        }
    }
}

/// One of the widget's settings rows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServedRow {
    pub label: String,
    /// Under one of the widget's headings.
    #[serde(default)]
    pub indent: bool,
    /// An option of the row above it.
    #[serde(default)]
    pub child: bool,
    #[serde(flatten)]
    pub kind: ServedKind,
    /// Shown only when the widget runs in its panel (e.g. a size preset).
    #[serde(default)]
    pub panel_only: bool,
    /// Works from here (`Widget::headless`); otherwise only in the running widget.
    #[serde(default = "yes")]
    pub headless: bool,
}

fn yes() -> bool {
    true
}

/// A row's kind and value, as `list::Kind` without the editing state. Colors are `#rrggbb`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ServedKind {
    Heading,
    Value { value: String },
    Color { value: String },
    Gradient { value: String, stops: Vec<String> },
    Swatches { stops: Vec<String> },
    Action { value: String, enabled: bool },
    Info { value: String },
    Text { value: String },
}

impl ServedKind {
    fn of(kind: Kind) -> ServedKind {
        match kind {
            Kind::Heading => ServedKind::Heading,
            Kind::Value(value) => ServedKind::Value { value },
            Kind::Color(c) => ServedKind::Color {
                value: color::to_hex(c),
            },
            Kind::Gradient { value, stops } => ServedKind::Gradient {
                value,
                stops: stops.into_iter().map(color::to_hex).collect(),
            },
            Kind::Swatches(stops) => ServedKind::Swatches {
                stops: stops.into_iter().map(color::to_hex).collect(),
            },
            Kind::Action { text, enabled } => ServedKind::Action {
                value: text,
                enabled,
            },
            Kind::Info(value) => ServedKind::Info { value },
            // An editor's own lists; a widget serves neither.
            Kind::Entry { .. } | Kind::Note => ServedKind::Info {
                value: String::new(),
            },
            Kind::Text(value) => ServedKind::Text { value },
            Kind::Editing(f) => ServedKind::Text { value: f.text() },
        }
    }

    /// The `list::Kind` to draw it with.
    pub fn kind(&self) -> Kind {
        let rgb = |s: &str| color::hex(s).unwrap_or((0, 0, 0));
        match self {
            ServedKind::Heading => Kind::Heading,
            ServedKind::Value { value } => Kind::Value(value.clone()),
            ServedKind::Color { value } => Kind::Color(rgb(value)),
            ServedKind::Gradient { value, stops } => Kind::Gradient {
                value: value.clone(),
                stops: stops.iter().map(|s| rgb(s)).collect(),
            },
            ServedKind::Swatches { stops } => {
                Kind::Swatches(stops.iter().map(|s| rgb(s)).collect())
            }
            ServedKind::Action { value, enabled } => Kind::Action {
                text: value.clone(),
                enabled: *enabled,
            },
            ServedKind::Info { value } => Kind::Info(value.clone()),
            ServedKind::Text { value } => Kind::Text(value.clone()),
        }
    }
}

impl ServedRow {
    /// The row to draw with `list`.
    pub fn row(&self) -> Row {
        Row {
            label: self.label.clone(),
            indent: self.indent,
            child: self.child,
            kind: self.kind.kind(),
        }
    }
}

/// A request, by row index in the last reply.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Request {
    change: Option<usize>,
    dir: Option<i8>,
    press: Option<usize>,
    text: Option<usize>,
    value: Option<String>,
    /// Ignored: any request answers with the rows.
    #[allow(dead_code)]
    rows: Option<bool>,
    /// The most cells a picture of the widget may take; the reply carries one.
    view: Option<(u16, u16)>,
    /// With `cell`: the top left of that room on a kitty screen, for real pictures.
    at: Option<(u16, u16)>,
    cell: Option<(u16, u16)>,
}

/// Where a `View` goes on a screen that shows pictures.
#[derive(Clone, Copy)]
struct Screen {
    at: (u16, u16),
    cell: (u16, u16),
}

/// Serves `w`'s settings rows (config at `config_path`) over `input` and `out` until
/// `input` ends. `w` is never started: build it as for `run`, before any background work.
pub fn serve<W: Widget>(
    w: W,
    config_path: PathBuf,
    input: impl BufRead,
    mut out: impl Write,
) -> io::Result<()> {
    let mut sh = headless(w, config_path);
    let mut sampled = false;
    send(&mut out, &reply(&sh, false, None))?;
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let mut most = None;
        let mut screen = None;
        let (saved, error) = match serde_json::from_str::<Request>(&line) {
            Ok(mut req) => {
                most = req.view.take();
                screen = req
                    .at
                    .take()
                    .zip(req.cell.take())
                    .map(|(at, cell)| Screen { at, cell });
                apply(&mut sh, req)
            }
            Err(e) => (false, Some(format!("bad request: {e}"))),
        };
        let mut r = reply(&sh, saved, error);
        if let Some(most) = most {
            if !sampled {
                sh.w.sample();
                sampled = true;
            }
            r.view = Some(view(&mut sh, most, screen));
        }
        send(&mut out, &r)?;
    }
    Ok(())
}

/// The widget's main screen as it would be in its panel, within `most` cells and its
/// panel's size. Without a `screen`, what it draws in cells where the terminal has no
/// pictures; with one, its cells and the pictures that go over them there.
fn view<W: Widget>(sh: &mut Shell<W>, most: (u16, u16), screen: Option<Screen>) -> View {
    let (host, grid) = (sh.cx.host, sh.cx.grid);
    let own_grid = grid;
    let grid = match screen {
        Some(s) => Grid {
            cw: i64::from(s.cell.0.max(1)),
            ch: i64::from(s.cell.1.max(1)),
            ..grid
        },
        None => grid,
    };
    let (pw, ph) =
        sh.w.panel_size()
            .unwrap_or((sh.w.panel().width, sh.w.panel().height));
    let fit = |px: u32, cell: i64, most: u16| {
        let own = (px as i64 / cell.max(1)).min(u16::MAX as i64) as u16;
        let most = most.clamp(1, 400);
        if own == 0 { most } else { own.min(most) }
    };
    // Its own cell count (a panel has its own font), whatever a cell measures there.
    let (cols, rows) = (fit(pw, own_grid.cw, most.0), fit(ph, own_grid.ch, most.1));
    let cfg = HostConfig {
        background: sh.w.host_config().background,
        ..HostConfig::default()
    };
    let caps = crate::host::Caps {
        graphics: screen.is_some(),
        ..Default::default()
    };
    sh.cx.host = Host::new(true, None, caps, &cfg);
    sh.cx.grid = Grid { cols, rows, ..grid };
    let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(cols, rows))
        .expect("an off-screen terminal");
    t.draw(|f| sh.draw(f)).expect("drawing off screen");
    // The shell's own (its buttons' pictures): not part of the picture.
    sh.cx.take_escapes();
    let (mut x, mut y, mut pictures) = (0, 0, String::new());
    if let Some(s) = screen {
        x = s.at.0 + most.0.saturating_sub(cols) / 2;
        y = s.at.1 + most.1.saturating_sub(rows) / 2;
        crate::image::use_shared_memory(false);
        sh.w.drawn(true, &mut sh.cx);
        pictures = moved(&sh.cx.take_escapes(), x, y);
    }
    sh.cx.host = host;
    sh.cx.grid = own_grid;
    let buf = t.backend().buffer();
    let hex = |c: ratatui::style::Color| match c {
        ratatui::style::Color::Rgb(r, g, b) => Some(color::to_hex((r, g, b))),
        _ => None,
    };
    let lines = (0..rows)
        .map(|y| {
            let mut line: Vec<Run> = Vec::new();
            for x in 0..cols {
                let cell = &buf[(x, y)];
                let (fg, bg, m) = (hex(cell.fg), hex(cell.bg), cell.modifier.bits());
                match line.last_mut() {
                    Some(run) if run.fg == fg && run.bg == bg && run.m == m => {
                        run.t.push_str(cell.symbol())
                    }
                    _ => line.push(Run {
                        t: cell.symbol().to_string(),
                        fg,
                        bg,
                        m,
                    }),
                }
            }
            line
        })
        .collect();
    View {
        cols,
        lines,
        x,
        y,
        pictures,
    }
}

/// `escapes` with every cursor position (`CSI row ; col H`, as `image` places pictures)
/// moved right by `dx` and down by `dy`.
fn moved(escapes: &str, dx: u16, dy: u16) -> String {
    let mut out = String::with_capacity(escapes.len());
    let mut rest = escapes;
    while let Some(i) = rest.find("\x1b[") {
        let (before, after) = rest.split_at(i + 2);
        out.push_str(before);
        let end = after
            .find(|c: char| !c.is_ascii_digit() && c != ';')
            .unwrap_or(after.len());
        let place = after[..end]
            .split_once(';')
            .and_then(|(r, c)| Some((r.parse::<u32>().ok()?, c.parse::<u32>().ok()?)))
            .filter(|_| after[end..].starts_with('H'));
        match place {
            Some((r, c)) => {
                out.push_str(&format!("{};{}", r + u32::from(dy), c + u32::from(dx)));
            }
            None => out.push_str(&after[..end]),
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// A shell around `w` with nothing behind it: a panel host (the rows a panel shows), a
/// nominal grid, its messages dropped and its escape codes never sent.
fn headless<W: Widget>(w: W, config_path: PathBuf) -> Shell<W> {
    let p = w.panel();
    let place = Place {
        x: p.x,
        y: p.y,
        width: p.width,
        height: p.height,
    };
    let host = Host::panel(&w.host_config());
    let grid = Grid {
        cols: 80,
        rows: 24,
        cw: 10,
        ch: 22,
    };
    Shell::new(
        w,
        Cx::new(host, grid, Some(place)),
        config_path,
        mpsc::channel().0,
    )
}

fn send(out: &mut impl Write, r: &Reply) -> io::Result<()> {
    let line = serde_json::to_string(r).map_err(io::Error::other)?;
    writeln!(out, "{line}")?;
    out.flush()
}

fn reply<W: Widget>(sh: &Shell<W>, saved: bool, error: Option<String>) -> Reply {
    let outside = sh.w.settings(false);
    let rows =
        sh.w.settings(true)
            .into_iter()
            .map(|s| {
                let r = sh.w.row(s);
                ServedRow {
                    label: r.label,
                    indent: r.indent,
                    child: r.child,
                    kind: ServedKind::of(r.kind),
                    panel_only: !outside.contains(&s),
                    headless: sh.w.headless(s),
                }
            })
            .collect();
    Reply {
        rows,
        saved,
        error,
        view: None,
    }
}

/// Applies one request through the widget's own methods, then saves as the shell does.
/// Returns whether it saved, and what went wrong.
fn apply<W: Widget>(sh: &mut Shell<W>, req: Request) -> (bool, Option<String>) {
    let settings = sh.w.settings(true);
    let row = |i: usize| -> Result<W::Setting, String> {
        let s = *settings.get(i).ok_or(format!("no row {i}"))?;
        if sh.w.headless(s) {
            Ok(s)
        } else {
            Err(format!("row {i} works only in the running widget"))
        }
    };
    let done = match (req.change, req.press, req.text) {
        (Some(i), None, None) => row(i).and_then(|s| match sh.w.row(s).kind {
            Kind::Value(_) | Kind::Color(_) => {
                sh.w.change(s, req.dir.unwrap_or(1).signum(), &mut sh.cx);
                sh.cx.save = true;
                Ok(())
            }
            _ => Err(format!("row {i} has no value to change")),
        }),
        (None, Some(i), None) => row(i).and_then(|s| match sh.w.row(s).kind {
            Kind::Action { enabled: true, .. } => {
                sh.w.press(s, &mut sh.cx);
                Ok(())
            }
            _ => Err(format!("row {i} is not a button")),
        }),
        (None, None, Some(i)) => row(i).and_then(|s| match (sh.w.row(s).kind, &req.value) {
            (Kind::Text(_), Some(text)) => {
                // As the settings screen does: unchanged text isn't a change.
                if text.trim() != sh.w.text(s) {
                    sh.w.set_text(s, text, &mut sh.cx);
                    sh.cx.save = true;
                }
                Ok(())
            }
            (Kind::Text(_), None) => Err("a text request needs a value".into()),
            _ => Err(format!("row {i} is not text")),
        }),
        (None, None, None) => Ok(()),
        _ => Err("one of change, press or text at a time".into()),
    };
    let saved = sh.settle_saved();
    // Panel resizes, keyboard focus, pictures: there is no panel or terminal here.
    sh.cx.take_escapes();
    match (done, saved) {
        (Err(e), _) => (false, Some(e)),
        (Ok(()), Ok(saved)) => (saved, None),
        (Ok(()), Err(e)) => (false, Some(format!("not saved: {e}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colors::{Colors, Names};
    use crate::frame::FrameMode;
    use crate::host::HostConfig;
    use crate::panel::Panel;
    use crate::shell::{Click, Draw, Tx};
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct KnobConfig {
        count: i32,
        name: String,
        big: bool,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Set {
        Size,
        Count,
        Name,
        Group,
        Now,
    }

    /// A widget whose `start` would be its background work.
    struct Knob {
        config: KnobConfig,
        colors: Colors,
        frame: FrameMode,
        panel: Panel,
        started: Arc<AtomicBool>,
        fits: u32,
    }

    impl Knob {
        fn new(config: KnobConfig) -> Knob {
            Knob {
                config,
                colors: Colors::default(),
                frame: FrameMode::default(),
                panel: Panel::default(),
                started: Arc::default(),
                fits: 0,
            }
        }
    }

    impl Widget for Knob {
        type Msg = ();
        type Action = ();
        type Setting = Set;
        const NAMES: Names = Names {
            accent: Some("Accent"),
            alarm: None,
            gradient: Some("Gradient"),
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
        fn panel(&self) -> &Panel {
            &self.panel
        }
        fn panel_mut(&mut self) -> &mut Panel {
            &mut self.panel
        }
        fn host_config(&self) -> HostConfig {
            HostConfig::default()
        }
        fn save(&self, path: &Path) -> io::Result<()> {
            crate::config::save(path, &self.config)
        }
        fn start(&mut self, _: Tx<()>) {
            self.started.store(true, Ordering::SeqCst);
        }
        fn handle(&mut self, _: (), _: &mut Cx) {}
        fn sample(&mut self) {
            self.config.name = "sample".into();
        }
        fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, ()>) {
            let text = format!("{} {}", self.config.name, self.config.count);
            buf.set_string(area.x, area.y, text, d.styles.text);
        }
        fn drawn(&mut self, _: bool, cx: &mut Cx) {
            if cx.host.caps.graphics {
                cx.escape("\x1b7\x1b[1;2H<picture>\x1b8");
            }
        }
        fn act(&mut self, _: (), _: Click, _: &mut Cx) {}
        fn panel_size(&self) -> Option<(u32, u32)> {
            Some(if self.config.big {
                (900, 300)
            } else {
                (300, 100)
            })
        }
        fn settings(&self, panel: bool) -> Vec<Set> {
            let mut v = Vec::new();
            if panel {
                v.push(Set::Size);
            }
            v.extend([Set::Count, Set::Group, Set::Name, Set::Now]);
            v
        }
        fn row(&self, s: Set) -> Row {
            let (label, kind) = match s {
                Set::Size => (
                    "Size",
                    Kind::Value(if self.config.big { "big" } else { "small" }.into()),
                ),
                Set::Count => ("Count", Kind::Value(self.config.count.to_string())),
                Set::Group => ("Group", Kind::Heading),
                Set::Name => ("Name", Kind::Text(self.config.name.clone())),
                Set::Now => (
                    "Fetch",
                    Kind::Action {
                        text: "[ now ]".into(),
                        enabled: true,
                    },
                ),
            };
            Row {
                label: label.into(),
                indent: s == Set::Name,
                child: false,
                kind,
            }
        }
        fn change(&mut self, s: Set, dir: i8, cx: &mut Cx) {
            match s {
                Set::Size => {
                    self.config.big = !self.config.big;
                    self.fits += 1;
                    cx.fit_panel();
                    cx.keyboard(true);
                }
                Set::Count => self.config.count += dir as i32,
                _ => {}
            }
        }
        fn press(&mut self, _: Set, _: &mut Cx) {
            panic!("pressed headless");
        }
        fn text(&self, s: Set) -> String {
            match s {
                Set::Name => self.config.name.clone(),
                _ => String::new(),
            }
        }
        fn set_text(&mut self, s: Set, text: &str, _: &mut Cx) {
            if s == Set::Name {
                self.config.name = text.trim().into();
            }
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rammi-serve-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("config.toml")
    }

    fn served(input: &str, path: &Path) -> (Vec<Reply>, Arc<AtomicBool>) {
        let config: KnobConfig = crate::config::load(path).unwrap();
        let w = Knob::new(config);
        let started = w.started.clone();
        let mut out = Vec::new();
        serve(w, path.to_path_buf(), input.as_bytes(), &mut out).unwrap();
        let replies = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        (replies, started)
    }

    #[test]
    fn a_view_is_the_widget_as_set_with_sample_values_within_its_panel() {
        let path = scratch("view");
        std::fs::write(&path, "count = 4\n").unwrap();
        let input = "{\"change\": 1, \"dir\": 1, \"view\": [80, 30]}\n{}\n";
        let (r, started) = served(input, &path);
        assert!(!started.load(Ordering::SeqCst));
        let v = r[1].view.as_ref().expect("asked for");
        // The small preset, 300x100 px in 10x22 cells, not the 80x30 offered.
        assert_eq!((v.cols, v.lines.len()), (30, 4));
        let top: String = v.lines[0].iter().map(|r| r.t.as_str()).collect();
        assert!(top.starts_with("sample 5"), "{top:?}");
        assert!(r[2].view.is_none(), "only when asked");
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 2));
        v.draw(&mut buf, Rect::new(2, 1, 8, 1));
        assert_eq!(buf[(2, 1)].symbol(), "s");
    }

    #[test]
    fn a_view_on_a_screen_is_centered_and_its_pictures_are_moved_there() {
        let path = scratch("view-at");
        std::fs::write(&path, "").unwrap();
        let input = "{\"view\": [40, 10], \"at\": [50, 2], \"cell\": [10, 20]}\n";
        let (r, _) = served(input, &path);
        let v = r[1].view.as_ref().unwrap();
        // 300x100 px is 30x4 of its own cells, centered in the 40x10 at (50, 2).
        assert_eq!((v.cols, v.lines.len(), v.x, v.y), (30, 4, 55, 5));
        assert_eq!(v.pictures, "\x1b7\x1b[6;57H<picture>\x1b8");
        assert_eq!(moved("\x1b[2Ka\x1b[10;1Hb", 3, 4), "\x1b[2Ka\x1b[14;4Hb");
    }

    #[test]
    fn rows_then_changes_saved_like_the_settings_screen() {
        let path = scratch("round");
        std::fs::write(&path, "count = 4\n").unwrap();
        let input = "{\"change\": 1, \"dir\": -1}\n\n{\"text\": 3, \"value\": \" Ada \"}\n{}\n";
        let (r, started) = served(input, &path);
        assert!(!started.load(Ordering::SeqCst), "never started");
        assert_eq!(r.len(), 4, "one reply at start and one per request");
        let first = &r[0];
        let labels: Vec<&str> = first.rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["Size", "Count", "Group", "Name", "Fetch"]);
        assert!(first.rows[0].panel_only && !first.rows[1].panel_only);
        assert_eq!(first.rows[1].kind, ServedKind::Value { value: "4".into() });
        assert_eq!(first.rows[2].kind, ServedKind::Heading);
        assert!(first.rows[3].indent);
        assert!(!first.rows[4].headless, "actions need the running widget");
        assert!(first.rows[1].headless);

        assert!(r[1].saved && r[1].error.is_none());
        assert_eq!(r[1].rows[1].row().kind, Kind::Value("3".into()));
        assert!(r[2].saved);
        assert_eq!(r[2].rows[3].row().kind, Kind::Text("Ada".into()));
        assert!(!r[3].saved, "{{}} only lists the rows");
        let saved: KnobConfig = crate::config::load(&path).unwrap();
        assert_eq!(
            saved,
            KnobConfig {
                count: 3,
                name: "Ada".into(),
                big: false
            }
        );
    }

    #[test]
    fn refuses_what_needs_the_running_widget_or_makes_no_sense() {
        let path = scratch("refuse");
        let input = "{\"press\": 4}\n{\"change\": 2}\n{\"change\": 9}\n{\"text\": 1, \"value\": \"x\"}\nnot json\n{\"change\": 1, \"press\": 4}\n{\"text\": 3}\n";
        let (r, _) = served(input, &path);
        let errors: Vec<&str> = r[1..]
            .iter()
            .map(|r| r.error.as_deref().unwrap_or(""))
            .collect();
        assert_eq!(
            errors,
            [
                "row 4 works only in the running widget",
                "row 2 has no value to change",
                "no row 9",
                "row 1 is not text",
                "bad request: expected ident at line 1 column 2",
                "one of change, press or text at a time",
                "a text request needs a value",
            ]
        );
        assert!(r.iter().all(|r| !r.saved));
        assert!(!path.exists(), "nothing saved");
    }

    #[test]
    fn a_size_change_resizes_nothing_but_saves_the_panel_size() {
        let path = scratch("size");
        let config: KnobConfig = crate::config::load(&path).unwrap();
        let mut sh = headless(Knob::new(config), path.clone());
        let (saved, error) = apply(
            &mut sh,
            Request {
                change: Some(0),
                ..Request::default()
            },
        );
        assert!(saved && error.is_none(), "{error:?}");
        assert_eq!(sh.w.fits, 1);
        assert_eq!((sh.w.panel.width, sh.w.panel.height), (900, 300));
        assert!(sh.cx.take_escapes().is_empty(), "no escape codes kept");
    }
}

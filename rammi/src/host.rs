//! Where a widget runs (a kitty panel or a terminal, maybe inside tmux) and what that
//! terminal can do: pixel mouse reports, kitty graphics, kitty text sizing.

use std::io::{self, Write};
use std::os::fd::AsFd;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::MouseEvent;
use ratatui::style::Color;
use serde::{Deserialize, Serialize};

use crate::color;
use crate::term::{self, Grid};

/// A terminal multiplexer between the widget and the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mux {
    Tmux,
    Zellij,
    Screen,
}

impl Mux {
    pub fn from_env(get: impl Fn(&str) -> Option<String>) -> Option<Mux> {
        let set = |k: &str| get(k).is_some_and(|v| !v.is_empty());
        let term = get("TERM").unwrap_or_default();
        if set("TMUX") || term.starts_with("tmux") {
            Some(Mux::Tmux)
        } else if set("ZELLIJ") {
            Some(Mux::Zellij)
        } else if set("STY") || term.starts_with("screen") {
            Some(Mux::Screen)
        } else {
            None
        }
    }
}

/// What the terminal does beyond plain text and cell mouse reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    /// Mouse reports in px (SGR-Pixels, mode 1016).
    pub pixel_mouse: bool,
    /// kitty graphics protocol.
    pub graphics: bool,
    /// kitty text sizing (OSC 66).
    pub big_text: bool,
    /// kitty reads pictures from shared memory (`t=s`): it runs on this machine.
    pub shm: bool,
}

impl Caps {
    pub const KITTY: Caps = Caps {
        pixel_mouse: true,
        graphics: true,
        big_text: true,
        shm: true,
    };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Toggle {
    #[default]
    Auto,
    On,
    Off,
}

impl Toggle {
    fn or(self, detected: bool) -> bool {
        match self {
            Toggle::Auto => detected,
            Toggle::On => true,
            Toggle::Off => false,
        }
    }
}

/// The inside of the frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Background {
    /// `Fill` in a panel, `Terminal` elsewhere.
    #[default]
    Auto,
    /// `color::FILL`, which the panel makes see-through.
    Fill,
    /// The terminal's own background.
    Terminal,
}

/// The `[host]` config table: overrides for what is detected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostConfig {
    pub pixel_mouse: Toggle,
    pub graphics: Toggle,
    pub big_text: Toggle,
    /// Pictures through shared memory (kitty on this machine).
    pub shared_memory: Toggle,
    pub background: Background,
}

impl HostConfig {
    pub fn is_default(&self) -> bool {
        *self == HostConfig::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Host {
    /// Running inside the widget's own kitty panel (`--in-panel`).
    pub panel: bool,
    pub mux: Option<Mux>,
    pub caps: Caps,
    pub background: Background,
}

impl Host {
    /// Inside the widget's own kitty panel: everything kitty does, no queries needed.
    pub fn panel(cfg: &HostConfig) -> Host {
        Host::new(true, None, Caps::KITTY, cfg)
    }

    /// A plain terminal with nothing beyond text and cell mouse reports.
    pub fn plain() -> Host {
        Host::new(false, None, Caps::default(), &HostConfig::default())
    }

    /// In a terminal: asks it what it supports. Call after `ratatui::init` (raw mode, and
    /// the alternate screen, which the probe writes on) and before anything reads input. Inside a multiplexer the kitty-only features stay
    /// off unless the config turns them on: tmux and zellij report the mouse in cells and
    /// don't place kitty images.
    pub fn detect(cfg: &HostConfig) -> Host {
        let mux = Mux::from_env(|k| std::env::var(k).ok());
        let caps = if mux.is_some() {
            Caps::default()
        } else {
            query(Duration::from_millis(300)).unwrap_or_default()
        };
        Host::new(false, mux, caps, cfg)
    }

    pub fn new(panel: bool, mux: Option<Mux>, caps: Caps, cfg: &HostConfig) -> Host {
        let background = match cfg.background {
            Background::Auto if panel => Background::Fill,
            Background::Auto => Background::Terminal,
            b => b,
        };
        Host {
            panel,
            mux,
            caps: Caps {
                pixel_mouse: cfg.pixel_mouse.or(caps.pixel_mouse),
                graphics: cfg.graphics.or(caps.graphics),
                big_text: cfg.big_text.or(caps.big_text),
                shm: cfg.shared_memory.or(caps.shm),
            },
            background,
        }
    }

    /// The frame's inside color.
    pub fn fill(&self) -> Color {
        match self.background {
            Background::Terminal => Color::Reset,
            _ => color::color(color::FILL),
        }
    }

    /// Escape codes that turn input reporting on: `term::INPUT_ON`, without pixel mouse
    /// when the terminal can't do it.
    pub fn input_on(&self) -> &'static str {
        if self.caps.pixel_mouse {
            term::INPUT_ON
        } else {
            "\x1b[?1003h\x1b[?1006h\x1b[?2004h\x1b[?1004h"
        }
    }

    pub fn input_off(&self) -> &'static str {
        term::INPUT_OFF
    }

    /// The pointer in px. Without pixel reports it is the middle of the reported cell, so
    /// code that works in px (hit areas, sliders, drags) works in either mode.
    pub fn pointer(&self, m: &MouseEvent, grid: &Grid) -> (i64, i64) {
        if self.caps.pixel_mouse {
            term::pixels(m)
        } else {
            let (col, row) = (m.column as i64, m.row as i64);
            (col * grid.cw + grid.cw / 2, row * grid.ch + grid.ch / 2)
        }
    }
}

/// Probe for pixel mouse (DECRQM 1016), kitty graphics (a query action) and text sizing
/// (a double-width space, then where the cursor ended up). `query` adds a shared-memory
/// picture query and ends it with DA1, which every terminal answers. Anything not answered
/// before DA1 isn't supported.
const PROBE: &str = concat!(
    "\x1b[?1016$p",
    "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\",
    "\x1b[H\x1b]66;w=2; \x1b\\\x1b[6n\x1b[H\x1b[2K",
);

fn query(timeout: Duration) -> io::Result<Caps> {
    // kitty only answers OK to `t=s` if it could open the object: it shares this machine.
    let object = format!("/rammi-{}-probe", std::process::id());
    let shm = crate::image::write_object(&object, &[0, 0, 0]).is_ok();
    let mut probe = PROBE.to_string();
    if shm {
        let name = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &object);
        probe += &format!("\x1b_Gi=32,s=1,v=1,a=q,t=s,f=24;{name}\x1b\\");
    }
    probe += "\x1b[c";
    let caps = ask(&probe, timeout);
    if shm {
        let _ = rustix::shm::unlink(object.as_str());
    }
    caps
}

fn ask(probe: &str, timeout: Duration) -> io::Result<Caps> {
    let mut out = io::stdout();
    out.write_all(probe.as_bytes())?;
    out.flush()?;
    let stdin = io::stdin();
    let fd = stdin.as_fd();
    let end = Instant::now() + timeout;
    let mut got = Vec::new();
    let mut buf = [0u8; 256];
    while !answered(&got) {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let ts = rustix::event::Timespec::try_from(left).unwrap_or_default();
        let mut fds = [rustix::event::PollFd::new(
            &fd,
            rustix::event::PollFlags::IN,
        )];
        if rustix::event::poll(&mut fds, Some(&ts))? == 0 {
            break;
        }
        let n = rustix::io::read(fd, &mut buf)?;
        if n == 0 {
            break;
        }
        got.extend_from_slice(&buf[..n]);
    }
    Ok(parse(&got))
}

/// The DA1 reply, `ESC [ ? … c`, has arrived.
fn answered(got: &[u8]) -> bool {
    find_csi(got, b'?', b'c').is_some()
}

/// The body of the first `ESC [ <lead> … <end>` in `s`.
fn find_csi(s: &[u8], lead: u8, end: u8) -> Option<&[u8]> {
    let mut i = 0;
    while i + 2 < s.len() {
        if s[i] == 0x1b && s[i + 1] == b'[' && s[i + 2] == lead {
            let body = &s[i + 3..];
            let stop = body
                .iter()
                .position(|b| !(b.is_ascii_digit() || matches!(b, b';' | b'$')))?;
            if body[stop] == end {
                return Some(&body[..stop]);
            }
        }
        i += 1;
    }
    None
}

fn contains(s: &[u8], part: &[u8]) -> bool {
    s.windows(part.len()).any(|w| w == part)
}

fn parse(got: &[u8]) -> Caps {
    // DECRPM: 1 set, 2 reset (both mean known); 0 unknown, 4 permanently off.
    let pixel_mouse = contains(got, b"\x1b[?1016;1$y") || contains(got, b"\x1b[?1016;2$y");
    let graphics = contains(got, b"\x1b_Gi=31;OK");
    let shm = contains(got, b"\x1b_Gi=32;OK");
    // Cursor position report `ESC [ row ; col R`: col 3 after a double-width space at col 1.
    let big_text = got
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w == b"\x1b[")
        .filter_map(|(i, _)| {
            let body = &got[i + 2..];
            let stop = body
                .iter()
                .position(|b| !(b.is_ascii_digit() || *b == b';'))?;
            (body[stop] == b'R').then(|| &body[..stop])
        })
        .any(|pos| pos.split(|b| *b == b';').nth(1) == Some(b"3"));
    Caps {
        pixel_mouse,
        graphics,
        big_text,
        shm,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kitty_answers_everything() {
        let got = b"\x1b[?1016;2$y\x1b_Gi=31;OK\x1b\\\x1b[1;3R\x1b_Gi=32;OK\x1b\\\x1b[?62;52c";
        assert!(answered(got));
        assert_eq!(parse(got), Caps::KITTY);
    }

    #[test]
    fn kitty_over_ssh_cant_open_shared_memory() {
        let got = b"\x1b[?1016;2$y\x1b_Gi=31;OK\x1b\\\x1b[1;3R\x1b_Gi=32;ENOENT:no such object\x1b\\\x1b[?62;52c";
        assert_eq!(
            parse(got),
            Caps {
                shm: false,
                ..Caps::KITTY
            }
        );
    }

    #[test]
    fn a_plain_terminal_answers_only_da1() {
        let got = b"\x1b[?1016;0$y\x1b[1;2R\x1b[?1;2c";
        assert!(answered(got));
        assert_eq!(parse(got), Caps::default());
    }

    #[test]
    fn graphics_without_text_sizing() {
        let got = b"\x1b[?1016;2$y\x1b_Gi=31;OK\x1b\\\x1b[1;2R\x1b[?62;22c";
        assert_eq!(
            parse(got),
            Caps {
                pixel_mouse: true,
                graphics: true,
                big_text: false,
                shm: false,
            }
        );
    }

    #[test]
    fn waits_for_da1() {
        assert!(!answered(b"\x1b[?1016;2$y"));
        assert!(!answered(b"\x1b[1;3R"));
    }

    #[test]
    fn multiplexers_from_env() {
        let env = |pairs: &'static [(&str, &str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert_eq!(
            Mux::from_env(env(&[("TMUX", "/tmp/tmux-1000/default,1,0")])),
            Some(Mux::Tmux)
        );
        assert_eq!(
            Mux::from_env(env(&[("TERM", "tmux-256color")])),
            Some(Mux::Tmux)
        );
        assert_eq!(Mux::from_env(env(&[("ZELLIJ", "0")])), Some(Mux::Zellij));
        assert_eq!(
            Mux::from_env(env(&[("STY", "123.pts-0")])),
            Some(Mux::Screen)
        );
        assert_eq!(Mux::from_env(env(&[("TERM", "xterm-kitty")])), None);
    }

    #[test]
    fn config_overrides_detection() {
        let cfg = HostConfig {
            graphics: Toggle::On,
            pixel_mouse: Toggle::Off,
            ..HostConfig::default()
        };
        let h = Host::new(false, Some(Mux::Tmux), Caps::KITTY, &cfg);
        assert!(h.caps.graphics && !h.caps.pixel_mouse && h.caps.big_text);
        assert_eq!(h.background, Background::Terminal);
        assert_eq!(h.fill(), Color::Reset);
        assert_eq!(
            Host::panel(&HostConfig::default()).background,
            Background::Fill
        );
    }

    #[test]
    fn pointer_is_the_cell_middle_without_pixels() {
        let grid = Grid {
            cols: 40,
            rows: 6,
            cw: 10,
            ch: 20,
        };
        let m = MouseEvent {
            kind: ratatui::crossterm::event::MouseEventKind::Down(
                ratatui::crossterm::event::MouseButton::Left,
            ),
            column: 3,
            row: 2,
            modifiers: ratatui::crossterm::event::KeyModifiers::NONE,
        };
        let p = Host::plain().pointer(&m, &grid);
        assert_eq!(p, (35, 50));
        assert_eq!(grid.cell(p), ratatui::layout::Position::new(3, 2));
    }
}

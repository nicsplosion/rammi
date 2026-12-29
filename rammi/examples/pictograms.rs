//! rammi's first demo: pictograms in braille dots, like omr's bars, scrolling across a frame.
//! Made to show off the panel shaders (rounded corners, chromatic aberration), so its
//! panel has both on by default.
//!
//!   cargo run --release --example pictograms                 # in this terminal
//!   cargo run --release --example pictograms -- --panel      # as a desktop panel
//!
//! Options: `--x`, `--y` (panel position, logical px) and `--config FILE` (default
//! `$XDG_CONFIG_HOME/rammi-pictograms/config.toml`, written on the first change).

use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::Widget as _;
use serde::{Deserialize, Serialize};

use rammi::colors::{Colors, Names};
use rammi::dots::Dots;
use rammi::frame::FrameMode;
use rammi::host::HostConfig;
use rammi::list::{Kind, Row};
use rammi::panel::{self, Panel, Place, Size};
use rammi::shell::{Click, Cx, Draw, Widget};

const APP: &str = "rammi-pictograms";

/// Dots between pictograms.
const GAP: usize = 10;

/// 16 dots wide, up to 16 tall; `#` is lit.
const PICTOGRAMS: [(&str, &[&str]); 9] = [
    (
        "heart",
        &[
            "..####....####..",
            ".######..######.",
            "################",
            "################",
            "################",
            ".##############.",
            "..############..",
            "...##########...",
            "....########....",
            ".....######.....",
            "......####......",
            ".......##.......",
        ],
    ),
    (
        "star",
        &[
            ".......##.......",
            "......####......",
            "......####......",
            ".....######.....",
            "################",
            ".##############.",
            "..############..",
            "...##########...",
            "....########....",
            "...####..####...",
            "..###......###..",
            "..##........##..",
            ".##..........##.",
        ],
    ),
    (
        "note",
        &[
            "........####....",
            "........######..",
            "........##.####.",
            "........##...##.",
            "........##....#.",
            "........##......",
            "........##......",
            "........##......",
            "....######......",
            "..########......",
            ".#########......",
            ".########.......",
            "..######........",
        ],
    ),
    (
        "sun",
        &[
            ".......##.......",
            "..#....##....#..",
            "...#........#...",
            ".....######.....",
            "....########....",
            "...##########...",
            "##.##########.##",
            "##.##########.##",
            "...##########...",
            "....########....",
            ".....######.....",
            "...#........#...",
            "..#....##....#..",
            ".......##.......",
        ],
    ),
    (
        "moon",
        &[
            ".....######.....",
            "...#####........",
            "..####..........",
            ".####...........",
            ".###............",
            "####............",
            "####............",
            "####............",
            ".####...........",
            ".#####.......##.",
            "..#######..###..",
            "...#########....",
            ".....######.....",
        ],
    ),
    (
        "bolt",
        &[
            "........#####...",
            ".......#####....",
            "......#####.....",
            ".....#####......",
            "....##########..",
            "...##########...",
            "........####....",
            ".......####.....",
            "......####......",
            ".....###........",
            "....##..........",
            "...#............",
        ],
    ),
    (
        "drop",
        &[
            ".......##.......",
            ".......##.......",
            "......####......",
            ".....######.....",
            "....########....",
            "...##########...",
            "..############..",
            "..##.#########..",
            "..##.#########..",
            "..###.########..",
            "...###.######...",
            "....########....",
            ".....######.....",
        ],
    ),
    (
        "house",
        &[
            ".......##.......",
            ".....######.....",
            "...##########...",
            ".##############.",
            "################",
            "..############..",
            "..####....####..",
            "..####....####..",
            "..####....####..",
            "..####....####..",
            "..####....####..",
            "..############..",
        ],
    ),
    (
        "smile",
        &[
            ".....######.....",
            "...##########...",
            "..##........##..",
            ".##..##..##..##.",
            ".##..##..##..##.",
            "##............##",
            "##............##",
            "##.##......##.##",
            ".##.##....##.##.",
            ".##..######..##.",
            "..##........##..",
            "...##########...",
            ".....######.....",
        ],
    ),
];

/// Time per one-dot step of the strip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Speed {
    Slow,
    #[default]
    Normal,
    Fast,
}

impl Speed {
    const ALL: [Speed; 3] = [Speed::Slow, Speed::Normal, Speed::Fast];

    fn step(self) -> Duration {
        Duration::from_millis(match self {
            Speed::Slow => 160,
            Speed::Normal => 90,
            Speed::Fast => 45,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Speed::Slow => "slow",
            Speed::Normal => "normal",
            Speed::Fast => "fast",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    speed: Speed,
    #[serde(skip_serializing_if = "FrameMode::is_default")]
    frame: FrameMode,
    colors: Colors,
    panel: Panel,
    #[serde(skip_serializing_if = "HostConfig::is_default")]
    host: HostConfig,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            speed: Speed::default(),
            frame: FrameMode::default(),
            colors: Colors::default(),
            // Both shaders on: this is their demo.
            panel: Panel {
                width: 600,
                height: 130,
                corner_radius: 9.0,
                aberration: rammi::shaders::Aberration::split(2.0),
                ..Panel::default()
            },
            host: HostConfig::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Setting {
    Speed,
}

struct Pictograms {
    config: Config,
    /// The strip, one column of lit dots per entry (bit `y` = row `y` from the top), and
    /// which pictogram each column belongs to.
    strip: Vec<(u16, usize)>,
    /// Dots scrolled so far.
    offset: usize,
    next: Instant,
}

impl Pictograms {
    fn new(config: Config) -> Pictograms {
        let mut strip = Vec::new();
        for (i, (_, rows)) in PICTOGRAMS.iter().enumerate() {
            for x in 0..16 {
                let col = rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.as_bytes().get(x) == Some(&b'#'))
                    .fold(0u16, |bits, (y, _)| bits | 1 << y);
                strip.push((col, i));
            }
            strip.extend(std::iter::repeat_n((0, i), GAP));
        }
        let next = Instant::now() + config.speed.step();
        Pictograms {
            config,
            strip,
            offset: 0,
            next,
        }
    }

    /// The strip column at dot `x` of the screen.
    fn column(&self, x: usize) -> (u16, usize) {
        self.strip[(self.offset + x) % self.strip.len()]
    }
}

impl Widget for Pictograms {
    type Msg = ();
    type Action = ();
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: Some("Accent"),
        alarm: None,
        gradient: Some("Dots"),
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
        rammi::config::save(path, &self.config)
    }

    fn handle(&mut self, _: (), _: &mut Cx) {}

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, ()>) {
        let s = d.styles;
        let inside = Rect {
            x: area.x + 1,
            y: area.y + 1,
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(2),
        };
        let (w, h) = (inside.width as usize * 2, inside.height as usize * 4);
        // The tallest pictogram is 14 dots; centre the strip's 16 rows.
        let top = h.saturating_sub(16) / 2;
        let colors = d.colors;
        let dots = Dots::from_fn(w, h, |x, y| {
            let row = y.checked_sub(top).filter(|&r| r < 16)?;
            let (bits, _) = self.column(x);
            (bits & 1 << row != 0).then(|| colors.gradient_at(1.0 - row as f64 / 15.0))
        });
        // The name of the pictogram in the middle, in the bottom edge.
        let (_, middle) = self.column(w / 2);
        s.frame()
            .title_top(s.title("pictograms"))
            .title_bottom(Line::from_iter(s.bottom(PICTOGRAMS[middle].0, s.plain)).centered())
            .render(area, buf);
        dots.draw(buf, inside);
    }

    fn act(&mut self, _: (), _: Click, _: &mut Cx) {}

    fn wake(&self) -> Option<Instant> {
        Some(self.next)
    }

    fn tick(&mut self, _: &mut Cx) {
        let now = Instant::now();
        let step = self.config.speed.step();
        while self.next <= now {
            self.offset = (self.offset + 1) % self.strip.len();
            self.next += step;
        }
    }

    fn settings(&self, _panel: bool) -> Vec<Setting> {
        vec![Setting::Speed]
    }

    fn row(&self, s: Setting) -> Row {
        match s {
            Setting::Speed => Row {
                label: "Speed".into(),
                indent: false,
                child: false,
                kind: Kind::Value(self.config.speed.name().into()),
            },
        }
    }

    fn change(&mut self, s: Setting, dir: i8, _: &mut Cx) {
        match s {
            Setting::Speed => {
                let all = Speed::ALL;
                let i = all
                    .iter()
                    .position(|&v| v == self.config.speed)
                    .unwrap_or(0) as i8;
                self.config.speed = all[(i + dir.signum()).rem_euclid(all.len() as i8) as usize];
                self.next = Instant::now() + self.config.speed.step();
            }
        }
    }
}

struct Args {
    panel: bool,
    in_panel: bool,
    x: Option<i32>,
    y: Option<i32>,
    config: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        panel: false,
        in_panel: false,
        x: None,
        y: None,
        config: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--panel" => a.panel = true,
            "--in-panel" => a.in_panel = true,
            "--x" => a.x = Some(value("--x")?.parse().map_err(|e| format!("--x: {e}"))?),
            "--y" => a.y = Some(value("--y")?.parse().map_err(|e| format!("--y: {e}"))?),
            "--config" => a.config = Some(PathBuf::from(value("--config")?)),
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(a)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{APP}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let path = args
        .config
        .clone()
        .unwrap_or_else(|| rammi::config::default_path(APP));
    let mut config: Config = match rammi::config::load(&path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{APP}: {e}");
            return ExitCode::FAILURE;
        }
    };
    config.colors.normalize();
    if args.panel {
        config.panel.wait_for_screen();
    } else if args.in_panel {
        config.panel.pick_screen(&rammi::screens::connected());
    }
    let pos = (
        args.x.unwrap_or(config.panel.x),
        args.y.unwrap_or(config.panel.y),
    );
    let (width, height) = (config.panel.width, config.panel.height);

    if args.panel {
        let mut p = config.panel.clone();
        (p.x, p.y) = pos;
        let mut pass = vec!["--config".to_string(), path.display().to_string()];
        if let Some(x) = args.x {
            pass.extend(["--x".into(), x.to_string()]);
        }
        if let Some(y) = args.y {
            pass.extend(["--y".into(), y.to_string()]);
        }
        let err = panel::exec(&p, APP, Size::Px(width, height), &pass);
        eprintln!("{APP}: can't start `kitten panel` ({err}); --panel needs kitty");
        return ExitCode::FAILURE;
    }
    if !io::stdin().is_terminal() {
        eprintln!("{APP}: run it in a terminal, or with --panel");
        return ExitCode::FAILURE;
    }
    let at = args.in_panel.then_some(Place {
        x: pos.0,
        y: pos.1,
        width,
        height,
    });
    match rammi::shell::run(Pictograms::new(config), path, at) {
        Ok(ended) => ended.code(),
        Err(e) => {
            eprintln!("{APP}: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictograms_are_16_wide_and_at_most_16_tall() {
        for (name, rows) in PICTOGRAMS {
            assert!(rows.len() <= 16, "{name}");
            assert!(rows.iter().all(|r| r.len() == 16), "{name}");
        }
    }

    #[test]
    fn the_strip_loops_with_gaps() {
        let p = Pictograms::new(Config::default());
        assert_eq!(p.strip.len(), PICTOGRAMS.len() * (16 + GAP));
        // The heart's top row starts at its third column.
        assert_eq!(p.column(2).0 & 1, 1);
        assert_eq!(p.column(16).0, 0);
        assert_eq!(p.column(p.strip.len()), p.column(0));
    }
}

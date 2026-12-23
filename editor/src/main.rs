//! editor: the editor for the rammi widgets. The settings are the editor: a list of every
//! widget, and a page each for the theme (the Colors group, a name, the eyedropper, a
//! picture to take colors from, variants), what the widgets share (rammi.toml), and each
//! widget (its file, its own settings rows, running and placing it). Changes go to drafts
//! the running widgets read at once, and to the files on Save (`board`).

mod board;
mod config;
mod files;
mod keys;
mod pick;
mod preview;
mod served;
mod store;
mod units;
mod widget;

use std::process::ExitCode;

use clap::Parser;
use rammi::cli::Common;

use crate::config::{APP, Config};
use crate::widget::Editor;

/// The editor for the rammi panels: make and save themes (picked from the screen or made
/// from a picture), set what the panels share, and edit each one: its theme, frame, pane
/// look and own settings, add or remove one, start or stop it, and move it. Changes show on
/// the running panels at once and are kept by Save. Run it in a terminal or pane, with
/// --window in a kitty window of its own, or with --panel as a desktop panel.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Open in a kitty window of its own, with the desktop's title bar, rather than here.
    #[arg(long, conflicts_with = "panel")]
    window: bool,
    /// The page to open on: theme, shared, or a panel (clock, cpu, …)
    #[arg(long, value_name = "NAME")]
    page: Option<String>,
    #[command(flatten)]
    common: Common,
}

/// Set for the copy `--window` starts: the kitty window is the editor's own.
pub const OWN_WINDOW_ENV: &str = "RAMMI_EDITOR_OWN_WINDOW";
/// The window's title.
const TITLE: &str = "Rammi Editor";

/// The window's size in cells on a page with mockups beside the rows (the theme's, the
/// shared settings'), and on the others, which are rows alone.
pub const WINDOW_CELLS: (u16, u16) = (104, 32);
pub const NARROW_COLS: u16 = 76;
/// And on the theme's page, whose three groups of rows sit side by side over the mockups.
pub const THEME_COLS: u16 = 128;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let path = (cli.common.config.clone()).unwrap_or_else(config::default_path);
    let mut config = match Config::load(&path) {
        Ok(c) => c,
        Err(e) => return rammi::cli::fail(APP, e),
    };
    if cli.window {
        return window(
            &path,
            config.window_opacity,
            cli.page.as_deref(),
            cli.common.sample,
        );
    }
    let extra: Vec<String> = cli
        .page
        .iter()
        .flat_map(|p| ["--page".to_string(), p.clone()])
        .collect();
    match cli.common.start(APP, &path, &mut config.panel, &extra) {
        Ok(at) => {
            let paths = board::Paths {
                shared: rammi::config::shared_path(),
                config_home: board::config_home(),
                program: None,
            };
            let mut world = board::World {
                sc: Box::new(units::Real {
                    program: "systemctl".into(),
                }),
                procs: units::Procs::default(),
                launch: Box::new(units::Spawn),
                mux: units::Mux::here(),
            };
            // A still editor for screenshots: only the config folder's widgets, none running,
            // and nothing started (`Editor::sample` also keeps it from changing anything).
            if cli.common.sample {
                world.sc = Box::new(units::NoUnits);
                world.procs.proc = std::path::PathBuf::from("/nonexistent");
                world.launch = Box::new(units::NoLaunch);
                world.mux = None;
            }
            let mut editor = Editor::new(config, board::Board::new(paths, world));
            if let Some(page) = &cli.page
                && !editor.open(page)
            {
                return rammi::cli::fail(APP, format!("no page called {page}"));
            }
            rammi::cli::run(APP, editor, path, at)
        }
        Err(e) => rammi::cli::fail(APP, e),
    }
}

/// Starts editor again in a new kitty window (class `editor`) and returns.
fn window(config: &std::path::Path, opacity: f32, page: Option<&str>, sample: bool) -> ExitCode {
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => return rammi::cli::fail(APP, e.to_string()),
    };
    let width = match page {
        Some("theme") => THEME_COLS,
        Some("shared") => WINDOW_CELLS.0,
        _ => NARROW_COLS,
    };
    let started = std::process::Command::new("kitty")
        .args([
            "--class",
            APP,
            "--title",
            TITLE,
            "-o",
            "remember_window_size=no",
            // For asking before the window closes on unsaved changes (`guard_window`).
            "-o",
            "allow_remote_control=yes",
            "-o",
            "confirm_os_window_close=0",
        ])
        .env(OWN_WINDOW_ENV, "1")
        .args([
            "-o",
            &format!("background_opacity={}", opacity.clamp(0.1, 1.0)),
        ])
        .args(["-o", &format!("initial_window_width={}c", width)])
        .args(["-o", &format!("initial_window_height={}c", WINDOW_CELLS.1)])
        .arg(exe)
        .arg("--config")
        .arg(config)
        .args(page.iter().flat_map(|p| ["--page", p]))
        .args(sample.then_some("--sample"))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    match started {
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => rammi::cli::fail(APP, format!("kitty: {e}")),
    }
}

//! The flags every widget takes, and how it starts: in a terminal, as a desktop panel
//! (`--panel` runs the program again inside `kitten panel`), or inside that panel
//! (`--in-panel`). Needs the `cli` feature.

use std::fmt::Display;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::panel::{self, Panel, Place, Size};
use crate::shell::Widget;
use crate::status::Markup;

/// Put in the app's clap `Cli` with `#[command(flatten)]`. The app adds its own `--status`
/// (its help says what the line shows) and anything else it takes.
#[derive(clap::Args, Clone, Debug, Default)]
pub struct Common {
    /// Open as a desktop panel (kitty's `kitten panel`, Wayland layer-shell)
    #[arg(long)]
    pub panel: bool,
    /// Panel position from the left of the screen, px (default: from the config)
    #[arg(long)]
    pub x: Option<i32>,
    /// Panel position from the top of the screen, px (default: from the config)
    #[arg(long)]
    pub y: Option<i32>,
    /// Config file [default: the app's own, under $XDG_CONFIG_HOME]
    #[arg(long, value_name = "FILE", global = true)]
    pub config: Option<PathBuf>,
    /// With --status: tmux color codes from the config's colors
    #[arg(long)]
    pub tmux: bool,
    /// With --status: at most this many columns
    #[arg(long, value_name = "N")]
    pub width: Option<usize>,
    /// Show sample values in place of live ones, without fetching or watching anything (for
    /// screenshots and demos)
    #[arg(long)]
    pub sample: bool,
    /// Set by --panel for the copy running inside the panel.
    #[arg(long, hide = true)]
    pub in_panel: bool,
    /// Serve the widget's own settings rows as JSON lines on stdin/stdout instead of
    /// running it (`shell::serve`), for a settings panel such as rada.
    #[arg(long, hide = true)]
    pub settings_serve: bool,
}

/// `start` saw `--settings-serve`: `run` serves the settings instead.
static SERVING: AtomicBool = AtomicBool::new(false);

/// Whether the widget shows sample values (`--sample`, `shell::sampling`).
pub fn sampling() -> bool {
    crate::shell::sampling()
}

impl Common {
    /// `--config`, or `app`'s default config file.
    pub fn config_path(&self, app: &str) -> PathBuf {
        self.config
            .clone()
            .unwrap_or_else(|| crate::config::default_path(app))
    }

    /// The status line's markup: tmux color codes with `--tmux`.
    pub fn markup(&self) -> Markup {
        if self.tmux {
            Markup::Tmux
        } else {
            Markup::Plain
        }
    }

    /// Gets ready to run: picks the panel's place by the screens that are on (waiting for
    /// one with `--panel`). With `--panel` it then starts `kitten panel` running this
    /// program again with `extra`, `--config`, `--x` and `--y`, and only returns if that
    /// fails. Otherwise it checks there is a terminal to draw in. `Some` is the panel's
    /// place inside a panel (logical px, like its margins and draga; kitty itself reports
    /// device px), `None` a terminal.
    ///
    /// The panel's size is `panel.width` and `panel.height`: an app sized by presets sets
    /// them from its preset when it loads the config, and a place with a size of its own
    /// replaces them.
    ///
    /// A panel that has never been placed gets a free spot (`panel::settle`).
    ///
    /// With `--settings-serve` it returns `Ok(None)` at once (no panel, no terminal
    /// needed) and `run` serves the widget's settings rows instead of running it.
    pub fn start(
        &self,
        app_id: &str,
        path: &Path,
        panel: &mut Panel,
        extra: &[String],
    ) -> Result<Option<Place>, String> {
        crate::shell::set_sampling(self.sample);
        if self.settings_serve {
            SERVING.store(true, Ordering::Relaxed);
            return Ok(None);
        }
        // `[[panel.place]]`: where to go by which screens are on (docked or not).
        if self.panel {
            panel.wait_for_screen();
            if self.x.is_none() && self.y.is_none() && !crate::config::has_place(path) {
                panel::settle(panel, path, !self.sample);
            }
        } else if self.in_panel {
            panel.pick_screen(&crate::screens::connected());
        }
        let at = Place {
            x: self.x.unwrap_or(panel.x),
            y: self.y.unwrap_or(panel.y),
            width: panel.width,
            height: panel.height,
        };
        // Reloaded in place with a size (or screen) the open panel doesn't have: only
        // opening it again gives it that.
        if self.in_panel
            && std::env::var_os(crate::shell::RELOADED_ENV).is_some()
            && std::env::var(panel::OPENED_ENV).is_ok_and(|was| was != panel::opened_as(panel))
        {
            panel::reopen();
        }
        if self.panel {
            let mut p = panel.clone();
            (p.x, p.y) = (at.x, at.y);
            let err = panel::exec(
                &p,
                app_id,
                Size::Px(at.width, at.height),
                &self.forward(path, extra),
            );
            return Err(format!(
                "can't start `kitten panel` ({err}); --panel needs kitty"
            ));
        }
        if !std::io::stdin().is_terminal() {
            return Err("run it in a terminal, or with --panel".into());
        }
        Ok(self.in_panel.then_some(at))
    }

    /// The arguments the copy in the panel gets (`--in-panel` comes from `panel::exec`).
    fn forward(&self, path: &Path, extra: &[String]) -> Vec<String> {
        let mut args = extra.to_vec();
        args.extend(["--config".into(), path.display().to_string()]);
        if let Some(x) = self.x {
            args.extend(["--x".into(), x.to_string()]);
        }
        if let Some(y) = self.y {
            args.extend(["--y".into(), y.to_string()]);
        }
        if self.sample {
            args.push("--sample".into());
        }
        args
    }
}

/// Runs the widget (`shell::run`) and turns its result into the exit code. After `start`
/// saw `--settings-serve`: serves its settings on stdin/stdout (`shell::serve`) until stdin
/// ends, without starting it.
pub fn run<W: Widget>(app: &str, w: W, path: PathBuf, at: Option<Place>) -> ExitCode {
    if SERVING.load(Ordering::Relaxed) {
        let stdin = std::io::stdin().lock();
        return match crate::shell::serve(w, path, stdin, std::io::stdout().lock()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => fail(app, e),
        };
    }
    match crate::shell::run(w, path, at) {
        Ok(crate::shell::Ended::Reload) => {
            use std::os::unix::process::CommandExt;
            let err = match std::env::current_exe().map(replaced) {
                Ok(exe) => std::process::Command::new(exe)
                    .args(std::env::args_os().skip(1))
                    .env(crate::shell::RELOADED_ENV, "1")
                    .exec(),
                Err(e) => e,
            };
            fail(app, err)
        }
        Ok(ended) => ended.code(),
        Err(e) => fail(app, e),
    }
}

/// The program to start again as: `exe`, or the file now in its place if it was replaced
/// while running (an update), which Linux names with ` (deleted)` after the old path.
fn replaced(exe: PathBuf) -> PathBuf {
    match exe.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(path) if !exe.exists() => PathBuf::from(path),
        _ => exe,
    }
}

/// `app: error` on stderr, and a failing exit code.
pub fn fail(app: &str, e: impl Display) -> ExitCode {
    eprintln!("{app}: {e}");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        common: Common,
        #[arg(long)]
        output: Option<String>,
    }

    #[test]
    fn the_panel_copy_gets_extra_args_then_the_config_and_position() {
        let cli = Cli::parse_from(["app", "--panel", "--x", "10", "--config", "/c.toml"]);
        assert!(cli.common.panel && cli.common.y.is_none());
        let args = cli.common.forward(Path::new("/c.toml"), &["cpu".into()]);
        assert_eq!(args, ["cpu", "--config", "/c.toml", "--x", "10"]);
    }

    #[test]
    fn settings_serve_needs_no_terminal_nor_panel() {
        let cli = Cli::parse_from(["app", "--settings-serve", "--panel", "--config", "/c.toml"]);
        let mut panel = Panel::default();
        let at = cli
            .common
            .start("app", Path::new("/c.toml"), &mut panel, &[]);
        assert_eq!(at, Ok(None), "no kitten panel, no terminal check");
        assert!(SERVING.load(Ordering::Relaxed));
    }

    #[test]
    fn markup_and_config_path_follow_the_flags() {
        let cli = Cli::parse_from(["app", "--tmux", "--width", "30"]);
        assert_eq!(cli.common.markup(), Markup::Tmux);
        assert_eq!(cli.common.width, Some(30));
        assert!(cli.common.config_path("app").ends_with("app/config.toml"));
        assert_eq!(Cli::parse_from(["app"]).common.markup(), Markup::Plain);
    }
}

//! vedr: the weather for the terminal or the desktop.

mod cache;
mod config;
mod icons;
mod sky;
mod status;
mod weather;
mod widget;

use std::process::ExitCode;

use clap::Parser;
use rammi::cli::Common;
use rammi::status::{Level, Markup};

use crate::config::{APP, Config};
use crate::widget::Vedr;

/// The weather: now, the next days and the hours ahead. Run it in a terminal (tmux too),
/// or with --panel as a borderless desktop panel in kitty.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(flatten)]
    common: Common,
    /// Print the weather now in one line and exit (short, default or long); reads the
    /// cache and refreshes it in the background when it's stale
    #[arg(long, value_name = "LEVEL", num_args = 0..=1, default_missing_value = "default")]
    status: Option<Level>,
    /// Fetch the weather into the cache and exit (what --status starts in the background)
    #[arg(long)]
    refresh_cache: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let path = cli.common.config_path(APP);
    let mut config = match Config::load(&path) {
        Ok(c) => c,
        Err(e) => return rammi::cli::fail(APP, e),
    };
    if cli.refresh_cache {
        return match cache::refresh(&config.weather) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{APP}: {e}");
                ExitCode::FAILURE
            }
        };
    }
    if let Some(level) = cli.status {
        println!(
            "{}",
            status_line(&config, &path, level, cli.common.markup(), cli.common.width)
        );
        return ExitCode::SUCCESS;
    }
    match cli.common.start(APP, &path, &mut config.panel, &[]) {
        Ok(at) => rammi::cli::run(APP, Vedr::new(config), path, at),
        Err(e) => rammi::cli::fail(APP, e),
    }
}

/// The cached weather as a line; empty while there's none (or it's hours old). A stale cache
/// is refreshed in the background, for the next call.
fn status_line(
    c: &Config,
    path: &std::path::Path,
    level: Level,
    markup: Markup,
    width: Option<usize>,
) -> String {
    let cached = cache::load(&c.weather);
    let refresh = std::time::Duration::from_secs(c.weather.refresh_minutes as u64 * 60);
    if cached.as_ref().is_none_or(|(_, age)| *age >= refresh) {
        cache::refresh_in_background(path);
    }
    let Some((w, _)) = cached.filter(|(_, age)| age.as_secs() < 3 * 3600) else {
        return String::new();
    };
    rammi::status::fit_levels(level, markup, width, |l| status::line(c, &w, l))
}

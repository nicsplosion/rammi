//! omr: a now-playing box for the terminal or the desktop.

mod art;
mod cava;
mod config;
mod player;
mod settings;
mod slider;
mod status;
mod sysvol;
mod ui;
mod widget;

use std::process::ExitCode;

use clap::Parser;
use rammi::cli::Common;
use rammi::status::Level;

use crate::config::{APP, Config};
use crate::widget::Omr;

/// A now-playing box (MPRIS title, buttons, seek bar, cava bars, volume slider).
/// Run it in a terminal (tmux too), or with --panel as a borderless desktop panel in kitty.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(flatten)]
    common: Common,
    /// Monitor connector name, e.g. DP-1, instead of the config's places
    #[arg(long, value_name = "NAME")]
    output: Option<String>,
    /// Print what's playing in one line and exit (short, default or long); nothing when no
    /// player is playing or paused
    #[arg(long, value_name = "LEVEL", num_args = 0..=1, default_missing_value = "default")]
    status: Option<Level>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let path = cli.common.config_path(APP);
    let mut config = match Config::load(&path) {
        Ok(c) => c,
        Err(e) => return rammi::cli::fail(APP, e),
    };
    if let Some(level) = cli.status {
        let markup = cli.common.markup();
        let text = player::now_playing(&config.players).map(|m| {
            let volume = (level == Level::Long)
                .then(|| m.volume.or_else(sysvol::read))
                .flatten();
            status::line(&config, &m, volume, level).render(markup, cli.common.width)
        });
        println!("{}", text.unwrap_or_default());
        return ExitCode::SUCCESS;
    }
    if let Some(o) = &cli.output {
        config.panel.output = o.clone();
        config.panel.places.clear();
    }
    let extra: Vec<String> = (cli.output.iter())
        .flat_map(|o| ["--output".to_string(), o.clone()])
        .collect();
    match cli.common.start(APP, &path, &mut config.panel, &extra) {
        Ok(at) => rammi::cli::run(APP, Omr::new(config), path, at),
        Err(e) => rammi::cli::fail(APP, e),
    }
}

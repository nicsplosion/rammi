//! timi: a clock for the terminal or the desktop.

mod clock;
mod config;
mod digits;
mod leds;
mod smooth;
mod status;

use std::process::ExitCode;

use clap::Parser;
use rammi::cli::Common;
use rammi::status::Level;

use crate::clock::Clock;
use crate::config::{APP, Config};

/// A clock. Run it in a terminal (tmux too), or with --panel as a borderless desktop panel
/// in kitty.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(flatten)]
    common: Common,
    /// Print the date and time in one line and exit (short, default or long)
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
        let now = chrono::Local::now().naive_local();
        println!(
            "{}",
            rammi::status::fit_levels(level, markup, cli.common.width, |l| status::line(
                &config, l, now
            ))
        );
        return ExitCode::SUCCESS;
    }
    match cli.common.start(APP, &path, &mut config.panel, &[]) {
        Ok(at) => rammi::cli::run(APP, Clock::new(config), path, at),
        Err(e) => rammi::cli::fail(APP, e),
    }
}

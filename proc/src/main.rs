//! A process list like btop's, for the terminal or the desktop.

mod config;
mod procs;
mod signal;
mod view;
mod widget;

use std::process::ExitCode;

use clap::Parser;
use rammi::cli::Common;

use crate::config::{APP, Config};
use crate::widget::ProcList;

/// A process list: pid, name, command, user, memory and CPU %, sorted by CPU or memory, or
/// as a tree. Run it in a terminal (tmux too), or with --panel as a desktop panel in kitty.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(flatten)]
    common: Common,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let path = cli.common.config_path(APP);
    let mut config = match Config::load(&path) {
        Ok(c) => c,
        Err(e) => return rammi::cli::fail(APP, e),
    };
    match cli.common.start(APP, &path, &mut config.panel, &[]) {
        Ok(at) => rammi::cli::run(APP, ProcList::new(config), path, at),
        Err(e) => rammi::cli::fail(APP, e),
    }
}

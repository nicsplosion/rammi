//! kvik: a picture viewer that draws in the rammi look (LED dots by default), as a kitty
//! panel or in a kitty window, and saves what it shows as a PNG.

mod config;
mod grid;
mod save;
mod source;
mod viewer;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use rammi::cli::Common;

use crate::config::{APP, Config, expand};
use crate::viewer::Viewer;

/// A picture viewer drawn as an LED dot matrix. Run it with --panel as a desktop panel, or
/// in a kitty window; ← → step through the picture's folder, w saves what it shows.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// A picture, or a folder of pictures [default: `file` in the config]
    #[arg(value_name = "FILE|FOLDER")]
    file: Option<PathBuf>,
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
    let mut extra = Vec::new();
    if let Some(f) = &cli.file {
        let f = expand(f);
        if !f.exists() {
            return rammi::cli::fail(APP, format!("no such file: {}", f.display()));
        }
        // Absolute, for the panel's copy and the saved config.
        extra.push(f.display().to_string());
        config.file = Some(f);
    }
    match cli.common.start(APP, &path, &mut config.panel, &extra) {
        Ok(at) => rammi::cli::run(APP, Viewer::new(config), path, at),
        Err(e) => rammi::cli::fail(APP, e),
    }
}

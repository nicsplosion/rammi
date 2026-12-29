//! blad: a few Markdown notes in tabs, for the terminal or the desktop.

mod buffer;
mod config;
mod layout;
mod markdown;
mod panel;
mod store;

use std::process::ExitCode;

use clap::Parser;
use rammi::cli::Common;

use crate::config::{APP, Config};
use crate::panel::Blad;
use crate::store::Store;

/// A few Markdown notes in tabs. Run it in a terminal (tmux too), or with --panel as a
/// borderless desktop panel in kitty.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(flatten)]
    common: Common,
    /// Print the notes' titles, in the tabs' order, and exit
    #[arg(long)]
    list: bool,
    /// Print a note (the open one without a title) and exit
    #[arg(long, value_name = "TITLE", num_args = 0..=1, default_missing_value = "")]
    print: Option<String>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let path = cli.common.config_path(APP);
    let mut config = match Config::load(&path) {
        Ok(c) => c,
        Err(e) => return rammi::cli::fail(APP, e),
    };
    if cli.list || cli.print.is_some() {
        return match print(&Store::new(config.folder()), cli.print.as_deref()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => rammi::cli::fail(APP, e),
        };
    }
    match cli.common.start(APP, &path, &mut config.panel, &[]) {
        Ok(at) => rammi::cli::run(APP, Blad::new(config), path, at),
        Err(e) => rammi::cli::fail(APP, e),
    }
}

/// `--list` (no `title`), or `--print`: the note called `title`, the open one for "".
fn print(store: &Store, title: Option<&str>) -> Result<(), String> {
    let titles = store.titles();
    let Some(title) = title else {
        titles.iter().for_each(|t| println!("{t}"));
        return Ok(());
    };
    let open = store.order().open;
    let title = match title {
        "" => titles.iter().find(|t| **t == open).or(titles.first()),
        t => titles.iter().find(|x| x.to_lowercase() == t.to_lowercase()),
    };
    let Some(title) = title else {
        return Err(format!("no such note in {}", store.folder.display()));
    };
    let (text, _) = store.read(title).map_err(|e| format!("{title}: {e}"))?;
    print!("{text}");
    Ok(())
}

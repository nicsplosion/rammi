//! stok: stock and crypto prices with sparklines, for the terminal or the desktop.

mod board;
mod cache;
mod config;
mod fetch;
mod format;
mod quotes;
mod status;
mod widget;

use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use rammi::cli::Common;
use rammi::status::{Level, Markup};

use crate::config::{APP, Config};
use crate::widget::Stok;

/// Stock and crypto prices with the day's sparklines. Run it in a terminal (tmux too), or
/// with --panel as a borderless desktop panel in kitty.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(flatten)]
    common: Common,
    /// Fetch every symbol once, print prices and exit
    #[arg(long)]
    print: bool,
    /// Print the quotes in one line and exit (short, default or long); reads the cache and
    /// refreshes it in the background when it's stale
    #[arg(long, value_name = "LEVEL", num_args = 0..=1, default_missing_value = "default")]
    status: Option<Level>,
    /// Fetch the quotes into the cache and exit (what --status starts in the background)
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
        let (board, errors) = cache::refresh(&config);
        return if board.entries.is_empty() && !errors.is_empty() {
            errors.iter().for_each(|e| eprintln!("{APP}: {e}"));
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        };
    }
    if cli.print {
        return print(&config);
    }
    if let Some(level) = cli.status {
        println!(
            "{}",
            status_line(&config, &path, level, cli.common.markup(), cli.common.width)
        );
        return ExitCode::SUCCESS;
    }
    match cli.common.start(APP, &path, &mut config.panel, &[]) {
        Ok(at) => rammi::cli::run(APP, Stok::new(config), path, at),
        Err(e) => rammi::cli::fail(APP, e),
    }
}

/// Fetches now (into the cache too) and prints a row per symbol.
fn print(cfg: &Config) -> ExitCode {
    let (board, errors) = cache::refresh(cfg);
    for id in board::ids(cfg) {
        let Some(e) = board.get(&id) else { continue };
        let q = &e.quote;
        println!(
            "{:<10} {:>12} {:>8}  {}",
            q.label,
            format::price(q.price),
            format::change(q.change_pct),
            quotes::sparkline(&q.series, cfg.spark_width.within(16))
        );
    }
    for e in &errors {
        eprintln!("{APP}: {e}");
    }
    ExitCode::SUCCESS
}

/// The cached quotes as a line; empty while there are none (or they're a day old). A stale
/// cache is refreshed in the background, for the next call.
fn status_line(
    c: &Config,
    path: &Path,
    level: Level,
    markup: Markup,
    width: Option<usize>,
) -> String {
    let now = cache::now();
    let board = cache::load(c);
    let refresh = c.refresh_minutes as u64 * 60;
    if board
        .as_ref()
        .is_none_or(|b| now.saturating_sub(b.attempted) >= refresh)
    {
        cache::refresh_in_background(path);
    }
    let Some(b) = board.filter(|b| now.saturating_sub(b.updated) < 24 * 3600) else {
        return String::new();
    };
    rammi::status::fit_levels(level, markup, width, |l| status::line(c, &b, l))
}

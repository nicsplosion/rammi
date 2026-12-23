//! fregn: tech news headlines for the terminal or the desktop.

mod cache;
mod config;
mod engine;
mod fetch;
mod pictures;
mod presets;
mod status;
mod view;
mod widget;

use std::process::ExitCode;

use clap::Parser;
use rammi::cli::Common;
use rammi::status::{Level, Markup};

use crate::cache::Cache;
use crate::config::{APP, Config};
use crate::widget::Fregn;

/// Tech news headlines, one at a time or as a ticker. Run it in a terminal (tmux too), or
/// with --panel as a borderless desktop panel in kitty.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(flatten)]
    common: Common,
    /// Print one headline in one line and exit (short, default or long); reads the cache
    /// and refreshes it in the background when a feed is due
    #[arg(long, value_name = "LEVEL", num_args = 0..=1, default_missing_value = "default")]
    status: Option<Level>,
    /// Check the feeds that are due into the cache and exit (what --status starts in the
    /// background)
    #[arg(long)]
    refresh_cache: bool,
    /// Check every enabled feed (conditional GETs), print the merged headlines and exit
    #[arg(long)]
    print: bool,
    /// List the built-in feed presets and exit
    #[arg(long)]
    list_presets: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if cli.list_presets {
        for p in presets::PRESETS {
            println!("{:<9} {}", p.id, p.title);
            for f in p.feeds {
                println!("          {:<18} {}", f.name, f.url);
            }
        }
        return ExitCode::SUCCESS;
    }
    let path = cli.common.config_path(APP);
    let mut config = match Config::load(&path) {
        Ok(c) => c,
        Err(e) => return rammi::cli::fail(APP, e),
    };
    if cli.refresh_cache {
        cache::refresh(&config.feeds);
        return ExitCode::SUCCESS;
    }
    if cli.print {
        return print(&config);
    }
    if let Some(level) = cli.status {
        println!(
            "{}",
            status_line(&config, &path, level, cli.common.tmux, cli.common.width)
        );
        return ExitCode::SUCCESS;
    }
    match cli.common.start(APP, &path, &mut config.panel, &[]) {
        Ok(at) => rammi::cli::run(APP, Fregn::new(config), path, at),
        Err(e) => rammi::cli::fail(APP, e),
    }
}

fn print(c: &Config) -> ExitCode {
    let (cache, _) = cache::update(&c.feeds, true, &fetch::agent(), |_| {});
    let now = chrono::Utc::now();
    for h in status::headlines(c, &cache) {
        println!(
            "{:>4}  {:<16}  {}",
            fetch::age(h.published, now),
            h.source,
            h.title
        );
    }
    for (feed, st) in cache.states(&c.feeds.resolved()) {
        if let Some(e) = st.error {
            eprintln!("{APP}: {e} (showing {} cached)", st.items.len());
        } else if st.fetched == 0 {
            eprintln!("{APP}: {}: not fetched yet", feed.name);
        }
    }
    ExitCode::SUCCESS
}

/// A cached headline as a line; empty while there's none. Due feeds are refreshed in the
/// background, for the next call.
fn status_line(
    c: &Config,
    path: &std::path::Path,
    level: Level,
    tmux: bool,
    width: Option<usize>,
) -> String {
    let cache = Cache::load();
    if cache.any_due(&c.feeds, cache::now()) {
        cache::refresh_in_background(path);
    }
    let items = status::headlines(c, &cache);
    let Some(h) = status::pick(&items, cache::now(), c.display.rotate_seconds) else {
        return String::new();
    };
    let markup = if tmux { Markup::Tmux } else { Markup::Plain };
    status::line(c, h, level).render(markup, width)
}

//! timr: a focus (pomodoro) timer for the terminal or the desktop.

mod config;
mod digits;
mod panel;
mod timer;

use std::io::Write;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::Parser;
use rammi::cli::Common;

use crate::config::{APP, Config};
use crate::panel::Panel;
use crate::timer::{Phase, Timer};

/// A focus (pomodoro) timer. Run it in a terminal (tmux too), or with --panel as a
/// borderless desktop panel in kitty.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(flatten)]
    common: Common,
    /// Print the cycle (phases and lengths) and exit
    #[arg(long)]
    plan: bool,
    /// Run a plain countdown on one terminal line until Ctrl+C
    #[arg(long)]
    run: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let path = cli.common.config_path(APP);
    let mut config = match Config::load(&path) {
        Ok(c) => c,
        Err(e) => return rammi::cli::fail(APP, e),
    };
    if cli.plan {
        print_plan(&Timer::new(config.plan));
        return ExitCode::SUCCESS;
    }
    if cli.run {
        run_line(Timer::new(config.plan));
    }
    match cli.common.start(APP, &path, &mut config.panel, &[]) {
        Ok(at) => rammi::cli::run(APP, Panel::new(config), path, at),
        Err(e) => rammi::cli::fail(APP, e),
    }
}

fn print_plan(t: &Timer) {
    let n = t.plan.rounds_before_long.max(1);
    for i in 1..=n {
        println!(
            "{:>2}. focus       {}",
            i,
            timer::mmss(t.length(Phase::Focus))
        );
        let brk = if i == n {
            Phase::LongBreak
        } else {
            Phase::ShortBreak
        };
        println!("    {:<11} {}", brk.label(), timer::mmss(t.length(brk)));
    }
}

fn run_line(mut t: Timer) -> ! {
    t.toggle();
    let mut last = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(250));
        let now = Instant::now();
        for done in t.tick(now - last) {
            print!("\x07");
            eprintln!("\rtimr: {} done{:20}", done.label(), "");
        }
        last = now;
        print!(
            "\r{:<10} {}  round {}   ",
            t.phase.label(),
            timer::mmss(t.remaining),
            t.rounds + 1
        );
        let _ = std::io::stdout().flush();
    }
}

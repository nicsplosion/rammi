//! verk: a todo.txt list for the terminal or the desktop.

mod config;
mod edit;
mod open;
mod status;
mod todo;
mod watch;
mod widget;

use std::path::Path;
use std::process::ExitCode;

use chrono::Local;
use clap::{Parser, Subcommand};
use rammi::cli::Common;
use rammi::status::{Level, Markup};

use crate::config::{APP, Config};
use crate::widget::Verk;

/// A todo.txt list: the open tasks by priority and due date, redrawn when the file
/// changes. Run it in a terminal (tmux too), or with --panel as a desktop panel in kitty.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(flatten)]
    common: Common,
    #[command(subcommand)]
    cmd: Option<Cmd>,
    /// Print the open tasks in one line and exit (short, default or long)
    #[arg(long, value_name = "LEVEL", num_args = 0..=1, default_missing_value = "default")]
    status: Option<Level>,
    /// Print the list once, with line numbers for `verk done N`, and exit
    #[arg(long)]
    print: bool,
}

#[derive(Subcommand)]
enum Cmd {
    /// Add a task (today's creation date goes after its priority)
    Add {
        #[arg(required = true, num_args = 1.., value_name = "TEXT")]
        text: Vec<String>,
    },
    /// Mark tasks done by line number (as `--print` shows them)
    Done {
        #[arg(required = true, num_args = 1.., value_name = "N")]
        lines: Vec<usize>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let path = cli.common.config_path(APP);
    let mut config = match Config::load(&path) {
        Ok(c) => c,
        Err(e) => return rammi::cli::fail(APP, e),
    };
    let result = match &cli.cmd {
        Some(Cmd::Add { text }) => add(&config.path(), &text.join(" ")),
        Some(Cmd::Done { lines }) => done(&config.path(), lines),
        None if cli.print => print(&config),
        None => Ok(()),
    };
    if cli.cmd.is_some() || cli.print {
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => rammi::cli::fail(APP, e),
        };
    }
    if let Some(level) = cli.status {
        println!(
            "{}",
            status_line(&config, level, cli.common.markup(), cli.common.width)
        );
        return ExitCode::SUCCESS;
    }
    match cli.common.start(APP, &path, &mut config.panel, &[]) {
        Ok(at) => rammi::cli::run(APP, Verk::new(config), path, at),
        Err(e) => rammi::cli::fail(APP, e),
    }
}

fn read(file: &Path) -> Result<String, String> {
    std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))
}

fn add(file: &Path, task: &str) -> Result<(), String> {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let (out, n) = edit::add(&text, task, Local::now().date_naive())?;
    edit::write(file, &out).map_err(|e| format!("{}: {e}", file.display()))?;
    println!("{n} {}", out.lines().last().unwrap_or_default());
    Ok(())
}

fn done(file: &Path, lines: &[usize]) -> Result<(), String> {
    let today = Local::now().date_naive();
    let mut text = read(file)?;
    let mut changed = Vec::new();
    for &n in lines {
        let (out, line, next) = edit::done(&text, n, today)?;
        text = out;
        changed.push(format!("{n} {line}"));
        if let Some(next) = next {
            changed.push(format!("+ {next}"));
        }
    }
    edit::write(file, &text).map_err(|e| format!("{}: {e}", file.display()))?;
    for c in changed {
        println!("{c}");
    }
    Ok(())
}

fn print(c: &Config) -> Result<(), String> {
    let tasks = todo::parse(&read(&c.path())?);
    let today = Local::now().date_naive();
    let shown = todo::view(&tasks, c.show(), &c.filter, c.sort, today);
    let limit = if c.max_items == 0 {
        shown.len()
    } else {
        c.max_items
    };
    let w = shown
        .iter()
        .map(|t| t.line)
        .max()
        .unwrap_or(0)
        .to_string()
        .len();
    for t in shown.iter().take(limit) {
        let mark = if t.done { "x" } else { " " };
        let pri = t
            .priority
            .map(|p| format!("({p})"))
            .unwrap_or_else(|| "   ".into());
        println!("{:>w$} {mark} {pri} {}", t.line, t.text);
    }
    Ok(())
}

/// The open tasks as a line; empty when there are none or the file can't be read.
fn status_line(c: &Config, level: Level, markup: Markup, width: Option<usize>) -> String {
    let Ok(text) = std::fs::read_to_string(c.path()) else {
        return String::new();
    };
    let (today, colors) = (Local::now().date_naive(), c.colors.resolve());
    let show = todo::Show {
        done: false,
        ..c.show()
    };
    let shown = todo::view(&todo::parse(&text), show, &c.filter, c.sort, today);
    rammi::status::fit_levels(level, markup, width, |l| {
        status::line(&shown, today, &colors, l)
    })
}

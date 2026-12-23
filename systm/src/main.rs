//! systm: system status in braille graphs, one box per component (cpu, mem, net, gpu,
//! battery, disk, and info: a summary of facts), each its own widget with its own config
//! and panel.

mod battery;
mod common;
mod component;
mod config;
mod cpu;
mod detail;
mod disk;
mod edge;
mod gpu;
mod graph;
mod grid;
mod history;
mod info;
mod mem;
mod net;
mod procs;
mod sample;
mod state;
mod units;
mod view3d;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use rammi::cli::Common;
use rammi::shell::Widget;
use rammi::status::{Level, Markup};

use crate::component::Component;
use crate::config::{Config, Part};

pub const APP: &str = "systm";

/// System status as big braille graphs with little text. Each component is its own box:
/// run it in a terminal (tmux too), or with --panel as a borderless desktop panel in kitty.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Which box
    component: Component,
    #[command(flatten)]
    common: Common,
    /// Print the component in one line and exit (short, default or long)
    #[arg(long, value_name = "LEVEL", num_args = 0..=1, default_missing_value = "default")]
    status: Option<Level>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let c = cli.component;
    let path = cli.common.config.clone().unwrap_or_else(|| c.config_path());
    match c {
        Component::Cpu => run(
            &cli,
            path,
            Config::with_place(40, 40),
            cpu::status::status_line,
            cpu::widget::Cpu::new,
        ),
        Component::Mem => run(
            &cli,
            path,
            Config::with_place(40, 330),
            mem::status::status_line,
            mem::widget::MemWidget::new,
        ),
        Component::Net => run(
            &cli,
            path,
            Config::with_place(40, 560),
            net::status::status_line,
            net::widget::NetWidget::new,
        ),
        Component::Gpu => run(
            &cli,
            path,
            gpu::defaults(),
            gpu::status::status_line,
            gpu::widget::GpuWidget::new,
        ),
        Component::Battery => run(
            &cli,
            path,
            Config::with_place(40, 1040),
            battery::status::status_line,
            battery::widget::BatteryWidget::new,
        ),
        Component::Disk => run(
            &cli,
            path,
            disk::defaults(),
            disk::status::status_line,
            disk::widget::DiskWidget::new,
        ),
        Component::Info => run(
            &cli,
            path,
            Config::with_place(40, 40),
            info::status::status_line,
            info::widget::InfoWidget::new,
        ),
    }
}

type StatusFn<P> = fn(&Config<P>, Level, Markup, Option<usize>) -> String;

/// Loads the component's config (`defaults` when there's no file), then prints its status
/// line or runs its widget.
fn run<P: Part, W: Widget>(
    cli: &Cli,
    path: PathBuf,
    defaults: Config<P>,
    status: StatusFn<P>,
    widget: impl FnOnce(Config<P>) -> W,
) -> ExitCode {
    let config = match Config::<P>::load(&path, defaults) {
        Ok(c) => c,
        Err(e) => return rammi::cli::fail(APP, e),
    };
    if let Some(level) = cli.status {
        println!(
            "{}",
            status(&config, level, cli.common.markup(), cli.common.width)
        );
        return ExitCode::SUCCESS;
    }
    launch(cli, path, config, widget)
}

/// Runs the widget here, in its panel, or (`--panel`) starts the panel.
fn launch<P: Part, W: Widget>(
    cli: &Cli,
    path: PathBuf,
    mut config: Config<P>,
    widget: impl FnOnce(Config<P>) -> W,
) -> ExitCode {
    let c = cli.component;
    match (cli.common).start(&c.app_id(), &path, &mut config.panel, &[c.name().into()]) {
        Ok(at) => rammi::cli::run(APP, widget(config), path, at),
        Err(e) => rammi::cli::fail(APP, e),
    }
}

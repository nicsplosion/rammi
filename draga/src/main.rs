//! draga: move and resize a desktop widget.
//!
//! Shows four registration marks around a rectangle on a full-screen overlay. Drag to move
//! (or a corner to resize, with `--resize`) and let go, and draga prints the new rectangle
//! as `x y width height`; the caller applies it to its widget. Esc or right-click cancels.

mod geom;
mod marks;
mod overlay;
mod popup;

use std::process::ExitCode;

use clap::Parser;

use geom::Rect;

#[derive(Parser)]
#[command(version, about = "Move and resize a desktop widget")]
struct Cli {
    /// Output (monitor) to cover, e.g. DP-1. Default: the compositor's choice.
    #[arg(long)]
    output: Option<String>,

    /// Current rectangle as x,y,width,height in logical px relative to the output.
    #[arg(long, value_parser = parse_rect)]
    rect: Rect,

    /// Allow resizing from the corners.
    #[arg(long)]
    resize: bool,

    /// Smallest size when resizing, as width,height.
    #[arg(long, value_parser = parse_size, default_value = "40,20")]
    min_size: (f64, f64),

    /// With --resize: change the size in whole steps of width,height (e.g. a terminal's
    /// cell size in logical px). Printed sizes are whole steps rounded up to whole px.
    #[arg(long, value_parser = parse_size)]
    step: Option<(f64, f64)>,

    /// Another rectangle (x,y,width,height) to snap to; repeatable.
    #[arg(long, value_parser = parse_rect)]
    snap_to: Vec<Rect>,

    /// Gap kept from the output's edges and from --snap-to rectangles when snapping.
    #[arg(long, default_value_t = 0.0)]
    gap: f64,

    /// Snap distance in logical px; 0 starts with snapping off.
    #[arg(long, default_value_t = 12.0)]
    snap: f64,

    /// Color of the marks and popup frame.
    #[arg(long, default_value = "#ffffff", value_parser = marks::parse_color)]
    color: marks::Rgb,

    /// Opacity of the dim over the output, 0 to 1.
    #[arg(long, default_value_t = 0.15)]
    dim: f64,

    /// Font file for the popup. Default: fontconfig's monospace.
    #[arg(long)]
    font: Option<String>,

    /// The rectangle follows the pointer and a click places it, instead of a drag.
    #[arg(long)]
    follow: bool,
}

fn numbers(s: &str, n: usize, what: &str) -> Result<Vec<f64>, String> {
    let v = s
        .split(',')
        .map(|p| p.trim().parse::<f64>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| format!("expected {what}, got {s:?}"))?;
    if v.len() != n {
        return Err(format!("expected {what}, got {s:?}"));
    }
    Ok(v)
}

fn parse_rect(s: &str) -> Result<Rect, String> {
    match numbers(s, 4, "x,y,width,height")?[..] {
        [x, y, w, h] if w > 0.0 && h > 0.0 => Ok(Rect { x, y, w, h }),
        _ => Err(format!(
            "expected x,y,width,height with a positive size, got {s:?}"
        )),
    }
}

fn parse_size(s: &str) -> Result<(f64, f64), String> {
    match numbers(s, 2, "width,height")?[..] {
        [w, h] if w > 0.0 && h > 0.0 => Ok((w, h)),
        _ => Err(format!("expected a positive width,height, got {s:?}")),
    }
}

/// Exit status: 0 placed (prints `x y width height`), 1 cancelled, 2 error.
fn main() -> ExitCode {
    let cli = Cli::parse();
    let opts = overlay::Options {
        output: cli.output,
        rect: cli.rect,
        color: cli.color,
        dim: cli.dim,
        resize: cli.resize.then_some(cli.min_size),
        step: cli.step,
        snap_to: cli.snap_to,
        gap: cli.gap,
        snap: cli.snap.max(0.0),
        font: cli.font,
        follow: cli.follow,
    };
    match overlay::run(opts) {
        Ok(overlay::Outcome::Placed(r)) => {
            println!("{} {} {} {}", r.x, r.y, r.w, r.h);
            ExitCode::SUCCESS
        }
        Ok(overlay::Outcome::Cancelled) => ExitCode::from(1),
        Err(e) => {
            eprintln!("draga: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rects_and_sizes() {
        let r = parse_rect("2985,234,450,94").unwrap();
        assert_eq!((r.x, r.y, r.w, r.h), (2985.0, 234.0, 450.0, 94.0));
        assert!(parse_rect("1,2,3").is_err());
        assert!(parse_rect("1,2,0,4").is_err());
        assert!(parse_rect("a,b,c,d").is_err());
        assert_eq!(parse_size("240,60"), Ok((240.0, 60.0)));
        assert!(parse_size("240").is_err());
    }
}

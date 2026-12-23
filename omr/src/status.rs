//! `omr --status`: what's playing in one line.

use rammi::color::DIM;
use rammi::status::{Level, Line, bar, clock};

use crate::config::Config;
use crate::player::Meta;

/// Cells of the progress bar in the long line.
const BAR: usize = 12;

/// `volume`: the player's or the system's, for the long line.
pub fn line(c: &Config, m: &Meta, volume: Option<f64>, level: Level) -> Line {
    let colors = c.colors.resolve();
    let mut l = Line::new();
    let icon = if m.playing { "▶ " } else { "❚❚ " };
    l.push(icon, Some(colors.accent));
    l.flex(m.title.clone(), Some(colors.text));
    if level != Level::Short && m.len > 0 {
        l.push("  ", None);
        if level == Level::Long {
            let (done, rest) = bar(m.pos as f64 / m.len as f64, BAR);
            l.push(done, Some(colors.border));
            l.push(rest, Some(DIM));
            l.push(" ", None);
        }
        l.push(
            format!("{}/{}", clock(m.pos), clock(m.len)),
            Some(colors.text),
        );
    }
    if level == Level::Long
        && let Some(v) = volume
    {
        l.push(" · ", Some(colors.border));
        l.push(
            format!("vol {}%", (v * 100.0).round() as i64),
            Some(colors.accent),
        );
    }
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use rammi::status::Markup;

    fn meta(playing: bool) -> Meta {
        Meta {
            title: "Artist – Drive".into(),
            playing,
            has_player: true,
            pos: 1251,
            len: 6048,
            ..Default::default()
        }
    }

    #[test]
    fn levels() {
        let c = Config::default();
        let text = |m: &Meta, l| line(&c, m, Some(0.5), l).render(Markup::Plain, None);
        assert_eq!(text(&meta(true), Level::Short), "▶ Artist – Drive");
        assert_eq!(
            text(&meta(true), Level::Default),
            "▶ Artist – Drive  20:51/1:40:48"
        );
        assert_eq!(
            text(&meta(true), Level::Long),
            "▶ Artist – Drive  ━━────────── 20:51/1:40:48 · vol 50%"
        );
        assert_eq!(
            text(&meta(false), Level::Default),
            "❚❚ Artist – Drive  20:51/1:40:48"
        );
    }

    #[test]
    fn the_title_shortens_to_fit() {
        let c = Config::default();
        let out = line(&c, &meta(true), None, Level::Default).render(Markup::Plain, Some(24));
        assert_eq!(out, "▶ Artist…  20:51/1:40:48");
    }

    #[test]
    fn streams_without_a_length_have_no_time() {
        let c = Config::default();
        let mut m = meta(true);
        m.len = 0;
        assert_eq!(
            line(&c, &m, None, Level::Long).render(Markup::Plain, None),
            "▶ Artist – Drive"
        );
    }
}

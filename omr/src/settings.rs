//! omr's own settings rows; the shell adds Position and the Colors group.

use rammi::colors::{Names, cycle};
use rammi::list::{Kind, Row};

use crate::config::{ArtStyle, BarStyle, Config};

/// omr's accent is the volume slider; its gradient colors the bars.
pub const NAMES: Names = Names {
    accent: Some("Volume"),
    alarm: None,
    gradient: Some("Bar"),
};

const PLAYERS: &[(&str, &str)] = &[("any", "%any"), ("spotify first", "spotify,%any")];

/// The Players choices as (shown, value): the presets, then each running player alone (a
/// lock on it), then the current value if it is none of those.
fn player_choices(current: &str, running: &[String]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = PLAYERS
        .iter()
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect();
    for v in running.iter().map(String::as_str).chain([current]) {
        if !v.is_empty() && !out.iter().any(|(_, o)| o == v) {
            out.push((player_label(v), v.to_string()));
        }
    }
    out
}

fn player_label(value: &str) -> String {
    match PLAYERS.iter().find(|(_, v)| *v == value) {
        Some((n, _)) => n.to_string(),
        None if is_lock(value) => format!("{value} only"),
        None => value.to_string(),
    }
}

/// `players` names one player and nothing else.
pub fn is_lock(players: &str) -> bool {
    let p = players.trim();
    !p.is_empty() && !p.contains(',') && !p.contains('%')
}
const VOLUME_STEPS: &[u8] = &[1, 2, 5, 10];
const COVER_DOTS: &[u16] = &[16, 24, 32, 48, 64, 96, 128];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Players,
    VolumeStep,
    AlbumArt,
    CoverDots,
    BarStyle,
}

/// The rows to show: Cover dots only under the dots cover it sizes.
pub fn shown(c: &Config) -> Vec<Setting> {
    let mut rows = vec![Setting::Players, Setting::VolumeStep, Setting::AlbumArt];
    if c.album_art == ArtStyle::Dots {
        rows.push(Setting::CoverDots);
    }
    rows.push(Setting::BarStyle);
    rows
}

impl Setting {
    /// `running`: the players open now, offered as locks.
    pub fn row(self, c: &Config, running: &[String]) -> Row {
        Row {
            label: self.label().into(),
            indent: false,
            child: self == Setting::CoverDots,
            kind: Kind::Value(self.value(c, running)),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Setting::Players => "Players",
            Setting::VolumeStep => "Wheel step",
            Setting::AlbumArt => "Album art",
            Setting::CoverDots => "Cover dots",
            Setting::BarStyle => "Bar style",
        }
    }

    pub fn value(self, c: &Config, running: &[String]) -> String {
        match self {
            Setting::Players => {
                let lock = is_lock(&c.players) && !running.contains(&c.players);
                let label = player_label(&c.players);
                if lock {
                    format!("{label} (not open)")
                } else {
                    label
                }
            }
            Setting::VolumeStep => format!("{}%", c.volume_step),
            Setting::AlbumArt => match c.album_art {
                ArtStyle::Off => "off",
                ArtStyle::Blocks => "blocks",
                ArtStyle::Dots => "dots",
                ArtStyle::Photo => "photo",
            }
            .into(),
            Setting::CoverDots => c.cover_dots.to_string(),
            Setting::BarStyle => match c.bar_style {
                BarStyle::Blocks => "blocks",
                BarStyle::Dots => "dots",
            }
            .into(),
        }
    }

    /// Step to the previous (`dir < 0`) or next value, wrapping around.
    pub fn change(self, c: &mut Config, dir: i8, running: &[String]) {
        match self {
            Setting::Players => {
                let choices = player_choices(&c.players, running);
                let values: Vec<&str> = choices.iter().map(|(_, v)| v.as_str()).collect();
                c.players = cycle(&values, c.players.as_str(), dir).into();
            }
            Setting::VolumeStep => c.volume_step = cycle(VOLUME_STEPS, c.volume_step, dir),
            Setting::AlbumArt => {
                let all = [
                    ArtStyle::Off,
                    ArtStyle::Blocks,
                    ArtStyle::Dots,
                    ArtStyle::Photo,
                ];
                c.album_art = cycle(&all, c.album_art, dir)
            }
            Setting::CoverDots => c.cover_dots = cycle(COVER_DOTS, c.cover_dots, dir),
            Setting::BarStyle => {
                c.bar_style = cycle(&[BarStyle::Blocks, BarStyle::Dots], c.bar_style, dir)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_cycle_and_wrap() {
        let mut c = Config::default();
        Setting::VolumeStep.change(&mut c, 1, &[]);
        assert_eq!(c.volume_step, 10);
        Setting::VolumeStep.change(&mut c, 1, &[]);
        assert_eq!(c.volume_step, 1);
        Setting::Players.change(&mut c, 1, &[]);
        assert_eq!(Setting::Players.value(&c, &[]), "spotify first");
        Setting::BarStyle.change(&mut c, -1, &[]);
        assert_eq!(Setting::BarStyle.value(&c, &[]), "dots");
        Setting::AlbumArt.change(&mut c, 1, &[]);
        assert_eq!(Setting::AlbumArt.value(&c, &[]), "photo");
        Setting::AlbumArt.change(&mut c, 1, &[]);
        assert_eq!(Setting::AlbumArt.value(&c, &[]), "off");
        Setting::CoverDots.change(&mut c, 1, &[]);
        assert_eq!(Setting::CoverDots.value(&c, &[]), "48");
    }

    #[test]
    fn cover_dots_is_a_child_of_album_art_shown_for_dots_only() {
        let mut c = Config::default();
        c.album_art = ArtStyle::Dots;
        let rows = shown(&c);
        let art = rows.iter().position(|s| *s == Setting::AlbumArt).unwrap();
        assert_eq!(rows[art + 1], Setting::CoverDots);
        assert!(Setting::CoverDots.row(&c, &[]).child);
        assert!(!Setting::AlbumArt.row(&c, &[]).child);
        c.album_art = ArtStyle::Photo;
        assert!(!shown(&c).contains(&Setting::CoverDots));
    }

    #[test]
    fn running_players_are_offered_as_locks() {
        let running = vec!["JellyfinDesktop".to_string(), "spotify".to_string()];
        let mut c = Config::default();
        let mut seen = Vec::new();
        for _ in 0..4 {
            Setting::Players.change(&mut c, 1, &running);
            seen.push(Setting::Players.value(&c, &running));
        }
        assert_eq!(
            seen,
            [
                "spotify first",
                "JellyfinDesktop only",
                "spotify only",
                "any"
            ]
        );
        c.players = "vlc".into();
        assert_eq!(Setting::Players.value(&c, &running), "vlc only (not open)");
        Setting::Players.change(&mut c, -1, &running);
        assert_eq!(c.players, "spotify", "a closed lock stays in the cycle");
        assert!(is_lock("spotify") && !is_lock("spotify,%any") && !is_lock("%any"));
    }
}

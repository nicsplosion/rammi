//! Settings, stored as TOML in `$XDG_CONFIG_HOME/omr/config.toml`.

use std::io;
use std::path::Path;

use rammi::colors::Colors;
use rammi::frame::FrameMode;
use rammi::host::HostConfig;
use rammi::hud::FrameStyle;
pub use rammi::panel::Panel;
pub use rammi::thumb::Style as ArtStyle;
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// playerctl player order, e.g. `spotify,%any`.
    pub players: String,
    /// Volume change per mouse-wheel notch, in percent.
    pub volume_step: u8,
    /// The album cover beside the bars: off, blocks or dots.
    #[serde(deserialize_with = "art_style")]
    pub album_art: ArtStyle,
    /// Dots across the cover in the `dots` style where the terminal shows pictures.
    pub cover_dots: u16,
    pub bar_style: BarStyle,
    /// Whether the box is drawn.
    #[serde(skip_serializing_if = "FrameMode::is_default")]
    pub frame: FrameMode,
    /// The frame's HUD details (the rows under Frame).
    #[serde(skip_serializing_if = "FrameStyle::is_default")]
    pub frame_style: FrameStyle,
    #[serde(deserialize_with = "colors_table")]
    pub colors: Colors,
    pub panel: Panel,
    /// What the terminal can do, when detection gets it wrong (`[host]`).
    #[serde(skip_serializing_if = "HostConfig::is_default")]
    pub host: HostConfig,
    /// Colors from before the `[colors]` table; moved into it on load.
    #[serde(flatten, skip_serializing)]
    legacy: LegacyColors,
}

/// `[colors]`, also with the names omr used before rammi: `volume` (the accent) and `bars`
/// (the gradient).
fn colors_table<'de, D: Deserializer<'de>>(d: D) -> Result<Colors, D::Error> {
    #[derive(Deserialize)]
    #[serde(default)]
    struct Table {
        theme: String,
        border: String,
        text: String,
        #[serde(alias = "volume")]
        accent: String,
        alarm: String,
        #[serde(alias = "bars")]
        gradient: Vec<String>,
    }
    impl Default for Table {
        fn default() -> Table {
            let c = Colors::default();
            Table {
                theme: c.theme,
                border: c.border,
                text: c.text,
                accent: c.accent,
                alarm: c.alarm,
                gradient: c.gradient,
            }
        }
    }
    let t = Table::deserialize(d)?;
    Ok(Colors {
        theme: t.theme,
        border: t.border,
        text: t.text,
        accent: t.accent,
        alarm: t.alarm,
        gradient: t.gradient,
    })
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
struct LegacyColors {
    #[serde(alias = "frame_color")]
    border_color: Option<String>,
    text_color: Option<String>,
    volume_color: Option<String>,
    bar_colors: Option<Vec<String>>,
    /// A bar preset name.
    bars: Option<String>,
}

/// `album_art`, also as the on/off switch it was before the styles (`true` is the default
/// style).
fn art_style<'de, D: Deserializer<'de>>(d: D) -> Result<ArtStyle, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Value {
        Switch(bool),
        Style(ArtStyle),
    }
    Ok(match Value::deserialize(d)? {
        Value::Switch(true) => ArtStyle::default(),
        Value::Switch(false) => ArtStyle::Off,
        Value::Style(s) => s,
    })
}

/// How the audio bars are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BarStyle {
    /// Eighth blocks (▁▂▃…█), one bar per other cell.
    #[default]
    Blocks,
    /// Braille dots like btop's graphs: two bars per cell, four steps per row.
    Dots,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            players: "%any".into(),
            volume_step: 5,
            album_art: ArtStyle::default(),
            cover_dots: 32,
            bar_style: BarStyle::default(),
            colors: Colors::default(),
            panel: Panel::default(),
            frame: FrameMode::default(),
            frame_style: FrameStyle::default(),
            host: HostConfig::default(),
            legacy: LegacyColors::default(),
        }
    }
}

/// The cover's dots across, as a config may set them.
const MIN_COVER_DOTS: u16 = 8;
const MAX_COVER_DOTS: u16 = 128;

pub const APP: &str = "omr";

impl Config {
    /// A missing file gives the defaults; an invalid one is an error (never overwritten).
    pub fn load(path: &Path) -> Result<Config, String> {
        let mut c: Config = rammi::config::load(path)?;
        c.upgrade();
        Ok(c)
    }

    /// Moves colors from older files into `[colors]` and repairs hand-edited values.
    fn upgrade(&mut self) {
        let old = std::mem::take(&mut self.legacy);
        let c = &mut self.colors;
        if let Some(v) = old.border_color {
            c.accent = v.clone();
            c.border = v;
        }
        if let Some(v) = old.text_color {
            c.text = v;
        }
        if let Some(v) = old.volume_color.filter(|v| !v.is_empty()) {
            c.accent = v;
        }
        match (old.bar_colors, old.bars) {
            (Some(v), _) => c.gradient = v,
            (None, Some(name)) => c.set_gradient_preset(&name),
            (None, None) => {}
        }
        c.normalize();
        self.volume_step = self.volume_step.clamp(1, 25);
        self.cover_dots = self.cover_dots.clamp(MIN_COVER_DOTS, MAX_COVER_DOTS);
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        rammi::config::save(path, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rammi::colors::gradient_preset_colors;

    #[test]
    fn album_art_reads_the_old_switch_and_the_styles() {
        let art = |t: &str| toml::from_str::<Config>(t).unwrap().album_art;
        assert_eq!(art("album_art = true"), ArtStyle::Dots);
        assert_eq!(art("album_art = false"), ArtStyle::Off);
        assert_eq!(art("album_art = \"blocks\""), ArtStyle::Blocks);
        assert_eq!(art(""), ArtStyle::Dots);
        let saved = toml::to_string(&Config::default()).unwrap();
        assert!(saved.contains("album_art = \"dots\""), "{saved}");
    }

    #[test]
    fn moves_older_colors_into_the_table() {
        let mut c: Config =
            toml::from_str("frame_color = \"#e6500a\"\nbars = \"ember\"\n").unwrap();
        c.upgrade();
        assert_eq!(c.colors.border, "#e6500a");
        assert_eq!(c.colors.accent, "#e6500a");
        assert_eq!(c.colors.gradient, gradient_preset_colors("ember"));
        let saved = toml::to_string(&c).unwrap();
        assert!(saved.contains("[colors]"));
        assert!(!saved.contains("frame_color") && !saved.contains("bar_colors"));
    }

    #[test]
    fn newer_flat_keys_move_too() {
        let text = "border_color = \"#111111\"\nvolume_color = \"#222222\"\nbar_colors = [\"#000000\", \"#646464\"]\n";
        let mut c: Config = toml::from_str(text).unwrap();
        c.upgrade();
        assert_eq!(
            (c.colors.border.as_str(), c.colors.accent.as_str()),
            ("#111111", "#222222")
        );
        assert_eq!(c.colors.gradient.len(), 3);
    }

    #[test]
    fn reads_omr_color_names_and_saves_rammi_ones() {
        let text =
            "[colors]\nvolume = \"#222222\"\nbars = [\"#000000\", \"#111111\", \"#646464\"]\n";
        let mut c: Config = toml::from_str(text).unwrap();
        c.upgrade();
        assert_eq!(c.colors.accent, "#222222");
        assert_eq!(c.colors.gradient.len(), 3);
        assert_eq!(c.colors.border, Colors::default().border);
        let saved = toml::to_string(&c).unwrap();
        assert!(saved.contains("accent") && saved.contains("gradient"));
        assert!(!saved.contains("volume =") && !saved.contains("bars ="));
    }

    #[test]
    fn saved_config_loads_back_the_same() {
        let mut c = Config::default();
        c.colors.text = "#123456".into();
        let mut back: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        back.upgrade();
        assert_eq!(back, c);
    }
}

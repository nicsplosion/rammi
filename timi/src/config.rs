//! Settings, stored as TOML in `$XDG_CONFIG_HOME/timi/config.toml`.

use std::path::Path;

use rammi::colors::Colors;
use rammi::dots::Fill;
use rammi::frame::FrameMode;
use rammi::host::HostConfig;
use rammi::hud::FrameStyle;
use rammi::panel::Panel;
use serde::{Deserialize, Serialize};

pub const APP: &str = "timi";

/// Narrowest panel: the settings list needs this much.
const MIN_COLS: u16 = 44;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub size: SizePreset,
    /// Whether the box is drawn.
    #[serde(skip_serializing_if = "FrameMode::is_default")]
    pub frame: FrameMode,
    /// The frame's HUD details (the rows under Frame).
    #[serde(skip_serializing_if = "FrameStyle::is_default")]
    pub frame_style: FrameStyle,
    pub clock: ClockConfig,
    pub colors: Colors,
    pub panel: Panel,
    #[serde(skip_serializing_if = "HostConfig::is_default")]
    pub host: HostConfig,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockConfig {
    pub font: TimeFont,
    /// Solid, or btop-style braille dots (not for the thin font).
    pub fill: Fill,
    /// The `leds` font shows the dots that are off, faintly.
    pub unlit: bool,
    pub seconds: bool,
    #[serde(rename = "24_hour")]
    pub hour24: bool,
    pub date: DateStyle,
    /// The `system` font's fontconfig pattern, e.g. `JetBrains Mono:bold`; empty = sans.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub family: String,
}

impl Default for ClockConfig {
    fn default() -> Self {
        ClockConfig {
            font: TimeFont::default(),
            fill: Fill::default(),
            unlit: true,
            seconds: false,
            hour24: false,
            date: DateStyle::default(),
            family: String::new(),
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Config, String> {
        let mut c: Config = rammi::config::load(path)?;
        c.colors.normalize();
        (c.panel.width, c.panel.height) = c.panel_px();
        Ok(c)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        rammi::config::save(path, self)
    }

    /// Panel size in cells, frame included.
    pub fn panel_cells(&self) -> (u16, u16) {
        ((self.size.cols() + 2).max(MIN_COLS), self.size.rows())
    }

    /// Panel size in logical px: the cells, rounded up so kitty fits them all.
    pub fn panel_px(&self) -> (u32, u32) {
        let (cols, rows) = self.panel_cells();
        rammi::panel::cells_px(self.panel.font_size, cols, rows)
    }
}

/// Panel sizes, like a phone's home-screen widgets. In a terminal the pane sets the size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SizePreset {
    #[default]
    Medium,
    Large,
}

impl SizePreset {
    pub const ALL: &[SizePreset] = &[SizePreset::Medium, SizePreset::Large];

    pub fn name(self) -> &'static str {
        match self {
            SizePreset::Medium => "medium",
            SizePreset::Large => "large",
        }
    }

    /// Columns inside the frame; fits `12:34 PM` in block digits two pixels per cell.
    pub fn cols(self) -> u16 {
        match self {
            SizePreset::Medium => 41,
            SizePreset::Large => 58,
        }
    }

    pub fn rows(self) -> u16 {
        match self {
            SizePreset::Medium => 7,
            SizePreset::Large => 19,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimeFont {
    /// Square pixels, like tty-clock.
    #[default]
    Block,
    /// A seven-segment display.
    Segment,
    /// Box-drawing lines with rounded corners.
    Thin,
    /// A 5×7 LED matrix: round dots as a picture (or in braille dots).
    Leds,
    /// System fonts, drawn as a picture (or in dots without kitty graphics).
    Sans,
    Mono,
    Serif,
    /// Any installed font, by the `family` pattern.
    System,
}

impl TimeFont {
    pub const ALL: &[TimeFont] = &[
        TimeFont::Block,
        TimeFont::Segment,
        TimeFont::Thin,
        TimeFont::Leds,
        TimeFont::Sans,
        TimeFont::Mono,
        TimeFont::Serif,
        TimeFont::System,
    ];

    pub fn name(self) -> &'static str {
        match self {
            TimeFont::Block => "block",
            TimeFont::Segment => "segment",
            TimeFont::Thin => "thin",
            TimeFont::Leds => "leds",
            TimeFont::Sans => "sans",
            TimeFont::Mono => "mono",
            TimeFont::Serif => "serif",
            TimeFont::System => "system",
        }
    }

    /// The fontconfig pattern of a system font; `family` is the `system` font's.
    pub fn pattern(self, family: &str) -> Option<String> {
        let p = match self {
            TimeFont::Sans => "sans-serif:bold",
            TimeFont::Mono => "monospace:bold",
            TimeFont::Serif => "serif",
            TimeFont::System if family.trim().is_empty() => "sans-serif:bold",
            TimeFont::System => family.trim(),
            _ => return None,
        };
        Some(p.to_string())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DateStyle {
    /// Saturday, December 19
    #[default]
    Long,
    /// Sat Dec 19
    Short,
    /// 2026-12-19
    Numeric,
    Off,
}

impl DateStyle {
    pub const ALL: &[DateStyle] = &[
        DateStyle::Long,
        DateStyle::Short,
        DateStyle::Numeric,
        DateStyle::Off,
    ];

    pub fn name(self) -> &'static str {
        match self {
            DateStyle::Long => "long",
            DateStyle::Short => "short",
            DateStyle::Numeric => "numeric",
            DateStyle::Off => "off",
        }
    }

    pub fn format(self) -> Option<&'static str> {
        match self {
            DateStyle::Long => Some("%A, %B %-d"),
            DateStyle::Short => Some("%a %b %-d"),
            DateStyle::Numeric => Some("%Y-%m-%d"),
            DateStyle::Off => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_config_loads_back_the_same() {
        let mut c = Config::default();
        c.clock.font = TimeFont::Segment;
        c.clock.hour24 = true;
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("[clock]") && text.contains("24_hour = true"));
        assert!(!text.contains("[host]"), "default host settings stay out");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn panel_size_follows_the_preset() {
        let mut c = Config::default();
        assert_eq!(c.panel_cells(), (44, 7), "the settings list's minimum");
        c.size = SizePreset::Large;
        assert_eq!(c.panel_cells(), (60, 19));
    }
}

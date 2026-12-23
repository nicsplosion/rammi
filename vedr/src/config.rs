//! Settings, stored as TOML in `$XDG_CONFIG_HOME/vedr/config.toml`.

use std::path::Path;

use rammi::colors::Colors;
use rammi::frame::FrameMode;
use rammi::host::HostConfig;
use rammi::hud::FrameStyle;
use rammi::panel::Panel;
use serde::{Deserialize, Serialize};

pub const APP: &str = "vedr";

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
    pub weather: WeatherConfig,
    pub colors: Colors,
    pub panel: Panel,
    #[serde(skip_serializing_if = "HostConfig::is_default")]
    pub host: HostConfig,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherConfig {
    pub source: Source,
    /// A place name or postal code, e.g. `Berlin`, `Los Angeles, CA`, `10001`.
    pub location: String,
    /// Used instead of looking up `location`, when both are set.
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub units: Units,
    pub refresh_minutes: u32,
    /// For `source = "command"`: a shell command printing the weather as JSON.
    pub command: String,
    pub icons: IconStyle,
    pub icon_fill: IconFill,
    /// Hours in the chart and the "updated" time.
    #[serde(rename = "24_hour")]
    pub hour24: bool,
}

impl Default for WeatherConfig {
    fn default() -> Self {
        WeatherConfig {
            source: Source::default(),
            location: String::new(),
            latitude: None,
            longitude: None,
            units: Units::default(),
            refresh_minutes: 20,
            command: String::new(),
            icons: IconStyle::default(),
            icon_fill: IconFill::default(),
            hour24: false,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Config, String> {
        let mut c: Config = rammi::config::load(path)?;
        c.colors.normalize();
        c.weather.refresh_minutes = c.weather.refresh_minutes.max(5);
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
    /// Current conditions.
    #[default]
    Medium,
    /// Current conditions and the next days beside them.
    Wide,
    /// Current conditions, the next days and an hourly chart below.
    Large,
}

impl SizePreset {
    pub const ALL: &[SizePreset] = &[SizePreset::Medium, SizePreset::Wide, SizePreset::Large];

    pub fn name(self) -> &'static str {
        match self {
            SizePreset::Medium => "medium",
            SizePreset::Wide => "wide",
            SizePreset::Large => "large",
        }
    }

    /// Columns inside the frame.
    pub fn cols(self) -> u16 {
        match self {
            SizePreset::Medium => 36,
            SizePreset::Wide => 70,
            SizePreset::Large => 44,
        }
    }

    pub fn rows(self) -> u16 {
        match self {
            SizePreset::Large => 19,
            _ => 7,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IconStyle {
    /// In the scheme's colors.
    #[default]
    Theme,
    /// Yellow sun, white clouds, blue rain.
    Natural,
}

/// What the icons are drawn with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IconFill {
    /// Round LED dots as a picture; braille dots where pictures don't work.
    #[default]
    Leds,
    /// Braille dots.
    Dots,
    /// Half blocks.
    Solid,
}

impl IconFill {
    pub const ALL: &[IconFill] = &[IconFill::Leds, IconFill::Dots, IconFill::Solid];

    pub fn name(self) -> &'static str {
        match self {
            IconFill::Leds => "leds",
            IconFill::Dots => "dots",
            IconFill::Solid => "solid",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Units {
    /// °F, mph.
    #[default]
    Imperial,
    /// °C, km/h.
    Metric,
}

impl Units {
    pub fn temp(self) -> &'static str {
        match self {
            Units::Imperial => "°F",
            Units::Metric => "°C",
        }
    }

    pub fn speed(self) -> &'static str {
        match self {
            Units::Imperial => "mph",
            Units::Metric => "km/h",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// open-meteo.com: free, no key.
    #[default]
    OpenMeteo,
    /// wttr.in: free, no key.
    Wttr,
    /// `weather.command`'s JSON.
    Command,
}

impl Source {
    pub const ALL: &[Source] = &[Source::OpenMeteo, Source::Wttr, Source::Command];

    pub fn name(self) -> &'static str {
        match self {
            Source::OpenMeteo => "open-meteo",
            Source::Wttr => "wttr.in",
            Source::Command => "command",
        }
    }
}

impl WeatherConfig {
    /// Where the weather is for: coordinates if set, else the location.
    pub fn place_text(&self) -> String {
        match self.latitude.zip(self.longitude) {
            Some((lat, lon)) => format!("{lat}, {lon}"),
            None => self.location.clone(),
        }
    }

    /// Sets the place from typed text: `lat, lon` as coordinates, anything else as a
    /// location to look up.
    pub fn set_place(&mut self, text: &str) {
        let text = text.trim();
        let coords = text.split_once(',').and_then(|(a, b)| {
            let (lat, lon) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
            ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then_some((lat, lon))
        });
        match coords {
            Some((lat, lon)) => {
                (self.latitude, self.longitude) = (Some(lat), Some(lon));
                self.location.clear();
            }
            None => {
                (self.latitude, self.longitude) = (None, None);
                self.location = text.to_string();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_config_loads_back_the_same() {
        let mut c = Config::default();
        c.weather.location = "Berlin".into();
        c.weather.latitude = Some(52.5);
        c.weather.hour24 = true;
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("[weather]") && text.contains("source = \"open-meteo\""));
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn panel_size_follows_the_preset() {
        let mut c = Config::default();
        assert_eq!(c.panel_cells(), (44, 7), "the settings list's minimum");
        c.size = SizePreset::Wide;
        assert_eq!(c.panel_cells(), (72, 7));
        c.size = SizePreset::Large;
        assert_eq!(c.panel_cells(), (46, 19));
    }

    #[test]
    fn typed_places_become_coordinates_or_a_location() {
        let mut w = WeatherConfig::default();
        w.set_place(" 52.52, 13.40 ");
        assert_eq!((w.latitude, w.longitude), (Some(52.52), Some(13.4)));
        assert_eq!(w.place_text(), "52.52, 13.4");
        w.set_place("Los Angeles, CA");
        assert_eq!((w.latitude, w.location.as_str()), (None, "Los Angeles, CA"));
        w.set_place("200, 5");
        assert_eq!(w.location, "200, 5", "out of range: a name");
    }
}

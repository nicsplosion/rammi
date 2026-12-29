//! Settings, stored as TOML in `$XDG_CONFIG_HOME/<app>/config.toml`.

use std::path::Path;
use std::time::Duration;

use rammi::colors::Colors;
use rammi::frame::FrameMode;
use rammi::host::HostConfig;
use rammi::hud::FrameStyle;
use rammi::panel::{Panel, Resize};
use serde::{Deserialize, Serialize};

use crate::view::SortBy;

pub const APP: &str = env!("CARGO_PKG_NAME");

/// Panel size in cells, frame included: the default, and the smallest draga allows (the
/// settings list needs the width).
const DEFAULT_CELLS: (u16, u16) = (64, 20);
const MIN_CELLS: (u16, u16) = (44, 6);

/// The refresh intervals the settings offer, seconds.
pub const INTERVALS: &[f64] = &[0.5, 1.0, 2.0, 3.0, 5.0, 10.0];
/// The shortest interval a config may ask for.
const MIN_INTERVAL: f64 = 0.25;
/// The longest: an hour.
const MAX_INTERVAL: f64 = 3600.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub sort: SortBy,
    /// Each process under its parent.
    pub tree: bool,
    /// Seconds between samples.
    pub interval: f64,
    /// CPU % of one core (up to 100 × cores, like top) rather than of the whole machine
    /// (btop's default).
    pub per_core: bool,
    /// A Nerd Font funnel for the filter in the top edge rather than `/filter`.
    pub icons: bool,
    #[serde(skip_serializing_if = "FrameMode::is_default")]
    pub frame: FrameMode,
    /// The frame's HUD details (the rows under Frame).
    #[serde(skip_serializing_if = "FrameStyle::is_default")]
    pub frame_style: FrameStyle,
    pub colors: Colors,
    pub panel: Panel,
    #[serde(skip_serializing_if = "HostConfig::is_default")]
    pub host: HostConfig,
}

impl Default for Config {
    fn default() -> Self {
        let panel = Panel::default();
        let (width, height) =
            rammi::panel::cells_px(panel.font_size, DEFAULT_CELLS.0, DEFAULT_CELLS.1);
        Config {
            sort: SortBy::default(),
            tree: false,
            interval: 2.0,
            per_core: false,
            icons: true,
            frame: FrameMode::default(),
            frame_style: FrameStyle::default(),
            colors: Colors::default(),
            panel: Panel {
                width,
                height,
                ..panel
            },
            host: HostConfig::default(),
        }
    }
}

impl Config {
    /// The app's file over rammi.toml (`rammi::config`).
    pub fn load(path: &Path) -> Result<Config, String> {
        Config::from_table(rammi::config::table(path)?)
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    #[cfg(test)]
    pub fn from_text(text: &str) -> Result<Config, toml::de::Error> {
        Config::from_table(toml::from_str(text)?)
    }

    /// A `[panel]` table without `width`/`height` gets this app's default size rather than
    /// the rammi panel's; a size that is given stays, raised to the minimum.
    pub fn from_table(table: toml::Table) -> Result<Config, toml::de::Error> {
        let mut c: Config = table.clone().try_into()?;
        c.colors.normalize();
        c.interval = if c.interval.is_finite() {
            c.interval.clamp(MIN_INTERVAL, MAX_INTERVAL)
        } else {
            MIN_INTERVAL
        };
        let panel = table.get("panel").and_then(toml::Value::as_table);
        let given = |key: &str| panel.is_some_and(|p| p.contains_key(key));
        let (dw, dh) = rammi::panel::cells_px(c.panel.font_size, DEFAULT_CELLS.0, DEFAULT_CELLS.1);
        if !given("width") {
            c.panel.width = dw;
        }
        if !given("height") {
            c.panel.height = dh;
        }
        let (w, h) = c.min_px();
        c.panel.width = c.panel.width.max(w);
        c.panel.height = c.panel.height.max(h);
        Ok(c)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        rammi::config::save(path, self)
    }

    pub fn every(&self) -> Duration {
        Duration::from_secs_f64(self.interval.max(MIN_INTERVAL))
    }

    fn min_px(&self) -> (u32, u32) {
        rammi::panel::cells_px(self.panel.font_size, MIN_CELLS.0, MIN_CELLS.1)
    }

    /// draga resizes the panel in whole cells.
    pub fn resize(&self) -> Resize {
        Resize {
            min: self.min_px(),
            step: Some(rammi::panel::cell_size(self.panel.font_size)),
        }
    }
}

/// `2 s`, `0.5 s`.
pub fn interval_label(secs: f64) -> String {
    format!("{secs} s")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_config_loads_back_the_same() {
        let c = Config {
            sort: SortBy::Mem,
            tree: true,
            interval: 5.0,
            ..Config::default()
        };
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("sort = \"mem\""), "{text}");
        let back = Config::from_text(&text).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn defaults_and_bad_intervals() {
        let c = Config::from_text("").unwrap();
        assert_eq!(c, Config::default());
        assert_eq!(c.every(), Duration::from_secs(2));
        assert_eq!(Config::from_text("interval = 0.0").unwrap().interval, 0.25);
        assert!(Config::from_text("sort = \"colour\"").is_err());
        assert_eq!(interval_label(0.5), "0.5 s");
        assert_eq!(interval_label(2.0), "2 s");
    }

    #[test]
    fn panel_without_a_size_gets_the_apps_default() {
        let c = Config::from_text("[panel]\nx = 10\n").unwrap();
        let d = Config::default();
        assert_eq!(
            (c.panel.width, c.panel.height),
            (d.panel.width, d.panel.height)
        );
        let c = Config::from_text("[panel]\nwidth = 600\nheight = 10\n").unwrap();
        assert_eq!((c.panel.width, c.panel.height), (600, c.min_px().1));
    }
}

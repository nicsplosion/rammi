//! Settings, stored as TOML in `$XDG_CONFIG_HOME/rammi/editor.toml`. The theme being edited is
//! the editor's own `[colors]`, so the draft survives a restart.

use std::path::Path;

use rammi::colors::Colors;
use rammi::frame::FrameMode;
use rammi::host::HostConfig;
use rammi::hud::FrameStyle;
use rammi::panel::{Panel, Resize};
use serde::{Deserialize, Serialize};

pub const APP: &str = env!("CARGO_PKG_NAME");

/// The editor's own file, beside rammi.toml: `$XDG_CONFIG_HOME/rammi/editor.toml`.
pub fn default_path() -> std::path::PathBuf {
    rammi::config::config_home()
        .join("rammi")
        .join("editor.toml")
}

/// Panel size in cells, frame included: the default, and the smallest draga allows (the
/// settings list needs the width).
const DEFAULT_CELLS: (u16, u16) = (100, 26);
const MIN_CELLS: (u16, u16) = (48, 14);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The name Save writes the theme under (`[themes.<name>]`).
    pub name: String,
    /// The picture last taken colors from.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub image: String,
    #[serde(skip_serializing_if = "FrameMode::is_default")]
    pub frame: FrameMode,
    #[serde(skip_serializing_if = "FrameStyle::is_default")]
    pub frame_style: FrameStyle,
    pub colors: Colors,
    /// How solid the editor's own window is (`--window`), 0-1: under 1 the desktop, and a
    /// widget behind it, show through.
    pub window_opacity: f32,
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
            name: "mine".into(),
            window_opacity: 0.85,
            image: String::new(),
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

    /// A `[panel]` table without `width`/`height` gets this app's default size; a size that
    /// is given stays, raised to the minimum.
    pub fn from_table(table: toml::Table) -> Result<Config, toml::de::Error> {
        let mut c: Config = table.clone().try_into()?;
        c.colors.normalize();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_without_a_panel_size_gets_the_editors_own() {
        let c = Config::from_table(toml::from_str("name = \"dusk\"\n").unwrap()).unwrap();
        assert_eq!(c.name, "dusk");
        let (w, h) = rammi::panel::cells_px(c.panel.font_size, DEFAULT_CELLS.0, DEFAULT_CELLS.1);
        assert_eq!((c.panel.width, c.panel.height), (w, h));
    }
}

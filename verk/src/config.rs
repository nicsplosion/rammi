//! Settings, stored as TOML in `$XDG_CONFIG_HOME/verk/config.toml`.

use std::path::{Path, PathBuf};

use rammi::colors::Colors;
use rammi::frame::FrameMode;
use rammi::host::HostConfig;
use rammi::hud::FrameStyle;
use rammi::panel::{Panel, Resize};
use serde::{Deserialize, Serialize};

use crate::todo::{self, SortBy};

pub const APP: &str = "verk";

/// Panel size in cells, frame included: the default, and the smallest draga allows (the
/// settings list needs the width).
const DEFAULT_CELLS: (u16, u16) = (44, 14);
const MIN_CELLS: (u16, u16) = (44, 6);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The todo.txt file; `~/` is expanded.
    pub file: String,
    pub show_done: bool,
    /// Tasks whose `t:` start date hasn't come yet.
    pub show_later: bool,
    /// At most this many tasks; 0 for all that fit.
    pub max_items: usize,
    pub sort: SortBy,
    /// Only tasks matching all of these terms: `+project`, `@context`, `-exclude`, words.
    pub filter: String,
    /// Line numbers in front of tasks, for `verk done N`.
    pub numbers: bool,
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
            file: "~/todo.txt".into(),
            show_done: false,
            show_later: false,
            max_items: 0,
            sort: SortBy::default(),
            filter: String::new(),
            numbers: false,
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
    /// verk's file over rammi.toml (`rammi::config`).
    pub fn load(path: &Path) -> Result<Config, String> {
        Config::from_table(rammi::config::table(path)?)
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// A `[panel]` table without `width`/`height` (only `[[panel.place]]` entries, say)
    /// gets the rammi panel's own default size from serde; verk's default size goes in
    /// instead. A size that is given is the user's (draga resizes freely), so it stays,
    /// raised to the minimum.
    #[cfg(test)]
    pub fn from_text(text: &str) -> Result<Config, toml::de::Error> {
        Config::from_table(toml::from_str(text)?)
    }

    pub fn from_table(table: toml::Table) -> Result<Config, toml::de::Error> {
        let mut c: Config = table.clone().try_into()?;
        c.colors.normalize();
        let panel = table.get("panel").and_then(toml::Value::as_table);
        let given = |key: &str| panel.is_some_and(|p| p.contains_key(key));
        let (dw, dh) = c.default_px();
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

    fn default_px(&self) -> (u32, u32) {
        rammi::panel::cells_px(self.panel.font_size, DEFAULT_CELLS.0, DEFAULT_CELLS.1)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        rammi::config::save(path, self)
    }

    /// Which tasks the list shows besides today's open ones.
    pub fn show(&self) -> todo::Show {
        todo::Show {
            done: self.show_done,
            later: self.show_later,
        }
    }

    pub fn path(&self) -> PathBuf {
        expand(&self.file)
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

pub fn expand(p: &str) -> PathBuf {
    let p = p.trim();
    match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ if p == "~" => std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default(),
        _ => PathBuf::from(p),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_config_loads_back_the_same() {
        let c = Config {
            show_done: true,
            sort: SortBy::Due,
            filter: "+rammi".into(),
            ..Config::default()
        };
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("sort = \"due\""), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn panel_without_a_size_gets_verks_default_not_rammis() {
        let only_places = "[panel]\n\n[[panel.place]]\nscreen = \"7680x2160\"\nx = 10\ny = 20\n";
        let c = Config::from_text(only_places).unwrap();
        let d = Config::default();
        assert_eq!(
            (c.panel.width, c.panel.height),
            (d.panel.width, d.panel.height)
        );
        assert_eq!(c.panel.places.len(), 1);
        // A size that's given stays (raised to the minimum).
        let c = Config::from_text("[panel]\nwidth = 600\nheight = 10\n").unwrap();
        assert_eq!((c.panel.width, c.panel.height), (600, c.min_px().1));
        // No file content at all: the default.
        let c = Config::from_text("").unwrap();
        assert_eq!(
            (c.panel.width, c.panel.height),
            (d.panel.width, d.panel.height)
        );
    }

    #[test]
    fn starter_config_still_reads() {
        let c: Config = toml::from_str("file = \"~/notes/todo.txt\"\nmax_items = 12\n").unwrap();
        assert_eq!(c.max_items, 12);
        assert!(c.path().ends_with("notes/todo.txt"));
        assert_eq!(c.sort, SortBy::Priority);
    }
}

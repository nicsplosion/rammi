//! Settings, stored as TOML in `$XDG_CONFIG_HOME/blad/config.toml`.

use std::path::{Path, PathBuf};

use rammi::colors::Colors;
use rammi::frame::FrameMode;
use rammi::host::HostConfig;
use rammi::hud::FrameStyle;
use rammi::panel::{Panel, Resize};
use serde::{Deserialize, Serialize};

pub const APP: &str = "blad";

/// Panel size in cells, frame included: the default, and the smallest draga allows (the
/// settings list needs the width).
const DEFAULT_CELLS: (u16, u16) = (48, 18);
const MIN_CELLS: (u16, u16) = (44, 6);

/// How much of the Markdown is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Markdown {
    /// Styled, with the marks (`#`, `**`, `- [ ]`) hidden except on the line being edited.
    #[default]
    Live,
    /// Styled, every mark shown.
    Marks,
    /// The text as it is in the file.
    Plain,
}

impl Markdown {
    const ALL: [Markdown; 3] = [Markdown::Live, Markdown::Marks, Markdown::Plain];

    pub fn label(self) -> &'static str {
        match self {
            Markdown::Live => "live",
            Markdown::Marks => "with marks",
            Markdown::Plain => "off",
        }
    }

    pub fn step(self, dir: i8) -> Markdown {
        rammi::colors::cycle(&Markdown::ALL, self, dir)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The folder of notes: each `.md` file in it is a tab. `~/` is expanded.
    pub folder: String,
    pub markdown: Markdown,
    /// The open note's word count in the bottom edge.
    pub words: bool,
    /// A `?` in the top edge that shows a sheet of Markdown hints while the pointer is on it.
    pub hints: bool,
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
            folder: "~/.local/share/blad".into(),
            markdown: Markdown::default(),
            words: true,
            hints: false,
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
    /// blad's file over rammi.toml (`rammi::config`).
    pub fn load(path: &Path) -> Result<Config, String> {
        Config::from_table(rammi::config::table(path)?)
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    #[cfg(test)]
    pub fn from_text(text: &str) -> Result<Config, toml::de::Error> {
        Config::from_table(toml::from_str(text)?)
    }

    /// A `[panel]` table without `width`/`height` gets the rammi panel's own default size
    /// from serde; blad's default size goes in instead. A size that is given is the user's
    /// (draga resizes freely), so it stays, raised to the minimum.
    pub fn from_table(table: toml::Table) -> Result<Config, toml::de::Error> {
        let mut c: Config = table.clone().try_into()?;
        c.colors.normalize();
        let panel = table.get("panel").and_then(toml::Value::as_table);
        let given = |key: &str| panel.is_some_and(|p| p.contains_key(key));
        let (dw, dh) = c.cells_px(DEFAULT_CELLS);
        if !given("width") {
            c.panel.width = dw;
        }
        if !given("height") {
            c.panel.height = dh;
        }
        let (w, h) = c.cells_px(MIN_CELLS);
        c.panel.width = c.panel.width.max(w);
        c.panel.height = c.panel.height.max(h);
        Ok(c)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        rammi::config::save(path, self)
    }

    pub fn folder(&self) -> PathBuf {
        expand(&self.folder)
    }

    fn cells_px(&self, (cols, rows): (u16, u16)) -> (u32, u32) {
        rammi::panel::cells_px(self.panel.font_size, cols, rows)
    }

    /// draga resizes the panel in whole cells.
    pub fn resize(&self) -> Resize {
        Resize {
            min: self.cells_px(MIN_CELLS),
            step: Some(rammi::panel::cell_size(self.panel.font_size)),
        }
    }
}

pub fn expand(p: &str) -> PathBuf {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    match p.strip_prefix("~/") {
        Some(rest) => home().map_or_else(|| PathBuf::from(p), |h| h.join(rest)),
        None if p == "~" => home().unwrap_or_else(|| PathBuf::from(p)),
        None => PathBuf::from(p),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_config_loads_back_the_same() {
        let c = Config {
            folder: "~/notes".into(),
            markdown: Markdown::Marks,
            words: false,
            ..Config::default()
        };
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("markdown = \"marks\""), "{text}");
        assert!(!text.contains("[host]"), "default host settings stay out");
        assert_eq!(Config::from_text(&text).unwrap(), c);
    }

    #[test]
    fn a_panel_table_without_a_size_gets_the_default_one() {
        let c = Config::from_text("[panel]\nfont_size = 10.0\n").unwrap();
        assert_eq!(
            (c.panel.width, c.panel.height),
            rammi::panel::cells_px(10.0, DEFAULT_CELLS.0, DEFAULT_CELLS.1)
        );
        let c = Config::from_text("[panel]\nwidth = 10\nheight = 900\n").unwrap();
        assert_eq!(c.panel.height, 900);
        assert_eq!(
            c.panel.width,
            c.cells_px(MIN_CELLS).0,
            "raised to the minimum"
        );
    }

    #[test]
    fn markdown_cycles_through_its_choices() {
        assert_eq!(Markdown::Live.step(1), Markdown::Marks);
        assert_eq!(Markdown::Live.step(-1), Markdown::Plain);
        assert_eq!(Markdown::Plain.step(1), Markdown::Live);
    }
}

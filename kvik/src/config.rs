//! Settings, stored as TOML in `$XDG_CONFIG_HOME/kvik/config.toml`.

use std::path::{Path, PathBuf};

use rammi::colors::Colors;
use rammi::frame::FrameMode;
use rammi::host::HostConfig;
use rammi::hud::FrameStyle;
use rammi::look::{self, Look, Palette};
use rammi::panel::Panel;
use serde::{Deserialize, Serialize};

use crate::grid::Scale;
use crate::save::{Background, SaveWidth};

pub const APP: &str = "kvik";

/// The smallest panel draga may make, logical px.
pub const MIN_SIZE: (u32, u32) = (160, 120);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// A picture, or a folder of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    /// `look`, `palette`, `dots` (Resolution), `dot_size` and `pixel`.
    #[serde(flatten)]
    pub draw: look::Settings,
    pub scale: Scale,
    /// ◀ ▶ either side of "3/12" in the bottom edge.
    pub arrows: bool,
    /// A click on the picture's left or right half (or the wheel) steps through the folder.
    /// Off (the default), the picture ignores the mouse and only the arrows and `≡` take
    /// clicks.
    pub picture_clicks: bool,
    pub save_width: SaveWidth,
    pub background: Background,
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
        Config {
            file: None,
            draw: look::Settings {
                palette: Palette::Original,
                ..look::Settings::default()
            },
            scale: Scale::default(),
            arrows: true,
            picture_clicks: false,
            save_width: SaveWidth::default(),
            background: Background::default(),
            frame: FrameMode::default(),
            frame_style: FrameStyle::default(),
            colors: Colors::default(),
            panel: Panel {
                width: 480,
                height: 320,
                corner_radius: 9.0,
                ..Panel::default()
            },
            host: HostConfig::default(),
        }
    }
}

impl Config {
    /// kvik's file over rammi.toml (`rammi::config`).
    pub fn load(path: &Path) -> Result<Config, String> {
        Config::from_table(rammi::config::table(path)?)
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// kvik's own defaults go in where the files didn't say (`rammi::config::with_defaults`):
    /// rammi.toml's `[panel]` keeps kvik's panel size, the flattened look its palette.
    pub fn from_table(table: toml::Table) -> Result<Config, toml::de::Error> {
        let mut c: Config = rammi::config::with_defaults::<Config>(table).try_into()?;
        c.panel.width = c.panel.width.max(MIN_SIZE.0);
        c.panel.height = c.panel.height.max(MIN_SIZE.1);
        c.colors.normalize();
        // kvik only draws pictures: a text look (from another app's file) becomes the
        // picture look it stands in for.
        c.draw.look = match c.draw.look {
            Look::Dots => Look::Leds,
            Look::Blocks => Look::Pixels,
            l => l,
        };
        c.file = c.file.map(|f| expand(&f));
        Ok(c)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        rammi::config::save(path, self)
    }
}

/// `~/…` from the home folder, and relative paths made absolute (so the panel's copy and
/// the next run find them).
pub fn expand(p: &Path) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let p = match (p.strip_prefix("~"), home) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => p.to_path_buf(),
    };
    if p.is_absolute() {
        return p;
    }
    std::env::current_dir().map(|d| d.join(&p)).unwrap_or(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_leds_in_the_pictures_own_colors() {
        let c = Config::default();
        assert_eq!(c.draw.look, Look::Leds);
        assert_eq!(c.draw.palette, Palette::Original);
        assert_eq!(c.scale, Scale::Fit);
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("palette = \"original\""), "{text}");
        assert!(!text.contains("file ="), "no file until one is picked");
    }

    #[test]
    fn saved_config_loads_back_the_same() {
        let c = Config {
            file: Some("/pictures/los-angeles.jpg".into()),
            draw: look::Settings {
                look: Look::Pixels,
                palette: Palette::Amber,
                pixel: 3,
                ..look::Settings::default()
            },
            scale: Scale::Fill,
            save_width: SaveWidth::Uhd,
            background: Background::Transparent,
            ..Config::default()
        };
        let text = toml::to_string(&c).unwrap();
        assert!(text.contains("save_width = \"3840\""), "{text}");
        assert!(text.contains("scale = \"fill\""), "{text}");
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), c);
    }

    #[test]
    fn kviks_defaults_win_over_the_ones_serde_fills_in() {
        let t = |text: &str| Config::from_table(toml::from_str(text).unwrap()).unwrap();
        // rammi.toml's [panel] (font, tint) makes a [panel] table without a size.
        let c = t("[panel]\ntint = 0.5\n");
        assert_eq!((c.panel.width, c.panel.height), (480, 320));
        assert_eq!(c.panel.corner_radius, 9.0);
        assert_eq!(c.panel.tint, 0.5);
        assert_eq!(c.draw.palette, Palette::Original);
        let c = t("palette = \"amber\"\n[panel]\nwidth = 900\nheight = 50\n");
        assert_eq!(c.draw.palette, Palette::Amber);
        assert_eq!((c.panel.width, c.panel.height), (900, MIN_SIZE.1));
        assert_eq!(t(""), Config::default());
    }

    #[test]
    fn text_looks_become_picture_looks_and_paths_absolute() {
        let dir = crate::source::tests::scratch("config");
        let path = dir.join("config.toml");
        std::fs::write(&path, "look = \"blocks\"\nfile = \"~/Pictures/a.png\"\n").unwrap();
        let c = Config::load(&path).unwrap();
        assert_eq!(c.draw.look, Look::Pixels);
        assert!(c.file.unwrap().is_absolute());
        assert!(expand(Path::new("rel.png")).is_absolute());
    }
}

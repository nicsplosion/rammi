//! Settings, stored as TOML in `$XDG_CONFIG_HOME/fregn/config.toml`.

use std::path::Path;

use rammi::colors::Colors;
use rammi::frame::FrameMode;
use rammi::host::HostConfig;
use rammi::hud::FrameStyle;
use rammi::panel::Panel;
use rammi::thumb::Style;
use serde::{Deserialize, Serialize};

use crate::presets;

pub const APP: &str = "fregn";

/// Narrowest panel: the settings list needs this much.
const MIN_COLS: u16 = 44;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub size: SizePreset,
    /// Whether the box is drawn.
    #[serde(skip_serializing_if = "FrameMode::is_default")]
    pub frame: FrameMode,
    /// The frame's HUD details (the rows under Frame).
    #[serde(skip_serializing_if = "FrameStyle::is_default")]
    pub frame_style: FrameStyle,
    pub feeds: Feeds,
    pub display: Display,
    pub colors: Colors,
    pub panel: Panel,
    #[serde(skip_serializing_if = "HostConfig::is_default")]
    pub host: HostConfig,
}

/// The oldest headlines a config may ask for: ten years.
const MAX_AGE_HOURS: u32 = 24 * 366 * 10;

impl Config {
    pub fn load(path: &Path) -> Result<Config, String> {
        let mut c: Config = rammi::config::load(path)?;
        c.colors.normalize();
        c.feeds.refresh_minutes = c.feeds.refresh_minutes.max(5);
        c.feeds.max_age_hours = c.feeds.max_age_hours.min(MAX_AGE_HOURS);
        c.display.rotate_seconds = c.display.rotate_seconds.max(2);
        c.display.scroll_speed = c.display.scroll_speed.clamp(1, 40);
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

/// Fixed panel sizes, so the box never changes width with its text. In a terminal the
/// pane sets the size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SizePreset {
    /// A side box: the source line and three lines of headline.
    #[default]
    Medium,
    /// One long line, for the ticker.
    Wide,
    /// Taller side box, for long headlines.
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
            SizePreset::Medium | SizePreset::Large => 46,
            SizePreset::Wide => 90,
        }
    }

    pub fn rows(self) -> u16 {
        match self {
            SizePreset::Medium => 6,
            SizePreset::Wide => 4,
            SizePreset::Large => 9,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feeds {
    pub presets: Vec<String>,
    pub custom: Vec<CustomFeed>,
    /// Feed names from the presets to skip.
    pub muted: Vec<String>,
    pub refresh_minutes: u32,
    pub max_age_hours: u32,
    pub dedupe: bool,
}

impl Default for Feeds {
    fn default() -> Self {
        Self {
            presets: vec!["linux".into(), "hacker".into()],
            custom: Vec::new(),
            muted: Vec::new(),
            refresh_minutes: 30,
            max_age_hours: 48,
            dedupe: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomFeed {
    pub name: String,
    pub url: String,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Rotate => "rotate",
            Mode::Scroll => "scroll",
        }
    }
}

impl Order {
    pub fn name(self) -> &'static str {
        match self {
            Order::Newest => "newest",
            Order::Interleave => "interleave",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Rotate,
    Scroll,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    Newest,
    Interleave,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    pub mode: Mode,
    pub rotate_seconds: u32,
    /// Cells per second.
    pub scroll_speed: u32,
    pub show_source: bool,
    pub show_age: bool,
    pub order: Order,
    /// The headline's picture beside it, where the feed has one: off, blocks, dots or photo.
    pub picture: Style,
}

impl Default for Display {
    fn default() -> Self {
        Self {
            mode: Mode::Rotate,
            rotate_seconds: 12,
            scroll_speed: 6,
            show_source: true,
            show_age: true,
            order: Order::Newest,
            picture: Style::default(),
        }
    }
}

impl Feeds {
    /// Enabled preset feeds (minus muted ones), then custom feeds; unknown preset ids are skipped.
    pub fn resolved(&self) -> Vec<CustomFeed> {
        let mut out: Vec<CustomFeed> = self
            .presets
            .iter()
            .filter_map(|id| presets::find(id))
            .flat_map(|p| p.feeds.iter())
            .filter(|f| !self.muted.iter().any(|m| m == f.name))
            .map(|f| CustomFeed {
                name: f.name.into(),
                url: f.url.into(),
            })
            .collect();
        for c in &self.custom {
            if !out.iter().any(|o| o.url == c.url) {
                out.push(c.clone());
            }
        }
        out
    }

    /// The custom feeds as one line of text: `Name url; Name url`.
    pub fn custom_text(&self) -> String {
        let parts: Vec<String> = self
            .custom
            .iter()
            .map(|c| format!("{} {}", c.name, c.url))
            .collect();
        parts.join("; ")
    }

    /// Reads `custom_text`'s form back; an entry without a name is named by its host, and
    /// entries without an http(s) URL are dropped.
    pub fn set_custom_text(&mut self, text: &str) {
        self.custom = text.split(';').filter_map(parse_custom).collect();
    }

    pub fn toggle_preset(&mut self, id: &str) {
        match self.presets.iter().position(|p| p == id) {
            Some(i) => {
                self.presets.remove(i);
            }
            None => self.presets.push(id.to_string()),
        }
    }
}

fn parse_custom(entry: &str) -> Option<CustomFeed> {
    let entry = entry.trim();
    let (name, url) = match entry.rsplit_once(char::is_whitespace) {
        Some((n, u)) => (n.trim().to_string(), u),
        None => (String::new(), entry),
    };
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split('/').next().filter(|h| !h.is_empty())?;
    let name = if name.is_empty() {
        host.trim_start_matches("www.").to_string()
    } else {
        name
    };
    Some(CustomFeed {
        name,
        url: url.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_gives_defaults() {
        let c: Config = toml::from_str("").unwrap();
        assert_eq!(c.feeds.presets, ["linux", "hacker"]);
        assert_eq!(c.display.mode, Mode::Rotate);
    }

    #[test]
    fn resolve_mutes_and_adds_custom() {
        let c: Config = toml::from_str(
            r#"
            [feeds]
            presets = ["hacker", "nope"]
            muted = ["Lobsters"]
            custom = [{ name = "Mine", url = "https://example.com/feed.xml" }]
            [display]
            mode = "scroll"
            "#,
        )
        .unwrap();
        let names: Vec<_> = c.feeds.resolved().into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["HN", "Mine"]);
        assert_eq!(c.display.mode, Mode::Scroll);
    }

    #[test]
    fn custom_feeds_round_trip_as_text() {
        let mut f = Feeds::default();
        f.set_custom_text(
            " My blog https://example.com/feed.xml ; https://www.other.org/rss;nope; ftp://x/y",
        );
        assert_eq!(
            f.custom,
            [
                CustomFeed {
                    name: "My blog".into(),
                    url: "https://example.com/feed.xml".into()
                },
                CustomFeed {
                    name: "other.org".into(),
                    url: "https://www.other.org/rss".into()
                },
            ]
        );
        assert_eq!(
            f.custom_text(),
            "My blog https://example.com/feed.xml; other.org https://www.other.org/rss"
        );
        let back = f.custom_text();
        f.set_custom_text(&back);
        assert_eq!(f.custom.len(), 2);
    }

    #[test]
    fn presets_toggle() {
        let mut f = Feeds::default();
        f.toggle_preset("linux");
        assert_eq!(f.presets, ["hacker"]);
        f.toggle_preset("cg");
        assert_eq!(f.presets, ["hacker", "cg"]);
    }

    #[test]
    fn saved_config_loads_back_the_same() {
        let mut c = Config::default();
        c.display.mode = Mode::Scroll;
        c.feeds.custom.push(CustomFeed {
            name: "x".into(),
            url: "https://x/f".into(),
        });
        let text = toml::to_string_pretty(&c).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn panel_size_follows_the_preset() {
        let mut c = Config::default();
        assert_eq!(c.panel_cells(), (48, 6));
        c.size = SizePreset::Wide;
        assert_eq!(c.panel_cells(), (92, 4));
    }
}

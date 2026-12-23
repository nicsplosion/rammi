//! Settings, stored as TOML in `$XDG_CONFIG_HOME/timr/config.toml`.

use std::path::Path;

use rammi::colors::Colors;
use rammi::frame::FrameMode;
use rammi::host::HostConfig;
use rammi::hud::FrameStyle;
use rammi::panel::Panel;
use serde::{Deserialize, Serialize};

use crate::timer::Plan;

pub const APP: &str = "timr";

/// The panel in cells, frame included: the settings list needs the width, and the height
/// fits block digits five rows tall over the bar and the buttons.
pub const PANEL_CELLS: (u16, u16) = (44, 9);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Whether the box is drawn.
    #[serde(skip_serializing_if = "FrameMode::is_default")]
    pub frame: FrameMode,
    /// The frame's HUD details (the rows under Frame).
    #[serde(skip_serializing_if = "FrameStyle::is_default")]
    pub frame_style: FrameStyle,
    /// The next phase starts by itself when one ends; off: it waits for a start.
    pub auto_start: bool,
    /// A desktop notification (`notify-send`) when a phase ends.
    pub notify: bool,
    pub plan: Plan,
    pub colors: Colors,
    pub panel: Panel,
    #[serde(skip_serializing_if = "HostConfig::is_default")]
    pub host: HostConfig,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            frame: FrameMode::default(),
            frame_style: FrameStyle::default(),
            auto_start: true,
            notify: true,
            plan: Plan::default(),
            colors: Colors::default(),
            panel: Panel::default(),
            host: HostConfig::default(),
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Config, String> {
        let mut c: Config = rammi::config::load(path)?;
        c.colors.normalize();
        c.plan.clamp();
        (c.panel.width, c.panel.height) = c.panel_px();
        Ok(c)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        rammi::config::save(path, self)
    }

    /// Panel size in logical px: the cells, rounded up so kitty fits them all.
    pub fn panel_px(&self) -> (u32, u32) {
        let (cols, rows) = PANEL_CELLS;
        rammi::panel::cells_px(self.panel.font_size, cols, rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_config_loads_back_the_same() {
        let mut c = Config::default();
        c.plan.focus_minutes = 50;
        c.auto_start = false;
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("[plan]") && text.contains("focus_minutes = 50"));
        assert!(text.contains("auto_start = false"));
        assert!(!text.contains("[host]"), "default host settings stay out");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn a_plan_only_file_still_loads() {
        let c: Config = toml::from_str("[plan]\nfocus_minutes = 40\n").unwrap();
        assert_eq!(c.plan.focus_minutes, 40);
        assert_eq!(c.plan.short_break_minutes, 5);
        assert!(c.auto_start && c.notify);
    }
}

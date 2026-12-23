//! The info box: a fastfetch-style summary, one row per fact (kernel, uptime, shell,
//! memory, packages, user, host, distro) with an icon, a label and the value at the right;
//! `live` adds one-line readings (cpu, gpu, net, battery) so one quiet box can stand in for
//! the graph boxes.

pub mod facts;
pub mod status;
pub mod widget;

use serde::{Deserialize, Serialize};

use crate::config::{Config, Part, SizePreset};

pub type InfoConfig = Config<InfoPart>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InfoPart {
    pub info: InfoSettings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InfoSettings {
    /// Add the live readings under the facts (beside them when wide).
    pub live: bool,
    /// Nerd Font icons before the labels.
    pub icons: bool,
    /// Lines left out, e.g. `["host", "user"]`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hide: Vec<Line>,
}

/// A line of the box: a fact, or one of `live`'s readings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Line {
    Kernel,
    Uptime,
    Shell,
    Mem,
    Pkgs,
    User,
    Host,
    Distro,
    Cpu,
    Gpu,
    Net,
    Battery,
}

impl Line {
    pub const FACTS: &[Line] = &[
        Line::Kernel,
        Line::Uptime,
        Line::Shell,
        Line::Mem,
        Line::Pkgs,
        Line::User,
        Line::Host,
        Line::Distro,
    ];
    pub const LIVE: &[Line] = &[Line::Cpu, Line::Gpu, Line::Net, Line::Battery];

    /// Its label in the box.
    pub fn name(self) -> &'static str {
        match self {
            Line::Kernel => "kernel",
            Line::Uptime => "uptime",
            Line::Shell => "shell",
            Line::Mem => "mem",
            Line::Pkgs => "pkgs",
            Line::User => "user",
            Line::Host => "host",
            Line::Distro => "distro",
            Line::Cpu => "cpu",
            Line::Gpu => "gpu",
            Line::Net => "net",
            Line::Battery => "battery",
        }
    }
}

impl Line {
    /// Its row in the settings.
    pub fn title(self) -> &'static str {
        match self {
            Line::Kernel => "Kernel",
            Line::Uptime => "Uptime",
            Line::Shell => "Shell",
            Line::Mem => "Memory",
            Line::Pkgs => "Packages",
            Line::User => "User",
            Line::Host => "Host",
            Line::Distro => "Distro",
            Line::Cpu => "CPU",
            Line::Gpu => "GPU",
            Line::Net => "Network",
            Line::Battery => "Battery",
        }
    }
}

impl InfoSettings {
    pub fn shows(&self, line: Line) -> bool {
        !self.hide.contains(&line) && (self.live || !Line::LIVE.contains(&line))
    }

    pub fn toggle(&mut self, line: Line) {
        match self.hide.iter().position(|l| *l == line) {
            Some(i) => {
                self.hide.remove(i);
            }
            None => self.hide.push(line),
        }
    }

    /// How many of `lines` show.
    fn count(&self, lines: &[Line]) -> u16 {
        lines.iter().filter(|l| self.shows(**l)).count() as u16
    }
}

impl Default for InfoSettings {
    fn default() -> Self {
        InfoSettings {
            live: false,
            icons: true,
            hide: Vec::new(),
        }
    }
}

impl Part for InfoPart {
    /// medium, large, wide; heights come from the rows (`cells`).
    const SIZES: [(u16, u16); 3] = [(44, 0), (56, 0), (88, 0)];

    /// A row per line shown (one at least), plus the frame. Wide puts the readings in a
    /// second column, so it's only as tall as the longer one.
    fn cells(&self, size: SizePreset, (cols, _): (u16, u16)) -> (u16, u16) {
        let facts = self.info.count(Line::FACTS);
        let live = self.info.count(Line::LIVE);
        let rows = match size {
            SizePreset::Wide | SizePreset::Custom => facts.max(live),
            _ => facts + live,
        };
        (cols, rows.max(1) + 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_table_round_trips_and_sizes_follow_live() {
        let mut c = InfoConfig::default();
        assert_eq!(c.panel_cells(), (44, 10));
        c.part.info.live = true;
        assert_eq!(c.panel_cells(), (44, 14));
        c.size = SizePreset::Wide;
        assert_eq!(c.panel_cells(), (88, 10), "readings beside the facts");
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(
            text.contains("[info]") && text.contains("live = true"),
            "{text}"
        );
        assert_eq!(toml::from_str::<InfoConfig>(&text).unwrap(), c);
        assert!(!text.contains("hide"), "nothing hidden, nothing written");
        c.part.info.toggle(Line::Host);
        c.part.info.toggle(Line::Gpu);
        c.size = SizePreset::Medium;
        assert_eq!(c.panel_cells(), (44, 12), "two lines fewer");
        let text = toml::to_string_pretty(&c).unwrap();
        assert_eq!(toml::from_str::<InfoConfig>(&text).unwrap(), c, "{text}");
        c.part.info.toggle(Line::Host);
        assert_eq!(c.part.info.hide, [Line::Gpu]);
        c.part.info.hide = [Line::FACTS, Line::LIVE].concat();
        assert_eq!(c.panel_cells(), (44, 3), "never less than a row");
        let c: InfoConfig = toml::from_str("[info]\nicons = false\n").unwrap();
        assert_eq!((c.part.info.live, c.part.info.icons), (false, false));
    }
}

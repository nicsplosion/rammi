//! The cpu box: the load as btop's up/down graph (or a tile per core, or one plain graph),
//! the package temperature, per-core bars while a core is pinned, the top process while the
//! CPU is busy, and optionally the model, clock and uptime.

pub mod cores;
pub mod info;
pub mod stat;
pub mod status;
pub mod temp;
pub mod widget;

use serde::{Deserialize, Serialize};

use crate::config::{Config, Part};
pub use stat::Field;

pub type CpuConfig = Config<CpuPart>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CpuPart {
    pub cpu: CpuSettings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CpuSettings {
    pub view: View,
    /// The mirror view's halves: what grows up from the centre line, and what down.
    pub upper: Field,
    pub lower: Field,
    pub per_core: PerCore,
    /// A core at or above this % counts as pinned.
    pub pinned: u8,
    /// Name the top process while the total is at or above this %; 0 never does.
    pub spike: u8,
    pub temperature: bool,
    pub info: Info,
    /// The 3d view's shape and look (`[cpu.view3d]`).
    pub view3d: crate::view3d::Settings,
}

impl Default for CpuSettings {
    fn default() -> Self {
        CpuSettings {
            view: View::default(),
            upper: Field::Total,
            lower: Field::Total,
            per_core: PerCore::default(),
            pinned: 90,
            spike: 60,
            temperature: true,
            info: Info::default(),
            view3d: crate::view3d::Settings::default(),
        }
    }
}

/// The info text in the bottom edge: the model at the left, clock and uptime at the right
/// (where the top process goes while the CPU is busy).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    pub model: bool,
    pub clock: bool,
    pub uptime: bool,
}

/// How the box shows the load. Each view draws the inside of the frame; the edges (title,
/// total, temperature, top process, info) are the same in all of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    /// btop's cpu graph: `upper` grows up from a centre line, `lower` down from it.
    #[default]
    Mirror,
    /// A small graph per core.
    Grid,
    /// One graph of the total, `graph` (filled or line) from the shared config.
    Graph,
    /// A 3D shape of the cores' loads (`view3d`): a plane, bars, receding history and more.
    #[serde(rename = "3d")]
    Shape3d,
}

impl View {
    pub const ALL: &[View] = &[View::Mirror, View::Grid, View::Graph, View::Shape3d];

    pub fn name(self) -> &'static str {
        match self {
            View::Mirror => "mirror",
            View::Grid => "grid",
            View::Graph => "graph",
            View::Shape3d => "3d",
        }
    }
}

impl Part for CpuPart {
    /// medium, large, wide.
    const SIZES: [(u16, u16); 3] = [(46, 8), (60, 18), (80, 12)];

    fn normalize(&mut self) {
        let c = &mut self.cpu;
        c.pinned = c.pinned.clamp(10, 100);
        c.spike = c.spike.min(100);
    }
}

/// When the per-core strip shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PerCore {
    /// While a core is pinned, and a few seconds after.
    #[default]
    Auto,
    Always,
    Never,
}

impl PerCore {
    pub const ALL: &[PerCore] = &[PerCore::Auto, PerCore::Always, PerCore::Never];

    pub fn name(self) -> &'static str {
        match self {
            PerCore::Auto => "when pinned",
            PerCore::Always => "always",
            PerCore::Never => "never",
        }
    }
}

pub const SPIKES: &[u8] = &[0, 40, 50, 60, 70, 80, 90];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_table_round_trips() {
        let mut c = CpuConfig::default();
        c.part.cpu.per_core = PerCore::Never;
        c.part.cpu.spike = 0;
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(
            text.contains("[cpu]") && text.contains("per_core = \"never\""),
            "{text}"
        );
        let back: CpuConfig = toml::from_str(&text).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn old_configs_get_the_new_defaults() {
        let c: CpuConfig = toml::from_str("[cpu]\nper_core = \"never\"\nspike = 50\n").unwrap();
        let cpu = &c.part.cpu;
        assert_eq!(
            (cpu.view, cpu.upper, cpu.lower),
            (View::Mirror, Field::Total, Field::Total)
        );
        assert_eq!(
            (cpu.per_core, cpu.spike, cpu.info),
            (PerCore::Never, 50, Info::default())
        );
        let c: CpuConfig = toml::from_str(
            "[cpu]\nview = \"grid\"\nlower = \"iowait\"\n[cpu.info]\nclock = true\n",
        )
        .unwrap();
        let cpu = &c.part.cpu;
        assert_eq!(
            (cpu.view, cpu.lower, cpu.info.clock, cpu.info.model),
            (View::Grid, Field::Iowait, true, false)
        );
    }

    #[test]
    fn medium_is_the_shared_graph_height() {
        assert_eq!(CpuConfig::default().panel_cells(), (46, 8));
    }
}

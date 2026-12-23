//! The gpu box: how busy the GPU is (the busiest engine, from the DRM clients' fdinfo as
//! nvtop and intel_gpu_top read it) growing up from a centre line and its clock (or power)
//! down from it; `14% 2.1 GHz` in the top edge; the busiest client while it's busy.

pub mod card;
pub mod fdinfo;
pub mod load;
pub mod status;
pub mod widget;

use serde::{Deserialize, Serialize};

use crate::config::{Config, Part};

pub type GpuConfig = Config<GpuPart>;

/// Each sample reads every GPU client's fdinfo, which the kernel makes by walking the
/// client's buffers (~0.1 ms each, ~50 clients on a desktop), so the gpu box samples once
/// a second unless set otherwise (a hand-written file without `interval_ms` gets the
/// shared 500 ms).
pub fn defaults() -> GpuConfig {
    let mut c = GpuConfig::with_place(40, 800);
    c.interval_ms = 1000;
    c
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GpuPart {
    pub gpu: GpuSettings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GpuSettings {
    pub view: View,
    /// The mirror view's lower half.
    pub lower: Lower,
    /// Name the busiest client while busy is at or above this %; 0 never does.
    pub spike: u8,
    /// Temperature and power in the top edge, when the card has them.
    pub sensors: bool,
    pub info: Info,
}

impl Default for GpuSettings {
    fn default() -> Self {
        GpuSettings {
            view: View::default(),
            lower: Lower::default(),
            spike: 50,
            sensors: true,
            info: Info::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    /// The card's name from pci.ids (`Arc B390`) at the left of the bottom edge.
    pub model: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    /// One graph of busy filling the box, `graph` (filled or line) from the shared config;
    /// the clock stays in the top edge.
    #[default]
    Graph,
    /// Busy grows up from a centre line, `lower` down from it.
    Mirror,
    /// A band per engine (render, copy, video, enhance, compute), each with its graph.
    Engines,
}

impl View {
    pub const ALL: &[View] = &[View::Graph, View::Mirror, View::Engines];

    pub fn name(self) -> &'static str {
        match self {
            View::Mirror => "mirror",
            View::Engines => "engines",
            View::Graph => "graph",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lower {
    /// The actual clock, of the highest.
    #[default]
    Freq,
    /// Watts, auto-scaled (cards with a power sensor; the clock otherwise).
    Power,
}

impl Lower {
    pub const ALL: &[Lower] = &[Lower::Freq, Lower::Power];

    pub fn name(self) -> &'static str {
        match self {
            Lower::Freq => "clock",
            Lower::Power => "power",
        }
    }
}

impl Part for GpuPart {
    /// medium, large, wide.
    const SIZES: [(u16, u16); 3] = [(46, 8), (60, 14), (80, 10)];

    fn normalize(&mut self) {
        self.gpu.spike = self.gpu.spike.min(100);
    }
}

pub const SPIKES: &[u8] = &[0, 30, 50, 70, 90];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_table_round_trips_and_defaults() {
        let mut c = GpuConfig::default();
        c.part.gpu.view = View::Engines;
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(
            text.contains("[gpu]") && text.contains("view = \"engines\""),
            "{text}"
        );
        assert_eq!(toml::from_str::<GpuConfig>(&text).unwrap(), c);
        let c: GpuConfig = toml::from_str("[gpu]\nlower = \"power\"\n").unwrap();
        let g = &c.part.gpu;
        assert_eq!(
            (g.view, g.lower, g.spike, g.sensors, g.info.model),
            (View::Graph, Lower::Power, 50, true, false)
        );
    }
}

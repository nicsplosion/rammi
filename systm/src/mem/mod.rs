//! The mem box: memory as strata over time (used at the bottom, the reclaimable cache above
//! it, free on top, each its own color), `41% 12.9/31 GB` in the top edge, and the process
//! holding the most memory while memory runs short. More detail adds the amounts (used,
//! available, cache, free, swap) in a column at the right. A plain graph of used, and the mirror
//! view (used up, swap or cache down), are options.
//!
//! Marks for memory running short (`Warn`): the swap amount in the accent color once much
//! of the swap is in use, the rate of reading back from swap beside it while that goes on,
//! and the top edge's reading in the alarm color under memory pressure.

pub mod meminfo;
pub mod status;
pub mod widget;

use serde::{Deserialize, Serialize};

use crate::config::{Config, Part};

pub type MemConfig = Config<MemPart>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemPart {
    pub mem: MemSettings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemSettings {
    pub view: View,
    /// The mirror view's lower half.
    pub lower: Lower,
    /// Name the process holding the most memory while used is at or above this %; 0 never.
    pub top: u8,
    pub warn: Warn,
}

/// From where a reading is marked; 0 never.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Warn {
    /// % of the swap in use: the swap amount takes the accent color.
    pub swap: u8,
    /// KB a second read back from swap: the rate shows beside the swap amount.
    pub swap_in: u32,
    /// % of the last 10 s in which a task waited for memory (`some avg10` of
    /// `/proc/pressure/memory`): the reading in the top edge takes the alarm color.
    pub pressure: u8,
}

impl Default for Warn {
    fn default() -> Self {
        Warn {
            swap: 50,
            swap_in: 200,
            pressure: 10,
        }
    }
}

impl Default for MemSettings {
    fn default() -> Self {
        MemSettings {
            view: View::default(),
            lower: Lower::default(),
            top: 80,
            warn: Warn::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    /// Used, cache (available − free) and free stacked to the total, each its own color.
    #[default]
    Strata,
    /// One graph of used, `graph` (filled or line) from the shared config.
    Graph,
    /// Used grows up from a centre line, `lower` down from it.
    Mirror,
}

impl View {
    pub const ALL: &[View] = &[View::Strata, View::Graph, View::Mirror];

    pub fn name(self) -> &'static str {
        match self {
            View::Mirror => "mirror",
            View::Strata => "strata",
            View::Graph => "graph",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lower {
    /// Swap used, of the swap there is; only while some is in use (used takes the whole
    /// box otherwise).
    #[default]
    Swap,
    /// Buffers and page cache, of all memory.
    Cache,
}

impl Lower {
    pub const ALL: &[Lower] = &[Lower::Swap, Lower::Cache];

    pub fn name(self) -> &'static str {
        match self {
            Lower::Swap => "swap",
            Lower::Cache => "cache",
        }
    }
}

impl Part for MemPart {
    /// medium, large, wide.
    const SIZES: [(u16, u16); 3] = [(46, 8), (60, 14), (80, 10)];

    fn normalize(&mut self) {
        self.mem.top = self.mem.top.min(100);
        self.mem.warn.swap = self.mem.warn.swap.min(100);
        self.mem.warn.pressure = self.mem.warn.pressure.min(100);
    }
}

pub const TOPS: &[u8] = &[0, 50, 60, 70, 80, 90];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mem_table_round_trips_and_defaults() {
        let mut c = MemConfig::default();
        c.part.mem.lower = Lower::Cache;
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(
            text.contains("[mem]") && text.contains("lower = \"cache\""),
            "{text}"
        );
        assert_eq!(toml::from_str::<MemConfig>(&text).unwrap(), c);
        // `amounts` is from an older version: ignored.
        let c: MemConfig = toml::from_str("[mem]\ntop = 0\namounts = false\n").unwrap();
        assert_eq!(
            (c.part.mem.view, c.part.mem.lower, c.part.mem.top),
            (View::Strata, Lower::Swap, 0)
        );
        assert_eq!(c.panel_cells(), (46, 8));
        assert_eq!(c.part.mem.warn, Warn::default());
        let c: MemConfig = toml::from_str("[mem.warn]\nswap_in = 0\n").unwrap();
        assert_eq!((c.part.mem.warn.swap_in, c.part.mem.warn.swap), (0, 50));
    }
}

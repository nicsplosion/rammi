//! The config every component shares (size, sampling, graph style, frame, colors, panel,
//! host), with the component's own table flattened in: `~/.config/systm/<component>.toml`.

use std::fmt::Debug;
use std::path::Path;

use rammi::colors::Colors;
use rammi::frame::FrameMode;
use rammi::host::HostConfig;
use rammi::hud::FrameStyle;
use rammi::panel::Panel;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::detail::Detail;
use crate::graph;

/// Narrowest panel: the settings list needs this much.
pub const MIN_COLS: u16 = 44;
const MIN_ROWS: u16 = 5;
pub const INTERVALS_MS: &[u32] = &[250, 500, 1000, 2000, 5000];

/// A component's own settings, e.g. `[cpu]`.
pub trait Part: Clone + Debug + Default + PartialEq + Serialize + DeserializeOwned {
    /// Panel cells (frame included) for each `SizePreset`, in `SizePreset::ALL`'s order.
    const SIZES: [(u16, u16); 3];
    fn normalize(&mut self) {}
    /// The panel's cells for `size`, from its `SIZES` entry: for boxes whose height follows
    /// their settings (info's rows).
    fn cells(&self, _size: SizePreset, preset: (u16, u16)) -> (u16, u16) {
        preset
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config<P> {
    pub size: SizePreset,
    /// How often the source is read.
    pub interval_ms: u32,
    pub graph: graph::Style,
    /// How much the box shows beyond its simple view (boxes without more ignore it).
    pub detail: Detail,
    #[serde(skip_serializing_if = "FrameMode::is_default")]
    pub frame: FrameMode,
    /// The frame's HUD details (the rows under Frame).
    #[serde(skip_serializing_if = "FrameStyle::is_default")]
    pub frame_style: FrameStyle,
    #[serde(flatten)]
    pub part: P,
    pub colors: Colors,
    pub panel: Panel,
    #[serde(skip_serializing_if = "HostConfig::is_default")]
    pub host: HostConfig,
}

impl<P: Default> Default for Config<P> {
    fn default() -> Self {
        Config {
            size: SizePreset::default(),
            interval_ms: 500,
            graph: graph::Style::default(),
            detail: Detail::default(),
            frame: FrameMode::default(),
            frame_style: FrameStyle::default(),
            part: P::default(),
            colors: Colors::default(),
            panel: Panel::default(),
            host: HostConfig::default(),
        }
    }
}

impl<P: Part> Config<P> {
    /// Defaults with the component's own panel position.
    pub fn with_place(x: i32, y: i32) -> Config<P> {
        let mut c = Config::<P>::default();
        (c.panel.x, c.panel.y) = (x, y);
        c
    }

    /// The component's file over rammi.toml (`rammi::config`); with no file of its own yet,
    /// it starts at `defaults`' panel place and interval (neither comes from rammi.toml).
    pub fn load(path: &Path, defaults: Config<P>) -> Result<Config<P>, String> {
        let mut c: Config<P> = rammi::config::load(path)?;
        if !path.exists() {
            (c.panel.x, c.panel.y) = (defaults.panel.x, defaults.panel.y);
            c.interval_ms = defaults.interval_ms;
        }
        c.colors.normalize();
        c.part.normalize();
        c.interval_ms = c.interval_ms.clamp(100, 10_000);
        (c.panel.width, c.panel.height) = c.panel_px();
        Ok(c)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        rammi::config::save(path, self)
    }

    /// Panel size in cells, frame included.
    pub fn panel_cells(&self) -> (u16, u16) {
        let (cols, rows) = self.part.cells(self.size, P::SIZES[self.size.index()]);
        (cols.max(MIN_COLS), rows)
    }

    /// The smallest custom size: the settings list's columns and a few rows of graph.
    fn min_px(&self) -> (u32, u32) {
        rammi::panel::cells_px(self.panel.font_size, MIN_COLS, MIN_ROWS)
    }

    /// Only a custom size resizes by dragging; a preset is always whole.
    pub fn resize(&self) -> Option<rammi::panel::Resize> {
        (self.size == SizePreset::Custom).then(|| rammi::panel::Resize {
            min: self.min_px(),
            step: Some(rammi::panel::cell_size(self.panel.font_size)),
        })
    }

    /// Panel size in logical px: the cells, rounded up so kitty fits them all, or the
    /// panel's own size with `custom`.
    pub fn panel_px(&self) -> (u32, u32) {
        if self.size == SizePreset::Custom {
            let (w, h) = self.min_px();
            return (self.panel.width.max(w), self.panel.height.max(h));
        }
        let (cols, rows) = self.panel_cells();
        rammi::panel::cells_px(self.panel.font_size, cols, rows)
    }

    pub fn interval(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.interval_ms as u64)
    }
}

/// Panel sizes. In a terminal the pane sets the size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SizePreset {
    #[default]
    Medium,
    Large,
    Wide,
    /// The panel's own width and height, which draga then resizes too.
    Custom,
}

impl SizePreset {
    pub const ALL: &[SizePreset] = &[
        SizePreset::Medium,
        SizePreset::Large,
        SizePreset::Wide,
        SizePreset::Custom,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SizePreset::Medium => "medium",
            SizePreset::Large => "large",
            SizePreset::Wide => "wide",
            SizePreset::Custom => "custom",
        }
    }

    /// Its entry in `Part::SIZES`; the medium one for a custom size, whose cells only
    /// matter until the panel has a size of its own.
    fn index(self) -> usize {
        match self {
            SizePreset::Medium | SizePreset::Custom => 0,
            SizePreset::Large => 1,
            SizePreset::Wide => 2,
        }
    }
}

/// `500 ms`, `1 s`.
pub fn interval_label(ms: u32) -> String {
    if ms >= 1000 && ms.is_multiple_of(1000) {
        format!("{} s", ms / 1000)
    } else {
        format!("{ms} ms")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Test {
        test: TestTable,
    }

    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct TestTable {
        n: u32,
    }

    impl Part for Test {
        const SIZES: [(u16, u16); 3] = [(30, 10), (60, 18), (80, 12)];
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("systm-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn saved_config_loads_back_the_same() {
        let mut c = Config::<Test>::with_place(10, 20);
        c.part.test.n = 7;
        c.graph = graph::Style::Line;
        let path = tmp("round.toml");
        c.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("[test]") && text.contains("graph = \"line\""),
            "{text}"
        );
        let back = Config::load(&path, Config::<Test>::with_place(0, 0)).unwrap();
        assert_eq!(back.part, c.part);
        assert_eq!((back.panel.x, back.interval_ms), (10, 500));
    }

    #[test]
    fn missing_file_and_missing_keys_take_the_defaults() {
        let c = Config::load(&tmp("none.toml"), Config::<Test>::with_place(5, 6)).unwrap();
        assert_eq!((c.panel.x, c.panel.y, c.interval_ms), (5, 6, 500));
        let path = tmp("partial.toml");
        std::fs::write(&path, "size = \"wide\"\n[test]\nn = 3\n").unwrap();
        let c = Config::load(&path, Config::<Test>::with_place(0, 0)).unwrap();
        assert_eq!(
            (c.size, c.part.test.n, c.interval_ms),
            (SizePreset::Wide, 3, 500)
        );
        std::fs::write(&path, "interval_ms = 5\n").unwrap();
        let c = Config::load(&path, Config::<Test>::with_place(0, 0)).unwrap();
        assert_eq!(c.interval_ms, 100, "clamped");
        std::fs::write(&path, "size = 3\n").unwrap();
        assert!(Config::load(&path, Config::<Test>::with_place(0, 0)).is_err());
    }

    #[test]
    fn without_a_file_the_components_interval_applies_and_is_saved() {
        let slow = || {
            let mut c = Config::<Test>::with_place(5, 6);
            c.interval_ms = 1000;
            c
        };
        let path = tmp("interval.toml");
        let _ = std::fs::remove_file(&path);
        let mut c = Config::load(&path, slow()).unwrap();
        assert_eq!(c.interval_ms, 1000);
        c.part.test.n = 7;
        c.save(&path).unwrap();
        let c = Config::load(&path, slow()).unwrap();
        assert_eq!((c.interval_ms, c.part.test.n), (1000, 7));
        std::fs::write(&path, "size = \"wide\"\n").unwrap();
        let c = Config::load(&path, slow()).unwrap();
        assert_eq!(c.interval_ms, 500, "a file without it");
    }

    #[test]
    fn a_custom_size_is_the_panels_own_and_resizes() {
        let mut c = Config::<crate::cpu::CpuPart>::default();
        assert!(c.resize().is_none());
        c.size = SizePreset::Custom;
        (c.panel.width, c.panel.height) = (900, 420);
        assert_eq!(c.panel_px(), (900, 420));
        let min = c.resize().unwrap().min;
        (c.panel.width, c.panel.height) = (10, 10);
        assert_eq!(c.panel_px(), min, "never too small for the settings");
        // Loading leaves a preset's size in the panel, so turning to custom keeps it.
        let dir = std::env::temp_dir().join(format!("systm-custom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cpu.toml");
        std::fs::write(&path, "size = \"wide\"").unwrap();
        let mut c = Config::<crate::cpu::CpuPart>::load(&path, Config::default()).unwrap();
        let wide = c.panel_px();
        c.size = SizePreset::Custom;
        assert_eq!(c.panel_px(), wide);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn panel_size_follows_the_preset() {
        let mut c = Config::<Test>::default();
        assert_eq!(c.panel_cells(), (44, 10), "the settings list's minimum");
        c.size = SizePreset::Large;
        assert_eq!(c.panel_cells(), (60, 18));
    }

    #[test]
    fn interval_labels() {
        assert_eq!(interval_label(250), "250 ms");
        assert_eq!(interval_label(2000), "2 s");
        assert_eq!(interval_label(5000), "5 s");
    }
}

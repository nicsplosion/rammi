//! Optional kitty custom shaders for panels: rounded corners and chromatic aberration, plus
//! any of kitty's own (`[panel] corner_radius`, `aberration` and `shaders`). Needs kitty 0.49 or later with the slang
//! compiler (`slangc`) installed; without it kitty draws the panel unchanged.
//!
//! The shaders ship inside the binary and are written to `$XDG_RUNTIME_DIR/rammi/shaders`
//! when used. The widget sets it from inside its panel, where it can measure the screen's
//! scale (the shader only sees device px): kitty reloads its config with `custom_shaders`
//! set, and the panel's other options sent again (`panel::apply`).

use std::path::{Path, PathBuf};
use std::{env, fs, io};

use serde::{Deserialize, Deserializer, Serialize};

use crate::panel::{Panel, cell_size};
use crate::term::Grid;

const ROUNDED: &str = include_str!("../shaders/rammi-rounded-corners.slang");
const ABERRATION: &str = include_str!("../shaders/rammi-chromatic-aberration.slang");

/// `[panel] aberration`: chromatic aberration, red and blue read from either side. In the
/// config either a number (the split) or a table:
///
/// ```toml
/// [panel.aberration]
/// split = 2       # red/blue split at the panel's edges, logical px; 0 = off
/// radial = 0.65   # 0 = the same everywhere (misaligned color guns), 1 = growing to the edges (a lens)
/// angle = 0       # direction of the even part, degrees: 0 = red to the right, 90 = red up
/// ```
///
/// The same settings as the shader's `SPLIT`, `RADIAL` and `ANGLE` (kitty pipelines).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Aberration {
    pub split: f32,
    pub radial: f32,
    pub angle: f32,
}

impl Default for Aberration {
    fn default() -> Self {
        Aberration {
            split: 0.0,
            radial: 0.65,
            angle: 0.0,
        }
    }
}

impl Aberration {
    /// Off, at the default settings.
    pub fn is_off(&self) -> bool {
        *self == Aberration::default()
    }

    /// The default spread with a `split` of logical px.
    pub fn split(split: f32) -> Aberration {
        Aberration {
            split,
            ..Aberration::default()
        }
    }
}

impl<'de> Deserialize<'de> for Aberration {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(default)]
        struct Table {
            split: f32,
            radial: f32,
            angle: f32,
        }
        impl Default for Table {
            fn default() -> Self {
                let a = Aberration::default();
                Table {
                    split: a.split,
                    radial: a.radial,
                    angle: a.angle,
                }
            }
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Split(f32),
            Table(Table),
        }
        Ok(match Raw::deserialize(d)? {
            Raw::Split(split) => Aberration::split(split),
            Raw::Table(t) => Aberration {
                split: t.split,
                radial: t.radial.clamp(0.0, 1.0),
                angle: t.angle,
            },
        })
    }
}

/// Device px per logical px, from the panel's cell height (kitty rounds cells to whole
/// device px, so this is within a few percent).
pub fn scale(grid: &Grid, font_size: f32) -> f64 {
    grid.ch as f64 / cell_size(font_size).1
}

/// The `custom_shaders` value for `panel` at `scale`, writing the files it needs; `None`
/// when the panel uses none.
pub fn custom_shaders(panel: &Panel, scale: f64) -> io::Result<Option<String>> {
    custom_shaders_in(&dir(), panel, scale)
}

fn dir() -> PathBuf {
    env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
        .join("rammi/shaders")
}

fn custom_shaders_in(dir: &Path, panel: &Panel, scale: f64) -> io::Result<Option<String>> {
    let mut names = Vec::new();
    let radius = (panel.corner_radius as f64 * scale).round() as u32;
    let ab = panel.aberration;
    // Tenths of a device px, hundredths and whole degrees: also the pipeline's name.
    let split = (ab.split as f64 * scale * 10.0).round() as u32;
    let radial = (ab.radial * 100.0).round() as u32;
    let angle = ab.angle.round() as i32;
    // Aberration first, so the corners clip its fringes too.
    let mut used = Vec::new();
    if split > 0 {
        used.push((
            "rammi-chromatic-aberration",
            ABERRATION,
            vec![
                format!("float SPLIT = {}.{}", split / 10, split % 10),
                format!("float RADIAL = {}", radial as f64 / 100.0),
                format!("float ANGLE = {angle}"),
            ],
        ));
    }
    if radius > 0 {
        used.push((
            "rammi-rounded-corners",
            ROUNDED,
            vec![format!("float RADIUS = {radius}")],
        ));
    }
    if !used.is_empty() {
        fs::create_dir_all(dir)?;
        let mut vars = String::new();
        let mut files = Vec::new();
        for (name, text, var_list) in &used {
            let shader = dir.join(format!("{name}.slang"));
            if fs::read_to_string(&shader).ok().as_deref() != Some(*text) {
                fs::write(&shader, text)?;
            }
            for var in var_list {
                vars.push_str(&format!("    var {var}\n"));
            }
            files.push(quote(&shader.to_string_lossy()));
        }
        // One file per setting: kitty recompiles only when the name changes.
        let pipeline = dir.join(format!(
            "rammi-r{radius}-s{split}-g{radial}-a{angle}.pipeline"
        ));
        fs::write(
            &pipeline,
            format!(
                "startgroup\n    animation_step 0\n{vars}    shaders {}\nendgroup\n",
                files.join(" ")
            ),
        )?;
        names.push(quote(&pipeline.to_string_lossy()));
    }
    names.extend(panel.shaders.iter().map(|s| quote(s)));
    Ok((!names.is_empty()).then(|| names.join(" ")))
}

/// Shell-style quoting for kitty, only when needed.
fn quote(s: &str) -> String {
    if s.contains(|c: char| c.is_whitespace() || "'\"\\".contains(c)) {
        format!("'{}'", s.replace('\'', r"'\''"))
    } else {
        s.to_string()
    }
}

/// Escape sequence asking kitty to reload its config with `custom_shaders` set to `value`,
/// on top of the options it has. `panel::apply` sets the panel's whole look instead.
pub fn load(value: &str) -> String {
    crate::panel::load_config(&[format!("custom_shaders={value}")], false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel(radius: f32, shaders: &[&str]) -> Panel {
        Panel {
            corner_radius: radius,
            aberration: Aberration::default(),
            shaders: shaders.iter().map(|s| s.to_string()).collect(),
            ..Panel::default()
        }
    }

    #[test]
    fn nothing_without_corners_or_shaders() {
        let dir = env::temp_dir().join(format!("rammi-shaders-none-{}", std::process::id()));
        assert_eq!(
            custom_shaders_in(&dir, &panel(0.0, &[]), 1.2).unwrap(),
            None
        );
        assert!(!dir.exists());
    }

    #[test]
    fn corners_in_device_px_then_kittys_own() {
        let dir = env::temp_dir().join(format!("rammi-shaders-{}", std::process::id()));
        let v = custom_shaders_in(&dir, &panel(9.0, &["bloom"]), 1.2)
            .unwrap()
            .unwrap();
        let pipeline = dir.join("rammi-r11-s0-g65-a0.pipeline");
        assert_eq!(v, format!("{} bloom", pipeline.display()));
        let text = fs::read_to_string(&pipeline).unwrap();
        assert!(text.contains("var float RADIUS = 11\n"));
        assert!(!text.contains("SPLIT"));
        assert_eq!(
            fs::read_to_string(dir.join("rammi-rounded-corners.slang")).unwrap(),
            ROUNDED
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn aberration_runs_before_the_corners() {
        let dir = env::temp_dir().join(format!("rammi-shaders-ab-{}", std::process::id()));
        let p = Panel {
            aberration: Aberration::split(2.0),
            ..panel(9.0, &[])
        };
        let v = custom_shaders_in(&dir, &p, 1.2).unwrap().unwrap();
        let pipeline = dir.join("rammi-r11-s24-g65-a0.pipeline");
        assert_eq!(v, pipeline.display().to_string());
        let text = fs::read_to_string(&pipeline).unwrap();
        assert!(text.contains(
            "var float SPLIT = 2.4\n    var float RADIAL = 0.65\n    var float ANGLE = 0\n    var float RADIUS = 11\n"
        ));
        let ab = dir.join("rammi-chromatic-aberration.slang");
        let rc = dir.join("rammi-rounded-corners.slang");
        assert!(text.contains(&format!("shaders {} {}\n", ab.display(), rc.display())));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn aberration_is_a_number_or_a_table() {
        let p: Panel = toml::from_str("aberration = 2").unwrap();
        assert_eq!(p.aberration, Aberration::split(2.0));
        let p: Panel = toml::from_str("[aberration]\nsplit = 3\nradial = 2.0\nangle = 90").unwrap();
        assert_eq!(
            p.aberration,
            Aberration {
                split: 3.0,
                radial: 1.0,
                angle: 90.0
            }
        );
        let p: Panel = toml::from_str("x = 1").unwrap();
        assert!(p.aberration.is_off());
        let text = toml::to_string(&Panel {
            aberration: Aberration::split(2.0),
            ..Panel::default()
        })
        .unwrap();
        assert!(
            text.contains("[aberration]\nsplit = 2.0\nradial = 0.65"),
            "{text}"
        );
    }

    #[test]
    fn scale_from_the_cell_height() {
        let (_, ch) = cell_size(10.0);
        let g = Grid {
            cols: 40,
            rows: 6,
            cw: 10,
            ch: (ch * 1.2).round() as i64,
        };
        assert!((scale(&g, 10.0) - 1.2).abs() < 0.05);
    }

    #[test]
    fn load_escapes_quotes_for_json() {
        let e = load("'/a b/x.pipeline' bloom");
        assert!(e.starts_with("\x1bP@kitty-cmd{\"cmd\":\"load-config\""));
        assert!(e.contains("\"override\":[\"custom_shaders='/a b/x.pipeline' bloom\"]"));
        assert_eq!(quote("a\"b"), "'a\"b'");
    }
}

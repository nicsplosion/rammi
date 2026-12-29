//! Color settings shared by the widgets: the `[colors]` table, the slots the settings
//! screen edits, the themes (`themes()`) and gradient presets (`gradient_presets()`), and
//! the picker's palette.
//!
//! Every widget has a border, a text color, one accent, one alarm color and one gradient;
//! what the accent, alarm and gradient color is up to the widget, which names them with
//! `Names`.

use std::sync::{LazyLock, OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use crate::color::{self, Rgb};

/// The `[colors]` table: a theme by name, and `#rrggbb` strings. Loading
/// (`config::load`) fills the colors a file leaves out from its theme.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Colors {
    /// The theme these colors started from (`themes()`); set colors override it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub theme: String,
    pub border: String,
    pub text: String,
    pub accent: String,
    /// What's wrong: a machine down, a reading too high. `ALARM` where a theme has none.
    pub alarm: String,
    /// Bottom to top: 3, 5 or 7 stops.
    pub gradient: Vec<String>,
}

impl Default for Colors {
    fn default() -> Self {
        themes()[0].colors.clone()
    }
}

/// The alarm color of a theme that doesn't set one.
pub const ALARM: &str = "#ff5555";

/// What a widget calls its accent, alarm color and gradient in the settings list; `None`
/// for one it doesn't draw with, which leaves its rows out.
#[derive(Clone, Copy, Debug)]
pub struct Names {
    /// e.g. "Volume".
    pub accent: Option<&'static str>,
    /// e.g. "Offline".
    pub alarm: Option<&'static str>,
    /// Prefix of the gradient rows, e.g. "Bar" gives "Bar colors", "Bar top".
    pub gradient: Option<&'static str>,
}

/// One editable color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorSlot {
    Border,
    Text,
    Accent,
    Alarm,
    /// Gradient stop, 0 = bottom.
    Gradient(usize),
}

impl ColorSlot {
    pub fn label(self, c: &Colors, n: &Names) -> String {
        let g = n.gradient.unwrap_or("Gradient");
        match self {
            ColorSlot::Border => "Border".into(),
            ColorSlot::Text => "Text".into(),
            ColorSlot::Accent => n.accent.unwrap_or("Accent").into(),
            ColorSlot::Alarm => n.alarm.unwrap_or("Alarm").into(),
            ColorSlot::Gradient(i) => match (i, c.gradient.len()) {
                (_, 1) => format!("{g} color"),
                (0, _) => format!("{g} bottom"),
                (i, n) if i + 1 == n => format!("{g} top"),
                (i, _) => format!("{g} {}", i + 1),
            },
        }
    }
}

/// Colors as RGB, for drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub border: Rgb,
    pub text: Rgb,
    pub accent: Rgb,
    pub alarm: Rgb,
    /// At least one stop.
    pub gradient: Vec<Rgb>,
}

impl Resolved {
    /// Color along the gradient; `f` from 0.0 (bottom) to 1.0 (top).
    pub fn gradient_at(&self, f: f64) -> Rgb {
        color::gradient_at(&self.gradient, f)
    }
}

impl Colors {
    pub fn get(&self, slot: ColorSlot) -> Option<Rgb> {
        let s = match slot {
            ColorSlot::Border => &self.border,
            ColorSlot::Text => &self.text,
            ColorSlot::Accent => &self.accent,
            ColorSlot::Alarm => &self.alarm,
            ColorSlot::Gradient(i) => self.gradient.get(i)?,
        };
        color::hex(s)
    }

    pub fn set(&mut self, slot: ColorSlot, rgb: Rgb) {
        let hex = color::to_hex(rgb);
        match slot {
            ColorSlot::Border => self.border = hex,
            ColorSlot::Text => self.text = hex,
            ColorSlot::Accent => self.accent = hex,
            ColorSlot::Alarm => self.alarm = hex,
            ColorSlot::Gradient(i) => {
                if let Some(s) = self.gradient.get_mut(i) {
                    *s = hex;
                }
            }
        }
    }

    pub fn resolve(&self) -> Resolved {
        let get = |slot| self.get(slot).unwrap_or((0xee, 0xee, 0xee));
        let gradient: Vec<Rgb> = (0..self.gradient.len())
            .filter_map(|i| self.get(ColorSlot::Gradient(i)))
            .collect();
        Resolved {
            border: get(ColorSlot::Border),
            text: get(ColorSlot::Text),
            accent: get(ColorSlot::Accent),
            alarm: get(ColorSlot::Alarm),
            gradient: if gradient.is_empty() {
                vec![(0xee, 0xee, 0xee)]
            } else {
                gradient
            },
        }
    }

    /// The theme these colors match exactly, if any.
    pub fn scheme(&self) -> Option<&'static Theme> {
        themes().iter().find(|t| t.colors.same(self))
    }

    /// The gradient preset the gradient matches exactly, if any.
    pub fn gradient_preset(&self) -> Option<&'static str> {
        preset_of(gradient_presets(), &self.gradient)
    }

    pub fn set_gradient_preset(&mut self, name: &str) {
        self.gradient = gradient_preset_colors(name);
    }

    /// Resamples the gradient to `n` stops, keeping its look.
    pub fn set_gradient_stops(&mut self, n: usize) {
        let stops: Vec<Rgb> = self.gradient.iter().filter_map(|s| color::hex(s)).collect();
        self.gradient = color::resample(&stops, n)
            .into_iter()
            .map(color::to_hex)
            .collect();
    }

    /// Repairs hand-edited values: missing or invalid colors from the default scheme, and a
    /// gradient of 3, 5 or 7 stops.
    pub fn normalize(&mut self) {
        self.normalize_from(&Colors::default());
    }

    fn normalize_from(&mut self, d: &Colors) {
        let d = d.clone();
        for (field, fallback) in [
            (&mut self.border, d.border),
            (&mut self.text, d.text),
            (&mut self.accent, d.accent),
            (&mut self.alarm, d.alarm),
        ] {
            if color::hex(field).is_none() {
                *field = fallback;
            }
        }
        let stops = fit_stops(&self.gradient);
        self.gradient = if stops.is_empty() { d.gradient } else { stops };
    }

    /// Same colors, whatever theme each names.
    fn same(&self, other: &Colors) -> bool {
        let eq = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        eq(&self.border, &other.border)
            && eq(&self.text, &other.text)
            && eq(&self.accent, &other.accent)
            && eq(&self.alarm, &other.alarm)
            && same_list(&self.gradient, &other.gradient)
    }
}

/// `gradient` as 3, 5 or 7 valid colors: invalid ones dropped, the rest resampled (kept
/// as written if already right; one color becomes three of it). Empty if none is valid.
fn fit_stops(gradient: &[String]) -> Vec<String> {
    let stops: Vec<Rgb> = gradient.iter().filter_map(|s| color::hex(s)).collect();
    let n = match stops.len() {
        0 => return Vec::new(),
        1..=3 => 3,
        4..=5 => 5,
        _ => 7,
    };
    if stops.len() == n && gradient.len() == n {
        return gradient.to_vec();
    }
    color::resample(&stops, n)
        .into_iter()
        .map(color::to_hex)
        .collect()
}

fn same_list(a: &[impl AsRef<str>], b: &[impl AsRef<str>]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.as_ref().eq_ignore_ascii_case(y.as_ref()))
}

/// The rows of a settings screen's Colors group, in order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorRow {
    /// The "Colors" heading; the rows after it are indented.
    Heading,
    Scheme,
    Color(ColorSlot),
    /// The gradient on one row: every stop's swatch side by side, then the preset's name
    /// (`custom` once a stop is changed by hand).
    Gradient,
    GradientStops,
    /// The gradient's preset alone, its swatches on `GradientSwatches` (`editor_color_rows`).
    GradientPreset,
    /// The gradient's stops as a row of their own.
    GradientSwatches,
}

const GRADIENT_STOPS: &[usize] = &[3, 5, 7];

/// The Colors group: the scheme, the single colors, then the gradient on one row and its
/// number of stops, leaving out the accent or gradient if the widget has no name for it. A
/// stop's picker opens from its swatch (`ColorSlot::Gradient`).
pub fn color_rows(n: &Names) -> Vec<ColorRow> {
    let mut rows = vec![
        ColorRow::Heading,
        ColorRow::Scheme,
        ColorRow::Color(ColorSlot::Border),
        ColorRow::Color(ColorSlot::Text),
    ];
    if n.accent.is_some() {
        rows.push(ColorRow::Color(ColorSlot::Accent));
    }
    if n.alarm.is_some() {
        rows.push(ColorRow::Color(ColorSlot::Alarm));
    }
    if n.gradient.is_some() {
        rows.extend([ColorRow::Gradient, ColorRow::GradientStops]);
    }
    rows
}

/// `color_rows` for an editor (`Widget::EDITOR`): the gradient's preset, its number of stops,
/// then its swatches on a row of their own, so the rows keep their place as stops change.
pub fn editor_color_rows(n: &Names) -> Vec<ColorRow> {
    let mut rows = color_rows(n);
    if let Some(i) = rows.iter().position(|r| *r == ColorRow::Gradient) {
        rows[i] = ColorRow::GradientPreset;
        rows.insert(i + 2, ColorRow::GradientSwatches);
    }
    rows
}

impl ColorRow {
    /// The row as the settings list draws it: rows after the heading are indented; color
    /// rows show a swatch, the gradient its stops and preset, the others their value.
    pub fn row(self, c: &Colors, n: &Names) -> crate::list::Row {
        use crate::list::Kind;
        let kind = match (self, self.color(c)) {
            (ColorRow::Heading, _) => Kind::Heading,
            (ColorRow::Gradient, _) => Kind::Gradient {
                value: self.value(c),
                stops: stops(c),
            },
            (ColorRow::GradientSwatches, _) => Kind::Swatches(stops(c)),
            (_, Some(rgb)) => Kind::Color(rgb),
            (_, None) => Kind::Value(self.value(c)),
        };
        crate::list::Row {
            label: self.label(c, n),
            indent: self != ColorRow::Heading,
            child: false,
            kind,
        }
    }

    /// The full label, as the color picker shows it: "Bar bottom", not "Bottom".
    pub fn label(self, c: &Colors, n: &Names) -> String {
        match self {
            ColorRow::Heading => "Colors".into(),
            ColorRow::Gradient | ColorRow::GradientPreset => {
                n.gradient.unwrap_or("Gradient").into()
            }
            ColorRow::GradientSwatches => String::new(),
            ColorRow::Scheme => "Scheme".into(),
            ColorRow::Color(slot) => slot.label(c, n),
            ColorRow::GradientStops => format!("{} colors", n.gradient.unwrap_or("Gradient")),
        }
    }

    pub fn value(self, c: &Colors) -> String {
        match self {
            ColorRow::Heading | ColorRow::GradientSwatches => String::new(),
            ColorRow::Scheme => c.scheme().map_or("custom", |t| t.name.as_str()).into(),
            ColorRow::Color(slot) => c.get(slot).map(color::to_hex).unwrap_or_default(),
            ColorRow::Gradient | ColorRow::GradientPreset => {
                c.gradient_preset().unwrap_or("custom").into()
            }
            ColorRow::GradientStops => c.gradient.len().to_string(),
        }
    }

    /// The color this row edits, if it's a color row.
    pub fn color(self, c: &Colors) -> Option<Rgb> {
        match self {
            ColorRow::Color(slot) => c.get(slot),
            _ => None,
        }
    }

    pub fn set_color(self, c: &mut Colors, rgb: Rgb) {
        if let ColorRow::Color(slot) = self {
            c.set(slot, rgb);
        }
    }

    /// Step to the previous (`dir < 0`) or next value, wrapping around.
    pub fn change(self, c: &mut Colors, dir: i8) {
        match self {
            ColorRow::Heading | ColorRow::GradientSwatches => {}
            ColorRow::Color(slot) => {
                let palette = palette();
                let current = c.get(slot);
                let i = step(
                    palette.iter().position(|p| Some(*p) == current),
                    palette.len(),
                    dir,
                );
                c.set(slot, palette[i]);
            }
            ColorRow::Scheme => {
                let current = c.scheme().map(|t| t.name.as_str());
                let themes = themes();
                let i = step(
                    themes.iter().position(|t| Some(t.name.as_str()) == current),
                    themes.len(),
                    dir,
                );
                *c = themes[i].colors.clone();
            }
            ColorRow::Gradient | ColorRow::GradientPreset => {
                c.gradient = next_preset(gradient_presets(), &c.gradient, dir)
                    .colors
                    .clone();
            }
            ColorRow::GradientStops => {
                let i = step(
                    GRADIENT_STOPS.iter().position(|n| *n == c.gradient.len()),
                    GRADIENT_STOPS.len(),
                    dir,
                );
                c.set_gradient_stops(GRADIENT_STOPS[i]);
            }
        }
    }
}

fn stops(c: &Colors) -> Vec<Rgb> {
    (0..c.gradient.len())
        .filter_map(|i| c.get(ColorSlot::Gradient(i)))
        .collect()
}

/// Next index from `current` in a list of `len`; a value not in the list goes to the first.
pub fn step(current: Option<usize>, len: usize, dir: i8) -> usize {
    match current {
        None => 0,
        Some(i) if dir < 0 => (i + len - 1) % len,
        Some(i) => (i + 1) % len,
    }
}

/// The option after (or before, `dir < 0`) `current` in `options`, wrapping around.
pub fn cycle<T: PartialEq + Copy>(options: &[T], current: T, dir: i8) -> T {
    options[step(
        options.iter().position(|o| *o == current),
        options.len(),
        dir,
    )]
}

/// A named set of colors, offered by the Scheme row and picked with `[colors] theme`.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: String,
    /// `theme` is `name`.
    pub colors: Colors,
}

/// rammi's own themes and gradient presets (`themes.toml` in the repo), used when rammi.toml
/// has none.
pub const BUILT_IN_THEMES: &str = include_str!("../themes.toml");

/// Fills what a theme leaves out or gets wrong, without `Colors::default` (which needs the
/// themes).
const FALLBACK: [&str; 3] = ["#ff40b6", "#eeeeee", "#ff40b6"];

/// The `[themes]` of a TOML file, in order; colors a theme leaves out or gets wrong come
/// from the first theme (or `FALLBACK`).
pub fn parse_themes(text: &str) -> Result<Vec<Theme>, String> {
    #[derive(Deserialize)]
    struct File {
        #[serde(default)]
        themes: toml::Table,
    }
    let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut out: Vec<Theme> = Vec::new();
    for (name, value) in file.themes {
        let get = |k: &str| {
            value
                .get(k)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        let gradient = value
            .get("gradient")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let mut colors = Colors {
            theme: name.clone(),
            border: get("border"),
            text: get("text"),
            accent: get("accent"),
            alarm: get("alarm"),
            gradient,
        };
        let fallback = out.first().map(|t| t.colors.clone()).unwrap_or(Colors {
            theme: String::new(),
            border: FALLBACK[0].into(),
            text: FALLBACK[1].into(),
            accent: FALLBACK[2].into(),
            alarm: ALARM.into(),
            gradient: vec![FALLBACK[0].into()],
        });
        colors.normalize_from(&fallback);
        out.push(Theme { name, colors });
    }
    Ok(out)
}

/// The themes: rammi.toml's `[themes]`, or the built-in ones if it has none (or can't be
/// read). Read on first use and again by `reload_themes`.
pub fn themes() -> &'static [Theme] {
    *THEMES.read().unwrap_or_else(|e| e.into_inner())
}

/// Reads rammi.toml's themes again (a theme was saved). Each reload keeps the old list
/// alive, since `themes()` hands out `'static` borrows; a few KB per reload.
pub fn reload_themes() {
    let fresh = load_themes();
    *THEMES.write().unwrap_or_else(|e| e.into_inner()) = fresh;
}

static THEMES: LazyLock<RwLock<&'static [Theme]>> = LazyLock::new(|| RwLock::new(load_themes()));

/// In tests (this crate's, and a panel's through the `testing` feature) only the built-in
/// themes and presets are used, so results don't depend on the machine's rammi.toml.
fn built_in_only() -> bool {
    cfg!(any(test, feature = "testing"))
}

fn load_themes() -> &'static [Theme] {
    let own = if built_in_only() {
        None
    } else {
        std::fs::read_to_string(crate::config::current(&crate::config::shared_path()))
            .ok()
            .and_then(|t| parse_themes(&t).ok())
            .filter(|t| !t.is_empty())
    };
    let list = own.unwrap_or_else(|| parse_themes(BUILT_IN_THEMES).expect("themes.toml is valid"));
    Box::leak(list.into_boxed_slice())
}

/// The theme called `name`.
pub fn theme(name: &str) -> Option<&'static Theme> {
    themes().iter().find(|t| t.name == name)
}

/// A named gradient, offered by the gradient row's ◀ preset ▶.
#[derive(Clone, Debug, PartialEq)]
pub struct GradientPreset {
    pub name: String,
    /// `#rrggbb`, bottom to top: 3, 5 or 7.
    pub colors: Vec<String>,
}

/// The `[gradients]` of a TOML file (`name = ["#rrggbb", ...]`, bottom to top), in order.
/// Invalid colors are dropped and the rest resampled to 3, 5 or 7; a preset left with none
/// is skipped.
pub fn parse_gradients(text: &str) -> Result<Vec<GradientPreset>, String> {
    #[derive(Deserialize)]
    struct File {
        #[serde(default)]
        gradients: toml::Table,
    }
    let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
    let out = file
        .gradients
        .into_iter()
        .filter_map(|(name, value)| {
            let stops: Vec<String> = value
                .as_array()?
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect();
            let colors = fit_stops(&stops);
            (!colors.is_empty()).then_some(GradientPreset { name, colors })
        })
        .collect();
    Ok(out)
}

/// The gradient presets: rammi.toml's `[gradients]`, or the built-in ones (`themes.toml`) if
/// it has none (or can't be read). Read once.
pub fn gradient_presets() -> &'static [GradientPreset] {
    static PRESETS: OnceLock<Vec<GradientPreset>> = OnceLock::new();
    PRESETS.get_or_init(|| {
        let own = if built_in_only() {
            None
        } else {
            std::fs::read_to_string(crate::config::current(&crate::config::shared_path()))
                .ok()
                .and_then(|t| parse_gradients(&t).ok())
                .filter(|p| !p.is_empty())
        };
        own.unwrap_or_else(|| parse_gradients(BUILT_IN_THEMES).expect("themes.toml is valid"))
    })
}

/// The name of the preset in `presets` that `gradient` matches exactly, if any.
fn preset_of<'a>(presets: &'a [GradientPreset], gradient: &[String]) -> Option<&'a str> {
    presets
        .iter()
        .find(|p| same_list(&p.colors, gradient))
        .map(|p| p.name.as_str())
}

/// The preset after (or before, `dir < 0`) the one `gradient` matches; the first if none.
/// `presets` isn't empty.
fn next_preset<'a>(
    presets: &'a [GradientPreset],
    gradient: &[String],
    dir: i8,
) -> &'a GradientPreset {
    let current = preset_of(presets, gradient);
    let i = step(
        presets
            .iter()
            .position(|p| Some(p.name.as_str()) == current),
        presets.len(),
        dir,
    );
    &presets[i]
}

/// Colors of the named gradient preset; the first preset if there's none by that name.
pub fn gradient_preset_colors(name: &str) -> Vec<String> {
    let presets = gradient_presets();
    presets
        .iter()
        .find(|p| p.name == name)
        .unwrap_or(&presets[0])
        .colors
        .clone()
}

/// Colors offered first in the picker, before the generated ones.
const FAVORITES: &[&str] = &["#ff40b6", "#e6500a", "#4897d4", "#3d7b46", "#eeeeee"];

/// The picker's colors: favorites, preset and scheme colors, grays, then bright, light and
/// dark hues.
pub fn palette() -> Vec<Rgb> {
    let mut out: Vec<Rgb> = Vec::new();
    let mut push = |c: Rgb| {
        if !out.contains(&c) {
            out.push(c);
        }
    };
    let presets = gradient_presets().iter().flat_map(|p| p.colors.clone());
    let schemes = themes().iter().map(|t| t.colors.clone()).flat_map(|c| {
        [c.border, c.text, c.accent, c.alarm]
            .into_iter()
            .chain(c.gradient)
    });
    for s in FAVORITES
        .iter()
        .map(|s| s.to_string())
        .chain(presets)
        .chain(schemes)
    {
        if let Some(c) = color::hex(&s) {
            push(c);
        }
    }
    for i in 0..8 {
        let v = (0x20 + i * (0xff - 0x20) / 7) as u8;
        push((v, v, v));
    }
    for (sat, light) in [(0.85, 0.55), (0.75, 0.78), (0.8, 0.32)] {
        for h in 0..24 {
            push(color::hsl(h as f64 * 15.0, sat, light));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: Names = Names {
        accent: Some("Volume"),
        alarm: None,
        gradient: Some("Bar"),
    };

    #[test]
    fn a_theme_without_an_alarm_color_gets_the_usual_one() {
        let t = parse_themes(
            "[themes.a]\nborder = \"#111111\"\n[themes.b]\nborder = \"#222222\"\nalarm = \"#aa0000\"\n[themes.c]\nalarm = \"red\"\n",
        )
        .unwrap();
        assert_eq!(t[0].colors.alarm, ALARM);
        assert_eq!(t[1].colors.alarm, "#aa0000");
        assert_eq!(t[2].colors.alarm, ALARM, "an invalid one too");
        assert_eq!(t[1].colors.resolve().alarm, (0xaa, 0, 0));
    }

    #[test]
    fn the_alarm_row_shows_for_a_widget_that_names_it() {
        let named = Names {
            accent: None,
            alarm: Some("Offline"),
            gradient: None,
        };
        let rows = color_rows(&named);
        assert_eq!(rows.last(), Some(&ColorRow::Color(ColorSlot::Alarm)));
        let c = Colors::default();
        assert_eq!(ColorSlot::Alarm.label(&c, &named), "Offline");
        let mut c = c;
        c.set(ColorSlot::Alarm, (1, 2, 3));
        assert_eq!(c.alarm, "#010203");
    }

    #[test]
    fn schemes_are_valid_and_distinct() {
        let built_in = parse_themes(BUILT_IN_THEMES).unwrap();
        assert_eq!(built_in.len(), 19);
        assert_eq!(built_in[0].name, "rammi");
        for t in &built_in {
            let mut c = t.colors.clone();
            let before = c.clone();
            c.normalize();
            assert_eq!(c, before, "{} has an invalid color or stop count", t.name);
            assert_eq!(c.theme, t.name);
            assert_eq!(
                c.scheme().map(|m| m.name.as_str()),
                Some(t.name.as_str()),
                "{} matches another theme",
                t.name
            );
        }
    }

    #[test]
    fn the_built_in_gradient_presets_keep_their_names_order_and_colors() {
        let built_in = parse_gradients(BUILT_IN_THEMES).unwrap();
        let expected: &[(&str, &[&str])] = &[
            ("btop", &["#4897d4", "#5474e8", "#ff40b6"]),
            ("ember", &["#5a1a00", "#e6500a", "#ffc46b"]),
            ("ice", &["#1d4e89", "#4897d4", "#d8f0ff"]),
            ("forest", &["#1f3d2b", "#3d7b46", "#a8d08d"]),
            (
                "synth",
                &["#2b1055", "#7597de", "#ff40b6", "#ff9a5a", "#ffe66b"],
            ),
            (
                "spectrum",
                &["#4848ff", "#48c8ff", "#48ff7a", "#ffd848", "#ff4848"],
            ),
            ("mono", &["#eeeeee", "#eeeeee", "#eeeeee"]),
        ];
        let got: Vec<(&str, Vec<&str>)> = built_in
            .iter()
            .map(|p| {
                (
                    p.name.as_str(),
                    p.colors.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        let want: Vec<(&str, Vec<&str>)> = expected.iter().map(|(n, c)| (*n, c.to_vec())).collect();
        assert_eq!(got, want);
        assert_eq!(gradient_presets(), built_in, "built-ins only under test");
        assert_eq!(gradient_preset_colors("ember"), want[1].1);
        assert_eq!(gradient_preset_colors("nope"), want[0].1, "the first");
    }

    #[test]
    fn rammi_toml_presets_replace_the_built_ins_in_file_order() {
        let text = "[themes.a]\nborder = \"#111111\"\n\n[gradients]\nember = [\"#010101\", \"#020202\", \"#030303\"]\nmine = [\"#0a0a0a\", \"bad\", \"#0b0b0b\", \"#0c0c0c\", \"#0d0d0d\", \"#0e0e0e\"]\nbtop = [\"#4897d4\", \"#5474e8\", \"#ff40b6\"]\nempty = [\"nope\"]\nnot_a_list = 3\n";
        let p = parse_gradients(text).unwrap();
        let names: Vec<&str> = p.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            ["ember", "mine", "btop"],
            "file order; broken ones skipped"
        );
        assert_eq!(p[0].colors, ["#010101", "#020202", "#030303"], "edited");
        assert_eq!(p[1].colors.len(), 5, "an invalid color dropped, 5 kept");
        assert_eq!(
            parse_themes(text).unwrap().len(),
            1,
            "themes skip [gradients]"
        );
        assert!(parse_gradients("x = 1\n").unwrap().is_empty());
        assert!(parse_gradients("[gradients\n").is_err());

        let mut g = p[0].colors.clone();
        assert_eq!(preset_of(&p, &g), Some("ember"));
        g[1] = "#123456".into();
        assert_eq!(preset_of(&p, &g), None, "custom");
        assert_eq!(
            next_preset(&p, &g, 1).name,
            "ember",
            "custom steps to the first"
        );
        assert_eq!(next_preset(&p, &p[0].colors, 1).name, "mine");
        assert_eq!(next_preset(&p, &p[0].colors, -1).name, "btop", "wraps");
        let upper: Vec<String> = p[2].colors.iter().map(|c| c.to_uppercase()).collect();
        assert_eq!(preset_of(&p, &upper), Some("btop"), "case doesn't matter");
    }

    #[test]
    fn a_theme_missing_colors_gets_them_from_the_first() {
        let t = parse_themes(
            "[themes.a]\nborder = \"#111111\"\ntext = \"#222222\"\naccent = \"#333333\"\ngradient = [\"#444444\"]\n[themes.b]\nborder = \"#555555\"\naccent = \"nope\"\n",
        )
        .unwrap();
        assert_eq!(t[1].colors.border, "#555555");
        assert_eq!(t[1].colors.text, "#222222");
        assert_eq!(t[1].colors.accent, "#333333", "an invalid color too");
        assert_eq!(
            t[1].colors.gradient, ["#444444"; 3],
            "one color is three of it"
        );
        assert!(parse_themes("[themes\n").is_err());
        assert!(parse_themes("x = 1\n").unwrap().is_empty());
    }

    #[test]
    fn editing_a_slot_leaves_the_scheme() {
        let mut c = Colors::default();
        assert_eq!(c.scheme().map(|t| t.name.as_str()), Some("rammi"));
        c.set(ColorSlot::Text, (1, 2, 3));
        assert_eq!(c.get(ColorSlot::Text), Some((1, 2, 3)));
        assert!(c.scheme().is_none());
    }

    #[test]
    fn normalize_repairs_hand_edits() {
        let mut c = Colors {
            border: "pink".into(),
            gradient: vec!["#000000".into(), "#646464".into()],
            ..Colors::default()
        };
        c.normalize();
        assert_eq!(c.border, Colors::default().border);
        assert_eq!(c.gradient.len(), 3);
    }

    #[test]
    fn the_gradient_row_follows_the_stop_count_and_use_the_widgets_names() {
        let mut c = Colors::default();
        let stops = |c: &Colors| match ColorRow::Gradient.row(c, &NAMES).kind {
            crate::list::Kind::Gradient { stops, .. } => stops.len(),
            other => panic!("not a gradient row: {other:?}"),
        };
        assert_eq!(stops(&c), 3);
        ColorRow::GradientStops.change(&mut c, 1);
        assert_eq!(stops(&c), 5);
        assert_eq!(ColorRow::Gradient.value(&c), "custom");
        ColorRow::GradientStops.change(&mut c, 1);
        assert_eq!(stops(&c), 7);
        ColorRow::GradientStops.change(&mut c, 1);
        assert_eq!(stops(&c), 3, "wraps");
        assert_eq!(ColorSlot::Gradient(0).label(&c, &NAMES), "Bar bottom");
        assert_eq!(ColorRow::GradientStops.label(&c, &NAMES), "Bar colors");
        assert_eq!(ColorSlot::Accent.label(&c, &NAMES), "Volume");
    }

    #[test]
    fn a_color_the_widget_doesnt_name_has_no_rows() {
        let plain = Names {
            accent: None,
            alarm: None,
            gradient: None,
        };
        assert_eq!(color_rows(&plain).len(), 4);
        let accent_only = Names {
            accent: Some("Icons"),
            alarm: None,
            gradient: None,
        };
        let rows = color_rows(&accent_only);
        assert_eq!(rows.last(), Some(&ColorRow::Color(ColorSlot::Accent)));
        assert!(!rows.contains(&ColorRow::Gradient) && !rows.contains(&ColorRow::GradientStops));
    }

    #[test]
    fn the_gradient_is_one_row_of_swatches_and_its_preset() {
        let mut c = Colors::default();
        let rows: Vec<_> = color_rows(&NAMES)
            .iter()
            .map(|r| r.row(&c, &NAMES))
            .collect();
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Colors",
                "Scheme",
                "Border",
                "Text",
                "Volume",
                "Bar",
                "Bar colors"
            ]
        );
        assert!(rows[5].indent && !rows[0].indent);
        let crate::list::Kind::Gradient { value, stops } = &rows[5].kind else {
            panic!("{:?}", rows[5].kind);
        };
        assert_eq!(value, c.gradient_preset().unwrap());
        assert_eq!(stops[0], c.get(ColorSlot::Gradient(0)).unwrap());
        let bottom = ColorRow::Color(ColorSlot::Gradient(0));
        assert_eq!(bottom.label(&c, &NAMES), "Bar bottom", "the picker's title");
        bottom.set_color(&mut c, (1, 2, 3));
        assert_eq!(
            ColorRow::Gradient.value(&c),
            "custom",
            "a stop changed by hand"
        );
        ColorRow::Gradient.change(&mut c, 1);
        assert_ne!(
            ColorRow::Gradient.value(&c),
            "custom",
            "the arrows pick a preset"
        );
    }

    #[test]
    fn scheme_row_steps_and_shows_custom_after_edits() {
        let mut c = Colors::default();
        ColorRow::Scheme.change(&mut c, 1);
        assert_eq!(ColorRow::Scheme.value(&c), "dracula");
        ColorRow::Scheme.change(&mut c, -1);
        ColorRow::Scheme.change(&mut c, -1);
        assert_eq!(ColorRow::Scheme.value(&c), themes().last().unwrap().name);
        ColorRow::Color(ColorSlot::Text).set_color(&mut c, (1, 2, 3));
        assert_eq!(ColorRow::Scheme.value(&c), "custom");
        ColorRow::Scheme.change(&mut c, 1);
        assert_eq!(ColorRow::Scheme.value(&c), "rammi");
    }

    #[test]
    fn palette_starts_with_favorites_and_has_no_duplicates() {
        let p = palette();
        assert_eq!(p[0], (0xff, 0x40, 0xb6));
        let mut seen = p.clone();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), p.len());
        assert!(p.len() > 80);
        assert!(p.contains(&(0xbd, 0x93, 0xf9)), "scheme colors are offered");
    }

    #[test]
    fn an_editor_has_the_gradients_swatches_on_their_own_row() {
        let rows = editor_color_rows(&NAMES);
        let i = rows
            .iter()
            .position(|r| *r == ColorRow::GradientPreset)
            .unwrap();
        assert_eq!(
            rows[i..],
            [
                ColorRow::GradientPreset,
                ColorRow::GradientStops,
                ColorRow::GradientSwatches
            ]
        );
        let c = Colors::default();
        assert!(matches!(
            ColorRow::GradientPreset.row(&c, &NAMES).kind,
            crate::list::Kind::Value(_)
        ));
        let crate::list::Kind::Swatches(stops) = ColorRow::GradientSwatches.row(&c, &NAMES).kind
        else {
            panic!("swatches")
        };
        assert_eq!(stops.len(), c.gradient.len());
    }

    #[test]
    fn cycle_wraps() {
        assert_eq!(cycle(&[1, 2, 3], 3, 1), 1);
        assert_eq!(cycle(&[1, 2, 3], 1, -1), 3);
        assert_eq!(cycle(&[1, 2, 3], 9, 1), 1);
    }
}

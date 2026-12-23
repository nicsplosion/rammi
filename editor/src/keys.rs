//! The keys this panel sets, as data: where each lives in a file, what it can be, and how
//! ◀ ▶ steps it. The shared rows edit rammi.toml; a widget's rows edit its own file, where
//! a missing key means "the shared value" (`inherit`).

use toml_edit::Value;

use crate::files::{Doc, float};

/// One key a row edits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub label: &'static str,
    /// `None`: at the top of the file.
    pub table: Option<&'static str>,
    pub key: &'static str,
    pub kind: Kind,
    /// A running panel takes a change at once when told (rammi's `RELOAD_PANEL`); otherwise
    /// it shows once the widget restarts.
    pub live: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// `[colors] theme`: one of the themes; the first is the default.
    Theme,
    /// on, off, auto (rammi's `FrameMode`).
    Frame,
    /// A number stepped by `step` between `min` and `max`.
    Number {
        default: f64,
        min: f64,
        max: f64,
        step: f64,
    },
    /// An integer from a list; `0` is shown as `zero` ("auto", "off").
    Steps {
        default: i64,
        steps: &'static [i64],
        zero: &'static str,
    },
    /// rammi's `aberration`: the split, a number stepped like `Number` (0 is "off"), or a
    /// table whose `split` this edits, keeping its other keys.
    Aberration { max: f64, step: f64 },
    /// rammi's `shaders`, kitty's custom shaders: none, or one of `choices`. A list that is
    /// none of them shows as it is, and ◀ ▶ step from the first choice.
    Shaders { choices: &'static [&'static str] },
}

pub const THEME: Key = Key {
    label: "Theme",
    table: Some("colors"),
    key: "theme",
    kind: Kind::Theme,
    live: false,
};

pub const FRAME: Key = Key {
    label: "Frame",
    table: None,
    key: "frame",
    kind: Kind::Frame,
    live: false,
};

/// The shared `[panel]` keys a panel reads when it opens.
pub const PANEL: &[Key] = &[Key {
    label: "Font size",
    table: Some("panel"),
    key: "font_size",
    kind: Kind::Number {
        default: 10.0,
        min: 6.0,
        max: 32.0,
        step: 0.5,
    },
    live: false,
}];

/// The panel's look (rammi's `panel::LOOK_KEYS` but `blur`, which is left to the desktop),
/// in one list on purpose: the shared Pane group shows these, and so does each widget whose
/// pane is its own, so adding a key is a line here.
pub const PANE: &[Key] = &[
    Key {
        label: "Opacity",
        table: Some("panel"),
        key: "tint",
        kind: Kind::Number {
            default: 0.35,
            min: 0.0,
            max: 1.0,
            step: 0.05,
        },
        live: true,
    },
    Key {
        label: "Corners",
        table: Some("panel"),
        key: "corner_radius",
        kind: Kind::Number {
            default: 0.0,
            min: 0.0,
            max: 24.0,
            step: 1.0,
        },
        live: true,
    },
    Key {
        label: "Aberration",
        table: Some("panel"),
        key: "aberration",
        kind: Kind::Aberration {
            max: 8.0,
            step: 0.5,
        },
        live: true,
    },
    Key {
        label: "Shaders",
        table: Some("panel"),
        key: "shaders",
        kind: Kind::Shaders {
            // kitty's own that suit a whole panel (kitty's shaders/custom folder).
            choices: &[
                "bloom",
                "crt",
                "crt-blue",
                "tft",
                "negative",
                "underwater",
                "water",
            ],
        },
        live: true,
    },
];

/// `[panel] look`, rammi's switch between the shared look and a widget's own.
pub const LOOK_TABLE: &str = "panel";
pub const LOOK_KEY: &str = "look";
pub const OWN_LOOK: &str = "own";

pub const THREADS: Key = Key {
    label: "Threads",
    table: None,
    key: "threads",
    kind: Kind::Steps {
        default: 0,
        steps: &[0, 1, 2, 4, 8],
        zero: "auto",
    },
    live: false,
};

/// The shared rows, in order (the Pane group's are `PANE`).
pub fn shared() -> Vec<Key> {
    let mut v = vec![THEME, FRAME];
    v.extend_from_slice(PANEL);
    v.push(THREADS);
    v
}

/// A widget's own rows.
pub const OWN: &[Key] = &[THEME, FRAME];

const FRAMES: &[&str] = &["on", "corners", "off", "auto"];

/// What a widget's row shows for a key its file leaves out.
pub const SHARED_LABEL: &str = "shared";

impl Key {
    /// The value in `doc`, if it sets one; for `Aberration`, the split (also from a table).
    pub fn read(&self, doc: &Doc) -> Option<Value> {
        match self.kind {
            Kind::Aberration { .. } => {
                let item = doc.item(self.table, self.key)?;
                match item.as_value().and_then(number) {
                    Some(n) => Some(float(n)),
                    None => {
                        let split = item.as_table_like()?.get("split");
                        Some(
                            split
                                .and_then(|s| s.as_value())
                                .and_then(number)
                                .map_or(float(0.0), float),
                        )
                    }
                }
            }
            _ => doc.get(self.table, self.key).cloned(),
        }
    }

    /// Whether `doc` sets this key, in any form.
    pub fn is_set(&self, doc: &Doc) -> bool {
        doc.item(self.table, self.key).is_some()
    }

    /// The value shown for `v`: `None` is "shared" when `inherit`, else the default.
    pub fn show(&self, v: Option<&Value>, inherit: bool, themes: &[String]) -> String {
        let Some(v) = v else {
            return if inherit {
                SHARED_LABEL.into()
            } else {
                self.show(Some(&self.default(themes)), false, themes)
            };
        };
        match self.kind {
            Kind::Theme => v.as_str().unwrap_or("?").into(),
            Kind::Frame => match v.as_str() {
                // rammi's own label for auto.
                Some("auto") => "off in panes".into(),
                Some(s) => s.into(),
                None => "?".into(),
            },
            Kind::Number { .. } => match number(v) {
                Some(n) => short(n),
                None => "?".into(),
            },
            Kind::Steps { zero, .. } => match v.as_integer() {
                Some(0) => zero.into(),
                Some(n) => n.to_string(),
                None => "?".into(),
            },
            Kind::Aberration { .. } => match number(v) {
                Some(n) if n <= 0.0 => "off".into(),
                Some(n) => short(n),
                None => "?".into(),
            },
            Kind::Shaders { .. } => match v.as_array() {
                Some(a) if a.is_empty() => "none".into(),
                Some(a) => a
                    .iter()
                    .map(|s| s.as_str().unwrap_or("?"))
                    .collect::<Vec<_>>()
                    .join(" "),
                None => "?".into(),
            },
        }
    }

    pub fn default(&self, themes: &[String]) -> Value {
        match self.kind {
            Kind::Theme => themes.first().map_or("rammi", String::as_str).into(),
            Kind::Frame => FRAMES[0].into(),
            Kind::Number { default, .. } => float(default),
            Kind::Steps { default, .. } => default.into(),
            Kind::Aberration { .. } => float(0.0),
            Kind::Shaders { .. } => Value::Array(toml_edit::Array::new()),
        }
    }

    /// The value after ◀ (`dir` < 0) or ▶ from `v`. With `inherit`, "shared" (`None`)
    /// is the first choice before the others; numbers start from the default.
    pub fn step(
        &self,
        v: Option<&Value>,
        dir: i8,
        inherit: bool,
        themes: &[String],
    ) -> Option<Value> {
        match self.kind {
            Kind::Theme => {
                let names: Vec<Value> = themes.iter().map(|t| t.as_str().into()).collect();
                cycle(&names, v, dir, inherit, &self.default(themes))
            }
            Kind::Frame => {
                let names: Vec<Value> = FRAMES.iter().map(|&f| f.into()).collect();
                cycle(&names, v, dir, inherit, &self.default(themes))
            }
            Kind::Number { min, max, step, .. } => {
                let now = v
                    .and_then(number)
                    .unwrap_or_else(|| number(&self.default(themes)).unwrap_or(min));
                Some(float(grid_step(now, dir, step).clamp(min, max)))
            }
            Kind::Aberration { max, step } => {
                let now = v.and_then(number).unwrap_or(0.0);
                Some(float(grid_step(now, dir, step).clamp(0.0, max)))
            }
            Kind::Shaders { choices } => {
                let mut all = vec![Value::Array(toml_edit::Array::new())];
                all.extend(choices.iter().map(|c| {
                    let mut a = toml_edit::Array::new();
                    a.push(*c);
                    Value::Array(a)
                }));
                let names = |v: &Value| -> Option<Vec<String>> {
                    let a = v.as_array()?;
                    Some(
                        a.iter()
                            .map(|s| s.as_str().unwrap_or("").to_string())
                            .collect(),
                    )
                };
                let now = v.and_then(names).unwrap_or_default();
                let at = all
                    .iter()
                    .position(|a| names(a).as_ref() == Some(&now))
                    .unwrap_or(0) as isize;
                let n = all.len() as isize;
                Some(all[(at + dir.signum() as isize).rem_euclid(n) as usize].clone())
            }
            Kind::Steps { steps, default, .. } => {
                let now = v.and_then(Value::as_integer).unwrap_or(default);
                let next = if dir > 0 {
                    steps.iter().find(|&&s| s > now).or(steps.last())
                } else {
                    steps.iter().rev().find(|&&s| s < now).or(steps.first())
                };
                next.map(|&n| n.into())
            }
        }
    }

    /// Writes `v` into `doc`; `None` removes the key. An `Aberration` given as a table keeps
    /// it and sets its `split`.
    pub fn write(&self, doc: &mut Doc, v: Option<Value>) {
        match v {
            Some(v)
                if matches!(self.kind, Kind::Aberration { .. })
                    && doc.set_in_table(self.table, self.key, "split", v.clone()) => {}
            Some(v) => doc.set(self.table, self.key, v),
            None => doc.remove(self.table, self.key),
        }
    }
}

/// One `step` up or down from `now`, getting back on the grid first, so a hand-written
/// 0.33 steps to 0.35 or 0.3.
fn grid_step(now: f64, dir: i8, step: f64) -> f64 {
    let at = (now / step).round() * step;
    if (at - now).abs() > 1e-9 && (at - now).signum() == dir.signum() as f64 {
        at
    } else {
        at + dir.signum() as f64 * step
    }
}

fn number(v: &Value) -> Option<f64> {
    v.as_float().or_else(|| v.as_integer().map(|i| i as f64))
}

/// A number without trailing zeros: 10, 10.5, 0.35.
fn short(n: f64) -> String {
    let s = format!("{:.4}", (n * 10_000.0).round() / 10_000.0);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The next of `options` (wrapping), with `None` first when `inherit`. A value not in the
/// list (a theme since removed) counts as the first; a missing one, without `inherit`,
/// as `default`.
fn cycle(
    options: &[Value],
    v: Option<&Value>,
    dir: i8,
    inherit: bool,
    default: &Value,
) -> Option<Value> {
    let mut all: Vec<Option<&Value>> = Vec::new();
    if inherit {
        all.push(None);
    }
    all.extend(options.iter().map(Some));
    if all.is_empty() {
        return None;
    }
    let v = if inherit { v } else { v.or(Some(default)) };
    let same = |a: &Value, b: &Value| a.as_str().is_some() && a.as_str() == b.as_str();
    let at = all
        .iter()
        .position(|o| match (o, v) {
            (None, None) => true,
            (Some(a), Some(b)) => same(a, b),
            _ => false,
        })
        .unwrap_or(0) as isize;
    let n = all.len() as isize;
    let next = (at + dir.signum() as isize).rem_euclid(n) as usize;
    all[next].cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn themes() -> Vec<String> {
        vec!["rammi".into(), "nord".into(), "tokyo night".into()]
    }

    fn s(v: &Option<Value>) -> Option<String> {
        v.as_ref().map(|v| v.to_string().trim().to_string())
    }

    #[test]
    fn a_widget_theme_steps_through_shared_first() {
        let t = themes();
        let next = THEME.step(None, 1, true, &t);
        assert_eq!(s(&next), Some("\"rammi\"".into()));
        let back = THEME.step(next.as_ref(), -1, true, &t);
        assert!(back.is_none(), "back to shared");
        let last = THEME.step(None, -1, true, &t);
        assert_eq!(s(&last), Some("\"tokyo night\"".into()));
        assert_eq!(THEME.show(None, true, &t), "shared");
        assert_eq!(THEME.show(None, false, &t), "rammi");
    }

    #[test]
    fn the_shared_theme_never_becomes_shared() {
        let t = themes();
        let v: Value = "tokyo night".into();
        assert_eq!(
            s(&THEME.step(Some(&v), 1, false, &t)),
            Some("\"rammi\"".into())
        );
        assert_eq!(s(&THEME.step(None, 1, false, &t)), Some("\"nord\"".into()));
    }

    #[test]
    fn numbers_step_on_their_grid_within_bounds() {
        let tint = PANE[0];
        let t = themes();
        assert_eq!(tint.show(None, false, &t), "0.35");
        let up = tint.step(None, 1, false, &t);
        assert_eq!(s(&up), Some("0.4".into()));
        let odd: Value = 0.33.into();
        assert_eq!(s(&tint.step(Some(&odd), 1, false, &t)), Some("0.35".into()));
        let top: Value = 1.0.into();
        assert_eq!(s(&tint.step(Some(&top), 1, false, &t)), Some("1.0".into()));
        let font = PANEL[0];
        let ten: Value = 10.into();
        assert_eq!(s(&font.step(Some(&ten), -1, false, &t)), Some("9.5".into()));
    }

    #[test]
    fn threads_step_through_the_list_with_auto_at_zero() {
        let t = themes();
        assert_eq!(THREADS.show(None, false, &t), "auto");
        let one = THREADS.step(None, 1, false, &t);
        assert_eq!(s(&one), Some("1".into()));
        let three: Value = 3.into();
        assert_eq!(
            s(&THREADS.step(Some(&three), 1, false, &t)),
            Some("4".into())
        );
        assert_eq!(
            s(&THREADS.step(Some(&three), -1, false, &t)),
            Some("2".into())
        );
        let eight: Value = 8.into();
        assert_eq!(
            s(&THREADS.step(Some(&eight), 1, false, &t)),
            Some("8".into())
        );
    }

    #[test]
    fn frame_shows_rammis_labels() {
        let t = themes();
        let auto: Value = "auto".into();
        assert_eq!(FRAME.show(Some(&auto), true, &t), "off in panes");
        assert_eq!(FRAME.show(None, true, &t), "shared");
        assert_eq!(s(&FRAME.step(None, 1, true, &t)), Some("\"on\"".into()));
        let on: Value = "on".into();
        assert_eq!(
            s(&FRAME.step(Some(&on), 1, true, &t)),
            Some("\"corners\"".into())
        );
    }

    fn pane(label: &str) -> Key {
        *PANE.iter().find(|k| k.label == label).unwrap()
    }

    #[test]
    fn aberration_edits_a_number_or_a_tables_split() {
        let dir = crate::files::tests::scratch("aberration");
        let t = themes();
        let ab = pane("Aberration");
        let path = dir.join("a.toml");
        std::fs::write(&path, "[panel]\naberration = 2\n").unwrap();
        let mut d = Doc::load(&path).unwrap();
        assert_eq!(ab.show(ab.read(&d).as_ref(), false, &t), "2");
        let up = ab.step(ab.read(&d).as_ref(), 1, false, &t);
        ab.write(&mut d, up);
        assert_eq!(d.doc.to_string(), "[panel]\naberration = 2.5\n");
        let table = "[panel]\nx = 1\n\n[panel.aberration]\nsplit = 1\nangle = 90 # up\n";
        std::fs::write(&path, table).unwrap();
        let mut d = Doc::load(&path).unwrap();
        assert!(ab.is_set(&d));
        assert_eq!(ab.show(ab.read(&d).as_ref(), false, &t), "1");
        let down = ab.step(ab.read(&d).as_ref(), -1, false, &t);
        ab.write(&mut d, down);
        assert_eq!(
            d.doc.to_string(),
            table.replace("split = 1", "split = 0.5"),
            "the table and its other keys stay"
        );
        assert_eq!(ab.show(Some(&float(0.0)), false, &t), "off");
    }

    #[test]
    fn shaders_step_through_none_and_kittys() {
        let t = themes();
        let sh = pane("Shaders");
        assert_eq!(sh.show(None, false, &t), "none");
        let bloom = sh.step(None, 1, false, &t);
        assert_eq!(s(&bloom), Some("[\"bloom\"]".into()));
        assert_eq!(sh.show(bloom.as_ref(), false, &t), "bloom");
        let back = sh.step(bloom.as_ref(), -1, false, &t);
        assert_eq!(sh.show(back.as_ref(), false, &t), "none");
        let last = sh.step(None, -1, false, &t);
        assert_eq!(sh.show(last.as_ref(), false, &t), "water");
        let mine: Value = Value::Array(["bloom", "/x/my.slang"].into_iter().collect());
        assert_eq!(sh.show(Some(&mine), false, &t), "bloom /x/my.slang");
    }

    #[test]
    fn the_pane_keys_are_rammis_look_keys_but_blur() {
        // Blur is left to the desktop (KDE's own blur setting decides strength and shape).
        let mine: Vec<&str> = PANE.iter().map(|k| k.key).collect();
        let rammis: Vec<&str> = rammi::panel::LOOK_KEYS
            .iter()
            .copied()
            .filter(|&k| k != "blur")
            .collect();
        assert_eq!(mine, rammis);
        assert!(PANE.iter().all(|k| k.table == Some(LOOK_TABLE)));
    }
}

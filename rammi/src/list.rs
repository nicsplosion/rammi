//! The settings list: a label on the left, and on the right a value cycled with ◀ ▶,
//! a color swatch, or an action button. Scrolls with ▲ ▼ in the right edge.
//!
//!   │ Wheel step                   ◀     5%      ▶  ▲
//!   │ Colors                                        │
//!   │   Border                     ◀     ███     ▶  │
//!   │   Bar               █████████◀    fire     ▶  ▼
//!
//! Keys: `key` moves a selection (↑ ↓, Home, End) and turns ← → Enter Space into the same
//! `Hit`s a click gives (on a gradient, Enter and 1-9 open a stop's picker);
//! `draw_selected` shows the selection and scrolls to it.

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use unicode_width::UnicodeWidthStr;

use crate::color::{self, Rgb};
use crate::frame::{Styles, accept_cancel, cut};
use crate::textfield::TextField;

/// Width of the value column, between ◀ and ▶.
pub const VALUE_W: usize = 13;
/// A color setting's value in the list, and each stop of a gradient's.
pub const SWATCH: &str = "███";
/// The most stops a gradient has (`colors::GRADIENT_STOPS`).
pub const MAX_STOPS: usize = 7;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Heading,
    /// A value cycled with ◀ ▶.
    Value(String),
    /// A color swatch with ◀ ▶; clicking the swatch opens the picker.
    Color(Rgb),
    /// A gradient: its stops' swatches side by side before ◀ `value` ▶ (the preset, cycled
    /// with the arrows); clicking a swatch opens that stop's picker.
    Gradient {
        value: String,
        stops: Vec<Rgb>,
    },
    /// A gradient's stops as a row of swatches of their own, from the value column; clicking
    /// one opens that stop's picker (`Hit::PickStop`). The room kept beside it is for
    /// `MAX_STOPS`, so the layout doesn't move as stops come and go.
    Swatches(Vec<Rgb>),
    /// A button; not clickable when `enabled` is false.
    Action {
        text: String,
        enabled: bool,
    },
    /// Shown, but not changed here.
    Info(String),
    /// One of a list of things: its label is the button (`Hit::Act`), and with `remove` a
    /// second button (that text, e.g. ✕) follows in the controls' column (`Hit::Remove`).
    Entry {
        remove: Option<String>,
    },
    /// A line of soft text across the row, for notes under the rows. Its length doesn't
    /// move the controls' column.
    Note,
    /// Text; clicking it starts editing (the app then passes the row as `Editing`).
    Text(String),
    /// Text being edited, with ✔ ✖. The field takes the row from after the label.
    Editing(TextField),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: String,
    /// Under a heading.
    pub indent: bool,
    /// Shown because of the row above it (an option of that row's choice): a level deeper.
    pub child: bool,
    pub kind: Kind,
}

impl Row {
    /// The row as a child of the one above it.
    pub fn child(mut self) -> Row {
        self.child = true;
        self
    }
}

/// What a click on a row does; `usize` is the row's index in the list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    Step(usize, i8),
    Pick(usize),
    /// Stop `.1` of the gradient on row `.0`.
    PickStop(usize, usize),
    Act(usize),
    /// The second button of an `Entry`.
    Remove(usize),
    Edit(usize),
    Submit(usize),
    Cancel(usize),
}

impl Hit {
    /// The same for a row `by` further down: a part of a list drawn on its own.
    pub fn offset(self, by: usize) -> Hit {
        match self {
            Hit::Step(n, d) => Hit::Step(n + by, d),
            Hit::Pick(n) => Hit::Pick(n + by),
            Hit::PickStop(n, i) => Hit::PickStop(n + by, i),
            Hit::Act(n) => Hit::Act(n + by),
            Hit::Remove(n) => Hit::Remove(n + by),
            Hit::Edit(n) => Hit::Edit(n + by),
            Hit::Submit(n) => Hit::Submit(n + by),
            Hit::Cancel(n) => Hit::Cancel(n + by),
        }
    }
}

/// The narrowest a column of rows can be (`columns`).
pub const MIN_COLUMN: u16 = 40;

/// `rows` as groups to lay out side by side: the rows before the first top-level heading,
/// then each such heading with the rows under it, as ranges of `rows`. `None` when there
/// are fewer than two groups.
pub fn groups(rows: &[Row]) -> Option<(std::ops::Range<usize>, Vec<std::ops::Range<usize>>)> {
    let starts: Vec<usize> = (0..rows.len())
        .filter(|&n| rows[n].kind == Kind::Heading && !rows[n].indent)
        .collect();
    if starts.len() < 2 {
        return None;
    }
    let ends = starts.iter().skip(1).copied().chain([rows.len()]);
    let groups = starts.iter().zip(ends).map(|(a, b)| *a..b).collect();
    Some((0..starts[0], groups))
}

/// Draws `rows` as `groups` gives them, in up to `columns` columns: the leading rows across
/// the top, then the groups side by side, each as wide as the others, in as many bands as
/// it takes. Returns the clickable areas, and the room left under the last band. `None`
/// (nothing drawn) when the rows don't group, a column would be under `MIN_COLUMN`, or
/// they don't all fit: the caller then draws them as one list.
pub fn draw_columns(
    buf: &mut Buffer,
    inside: Rect,
    rows: &[Row],
    columns: u16,
    selected: Option<usize>,
    s: &Styles,
) -> Option<(Vec<(Rect, Hit)>, Rect)> {
    let (lead, groups) = groups(rows)?;
    let columns = columns.min(groups.len() as u16);
    let width = inside.width / columns.max(1);
    if columns < 2 || width < MIN_COLUMN {
        return None;
    }
    let bands: Vec<&[std::ops::Range<usize>]> = groups.chunks(columns as usize).collect();
    let tall = |band: &[std::ops::Range<usize>]| band.iter().map(|g| g.len()).max().unwrap_or(0);
    let height = lead.len() + bands.iter().map(|b| tall(b) + 1).sum::<usize>();
    if height > inside.height as usize {
        return None;
    }
    let mut hits = Vec::new();
    let mut part = |buf: &mut Buffer, area: Rect, range: std::ops::Range<usize>| {
        let local = selected.and_then(|n| n.checked_sub(range.start));
        let local = local.filter(|n| *n < range.len());
        let edge = area.right().saturating_sub(1);
        let base = range.start;
        let drawn = draw_selected(buf, area, edge, &rows[range], &mut 0, local, s);
        hits.extend(drawn.into_iter().map(|(r, h)| (r, h.offset(base))));
    };
    let mut y = inside.y;
    part(
        buf,
        Rect::new(inside.x, y, inside.width, lead.len() as u16),
        lead.clone(),
    );
    y += lead.len() as u16;
    for band in bands {
        let h = tall(band) as u16;
        for (k, group) in band.iter().enumerate() {
            let area = Rect::new(inside.x + k as u16 * width, y, width, h);
            part(buf, area, group.clone());
        }
        y += h + 1;
    }
    let rest = Rect::new(inside.x, y, inside.width, inside.bottom().saturating_sub(y));
    Some((hits, rest))
}

impl Row {
    /// Can be selected with the keyboard.
    pub fn selectable(&self) -> bool {
        match &self.kind {
            Kind::Heading | Kind::Info(_) | Kind::Note => false,
            Kind::Action { enabled, .. } => *enabled,
            _ => true,
        }
    }
}

/// Handles a key for the list: moves `selected` or returns what the key does to the
/// selected row. The first ↑ ↓ selects the first row. Keys it doesn't use return `None`
/// and leave `selected` alone.
pub fn key(rows: &[Row], selected: &mut Option<usize>, key: KeyEvent) -> Option<Hit> {
    if key.kind == KeyEventKind::Release {
        return None;
    }
    let ok = |i: &usize| rows.get(*i).is_some_and(Row::selectable);
    let first = || (0..rows.len()).find(ok);
    let last = || (0..rows.len()).rev().find(ok);
    let current = selected.filter(ok);
    match key.code {
        KeyCode::Down | KeyCode::Char('j') => {
            *selected = match current {
                Some(n) => (n + 1..rows.len()).find(ok).or(Some(n)),
                None => first(),
            };
            None
        }
        KeyCode::Up | KeyCode::Char('k') => {
            *selected = match current {
                Some(n) => (0..n).rev().find(ok).or(Some(n)),
                None => first(),
            };
            None
        }
        KeyCode::Home => {
            *selected = first();
            None
        }
        KeyCode::End => {
            *selected = last();
            None
        }
        KeyCode::Left | KeyCode::Right | KeyCode::Char('h') | KeyCode::Char('l') => {
            let n = current?;
            let dir = if matches!(key.code, KeyCode::Left | KeyCode::Char('h')) {
                -1
            } else {
                1
            };
            matches!(
                rows[n].kind,
                Kind::Value(_) | Kind::Color(_) | Kind::Gradient { .. }
            )
            .then_some(Hit::Step(n, dir))
        }
        KeyCode::Enter | KeyCode::Char(' ') => {
            let n = current?;
            match rows[n].kind {
                Kind::Value(_) => Some(Hit::Step(n, 1)),
                Kind::Color(_) => Some(Hit::Pick(n)),
                Kind::Gradient { .. } | Kind::Swatches(_) => Some(Hit::PickStop(n, 0)),
                Kind::Action { .. } | Kind::Entry { .. } => Some(Hit::Act(n)),
                Kind::Text(_) => Some(Hit::Edit(n)),
                _ => None,
            }
        }
        KeyCode::Delete | KeyCode::Backspace => {
            let n = current?;
            matches!(rows[n].kind, Kind::Entry { remove: Some(_) }).then_some(Hit::Remove(n))
        }
        KeyCode::Char(c @ '1'..='9') => {
            let n = current?;
            let (Kind::Gradient { stops, .. } | Kind::Swatches(stops)) = &rows[n].kind else {
                return None;
            };
            let i = c as usize - '1' as usize;
            (i < stops.len()).then_some(Hit::PickStop(n, i))
        }
        _ => None,
    }
}

/// Where a gradient's swatches start: a column after its ▶, with ◀ at `x`.
fn stops_x(x: u16) -> u16 {
    x + VALUE_W as u16 + 5
}

/// Columns between the widest label and the controls.
const LABEL_GAP: u16 = 3;

/// Draws `rows` into `inside`, starting `scroll` rows down (clamped to what fits), with
/// scroll arrows in the column at `edge`. Returns the clickable areas.
pub fn draw(
    buf: &mut Buffer,
    inside: Rect,
    edge: u16,
    rows: &[Row],
    scroll: &mut usize,
    s: &Styles,
) -> Vec<(Rect, Hit)> {
    draw_selected(buf, inside, edge, rows, scroll, None, s)
}

/// `draw` with the `selected` row's label shown reversed, scrolled so it is visible.
pub fn draw_selected(
    buf: &mut Buffer,
    inside: Rect,
    edge: u16,
    rows: &[Row],
    scroll: &mut usize,
    selected: Option<usize>,
    s: &Styles,
) -> Vec<(Rect, Hit)> {
    let mut hits = Vec::new();
    let visible = inside.height as usize;
    if let Some(n) = selected.filter(|n| *n < rows.len()) {
        if n < *scroll {
            *scroll = n;
        } else if visible > 0 && n >= *scroll + visible {
            *scroll = n + 1 - visible;
        }
    }
    *scroll = (*scroll).min(rows.len().saturating_sub(visible));
    let indents = indents(rows);
    let x = value_x(inside, rows, &indents);
    for (n, row) in rows.iter().enumerate().skip(*scroll).take(visible) {
        let y = inside.y + (n - *scroll) as u16;
        let indent = indents[n];
        if row.kind == Kind::Heading {
            buf.set_string(inside.x + indent, y, &row.label, s.text);
            continue;
        }
        if row.kind == Kind::Note {
            let room = inside.right().saturating_sub(inside.x + indent);
            buf.set_string(inside.x + indent, y, cut(&row.label, room as usize), s.soft);
            continue;
        }
        let entry = matches!(row.kind, Kind::Entry { .. });
        let label = if selected == Some(n) {
            s.text.add_modifier(Modifier::REVERSED)
        } else if entry {
            s.value
        } else {
            s.plain
        };
        // A label too long for the column gives way to the controls.
        let room = x.saturating_sub(inside.x + indent + 2);
        let text = cut(&row.label, room as usize);
        buf.set_string(inside.x + indent, y, &text, label);
        if entry {
            let w = text.width() as u16;
            hits.push((Rect::new(inside.x + indent, y, w, 1), Hit::Act(n)));
        }
        match &row.kind {
            Kind::Text(text) => {
                let shown = if text.is_empty() {
                    "[ set… ]".to_string()
                } else {
                    cut(text, VALUE_W + 4)
                };
                let style = if text.is_empty() { s.plain } else { s.value };
                let w = shown.width() as u16;
                buf.set_string(x, y, &shown, style);
                hits.push((Rect::new(x, y, w, 1), Hit::Edit(n)));
            }
            Kind::Editing(field) => {
                let (accept, cancel) = accept_cancel(buf, inside.right(), y);
                let area = Rect::new(x, y, accept.x.saturating_sub(x + 1), 1);
                field.draw(buf, area, s.value, Some(("click, then type", s.soft)));
                hits.push((accept, Hit::Submit(n)));
                hits.push((cancel, Hit::Cancel(n)));
            }
            Kind::Heading | Kind::Note => {}
            Kind::Entry { remove } => {
                if let Some(text) = remove {
                    buf.set_string(x, y, text, s.plain);
                    hits.push((Rect::new(x, y, text.width() as u16, 1), Hit::Remove(n)));
                }
            }
            Kind::Action { text, enabled } => {
                let w = text.width() as u16;
                let style = if *enabled { s.value } else { s.plain };
                buf.set_string(x, y, text, style);
                if *enabled {
                    hits.push((Rect::new(x, y, w, 1), Hit::Act(n)));
                }
            }
            Kind::Info(text) => {
                let text = cut(text, VALUE_W + 4);
                buf.set_string(x, y, &text, s.plain);
            }
            Kind::Value(value) => {
                arrows(buf, x, y, s);
                let value = format!("{:^VALUE_W$}", cut(value, VALUE_W));
                buf.set_string(x + 2, y, &value, s.value);
                hits.push((Rect::new(x, y, 2, 1), Hit::Step(n, -1)));
                hits.push((Rect::new(x + 2, y, VALUE_W as u16 + 3, 1), Hit::Step(n, 1)));
            }
            Kind::Gradient { value, stops } => {
                arrows(buf, x, y, s);
                let value = format!("{:^VALUE_W$}", cut(value, VALUE_W));
                buf.set_string(x + 2, y, &value, s.value);
                hits.push((Rect::new(x, y, 2, 1), Hit::Step(n, -1)));
                hits.push((Rect::new(x + 2, y, VALUE_W as u16 + 3, 1), Hit::Step(n, 1)));
                let w = SWATCH.width() as u16;
                let sx = stops_x(x);
                for (i, c) in stops.iter().enumerate() {
                    let at = sx + i as u16 * w;
                    let style = ratatui::style::Style::new().fg(color::color(*c));
                    buf.set_string(at, y, SWATCH, style);
                    hits.push((Rect::new(at, y, w, 1), Hit::PickStop(n, i)));
                }
            }
            Kind::Swatches(stops) => {
                let w = SWATCH.width() as u16;
                for (i, c) in stops.iter().enumerate() {
                    let at = x + i as u16 * w;
                    let style = ratatui::style::Style::new().fg(color::color(*c));
                    buf.set_string(at, y, SWATCH, style);
                    hits.push((Rect::new(at, y, w, 1), Hit::PickStop(n, i)));
                }
            }
            Kind::Color(c) => {
                arrows(buf, x, y, s);
                let sx = x + 2 + ((VALUE_W - SWATCH.width()) / 2) as u16;
                buf.set_string(
                    sx,
                    y,
                    SWATCH,
                    ratatui::style::Style::new().fg(color::color(*c)),
                );
                hits.push((Rect::new(x, y, 2, 1), Hit::Step(n, -1)));
                hits.push((Rect::new(x + 2, y, VALUE_W as u16 + 1, 1), Hit::Pick(n)));
                hits.push((Rect::new(x + 3 + VALUE_W as u16, y, 2, 1), Hit::Step(n, 1)));
            }
        }
    }
    if *scroll > 0 {
        buf.set_string(edge, inside.y, "▲", s.text);
    }
    if *scroll + visible < rows.len() {
        buf.set_string(edge, inside.bottom().saturating_sub(1), "▼", s.text);
    }
    hits
}

/// The controls' column (◀, a text value, a button): `LABEL_GAP` after the widest label of
/// all `rows` (not just the visible ones, so it doesn't move while scrolling), or as far
/// right as a ◀ value ▶ still fits when the labels are too wide for that.
fn value_x(inside: Rect, rows: &[Row], indents: &[u16]) -> u16 {
    let widest = rows
        .iter()
        .zip(indents)
        .filter(|(r, _)| !matches!(r.kind, Kind::Heading | Kind::Note))
        .map(|(r, i)| i + r.label.width() as u16)
        .max()
        .unwrap_or(0);
    let latest = inside.right().saturating_sub(VALUE_W as u16 + 5);
    (inside.x + widest + LABEL_GAP).min(latest)
}

/// Each row's label offset from the left. An indented heading opens a subgroup: the
/// indented rows after it go one level deeper, until the next heading or a row that isn't
/// indented. A child row goes a level deeper than it otherwise would.
fn indents(rows: &[Row]) -> Vec<u16> {
    let mut in_sub = false;
    rows.iter()
        .map(|row| {
            if row.kind == Kind::Heading {
                in_sub = row.indent;
                return if row.indent { 3 } else { 1 };
            }
            if !row.indent {
                in_sub = false;
                return if row.child { 3 } else { 1 };
            }
            let own = if in_sub { 5 } else { 3 };
            if row.child { own + 2 } else { own }
        })
        .collect()
}

/// The empty right of a list drawn into `inside` from row `scroll`: after the controls (and
/// a gradient's swatches), two columns clear of them and of the frame, the full height. `None` while a row is
/// being edited (its field takes the room) or when less than 12 columns by 3 rows is left.
pub fn free_area(inside: Rect, rows: &[Row], scroll: usize) -> Option<Rect> {
    let indents = indents(rows);
    let x = value_x(inside, rows, &indents);
    let mut left = x + VALUE_W as u16 + 4;
    for row in rows.iter().skip(scroll).take(inside.height as usize) {
        match &row.kind {
            Kind::Editing(_) => return None,
            Kind::Gradient { stops, .. } => {
                left = left.max(stops_x(x) + (SWATCH.width() * stops.len()) as u16);
            }
            Kind::Swatches(_) => {
                left = left.max(x + (SWATCH.width() * MAX_STOPS) as u16);
            }
            _ => {}
        }
    }
    let left = left + 2;
    let width = inside.right().saturating_sub(left + 2);
    (width >= 12 && inside.height >= 3).then(|| Rect::new(left, inside.y, width, inside.height))
}

fn arrows(buf: &mut Buffer, x: u16, y: u16, s: &Styles) {
    buf.set_string(x, y, "◀", s.text);
    buf.set_string(x + 3 + VALUE_W as u16, y, "▶", s.text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyModifiers;

    fn k(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn rows() -> Vec<Row> {
        let row = |label: &str, kind| Row {
            label: label.into(),
            indent: false,
            child: false,
            kind,
        };
        vec![
            row(
                "Position",
                Kind::Action {
                    text: "panel only".into(),
                    enabled: false,
                },
            ),
            row("Size", Kind::Value("medium".into())),
            row("Clock", Kind::Heading),
            row("Location", Kind::Text("Los Angeles".into())),
            row("Note", Kind::Info("x".into())),
            row("Border", Kind::Color((1, 2, 3))),
        ]
    }

    #[test]
    fn arrows_skip_rows_that_cant_be_selected() {
        let r = rows();
        let mut sel = None;
        assert_eq!(key(&r, &mut sel, k(KeyCode::Down)), None);
        assert_eq!(sel, Some(1));
        key(&r, &mut sel, k(KeyCode::Down));
        assert_eq!(sel, Some(3));
        key(&r, &mut sel, k(KeyCode::Down));
        assert_eq!(sel, Some(5));
        key(&r, &mut sel, k(KeyCode::Down));
        assert_eq!(sel, Some(5), "stays on the last row");
        key(&r, &mut sel, k(KeyCode::Up));
        assert_eq!(sel, Some(3));
        key(&r, &mut sel, k(KeyCode::Home));
        assert_eq!(sel, Some(1));
        key(&r, &mut sel, k(KeyCode::End));
        assert_eq!(sel, Some(5));
    }

    #[test]
    fn keys_act_like_clicks() {
        let r = rows();
        let mut sel = Some(1);
        assert_eq!(key(&r, &mut sel, k(KeyCode::Left)), Some(Hit::Step(1, -1)));
        assert_eq!(key(&r, &mut sel, k(KeyCode::Enter)), Some(Hit::Step(1, 1)));
        sel = Some(3);
        assert_eq!(key(&r, &mut sel, k(KeyCode::Enter)), Some(Hit::Edit(3)));
        assert_eq!(key(&r, &mut sel, k(KeyCode::Right)), None);
        sel = Some(5);
        assert_eq!(key(&r, &mut sel, k(KeyCode::Char(' '))), Some(Hit::Pick(5)));
        assert_eq!(key(&r, &mut sel, k(KeyCode::Right)), Some(Hit::Step(5, 1)));
        assert_eq!(key(&r, &mut sel, k(KeyCode::Esc)), None);
    }

    #[test]
    fn the_selection_scrolls_into_view() {
        let r = rows();
        let mut buf = Buffer::empty(Rect::new(0, 0, 40, 2));
        let s = Styles::new(&crate::colors::Colors::default().resolve());
        let mut scroll = 0;
        let area = buf.area;
        draw_selected(&mut buf, area, 39, &r, &mut scroll, Some(5), &s);
        assert_eq!(scroll, 4);
        let label = &buf[(1, 1)];
        assert_eq!(label.symbol(), "B");
        assert!(label.modifier.contains(Modifier::REVERSED));
        let area = buf.area;
        draw_selected(&mut buf, area, 39, &r, &mut scroll, Some(1), &s);
        assert_eq!(scroll, 1);
    }

    #[test]
    fn a_gradient_is_its_preset_then_swatches_and_each_swatch_picks_its_stop() {
        let stops = vec![(255, 0, 0), (0, 255, 0), (0, 0, 255)];
        let r = vec![Row {
            label: "A long gradient name".into(),
            indent: true,
            child: false,
            kind: Kind::Gradient {
                value: "fire".into(),
                stops: stops.clone(),
            },
        }];
        let mut buf = Buffer::empty(Rect::new(0, 0, 60, 1));
        let s = Styles::new(&crate::colors::Colors::default().resolve());
        let area = buf.area;
        let hits = draw(&mut buf, area, 59, &r, &mut 0, &s);
        let text: String = (0..60).map(|x| buf[(x, 0)].symbol()).collect();
        let arrow = text.chars().position(|c| c == '◀').unwrap() as u16;
        assert_eq!(
            arrow,
            3 + 20 + LABEL_GAP,
            "three columns after the label: {text}"
        );
        assert!(text.contains("fire") && !text.contains('…'), "{text}");
        let after = text.chars().position(|c| c == '▶').unwrap() as u16;
        // Three swatches of three cells, a column after ▶.
        let first = after + 2;
        assert_eq!(
            buf[(after + 1, 0)].symbol(),
            " ",
            "a gap before the swatches"
        );
        for (i, rgb) in stops.iter().enumerate() {
            let x = first + 3 * i as u16;
            assert_eq!(buf[(x, 0)].fg, color::color(*rgb), "stop {i}");
            let hit = hits.iter().find(|(a, _)| a.contains((x + 1, 0).into()));
            assert_eq!(hit.map(|h| h.1), Some(Hit::PickStop(0, i)));
        }

        let mut sel = Some(0);
        assert_eq!(key(&r, &mut sel, k(KeyCode::Right)), Some(Hit::Step(0, 1)));
        assert_eq!(
            key(&r, &mut sel, k(KeyCode::Enter)),
            Some(Hit::PickStop(0, 0))
        );
        assert_eq!(
            key(&r, &mut sel, k(KeyCode::Char('3'))),
            Some(Hit::PickStop(0, 2))
        );
        assert_eq!(
            key(&r, &mut sel, k(KeyCode::Char('4'))),
            None,
            "only three stops"
        );
    }

    #[test]
    fn an_entrys_label_is_its_button_with_a_second_one_to_remove_it() {
        let row = |label: &str, kind| Row {
            label: label.into(),
            indent: false,
            child: false,
            kind,
        };
        let rows = vec![
            row(
                "● clock",
                Kind::Entry {
                    remove: Some("✕".into()),
                },
            ),
            row(
                "a note far longer than any label, which moves nothing",
                Kind::Note,
            ),
        ];
        let inside = Rect::new(1, 1, 60, 4);
        let mut buf = Buffer::empty(Rect::new(0, 0, 62, 6));
        let s = Styles::new(&crate::colors::Colors::default().resolve());
        let hits = draw(&mut buf, inside, 61, &rows, &mut 0, &s);
        let x = value_x(inside, &rows, &indents(&rows));
        assert_eq!(x, 1 + 1 + 7 + LABEL_GAP, "the note's length doesn't count");
        assert_eq!(
            hits,
            [
                (Rect::new(2, 1, 7, 1), Hit::Act(0)),
                (Rect::new(x, 1, 1, 1), Hit::Remove(0)),
            ]
        );
        let mut sel = Some(0);
        assert_eq!(key(&rows, &mut sel, k(KeyCode::Enter)), Some(Hit::Act(0)));
        assert_eq!(
            key(&rows, &mut sel, k(KeyCode::Delete)),
            Some(Hit::Remove(0))
        );
        key(&rows, &mut sel, k(KeyCode::Down));
        assert_eq!(sel, Some(0), "a note is never selected");
    }

    #[test]
    fn groups_sit_side_by_side_where_there_is_the_width() {
        let row = |label: &str, indent: bool, kind| Row {
            label: label.into(),
            indent,
            child: false,
            kind,
        };
        let rows = vec![
            row(
                "Back",
                false,
                Kind::Action {
                    text: "[ back ]".into(),
                    enabled: true,
                },
            ),
            row("One", false, Kind::Heading),
            row("A", true, Kind::Value("x".into())),
            row("B", true, Kind::Value("y".into())),
            row("Two", false, Kind::Heading),
            row(
                "C",
                true,
                Kind::Action {
                    text: "[ go ]".into(),
                    enabled: true,
                },
            ),
        ];
        let s = Styles::new(&crate::colors::Colors::default().resolve());
        let inside = Rect::new(1, 1, 2 * MIN_COLUMN, 10);
        let mut buf = Buffer::empty(Rect::new(0, 0, 2 * MIN_COLUMN + 2, 12));
        let (hits, rest) = draw_columns(&mut buf, inside, &rows, 3, None, &s).unwrap();
        // The leading row on top, both groups under it on one line, the rest below them.
        let at = |h: Hit| hits.iter().find(|(_, x)| *x == h).map(|(r, _)| *r).unwrap();
        assert_eq!(at(Hit::Act(0)).y, 1);
        assert_eq!(at(Hit::Step(2, 1)).y, 3);
        let go = at(Hit::Act(5));
        assert_eq!(go.y, 3, "the second group starts level with the first");
        assert!(go.x > 1 + MIN_COLUMN, "in the second column: {go:?}");
        assert_eq!(rest, Rect::new(1, 6, 2 * MIN_COLUMN, 5));
        // Too narrow for two columns, or one group only: one list, as before.
        let narrow = Rect::new(1, 1, 2 * MIN_COLUMN - 1, 10);
        assert!(draw_columns(&mut buf, narrow, &rows, 3, None, &s).is_none());
        assert!(draw_columns(&mut buf, inside, &rows[..4], 3, None, &s).is_none());
    }

    #[test]
    fn controls_follow_the_widest_label_and_the_free_area_is_right_of_them() {
        let row = |label: &str, kind| Row {
            label: label.into(),
            indent: false,
            child: false,
            kind,
        };
        let inside = Rect::new(1, 1, 80, 8);
        let mut rows = vec![
            row("Shape", Kind::Value("plane".into())),
            row("Brightness", Kind::Value("100%".into())),
        ];
        // "Brightness" ends at 1 + 1 + 10; the controls start LABEL_GAP after it.
        let x = value_x(inside, &rows, &indents(&rows));
        assert_eq!(x, 1 + 1 + 10 + LABEL_GAP);
        let left = x + VALUE_W as u16 + 4 + 2;
        assert_eq!(
            free_area(inside, &rows, 0),
            Some(Rect::new(left, 1, inside.right() - left - 2, 8))
        );
        rows.push(Row {
            label: "Gradient".into(),
            indent: false,
            child: false,
            kind: Kind::Gradient {
                value: "custom".into(),
                stops: vec![(0, 0, 0); 5],
            },
        });
        let a = free_area(inside, &rows, 0).unwrap();
        assert_eq!(a.x, stops_x(x) + 15 + 2, "swatches bound it");
        assert_eq!(
            free_area(Rect::new(1, 1, 34, 8), &rows, 0),
            None,
            "too narrow"
        );
        let narrow = Rect::new(0, 0, 24, 4);
        assert_eq!(
            value_x(narrow, &rows, &indents(&rows)),
            24 - VALUE_W as u16 - 5,
            "long labels: as far right as the control fits"
        );
        rows.push(row("Name", Kind::Editing(TextField::of("x"))));
        assert_eq!(
            free_area(inside, &rows, 0),
            None,
            "a field takes the middle"
        );
    }
}

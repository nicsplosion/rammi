//! What every box's widget shares: the `rammi::shell::Widget` plumbing that just points at
//! the config, the frame with its title and readings, and small settings-row helpers.

use rammi::colors::Resolved;
use rammi::frame::{Styles, cut};
use rammi::list::{Kind, Row};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use unicode_width::UnicodeWidthStr;

use crate::edge;

/// The `Widget` methods that only read or write `self.config` (a `crate::config::Config`)
/// and `self.every` (the sampling timer), for a widget with no messages or actions: rammi's
/// `config_plumbing!` plus the preset size, no messages and the timer's wake.
macro_rules! config_plumbing {
    () => {
        crate::common::config_plumbing!(no_wake);

        fn wake(&self) -> Option<std::time::Instant> {
            Some(self.every.next())
        }
    };
    // For a widget with its own `wake` (the cpu box's 3d view runs at a frame rate).
    (no_wake) => {
        rammi::config_plumbing!();

        fn panel_size(&self) -> Option<(u32, u32)> {
            Some(self.config.panel_px())
        }

        fn resize(&self) -> Option<rammi::panel::Resize> {
            self.config.resize()
        }

        fn handle(&mut self, _: (), _: &mut rammi::shell::Cx) {}

        fn act(&mut self, _: (), _: rammi::shell::Click, _: &mut rammi::shell::Cx) {}

        fn readout(&self) -> Option<String> {
            Some(crate::common::timecode(std::time::Instant::now()))
        }
    };
}
pub(crate) use config_plumbing;

/// When the box started, for its readout.
static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// The readout under Frame: how long the box has run, `T+01:02:03`.
pub fn timecode(now: std::time::Instant) -> String {
    let started = *STARTED.get_or_init(|| now);
    let s = now.saturating_duration_since(started).as_secs();
    format!("T+{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// The main reading's style in the top edge: the accent, bold.
pub fn value(colors: &Resolved) -> Style {
    Style::new()
        .fg(rammi::color::color(colors.accent))
        .add_modifier(Modifier::BOLD)
}

/// The frame, `─┐title┌` at the left of the top edge and `┐readings┌` before `≡`.
pub fn frame(buf: &mut Buffer, area: Rect, title: &str, readings: &[(String, Style)], s: &Styles) {
    ratatui::widgets::Widget::render(s.frame(), area, buf);
    let after = edge::title(buf, area, title, s);
    edge::right(buf, area, after, readings, s);
}

/// Readings joined by single spaces, in the given styles.
pub fn spaced(parts: Vec<(String, Style)>, space: Style) -> Vec<(String, Style)> {
    let mut out = Vec::new();
    for p in parts {
        if !out.is_empty() {
            out.push((" ".to_string(), space));
        }
        out.push(p);
    }
    out
}

/// A line of text centred in `area` (cut to fit), e.g. `no battery`.
pub fn centred(buf: &mut Buffer, area: Rect, text: &str, style: Style) {
    if area.is_empty() {
        return;
    }
    let text = cut(text, area.width as usize);
    let x = area.x + (area.width - text.width() as u16) / 2;
    buf.set_string(x, area.y + area.height.saturating_sub(1) / 2, &text, style);
}

pub fn row(label: &str, value: impl Into<String>) -> Row {
    Row {
        label: label.into(),
        indent: false,
        child: false,
        kind: Kind::Value(value.into()),
    }
}

pub fn on_off(on: bool) -> String {
    if on { "on" } else { "off" }.to_string()
}

/// `over 80%`, or `never` for 0: a threshold setting's value.
pub fn over(pct: u8) -> String {
    match pct {
        0 => "never".to_string(),
        p => format!("over {p}%"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centred_text() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 12, 3));
        let area = buf.area;
        centred(&mut buf, area, "no gpu", Style::new());
        let mid: String = (0..12).map(|x| buf[(x, 1)].symbol().to_string()).collect();
        assert_eq!(mid, "   no gpu   ");
        let parts = spaced(
            vec![("a".into(), Style::new()), ("b".into(), Style::new())],
            Style::new(),
        );
        assert_eq!(parts.len(), 3);
        assert_eq!((over(0), over(80)), ("never".into(), "over 80%".into()));
        let t0 = std::time::Instant::now();
        let first = timecode(t0);
        assert!(first.starts_with("T+00:00:"), "{first}");
        let started = *STARTED.get().unwrap();
        let later = timecode(started + std::time::Duration::from_secs(3723));
        assert_eq!(later, "T+01:02:03");
    }
}

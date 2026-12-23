//! The screens, framed like btop boxes.
//!
//!   ╭─┐Artist – Title┌─────────────┐ ◀◀  ❚❚  ▶▶ ┌───╮
//!   │ ▀▀▀▀ █ ▅ █ ▆ ▃ ▁ ▄ ▇ ▅   cover, audio bars  ▆ │
//!   ╰─────────━━━━━━━━━━━━━━━━━━──────────┘1:23 / 3:45└──┘ └╯
//!
//! Text set into the frame sits between brackets: `┐text┌` on top, `┘text└` below.
//! The slider's column (third from the right) has an empty `┘ └` below it.
//! The shell draws the settings screen and the buttons (`≡` after the title, the grab bar, `✖`).

use std::time::Duration;

use rammi::color::{self, DIM};
use rammi::colors::Resolved;
use rammi::frame::Styles;
use rammi::shell::Draw;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Widget;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::art::Art;
use crate::config::{ArtStyle, BarStyle};
use crate::slider;
use crate::widget::{Action, Omr};

const BLOCKS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
/// The empty bracket under the slider's column: `┘ └╯`.
fn slider_foot<'a>(s: &Styles) -> [Span<'a>; 3] {
    s.bottom(" ", s.plain)
}

pub fn draw(o: &mut Omr, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, Action>) {
    o.title_scrolling = false;
    let s = d.styles;
    let m = o.meta.clone();

    let controls = format!(" ◀◀  {}  ▶▶ ", if m.playing { "❚❚" } else { " ▶" });
    let controls_w = if m.has_player {
        controls.width() as u16
    } else {
        0
    };
    // corners, "─┐" + "┌" around the title, one "─" between, three of line before the
    // corner (room for the shell's `✖`), "┐" + "┌" around the controls
    let reserved = 2
        + 3
        + 1
        + 3
        + if m.has_player {
            controls_w as usize + 2
        } else {
            0
        };
    let slot = (area.width as usize).saturating_sub(reserved).max(1);
    let title = if m.title.width() > slot {
        o.title_scrolling = true;
        scroll_window(&m.title, slot, o.title_since.elapsed())
    } else {
        m.title.clone()
    };

    let mut right = Vec::new();
    if m.has_player {
        right.extend(s.top(controls, s.text));
    }
    right.push(Span::styled("───", s.border));

    let block = s
        .frame()
        .title_top(Line::from_iter(
            [Span::styled("─", s.border)]
                .into_iter()
                .chain(s.top(title, s.text)),
        ))
        .title_top(Line::from_iter(right).right_aligned())
        // Bottom edge: the time block slides along the track (the bars' width) as the
        // song plays, then the slider's foot.
        .title_bottom(Line::from_iter(slider_foot(s)).right_aligned());

    if m.has_player && area.width > 5 + controls_w {
        let x0 = area.right() - 5 - controls_w;
        let third = controls_w / 3;
        for (i, action) in [Action::Previous, Action::PlayPause, Action::Next]
            .into_iter()
            .enumerate()
        {
            let x = x0 + third * i as u16;
            let w = if i == 2 {
                controls_w - 2 * third
            } else {
                third
            };
            d.hit(Rect::new(x, area.y, w, 1), action);
        }
    }

    let inside = block.inner(area);
    block.render(area, buf);
    // Under the bars only: past the cover, and one ─ short of the slider's foot.
    let art_w = o.art_cells(area.width, area.height);
    if m.len > 0 && area.height >= 2 {
        let track = Rect::new(
            area.x + 1 + art_w,
            area.bottom() - 1,
            area.width.saturating_sub(6 + art_w),
            1,
        );
        let label = format!("┘{} / {}└", mmss(m.pos), mmss(m.len));
        let block_w = label.width() as u16;
        let bx = block_x(track, block_w, m.pos as f64 / m.len as f64);
        draw_track(buf, track, bx);
        buf.set_string(bx, track.y, "┘", s.border);
        buf.set_string(bx + 1, track.y, &label[3..label.len() - 3], s.plain);
        buf.set_string(bx + block_w - 1, track.y, "└", s.border);
        d.hit(track, Action::Seek(block_w));
    }
    o.cover = None;
    if art_w > 0 {
        let side = art_w - 2;
        let cover = Rect::new(inside.x + 1, inside.y, side, inside.height);
        if d.cx.host.caps.graphics && o.art.is_some() && o.config.album_art.is_picture() {
            // Sent as a picture after the draw; the cells stay blank under it.
            o.cover = Some(cover);
        } else {
            draw_art(buf, cover, o.art.as_deref(), o.config.album_art);
        }
    }
    Bars {
        values: &o.bars,
        theme: d.colors,
        style: o.config.bar_style,
    }
    .render(
        Rect {
            x: inside.x + art_w,
            width: inside.width.saturating_sub(art_w),
            ..inside
        },
        buf,
    );
    if !d.cx.host.caps.graphics
        && let Some(v) = o.volume
    {
        slider::draw_text(buf, area.width, area.height, v, d.colors.accent);
    }
}

/// The cover in `area` as text; without one, a dim note marks the spot.
fn draw_art(buf: &mut Buffer, area: Rect, art: Option<&Art>, style: ArtStyle) {
    match art {
        Some(art) => art.draw(buf, area, style),
        None => {
            let (x, y) = (area.x + area.width / 2, area.y + area.height / 2);
            buf.set_string(x, y, "♪", Style::new().fg(color::color(DIM)));
        }
    }
}

/// Smallest inside height (rows) that gets a cover: 3 rows, a 6×6 pixel image.
pub const ART_MIN_ROWS: u16 = 3;
/// Bars that must still fit beside a cover.
const ART_MIN_BARS: usize = 6;

/// Columns the cover takes, including the gap before the bars; 0 if `enabled` is off or
/// the box is too small for it.
pub fn art_cells(cols: u16, rows: u16, enabled: bool) -> u16 {
    let inner = rows.saturating_sub(2);
    if !enabled || inner < ART_MIN_ROWS {
        return 0;
    }
    let w = 2 * inner + 2;
    if bar_count(cols, w) < ART_MIN_BARS {
        0
    } else {
        w
    }
}

/// Played part (left of the time block at `played_to`) heavy ━ in the border color, the
/// rest a dim thin line.
fn draw_track(buf: &mut Buffer, track: Rect, played_to: u16) {
    for x in track.x..track.right() {
        if let Some(cell) = buf.cell_mut((x, track.y)) {
            if x < played_to {
                cell.set_char('━');
            } else {
                cell.set_char('─').set_fg(color::color(DIM));
            }
        }
    }
}

/// Left edge of a `block_w`-wide block at `f` (0..1) along `track`: flush left at the
/// start, flush right at the end.
fn block_x(track: Rect, block_w: u16, f: f64) -> u16 {
    let travel = track.width.saturating_sub(block_w);
    track.x + (travel as f64 * f.clamp(0.0, 1.0)).round() as u16
}

/// How long a scrolling title rests at its start each time round.
const SCROLL_PAUSE: Duration = Duration::from_secs(2);
/// Time per one-cell step of a scrolling title.
pub const SCROLL_STEP: Duration = Duration::from_millis(200);
const SCROLL_GAP: &str = "   ·   ";

/// `width` columns of `text` scrolled for `elapsed`: rests at the start, then moves one
/// character per step, looping with a gap.
fn scroll_window(text: &str, width: usize, elapsed: Duration) -> String {
    let ring: Vec<char> = text.chars().chain(SCROLL_GAP.chars()).collect();
    let steps = ring.len() as u128;
    let pause = SCROLL_PAUSE.as_millis() / SCROLL_STEP.as_millis();
    let t = (elapsed.as_millis() / SCROLL_STEP.as_millis()) % (pause + steps);
    let start = t.saturating_sub(pause) as usize;
    let mut out = String::new();
    let mut w = 0;
    for &c in ring.iter().cycle().skip(start) {
        let cw = c.width().unwrap_or(0);
        if w + cw > width {
            break;
        }
        out.push(c);
        w += cw;
    }
    out
}

struct Bars<'a> {
    values: &'a [u16],
    theme: &'a Resolved,
    style: BarStyle,
}

/// Braille dot bits, bottom row first: left column, right column.
const DOTS: [[u8; 4]; 2] = [[0x40, 0x04, 0x02, 0x01], [0x80, 0x20, 0x10, 0x08]];

impl Widget for Bars<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let h = area.height as i32;
        for k in 0..h {
            let y = area.y + (h - 1 - k) as u16;
            let fg = color::color(self.theme.gradient_at(k as f64 / (h - 1).max(1) as f64));
            match self.style {
                BarStyle::Blocks => {
                    for (i, &v) in self.values.iter().enumerate() {
                        let x = area.x + 1 + 2 * i as u16;
                        if x >= area.right() - 3 {
                            break; // the slider's space
                        }
                        let level = (v as i32 - k * 8).clamp(0, 8) as usize;
                        if let Some(cell) = buf.cell_mut((x, y)) {
                            cell.set_char(BLOCKS[level]).set_fg(fg);
                        }
                    }
                }
                BarStyle::Dots => {
                    for (j, pair) in self.values.chunks(2).enumerate() {
                        let x = area.x + 1 + j as u16;
                        if x >= area.right() - 3 {
                            break;
                        }
                        let mut bits = 0u8;
                        for (side, &v) in pair.iter().enumerate() {
                            let lit = (v as i32 - k * 4).clamp(0, 4) as usize;
                            bits |= DOTS[side][..lit].iter().fold(0, |a, b| a | b);
                        }
                        if bits != 0
                            && let Some(cell) = buf.cell_mut((x, y))
                        {
                            let ch = char::from_u32(0x2800 + bits as u32).expect("braille block");
                            cell.set_char(ch).set_fg(fg);
                        }
                    }
                }
            }
        }
    }
}

/// cava's bar count and height range for the grid: blocks use every other cell with eight
/// steps per row; dots fill the same span with two bars per cell, four steps per row.
pub fn bar_shape(cols: u16, rows: u16, art: u16, style: BarStyle) -> (usize, usize) {
    let inner = rows.saturating_sub(2) as usize;
    let blocks = bar_count(cols, art);
    match style {
        BarStyle::Blocks => (blocks, inner * 8),
        BarStyle::Dots => (2 * (2 * blocks).saturating_sub(1), inner * 4),
    }
}

/// Bars that fit between the cover (`art` columns, 0 for none) and the slider.
pub fn bar_count(cols: u16, art: u16) -> usize {
    (cols as usize).saturating_sub(6 + art as usize) / 2
}

fn mmss(s: u64) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use rammi::host::{Caps, Host, HostConfig};
    use rammi::panel::Place;
    use rammi::shell::{Cx, Msg, Shell, Widget as _};
    use rammi::term::Grid;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{Event, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

    use super::*;
    use crate::config::Config;

    fn shell(host: Host, panel: bool) -> Shell<Omr> {
        let grid = Grid {
            cols: 56,
            rows: 6,
            cw: 10,
            ch: 19,
        };
        let place = panel.then_some(Place {
            x: 0,
            y: 0,
            width: 540,
            height: 114,
        });
        Shell::new(
            Omr::new(Config::default()),
            Cx::new(host, grid, place),
            "/dev/null".into(),
            mpsc::channel().0,
        )
    }

    fn playing(o: &mut Omr, title: &str, pos: u64, len: u64) {
        o.meta = crate::player::Meta {
            title: title.into(),
            playing: true,
            has_player: true,
            pos,
            len,
            volume: Some(0.5),
            ..Default::default()
        };
        o.volume = Some(0.5);
    }

    #[test]
    fn cover_sits_left_of_the_bars_as_half_block_pixels() {
        let mut sh = shell(Host::plain(), false);
        playing(&mut sh.w, "A – B", 10, 100);
        sh.w.config.album_art = ArtStyle::Blocks;
        sh.w.art = Some(std::sync::Arc::new(crate::art::Art::from_fn(|_, _| {
            (200, 10, 10)
        })));
        sh.w.bars = vec![64; bar_count(56, sh.w.art_cells(56, 6))];
        let text = sh.text();
        let row = text.lines().nth(1).unwrap();
        assert!(row.starts_with("│ ▀▀▀▀▀▀▀▀  █ █"), "{row}");
        let mut term = Terminal::new(TestBackend::new(56, 6)).unwrap();
        term.draw(|f| sh.draw(f)).unwrap();
        let cell = &term.backend().buffer()[(2, 1)];
        assert_eq!(cell.fg, color::color((200, 10, 10)));
        assert_eq!(cell.bg, color::color((200, 10, 10)));
    }

    #[test]
    fn dotted_cover_is_braille_in_the_cover_colors() {
        let mut sh = shell(Host::plain(), false);
        playing(&mut sh.w, "A – B", 10, 100);
        sh.w.config.album_art = ArtStyle::Dots;
        sh.w.art = Some(std::sync::Arc::new(crate::art::Art::from_fn(|_, _| {
            (200, 10, 10)
        })));
        sh.w.bars = vec![0; bar_count(56, sh.w.art_cells(56, 6))];
        let text = sh.text();
        let row = text.lines().nth(1).unwrap();
        let cover: String = row.chars().skip(2).take(8).collect();
        assert!(cover.chars().all(|c| ('⠁'..='⣿').contains(&c)), "{row}");
        let mut term = Terminal::new(TestBackend::new(56, 6)).unwrap();
        term.draw(|f| sh.draw(f)).unwrap();
        let cell = &term.backend().buffer()[(2, 1)];
        assert_eq!(cell.fg, color::color((233, 12, 12)), "brightened red");
    }

    #[test]
    fn cover_needs_room_and_can_be_turned_off() {
        assert_eq!(art_cells(56, 6, true), 10);
        assert_eq!(art_cells(56, 6, false), 0);
        assert_eq!(art_cells(56, 4, true), 0, "2 inside rows is too short");
        assert_eq!(art_cells(24, 6, true), 0, "too few bars would be left");
        assert_eq!(bar_count(56, 10), 20);
    }

    #[test]
    fn dots_fill_the_bar_span_two_per_cell() {
        let mut sh = shell(Host::plain(), false);
        sh.w.config.album_art = ArtStyle::Off;
        sh.w.config.bar_style = BarStyle::Dots;
        let (count, levels) = bar_shape(56, 6, 0, BarStyle::Dots);
        assert_eq!((count, levels), (98, 16));
        let mut bars = vec![levels as u16; count];
        bars[0] = 1; // one dot, bottom left
        bars[1] = 6; // a full bottom cell plus two dots above, right column
        sh.w.bars = bars;
        let screen = sh.text();
        let rows: Vec<&str> = screen.lines().collect();
        assert!(rows[4].starts_with("│ ⣸⣿⣿"), "{}", rows[4]);
        assert!(rows[3].starts_with("│ ⢠⣿"), "{}", rows[3]);
        let full = rows[1].chars().filter(|&c| c == '⣿').count();
        assert_eq!(full, 48, "{}", rows[1]);
        let (blocks, _) = bar_shape(56, 6, 0, BarStyle::Blocks);
        assert_eq!(2 * blocks - 1, count / 2, "same span as the blocks");
    }

    #[test]
    fn time_block_slides_from_flush_left_to_flush_right() {
        let mut sh = shell(Host::plain(), false);
        for (art, pos, expect) in [
            (true, 0, "╰──────────┘0:00 / 4:00└─"),
            (true, 120, "━┘2:00 / 4:00└─"),
            (true, 240, "━┘4:00 / 4:00└─┘ └╯"),
            (false, 0, "╰┘0:00 / 4:00└─"),
            (false, 240, "━┘4:00 / 4:00└─┘ └╯"),
        ] {
            sh.w.config.album_art = if art { ArtStyle::Dots } else { ArtStyle::Off };
            playing(&mut sh.w, "Artist – Title", pos, 240);
            let bottom = sh.text().lines().last().unwrap().to_string();
            assert!(bottom.contains(expect), "art {art}, {pos}s: {bottom}");
        }
    }

    #[test]
    fn block_position() {
        let track = Rect::new(1, 0, 51, 1);
        assert_eq!(block_x(track, 15, 0.0), 1);
        assert_eq!(block_x(track, 15, 1.0), 1 + 36);
        assert_eq!(block_x(track, 15, 0.5), 1 + 18);
        assert_eq!(
            block_x(Rect::new(1, 0, 10, 1), 15, 0.5),
            1,
            "track narrower than the block"
        );
    }

    #[test]
    fn long_titles_scroll_and_short_ones_dont() {
        let mut sh = shell(Host::plain(), false);
        playing(&mut sh.w, "Short", 0, 100);
        sh.text();
        assert!(!sh.w.title_scrolling);
        playing(
            &mut sh.w,
            "A Very Long Artist Name – An Even Longer Song Title (Extended Mix)",
            0,
            100,
        );
        let screen = sh.text();
        assert!(sh.w.title_scrolling);
        assert!(
            sh.wait(std::time::Instant::now()).is_some(),
            "redraws to scroll"
        );
        assert!(
            screen
                .lines()
                .next()
                .unwrap()
                .contains("┐A Very Long Artist")
        );
    }

    #[test]
    fn scroll_window_rests_then_moves_and_loops() {
        let at = |ms| scroll_window("abcdef", 4, Duration::from_millis(ms));
        assert_eq!(at(0), "abcd");
        assert_eq!(at(1999), "abcd", "resting");
        assert_eq!(at(2000), "abcd");
        assert_eq!(at(2200), "bcde");
        assert_eq!(at(2000 + 6 * 200), "   ·", "in the gap");
        // 10 rest steps + 13 characters (6 + the 7-wide gap) per loop.
        assert_eq!(at(23 * 200), "abcd", "back to the start");
        assert_eq!(
            scroll_window("日本語の歌", 5, Duration::ZERO),
            "日本",
            "wide characters fit by width"
        );
    }

    #[test]
    fn settings_have_omr_rows_then_colors_and_a_close_button_in_a_panel() {
        let mut sh = shell(Host::panel(&HostConfig::default()), true);
        sh.toggle_settings();
        let screen = sh.text();
        assert!(
            screen.contains(rammi::frame::CLOSE) && !screen.contains("Position"),
            "{screen}"
        );
        let labels: Vec<String> = sh.rows().into_iter().map(|r| r.label).collect();
        let at = |l: &str| labels.iter().position(|x| x == l);
        assert!(
            at("Players") < at("Wheel step") && at("Players").is_some(),
            "{labels:?}"
        );
        assert!(labels.contains(&"Volume".to_string()), "{labels:?}");
        // The bars' gradient is one row (its swatches and preset), then its stop count.
        let rows = sh.rows();
        let bar = labels.iter().position(|l| l == "Bar").expect("a Bar row");
        assert!(
            matches!(rows[bar].kind, rammi::list::Kind::Gradient { .. }),
            "{labels:?}"
        );
        assert_eq!(labels[bar + 1], "Bar colors", "{labels:?}");
        let sh = shell(Host::plain(), false);
        assert!(!sh.rows().iter().any(|r| r.label == "Position"));
    }

    #[test]
    fn without_graphics_the_slider_is_text() {
        let mut sh = shell(Host::plain(), false);
        playing(&mut sh.w, "A – B", 10, 100);
        let screen = sh.text();
        let column: String = screen.lines().map(|l| l.chars().nth(53).unwrap()).collect();
        assert_eq!(column, "─████ ", "{screen}");
        let mut t = Terminal::new(TestBackend::new(56, 6)).unwrap();
        t.draw(|f| sh.draw(f)).unwrap();
        let buf = t.backend().buffer();
        let accent = color::color(sh.w.config.colors.resolve().accent);
        assert_eq!(buf[(53, 4)].fg, accent, "lit from the bottom");
        assert_ne!(buf[(53, 1)].fg, accent, "top half off at 50%");
    }

    fn cell_mouse(kind: MouseEventKind, col: u16, row: u16) -> Msg<crate::widget::Msg> {
        Msg::Input(Event::Mouse(MouseEvent {
            kind,
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        }))
    }

    #[test]
    fn cell_clicks_nudge_drags_set_by_row_and_sideways_and_the_wheel_steps() {
        let mut sh = shell(Host::plain(), false);
        playing(&mut sh.w, "A – B", 10, 100);
        sh.text();
        let start = sh.w.volume.unwrap();
        // A click above the fill: one step up.
        sh.handle(cell_mouse(MouseEventKind::Down(MouseButton::Left), 53, 1));
        assert_eq!(sh.w.volume, Some(start));
        sh.handle(cell_mouse(MouseEventKind::Up(MouseButton::Left), 53, 1));
        assert_eq!(sh.w.volume, Some(start + 0.05));
        // A drag: down to the bottom row, then 3 columns right.
        sh.handle(cell_mouse(MouseEventKind::Down(MouseButton::Left), 53, 1));
        sh.handle(cell_mouse(MouseEventKind::Drag(MouseButton::Left), 53, 4));
        assert_eq!(sh.w.volume, Some(0.0));
        sh.handle(cell_mouse(MouseEventKind::Drag(MouseButton::Left), 56, 4));
        assert_eq!(sh.w.volume, Some(0.03));
        sh.handle(cell_mouse(MouseEventKind::Up(MouseButton::Left), 56, 4));
        assert_eq!(sh.w.volume, Some(0.03));
        sh.handle(cell_mouse(MouseEventKind::ScrollUp, 20, 2));
        assert_eq!(sh.w.volume, Some(0.08));
        assert_eq!(sh.screen, rammi::shell::Screen::Main);
    }

    #[test]
    fn the_picture_slider_is_sent_with_graphics_and_removed_in_settings() {
        let mut host = Host::plain();
        host.caps = Caps::KITTY;
        let mut sh = shell(host, false);
        playing(&mut sh.w, "A – B", 10, 100);
        let mut t = Terminal::new(TestBackend::new(56, 6)).unwrap();
        t.draw(|f| sh.draw(f)).unwrap();
        sh.w.drawn(true, &mut sh.cx);
        assert!(sh.cx.take_escapes().contains("\x1b_G"));
        sh.w.drawn(true, &mut sh.cx);
        assert!(sh.cx.take_escapes().is_empty(), "sent once");
        sh.w.drawn(false, &mut sh.cx);
        assert!(
            sh.cx.take_escapes().contains("a=d,d=i,i=9"),
            "removed in settings"
        );
    }

    #[test]
    fn with_graphics_the_cover_is_a_picture_over_blank_cells() {
        let mut host = Host::plain();
        host.caps = Caps::KITTY;
        let mut sh = shell(host, false);
        playing(&mut sh.w, "A – B", 10, 100);
        sh.w.art = Some(std::sync::Arc::new(crate::art::Art::from_fn(|_, _| {
            (200, 10, 10)
        })));
        let mut t = Terminal::new(TestBackend::new(56, 6)).unwrap();
        t.draw(|f| sh.draw(f)).unwrap();
        assert_eq!(
            t.backend().buffer()[(2, 1)].symbol(),
            " ",
            "no braille under it"
        );
        sh.w.drawn(true, &mut sh.cx);
        let sent = sh.cx.take_escapes();
        // 8×4 cells of 10×19 px, from cell (2, 1).
        assert!(
            sent.contains("\x1b[2;3H\x1b_Ga=T,f=32,s=80,v=76,i=10,"),
            "{sent:?}"
        );
        t.draw(|f| sh.draw(f)).unwrap();
        sh.w.drawn(true, &mut sh.cx);
        assert!(!sh.cx.take_escapes().contains("i=10"), "sent once");
        sh.w.drawn(false, &mut sh.cx);
        assert!(
            sh.cx.take_escapes().contains("a=d,d=i,i=10"),
            "removed in settings"
        );
        assert!(sh.w.clear().is_empty(), "nothing left to clear");
    }
}

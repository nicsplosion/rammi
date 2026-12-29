//! The timer panel: the phase in the top edge, the time left in big digits, a bar of the
//! phase's progress, and start / skip with the round in the cycle.
//!
//!   ╭─┐focus┌──────────────────────────────────╮
//!   │      ▀▀█ █▀▀   ▄   █▀█ █▀█               │
//!   │      █▀▀ ▀▀█   ▀   █▄█ █▄█               │
//!   │ ━━━━━━━━━━━━──────────────────────────── │
//!   │ [ pause ]  [ skip ]               2 of 4 │
//!   ╰──────────────────────────────────────────╯

use std::time::{Duration, Instant};

use rammi::colors::Names;
use rammi::frame::edge_title;
use rammi::list::{Kind, Row};
use rammi::shell::{Click, Cx, Draw, Widget};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use ratatui::layout::{Margin, Rect};
use ratatui::style::Style;

use crate::config::Config;
use crate::digits;
use crate::timer::{self, Phase, Timer};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Focus,
    ShortBreak,
    LongBreak,
    Rounds,
    AutoStart,
    Notify,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Start, pause or resume.
    Toggle,
    Skip,
}

pub struct Panel {
    pub config: Config,
    pub timer: Timer,
    /// When the timer was last advanced.
    last: Instant,
    /// Sample values: the timer shows as running and never moves.
    frozen: bool,
    /// Phases whose end was announced (tests read it; nothing is sent in them).
    pub announced: Vec<Phase>,
}

impl Panel {
    pub fn new(config: Config) -> Panel {
        Panel {
            timer: Timer::new(config.plan.clone()),
            config,
            last: Instant::now(),
            frozen: false,
            announced: Vec::new(),
        }
    }

    /// Brings the timer up to now.
    fn advance(&mut self) {
        let now = Instant::now();
        let dt = now - self.last;
        self.last = now;
        self.pass(dt);
    }

    /// Runs `dt` off the timer, a phase at a time so that it can stop at a phase's end.
    pub fn pass(&mut self, dt: Duration) {
        if self.frozen {
            return;
        }
        let mut left = dt;
        let mut ended = None;
        while self.timer.running && !left.is_zero() {
            let step = left.min(self.timer.remaining);
            left -= step;
            if let Some(&done) = self.timer.tick(step).last() {
                ended = Some(done);
                self.timer.running = self.config.auto_start;
            }
        }
        if let Some(done) = ended {
            self.announce(done);
        }
    }

    fn announce(&mut self, done: Phase) {
        self.announced.push(done);
        if !self.config.notify || cfg!(test) {
            return;
        }
        let title = format!("{} done", done.label());
        let next = self.timer.phase;
        let body = format!(
            "next: {} {}",
            next.label(),
            timer::mmss(self.timer.length(next))
        );
        // Waited for off the main thread; without notify-send nothing happens.
        std::thread::spawn(move || {
            let _ = std::process::Command::new("notify-send")
                .args(["--app-name", "rammi timer", &title, &body])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        });
    }

    fn toggle(&mut self) {
        self.advance();
        if !self.frozen {
            self.timer.toggle();
        }
    }

    fn skip(&mut self) {
        self.advance();
        if !self.frozen {
            self.timer.skip();
        }
    }

    fn reset(&mut self) {
        self.advance();
        if !self.frozen {
            self.timer.reset();
        }
    }

    /// The first button's word.
    fn toggle_label(&self) -> &'static str {
        let t = &self.timer;
        if t.running {
            "pause"
        } else if t.remaining < t.length(t.phase) {
            "resume"
        } else {
            "start"
        }
    }

    /// The plan changed in the settings: the timer takes it, a phase not yet begun at its
    /// new length and one under way no longer than it.
    fn replan(&mut self) {
        let t = &mut self.timer;
        let fresh = t.remaining >= t.length(t.phase);
        t.plan = self.config.plan.clone();
        let length = t.length(t.phase);
        if fresh || t.remaining > length {
            t.remaining = length;
        }
    }

    fn draw_bar(&self, buf: &mut Buffer, area: Rect, d: &Draw<'_, Action>) {
        let w = usize::from(area.width);
        let lit = (self.timer.progress().clamp(0.0, 1.0) * w as f64).round() as usize;
        for k in 0..w {
            let (symbol, style) = if k < lit {
                let f = k as f64 / w.saturating_sub(1).max(1) as f64;
                let c = rammi::color::color(d.colors.gradient_at(f));
                ("━", Style::new().fg(c))
            } else {
                ("─", d.styles.dim)
            };
            buf.set_string(area.x + k as u16, area.y, symbol, style);
        }
    }

    fn draw_controls(&self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, Action>) {
        let s = d.styles;
        let mut x = area.x;
        for (word, action) in [
            (self.toggle_label(), Action::Toggle),
            ("skip", Action::Skip),
        ] {
            let button = format!("[ {word} ]");
            let w = button.len() as u16;
            if x + w > area.right() {
                break;
            }
            buf.set_string(x, area.y, &button, s.text);
            d.hit(Rect::new(x, area.y, w, 1), action);
            x += w + 2;
        }
        let (at, of) = self.timer.round();
        let round = format!("{at} of {of}");
        let rx = area.right().saturating_sub(round.len() as u16);
        if rx >= x {
            buf.set_string(rx, area.y, &round, s.soft);
        }
    }
}

impl Widget for Panel {
    type Msg = ();
    type Action = Action;
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: None,
        alarm: None,
        gradient: Some("Time"),
    };

    rammi::config_plumbing!();

    fn panel_size(&self) -> Option<(u32, u32)> {
        Some(self.config.panel_px())
    }

    fn sample(&mut self) {
        self.timer.rounds = 1;
        self.timer.phase = Phase::Focus;
        self.timer.remaining = Duration::from_secs(17 * 60 + 42);
        self.timer.running = true;
        self.frozen = true;
    }

    fn handle(&mut self, _: (), _: &mut Cx) {}

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, Action>) {
        self.advance();
        let s = d.styles;
        ratatui::widgets::Widget::render(s.frame(), area, buf);
        let room = area.width.saturating_sub(6);
        edge_title(buf, area.x, area.y, self.timer.phase.label(), room, s);
        let inside = area.inner(Margin::new(2, 1));
        if inside.is_empty() {
            return;
        }
        // A click anywhere starts or pauses; the buttons, drawn after, win over it.
        d.hit(area, Action::Toggle);
        let rows = inside.height;
        let (bar, controls) = (rows >= 3, rows >= 2);
        let time_rows = rows - u16::from(bar) - u16::from(controls);
        let time = Rect::new(inside.x, inside.y, inside.width, time_rows);
        let text = timer::mmss(self.timer.remaining);
        match digits::block(&text, time.width, time.height) {
            Some(p) => p.draw(buf, time, |f| d.colors.gradient_at(f)),
            None => {
                let x = time.x + time.width.saturating_sub(text.len() as u16) / 2;
                let c = rammi::color::color(d.colors.gradient_at(1.0));
                buf.set_string(x, time.y + time.height / 2, &text, s.text.fg(c));
            }
        }
        let mut y = inside.y + time_rows;
        if bar {
            self.draw_bar(buf, Rect::new(inside.x, y, inside.width, 1), d);
            y += 1;
        }
        if controls {
            self.draw_controls(buf, Rect::new(inside.x, y, inside.width, 1), d);
        }
    }

    fn act(&mut self, action: Action, _: Click, _: &mut Cx) {
        match action {
            Action::Toggle => self.toggle(),
            Action::Skip => self.skip(),
        }
    }

    fn key(&mut self, key: KeyEvent, _: &mut Cx) {
        if key.kind != KeyEventKind::Press {
            return;
        }
        match key.code {
            KeyCode::Char(' ') | KeyCode::Enter => self.toggle(),
            KeyCode::Char('n') => self.skip(),
            KeyCode::Char('r') => self.reset(),
            _ => {}
        }
    }

    fn wake(&self) -> Option<Instant> {
        if self.frozen || !self.timer.running {
            return None;
        }
        // Just after the shown second changes.
        let part = Duration::from_nanos(u64::from(self.timer.remaining.subsec_nanos()));
        let part = if part.is_zero() {
            Duration::from_secs(1)
        } else {
            part
        };
        Some(Instant::now() + part + Duration::from_millis(10))
    }

    fn tick(&mut self, _: &mut Cx) {
        self.advance();
    }

    fn settings(&self, _panel: bool) -> Vec<Setting> {
        vec![
            Setting::Focus,
            Setting::ShortBreak,
            Setting::LongBreak,
            Setting::Rounds,
            Setting::AutoStart,
            Setting::Notify,
        ]
    }

    fn row(&self, s: Setting) -> Row {
        let p = &self.config.plan;
        let on_off = |b: bool| if b { "on" } else { "off" }.to_string();
        let minutes = |m: u32| format!("{m} min");
        let (label, value) = match s {
            Setting::Focus => ("Focus", minutes(p.focus_minutes)),
            Setting::ShortBreak => ("Break", minutes(p.short_break_minutes)),
            Setting::LongBreak => ("Long break", minutes(p.long_break_minutes)),
            Setting::Rounds => ("Rounds", p.rounds_before_long.to_string()),
            Setting::AutoStart => ("Auto-start", on_off(self.config.auto_start)),
            Setting::Notify => ("Notify", on_off(self.config.notify)),
        };
        Row {
            label: label.into(),
            indent: false,
            child: false,
            kind: Kind::Value(value),
        }
    }

    fn change(&mut self, s: Setting, dir: i8, _: &mut Cx) {
        self.advance();
        let step = |v: &mut u32, by: u32, (min, max): (u32, u32)| {
            let next = if dir < 0 {
                v.saturating_sub(by)
            } else {
                *v + by
            };
            // From an odd value set by hand, back onto the steps.
            *v = (next / by * by).clamp(min, max);
        };
        let p = &mut self.config.plan;
        match s {
            Setting::Focus => step(&mut p.focus_minutes, 5, timer::FOCUS),
            Setting::ShortBreak => step(&mut p.short_break_minutes, 1, timer::SHORT_BREAK),
            Setting::LongBreak => step(&mut p.long_break_minutes, 5, timer::LONG_BREAK),
            Setting::Rounds => step(&mut p.rounds_before_long, 1, timer::ROUNDS),
            Setting::AutoStart => self.config.auto_start = !self.config.auto_start,
            Setting::Notify => self.config.notify = !self.config.notify,
        }
        self.replan();
    }
}

#[cfg(test)]
mod tests {
    use rammi::host::Host;
    use rammi::shell::{Msg, Screen, Shell};
    use ratatui::crossterm::event::{Event, KeyModifiers};

    use super::*;

    fn shell(cols: u16, rows: u16) -> Shell<Panel> {
        Shell::for_test(
            Panel::new(Config::default()),
            Host::plain(),
            cols,
            rows,
            None,
        )
    }

    fn key(sh: &mut Shell<Panel>, code: KeyCode) {
        sh.handle(Msg::Input(Event::Key(KeyEvent::new(
            code,
            KeyModifiers::NONE,
        ))));
    }

    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn draws_the_phase_time_bar_and_controls() {
        let mut sh = shell(44, 9);
        let screen = sh.text();
        let top = screen.lines().next().unwrap();
        assert!(top.starts_with("╭─┐focus┌"), "{screen}");
        assert!(screen.contains("▀▀▀▀▀▀"), "big digits\n{screen}");
        assert!(screen.contains("[ start ]  [ skip ]"), "{screen}");
        assert!(screen.contains("1 of 4"), "{screen}");
        assert!(screen.contains('─') && !screen.contains('━'), "{screen}");
    }

    #[test]
    fn space_starts_and_pauses_and_the_bar_fills() {
        let mut sh = shell(44, 9);
        key(&mut sh, KeyCode::Char(' '));
        assert!(sh.w.timer.running);
        sh.w.pass(10 * MINUTE);
        let screen = sh.text();
        assert!(
            screen.contains("[ pause ]") && screen.contains('━'),
            "{screen}"
        );
        key(&mut sh, KeyCode::Char(' '));
        assert!(!sh.w.timer.running);
        assert!(sh.text().contains("[ resume ]"));
        assert!(sh.w.wake().is_none(), "a paused timer needs no redraws");
    }

    #[test]
    fn n_skips_and_r_resets() {
        let mut sh = shell(44, 9);
        key(&mut sh, KeyCode::Char('n'));
        assert_eq!(sh.w.timer.phase, Phase::ShortBreak);
        assert!(sh.text().lines().next().unwrap().contains("┐break┌"));
        key(&mut sh, KeyCode::Char('n'));
        assert!(sh.text().contains("2 of 4"));
        key(&mut sh, KeyCode::Char('r'));
        assert_eq!((sh.w.timer.phase, sh.w.timer.rounds), (Phase::Focus, 0));
    }

    #[test]
    fn a_phase_end_starts_the_next_or_waits() {
        let mut sh = shell(44, 9);
        key(&mut sh, KeyCode::Char(' '));
        sh.w.pass(26 * MINUTE);
        let t = &sh.w.timer;
        assert_eq!(
            (t.phase, t.running, t.remaining),
            (Phase::ShortBreak, true, 4 * MINUTE)
        );
        assert_eq!(sh.w.announced, [Phase::Focus]);

        let mut sh = shell(44, 9);
        sh.w.config.auto_start = false;
        key(&mut sh, KeyCode::Char(' '));
        sh.w.pass(60 * MINUTE);
        let t = &sh.w.timer;
        assert_eq!(
            (t.phase, t.running, t.remaining),
            (Phase::ShortBreak, false, 5 * MINUTE)
        );
    }

    #[test]
    fn settings_change_the_plan_and_a_phase_not_begun() {
        let mut sh = shell(44, 12);
        key(&mut sh, KeyCode::Char('s'));
        assert_eq!(sh.screen, Screen::Settings);
        let screen = sh.text();
        for label in [
            "Focus",
            "Break",
            "Long break",
            "Rounds",
            "Auto-start",
            "Notify",
        ] {
            assert!(screen.contains(label), "{label}\n{screen}");
        }
        sh.w.change(Setting::Focus, 1, &mut sh.cx);
        assert_eq!(sh.w.config.plan.focus_minutes, 30);
        assert_eq!(sh.w.timer.remaining, 30 * MINUTE);
        // Under way: only cut short if the new length is under what is left.
        sh.w.timer.running = true;
        sh.w.pass(5 * MINUTE);
        sh.w.change(Setting::Focus, 1, &mut sh.cx);
        assert_eq!(timer::mmss(sh.w.timer.remaining), "25:00");
        for _ in 0..4 {
            sh.w.change(Setting::Focus, -1, &mut sh.cx);
        }
        assert_eq!(sh.w.config.plan.focus_minutes, 15);
        assert_eq!(timer::mmss(sh.w.timer.remaining), "15:00");
        for _ in 0..9 {
            sh.w.change(Setting::Rounds, -1, &mut sh.cx);
        }
        assert_eq!(sh.w.config.plan.rounds_before_long, 1);
    }

    #[test]
    fn sample_is_a_fixed_state_that_never_moves() {
        let mut sh = shell(44, 9);
        sh.w.sample();
        sh.w.pass(10 * MINUTE);
        key(&mut sh, KeyCode::Char(' '));
        key(&mut sh, KeyCode::Char('n'));
        let screen = sh.text();
        assert_eq!(timer::mmss(sh.w.timer.remaining), "17:42");
        assert!(
            screen.contains("[ pause ]") && screen.contains("2 of 4"),
            "{screen}"
        );
        assert!(sh.w.wake().is_none());
        assert!(sh.w.announced.is_empty());
    }

    #[test]
    fn any_size_draws() {
        for cols in 4..50 {
            for rows in 1..12 {
                let mut sh = shell(cols, rows);
                sh.w.timer.running = true;
                sh.w.pass(3 * MINUTE);
                sh.text();
            }
        }
        let mut small = shell(30, 5);
        assert!(
            small.text().contains("25:00"),
            "plain digits when the big ones don't fit"
        );
    }
}

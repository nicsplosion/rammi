//! `fregn --status`: one headline in one line, from the cache. It changes every
//! `rotate_seconds` by the clock, so a status bar that runs it every few seconds rotates too.

use chrono::Utc;
use rammi::status::{Level, Line};

use crate::cache::Cache;
use crate::config::Config;
use crate::fetch::{self, Headline};

/// The headlines `--status` picks from.
pub fn headlines(c: &Config, cache: &Cache) -> Vec<Headline> {
    let states = cache.states(&c.feeds.resolved());
    fetch::assemble(
        &c.feeds,
        c.display.order,
        states.iter().map(|(_, st)| st.items.as_slice()),
        Utc::now(),
    )
}

/// The headline for this moment: `unix_secs / rotate_seconds`, wrapping.
pub fn pick(items: &[Headline], unix_secs: u64, rotate_seconds: u32) -> Option<&Headline> {
    if items.is_empty() {
        return None;
    }
    let slot = unix_secs / rotate_seconds.max(1) as u64;
    items.get((slot % items.len() as u64) as usize)
}

/// Short: the title. Default: the source too. Long: the age as well. The title gives way
/// first when a width is set.
pub fn line(c: &Config, h: &Headline, level: Level) -> Line {
    let colors = c.colors.resolve();
    let mut l = Line::new();
    if level != Level::Short {
        l.push(format!("{} ", h.source.to_uppercase()), Some(colors.accent));
    }
    if level == Level::Long {
        let age = fetch::age(h.published, Utc::now());
        if !age.is_empty() {
            l.push(format!("{age} "), Some(colors.border));
        }
    }
    l.flex(h.title.clone(), Some(colors.text));
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use rammi::status::Markup;

    fn h(t: &str) -> Headline {
        Headline {
            image: None,
            source: "Phoronix".into(),
            title: t.into(),
            link: String::new(),
            published: None,
        }
    }

    #[test]
    fn picks_by_the_clock() {
        let items = [h("a"), h("b"), h("c")];
        assert_eq!(pick(&items, 0, 10).unwrap().title, "a");
        assert_eq!(pick(&items, 19, 10).unwrap().title, "b");
        assert_eq!(pick(&items, 30, 10).unwrap().title, "a");
        assert!(pick(&[], 5, 10).is_none());
    }

    #[test]
    fn levels_and_width() {
        let c = Config::default();
        let item = h("Mesa 26.1 lands fixes");
        let text = |l, w| line(&c, &item, l).render(Markup::Plain, w);
        assert_eq!(text(Level::Short, None), "Mesa 26.1 lands fixes");
        assert_eq!(text(Level::Default, None), "PHORONIX Mesa 26.1 lands fixes");
        assert_eq!(text(Level::Default, Some(20)), "PHORONIX Mesa 26.1…");
    }
}

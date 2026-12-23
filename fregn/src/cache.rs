//! What each feed last returned, kept in `$XDG_CACHE_HOME/fregn/feeds.json`: the items,
//! the validators for the next conditional GET, and when it was checked. The running
//! widget, `--status`'s background refresh and `--print` all read and write it, so a feed
//! is fetched once per interval however many of them run.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

use rammi::cache;
pub use rammi::cache::now;
use serde::{Deserialize, Serialize};

use crate::config::{APP, CustomFeed, Feeds};
use crate::fetch::{self, Headline, Outcome, Validators};

/// A failed feed is tried again after this long (or the refresh interval, if shorter).
pub const RETRY: u64 = 5 * 60;
/// A refresh started this recently is still under way; don't start another.
const REFRESH_LOCK: Duration = Duration::from_secs(120);
/// Even a forced refresh leaves a feed alone this long after its last check.
const FORCE_GAP: u64 = 60;
/// Feeds nobody has checked for this long are dropped from the file.
const FORGET: u64 = 30 * 24 * 3600;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeedState {
    pub validators: Validators,
    pub items: Vec<Headline>,
    /// Unix seconds of the last attempt, good or not.
    pub checked: u64,
    /// Unix seconds of the last good answer (200 or 304).
    pub fetched: u64,
    /// The last attempt's error; the items are from before it.
    pub error: Option<String>,
    /// The items were read for pictures (files from before that lack them).
    pub pictures: bool,
}

impl FeedState {
    /// Validators are sent only with items to fall back on: a 304 to a request that has
    /// nothing cached would leave the feed empty. Nor for items cached before pictures.
    pub fn validators_to_send(&self) -> Validators {
        if self.items.is_empty() || !self.pictures {
            Validators::default()
        } else {
            self.validators.clone()
        }
    }

    pub fn apply(&mut self, result: Result<Outcome, String>, now: u64) {
        self.checked = now;
        match result {
            Ok(Outcome::Fresh(items, v)) => {
                self.items = items;
                self.pictures = true;
                self.validators = v;
                self.fetched = now;
                self.error = None;
            }
            Ok(Outcome::NotModified) => {
                self.fetched = now;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// When it should be checked next.
    pub fn due_at(&self, refresh_secs: u64) -> u64 {
        let wait = if self.error.is_some() {
            RETRY.min(refresh_secs)
        } else {
            refresh_secs
        };
        self.checked + wait
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cache {
    /// By feed URL.
    pub feeds: BTreeMap<String, FeedState>,
}

impl Cache {
    pub fn load() -> Cache {
        fs::read(cache::dir(APP).join("feeds.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Takes each of `other`'s feeds that was checked at least as recently as ours.
    pub fn absorb(&mut self, other: &Cache) {
        for (url, st) in &other.feeds {
            match self.feeds.get(url) {
                Some(mine) if mine.checked > st.checked => {}
                _ => {
                    self.feeds.insert(url.clone(), st.clone());
                }
            }
        }
    }

    /// Merges into what's on disk (another fregn may have written since) and writes it
    /// whole, then renames, so a reader never sees half a file.
    pub fn save(&self) {
        let mut disk = Cache::load();
        disk.absorb(self);
        let cutoff = now().saturating_sub(FORGET);
        disk.feeds.retain(|_, st| st.checked >= cutoff);
        let bytes = serde_json::to_vec(&disk).unwrap_or_default();
        let _ = cache::write(&cache::dir(APP), "feeds.json", &bytes);
    }

    /// The states of these feeds, in order (empty for one not cached yet).
    pub fn states(&self, feeds: &[CustomFeed]) -> Vec<(CustomFeed, FeedState)> {
        feeds
            .iter()
            .map(|f| {
                (
                    f.clone(),
                    self.feeds.get(&f.url).cloned().unwrap_or_default(),
                )
            })
            .collect()
    }

    /// Whether any of these feeds is due for a check.
    pub fn any_due(&self, feeds: &Feeds, now: u64) -> bool {
        let refresh = feeds.refresh_minutes as u64 * 60;
        feeds.resolved().iter().any(|f| {
            self.feeds
                .get(&f.url)
                .is_none_or(|st| st.due_at(refresh) <= now)
        })
    }
}

/// Checks the feeds that are due (with `force`, all not checked in the last minute), one request each, saving the
/// cache after each one and calling `each` with every feed's state so far. Returns the
/// cache and when the next feed falls due.
pub fn update(
    feeds: &Feeds,
    force: bool,
    agent: &ureq::Agent,
    mut each: impl FnMut(&Cache),
) -> (Cache, u64) {
    let refresh = feeds.refresh_minutes.max(5) as u64 * 60;
    let mut cache = Cache::load();
    for f in feeds.resolved() {
        let st = cache.feeds.entry(f.url.clone()).or_default();
        let due = if force {
            st.checked + FORCE_GAP
        } else {
            st.due_at(refresh)
        };
        if due > now() {
            continue;
        }
        let result = fetch::fetch_feed(agent, &f, &st.validators_to_send());
        st.apply(result, now());
        cache.save();
        each(&cache);
    }
    let next = feeds
        .resolved()
        .iter()
        .filter_map(|f| cache.feeds.get(&f.url))
        .map(|st| st.due_at(refresh))
        .min()
        .unwrap_or(now() + refresh);
    (cache, next)
}

/// Checks the due feeds once (`--refresh-cache`).
pub fn refresh(feeds: &Feeds) {
    update(feeds, false, &fetch::agent(), |_| {});
    cache::refresh_done(APP);
}

/// Starts `fregn --refresh-cache` in the background, unless one started recently.
pub fn refresh_in_background(config_path: &Path) {
    cache::refresh_in_background(APP, REFRESH_LOCK, config_path);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(t: &str) -> Headline {
        Headline {
            image: None,
            source: "s".into(),
            title: t.into(),
            link: format!("https://x/{t}"),
            published: None,
        }
    }

    fn etag(e: &str) -> Validators {
        Validators {
            etag: Some(e.into()),
            last_modified: None,
        }
    }

    #[test]
    fn validators_only_with_items_to_fall_back_on() {
        let mut st = FeedState {
            validators: etag("e1"),
            ..Default::default()
        };
        assert_eq!(st.validators_to_send(), Validators::default());
        st.items.push(item("a"));
        assert_eq!(
            st.validators_to_send(),
            Validators::default(),
            "cached before pictures: read the feed again"
        );
        st.pictures = true;
        assert_eq!(st.validators_to_send(), etag("e1"));
    }

    #[test]
    fn not_modified_and_errors_keep_the_items() {
        let mut st = FeedState::default();
        st.apply(Ok(Outcome::Fresh(vec![item("a")], etag("e1"))), 100);
        assert_eq!((st.fetched, st.checked), (100, 100));
        st.apply(Ok(Outcome::NotModified), 200);
        assert_eq!(st.items, [item("a")]);
        assert_eq!((st.fetched, st.validators.clone()), (200, etag("e1")));
        st.apply(Err("down".into()), 300);
        assert_eq!(st.items, [item("a")]);
        assert_eq!(
            (st.fetched, st.checked, st.error.as_deref()),
            (200, 300, Some("down"))
        );
        st.apply(
            Ok(Outcome::Fresh(vec![item("b")], Validators::default())),
            400,
        );
        assert_eq!(
            (st.items.clone(), st.error.clone()),
            (vec![item("b")], None)
        );
    }

    #[test]
    fn failed_feeds_retry_sooner() {
        let mut st = FeedState {
            checked: 1000,
            ..Default::default()
        };
        assert_eq!(st.due_at(1800), 2800);
        st.error = Some("x".into());
        assert_eq!(st.due_at(1800), 1000 + RETRY);
        assert_eq!(st.due_at(60), 1060);
    }

    #[test]
    fn absorb_keeps_the_newer_check() {
        let st = |c, t: &str| FeedState {
            checked: c,
            items: vec![item(t)],
            ..Default::default()
        };
        let mut a = Cache::default();
        a.feeds.insert("u1".into(), st(10, "old"));
        a.feeds.insert("u2".into(), st(50, "mine"));
        let mut b = Cache::default();
        b.feeds.insert("u1".into(), st(20, "new"));
        b.feeds.insert("u2".into(), st(40, "theirs"));
        b.feeds.insert("u3".into(), st(5, "only"));
        a.absorb(&b);
        let titles: Vec<_> = a
            .feeds
            .values()
            .map(|s| s.items[0].title.as_str())
            .collect();
        assert_eq!(titles, ["new", "mine", "only"]);
    }

    #[test]
    fn due_when_uncached_or_old() {
        let feeds = Feeds {
            presets: vec!["hacker".into()],
            refresh_minutes: 30,
            ..Feeds::default()
        };
        let mut c = Cache::default();
        assert!(c.any_due(&feeds, 10_000));
        for f in feeds.resolved() {
            c.feeds.insert(
                f.url,
                FeedState {
                    checked: 10_000,
                    ..Default::default()
                },
            );
        }
        assert!(!c.any_due(&feeds, 10_000 + 60));
        assert!(c.any_due(&feeds, 10_000 + 1800));
    }
}

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::config::{CustomFeed, Feeds, Order};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Headline {
    pub source: String,
    pub title: String,
    pub link: String,
    pub published: Option<DateTime<Utc>>,
    /// The address of a picture, if the feed gives one.
    #[serde(default)]
    pub image: Option<String>,
}

const TIMEOUT: Duration = Duration::from_secs(20);
/// Items kept per feed; feeds like HN's carry more than a box ever shows.
const PER_FEED: usize = 60;

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent(concat!("fregn/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// The validators of the last good response, sent back as a conditional GET.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Validators {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

impl Validators {
    pub fn headers(&self) -> Vec<(&'static str, String)> {
        let mut h = Vec::new();
        if let Some(e) = &self.etag {
            h.push(("If-None-Match", e.clone()));
        }
        if let Some(l) = &self.last_modified {
            h.push(("If-Modified-Since", l.clone()));
        }
        h
    }
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Fresh(Vec<Headline>, Validators),
    /// 304: what was cached still holds.
    NotModified,
}

/// One request; `sent` is empty for an unconditional GET.
pub fn fetch_feed(
    agent: &ureq::Agent,
    feed: &CustomFeed,
    sent: &Validators,
) -> Result<Outcome, String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", feed.name);
    let mut req = agent.get(&feed.url);
    for (k, v) in sent.headers() {
        req = req.header(k, v);
    }
    let mut resp = req.call().map_err(|e| err(&e))?;
    if resp.status().as_u16() == 304 {
        return Ok(Outcome::NotModified);
    }
    let header = |name: &str| {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    let validators = Validators {
        etag: header("etag"),
        last_modified: header("last-modified"),
    };
    let body = resp.body_mut().read_to_vec().map_err(|e| err(&e))?;
    Ok(Outcome::Fresh(parse(feed, &body)?, validators))
}

pub fn parse(feed: &CustomFeed, body: &[u8]) -> Result<Vec<Headline>, String> {
    let parsed = feed_rs::parser::parse(body).map_err(|e| format!("{}: {e}", feed.name))?;
    let mut items: Vec<Headline> = parsed
        .entries
        .into_iter()
        .filter_map(|e| {
            let image = image_of(&e);
            let title = e
                .title
                .map(|t| clean(&t.content))
                .filter(|t| !t.is_empty())?;
            Some(Headline {
                source: feed.name.clone(),
                title,
                link: e.links.first().map(|l| l.href.clone()).unwrap_or_default(),
                published: e.published.or(e.updated),
                image,
            })
        })
        .collect();
    items.truncate(PER_FEED);
    Ok(items)
}

/// An entry's picture: its thumbnail, else an attached image, else the first one in its text.
fn image_of(e: &feed_rs::model::Entry) -> Option<String> {
    let thumbnails = e.media.iter().flat_map(|m| &m.thumbnails);
    let attached = e.media.iter().flat_map(|m| &m.content).filter(|c| {
        let path = c.url.as_ref().map_or("", |u| u.path());
        match &c.content_type {
            Some(t) => t.ty().as_str() == "image",
            None => [".jpg", ".jpeg", ".png", ".webp"]
                .iter()
                .any(|x| path.to_ascii_lowercase().ends_with(x)),
        }
    });
    let linked = e.links.iter().filter(|l| {
        l.rel.as_deref() == Some("enclosure")
            && l.media_type
                .as_deref()
                .is_some_and(|t| t.starts_with("image/"))
    });
    let texts = [
        e.summary.as_ref().map(|t| t.content.as_str()),
        e.content.as_ref().and_then(|c| c.body.as_deref()),
    ];
    thumbnails
        .map(|t| t.image.uri.clone())
        .chain(attached.filter_map(|c| c.url.as_ref().map(|u| u.to_string())))
        .chain(linked.map(|l| l.href.clone()))
        .chain(texts.into_iter().flatten().filter_map(first_img))
        .find_map(|u| web(&u))
}

/// An address to fetch; only http(s), whatever a feed says.
fn web(url: &str) -> Option<String> {
    let url = url.trim().replace("&amp;", "&");
    if url.starts_with("//") {
        return Some(format!("https:{url}"));
    }
    (url.starts_with("https://") || url.starts_with("http://")).then_some(url)
}

/// The `src` of the first `<img>` in some HTML that isn't a one-pixel counter.
fn first_img(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase(); // the same length, so places match
    let mut from = 0;
    while let Some(at) = lower[from..].find("<img") {
        let start = from + at;
        let end = lower[start..].find('>').map_or(lower.len(), |n| start + n);
        let value = |name: &str| {
            let tag = &lower[start..end];
            let at = tag
                .match_indices(name)
                .find(|(i, _)| tag.as_bytes()[i - 1].is_ascii_whitespace())?
                .0;
            let v = start + at + name.len();
            let quote = lower[v..end]
                .chars()
                .next()
                .filter(|c| "\"'".contains(*c))?;
            let len = lower[v + 1..end].find(quote)?;
            Some(&html[v + 1..v + 1 + len])
        };
        let counter = ["width=", "height="]
            .iter()
            .any(|n| matches!(value(n), Some("0" | "1")));
        if let Some(src) = value("src=").filter(|_| !counter)
            && web(src).is_some()
        {
            return Some(src.to_string());
        }
        from = end;
    }
    None
}

/// The headlines to show from every enabled feed's cached items: merged, then ordered.
pub fn assemble<'a>(
    feeds: &Feeds,
    order_by: Order,
    items: impl IntoIterator<Item = &'a [Headline]>,
    now: DateTime<Utc>,
) -> Vec<Headline> {
    let all = items.into_iter().flatten().cloned().collect();
    order(merge(all, feeds, now), order_by)
}

pub fn merge(mut items: Vec<Headline>, feeds: &Feeds, now: DateTime<Utc>) -> Vec<Headline> {
    let cutoff = now - chrono::Duration::hours(feeds.max_age_hours.into());
    items.retain(|h| h.published.is_none_or(|p| p >= cutoff));
    items.sort_by_key(|h| std::cmp::Reverse(h.published));
    if feeds.dedupe {
        let mut seen = std::collections::HashSet::new();
        items.retain(|h| seen.insert(key(h)));
    }
    items
}

/// `Newest` keeps `merge`'s order; `Interleave` takes one from each source in turn, each
/// source's newest first, sources in the order they first appear.
pub fn order(items: Vec<Headline>, order: Order) -> Vec<Headline> {
    if order == Order::Newest {
        return items;
    }
    let mut groups: Vec<std::collections::VecDeque<Headline>> = Vec::new();
    for h in items {
        match groups.iter_mut().find(|g| g[0].source == h.source) {
            Some(g) => g.push_back(h),
            None => groups.push([h].into()),
        }
    }
    let mut out = Vec::new();
    while groups.iter().any(|g| !g.is_empty()) {
        for g in &mut groups {
            out.extend(g.pop_front());
        }
    }
    out
}

fn key(h: &Headline) -> String {
    if h.link.is_empty() {
        h.title.to_lowercase()
    } else {
        h.link.clone()
    }
}

fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn age(published: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    let Some(p) = published else {
        return String::new();
    };
    let mins = (now - p).num_minutes().max(0);
    match mins {
        0..60 => format!("{mins}m"),
        60..1440 => format!("{}h", mins / 60),
        _ => format!("{}d", mins / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(title: &str, link: &str, hours_ago: i64, now: DateTime<Utc>) -> Headline {
        Headline {
            source: "t".into(),
            title: title.into(),
            link: link.into(),
            published: Some(now - chrono::Duration::hours(hours_ago)),
            image: None,
        }
    }

    #[test]
    fn merge_sorts_dedupes_and_drops_old() {
        let now = Utc::now();
        let feeds = Feeds {
            max_age_hours: 24,
            ..Feeds::default()
        };
        let out = merge(
            vec![
                h("old", "https://a/old", 30, now),
                h("b", "https://a/b", 2, now),
                h("a", "https://a/a", 1, now),
                h("b again", "https://a/b", 3, now),
            ],
            &feeds,
            now,
        );
        let titles: Vec<_> = out.iter().map(|h| h.title.as_str()).collect();
        assert_eq!(titles, ["a", "b"]);
    }

    #[test]
    fn interleave_round_robins_sources() {
        let now = Utc::now();
        let mk = |src: &str, t: &str| Headline {
            source: src.into(),
            ..h(t, "", 0, now)
        };
        let items = vec![
            mk("a", "a1"),
            mk("a", "a2"),
            mk("a", "a3"),
            mk("b", "b1"),
            mk("c", "c1"),
        ];
        let titles = |v: Vec<Headline>| v.into_iter().map(|h| h.title).collect::<Vec<_>>();
        assert_eq!(
            titles(order(items.clone(), Order::Interleave)),
            ["a1", "b1", "c1", "a2", "a3"]
        );
        assert_eq!(
            titles(order(items, Order::Newest)),
            ["a1", "a2", "a3", "b1", "c1"]
        );
    }

    #[test]
    fn conditional_headers() {
        assert!(Validators::default().headers().is_empty());
        let v = Validators {
            etag: Some("\"abc\"".into()),
            last_modified: Some("Sat, 19 Dec 2026 10:00:00 GMT".into()),
        };
        assert_eq!(
            v.headers(),
            [
                ("If-None-Match", "\"abc\"".to_string()),
                (
                    "If-Modified-Since",
                    "Sat, 19 Dec 2026 10:00:00 GMT".to_string()
                )
            ]
        );
    }

    #[test]
    fn ages() {
        let now = Utc::now();
        assert_eq!(age(Some(now - chrono::Duration::minutes(12)), now), "12m");
        assert_eq!(age(Some(now - chrono::Duration::hours(5)), now), "5h");
        assert_eq!(age(Some(now - chrono::Duration::days(2)), now), "2d");
        assert_eq!(age(None, now), "");
    }

    #[test]
    fn parses_rss() {
        let xml = br#"<?xml version="1.0"?><rss version="2.0"><channel><title>x</title>
            <item><title>  Hello
              world </title><link>https://x/1</link><pubDate>Sat, 19 Dec 2026 10:00:00 GMT</pubDate></item>
            </channel></rss>"#;
        let feed = CustomFeed {
            name: "X".into(),
            url: "https://x".into(),
        };
        let items = parse(&feed, xml).unwrap();
        assert_eq!(items[0].title, "Hello world");
        assert_eq!(items[0].link, "https://x/1");
        assert_eq!(items[0].source, "X");
    }

    /// The picture found in one RSS item with this inside it.
    fn picture(inner: &str) -> Option<String> {
        let xml = format!(
            r#"<rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/"><channel>
            <title>x</title><item><title>t</title>{inner}</item></channel></rss>"#
        );
        let feed = CustomFeed {
            name: "X".into(),
            url: "https://x".into(),
        };
        parse(&feed, xml.as_bytes()).unwrap()[0].image.clone()
    }

    #[test]
    fn pictures_come_from_thumbnails_attachments_or_the_text() {
        let some = |s: &str| Some(s.to_string());
        let (thumb, enclosure) = (
            r#"<media:thumbnail url="https://x/t.jpg"/>"#,
            r#"<enclosure url="https://x/e.png" type="image/png" length="1"/>"#,
        );
        assert_eq!(picture(thumb), some("https://x/t.jpg"));
        assert_eq!(picture(enclosure), some("https://x/e.png"));
        assert_eq!(
            picture(&format!("{enclosure}{thumb}")),
            some("https://x/t.jpg")
        );
        assert_eq!(
            picture(r#"<enclosure url="https://x/e.mp3" type="audio/mpeg" length="1"/>"#),
            None
        );
        let text = r#"<description><![CDATA[<p>é</p><IMG alt="a" src="https://x/a.jpg?w=1&amp;h=2">]]></description>"#;
        assert_eq!(picture(text), some("https://x/a.jpg?w=1&h=2"));
        assert_eq!(picture("<description>no picture</description>"), None);
    }

    #[test]
    fn img_tags_skip_counters_and_other_schemes() {
        let some = |s: &str| Some(s.to_string());
        assert_eq!(
            first_img(
                r#"<img src="https://x/p.gif" width="1" height="1"/><img data-src="no" src='//x/b.png'>"#
            ),
            some("//x/b.png")
        );
        assert_eq!(web("//x/b.png"), some("https://x/b.png"));
        for bad in [
            "<img",
            "<img>",
            "<img src=",
            r#"<img src="file:///etc/passwd">"#,
            r#"<img src="data:x">"#,
            "<img src=\"https://x",
        ] {
            assert_eq!(first_img(bad), None, "{bad}");
        }
    }
}

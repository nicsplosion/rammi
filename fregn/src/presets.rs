//! Built-in feed presets. Tech news only, and only feeds readable without a subscription.
//! LWN, Wired and The Verge are left out for paywalls.

pub struct Feed {
    pub name: &'static str,
    pub url: &'static str,
}

pub struct Preset {
    pub id: &'static str,
    pub title: &'static str,
    pub feeds: &'static [Feed],
}

const fn f(name: &'static str, url: &'static str) -> Feed {
    Feed { name, url }
}

pub const PRESETS: &[Preset] = &[
    Preset {
        id: "linux",
        title: "Linux",
        feeds: &[
            f("Phoronix", "https://www.phoronix.com/rss.php"),
            f("9to5Linux", "https://9to5linux.com/feed/atom"),
            f("OMG! Linux", "https://www.omglinux.com/feed/"),
            f("It's FOSS News", "https://news.itsfoss.com/rss/"),
            f("Planet KDE", "https://planet.kde.org/global/atom.xml"),
            f(
                "GamingOnLinux",
                "https://www.gamingonlinux.com/article_rss.php",
            ),
        ],
    },
    Preset {
        id: "hacker",
        title: "Hacker",
        feeds: &[
            f("HN", "https://hnrss.org/frontpage"),
            f("Lobsters", "https://lobste.rs/rss"),
        ],
    },
    Preset {
        id: "tech",
        title: "Tech",
        feeds: &[
            f(
                "Ars Technica",
                "https://feeds.arstechnica.com/arstechnica/index",
            ),
            f("The Register", "https://www.theregister.com/headlines.atom"),
            f("Engadget", "https://www.engadget.com/rss.xml"),
            f("TechCrunch", "https://techcrunch.com/feed/"),
        ],
    },
    Preset {
        id: "hardware",
        title: "Hardware",
        feeds: &[
            f("Tom's Hardware", "https://www.tomshardware.com/feeds/all"),
            f("TechPowerUp", "https://www.techpowerup.com/rss/news"),
            f("ServeTheHome", "https://www.servethehome.com/feed/"),
        ],
    },
    Preset {
        id: "dev",
        title: "Dev",
        feeds: &[
            f("GitHub Blog", "https://github.blog/feed/"),
            f("Rust Blog", "https://blog.rust-lang.org/feed.xml"),
            f("This Week in Rust", "https://this-week-in-rust.org/rss.xml"),
        ],
    },
    Preset {
        id: "cg",
        title: "CG",
        feeds: &[
            f("CG Channel", "https://www.cgchannel.com/feed/"),
            f("80 Level", "https://80.lv/feed/"),
            f("Blender", "https://www.blender.org/feed/"),
        ],
    },
];

pub fn find(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_unique_and_urls_https() {
        let mut ids: Vec<_> = PRESETS.iter().map(|p| p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PRESETS.len());
        for p in PRESETS {
            assert!(!p.feeds.is_empty());
            for feed in p.feeds {
                assert!(feed.url.starts_with("https://"), "{}", feed.url);
            }
        }
    }
}

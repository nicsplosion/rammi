//! Album art: fetched from the player's `mpris:artUrl`, kept small, drawn as a pixel grid.

use std::collections::VecDeque;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use crate::widget::Msg;
use rammi::shell::Tx;
pub use rammi::thumb::Thumb as Art;

/// Recent covers kept in memory, so skipping back and forth doesn't refetch.
const CACHE: usize = 8;
const FETCH_TIMEOUT_SECS: &str = "10";

/// A made-up cover for the sample picture: two colors blended corner to corner.
pub fn still() -> Art {
    let (a, b) = ((236.0, 122.0, 82.0), (52.0, 74.0, 138.0));
    Art::from_fn(|x, y| {
        let mix = |a: f32, b: f32| (a + (b - a) * (x + y) / 2.0) as u8;
        (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
    })
}

/// Fetches covers on a thread; results arrive as `Msg::Art`.
pub struct Loader {
    requests: Sender<String>,
}

impl Loader {
    pub fn start(tx: Tx<Msg>) -> Loader {
        let (requests, rx) = mpsc::channel();
        thread::spawn(move || serve(rx, tx));
        Loader { requests }
    }

    pub fn request(&self, url: &str) {
        let _ = self.requests.send(url.to_string());
    }
}

fn serve(rx: Receiver<String>, tx: Tx<Msg>) {
    let mut cache: VecDeque<(String, Option<Arc<Art>>)> = VecDeque::new();
    while let Ok(mut url) = rx.recv() {
        // Only the newest request matters after fast skipping.
        while let Ok(newer) = rx.try_recv() {
            url = newer;
        }
        let art = match cache.iter().position(|(u, _)| *u == url) {
            Some(i) => cache[i].1.clone(),
            None => {
                let art = load(&url).map(Arc::new);
                if cache.len() == CACHE {
                    cache.pop_front();
                }
                cache.push_back((url.clone(), art.clone()));
                art
            }
        };
        if !tx.send(Msg::Art(url, art)) {
            return;
        }
    }
}

fn load(url: &str) -> Option<Art> {
    let bytes = if let Some(path) = url.strip_prefix("file://") {
        std::fs::read(percent_decode(path)).ok()?
    } else if url.starts_with("data:") {
        data_url(url)?
    } else if url.starts_with("https://") || url.starts_with("http://") {
        let out = Command::new("curl")
            .args(["-sfL", "--max-time", FETCH_TIMEOUT_SECS, "--", url])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        out.stdout
    } else {
        return None;
    };
    Art::decode(&bytes)
}

/// The bytes of a base64 `data:` URL (Jellyfin sends covers this way).
fn data_url(url: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let (head, body) = url.split_once(',')?;
    if !head.ends_with(";base64") {
        return None;
    }
    base64::engine::general_purpose::STANDARD
        .decode(body.trim())
        .ok()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_urls_are_decoded() {
        assert_eq!(data_url("data:image/png;base64,aGk="), Some(b"hi".to_vec()));
        assert_eq!(data_url("data:text/plain,hi"), None);
        assert!(load("data:image/png;base64,bm90IGFuIGltYWdl").is_none());
    }

    #[test]
    fn file_urls_are_percent_decoded() {
        assert_eq!(
            percent_decode("/home/a%20b/c%C3%A9.jpg"),
            "/home/a b/cé.jpg"
        );
        assert_eq!(percent_decode("/bad%zz"), "/bad%zz");
    }
}

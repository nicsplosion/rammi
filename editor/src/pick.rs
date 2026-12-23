//! Picking a color off the screen: the desktop portal's `Screenshot.PickColor` (KDE, GNOME),
//! else `hyprpicker` (wlroots desktops), and taking a picture's main colors.

use std::collections::HashMap;
use std::process::Command;

use rammi::color::{self, Rgb};
use zbus::MatchRule;
use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{OwnedValue, Value};

/// A color from the screen, or why there isn't one ("cancelled" when the user backed out).
pub fn screen() -> Result<Rgb, String> {
    match portal() {
        Ok(c) => Ok(c),
        Err(Fail::Cancelled) => Err("cancelled".into()),
        Err(Fail::Unavailable(why)) => hyprpicker().map_err(|e| {
            if e.is_empty() {
                format!("no color picker: {why}")
            } else {
                e
            }
        }),
    }
}

enum Fail {
    Cancelled,
    Unavailable(String),
}

impl From<zbus::Error> for Fail {
    fn from(e: zbus::Error) -> Fail {
        Fail::Unavailable(e.to_string())
    }
}

fn portal() -> Result<Rgb, Fail> {
    let conn = Connection::session()?;
    let token = format!("editor{}", std::process::id());
    let sender = conn
        .unique_name()
        .ok_or_else(|| Fail::Unavailable("no bus name".into()))?
        .trim_start_matches(':')
        .replace('.', "_");
    let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.freedesktop.portal.Request")?
        .member("Response")?
        .path(path.as_str())?
        .build();
    let mut responses = MessageIterator::for_match_rule(rule, &conn, Some(4))?;
    let mut opts: HashMap<&str, Value> = HashMap::new();
    opts.insert("handle_token", Value::from(token.as_str()));
    conn.call_method(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.portal.Screenshot"),
        "PickColor",
        &("", opts),
    )?;
    if let Some(msg) = responses.next() {
        let msg = msg?;
        let (code, results): (u32, HashMap<String, OwnedValue>) = msg.body().deserialize()?;
        if code != 0 {
            return Err(Fail::Cancelled);
        }
        let c = results
            .get("color")
            .ok_or_else(|| Fail::Unavailable("no color in the reply".into()))?;
        let (r, g, b): (f64, f64, f64) = c
            .try_clone()
            .map_err(|e| Fail::Unavailable(e.to_string()))?
            .try_into()
            .map_err(|e: zbus::zvariant::Error| Fail::Unavailable(e.to_string()))?;
        return Ok(from_unit(r, g, b));
    }
    Err(Fail::Unavailable("the portal closed".into()))
}

fn from_unit(r: f64, g: f64, b: f64) -> Rgb {
    let c = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    (c(r), c(g), c(b))
}

/// `hyprpicker -f hex`; an empty error when it isn't installed.
fn hyprpicker() -> Result<Rgb, String> {
    let out = Command::new("hyprpicker")
        .args(["-f", "hex"])
        .output()
        .map_err(|_| String::new())?;
    let text = String::from_utf8_lossy(&out.stdout);
    color::hex(text.trim()).ok_or_else(|| "cancelled".into())
}

/// How many colors to take from a picture.
const COLORS: usize = 8;
/// The picture's longer side is brought down to this many pixels first.
const SIDE: u32 = 160;

/// The main colors of the picture at `path` (a file path, `file://` URL or `~/…`), with
/// their shares.
pub fn picture(path: &str) -> Result<Vec<(Rgb, f64)>, String> {
    let path = expand(path);
    let img = image::open(&path).map_err(|e| format!("{path}: {e}"))?;
    let small = img.thumbnail(SIDE, SIDE).to_rgb8();
    let px: Vec<Rgb> = small.pixels().map(|p| (p[0], p[1], p[2])).collect();
    if px.is_empty() {
        return Err(format!("{path}: empty picture"));
    }
    Ok(rammi::palette::extract(&px, COLORS))
}

/// A path as typed or dropped: quotes, `file://` and `~/` taken off.
pub fn expand(path: &str) -> String {
    let p = path.trim().trim_matches(|c| c == '\'' || c == '"');
    let p = p.strip_prefix("file://").unwrap_or(p);
    let p = unescape(p);
    match p.strip_prefix("~/") {
        Some(rest) => std::env::var("HOME").map_or(p.clone(), |h| format!("{h}/{rest}")),
        None => p,
    }
}

/// `%20` and the like, as file managers write them in URLs.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && s.is_char_boundary(i + 3)
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_paths_are_cleaned() {
        assert_eq!(expand("'file:///tmp/a%20b.png'\n"), "/tmp/a b.png");
        assert_eq!(expand("/tmp/x.png"), "/tmp/x.png");
        let home = std::env::var("HOME").unwrap();
        assert_eq!(expand("~/p.jpg"), format!("{home}/p.jpg"));
    }

    #[test]
    fn portal_colors_are_unit_floats() {
        assert_eq!(from_unit(1.0, 0.5, 0.0), (255, 128, 0));
        assert_eq!(from_unit(2.0, -1.0, 0.2), (255, 0, 51));
    }

    #[test]
    fn a_picture_gives_its_main_colors() {
        let d = std::env::temp_dir().join(format!("editor-pic-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("two.png");
        let img = image::RgbImage::from_fn(40, 20, |x, _| {
            if x < 30 {
                image::Rgb([200, 30, 30])
            } else {
                image::Rgb([20, 20, 200])
            }
        });
        img.save(&p).unwrap();
        let colors = picture(p.to_str().unwrap()).unwrap();
        let (top, share) = colors[0];
        assert!(top.0 > 150 && top.2 < 80, "{top:?}");
        assert!(share > 0.6, "{share}");
        std::fs::remove_dir_all(d).unwrap();
    }
}

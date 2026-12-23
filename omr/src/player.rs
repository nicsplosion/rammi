//! The media player, over MPRIS (D-Bus). Signals from the players nudge one thread, which
//! re-reads the chosen player's state; between reads the position is extrapolated.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{OnceLock, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use zbus::blocking::{Connection, MessageIterator};
use zbus::message::Type;
use zbus::zvariant::{DynamicType, ObjectPath, OwnedValue, Value};
use zbus::{MatchRule, names::BusName};

use crate::widget::Msg;
use rammi::shell::Tx;

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const IFACE: &str = "org.mpris.MediaPlayer2.Player";
const PROPS: &str = "org.freedesktop.DBus.Properties";
/// How often the position is advanced while playing.
const TICK: Duration = Duration::from_secs(1);
/// Re-read the player this often even without signals, in case one was missed.
const RESYNC: Duration = Duration::from_secs(15);

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Meta {
    pub title: String,
    pub playing: bool,
    pub has_player: bool,
    pub pos: u64, // seconds
    pub len: u64, // seconds; 0 = unknown
    /// The player's own volume; `None` if it has none.
    pub volume: Option<f64>,
    /// `mpris:artUrl`; empty if the player has none.
    pub art_url: String,
    /// The shown player's name (`spotify`, `JellyfinDesktop`), without its instance part.
    pub player: String,
    /// Names of all running players, sorted.
    pub players: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Previous,
    PlayPause,
    Next,
    /// Seek to this many seconds.
    SeekTo(f64),
    Volume(f64),
}

enum Ev {
    Changed,
    Cmd(Cmd),
}

/// Player preference, playerctl style: names in order, `%any` for any player.
static PLAYERS: RwLock<String> = RwLock::new(String::new());
static EVENTS: OnceLock<Sender<Ev>> = OnceLock::new();

pub fn set_players(players: &str) {
    *PLAYERS.write().unwrap_or_else(|e| e.into_inner()) = players.to_string();
    nudge();
}

pub fn command(cmd: Cmd) {
    if let Some(ev) = EVENTS.get() {
        let _ = ev.send(Ev::Cmd(cmd));
    }
}

fn nudge() {
    if let Some(ev) = EVENTS.get() {
        let _ = ev.send(Ev::Changed);
    }
}

/// What the preferred player is doing now (one read, for `--status`); `None` when there's no
/// player or it's stopped.
pub fn now_playing(players: &str) -> Option<Meta> {
    *PLAYERS.write().unwrap_or_else(|e| e.into_inner()) = players.to_string();
    let conn = Connection::session().ok()?;
    let track = read(&conn);
    let stopped = track.bus.is_empty() || track.title.is_empty() || track.status == "Stopped";
    (!stopped).then(|| track.meta(Instant::now()))
}

/// Watch the players, sending `Msg::Meta` whenever what's shown changes.
pub fn watch(tx: Tx<Msg>) {
    let (ev_tx, ev_rx) = mpsc::channel();
    let _ = EVENTS.set(ev_tx.clone());
    thread::spawn(move || {
        let Ok(conn) = Connection::session() else {
            let _ = tx.send(Msg::Meta(Track::default().meta(Instant::now())));
            return;
        };
        let _ = listen(&conn, &ev_tx);
        serve(&conn, &ev_rx, &tx);
    });
}

/// Forward the signals that can change what's shown.
fn listen(conn: &Connection, ev: &Sender<Ev>) -> zbus::Result<()> {
    let signal = || MatchRule::builder().msg_type(Type::Signal);
    let rules = [
        signal()
            .interface(PROPS)?
            .member("PropertiesChanged")?
            .path(PATH)?
            .build(),
        signal()
            .interface(IFACE)?
            .member("Seeked")?
            .path(PATH)?
            .build(),
        signal()
            .sender("org.freedesktop.DBus")?
            .member("NameOwnerChanged")?
            .arg0ns("org.mpris.MediaPlayer2")?
            .build(),
    ];
    for rule in rules {
        let messages = MessageIterator::for_match_rule(rule, conn, Some(64))?;
        let ev = ev.clone();
        thread::spawn(move || {
            for _ in messages {
                if ev.send(Ev::Changed).is_err() {
                    return;
                }
            }
        });
    }
    Ok(())
}

fn serve(conn: &Connection, rx: &Receiver<Ev>, tx: &Tx<Msg>) {
    let mut track = read(conn);
    let mut read_at = Instant::now();
    let mut sent = None;
    loop {
        let meta = track.meta(Instant::now());
        if sent.as_ref() != Some(&meta) {
            if !tx.send(Msg::Meta(meta.clone())) {
                return;
            }
            sent = Some(meta);
        }
        let first = match rx.recv_timeout(TICK) {
            Ok(ev) => Some(ev),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let mut changed = read_at.elapsed() >= RESYNC;
        for ev in first.into_iter().chain(rx.try_iter()) {
            match ev {
                Ev::Changed => changed = true,
                Ev::Cmd(cmd) => run(conn, &track, cmd),
            }
        }
        if changed {
            track = read(conn);
            read_at = Instant::now();
        }
    }
}

/// The chosen player's state at `at`.
#[derive(Clone, Debug, Default, PartialEq)]
struct Track {
    bus: String,
    status: String,
    artist: String,
    title: String,
    track_id: String,
    len_us: i64,
    pos_us: i64,
    volume: Option<f64>,
    art_url: String,
    at: Option<Instant>,
    /// Names of all running players when this was read.
    players: Vec<String>,
}

impl Track {
    fn from_props(bus: &str, props: &HashMap<String, OwnedValue>, at: Instant) -> Track {
        let prop = |k: &str| props.get(k).map(|v| inner(v));
        let meta: HashMap<String, &Value> = match prop("Metadata") {
            Some(Value::Dict(d)) => d
                .iter()
                .filter_map(|(k, v)| match k {
                    Value::Str(k) => Some((k.to_string(), inner(v))),
                    _ => None,
                })
                .collect(),
            _ => HashMap::new(),
        };
        let field = |k: &str| meta.get(k).copied();
        Track {
            bus: bus.to_string(),
            status: prop("PlaybackStatus").and_then(text).unwrap_or_default(),
            artist: field("xesam:artist")
                .map(texts)
                .unwrap_or_default()
                .join(", "),
            title: field("xesam:title").and_then(text).unwrap_or_default(),
            track_id: field("mpris:trackid").and_then(text).unwrap_or_default(),
            len_us: field("mpris:length").and_then(number).unwrap_or(0),
            pos_us: prop("Position").and_then(number).unwrap_or(0),
            volume: prop("Volume").and_then(|v| match v {
                Value::F64(x) => Some(*x),
                _ => None,
            }),
            art_url: field("mpris:artUrl").and_then(text).unwrap_or_default(),
            at: Some(at),
            players: Vec::new(),
        }
    }

    fn playing(&self) -> bool {
        self.status == "Playing"
    }

    fn pos_us(&self, now: Instant) -> i64 {
        let mut pos = self.pos_us;
        if self.playing()
            && let Some(at) = self.at
        {
            pos += now.saturating_duration_since(at).as_micros() as i64;
        }
        if self.len_us > 0 {
            pos = pos.min(self.len_us);
        }
        pos.max(0)
    }

    fn meta(&self, now: Instant) -> Meta {
        let title = match (self.artist.as_str(), self.title.as_str()) {
            (_, "") => "nothing playing".to_string(),
            ("", song) => song.to_string(),
            (artist, song) => format!("{artist} – {song}"),
        };
        Meta {
            title,
            playing: self.playing(),
            has_player: !self.bus.is_empty(),
            pos: (self.pos_us(now) / 1_000_000) as u64,
            len: (self.len_us.max(0) / 1_000_000) as u64,
            volume: self.volume,
            art_url: self.art_url.clone(),
            player: name(&self.bus).to_string(),
            players: self.players.clone(),
        }
    }
}

/// Variants arrive wrapped; look through to the value.
fn inner<'a>(v: &'a Value<'a>) -> &'a Value<'a> {
    match v {
        Value::Value(v) => inner(v),
        v => v,
    }
}

fn text(v: &Value) -> Option<String> {
    match inner(v) {
        Value::Str(s) => Some(s.to_string()),
        Value::ObjectPath(p) => Some(p.to_string()),
        _ => None,
    }
}

fn texts(v: &Value) -> Vec<String> {
    match inner(v) {
        Value::Array(a) => a.iter().filter_map(text).collect(),
        v => text(v).into_iter().collect(),
    }
}

/// MPRIS says `x`; some players (Spotify) send `t`.
fn number(v: &Value) -> Option<i64> {
    match inner(v) {
        Value::I64(n) => Some(*n),
        Value::U64(n) => i64::try_from(*n).ok(),
        Value::I32(n) => Some(*n as i64),
        Value::U32(n) => Some(*n as i64),
        Value::F64(n) => Some(*n as i64),
        _ => None,
    }
}

/// Read the preferred player, or an empty `Track` if there's none.
fn read(conn: &Connection) -> Track {
    let now = Instant::now();
    let names = list_players(conn);
    let mut running: Vec<String> = names.iter().map(|n| name(n).to_string()).collect();
    running.dedup();
    let candidates = pick_order(&names, &PLAYERS.read().unwrap_or_else(|e| e.into_inner()));
    let mut first = None;
    for group in candidates {
        // Within a group (one `%any`, or several instances of a name), prefer one that plays.
        let tracks: Vec<Track> = group
            .iter()
            .filter_map(|bus| get_all(conn, bus).map(|p| Track::from_props(bus, &p, now)))
            .collect();
        if let Some(t) = tracks.iter().find(|t| t.playing()) {
            first = Some(t.clone());
            break;
        }
        if first.is_none() {
            first = tracks.into_iter().next();
        }
    }
    Track {
        players: running,
        ..first.unwrap_or_default()
    }
}

/// A player's name from its bus name: `org.mpris.MediaPlayer2.firefox.instance_1_2` is
/// `firefox`; empty for none.
pub fn name(bus: &str) -> &str {
    let short = bus.strip_prefix(PREFIX).unwrap_or(bus);
    short.split('.').next().unwrap_or(short)
}

fn list_players(conn: &Connection) -> Vec<String> {
    conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "ListNames",
        &(),
    )
    .and_then(|m| m.body().deserialize::<Vec<String>>())
    .map(|names| {
        let mut names: Vec<String> = names
            .into_iter()
            .filter(|n| n.starts_with(PREFIX))
            .collect();
        names.sort();
        names
    })
    .unwrap_or_default()
}

/// Bus names grouped in preference order. `players` is like `spotify,%any`; an empty
/// preference means `%any`. A name matches its bus name and its instances (`firefox.instance_1_2`).
fn pick_order(names: &[String], players: &str) -> Vec<Vec<String>> {
    let players = if players.trim().is_empty() {
        "%any"
    } else {
        players
    };
    let mut used = vec![false; names.len()];
    let mut groups = Vec::new();
    for want in players.split(',').map(str::trim).filter(|w| !w.is_empty()) {
        let picked: Vec<usize> = (0..names.len())
            .filter(|&i| {
                let short = &names[i][PREFIX.len()..];
                !used[i]
                    && (want == "%any"
                        || short == want
                        || short.strip_prefix(want).is_some_and(|r| r.starts_with('.')))
            })
            .collect();
        let group: Vec<String> = picked
            .into_iter()
            .map(|i| {
                used[i] = true;
                names[i].clone()
            })
            .collect();
        if !group.is_empty() {
            groups.push(group);
        }
    }
    groups
}

fn get_all(conn: &Connection, bus: &str) -> Option<HashMap<String, OwnedValue>> {
    conn.call_method(Some(bus), PATH, Some(PROPS), "GetAll", &(IFACE,))
        .ok()?
        .body()
        .deserialize()
        .ok()
}

fn run(conn: &Connection, track: &Track, cmd: Cmd) {
    let Ok(bus) = BusName::try_from(track.bus.as_str()) else {
        return;
    };
    match cmd {
        Cmd::Previous => call(conn, &bus, IFACE, "Previous", &()),
        Cmd::PlayPause => call(conn, &bus, IFACE, "PlayPause", &()),
        Cmd::Next => call(conn, &bus, IFACE, "Next", &()),
        Cmd::SeekTo(secs) => {
            let to = (secs * 1e6) as i64;
            match ObjectPath::try_from(track.track_id.as_str()) {
                Ok(id) => call(conn, &bus, IFACE, "SetPosition", &(id, to)),
                // Without a valid track id, seek relative to where it should be now.
                Err(_) => call(
                    conn,
                    &bus,
                    IFACE,
                    "Seek",
                    &(to - track.pos_us(Instant::now()),),
                ),
            }
        }
        Cmd::Volume(v) => call(conn, &bus, PROPS, "Set", &(IFACE, "Volume", Value::F64(v))),
    }
}

fn call<B: serde::Serialize + DynamicType>(
    conn: &Connection,
    bus: &BusName,
    iface: &str,
    method: &str,
    body: &B,
) {
    let _ = conn.call_method(Some(bus), PATH, Some(iface), method, body);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(n: &[&str]) -> Vec<String> {
        n.iter().map(|n| format!("{PREFIX}{n}")).collect()
    }

    #[test]
    fn players_are_grouped_by_preference() {
        let all = names(&["firefox.instance_1_2", "spotify", "vlc"]);
        let order = pick_order(&all, "spotify,%any");
        assert_eq!(order[0], names(&["spotify"]));
        assert_eq!(order[1], names(&["firefox.instance_1_2", "vlc"]));
        assert_eq!(
            pick_order(&all, "firefox")[0],
            names(&["firefox.instance_1_2"])
        );
        assert!(pick_order(&all, "fire").is_empty());
        assert_eq!(pick_order(&all, "").len(), 1);
        let jellyfin = names(&["JellyfinDesktop.profile_141c"]);
        assert_eq!(pick_order(&jellyfin, "JellyfinDesktop")[0], jellyfin);
        assert_eq!(name(&jellyfin[0]), "JellyfinDesktop");
        assert_eq!(name(""), "");
    }

    fn props(entries: Vec<(&str, Value<'static>)>) -> HashMap<String, OwnedValue> {
        entries
            .into_iter()
            .map(|(k, v)| (k.to_string(), OwnedValue::try_from(v).unwrap()))
            .collect()
    }

    #[test]
    fn reads_spotify_style_metadata_and_extrapolates() {
        let mut meta: HashMap<String, Value> = HashMap::new();
        meta.insert("xesam:title".into(), Value::from("Song"));
        meta.insert("xesam:artist".into(), Value::from(vec!["A", "B"]));
        meta.insert("mpris:length".into(), Value::U64(200_000_000));
        meta.insert("mpris:trackid".into(), Value::from("/com/spotify/track/x"));
        meta.insert("mpris:artUrl".into(), Value::from("https://i/x"));
        let t0 = Instant::now();
        let track = Track::from_props(
            "org.mpris.MediaPlayer2.spotify",
            &props(vec![
                ("PlaybackStatus", Value::from("Playing")),
                ("Metadata", Value::from(meta)),
                ("Position", Value::I64(10_000_000)),
                ("Volume", Value::F64(0.5)),
            ]),
            t0,
        );
        let m = track.meta(t0 + Duration::from_secs(5));
        assert_eq!(m.title, "A, B – Song");
        assert_eq!((m.pos, m.len), (15, 200));
        assert_eq!(m.volume, Some(0.5));
        assert_eq!(m.art_url, "https://i/x");
        assert_eq!(track.track_id, "/com/spotify/track/x");
        assert_eq!(
            track.meta(t0 + Duration::from_secs(999)).pos,
            200,
            "capped at the end"
        );
    }

    #[test]
    fn paused_players_hold_their_position() {
        let t0 = Instant::now();
        let track = Track::from_props(
            "org.mpris.MediaPlayer2.vlc",
            &props(vec![
                ("PlaybackStatus", Value::from("Paused")),
                ("Position", Value::I64(42_000_000)),
            ]),
            t0,
        );
        let m = track.meta(t0 + Duration::from_secs(30));
        assert_eq!(m.pos, 42);
        assert_eq!(m.volume, None);
        assert_eq!(m.title, "nothing playing");
        assert!(m.has_player);
    }
}

#[cfg(test)]
mod live {
    use super::*;

    /// Needs a running MPRIS player with a volume; sets it to its current value.
    #[test]
    #[ignore]
    fn volume_round_trips_on_the_session_bus() {
        let conn = Connection::session().unwrap();
        let track = read(&conn);
        let v = track.volume.expect("player has a volume");
        run(&conn, &track, Cmd::Volume(v));
        thread::sleep(Duration::from_millis(300));
        let after = read(&conn).volume.unwrap();
        assert!((after - v).abs() < 0.02, "{v} -> {after}");
        println!("{} volume {v} -> {after}", track.bus);
    }
}

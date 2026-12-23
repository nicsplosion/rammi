//! Settings files, layered:
//!
//! - `$XDG_CONFIG_HOME/rammi/rammi.toml` (or `$RAMMI_CONFIG`), shared by every widget: the theme (`[colors]`),
//!   `frame`, `[host]` and the panel's look (`[panel]` font size, tint, blur, corners,
//!   kitty config, draga…).
//! - `$XDG_CONFIG_HOME/<app>/config.toml`, the widget's own: its settings, its panel's
//!   place and size, and anything it sets differently from rammi.toml.
//!
//! A widget's file wins over rammi.toml, key by key. Saving writes only what differs from
//! rammi.toml (or from the defaults, for keys rammi.toml leaves out), so editing rammi.toml
//! restyles every widget that hasn't overridden that key.
//!
//! Saving merges: the shell's save writes only the keys this process changed since it read
//! the file (`load` or `table`), over the file as it is now, so an edit another program made
//! meanwhile (rada, a hand edit) stays unless this widget changed the same key.
//!
//! Colors go by theme: rammi.toml's `[themes.<name>]` define them (`colors::themes`), and
//! `[colors] theme = "<name>"` picks one. A file naming a theme drops the colors of the
//! layers under it; colors it sets itself override its theme.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use serde::Serialize;
use serde::de::DeserializeOwned;
use toml::{Table, Value};

/// The top-level keys rammi.toml can set.
pub const SHARED: &[&str] = &["colors", "frame", "frame_style", "host", "panel"];

/// `[panel]` keys that are each widget's own: rammi.toml can't set them, and saves always
/// keep them.
const PANEL_OWN: &[&str] = &["x", "y", "width", "height", "output", "place", "look"];

fn has(list: &[&str], key: &str) -> bool {
    list.contains(&key)
}

pub fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn default_path(app: &str) -> PathBuf {
    config_home().join(app).join("config.toml")
}

/// Names another rammi.toml, e.g. a test one (the bench's).
pub const SHARED_ENV: &str = "RAMMI_CONFIG";

/// rammi.toml: `$RAMMI_CONFIG` if set, else `$XDG_CONFIG_HOME/rammi/rammi.toml`.
pub fn shared_path() -> PathBuf {
    match std::env::var_os(SHARED_ENV) {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => config_home().join("rammi").join("rammi.toml"),
    }
}

/// Where the draft of the config file `path` is kept: a copy with changes not saved yet,
/// made by a settings editor. While it exists, the file's readers and writers here use it
/// in place of the file (`current`), so a running widget shows and keeps the unsaved
/// state; the editor then copies it over the file (save) or removes it (discard). Under
/// `$XDG_RUNTIME_DIR`, so a draft never outlives the session.
pub fn draft_path(path: &Path) -> PathBuf {
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let name = full.to_string_lossy().replace('/', "%");
    draft_dir().join(name)
}

/// The folder of the drafts (`draft_path`).
pub fn draft_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join("rammi")
        .join("draft")
}

/// `path`'s draft if it has one, else `path`: the file to read and to write.
pub fn current(path: &Path) -> PathBuf {
    let draft = draft_path(path);
    if draft.is_file() {
        draft
    } else {
        path.to_path_buf()
    }
}

/// Whether `file` says where its panel goes.
pub fn has_place(file: &Path) -> bool {
    let table = read(&current(file)).unwrap_or_default();
    let panel = table.get("panel").and_then(Value::as_table);
    panel.is_some_and(|p| ["x", "y", "place"].iter().any(|k| p.contains_key(*k)))
}

/// Adds a panel's place to `file`, leaving the rest of its text (comments too) alone.
pub fn save_place(file: &Path, x: i32, y: i32) -> io::Result<()> {
    let file = current(file);
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let text = with_place(&text, x, y);
    // Something this doesn't handle (an inline table): better no place than a broken file.
    if text.parse::<Table>().is_err() {
        return Err(io::Error::other("[panel] isn't a plain table"));
    }
    write_atomic(&file, &text)
}

fn with_place(text: &str, x: i32, y: i32) -> String {
    let place = format!("x = {x}\ny = {y}\n");
    let mut out = String::new();
    let mut placed = false;
    for line in text.lines() {
        out += line;
        out.push('\n');
        let head = line.split('#').next().unwrap_or_default().trim();
        if !placed && head == "[panel]" {
            out += &place;
            placed = true;
        }
    }
    if !placed {
        if !out.is_empty() {
            out.push('\n');
        }
        out += &format!("[panel]\n{place}");
    }
    out
}

/// A file's table: empty if it's missing; an error if unreadable or invalid, so a typo
/// never gets overwritten by the next save.
fn read(path: &Path) -> Result<Table, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => text.parse().map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Table::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// The shared part of rammi.toml: its `SHARED` keys, without the panel's own.
fn shared_from(path: &Path) -> Result<Table, String> {
    let mut t = read(path)?;
    t.retain(|k, _| has(SHARED, k));
    if let Some(Value::Table(p)) = t.get_mut("panel") {
        p.retain(|k, _| !has(PANEL_OWN, k));
    }
    Ok(t)
}

/// `over` on top of `base`, tables merged key by key.
fn merge(base: &mut Table, over: Table) {
    for (k, v) in over {
        match (base.get_mut(&k), v) {
            (Some(Value::Table(b)), Value::Table(o)) => merge(b, o),
            (_, v) => {
                base.insert(k, v);
            }
        }
    }
}

/// The widget's file at `path` over rammi.toml's shared keys, before serde fills in the
/// defaults. For apps that look at what the files give (e.g. whether a size is set). It
/// becomes what the next `save` to `path` compares against: the config the app now holds
/// came from this read. To look at the files without that, use `peek`.
pub fn table(path: &Path) -> Result<Table, String> {
    let t = peek(path)?;
    remember(path, t.clone());
    Ok(t)
}

/// Like `table`, without changing what `save` compares against: for a read that doesn't
/// replace the app's config (e.g. taking only the panel's look from it).
pub fn peek(path: &Path) -> Result<Table, String> {
    layered(
        &shared_from(&current(&shared_path()))?,
        read(&current(path))?,
    )
}

/// Per config file, the layered table the app's config last matched: as read, then as
/// last saved. `save` writes only what changed since.
static BASES: LazyLock<Mutex<HashMap<PathBuf, Table>>> = LazyLock::new(Mutex::default);

fn remember(path: &Path, t: Table) {
    BASES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(path.to_path_buf(), t);
}

fn base(path: &Path) -> Option<Table> {
    let bases = BASES.lock().unwrap_or_else(|e| e.into_inner());
    bases.get(path).cloned()
}

fn layered(shared: &Table, own: Table) -> Result<Table, String> {
    let mut t = shared.clone();
    if theme_of(&own).is_some()
        && let Some(Value::Table(c)) = t.get_mut("colors")
    {
        c.clear();
    }
    merge(&mut t, own);
    let theme = theme_of(&t).and_then(theme_table);
    if let (Some(Value::Table(c)), Some(theme)) = (t.get_mut("colors"), theme) {
        for (k, v) in theme {
            if !c.contains_key(&k) {
                c.insert(k, v);
            }
        }
    }
    Ok(t)
}

/// The theme a table's `[colors]` names.
fn theme_of(t: &Table) -> Option<&str> {
    t.get("colors")?.get("theme")?.as_str()
}

/// The `[colors]` table of the theme called `name`.
fn theme_table(name: &str) -> Option<Table> {
    to_table(&crate::colors::theme(name)?.colors).ok()
}

pub fn from_table<T: DeserializeOwned>(t: Table, path: &Path) -> Result<T, String> {
    t.try_into().map_err(|e| format!("{}: {e}", path.display()))
}

/// The widget's settings: its file over rammi.toml over the defaults.
pub fn load<T: DeserializeOwned + Serialize + Default>(path: &Path) -> Result<T, String> {
    let t = with_defaults::<T>(table(path)?);
    remember(path, t.clone());
    from_table(t, path)
}

/// `t` over the app's own defaults (`T::default()`), tables merged key by key. Serde alone
/// fills a table the files give only in part (rammi.toml's `[panel]`, say) from that
/// table's type's defaults, and a flattened block from its own type's: the app's (a
/// widget's panel size, its look) would be lost. Colors are left to the themes.
pub fn with_defaults<T: Serialize + Default>(t: Table) -> Table {
    let Ok(mut base) = to_table(&T::default()) else {
        return t;
    };
    base.remove("colors");
    merge(&mut base, t);
    base
}

/// Writes `value` minus what rammi.toml (or the defaults) already gives, through a
/// temporary file, so a crash never leaves half a config.
///
/// When `path` was read in this process (`load`, `table`), only the keys whose value changed
/// since that read (or the last save) are written, over the file as it is now: keys another
/// program changed meanwhile keep its values. A file that became invalid meanwhile is an
/// error and stays as it is. Never read here, the file is replaced as a whole.
pub fn save<T: Serialize + DeserializeOwned + Default>(path: &Path, value: &T) -> io::Result<()> {
    // An unreadable rammi.toml failed the load already; here it only means less is trimmed.
    let shared = shared_from(&current(&shared_path())).unwrap_or_default();
    let file_path = current(path);
    let mine = own_part(value, &shared)?;
    let now = to_table(value)?;
    let was = base(path).and_then(|t| t.try_into::<T>().ok());
    let out = match was {
        Some(was) => {
            let mut file = read(&file_path).map_err(io::Error::other)?;
            let mut changed = Vec::new();
            changes(&to_table(&was)?, &now, &mut Vec::new(), &mut changed);
            for key in &changed {
                match lookup(&mine, key) {
                    Some(v) => put(&mut file, key, v.clone()),
                    None => drop_key(&mut file, key),
                }
            }
            file
        }
        None => mine,
    };
    let text = toml::to_string_pretty(&out).map_err(io::Error::other)?;
    write_atomic(&file_path, &text)?;
    remember(path, now);
    Ok(())
}

/// Replaces `path` with `text` through a temporary file beside it, so a crash or a full
/// disk never leaves half a file: the folder is made if missing, a symlink's target is
/// replaced and the link kept, and the file keeps its permissions. The temporary file is
/// named for this process, since a widget and a settings panel may save the same file.
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    // A device or pipe (/dev/null in tests) is written to, not replaced.
    if std::fs::metadata(&target).is_ok_and(|m| !m.is_file()) {
        return std::fs::write(&target, text);
    }
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::other("not a file name"))?
        .to_string_lossy()
        .into_owned();
    let tmp = target.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        if let Ok(meta) = std::fs::metadata(&target) {
            std::fs::set_permissions(&tmp, meta.permissions())?;
        }
        std::fs::rename(&tmp, &target)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// The paths of the values that differ between `a` and `b`, tables compared key by key
/// (an array, even of tables, is one value).
fn changes(a: &Table, b: &Table, at: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    let keys = a.keys().chain(b.keys().filter(|k| !a.contains_key(*k)));
    for k in keys {
        at.push(k.clone());
        match (a.get(k), b.get(k)) {
            (Some(Value::Table(x)), Some(Value::Table(y))) => changes(x, y, at, out),
            (x, y) if x != y => out.push(at.clone()),
            _ => {}
        }
        at.pop();
    }
}

fn lookup<'a>(t: &'a Table, key: &[String]) -> Option<&'a Value> {
    let (last, parents) = key.split_last()?;
    let mut t = t;
    for k in parents {
        t = t.get(k)?.as_table()?;
    }
    t.get(last)
}

fn put(t: &mut Table, key: &[String], v: Value) {
    let Some((last, parents)) = key.split_last() else {
        return;
    };
    let mut t = t;
    for k in parents {
        let entry = t
            .entry(k.clone())
            .or_insert_with(|| Value::Table(Table::new()));
        if !entry.is_table() {
            *entry = Value::Table(Table::new());
        }
        let Value::Table(next) = entry else {
            return;
        };
        t = next;
    }
    t.insert(last.clone(), v);
}

/// Removes `key`, and the tables it leaves empty.
fn drop_key(t: &mut Table, key: &[String]) {
    let Some((first, rest)) = key.split_first() else {
        return;
    };
    if rest.is_empty() {
        t.remove(first);
        return;
    }
    if let Some(Value::Table(sub)) = t.get_mut(first) {
        drop_key(sub, rest);
        if sub.is_empty() {
            t.remove(first);
        }
    }
}

fn to_table<T: Serialize>(value: &T) -> io::Result<Table> {
    let mut t = Table::try_from(value).map_err(io::Error::other)?;
    t.iter_mut().for_each(|(_, v)| short_floats(v));
    Ok(t)
}

/// An f32 lands in the table widened (`0.35` as `0.3499999940395355`); this writes it back
/// as the f32's shortest decimal.
fn short_floats(v: &mut Value) {
    match v {
        Value::Float(f) if (*f as f32) as f64 == *f => {
            *f = (*f as f32).to_string().parse().unwrap_or(*f);
        }
        Value::Table(t) => t.iter_mut().for_each(|(_, v)| short_floats(v)),
        Value::Array(a) => a.iter_mut().for_each(short_floats),
        _ => {}
    }
}

/// `value`'s table without the shared keys that match rammi.toml or the defaults. The
/// comparison goes through `T`, so `0.85` in rammi.toml matches an f32 `0.85`.
fn own_part<T: Serialize + DeserializeOwned + Default>(
    value: &T,
    shared: &Table,
) -> io::Result<Table> {
    let given: T = layered(shared, Table::new())
        .and_then(|t| t.try_into().map_err(|e: toml::de::Error| e.to_string()))
        .unwrap_or_default();
    let given = to_table(&given)?;
    let mut own = to_table(value)?;
    let theme = theme_of(&own).and_then(theme_table);
    if let (Some(Value::Table(c)), Some(theme)) = (own.get_mut("colors"), theme) {
        c.retain(|k, v| k == "theme" || theme.get(k) != Some(v));
    }
    for key in SHARED {
        let Some(mine) = own.get_mut(*key) else {
            continue;
        };
        match (mine, given.get(*key)) {
            (Value::Table(m), Some(Value::Table(g))) => {
                // `look = "own"`: the panel keeps its look even where it matches rammi.toml.
                let own_look = m.get("look").and_then(Value::as_str) == Some("own");
                let keep = |k: &str| {
                    *key == "panel"
                        && (has(PANEL_OWN, k) || (own_look && has(crate::panel::LOOK_KEYS, k)))
                };
                m.retain(|k, v| keep(k) || g.get(k) != Some(v));
                if m.is_empty() {
                    own.remove(*key);
                }
            }
            (m, Some(g)) if m == g => {
                own.remove(*key);
            }
            _ => {}
        }
    }
    Ok(own)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Look {
        border: String,
        tint: f32,
    }

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Pan {
        x: i32,
        tint: f32,
        font_size: f32,
    }

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct App {
        count: u32,
        colors: Look,
        panel: Pan,
    }

    fn table(text: &str) -> Table {
        text.parse().unwrap()
    }

    #[test]
    fn a_draft_stands_in_for_its_file_until_it_is_removed() {
        #[derive(Debug, Default, PartialEq, Serialize, serde::Deserialize)]
        #[serde(default)]
        struct C {
            n: i32,
            word: String,
        }
        let dir = std::env::temp_dir().join(format!("rammi-draft-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "n = 1\n").unwrap();
        assert_eq!(current(&path), path);
        let draft = draft_path(&path);
        std::fs::create_dir_all(draft.parent().unwrap()).unwrap();
        std::fs::write(&draft, "n = 2\n").unwrap();
        assert_eq!(current(&path), draft);
        let mut c: C = load(&path).unwrap();
        assert_eq!(c.n, 2, "read from the draft");
        c.word = "kept".into();
        save(&path, &c).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "n = 1\n",
            "the file stays"
        );
        assert!(
            std::fs::read_to_string(&draft)
                .unwrap()
                .contains("word = \"kept\"")
        );
        std::fs::remove_file(&draft).unwrap();
        assert_eq!(load::<C>(&path).unwrap().n, 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_widgets_file_wins_key_by_key_over_the_shared_one() {
        let shared =
            table("[colors]\nborder = \"#111111\"\ntint = 0.5\n[panel]\nfont_size = 9.0\n");
        let own = table("count = 3\n[colors]\nborder = \"#222222\"\n");
        let app: App = layered(&shared, own).unwrap().try_into().unwrap();
        assert_eq!(app.count, 3);
        assert_eq!(app.colors.border, "#222222");
        assert_eq!(app.colors.tint, 0.5);
        assert_eq!(app.panel.font_size, 9.0);
    }

    #[test]
    fn saving_keeps_only_what_differs_from_the_shared_file_and_the_defaults() {
        let shared = table("[colors]\nborder = \"#111111\"\ntint = 0.85\n");
        let mut app: App = layered(&shared, Table::new()).unwrap().try_into().unwrap();
        app.count = 2;
        app.panel.x = 0;
        app.panel.font_size = 11.0;
        let own = own_part(&app, &shared).unwrap();
        assert_eq!(
            toml::to_string(&own).unwrap(),
            "count = 2\n\n[panel]\nx = 0\nfont_size = 11.0\n"
        );
        app.colors.border = "#333333".into();
        let own = own_part(&app, &shared).unwrap();
        assert_eq!(
            own["colors"].as_table().unwrap().len(),
            1,
            "only the changed color"
        );
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Blocky {
        shape: String,
        dots: u32,
    }

    impl Default for Blocky {
        fn default() -> Blocky {
            Blocky {
                shape: "round".into(),
                dots: 32,
            }
        }
    }

    /// An app whose defaults differ from its parts' own.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Sized {
        panel: Pan,
        #[serde(flatten)]
        look: Blocky,
    }

    impl Default for Sized {
        fn default() -> Sized {
            Sized {
                panel: Pan {
                    x: 60,
                    tint: 0.2,
                    font_size: 12.0,
                },
                look: Blocky {
                    shape: "square".into(),
                    dots: 96,
                },
            }
        }
    }

    #[test]
    fn a_shared_panel_keeps_the_apps_own_defaults_for_the_rest() {
        let shared = table(
            "[panel]
tint = 0.5
",
        );
        let own = table("dots = 160\n");
        let t = with_defaults::<Sized>(layered(&shared, own).unwrap());
        let app: Sized = t.try_into().unwrap();
        assert_eq!(
            (app.panel.x, app.panel.tint, app.panel.font_size),
            (60, 0.5, 12.0),
            "the app's x and font size, rammi.toml's tint"
        );
        assert_eq!((app.look.shape.as_str(), app.look.dots), ("square", 160));
        // Without it, serde fills in the parts' own defaults.
        let plain: Sized = layered(&shared, table("dots = 160\n"))
            .unwrap()
            .try_into()
            .unwrap();
        assert_eq!((plain.panel.x, plain.look.shape.as_str()), (0, "round"));
    }

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Themed {
        colors: crate::colors::Colors,
    }

    #[test]
    fn an_atomic_write_keeps_a_symlink_and_leaves_no_temp_file() {
        let d = std::env::temp_dir().join(format!("rammi-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("real")).unwrap();
        let real = d.join("real/rammi.toml");
        std::fs::write(&real, "old").unwrap();
        let link = d.join("rammi.toml");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write_atomic(&link, "new").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "new");
        assert_eq!(std::fs::read_dir(d.join("real")).unwrap().count(), 1);
        write_atomic(&d.join("made/x.toml"), "x").unwrap();
        assert_eq!(std::fs::read_to_string(d.join("made/x.toml")).unwrap(), "x");
        write_atomic(Path::new("/dev/null"), "x").unwrap();
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_theme_fills_the_colors_a_file_leaves_out() {
        let shared = table("[colors]\ntheme = \"dracula\"\n");
        let app: Themed = layered(&shared, Table::new()).unwrap().try_into().unwrap();
        assert_eq!(app.colors.border, "#bd93f9");
        let own = table("[colors]\ntheme = \"nord\"\ntext = \"#010203\"\n");
        let app: Themed = layered(&shared, own).unwrap().try_into().unwrap();
        assert_eq!(app.colors.border, "#88c0d0");
        assert_eq!(app.colors.text, "#010203");
        let shared = table("[colors]\ntheme = \"dracula\"\nborder = \"#000001\"\n");
        let own = table("[colors]\ntheme = \"nord\"\n");
        let app: Themed = layered(&shared, own).unwrap().try_into().unwrap();
        assert_eq!(
            app.colors.border, "#88c0d0",
            "a theme drops the colors under it"
        );
    }

    #[test]
    fn saving_a_theme_keeps_its_name_and_only_the_colors_set_over_it() {
        let shared = table("[colors]\ntheme = \"dracula\"\n");
        let mut app: Themed = layered(&shared, Table::new()).unwrap().try_into().unwrap();
        assert!(
            own_part(&app, &shared).unwrap().is_empty(),
            "the shared theme"
        );
        app.colors = crate::colors::theme("nord").unwrap().colors.clone();
        assert_eq!(
            toml::to_string(&own_part(&app, &shared).unwrap()).unwrap(),
            "[colors]\ntheme = \"nord\"\n"
        );
        app.colors.text = "#010203".into();
        let own = own_part(&app, &shared).unwrap();
        assert_eq!(own["colors"].as_table().unwrap().len(), 2);
    }

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Paneled {
        panel: crate::panel::Panel,
    }

    #[test]
    fn an_own_look_keeps_its_keys_on_save_and_a_shared_one_drops_matching_ones() {
        let shared = table("[panel]\ntint = 0.5\nblur = 10\n");
        let own = table("[panel]\nx = 3\nlook = \"own\"\ntint = 0.5\nblur = 10\n");
        let app: Paneled = layered(&shared, own).unwrap().try_into().unwrap();
        let saved = own_part(&app, &shared).unwrap();
        let p = saved["panel"].as_table().unwrap();
        for k in crate::panel::LOOK_KEYS.iter().chain(&["look", "x"]) {
            assert!(p.contains_key(*k), "{k} kept in {p:?}");
        }
        assert!(!p.contains_key("font_size"), "not a look key");

        let mut app: Paneled = layered(&shared, Table::new()).unwrap().try_into().unwrap();
        assert_eq!(app.panel.blur, 10, "blur is shared like tint");
        app.panel.x = 3;
        let saved = own_part(&app, &shared).unwrap();
        let p = saved["panel"].as_table().unwrap();
        assert_eq!(p["x"].as_integer(), Some(3));
        for k in crate::panel::LOOK_KEYS.iter().chain(&["look"]) {
            assert!(!p.contains_key(*k), "{k} follows rammi.toml: {p:?}");
        }
    }

    #[test]
    fn rammi_toml_cant_make_a_look_own() {
        let dir = std::env::temp_dir().join(format!("rammi-config-look-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rammi.toml");
        std::fs::write(&path, "[panel]\nlook = \"own\"\nblur = 4\n").unwrap();
        let shared = shared_from(&path).unwrap();
        assert_eq!(toml::to_string(&shared).unwrap(), "[panel]\nblur = 4\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Clock {
        seconds: bool,
        font: String,
    }

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Widget {
        count: u32,
        size: String,
        clock: Clock,
    }

    /// The file as a widget would load it, without loading it (which would move what the
    /// next save compares against).
    fn read_back(path: &Path) -> Widget {
        from_table(peek(path).unwrap(), path).unwrap()
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rammi-merge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("config.toml")
    }

    #[test]
    fn a_save_keeps_what_another_program_changed_since_the_load() {
        let path = scratch("other");
        std::fs::write(&path, "count = 1\n[clock]\nfont = \"thin\"\n").unwrap();
        let mut w: Widget = load(&path).unwrap();
        // rada edits the file while the widget runs.
        std::fs::write(
            &path,
            "count = 1\nsize = \"large\"\n[clock]\nfont = \"bold\"\n",
        )
        .unwrap();
        w.clock.seconds = true;
        save(&path, &w).unwrap();
        let back = read_back(&path);
        assert_eq!(back.size, "large", "the other edit stays");
        assert_eq!(back.clock.font, "bold", "a key next to the changed one too");
        assert!(back.clock.seconds, "the widget's own change");

        // Its next save compares against what it saved, not what it first read.
        std::fs::write(&path, "size = \"small\"\n[clock]\nseconds = true\n").unwrap();
        w.count = 7;
        save(&path, &w).unwrap();
        let back = read_back(&path);
        assert_eq!((back.count, back.size.as_str()), (7, "small"));
        assert_eq!(back.clock.font, "", "the file's own value");
    }

    #[test]
    fn the_widgets_own_change_wins() {
        let path = scratch("wins");
        std::fs::write(&path, "count = 3\nsize = \"large\"\n").unwrap();
        let mut w: Widget = load(&path).unwrap();
        std::fs::write(&path, "count = 5\nsize = \"medium\"\n").unwrap();
        w.size = "small".into();
        w.count = 0;
        save(&path, &w).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "count = 0\nsize = \"small\"\n",
            "only the changed keys, over the file"
        );
    }

    #[test]
    fn peeking_keeps_what_a_save_compares_against() {
        let path = scratch("peek");
        let mut w: Widget = load(&path).unwrap();
        std::fs::write(&path, "count = 9\n").unwrap();
        peek(&path).unwrap();
        w.size = "small".into();
        save(&path, &w).unwrap();
        let back = read_back(&path);
        assert_eq!((back.count, back.size.as_str()), (9, "small"));
    }

    #[test]
    fn a_file_never_read_is_replaced_and_a_broken_one_kept() {
        let path = scratch("whole");
        std::fs::write(&path, "count = 9\n").unwrap();
        let w = Widget {
            size: "small".into(),
            ..Widget::default()
        };
        save(&path, &w).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("count = 0") && text.contains("[clock]"),
            "{text}"
        );

        let w: Widget = load(&path).unwrap();
        std::fs::write(&path, "count = [\n").unwrap();
        assert!(save(&path, &w).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "count = [\n");
    }

    #[test]
    fn the_shared_file_cant_set_a_panels_place() {
        let dir = std::env::temp_dir().join(format!("rammi-config-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rammi.toml");
        std::fs::write(&path, "count = 9\n[panel]\nx = 50\ntint = 0.4\n").unwrap();
        let shared = shared_from(&path).unwrap();
        assert_eq!(toml::to_string(&shared).unwrap(), "[panel]\ntint = 0.4\n");
        std::fs::write(&path, "[panel\n").unwrap();
        assert!(
            shared_from(&path).is_err(),
            "a typo is an error, not the defaults"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_place_is_added_without_touching_the_rest() {
        assert_eq!(with_place("", 40, 174), "[panel]\nx = 40\ny = 174\n");
        assert_eq!(
            with_place("size = \"wide\" # mine\n", 1, 2),
            "size = \"wide\" # mine\n\n[panel]\nx = 1\ny = 2\n"
        );
        assert_eq!(
            with_place("[panel] # look\ntint = 0.5\n\n[host]\n", 1, 2),
            "[panel] # look\nx = 1\ny = 2\ntint = 0.5\n\n[host]\n"
        );
        let file = std::env::temp_dir().join(format!("rammi-place-{}.toml", std::process::id()));
        assert!(!has_place(&file));
        save_place(&file, 3, 4).unwrap();
        assert!(has_place(&file));
        std::fs::write(&file, "panel = { tint = 0.5 }\n").unwrap();
        assert!(save_place(&file, 3, 4).is_err());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "panel = { tint = 0.5 }\n"
        );
        std::fs::remove_file(&file).unwrap();
    }
}

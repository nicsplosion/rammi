//! Editing TOML files in place: rammi.toml and the widgets' own files keep their comments,
//! key order and every key this program doesn't set (toml_edit).

use std::io;
use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item, Table, Value};

/// A TOML file as text, ready to be changed and written back.
pub struct Doc {
    pub path: PathBuf,
    pub doc: DocumentMut,
}

impl Doc {
    /// The file at `path`; empty if it's missing. A file that isn't valid TOML is an error,
    /// so it never gets overwritten.
    pub fn load(path: &Path) -> Result<Doc, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let doc = text
            .parse::<DocumentMut>()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Doc {
            path: path.to_path_buf(),
            doc,
        })
    }

    /// Writes the file through a temporary one, so a crash never leaves half a file.
    pub fn save(&self) -> io::Result<()> {
        rammi::config::write_atomic(&self.path, &self.doc.to_string())
    }

    /// `key` at the top (`table` `None`) or in `[table]`.
    pub fn get(&self, table: Option<&str>, key: &str) -> Option<&Value> {
        match table {
            None => self.doc.get(key)?.as_value(),
            Some(t) => self.doc.get(t)?.as_table_like()?.get(key)?.as_value(),
        }
    }

    /// `key`'s item at the top or in `[table]`: a value, or a table (`[panel.aberration]`).
    pub fn item(&self, table: Option<&str>, key: &str) -> Option<&Item> {
        let item = match table {
            None => self.doc.get(key)?,
            Some(t) => self.doc.get(t)?.as_table_like()?.get(key)?,
        };
        (!item.is_none()).then_some(item)
    }

    /// Sets `sub` inside `key` when `key` is a table (or an inline one); false when it isn't.
    pub fn set_in_table(
        &mut self,
        table: Option<&str>,
        key: &str,
        sub: &str,
        value: Value,
    ) -> bool {
        let Some(t) = self.table_mut(table, false) else {
            return false;
        };
        let Some(inner) = t.get_mut(key).and_then(Item::as_table_like_mut) else {
            return false;
        };
        match inner.get_mut(sub).and_then(Item::as_value_mut) {
            Some(old) => {
                let mut value = value;
                *value.decor_mut() = old.decor().clone();
                *old = value;
            }
            None => {
                inner.insert(sub, Item::Value(value));
            }
        }
        true
    }

    /// Puts `item` at `key` in `[table]` (a new table if needed), as it is: for copying a
    /// value or a table from another file.
    pub fn put(&mut self, table: Option<&str>, key: &str, item: Item) {
        if let Some(t) = self.table_mut(table, true) {
            t.insert(key, item);
        }
    }

    /// Sets `key` to `value`. An existing value keeps its place and its trailing comment;
    /// a new key goes at the end of its table (a new table at the end of the file).
    pub fn set(&mut self, table: Option<&str>, key: &str, mut value: Value) {
        let Some(t) = self.table_mut(table, true) else {
            return;
        };
        // In place: replacing the entry would drop the comments above the key.
        if let Some(old) = t.get_mut(key).and_then(Item::as_value_mut) {
            *value.decor_mut() = old.decor().clone();
            *old = value;
            return;
        }
        t.insert(key, Item::Value(value));
    }

    /// Removes `key`; a table it leaves empty goes too.
    pub fn remove(&mut self, table: Option<&str>, key: &str) {
        let Some(t) = self.table_mut(table, false) else {
            return;
        };
        t.remove(key);
        if let Some(name) = table
            && t.is_empty()
        {
            self.doc.remove(name);
        }
    }

    /// Which of `keys` `[table]` sets.
    pub fn present(&self, table: &str, keys: &[&str]) -> Vec<String> {
        keys.iter()
            .filter(|k| self.get(Some(table), k).is_some())
            .map(|k| k.to_string())
            .collect()
    }

    fn table_mut(&mut self, table: Option<&str>, create: bool) -> Option<&mut Table> {
        let root = self.doc.as_table_mut();
        let Some(name) = table else {
            return Some(root);
        };
        if create && !root.contains_key(name) {
            root.insert(name, Item::Table(Table::new()));
        }
        root.get_mut(name)?.as_table_mut()
    }
}

/// A number as TOML writes it best: an f64 rounded to 4 decimals, so steps of 0.05 stay
/// `0.4`, not `0.39999999999999997`.
pub fn float(v: f64) -> Value {
    Value::from((v * 10_000.0).round() / 10_000.0)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A scratch folder of its own for each test, under the system's temp folder.
    pub fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "{}-test-{}-{name}",
            env!("CARGO_PKG_NAME"),
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub const RAMMI_TOML: &str = r##"# Shared by every rammi panel.

# off, or auto: no border inside tmux and zellij.
frame = "on"

# CPU cores for heavy drawing.
threads = 0

# The theme, from [themes] at the end.
[colors]
theme = "rammi"

# How the desktop panels look.
[panel]
font_size = 10.0
# Opacity of the inside, 0-1.
tint = 0.35  # see-through
# corner_radius = 9.0
draga = "draga"

# The themes.
[themes.rammi]
border = "#ff40b6"
text = "#eeeeee"
accent = "#ff40b6"
gradient = ["#4897d4", "#5474e8", "#ff40b6"]

[themes.nord]
border = "#88c0d0"
text = "#eceff4"
accent = "#a3be8c"
gradient = ["#5e81ac"]

[gradients]
mono = ["#eeeeee"]
"##;

    #[test]
    fn edits_keep_comments_order_and_other_keys() {
        let dir = scratch("doc");
        let path = dir.join("rammi.toml");
        std::fs::write(&path, RAMMI_TOML).unwrap();
        let mut d = Doc::load(&path).unwrap();
        d.set(Some("colors"), "theme", "nord".into());
        d.set(Some("panel"), "tint", float(0.35 + 0.05));
        d.set(Some("panel"), "corner_radius", float(4.0));
        d.set(None, "frame", "auto".into());
        d.set(None, "threads", 4.into());
        d.save().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let want = RAMMI_TOML
            .replace("theme = \"rammi\"", "theme = \"nord\"")
            .replace("tint = 0.35  # see-through", "tint = 0.4  # see-through")
            .replace(
                "draga = \"draga\"\n",
                "draga = \"draga\"\ncorner_radius = 4.0\n",
            )
            .replace("frame = \"on\"", "frame = \"auto\"")
            .replace("threads = 0", "threads = 4");
        assert_eq!(text, want);
        let back = Doc::load(&path).unwrap();
        assert_eq!(
            back.get(Some("panel"), "font_size")
                .and_then(Value::as_float),
            Some(10.0)
        );
        assert_eq!(
            back.get(None, "threads").and_then(Value::as_integer),
            Some(4)
        );
    }

    #[test]
    fn removing_the_last_key_drops_its_table() {
        let dir = scratch("remove");
        let path = dir.join("config.toml");
        std::fs::write(&path, "size = \"large\"\n\n[colors]\ntheme = \"nord\"\n").unwrap();
        let mut d = Doc::load(&path).unwrap();
        d.remove(Some("colors"), "theme");
        assert_eq!(d.doc.to_string(), "size = \"large\"\n");
    }

    #[test]
    fn a_missing_file_is_empty_and_a_broken_one_an_error() {
        let dir = scratch("missing");
        let d = Doc::load(&dir.join("nope.toml")).unwrap();
        assert!(d.doc.is_empty());
        let bad = dir.join("bad.toml");
        std::fs::write(&bad, "theme = \n").unwrap();
        assert!(Doc::load(&bad).is_err());
    }
}

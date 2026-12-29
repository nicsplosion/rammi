//! The notes on disk: a folder whose `.md` files are the notes, each named for its title.
//! `.tabs.toml` beside them keeps the tabs' order and which one is open; a closed note
//! moves to `closed/`. Nothing here is touched while `memory` is set (`--sample`).

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

const EXT: &str = "md";
const ORDER: &str = ".tabs.toml";
const CLOSED: &str = "closed";
/// A title's longest length, in characters.
pub const TITLE_MAX: usize = 40;

/// What a file looked like when it was last read or written: a change means someone else
/// wrote it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

/// The tabs' order and the open one, by title.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Order {
    pub open: String,
    pub tabs: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Store {
    pub folder: PathBuf,
    /// Keep everything in memory: no file is read or written.
    pub memory: bool,
}

impl Store {
    pub fn new(folder: PathBuf) -> Store {
        Store {
            folder,
            memory: false,
        }
    }

    pub fn path(&self, title: &str) -> PathBuf {
        self.folder.join(format!("{title}.{EXT}"))
    }

    /// The titles of the notes in the folder: in the saved order, then any others by name.
    /// A missing folder has none.
    pub fn titles(&self) -> Vec<String> {
        if self.memory {
            return Vec::new();
        }
        let mut found: Vec<String> = std::fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let path = e.path();
                let name = path.file_stem()?.to_str()?;
                let note = path.extension().is_some_and(|x| x == EXT)
                    && !name.starts_with('.')
                    && path.is_file();
                note.then(|| name.to_string())
            })
            .collect();
        found.sort_by_key(|t| t.to_lowercase());
        let mut titles: Vec<String> = Vec::new();
        for t in self.order().tabs.into_iter().chain(found.clone()) {
            if found.contains(&t) && !titles.contains(&t) {
                titles.push(t);
            }
        }
        titles
    }

    pub fn order(&self) -> Order {
        if self.memory {
            return Order::default();
        }
        std::fs::read_to_string(self.folder.join(ORDER))
            .ok()
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Keeps the order, unless it is already what the file says.
    pub fn save_order(&self, order: &Order) -> io::Result<()> {
        if self.memory || *order == self.order() {
            return Ok(());
        }
        let text = toml::to_string(order).map_err(io::Error::other)?;
        rammi::config::write_atomic(&self.folder.join(ORDER), &text)
    }

    pub fn stamp(&self, title: &str) -> Option<Stamp> {
        if self.memory {
            return None;
        }
        let meta = std::fs::metadata(self.path(title)).ok()?;
        Some(Stamp {
            modified: meta.modified().ok(),
            len: meta.len(),
        })
    }

    pub fn read(&self, title: &str) -> io::Result<(String, Option<Stamp>)> {
        let bytes = std::fs::read(self.path(title))?;
        Ok((
            String::from_utf8_lossy(&bytes).into_owned(),
            self.stamp(title),
        ))
    }

    pub fn write(&self, title: &str, text: &str) -> io::Result<Option<Stamp>> {
        if self.memory {
            return Ok(None);
        }
        rammi::config::write_atomic(&self.path(title), text)?;
        Ok(self.stamp(title))
    }

    /// Renames a note's file (if it has one yet). `to` is a title `title` accepted.
    pub fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        if self.memory {
            return Ok(());
        }
        let (old, new) = (self.path(from), self.path(to));
        // A change of case only is the same file on a case-blind filesystem.
        if new.exists() && from.to_lowercase() != to.to_lowercase() {
            return Err(format!("there is a note called {to} already"));
        }
        if !old.exists() {
            return Ok(());
        }
        std::fs::rename(&old, &new).map_err(|e| format!("can't rename {from}: {e}"))
    }

    /// Takes a note out of the tabs: its file moves to `closed/` (under a name free there),
    /// or is deleted if it is empty. Returns where it went.
    pub fn close(&self, title: &str) -> Result<Option<PathBuf>, String> {
        let path = self.path(title);
        if self.memory || !path.exists() {
            return Ok(None);
        }
        let failed = |e: io::Error| format!("can't close {title}: {e}");
        let empty = std::fs::read(&path).is_ok_and(|b| b.iter().all(u8::is_ascii_whitespace));
        if empty {
            std::fs::remove_file(&path).map_err(failed)?;
            return Ok(None);
        }
        let dir = self.folder.join(CLOSED);
        std::fs::create_dir_all(&dir).map_err(failed)?;
        let to = (1..)
            .map(|n| match n {
                1 => dir.join(format!("{title}.{EXT}")),
                n => dir.join(format!("{title} {n}.{EXT}")),
            })
            .find(|p| !p.exists())
            .expect("an endless range");
        std::fs::rename(&path, &to).map_err(failed)?;
        Ok(Some(to))
    }

    /// Brings a closed note's file back under `title`.
    pub fn reopen(&self, from: &Path, title: &str) -> Result<(), String> {
        std::fs::rename(from, self.path(title)).map_err(|e| format!("can't reopen {title}: {e}"))
    }
}

/// `typed` as a title: one line that can be a file name. `Err` says why not.
pub fn title(typed: &str) -> Result<String, String> {
    let t: String = typed
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let t = t.trim().trim_end_matches('.').trim_end();
    if t.is_empty() {
        return Err("a note needs a title".into());
    }
    if t.contains(['/', '\\', '\0']) {
        return Err("a title can't have a slash in it".into());
    }
    if t.starts_with('.') {
        return Err("a title can't start with a dot".into());
    }
    Ok(t.chars()
        .take(TITLE_MAX)
        .collect::<String>()
        .trim_end()
        .into())
}

/// `base`, or `base 2`, `base 3`…: the first that none of `taken` has (case aside).
pub fn free_title(base: &str, taken: &[&str]) -> String {
    let free = |t: &str| !taken.iter().any(|x| x.to_lowercase() == t.to_lowercase());
    (1..)
        .map(|n| match n {
            1 => base.to_string(),
            n => format!("{base} {n}"),
        })
        .find(|t| free(t))
        .expect("an endless range")
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// An empty scratch folder, removed first if a failed run left it.
    pub fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("blad-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn lists_the_folders_notes_in_the_saved_order() {
        let store = Store::new(scratch("order"));
        assert!(store.titles().is_empty(), "no folder yet");
        for t in ["work", "Ideas", "shopping"] {
            store.write(t, "text\n").unwrap();
        }
        std::fs::write(store.folder.join("readme.txt"), "not a note").unwrap();
        assert_eq!(store.titles(), ["Ideas", "shopping", "work"]);
        let order = Order {
            open: "work".into(),
            tabs: vec!["work".into(), "gone".into(), "Ideas".into()],
        };
        store.save_order(&order).unwrap();
        assert_eq!(store.order(), order);
        assert_eq!(store.titles(), ["work", "Ideas", "shopping"]);
        std::fs::remove_dir_all(&store.folder).unwrap();
    }

    #[test]
    fn rename_keeps_other_notes_safe() {
        let store = Store::new(scratch("rename"));
        store.write("a", "one\n").unwrap();
        store.write("b", "two\n").unwrap();
        assert!(store.rename("a", "b").is_err());
        store.rename("a", "c").unwrap();
        assert_eq!(store.titles(), ["b", "c"]);
        assert_eq!(store.read("c").unwrap().0, "one\n");
        store.rename("never saved", "d").unwrap();
        assert_eq!(store.titles(), ["b", "c"]);
        std::fs::remove_dir_all(&store.folder).unwrap();
    }

    #[test]
    fn close_moves_a_note_away_and_reopen_brings_it_back() {
        let store = Store::new(scratch("close"));
        store.write("a", "one\n").unwrap();
        let first = store.close("a").unwrap().unwrap();
        store.write("a", "again\n").unwrap();
        let second = store.close("a").unwrap().unwrap();
        assert_ne!(first, second, "an earlier closed note is not replaced");
        assert!(store.titles().is_empty());
        store.reopen(&first, "a").unwrap();
        assert_eq!(store.read("a").unwrap().0, "one\n");
        store.write("blank", " \n").unwrap();
        assert_eq!(
            store.close("blank").unwrap(),
            None,
            "an empty note is deleted"
        );
        assert!(!store.path("blank").exists());
        std::fs::remove_dir_all(&store.folder).unwrap();
    }

    #[test]
    fn memory_touches_no_file() {
        let mut store = Store::new(scratch("memory"));
        store.memory = true;
        store.write("a", "one\n").unwrap();
        store.save_order(&Order::default()).unwrap();
        assert_eq!(store.close("a").unwrap(), None);
        assert!(!store.folder.exists());
    }

    #[test]
    fn titles_are_file_names() {
        assert_eq!(title("  shopping list \n").unwrap(), "shopping list");
        assert_eq!(title("v1.").unwrap(), "v1");
        assert!(title("a/b").is_err());
        assert!(title(".hidden").is_err());
        assert!(title("   ").is_err());
        assert_eq!(title(&"x".repeat(90)).unwrap().chars().count(), TITLE_MAX);
        assert_eq!(free_title("note", &["Note", "note 2"]), "note 3");
        assert_eq!(free_title("note", &[]), "note");
    }
}

//! Saving a theme into rammi.toml's `[themes]` (comments and the rest of the file kept), the
//! same block as text to share.

use std::fs;
use std::path::Path;

use rammi::colors::{BUILT_IN_THEMES, Colors};
use toml_edit::{Array, DocumentMut, Item, Table, value};

/// A theme name as a TOML key and in the settings: trimmed, at most 32 characters.
pub fn clean_name(name: &str) -> Option<String> {
    let n: String = name.trim().chars().take(32).collect();
    (!n.is_empty()).then_some(n)
}

/// Writes `colors` as `[themes.<name>]` into the file at `path`, replacing a theme of that
/// name. A file with no `[themes]` gets rammi's own first, since its `[themes]` replaces
/// them all.
pub fn save_theme(path: &Path, name: &str, colors: &Colors) -> Result<(), String> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut doc: DocumentMut = text
        .parse()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if !doc.contains_table("themes") {
        let built: DocumentMut = BUILT_IN_THEMES.parse().expect("themes.toml is valid");
        let mut themes = built["themes"].as_table().cloned().unwrap_or_default();
        themes.set_implicit(true);
        doc.insert("themes", Item::Table(themes));
    }
    let themes = doc["themes"]
        .as_table_mut()
        .ok_or_else(|| format!("{}: themes isn't a table", path.display()))?;
    themes.insert(name, Item::Table(theme_table(colors)));
    rammi::config::write_atomic(path, &doc.to_string())
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn theme_table(c: &Colors) -> Table {
    let mut t = Table::new();
    t.insert("border", value(&c.border));
    t.insert("text", value(&c.text));
    t.insert("accent", value(&c.accent));
    let mut g = Array::new();
    for s in &c.gradient {
        g.push(s.as_str());
    }
    t.insert("gradient", value(g));
    t
}

/// The theme as a rammi.toml block, to paste into another rammi.toml.
pub fn theme_block(name: &str, colors: &Colors) -> String {
    let mut doc = DocumentMut::new();
    let mut themes = Table::new();
    themes.set_implicit(true);
    themes.insert(name, Item::Table(theme_table(colors)));
    doc.insert("themes", Item::Table(themes));
    doc.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colors() -> Colors {
        Colors {
            theme: String::new(),
            border: "#112233".into(),
            text: "#eeeeee".into(),
            accent: "#ff8800".into(),
            alarm: "#ff5555".into(),
            gradient: vec!["#000011".into(), "#000022".into(), "#000033".into()],
        }
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("editor-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn saving_keeps_comments_and_replaces_a_theme_of_that_name() {
        let d = scratch("keep");
        let p = d.join("rammi.toml");
        fs::write(
            &p,
            "# mine\nthreads = 2\n\n[themes.dusk]\nborder = \"#000000\"\n\n[themes.other]\nborder = \"#123456\"\n",
        )
        .unwrap();
        save_theme(&p, "dusk", &colors()).unwrap();
        let text = fs::read_to_string(&p).unwrap();
        assert!(text.starts_with("# mine\nthreads = 2\n"), "{text}");
        let themes = rammi::colors::parse_themes(&text).unwrap();
        let names: Vec<&str> = themes.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["dusk", "other"]);
        assert_eq!(themes[0].colors.accent, "#ff8800");
        assert_eq!(themes[0].colors.gradient.len(), 3);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_file_without_themes_gets_rammis_own_first() {
        let d = scratch("new");
        let p = d.join("sub").join("rammi.toml");
        save_theme(&p, "dusk", &colors()).unwrap();
        let text = fs::read_to_string(&p).unwrap();
        let themes = rammi::colors::parse_themes(&text).unwrap();
        let built = rammi::colors::parse_themes(BUILT_IN_THEMES).unwrap();
        assert_eq!(themes.len(), built.len() + 1);
        assert_eq!(themes[0].name, built[0].name, "rammi's stay first");
        assert_eq!(themes.last().unwrap().name, "dusk");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_block_reads_back_as_the_theme() {
        let block = theme_block("my theme", &colors());
        assert!(block.contains("[themes.\"my theme\"]"), "{block}");
        let t = rammi::colors::parse_themes(&block).unwrap();
        assert_eq!(
            (t[0].name.as_str(), t[0].colors.border.as_str()),
            ("my theme", "#112233")
        );
    }

    #[test]
    fn names_are_trimmed_and_not_empty() {
        assert_eq!(clean_name("  dusk "), Some("dusk".into()));
        assert_eq!(clean_name("   "), None);
        assert_eq!(clean_name(&"x".repeat(40)).unwrap().len(), 32);
    }
}

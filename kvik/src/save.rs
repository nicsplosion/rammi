//! Saving the picture as kvik draws it: where (the pictures folder's `kvik/`), under what
//! name (the source's, never over an existing file) and as PNG.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

/// How wide a saved picture is; the height follows the picture's grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SaveWidth {
    /// As big as it shows in the panel (or window).
    #[serde(rename = "panel")]
    Panel,
    #[default]
    #[serde(rename = "1920")]
    Hd,
    #[serde(rename = "3840")]
    Uhd,
}

impl SaveWidth {
    pub const ALL: [SaveWidth; 3] = [SaveWidth::Panel, SaveWidth::Hd, SaveWidth::Uhd];

    pub fn name(self) -> &'static str {
        match self {
            SaveWidth::Panel => "panel",
            SaveWidth::Hd => "1920 px",
            SaveWidth::Uhd => "3840 px",
        }
    }

    /// The width in px; `panel` is the picture's width on screen.
    pub fn px(self, on_screen: usize) -> usize {
        match self {
            SaveWidth::Panel => on_screen,
            SaveWidth::Hd => 1920,
            SaveWidth::Uhd => 3840,
        }
    }
}

/// What's behind the dots in a saved picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Background {
    #[default]
    Black,
    Transparent,
}

impl Background {
    pub const ALL: [Background; 2] = [Background::Black, Background::Transparent];

    pub fn name(self) -> &'static str {
        match self {
            Background::Black => "black",
            Background::Transparent => "transparent",
        }
    }
}

/// The folder saves go in: `kvik/` in the XDG pictures folder (`xdg-user-dir PICTURES`),
/// else in `~/Pictures`.
pub fn folder() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let xdg = Command::new("xdg-user-dir")
        .arg("PICTURES")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    pictures_folder(xdg.as_deref(), &home).join("kvik")
}

/// `xdg-user-dir`'s answer, unless it's missing or only the home folder (what it says
/// when the pictures folder isn't set).
fn pictures_folder(xdg: Option<&str>, home: &Path) -> PathBuf {
    match xdg {
        Some(d) if !d.is_empty() && Path::new(d) != home => PathBuf::from(d),
        _ => home.join("Pictures"),
    }
}

/// `<dir>/<source's stem>.png`, or `-2`, `-3`, … before `.png` if taken.
pub fn free_name(dir: &Path, source: &Path) -> PathBuf {
    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "kvik".into());
    let mut path = dir.join(format!("{stem}.png"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}-{n}.png"));
        n += 1;
    }
    path
}

/// Writes RGBA `w`×`h` as a PNG at a new name for `source` in `dir` (made if missing);
/// the path written. A file that turns up meanwhile is never replaced.
pub fn write(
    dir: &Path,
    source: &Path,
    w: usize,
    h: usize,
    rgba: Vec<u8>,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let img = image::RgbaImage::from_raw(w as u32, h as u32, rgba)
        .ok_or_else(|| "picture size doesn't match its pixels".to_string())?;
    let mut bytes = Vec::new();
    img.write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
    )
    .map_err(|e| e.to_string())?;
    loop {
        let path = free_name(dir, source);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                use std::io::Write;
                f.write_all(&bytes)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
}

/// `path` with the home folder as `~`, for messages.
pub fn tilde(path: &Path) -> String {
    match std::env::var_os("HOME").map(PathBuf::from) {
        Some(home) if !home.as_os_str().is_empty() => match path.strip_prefix(&home) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => path.display().to_string(),
        },
        _ => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::tests::scratch;

    #[test]
    fn saves_are_named_after_the_source_and_never_overwrite() {
        let dir = scratch("names");
        let src = Path::new("/photos/Los Angeles.jpg");
        assert_eq!(free_name(&dir, src), dir.join("Los Angeles.png"));
        let rgba = vec![255, 0, 0, 255];
        let a = write(&dir, src, 1, 1, rgba.clone()).unwrap();
        let b = write(&dir, src, 1, 1, rgba.clone()).unwrap();
        let c = write(&dir, src, 1, 1, rgba).unwrap();
        assert_eq!(a, dir.join("Los Angeles.png"));
        assert_eq!(b, dir.join("Los Angeles-2.png"));
        assert_eq!(c, dir.join("Los Angeles-3.png"));
        let back = image::open(&c).unwrap().into_rgba8();
        assert_eq!(back.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(free_name(&dir, Path::new("")), dir.join("kvik.png"));
    }

    #[test]
    fn saves_go_to_the_pictures_folder() {
        let home = Path::new("/home/someone");
        assert_eq!(
            pictures_folder(Some("/home/someone/Bilder"), home),
            PathBuf::from("/home/someone/Bilder")
        );
        assert_eq!(
            pictures_folder(Some("/home/someone"), home),
            home.join("Pictures"),
            "not set: xdg-user-dir says the home folder"
        );
        assert_eq!(pictures_folder(None, home), home.join("Pictures"));
        assert!(folder().ends_with("kvik"));
    }

    #[test]
    fn widths_and_backgrounds() {
        assert_eq!(SaveWidth::Panel.px(612), 612);
        assert_eq!(SaveWidth::Uhd.px(612), 3840);
        assert_eq!(SaveWidth::default().name(), "1920 px");
        assert_eq!(Background::default(), Background::Black);
    }
}

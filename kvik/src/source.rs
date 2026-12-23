//! What kvik shows: a `Source` of frames (a still picture has one; a video, decoded by
//! ffmpeg later, will hand out a new one when it's due), and the `Album` of pictures to
//! step through.

use std::path::{Path, PathBuf};
use std::time::Instant;

/// File extensions kvik opens, lower case: what the image crate is built with here.
pub const PICTURES: &[&str] = &["jpg", "jpeg", "png", "webp"];

/// One picture: `w`×`h` RGBA, row-major.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

/// Something that gives frames. Callers draw `frame()`, ask `due()` when to look again,
/// and call `advance` then; a still never changes.
pub trait Source {
    fn frame(&self) -> &Frame;

    /// Counts up each time `frame` changes, so drawings of it can be kept.
    fn serial(&self) -> u64 {
        0
    }

    /// When the next frame is due; `None` for a still (or a paused video).
    fn due(&self) -> Option<Instant> {
        None
    }

    /// Moves on to the frame for `now`; true if `frame` changed.
    fn advance(&mut self, _now: Instant) -> bool {
        false
    }
}

/// A picture file.
pub struct Still {
    frame: Frame,
}

impl Still {
    pub fn open(path: &Path) -> Result<Still, String> {
        let img = image::open(path).map_err(|e| format!("{}: {e}", name(path)))?;
        let rgba = img.into_rgba8();
        let (w, h) = (rgba.width() as usize, rgba.height() as usize);
        if w == 0 || h == 0 {
            return Err(format!("{}: empty picture", name(path)));
        }
        Ok(Still {
            frame: Frame {
                w,
                h,
                rgba: rgba.into_raw(),
            },
        })
    }
}

impl Still {
    /// A made-up picture for the sample view: a sun over hills at dusk.
    pub fn sample() -> Still {
        let (w, h) = (320usize, 200usize);
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
                let hill = 0.72 + 0.08 * (fx * 9.0).sin() + 0.05 * (fx * 23.0 + 1.0).sin();
                let sun = ((fx - 0.68).powi(2) * 2.56 + (fy - 0.38).powi(2)).sqrt();
                let c = if fy > hill {
                    [24.0, 38.0 + 40.0 * (1.0 - fy), 58.0]
                } else if sun < 0.13 {
                    [255.0, 214.0, 120.0]
                } else {
                    [
                        250.0 - 190.0 * (1.0 - fy),
                        120.0 * fy + 40.0,
                        150.0 - 60.0 * fy,
                    ]
                };
                rgba.extend([c[0] as u8, c[1] as u8, c[2] as u8, 255]);
            }
        }
        Still {
            frame: Frame { w, h, rgba },
        }
    }
}

impl Source for Still {
    fn frame(&self) -> &Frame {
        &self.frame
    }
}

/// Opens `path` as a source. Only stills so far; videos will be told apart here.
pub fn open(path: &Path) -> Result<Box<dyn Source>, String> {
    Ok(Box::new(Still::open(path)?))
}

/// The file's name, for titles and messages.
pub fn name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Whether kvik opens `path`, by its extension.
pub fn is_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| PICTURES.contains(&e.to_ascii_lowercase().as_str()))
}

/// The pictures to step through: a folder's, by name, at one of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Album {
    pub files: Vec<PathBuf>,
    pub index: usize,
}

impl Album {
    /// A folder: its pictures, from the first. A file: the pictures in its folder, at it
    /// (it's in the list even if its extension isn't one kvik knows, so opening it says why).
    pub fn open(path: &Path) -> Result<Album, String> {
        if path.is_dir() {
            let files = pictures_in(path)?;
            if files.is_empty() {
                return Err(format!("no pictures in {}", path.display()));
            }
            return Ok(Album { files, index: 0 });
        }
        if !path.exists() {
            return Err(format!("no such file: {}", path.display()));
        }
        let mut files = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| pictures_in(Path::new(".")), pictures_in)
            .unwrap_or_default();
        let index = match files.iter().position(|f| same_file(f, path)) {
            Some(i) => i,
            None => {
                files.push(path.to_path_buf());
                files.sort_by_key(|f| sort_key(f));
                files.iter().position(|f| f == path).unwrap_or(0)
            }
        };
        Ok(Album { files, index })
    }

    pub fn current(&self) -> &Path {
        &self.files[self.index]
    }

    /// Steps `dir` pictures on, round the ends; true if it moved.
    pub fn step(&mut self, dir: isize) -> bool {
        let n = self.files.len() as isize;
        let to = (self.index as isize + dir).rem_euclid(n) as usize;
        let moved = to != self.index;
        self.index = to;
        moved
    }

    /// Goes to the first (`false`) or last (`true`) picture; true if it moved.
    pub fn jump(&mut self, last: bool) -> bool {
        let to = if last { self.files.len() - 1 } else { 0 };
        let moved = to != self.index;
        self.index = to;
        moved
    }

    /// "3/12", or nothing for a single picture.
    pub fn position(&self) -> Option<String> {
        (self.files.len() > 1).then(|| format!("{}/{}", self.index + 1, self.files.len()))
    }
}

fn pictures_in(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && is_picture(p))
        .collect();
    files.sort_by_key(|f| sort_key(f));
    Ok(files)
}

/// By name, ignoring case, numbers by value ("img2" before "img10").
fn sort_key(path: &Path) -> Vec<(String, u64)> {
    let name = name(path).to_lowercase();
    let mut out = Vec::new();
    let mut text = String::new();
    let mut digits = String::new();
    for ch in name.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
            continue;
        }
        if !digits.is_empty() {
            out.push((
                std::mem::take(&mut text),
                digits.parse().unwrap_or(u64::MAX),
            ));
            digits.clear();
        }
        text.push(ch);
    }
    out.push((text, digits.parse().unwrap_or(0)));
    out
}

fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || match (a.canonicalize(), b.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kvik-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(dir: &Path, names: &[&str]) {
        for n in names {
            std::fs::write(dir.join(n), b"").unwrap();
        }
    }

    #[test]
    fn a_folder_steps_through_its_pictures_by_name() {
        let dir = scratch("album");
        touch(
            &dir,
            &["img10.png", "img2.JPG", "a.webp", "notes.txt", "img1.jpeg"],
        );
        std::fs::create_dir(dir.join("sub.png")).unwrap();
        let mut a = Album::open(&dir).unwrap();
        let names: Vec<String> = a.files.iter().map(|f| name(f)).collect();
        assert_eq!(names, ["a.webp", "img1.jpeg", "img2.JPG", "img10.png"]);
        assert_eq!(a.position().as_deref(), Some("1/4"));
        assert!(a.step(-1), "round to the last");
        assert_eq!(name(a.current()), "img10.png");
        a.step(1);
        assert_eq!(a.index, 0);
        assert!(a.jump(true));
        assert!(!a.jump(true));
        assert!(a.jump(false));
    }

    #[test]
    fn a_file_opens_among_its_neighbours() {
        let dir = scratch("file");
        touch(&dir, &["b.png", "c.png", "a.png"]);
        let a = Album::open(&dir.join("b.png")).unwrap();
        assert_eq!(a.index, 1);
        assert_eq!(a.files.len(), 3);
        // An extension kvik doesn't know still opens, to say why.
        touch(&dir, &["anim.gif"]);
        let g = Album::open(&dir.join("anim.gif")).unwrap();
        assert_eq!(name(g.current()), "anim.gif");
        assert_eq!(g.files.len(), 4);
        let err = open(g.current()).err().unwrap();
        assert!(err.starts_with("anim.gif: "), "{err}");
    }

    #[test]
    fn a_lone_picture_has_no_position_and_missing_ones_say_so() {
        let dir = scratch("lone");
        touch(&dir, &["only.png"]);
        let mut a = Album::open(&dir.join("only.png")).unwrap();
        assert_eq!(a.position(), None);
        assert!(!a.step(1));
        let empty = scratch("empty");
        assert!(
            Album::open(&empty)
                .unwrap_err()
                .starts_with("no pictures in ")
        );
        let gone = Album::open(&empty.join("gone.png")).unwrap_err();
        assert!(gone.starts_with("no such file: "), "{gone}");
    }

    #[test]
    fn a_still_is_one_frame() {
        let dir = scratch("still");
        let path = dir.join("red.png");
        image::RgbImage::from_pixel(3, 2, image::Rgb([255, 0, 0]))
            .save(&path)
            .unwrap();
        let mut s = Still::open(&path).unwrap();
        assert_eq!((s.frame().w, s.frame().h), (3, 2));
        assert_eq!(&s.frame().rgba[..4], [255, 0, 0, 255]);
        assert_eq!(s.due(), None);
        assert!(!s.advance(Instant::now()));
    }
}

//! Pictures drawn with the kitty graphics protocol.

use std::collections::VecDeque;
use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use base64::Engine;

use crate::color::Rgb;

/// Pictures go to kitty through POSIX shared memory instead of base64 over the terminal:
/// no encoding, and the terminal only carries the object's name. Set by the shell from
/// `Caps::shm` (kitty on this machine); off, pictures are sent the plain way.
static SHARED_MEMORY: AtomicBool = AtomicBool::new(false);
static NEXT_OBJECT: AtomicU64 = AtomicU64::new(0);
/// The objects made, oldest first: name, when, size. kitty unlinks an object once it has
/// read it; one it never read (a dropped escape) is unlinked here once it is `MAX_AGE`
/// old, or the oldest go when all of them pass `MAX_BYTES`, so a run can't fill
/// /dev/shm. By age, not count: a panel's kitty can fall seconds behind while starting
/// (compiling shaders), and frames sent meanwhile must still be there when it reads them.
static RECENT: Mutex<VecDeque<Object>> = Mutex::new(VecDeque::new());
const MAX_AGE: std::time::Duration = std::time::Duration::from_secs(10);
const MAX_BYTES: usize = 256 << 20;

struct Object {
    name: String,
    made: std::time::Instant,
    bytes: usize,
}

/// The names of objects in `recent` to unlink at `now`: too old, or the oldest while the
/// rest are over `MAX_BYTES`. They are removed from `recent`.
fn expire(recent: &mut VecDeque<Object>, now: std::time::Instant) -> Vec<String> {
    let mut total: usize = recent.iter().map(|o| o.bytes).sum();
    let mut out = Vec::new();
    while let Some(o) = recent.front() {
        let old = now.saturating_duration_since(o.made) > MAX_AGE;
        if !old && total <= MAX_BYTES {
            break;
        }
        total -= o.bytes;
        out.extend(recent.pop_front().map(|o| o.name));
    }
    out
}

pub fn use_shared_memory(on: bool) {
    SHARED_MEMORY.store(on, Ordering::Relaxed);
}

pub fn shared_memory() -> bool {
    SHARED_MEMORY.load(Ordering::Relaxed)
}

/// This process's object names start with this; `/dev/shm/<prefix>…` on Linux.
fn object_prefix() -> String {
    format!("rammi-{}-", std::process::id())
}

/// `bytes` in a new shared-memory object, for kitty's `t=s`; its name.
pub fn to_shared_memory(bytes: &[u8]) -> std::io::Result<String> {
    let name = format!(
        "/{}{}",
        object_prefix(),
        NEXT_OBJECT.fetch_add(1, Ordering::Relaxed)
    );
    write_object(&name, bytes)?;
    let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    let now = std::time::Instant::now();
    recent.push_back(Object {
        name: name.clone(),
        made: now,
        bytes: bytes.len(),
    });
    for old in expire(&mut recent, now) {
        let _ = rustix::shm::unlink(old.as_str());
    }
    Ok(name)
}

/// Creates the object `name` holding `bytes`.
pub(crate) fn write_object(name: &str, bytes: &[u8]) -> std::io::Result<()> {
    use rustix::shm;
    let fd = shm::open(
        name,
        shm::OFlags::CREATE | shm::OFlags::EXCL | shm::OFlags::RDWR,
        shm::Mode::RUSR | shm::Mode::WUSR,
    )?;
    let written = std::fs::File::from(fd).write_all(bytes);
    if written.is_err() {
        let _ = shm::unlink(name);
    }
    written
}

/// Unlinks this process's objects kitty hasn't read, for exiting.
pub fn clean_shared_memory() {
    let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    for o in recent.drain(..) {
        let _ = rustix::shm::unlink(o.name.as_str());
    }
}

/// Escape codes that show RGBA `pixels` (`w`×`h`) with its top-left at cell (`col`, `row`),
/// 0-based, replacing any image with the same `id`. The cursor doesn't move.
pub fn show(id: u32, col: u16, row: u16, w: usize, h: usize, pixels: &[u8]) -> String {
    place(id, col, row, None, UNDER_TEXT, w, h, pixels)
}

/// Pictures go under the text (so `≡` and edge text show over them).
const UNDER_TEXT: i32 = -1;
/// Over the text: the frame's solid buttons (`chip`).
const OVER_TEXT: i32 = 1;

/// Like `show_in`, but over the text: for something that must stay solid on top, such as
/// the frame's buttons.
pub fn show_over(
    id: u32,
    (col, row): (u16, u16),
    (cols, rows): (u16, u16),
    w: usize,
    h: usize,
    pixels: &[u8],
) -> String {
    place(id, col, row, Some((cols, rows)), OVER_TEXT, w, h, pixels)
}

/// Like `show`, but kitty stretches the picture over `cols`×`rows` cells: a small picture
/// fills a big area without sending (and encoding) every screen pixel.
pub fn show_in(
    id: u32,
    (col, row): (u16, u16),
    (cols, rows): (u16, u16),
    w: usize,
    h: usize,
    pixels: &[u8],
) -> String {
    place(id, col, row, Some((cols, rows)), UNDER_TEXT, w, h, pixels)
}

#[allow(clippy::too_many_arguments)]
fn place(
    id: u32,
    col: u16,
    row: u16,
    cells: Option<(u16, u16)>,
    z: i32,
    w: usize,
    h: usize,
    pixels: &[u8],
) -> String {
    place_as(shared_memory(), id, (col, row), cells, z, w, h, pixels)
}

#[allow(clippy::too_many_arguments)]
fn place_as(
    shm: bool,
    id: u32,
    (col, row): (u16, u16),
    cells: Option<(u16, u16)>,
    z: i32,
    w: usize,
    h: usize,
    pixels: &[u8],
) -> String {
    let fit = cells.map_or(String::new(), |(c, r)| format!("c={c},r={r},"));
    let mut out = format!("\x1b7\x1b[{};{}H", row + 1, col + 1);
    if shm && let Ok(name) = to_shared_memory(pixels) {
        let name = base64::engine::general_purpose::STANDARD.encode(name);
        let len = pixels.len();
        out += &format!(
            "\x1b_Ga=T,f=32,s={w},v={h},i={id},p=1,{fit}C=1,z={z},q=2,t=s,S={len};{name}\x1b\\"
        );
        return out + "\x1b8";
    }
    let data = base64::engine::general_purpose::STANDARD.encode(pixels);
    let chunks: Vec<&str> = data
        .as_bytes()
        .chunks(4096)
        .map(|c| std::str::from_utf8(c).expect("base64 is ASCII"))
        .collect();
    for (n, chunk) in chunks.iter().enumerate() {
        let more = u8::from(n + 1 < chunks.len());
        if n == 0 {
            out += &format!(
                "\x1b_Ga=T,f=32,s={w},v={h},i={id},p=1,{fit}C=1,z={z},q=2,m={more};{chunk}\x1b\\"
            );
        } else {
            out += &format!("\x1b_Gm={more};{chunk}\x1b\\");
        }
    }
    out + "\x1b8"
}

pub fn delete(id: u32) -> String {
    format!("\x1b_Ga=d,d=i,i={id},q=2\x1b\\")
}

/// One picture that is replaced often (animation, a dragged slider) without blinking.
/// kitty drops an image as soon as a new transfer under its id starts and shows nothing
/// until the last chunk arrives, so each new picture goes under the other of two ids and
/// the old one is deleted after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Swap {
    ids: [u32; 2],
    front: usize,
    shown: bool,
}

impl Swap {
    pub const fn new(a: u32, b: u32) -> Swap {
        Swap {
            ids: [a, b],
            front: 0,
            shown: false,
        }
    }

    /// Escape codes that show `pixels` like `show`, in place of the last picture.
    pub fn show(&mut self, col: u16, row: u16, w: usize, h: usize, pixels: &[u8]) -> String {
        let back = 1 - self.front;
        let mut out = show(self.ids[back], col, row, w, h, pixels);
        if self.shown {
            out += &delete(self.ids[self.front]);
        }
        self.front = back;
        self.shown = true;
        out
    }

    /// Like `show`, stretched over `cols`×`rows` cells (see `show_in`).
    pub fn show_in(
        &mut self,
        at: (u16, u16),
        cells: (u16, u16),
        w: usize,
        h: usize,
        pixels: &[u8],
    ) -> String {
        let back = 1 - self.front;
        let mut out = show_in(self.ids[back], at, cells, w, h, pixels);
        if self.shown {
            out += &delete(self.ids[self.front]);
        }
        self.front = back;
        self.shown = true;
        out
    }

    /// Escape codes that remove the picture; empty if none is shown.
    pub fn hide(&mut self) -> String {
        let out = self.clear();
        self.shown = false;
        out
    }

    /// Escape codes that remove the picture, for exiting; empty if none is shown.
    pub fn clear(&self) -> String {
        if self.shown {
            delete(self.ids[self.front])
        } else {
            String::new()
        }
    }

    pub fn is_shown(&self) -> bool {
        self.shown
    }
}

/// A dot-matrix picture as RGBA, `w`×`h`: `cols`×`rows` round dots (row-major, `None`
/// unlit), each its own color, on a transparent canvas. The grid is centered with square
/// spacing; `fill` is a dot's diameter as a share of the spacing.
pub fn dot_matrix(
    cols: usize,
    rows: usize,
    dots: &[Option<Rgb>],
    w: usize,
    h: usize,
    fill: f32,
) -> Vec<u8> {
    let dots: Vec<Option<(Rgb, f32)>> = dots.iter().map(|d| d.map(|c| (c, 1.0))).collect();
    dot_matrix_shaded(cols, rows, &dots, w, h, fill)
}

/// `dot_matrix` with an opacity (0-1) for each dot: shading and unlit dots that suit any
/// background, light or dark.
pub fn dot_matrix_shaded(
    cols: usize,
    rows: usize,
    dots: &[Option<(Rgb, f32)>],
    w: usize,
    h: usize,
    fill: f32,
) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    if cols == 0 || rows == 0 {
        return out;
    }
    let pitch = (w as f32 / cols as f32).min(h as f32 / rows as f32);
    let (ox, oy) = (
        (w as f32 - pitch * cols as f32) / 2.0,
        (h as f32 - pitch * rows as f32) / 2.0,
    );
    let r = pitch * fill.clamp(0.0, 1.0) / 2.0;
    for py in 0..h {
        let fy = (py as f32 + 0.5 - oy) / pitch;
        if fy < 0.0 || fy >= rows as f32 {
            continue;
        }
        let row = fy as usize;
        let dy = (fy - row as f32 - 0.5) * pitch;
        for px in 0..w {
            let fx = (px as f32 + 0.5 - ox) / pitch;
            if fx < 0.0 || fx >= cols as f32 {
                continue;
            }
            let col = fx as usize;
            let Some(Some(((cr, cg, cb), light))) = dots.get(row * cols + col) else {
                continue;
            };
            let dx = (fx - col as f32 - 0.5) * pitch;
            // Coverage of the pixel by the dot's edge, for smooth circles.
            let a = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0) * light.clamp(0.0, 1.0);
            if a > 0.0 {
                let i = 4 * (py * w + px);
                out[i..i + 4].copy_from_slice(&[*cr, *cg, *cb, (a * 255.0).round() as u8]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    /// The shared-memory tests share `RECENT`; one at a time.
    static SHM_TESTS: Mutex<()> = Mutex::new(());

    #[test]
    fn shared_memory_sends_the_objects_name_and_the_object_holds_the_pixels() {
        let _one = SHM_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let pixels: Vec<u8> = (0..4 * 3 * 2).map(|n| n as u8).collect();
        let out = place_as(true, 7, (2, 1), None, UNDER_TEXT, 3, 2, &pixels);
        let start = out.find("t=s,S=24;").expect("a t=s transfer") + "t=s,S=24;".len();
        let end = out[start..].find('\x1b').unwrap() + start;
        let name = base64::engine::general_purpose::STANDARD
            .decode(&out[start..end])
            .unwrap();
        let name = String::from_utf8(name).unwrap();
        assert!(name.starts_with(&format!("/{}", object_prefix())), "{name}");
        assert!(
            out.starts_with("\x1b7\x1b[2;3H\x1b_Ga=T,f=32,s=3,v=2,i=7,"),
            "{out:?}"
        );
        let fd = rustix::shm::open(
            name.as_str(),
            rustix::shm::OFlags::RDONLY,
            rustix::shm::Mode::empty(),
        )
        .unwrap();
        let mut got = Vec::new();
        std::io::Read::read_to_end(&mut std::fs::File::from(fd), &mut got).unwrap();
        assert_eq!(got, pixels);
        rustix::shm::unlink(name.as_str()).unwrap();
    }

    #[test]
    fn objects_go_when_old_or_over_the_budget_not_by_count() {
        let t0 = std::time::Instant::now();
        let obj = |n: usize, secs: u64, bytes: usize| Object {
            name: format!("o{n}"),
            made: t0 + std::time::Duration::from_secs(secs),
            bytes,
        };
        // A slow kitty: 100 frames in a second, none read yet, all kept.
        let mut recent: VecDeque<Object> = (0..100).map(|n| obj(n, 0, 1 << 20)).collect();
        assert!(expire(&mut recent, t0 + std::time::Duration::from_secs(1)).is_empty());
        // Past MAX_AGE they go.
        let gone = expire(
            &mut recent,
            t0 + MAX_AGE + std::time::Duration::from_secs(1),
        );
        assert_eq!(gone.len(), 100);
        // Over the byte budget the oldest go first, until the rest fit.
        let mut recent: VecDeque<Object> = (0..3).map(|n| obj(n, 0, MAX_BYTES / 2)).collect();
        assert_eq!(expire(&mut recent, t0), ["o0"]);
        assert_eq!(recent.len(), 2);
    }

    #[test]
    fn exiting_unlinks_the_objects_kitty_never_read() {
        let _one = SHM_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let names: Vec<String> = (0..3)
            .map(|_| to_shared_memory(&[1, 2, 3, 4]).unwrap())
            .collect();
        let exists = |n: &str| {
            rustix::shm::open(n, rustix::shm::OFlags::RDONLY, rustix::shm::Mode::empty()).is_ok()
        };
        assert!(names.iter().all(|n| exists(n)), "kept for kitty");
        clean_shared_memory();
        assert!(names.iter().all(|n| !exists(n)), "exiting leaves none");
    }

    use super::*;

    #[test]
    fn swap_alternates_ids_and_deletes_the_old_picture_after_the_new() {
        let mut s = Swap::new(7, 9);
        assert_eq!(s.hide(), "", "nothing to hide yet");
        let first = s.show(0, 0, 1, 1, &[0; 4]);
        assert!(
            first.contains("i=9,") && !first.contains("a=d"),
            "{first:?}"
        );
        let second = s.show(0, 0, 1, 1, &[0; 4]);
        let new = second.find("i=7,").unwrap();
        let old = second.find("a=d,d=i,i=9").unwrap();
        assert!(new < old, "the new picture lands before the old one goes");
        assert_eq!(s.clear(), delete(7));
        assert_eq!(s.hide(), delete(7));
        assert!(!s.is_shown() && s.clear().is_empty());
    }

    #[test]
    fn show_in_stretches_over_cells() {
        let e = show_in(5, (2, 1), (10, 4), 1, 1, &[0; 4]);
        assert!(
            e.starts_with("\x1b7\x1b[2;3H\x1b_Ga=T,f=32,s=1,v=1,i=5,p=1,c=10,r=4,C=1,"),
            "{e:?}"
        );
        assert!(!show(5, 0, 0, 1, 1, &[0; 4]).contains("c="));
        let mut s = Swap::new(1, 2);
        s.show_in((0, 0), (3, 3), 1, 1, &[0; 4]);
        assert!(
            s.show_in((0, 0), (3, 3), 1, 1, &[0; 4])
                .ends_with(&delete(2))
        );
    }

    #[test]
    fn dot_matrix_draws_round_dots_on_a_centered_grid() {
        let red = Some((255, 0, 0));
        // Two dots across a 20×10 canvas: pitch 10, dots centered at (5,5) and (15,5).
        let px = dot_matrix(2, 1, &[red, None], 20, 10, 0.8);
        let alpha = |x: usize, y: usize| px[4 * (y * 20 + x) + 3];
        assert_eq!(alpha(5, 5), 255, "center lit");
        assert_eq!(&px[4 * (5 * 20 + 5)..][..3], &[255, 0, 0]);
        assert_eq!(alpha(0, 0), 0, "corner of the cell is a gap");
        assert_eq!(alpha(15, 5), 0, "unlit dot");
        let half = super::dot_matrix_shaded(1, 1, &[Some(((9, 9, 9), 0.5))], 10, 10, 0.8);
        assert_eq!(half[4 * 55 + 3], 128, "a dot's own opacity");
        // A wide canvas centers the grid: 1 dot in 30×10 sits at x 10..20.
        let px = dot_matrix(1, 1, &[red], 30, 10, 1.0);
        assert_eq!(px[4 * (5 * 30 + 5) + 3], 0);
        assert_eq!(px[4 * (5 * 30 + 15) + 3], 255);
    }
}

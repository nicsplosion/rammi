//! Heavy drawing (3D frames, enlarged pictures) split over the CPU's cores. One setting for
//! every widget: `threads` at the top of rammi.toml; 0 or missing picks for you (half the
//! cores, at most 8, so a desktop widget never takes the whole machine), 1 turns it off.

use std::sync::OnceLock;

/// The most `auto` picks.
const AUTO_MAX: usize = 8;
/// Below this many items a buffer is done on one thread: starting threads costs more.
const MIN_ITEMS: usize = 16_384;

/// How many threads heavy drawing uses. Read once.
pub fn threads() -> usize {
    static THREADS: OnceLock<usize> = OnceLock::new();
    *THREADS.get_or_init(|| {
        let set = if cfg!(test) {
            None
        } else {
            std::fs::read_to_string(crate::config::current(&crate::config::shared_path()))
                .ok()
                .and_then(|t| setting(&t))
        };
        resolve(set, available())
    })
}

/// The `threads` value in rammi.toml's text, if it has a valid one.
pub fn setting(text: &str) -> Option<usize> {
    let t: toml::Table = text.parse().ok()?;
    let n = t.get("threads")?.as_integer()?;
    usize::try_from(n).ok()
}

/// What `set` (rammi.toml's value, if any) means on a CPU with `cores` threads.
pub fn resolve(set: Option<usize>, cores: usize) -> usize {
    match set {
        Some(n) if n > 0 => n.min(cores.max(1)),
        _ => auto(cores),
    }
}

/// The default: half the cores, 1 to `AUTO_MAX`.
pub fn auto(cores: usize) -> usize {
    (cores / 2).clamp(1, AUTO_MAX)
}

fn available() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// Runs `f` on bands of whole rows of `buf` (`width` items a row), one band per thread,
/// and waits for them all. `f` gets the band's first row and its items. Small buffers,
/// or `threads() == 1`, run as one band on this thread.
pub fn rows<T: Send>(buf: &mut [T], width: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    rows_with(threads(), buf, width, f)
}

/// `rows` with an explicit thread count.
pub fn rows_with<T: Send>(
    threads: usize,
    buf: &mut [T],
    width: usize,
    f: impl Fn(usize, &mut [T]) + Sync,
) {
    let height = buf.len().checked_div(width).unwrap_or(0);
    let bands = band_count(threads, height, buf.len());
    if bands <= 1 {
        f(0, buf);
        return;
    }
    let per = height.div_ceil(bands);
    std::thread::scope(|s| {
        let f = &f;
        for (i, band) in buf.chunks_mut(per * width).enumerate() {
            s.spawn(move || f(i * per, band));
        }
    });
}

/// How many bands `rows` splits `height` rows (`items` in all) into.
pub fn band_count(threads: usize, height: usize, items: usize) -> usize {
    if items < MIN_ITEMS {
        1
    } else {
        threads.min(height).max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_takes_half_the_cores_up_to_eight() {
        assert_eq!(auto(1), 1);
        assert_eq!(auto(4), 2);
        assert_eq!(auto(16), 8);
        assert_eq!(auto(64), 8);
        assert_eq!(resolve(None, 16), 8);
        assert_eq!(resolve(Some(0), 16), 8, "0 is auto");
        assert_eq!(resolve(Some(1), 16), 1, "1 turns it off");
        assert_eq!(resolve(Some(12), 16), 12);
        assert_eq!(resolve(Some(99), 16), 16, "never more than the CPU has");
    }

    #[test]
    fn the_setting_is_a_top_level_number() {
        assert_eq!(
            setting("threads = 4\n[colors]\ntheme = \"nord\"\n"),
            Some(4)
        );
        assert_eq!(setting("[colors]\nthreads = 4\n"), None, "only at the top");
        assert_eq!(setting("threads = \"four\"\n"), None);
        assert_eq!(setting("threads = -2\n"), None);
    }

    #[test]
    fn rows_gives_every_row_once_with_its_number() {
        for threads in [1, 3, 8] {
            let (w, h) = (200, 150);
            let mut buf = vec![usize::MAX; w * h];
            rows_with(threads, &mut buf, w, |first, band| {
                for (k, v) in band.iter_mut().enumerate() {
                    *v = first + k / w;
                }
            });
            for (k, v) in buf.iter().enumerate() {
                assert_eq!(*v, k / w, "threads {threads}, item {k}");
            }
        }
    }

    #[test]
    fn small_buffers_stay_on_one_thread() {
        assert_eq!(band_count(8, 10, 100), 1);
        assert_eq!(band_count(8, 4, 40_000), 4, "no more bands than rows");
        assert_eq!(band_count(8, 400, 40_000), 8);
    }
}

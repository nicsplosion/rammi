//! Wavefront OBJ: positions and faces only (`v`, `f` with `i`, `i/t`, `i//n`, `i/t/n`,
//! negative indices); polygons become triangle fans. Centred and scaled to a unit sphere.

pub type V3 = [f32; 3];

pub struct Mesh {
    pub verts: Vec<V3>,
    pub tris: Vec<[u32; 3]>,
    /// Per-vertex value 0..1 (load, height); when set, colours follow it instead of light.
    pub vals: Option<Vec<f32>>,
}

/// The most triangles `load` takes by default. A model past it (a 3D scan, an
/// unsimplified sculpt) would make every frame slow and hold a lot of memory for a widget;
/// at this size a frame still takes a few ms on a laptop.
pub const MAX_TRIANGLES: usize = 250_000;
/// The biggest OBJ file `load` reads; checked before reading.
pub const MAX_FILE_BYTES: u64 = 64 << 20;

/// Reads the OBJ file at `path` (no bigger than `MAX_FILE_BYTES`) with at most
/// `max_triangles` triangles. Errors name the file.
pub fn load(path: &std::path::Path, max_triangles: usize) -> Result<Mesh, String> {
    let at = |e: String| format!("{}: {e}", path.display());
    let size = std::fs::metadata(path)
        .map_err(|e| at(e.to_string()))?
        .len();
    if size > MAX_FILE_BYTES {
        return Err(at(format!(
            "{} MB, more than the {} MB limit",
            size >> 20,
            MAX_FILE_BYTES >> 20
        )));
    }
    let text = std::fs::read_to_string(path).map_err(|e| at(e.to_string()))?;
    parse_limited(&text, max_triangles).map_err(at)
}

/// `parse_limited` without a limit.
pub fn parse(text: &str) -> Result<Mesh, String> {
    parse_limited(text, usize::MAX)
}

/// Parses OBJ text, stopping with an error once it has more than `max_triangles`.
pub fn parse_limited(text: &str, max_triangles: usize) -> Result<Mesh, String> {
    let mut verts: Vec<V3> = Vec::new();
    let mut tris = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("v") => {
                let p: Vec<f32> = it.take(3).filter_map(|s| s.parse().ok()).collect();
                if p.len() != 3 {
                    return Err(format!("line {}: bad vertex", n + 1));
                }
                verts.push([p[0], p[1], p[2]]);
            }
            Some("f") => {
                let idx: Result<Vec<u32>, String> = it
                    .map(|w| {
                        let i: i64 = w
                            .split('/')
                            .next()
                            .unwrap_or("")
                            .parse()
                            .map_err(|_| format!("line {}: bad face", n + 1))?;
                        let i = if i < 0 { verts.len() as i64 + i } else { i - 1 };
                        if i < 0 || i as usize >= verts.len() {
                            return Err(format!("line {}: index out of range", n + 1));
                        }
                        Ok(i as u32)
                    })
                    .collect();
                let idx = idx?;
                for k in 1..idx.len().saturating_sub(1) {
                    tris.push([idx[0], idx[k], idx[k + 1]]);
                }
                if tris.len() > max_triangles {
                    return Err(format!(
                        "more than {max_triangles} triangles; simplify the model (e.g. \
                         Blender's Decimate modifier) or raise the limit"
                    ));
                }
            }
            _ => {}
        }
    }
    if tris.is_empty() {
        return Err("no faces".into());
    }
    normalize(&mut verts);
    Ok(Mesh {
        verts,
        tris,
        vals: None,
    })
}

fn normalize(v: &mut [V3]) {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for p in v.iter() {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let c = [
        (lo[0] + hi[0]) / 2.0,
        (lo[1] + hi[1]) / 2.0,
        (lo[2] + hi[2]) / 2.0,
    ];
    let r = v
        .iter()
        .map(|p| ((p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2) + (p[2] - c[2]).powi(2)).sqrt())
        .fold(0.0f32, f32::max)
        .max(1e-6);
    for p in v.iter_mut() {
        for k in 0..3 {
            p[k] = (p[k] - c[k]) / r;
        }
    }
}

/// A cube, for when no file is given and for tests.
/// A cube, faces wound counter-clockwise seen from outside (so `View::cull` works on it).
pub fn cube() -> Mesh {
    let text = "v -1 -1 -1\nv 1 -1 -1\nv 1 1 -1\nv -1 1 -1\nv -1 -1 1\nv 1 -1 1\nv 1 1 1\nv -1 1 1\n\
                f 4 3 2 1\nf 6 7 8 5\nf 2 6 5 1\nf 3 7 6 2\nf 4 8 7 3\nf 1 5 8 4\n";
    parse(text).expect("built-in cube")
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUAD: &str = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n";

    #[test]
    fn a_model_over_the_limit_is_refused() {
        assert_eq!(parse_limited(QUAD, 2).unwrap().tris.len(), 2);
        let e = parse_limited(QUAD, 1).err().unwrap();
        assert!(e.contains("more than 1 triangles"), "{e}");
    }

    #[test]
    fn load_names_the_file_and_checks_its_size_first() {
        let dir = std::env::temp_dir().join(format!("rammi3d-mesh-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("quad.obj");
        std::fs::write(&path, QUAD).unwrap();
        assert_eq!(load(&path, MAX_TRIANGLES).unwrap().tris.len(), 2);
        let e = load(&path, 1).err().unwrap();
        assert!(e.starts_with(&path.display().to_string()), "{e}");
        let big = dir.join("big.obj");
        let f = std::fs::File::create(&big).unwrap();
        f.set_len(MAX_FILE_BYTES + 1).unwrap();
        let e = load(&big, MAX_TRIANGLES).err().unwrap();
        assert!(e.contains("MB limit"), "{e}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn faces_and_fans() {
        let m = parse("v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nf 1//1 2//2 3//3 4//4\nf -4 -3 -2\n")
            .unwrap();
        assert_eq!(m.tris, [[0, 1, 2], [0, 2, 3], [0, 1, 2]]);
        let r = m
            .verts
            .iter()
            .map(|p| (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt())
            .fold(0.0, f32::max);
        assert!((r - 1.0).abs() < 1e-5);
        assert_eq!(cube().tris.len(), 12);
        assert!(parse("v 0 0 0\nf 1 2 3\n").is_err());
    }
}

//! Software rasteriser into a dot grid: rotate, perspective-project, z-buffer, flat
//! Lambert shading. One braille dot is one pixel (2×4 per cell, close to square).

use rammi::color::Rgb;
use rammi::colors::Resolved;
use rammi::dots::Dots;

use crate::mesh::{Mesh, V3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Lit dots by brightness (ordered dither), one colour: reads like an old screen.
    Dither,
    /// Dither, coloured along the scheme's gradient.
    DitherColor,
    /// Every covered dot lit, brightness as colour.
    Solid,
    /// Triangle edges, nearer edges brighter.
    Wire,
    /// The shaded colour image dithered like omr's album art (rammi::dots::Dots::picture):
    /// light becomes how many dots are lit, each dot keeps its colour.
    Picture,
    /// The shaded colour image as half blocks, like omr's block album art: two full-colour
    /// pixels per cell (▀ foreground over background), every pixel lit. Drawn with
    /// `draw_blocks`, at one pixel across and two down per cell.
    Blocks,
    /// Real pixels through kitty's graphics protocol (like omr's photo cover), rendered at
    /// 1/scale of the window's resolution and enlarged with hard edges. kitty only.
    Pixels,
}

impl Mode {
    pub const ALL: [Mode; 7] = [
        Mode::Pixels,
        Mode::Blocks,
        Mode::Picture,
        Mode::Dither,
        Mode::DitherColor,
        Mode::Solid,
        Mode::Wire,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Mode::Dither => "dither",
            Mode::DitherColor => "dither colour",
            Mode::Solid => "solid",
            Mode::Wire => "wire",
            Mode::Picture => "picture",
            Mode::Blocks => "blocks",
            Mode::Pixels => "pixels",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub mode: Mode,
    /// Orthographic (no perspective): parallel lines stay parallel, sizes don't shrink
    /// with depth.
    pub ortho: bool,
    /// For orthographic views: a model-space box (min, max) to fit and centre in the
    /// picture at the current angle, so a turning model stays framed.
    pub fit: Option<(V3, V3)>,
    /// Skip triangles facing away from the viewer (back faces): about half the work for a
    /// closed mesh, with the same picture. Only for closed meshes wound counter-clockwise
    /// seen from outside (OBJ's convention); an open one (a teapot's lid gap) would show
    /// holes.
    pub cull: bool,
}

const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
/// Colour steps for shaded modes: few enough that a cell's dots usually share one colour.
const LEVELS: f32 = 6.0;

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V3) -> V3 {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-9);
    [a[0] / l, a[1] / l, a[2] / l]
}

fn rotate(p: V3, yaw: f32, pitch: f32) -> V3 {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let x = p[0] * cy + p[2] * sy;
    let z = -p[0] * sy + p[2] * cy;
    let y = p[1] * cp - z * sp;
    let z = p[1] * sp + z * cp;
    [x, y, z]
}

/// Shades `mesh` into a `w`×`h` dot picture.
pub fn render(mesh: &Mesh, view: &View, c: &Resolved, w: usize, h: usize) -> Dots {
    if matches!(view.mode, Mode::Blocks | Mode::Pixels) {
        let rgb = image(mesh, view, c, w, h);
        return Dots::from_fn(w, h, |x, y| rgb[y * w + x]);
    }
    render_inner(mesh, view, c, w, h, false, rammi::par::threads()).0
}

/// The shaded colour image, one entry per pixel (`None` where nothing is drawn): heat
/// colour (per-vertex values, else the accent) times the light.
pub fn image(mesh: &Mesh, view: &View, c: &Resolved, w: usize, h: usize) -> Vec<Option<Rgb>> {
    render_inner(mesh, view, c, w, h, true, rammi::par::threads()).1
}

/// Half blocks: `rgb` is `area.width` × `2 * area.height` pixels.
pub fn draw_blocks(
    rgb: &[Option<Rgb>],
    buf: &mut ratatui::buffer::Buffer,
    area: ratatui::layout::Rect,
) {
    let w = area.width as usize;
    for row in 0..area.height as usize {
        for col in 0..w {
            let top = rgb.get(2 * row * w + col).copied().flatten();
            let bottom = rgb.get((2 * row + 1) * w + col).copied().flatten();
            let Some(cell) = buf.cell_mut((area.x + col as u16, area.y + row as u16)) else {
                continue;
            };
            match (top, bottom) {
                (Some(t), Some(b)) => {
                    cell.set_char('▀')
                        .set_fg(rammi::color::color(t))
                        .set_bg(rammi::color::color(b));
                }
                (Some(t), None) => {
                    cell.set_char('▀').set_fg(rammi::color::color(t));
                }
                (None, Some(b)) => {
                    cell.set_char('▄').set_fg(rammi::color::color(b));
                }
                (None, None) => {}
            }
        }
    }
}

fn render_inner(
    mesh: &Mesh,
    view: &View,
    c: &Resolved,
    w: usize,
    h: usize,
    want_image: bool,
    threads: usize,
) -> (Dots, Vec<Option<Rgb>>) {
    let mut out = Dots::new(w, h);
    if w < 2 || h < 2 {
        return (out, vec![None; w * h]);
    }
    let cam = 3.2;
    // Per-vertex and per-triangle work is split over threads too, in chunks (`rows` of
    // width 1), for big models.
    let mut world: Vec<V3> = vec![[0.0; 3]; mesh.verts.len()];
    rammi::par::rows_with(threads, &mut world, 1, |first, part| {
        for (k, out) in part.iter_mut().enumerate() {
            *out = rotate(mesh.verts[first + k], view.yaw, view.pitch);
        }
    });
    // Screen x, y in dots; z kept as camera depth (bigger is farther).
    let scr: Vec<V3> = if view.ortho {
        let (lo, hi) = view.fit.unwrap_or(([-1.0; 3], [1.0; 3]));
        let (mut a, mut b) = ([f32::MAX; 2], [f32::MIN; 2]);
        for k in 0..8 {
            let corner = [
                if k & 1 == 0 { lo[0] } else { hi[0] },
                if k & 2 == 0 { lo[1] } else { hi[1] },
                if k & 4 == 0 { lo[2] } else { hi[2] },
            ];
            let r = rotate(corner, view.yaw, view.pitch);
            for j in 0..2 {
                a[j] = a[j].min(r[j]);
                b[j] = b[j].max(r[j]);
            }
        }
        let scale = ((w as f32 * 0.94) / (b[0] - a[0]).max(1e-6))
            .min((h as f32 * 0.94) / (b[1] - a[1]).max(1e-6))
            * view.zoom;
        let (cx, cy) = ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0);
        world
            .iter()
            .map(|p| {
                [
                    w as f32 / 2.0 + (p[0] - cx) * scale,
                    h as f32 / 2.0 - (p[1] - cy) * scale,
                    cam - p[2],
                ]
            })
            .collect()
    } else {
        // Unit-sphere models fill about 80% of the shorter side at the turntable centre.
        let scale = (w.min(h) as f32) * 0.4 * view.zoom * cam;
        world
            .iter()
            .map(|p| {
                let d = cam - p[2];
                [
                    w as f32 / 2.0 + p[0] * scale / d,
                    h as f32 / 2.0 - p[1] * scale / d,
                    d,
                ]
            })
            .collect()
    };

    if view.mode == Mode::Wire && !want_image {
        wire(mesh, &scr, c, &mut out);
        return (out, Vec::new());
    }

    // Mostly from above: tops bright, walls darker, so ribbons read apart.
    let light = norm([-0.35, 1.0, 0.35]);
    let mut set: Vec<Option<Tri>> = (0..mesh.tris.len()).map(|_| None).collect();
    rammi::par::rows_with(threads, &mut set, 1, |first, part| {
        for (k, out) in part.iter_mut().enumerate() {
            *out = setup(
                mesh,
                &mesh.tris[first + k],
                &world,
                &scr,
                view,
                cam,
                light,
                w,
                h,
            );
        }
    });
    let tris: Vec<Tri> = set.into_iter().flatten().collect();
    // The picture is filled in bands of rows, one per thread, each with its own part of
    // the depth buffer; a triangle goes to every band its rows touch.
    let bands = rammi::par::band_count(threads, h, w * h);
    let per = h.div_ceil(bands);
    let mut bins: Vec<Vec<u32>> = vec![Vec::new(); bands];
    for (k, t) in tris.iter().enumerate() {
        for bin in &mut bins[t.y0 / per..=t.y1 / per] {
            bin.push(k as u32);
        }
    }
    let mut px = vec![Px::EMPTY; w * h];
    rammi::par::rows_with(bands, &mut px, w, |first, band| {
        let last = first + band.len() / w - 1;
        for &k in &bins[first / per] {
            fill(&tris[k as usize], band, w, first, last);
        }
    });

    if want_image || view.mode == Mode::Picture {
        let mut rgb: Vec<Option<Rgb>> = vec![None; w * h];
        let has_values = mesh.vals.is_some();
        rammi::par::rows_with(bands, &mut rgb, w, |first, band| {
            for (k, out) in band.iter_mut().enumerate() {
                let p = px[first * w + k];
                if p.shade < 0.0 {
                    continue;
                }
                let base = if has_values {
                    c.gradient_at(p.value.clamp(0.0, 1.0) as f64)
                } else {
                    c.accent
                };
                let f = 0.25 + 0.75 * p.shade;
                *out = Some((
                    (base.0 as f32 * f) as u8,
                    (base.1 as f32 * f) as u8,
                    (base.2 as f32 * f) as u8,
                ));
            }
        });
        if want_image {
            return (out, rgb);
        }
        let flat: Vec<Rgb> = rgb.iter().map(|p| p.unwrap_or((0, 0, 0))).collect();
        return (Dots::picture(w, h, &flat), Vec::new());
    }

    for y in 0..h {
        for x in 0..w {
            let i = px[y * w + x].shade;
            if i < 0.0 {
                continue;
            }
            let q = (i * LEVELS).round() / LEVELS;
            let lit = match view.mode {
                Mode::Solid => true,
                _ => i * 16.0 > BAYER[y % 4][x % 4] as f32 + 0.5,
            };
            if !lit {
                continue;
            }
            let col: Rgb = match (&mesh.vals, view.mode) {
                (Some(_), _) => {
                    let v = (px[y * w + x].value * LEVELS).round() / LEVELS;
                    c.gradient_at(v.clamp(0.0, 1.0) as f64)
                }
                (None, Mode::Dither) => c.accent,
                _ => c.gradient_at(q as f64),
            };
            out.set(x, y, Some(col));
        }
    }
    (out, Vec::new())
}

/// One dot of the picture being filled: nearest depth so far, its light (-1: nothing
/// drawn), and the per-vertex value under it.
#[derive(Clone, Copy)]
struct Px {
    depth: f32,
    shade: f32,
    value: f32,
}

impl Px {
    const EMPTY: Px = Px {
        depth: f32::MAX,
        shade: -1.0,
        value: 0.0,
    };
}

/// A triangle ready to fill: screen corners (z is depth), its light, its corners' values,
/// its signed doubled area and its rows and columns on screen.
struct Tri {
    p: [V3; 3],
    light: f32,
    vals: Option<[f32; 3]>,
    area: f32,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
}

/// `t` lit and bounded on screen, or `None` if it faces away (with culling), has no area
/// or is off screen.
#[allow(clippy::too_many_arguments)]
fn setup(
    mesh: &Mesh,
    t: &[u32; 3],
    world: &[V3],
    scr: &[V3],
    view: &View,
    cam: f32,
    light: V3,
    w: usize,
    h: usize,
) -> Option<Tri> {
    let [ia, ib, ic] = t.map(|i| i as usize);
    let (a, b, cc) = (scr[ia], scr[ib], scr[ic]);
    let raw = cross(sub(world[ib], world[ia]), sub(world[ic], world[ia]));
    if view.cull {
        // The camera looks down -z from +z: straight along it when orthographic, from
        // (0, 0, cam) otherwise.
        let to_eye = if view.ortho {
            [0.0, 0.0, 1.0]
        } else {
            sub([0.0, 0.0, cam], world[ia])
        };
        if raw[0] * to_eye[0] + raw[1] * to_eye[1] + raw[2] * to_eye[2] <= 0.0 {
            return None;
        }
    }
    let n = norm(raw);
    // Two-sided: open meshes (the teapot's lid gap) still shade from inside.
    let facing = if n[2] < 0.0 { [-n[0], -n[1], -n[2]] } else { n };
    let diffuse = (facing[0] * light[0] + facing[1] * light[1] + facing[2] * light[2]).max(0.0);
    let x1f = a[0].max(b[0]).max(cc[0]).ceil();
    let y1f = a[1].max(b[1]).max(cc[1]).ceil();
    if x1f < 0.0 || y1f < 0.0 {
        return None;
    }
    let x0 = a[0].min(b[0]).min(cc[0]).floor().max(0.0) as usize;
    let x1 = (x1f as usize).min(w - 1);
    let y0 = a[1].min(b[1]).min(cc[1]).floor().max(0.0) as usize;
    let y1 = (y1f as usize).min(h - 1);
    let area = (b[0] - a[0]) * (cc[1] - a[1]) - (b[1] - a[1]) * (cc[0] - a[0]);
    if area.abs() < 1e-9 || x0 > x1 || y0 > y1 {
        return None;
    }
    Some(Tri {
        p: [a, b, cc],
        light: (0.12 + 0.88 * diffuse).clamp(0.0, 1.0),
        vals: mesh.vals.as_ref().map(|v| [v[ia], v[ib], v[ic]]),
        area,
        x0,
        x1,
        y0,
        y1,
    })
}

/// Fills `t`'s dots in rows `first..=last`; `band` holds those rows, `w` dots each.
fn fill(t: &Tri, band: &mut [Px], w: usize, first: usize, last: usize) {
    let [a, b, cc] = t.p;
    for y in t.y0.max(first)..=t.y1.min(last) {
        for x in t.x0..=t.x1 {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = ((b[0] - px) * (cc[1] - py) - (b[1] - py) * (cc[0] - px)) / t.area;
            let w1 = ((cc[0] - px) * (a[1] - py) - (cc[1] - py) * (a[0] - px)) / t.area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let z = w0 * a[2] + w1 * b[2] + w2 * cc[2];
            let d = &mut band[(y - first) * w + x];
            if z < d.depth {
                d.depth = z;
                d.shade = t.light;
                if let Some(v) = t.vals {
                    d.value = w0 * v[0] + w1 * v[1] + w2 * v[2];
                }
            }
        }
    }
}

fn wire(mesh: &Mesh, scr: &[V3], c: &Resolved, out: &mut Dots) {
    let (zmin, zmax) = scr
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[2]), b.max(p[2])));
    let span = (zmax - zmin).max(1e-6);
    // Far edges first, so near ones win where they cross.
    let mut edges: Vec<(u32, u32)> = mesh
        .tris
        .iter()
        .flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])])
        .map(|(a, b)| (a.min(b), a.max(b)))
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let mid = |e: &(u32, u32)| scr[e.0 as usize][2] + scr[e.1 as usize][2];
    edges.sort_by(|a, b| mid(b).total_cmp(&mid(a)));
    for e in &edges {
        let (a, b) = (scr[e.0 as usize], scr[e.1 as usize]);
        let near = 1.0 - ((a[2] + b[2]) / 2.0 - zmin) / span;
        let q = ((near * LEVELS).round() / LEVELS) as f64;
        let col = c.gradient_at(q);
        let steps = (b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil().max(1.0) as usize;
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let (x, y) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
            if x >= 0.0 && y >= 0.0 {
                out.set(x as usize, y as usize, Some(col));
            }
        }
    }
}

/// RGBA for kitty: the image (`w`×`h`) enlarged `scale` times with hard edges; nothing
/// drawn is transparent.
pub fn rgba_scaled(rgb: &[Option<Rgb>], w: usize, h: usize, scale: usize) -> Vec<u8> {
    let (ow, oh) = (w * scale, h * scale);
    let mut out = vec![0u8; ow * oh * 4];
    rammi::par::rows(&mut out, ow * 4, |first, band| {
        for (dy, line) in band.chunks_mut(ow * 4).enumerate() {
            let src = &rgb[((first + dy) / scale) * w..][..w];
            for (x, px) in line.chunks_mut(4).enumerate() {
                if let Some((r, g, b)) = src[x / scale] {
                    px.copy_from_slice(&[r, g, b, 255]);
                }
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh;

    /// A sphere of `lons`×`lats` cells, values rising with height.
    fn sphere(lons: usize, lats: usize) -> mesh::Mesh {
        use std::f32::consts::{PI, TAU};
        let mut verts = Vec::new();
        for j in 0..=lats {
            let lat = PI / 2.0 - PI * j as f32 / lats as f32;
            for i in 0..=lons {
                let lon = -PI + TAU * i as f32 / lons as f32;
                verts.push([lat.cos() * lon.sin(), lat.sin(), lat.cos() * lon.cos()]);
            }
        }
        let at = |i: usize, j: usize| (j * (lons + 1) + i) as u32;
        let mut tris = Vec::new();
        for j in 0..lats {
            for i in 0..lons {
                tris.push([at(i, j), at(i, j + 1), at(i + 1, j + 1)]);
                tris.push([at(i, j), at(i + 1, j + 1), at(i + 1, j)]);
            }
        }
        let vals = Some(verts.iter().map(|v| (v[1] + 1.0) / 2.0).collect());
        mesh::Mesh { verts, tris, vals }
    }

    #[test]
    fn threads_draw_the_same_picture_as_one() {
        let c = rammi::colors::Colors::default().resolve();
        let m = sphere(40, 20);
        for mode in Mode::ALL {
            let v = View {
                yaw: 0.7,
                pitch: 0.3,
                zoom: 1.3,
                mode,
                ortho: false,
                fit: None,
                cull: true,
            };
            let want = matches!(mode, Mode::Blocks | Mode::Pixels);
            let (d1, i1) = render_inner(&m, &v, &c, 240, 180, want, 1);
            let (d8, i8) = render_inner(&m, &v, &c, 240, 180, want, 8);
            assert_eq!(i1, i8, "{mode:?} image");
            for y in 0..180 {
                for x in 0..240 {
                    assert_eq!(d1.get(x, y), d8.get(x, y), "{mode:?} dot {x},{y}");
                }
            }
        }
    }

    fn lit(d: &Dots) -> usize {
        (0..d.h)
            .flat_map(|y| (0..d.w).map(move |x| (x, y)))
            .filter(|&(x, y)| d.get(x, y).is_some())
            .count()
    }

    #[test]
    fn cube_covers_the_middle_not_the_corners() {
        let c = rammi::colors::Colors::default().resolve();
        for mode in Mode::ALL {
            let v = View {
                yaw: 0.6,
                pitch: 0.4,
                zoom: 1.0,
                mode,
                ortho: false,
                fit: None,
                cull: false,
            };
            let d = render(&mesh::cube(), &v, &c, 80, 80);
            assert!(lit(&d) > 100, "{mode:?}");
            assert!(d.get(0, 0).is_none() && d.get(79, 79).is_none());
        }
        let solid = render(
            &mesh::cube(),
            &View {
                yaw: 0.6,
                pitch: 0.4,
                zoom: 1.0,
                mode: Mode::Solid,
                ortho: false,
                fit: None,
                cull: false,
            },
            &c,
            80,
            80,
        );
        assert!(solid.get(40, 40).is_some());
    }

    #[test]
    fn culling_a_closed_mesh_changes_nothing_visible() {
        let c = rammi::colors::Colors::default().resolve();
        for ortho in [false, true] {
            for (yaw, pitch) in [(0.6, 0.4), (2.5, -0.7), (-1.2, 1.3)] {
                let view = |cull| View {
                    yaw,
                    pitch,
                    zoom: 1.0,
                    mode: Mode::Solid,
                    ortho,
                    fit: None,
                    cull,
                };
                let cube = mesh::cube();
                assert_eq!(
                    image(&cube, &view(true), &c, 60, 60),
                    image(&cube, &view(false), &c, 60, 60),
                    "ortho {ortho} yaw {yaw} pitch {pitch}"
                );
                // Wound the other way, the near faces are culled and the far walls show
                // from inside: a different picture, so culling did drop faces.
                let mut inside = mesh::cube();
                for t in &mut inside.tris {
                    t.swap(1, 2);
                }
                assert_ne!(
                    image(&inside, &view(true), &c, 60, 60),
                    image(&inside, &view(false), &c, 60, 60),
                    "inside-out: the far walls"
                );
            }
        }
    }
}

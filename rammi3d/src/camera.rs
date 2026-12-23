//! The camera as plain data: turntable angles round the vertical, perspective from a field of
//! view, framed on a set of points, then zoomed, nudged and panned. `Camera` projects world
//! points to the screen (`at`) and screen points back to the ground (`ground_at`).
//!
//! World: x right, y up, z toward the viewer at yaw 0. Screen: grid pixels, y down. A
//! projected point carries 1 / depth as its third value (bigger is nearer), which
//! interpolates straight across the screen under perspective (`canvas` relies on it).
//!
//! This is the shared core: no settings, input or saved state. A front-end (a widget's fixed
//! preset, or an interactive viewport) fills `CameraParams` each frame.

/// A world point.
pub type V3 = [f32; 3];
/// A projected point: screen x, y (grid pixels) and 1 / depth.
pub type S3 = [f32; 3];

/// What the camera does this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraParams {
    /// Round the vertical, radians.
    pub yaw: f32,
    /// Down from edge-on, radians.
    pub pitch: f32,
    /// Degrees.
    pub fov: f32,
    /// 1: the frame points fill the picture.
    pub zoom: f32,
    /// A shift of the picture in units of the framing scale (x right, y down): what holds a
    /// drag's pivot still. Scales with the picture, so it survives a resize.
    pub nudge: [f32; 2],
    /// A ground point (x, z) to pan toward, and how far: 0 framed as usual, 1 that point in
    /// the middle of the picture.
    pub focus: [f32; 2],
    pub focus_weight: f32,
}

impl Default for CameraParams {
    fn default() -> Self {
        CameraParams {
            yaw: 0.0,
            pitch: 0.6,
            fov: 34.0,
            zoom: 1.0,
            nudge: [0.0, 0.0],
            focus: [0.0, 0.0],
            focus_weight: 0.0,
        }
    }
}

/// A camera placed for one picture size.
#[derive(Clone, Debug)]
pub struct Camera {
    yaw: (f32, f32),
    pitch: (f32, f32),
    dist: f32,
    k: f32,
    off: [f32; 2],
}

impl Camera {
    /// For a `w`×`h` picture, framed so the `frame` points fill it (98 % across, 96 % down)
    /// at zoom 1, then zoomed, nudged and panned. The camera sits far enough back that a
    /// model within one unit of the origin is in front of it.
    pub fn framed(p: &CameraParams, frame: &[V3], w: usize, h: usize) -> Camera {
        let dist = 1.0 / (p.fov.to_radians() / 2.0).tan() + 1.2;
        let mut cam = Camera {
            yaw: p.yaw.sin_cos(),
            pitch: p.pitch.sin_cos(),
            dist,
            k: 1.0,
            off: [0.0, 0.0],
        };
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for &q in frame {
            let u = cam.unit(q);
            for j in 0..2 {
                lo[j] = lo[j].min(u[j]);
                hi[j] = hi[j].max(u[j]);
            }
        }
        if frame.is_empty() {
            (lo, hi) = ([-1.0; 2], [1.0; 2]);
        }
        let k = ((w as f32 * 0.98) / (hi[0] - lo[0]).max(1e-6))
            .min((h as f32 * 0.96) / (hi[1] - lo[1]).max(1e-6))
            * p.zoom;
        cam.k = k;
        cam.off = [
            w as f32 / 2.0 - (lo[0] + hi[0]) / 2.0 * k + p.nudge[0] * k,
            h as f32 / 2.0 + (lo[1] + hi[1]) / 2.0 * k + p.nudge[1] * k,
        ];
        if p.focus_weight > 0.0 {
            let f = cam.at([p.focus[0], 0.0, p.focus[1]]);
            cam.off[0] += (w as f32 / 2.0 - f[0]) * p.focus_weight;
            cam.off[1] += (h as f32 / 2.0 - f[1]) * p.focus_weight;
        }
        cam
    }

    /// Turned and projected, unscaled: x, y (up) and 1 / depth.
    fn unit(&self, p: V3) -> S3 {
        let (sy, cy) = self.yaw;
        let (sp, cp) = self.pitch;
        let x = p[0] * cy + p[2] * sy;
        let z = -p[0] * sy + p[2] * cy;
        let y = p[1] * cp - z * sp;
        let z = p[1] * sp + z * cp;
        let d = (self.dist - z).max(0.05);
        let f = self.dist / d;
        [x * f, y * f, 1.0 / d]
    }

    /// Screen x, y (grid pixels, y down) and 1 / depth.
    pub fn at(&self, p: V3) -> S3 {
        let u = self.unit(p);
        [
            self.off[0] + u[0] * self.k,
            self.off[1] - u[1] * self.k,
            u[2],
        ]
    }

    /// Screen px per unit of `CameraParams::nudge`.
    pub fn scale(&self) -> f32 {
        self.k
    }

    /// How near a projected point is, 1 at `radius` in front of the origin, 0 at `radius`
    /// behind it: for fading the far side.
    pub fn near(&self, s: S3, radius: f32) -> f32 {
        let d = 1.0 / s[2].max(1e-6);
        ((self.dist + radius - d) / (2.0 * radius)).clamp(0.0, 1.0)
    }

    /// The point on the ground (y = 0; x, z) seen at screen point `s`, if the ground is there
    /// (not above the horizon or behind the camera).
    pub fn ground_at(&self, s: [f32; 2]) -> Option<[f32; 2]> {
        let u = [(s[0] - self.off[0]) / self.k, (self.off[1] - s[1]) / self.k];
        let (sy, cy) = self.yaw;
        let (sp, cp) = self.pitch;
        // Along the ray x' = u0·(dist − z')/dist, y' = u1·(dist − z')/dist; on the ground
        // y = y'·cp + z'·sp = 0.
        let den = sp - u[1] * cp / self.dist;
        if den.abs() < 1e-6 {
            return None;
        }
        let z = -u[1] * cp / den;
        let d = self.dist - z;
        if d <= 0.05 {
            return None;
        }
        let (x, y) = (u[0] * d / self.dist, u[1] * d / self.dist);
        let zr = -y * sp + z * cp;
        Some([x * cy - zr * sy, x * sy + zr * cy])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: [V3; 4] = [
        [-1.0, 0.0, -1.0],
        [1.0, 0.0, -1.0],
        [1.0, 0.0, 1.0],
        [-1.0, 0.0, 1.0],
    ];

    #[test]
    fn the_frame_points_fill_the_picture() {
        let cam = Camera::framed(&CameraParams::default(), &SQUARE, 160, 90);
        let s: Vec<S3> = SQUARE.iter().map(|&q| cam.at(q)).collect();
        let (x0, x1) = s
            .iter()
            .fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p[0]), a.1.max(p[0])));
        let (y0, y1) = s
            .iter()
            .fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p[1]), a.1.max(p[1])));
        // Fills one way (98 % across or 96 % down) and fits the other, centred.
        let fill = ((x1 - x0) / 160.0).max((y1 - y0) / 90.0);
        assert!((fill - 0.98).abs() < 0.03, "{fill}");
        assert!(((x0 + x1) / 2.0 - 80.0).abs() < 0.5 && ((y0 + y1) / 2.0 - 45.0).abs() < 0.5);
    }

    #[test]
    fn the_ground_under_a_screen_point_projects_back_to_it() {
        for p in [
            CameraParams::default(),
            CameraParams {
                yaw: 2.0,
                pitch: 1.3,
                zoom: 2.5,
                nudge: [0.2, -0.1],
                ..CameraParams::default()
            },
        ] {
            let cam = Camera::framed(&p, &SQUARE, 160, 90);
            for s in [[80.0, 45.0], [20.0, 70.0], [150.0, 60.0]] {
                let g = cam.ground_at(s).expect("ground there");
                let back = cam.at([g[0], 0.0, g[1]]);
                assert!((back[0] - s[0]).abs() < 0.01 && (back[1] - s[1]).abs() < 0.01);
            }
        }
        let flat = CameraParams {
            pitch: 0.05,
            ..CameraParams::default()
        };
        assert!(
            Camera::framed(&flat, &SQUARE, 160, 90)
                .ground_at([80.0, -500.0])
                .is_none()
        );
    }

    #[test]
    fn the_focus_comes_to_the_middle_and_a_nudge_shifts_by_the_scale() {
        let p = CameraParams {
            zoom: 2.0,
            focus: [0.4, -0.3],
            focus_weight: 1.0,
            ..CameraParams::default()
        };
        let s = Camera::framed(&p, &SQUARE, 160, 90).at([0.4, 0.0, -0.3]);
        assert!(
            (s[0] - 80.0).abs() < 0.01 && (s[1] - 45.0).abs() < 0.01,
            "{s:?}"
        );
        let a = Camera::framed(&CameraParams::default(), &SQUARE, 160, 90);
        let b = Camera::framed(
            &CameraParams {
                nudge: [0.1, 0.0],
                ..CameraParams::default()
            },
            &SQUARE,
            160,
            90,
        );
        let (sa, sb) = (a.at([0.0; 3]), b.at([0.0; 3]));
        assert!((sb[0] - sa[0] - 0.1 * a.scale()).abs() < 1e-3);
    }
}

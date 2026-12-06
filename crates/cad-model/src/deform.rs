//! Deformation of bodies by smooth maps of space: Bend, Twist, Taper and
//! Shear about an axis (Simple Deform), and lattice (free-form)
//! deformation with a trivariate Bernstein control lattice (Sederberg &
//! Parry). The body keeps its topology and names; every face becomes a
//! B-spline fitted through the mapped points of its surface over its own
//! parameter box, every edge a B-spline through its mapped points at its
//! own parameters, so the pcurves stay valid. Edge tolerances record the
//! fit's deviation.

use crate::builder::loop_uv_polygon;
use crate::surface::interpolate_grid;
use crate::{ModelError, ModelResult};
use cad_brep::{Body, FaceId};
use cad_geom::{Curve3, Nurbs, Surface};
use cad_math::{Frame, Point3, Vec2, Vec3};
use rayon::prelude::*;
use std::f64::consts::PI;

/// A deformation of space. Axis deformations act along `frame.z` from
/// `frame.origin` over `length`; points before the range are left alone
/// and points beyond it follow the end of the range rigidly.
#[derive(Clone, Debug, PartialEq)]
pub enum DeformMap {
    /// Bend towards `frame.x` by `angle` over `length`.
    Bend {
        /// Axis frame.
        frame: Frame,
        /// Bend angle, radians.
        angle: f64,
        /// Length of the bent range.
        length: f64,
    },
    /// Twist about the axis by `angle` over `length`.
    Twist {
        /// Axis frame.
        frame: Frame,
        /// Twist angle, radians.
        angle: f64,
        /// Length of the twisted range.
        length: f64,
    },
    /// Scale across the axis linearly to `scale` at `length`.
    Taper {
        /// Axis frame.
        frame: Frame,
        /// Scale at the end of the range.
        scale: f64,
        /// Length of the tapered range.
        length: f64,
    },
    /// Shear along `frame.x` by `angle` over `length`.
    Shear {
        /// Axis frame.
        frame: Frame,
        /// Shear angle, radians (|angle| < 90°).
        angle: f64,
        /// Length of the sheared range.
        length: f64,
    },
    /// Free-form deformation by a control lattice.
    Lattice(Lattice),
}

/// A Bernstein control lattice over an axis-aligned box: control point
/// `(i, j, k)` starts at the box's `(i/l, j/m, k/n)` and may be moved.
#[derive(Clone, Debug, PartialEq)]
pub struct Lattice {
    /// Box corner.
    pub min: Point3,
    /// Opposite corner.
    pub max: Point3,
    /// Divisions `[l, m, n]` (control points per direction minus one).
    pub divisions: [usize; 3],
    /// Control points, `points[(i * (m + 1) + j) * (n + 1) + k]`.
    pub points: Vec<Point3>,
}

impl Lattice {
    /// The undeformed lattice of a box.
    pub fn new(min: Point3, max: Point3, divisions: [usize; 3]) -> ModelResult<Self> {
        let [l, m, n] = divisions;
        if l == 0 || m == 0 || n == 0 || l > 12 || m > 12 || n > 12 {
            return Err(ModelError::Degenerate(
                "lattice divisions must be 1 to 12".into(),
            ));
        }
        let size = max - min;
        if size.min_element() <= 0.0 {
            return Err(ModelError::Degenerate("the lattice box is flat".into()));
        }
        let mut points = Vec::with_capacity((l + 1) * (m + 1) * (n + 1));
        for i in 0..=l {
            for j in 0..=m {
                for k in 0..=n {
                    points.push(
                        min + size
                            * Vec3::new(
                                i as f64 / l as f64,
                                j as f64 / m as f64,
                                k as f64 / n as f64,
                            ),
                    );
                }
            }
        }
        Ok(Self {
            min,
            max,
            divisions,
            points,
        })
    }

    /// Index of control point `(i, j, k)`.
    pub fn index(&self, ijk: [usize; 3]) -> Option<usize> {
        let [l, m, n] = self.divisions;
        let [i, j, k] = ijk;
        (i <= l && j <= m && k <= n).then_some((i * (m + 1) + j) * (n + 1) + k)
    }

    fn map(&self, p: Point3) -> Point3 {
        let size = self.max - self.min;
        let s = (p - self.min) / size;
        // Outside the box: translate with the nearest boundary point.
        let c = s.clamp(Vec3::ZERO, Vec3::ONE);
        let [l, m, n] = self.divisions;
        let (bu, bv, bw) = (bernstein(l, c.x), bernstein(m, c.y), bernstein(n, c.z));
        let mut q = Vec3::ZERO;
        for i in 0..=l {
            for j in 0..=m {
                let w = bu[i] * bv[j];
                if w == 0.0 {
                    continue;
                }
                for k in 0..=n {
                    q += self.points[(i * (m + 1) + j) * (n + 1) + k] * (w * bw[k]);
                }
            }
        }
        q + (s - c) * size
    }
}

/// Bernstein polynomials of degree `n` at `t`.
fn bernstein(n: usize, t: f64) -> Vec<f64> {
    let mut b = vec![0.0; n + 1];
    b[0] = 1.0;
    for d in 1..=n {
        for i in (0..=d).rev() {
            let left = if i > 0 { b[i - 1] * t } else { 0.0 };
            b[i] = b[i] * (1.0 - t) + left;
        }
    }
    b
}

impl DeformMap {
    /// Where a point goes.
    pub fn map(&self, p: Point3) -> Point3 {
        match self {
            DeformMap::Lattice(l) => l.map(p),
            DeformMap::Bend {
                frame,
                angle,
                length,
            } => {
                let (x, y, z) = local(frame, p);
                if angle.abs() < 1e-12 {
                    return p;
                }
                let r = length / angle;
                let t = z.clamp(0.0, *length);
                let phi = angle * t / length;
                let rr = r - x;
                let (xb, zb) = (r - rr * phi.cos(), rr * phi.sin());
                // Beyond the range: straight on along the bent end.
                let rest = z - t;
                let (dx, dz) = (phi.sin(), phi.cos());
                global(frame, xb + rest * dx, y, zb + rest * dz)
            }
            DeformMap::Twist {
                frame,
                angle,
                length,
            } => {
                let (x, y, z) = local(frame, p);
                let a = angle * (z / length).clamp(0.0, 1.0);
                let (s, c) = a.sin_cos();
                global(frame, x * c - y * s, x * s + y * c, z)
            }
            DeformMap::Taper {
                frame,
                scale,
                length,
            } => {
                let (x, y, z) = local(frame, p);
                let k = 1.0 + (scale - 1.0) * (z / length).clamp(0.0, 1.0);
                global(frame, x * k, y * k, z)
            }
            DeformMap::Shear {
                frame,
                angle,
                length,
            } => {
                let (x, y, z) = local(frame, p);
                let d = angle.tan() * z.clamp(0.0, *length);
                global(frame, x + d, y, z)
            }
        }
    }

    fn check(&self) -> ModelResult<()> {
        let bad = |m: &str| Err(ModelError::Degenerate(m.into()));
        match self {
            DeformMap::Bend { length, angle, .. } | DeformMap::Twist { length, angle, .. } => {
                if *length <= 0.0 {
                    return bad("the deformed range needs a length");
                }
                if angle.abs() > 4.0 * PI {
                    return bad("the angle is at most two turns");
                }
            }
            DeformMap::Taper { length, scale, .. } => {
                if *length <= 0.0 || *scale <= 0.0 {
                    return bad("the taper needs a length and a positive scale");
                }
            }
            DeformMap::Shear { length, angle, .. } => {
                if *length <= 0.0 || angle.abs() >= PI / 2.0 - 1e-3 {
                    return bad("the shear needs a length and an angle below 90°");
                }
            }
            DeformMap::Lattice(_) => {}
        }
        Ok(())
    }
}

fn local(f: &Frame, p: Point3) -> (f64, f64, f64) {
    let d = p - f.origin;
    (d.dot(f.x), d.dot(f.y), d.dot(f.z))
}

fn global(f: &Frame, x: f64, y: f64, z: f64) -> Point3 {
    f.origin + f.x * x + f.y * y + f.z * z
}

/// The parameter box of a face (its loops' extent).
fn uv_box(body: &Body, face: FaceId) -> (Vec2, Vec2) {
    let mut lo = Vec2::splat(f64::INFINITY);
    let mut hi = Vec2::splat(f64::NEG_INFINITY);
    for &l in &body.faces[face].loops {
        for p in loop_uv_polygon(body, l) {
            lo = lo.min(p);
            hi = hi.max(p);
        }
    }
    (lo, hi)
}

/// Grid samples along one parameter direction: more for curved and large
/// spans.
fn samples(len3d: f64, turn: f64, ctrl: usize) -> usize {
    let by_len = (len3d / 2.0).ceil() as usize;
    let by_turn = (turn / (PI / 16.0)).ceil() as usize;
    (by_len.max(by_turn).max(2 * ctrl) + 1).clamp(9, 65)
}

fn fit_face(body: &Body, face: FaceId, map: &DeformMap) -> ModelResult<Surface> {
    let s = &body.faces[face].surface;
    let (lo, hi) = uv_box(body, face);
    if !(hi.x > lo.x && hi.y > lo.y) {
        return Err(ModelError::Degenerate("a face with no area".into()));
    }
    // Extent and turning of the mapped surface along each direction.
    let probe = |along_u: bool| -> (f64, f64) {
        let pts: Vec<Point3> = (0..=24)
            .map(|i| {
                let f = i as f64 / 24.0;
                let (u, v) = if along_u {
                    (lo.x + (hi.x - lo.x) * f, 0.5 * (lo.y + hi.y))
                } else {
                    (0.5 * (lo.x + hi.x), lo.y + (hi.y - lo.y) * f)
                };
                map.map(s.eval(u, v))
            })
            .collect();
        let len = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
        let turn = pts
            .windows(3)
            .map(|w| (w[1] - w[0]).angle_between(w[2] - w[1]))
            .filter(|a| a.is_finite())
            .sum();
        (len, turn)
    };
    let (ctrl_u, ctrl_v) = match s {
        Surface::BSpline(n) => (n.nu, n.nv),
        _ => (0, 0),
    };
    let (lu, tu) = probe(true);
    let (lv, tv) = probe(false);
    let (nu, nv) = (samples(lu, tu, ctrl_u), samples(lv, tv, ctrl_v));
    let us: Vec<f64> = (0..nu)
        .map(|i| lo.x + (hi.x - lo.x) * i as f64 / (nu - 1) as f64)
        .collect();
    let vs: Vec<f64> = (0..nv)
        .map(|j| lo.y + (hi.y - lo.y) * j as f64 / (nv - 1) as f64)
        .collect();
    let grid: Vec<Vec<Point3>> = us
        .iter()
        .map(|&u| vs.iter().map(|&v| map.map(s.eval(u, v))).collect())
        .collect();
    Ok(Surface::BSpline(interpolate_grid(&grid, &us, &vs)?))
}

/// Deforms a body by a map of space.
pub fn deform(body: &Body, map: &DeformMap) -> ModelResult<Body> {
    if body.is_mesh() {
        return Err(ModelError::MeshBody);
    }
    map.check()?;
    let faces = body.faces.ids();
    let surfaces: Vec<ModelResult<Surface>> =
        faces.par_iter().map(|&f| fit_face(body, f, map)).collect();
    let mut out = body.clone();
    for (&f, s) in faces.iter().zip(surfaces) {
        out.faces[f].surface = s?;
    }
    for (_, v) in out.vertices.iter_mut() {
        v.point = map.map(v.point);
    }
    let edge_ids = out.edges.ids();
    let curves: Vec<Option<(Curve3, f64)>> = edge_ids
        .par_iter()
        .map(|&e| {
            let edge = &body.edges[e];
            if edge.degenerate {
                return None;
            }
            let iv = edge.interval;
            let n = match &edge.curve {
                Curve3::Line(_) => 33,
                Curve3::BSpline(b) => (4 * b.ctrl.len() + 1).clamp(33, 257),
                _ => 65,
            };
            let ts: Vec<f64> = (0..n).map(|i| iv.lerp(i as f64 / (n - 1) as f64)).collect();
            let pts: Vec<Point3> = ts.iter().map(|&t| map.map(edge.curve.eval(t))).collect();
            let fit = Nurbs::interpolate_with_params(&pts, &ts, 3).ok()?;
            Some((Curve3::BSpline(fit), 0.0))
        })
        .collect();
    for (&e, c) in edge_ids.iter().zip(curves) {
        if let Some((curve, _)) = c {
            out.edges[e].curve = curve;
        }
    }
    // Record how far the fitted faces stray from the edges along their
    // pcurves.
    for &e in &edge_ids {
        if out.edges[e].degenerate {
            continue;
        }
        let iv = out.edges[e].interval;
        let mut dev: f64 = 0.0;
        for &c in &out.edges[e].coedges {
            let ce = &out.coedges[c];
            let s = &out.faces[out.loops[ce.owner].face].surface;
            for i in 0..=16 {
                let t = iv.lerp(i as f64 / 16.0);
                let uv = ce.pcurve.eval(t);
                dev = dev.max(s.eval(uv.x, uv.y).distance(out.edges[e].curve.eval(t)));
            }
        }
        let t = out.edges[e].tolerance.max(dev * 1.5);
        out.edges[e].tolerance = t;
        for v in [out.edges[e].start, out.edges[e].end] {
            let vt = out.vertices[v].tolerance.max(t);
            out.vertices[v].tolerance = vt;
        }
    }
    Ok(out)
}

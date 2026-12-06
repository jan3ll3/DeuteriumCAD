//! The surface of a blend across one edge, built from its stations: an
//! exact cylinder, torus, plane or cone where the edge and faces allow,
//! otherwise a NURBS canal surface (fillet) or ruled surface (chamfer).
//! The surface is parameterised by the edge parameter `t` along and a
//! fraction `s ∈ [0, 1]` across, from the left contact to the right one;
//! `uv(t, s)` maps that to the surface's own parameters, affinely, so the
//! contact curves and sections are straight lines in the blend's
//! parameter space.

use super::station::{Station, Stations};
use crate::{ModelError, ModelResult};
use cad_geom::{Circle3, Curve2, Curve3, Line3, Nurbs, NurbsSurface, Surface};
use cad_math::{DVec4, Frame, Interval, Point3, Tolerance, Vec2, Vec3};
use std::f64::consts::{PI, TAU};

/// How the blend's `(t, s)` map to the surface's `(u, v)`.
#[derive(Clone, Copy, Debug)]
enum Map {
    /// `u = s·phi` (or `(1 − s)·phi`), `v = t` (a cylinder).
    Cylinder { phi: f64, left_first: bool },
    /// `u = t`, `v = v0 + s·(v1 − v0)` (a torus, cone or cylinder about
    /// the edge's axis).
    Revolved { v0: f64, v1: f64 },
    /// `u = t`, `v = s·w` (a plane whose `x` is the edge direction).
    Plane { w: f64 },
    /// `u = t`, `v = s` (a NURBS).
    Nurbs,
}

/// The blend surface of one edge.
#[derive(Clone, Debug)]
pub(crate) struct BlendSurface {
    pub surface: Surface,
    map: Map,
    pub stations: Stations,
    /// The contact curves (parameter `t`) and, for a NURBS, their pcurves
    /// on the faces interpolated with the same knots.
    left: Curve3,
    right: Curve3,
    pub left_pc: Option<Curve2>,
    pub right_pc: Option<Curve2>,
}

impl BlendSurface {
    /// Builds the surface of an edge's stations. `edge` is the edge's
    /// curve, `faces` its two surfaces (left, right).
    pub fn build(
        stations: Stations,
        edge: &Curve3,
        faces: (&Surface, &Surface),
        tol: &Tolerance,
        fit_tol: f64,
    ) -> ModelResult<BlendSurface> {
        if stations.weight_scale == 1.0
            && stations.list.iter().all(|s| s.conic.is_none())
            && let Some(b) = exact(&stations, edge, faces, tol, fit_tol)
        {
            return Ok(b);
        }
        nurbs(stations, fit_tol)
    }

    /// The surface's parameters of the blend point `(t, s)`.
    pub fn uv(&self, t: f64, s: f64) -> Vec2 {
        match self.map {
            Map::Cylinder { phi, left_first } => {
                let u = if left_first { s * phi } else { (1.0 - s) * phi };
                Vec2::new(u, t)
            }
            Map::Revolved { v0, v1 } => Vec2::new(t, v0 + s * (v1 - v0)),
            Map::Plane { w } => Vec2::new(t, s * w),
            Map::Nurbs => Vec2::new(t, s),
        }
    }

    /// The blend point `(t, s)`.
    pub fn eval(&self, t: f64, s: f64) -> Point3 {
        let uv = self.uv(t, s);
        self.surface.eval(uv.x, uv.y)
    }

    /// The contact curve on the left (`s = 0`) or right (`s = 1`) face,
    /// parameterised by `t`.
    pub fn contact(&self, right: bool) -> &Curve3 {
        if right { &self.right } else { &self.left }
    }

    /// The pcurve on the blend of the contact curve over `iv`.
    pub fn contact_pcurve(&self, right: bool, iv: Interval) -> Curve2 {
        let s = if right { 1.0 } else { 0.0 };
        cad_geom::pcurve::linear_uv(self.uv(iv.t0, s), self.uv(iv.t1, s), iv)
    }

    /// The section at a station, from the left contact to the right one:
    /// the curve, its interval and its pcurve on the blend.
    pub fn section(&self, st: &Station) -> (Curve3, Interval, Curve2) {
        let (curve, iv) = match (self.map, &self.surface) {
            // The NURBS's own section (a rational quadratic in `s`, which
            // is not the arc's angle): its parameter is the blend's `s`.
            (Map::Nurbs, Surface::BSpline(n)) => (
                Curve3::BSpline(exact_iso_u(n, st.t)),
                Interval::raw(0.0, 1.0),
            ),
            _ => section_curve(st, self.stations.ball),
        };
        let pc = cad_geom::pcurve::linear_uv(self.uv(st.t, 0.0), self.uv(st.t, 1.0), iv);
        (curve, iv, pc)
    }

    /// Where the blend meets a face `f3` (with `sense` its orientation)
    /// past the end `end` (`true`: at `t1`) of the edge: for fractions
    /// `s` across, the parameter `t` at which `S(t, s)` lies on `f3`,
    /// solved on the extension. Returns the samples `(s, t)`, refined
    /// until a cubic through the points is within `fit_tol`.
    pub fn end_samples(
        &self,
        end: bool,
        f3: &Surface,
        sense: f64,
        fit_tol: f64,
        tol: &Tolerance,
    ) -> ModelResult<Vec<(f64, f64)>> {
        let range = self.stations.range();
        let iv = self.stations.interval;
        let (lo, hi) = if end {
            (iv.lerp(0.5), range.t1)
        } else {
            (range.t0, iv.lerp(0.5))
        };
        let t_end = if end { iv.t1 } else { iv.t0 };
        let dist = |p: Point3| -> f64 {
            let (u, v) = f3.closest_point(p);
            let d = f3.derivs(u, v);
            (p - d.p).dot(d.normal() * sense)
        };
        let solve = |s: f64| -> Option<f64> {
            // Scan outwards first, then inwards, and bisect the first
            // sign change against the end's side.
            let n = 32;
            let g = |t: f64| dist(self.eval(t, s));
            let g_end = g(t_end);
            if g_end.abs() < tol.linear * 1e-3 {
                return Some(t_end);
            }
            let mut bracket: Option<(f64, f64)> = None;
            // A tangent curved end face has two roots, one on either
            // side of the seam. Search the full outward interval first:
            // alternating different-sized steps on the two intervals can
            // find the inward root before reaching the outward one.
            let (out, inside) = if end { (hi, lo) } else { (lo, hi) };
            'scan: for boundary in [out, inside] {
                for k in 1..=n {
                    let f = k as f64 / n as f64;
                    let t = t_end + (boundary - t_end) * f;
                    if g(t).signum() != g_end.signum() {
                        bracket = Some((t.min(t_end), t.max(t_end)));
                        break 'scan;
                    }
                }
            }
            let (mut a, mut b) = bracket?;
            let mut ga = g(a);
            for _ in 0..100 {
                let m = 0.5 * (a + b);
                let gm = g(m);
                if gm.abs() < tol.linear * 1e-4 || (b - a) < 1e-14 * (1.0 + t_end.abs()) {
                    return Some(m);
                }
                if gm.signum() == ga.signum() {
                    a = m;
                    ga = gm;
                } else {
                    b = m;
                }
            }
            Some(0.5 * (a + b))
        };
        let mut ss: Vec<f64> = (0..=8).map(|i| i as f64 / 8.0).collect();
        let mut samples: Vec<(f64, f64)> = Vec::new();
        for _round in 0..6 {
            samples = ss
                .iter()
                .map(|&s| solve(s).map(|t| (s, t)))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| {
                    ModelError::Unsupported(
                        "the blend does not reach the face at the end of the edge".into(),
                    )
                })?;
            let pts: Vec<Point3> = samples.iter().map(|&(s, t)| self.eval(t, s)).collect();
            let Ok(curve) = Nurbs::interpolate_with_params(&pts, &ss, 3) else {
                break;
            };
            let mut refined = Vec::with_capacity(ss.len() * 2);
            let mut bad = false;
            for w in ss.windows(2) {
                refined.push(w[0]);
                let sm = 0.5 * (w[0] + w[1]);
                let Some(tm) = solve(sm) else { continue };
                if curve.eval(sm).distance(self.eval(tm, sm)) > fit_tol {
                    refined.push(sm);
                    bad = true;
                }
            }
            refined.push(1.0);
            if !bad {
                break;
            }
            ss = refined;
        }
        Ok(samples)
    }
}

/// The exact iso-curve of a NURBS surface at `u` (parameterised by `v`):
/// the surface's control rows combined with the `u` basis functions.
fn exact_iso_u(s: &NurbsSurface, u: f64) -> Nurbs {
    let (du, _) = s.domain();
    let u = du.clamp(u);
    let span = cad_geom::nurbs::find_span(s.nu - 1, s.degree_u, u, &s.knots_u);
    let mut basis = vec![0.0; s.degree_u + 1];
    cad_geom::nurbs::basis_funs(span, u, s.degree_u, &s.knots_u, &mut basis);
    let ctrl: Vec<DVec4> = (0..s.nv)
        .map(|j| {
            let mut p = DVec4::ZERO;
            for (k, b) in basis.iter().enumerate() {
                let i = span - s.degree_u + k;
                p += s.ctrl[i * s.nv + j] * *b;
            }
            p
        })
        .collect();
    Nurbs {
        degree: s.degree_v,
        knots: s.knots_v.clone(),
        ctrl,
    }
}

/// The section curve at a station, from the left contact to the right.
pub(crate) fn section_curve(st: &Station, ball: bool) -> (Curve3, Interval) {
    if ball {
        let r = (st.cl - st.center).length();
        let x = (st.cl - st.center) / r;
        let b = (st.cr - st.center).normalize_or_zero();
        let z = x.cross(b).normalize_or_zero();
        let y = z.cross(x);
        let phi = b.dot(x).clamp(-1.0, 1.0).acos();
        (
            Curve3::Circle(Circle3 {
                frame: Frame {
                    origin: st.center,
                    x,
                    y,
                    z,
                },
                radius: r,
            }),
            Interval::raw(0.0, phi),
        )
    } else {
        let len = (st.cr - st.cl).length();
        (
            Curve3::Line(Line3 {
                origin: st.cl,
                dir: (st.cr - st.cl) / len,
            }),
            Interval::raw(0.0, len),
        )
    }
}

/// A tangent rational conic between fixed contacts. Reducing its weight
/// continuously moves the round towards a flat cut, retaining tangency.
pub(crate) fn conic_section(st: &Station, scale: f64) -> (Curve3, Interval) {
    let (control, w) = conic_control(st);
    let weight = w * scale;
    let h = |p: Point3, w: f64| DVec4::new(p.x * w, p.y * w, p.z * w, w);
    (
        Curve3::BSpline(Nurbs {
            degree: 2,
            knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            ctrl: vec![h(st.cl, 1.0), h(control, weight), h(st.cr, 1.0)],
        }),
        Interval::raw(0.0, 1.0),
    )
}

fn conic_control(st: &Station) -> (Point3, f64) {
    if let Some(conic) = st.conic {
        return conic;
    }
    let r = st.cl.distance(st.center);
    let a = (st.cl - st.center) / r;
    let b = (st.cr - st.center).normalize_or_zero();
    let w = (0.5 * a.dot(b).clamp(-1.0, 1.0).acos()).cos();
    let control = st.center + (a + b).normalize_or_zero() * (r / w);
    (control, w)
}

/// The face is a surface of revolution about `axis` through `origin`.
fn coaxial(s: &Surface, origin: Point3, axis: Vec3, tol: &Tolerance) -> bool {
    let on_axis = |p: Point3| (p - origin).cross(axis).length() <= tol.linear * 10.0;
    match s {
        Surface::Plane(p) => tol.dir_parallel(p.frame.z, axis),
        Surface::Cylinder(c) => tol.dir_parallel(c.frame.z, axis) && on_axis(c.frame.origin),
        Surface::Cone(c) => tol.dir_parallel(c.frame.z, axis) && on_axis(c.frame.origin),
        Surface::Sphere(c) => on_axis(c.frame.origin),
        Surface::Torus(c) => tol.dir_parallel(c.frame.z, axis) && on_axis(c.frame.origin),
        Surface::BSpline(_) => false,
    }
}

/// An exact surface through the stations, when the edge and faces allow
/// one and it reproduces every station within `fit_tol`.
fn exact(
    stations: &Stations,
    edge: &Curve3,
    faces: (&Surface, &Surface),
    tol: &Tolerance,
    fit_tol: f64,
) -> Option<BlendSurface> {
    let list = &stations.list;
    let mid = &list[list.len() / 2];
    let candidate: Option<(Surface, Map, Curve3, Curve3)> = match edge {
        Curve3::Line(l) => {
            if !matches!(faces.0, Surface::Plane(_)) || !matches!(faces.1, Surface::Plane(_)) {
                return None;
            }
            let d = l.dir.normalize();
            let line = |p: Point3, t: f64| {
                Curve3::Line(Line3 {
                    origin: p - d * t,
                    dir: d,
                })
            };
            let left = line(mid.cl, mid.t);
            let right = line(mid.cr, mid.t);
            if stations.ball {
                let r = (mid.cl - mid.center).length();
                let a = (mid.cl - mid.center) / r;
                let b = (mid.cr - mid.center).normalize_or_zero();
                let phi = a.dot(b).clamp(-1.0, 1.0).acos();
                let left_first = a.cross(b).dot(d) > 0.0;
                let x = if left_first { a } else { b };
                let frame = Frame {
                    origin: mid.center - d * mid.t,
                    x,
                    y: d.cross(x),
                    z: d,
                };
                Some((
                    Surface::cylinder(frame, r),
                    Map::Cylinder { phi, left_first },
                    left,
                    right,
                ))
            } else {
                let w = (mid.cr - mid.cl).length();
                let y = (mid.cr - mid.cl) / w;
                let frame = Frame {
                    origin: mid.cl - d * mid.t,
                    x: d,
                    y,
                    z: d.cross(y),
                };
                Some((Surface::plane(frame), Map::Plane { w }, left, right))
            }
        }
        Curve3::Circle(c) => {
            let axis = c.frame.z;
            let origin = c.frame.origin;
            if !coaxial(faces.0, origin, axis, tol) || !coaxial(faces.1, origin, axis, tol) {
                return None;
            }
            let height = |p: Point3| (p - origin).dot(axis);
            let rho = |p: Point3| (p - origin - axis * height(p)).length();
            let circle = |p: Point3| {
                Curve3::Circle(Circle3 {
                    frame: Frame {
                        origin: origin + axis * height(p),
                        ..c.frame
                    },
                    radius: rho(p),
                })
            };
            let left = circle(mid.cl);
            let right = circle(mid.cr);
            if stations.ball {
                let r = (mid.cl - mid.center).length();
                let major = rho(mid.center);
                if major <= tol.linear * 10.0 {
                    return None;
                }
                let frame = Frame {
                    origin: origin + axis * height(mid.center),
                    ..c.frame
                };
                let radial = (mid.center - frame.origin) / major;
                let ang = |p: Point3| {
                    let d = p - mid.center;
                    d.dot(axis).atan2(d.dot(radial))
                };
                let v0 = ang(mid.cl);
                let mut v1 = ang(mid.cr);
                if v1 - v0 > PI {
                    v1 -= TAU;
                } else if v0 - v1 > PI {
                    v1 += TAU;
                }
                Some((
                    Surface::torus(frame, major, r),
                    Map::Revolved { v0, v1 },
                    left,
                    right,
                ))
            } else {
                let (hl, hr) = (height(mid.cl), height(mid.cr));
                let (rl, rr) = (rho(mid.cl), rho(mid.cr));
                let frame = c.frame;
                let frame = Frame { origin, ..frame };
                if (hl - hr).abs() <= tol.linear {
                    return None;
                }
                let surface = if (rl - rr).abs() <= tol.linear {
                    Surface::cylinder(frame, rl)
                } else {
                    let tan = (rr - rl) / (hr - hl);
                    let half = tan.atan();
                    if half.abs() >= PI / 2.0 - tol.angular {
                        return None;
                    }
                    Surface::cone(frame, rl - hl * tan, half)
                };
                Some((surface, Map::Revolved { v0: hl, v1: hr }, left, right))
            }
        }
        _ => None,
    };
    let (surface, map, left, right) = candidate?;
    let b = BlendSurface {
        surface,
        map,
        stations: stations.clone(),
        left,
        right,
        left_pc: None,
        right_pc: None,
    };
    // Every station must be on it exactly.
    let ok = b.stations.list.iter().all(|st| {
        b.eval(st.t, 0.0).distance(st.cl) <= fit_tol
            && b.eval(st.t, 1.0).distance(st.cr) <= fit_tol
            && b.contact(false).eval(st.t).distance(st.cl) <= fit_tol
            && b.contact(true).eval(st.t).distance(st.cr) <= fit_tol
            && (!b.stations.ball
                || b.eval(st.t, 0.5).distance(st.center) - (st.cl - st.center).length() <= fit_tol)
    });
    ok.then_some(b)
}

/// The NURBS canal (fillet) or ruled (chamfer) surface through the
/// stations.
fn nurbs(stations: Stations, fit_tol: f64) -> ModelResult<BlendSurface> {
    let list = &stations.list;
    let ts: Vec<f64> = list.iter().map(|s| s.t).collect();
    let fit = |pts: Vec<Point3>| {
        Nurbs::interpolate_with_params(&pts, &ts, 3)
            .map_err(|e| ModelError::Degenerate(format!("blend surface: {e}")))
    };
    let row0 = fit(list.iter().map(|s| s.cl).collect())?;
    let row2 = fit(list.iter().map(|s| s.cr).collect())?;
    let left_pc = fit(list
        .iter()
        .map(|s| Vec3::new(s.uvl.x, s.uvl.y, 0.0))
        .collect())?;
    let right_pc = fit(list
        .iter()
        .map(|s| Vec3::new(s.uvr.x, s.uvr.y, 0.0))
        .collect())?;
    let nu = row0.ctrl.len();
    let degree_u = row0.degree;
    let knots_u = row0.knots.clone();
    let h = |p: Point3, w: f64| DVec4::new(p.x * w, p.y * w, p.z * w, w);
    let (nv, degree_v, knots_v, ctrl) = if stations.ball {
        // Middle row: the tangent intersection point weighted cos(φ/2).
        let mut mids = Vec::with_capacity(list.len());
        let mut ws = Vec::with_capacity(list.len());
        for st in list {
            let (q1, w) = conic_control(st);
            if w <= 1e-9 {
                return Err(ModelError::Degenerate(
                    "the blend's section is a half circle or more".into(),
                ));
            }
            let weight = w * stations.weight_scale;
            mids.push(q1 * weight);
            ws.push(Vec3::new(weight, 0.0, 0.0));
        }
        let row1 = fit(mids)?;
        let roww = fit(ws)?;
        if row1.ctrl.len() != nu || roww.ctrl.len() != nu || row2.ctrl.len() != nu {
            return Err(ModelError::Degenerate("blend surface rows differ".into()));
        }
        let mut ctrl = Vec::with_capacity(nu * 3);
        for i in 0..nu {
            let p0 = row0.point(i);
            let p1w = row1.point(i);
            let w = roww.point(i).x;
            let p2 = row2.point(i);
            ctrl.push(h(p0, 1.0));
            ctrl.push(DVec4::new(p1w.x, p1w.y, p1w.z, w));
            ctrl.push(h(p2, 1.0));
        }
        (3, 2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], ctrl)
    } else {
        if row2.ctrl.len() != nu {
            return Err(ModelError::Degenerate("blend surface rows differ".into()));
        }
        let mut ctrl = Vec::with_capacity(nu * 2);
        for i in 0..nu {
            ctrl.push(h(row0.point(i), 1.0));
            ctrl.push(h(row2.point(i), 1.0));
        }
        (2, 1, vec![0.0, 0.0, 1.0, 1.0], ctrl)
    };
    let surface = NurbsSurface::new(degree_u, degree_v, knots_u, knots_v, nu, nv, ctrl)
        .map_err(|e| ModelError::Degenerate(format!("blend surface: {e}")))?;
    let _ = fit_tol;
    Ok(BlendSurface {
        surface: Surface::BSpline(surface),
        map: Map::Nurbs,
        stations,
        left: Curve3::BSpline(row0),
        right: Curve3::BSpline(row2),
        left_pc: Some(Curve2::BSpline(left_pc)),
        right_pc: Some(Curve2::BSpline(right_pc)),
    })
}

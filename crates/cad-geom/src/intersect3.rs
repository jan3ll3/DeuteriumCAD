//! Intersections of lines and curves with surfaces, and curves with curves,
//! in space.

use crate::curve3::{Curve3, Line3};
use crate::surface::Surface;
use crate::tess::TessTol;
use cad_math::poly::{solve_quadratic, solve_quartic};
use cad_math::{DMat3, Interval, Plane, Point3, Tolerance, Vec2, Vec3};

/// A curve/surface intersection point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveSurfIsect {
    /// Curve parameter.
    pub t: f64,
    /// Surface parameters.
    pub uv: Vec2,
    /// Point.
    pub p: Point3,
}

/// Parameters along an infinite line where it meets the surface. Lines
/// lying in a plane or coincident with the surface produce no points.
pub fn line_surface(l: &Line3, s: &Surface, tol: &Tolerance) -> Vec<f64> {
    match s {
        Surface::Plane(p) => p
            .frame
            .plane()
            .intersect_line(l.origin, l.dir, tol)
            .into_iter()
            .collect(),
        Surface::Cylinder(c) => {
            let o = c.frame.to_local(l.origin);
            let d = c.frame.vec_to_local(l.dir);
            let a = d.x * d.x + d.y * d.y;
            let b = 2.0 * (o.x * d.x + o.y * d.y);
            let k = o.x * o.x + o.y * o.y - c.radius * c.radius;
            if a <= 1e-14 {
                return vec![];
            }
            solve_quadratic(a, b, k).iter().collect()
        }
        Surface::Cone(c) => {
            let o = c.frame.to_local(l.origin);
            let d = c.frame.vec_to_local(l.dir);
            let ta = c.half_angle.tan();
            let r0 = c.radius + o.z * ta;
            let dr = d.z * ta;
            let a = d.x * d.x + d.y * d.y - dr * dr;
            let b = 2.0 * (o.x * d.x + o.y * d.y) - 2.0 * r0 * dr;
            let k = o.x * o.x + o.y * o.y - r0 * r0;
            solve_quadratic(a, b, k)
                .iter()
                .filter(|&t| {
                    let z = o.z + t * d.z;
                    c.radius + z * ta >= -tol.linear
                })
                .collect()
        }
        Surface::Sphere(c) => {
            let o = l.origin - c.frame.origin;
            let b = 2.0 * o.dot(l.dir);
            let k = o.length_squared() - c.radius * c.radius;
            solve_quadratic(1.0, b, k).iter().collect()
        }
        Surface::Torus(c) => {
            let o = c.frame.to_local(l.origin);
            let d = c.frame.vec_to_local(l.dir);
            let (rr, r) = (c.major, c.minor);
            let dd = d.length_squared();
            let od = o.dot(d);
            let oo = o.length_squared();
            let k = oo + rr * rr - r * r;
            // (dd t² + 2 od t + k)² = 4R²((dx²+dy²)t² + 2(ox dx+oy dy)t + (ox²+oy²))
            let dxy = d.x * d.x + d.y * d.y;
            let oxy_d = o.x * d.x + o.y * d.y;
            let oxy = o.x * o.x + o.y * o.y;
            let a4 = dd * dd;
            let a3 = 4.0 * dd * od;
            let a2 = 4.0 * od * od + 2.0 * dd * k - 4.0 * rr * rr * dxy;
            let a1 = 4.0 * od * k - 8.0 * rr * rr * oxy_d;
            let a0 = k * k - 4.0 * rr * rr * oxy;
            solve_quartic(a4, a3, a2, a1, a0)
                .iter()
                .filter(|&t| {
                    s.implicit(l.at(t))
                        .map(|v| v.abs() <= 1e-6 * (1.0 + rr))
                        .unwrap_or(true)
                })
                .collect()
        }
        Surface::BSpline(_) => {
            // Sample along a generous range and refine distance minima.
            let b = s.bbox(Interval::raw(0.0, 1.0), Interval::raw(0.0, 1.0));
            let (ud, vd) = s.domain();
            let b = match s {
                Surface::BSpline(n) => n.bbox().union(&b),
                _ => b,
            };
            let center = b.center();
            let reach = b.diagonal() * 1.5 + 1.0;
            let t0 = l.param(center) - reach;
            let t1 = l.param(center) + reach;
            let n = 64;
            let mut seeds = Vec::new();
            let mut prev: Option<(f64, f64)> = None;
            for i in 0..=n {
                let t = t0 + (t1 - t0) * i as f64 / n as f64;
                let p = l.at(t);
                let (u, v) = s.closest_point(p);
                let q = s.eval(u, v);
                let nrm = s.normal(u, v);
                let sd = (p - q).dot(nrm);
                if let Some((pt, psd)) = prev
                    && psd.signum() != sd.signum()
                {
                    seeds.push(pt + (t - pt) * (psd / (psd - sd)));
                }
                prev = Some((t, sd));
            }
            let mut out = Vec::new();
            for seed in seeds {
                let c = Curve3::Line(*l);
                let (u, v) = s.closest_point(l.at(seed));
                if let Some(h) = newton_curve_surface(&c, s, seed, Vec2::new(u, v), tol, &ud, &vd) {
                    out.push(h.t);
                }
            }
            out
        }
    }
}

/// Newton iteration on `(t, u, v)` for `C(t) = S(u, v)`.
fn newton_curve_surface(
    c: &Curve3,
    s: &Surface,
    mut t: f64,
    mut uv: Vec2,
    tol: &Tolerance,
    ud: &Interval,
    vd: &Interval,
) -> Option<CurveSurfIsect> {
    for _ in 0..40 {
        let p = c.eval(t);
        let d = s.derivs(uv.x, uv.y);
        let f = p - d.p;
        if f.length() <= tol.linear * 0.01 {
            break;
        }
        let ct = c.deriv(t);
        let j = DMat3::from_cols(ct, -d.du, -d.dv);
        if j.determinant().abs() < 1e-300 {
            return None;
        }
        let delta = j.inverse() * (-f);
        t += delta.x;
        uv.x += delta.y;
        uv.y += delta.z;
        if ud.t0.is_finite() {
            uv.x = uv.x.max(ud.t0 - 1e-9);
        }
        if ud.t1.is_finite() && s.period_u().is_none() {
            uv.x = uv.x.min(ud.t1 + 1e-9);
        }
        if vd.t0.is_finite() {
            uv.y = uv.y.max(vd.t0 - 1e-9);
        }
        if vd.t1.is_finite() && s.period_v().is_none() {
            uv.y = uv.y.min(vd.t1 + 1e-9);
        }
        if !t.is_finite() || !uv.x.is_finite() || !uv.y.is_finite() {
            return None;
        }
    }
    let p = c.eval(t);
    let q = s.eval(uv.x, uv.y);
    if p.distance(q) > tol.linear {
        return None;
    }
    Some(CurveSurfIsect {
        t,
        uv,
        p: (p + q) * 0.5,
    })
}

/// Intersections of a curve over `interval` with a surface. Exact for
/// lines against analytic surfaces; other combinations are seeded by
/// sampling the signed distance along the curve and refined by Newton
/// iteration. Tangential touches are reported when within tolerance.
pub fn curve_surface(
    c: &Curve3,
    interval: Interval,
    s: &Surface,
    tol: &Tolerance,
) -> Vec<CurveSurfIsect> {
    let mut out: Vec<CurveSurfIsect> = Vec::new();
    let mut push = |h: CurveSurfIsect| {
        if !out.iter().any(|o| o.p.distance(h.p) <= tol.linear) {
            out.push(h);
        }
    };
    if let Curve3::Line(l) = c
        && !matches!(s, Surface::BSpline(_))
    {
        for t in line_surface(l, s, tol) {
            if interval.contains(t, tol.linear) {
                let p = l.at(t);
                let (u, v) = s.closest_point(p);
                push(CurveSurfIsect {
                    t: interval.clamp(t),
                    uv: Vec2::new(u, v),
                    p,
                });
            }
        }
        return out;
    }
    // Planar circle/ellipse against a plane: exact via the plane/plane line.
    if let (Some(cp), Surface::Plane(ps)) = (c.plane(), s) {
        let plane = ps.frame.plane();
        if let Some((lp, ld)) = cp.intersect_plane(&plane, tol) {
            // Intersect the curve with the line in its own plane.
            let line = Line3 {
                origin: lp,
                dir: ld,
            };
            for t in circle_like_line(c, &line, tol) {
                if let Some(t) = param_in3(c, interval, t) {
                    let p = c.eval(t);
                    let (u, v) = s.closest_point(p);
                    push(CurveSurfIsect {
                        t,
                        uv: Vec2::new(u, v),
                        p,
                    });
                }
            }
        }
        return out;
    }
    // Generic: sample the signed distance / closest-point distance.
    let tt = TessTol {
        chord: tol.linear.max(1e-4) * 50.0,
        angle: 0.15,
        max_len: 0.0,
    };
    let params = c.tessellate(interval, &tt);
    let (ud, vd) = s.domain();
    let mut prev: Option<(f64, f64, Vec2)> = None;
    let mut seeds: Vec<(f64, Vec2)> = Vec::new();
    let mut hint = Vec2::ZERO;
    for (i, &t) in params.iter().enumerate() {
        let p = c.eval(t);
        let uv = if i == 0 {
            let (u, v) = s.closest_point(p);
            Vec2::new(u, v)
        } else {
            s.closest_point_near(p, hint)
        };
        hint = uv;
        let sd = match s.implicit(p) {
            Some(d) => d,
            None => (p - s.eval(uv.x, uv.y)).dot(s.normal(uv.x, uv.y)),
        };
        if let Some((pt, psd, puv)) = prev {
            if psd.signum() != sd.signum() || sd == 0.0 {
                let f = if (psd - sd).abs() > 0.0 {
                    psd / (psd - sd)
                } else {
                    0.5
                };
                seeds.push((pt + (t - pt) * f, puv.lerp(uv, f)));
            } else if psd.abs() <= tol.linear * 10.0 && sd.abs() <= tol.linear * 10.0 {
                // Possibly tangent: seed from the nearer sample.
                seeds.push((t, uv));
            }
        } else if sd.abs() <= tol.linear {
            seeds.push((t, uv));
        }
        prev = Some((t, sd, uv));
    }
    if let Some((t, sd, uv)) = prev
        && sd.abs() <= tol.linear
    {
        seeds.push((t, uv));
    }
    for (t0, uv0) in seeds {
        if let Some(h) = newton_curve_surface(c, s, t0, uv0, tol, &ud, &vd)
            && let Some(t) = param_in3(c, interval, h.t)
        {
            push(CurveSurfIsect { t, ..h });
        }
    }
    out
}

/// Intersections of a planar circle/ellipse with a line in its plane,
/// returned as curve parameters.
fn circle_like_line(c: &Curve3, line: &Line3, tol: &Tolerance) -> Vec<f64> {
    match c {
        Curve3::Circle(ci) => {
            let o = ci.frame.world_to_uv(line.origin);
            let d = ci.frame.vec_to_uv(line.dir);
            let dl = d.length();
            if dl < 1e-12 {
                return vec![];
            }
            let d = d / dl;
            let l2 = crate::curve2::Line2 { origin: o, dir: d };
            let c2 = crate::curve2::Circle2 {
                center: Vec2::ZERO,
                radius: ci.radius,
                cw: false,
            };
            crate::intersect2::line_circle(&l2, &c2, tol)
                .into_iter()
                .map(|h| h.tb)
                .collect()
        }
        Curve3::Ellipse(e) => {
            // Scale to a unit circle: x/a, y/b
            let o = e.frame.world_to_uv(line.origin);
            let d = e.frame.vec_to_uv(line.dir);
            let o2 = Vec2::new(o.x / e.a, o.y / e.b);
            let d2 = Vec2::new(d.x / e.a, d.y / e.b);
            let dl = d2.length();
            if dl < 1e-12 {
                return vec![];
            }
            let l2 = crate::curve2::Line2 {
                origin: o2,
                dir: d2 / dl,
            };
            let c2 = crate::curve2::Circle2 {
                center: Vec2::ZERO,
                radius: 1.0,
                cw: false,
            };
            crate::intersect2::line_circle(&l2, &c2, tol)
                .into_iter()
                .map(|h| h.tb)
                .collect()
        }
        _ => vec![],
    }
}

/// Normalises a curve parameter into `interval` (periodic branches
/// considered) or returns `None`.
pub fn param_in3(c: &Curve3, iv: Interval, t: f64) -> Option<f64> {
    let eps = 1e-9 * iv.length().abs().max(1.0);
    if let Some(period) = c.period() {
        let t = iv.t0 + (t - iv.t0).rem_euclid(period);
        if t <= iv.t1 + eps {
            return Some(t.min(iv.t1));
        }
        if (t - period - iv.t0).abs() <= eps {
            return Some(iv.t0);
        }
        return None;
    }
    if iv.contains(t, eps) {
        Some(iv.clamp(t))
    } else {
        None
    }
}

/// Closest approach of two curves within tolerance, reported as
/// intersections `(ta, tb, point)`. Segment pairs are found with a uniform
/// grid and refined by Newton iteration on the squared distance.
pub fn curve_curve(
    a: &Curve3,
    ia: Interval,
    b: &Curve3,
    ib: Interval,
    tol: &Tolerance,
) -> Vec<(f64, f64, Point3)> {
    let tt = TessTol {
        chord: tol.linear.max(1e-4) * 20.0,
        angle: 0.15,
        max_len: 0.0,
    };
    let pa = a.tessellate_coarse(ia, &tt);
    let pb = b.tessellate_coarse(ib, &tt);
    let qa: Vec<Point3> = pa.iter().map(|&t| a.eval(t)).collect();
    let qb: Vec<Point3> = pb.iter().map(|&t| b.eval(t)).collect();
    let mut out: Vec<(f64, f64, Point3)> = Vec::new();
    let coarse = tt.chord * 2.0 + tol.linear;
    if qa.len() < 2 || qb.len() < 2 {
        return out;
    }
    // Grid over the segments of b.
    let mut cell = 0.0;
    for w in qb.windows(2) {
        cell += w[0].distance(w[1]);
    }
    let cell = (cell / (qb.len() - 1) as f64).max(coarse).max(1e-9);
    let mut grid: std::collections::HashMap<(i64, i64, i64), Vec<usize>> =
        std::collections::HashMap::new();
    let keys = |lo: Point3, hi: Point3| {
        let l = ((lo - Vec3::splat(coarse)) / cell).floor();
        let h = ((hi + Vec3::splat(coarse)) / cell).floor();
        let (x0, y0, z0) = (l.x as i64, l.y as i64, l.z as i64);
        let (x1, y1, z1) = (h.x as i64, h.y as i64, h.z as i64);
        (x0..=x1).flat_map(move |x| (y0..=y1).flat_map(move |y| (z0..=z1).map(move |z| (x, y, z))))
    };
    for j in 0..qb.len() - 1 {
        let lo = qb[j].min(qb[j + 1]);
        let hi = qb[j].max(qb[j + 1]);
        for k in keys(lo, hi) {
            grid.entry(k).or_default().push(j);
        }
    }
    let mut seen: Vec<u32> = vec![0; qb.len()];
    let mut stamp = 0u32;
    for i in 0..qa.len() - 1 {
        stamp += 1;
        let lo = qa[i].min(qa[i + 1]);
        let hi = qa[i].max(qa[i + 1]);
        for k in keys(lo, hi) {
            let Some(list) = grid.get(&k) else { continue };
            for &j in list {
                if seen[j] == stamp {
                    continue;
                }
                seen[j] = stamp;
                let (s, u, d) = segment_segment_closest(qa[i], qa[i + 1], qb[j], qb[j + 1]);
                if d > coarse {
                    continue;
                }
                let mut ta = pa[i] + (pa[i + 1] - pa[i]) * s;
                let mut tb = pb[j] + (pb[j + 1] - pb[j]) * u;
                for _ in 0..20 {
                    let p = a.eval(ta);
                    let q = b.eval(tb);
                    let r = p - q;
                    let da = a.deriv(ta);
                    let db = b.deriv(tb);
                    let daa = a.deriv2(ta);
                    let dbb = b.deriv2(tb);
                    let g = Vec2::new(da.dot(r), -db.dot(r));
                    let h11 = da.length_squared() + daa.dot(r);
                    let h12 = -da.dot(db);
                    let h22 = db.length_squared() - dbb.dot(r);
                    let det = h11 * h22 - h12 * h12;
                    if det.abs() < 1e-300 {
                        break;
                    }
                    let dta = (h22 * g.x - h12 * g.y) / det;
                    let dtb = (-h12 * g.x + h11 * g.y) / det;
                    ta -= dta;
                    tb -= dtb;
                    if dta.abs() + dtb.abs() < 1e-14 {
                        break;
                    }
                }
                if let (Some(ta), Some(tb)) = (param_in3(a, ia, ta), param_in3(b, ib, tb)) {
                    let p = a.eval(ta);
                    let q = b.eval(tb);
                    if p.distance(q) <= tol.linear {
                        let m = (p + q) * 0.5;
                        if !out.iter().any(|o| o.2.distance(m) <= tol.linear) {
                            out.push((ta, tb, m));
                        }
                    }
                }
            }
        }
    }
    out
}

/// Closest points between two segments: `(s, u, distance)`.
pub fn segment_segment_closest(p0: Point3, p1: Point3, q0: Point3, q1: Point3) -> (f64, f64, f64) {
    let d1 = p1 - p0;
    let d2 = q1 - q0;
    let r = p0 - q0;
    let a = d1.length_squared();
    let e = d2.length_squared();
    let f = d2.dot(r);
    let (mut s, mut t);
    if a <= 1e-300 && e <= 1e-300 {
        return (0.0, 0.0, p0.distance(q0));
    }
    if a <= 1e-300 {
        s = 0.0;
        t = (f / e).clamp(0.0, 1.0);
    } else {
        let c = d1.dot(r);
        if e <= 1e-300 {
            t = 0.0;
            s = (-c / a).clamp(0.0, 1.0);
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            s = if denom != 0.0 {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
        }
    }
    let d = (p0 + d1 * s).distance(q0 + d2 * t);
    (s, t, d)
}

/// Is `p` on the plane-bounded side? Helper for ray-style queries: the
/// first positive parameter where a ray hits the surface.
pub fn ray_surface_first(origin: Point3, dir: Vec3, s: &Surface, tol: &Tolerance) -> Option<f64> {
    let l = Line3 {
        origin,
        dir: dir.normalize(),
    };
    line_surface(&l, s, tol)
        .into_iter()
        .filter(|t| *t >= -tol.linear)
        .fold(None, |acc, t| match acc {
            None => Some(t),
            Some(a) => Some(a.min(t)),
        })
}

/// Convenience: intersection parameter of a line with a plane.
pub fn line_plane(l: &Line3, p: &Plane, tol: &Tolerance) -> Option<f64> {
    p.intersect_line(l.origin, l.dir, tol)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_math::Frame;
    use std::f64::consts::PI;

    #[test]
    fn line_against_primitives() {
        let tol = Tolerance::default();
        let f = Frame::IDENTITY;
        let l = Line3 {
            origin: Vec3::new(-5.0, 0.0, 0.5),
            dir: Vec3::X,
        };
        let cyl = Surface::cylinder(f, 2.0);
        let ts = line_surface(&l, &cyl, &tol);
        assert_eq!(ts.len(), 2);
        assert!((ts[0] - 3.0).abs() < 1e-12 && (ts[1] - 7.0).abs() < 1e-12);
        let sph = Surface::sphere(f, 2.0);
        let ts = line_surface(&l, &sph, &tol);
        assert_eq!(ts.len(), 2);
        for t in ts {
            assert!(sph.distance(l.at(t)) < 1e-9);
        }
        let tor = Surface::torus(f, 3.0, 1.0);
        let l2 = Line3 {
            origin: Vec3::new(-6.0, 0.0, 0.0),
            dir: Vec3::X,
        };
        let ts = line_surface(&l2, &tor, &tol);
        assert_eq!(ts.len(), 4, "{ts:?}");
        for t in ts.iter() {
            assert!(tor.distance(l2.at(*t)) < 1e-7);
        }
        let cone = Surface::cone(f, 1.0, 0.5);
        let l3 = Line3 {
            origin: Vec3::new(-10.0, 0.0, 1.0),
            dir: Vec3::X,
        };
        let ts = line_surface(&l3, &cone, &tol);
        assert_eq!(ts.len(), 2);
        for t in ts {
            assert!(cone.distance(l3.at(t)) < 1e-9);
        }
        // Line missing the cylinder
        assert!(
            line_surface(
                &Line3 {
                    origin: Vec3::new(0.0, 5.0, 0.0),
                    dir: Vec3::X
                },
                &cyl,
                &tol
            )
            .is_empty()
        );
    }

    #[test]
    fn circle_against_plane_and_generic() {
        let tol = Tolerance::default();
        let c = Curve3::circle(Vec3::ZERO, Vec3::Z, 2.0);
        let plane = Surface::plane(Frame::from_normal(Vec3::new(1.0, 0.0, 0.0), Vec3::X));
        let hits = curve_surface(&c, Interval::new(0.0, 2.0 * PI), &plane, &tol);
        assert_eq!(hits.len(), 2);
        for h in &hits {
            assert!((h.p.x - 1.0).abs() < 1e-9 && (h.p.length() - 2.0).abs() < 1e-9);
            assert!(c.eval(h.t).distance(h.p) < 1e-9);
        }
        // Restrict to the upper half: one hit
        let hits = curve_surface(&c, Interval::new(0.0, PI), &plane, &tol);
        assert_eq!(hits.len(), 1);
        // Generic path: circle vs cylinder (circle in XZ plane crossing the cylinder wall)
        let c2 = Curve3::circle(Vec3::new(0.0, 0.0, 0.0), Vec3::Y, 3.0);
        let cyl = Surface::cylinder(Frame::IDENTITY, 2.0);
        let hits = curve_surface(&c2, Interval::new(0.0, 2.0 * PI), &cyl, &tol);
        assert_eq!(hits.len(), 4, "{hits:?}");
        for h in &hits {
            assert!(cyl.distance(h.p) < 1e-9);
            assert!(c2.eval(h.t).distance(h.p) < 1e-9);
            assert!(cyl.eval(h.uv.x, h.uv.y).distance(h.p) < 1e-9);
        }
    }

    #[test]
    fn curve_curve_closest() {
        let tol = Tolerance::default();
        let a = Curve3::circle(Vec3::ZERO, Vec3::Z, 1.0);
        let b = Curve3::line(Vec3::new(-3.0, 0.0, 0.0), Vec3::X);
        let hits = curve_curve(
            &a,
            Interval::new(0.0, 2.0 * PI),
            &b,
            Interval::new(0.0, 6.0),
            &tol,
        );
        assert_eq!(hits.len(), 2, "{hits:?}");
        for (ta, tb, p) in hits {
            assert!(a.eval(ta).distance(p) < 1e-9 && b.eval(tb).distance(p) < 1e-9);
        }
    }
}

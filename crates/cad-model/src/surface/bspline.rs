//! Offsets of B-spline surfaces that are revolutions or linear extrusions
//! of a profile curve (what Revolve and Extrude make of a sketch spline).
//! Their offset is the same kind of surface: the revolution, or the
//! extrusion, of the profile's offset in the profile's own plane, a curve
//! fitted to a fraction of the modelling tolerance. The offset keeps the
//! exact circles (or straight rulings) of the original and its
//! parameterisation, and runs on past the old domain at the profile's ends
//! so that a neighbour moved outwards (the open face of a shell) still
//! meets it. A profile end on the axis of a revolution (a pole) is moved
//! to where the offset profile meets the axis, so the offset still comes
//! to a point there.

use crate::revolve::revolve_nurbs;
use cad_geom::{Nurbs, NurbsSurface};
use cad_math::{DVec4, Interval, Point3, Tolerance, Vec3};

/// A B-spline surface of revolution in the form [`revolve_nurbs`] makes.
struct Revolution {
    /// The profile: the `u = 0` column.
    generatrix: Nurbs,
    /// A point on the axis.
    origin: Point3,
    /// The axis, turning `u` the positive way.
    axis: Vec3,
    /// The sweep angle.
    theta: f64,
}

/// `s` as a revolution, when it is exactly what [`revolve_nurbs`] makes
/// of its first column about some axis.
fn revolution_of(s: &NurbsSurface) -> Option<Revolution> {
    if s.degree_u != 2 || s.nu < 3 || s.nu.is_multiple_of(2) {
        return None;
    }
    let arcs = (s.nu - 1) / 2;
    if arcs > 4 {
        return None;
    }
    let nv = s.nv;
    let generatrix = Nurbs {
        degree: s.degree_v,
        knots: s.knots_v.clone(),
        ctrl: (0..nv).map(|j| s.ctrl[j]).collect(),
    };
    // The row farthest from the axis fixes the axis: the first arc of a
    // rational quadratic circle, ends A and B, the tangents meeting at M.
    let j = (0..nv).max_by(|&a, &b| {
        let span = |j: usize| s.point(0, j).distance(s.point(2, j));
        span(a).total_cmp(&span(b))
    })?;
    let (a, m, b) = (s.point(0, j), s.point(1, j), s.point(2, j));
    let wm = s.ctrl[nv + j].w / s.ctrl[j].w;
    if !(wm > 0.0 && wm < 1.0) {
        return None;
    }
    let half = wm.acos();
    let theta = 2.0 * half * arcs as f64;
    let r = a.distance(b) / (2.0 * half.sin());
    let mid = (a + b) * 0.5;
    let towards = (mid - m).try_normalize()?;
    let origin = m + towards * (r / half.cos());
    let axis = (a - origin).cross(b - origin).try_normalize()?;
    let rebuilt = revolve_nurbs(&generatrix, origin, axis, theta);
    let scale = 1.0
        + s.ctrl
            .iter()
            .map(|c| (c.truncate() / c.w).abs().max_element())
            .fold(0.0, f64::max);
    let same = rebuilt.knots_u.len() == s.knots_u.len()
        && rebuilt
            .knots_u
            .iter()
            .zip(&s.knots_u)
            .all(|(p, q)| (p - q).abs() <= 1e-12)
        && rebuilt.ctrl.len() == s.ctrl.len()
        && rebuilt.ctrl.iter().zip(&s.ctrl).all(|(p, q)| {
            (p.w - q.w).abs() <= 1e-9 * q.w.abs()
                && (p.truncate() / p.w).distance(q.truncate() / q.w) <= 1e-9 * scale
        });
    same.then_some(Revolution {
        generatrix,
        origin,
        axis,
        theta,
    })
}

/// The vector from the first row to the second of a linear extrusion (a
/// B-spline of degree one in `v` whose two rows are translates).
fn extrusion_of(s: &NurbsSurface) -> Option<Vec3> {
    if s.degree_v != 1 || s.nv != 2 || s.knots_v.len() != 4 {
        return None;
    }
    let pt = |c: DVec4| c.truncate() / c.w;
    let d = pt(s.ctrl[1]) - pt(s.ctrl[0]);
    let scale = 1.0
        + s.ctrl
            .iter()
            .map(|c| pt(*c).abs().max_element())
            .fold(0.0, f64::max);
    let same = (0..s.nu).all(|i| {
        let (c0, c1) = (s.ctrl[2 * i], s.ctrl[2 * i + 1]);
        (c0.w - c1.w).abs() <= 1e-12 * c0.w.abs() && (pt(c1) - pt(c0)).distance(d) <= 1e-9 * scale
    });
    (same && d.length() > 1e-12).then_some(d)
}

/// The profile moved `d` along `normal(t)`, fitted to within the linear
/// tolerance in the profile's parameterisation. Each knot span of the
/// profile is fitted on its own (the offset is smooth inside a span, but
/// its second derivative jumps at the knots, which one cubic through all
/// of it could only follow with thousands of points) and the pieces are
/// joined. `None` when a span does not fit.
///
/// A closed profile may meet itself at a slight crease (a closed spline's
/// ends agree in direction only to the sketch's tolerance); its two ends
/// would then offset apart and the offset surface open along its seam.
/// The normal is turned to the mean of the two end normals there, the
/// turn spread linearly over the profile, so the offset closes as well.
fn offset_profile(
    c: &Nurbs,
    d: f64,
    normal: impl Fn(f64) -> Vec3,
    tol: &Tolerance,
) -> Option<Nurbs> {
    let dom = c.domain();
    let closed = c.eval(dom.t0).distance(c.eval(dom.t1)) <= tol.linear * 10.0;
    let (n0, n1) = (normal(dom.t0), normal(dom.t1));
    let mean = (n0 + n1).normalize_or_zero();
    let normal = |t: f64| {
        let n = normal(t);
        if !closed || mean == Vec3::ZERO {
            return n;
        }
        let s = (t - dom.t0) / dom.length();
        (n + (mean - n0) * (1.0 - s) + (mean - n1) * s).normalize_or_zero()
    };
    let f = |t: f64| c.eval(t) + normal(t) * d;
    let mut knots: Vec<f64> = c.knots[c.degree..c.knots.len() - c.degree].to_vec();
    knots.dedup_by(|a, b| (*a - *b).abs() <= 1e-12);
    let mut out: Option<Nurbs> = None;
    for w in knots.windows(2) {
        let span = Interval::new(w[0], w[1]);
        let mut n = 8;
        let piece = loop {
            let ts: Vec<f64> = (0..=n).map(|k| span.lerp(k as f64 / n as f64)).collect();
            let pts: Vec<Point3> = ts.iter().map(|&t| f(t)).collect();
            let fit = Nurbs::interpolate_with_params(&pts, &ts, 3).ok()?;
            let worst = (0..n)
                .map(|k| {
                    let t = span.lerp((k as f64 + 0.5) / n as f64);
                    fit.eval(t).distance(f(t))
                })
                .fold(0.0, f64::max);
            if worst <= tol.linear {
                break fit;
            }
            if n >= 512 {
                return None;
            }
            n *= 2;
        };
        out = Some(match out {
            None => piece,
            Some(prev) => prev.joined(&piece).ok()?,
        });
    }
    out
}

/// `c` continued past its start by `before` and past its end by `after`
/// (lengths), along its end polynomials, by at most half its parameter
/// range at each end (a polynomial run on much further strays).
fn extend_ends(c: &Nurbs, before: f64, after: f64) -> Nurbs {
    let dom = c.domain();
    let mut out = c.clone();
    let step = |t: f64, len: f64| (len / c.deriv(t).length().max(1e-12)).min(dom.length() * 0.5);
    if after > 0.0
        && let Ok(e) = out.extended(dom.t1 + step(dom.t1, after))
    {
        out = e;
    }
    if before > 0.0
        && let Ok(e) = out.extended(dom.t0 - step(dom.t0, before))
    {
        out = e;
    }
    out
}

/// The offset of a revolution: the revolution of the offset profile. An
/// end of the profile on the axis (a pole) moves to where the offset
/// profile meets the axis; the other ends run on by `margin`.
fn offset_revolution(
    rev: &Revolution,
    d: f64,
    margin: f64,
    tol: &Tolerance,
) -> Option<NurbsSurface> {
    let g = &rev.generatrix;
    let (o, axis) = (rev.origin, rev.axis);
    let off_axis = |p: Point3| (p - o).reject_from_normalized(axis);
    // The profile's half plane: its radial direction and the sweep
    // direction at u = 0, along which S_u points.
    let radial = g
        .ctrl
        .iter()
        .map(|c| off_axis(c.truncate() / c.w))
        .max_by(|a, b| a.length().total_cmp(&b.length()))?
        .try_normalize()?;
    let sweep = axis.cross(radial);
    // The surface normal S_u × S_v at u = 0 is sweep × C'.
    let q = offset_profile(g, d, |t| sweep.cross(g.deriv(t)).normalize_or_zero(), tol)?;
    let dom = q.domain();
    let on_axis = |t: f64| off_axis(g.eval(t)).length() <= tol.linear * 10.0;
    let r = |c: &Nurbs, t: f64| (c.eval_extrapolated(t) - o).dot(radial);
    let mut q = q;
    let mut extend = [margin, margin];
    for (k, end) in [dom.t0, dom.t1].into_iter().enumerate() {
        if !on_axis(end) {
            continue;
        }
        extend[k] = 0.0;
        let r_end = r(&q, end);
        if r_end.abs() <= tol.linear {
            continue;
        }
        // Inwards from the end when the offset crossed the axis, outwards
        // past it when it stops short: the parameter where r = 0.
        let inward = if k == 0 { 1.0 } else { -1.0 };
        let dir = if r_end < 0.0 { inward } else { -inward };
        let span = dom.length();
        let mut found = None;
        let mut prev = end;
        for i in 1..=400 {
            let t = end + dir * span * 0.25 * i as f64 / 400.0;
            if r(&q, t).signum() != r_end.signum() {
                found = Some((prev, t));
                break;
            }
            prev = t;
        }
        let (mut lo, mut hi) = found?;
        for _ in 0..200 {
            let mid = 0.5 * (lo + hi);
            if r(&q, mid).signum() == r_end.signum() {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        q = q.extended(0.5 * (lo + hi)).ok()?;
    }
    let q = extend_ends(&q, extend[0], extend[1]);
    Some(revolve_nurbs(&q, o, axis, rev.theta))
}

/// The offset of a linear extrusion: the offset base curve extruded the
/// same way, running on by `margin` along the extrusion and, unless the
/// base is closed, past its ends.
fn offset_extrusion(
    s: &NurbsSurface,
    dir: Vec3,
    d: f64,
    margin: f64,
    tol: &Tolerance,
) -> Option<NurbsSurface> {
    let base = Nurbs {
        degree: s.degree_u,
        knots: s.knots_u.clone(),
        ctrl: (0..s.nu).map(|i| s.ctrl[2 * i]).collect(),
    };
    // S_u × S_v = C' × D: the normal along the base.
    let q = offset_profile(
        &base,
        d,
        |t| base.deriv(t).cross(dir).normalize_or_zero(),
        tol,
    )?;
    let dom = base.domain();
    let closed = base.eval(dom.t0).distance(base.eval(dom.t1)) <= tol.linear;
    let q = if closed {
        q
    } else {
        extend_ends(&q, margin, margin)
    };
    // v runs on by `margin` at both ends; the rows keep the old
    // parameterisation, S(u, v) = C(u) + (v - a) / (b - a) · D.
    let (a, b) = (s.knots_v[0], s.knots_v[3]);
    let len = dir.length();
    let e = margin * (b - a) / len;
    let (s0, s1) = (-e / (b - a), (b - a + e) / (b - a));
    let mut ctrl = Vec::with_capacity(q.ctrl.len() * 2);
    for c in &q.ctrl {
        let p = c.truncate() / c.w;
        for s in [s0, s1] {
            let r = p + dir * s;
            ctrl.push(DVec4::new(r.x * c.w, r.y * c.w, r.z * c.w, c.w));
        }
    }
    Some(NurbsSurface {
        degree_u: q.degree,
        degree_v: 1,
        knots_u: q.knots.clone(),
        knots_v: vec![a - e, a - e, b + e, b + e],
        nu: q.ctrl.len(),
        nv: 2,
        ctrl,
    })
}

/// `s` moved `d` along its own normal when it is a revolution or a linear
/// extrusion, running on past its domain by `margin` (see the module
/// documentation); `None` for any other B-spline.
pub(crate) fn offset_structured(
    s: &NurbsSurface,
    d: f64,
    margin: f64,
    tol: &Tolerance,
) -> Option<NurbsSurface> {
    if let Some(rev) = revolution_of(s) {
        return offset_revolution(&rev, d, margin, tol);
    }
    let dir = extrusion_of(s)?;
    offset_extrusion(s, dir, d, margin, tol)
}

/// `s` with its domain run on by `du` (before, after) in `u` and `dv` in
/// `v`, in parameter units, continuing the end polynomials: the same
/// surface over the old domain.
pub(crate) fn extended_surface(s: &NurbsSurface, du: (f64, f64), dv: (f64, f64)) -> NurbsSurface {
    let (iu, iv) = s.domain();
    let run = |c: Nurbs, dom: Interval, by: (f64, f64)| -> Nurbs {
        let mut c = c;
        if by.1 > 0.0
            && let Ok(e) = c.extended(dom.t1 + by.1)
        {
            c = e;
        }
        if by.0 > 0.0
            && let Ok(e) = c.extended(dom.t0 - by.0)
        {
            c = e;
        }
        c
    };
    // Along v for every u column, then along u for every v row: both are
    // linear in the control points, so the tensor product is kept.
    let cols: Vec<Nurbs> = (0..s.nu)
        .map(|i| {
            let c = Nurbs {
                degree: s.degree_v,
                knots: s.knots_v.clone(),
                ctrl: s.ctrl[i * s.nv..(i + 1) * s.nv].to_vec(),
            };
            run(c, iv, dv)
        })
        .collect();
    let nv = cols[0].ctrl.len();
    let knots_v = cols[0].knots.clone();
    let rows: Vec<Nurbs> = (0..nv)
        .map(|j| {
            let c = Nurbs {
                degree: s.degree_u,
                knots: s.knots_u.clone(),
                ctrl: cols.iter().map(|c| c.ctrl[j]).collect(),
            };
            run(c, iu, du)
        })
        .collect();
    let nu = rows[0].ctrl.len();
    let mut ctrl = vec![DVec4::ZERO; nu * nv];
    for (j, r) in rows.iter().enumerate() {
        for i in 0..nu {
            ctrl[i * nv + j] = r.ctrl[i];
        }
    }
    NurbsSurface {
        degree_u: s.degree_u,
        degree_v: s.degree_v,
        knots_u: rows[0].knots.clone(),
        knots_v,
        nu,
        nv,
        ctrl,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spline() -> Nurbs {
        Nurbs::interpolate(
            &[
                Point3::new(-75.0, 33.0, 0.0),
                Point3::new(-55.0, 36.5, 0.0),
                Point3::new(0.0, 38.0, 0.0),
                Point3::new(60.0, 37.5, 0.0),
                Point3::new(95.0, 35.0, 0.0),
            ],
            3,
        )
        .unwrap()
    }

    #[test]
    fn a_revolved_spline_offsets_into_a_revolution_with_the_same_parameters() {
        let g = spline();
        let s = revolve_nurbs(&g, Point3::ZERO, Vec3::X, std::f64::consts::TAU);
        let rev = revolution_of(&s).expect("a revolution");
        assert!(rev.axis.cross(Vec3::X).length() < 1e-12);
        let tol = Tolerance::default();
        let off = offset_structured(&s, -2.2, 8.0, &tol).unwrap();
        // Every point of the old domain moved 2.2 along the normal.
        let (du, dv) = s.domain();
        for i in 0..=16 {
            for j in 0..=16 {
                let (u, v) = (du.lerp(i as f64 / 16.0), dv.lerp(j as f64 / 16.0));
                let want = s.eval(u, v) - s.normal(u, v) * 2.2;
                assert!(off.eval(u, v).distance(want) < 1e-6, "at ({u}, {v})");
            }
        }
        // It runs on past both ends of the profile.
        let (_, ov) = off.domain();
        assert!(ov.t0 < dv.t0 && ov.t1 > dv.t1);
    }

    #[test]
    fn an_extruded_spline_offsets_into_an_extrusion_running_on_past_its_ends() {
        let g = spline();
        let s = crate::builder::ruled_extrusion(&g, Vec3::Z, 30.0);
        assert!(revolution_of(&s).is_none());
        let d = extrusion_of(&s).expect("an extrusion");
        assert!(d.distance(Vec3::Z * 30.0) < 1e-12);
        let tol = Tolerance::default();
        let off = offset_structured(&s, 2.2, 8.0, &tol).unwrap();
        let (du, dv) = s.domain();
        for i in 0..=16 {
            for j in 0..=4 {
                let (u, v) = (du.lerp(i as f64 / 16.0), dv.lerp(j as f64 / 4.0));
                let want = s.eval(u, v) + s.normal(u, v) * 2.2;
                assert!(off.eval(u, v).distance(want) < 1e-6, "at ({u}, {v})");
            }
        }
        let (ou, ov) = off.domain();
        assert!(ou.t0 < du.t0 && ou.t1 > du.t1 && ov.t0 < dv.t0 && ov.t1 > dv.t1);
        // 8 mm on past the top along the extrusion.
        let top = off.eval(du.mid(), ov.t1);
        assert!((top.z - 38.0).abs() < 1e-9, "{top}");
    }

    #[test]
    fn an_extended_surface_is_the_same_over_the_old_domain() {
        let s = NurbsSurface::bilinear(
            Point3::ZERO,
            Point3::new(10.0, 0.0, 1.0),
            Point3::new(0.0, 10.0, 2.0),
            Point3::new(10.0, 10.0, -1.0),
        );
        let e = extended_surface(&s, (0.2, 0.1), (0.0, 0.3));
        let (du, dv) = e.domain();
        assert!((du.t0 + 0.2).abs() < 1e-12 && (du.t1 - 1.1).abs() < 1e-12);
        assert!((dv.t0 - 0.0).abs() < 1e-12 && (dv.t1 - 1.3).abs() < 1e-12);
        for (u, v) in [(0.0, 0.0), (0.5, 0.25), (1.0, 1.0), (0.3, 0.9)] {
            assert!(e.eval(u, v).distance(s.eval(u, v)) < 1e-9);
        }
    }
}

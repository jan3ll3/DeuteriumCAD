//! Intersections between planar curves.

use crate::curve2::{Circle2, Curve2, Line2};
use cad_math::poly::solve_quadratic;
use cad_math::{Interval, Point2, Tolerance, wrap_tau};

/// An intersection point with its parameter on each curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Isect2 {
    /// Intersection point.
    pub p: Point2,
    /// Parameter on the first curve.
    pub ta: f64,
    /// Parameter on the second curve.
    pub tb: f64,
}

/// Result of a line/line intersection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineLine2 {
    /// Single crossing point.
    Point(Isect2),
    /// Parallel, distinct lines.
    Parallel,
    /// The same line.
    Coincident,
}

/// Intersection of two infinite lines.
pub fn line_line(a: &Line2, b: &Line2, tol: &Tolerance) -> LineLine2 {
    let denom = a.dir.perp_dot(b.dir);
    if denom.abs() <= tol.angular {
        return if a.signed_distance(b.origin).abs() <= tol.linear {
            LineLine2::Coincident
        } else {
            LineLine2::Parallel
        };
    }
    let d = b.origin - a.origin;
    let ta = d.perp_dot(b.dir) / denom;
    let tb = d.perp_dot(a.dir) / denom;
    LineLine2::Point(Isect2 {
        p: a.at(ta),
        ta,
        tb,
    })
}

/// Intersection of two segments `p0p1` and `q0q1`. Returns the fractions
/// along each segment and the point; touching endpoints count. Collinear
/// overlaps return the first overlap point.
pub fn segment_segment(
    p0: Point2,
    p1: Point2,
    q0: Point2,
    q1: Point2,
    tol: &Tolerance,
) -> Option<(f64, f64, Point2)> {
    let r = p1 - p0;
    let s = q1 - q0;
    let denom = r.perp_dot(s);
    let qp = q0 - p0;
    let eps = tol.linear;
    if denom.abs() <= 1e-14 * r.length() * s.length() {
        // Parallel
        if qp.perp_dot(r).abs() > eps * r.length().max(1e-300) {
            return None;
        }
        let rl2 = r.length_squared();
        if rl2 == 0.0 {
            return None;
        }
        let t0 = qp.dot(r) / rl2;
        let t1 = (q1 - p0).dot(r) / rl2;
        let (lo, hi) = (t0.min(t1), t0.max(t1));
        let a = lo.max(0.0);
        let b = hi.min(1.0);
        if a <= b + 1e-12 {
            let t = a.clamp(0.0, 1.0);
            let p = p0 + r * t;
            let sl2 = s.length_squared();
            let u = if sl2 == 0.0 {
                0.0
            } else {
                ((p - q0).dot(s) / sl2).clamp(0.0, 1.0)
            };
            return Some((t, u, p));
        }
        return None;
    }
    let t = qp.perp_dot(s) / denom;
    let u = qp.perp_dot(r) / denom;
    let et = eps / r.length().max(1e-300);
    let eu = eps / s.length().max(1e-300);
    if t >= -et && t <= 1.0 + et && u >= -eu && u <= 1.0 + eu {
        let t = t.clamp(0.0, 1.0);
        let u = u.clamp(0.0, 1.0);
        Some((t, u, p0 + r * t))
    } else {
        None
    }
}

/// Intersection of an infinite line with a circle (0, 1 or 2 points;
/// tangency yields one point).
pub fn line_circle(l: &Line2, c: &Circle2, tol: &Tolerance) -> Vec<Isect2> {
    let d = l.origin - c.center;
    // |d + t dir|² = r²
    let b = 2.0 * d.dot(l.dir);
    let cc = d.length_squared() - c.radius * c.radius;
    let disc = b * b - 4.0 * cc;
    let mut out = Vec::new();
    let near_tangent = disc.abs() <= 4.0 * tol.linear * c.radius.max(1.0);
    if disc < 0.0 && !near_tangent {
        return out;
    }
    if near_tangent {
        let t = -b / 2.0;
        let p = l.at(t);
        out.push(Isect2 {
            p,
            ta: t,
            tb: c.param(p),
        });
        return out;
    }
    for t in solve_quadratic(1.0, b, cc).iter() {
        let p = l.at(t);
        out.push(Isect2 {
            p,
            ta: t,
            tb: c.param(p),
        });
    }
    out
}

/// Result of a circle/circle intersection.
#[derive(Clone, Debug, PartialEq)]
pub enum CircleCircle2 {
    /// Crossing or touching points.
    Points(Vec<Isect2>),
    /// The same circle.
    Coincident,
    /// Disjoint or nested.
    None,
}

/// Intersection of two circles.
pub fn circle_circle(a: &Circle2, b: &Circle2, tol: &Tolerance) -> CircleCircle2 {
    let d = b.center - a.center;
    let dist = d.length();
    if dist <= tol.linear {
        return if (a.radius - b.radius).abs() <= tol.linear {
            CircleCircle2::Coincident
        } else {
            CircleCircle2::None
        };
    }
    let (ra, rb) = (a.radius, b.radius);
    if dist > ra + rb + tol.linear || dist < (ra - rb).abs() - tol.linear {
        return CircleCircle2::None;
    }
    let x = (dist * dist + ra * ra - rb * rb) / (2.0 * dist);
    let h2 = ra * ra - x * x;
    let dir = d / dist;
    let base = a.center + dir * x;
    let mut pts = Vec::new();
    if h2 <= tol.linear * tol.linear {
        pts.push(base);
    } else {
        let h = h2.sqrt();
        let n = dir.perp();
        pts.push(base + n * h);
        pts.push(base - n * h);
    }
    CircleCircle2::Points(
        pts.into_iter()
            .map(|p| Isect2 {
                p,
                ta: a.param(p),
                tb: b.param(p),
            })
            .collect(),
    )
}

/// Intersections between two curves over parameter intervals. Analytic
/// pairs are solved exactly; others are seeded from polylines and refined
/// with Newton iteration. Results are deduplicated.
pub fn curve_curve(
    a: &Curve2,
    ia: Interval,
    b: &Curve2,
    ib: Interval,
    tol: &Tolerance,
) -> Vec<Isect2> {
    let mut out: Vec<Isect2> = Vec::new();
    let mut push = |is: Isect2| {
        if !out.iter().any(|o| o.p.distance(is.p) <= tol.linear) {
            out.push(is);
        }
    };
    let in_a = |t: f64| param_in(a, ia, t);
    let in_b = |t: f64| param_in(b, ib, t);
    match (a, b) {
        (Curve2::Line(la), Curve2::Line(lb)) => {
            if let LineLine2::Point(is) = line_line(la, lb, tol)
                && let (Some(ta), Some(tb)) = (in_a(is.ta), in_b(is.tb))
            {
                push(Isect2 { p: is.p, ta, tb });
            }
        }
        (Curve2::Line(l), Curve2::Circle(c)) => {
            for is in line_circle(l, c, tol) {
                if let (Some(ta), Some(tb)) = (in_a(is.ta), in_b(is.tb)) {
                    push(Isect2 { p: is.p, ta, tb });
                }
            }
        }
        (Curve2::Circle(c), Curve2::Line(l)) => {
            for is in line_circle(l, c, tol) {
                if let (Some(ta), Some(tb)) = (in_a(is.tb), in_b(is.ta)) {
                    push(Isect2 { p: is.p, ta, tb });
                }
            }
        }
        (Curve2::Circle(ca), Curve2::Circle(cb)) => {
            if let CircleCircle2::Points(pts) = circle_circle(ca, cb, tol) {
                for is in pts {
                    if let (Some(ta), Some(tb)) = (in_a(is.ta), in_b(is.tb)) {
                        push(Isect2 { p: is.p, ta, tb });
                    }
                }
            }
        }
        _ => {
            for (ta, tb, p) in generic_contacts(a, b, ia, ib, tol) {
                push(Isect2 { p, ta, tb });
            }
        }
    }
    out
}

/// The crossings of a curve with itself over `iv` (a figure-8 drawn as one
/// spline crosses itself at its waist): each as the two parameters at the
/// crossing, `ta < tb`, in order of `ta`. Lines, circles, ellipses and
/// conics never cross themselves; a B-spline is seeded from its polyline
/// (pairs of segments that do not share an end) and each seed refined by
/// Newton, deduplicated by the point. A closed curve's ends meeting is not
/// a crossing.
pub fn self_intersections(c: &Curve2, iv: Interval, tol: &Tolerance) -> Vec<Isect2> {
    if !matches!(c, Curve2::BSpline(_)) {
        return Vec::new();
    }
    let tt = crate::tess::TessTol {
        chord: tol.linear.max(1e-4) * 10.0,
        angle: 0.2,
        max_len: 0.0,
    };
    let ps = c.tessellate(iv, &tt);
    let qs: Vec<Point2> = ps.iter().map(|&t| c.eval(t)).collect();
    let n = qs.len().saturating_sub(1);
    if n < 3 {
        return Vec::new();
    }
    let closed = qs[0].distance(qs[n]) <= tol.linear;
    let loose = Tolerance {
        linear: tt.chord,
        ..*tol
    };
    let mut out: Vec<Isect2> = Vec::new();
    for i in 0..n {
        for j in i + 2..n {
            if closed && i == 0 && j == n - 1 {
                continue;
            }
            let Some((s, u, _)) = segment_segment(qs[i], qs[i + 1], qs[j], qs[j + 1], &loose)
            else {
                continue;
            };
            let ta0 = ps[i] + (ps[i + 1] - ps[i]) * s;
            let tb0 = ps[j] + (ps[j + 1] - ps[j]) * u;
            let Some((ta, tb, p)) = refine(c, c, ta0, tb0, iv, iv, tol) else {
                continue;
            };
            // The same point reached by the two branches, not one point
            // found twice.
            let (ta, tb) = if ta <= tb { (ta, tb) } else { (tb, ta) };
            let apart = c.eval(ta).distance(c.eval((ta + tb) * 0.5)) > tol.linear;
            if !apart || out.iter().any(|o| o.p.distance(p) <= tol.linear) {
                continue;
            }
            out.push(Isect2 { p, ta, tb });
        }
    }
    out.sort_by(|a, b| a.ta.total_cmp(&b.ta));
    out
}

/// Contacts between two curves of any kind: crossings and tangent touches.
/// Polylines of both curves seed the search (also where they merely come
/// close, since the polylines of two tangent curves need not cross); each
/// seed is refined by Newton iteration, and crossings that are too shallow
/// to be well conditioned are polished as tangent contacts, so a tangent
/// contact comes out as one accurate point instead of a smear of nearby ones.
fn generic_contacts(
    a: &Curve2,
    b: &Curve2,
    ia: Interval,
    ib: Interval,
    tol: &Tolerance,
) -> Vec<(f64, f64, Point2)> {
    let tt = crate::tess::TessTol {
        chord: tol.linear.max(1e-4) * 10.0,
        angle: 0.2,
        max_len: 0.0,
    };
    let pa = a.tessellate(ia, &tt);
    let pb = b.tessellate(ib, &tt);
    let qa: Vec<Point2> = pa.iter().map(|&t| a.eval(t)).collect();
    let qb: Vec<Point2> = pb.iter().map(|&t| b.eval(t)).collect();
    let loose = Tolerance {
        linear: tt.chord,
        ..*tol
    };
    // Polylines of tangent curves can pass each other without crossing.
    let near = 3.0 * tt.chord;
    let mut out = Vec::new();
    for i in 0..qa.len().saturating_sub(1) {
        for j in 0..qb.len().saturating_sub(1) {
            let (s, u) = if let Some((s, u, _)) =
                segment_segment(qa[i], qa[i + 1], qb[j], qb[j + 1], &loose)
            {
                (s, u)
            } else if let Some(su) = segments_close(qa[i], qa[i + 1], qb[j], qb[j + 1], near) {
                su
            } else {
                continue;
            };
            let ta0 = pa[i] + (pa[i + 1] - pa[i]) * s;
            let tb0 = pb[j] + (pb[j + 1] - pb[j]) * u;
            if let Some(hit) = contact(a, b, ta0, tb0, ia, ib, tol) {
                out.push(hit);
            }
        }
    }
    out
}

/// Fractions along two segments that do not cross but come within `near` of
/// each other, at their closest approach.
fn segments_close(p0: Point2, p1: Point2, q0: Point2, q1: Point2, near: f64) -> Option<(f64, f64)> {
    // (fraction on the segment, distance) of the point of `a`..`b` closest to p.
    let closest = |p: Point2, a: Point2, b: Point2| {
        let d = b - a;
        let l2 = d.length_squared();
        let s = if l2 == 0.0 {
            0.0
        } else {
            ((p - a).dot(d) / l2).clamp(0.0, 1.0)
        };
        (s, (a + d * s).distance(p))
    };
    let (u0, d0) = closest(p0, q0, q1);
    let (u1, d1) = closest(p1, q0, q1);
    let (s0, d2) = closest(q0, p0, p1);
    let (s1, d3) = closest(q1, p0, p1);
    [(0.0, u0, d0), (1.0, u1, d1), (s0, 0.0, d2), (s1, 1.0, d3)]
        .into_iter()
        .min_by(|x, y| x.2.total_cmp(&y.2))
        .filter(|best| best.2 <= near)
        .map(|best| (best.0, best.1))
}

/// Refines a seed to a crossing, or to a tangent contact when the curves
/// meet at a shallow angle (or the seed does not converge as a crossing).
fn contact(
    a: &Curve2,
    b: &Curve2,
    ta0: f64,
    tb0: f64,
    ia: Interval,
    ib: Interval,
    tol: &Tolerance,
) -> Option<(f64, f64, Point2)> {
    if let Some((ta, tb, p)) = refine(a, b, ta0, tb0, ia, ib, tol) {
        let (da, db) = (a.deriv(ta), b.deriv(tb));
        let sin = da.perp_dot(db).abs() / (da.length() * db.length()).max(1e-300);
        if sin >= 0.05 {
            return Some((ta, tb, p));
        }
        return Some(refine_tangent(a, b, ta, tb, ia, ib, tol).unwrap_or((ta, tb, p)));
    }
    refine_tangent(a, b, ta0, tb0, ia, ib, tol)
}

/// Polishes a tangent contact: solves `A(ta) = B(tb)` together with the
/// tangency condition (the unit tangents are parallel) by Gauss-Newton.
/// The system is consistent at a contact and regular when the curvatures
/// differ, so the iteration converges quadratically to the touching point.
/// Returns `None` unless the curves really touch there (within the linear
/// tolerance, with parallel tangents).
fn refine_tangent(
    a: &Curve2,
    b: &Curve2,
    mut ta: f64,
    mut tb: f64,
    ia: Interval,
    ib: Interval,
    tol: &Tolerance,
) -> Option<(f64, f64, Point2)> {
    let (span_a, span_b) = (ia.length().abs().max(1e-3), ib.length().abs().max(1e-3));
    let g = |ta: f64, tb: f64| {
        a.deriv(ta)
            .normalize_or_zero()
            .perp_dot(b.deriv(tb).normalize_or_zero())
    };
    let (ha, hb) = (1e-6 * span_a, 1e-6 * span_b);
    for _ in 0..60 {
        let f = a.eval(ta) - b.eval(tb);
        let (da, db) = (a.deriv(ta), b.deriv(tb));
        let gv = g(ta, tb);
        let gta = (g(ta + ha, tb) - g(ta - ha, tb)) / (2.0 * ha);
        let gtb = (g(ta, tb + hb) - g(ta, tb - hb)) / (2.0 * hb);
        // Rows: the two components of A - B and the tangency residual.
        let cols = [[da.x, da.y, gta], [-db.x, -db.y, gtb]];
        let r = [f.x, f.y, gv];
        let dot = |u: &[f64; 3], v: &[f64; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
        let (m00, m01, m11) = (
            dot(&cols[0], &cols[0]),
            dot(&cols[0], &cols[1]),
            dot(&cols[1], &cols[1]),
        );
        let (v0, v1) = (-dot(&cols[0], &r), -dot(&cols[1], &r));
        let det = m00 * m11 - m01 * m01;
        if det.abs().is_nan() || det.abs() < 1e-300 {
            return None;
        }
        let dta = ((v0 * m11 - v1 * m01) / det).clamp(-0.05 * span_a, 0.05 * span_a);
        let dtb = ((m00 * v1 - m01 * v0) / det).clamp(-0.05 * span_b, 0.05 * span_b);
        ta += dta;
        tb += dtb;
        if !ta.is_finite() || !tb.is_finite() {
            return None;
        }
        if dta.abs() * da.length() + dtb.abs() * db.length() <= 1e-13 {
            break;
        }
    }
    let (pa, pb) = (a.eval(ta), b.eval(tb));
    if pa.distance(pb) > tol.linear || g(ta, tb).abs() > 1e-6 {
        return None;
    }
    let ta = param_in(a, ia, ta)?;
    let tb = param_in(b, ib, tb)?;
    Some((ta, tb, (pa + pb) * 0.5))
}

/// Newton refinement of a curve/curve seed. Returns `None` when the
/// iteration leaves the intervals or fails to meet tolerance.
fn refine(
    a: &Curve2,
    b: &Curve2,
    mut ta: f64,
    mut tb: f64,
    ia: Interval,
    ib: Interval,
    tol: &Tolerance,
) -> Option<(f64, f64, Point2)> {
    for _ in 0..30 {
        let pa = a.eval(ta);
        let pb = b.eval(tb);
        let f = pa - pb;
        if f.length() <= tol.linear * 0.1 {
            break;
        }
        let da = a.deriv(ta);
        let db = b.deriv(tb);
        // Solve [da, -db] [dta, dtb]ᵀ = -f
        let det = da.perp_dot(-db);
        if det.abs() < 1e-300 {
            return None;
        }
        let dta = (-f).perp_dot(-db) / det;
        let dtb = da.perp_dot(-f) / det;
        ta += dta;
        tb += dtb;
        if !ta.is_finite() || !tb.is_finite() {
            return None;
        }
    }
    let pa = a.eval(ta);
    let pb = b.eval(tb);
    if pa.distance(pb) > tol.linear {
        return None;
    }
    let ta = param_in(a, ia, ta)?;
    let tb = param_in(b, ib, tb)?;
    Some((ta, tb, (pa + pb) * 0.5))
}

/// Normalises a parameter into the interval (periodic branches are
/// considered) or returns `None` when outside.
pub fn param_in(c: &Curve2, iv: Interval, t: f64) -> Option<f64> {
    let eps = 1e-9 * iv.length().abs().max(1.0);
    if let Some(period) = c.period() {
        let t = iv.t0 + wrap_tau(t - iv.t0) * (period / std::f64::consts::TAU);
        if t <= iv.t1 + eps {
            return Some(t.min(iv.t1));
        }
        // Also allow the branch just below t0 (t ≈ t1 wrapped)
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

#[cfg(test)]
mod tests {
    use super::*;
    use cad_math::Vec2;
    use std::f64::consts::{FRAC_PI_2, PI, TAU};

    /// A figure-8 closed spline crosses itself once, at its waist; an
    /// ordinary closed spline and an open S-curve never do, and a closed
    /// curve's ends meeting is not a crossing.
    #[test]
    fn a_figure8_spline_crosses_itself_once() {
        let tol = Tolerance::default();
        let p3 = |pts: &[(f64, f64)]| -> Vec<cad_math::Vec3> {
            pts.iter()
                .map(|&(x, y)| cad_math::Vec3::new(x, y, 0.0))
                .collect()
        };
        let eight = p3(&[
            (-20.0, 0.0),
            (-12.0, 8.0),
            (0.0, 0.0),
            (12.0, -8.0),
            (20.0, 0.0),
            (12.0, 8.0),
            (0.0, 0.0),
            (-12.0, -8.0),
        ]);
        let c = Curve2::BSpline(
            crate::nurbs::Nurbs::interpolate_closed(&eight, &[None; 8], 3).unwrap(),
        );
        let iv = c.domain();
        let hits = self_intersections(&c, iv, &tol);
        assert_eq!(hits.len(), 1, "{hits:?}");
        let h = hits[0];
        assert!(h.p.length() < 1e-6, "{:?}", h.p);
        assert!(h.ta < h.tb);
        assert!(c.eval(h.ta).distance(c.eval(h.tb)) < 1e-9);
        assert!((h.tb - h.ta - iv.length() * 0.5).abs() < 1e-6, "{h:?}");
        let ring = p3(&[(10.0, 0.0), (0.0, 8.0), (-10.0, 0.0), (0.0, -8.0)]);
        let c =
            Curve2::BSpline(crate::nurbs::Nurbs::interpolate_closed(&ring, &[None; 4], 3).unwrap());
        assert!(self_intersections(&c, c.domain(), &tol).is_empty());
        let s = p3(&[(0.0, 0.0), (10.0, 5.0), (20.0, -5.0), (30.0, 0.0)]);
        let c = Curve2::BSpline(crate::nurbs::Nurbs::interpolate(&s, 3).unwrap());
        assert!(self_intersections(&c, c.domain(), &tol).is_empty());
    }

    #[test]
    fn lines_and_circles() {
        let tol = Tolerance::default();
        let a = Line2 {
            origin: Vec2::ZERO,
            dir: Vec2::X,
        };
        let b = Line2 {
            origin: Vec2::new(2.0, -1.0),
            dir: Vec2::Y,
        };
        match line_line(&a, &b, &tol) {
            LineLine2::Point(is) => {
                assert!(is.p.distance(Vec2::new(2.0, 0.0)) < 1e-12);
                assert!((is.ta - 2.0).abs() < 1e-12 && (is.tb - 1.0).abs() < 1e-12);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            line_line(
                &a,
                &Line2 {
                    origin: Vec2::Y,
                    dir: Vec2::X
                },
                &tol
            ),
            LineLine2::Parallel
        );
        let c = Circle2 {
            center: Vec2::ZERO,
            radius: 1.0,
            cw: false,
        };
        let hits = line_circle(&a, &c, &tol);
        assert_eq!(hits.len(), 2);
        let tangent = line_circle(
            &Line2 {
                origin: Vec2::new(0.0, 1.0),
                dir: Vec2::X,
            },
            &c,
            &tol,
        );
        assert_eq!(tangent.len(), 1);
        assert!((tangent[0].tb - FRAC_PI_2).abs() < 1e-9);
        let c2 = Circle2 {
            center: Vec2::new(1.0, 0.0),
            radius: 1.0,
            cw: false,
        };
        match circle_circle(&c, &c2, &tol) {
            CircleCircle2::Points(p) => {
                assert_eq!(p.len(), 2);
                for is in p {
                    assert!((is.p.x - 0.5).abs() < 1e-12);
                }
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(circle_circle(&c, &c, &tol), CircleCircle2::Coincident);
    }

    #[test]
    fn segments() {
        let tol = Tolerance::default();
        let hit = segment_segment(
            Vec2::ZERO,
            Vec2::new(2.0, 2.0),
            Vec2::new(0.0, 2.0),
            Vec2::new(2.0, 0.0),
            &tol,
        )
        .unwrap();
        assert!((hit.0 - 0.5).abs() < 1e-12 && (hit.1 - 0.5).abs() < 1e-12);
        assert!(
            segment_segment(
                Vec2::ZERO,
                Vec2::X,
                Vec2::new(0.0, 1.0),
                Vec2::new(1.0, 1.0),
                &tol
            )
            .is_none()
        );
        // Touching endpoint
        assert!(segment_segment(Vec2::ZERO, Vec2::X, Vec2::X, Vec2::new(1.0, 1.0), &tol).is_some());
        // Collinear overlap
        let ov = segment_segment(
            Vec2::ZERO,
            Vec2::new(2.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(3.0, 0.0),
            &tol,
        )
        .unwrap();
        assert!((ov.0 - 0.5).abs() < 1e-12);
    }

    #[test]
    fn generic_curve_curve() {
        let tol = Tolerance::default();
        let arc = Curve2::circle(Vec2::ZERO, 2.0);
        let seg = Curve2::line_through(Vec2::new(-3.0, 1.0), Vec2::new(3.0, 1.0)).unwrap();
        let hits = curve_curve(
            &seg,
            Interval::new(0.0, 6.0),
            &arc,
            Interval::new(0.0, PI),
            &tol,
        );
        assert_eq!(hits.len(), 2);
        for h in &hits {
            assert!((h.p.length() - 2.0).abs() < 1e-9 && (h.p.y - 1.0).abs() < 1e-9);
            assert!(h.tb >= 0.0 && h.tb <= PI);
        }
        // Arc limited to the first quadrant gets one hit
        let hits = curve_curve(
            &seg,
            Interval::new(0.0, 6.0),
            &arc,
            Interval::new(0.0, FRAC_PI_2),
            &tol,
        );
        assert_eq!(hits.len(), 1);
        // Generic path: B-spline vs line
        let pts = [
            Vec2::new(-2.0, -1.0),
            Vec2::new(-1.0, 1.5),
            Vec2::new(1.0, -1.5),
            Vec2::new(2.0, 1.0),
        ];
        let p3: Vec<cad_math::Vec3> = pts
            .iter()
            .map(|p| cad_math::Vec3::new(p.x, p.y, 0.0))
            .collect();
        let bs = Curve2::BSpline(crate::nurbs::Nurbs::clamped_uniform(3, &p3).unwrap());
        let axis = Curve2::line_through(Vec2::new(-5.0, 0.0), Vec2::new(5.0, 0.0)).unwrap();
        let hits = curve_curve(
            &bs,
            Interval::new(0.0, 1.0),
            &axis,
            Interval::new(0.0, 10.0),
            &tol,
        );
        // This cubic crosses the axis three times (at t = 0.5 and symmetrically).
        assert_eq!(hits.len(), 3, "{hits:?}");
        for h in &hits {
            assert!(h.p.y.abs() < 1e-9);
            assert!(bs.eval(h.ta).distance(h.p) < 1e-9);
            assert!(axis.eval(h.tb).distance(h.p) < 1e-9);
        }
        assert!(hits.iter().any(|h| (h.ta - 0.5).abs() < 1e-9));
        let _ = TAU;
    }

    /// Tangent contacts between curves that are not lines or circles used to
    /// come out as a smear of nearby hits (or as none when the polylines of
    /// the two curves pass each other without crossing).
    #[test]
    fn tangent_contacts_of_generic_curves_are_single_accurate_hits() {
        use crate::curve2::Ellipse2;
        let tol = Tolerance::default();
        let full = Interval::raw(0.0, TAU);
        let ellipse = Curve2::Ellipse(Ellipse2 {
            center: Vec2::new(1.0, -1.0),
            xdir: Vec2::from_angle(0.4),
            a: 5.0,
            b: 3.0,
            cw: false,
        });
        for t in [0.0, 0.3, 1.0, FRAC_PI_2, 2.5, PI, 4.7, 6.0] {
            let (p, d) = (ellipse.eval(t), ellipse.tangent(t));
            // A line tangent to the ellipse at E(t).
            let line = Curve2::Line(Line2 {
                origin: p - d * 6.0,
                dir: d,
            });
            let hits = curve_curve(&ellipse, full, &line, Interval::raw(0.0, 12.0), &tol);
            assert_eq!(hits.len(), 1, "line at t = {t}: {hits:?}");
            assert!(
                hits[0].p.distance(p) < 1e-6,
                "line at t = {t}: {:?}",
                hits[0]
            );
            // Circles touching E(t) from inside and from outside (the radius
            // is below the smallest radius of curvature, b²/a = 1.8).
            let n = d.perp();
            let outward = if n.dot(p - Vec2::new(1.0, -1.0)) >= 0.0 {
                n
            } else {
                -n
            };
            for (side, label) in [(-1.0, "inside"), (1.0, "outside")] {
                let circle = Curve2::circle(p + outward * (side * 1.5), 1.5);
                let hits = curve_curve(&ellipse, full, &circle, full, &tol);
                assert_eq!(hits.len(), 1, "circle {label} at t = {t}: {hits:?}");
                assert!(hits[0].p.distance(p) < 1e-6, "circle {label} at t = {t}");
                // Accurate to the point that both curves are tangent there.
                let (ta, tb) = (hits[0].ta, hits[0].tb);
                assert!(ellipse.tangent(ta).perp_dot(circle.tangent(tb)).abs() < 1e-5);
            }
        }
        // A circle that touches the ellipse at the two ends of its minor axis
        // (no crossing at all) is two contacts.
        let upright = Curve2::Ellipse(Ellipse2 {
            center: Vec2::ZERO,
            xdir: Vec2::X,
            a: 5.0,
            b: 3.0,
            cw: false,
        });
        let hits = curve_curve(&upright, full, &Curve2::circle(Vec2::ZERO, 3.0), full, &tol);
        assert_eq!(hits.len(), 2, "{hits:?}");
        // Genuine crossings are untouched by the tangent search.
        let hits = curve_curve(
            &upright,
            full,
            &Curve2::circle(Vec2::new(2.0, 0.0), 3.0),
            full,
            &tol,
        );
        // One tangent contact at (5, 0) and two crossings.
        assert_eq!(hits.len(), 3, "{hits:?}");
    }
}

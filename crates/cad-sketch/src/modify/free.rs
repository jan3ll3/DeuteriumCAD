//! Trim, extend and break of splines and conics (the "free" curves, which
//! have no [`super::Shape`]): their geometry is the NURBS of
//! [`Sketch::curve`], cut and continued exactly.
//!
//! * A control point spline is cut by knot insertion: each piece is the
//!   exact part of the curve, with its own control points and knots.
//! * A conic is cut by blossoming its rational quadratic Bézier: each piece
//!   is again a conic (start, apex, end and rho), on the same conic.
//! * A fit point spline is a curve through its fit points, so a piece keeps
//!   the fit points that lie on it and gains one at each cut; where the
//!   re-fitted curve strays from the original more than a small tolerance,
//!   fit points taken from the original curve are added until it follows
//!   (as when a fit point spline is made to match a given curve).
//! * Extending continues the curve naturally: the polynomial of the end span
//!   of a spline runs on (so its curvature does not jump), and a conic runs
//!   on along the same conic.
//!
//! Point entities of the original curve that keep their place (the ends
//! that are not cut, fit points, unchanged control points) are reused, so
//! the constraints on them stay; the others go with their constraints.

use super::{Edit, Hit, ModifyError, ModifyReport, ModifyResult, curve_ends, end_point_at};
use crate::constraint::ConstraintKind;
use crate::entity::{Entity, EntityId, Sketch};
use cad_geom::intersect2::curve_curve;
use cad_geom::nurbs::clamped_uniform_knots;
use cad_geom::{Curve2, Nurbs};
use cad_math::{Interval, Point2, Point3, Tolerance, Vec2, Vec3};
use std::f64::consts::TAU;

/// What kind of free curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Control point spline.
    Control,
    /// Fit point spline.
    Fit,
    /// Conic.
    Conic,
}

/// A spline or conic with its geometry.
#[derive(Clone, Debug)]
pub(crate) struct Free {
    pub id: EntityId,
    pub kind: Kind,
    /// The curve (as [`Sketch::curve`] makes it).
    pub n: Nurbs,
    pub t0: f64,
    pub t1: f64,
    pub closed: bool,
}

fn p3(p: Point2) -> Point3 {
    Point3::new(p.x, p.y, 0.0)
}

fn p2(p: Point3) -> Point2 {
    Vec2::new(p.x, p.y)
}

/// The point of `n` nearest `p` and its parameter: dense samples, then
/// Newton steps from the best one, then a bracketed search when Newton does
/// not improve (at a corner, where the nearest point is no stationary
/// point). Robust where [`Nurbs::closest_point`] can stop at a coarse
/// sample.
pub(crate) fn closest(n: &Nurbs, p: Point2) -> (f64, Point2) {
    let d = n.domain();
    let count = (n.ctrl.len() * 32).clamp(64, 4000);
    let dist = |u: f64| p2(n.eval(u)).distance_squared(p);
    let us: Vec<f64> = (0..=count)
        .map(|i| d.lerp(i as f64 / count as f64))
        .collect();
    let ds: Vec<f64> = us.iter().map(|&u| dist(u)).collect();
    let h = d.length() / count as f64;
    // Every sample that is a local minimum (the ends included) seeds a
    // search: at a corner or where the curve comes back near itself, the
    // nearest sample need not be next to the nearest point.
    let mut best = (us[0], ds[0]);
    for i in 0..=count {
        let left = i == 0 || ds[i] <= ds[i - 1];
        let right = i == count || ds[i] <= ds[i + 1];
        if !(left && right) {
            continue;
        }
        let u = refine_foot(n, p, us[i], (us[i] - h).max(d.t0), (us[i] + h).min(d.t1));
        let e = dist(u);
        if e < best.1 {
            best = (u, e);
        }
    }
    (best.0, p2(n.eval(best.0)))
}

/// The foot of `p` on `n` in the bracket `[lo, hi]` around `u`: a
/// golden-section search, then Newton steps while they improve.
fn refine_foot(n: &Nurbs, p: Point2, u: f64, mut lo: f64, mut hi: f64) -> f64 {
    let d = n.domain();
    let dist = |u: f64| p2(n.eval(u)).distance_squared(p);
    let g = 0.5 * (5f64.sqrt() - 1.0);
    for _ in 0..60 {
        let a = hi - g * (hi - lo);
        let b = lo + g * (hi - lo);
        if dist(a) < dist(b) {
            hi = b;
        } else {
            lo = a;
        }
    }
    let mut x = 0.5 * (lo + hi);
    for _ in 0..8 {
        let ds = n.derivs(x, 2);
        let diff = Vec2::new(ds[0].x - p.x, ds[0].y - p.y);
        let d1 = Vec2::new(ds[1].x, ds[1].y);
        let d2 = Vec2::new(ds[2].x, ds[2].y);
        let f = d1.dot(diff);
        let fp = d2.dot(diff) + d1.length_squared();
        if fp.abs() < 1e-300 {
            break;
        }
        let nx = d.clamp(x - f / fp);
        if dist(nx) >= dist(x) {
            break;
        }
        x = nx;
    }
    if dist(x) <= dist(u) { x } else { u }
}

impl Free {
    /// The free curve `id`: `None` when it is not a spline or conic.
    pub(crate) fn of(sk: &Sketch, id: EntityId) -> Option<ModifyResult<Free>> {
        let (kind, closed) = match sk.entities.get(&id)? {
            Entity::Spline { fit, closed, .. } => {
                (if *fit { Kind::Fit } else { Kind::Control }, *closed)
            }
            Entity::Conic { .. } => (Kind::Conic, false),
            _ => return None,
        };
        let n = match sk.curve(id).map(|g| g.curve) {
            Some(Curve2::BSpline(n)) => n,
            _ => {
                return Some(Err(ModifyError::Invalid(format!(
                    "entity {} has no curve (degenerate)",
                    id.0
                ))));
            }
        };
        let d = n.domain();
        Some(Ok(Free {
            id,
            kind,
            n,
            t0: d.t0,
            t1: d.t1,
            closed,
        }))
    }

    pub(crate) fn period(&self) -> f64 {
        self.t1 - self.t0
    }

    /// Point at `t`; on a closed curve `t` may run on past the seam.
    pub(crate) fn at(&self, t: f64) -> Point2 {
        let t = if self.closed && t > self.t1 {
            t - self.period()
        } else {
            t
        };
        p2(self.n.eval(t))
    }

    /// Parameter of the curve point nearest `p`.
    pub(crate) fn param(&self, p: Point2) -> f64 {
        let t = closest(&self.n, p).0;
        if self.closed && t >= self.t1 - 1e-12 * self.period() {
            self.t0
        } else {
            t
        }
    }

    /// Parameter tolerance matching the linear tolerance.
    fn eps(&self, tol: &Tolerance) -> f64 {
        let speed = (0..=8)
            .map(|i| {
                let d = self.n.deriv(self.t0 + self.period() * i as f64 / 8.0);
                Vec2::new(d.x, d.y).length()
            })
            .fold(0.0, f64::max)
            .max(1e-12);
        (tol.linear / speed).max(1e-12 * self.period())
    }

    /// Size of the curve (the diagonal of its control polygon's box).
    fn size(&self) -> f64 {
        let b = self.n.bbox();
        (b.max - b.min).length().max(1e-9)
    }

    /// Points along `[a, b]` (wrapping on a closed curve), for previews.
    pub(crate) fn sample(&self, a: f64, b: f64) -> Vec<Point2> {
        let n = (self.n.ctrl.len() * 12).clamp(24, 400);
        let steps = ((n as f64) * (b - a) / self.period()).ceil().max(2.0) as usize;
        (0..=steps)
            .map(|k| self.at(a + (b - a) * k as f64 / steps as f64))
            .collect()
    }
}

/// The construction lines that belong to a curve and are no cutters of it:
/// a fit point spline's tangent handles, a conic's guides.
fn helpers(sk: &Sketch, id: EntityId) -> Vec<EntityId> {
    match sk.entities.get(&id) {
        Some(Entity::Spline { handles, .. }) => handles.iter().map(|(_, l)| *l).collect(),
        Some(Entity::Conic { .. }) => {
            let (a, b) = conic_guides(sk, id);
            a.into_iter().chain(b).collect()
        }
        _ => Vec::new(),
    }
}

/// The guide lines of a conic: construction lines from its start and its
/// end to its apex.
pub(crate) fn conic_guides(sk: &Sketch, id: EntityId) -> (Option<EntityId>, Option<EntityId>) {
    let Some(Entity::Conic {
        start, end, apex, ..
    }) = sk.entities.get(&id)
    else {
        return (None, None);
    };
    let guide = |p: EntityId| {
        sk.entities.iter().find_map(|(lid, e)| match e {
            Entity::Line { start: a, end: b }
                if sk.is_construction(*lid)
                    && ((*a == p && b == apex) || (a == apex && *b == p)) =>
            {
                Some(*lid)
            }
            _ => None,
        })
    };
    (guide(*start), guide(*end))
}

/// Intersections of `curve` over `iv` with the curves of the sketch other
/// than `skip`, plus the ends of other curves lying on it, sorted by
/// parameter and merged where they coincide.
pub(crate) fn curve_hits(
    sk: &Sketch,
    skip: &[EntityId],
    curve: &Curve2,
    iv: Interval,
    tol: &Tolerance,
) -> Vec<Hit> {
    let mut out: Vec<Hit> = Vec::new();
    for other in sk.curves() {
        if skip.contains(&other) {
            continue;
        }
        let Some(og) = sk.curve(other) else { continue };
        let og_iv = match &og.curve {
            Curve2::Line(_) => og.interval.expanded(tol.linear),
            Curve2::Circle(c) if og.interval.length() < TAU - 1e-9 => {
                og.interval.expanded(tol.linear / c.radius.max(tol.linear))
            }
            _ => og.interval,
        };
        for h in curve_curve(curve, iv, &og.curve, og_iv, tol) {
            let (ta, p) = polish(curve, &og.curve, h.ta, h.tb, h.p);
            out.push(Hit {
                t: ta.clamp(iv.t0, iv.t1),
                p,
                other,
                other_pt: end_point_at(sk, other, h.p, tol),
            });
        }
        if let Some((s, e)) = curve_ends(sk, other) {
            for pt in [s, e] {
                let Ok(q) = sk.point(pt) else { continue };
                let (t, foot) = curve.closest_point(q);
                if foot.distance(q) <= tol.linear && iv.contains(t, 1e-12) {
                    out.push(Hit {
                        t: iv.clamp(t),
                        p: q,
                        other,
                        other_pt: Some(pt),
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| a.t.total_cmp(&b.t).then(a.other.cmp(&b.other)));
    let mut merged: Vec<Hit> = Vec::new();
    for h in out {
        match merged.iter_mut().find(|m| tol.pt2_eq(m.p, h.p)) {
            Some(m) => {
                if m.other_pt.is_none() && h.other_pt.is_some() {
                    *m = h;
                }
            }
            None => merged.push(h),
        }
    }
    merged
}

/// Newton steps on a crossing of two curves to full precision (the
/// intersection routines stop at a tenth of the linear tolerance). Keeps
/// the given crossing when the steps do not improve it (tangent contacts).
fn polish(a: &Curve2, b: &Curve2, ta: f64, tb: f64, p: Point2) -> (f64, Point2) {
    let gap = |ta: f64, tb: f64| a.eval(ta).distance(b.eval(tb));
    let (mut sa, mut sb) = (ta, tb);
    for _ in 0..20 {
        let f = a.eval(sa) - b.eval(sb);
        if f.length() <= 1e-14 * (1.0 + p.length()) {
            break;
        }
        let (da, db) = (a.deriv(sa), b.deriv(sb));
        let det = da.perp_dot(-db);
        if det.abs() < 1e-300 {
            break;
        }
        let na = sa + (-f).perp_dot(-db) / det;
        let nb = sb + da.perp_dot(-f) / det;
        if !na.is_finite() || !nb.is_finite() || gap(na, nb) > gap(sa, sb) {
            break;
        }
        (sa, sb) = (na, nb);
    }
    if gap(sa, sb) < gap(ta, tb) && (sa - ta).abs() < 1e-3 * (1.0 + ta.abs()) {
        (sa, (a.eval(sa) + b.eval(sb)) * 0.5)
    } else {
        (ta, p)
    }
}

/// The cuts of a free curve by the rest of the sketch, away from its ends
/// (an open curve's ends are no cuts).
fn cuts(sk: &Sketch, f: &Free, tol: &Tolerance) -> Vec<Hit> {
    let mut skip = helpers(sk, f.id);
    skip.push(f.id);
    let iv = Interval::raw(f.t0, f.t1);
    let mut hits = curve_hits(sk, &skip, &Curve2::BSpline(f.n.clone()), iv, tol);
    if f.closed {
        // The seam is one place.
        for h in &mut hits {
            if h.t >= f.t1 - f.eps(tol) {
                h.t = f.t0;
            }
        }
        hits.sort_by(|a, b| a.t.total_cmp(&b.t).then(a.other.cmp(&b.other)));
        return hits;
    }
    let (a, b) = (f.at(f.t0), f.at(f.t1));
    let half = 0.5 * (f.t0 + f.t1);
    hits.retain(|h| !((h.t < half && tol.pt2_eq(h.p, a)) || (h.t >= half && tol.pt2_eq(h.p, b))));
    hits
}

// ---------------------------------------------------------------------
// Fit point re-fitting
// ---------------------------------------------------------------------

/// A fit point of a re-fitted spline: its parameter on the curve it
/// follows, its place, and the tangent it carries (a handle or an end
/// tangency), if any: the direction, the weight a handle's length gives
/// it (relative to the natural speed, the chord length; see
/// [`Sketch::spline_derivs`]) and the curvature a curvature handle sets.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FitPoint {
    pub t: f64,
    pub p: Point2,
    pub dir: Option<Vec2>,
    pub weight: Option<f64>,
    pub kappa: Option<f64>,
}

impl FitPoint {
    /// A fit point with no tangent of its own.
    pub(crate) fn free(t: f64, p: Point2) -> FitPoint {
        FitPoint {
            t,
            p,
            dir: None,
            weight: None,
            kappa: None,
        }
    }
}

/// The fit point spline through `pts`, as [`Sketch::curve`] makes it.
pub(crate) fn interpolate(pts: &[FitPoint], closed: bool, degree: usize) -> Option<Nurbs> {
    let q: Vec<Point3> = pts.iter().map(|f| p3(f.p)).collect();
    if q.len() < 2 {
        return None;
    }
    let mut total: f64 = q.windows(2).map(|w| w[0].distance(w[1])).sum();
    if closed && q.len() > 2 {
        total += q[q.len() - 1].distance(q[0]);
    }
    let derivs: Vec<Option<Vec3>> = pts
        .iter()
        .map(|f| {
            f.dir
                .map(|u| Vec3::new(u.x, u.y, 0.0) * (total * f.weight.unwrap_or(1.0)))
        })
        .collect();
    let d2: Vec<Option<Vec3>> = pts
        .iter()
        .zip(&derivs)
        .map(|(f, d)| {
            let (u, d, k) = (f.dir?, (*d)?, f.kappa?);
            let n = u.perp() * (k * d.length_squared());
            Some(Vec3::new(n.x, n.y, 0.0))
        })
        .collect();
    if closed && q.len() > 2 {
        Nurbs::interpolate_closed_hermite(&q, &derivs, &d2, degree).ok()
    } else {
        Nurbs::interpolate_hermite(&q, &derivs, &d2, degree).ok()
    }
}

/// Adds fit points taken from `target` until the spline through `pts`
/// follows it within `tol` (or the point budget is spent). `pts` are in
/// order of their parameters on `target`; a closed spline also follows the
/// stretch from the last point round to the first (`period` on).
pub(crate) fn refine_fit(
    target: &dyn Fn(f64) -> Point2,
    mut pts: Vec<FitPoint>,
    period: Option<f64>,
    degree: usize,
    tol: f64,
) -> Vec<FitPoint> {
    let closed = period.is_some();
    let budget = 4 * pts.len() + 16;
    for _ in 0..12 {
        let Some(fit) = interpolate(&pts, closed, degree) else {
            return pts;
        };
        let spans = if closed { pts.len() } else { pts.len() - 1 };
        let mut bad: Vec<(usize, f64)> = Vec::new();
        for i in 0..spans {
            let a = pts[i].t;
            let b = if i + 1 < pts.len() {
                pts[i + 1].t
            } else {
                pts[0].t + period.unwrap_or(0.0)
            };
            let worst = (1..8)
                .map(|k| {
                    let q = target(a + (b - a) * k as f64 / 8.0);
                    closest(&fit, q).1.distance(q)
                })
                .fold(0.0, f64::max);
            if worst > tol {
                bad.push((i, 0.5 * (a + b)));
            }
        }
        if bad.is_empty() || pts.len() + bad.len() > budget {
            break;
        }
        for (i, t) in bad.into_iter().rev() {
            pts.insert(i + 1, FitPoint::free(t, target(t)));
        }
    }
    pts
}

/// The tolerance a re-fitted fit point spline is held to: a ten-thousandth
/// of the curve's size (never below the linear tolerance).
pub(crate) fn fit_tolerance(size: f64, tol: &Tolerance) -> f64 {
    (size * 1e-4).max(tol.linear)
}

// ---------------------------------------------------------------------
// Pieces
// ---------------------------------------------------------------------

/// New geometry of a piece of a free curve.
#[derive(Clone, Debug)]
pub(crate) enum Piece {
    /// Control points and knots (on `[0, 1]`) of an open control point
    /// spline.
    Control(Nurbs),
    /// Fit points of an open fit point spline.
    Fit(Vec<FitPoint>),
    /// Start, apex, end and rho of a conic.
    Conic([Point2; 3], f64),
}

/// The fit points of fit point spline `f`, with their parameters (in
/// `[t0, t1)` on a closed spline) and tangent directions.
fn fit_points(sk: &Sketch, f: &Free) -> Vec<FitPoint> {
    let ids = sk.spline_points(f.id);
    let derivs = sk.spline_derivs(f.id);
    let derivs2 = sk.spline_derivs2(f.id);
    let open: f64 = ids
        .windows(2)
        .filter_map(|w| Some(sk.point(w[0]).ok()?.distance(sk.point(w[1]).ok()?)))
        .sum();
    let handle_len = |i: usize| {
        let line = sk.handle_owner_line(f.id, i)?;
        let (a, b) = sk.endpoints(line)?;
        Some(sk.point(a).ok()?.distance(sk.point(b).ok()?))
    };
    ids.iter()
        .enumerate()
        .filter_map(|(i, id)| {
            let p = sk.point(*id).ok()?;
            let t = if i == 0 {
                f.t0
            } else if i + 1 == ids.len() && !f.closed {
                f.t1
            } else {
                f.param(p)
            };
            let d1 = derivs.get(i).copied().flatten();
            let dir = d1.and_then(|d| Vec2::new(d.x, d.y).try_normalize());
            let kappa = match (d1, derivs2.get(i).copied().flatten()) {
                (Some(a), Some(b)) => {
                    let s = Vec2::new(a.x, a.y).length();
                    (s > 0.0).then(|| (a.x * b.y - a.y * b.x) / s.powi(3))
                }
                _ => None,
            };
            Some(FitPoint {
                t,
                p,
                dir,
                // A handle's weight: its length over a fifth of the chord
                // length (see `Sketch::spline_derivs`).
                weight: handle_len(i).filter(|_| open > 0.0).map(|l| 5.0 * l / open),
                kappa,
            })
        })
        .collect()
}

/// The part `[a, b]` of a free curve (`b` may run past the seam of a closed
/// curve), exactly for control point splines and conics.
pub(crate) fn piece(sk: &Sketch, f: &Free, a: f64, b: f64, tol: &Tolerance) -> ModifyResult<Piece> {
    let bad = || ModifyError::NoSolution("the piece of the curve is degenerate".into());
    match f.kind {
        Kind::Control => {
            let mut n = if b <= f.t1 + 1e-15 {
                f.n.trimmed(a, b.min(f.t1))
            } else {
                let first = f.n.trimmed(a, f.t1);
                let second = f.n.trimmed(f.t0, b - f.period());
                first.joined(&second).map_err(|_| bad())?
            };
            n.reparam(0.0, 1.0);
            Ok(Piece::Control(n))
        }
        Kind::Conic => {
            let ([s, m, e], w) = f.n.conic_segment(a, b).ok_or_else(bad)?;
            let rho = w / (1.0 + w);
            if !(rho > 0.0 && rho < 1.0) {
                return Err(bad());
            }
            Ok(Piece::Conic([p2(s), p2(m), p2(e)], rho))
        }
        Kind::Fit => {
            let target = |t: f64| f.at(t);
            Ok(Piece::Fit(fit_piece(sk, f, &target, a, b, tol)))
        }
    }
}

/// Fit points for the part `[a, b]` of `target` (which agrees with the fit
/// point spline `f` inside its domain and may continue it): the ends, the
/// fit points of `f` in between, and what [`refine_fit`] adds.
fn fit_piece(
    sk: &Sketch,
    f: &Free,
    target: &dyn Fn(f64) -> Point2,
    a: f64,
    b: f64,
    tol: &Tolerance,
) -> Vec<FitPoint> {
    let size = f.size();
    let near = size * 1e-4;
    let mut inner: Vec<FitPoint> = Vec::new();
    for fp in fit_points(sk, f) {
        for shift in [0.0, f.period()] {
            if shift > 0.0 && !f.closed {
                continue;
            }
            let t = fp.t + shift;
            if t > a && t < b {
                inner.push(FitPoint { t, ..fp });
            }
        }
    }
    inner.sort_by(|x, y| x.t.total_cmp(&y.t));
    let (pa, pb) = (target(a), target(b));
    let all = fit_points(sk, f);
    // An end that is one of the fit points keeps its tangent.
    let carried = |t: f64, p: Point2| {
        inner
            .iter()
            .chain(all.iter())
            .find(|q| q.p.distance(p) <= tol.linear && (q.t - t).abs() <= 1e-9 * f.period())
            .map(|q| FitPoint { t, p, ..*q })
            .unwrap_or(FitPoint::free(t, p))
    };
    let (da, db) = (carried(a, pa), carried(b, pb));
    let mut pts = vec![da];
    pts.extend(
        inner
            .into_iter()
            .filter(|q| q.p.distance(pa) > near && q.p.distance(pb) > near),
    );
    pts.push(db);
    let degree = match sk.entities.get(&f.id) {
        Some(Entity::Spline { degree, .. }) => *degree,
        _ => 3,
    };
    refine_fit(target, pts, None, degree, fit_tolerance(size, tol))
}

/// Point entities of the original curve that a piece may take over.
pub(crate) struct Pool {
    ids: Vec<EntityId>,
    taken: Vec<EntityId>,
}

impl Pool {
    pub(crate) fn new(ids: Vec<EntityId>) -> Self {
        Pool {
            ids,
            taken: Vec::new(),
        }
    }

    /// An original point at `p` not taken yet, else a new point there.
    pub(crate) fn point_at(&mut self, ed: &mut Edit, p: Point2) -> EntityId {
        let found = self.ids.iter().copied().find(|id| {
            !self.taken.contains(id) && ed.sk.point(*id).is_ok_and(|q| ed.tol.pt2_eq(q, p))
        });
        let id = found.unwrap_or_else(|| ed.add_point(p));
        self.taken.push(id);
        id
    }

    /// Removes the original points no piece took and no curve uses (with
    /// their constraints).
    pub(crate) fn finish(self, ed: &mut Edit) {
        for id in self.ids {
            if !self.taken.contains(&id) && !ed.used_by_curve(id) {
                ed.sk.remove_entity(id);
            }
        }
    }
}

/// The knots to store for a control point spline: `None` when they are the
/// clamped uniform ones.
pub(crate) fn stored_knots(n: &Nurbs) -> Option<Vec<f64>> {
    let uniform = clamped_uniform_knots(n.degree, n.ctrl.len());
    let same = uniform.len() == n.knots.len()
        && uniform
            .iter()
            .zip(&n.knots)
            .all(|(a, b)| (a - b).abs() <= 1e-12);
    (!same).then(|| n.knots.clone())
}

/// What a written piece is made of.
#[derive(Clone, Debug)]
pub(crate) struct Written {
    pub first: EntityId,
    pub last: EntityId,
    /// The conic's apex.
    pub apex: Option<EntityId>,
}

/// Writes a piece into the sketch: over the entity `target`, or as a new
/// entity (with the construction flag of `f`) when `target` is `None`.
pub(crate) fn write_piece(
    ed: &mut Edit,
    f: &Free,
    target: Option<EntityId>,
    geom: &Piece,
    pool: &mut Pool,
    old: (&[(EntityId, EntityId)], &[(EntityId, EntityId)]),
) -> Written {
    let (old_handles, old_curvature) = old;
    let (entity, first, last, apex) = match geom {
        Piece::Control(n) => {
            let ids: Vec<EntityId> = (0..n.ctrl.len())
                .map(|i| pool.point_at(ed, p2(n.point(i))))
                .collect();
            let (first, last) = (ids[0], ids[ids.len() - 1]);
            (
                Entity::Spline {
                    points: ids,
                    degree: n.degree,
                    closed: false,
                    fit: false,
                    handles: Vec::new(),
                    curvature: Vec::new(),
                    knots: stored_knots(n),
                },
                first,
                last,
                None,
            )
        }
        Piece::Fit(pts) => {
            let ids: Vec<EntityId> = pts.iter().map(|q| pool.point_at(ed, q.p)).collect();
            let keep = |old: &[(EntityId, EntityId)]| -> Vec<(usize, EntityId)> {
                old.iter()
                    .filter_map(|(pt, e)| Some((ids.iter().position(|i| i == pt)?, *e)))
                    .collect()
            };
            let (handles, curvature) = (keep(old_handles), keep(old_curvature));
            // A kept tangent handle keeps its weight: its length scales with
            // the chord length of the piece.
            let open: f64 = pts.windows(2).map(|w| w[0].p.distance(w[1].p)).sum();
            for (j, line) in &handles {
                if let Some(w) = pts[*j].weight {
                    set_handle_length(ed, *line, w * open / 5.0);
                }
            }
            let degree = match ed.sk.entities.get(&f.id) {
                Some(Entity::Spline { degree, .. }) => *degree,
                _ => 3,
            };
            let (first, last) = (ids[0], ids[ids.len() - 1]);
            (
                Entity::Spline {
                    points: ids,
                    degree,
                    closed: false,
                    fit: true,
                    handles,
                    curvature,
                    knots: None,
                },
                first,
                last,
                None,
            )
        }
        Piece::Conic([s, m, e], rho) => {
            let s = pool.point_at(ed, *s);
            let e = pool.point_at(ed, *e);
            let a = pool.point_at(ed, *m);
            (
                Entity::Conic {
                    start: s,
                    end: e,
                    apex: a,
                    rho: *rho,
                },
                s,
                e,
                Some(a),
            )
        }
    };
    match target {
        Some(id) => {
            ed.sk.entities.insert(id, entity);
            ed.modified.push(id);
        }
        None => {
            let id = ed.add_curve(entity);
            ed.copy_construction(f.id, id);
        }
    }
    Written { first, last, apex }
}

/// Makes a tangent handle line `len` long about its middle.
fn set_handle_length(ed: &mut Edit, line: EntityId, len: f64) {
    let Some(Entity::Line { start, end }) = ed.sk.entities.get(&line).cloned() else {
        return;
    };
    let (Ok(a), Ok(b)) = (ed.sk.point(start), ed.sk.point(end)) else {
        return;
    };
    let Some(u) = (b - a).try_normalize() else {
        return;
    };
    let m = (a + b) * 0.5;
    if ((b - a).length() - len).abs() <= ed.tol.linear {
        return;
    }
    ed.sk.set_point(start, m - u * (len / 2.0));
    ed.sk.set_point(end, m + u * (len / 2.0));
    ed.modified.push(line);
}

/// The original curve's state that its pieces inherit: its points, its
/// tangent handles (by fit point) and a conic's guides.
pub(crate) struct Origin {
    pub pool: Pool,
    pub handles: Vec<(EntityId, EntityId)>,
    pub curvature: Vec<(EntityId, EntityId)>,
    guides: (Option<EntityId>, Option<EntityId>),
}

impl Origin {
    pub(crate) fn of(sk: &Sketch, f: &Free) -> Origin {
        let points = sk
            .entities
            .get(&f.id)
            .map(|e| e.points())
            .unwrap_or_default();
        let by_point = |list: &[(usize, EntityId)], points: &[EntityId]| {
            list.iter()
                .filter_map(|(i, l)| Some((*points.get(*i)?, *l)))
                .collect::<Vec<_>>()
        };
        let (handles, curvature) = match sk.entities.get(&f.id) {
            Some(Entity::Spline {
                points,
                handles,
                curvature,
                ..
            }) => (by_point(handles, points), by_point(curvature, points)),
            _ => (Vec::new(), Vec::new()),
        };
        Origin {
            pool: Pool::new(points),
            handles,
            curvature,
            guides: conic_guides(sk, f.id),
        }
    }

    /// Finishes the pieces: a conic piece that keeps the original start
    /// (end) keeps the start (end) guide with its constraints, the others
    /// get fresh guides when the original had any; handles of fit points
    /// that are gone go too; unused original points are removed.
    /// `pieces` are `(written, keeps start, keeps end)`.
    pub(crate) fn finish(self, ed: &mut Edit, pieces: &[(Written, bool, bool)]) {
        let had_guides = self.guides.0.is_some() || self.guides.1.is_some();
        let mut inherited = [false, false];
        for (w, keeps_start, keeps_end) in pieces {
            let Some(apex) = w.apex else { continue };
            for (k, (end, keeps)) in [(w.first, *keeps_start), (w.last, *keeps_end)]
                .into_iter()
                .enumerate()
            {
                let old = if k == 0 { self.guides.0 } else { self.guides.1 };
                match old {
                    Some(line) if keeps && ed.sk.entities.contains_key(&line) => {
                        ed.sk.entities.insert(
                            line,
                            Entity::Line {
                                start: end,
                                end: apex,
                            },
                        );
                        ed.drop_extent_constraints(line);
                        inherited[k] = true;
                    }
                    _ if had_guides => {
                        let l = ed.sk.add_line_between(end, apex);
                        ed.sk.set_construction(l, true);
                        ed.created.push(l);
                    }
                    _ => {}
                }
            }
        }
        for (k, g) in [self.guides.0, self.guides.1].into_iter().enumerate() {
            if let Some(line) = g
                && !inherited[k]
                && ed.sk.entities.contains_key(&line)
            {
                ed.remove_curve(line);
            }
        }
        // Handles whose fit point no piece kept.
        for (pt, line) in self.handles.iter().chain(&self.curvature) {
            let kept = ed.sk.entities.values().any(|e| {
                matches!(e, Entity::Spline { points, handles, curvature, .. }
                    if handles.iter().chain(curvature).any(|(i, l)| l == line && points.get(*i) == Some(pt)))
            });
            if !kept && ed.sk.entities.contains_key(line) {
                ed.remove_curve(*line);
            }
        }
        self.pool.finish(ed);
    }
}

// ---------------------------------------------------------------------
// Trim
// ---------------------------------------------------------------------

/// A kept span of a trimmed curve: `(from, to, cut at from, cut at to)`.
type Span = (f64, f64, Option<Hit>, Option<Hit>);

struct TrimPlan {
    kept: Vec<Span>,
    removed: (f64, f64),
}

fn plan_trim(sk: &Sketch, f: &Free, at: Point2, tol: &Tolerance) -> TrimPlan {
    let tq = f.param(at);
    let cuts = cuts(sk, f, tol);
    if f.closed {
        if cuts.len() < 2 {
            return TrimPlan {
                kept: Vec::new(),
                removed: (f.t0, f.t1),
            };
        }
        let lower = cuts
            .iter()
            .rev()
            .find(|c| c.t <= tq)
            .copied()
            .unwrap_or(cuts[cuts.len() - 1]);
        let upper = cuts.iter().find(|c| c.t > tq).copied().unwrap_or(cuts[0]);
        let wrap = |from: f64, to: f64| if to <= from { to + f.period() } else { to };
        return TrimPlan {
            kept: vec![(upper.t, wrap(upper.t, lower.t), Some(upper), Some(lower))],
            removed: (lower.t, wrap(lower.t, upper.t)),
        };
    }
    let lower = cuts.iter().rev().find(|c| c.t <= tq).copied();
    let upper = cuts.iter().find(|c| c.t > tq).copied();
    let mut kept = Vec::new();
    if let Some(lo) = lower {
        kept.push((f.t0, lo.t, None, Some(lo)));
    }
    if let Some(hi) = upper {
        kept.push((hi.t, f.t1, Some(hi), None));
    }
    TrimPlan {
        kept,
        removed: (lower.map_or(f.t0, |h| h.t), upper.map_or(f.t1, |h| h.t)),
    }
}

/// The span a trim of a spline or conic at `at` removes, as a polyline.
pub(crate) fn trim_preview(sk: &Sketch, f: &Free, at: Point2, tol: &Tolerance) -> Vec<Point2> {
    let plan = plan_trim(sk, f, at, tol);
    f.sample(plan.removed.0, plan.removed.1)
}

/// Removes a conic and its guides.
fn remove_free(ed: &mut Edit, f: &Free) {
    let (a, b) = conic_guides(ed.sk, f.id);
    for g in [a, b].into_iter().flatten() {
        ed.remove_curve(g);
    }
    ed.remove_curve(f.id);
}

/// Trims a spline or conic (see [`super::trim`]).
pub(crate) fn trim(
    sk: &mut Sketch,
    f: &Free,
    at: Point2,
    tol: &Tolerance,
) -> ModifyResult<ModifyReport> {
    let plan = plan_trim(sk, f, at, tol);
    let pieces: Vec<Piece> = plan
        .kept
        .iter()
        .map(|(a, b, _, _)| piece(sk, f, *a, *b, tol))
        .collect::<ModifyResult<_>>()?;
    let mut ed = Edit::new(sk, *tol);
    if pieces.is_empty() {
        remove_free(&mut ed, f);
        return Ok(ed.finish());
    }
    let mut origin = Origin::of(ed.sk, f);
    let mut written = Vec::new();
    for (k, (geom, (a, b, ha, hb))) in pieces.iter().zip(&plan.kept).enumerate() {
        let target = (k == 0).then_some(f.id);
        let w = write_piece(
            &mut ed,
            f,
            target,
            geom,
            &mut origin.pool,
            (&origin.handles, &origin.curvature),
        );
        if let Some(h) = ha {
            ed.connect(w.first, h);
        }
        if let Some(h) = hb {
            ed.connect(w.last, h);
        }
        let keeps_start = !f.closed && *a <= f.t0;
        let keeps_end = !f.closed && *b >= f.t1;
        written.push((w, keeps_start, keeps_end));
    }
    origin.finish(&mut ed, &written);
    Ok(ed.finish())
}

// ---------------------------------------------------------------------
// Break
// ---------------------------------------------------------------------

/// Breaks a spline or conic at `at` (see [`super::break_curve`]); a closed
/// spline needs two points, `at2` defaulting to halfway round.
pub(crate) fn break_free(
    sk: &mut Sketch,
    f: &Free,
    at: Point2,
    at2: Option<Point2>,
    tol: &Tolerance,
) -> ModifyResult<ModifyReport> {
    let eps = f.eps(tol);
    let spans: Vec<(f64, f64)> = if f.closed {
        let ta = f.param(at);
        let tb = match at2 {
            Some(p) => f.param(p),
            None => ta + 0.5 * f.period(),
        };
        let mut tb = tb;
        while tb <= ta {
            tb += f.period();
        }
        while tb > ta + f.period() {
            tb -= f.period();
        }
        if tb - ta <= eps || tb - ta >= f.period() - eps {
            return Err(ModifyError::Invalid(
                "the two break points of a closed spline must differ".into(),
            ));
        }
        vec![(ta, tb), (tb, ta + f.period())]
    } else {
        let t = f.param(at);
        if t <= f.t0 + eps || t >= f.t1 - eps {
            return Err(ModifyError::NoSolution(
                "the break point must lie inside the curve, not at one of its ends".into(),
            ));
        }
        vec![(f.t0, t), (t, f.t1)]
    };
    let pieces: Vec<Piece> = spans
        .iter()
        .map(|(a, b)| piece(sk, f, *a, *b, tol))
        .collect::<ModifyResult<_>>()?;
    let mut ed = Edit::new(sk, *tol);
    let mut origin = Origin::of(ed.sk, f);
    let mut written: Vec<(Written, bool, bool)> = Vec::new();
    for (k, (geom, (a, b))) in pieces.iter().zip(&spans).enumerate() {
        let target = (k == 0).then_some(f.id);
        let w = write_piece(
            &mut ed,
            f,
            target,
            geom,
            &mut origin.pool,
            (&origin.handles, &origin.curvature),
        );
        let keeps_start = !f.closed && *a <= f.t0;
        let keeps_end = !f.closed && *b >= f.t1;
        written.push((w, keeps_start, keeps_end));
    }
    let joints: Vec<(EntityId, EntityId)> = if f.closed {
        vec![
            (written[0].0.last, written[1].0.first),
            (written[1].0.last, written[0].0.first),
        ]
    } else {
        vec![(written[0].0.last, written[1].0.first)]
    };
    for (x, y) in joints {
        if x != y {
            ed.constrain(ConstraintKind::Coincident(x, y));
        }
    }
    origin.finish(&mut ed, &written);
    Ok(ed.finish())
}

// ---------------------------------------------------------------------
// Extend
// ---------------------------------------------------------------------

struct ExtendPlan {
    /// The extended curve (its parameters agree with the original's).
    ext: Nurbs,
    /// Extending the end (else the start)?
    at_end: bool,
    /// Parameter of the end that grows.
    from: f64,
    hit: Hit,
}

/// The longest stretch past an end of a conic that is still one arc of it
/// (its apex in reach): the parameter it reaches.
fn conic_reach(f: &Free, at_end: bool) -> f64 {
    let size = f.size();
    let mut best = if at_end { 1.0 } else { 0.0 };
    for k in 1..=160 {
        let t = if at_end {
            1.0 + 0.05 * k as f64
        } else {
            -0.05 * k as f64
        };
        let (a, b) = if at_end { (0.0, t) } else { (t, 1.0) };
        let ok = f.n.conic_segment(a, b).is_some_and(|([s, m, e], w)| {
            let rho = w / (1.0 + w);
            rho > 1e-3
                && rho < 1.0 - 1e-3
                && m.distance(s) < 1e3 * size
                && m.distance(e) < 1e3 * size
        }) && f.n.conic_piece(a, b).is_some();
        if !ok {
            break;
        }
        best = t;
    }
    best
}

fn plan_extend(sk: &Sketch, f: &Free, at: Point2, tol: &Tolerance) -> ModifyResult<ExtendPlan> {
    if f.closed {
        return Err(ModifyError::Unsupported(
            "a closed spline has no end to extend".into(),
        ));
    }
    let at_end = at.distance_squared(f.at(f.t1)) < at.distance_squared(f.at(f.t0));
    let from = if at_end { f.t1 } else { f.t0 };
    let (ext, iv) = match f.kind {
        Kind::Conic => {
            let reach = conic_reach(f, at_end);
            if (reach - from).abs() < 1e-9 {
                return Err(ModifyError::NoSolution(
                    "the conic cannot be continued past that end".into(),
                ));
            }
            let (a, b) = if at_end { (0.0, reach) } else { (reach, 1.0) };
            let n = f.n.conic_piece(a, b).ok_or_else(|| {
                ModifyError::NoSolution("the conic cannot be continued past that end".into())
            })?;
            let iv = if at_end {
                Interval::raw(1.0, reach)
            } else {
                Interval::raw(reach, 0.0)
            };
            (n, iv)
        }
        _ => {
            let to = if at_end {
                f.t1 + f.period()
            } else {
                f.t0 - f.period()
            };
            let n = f.n.extended(to).map_err(|e| {
                ModifyError::NoSolution(format!("the spline cannot be extended: {e}"))
            })?;
            let iv = if at_end {
                Interval::raw(f.t1, to)
            } else {
                Interval::raw(to, f.t0)
            };
            (n, iv)
        }
    };
    let mut skip = helpers(sk, f.id);
    skip.push(f.id);
    let end = f.at(from);
    let hit = curve_hits(sk, &skip, &Curve2::BSpline(ext.clone()), iv, tol)
        .into_iter()
        .filter(|h| !tol.pt2_eq(h.p, end) && (h.t - from).abs() > 1e-12)
        .min_by(|a, b| {
            (a.t - from)
                .abs()
                .total_cmp(&(b.t - from).abs())
                .then(a.other.cmp(&b.other))
        })
        .ok_or_else(|| {
            ModifyError::NoSolution("there is no curve in the way of the extension".into())
        })?;
    Ok(ExtendPlan {
        ext,
        at_end,
        from,
        hit,
    })
}

/// The stretch an extend of a spline or conic at `at` adds, as a polyline.
pub(crate) fn extend_preview(
    sk: &Sketch,
    f: &Free,
    at: Point2,
    tol: &Tolerance,
) -> ModifyResult<Vec<Point2>> {
    let plan = plan_extend(sk, f, at, tol)?;
    let (a, b) = (plan.from, plan.hit.t);
    let steps = 48;
    Ok((0..=steps)
        .map(|k| p2(plan.ext.eval(a + (b - a) * k as f64 / steps as f64)))
        .collect())
}

/// Extends a spline or conic (see [`super::extend`]).
pub(crate) fn extend(
    sk: &mut Sketch,
    f: &Free,
    at: Point2,
    tol: &Tolerance,
) -> ModifyResult<ModifyReport> {
    let plan = plan_extend(sk, f, at, tol)?;
    let th = plan.hit.t;
    let (a, b) = if plan.at_end { (f.t0, th) } else { (th, f.t1) };
    let geom = match f.kind {
        Kind::Control => {
            let mut n = plan.ext.trimmed(a, b);
            n.reparam(0.0, 1.0);
            Piece::Control(n)
        }
        Kind::Conic => piece(sk, f, a, b, tol)?,
        Kind::Fit => {
            let ext = plan.ext.clone();
            let target = move |t: f64| p2(ext.eval(t));
            Piece::Fit(fit_piece(sk, f, &target, a, b, tol))
        }
    };
    let mut ed = Edit::new(sk, *tol);
    let mut origin = Origin::of(ed.sk, f);
    let w = write_piece(
        &mut ed,
        f,
        Some(f.id),
        &geom,
        &mut origin.pool,
        (&origin.handles, &origin.curvature),
    );
    let new_end = if plan.at_end { w.last } else { w.first };
    ed.connect(new_end, &plan.hit);
    origin.finish(&mut ed, &[(w, plan.at_end, !plan.at_end)]);
    Ok(ed.finish())
}

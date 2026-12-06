//! Trim, extend and break.

use super::free::{self, Free};
use super::{Edit, End, Hit, ModifyError, ModifyReport, ModifyResult, Shape, hits, sketch_extent};
use crate::constraint::ConstraintKind;
use crate::entity::{Entity, EntityId, Sketch};
use cad_math::{Point2, Tolerance, wrap_tau};
use std::f64::consts::TAU;

/// Parameter of a pick on the curve, clamped to the curve (the nearer end
/// for a pick in the gap of an arc).
fn pick_param(shape: &Shape, at: Point2) -> f64 {
    let t = shape.param(at);
    match shape {
        Shape::Line { len, .. } => t.clamp(0.0, *len),
        Shape::Arc { sweep, .. } => {
            if t <= *sweep {
                t
            } else if t - *sweep < TAU - t {
                *sweep
            } else {
                0.0
            }
        }
        Shape::Circle { .. } => t,
    }
}

/// What a trim removes and keeps.
enum TrimKind {
    /// Nothing crosses the curve: it goes away.
    Delete,
    /// Keep the part from the cut to the end; the start moves to the cut.
    ShortenStart(Hit),
    /// Keep the part from the start to the cut; the end moves to the cut.
    ShortenEnd(Hit),
    /// Remove the part between two cuts and keep both ends.
    Split(Hit, Hit),
    /// A circle cut at two or more places: keep the arc from `upper`
    /// counter-clockwise round to `lower`.
    CircleArc { lower: Hit, upper: Hit },
}

struct TrimPlan {
    shape: Shape,
    kind: TrimKind,
}

impl TrimPlan {
    /// Parameter span that goes away, as `(from, to)` with `to >= from`
    /// (for a circle the span may run past a full turn).
    fn removed(&self) -> (f64, f64) {
        let (t0, t1) = self.shape.range();
        match &self.kind {
            TrimKind::Delete => (t0, t1),
            TrimKind::ShortenStart(hi) => (t0, hi.t),
            TrimKind::ShortenEnd(lo) => (lo.t, t1),
            TrimKind::Split(lo, hi) => (lo.t, hi.t),
            TrimKind::CircleArc { lower, upper } => {
                (lower.t, lower.t + wrap_tau(upper.t - lower.t))
            }
        }
    }
}

fn plan_trim(sk: &Sketch, entity: EntityId, at: Point2, tol: &Tolerance) -> ModifyResult<TrimPlan> {
    let shape = Shape::of(sk, entity)?;
    let (t0, t1) = shape.range();
    let tq = pick_param(&shape, at);
    let eps = tol.linear / shape.scale();
    let cuts = hits(sk, entity, &shape, t0, t1, tol);
    let kind = if let Shape::Circle { .. } = shape {
        if cuts.len() < 2 {
            TrimKind::Delete
        } else {
            let lower = cuts
                .iter()
                .rev()
                .find(|c| c.t <= tq)
                .copied()
                .unwrap_or(cuts[cuts.len() - 1]);
            let upper = cuts.iter().find(|c| c.t > tq).copied().unwrap_or(cuts[0]);
            TrimKind::CircleArc { lower, upper }
        }
    } else {
        let cuts: Vec<Hit> = cuts
            .into_iter()
            .filter(|h| h.t > t0 + eps && h.t < t1 - eps)
            .collect();
        let lower = cuts.iter().rev().find(|c| c.t <= tq).copied();
        let upper = cuts.iter().find(|c| c.t > tq).copied();
        match (lower, upper) {
            (None, None) => TrimKind::Delete,
            (None, Some(hi)) => TrimKind::ShortenStart(hi),
            (Some(lo), None) => TrimKind::ShortenEnd(lo),
            (Some(lo), Some(hi)) => TrimKind::Split(lo, hi),
        }
    };
    Ok(TrimPlan { shape, kind })
}

/// Points along the span `[from, to]` of a shape (lines need two).
fn sample_span(shape: &Shape, from: f64, to: f64) -> Vec<Point2> {
    let n = if shape.is_line() {
        1
    } else {
        // About every 5 degrees.
        (((to - from) / (TAU / 72.0)).ceil() as usize).max(1)
    };
    (0..=n)
        .map(|k| shape.at(from + (to - from) * k as f64 / n as f64))
        .collect()
}

/// The part of the curve a [`trim`] at `at` would remove, as a polyline (for
/// a hover highlight). Does not change the sketch.
pub fn trim_preview(
    sk: &Sketch,
    entity: EntityId,
    at: Point2,
    tol: &Tolerance,
) -> ModifyResult<Vec<Point2>> {
    if let Some(f) = Free::of(sk, entity) {
        return Ok(free::trim_preview(sk, &f?, at, tol));
    }
    let plan = plan_trim(sk, entity, at, tol)?;
    let (from, to) = plan.removed();
    Ok(sample_span(&plan.shape, from, to))
}

/// Removes the part of a line, arc or circle between the nearest
/// intersections with other curves on either side of `at`.
///
/// * A curve nothing crosses is deleted.
/// * A cut near one end shortens the curve; its new end is tied to the
///   cutting curve (`Coincident` with the end of the cutter at a
///   T-junction, else `PointOnCurve`).
/// * A cut in the middle splits the curve in two: the original entity keeps
///   the part holding the start, a new entity holds the other part and a
///   `Collinear` constraint (lines) or `Equal` radius constraint (arcs)
///   keeps the parts on the same carrier.
/// * A circle cut at two or more places becomes one arc (the same entity id,
///   so its radius, tangent and concentric constraints stay). A circle with
///   fewer than two cuts is deleted.
///
/// The report lists the shortened curve under `modified` and a split-off
/// part under `created`.
pub fn trim(
    sk: &mut Sketch,
    entity: EntityId,
    at: Point2,
    tol: &Tolerance,
) -> ModifyResult<ModifyReport> {
    if let Some(f) = Free::of(sk, entity) {
        return free::trim(sk, &f?, at, tol);
    }
    let plan = plan_trim(sk, entity, at, tol)?;
    let mut ed = Edit::new(sk, *tol);
    match plan.kind {
        TrimKind::Delete => ed.remove_curve(entity),
        TrimKind::ShortenStart(hi) => {
            let np = ed.retarget_end(entity, End::Start, hi.p);
            ed.drop_extent_constraints(entity);
            ed.connect(np, &hi);
        }
        TrimKind::ShortenEnd(lo) => {
            let np = ed.retarget_end(entity, End::End, lo.p);
            ed.drop_extent_constraints(entity);
            ed.connect(np, &lo);
        }
        TrimKind::Split(lo, hi) => {
            let split = split_at(&mut ed, entity, &plan.shape, lo.p, hi.p, true)?;
            ed.connect(split.first_end, &lo);
            ed.connect(split.second_start, &hi);
        }
        TrimKind::CircleArc { lower, upper } => {
            let Some(Entity::Circle { center, .. }) = ed.sk.entities.get(&entity).cloned() else {
                return Err(ModifyError::UnknownEntity(entity));
            };
            let ps = ed.add_point(upper.p);
            let pe = ed.add_point(lower.p);
            ed.sk.entities.insert(
                entity,
                Entity::Arc {
                    center,
                    start: ps,
                    end: pe,
                },
            );
            ed.modified.push(entity);
            ed.connect(ps, &upper);
            ed.connect(pe, &lower);
        }
    }
    Ok(ed.finish())
}

/// The two parts of a split curve.
struct Split {
    /// End point of the first part (the original entity).
    first_end: EntityId,
    /// Start point of the second part (the new entity).
    second_start: EntityId,
}

/// Splits a line or arc into `[start, a]` (the original entity) and
/// `[b, end]` (a new entity); `a == b` splits without a gap. The end of the
/// first part and the start of the second part are fresh points. With
/// `link`, a constraint keeps the parts on one carrier (`Collinear` for
/// lines, `Equal` radius for arcs; both arcs share the centre point).
fn split_at(
    ed: &mut Edit,
    entity: EntityId,
    shape: &Shape,
    a: Point2,
    b: Point2,
    link: bool,
) -> ModifyResult<Split> {
    let unsupported = || ModifyError::Unsupported("only lines and arcs can be split".into());
    let (_, e_pt) = ed.sk.endpoints(entity).ok_or_else(unsupported)?;
    let ent = ed
        .sk
        .entities
        .get(&entity)
        .cloned()
        .ok_or(ModifyError::UnknownEntity(entity))?;
    let n2 = ed.add_point(b);
    let second = match ent {
        Entity::Line { .. } => ed.add_curve(Entity::Line {
            start: n2,
            end: e_pt,
        }),
        Entity::Arc { center, .. } => ed.add_curve(Entity::Arc {
            center,
            start: n2,
            end: e_pt,
        }),
        _ => return Err(unsupported()),
    };
    ed.copy_construction(entity, second);
    // The old end point now belongs to `second`, so this gives the first
    // part a fresh end point.
    let first_end = ed.retarget_end(entity, End::End, a);
    ed.drop_extent_constraints(entity);
    if link {
        ed.constrain(if shape.is_line() {
            ConstraintKind::Collinear(entity, second)
        } else {
            ConstraintKind::Equal(entity, second)
        });
    }
    Ok(Split {
        first_end,
        second_start: n2,
    })
}

/// Where an extension ends.
struct ExtendPlan {
    shape: Shape,
    which: End,
    /// Parameter of the end that grows.
    from: f64,
    hit: Hit,
}

fn plan_extend(
    sk: &Sketch,
    entity: EntityId,
    at: Point2,
    tol: &Tolerance,
) -> ModifyResult<ExtendPlan> {
    let shape = Shape::of(sk, entity)?;
    if matches!(shape, Shape::Circle { .. }) {
        return Err(ModifyError::Unsupported(
            "a full circle has no end to extend".into(),
        ));
    }
    let (t0, t1) = shape.range();
    let which = if at.distance_squared(shape.at(t0)) <= at.distance_squared(shape.at(t1)) {
        End::Start
    } else {
        End::End
    };
    let eps = tol.linear / shape.scale();
    let reach = 4.0 * (sketch_extent(sk) + t1) + 1.0;
    let (lo, hi, from) = match (&shape, which) {
        (Shape::Line { .. }, End::End) => (t1, t1 + reach, t1),
        (Shape::Line { .. }, End::Start) => (t0 - reach, t0, t0),
        (_, End::End) => (t1, TAU - eps, t1),
        (_, End::Start) => (t1 - TAU + eps, t0, t0),
    };
    let hit = hits(sk, entity, &shape, lo, hi, tol)
        .into_iter()
        .filter(|h| (h.t - from).abs() > eps)
        .min_by(|a, b| {
            (a.t - from)
                .abs()
                .partial_cmp(&(b.t - from).abs())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.other.cmp(&b.other))
        })
        .ok_or_else(|| {
            ModifyError::NoSolution("there is no curve in the way of the extension".into())
        })?;
    Ok(ExtendPlan {
        shape,
        which,
        from,
        hit,
    })
}

/// The stretch of curve an [`extend`] at `at` would add, as a polyline (for a
/// hover highlight). Does not change the sketch.
pub fn extend_preview(
    sk: &Sketch,
    entity: EntityId,
    at: Point2,
    tol: &Tolerance,
) -> ModifyResult<Vec<Point2>> {
    if let Some(f) = Free::of(sk, entity) {
        return free::extend_preview(sk, &f?, at, tol);
    }
    let plan = plan_extend(sk, entity, at, tol)?;
    let (from, to) = if plan.hit.t >= plan.from {
        (plan.from, plan.hit.t)
    } else {
        (plan.hit.t, plan.from)
    };
    Ok(sample_span(&plan.shape, from, to))
}

/// Extends the end of a line or arc nearest to `at` to the nearest curve it
/// would meet. The end point is tied to that curve.
pub fn extend(
    sk: &mut Sketch,
    entity: EntityId,
    at: Point2,
    tol: &Tolerance,
) -> ModifyResult<ModifyReport> {
    if let Some(f) = Free::of(sk, entity) {
        return free::extend(sk, &f?, at, tol);
    }
    let plan = plan_extend(sk, entity, at, tol)?;
    let mut ed = Edit::new(sk, *tol);
    let np = ed.retarget_end(entity, plan.which, plan.hit.p);
    ed.drop_extent_constraints(entity);
    ed.connect(np, &plan.hit);
    Ok(ed.finish())
}

/// Splits a line, arc or circle at `at` (snapped to the curve) into two
/// entities joined by a `Coincident` constraint at the break point.
///
/// A line or arc must be broken strictly inside; the original entity keeps
/// the part with the start, and lines also get a `Collinear` constraint so
/// the parts stay on one line. Breaking a circle needs two points: `at` and
/// `at2`, which defaults to the diametrically opposite point; the circle
/// entity becomes the arc from `at` counter-clockwise to `at2` and a new arc
/// covers the rest. Both arcs keep the centre point.
pub fn break_curve(
    sk: &mut Sketch,
    entity: EntityId,
    at: Point2,
    at2: Option<Point2>,
    tol: &Tolerance,
) -> ModifyResult<ModifyReport> {
    if let Some(f) = Free::of(sk, entity) {
        return free::break_free(sk, &f?, at, at2, tol);
    }
    let shape = Shape::of(sk, entity)?;
    let eps = tol.linear / shape.scale();
    let mut ed = Edit::new(sk, *tol);
    if let Shape::Circle { .. } = shape {
        let t_a = shape.param(at);
        let t_b = match at2 {
            Some(p) => shape.param(p),
            None => wrap_tau(t_a + TAU / 2.0),
        };
        let sep = wrap_tau(t_b - t_a);
        if sep <= eps || sep >= TAU - eps {
            return Err(ModifyError::Invalid(
                "the two break points of a circle must differ".into(),
            ));
        }
        let (pa, pb) = (shape.at(t_a), shape.at(t_b));
        let Some(Entity::Circle { center, .. }) = ed.sk.entities.get(&entity).cloned() else {
            return Err(ModifyError::UnknownEntity(entity));
        };
        // Arc 1 (the circle entity): at -> at2, arc 2 (new): at2 -> at.
        let (a1s, a1e) = (ed.add_point(pa), ed.add_point(pb));
        let (a2s, a2e) = (ed.add_point(pb), ed.add_point(pa));
        ed.sk.entities.insert(
            entity,
            Entity::Arc {
                center,
                start: a1s,
                end: a1e,
            },
        );
        ed.modified.push(entity);
        let second = ed.add_curve(Entity::Arc {
            center,
            start: a2s,
            end: a2e,
        });
        ed.copy_construction(entity, second);
        ed.constrain(ConstraintKind::Coincident(a1e, a2s));
        ed.constrain(ConstraintKind::Coincident(a2e, a1s));
        return Ok(ed.finish());
    }
    let (t0, t1) = shape.range();
    let t = pick_param(&shape, at);
    if t <= t0 + eps || t >= t1 - eps {
        return Err(ModifyError::NoSolution(
            "the break point must lie inside the curve, not at one of its ends".into(),
        ));
    }
    let p = shape.at(t);
    // Arcs need no equal-radius constraint: the coincident break point
    // already chains their radii together.
    let split = split_at(&mut ed, entity, &shape, p, p, shape.is_line())?;
    ed.constrain(ConstraintKind::Coincident(
        split.first_end,
        split.second_start,
    ));
    Ok(ed.finish())
}

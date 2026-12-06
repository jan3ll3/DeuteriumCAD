//! Sketch fillet: a tangent arc between two lines or arcs.

use super::{Edit, End, ModifyError, ModifyReport, ModifyResult, Shape};
use crate::constraint::{ConstraintId, ConstraintKind};
use crate::entity::{Entity, EntityId, Sketch};
use cad_geom::curve2::{Circle2, Line2};
use cad_geom::intersect2::{CircleCircle2, LineLine2, circle_circle, line_circle, line_line};
use cad_math::{Point2, Tolerance};
use std::f64::consts::TAU;

/// Result of [`fillet`].
#[derive(Clone, Debug, PartialEq)]
pub struct FilletResult {
    /// The new fillet arc.
    pub arc: EntityId,
    /// Centre of the fillet arc.
    pub center: Point2,
    /// Tangent points on the first and second curve.
    pub tangent_points: [Point2; 2],
    /// The `Radius` dimension of the arc.
    pub radius_constraint: ConstraintId,
    /// The point left at the old sharp corner when dimensions or other
    /// geometry were tied to it (a "virtual sharp": it stays on both
    /// curves, and the lengths of the filleted lines are measured to it).
    pub virtual_sharp: Option<EntityId>,
    /// Everything that changed.
    pub report: ModifyReport,
}

/// Where the centre of a fillet circle of radius `r` can lie relative to a
/// curve: on a parallel line, or on a concentric circle.
#[derive(Clone, Copy)]
pub(super) enum Locus {
    Line(Line2),
    Circle(Circle2),
}

fn loci(shape: &Shape, r: f64, tol: &Tolerance) -> Vec<Locus> {
    match shape {
        Shape::Line { a, dir, .. } => {
            let n = dir.perp() * r;
            vec![
                Locus::Line(Line2 {
                    origin: *a + n,
                    dir: *dir,
                }),
                Locus::Line(Line2 {
                    origin: *a - n,
                    dir: *dir,
                }),
            ]
        }
        Shape::Arc { c, r: rr, .. } | Shape::Circle { c, r: rr } => {
            // Outside tangent, and inside tangent when the circles are not
            // the same size.
            let mut v = vec![Locus::Circle(Circle2::new(*c, *rr + r))];
            let inner = (*rr - r).abs();
            if inner > tol.linear {
                v.push(Locus::Circle(Circle2::new(*c, inner)));
            }
            v
        }
    }
}

pub(super) fn locus_points(a: &Locus, b: &Locus, tol: &Tolerance) -> Vec<Point2> {
    match (a, b) {
        (Locus::Line(x), Locus::Line(y)) => match line_line(x, y, tol) {
            LineLine2::Point(h) => vec![h.p],
            _ => vec![],
        },
        (Locus::Line(l), Locus::Circle(c)) | (Locus::Circle(c), Locus::Line(l)) => {
            line_circle(l, c, tol).into_iter().map(|h| h.p).collect()
        }
        (Locus::Circle(x), Locus::Circle(y)) => match circle_circle(x, y, tol) {
            CircleCircle2::Points(v) => v.into_iter().map(|h| h.p).collect(),
            _ => vec![],
        },
    }
}

/// What happens to one curve for a candidate fillet.
#[derive(Clone, Copy, Debug)]
struct EndPlan {
    /// The end that moves to the tangent point.
    which: End,
    /// The tangent point.
    point: Point2,
    /// Parameter range of the curve afterwards.
    range: (f64, f64),
    /// Length by which the end moves.
    amount: f64,
    /// Does the curve have to grow (rather than shrink) to reach the point?
    extends: bool,
}

/// Plans the new extent of a line or arc whose part on the side `keep`
/// (`+1`: towards larger parameters) of the tangent point `tp` survives.
fn plan_end(shape: &Shape, tp: Point2, keep: i8, tol: &Tolerance) -> Option<EndPlan> {
    let eps = tol.linear / shape.scale();
    let t = shape.param(tp);
    match shape {
        Shape::Line { len, .. } => {
            if keep > 0 {
                if t >= *len - eps {
                    return None;
                }
                Some(EndPlan {
                    which: End::Start,
                    point: tp,
                    range: (t, *len),
                    amount: t.abs(),
                    extends: t < -eps,
                })
            } else {
                if t <= eps {
                    return None;
                }
                Some(EndPlan {
                    which: End::End,
                    point: tp,
                    range: (0.0, t),
                    amount: (t - len).abs(),
                    extends: t > *len + eps,
                })
            }
        }
        Shape::Arc { r, sweep, .. } => {
            let s = *sweep;
            let t = if t > TAU - eps { 0.0 } else { t };
            let inside = t <= s + eps;
            if keep > 0 {
                if inside {
                    if s - t <= eps {
                        return None;
                    }
                    Some(EndPlan {
                        which: End::Start,
                        point: tp,
                        range: (t, s),
                        amount: t * r,
                        extends: false,
                    })
                } else {
                    Some(EndPlan {
                        which: End::Start,
                        point: tp,
                        range: (t - TAU, s),
                        amount: (TAU - t) * r,
                        extends: true,
                    })
                }
            } else {
                if inside && t <= eps {
                    return None;
                }
                Some(EndPlan {
                    which: End::End,
                    point: tp,
                    range: (0.0, t),
                    amount: (t - s).abs() * r,
                    extends: !inside,
                })
            }
        }
        Shape::Circle { .. } => None,
    }
}

/// A possible fillet.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    center: Point2,
    /// Plans for the first and second curve.
    ends: [EndPlan; 2],
    /// Does the fillet arc run counter-clockwise from the first tangent
    /// point to the second?
    ccw: bool,
    /// Number of curves that grow.
    grow: usize,
    /// Total length moved.
    cost: f64,
    /// Distance of the picks from the surviving curves.
    penalty: f64,
}

fn candidate(
    shapes: &[Shape; 2],
    center: Point2,
    r: f64,
    picks: &[Point2],
    tol: &Tolerance,
) -> Option<Candidate> {
    let ta = shapes[0].touch_point(center, r)?;
    let tb = shapes[1].touch_point(center, r)?;
    let (ra, rb) = (ta - center, tb - center);
    let cross = ra.perp_dot(rb);
    // Tangent points on top of each other (or opposite): no unique fillet arc.
    if cross.abs() <= 1e-9 * r * r {
        return None;
    }
    let ccw = cross > 0.0;
    let sense = if ccw { 1.0 } else { -1.0 };
    // Direction of travel along the arc from `ta` to `tb`. The first curve
    // continues the way the arc came from, the second the way it goes on.
    let travel_a = ra.perp() * (sense / r);
    let travel_b = rb.perp() * (sense / r);
    let keep_a = if (-travel_a).dot(shapes[0].tangent(shapes[0].param(ta))) > 0.0 {
        1
    } else {
        -1
    };
    let keep_b = if travel_b.dot(shapes[1].tangent(shapes[1].param(tb))) > 0.0 {
        1
    } else {
        -1
    };
    let plan_a = plan_end(&shapes[0], ta, keep_a, tol)?;
    let plan_b = plan_end(&shapes[1], tb, keep_b, tol)?;
    let dist = |i: usize, plan: &EndPlan, p: Point2| {
        shapes[i].distance_to_range(plan.range.0, plan.range.1, p)
    };
    let penalty = match picks {
        [] => 0.0,
        [p] => dist(0, &plan_a, *p) + dist(1, &plan_b, *p),
        [p, q, ..] => dist(0, &plan_a, *p) + dist(1, &plan_b, *q),
    };
    Some(Candidate {
        center,
        ends: [plan_a, plan_b],
        ccw,
        grow: usize::from(plan_a.extends) + usize::from(plan_b.extends),
        cost: plan_a.amount + plan_b.amount,
        penalty,
    })
}

fn better(x: &Candidate, y: &Candidate, tol: &Tolerance) -> bool {
    if x.grow != y.grow {
        return x.grow < y.grow;
    }
    if (x.penalty - y.penalty).abs() > tol.linear {
        return x.penalty < y.penalty;
    }
    if (x.cost - y.cost).abs() > tol.linear {
        return x.cost < y.cost;
    }
    false
}

/// Pairs of ends (of the first and second curve) that sit on the same point.
fn joints(sk: &Sketch, a: EntityId, b: EntityId, tol: &Tolerance) -> Vec<(End, End)> {
    let ends = |id: EntityId| -> Option<[(End, Point2); 2]> {
        let (s, e) = sk.endpoints(id)?;
        Some([
            (End::Start, sk.point(s).ok()?),
            (End::End, sk.point(e).ok()?),
        ])
    };
    let (Some(ea), Some(eb)) = (ends(a), ends(b)) else {
        return vec![];
    };
    let mut out = Vec::new();
    for (wa, pa) in ea {
        for (wb, pb) in eb {
            if tol.pt2_eq(pa, pb) {
                out.push((wa, wb));
            }
        }
    }
    out
}

/// Lines and arcs having an end point at the position of the point entity
/// `corner` (in creation order). A corner fillet needs exactly two.
pub fn corner_curves(
    sk: &Sketch,
    corner: EntityId,
    tol: &Tolerance,
) -> ModifyResult<Vec<EntityId>> {
    let at = super::point_of(sk, corner)?;
    Ok(sk
        .curves()
        .filter(|id| {
            sk.endpoints(*id).is_some_and(|(s, e)| {
                [s, e]
                    .into_iter()
                    .any(|p| sk.point(p).is_ok_and(|pos| tol.pt2_eq(pos, at)))
            })
        })
        .collect())
}

/// Inserts a tangent arc of radius `radius` between two lines or arcs.
///
/// The curves are trimmed (or, when they do not reach each other, extended)
/// to the tangent points. Which of the possible fillets is made:
///
/// * When the curves share an end point, the fillet at that corner.
/// * Otherwise the one that needs the least extension, and among those the
///   one nearest to the `picks`: one point per curve (points on or near the
///   part of each curve to keep), or a single point near the wanted corner.
///   Without picks the one that removes the least material.
///
/// The fillet arc is the shorter arc between the tangent points (less than a
/// half turn); hairpin turns are not filleted.
///
/// Constraints added: `Coincident` at both junctions, `Tangent` to both
/// curves and a `Radius` dimension on the arc. Constraints that pinned the
/// moved ends (and `Midpoint` and equal-length constraints of the shortened
/// lines) are dropped. When the filleted ends sat on the old sharp corner and
/// something depends on it (dimensions on the corner point, other curves,
/// the `Length` of a filleted line), the corner point stays as a *virtual
/// sharp*: it is kept on both curves, and a `Length` becomes the `Distance`
/// from the far end of the line to it, so the sketch keeps its dimensions.
pub fn fillet(
    sk: &mut Sketch,
    a: EntityId,
    b: EntityId,
    radius: f64,
    picks: &[Point2],
    tol: &Tolerance,
) -> ModifyResult<FilletResult> {
    if a == b {
        return Err(ModifyError::Invalid(
            "a fillet needs two different curves".into(),
        ));
    }
    if !radius.is_finite() || radius <= tol.linear {
        return Err(ModifyError::Invalid(
            "the fillet radius must be positive".into(),
        ));
    }
    let shapes = [Shape::of(sk, a)?, Shape::of(sk, b)?];
    for (id, s) in [a, b].into_iter().zip(&shapes) {
        if matches!(s, Shape::Circle { .. }) {
            return Err(ModifyError::Unsupported(format!(
                "entity {} is a full circle; fillets need lines or arcs",
                id.0
            )));
        }
    }

    let mut centers: Vec<Point2> = Vec::new();
    for x in loci(&shapes[0], radius, tol) {
        for y in loci(&shapes[1], radius, tol) {
            for p in locus_points(&x, &y, tol) {
                if !centers.iter().any(|c| tol.pt2_eq(*c, p)) {
                    centers.push(p);
                }
            }
        }
    }
    let corners = joints(sk, a, b, tol);
    let mut best: Option<Candidate> = None;
    let mut found_any = false;
    for c in centers {
        let Some(cand) = candidate(&shapes, c, radius, picks, tol) else {
            continue;
        };
        found_any = true;
        if !corners.is_empty() {
            // Curves that meet get the fillet at their corner.
            let [pa, pb] = &cand.ends;
            if cand.grow > 0 || !corners.contains(&(pa.which, pb.which)) {
                continue;
            }
        }
        if best.is_none_or(|b| better(&cand, &b, tol)) {
            best = Some(cand);
        }
    }
    let Some(best) = best else {
        return Err(ModifyError::NoSolution(
            if found_any || !corners.is_empty() {
                format!(
                    "a fillet of radius {radius} does not fit: the radius is too large for the \
                 curves"
                )
            } else {
                "no fillet exists between these curves (are they parallel or concentric?)".into()
            },
        ));
    };

    let plans = best.ends;
    let curves = [a, b];
    let [plan_a, plan_b] = plans;
    // Ends that sit on the sharp corner of the two carriers stay behind as a
    // "virtual sharp" when something else is tied to them; the curves get
    // fresh end points at the tangent points. Other ends simply move.
    let sharp_points = locus_points(&locus_of(&shapes[0]), &locus_of(&shapes[1]), tol);
    let mut ed = Edit::new(sk, *tol);
    let mut old_ends = [curves[0]; 2];
    let mut sharp = [false; 2];
    for i in 0..2 {
        let (s, e) = ed
            .sk
            .endpoints(curves[i])
            .ok_or(ModifyError::UnknownEntity(curves[i]))?;
        old_ends[i] = if plans[i].which == End::Start { s } else { e };
        let pos = super::point_of(ed.sk, old_ends[i])?;
        sharp[i] = sharp_points.iter().any(|x| tol.pt2_eq(*x, pos));
    }
    let mut new_ends = [curves[0]; 2];
    for i in 0..2 {
        new_ends[i] = if sharp[i] {
            ed.replace_end(curves[i], plans[i].which, plans[i].point)
        } else {
            ed.retarget_end(curves[i], plans[i].which, plans[i].point)
        };
    }
    let virtual_sharp = match sharp.iter().position(|s| *s) {
        Some(i) => keep_virtual_sharp(
            &mut ed,
            &curves,
            &sharp,
            &[plans[0].which, plans[1].which],
            &old_ends,
            old_ends[i],
            false,
        ),
        None => None,
    };
    ed.drop_extent_constraints(a);
    ed.drop_extent_constraints(b);

    let c_pt = ed.add_point(best.center);
    let fa = ed.add_point(plan_a.point);
    let fb = ed.add_point(plan_b.point);
    let (start, end) = if best.ccw { (fa, fb) } else { (fb, fa) };
    let arc = ed.add_curve(Entity::Arc {
        center: c_pt,
        start,
        end,
    });
    ed.constrain(ConstraintKind::Coincident(fa, new_ends[0]));
    ed.constrain(ConstraintKind::Coincident(fb, new_ends[1]));
    for (curve, shape) in curves.into_iter().zip(&shapes) {
        // Tangent circles are solved with the larger one first.
        match shape {
            Shape::Arc { r, .. } if *r < radius => {
                ed.constrain(ConstraintKind::Tangent(arc, curve));
            }
            _ => {
                ed.constrain(ConstraintKind::Tangent(curve, arc));
            }
        }
    }
    let radius_constraint = ed.constrain(ConstraintKind::Radius(arc, radius));
    let report = ed.finish();
    Ok(FilletResult {
        arc,
        center: best.center,
        tangent_points: [plan_a.point, plan_b.point],
        radius_constraint,
        virtual_sharp,
        report,
    })
}

/// The carrier of a line or arc as a locus for intersection.
fn locus_of(shape: &Shape) -> Locus {
    match shape {
        Shape::Line { a, dir, .. } => Locus::Line(Line2 {
            origin: *a,
            dir: *dir,
        }),
        Shape::Arc { c, r, .. } | Shape::Circle { c, r } => Locus::Circle(Circle2::new(*c, *r)),
    }
}

/// Keeps the old corner point `s_pt` as the "virtual sharp" of a fillet when
/// anything depends on it: constraints on it, other curves ending there, or
/// the lengths of the filleted lines (which become distances from their far
/// ends to the sharp). The point is tied to the carrier of each filleted
/// curve so it stays at their intersection. When nothing depends on it, it
/// is removed unless `always` asks to keep it (a chamfer measures its
/// distances from it). Returns the point when it stays.
pub(super) fn keep_virtual_sharp(
    ed: &mut Edit,
    curves: &[EntityId; 2],
    sharp: &[bool; 2],
    which: &[End; 2],
    old_ends: &[EntityId; 2],
    s_pt: EntityId,
    always: bool,
) -> Option<EntityId> {
    // A second end that sat on the same corner in a point of its own is
    // folded into the sharp when no other curve needs it.
    for i in 0..2 {
        if sharp[i] && old_ends[i] != s_pt && !ed.used_by_curve(old_ends[i]) {
            ed.merge_point(old_ends[i], s_pt);
        }
    }
    // Lengths of the lines that lost their sharp end.
    let lengths: Vec<(ConstraintId, usize, f64)> = ed
        .sk
        .constraints
        .iter()
        .filter_map(|(id, c)| match c.kind {
            ConstraintKind::Length(l, d) => (0..2)
                .find(|&i| sharp[i] && curves[i] == l)
                .map(|i| (*id, i, d)),
            _ => None,
        })
        .collect();
    if !always && lengths.is_empty() && !ed.used_by_curve(s_pt) && !ed.has_constraints_on(s_pt) {
        ed.sk.entities.shift_remove(&s_pt);
        ed.sk.meta.shift_remove(&s_pt);
        return None;
    }
    if !ed.used_by_curve(s_pt) {
        ed.sk.set_construction(s_pt, true);
    }
    for i in 0..2 {
        if sharp[i] {
            ed.constrain(ConstraintKind::PointOnCurve(s_pt, curves[i]));
        }
    }
    for (old, i, len) in lengths {
        let Some((s, e)) = ed.sk.endpoints(curves[i]) else {
            continue;
        };
        // The end that was not replaced.
        let far = if which[i] == End::Start { e } else { s };
        let state = ed
            .sk
            .constraints
            .get(&old)
            .map(|c| (c.suppressed, c.driven));
        ed.sk.remove_constraint(old);
        let new = ed.constrain(ConstraintKind::Distance(far, s_pt, len));
        // The replacement keeps the state of the length it stands for (a
        // driven length stays a reference dimension).
        if let (Some((suppressed, driven)), Some(c)) = (state, ed.sk.constraints.get_mut(&new)) {
            c.suppressed = suppressed;
            c.driven = driven;
        }
        ed.replaced.push((old, new));
    }
    Some(s_pt)
}

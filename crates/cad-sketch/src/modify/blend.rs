//! Blend Curve: a control point spline that joins the
//! ends of two curves with tangent (G1) or curvature (G2) continuity.
//!
//! The blend runs from an end of the first curve to an end of the second.
//! Its first and last control points sit on those ends and are tied to them
//! by `Coincident` constraints; the next control points lie on the curves'
//! end tangents, continuing each curve beyond its end. A tangent blend is a
//! cubic held by two `Tangent` constraints. A curvature blend is a quintic
//! whose third control point from each end also matches the curvature of
//! the curve it leaves (for a clamped Bézier of degree `p` the curvature
//! vector at the start is `(p − 1)/p · (P2 − P1)⊥ / |P1 − P0|²`), held by two
//! `Curvature` constraints (which include the tangency). The source curves
//! are not trimmed.

use super::{Edit, ModifyError, ModifyReport, ModifyResult};
use crate::constraint::{ConstraintId, ConstraintKind};
use crate::entity::{Entity, EntityId, Sketch};
use cad_geom::Curve2;
use cad_math::{Point2, Tolerance, Vec2};

/// Continuity of a blend where it meets the curves it joins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Continuity {
    /// Tangent Blend Curve (G1): a cubic, tangent to both curves.
    #[default]
    Tangent,
    /// Curvature Blend Curve (G2): a quintic with the curves' curvature at
    /// both joints.
    Curvature,
}

impl Continuity {
    /// Degree of the blend spline.
    pub fn degree(self) -> usize {
        match self {
            Continuity::Tangent => 3,
            Continuity::Curvature => 5,
        }
    }

    /// `"g1"` or `"g2"`, as the command calls them.
    pub fn arg(self) -> &'static str {
        match self {
            Continuity::Tangent => "g1",
            Continuity::Curvature => "g2",
        }
    }
}

/// What [`blend`] made.
#[derive(Clone, Debug, PartialEq)]
pub struct BlendResult {
    /// The blend spline.
    pub spline: EntityId,
    /// Its control points, from the first curve to the second.
    pub control_points: Vec<EntityId>,
    /// The ends of the two curves the blend joins.
    pub joined: [EntityId; 2],
    /// The constraints at the joints: the two coincidences, then a tangent
    /// or curvature constraint per curve.
    pub joints: Vec<ConstraintId>,
    /// Everything that changed.
    pub report: ModifyReport,
}

/// Can a blend start or end on this curve? An open line, arc, conic or
/// control point spline. Fit point splines cannot yet: their end curvature
/// depends on every fit point, which the solver does not relate to the
/// blend.
pub fn blendable(sk: &Sketch, id: EntityId) -> bool {
    check_curve(sk, id).is_ok()
}

fn check_curve(sk: &Sketch, id: EntityId) -> ModifyResult<()> {
    match sk.entities.get(&id) {
        None => Err(ModifyError::UnknownEntity(id)),
        Some(Entity::Line { .. } | Entity::Arc { .. } | Entity::Conic { .. }) => Ok(()),
        Some(Entity::Spline {
            fit: false,
            closed: false,
            ..
        }) => Ok(()),
        Some(Entity::Spline { closed: true, .. }) => Err(ModifyError::Unsupported(
            "a closed spline has no end to blend from".into(),
        )),
        Some(Entity::Spline { fit: true, .. }) => Err(ModifyError::Unsupported(
            "a blend cannot join a fit point spline yet (its end curvature depends on all its \
             points); use a control point spline"
                .into(),
        )),
        Some(Entity::Point { .. }) => Err(ModifyError::Unsupported(format!(
            "entity {} is a point; a blend joins the ends of two curves",
            id.0
        ))),
        Some(other) => Err(ModifyError::Unsupported(format!(
            "a blend joins the ends of open curves (lines, arcs, conics, control point \
             splines); a {} has none",
            other.kind_name().to_ascii_lowercase()
        ))),
    }
}

/// The end of `curve` (a line, arc, conic or open spline) nearest to `near`.
pub fn nearest_curve_end(sk: &Sketch, curve: EntityId, near: Point2) -> Option<EntityId> {
    let (a, b) = sk.curve_ends(curve)?;
    let (pa, pb) = (sk.point(a).ok()?, sk.point(b).ok()?);
    Some(if pa.distance_squared(near) <= pb.distance_squared(near) {
        a
    } else {
        b
    })
}

/// The ends a blend between `a` and `b` joins when no picks say which: one
/// end of each, the pair closest together (ties go to the earlier ends).
pub fn closest_ends(sk: &Sketch, a: EntityId, b: EntityId) -> Option<(EntityId, EntityId)> {
    let (a0, a1) = sk.curve_ends(a)?;
    let (b0, b1) = sk.curve_ends(b)?;
    let mut best: Option<(f64, EntityId, EntityId)> = None;
    for pa in [a0, a1] {
        for pb in [b0, b1] {
            let d = sk.point(pa).ok()?.distance(sk.point(pb).ok()?);
            if best.is_none_or(|(bd, _, _)| d < bd) {
                best = Some((d, pa, pb));
            }
        }
    }
    best.map(|(_, pa, pb)| (pa, pb))
}

/// A curve at one of its ends: the position, the unit tangent that
/// continues the curve beyond the end, and the curvature vector there
/// (towards the centre of curvature, length 1/R; zero for a line).
pub(crate) fn end_state(
    sk: &Sketch,
    curve: EntityId,
    end: EntityId,
) -> ModifyResult<(Point2, Vec2, Vec2)> {
    let (first, last) = sk
        .curve_ends(curve)
        .ok_or_else(|| ModifyError::Unsupported("the curve has no ends".into()))?;
    if end != first && end != last {
        return Err(ModifyError::Invalid(format!(
            "point {} is not an end of curve {}",
            end.0, curve.0
        )));
    }
    let g = sk
        .curve(curve)
        .ok_or_else(|| ModifyError::Invalid(format!("curve {} is degenerate", curve.0)))?;
    let at_start = end == first;
    let t = if at_start {
        g.interval.t0
    } else {
        g.interval.t1
    };
    let p = sk.point(end).map_err(|_| ModifyError::UnknownEntity(end))?;
    let deriv = g.curve.deriv(t);
    let tangent = deriv.try_normalize().ok_or_else(|| {
        ModifyError::Invalid(format!("curve {} has no direction at its end", curve.0))
    })?;
    let out = if at_start { -tangent } else { tangent };
    let k = match &g.curve {
        Curve2::Circle(c) => (c.center - p) / (c.radius * c.radius),
        Curve2::BSpline(n) => {
            let d = n.derivs(t, 2);
            let (d1, d2) = (d[1].truncate(), d[2].truncate());
            (d2 - tangent * d2.dot(tangent)) / d1.length_squared()
        }
        _ => Vec2::ZERO,
    };
    Ok((p, out, k))
}

/// The control points of a blend from `a` (position, outward tangent,
/// curvature vector) to `b`. Each end leaves along the outward tangent of
/// its curve, a fifth (quintic) or a third (cubic) of the chord away; a
/// quintic's third point bends it with the curve's curvature, and a strong
/// curvature shortens the leg so the bend stays within the leg's length.
fn control_points(
    a: (Point2, Vec2, Vec2),
    b: (Point2, Vec2, Vec2),
    continuity: Continuity,
) -> Vec<Point2> {
    let chord = a.0.distance(b.0);
    match continuity {
        Continuity::Tangent => {
            let d = chord / 3.0;
            vec![a.0, a.0 + a.1 * d, b.0 + b.1 * d, b.0]
        }
        Continuity::Curvature => {
            let leg = |k: Vec2| {
                let d = chord / 5.0;
                let kl = k.length();
                if kl > 0.0 { d.min(0.8 / kl) } else { d }
            };
            // (p − 1)/p · (P2 − P1)⊥ / |P1 − P0|² = K with p = 5: the third
            // point is 2d along the tangent and 5/4·d²·K off it.
            let bend = |(p, t, k): (Point2, Vec2, Vec2), d: f64| {
                [p, p + t * d, p + t * (2.0 * d) + k * (1.25 * d * d)]
            };
            let (da, db) = (leg(a.2), leg(b.2));
            let [a0, a1, a2] = bend(a, da);
            let [b0, b1, b2] = bend(b, db);
            vec![a0, a1, a2, b2, b1, b0]
        }
    }
}

/// [`blend`] with the ends chosen the way the Blend Curve tool picks them:
/// the end of each curve nearest to its pick, or, without picks, the two
/// ends (one of each curve) closest to each other.
pub fn blend_picked(
    sk: &mut Sketch,
    a: EntityId,
    b: EntityId,
    picks: Option<[Point2; 2]>,
    continuity: Continuity,
    tol: &Tolerance,
) -> ModifyResult<BlendResult> {
    check_curve(sk, a)?;
    check_curve(sk, b)?;
    if a == b {
        return Err(ModifyError::Invalid(
            "pick two different curves to blend".into(),
        ));
    }
    let ends = match picks {
        Some([pa, pb]) => nearest_curve_end(sk, a, pa).zip(nearest_curve_end(sk, b, pb)),
        None => closest_ends(sk, a, b),
    };
    let (ea, eb) = ends.ok_or_else(|| ModifyError::Invalid("the curves have no ends".into()))?;
    blend(sk, a, ea, b, eb, continuity, tol)
}

/// Joins the end `end_a` of curve `a` to the end `end_b` of curve `b` with
/// a control point spline of the given continuity (see the module
/// documentation). Lines, arcs, conics and open control point splines can
/// be joined; the curves must differ and their ends must be apart.
pub fn blend(
    sk: &mut Sketch,
    a: EntityId,
    end_a: EntityId,
    b: EntityId,
    end_b: EntityId,
    continuity: Continuity,
    tol: &Tolerance,
) -> ModifyResult<BlendResult> {
    check_curve(sk, a)?;
    check_curve(sk, b)?;
    if a == b {
        return Err(ModifyError::Invalid(
            "pick two different curves to blend".into(),
        ));
    }
    let sa = end_state(sk, a, end_a)?;
    let sb = end_state(sk, b, end_b)?;
    if sa.0.distance(sb.0) <= tol.linear {
        return Err(ModifyError::NoSolution(
            "the ends to blend are at the same place".into(),
        ));
    }
    let pts = control_points(sa, sb, continuity);
    if pts.iter().any(|p| !p.is_finite()) {
        return Err(ModifyError::NoSolution("no blend fits these ends".into()));
    }
    let mut ed = Edit::new(sk, *tol);
    let made = ed
        .sk
        .add_spline_control(&pts, false, continuity.degree())
        .map_err(|e| ModifyError::NoSolution(e.to_string()))?;
    let spline = made.curves[0];
    ed.created.push(spline);
    let control_points = ed.sk.spline_points(spline);
    let (first, last) = (control_points[0], *control_points.last().expect("points"));
    let mut joints = vec![
        ed.constrain(ConstraintKind::Coincident(first, end_a)),
        ed.constrain(ConstraintKind::Coincident(last, end_b)),
    ];
    for other in [a, b] {
        joints.push(ed.constrain(match continuity {
            Continuity::Tangent => ConstraintKind::Tangent(spline, other),
            Continuity::Curvature => ConstraintKind::Curvature(spline, other),
        }));
    }
    Ok(BlendResult {
        spline,
        control_points,
        joined: [end_a, end_b],
        joints,
        report: ed.finish(),
    })
}

#[cfg(test)]
mod tests;

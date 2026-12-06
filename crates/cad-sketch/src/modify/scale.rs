//! Sketch Scale: entities scaled uniformly about a point.
//!
//! The points of the selected entities (and the points tied to them by
//! coincident constraints, so connected curves stretch) move away from or
//! towards the centre by the factor, selected circles change radius, and the
//! length dimensions among the scaled geometry (distances, lengths, radii,
//! diameters, point-line and horizontal/vertical distances) are multiplied
//! by the factor so the scaled shape keeps its dimensions. Angles stay.
//! Dimensions that relate scaled to unscaled geometry are left alone.
//!
//! Fixed points stay fixed: only a fixed point on the scale centre keeps the
//! scale exact. Others hold the selection back, and so do constraints to
//! geometry that does not move; the sketch is then settled as for
//! [`super::move_copy`] and the result reports the factor achieved.

use super::copy::select;
use super::transform::{
    TransformStatus, Xf, carried_points, changed, fixed_points, hold_notes, holding_constraints,
    refs_inside, settle,
};
use super::{Edit, ModifyError, ModifyReport, ModifyResult, point_of};
use crate::constraint::{ConstraintId, ConstraintKind};
use crate::entity::{Entity, EntityId, Sketch};
use crate::solver::{SolveStatus, solve};
use cad_math::{Point2, Tolerance};
use std::collections::HashSet;

/// Result of [`scale`].
#[derive(Clone, Debug, PartialEq)]
pub struct ScaleResult {
    /// How completely the scale was carried out.
    pub status: TransformStatus,
    /// The factor achieved: the requested one when complete, otherwise the
    /// least-squares factor of the scaled points about the centre (1 when
    /// blocked).
    pub achieved_factor: f64,
    /// Largest distance between a point (or radius) and where the scale
    /// would have put it.
    pub max_deviation: f64,
    /// Point entities whose position changed.
    pub moved: Vec<EntityId>,
    /// Fixed points of the selection that stayed in place.
    pub held: Vec<EntityId>,
    /// Constraints that held the selection back.
    pub holding_constraints: Vec<ConstraintId>,
    /// Dimensions whose values were multiplied by the factor.
    pub scaled_constraints: Vec<ConstraintId>,
    /// Everything that changed.
    pub report: ModifyReport,
}

/// Is the constraint a dimension measured in lengths?
fn is_length_dimension(kind: &ConstraintKind) -> bool {
    kind.is_dimension() && !matches!(kind, ConstraintKind::Angle(..))
}

/// Scales entities about `center` by `factor` (> 0). See the module
/// documentation. A blocked scale leaves the sketch unchanged and is not an
/// error.
pub fn scale(
    sk: &mut Sketch,
    entities: &[EntityId],
    center: Point2,
    factor: f64,
    tol: &Tolerance,
) -> ModifyResult<ScaleResult> {
    if !factor.is_finite() || factor <= 0.0 {
        return Err(ModifyError::Invalid(
            "the scale factor must be a positive number".into(),
        ));
    }
    if (factor - 1.0).abs() <= tol.param {
        return Err(ModifyError::Invalid(
            "a scale factor of 1 changes nothing".into(),
        ));
    }
    if !center.is_finite() {
        return Err(ModifyError::Invalid(
            "the scale centre must be finite".into(),
        ));
    }
    if entities.is_empty() {
        return Err(ModifyError::Invalid("no entities to scale".into()));
    }
    let sel = select(sk, entities)?;
    let xf = Xf::Scale { center, factor };
    let carried = carried_points(sk, &sel);
    let fixed = fixed_points(sk);
    let on_center = |p: Point2| tol.pt2_eq(p, center);
    let mut moving = Vec::new();
    let mut held = Vec::new();
    for &p in &carried {
        if on_center(point_of(sk, p)?) {
            continue;
        }
        if fixed.contains(&p) {
            held.push(p);
        } else {
            moving.push(p);
        }
    }
    let circles: Vec<EntityId> = sel
        .curves
        .iter()
        .filter(|c| matches!(sk.entities.get(*c), Some(Entity::Circle { .. })))
        .copied()
        .collect();
    if moving.is_empty() && held.is_empty() && circles.is_empty() {
        return Err(ModifyError::Invalid(
            "the selection lies on the scale centre: there is nothing to scale".into(),
        ));
    }
    let mut inside: HashSet<EntityId> = carried.iter().copied().collect();
    for (id, at) in sk.points() {
        if on_center(at) {
            inside.insert(id);
        }
    }
    let was_solvable = solve(&mut sk.clone()).status == SolveStatus::Ok;
    let mut work = sk.clone();
    let mut ed = Edit::new(&mut work, *tol);
    // Dimensions among the scaled geometry scale with it.
    let mut scaled_constraints = Vec::new();
    let ids: Vec<ConstraintId> = ed.sk.constraints.keys().copied().collect();
    for id in ids {
        let kind = ed.sk.constraints[&id].kind.clone();
        // Driven dimensions measure the scaled geometry by themselves.
        if ed.sk.constraints[&id].driven
            || !is_length_dimension(&kind)
            || !refs_inside(ed.sk, &kind, &|e| inside.contains(&e), &|c| {
                circles.contains(&c)
            })
        {
            continue;
        }
        if let (Some(v), Some(c)) = (kind.value(), ed.sk.constraints.get_mut(&id)) {
            c.kind.set_value(v * factor);
            scaled_constraints.push(id);
        }
    }
    let settled = settle(ed.sk, &xf, &moving, &held, &circles, &[], was_solvable, tol)?;
    let achieved_factor = match settled.status {
        TransformStatus::Complete => factor,
        TransformStatus::Blocked => 1.0,
        TransformStatus::Partial => {
            let (mut num, mut den) = (0.0, 0.0);
            for t in &settled.tracks {
                let (u, w) = (t.from - center, t.to - center);
                num += u.dot(w);
                den += u.length_squared();
            }
            if den > 0.0 {
                num / den
            } else {
                // Only circles about the centre: compare a radius.
                circles
                    .first()
                    .and_then(|c| match (sk.radius(*c), ed.sk.radius(*c)) {
                        (Ok(a), Ok(b)) if a > 0.0 => Some(b / a),
                        _ => None,
                    })
                    .unwrap_or(1.0)
            }
        }
    };
    let holding = holding_constraints(ed.sk, &settled, &held);
    let mut notes = Vec::new();
    if !scaled_constraints.is_empty() && settled.status != TransformStatus::Blocked {
        notes.push(format!(
            "{} dimension(s) of the scaled geometry were multiplied by {factor}",
            scaled_constraints.len()
        ));
    }
    if settled.status == TransformStatus::Partial {
        notes.push(format!(
            "scaled by {achieved_factor:.6} on average instead of {factor}"
        ));
    }
    hold_notes(ed.sk, &settled, &held, &holding, &mut notes);
    if settled.status == TransformStatus::Blocked {
        return Ok(ScaleResult {
            status: TransformStatus::Blocked,
            achieved_factor,
            max_deviation: settled.max_deviation,
            moved: Vec::new(),
            held,
            holding_constraints: holding,
            scaled_constraints: Vec::new(),
            report: ModifyReport {
                notes,
                ..ModifyReport::default()
            },
        });
    }
    let (curves, points) = changed(sk, ed.sk, tol);
    ed.modified.extend(curves);
    ed.notes = notes;
    let report = ed.finish();
    *sk = work;
    Ok(ScaleResult {
        status: settled.status,
        achieved_factor,
        max_deviation: settled.max_deviation,
        moved: points,
        held,
        holding_constraints: holding,
        scaled_constraints,
        report,
    })
}

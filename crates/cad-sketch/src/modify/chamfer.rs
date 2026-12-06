//! Sketch chamfer: a line cutting the corner between two lines.
//!
//! Three chamfer types are supported. Their distances are measured
//! from the corner of the two lines (the intersection of their carriers),
//! which stays in the sketch as a construction point, the *virtual sharp*,
//! kept on both lines by point-on-curve constraints:
//!
//! * **Equal distance**: one `Distance` dimension from the sharp to the
//!   chamfer end on the first line. Two construction *legs* run from the
//!   sharp to the chamfer ends and an `Equal` constraint between them keeps
//!   the second distance equal to the first, so editing the one dimension
//!   moves both ends (the second distance is driven by the first).
//! * **Two distances**: independent `Distance` dimensions from the sharp to
//!   both chamfer ends.
//! * **Distance and angle**: a `Distance` dimension along the first line and
//!   an `Angle` dimension between the first line and the chamfer. Its value
//!   is the interior angle at the chamfer end on the first line (45 degrees
//!   for the symmetric chamfer of a right-angled corner).
//!
//! Only lines can be chamfered; arcs, circles and splines are refused.

use super::fillet::keep_virtual_sharp;
use super::{Edit, End, ModifyError, ModifyReport, ModifyResult, Shape};
use crate::constraint::{ConstraintId, ConstraintKind};
use crate::entity::{Entity, EntityId, Sketch};
use cad_math::{Point2, Tolerance, Vec2};
use std::f64::consts::PI;

/// The chamfer types of the sketch chamfer. Distances are in model
/// units, angles in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ChamferKind {
    /// The same distance from the corner along both lines.
    EqualDistance(f64),
    /// A distance along the first line and one along the second.
    TwoDistances(f64, f64),
    /// A distance along the first line and the angle between the first line
    /// and the chamfer (the interior angle at the chamfer's first end).
    DistanceAngle(f64, f64),
}

/// Result of [`chamfer`].
#[derive(Clone, Debug, PartialEq)]
pub struct ChamferResult {
    /// The chamfer line; it runs from the first line to the second.
    pub line: EntityId,
    /// The chamfer's end points on the first and second line.
    pub points: [Point2; 2],
    /// The (virtual) corner the distances are measured from.
    pub corner: Point2,
    /// The construction point kept at the corner.
    pub virtual_sharp: EntityId,
    /// Distances from the corner along the first and second line.
    pub distances: [f64; 2],
    /// Interior angle between the first line and the chamfer, in radians.
    pub angle: f64,
    /// The driving `Distance` dimensions (one, or two for
    /// [`ChamferKind::TwoDistances`]).
    pub distance_constraints: Vec<ConstraintId>,
    /// The `Angle` dimension of a [`ChamferKind::DistanceAngle`] chamfer.
    pub angle_constraint: Option<ConstraintId>,
    /// Construction legs from the corner to the chamfer ends (equal-distance
    /// chamfers).
    pub legs: Vec<EntityId>,
    /// Everything that changed.
    pub report: ModifyReport,
}

/// How one line takes part in a chamfer.
#[derive(Clone, Copy, Debug)]
struct Side {
    /// Unit direction from the corner along the part of the line that stays.
    u: Vec2,
    /// The end that moves to the chamfer.
    which: End,
    /// Distance from the corner to the far end: the longest distance the
    /// line can take.
    reach: f64,
    /// Does the moving end sit on the corner?
    at_corner: bool,
}

/// Geometry of a line entity; anything else is refused.
fn line_shape(sk: &Sketch, id: EntityId) -> ModifyResult<Shape> {
    match sk.entities.get(&id) {
        None => Err(ModifyError::UnknownEntity(id)),
        Some(Entity::Line { .. }) => Shape::of(sk, id),
        Some(other) => Err(ModifyError::Unsupported(format!(
            "entity {} is a {}; sketch chamfers join two lines (arcs, circles and splines are not \
             supported)",
            id.0,
            other.kind_name().to_ascii_lowercase()
        ))),
    }
}

/// Decides which part of a line stays. `choice` is a signed preference along
/// the line direction (from the picks); it only matters when the corner lies
/// inside the line, otherwise the line stays on the side it lies on.
fn side(shape: &Shape, x: Point2, choice: Option<f64>, tol: &Tolerance) -> Side {
    let Shape::Line { a, dir, len } = *shape else {
        unreachable!("chamfer sides are computed for lines only")
    };
    let eps = tol.linear;
    // Positions of the ends along the line, measured from the corner.
    let ts = (a - x).dot(dir);
    let te = ts + len;
    let forward = if ts >= -eps {
        true
    } else if te <= eps {
        false
    } else {
        match choice {
            Some(c) if c.abs() > eps => c > 0.0,
            // Without a preference keep the longer part.
            _ => te >= -ts,
        }
    };
    if forward {
        Side {
            u: dir,
            which: End::Start,
            reach: te,
            at_corner: ts.abs() <= eps,
        }
    } else {
        Side {
            u: -dir,
            which: End::End,
            reach: -ts,
            at_corner: te.abs() <= eps,
        }
    }
}

/// Side preferences from the picks: one point per line (on the part to
/// keep), or a single point inside the wanted corner.
fn pick_choices(picks: &[Point2], x: Point2, da: Vec2, db: Vec2) -> [Option<f64>; 2] {
    match picks {
        [] => [None, None],
        [p] => {
            // Coordinates of the pick in the frame of the two directions: the
            // signs name the quadrant, i.e. the corner.
            let w = *p - x;
            let cross = da.perp_dot(db);
            [Some(w.perp_dot(db) / cross), Some(da.perp_dot(w) / cross)]
        }
        [p, q, ..] => [Some((*p - x).dot(da)), Some((*q - x).dot(db))],
    }
}

/// Inserts a chamfer line between two lines.
///
/// The corner is the intersection of the two lines (extended if they do not
/// reach it). Lines that meet there, or stop short of it, keep the part on
/// their side; for lines that cross the corner the `picks` choose the parts
/// to keep, as for [`super::fillet`] (one point per line on the part to
/// keep, or one point inside the wanted corner); without picks the longer
/// part of each line stays. Both lines are trimmed or extended to the
/// chamfer ends, which are tied to the chamfer line by `Coincident`
/// constraints, and the dimensions of the chosen [`ChamferKind`] are added
/// (see the module documentation). As for a fillet, constraints that pinned
/// the moved ends are dropped, and the `Length` of a line that lost its
/// corner end becomes the `Distance` from its far end to the virtual sharp.
pub fn chamfer(
    sk: &mut Sketch,
    a: EntityId,
    b: EntityId,
    kind: ChamferKind,
    picks: &[Point2],
    tol: &Tolerance,
) -> ModifyResult<ChamferResult> {
    if a == b {
        return Err(ModifyError::Invalid(
            "a chamfer needs two different lines".into(),
        ));
    }
    let shapes = [line_shape(sk, a)?, line_shape(sk, b)?];
    let (Shape::Line { a: pa, dir: da, .. }, Shape::Line { a: pb, dir: db, .. }) =
        (shapes[0], shapes[1])
    else {
        unreachable!("line_shape returns lines");
    };
    let cross = da.perp_dot(db);
    if cross.abs() <= tol.angular {
        return Err(ModifyError::NoSolution(format!(
            "lines {} and {} are parallel: there is no corner to chamfer",
            a.0, b.0
        )));
    }
    let x = pa + da * ((pb - pa).perp_dot(db) / cross);
    let choices = pick_choices(picks, x, da, db);
    let sides = [
        side(&shapes[0], x, choices[0], tol),
        side(&shapes[1], x, choices[1], tol),
    ];
    // Angle of the corner between the parts that stay, in (0, pi).
    let phi = sides[0].u.dot(sides[1].u).clamp(-1.0, 1.0).acos();
    let positive = |d: f64| -> ModifyResult<f64> {
        if d.is_finite() && d > tol.linear {
            Ok(d)
        } else {
            Err(ModifyError::Invalid(
                "the chamfer distance must be positive".into(),
            ))
        }
    };
    let (d1, d2) = match kind {
        ChamferKind::EqualDistance(d) => (positive(d)?, positive(d)?),
        ChamferKind::TwoDistances(d1, d2) => (positive(d1)?, positive(d2)?),
        ChamferKind::DistanceAngle(d, alpha) => {
            let d = positive(d)?;
            if !alpha.is_finite() || alpha <= tol.angular || alpha >= PI - tol.angular {
                return Err(ModifyError::Invalid(
                    "the chamfer angle must lie between 0 and 180 degrees".into(),
                ));
            }
            // The triangle corner - first end - second end has the angles
            // phi, alpha and pi - phi - alpha.
            if alpha >= PI - phi - tol.angular {
                return Err(ModifyError::NoSolution(format!(
                    "a chamfer angle of {:.4} degrees does not reach the second line: at this \
                     corner of {:.4} degrees it must be less than {:.4} degrees",
                    alpha.to_degrees(),
                    phi.to_degrees(),
                    (PI - phi).to_degrees()
                )));
            }
            (d, d * alpha.sin() / (phi + alpha).sin())
        }
    };
    for (i, (d, line)) in [(d1, a), (d2, b)].into_iter().enumerate() {
        if d >= sides[i].reach - tol.linear {
            return Err(ModifyError::NoSolution(format!(
                "a chamfer distance of {d:.6} does not fit on line {}: it ends {:.6} from the \
                 corner",
                line.0,
                sides[i].reach.max(0.0)
            )));
        }
    }
    let targets = [x + sides[0].u * d1, x + sides[1].u * d2];
    let angle = {
        let (to_corner, to_other) = (x - targets[0], targets[1] - targets[0]);
        to_corner
            .perp_dot(to_other)
            .abs()
            .atan2(to_corner.dot(to_other))
    };

    let curves = [a, b];
    let mut ed = Edit::new(sk, *tol);
    let mut old_ends = [a; 2];
    let mut sharp = [false; 2];
    for i in 0..2 {
        let (s, e) = ed
            .sk
            .endpoints(curves[i])
            .ok_or(ModifyError::UnknownEntity(curves[i]))?;
        old_ends[i] = if sides[i].which == End::Start { s } else { e };
        sharp[i] = sides[i].at_corner;
    }
    // Ends on the corner leave their point behind as the virtual sharp; the
    // others simply move.
    let mut new_ends = [a; 2];
    for i in 0..2 {
        new_ends[i] = if sharp[i] {
            ed.replace_end(curves[i], sides[i].which, targets[i])
        } else {
            ed.retarget_end(curves[i], sides[i].which, targets[i])
        };
    }
    let which = [sides[0].which, sides[1].which];
    let kept = match sharp.iter().position(|s| *s) {
        Some(i) => keep_virtual_sharp(
            &mut ed,
            &curves,
            &sharp,
            &which,
            &old_ends,
            old_ends[i],
            true,
        ),
        None => None,
    };
    let x_pt = match kept {
        Some(p) => p,
        None => {
            let p = ed.add_point(x);
            ed.sk.set_construction(p, true);
            p
        }
    };
    // The sharp stays on both lines.
    for c in curves {
        let on = ConstraintKind::PointOnCurve(x_pt, c);
        if !ed.sk.constraints.values().any(|k| k.kind == on) {
            ed.constrain(on);
        }
    }
    ed.drop_extent_constraints(a);
    ed.drop_extent_constraints(b);

    let ca = ed.add_point(targets[0]);
    let cb = ed.add_point(targets[1]);
    let line = ed.add_curve(Entity::Line { start: ca, end: cb });
    ed.constrain(ConstraintKind::Coincident(ca, new_ends[0]));
    ed.constrain(ConstraintKind::Coincident(cb, new_ends[1]));
    let mut distance_constraints =
        vec![ed.constrain(ConstraintKind::Distance(x_pt, new_ends[0], d1))];
    let mut angle_constraint = None;
    let mut legs = Vec::new();
    match kind {
        ChamferKind::EqualDistance(_) => {
            for (to, end) in [(targets[0], new_ends[0]), (targets[1], new_ends[1])] {
                let p0 = ed.add_point(x);
                let p1 = ed.add_point(to);
                let leg = ed.add_curve(Entity::Line { start: p0, end: p1 });
                ed.sk.set_construction(leg, true);
                ed.constrain(ConstraintKind::Coincident(p0, x_pt));
                ed.constrain(ConstraintKind::Coincident(p1, end));
                legs.push(leg);
            }
            ed.constrain(ConstraintKind::Equal(legs[0], legs[1]));
        }
        ChamferKind::TwoDistances(..) => {
            distance_constraints.push(ed.constrain(ConstraintKind::Distance(
                x_pt,
                new_ends[1],
                d2,
            )));
        }
        ChamferKind::DistanceAngle(..) => {
            // `Angle` measures counter-clockwise from its first line to its
            // second (up to a half turn): order them so that the value is the
            // interior angle.
            let ccw = (x - targets[0]).perp_dot(targets[1] - targets[0]) > 0.0;
            let (first, second) = if ccw { (a, line) } else { (line, a) };
            angle_constraint = Some(ed.constrain(ConstraintKind::Angle(first, second, angle)));
        }
    }
    let report = ed.finish();
    Ok(ChamferResult {
        line,
        points: targets,
        corner: x,
        virtual_sharp: x_pt,
        distances: [d1, d2],
        angle,
        distance_constraints,
        angle_constraint,
        legs,
        report,
    })
}

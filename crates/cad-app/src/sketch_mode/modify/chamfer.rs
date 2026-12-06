//! The geometry of a chamfer, for its preview. `sketch.chamfer` makes the
//! real one; this computes the same cut (a segment between a point on each
//! line) so the preview can be drawn before the command is run.

use super::{ChamferKind, Sketch, Tolerance, Vec2};
use cad_math::ANGULAR_TOL;
use cad_sketch::{Entity, EntityId};

/// The chamfer of the corner of two lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChamferGeom {
    /// Where the two lines meet.
    pub corner: Vec2,
    /// End of the chamfer on the first line.
    pub p1: Vec2,
    /// End of the chamfer on the second line.
    pub p2: Vec2,
}

fn ends(sk: &Sketch, id: EntityId) -> Option<(Vec2, Vec2)> {
    match sk.entities.get(&id)? {
        Entity::Line { start, end } => Some((sk.point(*start).ok()?, sk.point(*end).ok()?)),
        _ => None,
    }
}

/// The direction along the line (a unit vector) from the corner into the
/// part of the line that stays: towards the pick when there is one, else
/// towards the farther end. Returns it with the length available that way.
fn keep_direction(a: Vec2, b: Vec2, corner: Vec2, pick: Option<Vec2>) -> Option<(Vec2, f64)> {
    let u = (b - a).try_normalize()?;
    let (ta, tb) = ((a - corner).dot(u), (b - corner).dot(u));
    let sign = match pick {
        Some(p) => {
            if (p - corner).dot(u) >= 0.0 {
                1.0
            } else {
                -1.0
            }
        }
        None => {
            if tb.abs() >= ta.abs() {
                tb.signum()
            } else {
                ta.signum()
            }
        }
    };
    let sign = if sign == 0.0 { 1.0 } else { sign };
    let reach = if sign > 0.0 { ta.max(tb) } else { -ta.min(tb) };
    Some((u * sign, reach))
}

/// Intersection of the carrier lines of two segments.
fn intersect(a: (Vec2, Vec2), b: (Vec2, Vec2)) -> Option<Vec2> {
    let ua = (a.1 - a.0).try_normalize()?;
    let ub = (b.1 - b.0).try_normalize()?;
    let cross = ua.perp_dot(ub);
    if cross.abs() < ANGULAR_TOL {
        return None;
    }
    let s = (b.0 - a.0).perp_dot(ub) / cross;
    Some(a.0 + ua * s)
}

/// Computes the chamfer of two lines.
///
/// `picks` are the places the lines were picked at (the parts under them
/// stay); `d1` is the distance along the first line, `d2` along the second
/// (equal-distance chamfers use `d1` for both) and `angle_deg` the angle
/// between the first line and the chamfer, measured at the chamfer's end on
/// the first line, for the distance-and-angle type.
#[allow(clippy::too_many_arguments)]
pub fn chamfer_geometry(
    sk: &Sketch,
    a: EntityId,
    b: EntityId,
    picks: &[Vec2],
    kind: ChamferKind,
    d1: f64,
    d2: f64,
    angle_deg: f64,
    tol: &Tolerance,
) -> Result<ChamferGeom, String> {
    let (sa, sb) = match (ends(sk, a), ends(sk, b)) {
        (Some(x), Some(y)) => (x, y),
        _ => return Err("a chamfer needs two lines".into()),
    };
    let corner = intersect(sa, sb).ok_or("the lines are parallel")?;
    let pick = |i: usize| picks.get(i).copied();
    let (da, reach_a) =
        keep_direction(sa.0, sa.1, corner, pick(0)).ok_or("the first line has no length")?;
    let (db, reach_b) =
        keep_direction(sb.0, sb.1, corner, pick(1)).ok_or("the second line has no length")?;
    let d2 = match kind {
        ChamferKind::EqualDistance => d1,
        _ => d2,
    };
    if !(d1.is_finite() && d1 > tol.linear) {
        return Err("the chamfer distance must be positive".into());
    }
    let p1 = corner + da * d1;
    let p2 = match kind {
        ChamferKind::DistanceAngle => {
            if !(angle_deg.is_finite() && angle_deg > 0.0 && angle_deg < 180.0) {
                return Err("the chamfer angle must be between 0 and 180 degrees".into());
            }
            let theta = angle_deg.to_radians();
            let back = -da;
            // The chamfer leaves the first end at the angle from the way back
            // to the corner, on the side of the second line.
            [theta, -theta]
                .into_iter()
                .filter_map(|t| {
                    let r = Vec2::from_angle(t).rotate(back);
                    let denom = r.perp_dot(db);
                    if denom.abs() < tol.angular {
                        return None;
                    }
                    // p1 + s r = corner + u db
                    let s = (corner - p1).perp_dot(db) / denom;
                    let u = (p1 - corner).perp_dot(r) / db.perp_dot(r);
                    (s > tol.linear && u > tol.linear).then_some((s, p1 + r * s))
                })
                .min_by(|x, y| x.0.total_cmp(&y.0))
                .map(|(_, p)| p)
                .ok_or("the chamfer angle does not reach the second line")?
        }
        _ => {
            if !(d2.is_finite() && d2 > tol.linear) {
                return Err("the chamfer distance must be positive".into());
            }
            corner + db * d2
        }
    };
    if d1 > reach_a + tol.linear {
        return Err("the first distance is longer than the line".into());
    }
    if (p2 - corner).dot(db) > reach_b + tol.linear {
        return Err("the second distance is longer than the line".into());
    }
    Ok(ChamferGeom { corner, p1, p2 })
}

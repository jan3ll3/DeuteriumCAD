//! Geometric and dimensional constraints.
//!
//! A dimensional constraint is *driving* by default: its value is an
//! equation the solver satisfies. A *driven* (reference) dimension is not an
//! equation: it measures the geometry, the solver skips it and writes the
//! measurement back into it after every solve, so [`ConstraintKind::value`]
//! always reports the current measurement (driven dimensions, shown
//! in parentheses).

use crate::entity::{Entity, EntityId, Sketch};
use cad_math::Vec2;
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// Identifier of a constraint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ConstraintId(pub u32);

/// A constraint with its state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Constraint {
    /// What the constraint demands.
    pub kind: ConstraintKind,
    /// Suppressed constraints are ignored by the solver.
    pub suppressed: bool,
    /// A driven (reference) dimension measures the geometry instead of
    /// driving it: the solver skips it and stores the measured value in
    /// `kind`. Only meaningful for dimensions; other constraints ignore it.
    #[serde(default)]
    pub driven: bool,
}

impl Constraint {
    /// A driving, unsuppressed constraint.
    pub fn new(kind: ConstraintKind) -> Self {
        Self {
            kind,
            suppressed: false,
            driven: false,
        }
    }

    /// Is this a driven (reference) dimension?
    pub fn is_driven_dimension(&self) -> bool {
        self.driven && self.kind.is_dimension()
    }

    /// Does the solver turn this constraint into equations? Suppressed
    /// constraints and driven dimensions are skipped.
    pub fn is_active(&self) -> bool {
        !self.suppressed && !self.is_driven_dimension()
    }
}

/// Constraint kinds. Entities are referenced by id; points are point
/// entities, lines are line entities, circles may be circles or arcs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ConstraintKind {
    /// Two points coincide.
    Coincident(EntityId, EntityId),
    /// A point lies on a curve (line, circle or arc).
    PointOnCurve(EntityId, EntityId),
    /// A point is fixed at its current position.
    Fix(EntityId),
    /// A line is horizontal (or two points share a `y`).
    Horizontal(EntityId),
    /// Two points are horizontally aligned.
    HorizontalPoints(EntityId, EntityId),
    /// A line is vertical.
    Vertical(EntityId),
    /// Two points are vertically aligned.
    VerticalPoints(EntityId, EntityId),
    /// Two lines are parallel.
    Parallel(EntityId, EntityId),
    /// Two lines are perpendicular.
    Perpendicular(EntityId, EntityId),
    /// Two lines have equal length, or two circles/arcs equal radius.
    Equal(EntityId, EntityId),
    /// A line is tangent to a circle/arc, or two circles/arcs are tangent.
    Tangent(EntityId, EntityId),
    /// Two circles/arcs share a centre.
    Concentric(EntityId, EntityId),
    /// A point is the midpoint of a line.
    Midpoint(EntityId, EntityId),
    /// Two points are symmetric about a line.
    Symmetric(EntityId, EntityId, EntityId),
    /// Two lines are collinear.
    Collinear(EntityId, EntityId),
    /// Distance between two points.
    Distance(EntityId, EntityId, f64),
    /// Distance from a point to a line.
    PointLineDistance(EntityId, EntityId, f64),
    /// Linear diameter: twice the distance from a point to a line
    /// (a centerline), as a part revolved about it measures across.
    LinearDiameter(EntityId, EntityId, f64),
    /// Horizontal distance between two points (`b.x - a.x`).
    HorizontalDistance(EntityId, EntityId, f64),
    /// Vertical distance between two points (`b.y - a.y`).
    VerticalDistance(EntityId, EntityId, f64),
    /// Length of a line.
    Length(EntityId, f64),
    /// Angle between two lines in radians (from the first to the second,
    /// counter-clockwise).
    Angle(EntityId, EntityId, f64),
    /// Radius of a circle or arc.
    Radius(EntityId, f64),
    /// Diameter of a circle or arc.
    Diameter(EntityId, f64),
    /// Radial distance between two circles or arcs, normally concentric
    /// (a concentric circle dimension): `radius(b) - radius(a)`.
    ConcentricDistance(EntityId, EntityId, f64),
    /// Curvature (G2) continuity where two curves meet end to end (the
    /// Curvature constraint): tangent at the joint and with the same
    /// curvature there. At least one of the curves is a control point
    /// spline or a conic; the other may also be a line or an arc.
    Curvature(EntityId, EntityId),
    /// Associative offset: every child curve lies the distance
    /// away from its parent, so one value drives the whole offset and the
    /// children follow edits of the parents. A driven offset keeps its
    /// curves at one common distance that is free to change.
    Offset(Vec<OffsetPair>, f64),
}

/// One curve of an offset and what it is offset from.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct OffsetPair {
    /// The original curve (a line, arc or circle), or the vertex a rounded
    /// corner turns about (a point).
    pub parent: EntityId,
    /// The offset curve: a line parallel to a parent line, an arc or circle
    /// concentric with a parent arc or circle, or an arc centred on a parent
    /// vertex.
    pub child: EntityId,
    /// `1.0` when the child lies on the left of a parent line or outside a
    /// parent arc or circle, `-1.0` on the other side (always `1.0` for a
    /// corner arc).
    pub side: f64,
}

impl Sketch {
    /// The topology of every offset, for the rule that an edit must not
    /// change it: per offset constraint, per pair, `1` when the child (a
    /// line) runs the way of its parent line, `-1` when it runs against it,
    /// `0` when it has collapsed (shorter than `tol`); arcs and circles give
    /// `1` while their radius exceeds `tol`, else `0`. An edit is acceptable
    /// when the signature does not change.
    pub fn offset_topology(&self, tol: f64) -> Vec<(ConstraintId, Vec<i8>)> {
        let line = |id: &EntityId| match self.entities.get(id) {
            Some(Entity::Line { start, end }) => {
                Some((self.point(*start).ok()?, self.point(*end).ok()?))
            }
            _ => None,
        };
        let mut out = Vec::new();
        for (cid, c) in &self.constraints {
            let ConstraintKind::Offset(pairs, _) = &c.kind else {
                continue;
            };
            let sig = pairs
                .iter()
                .map(|p| match (line(&p.parent), line(&p.child)) {
                    (Some((a, b)), Some((c0, c1))) => {
                        if c0.distance(c1) <= tol {
                            0
                        } else if (b - a).dot(c1 - c0) >= 0.0 {
                            1
                        } else {
                            -1
                        }
                    }
                    _ => i8::from(self.radius(p.child).is_ok_and(|r| r > tol)),
                })
                .collect();
            out.push((*cid, sig));
        }
        out
    }
}

impl OffsetPair {
    /// The signed distance of the child from its parent in the geometry of
    /// `sk` (positive on the pair's side). `None` for missing or degenerate
    /// geometry.
    pub fn measure(&self, sk: &Sketch) -> Option<f64> {
        match sk.entities.get(&self.parent)? {
            Entity::Line { start, end } => {
                let (a, b) = (sk.point(*start).ok()?, sk.point(*end).ok()?);
                let q = match sk.entities.get(&self.child)? {
                    Entity::Line { start, .. } => sk.point(*start).ok()?,
                    _ => return None,
                };
                let d = b - a;
                let len = d.length();
                (len > f64::MIN_POSITIVE).then(|| self.side * d.perp_dot(q - a) / len)
            }
            Entity::Point { .. } => sk.radius(self.child).ok(),
            _ => Some(self.side * (sk.radius(self.child).ok()? - sk.radius(self.parent).ok()?)),
        }
    }
}

impl ConstraintKind {
    /// Entities referenced by the constraint.
    pub fn references(&self) -> Vec<EntityId> {
        use ConstraintKind::*;
        match self {
            Coincident(a, b)
            | PointOnCurve(a, b)
            | HorizontalPoints(a, b)
            | VerticalPoints(a, b)
            | Parallel(a, b)
            | Perpendicular(a, b)
            | Equal(a, b)
            | Tangent(a, b)
            | Concentric(a, b)
            | Midpoint(a, b)
            | Collinear(a, b)
            | Distance(a, b, _)
            | PointLineDistance(a, b, _)
            | LinearDiameter(a, b, _)
            | HorizontalDistance(a, b, _)
            | VerticalDistance(a, b, _)
            | Angle(a, b, _)
            | ConcentricDistance(a, b, _)
            | Curvature(a, b) => vec![*a, *b],
            Fix(a) | Horizontal(a) | Vertical(a) | Length(a, _) | Radius(a, _) | Diameter(a, _) => {
                vec![*a]
            }
            Symmetric(a, b, c) => vec![*a, *b, *c],
            Offset(pairs, _) => {
                let mut r = Vec::with_capacity(2 * pairs.len());
                for p in pairs {
                    for id in [p.parent, p.child] {
                        if !r.contains(&id) {
                            r.push(id);
                        }
                    }
                }
                r
            }
        }
    }

    /// The constraint without its references to the entities in `gone`:
    /// `None` when it cannot do without them. An offset loses the pairs
    /// that used a removed entity and goes when no pair is left; every other
    /// constraint goes as soon as it references one.
    pub fn without(&self, gone: &[EntityId]) -> Option<ConstraintKind> {
        match self {
            ConstraintKind::Offset(pairs, d) => {
                let kept: Vec<OffsetPair> = pairs
                    .iter()
                    .filter(|p| !gone.contains(&p.parent) && !gone.contains(&p.child))
                    .copied()
                    .collect();
                (!kept.is_empty()).then_some(ConstraintKind::Offset(kept, *d))
            }
            k => (!k.references().iter().any(|r| gone.contains(r))).then(|| k.clone()),
        }
    }

    /// Is this a dimensional (driving-value) constraint?
    pub fn is_dimension(&self) -> bool {
        use ConstraintKind::*;
        matches!(
            self,
            Distance(..)
                | PointLineDistance(..)
                | LinearDiameter(..)
                | HorizontalDistance(..)
                | VerticalDistance(..)
                | Length(..)
                | Angle(..)
                | Radius(..)
                | Diameter(..)
                | ConcentricDistance(..)
                | Offset(..)
        )
    }

    /// Is this an angle dimension (value in radians; every other dimension
    /// is a length in millimetres)?
    pub fn is_angle(&self) -> bool {
        matches!(self, ConstraintKind::Angle(..))
    }

    /// The value the dimension has in the current geometry of `sk`: what a
    /// driven dimension reports and what a driving one needs to keep the
    /// geometry where it is. `None` for non-dimensional constraints and for
    /// missing or degenerate geometry.
    ///
    /// Distances follow the conventions of the solver equations: point-line
    /// distances are unsigned, horizontal and vertical distances signed
    /// (`b - a`). An angle equation fixes the angle between the lines only up
    /// to a half turn, so of the angles that satisfy it the one nearest to
    /// the stored value is reported; the measurement therefore stays
    /// continuous while the geometry moves.
    pub fn measure(&self, sk: &Sketch) -> Option<f64> {
        use ConstraintKind::*;
        let pt = |id: &EntityId| sk.point(*id).ok();
        let line = |id: &EntityId| match sk.entities.get(id) {
            Some(Entity::Line { start, end }) => Some((pt(start)?, pt(end)?)),
            _ => None,
        };
        let v = match self {
            Distance(a, b, _) => pt(a)?.distance(pt(b)?),
            PointLineDistance(p, l, _) => {
                let (a, b) = line(l)?;
                let d = b - a;
                let len = d.length();
                if len <= f64::MIN_POSITIVE {
                    return None;
                }
                (d.perp_dot(pt(p)? - a) / len).abs()
            }
            LinearDiameter(p, l, _) => {
                let (a, b) = line(l)?;
                let d = b - a;
                let len = d.length();
                if len <= f64::MIN_POSITIVE {
                    return None;
                }
                2.0 * (d.perp_dot(pt(p)? - a) / len).abs()
            }
            HorizontalDistance(a, b, _) => pt(b)?.x - pt(a)?.x,
            VerticalDistance(a, b, _) => pt(b)?.y - pt(a)?.y,
            Length(l, _) => {
                let (a, b) = line(l)?;
                a.distance(b)
            }
            Angle(a, b, current) => {
                let (a0, a1) = line(a)?;
                let (b0, b1) = line(b)?;
                let (d1, d2) = (a1 - a0, b1 - b0);
                if d1.length() <= f64::MIN_POSITIVE || d2.length() <= f64::MIN_POSITIVE {
                    return None;
                }
                let phi = d1.perp_dot(d2).atan2(d1.dot(d2));
                // The representative of `phi` modulo a half turn nearest to
                // the stored value.
                let k = if current.is_finite() {
                    ((current - phi) / PI).round()
                } else {
                    0.0
                };
                phi + k * PI
            }
            Radius(c, _) => sk.radius(*c).ok()?,
            Diameter(c, _) => 2.0 * sk.radius(*c).ok()?,
            ConcentricDistance(a, b, _) => sk.radius(*b).ok()? - sk.radius(*a).ok()?,
            Offset(pairs, _) => pairs.first()?.measure(sk)?,
            _ => return None,
        };
        v.is_finite().then_some(v)
    }

    /// The point a dimension's label is placed relative to, so that the
    /// label follows the geometry (a dimension keeps its text position:
    /// DeuteriumCAD stores it as an offset from this anchor): the
    /// middle of the measured points for distances and lengths, the middle
    /// between the point and its foot on the line for a point-line distance,
    /// the centre for radii, diameters and concentric distances (of the first
    /// circle), and the intersection of the lines for an angle (the middle
    /// between the lines when they are parallel). `None` for constraints that
    /// are not dimensions and for missing geometry.
    pub fn label_anchor(&self, sk: &Sketch) -> Option<Vec2> {
        use ConstraintKind::*;
        let pt = |id: &EntityId| sk.point(*id).ok();
        let line = |id: &EntityId| match sk.entities.get(id) {
            Some(Entity::Line { start, end }) => Some((pt(start)?, pt(end)?)),
            _ => None,
        };
        let anchor = match self {
            Distance(a, b, _) | HorizontalDistance(a, b, _) | VerticalDistance(a, b, _) => {
                (pt(a)? + pt(b)?) * 0.5
            }
            Length(l, _) => {
                let (a, b) = line(l)?;
                (a + b) * 0.5
            }
            PointLineDistance(p, l, _) => {
                let q = pt(p)?;
                let (a, b) = line(l)?;
                let d = b - a;
                let len2 = d.length_squared();
                let foot = if len2 > f64::MIN_POSITIVE {
                    a + d * ((q - a).dot(d) / len2)
                } else {
                    a
                };
                (q + foot) * 0.5
            }
            LinearDiameter(p, l, _) => {
                // On the centerline, between the point and its mirror image.
                let q = pt(p)?;
                let (a, b) = line(l)?;
                let d = b - a;
                let len2 = d.length_squared();
                if len2 > f64::MIN_POSITIVE {
                    a + d * ((q - a).dot(d) / len2)
                } else {
                    a
                }
            }
            Radius(c, _) | Diameter(c, _) | ConcentricDistance(c, _, _) => pt(&sk.center_of(*c)?)?,
            Offset(pairs, _) => {
                // Between the first child and its parent.
                let p = pairs.first()?;
                match (sk.entities.get(&p.parent)?, sk.entities.get(&p.child)?) {
                    (Entity::Line { start, end }, Entity::Line { start: c0, end: c1 }) => {
                        let (a, b) = (pt(start)?, pt(end)?);
                        let q = (pt(c0)? + pt(c1)?) * 0.5;
                        let d = b - a;
                        let len2 = d.length_squared();
                        let foot = if len2 > f64::MIN_POSITIVE {
                            a + d * ((q - a).dot(d) / len2)
                        } else {
                            a
                        };
                        (q + foot) * 0.5
                    }
                    _ => {
                        let c = pt(&sk.center_of(p.child)?)?;
                        let r = sk.radius(p.child).ok()?;
                        let r0 = sk.radius(p.parent).unwrap_or(0.0);
                        // Towards the middle of an arc child, along +x for a
                        // circle.
                        let dir = match sk.entities.get(&p.child)? {
                            Entity::Arc { start, end, .. } => {
                                let (s0, e0) = (pt(start)? - c, pt(end)? - c);
                                let mid = s0.normalize_or_zero() + e0.normalize_or_zero();
                                let mid = if s0.perp_dot(e0) < 0.0 { -mid } else { mid };
                                mid.try_normalize().unwrap_or(s0.normalize_or_zero().perp())
                            }
                            _ => Vec2::X,
                        };
                        c + dir * ((r + r0) * 0.5)
                    }
                }
            }
            Angle(a, b, _) => {
                let (a0, a1) = line(a)?;
                let (b0, b1) = line(b)?;
                let (da, db) = (a1 - a0, b1 - b0);
                let denom = da.perp_dot(db);
                if denom.abs() > 1e-9 * da.length() * db.length() {
                    a0 + da * ((b0 - a0).perp_dot(db) / denom)
                } else {
                    (a0 + a1 + b0 + b1) * 0.25
                }
            }
            _ => return None,
        };
        anchor.is_finite().then_some(anchor)
    }

    /// Numeric value of a dimensional constraint.
    pub fn value(&self) -> Option<f64> {
        use ConstraintKind::*;
        match self {
            Distance(_, _, v)
            | PointLineDistance(_, _, v)
            | LinearDiameter(_, _, v)
            | HorizontalDistance(_, _, v)
            | VerticalDistance(_, _, v)
            | Length(_, v)
            | Angle(_, _, v)
            | Radius(_, v)
            | Diameter(_, v)
            | ConcentricDistance(_, _, v)
            | Offset(_, v) => Some(*v),
            _ => None,
        }
    }

    /// Sets the numeric value of a dimensional constraint.
    pub fn set_value(&mut self, new: f64) {
        use ConstraintKind::*;
        match self {
            Distance(_, _, v)
            | PointLineDistance(_, _, v)
            | LinearDiameter(_, _, v)
            | HorizontalDistance(_, _, v)
            | VerticalDistance(_, _, v)
            | Length(_, v)
            | Angle(_, _, v)
            | Radius(_, v)
            | Diameter(_, v)
            | ConcentricDistance(_, _, v)
            | Offset(_, v) => *v = new,
            _ => {}
        }
    }

    /// Short display name.
    pub fn name(&self) -> &'static str {
        use ConstraintKind::*;
        match self {
            Coincident(..) => "Coincident",
            PointOnCurve(..) => "Point on curve",
            Fix(..) => "Fix",
            Horizontal(..) | HorizontalPoints(..) => "Horizontal",
            Vertical(..) | VerticalPoints(..) => "Vertical",
            Parallel(..) => "Parallel",
            Perpendicular(..) => "Perpendicular",
            Equal(..) => "Equal",
            Tangent(..) => "Tangent",
            Concentric(..) => "Concentric",
            Midpoint(..) => "Midpoint",
            Symmetric(..) => "Symmetric",
            Collinear(..) => "Collinear",
            Distance(..) => "Distance",
            PointLineDistance(..) => "Distance",
            LinearDiameter(..) => "Linear diameter",
            HorizontalDistance(..) => "Horizontal distance",
            VerticalDistance(..) => "Vertical distance",
            Length(..) => "Length",
            Angle(..) => "Angle",
            Radius(..) => "Radius",
            Diameter(..) => "Diameter",
            ConcentricDistance(..) => "Concentric distance",
            Offset(..) => "Offset",
            Curvature(..) => "Curvature",
        }
    }
}

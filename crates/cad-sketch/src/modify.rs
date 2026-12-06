//! Sketch modify tools: fillet, chamfer, trim, extend, break, offset,
//! mirror, patterns, scale, move/copy and blend curves, the spline edits (open/close,
//! insert point, tangent handles), and the cut, copy and paste of
//! geometry between sketches ([`Fragment`]).
//!
//! Every tool edits a [`Sketch`] in place and reports what it did in a
//! [`ModifyReport`]. They work on the *solved* geometry of the sketch (the
//! caller is expected to solve first) and leave the sketch consistent: new
//! geometry is placed exactly, and the constraints that tie it into its
//! surroundings are added, so a following [`crate::solve`] does not move it.
//!
//! Conventions shared by all tools:
//!
//! * Junctions between curves are expressed with `Coincident` constraints on
//!   separate end points (the way the interactive line tool does it), never
//!   by silently sharing points, except where a curve keeps using the centre
//!   point of the curve it was split from.
//! * Moving the end of a curve keeps the constraints that are still true
//!   (anything that only depends on the carrier line or circle) and drops
//!   those that pinned the old end (`Fix`, distances, `Coincident` with the
//!   old junction, `Length`, ...). Dropped constraints are listed in the
//!   report.
//! * Splitting a curve keeps the original entity id for the part that holds
//!   the start of the curve; the other part is a new entity.
//! * Splines can be mirrored, patterned, moved, copied and scaled (their
//!   control points are transformed) and act as cutting boundaries. Splines
//!   and conics are trimmed, extended and broken exactly where their
//!   representation allows (control point splines and conics; fit point
//!   splines re-fit through their fit points, see `free`), but are not
//!   filleted or offset. Chamfers join lines only.
//! * Move and scale transform the selection and then let the solver settle
//!   the rest of the sketch: connected geometry follows where it is free to,
//!   and constraints that forbid the motion (fixed points, dimensions to
//!   geometry that stays) hold the selection back. The result says how much
//!   of the transform was achieved.
//!
//! The tools are deterministic: they iterate entities in insertion order and
//! break ties by entity id.

use crate::constraint::{ConstraintId, ConstraintKind};
use crate::entity::{Entity, EntityId, Sketch};
use crate::text::TextId;
use cad_geom::Curve2;
use cad_geom::curve2::{Circle2, Line2};
use cad_geom::intersect2::curve_curve;
use cad_math::{Interval, Point2, Tolerance, Vec2, wrap_tau};
use indexmap::IndexMap;
use std::f64::consts::TAU;

mod blend;
mod chamfer;
mod clip;
mod copy;
mod fillet;
mod free;
mod offset;
mod scale;
mod spline;
mod transform;
mod trim;

pub use blend::{
    BlendResult, Continuity, blend, blend_picked, blendable, closest_ends, nearest_curve_end,
};
pub use chamfer::{ChamferKind, ChamferResult, chamfer};
pub use clip::{Fragment, FragmentCounts, PasteResult};
pub use copy::{
    CircularPattern, CopyResult, RectangularPattern, mirror, pattern_circular, pattern_rectangular,
    sync_pattern,
};
pub use fillet::{FilletResult, corner_curves, fillet};
pub use offset::{OffsetOptions, OffsetResult, offset, offset_links};
pub use scale::{ScaleResult, scale};
pub use spline::{
    convert_spline, insert_spline_point, set_spline_closed, set_spline_curvature_handle,
    set_spline_degree, set_spline_handle, spline_point_index,
};
pub use transform::{Motion, MoveOptions, MoveResult, TransformStatus, move_copy};
pub use trim::{break_curve, extend, extend_preview, trim, trim_preview};

/// Errors from the modify tools.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ModifyError {
    /// A referenced entity does not exist.
    #[error("unknown entity {0:?}")]
    UnknownEntity(EntityId),
    /// The entity is of a kind the tool does not handle.
    #[error("{0}")]
    Unsupported(String),
    /// The geometry does not admit the operation (no intersection, radius
    /// too large, ...).
    #[error("{0}")]
    NoSolution(String),
    /// A numeric or structural argument is invalid.
    #[error("invalid argument: {0}")]
    Invalid(String),
}

/// Result alias of the modify tools.
pub type ModifyResult<T> = Result<T, ModifyError>;

/// What a modify tool changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModifyReport {
    /// New curve entities, in creation order.
    pub created: Vec<EntityId>,
    /// Existing curve entities whose geometry changed.
    pub modified: Vec<EntityId>,
    /// Curve entities that were deleted.
    pub removed: Vec<EntityId>,
    /// Constraints added by the tool.
    pub added_constraints: Vec<ConstraintId>,
    /// Constraints that no longer made sense and were removed.
    pub dropped_constraints: Vec<(ConstraintId, ConstraintKind)>,
    /// Dimensions that were replaced by an equivalent one: `(old, new)`. The
    /// old constraint is also listed as dropped; callers that attach
    /// expressions to dimensions move them over.
    pub replaced_constraints: Vec<(ConstraintId, ConstraintId)>,
    /// Remarks for the user (skipped entities, limitations).
    pub notes: Vec<String>,
    /// Texts that were copied along with their frame or path: `(text it was
    /// copied from, the new text)`. The source is a text of the sketch the
    /// entities were copied from (for a paste, of the fragment).
    pub copied_texts: Vec<(TextId, TextId)>,
}

// ---------------------------------------------------------------------
// Curve shapes
// ---------------------------------------------------------------------

/// Which end of a line or arc.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    Start,
    End,
}

/// Geometry of a line, arc or circle entity in a uniform parameterisation:
/// lines by arc length from their start, circular shapes by the angle
/// *relative to their start angle*.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shape {
    Line {
        a: Point2,
        dir: Vec2,
        len: f64,
    },
    Arc {
        c: Point2,
        r: f64,
        a0: f64,
        sweep: f64,
    },
    Circle {
        c: Point2,
        r: f64,
    },
}

impl Shape {
    /// Geometry of an entity; errors for points, splines and unknown ids.
    pub(crate) fn of(sk: &Sketch, id: EntityId) -> ModifyResult<Shape> {
        let ent = sk.entities.get(&id).ok_or(ModifyError::UnknownEntity(id))?;
        let pt = |p: EntityId| sk.point(p).map_err(|_| ModifyError::UnknownEntity(p));
        let degenerate = || ModifyError::Invalid(format!("entity {} is degenerate", id.0));
        match ent {
            Entity::Line { start, end } => {
                let (a, b) = (pt(*start)?, pt(*end)?);
                let d = b - a;
                let len = d.length();
                if len <= 1e-12 {
                    return Err(degenerate());
                }
                Ok(Shape::Line {
                    a,
                    dir: d / len,
                    len,
                })
            }
            Entity::Circle { center, radius } => {
                if *radius <= 1e-12 {
                    return Err(degenerate());
                }
                Ok(Shape::Circle {
                    c: pt(*center)?,
                    r: *radius,
                })
            }
            Entity::Arc { center, start, end } => {
                let (c, s, e) = (pt(*center)?, pt(*start)?, pt(*end)?);
                let r = s.distance(c);
                if r <= 1e-12 {
                    return Err(degenerate());
                }
                let a0 = (s - c).to_angle();
                let mut sweep = wrap_tau((e - c).to_angle() - a0);
                if sweep <= 1e-12 {
                    sweep = TAU;
                }
                Ok(Shape::Arc { c, r, a0, sweep })
            }
            Entity::Point { .. } => Err(ModifyError::Unsupported(format!(
                "entity {} is a point, not a curve",
                id.0
            ))),
            other => Err(ModifyError::Unsupported(format!(
                "{} curves are not supported by this tool",
                other.kind_name().to_ascii_lowercase()
            ))),
        }
    }

    /// Parameter range of the shape itself.
    pub(crate) fn range(&self) -> (f64, f64) {
        match self {
            Shape::Line { len, .. } => (0.0, *len),
            Shape::Arc { sweep, .. } => (0.0, *sweep),
            Shape::Circle { .. } => (0.0, TAU),
        }
    }

    /// Length per unit of parameter (1 for lines, the radius for circular
    /// shapes).
    pub(crate) fn scale(&self) -> f64 {
        match self {
            Shape::Line { .. } => 1.0,
            Shape::Arc { r, .. } | Shape::Circle { r, .. } => *r,
        }
    }

    pub(crate) fn is_line(&self) -> bool {
        matches!(self, Shape::Line { .. })
    }

    /// Point at the parameter.
    pub(crate) fn at(&self, t: f64) -> Point2 {
        match self {
            Shape::Line { a, dir, .. } => *a + *dir * t,
            Shape::Arc { c, r, a0, .. } => *c + Vec2::from_angle(*a0 + t) * *r,
            Shape::Circle { c, r } => *c + Vec2::from_angle(t) * *r,
        }
    }

    /// Unit tangent in the direction of increasing parameter.
    pub(crate) fn tangent(&self, t: f64) -> Vec2 {
        match self {
            Shape::Line { dir, .. } => *dir,
            Shape::Arc { a0, .. } => Vec2::from_angle(*a0 + t).perp(),
            Shape::Circle { .. } => Vec2::from_angle(t).perp(),
        }
    }

    /// Carrier parameter of the point nearest to `p`: unbounded for lines,
    /// in `[0, 2π)` for circular shapes.
    pub(crate) fn param(&self, p: Point2) -> f64 {
        match self {
            Shape::Line { a, dir, .. } => (p - *a).dot(*dir),
            Shape::Arc { c, a0, .. } => wrap_tau((p - *c).to_angle() - *a0),
            Shape::Circle { c, .. } => wrap_tau((p - *c).to_angle()),
        }
    }

    /// The point of the carrier where a circle of radius `r` about `c`
    /// touches it (`c` lies at distance `r` from a line, or at distance
    /// `R + r`, `|R - r|` from the centre of a circle of radius `R`). `None`
    /// when `c` is the centre of a circle.
    pub(crate) fn touch_point(&self, c: Point2, r: f64) -> Option<Point2> {
        match self {
            Shape::Line { a, dir, .. } => Some(*a + *dir * (c - *a).dot(*dir)),
            Shape::Arc { c: m, r: big, .. } | Shape::Circle { c: m, r: big } => {
                let d = c - *m;
                let l = d.length();
                if l <= 1e-300 {
                    return None;
                }
                // The two points of the circle on the line through both
                // centres; the touching one is the one `r` away from `c`.
                let u = d / l;
                let near = *m + u * *big;
                let far = *m - u * *big;
                Some(
                    if (near.distance(c) - r).abs() <= (far.distance(c) - r).abs() {
                        near
                    } else {
                        far
                    },
                )
            }
        }
    }

    /// Distance from `p` to the carrier (the whole line or circle).
    pub(crate) fn carrier_distance(&self, p: Point2) -> f64 {
        match self {
            Shape::Line { a, dir, .. } => dir.perp_dot(p - *a).abs(),
            Shape::Arc { c, r, .. } | Shape::Circle { c, r } => (p.distance(*c) - *r).abs(),
        }
    }

    /// Distance from `p` to the part of the shape with parameters in
    /// `[lo, hi]`.
    pub(crate) fn distance_to_range(&self, lo: f64, hi: f64, p: Point2) -> f64 {
        match self {
            Shape::Line { .. } => {
                let t = self.param(p).clamp(lo, hi);
                self.at(t).distance(p)
            }
            Shape::Arc { c, r, .. } | Shape::Circle { c, r } => {
                let u = self.param(p);
                // Shift the angle into the window starting at `lo`.
                let rel = lo + wrap_tau(u - lo);
                if rel <= hi {
                    (p.distance(*c) - *r).abs()
                } else {
                    self.at(lo).distance(p).min(self.at(hi).distance(p))
                }
            }
        }
    }

    /// Curve and interval for the 2D intersection routines over the
    /// parameter range `[lo, hi]`.
    pub(crate) fn curve(&self, lo: f64, hi: f64) -> (Curve2, Interval) {
        match self {
            Shape::Line { a, dir, .. } => (
                Curve2::Line(Line2 {
                    origin: *a,
                    dir: *dir,
                }),
                Interval::raw(lo, hi),
            ),
            Shape::Arc { c, r, a0, .. } => (
                Curve2::Circle(Circle2::new(*c, *r)),
                Interval::raw(*a0 + lo, *a0 + hi),
            ),
            Shape::Circle { c, r } => (Curve2::Circle(Circle2::new(*c, *r)), Interval::raw(lo, hi)),
        }
    }

    /// Converts a parameter reported by the intersection routines (absolute
    /// angle for circular shapes) into the relative parameter.
    fn relative(&self, t_abs: f64) -> f64 {
        match self {
            Shape::Line { .. } => t_abs,
            Shape::Arc { a0, .. } => t_abs - *a0,
            Shape::Circle { .. } => wrap_tau(t_abs),
        }
    }
}

/// A point where another curve meets the target curve.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    /// Relative parameter on the target.
    pub t: f64,
    /// Position.
    pub p: Point2,
    /// The crossing curve.
    pub other: EntityId,
    /// A point entity of `other` located at `p` (a T-junction), if any.
    pub other_pt: Option<EntityId>,
}

/// The end points of an open curve: a line, an arc, an open spline (fit or
/// control: a clamped control point spline starts and ends on its first and
/// last control points) or a conic.
pub(crate) fn curve_ends(sk: &Sketch, curve: EntityId) -> Option<(EntityId, EntityId)> {
    match sk.entities.get(&curve)? {
        Entity::Line { start, end } | Entity::Arc { start, end, .. } => Some((*start, *end)),
        Entity::Spline {
            points,
            closed: false,
            ..
        } if points.len() >= 2 => Some((points[0], points[points.len() - 1])),
        Entity::Conic { start, end, .. } => Some((*start, *end)),
        _ => None,
    }
}

/// Point entity among the ends of an open curve located at `p`.
pub(crate) fn end_point_at(
    sk: &Sketch,
    curve: EntityId,
    p: Point2,
    tol: &Tolerance,
) -> Option<EntityId> {
    let (s, e) = curve_ends(sk, curve)?;
    [s, e]
        .into_iter()
        .find(|q| sk.point(*q).is_ok_and(|pos| tol.pt2_eq(pos, p)))
}

/// All intersections of the part `[lo, hi]` of `target` with the other curves
/// of the sketch (construction curves included), sorted by parameter and
/// merged where they coincide.
pub(crate) fn hits(
    sk: &Sketch,
    target: EntityId,
    shape: &Shape,
    lo: f64,
    hi: f64,
    tol: &Tolerance,
) -> Vec<Hit> {
    if hi < lo {
        // Nothing to search (an arc with no gap to extend into).
        return Vec::new();
    }
    let pad = tol.linear / shape.scale();
    let full = !shape.is_line() && hi - lo >= TAU - pad;
    let (lo_p, hi_p) = if full { (lo, hi) } else { (lo - pad, hi + pad) };
    let (curve, iv) = shape.curve(lo_p, hi_p);
    let mut out: Vec<Hit> = Vec::new();
    for other in sk.curves() {
        if other == target {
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
        for h in curve_curve(&curve, iv, &og.curve, og_iv, tol) {
            let t = shape.relative(h.ta);
            if !full && (t < lo_p - pad || t > hi_p + pad) {
                continue;
            }
            let t = if full { t } else { t.clamp(lo, hi) };
            out.push(Hit {
                t,
                p: h.p,
                other,
                other_pt: end_point_at(sk, other, h.p, tol),
            });
        }
        // Ends of the other curve lying on the target are junctions too,
        // including those of curves that run along the target (which have no
        // proper intersection).
        if let Some((s_pt, e_pt)) = curve_ends(sk, other) {
            for pt in [s_pt, e_pt] {
                let Ok(e) = sk.point(pt) else { continue };
                if shape.carrier_distance(e) > tol.linear {
                    continue;
                }
                let t = shape.param(e);
                let t = if shape.is_line() {
                    t
                } else {
                    // Shift the angle into the window starting at `lo_p`.
                    lo_p + wrap_tau(t - lo_p)
                };
                if !full && (t < lo_p - pad || t > hi_p + pad) {
                    continue;
                }
                let t = if full {
                    shape.param(e)
                } else {
                    t.clamp(lo, hi)
                };
                out.push(Hit {
                    t,
                    p: e,
                    other,
                    other_pt: Some(pt),
                });
            }
        }
    }
    out.sort_by(|a, b| {
        a.t.partial_cmp(&b.t)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.other.cmp(&b.other))
    });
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

// ---------------------------------------------------------------------
// Edit context
// ---------------------------------------------------------------------

/// Bookkeeping around a mutable sketch while a tool edits it.
pub(crate) struct Edit<'a> {
    pub sk: &'a mut Sketch,
    pub tol: Tolerance,
    before: IndexMap<ConstraintId, ConstraintKind>,
    pub created: Vec<EntityId>,
    pub modified: Vec<EntityId>,
    pub removed: Vec<EntityId>,
    pub replaced: Vec<(ConstraintId, ConstraintId)>,
    pub notes: Vec<String>,
    pub copied_texts: Vec<(TextId, TextId)>,
}

impl<'a> Edit<'a> {
    pub(crate) fn new(sk: &'a mut Sketch, tol: Tolerance) -> Self {
        let before = sk
            .constraints
            .iter()
            .map(|(id, c)| (*id, c.kind.clone()))
            .collect();
        Edit {
            sk,
            tol,
            before,
            created: Vec::new(),
            modified: Vec::new(),
            removed: Vec::new(),
            replaced: Vec::new(),
            notes: Vec::new(),
            copied_texts: Vec::new(),
        }
    }

    /// Finishes the edit and reports it.
    pub(crate) fn finish(self) -> ModifyReport {
        let sk = &*self.sk;
        let added_constraints = sk
            .constraints
            .keys()
            .filter(|id| !self.before.contains_key(*id))
            .copied()
            .collect();
        let dropped_constraints = self
            .before
            .iter()
            .filter(|(id, _)| !sk.constraints.contains_key(*id))
            .map(|(id, k)| (*id, k.clone()))
            .collect();
        let mut modified: Vec<EntityId> = Vec::new();
        for m in self.modified {
            if !self.removed.contains(&m) && !self.created.contains(&m) && !modified.contains(&m) {
                modified.push(m);
            }
        }
        ModifyReport {
            created: self.created,
            modified,
            removed: self.removed,
            added_constraints,
            dropped_constraints,
            replaced_constraints: self.replaced,
            notes: self.notes,
            copied_texts: self.copied_texts,
        }
    }

    /// Adds an entity with an arbitrary definition (the sketch only exposes
    /// typed constructors that create their own points).
    pub(crate) fn add_entity(&mut self, e: Entity) -> EntityId {
        let id = self.sk.add_point(Vec2::ZERO);
        self.sk.entities.insert(id, e);
        id
    }

    /// Adds a curve entity and records it as created.
    pub(crate) fn add_curve(&mut self, e: Entity) -> EntityId {
        let id = self.add_entity(e);
        self.created.push(id);
        id
    }

    pub(crate) fn add_point(&mut self, p: Point2) -> EntityId {
        self.sk.add_point(p)
    }

    pub(crate) fn constrain(&mut self, kind: ConstraintKind) -> ConstraintId {
        self.sk.add_constraint(kind)
    }

    /// Deletes a curve (and the points nothing else uses).
    pub(crate) fn remove_curve(&mut self, id: EntityId) {
        self.sk.remove_entity(id);
        self.removed.push(id);
    }

    /// Copies the construction flag from one entity to another.
    pub(crate) fn copy_construction(&mut self, from: EntityId, to: EntityId) {
        self.copy_construction_from(None, from, to);
    }

    /// Copies the construction flag of `from`, an entity of `src` (`None`:
    /// the sketch being edited), to the entity `to` of the sketch being
    /// edited.
    pub(crate) fn copy_construction_from(
        &mut self,
        src: Option<&Sketch>,
        from: EntityId,
        to: EntityId,
    ) {
        let flag = src.unwrap_or(&*self.sk).is_construction(from);
        self.sk.set_construction(to, flag);
    }

    /// Does any curve other than `except` use the point?
    fn used_elsewhere(&self, point: EntityId, except: EntityId) -> bool {
        self.sk
            .entities
            .iter()
            .any(|(id, e)| *id != except && e.points().contains(&point))
    }

    /// Moves one end of a line or arc to `to` and returns the point entity
    /// now at that end. When another curve uses the end point the curve gets
    /// a fresh point and the old one stays with its other users; otherwise
    /// the point itself moves and every constraint that pinned it is dropped.
    pub(crate) fn retarget_end(&mut self, curve: EntityId, which: End, to: Point2) -> EntityId {
        let Some((s, e)) = self.sk.endpoints(curve) else {
            return curve;
        };
        let old = match which {
            End::Start => s,
            End::End => e,
        };
        self.modified.push(curve);
        if self.used_elsewhere(old, curve) {
            let np = self.sk.add_point(to);
            if let Some(Entity::Line { start, end } | Entity::Arc { start, end, .. }) =
                self.sk.entities.get_mut(&curve)
            {
                match which {
                    End::Start => *start = np,
                    End::End => *end = np,
                }
            }
            np
        } else {
            self.sk.set_point(old, to);
            self.sk.drop_constraints_using(&[old]);
            old
        }
    }

    /// Does any curve use the point?
    pub(crate) fn used_by_curve(&self, point: EntityId) -> bool {
        self.sk
            .entities
            .values()
            .any(|e| !matches!(e, Entity::Point { .. }) && e.points().contains(&point))
    }

    /// Is the point mentioned by any constraint?
    pub(crate) fn has_constraints_on(&self, point: EntityId) -> bool {
        self.sk
            .constraints
            .values()
            .any(|c| c.kind.references().contains(&point))
    }

    /// Gives a line or arc a fresh end point at `to` and leaves the old one
    /// where it was.
    pub(crate) fn replace_end(&mut self, curve: EntityId, which: End, to: Point2) -> EntityId {
        let np = self.sk.add_point(to);
        if let Some(Entity::Line { start, end } | Entity::Arc { start, end, .. }) =
            self.sk.entities.get_mut(&curve)
        {
            match which {
                End::Start => *start = np,
                End::End => *end = np,
            }
        }
        self.modified.push(curve);
        np
    }

    /// Merges the point `from` into `into`: constraints on `from` move to
    /// `into` (those that become meaningless, like a point coincident with
    /// itself, are dropped) and `from` is deleted.
    pub(crate) fn merge_point(&mut self, from: EntityId, into: EntityId) {
        let ids: Vec<ConstraintId> = self
            .sk
            .constraints
            .iter()
            .filter(|(_, c)| c.kind.references().contains(&from))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            let Some(c) = self.sk.constraints.get(&id) else {
                continue;
            };
            let mapped = map_refs(&c.kind, &|e| if e == from { into } else { e });
            if is_degenerate(&mapped) {
                self.sk.remove_constraint(id);
            } else if let Some(c) = self.sk.constraints.get_mut(&id) {
                c.kind = mapped;
            }
        }
        self.sk.entities.shift_remove(&from);
        self.sk.meta.shift_remove(&from);
    }

    /// Drops the constraints that depend on the extent of a line (its
    /// length, being the midpoint of it, equal length with another line).
    pub(crate) fn drop_extent_constraints(&mut self, curve: EntityId) {
        let is_line = |id: &EntityId| matches!(self.sk.entities.get(id), Some(Entity::Line { .. }));
        let doomed: Vec<ConstraintId> = self
            .sk
            .constraints
            .iter()
            .filter(|(_, c)| match &c.kind {
                ConstraintKind::Length(l, _) => *l == curve,
                ConstraintKind::Midpoint(_, l) => *l == curve,
                ConstraintKind::Equal(a, b) => {
                    (*a == curve || *b == curve) && is_line(a) && is_line(b)
                }
                _ => false,
            })
            .map(|(id, _)| *id)
            .collect();
        for id in doomed {
            self.sk.remove_constraint(id);
        }
    }

    /// Ties a new end point to the curve that cut it: coincident with one of
    /// its ends when the cut is a T-junction, else on the curve.
    pub(crate) fn connect(&mut self, pt: EntityId, hit: &Hit) {
        match hit.other_pt {
            Some(q) if q != pt => {
                self.constrain(ConstraintKind::Coincident(pt, q));
            }
            Some(_) => {}
            None => {
                if matches!(
                    self.sk.entities.get(&hit.other),
                    Some(Entity::Line { .. } | Entity::Circle { .. } | Entity::Arc { .. })
                ) {
                    self.constrain(ConstraintKind::PointOnCurve(pt, hit.other));
                }
            }
        }
    }
}

/// The constraint with every entity reference passed through `f`.
pub(crate) fn map_refs(kind: &ConstraintKind, f: &dyn Fn(EntityId) -> EntityId) -> ConstraintKind {
    use ConstraintKind::*;
    match kind {
        Coincident(a, b) => Coincident(f(*a), f(*b)),
        PointOnCurve(a, b) => PointOnCurve(f(*a), f(*b)),
        Fix(a) => Fix(f(*a)),
        Horizontal(a) => Horizontal(f(*a)),
        HorizontalPoints(a, b) => HorizontalPoints(f(*a), f(*b)),
        Vertical(a) => Vertical(f(*a)),
        VerticalPoints(a, b) => VerticalPoints(f(*a), f(*b)),
        Parallel(a, b) => Parallel(f(*a), f(*b)),
        Perpendicular(a, b) => Perpendicular(f(*a), f(*b)),
        Equal(a, b) => Equal(f(*a), f(*b)),
        Tangent(a, b) => Tangent(f(*a), f(*b)),
        Concentric(a, b) => Concentric(f(*a), f(*b)),
        Midpoint(a, b) => Midpoint(f(*a), f(*b)),
        Symmetric(a, b, c) => Symmetric(f(*a), f(*b), f(*c)),
        Collinear(a, b) => Collinear(f(*a), f(*b)),
        Distance(a, b, d) => Distance(f(*a), f(*b), *d),
        PointLineDistance(a, b, d) => PointLineDistance(f(*a), f(*b), *d),
        LinearDiameter(a, b, d) => LinearDiameter(f(*a), f(*b), *d),
        HorizontalDistance(a, b, d) => HorizontalDistance(f(*a), f(*b), *d),
        VerticalDistance(a, b, d) => VerticalDistance(f(*a), f(*b), *d),
        Length(a, d) => Length(f(*a), *d),
        Angle(a, b, d) => Angle(f(*a), f(*b), *d),
        Radius(a, d) => Radius(f(*a), *d),
        Diameter(a, d) => Diameter(f(*a), *d),
        ConcentricDistance(a, b, d) => ConcentricDistance(f(*a), f(*b), *d),
        Offset(pairs, d) => Offset(
            pairs
                .iter()
                .map(|p| crate::constraint::OffsetPair {
                    parent: f(p.parent),
                    child: f(p.child),
                    side: p.side,
                })
                .collect(),
            *d,
        ),
        Curvature(a, b) => Curvature(f(*a), f(*b)),
    }
}

/// Does the constraint relate a point to itself (after a merge)?
pub(crate) fn is_degenerate(kind: &ConstraintKind) -> bool {
    use ConstraintKind::*;
    matches!(
        kind,
        Coincident(a, b)
            | HorizontalPoints(a, b)
            | VerticalPoints(a, b)
            | Distance(a, b, _)
            | HorizontalDistance(a, b, _)
            | VerticalDistance(a, b, _)
            | Symmetric(a, b, _)
            if a == b
    )
}

/// Size of the sketch used to bound ray searches.
pub(crate) fn sketch_extent(sk: &Sketch) -> f64 {
    let b = sk.bbox();
    if b.is_empty() { 0.0 } else { b.diagonal() }
}

/// Point of a point entity, as a modify error on failure.
pub(crate) fn point_of(sk: &Sketch, id: EntityId) -> ModifyResult<Point2> {
    sk.point(id).map_err(|_| ModifyError::UnknownEntity(id))
}

#[cfg(test)]
mod free_tests;
#[cfg(test)]
mod tests;

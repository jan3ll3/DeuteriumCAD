//! Sketch entities and the [`Sketch`] container.

use crate::constraint::{Constraint, ConstraintId, ConstraintKind};
use crate::{SketchError, SketchResult};
use cad_geom::curve2::{Circle2, Ellipse2, Line2, Polyline2};
use cad_geom::{Curve2, Nurbs};
use cad_math::{Aabb2, DVec4, Interval, Point2, Vec2, wrap_tau};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

/// Identifier of a sketch entity (stable for the life of the sketch).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EntityId(pub u32);

/// A sketch entity. Curves refer to the points that define them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Entity {
    /// A free point.
    Point {
        /// Position.
        pos: Point2,
    },
    /// Line segment between two points.
    Line {
        /// Start point.
        start: EntityId,
        /// End point.
        end: EntityId,
    },
    /// Circle with a centre point and radius.
    Circle {
        /// Centre point.
        center: EntityId,
        /// Radius.
        radius: f64,
    },
    /// Counter-clockwise arc from `start` to `end` about `center`.
    Arc {
        /// Centre point.
        center: EntityId,
        /// Start point.
        start: EntityId,
        /// End point.
        end: EntityId,
    },
    /// Ellipse about `center`: the semi-axis along `major - center` has the
    /// length of that vector and the perpendicular semi-axis is `minor`.
    /// The major-axis end is a point of the sketch, so the ellipse's size and
    /// direction can be constrained like any other geometry, and `minor` is a
    /// solver variable (radius and diameter dimensions drive it). `minor` may
    /// exceed the length of `major - center`, in which case the roles of the
    /// two axes swap.
    Ellipse {
        /// Centre point.
        center: EntityId,
        /// Point at the end of the semi-axis that fixes the ellipse's
        /// direction and first semi-axis length.
        major: EntityId,
        /// Semi-axis perpendicular to `major - center`.
        minor: f64,
    },
    /// B-spline over a list of points: with `fit` the curve passes through
    /// them (interpolation, chord-length parameters), otherwise they are the
    /// control points of a clamped uniform B-spline.
    Spline {
        /// Fit points or control points.
        points: Vec<EntityId>,
        /// Degree (clamped to the number of points minus one).
        degree: usize,
        /// Closed spline? The curve returns to its first point: smoothly
        /// for a fit point spline (the same derivative on both sides of the
        /// seam), with a corner for a control
        /// point spline.
        closed: bool,
        /// Are `points` fit points (the curve passes through them) rather
        /// than control points? Files written before this flag existed
        /// hold control-point splines.
        #[serde(default)]
        fit: bool,
        /// Tangent handles of a fit point spline: the index of a fit point
        /// and a (construction) line centred on it; the curve's tangent
        /// there follows the line, which can be constrained like any line,
        /// and the line's length weights the tangent (a longer handle keeps
        /// the curve along the tangent for longer).
        #[serde(default)]
        handles: Vec<(usize, EntityId)>,
        /// Curvature handles of a fit point spline: the index of a fit point
        /// and a (construction) arc ending on it, held tangent to the
        /// point's tangent handle; the curve's curvature there is the
        /// arc's (one over its radius, bending towards its centre).
        #[serde(default)]
        curvature: Vec<(usize, EntityId)>,
        /// Knots of a control point spline whose knots are no longer
        /// uniform (after Insert Spline Control Point); `None`: clamped
        /// uniform.
        #[serde(default)]
        knots: Option<Vec<f64>>,
    },
    /// Conic arc from `start` to `end`, tangent at its ends to the lines
    /// towards `apex`: the rational quadratic Bézier
    /// with control points start, apex, end and middle weight
    /// `rho / (1 - rho)`. `rho` (0 < rho < 1) is where the curve crosses
    /// the line from the middle of the chord to the apex, as a fraction of
    /// that line: below 0.5 an elliptical arc, 0.5 a parabola, above a
    /// hyperbola.
    Conic {
        /// Start point.
        start: EntityId,
        /// End point.
        end: EntityId,
        /// Where the end tangents meet.
        apex: EntityId,
        /// Shape (0 < rho < 1).
        rho: f64,
    },
}

/// Per-entity flags.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EntityMeta {
    /// Construction geometry is ignored by profile extraction.
    pub construction: bool,
    /// The entity was projected/referenced from existing model geometry.
    pub reference: bool,
    /// A centerline (lines only): it bounds profiles like normal geometry,
    /// serves as an axis (Revolve and Mirror take it, a dimension to it is a
    /// linear diameter) and is drawn dash-dot.
    #[serde(default)]
    pub centerline: bool,
}

/// A sketch: entities and constraints.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sketch {
    /// Entities in creation order.
    pub entities: IndexMap<EntityId, Entity>,
    /// Flags per entity.
    pub meta: IndexMap<EntityId, EntityMeta>,
    /// Constraints in creation order.
    pub constraints: IndexMap<ConstraintId, Constraint>,
    /// Texts (see [`crate::text`]).
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub texts: IndexMap<crate::text::TextId, crate::text::SketchText>,
    /// Associative patterns (see [`crate::pattern`]).
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub patterns: IndexMap<crate::pattern::PatternId, crate::pattern::SketchPattern>,
    next_entity: u32,
    next_constraint: u32,
    #[serde(default)]
    pub(crate) next_text: u32,
    #[serde(default)]
    pub(crate) next_pattern: u32,
}

/// Geometry of a sketch curve for display and profile extraction.
#[derive(Clone, Debug, PartialEq)]
pub struct CurveGeom {
    /// Curve.
    pub curve: Curve2,
    /// Parameter range.
    pub interval: Interval,
}

impl Sketch {
    /// Id of the projected origin point every document sketch starts with
    /// (a reference point the solver keeps at (0, 0)).
    pub const ORIGIN: EntityId = EntityId(u32::MAX);

    /// Empty sketch.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sketch with the projected origin point, as the document creates it.
    pub fn with_origin() -> Self {
        let mut s = Self::new();
        s.add_origin();
        s
    }

    /// Adds the projected origin point if the sketch lacks it.
    pub fn add_origin(&mut self) {
        if !self.entities.contains_key(&Self::ORIGIN) {
            self.entities
                .insert_before(0, Self::ORIGIN, Entity::Point { pos: Point2::ZERO });
            self.meta.insert_before(
                0,
                Self::ORIGIN,
                EntityMeta {
                    construction: false,
                    reference: true,
                    centerline: false,
                },
            );
        }
    }

    /// Is the entity reference geometry (the origin point, projected
    /// geometry)? Reference geometry is pinned by the solver.
    pub fn is_reference(&self, id: EntityId) -> bool {
        self.meta.get(&id).is_some_and(|m| m.reference)
    }

    /// Adds a reference point (pinned where it is by the solver).
    pub fn add_reference_point(&mut self, pos: Point2) -> EntityId {
        let id = self.insert(Entity::Point { pos });
        if let Some(m) = self.meta.get_mut(&id) {
            m.reference = true;
        }
        id
    }

    /// Circle on an existing centre point.
    pub fn add_circle_on(&mut self, center: EntityId, radius: f64) -> EntityId {
        self.insert(Entity::Circle { center, radius })
    }

    /// Counter-clockwise arc on existing centre, start and end points.
    pub fn add_arc_on(&mut self, center: EntityId, start: EntityId, end: EntityId) -> EntityId {
        self.insert(Entity::Arc { center, start, end })
    }

    /// Ellipse on an existing centre and major-axis end point.
    pub fn add_ellipse_on(&mut self, center: EntityId, major: EntityId, minor: f64) -> EntityId {
        self.insert(Entity::Ellipse {
            center,
            major,
            minor,
        })
    }

    /// Conic on existing start, end and apex points (see [`Entity::Conic`]).
    pub fn add_conic_on(
        &mut self,
        start: EntityId,
        end: EntityId,
        apex: EntityId,
        rho: f64,
    ) -> EntityId {
        self.insert(Entity::Conic {
            start,
            end,
            apex,
            rho,
        })
    }

    /// Conic through new start, end and apex points.
    pub fn add_conic(&mut self, start: Point2, end: Point2, apex: Point2, rho: f64) -> EntityId {
        let (a, b, c) = (
            self.add_point(start),
            self.add_point(end),
            self.add_point(apex),
        );
        self.add_conic_on(a, b, c, rho)
    }

    /// Cubic spline on existing points (fit points when `fit`).
    pub fn add_spline_on(&mut self, points: Vec<EntityId>, closed: bool, fit: bool) -> EntityId {
        self.insert(Entity::Spline {
            points,
            degree: 3,
            closed,
            fit,
            handles: Vec::new(),
            curvature: Vec::new(),
            knots: None,
        })
    }

    /// Marks an entity as reference geometry (pinned by the solver) or not.
    pub fn set_reference(&mut self, id: EntityId, reference: bool) {
        if let Some(m) = self.meta.get_mut(&id) {
            m.reference = reference;
        }
    }

    fn alloc(&mut self) -> EntityId {
        let id = EntityId(self.next_entity);
        self.next_entity += 1;
        id
    }

    /// Adds an entity built by the caller (its points must already be in
    /// the sketch): importers that make many curves on shared points.
    pub fn add_entity(&mut self, e: Entity) -> EntityId {
        self.insert(e)
    }

    pub(crate) fn insert(&mut self, e: Entity) -> EntityId {
        let id = self.alloc();
        self.entities.insert(id, e);
        self.meta.insert(id, EntityMeta::default());
        id
    }

    /// Adds a free point.
    pub fn add_point(&mut self, pos: Point2) -> EntityId {
        self.insert(Entity::Point { pos })
    }

    /// Adds a line with new endpoints.
    pub fn add_line(&mut self, a: Point2, b: Point2) -> EntityId {
        let s = self.add_point(a);
        let e = self.add_point(b);
        self.insert(Entity::Line { start: s, end: e })
    }

    /// Adds a line between existing points.
    pub fn add_line_between(&mut self, start: EntityId, end: EntityId) -> EntityId {
        self.insert(Entity::Line { start, end })
    }

    /// Adds a circle with a new centre point.
    pub fn add_circle(&mut self, center: Point2, radius: f64) -> EntityId {
        let c = self.add_point(center);
        self.insert(Entity::Circle { center: c, radius })
    }

    /// Adds a counter-clockwise arc from `start` to `end` about `center`
    /// with new points. The end point is projected onto the circle through
    /// `start` so the arc is consistent.
    pub fn add_arc(&mut self, center: Point2, start: Point2, end: Point2) -> EntityId {
        let r = start.distance(center);
        let end = if end.distance(center) > 0.0 {
            center + (end - center).normalize() * r
        } else {
            start
        };
        let c = self.add_point(center);
        let s = self.add_point(start);
        let e = self.add_point(end);
        self.insert(Entity::Arc {
            center: c,
            start: s,
            end: e,
        })
    }

    /// Adds an arc through three points (start, mid, end). Orientation is
    /// chosen so the arc passes through `mid`.
    pub fn add_arc_3pt(&mut self, start: Point2, mid: Point2, end: Point2) -> Option<EntityId> {
        let (center, _) = circumcircle(start, mid, end)?;
        // Counter-clockwise from start to end must pass through mid.
        let a0 = (start - center).to_angle();
        let a1 = (end - center).to_angle();
        let am = (mid - center).to_angle();
        let sweep_end = wrap_tau(a1 - a0);
        let sweep_mid = wrap_tau(am - a0);
        let (s, e) = if sweep_mid < sweep_end {
            (start, end)
        } else {
            (end, start)
        };
        Some(self.add_arc(center, s, e))
    }

    /// Adds a rectangle from two corners: four lines with coincident
    /// corners and horizontal/vertical constraints. Returns the line ids.
    pub fn add_rectangle(&mut self, a: Point2, b: Point2) -> [EntityId; 4] {
        let p0 = self.add_point(Vec2::new(a.x, a.y));
        let p1 = self.add_point(Vec2::new(b.x, a.y));
        let p2 = self.add_point(Vec2::new(b.x, b.y));
        let p3 = self.add_point(Vec2::new(a.x, b.y));
        let l0 = self.add_line_between(p0, p1);
        let l1 = self.add_line_between(p1, p2);
        let l2 = self.add_line_between(p2, p3);
        let l3 = self.add_line_between(p3, p0);
        self.add_constraint(ConstraintKind::Horizontal(l0));
        self.add_constraint(ConstraintKind::Vertical(l1));
        self.add_constraint(ConstraintKind::Horizontal(l2));
        self.add_constraint(ConstraintKind::Vertical(l3));
        [l0, l1, l2, l3]
    }

    /// Adds a polyline (open or closed) sharing endpoints between segments.
    pub fn add_polyline(&mut self, pts: &[Point2], closed: bool) -> Vec<EntityId> {
        if pts.len() < 2 {
            return vec![];
        }
        let ids: Vec<EntityId> = pts.iter().map(|&p| self.add_point(p)).collect();
        let mut lines = Vec::new();
        for i in 0..ids.len() - 1 {
            lines.push(self.add_line_between(ids[i], ids[i + 1]));
        }
        if closed && ids.len() > 2 {
            lines.push(self.add_line_between(ids[ids.len() - 1], ids[0]));
        }
        lines
    }

    /// Adds a spline with new control points (cubic where there are enough
    /// points). See `add_spline_fit` and `add_spline_control` in
    /// [`crate::create`] for the fit point and control point variants.
    pub fn add_spline(&mut self, pts: &[Point2], closed: bool) -> EntityId {
        let ids: Vec<EntityId> = pts.iter().map(|&p| self.add_point(p)).collect();
        let degree = 3.min(pts.len().saturating_sub(1)).max(1);
        self.insert(Entity::Spline {
            points: ids,
            degree,
            closed,
            fit: false,
            handles: Vec::new(),
            curvature: Vec::new(),
            knots: None,
        })
    }

    /// Adds a constraint, returning its id.
    pub fn add_constraint(&mut self, kind: ConstraintKind) -> ConstraintId {
        let id = ConstraintId(self.next_constraint);
        self.next_constraint += 1;
        self.constraints.insert(id, Constraint::new(kind));
        id
    }

    /// Adds a driven (reference) dimension holding the current measurement.
    /// Returns `None` (and adds nothing) when `kind` is not a dimension.
    pub fn add_driven_dimension(&mut self, kind: ConstraintKind) -> Option<ConstraintId> {
        if !kind.is_dimension() {
            return None;
        }
        let id = self.add_constraint(kind);
        self.set_driven(id, true);
        Some(id)
    }

    /// Makes a dimension driven (it then measures the geometry: the current
    /// measurement is stored right away) or driving (it keeps its value, so
    /// a dimension that was just measured holds the geometry where it is).
    /// Returns false when the constraint does not exist or is not a
    /// dimension.
    pub fn set_driven(&mut self, id: ConstraintId, driven: bool) -> bool {
        let Some(c) = self.constraints.get(&id) else {
            return false;
        };
        if !c.kind.is_dimension() {
            return false;
        }
        let measured = c.kind.measure(self);
        let c = &mut self.constraints[&id];
        c.driven = driven;
        if driven && let Some(v) = measured {
            c.kind.set_value(v);
        }
        true
    }

    /// Stores the current measurement in every driven dimension. The solver
    /// does this after each solve; call it after moving geometry by hand.
    pub fn update_driven(&mut self) {
        let measured: Vec<(ConstraintId, f64)> = self
            .constraints
            .iter()
            .filter(|(_, c)| c.is_driven_dimension())
            .filter_map(|(id, c)| Some((*id, c.kind.measure(self)?)))
            .collect();
        for (id, v) in measured {
            self.constraints[&id].kind.set_value(v);
        }
    }

    /// Removes a constraint.
    pub fn remove_constraint(&mut self, id: ConstraintId) {
        self.constraints.shift_remove(&id);
    }

    /// Removes an entity, its owned points (if no other curve uses them)
    /// and constraints that reference it.
    pub fn remove_entity(&mut self, id: EntityId) {
        if id == Self::ORIGIN {
            return;
        }
        let Some(e) = self.entities.shift_remove(&id) else {
            return;
        };
        self.meta.shift_remove(&id);
        // Curves built on a deleted point go with it, so nothing is left
        // pointing at a point that no longer exists.
        if let Entity::Point { .. } = e {
            let dependants: Vec<EntityId> = self
                .entities
                .iter()
                .filter(|(_, o)| o.points().contains(&id))
                .map(|(k, _)| *k)
                .collect();
            for d in dependants {
                self.remove_entity(d);
            }
        }
        // A spline's tangent and curvature handles go with it.
        if let Entity::Spline {
            handles, curvature, ..
        } = &e
        {
            for (_, l) in handles.iter().chain(curvature) {
                self.remove_entity(*l);
            }
        }
        let owned: Vec<EntityId> = match &e {
            Entity::Point { .. } => vec![],
            Entity::Line { start, end } => vec![*start, *end],
            Entity::Circle { center, .. } => vec![*center],
            Entity::Arc { center, start, end } => vec![*center, *start, *end],
            Entity::Ellipse { center, major, .. } => vec![*center, *major],
            Entity::Spline { points, .. } => points.clone(),
            Entity::Conic {
                start, end, apex, ..
            } => vec![*start, *end, *apex],
        };
        let mut gone = vec![id];
        for p in owned {
            let used = self.entities.values().any(|o| o.points().contains(&p));
            if !used {
                self.entities.shift_remove(&p);
                self.meta.shift_remove(&p);
                gone.push(p);
            }
        }
        self.drop_constraints_using(&gone);
        self.drop_texts_using(&gone);
        // The copies of a pattern source that went go with it.
        for orphan in self.drop_patterns_using(&gone) {
            self.remove_entity(orphan);
        }
    }

    /// Removes the references to the entities in `gone` from the
    /// constraints (see [`ConstraintKind::without`]): an offset keeps its
    /// other pairs, every other constraint that used one goes.
    pub fn drop_constraints_using(&mut self, gone: &[EntityId]) {
        self.constraints.retain(|_, c| match c.kind.without(gone) {
            Some(k) => {
                c.kind = k;
                true
            }
            None => false,
        });
    }

    /// Position of a point entity.
    pub fn point(&self, id: EntityId) -> SketchResult<Point2> {
        match self.entities.get(&id) {
            Some(Entity::Point { pos }) => Ok(*pos),
            Some(_) => Err(SketchError::BadReference("point")),
            None => Err(SketchError::UnknownEntity(id)),
        }
    }

    /// Sets the position of a point entity.
    pub fn set_point(&mut self, id: EntityId, p: Point2) {
        if let Some(Entity::Point { pos }) = self.entities.get_mut(&id) {
            *pos = p;
        }
    }

    /// Radius of a circle or arc; for an ellipse the semi-minor radius (the
    /// value radius and diameter dimensions drive).
    pub fn radius(&self, id: EntityId) -> SketchResult<f64> {
        match self.entities.get(&id) {
            Some(Entity::Circle { radius, .. }) => Ok(*radius),
            Some(Entity::Arc { center, start, .. }) => {
                Ok(self.point(*start)?.distance(self.point(*center)?))
            }
            Some(Entity::Ellipse { minor, .. }) => Ok(*minor),
            Some(_) => Err(SketchError::BadReference("radius")),
            None => Err(SketchError::UnknownEntity(id)),
        }
    }

    /// Centre point id of a circle, arc or ellipse.
    pub fn center_of(&self, id: EntityId) -> Option<EntityId> {
        match self.entities.get(&id)? {
            Entity::Circle { center, .. }
            | Entity::Arc { center, .. }
            | Entity::Ellipse { center, .. } => Some(*center),
            _ => None,
        }
    }

    /// Endpoints of a line or arc.
    pub fn endpoints(&self, id: EntityId) -> Option<(EntityId, EntityId)> {
        match self.entities.get(&id)? {
            Entity::Line { start, end } | Entity::Arc { start, end, .. } => Some((*start, *end)),
            _ => None,
        }
    }

    /// The end points of an open curve: a line, an arc, a conic or an open
    /// spline (its first and last point). `None` for points, circles,
    /// ellipses and closed splines, which have no ends.
    pub fn curve_ends(&self, id: EntityId) -> Option<(EntityId, EntityId)> {
        match self.entities.get(&id)? {
            Entity::Line { start, end }
            | Entity::Arc { start, end, .. }
            | Entity::Conic { start, end, .. } => Some((*start, *end)),
            Entity::Spline {
                points,
                closed: false,
                ..
            } if points.len() >= 2 => Some((*points.first()?, *points.last()?)),
            _ => None,
        }
    }

    /// Is the entity a curve (not a point)?
    pub fn is_curve(&self, id: EntityId) -> bool {
        !matches!(self.entities.get(&id), Some(Entity::Point { .. }) | None)
    }

    /// Geometry of a curve entity.
    pub fn curve(&self, id: EntityId) -> Option<CurveGeom> {
        match self.entities.get(&id)? {
            Entity::Point { .. } => None,
            Entity::Line { start, end } => {
                let a = self.point(*start).ok()?;
                let b = self.point(*end).ok()?;
                let len = a.distance(b);
                let line = Line2::through(a, b).unwrap_or(Line2 {
                    origin: a,
                    dir: Vec2::X,
                });
                Some(CurveGeom {
                    curve: Curve2::Line(line),
                    interval: Interval::raw(0.0, len),
                })
            }
            Entity::Circle { center, radius } => {
                let c = self.point(*center).ok()?;
                Some(CurveGeom {
                    curve: Curve2::Circle(Circle2::new(c, *radius)),
                    interval: Interval::raw(0.0, TAU),
                })
            }
            Entity::Arc { center, start, end } => {
                let c = self.point(*center).ok()?;
                let s = self.point(*start).ok()?;
                let e = self.point(*end).ok()?;
                let r = s.distance(c);
                let a0 = (s - c).to_angle();
                let a1 = (e - c).to_angle();
                let mut sweep = wrap_tau(a1 - a0);
                if sweep <= 1e-12 {
                    sweep = TAU;
                }
                Some(CurveGeom {
                    curve: Curve2::Circle(Circle2::new(c, r)),
                    interval: Interval::raw(a0, a0 + sweep),
                })
            }
            Entity::Ellipse {
                center,
                major,
                minor,
            } => {
                let c = self.point(*center).ok()?;
                let axis = self.point(*major).ok()? - c;
                let a = axis.length();
                if a <= 1e-12 || *minor <= 1e-12 {
                    return None;
                }
                Some(CurveGeom {
                    curve: Curve2::Ellipse(Ellipse2 {
                        center: c,
                        xdir: axis / a,
                        a,
                        b: *minor,
                        cw: false,
                    }),
                    interval: Interval::raw(0.0, TAU),
                })
            }
            Entity::Spline {
                points,
                degree,
                closed,
                fit,
                knots,
                ..
            } => {
                let mut pts: Vec<cad_math::Vec3> = points
                    .iter()
                    .filter_map(|p| self.point(*p).ok())
                    .map(|p| cad_math::Vec3::new(p.x, p.y, 0.0))
                    .collect();
                if pts.len() < 2 {
                    return None;
                }
                let n = if *fit {
                    let derivs = self.spline_derivs(id);
                    let d2 = self.spline_derivs2(id);
                    let curved = d2.len() == pts.len() && d2.iter().any(Option::is_some);
                    if *closed && pts.len() > 2 && derivs.len() == pts.len() {
                        if curved {
                            Nurbs::interpolate_closed_hermite(&pts, &derivs, &d2, *degree).ok()?
                        } else {
                            Nurbs::interpolate_closed(&pts, &derivs, *degree).ok()?
                        }
                    } else if derivs.len() == pts.len() {
                        if curved {
                            Nurbs::interpolate_hermite(&pts, &derivs, &d2, *degree).ok()?
                        } else {
                            Nurbs::interpolate_with_derivs(&pts, &derivs, *degree).ok()?
                        }
                    } else {
                        Nurbs::interpolate(&pts, (*degree).clamp(1, pts.len() - 1)).ok()?
                    }
                } else {
                    if *closed && pts.len() > 2 {
                        // Return to the first point for a closed look.
                        let first = pts[0];
                        pts.push(first);
                    }
                    let degree = (*degree).clamp(1, pts.len() - 1);
                    match knots {
                        Some(k) if k.len() == pts.len() + degree + 1 => {
                            Nurbs::from_points(degree, k.clone(), &pts).ok()?
                        }
                        _ => Nurbs::clamped_uniform(degree, &pts).ok()?,
                    }
                };
                let iv = n.domain();
                Some(CurveGeom {
                    curve: Curve2::BSpline(n),
                    interval: iv,
                })
            }
            Entity::Conic {
                start,
                end,
                apex,
                rho,
            } => {
                let n = conic_nurbs(
                    self.point(*start).ok()?,
                    self.point(*apex).ok()?,
                    self.point(*end).ok()?,
                    *rho,
                )?;
                Some(CurveGeom {
                    curve: Curve2::BSpline(n),
                    interval: Interval::raw(0.0, 1.0),
                })
            }
        }
    }

    /// The fit or control points of a spline (empty for other entities).
    pub fn spline_points(&self, id: EntityId) -> Vec<EntityId> {
        match self.entities.get(&id) {
            Some(Entity::Spline { points, .. }) => points.clone(),
            _ => Vec::new(),
        }
    }

    /// The spline whose tangent handle `line` is, with the fit point index.
    pub fn handle_owner(&self, line: EntityId) -> Option<(EntityId, usize)> {
        self.entities.iter().find_map(|(id, e)| match e {
            Entity::Spline { handles, .. } => handles
                .iter()
                .find(|(_, l)| *l == line)
                .map(|(i, _)| (*id, *i)),
            _ => None,
        })
    }

    /// The tangent handle line of fit point `index` of spline `id`.
    pub fn handle_owner_line(&self, id: EntityId, index: usize) -> Option<EntityId> {
        match self.entities.get(&id)? {
            Entity::Spline { handles, .. } => handles
                .iter()
                .find(|(i, l)| *i == index && self.entities.contains_key(l))
                .map(|(_, l)| *l),
            _ => None,
        }
    }

    /// The spline whose curvature handle `arc` is, with the fit point index.
    pub fn curvature_owner(&self, arc: EntityId) -> Option<(EntityId, usize)> {
        self.entities.iter().find_map(|(id, e)| match e {
            Entity::Spline { curvature, .. } => curvature
                .iter()
                .find(|(_, a)| *a == arc)
                .map(|(i, _)| (*id, *i)),
            _ => None,
        })
    }

    /// The curvature handle arc of fit point `index` of spline `id`.
    pub fn curvature_handle(&self, id: EntityId, index: usize) -> Option<EntityId> {
        match self.entities.get(&id)? {
            Entity::Spline { curvature, .. } => curvature
                .iter()
                .find(|(i, a)| *i == index && self.entities.contains_key(a))
                .map(|(_, a)| *a),
            _ => None,
        }
    }

    /// The second derivatives a fit point spline is interpolated with, one
    /// per fit point (`None`: free): at a fit point with a curvature handle
    /// and a prescribed tangent, the curvature of the handle's arc along
    /// the normal (no tangential acceleration): `k |C'|^2 N`, with `N` the
    /// left normal and `k` positive when the arc's centre is on the left.
    pub fn spline_derivs2(&self, id: EntityId) -> Vec<Option<cad_math::Vec3>> {
        let Some(Entity::Spline {
            points, curvature, ..
        }) = self.entities.get(&id)
        else {
            return Vec::new();
        };
        let mut out = vec![None; points.len()];
        if curvature.is_empty() {
            return out;
        }
        let d1 = self.spline_derivs(id);
        for (i, arc) in curvature {
            let (Some(Some(d)), Some(Entity::Arc { center, .. })) =
                (d1.get(*i), self.entities.get(arc))
            else {
                continue;
            };
            let (Ok(p), Ok(c)) = (self.point(points[*i]), self.point(*center)) else {
                continue;
            };
            let r = p.distance(c);
            let d = Vec2::new(d.x, d.y);
            let Some(t) = d.try_normalize() else { continue };
            if r <= 1e-12 {
                continue;
            }
            let k = t.perp_dot(c - p).signum() / r;
            let n = t.perp() * (k * d.length_squared());
            out[*i] = Some(cad_math::Vec3::new(n.x, n.y, 0.0));
        }
        out
    }

    /// Are two points the same or held together by a coincidence?
    pub fn joined(&self, a: EntityId, b: EntityId) -> bool {
        a == b
            || self.constraints.values().any(|c| {
                matches!(c.kind, crate::ConstraintKind::Coincident(x, y)
                    if (x == a && y == b) || (x == b && y == a))
            })
    }

    /// The derivatives a fit point spline is interpolated with, one per fit
    /// point (`None`: free): along its tangent handles, and at an end point
    /// along the line, arc or circle it is held tangent to (a Tangent
    /// constraint with a curve that ends there). The magnitude is the total
    /// chord length (the natural speed of the normalised parameter); the
    /// sense follows the spline's direction.
    pub fn spline_derivs(&self, id: EntityId) -> Vec<Option<cad_math::Vec3>> {
        let Some(Entity::Spline {
            points,
            closed,
            handles,
            ..
        }) = self.entities.get(&id)
        else {
            return Vec::new();
        };
        let q: Vec<Point2> = points.iter().filter_map(|p| self.point(*p).ok()).collect();
        let n = q.len();
        if n < 2 || n != points.len() {
            return Vec::new();
        }
        let open: f64 = q.windows(2).map(|w| w[0].distance(w[1])).sum();
        let mut total = open;
        if *closed && n > 2 {
            total += q[n - 1].distance(q[0]);
        }
        let mut out: Vec<Option<cad_math::Vec3>> = vec![None; n];
        let along = |i: usize| -> Vec2 {
            // The direction the spline runs through point i.
            let prev = if i > 0 {
                q[i - 1]
            } else if *closed {
                q[n - 1]
            } else {
                q[i]
            };
            let next = if i + 1 < n {
                q[i + 1]
            } else if *closed {
                q[0]
            } else {
                q[i]
            };
            next - prev
        };
        let set = |out: &mut Vec<Option<cad_math::Vec3>>, i: usize, u: Vec2| {
            out[i] = Some(cad_math::Vec3::new(u.x, u.y, 0.0) * total);
        };
        // A handle line has no sense: the spline keeps the way it runs. Its
        // length weights the tangent: the default handle (a fifth of the
        // chord length) gives the natural speed of the parameter, a handle
        // twice as long twice that.
        let put = |out: &mut Vec<Option<cad_math::Vec3>>, i: usize, dir: Vec2| {
            let Some(u) = dir.try_normalize() else {
                return;
            };
            let weight = if open > 0.0 {
                dir.length() * 5.0 / open
            } else {
                1.0
            };
            let u = if u.dot(along(i)) < 0.0 { -u } else { u };
            out[i] = Some(cad_math::Vec3::new(u.x, u.y, 0.0) * (total * weight));
        };
        let line_dir = |l: EntityId| -> Option<Vec2> {
            match self.entities.get(&l)? {
                Entity::Line { start, end } => {
                    Some(self.point(*end).ok()? - self.point(*start).ok()?)
                }
                _ => None,
            }
        };
        for (i, l) in handles {
            if *i < n
                && let Some(d) = line_dir(*l)
            {
                put(&mut out, *i, d);
            }
        }
        if !*closed {
            for c in self.constraints.values() {
                let crate::ConstraintKind::Tangent(a, b) = c.kind else {
                    continue;
                };
                let other = if a == id {
                    b
                } else if b == id {
                    a
                } else {
                    continue;
                };
                // The spline leaves its first point the way the curve runs
                // away from the joint, and arrives at its last point the
                // opposite way: smooth through the joint either way.
                for (i, end, sense) in [(0, points[0], 1.0), (n - 1, points[n - 1], -1.0)] {
                    if out[i].is_some() {
                        continue;
                    }
                    if let Some(u) = self
                        .tangent_where(other, end)
                        .and_then(|d| d.try_normalize())
                    {
                        set(&mut out, i, u * sense);
                    }
                }
            }
        }
        out
    }

    /// The direction a line or arc runs on past its end `p` (the tangent
    /// pointing away from the curve): `None` when `p` is not one of its ends.
    pub fn tangent_where(&self, curve: EntityId, p: EntityId) -> Option<Vec2> {
        let at = self.point(p).ok()?;
        match self.entities.get(&curve)? {
            Entity::Line { start, end } => {
                let d = self.point(*end).ok()? - self.point(*start).ok()?;
                if self.joined(*end, p) {
                    Some(d)
                } else if self.joined(*start, p) {
                    Some(-d)
                } else {
                    None
                }
            }
            Entity::Arc { center, start, end } => {
                // Arcs run counter-clockwise from start to end.
                let ccw = (at - self.point(*center).ok()?).perp();
                if self.joined(*end, p) {
                    Some(ccw)
                } else if self.joined(*start, p) {
                    Some(-ccw)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Polyline approximation of a curve entity (for picking and display).
    pub fn polyline(&self, id: EntityId, tol: &cad_geom::TessTol) -> Vec<Point2> {
        let Some(g) = self.curve(id) else {
            return vec![];
        };
        g.curve
            .tessellate(g.interval, tol)
            .into_iter()
            .map(|t| g.curve.eval(t))
            .collect()
    }

    /// Bounding box of all entities.
    pub fn bbox(&self) -> Aabb2 {
        let mut b = Aabb2::EMPTY;
        for (id, e) in &self.entities {
            match e {
                Entity::Point { pos } => b.add_point(*pos),
                _ => {
                    if let Some(g) = self.curve(*id) {
                        match g.curve {
                            // Exact extent of a full ellipse.
                            Curve2::Ellipse(el) => {
                                let (c, s) = (el.xdir.x, el.xdir.y);
                                let hx = ((el.a * c).powi(2) + (el.b * s).powi(2)).sqrt();
                                let hy = ((el.a * s).powi(2) + (el.b * c).powi(2)).sqrt();
                                b.add_point(el.center + Vec2::new(hx, hy));
                                b.add_point(el.center - Vec2::new(hx, hy));
                            }
                            _ => b.add_box(&g.curve.bbox(g.interval)),
                        }
                    }
                }
            }
        }
        b
    }

    /// All point entities with their positions.
    pub fn points(&self) -> impl Iterator<Item = (EntityId, Point2)> + '_ {
        self.entities.iter().filter_map(|(id, e)| match e {
            Entity::Point { pos } => Some((*id, *pos)),
            _ => None,
        })
    }

    /// Curve entities.
    pub fn curves(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.entities
            .iter()
            .filter(|(_, e)| !matches!(e, Entity::Point { .. }))
            .map(|(id, _)| *id)
    }

    /// Nearest point entity within `radius` of `p`.
    pub fn nearest_point(&self, p: Point2, radius: f64) -> Option<(EntityId, f64)> {
        let mut best: Option<(EntityId, f64)> = None;
        for (id, pos) in self.points() {
            let d = pos.distance(p);
            if d <= radius && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((id, d));
            }
        }
        best
    }

    /// A number that changes whenever entity `id`'s geometry changes: its
    /// kind, its points' positions and its own values (radius, rho, degree,
    /// knots...). Equal fingerprints mean the same curve, for caches of
    /// tessellations and the like.
    pub fn geometry_fingerprint(&self, id: EntityId) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let e = self.entities.get(&id)?;
        let mut h = std::hash::DefaultHasher::new();
        std::mem::discriminant(e).hash(&mut h);
        for p in e.points() {
            let q = self.point(p).ok()?;
            q.x.to_bits().hash(&mut h);
            q.y.to_bits().hash(&mut h);
        }
        match e {
            Entity::Point { pos } => {
                pos.x.to_bits().hash(&mut h);
                pos.y.to_bits().hash(&mut h);
            }
            Entity::Circle { radius, .. } => radius.to_bits().hash(&mut h),
            Entity::Ellipse { minor, .. } => minor.to_bits().hash(&mut h),
            Entity::Conic { rho, .. } => rho.to_bits().hash(&mut h),
            Entity::Spline {
                degree,
                closed,
                fit,
                handles,
                knots,
                curvature,
                ..
            } => {
                degree.hash(&mut h);
                closed.hash(&mut h);
                fit.hash(&mut h);
                for (i, l) in handles.iter().chain(curvature.iter()) {
                    i.hash(&mut h);
                    // A handle shapes the curve: its line's ends count.
                    if let Some((a, b)) = self.endpoints(*l) {
                        for p in [a, b] {
                            if let Ok(q) = self.point(p) {
                                q.x.to_bits().hash(&mut h);
                                q.y.to_bits().hash(&mut h);
                            }
                        }
                    }
                    if let Some(c) = self.center_of(*l).and_then(|c| self.point(c).ok()) {
                        c.x.to_bits().hash(&mut h);
                        c.y.to_bits().hash(&mut h);
                    }
                }
                if let Some(k) = knots {
                    for x in k {
                        x.to_bits().hash(&mut h);
                    }
                }
            }
            Entity::Line { .. } | Entity::Arc { .. } => {}
        }
        Some(h.finish())
    }

    /// A box that holds curve `id`, from its defining points only (cheap:
    /// no curve is built). Lines, arcs, circles, ellipses and conics are
    /// bounded exactly or by their control polygon; a fit point spline can
    /// swing out past its points, so its box is widened by half its size.
    pub fn curve_box(&self, id: EntityId) -> Option<Aabb2> {
        let pt = |e: &EntityId| self.point(*e).ok();
        let around =
            |c: Point2, r: f64| Aabb2::from_points([c - Vec2::splat(r), c + Vec2::splat(r)]);
        Some(match self.entities.get(&id)? {
            Entity::Point { .. } => return None,
            Entity::Line { start, end } => Aabb2::from_points([pt(start)?, pt(end)?]),
            Entity::Circle { center, radius } => around(pt(center)?, *radius),
            Entity::Arc { center, start, .. } => {
                let c = pt(center)?;
                around(c, c.distance(pt(start)?))
            }
            Entity::Ellipse {
                center,
                major,
                minor,
            } => {
                let c = pt(center)?;
                around(c, c.distance(pt(major)?).max(*minor))
            }
            Entity::Conic {
                start, end, apex, ..
            } => Aabb2::from_points([pt(start)?, pt(end)?, pt(apex)?]),
            Entity::Spline { points, fit, .. } => {
                let pts: Option<Vec<Point2>> = points.iter().map(pt).collect();
                let b = Aabb2::from_points(pts?);
                if *fit {
                    b.expanded(b.diagonal() * 0.5)
                } else {
                    b
                }
            }
        })
    }

    /// Nearest curve entity within `radius` of `p` (distance measured to the
    /// curve, including splines by sampling).
    pub fn nearest_curve(&self, p: Point2, radius: f64) -> Option<(EntityId, f64, f64)> {
        let mut best: Option<(EntityId, f64, f64)> = None;
        for id in self.curves() {
            // Curves whose box is out of reach are skipped without being
            // built (thousands in an imported drawing).
            if self.curve_box(id).is_some_and(|b| !b.contains(p, radius)) {
                continue;
            }
            let Some(g) = self.curve(id) else { continue };
            let (t, q) = closest_on(&g, p);
            let d = q.distance(p);
            if d <= radius && best.is_none_or(|(_, bd, _)| d < bd) {
                best = Some((id, d, t));
            }
        }
        best
    }

    /// Marks an entity as construction geometry (a centerline stops being
    /// one).
    pub fn set_construction(&mut self, id: EntityId, construction: bool) {
        if let Some(m) = self.meta.get_mut(&id) {
            m.construction = construction;
            if construction {
                m.centerline = false;
            }
        }
    }

    /// Makes a line a centerline, or a centerline a normal line (a
    /// construction line stops being construction). Only lines can be
    /// centerlines: returns whether `id` is one.
    pub fn set_centerline(&mut self, id: EntityId, centerline: bool) -> bool {
        if !matches!(self.entities.get(&id), Some(Entity::Line { .. })) {
            return !centerline;
        }
        if let Some(m) = self.meta.get_mut(&id) {
            m.centerline = centerline;
            if centerline {
                m.construction = false;
            }
        }
        true
    }

    /// Is the entity a centerline?
    pub fn is_centerline(&self, id: EntityId) -> bool {
        self.meta.get(&id).is_some_and(|m| m.centerline)
    }

    /// The centerlines of the sketch, in creation order.
    pub fn centerlines(&self) -> Vec<EntityId> {
        self.curves().filter(|c| self.is_centerline(*c)).collect()
    }

    /// Is the entity construction geometry?
    pub fn is_construction(&self, id: EntityId) -> bool {
        self.meta.get(&id).map(|m| m.construction).unwrap_or(false)
    }

    /// Translates every point.
    pub fn translate(&mut self, d: Vec2) {
        for e in self.entities.values_mut() {
            if let Entity::Point { pos } = e {
                *pos += d;
            }
        }
    }

    /// Number of entities.
    pub fn len(&self) -> usize {
        self.entities.len()
    }

    /// Is the sketch empty?
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }

    /// Splines as explicit NURBS (for callers needing control data).
    pub fn spline_nurbs(&self, id: EntityId) -> Option<Nurbs> {
        match self.curve(id)?.curve {
            Curve2::BSpline(n) => Some(n),
            _ => None,
        }
    }
}

impl Entity {
    /// Point entities referenced by this entity.
    pub fn points(&self) -> Vec<EntityId> {
        match self {
            Entity::Point { .. } => vec![],
            Entity::Line { start, end } => vec![*start, *end],
            Entity::Circle { center, .. } => vec![*center],
            Entity::Arc { center, start, end } => vec![*center, *start, *end],
            Entity::Ellipse { center, major, .. } => vec![*center, *major],
            Entity::Spline { points, .. } => points.clone(),
            Entity::Conic {
                start, end, apex, ..
            } => vec![*start, *end, *apex],
        }
    }

    /// Short kind name.
    pub fn kind_name(&self) -> &'static str {
        match self {
            Entity::Point { .. } => "Point",
            Entity::Line { .. } => "Line",
            Entity::Circle { .. } => "Circle",
            Entity::Arc { .. } => "Arc",
            Entity::Ellipse { .. } => "Ellipse",
            Entity::Spline { .. } => "Spline",
            Entity::Conic { .. } => "Conic",
        }
    }
}

/// The rational quadratic Bézier of a conic (see [`Entity::Conic`]), on
/// `[0, 1]`; `None` for a degenerate triangle or a rho outside (0, 1).
pub fn conic_nurbs(start: Point2, apex: Point2, end: Point2, rho: f64) -> Option<Nurbs> {
    if !(rho > 0.0 && rho < 1.0) {
        return None;
    }
    let area = (apex - start).perp_dot(end - start);
    if area.abs() <= 1e-12 || start.distance(end) <= 1e-12 {
        return None;
    }
    let w = rho / (1.0 - rho);
    let h = |p: Point2, w: f64| cad_math::DVec4::new(p.x * w, p.y * w, 0.0, w);
    Nurbs::new(
        2,
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![h(start, 1.0), h(apex, w), h(end, 1.0)],
    )
    .ok()
}

/// The point where a conic crosses the line from the middle of its chord to
/// its apex (its shoulder): `mid + rho (apex - mid)`.
pub fn conic_shoulder(start: Point2, apex: Point2, end: Point2, rho: f64) -> Point2 {
    let mid = (start + end) * 0.5;
    mid + (apex - mid) * rho
}

/// Closest point on a bounded curve (periodic intervals handled).
pub fn closest_on(g: &CurveGeom, p: Point2) -> (f64, Point2) {
    let (t, q) = g.curve.closest_point(p);
    if let Some(period) = g.curve.period() {
        let t2 = g.interval.t0 + (t - g.interval.t0).rem_euclid(period);
        if t2 <= g.interval.t1 + 1e-12 {
            return (t2, q);
        }
    } else if g.interval.contains(t, 1e-12) {
        return (g.interval.clamp(t), q);
    }
    let a = g.curve.eval(g.interval.t0);
    let b = g.curve.eval(g.interval.t1);
    if a.distance_squared(p) <= b.distance_squared(p) {
        (g.interval.t0, a)
    } else {
        (g.interval.t1, b)
    }
}

/// Circumcircle of three points: `(centre, radius)`.
pub fn circumcircle(a: Point2, b: Point2, c: Point2) -> Option<(Point2, f64)> {
    let d = 2.0 * (a.x * (b.y - c.y) + b.x * (c.y - a.y) + c.x * (a.y - b.y));
    if d.abs() < 1e-14 {
        return None;
    }
    let a2 = a.length_squared();
    let b2 = b.length_squared();
    let c2 = c.length_squared();
    let ux = (a2 * (b.y - c.y) + b2 * (c.y - a.y) + c2 * (a.y - b.y)) / d;
    let uy = (a2 * (c.x - b.x) + b2 * (a.x - c.x) + c2 * (b.x - a.x)) / d;
    let center = Vec2::new(ux, uy);
    Some((center, center.distance(a)))
}

/// Helper to build a homogeneous control point.
pub fn ctrl(p: Point2) -> DVec4 {
    DVec4::new(p.x, p.y, 0.0, 1.0)
}

/// Polyline helper for callers.
pub fn polyline2(points: Vec<Point2>) -> Curve2 {
    Curve2::Polyline(Polyline2 { points })
}

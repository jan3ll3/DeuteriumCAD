//! Creation modes of the sketch tools, with the constraints each shape
//! gets automatically.
//!
//! Each `add_*` method builds the geometry of one tool mode and records the
//! constraints that keep it behaving like the shape it was drawn as. The
//! methods validate their input before they touch the sketch, so a failed
//! call leaves the sketch unchanged. Corners shared by two curves are one
//! point entity (the strongest form of "coincident"); geometry that joins
//! *existing* curves uses `Coincident` constraints instead.
//!
//! Constraint schemes (they are deterministic: the same input always yields
//! the same entities and constraints in the same order):
//!
//! * **Midpoint line** — a point at the middle of the line with a `Midpoint`
//!   constraint to it; the line keeps that point as its centre.
//! * **Three-point rectangle** — `Parallel` on both pairs of opposite edges
//!   and one `Perpendicular`; the other corner angles follow. Five degrees of
//!   freedom (position, rotation, width, height).
//! * **Centre rectangle** — horizontal/vertical edges as for the two-point
//!   rectangle, plus the centre point and the two construction diagonals,
//!   each with the centre as its `Midpoint`. Resizing the rectangle keeps the
//!   centre where it is. The second `Midpoint` is implied by the first and
//!   the edge constraints; it is kept so that deleting either diagonal still
//!   leaves the centre tied to the rectangle.
//! * **Tangent circles** — one `Tangent` per selected line.
//! * **Tangent arc** — `Coincident` with the chosen end point and `Tangent`
//!   to the curve it continues.
//! * **Regular polygons** — a construction circle through the vertices
//!   (`PointOnCurve` per vertex) and `Equal` on consecutive sides; the
//!   circumscribed polygon also gets a construction incircle sharing the
//!   centre and tangent to the first side.
//! * **Ellipse axes** — construction lines along both axes, each with the
//!   centre as its `Midpoint`, `Perpendicular` to each other, the minor line's
//!   end on the ellipse (`PointOnCurve`).
//! * **Slots** — `Tangent` between every straight edge or arc and the cap
//!   arcs it meets; straight slots also have `Equal` radii on the two caps.
//!   The arc slots share one centre point between the two side arcs (so they
//!   are concentric by construction), the caps are tangent to both side arcs
//!   and equal by construction, and two construction lines run from the centre
//!   to the cap centres (handles for the centre-arc radius and sweep). A
//!   construction centre arc or an `Equal` on the caps would be implied by
//!   the other equations; redundant nonlinear equations make dragging
//!   unstable, so none of the schemes here contains one (the centre
//!   rectangle's second midpoint is redundant, but linearly).

use crate::constraint::{ConstraintId, ConstraintKind as K};
use crate::entity::{Entity, EntityId, Sketch, circumcircle};
use crate::{SketchError, SketchResult};
use cad_math::{Point2, Tolerance, Vec2, wrap_tau};
use std::f64::consts::{PI, TAU};

/// What a creation method added to the sketch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Created {
    /// The curves that make up the shape, in loop order. These are the
    /// entities the user drew; they take part in profiles.
    pub curves: Vec<EntityId>,
    /// Helper curves that were marked as construction geometry (centre
    /// lines, diagonals, construction circles, spine arcs).
    pub construction: Vec<EntityId>,
    /// Named key points (for example `"center"`).
    pub points: Vec<(&'static str, EntityId)>,
    /// The constraints that were added, in creation order.
    pub constraints: Vec<ConstraintId>,
}

fn tol() -> Tolerance {
    Tolerance::default()
}

fn degenerate(msg: impl Into<String>) -> SketchError {
    SketchError::Degenerate(msg.into())
}

/// A line in the plane: a point, a unit direction and the segment midpoint.
#[derive(Clone, Copy, Debug)]
struct Ln {
    p: Point2,
    u: Vec2,
    mid: Point2,
}

/// Solves a 3×3 linear system by Cramer's rule.
fn solve3(m: [[f64; 3]; 3], rhs: [f64; 3]) -> Option<[f64; 3]> {
    let det = |a: [[f64; 3]; 3]| -> f64 {
        a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
            - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
            + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0])
    };
    let d = det(m);
    if d.abs() <= 1e-12 {
        return None;
    }
    let mut out = [0.0; 3];
    for (col, o) in out.iter_mut().enumerate() {
        let mut mc = m;
        for row in 0..3 {
            mc[row][col] = rhs[row];
        }
        *o = det(mc) / d;
    }
    Some(out)
}

/// Index of the candidate whose summed distance to the hints is smallest
/// (the first one on ties).
fn nearest_candidate(cands: &[(Point2, f64)], hints: &[Point2]) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, (c, _)) in cands.iter().enumerate() {
        let score: f64 = hints.iter().map(|h| c.distance(*h)).sum();
        if best.is_none_or(|(_, s)| score < s - tol().linear) {
            best = Some((i, score));
        }
    }
    best.map(|(i, _)| i)
}

impl Sketch {
    fn constraint_mark(&self) -> usize {
        self.constraints.len()
    }

    fn constraints_since(&self, mark: usize) -> Vec<ConstraintId> {
        self.constraints.keys().skip(mark).copied().collect()
    }

    /// Adds an arc over existing points: counter-clockwise from `start` to
    /// `end` about `center`.
    pub fn add_arc_on_points(
        &mut self,
        center: EntityId,
        start: EntityId,
        end: EntityId,
    ) -> EntityId {
        self.insert(Entity::Arc { center, start, end })
    }

    /// Adds a circle about an existing centre point.
    pub fn add_circle_on_point(&mut self, center: EntityId, radius: f64) -> EntityId {
        self.insert(Entity::Circle { center, radius })
    }

    /// The segment of a line entity as `(origin, unit direction, midpoint)`.
    fn line_of(&self, id: EntityId) -> SketchResult<Ln> {
        match self.entities.get(&id) {
            Some(Entity::Line { start, end }) => {
                let (a, b) = (self.point(*start)?, self.point(*end)?);
                require_finite(&[a, b], &[])?;
                let d = b - a;
                let len = d.length();
                if len <= tol().linear {
                    return Err(degenerate("the selected line has zero length"));
                }
                Ok(Ln {
                    p: a,
                    u: d / len,
                    mid: (a + b) * 0.5,
                })
            }
            Some(_) => Err(SketchError::BadReference("line")),
            None => Err(SketchError::UnknownEntity(id)),
        }
    }

    /// The end point of a line or arc that is nearest to `near`.
    pub fn nearest_endpoint(&self, curve: EntityId, near: Point2) -> Option<EntityId> {
        let (a, b) = self.endpoints(curve)?;
        let (pa, pb) = (self.point(a).ok()?, self.point(b).ok()?);
        Some(if pa.distance_squared(near) <= pb.distance_squared(near) {
            a
        } else {
            b
        })
    }

    // -----------------------------------------------------------------
    // Lines
    // -----------------------------------------------------------------

    /// Midpoint line: `mid` is the middle of the line and `end` one of its
    /// ends; the other end is `end` mirrored through `mid` (the line runs from
    /// `2·mid − end` to `end`). Like the Midpoint Line tool it also creates a
    /// point at the middle, tied to the line by a `Midpoint` constraint, so
    /// the line stays centred on that point when it is resized or turned.
    /// Returns the `"midpoint"` point and the `"start"` (the mirrored end)
    /// and `"end"` points of the line.
    pub fn add_line_midpoint(&mut self, mid: Point2, end: Point2) -> SketchResult<Created> {
        require_finite(&[mid, end], &[])?;
        if mid.distance(end) <= tol().linear {
            return Err(degenerate("the end point must differ from the midpoint"));
        }
        let mark = self.constraint_mark();
        let line = self.add_line(mid * 2.0 - end, end);
        let (start, end) = self.endpoints(line).expect("line end points");
        let middle = self.add_point(mid);
        self.add_constraint(K::Midpoint(middle, line));
        Ok(Created {
            curves: vec![line],
            points: vec![("midpoint", middle), ("start", start), ("end", end)],
            constraints: self.constraints_since(mark),
            ..Default::default()
        })
    }

    // -----------------------------------------------------------------
    // Rectangles
    // -----------------------------------------------------------------

    /// Two-point rectangle: axis-aligned, `a` and `b` are opposite corners
    /// (four lines with horizontal/vertical constraints).
    pub fn add_rectangle_2pt(&mut self, a: Point2, b: Point2) -> SketchResult<Created> {
        require_finite(&[a, b], &[])?;
        if (a.x - b.x).abs() <= tol().linear || (a.y - b.y).abs() <= tol().linear {
            return Err(degenerate(
                "the rectangle corners must differ in x and in y",
            ));
        }
        let mark = self.constraint_mark();
        let lines = self.add_rectangle(a, b);
        Ok(Created {
            curves: lines.to_vec(),
            constraints: self.constraints_since(mark),
            ..Default::default()
        })
    }

    /// Three-point rectangle: `a` and `b` are the end points of the first
    /// edge, `c` fixes the other edge: the rectangle extends to the side of
    /// `a`→`b` that `c` is on, as far as `c` is from the line.
    pub fn add_rectangle_3pt(&mut self, a: Point2, b: Point2, c: Point2) -> SketchResult<Created> {
        require_finite(&[a, b, c], &[])?;
        let ab = b - a;
        let len = ab.length();
        if len <= tol().linear {
            return Err(degenerate("the first rectangle edge has zero length"));
        }
        let n = (ab / len).perp();
        let h = (c - a).dot(n);
        if h.abs() <= tol().linear {
            return Err(degenerate("the third point lies on the first edge"));
        }
        let mark = self.constraint_mark();
        let p0 = self.add_point(a);
        let p1 = self.add_point(b);
        let p2 = self.add_point(b + n * h);
        let p3 = self.add_point(a + n * h);
        let l0 = self.add_line_between(p0, p1);
        let l1 = self.add_line_between(p1, p2);
        let l2 = self.add_line_between(p2, p3);
        let l3 = self.add_line_between(p3, p0);
        self.add_constraint(K::Parallel(l0, l2));
        self.add_constraint(K::Parallel(l1, l3));
        self.add_constraint(K::Perpendicular(l0, l1));
        Ok(Created {
            curves: vec![l0, l1, l2, l3],
            constraints: self.constraints_since(mark),
            ..Default::default()
        })
    }

    /// Centre rectangle: `center` and one `corner`; the rectangle is
    /// axis-aligned and stays centred on `center` when it is resized.
    pub fn add_rectangle_center(
        &mut self,
        center: Point2,
        corner: Point2,
    ) -> SketchResult<Created> {
        require_finite(&[center, corner], &[])?;
        let d = corner - center;
        if d.x.abs() <= tol().linear || d.y.abs() <= tol().linear {
            return Err(degenerate(
                "the corner must differ from the centre in x and in y",
            ));
        }
        let mark = self.constraint_mark();
        let lines = self.add_rectangle(corner, center - d);
        let (p0, _) = self.endpoints(lines[0]).expect("rectangle line");
        let (p1, _) = self.endpoints(lines[1]).expect("rectangle line");
        let (p2, _) = self.endpoints(lines[2]).expect("rectangle line");
        let (p3, _) = self.endpoints(lines[3]).expect("rectangle line");
        let diag0 = self.add_line_between(p0, p2);
        let diag1 = self.add_line_between(p1, p3);
        self.set_construction(diag0, true);
        self.set_construction(diag1, true);
        let c = self.add_point(center);
        self.add_constraint(K::Midpoint(c, diag0));
        self.add_constraint(K::Midpoint(c, diag1));
        Ok(Created {
            curves: lines.to_vec(),
            construction: vec![diag0, diag1],
            points: vec![("center", c)],
            constraints: self.constraints_since(mark),
        })
    }

    // -----------------------------------------------------------------
    // Circles
    // -----------------------------------------------------------------

    /// Circle from its centre and radius.
    pub fn add_circle_center(&mut self, center: Point2, radius: f64) -> SketchResult<Created> {
        require_finite(&[center], &[radius])?;
        if radius <= tol().linear {
            return Err(degenerate("the circle radius must be positive"));
        }
        let circle = self.add_circle(center, radius);
        let c = self.center_of(circle).expect("circle centre");
        Ok(Created {
            curves: vec![circle],
            points: vec![("center", c)],
            ..Default::default()
        })
    }

    /// Two-point circle: `a` and `b` are the ends of a diameter.
    pub fn add_circle_2pt(&mut self, a: Point2, b: Point2) -> SketchResult<Created> {
        require_finite(&[a, b], &[])?;
        let r = a.distance(b) * 0.5;
        if r <= tol().linear {
            return Err(degenerate("the two points of a circle must differ"));
        }
        let c = self.add_point((a + b) * 0.5);
        let circle = self.add_circle_on_point(c, r);
        Ok(Created {
            curves: vec![circle],
            points: vec![("center", c)],
            ..Default::default()
        })
    }

    /// Three-point circle through `a`, `b` and `c`.
    pub fn add_circle_3pt(&mut self, a: Point2, b: Point2, c: Point2) -> SketchResult<Created> {
        require_finite(&[a, b, c], &[])?;
        let longest = a.distance(b).max(b.distance(c)).max(a.distance(c));
        if (b - a).perp_dot(c - a).abs() <= tol().linear * longest {
            return Err(degenerate("the three points of a circle are collinear"));
        }
        let (centre, r) =
            circumcircle(a, b, c).ok_or_else(|| degenerate("the three points are collinear"))?;
        let cp = self.add_point(centre);
        let circle = self.add_circle_on_point(cp, r);
        Ok(Created {
            curves: vec![circle],
            points: vec![("center", cp)],
            ..Default::default()
        })
    }

    /// Circle tangent to two lines. Of the (up to four) circles of the given
    /// `radius` that touch both lines, the one whose centre is closest to the
    /// `hints` (summed distance; the midpoints of the two lines when `hints`
    /// is empty) is created. For parallel lines the radius is half their
    /// distance and may be left out; the centre is the point of the middle
    /// line nearest to the hints. Both lines get a `Tangent` constraint.
    pub fn add_circle_2tangent(
        &mut self,
        l1: EntityId,
        l2: EntityId,
        radius: Option<f64>,
        hints: &[Point2],
    ) -> SketchResult<Created> {
        require_finite(hints, radius.as_slice())?;
        let (a, b) = (self.line_of(l1)?, self.line_of(l2)?);
        let (n1, n2) = (a.u.perp(), b.u.perp());
        let det = n1.perp_dot(n2);
        let defaults = [a.mid, b.mid];
        let hints = if hints.is_empty() {
            &defaults[..]
        } else {
            hints
        };
        let (centre, r) = if det.abs() <= tol().angular {
            let dist = n1.dot(b.p - a.p);
            let half = dist.abs() * 0.5;
            if half <= tol().linear {
                return Err(degenerate("the two lines coincide"));
            }
            if let Some(r) = radius
                && (r - half).abs() > tol().linear
            {
                return Err(degenerate(format!(
                    "the lines are parallel and {:.6} apart: a tangent circle has radius {:.6}",
                    dist.abs(),
                    half
                )));
            }
            let mid = a.p + n1 * (dist * 0.5);
            let mean = hints.iter().fold(Vec2::ZERO, |s, h| s + *h) / hints.len() as f64;
            (mid + a.u * (mean - mid).dot(a.u), half)
        } else {
            let r = radius.ok_or_else(|| degenerate("a radius is required"))?;
            if r <= tol().linear {
                return Err(degenerate("the circle radius must be positive"));
            }
            let mut cands = Vec::with_capacity(4);
            for (s1, s2) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                let rhs1 = n1.dot(a.p) + s1 * r;
                let rhs2 = n2.dot(b.p) + s2 * r;
                cands.push((
                    Vec2::new(
                        (rhs1 * n2.y - n1.y * rhs2) / det,
                        (n1.x * rhs2 - rhs1 * n2.x) / det,
                    ),
                    r,
                ));
            }
            let i = nearest_candidate(&cands, hints).expect("four candidates");
            cands[i]
        };
        let mark = self.constraint_mark();
        let c = self.add_point(centre);
        let circle = self.add_circle_on_point(c, r);
        self.add_constraint(K::Tangent(l1, circle));
        self.add_constraint(K::Tangent(l2, circle));
        Ok(Created {
            curves: vec![circle],
            points: vec![("center", c)],
            constraints: self.constraints_since(mark),
            ..Default::default()
        })
    }

    /// Circle tangent to three lines. Up to four circles touch three lines
    /// (the incircle and the excircles when they form a triangle); the one
    /// whose centre is closest to the `hints` (summed distance; the midpoints
    /// of the three lines when `hints` is empty) is created, with a `Tangent`
    /// constraint per line.
    pub fn add_circle_3tangent(
        &mut self,
        l1: EntityId,
        l2: EntityId,
        l3: EntityId,
        hints: &[Point2],
    ) -> SketchResult<Created> {
        require_finite(hints, &[])?;
        let lines = [self.line_of(l1)?, self.line_of(l2)?, self.line_of(l3)?];
        let defaults = [lines[0].mid, lines[1].mid, lines[2].mid];
        let hints = if hints.is_empty() {
            &defaults[..]
        } else {
            hints
        };
        // |n_i·(c − p_i)| = r  ⇒  n_i·c − s_i r = n_i·p_i for signs s_i.
        let mut cands: Vec<(Point2, f64)> = Vec::new();
        for pattern in 0..8u32 {
            let mut m = [[0.0; 3]; 3];
            let mut rhs = [0.0; 3];
            for (k, l) in lines.iter().enumerate() {
                let n = l.u.perp();
                let s = if pattern >> k & 1 == 0 { 1.0 } else { -1.0 };
                m[k] = [n.x, n.y, -s];
                rhs[k] = n.dot(l.p);
            }
            if let Some([x, y, r]) = solve3(m, rhs)
                && r > tol().linear
            {
                let c = Vec2::new(x, y);
                if !cands
                    .iter()
                    .any(|(q, qr)| q.distance(c) <= tol().linear && (qr - r).abs() <= tol().linear)
                {
                    cands.push((c, r));
                }
            }
        }
        let i = nearest_candidate(&cands, hints)
            .ok_or_else(|| degenerate("no circle is tangent to these three lines"))?;
        let (centre, r) = cands[i];
        let mark = self.constraint_mark();
        let c = self.add_point(centre);
        let circle = self.add_circle_on_point(c, r);
        self.add_constraint(K::Tangent(l1, circle));
        self.add_constraint(K::Tangent(l2, circle));
        self.add_constraint(K::Tangent(l3, circle));
        Ok(Created {
            curves: vec![circle],
            points: vec![("center", c)],
            constraints: self.constraints_since(mark),
            ..Default::default()
        })
    }

    // -----------------------------------------------------------------
    // Arcs
    // -----------------------------------------------------------------

    fn arc_created(&self, arc: EntityId) -> Created {
        let (s, e) = self.endpoints(arc).expect("arc end points");
        let c = self.center_of(arc).expect("arc centre");
        Created {
            curves: vec![arc],
            points: vec![("center", c), ("start", s), ("end", e)],
            ..Default::default()
        }
    }

    /// Arc about `center`, counter-clockwise from `start` to `end` (the end
    /// point is moved onto the circle through `start`).
    pub fn add_arc_center_points(
        &mut self,
        center: Point2,
        start: Point2,
        end: Point2,
    ) -> SketchResult<Created> {
        require_finite(&[center, start, end], &[])?;
        if start.distance(center) <= tol().linear {
            return Err(degenerate("the arc start point equals its centre"));
        }
        if end.distance(center) <= tol().linear {
            return Err(degenerate("the arc end point equals its centre"));
        }
        let arc = self.add_arc(center, start, end);
        Ok(self.arc_created(arc))
    }

    /// Arc through three points: from `start` through `mid` to `end`. Arcs
    /// run counter-clockwise, so the arc *entity* starts at `end` when the
    /// points are given clockwise; the returned `"start"` and `"end"` points
    /// are the ones at the positions that were given, whichever way round.
    pub fn add_arc_through(
        &mut self,
        start: Point2,
        mid: Point2,
        end: Point2,
    ) -> SketchResult<Created> {
        require_finite(&[start, mid, end], &[])?;
        let longest = start
            .distance(mid)
            .max(mid.distance(end))
            .max(start.distance(end));
        if (mid - start).perp_dot(end - start).abs() <= tol().linear * longest {
            return Err(degenerate("the three points of the arc are collinear"));
        }
        let arc = self
            .add_arc_3pt(start, mid, end)
            .ok_or_else(|| degenerate("the three points of the arc are collinear"))?;
        let mut made = self.arc_created(arc);
        let (first, _) = self.endpoints(arc).expect("arc end points");
        let first_at = self.point(first)?;
        if first_at.distance_squared(end) < first_at.distance_squared(start) {
            for (name, _) in made.points.iter_mut() {
                match *name {
                    "start" => *name = "end",
                    "end" => *name = "start",
                    _ => {}
                }
            }
        }
        Ok(made)
    }

    /// Tangent arc: starts at `from`, an end point of the line or arc
    /// `curve`, leaves it tangentially (continuing the curve) and ends at
    /// `end`. The new arc gets its own end points; the one at `from` is
    /// constrained `Coincident` with it and the arc is `Tangent` to `curve`.
    /// Returns the `"joint"` point (the new arc's point at `from`), the free
    /// `"end"` point and the `"center"`.
    pub fn add_arc_tangent(
        &mut self,
        curve: EntityId,
        from: EntityId,
        end: Point2,
    ) -> SketchResult<Created> {
        require_finite(&[end], &[])?;
        let (s_id, e_id) = self
            .endpoints(curve)
            .ok_or(SketchError::BadReference("line or arc"))?;
        if from != s_id && from != e_id {
            return Err(SketchError::BadReference("end point of the curve"));
        }
        let p = self.point(from)?;
        require_finite(&[p], &[])?;
        let at_end = from == e_id;
        let outward = |t: Vec2| if at_end { t } else { -t };
        let t = match self.entities.get(&curve) {
            Some(Entity::Line { .. }) => {
                let (a, b) = (self.point(s_id)?, self.point(e_id)?);
                outward(
                    (b - a)
                        .try_normalize()
                        .ok_or_else(|| degenerate("zero-length line"))?,
                )
            }
            Some(Entity::Arc { center, .. }) => {
                let c = self.point(*center)?;
                let tangent = (p - c)
                    .perp()
                    .try_normalize()
                    .ok_or_else(|| degenerate("zero-radius arc"))?;
                outward(tangent)
            }
            _ => return Err(SketchError::BadReference("line or arc")),
        };
        let n = t.perp();
        let dq = end - p;
        let denom = 2.0 * n.dot(dq);
        if dq.length() <= tol().linear {
            return Err(degenerate("the arc end point equals its start point"));
        }
        if denom.abs() <= tol().linear * dq.length() {
            return Err(degenerate(
                "the end point lies on the tangent line: the arc would be straight",
            ));
        }
        let rho = dq.length_squared() / denom;
        let centre = p + n * rho;
        let mark = self.constraint_mark();
        let arc = if rho > 0.0 {
            self.add_arc(centre, p, end)
        } else {
            self.add_arc(centre, end, p)
        };
        let (as_, ae) = self.endpoints(arc).expect("arc end points");
        let (joint, free) = if rho > 0.0 { (as_, ae) } else { (ae, as_) };
        let centre_id = self.center_of(arc).expect("arc centre");
        self.add_constraint(K::Coincident(from, joint));
        self.add_constraint(K::Tangent(curve, arc));
        Ok(Created {
            curves: vec![arc],
            points: vec![("joint", joint), ("end", free), ("center", centre_id)],
            constraints: self.constraints_since(mark),
            ..Default::default()
        })
    }

    // -----------------------------------------------------------------
    // Polygons
    // -----------------------------------------------------------------

    /// Builds the lines, centre point and constraints of a regular polygon
    /// from its vertices; `incircle` adds a construction circle tangent to
    /// the first side.
    fn regular_polygon(
        &mut self,
        centre: Point2,
        verts: &[Point2],
        circumradius: f64,
        incircle: Option<f64>,
    ) -> Created {
        let mark = self.constraint_mark();
        let c = self.add_point(centre);
        let ids: Vec<EntityId> = verts.iter().map(|&v| self.add_point(v)).collect();
        let n = ids.len();
        let lines: Vec<EntityId> = (0..n)
            .map(|i| self.add_line_between(ids[i], ids[(i + 1) % n]))
            .collect();
        let outer = self.add_circle_on_point(c, circumradius);
        self.set_construction(outer, true);
        let mut construction = vec![outer];
        for &v in &ids {
            self.add_constraint(K::PointOnCurve(v, outer));
        }
        for w in lines.windows(2) {
            self.add_constraint(K::Equal(w[0], w[1]));
        }
        if let Some(rho) = incircle {
            let inner = self.add_circle_on_point(c, rho);
            self.set_construction(inner, true);
            construction.push(inner);
            self.add_constraint(K::Tangent(lines[0], inner));
        }
        Created {
            curves: lines,
            construction,
            points: vec![("center", c)],
            constraints: self.constraints_since(mark),
        }
    }

    /// Plain regular polygon without constraints: a closed polyline whose
    /// vertices lie on the circle of `circumradius` about `center`, the first
    /// at angle `rotation` (radians).
    pub fn add_polygon_free(
        &mut self,
        center: Point2,
        circumradius: f64,
        sides: usize,
        rotation: f64,
    ) -> SketchResult<Created> {
        require_finite(&[center], &[circumradius, rotation])?;
        check_polygon(sides, circumradius)?;
        let verts: Vec<Point2> = (0..sides)
            .map(|i| {
                center + Vec2::from_angle(rotation + TAU * i as f64 / sides as f64) * circumradius
            })
            .collect();
        Ok(Created {
            curves: self.add_polyline(&verts, true),
            ..Default::default()
        })
    }

    /// Inscribed regular polygon: the vertices lie on the circle of
    /// `circumradius` about `center`; the first vertex is at angle
    /// `rotation` (radians).
    pub fn add_polygon_inscribed(
        &mut self,
        center: Point2,
        circumradius: f64,
        sides: usize,
        rotation: f64,
    ) -> SketchResult<Created> {
        require_finite(&[center], &[circumradius, rotation])?;
        check_polygon(sides, circumradius)?;
        let verts: Vec<Point2> = (0..sides)
            .map(|i| {
                center + Vec2::from_angle(rotation + TAU * i as f64 / sides as f64) * circumradius
            })
            .collect();
        Ok(self.regular_polygon(center, &verts, circumradius, None))
    }

    /// Circumscribed regular polygon: its sides touch the circle of
    /// `inradius` about `center`; the first side touches it at angle
    /// `rotation` (radians).
    pub fn add_polygon_circumscribed(
        &mut self,
        center: Point2,
        inradius: f64,
        sides: usize,
        rotation: f64,
    ) -> SketchResult<Created> {
        require_finite(&[center], &[inradius, rotation])?;
        check_polygon(sides, inradius)?;
        let half = PI / sides as f64;
        let circumradius = inradius / half.cos();
        let verts: Vec<Point2> = (0..sides)
            .map(|i| {
                center
                    + Vec2::from_angle(rotation - half + TAU * i as f64 / sides as f64)
                        * circumradius
            })
            .collect();
        Ok(self.regular_polygon(center, &verts, circumradius, Some(inradius)))
    }

    /// Edge polygon: `a`→`b` is one side and the polygon is built on its
    /// left.
    pub fn add_polygon_edge(
        &mut self,
        a: Point2,
        b: Point2,
        sides: usize,
    ) -> SketchResult<Created> {
        self.add_polygon_edge_side(a, b, sides, false)
    }

    /// Edge polygon on either side of its edge: `a`→`b` is one side, the
    /// polygon lies on its left, or on its right when `right`.
    /// Either way the first line runs from `a` to `b`, so a
    /// length or angle dimension on it measures the edge as it was drawn.
    pub fn add_polygon_edge_side(
        &mut self,
        a: Point2,
        b: Point2,
        sides: usize,
        right: bool,
    ) -> SketchResult<Created> {
        require_finite(&[a, b], &[])?;
        let d = b - a;
        let side = d.length();
        check_polygon(sides, side)?;
        let half = PI / sides as f64;
        let circumradius = side / (2.0 * half.sin());
        let inradius = side / (2.0 * half.tan());
        // Counter-clockwise from `a` on the left, clockwise on the right.
        let turn = if right { -1.0 } else { 1.0 };
        let centre = (a + b) * 0.5 + d.perp() / side * (inradius * turn);
        let start = (a - centre).to_angle();
        let verts: Vec<Point2> = (0..sides)
            .map(|i| {
                centre
                    + Vec2::from_angle(start + turn * TAU * i as f64 / sides as f64) * circumradius
            })
            .collect();
        Ok(self.regular_polygon(centre, &verts, circumradius, None))
    }

    // -----------------------------------------------------------------
    // Splines
    // -----------------------------------------------------------------

    /// Fit-point spline: a B-spline of `degree` (1 to 5, reduced to the
    /// number of points minus one where needed) that passes through every
    /// point of `pts`. Repeated points (a fit point clicked twice, or a last
    /// point on the first of a closed spline) are dropped. A closed spline
    /// runs smoothly through its first point (the same derivative on both
    /// sides of the seam, see [`Entity::Spline`]).
    pub fn add_spline_fit(
        &mut self,
        pts: &[Point2],
        closed: bool,
        degree: usize,
    ) -> SketchResult<Created> {
        self.spline_over(pts, closed, degree, true)
    }

    /// Control-point spline: `pts` are the control points of a clamped
    /// uniform B-spline of `degree` (1 to 5, reduced to the number of points
    /// minus one where needed); the curve touches only the first and last
    /// point.
    pub fn add_spline_control(
        &mut self,
        pts: &[Point2],
        closed: bool,
        degree: usize,
    ) -> SketchResult<Created> {
        self.spline_over(pts, closed, degree, false)
    }

    /// Conic curve from `start` to `end`, tangent at
    /// its ends to the lines towards `apex`, with shape `rho` (0 < rho < 1;
    /// 0.5 is a parabola). The ends and the apex are points of the sketch.
    /// With `guides`, construction lines run from each end to the apex:
    /// constraining them collinear with other lines makes
    /// the conic tangent to those.
    pub fn add_conic_checked(
        &mut self,
        start: Point2,
        end: Point2,
        apex: Point2,
        rho: f64,
        guides: bool,
    ) -> SketchResult<Created> {
        require_finite(&[start, end, apex], &[rho])?;
        if !(rho > 0.0 && rho < 1.0) {
            return Err(degenerate(
                "rho must be between 0 and 1 (0.5 is a parabola)",
            ));
        }
        if crate::entity::conic_nurbs(start, apex, end, rho).is_none()
            || start.distance(apex) <= tol().linear
            || end.distance(apex) <= tol().linear
        {
            return Err(degenerate(
                "the apex must lie off the line through the two end points",
            ));
        }
        let id = self.add_conic(start, end, apex, rho);
        let Some(crate::Entity::Conic {
            start, end, apex, ..
        }) = self.entities.get(&id).cloned()
        else {
            unreachable!()
        };
        let mut construction = Vec::new();
        if guides {
            for (a, b) in [(start, apex), (end, apex)] {
                let l = self.add_line_between(a, b);
                self.set_construction(l, true);
                construction.push(l);
            }
        }
        Ok(Created {
            curves: vec![id],
            construction,
            points: vec![("start", start), ("end", end), ("apex", apex)],
            constraints: Vec::new(),
        })
    }

    fn spline_over(
        &mut self,
        pts: &[Point2],
        closed: bool,
        degree: usize,
        fit: bool,
    ) -> SketchResult<Created> {
        require_finite(pts, &[])?;
        if !(1..=5).contains(&degree) {
            return Err(degenerate("the spline degree must be between 1 and 5"));
        }
        // A fit point clicked twice on the same spot is one fit point (and a
        // closing click on the first point just closes the spline); the
        // interpolation needs distinct neighbours.
        let distinct: Vec<Point2>;
        let pts = if fit {
            let mut kept: Vec<Point2> = Vec::with_capacity(pts.len());
            for &p in pts {
                if kept.last().is_none_or(|q| q.distance(p) > tol().linear) {
                    kept.push(p);
                }
            }
            if closed && kept.len() > 1 && kept[0].distance(kept[kept.len() - 1]) <= tol().linear {
                kept.pop();
            }
            distinct = kept;
            &distinct[..]
        } else {
            pts
        };
        let least = if closed { 3 } else { 2 };
        if pts.len() < least {
            return Err(degenerate(format!(
                "a {} spline needs at least {least} {}points",
                if closed { "closed" } else { "open" },
                if fit { "distinct " } else { "" }
            )));
        }
        let ids: Vec<EntityId> = pts.iter().map(|&p| self.add_point(p)).collect();
        // A closed spline runs back to its first point: one more point.
        let most = pts.len() - 1 + usize::from(closed);
        let spline = self.insert(Entity::Spline {
            points: ids,
            degree: degree.min(most),
            closed,
            fit,
            handles: Vec::new(),
            curvature: Vec::new(),
            knots: None,
        });
        Ok(Created {
            curves: vec![spline],
            ..Default::default()
        })
    }

    // -----------------------------------------------------------------
    // Ellipses
    // -----------------------------------------------------------------

    /// Ellipse about `center` whose major semi-axis ends at `major_end`
    /// and whose semi-minor radius is `minor`. The centre and the major-axis
    /// end become points of the sketch (`"center"`, `"major"`).
    pub fn add_ellipse(
        &mut self,
        center: Point2,
        major_end: Point2,
        minor: f64,
    ) -> SketchResult<Created> {
        require_finite(&[center, major_end], &[minor])?;
        if center.distance(major_end) <= tol().linear {
            return Err(degenerate("the ellipse's major axis has zero length"));
        }
        if minor <= tol().linear {
            return Err(degenerate("the ellipse's minor radius must be positive"));
        }
        let c = self.add_point(center);
        let m = self.add_point(major_end);
        let ellipse = self.insert(Entity::Ellipse {
            center: c,
            major: m,
            minor,
        });
        Ok(Created {
            curves: vec![ellipse],
            points: vec![("center", c), ("major", m)],
            ..Default::default()
        })
    }

    /// Ellipse about `center` with its major semi-axis ending at `major_end`
    /// that passes through the point `through` (the semi-minor radius
    /// follows). The point must lie strictly between the ends of the major
    /// axis and off the axis.
    pub fn add_ellipse_through(
        &mut self,
        center: Point2,
        major_end: Point2,
        through: Point2,
    ) -> SketchResult<Created> {
        require_finite(&[center, major_end, through], &[])?;
        let axis = major_end - center;
        let a = axis.length();
        if a <= tol().linear {
            return Err(degenerate("the ellipse's major axis has zero length"));
        }
        let u = axis / a;
        let d = through - center;
        let (x, y) = (d.dot(u), u.perp_dot(d));
        if y.abs() <= tol().linear {
            return Err(degenerate(
                "the point lies on the major axis and cannot set the minor radius",
            ));
        }
        let s = 1.0 - (x / a) * (x / a);
        if s <= 1e-9 {
            return Err(degenerate(
                "the point lies beyond the ends of the major axis",
            ));
        }
        self.add_ellipse(center, major_end, y.abs() / s.sqrt())
    }

    /// Construction lines along the axes of an existing ellipse, as
    /// they are drawn with every ellipse (the major axis line and
    /// the minor axis line). The major axis line runs through the centre to the
    /// ellipse's own major-axis end point; the minor axis line joins the two
    /// ends of the minor axis. Both have the centre as their `Midpoint`, they
    /// are `Perpendicular`, and the end of the minor line lies on the ellipse
    /// (`PointOnCurve`). The lines add no degrees of freedom (none of the
    /// equations is redundant), follow the ellipse when it is resized or
    /// turned, and take dimensions: an angle on the major axis line turns the
    /// ellipse. Deleting a line leaves the ellipse as it is. Returns both
    /// lines as `construction` (major first) and the points `"major_start"`
    /// (the far end of the major axis line), `"minor_start"` and
    /// `"minor_end"`.
    pub fn add_ellipse_axes(&mut self, ellipse: EntityId) -> SketchResult<Created> {
        let (center, major, minor) = match self.entities.get(&ellipse) {
            Some(Entity::Ellipse {
                center,
                major,
                minor,
            }) => (*center, *major, *minor),
            Some(_) => return Err(SketchError::BadReference("ellipse")),
            None => return Err(SketchError::UnknownEntity(ellipse)),
        };
        let (c, m) = (self.point(center)?, self.point(major)?);
        let axis = m - c;
        let a = axis.length();
        if a <= tol().linear || minor <= tol().linear {
            return Err(degenerate("the ellipse has no extent"));
        }
        let v = axis.perp() / a * minor;
        let mark = self.constraint_mark();
        let far = self.add_point(c * 2.0 - m);
        let major_line = self.add_line_between(far, major);
        let minor_line = self.add_line(c - v, c + v);
        self.set_construction(major_line, true);
        self.set_construction(minor_line, true);
        let (minor_start, minor_end) = self.endpoints(minor_line).expect("line end points");
        self.add_constraint(K::Midpoint(center, major_line));
        self.add_constraint(K::Midpoint(center, minor_line));
        self.add_constraint(K::Perpendicular(major_line, minor_line));
        self.add_constraint(K::PointOnCurve(minor_end, ellipse));
        Ok(Created {
            construction: vec![major_line, minor_line],
            points: vec![
                ("major_start", far),
                ("minor_start", minor_start),
                ("minor_end", minor_end),
            ],
            constraints: self.constraints_since(mark),
            ..Default::default()
        })
    }

    // -----------------------------------------------------------------
    // Slots
    // -----------------------------------------------------------------

    /// Straight slot around the cap centres `a` and `b`. Returns the loop
    /// `[top line, cap at b, bottom line, cap at a]` (with the top on the
    /// left of `a`→`b`).
    fn slot_straight(
        &mut self,
        a: Point2,
        b: Point2,
        width: f64,
        centre_line: bool,
    ) -> SketchResult<Created> {
        require_finite(&[a, b], &[width])?;
        let d = b - a;
        let len = d.length();
        if len <= tol().linear {
            return Err(degenerate("the slot's end centres must differ"));
        }
        if width <= tol().linear {
            return Err(degenerate("the slot width must be positive"));
        }
        let n = d.perp() / len * (width * 0.5);
        let mark = self.constraint_mark();
        let ca = self.add_point(a);
        let cb = self.add_point(b);
        let tl = self.add_point(a + n);
        let tr = self.add_point(b + n);
        let br = self.add_point(b - n);
        let bl = self.add_point(a - n);
        let top = self.add_line_between(tl, tr);
        let bottom = self.add_line_between(br, bl);
        let cap_b = self.add_arc_on_points(cb, br, tr);
        let cap_a = self.add_arc_on_points(ca, tl, bl);
        self.add_constraint(K::Tangent(top, cap_b));
        self.add_constraint(K::Tangent(bottom, cap_b));
        self.add_constraint(K::Tangent(top, cap_a));
        self.add_constraint(K::Tangent(bottom, cap_a));
        self.add_constraint(K::Equal(cap_a, cap_b));
        let mut out = Created {
            curves: vec![top, cap_b, bottom, cap_a],
            points: vec![("start_center", ca), ("end_center", cb)],
            ..Default::default()
        };
        if centre_line {
            let line = self.add_line_between(ca, cb);
            self.set_construction(line, true);
            out.construction.push(line);
            let mid = self.add_point((a + b) * 0.5);
            self.add_constraint(K::Midpoint(mid, line));
            out.points.push(("center", mid));
        }
        out.constraints = self.constraints_since(mark);
        Ok(out)
    }

    /// Centre-to-centre slot: `a` and `b` are the centres of the end arcs.
    pub fn add_slot_center_to_center(
        &mut self,
        a: Point2,
        b: Point2,
        width: f64,
    ) -> SketchResult<Created> {
        require_finite(&[a, b], &[width])?;
        self.slot_straight(a, b, width, false)
    }

    /// Overall slot: `p1` and `p2` are the outermost points of the slot's
    /// two ends, so the slot is `|p1 p2|` long overall.
    pub fn add_slot_overall(
        &mut self,
        p1: Point2,
        p2: Point2,
        width: f64,
    ) -> SketchResult<Created> {
        require_finite(&[p1, p2], &[width])?;
        let d = p2 - p1;
        let len = d.length();
        if width <= tol().linear {
            return Err(degenerate("the slot width must be positive"));
        }
        if len <= width + tol().linear {
            return Err(degenerate("the overall slot length must exceed its width"));
        }
        let u = d / len;
        self.slot_straight(p1 + u * (width * 0.5), p2 - u * (width * 0.5), width, false)
    }

    /// Centre-point slot: `center` is the middle of the slot and `end` the
    /// centre of one end arc; the other end arc is centred opposite. The
    /// centre is the `Midpoint` of a construction centre line.
    pub fn add_slot_center_point(
        &mut self,
        center: Point2,
        end: Point2,
        width: f64,
    ) -> SketchResult<Created> {
        require_finite(&[center, end], &[width])?;
        self.slot_straight(center * 2.0 - end, end, width, true)
    }

    /// Slot along a circular arc. The centre arc runs counter-clockwise from
    /// `start` to `end` about `center`; the slot has `width`. Two arcs
    /// concentric with it bound the slot's sides and a semicircular cap
    /// closes each end. Returns the loop `[outer arc, cap at the end, inner
    /// arc, cap at the start]`.
    fn slot_arc(
        &mut self,
        center: Point2,
        start: Point2,
        end: Point2,
        width: f64,
    ) -> SketchResult<Created> {
        require_finite(&[center, start, end], &[width])?;
        let radius = start.distance(center);
        let r = width * 0.5;
        if width <= tol().linear {
            return Err(degenerate("the slot width must be positive"));
        }
        if radius <= r + tol().linear {
            return Err(degenerate(
                "the centre arc radius must exceed half the slot width",
            ));
        }
        if end.distance(center) <= tol().linear {
            return Err(degenerate("the arc end point equals its centre"));
        }
        let t1 = (start - center).to_angle();
        let t2 = (end - center).to_angle();
        let sweep = wrap_tau(t2 - t1);
        if sweep <= tol().angular.max(1e-9) || sweep >= TAU - 1e-9 {
            return Err(degenerate("the slot arc has no extent"));
        }
        // Beyond a half circle the two end caps face each other across the
        // gap of the circle and must not overlap.
        if sweep > PI && 2.0 * radius * ((TAU - sweep) * 0.5).sin() < width - tol().linear {
            return Err(degenerate(
                "the ends of the slot would overlap: the arc is too close to a full circle",
            ));
        }
        let (u1, u2) = (Vec2::from_angle(t1), Vec2::from_angle(t2));
        let mark = self.constraint_mark();
        let c = self.add_point(center);
        let s1 = self.add_point(center + u1 * radius);
        let s2 = self.add_point(center + u2 * radius);
        let o1 = self.add_point(center + u1 * (radius + r));
        let o2 = self.add_point(center + u2 * (radius + r));
        let i1 = self.add_point(center + u1 * (radius - r));
        let i2 = self.add_point(center + u2 * (radius - r));
        // The radii to the end-arc centres are construction lines: handles to
        // dimension the radius of the centre arc and its sweep. (A
        // construction *arc* would add an equal-radius equation that the other
        // arcs already imply, and the redundancy makes dragging unstable.)
        let radius_start = self.add_line_between(c, s1);
        let radius_end = self.add_line_between(c, s2);
        self.set_construction(radius_start, true);
        self.set_construction(radius_end, true);
        let outer = self.add_arc_on_points(c, o1, o2);
        let inner = self.add_arc_on_points(c, i1, i2);
        let cap_start = self.add_arc_on_points(s1, i1, o1);
        let cap_end = self.add_arc_on_points(s2, o2, i2);
        // Tangency at the four joints is all that is needed: together with
        // the equal radii every arc implies for its own end points it makes
        // the caps equal, so no `Equal` (it would be redundant).
        self.add_constraint(K::Tangent(cap_start, outer));
        self.add_constraint(K::Tangent(cap_start, inner));
        self.add_constraint(K::Tangent(cap_end, outer));
        self.add_constraint(K::Tangent(cap_end, inner));
        Ok(Created {
            curves: vec![outer, cap_end, inner, cap_start],
            construction: vec![radius_start, radius_end],
            points: vec![("center", c), ("start_center", s1), ("end_center", s2)],
            constraints: self.constraints_since(mark),
        })
    }

    /// Three-point arc slot: the centre arc passes through `start`, `mid`
    /// and `end`. The returned `"start_center"` and `"end_center"` are the
    /// cap centres at the positions that were given, whichever way round.
    pub fn add_slot_arc_3pt(
        &mut self,
        start: Point2,
        mid: Point2,
        end: Point2,
        width: f64,
    ) -> SketchResult<Created> {
        require_finite(&[start, mid, end], &[width])?;
        let longest = start
            .distance(mid)
            .max(mid.distance(end))
            .max(start.distance(end));
        if (mid - start).perp_dot(end - start).abs() <= tol().linear * longest {
            return Err(degenerate("the three points of the slot arc are collinear"));
        }
        let (centre, _) = circumcircle(start, mid, end)
            .ok_or_else(|| degenerate("the three points are collinear"))?;
        let a0 = (start - centre).to_angle();
        let sweep_end = wrap_tau((end - centre).to_angle() - a0);
        let sweep_mid = wrap_tau((mid - centre).to_angle() - a0);
        if sweep_mid < sweep_end {
            self.slot_arc(centre, start, end, width)
        } else {
            // The centre arc runs counter-clockwise, so it starts at `end`:
            // name the cap centres by the positions that were given.
            let mut made = self.slot_arc(centre, end, start, width)?;
            for (name, _) in made.points.iter_mut() {
                match *name {
                    "start_center" => *name = "end_center",
                    "end_center" => *name = "start_center",
                    _ => {}
                }
            }
            Ok(made)
        }
    }

    /// Centre-point arc slot: the centre arc runs counter-clockwise from
    /// `start` to `end` about `center`.
    pub fn add_slot_arc_center(
        &mut self,
        center: Point2,
        start: Point2,
        end: Point2,
        width: f64,
    ) -> SketchResult<Created> {
        require_finite(&[center, start, end], &[width])?;
        self.slot_arc(center, start, end, width)
    }
}

/// Rejects non-finite coordinates and sizes before anything is built: NaN and
/// infinity would poison the solver and the region extraction.
fn require_finite(points: &[Point2], values: &[f64]) -> SketchResult<()> {
    if points.iter().all(|p| p.x.is_finite() && p.y.is_finite())
        && values.iter().all(|v| v.is_finite())
    {
        Ok(())
    } else {
        Err(degenerate("coordinates and sizes must be finite numbers"))
    }
}

fn check_polygon(sides: usize, size: f64) -> SketchResult<()> {
    if !(3..=360).contains(&sides) {
        return Err(degenerate("a polygon needs 3 to 360 sides"));
    }
    if size <= tol().linear {
        return Err(degenerate("the polygon size must be positive"));
    }
    Ok(())
}

#[cfg(test)]
mod tests;

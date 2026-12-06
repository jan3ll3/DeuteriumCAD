//! Inference snapping for the sketcher.
//!
//! Pure functions (no egui): given a sketch and a cursor position in sketch
//! coordinates, [`find_snap`] decides where the cursor lands and which
//! constraints a point placed there implies. The candidate classes follow
//! the usual priorities: existing points (end points, centres, free
//! points, the sketch origin) beat midpoints, which beat curve/curve
//! intersections, which beat the nearest point on a curve; the inference
//! lines (horizontal or vertical through the point the segment starts from,
//! the perpendicular or the tangent of the curve a chain continues), the
//! alignment with existing points and the grid are only used when nothing
//! else is in reach. An inference line catches the cursor within the same
//! capture radius as the geometry does, so a long segment snaps to it only
//! when nearly exact and a short one from a wide angle. Ties
//! are broken by distance and then by entity id so the result is
//! deterministic.

use crate::sketch_refsnap::{RefGeometry, RefHit};
use cad_geom::intersect2::curve_curve;
use cad_math::{Tolerance, Vec2};
use cad_sketch::entity::{CurveGeom, closest_on};
use cad_sketch::{Entity, EntityId, Sketch};

/// What a snap landed on. Decides the glyph and the implied constraint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapKind {
    /// The sketch origin (no point entity exists there yet).
    Origin,
    /// A free point entity.
    Point,
    /// An end point of a line, arc or spline.
    EndPoint,
    /// The centre of a circle or arc.
    Center,
    /// The midpoint of a line or arc.
    Midpoint,
    /// The crossing of two curves.
    Intersection,
    /// The nearest point on a curve.
    OnCurve,
    /// Horizontal and/or vertical alignment with existing points.
    Alignment,
    /// A node of the grid.
    Grid,
    /// A point of geometry outside the sketch (another sketch, or a model
    /// vertex, edge midpoint or circle centre) projected onto the plane.
    RefPoint,
    /// The nearest point on a curve outside the sketch (another sketch or a
    /// model edge) projected onto the plane.
    RefCurve,
}

impl SnapKind {
    /// Short name for the status bar.
    pub fn label(self) -> &'static str {
        match self {
            SnapKind::Origin => "Origin",
            SnapKind::Point => "Point",
            SnapKind::EndPoint => "End point",
            SnapKind::Center => "Center",
            SnapKind::Midpoint => "Midpoint",
            SnapKind::Intersection => "Intersection",
            SnapKind::OnCurve => "On curve",
            SnapKind::Alignment => "Aligned",
            SnapKind::Grid => "Grid",
            SnapKind::RefPoint => "Reference point",
            SnapKind::RefCurve => "On reference edge",
        }
    }

    /// Does the snap land exactly on an existing point?
    pub fn is_point(self) -> bool {
        matches!(
            self,
            SnapKind::Origin | SnapKind::Point | SnapKind::EndPoint | SnapKind::Center
        )
    }
}

/// The inference line the cursor was caught by, through the point the segment
/// starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Along the sketch X axis.
    Horizontal,
    /// Along the sketch Y axis.
    Vertical,
    /// At a right angle to this line, which the segment continues from.
    Perpendicular(EntityId),
    /// Along the end tangent of this arc, which the segment continues from.
    Tangent(EntityId),
}

/// A point another position is aligned with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignRef {
    /// An existing point entity.
    Point(EntityId),
    /// The sketch origin.
    Origin,
}

/// A dashed inference line from a reference to the snapped position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    /// Reference end.
    pub from: Vec2,
    /// Snapped end.
    pub to: Vec2,
}

/// The outcome of snapping the cursor.
#[derive(Clone, Debug, PartialEq)]
pub struct Snap {
    /// Snapped position (sketch coordinates).
    pub pos: Vec2,
    /// What it landed on; `None` is the free cursor.
    pub kind: Option<SnapKind>,
    /// Point entity the position coincides with (point snaps).
    pub point: Option<EntityId>,
    /// Curve(s) involved: the curve for midpoint/on-curve, both curves for
    /// an intersection.
    pub curves: [Option<EntityId>; 2],
    /// A point sharing this position's `y` (horizontal alignment).
    pub align_h: Option<AlignRef>,
    /// A point sharing this position's `x` (vertical alignment).
    pub align_v: Option<AlignRef>,
    /// Horizontal/vertical inference relative to the tool's reference point.
    pub hv: Option<Axis>,
    /// Dashed inference lines to draw.
    pub guides: Vec<Guide>,
    /// The geometry outside the sketch a [`SnapKind::RefPoint`] or
    /// [`SnapKind::RefCurve`] snap landed on (what Auto project edges on
    /// reference projects before the point is tied to it).
    pub reference: Option<RefHit>,
}

impl Snap {
    /// The free cursor at `pos`.
    pub fn free(pos: Vec2) -> Self {
        Self {
            pos,
            kind: None,
            point: None,
            curves: [None, None],
            align_h: None,
            align_v: None,
            hv: None,
            guides: Vec::new(),
            reference: None,
        }
    }

    /// Does the snap land on an existing point (so a new point placed here
    /// ends the chain / is coincident)?
    pub fn on_point(&self) -> bool {
        self.kind.is_some_and(SnapKind::is_point)
    }

    /// Constraints a new point placed at this snap implies, in a fixed
    /// order. `sk` is consulted to leave out the constraints the solver
    /// cannot enforce: a midpoint constraint only exists for lines, and
    /// point-on-curve only for lines, circles and arcs. The snap still moves
    /// the point to the midpoint of an arc or onto a spline; it just does
    /// not claim a constraint (and so shows no glyph) that nothing would keep.
    // TODO(solver): point-on-spline / arc midpoint constraints
    pub fn implied(&self, sk: &Sketch) -> Vec<Implied> {
        let mut out = Vec::new();
        match self.kind {
            Some(SnapKind::Origin) => out.push(Implied::CoincidentOrigin),
            Some(SnapKind::Point | SnapKind::EndPoint | SnapKind::Center) => {
                if let Some(p) = self.point {
                    out.push(Implied::Coincident(p));
                }
            }
            Some(SnapKind::Midpoint) => {
                if let Some(c) = self.curves[0]
                    && matches!(sk.entities.get(&c), Some(Entity::Line { .. }))
                {
                    out.push(Implied::Midpoint(c));
                }
            }
            Some(SnapKind::Intersection) => {
                for c in self.curves.iter().flatten() {
                    if solver_holds_point_on(sk, *c) {
                        out.push(Implied::PointOnCurve(*c));
                    }
                }
            }
            Some(SnapKind::OnCurve) => {
                if let Some(c) = self.curves[0]
                    && solver_holds_point_on(sk, c)
                {
                    out.push(Implied::PointOnCurve(c));
                }
            }
            _ => {}
        }
        if let Some(a) = self.align_h {
            out.push(Implied::Horizontal(a));
        }
        if let Some(a) = self.align_v {
            out.push(Implied::Vertical(a));
        }
        out
    }
}

/// Does the solver keep a point on this curve? Its point-on-curve equations
/// cover lines, circles and arcs (splines are not handled).
pub fn solver_holds_point_on(sk: &Sketch, curve: EntityId) -> bool {
    matches!(
        sk.entities.get(&curve),
        Some(Entity::Line { .. } | Entity::Circle { .. } | Entity::Arc { .. })
    )
}

/// A constraint implied by a snap, to be added once the point exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Implied {
    /// Coincident with an existing point.
    Coincident(EntityId),
    /// Coincident with the origin point (created on demand).
    CoincidentOrigin,
    /// The point is the midpoint of a line.
    Midpoint(EntityId),
    /// The point lies on a curve.
    PointOnCurve(EntityId),
    /// Horizontally aligned with a reference.
    Horizontal(AlignRef),
    /// Vertically aligned with a reference.
    Vertical(AlignRef),
}

/// Parameters of a snap query.
#[derive(Clone, Debug)]
pub struct SnapOptions<'a> {
    /// Capture radius in sketch units (8 pixels × DPI scale).
    pub radius: f64,
    /// Grid step when "Snap to grid" is on.
    pub grid: Option<f64>,
    /// Entities that must not attract the cursor (the point being dragged
    /// and the curves that own it).
    pub exclude: &'a [EntityId],
    /// Entities the sketch palette hides (Show Construction / Projected
    /// Geometries off): they do not attract the cursor either. Sorted by id
    /// (as `sketch_mode::hidden_entities` makes it): looked up by bisection.
    pub hidden: &'a [EntityId],
    /// Reference point of the inference lines (the start of the line being
    /// drawn).
    pub hv_ref: Option<Vec2>,
    /// A further inference line through `hv_ref`: the unit direction a chained
    /// segment takes to be perpendicular to the previous line, or tangent to
    /// the previous arc, and what landing on it means.
    pub chain_axis: Option<(Vec2, Axis)>,
    /// Do not infer a direction closer than this to the reference.
    pub hv_min_len: f64,
    /// Snap to the sketch origin when no point entity sits there.
    pub origin: bool,
    /// Allow curve snaps (midpoint, intersection, on-curve).
    pub curves: bool,
    /// Allow alignment with existing points.
    pub align: bool,
    /// Allow end points and free points (the origin is `origin`).
    pub points: bool,
    /// Allow centres of circles and arcs.
    pub centers: bool,
    /// Allow midpoints (with `curves`).
    pub midpoints: bool,
    /// Allow curve/curve intersections (with `curves`).
    pub intersections: bool,
    /// Allow the nearest point on a curve (with `curves`).
    pub on_curve: bool,
    /// Geometry outside the sketch offered as extra candidates (other
    /// sketches, model edges); see [`crate::sketch_refsnap`].
    pub refs: Option<&'a RefGeometry>,
}

impl SnapOptions<'_> {
    /// Must `id` be left out of the snaps (excluded or hidden)?
    pub fn skips(&self, id: EntityId) -> bool {
        self.exclude.contains(&id) || self.hidden.binary_search(&id).is_ok()
    }
}

impl Default for SnapOptions<'_> {
    fn default() -> Self {
        Self {
            radius: 0.5,
            grid: None,
            exclude: &[],
            hidden: &[],
            hv_ref: None,
            chain_axis: None,
            hv_min_len: 0.0,
            origin: true,
            curves: true,
            align: true,
            points: true,
            centers: true,
            midpoints: true,
            intersections: true,
            on_curve: true,
            refs: None,
        }
    }
}

struct Cand {
    class: u8,
    dist: f64,
    key: (u32, u32),
    snap: Snap,
}

impl Cand {
    /// Strictly better than `other`?
    fn beats(&self, other: &Cand) -> bool {
        if self.class != other.class {
            return self.class < other.class;
        }
        match self.dist.total_cmp(&other.dist) {
            std::cmp::Ordering::Less => true,
            std::cmp::Ordering::Greater => false,
            std::cmp::Ordering::Equal => self.key < other.key,
        }
    }
}

/// Role of a point entity: end point of a curve, centre of a circle/arc or
/// a free point.
pub fn point_role(sk: &Sketch, id: EntityId) -> SnapKind {
    let mut is_center = false;
    let mut is_end = false;
    for e in sk.entities.values() {
        match e {
            Entity::Point { .. } => {}
            Entity::Line { start, end } => is_end |= *start == id || *end == id,
            Entity::Circle { center, .. } => is_center |= *center == id,
            Entity::Arc { center, start, end } => {
                is_center |= *center == id;
                is_end |= *start == id || *end == id;
            }
            Entity::Spline { points, .. } => {
                is_end |= points.first() == Some(&id) || points.last() == Some(&id);
            }
            Entity::Ellipse { center, major, .. } => {
                is_center |= *center == id;
                is_end |= *major == id;
            }
            Entity::Conic { start, end, .. } => is_end |= *start == id || *end == id,
        }
    }
    if is_end {
        SnapKind::EndPoint
    } else if is_center {
        SnapKind::Center
    } else {
        SnapKind::Point
    }
}

/// [`point_role`] of every point that ends a curve or centres one, in one
/// pass over the entities (points missing from the map are free points):
/// for listing all the points of a big sketch, where asking per point
/// would visit every entity once per point.
pub fn point_roles(sk: &Sketch) -> std::collections::HashMap<EntityId, SnapKind> {
    let mut ends: Vec<EntityId> = Vec::new();
    let mut centers: Vec<EntityId> = Vec::new();
    for e in sk.entities.values() {
        match e {
            Entity::Point { .. } => {}
            Entity::Line { start, end } | Entity::Conic { start, end, .. } => {
                ends.extend([*start, *end]);
            }
            Entity::Circle { center, .. } => centers.push(*center),
            Entity::Arc { center, start, end } => {
                centers.push(*center);
                ends.extend([*start, *end]);
            }
            Entity::Spline { points, .. } => {
                ends.extend(points.first().into_iter().chain(points.last()).copied());
            }
            Entity::Ellipse { center, major, .. } => {
                centers.push(*center);
                ends.push(*major);
            }
        }
    }
    // An end point that is also a centre is an end point.
    let mut roles: std::collections::HashMap<EntityId, SnapKind> =
        centers.into_iter().map(|p| (p, SnapKind::Center)).collect();
    roles.extend(ends.into_iter().map(|p| (p, SnapKind::EndPoint)));
    roles
}

/// Midpoint of a line or arc entity.
pub fn midpoint_of(sk: &Sketch, id: EntityId) -> Option<Vec2> {
    match sk.entities.get(&id)? {
        Entity::Line { start, end } => Some((sk.point(*start).ok()? + sk.point(*end).ok()?) * 0.5),
        Entity::Arc { .. } => {
            let g = sk.curve(id)?;
            Some(g.curve.eval((g.interval.t0 + g.interval.t1) * 0.5))
        }
        _ => None,
    }
}

/// The Shift modifier while picking (2.3): the midpoint of the curve
/// under the cursor (the nearest within `o.radius`: a line or arc of the
/// sketch, or a straight edge, line or arc outside it), however far the
/// cursor is from that midpoint. `None` when no curve is in reach, when the
/// nearest one has no midpoint (a circle, an ellipse, a spline) or when the
/// object snaps are off; the usual snap applies then.
pub fn midpoint_snap(sk: &Sketch, cursor: Vec2, o: &SnapOptions) -> Option<Snap> {
    if !o.curves {
        return None;
    }
    let r = o.radius.max(0.0);
    let mut own: Option<(f64, EntityId)> = None;
    for id in sk.curves() {
        if o.skips(id) {
            continue;
        }
        let Some(g) = sk.curve(id) else { continue };
        let (_, q) = closest_on(&g, cursor);
        let d = q.distance(cursor);
        // Of equally near curves the first created stays.
        if d <= r && own.is_none_or(|(bd, _)| d < bd) {
            own = Some((d, id));
        }
    }
    let own = own.map(|(d, id)| {
        let snap = midpoint_of(sk, id).map(|m| {
            let mut s = Snap::free(m);
            s.kind = Some(SnapKind::Midpoint);
            s.curves[0] = Some(id);
            s
        });
        (d, snap)
    });
    let outside = o
        .refs
        .and_then(|refs| crate::sketch_refsnap::midpoint_candidate(refs, cursor, r));
    // The nearer curve decides; the sketch's own on a tie.
    match (own, outside) {
        (Some((d1, s1)), Some((d2, s2))) => {
            if d1 <= d2 {
                s1
            } else {
                s2
            }
        }
        (Some((_, s)), None) | (None, Some((_, s))) => s,
        (None, None) => None,
    }
}

/// The lines and arcs that end at `point`, each with the unit direction a
/// curve leaving `point` takes to continue it smoothly (beyond the end, along
/// the curve's tangent there), in creation order.
pub fn end_tangents(sk: &Sketch, point: EntityId) -> Vec<(EntityId, Vec2)> {
    let left = |v: Vec2| Vec2::new(-v.y, v.x);
    let mut out = Vec::new();
    for (id, e) in &sk.entities {
        let dir = match e {
            Entity::Line { start, end } if *start == point || *end == point => {
                let (Ok(a), Ok(b)) = (sk.point(*start), sk.point(*end)) else {
                    continue;
                };
                if *end == point { b - a } else { a - b }
            }
            Entity::Arc { center, start, end } if *start == point || *end == point => {
                let (Ok(c), Ok(p)) = (sk.point(*center), sk.point(point)) else {
                    continue;
                };
                // Counter-clockwise from start to end: beyond the end the
                // arc runs on along its left normal, before the start back
                // along the right one.
                if *end == point {
                    left(p - c)
                } else {
                    -left(p - c)
                }
            }
            _ => continue,
        };
        if let Some(u) = dir.try_normalize() {
            out.push((*id, u));
        }
    }
    out
}

/// The tangent inference for the third pick of a 3-point arc (ARC-04):
/// when an end of the arc lies on the end of a line or arc, exactly one
/// circle through both ends leaves that end along the curve's tangent. A
/// cursor within `radius` of the stretch of that circle that the arc would
/// span (from the end along the tangent to the other end) lands on it, and
/// the snap says so with [`Axis::Tangent`] (the commit adds the Tangent
/// constraint). `ends` are the arc's start and end positions; `tangents`
/// lists, for either end (`0` the start, `1` the end), the curves it
/// continues and their outgoing directions (see [`end_tangents`]). Of
/// several candidates the circle nearest to the cursor wins (the first on a
/// tie). `None` when the cursor is near none of them.
pub fn arc_tangent_snap(
    ends: [Vec2; 2],
    tangents: &[(usize, EntityId, Vec2)],
    cursor: Vec2,
    radius: f64,
) -> Option<Snap> {
    let tol = Tolerance::default();
    let mut best: Option<(f64, Snap)> = None;
    for &(which, curve, t) in tangents {
        let (p, q) = if which == 0 {
            (ends[0], ends[1])
        } else {
            (ends[1], ends[0])
        };
        let n = Vec2::new(-t.y, t.x);
        let chord = q - p;
        let along = n.dot(chord);
        // The other end on the tangent line: the "arc" would be straight.
        if along.abs() <= tol.linear.max(chord.length() * 1e-9) {
            continue;
        }
        // Centre on the normal through `p`, as far from `p` as from `q`.
        let s = chord.length_squared() / (2.0 * along);
        let c = p + n * s;
        let r = s.abs();
        let off = cursor - c;
        let d = (off.length() - r).abs();
        if d > radius || off.length() <= tol.linear {
            continue;
        }
        // Leaving `p` along `t` turns counter-clockwise about a centre on
        // the left: the cursor must lie on the sweep from `p` to `q`.
        let angle = |v: Vec2| v.y.atan2(v.x);
        let ccw = s > 0.0;
        let sweep = |v: Vec2| {
            let a = angle(v) - angle(p - c);
            let a = if ccw { a } else { -a };
            a.rem_euclid(std::f64::consts::TAU)
        };
        if sweep(off) >= sweep(q - c) {
            continue;
        }
        if best.as_ref().is_none_or(|(bd, _)| d < *bd) {
            let mut snap = Snap::free(c + off / off.length() * r);
            snap.hv = Some(Axis::Tangent(curve));
            best = Some((d, snap));
        }
    }
    best.map(|(_, s)| s)
}

/// Snaps the cursor. See the module documentation for the priorities.
pub fn find_snap(sk: &Sketch, cursor: Vec2, o: &SnapOptions) -> Snap {
    let r = o.radius.max(0.0);
    let tol = Tolerance::default();
    let mut best: Option<Cand> = None;
    let mut consider = |c: Cand| {
        if best.as_ref().is_none_or(|b| c.beats(b)) {
            best = Some(c);
        }
    };

    // Class 0: points.
    let mut origin_taken = false;
    for (id, pos) in sk.points() {
        if o.skips(id) {
            continue;
        }
        if tol.zero(pos.length()) {
            origin_taken = true;
        }
        let d = pos.distance(cursor);
        if d <= r {
            let kind = point_role(sk, id);
            let allowed = match kind {
                SnapKind::Center => o.centers,
                _ => o.points,
            };
            if !allowed {
                continue;
            }
            let mut snap = Snap::free(pos);
            snap.kind = Some(kind);
            snap.point = Some(id);
            consider(Cand {
                class: 0,
                dist: d,
                key: (id.0, 0),
                snap,
            });
        }
    }
    if o.origin && !origin_taken && cursor.length() <= r {
        let mut snap = Snap::free(Vec2::ZERO);
        snap.kind = Some(SnapKind::Origin);
        consider(Cand {
            class: 0,
            dist: cursor.length(),
            key: (u32::MAX, 0),
            snap,
        });
    }

    // Classes 1-3: curves in reach.
    if o.curves {
        let mut near: Vec<(EntityId, CurveGeom, Vec2, f64)> = Vec::new();
        for id in sk.curves() {
            if o.skips(id) {
                continue;
            }
            // Out of reach by its box: not built (thousands of curves in
            // an imported drawing).
            if sk.curve_box(id).is_some_and(|b| !b.contains(cursor, r)) {
                continue;
            }
            let Some(g) = sk.curve(id) else { continue };
            let (_, q) = closest_on(&g, cursor);
            let d = q.distance(cursor);
            if d <= r {
                near.push((id, g, q, d));
            }
        }
        near.sort_by(|a, b| a.3.total_cmp(&b.3).then(a.0.cmp(&b.0)));
        near.truncate(12);
        for (id, _, q, d) in &near {
            if o.midpoints
                && let Some(m) = midpoint_of(sk, *id)
            {
                let dm = m.distance(cursor);
                if dm <= r {
                    let mut snap = Snap::free(m);
                    snap.kind = Some(SnapKind::Midpoint);
                    snap.curves[0] = Some(*id);
                    consider(Cand {
                        class: 1,
                        dist: dm,
                        key: (id.0, 0),
                        snap,
                    });
                }
            }
            if o.on_curve {
                let mut snap = Snap::free(*q);
                snap.kind = Some(SnapKind::OnCurve);
                snap.curves[0] = Some(*id);
                consider(Cand {
                    class: 3,
                    dist: *d,
                    key: (id.0, 0),
                    snap,
                });
            }
        }
        let tol = Tolerance::default();
        let pairs = if o.intersections { near.len() } else { 0 };
        for i in 0..pairs {
            for j in (i + 1)..pairs {
                let (ia, ga, ..) = &near[i];
                let (ib, gb, ..) = &near[j];
                for is in curve_curve(&ga.curve, ga.interval, &gb.curve, gb.interval, &tol) {
                    let d = is.p.distance(cursor);
                    if d <= r {
                        let mut snap = Snap::free(is.p);
                        snap.kind = Some(SnapKind::Intersection);
                        let (lo, hi) = if ia < ib { (*ia, *ib) } else { (*ib, *ia) };
                        snap.curves = [Some(lo), Some(hi)];
                        consider(Cand {
                            class: 2,
                            dist: d,
                            key: (lo.0, hi.0),
                            snap,
                        });
                    }
                }
            }
        }
    }
    // Geometry outside the sketch: other sketches and model edges.
    if let Some(refs) = o.refs {
        for c in crate::sketch_refsnap::candidates(refs, cursor, o) {
            consider(Cand {
                class: c.class,
                dist: c.dist,
                key: c.key,
                snap: c.snap,
            });
        }
    }
    if let Some(c) = best {
        return c.snap;
    }

    // Inference lines, alignment and the grid for the free cursor.
    let mut snap = Snap::free(cursor);
    let mut pos = cursor;
    let mut fixed_x = false;
    let mut fixed_y = false;
    let mut hv_from: Option<Vec2> = None;
    if let Some(s) = o.hv_ref {
        let d = cursor - s;
        if d.length() >= o.hv_min_len.max(tol.linear) {
            // How far the cursor is from the inference line along `u`.
            let off = |u: Vec2| u.perp_dot(d).abs();
            // Horizontal and vertical come first, the chain's own line only
            // when neither is in reach.
            let hv = [(Vec2::X, Axis::Horizontal), (Vec2::Y, Axis::Vertical)]
                .into_iter()
                .filter(|(u, _)| off(*u) <= r)
                .min_by(|a, b| off(a.0).total_cmp(&off(b.0)));
            // A segment leaves an arc along its tangent, not back over it.
            let chain = o.chain_axis.filter(|(u, axis)| {
                off(*u) <= r && (!matches!(axis, Axis::Tangent(_)) || d.dot(*u) > 0.0)
            });
            if let Some((u, axis)) = hv.or(chain) {
                pos = s + u * d.dot(u);
                match axis {
                    Axis::Horizontal => fixed_y = true,
                    Axis::Vertical => fixed_x = true,
                    Axis::Perpendicular(_) | Axis::Tangent(_) => {
                        fixed_x = true;
                        fixed_y = true;
                    }
                }
                snap.hv = Some(axis);
                hv_from = Some(s);
            }
        }
    }
    if o.align {
        let mut best_h: Option<(f64, u32, AlignRef, Vec2)> = None;
        let mut best_v: Option<(f64, u32, AlignRef, Vec2)> = None;
        let mut consider_ref = |rf: AlignRef, key: u32, p: Vec2| {
            let dy = (p.y - cursor.y).abs();
            if !fixed_y && dy <= r && best_h.as_ref().is_none_or(|b| (dy, key) < (b.0, b.1)) {
                best_h = Some((dy, key, rf, p));
            }
            let dx = (p.x - cursor.x).abs();
            if !fixed_x && dx <= r && best_v.as_ref().is_none_or(|b| (dx, key) < (b.0, b.1)) {
                best_v = Some((dx, key, rf, p));
            }
        };
        for (id, p) in sk.points() {
            if !o.skips(id) {
                consider_ref(AlignRef::Point(id), id.0, p);
            }
        }
        if o.origin && !origin_taken {
            consider_ref(AlignRef::Origin, u32::MAX, Vec2::ZERO);
        }
        if let Some((_, _, rf, p)) = best_h {
            pos.y = p.y;
            fixed_y = true;
            snap.align_h = Some(rf);
            snap.guides.push(Guide { from: p, to: pos });
        }
        if let Some((_, _, rf, p)) = best_v {
            pos.x = p.x;
            fixed_x = true;
            snap.align_v = Some(rf);
            snap.guides.push(Guide { from: p, to: pos });
        }
        // Guides end at the final position (both axes may have moved it).
        for g in &mut snap.guides {
            g.to = pos;
        }
    }
    if let Some(from) = hv_from {
        snap.guides.push(Guide { from, to: pos });
    }
    let aligned = snap.align_h.is_some() || snap.align_v.is_some();
    let mut grid_used = false;
    if let Some(step) = o.grid.filter(|s| *s > 0.0) {
        if !fixed_x {
            pos.x = (pos.x / step).round() * step;
            grid_used = true;
        }
        if !fixed_y {
            pos.y = (pos.y / step).round() * step;
            grid_used = true;
        }
        for g in &mut snap.guides {
            g.to = pos;
        }
    }
    snap.pos = pos;
    snap.kind = if aligned {
        Some(SnapKind::Alignment)
    } else if grid_used {
        Some(SnapKind::Grid)
    } else {
        None
    };
    snap
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(radius: f64) -> SnapOptions<'static> {
        SnapOptions {
            radius,
            ..Default::default()
        }
    }

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    #[test]
    fn snaps_to_nearest_point_within_radius() {
        let mut sk = Sketch::new();
        let a = sk.add_point(v(10.0, 0.0));
        let b = sk.add_point(v(10.4, 0.0));
        let s = find_snap(&sk, v(10.3, 0.1), &opts(0.5));
        assert_eq!(s.point, Some(b));
        assert_eq!(s.kind, Some(SnapKind::Point));
        assert_eq!(s.pos, v(10.4, 0.0));
        let s = find_snap(&sk, v(10.0, 0.2), &opts(0.5));
        assert_eq!(s.point, Some(a));
        // Out of reach: free cursor.
        let s = find_snap(&sk, v(12.0, 5.0), &opts(0.5));
        assert_eq!(s.kind, None);
        assert_eq!(s.pos, v(12.0, 5.0));
        assert!(s.kind.is_none() && s.hv.is_none());
    }

    #[test]
    fn point_roles_are_classified() {
        let mut sk = Sketch::new();
        let line = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
        let (s, e) = sk.endpoints(line).unwrap();
        let circle = sk.add_circle(v(20.0, 20.0), 3.0);
        let c = sk.center_of(circle).unwrap();
        let free = sk.add_point(v(-5.0, 5.0));
        assert_eq!(point_role(&sk, s), SnapKind::EndPoint);
        assert_eq!(point_role(&sk, e), SnapKind::EndPoint);
        assert_eq!(point_role(&sk, c), SnapKind::Center);
        assert_eq!(point_role(&sk, free), SnapKind::Point);
        let snap = find_snap(&sk, v(20.1, 20.0), &opts(0.5));
        assert_eq!(snap.kind, Some(SnapKind::Center));
        assert_eq!(snap.point, Some(c));
    }

    #[test]
    fn points_beat_midpoints_beat_curves() {
        let mut sk = Sketch::new();
        let line = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
        // Cursor near the midpoint: midpoint wins over on-curve.
        let s = find_snap(&sk, v(5.1, 0.2), &opts(0.5));
        assert_eq!(s.kind, Some(SnapKind::Midpoint));
        assert_eq!(s.pos, v(5.0, 0.0));
        assert_eq!(s.curves[0], Some(line));
        // Cursor near an end point: the point wins even though the curve is closer.
        let s = find_snap(&sk, v(0.3, 0.0), &opts(0.5));
        assert_eq!(s.kind, Some(SnapKind::EndPoint));
        assert_eq!(s.pos, v(0.0, 0.0));
        // Far from both: nearest point on the curve.
        let s = find_snap(&sk, v(2.5, 0.3), &opts(0.5));
        assert_eq!(s.kind, Some(SnapKind::OnCurve));
        assert!((s.pos - v(2.5, 0.0)).length() < 1e-12);
    }

    #[test]
    fn arc_midpoint_and_bounds() {
        let mut sk = Sketch::new();
        // Quarter arc from (10, 0) to (0, 10) about the origin (ccw).
        let arc = sk.add_arc(v(0.0, 0.0), v(10.0, 0.0), v(0.0, 10.0));
        let m = midpoint_of(&sk, arc).unwrap();
        assert!((m - v(10.0 * 0.5f64.sqrt(), 10.0 * 0.5f64.sqrt())).length() < 1e-9);
        let s = find_snap(&sk, m + v(0.1, 0.1), &opts(0.5));
        assert_eq!(s.kind, Some(SnapKind::Midpoint));
        // The opposite side of the circle is not part of the arc.
        let s = find_snap(&sk, v(-10.0, 0.05), &opts(0.5));
        assert_ne!(s.kind, Some(SnapKind::OnCurve));
    }

    #[test]
    fn intersections_of_lines_and_circles() {
        let mut sk = Sketch::new();
        let l1 = sk.add_line(v(0.0, 0.0), v(10.0, 10.0));
        let l2 = sk.add_line(v(0.0, 6.0), v(10.0, 0.0));
        let s = find_snap(&sk, v(3.9, 3.6), &opts(0.5));
        assert_eq!(s.kind, Some(SnapKind::Intersection));
        assert!((s.pos - v(3.75, 3.75)).length() < 1e-9);
        assert_eq!(s.curves, [Some(l1), Some(l2)]);
        // Line crossing a circle.
        let mut sk = Sketch::new();
        let line = sk.add_line(v(-10.0, 0.0), v(10.0, 0.0));
        let circle = sk.add_circle(v(0.0, 0.0), 5.0);
        let s = find_snap(&sk, v(5.0, 0.2), &opts(0.5));
        assert_eq!(s.kind, Some(SnapKind::Intersection));
        assert!((s.pos - v(5.0, 0.0)).length() < 1e-6);
        assert_eq!(s.curves, [Some(line), Some(circle)]);
        // The centre is a point snap and beats the on-curve candidates.
        let s = find_snap(&sk, v(0.1, 0.1), &opts(0.5));
        assert_eq!(s.kind, Some(SnapKind::Center));
    }

    #[test]
    fn alignment_with_points_gives_guides() {
        let mut sk = Sketch::new();
        let p = sk.add_point(v(10.0, 20.0));
        let q = sk.add_point(v(-30.0, 5.0));
        // Cursor near y = 20 and x = -30: aligned with both.
        let s = find_snap(&sk, v(-30.2, 19.8), &opts(0.5));
        // x = -30.2 is within 0.5 of q.x, y = 19.8 within 0.5 of p.y.
        assert_eq!(s.kind, Some(SnapKind::Alignment));
        assert_eq!(s.align_h, Some(AlignRef::Point(p)));
        assert_eq!(s.align_v, Some(AlignRef::Point(q)));
        assert_eq!(s.pos, v(-30.0, 20.0));
        assert_eq!(s.guides.len(), 2);
        assert!(s.guides.iter().all(|g| g.to == s.pos));
        // Only horizontal.
        let s = find_snap(&sk, v(3.0, 20.3), &opts(0.5));
        assert_eq!(s.align_h, Some(AlignRef::Point(p)));
        assert_eq!(s.align_v, None);
        assert_eq!(s.pos, v(3.0, 20.0));
        // Alignment can be turned off.
        let mut o = opts(0.5);
        o.align = false;
        let s = find_snap(&sk, v(3.0, 20.3), &o);
        assert_eq!(s.kind, None);
    }

    #[test]
    fn origin_snap_and_alignment() {
        let sk = Sketch::new();
        let s = find_snap(&sk, v(0.2, -0.1), &opts(0.5));
        assert_eq!(s.kind, Some(SnapKind::Origin));
        assert_eq!(s.pos, Vec2::ZERO);
        assert_eq!(s.point, None);
        assert_eq!(s.implied(&sk), vec![Implied::CoincidentOrigin]);
        // Aligned with the origin.
        let s = find_snap(&sk, v(30.0, 0.3), &opts(0.5));
        assert_eq!(s.align_h, Some(AlignRef::Origin));
        assert_eq!(s.pos, v(30.0, 0.0));
        // Origin snapping off.
        let mut o = opts(0.5);
        o.origin = false;
        assert_eq!(find_snap(&sk, v(0.2, -0.1), &o).kind, None);
        // A real point at the origin replaces the pseudo candidate.
        let mut sk = Sketch::new();
        let p = sk.add_point(Vec2::ZERO);
        let s = find_snap(&sk, v(0.2, -0.1), &opts(0.5));
        assert_eq!(s.point, Some(p));
    }

    #[test]
    fn horizontal_vertical_inference_from_reference() {
        let sk = Sketch::new();
        let mut o = opts(0.5);
        o.hv_ref = Some(v(10.0, 10.0));
        o.hv_min_len = 1.0;
        // 0.4 off horizontal, within the capture radius: on the line.
        let s = find_snap(&sk, v(50.0, 10.4), &o);
        assert_eq!(s.hv, Some(Axis::Horizontal));
        assert_eq!(s.pos, v(50.0, 10.0));
        assert_eq!(s.guides.len(), 1);
        assert_eq!(s.guides[0].from, v(10.0, 10.0));
        // The band does not grow with the length: 0.4 off at 400 as well,
        // and 1 degree off at 40 (0.7) is free.
        let s = find_snap(&sk, v(410.0, 9.6), &o);
        assert_eq!(s.hv, Some(Axis::Horizontal));
        assert_eq!(s.pos, v(410.0, 10.0));
        let s = find_snap(&sk, v(50.0, 10.0 + 40.0 * 1f64.to_radians().tan()), &o);
        assert_eq!(s.hv, None);
        // Vertical.
        let s = find_snap(&sk, v(10.4, 60.0), &o);
        assert_eq!(s.hv, Some(Axis::Vertical));
        assert_eq!(s.pos, v(10.0, 60.0));
        // Too close to the reference: no inference.
        let s = find_snap(&sk, v(10.4, 10.3), &o);
        assert_eq!(s.hv, None);
        // Point snaps still win.
        let mut sk = Sketch::new();
        sk.add_point(v(50.0, 10.4));
        let s = find_snap(&sk, v(50.0, 10.3), &o);
        assert_eq!(s.kind, Some(SnapKind::Point));
        assert_eq!(s.hv, None);
    }

    #[test]
    fn the_chain_axis_infers_perpendicular_and_tangent() {
        let mut sk = Sketch::new();
        let line = sk.add_line(v(0.0, 0.0), v(30.0, 40.0));
        let end = v(30.0, 40.0);
        let t = v(0.6, 0.8);
        let n = v(-0.8, 0.6);
        let mut o = opts(0.5);
        o.hv_ref = Some(end);
        o.hv_min_len = 1.0;
        o.chain_axis = Some((n, Axis::Perpendicular(line)));
        // 20 along the perpendicular and 0.3 beside it: on the perpendicular.
        let s = find_snap(&sk, end + n * 20.0 + t * 0.3, &o);
        assert_eq!(s.hv, Some(Axis::Perpendicular(line)));
        assert!((s.pos - (end + n * 20.0)).length() < 1e-9, "{:?}", s.pos);
        assert_eq!(
            s.guides,
            vec![Guide {
                from: end,
                to: s.pos
            }]
        );
        // Either way along it; a whole unit beside it is free.
        let s = find_snap(&sk, end - n * 20.0 + t * 0.3, &o);
        assert_eq!(s.hv, Some(Axis::Perpendicular(line)));
        let s = find_snap(&sk, end + n * 20.0 + t * 1.0, &o);
        assert_eq!(s.hv, None);
        // Horizontal and vertical come first.
        let s = find_snap(&sk, v(60.0, 40.2), &o);
        assert_eq!(s.hv, Some(Axis::Horizontal));
        assert_eq!(s.pos, v(60.0, 40.0));
        // A tangent axis only continues the arc forwards.
        let arc = sk.add_arc(v(100.0, 0.0), v(120.0, 0.0), v(110.0, 10.0 * 3f64.sqrt()));
        let end = v(110.0, 10.0 * 3f64.sqrt());
        let t = v(-0.5 * 3f64.sqrt(), 0.5);
        let n = v(-t.y, t.x);
        o.hv_ref = Some(end);
        o.chain_axis = Some((t, Axis::Tangent(arc)));
        let s = find_snap(&sk, end + t * 20.0 + n * 0.3, &o);
        assert_eq!(s.hv, Some(Axis::Tangent(arc)));
        assert!((s.pos - (end + t * 20.0)).length() < 1e-9, "{:?}", s.pos);
        let s = find_snap(&sk, end - t * 20.0 + n * 0.3, &o);
        assert_eq!((s.hv, s.kind), (None, None));
    }

    #[test]
    fn grid_rounds_free_axes_only() {
        let sk = Sketch::new();
        let mut o = opts(0.5);
        o.grid = Some(5.0);
        o.origin = false;
        let s = find_snap(&sk, v(12.4, 7.6), &o);
        assert_eq!(s.kind, Some(SnapKind::Grid));
        assert_eq!(s.pos, v(10.0, 10.0));
        // Alignment on one axis keeps that axis exact; the other is on the grid.
        let mut sk = Sketch::new();
        sk.add_point(v(3.3, 41.0));
        let s = find_snap(&sk, v(12.4, 40.8), &o);
        assert_eq!(s.kind, Some(SnapKind::Alignment));
        assert_eq!(s.pos, v(10.0, 41.0));
        // Points still win over the grid.
        let s = find_snap(&sk, v(3.5, 41.2), &o);
        assert_eq!(s.kind, Some(SnapKind::Point));
        assert_eq!(s.pos, v(3.3, 41.0));
    }

    #[test]
    fn excluded_entities_do_not_attract() {
        let mut sk = Sketch::new();
        let line = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
        let (s, _) = sk.endpoints(line).unwrap();
        let mut o = opts(0.5);
        let ex = [s, line];
        o.exclude = &ex;
        o.origin = false;
        o.align = false;
        // Nothing but the other end point is left near the start.
        let r = find_snap(&sk, v(0.1, 0.1), &o);
        assert_eq!(r.kind, None);
        let r = find_snap(&sk, v(9.9, 0.1), &o);
        assert_eq!(r.kind, Some(SnapKind::EndPoint));
    }

    #[test]
    fn implied_constraints_per_kind() {
        let mut sk = Sketch::new();
        let line = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
        let arc = sk.add_arc(v(0.0, 20.0), v(10.0, 20.0), v(0.0, 30.0));
        let (s, _) = sk.endpoints(line).unwrap();
        let end = find_snap(&sk, v(0.1, 0.0), &opts(0.5));
        assert_eq!(end.implied(&sk), vec![Implied::Coincident(s)]);
        let mid = find_snap(&sk, v(5.1, 0.1), &opts(0.5));
        assert_eq!(mid.implied(&sk), vec![Implied::Midpoint(line)]);
        // Arc midpoints have no constraint.
        let m = midpoint_of(&sk, arc).unwrap();
        let amid = find_snap(&sk, m, &opts(0.5));
        assert_eq!(amid.kind, Some(SnapKind::Midpoint));
        assert!(amid.implied(&sk).is_empty());
        let on = find_snap(&sk, v(2.0, 0.2), &opts(0.5));
        assert_eq!(on.implied(&sk), vec![Implied::PointOnCurve(line)]);
        let mut sk2 = Sketch::new();
        let l1 = sk2.add_line(v(0.0, 0.0), v(10.0, 10.0));
        let l2 = sk2.add_line(v(0.0, 6.0), v(10.0, 0.0));
        let x = find_snap(&sk2, v(3.75, 3.75), &opts(0.5));
        assert_eq!(
            x.implied(&sk2),
            vec![Implied::PointOnCurve(l1), Implied::PointOnCurve(l2)]
        );
        let mut sk3 = Sketch::new();
        let p = sk3.add_point(v(10.0, 20.0));
        let al = find_snap(&sk3, v(-30.0, 20.2), &opts(0.5));
        assert_eq!(
            al.implied(&sk3),
            vec![Implied::Horizontal(AlignRef::Point(p))]
        );
    }

    #[test]
    fn constraints_the_solver_cannot_keep_are_not_implied() {
        let mut sk = Sketch::new();
        let spline = sk.add_spline(&[v(0.0, 0.0), v(10.0, 10.0), v(20.0, 0.0)], false);
        let line = sk.add_line(v(10.0, -20.0), v(10.0, 40.0));
        let arc = sk.add_arc(v(50.0, 0.0), v(60.0, 0.0), v(50.0, 10.0));
        let circle = sk.add_circle(v(80.0, 0.0), 5.0);
        // The cursor still lands on the spline, but nothing would keep a
        // point there: no constraint (so no glyph).
        let g = sk.curve(spline).unwrap();
        let on = g.curve.eval(g.interval.t0 + g.interval.length() * 0.25);
        let s = find_snap(&sk, on + v(0.0, 0.1), &opts(0.5));
        assert_eq!(s.kind, Some(SnapKind::OnCurve));
        assert_eq!(s.curves[0], Some(spline));
        assert!((s.pos - on).length() < 0.1);
        assert!(s.implied(&sk).is_empty());
        // At a crossing only the curve the solver handles is constrained.
        let mut x = Snap::free(v(10.0, 5.0));
        x.kind = Some(SnapKind::Intersection);
        x.curves = [Some(spline), Some(line)];
        assert_eq!(x.implied(&sk), vec![Implied::PointOnCurve(line)]);
        x.curves = [Some(spline), None];
        assert!(x.implied(&sk).is_empty());
        // Arcs and circles are held, an arc's midpoint is only a position.
        for c in [arc, circle, line] {
            let mut s = Snap::free(v(0.0, 0.0));
            s.kind = Some(SnapKind::OnCurve);
            s.curves[0] = Some(c);
            assert_eq!(s.implied(&sk), vec![Implied::PointOnCurve(c)]);
        }
        let m = midpoint_of(&sk, arc).unwrap();
        let s = find_snap(&sk, m, &opts(0.5));
        assert_eq!(s.kind, Some(SnapKind::Midpoint));
        assert!((s.pos - m).length() < 1e-9, "the position is kept");
        assert!(s.implied(&sk).is_empty());
    }

    #[test]
    fn shift_snaps_to_the_midpoint_of_the_curve_under_the_cursor() {
        use crate::sketch_refsnap::{RefCurve, RefPoint, RefRole, RefSource};
        let mut sk = Sketch::new();
        let line = sk.add_line(v(0.0, 0.0), v(40.0, 0.0));
        sk.add_circle(v(0.0, 30.0), 5.0);
        // Near the line's end, far from its middle: the middle all the same.
        let s = midpoint_snap(&sk, v(1.0, 0.3), &opts(0.5)).expect("a midpoint");
        assert_eq!(
            (s.kind, s.pos, s.curves[0]),
            (Some(SnapKind::Midpoint), v(20.0, 0.0), Some(line))
        );
        assert_eq!(s.implied(&sk), vec![Implied::Midpoint(line)]);
        // A circle has no midpoint, empty space has no curve, and with the
        // object snaps off there is none either.
        assert!(midpoint_snap(&sk, v(5.1, 30.0), &opts(0.5)).is_none());
        assert!(midpoint_snap(&sk, v(20.0, 10.0), &opts(0.5)).is_none());
        let mut off = opts(0.5);
        off.curves = false;
        assert!(midpoint_snap(&sk, v(1.0, 0.3), &off).is_none());
        // An edge outside the sketch: its midpoint, naming the edge.
        let edge = RefSource::Sketch {
            sketch: cad_doc::FeatureId(9),
            entity: EntityId(4),
        };
        let refs = RefGeometry {
            points: vec![RefPoint {
                pos: v(5.0, 20.0),
                role: RefRole::Midpoint,
                source: edge,
                depth: 0.0,
            }],
            curves: vec![RefCurve {
                points: vec![v(0.0, 20.0), v(10.0, 20.0)],
                min: v(0.0, 20.0),
                max: v(10.0, 20.0),
                source: edge,
                depth: 0.0,
            }],
        };
        let mut o = opts(0.5);
        o.refs = Some(&refs);
        let s = midpoint_snap(&sk, v(9.0, 20.2), &o).expect("the edge's midpoint");
        assert_eq!((s.kind, s.pos), (Some(SnapKind::RefPoint), v(5.0, 20.0)));
        assert_eq!(
            s.reference.map(|r| (r.source, r.role)),
            Some((edge, Some(RefRole::Midpoint)))
        );
        // The sketch's own line still wins near it.
        let s = midpoint_snap(&sk, v(1.0, 0.3), &o).unwrap();
        assert_eq!(s.curves[0], Some(line));
    }

    #[test]
    fn deterministic_ties_prefer_lowest_id() {
        let mut sk = Sketch::new();
        let a = sk.add_point(v(-1.0, 0.0));
        let _b = sk.add_point(v(1.0, 0.0));
        let mut o = opts(2.0);
        o.origin = false;
        let s = find_snap(&sk, v(0.0, 0.0), &o);
        assert_eq!(s.point, Some(a));
    }

    #[test]
    fn point_roles_match_point_role_for_every_point() {
        let mut sk = Sketch::with_origin();
        let line = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
        let (_, e) = sk.endpoints(line).unwrap();
        // An arc whose centre is the line's end: an end point wins.
        let c = sk.add_point(v(20.0, 0.0));
        let s1 = sk.add_point(v(25.0, 0.0));
        let s2 = sk.add_point(v(20.0, 5.0));
        sk.add_arc_on_points(c, s1, s2);
        sk.add_arc_on_points(e, s1, s2);
        sk.add_circle(v(-5.0, -5.0), 2.0);
        sk.add_spline_fit(&[v(0.0, 10.0), v(5.0, 15.0), v(10.0, 10.0)], false, 3)
            .unwrap();
        sk.add_ellipse(v(30.0, 30.0), v(40.0, 30.0), 3.0).unwrap();
        sk.add_conic_checked(v(0.0, 40.0), v(10.0, 40.0), v(5.0, 45.0), 0.4, true)
            .unwrap();
        sk.add_point(v(-9.0, 9.0));
        let roles = point_roles(&sk);
        for (id, _) in sk.points() {
            let one = point_role(&sk, id);
            let all = roles.get(&id).copied().unwrap_or(SnapKind::Point);
            assert_eq!(one, all, "point {id:?}");
        }
    }

    #[test]
    fn the_third_pick_of_an_arc_snaps_onto_the_tangent_circle() {
        let mut sk = Sketch::new();
        // A line ending at (10, 0), leaving along +x.
        let line = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
        let (_, end) = sk.endpoints(line).unwrap();
        let t = end_tangents(&sk, end);
        assert_eq!(t, vec![(line, v(1.0, 0.0))]);
        let tangents = [(0, line, t[0].1)];
        // Arc from (10, 0) to (10, 20): the tangent circle is centred at
        // (10, 10) with radius 10, the arc runs through (20, 10).
        let ends = [v(10.0, 0.0), v(10.0, 20.0)];
        let s = arc_tangent_snap(ends, &tangents, v(20.3, 10.2), 0.5).expect("a snap");
        assert_eq!(s.hv, Some(Axis::Tangent(line)));
        assert!((s.pos.distance(v(10.0, 10.0)) - 10.0).abs() < 1e-12);
        // The other half of the circle doubles back: no snap; nor far away.
        assert!(arc_tangent_snap(ends, &tangents, v(0.2, 10.0), 0.5).is_none());
        assert!(arc_tangent_snap(ends, &tangents, v(16.0, 10.0), 0.5).is_none());
        // The far end on the tangent line: no circle at all.
        let straight = [v(10.0, 0.0), v(30.0, 0.0)];
        assert!(arc_tangent_snap(straight, &tangents, v(20.0, 0.0), 0.5).is_none());
        // Below the line the circle is centred below: clockwise.
        let below = [v(10.0, 0.0), v(10.0, -20.0)];
        let s = arc_tangent_snap(below, &tangents, v(20.0, -10.3), 0.5).expect("a snap");
        assert!((s.pos.distance(v(10.0, -10.0)) - 10.0).abs() < 1e-12);
        assert!(s.pos.distance(v(20.0, -10.3)) < 0.31, "{:?}", s.pos);
        // An arc ending where it starts the arc: the end of an arc leaves
        // along its tangent (counter-clockwise: the left normal).
        let mut sk = Sketch::new();
        let arc = sk.add_arc(v(0.0, 0.0), v(10.0, 0.0), v(0.0, 10.0));
        let (_, e) = sk.endpoints(arc).unwrap();
        let t = end_tangents(&sk, e);
        assert_eq!(t.len(), 1);
        assert!((t[0].1 - v(-1.0, 0.0)).length() < 1e-12, "{t:?}");
    }
}

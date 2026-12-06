//! Turns a finished tool [`Spec`] into command-layer calls.
//!
//! The geometry is created with the existing `sketch.*` commands; the
//! constraints implied by snapping (coincident, midpoint, point on curve,
//! alignment) and the dimensions the user locked in the on-screen value
//! boxes are added with `sketch.constrain`. A whole commit is one undo step.

use crate::sketch_snap::{AlignRef, Axis, Implied, Snap, SnapKind};
use crate::sketch_tools::{FieldId, Lock, PolygonKind, SlotKind, Spec, below, left, lock_value};
use cad_api::ApiError;
use cad_math::{Tolerance, Vec2};
use cad_sketch::{ConstraintKind, Entity, EntityId, Sketch};
use serde_json::{Value, json};

/// What the commit code needs from the application: run commands, read the
/// solved sketch and group undo steps.
pub trait SketchHost {
    /// Runs a command.
    fn run(&mut self, name: &str, args: Value) -> Result<Value, ApiError>;
    /// The active sketch (solved, so positions are current).
    fn sketch(&self) -> Option<&Sketch>;
    /// Number of undo steps recorded so far.
    fn undo_depth(&self) -> usize;
    /// Collapses the undo steps recorded after `depth` into one.
    fn collapse_undo(&mut self, depth: usize);
}

/// Options of a commit.
#[derive(Clone, Debug, Default)]
pub struct CommitOpts {
    /// Create construction geometry.
    pub construction: bool,
    /// The lines created are centerlines.
    pub centerline: bool,
    /// End point of the previous segment of a line chain.
    pub chain: Option<EntityId>,
}

/// What a commit produced.
#[derive(Clone, Debug, Default)]
pub struct CommitResult {
    /// Entities returned by the creation command.
    pub entities: Vec<EntityId>,
    /// Start point of the last line (the chain's first point is the start
    /// of its first line).
    pub start_point: Option<EntityId>,
    /// End point of the last line or arc (for chaining).
    pub end_point: Option<EntityId>,
    /// The command failed.
    pub error: Option<String>,
    /// The tool needs a command that is not registered: `(command, mode)`
    /// with an empty mode when the command has none.
    pub unwired: Option<(&'static str, &'static str)>,
    /// The raw result of a [`Spec::Command`] (the fillet's radius
    /// dimension, for one).
    pub result: Option<Value>,
    /// What became of typed values that did not make a driving dimension:
    /// one that would over-constrain the sketch is a driven dimension, one
    /// the command refused is named with the reason.
    pub notes: Vec<String>,
}

fn v2(p: Vec2) -> Value {
    json!([p.x, p.y])
}

/// A length for a message: millimetres, trailing zeros trimmed.
fn format_len(v: f64) -> String {
    format!(
        "{} mm",
        crate::sketch_tools::format_value(crate::sketch_tools::FieldUnit::Length, v)
    )
}

fn ids(list: &[EntityId]) -> Vec<u32> {
    list.iter().map(|e| e.0).collect()
}

/// Runs a creation command and returns its whole result.
fn run_create(
    host: &mut dyn SketchHost,
    cmd: &str,
    mut args: Value,
    construction: bool,
) -> Result<Value, String> {
    if construction {
        args["construction"] = json!(true);
    }
    host.run(cmd, args).map_err(|e| e.to_string())
}

/// The `entities` of a command result.
pub fn result_entities(r: &Value) -> Vec<EntityId> {
    r["entities"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .map(|n| EntityId(n as u32))
                .collect()
        })
        .unwrap_or_default()
}

/// A named key point (`center`, `end`, ...) of a creation result.
fn named_point(r: &Value, name: &str) -> Option<EntityId> {
    r["points"][name].as_u64().map(|n| EntityId(n as u32))
}

/// The construction curves of a creation result (construction circles,
/// diagonals, axis lines), in the order the command made them.
fn construction_of(r: &Value) -> Vec<EntityId> {
    r["construction"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_u64)
                .map(|n| EntityId(n as u32))
                .collect()
        })
        .unwrap_or_default()
}

fn create(
    host: &mut dyn SketchHost,
    cmd: &str,
    args: Value,
    construction: bool,
) -> Result<Vec<EntityId>, String> {
    Ok(result_entities(&run_create(host, cmd, args, construction)?))
}

/// The line or arc that ends at `point`, and the unit direction it leaves
/// along beyond that end (the first such curve in creation order): where a
/// tangent arc starts.
pub fn tangent_start(sk: &Sketch, point: EntityId) -> Option<(EntityId, Vec2)> {
    for (id, e) in &sk.entities {
        match e {
            Entity::Line { start, end } if *start == point || *end == point => {
                let (a, b) = (sk.point(*start).ok()?, sk.point(*end).ok()?);
                let t = if *end == point { b - a } else { a - b };
                return Some((*id, t.try_normalize()?));
            }
            Entity::Arc { center, start, end } if *start == point || *end == point => {
                let c = sk.point(*center).ok()?;
                if *end == point {
                    let v = sk.point(*end).ok()? - c;
                    return Some((*id, left(v).try_normalize()?));
                }
                let v = sk.point(*start).ok()? - c;
                return Some((*id, (-left(v)).try_normalize()?));
            }
            _ => {}
        }
    }
    None
}

fn constrain(host: &mut dyn SketchHost, kind: &str, entities: &[EntityId], value: Option<Value>) {
    let mut args = json!({"kind": kind, "entities": ids(entities)});
    if let Some(v) = value {
        args["value"] = v;
    }
    let _ = host.run("sketch.constrain", args);
}

fn endpoints(host: &dyn SketchHost, e: EntityId) -> Option<(EntityId, EntityId)> {
    host.sketch()?.endpoints(e)
}

fn center_of(host: &dyn SketchHost, e: EntityId) -> Option<EntityId> {
    host.sketch()?.center_of(e)
}

fn point_pos(host: &dyn SketchHost, p: EntityId) -> Option<Vec2> {
    host.sketch()?.point(p).ok()
}

/// The point among `candidates` nearest to `pos`.
fn nearest(host: &dyn SketchHost, candidates: &[EntityId], pos: Vec2) -> Option<EntityId> {
    candidates
        .iter()
        .filter_map(|c| point_pos(host, *c).map(|p| (p.distance_squared(pos), *c)))
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(_, c)| c)
}

/// A construction line from the origin along +X whose end points are fixed:
/// the reference for angle dimensions of lines.
pub fn find_x_axis(sk: &Sketch) -> Option<EntityId> {
    let tol = Tolerance::default();
    let fixed = |p: EntityId| {
        sk.constraints
            .values()
            .any(|c| matches!(c.kind, ConstraintKind::Fix(f) if f == p))
    };
    sk.entities.iter().find_map(|(id, e)| {
        let Entity::Line { start, end } = e else {
            return None;
        };
        if !sk.is_construction(*id) {
            return None;
        }
        let (a, b) = (sk.point(*start).ok()?, sk.point(*end).ok()?);
        (tol.zero(a.length()) && tol.zero(b.y) && b.x > tol.linear && fixed(*start) && fixed(*end))
            .then_some(*id)
    })
}

/// The sketch's origin point: the projected origin every document sketch
/// carries (pinned by the solver), or else a fixed point at the origin.
pub fn find_origin_point(sk: &Sketch) -> Option<EntityId> {
    if sk.entities.contains_key(&Sketch::ORIGIN) {
        return Some(Sketch::ORIGIN);
    }
    let tol = Tolerance::default();
    sk.points().find_map(|(id, p)| {
        let fixed = sk
            .constraints
            .values()
            .any(|c| matches!(c.kind, ConstraintKind::Fix(f) if f == id));
        (tol.zero(p.length()) && fixed).then_some(id)
    })
}

fn ensure_x_axis(host: &mut dyn SketchHost) -> Option<EntityId> {
    if let Some(id) = host.sketch().and_then(find_x_axis) {
        return Some(id);
    }
    let line = create(
        host,
        "sketch.line",
        json!({"start": [0.0, 0.0], "end": [10.0, 0.0]}),
        true,
    )
    .ok()?
    .first()
    .copied()?;
    let (s, e) = endpoints(host, line)?;
    constrain(host, "fix", &[s], None);
    constrain(host, "fix", &[e], None);
    Some(line)
}

fn ensure_origin_point(host: &mut dyn SketchHost) -> Option<EntityId> {
    if let Some(id) = host.sketch().and_then(find_origin_point) {
        return Some(id);
    }
    let p = create(host, "sketch.point", json!({"at": [0.0, 0.0]}), false)
        .ok()?
        .first()
        .copied()?;
    constrain(host, "fix", &[p], None);
    Some(p)
}

fn align_point(host: &mut dyn SketchHost, r: AlignRef) -> Option<EntityId> {
    match r {
        AlignRef::Point(p) => Some(p),
        AlignRef::Origin => ensure_origin_point(host),
    }
}

/// The points joined to `p` by coincident constraints, transitively
/// (`p` included, in the order they were found). Suppressed constraints do
/// not join anything.
pub fn coincident_cluster(sk: &Sketch, p: EntityId) -> Vec<EntityId> {
    let mut cluster = vec![p];
    let mut grown = true;
    while grown {
        grown = false;
        for c in sk.constraints.values().filter(|c| !c.suppressed) {
            let ConstraintKind::Coincident(a, b) = c.kind else {
                continue;
            };
            let (has_a, has_b) = (cluster.contains(&a), cluster.contains(&b));
            if has_a != has_b {
                cluster.push(if has_a { b } else { a });
                grown = true;
            }
        }
    }
    cluster
}

/// Does a constraint exist that makes `kind` redundant? Points joined by
/// coincident constraints count as one point; a point is trivially on the
/// curve it ends.
fn already_constrained(sk: &Sketch, kind: &ConstraintKind) -> bool {
    let live = |k: &ConstraintKind| {
        sk.constraints
            .values()
            .any(|c| !c.suppressed && &c.kind == k)
    };
    match kind {
        ConstraintKind::Coincident(a, b) => a == b || coincident_cluster(sk, *a).contains(b),
        ConstraintKind::PointOnCurve(p, curve) => {
            let ends = sk.endpoints(*curve);
            coincident_cluster(sk, *p).iter().any(|q| {
                ends.is_some_and(|(s, e)| *q == s || *q == e)
                    || live(&ConstraintKind::PointOnCurve(*q, *curve))
            })
        }
        ConstraintKind::Midpoint(p, line) => coincident_cluster(sk, *p)
            .iter()
            .any(|q| live(&ConstraintKind::Midpoint(*q, *line))),
        ConstraintKind::HorizontalPoints(a, b) => {
            live(kind) || live(&ConstraintKind::HorizontalPoints(*b, *a))
        }
        ConstraintKind::VerticalPoints(a, b) => {
            live(kind) || live(&ConstraintKind::VerticalPoints(*b, *a))
        }
        other => live(other),
    }
}

/// Adds a snap-implied constraint unless the sketch already has it.
fn constrain_once(host: &mut dyn SketchHost, kind: &str, entities: &[EntityId]) {
    let wanted = match (kind, entities) {
        ("coincident", [a, b]) => Some(ConstraintKind::Coincident(*a, *b)),
        ("midpoint", [p, l]) => Some(ConstraintKind::Midpoint(*p, *l)),
        ("point_on_curve", [p, c]) => Some(ConstraintKind::PointOnCurve(*p, *c)),
        ("horizontal", [a, b]) => Some(ConstraintKind::HorizontalPoints(*a, *b)),
        ("vertical", [a, b]) => Some(ConstraintKind::VerticalPoints(*a, *b)),
        _ => None,
    };
    if let Some(k) = wanted
        && host.sketch().is_some_and(|sk| already_constrained(sk, &k))
    {
        return;
    }
    constrain(host, kind, entities, None);
}

/// Adds the constraints a new point implies by the way it was snapped (none
/// that the sketch already has: dragging a point onto what it is already
/// joined to must not pile up duplicates).
fn bind(host: &mut dyn SketchHost, point: EntityId, snap: Option<&Snap>) {
    let Some(snap) = snap else { return };
    let implied = host.sketch().map(|sk| snap.implied(sk)).unwrap_or_default();
    for imp in implied {
        match imp {
            Implied::Coincident(p) => {
                if p != point {
                    constrain_once(host, "coincident", &[point, p]);
                }
            }
            Implied::CoincidentOrigin => {
                if let Some(o) = ensure_origin_point(host)
                    && o != point
                {
                    constrain_once(host, "coincident", &[point, o]);
                }
            }
            Implied::Midpoint(line) => constrain_once(host, "midpoint", &[point, line]),
            Implied::PointOnCurve(c) => constrain_once(host, "point_on_curve", &[point, c]),
            Implied::Horizontal(r) => {
                if let Some(o) = align_point(host, r)
                    && o != point
                {
                    constrain_once(host, "horizontal", &[point, o]);
                }
            }
            Implied::Vertical(r) => {
                if let Some(o) = align_point(host, r)
                    && o != point
                {
                    constrain_once(host, "vertical", &[point, o]);
                }
            }
        }
    }
}

/// Adds the constraints a snap implies to an existing point (a dragged
/// point dropped on another point, curve or intersection).
pub fn bind_point(host: &mut dyn SketchHost, point: EntityId, snap: &Snap) {
    bind(host, point, Some(snap));
}

/// A click that landed on an existing point while placing a point of
/// `curve`'s boundary: that point lies on the curve.
fn bind_on_curve(host: &mut dyn SketchHost, curve: EntityId, snap: Option<&Snap>) {
    let Some(snap) = snap else { return };
    if !snap.on_point() {
        return;
    }
    let p = match snap.kind {
        Some(SnapKind::Origin) => ensure_origin_point(host),
        _ => snap.point,
    };
    if let Some(p) = p {
        constrain(host, "point_on_curve", &[p, curve], None);
    }
}

/// Makes a typed (locked) value a dimension. A value that would
/// over-constrain the sketch becomes a driven dimension, and a value the
/// command refuses is reported: neither is dropped silently.
fn dimension(
    host: &mut dyn SketchHost,
    out: &mut CommitResult,
    kind: &str,
    entities: &[EntityId],
    lock: &Lock,
) {
    dimension_with(host, out, kind, entities, lock.constraint_value(), lock);
}

/// [`dimension`] with the value given (an expression made of the lock).
fn dimension_with(
    host: &mut dyn SketchHost,
    out: &mut CommitResult,
    kind: &str,
    entities: &[EntityId],
    value: Value,
    lock: &Lock,
) {
    let args = json!({"kind": kind, "entities": ids(entities), "value": value, "driven": "auto"});
    let what = format!("{} {}", lock.field.label(), lock.text);
    match host.run("sketch.constrain", args) {
        Ok(r) if r["over_constrained"] == true => out.notes.push(format!(
            "{what} would over-constrain the sketch: it is a driven dimension"
        )),
        Ok(_) => {}
        Err(e) => out.notes.push(format!("{what} was not applied: {e}")),
    }
}

fn angle_dimension(host: &mut dyn SketchHost, out: &mut CommitResult, line: EntityId, lock: &Lock) {
    if let Some(axis) = ensure_x_axis(host) {
        dimension(host, out, "angle", &[axis, line], lock);
    }
}

fn lock_of(locks: &[Lock], f: FieldId) -> Option<&Lock> {
    locks.iter().find(|l| l.field == f)
}

/// Is the direction within the angular resolution of the X axis
/// (horizontal) or of the Y axis (vertical)?
fn near_axis(d: Vec2) -> (bool, bool) {
    let limit = Tolerance::default().angular * d.length();
    (d.y.abs() <= limit, d.x.abs() <= limit)
}

/// Creates the entity of a finished tool. `snaps[i]` is the snap of click
/// `i` (free snaps for clicks that do not coincide with a vertex of the
/// entity). The whole commit is one undo step.
pub fn commit(
    host: &mut dyn SketchHost,
    spec: &Spec,
    snaps: &[Snap],
    locks: &[Lock],
    opts: &CommitOpts,
) -> CommitResult {
    let depth = host.undo_depth();
    let mut out = CommitResult::default();
    match commit_inner(host, spec, snaps, locks, opts, &mut out) {
        Ok(()) => {
            // The Centerline linetype: the lines made become centerlines, in
            // the same undo step.
            if opts.centerline
                && let Some(sk) = host.sketch()
            {
                let lines: Vec<u32> = out
                    .entities
                    .iter()
                    .filter(|e| {
                        matches!(sk.entities.get(*e), Some(cad_sketch::Entity::Line { .. }))
                    })
                    .map(|e| e.0)
                    .collect();
                if !lines.is_empty() {
                    let _ = host.run("sketch.centerline", json!({"entities": lines}));
                }
            }
        }
        Err(e) => out.error = Some(e),
    }
    host.collapse_undo(depth);
    out
}

fn commit_inner(
    host: &mut dyn SketchHost,
    spec: &Spec,
    snaps: &[Snap],
    locks: &[Lock],
    opts: &CommitOpts,
    out: &mut CommitResult,
) -> Result<(), String> {
    let snap = |i: usize| snaps.get(i);
    let cons = opts.construction;
    let first = |v: &[EntityId], what: &str| -> Result<EntityId, String> {
        v.first()
            .copied()
            .ok_or_else(|| format!("{what} was not created"))
    };
    match spec {
        Spec::Point { at } => {
            let e = create(host, "sketch.point", json!({"at": v2(*at)}), cons)?;
            let p = first(&e, "point")?;
            bind(host, p, snap(0));
            out.entities = e;
        }
        Spec::Line { a, b } => {
            let e = create(
                host,
                "sketch.line",
                json!({"start": v2(*a), "end": v2(*b)}),
                cons,
            )?;
            let line = first(&e, "line")?;
            let (s, t) = endpoints(host, line).ok_or("line has no end points")?;
            match opts.chain {
                Some(prev) if prev != s => constrain(host, "coincident", &[s, prev], None),
                Some(_) => {}
                None => bind(host, s, snap(0)),
            }
            bind(host, t, snap(1));
            if lock_of(locks, FieldId::Angle).is_none() {
                let (h, v) = near_axis(*b - *a);
                if h {
                    constrain(host, "horizontal", &[line], None);
                } else if v {
                    constrain(host, "vertical", &[line], None);
                }
                // The end placed on the inference line of the curve the
                // segment continues (`Axis::Perpendicular`, `Axis::Tangent`):
                // the relation the preview showed.
                match snap(1).and_then(|s| s.hv) {
                    Some(Axis::Perpendicular(prev)) => {
                        constrain(host, "perpendicular", &[prev, line], None)
                    }
                    Some(Axis::Tangent(prev)) => constrain(host, "tangent", &[prev, line], None),
                    _ => {}
                }
            }
            if let Some(l) = lock_of(locks, FieldId::Length) {
                dimension(host, out, "length", &[line], l);
            }
            if let Some(l) = lock_of(locks, FieldId::Angle) {
                angle_dimension(host, out, line, l);
            }
            out.start_point = Some(s);
            out.end_point = Some(t);
            out.entities = e;
        }
        Spec::MidpointLine { mid, end } => {
            let r = run_create(
                host,
                "sketch.line",
                json!({"mode": "midpoint", "midpoint": v2(*mid), "end": v2(*end)}),
                cons,
            )?;
            let e = result_entities(&r);
            let line = first(&e, "line")?;
            // The click on the middle binds the point there, the click on the
            // end the end point; the mirrored end is a free end.
            if let Some(p) = named_point(&r, "midpoint") {
                bind(host, p, snap(0));
            }
            if let Some(p) = named_point(&r, "end") {
                bind(host, p, snap(1));
            }
            if lock_of(locks, FieldId::Angle).is_none() {
                let (h, v) = near_axis(*end - *mid);
                if h {
                    constrain(host, "horizontal", &[line], None);
                } else if v {
                    constrain(host, "vertical", &[line], None);
                }
            }
            if let Some(l) = lock_of(locks, FieldId::Length) {
                dimension(host, out, "length", &[line], l);
            }
            if let Some(l) = lock_of(locks, FieldId::Angle) {
                angle_dimension(host, out, line, l);
            }
            out.entities = e;
        }
        Spec::Rect { a, b } => {
            let e = create(
                host,
                "sketch.rectangle",
                json!({"corner1": v2(*a), "corner2": v2(*b)}),
                cons,
            )?;
            if e.len() < 4 {
                return Err("rectangle was not created".into());
            }
            let p0 = endpoints(host, e[0]).map(|x| x.0);
            let p2 = endpoints(host, e[1]).map(|x| x.1);
            if let Some(p) = p0 {
                bind(host, p, snap(0));
            }
            if let Some(p) = p2 {
                bind(host, p, snap(1));
            }
            if let Some(l) = lock_of(locks, FieldId::Width) {
                dimension(host, out, "length", &[e[0]], l);
            }
            if let Some(l) = lock_of(locks, FieldId::Height) {
                dimension(host, out, "length", &[e[1]], l);
            }
            out.entities = e;
        }
        Spec::CenterRect { center, corner } => {
            // Centre rectangle: H/V sides and two construction
            // diagonals with the centre point as their midpoint, which keeps
            // the rectangle centred when it is resized. The first side runs
            // from the clicked corner along X, the second along Y.
            let r = run_create(
                host,
                "sketch.rectangle",
                json!({"mode": "center", "center": v2(*center), "corner1": v2(*corner)}),
                cons,
            )?;
            let e = result_entities(&r);
            if e.len() < 4 {
                return Err("rectangle was not created".into());
            }
            if let Some(c) = named_point(&r, "center") {
                bind(host, c, snap(0));
            }
            if let Some((p0, _)) = endpoints(host, e[0]) {
                bind(host, p0, snap(1));
            }
            if let Some(l) = lock_of(locks, FieldId::Width) {
                dimension(host, out, "length", &[e[0]], l);
            }
            if let Some(l) = lock_of(locks, FieldId::Height) {
                dimension(host, out, "length", &[e[1]], l);
            }
            out.entities = e;
        }
        Spec::Quad { p } => {
            // 3-point rectangle: opposite sides parallel and one
            // corner perpendicular instead of horizontal and vertical.
            let e = create(
                host,
                "sketch.rectangle",
                json!({
                    "mode": "three_point", "corner1": v2(p[0]), "corner2": v2(p[1]),
                    "corner3": v2(p[2])
                }),
                cons,
            )?;
            if e.len() < 4 {
                return Err("rectangle was not created".into());
            }
            let p0 = endpoints(host, e[0]).map(|x| x.0);
            let p1 = endpoints(host, e[0]).map(|x| x.1);
            let p2 = endpoints(host, e[1]).map(|x| x.1);
            for (pt, i) in [(p0, 0), (p1, 1), (p2, 2)] {
                if let Some(pt) = pt {
                    bind(host, pt, snap(i));
                }
            }
            if let Some(l) = lock_of(locks, FieldId::Width) {
                dimension(host, out, "length", &[e[0]], l);
            }
            if let Some(l) = lock_of(locks, FieldId::Angle) {
                angle_dimension(host, out, e[0], l);
            }
            if let Some(l) = lock_of(locks, FieldId::Height) {
                dimension(host, out, "length", &[e[1]], l);
            }
            out.entities = e;
        }
        Spec::Circle { center, radius } => {
            let e = create(
                host,
                "sketch.circle",
                json!({"center": v2(*center), "radius": radius}),
                cons,
            )?;
            let c = first(&e, "circle")?;
            if let Some(cp) = center_of(host, c) {
                bind(host, cp, snap(0));
            }
            bind_on_curve(host, c, snap(1));
            if let Some(l) = lock_of(locks, FieldId::Diameter) {
                dimension(host, out, "diameter", &[c], l);
            }
            out.entities = e;
        }
        Spec::CircleThrough {
            through,
            center,
            radius,
        } => {
            // A diameter typed for a circle through three points cannot be
            // shorter than the chord between the first two.
            if let (Some(l), [a, b, _]) = (lock_of(locks, FieldId::Diameter), through.as_slice())
                && below(l.value.abs(), a.distance(*b))
            {
                return Err(format!(
                    "The diameter {} is shorter than the distance between the first two points ({})",
                    format_len(l.value.abs()),
                    format_len(a.distance(*b))
                ));
            }
            let e = create(
                host,
                "sketch.circle",
                json!({"center": v2(*center), "radius": radius}),
                cons,
            )?;
            let c = first(&e, "circle")?;
            for i in 0..through.len() {
                bind_on_curve(host, c, snap(i));
            }
            if let Some(l) = lock_of(locks, FieldId::Diameter) {
                dimension(host, out, "diameter", &[c], l);
            }
            out.entities = e;
        }
        Spec::Arc3 { start, mid, end } => {
            // The arc spans the chord between its ends: no circle of a
            // smaller radius passes through both.
            if let Some(l) = lock_of(locks, FieldId::Radius)
                && below(l.value.abs(), start.distance(*end) * 0.5)
            {
                return Err(format!(
                    "The radius {} is smaller than half the chord ({})",
                    format_len(l.value.abs()),
                    format_len(start.distance(*end) * 0.5)
                ));
            }
            let e = create(
                host,
                "sketch.arc",
                json!({"start": v2(*start), "end": v2(*end), "mid": v2(*mid)}),
                cons,
            )?;
            let arc = first(&e, "arc")?;
            if let Some((s, t)) = endpoints(host, arc) {
                // The command may orient the arc the other way round.
                if let Some(p) = nearest(host, &[s, t], *start) {
                    bind(host, p, snap(0));
                }
                if let Some(p) = nearest(host, &[s, t], *end) {
                    bind(host, p, snap(1));
                }
            }
            bind_on_curve(host, arc, snap(2));
            // The third pick on the tangent inference of a curve an end
            // continues (ARC-04): the relation the glyph showed.
            if let Some(Axis::Tangent(curve)) = snap(2).and_then(|s| s.hv) {
                constrain(host, "tangent", &[curve, arc], None);
            }
            if let Some(l) = lock_of(locks, FieldId::Radius) {
                dimension(host, out, "radius", &[arc], l);
            }
            out.entities = e;
        }
        Spec::ArcCenter {
            center,
            start,
            end,
            ccw,
        } => {
            let (s, t) = if *ccw { (*start, *end) } else { (*end, *start) };
            let e = create(
                host,
                "sketch.arc",
                json!({"center": v2(*center), "start": v2(s), "end": v2(t)}),
                cons,
            )?;
            let arc = first(&e, "arc")?;
            if let Some(cp) = center_of(host, arc) {
                bind(host, cp, snap(0));
            }
            if let Some((ps, pe)) = endpoints(host, arc) {
                if let Some(p) = nearest(host, &[ps, pe], *start) {
                    bind(host, p, snap(1));
                }
                if let Some(p) = nearest(host, &[ps, pe], *end) {
                    bind(host, p, snap(2));
                }
            }
            if let Some(l) = lock_of(locks, FieldId::Radius) {
                dimension(host, out, "radius", &[arc], l);
            }
            out.entities = e;
        }
        Spec::Polygon {
            center,
            radius,
            sides,
            rotation_deg,
            kind,
        } => {
            // The command's modes keep the polygon regular: the vertices lie
            // on a construction circle and the sides are equal (a
            // circumscribed polygon also has its incircle).
            let half = std::f64::consts::PI / f64::from(*sides);
            let args = match kind {
                PolygonKind::Inscribed => json!({
                    "mode": "inscribed", "center": v2(*center), "radius": radius,
                    "sides": sides, "rotation": rotation_deg
                }),
                PolygonKind::Circumscribed => json!({
                    "mode": "circumscribed", "center": v2(*center),
                    "radius": radius * half.cos(), "sides": sides,
                    "rotation": rotation_deg + half.to_degrees()
                }),
                PolygonKind::Edge { a, b, right } => json!({
                    "mode": "edge", "point1": v2(*a), "point2": v2(*b), "sides": sides,
                    "right": right
                }),
            };
            let r = run_create(host, "sketch.polygon", args, cons)?;
            let e = result_entities(&r);
            let l0 = first(&e, "polygon")?;
            match kind {
                PolygonKind::Edge { .. } => {
                    // The first two clicks are the ends of the first side.
                    if let Some((v0, v1)) = endpoints(host, l0) {
                        bind(host, v0, snap(0));
                        bind(host, v1, snap(1));
                    }
                    if let Some(l) = lock_of(locks, FieldId::Length) {
                        dimension(host, out, "length", &[l0], l);
                    }
                    if let Some(l) = lock_of(locks, FieldId::Angle) {
                        angle_dimension(host, out, l0, l);
                    }
                }
                PolygonKind::Inscribed | PolygonKind::Circumscribed => {
                    if let Some(c) = named_point(&r, "center") {
                        bind(host, c, snap(0));
                    }
                    let inscribed = *kind == PolygonKind::Inscribed;
                    // The click of an inscribed polygon is its first vertex.
                    if inscribed && let Some((v0, _)) = endpoints(host, l0) {
                        bind(host, v0, snap(1));
                    }
                    // A typed radius sizes the circle it was typed for: the
                    // circumcircle of an inscribed polygon, the incircle of a
                    // circumscribed one.
                    let circles = construction_of(&r);
                    let circle = if inscribed {
                        circles.first()
                    } else {
                        circles.get(1)
                    };
                    if let (Some(l), Some(c)) = (lock_of(locks, FieldId::Radius), circle) {
                        dimension(host, out, "radius", &[*c], l);
                    }
                }
            }
            out.entities = e;
        }
        Spec::Slot { a, b, width, kind } => {
            commit_slot(host, *a, *b, *width, *kind, snaps, locks, cons, out)?;
        }
        Spec::Spline {
            points,
            control,
            closed,
        } => {
            let pts: Vec<Value> = points.iter().map(|q| v2(*q)).collect();
            let args = match control {
                Some(degree) => {
                    json!({"mode": "control_point", "degree": degree, "points": pts, "closed": closed})
                }
                None => json!({"points": pts, "closed": closed}),
            };
            let e = create(host, "sketch.spline", args, cons)?;
            let sp = first(&e, "spline")?;
            let ctrl: Vec<EntityId> = host
                .sketch()
                .and_then(|sk| match sk.entities.get(&sp) {
                    Some(Entity::Spline { points, .. }) => Some(points.clone()),
                    _ => None,
                })
                .unwrap_or_default();
            for (i, p) in ctrl.iter().enumerate() {
                bind(host, *p, snap(i));
            }
            out.entities = e;
        }
        Spec::TangentArc { end, .. } => {
            // The first click was on the end point of the curve the arc
            // continues; the command ties the arc to it (coincident and
            // tangent).
            let no_start = "a tangent arc starts on the end of a line or arc";
            let from = snap(0)
                .filter(|s| s.on_point())
                .and_then(|s| s.point)
                .ok_or(no_start)?;
            let (curve, _) = host
                .sketch()
                .and_then(|sk| tangent_start(sk, from))
                .ok_or(no_start)?;
            let r = run_create(
                host,
                "sketch.arc",
                json!({"mode": "tangent", "curve": curve.0, "point": from.0, "end": v2(*end)}),
                cons,
            )?;
            let e = result_entities(&r);
            let arc = first(&e, "arc")?;
            if let Some(p) = named_point(&r, "end") {
                bind(host, p, snap(1));
                // A line chain goes on from the free end of the arc.
                out.end_point = Some(p);
            }
            if let Some(l) = lock_of(locks, FieldId::Radius) {
                dimension(host, out, "radius", &[arc], l);
            }
            out.entities = e;
        }
        Spec::ArcSlot {
            points,
            width,
            center_point,
            ccw,
        } => {
            let [p0, p1, p2] = points.as_slice() else {
                return Err("a curved slot needs three points".into());
            };
            let args = if *center_point {
                // The command's centre arc runs counter-clockwise.
                let (s, e) = if *ccw { (*p1, *p2) } else { (*p2, *p1) };
                json!({
                    "mode": "center_point_arc", "center": v2(*p0), "start": v2(s),
                    "end": v2(e), "width": width
                })
            } else {
                // The clicks are start, end, then a point on the arc.
                json!({
                    "mode": "three_point_arc", "start": v2(*p0), "mid": v2(*p2),
                    "end": v2(*p1), "width": width
                })
            };
            let r = run_create(host, "sketch.slot", args, cons)?;
            let e = result_entities(&r);
            if *center_point {
                if let Some(c) = named_point(&r, "center") {
                    bind(host, c, snap(0));
                }
                // Clicks 1 and 2 are the cap centres; a clockwise sweep
                // swaps them for the counter-clockwise command.
                let (start_click, end_click) = if *ccw { (1, 2) } else { (2, 1) };
                if let Some(c) = named_point(&r, "start_center") {
                    bind(host, c, snap(start_click));
                }
                if let Some(c) = named_point(&r, "end_center") {
                    bind(host, c, snap(end_click));
                }
            } else {
                if let Some(c) = named_point(&r, "start_center") {
                    bind(host, c, snap(0));
                }
                if let Some(c) = named_point(&r, "end_center") {
                    bind(host, c, snap(1));
                }
            }
            // The caps are the second and fourth curve; the width is their
            // diameter.
            if let (Some(l), Some(cap)) = (lock_of(locks, FieldId::Width), e.get(1)) {
                dimension(host, out, "diameter", &[*cap], l);
            }
            out.entities = e;
        }
        Spec::Conic {
            start,
            end,
            apex,
            rho,
        } => {
            let args = json!({"start": v2(*start), "end": v2(*end), "apex": v2(*apex), "rho": rho});
            let r = run_create(host, "sketch.conic", args, cons)?;
            let e = result_entities(&r);
            first(&e, "conic")?;
            for (name, click) in [("start", 0), ("end", 1), ("apex", 2)] {
                if let Some(p) = named_point(&r, name) {
                    bind(host, p, snap(click));
                }
            }
            out.entities = e;
        }
        Spec::Ellipse {
            center,
            major,
            through,
            minor,
        } => {
            // With construction lines along both axes.
            let mut args = json!({"center": v2(*center), "major": v2(*major), "axis_lines": true});
            match minor {
                Some(m) => args["minor"] = json!(m),
                None => args["through"] = v2(*through),
            }
            let r = run_create(host, "sketch.ellipse", args, cons)?;
            let e = result_entities(&r);
            let ellipse = first(&e, "ellipse")?;
            let major_line = construction_of(&r).first().copied();
            let centre_pt = named_point(&r, "center");
            let major_pt = named_point(&r, "major");
            if let Some(p) = centre_pt {
                bind(host, p, snap(0));
            }
            if let Some(p) = major_pt {
                bind(host, p, snap(1));
            }
            if minor.is_none() {
                bind_on_curve(host, ellipse, snap(2));
            }
            if let Some(l) = lock_of(locks, FieldId::Minor) {
                dimension(host, out, "radius", &[ellipse], l);
            }
            if let (Some(l), Some(c), Some(m)) =
                (lock_of(locks, FieldId::Major), centre_pt, major_pt)
            {
                dimension(host, out, "distance", &[c, m], l);
            }
            // A typed angle is the angle of the major axis line.
            if let (Some(l), Some(axis_line)) = (lock_of(locks, FieldId::Angle), major_line) {
                angle_dimension(host, out, axis_line, l);
            }
            // An exactly horizontal or vertical major axis stays so, as a
            // line drawn that way does.
            let axis = *major - *center;
            if lock_of(locks, FieldId::Angle).is_none() {
                let (h, v) = near_axis(axis);
                if h {
                    constrain(host, "horizontal", &[ellipse], None);
                } else if v {
                    constrain(host, "vertical", &[ellipse], None);
                }
            }
            out.entities = e;
        }
        Spec::TangentCircle {
            lines,
            radius,
            hints,
        } => {
            let mode = if lines.len() == 3 {
                "three_tangent"
            } else {
                "two_tangent"
            };
            let mut args = json!({
                "mode": mode,
                "lines": ids(lines),
                "hints": hints.iter().map(|h| v2(*h)).collect::<Vec<_>>(),
            });
            if let Some(r) = radius {
                args["radius"] = json!(r);
            }
            let e = create(host, "sketch.circle", args, cons)?;
            let circle = first(&e, "circle")?;
            if let Some(l) = lock_of(locks, FieldId::Radius) {
                dimension(host, out, "radius", &[circle], l);
            }
            out.entities = e;
        }
        Spec::Command { command, args } => {
            if cad_api::find_command(command).is_none() {
                out.unwired = Some((command, ""));
                return Ok(());
            }
            let r = host.run(command, args.clone()).map_err(|e| e.to_string())?;
            out.entities = result_entities(&r);
            out.result = Some(r);
        }
    }
    Ok(())
}

/// Straight slot from two lines and two arcs. (`sketch.slot` builds the end
/// caps the wrong way round, so the app composes the slot itself.)
#[allow(clippy::too_many_arguments)]
fn commit_slot(
    host: &mut dyn SketchHost,
    a: Vec2,
    b: Vec2,
    width: f64,
    kind: SlotKind,
    snaps: &[Snap],
    locks: &[Lock],
    cons: bool,
    out: &mut CommitResult,
) -> Result<(), String> {
    let dir = (b - a).try_normalize().ok_or("slot has no length")?;
    let n = left(dir) * (width * 0.5);
    let first = |v: Vec<EntityId>, what: &str| -> Result<EntityId, String> {
        v.first()
            .copied()
            .ok_or_else(|| format!("{what} was not created"))
    };
    let top = first(
        create(
            host,
            "sketch.line",
            json!({"start": v2(a + n), "end": v2(b + n)}),
            cons,
        )?,
        "slot line",
    )?;
    let bottom = first(
        create(
            host,
            "sketch.line",
            json!({"start": v2(a - n), "end": v2(b - n)}),
            cons,
        )?,
        "slot line",
    )?;
    // End caps run counter-clockwise: about b from -n to +n via +dir, about
    // a from +n to -n via -dir.
    let cap_b = first(
        create(
            host,
            "sketch.arc",
            json!({"center": v2(b), "start": v2(b - n), "end": v2(b + n)}),
            cons,
        )?,
        "slot cap",
    )?;
    let cap_a = first(
        create(
            host,
            "sketch.arc",
            json!({"center": v2(a), "start": v2(a + n), "end": v2(a - n)}),
            cons,
        )?,
        "slot cap",
    )?;
    let (ts, te) = endpoints(host, top).ok_or("slot line has no end points")?;
    let (bs, be) = endpoints(host, bottom).ok_or("slot line has no end points")?;
    let (bcs, bce) = endpoints(host, cap_b).ok_or("slot cap has no end points")?;
    let (acs, ace) = endpoints(host, cap_a).ok_or("slot cap has no end points")?;
    constrain(host, "coincident", &[te, bce], None);
    constrain(host, "coincident", &[be, bcs], None);
    constrain(host, "coincident", &[ts, acs], None);
    constrain(host, "coincident", &[bs, ace], None);
    // The solver's tangent equation (distance of the centre to the line
    // against the radius) has a double root where the line ends on the arc,
    // so the degrees of freedom are over-reported; equal lengths keep the
    // slot a slot while it is dragged.
    constrain(host, "tangent", &[top, cap_b], None);
    constrain(host, "tangent", &[bottom, cap_b], None);
    constrain(host, "tangent", &[top, cap_a], None);
    constrain(host, "tangent", &[bottom, cap_a], None);
    constrain(host, "equal", &[cap_a, cap_b], None);
    constrain(host, "equal", &[top, bottom], None);
    let centre_a = center_of(host, cap_a);
    let centre_b = center_of(host, cap_b);
    // The clicks that are arc centres bind to them.
    match kind {
        SlotKind::CenterToCenter => {
            if let Some(c) = centre_a {
                bind(host, c, snaps.first());
            }
            if let Some(c) = centre_b {
                bind(host, c, snaps.get(1));
            }
        }
        SlotKind::CenterPoint => {
            if let Some(c) = centre_b {
                bind(host, c, snaps.get(1));
            }
            // The first click is the middle of the slot: the midpoint of a
            // construction centre line between the arc centres (as
            // `sketch.slot` mode `center_point` makes it), which takes the
            // click's snap. It adds no freedom.
            if let (Some(ca), Some(cb)) = (centre_a, centre_b) {
                let centre_line = first(
                    create(
                        host,
                        "sketch.line",
                        json!({"start": v2(a), "end": v2(b)}),
                        true,
                    )?,
                    "slot centre line",
                )?;
                if let Some((ls, le)) = endpoints(host, centre_line) {
                    constrain(host, "coincident", &[ls, ca], None);
                    constrain(host, "coincident", &[le, cb], None);
                }
                let middle = first(
                    create(
                        host,
                        "sketch.point",
                        json!({"at": v2((a + b) * 0.5)}),
                        false,
                    )?,
                    "slot centre",
                )?;
                constrain(host, "midpoint", &[middle, centre_line], None);
                bind(host, middle, snaps.first());
            }
        }
        SlotKind::Overall => {}
    }
    if let Some(l) = lock_of(locks, FieldId::Width) {
        dimension(host, out, "diameter", &[cap_a], l);
    }
    if let (Some(l), Some(ca), Some(cb)) = (lock_of(locks, FieldId::Length), centre_a, centre_b) {
        let value = match kind {
            SlotKind::CenterToCenter => l.constraint_value(),
            // The typed value is the end-to-end length of the whole slot.
            SlotKind::Overall => {
                let width_lock = lock_of(locks, FieldId::Width);
                let numeric = |l: &Lock| l.text.trim().parse::<f64>().is_ok();
                if numeric(l) && width_lock.is_none_or(numeric) {
                    let w = lock_value(locks, FieldId::Width).map_or(width, f64::abs);
                    json!((l.value.abs() - w).max(Tolerance::default().linear))
                } else {
                    let w = width_lock
                        .map(Lock::operand)
                        .unwrap_or_else(|| format!("{width}"));
                    json!(format!("{} - {}", l.operand(), w))
                }
            }
            // The typed value is the slot length measured from the middle
            // to one arc centre, doubled.
            SlotKind::CenterPoint => l.constraint_value(),
        };
        dimension_with(host, out, "distance", &[ca, cb], value, l);
    }
    if let Some(l) = lock_of(locks, FieldId::Angle) {
        angle_dimension(host, out, top, l);
    }
    out.entities = vec![top, cap_b, bottom, cap_a];
    Ok(())
}

#[cfg(test)]
mod tests;

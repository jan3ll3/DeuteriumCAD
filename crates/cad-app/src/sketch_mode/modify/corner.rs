//! Fillet, chamfer and the tangent circles: pick two (or three) curves,
//! then, for the fillet, the chamfer and the two-tangent circle, a value
//! stage with a live preview.
//!
//! A fillet or chamfer can also start from a corner: a vertex where exactly
//! two curves end stands for both of them.

use super::chamfer::chamfer_geometry;
use super::handles::{self, Knob, ValueHandle};
use super::{
    ChamferKind, Cx, Draft, Entity, EntityId, SMALLEST_PICK, Shape, Sketch, SketchTool, Spec, Vec2,
    clear_draft, command, curve_length, field, hovered_curve, id_list, is_line, is_line_or_arc,
    nice_below, poly, run_spec, set_draft, shapes_of, stage_input, tol, uv,
};
use crate::app::CadApp;
use crate::sketch_mode::open_dim_edit;
use crate::sketch_tools::{FieldId, Lock};
use cad_math::{ANGULAR_TOL, Tolerance};
use cad_sketch::ConstraintId;
use serde_json::{Value, json};

fn lock_of(locks: &[Lock], f: FieldId) -> Option<&Lock> {
    locks.iter().find(|l| l.field == f)
}

// ---------------------------------------------------------------------
// Fillet and chamfer
// ---------------------------------------------------------------------

/// What the cursor can pick for a fillet or a chamfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// A curve.
    Curve(EntityId),
    /// A vertex where exactly two suitable curves end.
    Corner(EntityId, [EntityId; 2]),
}

/// Can the tool use the curve?
fn suits(sk: &Sketch, tool: SketchTool, id: EntityId) -> bool {
    match tool {
        SketchTool::Fillet => is_line_or_arc(sk, id),
        _ => is_line(sk, id),
    }
}

fn corner_target(app: &CadApp, tool: SketchTool, first: bool) -> Option<Target> {
    let sk = app.sketch_ref()?;
    if first
        && let Some(p) = app.sketch.hover_point
        && let Ok(cs) = cad_sketch::modify::corner_curves(sk, p, &tol(app))
        && let [a, b] = cs.as_slice()
        && suits(sk, tool, *a)
        && suits(sk, tool, *b)
    {
        return Some(Target::Corner(p, [*a, *b]));
    }
    let c = hovered_curve(app)?;
    suits(sk, tool, c).then_some(Target::Curve(c))
}

/// The radius or distance a corner tool starts from when none was typed or
/// used before: a fifth of the shorter curve, as a round number.
fn default_size(sk: &Sketch, curves: &[EntityId]) -> f64 {
    let shortest = curves
        .iter()
        .map(|c| curve_length(sk, *c))
        .fold(f64::INFINITY, f64::min);
    nice_below(0.2 * shortest)
}

/// Preview of a fillet: the curves it creates or changes and where its arc
/// is.
#[derive(Clone, Debug)]
pub(super) struct FilletPreview {
    /// Polylines of the arc and of the curves that change.
    pub shapes: Vec<Shape>,
    /// Centre of the fillet arc.
    pub center: Vec2,
    /// A point in the middle of the arc.
    pub mid: Vec2,
    /// The radius that was used.
    pub radius: f64,
}

/// Runs the fillet on a copy of `sk`, the way `sketch.fillet` does.
pub(super) fn fillet_preview(
    sk: &Sketch,
    entities: &[EntityId],
    radius: f64,
    picks: &[Vec2],
    tol: &Tolerance,
) -> Result<FilletPreview, String> {
    let mut work = sk.clone();
    let (a, b) = match entities {
        [a, b] => (*a, *b),
        [corner] => match cad_sketch::modify::corner_curves(&work, *corner, tol) {
            Ok(cs) => match cs.as_slice() {
                [a, b] => (*a, *b),
                _ => return Err("a corner fillet needs exactly two curves".into()),
            },
            Err(e) => return Err(e.to_string()),
        },
        _ => return Err("a fillet needs two curves or a corner".into()),
    };
    let r = cad_sketch::modify::fillet(&mut work, a, b, radius, picks, tol)
        .map_err(|e| e.to_string())?;
    let mut ids = vec![r.arc];
    ids.extend(r.report.modified.iter().copied());
    // The middle of the arc: on the bisector of its ends (a fillet arc is
    // less than a half turn), else the middle of its polyline.
    let arc = poly(&work, r.arc);
    let mid = match (arc.first(), arc.last()) {
        (Some(a), Some(b)) => ((*a - r.center).normalize_or_zero()
            + (*b - r.center).normalize_or_zero())
        .try_normalize()
        .map(|u| r.center + u * radius),
        _ => None,
    }
    .or_else(|| arc.get(arc.len() / 2).copied())
    .unwrap_or(r.center);
    Ok(FilletPreview {
        shapes: shapes_of(&work, &ids),
        center: r.center,
        mid,
        radius,
    })
}

/// The radius handle of a fillet: an arrow at the middle of the arc along
/// the line from its centre, pointing the way the radius grows. How fast
/// the arc's middle moves with the radius is measured on a second preview,
/// so the arrow stays under the pointer whatever the curves.
fn fillet_handle(
    sk: &Sketch,
    entities: &[EntityId],
    p: &FilletPreview,
    picks: &[Vec2],
    tol: &Tolerance,
) -> Option<ValueHandle> {
    let axis = (p.mid - p.center).try_normalize()?;
    let dr = (p.radius * 1e-3).max(1e-6);
    let q = fillet_preview(sk, entities, p.radius + dr, picks, tol).ok()?;
    let slope = (q.mid - p.mid).dot(axis) / dr;
    if slope.abs() < 1e-3 {
        return None;
    }
    ValueHandle::arrow(Knob::Radius, p.mid, axis, 1.0 / slope, p.radius)
}

/// The handles of a chamfer: an arrow at each end of the cut, along its line
/// away from the corner (both set the distance of an equal-distance
/// chamfer), or for the distance-and-angle type a ball at the second end
/// that turns the cut about the first.
fn chamfer_handles(
    g: &super::chamfer::ChamferGeom,
    kind: ChamferKind,
    d1: f64,
    d2: f64,
    angle: f64,
) -> Vec<ValueHandle> {
    let mut v = Vec::new();
    let out1 = g.p1 - g.corner;
    v.extend(ValueHandle::arrow(
        Knob::ChamferDistance,
        g.p1,
        out1,
        1.0,
        d1,
    ));
    let out2 = g.p2 - g.corner;
    match kind {
        ChamferKind::EqualDistance => v.extend(ValueHandle::arrow(
            Knob::ChamferDistance,
            g.p2,
            out2,
            1.0,
            d1,
        )),
        ChamferKind::TwoDistances => v.extend(ValueHandle::arrow(
            Knob::ChamferDistance2,
            g.p2,
            out2,
            1.0,
            d2,
        )),
        ChamferKind::DistanceAngle => {
            // The angle is measured at the first end, from the way back to
            // the corner to the cut; turning the cut away from that way
            // opens it.
            let back = g.corner - g.p1;
            let cut = g.p2 - g.p1;
            let sign = if back.perp_dot(cut) >= 0.0 { 1.0 } else { -1.0 };
            if let Some(mut h) = ValueHandle::ball(
                Knob::ChamferAngle,
                g.p2,
                g.p1,
                sign * 180.0 / std::f64::consts::PI,
                angle,
            ) {
                let from = back.to_angle();
                // The angle is marked like an angle dimension, inside the
                // corner.
                let r = 0.4 * cut.length().min(back.length());
                h.arc = Some((g.p1, r, from, from + sign * angle.to_radians()));
                v.push(h);
            }
        }
    }
    v
}

/// The draft of a fillet or chamfer of `curves` picked at `picks`, and its
/// handles. With `values` the draft carries the command to run; without it
/// only the shape (the hover preview before the second pick).
fn corner_draft(
    app: &CadApp,
    tool: SketchTool,
    curves: &[EntityId],
    picks: &[Vec2],
    values: bool,
) -> (Draft, Vec<ValueHandle>) {
    let mut d = Draft::default();
    let mut hs = Vec::new();
    let Some(sk) = app.sketch_ref() else {
        return (d, hs);
    };
    let tolr = tol(app);
    let entities: Vec<EntityId> = match app.sketch.modify.corner {
        Some(p) => vec![p],
        None => curves.to_vec(),
    };
    let locks = app.sketch.boxes.locks();
    let opts = &app.sketch.modify.opts;
    let anchor = app
        .sketch
        .hover_uv
        .or_else(|| picks.last().copied())
        .unwrap_or(Vec2::ZERO);
    d.complete = true;
    d.end = anchor;
    match tool {
        SketchTool::Fillet => {
            let lock = lock_of(&locks, FieldId::Radius);
            let radius = lock
                .map(|l| l.value.abs())
                .or(opts.fillet_radius)
                .unwrap_or_else(|| default_size(sk, curves));
            match fillet_preview(sk, &entities, radius, picks, &tolr) {
                Ok(p) => {
                    if values {
                        hs.extend(fillet_handle(sk, &entities, &p, picks, &tolr));
                    }
                    d.solid = p.shapes;
                    d.fields = vec![field(
                        FieldId::Radius,
                        p.radius,
                        p.mid,
                        (p.mid - p.center).try_normalize().unwrap_or(Vec2::Y),
                    )];
                    if values {
                        let mut args = json!({
                            "entities": id_list(&entities),
                            "radius": lock.map_or(json!(radius), Lock::constraint_value),
                        });
                        if !picks.is_empty() {
                            args["picks"] = json!(picks.iter().map(|p| uv(*p)).collect::<Vec<_>>());
                        }
                        d.spec = Some(command("sketch.fillet", args));
                    }
                }
                Err(e) => {
                    d.note = Some(e);
                    d.fields = vec![field(FieldId::Radius, radius, anchor, Vec2::Y)];
                }
            }
        }
        _ => {
            let (a, b) = match (curves.first(), curves.get(1)) {
                (Some(a), Some(b)) => (*a, *b),
                _ => return (d, hs),
            };
            let kind = opts.chamfer;
            let d1 = lock_of(&locks, FieldId::Distance)
                .map(|l| l.value.abs())
                .or(opts.chamfer_distance)
                .unwrap_or_else(|| default_size(sk, curves));
            let d2 = lock_of(&locks, FieldId::Distance2)
                .map(|l| l.value.abs())
                .or(opts.chamfer_distance2)
                .unwrap_or(d1);
            let angle = lock_of(&locks, FieldId::Angle).map_or(opts.chamfer_angle, |l| l.value);
            match chamfer_geometry(sk, a, b, picks, kind, d1, d2, angle, &tolr) {
                Ok(g) => {
                    if values {
                        hs = chamfer_handles(&g, kind, d1, d2, angle);
                    }
                    d.solid = vec![Shape::Line(vec![g.p1, g.p2])];
                    d.aux = vec![Shape::Line(vec![g.p1, g.corner, g.p2])];
                    let centre = (g.p1 + g.p2 + g.corner) / 3.0;
                    let away = |p: Vec2| (p - centre).try_normalize().unwrap_or(Vec2::Y);
                    let m1 = (g.corner + g.p1) * 0.5;
                    let m2 = (g.corner + g.p2) * 0.5;
                    d.fields = vec![field(
                        FieldId::Distance,
                        g.corner.distance(g.p1),
                        m1,
                        away(m1),
                    )];
                    match kind {
                        ChamferKind::EqualDistance => {}
                        ChamferKind::TwoDistances => d.fields.push(field(
                            FieldId::Distance2,
                            g.corner.distance(g.p2),
                            m2,
                            away(m2),
                        )),
                        ChamferKind::DistanceAngle => {
                            d.fields
                                .push(field(FieldId::Angle, angle, g.p1, away(g.p1)))
                        }
                    }
                    if values {
                        d.spec = Some(command(
                            "sketch.chamfer",
                            chamfer_args(
                                &entities,
                                picks,
                                kind,
                                lock_of(&locks, FieldId::Distance)
                                    .map_or(json!(d1), Lock::constraint_value),
                                lock_of(&locks, FieldId::Distance2)
                                    .map_or(json!(d2), Lock::constraint_value),
                                angle,
                            ),
                        ));
                    }
                }
                Err(e) => {
                    d.note = Some(e);
                    d.fields = vec![field(FieldId::Distance, d1, anchor, Vec2::Y)];
                }
            }
        }
    }
    (d, hs)
}

/// Arguments of `sketch.chamfer`.
pub(super) fn chamfer_args(
    entities: &[EntityId],
    picks: &[Vec2],
    kind: ChamferKind,
    distance: Value,
    distance2: Value,
    angle: f64,
) -> Value {
    let mut args = json!({
        "entities": id_list(entities),
        "type": kind.arg(),
        "distance": distance,
    });
    match kind {
        ChamferKind::EqualDistance => {}
        ChamferKind::TwoDistances => args["distance2"] = distance2,
        ChamferKind::DistanceAngle => args["angle"] = json!(angle),
    }
    if !picks.is_empty() {
        args["picks"] = json!(picks.iter().map(|p| uv(*p)).collect::<Vec<_>>());
    }
    args
}

/// Fillet and chamfer: two picks (or a corner), then the values.
pub(super) fn corner_tool(app: &mut CadApp, cx: &Cx) {
    let tool = app.sketch.tool;
    app.sketch.cursor = None;
    if app.sketch.curves.len() < 2 {
        pick_stage(app, cx, tool);
    } else {
        value_stage(app, cx, tool);
    }
}

fn pick_stage(app: &mut CadApp, cx: &Cx, tool: SketchTool) {
    let n = app.sketch.curves.len();
    app.sketch.modify.stage = n;
    let target = corner_target(app, tool, n == 0);
    // Pausing over the second curve previews the result with the usual
    // values.
    let mut draft = Draft::default();
    if n == 1
        && let Some(Target::Curve(c)) = target
        && c != app.sketch.curves[0]
        && let Some(here) = app.sketch.hover_uv
    {
        let first_pick = app.sketch.modify.picks.first().copied().unwrap_or(here);
        let curves = [app.sketch.curves[0], c];
        let (mut hover, _) = corner_draft(app, tool, &curves, &[first_pick, here], false);
        hover.fields.clear();
        hover.complete = false;
        draft.solid = hover.solid;
        draft.aux = hover.aux;
        draft.note = hover.note;
    }
    set_draft(app, draft);
    handles::set(app, Vec::new());
    if !cx.clicked(app) {
        return;
    }
    let Some(at) = app.sketch.hover_uv else {
        return;
    };
    match target {
        Some(Target::Corner(p, [a, b])) => {
            app.sketch.curves = vec![a, b];
            app.sketch.modify.picks.clear();
            app.sketch.modify.corner = Some(p);
            app.sketch.modify.stage = 2;
        }
        Some(Target::Curve(c)) => {
            if app.sketch.curves.contains(&c) {
                app.sketch.say("Click a second, different curve");
                return;
            }
            app.sketch.curves.push(c);
            app.sketch.modify.picks.push(at);
            app.sketch.modify.stage = app.sketch.curves.len();
        }
        None => app.sketch.say(if tool == SketchTool::Fillet {
            "Click a line or arc, or a corner where two meet"
        } else {
            "Click a line, or a corner where two lines meet"
        }),
    }
}

fn value_stage(app: &mut CadApp, cx: &Cx, tool: SketchTool) {
    app.sketch.modify.stage = 2;
    let curves = app.sketch.curves.clone();
    let picks = app.sketch.modify.picks.clone();
    // The handles first: a drag sets the value the draft is made with, and a
    // press on a handle is not the click that makes the fillet.
    let grab = handles::step(app, cx);
    let (draft, hs) = corner_draft(app, tool, &curves, &picks, true);
    handles::set(app, hs);
    let spec = draft.spec.clone();
    let note = draft.note.clone();
    set_draft(app, draft);
    let mut input = stage_input(app, cx);
    input.clicked &= !grab.over;
    if !(input.clicked || input.accept) {
        return;
    }
    if app.sketch.boxes.has_error() {
        app.sketch.say("Fix the value in the box first");
        return;
    }
    let Some(spec) = spec else {
        app.sketch
            .say(note.unwrap_or_else(|| "That does not fit".into()));
        return;
    };
    let locks = app.sketch.boxes.locks();
    let res = run_spec(app, &spec, &[]);
    let Some(res) = res else {
        // A failed command keeps the picks so the value can be changed; a
        // missing command leaves nothing to wait for.
        if !tool.is_wired() {
            finish(app);
        }
        return;
    };
    let result = res.result.unwrap_or(Value::Null);
    remember(app, tool, &locks, &result);
    let radius_constraint = result["radius_constraint"].as_u64();
    finish(app);
    // Like the Dimension tool, open the radius for editing.
    if let Some(cid) = radius_constraint {
        let pos = cx.ctx.pointer_hover_pos().unwrap_or(cx.rect.center());
        open_dim_edit(app, cx.sketch_id, ConstraintId(cid as u32), pos);
    }
}

/// Keeps the values of a finished fillet or chamfer for the next one.
fn remember(app: &mut CadApp, tool: SketchTool, locks: &[Lock], result: &Value) {
    let opts = &mut app.sketch.modify.opts;
    match tool {
        SketchTool::Fillet => {
            if let Some(r) = result["radius"].as_f64() {
                opts.fillet_radius = Some(r);
            }
        }
        _ => {
            if let Some(l) = lock_of(locks, FieldId::Distance) {
                opts.chamfer_distance = Some(l.value.abs());
            }
            if let Some(l) = lock_of(locks, FieldId::Distance2) {
                opts.chamfer_distance2 = Some(l.value.abs());
            }
            if let Some(l) = lock_of(locks, FieldId::Angle) {
                opts.chamfer_angle = l.value;
            }
        }
    }
}

/// Back to the first pick.
fn finish(app: &mut CadApp) {
    app.sketch.curves.clear();
    app.sketch.modify.picks.clear();
    app.sketch.modify.corner = None;
    app.sketch.modify.stage = 0;
    app.sketch.boxes.clear();
    clear_draft(app);
}

// ---------------------------------------------------------------------
// Tangent circles
// ---------------------------------------------------------------------

/// The end points of a line.
fn line_ends(sk: &Sketch, id: EntityId) -> Option<(Vec2, Vec2)> {
    match sk.entities.get(&id)? {
        Entity::Line { start, end } => Some((sk.point(*start).ok()?, sk.point(*end).ok()?)),
        _ => None,
    }
}

/// Where the carriers of two lines cross (`None` for parallel lines).
fn lines_cross(sk: &Sketch, l1: EntityId, l2: EntityId) -> Option<Vec2> {
    let ((a0, a1), (b0, b1)) = (line_ends(sk, l1)?, line_ends(sk, l2)?);
    let (u1, u2) = ((a1 - a0).try_normalize()?, (b1 - b0).try_normalize()?);
    let det = u1.perp_dot(u2);
    if det.abs() <= ANGULAR_TOL {
        return None;
    }
    Some(a0 + u1 * ((b0 - a0).perp_dot(u2) / det))
}

/// For a circle tangent to two lines that follows the cursor: the radius it
/// should have and a point that selects the right one of the four circles
/// (its centre). `locked` fixes the radius; parallel lines have a radius of
/// their own and need neither (`None` radius).
pub(super) fn tangent2_params(
    sk: &Sketch,
    l1: EntityId,
    l2: EntityId,
    cursor: Vec2,
    locked: Option<f64>,
) -> Option<(Option<f64>, Vec2)> {
    let ((a0, a1), (b0, b1)) = (line_ends(sk, l1)?, line_ends(sk, l2)?);
    let (u1, u2) = ((a1 - a0).try_normalize()?, (b1 - b0).try_normalize()?);
    let (n1, n2) = (u1.perp(), u2.perp());
    let det = n1.perp_dot(n2);
    if det.abs() <= ANGULAR_TOL {
        return Some((None, cursor));
    }
    // The circles tangent to both lines have their centres at
    // x + r w, one w per quadrant; the cursor chooses the quadrant.
    let x = Vec2::new(
        (n1.dot(a0) * n2.y - n1.y * n2.dot(b0)) / det,
        (n1.x * n2.dot(b0) - n1.dot(a0) * n2.x) / det,
    );
    let sign = |v: f64| if v < 0.0 { -1.0 } else { 1.0 };
    let (s1, s2) = (sign(n1.dot(cursor - a0)), sign(n2.dot(cursor - b0)));
    let w = Vec2::new((s1 * n2.y - n1.y * s2) / det, (n1.x * s2 - s1 * n2.x) / det);
    let r = match locked {
        Some(r) => r.abs(),
        None => ((cursor - x).dot(w) / w.length_squared()).max(SMALLEST_PICK),
    };
    Some((Some(r), x + w * r))
}

/// The circle the kernel makes for the picked lines: `(centre, radius)`.
pub(super) fn tangent_preview(
    sk: &Sketch,
    lines: &[EntityId],
    radius: Option<f64>,
    hints: &[Vec2],
) -> Result<(Vec2, f64), String> {
    let mut work = sk.clone();
    let made = match lines {
        [a, b] => work.add_circle_2tangent(*a, *b, radius, hints),
        [a, b, c] => work.add_circle_3tangent(*a, *b, *c, hints),
        _ => return Err("pick two or three lines".into()),
    }
    .map_err(|e| e.to_string())?;
    let circle = *made.curves.first().ok_or("no circle")?;
    let r = work.radius(circle).map_err(|e| e.to_string())?;
    let c = work
        .center_of(circle)
        .and_then(|p| work.point(p).ok())
        .ok_or("no centre")?;
    Ok((c, r))
}

/// A line under the cursor.
fn hovered_line(app: &CadApp) -> Option<EntityId> {
    let c = hovered_curve(app)?;
    is_line(app.sketch_ref()?, c).then_some(c)
}

/// The draft of a tangent circle: for two lines the radius follows the
/// cursor (or the locked value), for three lines `lines` already has all
/// three and the hints are the picks.
fn tangent_draft(app: &CadApp, lines: &[EntityId], hints: &[Vec2], cursor: Vec2) -> Draft {
    let mut d = Draft::default();
    let Some(sk) = app.sketch_ref() else {
        return d;
    };
    let locks = app.sketch.boxes.locks();
    let (radius, hints): (Option<f64>, Vec<Vec2>) = match lines {
        [a, b] => {
            let locked = lock_of(&locks, FieldId::Radius).map(|l| l.value);
            match tangent2_params(sk, *a, *b, cursor, locked) {
                Some((r, hint)) => (r, vec![hint]),
                None => return d,
            }
        }
        _ => (None, hints.to_vec()),
    };
    d.end = cursor;
    d.complete = true;
    match tangent_preview(sk, lines, radius, &hints) {
        Ok((c, r)) => {
            d.solid.push(Shape::Circle {
                center: c,
                radius: r,
            });
            if lines.len() == 2 && radius.is_some() {
                // The box sits outside the circle, on the open side of the
                // corner (away from where the lines cross), so it neither
                // covers the lines nor jumps about with the cursor.
                let dir = match lines {
                    [a, b] => lines_cross(sk, *a, *b)
                        .and_then(|x| (c - x).try_normalize())
                        .unwrap_or(Vec2::X),
                    _ => Vec2::X,
                };
                d.fields = vec![field(FieldId::Radius, r, c + dir * r, dir)];
            }
            d.spec = Some(Spec::TangentCircle {
                lines: lines.to_vec(),
                radius,
                hints,
            });
        }
        Err(e) => {
            d.note = Some(e);
            if lines.len() == 2 && radius.is_some() {
                d.fields = vec![field(
                    FieldId::Radius,
                    radius.unwrap_or(0.0),
                    cursor,
                    Vec2::Y,
                )];
            }
        }
    }
    d
}

/// Two-tangent circle: two lines, then the radius and side; three-tangent
/// circle: three lines.
pub(super) fn tangent_circle_tool(app: &mut CadApp, cx: &Cx) {
    let tool = app.sketch.tool;
    app.sketch.cursor = None;
    let n = app.sketch.curves.len();
    let three = tool == SketchTool::Circle(crate::sketch_tools::CircleMode::ThreeTangent);
    let Some(here) = app.sketch.hover_uv else {
        clear_draft(app);
        return;
    };
    if !three && n >= 2 {
        // The radius stage.
        app.sketch.modify.stage = 2;
        let lines = app.sketch.curves.clone();
        let draft = tangent_draft(app, &lines, &[], here);
        let spec = draft.spec.clone();
        let note = draft.note.clone();
        set_draft(app, draft);
        let input = stage_input(app, cx);
        if !(input.clicked || input.accept) {
            return;
        }
        if app.sketch.boxes.has_error() {
            app.sketch.say("Fix the value in the box first");
            return;
        }
        let Some(spec) = spec else {
            app.sketch
                .say(note.unwrap_or_else(|| "No circle fits those lines".into()));
            return;
        };
        let locks = app.sketch.boxes.locks();
        if run_spec(app, &spec, &locks).is_some() {
            tangent_done(app);
        }
        return;
    }
    // Picking lines. With two of three picked, pausing over the third
    // previews the circle.
    app.sketch.modify.stage = n;
    let target = hovered_line(app).filter(|c| !app.sketch.curves.contains(c));
    let mut draft = Draft::default();
    if three
        && n == 2
        && let Some(c) = target
    {
        let lines = [app.sketch.curves[0], app.sketch.curves[1], c];
        let pick = |i: usize| app.sketch.modify.picks.get(i).copied().unwrap_or(here);
        let hints = [pick(0), pick(1), here];
        draft = tangent_draft(app, &lines, &hints, here);
        draft.complete = false;
    }
    set_draft(app, draft);
    if !cx.clicked(app) {
        return;
    }
    let Some(c) = target else {
        app.sketch.say(if hovered_curve(app).is_some() {
            "Tangent circles need lines: click a line (not one already picked)"
        } else {
            "Click a line"
        });
        return;
    };
    app.sketch.curves.push(c);
    app.sketch.modify.picks.push(here);
    app.sketch.modify.stage = app.sketch.curves.len();
    if three && app.sketch.curves.len() == 3 {
        let lines = app.sketch.curves.clone();
        let hints = app.sketch.modify.picks.clone();
        let draft = tangent_draft(app, &lines, &hints, here);
        match draft.spec {
            Some(spec) => {
                if run_spec(app, &spec, &[]).is_some() {
                    tangent_done(app);
                } else {
                    // Keep the first two lines for another try.
                    app.sketch.curves.pop();
                    app.sketch.modify.picks.pop();
                    app.sketch.modify.stage = 2;
                }
            }
            None => {
                app.sketch.say(
                    draft
                        .note
                        .unwrap_or_else(|| "No circle is tangent to those lines".into()),
                );
                app.sketch.curves.pop();
                app.sketch.modify.picks.pop();
                app.sketch.modify.stage = 2;
            }
        }
    }
}

fn tangent_done(app: &mut CadApp) {
    app.sketch.curves.clear();
    app.sketch.modify.picks.clear();
    app.sketch.modify.stage = 0;
    app.sketch.boxes.clear();
    clear_draft(app);
}

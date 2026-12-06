//! Scale: it works on the selected entities. The preview is a ghost of the
//! scaled geometry; the command does the real work. (Move/Copy is
//! `move_copy`.)

use super::{
    Cx, Draft, Entity, EntityId, Ghost, GhostKind, SMALLEST_PICK, Sketch, Vec2, clear_draft,
    command, field, hovered_target, id_list, poly, run_spec_over, selection, set_draft,
    stage_input, toggle_selection, uv,
};
use crate::app::CadApp;
use crate::sketch_mode::snap_cursor;
use crate::sketch_snap::Snap;
use crate::sketch_tools::{FieldId, Lock};
use cad_math::LINEAR_TOL;
use serde_json::json;

fn lock_of(locks: &[Lock], f: FieldId) -> Option<&Lock> {
    locks.iter().find(|l| l.field == f)
}

/// Entities that must not attract the cursor while the selection moves: the
/// selection and the points of its curves.
fn exclude_of(sk: &Sketch, sel: &[EntityId]) -> Vec<EntityId> {
    let mut v = sel.to_vec();
    for id in sel {
        if let Some(e) = sk.entities.get(id) {
            v.extend(e.points());
        }
    }
    v
}

/// Every point of the selected geometry (curves sampled).
fn selection_points(sk: &Sketch, sel: &[EntityId]) -> Vec<Vec2> {
    let mut out = Vec::new();
    for id in sel {
        match sk.entities.get(id) {
            Some(Entity::Point { pos }) => out.push(*pos),
            Some(_) => out.extend(poly(sk, *id)),
            None => {}
        }
    }
    out
}

/// The middle of the selection's bounding box.
pub(super) fn centroid(sk: &Sketch, sel: &[EntityId]) -> Option<Vec2> {
    let pts = selection_points(sk, sel);
    let first = *pts.first()?;
    let (mut lo, mut hi) = (first, first);
    for p in &pts {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    Some((lo + hi) * 0.5)
}

/// Ghosts of the selection with every point passed through `f`.
fn transformed(sk: &Sketch, sel: &[EntityId], f: &dyn Fn(Vec2) -> Vec2) -> Vec<Ghost> {
    sel.iter()
        .filter_map(|id| match sk.entities.get(id)? {
            Entity::Point { pos } => Some(Ghost {
                pts: vec![f(*pos)],
                kind: GhostKind::Preview,
            }),
            _ => {
                let pts: Vec<Vec2> = poly(sk, *id).into_iter().map(f).collect();
                (pts.len() >= 2).then_some(Ghost {
                    pts,
                    kind: GhostKind::Preview,
                })
            }
        })
        .collect()
}

/// A click while nothing is selected (or with Shift) selects the entity
/// under the cursor. Returns whether the click was used for that.
fn selecting_click(app: &mut CadApp, cx: &Cx, always: bool) -> bool {
    let sel_empty = selection(app).is_empty();
    if !cx.clicked(app) || !(always || sel_empty || cx.shift) {
        return false;
    }
    match hovered_target(app) {
        Some(t) => toggle_selection(app, t),
        None => {
            if sel_empty {
                app.sketch.say("Click the curves to use");
            }
        }
    }
    true
}

/// The snapped cursor for a point click (the selection does not attract it).
fn point_snap(app: &CadApp, cx: &Cx, sel: &[EntityId]) -> Option<Snap> {
    let raw = app.sketch.hover_uv?;
    let ex = app.sketch_ref().map(|sk| exclude_of(sk, sel))?;
    Some(snap_cursor(
        app,
        cx.frame,
        cx.sketch_id,
        cx.ppp,
        raw,
        &ex,
        None,
    ))
}

fn after_commit(app: &mut CadApp) {
    app.sketch.points.clear();
    app.sketch.snapped.clear();
    app.sketch.boxes.clear();
    clear_draft(app);
}

/// Scale: select, click the point to scale from, then the factor.
pub(super) fn scale_tool(app: &mut CadApp, cx: &Cx) {
    let sel = selection(app);
    app.sketch.modify.stage = if sel.is_empty() {
        0
    } else {
        1 + app.sketch.points.len()
    };
    if sel.is_empty() || cx.shift {
        app.sketch.cursor = None;
        clear_draft(app);
        selecting_click(app, cx, false);
        return;
    }
    let Some(snap) = point_snap(app, cx, &sel) else {
        app.sketch.cursor = None;
        clear_draft(app);
        return;
    };
    app.sketch.cursor = Some(snap.clone());
    let Some(base) = app.sketch.points.first().copied() else {
        clear_draft(app);
        app.sketch.boxes.commit = false;
        if cx.clicked(app) {
            app.sketch.points.push(snap.pos);
            app.sketch.snapped.push(snap);
            app.sketch.modify.stage = 2;
        }
        return;
    };
    // The factor follows the cursor: 1 when it is as far from the base point
    // as the farthest point of the selection.
    let reach = app
        .sketch_ref()
        .map(|sk| {
            selection_points(sk, &sel)
                .iter()
                .map(|p| p.distance(base))
                .fold(0.0, f64::max)
        })
        .unwrap_or(0.0);
    // The factor comes in round steps, as fine as a few points of the
    // scaled reach on screen (`Ctrl`: exactly at the cursor); a cursor
    // snapped to a point keeps its exact factor.
    use crate::sketch_snap::SnapKind;
    let ctrl = cx.ctx.input(|i| i.modifiers.command);
    let on_point = matches!(
        snap.kind,
        Some(
            SnapKind::Origin
                | SnapKind::Point
                | SnapKind::EndPoint
                | SnapKind::Center
                | SnapKind::Midpoint
                | SnapKind::Intersection
                | SnapKind::RefPoint
        )
    );
    let live = if reach > LINEAR_TOL {
        let raw = snap.pos.distance(base) / reach;
        let raw = if ctrl || on_point {
            raw
        } else {
            let upp = super::handles::upp_at(app, cx.frame, snap.pos, cx.ppp);
            let step = super::nice_below(upp * 4.0 / reach);
            ((raw / step).round() * step).max(step)
        };
        raw.max(SMALLEST_PICK)
    } else {
        1.0
    };
    let locks = app.sketch.boxes.locks();
    let lock = lock_of(&locks, FieldId::Factor);
    let factor = lock.map_or(live, |l| l.value);
    if let Some(sk) = app.sketch_ref() {
        let ghosts = transformed(sk, &sel, &|p| base + (p - base) * factor);
        app.sketch.modify.ghosts.extend(ghosts);
    }
    let dir = (snap.pos - base).try_normalize().unwrap_or(Vec2::X);
    let draft = Draft {
        complete: true,
        end: snap.pos,
        fields: vec![field(FieldId::Factor, live, snap.pos, dir)],
        spec: (factor.is_finite() && factor > 0.0).then(|| {
            command(
                "sketch.scale",
                json!({
                    "entities": id_list(&sel),
                    "point": uv(base),
                    "factor": lock.map_or(json!(factor), Lock::constraint_value),
                }),
            )
        }),
        ..Default::default()
    };
    set_draft(app, draft);
    let input = stage_input(app, cx);
    if !(input.clicked || input.accept) {
        return;
    }
    if app.sketch.boxes.has_error() {
        app.sketch.say("Fix the value in the box first");
        return;
    }
    if let Some(spec) = app.sketch.draft.spec.clone()
        && run_spec_over(app, &spec, &[])
    {
        after_commit(app);
    }
}

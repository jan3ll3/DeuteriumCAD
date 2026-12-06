//! Trim, extend and break: hover shows what would change, a click does it,
//! and a press-drag trims or extends every curve the pointer crosses.

use super::{
    CutDrag, Cx, Entity, Ghost, GhostKind, SketchTool, Vec2, clear_draft, hovered_curve, tol, uv,
};
use crate::app::CadApp;
use crate::sketch_mode::{snap_radius_uv, uv_at};
use cad_math::{DVec2, LINEAR_TOL};
use cad_sketch::{EntityId, entity::closest_on};
use serde_json::json;

fn command_of(tool: SketchTool) -> &'static str {
    if tool == SketchTool::Trim {
        "sketch.trim"
    } else {
        "sketch.extend"
    }
}

/// Runs a trim or extend at `at` on `entity`; the error text on failure.
fn run_cut(
    app: &mut CadApp,
    cmd: &str,
    entity: EntityId,
    at: Vec2,
) -> Result<serde_json::Value, String> {
    app.run(cmd, json!({"entity": entity.0, "at": uv(at)}))
        .map_err(|e| e.to_string())
}

/// Trim and extend.
pub(super) fn cut_tool(app: &mut CadApp, cx: &Cx) {
    let tool = app.sketch.tool;
    let cmd = command_of(tool);
    app.sketch.cursor = None;
    app.sketch.modify.stage = 0;
    clear_draft(app);
    if drag_step(app, cx, cmd) {
        return;
    }
    let (curve, here) = (hovered_curve(app), app.sketch.hover_uv);
    if let (Some(c), Some(here)) = (curve, here)
        && let Some(sk) = app.sketch_ref()
    {
        let tolr = tol(app);
        let (pts, kind) = if tool == SketchTool::Trim {
            (
                cad_sketch::modify::trim_preview(sk, c, here, &tolr),
                GhostKind::Remove,
            )
        } else {
            (
                cad_sketch::modify::extend_preview(sk, c, here, &tolr),
                GhostKind::Add,
            )
        };
        if let Ok(pts) = pts
            && pts.len() >= 2
        {
            app.sketch.modify.ghosts.push(Ghost { pts, kind });
        }
    }
    if cx.clicked(app)
        && let (Some(c), Some(here)) = (curve, here)
        && let Err(e) = run_cut(app, cmd, c, here)
    {
        app.sketch.say(e);
    }
}

/// Follows a press-drag. Returns whether a drag is in progress (the hover
/// preview and clicks are off then).
fn drag_step(app: &mut CadApp, cx: &Cx, cmd: &'static str) -> bool {
    if cx.response.drag_started_by(egui::PointerButton::Primary) {
        let origin = cx
            .ctx
            .input(|i| i.pointer.press_origin())
            .and_then(|p| {
                uv_at(
                    app,
                    cx.frame,
                    DVec2::new(
                        ((p.x - cx.rect.min.x) * cx.ppp) as f64,
                        ((p.y - cx.rect.min.y) * cx.ppp) as f64,
                    ),
                )
            })
            .or(app.sketch.hover_uv);
        if let Some(origin) = origin {
            let depth = app.session.document.undo_depth();
            app.sketch.modify.cut_drag = Some(CutDrag {
                depth,
                last: origin,
                done: Vec::new(),
                changed: 0,
            });
            sweep(app, cx, cmd, origin, origin);
        }
    }
    let Some(drag) = app.sketch.modify.cut_drag.clone() else {
        return false;
    };
    if cx.response.dragged_by(egui::PointerButton::Primary) {
        if let Some(now) = app.sketch.hover_uv {
            sweep(app, cx, cmd, drag.last, now);
            if let Some(d) = &mut app.sketch.modify.cut_drag {
                d.last = now;
            }
        }
    } else {
        app.sketch.modify.cut_drag = None;
        // The whole drag is one undo step.
        app.session.document.collapse_undo(drag.depth);
    }
    true
}

/// Applies the command to every curve near the straight path from `from` to
/// `to` that has not been touched by this drag yet.
fn sweep(app: &mut CadApp, cx: &Cx, cmd: &'static str, from: Vec2, to: Vec2) {
    let reach = snap_radius_uv(app, cx.frame, cx.ppp) * 0.6;
    let steps = ((from.distance(to) / (reach * 0.5).max(LINEAR_TOL)).ceil() as usize).clamp(1, 600);
    for i in 0..=steps {
        let p = from + (to - from) * (i as f64 / steps as f64);
        let Some(id) = app
            .sketch_ref()
            .and_then(|sk| sk.nearest_curve(p, reach))
            .map(|(id, _, _)| id)
        else {
            continue;
        };
        if app
            .sketch
            .modify
            .cut_drag
            .as_ref()
            .is_none_or(|d| d.done.contains(&id))
        {
            continue;
        }
        if let Some(d) = &mut app.sketch.modify.cut_drag {
            d.done.push(id);
        }
        if let Ok(v) = run_cut(app, cmd, id, p) {
            // Curves the command made are not trimmed again by this drag.
            let made: Vec<EntityId> = v["created"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(serde_json::Value::as_u64)
                        .map(|n| EntityId(n as u32))
                        .collect()
                })
                .unwrap_or_default();
            if let Some(d) = &mut app.sketch.modify.cut_drag {
                d.done.extend(made);
                d.changed += 1;
            }
        }
    }
}

/// Break: a click splits a line, arc, open spline or conic; a circle or a
/// closed spline needs a second click (or Enter / Esc for the opposite
/// point, halfway round a spline).
pub(super) fn break_tool(app: &mut CadApp, cx: &Cx) {
    app.sketch.cursor = None;
    clear_draft(app);
    app.sketch.modify.stage = usize::from(app.sketch.modify.break_first.is_some());
    let curve = hovered_curve(app);
    let here = app.sketch.hover_uv;
    // Where the break would be.
    let nearest = |app: &CadApp, c: EntityId, p: Vec2| -> Option<Vec2> {
        let g = app.sketch_ref()?.curve(c)?;
        Some(closest_on(&g, p).1)
    };
    let mut markers: Vec<Vec2> = Vec::new();
    if let Some((c, at)) = app.sketch.modify.break_first {
        markers.extend(nearest(app, c, at));
    }
    if let (Some(c), Some(here)) = (curve, here) {
        markers.extend(nearest(app, c, here));
    }
    for m in markers {
        app.sketch.modify.ghosts.push(Ghost {
            pts: vec![m],
            kind: GhostKind::Marker,
        });
    }
    let typing = cx.ctx.egui_wants_keyboard_input();
    if app.sketch.modify.break_first.is_some()
        && cx.ctx.input(|i| i.key_pressed(egui::Key::Enter))
        && !typing
    {
        finish_break(app);
        return;
    }
    if !cx.clicked(app) {
        return;
    }
    let (Some(c), Some(here)) = (curve, here) else {
        return;
    };
    match app.sketch.modify.break_first {
        None => {
            let kind = app.sketch_ref().and_then(|sk| sk.entities.get(&c)).cloned();
            let closed = match kind {
                Some(Entity::Circle { .. }) => Some("circle"),
                Some(Entity::Spline { closed: true, .. }) => Some("closed spline"),
                _ => None,
            };
            if let Some(what) = closed {
                app.sketch.modify.break_first = Some((c, here));
                app.sketch.modify.stage = 1;
                app.sketch.say(format!(
                    "Click the second break point of the {what}, or press Enter"
                ));
            } else if let Err(e) = app.run("sketch.break", json!({"entity": c.0, "at": uv(here)})) {
                app.sketch.say(e.to_string());
            }
        }
        Some((first, at)) => {
            if c != first {
                app.sketch
                    .say("Click the same curve for the second break point");
                return;
            }
            app.sketch.modify.break_first = None;
            app.sketch.modify.stage = 0;
            let args = json!({"entity": c.0, "at": uv(at), "at2": uv(here)});
            if let Err(e) = app.run("sketch.break", args) {
                app.sketch.say(e.to_string());
            }
        }
    }
}

/// Breaks the circle whose first point was clicked at the opposite point.
/// Returns whether there was one.
pub(super) fn finish_break(app: &mut CadApp) -> bool {
    let Some((c, at)) = app.sketch.modify.break_first.take() else {
        return false;
    };
    app.sketch.modify.stage = 0;
    if let Err(e) = app.run("sketch.break", json!({"entity": c.0, "at": uv(at)})) {
        app.sketch.say(e.to_string());
    }
    true
}

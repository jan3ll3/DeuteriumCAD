//! Blend Curve (spec 4.8): click a curve near the end
//! to blend from, then a second curve near the end to blend to. While the
//! cursor is over the second curve the blend is previewed (computed on a
//! copy of the sketch by the kernel code `sketch.blend` runs); the click
//! makes it, one undo step, and the tool waits for the next pair. Clicking
//! the first curve again drops it. Tangent (G1) or Curvature (G2) comes from
//! the palette (`ModifyOptions::blend`).

use super::{
    Cx, Draft, Ghost, GhostKind, Shape, Spec, Vec2, clear_draft, command, hovered_curve, id_list,
    poly, run_spec, set_draft, stage_input, tol, uv,
};
use crate::app::CadApp;
use crate::sketch_tools::SketchTool;
use cad_math::Tolerance;
use cad_sketch::modify::{Continuity, blend_picked, blendable, nearest_curve_end};
use cad_sketch::{EntityId, Sketch};
use serde_json::json;

/// The blend from `a` (picked at `pa`) to `b` (picked at `pb`) as the command
/// would make it: its polyline and the two curve ends it joins.
fn blend_preview(
    sk: &Sketch,
    a: EntityId,
    b: EntityId,
    picks: [Vec2; 2],
    continuity: Continuity,
    tol: &Tolerance,
) -> Result<(Vec<Vec2>, [Vec2; 2]), String> {
    let mut work = sk.clone();
    let r =
        blend_picked(&mut work, a, b, Some(picks), continuity, tol).map_err(|e| e.to_string())?;
    let ends = [
        work.point(r.joined[0]).map_err(|e| e.to_string())?,
        work.point(r.joined[1]).map_err(|e| e.to_string())?,
    ];
    Ok((poly(&work, r.spline), ends))
}

/// The end of a curve the blend would join: a marker.
fn mark(app: &mut CadApp, at: Vec2) {
    app.sketch.modify.ghosts.push(Ghost {
        pts: vec![at],
        kind: GhostKind::Marker,
    });
}

/// Back to the first pick.
fn start_over(app: &mut CadApp) {
    app.sketch.curves.clear();
    app.sketch.modify.picks.clear();
    app.sketch.modify.stage = 0;
    clear_draft(app);
}

pub(super) fn blend_tool(app: &mut CadApp, cx: &Cx) {
    app.sketch.cursor = None;
    let picked = !app.sketch.curves.is_empty();
    app.sketch.modify.stage = usize::from(picked);
    let continuity = app.sketch.modify.opts.blend;
    let tolr = tol(app);
    let here = app.sketch.hover_uv;
    let target =
        hovered_curve(app).filter(|c| app.sketch_ref().is_some_and(|sk| blendable(sk, *c)));
    let input = stage_input(app, cx);
    // Enter (or the menu's OK) with nothing picked ends the tool, as for
    // the repeating tools; with a first pick it drops the pick.
    if input.accept && !input.clicked {
        if picked {
            start_over(app);
        } else {
            app.sketch.set_tool(SketchTool::Select);
        }
        return;
    }
    let mut draft = Draft::default();
    let mut marks: Vec<Vec2> = Vec::new();
    let first = app.sketch.curves.first().copied();
    let first_pick = app.sketch.modify.picks.first().copied();
    if let (Some(a), Some(pa)) = (first, first_pick)
        && let Some(sk) = app.sketch_ref()
    {
        marks.extend(nearest_curve_end(sk, a, pa).and_then(|p| sk.point(p).ok()));
    }
    if let (Some(c), Some(at)) = (target, here)
        && let Some(sk) = app.sketch_ref()
    {
        match (first, first_pick) {
            (Some(a), Some(pa)) if a != c => {
                match blend_preview(sk, a, c, [pa, at], continuity, &tolr) {
                    Ok((pts, ends)) => {
                        if pts.len() >= 2 {
                            draft.solid.push(Shape::Line(pts));
                        }
                        marks.extend(ends);
                    }
                    Err(e) => draft.note = Some(e),
                }
            }
            (Some(_), _) => {}
            _ => marks.extend(nearest_curve_end(sk, c, at).and_then(|p| sk.point(p).ok())),
        }
    }
    for m in marks {
        mark(app, m);
    }
    set_draft(app, draft);
    if !input.clicked {
        return;
    }
    let Some(at) = here else { return };
    let Some(c) = target else {
        app.sketch.say(if hovered_curve(app).is_some() {
            "Blend Curve joins lines, arcs, conics and control point splines (not circles, \
             ellipses, closed or fit point splines)"
        } else {
            "Click a curve near the end to blend"
        });
        return;
    };
    match (first, first_pick) {
        (Some(a), Some(pa)) if a != c => {
            let mut args = json!({
                "entities": id_list(&[a, c]),
                "picks": [uv(pa), uv(at)],
                "continuity": continuity.arg(),
            });
            if app.sketch.construction {
                args["construction"] = json!(true);
            }
            let spec: Spec = command("sketch.blend", args);
            if run_spec(app, &spec, &[]).is_some() {
                start_over(app);
            }
        }
        // Picking the first curve again drops it.
        (Some(_), Some(_)) => start_over(app),
        _ => {
            app.sketch.curves = vec![c];
            app.sketch.modify.picks = vec![at];
            app.sketch.modify.stage = 1;
        }
    }
}

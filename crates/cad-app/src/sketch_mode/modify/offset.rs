//! Offset and mirror: pick curves, then the side and distance (offset) or
//! the mirror line.

use super::{
    Cx, Draft, Entity, EntityId, Ghost, GhostKind, Shape, Sketch, Spec, Tolerance, Vec2,
    clear_draft, command, field, hovered_curve, hovered_target, id_list, is_line, nice_below, poly,
    run_spec, selection, set_draft, shapes_of, stage_input, toggle_selection, tol, uv,
};
use crate::app::CadApp;
use crate::sketch_tools::FieldId;
use cad_sketch::entity::closest_on;
use serde_json::json;

// ---------------------------------------------------------------------
// Chains
// ---------------------------------------------------------------------

/// The curves an offset of `picked` includes: with `chain` the lines and
/// arcs connected to them through vertices where exactly two curve ends
/// meet (the walk the offset itself makes), else just the picked curves.
pub(super) fn chain_members(
    sk: &Sketch,
    picked: &[EntityId],
    chain: bool,
    tol: &Tolerance,
) -> Vec<EntityId> {
    if !chain {
        return picked.to_vec();
    }
    struct Cv {
        id: EntityId,
        p0: Vec2,
        p1: Vec2,
    }
    let cvs: Vec<Cv> = sk
        .curves()
        .filter(|id| picked.contains(id) || !sk.is_construction(*id))
        .filter_map(|id| {
            let (s, e) = sk.endpoints(id)?;
            Some(Cv {
                id,
                p0: sk.point(s).ok()?,
                p1: sk.point(e).ok()?,
            })
        })
        .collect();
    // Curve ends at `p`: (index, is the end point).
    let incident = |p: Vec2| -> Vec<(usize, bool)> {
        let mut v = Vec::new();
        for (k, c) in cvs.iter().enumerate() {
            if tol.pt2_eq(c.p0, p) {
                v.push((k, false));
            }
            if tol.pt2_eq(c.p1, p) {
                v.push((k, true));
            }
        }
        v
    };
    let mut out: Vec<EntityId> = Vec::new();
    for &id in picked {
        if !out.contains(&id) {
            out.push(id);
        }
        let Some(ix) = cvs.iter().position(|c| c.id == id) else {
            continue;
        };
        for forward in [true, false] {
            let (mut cur, mut at_end) = (ix, forward);
            loop {
                let p = if at_end { cvs[cur].p1 } else { cvs[cur].p0 };
                let inc = incident(p);
                if inc.len() != 2 {
                    break;
                }
                let Some(&(k, other_end)) = inc.iter().find(|(k, _)| *k != cur) else {
                    break;
                };
                if out.contains(&cvs[k].id) {
                    break;
                }
                out.push(cvs[k].id);
                (cur, at_end) = (k, !other_end);
            }
        }
    }
    out
}

/// Ghosts for new or moved entities of `sk`: curves as polylines, points
/// as markers.
pub(super) fn ghosts_of(sk: &Sketch, ids: &[EntityId]) -> Vec<Ghost> {
    ids.iter()
        .filter_map(|id| match sk.entities.get(id)? {
            Entity::Point { pos } => Some(Ghost {
                pts: vec![*pos],
                kind: GhostKind::Preview,
            }),
            _ => {
                let pts = poly(sk, *id);
                (pts.len() >= 2).then_some(Ghost {
                    pts,
                    kind: GhostKind::Preview,
                })
            }
        })
        .collect()
}

// ---------------------------------------------------------------------
// Offset
// ---------------------------------------------------------------------

/// The curves the offset of `entities` makes on a copy of `sk`.
pub(super) fn offset_preview(
    sk: &Sketch,
    entities: &[EntityId],
    distance: f64,
    toward: Vec2,
    chain: bool,
    tol: &Tolerance,
) -> Result<Vec<Shape>, String> {
    let mut work = sk.clone();
    let opts = cad_sketch::modify::OffsetOptions {
        distance,
        toward: Some(toward),
        chain,
        construction: None,
    };
    let r =
        cad_sketch::modify::offset(&mut work, entities, &opts, tol).map_err(|e| e.to_string())?;
    let ids: Vec<EntityId> = r.chains.iter().flatten().copied().collect();
    Ok(shapes_of(&work, &ids))
}

/// Distance from `p` to the nearest of the curves, and the nearest point.
fn nearest_on(sk: &Sketch, ids: &[EntityId], p: Vec2) -> Option<(f64, Vec2)> {
    ids.iter()
        .filter_map(|id| {
            let g = sk.curve(*id)?;
            let (_, q) = closest_on(&g, p);
            Some((q.distance(p), q))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// Offset: click a curve (its chain follows), then move to a side, type a
/// distance and click or press Enter.
pub(super) fn offset_tool(app: &mut CadApp, cx: &Cx) {
    app.sketch.cursor = None;
    // Curves selected before the tool started are its picks.
    if !app.sketch.modify.adopted {
        app.sketch.modify.adopted = true;
        if app.sketch.curves.is_empty() {
            let picked: Vec<EntityId> = selection(app)
                .into_iter()
                .filter(|e| app.sketch_ref().is_some_and(|sk| sk.is_curve(*e)))
                .collect();
            app.sketch.curves = picked;
        }
    }
    let chain = app.sketch.modify.opts.offset_chain;
    let tolr = tol(app);
    // Highlight what a click would pick: the hovered curve and its chain (once
    // a curve is picked a click places the offset, only Shift+click picks).
    let hovered = hovered_curve(app);
    if let Some(sk) = app.sketch_ref()
        && let Some(h) = hovered
        && (app.sketch.curves.is_empty() || cx.shift)
        && !app.sketch.curves.contains(&h)
    {
        let members = chain_members(sk, &[h], chain, &tolr);
        let ghosts = ghosts_of(sk, &members);
        app.sketch.modify.ghosts.extend(ghosts);
    }
    if app.sketch.curves.is_empty() {
        app.sketch.modify.stage = 0;
        clear_draft(app);
        if cx.clicked(app) {
            match hovered {
                Some(h) => app.sketch.curves.push(h),
                None => app.sketch.say("Click a curve to offset"),
            }
        }
        return;
    }
    app.sketch.modify.stage = 1;
    let Some(here) = app.sketch.hover_uv else {
        clear_draft(app);
        return;
    };
    let picked = app.sketch.curves.clone();
    let members = app
        .sketch_ref()
        .map(|sk| chain_members(sk, &picked, chain, &tolr))
        .unwrap_or_default();
    let locks = app.sketch.boxes.locks();
    let lock = locks.iter().find(|l| l.field == FieldId::Distance);
    let mut draft = Draft::default();
    if let Some(sk) = app.sketch_ref() {
        let (dist, near) = nearest_on(sk, &members, here).unwrap_or((0.0, here));
        let bb = sk.bbox();
        let extent = if bb.is_empty() { 1.0 } else { bb.diagonal() };
        let remembered = app
            .sketch
            .modify
            .opts
            .offset_distance
            .unwrap_or_else(|| nice_below(0.05 * extent));
        // The distance follows the cursor unless it is locked or the cursor
        // sits on the curve (within a couple of pixels).
        let on_curve = crate::sketch_mode::unit_per_point(app, cx.frame, cx.ppp) * 2.0;
        // A followed distance comes in round steps, as a dragged one does
        // (`Ctrl`: exactly at the cursor).
        let ctrl = cx.ctx.input(|i| i.modifiers.command);
        let upp = super::handles::upp_at(app, cx.frame, here, cx.ppp);
        let followed = super::handles::round_length(dist, upp, ctrl);
        let distance = lock.map(|l| l.value.abs()).unwrap_or(if dist > on_curve {
            followed
        } else {
            remembered
        });
        let away = (here - near).try_normalize().unwrap_or(Vec2::Y);
        draft.complete = true;
        draft.end = here;
        // The box sits just beyond the cursor, never under it.
        draft.fields = vec![field(FieldId::Distance, distance, here, away)];
        match offset_preview(sk, &picked, distance, here, chain, &tolr) {
            Ok(shapes) => {
                draft.solid = shapes;
                let mut args = json!({
                    "entities": id_list(&picked),
                    "distance": lock.map_or(json!(distance), |l| l.constraint_value()),
                    "toward": uv(here),
                    "chain": chain,
                });
                // The offset copies the kind of its curves unless new
                // geometry is to be construction geometry.
                if app.sketch.construction {
                    args["construction"] = json!(true);
                }
                draft.spec = Some(command("sketch.offset", args));
            }
            Err(e) => draft.note = Some(e),
        }
    }
    let spec = draft.spec.clone();
    let note = draft.note.clone();
    set_draft(app, draft);
    // Highlight the whole chain that will be offset.
    if let Some(sk) = app.sketch_ref() {
        let ghosts = ghosts_of(sk, &members);
        app.sketch.modify.ghosts.extend(ghosts);
    }
    let input = stage_input(app, cx);
    // Shift+click adds (or removes) a curve instead of placing the offset.
    if input.clicked && cx.shift {
        if let Some(h) = hovered {
            if let Some(i) = app.sketch.curves.iter().position(|c| *c == h) {
                app.sketch.curves.remove(i);
            } else {
                app.sketch.curves.push(h);
            }
        }
        return;
    }
    if !(input.clicked || input.accept) {
        return;
    }
    if app.sketch.boxes.has_error() {
        app.sketch.say("Fix the value in the box first");
        return;
    }
    let Some(spec) = spec else {
        app.sketch
            .say(note.unwrap_or_else(|| "Move the cursor to a side of the curve".into()));
        return;
    };
    if let Some(res) = run_spec(app, &spec, &[]) {
        if let Spec::Command { args, .. } = &spec
            && let Some(d) = args["distance"].as_f64()
        {
            app.sketch.modify.opts.offset_distance = Some(d);
        }
        // The new curves are the natural next selection.
        let made = res.entities;
        if !made.is_empty() {
            app.session.selection.sketch_entities = made;
            app.session.revision += 1;
        }
        app.sketch.curves.clear();
        app.sketch.modify.stage = 0;
        app.sketch.boxes.clear();
        clear_draft(app);
    }
}

// ---------------------------------------------------------------------
// Mirror
// ---------------------------------------------------------------------

/// A line under the cursor.
fn hovered_line(app: &CadApp) -> Option<EntityId> {
    let c = hovered_curve(app)?;
    is_line(app.sketch_ref()?, c).then_some(c)
}

/// The mirror of `entities` about `axis` on a copy of `sk`: ghosts of the
/// new geometry.
pub(super) fn mirror_preview(
    sk: &Sketch,
    entities: &[EntityId],
    axis: EntityId,
    tol: &Tolerance,
) -> Result<Vec<Ghost>, String> {
    let mut work = sk.clone();
    let r =
        cad_sketch::modify::mirror(&mut work, entities, axis, tol).map_err(|e| e.to_string())?;
    let ids: Vec<EntityId> = r.copies.iter().flatten().copied().collect();
    Ok(ghosts_of(&work, &ids))
}

/// Mirror: select the entities (select first, or click them), then click
/// the mirror line. While something is selected a plain click on a line is
/// the mirror line; Shift+click always adds to or removes from the
/// selection.
pub(super) fn mirror_tool(app: &mut CadApp, cx: &Cx) {
    app.sketch.cursor = None;
    clear_draft(app);
    let sel = selection(app);
    app.sketch.modify.stage = usize::from(!sel.is_empty());
    let axis = hovered_line(app);
    // A lone centerline is pre-picked as the mirror line:
    // the selection is previewed about it and Enter mirrors.
    let lone = app
        .sketch_ref()
        .and_then(|sk| match sk.centerlines().as_slice() {
            [l] if !sel.contains(l) => Some(*l),
            _ => None,
        });
    let shown = axis.filter(|a| !sel.contains(a)).or(lone);
    if let Some(a) = shown
        && !sel.is_empty()
        && let Some(sk) = app.sketch_ref()
    {
        // (A line that cannot be a mirror line just shows nothing.)
        if let Ok(g) = mirror_preview(sk, &sel, a, &tol(app)) {
            app.sketch.modify.ghosts.extend(g);
        }
    }
    let input = stage_input(app, cx);
    if input.accept && !input.clicked {
        match (lone, sel.is_empty()) {
            (Some(a), false) => {
                let args = json!({"axis": a.0, "entities": id_list(&sel)});
                if run_spec(app, &command("sketch.mirror", args), &[]).is_some() {
                    app.session.selection.sketch_entities.clear();
                    app.session.revision += 1;
                }
            }
            _ => app.sketch.say("Click the mirror line"),
        }
        return;
    }
    if !input.clicked {
        return;
    }
    if cx.shift || sel.is_empty() {
        if let Some(t) = hovered_target(app) {
            toggle_selection(app, t);
        } else if sel.is_empty() {
            app.sketch.say("Click the curves to mirror");
        }
        return;
    }
    match axis {
        Some(a) => {
            let args = json!({"axis": a.0, "entities": id_list(&sel)});
            if let Some(res) = run_spec(app, &command("sketch.mirror", args), &[]) {
                let _ = res;
                app.session.selection.sketch_entities.clear();
                app.session.revision += 1;
            }
        }
        None => {
            // Another kind of curve (or a point) joins the selection.
            if let Some(t) = hovered_target(app) {
                toggle_selection(app, t);
            } else {
                app.sketch.say("Click the mirror line");
            }
        }
    }
}

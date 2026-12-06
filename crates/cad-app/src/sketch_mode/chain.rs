//! Line chains (spec 3.1, 2.1): the on-canvas Check icon that ends a chain
//! or a spline, the rule that a chain closes only on its own start point, and
//! the tangent arc dragged out of the end of a chain.
//!
//! * A chain goes on through every point that is clicked, existing points
//!   included (the new segment ends on the point and the chain continues
//!   from there). It ends when its first point is clicked again (the loop
//!   closes), on a double-click, or on the Check icon next to its last
//!   point, and the tool stays active for the next chain; `Enter` (with no
//!   typed value) and `Esc` end the tool, keeping the segments made so far.
//! * Pressing on the last point of a chain and dragging draws an arc that is
//!   tangent to the last segment: the cursor sets its end, crossing to the
//!   other side of the segment flips it, releasing places it, and straight
//!   segments follow again from its end.

use super::{LineMode, SketchTool, report, to_screen};
use crate::app::CadApp;
use crate::sketch_commit::{self, CommitOpts, CommitResult};
use crate::sketch_snap::{Snap, SnapKind};
use crate::sketch_tools::{ArcMode, ResolveCtx, resolve};
use cad_math::{Frame, Tolerance, Vec2};
use cad_sketch::EntityId;
use egui::{Color32, Pos2, Rect, Shape, Stroke, StrokeKind, vec2};

/// Edge of the Check icon, in points.
const ICON_SIZE: f32 = 22.0;
/// Where the icon sits relative to the last point, in screen points.
const ICON_OFFSET: egui::Vec2 = vec2(20.0, -20.0);
/// How far from the last point of a chain, in points, a press may start the
/// tangent arc.
const GRAB: f32 = 10.0;

/// A tangent arc being dragged out of the end of a line chain.
#[derive(Clone, Copy, Debug)]
pub struct ArcDrag {
    /// The last point of the chain (sketch coordinates).
    pub start: Vec2,
    /// The direction of the last segment beyond its end.
    pub tangent: Vec2,
}

// ---------------------------------------------------------------------
// The chain
// ---------------------------------------------------------------------

/// Does the click `bind` pick the first point of the chain (or a point tied
/// to it by coincident constraints), so that the loop closes?
fn closes(app: &CadApp, start: Option<EntityId>, bind: &Snap) -> bool {
    let (Some(start), Some(p)) = (start, bind.point) else {
        return false;
    };
    bind.on_point()
        && app
            .sketch_ref()
            .is_some_and(|sk| sketch_commit::coincident_cluster(sk, start).contains(&p))
}

/// What a segment that was just placed does to the chain: it goes on from
/// the segment's end (at `pos`), or ends when the segment closed the loop or
/// could not be made.
pub(super) fn after_segment(app: &mut CadApp, res: &CommitResult, bind: &Snap, pos: Vec2) {
    // The chain starts where its first segment does.
    let start = app.sketch.chain_start.or(res.start_point);
    let closed = closes(app, start, bind);
    match res.end_point {
        Some(end) if res.error.is_none() && !closed => {
            let st = &mut app.sketch;
            let trail = st.chain_point;
            st.chain_trail.extend(trail);
            st.points = vec![pos];
            st.snapped = vec![Snap::free(pos)];
            st.chain_point = Some(end);
            st.chain_start = start;
        }
        _ => {
            let st = &mut app.sketch;
            st.points.clear();
            st.snapped.clear();
            st.chain_point = None;
            st.chain_start = None;
            st.chain_trail.clear();
        }
    }
}

// ---------------------------------------------------------------------
// The Check icon
// ---------------------------------------------------------------------

/// Is there something the Check icon could end: a line chain with a segment
/// placed, or a spline with two points?
fn icon_wanted(app: &CadApp) -> bool {
    let st = &app.sketch;
    match st.tool {
        SketchTool::Line(LineMode::TwoPoint) => st.chain_point.is_some() && st.arc_drag.is_none(),
        SketchTool::Spline(_) => st.points.len() >= 2,
        _ => false,
    }
}

/// Where the Check icon is, in screen points: next to the last point of a
/// line chain or of a spline that can be finished.
fn icon_rect(app: &CadApp, frame: &Frame, rect: Rect, ppp: f32) -> Option<Rect> {
    if !icon_wanted(app) {
        return None;
    }
    let at = to_screen(app, frame, *app.sketch.points.last()?, rect, ppp)?;
    let r = Rect::from_center_size(at + ICON_OFFSET, egui::Vec2::splat(ICON_SIZE));
    // It stays inside the viewport.
    let room = rect.shrink(4.0);
    let slide = |lo: f32, hi: f32, a: f32, b: f32| (lo - a).max(0.0) - (b - hi).max(0.0);
    Some(r.translate(vec2(
        slide(room.left(), room.right(), r.left(), r.right()),
        slide(room.top(), room.bottom(), r.top(), r.bottom()),
    )))
}

/// Remembers where the icon is this frame (for clicking it next frame).
pub(super) fn update_icon(app: &mut CadApp, frame: &Frame, rect: Rect, ppp: f32) {
    app.sketch.check_icon = icon_rect(app, frame, rect, ppp);
}

/// Is the pointer on the Check icon? (The icon is only there while the tool
/// has something to end: it may have been drawn for the tool before this
/// one.)
pub(super) fn over_icon(app: &CadApp, pointer: Option<Pos2>) -> bool {
    icon_wanted(app)
        && matches!((app.sketch.check_icon, pointer), (Some(r), Some(p)) if r.contains(p))
}

/// The Check icon was clicked: the chain or spline in progress ends and the
/// tool stays for the next one.
pub(super) fn click_icon(app: &mut CadApp) {
    match app.sketch.tool {
        SketchTool::Spline(_) => super::finish_spline(app, false),
        _ => {
            app.sketch.cancel_entity();
        }
    }
}

/// Draws the Check icon.
pub(super) fn draw_icon(app: &CadApp, painter: &egui::Painter) {
    let Some(r) = app.sketch.check_icon else {
        return;
    };
    let ctx = painter.ctx();
    let hot = ctx.pointer_hover_pos().is_some_and(|p| r.contains(p));
    if hot {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        egui::Tooltip::always_open(
            ctx.clone(),
            painter.layer_id(),
            egui::Id::new("sketch_check_icon"),
            r,
        )
        .gap(6.0)
        .show(|ui| ui.label("Finish (Enter)"));
    }
    let fill = if hot {
        Color32::from_rgb(72, 150, 88)
    } else {
        Color32::from_rgb(45, 110, 60)
    };
    painter.rect_filled(r, 4.0, fill);
    painter.rect_stroke(
        r,
        4.0,
        Stroke::new(1.0, Color32::from_rgb(170, 225, 180)),
        StrokeKind::Inside,
    );
    let c = r.center();
    painter.add(Shape::line(
        vec![
            c + vec2(-5.5, 0.5),
            c + vec2(-1.5, 4.5),
            c + vec2(5.5, -4.5),
        ],
        Stroke::new(2.2, Color32::WHITE),
    ));
}

// ---------------------------------------------------------------------
// The tangent arc
// ---------------------------------------------------------------------

/// The press-drag tangent arc of a line chain. Returns whether the gesture
/// took the frame (the preview is set, the click handling must be skipped).
pub(super) fn arc_gesture(
    app: &mut CadApp,
    ctx: &egui::Context,
    response: &egui::Response,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
    snap: &Snap,
) -> bool {
    if app.sketch.tool != SketchTool::Line(LineMode::TwoPoint) {
        app.sketch.arc_drag = None;
        return false;
    }
    if response.drag_started_by(egui::PointerButton::Primary) && app.sketch.arc_drag.is_none() {
        begin_arc(app, ctx, frame, rect, ppp);
    }
    let Some(arc) = app.sketch.arc_drag else {
        return false;
    };
    let rc = ResolveCtx {
        tangent: Some(arc.tangent),
        ..Default::default()
    };
    let mut draft = resolve(
        SketchTool::Arc(ArcMode::Tangent),
        &[arc.start],
        snap.pos,
        &rc,
    );
    // (No value boxes: the cursor is busy with the drag.)
    draft.fields.clear();
    if response.dragged_by(egui::PointerButton::Primary) {
        app.sketch.boxes.sync(&[]);
        app.sketch.cursor = Some(snap.clone());
        app.sketch.draft = draft;
        return true;
    }
    app.sketch.arc_drag = None;
    app.sketch.boxes.sync(&[]);
    place_arc(app, arc, draft, snap);
    true
}

/// A drag started: is it from the last point of the chain?
fn begin_arc(app: &mut CadApp, ctx: &egui::Context, frame: &Frame, rect: Rect, ppp: f32) {
    let (Some(chain), [last]) = (app.sketch.chain_point, app.sketch.points.as_slice()) else {
        return;
    };
    let last = *last;
    let Some(press) = ctx.input(|i| i.pointer.press_origin()) else {
        return;
    };
    let Some(at) = to_screen(app, frame, last, rect, ppp) else {
        return;
    };
    if press.distance(at) > GRAB {
        return;
    }
    let Some((_, tangent)) = app
        .sketch_ref()
        .and_then(|sk| sketch_commit::tangent_start(sk, chain))
    else {
        return;
    };
    app.sketch.arc_drag = Some(ArcDrag {
        start: last,
        tangent,
    });
}

/// The button was released: the arc is made, and the chain goes on from its
/// end (or closes there).
fn place_arc(app: &mut CadApp, arc: ArcDrag, draft: crate::sketch_tools::Draft, snap: &Snap) {
    let Some(chain) = app.sketch.chain_point else {
        return;
    };
    let Some(spec) = draft.spec.clone() else {
        app.sketch
            .say("Drag away from the direction of the line to bend the arc");
        return;
    };
    // The arc starts on the end of the last segment, ...
    let from = Snap {
        kind: Some(SnapKind::EndPoint),
        point: Some(chain),
        ..Snap::free(arc.start)
    };
    // ... and its end binds to what the pointer was over.
    let bind = if Tolerance::default().pt2_eq(draft.end, snap.pos) {
        snap.clone()
    } else {
        Snap::free(draft.end)
    };
    let opts = CommitOpts {
        construction: app.sketch.construction,
        centerline: app.sketch.centerline,
        chain: None,
    };
    let mut snaps = [from, bind];
    let res = super::commit_projecting(app, &spec, &mut snaps, &[], &opts);
    report(app, &res);
    // The click as the commit saw it: a reference snap is now a snap on its
    // projection.
    let [_, bind] = snaps;
    after_segment(app, &res, &bind, draft.end);
}

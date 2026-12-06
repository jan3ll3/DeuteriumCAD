//! The Rho manipulator of a selected conic: a handle on its shoulder (where
//! it crosses the line from the middle of its chord to its apex) that drags
//! along that line; letting go sets the new rho (`sketch.conic_rho`).

use super::{Frame, Rect, colors, to_screen};
use crate::app::CadApp;
use cad_math::Vec2;
use cad_sketch::{Entity, EntityId, conic_nurbs, conic_shoulder};
use egui::{Align2, Color32, FontId, Pos2, Stroke};
use serde_json::json;

/// Screen distance within which a press grabs the handle.
const GRAB: f32 = 10.0;

/// Rho stays this far inside (0, 1) while dragging.
const MARGIN: f64 = 0.01;

/// A selected conic: its id, ends, apex and rho.
fn selected(app: &CadApp) -> Option<(EntityId, Vec2, Vec2, Vec2, f64)> {
    let [id] = app.session.selection.sketch_entities.as_slice() else {
        return None;
    };
    let sk = app.sketch_ref()?;
    match sk.entities.get(id)? {
        Entity::Conic {
            start,
            end,
            apex,
            rho,
        } => Some((
            *id,
            sk.point(*start).ok()?,
            sk.point(*end).ok()?,
            sk.point(*apex).ok()?,
            *rho,
        )),
        _ => None,
    }
}

/// The rho the cursor at `uv` asks for: its position along the line from
/// the middle of the chord to the apex.
fn rho_at(s: Vec2, e: Vec2, apex: Vec2, uv: Vec2) -> f64 {
    let mid = (s + e) * 0.5;
    let axis = apex - mid;
    let len2 = axis.length_squared();
    if len2 <= 0.0 {
        return 0.5;
    }
    ((uv - mid).dot(axis) / len2).clamp(MARGIN, 1.0 - MARGIN)
}

/// Press on the handle and drag: the conic follows; the release sets rho.
/// Returns whether the input was taken.
pub(super) fn interact(
    app: &mut CadApp,
    ctx: &egui::Context,
    response: &egui::Response,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) -> bool {
    let Some((id, s, e, apex, rho)) = selected(app) else {
        app.sketch.conic_drag = None;
        return false;
    };
    if response.drag_started_by(egui::PointerButton::Primary) {
        let press = ctx.input(|i| i.pointer.press_origin());
        let at = to_screen(app, frame, conic_shoulder(s, apex, e, rho), rect, ppp);
        if let (Some(press), Some(at)) = (press, at)
            && press.distance(at) <= GRAB
        {
            app.sketch.conic_drag = Some((id, rho));
            return true;
        }
        return false;
    }
    let Some((drag_id, _)) = app.sketch.conic_drag else {
        return false;
    };
    if drag_id != id {
        app.sketch.conic_drag = None;
        return false;
    }
    let live = app
        .sketch
        .hover_uv
        .map(|uv| rho_at(s, e, apex, uv))
        .unwrap_or(rho);
    if response.dragged_by(egui::PointerButton::Primary) {
        app.sketch.conic_drag = Some((id, live));
        return true;
    }
    app.sketch.conic_drag = None;
    if let Err(err) = app.run("sketch.conic_rho", json!({"entity": id.0, "rho": live})) {
        app.sketch.say(err.to_string());
    }
    true
}

const HANDLE: Color32 = Color32::from_rgb(255, 170, 60);

/// Draws the handle of a selected conic, and the conic as it is being
/// dragged.
pub(super) fn draw(app: &CadApp, painter: &egui::Painter, frame: &Frame, rect: Rect, ppp: f32) {
    let Some((id, s, e, apex, rho)) = selected(app) else {
        return;
    };
    let screen = |uv: Vec2| to_screen(app, frame, uv, rect, ppp);
    let rho = match app.sketch.conic_drag {
        Some((d, live)) if d == id => {
            // The conic as it will be.
            if let Some(n) = conic_nurbs(s, apex, e, live) {
                let pts: Vec<Pos2> = (0..=64)
                    .filter_map(|i| {
                        let p = n.eval(i as f64 / 64.0);
                        screen(Vec2::new(p.x, p.y))
                    })
                    .collect();
                painter.add(egui::Shape::line(
                    pts,
                    Stroke::new(2.0, colors::SKETCH_SELECTED),
                ));
            }
            live
        }
        _ => rho,
    };
    let mid = (s + e) * 0.5;
    let shoulder = conic_shoulder(s, apex, e, rho);
    let (Some(m), Some(a), Some(h)) = (screen(mid), screen(apex), screen(shoulder)) else {
        return;
    };
    painter.extend(egui::Shape::dashed_line(
        &[m, a],
        Stroke::new(1.0, HANDLE.gamma_multiply(0.7)),
        4.0,
        3.0,
    ));
    let r = 5.0;
    let diamond = vec![
        h + egui::vec2(0.0, -r),
        h + egui::vec2(r, 0.0),
        h + egui::vec2(0.0, r),
        h + egui::vec2(-r, 0.0),
    ];
    painter.add(egui::Shape::convex_polygon(
        diamond,
        HANDLE,
        Stroke::new(1.0, Color32::from_gray(30)),
    ));
    painter.text(
        h + egui::vec2(8.0, -8.0),
        Align2::LEFT_BOTTOM,
        format!("Rho {rho:.3}"),
        FontId::proportional(12.0),
        HANDLE,
    );
}

//! Spline edits from the right-click menu (the spline context menu):
//! Open/Close Spline Curve, Insert Spline Fit Point (or Control Point),
//! Toggle Curvature Display, Activate/Deactivate Tangent Handle, Change
//! Spline Degree (Degree 3 / Degree 5, also in the palette) and Convert to
//! Control Point / Fit Point Spline, with the click that places an inserted
//! point and the curvature comb.
//!
//! The menu works on the spline that is selected, or on the spline of a
//! selected fit point (a right-click on a fit point selects the point).

use super::menu::{MenuAction, MenuEntry};
use super::{Frame, Rect, colors, to_screen};
use crate::app::CadApp;
use cad_geom::Curve2;
use cad_math::Vec2;
use cad_sketch::{Entity, EntityId};
use egui::{Color32, Pos2, Stroke};
use serde_json::json;
use std::collections::BTreeSet;

/// The spline edit state of sketch mode.
#[derive(Clone, Debug, Default)]
pub struct SplineEdit {
    /// Insert Spline Point is waiting for a click on this spline.
    pub insert: Option<EntityId>,
    /// Splines whose curvature comb is shown.
    pub combs: BTreeSet<EntityId>,
    /// The fit point spline in progress was dragged out of the end of this
    /// line or arc: it is made tangent to it.
    pub tangent_from: Option<EntityId>,
}

/// What the menu acts on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    spline: EntityId,
    fit: bool,
    /// The degree of a control point spline's curve.
    degree: usize,
    /// The selected fit point's index, when a point (or one of its handles)
    /// was picked.
    index: Option<usize>,
    /// Does that fit point have a tangent handle?
    handle: bool,
    /// Does it have a curvature handle?
    curvature: bool,
    /// Was a handle (not the spline or its point) picked?
    on_handle: bool,
}

fn target(app: &CadApp) -> Option<Target> {
    let sel = &app.session.selection.sketch_entities;
    let [one] = sel.as_slice() else {
        return None;
    };
    let sk = app.sketch_ref()?;
    let fit_of = |id: EntityId| match sk.entities.get(&id)? {
        Entity::Spline { fit, .. } => Some(*fit),
        _ => None,
    };
    let degree_of = |id: EntityId| sk.spline_nurbs(id).map_or(0, |n| n.degree);
    let at = |spline: EntityId, index: Option<usize>, on_handle: bool| {
        Some(Target {
            spline,
            fit: fit_of(spline)?,
            degree: degree_of(spline),
            index,
            handle: index.is_some_and(|i| sk.handle_owner_line(spline, i).is_some()),
            curvature: index.is_some_and(|i| sk.curvature_handle(spline, i).is_some()),
            on_handle,
        })
    };
    if fit_of(*one).is_some() {
        return at(*one, None, false);
    }
    // A tangent or curvature handle: the fit point it belongs to.
    if let Some((spline, i)) = sk.handle_owner(*one).or_else(|| sk.curvature_owner(*one)) {
        return at(spline, Some(i), true);
    }
    // A selected point: the spline it is a point of.
    let (spline, index) = sk.entities.keys().find_map(|id| {
        fit_of(*id)?;
        let i = sk.spline_points(*id).iter().position(|p| p == one)?;
        Some((*id, i))
    })?;
    at(spline, Some(index), false)
}

/// The handle entries of a fit point: Activate/Deactivate Tangent Handle
/// and Activate/Deactivate Curvature Handle.
fn handle_entries(t: &Target) -> Vec<MenuEntry> {
    if !t.fit || t.index.is_none() {
        return Vec::new();
    }
    vec![
        MenuEntry::item(
            if t.handle {
                "Deactivate Tangent Handle"
            } else {
                "Activate Tangent Handle"
            },
            "",
            MenuAction::SplineHandle,
        ),
        MenuEntry::item(
            if t.curvature {
                "Deactivate Curvature Handle"
            } else {
                "Activate Curvature Handle"
            },
            "",
            MenuAction::SplineCurvatureHandle,
        ),
    ]
}

/// The menu entries for a spline (or a fit point of one, or one of its
/// handles) under the menu.
pub(super) fn menu_entries(app: &CadApp) -> Vec<MenuEntry> {
    let Some(t) = target(app) else {
        return Vec::new();
    };
    if t.on_handle {
        return handle_entries(&t);
    }
    let mut v = vec![
        MenuEntry::item("Open/Close Spline Curve", "", MenuAction::SplineClose),
        MenuEntry::item(
            if t.fit {
                "Insert Spline Fit Point"
            } else {
                "Insert Spline Control Point"
            },
            "",
            MenuAction::SplineInsert,
        ),
        MenuEntry::item("Toggle Curvature Display", "", MenuAction::SplineCurvature),
    ];
    if !t.fit {
        v.push(MenuEntry::submenu(
            "Change Spline Degree",
            DEGREES
                .iter()
                .map(|&(d, label)| {
                    let mut e = MenuEntry::item(label, "", MenuAction::SplineDegree(d));
                    // The current degree is not offered again.
                    e.enabled = t.degree != d;
                    e
                })
                .collect(),
        ));
    }
    v.push(MenuEntry::item(
        if t.fit {
            "Convert to Control Point Spline"
        } else {
            "Convert to Fit Point Spline"
        },
        "",
        MenuAction::SplineConvert,
    ));
    v.extend(handle_entries(&t));
    v
}

/// The degrees Change Spline Degree offers (3 and 5).
pub const DEGREES: [(usize, &str); 2] = [(3, "Degree 3"), (5, "Degree 5")];

/// The selected control point spline and its degree, for the palette's
/// Change Spline Degree rows.
pub fn selected_control_spline(app: &CadApp) -> Option<(EntityId, usize)> {
    target(app)
        .filter(|t| !t.fit && t.index.is_none())
        .map(|t| (t.spline, t.degree))
}

/// Changes the degree of a control point spline.
pub fn change_degree(app: &mut CadApp, spline: EntityId, degree: usize) {
    if let Err(e) = app.run(
        "sketch.spline_degree",
        json!({"entity": spline.0, "degree": degree}),
    ) {
        app.sketch.say(e.to_string());
    }
}

/// Runs a spline menu action.
pub(super) fn apply(app: &mut CadApp, action: MenuAction) {
    let Some(t) = target(app) else {
        return;
    };
    match action {
        MenuAction::SplineDegree(d) => change_degree(app, t.spline, d),
        MenuAction::SplineConvert => {
            if let Err(e) = app.run(
                "sketch.spline_convert",
                json!({"entity": t.spline.0, "to": if t.fit { "control" } else { "fit" }}),
            ) {
                app.sketch.say(e.to_string());
            }
        }
        MenuAction::SplineClose => {
            if let Err(e) = app.run("sketch.spline_close", json!({"entity": t.spline.0})) {
                app.sketch.say(e.to_string());
            }
        }
        MenuAction::SplineInsert => {
            app.sketch.spline.insert = Some(t.spline);
            app.sketch
                .say("Click on the spline where the point goes (Esc cancels)");
        }
        MenuAction::SplineCurvature => {
            let combs = &mut app.sketch.spline.combs;
            if !combs.remove(&t.spline) {
                combs.insert(t.spline);
            }
        }
        MenuAction::SplineCurvatureHandle => {
            let Some(i) = t.index else {
                return;
            };
            let point = app.sketch_ref().map(|sk| sk.spline_points(t.spline)[i]);
            if let Some(p) = point {
                match app.run(
                    "sketch.spline_curvature_handle",
                    json!({"point": p.0, "entity": t.spline.0, "active": !t.curvature}),
                ) {
                    // The arc is what the user works with next.
                    Ok(r) => {
                        if let Some(a) = r["arc"].as_u64() {
                            app.session.selection.sketch_entities = vec![EntityId(a as u32)];
                            app.session.revision += 1;
                        }
                    }
                    Err(e) => app.sketch.say(e.to_string()),
                }
            }
        }
        MenuAction::SplineHandle => {
            let Some(i) = t.index else {
                return;
            };
            let point = app.sketch_ref().map(|sk| sk.spline_points(t.spline)[i]);
            if let Some(p) = point {
                match app.run(
                    "sketch.spline_handle",
                    json!({"point": p.0, "entity": t.spline.0, "active": !t.handle}),
                ) {
                    // The handle is what the user works with next.
                    Ok(r) => {
                        if let Some(l) = r["handle"].as_u64() {
                            app.session.selection.sketch_entities = vec![EntityId(l as u32)];
                            app.session.revision += 1;
                        }
                    }
                    Err(e) => app.sketch.say(e.to_string()),
                }
            }
        }
        _ => {}
    }
}

/// The point on spline `id` nearest `uv`.
fn foot(app: &CadApp, id: EntityId, uv: Vec2) -> Option<Vec2> {
    let g = app.sketch_ref()?.curve(id)?;
    Some(g.curve.closest_point(uv).1)
}

/// Insert Spline Point takes the next click: the point goes on the spline
/// where it passes nearest. Returns whether the click was taken.
pub(super) fn interact(app: &mut CadApp, response: &egui::Response) -> bool {
    let Some(id) = app.sketch.spline.insert else {
        return false;
    };
    if app
        .sketch_ref()
        .and_then(|sk| sk.entities.get(&id))
        .is_none()
    {
        app.sketch.spline.insert = None;
        return false;
    }
    if !response.clicked() {
        return false;
    }
    let Some(at) = app.sketch.hover_uv.and_then(|uv| foot(app, id, uv)) else {
        return true;
    };
    app.sketch.spline.insert = None;
    match app.run(
        "sketch.spline_insert_point",
        json!({"entity": id.0, "at": [at.x, at.y]}),
    ) {
        Ok(r) => {
            if let Some(p) = r["point"].as_u64() {
                app.session.selection.sketch_entities = vec![EntityId(p as u32)];
                app.session.revision += 1;
            }
        }
        Err(e) => app.sketch.say(e.to_string()),
    }
    true
}

/// Esc cancels a pending insert.
pub(super) fn escape(app: &mut CadApp) -> bool {
    app.sketch.spline.insert.take().is_some()
}

const COMB: Color32 = Color32::from_rgb(190, 90, 200);

/// Draws the curvature combs and, while an insert waits, where the point
/// would go.
pub(super) fn draw(app: &CadApp, painter: &egui::Painter, frame: &Frame, rect: Rect, ppp: f32) {
    let Some(sk) = app.sketch_ref() else {
        return;
    };
    let screen = |uv: Vec2| to_screen(app, frame, uv, rect, ppp);
    for id in &app.sketch.spline.combs {
        let Some(g) = sk.curve(*id) else {
            continue;
        };
        let Curve2::BSpline(n) = &g.curve else {
            continue;
        };
        let iv = g.interval;
        let count = 24 * n.ctrl.len().max(4);
        let samples: Vec<(Vec2, Vec2, f64)> = (0..=count)
            .filter_map(|i| {
                let u = iv.t0 + (iv.t1 - iv.t0) * i as f64 / count as f64;
                let p = n.eval(u);
                let d = n.deriv(u);
                let t = Vec2::new(d.x, d.y).try_normalize()?;
                Some((Vec2::new(p.x, p.y), t.perp(), n.curvature_2d(u)))
            })
            .collect();
        let kmax = samples.iter().map(|s| s.2.abs()).fold(0.0, f64::max);
        let (lo, hi) = samples.iter().fold(
            (Vec2::splat(f64::MAX), Vec2::splat(f64::MIN)),
            |(lo, hi), s| (lo.min(s.0), hi.max(s.0)),
        );
        let size = (hi - lo).length();
        if kmax <= 1e-12 || size <= 0.0 {
            continue;
        }
        // The longest hair is a quarter of the curve's size; hairs stand on
        // the outside of the bend.
        let scale = 0.25 * size / kmax;
        let stroke = Stroke::new(1.0, COMB.gamma_multiply(0.7));
        let mut tips: Vec<Pos2> = Vec::with_capacity(samples.len());
        for (p, nrm, k) in &samples {
            let tip = *p - *nrm * (*k * scale);
            if let (Some(a), Some(b)) = (screen(*p), screen(tip)) {
                painter.line_segment([a, b], stroke);
                tips.push(b);
            }
        }
        painter.add(egui::Shape::line(tips, Stroke::new(1.5, COMB)));
    }
    if let Some(id) = app.sketch.spline.insert
        && let Some(uv) = app.sketch.hover_uv
        && let Some(at) = foot(app, id, uv)
        && let Some(p) = screen(at)
    {
        painter.circle(
            p,
            4.0,
            Color32::from_gray(30),
            Stroke::new(2.0, colors::SKETCH_HOVER),
        );
    }
}

/// Screen distance within which a drag starts on an end point.
const GRAB: f32 = 10.0;

/// The fit point spline tool dragged out of the end of a line or arc
/// (the spline starts tangent to it): the press places the first
/// fit point on the end, the release the second, and the spline is made
/// tangent to the curve when it is finished. Returns whether the frame's
/// input was taken.
pub(super) fn drag_out(
    app: &mut CadApp,
    ctx: &egui::Context,
    response: &egui::Response,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) -> bool {
    use super::{SketchTool, SplineMode};
    if app.sketch.tool != SketchTool::Spline(SplineMode::FitPoint) {
        return false;
    }
    if response.drag_started_by(egui::PointerButton::Primary) && app.sketch.points.is_empty() {
        let Some(press) = ctx.input(|i| i.pointer.press_origin()) else {
            return false;
        };
        let Some(sk) = app.sketch_ref() else {
            return false;
        };
        // The nearest end of a line or arc under the press.
        let hit = sk
            .entities
            .iter()
            .filter(|(_, e)| matches!(e, Entity::Point { .. }))
            .filter_map(|(id, _)| {
                let at = sk.point(*id).ok()?;
                let d = to_screen(app, frame, at, rect, ppp)?.distance(press);
                let (curve, _) = crate::sketch_commit::tangent_start(sk, *id)?;
                (d <= GRAB).then_some((d, *id, at, curve))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, point, at, curve)) = hit else {
            return false;
        };
        app.sketch.points.push(at);
        app.sketch.snapped.push(crate::sketch_snap::Snap {
            kind: Some(crate::sketch_snap::SnapKind::EndPoint),
            point: Some(point),
            ..crate::sketch_snap::Snap::free(at)
        });
        app.sketch.spline.tangent_from = Some(curve);
        return true;
    }
    if app.sketch.spline.tangent_from.is_some() && app.sketch.points.len() == 1 {
        if response.drag_stopped_by(egui::PointerButton::Primary) {
            // The release is the second fit point.
            super::advance(app);
            return true;
        }
        return response.dragged_by(egui::PointerButton::Primary);
    }
    false
}

/// After a spline dragged out of a curve was made: the Tangent constraint.
pub(super) fn tie_tangent(app: &mut CadApp, from: Option<EntityId>, made: &[EntityId]) {
    let Some(curve) = from else {
        return;
    };
    let Some(spline) = made.iter().copied().find(|id| {
        app.sketch_ref()
            .and_then(|sk| sk.entities.get(id))
            .is_some_and(|e| matches!(e, Entity::Spline { .. }))
    }) else {
        return;
    };
    if let Err(e) = app.run(
        "sketch.constrain",
        json!({"kind": "tangent", "entities": [curve.0, spline.0]}),
    ) {
        app.sketch.say(e.to_string());
    }
}

//! The manipulators in the real application, headless (MAN-xx in
//! `docs/behaviour/solid-modify-construct.md`): each tool's dialog
//! shows its handles where `feature.handles` puts them; a handle found
//! through the manipulator's own projection and dragged as a hand drags it
//! changes the dialog's field, the preview and, on OK, the feature; typing
//! moves the handle; Esc puts the value back; a drag is one undo step;
//! Shift snaps; a press on a handle is not a pick.

use super::*;
use crate::dialogs::{Dialog, created_dialog, run_named};
use crate::headless::{Headless, new_app};
use crate::selection_tests::{hand_click, hand_drag, left, pass};
use cad_api::{EdgeRef, FaceRef};
use cad_doc::{BodyId, FeatureKind};
use egui::{Event, Modifiers};

struct S {
    h: Headless,
    app: CadApp,
    /// The 30 × 20 × 10 box at the origin.
    bx: BodyId,
}

fn body_of(r: &serde_json::Value) -> BodyId {
    cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap()
}

/// A 30 × 20 × 10 box at the origin and a sketch on XY with a 20 × 10
/// rectangle at (40, 0), in the home view.
fn scene() -> S {
    scene_at(1.0)
}

/// [`scene`] at `ppp` pixels per point.
fn scene_at(ppp: f32) -> S {
    scene_in(new_app(ppp))
}

/// [`scene`] in a wide window: the dialogs at the right leave the model's
/// handles uncovered whatever the panels take.
fn wide_scene() -> S {
    scene_in(crate::headless::app(egui::vec2(1920.0, 1080.0), 1.0))
}

fn scene_in((mut h, mut app): (Headless, CadApp)) -> S {
    let bx = body_of(
        &app.run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": [30, 20, 10]}),
        )
        .unwrap(),
    );
    app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    app.run(
        "sketch.rectangle",
        json!({"corner1": [40, 0], "corner2": [60, 10]}),
    )
    .unwrap();
    app.run("sketch.finish", json!({})).unwrap();
    app.session.selection.clear();
    h.settle(&mut app, 3);
    app.camera
        .set_standard_view(crate::camera::StandardView::Iso);
    app.fit_view();
    h.settle(&mut app, 3);
    S { h, app, bx }
}

fn sketch_id(s: &S) -> FeatureId {
    s.app
        .session
        .document
        .features()
        .iter()
        .find(|f| matches!(f.kind, FeatureKind::Sketch(_)))
        .unwrap()
        .id
}

/// The open dialog's feature.
fn dialog_feature(s: &S) -> FeatureId {
    match &s.app.dialog {
        Some(Dialog::FeatureEdit { id, .. }) => *id,
        _ => panic!("no feature dialog ({})", s.app.status),
    }
}

/// The text of the open dialog's field `key`.
fn field(s: &S, key: &str) -> String {
    match &s.app.dialog {
        Some(Dialog::FeatureEdit { fields, .. }) => fields
            .iter()
            .find(|f| f.key == key)
            .map(|f| f.value.clone())
            .unwrap_or_else(|| panic!("no field {key}")),
        _ => panic!("no feature dialog ({})", s.app.status),
    }
}

/// A length or angle expression's value (mm, degrees).
fn value(s: &S, text: &str) -> f64 {
    let env = cad_doc::expr::map_env(s.app.session.document.parameter_values());
    let v = cad_doc::eval_expr(text, &env).unwrap_or_else(|e| panic!("{text}: {e}"));
    match v.unit {
        Unit::Angle => v.value.to_degrees(),
        _ => v.value,
    }
}

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn two_length_fillet_drag_changes_one_contact_and_flip_swaps_the_handles() {
    let mut s = scene();
    let body = s.app.session.document.body(s.bx).unwrap();
    let edge = body
        .edges
        .iter()
        .find(|(_, e)| {
            e.curve
                .eval(e.interval.mid())
                .distance(DVec3::new(0.0, 0.0, 5.0))
                < body.tol.linear
        })
        .unwrap()
        .1
        .name;
    let edge = format!(
        "{}/{}",
        cad_api::body_id_to_string(s.bx),
        cad_api::name_to_string(edge)
    );
    created_dialog(
        &mut s.app,
        "model.fillet",
        json!({"edges": [edge], "radius": "3 mm", "length2": "2 mm"}),
    );
    let id = dialog_feature(&s);
    assert_eq!(keys(&mut s), vec!["radius", "length2"]);
    let shown = s.h.app_texts_with(&mut s.app, vec![]);
    for label in ["Length 1", "Length 2", "Flip"] {
        assert!(shown.iter().any(|t| t.text == label), "missing {label}");
    }
    let v = volume(&s, s.bx);
    let depth = s.app.session.document.undo_depth();
    drag(&mut s, "length2", None, 0, 1.0, Modifiers::NONE);
    assert!(near(value(&s, &field(&s, "length2")), 3.0, 0.01));
    assert!(near(value(&s, &field(&s, "radius")), 3.0, 1e-9));
    assert!(volume(&s, s.bx) < v);
    assert_eq!(s.app.session.document.undo_depth(), depth + 1);
    let axis = handle(&s, "radius").axis;
    s.app
        .run(
            "feature.edit",
            json!({"id": id.0, "changes": {"flip": true}}),
        )
        .unwrap();
    s.h.settle(&mut s.app, 3);
    assert!(handle(&s, "length2").axis.distance(axis) < 1e-9);
    let dialog = s.app.dialog.take().unwrap();
    dialog.cancel(&mut s.app);
}

#[test]
fn oversized_blend_drag_caps_the_preview_and_field_without_an_error() {
    let mut s = scene();
    let r = s
        .app
        .run(
            "model.cylinder",
            json!({"base": [-30,-20,0], "radius": 5, "height": 30}),
        )
        .unwrap();
    let cylinder = body_of(&r);
    let body = s.app.session.document.body(cylinder).unwrap();
    let name = body
        .edges
        .iter()
        .find(|(_, e)| {
            matches!(e.curve, cad_geom::Curve3::Circle(_))
                && (e.curve.eval(e.interval.mid()).z - 30.0).abs() < body.tol.linear
        })
        .unwrap()
        .1
        .name;
    let edge = format!(
        "{}/{}",
        cad_api::body_id_to_string(cylinder),
        cad_api::name_to_string(name)
    );
    s.app.fit_view();
    created_dialog(
        &mut s.app,
        "model.fillet",
        json!({"edges": [edge], "radius": 1}),
    );
    s.h.settle(&mut s.app, 3);
    let id = dialog_feature(&s);
    let depth = s.app.session.document.undo_depth();
    let k = handle(&s, "radius");
    drag(&mut s, "radius", None, 0, 30.0 * k.scale, Modifiers::NONE);
    assert_ne!(
        s.app.session.document.status(id),
        cad_doc::FeatureStatus::Error
    );
    assert!(matches!(
        &s.app.dialog,
        Some(Dialog::FeatureEdit { error: None, .. })
    ));
    assert!(
        value(&s, &field(&s, "radius")) > 4.9 && value(&s, &field(&s, "radius")) <= 5.01,
        "{}",
        field(&s, "radius")
    );
    let body = s.app.session.document.body(cylinder).unwrap();
    assert!(cad_brep::validate(body).is_empty());
    assert!(body.shells.iter().all(|(_, sh)| sh.closed));
    assert!(volume(&s, cylinder) > 0.0);
    assert_eq!(
        s.app.session.document.undo_depth(),
        depth + 1,
        "one undo step per drag"
    );
    // Turning deformation on restores the requested size in the field,
    // rather than leaving the displayed cap as the curve's size.
    let feature = s.app.session.document.feature(id).unwrap();
    let requested = match &feature.kind {
        FeatureKind::Blend(cad_doc::BlendFeature {
            kind: cad_doc::BlendKind::Fillet { radius, .. },
            ..
        }) => value(&s, radius),
        _ => panic!("not a fillet"),
    };
    let tick = crate::ui::marked(&s.h.ctx, ("field", "deform_beyond_limit")).unwrap();
    crate::selection_tests::click_with(&mut s.h, &mut s.app, tick.center(), Modifiers::NONE);
    assert!(near(value(&s, &field(&s, "radius")), requested, 0.01));
}

#[test]
fn deforming_blend_drag_keeps_changing_the_curve_past_the_contact_limit() {
    let mut s = scene();
    let edge = crate::selection_tests::edge_str(edge_at(&s, TOP_FRONT_EDGE));
    created_dialog(
        &mut s.app,
        "model.fillet",
        json!({"edges": [edge], "radius": 1, "deform_beyond_limit": true}),
    );
    s.h.settle(&mut s.app, 3);
    let id = dialog_feature(&s);
    let k = handle(&s, "radius");
    drag(&mut s, "radius", None, 0, 20.0 * k.scale, Modifiers::NONE);
    let metrics = &s.app.session.document.result(id).unwrap().metrics;
    assert!(
        metrics
            .iter()
            .any(|(k, v)| k == "blend_deformed" && *v == 1.0),
        "{metrics:?}"
    );
    assert!(value(&s, &field(&s, "radius")) > 10.0);
    let before = volume(&s, s.bx);
    let k = handle(&s, "radius");
    drag(&mut s, "radius", None, 0, 10.0 * k.scale, Modifiers::NONE);
    assert!(volume(&s, s.bx) < before);
    assert!(matches!(
        &s.app.dialog,
        Some(Dialog::FeatureEdit { error: None, .. })
    ));
}

fn volume(s: &S, b: BodyId) -> f64 {
    let body = s.app.session.document.body(b).unwrap();
    cad_brep::mass_props(&cad_brep::tessellate(body, &cad_geom::TessTol::fine())).volume
}

/// The keys of the open dialog's handles, in order.
fn keys(s: &mut S) -> Vec<&'static str> {
    s.h.settle(&mut s.app, 2);
    s.app.manipulator.handles.iter().map(|h| h.key).collect()
}

/// Drags the `n`-th handle of `key` (`component`) by `delta` along its axis
/// (radians round an arc) as a hand does, `keys` held.
fn drag(s: &mut S, key: &str, component: Option<usize>, n: usize, delta: f64, keys: Modifiers) {
    // The layout settles first (a selection can narrow the viewport).
    s.h.settle(&mut s.app, 30);
    let from = grip(&s.app, key, component, n)
        .unwrap_or_else(|| panic!("no {key} handle on the screen ({})", s.app.status));
    let to = grip_moved(&s.app, key, component, n, delta).expect("on the screen");
    assert!(
        s.app.viewport_rect.contains(from) && s.app.viewport_rect.contains(to),
        "{from:?} → {to:?} outside {:?}",
        s.app.viewport_rect
    );
    hand_drag(&mut s.h, &mut s.app, from, to, 8, keys);
}

/// The handle of `key`.
fn handle(s: &S, key: &str) -> FeatureHandle {
    s.app
        .manipulator
        .handles
        .iter()
        .find(|h| h.key == key)
        .cloned()
        .unwrap_or_else(|| panic!("no {key} handle"))
}

fn key_press(s: &mut S, k: egui::Key, modifiers: Modifiers) {
    let ev = |pressed| Event::Key {
        key: k,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    pass(&mut s.h, &mut s.app, vec![ev(true)]);
    pass(&mut s.h, &mut s.app, vec![ev(false)]);
}

/// Clicks the dialog's OK button.
fn ok(s: &mut S) {
    s.h.settle(&mut s.app, 3);
    let at =
        s.h.app_texts_with(&mut s.app, vec![])
            .iter()
            .find(|t| t.text == "OK")
            .map(|t| t.rect.center())
            .expect("an OK button");
    hand_click(
        &mut s.h,
        &mut s.app,
        at,
        egui::Vec2::ZERO,
        1,
        Modifiers::NONE,
    );
    assert!(s.app.dialog.is_none(), "OK closes the dialog");
}

/// Types `text` into the dialog's field `key`: click it, select all, type,
/// Enter applies it.
fn type_into(s: &mut S, key: &'static str, text: &str) {
    s.h.settle(&mut s.app, 3);
    let r = crate::ui::marked(&s.h.ctx, ("field", key))
        .unwrap_or_else(|| panic!("no field '{key}' in the dialog"));
    hand_click(
        &mut s.h,
        &mut s.app,
        r.center(),
        egui::Vec2::ZERO,
        1,
        Modifiers::NONE,
    );
    key_press(s, egui::Key::A, Modifiers::COMMAND);
    pass(&mut s.h, &mut s.app, vec![Event::Text(text.into())]);
    key_press(s, egui::Key::Enter, Modifiers::NONE);
    s.h.settle(&mut s.app, 3);
}

/// Opens Extrude on the scene's sketch (one profile, picked at once).
fn extrude(s: &mut S) -> FeatureId {
    let sk = sketch_id(s);
    s.app.session.selection.clear();
    s.app.session.selection.features = vec![sk];
    s.app.start_extrude();
    s.h.settle(&mut s.app, 3);
    // The view takes the new body in.
    s.app.fit_view();
    s.h.settle(&mut s.app, 3);
    let id = dialog_feature(s);
    assert_eq!(field(s, "distance"), "10");
    id
}

fn extruded_body(s: &S, id: FeatureId) -> BodyId {
    let r = s.app.session.document.result(id).unwrap();
    r.created[0].0
}

fn edge_at(s: &S, p: DVec3) -> EdgeRef {
    let b = s.app.session.document.body(s.bx).unwrap();
    let (_, e) = b
        .edges
        .iter()
        .min_by(|(_, a), (_, c)| {
            let d = |e: &cad_brep::Edge| e.curve.eval(e.interval.mid()).distance(p);
            d(a).total_cmp(&d(c))
        })
        .unwrap();
    EdgeRef {
        body: s.bx,
        name: e.name,
    }
}

fn face_at(s: &S, p: DVec3) -> FaceRef {
    let b = s.app.session.document.body(s.bx).unwrap();
    let (_, f) = b
        .faces
        .iter()
        .find(|(_, f)| f.surface.distance(p) < 1e-9)
        .unwrap();
    FaceRef {
        body: s.bx,
        name: f.name,
    }
}

fn face_str(f: FaceRef) -> String {
    format!(
        "{}/{}",
        cad_api::body_id_to_string(f.body),
        cad_api::name_to_string(f.name)
    )
}

const TOP: DVec3 = DVec3::new(15.0, 10.0, 10.0);
const FRONT: DVec3 = DVec3::new(15.0, 0.0, 5.0);
const TOP_FRONT_EDGE: DVec3 = DVec3::new(15.0, 0.0, 10.0);

#[test]
fn man_1_the_extrude_arrow_drags_the_distance_live_and_ok_commits_it() {
    let mut s = scene();
    let id = extrude(&mut s);
    let body = extruded_body(&s, id);
    assert!(near(volume(&s, body), 20.0 * 10.0 * 10.0, 1e-6));
    // The arrow stands on the extrusion's top, at the profile's middle.
    s.h.settle(&mut s.app, 2);
    let h = handle(&s, "distance");
    assert_eq!(h.kind, HandleKind::Arrow);
    assert!(h.grip(0.0).distance(DVec3::new(50.0, 5.0, 10.0)) < 1e-9);
    // Halfway through a drag of +5 mm the field and the preview follow.
    s.h.settle(&mut s.app, 30);
    let from = grip(&s.app, "distance", None, 0).unwrap();
    let to = grip_moved(&s.app, "distance", None, 0, 5.0).unwrap();
    pass(&mut s.h, &mut s.app, vec![Event::PointerMoved(from)]);
    pass(
        &mut s.h,
        &mut s.app,
        vec![left(from, true, Modifiers::NONE)],
    );
    for k in 1..=4 {
        let at = from + (to - from) * (k as f32 / 8.0);
        pass(&mut s.h, &mut s.app, vec![Event::PointerMoved(at)]);
    }
    // (Halfway on the screen, not quite halfway in depth.)
    let mid = value(&s, &field(&s, "distance"));
    assert!(near(mid, 12.5, 0.2), "halfway: {mid}");
    assert!(
        field(&s, "distance").ends_with(" mm"),
        "{}",
        field(&s, "distance")
    );
    assert!(
        near(volume(&s, body), 200.0 * mid, 1e-3),
        "the preview follows"
    );
    assert!(s.app.manipulator.drag.is_some());
    for k in 5..=8 {
        let at = from + (to - from) * (k as f32 / 8.0);
        pass(&mut s.h, &mut s.app, vec![Event::PointerMoved(at)]);
    }
    pass(&mut s.h, &mut s.app, vec![left(to, false, Modifiers::NONE)]);
    s.h.settle(&mut s.app, 2);
    assert!(s.app.manipulator.drag.is_none());
    let d = value(&s, &field(&s, "distance"));
    assert!(near(d, 15.0, 0.01), "{d}");
    // OK: the feature keeps it.
    ok(&mut s);
    let Some(FeatureKind::Extrude(e)) = s.app.session.document.feature(id).map(|f| f.kind.clone())
    else {
        panic!("not an extrude")
    };
    assert!(near(value(&s, &e.distance), 15.0, 0.01), "{}", e.distance);
    assert!(near(volume(&s, body), 200.0 * value(&s, &e.distance), 1e-3));
    assert!(
        s.app.manipulator.handles.is_empty(),
        "OK takes the handles away"
    );
}

#[test]
fn man_2_the_extrude_arrow_goes_negative_through_zero_and_symmetric_has_two() {
    let mut s = scene();
    let id = extrude(&mut s);
    let body = extruded_body(&s, id);
    drag(&mut s, "distance", None, 0, -13.0, Modifiers::NONE);
    let d = value(&s, &field(&s, "distance"));
    assert!(near(d, -3.0, 0.01), "{d}");
    let bb = s.app.session.document.body(body).unwrap().bbox();
    assert!(
        near(bb.min.z, -3.0, 0.01) && near(bb.max.z, 0.0, 1e-6),
        "{bb:?}"
    );
    // Symmetric: an arrow each way at half the distance; dragging the lower
    // one down by 2 mm makes the whole distance 4 mm longer.
    s.app
        .run(
            "feature.edit",
            json!({"id": id.0, "changes": {"distance": "10", "direction": "symmetric"}}),
        )
        .unwrap();
    if let Some(Dialog::FeatureEdit { fields, .. }) = &mut s.app.dialog {
        for f in fields.iter_mut().filter(|f| f.key == "distance") {
            f.value = "10".into();
        }
    }
    assert_eq!(keys(&mut s), ["distance", "distance"]);
    drag(&mut s, "distance", None, 1, 2.0, Modifiers::NONE);
    let d = value(&s, &field(&s, "distance"));
    assert!(near(d, 14.0, 0.02), "{d}");
    let bb = s.app.session.document.body(body).unwrap().bbox();
    assert!(
        near(bb.min.z, -7.0, 0.02) && near(bb.max.z, 7.0, 0.02),
        "{bb:?}"
    );
}

#[test]
fn man_3_typing_a_value_moves_the_handle() {
    let mut s = scene();
    extrude(&mut s);
    s.h.settle(&mut s.app, 3);
    let before = grip(&s.app, "distance", None, 0).unwrap();
    type_into(&mut s, "distance", "25");
    assert!(near(value(&s, &field(&s, "distance")), 25.0, 1e-9));
    let h = handle(&s, "distance");
    assert!(near(h.value, 25.0, 1e-9), "{h:?}");
    assert!(h.grip(0.0).distance(DVec3::new(50.0, 5.0, 25.0)) < 1e-9);
    let after = grip(&s.app, "distance", None, 0).unwrap();
    let (rect, ppp) = view(&s.app);
    let want = to_screen(&s.app, DVec3::new(50.0, 5.0, 25.0), rect, ppp).unwrap();
    assert!(after.distance(want) < 0.5, "{after:?} vs {want:?}");
    assert!(after.distance(before) > 5.0, "the handle moved");
}

#[test]
fn man_4_esc_during_a_drag_puts_the_value_back_and_leaves_no_step() {
    let mut s = scene();
    let id = extrude(&mut s);
    let body = extruded_body(&s, id);
    let depth = s.app.session.document.undo_depth();
    s.h.settle(&mut s.app, 30);
    let from = grip(&s.app, "distance", None, 0).unwrap();
    let to = grip_moved(&s.app, "distance", None, 0, 6.0).unwrap();
    pass(&mut s.h, &mut s.app, vec![Event::PointerMoved(from)]);
    pass(
        &mut s.h,
        &mut s.app,
        vec![left(from, true, Modifiers::NONE)],
    );
    for k in 1..=6 {
        let at = from + (to - from) * (k as f32 / 6.0);
        pass(&mut s.h, &mut s.app, vec![Event::PointerMoved(at)]);
    }
    assert!(near(value(&s, &field(&s, "distance")), 16.0, 0.01));
    assert!(s.app.session.document.undo_depth() > depth);
    key_press(&mut s, egui::Key::Escape, Modifiers::NONE);
    assert_eq!(field(&s, "distance"), "10", "the field is put back");
    assert_eq!(s.app.session.document.undo_depth(), depth, "no step left");
    assert!(
        near(volume(&s, body), 2000.0, 1e-6),
        "the preview is put back"
    );
    assert!(
        s.app.dialog.is_some(),
        "Esc on a drag leaves the dialog open"
    );
    // The rest of the press does nothing.
    let further = to + (to - from);
    pass(&mut s.h, &mut s.app, vec![Event::PointerMoved(further)]);
    pass(
        &mut s.h,
        &mut s.app,
        vec![left(further, false, Modifiers::NONE)],
    );
    s.h.settle(&mut s.app, 2);
    assert_eq!(field(&s, "distance"), "10");
    assert_eq!(s.app.session.document.undo_depth(), depth);
    assert!(s.app.dialog.is_some());
}

#[test]
fn man_5_a_handle_drag_is_one_undo_step() {
    let mut s = scene();
    let id = extrude(&mut s);
    ok(&mut s);
    // Edit Feature on the extrude: a drag of many small edits is one step,
    // and OK keeps it one; one undo brings the old distance back.
    s.app.dialog = Some(Dialog::feature_edit(&s.app.session, id, false));
    let depth = s.app.session.document.undo_depth();
    drag(&mut s, "distance", None, 0, 4.0, Modifiers::NONE);
    assert!(near(value(&s, &field(&s, "distance")), 14.0, 0.01));
    assert_eq!(s.app.session.document.undo_depth(), depth + 1);
    ok(&mut s);
    assert_eq!(s.app.session.document.undo_depth(), depth + 1);
    s.app.run("document.undo", json!({})).unwrap();
    let Some(FeatureKind::Extrude(e)) = s.app.session.document.feature(id).map(|f| f.kind.clone())
    else {
        panic!("not an extrude")
    };
    assert!(near(value(&s, &e.distance), 10.0, 1e-9), "{}", e.distance);
}

#[test]
fn man_6_shift_snaps_a_distance_to_the_grid_and_an_angle_to_five_degrees() {
    let mut s = scene();
    extrude(&mut s);
    let step = s.app.grid_step();
    drag(&mut s, "distance", None, 0, 7.3, Modifiers::SHIFT);
    let d = value(&s, &field(&s, "distance"));
    let k = d / step;
    assert!(near(k, k.round(), 1e-6), "{d} is not a multiple of {step}");
    assert!((d - 17.3).abs() <= step / 2.0 + 1e-6, "{d}");
    ok(&mut s);
    // Move's rotation, 47° with Shift: 45°.
    s.app.session.selection.clear();
    s.app.session.selection.bodies = vec![s.bx];
    run_named(&mut s.app, "model.move");
    s.h.settle(&mut s.app, 3);
    drag(
        &mut s,
        "angle",
        None,
        0,
        47f64.to_radians(),
        Modifiers::SHIFT,
    );
    let a = value(&s, &field(&s, "angle"));
    assert!(near(a, 45.0, 1e-6), "{a}");
}

#[test]
fn man_7_the_fillet_knob_rides_on_the_round_and_drags_the_radius() {
    let mut s = scene();
    let e = edge_at(&s, TOP_FRONT_EDGE);
    s.app.session.selection.clear();
    s.app.session.selection.edges = vec![e];
    run_named(&mut s.app, "model.fillet");
    s.h.settle(&mut s.app, 3);
    let id = dialog_feature(&s);
    assert_eq!(keys(&mut s), ["radius"]);
    let k = handle(&s, "radius");
    assert_eq!(k.kind, HandleKind::Knob);
    assert!(k.origin.distance(TOP_FRONT_EDGE) < 1e-9, "{k:?}");
    let held = |s: &S| match s.app.session.document.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::Blend(b)) => b.edges.len(),
        _ => 0,
    };
    // Pulled 3 mm of radius across the edge.
    drag(&mut s, "radius", None, 0, 3.0 * k.scale, Modifiers::NONE);
    let r = value(&s, &field(&s, "radius"));
    assert!(near(r, 4.0, 0.01), "{r}");
    ok(&mut s);
    let body = s.app.session.document.body(s.bx).unwrap();
    let round = body
        .faces
        .iter()
        .find_map(|(_, f)| match &f.surface {
            cad_geom::Surface::Cylinder(c) => Some(c.radius),
            _ => None,
        })
        .expect("the round");
    assert!(near(round, r, 1e-9), "{round}");
    assert_eq!(held(&s), 1);
}

#[test]
fn man_8_offset_plane_hole_and_move() {
    // Offset Plane: the arrow on the plane, along its normal.
    let mut s = scene();
    created_dialog(
        &mut s.app,
        "model.plane_offset",
        json!({"base": "XY", "distance": "5 mm"}),
    );
    let id = dialog_feature(&s);
    assert_eq!(keys(&mut s), ["distance"]);
    drag(&mut s, "distance", None, 0, 7.0, Modifiers::NONE);
    assert!(near(value(&s, &field(&s, "distance")), 12.0, 0.01));
    ok(&mut s);
    let plane = s.app.session.document.plane_of(id).unwrap();
    assert!(near(plane.origin.z, 12.0, 0.01), "{plane:?}");
    // Hole on the top: the depth along its axis, the diameter on its rim.
    let top = face_str(face_at(&s, TOP));
    created_dialog(
        &mut s.app,
        "model.hole",
        json!({"face": top, "points": [[10, 10, 10]], "diameter": "5 mm", "depth": "4 mm"}),
    );
    let id = dialog_feature(&s);
    assert_eq!(keys(&mut s), ["diameter", "depth"]);
    drag(&mut s, "depth", None, 0, 3.0, Modifiers::NONE);
    assert!(near(value(&s, &field(&s, "depth")), 7.0, 0.01));
    // The knob is on the rim: 1 mm out is 2 mm of diameter.
    drag(&mut s, "diameter", None, 0, 1.0, Modifiers::NONE);
    assert!(near(value(&s, &field(&s, "diameter")), 7.0, 0.01));
    ok(&mut s);
    let Some(FeatureKind::Hole(h)) = s.app.session.document.feature(id).map(|f| f.kind.clone())
    else {
        panic!("not a hole")
    };
    assert!(near(value(&s, h.depth.as_deref().unwrap()), 7.0, 0.01));
    assert!(near(value(&s, &h.diameter), 7.0, 0.01));
    // Move: the triad's X arrow moves the box 12 mm.
    s.app.session.selection.clear();
    s.app.session.selection.bodies = vec![s.bx];
    let before = s.app.session.document.body(s.bx).unwrap().bbox();
    run_named(&mut s.app, "model.move");
    s.h.settle(&mut s.app, 3);
    let id = dialog_feature(&s);
    assert_eq!(
        keys(&mut s),
        ["translation", "translation", "translation", "angle"]
    );
    drag(&mut s, "translation", Some(0), 0, 12.0, Modifiers::NONE);
    let parts: Vec<String> = field(&s, "translation")
        .split(',')
        .map(|t| t.trim().to_string())
        .collect();
    assert!(near(value(&s, &parts[0]), 12.0, 0.01), "{parts:?}");
    assert!(near(value(&s, &parts[1]), 0.0, 1e-9), "{parts:?}");
    ok(&mut s);
    let Some(FeatureKind::Transform(cad_doc::TransformFeature::Move { translation, .. })) =
        s.app.session.document.feature(id).map(|f| f.kind.clone())
    else {
        panic!("not a move")
    };
    assert!(
        near(translation.x, 12.0, 0.01) && translation.y == 0.0,
        "{translation:?}"
    );
    let after = s.app.session.document.body(s.bx).unwrap().bbox();
    assert!(near(after.min.x - before.min.x, 12.0, 0.01), "{after:?}");
}

#[test]
fn man_9_every_tool_dialog_shows_its_handles_and_loses_them_on_cancel() {
    let mut s = wide_scene();
    let top = face_at(&s, TOP);
    let front = face_at(&s, FRONT);
    let edge = edge_at(&s, TOP_FRONT_EDGE);
    let open = |s: &mut S, what: &str, keys_wanted: &[&str]| {
        s.h.settle(&mut s.app, 3);
        // The view takes the preview in (a pattern's copies).
        s.app.fit_view();
        s.h.settle(&mut s.app, 3);
        assert!(
            matches!(s.app.dialog, Some(Dialog::FeatureEdit { .. })),
            "{what}: no dialog ({})",
            s.app.status
        );
        assert_eq!(keys(s), keys_wanted, "{what}");
        for (i, h) in s.app.manipulator.handles.clone().iter().enumerate() {
            let n = s.app.manipulator.handles[..i]
                .iter()
                .filter(|o| o.key == h.key && o.component == h.component)
                .count();
            let g = grip(&s.app, h.key, h.component, n);
            assert!(
                g.is_some_and(|g| s.app.viewport_rect.contains(g)),
                "{what}: {} is not on the screen",
                h.key
            );
        }
    };
    let cancel = |s: &mut S, what: &str| {
        let d = s.app.dialog.take().unwrap();
        d.cancel(&mut s.app);
        s.h.settle(&mut s.app, 2);
        assert!(s.app.manipulator.handles.is_empty(), "{what}: handles left");
    };
    let select = |s: &mut S, faces: Vec<FaceRef>, edges: Vec<EdgeRef>, bodies: Vec<BodyId>| {
        let sel = &mut s.app.session.selection;
        sel.clear();
        sel.faces = faces;
        sel.edges = edges;
        sel.bodies = bodies;
    };
    // Extrude.
    extrude(&mut s);
    open(&mut s, "Extrude", &["distance"]);
    cancel(&mut s, "Extrude");
    // Press Pull on a face (Offset Face) and Offset Face.
    for tool in ["model.press_pull", "model.offset_face"] {
        select(&mut s, vec![top], vec![], vec![]);
        run_named(&mut s.app, tool);
        open(&mut s, tool, &["distance"]);
        drag(&mut s, "distance", None, 0, 2.0, Modifiers::NONE);
        assert!(near(value(&s, &field(&s, "distance")), 3.0, 0.01), "{tool}");
        cancel(&mut s, tool);
    }
    // Fillet and Chamfer (equal, then two distances: two arrows).
    select(&mut s, vec![], vec![edge], vec![]);
    run_named(&mut s.app, "model.fillet");
    open(&mut s, "Fillet", &["radius"]);
    cancel(&mut s, "Fillet");
    select(&mut s, vec![], vec![edge], vec![]);
    run_named(&mut s.app, "model.chamfer");
    open(&mut s, "Chamfer", &["distance"]);
    let id = dialog_feature(&s);
    s.app
        .run(
            "feature.edit",
            json!({"id": id.0, "changes": {"type": "two_distances", "distance2": "2 mm"}}),
        )
        .unwrap();
    open(&mut s, "Chamfer, two distances", &["distance", "distance2"]);
    drag(&mut s, "distance2", None, 0, 1.0, Modifiers::NONE);
    assert!(near(value(&s, &field(&s, "distance2")), 3.0, 0.01));
    assert!(near(value(&s, &field(&s, "distance")), 1.0, 1e-9));
    cancel(&mut s, "Chamfer");
    // Shell (into the body) and Draft (an arc).
    select(&mut s, vec![top], vec![], vec![]);
    run_named(&mut s.app, "model.shell");
    open(&mut s, "Shell", &["thickness"]);
    drag(&mut s, "thickness", None, 0, 1.0, Modifiers::NONE);
    assert!(near(value(&s, &field(&s, "thickness")), 2.0, 0.01));
    cancel(&mut s, "Shell");
    select(&mut s, vec![front], vec![], vec![]);
    run_named(&mut s.app, "model.draft");
    open(&mut s, "Draft", &["angle"]);
    drag(
        &mut s,
        "angle",
        None,
        0,
        12f64.to_radians(),
        Modifiers::NONE,
    );
    assert!(
        near(value(&s, &field(&s, "angle")), 15.0, 0.05),
        "{}",
        field(&s, "angle")
    );
    cancel(&mut s, "Draft");
    // Hole.
    created_dialog(
        &mut s.app,
        "model.hole",
        json!({"face": face_str(top), "points": [[10, 10, 10]], "diameter": "5 mm", "depth": "4 mm"}),
    );
    open(&mut s, "Hole", &["diameter", "depth"]);
    cancel(&mut s, "Hole");
    // Revolve the sketch's rectangle about the line x = 35 of its plane:
    // dragged back a quarter turn.
    let sk = sketch_id(&s).0;
    created_dialog(
        &mut s.app,
        "model.revolve",
        json!({"sketch": sk, "axis_origin": [35, 0], "axis_dir": [0, 1], "angle": "180"}),
    );
    open(&mut s, "Revolve", &["angle"]);
    drag(
        &mut s,
        "angle",
        None,
        0,
        -std::f64::consts::FRAC_PI_2,
        Modifiers::NONE,
    );
    assert!(
        near(value(&s, &field(&s, "angle")), 90.0, 0.05),
        "{}",
        field(&s, "angle")
    );
    cancel(&mut s, "Revolve");
    // Move, the patterns.
    let bx = s.bx;
    select(&mut s, vec![], vec![], vec![bx]);
    run_named(&mut s.app, "model.move");
    open(
        &mut s,
        "Move",
        &["translation", "translation", "translation", "angle"],
    );
    cancel(&mut s, "Move");
    select(&mut s, vec![], vec![], vec![bx]);
    run_named(&mut s.app, "model.pattern_linear");
    open(&mut s, "Rectangular Pattern", &["spacing"]);
    drag(&mut s, "spacing", None, 0, -20.0, Modifiers::NONE);
    // The arrow is at the last of three copies: 20 mm there is 10 of spacing.
    assert!(near(value(&s, &field(&s, "spacing")), 20.0, 0.02));
    cancel(&mut s, "Rectangular Pattern");
    select(&mut s, vec![], vec![], vec![bx]);
    run_named(&mut s.app, "model.pattern_circular");
    open(&mut s, "Circular Pattern", &["total_angle"]);
    cancel(&mut s, "Circular Pattern");
    // Thicken a surface: an open line extruded as a surface.
    s.app.run("sketch.create", json!({"plane": "XZ"})).unwrap();
    s.app
        .run("sketch.line", json!({"start": [0, 15], "end": [20, 15]}))
        .unwrap();
    s.app.run("sketch.finish", json!({})).unwrap();
    let sk = s.app.session.document.features().last().unwrap().id;
    let r = s
        .app
        .run("surface.extrude", json!({"sketch": sk.0, "distance": 10}))
        .unwrap();
    let sheet = body_of(&r);
    select(&mut s, vec![], vec![], vec![sheet]);
    run_named(&mut s.app, "surface.thicken");
    open(&mut s, "Thicken", &["thickness"]);
    cancel(&mut s, "Thicken");
}

#[test]
fn man_10_values_go_into_the_field_in_document_units() {
    let mut s = scene();
    s.app
        .run(
            "document.set_settings",
            json!({"settings": {"length_unit": "in", "length_precision": 3}}),
        )
        .unwrap();
    let h = FeatureHandle {
        key: "distance",
        component: None,
        label: "Distance",
        kind: HandleKind::Arrow,
        unit: Unit::Length,
        origin: DVec3::ZERO,
        axis: DVec3::Z,
        reference: DVec3::ZERO,
        radius: 0.0,
        value: 0.0,
        scale: 1.0,
        min: None,
        max: None,
    };
    let (text, v) = value_text(&s.app, &h, 25.4);
    assert_eq!(text, "1 in");
    assert!(near(v, 25.4, 1e-12));
    let (text, _) = value_text(&s.app, &h, 30.0);
    assert_eq!(text, "1.181 in");
    // A radius stays above zero.
    let r = FeatureHandle {
        min: Some(0.0),
        ..h.clone()
    };
    assert_eq!(value_text(&s.app, &r, -3.0).0, "0.001 in");
    let a = FeatureHandle {
        unit: Unit::Angle,
        kind: HandleKind::Arc,
        ..h
    };
    assert_eq!(
        value_text(&s.app, &a, 30.123456f64.to_radians()).0,
        "30.12 deg"
    );
}

#[test]
fn man_11_the_ray_meets_an_arrow_at_its_closest_point_and_an_arc_at_its_angle() {
    let arrow = FeatureHandle {
        key: "distance",
        component: None,
        label: "Distance",
        kind: HandleKind::Arrow,
        unit: Unit::Length,
        origin: DVec3::new(1.0, 2.0, 0.0),
        axis: DVec3::Z,
        reference: DVec3::ZERO,
        radius: 0.0,
        value: 0.0,
        scale: 1.0,
        min: None,
        max: None,
    };
    // A ray along -Y passing x = 1 at height 7 meets the axis at 7.
    let ray = Ray3::new(DVec3::new(1.0, 50.0, 7.0), -DVec3::Y);
    assert!(near(pointer_place(&arrow, &ray).unwrap(), 7.0, 1e-12));
    // Seen end on: no place.
    let ray = Ray3::new(DVec3::new(1.0, 2.0, 50.0), -DVec3::Z);
    assert!(pointer_place(&arrow, &ray).is_none());
    let arc = FeatureHandle {
        kind: HandleKind::Arc,
        unit: Unit::Angle,
        origin: DVec3::ZERO,
        axis: DVec3::Z,
        reference: DVec3::X,
        ..arrow
    };
    let ray = Ray3::new(DVec3::new(0.0, 5.0, 10.0), -DVec3::Z);
    assert!(near(
        pointer_place(&arc, &ray).unwrap(),
        std::f64::consts::FRAC_PI_2,
        1e-12
    ));
    assert!(near(wrap(3.0 * PI), PI, 1e-12) && near(wrap(-0.5), -0.5, 1e-12));
}

#[test]
fn man_12_a_still_click_on_a_handle_picks_what_lies_under_it_a_drag_does_not() {
    let mut s = scene();
    let top = face_at(&s, TOP);
    s.app.session.selection.clear();
    s.app.session.selection.faces = vec![top];
    run_named(&mut s.app, "model.shell");
    s.h.settle(&mut s.app, 3);
    let id = dialog_feature(&s);
    let held = |s: &S| match s.app.session.document.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::FaceEdit(fe)) => fe.faces.clone(),
        _ => Vec::new(),
    };
    assert_eq!(held(&s), vec![top.name]);
    // A drag of the thickness arrow is no pick: the Faces field keeps the
    // top, and no window is drawn.
    drag(&mut s, "thickness", None, 0, 1.0, Modifiers::NONE);
    assert!(near(value(&s, &field(&s, "thickness")), 2.0, 0.01));
    assert_eq!(held(&s), vec![top.name]);
    assert!(s.app.model_select.drag.is_none());
    // A still click on its grip (the middle of the top) is a click on the
    // top: the field gives it up (a shell with no open face is closed).
    s.h.settle(&mut s.app, 30);
    let at = grip(&s.app, "thickness", None, 0).unwrap();
    hand_click(
        &mut s.h,
        &mut s.app,
        at,
        egui::vec2(1.0, 1.0),
        3,
        Modifiers::NONE,
    );
    assert!(held(&s).is_empty(), "{:?} {}", held(&s), s.app.status);
    assert_eq!(dialog_feature(&s), id, "the dialog stays");
    // The closed shell's arrow stands on the top of the body.
    assert_eq!(keys(&mut s), ["thickness"]);
}

/// `DEUTERIUMCAD_PREVIEW_DIR=target/preview cargo test -p cad-app preview`:
/// pictures of the handles (the model itself is drawn on the GPU, which
/// the CPU previews leave out): Extrude with its arrow hot, Fillet, Move.
#[test]
fn preview_manipulators() {
    let Some(dir) = crate::headless::output_dir() else {
        return;
    };
    let mut s = scene();
    extrude(&mut s);
    s.h.settle(&mut s.app, 20);
    let at = grip(&s.app, "distance", None, 0).unwrap();
    pass(&mut s.h, &mut s.app, vec![Event::PointerMoved(at)]);
    s.h.settle(&mut s.app, 2);
    s.h.app_frame(&mut s.app)
        .save_png(&dir.join("manipulator-extrude.png"), 1);
    let d = s.app.dialog.take().unwrap();
    d.cancel(&mut s.app);
    let e = edge_at(&s, TOP_FRONT_EDGE);
    s.app.session.selection.clear();
    s.app.session.selection.edges = vec![e];
    run_named(&mut s.app, "model.fillet");
    s.h.settle(&mut s.app, 20);
    s.h.app_frame(&mut s.app)
        .save_png(&dir.join("manipulator-fillet.png"), 1);
    let d = s.app.dialog.take().unwrap();
    d.cancel(&mut s.app);
    let bx = s.bx;
    s.app.session.selection.clear();
    s.app.session.selection.bodies = vec![bx];
    run_named(&mut s.app, "model.move");
    s.h.settle(&mut s.app, 20);
    s.h.app_frame(&mut s.app)
        .save_png(&dir.join("manipulator-move.png"), 1);
    let d = s.app.dialog.take().unwrap();
    d.cancel(&mut s.app);
    // Split Body through the Z axis at 45°: the Offset arrow on the cut and
    // the Angle arc about the axis.
    created_dialog(
        &mut s.app,
        "model.split_body",
        json!({"body": cad_api::body_id_to_string(bx), "line": "Z", "angle": "45 deg"}),
    );
    s.h.settle(&mut s.app, 20);
    s.h.app_frame(&mut s.app)
        .save_png(&dir.join("manipulator-split.png"), 1);
}

#[test]
fn man_13_handles_follow_the_pointer_at_two_pixels_per_point() {
    let mut s = scene_at(2.0);
    extrude(&mut s);
    drag(&mut s, "distance", None, 0, 6.0, Modifiers::NONE);
    let d = value(&s, &field(&s, "distance"));
    assert!(near(d, 16.0, 0.01), "{d}");
    // The arrow is laid out where the camera puts its grip.
    let h = handle(&s, "distance");
    let (rect, ppp) = view(&s.app);
    assert!(near(ppp as f64, 2.0, 1e-6), "{ppp}");
    let want = to_screen(&s.app, h.grip(0.0), rect, ppp).unwrap();
    let got = grip(&s.app, "distance", None, 0).unwrap();
    assert!(got.distance(want) < 1e-3, "{got:?} vs {want:?}");
}

/// The texts the application draws (the dialog's labels among them).
fn shown(s: &mut S) -> Vec<String> {
    s.h.settle(&mut s.app, 3);
    s.h.app_texts_with(&mut s.app, vec![])
        .into_iter()
        .map(|t| t.text)
        .collect()
}

/// The volumes of the bodies, smallest first.
fn volumes(s: &S) -> Vec<f64> {
    let mut v: Vec<f64> = s
        .app
        .session
        .document
        .bodies()
        .keys()
        .map(|b| volume(s, *b))
        .collect();
    v.sort_by(f64::total_cmp);
    v
}

fn volumes_near(s: &S, want: &[f64], tol: f64) {
    let v = volumes(s);
    assert_eq!(v.len(), want.len(), "{v:?} vs {want:?}");
    for (a, b) in v.iter().zip(want) {
        assert!(near(*a, *b, tol), "{v:?} vs {want:?}");
    }
}

/// MAN-20: Split Body from the ribbon with the box and a plane at z 5. The
/// waiting dialog shows Offset (no Angle: no line yet); an Offset typed
/// there goes into the feature once the plane is picked; the feature's
/// dialog has the Offset arrow on the cut; dragged, the field and the
/// preview follow; OK keeps it.
#[test]
fn man_14_split_body_offset_from_the_ribbon_typed_and_dragged() {
    let mut s = scene();
    let r = s
        .app
        .run(
            "model.plane_offset",
            json!({"base": "XY", "distance": "5 mm"}),
        )
        .unwrap();
    let plane = FeatureId(r["feature"]["id"].as_u64().unwrap() as u32);
    s.app.session.selection.clear();
    s.app.session.selection.bodies = vec![s.bx];
    crate::ui::run_action(&mut s.app, crate::ui_design::SPLIT_BODY.action);
    s.h.settle(&mut s.app, 3);
    assert!(
        matches!(&s.app.dialog, Some(Dialog::Pending(p)) if p.command == "model.split_body"),
        "{}",
        s.app.status
    );
    let texts = shown(&mut s);
    assert!(texts.iter().any(|t| t == "Offset"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Angle"), "{texts:?}");
    type_into(&mut s, "offset", "2 mm");
    assert!(
        matches!(&s.app.dialog, Some(Dialog::Pending(_))),
        "waits for the tool"
    );
    crate::tool_dialog::give(
        &mut s.app,
        vec![crate::tool_dialog::Item::Plane(cad_doc::PlaneRef::Plane(
            plane,
        ))],
    )
    .unwrap();
    s.h.settle(&mut s.app, 3);
    let id = dialog_feature(&s);
    // The cut at z 7: 30 × 20 × 3 above it (the box), 7 below.
    assert!(near(value(&s, &field(&s, "offset")), 2.0, 1e-9));
    volumes_near(&s, &[1800.0, 4200.0], 1e-6);
    assert_eq!(keys(&mut s), ["offset"]);
    let h = handle(&s, "offset");
    assert!(
        h.grip(0.0).distance(DVec3::new(15.0, 10.0, 7.0)) < 1e-6,
        "{h:?}"
    );
    assert!(h.axis.distance(DVec3::Z) < 1e-9, "{h:?}");
    // Typed in the feature's dialog: the arrow follows.
    type_into(&mut s, "offset", "1 mm");
    volumes_near(&s, &[2400.0, 3600.0], 1e-6);
    s.h.settle(&mut s.app, 3);
    assert!(near(handle(&s, "offset").grip(0.0).z, 6.0, 1e-6));
    // Dragged 2 mm up: the field and the preview follow, one undo step.
    let depth = s.app.session.document.undo_depth();
    drag(&mut s, "offset", None, 0, 2.0, Modifiers::NONE);
    let d = value(&s, &field(&s, "offset"));
    assert!(near(d, 3.0, 0.01), "{d}");
    assert!(near(volume(&s, s.bx), 600.0 * (5.0 - d), 1e-3));
    assert_eq!(s.app.session.document.undo_depth(), depth + 1);
    ok(&mut s);
    let Some(FeatureKind::Transform(cad_doc::TransformFeature::Split { offset, .. })) =
        s.app.session.document.feature(id).map(|f| f.kind.clone())
    else {
        panic!("not a split")
    };
    let kept = value(&s, offset.as_deref().unwrap_or("0"));
    assert!(near(kept, d, 1e-9), "{offset:?}");
    volumes_near(&s, &[600.0 * (5.0 - d), 600.0 * (5.0 + d)], 1e-3);
}

/// MAN-21, SB-7: Split Face with a construction plane shows Offset only;
/// Split Body through a straight edge shows Offset and Angle, with an arc
/// about the edge; a plane picked as its tool instead drops the Angle (no
/// failed feature), the edge again brings it back; dragging the arc 45°
/// (Shift snaps) turns the cut about the edge; OK keeps it.
#[test]
fn man_15_split_through_an_edge_has_an_angle_arc() {
    let mut s = scene();
    // Split Face of the top with a construction plane: Offset, no Angle (a
    // construction plane is no line), the arrow on the line it draws.
    let p = s
        .app
        .run(
            "model.plane_offset",
            json!({"base": "YZ", "distance": "10 mm"}),
        )
        .unwrap();
    let p = FeatureId(p["feature"]["id"].as_u64().unwrap() as u32);
    let top = face_at(&s, TOP);
    s.app.session.selection.clear();
    s.app.session.selection.faces = vec![top];
    s.app.session.selection.features = vec![p];
    run_named(&mut s.app, "model.split_face");
    s.h.settle(&mut s.app, 3);
    dialog_feature(&s);
    let texts = shown(&mut s);
    assert!(texts.iter().any(|t| t == "Offset"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Angle"), "{texts:?}");
    assert_eq!(keys(&mut s), ["offset"]);
    let h = handle(&s, "offset");
    assert!(
        h.grip(0.0).distance(DVec3::new(10.0, 10.0, 10.0)) < 1e-6,
        "{h:?}"
    );
    let d = s.app.dialog.take().unwrap();
    d.cancel(&mut s.app);
    // A small block above whose vertical edge stands on x = 15, y = 10,
    // over the middle of the box.
    let k = body_of(
        &s.app
            .run(
                "model.box",
                json!({"corner": [15, 10, 20], "size": [1, 1, 1]}),
            )
            .unwrap(),
    );
    let block = s.app.session.document.body(k).unwrap();
    let (_, e) = block
        .edges
        .iter()
        .find(|(_, e)| {
            e.curve
                .eval(e.interval.mid())
                .distance(DVec3::new(15.0, 10.0, 20.5))
                < 1e-9
        })
        .unwrap();
    let edge = EdgeRef {
        body: k,
        name: e.name,
    };
    s.app.fit_view();
    s.app.session.selection.clear();
    s.app.session.selection.bodies = vec![s.bx];
    s.app.session.selection.edges = vec![edge];
    crate::ui::run_action(&mut s.app, crate::ui_design::SPLIT_BODY.action);
    s.h.settle(&mut s.app, 3);
    dialog_feature(&s);
    let texts = shown(&mut s);
    for label in ["Offset", "Angle"] {
        assert!(texts.iter().any(|t| t == label), "no {label}: {texts:?}");
    }
    assert_eq!(keys(&mut s), ["offset", "angle"]);
    // Through x = 15 or y = 10: halves either way.
    volumes_near(&s, &[1.0, 3000.0, 3000.0], 1e-6);
    // An angle typed, then the plane at x 10 picked as the Splitting Tool
    // instead: the angle goes (a plane takes none) and the cut is x = 10.
    type_into(&mut s, "angle", "30 deg");
    let to_tool = |s: &mut S, item: crate::tool_dialog::Item| {
        if let Some(Dialog::FeatureEdit {
            active,
            tool: Some(t),
            ..
        }) = &mut s.app.dialog
        {
            *active = None;
            t.pending.active = Some(1);
        }
        crate::tool_dialog::give(&mut s.app, vec![item]).unwrap();
        s.h.settle(&mut s.app, 3);
    };
    to_tool(
        &mut s,
        crate::tool_dialog::Item::Plane(cad_doc::PlaneRef::Plane(p)),
    );
    let id = dialog_feature(&s);
    assert_ne!(
        s.app.session.document.status(id),
        cad_doc::FeatureStatus::Error,
        "{}",
        s.app.status
    );
    assert!(
        matches!(&s.app.dialog, Some(Dialog::FeatureEdit { error: None, .. })),
        "{}",
        s.app.status
    );
    assert!(!shown(&mut s).iter().any(|t| t == "Angle"));
    assert_eq!(keys(&mut s), ["offset"]);
    volumes_near(&s, &[1.0, 2000.0, 4000.0], 1e-6);
    // The edge again: Angle back at 0 deg.
    let line = json!({"edge": format!(
        "{}/{}",
        cad_api::body_id_to_string(k),
        cad_api::name_to_string(edge.name)
    )});
    to_tool(
        &mut s,
        crate::tool_dialog::Item::Arg(line, "Edge".into(), None),
    );
    let id = dialog_feature(&s);
    assert_eq!(keys(&mut s), ["offset", "angle"]);
    assert!(near(value(&s, &field(&s, "angle")), 0.0, 1e-9));
    volumes_near(&s, &[1.0, 3000.0, 3000.0], 1e-6);
    let arc = handle(&s, "angle");
    assert_eq!(arc.kind, HandleKind::Arc);
    assert!(
        arc.origin.distance(DVec3::new(15.0, 10.0, 5.0)) < 1e-6,
        "{arc:?}"
    );
    drag(
        &mut s,
        "angle",
        None,
        0,
        45f64.to_radians(),
        Modifiers::SHIFT,
    );
    assert!(
        near(value(&s, &field(&s, "angle")), 45.0, 1e-9),
        "{}",
        field(&s, "angle")
    );
    ok(&mut s);
    let Some(FeatureKind::Transform(cad_doc::TransformFeature::Split { angle, .. })) =
        s.app.session.document.feature(id).map(|f| f.kind.clone())
    else {
        panic!("not a split")
    };
    assert!(near(value(&s, angle.as_deref().unwrap_or("0")), 45.0, 1e-9));
    // Halves still, now cut on the diagonal from (5, 0) to (25, 20) (or
    // the other one): each spans 25 mm of x.
    volumes_near(&s, &[1.0, 3000.0, 3000.0], 1e-6);
    for (b, body) in s.app.session.document.bodies() {
        if *b != k {
            let bb = body.bbox();
            assert!(near(bb.max.x - bb.min.x, 25.0, 1e-6), "{bb:?}");
        }
    }
}

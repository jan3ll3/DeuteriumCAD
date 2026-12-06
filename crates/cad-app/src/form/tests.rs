//! The FORM environment in the headless application.

use super::*;
use crate::headless::{Headless, new_app, pointer_button, pointer_move};
use crate::ui::run_action;
use crate::ui_design as d;
use egui::{Event, Key, Modifiers};

/// Clicks the painted text `label` (the last one painted: windows are
/// drawn over the panels).
pub(super) fn click_text(h: &mut Headless, app: &mut CadApp, label: &str) {
    let texts = h.app_texts_with(app, vec![]);
    let t = texts
        .iter()
        .rev()
        .find(|t| t.text == label)
        .unwrap_or_else(|| panic!("no '{label}' painted; status: {}", app.status));
    let p = t.rect.center();
    h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, true)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, false)]);
    h.settle(app, 2);
}

/// Sets a field of the open command form.
pub(super) fn set_field(app: &mut CadApp, name: &str, value: &str) {
    let Some(Dialog::CommandForm { values, .. }) = &mut app.dialog else {
        panic!("no command form open: {}", app.status);
    };
    let v = values
        .iter_mut()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("no field {name}"));
    v.1 = value.to_string();
}

pub(super) fn field(app: &CadApp, name: &str) -> String {
    let Some(Dialog::CommandForm { values, .. }) = &app.dialog else {
        panic!("no command form open: {}", app.status);
    };
    values
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.clone())
        .unwrap_or_else(|| panic!("no field {name}"))
}

/// The screen point (points) of a cage vertex.
fn screen_of(app: &CadApp, p: [f64; 3]) -> egui::Pos2 {
    let px = app.camera.project(DVec3::from_array(p)).unwrap().0;
    let r = app.viewport_rect;
    egui::pos2(r.min.x + px.x as f32, r.min.y + px.y as f32)
}

/// The FORM environment with a 2 × 2 × 2 box being edited, made through
/// the ribbon's Box and its Run button.
fn form_with_box() -> (Headless, CadApp) {
    let (mut h, mut app) = new_app(1.0);
    run_action(&mut app, d::CREATE_FORM.action);
    assert!(app.form.is_some());
    h.settle(&mut app, 2);
    // The ribbon's Box opens its parameters, prefilled for a new form.
    run_action(&mut app, d::FORM_BOX.action);
    assert!(
        matches!(app.dialog, Some(Dialog::CommandForm { .. })),
        "{}",
        app.status
    );
    assert_eq!(field(&app, "new"), "true");
    set_field(&mut app, "size", "20, 20, 20");
    h.settle(&mut app, 2);
    click_text(&mut h, &mut app, "OK");
    assert!(app.dialog.is_none(), "{}", app.status);
    h.settle(&mut app, 1);
    (h, app)
}

#[test]
fn a_shape_becomes_the_edited_form_and_its_cage_is_drawn_and_picked() {
    let (_h, mut app) = form_with_box();
    let (id, body, c) = cage(&app).expect("editing the box");
    assert_eq!(body, 0);
    assert_eq!(c.positions.len(), 26);
    let mut lines = Vec::new();
    super::lines(&app, &mut lines);
    // Every edge and a cross at every vertex.
    assert!(lines.len() >= 2 * (48 + 3 * 26), "{}", lines.len());
    // A vertex picked where it shows.
    let px = app.camera.project(p3(c.positions[5])).unwrap().0;
    assert_eq!(element_at(&app, px), Some(Elem::Vertex(5)));
    // Box display hides the form's body.
    let b = app.session.document.result(id).unwrap().created[0].0;
    assert!(!hides_body(&app, b));
    run_named(&mut app, "form.display_mode");
    run_named(&mut app, "form.display_mode");
    assert_eq!(app.form.as_ref().unwrap().display, FormDisplay::Box);
    assert!(hides_body(&app, b));
}

#[test]
fn modify_tools_run_on_the_picked_cage_elements() {
    let (mut h, mut app) = form_with_box();
    // Nothing picked: Edit Form says so.
    run_named(&mut app, "form.edit");
    assert!(app.status.contains("pick"), "{}", app.status);
    let (_, _, c) = cage(&app).unwrap();
    let q = c.quads[0];
    let edge = Elem::Edge(q[0].min(q[1]), q[0].max(q[1]));
    app.form.as_mut().unwrap().selection.insert(edge);
    // Crease has no options: it runs at once.
    let depth = app.session.document.undo_depth();
    run_named(&mut app, "form.crease");
    assert!(app.status.contains("Crease"), "{}", app.status);
    assert_eq!(cage(&app).unwrap().2.creases.len(), 1);
    assert_eq!(app.session.document.undo_depth(), depth + 1);
    // A move of the picked edge's vertices through the selection args.
    let mut args = selection_args(&app);
    args["translate"] = json!([0, 0, 3]);
    app.run("form.edit", args).unwrap();
    let after = cage(&app).unwrap().2;
    assert!((after.positions[q[0] as usize][2] - c.positions[q[0] as usize][2] - 3.0).abs() < 1e-9);
    // Insert Edge has options: its form opens with the pick filled in.
    run_named(&mut app, "form.insert_edge");
    assert_eq!(
        field(&app, "edges"),
        format!("{}-{}", q[0].min(q[1]), q[0].max(q[1]))
    );
    assert_eq!(field(&app, "body"), "0");
    set_field(&mut app, "position", "0.3");
    h.settle(&mut app, 2);
    let depth = app.session.document.undo_depth();
    click_text(&mut h, &mut app, "OK");
    assert!(app.dialog.is_none(), "{}", app.status);
    assert_eq!(app.session.document.undo_depth(), depth + 1);
    assert!(app.status.contains("Insert Edge"), "{}", app.status);
    // The numbering changed: the selection is dropped.
    assert!(app.form.as_ref().unwrap().selection.is_empty());
    let n = cage(&app).unwrap().2.quads.len();
    assert!(n > c.quads.len());
    // Undo takes it back in one step.
    app.run("document.undo", json!({})).unwrap();
    assert_eq!(cage(&app).unwrap().2.quads.len(), c.quads.len());
    // Edit Form opens on a selection.
    app.form.as_mut().unwrap().selection.insert(Elem::Vertex(0));
    run_named(&mut app, "form.edit");
    assert!(app.edit_form.is_some());
}

#[test]
fn cancel_leaves_nothing_and_a_second_create_form_starts_a_new_form() {
    let (mut h, mut app) = form_with_box();
    let first = app.form.as_ref().unwrap().feature.unwrap();
    // Torus, then Cancel: nothing made.
    let n = app.session.document.features().len();
    run_named(&mut app, "form.torus");
    assert_eq!(field(&app, "form"), first.0.to_string());
    h.settle(&mut app, 2);
    click_text(&mut h, &mut app, "Cancel");
    assert!(app.dialog.is_none());
    assert_eq!(app.session.document.features().len(), n);
    // Finish Form, then Create Form again: the next box is a new form.
    run_action(&mut app, d::FINISH_FORM.action);
    run_action(&mut app, d::CREATE_FORM.action);
    run_action(&mut app, d::FORM_BOX.action);
    assert_eq!(field(&app, "form"), "");
    assert_eq!(field(&app, "new"), "true");
    h.settle(&mut app, 2);
    click_text(&mut h, &mut app, "OK");
    let second = app.form.as_ref().unwrap().feature.unwrap();
    assert_ne!(second, first, "the box went into the old form");
    assert_eq!(app.session.document.features().len(), n + 1);
    let FeatureKind::Form(fm) = &app.session.document.feature(first).unwrap().kind else {
        panic!()
    };
    assert_eq!(fm.cages.len(), 1);
}

#[test]
fn face_points_and_options_parse_from_the_form() {
    let (mut h, mut app) = new_app(1.0);
    run_action(&mut app, d::CREATE_FORM.action);
    run_named(&mut app, "form.face");
    set_field(&mut app, "points", "0, 0, 0; 10, 0, 0; 10, 10, 0; 0, 10, 0");
    h.settle(&mut app, 2);
    click_text(&mut h, &mut app, "OK");
    assert!(app.dialog.is_none(), "{}", app.status);
    let (_, _, c) = cage(&app).expect("a face form");
    assert_eq!(c.quads.len(), 1);
    // Subdivide with its mode: the form's own field.
    run_named(&mut app, "form.subdivide");
    set_field(&mut app, "mode", "simple");
    h.settle(&mut app, 2);
    click_text(&mut h, &mut app, "OK");
    assert_eq!(cage(&app).unwrap().2.quads.len(), 4);
    // A bad value is shown in the form, which stays open.
    run_named(&mut app, "form.subdivide");
    set_field(&mut app, "levels", "9");
    h.settle(&mut app, 2);
    click_text(&mut h, &mut app, "OK");
    let Some(Dialog::CommandForm { error, .. }) = &app.dialog else {
        panic!("the form closed");
    };
    assert!(
        error.as_deref().unwrap_or("").contains("1 to 4"),
        "{error:?}"
    );
}

#[test]
fn display_mode_keys_and_the_bridge_set_the_mode() {
    let (mut h, mut app) = form_with_box();
    let press = |h: &mut Headless, app: &mut CadApp, key: Key| {
        let ev = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        h.app_frame_with(
            app,
            vec![
                Event::ModifiersChanged(Modifiers::COMMAND),
                ev(true),
                ev(false),
            ],
        );
        h.app_frame_with(app, vec![Event::ModifiersChanged(Modifiers::NONE)]);
        h.settle(app, 1);
    };
    press(&mut h, &mut app, Key::Num1);
    assert_eq!(app.form.as_ref().unwrap().display, FormDisplay::Box);
    press(&mut h, &mut app, Key::Num3);
    assert_eq!(app.form.as_ref().unwrap().display, FormDisplay::Smooth);
    press(&mut h, &mut app, Key::Num2);
    assert_eq!(app.form.as_ref().unwrap().display, FormDisplay::Frame);
    assert!(app.status.contains("Control Frame"), "{}", app.status);
    // An agent's form.display_mode goes to the application.
    let r = app
        .run("form.display_mode", json!({"mode": "box"}))
        .unwrap();
    assert_eq!(r["mode"], "box");
    assert_eq!(app.form.as_ref().unwrap().display, FormDisplay::Box);
    assert!(app.run("form.display_mode", json!({"mode": "x"})).is_err());
    let r = app.run("form.performance", json!({"on": true})).unwrap();
    assert_eq!(r["on"], true);
    assert!(app.form.as_ref().unwrap().fast);
    // Outside FORM the keys do nothing and the command says why.
    run_action(&mut app, d::FINISH_FORM.action);
    press(&mut h, &mut app, Key::Num1);
    assert!(app.form.is_none());
    let e = app
        .run("form.display_mode", json!({}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("Create Form"), "{e}");
}

#[test]
fn editing_a_form_feature_enters_the_form_environment() {
    let (_h, mut app) = form_with_box();
    let id = app.form.as_ref().unwrap().feature.unwrap();
    run_action(&mut app, d::FINISH_FORM.action);
    assert!(app.form.is_none());
    edit_or_dialog(&mut app, id);
    assert_eq!(app.form.as_ref().and_then(|s| s.feature), Some(id));
    assert!(app.dialog.is_none());
    assert!(app.status.contains("Form1"), "{}", app.status);
    // Another feature still opens its dialog.
    run_action(&mut app, d::FINISH_FORM.action);
    let r = app
        .run(
            "model.box",
            json!({"corner": [40, 0, 0], "size": [5, 5, 5]}),
        )
        .unwrap();
    let other = FeatureId(r["feature"]["id"].as_u64().unwrap() as u32);
    edit_or_dialog(&mut app, other);
    assert!(matches!(app.dialog, Some(Dialog::FeatureEdit { .. })));
    assert!(app.form.is_none());
}

#[test]
fn a_drag_moves_the_picked_vertex_in_one_undo_step() {
    let (mut h, mut app) = form_with_box();
    app.run("view.orient", json!({"view": "front"})).unwrap();
    app.camera.finish_transition();
    h.settle(&mut app, 3);
    let (_, _, c) = cage(&app).unwrap();
    // The top front-right corner, in front.
    let v = (0..c.positions.len())
        .find(|v| c.positions[*v] == [10.0, -10.0, 10.0])
        .unwrap();
    let from = screen_of(&app, c.positions[v]);
    let depth = app.session.document.undo_depth();
    h.app_frame_with(&mut app, vec![pointer_move(from.x, from.y)]);
    h.app_frame_with(&mut app, vec![pointer_button(from.x, from.y, true)]);
    for k in 1..=5 {
        let p = from + egui::vec2(0.0, -8.0 * k as f32);
        h.app_frame_with(&mut app, vec![pointer_move(p.x, p.y)]);
    }
    let to = from + egui::vec2(0.0, -40.0);
    h.app_frame_with(&mut app, vec![pointer_button(to.x, to.y, false)]);
    h.settle(&mut app, 2);
    let after = cage(&app).unwrap().2;
    // One vertex moved (the front or the back corner under the cursor),
    // up the screen: up in z.
    let moved: Vec<usize> = (0..c.positions.len())
        .filter(|i| after.positions[*i] != c.positions[*i])
        .collect();
    assert_eq!(moved.len(), 1, "{moved:?}");
    let m = moved[0];
    assert!(
        after.positions[m][2] > c.positions[m][2] + 1.0,
        "{:?} -> {:?}",
        c.positions[m],
        after.positions[m]
    );
    assert_eq!(app.session.document.undo_depth(), depth + 1);
    assert!(app.form_drag.is_none());
    app.run("document.undo", json!({})).unwrap();
    assert_eq!(cage(&app).unwrap().2.positions, c.positions);
}

#[test]
fn a_big_form_drags_as_a_cage_and_rebuilds_its_surface_on_release() {
    let (mut h, mut app) = new_app(1.0);
    run_action(&mut app, d::CREATE_FORM.action);
    let r = app
        .run(
            "form.box",
            json!({"size": [40, 40, 40], "faces_x": 16, "faces_y": 16, "faces_z": 16}),
        )
        .unwrap();
    after_command(&mut app, "form.box", &r);
    app.run("view.orient", json!({"view": "front"})).unwrap();
    app.camera.finish_transition();
    app.fit_view();
    h.settle(&mut app, 3);
    let (id, _, c) = cage(&app).unwrap();
    assert!(c.quads.len() > PREVIEW_FACES);
    let body = app.session.document.result(id).unwrap().created[0].0;
    let top_before = app.session.document.body(body).unwrap().bbox().max.z;
    let v = (0..c.positions.len())
        .find(|v| c.positions[*v] == [20.0, -20.0, 20.0])
        .unwrap();
    let from = screen_of(&app, c.positions[v]);
    let depth = app.session.document.undo_depth();
    h.app_frame_with(&mut app, vec![pointer_move(from.x, from.y)]);
    h.app_frame_with(&mut app, vec![pointer_button(from.x, from.y, true)]);
    for k in 1..=5 {
        let p = from + egui::vec2(0.0, -8.0 * k as f32);
        h.app_frame_with(&mut app, vec![pointer_move(p.x, p.y)]);
    }
    // Mid-drag: the cage moved, the surface is hidden and not rebuilt yet.
    assert!(app.form_drag.as_ref().is_some_and(|d| d.preview));
    assert!(hides_body(&app, body));
    let mid = cage(&app).unwrap().2;
    assert_ne!(mid.positions, c.positions);
    assert_eq!(
        app.session.document.body(body).unwrap().bbox().max.z,
        top_before
    );
    let to = from + egui::vec2(0.0, -40.0);
    h.app_frame_with(&mut app, vec![pointer_button(to.x, to.y, false)]);
    h.settle(&mut app, 2);
    // Released: the move made as Edit Form (one regeneration, one undo
    // step, the status says so).
    assert!(app.form_drag.is_none());
    assert!(!hides_body(&app, body));
    assert!(app.status.starts_with("Edit Form"), "{}", app.status);
    let top_after = app.session.document.body(body).unwrap().bbox().max.z;
    assert!(top_after > top_before + 0.5, "{top_before} -> {top_after}");
    assert_eq!(app.session.document.undo_depth(), depth + 1);
    app.run("document.undo", json!({})).unwrap();
    assert_eq!(cage(&app).unwrap().2.positions, c.positions);
}

#[test]
fn the_cage_edges_are_kept_while_only_the_vertices_move() {
    let (_h, mut app) = form_with_box();
    let (id, body, c) = cage(&app).unwrap();
    let first = edges(&app, id, body, &c);
    // A move (a cage-only drag step) changes the positions and the
    // revision, not the faces: the edges are kept.
    let rev = app.session.revision;
    cad_api::commands::form_preview_edit(
        &mut app.session,
        &json!({"form": id.0, "vertices": [0], "translate": [0, 0, 1]}),
    )
    .unwrap();
    assert!(app.session.revision > rev);
    let (_, _, moved) = cage(&app).unwrap();
    assert_ne!(moved.positions, c.positions);
    assert!(Arc::ptr_eq(&first, &edges(&app, id, body, &moved)));
    // New faces: the edges are worked out again.
    app.run("form.subdivide", json!({"form": id.0, "mode": "simple"}))
        .unwrap();
    let (_, _, split) = cage(&app).unwrap();
    let again = edges(&app, id, body, &split);
    assert!(!Arc::ptr_eq(&first, &again));
    assert_eq!(*again, cage_edges(&split));
}

#[test]
fn picks_the_cage_no_longer_has_are_dropped_after_undo() {
    let (mut h, mut app) = form_with_box();
    let (_, _, c) = cage(&app).unwrap();
    let q = c.quads[0];
    app.run(
        "form.insert_edge",
        json!({"edges": [[q[0], q[1]]], "form": app.form.as_ref().unwrap().feature.unwrap().0}),
    )
    .unwrap();
    h.settle(&mut app, 1);
    let n = cage(&app).unwrap().2.positions.len() as u32;
    app.form
        .as_mut()
        .unwrap()
        .selection
        .insert(Elem::Vertex(n - 1));
    app.form.as_mut().unwrap().counts = None;
    prune_selection(&mut app);
    assert_eq!(app.form.as_ref().unwrap().selection.len(), 1);
    // Undo: the new vertices are gone, and so is the pick.
    app.run("document.undo", json!({})).unwrap();
    h.settle(&mut app, 2);
    prune_selection(&mut app);
    assert!(app.form.as_ref().unwrap().selection.is_empty());
    assert!(
        selection_args(&app)["vertices"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn esc_drops_the_picks_then_the_model_selection() {
    let (_h, mut app) = form_with_box();
    app.form.as_mut().unwrap().selection.insert(Elem::Vertex(0));
    app.edit_form = Some(EditForm::default());
    app.escape();
    assert!(app.edit_form.is_none());
    assert_eq!(app.form.as_ref().unwrap().selection.len(), 1);
    app.escape();
    assert!(app.form.as_ref().unwrap().selection.is_empty());
    // A drag in progress goes back with nothing to undo.
    let depth = app.session.document.undo_depth();
    let before = cage(&app).unwrap().2;
    app.form.as_mut().unwrap().selection.insert(Elem::Vertex(0));
    app.form_drag = Some(FormDrag {
        depth,
        from: DVec2::ZERO,
        anchor: DVec3::ZERO,
        preview: false,
        last: None,
    });
    app.run(
        "form.edit",
        json!({"vertices": [0], "translate": [0, 0, 5]}),
    )
    .unwrap();
    app.escape();
    assert!(app.form_drag.is_none());
    assert_eq!(app.session.document.undo_depth(), depth);
    assert_eq!(cage(&app).unwrap().2.positions, before.positions);
}

#[test]
fn the_edit_form_window_asks_for_something_to_do() {
    let (_h, mut app) = form_with_box();
    app.form.as_mut().unwrap().selection.insert(Elem::Vertex(0));
    let w = EditForm::default();
    assert!(w.args(&app, false).is_none());
    assert!(w.args(&app, true).is_none());
    let w = EditForm {
        rotate: 30.0,
        axis: 0,
        ..EditForm::default()
    };
    let a = w.args(&app, false).unwrap();
    assert_eq!(a["rotate_axis"], json!([1.0, 0.0, 0.0]));
    app.run("form.edit", a).unwrap();
}

#[test]
fn finish_form_leaves_a_solid_body() {
    let (_h, mut app) = form_with_box();
    run_action(&mut app, d::FINISH_FORM.action);
    assert!(app.form.is_none());
    let doc = &app.session.document;
    assert_eq!(doc.bodies().len(), 1);
    let b = doc.bodies().values().next().unwrap();
    assert!(!b.is_sheet());
}

/// `element_at` as it was before the audit (a clone of the cage, a
/// `BTreeSet` of its edges and a projector built per point), for the
/// timings.
fn element_at_before(app: &CadApp, px: DVec2) -> Option<Elem> {
    let (_, _, c) = cage(app)?;
    let proj = |i: u32| {
        app.camera
            .project(p3(c.positions[i as usize]))
            .map(|(p, _)| p)
    };
    let near_v = (0..c.positions.len() as u32)
        .filter_map(|i| Some((i, proj(i)?.distance(px))))
        .filter(|(_, d)| *d < 8.0)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((v, _)) = near_v {
        return Some(Elem::Vertex(v));
    }
    let edges: BTreeSet<(u32, u32)> = cage_edges(&c).into_iter().collect();
    let near_e = edges
        .into_iter()
        .filter_map(|(a, b)| {
            let (pa, pb) = (proj(a)?, proj(b)?);
            Some(((a, b), crate::pick::point_segment_distance(px, pa, pb).0))
        })
        .filter(|(_, d)| *d < 6.0)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some(((a, b), _)) = near_e {
        return Some(Elem::Edge(a, b));
    }
    let ray = app.camera.ray(px);
    let mut best: Option<(f64, u32)> = None;
    for (i, q) in c.quads.iter().enumerate() {
        let p = q.map(|v| p3(c.positions[v as usize]));
        for t in [[p[0], p[1], p[2]], [p[0], p[2], p[3]]] {
            if let Some(d) = ray_triangle(ray.origin, ray.dir, &t)
                && best.is_none_or(|(b, _)| d < b)
            {
                best = Some((d, i as u32));
            }
        }
    }
    best.map(|(_, f)| Elem::Face(f))
}

/// Picking and drawing a cage of 20 000 edges (a 41 × 41 × 41 box):
/// `cargo test -p cad-app form_pick_timings -- --ignored --nocapture`.
#[test]
#[ignore]
fn form_pick_timings() {
    use std::time::Instant;
    let (mut h, mut app) = new_app(1.0);
    run_action(&mut app, d::CREATE_FORM.action);
    let t = Instant::now();
    let r = app
        .run(
            "form.box",
            json!({"size": [100, 100, 100], "faces_x": 41, "faces_y": 41, "faces_z": 41}),
        )
        .unwrap();
    eprintln!("form.box 41^3: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    after_command(&mut app, "form.box", &r);
    app.fit_view();
    h.settle(&mut app, 2);
    let (_, _, c) = cage(&app).unwrap();
    eprintln!(
        "cage: {} vertices, {} faces, {} edges",
        c.positions.len(),
        c.quads.len(),
        cage_edges(&c).len()
    );
    let best = |f: &mut dyn FnMut()| {
        let mut b = f64::MAX;
        for _ in 0..5 {
            let t = Instant::now();
            f();
            b = b.min(t.elapsed().as_secs_f64() * 1e3);
        }
        b
    };
    let mid = app.camera.viewport * 0.5;
    let corner = DVec2::new(1.0, 1.0);
    eprintln!(
        "element_at, a face under the cursor: {:.2} ms",
        best(&mut || {
            element_at(&app, mid);
        })
    );
    eprintln!(
        "element_at, nothing under the cursor: {:.2} ms",
        best(&mut || {
            element_at(&app, corner);
        })
    );
    eprintln!(
        "before the audit, a face under the cursor: {:.2} ms, nothing: {:.2} ms",
        best(&mut || {
            element_at_before(&app, mid);
        }),
        best(&mut || {
            element_at_before(&app, corner);
        })
    );
    for p in [mid, corner, mid * 0.7, mid * 1.3] {
        assert_eq!(element_at(&app, p), element_at_before(&app, p));
    }
    let mut lines = Vec::new();
    eprintln!(
        "cage lines: {:.2} ms",
        best(&mut || {
            lines.clear();
            super::lines(&app, &mut lines);
        })
    );
    eprintln!(
        "a frame of the application: {:.1} ms",
        best(&mut || {
            h.settle(&mut app, 1);
        })
    );
    // One step of a drag of 841 vertices: the command (regenerating the
    // surface) against the cage preview big forms use.
    let top: Vec<u32> = (0..c.positions.len() as u32)
        .filter(|v| c.positions[*v as usize][2] > 49.0)
        .collect();
    let id = app.form.as_ref().unwrap().feature.unwrap();
    let depth = app.session.document.undo_depth();
    let mut z = 0.0;
    let mut step = |preview: bool| {
        best(&mut || {
            // A new distance each time: nothing comes from the
            // regeneration's cache.
            z += 0.25;
            let args = json!({"form": id.0, "vertices": top, "translate": [0, 0, z]});
            app.session.document.rollback_to(depth);
            if preview {
                cad_api::commands::form_preview_edit(&mut app.session, &args).unwrap();
            } else {
                app.run("form.edit", args.clone()).unwrap();
            }
        })
    };
    let (live, cage_only) = (step(false), step(true));
    eprintln!(
        "a drag step of {} vertices: {live:.1} ms regenerating, {cage_only:.1} ms as a cage",
        top.len()
    );
}

//! A tool whose first run fails is not a dead end (`docs/behaviour/
//! design-workspace.md` 10.3, DLG-17): the waiting dialog has the options
//! that make the command work (a Rib's Flip Direction and Depth, Stitch's
//! Tolerance, Silhouette Split's View Direction, a Hole's Flip Direction),
//! and it says why the run failed without the command layer's "(feature N
//! kept in the timeline …)", which is not true there: the dialog took the
//! run back.

use crate::app::CadApp;
use crate::dialogs::{Dialog, run_named};
use crate::headless::{Headless, new_app};
use crate::selection_tests::{click_3d, hand_click};
use crate::selector::Pending;
use cad_doc::{BodyId, FeatureStatus};
use cad_math::DVec3;
use egui::Modifiers;
use serde_json::{Value, json};

fn created(r: &Value) -> BodyId {
    cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap()
}

/// The waiting dialog.
fn pending(app: &CadApp) -> &Pending {
    match &app.dialog {
        Some(Dialog::Pending(p)) => p,
        other => panic!("no waiting dialog: {other:?} ({})", app.status),
    }
}

/// A click on the widget marked `key`.
fn click_mark(h: &mut Headless, app: &mut CadApp, key: impl std::hash::Hash + std::fmt::Debug) {
    h.settle(app, 3);
    let r = crate::ui::marked(&h.ctx, &key).unwrap_or_else(|| panic!("{key:?} is not on screen"));
    hand_click(h, app, r.center(), egui::Vec2::ZERO, 1, Modifiers::NONE);
}

fn key(h: &mut Headless, app: &mut CadApp, k: egui::Key, modifiers: Modifiers) {
    let ev = |pressed| egui::Event::Key {
        key: k,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    h.app_frame_with(app, vec![ev(true)]);
    h.app_frame_with(app, vec![ev(false)]);
    h.settle(app, 2);
}

/// Types `text` into the dialog's value `field` and presses Enter.
fn type_into(h: &mut Headless, app: &mut CadApp, field: &'static str, text: &str) {
    click_mark(h, app, ("field", field));
    key(h, app, egui::Key::A, Modifiers::COMMAND);
    h.app_frame_with(app, vec![egui::Event::Text(text.into())]);
    key(h, app, egui::Key::Enter, Modifiers::NONE);
}

/// What the window and the status bar say: never that a feature was kept.
fn says_nothing_was_kept(h: &mut Headless, app: &mut CadApp) {
    h.settle(app, 2);
    for t in h.app_texts_with(app, vec![]) {
        assert!(
            !t.text.contains("kept in the timeline") && !t.text.contains("invalid profile"),
            "the dialog says {:?}",
            t.text
        );
    }
    assert!(
        !app.status.contains("kept in the timeline"),
        "{}",
        app.status
    );
}

fn volume(app: &CadApp, b: BodyId) -> f64 {
    let body = app.session.document.body(b).unwrap();
    assert!(cad_brep::validate::validate(body).is_empty());
    cad_brep::mass_props(&cad_brep::tessellate(body, &cad_geom::TessTol::fine())).volume
}

/// The tray of the audit: 40 × 20 × 10 with a 36 × 16 pocket, floor at
/// z 2 (3 392 mm³).
fn tray(app: &mut CadApp) -> BodyId {
    let tray = created(
        &app.run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": [40, 20, 10]}),
        )
        .unwrap(),
    );
    let pocket = created(
        &app.run(
            "model.box",
            json!({"corner": [2, 2, 2], "size": [36, 16, 8]}),
        )
        .unwrap(),
    );
    app.run(
        "model.combine",
        json!({
            "target": cad_api::body_id_to_string(tray),
            "tools": [cad_api::body_id_to_string(pocket)],
            "operation": "cut",
        }),
    )
    .unwrap();
    app.session.selection.clear();
    tray
}

/// A rib across the open pocket (a line 6 mm above the floor, in the plane
/// x = 20) grows up into nothing and fails its first run; the waiting
/// dialog keeps the sketch, says why, and Flip Direction there makes it:
/// down to the floor, 16 × 6 × 2 mm.
#[test]
fn a_rib_that_finds_no_face_is_fixed_by_flip_in_its_waiting_dialog() {
    let (mut h, mut app) = new_app(1.0);
    let tray = tray(&mut app);
    let v0 = volume(&app, tray);
    assert!((v0 - 3392.0).abs() < 1.0, "{v0}");
    let plane = app
        .run("model.plane_offset", json!({"base": "YZ", "distance": 20}))
        .unwrap()["feature"]["id"]
        .clone();
    let sk = app.run("sketch.create", json!({"plane": plane})).unwrap()["sketch"]
        .as_u64()
        .unwrap() as u32;
    app.run("sketch.line", json!({"start": [4, 8], "end": [16, 8]}))
        .unwrap();
    app.run("sketch.finish", json!({})).unwrap();
    app.session.selection.clear();
    app.session.selection.features = vec![cad_doc::FeatureId(sk)];
    let features = app.session.document.features().len();
    run_named(&mut app, "model.rib");
    h.settle(&mut app, 3);
    // The first run failed and was taken back.
    let p = pending(&app);
    let why = p.error.clone().expect("the reason");
    assert!(why.contains("flip it or give a depth"), "{why}");
    assert!(!why.contains("kept in the timeline"), "{why}");
    assert!(!why.contains("invalid profile"), "{why}");
    assert_eq!(app.session.document.features().len(), features);
    says_nothing_was_kept(&mut h, &mut app);
    // The options that fix it are in the waiting dialog.
    let shown: Vec<String> = h
        .app_texts_with(&mut app, vec![])
        .into_iter()
        .map(|t| t.text)
        .collect();
    for label in ["Thickness", "Extent Type", "Flip Direction"] {
        assert!(shown.iter().any(|s| s == label), "no {label}: {shown:?}");
    }
    assert!(
        !shown.iter().any(|s| s == "Depth"),
        "Depth shows with Extent Type Depth only"
    );
    if let Some(dir) = crate::headless::output_dir() {
        h.app_frame(&mut app)
            .save_png(&dir.join("rib-failed-first-run.png"), 1);
    }
    // Flip: the rib grows down to the floor.
    click_mark(&mut h, &mut app, ("field", "flip"));
    let Some(Dialog::FeatureEdit { id, .. }) = app.dialog.clone() else {
        panic!("the rib did not run: {}", app.status)
    };
    assert_eq!(app.session.document.status(id), FeatureStatus::Ok);
    let v1 = volume(&app, tray);
    assert!((v1 - v0 - 192.0).abs() < 1.0, "{v0} -> {v1}");
    // OK keeps it.
    click_mark(&mut h, &mut app, ("dialog", "ok"));
    assert!(app.dialog.is_none());
    assert_eq!(app.session.document.features().len(), features + 1);
}

/// The same rib with Extent Type Depth (chosen in the waiting dialog, a
/// Depth row appearing) is a run of its own, also not stranded.
#[test]
fn a_rib_s_extent_type_and_depth_are_chosen_before_it_runs() {
    let (mut h, mut app) = new_app(1.0);
    let tray = tray(&mut app);
    let v0 = volume(&app, tray);
    let plane = app
        .run("model.plane_offset", json!({"base": "YZ", "distance": 20}))
        .unwrap()["feature"]["id"]
        .clone();
    app.run("sketch.create", json!({"plane": plane})).unwrap();
    app.run("sketch.line", json!({"start": [4, 8], "end": [16, 8]}))
        .unwrap();
    app.run("sketch.finish", json!({})).unwrap();
    app.session.selection.clear();
    run_named(&mut app, "model.rib");
    h.settle(&mut app, 2);
    assert!(pending(&app).inputs[0].held.is_empty());
    click_mark(&mut h, &mut app, ("field", "extent"));
    click_mark(&mut h, &mut app, ("option", "extent", "depth"));
    type_into(&mut h, &mut app, "depth", "3 mm");
    click_mark(&mut h, &mut app, ("field", "flip"));
    assert_eq!(pending(&app).args()["depth"], "3 mm");
    // The sketch from the browser: the rib runs, 3 deep from the line.
    let sk = app
        .session
        .document
        .features()
        .iter()
        .rev()
        .find(|f| matches!(f.kind, cad_doc::FeatureKind::Sketch(_)))
        .unwrap()
        .id;
    assert!(crate::dialogs::sketch_pick(&mut app, sk));
    h.settle(&mut app, 2);
    let Some(Dialog::FeatureEdit { id, .. }) = app.dialog.clone() else {
        panic!("the rib did not run: {}", app.status)
    };
    assert_eq!(app.session.document.status(id), FeatureStatus::Ok);
    let v1 = volume(&app, tray);
    assert!((v1 - v0 - 16.0 * 3.0 * 2.0).abs() < 1.0, "{v0} -> {v1}");
}

/// Two surface plates 0.05 mm apart (more than Stitch's 0.01 mm): Tolerance
/// is in the waiting dialog, so it is set before the first run and the
/// plates stitch into one body. With them selected first the run fails,
/// and raising Tolerance there stitches them.
#[test]
fn stitch_takes_its_tolerance_before_the_first_run() {
    let plates = |app: &mut CadApp| -> (BodyId, BodyId) {
        let mut plate = |x0: f64, x1: f64| {
            let sk = app.run("sketch.create", json!({"plane": "XY"})).unwrap()["sketch"]
                .as_u64()
                .unwrap();
            app.run(
                "sketch.rectangle",
                json!({"corner1": [x0, 0], "corner2": [x1, 10]}),
            )
            .unwrap();
            app.run("sketch.finish", json!({})).unwrap();
            created(&app.run("surface.patch", json!({"sketch": sk})).unwrap())
        };
        let a = plate(0.0, 10.0);
        let b = plate(10.05, 20.0);
        app.session.selection.clear();
        (a, b)
    };
    // Tolerance first, then the plates clicked in.
    let (mut h, mut app) = new_app(1.0);
    let (a, b) = plates(&mut app);
    run_named(&mut app, "surface.stitch");
    h.settle(&mut app, 2);
    assert_eq!(
        pending(&app)
            .fields
            .iter()
            .find(|f| f.0 == "tolerance")
            .map(|f| f.2.as_str()),
        Some("0.01 mm")
    );
    type_into(&mut h, &mut app, "tolerance", "0.1 mm");
    click_3d(&mut h, &mut app, DVec3::new(5.0, 5.0, 0.0), Modifiers::NONE);
    click_3d(
        &mut h,
        &mut app,
        DVec3::new(15.0, 5.0, 0.0),
        Modifiers::NONE,
    );
    let Some(Dialog::FeatureEdit { id, .. }) = app.dialog.clone() else {
        panic!("Stitch did not run: {}", app.status)
    };
    assert_eq!(app.session.document.status(id), FeatureStatus::Ok);
    let doc = &app.session.document;
    assert!(
        doc.body(a).is_some() != doc.body(b).is_some(),
        "one body is left"
    );
    // Selected first: the default tolerance fails, the dialog says why, and
    // Tolerance there fixes it.
    let (mut h, mut app) = new_app(1.0);
    let (a, b) = plates(&mut app);
    app.session.selection.bodies = vec![a, b];
    run_named(&mut app, "surface.stitch");
    h.settle(&mut app, 2);
    let why = pending(&app).error.clone().expect("the reason");
    assert!(why.contains("stitch tolerance"), "{why}");
    says_nothing_was_kept(&mut h, &mut app);
    type_into(&mut h, &mut app, "tolerance", "0.1 mm");
    let Some(Dialog::FeatureEdit { id, .. }) = app.dialog.clone() else {
        panic!("Stitch did not run again: {}", app.status)
    };
    assert_eq!(app.session.document.status(id), FeatureStatus::Ok);
}

/// Silhouette Split of a sphere in the iso view: the camera's axis (Y)
/// runs through the poles and the first run fails; the waiting dialog's
/// View Direction is Y, and Z there splits the sphere.
#[test]
fn silhouette_split_of_a_sphere_in_the_iso_view_works_by_picking_the_direction() {
    let (mut h, mut app) = new_app(1.0);
    let s = created(
        &app.run("model.sphere", json!({"center": [0, 0, 0], "radius": 10}))
            .unwrap(),
    );
    let n0 = app.session.document.body(s).unwrap().faces.len();
    app.camera
        .set_standard_view(crate::camera::StandardView::Iso);
    app.camera.finish_transition();
    app.session.selection.clear();
    app.session.selection.bodies = vec![s];
    run_named(&mut app, "model.silhouette_split");
    h.settle(&mut app, 2);
    let p = pending(&app);
    assert_eq!(
        p.fields
            .iter()
            .find(|f| f.0 == "direction")
            .map(|f| f.2.as_str()),
        Some("Y"),
        "the camera's axis"
    );
    let why = p.error.clone().expect("the reason");
    assert!(why.contains("view direction"), "{why}");
    says_nothing_was_kept(&mut h, &mut app);
    click_mark(&mut h, &mut app, ("field", "direction"));
    click_mark(&mut h, &mut app, ("option", "direction", "Z"));
    let Some(Dialog::FeatureEdit { id, .. }) = app.dialog.clone() else {
        panic!("the split did not run: {}", app.status)
    };
    assert_eq!(app.session.document.status(id), FeatureStatus::Ok);
    assert!(app.session.document.body(s).unwrap().faces.len() > n0);
}

/// A Hole from a sketch point under the body drills away from it and
/// misses; Flip Direction in the waiting dialog drills into the body.
#[test]
fn a_hole_that_misses_is_fixed_by_flip_in_its_waiting_dialog() {
    let (mut h, mut app) = new_app(1.0);
    let b = created(
        &app.run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": [40, 30, 10]}),
        )
        .unwrap(),
    );
    let v0 = volume(&app, b);
    let plane = app
        .run("model.plane_offset", json!({"base": "XY", "distance": -2}))
        .unwrap()["feature"]["id"]
        .clone();
    let sk = app.run("sketch.create", json!({"plane": plane})).unwrap()["sketch"]
        .as_u64()
        .unwrap() as u32;
    app.run("sketch.point", json!({"at": [20, 15]})).unwrap();
    app.run("sketch.finish", json!({})).unwrap();
    app.session.selection.clear();
    app.session.selection.features = vec![cad_doc::FeatureId(sk)];
    run_named(&mut app, "model.hole");
    h.settle(&mut app, 2);
    let why = pending(&app).error.clone().expect("the reason");
    assert!(why.contains("misses the body"), "{why}");
    says_nothing_was_kept(&mut h, &mut app);
    click_mark(&mut h, &mut app, ("field", "flip"));
    let Some(Dialog::FeatureEdit { id, .. }) = app.dialog.clone() else {
        panic!("the hole did not run: {}", app.status)
    };
    assert_eq!(app.session.document.status(id), FeatureStatus::Ok);
    assert!(volume(&app, b) < v0 - 1.0);
}

/// The note is left out only where it is false: a command run outside a
/// tool dialog (the command search's form, an agent) keeps its failed
/// feature, and says so.
#[test]
fn kept_in_the_timeline_is_said_where_the_feature_is_kept() {
    let (_h, mut app) = new_app(1.0);
    let e = app
        .run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": [0, 20, 10]}),
        )
        .unwrap_err();
    let status = crate::app::status_for_error("model.box", &e);
    assert!(status.contains("kept in the timeline"), "{status}");
    assert!(!status.contains("degenerate input"), "{status}");
    assert!(
        app.session
            .document
            .features()
            .iter()
            .any(|f| app.session.document.status(f.id) == FeatureStatus::Error)
    );
}

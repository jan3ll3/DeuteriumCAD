//! Headless tests of the viewport chrome: the view buttons, the feature
//! dialog and the status bar. They run the real [`CadApp`] UI in a detached
//! egui context (see [`crate::headless`]); no window or GPU is involved.

use crate::app::{CadApp, MODEL_HINT, PlanePick, VIEWPORT_MARGIN};
use crate::dialogs::run_named;
use crate::headless::{self, Headless, enter_sketch, new_app};
use egui::{Id, Rect, vec2};
use serde_json::json;

/// Tolerance for rectangle comparisons, in points.
const EPS: f32 = 0.6;

/// Opens the box feature's dialog with nothing selected, so no properties
/// panel narrows the viewport.
fn open_box_dialog(app: &mut CadApp) {
    run_named(app, "model.box");
    assert!(app.dialog.is_some(), "the box command opens its dialog");
    app.session.selection.clear();
    app.session.revision += 1;
}

/// Selects the newest feature, which shows the properties panel.
fn select_last_feature(app: &mut CadApp) {
    let id = app.session.document.features().last().unwrap().id;
    app.run("select.set", json!({"features": [id.0]})).unwrap();
}

fn feature_dialog_rect(h: &Headless) -> Option<Rect> {
    h.ctx.memory(|m| m.area_rect(Id::new("feature_dialog")))
}

#[test]
fn view_buttons_hug_the_viewport_corner() {
    for ppp in [1.0, 1.5] {
        let (mut h, mut app) = new_app(ppp);
        for sketch in [false, true] {
            if sketch {
                // The properties panel appears and narrows the viewport.
                enter_sketch(&mut h, &mut app);
            }
            let (vp, gizmo) = (app.viewport_rect, app.view_gizmo_rect);
            assert!(vp.is_positive() && gizmo.is_positive(), "{vp:?} {gizmo:?}");
            assert!(
                (gizmo.right() - (vp.right() - VIEWPORT_MARGIN)).abs() < EPS,
                "ppp {ppp} sketch {sketch}: view buttons {gizmo:?} vs viewport {vp:?}"
            );
            assert!((gizmo.top() - (vp.top() + VIEWPORT_MARGIN)).abs() < EPS);
            assert!(vp.contains_rect(gizmo), "{gizmo:?} outside {vp:?}");
        }
    }
}

#[test]
fn view_buttons_stay_inside_a_narrow_window() {
    // The smallest window the application allows is 800 points wide.
    let (mut h, mut app) = headless::app(vec2(800.0, 500.0), 1.0);
    h.settle(&mut app, 3);
    enter_sketch(&mut h, &mut app);
    let (vp, gizmo) = (app.viewport_rect, app.view_gizmo_rect);
    assert!(vp.width() > 200.0 && vp.right() <= 800.0, "{vp:?}");
    assert!(vp.contains_rect(gizmo), "{gizmo:?} outside {vp:?}");
}

#[test]
fn feature_dialog_sits_inside_the_viewport_below_the_view_buttons() {
    for (ppp, with_panel) in [(1.0, false), (1.0, true), (1.5, false), (1.5, true)] {
        let (mut h, mut app) = new_app(ppp);
        open_box_dialog(&mut app);
        if with_panel {
            select_last_feature(&mut app);
        }
        h.settle(&mut app, 4);
        let dialog = feature_dialog_rect(&h).expect("the dialog was shown");
        let (vp, gizmo) = (app.viewport_rect, app.view_gizmo_rect);
        assert!(
            vp.contains_rect(dialog),
            "{dialog:?} outside viewport {vp:?}"
        );
        assert!(
            (dialog.right() - (vp.right() - VIEWPORT_MARGIN)).abs() < EPS,
            "ppp {ppp} panel {with_panel}: dialog {dialog:?} vs viewport {vp:?}"
        );
        assert!(
            dialog.top() >= gizmo.bottom() + VIEWPORT_MARGIN - EPS,
            "dialog {dialog:?} overlaps the view buttons {gizmo:?}"
        );
        assert!(!dialog.intersects(gizmo));
    }
}

#[test]
fn feature_dialog_follows_a_resized_viewport() {
    let (mut h, mut app) = new_app(1.0);
    open_box_dialog(&mut app);
    h.settle(&mut app, 4);
    let before = feature_dialog_rect(&h).unwrap();
    // Selecting the feature shows the properties panel, which narrows the viewport.
    select_last_feature(&mut app);
    h.settle(&mut app, 4);
    let after = feature_dialog_rect(&h).unwrap();
    assert!(
        after.right() < before.right() - 100.0,
        "{before:?} -> {after:?}"
    );
    assert!(app.viewport_rect.contains_rect(after));
}

#[test]
fn status_bar_drops_the_sketch_hint_when_the_sketch_ends() {
    // Finish Sketch from the UI.
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    assert_eq!(
        app.status,
        app.sketch.tool.hint(),
        "sketch mode shows the tool hint"
    );
    run_named(&mut app, "sketch.finish");
    h.settle(&mut app, 2);
    assert_eq!(app.status, MODEL_HINT);

    // A new document, from the menu or from the MCP bridge, which runs
    // commands on the session without going through `CadApp::run`.
    for through_bridge in [false, true] {
        let (mut h, mut app) = new_app(1.0);
        enter_sketch(&mut h, &mut app);
        assert_eq!(app.status, app.sketch.tool.hint());
        if through_bridge {
            cad_api::execute(&mut app.session, "document.new", &json!({})).unwrap();
        } else {
            app.run("document.new", json!({})).unwrap();
        }
        h.settle(&mut app, 2);
        assert!(app.session.active_sketch.is_none());
        assert_eq!(app.status, MODEL_HINT, "bridge: {through_bridge}");
    }

    // Leaving through undo (the sketch feature disappears).
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    app.run("document.undo", json!({})).unwrap();
    h.settle(&mut app, 2);
    assert!(app.session.active_sketch.is_none());
    assert_eq!(app.status, MODEL_HINT);
}

#[test]
fn cancelling_plane_picking_restores_the_model_hint() {
    let (mut h, mut app) = new_app(1.0);
    app.begin_plane_pick(PlanePick::NewSketch);
    h.settle(&mut app, 1);
    assert_eq!(app.status, "Select a plane or planar face");
    app.escape();
    assert_eq!(app.status, MODEL_HINT);
}

#[test]
fn cancelling_a_feature_dialog_leaves_nothing_to_redo() {
    let (mut h, mut app) = new_app(1.0);
    let features = app.session.document.features().len();
    let depth = app.session.document.undo_depth();
    // The box command creates the feature and opens its dialog; edits made
    // while it is open are the live preview.
    open_box_dialog(&mut app);
    let id = app.session.document.features().last().unwrap().id;
    app.run(
        "feature.edit",
        json!({"id": id.0, "changes": {"size": ["30", "20", "10"]}}),
    )
    .unwrap();
    app.run(
        "feature.edit",
        json!({"id": id.0, "changes": {"name": "Block"}}),
    )
    .unwrap();
    h.settle(&mut app, 2);
    assert_eq!(app.session.document.features().len(), features + 1);
    assert!(app.session.document.undo_depth() > depth);
    // Escape cancels: the edits and the new feature are forgotten rather
    // than undone, so Ctrl+Y cannot bring them back.
    app.escape();
    assert!(app.dialog.is_none());
    assert_eq!(app.status, "Cancelled");
    assert_eq!(app.session.document.features().len(), features);
    assert_eq!(app.session.document.undo_depth(), depth);
    assert!(!app.session.document.can_redo());
    let err = app.run("document.redo", json!({})).unwrap_err();
    assert!(err.to_string().contains("nothing to redo"), "{err}");
    assert_eq!(app.session.document.features().len(), features);
}

/// A key press with the command modifier (Ctrl, or Cmd on a Mac) held.
fn ctrl_key(h: &mut Headless, app: &mut CadApp, key: egui::Key) {
    let m = egui::Modifiers::COMMAND;
    let press = |pressed| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: m,
    };
    h.app_frame_with(app, vec![egui::Event::ModifiersChanged(m), press(true)]);
    h.app_frame_with(app, vec![press(false)]);
    h.app_frame_with(
        app,
        vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)],
    );
}

/// Nothing a test does can open a native file dialog on the machine it runs
/// on: an application built for tests has them off, and Ctrl+O, the menu
/// entries and the screenshot chooser only say so in the status bar.
#[test]
fn file_dialogs_stay_shut_under_the_test_harness() {
    // (The precondition comes first: a native dialog would block this test.)
    assert!(!CadApp::headless().allow_native_dialogs);
    let (mut h, mut app) = new_app(1.0);
    assert!(
        !app.allow_native_dialogs,
        "the harness application must not open native dialogs"
    );
    assert!(
        CadApp::headless()
            .with_native_dialogs()
            .allow_native_dialogs,
        "only the explicit opt-in (what main does) turns them on"
    );
    let features = app.session.document.features().len();
    // Ctrl+O: nothing opens, the status bar says why.
    ctrl_key(&mut h, &mut app, egui::Key::O);
    assert!(
        app.status.starts_with("Open: ") && app.status.contains("dialogs are off"),
        "{}",
        app.status
    );
    assert!(app.session.log.iter().any(|m| m.starts_with("Open: ")));
    // Ctrl+S: a new document gets the library's Save dialog (an egui
    // window, not a native one); Save to File is the native dialog.
    app.status.clear();
    ctrl_key(&mut h, &mut app, egui::Key::S);
    assert!(
        matches!(app.dialog, Some(crate::dialogs::Dialog::Library(_))),
        "{:?}",
        app.dialog
    );
    app.dialog = None;
    // The other ways to the dialogs.
    for (what, open) in [
        (
            "Save to File",
            (|a: &mut CadApp| a.save_to_file()) as fn(&mut CadApp),
        ),
        ("Upload", |a| {
            a.data_panel.hub = Some("H".into());
            a.data_panel.location = vec!["P".into()];
            crate::data_panel::upload(a)
        }),
        ("Open", |a| a.open_dialog()),
        ("Import", |a| a.import_dialog()),
        ("Export", |a| a.export_dialog()),
        ("Screenshot", |a| run_named(a, "view.screenshot")),
    ] {
        app.status.clear();
        open(&mut app);
        assert!(
            app.status.starts_with(&format!("{what}: ")),
            "{what}: {}",
            app.status
        );
    }
    // Nothing was loaded, saved or asked for.
    assert!(app.session.path.is_none());
    assert!(app.screenshot.is_none());
    assert_eq!(app.session.document.features().len(), features);
    assert!(app.dialog.is_none());
}

// ----- extrude profile picking ----------------------------------------------

/// The screen position (points) of a point of the XY plane.
fn xy_screen(app: &CadApp, h: &Headless, x: f64, y: f64) -> egui::Pos2 {
    let (px, _) = app
        .camera
        .project(cad_math::DVec3::new(x, y, 0.0))
        .expect("in front of the camera");
    let ppp = h.ctx.pixels_per_point();
    let r = app.viewport_rect;
    egui::pos2(r.min.x + px.x as f32 / ppp, r.min.y + px.y as f32 / ppp)
}

fn click_xy(h: &mut Headless, app: &mut CadApp, x: f64, y: f64) {
    let p = xy_screen(app, h, x, y);
    // Far apart in time: never a double click.
    for _ in 0..40 {
        h.app_frame_with(app, vec![headless::pointer_move(p.x, p.y)]);
    }
    h.app_frame_with(app, vec![headless::pointer_button(p.x, p.y, true)]);
    h.app_frame_with(app, vec![headless::pointer_button(p.x, p.y, false)]);
    h.settle(app, 1);
}

/// A sketch on XY with the given rectangles, finished.
fn sketch_of_rectangles(h: &mut Headless, app: &mut CadApp, rects: &[([f64; 2], [f64; 2])]) {
    enter_sketch(h, app);
    for (a, b) in rects {
        app.run("sketch.rectangle", json!({"corner1": a, "corner2": b}))
            .unwrap();
    }
    app.run("sketch.finish", json!({})).unwrap();
    h.settle(app, 2);
}

fn extrude_state(app: &CadApp) -> (cad_doc::FeatureId, bool, usize, bool) {
    let Some(crate::dialogs::Dialog::FeatureEdit {
        id,
        awaiting_profiles,
        ..
    }) = &app.dialog
    else {
        panic!("no feature dialog");
    };
    let f = app.session.document.feature(*id).unwrap();
    let n = match &f.kind {
        cad_doc::FeatureKind::Extrude(e) => e.profiles.len(),
        _ => panic!("not an extrude"),
    };
    (*id, f.suppressed, n, *awaiting_profiles)
}

#[test]
fn extrude_of_a_sketch_with_one_profile_takes_it_at_once() {
    let (mut h, mut app) = new_app(1.0);
    sketch_of_rectangles(&mut h, &mut app, &[([0.0, 0.0], [20.0, 10.0])]);
    app.start_extrude();
    h.settle(&mut app, 2);
    let (_, suppressed, _, awaiting) = extrude_state(&app);
    assert!(!suppressed && !awaiting);
    assert_eq!(app.session.document.bodies().len(), 1);
}

#[test]
fn extrude_of_several_profiles_waits_for_clicks_inside_them() {
    let (mut h, mut app) = new_app(1.0);
    sketch_of_rectangles(
        &mut h,
        &mut app,
        &[([0.0, 0.0], [20.0, 10.0]), ([40.0, 0.0], [60.0, 10.0])],
    );
    let before = app.session.document.undo_depth();
    app.start_extrude();
    h.settle(&mut app, 2);
    // Nothing is picked: no body yet, OK waits, and creating the feature
    // and setting it aside were one undo step.
    let (id, suppressed, n, awaiting) = extrude_state(&app);
    assert!(suppressed && awaiting && n == 0);
    assert!(app.session.document.bodies().is_empty());
    assert_eq!(app.session.document.undo_depth(), before + 1);
    // A click inside a profile picks it, with no toggle to switch on.
    let depth = app.session.document.undo_depth();
    click_xy(&mut h, &mut app, 10.0, 5.0);
    let (_, suppressed, n, awaiting) = extrude_state(&app);
    assert!(!suppressed && !awaiting && n == 1);
    assert_eq!(app.session.document.bodies().len(), 1);
    assert_eq!(app.session.document.undo_depth(), depth + 1, "one step");
    // A second profile joins; clicking a picked one again removes it.
    click_xy(&mut h, &mut app, 50.0, 5.0);
    assert_eq!(extrude_state(&app).2, 2);
    click_xy(&mut h, &mut app, 10.0, 5.0);
    assert_eq!(extrude_state(&app).2, 1);
    // The last one removed: back to waiting (not silently "All").
    click_xy(&mut h, &mut app, 50.0, 5.0);
    let (_, suppressed, n, awaiting) = extrude_state(&app);
    assert!(suppressed && awaiting && n == 0);
    assert!(app.session.document.bodies().is_empty());
    // Cancel forgets the feature.
    app.escape();
    assert!(app.dialog.is_none());
    assert!(app.session.document.feature(id).is_none());
    assert_eq!(app.session.document.undo_depth(), before);
}

/// PRO-04: the sketch picked in the browser while Extrude waits for its
/// profiles takes all of them at once, as one undo step; a click inside one
/// afterwards removes just that one. A Revolve does not take another
/// sketch's profiles, and with no dialog open the click selects the sketch.
#[test]
fn picking_the_sketch_in_the_browser_takes_all_its_profiles() {
    let (mut h, mut app) = new_app(1.0);
    sketch_of_rectangles(
        &mut h,
        &mut app,
        &[([0.0, 0.0], [20.0, 10.0]), ([40.0, 0.0], [60.0, 10.0])],
    );
    let sk = app.session.document.features()[0].id;
    let click_row = |h: &mut Headless, app: &mut CadApp| {
        h.settle(app, 25);
        let p = crate::ui::marked(&h.ctx, ("row", format!("sketch:{}", sk.0)))
            .expect("the sketch's browser row")
            .center();
        h.app_frame_with(app, vec![headless::pointer_move(p.x, p.y)]);
        h.app_frame_with(app, vec![headless::pointer_button(p.x, p.y, true)]);
        h.app_frame_with(app, vec![headless::pointer_button(p.x, p.y, false)]);
        h.settle(app, 2);
    };
    // No dialog: the click selects the sketch.
    click_row(&mut h, &mut app);
    assert_eq!(app.session.selection.features, vec![sk]);
    app.session.selection.clear();
    app.start_extrude();
    h.settle(&mut app, 2);
    let (id, suppressed, n, awaiting) = extrude_state(&app);
    assert!(suppressed && awaiting && n == 0);
    let depth = app.session.document.undo_depth();
    click_row(&mut h, &mut app);
    let (_, suppressed, n, awaiting) = extrude_state(&app);
    assert!(!suppressed && !awaiting, "the extrude goes live");
    assert_eq!(n, 2, "both profiles");
    assert_eq!(app.session.document.undo_depth(), depth + 1, "one step");
    assert!(app.status.contains("all 2 profiles"), "{}", app.status);
    // Both rectangles extruded: 400 mm² times the height of the bodies.
    let mut volume = 0.0;
    let mut height = 0.0f64;
    for b in app.session.document.bodies().values() {
        assert!(cad_brep::validate::validate(b).is_empty());
        volume += cad_brep::mass_props(&cad_brep::tessellate(b, &cad_geom::TessTol::fine())).volume;
        let bb = b.bbox();
        height = height.max(bb.max.z - bb.min.z);
    }
    assert!(
        (volume - 400.0 * height).abs() < 1e-3 * volume,
        "{volume} for a height of {height}"
    );
    let _ = id;
    // A click inside one profile removes that one only.
    click_xy(&mut h, &mut app, 10.0, 5.0);
    assert_eq!(extrude_state(&app).2, 1);
    // Undo takes back the click, then the whole pick.
    app.run("document.undo", json!({})).unwrap();
    assert_eq!(extrude_state(&app).2, 2);
}

/// PRO-04 from the timeline: the sketch's chip picked while Extrude waits
/// takes all its profiles too.
#[test]
fn picking_the_sketch_in_the_timeline_takes_all_its_profiles() {
    let (mut h, mut app) = new_app(1.0);
    sketch_of_rectangles(
        &mut h,
        &mut app,
        &[
            ([0.0, 0.0], [20.0, 10.0]),
            ([40.0, 0.0], [60.0, 10.0]),
            ([0.0, 20.0], [5.0, 25.0]),
        ],
    );
    let timeline_id = app.session.document.features()[0].id;
    app.start_extrude();
    h.settle(&mut app, 25);
    let (_, _, n, awaiting) = extrude_state(&app);
    assert!(awaiting && n == 0);
    let chip = crate::ui::marked(&h.ctx, ("timeline_feature", timeline_id.0))
        .expect("the sketch timeline icon")
        .center();
    h.app_frame_with(&mut app, vec![headless::pointer_move(chip.x, chip.y)]);
    h.app_frame_with(
        &mut app,
        vec![headless::pointer_button(chip.x, chip.y, true)],
    );
    h.app_frame_with(
        &mut app,
        vec![headless::pointer_button(chip.x, chip.y, false)],
    );
    h.settle(&mut app, 2);
    let (_, suppressed, n, awaiting) = extrude_state(&app);
    assert!(
        !suppressed && !awaiting && n == 3,
        "{n} profiles, {}",
        app.status
    );
}

/// Dumps a picture of an extrude waiting for its profiles, and of one with
/// a profile picked, when `DEUTERIUMCAD_PREVIEW_DIR` is set.
#[test]
fn preview_extrude_profile_picking() {
    let Some(dir) = headless::output_dir() else {
        return;
    };
    let (mut h, mut app) = new_app(1.0);
    sketch_of_rectangles(
        &mut h,
        &mut app,
        &[([0.0, 0.0], [20.0, 10.0]), ([40.0, 0.0], [60.0, 10.0])],
    );
    app.start_extrude();
    h.settle(&mut app, 3);
    let r = app.viewport_rect;
    let crop = |img: &headless::Image, name: &str| {
        img.crop(
            r.min.x as usize,
            r.min.y as usize,
            r.width() as usize,
            r.height() as usize,
        )
        .save_png(&dir.join(name), 1);
    };
    let img = h.app_frame(&mut app);
    crop(&img, "extrude-waiting.png");
    click_xy(&mut h, &mut app, 10.0, 5.0);
    let img = h.app_frame(&mut app);
    crop(&img, "extrude-one-picked.png");
}

// ----- sketch tool keys with no sketch ------------------------------------------

fn press_key(h: &mut Headless, app: &mut CadApp, key: egui::Key) {
    let ev = |pressed| egui::Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    h.app_frame_with(app, vec![ev(true)]);
    h.app_frame_with(app, vec![ev(false)]);
}

#[test]
fn a_sketch_tool_key_with_no_sketch_asks_for_a_plane_then_starts_the_tool() {
    use crate::sketch_mode::SketchTool;
    let (mut h, mut app) = new_app(1.0);
    assert!(app.session.active_sketch.is_none());
    press_key(&mut h, &mut app, egui::Key::L);
    assert_eq!(app.plane_pick, Some(PlanePick::NewSketch));
    assert!(app.status.starts_with("Line"), "{}", app.status);
    app.finish_plane_pick(PlanePick::NewSketch, cad_doc::PlaneRef::XY);
    h.settle(&mut app, 2);
    assert!(app.session.active_sketch.is_some());
    assert!(matches!(app.sketch.tool, SketchTool::Line(_)));
    assert!(app.sketch_tool_after_pick.is_none());
    // Esc during the pick forgets the tool: Create Sketch then starts with
    // the Select tool.
    app.run("sketch.finish", json!({})).unwrap();
    h.settle(&mut app, 2);
    press_key(&mut h, &mut app, egui::Key::C);
    assert!(matches!(
        app.sketch_tool_after_pick,
        Some(SketchTool::Circle(_))
    ));
    app.escape();
    assert!(app.plane_pick.is_none() && app.sketch_tool_after_pick.is_none());
    app.begin_plane_pick(PlanePick::NewSketch);
    app.finish_plane_pick(PlanePick::NewSketch, cad_doc::PlaneRef::YZ);
    h.settle(&mut app, 2);
    assert_eq!(app.sketch.tool, SketchTool::Select);
}

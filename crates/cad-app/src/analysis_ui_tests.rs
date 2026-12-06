//! INSPECT analyses in the app: the ribbon entries, the dialog, the
//! Analysis folder and what each analysis adds to the frame.

use crate::app::CadApp;
use crate::headless::{Headless, new_app};
use crate::ui::{availability, marked, run_action};
use crate::ui_design as d;
use serde_json::json;

/// OK of the open tool dialog (Interference, Compare run on OK).
fn ok(app: &mut CadApp) {
    let d = app.dialog.take().expect("a dialog");
    d.ok(app);
}

fn with_box() -> (Headless, CadApp) {
    let (mut h, mut app) = new_app(1.0);
    app.run(
        "model.box",
        json!({"corner": [0, 0, 0], "size": [20, 20, 10]}),
    )
    .unwrap();
    app.session.selection.clear();
    h.settle(&mut app, 2);
    (h, app)
}

fn analysis_keys(frame: &crate::render::FrameData) -> Vec<u64> {
    frame
        .draws
        .iter()
        .map(|d| d.key)
        .filter(|k| k & (1 << 63) != 0)
        .collect()
}

#[test]
fn the_inspect_analyses_are_available_from_the_ribbon() {
    for e in [
        &d::ZEBRA,
        &d::DRAFT_ANALYSIS,
        &d::CURVATURE_MAP,
        &d::ISOCURVE,
        &d::CURVATURE_COMB,
        &d::ACCESSIBILITY,
        &d::MIN_RADIUS,
        &d::SECTION_ANALYSIS,
        &d::CENTER_OF_MASS,
        &d::ENVIRONMENT_MAP,
        &d::INTERFERENCE,
    ] {
        assert!(availability(e.action).0, "{} is available", e.name);
    }
}

#[test]
fn zebra_opens_its_dialog_and_shades_the_body_until_cancelled() {
    let (mut h, mut app) = with_box();
    run_action(&mut app, d::ZEBRA.action);
    assert!(app.analysis_dialog.is_some(), "the dialog opens");
    assert_eq!(app.session.document.analyses().len(), 1);
    let frame = app.build_frame();
    let body_obj = frame.draws[0].object as usize;
    assert_eq!(frame.objects[body_obj].params[1], 20.0, "20 stripes");
    h.settle(&mut app, 3);
    // The Analysis folder lists it.
    assert!(marked(&h.ctx, ("row", "analysis:Zebra1")).is_some());
    let cancel = marked(&h.ctx, ("analysis_dialog", "Cancel"))
        .unwrap()
        .center();
    h.app_frame_with(
        &mut app,
        vec![crate::headless::pointer_move(cancel.x, cancel.y)],
    );
    h.app_frame_with(
        &mut app,
        vec![crate::headless::pointer_button(cancel.x, cancel.y, true)],
    );
    h.app_frame_with(
        &mut app,
        vec![crate::headless::pointer_button(cancel.x, cancel.y, false)],
    );
    h.settle(&mut app, 2);
    assert!(app.analysis_dialog.is_none());
    assert!(
        app.session.document.analyses().is_empty(),
        "Cancel removes it"
    );
    let frame = app.build_frame();
    assert_eq!(frame.objects[frame.draws[0].object as usize].params[1], 0.0);
}

#[test]
fn draft_replaces_the_body_mesh_with_a_coloured_one() {
    let (mut h, mut app) = with_box();
    run_action(&mut app, d::DRAFT_ANALYSIS.action);
    app.analysis_dialog = None;
    let frame = app.build_frame();
    let keys = analysis_keys(&frame);
    assert_eq!(keys.len(), 1, "the body is drawn with the analysis mesh");
    let up = frame
        .uploads
        .iter()
        .find(|u| u.key == keys[0])
        .expect("uploaded");
    // Top green, sides red (no draft), bottom blue.
    let greens = up
        .vertices
        .iter()
        .filter(|v| v.color[1] > 0.7 && v.color[0] < 0.3)
        .count();
    let reds = up.vertices.iter().filter(|v| v.color[0] > 0.85).count();
    let blues = up.vertices.iter().filter(|v| v.color[2] > 0.9).count();
    assert!(
        greens > 0 && reds > 0 && blues > 0,
        "{greens} {reds} {blues}"
    );
    // The next frame reuses the upload.
    let frame = app.build_frame();
    assert!(frame.uploads.iter().all(|u| u.key != keys[0]));
    assert!(frame.keep.contains(&keys[0]));
    // Hidden: the plain mesh again.
    let id = app.session.document.analyses()[0].id;
    app.run(
        "inspect.analysis_visibility",
        json!({"analysis": id.0, "visible": false}),
    )
    .unwrap();
    assert!(analysis_keys(&app.build_frame()).is_empty());
    h.settle(&mut app, 1);
}

#[test]
fn section_cuts_the_view_and_fills_the_cut() {
    let (_h, mut app) = with_box();
    app.run("inspect.section", json!({"plane": "XY", "offset": 5}))
        .unwrap();
    let frame = app.build_frame();
    let (n, d) = frame.clip.expect("a clip plane");
    assert_eq!(n, [0.0, 0.0, 1.0]);
    assert!((d - 5.0).abs() < 1e-6);
    let cap = analysis_keys(&frame);
    assert_eq!(cap.len(), 1, "a cap");
    let up = frame.uploads.iter().find(|u| u.key == cap[0]).unwrap();
    assert!(up.vertices.iter().all(|v| (v.pos[2] - 5.0).abs() < 1e-3));
    assert!(!frame.lines.is_empty(), "outline and hatch");
}

#[test]
fn center_of_mass_draws_its_glyph_and_isocurves_draw_lines() {
    let (_h, mut app) = with_box();
    let before = app.build_frame().lines.len();
    app.run("inspect.center_of_mass", json!({})).unwrap();
    let after = app.build_frame().lines.len();
    assert!(after > before, "the glyph");
    app.run("inspect.isocurve", json!({"count": 4})).unwrap();
    assert!(app.build_frame().lines.len() > after, "isocurves");
}

#[test]
fn interference_lists_what_overlaps() {
    let (mut h, mut app) = with_box();
    app.run(
        "model.box",
        json!({"corner": [10, 10, 5], "size": [20, 20, 10]}),
    )
    .unwrap();
    app.session.selection.clear();
    run_action(&mut app, d::INTERFERENCE.action);
    // Its dialog: the bodies to check (none: every visible body), then OK.
    assert!(matches!(
        app.dialog,
        Some(crate::dialogs::Dialog::Pending(_))
    ));
    ok(&mut app);
    let r = app.interference.clone().expect("results");
    assert_eq!(r["interferences"].as_array().unwrap().len(), 1);
    h.settle(&mut app, 2);
    app.escape();
    assert!(app.interference.is_none());
}

// ----- audit: every INSPECT analysis entry, its dialog and undo -----

/// Clicks the widget marked `key` (centre of its rectangle).
fn click_mark(h: &mut Headless, app: &mut CadApp, key: (&'static str, &'static str)) {
    let c = marked(&h.ctx, key)
        .unwrap_or_else(|| panic!("nothing marked {key:?}: {}", app.status))
        .center();
    h.app_frame_with(app, vec![crate::headless::pointer_move(c.x, c.y)]);
    h.app_frame_with(app, vec![crate::headless::pointer_button(c.x, c.y, true)]);
    h.app_frame_with(app, vec![crate::headless::pointer_button(c.x, c.y, false)]);
    h.settle(app, 2);
}

#[test]
fn every_analysis_entry_opens_a_dialog_cancel_leaves_nothing_and_ok_is_one_undo_step() {
    for e in [
        &d::ZEBRA,
        &d::DRAFT_ANALYSIS,
        &d::CURVATURE_MAP,
        &d::ISOCURVE,
        &d::ACCESSIBILITY,
        &d::MIN_RADIUS,
        &d::SECTION_ANALYSIS,
        &d::CENTER_OF_MASS,
        &d::ENVIRONMENT_MAP,
    ] {
        let (mut h, mut app) = with_box();
        let depth = app.session.document.undo_depth();
        run_action(&mut app, e.action);
        // The window is sized from the previous frame: let it settle.
        h.settle(&mut app, 5);
        assert!(app.analysis_dialog.is_some(), "{}: no dialog", e.name);
        assert_eq!(app.session.document.analyses().len(), 1, "{}", e.name);
        // Cancel: gone, and nothing left to undo.
        let cancel_at = marked(&h.ctx, ("analysis_dialog", "Cancel"));
        click_mark(&mut h, &mut app, ("analysis_dialog", "Cancel"));
        assert!(
            app.analysis_dialog.is_none(),
            "{}: the Cancel button at {cancel_at:?} did not close it; viewport {:?}",
            e.name,
            app.viewport_rect
        );
        assert!(app.session.document.analyses().is_empty(), "{}", e.name);
        assert_eq!(
            app.session.document.undo_depth(),
            depth,
            "{}: Cancel left an undo step",
            e.name
        );
        // OK keeps it as one undo step, however the dialog changed it.
        run_action(&mut app, e.action);
        h.settle(&mut app, 5);
        let id = app.analysis_dialog.as_ref().unwrap().id;
        for (k, v) in [
            ("opacity", json!(40)),
            ("opacity", json!(60)),
            ("hatch", json!(false)),
        ] {
            // A change the kind does not have is ignored by the command.
            let _ = app.run("inspect.analysis_edit", json!({"analysis": id.0, k: v}));
        }
        click_mark(&mut h, &mut app, ("analysis_dialog", "OK"));
        assert!(app.analysis_dialog.is_none(), "{}", e.name);
        assert_eq!(app.session.document.analyses().len(), 1, "{}", e.name);
        assert_eq!(
            app.session.document.undo_depth(),
            depth + 1,
            "{}: OK is more than one undo step",
            e.name
        );
        app.run("document.undo", json!({})).unwrap();
        assert!(
            app.session.document.analyses().is_empty(),
            "{}: one undo removes it",
            e.name
        );
    }
}

#[test]
fn editing_an_analysis_cancel_restores_and_ok_is_one_step() {
    let (mut h, mut app) = with_box();
    run_action(&mut app, d::ZEBRA.action);
    h.settle(&mut app, 2);
    click_mark(&mut h, &mut app, ("analysis_dialog", "OK"));
    let id = app.session.document.analyses()[0].id;
    let depth = app.session.document.undo_depth();
    let repeats = |app: &CadApp| -> u64 {
        match &app.session.document.analyses()[0].kind {
            cad_doc::analysis::AnalysisKind::Zebra { repeats, .. } => *repeats as u64,
            k => panic!("{k:?}"),
        }
    };
    assert_eq!(repeats(&app), 20);
    // Edit, change twice, Cancel: back to 20 with nothing to undo.
    crate::analysis_ui::edit(&mut app, id);
    h.settle(&mut app, 2);
    for n in [30, 40] {
        app.run(
            "inspect.analysis_edit",
            json!({"analysis": id.0, "repeats": n}),
        )
        .unwrap();
    }
    click_mark(&mut h, &mut app, ("analysis_dialog", "Cancel"));
    assert_eq!(repeats(&app), 20);
    assert_eq!(app.session.document.undo_depth(), depth);
    // OK keeps the change as one step.
    crate::analysis_ui::edit(&mut app, id);
    h.settle(&mut app, 2);
    for n in [30, 40] {
        app.run(
            "inspect.analysis_edit",
            json!({"analysis": id.0, "repeats": n}),
        )
        .unwrap();
    }
    click_mark(&mut h, &mut app, ("analysis_dialog", "OK"));
    assert_eq!(repeats(&app), 40);
    assert_eq!(app.session.document.undo_depth(), depth + 1);
    app.run("document.undo", json!({})).unwrap();
    assert_eq!(repeats(&app), 20);
}

#[test]
fn zebra_starts_with_its_defaults() {
    // IN-11: Vertical, 20 repeats, opacity 100 %, stripes not locked.
    let (_h, mut app) = with_box();
    run_action(&mut app, d::ZEBRA.action);
    let a = &app.session.document.analyses()[0];
    match &a.kind {
        cad_doc::analysis::AnalysisKind::Zebra {
            horizontal,
            repeats,
            opacity,
            locked,
        } => {
            assert!(!horizontal && *repeats == 20 && *opacity == 1.0 && !locked);
        }
        k => panic!("{k:?}"),
    }
}

#[test]
fn the_comb_needs_edges_and_says_so() {
    let (mut h, mut app) = with_box();
    run_action(&mut app, d::CURVATURE_COMB.action);
    h.settle(&mut app, 1);
    // Its dialog asks for the edges.
    assert!(app.analysis_dialog.is_none());
    assert!(matches!(
        app.dialog,
        Some(crate::dialogs::Dialog::Pending(_))
    ));
    assert!(
        app.status.to_lowercase().contains("select the edges"),
        "{}",
        app.status
    );
    assert!(app.session.document.analyses().is_empty());
    // With an edge selected it opens.
    let body = *app.session.document.bodies().keys().next().unwrap();
    let b = app.session.document.body(body).unwrap();
    let (_, e) = b.edges.iter().next().unwrap();
    app.session.selection.edges = vec![cad_api::EdgeRef { body, name: e.name }];
    run_action(&mut app, d::CURVATURE_COMB.action);
    h.settle(&mut app, 1);
    assert!(app.analysis_dialog.is_some(), "{}", app.status);
}

#[test]
fn the_interference_window_says_when_nothing_overlaps_and_selects_a_pair_on_click() {
    let (mut h, mut app) = with_box();
    app.run(
        "model.box",
        json!({"corner": [100, 0, 0], "size": [10, 10, 10]}),
    )
    .unwrap();
    app.session.selection.clear();
    run_action(&mut app, d::INTERFERENCE.action);
    ok(&mut app);
    h.settle(&mut app, 2);
    let texts: Vec<String> = h
        .app_texts_with(&mut app, vec![])
        .into_iter()
        .map(|t| t.text)
        .collect();
    assert!(
        texts.iter().any(|t| t == "No interferences detected."),
        "{texts:?}"
    );
    app.escape();
    // An overlapping third body: a group, and a click on it selects both.
    app.run(
        "model.box",
        json!({"corner": [10, 10, 5], "size": [20, 20, 10]}),
    )
    .unwrap();
    app.session.selection.clear();
    run_action(&mut app, d::INTERFERENCE.action);
    ok(&mut app);
    h.settle(&mut app, 2);
    let link = h
        .app_texts_with(&mut app, vec![])
        .into_iter()
        .find(|t| t.text.contains(" / "))
        .expect("a row naming the two bodies")
        .rect
        .center();
    h.app_frame_with(
        &mut app,
        vec![crate::headless::pointer_move(link.x, link.y)],
    );
    h.app_frame_with(
        &mut app,
        vec![crate::headless::pointer_button(link.x, link.y, true)],
    );
    h.app_frame_with(
        &mut app,
        vec![crate::headless::pointer_button(link.x, link.y, false)],
    );
    h.settle(&mut app, 2);
    assert_eq!(app.session.selection.bodies.len(), 2);
}

#[test]
fn an_open_analysis_dialog_changes_nothing_by_itself() {
    for e in [
        &d::ZEBRA,
        &d::DRAFT_ANALYSIS,
        &d::CURVATURE_MAP,
        &d::ISOCURVE,
        &d::ACCESSIBILITY,
        &d::MIN_RADIUS,
        &d::SECTION_ANALYSIS,
        &d::CENTER_OF_MASS,
        &d::ENVIRONMENT_MAP,
    ] {
        let (mut h, mut app) = with_box();
        run_action(&mut app, e.action);
        h.settle(&mut app, 2);
        let depth = app.session.document.undo_depth();
        let before = app.session.document.analyses().to_vec();
        h.settle(&mut app, 4);
        assert_eq!(
            app.session.document.undo_depth(),
            depth,
            "{}: the open dialog keeps editing the analysis",
            e.name
        );
        assert_eq!(app.session.document.analyses(), &before[..], "{}", e.name);
    }
}

fn painted(h: &mut Headless, app: &mut CadApp) -> Vec<String> {
    h.app_texts_with(app, vec![])
        .into_iter()
        .map(|t| t.text)
        .collect()
}

#[test]
fn feature_statistics_toggles_and_lists_the_slowest_first() {
    let (mut h, mut app) = with_box();
    app.run(
        "model.cylinder",
        json!({"base": [50.0, 0.0, 0.0], "radius": 5, "height": 10}),
    )
    .unwrap();
    assert!(!app.show_feature_stats);
    run_action(&mut app, d::FEATURE_STATS.action);
    assert!(app.show_feature_stats);
    h.settle(&mut app, 3);
    let texts = painted(&mut h, &mut app);
    assert!(texts.iter().any(|t| t == "Feature Statistics"), "{texts:?}");
    assert!(texts.iter().any(|t| t.starts_with("Total ")), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Box1"), "{texts:?}");
    // The entry shows as active while the window is open; again closes it.
    assert!(crate::ui_design::app_active(
        &app,
        crate::ui_design::AppAction::FeatureStats
    ));
    run_action(&mut app, d::FEATURE_STATS.action);
    assert!(!app.show_feature_stats);
}

#[test]
fn display_component_colors_and_face_groups_toggle_with_a_status() {
    let (mut h, mut app) = with_box();
    app.run(
        "model.box",
        json!({"corner": [40, 0, 0], "size": [10, 10, 10]}),
    )
    .unwrap();
    app.session.selection.clear();
    h.settle(&mut app, 2);
    let colours = |app: &mut CadApp| -> Vec<[u32; 3]> {
        let f = app.build_frame();
        let mut v: Vec<[u32; 3]> = f
            .draws
            .iter()
            .map(|dr| {
                let c = f.objects[dr.object as usize].color;
                [c[0].to_bits(), c[1].to_bits(), c[2].to_bits()]
            })
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    assert_eq!(colours(&mut app).len(), 1, "both bodies in the body colour");
    run_action(&mut app, d::COMPONENT_COLORS.action);
    assert!(
        app.component_colors && app.status.contains("on"),
        "{}",
        app.status
    );
    assert_eq!(colours(&mut app).len(), 2, "a colour per body");
    run_action(&mut app, d::COMPONENT_COLORS.action);
    assert!(!app.component_colors && app.status.contains("off"));
    assert_eq!(colours(&mut app).len(), 1);
    run_action(&mut app, d::FACE_GROUP_DISPLAY.action);
    assert!(
        !app.show_face_groups && app.status.contains("off"),
        "{}",
        app.status
    );
    run_action(&mut app, d::FACE_GROUP_DISPLAY.action);
    assert!(app.show_face_groups && app.status.contains("on"));
}

#[test]
fn validate_and_compare_report_in_the_status_bar() {
    let (mut h, mut app) = with_box();
    let r = app
        .run(
            "model.box",
            json!({"corner": [10, 10, 5], "size": [20, 20, 10]}),
        )
        .unwrap();
    let second = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
    app.session.selection.clear();
    h.settle(&mut app, 2);
    run_action(&mut app, d::VALIDATE.action);
    assert!(
        app.status.contains("2 bodies, no problems"),
        "{}",
        app.status
    );
    // Compare's dialog asks for the two bodies.
    run_action(&mut app, d::COMPARE.action);
    assert!(
        app.status.contains("select the first body"),
        "{}",
        app.status
    );
    let first = *app.session.document.bodies().keys().next().unwrap();
    app.session.selection.bodies = vec![first, second];
    run_action(&mut app, d::COMPARE.action);
    ok(&mut app);
    assert!(
        app.status.contains("adds") && app.status.contains("lacks"),
        "{}",
        app.status
    );
}

#[test]
fn the_dependencies_window_lists_parents_and_children() {
    let (mut h, mut app) = with_box();
    let p1 = app
        .run("model.plane_offset", json!({"base": "XY", "distance": 5}))
        .unwrap();
    let id1 = p1["feature"]["id"].as_u64().unwrap();
    app.run("model.plane_offset", json!({"base": id1, "distance": 5}))
        .unwrap();
    app.dependencies_of = Some(cad_doc::FeatureId(id1 as u32));
    h.settle(&mut app, 3);
    let texts = painted(&mut h, &mut app);
    assert!(
        texts.iter().any(|t| t == "Dependencies of Plane1"),
        "{texts:?}"
    );
    assert!(texts.iter().any(|t| t.starts_with("Children")), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Plane2"), "{texts:?}");
}

#[test]
fn include_coincident_faces_lists_touching_bodies_in_the_results_window() {
    let (mut h, mut app) = with_box();
    // A block against the box's x = 20 face, the same height and depth.
    app.run(
        "model.box",
        json!({"corner": [20, 0, 0], "size": [10, 20, 10]}),
    )
    .unwrap();
    app.session.selection.clear();
    run_action(&mut app, d::INTERFERENCE.action);
    ok(&mut app);
    h.settle(&mut app, 3);
    let texts = painted(&mut h, &mut app);
    assert!(
        texts.iter().any(|t| t == "No interferences detected."),
        "{texts:?}"
    );
    // Include Coincident Faces: the touching pair appears with no volume.
    click_mark(&mut h, &mut app, ("interference", "Coincident"));
    h.settle(&mut app, 2);
    let texts = painted(&mut h, &mut app);
    assert!(texts.iter().any(|t| t == "coincident, 0 mm³"), "{texts:?}");
    assert!(texts.iter().all(|t| t != "No interferences detected."));
    // The bodies checked are remembered even after a click selected others.
    click_mark(&mut h, &mut app, ("interference", "Coincident"));
    h.settle(&mut app, 2);
    let texts = painted(&mut h, &mut app);
    assert!(
        texts.iter().any(|t| t == "No interferences detected."),
        "{texts:?}"
    );
}

#[test]
fn the_interference_window_names_the_pairs_it_could_not_check() {
    let (mut h, mut app) = with_box();
    app.interference = Some(json!({
        "interferences": [],
        "failed": [{"bodies": ["1:0", "2:0"], "error": "mesh bodies cannot be intersected"}],
        "bodies": ["1:0", "2:0"],
        "coincident": false,
        "pairs_checked": 1,
        "message": "Not checked: 1 pair(s) could not be checked."
    }));
    h.settle(&mut app, 3);
    let texts = painted(&mut h, &mut app);
    assert!(
        texts.iter().all(|t| t != "No interferences detected."),
        "{texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "1 pair(s) could not be checked:"),
        "{texts:?}"
    );
    // The bodies by the names the browser shows, not their ids.
    let name = |id: &str| {
        app.session
            .body_name(cad_api::parse_body_id(&json!(id)).unwrap())
    };
    let row = format!(
        "{} / {}: mesh bodies cannot be intersected",
        name("1:0"),
        name("2:0")
    );
    assert!(!row.contains("1:0"), "{row}");
    assert!(texts.contains(&row), "{row} in {texts:?}");
}

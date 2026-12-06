//! Headless tests of the selection fields of the feature dialogs (SEL-12 to
//! SEL-16): Fillet, Chamfer, Shell, Press Pull and Replace Face picked in
//! the viewport, on the scene of `crate::selection_tests`.

use super::*;
use crate::selection_tests::*;
use cad_doc::{FaceEditKind, GeomRef};
use cad_math::DVec3;
use egui::Modifiers;

fn texts(s: &mut Scene) -> Vec<String> {
    s.h.app_texts_with(&mut s.app, vec![])
        .into_iter()
        .map(|t| t.text)
        .collect()
}

fn says(s: &mut Scene, what: &str) -> bool {
    texts(s).iter().any(|t| t == what)
}

/// The feature the open dialog edits.
fn editing(s: &Scene) -> FeatureId {
    match &s.app.dialog {
        Some(Dialog::FeatureEdit { id, .. }) => *id,
        other => panic!("no feature dialog: {other:?} ({})", s.app.status),
    }
}

fn blend_edges_of(s: &Scene, id: FeatureId) -> Vec<TopoName> {
    match &s.app.session.document.feature(id).unwrap().kind {
        FeatureKind::Blend(b) => b.edges.clone(),
        k => panic!("not a blend: {k:?}"),
    }
}

fn faces_of(s: &Scene, id: FeatureId) -> Vec<TopoName> {
    match &s.app.session.document.feature(id).unwrap().kind {
        FeatureKind::FaceEdit(fe) => fe.faces.clone(),
        k => panic!("not a face edit: {k:?}"),
    }
}

fn volume(s: &Scene, b: BodyId) -> f64 {
    let body = s.app.session.document.body(b).unwrap();
    let (mesh, _) = cad_brep::tessellate_with_cache(body, &cad_geom::TessTol::fine());
    cad_brep::mass_props(&mesh).volume
}

const TOP_FRONT: DVec3 = DVec3::new(15.0, 0.0, 10.0);
const BOTTOM_FRONT: DVec3 = DVec3::new(15.0, 0.0, 0.0);
// Away from both visible edges and rear edges projected through the face.
const BOX_TOP: DVec3 = DVec3::new(20.0, 5.0, 10.0);
const BOX_FRONT: DVec3 = DVec3::new(12.0, 0.0, 5.0);

/// SEL-44, and Janelle's decision of 2026-10-13 (`solid-modify-construct.md`
/// 1.2, "Edges through faces"): a Fillet or Chamfer edges field takes an
/// edge hidden behind the face under the pointer. Intended, not a defect:
/// keep this test.
#[test]
fn blend_edges_hover_and_select_through_a_face_with_face_fallback() {
    for command in ["model.fillet", "model.chamfer"] {
        let mut s = scene();
        let wanted = edge_ref(&s.app, s.bx, TOP_FRONT).name;
        let r = s
            .app
            .run(
                "model.box",
                json!({"corner": [0,-10,19], "size": [30,20,2]}),
            )
            .unwrap();
        let shield = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
        s.app
            .camera
            .set_standard_view(crate::camera::StandardView::Top);
        s.app.fit_view();
        s.app.camera.finish_transition();
        s.h.settle(&mut s.app, 30);
        let at = screen(&s.app, TOP_FRONT);
        hover_at(&mut s.h, &mut s.app, at);
        assert_eq!(
            s.app.hover.unwrap().body,
            shield,
            "normal picking remains occluded"
        );
        crate::dialogs::run_named(&mut s.app, command);
        s.h.settle(&mut s.app, 30);
        let at = screen(&s.app, TOP_FRONT);
        hover_at(&mut s.h, &mut s.app, at);
        let hit = s.app.hover.unwrap();
        assert_eq!(hit.body, s.bx, "{command}: {hit:?}");
        assert_eq!(
            s.app.scene.bodies[&s.bx].body.edges[hit.edge.unwrap()].name,
            wanted
        );
        let mut frame = FrameData::default();
        super::decorate(&mut s.app, &mut frame);
        assert!(
            frame.wide_lines.iter().any(|v| v.params[3] == 2.0),
            "through-face highlight"
        );
        click_with(&mut s.h, &mut s.app, at, Modifiers::NONE);
        assert_eq!(blend_edges_of(&s, editing(&s)), vec![wanted]);
        let face_at = screen(&s.app, DVec3::new(15.0, -5.0, 21.0));
        hover_at(&mut s.h, &mut s.app, face_at);
        assert!(
            s.app
                .hover
                .is_some_and(|h| h.body == shield && h.face.is_some()),
            "faces remain selectable"
        );
    }
}

#[test]
fn sel_12_13_fillet_waits_for_edges_then_clicks_add_and_remove_them() {
    let mut s = scene();
    let n = s.app.session.document.features().len();
    let depth = s.app.session.document.undo_depth();
    crate::dialogs::run_named(&mut s.app, "model.fillet");
    assert!(
        matches!(s.app.dialog, Some(Dialog::Pending(_))),
        "{}",
        s.app.status
    );
    assert_eq!(s.app.session.document.features().len(), n, "no feature yet");
    s.h.settle(&mut s.app, 3);
    assert!(crate::ui::marked(&s.h.ctx, ("selector", "edges")).is_some());
    assert!(says(&mut s, "Select"));
    let whole = volume(&s, s.bx);
    // The edges as the box has them before the fillet.
    let e1 = edge_ref(&s.app, s.bx, TOP_FRONT).name;
    let e2 = edge_ref(&s.app, s.bx, BOTTOM_FRONT).name;
    // The first edge makes the fillet.
    click_3d(&mut s.h, &mut s.app, TOP_FRONT, Modifiers::NONE);
    let id = editing(&s);
    assert_eq!(blend_edges_of(&s, id), vec![e1]);
    assert!(says(&mut s, "1 edge"), "{:?}", texts(&mut s));
    let one = volume(&s, s.bx);
    assert!(one < whole);
    // Another edge: two, and the preview rounds both.
    click_3d(&mut s.h, &mut s.app, BOTTOM_FRONT, Modifiers::NONE);
    assert_eq!(blend_edges_of(&s, id), vec![e1, e2]);
    assert!(says(&mut s, "2 edges"));
    assert!(volume(&s, s.bx) < one);
    // Ctrl+click takes one away; so does a plain click on a held edge.
    click_3d(&mut s.h, &mut s.app, TOP_FRONT, Modifiers::COMMAND);
    assert_eq!(blend_edges_of(&s, id), vec![e2]);
    // A face adds all its edges (the top's four).
    click_3d(&mut s.h, &mut s.app, BOX_TOP, Modifiers::NONE);
    assert_eq!(
        blend_edges_of(&s, id).len(),
        5,
        "{:?}",
        blend_edges_of(&s, id)
    );
    assert!(says(&mut s, "5 edges"));
    // Shift only adds: Shift on a held face leaves it.
    click_3d(&mut s.h, &mut s.app, BOX_TOP, Modifiers::SHIFT);
    assert_eq!(blend_edges_of(&s, id).len(), 5);
    // OK: one undo step for the command and every pick.
    let d = s.app.dialog.take().unwrap();
    d.ok(&mut s.app);
    assert_eq!(s.app.session.document.undo_depth(), depth + 1);
    s.app.run("document.undo", json!({})).unwrap();
    assert_eq!(s.app.session.document.features().len(), n);
}

#[test]
fn sel_13_the_last_edge_clicked_away_leaves_the_fillet_waiting() {
    let mut s = scene();
    crate::dialogs::run_named(&mut s.app, "model.chamfer");
    click_3d(&mut s.h, &mut s.app, TOP_FRONT, Modifiers::NONE);
    let id = editing(&s);
    click_3d(&mut s.h, &mut s.app, TOP_FRONT, Modifiers::NONE);
    assert!(
        matches!(
            s.app.dialog,
            Some(Dialog::FeatureEdit {
                awaiting_profiles: true,
                ..
            })
        ),
        "OK waits for an edge"
    );
    assert!(s.app.session.document.feature(id).unwrap().suppressed);
    // A new pick brings it back with that edge alone.
    click_3d(&mut s.h, &mut s.app, BOTTOM_FRONT, Modifiers::NONE);
    assert!(!s.app.session.document.feature(id).unwrap().suppressed);
    assert_eq!(blend_edges_of(&s, id).len(), 1);
    // Cancel: nothing left.
    let n = s.app.session.document.features().len();
    let d = s.app.dialog.take().unwrap();
    d.cancel(&mut s.app);
    assert_eq!(s.app.session.document.features().len(), n - 1);
}

#[test]
fn sel_14_the_tangent_chain_box_of_the_fillet_dialog() {
    let mut s = scene();
    crate::dialogs::run_named(&mut s.app, "model.fillet");
    // The block's top front edge runs into the round's arc.
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(8.0, 40.0, 10.0),
        Modifiers::NONE,
    );
    let id = editing(&s);
    assert!(says(&mut s, "3 edges"), "{:?}", texts(&mut s));
    s.h.settle(&mut s.app, 2);
    let tick = crate::ui::marked(&s.h.ctx, ("field", "tangent_chain")).expect("Tangent Chain");
    click_with(&mut s.h, &mut s.app, tick.center(), Modifiers::NONE);
    assert!(says(&mut s, "1 edge"), "{:?}", texts(&mut s));
    assert!(matches!(
        &s.app.session.document.feature(id).unwrap().kind,
        FeatureKind::Blend(b) if !b.tangent_chain
    ));
}

#[test]
fn sel_15_shell_and_press_pull_take_their_faces_in_the_viewport() {
    let mut s = scene();
    crate::dialogs::run_named(&mut s.app, "model.shell");
    assert!(matches!(s.app.dialog, Some(Dialog::Pending(_))));
    click_3d(&mut s.h, &mut s.app, BOX_TOP, Modifiers::NONE);
    let id = editing(&s);
    let (top, front) = (
        face_ref(&s.app, s.bx, BOX_TOP).name,
        face_ref(&s.app, s.bx, BOX_FRONT).name,
    );
    assert_eq!(faces_of(&s, id), vec![top]);
    let one = volume(&s, s.bx);
    click_3d(&mut s.h, &mut s.app, BOX_FRONT, Modifiers::NONE);
    assert_eq!(faces_of(&s, id), vec![top, front]);
    assert!(says(&mut s, "2 faces"));
    assert!((volume(&s, s.bx) - one).abs() > 1e-6, "the preview follows");
    click_3d(&mut s.h, &mut s.app, BOX_TOP, Modifiers::COMMAND);
    assert_eq!(faces_of(&s, id), vec![front]);
    let d = s.app.dialog.take().unwrap();
    d.ok(&mut s.app);

    // Press Pull with nothing selected: the first face makes an Offset
    // Face, and its dialog takes more faces.
    crate::dialogs::run_named(&mut s.app, "model.press_pull");
    assert!(
        matches!(s.app.dialog, Some(Dialog::Pending(_))),
        "{}",
        s.app.status
    );
    let cyl_top = DVec3::new(50.0, 10.0, 12.0);
    click_3d(&mut s.h, &mut s.app, cyl_top, Modifiers::NONE);
    let id = editing(&s);
    assert!(matches!(
        &s.app.session.document.feature(id).unwrap().kind,
        FeatureKind::FaceEdit(fe) if matches!(fe.kind, FaceEditKind::Offset { .. })
    ));
    assert_eq!(faces_of(&s, id).len(), 1);
}

#[test]
fn sel_16_clicking_a_field_makes_it_the_active_one() {
    let mut s = scene();
    s.app.origin.set_all(false);
    let plane = s
        .app
        .run("model.plane_offset", json!({"base": "XY", "distance": 12}))
        .unwrap()["feature"]["id"]
        .as_u64()
        .unwrap();
    let top = face_ref(&s.app, s.bx, BOX_TOP);
    let r = s
        .app
        .run(
            "model.replace_face",
            json!({"faces": [face_str(top)], "target": plane}),
        )
        .unwrap();
    let id = FeatureId(r["feature"]["id"].as_u64().unwrap() as u32);
    s.app
        .run("feature.visibility", json!({"id": plane, "visible": false}))
        .unwrap();
    s.app.dialog = Some(Dialog::feature_edit(&s.app.session, id, false));
    s.h.settle(&mut s.app, 3);
    assert!(matches!(
        s.app.dialog,
        Some(Dialog::FeatureEdit {
            active: Some(0),
            ..
        })
    ));
    // The Target Face field, then the block's top (z = 10): the box's top
    // goes back down to it, and the source face stays.
    let field = crate::ui::marked(&s.h.ctx, ("selector", "target")).expect("Target Face");
    click_with(&mut s.h, &mut s.app, field.center(), Modifiers::NONE);
    assert!(matches!(
        s.app.dialog,
        Some(Dialog::FeatureEdit {
            active: Some(1),
            ..
        })
    ));
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(8.0, 50.0, 10.0),
        Modifiers::NONE,
    );
    let FeatureKind::FaceEdit(fe) = &s.app.session.document.feature(id).unwrap().kind else {
        panic!()
    };
    assert_eq!(fe.faces, vec![top.name]);
    let FaceEditKind::Replace { target } = &fe.kind else {
        panic!()
    };
    assert!(
        matches!(target, GeomRef::Plane(cad_doc::PlaneRef::Face { body, .. }) if body.0 == s.block)
            || matches!(target, GeomRef::Face { body, .. } if body.0 == s.block),
        "{target:?}"
    );
    let bb = s.app.session.document.body(s.bx).unwrap().bbox();
    assert!((bb.max.z - 10.0).abs() < 1e-6, "{bb:?}");
}

#[test]
fn sel_15_draft_offset_plane_and_extend_fields_take_their_picks() {
    let mut s = scene();
    // Draft with nothing selected waits for faces; two walls (named as the
    // box has them before the draft tilts them).
    let right = DVec3::new(30.0, 10.0, 5.0);
    let (front, right_face) = (
        face_ref(&s.app, s.bx, BOX_FRONT).name,
        face_ref(&s.app, s.bx, right).name,
    );
    crate::dialogs::run_named(&mut s.app, "model.draft");
    assert!(
        matches!(s.app.dialog, Some(Dialog::Pending(_))),
        "{}",
        s.app.status
    );
    click_3d(&mut s.h, &mut s.app, BOX_FRONT, Modifiers::NONE);
    let id = editing(&s);
    click_3d(&mut s.h, &mut s.app, right, Modifiers::SHIFT);
    assert_eq!(faces_of(&s, id), vec![front, right_face]);
    let d = s.app.dialog.take().unwrap();
    d.ok(&mut s.app);

    // Offset Plane's Reference: a click on the box's top puts the plane
    // its offset above it.
    s.app.origin.set_all(false);
    let r = s
        .app
        .run("model.plane_offset", json!({"base": "XY", "distance": 5}))
        .unwrap();
    let plane = FeatureId(r["feature"]["id"].as_u64().unwrap() as u32);
    s.app.dialog = Some(Dialog::feature_edit(&s.app.session, plane, true));
    s.h.settle(&mut s.app, 2);
    click_3d(&mut s.h, &mut s.app, BOX_TOP, Modifiers::NONE);
    let at = s.app.session.document.plane_of(plane).unwrap().origin;
    assert!((at.z - 15.0).abs() < 1e-6, "{at:?} ({})", s.app.status);
    let d = s.app.dialog.take().unwrap();
    d.ok(&mut s.app);

    // SURFACE Extend: the Edges field of a sheet takes a second open edge.
    let sk = s.app.run("sketch.create", json!({"plane": "XY"})).unwrap()["sketch"].clone();
    s.app
        .run(
            "sketch.rectangle",
            json!({"corner1": [0, -30], "corner2": [20, -20]}),
        )
        .unwrap();
    s.app.run("sketch.finish", json!({})).unwrap();
    let r = s.app.run("surface.patch", json!({"sketch": sk})).unwrap();
    let sheet = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
    let e1 = edge_ref(&s.app, sheet, DVec3::new(10.0, -30.0, 0.0));
    let r = s
        .app
        .run(
            "surface.extend",
            json!({"edges": [edge_str(e1)], "distance": 2}),
        )
        .unwrap();
    let ext = FeatureId(r["feature"]["id"].as_u64().unwrap() as u32);
    s.app.dialog = Some(Dialog::feature_edit(&s.app.session, ext, true));
    s.app.session.selection.clear();
    s.app.fit_view();
    s.h.settle(&mut s.app, 3);
    let e2 = edge_ref(&s.app, sheet, DVec3::new(20.0, -25.0, 0.0));
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(20.0, -25.0, 0.0),
        Modifiers::NONE,
    );
    match &s.app.session.document.feature(ext).unwrap().kind {
        FeatureKind::SurfaceEdit(se) => {
            assert_eq!(se.edges, vec![e1.name, e2.name], "{}", s.app.status)
        }
        k => panic!("{k:?}"),
    }
}

/// The screen point `px` pixels from the screen point of `on` towards that
/// of `towards`.
fn nudge(app: &CadApp, on: DVec3, towards: DVec3, px: f32) -> egui::Pos2 {
    let (a, b) = (screen(app, on), screen(app, towards));
    a + (b - a).normalized() * px
}

#[test]
fn sel_29_a_double_click_in_a_field_adds_a_loop_or_the_tangent_faces() {
    let mut s = scene();
    // Fillet: an edge, then a double-click on the box's top right edge just
    // inside the top face adds the top face's loop.
    crate::dialogs::run_named(&mut s.app, "model.fillet");
    click_3d(&mut s.h, &mut s.app, TOP_FRONT, Modifiers::NONE);
    let id = editing(&s);
    let top_loop: Vec<TopoName> = {
        let b = s.app.pick_scene.bodies.get(&s.bx).unwrap().body.clone();
        let top = b
            .faces
            .iter()
            .find(|(_, f)| f.surface.distance(BOX_TOP) < 1e-9)
            .map(|(id, _)| id)
            .unwrap();
        b.face_edges(top)
            .into_iter()
            .map(|e| b.edges[e].name)
            .collect()
    };
    s.h.settle(&mut s.app, 2);
    let at = nudge(
        &s.app,
        DVec3::new(30.0, 10.0, 10.0),
        DVec3::new(25.0, 10.0, 10.0),
        2.0,
    );
    crate::selection_tests::double_click(&mut s.h, &mut s.app, at);
    let mut held = blend_edges_of(&s, id);
    held.sort();
    let mut want = top_loop.clone();
    want.sort();
    assert_eq!(held, want, "{}", s.app.status);
    let d = s.app.dialog.take().unwrap();
    d.cancel(&mut s.app);

    // Shell: the block's top, then a double-click on the round adds the
    // faces it blends into.
    crate::dialogs::run_named(&mut s.app, "model.shell");
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(8.0, 50.0, 10.0),
        Modifiers::NONE,
    );
    let id = editing(&s);
    let r2 = 3.0 / 2f64.sqrt();
    s.h.settle(&mut s.app, 2);
    let at = screen(&s.app, DVec3::new(17.0 + r2, 43.0 - r2, 5.0));
    crate::selection_tests::double_click(&mut s.h, &mut s.app, at);
    assert_eq!(
        faces_of(&s, id).len(),
        4,
        "top, round, front, right: {}",
        s.app.status
    );
}

fn field_active(s: &Scene) -> bool {
    matches!(
        s.app.dialog,
        Some(Dialog::FeatureEdit {
            active: Some(0),
            ..
        })
    )
}

#[test]
fn sel_38_the_fillet_field_keeps_taking_clicks_that_wander() {
    let mut s = scene();
    crate::dialogs::run_named(&mut s.app, "model.fillet");
    let e1 = edge_ref(&s.app, s.bx, TOP_FRONT).name;
    let e2 = edge_ref(&s.app, s.bx, BOTTOM_FRONT).name;
    let j = egui::vec2(2.0, -1.0);
    hand_click_3d(&mut s.h, &mut s.app, TOP_FRONT, j, Modifiers::NONE);
    let id = editing(&s);
    assert_eq!(blend_edges_of(&s, id), vec![e1], "{}", s.app.status);
    assert!(field_active(&s));
    // The second edge after the first, the pointer wandering: added, the
    // field still the active one.
    hand_click_3d(&mut s.h, &mut s.app, BOTTOM_FRONT, -j, Modifiers::NONE);
    assert_eq!(blend_edges_of(&s, id), vec![e1, e2], "{}", s.app.status);
    assert!(says(&mut s, "2 edges"), "{:?}", texts(&mut s));
    assert!(s.app.status.ends_with("2 edges"), "{}", s.app.status);
    assert!(field_active(&s));
    // Ctrl+click takes it away again.
    hand_click_3d(&mut s.h, &mut s.app, BOTTOM_FRONT, j, Modifiers::COMMAND);
    assert_eq!(blend_edges_of(&s, id), vec![e1], "{}", s.app.status);
    assert!(says(&mut s, "1 edge"), "{:?}", texts(&mut s));
    assert!(s.app.status.ends_with("1 edge"), "{}", s.app.status);
    // Shift adds it back; Shift on a held edge leaves it.
    hand_click_3d(&mut s.h, &mut s.app, BOTTOM_FRONT, j, Modifiers::SHIFT);
    assert_eq!(blend_edges_of(&s, id), vec![e1, e2], "{}", s.app.status);
    hand_click_3d(&mut s.h, &mut s.app, BOTTOM_FRONT, -j, Modifiers::SHIFT);
    assert_eq!(blend_edges_of(&s, id), vec![e1, e2], "{}", s.app.status);
    // A plain click on a held edge removes it, and another brings it back.
    hand_click_3d(&mut s.h, &mut s.app, BOTTOM_FRONT, j, Modifiers::NONE);
    assert_eq!(blend_edges_of(&s, id), vec![e1], "{}", s.app.status);
    hand_click_3d(&mut s.h, &mut s.app, BOTTOM_FRONT, j, Modifiers::NONE);
    assert_eq!(blend_edges_of(&s, id), vec![e1, e2], "{}", s.app.status);
    // Ctrl let go in the frame of the release still removes it.
    s.h.settle(&mut s.app, 2);
    let at = screen(&s.app, BOTTOM_FRONT);
    chord_click(&mut s.h, &mut s.app, at, Modifiers::COMMAND, true);
    assert_eq!(blend_edges_of(&s, id), vec![e1], "{}", s.app.status);
    assert!(field_active(&s));
}

#[test]
fn sel_39_a_long_press_picks_and_the_active_field_stays_active() {
    let mut s = scene();
    crate::dialogs::run_named(&mut s.app, "model.chamfer");
    let e1 = edge_ref(&s.app, s.bx, TOP_FRONT).name;
    let e2 = edge_ref(&s.app, s.bx, BOTTOM_FRONT).name;
    // The first pick held still for a second makes the chamfer.
    s.h.settle(&mut s.app, 2);
    let at = screen(&s.app, TOP_FRONT);
    hand_click(
        &mut s.h,
        &mut s.app,
        at,
        egui::vec2(1.0, 1.0),
        60,
        Modifiers::NONE,
    );
    let id = editing(&s);
    assert_eq!(blend_edges_of(&s, id), vec![e1], "{}", s.app.status);
    // Clicking the active field keeps it active (it used to switch it off,
    // and the canvas then selected instead of picking).
    s.h.settle(&mut s.app, 2);
    let field = crate::ui::marked(&s.h.ctx, ("selector", "edges")).expect("Edges field");
    hand_click(
        &mut s.h,
        &mut s.app,
        field.center(),
        egui::vec2(1.0, 0.0),
        3,
        Modifiers::NONE,
    );
    assert!(field_active(&s));
    // The second edge, held for a second too: added.
    s.h.settle(&mut s.app, 2);
    let at = screen(&s.app, BOTTOM_FRONT);
    hand_click(
        &mut s.h,
        &mut s.app,
        at,
        egui::vec2(-1.0, 1.0),
        60,
        Modifiers::NONE,
    );
    assert_eq!(blend_edges_of(&s, id), vec![e1, e2], "{}", s.app.status);
    assert!(says(&mut s, "2 edges"), "{:?}", texts(&mut s));
    let sel = &s.app.session.selection;
    assert!(
        sel.edges.is_empty() && sel.faces.is_empty(),
        "the picks went to the canvas selection: {sel:?}"
    );
}

// ----- Highlights in the dialogs and Shift as a selection mode ------------

/// The thick-line segments of `frame` in colour `c`.
fn segments_in(frame: &FrameData, c: [f32; 4]) -> Vec<([f32; 3], [f32; 3])> {
    crate::highlight::wide_segments(frame)
        .into_iter()
        .filter(|s| s.2 == c)
        .map(|s| (s.0, s.1))
        .collect()
}

/// Do all of `segs` lie on the line y = `y`, z = `z` (a front edge of the
/// box), and is there one at least?
fn along(segs: &[([f32; 3], [f32; 3])], y: f32, z: f32) -> bool {
    let on = |p: [f32; 3]| (p[1] - y).abs() < 1e-3 && (p[2] - z).abs() < 1e-3;
    !segs.is_empty() && segs.iter().all(|(a, b)| on(*a) && on(*b))
}

/// A click at the screen point of `p` with Shift held down before and kept
/// down after (Shift is let go by [`let_go_of_shift`]).
fn shift_click(s: &mut Scene, p: DVec3) {
    s.h.settle(&mut s.app, 25);
    let at = screen(&s.app, p);
    pass(
        &mut s.h,
        &mut s.app,
        vec![
            egui::Event::ModifiersChanged(Modifiers::SHIFT),
            egui::Event::PointerMoved(at),
        ],
    );
    pass(&mut s.h, &mut s.app, vec![left(at, true, Modifiers::SHIFT)]);
    pass(
        &mut s.h,
        &mut s.app,
        vec![left(at, false, Modifiers::SHIFT)],
    );
    s.h.settle(&mut s.app, 2);
}

fn let_go_of_shift(s: &mut Scene) {
    pass(
        &mut s.h,
        &mut s.app,
        vec![egui::Event::ModifiersChanged(Modifiers::NONE)],
    );
    s.h.settle(&mut s.app, 2);
}

/// SEL-43: in the Fillet dialog the edge the field holds is drawn as a
/// thick line in the selection colour, on the box as it was before the
/// fillet (the sharp edge the preview rounded away), and the edge or face
/// under the pointer in the hover colour; the preview body is not tinted.
#[test]
fn sel_43_the_fillet_dialog_draws_what_its_field_holds_in_the_selection_colour() {
    let mut s = scene();
    let hl = s.app.appearance.theme.highlight();
    crate::dialogs::run_named(&mut s.app, "model.fillet");
    click_3d(&mut s.h, &mut s.app, TOP_FRONT, Modifiers::NONE);
    let id = editing(&s);
    assert_eq!(blend_edges_of(&s, id).len(), 1);
    let frame = s.app.build_frame();
    assert!(along(&segments_in(&frame, hl.edge_selected), 0.0, 10.0));
    // The bottom front edge under the pointer: the hover colour there, the
    // held edge still selected.
    let at = screen(&s.app, BOTTOM_FRONT);
    hover_at(&mut s.h, &mut s.app, at);
    let frame = s.app.build_frame();
    assert!(along(&segments_in(&frame, hl.edge_hover), 0.0, 0.0));
    assert!(along(&segments_in(&frame, hl.edge_selected), 0.0, 10.0));
    // A face under the pointer: tinted on the box before the fillet.
    let at = screen(&s.app, BOX_FRONT);
    hover_at(&mut s.h, &mut s.app, at);
    let frame = s.app.build_frame();
    let c = &s.app.pick_scene.bodies[&s.bx];
    let front = face_ref(&s.app, s.bx, BOX_FRONT).name;
    let (_, range) = c
        .faces
        .iter()
        .find(|(f, _)| c.body.faces[*f].name == front)
        .expect("the front face before the fillet");
    assert_eq!(
        crate::highlight::face_mark(&frame, &hl, c.key | PICK_KEYS, range),
        Some(crate::highlight::Mark::Hover)
    );
    // The preview keeps its own colour.
    let preview = s.app.scene.bodies[&s.bx].key;
    assert!(frame.highlights.iter().all(|d| d.key != preview));
}

/// The meshes of the bodies before a feature stay on the GPU while its
/// dialog picks: a frame that tints none of a body's faces must not let the
/// renderer drop the mesh the dialog counts as uploaded (the tints of later
/// frames would then point at nothing).
#[test]
fn the_pick_scene_meshes_stay_on_the_gpu_while_the_dialog_picks() {
    let mut s = scene();
    crate::dialogs::run_named(&mut s.app, "model.fillet");
    click_3d(&mut s.h, &mut s.app, TOP_FRONT, Modifiers::NONE);
    // A GPU that sees only the frames built here, from now on.
    let mut gpu: std::collections::HashMap<u64, ()> = Default::default();
    let mut on_gpu = |app: &mut CadApp| {
        let f = app.build_frame();
        for up in &f.uploads {
            if up.vertices.is_empty() || up.indices.is_empty() {
                gpu.remove(&up.key);
            } else {
                gpu.insert(up.key, ());
            }
        }
        crate::render::retain_meshes(&mut gpu, &f);
        let missing: Vec<u64> = f
            .highlights
            .iter()
            .map(|d| d.key)
            .filter(|k| !gpu.contains_key(k))
            .collect();
        (f.highlights.len(), missing)
    };
    let at = screen(&s.app, BOX_FRONT);
    hover_at(&mut s.h, &mut s.app, at);
    s.app.selector_meshes.clear();
    let (tints, missing) = on_gpu(&mut s.app);
    assert!(tints > 0 && missing.is_empty(), "{tints} {missing:?}");
    // An edge under the pointer: no face tinted this frame.
    let at = screen(&s.app, BOTTOM_FRONT);
    hover_at(&mut s.h, &mut s.app, at);
    let (tints, _) = on_gpu(&mut s.app);
    assert_eq!(tints, 0);
    // The face again: its mesh is still there.
    let at = screen(&s.app, BOX_FRONT);
    hover_at(&mut s.h, &mut s.app, at);
    let (tints, missing) = on_gpu(&mut s.app);
    assert!(tints > 0 && missing.is_empty(), "dropped: {missing:?}");
}

/// SEL-49: Fillet waiting for its first edge, Shift held: two edges are
/// picked without making the fillet (no feature, no undo step), drawn in
/// the selection colour; when Shift comes up the fillet is made once with
/// both, one undo step. In the fillet's dialog Shift gathers again.
#[test]
fn sel_49_shift_held_gathers_a_waiting_fillets_edges_until_it_comes_up() {
    let mut s = scene();
    let hl = s.app.appearance.theme.highlight();
    let n = s.app.session.document.features().len();
    let depth = s.app.session.document.undo_depth();
    crate::dialogs::run_named(&mut s.app, "model.fillet");
    let (e1, e2) = (
        edge_ref(&s.app, s.bx, TOP_FRONT).name,
        edge_ref(&s.app, s.bx, BOTTOM_FRONT).name,
    );
    shift_click(&mut s, TOP_FRONT);
    shift_click(&mut s, BOTTOM_FRONT);
    assert!(
        matches!(s.app.dialog, Some(Dialog::Pending(_))),
        "still waiting"
    );
    assert_eq!(s.app.shift_picks.names, vec![e1, e2], "{}", s.app.status);
    assert_eq!(s.app.session.document.features().len(), n, "no fillet yet");
    assert_eq!(s.app.session.document.undo_depth(), depth);
    assert!(s.app.status.contains("release Shift"), "{}", s.app.status);
    // Both are drawn selected meanwhile.
    let frame = s.app.build_frame();
    let held = segments_in(&frame, hl.edge_selected);
    let top: Vec<_> = held.iter().copied().filter(|x| x.0[2] > 5.0).collect();
    let bottom: Vec<_> = held.iter().copied().filter(|x| x.0[2] < 5.0).collect();
    assert!(
        along(&top, 0.0, 10.0) && along(&bottom, 0.0, 0.0),
        "{held:?}"
    );
    let_go_of_shift(&mut s);
    let id = editing(&s);
    assert_eq!(blend_edges_of(&s, id), vec![e1, e2]);
    assert_eq!(s.app.session.document.features().len(), n + 1);
    assert_eq!(s.app.session.document.undo_depth(), depth + 1, "one step");
    assert!(says(&mut s, "2 edges"), "{:?}", texts(&mut s));
    // In the dialog, Shift again: a third edge waits for it to come up.
    let right = DVec3::new(30.0, 0.0, 5.0);
    let d = s.app.session.document.undo_depth();
    shift_click(&mut s, right);
    assert_eq!(blend_edges_of(&s, id).len(), 2, "not applied yet");
    assert_eq!(s.app.session.document.undo_depth(), d);
    assert!(
        says(&mut s, "3 edges"),
        "the field counts it: {:?}",
        texts(&mut s)
    );
    let_go_of_shift(&mut s);
    assert_eq!(blend_edges_of(&s, id).len(), 3);
    assert_eq!(s.app.session.document.undo_depth(), d + 1);
}

/// SEL-50: an Extrude waiting for profiles, Shift held: two profile clicks
/// run no preview (the feature count and the undo depth stay, the feature
/// stays set aside) and the two profiles show the selection tint; letting
/// go of Shift runs one preview with both. A plain click previews at once.
#[test]
fn sel_50_shift_held_gathers_profiles_and_letting_go_previews_once() {
    let mut s = scene();
    let hl = s.app.appearance.theme.highlight();
    // Three squares left of the bodies, clear of the dialog (top right).
    s.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    for x in [-70.0, -55.0, -40.0] {
        s.app
            .run(
                "sketch.rectangle",
                json!({"corner1": [x, 0.0], "corner2": [x + 10.0, 10.0]}),
            )
            .unwrap();
    }
    s.app.run("sketch.finish", json!({})).unwrap();
    s.app.fit_view();
    s.h.settle(&mut s.app, 3);
    crate::dialogs::run_named(&mut s.app, "model.extrude");
    let id = editing(&s);
    let waiting = |s: &Scene| s.app.session.document.feature(id).unwrap().suppressed;
    let profiles = |s: &Scene| match &s.app.session.document.feature(id).unwrap().kind {
        FeatureKind::Extrude(e) => e.profiles.len(),
        k => panic!("not an extrude: {k:?}"),
    };
    assert!(waiting(&s), "three profiles: it waits for picks");
    s.h.settle(&mut s.app, 3);
    let n = s.app.session.document.features().len();
    let depth = s.app.session.document.undo_depth();
    shift_click(&mut s, DVec3::new(-65.0, 5.0, 0.0));
    shift_click(&mut s, DVec3::new(-50.0, 5.0, 0.0));
    assert_eq!(s.app.shift_picks.profiles.len(), 2, "{}", s.app.status);
    assert!(s.app.status.contains("release Shift"), "{}", s.app.status);
    assert_eq!(s.app.session.document.features().len(), n);
    assert_eq!(s.app.session.document.undo_depth(), depth, "no preview ran");
    assert!(waiting(&s));
    assert_eq!(profiles(&s), 0);
    // The two picked profiles are tinted selected; the third, under the
    // pointer next, in the hover tint.
    let tints = |s: &mut Scene, c: egui::Color32| {
        s.h.app_meshes_with(&mut s.app, vec![])
            .into_iter()
            .filter(|m| m.color == Some(c) && m.triangles > 0)
            .count()
    };
    assert_eq!(tints(&mut s, hl.profile_selected), 2);
    let at = screen(&s.app, DVec3::new(-35.0, 5.0, 0.0));
    hover_at(&mut s.h, &mut s.app, at);
    assert_eq!(tints(&mut s, hl.profile_hover), 1);
    let_go_of_shift(&mut s);
    assert_eq!(profiles(&s), 2, "both, in one change");
    assert!(!waiting(&s), "the preview runs");
    assert_eq!(
        s.app.session.document.undo_depth(),
        depth + 1,
        "one preview"
    );
    assert_eq!(s.app.session.document.features().len(), n);
    assert_eq!(tints(&mut s, hl.profile_selected), 2);
    // A plain click on the third previews at once.
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(-35.0, 5.0, 0.0),
        Modifiers::NONE,
    );
    assert_eq!(profiles(&s), 3);
    assert_eq!(s.app.session.document.undo_depth(), depth + 2);
}

/// A pick in the Fillet dialog with Tangent Chain on stands for its whole
/// chain, as the fillet rounds it, also while the dialog waits (its run
/// failed): the edges field counts the chain and the viewport lights it.
/// It said "1 edge" and lit only the picked edge of a rounded outline,
/// though the fillet rounds the outline all round.
#[test]
fn a_fillet_pick_shows_its_tangent_chain() {
    let (mut h, mut app) = crate::headless::new_app(1.0);
    let r = app
        .run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": [40, 30, 10]}),
        )
        .unwrap();
    let bx = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
    // The four vertical edges rounded: the top outline is one tangent
    // chain of eight edges.
    let vertical: Vec<String> = [(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)]
        .iter()
        .map(|&(x, y)| {
            let e = edge_ref(&app, bx, DVec3::new(x, y, 5.0));
            format!(
                "{}/{}",
                cad_api::body_id_to_string(bx),
                cad_api::name_to_string(e.name)
            )
        })
        .collect();
    app.run("model.fillet", json!({"edges": vertical, "radius": 3}))
        .unwrap();
    crate::dialogs::run_named(&mut app, "model.fillet");
    // A radius that cannot run keeps the dialog waiting with its error.
    if let Some(Dialog::Pending(p)) = &mut app.dialog {
        for f in p.fields.iter_mut().filter(|f| f.0 == "radius") {
            f.2 = "0 mm".into();
        }
    }
    let top = edge_ref(&app, bx, DVec3::new(20.0, 0.0, 10.0));
    crate::tool_dialog::give(
        &mut app,
        vec![crate::tool_dialog::Item::Edge(top.body, top.name)],
    )
    .unwrap();
    h.settle(&mut app, 3);
    assert!(
        matches!(&app.dialog, Some(Dialog::Pending(p)) if p.error.is_some()),
        "{}",
        app.status
    );
    let shown_texts: Vec<String> = h
        .app_texts_with(&mut app, vec![])
        .into_iter()
        .map(|t| t.text)
        .collect();
    assert!(
        shown_texts.iter().any(|t| t == "8 edges"),
        "{shown_texts:?}"
    );
    let lit = shown(&mut app).map_or(0, |s| s.held.len());
    assert!(lit >= 8, "{lit} edges lit");
}

/// A mesh sent to the GPU in a pass that egui discards is sent again with
/// the next frame. egui throws a discarded pass's output away (a new Grid,
/// such as a feature dialog rebuilt for the feature its tool just made,
/// asks for another pass), and the scene counted the mesh as sent: the
/// fillet's preview body vanished until something changed it again.
#[test]
fn a_mesh_sent_in_a_discarded_pass_is_sent_again() {
    let mut app = CadApp::headless();
    app.run(
        "model.box",
        json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
    )
    .unwrap();
    let keys =
        |f: &crate::render::FrameData| -> Vec<u64> { f.uploads.iter().map(|u| u.key).collect() };
    let first = keys(&app.build_frame());
    assert_eq!(first.len(), 1, "the box's mesh goes out once");
    // That pass was discarded: the next frame sends the mesh again.
    app.end_pass(true);
    assert_eq!(keys(&app.build_frame()), first);
    // Rendered this time: nothing more to send.
    app.end_pass(false);
    assert!(keys(&app.build_frame()).is_empty());
}

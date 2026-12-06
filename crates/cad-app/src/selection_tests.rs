//! Model-mode selection in the real application, headless
//! (`docs/behaviour/solid-modify-construct.md` 7.4-7.9, SEL-xx):
//! hovering and clicking every kind of face and edge of a box, a cylinder
//! and a rounded block by its place on the screen, Shift and Ctrl, the
//! summary in the status bar, a double-click's loop, Extrude from a face,
//! the Delete key by context, and the hide / show bug (a body that stayed
//! hidden once shown again).

use crate::app::CadApp;
use crate::dialogs::Dialog;
use crate::headless::{Headless, new_app};
use crate::render::FrameData;
use cad_api::{EdgeRef, FaceRef};
use cad_doc::BodyId;
use cad_math::DVec3;
use egui::{Event, Modifiers, Pos2};
use serde_json::json;
use std::collections::HashMap;

/// The test scene: a 30 × 20 × 10 box at the origin, a cylinder r 5 h 12
/// at (50, 10), and a 20 × 20 × 10 block at (0, 40) whose front right
/// vertical edge (x = 20, y = 40) is rounded by 3 mm, in the home view.
pub struct Scene {
    pub h: Headless,
    pub app: CadApp,
    pub bx: BodyId,
    pub cyl: BodyId,
    pub block: BodyId,
}

fn body_of(r: &serde_json::Value) -> BodyId {
    cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap()
}

pub fn scene() -> Scene {
    let (mut h, mut app) = new_app(1.0);
    let bx = body_of(
        &app.run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": [30, 20, 10]}),
        )
        .unwrap(),
    );
    let cyl = body_of(
        &app.run(
            "model.cylinder",
            json!({"base": [50, 10, 0], "axis": [0, 0, 1], "radius": 5, "height": 12}),
        )
        .unwrap(),
    );
    let block = body_of(
        &app.run(
            "model.box",
            json!({"corner": [0, 40, 0], "size": [20, 20, 10]}),
        )
        .unwrap(),
    );
    let edge = edge_ref(&app, block, DVec3::new(20.0, 40.0, 5.0));
    app.run(
        "model.fillet",
        json!({"edges": [edge_str(edge)], "radius": 3, "tangent_chain": false}),
    )
    .unwrap();
    app.session.selection.clear();
    h.settle(&mut app, 3);
    app.camera
        .set_standard_view(crate::camera::StandardView::Iso);
    app.fit_view();
    h.settle(&mut app, 3);
    Scene {
        h,
        app,
        bx,
        cyl,
        block,
    }
}

pub fn edge_str(e: EdgeRef) -> String {
    format!(
        "{}/{}",
        cad_api::body_id_to_string(e.body),
        cad_api::name_to_string(e.name)
    )
}

pub fn face_str(f: FaceRef) -> String {
    format!(
        "{}/{}",
        cad_api::body_id_to_string(f.body),
        cad_api::name_to_string(f.name)
    )
}

/// The edge of `body` that passes nearest `p` (sampled along the edge).
pub fn edge_ref(app: &CadApp, body: BodyId, p: DVec3) -> EdgeRef {
    let b = app.session.document.body(body).unwrap();
    let d = |e: &cad_brep::Edge| {
        (0..=64)
            .map(|k| e.curve.eval(e.interval.lerp(k as f64 / 64.0)).distance(p))
            .fold(f64::INFINITY, f64::min)
    };
    let (_, e) = b
        .edges
        .iter()
        .filter(|(_, e)| !e.degenerate)
        .min_by(|(_, a), (_, c)| d(a).total_cmp(&d(c)))
        .unwrap();
    EdgeRef { body, name: e.name }
}

/// The face of `body` whose surface passes through `p`.
pub fn face_ref(app: &CadApp, body: BodyId, p: DVec3) -> FaceRef {
    let b = app.session.document.body(body).unwrap();
    let (_, f) = b
        .faces
        .iter()
        .min_by(|(_, a), (_, c)| a.surface.distance(p).total_cmp(&c.surface.distance(p)))
        .unwrap();
    assert!(
        f.surface.distance(p) < 1e-6,
        "no face of {body:?} through {p}"
    );
    FaceRef { body, name: f.name }
}

/// The screen point (points) of `p`.
pub fn screen(app: &CadApp, p: DVec3) -> Pos2 {
    let (px, _) = app.camera.project(p).expect("in front of the camera");
    let r = app.viewport_rect;
    let ppp = 1.0;
    Pos2::new(r.min.x + px.x as f32 / ppp, r.min.y + px.y as f32 / ppp)
}

/// Rests the pointer at `p`.
pub fn hover_at(h: &mut Headless, app: &mut CadApp, p: Pos2) {
    h.app_frame_with(app, vec![Event::PointerMoved(p)]);
    h.settle(app, 1);
}

fn button(p: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    }
}

/// A click at `p` with `modifiers` held, far apart in time from the click
/// before (never a double click).
pub fn click_with(h: &mut Headless, app: &mut CadApp, p: Pos2, modifiers: Modifiers) {
    h.settle(app, 25);
    h.app_frame_with(
        app,
        vec![Event::ModifiersChanged(modifiers), Event::PointerMoved(p)],
    );
    h.app_frame_with(app, vec![button(p, true, modifiers)]);
    h.app_frame_with(app, vec![button(p, false, modifiers)]);
    h.app_frame_with(app, vec![Event::ModifiersChanged(Modifiers::NONE)]);
    h.settle(app, 2);
}

/// A click at the screen point of `p` (computed after the layout settles:
/// selecting can narrow the viewport).
pub fn click_3d(h: &mut Headless, app: &mut CadApp, p: DVec3, modifiers: Modifiers) {
    h.settle(app, 2);
    let at = screen(app, p);
    click_with(h, app, at, modifiers);
}

/// A double click at `p`, long enough after the click before for egui not
/// to count it as the end of a triple click (0.6 s).
pub fn double_click(h: &mut Headless, app: &mut CadApp, p: Pos2) {
    h.settle(app, 45);
    h.app_frame_with(app, vec![Event::PointerMoved(p)]);
    for _ in 0..2 {
        h.app_frame_with(app, vec![button(p, true, Modifiers::NONE)]);
        h.app_frame_with(app, vec![button(p, false, Modifiers::NONE)]);
    }
    h.settle(app, 2);
}

fn key(h: &mut Headless, app: &mut CadApp, k: egui::Key) {
    h.settle(app, 2);
    let ev = |pressed| Event::Key {
        key: k,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    h.app_frame_with(app, vec![ev(true)]);
    h.app_frame_with(app, vec![ev(false)]);
    h.settle(app, 2);
}

/// The face and edge names the hover is over, in the scene's body.
fn hovered(app: &CadApp) -> (Option<cad_brep::TopoName>, Option<cad_brep::TopoName>) {
    let Some(h) = app.hover else {
        return (None, None);
    };
    let c = &app.scene.bodies[&h.body];
    (
        h.face.and_then(|f| c.body.faces.get(f)).map(|f| f.name),
        h.edge.and_then(|e| c.body.edges.get(e)).map(|e| e.name),
    )
}

/// How the frame marks face `f` of the scene: tinted in the hover or the
/// selection colour over its triangles, or not at all.
pub fn face_marked(app: &mut CadApp, f: FaceRef) -> Option<crate::highlight::Mark> {
    let frame = app.build_frame();
    let hl = app.appearance.theme.highlight();
    let c = &app.scene.bodies[&f.body];
    let (_, range) = c
        .faces
        .iter()
        .find(|(id, _)| c.body.faces.get(*id).is_some_and(|x| x.name == f.name))?;
    crate::highlight::face_mark(&frame, &hl, c.key, range)
}

/// Is the face drawn in the hover colour this frame?
fn face_lit(app: &mut CadApp, f: FaceRef) -> bool {
    face_marked(app, f) == Some(crate::highlight::Mark::Hover)
}

#[test]
fn sel_1_2_hover_and_click_take_each_kind_of_face_and_edge() {
    let mut s = scene();
    let r2 = 3.0 / 2f64.sqrt();
    let c5 = 5.0 / 2f64.sqrt();
    // Faces: the box's top, front and right planes, the cylinder's side
    // and top, the round of the block.
    let faces = [
        ("box top", s.bx, DVec3::new(15.0, 10.0, 10.0)),
        ("box front", s.bx, DVec3::new(12.0, 0.0, 5.0)),
        ("box right", s.bx, DVec3::new(30.0, 10.0, 5.0)),
        (
            "cylinder side",
            s.cyl,
            DVec3::new(50.0 + c5, 10.0 - c5, 6.0),
        ),
        ("cylinder top", s.cyl, DVec3::new(50.0, 10.0, 12.0)),
        ("round", s.block, DVec3::new(17.0 + r2, 43.0 - r2, 5.0)),
    ];
    for (what, body, p) in faces {
        let f = face_ref(&s.app, body, p);
        let at = screen(&s.app, p);
        hover_at(&mut s.h, &mut s.app, at);
        assert_eq!(hovered(&s.app), (Some(f.name), None), "{what} hovered");
        assert!(face_lit(&mut s.app, f), "{what} highlighted");
        click_with(&mut s.h, &mut s.app, at, Modifiers::NONE);
        let sel = &s.app.session.selection;
        assert_eq!(sel.faces, vec![f], "{what} selected");
        assert!(sel.bodies.is_empty(), "{what}: the face, not its body");
        assert!(sel.edges.is_empty());
    }
    // Edges: a straight edge of the box, the cylinder's top circle, the
    // round's top arc and its straight boundary on the front face.
    let edges = [
        ("box top front edge", s.bx, DVec3::new(15.0, 0.0, 10.0)),
        (
            "cylinder top circle",
            s.cyl,
            DVec3::new(50.0 + c5, 10.0 - c5, 12.0),
        ),
        (
            "round's arc",
            s.block,
            DVec3::new(17.0 + r2, 43.0 - r2, 10.0),
        ),
        ("round's line", s.block, DVec3::new(17.0, 40.0, 5.0)),
    ];
    for (what, body, p) in edges {
        let e = edge_ref(&s.app, body, p);
        let at = screen(&s.app, p);
        hover_at(&mut s.h, &mut s.app, at);
        assert_eq!(hovered(&s.app), (None, Some(e.name)), "{what} hovered");
        // Within a few pixels of the edge it still wins over the face.
        hover_at(&mut s.h, &mut s.app, at + egui::vec2(0.0, 3.0));
        assert_eq!(hovered(&s.app).1, Some(e.name), "{what} near");
        click_with(&mut s.h, &mut s.app, at, Modifiers::NONE);
        let sel = &s.app.session.selection;
        assert_eq!(sel.edges, vec![e], "{what} selected");
        assert!(sel.faces.is_empty() && sel.bodies.is_empty());
    }
}

/// SEL-42: the face under the pointer takes the light-blue tint, a click
/// the selection blue; Shift+click adds a second face and both are tinted;
/// Ctrl+click takes one away (it keeps the hover tint while the pointer
/// rests on it). The body is drawn in its own colour throughout: the
/// highlight is a tint over it, not a new colour for the whole body.
#[test]
fn sel_42_hover_and_selection_tint_the_faces_they_take() {
    use crate::highlight::Mark;
    let mut s = scene();
    let top = DVec3::new(15.0, 10.0, 10.0);
    let front = DVec3::new(12.0, 0.0, 5.0);
    let (ft, ff) = (face_ref(&s.app, s.bx, top), face_ref(&s.app, s.bx, front));
    let at = screen(&s.app, top);
    hover_at(&mut s.h, &mut s.app, at);
    assert_eq!(face_marked(&mut s.app, ft), Some(Mark::Hover));
    assert_eq!(face_marked(&mut s.app, ff), None);
    let body_plain = |app: &mut CadApp, b: BodyId| {
        let frame = app.build_frame();
        let key = app.scene.bodies[&b].key;
        frame
            .draws
            .iter()
            .filter(|d| d.key == key)
            .all(|d| frame.objects[d.object as usize].color == crate::app::colors::BODY)
    };
    assert!(body_plain(&mut s.app, s.bx));
    click_3d(&mut s.h, &mut s.app, top, Modifiers::NONE);
    assert_eq!(s.app.session.selection.faces, vec![ft]);
    assert_eq!(face_marked(&mut s.app, ft), Some(Mark::Selected));
    click_3d(&mut s.h, &mut s.app, front, Modifiers::SHIFT);
    assert_eq!(s.app.session.selection.faces, vec![ft, ff]);
    assert_eq!(face_marked(&mut s.app, ft), Some(Mark::Selected));
    assert_eq!(face_marked(&mut s.app, ff), Some(Mark::Selected));
    click_3d(&mut s.h, &mut s.app, top, Modifiers::COMMAND);
    assert_eq!(s.app.session.selection.faces, vec![ff]);
    assert_eq!(face_marked(&mut s.app, ft), Some(Mark::Hover));
    assert_eq!(face_marked(&mut s.app, ff), Some(Mark::Selected));
    // The pointer off the body: only the selection is left.
    let empty = s.app.viewport_rect.left_top() + egui::vec2(40.0, 140.0);
    hover_at(&mut s.h, &mut s.app, empty);
    assert_eq!(face_marked(&mut s.app, ft), None);
    assert_eq!(face_marked(&mut s.app, ff), Some(Mark::Selected));
    assert!(body_plain(&mut s.app, s.bx));
}

#[test]
fn sel_3_4_shift_adds_ctrl_removes_and_empty_canvas_clears() {
    let mut s = scene();
    let top = DVec3::new(15.0, 10.0, 10.0);
    let front = DVec3::new(12.0, 0.0, 5.0);
    let (ft, ff) = (face_ref(&s.app, s.bx, top), face_ref(&s.app, s.bx, front));
    click_3d(&mut s.h, &mut s.app, top, Modifiers::NONE);
    click_3d(&mut s.h, &mut s.app, front, Modifiers::SHIFT);
    assert_eq!(s.app.session.selection.faces, vec![ft, ff]);
    // Ctrl takes one away.
    click_3d(&mut s.h, &mut s.app, top, Modifiers::COMMAND);
    assert_eq!(s.app.session.selection.faces, vec![ff]);
    // A plain click replaces.
    click_3d(&mut s.h, &mut s.app, top, Modifiers::NONE);
    assert_eq!(s.app.session.selection.faces, vec![ft]);
    // Two edges with Shift: "1 face, 2 edges" in the status bar.
    let e1 = DVec3::new(15.0, 0.0, 10.0);
    let e2 = DVec3::new(30.0, 0.0, 5.0);
    click_3d(&mut s.h, &mut s.app, e1, Modifiers::SHIFT);
    click_3d(&mut s.h, &mut s.app, e2, Modifiers::SHIFT);
    let sel = &s.app.session.selection;
    assert_eq!((sel.faces.len(), sel.edges.len()), (1, 2), "{sel:?}");
    let texts = s.h.app_texts_with(&mut s.app, vec![]);
    assert!(
        texts.iter().any(|t| t.text == "1 face, 2 edges"),
        "{:?}",
        texts.iter().map(|t| &t.text).collect::<Vec<_>>()
    );
    // Shift or Ctrl on empty canvas keeps the selection; a plain click
    // clears it.
    let empty = s.app.viewport_rect.left_top() + egui::vec2(40.0, 140.0);
    click_with(&mut s.h, &mut s.app, empty, Modifiers::SHIFT);
    assert_eq!(s.app.session.selection.edges.len(), 2);
    click_with(&mut s.h, &mut s.app, empty, Modifiers::COMMAND);
    assert_eq!(s.app.session.selection.edges.len(), 2);
    click_with(&mut s.h, &mut s.app, empty, Modifiers::NONE);
    assert!(
        s.app.session.selection.is_empty(),
        "{:?}",
        s.app.session.selection
    );
}

#[test]
fn sel_5_a_mesh_body_and_body_priority_select_bodies() {
    let mut s = scene();
    // Select Body Priority: a click on a face selects its body.
    s.app.model_select.priority = crate::model_select::Priority::Bodies;
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(15.0, 10.0, 10.0),
        Modifiers::NONE,
    );
    assert_eq!(s.app.session.selection.bodies, vec![s.bx]);
    assert!(s.app.session.selection.faces.is_empty());
    s.app.model_select.priority = crate::model_select::Priority::Default;
    // A mesh body has no faces: a click selects it.
    let (mut h, mut app) = new_app(1.0);
    app.run(
        "io.import",
        json!({"path": crate::mesh_view_tests::cube_stl().to_str().unwrap()}),
    )
    .unwrap();
    app.run("view.fit", json!({})).unwrap();
    app.session.selection.clear();
    h.settle(&mut app, 3);
    let mesh = *app.session.document.bodies().keys().next().unwrap();
    let centre = app.viewport_rect.center();
    hover_at(&mut h, &mut app, centre);
    assert_eq!(
        app.hover.map(|x| x.body),
        Some(mesh),
        "the mesh under the centre"
    );
    click_with(&mut h, &mut app, centre, Modifiers::NONE);
    assert_eq!(app.session.selection.bodies, vec![mesh]);
}

#[test]
fn sel_11_a_double_click_on_an_edge_selects_its_loop() {
    let mut s = scene();
    let p = DVec3::new(15.0, 0.0, 10.0);
    let e = edge_ref(&s.app, s.bx, p);
    let at = screen(&s.app, p);
    double_click(&mut s.h, &mut s.app, at);
    let sel = &s.app.session.selection;
    assert_eq!(sel.edges.len(), 4, "{sel:?}");
    assert!(sel.edges.contains(&e));
    // No dialog opened for the edge (a double-click on a face edits its
    // feature).
    assert!(s.app.dialog.is_none());
}

#[test]
fn sel_28_v_hides_the_body_of_a_selected_face_and_shows_it_again() {
    let mut s = scene();
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(15.0, 10.0, 10.0),
        Modifiers::NONE,
    );
    key(&mut s.h, &mut s.app, egui::Key::V);
    assert!(s.app.session.document.is_body_hidden(s.bx));
    key(&mut s.h, &mut s.app, egui::Key::V);
    assert!(!s.app.session.document.is_body_hidden(s.bx));
}

// ----- Extrude from a face ------------------------------------------------

fn volume(app: &CadApp, b: BodyId) -> f64 {
    let body = app.session.document.body(b).unwrap();
    let (mesh, _) = cad_brep::tessellate_with_cache(body, &cad_geom::TessTol::fine());
    assert!(cad_brep::validate(body).is_empty());
    cad_brep::mass_props(&mesh).volume
}

#[test]
fn sel_17_e_with_a_face_selected_extrudes_the_face() {
    let mut s = scene();
    let before = volume(&s.app, s.bx);
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(15.0, 10.0, 10.0),
        Modifiers::NONE,
    );
    let depth = s.app.session.document.undo_depth();
    key(&mut s.h, &mut s.app, egui::Key::E);
    let Some(Dialog::FeatureEdit { id, .. }) = &s.app.dialog else {
        panic!("no Extrude dialog: {}", s.app.status);
    };
    let id = *id;
    let f = s.app.session.document.feature(id).unwrap();
    assert!(
        matches!(&f.kind, cad_doc::FeatureKind::Extrude(e) if e.faces.len() == 1 && e.sketch().is_none())
    );
    // Joined to the box, 10 mm up.
    assert_eq!(s.app.session.document.bodies().len(), 3);
    assert!((volume(&s.app, s.bx) - (before + 600.0 * 10.0)).abs() < 1e-3);
    // OK, then one undo takes it away.
    let d = s.app.dialog.take().unwrap();
    d.ok(&mut s.app);
    assert_eq!(s.app.session.document.undo_depth(), depth + 1);
    s.app.run("document.undo", json!({})).unwrap();
    assert!((volume(&s.app, s.bx) - before).abs() < 1e-3);
}

#[test]
fn sel_18_a_waiting_extrude_takes_a_planar_face() {
    let mut s = scene();
    // A sketch with two profiles, nothing selected: the extrude waits.
    let sk = s.app.run("sketch.create", json!({"plane": "XY"})).unwrap()["sketch"]
        .as_u64()
        .unwrap();
    s.app
        .run(
            "sketch.rectangle",
            json!({"corner1": [0, -40], "corner2": [10, -30]}),
        )
        .unwrap();
    s.app
        .run("sketch.circle", json!({"center": [30, -35], "radius": 4}))
        .unwrap();
    s.app.run("sketch.finish", json!({})).unwrap();
    s.app.session.selection.clear();
    s.app
        .camera
        .set_standard_view(crate::camera::StandardView::Iso);
    s.app.fit_view();
    s.h.settle(&mut s.app, 3);
    let n = s.app.session.document.features().len();
    crate::dialogs::run_named(&mut s.app, "model.extrude");
    s.h.settle(&mut s.app, 2);
    assert!(
        matches!(
            s.app.dialog,
            Some(Dialog::FeatureEdit {
                awaiting_profiles: true,
                ..
            })
        ),
        "{}",
        s.app.status
    );
    let _ = sk;
    // A click on the box's top face: the extrude is of that face now.
    let before = volume(&s.app, s.bx);
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(15.0, 10.0, 10.0),
        Modifiers::NONE,
    );
    let Some(Dialog::FeatureEdit {
        id,
        awaiting_profiles,
        ..
    }) = &s.app.dialog
    else {
        panic!("the dialog closed: {}", s.app.status);
    };
    assert!(!awaiting_profiles, "{}", s.app.status);
    let f = s.app.session.document.feature(*id).unwrap();
    assert!(matches!(&f.kind, cad_doc::FeatureKind::Extrude(e) if e.faces.len() == 1));
    assert_eq!(s.app.session.document.features().len(), n + 1);
    assert!(volume(&s.app, s.bx) > before + 1000.0);
}

#[test]
fn sel_18_extrude_with_no_sketch_waits_for_a_face() {
    let mut s = scene();
    let n = s.app.session.document.features().len();
    crate::dialogs::run_named(&mut s.app, "model.extrude");
    assert!(
        matches!(s.app.dialog, Some(Dialog::Pending(_))),
        "{}",
        s.app.status
    );
    assert_eq!(s.app.session.document.features().len(), n, "no feature yet");
    // A curved face is refused, a planar face makes the extrude.
    let c5 = 5.0 / 2f64.sqrt();
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(50.0 + c5, 10.0 - c5, 6.0),
        Modifiers::NONE,
    );
    assert!(matches!(s.app.dialog, Some(Dialog::Pending(_))));
    assert_eq!(s.app.session.document.features().len(), n);
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(50.0, 10.0, 12.0),
        Modifiers::NONE,
    );
    assert!(
        matches!(s.app.dialog, Some(Dialog::FeatureEdit { .. })),
        "{}",
        s.app.status
    );
    assert_eq!(s.app.session.document.features().len(), n + 1);
    // Esc cancels: nothing left.
    key(&mut s.h, &mut s.app, egui::Key::Escape);
    assert_eq!(s.app.session.document.features().len(), n);
}

// ----- Delete by context --------------------------------------------------

#[test]
fn sel_20_to_25_the_delete_key_by_context() {
    let mut s = scene();
    let n = s.app.session.document.features().len();
    // A solid's face on the SOLID tab: refused, the alternative named.
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(15.0, 10.0, 10.0),
        Modifiers::NONE,
    );
    key(&mut s.h, &mut s.app, egui::Key::Delete);
    assert_eq!(s.app.session.document.features().len(), n);
    assert!(s.app.status.contains("SURFACE"), "{}", s.app.status);
    // On the SURFACE tab the face goes, the box becomes a surface body.
    s.app.ribbon_tab = crate::ui::RibbonTab::Surface;
    key(&mut s.h, &mut s.app, egui::Key::Delete);
    assert_eq!(s.app.session.document.features().len(), n + 1);
    let b = s.app.session.document.body(s.bx).unwrap();
    assert!(b.is_sheet() && b.faces.len() == 5);
    s.app.run("document.undo", json!({})).unwrap();
    s.app.ribbon_tab = crate::ui::RibbonTab::Solid;
    // Only an edge: nothing deleted, the status says why.
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(15.0, 0.0, 10.0),
        Modifiers::NONE,
    );
    key(&mut s.h, &mut s.app, egui::Key::Delete);
    assert_eq!(s.app.session.document.features().len(), n);
    assert!(
        s.app.status.contains("edges cannot be deleted"),
        "{}",
        s.app.status
    );
    // Two bodies: Remove features, one undo.
    s.app
        .run(
            "select.set",
            json!({"bodies": [cad_api::body_id_to_string(s.bx), cad_api::body_id_to_string(s.cyl)]}),
        )
        .unwrap();
    let depth = s.app.session.document.undo_depth();
    key(&mut s.h, &mut s.app, egui::Key::Delete);
    assert!(s.app.session.document.body(s.bx).is_none());
    assert!(s.app.session.document.body(s.cyl).is_none());
    assert_eq!(s.app.session.document.undo_depth(), depth + 1);
    s.app.run("document.undo", json!({})).unwrap();
    assert!(s.app.session.document.body(s.bx).is_some());
    // A feature others depend on (the block's box, which the fillet
    // rounds): Delete asks; Delete All takes both, one undo brings them
    // back.
    let first = s.block.feature;
    s.app
        .run("select.set", json!({"features": [first.0]}))
        .unwrap();
    key(&mut s.h, &mut s.app, egui::Key::Delete);
    assert!(
        matches!(s.app.dialog, Some(Dialog::ConfirmDelete { .. })),
        "{}",
        s.app.status
    );
    assert!(s.app.session.document.feature(first).is_some(), "not yet");
    s.h.settle(&mut s.app, 3);
    let yes = crate::ui::marked(&s.h.ctx, ("confirm_delete", "yes")).expect("Delete All");
    click_with(&mut s.h, &mut s.app, yes.center(), Modifiers::NONE);
    assert!(s.app.dialog.is_none());
    assert!(s.app.session.document.feature(first).is_none());
    s.app.run("document.undo", json!({})).unwrap();
    assert!(s.app.session.document.feature(first).is_some());
    // In a sketch: its geometry.
    s.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    let r = s
        .app
        .run("sketch.line", json!({"start": [0, -20], "end": [10, -20]}))
        .unwrap();
    let line = r["entities"][0].as_u64().unwrap();
    s.app
        .run("select.set", json!({"entities": [line]}))
        .unwrap();
    key(&mut s.h, &mut s.app, egui::Key::Delete);
    let sk = s.app.session.active_sketch.unwrap();
    let sketch = s.app.session.document.sketch(sk).unwrap();
    assert!(
        !sketch
            .sketch
            .entities
            .contains_key(&cad_sketch::EntityId(line as u32))
    );
}

// ----- Hide and show ------------------------------------------------------

/// The GPU's meshes as the renderer keeps them, without a GPU: uploads
/// arrive and `render::retain_meshes` drops what a frame does not keep.
fn gpu_frame(app: &mut CadApp, gpu: &mut HashMap<u64, ()>) -> FrameData {
    let f = app.build_frame();
    for up in &f.uploads {
        if up.vertices.is_empty() || up.indices.is_empty() {
            gpu.remove(&up.key);
        } else {
            gpu.insert(up.key, ());
        }
    }
    crate::render::retain_meshes(gpu, &f);
    f
}

/// A GPU that has every mesh of the scene (the frames the headless passes
/// built went nowhere): the scene uploads them all again.
fn fresh_gpu(app: &mut CadApp) -> HashMap<u64, ()> {
    app.sync_scene();
    for c in app.scene.bodies.values_mut() {
        c.dirty = true;
    }
    let mut gpu = HashMap::new();
    gpu_frame(app, &mut gpu);
    gpu
}

/// Is body `b` drawn this frame, from a mesh the GPU has?
fn drawn(app: &mut CadApp, gpu: &mut HashMap<u64, ()>, b: BodyId) -> bool {
    let f = gpu_frame(app, gpu);
    let Some(key) = app.scene.bodies.get(&b).map(|c| c.key) else {
        return false;
    };
    f.draws.iter().any(|d| d.key == key) && gpu.contains_key(&key)
}

#[test]
fn sel_26_a_body_hidden_while_others_change_is_drawn_again_when_shown() {
    let mut s = scene();
    let app = &mut s.app;
    let mut gpu = fresh_gpu(app);
    assert!(drawn(app, &mut gpu, s.bx));
    // Hidden with its light bulb (the browser's click handler).
    app.set_body_visible(s.bx, false);
    assert!(!drawn(app, &mut gpu, s.bx));
    for _ in 0..3 {
        gpu_frame(app, &mut gpu);
    }
    // Other bodies change: an extrude, a combine, a fillet, a pattern.
    let sk = app.run("sketch.create", json!({"plane": "XY"})).unwrap()["sketch"].clone();
    app.run(
        "sketch.rectangle",
        json!({"corner1": [70, 0], "corner2": [80, 10]}),
    )
    .unwrap();
    app.run("sketch.finish", json!({})).unwrap();
    let r = app
        .run("model.extrude", json!({"sketch": sk, "distance": 5}))
        .unwrap();
    let new = body_of(&r);
    gpu_frame(app, &mut gpu);
    app.run(
        "model.combine",
        json!({"target": cad_api::body_id_to_string(s.cyl), "tools": [cad_api::body_id_to_string(new)]}),
    )
    .unwrap();
    gpu_frame(app, &mut gpu);
    let e = edge_ref(app, s.block, DVec3::new(10.0, 40.0, 10.0));
    app.run("model.fillet", json!({"edges": [edge_str(e)], "radius": 1}))
        .unwrap();
    gpu_frame(app, &mut gpu);
    app.run(
        "model.pattern_rectangular",
        json!({"bodies": [cad_api::body_id_to_string(s.block)], "count": 2, "spacing": 30, "direction": [0, 1, 0]}),
    )
    .ok();
    gpu_frame(app, &mut gpu);
    // The hidden body itself is filleted, the design recomputed, undone and
    // redone.
    let e = edge_ref(app, s.bx, DVec3::new(15.0, 0.0, 10.0));
    app.run("model.fillet", json!({"edges": [edge_str(e)], "radius": 1}))
        .unwrap();
    gpu_frame(app, &mut gpu);
    app.run("document.regenerate", json!({"full": true}))
        .unwrap();
    gpu_frame(app, &mut gpu);
    app.run("document.undo", json!({})).unwrap();
    gpu_frame(app, &mut gpu);
    app.run("document.redo", json!({})).unwrap();
    gpu_frame(app, &mut gpu);
    assert!(app.session.document.is_body_hidden(s.bx));
    // Shown again: drawn, from its mesh.
    app.set_body_visible(s.bx, true);
    assert!(drawn(app, &mut gpu, s.bx), "the body stayed invisible");

    // Hidden, an edit elsewhere, shown, the edit undone: still shown.
    app.set_body_visible(s.bx, false);
    app.run(
        "model.box",
        json!({"corner": [100, 0, 0], "size": [5, 5, 5]}),
    )
    .unwrap();
    gpu_frame(app, &mut gpu);
    app.set_body_visible(s.bx, true);
    app.run("document.undo", json!({})).unwrap();
    assert!(!app.session.document.is_body_hidden(s.bx));
    assert!(drawn(app, &mut gpu, s.bx));

    // Saved hidden and opened again: shown with its bulb, drawn.
    app.set_body_visible(s.bx, false);
    let dir = std::env::temp_dir().join(format!("deuteriumcad-sel26-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("hidden.cadt");
    app.run("document.save", json!({"path": path.to_str().unwrap()}))
        .unwrap();
    app.run("document.open", json!({"path": path.to_str().unwrap()}))
        .unwrap();
    assert!(app.session.document.is_body_hidden(s.bx));
    gpu_frame(app, &mut gpu);
    app.set_body_visible(s.bx, true);
    assert!(drawn(app, &mut gpu, s.bx));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn sel_26_the_browser_bulb_shows_a_hidden_body_again() {
    let mut s = scene();
    let key = format!("body:{}", cad_api::body_id_to_string(s.bx));
    let bulb = |h: &Headless| crate::ui::marked(&h.ctx, ("bulb", key.clone())).expect("bulb");
    s.h.settle(&mut s.app, 3);
    let at = bulb(&s.h).center();
    click_with(&mut s.h, &mut s.app, at, Modifiers::NONE);
    assert!(s.app.session.document.is_body_hidden(s.bx));
    // The renderer from here on: it has every mesh, and frames go on while
    // the body is hidden and another body changes.
    let mut gpu = fresh_gpu(&mut s.app);
    let e = edge_ref(&s.app, s.block, DVec3::new(10.0, 40.0, 10.0));
    s.app
        .run("model.fillet", json!({"edges": [edge_str(e)], "radius": 1}))
        .unwrap();
    for _ in 0..3 {
        gpu_frame(&mut s.app, &mut gpu);
    }
    s.h.settle(&mut s.app, 3);
    let at = bulb(&s.h).center();
    click_with(&mut s.h, &mut s.app, at, Modifiers::NONE);
    assert!(!s.app.session.document.is_body_hidden(s.bx));
    assert!(
        drawn(&mut s.app, &mut gpu, s.bx),
        "the box stayed invisible"
    );
}

// ----- Real mouse input ---------------------------------------------------
//
// A hand on a mouse does not press and release on the same pixel within one
// frame: the pointer wanders a pixel or two between press and release, a
// press can be held for a while, the modifier keys go down before the press
// and come up after the release, and frames come about 16 ms apart.

/// One frame of the application with `events` as its input.
pub fn pass(h: &mut Headless, app: &mut CadApp, events: Vec<Event>) {
    let mut frame = eframe::Frame::_new_kittest();
    h.run_with(events, |ui| eframe::App::ui(app, ui, &mut frame));
}

/// A press or release of the left button at `p` with `modifiers` held.
pub fn left(p: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
    button(p, pressed, modifiers)
}

/// A click as a hand makes it: `modifiers` go down, the pointer comes to
/// rest on `p` and presses, wanders to `p + jitter` over `frames` frames,
/// releases there, and the keys come up. Long after the click before (never
/// part of a double click).
pub fn hand_click(
    h: &mut Headless,
    app: &mut CadApp,
    p: Pos2,
    jitter: egui::Vec2,
    frames: usize,
    modifiers: Modifiers,
) {
    h.settle(app, 25);
    pass(h, app, vec![Event::ModifiersChanged(modifiers)]);
    pass(h, app, vec![Event::PointerMoved(p)]);
    pass(h, app, vec![left(p, true, modifiers)]);
    for k in 1..=frames {
        let at = p + jitter * (k as f32 / frames.max(1) as f32);
        pass(h, app, vec![Event::PointerMoved(at)]);
    }
    pass(h, app, vec![left(p + jitter, false, modifiers)]);
    pass(h, app, vec![Event::ModifiersChanged(Modifiers::NONE)]);
    h.settle(app, 2);
}

/// [`hand_click`] at the screen point of `p` (after the layout settles).
pub fn hand_click_3d(
    h: &mut Headless,
    app: &mut CadApp,
    p: DVec3,
    jitter: egui::Vec2,
    modifiers: Modifiers,
) {
    h.settle(app, 2);
    let at = screen(app, p);
    hand_click(h, app, at, jitter, 3, modifiers);
}

/// A drag from `from` to `to` in `steps` moves with `modifiers` held, as a
/// hand makes it.
pub fn hand_drag(
    h: &mut Headless,
    app: &mut CadApp,
    from: Pos2,
    to: Pos2,
    steps: usize,
    modifiers: Modifiers,
) {
    h.settle(app, 25);
    pass(h, app, vec![Event::ModifiersChanged(modifiers)]);
    pass(h, app, vec![Event::PointerMoved(from)]);
    pass(h, app, vec![left(from, true, modifiers)]);
    for k in 1..=steps {
        let at = from + (to - from) * (k as f32 / steps as f32);
        pass(h, app, vec![Event::PointerMoved(at)]);
    }
    pass(h, app, vec![left(to, false, modifiers)]);
    pass(h, app, vec![Event::ModifiersChanged(Modifiers::NONE)]);
    h.settle(app, 2);
}

/// A click whose Shift or Ctrl comes up with the button: in the frame of
/// the release (`together`, the key state at the end of that frame has
/// lost it), or just before it (only the press carried it).
pub fn chord_click(
    h: &mut Headless,
    app: &mut CadApp,
    p: Pos2,
    modifiers: Modifiers,
    together: bool,
) {
    let q = p + egui::vec2(1.0, 1.0);
    h.settle(app, 25);
    pass(h, app, vec![Event::ModifiersChanged(modifiers)]);
    pass(h, app, vec![Event::PointerMoved(p)]);
    pass(h, app, vec![left(p, true, modifiers)]);
    pass(h, app, vec![Event::PointerMoved(q)]);
    if together {
        pass(
            h,
            app,
            vec![
                left(q, false, modifiers),
                Event::ModifiersChanged(Modifiers::NONE),
            ],
        );
    } else {
        pass(h, app, vec![Event::ModifiersChanged(Modifiers::NONE)]);
        pass(h, app, vec![left(q, false, Modifiers::NONE)]);
    }
    h.settle(app, 2);
}

/// Does the window show `text` (the selection summary at the right end of
/// the status bar, say)?
fn shows(s: &mut Scene, text: &str) -> bool {
    s.h.settle(&mut s.app, 1);
    s.h.app_texts_with(&mut s.app, vec![])
        .iter()
        .any(|t| t.text == text)
}

const TOP: DVec3 = DVec3::new(15.0, 10.0, 10.0);
const FRONT: DVec3 = DVec3::new(12.0, 0.0, 5.0);
const RIGHT: DVec3 = DVec3::new(30.0, 10.0, 5.0);
const CYL_TOP: DVec3 = DVec3::new(50.0, 10.0, 12.0);
const TOP_FRONT_EDGE: DVec3 = DVec3::new(15.0, 0.0, 10.0);

#[test]
fn sel_30_clicks_that_wander_a_few_pixels_select_add_remove_and_clear() {
    let mut s = scene();
    let (ft, ff) = (face_ref(&s.app, s.bx, TOP), face_ref(&s.app, s.bx, FRONT));
    let j = |x, y| egui::vec2(x, y);
    hand_click_3d(&mut s.h, &mut s.app, TOP, j(2.0, 1.0), Modifiers::NONE);
    assert_eq!(s.app.session.selection.faces, vec![ft], "{}", s.app.status);
    assert_eq!(s.app.status, "Selected: 1 face");
    assert!(shows(&mut s, "1 face"));
    // Shift adds.
    hand_click_3d(&mut s.h, &mut s.app, FRONT, j(-1.0, 3.0), Modifiers::SHIFT);
    assert_eq!(
        s.app.session.selection.faces,
        vec![ft, ff],
        "{}",
        s.app.status
    );
    assert_eq!(s.app.status, "Selected: 2 faces");
    assert!(shows(&mut s, "2 faces"));
    // Ctrl removes.
    hand_click_3d(&mut s.h, &mut s.app, TOP, j(3.0, -2.0), Modifiers::COMMAND);
    assert_eq!(s.app.session.selection.faces, vec![ff], "{}", s.app.status);
    assert_eq!(s.app.status, "Selected: 1 face");
    // An edge with Shift: "1 face, 1 edge".
    hand_click_3d(
        &mut s.h,
        &mut s.app,
        TOP_FRONT_EDGE,
        j(1.0, 0.0),
        Modifiers::SHIFT,
    );
    assert_eq!(s.app.status, "Selected: 1 face, 1 edge");
    assert!(shows(&mut s, "1 face, 1 edge"));
    // A plain click on empty canvas clears.
    let empty = s.app.viewport_rect.left_top() + egui::vec2(40.0, 140.0);
    hand_click(&mut s.h, &mut s.app, empty, j(2.0, 2.0), 3, Modifiers::NONE);
    assert!(
        s.app.session.selection.is_empty(),
        "{:?}",
        s.app.session.selection
    );
    assert!(!s.app.status.starts_with("Selected"), "{}", s.app.status);
    assert!(!shows(&mut s, "1 face, 1 edge"));
}

#[test]
fn sel_11_a_double_click_that_wanders_still_selects_the_loop() {
    let mut s = scene();
    let e = edge_ref(&s.app, s.bx, TOP_FRONT_EDGE);
    s.h.settle(&mut s.app, 45);
    let at = screen(&s.app, TOP_FRONT_EDGE);
    let (p, q, r) = (at, at + egui::vec2(1.0, 0.0), at + egui::vec2(1.0, 1.0));
    pass(&mut s.h, &mut s.app, vec![Event::PointerMoved(p)]);
    pass(&mut s.h, &mut s.app, vec![left(p, true, Modifiers::NONE)]);
    pass(&mut s.h, &mut s.app, vec![Event::PointerMoved(q)]);
    pass(&mut s.h, &mut s.app, vec![left(q, false, Modifiers::NONE)]);
    pass(&mut s.h, &mut s.app, vec![left(q, true, Modifiers::NONE)]);
    pass(&mut s.h, &mut s.app, vec![Event::PointerMoved(r)]);
    pass(&mut s.h, &mut s.app, vec![left(r, false, Modifiers::NONE)]);
    s.h.settle(&mut s.app, 2);
    let sel = &s.app.session.selection;
    assert_eq!(sel.edges.len(), 4, "{sel:?}");
    assert!(sel.edges.contains(&e));
    assert!(s.app.dialog.is_none());
}

#[test]
fn sel_31_a_press_held_still_for_a_second_is_a_click() {
    let mut s = scene();
    let (ft, ff) = (face_ref(&s.app, s.bx, TOP), face_ref(&s.app, s.bx, FRONT));
    s.h.settle(&mut s.app, 2);
    let at = screen(&s.app, TOP);
    // egui ends a click after 0.8 s: the press used to become a one-pixel
    // window that emptied the selection.
    hand_click(
        &mut s.h,
        &mut s.app,
        at,
        egui::vec2(1.0, 0.0),
        60,
        Modifiers::NONE,
    );
    let sel = &s.app.session.selection;
    assert_eq!(sel.faces, vec![ft], "{sel:?} {}", s.app.status);
    assert!(sel.bodies.is_empty(), "{sel:?}");
    s.h.settle(&mut s.app, 2);
    let at = screen(&s.app, FRONT);
    hand_click(
        &mut s.h,
        &mut s.app,
        at,
        egui::vec2(0.0, 2.0),
        60,
        Modifiers::SHIFT,
    );
    assert_eq!(s.app.session.selection.faces, vec![ft, ff]);
}

#[test]
fn sel_32_window_drags_of_ten_pixels_replace_and_honour_shift_and_ctrl() {
    let mut s = scene();
    hand_click_3d(
        &mut s.h,
        &mut s.app,
        CYL_TOP,
        egui::vec2(1.0, 1.0),
        Modifiers::NONE,
    );
    assert_eq!(s.app.session.selection.faces.len(), 1);
    // A crossing window (right to left) about 10 px across over a body.
    let poke = |s: &mut Scene, p: DVec3, keys: Modifiers| {
        s.h.settle(&mut s.app, 2);
        let at = screen(&s.app, p);
        let (a, b) = (at + egui::vec2(5.0, -3.0), at + egui::vec2(-5.0, 3.0));
        hand_drag(&mut s.h, &mut s.app, a, b, 5, keys);
    };
    // No key: the box in place of the face.
    poke(&mut s, TOP, Modifiers::NONE);
    let sel = &s.app.session.selection;
    assert_eq!(sel.bodies, vec![s.bx], "{sel:?} {}", s.app.status);
    assert!(sel.faces.is_empty(), "{sel:?}");
    assert_eq!(s.app.status, "Window selection: 1 body; selected: 1 body");
    // Shift: the cylinder added.
    poke(&mut s, CYL_TOP, Modifiers::SHIFT);
    assert_eq!(
        s.app.session.selection.bodies,
        vec![s.bx, s.cyl],
        "{}",
        s.app.status
    );
    assert_eq!(
        s.app.status,
        "Window selection: 1 body added; selected: 2 bodies"
    );
    assert!(shows(&mut s, "2 bodies"));
    // Ctrl: the box taken away.
    poke(&mut s, TOP, Modifiers::COMMAND);
    assert_eq!(
        s.app.session.selection.bodies,
        vec![s.cyl],
        "{}",
        s.app.status
    );
    assert_eq!(
        s.app.status,
        "Window selection: 1 body removed; selected: 1 body"
    );
}

#[test]
fn sel_33_shift_and_ctrl_count_when_let_go_with_the_button() {
    let mut s = scene();
    let (ft, ff, fr) = (
        face_ref(&s.app, s.bx, TOP),
        face_ref(&s.app, s.bx, FRONT),
        face_ref(&s.app, s.bx, RIGHT),
    );
    hand_click_3d(
        &mut s.h,
        &mut s.app,
        TOP,
        egui::vec2(1.0, 0.0),
        Modifiers::NONE,
    );
    let chord = |s: &mut Scene, p: DVec3, keys: Modifiers, together: bool| {
        s.h.settle(&mut s.app, 2);
        let at = screen(&s.app, p);
        chord_click(&mut s.h, &mut s.app, at, keys, together);
    };
    // Shift up in the frame of the release: added, not a new selection.
    chord(&mut s, FRONT, Modifiers::SHIFT, true);
    assert_eq!(
        s.app.session.selection.faces,
        vec![ft, ff],
        "{}",
        s.app.status
    );
    // Shift up just before the release: still added.
    chord(&mut s, RIGHT, Modifiers::SHIFT, false);
    assert_eq!(s.app.session.selection.faces, vec![ft, ff, fr]);
    // Ctrl up with the release, then just before it: removed.
    chord(&mut s, TOP, Modifiers::COMMAND, true);
    assert_eq!(s.app.session.selection.faces, vec![ff, fr]);
    chord(&mut s, FRONT, Modifiers::COMMAND, false);
    assert_eq!(s.app.session.selection.faces, vec![fr]);
    assert_eq!(s.app.status, "Selected: 1 face");
}

#[test]
fn sel_34_a_window_starts_only_past_the_drag_threshold() {
    let mut s = scene();
    hand_click_3d(
        &mut s.h,
        &mut s.app,
        CYL_TOP,
        egui::vec2(1.0, 1.0),
        Modifiers::NONE,
    );
    let before = s.app.session.selection.clone();
    s.h.settle(&mut s.app, 25);
    let at = screen(&s.app, TOP);
    pass(&mut s.h, &mut s.app, vec![Event::PointerMoved(at)]);
    pass(&mut s.h, &mut s.app, vec![left(at, true, Modifiers::NONE)]);
    // Within the threshold (6 points): no window, the selection as it was,
    // the hover still on what the button went down on.
    let pressed_on = s.app.hover.map(|h| (h.body, h.face, h.edge));
    for d in [1.0, 2.5, 4.0, 5.5] {
        pass(
            &mut s.h,
            &mut s.app,
            vec![Event::PointerMoved(at + egui::vec2(-d, d * 0.3))],
        );
        assert!(s.app.model_select.drag.is_none(), "a window at {d} px");
        assert_eq!(s.app.session.selection, before);
        assert_eq!(s.app.hover.map(|h| (h.body, h.face, h.edge)), pressed_on);
    }
    // Past it: the window, from where the button went down.
    let to = at + egui::vec2(-10.0, 4.0);
    pass(&mut s.h, &mut s.app, vec![Event::PointerMoved(to)]);
    let path = s
        .app
        .model_select
        .drag
        .clone()
        .expect("a window past 6 points");
    let r = s.app.viewport_rect;
    let origin = cad_math::DVec2::new((at.x - r.min.x) as f64, (at.y - r.min.y) as f64);
    assert!(path[0].distance(origin) < 1e-3, "{path:?} from {origin:?}");
    assert_eq!(
        s.app.session.selection, before,
        "nothing taken before the release"
    );
    pass(&mut s.h, &mut s.app, vec![left(to, false, Modifiers::NONE)]);
    s.h.settle(&mut s.app, 2);
    assert!(s.app.model_select.drag.is_none());
    assert_eq!(
        s.app.session.selection.bodies,
        vec![s.bx],
        "{}",
        s.app.status
    );
}

#[test]
fn sel_35_esc_gives_up_a_window_being_dragged() {
    let mut s = scene();
    hand_click_3d(
        &mut s.h,
        &mut s.app,
        CYL_TOP,
        egui::vec2(1.0, 1.0),
        Modifiers::NONE,
    );
    let before = s.app.session.selection.clone();
    s.h.settle(&mut s.app, 25);
    let at = screen(&s.app, TOP);
    pass(&mut s.h, &mut s.app, vec![Event::PointerMoved(at)]);
    pass(&mut s.h, &mut s.app, vec![left(at, true, Modifiers::NONE)]);
    pass(
        &mut s.h,
        &mut s.app,
        vec![Event::PointerMoved(at + egui::vec2(-20.0, 10.0))],
    );
    assert!(s.app.model_select.drag.is_some());
    let esc = |pressed| Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    pass(&mut s.h, &mut s.app, vec![esc(true)]);
    pass(&mut s.h, &mut s.app, vec![esc(false)]);
    assert!(s.app.model_select.drag.is_none(), "the window stays");
    let to = at + egui::vec2(-40.0, 20.0);
    pass(&mut s.h, &mut s.app, vec![Event::PointerMoved(to)]);
    assert!(s.app.model_select.drag.is_none(), "the window came back");
    pass(&mut s.h, &mut s.app, vec![left(to, false, Modifiers::NONE)]);
    s.h.settle(&mut s.app, 2);
    assert_eq!(s.app.session.selection, before, "{}", s.app.status);
}

#[test]
fn sel_36_the_hover_follows_the_pointer_while_shift_or_ctrl_is_held() {
    let mut s = scene();
    let (ft, ff) = (face_ref(&s.app, s.bx, TOP), face_ref(&s.app, s.bx, FRONT));
    for keys in [Modifiers::SHIFT, Modifiers::COMMAND] {
        pass(&mut s.h, &mut s.app, vec![Event::ModifiersChanged(keys)]);
        for (p, f) in [(TOP, ft), (FRONT, ff), (TOP, ft)] {
            let at = screen(&s.app, p);
            hover_at(&mut s.h, &mut s.app, at);
            assert_eq!(hovered(&s.app), (Some(f.name), None), "{keys:?}");
            assert!(face_lit(&mut s.app, f), "{keys:?}");
        }
        pass(
            &mut s.h,
            &mut s.app,
            vec![Event::ModifiersChanged(Modifiers::NONE)],
        );
    }
}

#[test]
fn sel_37_a_drag_from_the_navigation_bar_or_view_gizmo_draws_no_window() {
    let mut s = scene();
    hand_click_3d(
        &mut s.h,
        &mut s.app,
        CYL_TOP,
        egui::vec2(1.0, 1.0),
        Modifiers::NONE,
    );
    let before = s.app.session.selection.clone();
    s.h.settle(&mut s.app, 2);
    let (bar, gizmo) = (s.app.nav_bar_rect, s.app.view_gizmo_rect);
    assert!(bar.is_positive() && gizmo.is_positive());
    // Just inside their edges, where egui offers the canvas below the drag
    // of a press on something that only takes clicks.
    for from in [
        bar.left_center() + egui::vec2(2.0, 0.0),
        bar.center_top() + egui::vec2(0.0, 2.0),
        gizmo.left_bottom() + egui::vec2(2.0, -2.0),
    ] {
        let to = from + egui::vec2(-60.0, -40.0);
        hand_drag(&mut s.h, &mut s.app, from, to, 8, Modifiers::NONE);
        assert!(s.app.model_select.drag.is_none());
        assert_eq!(s.app.session.selection, before, "from {from:?}");
    }
}

// ----- The browser's rows with real mouse input --------------------------

/// The middle of the browser row marked `key` ("body:…", "sketch:…"), once
/// the layout has settled.
fn row_at(s: &mut Scene, key: String) -> Pos2 {
    s.h.settle(&mut s.app, 2);
    crate::ui::marked(&s.h.ctx, ("row", key.clone()))
        .unwrap_or_else(|| panic!("no browser row {key}"))
        .center()
}

fn body_row(s: &mut Scene, b: BodyId) -> Pos2 {
    row_at(s, format!("body:{}", cad_api::body_id_to_string(b)))
}

/// Two finished sketches (a rectangle each on XY), back in model mode
/// (making a sketch clears the selection).
fn two_sketches(s: &mut Scene) -> [cad_doc::FeatureId; 2] {
    [0, 1].map(|k| {
        let r = s.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
        let id = cad_doc::FeatureId(r["sketch"].as_u64().unwrap() as u32);
        s.app
            .run(
                "sketch.rectangle",
                json!({"corner1": [-20 - 10 * k, -12], "corner2": [20, 12]}),
            )
            .unwrap();
        s.app.run("sketch.finish", json!({})).unwrap();
        id
    })
}

#[test]
fn sel_40_a_browser_row_held_still_for_a_second_is_a_click() {
    let mut s = scene();
    let (bx, cyl, block) = (s.bx, s.cyl, s.block);
    // egui ends a click after 0.8 s: a row held a moment longer was not
    // clicked at all.
    let still = egui::vec2(1.0, 0.0);
    let at = body_row(&mut s, bx);
    hand_click(&mut s.h, &mut s.app, at, still, 60, Modifiers::NONE);
    assert_eq!(s.app.session.selection.bodies, vec![bx]);
    // Shift adds another body, Ctrl takes a selected one out, a plain long
    // press selects one alone.
    let at = body_row(&mut s, cyl);
    hand_click(&mut s.h, &mut s.app, at, still, 60, Modifiers::SHIFT);
    assert_eq!(s.app.session.selection.bodies, vec![bx, cyl]);
    let at = body_row(&mut s, bx);
    hand_click(&mut s.h, &mut s.app, at, still, 60, Modifiers::COMMAND);
    assert_eq!(s.app.session.selection.bodies, vec![cyl]);
    let at = body_row(&mut s, block);
    hand_click(&mut s.h, &mut s.app, at, still, 60, Modifiers::NONE);
    assert_eq!(s.app.session.selection.bodies, vec![block]);
    // The rows of sketches likewise.
    let [a, b] = two_sketches(&mut s);
    let at = row_at(&mut s, format!("sketch:{}", a.0));
    hand_click(&mut s.h, &mut s.app, at, still, 60, Modifiers::NONE);
    assert_eq!(s.app.session.selection.features, vec![a]);
    assert!(s.app.session.selection.bodies.is_empty());
    let at = row_at(&mut s, format!("sketch:{}", b.0));
    hand_click(&mut s.h, &mut s.app, at, still, 60, Modifiers::SHIFT);
    assert_eq!(s.app.session.selection.features, vec![a, b]);
    assert!(
        s.app.session.active_sketch.is_none(),
        "no sketch was opened"
    );
}

#[test]
fn sel_41_shift_and_ctrl_on_a_browser_row_count_when_let_go_with_the_button() {
    let mut s = scene();
    let (bx, cyl, block) = (s.bx, s.cyl, s.block);
    let [a, _] = two_sketches(&mut s);
    let at = body_row(&mut s, bx);
    hand_click(
        &mut s.h,
        &mut s.app,
        at,
        egui::vec2(1.0, 0.0),
        3,
        Modifiers::NONE,
    );
    assert_eq!(s.app.session.selection.bodies, vec![bx]);
    let chord = |s: &mut Scene, b: BodyId, keys: Modifiers, together: bool| {
        let at = body_row(s, b);
        chord_click(&mut s.h, &mut s.app, at, keys, together);
    };
    // Shift up in the frame of the release: added, not a new selection.
    chord(&mut s, cyl, Modifiers::SHIFT, true);
    assert_eq!(s.app.session.selection.bodies, vec![bx, cyl]);
    // Shift up just before the release: still added.
    chord(&mut s, block, Modifiers::SHIFT, false);
    assert_eq!(s.app.session.selection.bodies, vec![bx, cyl, block]);
    // Ctrl up with the release, then just before it: taken out.
    chord(&mut s, bx, Modifiers::COMMAND, true);
    assert_eq!(s.app.session.selection.bodies, vec![cyl, block]);
    chord(&mut s, cyl, Modifiers::COMMAND, false);
    assert_eq!(s.app.session.selection.bodies, vec![block]);
    // A sketch row joins the selection the same way.
    let at = row_at(&mut s, format!("sketch:{}", a.0));
    chord_click(&mut s.h, &mut s.app, at, Modifiers::SHIFT, true);
    assert_eq!(s.app.session.selection.features, vec![a]);
    assert_eq!(s.app.session.selection.bodies, vec![block]);
}

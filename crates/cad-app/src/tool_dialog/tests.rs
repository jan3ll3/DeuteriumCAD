//! Headless tests of the tool dialogs (`docs/behaviour/
//! design-workspace.md` 10, DLG-01 to DLG-16): Unstitch first (Janelle's
//! case: with nothing selected its dialog waits, a click on a face of a
//! surface takes the surface, OK unstitches; a face selected before the
//! tool goes into its field at once), then every tool of the table, the
//! real application driven by its entry points, with clicks where a face
//! stands for its body.

use super::*;
use crate::headless::{Headless, new_app};
use crate::selection_tests::{click_3d, face_ref, hand_click, screen};
use crate::ui::{Action, run_action};
use crate::ui_design::{self as d, AppAction};
use cad_api::{EdgeRef, FaceRef};
use cad_math::DVec3;
use egui::Modifiers;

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

/// The texts the window paints.
fn texts(h: &mut Headless, app: &mut CadApp) -> Vec<String> {
    h.settle(app, 2);
    h.app_texts_with(app, vec![])
        .into_iter()
        .map(|t| t.text)
        .collect()
}

/// A quick click on the widget marked `key` (a field's ×, Clear All).
fn click_mark(h: &mut Headless, app: &mut CadApp, key: impl std::hash::Hash + std::fmt::Debug) {
    h.settle(app, 3);
    let r = crate::ui::marked(&h.ctx, &key).unwrap_or_else(|| panic!("{key:?} is not on screen"));
    hand_click(h, app, r.center(), egui::Vec2::ZERO, 1, Modifiers::NONE);
}

/// The timeline as data: what Cancel, Esc and one undo must restore.
fn timeline(app: &CadApp) -> Value {
    serde_json::to_value(
        app.session
            .document
            .features()
            .iter()
            .map(|f| (f.name.clone(), f.suppressed, f.kind.clone()))
            .collect::<Vec<_>>(),
    )
    .unwrap()
}

#[test]
fn fillet_two_lengths_is_available_before_selection() {
    let (mut h, mut app) = new_app(1.0);
    crate::dialogs::run_named(&mut app, "model.fillet");
    let shown = texts(&mut h, &mut app);
    assert!(shown.iter().any(|s| s == "Two Lengths"));
    assert!(!shown.iter().any(|s| s == "Length 2"));
    click_mark(&mut h, &mut app, ("field", "two_lengths"));
    let shown = texts(&mut h, &mut app);
    assert!(shown.iter().any(|s| s == "Length 1"));
    assert!(shown.iter().any(|s| s == "Length 2"));
    assert!(shown.iter().any(|s| s == "Flip"));
    assert!(!shown.iter().any(|s| s == "Deform Beyond Limit"));
    assert_eq!(pending(&app).args()["two_lengths"], true);
}

#[test]
fn fillet_type_choice_switches_between_radius_and_two_lengths() {
    let (mut h, mut app) = new_app(1.0);
    let r = app
        .run("model.box", json!({"corner": [0,0,0], "size": [30,20,10]}))
        .unwrap();
    let b = created(&r);
    let body = app.session.document.body(b).unwrap();
    let name = body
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
    app.session.selection.edges.push(EdgeRef { body: b, name });
    crate::dialogs::run_named(&mut app, "model.fillet");
    click_mark(&mut h, &mut app, ("field", "chord"));
    click_mark(&mut h, &mut app, ("field", "type"));
    click_mark(&mut h, &mut app, ("option", "type", "two_lengths"));
    let shown = texts(&mut h, &mut app);
    assert!(shown.iter().any(|s| s == "Length 1"));
    assert!(shown.iter().any(|s| s == "Length 2"));
    assert!(!shown.iter().any(|s| s == "Chord Length"));
    assert!(matches!(
        &app.dialog,
        Some(Dialog::FeatureEdit { error: None, .. })
    ));
    let Some(Dialog::FeatureEdit { tool: Some(t), .. }) = &app.dialog else {
        panic!("no tool")
    };
    assert!(!t.edits.contains_key("chord"));
    click_mark(&mut h, &mut app, ("field", "type"));
    click_mark(&mut h, &mut app, ("option", "type", "radius"));
    let shown = texts(&mut h, &mut app);
    assert!(shown.iter().any(|s| s == "Radius"));
    assert!(!shown.iter().any(|s| s == "Length 2"));
}

#[test]
fn blend_dialogs_show_chain_and_overlap_flags_before_any_pick() {
    for command in ["model.fillet", "model.chamfer"] {
        let (mut h, mut app) = new_app(1.0);
        crate::dialogs::run_named(&mut app, command);
        let shown = texts(&mut h, &mut app);
        assert!(
            shown.iter().any(|s| s == "Tangent Chain"),
            "{command}: {shown:?}"
        );
        assert!(
            shown.iter().any(|s| s == "Resolve Overlaps"),
            "{command}: {shown:?}"
        );
        assert_eq!(pending(&app).args()["tangent_chain"], true);
        // Off by default (an oversized round on a prism's top took minutes
        // with it on), as in the commands.
        assert_eq!(pending(&app).args()["resolve_overlaps"], false);
        assert_eq!(pending(&app).args()["auto_limit"], true);
        assert!(shown.iter().any(|s| s == "Auto Limit"));
        if command == "model.fillet" {
            assert!(shown.iter().any(|s| s == "Deform Beyond Limit"));
            assert_eq!(pending(&app).args()["deform_beyond_limit"], false);
        }
        click_mark(&mut h, &mut app, ("field", "tangent_chain"));
        click_mark(&mut h, &mut app, ("field", "resolve_overlaps"));
        assert_eq!(pending(&app).args()["tangent_chain"], false);
        assert_eq!(pending(&app).args()["resolve_overlaps"], true);
    }
}

// ---------------------------------------------------------------------
// Unstitch: the case that started it
// ---------------------------------------------------------------------

/// A box and, in front of it, an L-shaped surface (two faces, open edges)
/// in the home view.
struct Wall {
    h: Headless,
    app: CadApp,
    bx: BodyId,
    wall: BodyId,
}

fn wall() -> Wall {
    let (mut h, mut app) = new_app(1.0);
    let bx = created(
        &app.run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": [30, 20, 10]}),
        )
        .unwrap(),
    );
    let sk = app.run("sketch.create", json!({"plane": "XY"})).unwrap()["sketch"].clone();
    app.run("sketch.line", json!({"start": [-30, -10], "end": [0, -10]}))
        .unwrap();
    app.run(
        "sketch.line",
        json!({"start": [-30, -10], "end": [-30, 20]}),
    )
    .unwrap();
    app.run("sketch.finish", json!({})).unwrap();
    let wall = created(
        &app.run("surface.extrude", json!({"sketch": sk, "distance": 12}))
            .unwrap(),
    );
    assert!(app.session.document.body(wall).unwrap().is_sheet());
    app.session.selection.clear();
    app.camera
        .set_standard_view(crate::camera::StandardView::Iso);
    app.fit_view();
    h.settle(&mut app, 3);
    Wall { h, app, bx, wall }
}

/// A point on the long face of the wall (y = -10).
const WALL_FACE: DVec3 = DVec3::new(-15.0, -10.0, 6.0);

/// The bodies an Unstitch made of `wall`: surfaces, one per face.
fn sheets(app: &CadApp) -> usize {
    app.session
        .document
        .bodies()
        .values()
        .filter(|b| b.is_sheet())
        .count()
}

#[test]
fn dlg_unstitch_waits_takes_a_clicked_face_as_its_surface_and_ok_unstitches() {
    let mut s = wall();
    let before = timeline(&s.app);
    let depth = s.app.session.document.undo_depth();
    // SURFACE > Unstitch with nothing selected: its dialog, the field
    // empty, the status bar saying what to pick, OK off.
    run_action(&mut s.app, d::UNSTITCH.action);
    let p = pending(&s.app);
    assert!(p.inputs[0].held.is_empty());
    assert!(!ready(s.app.dialog.as_ref().unwrap()));
    assert!(
        s.app.status.contains("select the bodies to unstitch")
            && s.app.status.contains("a face or an edge of it will do"),
        "{}",
        s.app.status
    );
    let t = texts(&mut s.h, &mut s.app);
    for want in [
        "Unstitch",
        "Faces/Bodies",
        "Select",
        "Clear All",
        "OK",
        "Cancel",
    ] {
        assert!(t.iter().any(|x| x == want), "{want}: {t:?}");
    }
    // A click on a face of the surface: the field holds the surface (by
    // name), the preview unstitches it, the click selected nothing.
    click_3d(&mut s.h, &mut s.app, WALL_FACE, Modifiers::NONE);
    let name = s.app.session.body_name(s.wall);
    let Some(Dialog::FeatureEdit { tool: Some(t), .. }) = &s.app.dialog else {
        panic!("no preview: {}", s.app.status);
    };
    assert_eq!(t.pending.inputs[0].held, vec![Item::Body(s.wall)]);
    assert!(s.app.session.selection.is_empty() || s.app.session.selection.faces.is_empty());
    assert_eq!(sheets(&s.app), 2, "the preview separates the two faces");
    let t = texts(&mut s.h, &mut s.app);
    assert!(t.contains(&name), "{name}: {t:?}");
    // OK: one undo step for all of it.
    click_mark(&mut s.h, &mut s.app, ("dialog", "ok"));
    assert!(s.app.dialog.is_none());
    assert_eq!(s.app.session.document.undo_depth(), depth + 1);
    assert_eq!(sheets(&s.app), 2);
    s.app.run("document.undo", json!({})).unwrap();
    assert_eq!(timeline(&s.app), before);
    assert_eq!(sheets(&s.app), 1);
}

#[test]
fn dlg_unstitch_with_a_face_selected_holds_its_surface_at_once() {
    let mut s = wall();
    let before = timeline(&s.app);
    let depth = s.app.session.document.undo_depth();
    let face = face_ref(&s.app, s.wall, WALL_FACE);
    s.app.session.selection.faces = vec![face];
    run_action(&mut s.app, d::UNSTITCH.action);
    let Some(Dialog::FeatureEdit { tool: Some(t), .. }) = &s.app.dialog else {
        panic!("no preview: {}", s.app.status);
    };
    assert_eq!(t.pending.inputs[0].held, vec![Item::Body(s.wall)]);
    assert_eq!(sheets(&s.app), 2);
    // The viewport shows the surface held (on the bodies before the
    // preview), not the face selected before.
    let (_, held) = held_before(&s.app).expect("held on the bodies before");
    assert_eq!(held.bodies, vec![s.wall]);
    // The × of the field: the preview goes, the field waits for a pick.
    click_mark(&mut s.h, &mut s.app, ("selector_clear", "bodies"));
    let p = pending(&s.app);
    assert!(p.inputs[0].held.is_empty());
    assert_eq!(timeline(&s.app), before, "no preview with the field empty");
    // A click on the box takes the box (a solid unstitches too); Esc
    // cancels: nothing is left and the face is selected again.
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(15.0, 10.0, 10.0),
        Modifiers::NONE,
    );
    let Some(Dialog::FeatureEdit { tool: Some(t), .. }) = &s.app.dialog else {
        panic!("no preview of the box: {}", s.app.status);
    };
    assert_eq!(t.pending.inputs[0].held, vec![Item::Body(s.bx)]);
    s.app.escape();
    assert!(s.app.dialog.is_none());
    assert_eq!(timeline(&s.app), before);
    assert_eq!(s.app.session.document.undo_depth(), depth);
    assert_eq!(s.app.session.selection.faces, vec![face]);
}

#[test]
fn dlg_clicks_go_to_the_field_never_to_the_selection_while_a_dialog_is_open() {
    let mut s = wall();
    // Split Body with nothing selected: a click on the box fills Body to
    // Split (the selection stays empty), the Splitting Tool field takes the
    // next click; Clear All empties both.
    crate::dialogs::run_named(&mut s.app, "model.split_body");
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(15.0, 10.0, 10.0),
        Modifiers::NONE,
    );
    let p = pending(&s.app);
    assert_eq!(p.inputs[0].held, vec![Item::Body(s.bx)]);
    assert_eq!(p.active, Some(1), "the Splitting Tool field is next");
    assert!(s.app.session.selection.is_empty(), "nothing was selected");
    assert!(s.app.status.contains("splitting plane"), "{}", s.app.status);
    // Shown in the selection colour: the box as the canvas selection.
    let sel = canvas_selection(&s.app).unwrap();
    assert_eq!(sel.bodies, vec![s.bx]);
    click_mark(&mut s.h, &mut s.app, ("dialog", "clear_all"));
    let p = pending(&s.app);
    assert!(p.inputs.iter().all(|f| f.held.is_empty()));
    assert_eq!(p.active, Some(0));
    // Cancel restores nothing to undo, and the dialog is gone.
    click_mark(&mut s.h, &mut s.app, ("dialog", "cancel"));
    assert!(s.app.dialog.is_none());
    assert_eq!(s.app.status, "Cancelled");
}

#[test]
fn dlg_enter_is_ok_once_the_fields_are_filled_and_esc_is_cancel() {
    let mut s = wall();
    let before = timeline(&s.app);
    let depth = s.app.session.document.undo_depth();
    let key = |s: &mut Wall, k: egui::Key| {
        let ev = |pressed| egui::Event::Key {
            key: k,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        s.h.settle(&mut s.app, 2);
        s.h.app_frame_with(&mut s.app, vec![ev(true)]);
        s.h.app_frame_with(&mut s.app, vec![ev(false)]);
        s.h.settle(&mut s.app, 2);
    };
    // Remove with nothing selected: Enter does nothing (OK is off).
    run_action(&mut s.app, d::REMOVE.action);
    key(&mut s, egui::Key::Enter);
    assert!(matches!(s.app.dialog, Some(Dialog::Pending(_))));
    // The box clicked: Enter is OK, the box is removed, one undo step.
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(15.0, 10.0, 10.0),
        Modifiers::NONE,
    );
    assert!(ready(s.app.dialog.as_ref().unwrap()));
    key(&mut s, egui::Key::Enter);
    assert!(s.app.dialog.is_none(), "{}", s.app.status);
    assert!(s.app.session.document.body(s.bx).is_none());
    assert_eq!(s.app.session.document.undo_depth(), depth + 1);
    s.app.run("document.undo", json!({})).unwrap();
    assert_eq!(timeline(&s.app), before);
    // Esc in the feature's dialog: Cancel.
    s.app.session.selection.bodies = vec![s.bx];
    run_action(&mut s.app, d::MOVE_COPY.action);
    assert!(matches!(s.app.dialog, Some(Dialog::FeatureEdit { .. })));
    key(&mut s, egui::Key::Escape);
    assert!(s.app.dialog.is_none());
    assert_eq!(timeline(&s.app), before);
}

#[test]
fn dlg_a_tool_dialog_field_change_runs_the_command_again_keeping_the_values() {
    let mut s = wall();
    // Move/Copy of the box with a typed translation; the wall added in its
    // Objects field: one Move of both, the translation kept.
    s.app.session.selection.bodies = vec![s.bx];
    run_action(&mut s.app, d::MOVE_COPY.action);
    let Some(Dialog::FeatureEdit { id, .. }) = s.app.dialog.clone() else {
        panic!("no Move dialog: {}", s.app.status);
    };
    // As the dialog applies a typed value: through `feature.edit`, kept by
    // the tool run.
    let mut d = s.app.dialog.take().unwrap();
    if let Dialog::FeatureEdit { tool: Some(t), .. } = &mut d {
        s.app
            .run(
                "feature.edit",
                json!({"id": id.0, "changes": {"translation": [0, 0, 25]}}),
            )
            .unwrap();
        t.edits.insert("translation".into(), json!([0, 0, 25]));
    }
    s.app.dialog = Some(d);
    give(&mut s.app, vec![Item::Body(s.wall)]).unwrap();
    let Some(Dialog::FeatureEdit {
        id: again,
        tool: Some(t),
        ..
    }) = &s.app.dialog
    else {
        panic!("no Move dialog after the change: {}", s.app.status);
    };
    assert_eq!(*again, id, "the same feature, made again");
    assert_eq!(
        t.pending.inputs[0].held,
        vec![Item::Body(s.bx), Item::Body(s.wall)]
    );
    for b in [s.bx, s.wall] {
        let z = s.app.session.document.body(b).unwrap().bbox().min.z;
        assert!((z - 25.0).abs() < 1e-6, "{z}");
    }
}

// ---------------------------------------------------------------------
// Every tool of the table
// ---------------------------------------------------------------------

/// The design every tool is tried on: a box, an overlapping block, a
/// cylinder, a surface wall and a flat surface patch, a sketch with closed
/// profiles, a sketch with an open path, a construction plane through the
/// box and three construction points, and a mesh body, in the home view.
struct Design {
    h: Headless,
    app: CadApp,
    bx: BodyId,
    block: BodyId,
    cyl: BodyId,
    wall: BodyId,
    patch: BodyId,
    mesh: BodyId,
    profile: FeatureId,
    path: FeatureId,
    plane: FeatureId,
    points: [FeatureId; 3],
}

fn obj_cube(at: DVec3) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("deuteriumcad-tooldlg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Tests run in parallel threads of one process and each writes its own
    // cube: a file per call, so none reads a cube another test is writing.
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.join(format!("cube-{n}.obj"));
    let mut s = String::new();
    for i in 0..8u8 {
        s += &format!(
            "v {} {} {}\n",
            at.x + f64::from(i & 1) * 10.0,
            at.y + f64::from((i >> 1) & 1) * 10.0,
            at.z + f64::from((i >> 2) & 1) * 10.0
        );
    }
    for q in [
        [1, 3, 4, 2],
        [5, 6, 8, 7],
        [1, 2, 6, 5],
        [3, 7, 8, 4],
        [1, 5, 7, 3],
        [2, 4, 8, 6],
    ] {
        s += &format!("f {} {} {} {}\n", q[0], q[1], q[2], q[3]);
    }
    std::fs::write(&path, s).unwrap();
    path
}

fn design() -> Design {
    let (mut h, mut app) = new_app(1.0);
    let run = |app: &mut CadApp, c: &str, a: Value| app.run(c, a).unwrap();
    let bx = created(&run(
        &mut app,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [30, 20, 10]}),
    ));
    let block = created(&run(
        &mut app,
        "model.box",
        json!({"corner": [20, 5, 0], "size": [20, 10, 10]}),
    ));
    let cyl = created(&run(
        &mut app,
        "model.cylinder",
        json!({"base": [-25, 10, 0], "axis": [0, 0, 1], "radius": 5, "height": 12}),
    ));
    let sk = run(&mut app, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut app,
        "sketch.line",
        json!({"start": [0, -20], "end": [30, -20]}),
    );
    run(
        &mut app,
        "sketch.line",
        json!({"start": [30, -20], "end": [30, -10]}),
    );
    run(&mut app, "sketch.finish", json!({}));
    let wall = created(&run(
        &mut app,
        "surface.extrude",
        json!({"sketch": sk, "distance": 8}),
    ));
    let sk = run(&mut app, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut app,
        "sketch.rectangle",
        json!({"corner1": [5, -50], "corner2": [25, -35]}),
    );
    run(&mut app, "sketch.finish", json!({}));
    let patch = created(&run(&mut app, "surface.patch", json!({"sketch": sk})));
    let profile = run(&mut app, "sketch.create", json!({"plane": "XY"}))["sketch"]
        .as_u64()
        .unwrap();
    run(
        &mut app,
        "sketch.rectangle",
        json!({"corner1": [-45, 30], "corner2": [-30, 40]}),
    );
    run(&mut app, "sketch.finish", json!({}));
    let path = run(&mut app, "sketch.create", json!({"plane": "XY"}))["sketch"]
        .as_u64()
        .unwrap();
    run(
        &mut app,
        "sketch.line",
        json!({"start": [50, -40], "end": [80, -40]}),
    );
    run(&mut app, "sketch.finish", json!({}));
    let plane = run(
        &mut app,
        "model.plane_offset",
        json!({"base": "YZ", "distance": 15}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    let mut points = [FeatureId(0); 3];
    for (i, p) in [[60.0, 0.0, 0.0], [70.0, 0.0, 0.0], [60.0, 10.0, 0.0]]
        .iter()
        .enumerate()
    {
        let r = run(&mut app, "model.point_vertex", json!({"point": p}));
        points[i] = FeatureId(r["feature"]["id"].as_u64().unwrap() as u32);
    }
    let file = obj_cube(DVec3::new(-50.0, -20.0, 0.0));
    run(
        &mut app,
        "io.import",
        json!({"path": file.display().to_string()}),
    );
    let mesh = *app
        .session
        .document
        .bodies()
        .iter()
        .find(|(_, b)| b.is_mesh())
        .unwrap()
        .0;
    app.session.selection.clear();
    app.camera
        .set_standard_view(crate::camera::StandardView::Iso);
    app.fit_view();
    h.settle(&mut app, 3);
    Design {
        h,
        app,
        bx,
        block,
        cyl,
        wall,
        patch,
        mesh,
        profile: FeatureId(profile as u32),
        path: FeatureId(path as u32),
        plane: FeatureId(plane as u32),
        points,
    }
}

impl Design {
    fn face(&self, b: BodyId, p: DVec3) -> FaceRef {
        face_ref(&self.app, b, p)
    }
    fn top(&self) -> FaceRef {
        self.face(self.bx, DVec3::new(10.0, 10.0, 10.0))
    }
    fn edge(&self, b: BodyId, p: DVec3) -> EdgeRef {
        crate::selection_tests::edge_ref(&self.app, b, p)
    }
    /// The box's top front edge.
    fn top_edge(&self) -> EdgeRef {
        self.edge(self.bx, DVec3::new(10.0, 0.0, 10.0))
    }
}

/// How an entry point starts the tool `name`: the ribbon's action for the
/// tools the ribbon runs as application actions, the command (as the
/// palette, a key or the right-click menu runs it) for the others.
fn start_tool(app: &mut CadApp, name: &str) {
    let action = match name {
        "deform.bend" => Some(AppAction::Deform("bend")),
        "deform.twist" => Some(AppAction::Deform("twist")),
        "deform.taper" => Some(AppAction::Deform("taper")),
        "deform.shear" => Some(AppAction::Deform("shear")),
        "model.lattice" => Some(AppAction::Lattice),
        "edit.delete" => Some(AppAction::Delete),
        "model.plane_offset" => Some(AppAction::OffsetPlane),
        "insert.decal" => Some(AppAction::InsertDecal),
        "insert.canvas" => Some(AppAction::InsertCanvas),
        _ => None,
    };
    match action {
        Some(a) => run_action(app, Action::App(a)),
        None => crate::dialogs::run_named(app, name),
    }
}

/// A selection that fills the first field of `p` (what a user selects
/// before starting the tool), from the design.
fn first_selection(s: &Design, input: &Input) -> Option<cad_api::Selection> {
    use crate::construct_ui::Want;
    let mut sel = cad_api::Selection::default();
    match input.takes {
        Takes::Bodies(BodyKind::Sheet) => sel.bodies = vec![s.patch],
        Takes::Bodies(BodyKind::Mesh) => sel.bodies = vec![s.mesh],
        Takes::Bodies(_) | Takes::Objects | Takes::PlaneOrBody => sel.bodies = vec![s.block],
        Takes::Faces | Takes::FacePoint | Takes::FaceOrEdge | Takes::FaceEdgeOrPlane => {
            sel.faces = vec![s.top()]
        }
        Takes::BlendEdges => sel.edges = vec![s.top_edge()],
        Takes::Edges => sel.edges = vec![s.edge(s.wall, DVec3::new(15.0, -20.0, 8.0))],
        Takes::Plane | Takes::PlaneOrLine => sel.features = vec![s.plane],
        Takes::Sketch => sel.features = vec![s.profile],
        Takes::Profiles | Takes::SketchProfile => return None,
        Takes::Construct(w) => match w {
            Want::Plane | Want::PlaneAt => sel.faces = vec![s.top()],
            Want::Line | Want::Path => sel.edges = vec![s.top_edge()],
            Want::Point => sel.features = vec![s.points[0]],
            Want::Face | Want::Round => {
                sel.faces = vec![s.face(s.cyl, DVec3::new(-20.0, 10.0, 6.0))]
            }
            Want::Origin => sel.faces = vec![s.top()],
        },
    }
    Some(sel)
}

/// A selection that fills every required field of tool `name`, where the
/// design has one its command can use; `None` for the tools tried to the
/// end elsewhere (the test named in `elsewhere`).
fn full_selection(s: &Design, name: &str) -> Option<cad_api::Selection> {
    let mut sel = cad_api::Selection::default();
    let top = s.top();
    match name {
        "component.create"
        | "model.base_feature"
        | "model.pattern_linear"
        | "model.pattern_circular"
        | "model.pattern_variable"
        | "model.scale"
        | "deform.bend"
        | "deform.twist"
        | "deform.taper"
        | "deform.shear"
        | "model.lattice"
        | "model.move"
        | "body.delete"
        | "edit.delete"
        | "sensor.add" => sel.bodies = vec![s.block],
        "surface.unstitch" => sel.bodies = vec![s.wall],
        "surface.thicken" | "surface.reverse_normal" => sel.bodies = vec![s.patch],
        "inspect.interference" | "inspect.compare" | "model.combine" | "model.boundary_fill" => {
            sel.bodies = vec![s.bx, s.block]
        }
        "model.mirror" | "model.split_body" => {
            sel.bodies = vec![s.bx];
            sel.features = vec![s.plane];
        }
        "model.split_face" => {
            sel.faces = vec![top];
            sel.features = vec![s.plane];
        }
        "surface.trim" => {
            sel.bodies = vec![s.patch];
            sel.features = vec![s.plane];
        }
        "model.fillet" | "model.chamfer" | "surface.ruled" => sel.edges = vec![s.top_edge()],
        "surface.extend" => sel.edges = vec![s.edge(s.wall, DVec3::new(15.0, -20.0, 8.0))],
        "model.shell" | "model.offset_face" | "model.press_pull" | "surface.offset"
        | "model.plane_offset" | "model.hole" => sel.faces = vec![top],
        "model.draft" => sel.faces = vec![s.face(s.bx, DVec3::new(10.0, 0.0, 5.0))],
        "model.thread" => sel.faces = vec![s.face(s.cyl, DVec3::new(-20.0, 10.0, 6.0))],
        "model.align" => {
            // The block's bottom onto the box's top.
            sel.faces = vec![s.face(s.block, DVec3::new(30.0, 10.0, 0.0)), top];
        }
        "model.pipe" | "surface.pipe" => sel.features = vec![s.path],
        "model.pattern_path" => {
            sel.bodies = vec![s.block];
            sel.features = vec![s.path];
        }
        "surface.extrude" | "surface.patch" => sel.features = vec![s.profile],
        "mesh.face_groups" | "mesh.reduce" | "mesh.remesh" | "mesh.smooth" | "mesh.convert" => {
            sel.bodies = vec![s.mesh]
        }
        _ => return None,
    }
    Some(sel)
}

/// Where the tools without a full selection here are tried to the end.
fn elsewhere(name: &str) -> &'static str {
    match name {
        n if n.starts_with("model.plane_")
            || n.starts_with("model.axis_")
            || n.starts_with("model.point_")
            || n == "model.ucs" =>
        {
            "construct_ui_tests::every_construct_entry_makes_its_feature_from_a_selection_and_cancel_removes_it"
        }
        "assemble.joint"
        | "assemble.as_built_joint"
        | "assemble.joint_origin"
        | "assemble.rigid_group" => "assemble_ui::tests",
        "insert.decal" | "insert.canvas" => "image_ui::tests",
        "model.replace_face" | "model.silhouette_split" => {
            "modify_audit_tests::modify_entries_open_their_dialog_ok_keeps_one_undo_step_and_cancel_leaves_nothing"
        }
        "model.revolve" => "tool_dialog::tests::dlg_revolve_takes_a_profile",
        "model.sweep" | "surface.sweep" | "model.loft" | "surface.loft" | "model.rib"
        | "model.web" | "model.emboss" | "surface.revolve" | "surface.untrim" | "surface.fill"
        | "surface.stitch" => "surface_audit_tests / solid create audits",
        "generate.lattice" | "generate.texture" => "cad-api generate tests (slow kernel work)",
        _ => "",
    }
}

/// Does the open dialog hold nothing in any field?
fn all_empty(app: &CadApp) -> bool {
    match &app.dialog {
        Some(Dialog::Pending(p)) => p.inputs.iter().all(|f| f.held.is_empty()),
        Some(Dialog::FeatureEdit { tool: Some(t), .. }) => {
            t.pending.inputs.iter().all(|f| f.held.is_empty())
        }
        _ => false,
    }
}

/// What the first field of the open tool dialog holds.
fn first_held(app: &CadApp) -> Vec<Item> {
    match &app.dialog {
        Some(Dialog::Pending(p)) => p.inputs[0].held.clone(),
        Some(Dialog::FeatureEdit { tool: Some(t), .. }) => t.pending.inputs[0].held.clone(),
        Some(Dialog::FeatureEdit { .. }) => vec![Item::Arg(json!("native"), String::new(), None)],
        _ => Vec::new(),
    }
}

/// DLG-01 to DLG-09, DLG-12, DLG-13 over every tool of the table, the real
/// application started from its entry point: with nothing selected the
/// dialog opens, its fields empty, the status bar asking for the first, OK
/// off; a body field takes a click on a face as its body; a selection
/// matching the first field fills it; × and Clear All empty the fields;
/// Cancel and Esc leave nothing; OK makes the tool's feature as one undo
/// step.
#[test]
fn dlg_every_tool_dialog_follows_the_contract() {
    let mut problems: Vec<String> = Vec::new();
    let mut finished = 0;
    for name in table::names() {
        // The analyses open their tool dialog only when the selection does
        // not give their input (`dlg_an_analysis_without_its_input_asks_for_it`).
        if matches!(name, "inspect.curvature_comb" | "inspect.deviation") {
            continue;
        }
        let mut s = design();
        let before = timeline(&s.app);
        let depth = s.app.session.document.undo_depth();
        let back = |s: &Design, what: &str, problems: &mut Vec<String>| {
            if timeline(&s.app) != before || s.app.session.document.undo_depth() != depth {
                problems.push(format!("{name}: {what} left something in the timeline"));
            }
        };
        // ---- nothing selected ----
        start_tool(&mut s.app, name);
        let Some(Dialog::Pending(p)) = s.app.dialog.clone() else {
            problems.push(format!(
                "{name}: with nothing selected no waiting dialog ({:?}; {})",
                s.app.dialog.as_ref().map(std::mem::discriminant),
                s.app.status
            ));
            continue;
        };
        let auto = |f: &Field| matches!(f.input.takes, Takes::Bodies(BodyKind::Mesh));
        if p.inputs.iter().any(|f| !f.held.is_empty() && !auto(f)) {
            problems.push(format!("{name}: fields filled with nothing selected"));
        }
        let required = p.inputs.iter().any(|f| f.input.required && !auto(f));
        if required && ready(s.app.dialog.as_ref().unwrap()) {
            problems.push(format!("{name}: OK is on with its fields empty"));
        }
        let first = p.inputs[0].input;
        if !s.app.status.starts_with(p.title) || !s.app.status.contains("select") {
            problems.push(format!("{name}: the status bar says '{}'", s.app.status));
        }
        let t = texts(&mut s.h, &mut s.app);
        for want in [p.title, first.label, "OK", "Cancel", "Clear All"] {
            if !t.iter().any(|x| x == want) {
                problems.push(format!("{name}: '{want}' is not in its dialog"));
            }
        }
        // A face clicked for a body field: its body (a mesh body, which has
        // no faces, by a click on its top).
        if let Takes::Bodies(kind) = first.takes {
            let (body, at) = match kind {
                BodyKind::Sheet => (s.patch, DVec3::new(15.0, -42.0, 0.0)),
                BodyKind::Mesh => (s.mesh, DVec3::new(-45.0, -15.0, 10.0)),
                _ => (s.bx, DVec3::new(10.0, 10.0, 10.0)),
            };
            click_3d(&mut s.h, &mut s.app, at, Modifiers::NONE);
            let held = first_held(&s.app);
            if held.first() != Some(&Item::Body(body)) {
                problems.push(format!(
                    "{name}: a click on a face of {} gave {held:?} ({})",
                    s.app.session.body_name(body),
                    s.app.status
                ));
            }
            if !s.app.session.selection.is_empty() {
                problems.push(format!(
                    "{name}: the selection changed to {:?}",
                    s.app.session.selection.summary()
                ));
            }
        }
        // Cancel.
        if let Some(d) = s.app.dialog.take() {
            d.cancel(&mut s.app);
        }
        back(&s, "Cancel", &mut problems);
        // ---- a selection for the first field ----
        if let Some(sel) = first_selection(&s, &first) {
            s.app.session.selection = sel;
            start_tool(&mut s.app, name);
            if first_held(&s.app).is_empty() {
                problems.push(format!(
                    "{name}: the selection did not go into {} ({})",
                    first.label, s.app.status
                ));
            }
            // × of the first field, then Clear All: empty.
            let mut d = s.app.dialog.take().unwrap();
            match &mut d {
                Dialog::Pending(p) => clear_pending(p, 0),
                Dialog::FeatureEdit {
                    selectors, tool, ..
                } => {
                    let r = rows(selectors, tool.as_deref(), false);
                    clear_feature_row(&mut s.app, &mut d, r[0]);
                }
                _ => {}
            }
            s.app.dialog = Some(d);
            if !first_held(&s.app).is_empty()
                && !matches!(s.app.dialog, Some(Dialog::FeatureEdit { tool: None, .. }))
            {
                problems.push(format!("{name}: × left {:?}", first_held(&s.app)));
            }
            let mut d = s.app.dialog.take().unwrap();
            match &mut d {
                Dialog::Pending(p) => clear_all_pending(p),
                _ => clear_all_feature(&mut s.app, &mut d),
            }
            s.app.dialog = Some(d);
            if matches!(s.app.dialog, Some(Dialog::Pending(_))) && !all_empty(&s.app) {
                problems.push(format!("{name}: Clear All left something"));
            }
            s.app.escape();
            if s.app.dialog.is_some() {
                problems.push(format!("{name}: Esc did not close the dialog"));
            }
            back(&s, "Esc", &mut problems);
        }
        // ---- every required field filled: the preview, then OK ----
        let Some(sel) = full_selection(&s, name) else {
            if elsewhere(name).is_empty() {
                problems.push(format!("{name}: no full selection and no other test"));
            }
            continue;
        };
        s.app.session.selection = sel.clone();
        start_tool(&mut s.app, name);
        let run = match &s.app.dialog {
            Some(Dialog::FeatureEdit {
                id, created: true, ..
            }) => {
                if s.app.session.document.status(*id) == cad_doc::FeatureStatus::Error {
                    problems.push(format!("{name}: the preview fails ({})", s.app.status));
                }
                true
            }
            Some(Dialog::Pending(p)) if p.run == Run::OnOk && complete(p) => true,
            other => {
                problems.push(format!(
                    "{name}: filled, no preview and OK off ({:?}; {})",
                    other.as_ref().map(std::mem::discriminant),
                    s.app.status
                ));
                false
            }
        };
        if !run {
            continue;
        }
        let d = s.app.dialog.take().unwrap();
        d.ok(&mut s.app);
        s.h.settle(&mut s.app, 1);
        if s.app.dialog.is_some() {
            problems.push(format!("{name}: OK left a dialog open ({})", s.app.status));
        }
        // Interference and Compare report; the others make one undo step
        // (a component or a sensor is not a timeline feature).
        let steps = s.app.session.document.undo_depth() - depth;
        let reports = matches!(name, "inspect.interference" | "inspect.compare");
        if !reports && steps != 1 {
            problems.push(format!(
                "{name}: OK made {steps} undo steps ({})",
                s.app.status
            ));
        }
        if steps >= 1 {
            s.app.run("document.undo", json!({})).unwrap();
            if timeline(&s.app) != before || s.app.session.document.undo_depth() != depth {
                problems.push(format!("{name}: one undo does not take it back"));
            }
        }
        // Esc with the same selection: nothing left.
        s.app.session.selection = sel;
        start_tool(&mut s.app, name);
        s.app.escape();
        back(&s, "Esc after the preview", &mut problems);
        finished += 1;
    }
    eprintln!("{finished} tools tried to OK");
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn dlg_revolve_takes_a_profile() {
    let mut s = design();
    let before = timeline(&s.app);
    // No sketch selected or edited: Revolve's dialog waits for a profile.
    crate::dialogs::run_named(&mut s.app, "model.revolve");
    assert!(s.app.status.contains("profile"), "{}", s.app.status);
    // A profile of the sketch (the rectangle): the preview, about the
    // sketch's Y axis.
    give(
        &mut s.app,
        vec![Item::Profile(s.profile, cad_math::Vec2::new(-37.5, 35.0))],
    )
    .unwrap();
    let Some(Dialog::FeatureEdit { id, .. }) = &s.app.dialog else {
        panic!("no Revolve preview: {}", s.app.status);
    };
    assert!(matches!(
        s.app.session.document.feature(*id).unwrap().kind,
        FeatureKind::Revolve(_)
    ));
    s.app.escape();
    assert_eq!(timeline(&s.app), before);
}

/// The selection colour shows what the fields hold, the selection made
/// before the tool stands aside: a waiting dialog's body field draws its
/// bodies as the canvas selection, the box selected before does not show.
#[test]
fn dlg_the_viewport_shows_what_the_fields_hold() {
    let mut s = design();
    s.app.session.selection.faces = vec![s.top()];
    // Mirror: the box (from its face) in Objects, the plane still to pick.
    crate::dialogs::run_named(&mut s.app, "model.mirror");
    let p = pending(&s.app);
    assert_eq!(p.inputs[0].held, vec![Item::Body(s.bx)]);
    assert_eq!(p.active, Some(1));
    let sel = canvas_selection(&s.app).unwrap();
    assert_eq!(sel.bodies, vec![s.bx]);
    assert!(
        sel.faces.is_empty(),
        "the face selected before stands aside"
    );
    // The frame tints the whole box selected.
    let frame = s.app.build_frame();
    let key = s.app.scene.bodies[&s.bx].key;
    assert!(
        frame
            .highlights
            .iter()
            .any(|h| h.key == key && h.range.is_none()),
        "the box is tinted whole"
    );
    // The plane given: the preview; the box is still drawn held (on the
    // bodies as they were before the mirror).
    give(&mut s.app, vec![Item::Plane(PlaneRef::Plane(s.plane))]).unwrap();
    let (_, held) = held_before(&s.app).expect("drawn on the bodies before");
    assert_eq!(held.bodies, vec![s.bx]);
    let _ = (s.block, s.wall);
}

/// The leftover note: what the selection gave no field.
#[test]
fn dlg_what_fits_no_field_is_left_out_with_a_note() {
    let mut s = design();
    // Split Body takes a body and a splitting tool: two edges of the
    // cylinder (not straight) fit neither.
    let rim = s.edge(s.cyl, DVec3::new(-20.0, 10.0, 12.0));
    let foot = s.edge(s.cyl, DVec3::new(-20.0, 10.0, 0.0));
    s.app.session.selection.bodies = vec![s.bx];
    s.app.session.selection.edges = vec![rim, foot];
    crate::dialogs::run_named(&mut s.app, "model.split_body");
    let p = pending(&s.app);
    assert_eq!(p.inputs[0].held, vec![Item::Body(s.bx)]);
    assert!(
        p.note
            .as_deref()
            .is_some_and(|n| n.contains("left out 2 edges")),
        "{:?}",
        p.note
    );
    assert!(
        s.app.status.contains("left out 2 edges"),
        "{}",
        s.app.status
    );
    // A Fillet given an open edge says why.
    s.app.escape();
    s.app.session.selection.clear();
    s.app.session.selection.edges = vec![s.edge(s.wall, DVec3::new(15.0, -20.0, 8.0))];
    crate::dialogs::run_named(&mut s.app, "model.fillet");
    assert!(
        s.app
            .status
            .starts_with("Fillet: pick edges between two faces"),
        "{}",
        s.app.status
    );
}

#[test]
fn dlg_material_window_takes_bodies_by_clicks_on_their_faces() {
    let mut s = wall();
    // Physical Material with nothing selected: its Bodies field waits; a
    // click on the box's top takes the box (nothing is selected).
    run_action(&mut s.app, d::MATERIAL.action);
    assert!(s.app.material_window.as_ref().unwrap().bodies.is_empty());
    click_3d(
        &mut s.h,
        &mut s.app,
        DVec3::new(15.0, 10.0, 10.0),
        Modifiers::NONE,
    );
    assert_eq!(s.app.material_window.as_ref().unwrap().bodies, vec![s.bx]);
    assert!(s.app.session.selection.is_empty());
    // The × empties it.
    click_mark(&mut s.h, &mut s.app, ("selector_clear", "bodies"));
    assert!(s.app.material_window.as_ref().unwrap().bodies.is_empty());
    let _ = screen;
}

/// An analysis whose input the selection does not give (the Curvature
/// Comb's edges): its tool dialog asks for it; OK makes the analysis and
/// opens its dialog, Cancel of that removes it.
#[test]
fn dlg_an_analysis_without_its_input_asks_for_it() {
    let mut s = design();
    run_action(&mut s.app, d::CURVATURE_COMB.action);
    let p = pending(&s.app);
    assert_eq!(p.inputs[0].input.key, "edges");
    assert!(
        s.app.status.contains("select the edges to comb"),
        "{}",
        s.app.status
    );
    assert!(!ready(s.app.dialog.as_ref().unwrap()));
    let rim = s.edge(s.cyl, DVec3::new(-20.0, 10.0, 12.0));
    give(&mut s.app, vec![Item::Edge(rim.body, rim.name)]).unwrap();
    assert!(ready(s.app.dialog.as_ref().unwrap()));
    let d = s.app.dialog.take().unwrap();
    d.ok(&mut s.app);
    assert!(s.app.analysis_dialog.is_some(), "{}", s.app.status);
    assert_eq!(s.app.session.document.analyses().len(), 1);
    let a = s.app.analysis_dialog.take().unwrap();
    crate::analysis_ui::cancel(&mut s.app, &a);
    assert!(s.app.session.document.analyses().is_empty());
}

/// DLG-09: a body's row in the browser, clicked while a body field takes
/// the picks, goes into the field (the row shows it held), not into the
/// selection.
#[test]
fn dlg_a_body_row_in_the_browser_fills_a_body_field() {
    let mut s = wall();
    run_action(&mut s.app, d::REMOVE.action);
    s.h.settle(&mut s.app, 3);
    let key = format!("body:{}", cad_api::body_id_to_string(s.wall));
    let row = crate::ui::marked(&s.h.ctx, ("row", key.clone()))
        .unwrap_or_else(|| panic!("no browser row {key}"));
    hand_click(
        &mut s.h,
        &mut s.app,
        row.center(),
        egui::Vec2::ZERO,
        1,
        Modifiers::NONE,
    );
    assert_eq!(pending(&s.app).inputs[0].held, vec![Item::Body(s.wall)]);
    assert!(s.app.session.selection.is_empty(), "nothing was selected");
    assert_eq!(body_field(&s.app), Some(vec![s.wall]));
    // Again: the field gives it up.
    hand_click(
        &mut s.h,
        &mut s.app,
        row.center(),
        egui::Vec2::ZERO,
        1,
        Modifiers::NONE,
    );
    assert!(pending(&s.app).inputs[0].held.is_empty());
}

/// DLG-14: the SELECT tools work in a tool dialog: a window dragged
/// around the bodies fills the active field (the selection stays as it
/// was), Invert Selection gives a body field the bodies it does not hold.
#[test]
fn dlg_a_window_drag_fills_the_field_and_invert_selection_inverts_it() {
    let mut s = wall();
    run_action(&mut s.app, d::REMOVE.action);
    // A window from left to right around both bodies' screen boxes.
    s.h.settle(&mut s.app, 2);
    let mut lo = egui::pos2(f32::MAX, f32::MAX);
    let mut hi = egui::pos2(f32::MIN, f32::MIN);
    for b in [s.bx, s.wall] {
        let bb = s.app.session.document.body(b).unwrap().bbox();
        for i in 0..8 {
            let p = DVec3::new(
                if i & 1 == 0 { bb.min.x } else { bb.max.x },
                if i & 2 == 0 { bb.min.y } else { bb.max.y },
                if i & 4 == 0 { bb.min.z } else { bb.max.z },
            );
            let q = screen(&s.app, p);
            lo = lo.min(q);
            hi = hi.max(q);
        }
    }
    let margin = egui::vec2(12.0, 12.0);
    crate::selection_tests::hand_drag(
        &mut s.h,
        &mut s.app,
        lo - margin,
        hi + margin,
        8,
        Modifiers::NONE,
    );
    let p = pending(&s.app);
    let mut held = p.inputs[0].held.clone();
    held.sort_by_key(|i| format!("{i:?}"));
    let mut want = vec![Item::Body(s.bx), Item::Body(s.wall)];
    want.sort_by_key(|i| format!("{i:?}"));
    assert_eq!(held, want, "{}", s.app.status);
    assert!(s.app.session.selection.is_empty(), "the selection stays");
    // Invert: the field held both, it holds none; again, both.
    run_action(&mut s.app, d::INVERT_SELECTION.action);
    assert!(pending(&s.app).inputs[0].held.is_empty());
    run_action(&mut s.app, d::INVERT_SELECTION.action);
    assert_eq!(pending(&s.app).inputs[0].held.len(), 2);
    // Select All (Ctrl+A): every visible body, into the field.
    if let Some(Dialog::Pending(p)) = &mut s.app.dialog {
        clear_pending(p, 0);
    }
    let ctx = s.h.ctx.clone();
    s.app.run_binding(&ctx, "select.all");
    assert_eq!(pending(&s.app).inputs[0].held.len(), 2);
    assert!(s.app.session.selection.is_empty());
    // Del deletes nothing behind the dialog.
    let ev = |pressed| egui::Event::Key {
        key: egui::Key::Delete,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    s.h.app_frame_with(&mut s.app, vec![ev(true)]);
    s.h.app_frame_with(&mut s.app, vec![ev(false)]);
    assert!(matches!(s.app.dialog, Some(Dialog::Pending(_))));
    assert_eq!(s.app.session.document.bodies().len(), 2);
    s.app.escape();
    assert!(s.app.dialog.is_none());
}

/// Types `text` into the dialog's field `key`: click it, select all, type,
/// Enter applies it.
fn type_into(h: &mut Headless, app: &mut CadApp, key: &'static str, text: &str) {
    click_mark(h, app, ("field", key));
    let press = |k: egui::Key, modifiers: Modifiers| {
        let ev = |pressed| egui::Event::Key {
            key: k,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        vec![ev(true), ev(false)]
    };
    h.app_frame_with(app, press(egui::Key::A, Modifiers::COMMAND));
    h.app_frame_with(app, vec![egui::Event::Text(text.into())]);
    h.app_frame_with(app, press(egui::Key::Enter, Modifiers::NONE));
    h.settle(app, 2);
}

/// Janelle: an operation that makes a body has an option for its name,
/// defaults as they were; Split Body's two bodies default to the body's
/// name and that name with -split1.
#[test]
fn split_body_names_both_bodies_from_its_dialog() {
    let (mut h, mut app) = new_app(1.0);
    let b = created(
        &app.run(
            "model.box",
            json!({"corner": [-10, 0, 0], "size": [20, 10, 10]}),
        )
        .unwrap(),
    );
    // Waiting for its fields, the names show their defaults as hints.
    app.session.selection.clear();
    crate::dialogs::run_named(&mut app, "model.split_body");
    let p = pending(&app);
    let keys: Vec<&str> = p.fields.iter().map(|f| f.0).collect();
    assert!(
        keys.contains(&"body_name") && keys.contains(&"split_name"),
        "{keys:?}"
    );
    assert_eq!(name_hint(&app, p, "split_name").as_deref(), Some(""));
    give(&mut app, vec![Item::Body(b)]).unwrap();
    let p = pending(&app);
    assert_eq!(name_hint(&app, p, "body_name").as_deref(), Some("Body1"));
    assert_eq!(
        name_hint(&app, p, "split_name").as_deref(),
        Some("Body1-split1")
    );
    let shown = texts(&mut h, &mut app);
    assert!(shown.iter().any(|s| s == "Body1-split1"), "{shown:?}");
    // The plane: the split is made, its dialog shows the bodies' names.
    give(&mut app, vec![Item::Plane(cad_doc::PlaneRef::YZ)]).unwrap();
    let Some(Dialog::FeatureEdit { id, fields, .. }) = app.dialog.clone() else {
        panic!("no Split Body dialog: {}", app.status);
    };
    let value = |key: &str| {
        fields
            .iter()
            .find(|f| f.key == key)
            .map(|f| f.value.clone())
    };
    assert_eq!(value("body_name").as_deref(), Some("Body1"));
    assert_eq!(value("split_name").as_deref(), Some("Body1-split1"));
    // Typed names rename them.
    type_into(&mut h, &mut app, "split_name", "Cap");
    type_into(&mut h, &mut app, "body_name", "Base");
    let piece = cad_api::result_bodies(&app.session.document, id)[1];
    let doc = &app.session.document;
    assert_eq!(
        (doc.body_name(b), doc.body_name(piece)),
        ("Base".into(), "Cap".into())
    );
}

#[test]
fn a_tool_that_makes_a_body_offers_its_name() {
    let (_h, mut app) = new_app(1.0);
    crate::dialogs::run_named(&mut app, "model.boundary_fill");
    let p = pending(&app);
    assert!(
        p.fields.iter().any(|f| f.0 == "body_name"),
        "{:?}",
        p.fields
    );
    assert_eq!(name_hint(&app, p, "body_name").as_deref(), Some("Body1"));
    // Fillet makes none.
    app.dialog = None;
    crate::dialogs::run_named(&mut app, "model.fillet");
    assert!(!pending(&app).fields.iter().any(|f| f.0 == "body_name"));
}

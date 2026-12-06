//! CONSTRUCT in the app: every menu entry runs, inputs come from the
//! selection or from clicks in the viewport, and construction axes and
//! points are drawn and picked.

use crate::app::CadApp;
use crate::camera::StandardView;
use crate::dialogs::Dialog;
use crate::headless::{Headless, new_app, pointer_button, pointer_move};
use crate::ui::{MenuEntry, availability, run_action};
use crate::ui_design as d;
use cad_api::FaceRef;
use cad_doc::{BodyId, FeatureKind};
use cad_math::DVec3;
use serde_json::json;

fn with_box() -> (Headless, CadApp, BodyId) {
    let (mut h, mut app) = new_app(1.0);
    let r = app
        .run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": [20, 20, 10]}),
        )
        .unwrap();
    let id = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
    app.session.selection.clear();
    app.camera.set_standard_view(StandardView::Iso);
    app.fit_view();
    h.settle(&mut app, 2);
    (h, app, id)
}

fn face_ref(app: &CadApp, body: BodyId, p: DVec3) -> FaceRef {
    let b = app.session.document.body(body).unwrap();
    let (_, f) = b
        .faces
        .iter()
        .find(|(_, f)| f.surface.distance(p) < 1e-9)
        .unwrap();
    FaceRef { body, name: f.name }
}

#[test]
fn every_construct_entry_is_available() {
    for e in d::CONSTRUCT_MENU {
        if let MenuEntry::Item(t) = e {
            let (ok, _) = availability(t.action);
            assert!(ok, "{}", t.name);
        }
    }
}

#[test]
fn a_selection_that_fills_the_inputs_runs_at_once() {
    let (mut h, mut app, b) = with_box();
    app.session.selection.faces = vec![
        face_ref(&app, b, DVec3::new(0.0, 10.0, 5.0)),
        face_ref(&app, b, DVec3::new(20.0, 10.0, 5.0)),
    ];
    run_action(&mut app, d::MIDPLANE.action);
    h.settle(&mut app, 1);
    let f = app.session.document.features().last().unwrap();
    assert!(matches!(f.kind, FeatureKind::Plane(_)), "{}", f.name);
    let plane = app.session.document.plane_of(f.id).unwrap();
    assert!((plane.origin.x - 10.0).abs() < 1e-9);
    assert!(matches!(app.dialog, Some(Dialog::FeatureEdit { .. })));
}

/// Clicks the screen point of `p` (which must be on a visible face).
fn click(h: &mut Headless, app: &mut CadApp, p: DVec3) {
    let (px, _) = app.camera.project(p).unwrap();
    let (x, y) = (px.x as f32, px.y as f32);
    // The camera's pixels are relative to the viewport rectangle.
    let r = app.viewport_rect;
    let (x, y) = (x + r.min.x, y + r.min.y);
    h.app_frame_with(app, vec![pointer_move(x, y)]);
    h.app_frame_with(app, vec![pointer_button(x, y, true)]);
    h.app_frame_with(app, vec![pointer_button(x, y, false)]);
    h.settle(app, 1);
}

#[test]
fn clicks_fill_the_dialog_then_the_axis_is_drawn_and_picked() {
    let (mut h, mut app, _) = with_box();
    run_action(&mut app, d::AXIS_TWO_PLANES.action);
    h.settle(&mut app, 1);
    assert!(
        matches!(app.dialog, Some(Dialog::Pending(_))),
        "{}",
        app.status
    );
    assert!(
        app.status.contains("Axis Through Two Planes"),
        "{}",
        app.status
    );
    // The top face, then the face towards the iso camera along -Y.
    click(&mut h, &mut app, DVec3::new(10.0, 10.0, 10.0));
    if let Some(Dialog::Pending(p)) = &app.dialog {
        let filled = p.inputs.iter().filter(|f| f.filled()).count();
        assert_eq!(filled, 1, "{:?}", p.error);
    }
    click(&mut h, &mut app, DVec3::new(10.0, 0.0, 5.0));
    let f = app.session.document.features().last().unwrap().clone();
    assert!(
        matches!(f.kind, FeatureKind::Axis(_)),
        "{} / {}",
        f.name,
        app.status
    );
    let [a, b] = app.session.document.axis_of(f.id).unwrap();
    assert!((b - a).normalize().cross(DVec3::X).length() < 1e-9);
    assert!(a.y.abs() < 1e-9 && (a.z - 10.0).abs() < 1e-9);
    // Close the feature dialog, then the axis is drawn (dashed) and a click
    // on it selects it.
    app.dialog = None;
    let before = {
        let probe = app.build_frame();
        probe.lines.len()
    };
    app.session.document.set_feature_hidden(f.id, true).unwrap();
    let hidden = app.build_frame().lines.len();
    assert!(before > hidden, "{before} vs {hidden}");
    app.session
        .document
        .set_feature_hidden(f.id, false)
        .unwrap();
    let mid = (a + b) * 0.5;
    let (px, _) = app.camera.project(mid).unwrap();
    assert_eq!(crate::construct_ui::feature_under(&app, px), Some(f.id));
}

// ----- audit: every CONSTRUCT entry from the ribbon -----

/// The construction scene: a 20 x 20 x 10 box at the origin, a cylinder
/// (r 4, h 12) at (50, 10), and three construction points.
struct Scene {
    h: Headless,
    app: CadApp,
    b: BodyId,
    c: BodyId,
    /// Two points on X and one off it.
    pts: [cad_doc::FeatureId; 3],
}

fn scene() -> Scene {
    let (mut h, mut app, b) = with_box();
    let r = app
        .run(
            "model.cylinder",
            json!({"base": [50.0, 10.0, 0.0], "radius": 4, "height": 12}),
        )
        .unwrap();
    let c = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
    let mut pts = Vec::new();
    for p in [[0.0, 0.0, 30.0], [10.0, 0.0, 30.0], [0.0, 10.0, 30.0]] {
        let r = app
            .run("model.point_vertex", json!({ "point": p }))
            .unwrap();
        pts.push(cad_doc::FeatureId(
            r["feature"]["id"].as_u64().unwrap() as u32
        ));
    }
    app.session.selection.clear();
    app.dialog = None;
    h.settle(&mut app, 2);
    Scene {
        h,
        app,
        b,
        c,
        pts: [pts[0], pts[1], pts[2]],
    }
}

fn edge_ref(app: &CadApp, body: BodyId, p: DVec3) -> cad_api::EdgeRef {
    let b = app.session.document.body(body).unwrap();
    let (_, e) = b
        .edges
        .iter()
        .min_by(|(_, x), (_, y)| {
            let d = |e: &cad_brep::Edge| e.curve.eval(e.interval.mid()).distance(p);
            d(x).total_cmp(&d(y))
        })
        .unwrap();
    cad_api::EdgeRef { body, name: e.name }
}

/// The circular rim edge of the cylinder.
fn rim_ref(app: &CadApp, body: BodyId) -> cad_api::EdgeRef {
    let b = app.session.document.body(body).unwrap();
    let (_, e) = b
        .edges
        .iter()
        .find(|(_, e)| matches!(e.curve, cad_geom::Curve3::Circle(_)))
        .unwrap();
    cad_api::EdgeRef { body, name: e.name }
}

fn cyl_face(app: &CadApp, body: BodyId) -> FaceRef {
    let b = app.session.document.body(body).unwrap();
    let (_, f) = b
        .faces
        .iter()
        .find(|(_, f)| matches!(f.surface, cad_geom::Surface::Cylinder(_)))
        .unwrap();
    FaceRef { body, name: f.name }
}

/// Presses the dialog button painted `label`.
fn press(h: &mut Headless, app: &mut CadApp, label: &str) {
    let r = h
        .app_texts_with(app, Vec::new())
        .into_iter()
        .find(|t| t.text == label)
        .unwrap_or_else(|| panic!("no button {label:?}: {}", app.status))
        .rect;
    let (x, y) = (r.center().x, r.center().y);
    h.app_frame_with(app, vec![pointer_move(x, y)]);
    h.app_frame_with(app, vec![pointer_button(x, y, true)]);
    h.app_frame_with(app, vec![pointer_button(x, y, false)]);
    h.settle(app, 2);
}

/// What each entry makes from a selection that gives all its inputs.
fn selection_for(s: &mut Scene, command: &str) {
    let (b, c) = (s.b, s.c);
    let mut chosen = cad_api::Selection::default();
    let sel = &mut chosen;
    let app = &s.app;
    let f = |p: [f64; 3]| face_ref(app, b, DVec3::from_array(p));
    let e = |p: [f64; 3]| edge_ref(app, b, DVec3::from_array(p));
    match command {
        "model.plane_offset" => sel.faces = vec![f([10.0, 10.0, 10.0])],
        "model.plane_angled" => sel.edges = vec![e([10.0, 0.0, 10.0])],
        "model.plane_tangent" => sel.faces = vec![cyl_face(app, c)],
        "model.plane_midplane" => sel.faces = vec![f([0.0, 10.0, 5.0]), f([20.0, 10.0, 5.0])],
        "model.plane_perpendicular" => sel.faces = vec![f([10.0, 10.0, 10.0])],
        "model.plane_two_edges" => sel.edges = vec![e([10.0, 0.0, 0.0]), e([10.0, 20.0, 10.0])],
        "model.plane_three_points" => sel.features = s.pts.to_vec(),
        "model.plane_along_path" | "model.point_along_path" => {
            sel.edges = vec![e([10.0, 0.0, 0.0])]
        }
        "model.axis_cylinder" => sel.faces = vec![cyl_face(app, c)],
        "model.axis_perpendicular" => sel.faces = vec![f([10.0, 10.0, 10.0])],
        "model.axis_two_planes" => sel.faces = vec![f([10.0, 10.0, 10.0]), f([10.0, 0.0, 5.0])],
        "model.axis_two_points" => sel.features = vec![s.pts[0], s.pts[1]],
        "model.axis_edge" => sel.edges = vec![e([10.0, 0.0, 0.0])],
        "model.point_vertex" => sel.features = vec![s.pts[0]],
        "model.point_two_edges" => sel.edges = vec![e([10.0, 0.0, 0.0]), e([0.0, 10.0, 0.0])],
        "model.point_three_planes" => {
            sel.faces = vec![
                f([10.0, 10.0, 10.0]),
                f([10.0, 0.0, 5.0]),
                f([0.0, 10.0, 5.0]),
            ]
        }
        "model.point_center" => sel.edges = vec![rim_ref(app, c)],
        "model.point_edge_plane" => {
            sel.faces = vec![f([10.0, 10.0, 10.0])];
            sel.edges = vec![e([20.0, 20.0, 5.0])];
        }
        "model.ucs" => sel.features = vec![s.pts[0]],
        other => panic!("no selection for {other}"),
    }
    s.app.session.selection = chosen;
}

fn construct_entries() -> Vec<&'static crate::ui::ToolEntry> {
    let mut out = Vec::new();
    for e in d::CONSTRUCT_MENU {
        if let MenuEntry::Item(t) = e {
            out.push(*t);
        }
    }
    out
}

fn command_of(t: &crate::ui::ToolEntry) -> &'static str {
    match t.action {
        crate::ui::Action::Command(c) => c,
        // Offset Plane starts by picking the plane (or takes a selected face).
        crate::ui::Action::App(crate::ui_design::AppAction::OffsetPlane) => "model.plane_offset",
        _ => panic!("{} is not a command", t.name),
    }
}

#[test]
fn every_construct_entry_makes_its_feature_from_a_selection_and_cancel_removes_it() {
    let entries = construct_entries();
    assert_eq!(entries.len(), 20, "19 methods and the UCS");
    let mut problems = Vec::new();
    for t in entries {
        let command = command_of(t);
        let mut s = scene();
        selection_for(&mut s, command);
        let features = s.app.session.document.features().len();
        let depth = s.app.session.document.undo_depth();
        run_action(&mut s.app, t.action);
        s.h.settle(&mut s.app, 2);
        let Some(Dialog::FeatureEdit {
            id, created: true, ..
        }) = s.app.dialog.clone()
        else {
            problems.push(format!(
                "{}: no dialog for the new feature: {}",
                t.name, s.app.status
            ));
            continue;
        };
        let doc = &s.app.session.document;
        if doc.features().len() != features + 1 {
            problems.push(format!(
                "{}: {} features made",
                t.name,
                doc.features().len() as i64 - features as i64
            ));
        }
        let kind = &doc.feature(id).unwrap().kind;
        let ok = match command {
            c if c.starts_with("model.plane_") || c == "model.ucs" => {
                matches!(kind, FeatureKind::Plane(_))
            }
            c if c.starts_with("model.axis_") => matches!(kind, FeatureKind::Axis(_)),
            _ => matches!(kind, FeatureKind::Point(_)),
        };
        if !ok {
            problems.push(format!("{}: made {kind:?}", t.name));
        }
        if doc.status(id) != cad_doc::FeatureStatus::Ok {
            problems.push(format!("{}: status {:?}", t.name, doc.status(id)));
        }
        if doc.undo_depth() != depth + 1 {
            problems.push(format!(
                "{}: undo depth {} (was {depth})",
                t.name,
                doc.undo_depth()
            ));
        }
        // Cancel takes the feature away and leaves no undo step.
        press(&mut s.h, &mut s.app, "Cancel");
        let doc = &s.app.session.document;
        if s.app.dialog.is_some() || doc.features().len() != features || doc.undo_depth() != depth {
            problems.push(format!(
                "{}: Cancel left {} features, depth {}, dialog open {}",
                t.name,
                doc.features().len() as i64 - features as i64,
                doc.undo_depth(),
                s.app.dialog.is_some()
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn ok_keeps_the_feature_after_field_edits_and_one_undo_removes_it_all() {
    let mut s = scene();
    selection_for(&mut s, "model.plane_offset");
    let features = s.app.session.document.features().len();
    let depth = s.app.session.document.undo_depth();
    run_action(&mut s.app, d::OFFSET_PLANE.action);
    s.h.settle(&mut s.app, 2);
    let Some(Dialog::FeatureEdit { id, .. }) = s.app.dialog.clone() else {
        panic!("no dialog: {}", s.app.status);
    };
    // The dialog edits live, each edit a command...
    for dist in ["4", "7 mm", "12"] {
        s.app
            .run(
                "feature.edit",
                json!({"id": id.0, "changes": {"distance": dist}}),
            )
            .unwrap();
    }
    press(&mut s.h, &mut s.app, "OK");
    assert!(s.app.dialog.is_none());
    let doc = &s.app.session.document;
    assert_eq!(doc.features().len(), features + 1);
    let plane = doc.plane_of(id).unwrap();
    assert!((plane.origin.z - 22.0).abs() < 1e-9, "{plane:?}");
    // ... but the feature is one undo step.
    assert_eq!(doc.undo_depth(), depth + 1, "one step for the whole dialog");
    s.app.run("document.undo", json!({})).unwrap();
    assert_eq!(s.app.session.document.features().len(), features);
}

#[test]
fn a_plane_that_cannot_be_made_leaves_nothing_in_the_timeline() {
    // Three collinear construction points: the command fails.
    let mut s = scene();
    s.app.session.selection.features = vec![s.pts[0], s.pts[1]];
    let r = s
        .app
        .run("model.point_vertex", json!({"point": [20.0, 0.0, 30.0]}))
        .unwrap();
    let third = cad_doc::FeatureId(r["feature"]["id"].as_u64().unwrap() as u32);
    s.app.session.selection.clear();
    s.app.session.selection.features = vec![s.pts[0], s.pts[1], third];
    let features = s.app.session.document.features().len();
    let depth = s.app.session.document.undo_depth();
    run_action(&mut s.app, d::PLANE_THREE_POINTS.action);
    s.h.settle(&mut s.app, 2);
    let doc = &s.app.session.document;
    let failed: Vec<&str> = doc
        .features()
        .iter()
        .filter(|f| doc.status(f.id) == cad_doc::FeatureStatus::Error)
        .map(|f| f.name.as_str())
        .collect();
    assert!(
        failed.is_empty() && doc.features().len() == features,
        "a failed feature stays: {failed:?}, {} features (was {features}); status: {}",
        doc.features().len(),
        s.app.status
    );
    assert_eq!(doc.undo_depth(), depth, "nothing to undo");
    // The reason is shown: in the dialog that stays open, or the status.
    let said = match &s.app.dialog {
        Some(Dialog::Pending(p)) => p.error.clone().unwrap_or_default(),
        _ => s.app.status.clone(),
    };
    assert!(said.contains("in line"), "{said:?}");
}

#[test]
fn with_nothing_selected_the_dialog_asks_and_cancel_leaves_nothing() {
    let mut s = scene();
    let features = s.app.session.document.features().len();
    run_action(&mut s.app, d::PLANE_THREE_POINTS.action);
    s.h.settle(&mut s.app, 2);
    let Some(Dialog::Pending(p)) = &s.app.dialog else {
        panic!("no Construction Geometry dialog: {}", s.app.status);
    };
    assert_eq!(p.inputs.len(), 3);
    assert!(
        s.app.status.contains("Plane Through Three Points"),
        "{}",
        s.app.status
    );
    // It names its fields.
    let texts: Vec<String> =
        s.h.app_texts_with(&mut s.app, Vec::new())
            .into_iter()
            .map(|t| t.text)
            .collect();
    for want in ["Point 1", "Point 2", "Point 3", "Construction Geometry"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    press(&mut s.h, &mut s.app, "Cancel");
    assert!(s.app.dialog.is_none());
    assert_eq!(s.app.session.document.features().len(), features);
    assert_eq!(s.app.status, "Cancelled");
}

#[test]
fn construction_features_show_in_the_browser_and_hide_with_their_light_bulb() {
    let mut s = scene();
    selection_for(&mut s, "model.plane_offset");
    run_action(&mut s.app, d::OFFSET_PLANE.action);
    s.h.settle(&mut s.app, 2);
    press(&mut s.h, &mut s.app, "OK");
    let texts: Vec<String> =
        s.h.app_texts_with(&mut s.app, Vec::new())
            .into_iter()
            .map(|t| t.text)
            .collect();
    assert!(
        texts.iter().any(|t| t.starts_with("Construction (")),
        "{texts:?}"
    );
    let id = s.app.session.document.features().last().unwrap().id;
    let name = s.app.session.document.feature(id).unwrap().name.clone();
    assert!(name.starts_with("Plane"), "{name}");
    // The timeline exposes the construction feature as an icon.
    assert!(crate::ui::marked(&s.h.ctx, ("timeline_feature", id.0)).is_some());
    // Hidden planes are not drawn or picked: the plane handle goes dark.
    let visible = |app: &CadApp| {
        app.plane_handles()
            .iter()
            .find(|h| h.plane == cad_doc::PlaneRef::Plane(id))
            .map(|h| h.visible)
    };
    assert_eq!(visible(&s.app), Some(true));
    s.app
        .run("feature.visibility", json!({"id": id.0, "visible": false}))
        .unwrap();
    s.h.settle(&mut s.app, 2);
    assert_eq!(visible(&s.app), Some(false));
}

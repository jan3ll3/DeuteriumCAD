//! Spline and conic edits in the headless application: Trim, Extend and
//! Break on splines and conics (hover previews, clicks), and the spline
//! menu's Change Spline Degree and Convert entries.

use super::harness::*;
use crate::sketch_mode::SketchTool;
use crate::sketch_mode::menu::{self, MenuAction};
use crate::sketch_mode::modify::GhostKind;
use cad_math::Vec2;
use cad_sketch::{Entity, EntityId};
use egui::Key;
use serde_json::json;

fn first(r: &serde_json::Value) -> EntityId {
    EntityId(r["entities"][0].as_u64().unwrap() as u32)
}

fn line(h: &mut Harness, a: (f64, f64), b: (f64, f64)) -> EntityId {
    first(
        &h.app
            .run(
                "sketch.line",
                json!({"start": [a.0, a.1], "end": [b.0, b.1]}),
            )
            .unwrap(),
    )
}

/// A control point (or fit point) spline across the view.
fn wave(h: &mut Harness, fit: bool) -> EntityId {
    let mode = if fit { "fit_point" } else { "control_point" };
    first(
        &h.app
            .run(
                "sketch.spline",
                json!({
                    "mode": mode,
                    "degree": 3,
                    "points": [[20, 60], [40, 90], [60, 30], [80, 90], [100, 30], [120, 60]]
                }),
            )
            .unwrap(),
    )
}

fn splines(h: &Harness) -> Vec<EntityId> {
    h.sk()
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, Entity::Spline { .. }))
        .map(|(id, _)| *id)
        .collect()
}

fn ghosts(h: &Harness, kind: GhostKind) -> Vec<Vec<Vec2>> {
    h.app
        .sketch
        .modify
        .ghosts
        .iter()
        .filter(|g| g.kind == kind)
        .map(|g| g.pts.clone())
        .collect()
}

fn healthy(h: &Harness) {
    let s = h.app.session.document.solved_sketch(h.sketch).unwrap();
    assert_eq!(s.solve.status, cad_sketch::SolveStatus::Ok, "{:?}", s.solve);
}

/// A point of curve `id` near `x` (the curve's sample with the nearest x).
fn on_curve_near_x(h: &Harness, id: EntityId, x: f64) -> Vec2 {
    let g = h.sk().curve(id).unwrap();
    (0..=400)
        .map(|i| g.curve.eval(g.interval.lerp(i as f64 / 400.0)))
        .min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
        .unwrap()
}

#[test]
fn trim_previews_and_removes_the_span_of_a_spline() {
    let mut h = Harness::new();
    let s = wave(&mut h, false);
    line(&mut h, (50.0, 0.0), (50.0, 120.0));
    line(&mut h, (90.0, 0.0), (90.0, 120.0));
    h.tool(SketchTool::Trim);
    let at = on_curve_near_x(&h, s, 70.0);
    h.move_to(at);
    let red = ghosts(&h, GhostKind::Remove);
    assert_eq!(red.len(), 1, "{:?}", h.app.sketch.modify.ghosts);
    let xs: Vec<f64> = red[0].iter().map(|p| p.x).collect();
    assert!(
        xs.iter().all(|x| *x >= 50.0 - 1e-3 && *x <= 90.0 + 1e-3),
        "{xs:?}"
    );
    let undo = h.undo_depth();
    h.click(at);
    assert_eq!(splines(&h).len(), 2, "{:?}", h.app.sketch.notice);
    assert_eq!(h.undo_depth(), undo + 1);
    healthy(&h);
}

#[test]
fn extend_previews_and_continues_a_conic() {
    let mut h = Harness::new();
    let c = first(
        &h.app
            .run(
                "sketch.conic",
                json!({"start": [20, 40], "end": [60, 40], "apex": [40, 60], "rho": 0.5}),
            )
            .unwrap(),
    );
    line(&mut h, (80.0, 0.0), (80.0, 100.0));
    h.tool(SketchTool::Extend);
    let at = on_curve_near_x(&h, c, 57.0);
    h.move_to(at);
    let add = ghosts(&h, GhostKind::Add);
    assert_eq!(add.len(), 1, "{:?}", h.app.sketch.modify.ghosts);
    assert!(
        (add[0][0] - v(60.0, 40.0)).length() < 1e-3,
        "{:?}",
        add[0][0]
    );
    assert!((add[0].last().unwrap().x - 80.0).abs() < 1e-3);
    h.click(at);
    let Entity::Conic { end, .. } = h.sk().entities[&c] else {
        panic!("still a conic")
    };
    assert!((h.sk().point(end).unwrap().x - 80.0).abs() < 1e-6);
    healthy(&h);
}

#[test]
fn break_splits_a_spline_and_a_closed_spline_takes_two_points() {
    let mut h = Harness::new();
    let s = wave(&mut h, true);
    h.tool(SketchTool::Break);
    let at = on_curve_near_x(&h, s, 70.0);
    h.click(at);
    assert_eq!(splines(&h).len(), 2, "{:?}", h.app.sketch.notice);
    healthy(&h);

    let mut h = Harness::new();
    h.app
        .run(
            "sketch.spline",
            json!({"points": [[40, 40], [100, 40], [100, 90], [40, 90]], "closed": true}),
        )
        .unwrap();
    let closed = splines(&h)[0];
    h.tool(SketchTool::Break);
    let at = on_curve_near_x(&h, closed, 100.0);
    h.click(at);
    assert!(h.app.sketch.modify.break_first.is_some(), "waits");
    assert_eq!(splines(&h).len(), 1);
    // Enter breaks it halfway round.
    h.key(Key::Enter);
    assert_eq!(splines(&h).len(), 2, "{:?}", h.app.sketch.notice);
    assert!(
        splines(&h)
            .iter()
            .all(|id| !matches!(h.sk().entities[id], Entity::Spline { closed: true, .. }))
    );
    healthy(&h);
}

#[test]
fn the_menu_of_a_control_point_spline_changes_its_degree_and_converts_it() {
    let mut h = Harness::new();
    let s = wave(&mut h, false);
    h.tool(SketchTool::Select);
    h.app.session.selection.sketch_entities = vec![s];
    let entries = menu::entries(&h.app);
    let all: Vec<&menu::MenuEntry> = entries.iter().flat_map(|e| e.flatten()).collect();
    let find = |label: &str| all.iter().find(|e| e.label == label).copied();
    let degree = find("Change Spline Degree").expect("Change Spline Degree");
    let labels: Vec<(&str, bool)> = degree
        .children
        .iter()
        .map(|e| (e.label.as_str(), e.enabled))
        .collect();
    assert_eq!(labels, vec![("Degree 3", false), ("Degree 5", true)]);
    assert!(find("Convert to Fit Point Spline").is_some());
    assert!(find("Convert to Control Point Spline").is_none());
    let before = h.sk().spline_points(s).len();
    menu::apply(&mut h.app, MenuAction::SplineDegree(5));
    let Entity::Spline { degree, .. } = h.sk().entities[&s] else {
        unreachable!()
    };
    assert_eq!(degree, 5);
    assert!(h.sk().spline_points(s).len() > before);
    menu::apply(&mut h.app, MenuAction::SplineConvert);
    assert!(matches!(
        h.sk().entities[&s],
        Entity::Spline { fit: true, .. }
    ));
    // A fit point spline converts back and has no degree entry.
    let entries = menu::entries(&h.app);
    let all: Vec<&menu::MenuEntry> = entries.iter().flat_map(|e| e.flatten()).collect();
    assert!(
        all.iter()
            .any(|e| e.label == "Convert to Control Point Spline")
    );
    assert!(!all.iter().any(|e| e.label == "Change Spline Degree"));
    healthy(&h);
}

#[test]
fn the_right_click_menu_shows_the_spline_entries() {
    let mut h = Harness::new();
    let s = wave(&mut h, false);
    h.tool(SketchTool::Select);
    let at = on_curve_near_x(&h, s, 70.0);
    h.right_click(at);
    for entry in ["Change Spline Degree", "Convert to Fit Point Spline"] {
        assert!(h.shows(entry), "{entry}");
    }
}

fn labels(h: &Harness) -> Vec<String> {
    menu::entries(&h.app)
        .iter()
        .flat_map(|e| e.flatten())
        .map(|e| e.label.clone())
        .collect()
}

#[test]
fn a_fit_point_offers_its_curvature_handle_and_the_handle_offers_it_back() {
    let mut h = Harness::new();
    let s = wave(&mut h, true);
    let fit = h.sk().spline_points(s)[2];
    h.tool(SketchTool::Select);
    h.app.session.selection.sketch_entities = vec![fit];
    let l = labels(&h);
    assert!(
        l.contains(&"Activate Curvature Handle".to_string()),
        "{l:?}"
    );
    assert!(l.contains(&"Activate Tangent Handle".to_string()));
    menu::apply(&mut h.app, MenuAction::SplineCurvatureHandle);
    // The arc is made and selected; the tangent handle came with it.
    let [arc] = h.app.session.selection.sketch_entities[..] else {
        panic!("the arc is selected: {:?}", h.app.sketch.notice)
    };
    assert_eq!(h.sk().curvature_owner(arc), Some((s, 2)));
    assert!(h.sk().handle_owner_line(s, 2).is_some());
    healthy(&h);
    // On the arc the menu offers the handles only.
    let l = labels(&h);
    assert!(
        l.contains(&"Deactivate Curvature Handle".to_string()),
        "{l:?}"
    );
    assert!(l.contains(&"Deactivate Tangent Handle".to_string()));
    assert!(!l.contains(&"Open/Close Spline Curve".to_string()));
    menu::apply(&mut h.app, MenuAction::SplineCurvatureHandle);
    assert!(!h.sk().entities.contains_key(&arc));
}

//! The modify tools driven through the headless application: fillet,
//! chamfer, trim, extend, break, offset, mirror, the patterns and scale
//! (Move/Copy has `move_copy.rs`).

use super::harness::*;
use crate::sketch_mode::SketchTool;
use crate::sketch_mode::modify::GhostKind;
use crate::sketch_tools::{FieldId, Spec};
use cad_math::Vec2;
use cad_sketch::{ConstraintKind, Entity, EntityId};
use egui::Key;
use serde_json::{Value, json};

fn line(h: &mut Harness, a: (f64, f64), b: (f64, f64)) -> EntityId {
    let r = h
        .app
        .run(
            "sketch.line",
            json!({"start": [a.0, a.1], "end": [b.0, b.1]}),
        )
        .unwrap();
    EntityId(r["entities"][0].as_u64().unwrap() as u32)
}

fn count(h: &Harness, f: impl Fn(&Entity) -> bool) -> usize {
    h.sk().entities.values().filter(|e| f(e)).count()
}

fn n_lines(h: &Harness) -> usize {
    count(h, |e| matches!(e, Entity::Line { .. }))
}

fn n_arcs(h: &Harness) -> usize {
    count(h, |e| matches!(e, Entity::Arc { .. }))
}

fn box_ids(h: &Harness) -> Vec<FieldId> {
    h.app.sketch.boxes.fields.iter().map(|f| f.id).collect()
}

fn live(h: &Harness, id: FieldId) -> f64 {
    h.app
        .sketch
        .boxes
        .fields
        .iter()
        .find(|f| f.id == id)
        .unwrap_or_else(|| panic!("no {id:?} box: {:?}", box_ids(h)))
        .live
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

/// The command a tool would run now, if it has one ready.
fn pending(h: &Harness) -> Option<(&'static str, Value)> {
    match &h.app.sketch.draft.spec {
        Some(Spec::Command { command, args }) => Some((command, args.clone())),
        _ => None,
    }
}

/// Every command the tools run is registered; a build without one says
/// what it lacks instead of doing nothing.
#[test]
fn a_command_that_is_not_registered_is_reported_by_name() {
    use crate::sketch_commit::CommitResult;
    for tool in [
        SketchTool::Chamfer,
        SketchTool::Scale,
        SketchTool::Move,
        SketchTool::Fillet,
        SketchTool::Offset,
    ] {
        let (command, _) = tool.command().expect("a command");
        assert!(cad_api::find_command(command).is_some(), "{command}");
        assert!(tool.is_wired(), "{tool:?}");
    }
    let mut h = Harness::new();
    let res = CommitResult {
        unwired: Some(("sketch.chamfer", "")),
        ..Default::default()
    };
    super::super::report(&mut h.app, &res);
    let (msg, _) = h.app.sketch.notice.clone().expect("a notice");
    assert_eq!(msg, "needs sketch.chamfer");
    let res = CommitResult {
        unwired: Some(("sketch.circle", "two_tangent")),
        ..Default::default()
    };
    super::super::report(&mut h.app, &res);
    let (msg, _) = h.app.sketch.notice.clone().expect("a notice");
    assert_eq!(msg, "needs sketch.circle mode two_tangent");
    assert!(h.app.session.log.iter().any(|l| l == &msg));
}

// ---------------------------------------------------------------------
// Fillet
// ---------------------------------------------------------------------

#[test]
fn a_fillet_is_two_picks_a_radius_and_a_click() {
    let mut h = Harness::new();
    let a = line(&mut h, (20.0, 20.0), (100.0, 20.0));
    let b = line(&mut h, (20.0, 20.0), (20.0, 100.0));
    h.tool(SketchTool::Fillet);
    assert!(h.app.sketch.status().starts_with("Step 1/3"));
    h.click(v(70.0, 20.0));
    assert_eq!(h.app.sketch.curves, vec![a]);
    // Pausing over the second curve previews the fillet.
    h.move_to(v(20.0, 70.0));
    assert!(!h.app.sketch.draft.solid.is_empty());
    assert!(
        box_ids(&h).is_empty(),
        "no radius box before the second pick"
    );
    h.click(v(20.0, 70.0));
    assert_eq!(h.app.sketch.curves, vec![a, b]);
    assert!(h.app.sketch.status().starts_with("Step 3/3"));
    // A fifth of the shorter curve, as a round number.
    assert_eq!(box_ids(&h), vec![FieldId::Radius]);
    assert!((live(&h, FieldId::Radius) - 10.0).abs() < 1e-6);
    assert_eq!(pending(&h).map(|p| p.0), Some("sketch.fillet"));
    h.type_digits("12");
    h.key(Key::Enter);
    assert_eq!(n_arcs(&h), 1, "{:?}", h.app.sketch.notice);
    let arc = h
        .sk()
        .entities
        .iter()
        .find(|(_, e)| matches!(e, Entity::Arc { .. }))
        .map(|(id, _)| *id)
        .unwrap();
    assert!((h.sk().radius(arc).unwrap() - 12.0).abs() < 1e-9);
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::Tangent(a, arc)));
    assert!(kinds.contains(&ConstraintKind::Tangent(b, arc)));
    assert!(kinds.iter().any(
        |k| matches!(k, ConstraintKind::Radius(e, d) if *e == arc && (*d - 12.0).abs() < 1e-9)
    ));
    healthy(&h);
    // Like the Dimension tool, the radius opens for editing.
    let de = h
        .app
        .sketch
        .dim_edit
        .clone()
        .expect("the radius box opened");
    assert_eq!(de.text, "12");
    // The radius is remembered, and the tool starts over.
    assert_eq!(h.app.sketch.modify.opts.fillet_radius, Some(12.0));
    assert!(h.app.sketch.curves.is_empty());
    assert_eq!(h.app.sketch.tool, SketchTool::Fillet);
}

#[test]
fn the_fillet_radius_can_be_edited_after_it_is_made() {
    let mut h = Harness::new();
    line(&mut h, (20.0, 20.0), (100.0, 20.0));
    line(&mut h, (20.0, 20.0), (20.0, 100.0));
    h.tool(SketchTool::Fillet);
    h.click(v(70.0, 20.0));
    h.click(v(20.0, 70.0));
    h.key(Key::Enter);
    assert_eq!(n_arcs(&h), 1);
    let de = h.app.sketch.dim_edit.clone().expect("dimension box");
    assert_eq!(de.text, "10");
    h.frame(vec![]);
    h.frame(vec![]);
    h.frame(vec![egui::Event::Text("6".into())]);
    h.key(Key::Enter);
    h.frame(vec![]);
    let arc = h
        .sk()
        .entities
        .iter()
        .find(|(_, e)| matches!(e, Entity::Arc { .. }))
        .map(|(id, _)| *id)
        .unwrap();
    assert!((h.sk().radius(arc).unwrap() - 6.0).abs() < 1e-6);
}

#[test]
fn a_fillet_can_start_from_the_corner_and_remembers_its_radius() {
    let mut h = Harness::new();
    h.app.sketch.modify.opts.fillet_radius = Some(8.0);
    let a = line(&mut h, (20.0, 20.0), (100.0, 20.0));
    let b = line(&mut h, (20.0, 20.0), (20.0, 100.0));
    h.tool(SketchTool::Fillet);
    h.click(v(20.0, 20.0));
    assert_eq!(
        h.app.sketch.curves,
        vec![a, b],
        "one click picks both curves"
    );
    assert!(h.app.sketch.modify.corner.is_some());
    assert!((live(&h, FieldId::Radius) - 8.0).abs() < 1e-9);
    let (cmd, args) = pending(&h).unwrap();
    assert_eq!(cmd, "sketch.fillet");
    assert_eq!(args["entities"].as_array().unwrap().len(), 1, "{args}");
    assert_eq!(args["radius"], json!(8.0));
    h.key(Key::Enter);
    assert_eq!(n_arcs(&h), 1, "{:?}", h.app.sketch.notice);
    healthy(&h);
}

#[test]
fn a_fillet_that_does_not_fit_says_why_and_waits_for_another_radius() {
    let mut h = Harness::new();
    line(&mut h, (20.0, 20.0), (60.0, 20.0));
    line(&mut h, (20.0, 20.0), (20.0, 60.0));
    h.tool(SketchTool::Fillet);
    h.click(v(40.0, 20.0));
    h.click(v(20.0, 40.0));
    h.type_digits("200");
    h.frame(vec![]);
    assert!(h.app.sketch.draft.spec.is_none());
    assert!(h.app.sketch.draft.note.is_some());
    assert!(h.app.status.contains("radius"), "{}", h.app.status);
    // Clicking does not make it.
    h.click(v(40.0, 40.0));
    assert_eq!(n_arcs(&h), 0);
    assert_eq!(h.app.sketch.curves.len(), 2, "the picks stay");
    // A radius that fits does.
    h.key(Key::Tab);
    h.key(Key::Tab);
    h.type_digits("5");
    h.key(Key::Enter);
    assert_eq!(n_arcs(&h), 1, "{:?}", h.app.sketch.notice);
}

#[test]
fn a_fillet_between_two_lines_that_do_not_touch_extends_them() {
    let mut h = Harness::new();
    // The lines stop short of their crossing at (60, 60).
    let a = line(&mut h, (20.0, 60.0), (40.0, 60.0));
    let b = line(&mut h, (60.0, 20.0), (60.0, 40.0));
    h.tool(SketchTool::Fillet);
    h.click(v(30.0, 60.0));
    h.click(v(60.0, 30.0));
    h.type_digits("10");
    h.key(Key::Enter);
    assert_eq!(n_arcs(&h), 1, "{:?}", h.app.sketch.notice);
    let ends = |id: EntityId| {
        let (s, e) = h.sk().endpoints(id).unwrap();
        (h.sk().point(s).unwrap(), h.sk().point(e).unwrap())
    };
    // Both lines now end at the tangent points, 10 from the corner.
    assert!((ends(a).1 - v(50.0, 60.0)).length() < 1e-6, "{:?}", ends(a));
    assert!((ends(b).1 - v(60.0, 50.0)).length() < 1e-6, "{:?}", ends(b));
    healthy(&h);
}

// ---------------------------------------------------------------------
// Chamfer
// ---------------------------------------------------------------------

#[test]
fn a_chamfer_previews_its_cut_and_builds_the_command() {
    use crate::sketch_mode::modify::ChamferKind;
    let mut h = Harness::new();
    let a = line(&mut h, (20.0, 20.0), (100.0, 20.0));
    let b = line(&mut h, (20.0, 20.0), (20.0, 100.0));
    h.tool(SketchTool::Chamfer);
    h.click(v(70.0, 20.0));
    h.click(v(20.0, 70.0));
    assert_eq!(h.app.sketch.curves, vec![a, b]);
    assert_eq!(box_ids(&h), vec![FieldId::Distance]);
    // The cut is previewed: a segment between the two lines.
    let solid = &h.app.sketch.draft.solid;
    assert_eq!(solid.len(), 1);
    h.type_digits("12");
    let (cmd, args) = pending(&h).unwrap();
    assert_eq!(cmd, "sketch.chamfer");
    assert_eq!(args["type"], json!("equal_distance"));
    assert_eq!(args["distance"], json!(12.0));
    assert_eq!(args["entities"], json!([a.0, b.0]));
    assert_eq!(args["picks"].as_array().unwrap().len(), 2);
    assert!(args.get("distance2").is_none() && args.get("angle").is_none());
    // The other types ask for their own values.
    h.app.sketch.modify.opts.chamfer = ChamferKind::TwoDistances;
    h.frame(vec![]);
    assert_eq!(box_ids(&h), vec![FieldId::Distance, FieldId::Distance2]);
    assert!(pending(&h).unwrap().1.get("distance2").is_some());
    h.app.sketch.modify.opts.chamfer = ChamferKind::DistanceAngle;
    h.frame(vec![]);
    assert_eq!(box_ids(&h), vec![FieldId::Distance, FieldId::Angle]);
    let (_, args) = pending(&h).unwrap();
    assert_eq!(args["type"], json!("distance_angle"));
    assert_eq!(args["angle"], json!(45.0));
    // Run: the chamfer command cuts the corner.
    h.key(Key::Enter);
    assert!(h.app.sketch.notice.is_none(), "{:?}", h.app.sketch.notice);
    assert_eq!(n_lines(&h), 3);
}

#[test]
fn a_chamfer_only_takes_lines() {
    let mut h = Harness::new();
    h.app
        .run(
            "sketch.arc",
            json!({"center": [60.0, 60.0], "start": [80.0, 60.0], "end": [60.0, 80.0]}),
        )
        .unwrap();
    h.tool(SketchTool::Chamfer);
    h.click(v(80.0, 60.0));
    assert!(h.app.sketch.curves.is_empty());
    assert!(h.app.sketch.notice.is_some());
}

// ---------------------------------------------------------------------
// Trim, extend, break
// ---------------------------------------------------------------------

/// A horizontal line crossed by two vertical ones.
fn crossing_lines(h: &mut Harness) -> (EntityId, EntityId, EntityId) {
    let a = line(h, (20.0, 60.0), (140.0, 60.0));
    let b = line(h, (60.0, 20.0), (60.0, 100.0));
    let c = line(h, (100.0, 20.0), (100.0, 100.0));
    (a, b, c)
}

#[test]
fn trim_previews_the_span_in_red_and_a_click_removes_it() {
    let mut h = Harness::new();
    let (a, _, _) = crossing_lines(&mut h);
    h.tool(SketchTool::Trim);
    h.move_to(v(80.0, 60.0));
    let red = ghosts(&h, GhostKind::Remove);
    assert_eq!(red.len(), 1, "{:?}", h.app.sketch.modify.ghosts);
    assert!((red[0][0] - v(60.0, 60.0)).length() < 1e-3, "{:?}", red[0]);
    assert!((*red[0].last().unwrap() - v(100.0, 60.0)).length() < 1e-3);
    let undo = h.undo_depth();
    h.click(v(80.0, 60.0));
    // The middle is gone: the line keeps its start, a new line has the rest.
    assert_eq!(n_lines(&h), 4, "{:?}", h.app.sketch.notice);
    let (s, e) = h.sk().endpoints(a).unwrap();
    assert!((h.sk().point(s).unwrap() - v(20.0, 60.0)).length() < 1e-6);
    assert!((h.sk().point(e).unwrap() - v(60.0, 60.0)).length() < 1e-6);
    assert_eq!(h.undo_depth(), undo + 1);
    healthy(&h);
    // The tool stays active for the next trim; nothing previews off a curve.
    h.move_to(v(80.0, 90.0));
    h.move_to(v(80.0, 62.0));
    assert!(ghosts(&h, GhostKind::Remove).is_empty(), "the span is gone");
    h.move_to(v(120.0, 60.0));
    assert_eq!(ghosts(&h, GhostKind::Remove).len(), 1);
    assert_eq!(h.app.sketch.tool, SketchTool::Trim);
}

#[test]
fn trim_deletes_a_curve_nothing_crosses() {
    let mut h = Harness::new();
    line(&mut h, (20.0, 20.0), (60.0, 20.0));
    h.tool(SketchTool::Trim);
    h.move_to(v(40.0, 20.0));
    assert_eq!(ghosts(&h, GhostKind::Remove).len(), 1);
    h.click(v(40.0, 20.0));
    assert_eq!(n_lines(&h), 0);
}

#[test]
fn dragging_across_curves_trims_each_of_them_in_one_undo_step() {
    let mut h = Harness::new();
    // Two verticals crossed by four horizontals.
    line(&mut h, (40.0, 10.0), (40.0, 110.0));
    line(&mut h, (80.0, 10.0), (80.0, 110.0));
    for y in [30.0, 50.0, 70.0, 90.0] {
        line(&mut h, (10.0, y), (110.0, y));
    }
    assert_eq!(n_lines(&h), 6);
    h.tool(SketchTool::Trim);
    let undo = h.undo_depth();
    h.drag(v(60.0, 20.0), v(60.0, 100.0));
    // Each horizontal lost the span between the verticals.
    assert_eq!(n_lines(&h), 10, "{:?}", h.app.sketch.notice);
    assert_eq!(h.undo_depth(), undo + 1, "the whole drag is one step");
    assert!(h.app.sketch.modify.cut_drag.is_none());
    assert!(h.app.session.document.undo());
    h.app.session.regenerate();
    assert_eq!(n_lines(&h), 6);
}

#[test]
fn extend_previews_the_stretch_and_a_click_extends_to_the_next_curve() {
    let mut h = Harness::new();
    let a = line(&mut h, (20.0, 60.0), (60.0, 60.0));
    line(&mut h, (100.0, 20.0), (100.0, 100.0));
    h.tool(SketchTool::Extend);
    // Near the right end of the line.
    h.move_to(v(54.0, 60.0));
    let add = ghosts(&h, GhostKind::Add);
    assert_eq!(add.len(), 1, "{:?}", h.app.sketch.modify.ghosts);
    assert!((add[0][0] - v(60.0, 60.0)).length() < 1e-3);
    assert!((*add[0].last().unwrap() - v(100.0, 60.0)).length() < 1e-3);
    h.click(v(54.0, 60.0));
    let (s, e) = h.sk().endpoints(a).unwrap();
    assert!((h.sk().point(s).unwrap() - v(20.0, 60.0)).length() < 1e-6);
    assert!((h.sk().point(e).unwrap() - v(100.0, 60.0)).length() < 1e-6);
    healthy(&h);
    // Nothing is in the way of the other end: a notice, no change.
    h.click(v(26.0, 60.0));
    assert!(h.app.sketch.notice.is_some());
    let (s, _) = h.sk().endpoints(a).unwrap();
    assert!((h.sk().point(s).unwrap() - v(20.0, 60.0)).length() < 1e-6);
}

#[test]
fn dragging_extends_every_curve_it_crosses() {
    let mut h = Harness::new();
    let lines: Vec<EntityId> = [30.0, 50.0, 70.0]
        .into_iter()
        .map(|y| line(&mut h, (20.0, y), (50.0, y)))
        .collect();
    line(&mut h, (100.0, 10.0), (100.0, 90.0));
    h.tool(SketchTool::Extend);
    h.drag(v(48.0, 20.0), v(48.0, 80.0));
    for l in lines {
        let (_, e) = h.sk().endpoints(l).unwrap();
        assert!((h.sk().point(e).unwrap().x - 100.0).abs() < 1e-6);
    }
}

#[test]
fn break_splits_a_line_at_the_click() {
    let mut h = Harness::new();
    line(&mut h, (20.0, 60.0), (120.0, 60.0));
    h.tool(SketchTool::Break);
    h.move_to(v(50.0, 60.0));
    assert_eq!(ghosts(&h, GhostKind::Marker).len(), 1);
    h.click(v(50.0, 60.0));
    assert_eq!(n_lines(&h), 2, "{:?}", h.app.sketch.notice);
    assert!(
        h.kinds()
            .iter()
            .any(|k| matches!(k, ConstraintKind::Coincident(..)))
    );
    healthy(&h);
}

#[test]
fn breaking_a_circle_takes_a_second_point_or_the_opposite_one() {
    let mk = || {
        let mut h = Harness::new();
        h.app
            .run(
                "sketch.circle",
                json!({"center": [60.0, 60.0], "radius": 20.0}),
            )
            .unwrap();
        h.tool(SketchTool::Break);
        h
    };
    // Two clicks.
    let mut h = mk();
    h.click(v(80.0, 60.0));
    assert!(h.app.sketch.modify.break_first.is_some());
    assert_eq!(h.app.sketch.placed(), 1);
    assert_eq!(n_arcs(&h), 0, "waiting for the second point");
    h.click(v(60.0, 80.0));
    assert_eq!(n_arcs(&h), 2, "{:?}", h.app.sketch.notice);
    assert!(h.app.sketch.modify.break_first.is_none());
    // Enter uses the opposite point.
    let mut h = mk();
    h.click(v(80.0, 60.0));
    h.key(Key::Enter);
    assert_eq!(n_arcs(&h), 2);
    let ends: Vec<Vec2> = h
        .sk()
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, Entity::Arc { .. }))
        .map(|(id, _)| h.sk().endpoints(*id).unwrap())
        .flat_map(|(s, e)| [h.sk().point(s).unwrap(), h.sk().point(e).unwrap()])
        .collect();
    assert!(
        ends.iter().any(|p| (*p - v(40.0, 60.0)).length() < 1e-3),
        "{ends:?}"
    );
    assert!(
        ends.iter().any(|p| (*p - v(80.0, 60.0)).length() < 1e-3),
        "{ends:?}"
    );
    // So does Esc.
    let mut h = mk();
    h.click(v(80.0, 60.0));
    h.key(Key::Escape);
    assert_eq!(n_arcs(&h), 2);
    assert_eq!(h.app.sketch.tool, SketchTool::Break, "the tool stays");
}

// ---------------------------------------------------------------------
// Offset
// ---------------------------------------------------------------------

/// A rectangle from (20, 20) to (80, 60) as four lines.
fn rectangle(h: &mut Harness) -> Vec<EntityId> {
    let r = h
        .app
        .run(
            "sketch.rectangle",
            json!({"corner1": [20.0, 20.0], "corner2": [80.0, 60.0]}),
        )
        .unwrap();
    r["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| EntityId(e.as_u64().unwrap() as u32))
        .collect()
}

fn select(h: &mut Harness, ids: &[EntityId]) {
    let ids: Vec<u32> = ids.iter().map(|e| e.0).collect();
    h.app.run("select.set", json!({"entities": ids})).unwrap();
    h.frame(vec![]);
}

#[test]
fn offset_follows_the_cursor_and_takes_the_whole_chain() {
    let mut h = Harness::new();
    let rect = rectangle(&mut h);
    h.tool(SketchTool::Offset);
    assert!(h.app.sketch.curves.is_empty());
    // Hovering a curve shows the chain a click would take.
    h.move_to(v(50.0, 20.0));
    assert_eq!(ghosts(&h, GhostKind::Preview).len(), 4);
    h.click(v(50.0, 20.0));
    assert_eq!(h.app.sketch.curves.len(), 1);
    assert_eq!(h.app.sketch.placed(), 1);
    // The distance is the distance of the cursor to the chain, on its side.
    h.move_to(v(50.0, 5.0));
    assert_eq!(box_ids(&h), vec![FieldId::Distance]);
    assert!((live(&h, FieldId::Distance) - 15.0).abs() < 0.1);
    assert!(
        !h.app.sketch.draft.solid.is_empty(),
        "the offset is previewed"
    );
    let (cmd, args) = pending(&h).unwrap();
    assert_eq!(cmd, "sketch.offset");
    assert_eq!(args["chain"], json!(true));
    assert_eq!(args["entities"], json!([h.app.sketch.curves[0].0]));
    let undo = h.undo_depth();
    h.click(v(50.0, 5.0));
    // Outwards: four new lines and four rounded corners.
    assert_eq!(n_lines(&h), 8, "{:?}", h.app.sketch.notice);
    assert_eq!(n_arcs(&h), 4);
    assert_eq!(h.undo_depth(), undo + 1);
    healthy(&h);
    assert!(h.app.sketch.curves.is_empty());
    assert_eq!(h.app.sketch.tool, SketchTool::Offset);
    // The new curves are selected.
    assert!(h.app.session.selection.sketch_entities.len() >= 8);
    assert!(
        rect.iter()
            .all(|r| !h.app.session.selection.sketch_entities.contains(r))
    );
    assert!((h.app.sketch.modify.opts.offset_distance.unwrap() - 15.0).abs() < 0.1);
}

/// Hovers and clicks at a screen position with the Select tool.
fn click_screen(h: &mut Harness, p: egui::Pos2) {
    h.time += 0.6;
    h.frame(vec![egui::Event::PointerMoved(p)]);
    h.frame(vec![egui::Event::PointerMoved(p)]);
    h.button(p, true);
    h.button(p, false);
    h.frame(vec![]);
}

#[test]
fn an_offset_has_glyphs_on_its_curves_and_one_dimension() {
    // OFF: the result is offset curves, one offset dimension and the offset
    // glyph on the offset curves; deleting the dimension keeps the link
    // (the distance is freed), deleting the glyph breaks it.
    let mut h = Harness::new();
    rectangle(&mut h);
    h.tool(SketchTool::Offset);
    h.click(v(50.0, 20.0));
    h.move_to(v(50.0, 26.0));
    h.click(v(50.0, 26.0));
    assert_eq!(n_lines(&h), 8, "{:?}", h.app.sketch.notice);
    h.tool(SketchTool::Select);
    h.frame(vec![]);
    let offsets: Vec<_> = h
        .sk()
        .constraints
        .iter()
        .filter(|(_, c)| matches!(c.kind, ConstraintKind::Offset(..)))
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(offsets.len(), 1);
    let cid = offsets[0];
    let glyphs: Vec<_> = h
        .app
        .sketch
        .glyphs
        .iter()
        .filter(|g| g.constraint == cid)
        .map(|g| g.rect.center())
        .collect();
    assert_eq!(
        glyphs.len(),
        8,
        "one glyph per offset line and per original"
    );
    let label = h
        .app
        .sketch
        .dim_labels
        .iter()
        .find(|(c, _)| *c == cid)
        .map(|(_, r)| r.center())
        .expect("the offset dimension is drawn");
    // Delete on the dimension: the offset stays, its distance is free.
    click_screen(&mut h, label);
    assert_eq!(h.app.session.selection.sketch_constraints, vec![cid]);
    let undo = h.undo_depth();
    h.key(Key::Delete);
    assert_eq!(h.undo_depth(), undo + 1);
    let c = &h.sk().constraints[&cid];
    assert!(c.driven, "the dimension went, the offset stayed");
    // Its menu puts the dimension back.
    let menu = crate::sketch_mode::menu::entries(&h.app);
    assert!(menu.iter().all(|e| e.label != "Add Offset Dimension"));
    h.app.session.selection.sketch_constraints = vec![cid];
    let menu = crate::sketch_mode::menu::entries(&h.app);
    assert!(
        menu.iter().any(|e| e.label == "Add Offset Dimension"),
        "{:?}",
        menu.iter().map(|e| &e.label).collect::<Vec<_>>()
    );
    h.app.session.selection.sketch_constraints.clear();
    h.frame(vec![]);
    // Delete on a glyph: the link goes.
    let glyph = h
        .app
        .sketch
        .glyphs
        .iter()
        .find(|g| g.constraint == cid)
        .map(|g| g.rect.center())
        .unwrap();
    click_screen(&mut h, glyph);
    assert_eq!(h.app.session.selection.sketch_constraints, vec![cid]);
    h.key(Key::Delete);
    assert!(!h.sk().constraints.contains_key(&cid));
    assert_eq!(n_lines(&h), 8, "the curves stay");
}

#[test]
fn offset_without_the_chain_takes_the_picked_curve_only() {
    let mut h = Harness::new();
    rectangle(&mut h);
    h.app.sketch.modify.opts.offset_chain = false;
    h.tool(SketchTool::Offset);
    h.move_to(v(50.0, 20.0));
    assert_eq!(
        ghosts(&h, GhostKind::Preview).len(),
        1,
        "just the curve itself"
    );
    h.click(v(50.0, 20.0));
    h.move_to(v(50.0, 10.0));
    h.click(v(50.0, 10.0));
    assert_eq!(n_lines(&h), 5, "{:?}", h.app.sketch.notice);
    assert_eq!(n_arcs(&h), 0);
}

#[test]
fn a_typed_distance_and_the_side_of_the_cursor_place_the_offset() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    rectangle(&mut h);
    h.tool(SketchTool::Offset);
    h.click(v(50.0, 20.0));
    // Inside the rectangle: an inward offset of the typed distance.
    h.move_to(v(50.0, 40.0));
    h.type_digits("5");
    assert_eq!(h.app.sketch.boxes.fields[0].lock, Some(5.0));
    let (_, args) = pending(&h).unwrap();
    assert_eq!(args["distance"], json!(5.0));
    h.key(Key::Enter);
    assert_eq!(n_lines(&h), 8, "{:?}", h.app.sketch.notice);
    assert_eq!(n_arcs(&h), 0, "inside corners are trimmed, not rounded");
    // The new bottom line is 5 above the old one.
    let low: Vec<f64> = h
        .lines()
        .iter()
        .filter(|(_, a, b)| (a.y - b.y).abs() < 1e-9 && (a.y - 25.0).abs() < 1e-6)
        .map(|(_, a, b)| (a.x - b.x).abs())
        .collect();
    assert_eq!(low.len(), 1, "{:?}", h.lines());
    assert!((low[0] - 50.0).abs() < 1e-6, "{low:?}");
    healthy(&h);
}

#[test]
fn offset_takes_over_the_selection_and_shift_adds_curves() {
    let mut h = Harness::new();
    let rect = rectangle(&mut h);
    line(&mut h, (100.0, 20.0), (100.0, 60.0));
    select(&mut h, &rect[..2]);
    h.tool(SketchTool::Offset);
    h.frame(vec![]);
    assert_eq!(h.app.sketch.curves, rect[..2].to_vec());
    assert_eq!(h.app.sketch.placed(), 1);
    // Shift+click adds the loose line.
    h.modifiers = egui::Modifiers::SHIFT;
    h.click(v(100.0, 40.0));
    h.modifiers = egui::Modifiers::NONE;
    assert_eq!(h.app.sketch.curves.len(), 3);
    assert_eq!(n_lines(&h), 5, "nothing was made");
    // Esc clears the picks; the tool stays.
    h.key(Key::Escape);
    assert!(h.app.sketch.curves.is_empty());
    assert_eq!(h.app.sketch.tool, SketchTool::Offset);
    assert_eq!(n_lines(&h), 5);
}

#[test]
fn offset_has_a_default_distance_when_the_cursor_sits_on_the_curve() {
    let mut h = Harness::new();
    rectangle(&mut h);
    h.app.sketch.modify.opts.offset_distance = Some(7.0);
    h.tool(SketchTool::Offset);
    h.click(v(50.0, 20.0));
    h.move_to(v(50.0, 20.0));
    assert!((live(&h, FieldId::Distance) - 7.0).abs() < 1e-9);
}

// ---------------------------------------------------------------------
// Mirror
// ---------------------------------------------------------------------

#[test]
fn mirror_uses_the_selection_and_the_line_that_is_clicked() {
    let mut h = Harness::new();
    let a = line(&mut h, (40.0, 20.0), (60.0, 60.0));
    let b = line(&mut h, (60.0, 60.0), (80.0, 20.0));
    let axis = line(&mut h, (100.0, 0.0), (100.0, 100.0));
    select(&mut h, &[a, b]);
    h.tool(SketchTool::Mirror);
    h.frame(vec![]);
    assert_eq!(h.app.sketch.placed(), 1, "something is selected");
    // The mirror line previews the copies.
    h.move_to(v(100.0, 40.0));
    assert!(!ghosts(&h, GhostKind::Preview).is_empty());
    let undo = h.undo_depth();
    h.click(v(100.0, 40.0));
    assert_eq!(n_lines(&h), 5, "{:?}", h.app.sketch.notice);
    let symmetric = h
        .kinds()
        .iter()
        .filter(|k| matches!(k, ConstraintKind::Symmetric(_, _, l) if *l == axis))
        .count();
    assert!(symmetric >= 3, "points of both lines are tied: {symmetric}");
    assert_eq!(h.undo_depth(), undo + 1);
    healthy(&h);
    assert!(h.app.session.selection.sketch_entities.is_empty());
}

#[test]
fn mirror_without_a_selection_picks_the_curve_then_the_line() {
    let mut h = Harness::new();
    let a = line(&mut h, (40.0, 20.0), (60.0, 60.0));
    let c = line(&mut h, (40.0, 60.0), (60.0, 20.0));
    let _axis = line(&mut h, (100.0, 0.0), (100.0, 100.0));
    h.tool(SketchTool::Mirror);
    h.click(v(45.0, 30.0));
    assert_eq!(h.app.session.selection.sketch_entities, vec![a]);
    // Shift+click adds a second line instead of picking the mirror line.
    h.modifiers = egui::Modifiers::SHIFT;
    h.click(v(45.0, 50.0));
    h.modifiers = egui::Modifiers::NONE;
    assert_eq!(h.app.session.selection.sketch_entities, vec![a, c]);
    h.click(v(100.0, 60.0));
    assert_eq!(n_lines(&h), 5, "{:?}", h.app.sketch.notice);
    healthy(&h);
}

#[test]
fn mirror_adds_other_curves_to_the_selection() {
    let mut h = Harness::new();
    let a = line(&mut h, (40.0, 20.0), (60.0, 60.0));
    h.app
        .run(
            "sketch.circle",
            json!({"center": [60.0, 20.0], "radius": 8.0}),
        )
        .unwrap();
    h.tool(SketchTool::Mirror);
    h.click(v(45.0, 30.0));
    // A circle is not a mirror line: it joins the selection.
    h.click(v(68.0, 20.0));
    assert_eq!(h.app.session.selection.sketch_entities.len(), 2);
    assert!(h.app.session.selection.sketch_entities.contains(&a));
}

// ---------------------------------------------------------------------
// Patterns
// ---------------------------------------------------------------------

fn circle(h: &mut Harness, c: (f64, f64), r: f64) -> EntityId {
    let res = h
        .app
        .run("sketch.circle", json!({"center": [c.0, c.1], "radius": r}))
        .unwrap();
    EntityId(res["entities"][0].as_u64().unwrap() as u32)
}

fn circle_centres(h: &Harness) -> Vec<Vec2> {
    let mut v: Vec<Vec2> = h
        .sk()
        .entities
        .values()
        .filter_map(|e| match e {
            Entity::Circle { center, .. } => Some(h.sk().point(*center).unwrap()),
            _ => None,
        })
        .collect();
    v.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    v
}

fn dialog(h: &mut Harness) -> &mut crate::sketch_mode::modify::PatternDialog {
    h.app
        .sketch
        .modify
        .pattern
        .as_mut()
        .expect("the pattern dialog")
}

#[test]
fn the_rectangular_pattern_dialog_previews_and_repeats_the_selection() {
    let mut h = Harness::new();
    let c = circle(&mut h, (40.0, 40.0), 5.0);
    select(&mut h, &[c]);
    h.tool(SketchTool::RectangularPattern);
    h.frame(vec![]);
    assert!(h.app.sketch.modify.dialog_open());
    assert_eq!(h.app.sketch.placed(), 1, "something is selected");
    // Defaults: three copies, spaced by a little more than the object.
    assert_eq!(dialog(&mut h).d1.count, "3");
    {
        let d = dialog(&mut h);
        d.d1.count = "4".into();
        d.d1.distance = "20".into();
    }
    h.frame(vec![]);
    assert_eq!(
        ghosts(&h, GhostKind::Preview).len(),
        3,
        "three new instances"
    );
    assert!(dialog(&mut h).error.is_none());
    let undo = h.undo_depth();
    assert!(crate::sketch_mode::modify::accept(&mut h.app));
    let centres = circle_centres(&h);
    let xs: Vec<f64> = centres.iter().map(|p| p.x).collect();
    assert_eq!(xs.len(), 4, "{:?}", h.app.sketch.notice);
    for (got, want) in xs.iter().zip([40.0, 60.0, 80.0, 100.0]) {
        assert!((got - want).abs() < 1e-6, "{xs:?}");
    }
    assert_eq!(h.undo_depth(), undo + 1);
    healthy(&h);
    // The tool and the dialog end with OK.
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert!(!h.app.sketch.modify.dialog_open());
}

#[test]
fn an_extent_spreads_the_copies_over_the_distance_and_a_flip_reverses_them() {
    let mut h = Harness::new();
    let c = circle(&mut h, (40.0, 40.0), 5.0);
    select(&mut h, &[c]);
    h.tool(SketchTool::RectangularPattern);
    h.frame(vec![]);
    {
        let d = dialog(&mut h);
        d.d1.count = "4".into();
        d.d1.distance = "60".into();
        d.d1.dist_type = crate::sketch_mode::modify::DistType::Extent;
        d.d1.flip = true;
    }
    h.frame(vec![]);
    assert!(crate::sketch_mode::modify::accept(&mut h.app));
    let xs: Vec<f64> = circle_centres(&h).iter().map(|p| p.x).collect();
    for (got, want) in xs.iter().zip([-20.0, 0.0, 20.0, 40.0]) {
        assert!((got - want).abs() < 1e-6, "{xs:?}");
    }
}

#[test]
fn a_second_direction_makes_a_grid() {
    let mut h = Harness::new();
    let c = circle(&mut h, (20.0, 20.0), 4.0);
    select(&mut h, &[c]);
    h.tool(SketchTool::RectangularPattern);
    h.frame(vec![]);
    {
        let d = dialog(&mut h);
        d.d1.count = "3".into();
        d.d1.distance = "20".into();
        d.second = true;
        d.d2.count = "2".into();
        d.d2.distance = "30".into();
    }
    h.frame(vec![]);
    assert_eq!(ghosts(&h, GhostKind::Preview).len(), 5);
    assert!(crate::sketch_mode::modify::accept(&mut h.app));
    let centres = circle_centres(&h);
    assert_eq!(centres.len(), 6, "{:?}", h.app.sketch.notice);
    assert!(centres.iter().any(|p| (*p - v(60.0, 50.0)).length() < 1e-6));
    healthy(&h);
}

#[test]
fn a_direction_line_is_picked_with_a_click() {
    let mut h = Harness::new();
    let c = circle(&mut h, (20.0, 20.0), 4.0);
    // A line rising at 45 degrees gives the direction.
    let l = line(&mut h, (60.0, 60.0), (100.0, 100.0));
    select(&mut h, &[c]);
    h.tool(SketchTool::RectangularPattern);
    h.frame(vec![]);
    {
        let d = dialog(&mut h);
        d.d1.count = "2".into();
        d.d1.distance = "14.142135623730951".into();
        d.armed = crate::sketch_mode::modify::Arm::Direction1;
    }
    h.click(v(80.0, 80.0));
    assert_eq!(dialog(&mut h).d1.line, Some(l));
    assert_eq!(
        dialog(&mut h).armed,
        crate::sketch_mode::modify::Arm::Objects
    );
    h.frame(vec![]);
    assert!(crate::sketch_mode::modify::accept(&mut h.app));
    let centres = circle_centres(&h);
    assert!(
        centres.iter().any(|p| (*p - v(30.0, 30.0)).length() < 1e-6),
        "{centres:?}"
    );
}

#[test]
fn a_pattern_with_nothing_selected_or_a_bad_quantity_says_so() {
    let mut h = Harness::new();
    let c = circle(&mut h, (40.0, 40.0), 5.0);
    h.tool(SketchTool::RectangularPattern);
    h.frame(vec![]);
    // Nothing selected yet.
    assert!(
        dialog(&mut h)
            .error
            .as_deref()
            .is_some_and(|e| e.contains("select"))
    );
    assert!(!crate::sketch_mode::modify::accept(&mut h.app));
    assert_eq!(circle_centres(&h).len(), 1);
    // A click on the curve selects it.
    h.click(v(45.0, 40.0));
    assert_eq!(h.app.session.selection.sketch_entities, vec![c]);
    dialog(&mut h).d1.count = "0".into();
    h.frame(vec![]);
    assert!(
        dialog(&mut h)
            .error
            .as_deref()
            .is_some_and(|e| e.contains("quantity"))
    );
    dialog(&mut h).d1.count = "1".into();
    h.frame(vec![]);
    assert!(
        dialog(&mut h)
            .error
            .as_deref()
            .is_some_and(|e| e.contains("two instances"))
    );
    // Esc closes the dialog and leaves the tool.
    h.key(Key::Escape);
    assert!(!h.app.sketch.modify.dialog_open());
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
}

#[test]
fn the_circular_pattern_needs_a_centre_click() {
    let mut h = Harness::new();
    let c = circle(&mut h, (60.0, 40.0), 5.0);
    select(&mut h, &[c]);
    h.tool(SketchTool::CircularPattern);
    h.frame(vec![]);
    // The selection is there, so the centre is next.
    assert_eq!(
        dialog(&mut h).armed,
        crate::sketch_mode::modify::Arm::Center
    );
    assert!(
        dialog(&mut h)
            .error
            .as_deref()
            .is_some_and(|e| e.contains("centre"))
    );
    h.move_to(v(20.0, 40.0));
    assert!(h.app.sketch.cursor.is_some(), "the centre snaps");
    h.click(v(20.0, 40.0));
    let centre = dialog(&mut h).center.expect("centre picked");
    assert!((centre - v(20.0, 40.0)).length() < 0.2, "{centre:?}");
    {
        let d = dialog(&mut h);
        d.count = "4".into();
        d.angle = "360".into();
    }
    h.frame(vec![]);
    assert_eq!(
        ghosts(&h, GhostKind::Preview).len(),
        4,
        "three copies and the centre"
    );
    assert!(crate::sketch_mode::modify::accept(&mut h.app));
    assert_eq!(circle_centres(&h).len(), 4, "{:?}", h.app.sketch.notice);
    healthy(&h);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
}

#[test]
fn a_double_click_on_the_pattern_glyph_edits_the_pattern() {
    // PAT-02: the glyph reopens the dialog with the current values, and
    // changing the quantity updates the copies.
    let mut h = Harness::new();
    let c = circle(&mut h, (40.0, 40.0), 3.0);
    h.app
        .run(
            "sketch.pattern_rectangular",
            json!({"entities": [c.0], "count": 3, "spacing": 10}),
        )
        .unwrap();
    assert_eq!(circle_centres(&h).len(), 3);
    h.tool(SketchTool::Select);
    h.frame(vec![]);
    let [(pid, r)] = h.app.sketch.pattern_glyphs[..] else {
        panic!("one pattern glyph: {:?}", h.app.sketch.pattern_glyphs);
    };
    let p = r.center();
    h.frame(vec![egui::Event::PointerMoved(p)]);
    h.frame(vec![egui::Event::PointerMoved(p)]);
    assert_eq!(h.app.sketch.hover_pattern, Some(pid));
    for _ in 0..2 {
        h.button(p, true);
        h.button(p, false);
    }
    h.frame(vec![]);
    assert_eq!(h.app.sketch.tool, SketchTool::RectangularPattern);
    {
        let d = dialog(&mut h);
        assert_eq!(d.editing, Some(pid));
        assert_eq!(d.d1.count, "3");
        d.d1.count = "5".into();
    }
    h.frame(vec![]);
    assert_eq!(
        ghosts(&h, GhostKind::Preview).len(),
        4,
        "the preview shows the four copies"
    );
    let undo = h.undo_depth();
    assert!(crate::sketch_mode::modify::accept(&mut h.app));
    assert_eq!(h.undo_depth(), undo + 1);
    assert_eq!(circle_centres(&h).len(), 5, "{:?}", h.app.sketch.notice);
    assert_eq!(h.sk().patterns.len(), 1, "the same pattern, edited");
    assert_eq!(h.sk().patterns[&pid].instances.len(), 4);
    healthy(&h);
}

#[test]
fn the_pattern_dialog_has_ok_and_cancel_buttons() {
    let mut h = Harness::new();
    h.panels = true;
    let c = circle(&mut h, (40.0, 40.0), 5.0);
    select(&mut h, &[c]);
    h.tool(SketchTool::RectangularPattern);
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert!(h.shows("Rectangular Pattern"), "{:?}", h.texts);
    assert!(h.shows("Quantity") && h.shows("Distance") && h.shows("Distance type"));
    assert!(h.shows("Objects") && h.shows("Direction 1"));
    dialog(&mut h).d1.count = "2".into();
    h.frame(vec![]);
    h.click_text("OK");
    assert_eq!(circle_centres(&h).len(), 2, "{:?}", h.app.sketch.notice);
    // Cancel leaves the sketch alone.
    let c2 = circle(&mut h, (40.0, -40.0), 5.0);
    select(&mut h, &[c2]);
    h.tool(SketchTool::CircularPattern);
    for _ in 0..3 {
        h.frame(vec![]);
    }
    assert!(h.shows("Circular Pattern") && h.shows("Center") && h.shows("Angle"));
    h.click_text("Cancel");
    assert_eq!(circle_centres(&h).len(), 3);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert!(!h.shows("Circular Pattern"));
}

// ---------------------------------------------------------------------
// Scale (Move/Copy has its own file, `move_copy.rs`)
// ---------------------------------------------------------------------

#[test]
fn scale_asks_for_the_point_and_the_factor() {
    let mut h = Harness::new();
    let l = line(&mut h, (20.0, 20.0), (60.0, 20.0));
    select(&mut h, &[l]);
    h.tool(SketchTool::Scale);
    h.frame(vec![]);
    assert_eq!(h.app.sketch.placed(), 1);
    h.click(v(20.0, 20.0));
    assert_eq!(h.app.sketch.points.len(), 1);
    assert_eq!(h.app.sketch.placed(), 2);
    // The cursor as far from the point as the far end of the line is
    // factor 1; twice as far, 2.
    h.move_to(v(100.0, 20.0));
    assert_eq!(box_ids(&h), vec![FieldId::Factor]);
    assert!(
        (live(&h, FieldId::Factor) - 2.0).abs() < 0.01,
        "{}",
        live(&h, FieldId::Factor)
    );
    let (cmd, args) = pending(&h).unwrap();
    assert_eq!(cmd, "sketch.scale");
    assert_eq!(args["point"], json!([20.0, 20.0]));
    assert_eq!(args["entities"], json!([l.0]));
    assert!((args["factor"].as_f64().unwrap() - 2.0).abs() < 0.01);
    assert!(!ghosts(&h, GhostKind::Preview).is_empty());
    // A typed factor locks it.
    h.type_digits("1.5");
    assert_eq!(pending(&h).unwrap().1["factor"], json!(1.5));
    h.key(Key::Enter);
    let (_, e) = h.sk().endpoints(l).unwrap();
    assert!((h.sk().point(e).unwrap() - v(80.0, 20.0)).length() < 1e-6);
    assert!(h.app.sketch.points.is_empty());
}

#[test]
fn a_factor_of_zero_is_refused_in_the_box() {
    let mut h = Harness::new();
    let l = line(&mut h, (20.0, 20.0), (60.0, 20.0));
    select(&mut h, &[l]);
    h.tool(SketchTool::Scale);
    h.frame(vec![]);
    h.click(v(20.0, 20.0));
    h.move_to(v(100.0, 20.0));
    h.type_digits("0");
    assert!(h.app.sketch.boxes.has_error());
    assert!(h.app.sketch.boxes.fields[0].error.is_some());
    // Enter keeps the box open; a click is refused with a hint.
    h.key(Key::Enter);
    assert_eq!(h.app.sketch.points.len(), 1, "still waiting");
    h.click(v(100.0, 60.0));
    let (msg, _) = h.app.sketch.notice.clone().expect("a hint");
    assert!(msg.contains("value"), "{msg}");
    assert_eq!(h.app.sketch.points.len(), 1, "still waiting");
}

#[test]
fn new_offset_curves_follow_the_construction_switch_or_their_source() {
    // By default the offset of a normal line is a normal line.
    let mut h = Harness::new();
    let l = line(&mut h, (20.0, 20.0), (80.0, 20.0));
    h.tool(SketchTool::Offset);
    h.click(v(50.0, 20.0));
    h.move_to(v(50.0, 5.0));
    assert!(pending(&h).unwrap().1.get("construction").is_none());
    h.click(v(50.0, 5.0));
    assert_eq!(n_lines(&h), 2);
    assert!(h.sk().curves().all(|c| !h.sk().is_construction(c)));
    // With the palette's construction switch the copy is construction
    // geometry and the original stays as it was.
    let mut h = Harness::new();
    let l2 = line(&mut h, (20.0, 20.0), (80.0, 20.0));
    h.app.sketch.construction = true;
    h.tool(SketchTool::Offset);
    h.click(v(50.0, 20.0));
    h.move_to(v(50.0, 5.0));
    assert_eq!(pending(&h).unwrap().1["construction"], json!(true));
    h.click(v(50.0, 5.0));
    assert_eq!(n_lines(&h), 2);
    assert!(!h.sk().is_construction(l2));
    assert_eq!(
        h.sk()
            .curves()
            .filter(|c| h.sk().is_construction(*c))
            .count(),
        1
    );
    let _ = l;
}

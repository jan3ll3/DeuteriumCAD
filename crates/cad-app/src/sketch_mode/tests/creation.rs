//! The creation modes that needed commands of their own: tangent circles,
//! the tangent arc, the curved slots and the ellipse, driven through the
//! headless application.

use super::harness::*;
use crate::sketch_boxes::text_id;
use crate::sketch_mode::SketchTool;
use crate::sketch_tools::{ArcMode, CircleMode, FieldId, SlotMode};
use cad_math::Vec2;
use cad_sketch::{ConstraintKind, Entity, EntityId};
use egui::Key;
use serde_json::json;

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

fn circles(h: &Harness) -> Vec<(EntityId, Vec2, f64)> {
    h.sk()
        .entities
        .iter()
        .filter_map(|(id, e)| match e {
            Entity::Circle { center, radius } => {
                Some((*id, h.sk().point(*center).unwrap(), *radius))
            }
            _ => None,
        })
        .collect()
}

fn count(h: &Harness, f: impl Fn(&Entity) -> bool) -> usize {
    h.sk().entities.values().filter(|e| f(e)).count()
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

fn all_good(h: &Harness) {
    let s = h.app.session.document.solved_sketch(h.sketch).unwrap();
    assert_eq!(s.solve.status, cad_sketch::SolveStatus::Ok, "{:?}", s.solve);
}

// ---------------------------------------------------------------------
// Tangent circles
// ---------------------------------------------------------------------

#[test]
fn a_two_tangent_circle_follows_the_cursor_and_touches_both_lines() {
    let mut h = Harness::new();
    let a = line(&mut h, (20.0, 20.0), (120.0, 20.0));
    let b = line(&mut h, (20.0, 20.0), (20.0, 120.0));
    h.tool(SketchTool::Circle(CircleMode::TwoTangent));
    assert!(h.app.sketch.status().starts_with("Step 1/3"));
    h.click(v(80.0, 20.0));
    assert_eq!(h.app.sketch.curves, vec![a]);
    // Picking the same line again does nothing.
    h.click(v(80.0, 20.0));
    assert_eq!(h.app.sketch.curves, vec![a]);
    h.click(v(20.0, 80.0));
    assert_eq!(h.app.sketch.curves, vec![a, b]);
    assert!(h.app.sketch.status().starts_with("Step 3/3"));
    // The circle follows the cursor: its centre is the point of the bisector
    // nearest to it, the radius the distance to the lines.
    h.move_to(v(50.0, 50.0));
    assert_eq!(box_ids(&h), vec![FieldId::Radius]);
    assert!(
        (live(&h, FieldId::Radius) - 30.0).abs() < 0.1,
        "{}",
        live(&h, FieldId::Radius)
    );
    assert_eq!(h.app.sketch.draft.solid.len(), 1, "the circle is previewed");
    let undo = h.undo_depth();
    h.click(v(50.0, 50.0));
    let cs = circles(&h);
    assert_eq!(cs.len(), 1, "{:?}", h.app.sketch.notice);
    assert!((cs[0].2 - 30.0).abs() < 0.1, "{}", cs[0].2);
    assert!((cs[0].1 - v(50.0, 50.0)).length() < 0.2, "{:?}", cs[0].1);
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::Tangent(a, cs[0].0)));
    assert!(kinds.contains(&ConstraintKind::Tangent(b, cs[0].0)));
    assert!(
        !kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Radius(..))),
        "an unlocked radius is not a dimension"
    );
    assert_eq!(h.undo_depth(), undo + 1, "one undo step");
    all_good(&h);
    // The tool starts over.
    assert!(h.app.sketch.curves.is_empty());
    assert_eq!(
        h.app.sketch.tool,
        SketchTool::Circle(CircleMode::TwoTangent)
    );
}

#[test]
fn the_side_of_the_cursor_chooses_the_two_tangent_circle() {
    let mut h = Harness::new();
    let a = line(&mut h, (-60.0, 0.0), (60.0, 0.0));
    let b = line(&mut h, (0.0, -60.0), (0.0, 60.0));
    h.tool(SketchTool::Circle(CircleMode::TwoTangent));
    h.click(v(40.0, 0.0));
    h.click(v(0.0, 40.0));
    assert_eq!(h.app.sketch.curves, vec![a, b]);
    // Lower left quadrant, 20 mm on each axis.
    h.move_to(v(-20.0, -20.0));
    h.click(v(-20.0, -20.0));
    let cs = circles(&h);
    assert_eq!(cs.len(), 1);
    assert!((cs[0].1 - v(-20.0, -20.0)).length() < 0.2, "{:?}", cs[0].1);
    assert!((cs[0].2 - 20.0).abs() < 0.2);
}

#[test]
fn a_typed_radius_locks_the_two_tangent_circle_and_becomes_a_dimension() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let a = line(&mut h, (20.0, 20.0), (120.0, 20.0));
    let _b = line(&mut h, (20.0, 20.0), (20.0, 120.0));
    h.tool(SketchTool::Circle(CircleMode::TwoTangent));
    h.click(v(80.0, 20.0));
    h.click(v(20.0, 80.0));
    h.move_to(v(70.0, 70.0));
    h.type_digits("12");
    assert_eq!(h.app.sketch.boxes.fields[0].lock, Some(12.0));
    h.key(Key::Enter);
    let cs = circles(&h);
    assert_eq!(cs.len(), 1, "{:?}", h.app.sketch.notice);
    assert!((cs[0].2 - 12.0).abs() < 1e-6, "{}", cs[0].2);
    // The locked radius keeps the quadrant of the cursor.
    assert!((cs[0].1 - v(32.0, 32.0)).length() < 1e-6, "{:?}", cs[0].1);
    assert!(
        h.kinds()
            .iter()
            .any(|k| matches!(k, ConstraintKind::Radius(e, d) if *e == cs[0].0 && (*d - 12.0).abs() < 1e-9)),
        "{:?}",
        h.kinds()
    );
    assert!(h.kinds().contains(&ConstraintKind::Tangent(a, cs[0].0)));
    all_good(&h);
}

#[test]
fn two_parallel_lines_give_a_tangent_circle_of_their_own_size() {
    let mut h = Harness::new();
    line(&mut h, (-80.0, 0.0), (80.0, 0.0));
    line(&mut h, (-80.0, 40.0), (80.0, 40.0));
    h.tool(SketchTool::Circle(CircleMode::TwoTangent));
    h.click(v(-50.0, 0.0));
    h.click(v(-50.0, 40.0));
    h.move_to(v(30.0, 20.0));
    // There is no radius to choose.
    assert!(box_ids(&h).is_empty(), "{:?}", box_ids(&h));
    h.click(v(30.0, 20.0));
    let cs = circles(&h);
    assert_eq!(cs.len(), 1, "{:?}", h.app.sketch.notice);
    assert!((cs[0].2 - 20.0).abs() < 1e-6);
    assert!((cs[0].1 - v(30.0, 20.0)).length() < 0.2, "{:?}", cs[0].1);
    all_good(&h);
}

#[test]
fn tangent_circles_need_lines() {
    let mut h = Harness::new();
    h.app
        .run(
            "sketch.circle",
            json!({"center": [60.0, 60.0], "radius": 20.0}),
        )
        .unwrap();
    h.tool(SketchTool::Circle(CircleMode::TwoTangent));
    h.click(v(80.0, 60.0));
    assert!(h.app.sketch.curves.is_empty());
    let (msg, _) = h.app.sketch.notice.clone().expect("a hint");
    assert!(msg.contains("lines"), "{msg}");
}

#[test]
fn a_three_tangent_circle_is_made_by_the_third_pick() {
    let mut h = Harness::new();
    // A 90-120-150 triangle: the incircle has radius 30.
    line(&mut h, (-60.0, -50.0), (60.0, -50.0));
    line(&mut h, (60.0, -50.0), (-60.0, 40.0));
    line(&mut h, (-60.0, 40.0), (-60.0, -50.0));
    h.tool(SketchTool::Circle(CircleMode::ThreeTangent));
    h.click(v(0.0, -50.0));
    h.click(v(0.0, -5.0));
    assert_eq!(h.app.sketch.curves.len(), 2);
    // Pausing over the third line previews the circle.
    h.move_to(v(-60.0, 0.0));
    assert_eq!(h.app.sketch.draft.solid.len(), 1);
    assert!(h.app.sketch.draft.spec.is_some());
    let undo = h.undo_depth();
    h.click(v(-60.0, 0.0));
    let cs = circles(&h);
    assert_eq!(cs.len(), 1, "{:?}", h.app.sketch.notice);
    assert!((cs[0].2 - 30.0).abs() < 1e-3, "{}", cs[0].2);
    assert!((cs[0].1 - v(-30.0, -20.0)).length() < 1e-3, "{:?}", cs[0].1);
    assert_eq!(
        h.kinds()
            .iter()
            .filter(|k| matches!(k, ConstraintKind::Tangent(..)))
            .count(),
        3
    );
    assert_eq!(h.undo_depth(), undo + 1);
    assert!(h.app.sketch.curves.is_empty());
    all_good(&h);
}

#[test]
fn escape_drops_the_picked_lines_and_ends_the_tangent_circle_tool() {
    let mut h = Harness::new();
    line(&mut h, (20.0, 20.0), (120.0, 20.0));
    line(&mut h, (20.0, 20.0), (20.0, 120.0));
    h.tool(SketchTool::Circle(CircleMode::TwoTangent));
    h.click(v(80.0, 20.0));
    h.click(v(20.0, 80.0));
    h.move_to(v(50.0, 50.0));
    h.key(Key::Escape);
    assert!(h.app.sketch.curves.is_empty());
    assert!(h.app.sketch.boxes.fields.is_empty());
    // A Create tool: one Esc ends it (spec 2.1).
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert!(circles(&h).is_empty());
}

// ---------------------------------------------------------------------
// Tangent arc
// ---------------------------------------------------------------------

#[test]
fn a_tangent_arc_takes_a_typed_radius_and_sweep() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let l = line(&mut h, (20.0, 20.0), (60.0, 20.0));
    h.tool(SketchTool::Arc(ArcMode::Tangent));
    h.click(v(60.0, 20.0));
    h.move_to(v(90.0, 50.0));
    assert_eq!(box_ids(&h), vec![FieldId::Radius, FieldId::Sweep]);
    // Quarter circle of radius 30 about (60, 50): live values.
    assert!(
        (live(&h, FieldId::Radius) - 30.0).abs() < 0.2,
        "{}",
        live(&h, FieldId::Radius)
    );
    assert!(
        (live(&h, FieldId::Sweep) - 90.0).abs() < 0.5,
        "{}",
        live(&h, FieldId::Sweep)
    );
    // Lock the radius to 20: the arc stays on the cursor's side.
    h.type_digits("20");
    assert_eq!(h.app.sketch.boxes.fields[0].lock, Some(20.0));
    h.key(Key::Tab);
    assert_eq!(h.focused(), Some(text_id(FieldId::Sweep)));
    h.type_digits("60");
    h.key(Key::Enter);
    let arcs: Vec<EntityId> = h
        .sk()
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, Entity::Arc { .. }))
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(arcs.len(), 1, "{:?}", h.app.sketch.notice);
    let arc = arcs[0];
    let g = h.sk().curve(arc).unwrap();
    assert!(
        (g.interval.length() - 60f64.to_radians()).abs() < 1e-6,
        "{}",
        g.interval.length().to_degrees()
    );
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::Tangent(l, arc)));
    assert!(
        kinds.iter().any(
            |k| matches!(k, ConstraintKind::Radius(e, d) if *e == arc && (*d - 20.0).abs() < 1e-9)
        ),
        "{kinds:?}"
    );
    // The centre is 20 above the end of the line.
    let c = h.sk().center_of(arc).unwrap();
    assert!((h.sk().point(c).unwrap() - v(60.0, 40.0)).length() < 1e-6);
    all_good(&h);
}

#[test]
fn a_tangent_arc_continues_an_arc_and_turns_either_way() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.app
        .run(
            "sketch.arc",
            json!({"center": [60.0, 20.0], "start": [100.0, 20.0], "end": [60.0, 60.0]}),
        )
        .unwrap();
    h.tool(SketchTool::Arc(ArcMode::Tangent));
    // The arc ends at (60, 60) heading left: continue to the lower left.
    h.click(v(60.0, 60.0));
    assert!(h.app.sketch.tangent.is_some());
    let t = h.app.sketch.tangent.unwrap();
    assert!((t - v(-1.0, 0.0)).length() < 1e-9, "{t:?}");
    h.move_to(v(20.0, 20.0));
    h.click(v(20.0, 20.0));
    let n = count(&h, |e| matches!(e, Entity::Arc { .. }));
    assert_eq!(n, 2, "{:?}", h.app.sketch.notice);
    all_good(&h);
}

// ---------------------------------------------------------------------
// Curved slots
// ---------------------------------------------------------------------

#[test]
fn a_three_point_arc_slot_is_clicked_start_end_arc_and_width() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Slot(SlotMode::ThreePointArc));
    h.click(v(-40.0, 0.0));
    h.click(v(40.0, 0.0));
    h.move_to(v(0.0, 40.0));
    assert!(!h.app.sketch.draft.solid.is_empty(), "the arc is previewed");
    h.click(v(0.0, 40.0));
    assert_eq!(h.app.sketch.points.len(), 3);
    // The width stage: a box and the slot outline.
    h.move_to(v(0.0, 50.0));
    assert_eq!(box_ids(&h), vec![FieldId::Width]);
    h.type_digits("10");
    assert_eq!(h.app.sketch.boxes.fields[0].lock, Some(10.0));
    h.key(Key::Enter);
    let arcs = count(&h, |e| matches!(e, Entity::Arc { .. }));
    assert_eq!(
        arcs, 4,
        "outer, inner and two caps: {:?}",
        h.app.sketch.notice
    );
    assert_eq!(
        h.app
            .session
            .document
            .solved_sketch(h.sketch)
            .unwrap()
            .profiles
            .len(),
        1
    );
    assert!(
        h.kinds()
            .iter()
            .any(|k| matches!(k, ConstraintKind::Diameter(_, d) if (*d - 10.0).abs() < 1e-9)),
        "the width is a dimension: {:?}",
        h.kinds()
    );
    assert!(h.app.sketch.points.is_empty());
    all_good(&h);
}

#[test]
fn a_centre_point_arc_slot_turns_either_way() {
    let area_of = |points: [(f64, f64); 3]| {
        let mut h = Harness::new();
        h.app.sketch.options.snap_to_grid = false;
        h.tool(SketchTool::Slot(SlotMode::CenterPointArc));
        for p in points {
            h.click(v(p.0, p.1));
            h.move_to(v(p.0 + 1.0, p.1 + 1.0));
        }
        assert_eq!(h.app.sketch.points.len(), 3);
        h.move_to(v(0.0, 58.0));
        h.type_digits("10");
        h.key(Key::Enter);
        assert_eq!(
            count(&h, |e| matches!(e, Entity::Arc { .. })),
            4,
            "{:?}",
            h.app.sketch.notice
        );
        all_good(&h);
        h.app
            .session
            .document
            .solved_sketch(h.sketch)
            .unwrap()
            .profiles
            .iter()
            .map(|p| p.area)
            .sum::<f64>()
    };
    // The same quarter slot, drawn counter-clockwise and clockwise.
    let ccw = area_of([(0.0, 0.0), (50.0, 0.0), (0.0, 50.0)]);
    let cw = area_of([(0.0, 0.0), (0.0, 50.0), (50.0, 0.0)]);
    assert!((ccw - cw).abs() < 1e-3, "{ccw} {cw}");
    let expect = std::f64::consts::FRAC_PI_4 * (55.0f64.powi(2) - 45.0f64.powi(2))
        + std::f64::consts::PI * 25.0;
    assert!((ccw - expect).abs() / expect < 3e-3, "{ccw} {expect}");
}

// ---------------------------------------------------------------------
// Ellipse
// ---------------------------------------------------------------------

fn ellipses(h: &Harness) -> Vec<(EntityId, Vec2, Vec2, f64)> {
    h.sk()
        .entities
        .iter()
        .filter_map(|(id, e)| match e {
            Entity::Ellipse {
                center,
                major,
                minor,
            } => Some((
                *id,
                h.sk().point(*center).unwrap(),
                h.sk().point(*major).unwrap(),
                *minor,
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn an_ellipse_passes_through_the_third_click() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Ellipse);
    h.click(v(-20.0, 0.0));
    h.move_to(v(40.0, 0.0));
    assert_eq!(box_ids(&h), vec![FieldId::Major, FieldId::Angle]);
    h.click(v(40.0, 0.0));
    assert_eq!(h.app.sketch.points.len(), 2);
    // Through (10, 24): 30^2 radius along x... (x/60)^2 + (24/b)^2 = 1 with
    // x = 10 - (-20) = 30 from the centre... the centre is (-20, 0).
    h.move_to(v(10.0, 26.0));
    assert_eq!(box_ids(&h), vec![FieldId::Minor]);
    let (x, y) = (30.0f64, 26.0f64);
    let a = 60.0f64;
    let b = y / (1.0 - (x / a).powi(2)).sqrt();
    assert!(
        (live(&h, FieldId::Minor) - b).abs() < 0.05,
        "{} vs {b}",
        live(&h, FieldId::Minor)
    );
    h.click(v(10.0, 26.0));
    let es = ellipses(&h);
    assert_eq!(es.len(), 1, "{:?}", h.app.sketch.notice);
    assert!((es[0].3 - b).abs() < 0.05, "{} vs {b}", es[0].3);
    assert!((es[0].1 - v(-20.0, 0.0)).length() < 1e-3);
    assert!((es[0].2 - v(40.0, 0.0)).length() < 1e-3);
    assert!(h.kinds().contains(&ConstraintKind::Horizontal(es[0].0)));
    all_good(&h);
    assert!(h.app.sketch.points.is_empty());
}

#[test]
fn a_locked_minor_radius_replaces_the_third_click() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Ellipse);
    h.click(v(0.0, 0.0));
    h.move_to(v(30.0, 40.0));
    // The first stage takes the major radius and the direction.
    h.type_digits("50");
    assert_eq!(h.app.sketch.boxes.fields[0].lock, Some(50.0));
    h.key(Key::Enter);
    assert_eq!(
        h.app.sketch.points.len(),
        2,
        "Enter placed the major axis end"
    );
    let major = h.app.sketch.points[1];
    assert!(close(major, v(30.0, 40.0)), "{major:?}");
    h.move_to(v(0.0, 25.0));
    h.type_digits("18");
    h.key(Key::Enter);
    let es = ellipses(&h);
    assert_eq!(es.len(), 1, "{:?}", h.app.sketch.notice);
    assert!((es[0].3 - 18.0).abs() < 1e-9);
    let kinds = h.kinds();
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Radius(e, d) if *e == es[0].0 && (*d - 18.0).abs() < 1e-9)),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Distance(_, _, d) if (*d - 50.0).abs() < 1e-9)),
        "the major radius is a dimension: {kinds:?}"
    );
    // A tilted axis gets no horizontal or vertical constraint.
    assert!(!kinds.contains(&ConstraintKind::Horizontal(es[0].0)));
    all_good(&h);
}

#[test]
fn an_ellipse_through_a_point_beyond_its_axis_waits_for_a_better_one() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Ellipse);
    h.click(v(0.0, 0.0));
    h.click(v(40.0, 0.0));
    // Beyond the end of the major axis no ellipse passes through the point.
    h.move_to(v(60.0, 20.0));
    assert!(h.app.sketch.draft.spec.is_none());
    assert!(h.app.sketch.draft.note.is_some());
    assert!(h.app.status.contains("minor radius"), "{}", h.app.status);
    h.click(v(60.0, 20.0));
    assert!(ellipses(&h).is_empty());
    assert_eq!(h.app.sketch.points.len(), 2, "still waiting for the point");
    // On the axis neither.
    h.move_to(v(20.0, 0.0));
    assert!(h.app.sketch.draft.spec.is_none());
    h.move_to(v(20.0, 15.0));
    assert!(h.app.sketch.draft.spec.is_some());
    assert!(h.app.sketch.draft.note.is_none());
}

#[test]
fn a_tangent_circle_is_construction_geometry_when_the_switch_is_on() {
    let mut h = Harness::new();
    line(&mut h, (20.0, 20.0), (120.0, 20.0));
    line(&mut h, (20.0, 20.0), (20.0, 120.0));
    h.app.sketch.construction = true;
    h.tool(SketchTool::Circle(CircleMode::TwoTangent));
    h.click(v(80.0, 20.0));
    h.click(v(20.0, 80.0));
    h.move_to(v(50.0, 50.0));
    h.click(v(50.0, 50.0));
    let cs = circles(&h);
    assert_eq!(cs.len(), 1);
    assert!(h.sk().is_construction(cs[0].0));
}

#![allow(clippy::field_reassign_with_default)]

mod audit_create;
mod audit_modify_constrain;
mod blend;
mod centerline;
mod clipboard_tests;
mod creation;
mod dimension_tests;
mod display_options;
mod filters;
mod flows;
mod handles;
mod harness;
mod import_perf;
mod line_tools;
mod menu_tests;
mod modify_tools;
mod move_copy;
mod parity_constrain;
mod parity_create;
mod parity_snap;
mod perf_create;
mod previews;
mod profile_tint;
mod projection;
mod select;
mod spline_shape;
mod stress;
mod text_pick;

use super::*;
use crate::sketch_snap::AlignRef;
use crate::sketch_tools::FieldId;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

#[test]
fn tools_reset_in_progress_input() {
    let mut s = SketchState::default();
    s.points.push(v(1.0, 2.0));
    s.snapped.push(Snap::free(v(1.0, 2.0)));
    s.chain_point = Some(EntityId(3));
    s.dim_first = Some(EntityId(4));
    assert!(s.in_progress());
    s.set_tool(SketchTool::Circle(CircleMode::ThreePoint));
    assert!(!s.in_progress());
    assert!(s.points.is_empty() && s.snapped.is_empty());
    assert!(s.chain_point.is_none() && s.dim_first.is_none());
    // The mode is remembered for the family.
    s.activate(SketchTool::Circle(CircleMode::CenterDiameter));
    assert_eq!(s.tool, SketchTool::Circle(CircleMode::ThreePoint));
    s.activate(SketchTool::Rectangle(RectangleMode::TwoPoint));
    assert_eq!(s.tool, SketchTool::Rectangle(RectangleMode::TwoPoint));
    s.set_tool(SketchTool::Rectangle(RectangleMode::Center));
    s.activate(SketchTool::Line(LineMode::TwoPoint));
    s.activate(SketchTool::Rectangle(RectangleMode::TwoPoint));
    assert_eq!(s.tool, SketchTool::Rectangle(RectangleMode::Center));
}

#[test]
fn cancelling_the_entity_keeps_the_tool_and_says_whether_there_was_one() {
    let mut s = SketchState::default();
    s.set_tool(SketchTool::Line(LineMode::TwoPoint));
    s.points.push(v(0.0, 0.0));
    s.snapped.push(Snap::free(v(0.0, 0.0)));
    assert!(s.cancel_entity());
    assert_eq!(s.tool, SketchTool::Line(LineMode::TwoPoint));
    assert!(!s.cancel_entity());
}

#[test]
fn cancel_drops_value_boxes_and_locks() {
    let mut s = SketchState::default();
    s.set_tool(SketchTool::Rectangle(RectangleMode::ThreePoint));
    s.points.push(v(0.0, 0.0));
    s.snapped.push(Snap::free(v(0.0, 0.0)));
    s.boxes.banked.push(sketch_tools::Lock {
        field: FieldId::Width,
        value: 5.0,
        text: "5".into(),
    });
    s.sweep_last = 2.0;
    s.tangent = Some(v(1.0, 0.0));
    s.cancel_entity();
    assert!(s.boxes.banked.is_empty() && s.sweep_last == 0.0 && s.tangent.is_none());
}

#[test]
fn reset_keeps_the_palette_options() {
    let mut s = SketchState::default();
    s.options.show_grid = false;
    s.options.snap_to_grid = false;
    s.polygon_sides = 8;
    s.set_tool(SketchTool::Slot(SlotMode::Overall));
    s.points.push(v(1.0, 1.0));
    s.reset();
    assert!(!s.options.show_grid && !s.options.snap_to_grid);
    assert_eq!(s.polygon_sides, 8);
    assert!(s.points.is_empty() && s.tool == SketchTool::Select);
    // The remembered slot mode survives for the next sketch.
    s.activate(SketchTool::Slot(SlotMode::CenterToCenter));
    assert_eq!(s.tool, SketchTool::Slot(SlotMode::Overall));
}

#[test]
fn defaults_follow_the_specification() {
    let o = SketchOptions::default();
    assert!(o.show_grid && o.snap_to_grid && o.show_points);
    assert!(o.show_dimensions && o.show_constraints && o.show_profile);
    let s = SketchState::default();
    assert_eq!(s.polygon_sides, 6);
    assert!(!s.construction && s.tool == SketchTool::Select);
}

#[test]
fn stale_entity_references_are_dropped() {
    let mut sk = Sketch::new();
    let p = sk.add_point(v(0.0, 0.0));
    let line = sk.add_line(v(0.0, 0.0), v(5.0, 0.0));
    let mut s = SketchState::default();
    s.chain_point = Some(p);
    s.dim_first = Some(EntityId(99));
    s.curves = vec![line, EntityId(98)];
    let mut snap = Snap::free(v(1.0, 1.0));
    snap.kind = Some(SnapKind::Point);
    snap.point = Some(EntityId(77));
    let mut good = Snap::free(v(2.0, 2.0));
    good.kind = Some(SnapKind::Point);
    good.point = Some(p);
    let mut aligned = Snap::free(v(3.0, 3.0));
    aligned.align_h = Some(AlignRef::Point(EntityId(66)));
    s.points = vec![v(1.0, 1.0), v(2.0, 2.0), v(3.0, 3.0)];
    s.snapped = vec![snap, good.clone(), aligned];
    s.sanitize(&sk);
    assert_eq!(s.chain_point, Some(p));
    assert_eq!(s.dim_first, None);
    assert_eq!(s.curves, vec![line]);
    assert_eq!(s.snapped[0], Snap::free(v(1.0, 1.0)));
    assert_eq!(s.snapped[1], good);
    assert_eq!(s.snapped[2], Snap::free(v(3.0, 3.0)));
    // A removed chain point ends the chain, and its start goes with it.
    sk.remove_entity(p);
    s.sanitize(&sk);
    assert_eq!(s.chain_point, None);
    assert!(s.points.is_empty() && s.snapped.is_empty());
    // Snaps and points stay the same length.
    s.points = vec![v(1.0, 1.0), v(2.0, 2.0)];
    s.snapped.clear();
    s.sanitize(&sk);
    assert_eq!(s.snapped.len(), s.points.len());
    assert_eq!(s.snapped[1], Snap::free(v(2.0, 2.0)));
}

#[test]
fn undoing_a_chain_segment_resumes_the_chain_where_the_one_before_ended() {
    let mut sk = Sketch::new();
    let l1 = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let (_, b) = sk.endpoints(l1).unwrap();
    let l2 = sk.add_line(v(10.0, 0.0), v(10.0, 10.0));
    let (_, c) = sk.endpoints(l2).unwrap();
    let mut s = SketchState::default();
    s.set_tool(SketchTool::Line(LineMode::TwoPoint));
    s.chain_point = Some(c);
    s.chain_trail = vec![b];
    s.points = vec![v(10.0, 10.0)];
    s.snapped = vec![Snap::free(v(10.0, 10.0))];
    s.sanitize(&sk);
    assert_eq!(s.chain_point, Some(c), "nothing changed");
    // The last segment is undone: the chain resumes at the end of the one
    // before it, with the rubber band starting there.
    sk.remove_entity(l2);
    s.sanitize(&sk);
    assert_eq!(s.chain_point, Some(b));
    assert_eq!(s.points, vec![v(10.0, 0.0)]);
    assert_eq!(s.snapped, vec![Snap::free(v(10.0, 0.0))]);
    assert!(s.chain_trail.is_empty());
    // The first segment goes: nothing is left of the chain.
    sk.remove_entity(l1);
    s.sanitize(&sk);
    assert!(s.chain_point.is_none() && !s.in_progress());
    assert!(s.points.is_empty() && s.snapped.is_empty());
    // Several undone segments at once skip to the last one that is left.
    let l1 = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let (_, b) = sk.endpoints(l1).unwrap();
    s.chain_point = Some(EntityId(900));
    s.chain_trail = vec![b, EntityId(800)];
    s.points = vec![v(50.0, 0.0)];
    s.snapped = vec![Snap::free(v(50.0, 0.0))];
    s.sanitize(&sk);
    assert_eq!(s.chain_point, Some(b));
    assert_eq!(s.points, vec![v(10.0, 0.0)]);
}

#[test]
fn the_last_mode_of_each_family_is_remembered_across_sketches() {
    let mut s = SketchState::default();
    s.set_tool(SketchTool::Circle(CircleMode::ThreePoint));
    s.set_tool(SketchTool::Circle(CircleMode::TwoTangent));
    assert_eq!(s.tool, SketchTool::Circle(CircleMode::TwoTangent));
    // The tangent modes have their commands, so they are remembered like
    // the others (a mode without a command never is, see sketch_tools).
    s.activate(SketchTool::Circle(CircleMode::CenterDiameter));
    assert_eq!(
        s.tool,
        SketchTool::Circle(CircleMode::TwoTangent),
        "the shortcut brings back the last mode"
    );
    // Also after the sketch ends (the memory outlives a sketch).
    s.set_tool(SketchTool::Arc(ArcMode::Tangent));
    s.set_tool(SketchTool::Slot(SlotMode::CenterPointArc));
    s.reset();
    s.activate(SketchTool::Arc(ArcMode::ThreePoint));
    assert_eq!(s.tool, SketchTool::Arc(ArcMode::Tangent));
    s.activate(SketchTool::Slot(SlotMode::CenterToCenter));
    assert_eq!(s.tool, SketchTool::Slot(SlotMode::CenterPointArc));
    s.activate(SketchTool::Circle(CircleMode::CenterDiameter));
    assert_eq!(s.tool, SketchTool::Circle(CircleMode::TwoTangent));
}

#[test]
fn horizontal_inference_reference_per_tool() {
    let a = [v(1.0, 1.0)];
    let chain = [v(1.0, 1.0), v(5.0, 5.0)];
    assert_eq!(
        hv_reference(SketchTool::Line(LineMode::TwoPoint), &a),
        Some(v(1.0, 1.0))
    );
    assert_eq!(
        hv_reference(SketchTool::Line(LineMode::TwoPoint), &chain),
        Some(v(5.0, 5.0))
    );
    assert_eq!(
        hv_reference(SketchTool::Line(LineMode::TwoPoint), &[]),
        None
    );
    assert_eq!(
        hv_reference(SketchTool::Rectangle(RectangleMode::ThreePoint), &a),
        Some(v(1.0, 1.0))
    );
    assert_eq!(
        hv_reference(SketchTool::Rectangle(RectangleMode::ThreePoint), &chain),
        None
    );
    assert_eq!(
        hv_reference(SketchTool::Slot(SlotMode::Overall), &a),
        Some(v(1.0, 1.0))
    );
    assert_eq!(
        hv_reference(SketchTool::Circle(CircleMode::CenterDiameter), &a),
        None
    );
    assert_eq!(
        hv_reference(SketchTool::Spline(SplineMode::FitPoint), &a),
        None
    );
}

#[test]
fn glyphs_stack_around_an_entity() {
    let offs: Vec<f32> = (0..5).map(stack_offset).collect();
    assert_eq!(offs, vec![0.0, 1.0, -1.0, 2.0, -2.0]);
}

#[test]
fn status_reports_the_stage_and_the_snap() {
    let mut s = SketchState::default();
    s.set_tool(SketchTool::Rectangle(RectangleMode::TwoPoint));
    assert_eq!(s.status(), "Step 1/2: Click the first corner");
    s.points.push(v(0.0, 0.0));
    s.snapped.push(Snap::free(v(0.0, 0.0)));
    let mut snap = Snap::free(v(1.0, 1.0));
    snap.kind = Some(SnapKind::Midpoint);
    s.cursor = Some(snap);
    assert_eq!(
        s.status(),
        "Step 2/2: Click the opposite corner \u{b7} Midpoint"
    );
    s.construction = true;
    assert!(s.status().ends_with("construction"));
    // Tools that pick curves report the step they keep count of.
    s.set_tool(SketchTool::Circle(CircleMode::TwoTangent));
    s.curves.push(EntityId(1));
    s.modify.stage = 1;
    assert_eq!(s.placed(), 1);
    assert_eq!(s.status(), "Step 2/3: Click the second line");
    // Every tool has its command, so none carries a "needs ..." note.
    for t in [SketchTool::Chamfer, SketchTool::Scale, SketchTool::Move] {
        s.set_tool(t);
        assert!(!s.status().contains("needs "), "{}", s.status());
    }
    // A note on the draft (why the shape cannot be made) is appended.
    s.set_tool(SketchTool::Fillet);
    s.draft.note = Some("the radius is too large".into());
    assert!(s.status().ends_with("the radius is too large"));
}

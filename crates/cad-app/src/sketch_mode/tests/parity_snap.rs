//! Tests of snapping and inference: the acceptance statements of
//! `docs/behaviour/sketch.md` §11.3 and §11.4 about snaps and
//! inferred constraints (MECH-06 to MECH-10, LINE-07, LINE-08), named after
//! the statement and driven through the real UI path on the headless
//! application. ARC-04 is in `parity_create.rs`.

use super::harness::*;
use crate::sketch_mode::SketchTool;
use crate::sketch_snap::{Axis, SnapKind};
use crate::sketch_tools::LineMode;
use cad_sketch::{ConstraintKind, EntityId};
use egui::{Key, Modifiers};
use serde_json::json;

const LINE: SketchTool = SketchTool::Line(LineMode::TwoPoint);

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

/// The harness with Snap to Grid off: the test camera's grid (10 mm) would
/// move the free clicks.
fn harness() -> Harness {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h
}

fn cursor_kind(h: &Harness) -> Option<SnapKind> {
    h.app.sketch.cursor.as_ref().and_then(|c| c.kind)
}

/// The point made last (the projected origin left out).
fn newest_point(h: &Harness) -> EntityId {
    h.sk()
        .points()
        .map(|(id, _)| id)
        .filter(|id| !h.sk().is_reference(*id))
        .max()
        .expect("a point")
}

/// The lines made after `before` (their ids are larger).
fn new_lines(h: &Harness, before: EntityId) -> Vec<(EntityId, cad_math::Vec2, cad_math::Vec2)> {
    h.lines().into_iter().filter(|l| l.0 > before).collect()
}

#[test]
fn mech_06_a_midpoint_snap_shows_its_glyph_and_makes_a_midpoint_constraint() {
    let mut h = harness();
    let l = line(&mut h, (0.0, 40.0), (40.0, 40.0));
    h.tool(LINE);
    h.move_to(v(20.2, 40.3));
    assert_eq!(cursor_kind(&h), Some(SnapKind::Midpoint));
    assert!(close(
        h.app.sketch.cursor.as_ref().unwrap().pos,
        v(20.0, 40.0)
    ));
    h.click(v(20.2, 40.3));
    h.click(v(20.0, 70.0));
    let made = new_lines(&h, l);
    assert_eq!(made.len(), 1);
    let start = h.sk().endpoints(made[0].0).unwrap().0;
    assert!(
        h.kinds().contains(&ConstraintKind::Midpoint(start, l)),
        "{:?}",
        h.kinds()
    );
}

#[test]
fn mech_07_the_centre_of_a_circle_is_a_snap_target() {
    let mut h = harness();
    let r = h
        .app
        .run("sketch.circle", json!({"center": [30, 30], "radius": 10}))
        .unwrap();
    let circle = EntityId(r["entities"][0].as_u64().unwrap() as u32);
    let centre = h.sk().center_of(circle).unwrap();
    h.tool(SketchTool::Point);
    h.move_to(v(30.3, 29.8));
    assert_eq!(cursor_kind(&h), Some(SnapKind::Center));
    let before = h.sk().points().count();
    h.click(v(30.3, 29.8));
    // The new point is joined to the centre (a coincident constraint).
    let after = h.sk().points().count();
    assert_eq!(after, before + 1);
    let point = newest_point(&h);
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Coincident(point, centre))
            || h.kinds()
                .contains(&ConstraintKind::Coincident(centre, point)),
        "{:?}",
        h.kinds()
    );
    assert!(close(h.sk().point(point).unwrap(), v(30.0, 30.0)));
}

#[test]
fn mech_08_a_pick_on_a_curve_puts_the_point_on_it_without_splitting_it() {
    let mut h = harness();
    let l = line(&mut h, (0.0, 40.0), (40.0, 40.0));
    h.tool(SketchTool::Point);
    h.move_to(v(8.3, 40.2));
    assert_eq!(cursor_kind(&h), Some(SnapKind::OnCurve));
    h.click(v(8.3, 40.2));
    let point = newest_point(&h);
    assert!(h.kinds().contains(&ConstraintKind::PointOnCurve(point, l)));
    let p = h.sk().point(point).unwrap();
    assert!(
        (p.y - 40.0).abs() < 1e-9 && (p.x - 8.3).abs() < 1e-3,
        "{p:?}"
    );
    // Still one line.
    assert_eq!(h.lines().len(), 1);
}

#[test]
fn mech_09_ctrl_places_the_raw_cursor_with_no_snap_and_no_constraint() {
    let mut h = harness();
    let l = line(&mut h, (0.0, 40.0), (40.0, 40.0));
    let constraints = h.sk().constraints.len();
    h.tool(SketchTool::Point);
    // Near the line's end point: without Ctrl it would snap there.
    h.click_with(v(40.2, 40.3), Modifiers::COMMAND);
    let point = newest_point(&h);
    let p = h.sk().point(point).unwrap();
    assert!(close(p, v(40.2, 40.3)), "{p:?}");
    assert_eq!(h.sk().constraints.len(), constraints);
    let _ = l;
}

#[test]
fn mech_10_shift_snaps_to_the_midpoint_of_the_hovered_line() {
    let mut h = harness();
    let l = line(&mut h, (0.0, 40.0), (40.0, 40.0));
    h.tool(SketchTool::Point);
    // Far from the midpoint, on the line.
    h.click_with(v(6.0, 40.2), Modifiers::SHIFT);
    let point = newest_point(&h);
    assert!(close(h.sk().point(point).unwrap(), v(20.0, 40.0)));
    assert!(h.kinds().contains(&ConstraintKind::Midpoint(point, l)));
}

#[test]
fn line_07_horizontal_and_vertical_inference_show_their_glyph_and_constrain() {
    let mut h = harness();
    h.tool(LINE);
    h.click(v(10.0, 10.0));
    h.move_to(v(50.0, 10.3));
    let c = h.app.sketch.cursor.clone().unwrap();
    assert_eq!(c.hv, Some(Axis::Horizontal));
    assert!((c.pos.y - h.app.sketch.points[0].y).abs() < 1e-9);
    h.click(v(50.0, 10.3));
    let (first, ..) = h.lines()[0];
    assert!(h.kinds().contains(&ConstraintKind::Horizontal(first)));
    // The chain goes on: straight up is vertical.
    h.move_to(v(50.3, 45.0));
    assert_eq!(
        h.app.sketch.cursor.as_ref().unwrap().hv,
        Some(Axis::Vertical)
    );
    h.click(v(50.3, 45.0));
    let second = h.lines().into_iter().map(|l| l.0).max().unwrap();
    assert!(h.kinds().contains(&ConstraintKind::Vertical(second)));
    h.key(Key::Escape);
}

#[test]
fn line_08_a_chained_segment_at_a_right_angle_is_perpendicular() {
    let mut h = harness();
    h.tool(LINE);
    // A first segment at 30°, then one at 120° (a right angle).
    let a = v(10.0, 10.0);
    let b = a + v(30f64.to_radians().cos(), 30f64.to_radians().sin()) * 30.0;
    let c = b + v(120f64.to_radians().cos(), 120f64.to_radians().sin()) * 20.0;
    h.click(a);
    h.click(b);
    h.move_to(c + v(0.2, -0.1));
    assert!(
        matches!(
            h.app.sketch.cursor.as_ref().unwrap().hv,
            Some(Axis::Perpendicular(_))
        ),
        "{:?}",
        h.app.sketch.cursor
    );
    h.click(c + v(0.2, -0.1));
    let lines = h.lines();
    assert_eq!(lines.len(), 2);
    let (l1, l2) = (lines[0].0, lines[1].0);
    assert!(
        h.kinds().contains(&ConstraintKind::Perpendicular(l1, l2)),
        "{:?}",
        h.kinds()
    );
    h.key(Key::Escape);
}

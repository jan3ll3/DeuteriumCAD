//! The Line tool's chain rules, the Check icon, the press-drag tangent arc,
//! the Midpoint Line and the Control Point Spline.

use super::harness::*;
use crate::sketch_mode::SketchTool;
use crate::sketch_tools::{
    DEFAULT_CONTROL_DEGREE, FieldId, LineMode, ResolveCtx, Shape, SplineMode, resolve,
};
use cad_math::Vec2;
use cad_sketch::{ConstraintKind, Entity, EntityId, SolveStatus};
use egui::{Event, Key};
use serde_json::json;

const LINE: SketchTool = SketchTool::Line(LineMode::TwoPoint);
const MIDPOINT: SketchTool = SketchTool::Line(LineMode::Midpoint);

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

fn arcs(h: &Harness) -> Vec<EntityId> {
    h.sk()
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, Entity::Arc { .. }))
        .map(|(id, _)| *id)
        .collect()
}

fn splines(h: &Harness) -> Vec<(EntityId, usize, bool)> {
    h.sk()
        .entities
        .iter()
        .filter_map(|(id, e)| match e {
            Entity::Spline { degree, fit, .. } => Some((*id, *degree, *fit)),
            _ => None,
        })
        .collect()
}

fn profiles(h: &Harness) -> usize {
    h.app
        .session
        .document
        .solved_sketch(h.sketch)
        .unwrap()
        .profiles
        .len()
}

fn solved_ok(h: &Harness) -> bool {
    h.app
        .session
        .document
        .solved_sketch(h.sketch)
        .unwrap()
        .solve
        .status
        == SolveStatus::Ok
}

// ---------------------------------------------------------------------
// Chains
// ---------------------------------------------------------------------

#[test]
fn a_chain_closes_only_on_its_own_start_point() {
    let mut h = Harness::new();
    h.tool(LINE);
    h.click(v(20.0, 20.0));
    h.click(v(80.0, 20.0));
    h.click(v(80.0, 60.0));
    assert_eq!(h.lines().len(), 2);
    assert!(h.app.sketch.chain_point.is_some() && h.app.sketch.chain_start.is_some());
    // The start again: the loop closes on the shared point, the chain is
    // over and the tool waits for the next one.
    h.click(v(20.0, 20.0));
    assert_eq!(h.lines().len(), 3);
    assert!(h.app.sketch.chain_point.is_none() && h.app.sketch.chain_start.is_none());
    assert!(h.app.sketch.points.is_empty());
    assert_eq!(h.app.sketch.tool, LINE);
    assert_eq!(profiles(&h), 1, "the triangle bounds a profile");
    // The last line ends on the first one's start point.
    let lines = h.lines();
    let start = h.sk().endpoints(lines[0].0).unwrap().0;
    let end = h.sk().endpoints(lines[2].0).unwrap().1;
    assert!(
        h.kinds().contains(&ConstraintKind::Coincident(end, start)),
        "{:?}",
        h.kinds()
    );
    // A new chain starts afresh: clicking the old start now begins one.
    h.click(v(20.0, 20.0));
    assert_eq!(h.app.sketch.points.len(), 1);
    assert!(h.app.sketch.chain_point.is_none(), "no segment yet");
}

#[test]
fn clicking_other_existing_points_continues_the_chain_through_them() {
    let mut h = Harness::new();
    let old = line(&mut h, (100.0, 20.0), (140.0, 20.0));
    let (old_start, old_end) = h.sk().endpoints(old).unwrap();
    h.tool(LINE);
    h.click(v(20.0, 60.0));
    // Onto the start of the old line: the chain does not end here.
    h.click(v(100.0, 20.0));
    assert!(h.app.sketch.chain_point.is_some(), "the chain goes on");
    assert_eq!(h.app.sketch.points.len(), 1);
    assert!(close(h.app.sketch.points[0], v(100.0, 20.0)));
    let lines = h.lines();
    assert_eq!(lines.len(), 2);
    let new_end = h.sk().endpoints(lines[1].0).unwrap().1;
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Coincident(new_end, old_start)),
        "{:?}",
        h.kinds()
    );
    // And on through the other end of the old line, and past it.
    h.click(v(140.0, 20.0));
    assert!(h.app.sketch.chain_point.is_some());
    h.click(v(160.0, 60.0));
    assert_eq!(h.lines().len(), 4);
    let third = h.lines()[2];
    let third_end = h.sk().endpoints(third.0).unwrap().1;
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Coincident(third_end, old_end))
    );
    assert!(h.app.sketch.chain_point.is_some());
    // The chain still ends on its own start point, however far away.
    h.click(v(20.0, 60.0));
    assert!(h.app.sketch.chain_point.is_none());
    assert_eq!(h.lines().len(), 5);
}

#[test]
fn a_chain_started_on_an_existing_point_closes_on_either_point_there() {
    let mut h = Harness::new();
    let old = line(&mut h, (20.0, 20.0), (60.0, 20.0));
    h.tool(LINE);
    h.click(v(20.0, 20.0));
    h.click(v(20.0, 60.0));
    h.click(v(60.0, 60.0));
    assert!(h.app.sketch.chain_point.is_some());
    h.click(v(20.0, 20.0));
    assert!(
        h.app.sketch.chain_point.is_none(),
        "the old line's end is the chain's start"
    );
    assert_eq!(h.lines().len(), 4, "{old:?}");
}

#[test]
fn enter_ends_the_tool_and_a_double_click_or_the_check_icon_ends_a_chain() {
    // Enter ends the chain and the tool (the segment stays).
    let mut h = Harness::new();
    h.tool(LINE);
    h.click(v(20.0, 20.0));
    h.click(v(80.0, 20.0));
    h.key(Key::Enter);
    assert!(h.app.sketch.chain_point.is_none() && h.app.sketch.points.is_empty());
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert_eq!(h.lines().len(), 1);
    h.tool(LINE);
    // The icon: it appears with the first segment, next to the last point.
    assert!(h.app.sketch.check_icon.is_none());
    h.click(v(20.0, 60.0));
    h.frame(vec![]);
    assert!(
        h.app.sketch.check_icon.is_none(),
        "nothing to end before a segment exists"
    );
    h.click(v(80.0, 60.0));
    h.frame(vec![]);
    let icon = h.app.sketch.check_icon.expect("the Check icon");
    let last = h.pos(v(80.0, 60.0));
    let d = icon.center().distance(last);
    assert!(d > 8.0 && d < 60.0, "next to the last point: {d}");
    assert!(h.rect.contains_rect(icon));
    // Clicking it ends the chain without a new segment; the tool stays.
    let lines = h.lines().len();
    h.move_to(v(95.0, 60.0));
    h.click_px(icon.center());
    assert_eq!(h.lines().len(), lines, "the click made no segment");
    assert!(h.app.sketch.chain_point.is_none() && h.app.sketch.points.is_empty());
    assert_eq!(h.app.sketch.tool, LINE);
    h.frame(vec![]);
    assert!(h.app.sketch.check_icon.is_none(), "the icon went with it");
    // A double-click ends a chain too (the first click places the segment).
    h.click(v(100.0, 20.0));
    h.click(v(140.0, 20.0));
    let p = h.pos(v(140.0, 60.0));
    h.frame(vec![Event::PointerMoved(p)]);
    h.button(p, true);
    h.button(p, false);
    h.button(p, true);
    h.button(p, false);
    assert!(h.app.sketch.chain_point.is_none() && h.app.sketch.points.is_empty());
}

#[test]
fn the_check_icon_is_for_chains_and_splines_in_progress_only() {
    let mut h = Harness::new();
    for tool in [
        SketchTool::Rectangle(Default::default()),
        SketchTool::Circle(Default::default()),
        MIDPOINT,
        SketchTool::Polygon(Default::default()),
        SketchTool::Select,
    ] {
        h.tool(tool);
        h.click(v(20.0, 20.0));
        h.click(v(60.0, 20.0));
        h.frame(vec![]);
        assert!(h.app.sketch.check_icon.is_none(), "{tool:?}");
        h.key(Key::Escape);
        h.key(Key::Escape);
    }
    // A spline shows it from its second point.
    h.tool(SketchTool::Spline(SplineMode::FitPoint));
    h.click(v(20.0, 20.0));
    h.frame(vec![]);
    assert!(h.app.sketch.check_icon.is_none());
    h.click(v(40.0, 50.0));
    h.frame(vec![]);
    assert!(h.app.sketch.check_icon.is_some());
}

#[test]
fn the_check_icon_finishes_a_spline_and_the_tool_stays() {
    for mode in [SplineMode::FitPoint, SplineMode::ControlPoint] {
        let mut h = Harness::new();
        h.tool(SketchTool::Spline(mode));
        h.click(v(20.0, 20.0));
        h.click(v(40.0, 60.0));
        h.click(v(60.0, 20.0));
        h.frame(vec![]);
        let icon = h.app.sketch.check_icon.expect("the Check icon");
        assert!(splines(&h).is_empty());
        h.click_px(icon.center());
        let made = splines(&h);
        assert_eq!(made.len(), 1, "{mode:?}");
        assert_eq!(made[0].2, mode == SplineMode::FitPoint, "{mode:?}");
        assert!(h.app.sketch.points.is_empty());
        assert_eq!(h.app.sketch.tool, SketchTool::Spline(mode));
        // The next spline can start right away.
        h.click(v(80.0, 20.0));
        assert_eq!(h.app.sketch.points.len(), 1);
    }
}

// ---------------------------------------------------------------------
// The tangent arc dragged out of the end of a chain
// ---------------------------------------------------------------------

#[test]
fn dragging_from_the_last_point_draws_a_tangent_arc_and_the_chain_goes_on() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(LINE);
    h.click(v(20.0, 20.0));
    h.click(v(60.0, 20.0));
    let first = h.lines()[0].0;
    // Press on the last point and pull up and to the right.
    let start = h.pos(v(60.0, 20.0));
    let end = h.pos(v(90.0, 50.0));
    h.frame(vec![Event::PointerMoved(start)]);
    h.button(start, true);
    for i in 1..=4 {
        let t = i as f32 / 4.0;
        h.frame(vec![Event::PointerMoved(start + (end - start) * t)]);
    }
    assert!(h.app.sketch.arc_drag.is_some());
    assert!(
        h.app
            .sketch
            .draft
            .solid
            .iter()
            .any(|s| matches!(s, Shape::Arc { .. })),
        "the arc follows the pointer: {:?}",
        h.app.sketch.draft.solid
    );
    assert!(
        h.app.sketch.draft.fields.is_empty(),
        "no boxes while dragging"
    );
    assert!(arcs(&h).is_empty(), "nothing is made before the release");
    h.button(end, false);
    h.frame(vec![]);
    // An arc tangent to the line, starting on its end.
    let made = arcs(&h);
    assert_eq!(made.len(), 1);
    let arc = made[0];
    let kinds = h.kinds();
    assert!(
        kinds.contains(&ConstraintKind::Tangent(first, arc)),
        "{kinds:?}"
    );
    let line_end = h.sk().endpoints(first).unwrap().1;
    let (a_start, a_end) = h.sk().endpoints(arc).unwrap();
    assert!(
        kinds.contains(&ConstraintKind::Coincident(line_end, a_start))
            || kinds.contains(&ConstraintKind::Coincident(a_start, line_end))
            || kinds.contains(&ConstraintKind::Coincident(a_end, line_end))
            || kinds.contains(&ConstraintKind::Coincident(line_end, a_end)),
        "{kinds:?}"
    );
    assert!(solved_ok(&h));
    // It ends where the pointer was released and bends upwards (the centre
    // is above the line).
    let center = h.sk().point(h.sk().center_of(arc).unwrap()).unwrap();
    assert!(center.y > 20.0, "{center:?}");
    let ends = [a_start, a_end].map(|p| h.sk().point(p).unwrap());
    assert!(
        ends.iter().any(|p| close(*p, h.uv(end))),
        "{ends:?} vs {:?}",
        h.uv(end)
    );
    // The chain goes on from the free end of the arc, and straight segments
    // follow.
    assert!(h.app.sketch.arc_drag.is_none());
    assert!(h.app.sketch.chain_point.is_some());
    assert_eq!(h.app.sketch.points.len(), 1);
    assert!(close(h.app.sketch.points[0], h.uv(end)));
    assert_eq!(h.app.sketch.tool, LINE);
    h.click(v(130.0, 60.0));
    assert_eq!(h.lines().len(), 2);
    assert_eq!(arcs(&h).len(), 1);
    let chain_end = h.app.sketch.points[0];
    assert!(close(chain_end, v(130.0, 60.0)));
    // One undo takes the segment back, one more the arc.
    h.ctrl(Key::Z);
    assert_eq!(h.lines().len(), 1);
    assert_eq!(arcs(&h).len(), 1);
    h.ctrl(Key::Z);
    assert!(arcs(&h).is_empty());
    assert_eq!(h.lines().len(), 1);
}

#[test]
fn the_arc_flips_to_the_other_side_of_the_line() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(LINE);
    h.click(v(20.0, 20.0));
    h.click(v(60.0, 20.0));
    let start = h.pos(v(60.0, 20.0));
    h.drag_px(start, h.pos(v(90.0, -10.0)));
    let arc = arcs(&h)[0];
    let center = h.sk().point(h.sk().center_of(arc).unwrap()).unwrap();
    assert!(center.y < 20.0, "bends downwards: {center:?}");
    assert!(solved_ok(&h));
}

#[test]
fn an_arc_dragged_onto_the_start_of_the_chain_closes_the_loop() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(LINE);
    h.click(v(20.0, 20.0));
    h.click(v(60.0, 20.0));
    h.click(v(60.0, 60.0));
    // From the top, going up: the circle of radius 40 about (20, 60) goes
    // through the start of the chain (a quarter turn short of a full one).
    let start = h.pos(v(60.0, 60.0));
    let path: Vec<_> = [
        v(60.0, 60.0),
        v(62.0, 75.0),
        v(40.0, 98.0),
        v(10.0, 95.0),
        v(-15.0, 70.0),
        v(-16.0, 40.0),
        v(0.0, 25.0),
        v(20.0, 20.0),
    ]
    .iter()
    .map(|p| h.pos(*p))
    .collect();
    assert_eq!(path[0], start);
    h.drag_path(&path);
    assert_eq!(arcs(&h).len(), 1, "{:?}", h.app.sketch.notice);
    assert!(h.app.sketch.chain_point.is_none(), "the loop closed");
    assert!(h.app.sketch.points.is_empty());
    assert_eq!(profiles(&h), 1);
    assert!(solved_ok(&h));
    assert_eq!(h.app.sketch.tool, LINE);
}

#[test]
fn a_drag_that_does_not_start_on_the_last_point_makes_no_arc() {
    let mut h = Harness::new();
    h.tool(LINE);
    h.click(v(20.0, 20.0));
    h.click(v(60.0, 20.0));
    let before = h.sk().entities.len();
    h.drag(v(100.0, 80.0), v(130.0, 100.0));
    assert!(arcs(&h).is_empty());
    assert_eq!(h.sk().entities.len(), before);
    assert!(h.app.sketch.chain_point.is_some(), "the chain is untouched");
    assert!(h.app.sketch.arc_drag.is_none());
    // A drag along the line's own direction is no arc either: the end lies
    // on the tangent, and releasing there changes nothing.
    h.drag(v(60.0, 20.0), v(100.0, 20.0));
    assert!(arcs(&h).is_empty());
    assert_eq!(h.sk().entities.len(), before);
    assert!(h.app.sketch.chain_point.is_some());
    assert!(h.app.sketch.arc_drag.is_none());
}

// ---------------------------------------------------------------------
// Midpoint line
// ---------------------------------------------------------------------

#[test]
fn the_midpoint_line_is_the_middle_then_an_end() {
    let mut h = Harness::new();
    h.tool(MIDPOINT);
    h.click(v(40.0, 40.0));
    assert_eq!(h.app.sketch.points.len(), 1);
    h.move_to(v(60.0, 40.0));
    // The preview runs from the mirrored end to the cursor; the length box
    // shows the whole length.
    let d = &h.app.sketch.draft;
    assert!(matches!(
        &d.solid[0],
        Shape::Line(p) if close(p[0], v(20.0, 40.0)) && close(p[1], v(60.0, 40.0))
    ));
    let ids: Vec<FieldId> = d.fields.iter().map(|f| f.id).collect();
    assert_eq!(ids, vec![FieldId::Length, FieldId::Angle]);
    assert!(
        (d.fields[0].live - 40.0).abs() < 1e-6,
        "{}",
        d.fields[0].live
    );
    let depth = h.undo_depth();
    h.click(v(60.0, 40.0));
    let lines = h.lines();
    assert_eq!(lines.len(), 1);
    assert!(close(lines[0].1, v(20.0, 40.0)) && close(lines[0].2, v(60.0, 40.0)));
    let kinds = h.kinds();
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Midpoint(_, l) if *l == lines[0].0)),
        "{kinds:?}"
    );
    assert!(kinds.contains(&ConstraintKind::Horizontal(lines[0].0)));
    // The middle is a point of the sketch at the first click.
    let mid = h
        .sk()
        .points()
        .filter(|(id, p)| !h.sk().is_reference(*id) && close(*p, v(40.0, 40.0)))
        .count();
    assert_eq!(mid, 1);
    assert_eq!(
        h.undo_depth(),
        depth + 1,
        "one step for the line and its middle"
    );
    // The tool stays for the next line, with no chain.
    assert_eq!(h.app.sketch.tool, MIDPOINT);
    assert!(h.app.sketch.points.is_empty() && h.app.sketch.chain_point.is_none());
    assert!(solved_ok(&h));
    // Dragging an end keeps the line centred on its middle point (which
    // follows, being free itself).
    h.tool(SketchTool::Select);
    let (line, ..) = h.lines()[0];
    let (s, e) = h.sk().endpoints(line).unwrap();
    let middle = h
        .sk()
        .points()
        .find(|(id, _)| !h.sk().is_reference(*id) && *id != s && *id != e)
        .map(|(id, _)| id)
        .expect("the middle point");
    h.drag(v(60.0, 40.0), v(70.0, 60.0));
    let (_, a, b) = h.lines()[0];
    assert!(
        close((a + b) * 0.5, h.sk().point(middle).unwrap()),
        "{a:?} {b:?}"
    );
    assert!(
        a.distance(b) > 30.0 && !close(b, v(60.0, 40.0)),
        "{a:?} {b:?}"
    );
    assert!(solved_ok(&h));
}

#[test]
fn a_typed_length_is_the_whole_length_of_the_midpoint_line() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(MIDPOINT);
    h.click(v(40.0, 80.0));
    h.move_to(v(70.0, 80.0));
    h.type_digits("30");
    assert_eq!(h.app.sketch.boxes.fields[0].lock, Some(30.0));
    h.key(Key::Enter);
    let lines = h.lines();
    assert_eq!(lines.len(), 1);
    assert!(close(lines[0].1, v(25.0, 80.0)), "{:?}", lines[0]);
    assert!(close(lines[0].2, v(55.0, 80.0)), "{:?}", lines[0]);
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Length(lines[0].0, 30.0)),
        "{:?}",
        h.kinds()
    );
}

#[test]
fn the_middle_click_binds_to_the_point_it_snapped_to() {
    let mut h = Harness::new();
    let p = h
        .app
        .run("sketch.point", json!({"at": [40.0, 40.0]}))
        .unwrap()["entities"][0]
        .as_u64()
        .map(|n| EntityId(n as u32))
        .unwrap();
    h.tool(MIDPOINT);
    h.click(v(40.0, 40.0));
    h.click(v(60.0, 50.0));
    let kinds = h.kinds();
    assert!(
        kinds.iter().any(|k| matches!(
            k,
            ConstraintKind::Coincident(a, b) if *a == p || *b == p
        )),
        "{kinds:?}"
    );
}

// ---------------------------------------------------------------------
// Control point spline
// ---------------------------------------------------------------------

/// Distance from `p` to the polyline `pts`.
fn distance_to(pts: &[Vec2], p: Vec2) -> f64 {
    pts.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
            p.distance(a + (b - a) * t)
        })
        .fold(f64::MAX, f64::min)
}

#[test]
fn the_spline_preview_is_the_curve_the_command_makes() {
    let pts = [v(0.0, 0.0), v(20.0, 40.0)];
    let cursor = v(40.0, 0.0);
    let rc = ResolveCtx::default();
    let curve_of = |mode| {
        let d = resolve(SketchTool::Spline(mode), &pts, cursor, &rc);
        match &d.solid[0] {
            Shape::Line(p) => p.clone(),
            s => panic!("{s:?}"),
        }
    };
    // The fit point spline passes through the point in the middle ...
    assert!(distance_to(&curve_of(SplineMode::FitPoint), pts[1]) < 0.1);
    // ... the control point spline is pulled towards it only.
    let control = curve_of(SplineMode::ControlPoint);
    assert!(distance_to(&control, pts[1]) > 5.0);
    assert!(close(control[0], pts[0]) && close(*control.last().unwrap(), cursor));
}

#[test]
fn the_control_point_spline_uses_the_degree_of_the_palette() {
    let clicks = [
        v(20.0, 20.0),
        v(30.0, 60.0),
        v(50.0, 70.0),
        v(70.0, 30.0),
        v(90.0, 70.0),
        v(110.0, 20.0),
    ];
    assert_eq!(DEFAULT_CONTROL_DEGREE, 5);
    for (degree, want) in [(5, 5), (3, 3)] {
        let mut h = Harness::new();
        h.app.sketch.control_degree = degree;
        h.tool(SketchTool::Spline(SplineMode::ControlPoint));
        for c in clicks {
            h.click(c);
        }
        h.key(Key::Enter);
        let made = splines(&h);
        assert_eq!(made.len(), 1, "degree {degree}");
        assert_eq!((made[0].1, made[0].2), (want, false), "control point");
        // Enter made the spline and ended the tool.
        assert_eq!(h.app.sketch.tool, SketchTool::Select);
        // The curve touches the first and last control point only.
        let g = h.sk().curve(made[0].0).unwrap();
        assert!(close(g.curve.eval(g.interval.t0), clicks[0]));
        assert!(close(g.curve.eval(g.interval.t1), clicks[5]));
    }
    // Few points lower the degree; the fit point spline keeps its own.
    let mut h = Harness::new();
    h.tool(SketchTool::Spline(SplineMode::ControlPoint));
    for c in &clicks[..3] {
        h.click(*c);
    }
    h.key(Key::Enter);
    assert_eq!(splines(&h)[0].1, 2);
    h.tool(SketchTool::Spline(SplineMode::FitPoint));
    for c in &clicks[..4] {
        h.click(*c + v(0.0, 40.0));
    }
    h.key(Key::Enter);
    let fit = splines(&h)[1];
    assert!(fit.2 && fit.1 == 3, "{fit:?}");
}

#[test]
fn the_shortcut_keys_bring_back_the_line_and_spline_modes_used_last() {
    let mut h = Harness::new();
    h.tool(MIDPOINT);
    h.tool(SketchTool::Spline(SplineMode::ControlPoint));
    h.tool(SketchTool::Select);
    h.key(Key::L);
    assert_eq!(h.app.sketch.tool, MIDPOINT);
    // The spline has no key (Q is Press Pull); its button brings
    // back the mode used last as well.
    h.app
        .sketch
        .activate(SketchTool::Spline(SplineMode::FitPoint));
    assert_eq!(
        h.app.sketch.tool,
        SketchTool::Spline(SplineMode::ControlPoint)
    );
    // The tool names tell them apart.
    assert_eq!(MIDPOINT.name(), "Midpoint Line");
    assert_eq!(
        SketchTool::Spline(SplineMode::ControlPoint).name(),
        "Control Point Spline"
    );
    assert_eq!(MIDPOINT.shortcut(), "L");
}

#[test]
fn esc_in_the_middle_of_the_arc_drag_drops_the_arc_and_the_chain() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(LINE);
    h.click(v(20.0, 20.0));
    h.click(v(60.0, 20.0));
    let start = h.pos(v(60.0, 20.0));
    let end = h.pos(v(90.0, 50.0));
    h.frame(vec![Event::PointerMoved(start)]);
    h.button(start, true);
    for i in 1..=3 {
        let t = i as f32 / 3.0;
        h.frame(vec![Event::PointerMoved(start + (end - start) * t)]);
    }
    assert!(h.app.sketch.arc_drag.is_some());
    h.key(Key::Escape);
    assert!(h.app.sketch.arc_drag.is_none() && h.app.sketch.chain_point.is_none());
    // Letting go afterwards places nothing; the first segment stays and the
    // tool has ended.
    h.button(end, false);
    h.frame(vec![]);
    assert!(arcs(&h).is_empty());
    assert_eq!(h.lines().len(), 1);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert!(h.app.sketch.points.is_empty());
}

#[test]
fn a_typed_angle_and_length_dimension_the_midpoint_line() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(MIDPOINT);
    h.click(v(40.0, 40.0));
    h.move_to(v(70.0, 70.0));
    // Length, then Tab to the angle.
    h.type_digits("20");
    h.key(Key::Tab);
    h.type_digits("90");
    h.key(Key::Enter);
    let lines: Vec<_> = h
        .lines()
        .into_iter()
        .filter(|(id, ..)| !h.sk().is_construction(*id))
        .collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let (id, a, b) = lines[0];
    // Twenty long, upright, centred on the click.
    assert!(
        close(a, v(40.0, 30.0)) && close(b, v(40.0, 50.0)),
        "{a:?} {b:?}"
    );
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::Length(id, 20.0)));
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Angle(_, l, _) if *l == id)),
        "{kinds:?}"
    );
    assert!(solved_ok(&h));
}

#[test]
fn a_chained_segment_at_a_right_angle_gets_a_perpendicular_constraint() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(LINE);
    // A first segment up a 3-4-5 slope, then the cursor 0.5 mm (2.5 px)
    // beside the perpendicular through its end: the preview shows the
    // perpendicular inference, the pick makes the constraint (LINE-08).
    h.click(v(-60.0, -40.0));
    h.click(v(-20.0, -10.0));
    let first = h.lines().last().map(|l| l.0).expect("first segment");
    let end = v(-20.0, -10.0);
    let t = v(0.8, 0.6);
    let n = v(-0.6, 0.8);
    h.move_to(end + n * 30.0 + t * 0.5);
    let c = h.app.sketch.cursor.clone().unwrap();
    assert_eq!(c.hv, Some(crate::sketch_snap::Axis::Perpendicular(first)));
    assert!(close(c.pos, end + n * 30.0), "{:?}", c.pos);
    h.click(end + n * 30.0 + t * 0.5);
    let second = h.lines().last().map(|l| l.0).expect("second segment");
    assert_ne!(first, second);
    let kinds = h.kinds();
    assert!(
        kinds.contains(&ConstraintKind::Perpendicular(first, second)),
        "{kinds:?}"
    );
    assert!(
        !kinds.iter().any(|k| matches!(
            k,
            ConstraintKind::Horizontal(l) | ConstraintKind::Vertical(l) if *l == second
        )),
        "{kinds:?}"
    );
    // Horizontal and vertical still come first: a third segment back along
    // the x axis is horizontal, not perpendicular.
    h.move_to(end + n * 30.0 + v(40.0, 0.4));
    let c = h.app.sketch.cursor.clone().unwrap();
    assert_eq!(c.hv, Some(crate::sketch_snap::Axis::Horizontal));
    h.key(Key::Escape);
    h.key(Key::Escape);
}

#[test]
fn a_segment_leaving_an_arc_along_its_tangent_gets_a_tangent_constraint() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    // A 60 degree arc about the origin from (20, 0); its end tangent points
    // at 150 degrees.
    let end = v(10.0, 10.0 * 3f64.sqrt());
    h.app
        .run(
            "sketch.arc",
            json!({"mode": "center_point", "center": [0.0, 0.0], "start": [20.0, 0.0], "end": [end.x, end.y]}),
        )
        .unwrap();
    h.frame(vec![]);
    let arc = arcs(&h)[0];
    let t = v(-0.5 * 3f64.sqrt(), 0.5);
    let n = v(-t.y, t.x);
    h.tool(LINE);
    h.click(end);
    // Forwards along the tangent and 0.4 mm beside it: tangent inference.
    h.move_to(end + t * 25.0 + n * 0.4);
    let c = h.app.sketch.cursor.clone().unwrap();
    assert_eq!(c.hv, Some(crate::sketch_snap::Axis::Tangent(arc)));
    assert!(close(c.pos, end + t * 25.0), "{:?}", c.pos);
    // Back over the arc: no inference.
    h.move_to(end - t * 25.0 + n * 0.4);
    assert_eq!(h.app.sketch.cursor.clone().unwrap().hv, None);
    h.click(end + t * 25.0 + n * 0.4);
    let line = h.lines().last().map(|l| l.0).expect("the segment");
    let kinds = h.kinds();
    assert!(
        kinds.contains(&ConstraintKind::Tangent(arc, line)),
        "{kinds:?}"
    );
    h.key(Key::Escape);
    h.key(Key::Escape);
}

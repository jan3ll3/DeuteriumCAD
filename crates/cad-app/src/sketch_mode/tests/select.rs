//! Selection with the Select tool (spec 7.1 to 7.4): click, Ctrl and
//! Shift, window / freeform / paint selection on the keys 1, 2 and 3,
//! dragging curves with the solver, and clicks and drags as a hand on a
//! mouse makes them (held presses, a wandering pointer, keys let go with the
//! button).

use super::harness::*;
use crate::sketch_mode::{SelectMode, SketchTool};
use cad_math::Vec2;
use cad_sketch::{ConstraintKind, EntityId, SolveStatus};
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use serde_json::json;
use std::collections::BTreeSet;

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

fn circle(h: &mut Harness, c: (f64, f64), r: f64) -> EntityId {
    let r = h
        .app
        .run("sketch.circle", json!({"center": [c.0, c.1], "radius": r}))
        .unwrap();
    EntityId(r["entities"][0].as_u64().unwrap() as u32)
}

fn ends(h: &Harness, l: EntityId) -> (EntityId, EntityId) {
    h.sk().endpoints(l).unwrap()
}

fn set(ids: impl IntoIterator<Item = EntityId>) -> BTreeSet<EntityId> {
    ids.into_iter().collect()
}

fn selected_set(h: &Harness) -> BTreeSet<EntityId> {
    set(h.selected())
}

/// Positions of the corners of the user's points, rounded to micrometres.
fn corners(h: &Harness) -> Vec<(i64, i64)> {
    let r = |x: f64| (x * 1e6).round() as i64;
    let mut v: Vec<(i64, i64)> = h
        .sk()
        .points()
        .filter(|(id, _)| !h.sk().is_reference(*id))
        .map(|(_, p)| (r(p.x), r(p.y)))
        .collect();
    v.sort();
    v
}

fn solve_status(h: &Harness) -> SolveStatus {
    h.app
        .session
        .document
        .solved_sketch(h.sketch)
        .unwrap()
        .solve
        .status
}

// ---------------------------------------------------------------------
// Click selection
// ---------------------------------------------------------------------

#[test]
fn a_click_selects_a_point_before_a_curve_and_ctrl_and_shift_change_the_selection() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let a = line(&mut h, (20.0, 20.0), (80.0, 20.0));
    let b = line(&mut h, (20.0, 60.0), (80.0, 60.0));
    let (a0, _) = ends(&h, a);
    h.tool(SketchTool::Select);
    // On an end point: the point, not the line.
    h.click(v(20.0, 20.0));
    assert_eq!(h.selected(), vec![a0]);
    // On the line away from its ends: the line. A plain click replaces.
    h.click(v(50.0, 20.0));
    assert_eq!(h.selected(), vec![a]);
    // Ctrl (Cmd on a Mac) toggles.
    h.click_with(v(50.0, 60.0), Modifiers::COMMAND);
    assert_eq!(h.selected(), vec![a, b]);
    h.click_with(v(50.0, 20.0), Modifiers::COMMAND);
    assert_eq!(h.selected(), vec![b]);
    // Shift only adds.
    h.click_with(v(50.0, 20.0), Modifiers::SHIFT);
    assert_eq!(h.selected(), vec![b, a]);
    h.click_with(v(50.0, 20.0), Modifiers::SHIFT);
    assert_eq!(h.selected(), vec![b, a], "Shift never removes");
    // A plain click on one of them selects just that one.
    h.click(v(50.0, 20.0));
    assert_eq!(h.selected(), vec![a]);
    // Empty canvas: a plain click clears, with a modifier the selection stays.
    h.click_with(v(50.0, 40.0), Modifiers::COMMAND);
    assert_eq!(h.selected(), vec![a]);
    h.click_with(v(50.0, 40.0), Modifiers::SHIFT);
    assert_eq!(h.selected(), vec![a]);
    h.click(v(50.0, 40.0));
    assert!(h.selected().is_empty());
    // Esc clears the selection too.
    h.click(v(50.0, 20.0));
    assert_eq!(h.selected(), vec![a]);
    h.key(Key::Escape);
    assert!(h.selected().is_empty());
}

#[test]
fn the_number_keys_pick_the_selection_mode_and_no_longer_the_display_mode() {
    let mut h = Harness::new();
    let display = h.app.display;
    assert_eq!(h.app.sketch.select_mode, SelectMode::Window);
    for (key, mode) in [
        (Key::Num2, SelectMode::Freeform),
        (Key::Num3, SelectMode::Paint),
        (Key::Num1, SelectMode::Window),
    ] {
        h.key(key);
        assert_eq!(h.app.sketch.select_mode, mode, "{key:?}");
        let (msg, _) = h.app.sketch.notice.clone().expect("the mode is announced");
        assert!(msg.starts_with(mode.label()), "{msg}");
    }
    assert_eq!(h.app.display, display);
    // The mode is a setting of the Select tool: a drawing tool stays.
    h.tool(SketchTool::Line(Default::default()));
    h.key(Key::Num2);
    assert_eq!(h.app.sketch.select_mode, SelectMode::Freeform);
    assert_eq!(h.app.sketch.tool, SketchTool::Line(Default::default()));
    // It outlives the sketch.
    h.app.sketch.reset();
    assert_eq!(h.app.sketch.select_mode, SelectMode::Freeform);
    // The view menu and the command palette still switch the display.
    h.app
        .run("view.display", json!({"mode": "wireframe"}))
        .unwrap();
    assert_ne!(h.app.display, display);
    assert_eq!(crate::dialogs::shortcut_for("view.display"), "");
}

// ---------------------------------------------------------------------
// Window, freeform and paint selection
// ---------------------------------------------------------------------

/// The scene of the gesture tests: `l1` and the circle sit inside the
/// window (10..70, 10..80), `l2` runs out of it on the right, `l3` is
/// outside.
struct Scene {
    h: Harness,
    l1: EntityId,
    l2: EntityId,
    l3: EntityId,
    c: EntityId,
    /// What a gesture around (10..70, 10..80) takes when it only encloses.
    enclosed: BTreeSet<EntityId>,
    /// ... and when it crosses: the second line touches the window too.
    crossed: BTreeSet<EntityId>,
}

impl Scene {
    fn new() -> Scene {
        let mut h = Harness::new();
        h.app.sketch.options.snap_to_grid = false;
        let l1 = line(&mut h, (20.0, 20.0), (50.0, 20.0));
        let l2 = line(&mut h, (40.0, 60.0), (120.0, 60.0));
        let l3 = line(&mut h, (100.0, 20.0), (140.0, 20.0));
        let c = circle(&mut h, (30.0, 45.0), 8.0);
        h.tool(SketchTool::Select);
        let (a, b) = ends(&h, l1);
        let (s2, _) = ends(&h, l2);
        let center = h.sk().center_of(c).unwrap();
        let enclosed = set([l1, a, b, c, center, s2]);
        let mut crossed = enclosed.clone();
        crossed.insert(l2);
        Scene {
            h,
            l1,
            l2,
            l3,
            c,
            enclosed,
            crossed,
        }
    }
}

#[test]
fn a_window_dragged_left_to_right_takes_what_it_encloses_and_right_to_left_what_it_touches() {
    let mut s = Scene::new();
    let (enclosed, crossed) = (s.enclosed.clone(), s.crossed.clone());
    let (l2, l3) = (s.l2, s.l3);
    let h = &mut s.h;
    // Left to right: enclosed entities only (a line is taken whole or not at
    // all, the end point of a line that is not enclosed is taken by itself).
    h.drag(v(10.0, 10.0), v(70.0, 80.0));
    assert!(h.app.sketch.marquee.is_none());
    assert_eq!(selected_set(h), enclosed);
    assert!(!selected_set(h).contains(&l2));
    assert!(!selected_set(h).contains(&l3));
    // Right to left: the line the window touches is taken too.
    h.drag(v(70.0, 80.0), v(10.0, 10.0));
    assert_eq!(selected_set(h), crossed);
    assert!(!selected_set(h).contains(&l3));
    // A window replaces the selection, and one that holds nothing clears it.
    h.drag(v(150.0, 100.0), v(160.0, 110.0));
    assert!(h.selected().is_empty());
}

#[test]
fn the_window_shows_what_it_would_take_and_its_direction_while_it_is_dragged() {
    let mut s = Scene::new();
    let enclosed = s.enclosed.clone();
    let h = &mut s.h;
    let (a, b) = (h.pos(v(10.0, 10.0)), h.pos(v(70.0, 80.0)));
    h.frame(vec![Event::PointerMoved(a)]);
    h.button(a, true);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        h.frame(vec![Event::PointerMoved(a + (b - a) * t)]);
    }
    let m = h
        .app
        .sketch
        .marquee
        .clone()
        .expect("a window is being dragged");
    assert_eq!(m.mode, SelectMode::Window);
    assert!(!m.crossing(), "left to right encloses");
    assert_eq!(set(m.pending.iter().copied()), enclosed);
    // Nothing is selected before the button goes up.
    assert!(h.selected().is_empty());
    // Past the start to the left it is a crossing window.
    let end = h.pos(v(5.0, 90.0));
    h.frame(vec![Event::PointerMoved(end)]);
    let m = h.app.sketch.marquee.clone().unwrap();
    assert!(m.crossing(), "{:?}", m.path);
    // Esc cancels the gesture: the button going up selects nothing.
    h.key(Key::Escape);
    assert!(h.app.sketch.marquee.is_none());
    h.button(end, false);
    h.frame(vec![]);
    assert!(h.selected().is_empty());
}

#[test]
fn freeform_selection_encloses_clockwise_and_crosses_counter_clockwise() {
    let mut s = Scene::new();
    let (enclosed, crossed) = (s.enclosed.clone(), s.crossed.clone());
    let (c, circle_center) = (s.c, s.h.sk().center_of(s.c).unwrap());
    let h = &mut s.h;
    h.key(Key::Num2);
    assert_eq!(h.app.sketch.select_mode, SelectMode::Freeform);
    // Across the top, down the right, back along the bottom: clockwise on the
    // screen.
    let lasso = [
        v(10.0, 80.0),
        v(40.0, 80.0),
        v(70.0, 80.0),
        v(70.0, 45.0),
        v(70.0, 10.0),
        v(40.0, 10.0),
        v(10.0, 10.0),
        v(10.0, 45.0),
        v(10.0, 78.0),
    ];
    h.drag_uvs(&lasso);
    assert_eq!(selected_set(h), enclosed);
    // The same lasso the other way round also takes what it touches.
    let mut back = lasso;
    back.reverse();
    h.drag_uvs(&back);
    assert_eq!(selected_set(h), crossed);
    // A lasso that is not a box: a triangle round the circle only.
    h.drag_uvs(&[v(10.0, 30.0), v(30.0, 70.0), v(50.0, 30.0), v(11.0, 31.0)]);
    assert_eq!(selected_set(h), set([c, circle_center]));
}

#[test]
fn paint_selection_adds_what_the_pointer_passes_over() {
    let mut s = Scene::new();
    let h = &mut s.h;
    // Something is selected before: painting starts afresh.
    h.click(v(120.0, 20.0));
    assert_eq!(h.selected(), vec![s.l3]);
    h.key(Key::Num3);
    assert_eq!(h.app.sketch.select_mode, SelectMode::Paint);
    // Along the first line, up to the circle and through it.
    h.drag_uvs(&[
        v(8.0, 20.0),
        v(35.0, 20.0),
        v(62.0, 20.0),
        v(62.0, 30.0),
        v(30.0, 30.0),
        v(30.0, 37.0),
        v(30.0, 45.0),
        v(30.0, 53.0),
        v(30.0, 70.0),
    ]);
    let (a, b) = ends(h, s.l1);
    let got = selected_set(h);
    assert!(
        got.contains(&s.l1) && got.contains(&a) && got.contains(&b),
        "{got:?}"
    );
    assert!(got.contains(&s.c));
    assert!(!got.contains(&s.l3) && !got.contains(&s.l2), "{got:?}");
    // With Ctrl held at the start the old selection stays and the paint adds.
    h.click(v(90.0, 60.0));
    assert_eq!(h.selected(), vec![s.l2]);
    h.modifiers = Modifiers::COMMAND;
    h.frame(vec![]);
    h.drag_uvs(&[v(8.0, 20.0), v(35.0, 20.0), v(45.0, 20.0)]);
    h.modifiers = Modifiers::NONE;
    h.frame(vec![]);
    let got = selected_set(h);
    assert!(got.contains(&s.l2) && got.contains(&s.l1), "{got:?}");
}

#[test]
fn ctrl_or_shift_makes_a_window_add_to_the_selection() {
    for modifiers in [Modifiers::COMMAND, Modifiers::SHIFT] {
        let mut s = Scene::new();
        let mut want = s.enclosed.clone();
        want.insert(s.l3);
        let l3 = s.l3;
        let h = &mut s.h;
        h.click(v(120.0, 20.0));
        assert_eq!(h.selected(), vec![l3]);
        h.drag_with(v(10.0, 10.0), v(70.0, 80.0), modifiers);
        assert_eq!(selected_set(h), want, "{modifiers:?}");
    }
}

#[test]
fn a_press_on_a_curve_is_a_drag_and_a_press_beside_it_a_selection_gesture() {
    let mut s = Scene::new();
    let l3 = s.l3;
    let h = &mut s.h;
    let (p, q) = ends(h, l3);
    let at = |h: &Harness| (h.sk().point(p).unwrap(), h.sk().point(q).unwrap());
    let before = at(h);
    // On the line: it moves, the window does not open.
    h.drag(v(120.0, 20.0), v(120.0, 30.0));
    assert!(h.app.sketch.drag.is_none() && h.app.sketch.marquee.is_none());
    let moved = at(h);
    assert!(close(moved.0 - before.0, v(0.0, 10.0)), "{moved:?}");
    assert_eq!(h.selected(), vec![l3]);
    // Beside it: a window that selects the line it passes over.
    h.drag(v(150.0, 15.0), v(95.0, 35.0));
    assert!(close(at(h).0, moved.0), "the line stayed");
    assert!(selected_set(h).contains(&l3));
}

// ---------------------------------------------------------------------
// Dragging curves
// ---------------------------------------------------------------------

fn rectangle(h: &mut Harness) -> EntityId {
    h.app.sketch.options.snap_to_grid = false;
    let r = h
        .app
        .run(
            "sketch.rectangle",
            json!({"corner1": [20.0, 20.0], "corner2": [80.0, 60.0]}),
        )
        .unwrap();
    EntityId(r["entities"][2].as_u64().unwrap() as u32)
}

fn rect_extent(h: &Harness) -> (f64, f64, f64, f64) {
    let pts: Vec<Vec2> = h
        .sk()
        .points()
        .filter(|(id, _)| !h.sk().is_reference(*id))
        .map(|(_, p)| p)
        .collect();
    let min = |f: fn(&Vec2) -> f64| pts.iter().map(f).fold(f64::MAX, f64::min);
    let max = |f: fn(&Vec2) -> f64| pts.iter().map(f).fold(f64::MIN, f64::max);
    (min(|p| p.x), max(|p| p.x), min(|p| p.y), max(|p| p.y))
}

#[test]
fn dragging_a_curve_moves_it_with_the_solver_in_one_undo_step() {
    let mut h = Harness::new();
    let top = rectangle(&mut h);
    h.tool(SketchTool::Select);
    let kinds = h.kinds();
    let depth = h.undo_depth();
    // The top side up by 15: the rectangle grows, its constraints hold.
    h.drag(v(50.0, 60.0), v(50.0, 75.0));
    let (x0, x1, y0, y1) = rect_extent(&h);
    assert!(
        (x0 - 20.0).abs() < 1e-4 && (x1 - 80.0).abs() < 1e-4,
        "{x0} {x1}"
    );
    assert!(
        (y0 - 20.0).abs() < 1e-4 && (y1 - 75.0).abs() < 1e-4,
        "{y0} {y1}"
    );
    assert_eq!(h.kinds(), kinds, "no constraint was added or lost");
    assert_eq!(solve_status(&h), SolveStatus::Ok);
    assert_eq!(h.selected(), vec![top], "the curve is selected");
    assert_eq!(h.undo_depth(), depth + 1, "the whole drag is one step");
    assert!(h.app.session.document.undo());
    h.app.session.regenerate();
    h.frame(vec![]);
    let (_, _, y0, y1) = rect_extent(&h);
    assert!((y0 - 20.0).abs() < 1e-6 && (y1 - 60.0).abs() < 1e-6);
    // Dragged sideways as well the side stays horizontal and the vertical
    // sides stay vertical: the rectangle follows in x.
    h.drag(v(50.0, 60.0), v(60.0, 75.0));
    let (x0, x1, y0, y1) = rect_extent(&h);
    assert!(
        (x0 - 30.0).abs() < 1e-4 && (x1 - 90.0).abs() < 1e-4,
        "{x0} {x1}"
    );
    assert!(
        (y0 - 20.0).abs() < 1e-4 && (y1 - 75.0).abs() < 1e-4,
        "{y0} {y1}"
    );
    for (_, a, b) in h.lines() {
        assert!(
            (a.x - b.x).abs() < 1e-4 || (a.y - b.y).abs() < 1e-4,
            "{a:?} {b:?}"
        );
    }
    assert_eq!(solve_status(&h), SolveStatus::Ok);
}

#[test]
fn a_fully_constrained_curve_does_not_move_and_leaves_no_undo_step() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let l = line(&mut h, (20.0, 20.0), (80.0, 20.0));
    let (a, b) = ends(&h, l);
    for p in [a, b] {
        h.app
            .run(
                "sketch.constrain",
                json!({"kind": "fix", "entities": [p.0]}),
            )
            .unwrap();
    }
    h.tool(SketchTool::Select);
    let before = corners(&h);
    let depth = h.undo_depth();
    h.drag(v(50.0, 20.0), v(50.0, 40.0));
    assert_eq!(corners(&h), before, "the line is fixed");
    assert_eq!(h.undo_depth(), depth, "nothing happened, nothing to undo");
    assert_eq!(h.selected(), vec![l]);
    assert!(h.app.sketch.drag.is_none());
    // A line with only one end fixed is still free to turn and stretch: its
    // fixed end stays, the other follows the cursor.
    let m = line(&mut h, (20.0, 60.0), (80.0, 60.0));
    let (c, d) = ends(&h, m);
    h.app
        .run(
            "sketch.constrain",
            json!({"kind": "fix", "entities": [c.0]}),
        )
        .unwrap();
    h.drag(v(50.0, 60.0), v(50.0, 70.0));
    assert!(
        close(h.sk().point(c).unwrap(), v(20.0, 60.0)),
        "the fixed end stayed"
    );
    assert!(
        (h.sk().point(d).unwrap().y - 70.0).abs() < 1e-3,
        "{:?}",
        h.sk().point(d)
    );
    assert_eq!(solve_status(&h), SolveStatus::Ok);
}

#[test]
fn a_drag_back_to_where_it_started_changes_nothing() {
    let mut h = Harness::new();
    rectangle(&mut h);
    h.tool(SketchTool::Select);
    let before = corners(&h);
    let depth = h.undo_depth();
    h.drag_uvs(&[v(50.0, 60.0), v(50.0, 66.0), v(50.0, 72.0), v(50.0, 60.0)]);
    assert_eq!(corners(&h), before);
    assert_eq!(h.undo_depth(), depth);
}

#[test]
fn a_dragged_curve_takes_the_selection_it_belongs_to_along() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let a = line(&mut h, (20.0, 20.0), (60.0, 20.0));
    let b = line(&mut h, (20.0, 60.0), (60.0, 60.0));
    let c = line(&mut h, (100.0, 20.0), (140.0, 20.0));
    h.tool(SketchTool::Select);
    h.app
        .run("select.set", json!({"entities": [a.0, b.0]}))
        .unwrap();
    let pos = |h: &Harness, l: EntityId| {
        let (p, q) = ends(h, l);
        (h.sk().point(p).unwrap(), h.sk().point(q).unwrap())
    };
    let (a0, b0, c0) = (pos(&h, a), pos(&h, b), pos(&h, c));
    h.drag(v(40.0, 20.0), v(45.0, 30.0));
    let moved = |p: (Vec2, Vec2), q: (Vec2, Vec2)| {
        close(q.0 - p.0, v(5.0, 10.0)) && close(q.1 - p.1, v(5.0, 10.0))
    };
    assert!(moved(a0, pos(&h, a)), "{:?}", pos(&h, a));
    assert!(moved(b0, pos(&h, b)), "the selection moved together");
    assert_eq!(pos(&h, c), c0, "what was not selected stayed");
    assert_eq!(selected_set(&h), set([a, b]));
    // A curve that is not part of the selection replaces it.
    h.drag(v(120.0, 20.0), v(120.0, 25.0));
    assert_eq!(h.selected(), vec![c]);
    assert!(close(pos(&h, c).0 - c0.0, v(0.0, 5.0)));
}

#[test]
fn a_drag_the_sketch_cannot_follow_is_rolled_back_and_cannot_be_redone() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let l = line(&mut h, (20.0, 20.0), (80.0, 20.0));
    h.tool(SketchTool::Select);
    let before = corners(&h);
    let depth = h.undo_depth();
    // Press on the line and drag it up.
    let (a, b) = (h.pos(v(50.0, 20.0)), h.pos(v(50.0, 40.0)));
    h.frame(vec![Event::PointerMoved(a)]);
    h.button(a, true);
    for i in 1..=4 {
        let t = i as f32 / 4.0;
        h.frame(vec![Event::PointerMoved(a + (b - a) * t)]);
    }
    assert!(h.app.sketch.drag.is_some());
    assert_ne!(corners(&h), before, "the line follows the pointer");
    // While the button is down the sketch turns unsolvable (two lengths that
    // disagree, as a remote command could make them).
    for length in [10.0, 20.0] {
        h.app
            .session
            .document
            .sketch_mut_no_snapshot(h.sketch)
            .unwrap()
            .add_constraint(ConstraintKind::Length(l, length));
    }
    h.app.session.regenerate();
    assert_ne!(solve_status(&h), SolveStatus::Ok);
    h.button(b, false);
    h.frame(vec![]);
    // The drag is forgotten, not undone: nothing to redo, the sketch is as it
    // was and solves again.
    assert_eq!(h.undo_depth(), depth);
    assert!(!h.app.session.document.can_redo());
    assert_eq!(corners(&h), before);
    assert_eq!(solve_status(&h), SolveStatus::Ok);
    assert!(h.kinds().is_empty());
    let (msg, _) = h.app.sketch.notice.clone().expect("a notice");
    assert!(msg.contains("cannot follow"), "{msg}");
}

#[test]
fn a_point_the_constraints_cannot_follow_keeps_the_sketch_solved() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let point = |h: &mut Harness, x: f64, y: f64| {
        let r = h.app.run("sketch.point", json!({"at": [x, y]})).unwrap();
        EntityId(r["entities"][0].as_u64().unwrap() as u32)
    };
    // P is held 25 from A and from B, two fixed points: the circles meet at
    // (40, 35) and (40, 5).
    let a = point(&mut h, 20.0, 20.0);
    let b = point(&mut h, 60.0, 20.0);
    let p = point(&mut h, 40.0, 35.0);
    for e in [a, b] {
        let fix = json!({"kind": "fix", "entities": [e.0]});
        h.app.run("sketch.constrain", fix).unwrap();
        let dist = json!({"kind": "distance", "entities": [e.0, p.0], "value": 25.0});
        h.app.run("sketch.constrain", dist).unwrap();
    }
    h.tool(SketchTool::Select);
    assert_eq!(solve_status(&h), SolveStatus::Ok);
    let held = |h: &Harness| {
        let at = h.sk().point(p).unwrap();
        [a, b].map(|e| at.distance(h.sk().point(e).unwrap()))
    };
    // Drag P straight down, between the two centres: there the circles pull
    // it sideways in opposite directions and the solver cannot follow.
    let (from, to) = (h.pos(v(40.0, 35.0)), h.pos(v(40.0, 20.0)));
    h.frame(vec![Event::PointerMoved(from)]);
    h.button(from, true);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        h.frame(vec![Event::PointerMoved(from + (to - from) * t)]);
        assert_eq!(solve_status(&h), SolveStatus::Ok, "frame {i}");
        for d in held(&h) {
            assert!((d - 25.0).abs() < 1e-4, "frame {i}: {d}");
        }
    }
    assert!(h.app.sketch.drag.is_some());
    h.button(to, false);
    h.frame(vec![]);
    // The point stayed where the circles allow it.
    assert_eq!(solve_status(&h), SolveStatus::Ok);
    for d in held(&h) {
        assert!((d - 25.0).abs() < 1e-4, "{d}");
    }
}

/// A point drag keeps what the solver shares between pointer moves for the
/// whole gesture (`cad_sketch::DragCache`, filled by the first move), and a
/// constraint added while the button is down holds from the next move on.
#[test]
fn a_point_drag_keeps_the_solvers_cache_for_the_gesture() {
    use crate::sketch_mode::select::DragTarget;
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let l = line(&mut h, (0.0, 0.0), (30.0, 10.0));
    let (s, e) = ends(&h, l);
    h.tool(SketchTool::Select);
    let (from, to) = (h.pos(v(30.0, 10.0)), h.pos(v(40.0, 30.0)));
    let cache = |h: &Harness| match h.app.sketch.drag.as_ref().map(|d| &d.target) {
        Some(DragTarget::Point(p, _, cache)) => Some((*p, format!("{cache:?}"))),
        _ => None,
    };
    h.frame(vec![Event::PointerMoved(from)]);
    h.button(from, true);
    for i in 1..=3 {
        h.frame(vec![Event::PointerMoved(
            from + (to - from) * (i as f32 / 6.0),
        )]);
        let (p, c) = cache(&h).expect("a point drag");
        assert_eq!(p, e);
        assert!(c.contains("filled: true"), "move {i}: {c}");
    }
    // Made horizontal while the point is dragged.
    let horizontal = json!({"kind": "horizontal", "entities": [l.0]});
    h.app.run("sketch.constrain", horizontal).unwrap();
    for i in 4..=6 {
        h.frame(vec![Event::PointerMoved(
            from + (to - from) * (i as f32 / 6.0),
        )]);
        assert_eq!(solve_status(&h), SolveStatus::Ok, "move {i}");
    }
    h.button(to, false);
    h.frame(vec![]);
    let (ps, pe) = (h.sk().point(s).unwrap(), h.sk().point(e).unwrap());
    assert!((ps.y - pe.y).abs() < 1e-9, "{ps:?} {pe:?}");
    assert!(pe.distance(ps) > 30.0, "the end followed the pointer");
}

// ---------------------------------------------------------------------
// Real mouse input (sketch.md SEL-15 to SEL-18)
// ---------------------------------------------------------------------
//
// A hand on a mouse does not press and release on the same pixel within one
// frame: the pointer wanders a pixel or two, a press can be held for a
// while, and the keys go down before the press and come up with the release
// or after it (`selection_tests` does the same in model mode).

/// Frames of a press held for about a second (the harness steps 0.03 s;
/// egui ends a click after 0.8 s).
const LONG: usize = 35;

/// A press or release of the left button at `p` with `keys` held.
fn left(p: Pos2, pressed: bool, keys: Modifiers) -> Event {
    Event::PointerButton {
        pos: p,
        button: PointerButton::Primary,
        pressed,
        modifiers: keys,
    }
}

/// A click as a hand makes it at the sketch position `uv`: `keys` go down,
/// the pointer comes to rest there and presses, wanders by `jitter` (points)
/// over `frames` frames, releases there, and the keys come up. Long after the
/// click before (never part of a double-click).
fn hand_click(h: &mut Harness, uv: Vec2, jitter: egui::Vec2, frames: usize, keys: Modifiers) {
    h.time += 0.6;
    let p = h.pos(uv);
    h.modifiers = keys;
    h.frame(vec![Event::PointerMoved(p)]);
    h.frame(vec![left(p, true, keys)]);
    for k in 1..=frames {
        let at = p + jitter * (k as f32 / frames.max(1) as f32);
        h.frame(vec![Event::PointerMoved(at)]);
    }
    h.frame(vec![left(p + jitter, false, keys)]);
    h.modifiers = Modifiers::NONE;
    h.frame(vec![]);
}

/// A click at `uv` whose Shift or Ctrl comes up with the button: in the
/// frame of the release (`together`: the key state at the end of that frame
/// has lost it), or in the frame just before it (only the press carried it).
fn chord_click(h: &mut Harness, uv: Vec2, keys: Modifiers, together: bool) {
    h.time += 0.6;
    let p = h.pos(uv);
    let q = p + egui::vec2(1.0, 1.0);
    h.modifiers = keys;
    h.frame(vec![Event::PointerMoved(p)]);
    h.frame(vec![left(p, true, keys)]);
    h.frame(vec![Event::PointerMoved(q)]);
    h.modifiers = Modifiers::NONE;
    if together {
        // The keys come up in the frame of the release, after it.
        h.sent_modifiers = Modifiers::NONE;
        h.frame(vec![
            left(q, false, keys),
            Event::ModifiersChanged(Modifiers::NONE),
        ]);
    } else {
        h.frame(vec![]);
        h.frame(vec![left(q, false, Modifiers::NONE)]);
    }
    h.frame(vec![]);
}

/// Two horizontal lines, 20 to 80 at y 20 and at y 60, and the Select tool.
fn two_lines() -> (Harness, EntityId, EntityId) {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let a = line(&mut h, (20.0, 20.0), (80.0, 20.0));
    let b = line(&mut h, (20.0, 60.0), (80.0, 60.0));
    h.tool(SketchTool::Select);
    (h, a, b)
}

#[test]
fn sel_15_a_press_held_still_for_a_second_is_a_click() {
    let (mut h, a, b) = two_lines();
    let (a0, _) = ends(&h, a);
    let before = corners(&h);
    let depth = h.undo_depth();
    // egui ends a click after 0.8 s: a press held still on a line became a
    // drag that moved it by the pixel the hand wandered, and on a point a
    // drag that selected nothing.
    let still = egui::vec2(1.0, 0.0);
    hand_click(&mut h, v(50.0, 20.0), still, LONG, Modifiers::NONE);
    assert_eq!(h.selected(), vec![a]);
    // Shift adds a line, and an end point.
    hand_click(&mut h, v(50.0, 60.0), still, LONG, Modifiers::SHIFT);
    assert_eq!(h.selected(), vec![a, b]);
    hand_click(&mut h, v(20.0, 20.0), still, LONG, Modifiers::SHIFT);
    assert_eq!(h.selected(), vec![a, b, a0]);
    // Ctrl takes a selected line out.
    hand_click(&mut h, v(50.0, 20.0), still, LONG, Modifiers::COMMAND);
    assert_eq!(h.selected(), vec![b, a0]);
    assert!(h.app.sketch.drag.is_none() && h.app.sketch.marquee.is_none());
    assert_eq!(corners(&h), before, "nothing moved");
    assert_eq!(h.undo_depth(), depth, "nothing to undo");
    // Empty canvas: with Shift the selection stays, without it is cleared.
    hand_click(&mut h, v(50.0, 40.0), still, LONG, Modifiers::SHIFT);
    assert_eq!(h.selected(), vec![b, a0]);
    hand_click(&mut h, v(50.0, 40.0), still, LONG, Modifiers::NONE);
    assert!(h.selected().is_empty());
    assert!(h.app.sketch.marquee.is_none());
}

#[test]
fn sel_16_shift_and_ctrl_count_when_let_go_with_the_button() {
    let (mut h, a, b) = two_lines();
    let c = line(&mut h, (20.0, 100.0), (80.0, 100.0));
    h.frame(vec![]);
    h.click(v(50.0, 20.0));
    assert_eq!(h.selected(), vec![a]);
    // Shift up in the frame of the release: added, not a new selection.
    chord_click(&mut h, v(50.0, 60.0), Modifiers::SHIFT, true);
    assert_eq!(h.selected(), vec![a, b]);
    // Shift up just before the release: still added.
    chord_click(&mut h, v(50.0, 100.0), Modifiers::SHIFT, false);
    assert_eq!(h.selected(), vec![a, b, c]);
    // Ctrl up with the release, then just before it: toggled out, and in.
    chord_click(&mut h, v(50.0, 20.0), Modifiers::COMMAND, true);
    assert_eq!(h.selected(), vec![b, c]);
    chord_click(&mut h, v(50.0, 60.0), Modifiers::COMMAND, false);
    assert_eq!(h.selected(), vec![c]);
    chord_click(&mut h, v(50.0, 20.0), Modifiers::COMMAND, true);
    assert_eq!(h.selected(), vec![c, a]);
    // On empty canvas the keys keep the selection the same way.
    chord_click(&mut h, v(50.0, 40.0), Modifiers::SHIFT, true);
    assert_eq!(h.selected(), vec![c, a]);
}

#[test]
fn sel_17_a_click_that_wanders_a_few_pixels_still_selects() {
    let (mut h, a, b) = two_lines();
    let before = corners(&h);
    let depth = h.undo_depth();
    let j = egui::vec2;
    hand_click(&mut h, v(50.0, 20.0), j(2.0, 1.0), 3, Modifiers::NONE);
    assert_eq!(h.selected(), vec![a]);
    hand_click(&mut h, v(50.0, 60.0), j(-1.0, 3.0), 3, Modifiers::SHIFT);
    assert_eq!(h.selected(), vec![a, b]);
    hand_click(&mut h, v(50.0, 20.0), j(3.0, -2.0), 3, Modifiers::COMMAND);
    assert_eq!(h.selected(), vec![b]);
    hand_click(&mut h, v(50.0, 40.0), j(2.0, 2.0), 3, Modifiers::NONE);
    assert!(h.selected().is_empty());
    assert_eq!(corners(&h), before, "nothing moved");
    assert_eq!(h.undo_depth(), depth);
}

#[test]
fn sel_18_past_the_threshold_a_drag_moves_a_curve_or_draws_a_window_from_the_press() {
    let mut s = Scene::new();
    let (l3, mut want) = (s.l3, s.enclosed.clone());
    want.insert(l3);
    let h = &mut s.h;
    let (p, q) = ends(h, l3);
    let at = |h: &Harness| (h.sk().point(p).unwrap(), h.sk().point(q).unwrap());
    let before = at(h);
    // On the line, in steps of 2 points: within 6 points nothing moves.
    let a = h.pos(v(120.0, 20.0));
    h.frame(vec![Event::PointerMoved(a)]);
    h.frame(vec![left(a, true, Modifiers::NONE)]);
    for k in 1..=3 {
        h.frame(vec![Event::PointerMoved(
            a + egui::vec2(0.0, 2.0 * k as f32),
        )]);
        assert!(h.app.sketch.drag.is_none(), "a drag at {} points", 2 * k);
        assert_eq!(at(h), before);
    }
    // Past them the line follows the whole motion from the press.
    let b = a + egui::vec2(0.0, 10.0);
    for to in [a + egui::vec2(0.0, 8.0), b] {
        h.frame(vec![Event::PointerMoved(to)]);
        assert!(h.app.sketch.drag.is_some());
    }
    h.frame(vec![left(b, false, Modifiers::NONE)]);
    h.frame(vec![]);
    assert!(h.app.sketch.drag.is_none());
    let moved = at(h);
    let d = h.uv(b) - h.uv(a);
    assert!(close(moved.0 - before.0, d), "{moved:?} by {d:?}");
    assert!(close(moved.1 - before.1, d), "{moved:?} by {d:?}");
    assert_eq!(h.selected(), vec![l3]);
    // Beside it, a window with Ctrl held at the press and let go before the
    // pointer passed the threshold: drawn from the press, it adds.
    let (from, to) = (h.pos(v(10.0, 10.0)), h.pos(v(70.0, 80.0)));
    h.modifiers = Modifiers::COMMAND;
    h.frame(vec![Event::PointerMoved(from)]);
    h.frame(vec![left(from, true, Modifiers::COMMAND)]);
    h.modifiers = Modifiers::NONE;
    h.frame(vec![Event::PointerMoved(from + egui::vec2(3.0, 3.0))]);
    assert!(h.app.sketch.marquee.is_none(), "a window within 6 points");
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        h.frame(vec![Event::PointerMoved(from + (to - from) * t)]);
    }
    let m = h.app.sketch.marquee.clone().expect("a window");
    assert_eq!(m.path[0], from);
    assert!(m.additive);
    h.frame(vec![left(to, false, Modifiers::NONE)]);
    h.frame(vec![]);
    assert_eq!(selected_set(h), want);
    // A window started with no key and Shift pressed on the way, let go with
    // the release: it adds too.
    h.click((moved.0 + moved.1) * 0.5);
    assert_eq!(h.selected(), vec![l3]);
    h.frame(vec![Event::PointerMoved(from)]);
    h.frame(vec![left(from, true, Modifiers::NONE)]);
    for i in 1..=6 {
        if i == 4 {
            h.modifiers = Modifiers::SHIFT;
        }
        let t = i as f32 / 6.0;
        h.frame(vec![Event::PointerMoved(from + (to - from) * t)]);
    }
    h.modifiers = Modifiers::NONE;
    h.sent_modifiers = Modifiers::NONE;
    h.frame(vec![
        left(to, false, Modifiers::SHIFT),
        Event::ModifiersChanged(Modifiers::NONE),
    ]);
    h.frame(vec![]);
    assert_eq!(selected_set(h), want);
}

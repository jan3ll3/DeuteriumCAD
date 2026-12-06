//! Tests of the sketch constraints, dimensions, selection and
//! shortcuts (`docs/behaviour/sketch.md` 5 to 7 and the acceptance
//! statements CST, DIM, SEL and KEY of 11.12 to 11.14), driven through the
//! real user interface of the headless application: geometry picked with
//! the pointer, constraints applied with the ribbon's CONSTRAINTS panel, the
//! right-click menu, the command search or a key, the solved geometry
//! measured and the badges checked.
//!
//! First one test per constraint kind of 5.1 (what it takes and the message
//! for what it does not, the relation measured after the solve, its badge,
//! `Del` on the selected badge, and the relation surviving a drag), then one
//! test per acceptance statement. Statements proven elsewhere: DIM-01 to
//! DIM-07, DIM-10 to DIM-19 in `dimension_tests` (spec 10.7); SEL-01, SEL-02,
//! SEL-03 and SEL-07 in `select`; SEL-09 in `menu_tests`.

use super::harness::*;
use crate::sketch_glyphs::{self, GlyphKind};
use crate::sketch_mode::SketchTool;
use crate::sketch_mode::colors::{SketchStates, State};
use crate::ui;
use cad_math::Vec2;
use cad_sketch::{ConstraintId, ConstraintKind, ConstraintTool, EntityId, SolveStatus};
use egui::{Event, Key, Modifiers, Rect};
use serde_json::{Value, json};

// ---------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------

/// A sketch without grid snapping, so picks and drags land where they are
/// asked to.
fn sketch() -> Harness {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h
}

fn first(r: &Value) -> EntityId {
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

/// A line from `a` at `deg` degrees, `len` long.
fn ray(h: &mut Harness, a: (f64, f64), deg: f64, len: f64) -> EntityId {
    let (s, c) = deg.to_radians().sin_cos();
    line(h, a, (a.0 + len * c, a.1 + len * s))
}

fn point(h: &mut Harness, at: (f64, f64)) -> EntityId {
    first(
        &h.app
            .run("sketch.point", json!({"at": [at.0, at.1]}))
            .unwrap(),
    )
}

fn circle(h: &mut Harness, c: (f64, f64), r: f64) -> EntityId {
    first(
        &h.app
            .run("sketch.circle", json!({"center": [c.0, c.1], "radius": r}))
            .unwrap(),
    )
}

/// A counter-clockwise arc about `c` from `s` to `e`.
fn arc(h: &mut Harness, c: (f64, f64), s: (f64, f64), e: (f64, f64)) -> EntityId {
    first(
        &h.app
            .run(
                "sketch.arc",
                json!({"center": [c.0, c.1], "start": [s.0, s.1], "end": [e.0, e.1]}),
            )
            .unwrap(),
    )
}

fn ends(h: &Harness, l: EntityId) -> (EntityId, EntityId) {
    h.sk().endpoints(l).unwrap()
}

fn at(h: &Harness, p: EntityId) -> Vec2 {
    h.sk().point(p).unwrap()
}

fn seg(h: &Harness, l: EntityId) -> (Vec2, Vec2) {
    let (a, b) = ends(h, l);
    (at(h, a), at(h, b))
}

/// The point at `t` along a line (0 its start, 1 its end).
fn along(h: &Harness, l: EntityId, t: f64) -> Vec2 {
    let (a, b) = seg(h, l);
    a + (b - a) * t
}

fn mid(h: &Harness, l: EntityId) -> Vec2 {
    along(h, l, 0.5)
}

fn dir(h: &Harness, l: EntityId) -> Vec2 {
    let (a, b) = seg(h, l);
    (b - a).normalize()
}

fn length(h: &Harness, l: EntityId) -> f64 {
    let (a, b) = seg(h, l);
    a.distance(b)
}

fn centre(h: &Harness, c: EntityId) -> Vec2 {
    at(h, h.sk().center_of(c).unwrap())
}

fn radius(h: &Harness, c: EntityId) -> f64 {
    h.sk().radius(c).unwrap()
}

/// The point at `deg` degrees on a circle.
fn on_circle(h: &Harness, c: EntityId, deg: f64) -> Vec2 {
    let (s, co) = deg.to_radians().sin_cos();
    centre(h, c) + Vec2::new(co, s) * radius(h, c)
}

/// The middle of an arc.
fn arc_mid(h: &Harness, a: EntityId) -> Vec2 {
    let g = h.sk().curve(a).unwrap();
    g.curve.eval((g.interval.t0 + g.interval.t1) * 0.5)
}

/// The mirror image of `p` about the line `axis` as it is now.
fn mirror(h: &Harness, axis: EntityId, p: Vec2) -> Vec2 {
    let (o, d) = (seg(h, axis).0, dir(h, axis));
    let w = p - o;
    o + d * (2.0 * w.dot(d)) - w
}

/// The status bar's message.
fn notice(h: &Harness) -> String {
    h.app
        .sketch
        .notice
        .as_ref()
        .map(|(t, _)| t.clone())
        .unwrap_or_default()
}

/// Clicks a button of the sketch ribbon (the panels are laid out first).
fn ribbon(h: &mut Harness, name: &str) {
    if !h.panels {
        h.panels = true;
        h.frame(vec![]);
        h.frame(vec![]);
    }
    let r =
        ui::marked(&h.ctx, ("ribbon", name)).unwrap_or_else(|| panic!("no ribbon button {name:?}"));
    h.click_px(r.center());
}

/// A click on the sketch at `uv`, which must be on the canvas.
fn tap(h: &mut Harness, uv: Vec2) {
    let p = h.pos(uv);
    assert!(h.rect.contains(p), "{uv:?} is off the canvas {:?}", h.rect);
    h.click(uv);
}

/// `tap!(h, place)`: [`tap`] at a place worked out from `h` first.
macro_rules! tap {
    ($h:ident, $at:expr) => {{
        let at = $at;
        tap(&mut $h, at)
    }};
}

type Constraints = Vec<(ConstraintId, ConstraintKind)>;

fn constraints(h: &Harness) -> Constraints {
    h.sk()
        .constraints
        .iter()
        .map(|(id, c)| (*id, c.kind.clone()))
        .collect()
}

/// The constraints added since `before`.
fn added_since(h: &Harness, before: &Constraints) -> Constraints {
    constraints(h)
        .into_iter()
        .filter(|c| !before.contains(c))
        .collect()
}

fn kinds_of(cs: &Constraints) -> Vec<ConstraintKind> {
    cs.iter().map(|(_, k)| k.clone()).collect()
}

/// The id of the constraint of `kind` (which must exist).
fn constraint_id(h: &Harness, kind: &ConstraintKind) -> ConstraintId {
    constraints(h)
        .into_iter()
        .find(|(_, k)| k == kind)
        .unwrap_or_else(|| panic!("no {kind:?}"))
        .0
}

/// The badges drawn for a constraint in the last frame.
fn badges(h: &Harness, cid: ConstraintId) -> Vec<Rect> {
    h.app
        .sketch
        .glyphs
        .iter()
        .filter(|g| g.constraint == cid)
        .map(|g| g.rect)
        .collect()
}

/// With the Select tool, clicks the constraint's badge (it is selected,
/// not the geometry) and presses `Del`: the constraint goes, the geometry
/// stays (CST-11).
fn delete_by_badge(h: &mut Harness, cid: ConstraintId) {
    h.tool(SketchTool::Select);
    h.frame(vec![]);
    let b = badges(h, cid);
    assert!(!b.is_empty(), "constraint {cid:?} shows a badge");
    let entities = h.sk().entities.len();
    let p = b[0].center();
    h.frame(vec![Event::PointerMoved(p)]);
    h.frame(vec![Event::PointerMoved(p)]);
    assert_eq!(h.app.sketch.hover_glyph, Some(cid), "the badge is hovered");
    h.button(p, true);
    h.button(p, false);
    h.frame(vec![]);
    assert_eq!(h.app.session.selection.sketch_constraints, vec![cid]);
    assert!(h.selected().is_empty());
    h.key(Key::Delete);
    assert!(!h.sk().constraints.contains_key(&cid), "Del deleted it");
    assert_eq!(h.sk().entities.len(), entities, "the geometry stays");
}

/// Drags a point with the Select tool.
fn drag_point(h: &mut Harness, p: EntityId, to: Vec2) {
    h.tool(SketchTool::Select);
    let from = at(h, p);
    h.drag(from, to);
    assert_eq!(solve_status(h), SolveStatus::Ok);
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

/// The display state of an entity (colours, spec 1.9).
fn state(h: &Harness, e: EntityId) -> State {
    let doc = &h.app.session.document;
    let solved = doc.solved_sketch(h.sketch).unwrap();
    let messages = doc
        .result(h.sketch)
        .map(|r| r.messages.clone())
        .unwrap_or_default();
    SketchStates::new(solved, doc.sketch(h.sketch).ok(), &messages).state(&solved.sketch, e)
}

fn tool(t: ConstraintTool) -> SketchTool {
    SketchTool::Constraint(t)
}

// ---------------------------------------------------------------------
// One test per constraint kind (5.1)
// ---------------------------------------------------------------------

#[test]
fn coincident_joins_two_points_or_puts_a_point_on_a_curve() {
    let mut h = sketch();
    let l = line(&mut h, (-60.0, -20.0), (-10.0, -20.0));
    let m = line(&mut h, (20.0, -10.0), (60.0, 10.0));
    let p = point(&mut h, (-30.0, 10.0));
    let c = circle(&mut h, (30.0, 35.0), 10.0);
    ribbon(&mut h, "Coincident");
    assert_eq!(h.app.sketch.tool, tool(ConstraintTool::Coincident));
    // Two curves are refused, saying what Coincident takes.
    tap!(h, mid(&h, l));
    tap!(h, on_circle(&h, c, 45.0));
    assert_eq!(
        notice(&h),
        "Coincident takes two points, or a point and a curve (not two curves)"
    );
    assert_eq!(h.app.sketch.constrain.picks, vec![l]);
    // The line, then a point: the point goes onto the line.
    let before = constraints(&h);
    tap!(h, at(&h, p));
    let new = added_since(&h, &before);
    assert_eq!(kinds_of(&new), [ConstraintKind::PointOnCurve(p, l)]);
    let on = new[0].0;
    let on_line = |h: &Harness| dir(h, l).perp_dot(at(h, p) - seg(h, l).0).abs() < 1e-6;
    assert!(on_line(&h));
    // Two end points become one.
    let (_, l1) = ends(&h, l);
    let (m0, m1) = ends(&h, m);
    let before = constraints(&h);
    tap!(h, at(&h, l1));
    tap!(h, at(&h, m0));
    let new = added_since(&h, &before);
    assert_eq!(kinds_of(&new), [ConstraintKind::Coincident(l1, m0)]);
    let joined = |h: &Harness| at(h, l1).distance(at(h, m0)) < 1e-6;
    assert!(joined(&h));
    // A point on a curve has the coincident badge, two points none (CST-12).
    h.frame(vec![]);
    assert_eq!(badges(&h, on).len(), 1);
    assert!(badges(&h, new[0].0).is_empty());
    // Both hold while the free end is dragged.
    drag_point(&mut h, m1, Vec2::new(50.0, -40.0));
    assert!(close(at(&h, m1), Vec2::new(50.0, -40.0)));
    assert!(joined(&h) && on_line(&h));
    delete_by_badge(&mut h, on);
}

#[test]
fn collinear_puts_the_later_lines_on_the_line_of_the_first() {
    let mut h = sketch();
    let a = line(&mut h, (-60.0, -10.0), (-20.0, -5.0));
    let b = line(&mut h, (0.0, 10.0), (40.0, 20.0));
    let c = circle(&mut h, (40.0, -40.0), 8.0);
    ribbon(&mut h, "Collinear");
    tap!(h, mid(&h, a));
    tap!(h, on_circle(&h, c, 90.0));
    assert_eq!(
        notice(&h),
        "Collinear takes two or more lines (not a circle)"
    );
    let before = constraints(&h);
    tap!(h, mid(&h, b));
    let new = added_since(&h, &before);
    assert_eq!(kinds_of(&new), [ConstraintKind::Collinear(a, b)]);
    let cid = new[0].0;
    let on_a = |h: &Harness| {
        let (p, d) = (seg(h, a).0, dir(h, a));
        let (r, s) = seg(h, b);
        d.perp_dot(r - p).abs() < 1e-6 && d.perp_dot(s - p).abs() < 1e-6
    };
    assert!(on_a(&h));
    assert!(close(seg(&h, a).0, Vec2::new(-60.0, -10.0)), "a stayed");
    // The tool goes on with the same reference (5.3).
    assert_eq!(h.app.sketch.constrain.picks, vec![a]);
    h.frame(vec![]);
    assert_eq!(badges(&h, cid).len(), 2, "one on each line");
    let (_, b1) = ends(&h, b);
    drag_point(&mut h, b1, Vec2::new(60.0, 50.0));
    assert!(on_a(&h));
    delete_by_badge(&mut h, cid);
}

#[test]
fn concentric_gives_the_later_circles_and_arcs_the_centre_of_the_first() {
    let mut h = sketch();
    let c1 = circle(&mut h, (-30.0, 0.0), 15.0);
    let a = arc(&mut h, (20.0, 10.0), (26.0, 10.0), (20.0, 16.0));
    let l = line(&mut h, (-60.0, -50.0), (-10.0, -50.0));
    ribbon(&mut h, "Concentric");
    tap!(h, on_circle(&h, c1, 45.0));
    tap!(h, mid(&h, l));
    assert_eq!(
        notice(&h),
        "Concentric takes two or more circles, arcs or ellipses (not a line)"
    );
    let before = constraints(&h);
    tap!(h, arc_mid(&h, a));
    let new = added_since(&h, &before);
    assert_eq!(kinds_of(&new), [ConstraintKind::Concentric(c1, a)]);
    let cid = new[0].0;
    let shared = |h: &Harness| centre(h, a).distance(centre(h, c1)) < 1e-6;
    assert!(shared(&h));
    assert!(
        close(centre(&h, c1), Vec2::new(-30.0, 0.0)),
        "the first stayed"
    );
    h.frame(vec![]);
    assert_eq!(badges(&h, cid).len(), 2);
    // Dragging the arc's end keeps it about the same centre.
    let (_, e) = ends(&h, a);
    drag_point(&mut h, e, Vec2::new(-38.0, 6.0));
    assert!(shared(&h));
    delete_by_badge(&mut h, cid);
}

#[test]
fn midpoint_puts_a_point_in_the_middle_of_a_line_or_an_arc() {
    let mut h = sketch();
    let l = line(&mut h, (-60.0, -20.0), (0.0, -20.0));
    let p = point(&mut h, (-20.0, 10.0));
    let a = arc(&mut h, (40.0, 0.0), (52.0, 0.0), (40.0, 12.0));
    let q = point(&mut h, (20.0, 40.0));
    let c = circle(&mut h, (-40.0, 45.0), 8.0);
    ribbon(&mut h, "Midpoint");
    // A circle has no middle.
    tap!(h, at(&h, p));
    tap!(h, on_circle(&h, c, 0.0));
    assert_eq!(
        notice(&h),
        "Midpoint takes a point, then a line or arc (not a circle)"
    );
    let before = constraints(&h);
    tap!(h, mid(&h, l));
    let new = added_since(&h, &before);
    assert_eq!(kinds_of(&new), [ConstraintKind::Midpoint(p, l)]);
    let on_line = new[0].0;
    assert!(at(&h, p).distance(mid(&h, l)) < 1e-6);
    assert!(
        close(seg(&h, l).0, Vec2::new(-60.0, -20.0)),
        "the line stayed"
    );
    // An arc, picked first this time: the point still moves.
    let before = constraints(&h);
    tap!(h, arc_mid(&h, a));
    tap!(h, at(&h, q));
    let new = added_since(&h, &before);
    assert_eq!(kinds_of(&new), [ConstraintKind::Midpoint(q, a)]);
    assert!(at(&h, q).distance(arc_mid(&h, a)) < 1e-6);
    // The triangle badge, on the point.
    h.frame(vec![]);
    let spec = sketch_glyphs::glyph_specs(h.sk())
        .into_iter()
        .find(|g| g.constraint == on_line)
        .unwrap();
    assert_eq!((spec.kind, spec.owner), (GlyphKind::Midpoint, p));
    assert_eq!(badges(&h, on_line).len(), 1);
    // The point stays in the middle while an end of the line is dragged.
    let (_, l1) = ends(&h, l);
    drag_point(&mut h, l1, Vec2::new(10.0, -40.0));
    assert!(at(&h, p).distance(mid(&h, l)) < 1e-6);
    let (_, a1) = ends(&h, a);
    drag_point(&mut h, a1, Vec2::new(30.0, 14.0));
    assert!(at(&h, q).distance(arc_mid(&h, a)) < 1e-6);
    delete_by_badge(&mut h, on_line);
}

#[test]
fn fix_unfix_locks_geometry_green_and_releases_it_when_applied_again() {
    let mut h = sketch();
    let l = line(&mut h, (-40.0, -20.0), (20.0, -10.0));
    ribbon(&mut h, "Fix/UnFix");
    // Projected geometry is fixed already.
    tap!(h, Vec2::ZERO);
    assert!(notice(&h).contains("projected geometry"), "{}", notice(&h));
    tap!(h, mid(&h, l));
    let fix = constraint_id(&h, &ConstraintKind::Fix(l));
    let (a, b) = ends(&h, l);
    assert_eq!((state(&h, l), state(&h, a)), (State::Fixed, State::Fixed));
    // The tool stays; the same pick releases it.
    tap!(h, mid(&h, l));
    assert!(!h.sk().constraints.contains_key(&fix));
    assert_ne!(state(&h, l), State::Fixed);
    // Fixed it cannot be dragged.
    tap!(h, mid(&h, l));
    let before = seg(&h, l);
    h.tool(SketchTool::Select);
    h.drag(at(&h, b), Vec2::new(40.0, 40.0));
    assert!(close(seg(&h, l).1, before.1), "fixed");
    // Its padlock badge deletes like any other; then it follows the cursor.
    let fix = constraint_id(&h, &ConstraintKind::Fix(l));
    delete_by_badge(&mut h, fix);
    drag_point(&mut h, b, Vec2::new(40.0, 40.0));
    assert!(close(at(&h, b), Vec2::new(40.0, 40.0)), "released");
}

#[test]
fn parallel_takes_two_lines_and_holds_while_a_line_is_dragged() {
    let mut h = sketch();
    let a = line(&mut h, (-50.0, -30.0), (10.0, -25.0));
    let b = line(&mut h, (-50.0, 10.0), (10.0, 30.0));
    let c = circle(&mut h, (45.0, 0.0), 10.0);
    ribbon(&mut h, "Parallel");
    assert_eq!(h.app.sketch.tool, tool(ConstraintTool::Parallel));
    assert_eq!(h.app.status, "Click the first line");
    tap!(h, mid(&h, a));
    assert_eq!(h.app.sketch.constrain.picks, vec![a]);
    // The line is shown picked, and the next pick is asked for.
    assert_eq!(h.app.status, "Click the second line");
    tap!(h, on_circle(&h, c, 45.0));
    assert_eq!(notice(&h), "Parallel takes two lines (not a circle)");
    assert_eq!(h.app.sketch.constrain.picks, vec![a]);
    let before = constraints(&h);
    tap!(h, mid(&h, b));
    let new = added_since(&h, &before);
    assert_eq!(kinds_of(&new), [ConstraintKind::Parallel(a, b)]);
    let cid = new[0].0;
    let parallel = |h: &Harness| dir(h, a).perp_dot(dir(h, b)).abs() < 1e-6;
    assert!(parallel(&h));
    // The first pick stays, the second turns.
    assert!(close(seg(&h, a).1, Vec2::new(10.0, -25.0)));
    h.frame(vec![]);
    assert_eq!(badges(&h, cid).len(), 2);
    let (_, b1) = ends(&h, b);
    drag_point(&mut h, b1, Vec2::new(20.0, 50.0));
    assert!(parallel(&h));
    delete_by_badge(&mut h, cid);
}

#[test]
fn perpendicular_takes_two_lines_or_a_line_and_a_circle() {
    let mut h = sketch();
    let a = line(&mut h, (-60.0, -30.0), (-10.0, -20.0));
    let b = line(&mut h, (-50.0, 10.0), (-20.0, 40.0));
    let c = circle(&mut h, (40.0, 10.0), 10.0);
    let d = line(&mut h, (10.0, -40.0), (30.0, -45.0));
    let p = point(&mut h, (10.0, 50.0));
    ribbon(&mut h, "Perpendicular");
    tap!(h, mid(&h, a));
    tap!(h, at(&h, p));
    assert_eq!(
        notice(&h),
        "Perpendicular takes two lines, or a line and an arc or circle (not a point)"
    );
    let before = constraints(&h);
    tap!(h, mid(&h, b));
    let new = added_since(&h, &before);
    assert_eq!(kinds_of(&new), [ConstraintKind::Perpendicular(a, b)]);
    let cid = new[0].0;
    let square = |h: &Harness| dir(h, a).dot(dir(h, b)).abs() < 1e-6;
    assert!(square(&h));
    // A line and a circle: the line runs through its centre.
    let before = constraints(&h);
    tap!(h, mid(&h, d));
    tap!(h, on_circle(&h, c, 90.0));
    let new = added_since(&h, &before);
    assert_eq!(kinds_of(&new), [ConstraintKind::Perpendicular(d, c)]);
    let through = |h: &Harness| dir(h, d).perp_dot(centre(h, c) - seg(h, d).0).abs() < 1e-6;
    assert!(through(&h));
    h.frame(vec![]);
    assert_eq!(badges(&h, cid).len(), 2);
    let (_, b1) = ends(&h, b);
    drag_point(&mut h, b1, Vec2::new(-40.0, 55.0));
    let (_, d1) = ends(&h, d);
    drag_point(&mut h, d1, Vec2::new(30.0, -30.0));
    assert!(square(&h) && through(&h));
    delete_by_badge(&mut h, cid);
}

#[test]
fn horizontal_vertical_makes_each_line_horizontal_or_vertical_by_its_direction() {
    let mut h = sketch();
    let flat = ray(&mut h, (-60.0, -30.0), 10.0, 40.0);
    let steep = ray(&mut h, (20.0, -40.0), 80.0, 40.0);
    let c = circle(&mut h, (-30.0, 30.0), 8.0);
    ribbon(&mut h, "Horizontal/Vertical");
    tap!(h, on_circle(&h, c, 0.0));
    assert_eq!(
        notice(&h),
        "Horizontal/Vertical takes a line, or two points (not a circle)"
    );
    let before = constraints(&h);
    tap!(h, mid(&h, flat));
    tap!(h, mid(&h, steep));
    let new = added_since(&h, &before);
    assert_eq!(
        kinds_of(&new),
        [
            ConstraintKind::Horizontal(flat),
            ConstraintKind::Vertical(steep)
        ]
    );
    let level = |h: &Harness| {
        let ((a, b), (c, d)) = (seg(h, flat), seg(h, steep));
        (a.y - b.y).abs() < 1e-6 && (c.x - d.x).abs() < 1e-6
    };
    assert!(level(&h));
    assert_eq!(
        h.app.sketch.tool,
        tool(ConstraintTool::HorizontalVertical),
        "the tool stays"
    );
    h.frame(vec![]);
    let hcid = new[0].0;
    assert_eq!(badges(&h, hcid).len(), 1);
    let (_, f1) = ends(&h, flat);
    drag_point(&mut h, f1, Vec2::new(0.0, -50.0));
    let (_, s1) = ends(&h, steep);
    drag_point(&mut h, s1, Vec2::new(40.0, 20.0));
    assert!(level(&h));
    delete_by_badge(&mut h, hcid);
}

#[test]
fn horizontal_vertical_lines_up_the_second_of_two_points_with_the_first() {
    let mut h = sketch();
    let p = point(&mut h, (-40.0, 10.0));
    let q = point(&mut h, (20.0, 16.0));
    let r = point(&mut h, (-30.0, -40.0));
    let s = point(&mut h, (-24.0, 30.0));
    let l = line(&mut h, (30.0, -40.0), (60.0, -30.0));
    ribbon(&mut h, "Horizontal/Vertical");
    tap!(h, at(&h, p));
    tap!(h, mid(&h, l));
    assert_eq!(
        notice(&h),
        "Horizontal/Vertical takes lines, or two points (not lines and points together)"
    );
    // P then Q, side by side: Q comes to P's height, P stays.
    let before = constraints(&h);
    tap!(h, at(&h, q));
    let new = added_since(&h, &before);
    assert_eq!(kinds_of(&new), [ConstraintKind::HorizontalPoints(p, q)]);
    let cid = new[0].0;
    assert!(close(at(&h, p), Vec2::new(-40.0, 10.0)));
    assert!((at(&h, q).y - 10.0).abs() < 1e-3);
    // R then S, one above the other: S comes over R.
    tap!(h, at(&h, r));
    tap!(h, at(&h, s));
    assert!(h.kinds().contains(&ConstraintKind::VerticalPoints(r, s)));
    assert!((at(&h, s).x - at(&h, r).x).abs() < 1e-6);
    assert!(close(at(&h, r), Vec2::new(-30.0, -40.0)));
    h.frame(vec![]);
    assert_eq!(badges(&h, cid).len(), 1);
    drag_point(&mut h, q, Vec2::new(30.0, 40.0));
    assert!((at(&h, q).y - at(&h, p).y).abs() < 1e-6);
    delete_by_badge(&mut h, cid);
}

#[test]
fn tangent_makes_a_line_or_an_arc_touch_a_circle() {
    let mut h = sketch();
    let l = line(&mut h, (-60.0, -30.0), (0.0, -30.0));
    let c = circle(&mut h, (-30.0, 0.0), 12.0);
    let m = line(&mut h, (20.0, 20.0), (60.0, 25.0));
    let a = arc(&mut h, (40.0, -30.0), (48.0, -30.0), (40.0, -22.0));
    let p = point(&mut h, (0.0, 40.0));
    ribbon(&mut h, "Tangent");
    tap!(h, at(&h, p));
    assert_eq!(
        notice(&h),
        "Tangent takes a line, arc or circle and an arc or circle it touches, or a spline or \
         conic and a curve ending where it does (not a point)"
    );
    // Two lines cannot be tangent.
    tap!(h, mid(&h, l));
    tap!(h, mid(&h, m));
    assert_eq!(
        notice(&h),
        "Two lines cannot be tangent: click an arc or a circle"
    );
    let before = constraints(&h);
    tap!(h, on_circle(&h, c, 90.0));
    let new = added_since(&h, &before);
    assert_eq!(kinds_of(&new), [ConstraintKind::Tangent(l, c)]);
    let cid = new[0].0;
    let touches = |h: &Harness| {
        let gap = dir(h, l).perp_dot(centre(h, c) - seg(h, l).0).abs();
        (gap - radius(h, c)).abs() < 1e-6
    };
    assert!(touches(&h));
    assert!(
        close(seg(&h, l).0, Vec2::new(-60.0, -30.0)),
        "the line stayed"
    );
    // An arc and a circle touch from outside.
    tap!(h, arc_mid(&h, a));
    tap!(h, on_circle(&h, c, 0.0));
    assert!(h.kinds().contains(&ConstraintKind::Tangent(a, c)));
    let apart = centre(&h, a).distance(centre(&h, c));
    assert!((apart - radius(&h, a) - radius(&h, c)).abs() < 1e-6);
    h.frame(vec![]);
    assert_eq!(badges(&h, cid).len(), 2);
    let (_, l1) = ends(&h, l);
    drag_point(&mut h, l1, Vec2::new(10.0, -45.0));
    assert!(touches(&h));
    delete_by_badge(&mut h, cid);
}

/// The outward unit tangent and the curvature vector of `curve` at its end
/// point `end`, measured on the evaluated curve.
fn end_frame(h: &Harness, curve: EntityId, end: EntityId) -> (Vec2, Vec2) {
    let sk = h.sk();
    let (first, _) = sk.curve_ends(curve).unwrap();
    let g = sk.curve(curve).unwrap();
    let at_start = first == end;
    let t = if at_start {
        g.interval.t0
    } else {
        g.interval.t1
    };
    let tangent = g.curve.deriv(t).normalize();
    let k = match &g.curve {
        cad_geom::Curve2::Circle(c) => {
            let p = g.curve.eval(t);
            (c.center - p) / (c.radius * c.radius)
        }
        cad_geom::Curve2::BSpline(n) => {
            let d = n.derivs(t, 2);
            let (d1, d2) = (d[1].truncate(), d[2].truncate());
            (d2 - tangent * d2.dot(tangent)) / d1.length_squared()
        }
        _ => Vec2::ZERO,
    };
    (if at_start { -tangent } else { tangent }, k)
}

/// The Curvature tool, and CST-06: a control point spline and an arc that
/// meet end to end become G2 continuous. (Fit point splines are refused:
/// their curvature is not related to their points yet.)
#[test]
fn cst_06_curvature_makes_a_spline_and_a_connected_arc_g2_continuous() {
    let mut h = sketch();
    let s = first(
        &h.app
            .run(
                "sketch.spline",
                json!({"points": [[-40.0, 0.0], [-20.0, 10.0], [0.0, 0.0]], "mode": "control_point"}),
            )
            .unwrap(),
    );
    // Clockwise into the arc from the spline's end at (0, 0).
    let a = arc(&mut h, (0.0, -10.0), (10.0, -10.0), (0.0, 0.0));
    let (_, a_end) = ends(&h, a);
    let s_end = *h.sk().spline_points(s).last().unwrap();
    h.app
        .run(
            "sketch.constrain",
            json!({"kind": "coincident", "entities": [s_end.0, a_end.0]}),
        )
        .unwrap();
    ribbon(&mut h, "Curvature");
    assert_eq!(h.app.sketch.tool, tool(ConstraintTool::Curvature));
    let before = constraints(&h);
    // The spline's middle, then the arc.
    tap!(h, Vec2::new(-20.0, 5.0));
    tap!(h, arc_mid(&h, a));
    let new = added_since(&h, &before);
    assert_eq!(kinds_of(&new), [ConstraintKind::Curvature(s, a)]);
    assert_eq!(solve_status(&h), SolveStatus::Ok);
    let (ts, ks) = end_frame(&h, s, s_end);
    let (ta, ka) = end_frame(&h, a, a_end);
    assert!((ts + ta).length() < 1e-6, "not tangent: {ts:?} {ta:?}");
    assert!(
        (ks - ka).length() < 1e-6 * ks.length().max(ka.length()),
        "curvature {ks:?} vs {ka:?}"
    );
    // The spline was the reference: its control points stayed.
    assert!(close(
        h.sk().point(h.sk().spline_points(s)[1]).unwrap(),
        Vec2::new(-20.0, 10.0)
    ));
    h.frame(vec![]);
    assert_eq!(badges(&h, new[0].0).len(), 2);
    // A fit point spline is refused with the reason.
    h.key(Key::Escape);
    let fit = first(
        &h.app
            .run(
                "sketch.spline",
                json!({"points": [[-40.0, 40.0], [-20.0, 50.0], [0.0, 40.0]]}),
            )
            .unwrap(),
    );
    // On the curve between its fit points (not on a point).
    let g = h.sk().curve(fit).unwrap();
    let on_fit = g
        .curve
        .eval(g.interval.t0 + 0.25 * (g.interval.t1 - g.interval.t0));
    ribbon(&mut h, "Curvature");
    tap!(h, on_fit);
    assert!(notice(&h).contains("fit point spline"), "{}", notice(&h));
}

#[test]
fn equal_gives_the_later_lines_or_circles_the_size_of_the_first() {
    let mut h = sketch();
    let a = line(&mut h, (-60.0, -30.0), (-20.0, -30.0));
    let b = line(&mut h, (-60.0, 0.0), (-45.0, 8.0));
    let c = line(&mut h, (-60.0, 30.0), (-50.0, 30.0));
    let k = circle(&mut h, (30.0, 0.0), 10.0);
    let m = circle(&mut h, (40.0, 40.0), 4.0);
    ribbon(&mut h, "Equal");
    tap!(h, mid(&h, a));
    tap!(h, on_circle(&h, k, 0.0));
    assert_eq!(
        notice(&h),
        "Equal takes lines, or arcs and circles, not both"
    );
    let before = constraints(&h);
    tap!(h, mid(&h, b));
    tap!(h, mid(&h, c));
    let new = added_since(&h, &before);
    assert_eq!(
        kinds_of(&new),
        [ConstraintKind::Equal(a, b), ConstraintKind::Equal(a, c)]
    );
    let same = |h: &Harness| {
        (length(h, b) - length(h, a)).abs() < 1e-6 && (length(h, c) - length(h, a)).abs() < 1e-6
    };
    assert!(same(&h));
    assert!(
        (length(&h, a) - 40.0).abs() < 1e-3,
        "the reference kept its size"
    );
    // Esc drops the reference; circles take a radius.
    h.key(Key::Escape);
    assert!(h.app.sketch.constrain.picks.is_empty());
    tap!(h, on_circle(&h, k, 0.0));
    tap!(h, on_circle(&h, m, 0.0));
    assert!(h.kinds().contains(&ConstraintKind::Equal(k, m)));
    assert!((radius(&h, m) - radius(&h, k)).abs() < 1e-6);
    let cid = new[0].0;
    h.frame(vec![]);
    assert_eq!(badges(&h, cid).len(), 2);
    let (_, b1) = ends(&h, b);
    drag_point(&mut h, b1, Vec2::new(-10.0, 15.0));
    assert!(same(&h));
    delete_by_badge(&mut h, cid);
}

#[test]
fn symmetry_mirrors_two_points_lines_or_circles_about_the_line() {
    let mut h = sketch();
    let axis = line(&mut h, (0.0, -55.0), (0.0, 55.0));
    let p = point(&mut h, (-30.0, 20.0));
    let q = point(&mut h, (25.0, 26.0));
    let a = line(&mut h, (-50.0, -40.0), (-20.0, -10.0));
    let b = line(&mut h, (22.0, -12.0), (48.0, -38.0));
    ribbon(&mut h, "Symmetry");
    // A point and a line are no pair.
    tap!(h, at(&h, p));
    tap!(h, mid(&h, a));
    assert_eq!(
        notice(&h),
        "Symmetry takes two points, lines or arcs/circles, then the line of symmetry (two \
         of the same kind)"
    );
    tap!(h, at(&h, q));
    // (The status bar shows the refusal for a few seconds, then this.)
    assert_eq!(
        h.app.sketch.constrain.hint,
        Some("Click the line of symmetry")
    );
    let before = constraints(&h);
    tap!(h, along(&h, axis, 0.8));
    let new = added_since(&h, &before);
    assert_eq!(kinds_of(&new), [ConstraintKind::Symmetric(p, q, axis)]);
    let cid = new[0].0;
    let mirrored = |h: &Harness| at(h, q).distance(mirror(h, axis, at(h, p))) < 1e-6;
    assert!(mirrored(&h));
    // Two lines: their ends mirror each other.
    tap!(h, mid(&h, a));
    tap!(h, mid(&h, b));
    tap!(h, along(&h, axis, 0.8));
    assert!(h.kinds().contains(&ConstraintKind::Symmetric(a, b, axis)));
    let (a0, a1) = seg(&h, a);
    let (b0, b1) = seg(&h, b);
    assert!(b1.distance(mirror(&h, axis, a0)) < 1e-6);
    assert!(b0.distance(mirror(&h, axis, a1)) < 1e-6);
    h.frame(vec![]);
    assert_eq!(badges(&h, cid).len(), 2, "on both points");
    drag_point(&mut h, p, Vec2::new(-40.0, 40.0));
    assert!(mirrored(&h));
    delete_by_badge(&mut h, cid);
}

// ---------------------------------------------------------------------
// 11.12 Constraints (CST)
// ---------------------------------------------------------------------

#[test]
fn cst_01_horizontal_vertical_makes_a_10_degree_line_horizontal_and_an_80_degree_one_vertical() {
    let mut h = sketch();
    let flat = ray(&mut h, (-50.0, -20.0), 10.0, 40.0);
    let steep = ray(&mut h, (30.0, -30.0), 80.0, 40.0);
    ribbon(&mut h, "Horizontal/Vertical");
    tap!(h, mid(&h, flat));
    tap!(h, mid(&h, steep));
    let ((a, b), (c, d)) = (seg(&h, flat), seg(&h, steep));
    assert!((a.y - b.y).abs() < 1e-6, "horizontal: {a:?} {b:?}");
    assert!((c.x - d.x).abs() < 1e-6, "vertical: {c:?} {d:?}");
    let k = h.kinds();
    assert!(k.contains(&ConstraintKind::Horizontal(flat)));
    assert!(k.contains(&ConstraintKind::Vertical(steep)));
}

#[test]
fn cst_02_horizontal_vertical_on_two_points_moves_the_second_into_line_with_the_first() {
    let mut h = sketch();
    let p1 = point(&mut h, (-40.0, 10.0));
    let p2 = point(&mut h, (10.0, 18.0));
    let q1 = point(&mut h, (-40.0, -30.0));
    let q2 = point(&mut h, (10.0, -22.0));
    ribbon(&mut h, "Horizontal/Vertical");
    tap!(h, at(&h, p1));
    tap!(h, at(&h, p2));
    assert!(close(at(&h, p1), Vec2::new(-40.0, 10.0)), "the first stays");
    assert!((at(&h, p2).y - 10.0).abs() < 1e-3, "the second lines up");
    // Picked the other way round, the other point moves.
    tap!(h, at(&h, q2));
    tap!(h, at(&h, q1));
    assert!(close(at(&h, q2), Vec2::new(10.0, -22.0)));
    assert!((at(&h, q1).y + 22.0).abs() < 1e-3);
}

#[test]
fn cst_03_equal_a_then_b_then_c_gives_b_and_c_the_size_of_a_in_one_tool_run() {
    let mut h = sketch();
    let a = line(&mut h, (-50.0, -30.0), (-10.0, -30.0));
    let b = line(&mut h, (-50.0, 0.0), (-30.0, 0.0));
    let c = line(&mut h, (-50.0, 30.0), (-40.0, 30.0));
    ribbon(&mut h, "Equal");
    for l in [a, b, c] {
        tap!(h, mid(&h, l));
        assert_eq!(h.app.sketch.tool, tool(ConstraintTool::Equal), "one run");
    }
    assert!((length(&h, a) - 40.0).abs() < 1e-3, "A keeps its size");
    assert!((length(&h, b) - length(&h, a)).abs() < 1e-6);
    assert!((length(&h, c) - length(&h, a)).abs() < 1e-6);
}

#[test]
fn cst_04_concentric_arc_a_then_arc_b_moves_the_centre_of_b_onto_that_of_a() {
    let mut h = sketch();
    let a = arc(&mut h, (-30.0, 0.0), (-15.0, 0.0), (-30.0, 15.0));
    let b = arc(&mut h, (30.0, 10.0), (36.0, 10.0), (30.0, 16.0));
    ribbon(&mut h, "Concentric");
    tap!(h, arc_mid(&h, a));
    tap!(h, arc_mid(&h, b));
    assert!(close(centre(&h, a), Vec2::new(-30.0, 0.0)), "A stays");
    assert!(
        centre(&h, b).distance(centre(&h, a)) < 1e-6,
        "B moved onto A"
    );
}

#[test]
fn cst_05_symmetry_two_points_then_a_line_makes_the_points_mirror_images() {
    let mut h = sketch();
    let axis = line(&mut h, (0.0, -40.0), (0.0, 40.0));
    let p = point(&mut h, (-25.0, 15.0));
    let q = point(&mut h, (30.0, 22.0));
    ribbon(&mut h, "Symmetry");
    tap!(h, at(&h, p));
    tap!(h, at(&h, q));
    tap!(h, along(&h, axis, 0.8));
    assert!(at(&h, q).distance(mirror(&h, axis, at(&h, p))) < 1e-6);
    assert!(close(at(&h, p), Vec2::new(-25.0, 15.0)), "the first stays");
    assert!(h.kinds().contains(&ConstraintKind::Symmetric(p, q, axis)));
}

#[test]
fn cst_07_fix_unfix_turns_a_line_green_holds_it_and_releases_it_when_applied_again() {
    let mut h = sketch();
    let l = line(&mut h, (-40.0, -10.0), (30.0, 10.0));
    let (_, b) = ends(&h, l);
    // Selection first: the line, then the button.
    tap!(h, mid(&h, l));
    assert_eq!(h.selected(), vec![l]);
    ribbon(&mut h, "Fix/UnFix");
    assert_eq!(h.app.sketch.tool, SketchTool::Select, "applied at once");
    assert_eq!(state(&h, l), State::Fixed, "green");
    let before = seg(&h, l);
    h.drag(mid(&h, l), mid(&h, l) + Vec2::new(0.0, 20.0));
    h.drag(at(&h, b), Vec2::new(40.0, 40.0));
    let now = seg(&h, l);
    assert!(
        close(now.0, before.0) && close(now.1, before.1),
        "it cannot be dragged"
    );
    // Applied again it releases the line, which then follows a drag.
    tap!(h, mid(&h, l));
    ribbon(&mut h, "Fix/UnFix");
    assert_ne!(state(&h, l), State::Fixed);
    assert!(!h.kinds().contains(&ConstraintKind::Fix(l)));
    h.drag(at(&h, b), Vec2::new(40.0, 40.0));
    assert!(close(at(&h, b), Vec2::new(40.0, 40.0)));
}

#[test]
fn cst_08_midpoint_a_point_then_a_line_puts_the_point_in_the_middle_with_a_triangle_badge() {
    let mut h = sketch();
    let p = point(&mut h, (-10.0, 25.0));
    let l = line(&mut h, (-50.0, -10.0), (30.0, -10.0));
    ribbon(&mut h, "Midpoint");
    tap!(h, at(&h, p));
    tap!(h, mid(&h, l));
    assert!(at(&h, p).distance(Vec2::new(-10.0, -10.0)) < 1e-3);
    let cid = constraint_id(&h, &ConstraintKind::Midpoint(p, l));
    h.frame(vec![]);
    assert_eq!(badges(&h, cid).len(), 1);
    let kind = sketch_glyphs::glyph_specs(h.sk())
        .into_iter()
        .find(|g| g.constraint == cid)
        .map(|g| g.kind);
    assert_eq!(kind, Some(GlyphKind::Midpoint), "the triangle");
}

#[test]
fn cst_09_a_constraint_tool_stays_active_for_the_next_pair_until_esc() {
    let mut h = sketch();
    let a = line(&mut h, (-50.0, -30.0), (-10.0, -25.0));
    let b = line(&mut h, (-50.0, -5.0), (-10.0, 5.0));
    let c = line(&mut h, (10.0, 5.0), (50.0, 15.0));
    let d = line(&mut h, (10.0, 25.0), (50.0, 30.0));
    ribbon(&mut h, "Parallel");
    tap!(h, mid(&h, a));
    tap!(h, mid(&h, b));
    assert_eq!(h.app.sketch.tool, tool(ConstraintTool::Parallel));
    assert!(
        h.app.sketch.constrain.picks.is_empty(),
        "the next pair starts"
    );
    tap!(h, mid(&h, c));
    tap!(h, mid(&h, d));
    let k = h.kinds();
    assert!(k.contains(&ConstraintKind::Parallel(a, b)));
    assert!(k.contains(&ConstraintKind::Parallel(c, d)));
    // Esc drops a pick in progress first, then leaves the tool.
    tap!(h, mid(&h, a));
    h.key(Key::Escape);
    assert!(h.app.sketch.constrain.picks.is_empty());
    assert_eq!(h.app.sketch.tool, tool(ConstraintTool::Parallel));
    h.key(Key::Escape);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
}

#[test]
fn cst_10_two_selected_lines_offer_only_the_constraints_two_lines_take() {
    let mut h = sketch();
    let a = line(&mut h, (-50.0, -20.0), (0.0, -10.0));
    let b = line(&mut h, (-50.0, 20.0), (0.0, 35.0));
    tap!(h, mid(&h, a));
    h.click_with(mid(&h, b), Modifiers::COMMAND);
    assert_eq!(h.selected(), vec![a, b]);
    h.right_click(Vec2::new(30.0, 0.0));
    for offered in [
        "Horizontal/Vertical",
        "Equal",
        "Parallel",
        "Perpendicular",
        "Fix/UnFix",
        "Collinear",
    ] {
        assert!(h.shows(offered), "{offered} is offered");
    }
    for not in [
        "Coincident",
        "Tangent",
        "Midpoint",
        "Concentric",
        "Symmetry",
        "Curvature",
    ] {
        assert!(!h.shows(not), "{not} is not for two lines");
    }
    h.click_text("Perpendicular");
    assert!(dir(&h, a).dot(dir(&h, b)).abs() < 1e-6);
}

#[test]
fn cst_11_del_deletes_the_selected_constraint_badge() {
    let mut h = sketch();
    let l = ray(&mut h, (-30.0, -10.0), 5.0, 50.0);
    ribbon(&mut h, "Horizontal/Vertical");
    tap!(h, mid(&h, l));
    let cid = constraint_id(&h, &ConstraintKind::Horizontal(l));
    delete_by_badge(&mut h, cid);
    assert_eq!(h.lines().len(), 1);
}

#[test]
fn cst_12_coincident_points_show_no_badge_and_a_point_on_a_curve_the_coincident_one() {
    let mut h = sketch();
    // A chain drawn with the Line tool: its corner is two points held
    // together by a coincident constraint.
    h.key(Key::L);
    tap!(h, Vec2::new(-40.0, -20.0));
    tap!(h, Vec2::new(0.0, -20.0));
    tap!(h, Vec2::new(10.0, 20.0));
    h.key(Key::Escape);
    h.key(Key::Escape);
    let (joint, corner) = constraints(&h)
        .into_iter()
        .find_map(|(id, k)| match k {
            ConstraintKind::Coincident(a, _) => Some((id, a)),
            _ => None,
        })
        .expect("the corner");
    h.frame(vec![]);
    assert!(badges(&h, joint).is_empty(), "no badge for two points");
    // A point put on a curve shows the coincident badge (the line picked
    // first stays, the point moves onto it).
    let p = point(&mut h, (-20.0, 20.0));
    let base = h.lines()[0].0;
    ribbon(&mut h, "Coincident");
    tap!(h, along(&h, base, 0.25));
    tap!(h, at(&h, p));
    assert!((at(&h, p).y + 20.0).abs() < 1e-3, "{:?}", at(&h, p));
    let on = constraint_id(&h, &ConstraintKind::PointOnCurve(p, base));
    h.frame(vec![]);
    assert_eq!(badges(&h, on).len(), 1);
    let kind = sketch_glyphs::glyph_specs(h.sk())
        .into_iter()
        .find(|g| g.constraint == on)
        .map(|g| g.kind);
    assert_eq!(kind, Some(GlyphKind::Coincident));
    // Right-click the corner > Delete Coincident lets its points separate.
    h.tool(SketchTool::Select);
    h.right_click(at(&h, corner));
    h.click_text("Delete Coincident");
    assert!(!h.sk().constraints.contains_key(&joint));
}

#[test]
fn cst_13_a_conflicting_parallel_or_horizontal_on_a_defined_rectangle_is_refused_with_a_warning() {
    let mut h = sketch();
    let r = h
        .app
        .run(
            "sketch.rectangle",
            json!({"corner1": [-40.0, -20.0], "corner2": [20.0, 20.0]}),
        )
        .unwrap();
    let sides: Vec<EntityId> = r["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| EntityId(e.as_u64().unwrap() as u32))
        .collect();
    let (bottom, right, top) = (sides[0], sides[1], sides[2]);
    let (corner, _) = ends(&h, bottom);
    h.app
        .run(
            "sketch.constrain",
            json!({"kind": "fix", "entities": [corner.0]}),
        )
        .unwrap();
    for s in [bottom, right] {
        h.app
            .run(
                "sketch.constrain",
                json!({"kind": "length", "entities": [s.0]}),
            )
            .unwrap();
    }
    let dof = |h: &Harness| {
        h.app
            .session
            .document
            .solved_sketch(h.sketch)
            .unwrap()
            .solve
            .dof
    };
    assert_eq!(dof(&h), 0, "fully constrained");
    let before = h.kinds();
    // Parallel between the bottom and the right side conflicts.
    tap!(h, mid(&h, bottom));
    h.click_with(mid(&h, right), Modifiers::COMMAND);
    h.right_click(Vec2::new(-10.0, 5.0));
    h.click_text("Parallel");
    let warning = notice(&h);
    assert!(
        warning.starts_with("The Parallel constraint conflicts with the existing constraints"),
        "{warning}"
    );
    assert_eq!(h.kinds(), before, "not added");
    // Horizontal on the vertical side, from the command search, conflicts.
    tap!(h, mid(&h, right));
    h.key(Key::Space);
    h.text("horizontal constraint");
    let titles = crate::dialogs::palette_titles(&h.app);
    assert_eq!(
        titles.first().map(String::as_str),
        Some("Horizontal constraint"),
        "{titles:?}"
    );
    h.key(Key::Enter);
    assert!(notice(&h).contains("conflicts"), "{}", notice(&h));
    // Parallel between the bottom and the top is implied already: it would
    // over-constrain the sketch.
    tap!(h, mid(&h, bottom));
    h.click_with(mid(&h, top), Modifiers::COMMAND);
    h.right_click(Vec2::new(-10.0, 5.0));
    h.click_text("Parallel");
    assert!(notice(&h).contains("over-constrain"), "{}", notice(&h));
    assert_eq!(h.kinds(), before);
    assert_eq!(solve_status(&h), SolveStatus::Ok);
}

#[test]
#[ignore = "AutoConstrain applies its constraints at once: no dialog of result tiles, purple \
            suggestions or lock status yet (sketch.auto_constrain, out of scope of this audit)"]
fn cst_14_autoconstrain_opens_result_tiles_with_purple_suggestions_and_ok_adds_them() {
    let mut h = sketch();
    line(&mut h, (-40.0, -20.0), (20.0, -19.999));
    h.app.run("sketch.auto_constrain", json!({})).unwrap();
    h.frame(vec![]);
    assert!(
        h.shows("AutoConstrain") && h.shows("Result 1"),
        "{:?}",
        h.texts
    );
}

// ---------------------------------------------------------------------
// 11.13 Dimensions (DIM): the ones dimension_tests does not prove
// ---------------------------------------------------------------------

#[test]
#[ignore = "no Pick Circle/Arc Tangent option: a distance to a circle or arc is measured from \
            its centre"]
fn dim_08_pick_circle_arc_tangent_measures_from_a_line_to_the_tangent_point() {
    let mut h = sketch();
    let l = line(&mut h, (-40.0, -20.0), (40.0, -20.0));
    let c = circle(&mut h, (0.0, 20.0), 10.0);
    h.key(Key::D);
    tap!(h, mid(&h, l));
    tap!(h, on_circle(&h, c, 90.0));
    h.right_click(Vec2::new(50.0, 0.0));
    h.click_text("Pick Circle/Arc Tangent");
    tap!(h, Vec2::new(50.0, 0.0));
    let d = h
        .kinds()
        .into_iter()
        .find_map(|k| k.value())
        .expect("a dimension");
    assert!(
        (d - 30.0).abs() < 1e-6,
        "to the near side of the circle: {d}"
    );
}

#[test]
fn dim_09_a_line_10_from_a_centerline_is_dimensioned_20() {
    let mut h = sketch();
    let axis = line(&mut h, (0.0, -40.0), (0.0, 40.0));
    let l = line(&mut h, (10.0, -30.0), (10.0, 30.0));
    h.app
        .run("sketch.centerline", json!({"entities": [axis.0]}))
        .unwrap();
    h.key(Key::D);
    // (The axis's middle is the sketch origin: pick it higher up.)
    tap!(h, Vec2::new(0.0, 20.0));
    tap!(h, mid(&h, l));
    tap!(h, Vec2::new(5.0, 50.0));
    let k = h
        .kinds()
        .into_iter()
        .find(|k| k.value().is_some())
        .expect("a dimension");
    assert!(
        matches!(k, ConstraintKind::LinearDiameter(_, a, d) if a == axis && (d - 20.0).abs() < 1e-6),
        "{k:?}"
    );
    // Its value drives the line: with the axis fixed and the line vertical,
    // 30 puts it 15 from the axis.
    let cid = *h.sk().constraints.keys().last().unwrap();
    for (kind, e) in [("fix", axis), ("vertical", l)] {
        h.app
            .run("sketch.constrain", json!({"kind": kind, "entities": [e.0]}))
            .unwrap();
    }
    h.app
        .run(
            "sketch.set_dimension",
            json!({"constraint": cid.0, "value": 30.0}),
        )
        .unwrap();
    let (a, b) = seg(&h, l);
    assert!(
        (a.x - 15.0).abs() < 1e-6 && (b.x - 15.0).abs() < 1e-6,
        "{a:?} {b:?}"
    );
}

#[test]
#[ignore = "the Parameters dialog has no Favorites; Width=50 does create the user parameter \
            (dimension_tests::width_equals_50_creates_a_parameter_in_the_value_box_and_while_drawing)"]
fn dim_11_width_equals_50_in_the_value_box_makes_a_favourite_parameter() {
    let mut h = sketch();
    let l = line(&mut h, (-30.0, -10.0), (30.0, -10.0));
    h.key(Key::D);
    tap!(h, mid(&h, l));
    tap!(h, Vec2::new(0.0, 5.0));
    h.frame(vec![Event::Text("Width=50".into())]);
    h.key(Key::Enter);
    assert!(
        h.app
            .session
            .document
            .parameters()
            .items
            .contains_key("Width")
    );
    todo!("check that Width is among the Favorites of the Parameters dialog");
}

// ---------------------------------------------------------------------
// 11.14 Selection, dragging, marking menu, shortcuts (SEL, KEY)
// ---------------------------------------------------------------------

#[test]
fn sel_04_holding_the_button_over_overlapping_entities_lists_them_in_select_other() {
    let mut h = sketch();
    let a = line(&mut h, (-30.0, 0.0), (30.0, 0.0));
    let b = line(&mut h, (-30.0, 0.2), (30.0, 0.3));
    let p = h.pos(Vec2::new(10.0, 0.1));
    h.frame(vec![Event::PointerMoved(p)]);
    h.button(p, true);
    for _ in 0..40 {
        h.frame(vec![]);
    }
    assert!(h.shows("Select Other") && h.shows("Depth") && h.shows("Parents"));
    // Releasing the press that opened the list selects nothing.
    h.button(p, false);
    h.frame(vec![]);
    assert!(h.selected().is_empty());
    let so = h
        .app
        .sketch
        .select_other
        .clone()
        .expect("the list stays open");
    assert!(so.candidates.contains(&a) && so.candidates.contains(&b));
    // Hovering a row highlights its entity; a click selects it.
    let row = crate::ui::marked(&h.ctx, ("select_other", b.0.to_string())).expect("a row");
    h.frame(vec![Event::PointerMoved(row.center())]);
    h.frame(vec![]);
    assert_eq!(h.app.sketch.hover_entity, Some(b));
    h.click_px(row.center());
    assert_eq!(h.selected(), vec![b]);
    assert!(h.app.sketch.select_other.is_none());
    // Esc closes it; a quick click does not open it.
    h.frame(vec![Event::PointerMoved(p)]);
    h.button(p, true);
    for _ in 0..40 {
        h.frame(vec![]);
    }
    h.button(p, false);
    assert!(h.app.sketch.select_other.is_some());
    h.key(Key::Escape);
    assert!(h.app.sketch.select_other.is_none());
    assert_eq!(h.selected(), vec![b], "Esc leaves the selection");
    h.click(Vec2::new(10.0, 0.1));
    assert!(h.app.sketch.select_other.is_none());
    // A single entity under the cursor opens nothing.
    let q = h.pos(Vec2::new(-20.0, 40.0));
    line(&mut h, (-30.0, 40.0), (30.0, 40.0));
    h.frame(vec![Event::PointerMoved(q)]);
    h.button(q, true);
    for _ in 0..40 {
        h.frame(vec![]);
    }
    h.button(q, false);
    assert!(h.app.sketch.select_other.is_none());
}

#[test]
fn sel_05_dragging_a_side_of_a_free_rectangle_keeps_its_right_angles_and_corners() {
    let mut h = sketch();
    h.key(Key::R);
    tap!(h, Vec2::new(-40.0, -20.0));
    tap!(h, Vec2::new(20.0, 20.0));
    h.key(Key::Escape);
    let lines = h.lines();
    assert_eq!(lines.len(), 4);
    let top = lines
        .iter()
        .find(|(_, a, b)| a.y > 10.0 && b.y > 10.0)
        .unwrap()
        .0;
    let depth = h.undo_depth();
    h.tool(SketchTool::Select);
    h.drag(mid(&h, top), mid(&h, top) + Vec2::new(5.0, 15.0));
    // The side followed the cursor...
    let (a, b) = seg(&h, top);
    assert!(
        (a.y - 35.0).abs() < 1e-3 && (b.y - 35.0).abs() < 1e-3,
        "{a:?} {b:?}"
    );
    // ...and every side is still horizontal or vertical, the corners joined.
    let now = h.lines();
    for (l, a, b) in &now {
        assert!(
            (a.x - b.x).abs() < 1e-6 || (a.y - b.y).abs() < 1e-6,
            "{l:?}"
        );
        for p in [a, b] {
            let meets = now
                .iter()
                .filter(|(m, c, d)| m != l && (c.distance(*p) < 1e-6 || d.distance(*p) < 1e-6))
                .count();
            assert_eq!(meets, 1, "the corner at {p:?} is joined");
        }
    }
    assert_eq!(solve_status(&h), SolveStatus::Ok);
    assert_eq!(h.undo_depth(), depth + 1, "one undo step");
}

#[test]
fn sel_06_fully_constrained_geometry_does_not_move_when_dragged() {
    let mut h = sketch();
    // A circle with a fixed centre and a diameter, a fixed line, a fixed
    // point.
    let c = circle(&mut h, (-30.0, 0.0), 10.0);
    let cp = h.sk().center_of(c).unwrap();
    let l = line(&mut h, (10.0, -20.0), (40.0, 10.0));
    let p = point(&mut h, (20.0, 30.0));
    for (kind, e) in [("fix", cp), ("diameter", c), ("fix", l), ("fix", p)] {
        h.app
            .run("sketch.constrain", json!({"kind": kind, "entities": [e.0]}))
            .unwrap();
    }
    let before = h.sk().clone();
    let depth = h.undo_depth();
    h.tool(SketchTool::Select);
    h.drag(on_circle(&h, c, 0.0), Vec2::new(-5.0, 10.0));
    h.drag(mid(&h, l), mid(&h, l) + Vec2::new(10.0, 10.0));
    h.drag(at(&h, p), Vec2::new(30.0, 40.0));
    for (id, _) in before.points() {
        assert!(
            h.sk()
                .point(id)
                .unwrap()
                .distance(before.point(id).unwrap())
                < 1e-9,
            "{id:?} moved"
        );
    }
    assert!((radius(&h, c) - 10.0).abs() < 1e-9);
    assert_eq!(h.undo_depth(), depth, "nothing happened, nothing to undo");
}

#[test]
fn sel_06_select_is_not_move_a_circle_dragged_by_its_rim_changes_size() {
    let mut h = sketch();
    let c = circle(&mut h, (-20.0, 10.0), 10.0);
    let depth = h.undo_depth();
    h.tool(SketchTool::Select);
    h.drag(on_circle(&h, c, 0.0), Vec2::new(-2.0, 10.0));
    assert!((radius(&h, c) - 18.0).abs() < 1e-3, "{}", radius(&h, c));
    assert!(
        close(centre(&h, c), Vec2::new(-20.0, 10.0)),
        "the centre stayed"
    );
    assert_eq!(h.selected(), vec![c]);
    assert_eq!(h.undo_depth(), depth + 1, "one undo step");
    assert!(h.app.session.document.undo());
    h.app.session.regenerate();
    h.frame(vec![]);
    assert!((radius(&h, c) - 10.0).abs() < 1e-9);
    // With its diameter held the circle moves so that its rim follows.
    h.app
        .run(
            "sketch.constrain",
            json!({"kind": "diameter", "entities": [c.0]}),
        )
        .unwrap();
    h.drag(on_circle(&h, c, 0.0), Vec2::new(0.0, 10.0));
    assert!((radius(&h, c) - 10.0).abs() < 1e-6);
    assert!(
        centre(&h, c).distance(Vec2::new(-10.0, 10.0)) < 0.05,
        "{:?}",
        centre(&h, c)
    );
}

#[test]
fn sel_06_select_is_not_move_an_arc_bulges_and_a_selection_moves_together() {
    let mut h = sketch();
    // Half a circle from (-10, -20) over (-20, -10) to (-30, -20).
    let a = arc(&mut h, (-20.0, -20.0), (-10.0, -20.0), (-30.0, -20.0));
    let (s, e) = ends(&h, a);
    h.tool(SketchTool::Select);
    h.drag(Vec2::new(-20.0, -10.0), Vec2::new(-20.0, -15.0));
    assert!(close(at(&h, s), Vec2::new(-10.0, -20.0)), "the ends stay");
    assert!(close(at(&h, e), Vec2::new(-30.0, -20.0)));
    assert!(
        arc_mid(&h, a).distance(Vec2::new(-20.0, -15.0)) < 1e-2,
        "{:?}",
        arc_mid(&h, a)
    );
    // A circle that is part of a larger selection moves with it, its size
    // kept.
    let c = circle(&mut h, (30.0, 10.0), 8.0);
    let l = line(&mut h, (10.0, -30.0), (40.0, -30.0));
    tap!(h, mid(&h, l));
    h.click_with(on_circle(&h, c, 90.0), Modifiers::COMMAND);
    assert_eq!(h.selected(), vec![l, c]);
    h.drag(
        on_circle(&h, c, 0.0),
        on_circle(&h, c, 0.0) + Vec2::new(5.0, 5.0),
    );
    assert!((radius(&h, c) - 8.0).abs() < 1e-9);
    assert!(close(centre(&h, c), Vec2::new(35.0, 15.0)));
    assert!(
        close(seg(&h, l).0, Vec2::new(15.0, -25.0)),
        "the line moved along"
    );
}

#[test]
fn sel_08_the_marking_menu_shows_the_specified_first_ring_and_sketch_sub_ring() {
    let mut h = sketch();
    h.right_click(Vec2::new(10.0, 10.0));
    for t in [
        "Repeat last command",
        "PressPull",
        "Redo",
        "Hole",
        "Sketch",
        "Move/Copy",
        "Undo",
        "Delete",
    ] {
        assert!(h.shows(t), "{t} in the first ring");
    }
    h.click_text("Sketch");
    for t in [
        "Finish Sketch",
        "2-Point Rectangle",
        "Fit Point Spline",
        "Project",
        "Line",
        "Offset",
        "Sketch Dimension",
        "Center Diameter Circle",
    ] {
        assert!(h.shows(t), "{t} in the Sketch sub-ring");
    }
}

#[test]
fn key_01_l_r_c_d_t_o_p_and_x_run_their_tools() {
    use crate::sketch_tools::{CircleMode, LineMode, ProjectMode, RectangleMode};
    let mut h = sketch();
    for (key, want) in [
        (Key::L, SketchTool::Line(LineMode::TwoPoint)),
        (Key::R, SketchTool::Rectangle(RectangleMode::TwoPoint)),
        (Key::C, SketchTool::Circle(CircleMode::CenterDiameter)),
        (Key::D, SketchTool::Dimension),
        (Key::T, SketchTool::Trim),
        (Key::O, SketchTool::Offset),
        (Key::P, SketchTool::Project(ProjectMode::Project)),
    ] {
        h.tool(SketchTool::Select);
        h.key(key);
        assert_eq!(h.app.sketch.tool, want, "{key:?}");
    }
    // X: Normal/Construction for the selection.
    h.tool(SketchTool::Select);
    let l = line(&mut h, (-20.0, -20.0), (20.0, -10.0));
    tap!(h, mid(&h, l));
    h.key(Key::X);
    assert!(h.sk().is_construction(l));
    h.key(Key::X);
    assert!(!h.sk().is_construction(l));
}

#[test]
fn key_02_a_starts_no_arc_and_q_and_e_finish_the_sketch_into_the_extrude() {
    for key in [Key::Q, Key::E] {
        let mut h = sketch();
        h.app
            .run(
                "sketch.rectangle",
                json!({"corner1": [-20.0, -10.0], "corner2": [20.0, 10.0]}),
            )
            .unwrap();
        // A is Appearance.
        h.key(Key::A);
        assert_eq!(h.app.sketch.tool, SketchTool::Select, "A starts no arc");
        assert!(
            h.app.material_window.as_ref().is_some_and(|w| w.appearance),
            "A opens Appearance"
        );
        h.app.material_window = None;
        // Q (Press Pull, DeuteriumCAD's Extrude) and E finish the sketch.
        h.key(key);
        assert!(
            h.app.session.active_sketch.is_none(),
            "{key:?} finished the sketch"
        );
        assert!(h.app.dialog.is_some(), "{key:?} opened the extrude");
    }
}

#[test]
fn key_03_space_opens_the_searchable_toolbox_and_it_starts_a_constraint_tool() {
    let mut h = sketch();
    h.key(Key::Space);
    assert!(h.app.palette.open, "Space is DeuteriumCAD's S (10.9)");
    h.text("symmetry");
    let titles = crate::dialogs::palette_titles(&h.app);
    assert_eq!(
        titles.first().map(String::as_str),
        Some("Symmetry constraint"),
        "{titles:?}"
    );
    h.key(Key::Enter);
    assert!(!h.app.palette.open);
    assert_eq!(h.app.sketch.tool, tool(ConstraintTool::Symmetry));
}

#[test]
fn key_04_letters_typed_into_a_value_box_go_into_the_box() {
    let mut h = sketch();
    let l = line(&mut h, (-30.0, -10.0), (30.0, -10.0));
    h.key(Key::D);
    tap!(h, mid(&h, l));
    tap!(h, Vec2::new(0.0, 5.0));
    assert!(h.app.sketch.dim_edit.is_some(), "the value box is open");
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(h.focused(), Some(egui::Id::new("dim_edit_text")));
    for (key, text) in [(Key::L, "L"), (Key::R, "R"), (Key::C, "c"), (Key::X, "x")] {
        h.frame(vec![
            Harness::key_event(key, true),
            Event::Text(text.into()),
            Harness::key_event(key, false),
        ]);
    }
    assert_eq!(h.app.sketch.tool, SketchTool::Dimension, "no tool started");
    assert_eq!(
        h.app.sketch.dim_edit.as_ref().map(|d| d.text.as_str()),
        Some("LRcx")
    );
    assert!(!h.sk().is_construction(l), "X did not toggle construction");
}

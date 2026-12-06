//! Tests of the sketch Create tools and the mechanics they share.
//!
//! One test per acceptance statement of `docs/behaviour/sketch.md`
//! §11.3 to §11.8 that the Create-tool audit covers (MECH, LINE, MLINE,
//! RECT, CIRC, ARC, POLY, ELL, SLOT, SPL, CON, PT, TXT), named after the
//! statement and driven through the real UI path on the headless
//! application: the tool, pointer moves and clicks, keys and typed values.
//! Statements that need a tool or kernel geometry DeuteriumCAD does not have yet
//! are `#[ignore]`d with the reason. The snapping and inference statements
//! MECH-06 to 10, LINE-07 and LINE-08 are in `parity_snap.rs`; ARC-04 (the
//! tangent inference of a 3-point arc) is here.

use super::harness::*;
use crate::app::CadApp;
use crate::headless::{self, Headless};
use crate::sketch_boxes::text_id;
use crate::sketch_commit::coincident_cluster;
use crate::sketch_mode::SketchTool;
use crate::sketch_tools::{
    ArcMode, CircleMode, FieldId, LineMode, PolygonMode, RectangleMode, Shape, SlotMode, Spec,
    SplineMode,
};
use cad_math::Vec2;
use cad_sketch::{ConstraintKind, Entity, EntityId, SolveStatus};
use egui::{Event, Key, Pos2};
use serde_json::json;

const LINE: SketchTool = SketchTool::Line(LineMode::TwoPoint);
const MIDPOINT_LINE: SketchTool = SketchTool::Line(LineMode::Midpoint);

// ---------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------

fn first_entity(r: &serde_json::Value) -> EntityId {
    EntityId(r["entities"][0].as_u64().expect("an entity") as u32)
}

/// A line made by command (the setup of a test, not what it tests).
fn line(h: &mut Harness, a: (f64, f64), b: (f64, f64)) -> EntityId {
    let r = h
        .app
        .run(
            "sketch.line",
            json!({"start": [a.0, a.1], "end": [b.0, b.1]}),
        )
        .unwrap();
    first_entity(&r)
}

/// A point made by command.
fn point(h: &mut Harness, x: f64, y: f64) -> EntityId {
    first_entity(&h.app.run("sketch.point", json!({"at": [x, y]})).unwrap())
}

fn solved(h: &Harness) -> &cad_doc::SolvedSketch {
    h.app
        .session
        .document
        .solved_sketch(h.sketch)
        .expect("solved sketch")
}

fn profiles(h: &Harness) -> usize {
    solved(h).profiles.len()
}

fn assert_solved(h: &Harness) {
    let s = &solved(h).solve;
    assert_eq!(s.status, SolveStatus::Ok, "{s:?}");
}

/// The dimensions of the sketch and whether each is driven.
fn dimensions(h: &Harness) -> Vec<(ConstraintKind, bool)> {
    h.sk()
        .constraints
        .values()
        .filter(|c| c.kind.is_dimension())
        .map(|c| (c.kind.clone(), c.driven))
        .collect()
}

/// Every dimension is driving (none merely measures).
fn all_driving(h: &Harness) -> bool {
    dimensions(h).iter().all(|(_, driven)| !driven)
}

/// The curves that are not construction geometry.
fn normal_lines(h: &Harness) -> Vec<(EntityId, Vec2, Vec2)> {
    h.lines()
        .into_iter()
        .filter(|(id, ..)| !h.sk().is_construction(*id))
        .collect()
}

fn construction_lines(h: &Harness) -> Vec<(EntityId, Vec2, Vec2)> {
    h.lines()
        .into_iter()
        .filter(|(id, ..)| h.sk().is_construction(*id))
        .collect()
}

/// Circles: id, centre, radius; `construction` picks which.
fn circles(h: &Harness, construction: bool) -> Vec<(EntityId, Vec2, f64)> {
    h.sk()
        .entities
        .iter()
        .filter(|(id, _)| h.sk().is_construction(**id) == construction)
        .filter_map(|(id, e)| match e {
            Entity::Circle { center, radius } => {
                Some((*id, h.sk().point(*center).unwrap(), *radius))
            }
            _ => None,
        })
        .collect()
}

/// Arcs: id, centre, radius, start and end point positions.
fn arcs(h: &Harness) -> Vec<(EntityId, Vec2, f64, Vec2, Vec2)> {
    h.sk()
        .entities
        .iter()
        .filter_map(|(id, e)| match e {
            Entity::Arc { center, start, end } => {
                let (c, s, t) = (
                    h.sk().point(*center).unwrap(),
                    h.sk().point(*start).unwrap(),
                    h.sk().point(*end).unwrap(),
                );
                Some((*id, c, c.distance(s), s, t))
            }
            _ => None,
        })
        .collect()
}

/// Splines: id, closed, fit (not control point).
fn splines(h: &Harness) -> Vec<(EntityId, bool, bool)> {
    h.sk()
        .entities
        .iter()
        .filter_map(|(id, e)| match e {
            Entity::Spline { closed, fit, .. } => Some((*id, *closed, *fit)),
            _ => None,
        })
        .collect()
}

/// Distance from `p` to the curve `id`.
fn distance_to_curve(h: &Harness, id: EntityId, p: Vec2) -> f64 {
    let g = h.sk().curve(id).expect("a curve");
    p.distance(g.curve.closest_point(p).1)
}

/// The points that are no part of a curve (sketch points of their own).
fn lone_points(h: &Harness) -> Vec<(EntityId, Vec2)> {
    let sk = h.sk();
    sk.points()
        .filter(|(id, _)| !sk.is_reference(*id))
        .filter(|(id, _)| !sk.entities.values().any(|e| e.points().contains(id)))
        .collect()
}

/// A drawing tool's shape for the tests that run every tool: the curves it
/// picks (made beforehand) and its clicks. The last click completes it.
type Setup = fn(&mut Harness);

fn no_setup(_: &mut Harness) {}

fn a_line(h: &mut Harness) {
    line(h, (20.0, 20.0), (60.0, 20.0));
}

fn two_lines(h: &mut Harness) {
    line(h, (20.0, 20.0), (120.0, 20.0));
    line(h, (20.0, 20.0), (20.0, 120.0));
}

/// A 90-120-150 triangle whose incircle has radius 30.
fn triangle(h: &mut Harness) {
    line(h, (-60.0, -50.0), (60.0, -50.0));
    line(h, (60.0, -50.0), (-60.0, 40.0));
    line(h, (-60.0, 40.0), (-60.0, -50.0));
}

fn shapes() -> Vec<(SketchTool, Setup, Vec<Vec2>)> {
    use SketchTool as T;
    vec![
        (LINE, no_setup, vec![v(20.0, 20.0), v(60.0, 20.0)]),
        (MIDPOINT_LINE, no_setup, vec![v(40.0, 40.0), v(60.0, 40.0)]),
        (
            T::Rectangle(RectangleMode::TwoPoint),
            no_setup,
            vec![v(20.0, 20.0), v(60.0, 50.0)],
        ),
        (
            T::Rectangle(RectangleMode::ThreePoint),
            no_setup,
            vec![v(20.0, 20.0), v(60.0, 20.0), v(40.0, 50.0)],
        ),
        (
            T::Rectangle(RectangleMode::Center),
            no_setup,
            vec![v(40.0, 40.0), v(60.0, 60.0)],
        ),
        (
            T::Circle(CircleMode::CenterDiameter),
            no_setup,
            vec![v(40.0, 40.0), v(60.0, 40.0)],
        ),
        (
            T::Circle(CircleMode::TwoPoint),
            no_setup,
            vec![v(20.0, 40.0), v(60.0, 40.0)],
        ),
        (
            T::Circle(CircleMode::ThreePoint),
            no_setup,
            vec![v(20.0, 40.0), v(60.0, 40.0), v(40.0, 60.0)],
        ),
        (
            T::Circle(CircleMode::TwoTangent),
            two_lines,
            vec![v(80.0, 20.0), v(20.0, 80.0), v(50.0, 50.0)],
        ),
        (
            T::Circle(CircleMode::ThreeTangent),
            triangle,
            vec![v(0.0, -50.0), v(0.0, -5.0), v(-60.0, 0.0)],
        ),
        (
            T::Arc(ArcMode::ThreePoint),
            no_setup,
            vec![v(20.0, 40.0), v(60.0, 40.0), v(40.0, 60.0)],
        ),
        (
            T::Arc(ArcMode::CenterPoint),
            no_setup,
            vec![v(40.0, 40.0), v(60.0, 40.0), v(40.0, 60.0)],
        ),
        (
            T::Arc(ArcMode::Tangent),
            a_line,
            vec![v(60.0, 20.0), v(90.0, 50.0)],
        ),
        (
            T::Polygon(PolygonMode::Inscribed),
            no_setup,
            vec![v(40.0, 40.0), v(60.0, 40.0)],
        ),
        (
            T::Polygon(PolygonMode::Circumscribed),
            no_setup,
            vec![v(40.0, 40.0), v(60.0, 40.0)],
        ),
        (
            T::Polygon(PolygonMode::Edge),
            no_setup,
            vec![v(20.0, 40.0), v(60.0, 40.0), v(40.0, 60.0)],
        ),
        (
            T::Slot(SlotMode::CenterToCenter),
            no_setup,
            vec![v(20.0, 40.0), v(60.0, 40.0), v(40.0, 50.0)],
        ),
        (
            T::Slot(SlotMode::Overall),
            no_setup,
            vec![v(20.0, 40.0), v(80.0, 40.0), v(50.0, 50.0)],
        ),
        (
            T::Slot(SlotMode::CenterPoint),
            no_setup,
            vec![v(40.0, 40.0), v(70.0, 40.0), v(40.0, 50.0)],
        ),
        (
            T::Slot(SlotMode::ThreePointArc),
            no_setup,
            vec![v(-40.0, 0.0), v(40.0, 0.0), v(0.0, 40.0), v(0.0, 50.0)],
        ),
        (
            T::Slot(SlotMode::CenterPointArc),
            no_setup,
            vec![v(10.0, 10.0), v(60.0, 10.0), v(10.0, 60.0), v(10.0, 70.0)],
        ),
        (
            T::Ellipse,
            no_setup,
            vec![v(-20.0, 0.0), v(40.0, 0.0), v(10.0, 30.0)],
        ),
        (T::Point, no_setup, vec![v(40.0, 40.0)]),
    ]
}

/// Clicks a spline's Check icon.
fn click_check_icon(h: &mut Harness) {
    h.frame(vec![]);
    let icon = h.app.sketch.check_icon.expect("the Check icon");
    h.click_px(icon.center());
}

/// A double-click at a place of the sketch.
fn double_click(h: &mut Harness, uv: Vec2) {
    h.time += 0.6;
    let p = h.pos(uv);
    h.frame(vec![Event::PointerMoved(p)]);
    for _ in 0..2 {
        h.button(p, true);
        h.button(p, false);
    }
    h.frame(vec![]);
}

/// A key press with the text it types, the way the OS reports a letter.
fn type_letter(h: &mut Harness, key: Key, text: &str) {
    h.frame(vec![
        Harness::key_event(key, true),
        Event::Text(text.into()),
        Harness::key_event(key, false),
    ]);
    h.frame(vec![]);
}

// -- the whole application, for the statements about the sketch palette --

/// The application with its panels and the sketch palette, in a sketch.
/// (Its camera sees more than the harness's, so the grid is coarser: picks
/// are not snapped to it.)
fn app_with_palette() -> (Headless, CadApp) {
    let (mut h, mut app) = headless::new_app(1.0);
    headless::enter_sketch(&mut h, &mut app);
    app.sketch.options.snap_to_grid = false;
    (h, app)
}

fn app_pass(h: &mut Headless, app: &mut CadApp, events: Vec<Event>) {
    let mut frame = eframe::Frame::_new_kittest();
    h.run_with(events, |ui| eframe::App::ui(app, ui, &mut frame));
}

/// A click at a screen position, half a second after whatever came before
/// (so that two clicks are never a double-click).
fn app_click(h: &mut Headless, app: &mut CadApp, at: Pos2) {
    for _ in 0..30 {
        app_pass(h, app, vec![]);
    }
    app_pass(h, app, vec![headless::pointer_move(at.x, at.y)]);
    app_pass(h, app, vec![headless::pointer_button(at.x, at.y, true)]);
    app_pass(h, app, vec![headless::pointer_button(at.x, at.y, false)]);
    h.settle(app, 2);
}

/// Where a point of the sketch is on the application's screen.
fn app_screen(h: &Headless, app: &CadApp, uv: Vec2) -> Pos2 {
    let id = app.session.active_sketch.expect("a sketch");
    let frame = app.session.document.plane_of(id).expect("its plane");
    let (px, _) = app
        .camera
        .project(frame.uv_to_world(uv))
        .expect("on screen");
    let ppp = h.ctx.pixels_per_point();
    let rect = app.viewport_rect;
    egui::pos2(
        rect.min.x + px.x as f32 / ppp,
        rect.min.y + px.y as f32 / ppp,
    )
}

fn click_sketch(h: &mut Headless, app: &mut CadApp, uv: Vec2) {
    let at = app_screen(h, app, uv);
    app_click(h, app, at);
}

fn click_palette(h: &mut Headless, app: &mut CadApp, row: &str) {
    let r = crate::ui::marked(&h.ctx, ("palette", row))
        .unwrap_or_else(|| panic!("no {row:?} row in the palette"));
    app_click(h, app, r.center());
}

// ---------------------------------------------------------------------
// 11.3 Shared mechanics (MECH)
// ---------------------------------------------------------------------

#[test]
fn mech_01_tools_stay_active_after_a_shape_and_enter_ends_them() {
    for (tool, setup, clicks) in shapes() {
        let mut h = Harness::new();
        setup(&mut h);
        let before = h.sk().entities.len();
        h.tool(tool);
        for c in &clicks {
            h.click(*c);
        }
        assert!(h.sk().entities.len() > before, "{tool:?} made nothing");
        assert_eq!(h.app.sketch.tool, tool, "{tool:?} is still active");
        if tool != LINE {
            assert!(!h.app.sketch.in_progress(), "{tool:?} waits for the next");
        }
        // Enter with no value pending ends the tool and keeps the shape.
        let made = h.sk().entities.len();
        h.key(Key::Enter);
        assert_eq!(h.app.sketch.tool, SketchTool::Select, "{tool:?}");
        assert_eq!(h.sk().entities.len(), made, "{tool:?}");
    }
    // The spline: the Check icon finishes it and the tool stays.
    let mut h = Harness::new();
    let fit = SketchTool::Spline(SplineMode::FitPoint);
    h.tool(fit);
    for c in [v(20.0, 20.0), v(40.0, 50.0), v(60.0, 20.0)] {
        h.click(c);
    }
    click_check_icon(&mut h);
    assert_eq!(splines(&h).len(), 1);
    assert_eq!(h.app.sketch.tool, fit);
    h.key(Key::Enter);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
}

#[test]
fn mech_02_esc_drops_the_shape_in_progress_keeps_what_was_made_and_ends_the_tool() {
    // A line chain: the placed segments stay, the rubber band goes.
    let mut h = Harness::new();
    h.tool(LINE);
    for c in [v(20.0, 20.0), v(60.0, 20.0), v(60.0, 50.0)] {
        h.click(c);
    }
    h.move_to(v(30.0, 70.0));
    assert!(!h.app.sketch.draft.solid.is_empty(), "the rubber band");
    h.key(Key::Escape);
    assert_eq!(h.lines().len(), 2);
    assert!(!h.app.sketch.in_progress() && h.app.sketch.draft.solid.is_empty());
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    // Every Create tool half way through its shape.
    for (tool, setup, clicks) in shapes() {
        if clicks.len() < 2 {
            continue;
        }
        let mut h = Harness::new();
        setup(&mut h);
        let before = h.sk().entities.len();
        h.tool(tool);
        for c in &clicks[..clicks.len() - 1] {
            h.click(*c);
        }
        h.move_to(*clicks.last().unwrap());
        assert!(h.app.sketch.in_progress(), "{tool:?}");
        h.key(Key::Escape);
        assert!(!h.app.sketch.in_progress(), "{tool:?}");
        assert_eq!(h.app.sketch.tool, SketchTool::Select, "{tool:?}");
        assert_eq!(h.sk().entities.len(), before, "{tool:?} made something");
    }
    // A fit point spline that is not finished is deleted.
    let mut h = Harness::new();
    h.tool(SketchTool::Spline(SplineMode::FitPoint));
    h.click(v(20.0, 20.0));
    h.click(v(40.0, 50.0));
    h.key(Key::Escape);
    assert!(splines(&h).is_empty() && h.no_user_entities());
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
}

#[test]
fn mech_03_a_typed_length_locks_and_tab_moves_on_to_the_angle() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(LINE);
    let a = v(20.0, 20.0);
    h.click(a);
    h.move_to(v(60.0, 50.0));
    let lock_shown =
        |h: &Harness, f: FieldId| crate::ui::marked(&h.ctx, ("value_lock", f)).is_some();
    assert!(!lock_shown(&h, FieldId::Length), "no lock before typing");
    h.type_digits("50");
    h.key(Key::Tab);
    let length = &h.app.sketch.boxes.fields[0];
    assert_eq!(length.id, FieldId::Length);
    assert_eq!((length.lock, length.text.as_str()), (Some(50.0), "50"));
    assert!(
        lock_shown(&h, FieldId::Length),
        "the length box shows a lock"
    );
    assert!(!lock_shown(&h, FieldId::Angle), "the angle is not locked");
    assert_eq!(h.focused(), Some(text_id(FieldId::Angle)));
    // The preview keeps 50 mm and turns with the cursor.
    for to in [v(60.0, 50.0), v(-10.0, 40.0), v(20.0, -30.0)] {
        h.move_to(to);
        let Some(Spec::Line { a: s, b: e }) = h.app.sketch.draft.spec.clone() else {
            panic!("no line preview: {:?}", h.app.sketch.draft.spec)
        };
        assert!(close(s, a));
        assert!((s.distance(e) - 50.0).abs() < 1e-9);
        let toward = (h.uv(h.pos(to)) - a).normalize();
        assert!(
            ((e - s) / 50.0 - toward).length() < 1e-6,
            "{e:?} toward {to:?}"
        );
    }
}

#[test]
fn mech_04_typed_values_become_driving_dimensions_and_untyped_ones_none() {
    // A line with only its length typed: a length dimension, no angle.
    let mut h = Harness::new();
    h.tool(LINE);
    h.click(v(20.0, 20.0));
    h.move_to(v(60.0, 50.0));
    h.type_digits("40");
    h.click(v(60.0, 50.0));
    let line_id = normal_lines(&h)[0].0;
    assert_eq!(
        dimensions(&h),
        vec![(ConstraintKind::Length(line_id, 40.0), false)]
    );
    // A rectangle with only its width typed.
    let mut h = Harness::new();
    h.tool(SketchTool::Rectangle(RectangleMode::TwoPoint));
    h.click(v(20.0, 20.0));
    h.move_to(v(60.0, 50.0));
    h.type_digits("30");
    h.click(v(60.0, 50.0));
    let dims = dimensions(&h);
    assert!(
        matches!(dims.as_slice(), [(ConstraintKind::Length(l, w), false)]
            if (*w - 30.0).abs() < 1e-12 && h.kinds().contains(&ConstraintKind::Horizontal(*l))),
        "{dims:?}"
    );
    // A circle's diameter.
    let mut h = Harness::new();
    h.tool(SketchTool::Circle(CircleMode::CenterDiameter));
    h.click(v(40.0, 40.0));
    h.move_to(v(60.0, 40.0));
    h.type_digits("24");
    h.key(Key::Enter);
    let c = circles(&h, false)[0].0;
    assert_eq!(
        dimensions(&h),
        vec![(ConstraintKind::Diameter(c, 24.0), false)]
    );
    // A polygon's radius sizes its construction circle.
    let mut h = Harness::new();
    h.tool(SketchTool::Polygon(PolygonMode::Inscribed));
    h.click(v(40.0, 40.0));
    h.move_to(v(60.0, 40.0));
    h.type_digits("15");
    h.key(Key::Enter);
    let outer = circles(&h, true)[0].0;
    assert_eq!(
        dimensions(&h),
        vec![(ConstraintKind::Radius(outer, 15.0), false)]
    );
    // An ellipse: major radius, angle and minor radius.
    let mut h = Harness::new();
    h.tool(SketchTool::Ellipse);
    h.click(v(20.0, 20.0));
    h.move_to(v(50.0, 40.0));
    h.type_digits("30");
    h.key(Key::Tab);
    h.type_digits("20");
    h.key(Key::Enter);
    h.move_to(v(20.0, 40.0));
    h.type_digits("12");
    h.key(Key::Enter);
    let dims = dimensions(&h);
    assert_eq!(dims.len(), 3, "{dims:?}");
    assert!(
        dims.iter().any(
            |(k, _)| matches!(k, ConstraintKind::Distance(_, _, d) if (*d - 30.0).abs() < 1e-12)
        )
    );
    assert!(dims.iter().any(|(k, _)| matches!(k, ConstraintKind::Angle(_, _, a) if (*a - 20f64.to_radians()).abs() < 1e-12)));
    assert!(
        dims.iter()
            .any(|(k, _)| matches!(k, ConstraintKind::Radius(_, r) if (*r - 12.0).abs() < 1e-12))
    );
    assert!(all_driving(&h));
    assert_solved(&h);
    // A slot: the distance between its arc centres and its width.
    let mut h = Harness::new();
    h.tool(SketchTool::Slot(SlotMode::CenterToCenter));
    h.click(v(20.0, 20.0));
    h.move_to(v(60.0, 20.0));
    h.type_digits("40");
    h.key(Key::Enter);
    h.move_to(v(40.0, 30.0));
    h.type_digits("10");
    h.key(Key::Enter);
    let dims = dimensions(&h);
    assert_eq!(dims.len(), 2, "{dims:?}");
    assert!(
        dims.iter().any(
            |(k, _)| matches!(k, ConstraintKind::Distance(_, _, d) if (*d - 40.0).abs() < 1e-12)
        )
    );
    assert!(
        dims.iter()
            .any(|(k, _)| matches!(k, ConstraintKind::Diameter(_, d) if (*d - 10.0).abs() < 1e-12))
    );
    assert!(all_driving(&h));
    // Shapes placed by clicks alone have no dimension at all.
    for (tool, setup, clicks) in shapes() {
        let mut h = Harness::new();
        setup(&mut h);
        h.tool(tool);
        for c in &clicks {
            h.click(*c);
        }
        assert!(dimensions(&h).is_empty(), "{tool:?}: {:?}", dimensions(&h));
    }
}

#[test]
#[ignore = "cad-sketch has no sweep-angle dimension for an arc: a typed sweep shapes the centre-point or tangent arc but becomes no dimension"]
fn mech_04_a_typed_sweep_becomes_an_angle_dimension() {
    let mut h = Harness::new();
    h.tool(SketchTool::Arc(ArcMode::CenterPoint));
    h.click(v(40.0, 40.0));
    h.click(v(60.0, 40.0));
    h.move_to(v(40.0, 60.0));
    h.type_digits("90");
    h.key(Key::Enter);
    assert_eq!(arcs(&h).len(), 1);
    assert!(
        dimensions(&h)
            .iter()
            .any(|(k, driven)| !driven && matches!(k, ConstraintKind::Angle(..))),
        "{:?}",
        h.kinds()
    );
}

#[test]
fn mech_05_a_letter_typed_into_a_focused_box_does_not_start_a_tool() {
    let mut h = Harness::new();
    let rect = SketchTool::Rectangle(RectangleMode::TwoPoint);
    h.tool(rect);
    h.click(v(20.0, 20.0));
    h.move_to(v(60.0, 50.0));
    h.key(Key::Tab);
    assert_eq!(h.focused(), Some(text_id(FieldId::Width)));
    type_letter(&mut h, Key::L, "L");
    assert_eq!(h.app.sketch.tool, rect, "L did not start the Line tool");
    assert_eq!(
        h.app.sketch.boxes.fields[0].text, "L",
        "the letter is in the box"
    );
    assert_eq!(
        h.app.sketch.points.len(),
        1,
        "the rectangle is still being drawn"
    );
    // Without a focused box the letter is the shortcut.
    h.key(Key::Escape);
    h.key(Key::L);
    assert_eq!(h.app.sketch.tool, LINE);
}

#[test]
fn mech_11_another_rectangle_type_in_the_palette_switches_without_ending() {
    let (mut h, mut app) = app_with_palette();
    app.sketch
        .activate(SketchTool::Rectangle(RectangleMode::TwoPoint));
    h.settle(&mut app, 3);
    click_sketch(&mut h, &mut app, v(10.0, 10.0));
    assert_eq!(app.sketch.points.len(), 1, "the first corner is placed");
    click_palette(&mut h, &mut app, "Center Rectangle");
    assert_eq!(
        app.sketch.tool,
        SketchTool::Rectangle(RectangleMode::Center),
        "the tool switched type and did not end"
    );
    // It draws centre rectangles from here on.
    click_sketch(&mut h, &mut app, v(10.0, 10.0));
    click_sketch(&mut h, &mut app, v(30.0, 20.0));
    let sk = app.sketch_ref().unwrap();
    let lines = sk
        .entities
        .values()
        .filter(|e| matches!(e, Entity::Line { .. }))
        .count();
    assert_eq!(lines, 6, "a centre rectangle and its diagonals");
    assert_eq!(
        app.sketch.tool,
        SketchTool::Rectangle(RectangleMode::Center)
    );
    click_palette(&mut h, &mut app, "3-Point Rectangle");
    assert_eq!(
        app.sketch.tool,
        SketchTool::Rectangle(RectangleMode::ThreePoint)
    );
}

#[test]
fn mech_12_one_ctrl_z_takes_a_shape_back_with_all_its_constraints() {
    let mut cases = shapes();
    // A rectangle whose first corner is on the origin: the snap adds a
    // coincident constraint, which goes with the shape.
    cases.push((
        SketchTool::Rectangle(RectangleMode::TwoPoint),
        no_setup,
        vec![v(0.0, 0.0), v(30.0, 20.0)],
    ));
    for (tool, setup, clicks) in cases {
        let mut h = Harness::new();
        setup(&mut h);
        let (entities, constraints) = (h.sk().entities.len(), h.sk().constraints.len());
        let depth = h.undo_depth();
        h.tool(tool);
        for c in &clicks {
            h.click(*c);
        }
        assert!(h.sk().entities.len() > entities, "{tool:?} made nothing");
        assert_eq!(h.undo_depth(), depth + 1, "{tool:?}: one undo step");
        h.ctrl(Key::Z);
        assert_eq!(h.sk().entities.len(), entities, "{tool:?}");
        assert_eq!(h.sk().constraints.len(), constraints, "{tool:?}");
    }
}

// ---------------------------------------------------------------------
// 11.4 Line and Midpoint Line (LINE, MLINE)
// ---------------------------------------------------------------------

#[test]
fn line_01_l_starts_the_line_tool() {
    let mut h = Harness::new();
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    h.key(Key::L);
    assert_eq!(h.app.sketch.tool, LINE);
}

#[test]
fn line_02_a_chain_shares_its_points_and_waits_for_the_next_one() {
    let mut h = Harness::new();
    h.tool(LINE);
    let (a, b, c) = (v(20.0, 20.0), v(60.0, 30.0), v(80.0, 70.0));
    for p in [a, b, c] {
        h.click(p);
    }
    let lines = h.lines();
    assert_eq!(lines.len(), 2);
    assert!(close(lines[0].1, a) && close(lines[0].2, b));
    assert!(close(lines[1].1, b) && close(lines[1].2, c));
    // B is one place for both lines: their ends are joined.
    let (_, b1) = h.sk().endpoints(lines[0].0).unwrap();
    let (b2, c2) = h.sk().endpoints(lines[1].0).unwrap();
    assert!(coincident_cluster(h.sk(), b1).contains(&b2));
    // The tool waits for the point after C.
    assert_eq!(h.app.sketch.tool, LINE);
    assert_eq!(h.app.sketch.chain_point, Some(c2));
    assert_eq!(h.app.sketch.points.len(), 1);
    assert!(close(h.app.sketch.points[0], c));
}

#[test]
#[ignore = "constraint display belongs to the constraints audit (CST-12): a point two lines share still shows a coincident badge"]
fn line_02_the_shared_point_shows_no_badge() {
    let mut h = Harness::new();
    h.tool(LINE);
    for p in [v(20.0, 20.0), v(60.0, 30.0), v(80.0, 70.0)] {
        h.click(p);
    }
    h.tool(SketchTool::Select);
    h.frame(vec![]);
    let badges = h
        .app
        .sketch
        .glyphs
        .iter()
        .filter(|g| {
            matches!(
                h.sk().constraints[&g.constraint].kind,
                ConstraintKind::Coincident(..)
            )
        })
        .count();
    assert_eq!(badges, 0);
}

#[test]
fn line_03_picking_the_start_again_closes_the_loop() {
    let mut h = Harness::new();
    h.tool(LINE);
    let a = v(20.0, 20.0);
    for p in [a, v(80.0, 20.0), v(80.0, 60.0), a] {
        h.click(p);
    }
    let lines = h.lines();
    assert_eq!(lines.len(), 3);
    let (start, _) = h.sk().endpoints(lines[0].0).unwrap();
    let (_, end) = h.sk().endpoints(lines[2].0).unwrap();
    assert!(
        coincident_cluster(h.sk(), start).contains(&end),
        "closed on A"
    );
    assert_eq!(profiles(&h), 1);
    assert_eq!(h.app.sketch.tool, LINE, "the tool stays");
    assert!(!h.app.sketch.in_progress(), "no chain in progress");
}

#[test]
fn line_04_the_check_icon_or_a_double_click_ends_the_chain() {
    let mut h = Harness::new();
    h.tool(LINE);
    for p in [v(20.0, 20.0), v(80.0, 20.0), v(80.0, 60.0)] {
        h.click(p);
    }
    click_check_icon(&mut h);
    assert_eq!(h.lines().len(), 2, "no new segment");
    assert!(!h.app.sketch.in_progress());
    assert_eq!(h.app.sketch.tool, LINE);
    // A double-click on the last point.
    h.click(v(100.0, 20.0));
    h.click(v(140.0, 20.0));
    double_click(&mut h, v(140.0, 20.0));
    assert_eq!(h.lines().len(), 3, "no new segment");
    assert!(!h.app.sketch.in_progress());
    assert_eq!(h.app.sketch.tool, LINE);
}

#[test]
fn line_05_an_existing_point_merges_with_the_chain_which_goes_on_from_it() {
    let mut h = Harness::new();
    let p = point(&mut h, 60.0, 40.0);
    h.tool(LINE);
    h.click(v(20.0, 20.0));
    h.click(v(60.0, 40.0));
    let (_, end) = h.sk().endpoints(h.lines()[0].0).unwrap();
    assert!(coincident_cluster(h.sk(), end).contains(&p), "merged");
    assert!(h.app.sketch.chain_point.is_some(), "the chain goes on");
    assert!(close(h.app.sketch.points[0], v(60.0, 40.0)));
    h.click(v(90.0, 20.0));
    let lines = h.lines();
    assert_eq!(lines.len(), 2);
    let (start, _) = h.sk().endpoints(lines[1].0).unwrap();
    assert!(coincident_cluster(h.sk(), start).contains(&p));
    assert_solved(&h);
}

#[test]
fn line_06_dragging_out_of_the_chain_end_draws_a_tangent_arc_that_flips_sides() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(LINE);
    h.click(v(20.0, 20.0));
    h.click(v(60.0, 20.0));
    let first = h.lines()[0].0;
    let arc_centre = |h: &Harness| {
        h.app.sketch.draft.solid.iter().find_map(|s| match s {
            Shape::Arc { center, .. } => Some(*center),
            _ => None,
        })
    };
    let path = [
        v(60.0, 20.0),
        v(75.0, 30.0),
        v(90.0, 50.0),
        v(95.0, 5.0),
        v(90.0, -10.0),
    ];
    let px: Vec<Pos2> = path.iter().map(|p| h.pos(*p)).collect();
    h.frame(vec![Event::PointerMoved(px[0])]);
    h.button(px[0], true);
    for (i, p) in px.iter().enumerate().skip(1) {
        h.frame(vec![Event::PointerMoved(*p)]);
        if i == 2 {
            let c = arc_centre(&h).expect("an arc follows the cursor");
            assert!(c.y > 20.0, "above the line: {c:?}");
        }
    }
    let c = arc_centre(&h).expect("the arc");
    assert!(c.y < 20.0, "crossing the line flipped it: {c:?}");
    h.button(px[4], false);
    h.frame(vec![]);
    let made = arcs(&h);
    assert_eq!(made.len(), 1);
    assert!(made[0].1.y < 20.0);
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Tangent(first, made[0].0))
    );
    // Later picks are straight segments again.
    h.click(v(130.0, -10.0));
    assert_eq!(h.lines().len(), 2);
    assert_eq!(arcs(&h).len(), 1);
    assert_solved(&h);
}

#[test]
fn line_09_typed_length_and_angle_then_enter_place_a_dimensioned_segment() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(LINE);
    let a = v(20.0, 20.0);
    h.click(a);
    h.move_to(v(60.0, 40.0));
    h.type_digits("50");
    h.key(Key::Tab);
    h.type_digits("30");
    h.key(Key::Enter);
    let lines = normal_lines(&h);
    assert_eq!(lines.len(), 1);
    let (id, s, e) = lines[0];
    assert!(close(s, a));
    assert!(((e - s).length() - 50.0).abs() < 1e-6);
    assert!(((e - s).to_angle().to_degrees() - 30.0).abs() < 1e-6);
    assert!(h.kinds().contains(&ConstraintKind::Length(id, 50.0)));
    assert!(all_driving(&h));
    // The chain goes on from the end of the segment.
    assert!(h.app.sketch.chain_point.is_some());
    assert!(close(h.app.sketch.points[0], e));
    assert_eq!(h.app.sketch.tool, LINE);
}

#[test]
fn line_10_esc_keeps_the_placed_segments_and_drops_the_rubber_band() {
    let mut h = Harness::new();
    h.tool(LINE);
    for p in [v(20.0, 20.0), v(60.0, 20.0), v(60.0, 60.0)] {
        h.click(p);
    }
    h.move_to(v(20.0, 70.0));
    h.key(Key::Escape);
    assert_eq!(h.lines().len(), 2);
    assert!(h.app.sketch.draft.solid.is_empty() && !h.app.sketch.in_progress());
}

#[test]
fn mline_01_a_midpoint_line_runs_from_2p_minus_q_to_q() {
    let mut h = Harness::new();
    h.tool(MIDPOINT_LINE);
    let (p, q) = (v(40.0, 40.0), v(60.0, 50.0));
    h.click(p);
    h.click(q);
    let lines = h.lines();
    assert_eq!(lines.len(), 1);
    assert!(
        close(lines[0].1, p * 2.0 - q) && close(lines[0].2, q),
        "{lines:?}"
    );
    let mid = lone_points(&h)
        .into_iter()
        .find(|(_, at)| close(*at, p))
        .expect("a point at P")
        .0;
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Midpoint(mid, lines[0].0))
    );
}

#[test]
fn mline_02_midpoint_line_in_the_palette_switches_the_line_tool_without_ending() {
    let (mut h, mut app) = app_with_palette();
    app.sketch.activate(LINE);
    h.settle(&mut app, 3);
    click_sketch(&mut h, &mut app, v(10.0, 10.0));
    assert_eq!(app.sketch.points.len(), 1, "a line is being drawn");
    click_palette(&mut h, &mut app, "Midpoint Line");
    assert_eq!(app.sketch.tool, MIDPOINT_LINE, "switched, not ended");
    // It draws midpoint lines from here on.
    click_sketch(&mut h, &mut app, v(10.0, 10.0));
    click_sketch(&mut h, &mut app, v(30.0, 10.0));
    let sk = app.sketch_ref().unwrap();
    let ends: Vec<(Vec2, Vec2)> = sk
        .entities
        .values()
        .filter_map(|e| match e {
            Entity::Line { start, end } => {
                Some((sk.point(*start).unwrap(), sk.point(*end).unwrap()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(ends.len(), 1, "{ends:?}");
    assert!(close(ends[0].0, v(-10.0, 10.0)) && close(ends[0].1, v(30.0, 10.0)));
    assert_eq!(app.sketch.tool, MIDPOINT_LINE);
}

// ---------------------------------------------------------------------
// 11.5 Rectangle (RECT)
// ---------------------------------------------------------------------

/// The four corners of a rectangle given its first line, and how many of
/// its lines each corner point is shared by.
fn corner_sharing(h: &Harness, lines: &[EntityId]) -> Vec<usize> {
    let mut pts: Vec<EntityId> = Vec::new();
    for l in lines {
        let (a, b) = h.sk().endpoints(*l).unwrap();
        pts.extend([a, b]);
    }
    let mut distinct = pts.clone();
    distinct.sort();
    distinct.dedup();
    distinct
        .iter()
        .map(|p| pts.iter().filter(|q| *q == p).count())
        .collect()
}

#[test]
fn rect_01_typed_sizes_and_a_pick_in_a_quadrant_make_a_dimensioned_rectangle() {
    let mut h = Harness::new();
    h.key(Key::R);
    assert_eq!(
        h.app.sketch.tool,
        SketchTool::Rectangle(RectangleMode::TwoPoint)
    );
    let a = v(20.0, 20.0);
    h.click(a);
    h.move_to(v(50.0, 40.0));
    h.type_digits("30");
    h.key(Key::Tab);
    h.type_digits("15");
    h.key(Key::Tab);
    // The lower left quadrant of A.
    h.click(v(10.0, 10.0));
    let lines = normal_lines(&h);
    assert_eq!(lines.len(), 4);
    let xs: Vec<f64> = lines.iter().flat_map(|l| [l.1.x, l.2.x]).collect();
    let ys: Vec<f64> = lines.iter().flat_map(|l| [l.1.y, l.2.y]).collect();
    let span = |v: &[f64]| {
        let lo = v.iter().cloned().fold(f64::MAX, f64::min);
        let hi = v.iter().cloned().fold(f64::MIN, f64::max);
        (lo, hi)
    };
    assert_eq!(span(&xs), (-10.0, 20.0));
    assert_eq!(span(&ys), (5.0, 20.0));
    let ids: Vec<EntityId> = lines.iter().map(|l| l.0).collect();
    assert_eq!(
        corner_sharing(&h, &ids),
        vec![2, 2, 2, 2],
        "four shared corners"
    );
    let kinds = h.kinds();
    let count = |f: fn(&ConstraintKind) -> bool| kinds.iter().filter(|k| f(k)).count();
    assert_eq!(count(|k| matches!(k, ConstraintKind::Horizontal(..))), 2);
    assert_eq!(count(|k| matches!(k, ConstraintKind::Vertical(..))), 2);
    let mut sizes: Vec<f64> = dimensions(&h)
        .iter()
        .filter_map(|(k, _)| match k {
            ConstraintKind::Length(_, d) => Some(*d),
            _ => None,
        })
        .collect();
    sizes.sort_by(f64::total_cmp);
    assert_eq!(sizes, vec![15.0, 30.0]);
    assert!(all_driving(&h));
    assert_solved(&h);
}

#[test]
fn rect_02_a_rectangle_of_two_picks_has_h_and_v_no_dimensions_and_resizes() {
    let mut h = Harness::new();
    h.tool(SketchTool::Rectangle(RectangleMode::TwoPoint));
    h.click(v(20.0, 20.0));
    h.click(v(60.0, 50.0));
    let kinds = h.kinds();
    assert_eq!(
        kinds
            .iter()
            .filter(|k| matches!(k, ConstraintKind::Horizontal(..)))
            .count(),
        2
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|k| matches!(k, ConstraintKind::Vertical(..)))
            .count(),
        2
    );
    assert!(dimensions(&h).is_empty());
    // Dragging a corner resizes it, square to the axes.
    h.tool(SketchTool::Select);
    h.drag(v(60.0, 50.0), v(80.0, 70.0));
    let lines = normal_lines(&h);
    let far = lines
        .iter()
        .flat_map(|l| [l.1, l.2])
        .fold(Vec2::ZERO, |m, p| m.max(p));
    assert!(
        far.x > 70.0 && far.y > 60.0,
        "the corner followed: {lines:?}"
    );
    assert!(
        lines.iter().any(|l| close(l.1, v(20.0, 20.0))),
        "the far corner stays"
    );
    for (_, a, b) in &lines {
        let d = *b - *a;
        assert!(d.x.abs() < 1e-6 || d.y.abs() < 1e-6, "{a:?} {b:?}");
    }
    assert_solved(&h);
}

#[test]
fn rect_03_a_three_point_rectangle_follows_its_picks_with_parallel_and_perpendicular() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Rectangle(RectangleMode::ThreePoint));
    let (a, b, c) = (v(20.0, 20.0), v(50.0, 40.0), v(30.0, 70.0));
    for p in [a, b, c] {
        h.click(p);
    }
    let lines = normal_lines(&h);
    assert_eq!(lines.len(), 4);
    // The first side is A to B.
    assert!(close(lines[0].1, a) && close(lines[0].2, b), "{lines:?}");
    // The other side is as long as C is far from the line AB.
    let u = (b - a).normalize();
    let height = (c - a).perp_dot(u).abs();
    assert!(((lines[1].2 - lines[1].1).length() - height).abs() < 1e-3);
    let kinds = h.kinds();
    let count = |f: fn(&ConstraintKind) -> bool| kinds.iter().filter(|k| f(k)).count();
    assert_eq!(count(|k| matches!(k, ConstraintKind::Parallel(..))), 2);
    assert_eq!(count(|k| matches!(k, ConstraintKind::Perpendicular(..))), 1);
    assert_eq!(
        count(|k| matches!(
            k,
            ConstraintKind::Horizontal(..) | ConstraintKind::Vertical(..)
        )),
        0
    );
    assert_solved(&h);
}

#[test]
fn rect_04_a_centre_rectangle_on_the_origin_with_both_sizes_is_fully_constrained() {
    let mut h = Harness::new();
    h.tool(SketchTool::Rectangle(RectangleMode::Center));
    h.click(v(0.0, 0.0));
    h.move_to(v(30.0, 40.0));
    h.type_digits("63");
    h.key(Key::Tab);
    h.type_digits("76");
    h.key(Key::Enter);
    let lines = normal_lines(&h);
    assert_eq!(lines.len(), 4);
    for (_, a, b) in &lines {
        for p in [a, b] {
            assert!(
                (p.x.abs() - 31.5).abs() < 1e-6 && (p.y.abs() - 38.0).abs() < 1e-6,
                "{p:?}"
            );
        }
    }
    let mut sizes: Vec<f64> = dimensions(&h)
        .iter()
        .filter_map(|(k, _)| match k {
            ConstraintKind::Length(_, d) => Some(*d),
            _ => None,
        })
        .collect();
    sizes.sort_by(f64::total_cmp);
    assert_eq!(sizes, vec![63.0, 76.0], "full sizes, not halves");
    let diagonals = construction_lines(&h);
    assert_eq!(diagonals.len(), 2, "construction diagonals");
    for (_, a, b) in &diagonals {
        assert!(close((*a + *b) * 0.5, v(0.0, 0.0)));
    }
    assert_solved(&h);
    assert_eq!(solved(&h).solve.dof, 0, "fully constrained");
}

#[test]
fn rect_05_a_corner_picked_on_a_point_is_coincident_with_it() {
    let mut h = Harness::new();
    let p = point(&mut h, 20.0, 20.0);
    h.tool(SketchTool::Rectangle(RectangleMode::TwoPoint));
    h.click(v(20.0, 20.0));
    h.click(v(60.0, 50.0));
    let (corner, _) = h.sk().endpoints(normal_lines(&h)[0].0).unwrap();
    assert!(
        h.kinds().contains(&ConstraintKind::Coincident(corner, p)),
        "{:?}",
        h.kinds()
    );
}

#[test]
#[ignore = "unverified in the specification, and DeuteriumCAD has no rectangle direction taken from a construction axis yet"]
fn rect_06_a_rectangle_takes_its_direction_from_a_construction_axis() {
    let mut h = Harness::new();
    let axis = line(&mut h, (0.0, 0.0), (40.0, 30.0));
    h.app
        .run("sketch.construction", json!({"entities": [axis.0]}))
        .ok();
    h.app.session.selection.sketch_entities = vec![axis];
    h.tool(SketchTool::Rectangle(RectangleMode::TwoPoint));
    h.click(v(60.0, 0.0));
    h.click(v(100.0, 40.0));
    let u = v(0.8, 0.6);
    for (_, a, b) in normal_lines(&h) {
        let d = (b - a).normalize();
        assert!(d.dot(u).abs() < 1e-6 || d.perp_dot(u).abs() < 1e-6, "{d:?}");
    }
}

// ---------------------------------------------------------------------
// 11.6 Circle and Arc (CIRC, ARC)
// ---------------------------------------------------------------------

#[test]
fn circ_01_c_a_centre_a_typed_diameter_and_enter_make_a_dimensioned_circle() {
    let mut h = Harness::new();
    h.key(Key::C);
    let tool = SketchTool::Circle(CircleMode::CenterDiameter);
    assert_eq!(h.app.sketch.tool, tool);
    h.click(v(40.0, 40.0));
    h.move_to(v(70.0, 40.0));
    h.type_digits("40");
    h.key(Key::Enter);
    let cs = circles(&h, false);
    assert_eq!(cs.len(), 1);
    assert!(close(cs[0].1, v(40.0, 40.0)) && (cs[0].2 - 20.0).abs() < 1e-9);
    assert_eq!(
        dimensions(&h),
        vec![(ConstraintKind::Diameter(cs[0].0, 40.0), false)]
    );
    assert_eq!(h.app.sketch.tool, tool, "the tool stays");
}

#[test]
fn circ_02_a_two_point_circle_has_the_picks_on_its_diameter() {
    let mut h = Harness::new();
    let (pa, pb) = (point(&mut h, 20.0, 40.0), point(&mut h, 60.0, 40.0));
    h.tool(SketchTool::Circle(CircleMode::TwoPoint));
    h.click(v(20.0, 40.0));
    h.click(v(60.0, 40.0));
    let cs = circles(&h, false);
    assert_eq!(cs.len(), 1);
    assert!(close(cs[0].1, v(40.0, 40.0)) && (cs[0].2 - 20.0).abs() < 1e-9);
    let kinds = h.kinds();
    for p in [pa, pb] {
        assert!(
            kinds.contains(&ConstraintKind::PointOnCurve(p, cs[0].0)),
            "{kinds:?}"
        );
    }
    assert_solved(&h);
}

#[test]
fn circ_03_a_three_point_circle_passes_through_its_picks_and_collinear_ones_make_none() {
    let mut h = Harness::new();
    let tool = SketchTool::Circle(CircleMode::ThreePoint);
    h.tool(tool);
    let picks = [v(20.0, 40.0), v(60.0, 40.0), v(40.0, 60.0)];
    for p in picks {
        h.click(p);
    }
    let cs = circles(&h, false);
    assert_eq!(cs.len(), 1);
    for p in picks {
        assert!((p.distance(cs[0].1) - cs[0].2).abs() < 1e-6);
    }
    // Collinear picks: nothing is made and the tool waits for a better one.
    h.click(v(20.0, 100.0));
    h.click(v(60.0, 100.0));
    h.click(v(90.0, 100.0));
    assert_eq!(circles(&h, false).len(), 1);
    assert_eq!(h.app.sketch.points.len(), 2);
}

#[test]
fn circ_04_a_two_tangent_circle_with_a_typed_radius_lies_in_the_picked_quadrant() {
    let mut h = Harness::new();
    let a = line(&mut h, (-60.0, 0.0), (60.0, 0.0));
    let b = line(&mut h, (0.0, -60.0), (0.0, 60.0));
    h.tool(SketchTool::Circle(CircleMode::TwoTangent));
    h.click(v(40.0, 0.0));
    h.click(v(0.0, 40.0));
    h.move_to(v(-20.0, -20.0));
    h.type_digits("5");
    // A pick in the lower left quadrant, clear of the value box (which sits
    // between the circle and the cursor).
    h.click(v(-60.0, -10.0));
    let cs = circles(&h, false);
    assert_eq!(cs.len(), 1, "{:?}", h.app.sketch.notice);
    assert!(
        close(cs[0].1, v(-5.0, -5.0)) && (cs[0].2 - 5.0).abs() < 1e-9,
        "{cs:?}"
    );
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::Tangent(a, cs[0].0)));
    assert!(kinds.contains(&ConstraintKind::Tangent(b, cs[0].0)));
    assert_solved(&h);
}

#[test]
fn circ_05_a_three_tangent_circle_touches_the_three_lines() {
    let mut h = Harness::new();
    triangle(&mut h);
    h.tool(SketchTool::Circle(CircleMode::ThreeTangent));
    for p in [v(0.0, -50.0), v(0.0, -5.0), v(-60.0, 0.0)] {
        h.click(p);
    }
    let cs = circles(&h, false);
    assert_eq!(cs.len(), 1);
    assert!((cs[0].2 - 30.0).abs() < 1e-3);
    let tangents = h
        .kinds()
        .iter()
        .filter(|k| matches!(k, ConstraintKind::Tangent(_, c) if *c == cs[0].0))
        .count();
    assert_eq!(tangents, 3);
    assert_solved(&h);
}

#[test]
fn circ_06_a_two_tangent_circle_refuses_an_arc() {
    let mut h = Harness::new();
    h.app
        .run(
            "sketch.arc",
            json!({"center": [40.0, 40.0], "start": [70.0, 40.0], "end": [40.0, 70.0]}),
        )
        .unwrap();
    h.tool(SketchTool::Circle(CircleMode::TwoTangent));
    let on_arc = v(40.0, 40.0) + v(1.0, 1.0).normalize() * 30.0;
    h.click(on_arc);
    assert!(h.app.sketch.curves.is_empty(), "the arc was not taken");
    let (msg, _) = h.app.sketch.notice.clone().expect("a hint");
    assert!(msg.contains("line"), "{msg}");
}

#[test]
fn arc_01_a_three_point_arc_runs_from_s_to_e_through_m_and_binds_its_ends() {
    let mut h = Harness::new();
    let (s, e) = (point(&mut h, 20.0, 40.0), point(&mut h, 60.0, 40.0));
    h.tool(SketchTool::Arc(ArcMode::ThreePoint));
    let m = v(40.0, 60.0);
    h.click(v(20.0, 40.0));
    h.click(v(60.0, 40.0));
    h.click(m);
    let made = arcs(&h);
    assert_eq!(made.len(), 1);
    let (id, c, r, ..) = made[0];
    assert!((m.distance(c) - r).abs() < 1e-6, "through M");
    let (a0, a1) = h.sk().endpoints(id).unwrap();
    for p in [s, e] {
        assert!(
            coincident_cluster(h.sk(), p).contains(&a0)
                || coincident_cluster(h.sk(), p).contains(&a1),
            "{:?}",
            h.kinds()
        );
    }
    assert_solved(&h);
}

#[test]
fn arc_02_a_centre_point_arc_sweeps_the_typed_angle_the_way_the_cursor_went() {
    for (toward, end) in [
        // Counter-clockwise from S, then clockwise.
        ([v(54.1, 54.1), v(40.0, 60.0)], v(40.0, 60.0)),
        ([v(54.1, 25.9), v(40.0, 20.0)], v(40.0, 20.0)),
    ] {
        let mut h = Harness::new();
        h.app.sketch.options.snap_to_grid = false;
        h.tool(SketchTool::Arc(ArcMode::CenterPoint));
        h.click(v(40.0, 40.0));
        h.click(v(60.0, 40.0));
        for p in toward {
            h.move_to(p);
        }
        h.type_digits("90");
        h.key(Key::Enter);
        let made = arcs(&h);
        assert_eq!(made.len(), 1, "{:?}", h.app.sketch.notice);
        let (id, c, r, s, t) = made[0];
        assert!(close(c, v(40.0, 40.0)) && (r - 20.0).abs() < 1e-3);
        let g = h.sk().curve(id).unwrap();
        assert!((g.interval.length() - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        // The arc joins S and the end the cursor went towards.
        let ends = [s, t];
        assert!(
            ends.iter().any(|p| close(*p, h.uv(h.pos(v(60.0, 40.0))))),
            "{ends:?}"
        );
        assert!(
            ends.iter().any(|p| p.distance(end) < 1e-2),
            "{ends:?} vs {end:?}"
        );
    }
}

#[test]
fn arc_03_a_tangent_arc_on_a_line_end_is_tangent_there_and_takes_a_typed_radius() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let l = line(&mut h, (20.0, 20.0), (60.0, 20.0));
    let (_, end) = h.sk().endpoints(l).unwrap();
    h.tool(SketchTool::Arc(ArcMode::Tangent));
    h.click(v(60.0, 20.0));
    h.move_to(v(90.0, 50.0));
    h.type_digits("20");
    h.key(Key::Enter);
    let made = arcs(&h);
    assert_eq!(made.len(), 1, "{:?}", h.app.sketch.notice);
    let (id, c, r, ..) = made[0];
    assert!(
        (r - 20.0).abs() < 1e-9 && close(c, v(60.0, 40.0)),
        "{made:?}"
    );
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::Tangent(l, id)));
    let (a0, a1) = h.sk().endpoints(id).unwrap();
    let joined = coincident_cluster(h.sk(), end);
    assert!(joined.contains(&a0) || joined.contains(&a1), "{kinds:?}");
    assert!(kinds.contains(&ConstraintKind::Radius(id, 20.0)));
    assert_solved(&h);
}

#[test]
fn arc_04_a_third_pick_on_the_tangent_glyph_makes_the_arc_tangent() {
    let mut h = Harness::new();
    let l = line(&mut h, (20.0, 20.0), (60.0, 20.0));
    h.tool(SketchTool::Arc(ArcMode::ThreePoint));
    h.click(v(60.0, 20.0));
    h.click(v(60.0, 60.0));
    // Near where the arc leaves the line's end along the line (the circle
    // through both ends tangent to the line is centred at (60, 40)): the
    // cursor lands on that circle and the Tangent glyph shows.
    h.move_to(v(80.3, 40.4));
    let cursor = h.app.sketch.cursor.clone().expect("a snapped cursor");
    assert_eq!(cursor.hv, Some(crate::sketch_snap::Axis::Tangent(l)));
    assert!((cursor.pos.distance(v(60.0, 40.0)) - 20.0).abs() < 1e-9);
    h.click(v(80.3, 40.4));
    let made = arcs(&h);
    assert_eq!(made.len(), 1);
    let (arc, c, r, ..) = made[0];
    assert!(h.kinds().contains(&ConstraintKind::Tangent(l, arc)));
    assert!(
        close(c, v(60.0, 40.0)) && (r - 20.0).abs() < 1e-6,
        "{made:?}"
    );
    assert_solved(&h);
    // One undo step takes the arc and its constraints.
    h.app.run("document.undo", json!({})).unwrap();
    assert!(arcs(&h).is_empty());
    assert!(
        !h.kinds()
            .iter()
            .any(|k| matches!(k, ConstraintKind::Tangent(..)))
    );
}

#[test]
fn arc_04_the_end_pick_on_a_line_end_and_a_cursor_off_the_tangent_circle() {
    let mut h = Harness::new();
    let l = line(&mut h, (20.0, 20.0), (60.0, 20.0));
    h.tool(SketchTool::Arc(ArcMode::ThreePoint));
    // The arc ends on the line's end: it arrives along the line.
    h.click(v(60.0, 60.0));
    h.click(v(60.0, 20.0));
    h.move_to(v(79.6, 39.7));
    let cursor = h.app.sketch.cursor.clone().expect("a snapped cursor");
    assert_eq!(cursor.hv, Some(crate::sketch_snap::Axis::Tangent(l)));
    // The other half of that circle doubles back over the line: no glyph.
    h.move_to(v(40.3, 40.2));
    let cursor = h.app.sketch.cursor.clone().expect("a snapped cursor");
    assert_eq!(cursor.hv, None);
    // A pick away from the circle makes a plain arc.
    h.click(v(72.0, 47.0));
    assert_eq!(arcs(&h).len(), 1);
    assert!(
        !h.kinds()
            .iter()
            .any(|k| matches!(k, ConstraintKind::Tangent(..)))
    );
    // Ctrl places the raw cursor: no inference either.
    h.tool(SketchTool::Arc(ArcMode::ThreePoint));
    h.click(v(60.0, 20.0));
    h.click(v(60.0, 60.0));
    h.click_with(v(80.3, 40.4), egui::Modifiers::COMMAND);
    assert_eq!(arcs(&h).len(), 2);
    assert!(
        !h.kinds()
            .iter()
            .any(|k| matches!(k, ConstraintKind::Tangent(..)))
    );
}

// ---------------------------------------------------------------------
// 11.7 Polygon, Ellipse, Slot (POLY, ELL, SLOT)
// ---------------------------------------------------------------------

/// The vertices of the polygon made of all normal lines, in line order.
fn polygon_vertices(h: &Harness) -> Vec<Vec2> {
    normal_lines(h).iter().map(|l| l.1).collect()
}

fn assert_regular(h: &Harness, n: usize) -> (Vec2, f64, f64) {
    let lines = normal_lines(h);
    assert_eq!(lines.len(), n);
    let side = lines[0].1.distance(lines[0].2);
    for (_, a, b) in &lines {
        assert!((a.distance(*b) - side).abs() < 1e-6, "equal sides");
    }
    let verts = polygon_vertices(h);
    let centre = verts.iter().fold(Vec2::ZERO, |s, p| s + *p) / n as f64;
    let r = verts[0].distance(centre);
    for p in &verts {
        assert!((p.distance(centre) - r).abs() < 1e-6, "on one circle");
    }
    (centre, r, side)
}

#[test]
fn poly_01_a_circumscribed_polygon_has_its_side_midpoints_on_the_typed_radius() {
    let mut h = Harness::new();
    h.app.sketch.polygon_sides = 5;
    h.tool(SketchTool::Polygon(PolygonMode::Circumscribed));
    let o = v(40.0, 40.0);
    h.click(o);
    h.move_to(v(70.0, 40.0));
    h.type_digits("10");
    h.key(Key::Tab);
    h.type_digits("6");
    assert_eq!(h.app.sketch.polygon_sides, 6);
    h.click(v(70.0, 40.0));
    let (centre, ..) = assert_regular(&h, 6);
    assert!(close(centre, o));
    let mids: Vec<Vec2> = normal_lines(&h).iter().map(|l| (l.1 + l.2) * 0.5).collect();
    for m in &mids {
        assert!((m.distance(o) - 10.0).abs() < 1e-6, "{m:?}");
    }
    // Turned toward the cursor: a side faces it.
    assert!(mids.iter().any(|m| close(*m, v(50.0, 40.0))), "{mids:?}");
    assert_solved(&h);
}

#[test]
fn poly_02_an_inscribed_polygon_has_its_vertices_on_the_typed_radius() {
    let mut h = Harness::new();
    h.tool(SketchTool::Polygon(PolygonMode::Inscribed));
    let o = v(40.0, 40.0);
    h.click(o);
    h.move_to(v(40.0, 70.0));
    h.type_digits("10");
    h.key(Key::Tab);
    h.type_digits("6");
    h.click(v(40.0, 70.0));
    let (centre, r, _) = assert_regular(&h, 6);
    assert!(close(centre, o) && (r - 10.0).abs() < 1e-6);
    assert!(
        polygon_vertices(&h)
            .iter()
            .any(|p| close(*p, v(40.0, 50.0)))
    );
}

#[test]
fn poly_03_an_edge_polygon_lies_on_the_side_of_the_cursor() {
    let mut h = Harness::new();
    h.tool(SketchTool::Polygon(PolygonMode::Edge));
    let (p1, p2) = (v(20.0, 40.0), v(50.0, 40.0));
    h.click(p1);
    h.click(p2);
    // Five sides, and the cursor to the right of P1 to P2 (below it).
    h.move_to(v(35.0, 30.0));
    h.type_digits("5");
    assert_eq!(h.app.sketch.polygon_sides, 5);
    h.click(v(35.0, 30.0));
    assert_regular(&h, 5);
    let verts = polygon_vertices(&h);
    assert!(verts.iter().any(|p| close(*p, p1)) && verts.iter().any(|p| close(*p, p2)));
    for p in verts.iter().filter(|p| !close(**p, p1) && !close(**p, p2)) {
        assert!(p.y < 40.0, "{p:?} is on the right of the edge");
    }
    assert!((normal_lines(&h)[0].1.distance(normal_lines(&h)[0].2) - 30.0).abs() < 1e-6);
    assert_solved(&h);
}

#[test]
fn poly_04_dragging_a_vertex_keeps_the_polygon_regular() {
    let mut h = Harness::new();
    h.tool(SketchTool::Polygon(PolygonMode::Inscribed));
    h.click(v(40.0, 40.0));
    h.click(v(60.0, 40.0));
    assert_regular(&h, 6);
    h.tool(SketchTool::Select);
    h.drag(v(60.0, 40.0), v(70.0, 50.0));
    let verts = polygon_vertices(&h);
    assert!(
        !verts.iter().any(|p| close(*p, v(60.0, 40.0))),
        "the vertex moved: {verts:?}"
    );
    assert_regular(&h, 6);
    assert_solved(&h);
}

#[test]
fn ell_01_typed_axes_and_angle_make_an_ellipse_with_its_centre_and_axis_lines() {
    let mut h = Harness::new();
    h.tool(SketchTool::Ellipse);
    let o = v(20.0, 20.0);
    h.click(o);
    h.move_to(v(50.0, 40.0));
    h.type_digits("20");
    h.key(Key::Tab);
    h.type_digits("30");
    h.key(Key::Enter);
    h.move_to(v(10.0, 40.0));
    h.type_digits("10");
    h.key(Key::Enter);
    let (id, center, major, minor) = h
        .sk()
        .entities
        .iter()
        .find_map(|(id, e)| match e {
            Entity::Ellipse {
                center,
                major,
                minor,
            } => Some((*id, *center, *major, *minor)),
            _ => None,
        })
        .expect("an ellipse");
    let (c, m) = (h.sk().point(center).unwrap(), h.sk().point(major).unwrap());
    assert!(close(c, o), "a centre point at O");
    assert!(((m - c).length() - 20.0).abs() < 1e-9);
    assert!(((m - c).to_angle().to_degrees() - 30.0).abs() < 1e-9);
    assert!((minor - 10.0).abs() < 1e-9);
    // Two construction axis lines through the centre.
    let axes = construction_lines(&h)
        .into_iter()
        .filter(|(_, a, b)| close((*a + *b) * 0.5, c))
        .collect::<Vec<_>>();
    assert_eq!(axes.len(), 2, "{:?}", construction_lines(&h));
    let mut lengths: Vec<f64> = axes.iter().map(|(_, a, b)| a.distance(*b)).collect();
    lengths.sort_by(f64::total_cmp);
    assert!(
        (lengths[0] - 20.0).abs() < 1e-6 && (lengths[1] - 40.0).abs() < 1e-6,
        "{lengths:?}"
    );
    assert!(h.sk().entities.contains_key(&id));
    assert_solved(&h);
}

#[test]
fn ell_02_deleting_the_major_axis_line_leaves_the_ellipse() {
    let mut h = Harness::new();
    h.tool(SketchTool::Ellipse);
    for p in [v(20.0, 20.0), v(60.0, 20.0), v(40.0, 40.0)] {
        h.click(p);
    }
    let ellipse = h
        .sk()
        .entities
        .iter()
        .find_map(|(id, e)| matches!(e, Entity::Ellipse { .. }).then_some(*id))
        .expect("an ellipse");
    let major = construction_lines(&h)
        .into_iter()
        .find(|(_, a, b)| (b.y - a.y).abs() < 1e-9)
        .expect("the major axis line")
        .0;
    // Select the axis line where nothing else is, and delete it.
    h.tool(SketchTool::Select);
    h.click(v(-10.0, 20.0));
    assert_eq!(h.selected(), vec![major]);
    h.key(Key::Delete);
    assert!(!h.sk().entities.contains_key(&major), "the line is gone");
    assert!(
        h.sk().entities.contains_key(&ellipse),
        "the ellipse remains"
    );
    assert_solved(&h);
}

/// The slot's cap arcs: centre and radius.
fn caps(h: &Harness) -> Vec<(Vec2, f64)> {
    let mut caps: Vec<(Vec2, f64)> = arcs(h).iter().map(|a| (a.1, a.2)).collect();
    caps.sort_by(|a, b| a.1.total_cmp(&b.1));
    caps
}

#[test]
fn slot_01_a_centre_to_centre_slot_has_its_caps_the_typed_distance_apart() {
    let mut h = Harness::new();
    h.tool(SketchTool::Slot(SlotMode::CenterToCenter));
    h.click(v(20.0, 20.0));
    h.move_to(v(50.0, 20.0));
    h.type_digits("40");
    h.key(Key::Tab);
    h.type_digits("0");
    h.key(Key::Enter);
    h.move_to(v(40.0, 30.0));
    h.type_digits("10");
    h.key(Key::Enter);
    let caps = caps(&h);
    assert_eq!(caps.len(), 2);
    for (_, r) in &caps {
        assert!((r - 5.0).abs() < 1e-9, "diameter 10");
    }
    assert!((caps[0].0.distance(caps[1].0) - 40.0).abs() < 1e-9);
    // The straight sides are tangent to both caps.
    let tangents = h
        .kinds()
        .iter()
        .filter(|k| matches!(k, ConstraintKind::Tangent(..)))
        .count();
    assert_eq!(tangents, 4);
    assert_solved(&h);
}

#[test]
fn slot_02_an_overall_slot_is_as_long_as_its_picks_are_apart() {
    let mut h = Harness::new();
    h.tool(SketchTool::Slot(SlotMode::Overall));
    h.click(v(20.0, 20.0));
    h.click(v(70.0, 20.0));
    h.move_to(v(45.0, 30.0));
    h.type_digits("10");
    h.key(Key::Enter);
    let caps = caps(&h);
    assert_eq!(caps.len(), 2);
    assert!((caps[0].0.distance(caps[1].0) - 40.0).abs() < 1e-9);
    let xs: Vec<f64> = caps.iter().flat_map(|(c, r)| [c.x - r, c.x + r]).collect();
    let overall =
        xs.iter().cloned().fold(f64::MIN, f64::max) - xs.iter().cloned().fold(f64::MAX, f64::min);
    assert!((overall - 50.0).abs() < 1e-9);
}

#[test]
fn slot_03_a_centre_point_slot_mirrors_its_arc_centres_about_the_pick() {
    let mut h = Harness::new();
    // The middle is picked on an existing point.
    let p = point(&mut h, 40.0, 40.0);
    h.tool(SketchTool::Slot(SlotMode::CenterPoint));
    let o = v(40.0, 40.0);
    h.click(o);
    h.click(v(60.0, 40.0));
    h.move_to(v(40.0, 50.0));
    h.type_digits("10");
    h.key(Key::Enter);
    let caps = caps(&h);
    assert_eq!(caps.len(), 2);
    let centres = [caps[0].0, caps[1].0];
    assert!(
        centres.iter().any(|c| close(*c, v(20.0, 40.0))),
        "{centres:?}"
    );
    assert!(
        centres.iter().any(|c| close(*c, v(60.0, 40.0))),
        "{centres:?}"
    );
    assert!(close((centres[0] + centres[1]) * 0.5, o));
    // The middle of the slot is a point on its construction centre line,
    // tied to what the pick snapped to.
    let middle = h
        .kinds()
        .iter()
        .find_map(|k| match k {
            ConstraintKind::Midpoint(m, l) if h.sk().is_construction(*l) => Some(*m),
            _ => None,
        })
        .expect("the slot's middle");
    assert!(
        coincident_cluster(h.sk(), middle).contains(&p),
        "{:?}",
        h.kinds()
    );
    assert_solved(&h);
}

#[test]
fn slot_04_a_centre_point_arc_slot_has_concentric_sides_and_round_ends() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Slot(SlotMode::CenterPointArc));
    let c = v(10.0, 10.0);
    let at = |deg: f64| c + v(deg.to_radians().cos(), deg.to_radians().sin()) * 30.0;
    h.click(c);
    h.move_to(at(0.0));
    h.click(at(0.0));
    for deg in [20.0, 40.0, 60.0] {
        h.move_to(at(deg));
    }
    h.click(at(60.0));
    h.move_to(c + v(0.0, 40.0));
    h.type_digits("8");
    h.key(Key::Enter);
    let made = arcs(&h);
    assert_eq!(made.len(), 4, "{:?}", h.app.sketch.notice);
    let mut radii: Vec<f64> = made.iter().map(|a| a.2).collect();
    radii.sort_by(f64::total_cmp);
    assert!(
        (radii[0] - 4.0).abs() < 1e-3 && (radii[1] - 4.0).abs() < 1e-3,
        "{radii:?}"
    );
    assert!(
        (radii[2] - 26.0).abs() < 1e-3 && (radii[3] - 34.0).abs() < 1e-3,
        "{radii:?}"
    );
    let sides: Vec<_> = made.iter().filter(|a| a.2 > 10.0).collect();
    assert!(close(sides[0].1, sides[1].1), "concentric");
    assert_solved(&h);
}

// ---------------------------------------------------------------------
// 11.8 Spline, Conic, Point, Text (SPL, CON, PT, TXT)
// ---------------------------------------------------------------------

#[test]
fn spl_01_a_fit_point_spline_finished_by_the_check_icon_passes_its_points() {
    let mut h = Harness::new();
    let fit = SketchTool::Spline(SplineMode::FitPoint);
    h.tool(fit);
    let picks = [v(20.0, 20.0), v(40.0, 50.0), v(60.0, 20.0)];
    for p in picks {
        h.click(p);
    }
    click_check_icon(&mut h);
    let made = splines(&h);
    assert_eq!(made.len(), 1);
    let (id, closed, is_fit) = made[0];
    assert!(!closed && is_fit);
    for p in picks {
        assert!(distance_to_curve(&h, id, p) < 1e-6, "through {p:?}");
    }
    assert_eq!(h.app.sketch.tool, fit, "the tool stays");
    h.key(Key::Enter);
    assert_eq!(h.app.sketch.tool, SketchTool::Select, "Enter ends it");
}

#[test]
fn spl_02_picking_the_first_point_again_closes_the_spline_into_a_profile() {
    let mut h = Harness::new();
    let fit = SketchTool::Spline(SplineMode::FitPoint);
    h.tool(fit);
    let first = v(20.0, 20.0);
    for p in [first, v(60.0, 30.0), v(50.0, 70.0), v(10.0, 60.0)] {
        h.click(p);
    }
    // Over the first point the cursor shows where the spline closes.
    h.move_to(first + v(0.6, -0.4));
    assert!(close(h.app.sketch.cursor.as_ref().unwrap().pos, first));
    h.click(first + v(0.6, -0.4));
    let made = splines(&h);
    assert_eq!(made.len(), 1);
    assert!(made[0].1, "closed");
    assert_eq!(profiles(&h), 1, "it bounds a profile");
    assert_eq!(h.app.sketch.tool, fit);
    assert!(!h.app.sketch.in_progress());
}

#[test]
fn spl_02_the_closed_spline_is_periodic() {
    let mut h = Harness::new();
    h.tool(SketchTool::Spline(SplineMode::FitPoint));
    let first = v(20.0, 20.0);
    // An irregular loop (a symmetric one can be smooth by chance).
    for p in [first, v(80.0, 30.0), v(60.0, 50.0), v(10.0, 70.0), first] {
        h.click(p);
    }
    let (id, closed, _) = splines(&h)[0];
    assert!(closed);
    let g = h.sk().curve(id).unwrap();
    let (t0, t1) = (
        g.curve.tangent(g.interval.t0),
        g.curve.tangent(g.interval.t1),
    );
    assert!((t0 - t1).length() < 1e-6, "a corner: {t0:?} {t1:?}");
}

#[test]
fn spl_03_a_spline_dragged_out_of_a_line_end_is_tangent_to_it() {
    let mut h = Harness::new();
    let l = line(&mut h, (20.0, 20.0), (60.0, 20.0));
    h.tool(SketchTool::Spline(SplineMode::FitPoint));
    h.drag(v(60.0, 20.0), v(80.0, 40.0));
    h.click(v(110.0, 30.0));
    click_check_icon(&mut h);
    let s = splines(&h)[0].0;
    assert!(
        h.kinds().contains(&ConstraintKind::Tangent(l, s)),
        "{:?}",
        h.kinds()
    );
}

#[test]
fn spl_04_the_menu_of_a_fit_point_spline_offers_its_edits() {
    let mut h = Harness::new();
    h.app
        .run(
            "sketch.spline",
            json!({"points": [[20.0, 20.0], [40.0, 50.0], [60.0, 20.0]]}),
        )
        .unwrap();
    h.tool(SketchTool::Select);
    h.right_click(v(40.0, 50.0));
    for entry in [
        "Open/Close Spline Curve",
        "Insert Spline Fit Point",
        "Toggle Curvature Display",
    ] {
        assert!(h.shows(entry), "{entry}");
    }
    assert!(!h.shows("Insert Spline Control Point"));
}

#[test]
fn spl_05_a_control_point_spline_starts_with_degree_5_and_offers_degree_3() {
    let (mut h, mut app) = app_with_palette();
    app.sketch
        .set_tool(SketchTool::Spline(SplineMode::ControlPoint));
    h.settle(&mut app, 3);
    for row in ["Degree 5", "Degree 3"] {
        assert!(
            crate::ui::marked(&h.ctx, ("palette", row)).is_some(),
            "{row}"
        );
    }
    assert_eq!(app.sketch.control_degree, 5, "Degree 5 is selected");
    click_palette(&mut h, &mut app, "Degree 3");
    assert_eq!(app.sketch.control_degree, 3);
}

#[test]
fn spl_09_the_palette_changes_the_degree_of_a_selected_control_point_spline() {
    let (mut h, mut app) = app_with_palette();
    let r = app
        .run(
            "sketch.spline",
            json!({"mode": "control_point", "degree": 3,
                   "points": [[20.0, 20.0], [40.0, 60.0], [70.0, 60.0], [90.0, 20.0], [110.0, 40.0]]}),
        )
        .unwrap();
    let s = first_entity(&r);
    app.sketch.set_tool(SketchTool::Select);
    app.session.selection.sketch_entities = vec![s];
    h.settle(&mut app, 3);
    let row =
        |h: &Headless, d: &str| crate::ui::marked(&h.ctx, ("palette", "Change Spline Degree", d));
    assert!(row(&h, "Degree 3").is_some() && row(&h, "Degree 5").is_some());
    let r5 = row(&h, "Degree 5").unwrap();
    app_click(&mut h, &mut app, r5.center());
    let sk = app.sketch_ref().unwrap();
    let Entity::Spline { degree, .. } = sk.entities[&s] else {
        unreachable!()
    };
    assert_eq!(degree, 5, "{:?}", app.sketch.notice);
    // Without a control point spline selected the rows are gone.
    app.session.selection.sketch_entities.clear();
    h.settle(&mut app, 3);
    let mut h2 = h;
    h2.ctx.data_mut(|d| d.clear());
    h2.settle(&mut app, 2);
    assert!(row(&h2, "Degree 3").is_none());
}

#[test]
fn spl_06_a_control_point_spline_touches_only_its_first_and_last_points() {
    let mut h = Harness::new();
    h.tool(SketchTool::Spline(SplineMode::ControlPoint));
    let picks = [v(20.0, 20.0), v(40.0, 60.0), v(70.0, 60.0), v(90.0, 20.0)];
    for p in picks {
        h.click(p);
    }
    click_check_icon(&mut h);
    let (id, _, fit) = splines(&h)[0];
    assert!(!fit);
    let g = h.sk().curve(id).unwrap();
    assert!(close(g.curve.eval(g.interval.t0), picks[0]));
    assert!(close(g.curve.eval(g.interval.t1), picks[3]));
    for p in &picks[1..3] {
        assert!(distance_to_curve(&h, id, *p) > 1.0, "not through {p:?}");
    }
}

#[test]
fn spl_07_inserting_a_control_point_keeps_the_shape() {
    let mut h = Harness::new();
    let r = h
        .app
        .run(
            "sketch.spline",
            json!({"mode": "control_point", "points": [[20.0, 20.0], [40.0, 70.0], [70.0, 70.0], [90.0, 20.0]]}),
        )
        .unwrap();
    let id = EntityId(r["entities"][0].as_u64().unwrap() as u32);
    let g = h.sk().curve(id).unwrap();
    let before: Vec<Vec2> = (0..=20)
        .map(|i| {
            g.curve
                .eval(g.interval.t0 + (g.interval.t1 - g.interval.t0) * i as f64 / 20.0)
        })
        .collect();
    let on = g.curve.eval(0.5 * (g.interval.t0 + g.interval.t1));
    h.tool(SketchTool::Select);
    h.right_click(on);
    assert!(h.shows("Insert Spline Control Point"));
    assert!(!h.shows("Insert Spline Fit Point"));
    assert!(!h.shows("Activate Tangent Handle"), "fit points only");
    h.click_text("Insert Spline Control Point");
    // The next click on the spline places the point.
    h.click(on);
    let pts = h.sk().spline_points(id);
    assert_eq!(pts.len(), 5);
    for p in before {
        assert!(
            distance_to_curve(&h, id, p) < 1e-6,
            "the shape moved at {p:?}"
        );
    }
    assert_solved(&h);
}

#[test]
fn spl_08_a_horizontal_tangent_handle_makes_the_spline_horizontal_there() {
    let mut h = Harness::new();
    let r = h
        .app
        .run(
            "sketch.spline",
            json!({"points": [[20.0, 20.0], [50.0, 60.0], [80.0, 20.0], [110.0, 50.0]]}),
        )
        .unwrap();
    let id = EntityId(r["entities"][0].as_u64().unwrap() as u32);
    h.tool(SketchTool::Select);
    // A right-click on a fit point offers its handle.
    h.right_click(v(80.0, 20.0));
    h.click_text("Activate Tangent Handle");
    let handle = h.sk().handle_owner_line(id, 2).expect("a handle");
    assert!(h.sk().is_construction(handle));
    assert_eq!(h.app.session.selection.sketch_entities, vec![handle]);
    h.app
        .run(
            "sketch.constrain",
            json!({"kind": "horizontal", "entities": [handle.0]}),
        )
        .unwrap();
    let g = h.sk().curve(id).unwrap();
    let (u, _) = g.curve.closest_point(v(80.0, 20.0));
    let t = g.curve.tangent(u);
    assert!(t.y.abs() < 1e-6 * t.x.abs(), "{t:?}");
    // And off again.
    h.right_click(v(80.0, 20.0));
    h.click_text("Deactivate Tangent Handle");
    assert!(h.sk().handle_owner_line(id, 2).is_none());
    assert_solved(&h);
}

#[test]
fn spl_04_open_close_and_the_curvature_comb_from_the_menu() {
    let mut h = Harness::new();
    let r = h
        .app
        .run(
            "sketch.spline",
            json!({"points": [[20.0, 20.0], [40.0, 50.0], [60.0, 20.0]]}),
        )
        .unwrap();
    let id = EntityId(r["entities"][0].as_u64().unwrap() as u32);
    h.tool(SketchTool::Select);
    h.right_click(v(40.0, 50.0));
    h.click_text("Open/Close Spline Curve");
    assert!(splines(&h)[0].1, "closed");
    assert_eq!(profiles(&h), 1);
    h.right_click(v(40.0, 50.0));
    h.click_text("Toggle Curvature Display");
    assert!(h.app.sketch.spline.combs.contains(&id));
    h.right_click(v(40.0, 50.0));
    h.click_text("Toggle Curvature Display");
    assert!(h.app.sketch.spline.combs.is_empty());
}

fn conics(h: &Harness) -> Vec<(EntityId, f64)> {
    h.sk()
        .entities
        .iter()
        .filter_map(|(id, e)| match e {
            Entity::Conic { rho, .. } => Some((*id, *rho)),
            _ => None,
        })
        .collect()
}

#[test]
fn con_01_a_conic_with_rho_half_is_a_parabola_tangent_to_its_guides() {
    assert_ne!(crate::ui::CONIC.action, crate::ui::Action::Unavailable);
    let mut h = Harness::new();
    h.tool(SketchTool::Conic);
    let (s, e, apex) = (v(20.0, 20.0), v(80.0, 20.0), v(40.0, 70.0));
    for p in [s, e, apex] {
        h.click(p);
    }
    let made = conics(&h);
    assert_eq!(made.len(), 1);
    let (id, rho) = made[0];
    assert_eq!(rho, 0.5, "the default is a parabola");
    let g = h.sk().curve(id).unwrap();
    assert!(close(g.curve.eval(0.0), s) && close(g.curve.eval(1.0), e));
    let t0 = g.curve.tangent(0.0).normalize();
    assert!(t0.distance((apex - s).normalize()) < 1e-9, "{t0:?}");
    let t1 = g.curve.tangent(1.0).normalize();
    assert!(t1.distance((e - apex).normalize()) < 1e-9, "{t1:?}");
    // A parabola: its shoulder is halfway from the chord to the apex.
    assert!(close(
        g.curve.eval(0.5),
        cad_sketch::conic_shoulder(s, apex, e, 0.5)
    ));
    // With guide lines from the ends to the apex, and the tool stays.
    let guides = h
        .sk()
        .entities
        .keys()
        .filter(|id| h.sk().is_construction(**id) && h.sk().is_curve(**id))
        .count();
    assert_eq!(guides, 2);
    assert_eq!(h.app.sketch.tool, SketchTool::Conic);
    assert_solved(&h);
}

#[test]
fn con_02_rho_outside_zero_to_one_is_rejected() {
    let mut h = Harness::new();
    h.tool(SketchTool::Conic);
    h.click(v(20.0, 20.0));
    h.click(v(80.0, 20.0));
    h.move_to(v(40.0, 70.0));
    h.type_digits("1.5");
    h.key(Key::Tab);
    h.move_to(v(40.0, 70.0));
    assert!(h.app.sketch.boxes.has_error(), "1.5 is accepted");
    h.click(v(40.0, 70.0));
    assert!(conics(&h).is_empty(), "1.5 made a conic");
    // The command refuses it too, and the edges of the range.
    for bad in [0.0, 1.0, 1.5, -0.2] {
        let r = h.app.run(
            "sketch.conic",
            json!({"start": [0, 0], "end": [10, 0], "apex": [5, 5], "rho": bad}),
        );
        assert!(r.is_err(), "rho {bad}");
    }
    // A good value shapes the conic.
    let mut h = Harness::new();
    h.tool(SketchTool::Conic);
    h.click(v(20.0, 20.0));
    h.click(v(80.0, 20.0));
    h.move_to(v(40.0, 70.0));
    h.type_digits("0.3");
    h.key(Key::Tab);
    h.click(v(40.0, 70.0));
    let made = conics(&h);
    assert_eq!(made.len(), 1);
    assert!((made[0].1 - 0.3).abs() < 1e-12, "{}", made[0].1);
}

#[test]
fn the_rho_handle_of_a_selected_conic_drags_its_shoulder() {
    let mut h = Harness::new();
    let r = h
        .app
        .run(
            "sketch.conic",
            json!({"start": [20.0, 20.0], "end": [80.0, 20.0], "apex": [50.0, 80.0]}),
        )
        .unwrap();
    let id = EntityId(r["entities"][0].as_u64().unwrap() as u32);
    h.tool(SketchTool::Select);
    h.app.session.selection.sketch_entities = vec![id];
    h.frame(vec![]);
    // The shoulder of rho 0.5 is at (50, 50); drag it to (50, 68): rho 0.8.
    h.drag(v(50.0, 50.0), v(50.0, 68.0));
    let (_, rho) = conics(&h)[0];
    assert!((rho - 0.8).abs() < 0.02, "rho {rho}");
    assert_eq!(h.app.session.selection.sketch_entities, vec![id]);
    assert_solved(&h);
}

#[test]
fn pt_01_points_are_placed_until_enter_ends_the_tool() {
    let mut h = Harness::new();
    h.tool(SketchTool::Point);
    for p in [v(20.0, 20.0), v(60.0, 30.0), v(40.0, 70.0)] {
        h.click(p);
    }
    h.key(Key::Enter);
    assert_eq!(lone_points(&h).len(), 3);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
}

#[test]
fn pt_02_a_point_picked_on_a_line_lies_on_it_and_points_bound_no_profile() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let l = line(&mut h, (20.0, 20.0), (80.0, 40.0));
    h.tool(SketchTool::Point);
    h.click(v(40.0, 20.0 + 20.0 / 3.0));
    let (p, _) = lone_points(&h)[0];
    assert!(
        h.kinds().contains(&ConstraintKind::PointOnCurve(p, l)),
        "{:?}",
        h.kinds()
    );
    // Three points where a triangle would be make no profile.
    for q in [v(100.0, 0.0), v(140.0, 0.0), v(120.0, 30.0)] {
        h.click(q);
    }
    assert_eq!(profiles(&h), 0);
}

#[test]
fn txt_01_text_in_a_frame_adds_its_text_and_height_parameters() {
    assert_ne!(crate::ui::TEXT.action, crate::ui::Action::Unavailable);
    let mut h = Harness::new();
    h.tool(SketchTool::Text);
    h.click(v(20.0, 20.0));
    h.click(v(80.0, 40.0));
    h.app.sketch.text.as_mut().unwrap().content = "ABC".into();
    h.frame(vec![]);
    h.click_text("OK");
    let sk = h.sk();
    assert_eq!(sk.texts.len(), 1, "a text");
    let t = sk.texts.values().next().unwrap();
    assert_eq!(t.content, "ABC");
    assert!(matches!(
        t.placement,
        cad_sketch::TextPlacement::Frame { .. }
    ));
    // The height is a parameter (the text itself has none;
    // DeuteriumCAD's parameters hold numbers only).
    assert!(
        h.app
            .session
            .document
            .def()
            .parameters
            .items
            .contains_key("TextHeight1")
    );
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
}

#[test]
fn txt_02_the_text_dialog_starts_with_no_extra_spacing() {
    let mut h = Harness::new();
    h.tool(SketchTool::Text);
    h.frame(vec![]);
    let d = h.app.sketch.text.clone().expect("the dialog");
    assert_eq!(d.spacing, 0.0);
    assert!(h.shows("Character Spacing"));
    assert!(
        !h.shows("Placement") && !h.shows("Fit to Path"),
        "frame text"
    );
    h.app.sketch.text.as_mut().unwrap().on_path = true;
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(
        h.shows("Placement") && h.shows("Fit to Path"),
        "text on path"
    );
    h.key(Key::Escape);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
}

#[test]
fn txt_03_text_on_a_path_follows_the_path() {
    // Kernel: cad_sketch::text tests (text_on_a_path_follows_the_path).
    let mut h = Harness::new();
    let r = h
        .app
        .run(
            "sketch.arc",
            json!({"mode": "center_point", "center": [0, 0], "start": [30, 0], "end": [-30, 0]}),
        )
        .unwrap();
    let arc = r["entities"][0].as_u64().unwrap();
    h.app
        .run(
            "sketch.text",
            json!({"content": "ARC", "path": arc, "height": 4}),
        )
        .unwrap();
    assert_eq!(h.sk().texts.len(), 1);
    assert!(
        h.sk()
            .text_loops(*h.sk().texts.keys().next().unwrap())
            .len()
            >= 3
    );
}

#[test]
fn txt_04_exploded_text_becomes_curves_and_loses_its_parameters() {
    let mut h = Harness::new();
    let r = h
        .app
        .run(
            "sketch.text",
            json!({"content": "T", "corner": [0, 0], "corner2": [30, 15], "height": 8}),
        )
        .unwrap();
    let frame_line = EntityId(r["frame"][0].as_u64().unwrap() as u32);
    h.app.session.selection.sketch_entities = vec![frame_line];
    h.tool(SketchTool::Select);
    let entries = crate::sketch_mode::menu_entries_for_test(&h.app);
    assert!(entries.contains(&"Edit Text".to_string()));
    assert!(entries.contains(&"Explode Text".to_string()));
    crate::sketch_mode::text_explode_for_test(&mut h.app);
    assert!(h.sk().texts.is_empty());
    assert!(!splines(&h).is_empty() || h.sk().curves().count() > 0);
    assert!(
        !h.app
            .session
            .document
            .def()
            .parameters
            .items
            .contains_key("TextHeight1")
    );
}

#[test]
fn txt_05_each_glyph_of_a_text_is_a_profile() {
    let mut h = Harness::new();
    h.app
        .run(
            "sketch.text",
            json!({"content": "LT", "corner": [0, 0], "corner2": [40, 15], "height": 10}),
        )
        .unwrap();
    assert_eq!(profiles(&h), 2);
}

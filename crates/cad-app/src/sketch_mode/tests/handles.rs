//! The value manipulators of the modify tools, driven through the headless
//! application: the fillet radius arrow, the chamfer arrows and angle ball,
//! the distance arrows of a rectangular pattern and the angle ball of a
//! circular pattern; and Move/Copy on the selection in the right-click menu.

use super::harness::*;
use crate::sketch_mode::SketchTool;
use crate::sketch_mode::modify::{ChamferKind, HandleMotion, Knob, ValueHandle};
use crate::sketch_tools::FieldId;
use cad_math::Vec2;
use cad_sketch::{Entity, EntityId};
use egui::{Event, Key, Pos2, vec2};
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

fn circle(h: &mut Harness, c: (f64, f64), r: f64) -> EntityId {
    let res = h
        .app
        .run("sketch.circle", json!({"center": [c.0, c.1], "radius": r}))
        .unwrap();
    EntityId(res["entities"][0].as_u64().unwrap() as u32)
}

fn select(h: &mut Harness, ids: &[EntityId]) {
    let ids: Vec<u32> = ids.iter().map(|e| e.0).collect();
    h.app.run("select.set", json!({"entities": ids})).unwrap();
    h.frame(vec![]);
}

fn handles(h: &Harness) -> Vec<ValueHandle> {
    h.app.sketch.modify.handles.clone()
}

fn handle(h: &Harness, knob: Knob) -> ValueHandle {
    handles(h)
        .into_iter()
        .find(|x| x.knob == knob)
        .unwrap_or_else(|| panic!("no {knob:?} handle: {:?}", handles(h)))
}

fn live(h: &Harness, id: FieldId) -> f64 {
    h.app
        .sketch
        .boxes
        .fields
        .iter()
        .find(|f| f.id == id)
        .unwrap_or_else(|| panic!("no {id:?} box"))
        .live
}

/// Sketch length of one screen point around `at`.
fn upp(h: &Harness, at: Vec2) -> f64 {
    let p = h.pos(at);
    h.uv(p + vec2(1.0, 0.0)).distance(h.uv(p))
}

/// The step dragged lengths are rounded to around `at`.
fn step(h: &Harness, at: Vec2) -> f64 {
    crate::sketch_mode::modify::nice_below(upp(h, at) * 4.0)
}

/// A point on the shaft of an arrow, where a press grabs it.
fn on_shaft(h: &Harness, hd: &ValueHandle) -> Vec2 {
    let HandleMotion::Slide { axis, .. } = hd.motion else {
        panic!("not an arrow: {hd:?}");
    };
    hd.at + axis * (upp(h, hd.at) * 25.0)
}

/// Holds the primary button down at `a` and moves to `b` (no release).
fn hold_and_move(h: &mut Harness, a: Pos2, b: Pos2) {
    h.frame(vec![Event::PointerMoved(a)]);
    h.button(a, true);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        h.frame(vec![Event::PointerMoved(a + (b - a) * t)]);
    }
}

fn release(h: &mut Harness, at: Pos2) {
    h.button(at, false);
    h.frame(vec![]);
}

fn n_arcs(h: &Harness) -> usize {
    h.sk()
        .entities
        .values()
        .filter(|e| matches!(e, Entity::Arc { .. }))
        .count()
}

/// Two lines meeting at (20, 20), picked for a fillet or chamfer.
fn corner(tool: SketchTool) -> Harness {
    let mut h = Harness::new();
    line(&mut h, (20.0, 20.0), (100.0, 20.0));
    line(&mut h, (20.0, 20.0), (20.0, 100.0));
    h.tool(tool);
    h.click(v(70.0, 20.0));
    h.click(v(20.0, 70.0));
    assert_eq!(h.app.sketch.curves.len(), 2);
    h
}

// ---------------------------------------------------------------------
// Fillet
// ---------------------------------------------------------------------

#[test]
fn the_fillet_radius_arrow_sits_on_the_arc_and_points_the_way_it_grows() {
    let h = corner(SketchTool::Fillet);
    let hd = handle(&h, Knob::Radius);
    assert!((hd.value - 10.0).abs() < 1e-9);
    // The middle of the arc of radius 10 about (30, 30).
    let mid = v(30.0, 30.0) - Vec2::new(1.0, 1.0).normalize() * 10.0;
    assert!(hd.at.distance(mid) < 1e-6, "{:?}", hd.at);
    // A larger arc has its middle farther from the corner: the arrow
    // points into the corner's opening, and the arc's middle moves
    // (sqrt 2 - 1) per unit of radius.
    let HandleMotion::Slide { axis, rate } = hd.motion else {
        panic!("an arrow");
    };
    assert!(
        axis.distance(Vec2::new(1.0, 1.0).normalize()) < 1e-6,
        "{axis:?}"
    );
    assert!((rate - 1.0 / (2f64.sqrt() - 1.0)).abs() < 1e-3, "{rate}");
}

#[test]
fn dragging_the_fillet_arrow_sets_the_radius_and_enter_makes_it() {
    let mut h = corner(SketchTool::Fillet);
    let hd = handle(&h, Knob::Radius);
    let HandleMotion::Slide { axis, rate } = hd.motion else {
        panic!("an arrow");
    };
    let grab = on_shaft(&h, &hd);
    let s = 4.0;
    let (a, b) = (h.pos(grab), h.pos(grab + axis * s));
    hold_and_move(&mut h, a, b);
    let step = step(&h, hd.at);
    let want = 10.0 + rate * s;
    let r = h.app.sketch.modify.opts.fillet_radius.expect("dragged");
    assert!((r - want).abs() <= step, "{r} vs {want} (step {step})");
    assert!(
        ((r / step).round() * step - r).abs() < 1e-9,
        "a round value"
    );
    // The box and the preview follow the drag; the arrow moved with the arc.
    assert!((live(&h, FieldId::Radius) - r).abs() < 1e-9);
    assert!(handle(&h, Knob::Radius).at.distance(hd.at + axis * s) < step);
    assert!(h.app.sketch.modify.in_progress());
    release(&mut h, b);
    assert!(h.app.sketch.modify.handle_drag.is_none());
    assert_eq!(n_arcs(&h), 0, "a drag does not make the fillet");
    h.key(Key::Enter);
    assert_eq!(n_arcs(&h), 1, "{:?}", h.app.sketch.notice);
    let arc = h
        .sk()
        .entities
        .iter()
        .find(|(_, e)| matches!(e, Entity::Arc { .. }))
        .map(|(id, _)| *id)
        .unwrap();
    assert!((h.sk().radius(arc).unwrap() - r).abs() < 1e-9);
}

#[test]
fn a_click_on_the_arrow_does_not_make_the_fillet() {
    let mut h = corner(SketchTool::Fillet);
    let grab = on_shaft(&h, &handle(&h, Knob::Radius));
    h.move_to(grab);
    assert_eq!(h.app.sketch.modify.handle_hover, Some(Knob::Radius));
    assert!(h.app.sketch.hover_entity.is_none(), "the arrow is in front");
    h.click(grab);
    assert_eq!(n_arcs(&h), 0);
    assert_eq!(h.app.sketch.curves.len(), 2, "still at the radius");
    // A click elsewhere makes it.
    h.click(v(60.0, 60.0));
    assert_eq!(n_arcs(&h), 1);
}

#[test]
fn a_drag_overrides_a_typed_radius_and_esc_puts_it_back() {
    let mut h = corner(SketchTool::Fillet);
    h.type_digits("12");
    h.frame(vec![]);
    let hd = handle(&h, Knob::Radius);
    assert!((hd.value - 12.0).abs() < 1e-9);
    let HandleMotion::Slide { axis, .. } = hd.motion else {
        panic!("an arrow");
    };
    let grab = on_shaft(&h, &hd);
    let (a, b) = (h.pos(grab), h.pos(grab + axis * 3.0));
    hold_and_move(&mut h, a, b);
    // The typed value no longer holds the radius: the box follows the drag.
    let f = &h.app.sketch.boxes.fields[0];
    assert!(f.lock.is_none() && !f.edited);
    let dragged = live(&h, FieldId::Radius);
    assert!(dragged > 15.0, "{dragged}");
    // Esc ends the drag where it started, and the tool stays.
    h.key(Key::Escape);
    assert!(h.app.sketch.modify.handle_drag.is_none());
    assert_eq!(h.app.sketch.modify.opts.fillet_radius, Some(12.0));
    assert_eq!(h.app.sketch.tool, SketchTool::Fillet);
    assert_eq!(h.app.sketch.curves.len(), 2);
    release(&mut h, b);
    assert!((live(&h, FieldId::Radius) - 12.0).abs() < 1e-9);
}

// ---------------------------------------------------------------------
// Chamfer
// ---------------------------------------------------------------------

#[test]
fn either_arrow_of_an_equal_distance_chamfer_sets_its_distance() {
    let mut h = corner(SketchTool::Chamfer);
    let hs = handles(&h);
    assert_eq!(hs.len(), 2);
    assert!(hs.iter().all(|x| x.knob == Knob::ChamferDistance));
    // At the ends of the cut, pointing away from the corner.
    let second = hs
        .iter()
        .find(|x| x.at.distance(v(20.0, 30.0)) < 1e-6)
        .copied()
        .expect("an arrow on the second line");
    assert_eq!(
        second.motion,
        HandleMotion::Slide {
            axis: Vec2::Y,
            rate: 1.0
        }
    );
    let grab = on_shaft(&h, &second);
    let (a, b) = (h.pos(grab), h.pos(grab + Vec2::Y * 6.0));
    hold_and_move(&mut h, a, b);
    release(&mut h, b);
    let d = h.app.sketch.modify.opts.chamfer_distance.expect("dragged");
    assert!((d - 16.0).abs() <= step(&h, second.at), "{d}");
    assert!((live(&h, FieldId::Distance) - d).abs() < 1e-9);
    h.key(Key::Enter);
    assert!(h.app.sketch.notice.is_none(), "{:?}", h.app.sketch.notice);
    let cut = h.lines().into_iter().any(|(_, p, q)| {
        let (p, q) = if p.x > q.x { (p, q) } else { (q, p) };
        p.distance(v(20.0 + d, 20.0)) < 1e-6 && q.distance(v(20.0, 20.0 + d)) < 1e-6
    });
    assert!(cut, "{:?}", h.lines());
}

#[test]
fn the_two_distances_have_an_arrow_each() {
    let mut h = corner(SketchTool::Chamfer);
    h.app.sketch.modify.opts.chamfer = ChamferKind::TwoDistances;
    h.frame(vec![]);
    let d2 = handle(&h, Knob::ChamferDistance2);
    let grab = on_shaft(&h, &d2);
    let (a, b) = (h.pos(grab), h.pos(grab + Vec2::Y * 10.0));
    hold_and_move(&mut h, a, b);
    release(&mut h, b);
    let opts = &h.app.sketch.modify.opts;
    assert!((opts.chamfer_distance2.unwrap() - 20.0).abs() <= step(&h, d2.at));
    assert!(opts.chamfer_distance.is_none(), "the first distance stays");
    assert!((live(&h, FieldId::Distance) - 10.0).abs() < 1e-9);
}

#[test]
fn the_chamfer_angle_ball_turns_the_cut_about_its_first_end() {
    let mut h = corner(SketchTool::Chamfer);
    h.app.sketch.modify.opts.chamfer = ChamferKind::DistanceAngle;
    h.frame(vec![]);
    let ball = handle(&h, Knob::ChamferAngle);
    assert!(ball.at.distance(v(20.0, 30.0)) < 1e-6, "{:?}", ball.at);
    assert!(
        matches!(ball.motion, HandleMotion::Turn { center, .. } if center.distance(v(30.0, 20.0)) < 1e-9)
    );
    assert!(ball.arc.is_some(), "the angle is drawn");
    // Turn the cut to 60 degrees from the first line.
    let p1 = v(30.0, 20.0);
    let to = p1 + Vec2::from_angle(120f64.to_radians()) * 15.0;
    let (a, b) = (h.pos(ball.at), h.pos(to));
    hold_and_move(&mut h, a, b);
    release(&mut h, b);
    assert_eq!(h.app.sketch.modify.opts.chamfer_angle, 60.0);
    assert!((live(&h, FieldId::Angle) - 60.0).abs() < 1e-9);
    // The ball sits where the turned cut meets the second line.
    let want = v(20.0, 20.0 + 10.0 * 60f64.to_radians().tan());
    assert!(handle(&h, Knob::ChamferAngle).at.distance(want) < 1e-6);
}

// ---------------------------------------------------------------------
// Patterns
// ---------------------------------------------------------------------

fn pattern(h: &mut Harness) -> &mut crate::sketch_mode::modify::PatternDialog {
    h.app
        .sketch
        .modify
        .pattern
        .as_mut()
        .expect("the pattern dialog")
}

#[test]
fn the_rectangular_pattern_arrow_drags_its_extent_and_flips_through_the_original() {
    let mut h = Harness::new();
    let c = circle(&mut h, (40.0, 40.0), 5.0);
    select(&mut h, &[c]);
    h.tool(SketchTool::RectangularPattern);
    h.frame(vec![]);
    {
        let d = pattern(&mut h);
        d.d1.count = "3".into();
        d.d1.distance = "10".into();
    }
    h.frame(vec![]);
    // The arrow sits at the last copy and points on along the direction.
    let hd = handle(&h, Knob::PatternDir1);
    assert!(hd.at.distance(v(60.0, 40.0)) < 1e-6, "{:?}", hd.at);
    assert!((hd.value - 20.0).abs() < 1e-9);
    let grab = on_shaft(&h, &hd);
    let (a, b) = (h.pos(grab), h.pos(grab + Vec2::X * 20.0));
    hold_and_move(&mut h, a, b);
    release(&mut h, b);
    let st = step(&h, hd.at);
    let spacing: f64 = pattern(&mut h).d1.distance.parse().unwrap();
    assert!((spacing - 20.0).abs() <= st, "{spacing}");
    assert!(!pattern(&mut h).d1.flip);
    let hd = handle(&h, Knob::PatternDir1);
    assert!((hd.at.x - (40.0 + 2.0 * spacing)).abs() < 1e-6);
    // Back through the original: the copies go the other way.
    let grab = on_shaft(&h, &hd);
    let (a, b) = (h.pos(grab), h.pos(grab - Vec2::X * 70.0));
    hold_and_move(&mut h, a, b);
    release(&mut h, b);
    let d = pattern(&mut h).clone();
    assert!(d.d1.flip, "{:?}", d.d1);
    let spacing: f64 = d.d1.distance.parse().unwrap();
    assert!((spacing - 15.0).abs() <= st, "{spacing}");
    let hd = handle(&h, Knob::PatternDir1);
    assert!(hd.at.x < 40.0, "{:?}", hd.at);
    // The flipped arrow still points away from the original.
    assert!(matches!(hd.motion, HandleMotion::Slide { axis, .. } if axis.x < 0.0));
    assert!(crate::sketch_mode::modify::accept(&mut h.app));
    let xs: Vec<f64> = h
        .sk()
        .entities
        .values()
        .filter_map(|e| match e {
            Entity::Circle { center, .. } => Some(h.sk().point(*center).unwrap().x),
            _ => None,
        })
        .collect();
    assert_eq!(xs.len(), 3);
    assert!(xs.iter().all(|x| *x <= 40.0 + 1e-9), "{xs:?}");
}

#[test]
fn a_second_direction_has_its_own_arrow() {
    let mut h = Harness::new();
    let c = circle(&mut h, (40.0, 40.0), 5.0);
    select(&mut h, &[c]);
    h.tool(SketchTool::RectangularPattern);
    h.frame(vec![]);
    assert!(handles(&h).iter().all(|x| x.knob != Knob::PatternDir2));
    {
        let d = pattern(&mut h);
        d.second = true;
        d.d2.count = "2".into();
        d.d2.distance = "15".into();
    }
    h.frame(vec![]);
    let hd = handle(&h, Knob::PatternDir2);
    assert!(hd.at.distance(v(40.0, 55.0)) < 1e-6, "{:?}", hd.at);
    let grab = on_shaft(&h, &hd);
    let (a, b) = (h.pos(grab), h.pos(grab + Vec2::Y * 10.0));
    hold_and_move(&mut h, a, b);
    release(&mut h, b);
    let dist: f64 = pattern(&mut h).d2.distance.parse().unwrap();
    assert!((dist - 25.0).abs() <= step(&h, hd.at), "{dist}");
}

#[test]
fn the_circular_pattern_ball_turns_its_total_angle() {
    let mut h = Harness::new();
    let c = circle(&mut h, (60.0, 40.0), 5.0);
    select(&mut h, &[c]);
    h.tool(SketchTool::CircularPattern);
    h.frame(vec![]);
    assert!(handles(&h).is_empty(), "no centre yet");
    h.click(v(20.0, 40.0));
    let centre = pattern(&mut h).center.expect("centre");
    {
        let d = pattern(&mut h);
        d.count = "4".into();
        d.angle = "180".into();
    }
    h.frame(vec![]);
    // Just outside the circle through the selection, at the end of the
    // angle.
    let ball = handle(&h, Knob::PatternAngle);
    let r = v(60.0, 40.0).distance(centre) + upp(&h, centre) * 24.0;
    let want = centre + Vec2::from_angle(std::f64::consts::PI) * r;
    assert!(ball.at.distance(want) < 1e-3, "{:?}", ball.at);
    // A quarter turn back.
    let to = centre + Vec2::from_angle(std::f64::consts::FRAC_PI_2) * r;
    let (a, b) = (h.pos(ball.at), h.pos(to));
    hold_and_move(&mut h, a, b);
    release(&mut h, b);
    assert_eq!(pattern(&mut h).angle, "90");
    assert!(pattern(&mut h).error.is_none());
    // The pick of the centre stays: the press on the ball was not a click.
    assert_eq!(pattern(&mut h).center, Some(centre));
    assert!(crate::sketch_mode::modify::accept(&mut h.app));
    let n = h
        .sk()
        .entities
        .values()
        .filter(|e| matches!(e, Entity::Circle { .. }))
        .count();
    assert_eq!(n, 4);
}

#[test]
fn handles_only_show_while_their_tool_runs() {
    let mut h = corner(SketchTool::Fillet);
    assert!(!handles(&h).is_empty());
    h.tool(SketchTool::Line(Default::default()));
    h.frame(vec![]);
    assert!(handles(&h).is_empty());
    assert!(h.app.sketch.modify.handle_hover.is_none());
}

// ---------------------------------------------------------------------
// Offset and Scale: values that follow the cursor in round steps
// ---------------------------------------------------------------------

#[test]
fn an_offset_that_follows_the_cursor_takes_round_steps() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let l = line(&mut h, (-40.0, 0.0), (40.0, 0.0));
    h.tool(SketchTool::Offset);
    h.click(v(0.0, 0.0));
    assert_eq!(h.app.sketch.curves, vec![l]);
    let at = v(0.0, 7.37);
    h.move_to(at);
    let st = step(&h, at);
    let d = live(&h, FieldId::Distance);
    assert!(
        ((d / st).round() * st - d).abs() < 1e-9,
        "{d} in steps of {st}"
    );
    assert!((d - 7.37).abs() <= st / 2.0 + 1e-9, "{d}");
    // Ctrl: exactly at the cursor.
    h.modifiers = egui::Modifiers::COMMAND;
    h.move_to(at);
    let exact = live(&h, FieldId::Distance);
    h.modifiers = egui::Modifiers::NONE;
    assert!((exact - h.uv(h.pos(at)).y).abs() < 1e-6, "{exact}");
}

#[test]
fn a_scale_factor_that_follows_the_cursor_takes_round_steps() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let l = line(&mut h, (0.0, 0.0), (30.0, 0.0));
    select(&mut h, &[l]);
    h.tool(SketchTool::Scale);
    h.click(v(0.0, 0.0));
    let at = v(0.0, 37.3);
    h.move_to(at);
    let f = live(&h, FieldId::Factor);
    let st = crate::sketch_mode::modify::nice_below(upp(&h, at) * 4.0 / 30.0);
    assert!(
        ((f / st).round() * st - f).abs() < 1e-9,
        "{f} in steps of {st}"
    );
    assert!((f - 37.3 / 30.0).abs() <= st / 2.0 + 1e-9, "{f}");
}

// ---------------------------------------------------------------------
// Move/Copy in the right-click menu
// ---------------------------------------------------------------------

#[test]
fn right_clicking_geometry_offers_move_copy_for_it() {
    let mut h = Harness::new();
    let l = line(&mut h, (20.0, 20.0), (80.0, 30.0));
    let labels = |h: &Harness| -> Vec<String> {
        crate::sketch_mode::menu::entries(&h.app)
            .iter()
            .flat_map(|e| e.flatten())
            .map(|e| e.label.clone())
            .collect()
    };
    h.right_click(v(50.0, 25.0));
    assert_eq!(h.selected(), vec![l]);
    let l1 = labels(&h);
    let at = |s: &str| l1.iter().position(|x| x == s).unwrap();
    assert_eq!(l1.iter().filter(|x| *x == "Move/Copy").count(), 1);
    assert_eq!(at("Move/Copy"), at("1 selected") + 1, "{l1:?}");
    h.click_text("Move/Copy");
    assert_eq!(h.app.sketch.tool, SketchTool::Move);
    h.frame(vec![]);
    let d = h.app.sketch.modify.mover.as_ref().expect("the dialog");
    assert_eq!(d.entities, vec![l]);
    assert!(h.shows("Move/Copy") || h.shows("Sketch Objects"));
}

// ---------------------------------------------------------------------
// Pictures
// ---------------------------------------------------------------------

/// Dumps pictures of the fillet, chamfer and pattern manipulators when
/// `DEUTERIUMCAD_PREVIEW_DIR` is set.
#[test]
fn preview_value_handles() {
    use crate::headless;
    let Some(dir) = headless::output_dir() else {
        return;
    };
    let screen = |app: &crate::app::CadApp, h: &headless::Headless, uv: Vec2| {
        let frame = app
            .session
            .document
            .plane_of(app.session.active_sketch.unwrap())
            .unwrap();
        let (px, _) = app.camera.project(frame.uv_to_world(uv)).unwrap();
        let ppp = h.ctx.pixels_per_point();
        let r = app.viewport_rect;
        egui::pos2(r.min.x + px.x as f32 / ppp, r.min.y + px.y as f32 / ppp)
    };
    let shots: [(&str, SketchTool, Option<ChamferKind>); 4] = [
        ("fillet", SketchTool::Fillet, None),
        (
            "chamfer",
            SketchTool::Chamfer,
            Some(ChamferKind::EqualDistance),
        ),
        (
            "chamfer-angle",
            SketchTool::Chamfer,
            Some(ChamferKind::DistanceAngle),
        ),
        ("pattern", SketchTool::RectangularPattern, None),
    ];
    for (name, tool, kind) in shots {
        let (mut h, mut app) = headless::new_app(1.0);
        headless::enter_sketch(&mut h, &mut app);
        if tool == SketchTool::RectangularPattern {
            let r = app
                .run(
                    "sketch.circle",
                    json!({"center": [0.0, 0.0], "radius": 6.0}),
                )
                .unwrap();
            let c = r["entities"][0].as_u64().unwrap();
            app.run("select.set", json!({"entities": [c]})).unwrap();
            app.sketch.activate(tool);
            h.settle(&mut app, 3);
        } else {
            for (a, b) in [([0.0, 0.0], [60.0, 0.0]), ([0.0, 0.0], [0.0, 60.0])] {
                app.run("sketch.line", json!({"start": a, "end": b}))
                    .unwrap();
            }
            if let Some(k) = kind {
                app.sketch.modify.opts.chamfer = k;
            }
            app.sketch.activate(tool);
            for uv in [v(40.0, 0.0), v(0.0, 40.0)] {
                let p = screen(&app, &h, uv);
                // Far apart in time: never a double click.
                for _ in 0..40 {
                    h.app_frame_with(&mut app, vec![headless::pointer_move(p.x, p.y)]);
                }
                h.app_frame_with(&mut app, vec![headless::pointer_button(p.x, p.y, true)]);
                h.app_frame_with(&mut app, vec![headless::pointer_button(p.x, p.y, false)]);
            }
        }
        h.settle(&mut app, 2);
        // Hover the first handle so it is drawn hot.
        let hd = app
            .sketch
            .modify
            .handles
            .first()
            .copied()
            .unwrap_or_else(|| panic!("{name}: no handles, {:?}", app.sketch.curves));
        let at = match hd.motion {
            HandleMotion::Slide { axis, .. } => {
                let p = screen(&app, &h, hd.at);
                let q = screen(&app, &h, hd.at + axis);
                p + (q - p).normalized() * 25.0
            }
            HandleMotion::Turn { .. } => screen(&app, &h, hd.at),
        };
        for _ in 0..3 {
            h.app_frame_with(&mut app, vec![headless::pointer_move(at.x, at.y)]);
        }
        let img = h.app_frame(&mut app);
        let c = screen(&app, &h, v(15.0, 15.0));
        let (w, hh) = (460.0, 320.0);
        img.crop(
            (c.x - w / 2.0).max(0.0) as usize,
            (c.y - hh / 2.0).max(0.0) as usize,
            w as usize,
            hh as usize,
        )
        .save_png(&dir.join(format!("handles-{name}.png")), 1);
    }
}

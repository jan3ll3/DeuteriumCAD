//! Move/Copy driven through the headless application: the dialog, the
//! manipulator (arrows, ring, square), dragging the selection, Point to
//! Point, Create Copy, typed values, Set Pivot, OK as one `sketch.move`,
//! and Esc / Cancel rolling the preview back.

use super::harness::*;
use crate::sketch_mode::gizmo::{self, Handle};
use crate::sketch_mode::modify::{self, Grab, MoveArm, MoveDialog};
use crate::sketch_mode::{MoveMode, SketchTool};
use crate::sketch_tools::{FieldId, Spec};
use cad_math::Vec2;
use cad_sketch::{ConstraintKind, Entity, EntityId};
use egui::{Event, Key, Modifiers, Pos2, vec2};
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

fn ends(h: &Harness, l: EntityId) -> (Vec2, Vec2) {
    let (s, e) = h.sk().endpoints(l).unwrap();
    (h.sk().point(s).unwrap(), h.sk().point(e).unwrap())
}

fn near(a: Vec2, b: Vec2) -> bool {
    (a - b).length() < 1e-6
}

fn dialog(h: &Harness) -> &MoveDialog {
    h.app
        .sketch
        .modify
        .mover
        .as_ref()
        .expect("the Move/Copy dialog is open")
}

fn mode(h: &Harness) -> MoveMode {
    h.app.sketch.modify.opts.move_mode
}

/// The command OK would run now.
fn pending(h: &Harness) -> Option<Value> {
    match &h.app.sketch.draft.spec {
        Some(Spec::Command { command, args }) => {
            assert_eq!(*command, "sketch.move");
            Some(args.clone())
        }
        _ => None,
    }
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

/// The manipulator's origin on the screen.
fn origin_px(h: &Harness) -> Pos2 {
    h.pos(dialog(h).origin(mode(h)).expect("a manipulator"))
}

/// A point of the ring on the screen, `degrees` from the sketch X axis
/// (the view looks straight at the sketch: y goes up the screen).
fn ring_px(h: &Harness, degrees: f32) -> Pos2 {
    let (s, c) = degrees.to_radians().sin_cos();
    origin_px(h) + vec2(c, -s) * gizmo::RING
}

/// Clicks a widget of the dialog.
fn press(h: &mut Harness, name: &str) {
    let r = crate::ui::marked(&h.ctx, ("move_dialog", name))
        .unwrap_or_else(|| panic!("{name} is not in the dialog"));
    h.click_px(r.center());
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

/// A vertical line from (0, 30) to (0, 50), selected, and Move/Copy opened
/// on it with `M` (grid snapping off, so drags move by exactly what the
/// pointer did).
fn opened(mode: MoveMode) -> (Harness, EntityId) {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let l = line(&mut h, (0.0, 30.0), (0.0, 50.0));
    h.app.run("select.set", json!({"entities": [l.0]})).unwrap();
    h.app.sketch.modify.opts.move_mode = mode;
    h.key(Key::M);
    h.frame(vec![]);
    (h, l)
}

#[test]
fn m_opens_the_dialog_on_the_selection_with_the_manipulator_in_its_middle() {
    let (mut h, l) = opened(MoveMode::FreeMove);
    assert_eq!(h.app.sketch.tool, SketchTool::Move);
    assert!(h.shows("Move/Copy"), "the dialog");
    assert!(h.shows("1 selected") && h.shows("Free Move") && h.shows("Sketch Objects"));
    for label in [
        "X Distance",
        "Y Distance",
        "Angle",
        "Set Pivot",
        "Create Copy",
        "OK",
    ] {
        assert!(h.shows(label), "{label}");
    }
    let d = dialog(&h);
    assert_eq!(d.entities, vec![l]);
    assert!(near(d.pivot.unwrap(), v(0.0, 40.0)), "{:?}", d.pivot);
    assert!(!d.pivot_set);
    assert!(pending(&h).is_none(), "nothing moved yet");
    // Every part highlights under the pointer.
    let o = origin_px(&h);
    for (at, part) in [
        (o, Some(Handle::Center)),
        (o + vec2(50.0, 0.0), Some(Handle::ArrowX)),
        (o + vec2(0.0, -50.0), Some(Handle::ArrowY)),
        (ring_px(&h, 225.0), Some(Handle::Ring)),
        (o + vec2(-30.0, 12.0), None),
    ] {
        h.frame(vec![Event::PointerMoved(at)]);
        assert_eq!(dialog(&h).hover, part, "{at:?}");
    }
    // The boxes sit at the arrow tips and on the ring.
    assert_eq!(
        box_ids(&h),
        vec![FieldId::DeltaX, FieldId::DeltaY, FieldId::Angle]
    );
    // Translate shows the arrows and the square, Rotate only the ring.
    let (mut h, _) = opened(MoveMode::Translate);
    let o = origin_px(&h);
    h.frame(vec![Event::PointerMoved(ring_px(&h, 225.0))]);
    assert_eq!(dialog(&h).hover, None);
    h.frame(vec![Event::PointerMoved(o + vec2(50.0, 0.0))]);
    assert_eq!(dialog(&h).hover, Some(Handle::ArrowX));
    assert_eq!(box_ids(&h), vec![FieldId::DeltaX, FieldId::DeltaY]);
    let (mut h, _) = opened(MoveMode::Rotate);
    let o = origin_px(&h);
    h.frame(vec![Event::PointerMoved(o + vec2(gizmo::RING, 0.0))]);
    assert_eq!(dialog(&h).hover, Some(Handle::Ring));
    h.frame(vec![Event::PointerMoved(o)]);
    assert_eq!(dialog(&h).hover, None);
    assert_eq!(box_ids(&h), vec![FieldId::Angle]);
}

#[test]
fn dragging_an_arrow_moves_along_its_axis_and_ok_is_one_sketch_move() {
    let (mut h, l) = opened(MoveMode::Translate);
    let depth = h.undo_depth();
    let o = origin_px(&h);
    let a = o + vec2(50.0, 0.0);
    let b = a + vec2(60.0, 25.0);
    hold_and_move(&mut h, a, b);
    // Only the X part of the pointer's motion counts.
    let dx = h.uv(b).x - h.uv(a).x;
    assert!(dx > 1.0);
    let d = dialog(&h);
    assert!(matches!(
        d.drag.map(|d| d.grab),
        Some(Grab::Handle(Handle::ArrowX))
    ));
    assert!(
        (d.delta.x - dx).abs() < 1e-9 && d.delta.y == 0.0,
        "{:?}",
        d.delta
    );
    // The box at the tip shows the distance live, and the line follows.
    assert!((live(&h, FieldId::DeltaX) - dx).abs() < 1e-9);
    let (s, e) = ends(&h, l);
    assert!(near(s, v(dx, 30.0)) && near(e, v(dx, 50.0)), "{s:?} {e:?}");
    assert_eq!(h.undo_depth(), depth + 1, "the preview's snapshot");
    release(&mut h, b);
    assert!(dialog(&h).drag.is_none());
    assert!(near(ends(&h, l).0, v(dx, 30.0)), "it stays after the drop");
    // The Y arrow adds to it.
    let o = origin_px(&h);
    let a = o + vec2(0.0, -40.0);
    h.drag_px(a, a + vec2(-15.0, -30.0));
    let dy = h.uv(a + vec2(-15.0, -30.0)).y - h.uv(a).y;
    let d = dialog(&h);
    assert!((d.delta.x - dx).abs() < 1e-9 && (d.delta.y - dy).abs() < 1e-9);
    let args = pending(&h).unwrap();
    assert_eq!(args["mode"], json!("translate"));
    assert_eq!(args["entities"], json!([l.0]));
    assert_eq!(args["copy"], json!(false));
    // OK (Enter) runs sketch.move instead of the preview: one undo step.
    h.frame(vec![
        Harness::key_event(Key::Enter, true),
        Harness::key_event(Key::Enter, false),
    ]);
    // The command ran and ended the tool: the status line already shows
    // the Select tool's hint in that frame (it no longer lags a frame
    // behind, when it showed the command's title in between).
    assert_eq!(h.app.status, SketchTool::Select.hint(), "the command ran");
    h.frame(vec![]);
    assert_eq!(h.app.sketch.tool, SketchTool::Select, "the command ends");
    assert!(h.app.sketch.modify.mover.is_none());
    assert_eq!(h.undo_depth(), depth + 1);
    let (s, e) = ends(&h, l);
    assert!(
        near(s, v(dx, 30.0 + dy)) && near(e, v(dx, 50.0 + dy)),
        "{s:?} {e:?}"
    );
    h.app.run("document.undo", json!({})).unwrap();
    h.frame(vec![]);
    let (s, e) = ends(&h, l);
    assert!(near(s, v(0.0, 30.0)) && near(e, v(0.0, 50.0)));
}

#[test]
fn the_ring_turns_about_the_pivot_and_shift_snaps_to_15_degrees() {
    let (mut h, l) = opened(MoveMode::Rotate);
    let a = ring_px(&h, 0.0);
    let b = ring_px(&h, 37.0);
    hold_and_move(&mut h, a, b);
    let angle = dialog(&h).angle;
    assert!((angle - 37.0).abs() < 0.5, "{angle}");
    assert!((live(&h, FieldId::Angle) - angle).abs() < 1e-9);
    // With Shift the angle goes in steps of 15 degrees.
    h.modifiers = Modifiers::SHIFT;
    h.frame(vec![Event::PointerMoved(b + vec2(0.0, 1.0))]);
    assert_eq!(dialog(&h).angle, 30.0);
    h.frame(vec![Event::PointerMoved(ring_px(&h, 50.0))]);
    assert_eq!(dialog(&h).angle, 45.0);
    // Round past a half turn the angle keeps counting, and back.
    for deg in [100.0, 160.0, 220.0] {
        h.frame(vec![Event::PointerMoved(ring_px(&h, deg))]);
    }
    assert_eq!(dialog(&h).angle, 225.0);
    for deg in [160.0, 100.0, 30.0] {
        h.frame(vec![Event::PointerMoved(ring_px(&h, deg))]);
    }
    assert_eq!(dialog(&h).angle, 30.0);
    let at = ring_px(&h, 30.0);
    release(&mut h, at);
    h.modifiers = Modifiers::NONE;
    h.frame(vec![]);
    // The line turned 30 degrees about its middle.
    let (s, _) = ends(&h, l);
    let c = 30f64.to_radians();
    assert!(near(s, v(10.0 * c.sin(), 40.0 - 10.0 * c.cos())), "{s:?}");
    let args = pending(&h).unwrap();
    assert_eq!(
        args,
        json!({"mode": "rotate", "center": [0.0, 40.0], "angle": 30.0, "entities": [l.0], "copy": false})
    );
    press(&mut h, "OK");
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    let (s, _) = ends(&h, l);
    assert!(near(s, v(10.0 * c.sin(), 40.0 - 10.0 * c.cos())), "{s:?}");
}

#[test]
fn free_move_drags_the_square_or_the_selection_itself() {
    let (mut h, l) = opened(MoveMode::FreeMove);
    // The square goes where the pointer goes.
    let o = origin_px(&h);
    let to = o + vec2(40.0, -30.0);
    h.drag_px(o, to);
    let target = h.uv(to);
    assert!(close(
        dialog(&h).origin(MoveMode::FreeMove).unwrap(),
        target
    ));
    let d0 = dialog(&h).delta;
    assert!(close(d0, target - v(0.0, 40.0)));
    assert!(near(ends(&h, l).0, v(0.0, 30.0) + d0));
    // Dragging the (moved) line, away from the manipulator, moves it on by
    // what the pointer did.
    let on = h.pos(v(0.0, 33.0) + d0);
    let away = on + vec2(30.0, 20.0);
    h.drag_px(on, away);
    let step = h.uv(away) - h.uv(on);
    let d1 = dialog(&h).delta;
    assert!(close(d1, d0 + step), "{d1:?} vs {:?}", d0 + step);
    assert!(near(ends(&h, l).1, v(0.0, 50.0) + d1));
    // An X distance and an angle together make one free move.
    h.app.sketch.modify.mover.as_mut().unwrap().angle = 90.0;
    h.frame(vec![]);
    let args = pending(&h).unwrap();
    assert_eq!(args["mode"], json!("free_move"));
    assert_eq!(args["center"], json!([0.0, 40.0]));
    h.key(Key::Enter);
    let moved = v(0.0, 40.0) + d1;
    let (s, e) = ends(&h, l);
    assert!(
        near(s, moved + v(10.0, 0.0)) && near(e, moved + v(-10.0, 0.0)),
        "{s:?} {e:?}"
    );
}

#[test]
fn point_to_point_moves_from_the_origin_point_to_the_target_point() {
    let mut h = Harness::new();
    let l = line(&mut h, (0.0, 30.0), (0.0, 50.0));
    let other = line(&mut h, (30.0, 0.0), (30.0, 10.0));
    h.app.run("select.set", json!({"entities": [l.0]})).unwrap();
    h.app.sketch.modify.opts.move_mode = MoveMode::PointToPoint;
    h.key(Key::M);
    assert_eq!(dialog(&h).arm, MoveArm::Origin, "the Origin Point is next");
    assert!(h.app.status.contains("move from"), "{}", h.app.status);
    assert!(h.shows("Origin Point") && h.shows("Target Point"));
    // The picks snap to points like the drawing tools.
    h.click(v(0.3, 50.2));
    let d = dialog(&h);
    assert_eq!(d.from, Some(v(0.0, 50.0)));
    assert_eq!(d.arm, MoveArm::Target);
    assert!(h.app.status.contains("move to"), "{}", h.app.status);
    // The selection follows the cursor until the target is clicked.
    h.move_to(v(20.0, 20.0));
    assert!(near(ends(&h, l).1, v(20.0, 20.0)));
    h.click(v(30.2, 9.8));
    let d = dialog(&h);
    assert_eq!(d.to, Some(v(30.0, 10.0)));
    assert!(h.shows("0.000, 50.000") && h.shows("30.000, 10.000"));
    h.move_to(v(-40.0, -40.0));
    assert!(near(ends(&h, l).1, v(30.0, 10.0)), "the target stays");
    assert_eq!(
        pending(&h).unwrap(),
        json!({"mode": "point_to_point", "from": [0.0, 50.0], "to": [30.0, 10.0], "entities": [l.0], "copy": false})
    );
    h.key(Key::Enter);
    let (s, e) = ends(&h, l);
    assert!(
        near(s, v(30.0, -10.0)) && near(e, v(30.0, 10.0)),
        "{s:?} {e:?}"
    );
    assert!(
        near(ends(&h, other).1, v(30.0, 10.0)),
        "the other line stays"
    );
}

#[test]
fn create_copy_moves_a_copy_with_the_constraints_and_leaves_the_original() {
    let mut h = Harness::new();
    h.app
        .run(
            "sketch.rectangle",
            json!({"corner1": [0.0, 0.0], "corner2": [20.0, 10.0]}),
        )
        .unwrap();
    let rect: Vec<EntityId> = h
        .sk()
        .curves()
        .filter(|c| matches!(h.sk().entities[c], Entity::Line { .. }))
        .collect();
    assert_eq!(rect.len(), 4);
    let hv = |h: &Harness| {
        h.kinds()
            .iter()
            .filter(|k| {
                matches!(
                    k,
                    ConstraintKind::Horizontal(_) | ConstraintKind::Vertical(_)
                )
            })
            .count()
    };
    let before = hv(&h);
    let ids: Vec<u32> = rect.iter().map(|e| e.0).collect();
    h.app.run("select.set", json!({"entities": ids})).unwrap();
    h.app.sketch.modify.opts.move_mode = MoveMode::Translate;
    h.key(Key::M);
    press(&mut h, "Create Copy");
    assert!(h.app.sketch.modify.opts.copy);
    h.move_to(v(-30.0, -30.0));
    h.type_digits("40");
    // The preview shows the copy (drawn in the preview colour) and the
    // original where it was.
    assert_eq!(h.lines().len(), 8);
    assert!(!h.app.sketch.modify.ghosts.is_empty());
    assert!(near(ends(&h, rect[0]).0, v(0.0, 0.0)));
    assert_eq!(pending(&h).unwrap()["copy"], json!(true));
    let depth = h.undo_depth();
    h.key(Key::Enter);
    assert_eq!(
        h.undo_depth(),
        depth,
        "the preview's step became the command's"
    );
    assert_eq!(h.lines().len(), 8);
    assert!(near(ends(&h, rect[0]).0, v(0.0, 0.0)), "the original stays");
    assert!(
        h.lines().iter().any(|(_, a, _)| near(*a, v(40.0, 0.0))),
        "{:?}",
        h.lines()
    );
    // The copy carries the rectangle's constraints.
    assert_eq!(hv(&h), 2 * before);
    let s = h.app.session.document.solved_sketch(h.sketch).unwrap();
    assert_eq!(s.profiles.len(), 2);
}

#[test]
fn typed_values_apply_in_the_boxes_and_in_the_dialog() {
    let (mut h, l) = opened(MoveMode::FreeMove);
    h.move_to(v(-40.0, -40.0));
    // Typing goes to the X box, Tab moves on to Y and to the angle.
    h.type_digits("25");
    assert_eq!(dialog(&h).delta, v(25.0, 0.0));
    assert!(near(ends(&h, l).0, v(25.0, 30.0)), "the preview follows");
    h.key(Key::Tab);
    h.type_digits("-5");
    h.key(Key::Tab);
    h.type_digits("90");
    let d = dialog(&h);
    assert_eq!(d.delta, v(25.0, -5.0));
    assert_eq!(d.angle, 90.0);
    assert_eq!(
        pending(&h).unwrap(),
        json!({"mode": "free_move", "center": [0.0, 40.0], "angle": 90.0, "delta": [25.0, -5.0], "entities": [l.0], "copy": false})
    );
    // The dialog shows the same values; a value typed there applies too.
    assert!(h.shows("25") && h.shows("-5") && h.shows("90"));
    press(&mut h, "Y Distance");
    h.ctrl(Key::A);
    h.text("12");
    h.frame(vec![]);
    assert_eq!(dialog(&h).delta, v(25.0, 12.0));
    assert_eq!(
        live(&h, FieldId::DeltaY),
        12.0,
        "the box follows the dialog"
    );
    // An expression is a value; a parameter definition is refused.
    h.ctrl(Key::A);
    h.text("2*3");
    h.frame(vec![]);
    assert_eq!(dialog(&h).delta.y, 6.0);
    press(&mut h, "Angle");
    h.ctrl(Key::A);
    h.text("a=30");
    h.frame(vec![]);
    assert_eq!(dialog(&h).angle, 90.0, "unchanged");
    assert!(h.shows("Angle: this value cannot define a parameter"));
    // A click on empty canvas leaves the field (Esc would cancel the move).
    h.click(v(-60.0, -60.0));
    assert_eq!(h.app.sketch.tool, SketchTool::Move);
    h.key(Key::Enter);
    // Turned 90 degrees about (0, 40), then moved by (25, 6).
    let (s, e) = ends(&h, l);
    assert!(
        near(s, v(35.0, 46.0)) && near(e, v(15.0, 46.0)),
        "{s:?} {e:?}"
    );
    assert!(h.app.session.document.parameters().items.get("a").is_none());
}

#[test]
fn esc_and_cancel_roll_the_preview_back_with_nothing_to_redo() {
    let (mut h, l) = opened(MoveMode::Translate);
    let depth = h.undo_depth();
    let o = origin_px(&h);
    h.drag_px(o + vec2(50.0, 0.0), o + vec2(110.0, 0.0));
    assert!(!near(ends(&h, l).0, v(0.0, 30.0)));
    assert_eq!(h.undo_depth(), depth + 1);
    h.key(Key::Escape);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert!(near(ends(&h, l).0, v(0.0, 30.0)), "back where it was");
    assert_eq!(h.undo_depth(), depth);
    assert!(!h.app.session.document.can_redo(), "nothing to redo");
    // The dialog's Cancel does the same.
    h.key(Key::M);
    h.move_to(v(-40.0, -40.0));
    h.type_digits("10");
    assert!(near(ends(&h, l).0, v(10.0, 30.0)));
    press(&mut h, "Cancel");
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert!(near(ends(&h, l).0, v(0.0, 30.0)));
    assert_eq!(h.undo_depth(), depth);
    assert!(!h.app.session.document.can_redo());
    // Esc during a drag only ends the drag, where it started.
    h.key(Key::M);
    let o = origin_px(&h);
    hold_and_move(&mut h, o + vec2(50.0, 0.0), o + vec2(90.0, 0.0));
    assert!(dialog(&h).delta.x > 1.0);
    h.key(Key::Escape);
    assert_eq!(h.app.sketch.tool, SketchTool::Move, "the dialog stays");
    assert_eq!(dialog(&h).delta, v(0.0, 0.0));
    release(&mut h, o + vec2(90.0, 0.0));
    assert!(near(ends(&h, l).0, v(0.0, 30.0)));
    assert_eq!(h.undo_depth(), depth);
    // Switching to another tool drops the preview too.
    let o = origin_px(&h);
    h.drag_px(o + vec2(50.0, 0.0), o + vec2(80.0, 0.0));
    assert_eq!(h.undo_depth(), depth + 1);
    h.key(Key::L);
    assert_eq!(h.app.sketch.tool, SketchTool::Line(Default::default()));
    assert!(near(ends(&h, l).0, v(0.0, 30.0)));
    assert_eq!(h.undo_depth(), depth);
}

#[test]
fn set_pivot_moves_the_manipulator_and_the_turn_follows_it() {
    let (mut h, l) = opened(MoveMode::Rotate);
    press(&mut h, "Set Pivot");
    assert_eq!(dialog(&h).arm, MoveArm::Pivot);
    assert!(h.shows("Done"));
    // The click snaps to the end point; the geometry stays.
    h.click(v(0.2, 30.3));
    assert!(near(dialog(&h).pivot.unwrap(), v(0.0, 30.0)));
    assert!(near(ends(&h, l).1, v(0.0, 50.0)));
    press(&mut h, "Done");
    assert_eq!(dialog(&h).arm, MoveArm::Selection);
    assert!(dialog(&h).pivot_set);
    h.move_to(v(-40.0, -40.0));
    h.type_digits("90");
    assert!(near(ends(&h, l).1, v(-20.0, 30.0)), "{:?}", ends(&h, l));
    assert_eq!(pending(&h).unwrap()["center"], json!([0.0, 30.0]));
    // Set Pivot's Cancel puts the manipulator back.
    press(&mut h, "Set Pivot");
    h.click(v(-30.0, -30.0));
    assert!(close(
        dialog(&h).origin(MoveMode::Rotate).unwrap(),
        v(-30.0, -30.0)
    ));
    assert!(
        near(ends(&h, l).1, v(-20.0, 30.0)),
        "the geometry stays put"
    );
    press(&mut h, "Pivot Cancel");
    assert!(near(dialog(&h).pivot.unwrap(), v(0.0, 30.0)));
    // Esc while setting the pivot is Cancel for the pivot only.
    press(&mut h, "Set Pivot");
    h.click(v(-30.0, -30.0));
    h.key(Key::Escape);
    assert_eq!(h.app.sketch.tool, SketchTool::Move);
    assert!(near(dialog(&h).pivot.unwrap(), v(0.0, 30.0)));
    h.key(Key::Enter);
    assert!(near(ends(&h, l).1, v(-20.0, 30.0)));
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
}

#[test]
fn clicks_add_and_remove_geometry_and_a_window_adds_several() {
    let mut h = Harness::new();
    let a = line(&mut h, (0.0, 30.0), (0.0, 50.0));
    let b = line(&mut h, (60.0, 30.0), (60.0, 50.0));
    h.key(Key::M);
    assert!(h.shows("Select"), "waiting for picks");
    assert!(
        h.app.status.contains("Click the curves"),
        "{}",
        h.app.status
    );
    assert!(pending(&h).is_none());
    // (The clicks stay clear of the manipulator and its boxes, at y = 40.)
    h.click(v(0.0, 33.0));
    assert_eq!(h.selected(), vec![a]);
    assert!(h.shows("1 selected"));
    h.click(v(60.0, 33.0));
    assert_eq!(h.selected(), vec![a, b]);
    assert!(near(dialog(&h).pivot.unwrap(), v(30.0, 40.0)));
    // A second click takes it out; Shift only adds.
    h.click(v(0.0, 33.0));
    assert_eq!(h.selected(), vec![b]);
    h.click_with(v(60.0, 33.0), Modifiers::SHIFT);
    assert_eq!(h.selected(), vec![b]);
    // A window from empty space adds what it encloses.
    h.drag(v(-10.0, 20.0), v(70.0, 60.0));
    let sel = h.selected();
    assert!(sel.contains(&a) && sel.contains(&b), "{sel:?}");
    assert!(dialog(&h).entities.contains(&a));
    // The origin point cannot move.
    h.click(v(0.0, 0.0));
    assert!(!h.selected().contains(&cad_sketch::Sketch::ORIGIN));
}

#[test]
fn the_manipulator_keeps_its_size_on_screen_when_zooming_and_on_dense_screens() {
    for ppp in [1.0, 2.0] {
        let mut h = Harness::with_ppp(ppp);
        h.app.sketch.options.snap_to_grid = false;
        let l = line(&mut h, (0.0, -10.0), (0.0, 10.0));
        h.app.run("select.set", json!({"entities": [l.0]})).unwrap();
        h.key(Key::M);
        for zoom in [1.0, 2.5, 0.6] {
            h.app.camera.distance = 330.0 * zoom;
            h.frame(vec![]);
            let o = origin_px(&h);
            h.frame(vec![Event::PointerMoved(o + vec2(gizmo::ARROW - 3.0, 0.0))]);
            assert_eq!(dialog(&h).hover, Some(Handle::ArrowX), "{ppp} {zoom}");
            h.frame(vec![Event::PointerMoved(
                o + vec2(0.0, -(gizmo::ARROW - 3.0)),
            )]);
            assert_eq!(dialog(&h).hover, Some(Handle::ArrowY), "{ppp} {zoom}");
            h.frame(vec![Event::PointerMoved(
                o + vec2(gizmo::ARROW + 12.0, 0.0),
            )]);
            assert_eq!(dialog(&h).hover, None, "{ppp} {zoom}");
        }
    }
}

#[test]
fn connected_curves_stretch_in_the_preview() {
    let mut h = Harness::new();
    let r = h
        .app
        .run(
            "sketch.polyline",
            json!({"points": [[0.0, 0.0], [20.0, 0.0], [20.0, 20.0]]}),
        )
        .unwrap();
    let lines: Vec<EntityId> = r["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| EntityId(e.as_u64().unwrap() as u32))
        .collect();
    h.app
        .run("select.set", json!({"entities": [lines[0].0]}))
        .unwrap();
    h.app.sketch.modify.opts.move_mode = MoveMode::Translate;
    h.key(Key::M);
    h.move_to(v(-40.0, -40.0));
    // The first Tab enters the X box, the next one the Y box.
    h.key(Key::Tab);
    h.key(Key::Tab);
    h.type_digits("5");
    // The shared corner moved with the selection, the far end stayed.
    let (s, e) = ends(&h, lines[1]);
    assert!(
        near(s, v(20.0, 5.0)) && near(e, v(20.0, 20.0)),
        "{s:?} {e:?}"
    );
    h.key(Key::Enter);
    let (s, e) = ends(&h, lines[1]);
    assert!(near(s, v(20.0, 5.0)) && near(e, v(20.0, 20.0)));
}

#[test]
fn commands_run_during_the_move_see_the_sketch_without_the_preview() {
    let (mut h, l) = opened(MoveMode::Translate);
    let depth = h.undo_depth();
    h.move_to(v(-40.0, -40.0));
    h.type_digits("25");
    assert!(near(ends(&h, l).0, v(25.0, 30.0)));
    // A command that changes nothing: the preview steps aside, then comes
    // back.
    let info = h.app.run("sketch.info", json!({})).unwrap();
    let first = info["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == json!(l.0))
        .unwrap()
        .clone();
    assert_eq!(first["from"], json!([0.0, 30.0]), "{first}");
    h.frame(vec![]);
    assert!(near(ends(&h, l).0, v(25.0, 30.0)), "the preview is back");
    assert_eq!(h.undo_depth(), depth + 1);
    // Undo undoes the last real step (the line); the move starts over and
    // the redo stack stays.
    h.app.run("document.undo", json!({})).unwrap();
    h.frame(vec![]);
    assert_eq!(h.undo_depth(), depth - 1);
    assert!(h.app.session.document.can_redo());
    assert_eq!(dialog(&h).delta, v(0.0, 0.0));
    assert!(dialog(&h).preview_depth.is_none());
    h.app.run("document.redo", json!({})).unwrap();
    h.frame(vec![]);
    assert!(near(ends(&h, l).0, v(0.0, 30.0)));
}

#[test]
fn start_move_after_places_new_geometry_and_cancel_takes_it_back() {
    let mut h = Harness::new();
    let depth = h.undo_depth();
    let l = line(&mut h, (0.0, 30.0), (0.0, 50.0));
    h.app.sketch.modify.opts.copy = true;
    modify::start_move_after(&mut h.app, &[l], Some(v(0.0, 30.0)), depth);
    h.frame(vec![]);
    assert!(
        !h.app.sketch.modify.opts.copy,
        "the new geometry itself moves"
    );
    let d = dialog(&h);
    assert_eq!(d.pivot, Some(v(0.0, 30.0)));
    assert!(d.pivot_set);
    assert_eq!(h.selected(), vec![l]);
    h.move_to(v(-40.0, -40.0));
    h.type_digits("10");
    assert!(near(ends(&h, l).0, v(10.0, 30.0)));
    // Cancel takes the new geometry back with the preview.
    h.key(Key::Escape);
    assert_eq!(h.undo_depth(), depth);
    assert!(h.no_user_entities());
    // OK makes the geometry and its placement one undo step.
    let l = line(&mut h, (0.0, 30.0), (0.0, 50.0));
    modify::start_move_after(&mut h.app, &[l], None, depth);
    h.frame(vec![]);
    assert!(near(dialog(&h).pivot.unwrap(), v(0.0, 40.0)));
    h.move_to(v(-40.0, -40.0));
    h.type_digits("10");
    h.key(Key::Enter);
    assert!(near(ends(&h, l).0, v(10.0, 30.0)));
    assert_eq!(h.undo_depth(), depth + 1);
    h.app.run("document.undo", json!({})).unwrap();
    h.frame(vec![]);
    assert!(h.no_user_entities());
    // start_move_with leaves the history alone.
    let l = line(&mut h, (0.0, 30.0), (0.0, 50.0));
    modify::start_move_with(&mut h.app, &[l], None);
    h.frame(vec![]);
    assert!(dialog(&h).undo_base.is_none() && !dialog(&h).pivot_set);
    h.key(Key::Escape);
    assert_eq!(h.lines().len(), 1);
}

/// Random use of the dialog and the manipulator: drags of every part and of
/// the geometry, clicks, typing, Tab, the Move Types, Create Copy, Set
/// Pivot, commands from outside, OK and Esc. The preview is always exactly
/// one undo snapshot, Esc always gives the sketch back as it was, OK adds
/// at most one undo step, and the sketch keeps solving. `STRESS_SEEDS=n`
/// runs more sequences.
#[test]
fn random_use_of_move_copy_keeps_the_history_straight() {
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
        fn unit(&mut self) -> f32 {
            (self.next() >> 40) as f32 / (1u64 << 24) as f32
        }
    }
    let seeds: u64 = std::env::var("STRESS_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(2);
    // How often the interesting things happened, over all the sequences.
    let (mut previewed, mut applied, mut cancelled) = (0, 0, 0);
    for seed in 0..seeds {
        let mut rng = Rng(0x2545_F491_4F6C_DD1D ^ seed.wrapping_mul(0x9E37_79B9));
        let mut h = Harness::new();
        h.app.sketch.options.snap_to_grid = seed % 2 == 0;
        h.app
            .run(
                "sketch.rectangle",
                json!({"corner1": [-40.0, -20.0], "corner2": [0.0, 10.0]}),
            )
            .unwrap();
        line(&mut h, (0.0, 10.0), (30.0, 40.0));
        h.app
            .run(
                "sketch.circle",
                json!({"center": [40.0, -30.0], "radius": 8.0}),
            )
            .unwrap();
        let ids: Vec<u32> = h.sk().curves().take(4).map(|e| e.0).collect();
        h.app.run("select.set", json!({"entities": ids})).unwrap();
        h.key(Key::M);
        // The sketch as it was when the dialog opened, and the depth.
        let mut start = (h.undo_depth(), h.sk().clone());
        for step in 0..80 {
            let what = format!("seed {seed} step {step}");
            let action = rng.below(14);
            let open = h.app.sketch.tool == SketchTool::Move;
            let o = h
                .app
                .sketch
                .modify
                .mover
                .as_ref()
                .and_then(|d| d.origin(mode(&h)))
                .map(|p| h.pos(p));
            let anywhere = h.pos(v(-80.0, -60.0)) + vec2(rng.unit() * 600.0, -rng.unit() * 450.0);
            match action {
                // Drags of the parts of the manipulator.
                0..=3 => {
                    if let Some(o) = o {
                        let grab = match action {
                            0 => o + vec2(40.0 + rng.unit() * 40.0, 0.0),
                            1 => o + vec2(0.0, -40.0 - rng.unit() * 40.0),
                            2 => {
                                let a = rng.unit() * std::f32::consts::TAU;
                                o + vec2(a.cos(), -a.sin()) * gizmo::RING
                            }
                            _ => o,
                        };
                        let to = grab + vec2(rng.unit() * 160.0 - 80.0, rng.unit() * 160.0 - 80.0);
                        if rng.below(3) == 0 {
                            h.modifiers = Modifiers::SHIFT;
                        }
                        h.drag_px(grab, to);
                        h.modifiers = Modifiers::NONE;
                        h.frame(vec![]);
                    }
                }
                4 => h.drag_px(anywhere, anywhere + vec2(50.0, -30.0)),
                5 => h.click_px(anywhere),
                6 => {
                    h.frame(vec![Event::PointerMoved(anywhere)]);
                    h.type_digits(["5", "-12.5", "90", "0", "33"][rng.below(5)]);
                }
                7 => h.key(Key::Tab),
                8 => {
                    if open {
                        h.app.sketch.modify.opts.move_mode = MoveMode::ALL[rng.below(4)];
                        h.frame(vec![]);
                    }
                }
                9 => {
                    if open {
                        press(&mut h, "Create Copy");
                    }
                }
                10 => {
                    if open && mode(&h) != MoveMode::PointToPoint && !dialog(&h).entities.is_empty()
                    {
                        press(&mut h, "Set Pivot");
                        h.click_px(anywhere);
                        let done = if rng.below(2) == 0 {
                            "Done"
                        } else {
                            "Pivot Cancel"
                        };
                        press(&mut h, done);
                    }
                }
                11 => {
                    // Commands from outside: one that changes nothing, one
                    // that changes the selection.
                    let _ = h.app.run("sketch.info", json!({}));
                    let n = 1 + rng.below(4);
                    let ids: Vec<u32> = h.sk().curves().take(n).map(|e| e.0).collect();
                    let _ = h.app.run("select.set", json!({"entities": ids}));
                    h.frame(vec![]);
                }
                12 => {
                    // Esc gives the sketch back as it was (or ends Set Pivot
                    // or a window first).
                    let before = h.app.sketch.modify.mover.as_ref().map(|d| d.arm);
                    let busy = h.app.sketch.modify.mover.as_ref().is_some_and(|d| d.busy());
                    h.key(Key::Escape);
                    if open
                        && before == Some(MoveArm::Selection)
                        && h.app.sketch.tool != SketchTool::Move
                    {
                        assert_eq!(h.undo_depth(), start.0, "{what}: Esc");
                        assert!(h.sk() == &start.1, "{what}: Esc keeps the sketch");
                        cancelled += usize::from(busy);
                    }
                }
                _ => {
                    // OK: one undo step at most.
                    h.key(Key::Enter);
                    if open && h.app.sketch.tool != SketchTool::Move {
                        assert!(h.undo_depth() <= start.0 + 1, "{what}: OK");
                        applied += usize::from(h.undo_depth() == start.0 + 1);
                    }
                }
            }
            // Open it again when it closed.
            if h.app.sketch.tool != SketchTool::Move {
                assert!(h.app.sketch.modify.mover.is_none(), "{what}");
                h.frame(vec![]);
                assert!(
                    h.app.sketch.modify.rollback.is_none(),
                    "{what}: no stale preview"
                );
                if h.app.session.selection.sketch_entities.is_empty() {
                    let ids: Vec<u32> = h.sk().curves().take(2).map(|e| e.0).collect();
                    let _ = h.app.run("select.set", json!({"entities": ids}));
                }
                h.key(Key::M);
                start = (h.undo_depth(), h.sk().clone());
            }
            // The preview is one snapshot on top of the sketch as it was.
            if let Some(p) = dialog(&h).preview_depth {
                assert_eq!(h.undo_depth(), p + 1, "{what}: preview depth");
                previewed += 1;
            }
            let s = h.app.session.document.solved_sketch(h.sketch).unwrap();
            assert_ne!(
                s.solve.status,
                cad_sketch::SolveStatus::NotConverged,
                "{what}"
            );
        }
    }
    assert!(
        previewed > 0 && applied > 0 && cancelled > 0,
        "previewed {previewed}, applied {applied}, cancelled {cancelled}"
    );
}

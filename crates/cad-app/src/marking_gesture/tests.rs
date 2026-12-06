//! The gestures through the real application, headless: synthetic pointer
//! events, one frame is 1/60 s.

use super::*;
use crate::dialogs::{Dialog, PrefsPage};
use crate::headless::{self, Headless, new_app};
use egui::{PointerButton, vec2};
use serde_json::json;

fn secondary(p: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: p,
        button: PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// A model with a box (one undo step), the pointer at rest over the middle of
/// the viewport.
fn box_app(gestures: bool) -> (Headless, CadApp, Pos2) {
    let (mut h, mut app) = new_app(1.0);
    app.run(
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": ["20", "20", "20"]}),
    )
    .unwrap();
    app.run("preferences.set", json!({"marking_gestures": gestures}))
        .unwrap();
    h.settle(&mut app, 3);
    let at = app.viewport_rect.center();
    for _ in 0..10 {
        h.app_frame_with(&mut app, vec![headless::pointer_move(at.x, at.y)]);
    }
    (h, app, at)
}

/// Presses the right button at `at`, idles `wait` frames, then moves along
/// `dir` in `steps` frames of `step` points each and releases.
fn drag(
    h: &mut Headless,
    app: &mut CadApp,
    at: Pos2,
    wait: usize,
    dir: Vec2,
    steps: usize,
    step: f32,
) {
    h.app_frame_with(app, vec![secondary(at, true)]);
    for _ in 0..wait {
        h.app_frame_with(app, vec![]);
    }
    let mut p = at;
    for _ in 0..steps {
        p += dir * step;
        h.app_frame_with(app, vec![headless::pointer_move(p.x, p.y)]);
    }
    h.app_frame_with(app, vec![secondary(p, false)]);
    h.settle(app, 2);
}

#[test]
fn a_quick_flick_runs_the_wedge_it_points_to_and_does_not_orbit() {
    let (mut h, mut app, at) = box_app(true);
    let (depth, rotation) = (app.session.document.undo_depth(), app.camera.rotation);
    // Left is Undo; 4 frames (0.07 s) of 10 points.
    drag(&mut h, &mut app, at, 0, vec2(-1.0, 0.0), 4, 10.0);
    assert_eq!(app.session.document.undo_depth(), depth - 1, "Undo ran");
    assert_eq!(app.camera.rotation, rotation, "no orbit");
    assert!(app.marking.is_none(), "no ring was drawn");
    assert!(app.gesture.is_none());
}

#[test]
fn flicks_work_in_sketch_mode_too() {
    let (mut h, mut app) = new_app(1.0);
    app.run("preferences.set", json!({"marking_gestures": true}))
        .unwrap();
    headless::enter_sketch(&mut h, &mut app);
    let at = app.viewport_rect.center();
    for _ in 0..10 {
        h.app_frame_with(&mut app, vec![headless::pointer_move(at.x, at.y)]);
    }
    let depth = app.session.document.undo_depth();
    assert!(depth > 0);
    drag(&mut h, &mut app, at, 0, vec2(-1.0, 0.0), 4, 10.0);
    assert_eq!(app.session.document.undo_depth(), depth - 1, "Undo ran");
    assert!(app.marking.is_none());
}

#[test]
fn a_flick_to_the_sketch_wedge_opens_the_sketch_ring_there() {
    let (mut h, mut app, at) = box_app(true);
    drag(&mut h, &mut app, at, 0, vec2(0.0, 1.0), 3, 12.0);
    let m = app.marking.expect("the ring");
    assert_eq!(m.ring, crate::marking_menu::Ring::Sketch);
    assert_eq!(m.at, at);
}

#[test]
fn a_slow_drag_orbits_and_runs_nothing() {
    let (mut h, mut app, at) = box_app(true);
    let (depth, rotation) = (app.session.document.undo_depth(), app.camera.rotation);
    // 0.5 s of holding, then the same motion as the flick.
    drag(&mut h, &mut app, at, 30, vec2(-1.0, 0.0), 4, 10.0);
    assert_eq!(app.session.document.undo_depth(), depth, "nothing ran");
    assert_ne!(app.camera.rotation, rotation, "the view orbited");
    assert!(app.marking.is_none());
    // Starting slowly: 3 points a frame needs 8 frames (0.13 s) for 24
    // points, which is quick, so a slower 1 point a frame (24 frames,
    // 0.4 s) is the orbit.
    let rotation = app.camera.rotation;
    drag(&mut h, &mut app, at, 0, vec2(-1.0, 0.0), 60, 1.0);
    assert_eq!(app.session.document.undo_depth(), depth, "nothing ran");
    assert_ne!(app.camera.rotation, rotation);
}

#[test]
fn the_orbit_of_a_slow_drag_has_not_lagged_behind_the_pointer() {
    // The motion held back while the press was undecided is applied when it
    // is decided: the same drag orbits as far as without gestures.
    let (mut h, mut app, at) = box_app(false);
    let start = app.camera.rotation;
    drag(&mut h, &mut app, at, 0, vec2(-1.0, 0.0), 60, 1.0);
    let plain = app.camera.rotation;
    assert_ne!(plain, start);
    let (mut h2, mut app2, at2) = box_app(true);
    drag(&mut h2, &mut app2, at2, 0, vec2(-1.0, 0.0), 60, 1.0);
    let (on, off) = (
        app2.camera.rotation.angle_between(start),
        plain.angle_between(start),
    );
    assert!(on > 0.95 * off, "gestures on: {on}, off: {off}");
}

#[test]
fn with_the_preference_off_a_right_drag_always_orbits() {
    let (mut h, mut app, at) = box_app(false);
    let (depth, rotation) = (app.session.document.undo_depth(), app.camera.rotation);
    drag(&mut h, &mut app, at, 0, vec2(-1.0, 0.0), 4, 10.0);
    assert_eq!(app.session.document.undo_depth(), depth, "no gesture");
    assert_ne!(app.camera.rotation, rotation, "a flick orbits");
    assert!(app.marking.is_none());
}

#[test]
fn a_right_click_still_opens_the_ring_with_gestures_on() {
    let (mut h, mut app, at) = box_app(true);
    h.app_frame_with(&mut app, vec![secondary(at, true)]);
    h.app_frame_with(&mut app, vec![secondary(at, false)]);
    h.settle(&mut app, 2);
    assert!(app.marking.is_some());
    // Held for a while first: still a click.
    app.marking = None;
    h.settle(&mut app, 3);
    h.app_frame_with(&mut app, vec![secondary(at, true)]);
    h.settle(&mut app, 30);
    h.app_frame_with(&mut app, vec![secondary(at, false)]);
    h.settle(&mut app, 2);
    assert!(app.marking.is_some());
}

#[test]
fn a_flick_that_returns_to_the_press_runs_nothing() {
    let (mut h, mut app, at) = box_app(true);
    let depth = app.session.document.undo_depth();
    h.app_frame_with(&mut app, vec![secondary(at, true)]);
    for x in [-15.0, -30.0, -15.0, -5.0] {
        h.app_frame_with(&mut app, vec![headless::pointer_move(at.x + x, at.y)]);
    }
    h.app_frame_with(&mut app, vec![secondary(at + vec2(-5.0, 0.0), false)]);
    h.settle(&mut app, 2);
    assert_eq!(app.session.document.undo_depth(), depth);
}

#[test]
fn a_flick_to_an_unavailable_wedge_says_so() {
    let (mut h, mut app, at) = box_app(true);
    // Hole (wedge 3, towards the lower right) has no feature yet.
    let dir = vec2(1.0, 1.0).normalized();
    drag(&mut h, &mut app, at, 0, dir, 3, 12.0);
    assert!(app.status.contains("Hole"), "{}", app.status);
}

#[test]
fn a_wedge_can_run_any_command() {
    let (mut h, mut app, at) = box_app(true);
    let depth = app.session.document.undo_depth();
    app.run(
        "preferences.set",
        json!({"marking_slots": ["repeat", "press_pull", "document.undo", "hole",
                                 "sketch", "move", "model.revolve", "delete"]}),
    )
    .unwrap();
    let ids = crate::marking_menu::slot_ids(&app);
    assert_eq!(ids[2], "document.undo");
    // Right is now the command Undo.
    drag(&mut h, &mut app, at, 0, vec2(1.0, 0.0), 4, 10.0);
    assert_eq!(app.session.document.undo_depth(), depth - 1);
    // The ring shows the commands' titles in the wedges.
    app.marking = None;
    h.app_frame_with(&mut app, vec![secondary(at, true)]);
    h.app_frame_with(&mut app, vec![secondary(at, false)]);
    h.settle(&mut app, 2);
    let undo = cad_api::find_command("document.undo").unwrap().title;
    let revolve = cad_api::find_command("model.revolve").unwrap().title;
    assert!(crate::ui::marked(&h.ctx, ("marking", undo.to_string())).is_some());
    assert!(crate::ui::marked(&h.ctx, ("marking", revolve.to_string())).is_some());
}

fn click(h: &mut Headless, app: &mut CadApp, p: Pos2) {
    for _ in 0..3 {
        h.app_frame_with(app, vec![headless::pointer_move(p.x, p.y)]);
    }
    h.app_frame_with(app, vec![headless::pointer_button(p.x, p.y, true)]);
    h.app_frame_with(app, vec![headless::pointer_button(p.x, p.y, false)]);
    h.settle(app, 6);
}

fn click_mark(h: &mut Headless, app: &mut CadApp, key: impl std::hash::Hash + std::fmt::Debug) {
    let r = crate::ui::marked(&h.ctx, key).expect("on screen");
    click(h, app, r.center());
}

#[test]
fn the_preferences_assign_and_reset_the_wedges() {
    let (mut h, mut app) = new_app(1.0);
    app.dialog = Some(Dialog::preferences(PrefsPage::General));
    h.settle(&mut app, 3);
    assert!(!app.session.prefs.marking_gestures);
    click_mark(&mut h, &mut app, ("preferences", "gestures"));
    assert!(app.session.prefs.marking_gestures, "the switch");
    // Assign the Top wedge to a command found by search.
    click_mark(&mut h, &mut app, ("preferences_slot", "Top"));
    click_mark(&mut h, &mut app, ("preferences", "slot_filter"));
    h.app_frame_with(&mut app, vec![egui::Event::Text("sketch.finish".into())]);
    h.settle(&mut app, 2);
    let name = "sketch.finish";
    click_mark(&mut h, &mut app, ("preferences_slot_pick", name));
    assert_eq!(app.session.prefs.marking_slots[0], name);
    assert_eq!(app.session.prefs.marking_slots[1], "press_pull");
    // A built-in goes back into another wedge.
    click_mark(&mut h, &mut app, ("preferences_slot", "Left"));
    click_mark(&mut h, &mut app, ("preferences_slot_pick", "repeat"));
    assert_eq!(app.session.prefs.marking_slots[6], "repeat");
    // Reset.
    click_mark(&mut h, &mut app, ("preferences", "slots_reset"));
    assert_eq!(
        app.session.prefs.marking_slots,
        cad_api::Preferences::default().marking_slots
    );
    assert!(app.session.prefs.marking_gestures, "gestures stay on");
}

#[test]
fn a_slot_that_names_a_command_that_is_gone_shows_the_default_item() {
    let (_, mut app) = new_app(1.0);
    app.session.prefs.marking_slots = vec!["no.such".into(), "undo".into()];
    let ids = crate::marking_menu::slot_ids(&app);
    assert_eq!(ids[0], "repeat");
    assert_eq!(ids[1], "undo");
    assert_eq!(ids[7], "delete");
}

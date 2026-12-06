//! Cut, copy and paste in the application: the keys (as chords and as the
//! events the platform sends), the right-click menu, the Edit menu, the
//! notices, the system clipboard and the Move/Copy that follows a paste.

use super::harness::*;
use crate::sketch_mode::SketchTool;
use crate::sketch_mode::clipboard::{ClipKey, keys};
use crate::sketch_mode::menu::{MenuAction, MenuEntry, apply, entries};
use crate::sketch_mode::modify::MoveMode;
use cad_api::Clip;
use cad_math::Vec2;
use cad_sketch::{ConstraintKind, EntityId};
use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, vec2};
use serde_json::json;

/// A 40 x 30 rectangle at (20, 20) with its size dimensioned; returns the
/// lines.
fn rectangle(h: &mut Harness) -> Vec<EntityId> {
    let r = h
        .app
        .run(
            "sketch.rectangle",
            json!({"corner1": [20.0, 20.0], "corner2": [60.0, 50.0]}),
        )
        .unwrap();
    let lines: Vec<EntityId> = r["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| EntityId(e.as_u64().unwrap() as u32))
        .collect();
    for line in &lines[..2] {
        h.app
            .run(
                "sketch.constrain",
                json!({"kind": "length", "entities": [line.0]}),
            )
            .unwrap();
    }
    lines
}

fn select(h: &mut Harness, ids: &[EntityId]) {
    let ids: Vec<u32> = ids.iter().map(|e| e.0).collect();
    h.app.run("select.set", json!({"entities": ids})).unwrap();
    h.frame(vec![]);
}

fn selected(h: &Harness) -> Vec<EntityId> {
    h.app.session.selection.sketch_entities.clone()
}

/// The bounding box of some lines.
fn bounds(h: &Harness, only: &[EntityId]) -> (Vec2, Vec2) {
    let mut lo = Vec2::splat(f64::INFINITY);
    let mut hi = Vec2::splat(f64::NEG_INFINITY);
    for (id, a, b) in h.lines() {
        if only.contains(&id) {
            lo = lo.min(a).min(b);
            hi = hi.max(a).max(b);
        }
    }
    (lo, hi)
}

fn notice(h: &Harness) -> String {
    h.app
        .sketch
        .notice
        .as_ref()
        .map(|n| n.0.clone())
        .unwrap_or_default()
}

fn chord(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// A frame that runs the shortcuts only and returns what egui was asked to
/// do at the end of it (the system clipboard text among it).
fn shortcut_frame(h: &mut Harness, events: Vec<Event>) -> Vec<egui::OutputCommand> {
    shortcut_frame_in(h, events, false)
}

/// [`shortcut_frame`], optionally with a text box that has the keyboard.
fn shortcut_frame_in(
    h: &mut Harness,
    events: Vec<Event>,
    text_box: bool,
) -> Vec<egui::OutputCommand> {
    h.time += 0.03;
    let mut raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(W / h.ppp, H / h.ppp))),
        time: Some(h.time),
        events,
        ..Default::default()
    };
    let mut info = egui::ViewportInfo::default();
    info.native_pixels_per_point = Some(h.ppp);
    raw.viewports.insert(egui::ViewportId::ROOT, info);
    let ctx = h.ctx.clone();
    let app = &mut h.app;
    let out = h.ctx.run_ui(raw, |ui| {
        if text_box {
            let mut text = String::new();
            let edit = egui::TextEdit::singleline(&mut text)
                .id(egui::Id::new("a text box"))
                .show(ui);
            edit.response.request_focus();
        }
        app.handle_shortcuts(&ctx)
    });
    let commands = out.platform_output.commands.clone();
    out.drop_without_applying_deltas();
    commands
}

fn copied_text(commands: &[egui::OutputCommand]) -> Option<String> {
    commands.iter().find_map(|c| match c {
        egui::OutputCommand::CopyText(t) => Some(t.clone()),
        _ => None,
    })
}

fn entry(h: &Harness, label: &str) -> MenuEntry {
    entries(&h.app)
        .iter()
        .flat_map(|e| e.flatten())
        .find(|e| e.label == label)
        .unwrap_or_else(|| panic!("no {label:?} in the menu"))
        .clone()
}

// ---------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------

#[test]
fn ctrl_c_and_ctrl_v_copy_and_paste_beside_the_source_and_start_move_copy() {
    let mut h = Harness::new();
    let rect = rectangle(&mut h);
    select(&mut h, &rect);
    let constraints = h.kinds().len();
    assert_eq!(h.app.grid_step(), 10.0);

    h.ctrl(Key::C);
    let clip = h.app.session.clipboard.as_ref().expect("a clip");
    assert_eq!(clip.counts().lines, 4);
    assert_eq!(notice(&h), "Copied 4 entities");
    assert_eq!(h.lines().len(), 4, "a copy changes nothing");
    assert_eq!(selected(&h), rect, "and keeps the selection");

    // Paste: one undo step, the copies are the selection, a grid step down
    // and to the right of the source because the source is still there.
    let depth = h.undo_depth();
    h.ctrl(Key::V);
    assert_eq!(h.undo_depth(), depth + 1, "a paste is one undo step");
    assert_eq!(h.lines().len(), 8);
    let pasted = selected(&h);
    assert_eq!(pasted.len(), 4);
    assert!(pasted.iter().all(|p| !rect.contains(p)));
    let (lo, hi) = bounds(&h, &pasted);
    assert!(
        close(lo, v(30.0, 10.0)) && close(hi, v(70.0, 40.0)),
        "{lo:?} {hi:?}"
    );
    let (lo, hi) = bounds(&h, &rect);
    assert!(
        close(lo, v(20.0, 20.0)) && close(hi, v(60.0, 50.0)),
        "the source stays"
    );
    assert_eq!(h.kinds().len(), 2 * constraints, "{:?}", h.kinds());
    assert!(
        notice(&h).starts_with("Pasted 4 entities"),
        "{}",
        notice(&h)
    );
    // Move/Copy starts on the pasted geometry.
    assert_eq!(h.app.sketch.tool, SketchTool::Move);
    assert!(!h.app.sketch.modify.opts.copy);

    // Another paste does not land on the first one.
    h.ctrl(Key::V);
    let second = selected(&h);
    let (lo, hi) = bounds(&h, &second);
    assert!(
        close(lo, v(40.0, 0.0)) && close(hi, v(80.0, 30.0)),
        "{lo:?} {hi:?}"
    );
    assert_eq!(h.lines().len(), 12);

    // Undo takes the pastes back one at a time.
    h.ctrl(Key::Z);
    assert_eq!(h.lines().len(), 8);
    h.ctrl(Key::Z);
    assert_eq!(h.lines().len(), 4);
    assert!(
        h.app.session.clipboard.is_some(),
        "the clipboard is not undone"
    );
    // The slots the undone pastes held are free again: the next paste goes
    // to the first one, as the first paste did.
    h.ctrl(Key::V);
    let (lo, hi) = bounds(&h, &selected(&h));
    assert!(
        close(lo, v(30.0, 10.0)) && close(hi, v(70.0, 40.0)),
        "{lo:?} {hi:?}"
    );
}

#[test]
fn the_events_the_platform_sends_work_like_the_chords() {
    let mut h = Harness::new();
    let rect = rectangle(&mut h);
    select(&mut h, &rect);
    // winit never reports Ctrl+C/X/V as key presses: it sends these events,
    // and Paste only while the system clipboard holds text.
    h.frame(vec![Event::Copy]);
    assert!(h.app.session.clipboard.is_some());
    assert_eq!(notice(&h), "Copied 4 entities");
    h.frame(vec![Event::Paste("some text from another program".into())]);
    assert_eq!(
        h.lines().len(),
        8,
        "the text is not ours: the clipboard of the session pastes"
    );
    assert_eq!(h.app.sketch.tool, SketchTool::Move);
    // Cut takes the (pasted) selection away.
    let before = h.lines().len();
    h.frame(vec![Event::Cut]);
    assert_eq!(h.lines().len(), before - 4);
    assert_eq!(notice(&h), "Cut 4 entities");
    assert!(selected(&h).is_empty());
    // Pasting it back lands where it was cut: nothing is left there.
    h.frame(vec![Event::Paste(String::new())]);
    assert_eq!(h.lines().len(), before);
    let pasted = selected(&h);
    let (lo, hi) = bounds(&h, &pasted);
    assert!(
        close(lo, v(30.0, 10.0)) && close(hi, v(70.0, 40.0)),
        "{lo:?} {hi:?}"
    );
}

/// The clipboard keys egui reports in each of some frames, with a context of
/// its own (so no key is held down from an earlier test).
fn keys_in(frames: Vec<Vec<Event>>) -> Vec<Vec<ClipKey>> {
    let ctx = egui::Context::default();
    frames
        .into_iter()
        .map(|events| {
            let mut found = Vec::new();
            let raw = RawInput {
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(raw, |_| found = ctx.input(keys));
            out.drop_without_applying_deltas();
            found
        })
        .collect()
}

fn keys_of(events: Vec<Event>) -> Vec<ClipKey> {
    keys_in(vec![events]).remove(0)
}

#[test]
fn only_the_command_chords_are_clipboard_keys() {
    let cmd = Modifiers::COMMAND;
    assert_eq!(keys_of(vec![chord(Key::C, cmd)]), vec![ClipKey::Copy]);
    assert_eq!(keys_of(vec![chord(Key::X, cmd)]), vec![ClipKey::Cut]);
    assert_eq!(
        keys_of(vec![chord(Key::V, cmd)]),
        vec![ClipKey::Paste(String::new())]
    );
    // The bare letters are tool keys, and shift or alt change the chord.
    for e in [
        chord(Key::C, Modifiers::NONE),
        chord(Key::C, Modifiers::COMMAND | Modifiers::SHIFT),
        chord(Key::V, Modifiers::COMMAND | Modifiers::ALT),
        chord(Key::A, cmd),
    ] {
        assert!(keys_of(vec![e]).is_empty());
    }
    // A held chord acts once: egui marks the repeats of a key that is down.
    let held = keys_in(vec![
        vec![chord(Key::V, cmd)],
        vec![chord(Key::V, cmd)],
        vec![chord(Key::V, cmd)],
    ]);
    assert_eq!(held[0], vec![ClipKey::Paste(String::new())]);
    assert!(held[1].is_empty() && held[2].is_empty(), "{held:?}");
    // The platform's own events, and at most one request of each kind.
    assert_eq!(
        keys_of(vec![
            Event::Copy,
            chord(Key::C, cmd),
            Event::Cut,
            Event::Paste("a".into()),
            Event::Paste("b".into()),
        ]),
        vec![ClipKey::Copy, ClipKey::Cut, ClipKey::Paste("a".into())]
    );
}

#[test]
fn the_tool_keys_still_work_next_to_the_clipboard_keys() {
    let mut h = Harness::new();
    h.key(Key::C);
    assert!(
        matches!(h.app.sketch.tool, SketchTool::Circle(_)),
        "C is the circle tool"
    );
    h.key(Key::L);
    assert!(matches!(h.app.sketch.tool, SketchTool::Line(_)));
    // Ctrl+C is not the circle tool.
    h.ctrl(Key::C);
    assert!(matches!(h.app.sketch.tool, SketchTool::Line(_)));
}

#[test]
fn a_copy_also_goes_to_the_system_clipboard_as_json_and_a_paste_reads_it_back() {
    let mut h = Harness::new();
    let rect = rectangle(&mut h);
    select(&mut h, &rect);
    let commands = shortcut_frame(&mut h, vec![Event::Copy]);
    let text = copied_text(&commands).expect("the clip is offered to the system clipboard");
    let clip = h.app.session.clipboard.clone().unwrap();
    assert_eq!(Clip::from_json(&text).unwrap(), clip);
    // Nothing is offered when nothing was copied.
    let commands = shortcut_frame(&mut h, vec![]);
    assert!(copied_text(&commands).is_none());
    // A cut is offered too.
    let commands = shortcut_frame(&mut h, vec![Event::Cut]);
    assert!(copied_text(&commands).is_some());
    assert_eq!(h.lines().len(), 0);

    // Another instance: its clip arrives as text and is pasted into this
    // session, which never copied it.
    let mut other = Harness::new();
    let rect = rectangle(&mut other);
    select(&mut other, &rect);
    let text = copied_text(&shortcut_frame(&mut other, vec![Event::Copy])).unwrap();
    let mut h = Harness::new();
    assert!(h.app.session.clipboard.is_none());
    h.frame(vec![Event::Paste(text)]);
    assert_eq!(h.lines().len(), 4, "pasted from the text");
    let clip = h.app.session.clipboard.as_ref().unwrap();
    assert_eq!(clip.source_sketch(), None, "it came from somewhere else");
    let (lo, hi) = bounds(&h, &selected(&h));
    assert!(
        close(lo, v(20.0, 20.0)) && close(hi, v(60.0, 50.0)),
        "in place: {lo:?} {hi:?}"
    );
    // Text that is nearly a clip is only text.
    let before = h.lines().len();
    h.frame(vec![Event::Paste(
        "{\"format\": \"deuteriumcad.sketch-clip\"}".into(),
    )]);
    assert_eq!(
        h.lines().len(),
        before + 4,
        "the clipboard of the session pastes again"
    );
}

#[test]
fn a_text_box_keeps_the_clipboard_keys() {
    let mut h = Harness::new();
    let rect = rectangle(&mut h);
    select(&mut h, &rect);
    // A box with the keyboard focus owns Ctrl+C, Ctrl+X and Ctrl+V.
    for events in [
        vec![Event::Copy],
        vec![Event::Paste("x".into())],
        vec![Event::Cut],
        vec![chord(Key::C, Modifiers::COMMAND)],
    ] {
        let commands = shortcut_frame_in(&mut h, events, true);
        assert!(copied_text(&commands).is_none());
    }
    assert!(h.app.session.clipboard.is_none());
    assert_eq!(h.lines().len(), 4);
    assert_eq!(selected(&h), rect);
    // Without the focus they work again.
    h.ctx
        .memory_mut(|m| m.surrender_focus(egui::Id::new("a text box")));
    h.frame(vec![]);
    assert!(h.focused().is_none());
    h.frame(vec![Event::Copy]);
    assert!(h.app.session.clipboard.is_some());
}

#[test]
fn a_cut_is_one_undo_step_and_a_paste_puts_it_back_in_place() {
    let mut h = Harness::new();
    let rect = rectangle(&mut h);
    select(&mut h, &rect);
    let depth = h.undo_depth();
    h.ctrl(Key::X);
    assert_eq!(h.undo_depth(), depth + 1);
    assert!(h.lines().is_empty());
    assert_eq!(h.kinds().len(), 0, "the constraints went with the lines");
    assert_eq!(notice(&h), "Cut 4 entities");
    // One undo brings it all back.
    h.ctrl(Key::Z);
    assert_eq!(h.lines().len(), 4);
    assert_eq!(h.kinds().len(), 6);
    // Cut again and paste: where it was.
    select(&mut h, &rect);
    h.ctrl(Key::X);
    h.ctrl(Key::V);
    let (lo, hi) = bounds(&h, &selected(&h));
    assert!(close(lo, v(20.0, 20.0)) && close(hi, v(60.0, 50.0)));
    assert_eq!(h.app.sketch.tool, SketchTool::Move);
}

#[test]
fn the_notices_say_what_is_missing() {
    let mut h = Harness::new();
    h.ctrl(Key::C);
    assert_eq!(notice(&h), "Select sketch geometry to copy first");
    h.ctrl(Key::X);
    assert_eq!(notice(&h), "Select sketch geometry to cut first");
    h.ctrl(Key::V);
    assert_eq!(
        notice(&h),
        "Nothing to paste: copy or cut sketch geometry first"
    );
    assert_eq!(
        h.app.sketch.tool,
        SketchTool::Select,
        "no Move/Copy for a paste that failed"
    );
    // Only the origin point selected: nothing that can be copied.
    h.app
        .run(
            "select.set",
            json!({"entities": [cad_sketch::Sketch::ORIGIN.0]}),
        )
        .unwrap();
    assert!(!h.app.can_copy());
    h.ctrl(Key::C);
    assert!(notice(&h).contains("origin"), "{}", notice(&h));
    // Leaving the sketch: pasting needs one, and bodies cannot be copied.
    let rect = rectangle(&mut h);
    select(&mut h, &rect);
    h.ctrl(Key::C);
    h.app.run("sketch.finish", json!({})).unwrap();
    h.app
        .run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": ["10", "10", "10"]}),
        )
        .unwrap();
    let body = *h.app.session.document.bodies().keys().next().unwrap();
    h.app.session.selection.bodies = vec![body];
    h.frame(vec![Event::Copy]);
    assert!(
        h.app
            .status
            .contains("only sketch geometry can be copied yet"),
        "{}",
        h.app.status
    );
    h.frame(vec![Event::Paste(String::new())]);
    assert!(
        h.app.status.contains("needs an active sketch"),
        "{}",
        h.app.status
    );
    assert!(!h.app.can_paste() && !h.app.can_copy());
}

// ---------------------------------------------------------------------
// Pasting into another sketch and the Move/Copy that follows
// ---------------------------------------------------------------------

#[test]
fn pasting_into_another_sketch_lands_in_place_and_the_next_one_beside_it() {
    let mut h = Harness::new();
    let first = h.sketch;
    let rect = rectangle(&mut h);
    select(&mut h, &rect);
    h.ctrl(Key::C);
    // A second sketch on the same plane.
    h.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    h.app.enter_sketch_view();
    h.app.camera.viewport = cad_math::DVec2::new(W as f64, H as f64);
    h.app.camera.distance = 330.0;
    h.app.look_at_sketch();
    h.sketch = h.app.session.active_sketch.unwrap();
    assert_ne!(h.sketch, first);
    h.frame(vec![]);
    assert!(h.lines().is_empty());
    h.ctrl(Key::V);
    assert_eq!(h.lines().len(), 4);
    let pasted = selected(&h);
    let (lo, hi) = bounds(&h, &pasted);
    assert!(
        close(lo, v(20.0, 20.0)) && close(hi, v(60.0, 50.0)),
        "in place: {lo:?} {hi:?}"
    );
    assert_eq!(h.app.sketch.tool, SketchTool::Move);
    assert!(
        h.kinds()
            .iter()
            .any(|k| matches!(k, ConstraintKind::Length(..))),
        "the dimensions came along"
    );
    // The source sketch was not touched.
    let n = h
        .app
        .session
        .document
        .sketch(first)
        .unwrap()
        .sketch
        .curves()
        .count();
    assert_eq!(n, 4);
    // Pasting again would hide the first paste: it goes beside it.
    h.ctrl(Key::V);
    let (lo, _) = bounds(&h, &selected(&h));
    assert!(close(lo, v(30.0, 10.0)), "{lo:?}");
}

#[test]
fn the_pasted_geometry_can_be_dragged_into_place_with_move_copy() {
    let mut h = Harness::new();
    let rect = rectangle(&mut h);
    select(&mut h, &rect);
    // Settings left over from earlier work do not matter: the paste is the
    // copy, and the geometry moves.
    h.app.sketch.modify.opts.copy = true;
    h.app.sketch.modify.opts.move_mode = MoveMode::Rotate;
    h.ctrl(Key::C);
    h.ctrl(Key::V);
    let pasted = selected(&h);
    assert_eq!(h.app.sketch.tool, SketchTool::Move);
    assert!(!h.app.sketch.modify.opts.copy);
    assert_eq!(h.app.sketch.modify.opts.move_mode, MoveMode::Translate);
    let depth = h.undo_depth();
    // Drag from a point on the pasted rectangle.
    h.drag(v(50.0, 10.0), v(90.0, 70.0));
    assert_eq!(h.undo_depth(), depth + 1, "the move is a step of its own");
    assert_eq!(h.lines().len(), 8, "moved, not copied");
    let (lo, hi) = bounds(&h, &pasted);
    assert!(
        close(lo, v(70.0, 70.0)) && close(hi, v(110.0, 100.0)),
        "{lo:?} {hi:?}"
    );
    let (lo, hi) = bounds(&h, &rect);
    assert!(close(lo, v(20.0, 20.0)) && close(hi, v(60.0, 50.0)));
    // OK (Enter) applies the move, leaves the tool and keeps the selection.
    h.key(Key::Enter);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert_eq!(selected(&h), pasted);
    assert_eq!(h.undo_depth(), depth + 1);
    // Undo: first the move, then the paste.
    h.ctrl(Key::Z);
    let (lo, _) = bounds(&h, &pasted);
    assert!(close(lo, v(30.0, 10.0)));
    h.ctrl(Key::Z);
    assert_eq!(h.lines().len(), 4);
    // Esc (Cancel) puts the pasted geometry back where it was pasted; the
    // paste stays.
    h.ctrl(Key::V);
    let pasted = selected(&h);
    let depth = h.undo_depth();
    h.drag(v(50.0, 10.0), v(90.0, 70.0));
    h.key(Key::Escape);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert_eq!(h.undo_depth(), depth);
    assert_eq!(h.lines().len(), 8);
    let (lo, _) = bounds(&h, &pasted);
    assert!(close(lo, v(30.0, 10.0)), "{lo:?}");
}

// ---------------------------------------------------------------------
// Menus
// ---------------------------------------------------------------------

#[test]
fn the_sketch_menu_offers_cut_copy_and_paste_when_they_apply() {
    let mut h = Harness::new();
    for (label, shortcut) in [("Cut", "Ctrl+X"), ("Copy", "Ctrl+C"), ("Paste", "Ctrl+V")] {
        let e = entry(&h, label);
        assert_eq!(e.shortcut, shortcut);
        assert!(!e.enabled, "{label} needs a selection or a clipboard");
    }
    let l = entries(&h.app)
        .iter()
        .flat_map(|e| e.flatten())
        .map(|e| e.label.clone())
        .collect::<Vec<_>>();
    let pos = |s: &str| l.iter().position(|x| x == s).unwrap();
    assert!(pos("Normal/Construction") < pos("Cut") && pos("Paste") < pos("Delete"));
    assert!(pos("Cut") < pos("Copy") && pos("Copy") < pos("Paste"));
    let rect = rectangle(&mut h);
    select(&mut h, &rect);
    assert!(entry(&h, "Cut").enabled && entry(&h, "Copy").enabled);
    assert!(
        !entry(&h, "Paste").enabled,
        "nothing is on the clipboard yet"
    );
    assert_eq!(entry(&h, "Copy").action, Some(MenuAction::Copy));
    apply(&mut h.app, MenuAction::Copy);
    assert!(entry(&h, "Paste").enabled);
    // The text for the system clipboard waits for a frame to carry it.
    assert!(h.app.sketch.clip.os_text.is_some());
    // Nothing selected: Cut and Copy are off again, Paste stays.
    h.app.run("select.clear", json!({})).unwrap();
    assert!(!entry(&h, "Cut").enabled && !entry(&h, "Copy").enabled);
    assert!(entry(&h, "Paste").enabled);
}

#[test]
fn copy_and_paste_in_the_right_click_menu_paste_at_the_click() {
    let mut h = Harness::new();
    let rect = rectangle(&mut h);
    select(&mut h, &rect);
    // Copy from the menu.
    h.right_click(v(-60.0, -60.0));
    h.click_text("Copy");
    assert!(h.app.session.clipboard.is_some());
    assert_eq!(notice(&h), "Copied 4 entities");
    // Paste at another click: the middle of the rectangle lands there.
    h.right_click(v(120.0, 80.0));
    assert!(h.shows("Paste"), "{:?}", h.texts);
    h.click_text("Paste");
    assert_eq!(h.lines().len(), 8);
    let pasted = selected(&h);
    assert_eq!(pasted.len(), 4);
    let (lo, hi) = bounds(&h, &pasted);
    let middle = (lo + hi) * 0.5;
    assert!(close(middle, v(120.0, 80.0)), "{middle:?}");
    assert_eq!(h.app.sketch.tool, SketchTool::Move);
    // Cut from the menu: with the Move tool active the menu works the same.
    h.right_click(v(-60.0, -60.0));
    h.click_text("Cut");
    assert_eq!(h.lines().len(), 4);
    assert_eq!(notice(&h), "Cut 4 entities");
    // And the pasted-then-cut clip comes back at a click with the Select tool.
    h.tool(SketchTool::Select);
    h.right_click(v(-100.0, 40.0));
    h.click_text("Paste");
    let (lo, hi) = bounds(&h, &selected(&h));
    assert!(close((lo + hi) * 0.5, v(-100.0, 40.0)), "{lo:?} {hi:?}");
}

#[test]
fn the_menu_remembers_where_it_was_opened_not_where_the_pointer_went() {
    let mut h = Harness::new();
    let rect = rectangle(&mut h);
    select(&mut h, &rect);
    h.app.run("edit.copy", json!({})).unwrap();
    h.right_click(v(0.0, -100.0));
    let at = h
        .app
        .sketch
        .clip
        .menu_at
        .expect("the position of the right-click");
    assert!(close(at, v(0.0, -100.0)), "{at:?}");
    // The pointer moves over the menu, away from the viewport.
    let paste = h.text_rect("Paste").unwrap().center();
    h.frame(vec![Event::PointerMoved(paste)]);
    h.click_text("Paste");
    let (lo, hi) = bounds(&h, &selected(&h));
    assert!(close((lo + hi) * 0.5, v(0.0, -100.0)), "{lo:?} {hi:?}");
    assert!(h.app.sketch.clip.menu_at.is_none(), "used up");
    // The menu entry of an empty clipboard does nothing.
    let mut h = Harness::new();
    h.right_click(v(0.0, 0.0));
    h.click_text("Paste");
    assert!(h.lines().is_empty());
}

#[test]
fn the_edit_menu_has_cut_copy_and_paste() {
    let mut h = Harness::new();
    h.panels = true;
    let rect = rectangle(&mut h);
    select(&mut h, &rect);
    h.frame(vec![]);
    h.click_text("Edit");
    for t in [
        "Undo", "Redo", "Cut", "Copy", "Paste", "Ctrl+X", "Ctrl+C", "Ctrl+V",
    ] {
        assert!(h.shows(t), "{t} in the Edit menu: {:?}", h.texts);
    }
    h.click_text("Copy");
    assert!(h.app.session.clipboard.is_some());
    assert_eq!(notice(&h), "Copied 4 entities");
    h.click_text("Edit");
    h.click_text("Paste");
    assert_eq!(h.lines().len(), 8);
    assert_eq!(h.app.sketch.tool, SketchTool::Move);
    h.click_text("Edit");
    h.click_text("Cut");
    assert_eq!(h.lines().len(), 4, "the pasted copy was cut");
}

#[test]
fn the_palette_and_the_shortcut_list_know_the_clipboard_commands() {
    assert_eq!(crate::dialogs::shortcut_for("edit.cut"), "Ctrl+X");
    assert_eq!(crate::dialogs::shortcut_for("edit.copy"), "Ctrl+C");
    assert_eq!(crate::dialogs::shortcut_for("edit.paste"), "Ctrl+V");
    let mut h = Harness::new();
    let rect = rectangle(&mut h);
    select(&mut h, &rect);
    let contexts = h.app.session.contexts();
    let names: Vec<&str> = cad_api::matching_commands("", &contexts)
        .iter()
        .map(|m| m.spec.name)
        .collect();
    for want in ["edit.copy", "edit.cut", "edit.paste", "edit.clipboard"] {
        assert!(names.contains(&want), "{want} in the palette: {names:?}");
    }
    // Running them from the palette is the same as the keys.
    crate::dialogs::run_named(&mut h.app, "edit.copy");
    assert!(h.app.session.clipboard.is_some());
    crate::dialogs::run_named(&mut h.app, "edit.paste");
    assert_eq!(h.lines().len(), 8);
    assert_eq!(h.app.sketch.tool, SketchTool::Move);
    crate::dialogs::run_named(&mut h.app, "edit.clipboard");
    assert!(
        h.app.status.starts_with("Clipboard: 4 lines"),
        "{}",
        h.app.status
    );
}

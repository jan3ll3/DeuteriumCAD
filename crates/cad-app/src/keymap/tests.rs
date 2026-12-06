//! Editable keyboard shortcuts: the keymap, the keys in the application and
//! Change Shortcut from a tool's right-click menu.

use super::*;
use crate::headless::{Headless, PaintedText, enter_sketch, new_app, pointer_button, pointer_move};
use crate::sketch_mode::SketchTool;
use crate::ui::marked;
use egui::{Event, Key, Modifiers};

fn chord(s: &str) -> Chord {
    Chord::parse(s).unwrap()
}

fn press(h: &mut Headless, app: &mut CadApp, key: Key, modifiers: Modifiers) {
    h.settle(app, 2);
    let event = |pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    h.app_frame_with(
        app,
        vec![
            Event::ModifiersChanged(modifiers),
            event(true),
            event(false),
        ],
    );
    h.app_frame_with(app, vec![Event::ModifiersChanged(Modifiers::NONE)]);
    h.settle(app, 2);
}

fn click_with(h: &mut Headless, app: &mut CadApp, p: egui::Pos2, button: egui::PointerButton) {
    let ev = |pressed| Event::PointerButton {
        pos: p,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
    h.app_frame_with(app, vec![ev(true)]);
    h.app_frame_with(app, vec![ev(false)]);
    h.settle(app, 2);
}

fn click(h: &mut Headless, app: &mut CadApp, p: egui::Pos2) {
    h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, true)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, false)]);
    h.settle(app, 2);
}

fn texts(h: &mut Headless, app: &mut CadApp) -> Vec<PaintedText> {
    h.app_texts_with(app, Vec::new())
}

#[test]
fn chords_parse_and_print() {
    for s in [
        "E",
        "Ctrl+Z",
        "Ctrl+Shift+S",
        "Ctrl+Alt+P",
        "Home",
        "Del",
        "1",
        "F5",
    ] {
        assert_eq!(chord(s).label(), s);
    }
    assert_eq!(chord("ctrl+shift+s"), chord("Ctrl+Shift+S"));
    assert!(Chord::parse("Ctrl+").is_none());
    assert!(Chord::parse("Ctrl+Nope").is_none());
    assert!(chord("Space").reserved().is_some());
    assert!(chord("Ctrl+C").reserved().is_some());
    assert!(chord("Esc").reserved().is_some());
    assert!(chord("Ctrl+Shift+C").reserved().is_none());
    assert!(chord("K").reserved().is_none());
}

#[test]
fn the_defaults_are_the_specified_keys() {
    let k = Keymap::default();
    for (id, key) in [
        ("model.extrude", "E"),
        ("inspect.measure", "I"),
        ("model.fillet", "F"),
        ("view.fit", "F6"),
        ("view.orient", "Home"),
        ("sketch.line", "L"),
        ("sketch.project", "P"),
        ("sketch.set_dimension", "D"),
        ("document.undo", "Ctrl+Z"),
        ("document.redo", "Ctrl+Y"),
        ("body.visibility", "V"),
        ("sketch.visibility", "V"),
        ("body.delete", "Del"),
        ("edit.paste", "Ctrl+V"),
        ("model.move", "M"),
        ("document.regenerate", "Ctrl+B"),
        ("sketch.fillet", ""),
        ("model.box", ""),
    ] {
        assert_eq!(k.label(id), key, "{id}");
    }
    assert_eq!(k.label("model.press_pull"), "Q");
    // M is Move in a sketch and Move/Copy in the model.
    assert_eq!(k.ids_for(chord("M")), vec!["sketch.move", "model.move"]);
    assert!(k.conflicts("model.move", chord("M")).is_empty());
}

#[test]
fn assigning_a_key_takes_it_from_the_same_scope_only() {
    let mut k = Keymap::default();
    // L to Loft: Line keeps L in sketches.
    assert!(k.assign("model.loft", chord("L")).is_empty());
    assert_eq!(k.label("sketch.line"), "L");
    assert_eq!(k.label("model.loft"), "L");
    // L to Circle: Line loses it.
    assert_eq!(k.assign("sketch.circle", chord("L")), vec!["sketch.line"]);
    assert_eq!(k.label("sketch.line"), "");
    assert_eq!(k.label("sketch.circle"), "L");
    assert!(k.is_custom("sketch.line") && k.is_custom("sketch.circle"));
    // Resetting Line gives L back and takes it from Circle.
    k.reset("sketch.line");
    assert_eq!(k.label("sketch.line"), "L");
    assert_eq!(k.label("sketch.circle"), "");
    // Ctrl+Shift+Z is one of Redo's keys: assigning it elsewhere keeps
    // Ctrl+Y on Redo.
    k.assign("view.fit", chord("Ctrl+Shift+Z"));
    assert_eq!(k.chords("document.redo"), vec![chord("Ctrl+Y")]);
    // Removing, then assigning the default back, is no change at all.
    k.remove("inspect.measure");
    assert_eq!(k.label("inspect.measure"), "");
    k.assign("inspect.measure", chord("I"));
    assert!(!k.is_custom("inspect.measure"));
    // An alias changes the shared key.
    k.assign("sketch.visibility", chord("H"));
    assert_eq!(k.label("body.visibility"), "H");
    // Fixed keys cannot be changed.
    assert!(!Keymap::editable("body.delete"));
    assert!(Keymap::editable("model.extrude"));
    k.reset_all();
    assert_eq!(k, Keymap::default());
}

#[test]
fn changes_survive_storage() {
    let mut k = Keymap::default();
    k.assign("sketch.line", chord("Ctrl+Shift+L"));
    k.remove("view.fit");
    k.assign("model.box", chord("B"));
    let stored = k.to_stored();
    assert_eq!(stored["sketch.line"], vec!["Ctrl+Shift+L".to_string()]);
    assert!(stored["view.fit"].is_empty());
    assert_eq!(Keymap::from_stored(&stored), k);
}

#[test]
fn every_ribbon_tool_has_an_id_and_a_title() {
    for menu in crate::ui_design::all_menus() {
        for e in crate::ui_design::menu_tools(menu) {
            let Some(id) = id_of(e.action) else {
                continue;
            };
            assert!(!title(&id).is_empty(), "{}", e.name);
            if let crate::ui::Action::App(a) = e.action
                && id.starts_with("app:")
            {
                // The key of an application action finds its tool again.
                let found = crate::ui_design::app_entry(&id).unwrap();
                assert_eq!(found.action, crate::ui::Action::App(a), "{id}");
            }
        }
    }
    assert_eq!(title("model.extrude"), "Extrude");
    assert_eq!(title("extra:save_as"), "Save As…");
    assert_eq!(title("app:Appearance"), "Appearance");
}

#[test]
fn a_changed_key_starts_the_tool_in_a_sketch_and_the_old_one_does_not() {
    let (mut h, mut app) = new_app(1.0);
    app.keymap.assign("sketch.line", chord("K"));
    enter_sketch(&mut h, &mut app);
    press(&mut h, &mut app, Key::L, Modifiers::NONE);
    assert_eq!(app.sketch.tool, SketchTool::Select);
    press(&mut h, &mut app, Key::K, Modifiers::NONE);
    assert!(matches!(app.sketch.tool, SketchTool::Line(_)));
    // With Ctrl it is another chord.
    app.sketch.set_tool(SketchTool::Select);
    press(&mut h, &mut app, Key::K, Modifiers::COMMAND);
    assert_eq!(app.sketch.tool, SketchTool::Select);
}

#[test]
fn any_command_can_have_a_key() {
    let (mut h, mut app) = new_app(1.0);
    app.keymap.assign("model.box", chord("Shift+B"));
    press(&mut h, &mut app, Key::B, Modifiers::SHIFT);
    assert!(app.dialog.is_some(), "Shift+B opens the Box dialog");
    app.escape();
    // A model command's key does nothing in a sketch (Box is not offered
    // there).
    enter_sketch(&mut h, &mut app);
    press(&mut h, &mut app, Key::B, Modifiers::SHIFT);
    assert!(app.dialog.is_none());
}

#[test]
fn a_sketch_tool_key_in_model_mode_asks_for_a_plane() {
    let (mut h, mut app) = new_app(1.0);
    app.keymap.assign("sketch.polygon", chord("G"));
    press(&mut h, &mut app, Key::G, Modifiers::NONE);
    assert_eq!(app.plane_pick, Some(crate::app::PlanePick::NewSketch));
    assert!(matches!(
        app.sketch_tool_after_pick,
        Some(SketchTool::Polygon(_))
    ));
}

#[test]
fn moved_keys_show_in_tooltips_menus_and_the_search() {
    let (mut h, mut app) = new_app(1.0);
    app.keymap.assign("model.extrude", chord("Ctrl+Shift+E"));
    // The search shows the key next to the command.
    app.palette.open_at(&app.session);
    app.palette.query = "extrude".into();
    h.settle(&mut app, 3);
    let t = texts(&mut h, &mut app);
    assert!(
        t.iter().any(|t| t.text == "Ctrl+Shift+E"),
        "search shows the key"
    );
    app.palette.open = false;
    // The sketch right-click menu shows a tool's moved key.
    app.keymap.assign("sketch.trim", chord("Shift+T"));
    enter_sketch(&mut h, &mut app);
    let entries = crate::sketch_mode::menu::entries(&app);
    let trim = entries
        .iter()
        .flat_map(|e| std::iter::once(e).chain(e.children.iter()))
        .find(|e| e.label == "Trim")
        .unwrap();
    assert_eq!(trim.shortcut, "Shift+T");
}

#[test]
fn right_click_on_a_ribbon_tool_changes_its_key() {
    let (mut h, mut app) = new_app(1.0);
    let at = marked(&h.ctx, ("ribbon", "Extrude")).expect("Extrude on the ribbon");
    click_with(
        &mut h,
        &mut app,
        at.center(),
        egui::PointerButton::Secondary,
    );
    let change = marked(&h.ctx, ("shortcut_menu", "change")).expect("the menu opens");
    click(&mut h, &mut app, change.center());
    let ed = app.shortcut_editor.as_ref().expect("Change Shortcut opens");
    assert_eq!(ed.id, "model.extrude");
    assert_eq!(ed.title, "Extrude");
    // The keys go to the dialog, not to the tools.
    press(&mut h, &mut app, Key::L, Modifiers::NONE);
    assert!(app.plane_pick.is_none(), "L did not start a sketch");
    assert_eq!(
        app.shortcut_editor.as_ref().unwrap().captured,
        Some(chord("L"))
    );
    // Space is reserved.
    press(&mut h, &mut app, Key::Space, Modifiers::NONE);
    assert!(app.shortcut_editor.as_ref().unwrap().refused.is_some());
    assert!(!app.palette.open);
    press(&mut h, &mut app, Key::E, Modifiers::SHIFT);
    let t = texts(&mut h, &mut app);
    assert!(t.iter().any(|t| t.text == "Shift+E"));
    let assign_at = marked(&h.ctx, ("change_shortcut", "assign")).unwrap();
    click(&mut h, &mut app, assign_at.center());
    assert!(app.shortcut_editor.is_none());
    assert_eq!(app.keymap.label("model.extrude"), "Shift+E");
    assert!(app.status.contains("Shift+E"), "{}", app.status);
    // The new key extrudes; E no longer does.
    press(&mut h, &mut app, Key::E, Modifiers::NONE);
    assert!(app.dialog.is_none());
    // The ribbon tooltip carries the new key.
    let tip = crate::ui::entry_key(&app, &crate::ui_design::EXTRUDE);
    assert_eq!(tip, "Shift+E");
    // Reset from the same menu.
    let at = marked(&h.ctx, ("ribbon", "Extrude")).unwrap();
    click_with(
        &mut h,
        &mut app,
        at.center(),
        egui::PointerButton::Secondary,
    );
    let reset = marked(&h.ctx, ("shortcut_menu", "reset")).unwrap();
    click(&mut h, &mut app, reset.center());
    assert_eq!(app.keymap.label("model.extrude"), "E");
}

#[test]
fn esc_closes_change_shortcut_without_a_change() {
    let (mut h, mut app) = new_app(1.0);
    app.shortcut_editor = Some(ShortcutEditor::new("view.fit"));
    h.settle(&mut app, 2);
    press(&mut h, &mut app, Key::K, Modifiers::NONE);
    press(&mut h, &mut app, Key::Escape, Modifiers::NONE);
    assert!(app.shortcut_editor.is_none());
    assert_eq!(app.keymap.label("view.fit"), "F6");
}

#[test]
fn the_shortcut_list_changes_keys_too() {
    let (mut h, mut app) = new_app(1.0);
    app.dialog = Some(crate::dialogs::Dialog::Shortcuts);
    h.settle(&mut app, 3);
    let t = texts(&mut h, &mut app);
    assert!(t.iter().any(|t| t.text == "Keyboard Shortcuts"));
    let at = marked(&h.ctx, ("keyboard_shortcuts", "view.fit")).expect("Fit has a row");
    click(&mut h, &mut app, at.center());
    assert_eq!(app.shortcut_editor.as_ref().unwrap().id, "view.fit");
}

#[test]
fn right_click_on_a_search_row_changes_its_key() {
    let (mut h, mut app) = new_app(1.0);
    app.palette.open_at(&app.session);
    app.palette.query = "box".into();
    h.settle(&mut app, 3);
    let at = marked(&h.ctx, ("palette_row", "Box")).expect("Box in the search");
    click_with(
        &mut h,
        &mut app,
        at.center(),
        egui::PointerButton::Secondary,
    );
    let change = marked(&h.ctx, ("shortcut_menu", "change")).expect("the menu opens");
    click(&mut h, &mut app, change.center());
    assert_eq!(app.shortcut_editor.as_ref().unwrap().id, "model.box");
}

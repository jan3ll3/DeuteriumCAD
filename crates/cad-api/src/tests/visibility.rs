//! Showing and hiding through the commands: the light bulbs of sketches and
//! construction planes next to those of bodies, their persistence, and
//! Auto hide of a sketch that a feature uses.

use super::*;
use cad_doc::FeatureId;

/// A finished rectangle sketch on XY from `(x, 0)`, 10 mm square, with one
/// closed profile; returns its id.
fn square_at(s: &mut Session, x: f64) -> u64 {
    let id = new_sketch(s);
    run(
        s,
        "sketch.rectangle",
        json!({"corner1": [x, 0], "corner2": [x + 10.0, 10]}),
    );
    run(s, "sketch.finish", json!({}));
    id
}

fn square(s: &mut Session) -> u64 {
    square_at(s, 0.0)
}

/// A construction plane 5 mm above XY; returns its feature id.
fn offset_plane(s: &mut Session) -> u64 {
    run(
        s,
        "model.plane_offset",
        json!({"base": "XY", "distance": "5"}),
    )["feature"]["id"]
        .as_u64()
        .unwrap()
}

/// Is the sketch or plane feature hidden, according to `feature.get`?
fn hidden(s: &mut Session, feature: u64) -> bool {
    run(s, "feature.get", json!({"id": feature}))["hidden"]
        .as_bool()
        .expect("sketches and planes report `hidden`")
}

fn body_hidden(s: &mut Session, body: &str) -> bool {
    run(s, "body.list", json!({}))["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["id"] == body)
        .expect("body listed")["hidden"]
        .as_bool()
        .unwrap()
}

fn error_of(s: &mut Session, name: &str, args: Value) -> String {
    execute(s, name, &args).unwrap_err().to_string()
}

#[test]
fn sketches_and_planes_have_light_bulbs_like_bodies() {
    let mut s = Session::new();
    let sketch = square(&mut s);
    let plane = offset_plane(&mut s);
    assert!(!hidden(&mut s, sketch) && !hidden(&mut s, plane));

    let r = run(
        &mut s,
        "sketch.visibility",
        json!({"sketch": sketch, "visible": false}),
    );
    assert_eq!(r["sketch"], sketch);
    assert_eq!(r["visible"], false);
    assert_eq!(r["hidden"], true);
    assert!(hidden(&mut s, sketch));
    let r = run(
        &mut s,
        "feature.visibility",
        json!({"id": plane, "visible": false}),
    );
    assert_eq!(r["id"], plane);
    assert!(hidden(&mut s, plane));
    // `feature.visibility` takes a sketch too, and the listings report it.
    run(
        &mut s,
        "feature.visibility",
        json!({"id": sketch, "visible": true}),
    );
    assert!(!hidden(&mut s, sketch));
    let list = run(&mut s, "feature.list", json!({}));
    let reported: Vec<(u64, Option<bool>)> = list["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["id"].as_u64().unwrap(), f["hidden"].as_bool()))
        .collect();
    assert_eq!(reported, [(sketch, Some(false)), (plane, Some(true))]);
    let info = run(&mut s, "document.info", json!({}));
    assert_eq!(info["features"][1]["hidden"], true);

    // Without `sketch` the active (or the one selected) sketch is meant.
    run(&mut s, "sketch.activate", json!({"id": sketch}));
    run(&mut s, "sketch.visibility", json!({"visible": false}));
    assert!(hidden(&mut s, sketch));
    run(&mut s, "sketch.finish", json!({}));
    run(&mut s, "select.set", json!({"features": [sketch]}));
    run(&mut s, "sketch.visibility", json!({"visible": true}));
    assert!(!hidden(&mut s, sketch));
}

#[test]
fn bodies_keep_their_light_bulb_command() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [1, 2, 3]}),
    );
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    assert!(!body_hidden(&mut s, &body));
    run(
        &mut s,
        "body.visibility",
        json!({"body": body, "visible": false}),
    );
    assert!(body_hidden(&mut s, &body));
    run(
        &mut s,
        "body.visibility",
        json!({"body": body, "visible": true}),
    );
    assert!(!body_hidden(&mut s, &body));
}

#[test]
fn visibility_commands_refuse_what_has_no_light_bulb() {
    let mut s = Session::new();
    let sketch = square(&mut s);
    let plane = offset_plane(&mut s);
    let extrude = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sketch, "distance": 5}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    let depth = s.document.undo_depth();
    // Extrudes, and every other feature that draws nothing of its own.
    let e = error_of(
        &mut s,
        "feature.visibility",
        json!({"id": extrude, "visible": false}),
    );
    assert!(e.contains("sketch or construction plane"), "{e}");
    // `sketch.visibility` wants a sketch.
    let e = error_of(
        &mut s,
        "sketch.visibility",
        json!({"sketch": plane, "visible": false}),
    );
    assert!(e.contains("not a sketch"), "{e}");
    let e = error_of(
        &mut s,
        "sketch.visibility",
        json!({"sketch": 99, "visible": false}),
    );
    assert!(e.contains("unknown feature"), "{e}");
    let e = error_of(
        &mut s,
        "feature.visibility",
        json!({"id": 99, "visible": false}),
    );
    assert!(e.contains("unknown feature"), "{e}");
    // No sketch active or selected and none given.
    let e = error_of(&mut s, "sketch.visibility", json!({"visible": false}));
    assert!(e.contains("no sketch"), "{e}");
    // `visible` is required.
    let e = error_of(&mut s, "feature.visibility", json!({"id": sketch}));
    assert!(e.contains("missing 'visible'"), "{e}");
    let e = error_of(
        &mut s,
        "feature.visibility",
        json!({"id": sketch, "visible": 3}),
    );
    assert!(e.contains("boolean"), "{e}");
    // Nothing changed: the sketch is still hidden the way the extrude left
    // it, and the refused commands recorded nothing.
    assert_eq!(s.document.hidden_features(), [FeatureId(sketch as u32)]);
    assert_eq!(s.document.undo_depth(), depth);
}

#[test]
fn showing_and_hiding_is_display_state_without_an_undo_step() {
    let mut s = Session::new();
    let sketch = square(&mut s);
    let depth = s.document.undo_depth();
    let revision = s.revision;
    run(
        &mut s,
        "sketch.visibility",
        json!({"sketch": sketch, "visible": false}),
    );
    assert_eq!(s.document.undo_depth(), depth, "no undo step");
    assert!(s.revision > revision, "the viewport redraws");
    assert!(!s.document.is_dirty(), "nothing to regenerate");
    // The sketch still drives the model while hidden.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "d", "expression": "5"}),
    );
    let r = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sketch, "distance": "d"}),
    );
    assert_eq!(r["feature"]["status"], "ok");
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let v = run(&mut s, "body.info", json!({"body": body}))["volume"]
        .as_f64()
        .unwrap();
    assert!((v - 500.0).abs() < 1.0, "{v}");
}

#[test]
fn an_undo_leaves_the_light_bulbs_the_user_set() {
    let mut s = Session::new();
    let sketch = square(&mut s);
    // Hidden, an edit, shown again: undoing the edit used to hide the
    // sketch again (the step the edit recorded remembered the hiding),
    // which is how bodies "stayed hidden". A bulb is display state, not
    // history (SEL-27).
    run(
        &mut s,
        "sketch.visibility",
        json!({"sketch": sketch, "visible": false}),
    );
    let plane = offset_plane(&mut s);
    run(
        &mut s,
        "sketch.visibility",
        json!({"sketch": sketch, "visible": true}),
    );
    run(&mut s, "document.undo", json!({}));
    assert!(s.document.feature(FeatureId(plane as u32)).is_none());
    assert!(!hidden(&mut s, sketch), "the bulb the user set holds");
    run(&mut s, "document.redo", json!({}));
    assert!(!hidden(&mut s, sketch));
    // Hidden after the edit: undo and redo keep it hidden.
    run(
        &mut s,
        "sketch.visibility",
        json!({"sketch": sketch, "visible": false}),
    );
    run(&mut s, "document.undo", json!({}));
    assert!(hidden(&mut s, sketch));
    run(&mut s, "document.redo", json!({}));
    assert!(hidden(&mut s, sketch));
}

#[test]
fn visibility_is_saved_with_the_document() {
    let mut s = Session::new();
    let sketch = square(&mut s);
    let shown = new_sketch(&mut s);
    run(&mut s, "sketch.finish", json!({}));
    let plane = offset_plane(&mut s);
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [20, 0, 0], "size": [1, 2, 3]}),
    );
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    run(
        &mut s,
        "sketch.visibility",
        json!({"sketch": sketch, "visible": false}),
    );
    run(
        &mut s,
        "feature.visibility",
        json!({"id": plane, "visible": false}),
    );
    run(
        &mut s,
        "body.visibility",
        json!({"body": body, "visible": false}),
    );

    let dir = std::env::temp_dir().join(format!("cad-api-visibility-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bulbs.cadt");
    run(
        &mut s,
        "document.save",
        json!({"path": file.display().to_string()}),
    );
    // A new document forgets them; the saved file brings them back.
    run(&mut s, "document.new", json!({}));
    assert!(s.document.hidden_features().is_empty());
    run(
        &mut s,
        "document.open",
        json!({"path": file.display().to_string()}),
    );
    assert!(hidden(&mut s, sketch) && hidden(&mut s, plane));
    assert!(!hidden(&mut s, shown));
    assert!(body_hidden(&mut s, &body));
    // And they can be shown again after loading.
    run(
        &mut s,
        "sketch.visibility",
        json!({"sketch": sketch, "visible": true}),
    );
    assert!(!hidden(&mut s, sketch));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn deleting_a_feature_forgets_its_light_bulb() {
    let mut s = Session::new();
    let sketch = square(&mut s);
    run(
        &mut s,
        "sketch.visibility",
        json!({"sketch": sketch, "visible": false}),
    );
    assert_eq!(s.document.hidden_features().len(), 1);
    run(&mut s, "feature.delete", json!({"id": sketch}));
    assert!(s.document.hidden_features().is_empty());
}

#[test]
fn an_extrude_hides_its_sketch_and_undo_shows_it_again() {
    let mut s = Session::new();
    let sketch = square(&mut s);
    let info = run(&mut s, "document.info", json!({}));
    assert_eq!(
        info["preferences"]["auto_hide_sketch"], true,
        "on by default"
    );
    assert!(!hidden(&mut s, sketch));

    let r = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sketch, "distance": 5}),
    );
    assert_eq!(r["feature"]["status"], "ok");
    assert_eq!(
        r["hid_sketch"], sketch,
        "the result says which sketch was hidden"
    );
    assert!(hidden(&mut s, sketch));
    // The extrude and the hiding are one undo step.
    run(&mut s, "document.undo", json!({}));
    assert!(!hidden(&mut s, sketch), "undo brings the sketch back");
    run(&mut s, "document.redo", json!({}));
    assert!(hidden(&mut s, sketch));
}

#[test]
fn only_the_first_feature_on_a_sketch_hides_it() {
    let mut s = Session::new();
    let sketch = square(&mut s);
    run(
        &mut s,
        "model.extrude",
        json!({"sketch": sketch, "distance": 5}),
    );
    assert!(hidden(&mut s, sketch));
    // The user shows it again and builds a second feature on it: the light
    // bulb decides from now on.
    run(
        &mut s,
        "sketch.visibility",
        json!({"sketch": sketch, "visible": true}),
    );
    let r = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sketch, "distance": 2}),
    );
    assert_eq!(r["feature"]["status"], "ok");
    assert!(r.get("hid_sketch").is_none(), "{r}");
    assert!(!hidden(&mut s, sketch));
    // A revolve of a fresh sketch hides it too.
    let other = square_at(&mut s, 20.0);
    let r = run(
        &mut s,
        "model.revolve",
        json!({"sketch": other, "axis_origin": [0, 0], "axis_dir": [0, 1], "angle": 360}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    assert_eq!(r["hid_sketch"], other);
    assert!(hidden(&mut s, other));
    // Deleting the features leaves it hidden, but the next one on it is
    // the first again.
    let revolve = r["feature"]["id"].as_u64().unwrap();
    run(&mut s, "feature.delete", json!({"id": revolve}));
    run(
        &mut s,
        "sketch.visibility",
        json!({"sketch": other, "visible": true}),
    );
    let r = run(
        &mut s,
        "model.extrude",
        json!({"sketch": other, "distance": 1}),
    );
    assert_eq!(r["hid_sketch"], other);
}

#[test]
fn a_sketch_that_is_hidden_already_stays_hidden_quietly() {
    let mut s = Session::new();
    let sketch = square(&mut s);
    run(
        &mut s,
        "sketch.visibility",
        json!({"sketch": sketch, "visible": false}),
    );
    let r = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sketch, "distance": 5}),
    );
    assert!(r.get("hid_sketch").is_none(), "nothing to hide: {r}");
    assert!(hidden(&mut s, sketch));
}

#[test]
fn auto_hide_is_a_preference_and_a_failed_feature_leaves_the_sketch_showing() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "preferences.set",
        json!({"auto_hide_sketch": false}),
    );
    assert_eq!(r["preferences"]["auto_hide_sketch"], false);
    assert!(!s.prefs.auto_hide_sketch);
    let sketch = square(&mut s);
    let r = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sketch, "distance": 5}),
    );
    assert!(r.get("hid_sketch").is_none());
    assert!(!hidden(&mut s, sketch), "preference off: the sketch stays");
    // No arguments: the preferences come back unchanged.
    let r = run(&mut s, "preferences.set", json!({}));
    assert_eq!(r["preferences"]["auto_hide_sketch"], false);
    let e = error_of(&mut s, "preferences.set", json!({"auto_hide_sketch": 3}));
    assert!(e.contains("boolean"), "{e}");
    assert!(!s.prefs.auto_hide_sketch);
    assert_eq!(
        run(&mut s, "document.info", json!({}))["preferences"]["auto_hide_sketch"],
        false
    );

    // Back on; an extrude that fails is kept in the timeline (to be fixed)
    // and the sketch it needs stays on screen.
    run(&mut s, "preferences.set", json!({"auto_hide_sketch": true}));
    assert!(s.prefs.auto_hide_sketch);
    let empty = new_sketch(&mut s);
    run(&mut s, "sketch.finish", json!({}));
    let e = error_of(
        &mut s,
        "model.extrude",
        json!({"sketch": empty, "distance": 5}),
    );
    assert!(e.contains("no closed profiles"), "{e}");
    assert!(!hidden(&mut s, empty));
    // The preference belongs to the session, not to the document.
    run(&mut s, "document.new", json!({}));
    assert!(s.prefs.auto_hide_sketch);
    run(
        &mut s,
        "preferences.set",
        json!({"auto_hide_sketch": false}),
    );
    run(&mut s, "document.new", json!({}));
    assert!(!s.prefs.auto_hide_sketch);
}

#[test]
fn a_hidden_sketch_can_still_be_projected_from() {
    let mut s = Session::new();
    let source = square(&mut s);
    let line = run(&mut s, "sketch.info", json!({"sketch": source}))["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "line")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "sketch.visibility",
        json!({"sketch": source, "visible": false}),
    );
    let target = new_sketch(&mut s);
    run(
        &mut s,
        "sketch.project",
        json!({"sketch_entities": [{"sketch": source, "entity": line}]}),
    );
    let projections = run(&mut s, "sketch.info", json!({"sketch": target}))["projections"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(projections, 1);
    assert!(
        hidden(&mut s, source),
        "projecting does not show the source"
    );
}

#[test]
fn editing_a_hidden_sketch_does_not_change_its_light_bulb() {
    let mut s = Session::new();
    let sketch = square(&mut s);
    run(
        &mut s,
        "model.extrude",
        json!({"sketch": sketch, "distance": 5}),
    );
    assert!(hidden(&mut s, sketch));
    // The application draws the active sketch whatever its bulb says; the
    // bulb itself is only the user's to change.
    run(&mut s, "sketch.activate", json!({"id": sketch}));
    assert_eq!(s.active_sketch, Some(FeatureId(sketch as u32)));
    assert!(hidden(&mut s, sketch));
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [30, 30], "radius": 2}),
    );
    run(&mut s, "sketch.finish", json!({}));
    assert!(hidden(&mut s, sketch));
}

#[test]
fn the_visibility_commands_are_in_the_registry() {
    for name in ["sketch.visibility", "feature.visibility", "preferences.set"] {
        let spec = find_command(name).unwrap_or_else(|| panic!("{name} registered"));
        assert!(!spec.ui_only, "{name} also works headless");
        assert_eq!(find_command(&spec.tool_name()).unwrap().name, name);
    }
    let required = |name: &str| -> Vec<&str> {
        find_command(name)
            .unwrap()
            .params
            .iter()
            .filter(|p| p.required)
            .map(|p| p.name)
            .collect()
    };
    assert_eq!(required("sketch.visibility"), ["visible"]);
    assert_eq!(required("feature.visibility"), ["id", "visible"]);
    assert!(required("preferences.set").is_empty());
    // They show up for a selected feature in the palette.
    let hits = matching_commands("hide", &[crate::Context::FeatureSelected]);
    let names: Vec<&str> = hits.iter().map(|m| m.spec.name).collect();
    assert!(names.contains(&"sketch.visibility"), "{names:?}");
    assert!(names.contains(&"feature.visibility"), "{names:?}");
}

#[test]
fn marking_menu_preferences_validate_and_reset() {
    let mut s = Session::new();
    // Off by default, with the default slots.
    assert!(!s.prefs.marking_gestures);
    let r = run(&mut s, "preferences.set", json!({}));
    assert_eq!(r["preferences"]["marking_gestures"], false);
    assert_eq!(
        r["preferences"]["marking_slots"],
        json!([
            "repeat",
            "press_pull",
            "redo",
            "hole",
            "sketch",
            "move",
            "undo",
            "delete"
        ])
    );
    let r = run(&mut s, "preferences.set", json!({"marking_gestures": true}));
    assert_eq!(r["preferences"]["marking_gestures"], true);
    assert!(s.prefs.marking_gestures);
    // Built-in ids and command names mix.
    let slots = json!([
        "model.extrude",
        "press_pull",
        "redo",
        "hole",
        "sketch",
        "move",
        "undo",
        "model.revolve"
    ]);
    run(&mut s, "preferences.set", json!({"marking_slots": slots}));
    assert_eq!(s.prefs.marking_slots[0], "model.extrude");
    // Bad input changes nothing.
    let e = error_of(
        &mut s,
        "preferences.set",
        json!({"marking_gestures": false, "marking_slots": ["nope"]}),
    );
    assert!(e.contains("8 strings"), "{e}");
    let bad = json!([
        "model.revolve",
        "x.y",
        "redo",
        "hole",
        "sketch",
        "move",
        "undo",
        "delete"
    ]);
    let e = error_of(&mut s, "preferences.set", json!({"marking_slots": bad}));
    assert!(e.contains("x.y"), "{e}");
    assert!(s.prefs.marking_gestures, "a refused call changes nothing");
    assert_eq!(s.prefs.marking_slots[0], "model.extrude");
    // An empty list restores the default slots.
    run(&mut s, "preferences.set", json!({"marking_slots": []}));
    assert_eq!(
        s.prefs.marking_slots,
        crate::Preferences::default().marking_slots
    );
}

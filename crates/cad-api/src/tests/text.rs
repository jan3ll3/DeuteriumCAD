//! Sketch text: frames, paths, the height parameter, profiles, explode.

use super::{info, new_sketch, run};
use crate::{Session, execute};
use serde_json::{Value, json};

fn texts(s: &mut Session) -> Vec<Value> {
    info(s)["texts"].as_array().cloned().unwrap_or_default()
}

#[test]
fn text_in_a_frame_has_a_height_parameter_and_extrudes_glyph_by_glyph() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.text",
        json!({"content": "LI", "corner": [0, 0], "corner2": [40, 15], "height": 10}),
    );
    assert_eq!(r["parameter"], "TextHeight1");
    assert_eq!(r["frame"].as_array().unwrap().len(), 4);
    let t = &texts(&mut s)[0];
    assert_eq!(t["content"], "LI");
    assert_eq!(t["font"], "Ubuntu Light");
    assert_eq!(t["spacing"], 0.0);
    assert_eq!(t["height_expression"], "TextHeight1");
    // L and I: two profiles.
    assert_eq!(info(&mut s)["profiles"].as_array().unwrap().len(), 2);
    // The parameter drives the height.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "TextHeight1", "expression": "12 mm"}),
    );
    assert_eq!(texts(&mut s)[0]["height"], 12.0);
    // Extruding gives one body per glyph.
    let r = run(&mut s, "model.extrude", json!({"distance": 2}));
    assert_eq!(r["feature"]["created"].as_array().unwrap().len(), 2, "{r}");
}

#[test]
fn text_on_a_path_and_bad_input() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.arc",
        json!({"mode": "center_point", "center": [0, 0], "start": [30, 0], "end": [-30, 0]}),
    );
    let arc = r["entities"][0].as_u64().unwrap();
    run(
        &mut s,
        "sketch.text",
        json!({"content": "ARC", "path": arc, "height": 4, "align": "center", "parameter": false}),
    );
    let t = &texts(&mut s)[0];
    assert_eq!(t["path"], arc);
    assert_eq!(t["align"], "center");
    assert!(t["height_expression"].is_null());
    for bad in [
        json!({"content": "", "corner": [0, 0], "corner2": [10, 10]}),
        json!({"content": "A"}),
        json!({"content": "A", "corner": [0, 0], "corner2": [10, 0]}),
        json!({"content": "A", "corner": [0, 0], "corner2": [10, 10], "height": -1}),
        json!({"content": "A", "path": 9999}),
    ] {
        assert!(execute(&mut s, "sketch.text", &bad).is_err(), "{bad}");
    }
}

#[test]
fn editing_and_exploding_a_text() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.text",
        json!({"content": "O", "corner": [0, 0], "corner2": [20, 12], "height": 8}),
    );
    let id = r["text"].as_u64().unwrap();
    run(
        &mut s,
        "sketch.text_edit",
        json!({"text": id, "content": "OK", "height": 6, "font": "Hack", "italic": true}),
    );
    let t = &texts(&mut s)[0];
    assert_eq!(
        (t["content"].as_str(), t["font"].as_str()),
        (Some("OK"), Some("Hack"))
    );
    assert_eq!(t["height"], 6.0);
    assert_eq!(t["italic"], true);
    let profiles = info(&mut s)["profiles"].as_array().unwrap().len();
    let r = run(&mut s, "sketch.text_explode", json!({"text": id}));
    assert!(!r["entities"].as_array().unwrap().is_empty());
    assert_eq!(r["removed_parameter"], "TextHeight1");
    assert!(texts(&mut s).is_empty());
    assert_eq!(
        info(&mut s)["profiles"].as_array().unwrap().len(),
        profiles,
        "the same regions as curves"
    );
    let params = run(&mut s, "parameter.list", json!({}));
    assert!(!params.to_string().contains("TextHeight1"), "{params}");
}

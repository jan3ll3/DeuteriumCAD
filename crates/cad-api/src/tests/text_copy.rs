//! Sketch text, second round: Bold, installed fonts and the fallback, texts
//! that are copied with their frame (Copy and Paste, Move/Copy, Mirror,
//! patterns), and a text picked as a unit and deleted.

use super::{entity_count, info, new_sketch, run};
use crate::{Session, execute};
use serde_json::{Value, json};

fn texts(s: &mut Session) -> Vec<Value> {
    info(s)["texts"].as_array().cloned().unwrap_or_default()
}

fn text_area(s: &mut Session) -> f64 {
    info(s)["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["area"].as_f64().unwrap())
        .sum()
}

fn frame_text(s: &mut Session, content: &str, corner: [f64; 2], corner2: [f64; 2]) -> Value {
    run(
        s,
        "sketch.text",
        json!({"content": content, "corner": corner, "corner2": corner2, "height": 10}),
    )
}

fn frame_of(r: &Value) -> Vec<u64> {
    r["frame"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect()
}

fn param_text(s: &mut Session) -> String {
    run(s, "parameter.list", json!({})).to_string()
}

#[test]
fn bold_is_a_flag_of_the_text_that_thickens_the_glyphs() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = frame_text(&mut s, "HE", [0.0, 0.0], [40.0, 15.0]);
    let id = r["text"].as_u64().unwrap();
    assert_eq!(texts(&mut s)[0]["bold"], false);
    let regular = text_area(&mut s);
    run(
        &mut s,
        "sketch.text_edit",
        json!({"text": id, "bold": true}),
    );
    assert_eq!(texts(&mut s)[0]["bold"], true);
    let bold = text_area(&mut s);
    assert!(bold > regular * 1.1, "{bold} {regular}");
    // The same regions: H and E.
    assert_eq!(info(&mut s)["profiles"].as_array().unwrap().len(), 2);
    run(
        &mut s,
        "sketch.text_edit",
        json!({"text": id, "bold": false}),
    );
    assert!((text_area(&mut s) - regular).abs() < 1e-6);
    // Born bold.
    let r = run(
        &mut s,
        "sketch.text",
        json!({"content": "I", "corner": [0, 30], "corner2": [20, 45], "height": 10, "bold": true}),
    );
    assert!(r["text"].as_u64().is_some());
    assert_eq!(texts(&mut s)[1]["bold"], true);
}

#[test]
fn an_unknown_font_falls_back_with_a_warning_and_keeps_its_name() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = frame_text(&mut s, "Hello", [0.0, 0.0], [60.0, 15.0]);
    let id = r["text"].as_u64().unwrap();
    assert!(r["warnings"].as_array().unwrap().is_empty());
    let sans = text_area(&mut s);
    let r = run(
        &mut s,
        "sketch.text_edit",
        json!({"text": id, "font": "No Such Font 4711"}),
    );
    let warnings = r["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{r}");
    assert!(warnings[0].as_str().unwrap().contains("No Such Font 4711"));
    let t = &texts(&mut s)[0];
    assert_eq!(t["font"], "No Such Font 4711");
    assert_eq!(t["font_available"], false);
    // Set in Ubuntu Light meanwhile: the same outlines.
    assert!((text_area(&mut s) - sans).abs() < 1e-9);
    // Regeneration says so too.
    let problems = run(&mut s, "document.info", json!({}))["problems"].to_string();
    assert!(problems.contains("not installed"), "{problems}");
    // The bundled fonts are always there, whatever the case.
    run(
        &mut s,
        "sketch.text_edit",
        json!({"text": id, "font": "hack"}),
    );
    assert_eq!(texts(&mut s)[0]["font"], "Hack");
    assert_eq!(texts(&mut s)[0]["font_available"], true);
    // An empty name is a mistake.
    assert!(
        execute(
            &mut s,
            "sketch.text_edit",
            &json!({"text": id, "font": " "})
        )
        .is_err()
    );
}

struct Alias;

impl cad_sketch::text::FontProvider for Alias {
    fn families(&self) -> Vec<String> {
        vec!["Api Test Alias".into()]
    }

    fn load(&self, family: &str) -> Option<(std::sync::Arc<[u8]>, u32)> {
        family
            .eq_ignore_ascii_case("api test alias")
            .then(|| (std::sync::Arc::from(epaint_default_fonts::HACK_REGULAR), 0))
    }
}

#[test]
fn an_installed_font_is_chosen_by_family_name() {
    cad_sketch::text::add_font_provider(std::sync::Arc::new(Alias));
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.text",
        json!({"content": "Hello", "corner": [0, 0], "corner2": [60, 15], "height": 10,
               "font": "api test ALIAS"}),
    );
    assert!(r["warnings"].as_array().unwrap().is_empty(), "{r}");
    let t = &texts(&mut s)[0];
    assert_eq!(t["font"], "Api Test Alias");
    assert_eq!(t["font_available"], true);
    let alias = text_area(&mut s);
    let id = r["text"].as_u64().unwrap();
    run(
        &mut s,
        "sketch.text_edit",
        json!({"text": id, "font": "Hack"}),
    );
    assert!(
        (text_area(&mut s) - alias).abs() < 1e-9,
        "the alias is Hack"
    );
}

#[test]
fn copy_and_paste_carry_the_text_with_a_height_parameter_of_its_own() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = frame_text(&mut s, "AB", [0.0, 0.0], [40.0, 15.0]);
    run(&mut s, "select.set", json!({"entities": frame_of(&r)}));
    let c = run(&mut s, "edit.copy", json!({}));
    assert_eq!(c["clipboard"]["texts"], 1, "{c}");
    assert!(c["clipboard"]["text"].as_str().unwrap().contains("1 text"));
    let p = run(&mut s, "edit.paste", json!({"offset": [0, 40]}));
    assert_eq!(p["texts"].as_array().unwrap().len(), 1, "{p}");
    assert_eq!(p["text_parameters"], json!(["TextHeight2"]));
    let t = texts(&mut s);
    assert_eq!(t.len(), 2);
    assert_eq!(t[1]["content"], "AB");
    assert_eq!(t[1]["height_expression"], "TextHeight2");
    assert_eq!(t[1]["height"], 10.0);
    // Its own parameter: changing it changes the copy only.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "TextHeight2", "expression": "6 mm"}),
    );
    let t = texts(&mut s);
    assert_eq!(
        (t[0]["height"].as_f64(), t[1]["height"].as_f64()),
        (Some(10.0), Some(6.0))
    );
    // The copy is bound to the pasted frame, not to the original's.
    assert_ne!(t[0]["frame"], t[1]["frame"]);
    // One undo step takes the paste, text and parameter, back (the one
    // before it takes the value change back).
    run(&mut s, "document.undo", json!({}));
    assert_eq!(texts(&mut s)[1]["height"], 10.0);
    run(&mut s, "document.undo", json!({}));
    assert_eq!(texts(&mut s).len(), 1);
    assert!(!param_text(&mut s).contains("TextHeight2"));
    // Pasting again makes the parameter again.
    let p = run(&mut s, "edit.paste", json!({"offset": [50, 0]}));
    assert_eq!(p["text_parameters"], json!(["TextHeight2"]));
}

#[test]
fn cut_takes_the_text_and_its_parameter_and_paste_brings_them_back() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = frame_text(&mut s, "AB", [0.0, 0.0], [40.0, 15.0]);
    run(&mut s, "select.set", json!({"entities": frame_of(&r)}));
    run(&mut s, "edit.cut", json!({}));
    assert!(texts(&mut s).is_empty());
    assert!(!param_text(&mut s).contains("TextHeight1"));
    run(&mut s, "edit.paste", json!({}));
    assert_eq!(texts(&mut s).len(), 1);
    assert_eq!(texts(&mut s)[0]["height_expression"], "TextHeight1");
    assert!(param_text(&mut s).contains("TextHeight1"));
    // The clip survives its JSON form (into another instance).
    let clip = run(&mut s, "edit.clipboard", json!({"json": true}))["clip"].clone();
    let mut other = Session::new();
    new_sketch(&mut other);
    let p = run(&mut other, "edit.paste", json!({"clip": clip}));
    assert_eq!(p["text_parameters"], json!(["TextHeight1"]));
    assert_eq!(texts(&mut other).len(), 1);
    assert_eq!(texts(&mut other)[0]["content"], "AB");
}

#[test]
fn a_height_driven_by_an_expression_is_copied_as_the_expression() {
    let mut s = Session::new();
    new_sketch(&mut s);
    run(
        &mut s,
        "parameter.set",
        json!({"name": "Size", "expression": "4 mm"}),
    );
    let r = run(
        &mut s,
        "sketch.text",
        json!({"content": "A", "corner": [0, 0], "corner2": [30, 15], "height": "Size * 2"}),
    );
    run(
        &mut s,
        "sketch.move",
        json!({"entities": frame_of(&r), "delta": [0, 30], "copy": true}),
    );
    assert_eq!(texts(&mut s).len(), 2);
    assert_eq!(texts(&mut s)[1]["height"], 8.0);
    // Both follow Size, each through a parameter of its own.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "Size", "expression": "5 mm"}),
    );
    let t = texts(&mut s);
    assert_eq!(
        (t[0]["height"].as_f64(), t[1]["height"].as_f64()),
        (Some(10.0), Some(10.0))
    );
}

#[test]
fn move_copy_mirror_and_patterns_carry_the_text() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = frame_text(&mut s, "AB", [0.0, 0.0], [40.0, 15.0]);
    let frame = frame_of(&r);
    // Move/Copy with Create Copy.
    let m = run(
        &mut s,
        "sketch.move",
        json!({"entities": frame, "delta": [0, 30], "copy": true}),
    );
    assert_eq!(m["copied_texts"].as_array().unwrap().len(), 1, "{m}");
    assert_eq!(m["text_parameters"], json!(["TextHeight2"]));
    assert_eq!(texts(&mut s).len(), 2);
    // Without Create Copy the text moves with its frame and nothing is added.
    run(
        &mut s,
        "sketch.move",
        json!({"entities": frame, "delta": [100, 0]}),
    );
    assert_eq!(texts(&mut s).len(), 2);
    // Rectangular pattern: two more.
    let p = run(
        &mut s,
        "sketch.pattern_rectangular",
        json!({"entities": frame, "count": 3, "spacing": 60, "direction": [0, -1]}),
    );
    assert_eq!(p["copied_texts"].as_array().unwrap().len(), 2, "{p}");
    assert_eq!(texts(&mut s).len(), 4);
    for (i, t) in texts(&mut s).iter().enumerate() {
        assert_eq!(t["height_expression"], format!("TextHeight{}", i + 1));
    }
    // Mirror about a line.
    let axis = run(
        &mut s,
        "sketch.line",
        json!({"start": [-20, -100], "end": [-20, 60]}),
    );
    let axis = axis["entities"][0].as_u64().unwrap();
    let m = run(
        &mut s,
        "sketch.mirror",
        json!({"entities": frame, "axis": axis}),
    );
    assert_eq!(m["copied_texts"].as_array().unwrap().len(), 1, "{m}");
    assert_eq!(texts(&mut s).len(), 5);
}

#[test]
fn a_text_is_picked_as_a_unit_and_delete_takes_it_with_its_frame() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = frame_text(&mut s, "AB", [0.0, 0.0], [40.0, 15.0]);
    let id = r["text"].as_u64().unwrap();
    run(&mut s, "select.set", json!({"texts": [id]}));
    let sel = run(&mut s, "select.get", json!({}));
    assert_eq!(sel["sketch_texts"], json!([id]));
    assert_eq!(sel["sketch_entities"].as_array().unwrap().len(), 4, "{sel}");
    // Once the selection is something else the text is no longer picked.
    run(&mut s, "select.set", json!({"entities": [r["frame"][0]]}));
    assert_eq!(
        run(&mut s, "select.get", json!({}))["sketch_texts"],
        json!([])
    );
    run(&mut s, "select.set", json!({"texts": [id]}));
    let d = run(&mut s, "sketch.delete", json!({}));
    assert_eq!(d["removed_parameters"], json!(["TextHeight1"]));
    assert!(texts(&mut s).is_empty());
    assert!(!param_text(&mut s).contains("TextHeight1"));
    // The frame went too.
    assert_eq!(entity_count(&mut s), 0);
    assert!(execute(&mut s, "select.set", &json!({"texts": [id]})).is_err());
    // One undo step brings the text back.
    run(&mut s, "document.undo", json!({}));
    assert_eq!(texts(&mut s).len(), 1);
    assert!(param_text(&mut s).contains("TextHeight1"));
}

#[test]
fn deleting_a_text_on_a_path_leaves_the_path_and_deleting_the_frame_takes_the_parameter() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.arc",
        json!({"mode": "center_point", "center": [0, 0], "start": [30, 0], "end": [-30, 0]}),
    );
    let arc = r["entities"][0].as_u64().unwrap();
    let before = entity_count(&mut s);
    let r = run(
        &mut s,
        "sketch.text",
        json!({"content": "ARC", "path": arc, "height": 4}),
    );
    let id = r["text"].as_u64().unwrap();
    run(&mut s, "select.set", json!({"texts": [id]}));
    run(&mut s, "sketch.delete", json!({}));
    assert!(texts(&mut s).is_empty());
    assert_eq!(entity_count(&mut s), before, "the arc and its points stay");
    assert!(!param_text(&mut s).contains("TextHeight1"));
    // Deleting the frame lines of a text deletes the text and releases its
    // parameter too.
    let r = frame_text(&mut s, "A", [0.0, 50.0], [20.0, 65.0]);
    assert!(param_text(&mut s).contains("TextHeight1"));
    run(&mut s, "sketch.delete", json!({"entities": frame_of(&r)}));
    assert!(texts(&mut s).is_empty());
    assert!(!param_text(&mut s).contains("TextHeight1"));
    // Copying a text on a path copies the path with it.
    run(
        &mut s,
        "sketch.text",
        json!({"content": "ARC", "path": arc, "height": 4}),
    );
    run(&mut s, "select.set", json!({"entities": [arc]}));
    run(&mut s, "edit.copy", json!({}));
    run(&mut s, "edit.paste", json!({"offset": [0, -80]}));
    assert_eq!(texts(&mut s).len(), 2);
}

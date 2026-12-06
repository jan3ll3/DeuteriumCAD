//! Default names: features `<Tool><n>` (never given twice), bodies
//! `Body<n>` in the order they appear, kept when the timeline changes.

use super::run;
use crate::Session;
use serde_json::{Value, json};

fn name(r: &Value) -> String {
    r["feature"]["name"].as_str().unwrap().to_string()
}

fn body_names(s: &mut Session) -> Vec<String> {
    run(s, "body.list", json!({}))["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn features_and_bodies_get_numbered_names() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
    );
    assert_eq!(name(&r), "Box1");
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let r = run(
        &mut s,
        "model.cylinder",
        json!({"base": [30, 0, 0], "radius": 3, "height": 5}),
    );
    assert_eq!(name(&r), "Cylinder1");
    let cyl = r["feature"]["id"].clone();
    let r = run(
        &mut s,
        "model.pattern_linear",
        json!({"bodies": [b], "direction": [1, 0, 0], "spacing": 15, "count": 2}),
    );
    assert_eq!(name(&r), "RectangularPattern1");
    let r = run(
        &mut s,
        "model.mirror",
        json!({"bodies": [b], "plane": "YZ"}),
    );
    assert_eq!(name(&r), "Mirror1");
    let r = run(
        &mut s,
        "model.move",
        json!({"bodies": [b], "translation": [0, 0, 1]}),
    );
    assert_eq!(name(&r), "Move1");
    assert_eq!(body_names(&mut s), ["Body1", "Body2", "Body3", "Body4"]);
    // Deleting the cylinder keeps the other names; the next cylinder is
    // Cylinder2 and its body Body5, not a name given before.
    run(&mut s, "feature.delete", json!({ "id": cyl }));
    assert_eq!(body_names(&mut s), ["Body1", "Body3", "Body4"]);
    let r = run(
        &mut s,
        "model.cylinder",
        json!({"base": [30, 0, 0], "radius": 3, "height": 5}),
    );
    assert_eq!(name(&r), "Cylinder2");
    assert_eq!(body_names(&mut s).last().unwrap(), "Body5");
    // A renamed body keeps its name.
    run(&mut s, "body.rename", json!({"body": b, "name": "Base"}));
    assert_eq!(body_names(&mut s)[0], "Base");
}

#[test]
fn expressions_take_semicolons_between_arguments() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "parameter.set",
        json!({"name": "a", "expression": "max(2; 3) * 1 mm"}),
    );
    assert_eq!(r["value"], "3 mm", "{r}");
}

//! Split Body and Split Face at an offset from a plane or an angle about
//! a line.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};

fn info(s: &mut Session, body: &str) -> Value {
    let v = run(s, "body.info", json!({"body": body}));
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v
}

fn near(v: &Value, want: f64) {
    let x = v.as_f64().unwrap();
    assert!((x - want).abs() < 1e-6, "{x} vs {want}");
}

/// A 10 mm cube centred on the origin.
fn cube(s: &mut Session) -> String {
    run(
        s,
        "model.box",
        json!({"corner": [-5.0, -5.0, -5.0], "size": [10, 10, 10]}),
    )["feature"]["created"][0]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn split_body_at_an_offset_from_a_plane() {
    let mut s = Session::new();
    let b = cube(&mut s);
    let r = run(
        &mut s,
        "model.split_body",
        json!({"body": b, "plane": "XY", "offset": 2}),
    );
    let other = r["feature"]["created"][0].as_str().unwrap().to_string();
    near(&info(&mut s, &b)["volume"], 300.0);
    near(&info(&mut s, &other)["volume"], 700.0);
    // Edited: the cut moves.
    let id = r["feature"]["id"].clone();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"offset": "-1 mm"}}),
    );
    near(&info(&mut s, &b)["volume"], 600.0);
    // An angle needs a line.
    let e = execute(
        &mut s,
        "feature.edit",
        &json!({"id": id, "changes": {"angle": "30 deg"}}),
    );
    assert!(e.is_err() || run(&mut s, "feature.get", json!({"id": id}))["status"] == "error");
}

#[test]
fn split_body_through_a_line_at_an_angle() {
    let mut s = Session::new();
    let b = cube(&mut s);
    // Through the Z axis at 0°: the XZ plane (normal +y), a half 5 deep.
    let r = run(
        &mut s,
        "model.split_body",
        json!({"body": b, "line": "Z", "angle": "0 deg"}),
    );
    let id = r["feature"]["id"].clone();
    let v = info(&mut s, &b);
    near(&v["volume"], 500.0);
    near(
        &(v["bbox"]["max"][1].as_f64().unwrap() - v["bbox"]["min"][1].as_f64().unwrap()).into(),
        5.0,
    );
    // At 45°: a diagonal cut, each half spans the whole square.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"angle": "45 deg"}}),
    );
    let v = info(&mut s, &b);
    near(&v["volume"], 500.0);
    near(
        &(v["bbox"]["max"][0].as_f64().unwrap() - v["bbox"]["min"][0].as_f64().unwrap()).into(),
        10.0,
    );
    near(
        &(v["bbox"]["max"][1].as_f64().unwrap() - v["bbox"]["min"][1].as_f64().unwrap()).into(),
        10.0,
    );
    // And moved off the line: no longer halves.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"angle": "0 deg", "offset": 2}}),
    );
    near(&info(&mut s, &b)["volume"], 300.0);
}

#[test]
fn split_face_at_an_offset_and_through_a_line() {
    let mut s = Session::new();
    let b = cube(&mut s);
    let faces0 = run(&mut s, "body.faces", json!({"body": b}))["faces"]
        .as_array()
        .unwrap()
        .len();
    let r = run(
        &mut s,
        "model.split_face",
        json!({"body": b, "plane": "XY", "offset": 3}),
    );
    let faces = |s: &mut Session| {
        run(s, "body.faces", json!({"body": b}))["faces"]
            .as_array()
            .unwrap()
            .len()
    };
    // The four sides split at z = 3.
    assert_eq!(faces(&mut s), faces0 + 4);
    near(&info(&mut s, &b)["volume"], 1000.0);
    // Off the cube: nothing to split.
    let id = r["feature"]["id"].clone();
    let e = execute(
        &mut s,
        "feature.edit",
        &json!({"id": id, "changes": {"offset": 8}}),
    );
    let failed = e.is_err() || run(&mut s, "feature.get", json!({"id": id}))["status"] == "error";
    assert!(failed);
    run(&mut s, "document.undo", json!({}));
    // Through the Z axis at 90°: the YZ plane splits top, bottom, front, back.
    let r = run(
        &mut s,
        "model.split_face",
        json!({"body": b, "line": "Z", "angle": "90 deg", "new": true}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    // (The y = ±5 sides are in two pieces from the first split.)
    assert_eq!(faces(&mut s), faces0 + 4 + 6);
}

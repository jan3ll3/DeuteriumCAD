//! `inspect.measure`: distances, angles and single-entity measurements.

use super::run;
use crate::Session;
use serde_json::{Value, json};

fn close(a: &Value, b: f64) -> bool {
    a.as_f64().is_some_and(|a| (a - b).abs() < 1e-6)
}

/// A 10 × 20 × 30 box at the origin, and its faces by outward normal.
fn boxed(s: &mut Session) -> (String, Vec<(String, [f64; 3])>) {
    let r = run(
        s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [10, 20, 30]}),
    );
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let faces = run(s, "body.faces", json!({"body": body}));
    let faces = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            let n = |i: usize| f["normal"][i].as_f64().unwrap();
            (
                format!("{body}/{}", f["name"].as_str().unwrap()),
                [n(0), n(1), n(2)],
            )
        })
        .collect();
    (body, faces)
}

fn face(faces: &[(String, [f64; 3])], n: [f64; 3]) -> String {
    faces
        .iter()
        .find(|(_, m)| (0..3).all(|i| (m[i] - n[i]).abs() < 1e-9))
        .unwrap()
        .0
        .clone()
}

#[test]
fn faces_of_a_box_measure_their_gap_angle_and_area() {
    let mut s = Session::new();
    let (body, faces) = boxed(&mut s);
    let (top, bottom) = (
        face(&faces, [0.0, 0.0, 1.0]),
        face(&faces, [0.0, 0.0, -1.0]),
    );
    let side = face(&faces, [1.0, 0.0, 0.0]);
    let r = run(
        &mut s,
        "inspect.measure",
        json!({"a": {"face": top}, "b": {"face": bottom}}),
    );
    assert!(close(&r["distance"], 30.0), "{r}");
    assert!(close(&r["angle"], 0.0), "{r}");
    assert!(close(&r["delta"][2], -30.0), "{r}");
    assert_eq!(r["a"]["kind"], "planar face");
    assert!(close(&r["a"]["area"], 200.0), "{r}");
    assert!(close(&r["a"]["loop_length"], 60.0), "{r}");
    // Adjacent faces touch, at a right angle.
    let r = run(
        &mut s,
        "inspect.measure",
        json!({"a": {"face": top}, "b": {"face": side}}),
    );
    assert!(
        close(&r["distance"], 0.0) && close(&r["angle"], 90.0),
        "{r}"
    );
    // A point to the body, and the body on its own.
    let r = run(
        &mut s,
        "inspect.measure",
        json!({"a": {"point": [5, 10, 40]}, "b": {"body": body}}),
    );
    assert!(close(&r["distance"], 10.0), "{r}");
    assert!(close(&r["b"]["volume"], 6000.0), "{r}");
    assert!(close(&r["b"]["area"], 2200.0), "{r}");
    // One selection: only its own measurements.
    let r = run(&mut s, "inspect.measure", json!({"a": {"face": side}}));
    assert!(
        r.get("distance").is_none() && close(&r["a"]["area"], 600.0),
        "{r}"
    );
}

#[test]
fn edges_and_vertices_of_a_cylinder() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.cylinder",
        json!({"base": [0, 0, 0], "radius": 4, "height": 20}),
    );
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let edges = run(&mut s, "body.edges", json!({"body": body}));
    let circles: Vec<String> = edges["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["curve"] == "circle")
        .map(|e| format!("{body}/{}", e["name"].as_str().unwrap()))
        .collect();
    assert_eq!(circles.len(), 2);
    let r = run(
        &mut s,
        "inspect.measure",
        json!({"a": {"edge": circles[0]}, "b": {"edge": circles[1]}}),
    );
    assert_eq!(r["a"]["kind"], "circular edge");
    assert!(
        close(&r["a"]["radius"], 4.0) && close(&r["a"]["diameter"], 8.0),
        "{r}"
    );
    assert!((r["a"]["length"].as_f64().unwrap() - 8.0 * std::f64::consts::PI).abs() < 1e-6);
    assert!(close(&r["center_distance"], 20.0), "{r}");
    assert!(
        close(&r["max_distance"], 28.0) && close(&r["min_distance"], 12.0),
        "{r}"
    );
    assert!((r["distance"].as_f64().unwrap() - 20.0).abs() < 1e-3, "{r}");
    // The cylindrical face reports its radius.
    let faces = run(&mut s, "body.faces", json!({"body": body}));
    let curved = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["surface"] == "Cylinder")
        .map(|f| format!("{body}/{}", f["name"].as_str().unwrap()))
        .expect("the curved face");
    let r = run(&mut s, "inspect.measure", json!({"a": {"face": curved}}));
    assert_eq!(r["a"]["kind"], "cylindrical face");
    assert!(close(&r["a"]["radius"], 4.0), "{r}");
    // A point outside the cylinder: to the curved face, within the
    // tessellation's micrometre.
    let r = run(
        &mut s,
        "inspect.measure",
        json!({"a": {"face": curved}, "b": {"point": [10, 0, 10]}}),
    );
    assert!((r["distance"].as_f64().unwrap() - 6.0).abs() < 1e-3, "{r}");
}

#[test]
fn sketch_entities_measure_in_model_space() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({"plane": "XZ"}));
    let l = run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [30, 40]}),
    )["entities"][0]
        .clone();
    let c = run(
        &mut s,
        "sketch.circle",
        json!({"center": [100, 0], "radius": 5}),
    )["entities"][0]
        .clone();
    let p = run(&mut s, "sketch.point", json!({"at": [0, 40]}))["entities"][0].clone();
    let r = run(
        &mut s,
        "inspect.measure",
        json!({"a": {"entity": l}, "b": {"entity": p}}),
    );
    assert_eq!(r["a"]["kind"], "line");
    assert!(close(&r["a"]["length"], 50.0), "{r}");
    // The point (0, 40) is 24 from the line 3x - 4y... |4*0 - 3*40| / 5.
    assert!(close(&r["distance"], 24.0), "{r}");
    let r = run(&mut s, "inspect.measure", json!({"a": {"entity": c}}));
    assert_eq!(r["a"]["kind"], "circle");
    assert!(
        close(&r["a"]["radius"], 5.0) && close(&r["a"]["diameter"], 10.0),
        "{r}"
    );
    // On the XZ plane the sketch's y is model z (or -z): the centre is in
    // the plane y = 0.
    assert!(close(&r["a"]["center"][1], 0.0), "{r}");
    // A sketch line and a sketch line at an angle.
    let l2 = run(
        &mut s,
        "sketch.line",
        json!({"start": [50, 0], "end": [80, 0]}),
    )["entities"][0]
        .clone();
    let r = run(
        &mut s,
        "inspect.measure",
        json!({"a": {"entity": l}, "b": {"entity": l2}}),
    );
    let want = (40.0f64 / 30.0).atan().to_degrees();
    assert!((r["angle"].as_f64().unwrap() - want).abs() < 1e-6, "{r}");
    // Bad selections say why.
    let err = crate::execute(&mut s, "inspect.measure", &json!({"a": {"nothing": 1}})).unwrap_err();
    assert!(err.to_string().contains("selection"), "{err}");
}

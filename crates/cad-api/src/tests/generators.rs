//! Primitives and mechanical generators through the commands: parametric
//! features whose expressions regenerate.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};
use std::f64::consts::PI;

fn body_of(r: &Value) -> String {
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

fn volume(s: &mut Session, b: &str) -> f64 {
    let v = run(s, "body.info", json!({"body": b}));
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v["volume"].as_f64().unwrap()
}

/// Relative difference. The session measures volumes on its display
/// tessellation (15° segments), which runs about 1% small on round bodies
/// of a few millimetres; `cad-model`'s tests check the exact geometry.
fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b
}

#[test]
fn gear_regenerates_when_its_teeth_change() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "generate.spur_gear",
        json!({"module": 1.5, "teeth": 24, "thickness": 6, "bore": 8}),
    );
    assert_eq!(r["feature"]["name"], "SpurGear1");
    let b = body_of(&r);
    let v1 = volume(&mut s, &b);
    let id = r["feature"]["id"].as_u64().unwrap();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"teeth": 36}}),
    );
    let v2 = volume(&mut s, &b);
    // Pitch radius 18 → 27: the gear grows by about (27/18)².
    assert!(rel(v2 / v1, 2.25) < 0.1, "{v1} → {v2}");
    // Teeth from a parameter.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "z", "expression": "30"}),
    );
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"teeth": "z"}}),
    );
    let v3 = volume(&mut s, &b);
    assert!(v3 > v1 && v3 < v2);
}

#[test]
fn fasteners_by_iso_size() {
    let mut s = Session::new();
    let r = run(&mut s, "generate.bolt", json!({"size": "M6", "length": 30}));
    assert_eq!(r["feature"]["name"], "Bolt1");
    let b = body_of(&r);
    let hex = 3f64.sqrt() / 2.0 * 100.0;
    let want = hex * 4.0 + PI * 9.0 * 30.0;
    assert!(rel(volume(&mut s, &b), want) < 1.5e-2);
    let id = r["feature"]["id"].as_u64().unwrap();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"size": "M10", "length": 40}}),
    );
    let hex = 3f64.sqrt() / 2.0 * 256.0;
    let want = hex * 6.4 + PI * 25.0 * 40.0;
    assert!(rel(volume(&mut s, &b), want) < 1.5e-2);
    assert!(execute(&mut s, "generate.nut", &json!({"size": "M7"})).is_err());
    let n = run(&mut s, "generate.nut", json!({"size": "M10"}));
    assert_eq!(n["feature"]["name"], "Nut1");
    let w = run(&mut s, "generate.washer", json!({"size": "M10"}));
    let want = PI / 4.0 * (400.0 - 10.5 * 10.5) * 2.0;
    let wb = body_of(&w);
    assert!(rel(volume(&mut s, &wb), want) < 1.5e-2);
}

#[test]
fn sphere_torus_and_coil_primitives() {
    let mut s = Session::new();
    let r = run(&mut s, "model.sphere", json!({"radius": 4}));
    let b = body_of(&r);
    assert!(rel(volume(&mut s, &b), 4.0 / 3.0 * PI * 64.0) < 2.5e-2);
    let r = run(&mut s, "model.torus", json!({"major": 10, "minor": 2}));
    let b = body_of(&r);
    assert!(rel(volume(&mut s, &b), 2.0 * PI * PI * 40.0) < 2.5e-2);
    let r = run(
        &mut s,
        "model.coil",
        json!({"diameter": 16, "pitch": 4, "turns": 2, "section": 1.5}),
    );
    assert_eq!(r["feature"]["name"], "Coil1");
    let b = body_of(&r);
    let length = 2.0 * ((16.0 * PI).powi(2) + 16.0).sqrt();
    assert!(rel(volume(&mut s, &b), PI * 0.5625 * length) < 2.5e-2);
}

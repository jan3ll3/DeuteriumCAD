//! Deformations through the commands.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};

fn vol(s: &mut Session, b: &str) -> f64 {
    let v = run(s, "body.info", json!({"body": b}));
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v["volume"].as_f64().unwrap()
}

fn bar(s: &mut Session) -> String {
    let r = run(
        s,
        "model.box",
        json!({"corner": [-5.0, -5.0, 0.0], "size": [10, 10, 40]}),
    );
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

#[test]
fn twist_taper_and_edit() {
    let mut s = Session::new();
    let b = bar(&mut s);
    let r = run(
        &mut s,
        "model.deform",
        json!({"bodies": [b], "type": "twist", "angle": 90}),
    );
    assert_eq!(r["feature"]["name"], "Twist1");
    assert!((vol(&mut s, &b) - 4000.0).abs() / 4000.0 < 5e-3);
    // The deformed body keeps its id; editing regenerates it.
    let id = r["feature"]["id"].as_u64().unwrap();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"angle": "180 deg"}}),
    );
    assert!((vol(&mut s, &b) - 4000.0).abs() / 4000.0 < 5e-3);
    let r = run(
        &mut s,
        "model.deform",
        json!({"bodies": [b], "type": "taper", "scale": 0.5}),
    );
    assert_eq!(r["feature"]["name"], "Taper1");
    let frustum = 40.0 / 3.0 * (100.0 + 25.0 + 50.0);
    assert!((vol(&mut s, &b) - frustum).abs() / frustum < 5e-3);
    assert!(
        execute(
            &mut s,
            "model.deform",
            &json!({"bodies": [b], "type": "melt"})
        )
        .is_err()
    );
}

#[test]
fn lattice_points_move_by_command() {
    let mut s = Session::new();
    let b = bar(&mut s);
    let r = run(
        &mut s,
        "model.lattice",
        json!({"bodies": [b], "divisions": [1, 1, 2], "margin": 0}),
    );
    let id = r["feature"]["id"].as_u64().unwrap();
    assert_eq!(r["lattice"]["divisions"], json!([1, 1, 2]));
    assert!((vol(&mut s, &b) - 4000.0).abs() / 4000.0 < 1e-3);
    // Spread the top four control points: the top grows.
    let moves: Vec<Value> = [[0, 0], [1, 0], [0, 1], [1, 1]]
        .iter()
        .map(|[i, j]| {
            let (dx, dy) = (
                if *i == 0 { -5.0 } else { 5.0 },
                if *j == 0 { -5.0 } else { 5.0 },
            );
            json!({"index": [i, j, 2], "offset": [dx, dy, 0.0]})
        })
        .collect();
    run(
        &mut s,
        "model.lattice_move",
        json!({"feature": id, "moves": moves}),
    );
    let v = vol(&mut s, &b);
    assert!(v > 6000.0, "{v}");
    assert!(
        execute(
            &mut s,
            "model.lattice_move",
            &json!({"feature": id, "moves": [{"index": [3, 0, 0], "offset": [1, 0, 0]}]})
        )
        .is_err()
    );
}

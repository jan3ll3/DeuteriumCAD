//! Configurations, sensors and feature dependencies through the commands.

use super::run;
use crate::{Session, execute};
use serde_json::json;

fn volume(s: &mut Session, body: &str) -> f64 {
    run(s, "body.info", json!({"body": body}))["volume"]
        .as_f64()
        .unwrap()
}

#[test]
fn configurations_switch_parameters_and_suppression() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "10 mm"}),
    );
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": ["w", "10", "10"]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let r2 = run(
        &mut s,
        "model.box",
        json!({"corner": [50.0, 0.0, 0.0], "size": [5, 5, 5]}),
    );
    let extra = r2["feature"]["id"].clone();
    run(&mut s, "config.create", json!({"name": "Small"}));
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "30 mm"}),
    );
    run(
        &mut s,
        "feature.suppress",
        json!({"id": extra, "suppressed": true}),
    );
    run(&mut s, "config.create", json!({"name": "Large"}));
    run(&mut s, "config.activate", json!({"name": "Small"}));
    assert!((volume(&mut s, &b) - 1000.0).abs() < 1e-6);
    assert_eq!(
        run(&mut s, "body.list", json!({}))["bodies"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let r = run(&mut s, "config.activate", json!({"name": "Large"}));
    assert_eq!(r["active"], "Large");
    assert!((volume(&mut s, &b) - 3000.0).abs() < 1e-6);
    assert_eq!(
        run(&mut s, "body.list", json!({}))["bodies"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // The table, and a new row from CSV.
    let csv = run(&mut s, "config.table", json!({}))["csv"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(csv.starts_with("name,w,suppressed\n"), "{csv}");
    assert!(csv.contains("Large,30 mm,"), "{csv}");
    run(
        &mut s,
        "config.import",
        json!({"csv": "name,w,suppressed\nMid,20 mm,\n"}),
    );
    run(&mut s, "config.activate", json!({"name": "Mid"}));
    assert!((volume(&mut s, &b) - 2000.0).abs() < 1e-6);
    assert!(execute(&mut s, "config.import", &json!({"csv": "name,nope\nX,1\n"})).is_err());
    run(
        &mut s,
        "config.set",
        json!({"name": "Mid", "parameter": "w", "expression": "25 mm"}),
    );
    run(&mut s, "config.activate", json!({"name": "Mid"}));
    assert!((volume(&mut s, &b) - 2500.0).abs() < 1e-6);
    // Every configuration exported, the design left as it was.
    let dir = std::env::temp_dir().join(format!("deuteriumcad-configs-{}", std::process::id()));
    let r = run(
        &mut s,
        "config.export",
        json!({"directory": dir.display().to_string(), "format": "stl"}),
    );
    assert_eq!(r["files"].as_array().unwrap().len(), 3, "{r}");
    assert!((volume(&mut s, &b) - 2500.0).abs() < 1e-6);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn sensors_watch_mass_and_distance() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "10 mm"}),
    );
    let a = run(
        &mut s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": ["w", "10", "10"]}),
    )["feature"]["created"][0]
        .as_str()
        .unwrap()
        .to_string();
    let b = run(
        &mut s,
        "model.box",
        json!({"corner": [30.0, 0.0, 0.0], "size": [10, 10, 10]}),
    )["feature"]["created"][0]
        .as_str()
        .unwrap()
        .to_string();
    run(
        &mut s,
        "sensor.add",
        json!({"quantity": "volume", "bodies": [a], "max": 1500}),
    );
    run(
        &mut s,
        "sensor.add",
        json!({"quantity": "distance", "bodies": [a, b], "min": 5}),
    );
    let l = run(&mut s, "sensor.list", json!({}));
    let sensors = l["sensors"].as_array().unwrap();
    assert_eq!(sensors[0]["name"], "Volume1");
    assert_eq!(sensors[0]["alert"], false);
    assert!(
        (sensors[1]["value"].as_f64().unwrap() - 20.0).abs() < 1e-6,
        "{l}"
    );
    // Wider: too much volume and too close.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "28 mm"}),
    );
    let l = run(&mut s, "sensor.list", json!({}));
    assert_eq!(l["sensors"][0]["alert"], true, "{l}");
    assert_eq!(l["sensors"][1]["alert"], true, "{l}");
    run(&mut s, "sensor.delete", json!({"name": "Volume1"}));
    assert_eq!(
        run(&mut s, "sensor.list", json!({}))["sensors"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn dependencies_name_parents_and_children() {
    let mut s = Session::new();
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0.0, 0.0], "corner2": [10.0, 10.0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let ex = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sk, "distance": 5}),
    );
    let ex_id = ex["feature"]["id"].as_u64().unwrap();
    let body = ex["feature"]["created"][0].as_str().unwrap().to_string();
    let edges = run(&mut s, "body.edges", json!({"body": body}));
    let e = format!("{body}/{}", edges["edges"][0]["name"].as_str().unwrap());
    let f = run(&mut s, "model.fillet", json!({"edges": [e], "radius": 1}));
    let f_id = f["feature"]["id"].as_u64().unwrap();
    let d = run(&mut s, "feature.dependencies", json!({"id": f_id}));
    assert_eq!(d["parents"][0]["id"], json!(ex_id), "{d}");
    assert_eq!(d["parents"][0]["why"], "made a body it uses");
    let d = run(&mut s, "feature.dependencies", json!({"id": sk}));
    let children: Vec<u64> = d["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_u64().unwrap())
        .collect();
    assert_eq!(children, vec![ex_id], "{d}");
}

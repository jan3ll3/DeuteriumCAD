//! Advanced patterns and procedural shapes through the commands.

use super::run;
use crate::Session;
use serde_json::{Value, json};

fn cube(s: &mut Session) -> String {
    let r = run(
        s,
        "model.box",
        json!({"corner": [-2.0, -2.0, -2.0], "size": [4, 4, 4]}),
    );
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

fn centre(s: &mut Session, b: &str) -> [f64; 3] {
    let v = run(s, "body.info", json!({"body": b}));
    let c: Vec<f64> = v["centroid"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect();
    [c[0], c[1], c[2]]
}

fn created(r: &Value) -> Vec<String> {
    r["feature"]["created"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn pattern_along_a_path_spreads_copies_end_to_end() {
    let mut s = Session::new();
    let b = cube(&mut s);
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "sketch.arc",
        json!({"center": [30.0, 0.0], "start": [0.0, 0.0], "end": [60.0, 0.0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(
        &mut s,
        "model.pattern_path",
        json!({"bodies": [b], "path": sk, "count": 3}),
    );
    let copies = created(&r);
    assert_eq!(copies.len(), 2);
    // The middle copy sits at the top of the half circle, the last at its end.
    let mid = centre(&mut s, &copies[0]);
    let last = centre(&mut s, &copies[1]);
    assert!(
        (mid[0] - 30.0).abs() < 1e-6 && (mid[1].abs() - 30.0).abs() < 1e-6,
        "{mid:?}"
    );
    assert!(
        (last[0] - 60.0).abs() < 1e-6 && last[1].abs() < 1e-6,
        "{last:?}"
    );
    // With spacing instead.
    let id = r["feature"]["id"].as_u64().unwrap();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"spacing": "10", "count": "4"}}),
    );
    let n = s
        .document
        .result(cad_doc::FeatureId(id as u32))
        .unwrap()
        .created
        .len();
    assert_eq!(n, 3);
}

#[test]
fn variable_pattern_places_copies_by_expression() {
    let mut s = Session::new();
    let b = cube(&mut s);
    // A spiral staircase: up 10 and round 90° per step, growing.
    let r = run(
        &mut s,
        "model.pattern_variable",
        json!({"bodies": [b], "count": "4", "translation": ["0", "0", "i*10"],
               "axis_origin": [20.0, 0.0, 0.0], "angle": "i*90", "scale": "1 + i/n"}),
    );
    let copies = created(&r);
    assert_eq!(copies.len(), 3);
    // Copy 1: the cube at the origin scaled 1.25 about (20, 0, 0) (to
    // x = -5), turned 90° about it (to y = -25) and raised 10.
    let c1 = centre(&mut s, &copies[0]);
    assert!(
        (c1[0] - 20.0).abs() < 1e-6 && (c1[1] + 25.0).abs() < 1e-6 && (c1[2] - 10.0).abs() < 1e-6,
        "{c1:?}"
    );
    // Copy 3 is scaled by 1.75: volume 64·1.75³.
    let v = run(&mut s, "body.info", json!({"body": copies[2]}))["volume"]
        .as_f64()
        .unwrap();
    assert!((v - 64.0 * 1.75f64.powi(3)).abs() < 1e-6, "{v}");
}

#[test]
fn a_gyroid_infill_is_a_closed_mesh_inside_the_body() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [20, 20, 20]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let l = run(
        &mut s,
        "generate.lattice",
        json!({"body": b, "cell": 10, "thickness": 1.5, "resolution": 48}),
    );
    let mesh = created(&l)[0].clone();
    let v = run(&mut s, "body.info", json!({"body": mesh}));
    assert_eq!(v["kind"], "mesh");
    assert_eq!(v["closed"], true);
    let share = v["volume"].as_f64().unwrap() / 8000.0;
    assert!(share > 0.25 && share < 0.65, "{share}");
}

#[test]
fn a_knurled_box_is_closed_and_bulges() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [10, 10, 10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let t = run(
        &mut s,
        "generate.texture",
        json!({"body": b, "pattern": "knurl", "period": 2, "depth": 0.4}),
    );
    let mesh = created(&t)[0].clone();
    let v = run(&mut s, "body.info", json!({"body": mesh}));
    assert_eq!(v["closed"], true, "{v}");
    let vol = v["volume"].as_f64().unwrap();
    // Raised pyramids add up to the depth over the whole surface.
    assert!(vol > 1000.0 && vol < 1000.0 + 600.0 * 0.4, "{vol}");
    // Only the top: the bottom stays flat at z = 0.
    let faces = run(&mut s, "body.faces", json!({"body": b}));
    let top = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| (f["normal"][2].as_f64().unwrap() - 1.0).abs() < 1e-9)
        .unwrap()["name"]
        .as_str()
        .unwrap()
        .to_string();
    let t = run(
        &mut s,
        "generate.texture",
        json!({"body": b, "pattern": "voronoi", "period": 3, "depth": 0.5, "faces": [format!("{b}/{top}")]}),
    );
    let only = created(&t)[0].clone();
    let v = run(&mut s, "body.info", json!({"body": only}));
    assert!(v["bbox"]["min"][2].as_f64().unwrap() > -1e-6, "{v}");
    assert!(v["bbox"]["max"][2].as_f64().unwrap() > 10.1, "{v}");
    assert!(v["bbox"]["max"][0].as_f64().unwrap() < 10.0 + 1e-6, "{v}");
}

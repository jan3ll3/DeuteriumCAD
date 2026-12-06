//! FORM through the commands: primitives, edits, symmetry, freezing.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};

fn info(s: &mut Session) -> Value {
    run(s, "form.info", json!({}))
}

fn body_of(r: &Value) -> String {
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

fn props(s: &mut Session, body: &str) -> Value {
    let v = run(s, "body.info", json!({"body": body}));
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v
}

/// The cage vertices with coordinate `axis` above `at`.
fn verts_above(cage: &Value, axis: usize, at: f64) -> Vec<u64> {
    cage["vertices"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(_, p)| p[axis].as_f64().unwrap() > at)
        .map(|(i, _)| i as u64)
        .collect()
}

#[test]
fn a_form_box_is_a_smooth_solid_that_edits_move() {
    let mut s = Session::new();
    let r = run(&mut s, "form.box", json!({"size": [20, 20, 20]}));
    assert_eq!(r["feature"]["name"], "Form1", "{r}");
    let b = body_of(&r);
    let v0 = props(&mut s, &b)["volume"].as_f64().unwrap();
    assert!(v0 > 1000.0 && v0 < 8000.0, "{v0}");
    let cage = info(&mut s)["bodies"][0].clone();
    assert_eq!(cage["vertices"].as_array().unwrap().len(), 26);
    assert_eq!(cage["faces"].as_array().unwrap().len(), 24);
    assert_eq!(cage["closed"], true);
    // Pull the top up: more volume; undo puts it back.
    let top = verts_above(&cage, 2, 9.0);
    assert_eq!(top.len(), 9);
    run(
        &mut s,
        "form.edit",
        json!({"vertices": top, "translate": [0, 0, 10]}),
    );
    let v1 = props(&mut s, &b)["volume"].as_f64().unwrap();
    assert!(v1 > v0 * 1.3, "{v1} vs {v0}");
    run(&mut s, "document.undo", json!({}));
    let v2 = props(&mut s, &b)["volume"].as_f64().unwrap();
    assert!((v2 - v0).abs() < 1e-6);
    // A second primitive goes into the same form.
    let r = run(
        &mut s,
        "form.sphere",
        json!({"center": [50, 0, 0], "diameter": 10}),
    );
    assert_eq!(r["feature"]["name"], "Form1");
    assert_eq!(info(&mut s)["bodies"].as_array().unwrap().len(), 2);
}

#[test]
fn a_plane_thickens_into_a_solid_and_edges_loop_and_crease() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "form.plane",
        json!({"length": 30, "width": 20, "faces_x": 3, "faces_y": 2}),
    );
    let b = body_of(&r);
    let v = props(&mut s, &b);
    assert_eq!(v["body_type"], "surface", "{v}");
    assert!((v["area"].as_f64().unwrap() - 600.0).abs() < 1e-6);
    let cage = info(&mut s)["bodies"][0].clone();
    let f0 = cage["faces"][0].as_array().unwrap().clone();
    let edge = json!([[f0[0], f0[1]]]);
    run(
        &mut s,
        "form.insert_edge",
        json!({"edges": edge, "position": 0.3}),
    );
    // Beside the edge: the row of three faces next to it is split.
    assert_eq!(
        info(&mut s)["bodies"][0]["faces"].as_array().unwrap().len(),
        9
    );
    run(&mut s, "form.crease", json!({"edges": edge}));
    assert_eq!(
        info(&mut s)["bodies"][0]["creases"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    run(&mut s, "form.uncrease", json!({"edges": edge}));
    run(&mut s, "form.thicken", json!({"thickness": 2}));
    let v = props(&mut s, &b);
    assert_eq!(v["body_type"], "solid", "{v}");
    run(&mut s, "form.subdivide", json!({}));
    // 9 faces each side and 12 around the rim, each split in four.
    assert_eq!(
        info(&mut s)["bodies"][0]["faces"].as_array().unwrap().len(),
        4 * (9 * 2 + 12)
    );
}

#[test]
fn delete_and_fill_a_hole_and_freeze_vertices() {
    let mut s = Session::new();
    let r = run(&mut s, "form.box", json!({"size": [20, 20, 20]}));
    let b = body_of(&r);
    let cage = info(&mut s)["bodies"][0].clone();
    let faces = cage["faces"].as_array().unwrap();
    let verts = cage["vertices"].as_array().unwrap();
    let top: Vec<usize> = (0..faces.len())
        .filter(|f| {
            faces[*f]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| verts[v.as_u64().unwrap() as usize][2].as_f64().unwrap() > 9.0)
        })
        .collect();
    run(&mut s, "form.delete", json!({"faces": top}));
    assert_eq!(props(&mut s, &b)["body_type"], "surface");
    run(&mut s, "form.fill_hole", json!({}));
    assert_eq!(props(&mut s, &b)["body_type"], "solid");
    // Frozen vertices do not move.
    let cage = info(&mut s)["bodies"][0].clone();
    let top = verts_above(&cage, 2, 9.0);
    run(&mut s, "form.freeze", json!({"vertices": [top[0]]}));
    let r = run(
        &mut s,
        "form.edit",
        json!({"vertices": top, "translate": [0, 0, 5]}),
    );
    assert!(r["note"].as_str().unwrap_or("").contains("frozen"), "{r}");
    let after = info(&mut s)["bodies"][0].clone();
    assert_eq!(
        after["vertices"][top[0] as usize],
        cage["vertices"][top[0] as usize]
    );
    assert_ne!(
        after["vertices"][top[1] as usize],
        cage["vertices"][top[1] as usize]
    );
}

#[test]
fn mirror_symmetry_moves_the_partner() {
    let mut s = Session::new();
    run(&mut s, "form.box", json!({"size": [20, 20, 20]}));
    run(&mut s, "form.mirror_internal", json!({"plane": "YZ"}));
    let cage = info(&mut s)["bodies"][0].clone();
    assert!(cage["symmetry"]["Mirror"].is_object(), "{cage}");
    let verts = cage["vertices"].as_array().unwrap();
    let pos = |i: usize| -> [f64; 3] { [0, 1, 2].map(|k| verts[i][k].as_f64().unwrap()) };
    let v = (0..verts.len())
        .find(|i| pos(*i)[0] > 9.0 && pos(*i)[1] > 9.0 && pos(*i)[2] > 9.0)
        .unwrap();
    let partner = (0..verts.len())
        .find(|i| pos(*i)[0] < -9.0 && pos(*i)[1] > 9.0 && pos(*i)[2] > 9.0)
        .unwrap();
    run(
        &mut s,
        "form.edit",
        json!({"vertices": [v], "translate": [3, 0, 0]}),
    );
    let after = info(&mut s)["bodies"][0]["vertices"].clone();
    assert!(
        (after[partner][0].as_f64().unwrap() + 13.0).abs() < 1e-9,
        "{after}"
    );
    run(&mut s, "form.clear_symmetry", json!({}));
    assert!(info(&mut s)["bodies"][0]["symmetry"].is_null());
}

#[test]
fn forms_from_sketch_curves() {
    let mut s = Session::new();
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.line",
        json!({"start": [0.0, 0.0], "end": [20.0, 0.0]}),
    );
    run(
        &mut s,
        "sketch.line",
        json!({"start": [20.0, 0.0], "end": [20.0, 10.0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(
        &mut s,
        "form.extrude",
        json!({"sketch": sk, "distance": 5, "faces": 6}),
    );
    let b = body_of(&r);
    assert_eq!(props(&mut s, &b)["body_type"], "surface");
    let r = run(
        &mut s,
        "form.pipe",
        json!({"sketch": sk, "diameter": 4, "new": true}),
    );
    assert_eq!(r["feature"]["name"], "Form2");
    assert!(execute(&mut s, "form.loft", &json!({"sections": [sk]})).is_err());
}

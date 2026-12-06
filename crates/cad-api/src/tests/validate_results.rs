//! Every feature checks the bodies it makes (`cad_doc::BodyCheck`): its
//! result says whether they are valid and what is wrong, and a plainly
//! wrong result fails the feature with the reason, leaving the bodies as
//! they were.

use super::*;

fn volume(s: &mut Session, body: &Value) -> f64 {
    run(s, "body.info", json!({"body": body}))["volume"]
        .as_f64()
        .unwrap()
}

#[test]
fn feature_results_say_whether_their_bodies_are_valid() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
    );
    let f = &r["feature"];
    assert_eq!(f["status"], "ok", "{r}");
    assert_eq!(f["valid"], true, "{r}");
    let c = &f["checks"][0];
    assert_eq!(c["body"], f["created"][0], "{r}");
    assert_eq!(c["name"], "Body1", "{r}");
    assert_eq!(c["valid"], true, "{r}");
    assert_eq!(c["solid"], true, "{r}");
    assert_eq!(c["problems"], json!([]), "{r}");
    assert!((c["volume"].as_f64().unwrap() - 1000.0).abs() < 1e-6, "{r}");
    let body = f["created"][0].clone();
    // A cut is checked against the body before it.
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.circle",
        json!({"sketch": sk, "center": [5, 5], "radius": 2}),
    );
    let r = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sk, "distance": 10, "operation": "cut"}),
    );
    let f = &r["feature"];
    assert_eq!(f["status"], "ok", "{r}");
    assert_eq!(f["valid"], true, "{r}");
    assert_eq!(f["checks"][0]["body"], body, "{r}");
    // (Measured on the tessellation: the hole's polygon is a little
    // smaller than its circle.)
    let hole = std::f64::consts::PI * 4.0 * 10.0;
    let v = f["checks"][0]["volume"].as_f64().unwrap();
    assert!((v - (1000.0 - hole)).abs() < 0.02 * hole, "{v}");
    // Features that make no bodies have no checks.
    let info = run(&mut s, "feature.get", json!({"id": sk}));
    assert!(info.get("valid").is_none(), "{info}");
    assert!(info.get("checks").is_none(), "{info}");
}

#[test]
fn a_split_that_leaves_a_piece_empty_fails_and_keeps_the_body() {
    let mut s = Session::new();
    // An L whose box has an empty corner, and a plane across that corner
    // only: it cuts the box, not the body.
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.polyline",
        json!({"sketch": sk, "points": [[0, 0], [10, 0], [10, 2], [2, 2], [2, 10], [0, 10]], "closed": true}),
    );
    let r = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sk, "distance": 1}),
    );
    let body = r["feature"]["created"][0].clone();
    let before = volume(&mut s, &body);
    assert!((before - 36.0).abs() < 1e-6, "{before}");
    let plane = run(
        &mut s,
        "model.plane_three_points",
        json!({"points": [[15, 0, 0], [0, 15, 0], [15, 0, 1]]}),
    )["feature"]["id"]
        .clone();
    let e = execute(
        &mut s,
        "model.split_body",
        &json!({"body": body, "plane": plane}),
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("failed"), "{e}");
    assert!(e.contains("empty") || e.contains("does not cut"), "{e}");
    // Nothing changed: one body, its volume, and the failed feature stays
    // in the timeline with its reason.
    assert_eq!(s.document.bodies().len(), 1);
    assert!((volume(&mut s, &body) - before).abs() < 1e-9);
    let d = run(&mut s, "document.info", json!({}));
    let split = d["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["kind"] == "Split Body")
        .cloned()
        .unwrap();
    assert_eq!(split["status"], "error", "{split}");
    assert!(
        split["messages"][0]
            .as_str()
            .is_some_and(|m| m.contains("empty") || m.contains("does not cut")),
        "{split}"
    );
}

//! SOLID > MODIFY: Scale and Split Body.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};

fn info(s: &mut Session, b: &str) -> Value {
    let v = run(s, "body.info", json!({ "body": b }));
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v
}

#[test]
fn scale_in_place_and_edit_the_factor() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let r = run(&mut s, "model.scale", json!({"bodies": [b], "factor": 2}));
    assert_eq!(r["feature"]["name"], "Scale1", "{r}");
    let v = info(&mut s, &b);
    assert!((v["volume"].as_f64().unwrap() - 8000.0).abs() < 1e-6, "{v}");
    // About the middle: the box grows around (5, 5, 5).
    assert_eq!(v["bbox"]["min"], json!([-5.0, -5.0, -5.0]), "{v}");
    let id = r["feature"]["id"].clone();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"factor": "0.5"}}),
    );
    let v = info(&mut s, &b);
    assert!((v["volume"].as_f64().unwrap() - 125.0).abs() < 1e-6, "{v}");
    assert!(
        execute(
            &mut s,
            "feature.edit",
            &json!({"id": id, "changes": {"factor": "-1"}})
        )
        .is_err()
            || s.document
                .status(cad_doc::FeatureId(id.as_u64().unwrap() as u32))
                == cad_doc::FeatureStatus::Error
    );
}

#[test]
fn split_body_by_a_plane_and_move_the_plane() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [20, 10, 10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let plane = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "YZ", "distance": 5}),
    )["feature"]["id"]
        .clone();
    let r = run(
        &mut s,
        "model.split_body",
        json!({"body": b, "plane": plane}),
    );
    assert_eq!(r["feature"]["name"], "SplitBody1", "{r}");
    let other = r["feature"]["created"][0].as_str().unwrap().to_string();
    let (va, vb) = (
        info(&mut s, &b)["volume"].as_f64().unwrap(),
        info(&mut s, &other)["volume"].as_f64().unwrap(),
    );
    assert!(
        (va - 1500.0).abs() < 1e-6 && (vb - 500.0).abs() < 1e-6,
        "{va} {vb}"
    );
    // Moving the plane moves the cut.
    run(
        &mut s,
        "feature.edit",
        json!({"id": plane, "changes": {"distance": 15}}),
    );
    let va = info(&mut s, &b)["volume"].as_f64().unwrap();
    assert!((va - 500.0).abs() < 1e-6, "{va}");
    // No plane: say what to select.
    let e = execute(&mut s, "model.split_body", &json!({ "body": b })).unwrap_err();
    assert!(e.to_string().contains("splitting plane"), "{e}");
}

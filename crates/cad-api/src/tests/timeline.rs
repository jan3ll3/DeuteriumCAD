//! The freeze bar and Feature Statistics through the commands.

use super::run;
use crate::{Session, execute};
use serde_json::json;

fn volume(s: &mut Session, body: &str) -> f64 {
    run(s, "body.info", json!({"body": body}))["volume"]
        .as_f64()
        .unwrap()
}

#[test]
fn frozen_features_keep_their_results_until_thawed() {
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
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let id = r["feature"]["id"].clone();
    assert!((volume(&mut s, &body) - 1000.0).abs() < 1e-6);
    let f = run(&mut s, "timeline.freeze", json!({"feature": id}));
    assert_eq!(f["frozen"], json!(1));
    // A parameter change does not reach it; edits are refused.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "20 mm"}),
    );
    assert!((volume(&mut s, &body) - 1000.0).abs() < 1e-6);
    let e = execute(
        &mut s,
        "feature.edit",
        &json!({"id": id, "changes": {"size": [5, 5, 5]}}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("frozen"), "{e}");
    assert!(execute(&mut s, "feature.delete", &json!({"id": id})).is_err());
    let stats = run(&mut s, "inspect.feature_stats", json!({}));
    assert_eq!(stats["features"][0]["frozen"], true, "{stats}");
    // Thawed, it catches up.
    run(&mut s, "timeline.freeze", json!({"off": true}));
    assert!((volume(&mut s, &body) - 2000.0).abs() < 1e-6);
}

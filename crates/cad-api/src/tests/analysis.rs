//! INSPECT analyses through the commands: stored in the Analysis folder,
//! with numbers that describe them.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};

fn boxed(s: &mut Session, corner: [f64; 3], size: [f64; 3]) -> String {
    let r = run(s, "model.box", json!({"corner": corner, "size": size}));
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

fn close(v: &Value, want: f64, tol: f64) -> bool {
    v.as_f64().is_some_and(|x| (x - want).abs() <= tol)
}

#[test]
fn analyses_are_stored_listed_edited_hidden_and_deleted() {
    let mut s = Session::new();
    boxed(&mut s, [0.0; 3], [10.0, 10.0, 10.0]);
    let r = run(&mut s, "inspect.zebra", json!({"repeats": 12}));
    assert_eq!(r["name"], "Zebra1");
    let id = r["analysis"].as_u64().unwrap();
    let l = run(&mut s, "inspect.analysis_list", json!({}));
    assert_eq!(l["analyses"][0]["kind"], "Zebra");
    assert_eq!(l["analyses"][0]["settings"]["Zebra"]["repeats"], 12);
    run(
        &mut s,
        "inspect.analysis_edit",
        json!({"analysis": id, "direction": "horizontal"}),
    );
    let l = run(&mut s, "inspect.analysis_list", json!({}));
    assert_eq!(l["analyses"][0]["settings"]["Zebra"]["horizontal"], true);
    run(
        &mut s,
        "inspect.analysis_visibility",
        json!({"analysis": id, "visible": false}),
    );
    let l = run(&mut s, "inspect.analysis_list", json!({}));
    assert_eq!(l["analyses"][0]["visible"], false);
    // A second one is numbered on.
    assert_eq!(run(&mut s, "inspect.zebra", json!({}))["name"], "Zebra2");
    run(&mut s, "inspect.analysis_delete", json!({"analysis": id}));
    let l = run(&mut s, "inspect.analysis_list", json!({}));
    assert_eq!(l["analyses"].as_array().unwrap().len(), 1);
    // Bad settings are refused.
    for (name, args) in [
        ("inspect.zebra", json!({"repeats": 0})),
        ("inspect.draft", json!({"low": 5, "high": 1})),
        ("inspect.minimum_radius", json!({"radius": -1})),
        ("inspect.section", json!({"plane": "AB"})),
        ("inspect.curvature_comb", json!({})),
    ] {
        assert!(execute(&mut s, name, &args).is_err(), "{name} {args}");
    }
}

#[test]
fn draft_and_accessibility_measure_areas() {
    let mut s = Session::new();
    boxed(&mut s, [0.0; 3], [10.0, 20.0, 5.0]);
    let r = run(&mut s, "inspect.draft", json!({"direction": [0, 0, 1]}));
    // Top: 200 positive; bottom: 200 negative; sides: 300 zero draft.
    assert!(close(&r["positive_draft_area"], 200.0, 1e-6), "{r}");
    assert!(close(&r["negative_draft_area"], 200.0, 1e-6), "{r}");
    assert!(close(&r["insufficient_draft_area"], 300.0, 1e-6), "{r}");
    let r = run(
        &mut s,
        "inspect.accessibility",
        json!({"direction": [0, 0, 1]}),
    );
    assert!(close(&r["reachable_area"], 200.0, 1e-6), "{r}");
    let r = run(
        &mut s,
        "inspect.accessibility",
        json!({"direction": [0, 0, 1], "both": true}),
    );
    assert!(close(&r["reachable_area"], 400.0, 1e-6), "{r}");
}

#[test]
fn curvature_of_a_cylinder_and_its_centre_of_mass() {
    let mut s = Session::new();
    run(
        &mut s,
        "model.cylinder",
        json!({"base": [0, 0, 0], "radius": 5, "height": 10}),
    );
    let r = run(&mut s, "inspect.curvature_map", json!({}));
    assert!(close(&r["max_curvature"], 0.2, 1e-6), "{r}");
    assert!(close(&r["min_curvature"], 0.0, 1e-9), "{r}");
    let r = run(&mut s, "inspect.center_of_mass", json!({}));
    let c = &r["center_of_mass"];
    assert!(
        close(&c[0], 0.0, 1e-3) && close(&c[1], 0.0, 1e-3) && close(&c[2], 5.0, 1e-3),
        "{r}"
    );
    let r = run(
        &mut s,
        "inspect.section",
        json!({"plane": "XY", "offset": 4}),
    );
    // A disc of radius 5 (meshed: a little under).
    assert!(
        close(&r["section_area"], std::f64::consts::PI * 25.0, 0.2),
        "{r}"
    );
}

#[test]
fn interference_finds_the_shared_volume() {
    let mut s = Session::new();
    boxed(&mut s, [0.0; 3], [10.0, 10.0, 10.0]);
    boxed(&mut s, [5.0, 5.0, 5.0], [10.0, 10.0, 10.0]);
    boxed(&mut s, [50.0, 0.0, 0.0], [5.0, 5.0, 5.0]);
    let r = run(&mut s, "inspect.interference", json!({}));
    let groups = r["interferences"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "{r}");
    assert!(close(&groups[0]["volume"], 125.0, 1e-6), "{r}");
    // Two apart boxes: none.
    let mut s = Session::new();
    boxed(&mut s, [0.0; 3], [1.0, 1.0, 1.0]);
    boxed(&mut s, [5.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    let r = run(&mut s, "inspect.interference", json!({}));
    assert_eq!(r["message"], "No interferences detected.");
}

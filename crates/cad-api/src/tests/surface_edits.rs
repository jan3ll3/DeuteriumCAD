//! SURFACE > Ruled, Extend, Trim, Untrim and Fill through the commands.

use super::run;
use crate::{Session, execute, find_command};
use serde_json::{Value, json};
use std::f64::consts::PI;

fn info(s: &mut Session, body: &str) -> Value {
    let v = run(s, "body.info", json!({"body": body}));
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v
}

fn close(v: &Value, want: f64, rel: f64) {
    let x = v.as_f64().unwrap();
    assert!((x - want).abs() <= rel * want.abs(), "{x} vs {want}");
}

fn created(r: &Value) -> String {
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

/// The 'body/name' of the edge whose midpoint is nearest `p`.
fn edge_at(s: &mut Session, body: &str, p: [f64; 3]) -> String {
    let v = run(s, "body.edges", json!({"body": body}));
    let d = |e: &Value| -> f64 {
        (0..3)
            .map(|i| (e["mid"][i].as_f64().unwrap() - p[i]).powi(2))
            .sum()
    };
    let e = v["edges"]
        .as_array()
        .unwrap()
        .iter()
        .min_by(|a, b| d(a).total_cmp(&d(b)))
        .unwrap();
    format!("{body}/{}", e["name"].as_str().unwrap())
}

/// A 10 × 6 flat surface on XY (with a hole of radius 1 at (5, 3) when
/// `hole`).
fn plate(s: &mut Session, hole: bool) -> String {
    let sk = run(s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        s,
        "sketch.rectangle",
        json!({"corner1": [0.0, 0.0], "corner2": [10.0, 6.0]}),
    );
    if hole {
        run(
            s,
            "sketch.circle",
            json!({"center": [5.0, 3.0], "radius": 1.0}),
        );
    }
    run(s, "sketch.finish", json!({}));
    let r = run(
        s,
        "surface.patch",
        json!({"sketch": sk, "profiles": [[1.0, 1.0]]}),
    );
    created(&r)
}

#[test]
fn the_surface_edit_commands_are_registered() {
    for name in [
        "surface.ruled",
        "surface.extend",
        "surface.trim",
        "surface.untrim",
        "surface.fill",
    ] {
        assert!(find_command(name).is_some(), "{name}");
    }
}

#[test]
fn ruled_makes_a_strip_that_follows_its_edge_and_distance() {
    let mut s = Session::new();
    let p = plate(&mut s, false);
    let e = edge_at(&mut s, &p, [5.0, 0.0, 0.0]);
    let r = run(
        &mut s,
        "surface.ruled",
        json!({"edges": [e], "distance": 3}),
    );
    assert_eq!(r["feature"]["name"], "Ruled1", "{r}");
    let strip = created(&r);
    let v = info(&mut s, &strip);
    assert_eq!(v["body_type"], "surface");
    close(&v["area"], 30.0, 1e-6);
    let id = r["feature"]["id"].clone();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"distance": "4 mm", "type": "tangent"}}),
    );
    let v = info(&mut s, &strip);
    close(&v["area"], 40.0, 1e-6);
    // Tangent runs in the plate's plane, away from it.
    close(&v["bbox"]["min"][1], -4.0, 1e-6);
    // A direction along the edge gives no strip.
    let e = edge_at(&mut s, &p, [5.0, 6.0, 0.0]);
    assert!(
        execute(
            &mut s,
            "surface.ruled",
            &json!({"edges": [e], "direction": "X"}),
        )
        .is_err()
    );
}

#[test]
fn extend_grows_the_surface_past_an_edge() {
    let mut s = Session::new();
    let p = plate(&mut s, false);
    let e = edge_at(&mut s, &p, [10.0, 3.0, 0.0]);
    let r = run(
        &mut s,
        "surface.extend",
        json!({"edges": [e], "distance": 2}),
    );
    assert_eq!(r["feature"]["name"], "Extend1", "{r}");
    let v = info(&mut s, &p);
    close(&v["area"], 72.0, 1e-6);
    close(&v["bbox"]["max"][0], 12.0, 1e-6);
}

#[test]
fn trim_keeps_one_side_of_a_solid_and_flips() {
    let mut s = Session::new();
    let p = plate(&mut s, false);
    let b = run(
        &mut s,
        "model.box",
        json!({"corner": [0.0, -1.0, -1.0], "size": [4, 8, 2]}),
    );
    let tool = created(&b);
    let r = run(&mut s, "surface.trim", json!({"body": p, "tool": tool}));
    assert_eq!(r["feature"]["name"], "Trim1", "{r}");
    close(&info(&mut s, &p)["area"], 24.0, 1e-6);
    let id = r["feature"]["id"].clone();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"flip": true}}),
    );
    close(&info(&mut s, &p)["area"], 36.0, 1e-6);
    // A plane: XZ keeps +y, which is all of it, so nothing is cut.
    assert!(
        execute(
            &mut s,
            "surface.trim",
            &json!({"body": p, "plane": "XZ", "flip": true}),
        )
        .is_err()
    );
}

#[test]
fn untrim_fills_the_hole_of_a_plate() {
    let mut s = Session::new();
    let p = plate(&mut s, true);
    close(&info(&mut s, &p)["area"], 60.0 - PI, 2e-3);
    let r = run(&mut s, "surface.untrim", json!({"body": p}));
    assert_eq!(r["feature"]["name"], "Untrim1", "{r}");
    close(&info(&mut s, &p)["area"], 60.0, 1e-6);
}

#[test]
fn fill_caps_an_open_tube_into_a_solid() {
    let mut s = Session::new();
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0.0, 0.0], "corner2": [10.0, 6.0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(
        &mut s,
        "surface.extrude",
        json!({"sketch": sk, "distance": 4}),
    );
    let tube = created(&r);
    assert_eq!(info(&mut s, &tube)["body_type"], "surface");
    let r = run(&mut s, "surface.fill", json!({"body": tube}));
    assert_eq!(r["feature"]["name"], "Fill1", "{r}");
    let v = info(&mut s, &tube);
    assert_eq!(v["body_type"], "solid");
    close(&v["volume"], 240.0, 1e-6);
}

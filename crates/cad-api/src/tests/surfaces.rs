//! The SURFACE tab through the commands: surface bodies from sketch
//! curves, and the operations that join, split, flip and thicken them.

use super::run;
use crate::{Session, execute, find_command};
use serde_json::{Value, json};
use std::f64::consts::PI;

fn info(s: &mut Session, body: &str) -> Value {
    let v = run(s, "body.info", json!({"body": body}));
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v
}

fn near(v: &Value, want: f64, rel: f64) -> bool {
    v.as_f64()
        .is_some_and(|x| (x - want).abs() <= rel * want.abs().max(1e-9))
}

fn created(r: &Value) -> Vec<String> {
    r["feature"]["created"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b.as_str().unwrap().to_string())
        .collect()
}

fn sketch(s: &mut Session, plane: Value) -> u64 {
    run(s, "sketch.create", json!({"plane": plane}))["sketch"]
        .as_u64()
        .unwrap()
}

#[test]
fn every_surface_tab_command_is_registered() {
    for name in [
        "surface.extrude",
        "surface.revolve",
        "surface.patch",
        "surface.loft",
        "surface.offset",
        "surface.thicken",
        "surface.stitch",
        "surface.unstitch",
        "surface.reverse_normal",
        "model.loft",
    ] {
        assert!(find_command(name).is_some(), "{name}");
    }
}

#[test]
fn extrude_open_curves_then_thicken() {
    let mut s = Session::new();
    let sk = sketch(&mut s, json!("XY"));
    run(
        &mut s,
        "sketch.arc",
        json!({"center": [0.0, 0.0], "start": [5.0, 0.0], "end": [-5.0, 0.0]}),
    );
    let r = run(
        &mut s,
        "surface.extrude",
        json!({"sketch": sk, "distance": 4}),
    );
    assert_eq!(r["feature"]["name"], "Extrude1");
    let bodies = created(&r);
    assert_eq!(bodies.len(), 1);
    let v = info(&mut s, &bodies[0]);
    assert_eq!(v["body_type"], "surface");
    assert!(near(&v["area"], PI * 5.0 * 4.0, 2e-3), "{v}");
    // The result is selected; thicken it.
    let r = run(&mut s, "surface.thicken", json!({"thickness": 1}));
    let solid = created(&r);
    let v = info(&mut s, &solid[0]);
    assert_eq!(v["body_type"], "solid");
    let outward = PI / 2.0 * 11.0 * 4.0;
    let inward = PI / 2.0 * 9.0 * 4.0;
    assert!(
        near(&v["volume"], outward, 2e-3) || near(&v["volume"], inward, 2e-3),
        "{v}"
    );
    // The surface is consumed.
    assert!(execute(&mut s, "body.info", &json!({"body": bodies[0]})).is_err());
    // Editing the thickness regenerates.
    let id = r["feature"]["id"].as_u64().unwrap();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"thickness": "2 mm", "symmetric": true}}),
    );
    let v = info(&mut s, &solid[0]);
    // (The session tessellates coarsely: cylinders come out a little small.)
    let sym = PI / 2.0 * (36.0 - 16.0) * 4.0;
    assert!(near(&v["volume"], sym, 5e-3), "{v}");
}

#[test]
fn patch_reverse_and_offset() {
    let mut s = Session::new();
    let sk = sketch(&mut s, json!("XY"));
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0.0, 0.0], "corner2": [10.0, 6.0]}),
    );
    let r = run(&mut s, "surface.patch", json!({"sketch": sk}));
    let plate = created(&r)[0].clone();
    let v = info(&mut s, &plate);
    assert!(near(&v["area"], 60.0, 1e-9));
    assert_eq!(v["body_type"], "surface");
    run(&mut s, "surface.reverse_normal", json!({"bodies": [plate]}));
    // Offset follows the (now reversed) normal: downwards.
    let r = run(
        &mut s,
        "surface.offset",
        json!({"body": plate, "distance": 3}),
    );
    let off = created(&r)[0].clone();
    let v = info(&mut s, &off);
    assert!(near(&v["bbox"]["max"][2], -3.0, 1e-9), "{v}");
    // Reverse Normal refuses solids.
    let b = run(
        &mut s,
        "model.box",
        json!({"corner": [20.0, 0.0, 0.0], "size": [5, 5, 5]}),
    );
    let solid = created(&b)[0].clone();
    assert!(
        execute(
            &mut s,
            "surface.reverse_normal",
            &json!({"bodies": [solid]})
        )
        .is_err()
    );
}

#[test]
fn unstitch_and_stitch_round_trip_a_box() {
    let mut s = Session::new();
    let b = run(
        &mut s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [10, 10, 10]}),
    );
    let solid = created(&b)[0].clone();
    let r = run(&mut s, "surface.unstitch", json!({"body": solid}));
    let faces = created(&r);
    assert_eq!(faces.len(), 6);
    for f in &faces {
        assert_eq!(info(&mut s, f)["body_type"], "surface");
    }
    let r = run(&mut s, "surface.stitch", json!({"bodies": faces}));
    let kept = &faces[0];
    let v = info(&mut s, kept);
    assert_eq!(v["body_type"], "solid");
    assert!(near(&v["volume"], 1000.0, 1e-9), "{v}");
    assert_eq!(r["feature"]["status"], "ok");
}

#[test]
fn loft_between_sketches_on_offset_planes() {
    let mut s = Session::new();
    let s0 = sketch(&mut s, json!("XY"));
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [0.0, 0.0], "radius": 5.0}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let p = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 10}),
    );
    let plane = p["feature"]["id"].as_u64().unwrap();
    let s1 = sketch(&mut s, json!(plane.to_string()));
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [0.0, 0.0], "radius": 3.0}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(&mut s, "model.loft", json!({"sections": [s0, s1]}));
    let body = created(&r)[0].clone();
    let v = info(&mut s, &body);
    assert_eq!(v["body_type"], "solid");
    let expected = PI * 10.0 / 3.0 * (25.0 + 15.0 + 9.0);
    assert!(near(&v["volume"], expected, 2e-3), "{v}");
    // A surface loft of the same sections is open.
    let r = run(
        &mut s,
        "surface.loft",
        json!({"sections": [s0, {"sketch": s1}]}),
    );
    let sheet = created(&r)[0].clone();
    assert_eq!(info(&mut s, &sheet)["body_type"], "surface");
    // One section is not a loft.
    assert!(execute(&mut s, "surface.loft", &json!({"sections": [s0]})).is_err());
}

#[test]
fn revolve_curves_about_the_centerline() {
    let mut s = Session::new();
    let sk = sketch(&mut s, json!("XY"));
    let l = run(
        &mut s,
        "sketch.line",
        json!({"start": [0.0, -5.0], "end": [0.0, 5.0]}),
    );
    let axis = l["created"][0]
        .as_u64()
        .or_else(|| l["entities"][0].as_u64());
    if let Some(axis) = axis {
        run(
            &mut s,
            "sketch.centerline",
            json!({"entities": [axis], "sketch": sk}),
        );
    }
    run(
        &mut s,
        "sketch.line",
        json!({"start": [4.0, 0.0], "end": [4.0, 6.0]}),
    );
    let r = run(&mut s, "surface.revolve", json!({"sketch": sk}));
    let tube = created(&r);
    // The centerline is the axis, not a curve to revolve.
    assert_eq!(tube.len(), 1, "{r}");
    let v = info(&mut s, &tube[0]);
    assert!(near(&v["area"], 2.0 * PI * 4.0 * 6.0, 2e-3), "{v}");
}

#[test]
fn sweep_a_circle_along_a_path_sketch() {
    let mut s = Session::new();
    let prof = sketch(&mut s, json!("XY"));
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [0.0, 0.0], "radius": 1.0}),
    );
    run(&mut s, "sketch.finish", json!({}));
    // A path in the front plane through the circle's centre, out of the
    // profile plane.
    let path = sketch(&mut s, json!("YZ"));
    run(
        &mut s,
        "sketch.line",
        json!({"start": [0.0, 0.0], "end": [0.0, 20.0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(
        &mut s,
        "model.sweep",
        json!({"sketch": prof, "path": {"sketch": path}}),
    );
    assert_eq!(r["feature"]["name"], "Sweep1");
    let body = created(&r)[0].clone();
    let v = info(&mut s, &body);
    assert_eq!(v["body_type"], "solid");
    assert!(near(&v["volume"], PI * 20.0, 5e-3), "{v}");
    // Taper it to half at the end: a cone frustum.
    let id = r["feature"]["id"].as_u64().unwrap();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"scale": "0.5"}}),
    );
    let v = info(&mut s, &body);
    let frustum = PI * 20.0 / 3.0 * (1.0 + 0.5 + 0.25);
    assert!(near(&v["volume"], frustum, 5e-3), "{v}");
    // The surface version sweeps the curve itself.
    let r = run(
        &mut s,
        "surface.sweep",
        json!({"sketch": prof, "path": path}),
    );
    let tube = created(&r)[0].clone();
    let v = info(&mut s, &tube);
    assert_eq!(v["body_type"], "surface");
    assert!(near(&v["area"], 2.0 * PI * 20.0, 5e-3), "{v}");
}

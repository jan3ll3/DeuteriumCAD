//! SOLID > CREATE > Hole through the commands.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};
use std::f64::consts::PI;

fn volume(s: &mut Session, body: &str) -> f64 {
    let v = run(s, "body.info", json!({"body": body}));
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v["volume"].as_f64().unwrap()
}

/// The display tessellation behind `body.info` is coarser than the
/// analytic cylinders.
fn close(a: f64, b: f64) {
    assert!((a - b).abs() / b.abs() < 1.2e-2, "{a} vs {b}");
}

fn block(s: &mut Session) -> String {
    let r = run(
        s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [40, 40, 20]}),
    );
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

fn top_face(s: &mut Session, body: &str) -> String {
    let v = run(s, "body.faces", json!({"body": body}));
    let f = v["faces"]
        .as_array()
        .unwrap()
        .iter()
        .max_by(|a, b| {
            let z = |f: &Value| f["normal"][2].as_f64().unwrap();
            z(a).total_cmp(&z(b))
        })
        .unwrap();
    format!("{body}/{}", f["name"].as_str().unwrap())
}

#[test]
fn holes_at_a_sketchs_points_and_circles() {
    let mut s = Session::new();
    let b = block(&mut s);
    let top = top_face(&mut s, &b);
    let r = run(&mut s, "sketch.create", json!({"plane": top}));
    let sk = r["sketch"].as_u64().unwrap();
    run(&mut s, "sketch.point", json!({"at": [10.0, 10.0]}));
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [30.0, 30.0], "radius": 1.0}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(
        &mut s,
        "model.hole",
        json!({"sketch": sk, "diameter": 5, "depth": 10, "tip_angle": "flat"}),
    );
    assert_eq!(r["feature"]["name"], "Hole1", "{r}");
    let id = r["feature"]["id"].clone();
    // Two holes, the body found from the sketch's face.
    close(32000.0 - volume(&mut s, &b), 2.0 * PI * 6.25 * 10.0);
    // Counterbored and through, by editing.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"type": "counterbore", "cbore_diameter": 10,
            "cbore_depth": 3, "extent": "through"}}),
    );
    let one = PI * 25.0 * 3.0 + PI * 6.25 * 17.0;
    close(32000.0 - volume(&mut s, &b), 2.0 * one);
    // Tapped M6: the bore is the 5 mm tap drill.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"type": "simple", "tap": "M6", "diameter": 9}}),
    );
    close(32000.0 - volume(&mut s, &b), 2.0 * PI * 6.25 * 20.0);
}

#[test]
fn a_hole_at_a_point_on_a_face_and_its_errors() {
    let mut s = Session::new();
    let b = block(&mut s);
    let top = top_face(&mut s, &b);
    // An unknown thread.
    let e = execute(
        &mut s,
        "model.hole",
        &json!({"face": {"face": top}, "points": [[5.0, 5.0, 20.0]], "tap": "M7"}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("M7"), "{e}");
    let r = run(
        &mut s,
        "model.hole",
        json!({"face": {"face": top}, "points": [[20.0, 20.0, 20.0]],
            "type": "countersink", "csk_diameter": 10, "csk_angle": "90 deg",
            "diameter": 5, "depth": 10, "drill_point": "flat"}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let cone = PI * 2.5 / 3.0 * (25.0 + 12.5 + 6.25);
    close(32000.0 - volume(&mut s, &b), cone + PI * 6.25 * 7.5);
    // No placement.
    let e = execute(&mut s, "model.hole", &json!({"diameter": 5})).unwrap_err();
    assert!(e.to_string().contains("sketch"), "{e}");
}

#[test]
fn a_pipe_along_a_sketch_path_solid_hollow_and_surface() {
    let mut s = Session::new();
    let r = run(&mut s, "sketch.create", json!({"plane": "XY"}));
    let sk = r["sketch"].as_u64().unwrap();
    run(
        &mut s,
        "sketch.line",
        json!({"start": [0.0, 0.0], "end": [30.0, 0.0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(&mut s, "model.pipe", json!({"path": sk, "size": 4}));
    assert_eq!(r["feature"]["name"], "Pipe1", "{r}");
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let id = r["feature"]["id"].clone();
    close(volume(&mut s, &b), PI * 4.0 * 30.0);
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"hollow": "0.5 mm"}}),
    );
    close(volume(&mut s, &b), PI * (4.0 - 2.25) * 30.0);
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"hollow": false, "section": "square"}}),
    );
    close(volume(&mut s, &b), 16.0 * 30.0);
    let r = run(&mut s, "surface.pipe", json!({"path": sk, "size": 4}));
    assert_eq!(r["feature"]["status"], "ok", "{r}");
}

#[test]
fn a_cosmetic_thread_fits_the_shaft_and_the_hole() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.cylinder",
        json!({"base": [0.0, 0.0, 0.0], "radius": 3, "height": 12}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let faces = run(&mut s, "body.faces", json!({"body": b}));
    let side = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["surface"] == "Cylinder")
        .unwrap()["name"]
        .as_str()
        .unwrap()
        .to_string();
    let before = volume(&mut s, &b);
    let r = run(
        &mut s,
        "model.thread",
        json!({"faces": [format!("{b}/{side}")], "length": 8, "offset": 1}),
    );
    assert_eq!(r["feature"]["name"], "Thread1", "{r}");
    let msg = r["feature"]["messages"].to_string();
    assert!(msg.contains("M6x1 external"), "{msg}");
    // Cosmetic: the body is unchanged.
    close(volume(&mut s, &b), before);
    let id = r["feature"]["id"].as_u64().unwrap() as u32;
    let helix = &s.document.decor_of(cad_doc::FeatureId(id))[0];
    // Eight turns of 1 mm from z 1 to 9 on the 3 mm radius.
    assert!((helix[0].z - 1.0).abs() < 1e-9 && (helix.last().unwrap().z - 9.0).abs() < 1e-9);
    assert!(
        helix
            .iter()
            .all(|p| ((p.x * p.x + p.y * p.y).sqrt() - 3.0).abs() < 1e-9)
    );
    // A size that does not exist, and a modelled thread.
    let e = execute(
        &mut s,
        "model.thread",
        &json!({"faces": [format!("{b}/{side}")], "size": "M7"}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("M7"), "{e}");
    let e = execute(
        &mut s,
        "model.thread",
        &json!({"faces": [format!("{b}/{side}")], "modeled": true}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("cosmetic"), "{e}");
}

#[test]
fn a_web_in_a_box_pocket_through_the_commands() {
    let mut s = Session::new();
    // A tray: a 40 × 20 × 10 box with a 36 × 16 × 8 pocket from the top.
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [40, 20, 10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [2.0, 2.0, 2.0], "size": [36, 16, 20]}),
    );
    let t = r["feature"]["created"][0].as_str().unwrap().to_string();
    run(
        &mut s,
        "model.combine",
        json!({"target": b, "tools": [t], "operation": "cut"}),
    );
    let v0 = volume(&mut s, &b);
    // A line across the pocket at x = 20 on the top plane z = 10.
    let r = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 10}),
    );
    let top = r["feature"]["id"].as_u64().unwrap();
    let r = run(&mut s, "sketch.create", json!({"plane": top}));
    let sk = r["sketch"].as_u64().unwrap();
    run(
        &mut s,
        "sketch.line",
        json!({"start": [20.0, 6.0], "end": [20.0, 14.0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(
        &mut s,
        "model.web",
        json!({"sketch": sk, "thickness": 2, "flip": true, "body": b}),
    );
    assert_eq!(r["feature"]["name"], "Web1", "{r}");
    // Wall to wall (16) and down to the pocket floor (8), 2 thick.
    close(volume(&mut s, &b) - v0, 2.0 * 16.0 * 8.0);
    let id = r["feature"]["id"].clone();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"extent": "depth", "depth": 3}}),
    );
    close(volume(&mut s, &b) - v0, 2.0 * 16.0 * 3.0);
}

#[test]
fn emboss_a_square_onto_a_box_top_and_switch_to_deboss() {
    let mut s = Session::new();
    let b = block(&mut s);
    let top = top_face(&mut s, &b);
    let r = run(&mut s, "sketch.create", json!({"plane": "XY"}));
    let sk = r["sketch"].as_u64().unwrap();
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [10.0, 10.0], "corner2": [14.0, 14.0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(
        &mut s,
        "model.emboss",
        json!({"sketch": sk, "faces": [top], "depth": 1}),
    );
    assert_eq!(r["feature"]["name"], "Emboss1", "{r}");
    close(volume(&mut s, &b), 32000.0 + 16.0);
    let id = r["feature"]["id"].clone();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"type": "deboss", "depth": 2}}),
    );
    close(volume(&mut s, &b), 32000.0 - 32.0);
}

#[test]
fn a_base_feature_cuts_the_history_and_derive_brings_in_a_design() {
    let mut s = Session::new();
    let b = block(&mut s);
    let r = run(&mut s, "model.base_feature", json!({"bodies": [b]}));
    assert_eq!(r["feature"]["name"], "Base Feature", "{r}");
    let bodies = run(&mut s, "body.list", json!({}));
    let list = bodies["bodies"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{bodies}");
    let nb = list[0]["id"].as_str().unwrap().to_string();
    assert_ne!(nb, b);
    close(volume(&mut s, &nb), 32000.0);
    // The box no longer drives it.
    let boxf = run(&mut s, "feature.list", json!({}))["features"][0]["id"].clone();
    run(
        &mut s,
        "feature.edit",
        json!({"id": boxf, "changes": {"size": [10, 10, 10]}}),
    );
    close(volume(&mut s, &nb), 32000.0);
    // Derive it into another design.
    let dir = std::env::temp_dir().join(format!("deuteriumcad-derive-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("part.cadt");
    run(
        &mut s,
        "document.save",
        json!({"path": path.display().to_string()}),
    );
    let mut t = Session::new();
    let r = run(
        &mut t,
        "model.derive",
        json!({"path": path.display().to_string()}),
    );
    let d = r["feature"]["created"][0].as_str().unwrap().to_string();
    close(volume(&mut t, &d), 32000.0);
    let e = execute(
        &mut t,
        "model.derive",
        &json!({"path": dir.join("none.cadt").display().to_string()}),
    )
    .unwrap_err();
    assert!(!e.to_string().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn boundary_fill_makes_bodies_from_cells_a_box_and_planes_enclose() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [30, 10, 10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let p1 = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "YZ", "distance": 10}),
    );
    let p2 = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "YZ", "distance": 20}),
    );
    let r = run(
        &mut s,
        "model.boundary_fill",
        json!({"tools": [b], "planes": [p1["feature"]["id"], p2["feature"]["id"]],
            "cells": [2], "remove_tools": true}),
    );
    assert_eq!(r["feature"]["name"], "BoundaryFill1", "{r}");
    let msg = r["feature"]["messages"].to_string();
    assert!(msg.contains("3 cells"), "{msg}");
    let created = r["feature"]["created"].as_array().unwrap().clone();
    assert_eq!(created.len(), 1);
    let c = created[0].as_str().unwrap().to_string();
    close(volume(&mut s, &c), 1000.0);
    // The tool body went.
    assert_eq!(
        run(&mut s, "body.list", json!({}))["bodies"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // All cells, merged.
    let id = r["feature"]["id"].clone();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"cells": "all", "merge": true}}),
    );
    let bodies = run(&mut s, "body.list", json!({}));
    let list = bodies["bodies"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{bodies}");
    close(volume(&mut s, list[0]["id"].as_str().unwrap()), 3000.0);
}

#[test]
fn validate_compare_and_a_script() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "script.run",
        json!({"text": "# two boxes\nmodel.box {\"corner\": [0,0,0], \"size\": [10,10,10]}\n\
            model.box {\"corner\": [5,0,0], \"size\": [10,10,10]}\n"}),
    );
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["ran"], 2);
    let ids: Vec<String> = run(&mut s, "body.list", json!({}))["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["id"].as_str().unwrap().to_string())
        .collect();
    let v = run(&mut s, "inspect.validate", json!({"bodies": ids}));
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["bodies"].as_array().unwrap().len(), 2);
    let c = run(&mut s, "inspect.compare", json!({"a": ids[0], "b": ids[1]}));
    assert_eq!(c["same"], false);
    close(c["added"].as_f64().unwrap(), 500.0);
    close(c["removed"].as_f64().unwrap(), 500.0);
    let c = run(&mut s, "inspect.compare", json!({"a": ids[0], "b": ids[0]}));
    assert_eq!(c["same"], true, "{c}");
    // A failing step says where.
    let r = run(
        &mut s,
        "script.run",
        json!({"text": "model.box {\"corner\": [0,0,0], \"size\": [1,1,1]}\nmodel.nothing {}"}),
    );
    assert_eq!(r["ok"], false);
    assert_eq!(r["failed"]["step"], 2, "{r}");
    // JSON form.
    let r = run(
        &mut s,
        "script.run",
        json!({"text": "[{\"command\": \"model.sphere\", \"args\": {\"center\": [40, 0, 0], \"radius\": 2}}]"}),
    );
    assert_eq!(r["ran"], 1, "{r}");
}

/// Shell of a block with a drilled hole: the 118° drill point's cone
/// offsets to a cone whose apex is further down the axis (this once
/// aborted the process in the boolean), a flat bottom moves down, a
/// through hole leaves a tube.
#[test]
fn shell_of_a_block_with_a_drilled_hole() {
    let cyl = |r: f64, h: f64| PI * r * r * h;
    let cone = |r: f64, h: f64| PI * r * r * h / 3.0;
    let (block, inner) = (30.0 * 20.0 * 10.0, 27.0 * 17.0 * 8.5);
    let (r, r2, d) = (3.0, 4.5, 1.5);
    let half = 59f64.to_radians();
    let shelled = |hole: Value| -> f64 {
        let mut s = Session::new();
        let v = run(
            &mut s,
            "model.box",
            json!({"corner": [0, 0, 0], "size": [30, 20, 10]}),
        );
        let b = v["feature"]["created"][0].as_str().unwrap().to_string();
        let top = top_face(&mut s, &b);
        let mut args = hole;
        args["face"] = json!(top);
        args["points"] = json!([[10.0, 10.0, 10.0]]);
        args["diameter"] = json!(6);
        run(&mut s, "model.hole", args);
        let v = run(
            &mut s,
            "model.shell",
            json!({"faces": [top], "thickness": d}),
        );
        assert_eq!(v["feature"]["name"], "Shell1", "{v}");
        volume(&mut s, &b)
    };
    let apex = 6.0 - r / half.tan() - d / half.sin();
    let junction = apex + r2 / half.tan();
    let hole = cyl(r, 4.0) + cone(r, r / half.tan());
    let grown = cyl(r2, 10.0 - junction) + cone(r2, junction - apex);
    close(shelled(json!({"depth": 4})), block - hole - inner + grown);
    close(
        shelled(json!({"depth": 4, "tip_angle": "flat"})),
        block - cyl(r, 4.0) - inner + cyl(r2, 4.0 + d),
    );
    close(
        shelled(json!({"through": true})),
        block - cyl(r, 10.0) - inner + cyl(r2, 8.5),
    );
}

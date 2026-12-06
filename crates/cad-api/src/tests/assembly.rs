//! ASSEMBLE through the commands: components, joints, drives, contact,
//! motion links, rigid groups and motion studies.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};

fn new_box(s: &mut Session, corner: [f64; 3], size: [f64; 3]) -> String {
    let r = run(s, "model.box", json!({"corner": corner, "size": size}));
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

/// The 'body/name' of the face whose normal is nearest `n`.
fn face_along(s: &mut Session, body: &str, n: [f64; 3]) -> String {
    let v = run(s, "body.faces", json!({"body": body}));
    let dot = |f: &Value| -> f64 {
        (0..3)
            .map(|i| f["normal"][i].as_f64().unwrap() * n[i])
            .sum()
    };
    let f = v["faces"]
        .as_array()
        .unwrap()
        .iter()
        .max_by(|a, b| dot(a).total_cmp(&dot(b)))
        .unwrap();
    format!("{body}/{}", f["name"].as_str().unwrap())
}

fn bbox(s: &mut Session, body: &str) -> ([f64; 3], [f64; 3]) {
    let v = run(s, "body.info", json!({"body": body}));
    let g = |k: &str, i: usize| v["bbox"][k][i].as_f64().unwrap();
    (
        [g("min", 0), g("min", 1), g("min", 2)],
        [g("max", 0), g("max", 1), g("max", 2)],
    )
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} vs {b}");
}

/// A grounded base plate and a 10 × 4 × 2 block in their own components.
fn base_and_block(s: &mut Session) -> (String, String) {
    let base = new_box(s, [0.0, 0.0, 0.0], [40.0, 40.0, 10.0]);
    let block = new_box(s, [100.0, 0.0, 0.0], [10.0, 4.0, 2.0]);
    run(
        s,
        "component.create",
        json!({"bodies": [base], "name": "Base"}),
    );
    run(
        s,
        "component.edit",
        json!({"component": "Base", "grounded": true}),
    );
    run(
        s,
        "component.create",
        json!({"bodies": [block], "name": "Block"}),
    );
    (base, block)
}

#[test]
fn components_hold_bodies_and_the_active_one_takes_new_bodies() {
    let mut s = Session::new();
    let a = new_box(&mut s, [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    let r = run(&mut s, "component.create", json!({"bodies": [a]}));
    assert_eq!(r["component"]["name"], "Component1");
    assert_eq!(r["component"]["bodies"], json!([a]));
    // Empty: it becomes active and takes the next body.
    let r = run(
        &mut s,
        "component.create",
        json!({"bodies": [], "name": "Wheel"}),
    );
    assert_eq!(r["component"]["active"], true);
    let b = new_box(&mut s, [5.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    let l = run(&mut s, "component.list", json!({}));
    assert_eq!(l["components"][1]["bodies"], json!([b]), "{l}");
    run(&mut s, "component.activate", json!({"component": null}));
    let c = new_box(&mut s, [9.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    let l = run(&mut s, "component.list", json!({}));
    assert!(!l.to_string().contains(&format!("\"{c}\"")), "{l}");
    // Names are unique.
    assert!(
        execute(
            &mut s,
            "component.create",
            &json!({"bodies": [], "name": "Wheel"})
        )
        .is_err()
    );
    // Undo is one step per command.
    run(&mut s, "document.undo", json!({}));
    run(&mut s, "document.undo", json!({}));
    let l = run(&mut s, "component.list", json!({}));
    assert_eq!(l["active"], json!(1 + 1), "{l}");
}

#[test]
fn a_joint_puts_the_block_on_the_plate_and_a_drive_turns_it() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let origin = face_along(&mut s, &block, [0.0, 0.0, -1.0]);
    let target = face_along(&mut s, &base, [0.0, 0.0, 1.0]);
    let r = run(
        &mut s,
        "assemble.joint",
        json!({"origin": {"face": origin}, "target": {"face": target}, "type": "revolute"}),
    );
    assert_eq!(r["feature"]["name"], "Joint1", "{r}");
    let id = r["feature"]["id"].clone();
    let (lo, hi) = bbox(&mut s, &block);
    // Centred on the plate's top, sitting on it.
    near((lo[0] + hi[0]) / 2.0, 20.0);
    near((lo[1] + hi[1]) / 2.0, 20.0);
    near(lo[2], 10.0);
    near(hi[2], 12.0);
    let ext0 = (hi[0] - lo[0], hi[1] - lo[1]);
    // Drive a quarter turn: the footprint turns.
    let r = run(&mut s, "assemble.drive", json!({"joint": id, "value": 90}));
    assert_eq!(r["stopped_by_contact"], false);
    let (lo, hi) = bbox(&mut s, &block);
    near(hi[0] - lo[0], ext0.1);
    near(hi[1] - lo[1], ext0.0);
    // The base did not move.
    let (blo, _) = bbox(&mut s, &base);
    near(blo[2], 0.0);
    // A motion study leaves the design as it was.
    let before = run(&mut s, "feature.get", json!({"id": id}))["definition"].clone();
    let m = run(
        &mut s,
        "assemble.motion_study",
        json!({"joint": id, "from": 0, "to": 180, "steps": 4}),
    );
    assert_eq!(m["steps"].as_array().unwrap().len(), 5);
    let after = run(&mut s, "feature.get", json!({"id": id}))["definition"].clone();
    assert_eq!(before, after);
    // Limits hold the value.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"limits": ["0 deg", "45 deg"]}}),
    );
    let f = run(&mut s, "feature.get", json!({"id": id}));
    assert_eq!(f["status"], "warning", "{f}");
    assert!((f["metrics"]["value"].as_f64().unwrap() - 45f64.to_radians()).abs() < 1e-5);
}

#[test]
fn a_grounded_component_is_not_moved() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let origin = face_along(&mut s, &base, [0.0, 0.0, 1.0]);
    let target = face_along(&mut s, &block, [0.0, 0.0, -1.0]);
    let e = execute(
        &mut s,
        "assemble.joint",
        &json!({"origin": {"face": origin}, "target": {"face": target}}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("grounded"), "{e}");
}

#[test]
fn contact_stops_a_slider_at_an_obstacle() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let stop = new_box(&mut s, [10.0, 10.0, 20.0], [20.0, 20.0, 10.0]);
    run(
        &mut s,
        "component.create",
        json!({"bodies": [stop], "name": "Stop"}),
    );
    let origin = face_along(&mut s, &block, [0.0, 0.0, -1.0]);
    let target = face_along(&mut s, &base, [0.0, 0.0, 1.0]);
    let r = run(
        &mut s,
        "assemble.joint",
        json!({"origin": {"face": origin}, "target": {"face": target}, "type": "slider"}),
    );
    let id = r["feature"]["id"].clone();
    // Without contact it goes through.
    run(&mut s, "assemble.drive", json!({"joint": id, "value": 20}));
    near(bbox(&mut s, &block).1[2], 32.0);
    run(&mut s, "assemble.drive", json!({"joint": id, "value": 0}));
    run(&mut s, "assemble.contact", json!({"mode": "all"}));
    let r = run(&mut s, "assemble.drive", json!({"joint": id, "value": 20}));
    assert_eq!(r["stopped_by_contact"], true, "{r}");
    let top = bbox(&mut s, &block).1[2];
    assert!((top - 20.0).abs() < 1e-2, "stopped with its top at {top}");
    // The study reports contact where the block would be inside the stop.
    let m = run(
        &mut s,
        "assemble.motion_study",
        json!({"joint": id, "from": 0, "to": 16, "steps": 2}),
    );
    let contact: Vec<bool> = m["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["contact"].as_bool().unwrap())
        .collect();
    assert_eq!(contact, vec![false, false, true], "{m}");
}

#[test]
fn a_motion_link_drives_a_slider_from_a_revolute_joint() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let nut = new_box(&mut s, [200.0, 0.0, 0.0], [4.0, 4.0, 4.0]);
    run(
        &mut s,
        "component.create",
        json!({"bodies": [nut], "name": "Nut"}),
    );
    let top = face_along(&mut s, &base, [0.0, 0.0, 1.0]);
    let side = face_along(&mut s, &base, [1.0, 0.0, 0.0]);
    let o1 = face_along(&mut s, &block, [0.0, 0.0, -1.0]);
    let o2 = face_along(&mut s, &nut, [-1.0, 0.0, 0.0]);
    let j1 = run(
        &mut s,
        "assemble.joint",
        json!({"origin": {"face": o1}, "target": {"face": top}, "type": "revolute"}),
    )["feature"]["id"]
        .clone();
    let j2 = run(
        &mut s,
        "assemble.joint",
        json!({"origin": {"face": o2}, "target": {"face": side}, "type": "slider"}),
    )["feature"]["id"]
        .clone();
    let x0 = bbox(&mut s, &nut).0[0];
    near(x0, 40.0);
    run(
        &mut s,
        "assemble.motion_link",
        json!({"joint": j2, "lead": j1, "from": 360, "to": 10}),
    );
    run(&mut s, "assemble.drive", json!({"joint": j1, "value": 180}));
    near(bbox(&mut s, &nut).0[0], 45.0);
}

#[test]
fn a_rigid_group_moves_with_the_joint() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    let cap = new_box(&mut s, [100.0, 0.0, 2.0], [10.0, 4.0, 1.0]);
    run(
        &mut s,
        "component.create",
        json!({"bodies": [cap], "name": "Cap"}),
    );
    run(
        &mut s,
        "assemble.rigid_group",
        json!({"components": ["Block", "Cap"]}),
    );
    let origin = face_along(&mut s, &block, [0.0, 0.0, -1.0]);
    let target = face_along(&mut s, &base, [0.0, 0.0, 1.0]);
    run(
        &mut s,
        "assemble.joint",
        json!({"origin": {"face": origin}, "target": {"face": target}}),
    );
    // The cap stays on the block's top.
    let (lo, hi) = bbox(&mut s, &cap);
    near(lo[2], 12.0);
    near(hi[2], 13.0);
}

#[test]
fn as_built_joints_and_joint_origins() {
    let mut s = Session::new();
    let (base, block) = base_and_block(&mut s);
    // As built: about the world Z axis, from where it is.
    let r = run(
        &mut s,
        "assemble.as_built_joint",
        json!({"component": "Block", "target": "Z", "type": "revolute", "angle": "90 deg"}),
    );
    assert_eq!(r["feature"]["name"], "As-builtJoint1", "{r}");
    let (lo, hi) = bbox(&mut s, &block);
    near(lo[0], -4.0);
    near(hi[0], 0.0);
    near(lo[1], 100.0);
    near(hi[1], 110.0);
    // A joint origin 5 above the plate's top.
    let top = face_along(&mut s, &base, [0.0, 0.0, 1.0]);
    let r = run(
        &mut s,
        "assemble.joint_origin",
        json!({"at": {"face": top}, "offset": 5}),
    );
    let jo = r["feature"]["id"].as_u64().unwrap();
    near(r["feature"]["plane"]["origin"][2].as_f64().unwrap(), 15.0);
    let origin = face_along(&mut s, &block, [0.0, 0.0, -1.0]);
    run(
        &mut s,
        "assemble.joint",
        json!({"origin": {"face": origin}, "target": jo}),
    );
    near(bbox(&mut s, &block).0[2], 15.0);
}

mod audit;
mod perf;

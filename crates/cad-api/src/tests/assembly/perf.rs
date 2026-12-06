//! Timings of ASSEMBLE on large assemblies (`cargo test -p cad-api
//! assembly_perf -- --ignored --nocapture`): 500 components built through
//! the commands, regenerated, driven with contact and swept by a motion
//! study.

use super::super::run;
use crate::Session;
use serde_json::{Value, json};
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

/// The 'body/name' of the face of `body` whose normal is nearest `n`.
fn face(s: &mut Session, body: &str, n: [f64; 3]) -> String {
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

fn new_box(s: &mut Session, corner: [f64; 3], size: [f64; 3]) -> String {
    let r = run(s, "model.box", json!({"corner": corner, "size": size}));
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

/// A grounded plate with `n` blocks on it in a grid, each its own
/// component held by an as-built revolute joint about the plate's
/// middle: independent joints. Returns the first block's joint and the
/// per-command timings.
pub fn flat(s: &mut Session, n: usize) -> (u64, Vec<f64>) {
    let mut t = Vec::new();
    let side = (n as f64).sqrt().ceil() as usize;
    let plate = new_box(
        s,
        [0.0, 0.0, -5.0],
        [side as f64 * 20.0, side as f64 * 20.0, 5.0],
    );
    run(
        s,
        "component.create",
        json!({"bodies": [plate], "name": "Plate"}),
    );
    run(
        s,
        "component.edit",
        json!({"component": "Plate", "grounded": true}),
    );
    let t0 = Instant::now();
    let mut blocks = Vec::new();
    for i in 0..n {
        let (x, y) = (
            (i % side) as f64 * 20.0 + 5.0,
            (i / side) as f64 * 20.0 + 5.0,
        );
        let b = new_box(s, [x, y, 0.0], [10.0, 4.0, 6.0]);
        run(s, "component.create", json!({"bodies": [b.clone()]}));
        blocks.push(b);
    }
    t.push(ms(t0) / n as f64);
    let t0 = Instant::now();
    let mut first = 0;
    let plate_top = face(s, &plate, [0.0, 0.0, 1.0]);
    for i in 0..blocks.len() {
        let r = run(
            s,
            "assemble.as_built_joint",
            json!({"component": format!("Component{}", i + 2), "target": {"face": plate_top}, "type": "revolute"}),
        );
        if i == 0 {
            first = r["feature"]["id"].as_u64().unwrap();
        }
    }
    t.push(ms(t0) / n as f64);
    (first, t)
}

/// A chain of `n` links, each jointed (revolute) onto the top of the one
/// before: a deep dependency chain. Returns the first joint.
pub fn chain(s: &mut Session, n: usize) -> (u64, Vec<f64>) {
    let mut t = Vec::new();
    let t0 = Instant::now();
    let mut links = Vec::new();
    for i in 0..n {
        let b = new_box(s, [i as f64 * 20.0, 0.0, 0.0], [10.0, 4.0, 2.0]);
        run(s, "component.create", json!({"bodies": [b.clone()]}));
        links.push(b);
    }
    run(
        s,
        "component.edit",
        json!({"component": "Component1", "grounded": true}),
    );
    t.push(ms(t0) / n as f64);
    let t0 = Instant::now();
    let mut first = 0;
    for i in 1..n {
        let origin = face(s, &links[i], [0.0, 0.0, -1.0]);
        let target = face(s, &links[i - 1], [0.0, 0.0, 1.0]);
        let r = run(
            s,
            "assemble.joint",
            json!({"origin": {"face": origin}, "target": {"face": target}, "type": "revolute", "angle": "3 deg"}),
        );
        if i == 1 {
            first = r["feature"]["id"].as_u64().unwrap();
        }
    }
    t.push(ms(t0) / (n - 1) as f64);
    (first, t)
}

#[test]
#[ignore]
fn assembly_perf() {
    let n: usize = std::env::var("DEUTERIUMCAD_ASSEMBLY_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(500);
    // Flat: independent joints.
    let mut s = Session::new();
    let (j1, t) = flat(&mut s, n);
    eprintln!(
        "flat {n}: component.create {:.2} ms each, as-built joint {:.2} ms each",
        t[0], t[1]
    );
    let def = s.document.def().clone();
    let t0 = Instant::now();
    let mut fresh = cad_doc::Document::from_def(def);
    fresh.regenerate();
    eprintln!(
        "flat {n}: full regeneration {:.1} ms ({} bodies)",
        ms(t0),
        fresh.bodies().len()
    );
    let t0 = Instant::now();
    run(
        &mut s,
        "feature.edit",
        json!({"id": j1, "changes": {"angle": "30 deg"}}),
    );
    eprintln!("flat {n}: feature.edit of one joint {:.1} ms", ms(t0));
    let t0 = Instant::now();
    run(&mut s, "component.list", json!({}));
    eprintln!("flat {n}: component.list {:.1} ms", ms(t0));
    let t0 = Instant::now();
    run(&mut s, "assemble.drive", json!({"joint": j1, "value": 90}));
    eprintln!("flat {n}: drive, no contact {:.1} ms", ms(t0));
    run(&mut s, "assemble.contact", json!({"mode": "all"}));
    let t0 = Instant::now();
    let r = run(&mut s, "assemble.drive", json!({"joint": j1, "value": 180}));
    eprintln!(
        "flat {n}: drive, all contact {:.1} ms (stopped {})",
        ms(t0),
        r["stopped_by_contact"]
    );
    let t0 = Instant::now();
    run(
        &mut s,
        "assemble.motion_study",
        json!({"joint": j1, "from": 0, "to": 360, "steps": 24}),
    );
    eprintln!(
        "flat {n}: motion study, 24 steps, all contact {:.1} ms",
        ms(t0)
    );
    let t0 = Instant::now();
    let doc = &s.document;
    let mut k = 0usize;
    for c in doc.components() {
        k += doc.component_bodies(c.id).len();
    }
    for b in doc.bodies().keys() {
        k += doc.component_of(*b).map_or(0, |c| c.id as usize);
    }
    eprintln!(
        "flat {n}: per-body and per-component lookups (one browser frame) {:.2} ms ({k})",
        ms(t0)
    );

    // Chain: every joint depends on the one before.
    let mut s = Session::new();
    let (j1, t) = chain(&mut s, n);
    eprintln!(
        "chain {n}: component.create {:.2} ms each, joint {:.2} ms each",
        t[0], t[1]
    );
    let def = s.document.def().clone();
    let t0 = Instant::now();
    let mut fresh = cad_doc::Document::from_def(def);
    fresh.regenerate();
    eprintln!("chain {n}: full regeneration {:.1} ms", ms(t0));
    let t0 = Instant::now();
    run(&mut s, "assemble.drive", json!({"joint": j1, "value": 10}));
    eprintln!(
        "chain {n}: drive the first joint (everything after it moves) {:.1} ms",
        ms(t0)
    );
    let t0 = Instant::now();
    run(
        &mut s,
        "assemble.motion_study",
        json!({"joint": j1, "from": 0, "to": 90, "steps": 12}),
    );
    eprintln!("chain {n}: motion study, 12 steps {:.1} ms", ms(t0));
}

//! Model-mode selection through the commands (`solid-modify-construct.md`
//! 7.4-7.9, SEL-xx): the groups (`select.chain`, `select.loop`,
//! `select.tangent_faces`, `select.feature_faces`, `select.body_faces`), the
//! selection modes, the summary, Tangent Chain in a fillet, an extrude of
//! planar faces, Delete by context (`edit.delete`, `surface.delete_face`)
//! and light bulbs through undo and redo.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};

fn info(s: &mut Session, body: &str) -> Value {
    run(s, "body.info", json!({"body": body}))
}

fn volume(s: &mut Session, body: &str) -> f64 {
    let v = info(s, body);
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v["volume"].as_f64().unwrap()
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs()
}

/// A box at the origin; its body id.
fn block(s: &mut Session, size: [f64; 3]) -> String {
    let r = run(
        s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": size}),
    );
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

/// The 'body/name' of the face whose sample point is nearest `p`.
fn face_at(s: &mut Session, body: &str, p: [f64; 3]) -> String {
    let v = run(s, "body.faces", json!({"body": body}));
    let d = |f: &Value| -> f64 {
        (0..3)
            .map(|i| (f["point"][i].as_f64().unwrap() - p[i]).powi(2))
            .sum()
    };
    let f = v["faces"]
        .as_array()
        .unwrap()
        .iter()
        .min_by(|a, b| d(a).total_cmp(&d(b)))
        .unwrap();
    format!("{body}/{}", f["name"].as_str().unwrap())
}

/// The 'body/name' of the planar face facing `n` that lies at height `h`
/// along it.
fn face_facing(s: &mut Session, body: &str, n: [f64; 3], h: f64) -> String {
    let v = run(s, "body.faces", json!({"body": body}));
    let f = v["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| {
            let dot: f64 = (0..3)
                .map(|i| f["normal"][i].as_f64().unwrap() * n[i])
                .sum();
            let at: f64 = (0..3).map(|i| f["point"][i].as_f64().unwrap() * n[i]).sum();
            dot > 0.999 && (at - h).abs() < 1e-6
        })
        .unwrap_or_else(|| panic!("no face facing {n:?} at {h}: {v}"));
    format!("{body}/{}", f["name"].as_str().unwrap())
}

fn list(v: &Value, key: &str) -> Vec<String> {
    v[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect()
}

/// A 20 x 20 x 10 block with its vertical edge at x = y = 20 rounded by
/// 3 mm (one edge only); the body and the fillet's feature id.
fn rounded_block(s: &mut Session) -> (String, u64) {
    let b = block(s, [20.0, 20.0, 10.0]);
    let edge = edge_at(s, &b, [20.0, 20.0, 5.0]);
    let r = run(
        s,
        "model.fillet",
        json!({"edges": [edge], "radius": 3, "tangent_chain": false}),
    );
    (b, r["feature"]["id"].as_u64().unwrap())
}

#[test]
fn sel_6_7_a_tangent_chain_and_a_loop_of_a_rounded_block() {
    let mut s = Session::new();
    let (b, _) = rounded_block(&mut s);
    // The top edge along y = 20 runs into the round's arc, then into the
    // edge along x = 20: three edges, line, arc, line.
    let start = edge_at(&mut s, &b, [8.5, 20.0, 10.0]);
    let arc = edge_at(&mut s, &b, [19.1, 19.1, 10.0]);
    let other = edge_at(&mut s, &b, [20.0, 8.5, 10.0]);
    let v = run(&mut s, "select.chain", json!({"edges": [start.clone()]}));
    let edges = list(&v, "edges");
    assert_eq!(edges.len(), 3, "{v}");
    for e in [&start, &arc, &other] {
        assert!(edges.contains(e), "{e} in {edges:?}");
    }
    assert_eq!(edges[0], start, "the picked edge first");
    // The edges across the square corners are not tangent.
    let square = edge_at(&mut s, &b, [10.0, 0.0, 10.0]);
    let v = run(&mut s, "select.chain", json!({"edges": [square.clone()]}));
    assert_eq!(list(&v, "edges"), vec![square.clone()]);
    // The chain of the selected edge by default.
    run(&mut s, "select.set", json!({"edges": [start.clone()]}));
    let v = run(&mut s, "select.chain", json!({}));
    assert_eq!(list(&v, "edges").len(), 3);

    // The loop of the top face along an edge: four lines and the arc.
    let top = face_at(&mut s, &b, [10.0, 10.0, 10.0]);
    let v = run(
        &mut s,
        "select.loop",
        json!({"edge": square.clone(), "face": top.clone()}),
    );
    let ring = list(&v, "edges");
    assert_eq!(ring.len(), 5, "{v}");
    assert!(ring.contains(&arc) && ring.contains(&start) && ring.contains(&other));
    // The front face's loop along the same edge: four edges.
    let front = face_at(&mut s, &b, [10.0, 0.0, 5.0]);
    let v = run(
        &mut s,
        "select.loop",
        json!({"edge": square.clone(), "face": front}),
    );
    assert_eq!(list(&v, "edges").len(), 4);
    // An edge that does not bound the face is refused.
    let bottom = face_at(&mut s, &b, [10.0, 10.0, 0.0]);
    let r = execute(
        &mut s,
        "select.loop",
        &json!({"edge": square, "face": bottom}),
    );
    assert!(r.is_err(), "{r:?}");
}

#[test]
fn sel_8_9_tangent_feature_and_body_faces() {
    let mut s = Session::new();
    let (b, fillet) = rounded_block(&mut s);
    let round = face_at(&mut s, &b, [19.1, 19.1, 5.0]);
    let v = run(
        &mut s,
        "select.tangent_faces",
        json!({"faces": [round.clone()]}),
    );
    let faces = list(&v, "faces");
    assert_eq!(faces.len(), 3, "the round and the two walls it blends: {v}");
    assert_eq!(faces[0], round);
    let back = face_at(&mut s, &b, [10.0, 20.0, 5.0]);
    let right = face_at(&mut s, &b, [20.0, 10.0, 5.0]);
    assert!(faces.contains(&back) && faces.contains(&right));
    let top = face_at(&mut s, &b, [10.0, 10.0, 10.0]);
    assert!(!faces.contains(&top), "across a sharp edge");

    // The faces Fillet1 made: the round (named by the fillet).
    let v = run(
        &mut s,
        "select.feature_faces",
        json!({"faces": [round.clone()]}),
    );
    let made = list(&v, "faces");
    assert!(made.contains(&round), "{v}");
    assert!(
        made.iter().all(|f| f
            .split('/')
            .nth(1)
            .unwrap()
            .starts_with(&format!("{fillet}:"))),
        "{made:?}"
    );
    let v = run(
        &mut s,
        "select.feature_faces",
        json!({"feature": fillet, "body": b.clone()}),
    );
    assert_eq!(list(&v, "faces"), made);
    // Every face of the body: six and the round.
    let v = run(&mut s, "select.body_faces", json!({"bodies": [b.clone()]}));
    assert_eq!(list(&v, "faces").len(), 7);
    // From a selected edge's body.
    let e = edge_at(&mut s, &b, [10.0, 0.0, 10.0]);
    run(&mut s, "select.set", json!({"edges": [e]}));
    let v = run(&mut s, "select.body_faces", json!({}));
    assert_eq!(list(&v, "faces").len(), 7);
    // Unknown faces are refused and the selection stays.
    let before = run(&mut s, "select.get", json!({}));
    let r = execute(
        &mut s,
        "select.tangent_faces",
        &json!({"faces": [format!("{b}/9999:1")]}),
    );
    assert!(r.is_err());
    assert_eq!(run(&mut s, "select.get", json!({})), before);
}

#[test]
fn sel_10_modes_add_remove_and_toggle_and_the_summary() {
    let mut s = Session::new();
    let b = block(&mut s, [10.0, 10.0, 10.0]);
    let top = face_at(&mut s, &b, [5.0, 5.0, 10.0]);
    let front = face_at(&mut s, &b, [5.0, 0.0, 5.0]);
    let e1 = edge_at(&mut s, &b, [5.0, 0.0, 10.0]);
    let e2 = edge_at(&mut s, &b, [10.0, 5.0, 10.0]);
    run(&mut s, "select.set", json!({"faces": [top.clone()]}));
    let v = run(
        &mut s,
        "select.set",
        json!({"edges": [e1.clone(), e2.clone()], "mode": "add"}),
    );
    assert_eq!(list(&v, "faces"), vec![top.clone()]);
    assert_eq!(list(&v, "edges").len(), 2);
    assert_eq!(v["summary"], "1 face, 2 edges");
    let v = run(
        &mut s,
        "select.set",
        json!({"edges": [e1.clone()], "mode": "remove"}),
    );
    assert_eq!(list(&v, "edges"), vec![e2.clone()]);
    let v = run(
        &mut s,
        "select.set",
        json!({"faces": [top.clone(), front.clone()], "mode": "toggle"}),
    );
    assert_eq!(list(&v, "faces"), vec![front.clone()], "{v}");
    // Replace (the default) drops the rest.
    let v = run(&mut s, "select.set", json!({"faces": [top.clone()]}));
    assert_eq!(v["summary"], "1 face");
    assert!(list(&v, "edges").is_empty());
    // The groups add too.
    let v = run(
        &mut s,
        "select.chain",
        json!({"edges": [e1.clone()], "mode": "add"}),
    );
    assert_eq!(list(&v, "faces"), vec![top.clone()]);
    assert_eq!(list(&v, "edges"), vec![e1.clone()]);
    let v = run(
        &mut s,
        "select.chain",
        json!({"edges": [e1.clone()], "mode": "remove"}),
    );
    assert!(list(&v, "edges").is_empty());
    // A bad mode is refused.
    assert!(
        execute(
            &mut s,
            "select.set",
            &json!({"faces": [top], "mode": "maybe"})
        )
        .is_err()
    );
    let v = run(&mut s, "select.clear", json!({}));
    assert_eq!(v["summary"], "");
}

#[test]
fn sel_14_a_fillet_takes_the_tangent_chain_unless_told_not_to() {
    let mut s = Session::new();
    let (b, round) = rounded_block(&mut s);
    let start = edge_at(&mut s, &b, [8.5, 20.0, 10.0]);
    let before = volume(&mut s, &b);
    // Tangent Chain off: one straight edge, (1 - π/4) r² L.
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": [start.clone()], "radius": 1, "tangent_chain": false}),
    );
    let id = r["feature"]["id"].as_u64().unwrap();
    let one = volume(&mut s, &b);
    let want = before - (1.0 - std::f64::consts::PI / 4.0) * 17.0;
    assert!(rel(one, want) < 1e-3, "{one} vs {want}");
    // On (the default when made, and through feature.edit): the line, the
    // arc and the line beyond it are rounded.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"tangent_chain": true}}),
    );
    let st = run(&mut s, "feature.get", json!({"id": id}));
    assert_eq!(st["status"], "ok", "{st}");
    let chain = volume(&mut s, &b);
    let longer = before - (1.0 - std::f64::consts::PI / 4.0) * 34.0;
    assert!(
        chain < one - 1.0 && chain < longer + 2.0,
        "chain {chain}, one edge {one}, two lines {longer}"
    );
    // Undo the edit: one edge again.
    run(&mut s, "document.undo", json!({}));
    assert!(rel(volume(&mut s, &b), one) < 1e-9);
    // A fillet made without the flag chains.
    run(&mut s, "document.undo", json!({}));
    run(
        &mut s,
        "model.fillet",
        json!({"edges": [start], "radius": 1}),
    );
    assert!(rel(volume(&mut s, &b), chain) < 1e-6);
    // G-13: the chain is found again whenever the design regenerates.
    // Without the round upstream the edge runs the whole top (20 mm) and
    // has no tangent neighbour; with it back, the chain is three edges again.
    run(
        &mut s,
        "feature.suppress",
        json!({"id": round, "suppressed": true}),
    );
    let plain = 2000.0 * 2.0 - (1.0 - std::f64::consts::PI / 4.0) * 20.0;
    assert!(
        rel(volume(&mut s, &b), plain) < 1e-3,
        "{}",
        volume(&mut s, &b)
    );
    run(
        &mut s,
        "feature.suppress",
        json!({"id": round, "suppressed": false}),
    );
    assert!(rel(volume(&mut s, &b), chain) < 1e-6);
}

#[test]
fn sel_13_a_fillet_takes_the_edges_of_a_face() {
    let mut s = Session::new();
    let b = block(&mut s, [20.0, 20.0, 10.0]);
    let top = face_at(&mut s, &b, [10.0, 10.0, 10.0]);
    let r = run(&mut s, "model.fillet", json!({"faces": [top], "radius": 1}));
    let id = r["feature"]["id"].as_u64().unwrap();
    let f = run(&mut s, "feature.get", json!({"id": id}));
    assert_eq!(
        f["definition"]["Blend"]["edges"].as_array().map(Vec::len),
        Some(4),
        "{f}"
    );
    // The selected face does the same.
    run(&mut s, "document.undo", json!({}));
    let top = face_at(&mut s, &b, [10.0, 10.0, 10.0]);
    run(&mut s, "select.set", json!({"faces": [top]}));
    let r = run(&mut s, "model.chamfer", json!({"distance": 1}));
    assert!(r["feature"]["id"].as_u64().is_some());
    assert!(volume(&mut s, &b) < 4000.0);
}

#[test]
fn sel_19_an_extrude_of_planar_faces_grows_the_body() {
    let mut s = Session::new();
    let b = block(&mut s, [20.0, 10.0, 5.0]);
    let top = face_at(&mut s, &b, [10.0, 5.0, 5.0]);
    let r = run(
        &mut s,
        "model.extrude",
        json!({"faces": [top.clone()], "distance": 3}),
    );
    assert!(r["feature"]["id"].as_u64().is_some(), "{r}");
    // Joined to the block (one body), along the face's outward normal.
    let bodies = run(&mut s, "body.list", json!({}));
    assert_eq!(bodies["bodies"].as_array().unwrap().len(), 1, "{bodies}");
    assert!(rel(volume(&mut s, &b), 1000.0 + 600.0) < 1e-6);
    let bb = &info(&mut s, &b)["bbox"];
    assert!((bb["max"][2].as_f64().unwrap() - 8.0).abs() < 1e-9, "{bb}");
    // The bottom face goes down.
    run(&mut s, "document.undo", json!({}));
    let bottom = face_at(&mut s, &b, [10.0, 5.0, 0.0]);
    run(
        &mut s,
        "model.extrude",
        json!({"faces": [bottom], "distance": 2}),
    );
    let bb = &info(&mut s, &b)["bbox"];
    assert!((bb["min"][2].as_f64().unwrap() + 2.0).abs() < 1e-9, "{bb}");
    run(&mut s, "document.undo", json!({}));

    // A face with a hole keeps its hole.
    let r = run(
        &mut s,
        "model.cylinder",
        json!({"base": [10.0, 5.0, -1.0], "axis": [0, 0, 1], "radius": 2, "height": 7}),
    );
    let c = r["feature"]["created"][0].as_str().unwrap().to_string();
    run(
        &mut s,
        "model.combine",
        json!({"target": b.clone(), "tools": [c], "operation": "cut"}),
    );
    let holed = volume(&mut s, &b);
    let top = face_facing(&mut s, &b, [0.0, 0.0, 1.0], 5.0);
    run(
        &mut s,
        "model.extrude",
        json!({"faces": [top], "distance": 4}),
    );
    let area = 200.0 - std::f64::consts::PI * 4.0;
    // The display tessellation of the hole is coarser than the circle.
    assert!(
        rel(volume(&mut s, &b), holed + area * 4.0) < 5e-3,
        "{} vs {}",
        volume(&mut s, &b),
        holed + area * 4.0
    );

    // A curved face is refused, and nothing is added.
    let n = run(&mut s, "feature.list", json!({}))["features"]
        .as_array()
        .unwrap()
        .len();
    let faces = run(&mut s, "body.faces", json!({"body": b.clone()}));
    let wall = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["radius"].is_number())
        .map(|f| format!("{b}/{}", f["name"].as_str().unwrap()))
        .expect("the hole's wall");
    let r = execute(
        &mut s,
        "model.extrude",
        &json!({"faces": [wall], "distance": 1}),
    );
    assert!(r.unwrap_err().to_string().contains("planar"));
    let m = run(&mut s, "feature.list", json!({}))["features"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(n, m);
}

#[test]
fn sel_19_the_selected_face_is_extruded_and_the_dialog_can_pick_another() {
    let mut s = Session::new();
    let b = block(&mut s, [20.0, 10.0, 5.0]);
    let top = face_at(&mut s, &b, [10.0, 5.0, 5.0]);
    run(&mut s, "select.set", json!({"faces": [top.clone()]}));
    let r = run(&mut s, "model.extrude", json!({"distance": 2}));
    let id = r["feature"]["id"].as_u64().unwrap();
    assert!(rel(volume(&mut s, &b), 1400.0) < 1e-6);
    // feature.edit takes faces of the body as it is before the extrude
    // (the top face is inside the joined body now).
    let side = face_at(&mut s, &b, [20.0, 5.0, 2.5]);
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"faces": [top, side]}}),
    );
    assert!(rel(volume(&mut s, &b), 1000.0 + 400.0 + 100.0) < 1e-6);
}

/// A sheet: a box unstitched, one of its faces.
#[test]
fn sel_22_delete_removes_a_surface_face_and_a_solid_face_on_the_surface_tab() {
    let mut s = Session::new();
    let b = block(&mut s, [10.0, 10.0, 10.0]);
    let top = face_at(&mut s, &b, [5.0, 5.0, 10.0]);
    // On the SOLID tab a solid's face is refused, and nothing changes.
    run(&mut s, "select.set", json!({"faces": [top.clone()]}));
    let depth = s.document.undo_depth();
    let n = s.document.features().len();
    let e = execute(&mut s, "edit.delete", &json!({})).unwrap_err();
    assert!(e.to_string().contains("SURFACE"), "{e}");
    assert_eq!(s.document.undo_depth(), depth);
    assert_eq!(s.document.features().len(), n);
    // On the SURFACE tab it goes, without healing: the box is an open
    // surface of five faces, the same body.
    let v = run(&mut s, "edit.delete", json!({"surface": true}));
    assert_eq!(v["face_features"].as_array().unwrap().len(), 1, "{v}");
    let i = info(&mut s, &b);
    assert_eq!(i["faces"], 5);
    assert_eq!(i["body_type"], "surface");
    assert_eq!(i["validation_issues"], json!([]), "{i}");
    assert_eq!(s.document.features().len(), n + 1);
    // A face of the surface body now: Delete on any tab.
    let side = face_at(&mut s, &b, [5.0, 0.0, 5.0]);
    run(&mut s, "select.set", json!({"faces": [side]}));
    run(&mut s, "edit.delete", json!({}));
    assert_eq!(info(&mut s, &b)["faces"], 4);
    // One undo per Delete.
    run(&mut s, "document.undo", json!({}));
    assert_eq!(info(&mut s, &b)["faces"], 5);
    run(&mut s, "document.undo", json!({}));
    let i = info(&mut s, &b);
    assert_eq!(
        (i["faces"].clone(), i["body_type"].clone()),
        (json!(6), json!("solid"))
    );
    // surface.delete_face does the same; every face is refused.
    let all = run(&mut s, "select.body_faces", json!({"bodies": [b.clone()]}));
    let r = execute(
        &mut s,
        "surface.delete_face",
        &json!({"faces": all["faces"]}),
    );
    assert!(r.is_err());
    assert_eq!(info(&mut s, &b)["faces"], 6);
    let top = face_at(&mut s, &b, [5.0, 5.0, 10.0]);
    run(&mut s, "surface.delete_face", json!({"faces": [top]}));
    assert_eq!(info(&mut s, &b)["faces"], 5);
}

#[test]
fn sel_21_24_25_delete_bodies_features_and_edges() {
    let mut s = Session::new();
    let a = block(&mut s, [10.0, 10.0, 10.0]);
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [20.0, 0.0, 0.0], "size": [5, 5, 5]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    // Two bodies: a Remove each, one undo step.
    run(
        &mut s,
        "select.set",
        json!({"bodies": [a.clone(), b.clone()]}),
    );
    let depth = s.document.undo_depth();
    let v = run(&mut s, "edit.delete", json!({}));
    assert_eq!(v["bodies"].as_array().unwrap().len(), 2, "{v}");
    assert!(s.document.bodies().is_empty());
    assert_eq!(s.document.undo_depth(), depth + 1);
    run(&mut s, "document.undo", json!({}));
    assert_eq!(s.document.bodies().len(), 2);

    // Only edges: refused.
    let e = edge_at(&mut s, &a, [5.0, 0.0, 10.0]);
    run(&mut s, "select.set", json!({"edges": [e]}));
    let err = execute(&mut s, "edit.delete", &json!({})).unwrap_err();
    assert!(err.to_string().contains("edges cannot be deleted"), "{err}");

    // A sketch an extrude uses: refused naming the extrude, then deleted
    // with it in one undo step.
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [40, 0], "corner2": [50, 10]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let ex = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sk, "distance": 2}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    run(&mut s, "select.set", json!({"features": [sk]}));
    let err = execute(&mut s, "edit.delete", &json!({})).unwrap_err();
    assert!(err.to_string().contains("Extrude1"), "{err}");
    assert!(s.document.feature(cad_doc::FeatureId(sk as u32)).is_some());
    let depth = s.document.undo_depth();
    let v = run(&mut s, "edit.delete", json!({"dependents": true}));
    assert_eq!(v["features"].as_array().unwrap().len(), 2, "{v}");
    assert!(s.document.feature(cad_doc::FeatureId(ex as u32)).is_none());
    assert_eq!(s.document.undo_depth(), depth + 1);
    run(&mut s, "document.undo", json!({}));
    assert!(s.document.feature(cad_doc::FeatureId(ex as u32)).is_some());
    // A feature nothing depends on goes at once.
    run(&mut s, "select.set", json!({"features": [ex]}));
    run(&mut s, "edit.delete", json!({}));
    assert!(s.document.feature(cad_doc::FeatureId(ex as u32)).is_none());

    // Nothing selected: refused.
    run(&mut s, "select.clear", json!({}));
    assert!(execute(&mut s, "edit.delete", &json!({})).is_err());

    // In a sketch: its geometry.
    run(&mut s, "sketch.activate", json!({"id": sk}));
    let ents = run(&mut s, "sketch.info", json!({}))["entities"]
        .as_array()
        .unwrap()
        .len();
    let line = run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 30], "end": [10, 30]}),
    );
    let id = line["entities"][0].as_u64().unwrap();
    run(&mut s, "select.set", json!({"entities": [id]}));
    run(&mut s, "edit.delete", json!({}));
    let after = run(&mut s, "sketch.info", json!({}))["entities"]
        .as_array()
        .unwrap()
        .len();
    assert!(after <= ents, "{after} entities after, {ents} before");
}

#[test]
fn sel_27_a_light_bulb_holds_through_undo_and_redo() {
    let mut s = Session::new();
    let a = block(&mut s, [10.0, 10.0, 10.0]);
    run(
        &mut s,
        "body.visibility",
        json!({"body": a.clone(), "visible": false}),
    );
    run(
        &mut s,
        "model.box",
        json!({"corner": [20.0, 0.0, 0.0], "size": [5, 5, 5]}),
    );
    run(
        &mut s,
        "body.visibility",
        json!({"body": a.clone(), "visible": true}),
    );
    let hidden = |s: &Session| {
        s.document
            .is_body_hidden(crate::parse_body_id(&json!(a.clone())).unwrap())
    };
    run(&mut s, "document.undo", json!({}));
    assert!(!hidden(&s), "undo does not hide a body the user showed");
    run(&mut s, "document.redo", json!({}));
    assert!(!hidden(&s), "nor does redo");
    // Hidden after an edit: undoing the edit keeps it hidden.
    run(
        &mut s,
        "body.visibility",
        json!({"body": a.clone(), "visible": false}),
    );
    run(&mut s, "document.undo", json!({}));
    assert!(hidden(&s));
    run(&mut s, "document.redo", json!({}));
    assert!(hidden(&s));

    // A sketch the extrude hid comes back when the extrude is undone.
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [40, 0], "corner2": [50, 10]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    run(
        &mut s,
        "model.extrude",
        json!({"sketch": sk, "distance": 2}),
    );
    let sk = cad_doc::FeatureId(sk as u32);
    assert!(s.document.is_feature_hidden(sk), "auto hide");
    run(&mut s, "document.undo", json!({}));
    assert!(!s.document.is_feature_hidden(sk));
    run(&mut s, "document.redo", json!({}));
    assert!(s.document.is_feature_hidden(sk));
}

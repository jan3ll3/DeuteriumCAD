//! SOLID > MODIFY > Fillet and Chamfer through the commands.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};
use std::f64::consts::PI;

fn volume(s: &mut Session, body: &str) -> f64 {
    let v = run(s, "body.info", json!({"body": body}));
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v["volume"].as_f64().unwrap()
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

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs()
}

#[test]
fn shared_asymmetric_and_deformed_corners_survive_save_edit_and_undo() {
    for deform in [false, true] {
        let mut s = Session::new();
        let r = run(
            &mut s,
            "model.box",
            json!({"corner":[0,0,0],"size":[80,50,10]}),
        );
        let b = r["feature"]["created"][0].as_str().unwrap().to_string();
        let id = crate::parse_body_id(&json!(b)).unwrap();
        let edges: Vec<_> = s
            .document
            .body(id)
            .unwrap()
            .edges
            .iter()
            .map(|(_, e)| format!("{b}/{}", crate::name_to_string(e.name)))
            .collect();
        let args = if deform {
            json!({"edges":edges,"radius":30,"deform_beyond_limit":true})
        } else {
            json!({"edges":edges,"radius":2,"length2":1})
        };
        let r = run(&mut s, "model.fillet", args);
        let feature = r["feature"]["id"].clone();
        assert_eq!(
            r["feature"]["metrics"]["blend_deformed"],
            if deform { 1.0 } else { 0.0 },
            "{r}"
        );
        let original = volume(&mut s, &b);
        let body = s.document.body(id).unwrap();
        let step = cad_io::write_step(
            &[("Corner blend".to_string(), body.as_ref())],
            &cad_io::StepOptions::default(),
        );
        let imported = cad_io::read_step(&step, cad_math::Tolerance::default()).unwrap();
        assert_eq!(imported.bodies.len(), 1);
        assert!(
            cad_brep::validate(&imported.bodies[0].body).is_empty(),
            "{:?}",
            imported.warnings
        );
        let imported_volume = cad_brep::mass_props(&cad_brep::tessellate(
            &imported.bodies[0].body,
            &cad_geom::TessTol::fine(),
        ))
        .volume;
        assert!(rel(imported_volume, original) < 1e-3);
        let text = s.document.to_ron().unwrap();
        let mut restored = Session::new();
        restored.document = cad_doc::Document::from_ron(&text).unwrap();
        restored.regenerate();
        assert!(rel(volume(&mut restored, &b), original) < 1e-6);
        run(
            &mut restored,
            "feature.edit",
            json!({"id":feature,"changes":{"radius":3}}),
        );
        assert!((volume(&mut restored, &b) - original).abs() > 1.0);
        run(&mut restored, "document.undo", json!({}));
        assert!(rel(volume(&mut restored, &b), original) < 1e-6);
    }
}

#[test]
fn two_length_fillets_persist_edit_flip_and_have_independent_handles() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0,0,0], "size": [80,50,10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let edge = edge_at(&mut s, &b, [0.0, 0.0, 5.0]);
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": [edge], "type": "two_lengths", "radius": "4 mm", "length2": "2 mm"}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let id = r["feature"]["id"].clone();
    let v = volume(&mut s, &b);
    assert!(rel(v, 40000.0 - (1.0 - PI / 4.0) * 4.0 * 2.0 * 10.0) < 1e-4);
    let h = run(&mut s, "feature.handles", json!({"id": id}));
    let handles = h["handles"].as_array().unwrap();
    assert_eq!(handles.len(), 2);
    assert_eq!(handles[0]["key"], "radius");
    assert_eq!(handles[1]["key"], "length2");
    assert_eq!(handles[0]["value"], 4.0);
    assert_eq!(handles[1]["value"], 2.0);
    let original_axis = handles[0]["axis"].clone();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"flip": true}}),
    );
    let flipped = run(&mut s, "feature.handles", json!({"id": id}));
    assert_eq!(flipped["handles"][1]["axis"], original_axis);
    assert!(rel(volume(&mut s, &b), v) < 1e-6);
    let text = s.document.to_ron().unwrap();
    let mut restored = Session::new();
    restored.document = cad_doc::Document::from_ron(&text).unwrap();
    restored.regenerate();
    assert!(rel(volume(&mut restored, &b), v) < 1e-6);
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"length2": "3 mm"}}),
    );
    assert!(volume(&mut s, &b) < v);
    run(&mut s, "document.undo", json!({}));
    assert!(rel(volume(&mut s, &b), v) < 1e-6);
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"type": "radius"}}),
    );
    let hs = run(&mut s, "feature.handles", json!({"id": id}));
    assert_eq!(hs["handles"].as_array().unwrap().len(), 1);
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"type": "two_lengths", "radius": 200, "length2": 100}}),
    );
    let hs = run(&mut s, "feature.handles", json!({"id": id}));
    let first = hs["handles"][0]["value"].as_f64().unwrap();
    let second = hs["handles"][1]["value"].as_f64().unwrap();
    assert!(first < 200.0 && first > 0.0);
    assert!((second / first - 0.5).abs() < 1e-6);
}

#[test]
fn two_length_fillet_expressions_follow_parameter_updates_and_renames() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0,0,0], "size": [80,50,10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let edge = edge_at(&mut s, &b, [0.0, 0.0, 5.0]);
    run(
        &mut s,
        "parameter.set",
        json!({"name": "reach", "expression": "2 mm"}),
    );
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": [edge], "radius": 4, "length2": "reach"}),
    );
    let id = r["feature"]["id"].clone();
    let v = volume(&mut s, &b);
    run(
        &mut s,
        "parameter.rename",
        json!({"old": "reach", "new": "reach2"}),
    );
    assert!(rel(volume(&mut s, &b), v) < 1e-6);
    run(
        &mut s,
        "parameter.set",
        json!({"name": "reach2", "expression": "3 mm"}),
    );
    let h = run(&mut s, "feature.handles", json!({"id": id}));
    assert_eq!(h["handles"][1]["value"], 3.0);
    assert!(
        rel(
            volume(&mut s, &b),
            40000.0 - (1.0 - PI / 4.0) * 4.0 * 3.0 * 10.0
        ) < 1e-4
    );
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"type": "radius"}}),
    );
    let old = s.document.to_ron().unwrap().replace("length2: None,", "");
    let mut restored = Session::new();
    restored.document = cad_doc::Document::from_ron(&old).unwrap();
    restored.regenerate();
    assert!(rel(volume(&mut restored, &b), volume(&mut s, &b)) < 1e-6);
}

#[test]
fn two_length_fillets_reject_conflicting_modes_and_invalid_lengths() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0,0,0], "size": [80,50,10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let edge = edge_at(&mut s, &b, [0.0, 0.0, 5.0]);
    for extra in [
        json!({"chord": true}),
        json!({"radii": [[0, 2], [1, 4]]}),
        json!({"type": "unknown"}),
        json!({"length2": 0}),
        json!({"length2": "45 deg"}),
    ] {
        let mut args = json!({"edges": [edge], "radius": 4, "length2": 2});
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        assert!(execute(&mut s, "model.fillet", &args).is_err());
    }
    let checked = run(
        &mut s,
        "model.fillet",
        json!({"edges": [edge], "radius": 4, "length2": 2, "check": true}),
    );
    assert_eq!(checked["fits"], true, "{checked}");
}

#[test]
fn capped_sizes_and_nonstandard_curves_survive_save_edit_and_undo() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0,0,0], "size": [80,50,10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let edge = edge_at(&mut s, &b, [0.0, 0.0, 5.0]);
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": [edge], "radius": 100, "deform_beyond_limit": true}),
    );
    assert_eq!(r["feature"]["status"], "warning", "{r}");
    let id = r["feature"]["id"].clone();
    let requested = r["feature"]["metrics"]["blend_requested_size"]
        .as_f64()
        .unwrap();
    let used = r["feature"]["metrics"]["blend_applied_size"]
        .as_f64()
        .unwrap();
    assert_eq!(requested, 100.0);
    assert!(used > 49.0 && used <= 50.0);
    assert_eq!(r["feature"]["metrics"]["blend_deformed"], 1.0);
    let v = volume(&mut s, &b);
    let text = s.document.to_ron().unwrap();
    let mut restored = Session::new();
    restored.document = cad_doc::Document::from_ron(&text).unwrap();
    restored.regenerate();
    assert!(rel(volume(&mut restored, &b), v) < 1e-6);
    let r = run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"deform_beyond_limit": false, "radius": 8}}),
    );
    assert_eq!(r["feature"]["metrics"]["blend_deformed"], 0.0);
    assert!(volume(&mut s, &b) > v);
    let h = run(&mut s, "feature.handles", json!({"id": id}));
    assert!(h["handles"][0]["value"].as_f64().unwrap() <= 50.0, "{h}");
    assert!(
        h["handles"][0]["max"].is_null(),
        "an ordinary fitting radius is unrestricted: {h}"
    );
    run(&mut s, "document.undo", json!({}));
    assert!(rel(volume(&mut s, &b), v) < 1e-6);
    let r = run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"radius": 200, "deform_beyond_limit": true}}),
    );
    assert_eq!(r["feature"]["metrics"]["blend_deformed"], 1.0, "{r}");
    assert!(volume(&mut s, &b) < v);
}

#[test]
fn standard_oversized_radius_is_capped_by_default_and_the_handle_reports_it() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.cylinder",
        json!({"base": [0,0,0], "radius": 10, "height": 30}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let edge = edge_at(&mut s, &b, [-10.0, 0.0, 30.0]);
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": [edge], "radius": 15}),
    );
    assert_eq!(r["feature"]["status"], "warning", "{r}");
    let applied = r["feature"]["metrics"]["blend_applied_size"]
        .as_f64()
        .unwrap();
    assert!(applied > 9.9 && applied <= 10.0);
    assert!(volume(&mut s, &b) > 0.0);
    let h = run(&mut s, "feature.handles", json!({"id": r["feature"]["id"]}));
    assert!((h["handles"][0]["value"].as_f64().unwrap() - applied).abs() < 1e-6);
    assert!((h["handles"][0]["max"].as_f64().unwrap() - applied).abs() < 1e-6);
}

#[test]
fn resolve_overlaps_survives_edit_save_and_undo() {
    for (command, size_key) in [("model.chamfer", "distance"), ("model.fillet", "radius")] {
        let mut s = Session::new();
        let r = run(
            &mut s,
            "model.box",
            json!({"corner": [0, 0, 0], "size": [20, 50, 10]}),
        );
        let b = r["feature"]["created"][0].as_str().unwrap().to_string();
        let edges = [
            edge_at(&mut s, &b, [0.0, 0.0, 5.0]),
            edge_at(&mut s, &b, [20.0, 0.0, 5.0]),
        ];
        let args = json!({"edges": edges, size_key: 12, "resolve_overlaps": true, "check": true});
        let checked = run(&mut s, command, args.clone());
        assert_eq!(checked["fits"], true, "{checked}");
        assert_eq!(s.document.features().len(), 1, "check adds nothing");
        let mut args = args;
        args["check"] = json!(false);
        let r = run(&mut s, command, args);
        assert_eq!(r["feature"]["status"], "ok", "{r}");
        let id = r["feature"]["id"].clone();
        let v = volume(&mut s, &b);
        assert!(v > 0.0 && v < 10000.0);
        let text = s.document.to_ron().unwrap();
        let mut restored = Session::new();
        restored.document = cad_doc::Document::from_ron(&text).unwrap();
        restored.regenerate();
        assert!(rel(volume(&mut restored, &b), v) < 1e-6);
        assert!(
            matches!(&restored.document.features()[1].kind, cad_doc::FeatureKind::Blend(f) if f.resolve_overlaps)
        );
        let r = run(
            &mut s,
            "feature.edit",
            json!({"id": id, "changes": {size_key: 8, "resolve_overlaps": false}}),
        );
        assert_eq!(r["feature"]["status"], "ok", "{r}");
        assert!(volume(&mut s, &b) > v);
        run(&mut s, "document.undo", json!({}));
        assert!(rel(volume(&mut s, &b), v) < 1e-6);
        run(&mut s, "document.undo", json!({}));
        assert!(rel(volume(&mut s, &b), 10000.0) < 1e-6);
    }
}

#[test]
fn fillet_then_chamfer_a_box_and_edit_the_radius() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [10, 10, 10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let top = edge_at(&mut s, &b, [10.0, 5.0, 10.0]);
    let r = run(&mut s, "model.fillet", json!({"edges": [top], "radius": 2}));
    assert_eq!(r["feature"]["name"], "Fillet1", "{r}");
    let fillet = r["feature"]["id"].clone();
    // The display tessellation is coarser than the analytic arc.
    let want = 1000.0 - (4.0 - PI) * 10.0;
    assert!(
        rel(volume(&mut s, &b), want) < 5e-3,
        "{}",
        volume(&mut s, &b)
    );
    // A chamfer on a vertical edge of the filleted body.
    let side = edge_at(&mut s, &b, [0.0, 0.0, 5.0]);
    let r = run(
        &mut s,
        "model.chamfer",
        json!({"edges": [side], "distance": 1}),
    );
    assert_eq!(r["feature"]["name"], "Chamfer1", "{r}");
    let want = want - 0.5 * 10.0;
    assert!(
        rel(volume(&mut s, &b), want) < 5e-3,
        "{}",
        volume(&mut s, &b)
    );
    // Editing the fillet regenerates the chamfer after it.
    run(
        &mut s,
        "feature.edit",
        json!({"id": fillet, "changes": {"radius": 3}}),
    );
    let want = 1000.0 - (9.0 - PI * 9.0 / 4.0) * 10.0 - 5.0;
    assert!(
        rel(volume(&mut s, &b), want) < 5e-3,
        "{}",
        volume(&mut s, &b)
    );
    // One undo step removes the chamfer.
    run(&mut s, "document.undo", json!({}));
    run(&mut s, "document.undo", json!({}));
    let want = 1000.0 - (4.0 - PI) * 10.0;
    assert!(
        rel(volume(&mut s, &b), want) < 5e-3,
        "{}",
        volume(&mut s, &b)
    );
}

#[test]
fn chamfer_two_distances_and_bad_input() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [10, 10, 10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let top = edge_at(&mut s, &b, [10.0, 5.0, 10.0]);
    run(
        &mut s,
        "model.chamfer",
        json!({"edges": [top.clone()], "type": "two_distances", "distance": 1, "distance2": 3}),
    );
    assert!(rel(volume(&mut s, &b), 1000.0 - 15.0) < 1e-6);
    assert!(
        execute(
            &mut s,
            "model.chamfer",
            &json!({"edges": [top.clone()], "type": "two_distances", "distance": 1})
        )
        .is_err()
    );
    assert!(execute(&mut s, "model.fillet", &json!({"radius": 1})).is_err());
}

/// A block whose back wall is a control-point spline, extruded through
/// the commands; returns the body and the 'body/name' of the spline
/// wall's top edge.
fn spline_block(s: &mut Session) -> (String, String) {
    run(s, "sketch.create", json!({"plane": "XY"}));
    for (a, b) in [
        ([0.0, 0.0], [60.0, 0.0]),
        ([60.0, 0.0], [60.0, 30.0]),
        ([0.0, 30.0], [0.0, 0.0]),
    ] {
        run(s, "sketch.line", json!({"start": a, "end": b}));
    }
    let r = run(
        s,
        "sketch.spline",
        json!({
            "mode": "control_point",
            "degree": 3,
            "points": [[60, 30], [50, 30], [40, 37], [20, 23], [10, 30], [0, 30]],
        }),
    );
    assert_eq!(r["profiles"], 1, "{r}");
    let r = run(s, "model.extrude", json!({"distance": "15"}));
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let edge = edge_at(s, &body, [30.0, 30.0, 15.0]);
    (body, edge)
}

/// FIL-01/04 through the document: the spline edge between the top and
/// the NURBS wall is filleted directly; a feature after it that refers
/// to the trimmed top face still finds it after the radius is edited.
#[test]
fn a_spline_edge_fillet_keeps_references_through_regeneration() {
    let mut s = Session::new();
    let (body, edge) = spline_block(&mut s);
    let v0 = volume(&mut s, &body);
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": [edge], "radius": 2, "tangent_chain": false}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let fillet = r["feature"]["id"].clone();
    let v1 = volume(&mut s, &body);
    assert!(v1 < v0 && v1 > v0 - 2.0 * 2.0 * 70.0, "{v0} -> {v1}");
    // The top face, by name, after the fillet trimmed it.
    let faces = run(&mut s, "body.faces", json!({"body": body}));
    let top = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["normal"][2].as_f64().unwrap() > 0.99)
        .map(|f| format!("{body}/{}", f["name"].as_str().unwrap()))
        .unwrap();
    assert_eq!(faces["faces"].as_array().unwrap().len(), 7, "{faces}");
    // A sketch on that face and a hole cut from it refer to it by name.
    run(&mut s, "sketch.create", json!({"plane": top}));
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [20, 10], "radius": 3}),
    );
    let r = run(
        &mut s,
        "model.extrude",
        json!({"distance": "-5", "operation": "cut"}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let v2 = volume(&mut s, &body);
    assert!(v2 < v1, "{v1} -> {v2}");
    // A larger radius: both features regenerate, nothing is lost.
    let r = run(
        &mut s,
        "feature.edit",
        json!({"id": fillet, "changes": {"radius": "3"}}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let d = run(&mut s, "document.info", json!({}));
    assert_eq!(d["problems"], json!([]), "{d}");
    let v3 = volume(&mut s, &body);
    assert!(v3 < v2, "{v2} -> {v3}");
}

/// FIL-07/CHM-05: `check: true` adds nothing and reports the fit, the
/// limit and the chains; a radius past the limit fails naming it.
#[test]
fn check_reports_the_limit_without_adding_a_feature() {
    let mut s = Session::new();
    let (body, edge) = spline_block(&mut s);
    let before = run(&mut s, "document.info", json!({}))["features"]
        .as_array()
        .unwrap()
        .len();
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": [edge.clone()], "radius": 2, "check": true}),
    );
    assert_eq!(r["check"], true);
    assert_eq!(r["fits"], true, "{r}");
    let max = r["edges"][0]["max_radius"].as_f64().unwrap();
    assert!(max > 2.0 && max < 15.0, "{r}");
    assert_eq!(r["chains"].as_array().unwrap().len(), 1);
    let after = run(&mut s, "document.info", json!({}))["features"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(before, after, "check adds no feature");
    let r = run(
        &mut s,
        "model.chamfer",
        json!({"edges": [edge.clone()], "distance": 2, "check": true}),
    );
    assert_eq!(r["fits"], true, "{r}");
    assert!(r["edges"][0]["max_distance"].as_f64().unwrap() > 2.0);
    // Past the limit: the error names the edge and the largest radius.
    let err = execute(
        &mut s,
        "model.fillet",
        &json!({"edges": [edge.clone()], "radius": max * 1.5, "tangent_chain": false, "auto_limit": false}),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("largest radius"), "{err}");
    assert!(err.contains("does not fit"), "{err}");
    let _ = body;
}

/// FIL-10/11 through the command: a chord-length fillet checked, then a
/// variable radius (list or text form) with its transition.
#[test]
fn variable_radius_and_chord_through_the_command() {
    use std::f64::consts::PI;
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [80, 50, 10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let top = edge_at(&mut s, &b, [40.0, 0.0, 10.0]);
    let section = 1.0 - PI / 4.0;
    // Chord: `check` reports the chord's limit; nothing is added.
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": [top.clone()], "radius": 2, "chord": true, "check": true}),
    );
    assert_eq!(r["fits"], true, "{r}");
    assert!(r["edges"][0]["max_chord"].as_f64().unwrap() > 2.0, "{r}");
    assert!(
        execute(
            &mut s,
            "model.fillet",
            &json!({"edges": [top.clone()], "radius": 2, "radii": [[2, "1"]]})
        )
        .is_err(),
        "a position past 1 is refused"
    );
    // A variable radius 1 → 3 along the 80 long edge.
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": [top], "radius": 1, "radii": [[0, "1"], [1, "3 mm"]]}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let id = r["feature"]["id"].clone();
    let want = 40000.0 - section * 80.0 * 13.0 / 3.0;
    assert!(
        rel(volume(&mut s, &b), want) < 1e-2,
        "{}",
        volume(&mut s, &b)
    );
    // The text form and the smooth transition through feature.edit.
    let r = run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"radii": "0: 1, 1: 3", "transition": "smooth"}}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let want = 40000.0 - section * 80.0 * (3.0 + 52.0 / 35.0);
    assert!(
        rel(volume(&mut s, &b), want) < 1e-2,
        "{}",
        volume(&mut s, &b)
    );
    // Back to a constant radius: an empty list.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"radii": [], "radius": "2"}}),
    );
    let want = 40000.0 - section * 4.0 * 80.0;
    assert!(
        rel(volume(&mut s, &b), want) < 1e-2,
        "{}",
        volume(&mut s, &b)
    );
}

/// CHM-02/03: distance and angle, and flip, through the command.
#[test]
fn chamfer_distance_angle_and_flip() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [10, 10, 10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let top = edge_at(&mut s, &b, [10.0, 5.0, 10.0]);
    let r = run(
        &mut s,
        "model.chamfer",
        json!({"edges": [top.clone()], "type": "distance_angle", "distance": 2, "angle": "45 deg"}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    assert!(rel(volume(&mut s, &b), 1000.0 - 20.0) < 1e-6);
    let id = r["feature"]["id"].clone();
    // 30°: the second distance is 2·tan 30°.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"angle": "30"}}),
    );
    let d2 = 2.0 * 30f64.to_radians().tan();
    assert!(rel(volume(&mut s, &b), 1000.0 - 0.5 * 2.0 * d2 * 10.0) < 1e-6);
    // Flip keeps the volume and swaps the faces.
    let r = run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"flip": true}}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    assert!(rel(volume(&mut s, &b), 1000.0 - 0.5 * 2.0 * d2 * 10.0) < 1e-6);
    assert!(
        execute(
            &mut s,
            "model.chamfer",
            &json!({"edges": [top], "type": "sideways", "distance": 1})
        )
        .is_err()
    );
}

/// The top edges of an octagonal prism (circumradius 20, 30 high): a
/// radius of 25 does not fit them (the edges are too short) and fails at
/// once strictly; Auto Limit brings it down.
fn octagon_top(s: &mut Session) -> Vec<String> {
    run(s, "sketch.create", json!({"plane": "xy"}));
    run(
        s,
        "sketch.polygon",
        json!({"center": [0, 0], "radius": 20, "sides": 8}),
    );
    let r = run(s, "model.extrude", json!({"distance": 30}));
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let v = run(s, "body.edges", json!({"body": b}));
    let top: Vec<String> = v["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| (e["mid"][2].as_f64().unwrap() - 30.0).abs() < 1e-6)
        .map(|e| format!("{b}/{}", e["name"].as_str().unwrap()))
        .collect();
    assert_eq!(top.len(), 8);
    top
}

/// `check` keeps `fits` for the requested size: with Auto Limit on (the
/// default) an oversized request reports the size it would be limited to
/// as `applied_size`, but not `fits: true` (an agent gating on `fits`
/// committed requests that silently came back smaller).
#[test]
fn check_does_not_call_an_auto_limited_request_a_fit() {
    let mut s = Session::new();
    let top = octagon_top(&mut s);
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": top.clone(), "radius": 25, "check": true}),
    );
    assert_eq!(r["fits"], false, "{r}");
    let applied = r["applied_size"].as_f64().unwrap();
    assert!(applied > 1.0 && applied < 25.0, "{r}");
    // Strict: nothing to limit to.
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": top.clone(), "radius": 25, "check": true, "auto_limit": false}),
    );
    assert_eq!(r["fits"], false, "{r}");
    assert_eq!(r["applied_size"], Value::Null, "{r}");
    // A radius that fits is applied as requested.
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": top, "radius": 2, "check": true}),
    );
    assert_eq!(r["fits"], true, "{r}");
    assert_eq!(r["applied_size"].as_f64(), Some(2.0), "{r}");
}

/// A blend saved before Auto Limit existed has no `auto_limit` in its file
/// and stays strict: an oversized radius still fails instead of coming
/// back smaller. New blends turn Auto Limit on.
#[test]
fn blends_saved_before_auto_limit_stay_strict() {
    let mut s = Session::new();
    let top = octagon_top(&mut s);
    let r = run(&mut s, "model.fillet", json!({"edges": top, "radius": 25}));
    assert_eq!(r["feature"]["status"], "warning", "auto-limited: {r}");
    let id = r["feature"]["id"].as_u64().unwrap();
    let text = s.document.to_ron().unwrap();
    assert!(text.contains("auto_limit: true,"), "{text}");
    let old = text.replace("auto_limit: true,", "");
    let mut restored = Session::new();
    restored.document = cad_doc::Document::from_ron(&old).unwrap();
    restored.regenerate();
    let f = restored
        .document
        .features()
        .iter()
        .find(|f| f.id.0 as u64 == id)
        .unwrap();
    match &f.kind {
        cad_doc::FeatureKind::Blend(b) => assert!(!b.auto_limit),
        other => panic!("{other:?}"),
    }
    let status = restored.document.result(f.id).map(|r| r.status);
    assert_eq!(status, Some(cad_doc::FeatureStatus::Error));
}

/// The 'body/name' of the face whose reported point is nearest `p`.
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

/// Janelle's plate (2026-10-13): a hexagon (circumradius 40, 10 high) with
/// its bottom side pushed out 10 mm, the eight vertical edges rounded at an
/// oversized radius, then a 1 mm fillet on a top edge. Auto Limit stopped a
/// hair below the size where the two rounds on each 10 mm wall meet and
/// left the wall as a 0.1 um sliver; the top fillet then failed, its
/// closed chain running through the slivers and the overlap check
/// comparing rounds of that one chain across the outline (the half-plane
/// through the end of one contact reached the other side of the plate).
#[test]
fn rounds_that_consume_a_wall_leave_no_sliver_and_the_top_outline_fillets() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({"plane": "xy"}));
    run(
        &mut s,
        "sketch.polygon",
        json!({"center": [0, 0], "radius": 40, "sides": 6}),
    );
    let r = run(&mut s, "model.extrude", json!({"distance": 10}));
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let bottom = face_at(&mut s, &b, [0.0, -34.641, 5.0]);
    let r = run(
        &mut s,
        "model.extrude",
        json!({"faces": [bottom], "distance": 10, "operation": "join"}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let edges = run(&mut s, "body.edges", json!({"body": b}));
    let vertical: Vec<String> = edges["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| (e["mid"][2].as_f64().unwrap() - 5.0).abs() < 1e-6)
        .map(|e| format!("{b}/{}", e["name"].as_str().unwrap()))
        .collect();
    assert_eq!(vertical.len(), 8);
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": vertical, "radius": 25.621}),
    );
    assert_eq!(r["feature"]["status"], "warning", "{r}");
    // On each wall a convex round (setback r) meets a concave one at the
    // hexagon's 120 degree corner (setback r tan 15 deg): they touch at
    // 10 / (1 + tan 15 deg), where the wall goes.
    let applied = r["feature"]["metrics"]["blend_applied_size"]
        .as_f64()
        .unwrap();
    let touching = 10.0 / (1.0 + 15f64.to_radians().tan());
    assert!((applied - touching).abs() < 1e-6, "{applied} vs {touching}");
    let body = s.document.bodies().values().next().unwrap().clone();
    let shortest = body
        .edges
        .iter()
        .filter(|(_, e)| !e.degenerate)
        .map(|(_, e)| e.curve.length(e.interval))
        .fold(f64::INFINITY, f64::min);
    assert!(shortest > 1e-3, "a sliver edge of {shortest} mm");
    let v0 = volume(&mut s, &b);
    // A top edge: its tangent chain is the whole top outline.
    let top = edge_at(&mut s, &b, [0.0, 34.641, 10.0]);
    let r = run(&mut s, "model.fillet", json!({"edges": [top], "radius": 1}));
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    // A 1 mm round removes (1 - pi/4) mm2 along the outline, about 250 mm.
    let removed = v0 - volume(&mut s, &b);
    assert!(removed > 50.0 && removed < 57.0, "{removed}");
}

/// Janelle's model3: a slab whose outline turns by only 4 degrees where a
/// straight side meets a slanted one. Rounding the top face's edges mitres
/// the two rounds over that vertex; the crossing of their contact curves
/// was searched by projecting each curve's point on the other in turn,
/// which closes the gap by cos^2(4 deg) a step: it stopped microns short
/// and every radius failed (Auto Limit settled near 0.09 mm in a minute).
#[test]
fn rounds_meeting_where_the_outline_turns_by_a_few_degrees_mitre() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({"plane": "xy"}));
    // (60, 100) -> (55, 170) turns by 4.1 degrees from the side x = 60.
    run(
        &mut s,
        "sketch.polyline",
        json!({"points": [[0, 0], [60, 0], [60, 100], [55, 170], [0, 170]], "closed": true}),
    );
    let r = run(&mut s, "model.extrude", json!({"distance": 24}));
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let top = face_at(&mut s, &b, [30.0, 85.0, 24.0]);
    let v0 = volume(&mut s, &b);
    for (cmd, key, size) in [
        ("model.fillet", "radius", 4.0),
        ("model.chamfer", "distance", 4.0),
    ] {
        let mut s2 = Session::new();
        run(&mut s2, "sketch.create", json!({"plane": "xy"}));
        run(
            &mut s2,
            "sketch.polyline",
            json!({"points": [[0, 0], [60, 0], [60, 100], [55, 170], [0, 170]], "closed": true}),
        );
        run(&mut s2, "model.extrude", json!({"distance": 24}));
        // The dialog's check: the whole selection fits (an edge judged on
        // its own, capped against the side it turns to, would not).
        let c = run(
            &mut s2,
            cmd,
            json!({"faces": [top], key: size, "check": true}),
        );
        assert_eq!(c["fits"], true, "{cmd}: {c}");
        let r = run(&mut s2, cmd, json!({"faces": [top], key: size}));
        assert_eq!(r["feature"]["status"], "ok", "{cmd}: {r}");
        // About the section's area along the outline (455 mm).
        let removed = v0 - volume(&mut s2, &b);
        let section = if cmd == "model.fillet" {
            (1.0 - std::f64::consts::FRAC_PI_4) * size * size
        } else {
            0.5 * size * size
        };
        let expected = section * 455.0;
        assert!(
            (removed - expected).abs() < 0.05 * expected,
            "{cmd}: removed {removed}, about {expected}"
        );
    }
}

/// A 60 x 40 x 20 block whose vertical edges are rounded at 5 mm, and its
/// top face.
fn rounded_block(s: &mut Session) -> (String, String) {
    run(s, "sketch.create", json!({"plane": "xy"}));
    run(
        s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [60, 40]}),
    );
    let r = run(s, "model.extrude", json!({"distance": 20}));
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let verticals: Vec<String> = run(s, "body.edges", json!({"body": b}))["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| (e["mid"][2].as_f64().unwrap() - 10.0).abs() < 1e-6)
        .map(|e| format!("{b}/{}", e["name"].as_str().unwrap()))
        .collect();
    run(s, "model.fillet", json!({"edges": verticals, "radius": 5}));
    let top = face_at(s, &b, [30.0, 20.0, 20.0]);
    (b, top)
}

/// Janelle: an edge's curvature is no limit to a fillet or chamfer's size.
/// Rounding the top of a block whose corners are 5 mm arcs at 9 mm, the
/// rolling ball cannot go round the arcs (its spine would fold back over
/// each): the rounds of the straight sides meet over each arc as at a
/// sharp corner, mitred, and trim the arc's cylinder. Chamfers alike.
#[test]
fn fillets_and_chamfers_larger_than_the_corner_arcs_meet_over_them() {
    // The rounded block's volume, and the section a blend of 9 removes.
    let block = 60.0 * 40.0 * 20.0 - 4.0 * (25.0 - std::f64::consts::PI * 25.0 / 4.0) * 20.0;
    for (cmd, key, section) in [
        (
            "model.fillet",
            "radius",
            (1.0 - std::f64::consts::FRAC_PI_4) * 81.0,
        ),
        ("model.chamfer", "distance", 0.5 * 81.0),
    ] {
        let mut s = Session::new();
        let (b, top) = rounded_block(&mut s);
        let v0 = volume(&mut s, &b);
        assert!((v0 - block).abs() < 1e-3 * block, "{v0} vs {block}");
        // The check agrees with the build (an arc on its own does not fit).
        let c = run(&mut s, cmd, json!({"faces": [top], key: 9, "check": true}));
        assert_eq!(c["fits"], true, "{cmd}: {c}");
        let t = std::time::Instant::now();
        let r = run(&mut s, cmd, json!({"faces": [top], key: 9}));
        assert_eq!(r["feature"]["status"], "ok", "{cmd}: {r}");
        assert!(t.elapsed().as_secs_f64() < 5.0, "{cmd}: {:?}", t.elapsed());
        // As the sharp block's four mitred blends (along its 200 mm
        // outline), less what they would take beyond the arcs: between
        // the two.
        let removed = v0 - volume(&mut s, &b);
        let sharp = section * 200.0;
        assert!(
            removed < sharp && removed > 0.85 * sharp,
            "{cmd}: removed {removed}, the sharp block's {sharp}"
        );
        // Every edge has a length (no slivers at the trims).
        let edges = run(&mut s, "body.edges", json!({"body": b}));
        for e in edges["edges"].as_array().unwrap() {
            let len = e["length"].as_f64().unwrap_or(1.0);
            assert!(len > 1e-3, "{cmd}: a sliver edge {e}");
        }
    }
}

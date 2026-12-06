use crate::{Session, commands, execute, find_command, matching_commands};
use serde_json::{Value, json};

mod analysis;
mod assembly;
mod audit_construct;
mod audit_construct_more;
mod audit_insert;
mod audit_inspect;
mod audit_mesh;
mod audit_perf;
mod audit_sketch_clipboard_links;
mod audit_sketch_modify_constrain;
mod big_import;
mod blend;
mod blends;
mod blends_round3;
mod body_names;
mod clipboard;
mod constraints;
mod construct;
mod deform;
mod design_tools;
mod dimensions;
mod document_units;
mod export_mesh;
mod face_edits;
mod figure8_round2;
mod file_size;
mod form_audit;
mod forms;
mod generative;
mod generators;
mod handles;
mod holes;
mod images;
mod import_drawing;
mod legacy_naming;
mod library;
mod materials;
mod measure;
mod mesh_bodies;
mod mesh_renders;
mod modeling_modes;
mod modify;
mod modify_audit;
mod modify_perf;
mod naming;
mod patterns;
mod selection;
mod simulate;
mod sketch_create_audit;
mod spline_shape;
mod splines;
mod split_at;
mod surface_audit;
mod surface_edits;
mod surfaces;
mod text;
mod text_copy;
mod timeline;
mod validate_results;
mod visibility;

fn run(s: &mut Session, name: &str, args: Value) -> Value {
    match execute(s, name, &args) {
        Ok(v) => v,
        Err(e) => panic!("{name} failed: {e}"),
    }
}

/// Every command is in the command reference, docs/commands.md (it had
/// fallen 26 commands behind the registry).
#[test]
fn every_command_is_in_the_command_reference() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/commands.md");
    let docs = std::fs::read_to_string(path).expect("docs/commands.md");
    let missing: Vec<&str> = commands()
        .iter()
        .map(|c| c.name)
        .filter(|n| !docs.contains(&format!("`{n}`")) && !docs.contains(&format!("`{n} ")))
        .collect();
    assert!(
        missing.is_empty(),
        "commands missing from docs/commands.md: {missing:?}"
    );
}

#[test]
fn registry_is_consistent() {
    let mut names = std::collections::HashSet::new();
    for c in commands() {
        assert!(names.insert(c.name), "duplicate command {}", c.name);
        let schema = c.schema();
        assert_eq!(schema["type"], "object");
        assert!(
            c.tool_name()
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        );
        assert!(!c.description.is_empty());
    }
    assert!(find_command("model_extrude").is_some());
    let hits = matching_commands("ext", &[crate::Context::Model]);
    assert_eq!(hits[0].spec.name, "model.extrude");
    assert_eq!(hits[0].highlight, vec![0, 1, 2]);
    assert!(
        matching_commands("rect", &[crate::Context::Sketch])
            .iter()
            .any(|m| m.spec.name == "sketch.rectangle")
    );
    assert!(
        matching_commands("rect", &[crate::Context::Model])
            .iter()
            .all(|m| m.spec.name != "sketch.rectangle")
    );
    // Fuzzy: initials and subsequences match, word starts rank first.
    let hits = matching_commands("cp", &[crate::Context::HasBodies, crate::Context::Model]);
    assert_eq!(
        hits[0].spec.name,
        "model.pattern_circular",
        "{:?}",
        hits.iter().map(|m| m.spec.name).collect::<Vec<_>>()
    );
    let hits = matching_commands("undo", &[crate::Context::CanUndo]);
    assert_eq!(hits[0].spec.name, "document.undo");
    assert!(matching_commands("zzzz", &[crate::Context::Always]).is_empty());
    // Multi-word queries search descriptions too.
    let hits = matching_commands("mass properties", &[crate::Context::HasBodies]);
    assert_eq!(hits[0].spec.name, "body.info");
    assert!(crate::fuzzy_match("ex", "Extrude").is_some());
    assert!(crate::fuzzy_match("xq", "Extrude").is_none());
}

#[test]
fn sketch_extrude_cut_through_commands() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "40 mm"}),
    );
    let r = run(&mut s, "sketch.create", json!({"plane": "XY"}));
    let sk = r["sketch"].as_u64().unwrap();
    let r = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [40, 20]}),
    );
    assert_eq!(r["profiles"], 1);
    let r = run(&mut s, "model.extrude", json!({"distance": "10"}));
    assert_eq!(r["feature"]["status"], "ok");
    assert_eq!(r["feature"]["created"].as_array().unwrap().len(), 1);
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    assert!(s.active_sketch.is_none());
    assert_eq!(s.selection.bodies.len(), 1);

    // Sketch on the top face and cut a hole.
    let faces = run(&mut s, "body.faces", json!({"body": body}));
    let top = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["normal"][2].as_f64().unwrap() > 0.99)
        .unwrap();
    let plane = format!("{}/{}", body, top["name"].as_str().unwrap());
    let r = run(&mut s, "sketch.create", json!({"plane": plane}));
    let sk2 = r["sketch"].as_u64().unwrap();
    assert_ne!(sk, sk2);
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [20, 10], "radius": 3}),
    );
    let r = run(
        &mut s,
        "model.extrude",
        json!({"distance": "-10", "operation": "cut"}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let info = run(&mut s, "body.info", json!({"body": body}));
    let v = info["volume"].as_f64().unwrap();
    let expected = 8000.0 - std::f64::consts::PI * 9.0 * 10.0;
    assert!((v - expected).abs() < expected * 0.01, "{v} vs {expected}");
    assert_eq!(info["faces"], 7);

    // Parameter-driven dimension and undo.
    run(&mut s, "sketch.activate", json!({"id": sk}));
    let r = run(&mut s, "sketch.info", json!({}));
    let line = r["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "line")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [line], "value": "w"}),
    );
    assert!(r["constraint"].is_number());
    run(&mut s, "sketch.finish", json!({}));
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "60 mm"}),
    );
    let info = run(&mut s, "body.info", json!({"body": body}));
    let v = info["volume"].as_f64().unwrap();
    let expected = 12000.0 - std::f64::consts::PI * 9.0 * 10.0;
    assert!((v - expected).abs() < expected * 0.01, "{v} vs {expected}");
    run(&mut s, "document.undo", json!({}));
    let info = run(&mut s, "body.info", json!({"body": body}));
    assert!(
        (info["volume"].as_f64().unwrap() - (8000.0 - std::f64::consts::PI * 90.0)).abs() < 100.0
    );

    // Listing and info.
    let list = run(&mut s, "feature.list", json!({}));
    assert_eq!(list["features"].as_array().unwrap().len(), 4);
    let doc = run(&mut s, "document.info", json!({}));
    assert_eq!(doc["bodies"].as_array().unwrap().len(), 1);
    assert!(doc["can_undo"].as_bool().unwrap());

    // Errors are reported, not panics.
    let err = execute(&mut s, "model.extrude", &json!({"distance": "10"})).unwrap_err();
    assert!(err.to_string().contains("no sketch"), "{err}");
    let err = execute(&mut s, "nope.nothing", &json!({})).unwrap_err();
    assert!(matches!(err, crate::ApiError::UnknownCommand(_)));
    let err = execute(&mut s, "view.fit", &json!({})).unwrap_err();
    assert!(matches!(err, crate::ApiError::UiOnly(_)));
}

#[test]
fn primitives_patterns_and_export() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
    );
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    run(
        &mut s,
        "model.cylinder",
        json!({"base": [50, 0, 0], "radius": 4, "height": 20}),
    );
    let r = run(
        &mut s,
        "model.pattern_linear",
        json!({"bodies": [body], "direction": [1, 0, 0], "spacing": 20, "count": 3}),
    );
    assert_eq!(r["feature"]["created"].as_array().unwrap().len(), 2);
    let list = run(&mut s, "body.list", json!({}));
    assert_eq!(list["bodies"].as_array().unwrap().len(), 4);
    let cyl = list["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["faces"] == 3)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let r = run(&mut s, "body.delete", json!({"body": cyl}));
    assert_eq!(r["feature"]["consumed"].as_array().unwrap().len(), 1);
    assert_eq!(
        run(&mut s, "body.list", json!({}))["bodies"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    run(&mut s, "document.undo", json!({}));
    assert_eq!(
        run(&mut s, "body.list", json!({}))["bodies"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let dir = std::env::temp_dir().join(format!("cad-api-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let step = dir.join("out.step");
    let r = run(
        &mut s,
        "io.export",
        json!({"path": step.display().to_string()}),
    );
    assert_eq!(r["bodies"], 4);
    let stl = dir.join("out.stl");
    run(
        &mut s,
        "io.export",
        json!({"path": stl.display().to_string(), "bodies": [body]}),
    );
    // Import the STEP back as a feature.
    let r = run(
        &mut s,
        "io.import",
        json!({"path": step.display().to_string()}),
    );
    assert_eq!(r["feature"]["created"].as_array().unwrap().len(), 4, "{r}");
    let r = run(
        &mut s,
        "io.import",
        json!({"path": stl.display().to_string()}),
    );
    assert_eq!(r["feature"]["created"].as_array().unwrap().len(), 1);
    // Save and reopen.
    let doc = dir.join("doc.cadt");
    run(
        &mut s,
        "document.save",
        json!({"path": doc.display().to_string()}),
    );
    let r = run(
        &mut s,
        "document.open",
        json!({"path": doc.display().to_string()}),
    );
    assert_eq!(r["features"], 5);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remote_bridge_round_trip() {
    use crate::remote::{RemoteClient, RemoteServer};
    let server = RemoteServer::start(0).unwrap();
    let addr = server.addr().to_string();
    let mut session = Session::new();
    let handle = std::thread::spawn(move || {
        let mut client = RemoteClient::connect(&addr).unwrap();
        assert!(client.ping());
        let r = client
            .execute("model.box", json!({"corner": [0, 0, 0], "size": [1, 2, 3]}))
            .unwrap();
        assert_eq!(r["feature"]["status"], "ok");
        let e = client.execute("nope", json!({})).unwrap_err();
        assert!(e.contains("unknown command"));
    });
    // Serve until the client thread finishes.
    while !handle.is_finished() {
        server.poll(&mut session);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    handle.join().unwrap();
    assert_eq!(session.document.bodies().len(), 1);
}

// ----- sketch creation modes ---------------------------------------------

/// Starts a sketch on XY and returns its id.
fn new_sketch(s: &mut Session) -> u64 {
    run(s, "sketch.create", json!({"plane": "XY"}))["sketch"]
        .as_u64()
        .unwrap()
}

fn info(s: &mut Session) -> Value {
    run(s, "sketch.info", json!({}))
}

fn entity_count(s: &mut Session) -> usize {
    // User geometry only: the projected origin point every sketch carries
    // is reference geometry.
    run(s, "sketch.info", json!({}))["entities"]
        .as_array()
        .map(|e| e.iter().filter(|x| x["reference"] != true).count())
        .unwrap_or(0)
}

fn constraint_kinds(s: &mut Session) -> Vec<String> {
    info(s)["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["kind"].as_str().unwrap().to_string())
        .collect()
}

fn ids(v: &Value) -> Vec<u64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_u64().unwrap())
        .collect()
}

fn area(s: &mut Session) -> f64 {
    info(s)["profiles"][0]["area"].as_f64().unwrap()
}

fn dof(s: &mut Session) -> u64 {
    info(s)["solve"]["dof"].as_u64().unwrap()
}

fn assert_close(a: f64, b: f64, tol: f64, what: &str) {
    assert!((a - b).abs() <= tol, "{what}: {a} vs {b}");
}

#[test]
fn creation_commands_keep_their_original_argument_forms() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [4, 3]}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 4);
    assert_eq!(r["profiles"], 1);
    assert_eq!(
        constraint_kinds(&mut s),
        ["Horizontal", "Vertical", "Horizontal", "Vertical"]
    );
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"center": [10, 0], "radius": 2}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 1);
    // Arcs: through three points, and about a centre.
    let r = run(
        &mut s,
        "sketch.arc",
        json!({"start": [20, 0], "end": [30, 0], "mid": [25, 5]}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 1);
    let r = run(
        &mut s,
        "sketch.arc",
        json!({"start": [40, 0], "end": [40, 10], "center": [40, 5]}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 1);
    // The plain polygon stays unconstrained.
    let before = constraint_kinds(&mut s).len();
    let r = run(
        &mut s,
        "sketch.polygon",
        json!({"center": [0, 20], "radius": 3, "sides": 6, "rotation": 15}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 6);
    assert_eq!(constraint_kinds(&mut s).len(), before);
    assert!(r["construction"].as_array().unwrap().is_empty());
    // The legacy slot is a proper stadium: caps bulge outwards.
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.slot",
        json!({"start": [0, 0], "end": [6, 0], "width": 2}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 4);
    assert_close(area(&mut s), 12.0 + std::f64::consts::PI, 0.03, "slot area");
    assert_eq!(dof(&mut s), 5);
    // Spline.
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.spline",
        json!({"points": [[0, 0], [2, 3], [5, 3], [8, 0]]}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 1);
}

#[test]
fn rectangle_modes() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.rectangle",
        json!({"mode": "three_point", "corner1": [0, 0], "corner2": [4, 3], "corner3": [-1, 5]}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 4);
    assert_eq!(r["constraints"].as_array().unwrap().len(), 3);
    assert_eq!(
        constraint_kinds(&mut s),
        ["Parallel", "Parallel", "Perpendicular"]
    );
    assert_close(area(&mut s), 5.0 * 4.6, 1e-6, "three-point area");
    assert_eq!(dof(&mut s), 5);
    assert_eq!(info(&mut s)["profiles"].as_array().unwrap().len(), 1);

    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.rectangle",
        json!({"mode": "center", "center": [10, 5], "corner1": [14, 8]}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 4);
    assert_eq!(r["construction"].as_array().unwrap().len(), 2);
    let centre = r["points"]["center"].as_u64().unwrap();
    assert_close(area(&mut s), 8.0 * 6.0, 1e-6, "centre rectangle area");
    assert_eq!(dof(&mut s), 4);
    let kinds = constraint_kinds(&mut s);
    assert_eq!(kinds.iter().filter(|k| *k == "Midpoint").count(), 2);
    // Dimensioning the width keeps the centre where it is.
    let first = ids(&r["entities"])[0];
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [first], "value": 20}),
    );
    let sk = info(&mut s);
    let at = sk["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == centre)
        .unwrap()["at"]
        .clone();
    assert_eq!(at, json!([10.0, 5.0]));

    // Errors.
    let err = execute(
        &mut s,
        "sketch.rectangle",
        &json!({"mode": "three_point", "corner1": [0, 0], "corner2": [4, 3]}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("corner3"), "{err}");
    let err = execute(&mut s, "sketch.rectangle", &json!({"mode": "diagonal"})).unwrap_err();
    assert!(err.to_string().contains("two_point"), "{err}");
}

#[test]
fn circle_modes() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"mode": "two_point", "point1": [0, 0], "point2": [6, 8]}),
    );
    let circle = ids(&r["entities"])[0];
    let c = r["points"]["center"].as_u64().unwrap();
    let sk = info(&mut s);
    let ent = |sk: &Value, id: u64| {
        sk["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(ent(&sk, circle)["radius"], 5.0);
    assert_eq!(ent(&sk, c)["at"], json!([3.0, 4.0]));

    let r = run(
        &mut s,
        "sketch.circle",
        json!({"mode": "three_point", "point1": [5, 0], "point2": [0, 5], "point3": [-5, 0]}),
    );
    let sk = info(&mut s);
    assert_eq!(ent(&sk, ids(&r["entities"])[0])["radius"], 5.0);
    // Diameter instead of radius.
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"center": [30, 0], "diameter": 8}),
    );
    let sk = info(&mut s);
    assert_eq!(ent(&sk, ids(&r["entities"])[0])["radius"], 4.0);

    // Tangent circles need existing lines.
    let mut s = Session::new();
    new_sketch(&mut s);
    let h = ids(&run(
        &mut s,
        "sketch.line",
        json!({"start": [-10, 0], "end": [10, 0]}),
    )["entities"])[0];
    let v = ids(&run(
        &mut s,
        "sketch.line",
        json!({"start": [0, -10], "end": [0, 10]}),
    )["entities"])[0];
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"mode": "two_tangent", "lines": [h, v], "radius": 2, "hints": [[-5, 5]]}),
    );
    assert_eq!(r["constraints"].as_array().unwrap().len(), 2);
    let sk = info(&mut s);
    let circle = ent(&sk, ids(&r["entities"])[0]);
    assert_eq!(circle["radius"], 2.0);
    let centre = ent(&sk, circle["center"].as_u64().unwrap())["at"].clone();
    assert_eq!(centre, json!([-2.0, 2.0]));
    let kinds = constraint_kinds(&mut s);
    assert_eq!(kinds.iter().filter(|k| *k == "Tangent").count(), 2);

    // Three tangent lines: the incircle of a 3-4-5 triangle.
    let mut s = Session::new();
    new_sketch(&mut s);
    let a = ids(&run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [4, 0]}),
    )["entities"])[0];
    let b = ids(&run(
        &mut s,
        "sketch.line",
        json!({"start": [4, 0], "end": [0, 3]}),
    )["entities"])[0];
    let c = ids(&run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 3], "end": [0, 0]}),
    )["entities"])[0];
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"mode": "three_tangent", "lines": [a, b, c]}),
    );
    let sk = info(&mut s);
    let circle = ent(&sk, ids(&r["entities"])[0]);
    assert_close(circle["radius"].as_f64().unwrap(), 1.0, 1e-9, "incircle");
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"mode": "three_tangent", "lines": [a, b, c], "hints": [[8, 8]]}),
    );
    let sk = info(&mut s);
    assert_close(
        ent(&sk, ids(&r["entities"])[0])["radius"].as_f64().unwrap(),
        6.0,
        1e-9,
        "excircle",
    );

    // Errors.
    for args in [
        json!({"mode": "two_tangent", "lines": [a], "radius": 1}),
        json!({"mode": "three_tangent", "lines": [a, b]}),
        json!({"mode": "two_tangent", "lines": [a, b]}),
        json!({"mode": "two_tangent", "lines": [a, 999], "radius": 1}),
        json!({"mode": "three_point", "point1": [0, 0], "point2": [1, 1]}),
        json!({"mode": "three_point", "point1": [0, 0], "point2": [1, 1], "point3": [2, 2]}),
        json!({"mode": "sphere"}),
    ] {
        assert!(execute(&mut s, "sketch.circle", &args).is_err(), "{args}");
    }
    // The errors say what is wrong with the selected entities.
    let err = execute(
        &mut s,
        "sketch.circle",
        &json!({"mode": "two_tangent", "lines": [a, 999], "radius": 1}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("does not exist"), "{err}");
    let round = ids(&run(
        &mut s,
        "sketch.circle",
        json!({"center": [30, 30], "radius": 1}),
    )["entities"])[0];
    let err = execute(
        &mut s,
        "sketch.circle",
        &json!({"mode": "two_tangent", "lines": [a, round], "radius": 1}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("expected line"), "{err}");
}

#[test]
fn arc_modes() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let line = ids(&run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [10, 0]}),
    )["entities"])[0];
    // Explicit mode names for the two existing forms.
    let r = run(
        &mut s,
        "sketch.arc",
        json!({"mode": "three_point", "start": [20, 0], "mid": [25, 5], "end": [30, 0]}),
    );
    assert_eq!(r["points"].as_object().unwrap().len(), 3);
    run(
        &mut s,
        "sketch.arc",
        json!({"mode": "center_point", "center": [40, 5], "start": [40, 0], "end": [40, 10]}),
    );
    // Tangent arc continuing the line from its end nearest to 'start'.
    let r = run(
        &mut s,
        "sketch.arc",
        json!({"mode": "tangent", "curve": line, "start": [9, 0], "end": [15, 5]}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 1);
    assert_eq!(r["constraints"].as_array().unwrap().len(), 2);
    let kinds = constraint_kinds(&mut s);
    assert_eq!(&kinds[kinds.len() - 2..], ["Coincident", "Tangent"]);
    let sk = info(&mut s);
    let arc = sk["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == ids(&r["entities"])[0])
        .unwrap()
        .clone();
    assert_eq!(arc["radius"], 5.0);
    assert_eq!(arc["at"], json!([10.0, 5.0]));
    // Continuing from the other end of the line goes the other way.
    let r = run(
        &mut s,
        "sketch.arc",
        json!({"mode": "tangent", "curve": line, "start": [1, 0], "end": [-5, 5]}),
    );
    let sk = info(&mut s);
    let arc = sk["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == ids(&r["entities"])[0])
        .unwrap()
        .clone();
    assert_eq!(arc["at"], json!([0.0, 5.0]));
    // Without 'start' the curve's end point is used; 'point' names one.
    let end_point = sk["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == line)
        .unwrap()["end"]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "sketch.arc",
        json!({"mode": "tangent", "curve": line, "end": [15, -5]}),
    );
    run(
        &mut s,
        "sketch.arc",
        json!({"mode": "tangent", "curve": line, "point": end_point, "end": [14, 4]}),
    );
    // 'curve' alone selects the tangent mode.
    let before = constraint_kinds(&mut s).len();
    let r = run(&mut s, "sketch.arc", json!({"curve": line, "end": [13, 3]}));
    assert_eq!(r["constraints"].as_array().unwrap().len(), 2);
    assert_eq!(constraint_kinds(&mut s).len(), before + 2);
    assert!(dof(&mut s) > 0);
    // Errors: not a curve, end on the tangent line, unknown mode.
    for args in [
        json!({"mode": "tangent", "curve": 9999, "end": [1, 1]}),
        json!({"mode": "tangent", "curve": line, "end": [20, 0]}),
        json!({"mode": "tangent", "end": [1, 1]}),
        json!({"mode": "tangent", "curve": line, "point": 9999, "end": [1, 1]}),
        json!({"mode": "spiral"}),
    ] {
        assert!(execute(&mut s, "sketch.arc", &args).is_err(), "{args}");
    }
}

#[test]
fn polygon_modes() {
    use std::f64::consts::PI;
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.polygon",
        json!({"mode": "inscribed", "center": [0, 0], "radius": 5, "sides": 6}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 6);
    assert_eq!(r["construction"].as_array().unwrap().len(), 1);
    assert_eq!(r["constraints"].as_array().unwrap().len(), 6 + 5);
    assert_close(area(&mut s), 1.5 * 3f64.sqrt() * 25.0, 1e-6, "hexagon area");
    assert_eq!(dof(&mut s), 4);

    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.polygon",
        json!({"mode": "circumscribed", "center": [0, 0], "radius": 5, "sides": 6, "rotation": 90}),
    );
    assert_eq!(r["construction"].as_array().unwrap().len(), 2);
    // Across-flats 10 mm hexagon.
    assert_close(
        area(&mut s),
        6.0 * 5.0 * 5.0 * (PI / 6.0).tan(),
        1e-6,
        "area",
    );
    assert_eq!(dof(&mut s), 4);
    // Extruding gives a prism of the expected volume.
    let r = run(&mut s, "model.extrude", json!({"distance": 4}));
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let v = run(&mut s, "body.info", json!({"body": body}))["volume"]
        .as_f64()
        .unwrap();
    let expect = 6.0 * 5.0 * 5.0 * (PI / 6.0).tan() * 4.0;
    assert_close(v, expect, expect * 1e-3, "hex prism volume");

    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.polygon",
        json!({"mode": "edge", "point1": [0, 0], "point2": [4, 0], "sides": 5}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 5);
    let centre = r["points"]["center"].as_u64().unwrap();
    let sk = info(&mut s);
    let at = sk["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == centre)
        .unwrap()["at"]
        .clone();
    assert_close(
        at[1].as_f64().unwrap(),
        4.0 / (2.0 * (PI / 5.0).tan()),
        1e-5,
        "centre",
    );
    assert_eq!(dof(&mut s), 4);
    // On the right of the edge; the first line is still
    // the edge from point1 to point2.
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.polygon",
        json!({"mode": "edge", "point1": [0, 0], "point2": [4, 0], "sides": 5, "right": true}),
    );
    let centre = r["points"]["center"].as_u64().unwrap();
    let first = r["entities"][0].as_u64().unwrap();
    let sk = info(&mut s);
    let entity = |id: u64| {
        sk["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap()
            .clone()
    };
    assert_close(
        entity(centre)["at"][1].as_f64().unwrap(),
        -4.0 / (2.0 * (PI / 5.0).tan()),
        1e-5,
        "centre below the edge",
    );
    let line = entity(first);
    let start = entity(line["start"].as_u64().unwrap());
    let end = entity(line["end"].as_u64().unwrap());
    assert_close(start["at"][0].as_f64().unwrap(), 0.0, 1e-9, "edge start");
    assert_close(end["at"][0].as_f64().unwrap(), 4.0, 1e-9, "edge end");
    assert_eq!(dof(&mut s), 4);
    for args in [
        json!({"mode": "edge", "point1": [0, 0], "sides": 5}),
        json!({"mode": "inscribed", "radius": 5, "sides": 5}),
        json!({"mode": "inscribed", "center": [0, 0], "radius": 5, "sides": 2}),
        json!({"mode": "star", "center": [0, 0], "radius": 5, "sides": 5}),
        json!({"center": [0, 0], "radius": 5, "sides": 400}),
    ] {
        assert!(execute(&mut s, "sketch.polygon", &args).is_err(), "{args}");
    }
}

#[test]
fn ellipse_axis_lines_are_construction_that_adds_no_freedom() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.ellipse",
        json!({"center": [0, 0], "major": [20, 0], "minor": 10, "axis_lines": true}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 1);
    let axes: Vec<u64> = r["construction"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect();
    assert_eq!(axes.len(), 2, "{r}");
    assert_eq!(r["constraints"].as_array().unwrap().len(), 4);
    assert_eq!(r["profiles"], 1, "the axis lines bound no profile");
    assert_eq!(dof(&mut s), 5, "centre, axis end and minor radius");
    let sk = info(&mut s);
    let line = |id: u64| {
        sk["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap()
            .clone()
    };
    let (major, minor) = (line(axes[0]), line(axes[1]));
    assert_eq!(major["kind"], "line");
    assert_eq!(major["construction"], true);
    assert_close(
        major["from"][0].as_f64().unwrap(),
        -20.0,
        1e-9,
        "major start",
    );
    assert_close(major["to"][0].as_f64().unwrap(), 20.0, 1e-9, "major end");
    assert_close(
        minor["from"][1].as_f64().unwrap(),
        -10.0,
        1e-9,
        "minor start",
    );
    assert_close(minor["to"][1].as_f64().unwrap(), 10.0, 1e-9, "minor end");
    // Without the option an ellipse has no axis lines.
    let r = run(
        &mut s,
        "sketch.ellipse",
        json!({"center": [60, 0], "major": [80, 0], "minor": 5}),
    );
    assert!(r["construction"].as_array().unwrap().is_empty());
}

#[test]
fn line_modes() {
    let mut s = Session::new();
    new_sketch(&mut s);
    // The plain line, with or without a mode, is one entity and no constraint.
    for args in [
        json!({"start": [0, 0], "end": [4, 3]}),
        json!({"mode": "two_point", "start": [0, 5], "end": [4, 8]}),
    ] {
        let r = run(&mut s, "sketch.line", args);
        assert_eq!(r["entities"].as_array().unwrap().len(), 1);
        assert!(r["constraints"].as_array().unwrap().is_empty());
    }
    // A midpoint line: 'midpoint' is the middle, 'end' one end, the other end
    // is mirrored through the middle; a point and a Midpoint constraint keep
    // it centred.
    let before = entity_count(&mut s);
    let depth = s.document.undo_depth();
    let r = run(
        &mut s,
        "sketch.line",
        json!({"mode": "midpoint", "midpoint": [10, 5], "end": [14, 8]}),
    );
    let line = ids(&r["entities"])[0];
    assert_eq!(ids(&r["entities"]).len(), 1);
    assert_eq!(r["points"].as_object().unwrap().len(), 3);
    assert_eq!(ids(&r["constraints"]).len(), 1);
    assert_eq!(
        entity_count(&mut s),
        before + 4,
        "line, its ends and the middle"
    );
    let sk = info(&mut s);
    let find = |id: u64| {
        sk["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap()
            .clone()
    };
    let at = |v: &Value| -> [f64; 2] { [v[0].as_f64().unwrap(), v[1].as_f64().unwrap()] };
    let close = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9;
    let l = find(line);
    assert!(close(at(&l["from"]), [6.0, 2.0]), "{l}");
    assert!(close(at(&l["to"]), [14.0, 8.0]), "{l}");
    let mid = find(r["points"]["midpoint"].as_u64().unwrap());
    assert!(close(at(&mid["at"]), [10.0, 5.0]), "{mid}");
    assert_eq!(r["points"]["start"], l["start"]);
    assert_eq!(r["points"]["end"], l["end"]);
    assert!(constraint_kinds(&mut s).contains(&"Midpoint".to_string()));
    // One undo step, and a construction flag applies to the line.
    assert_eq!(s.document.undo_depth(), depth + 1);
    let r = run(
        &mut s,
        "sketch.line",
        json!({"mode": "Midpoint", "midpoint": [0, 20], "end": [3, 20], "construction": true}),
    );
    let sk = info(&mut s);
    let e = sk["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == ids(&r["entities"])[0])
        .unwrap();
    assert_eq!(e["construction"], true);
    // Errors change nothing, not even the undo stack.
    let before = entity_count(&mut s);
    let depth = s.document.undo_depth();
    for args in [
        json!({"mode": "midpoint", "end": [1, 1]}),
        json!({"mode": "midpoint", "midpoint": [1, 1]}),
        json!({"mode": "midpoint", "midpoint": [1, 1], "end": [1, 1]}),
        json!({"mode": "centre", "start": [0, 0], "end": [1, 1]}),
        json!({"end": [1, 1]}),
    ] {
        assert!(execute(&mut s, "sketch.line", &args).is_err(), "{args}");
    }
    assert_eq!(entity_count(&mut s), before);
    assert_eq!(s.document.undo_depth(), depth);
    // The registry documents the mode, and the palette finds it.
    let spec = find_command("sketch.line").unwrap();
    assert!(spec.params.iter().any(|p| p.name == "mode"));
    assert!(spec.description.contains("midpoint"));
    let hits = matching_commands("midpoint line", &[crate::Context::Sketch]);
    assert_eq!(hits[0].spec.name, "sketch.line");
}

#[test]
fn slot_modes() {
    use std::f64::consts::PI;
    let stadium = 6.0 * 2.0 + PI;
    // Straight modes all describe the same 6 mm stadium.
    for args in [
        json!({"mode": "center_to_center", "start": [0, 0], "end": [6, 0], "width": 2}),
        json!({"mode": "overall", "start": [-1, 0], "end": [7, 0], "width": 2}),
        json!({"mode": "center_point", "center": [3, 0], "end": [6, 0], "width": 2}),
    ] {
        let mut s = Session::new();
        new_sketch(&mut s);
        let r = run(&mut s, "sketch.slot", args.clone());
        assert_eq!(r["entities"].as_array().unwrap().len(), 4, "{args}");
        assert_close(area(&mut s), stadium, 0.03, &args.to_string());
        assert_eq!(dof(&mut s), 5, "{args}");
        assert_eq!(info(&mut s)["profiles"].as_array().unwrap().len(), 1);
        let kinds = constraint_kinds(&mut s);
        assert_eq!(kinds.iter().filter(|k| *k == "Tangent").count(), 4);
        assert_eq!(kinds.iter().filter(|k| *k == "Equal").count(), 1);
        if args["mode"] == "center_point" {
            assert!(kinds.contains(&"Midpoint".to_string()));
            assert_eq!(r["construction"].as_array().unwrap().len(), 1);
        }
    }
    // Arc slots.
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.slot",
        json!({"mode": "three_point_arc", "start": [10, 0], "mid": [0, 10], "end": [-10, 0], "width": 2}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 4);
    assert_eq!(r["construction"].as_array().unwrap().len(), 2);
    let expect = PI * 10.0 * 2.0 + PI;
    assert_close(area(&mut s), expect, expect * 0.01, "arc slot area");
    assert_eq!(dof(&mut s), 6);
    let kinds = constraint_kinds(&mut s);
    assert_eq!(kinds.iter().filter(|k| *k == "Tangent").count(), 4);
    // The slot extrudes into a valid solid.
    let r = run(&mut s, "model.extrude", json!({"distance": 3}));
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let info_b = run(&mut s, "body.info", json!({"body": body}));
    assert_close(
        info_b["volume"].as_f64().unwrap(),
        expect * 3.0,
        expect * 3.0 * 0.01,
        "arc slot volume",
    );

    let mut s = Session::new();
    new_sketch(&mut s);
    run(
        &mut s,
        "sketch.slot",
        json!({"mode": "center_point_arc", "center": [0, 0], "start": [10, 0], "end": [0, 7], "width": 2}),
    );
    let expect = PI / 2.0 * 10.0 * 2.0 + PI;
    assert_close(area(&mut s), expect, expect * 0.01, "quarter slot area");
    // Errors.
    for args in [
        json!({"mode": "overall", "start": [0, 0], "end": [1, 0], "width": 2}),
        json!({"start": [0, 0], "end": [0, 0], "width": 2}),
        json!({"start": [0, 0], "end": [5, 0], "width": 0}),
        json!({"mode": "center_point", "end": [5, 0], "width": 1}),
        json!({"mode": "three_point_arc", "start": [0, 0], "mid": [1, 1], "end": [2, 2], "width": 1}),
        json!({"mode": "center_point_arc", "center": [0, 0], "start": [1, 0], "end": [0, 1], "width": 3}),
        json!({"mode": "cross", "width": 1}),
        json!({"start": [0, 0], "end": [5, 0]}),
    ] {
        assert!(execute(&mut s, "sketch.slot", &args).is_err(), "{args}");
    }
}

#[test]
fn creation_is_one_undo_step_and_failures_change_nothing() {
    let mut s = Session::new();
    new_sketch(&mut s);
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [4, 3]}),
    );
    let before = entity_count(&mut s);
    let depth = s.document.undo_depth();
    // A rejected creation leaves no trace, not even an undo step.
    assert!(
        execute(
            &mut s,
            "sketch.slot",
            &json!({"mode": "overall", "start": [0, 0], "end": [1, 0], "width": 2})
        )
        .is_err()
    );
    assert_eq!(entity_count(&mut s), before);
    assert_eq!(s.document.undo_depth(), depth);
    // A successful multi-entity creation is a single step.
    run(
        &mut s,
        "sketch.slot",
        json!({"mode": "three_point_arc", "start": [10, 0], "mid": [0, 10], "end": [-10, 0], "width": 2}),
    );
    assert!(entity_count(&mut s) > before + 10);
    run(&mut s, "document.undo", json!({}));
    assert_eq!(entity_count(&mut s), before);
    // Construction flag applies to the shape's curves.
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"mode": "two_point", "point1": [0, 0], "point2": [2, 0], "construction": true}),
    );
    let circle = ids(&r["entities"])[0];
    let sk = info(&mut s);
    let e = sk["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == circle)
        .unwrap();
    assert_eq!(e["construction"], true);
    // The command registry documents the modes.
    for (name, modes) in [
        ("sketch.rectangle", ["three_point", "center"].as_slice()),
        ("sketch.circle", ["two_tangent", "three_tangent"].as_slice()),
        ("sketch.arc", ["tangent"].as_slice()),
        ("sketch.polygon", ["circumscribed", "edge"].as_slice()),
        ("sketch.slot", ["overall", "center_point_arc"].as_slice()),
    ] {
        let spec = find_command(name).unwrap();
        assert!(spec.params.iter().any(|p| p.name == "mode"), "{name}");
        for m in modes {
            assert!(spec.description.contains(m), "{name} lacks {m}");
        }
    }
    // The palette offers the ellipse in sketch mode only.
    let hits = matching_commands("ellipse", &[crate::Context::Sketch]);
    assert_eq!(hits[0].spec.name, "sketch.ellipse");
    assert!(
        matching_commands("ellipse", &[crate::Context::Model])
            .iter()
            .all(|m| m.spec.name != "sketch.ellipse")
    );
}

#[test]
fn ellipse_command_constraints_extrusion_and_round_trip() {
    use std::f64::consts::PI;
    let mut s = Session::new();
    new_sketch(&mut s);
    // Centre (2, 1), major semi-axis 5 along +x, through (5, 2.6): minor 2.
    let r = run(
        &mut s,
        "sketch.ellipse",
        json!({"center": [2, 1], "major": [7, 1], "through": [5, 2.6]}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 1);
    assert_eq!(r["points"].as_object().unwrap().len(), 2);
    assert_eq!(r["profiles"], 1);
    let ellipse = ids(&r["entities"])[0];
    let sk = info(&mut s);
    let e = sk["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == ellipse)
        .unwrap()
        .clone();
    assert_eq!(e["kind"], "ellipse");
    assert_close(e["major_radius"].as_f64().unwrap(), 5.0, 1e-9, "major");
    assert_close(e["minor_radius"].as_f64().unwrap(), 2.0, 1e-9, "minor");
    assert_eq!(e["at"], json!([2.0, 1.0]));
    assert_eq!(dof(&mut s), 5);
    assert_close(area(&mut s), PI * 10.0, PI * 10.0 * 5e-3, "ellipse area");

    // Constraints: a dimension on the minor radius, a horizontal major axis,
    // and a point on the ellipse.
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "radius", "entities": [ellipse], "value": 3}),
    );
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "horizontal", "entities": [ellipse]}),
    );
    let sk = info(&mut s);
    let e = sk["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == ellipse)
        .unwrap()
        .clone();
    assert_close(
        e["minor_radius"].as_f64().unwrap(),
        3.0,
        1e-9,
        "minor radius",
    );
    assert_eq!(e["at"][1], e["major_at"][1]);
    let p = ids(&run(&mut s, "sketch.point", json!({"at": [4, 5]}))["entities"])[0];
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "point_on_curve", "entities": [p, ellipse]}),
    );
    let sk = info(&mut s);
    let ent = |id: u64| {
        sk["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap()
            .clone()
    };
    let (e, pt) = (ent(ellipse), ent(p));
    let (c, m) = (e["at"].clone(), e["major_at"].clone());
    let a = ((m[0].as_f64().unwrap() - c[0].as_f64().unwrap()).powi(2)
        + (m[1].as_f64().unwrap() - c[1].as_f64().unwrap()).powi(2))
    .sqrt();
    let b = e["minor_radius"].as_f64().unwrap();
    // Horizontal major axis: the implicit equation in the axis frame.
    let (dx, dy) = (
        pt["at"][0].as_f64().unwrap() - c[0].as_f64().unwrap(),
        pt["at"][1].as_f64().unwrap() - c[1].as_f64().unwrap(),
    );
    assert_close(
        (dx / a).powi(2) + (dy / b).powi(2),
        1.0,
        1e-6,
        "point on ellipse",
    );

    // Extrude the ellipse alone: a valid elliptical cylinder.
    let mut s = Session::new();
    new_sketch(&mut s);
    run(
        &mut s,
        "sketch.ellipse",
        json!({"center": [0, 0], "major": [5, 0], "minor": 2}),
    );
    let r = run(&mut s, "model.extrude", json!({"distance": 3}));
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let b = run(&mut s, "body.info", json!({"body": body}));
    let expect = PI * 5.0 * 2.0 * 3.0;
    assert_close(
        b["volume"].as_f64().unwrap(),
        expect,
        expect * 0.01,
        "volume",
    );
    assert_eq!(b["validation_issues"], json!([]), "{b}");

    // An elliptical hole cut through a block.
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [-10, -10, 0], "size": [20, 20, 3]}),
    );
    let block = r["feature"]["created"][0].as_str().unwrap().to_string();
    new_sketch(&mut s);
    run(
        &mut s,
        "sketch.ellipse",
        json!({"center": [0, 0], "major": [0, 4], "minor": 2}),
    );
    let r = run(
        &mut s,
        "model.extrude",
        json!({"distance": 3, "operation": "cut", "targets": [block.clone()]}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let b = run(&mut s, "body.info", json!({"body": block}));
    let expect = 1200.0 - PI * 4.0 * 2.0 * 3.0;
    assert_close(
        b["volume"].as_f64().unwrap(),
        expect,
        expect * 0.01,
        "block volume",
    );
    assert_eq!(b["validation_issues"], json!([]), "{b}");

    // Save and reopen: the ellipse survives the native format.
    let dir = std::env::temp_dir().join(format!("cad-api-ellipse-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("ellipse.cadt");
    run(
        &mut s,
        "document.save",
        json!({"path": file.display().to_string()}),
    );
    run(
        &mut s,
        "document.open",
        json!({"path": file.display().to_string()}),
    );
    let sketches: Vec<u64> = run(&mut s, "feature.list", json!({}))["features"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["kind"] == "Sketch")
        .map(|f| f["id"].as_u64().unwrap())
        .collect();
    assert!(!sketches.is_empty());
    let sk = run(&mut s, "sketch.info", json!({"sketch": sketches[0]}));
    assert!(
        sk["entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "ellipse")
    );
    let _ = std::fs::remove_dir_all(&dir);

    // Errors.
    let mut s = Session::new();
    new_sketch(&mut s);
    for args in [
        json!({"center": [0, 0], "major": [5, 0]}),
        json!({"center": [0, 0], "major": [5, 0], "minor": 2, "through": [1, 1]}),
        json!({"center": [0, 0], "major": [0, 0], "minor": 2}),
        json!({"center": [0, 0], "major": [5, 0], "through": [6, 1]}),
        json!({"center": [0, 0], "major": [5, 0], "through": [2, 0]}),
        json!({"center": [0, 0], "major": [5, 0], "minor": 0}),
    ] {
        assert!(execute(&mut s, "sketch.ellipse", &args).is_err(), "{args}");
    }
    assert_eq!(entity_count(&mut s), 0);
}

#[test]
fn spline_modes() {
    use std::f64::consts::PI;
    let pts = json!([[0, 0], [2, 3], [5, 3.5], [8, 1], [10, 4]]);
    let mut s = Session::new();
    new_sketch(&mut s);
    // Fit points are the default: the curve passes through them.
    let r = run(&mut s, "sketch.spline", json!({"points": pts}));
    let fit = ids(&r["entities"])[0];
    let r = run(
        &mut s,
        "sketch.spline",
        json!({"mode": "control_point", "points": pts, "degree": 2}),
    );
    let ctrl = ids(&r["entities"])[0];
    let sk = info(&mut s);
    let find = |id: u64| {
        sk["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(find(fit)["fit"], true);
    assert_eq!(find(fit)["degree"], 3);
    assert_eq!(find(ctrl)["fit"], false);
    assert_eq!(find(ctrl)["degree"], 2);
    // Explicit names and a closed fit-point spline through a ring bound a
    // profile that extrudes into a valid solid.
    let mut s = Session::new();
    new_sketch(&mut s);
    let ring: Vec<[f64; 2]> = (0..8)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / 8.0;
            [5.0 * a.cos(), 5.0 * a.sin()]
        })
        .collect();
    let r = run(
        &mut s,
        "sketch.spline",
        json!({"mode": "Fit-Point", "points": ring, "closed": true}),
    );
    assert_eq!(r["profiles"], 1);
    assert_close(area(&mut s), PI * 25.0, 0.02 * PI * 25.0, "ring area");
    let r = run(&mut s, "model.extrude", json!({"distance": 2}));
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let b = run(&mut s, "body.info", json!({"body": body}));
    assert_eq!(b["validation_issues"], json!([]), "{b}");
    assert_close(
        b["volume"].as_f64().unwrap(),
        PI * 25.0 * 2.0,
        0.03 * PI * 25.0 * 2.0,
        "volume",
    );
    // Errors.
    let mut s = Session::new();
    new_sketch(&mut s);
    for args in [
        json!({"points": [[0, 0]]}),
        json!({"points": [[0, 0], [1, 1], [2, 0]], "degree": 9}),
        json!({"points": [[0, 0], [1, 1], [2, 0]], "degree": -1}),
        json!({"points": [[0, 0], [0, 0]]}),
        json!({"mode": "nurbs", "points": [[0, 0], [1, 1]]}),
        json!({"points": [[0, 0], [1, 1]], "closed": true}),
    ] {
        assert!(execute(&mut s, "sketch.spline", &args).is_err(), "{args}");
    }
    assert_eq!(entity_count(&mut s), 0);
}

#[test]
fn splines_saved_before_the_fit_flag_stay_control_point_splines() {
    let old: cad_sketch::Entity = serde_json::from_value(
        json!({"Spline": {"points": [1, 2, 3], "degree": 3, "closed": false}}),
    )
    .unwrap();
    assert!(matches!(old, cad_sketch::Entity::Spline { fit: false, .. }));
    let new: cad_sketch::Entity = serde_json::from_value(
        json!({"Spline": {"points": [1, 2, 3], "degree": 3, "closed": false, "fit": true}}),
    )
    .unwrap();
    assert!(matches!(new, cad_sketch::Entity::Spline { fit: true, .. }));
}

#[test]
fn rotated_and_swapped_ellipses_extrude_to_the_right_volume() {
    use std::f64::consts::PI;
    // (centre, end of the first semi-axis, other semi-axis, semi-axes product)
    for (center, major, minor, ab) in [
        ([3.0, -2.0], [6.0, 2.0], 2.0, 10.0),
        // The "minor" radius exceeds the first semi-axis: the axes swap.
        ([0.0, 0.0], [0.0, 2.0], 5.0, 10.0),
        ([-4.0, 7.0], [-4.0 + 1.0, 7.0 - 1.0], 0.5, 0.5 * 2f64.sqrt()),
    ] {
        let mut s = Session::new();
        new_sketch(&mut s);
        run(
            &mut s,
            "sketch.ellipse",
            json!({"center": center, "major": major, "minor": minor}),
        );
        assert_close(
            area(&mut s),
            PI * ab,
            PI * ab * 1.5e-2,
            &format!("area of {center:?} {major:?} {minor}"),
        );
        let r = run(&mut s, "model.extrude", json!({"distance": 2.5}));
        assert_eq!(r["feature"]["status"], "ok", "{r}");
        let body = r["feature"]["created"][0].as_str().unwrap().to_string();
        let b = run(&mut s, "body.info", json!({"body": body}));
        assert_eq!(b["validation_issues"], json!([]), "{b}");
        // The display tessellation is coarse for the small ellipse.
        let expect = PI * ab * 2.5;
        assert_close(
            b["volume"].as_f64().unwrap(),
            expect,
            expect * 0.02,
            "volume",
        );
    }
}

#[test]
fn non_finite_numbers_are_rejected_by_the_commands() {
    let mut s = Session::new();
    new_sketch(&mut s);
    // Strings parse as numbers, and "NaN" / "inf" are numbers to the parser.
    for args in [
        json!({"corner1": ["NaN", 0], "corner2": [1, 1]}),
        json!({"corner1": [0, 0], "corner2": ["inf", 1]}),
        json!({"corner1": [0, 0], "corner2": ["-Infinity", 1]}),
    ] {
        let err = execute(&mut s, "sketch.rectangle", &args).unwrap_err();
        assert!(err.to_string().contains("finite"), "{args}: {err}");
    }
    let err = execute(
        &mut s,
        "sketch.circle",
        &json!({"center": [0, 0], "radius": "NaN"}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("finite"), "{err}");
    let err = execute(
        &mut s,
        "sketch.slot",
        &json!({"start": [0, 0], "end": [5, 0], "width": "inf"}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("finite"), "{err}");
    // Nothing was added, and ordinary numbers as strings still work.
    assert_eq!(entity_count(&mut s), 0);
    run(
        &mut s,
        "sketch.circle",
        json!({"center": ["1.5", "2"], "radius": "3"}),
    );
    assert_eq!(entity_count(&mut s), 2);
}

#[test]
fn tangent_circles_and_elliptical_arcs_extrude_into_valid_solids() {
    use std::f64::consts::PI;
    // A circle tangent to two sides of a rectangle, extruded on its own.
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [20, 20]}),
    );
    let sides = ids(&r["entities"]);
    let (bottom, left) = (sides[0], sides[3]);
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"mode": "two_tangent", "lines": [bottom, left], "radius": 4, "hints": [[5, 5]]}),
    );
    assert_eq!(r["profiles"], 3, "disc, the corner next to it and the rest");
    let r = run(
        &mut s,
        "model.extrude",
        json!({"distance": 3, "profiles": [[4, 4]]}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let b = run(&mut s, "body.info", json!({"body": body}));
    assert_eq!(b["validation_issues"], json!([]), "{b}");
    let expect = PI * 16.0 * 3.0;
    assert_close(
        b["volume"].as_f64().unwrap(),
        expect,
        expect * 0.01,
        "disc volume",
    );

    // The half of an ellipse cut by a line through its centre: a profile
    // bounded by an elliptical arc and a line.
    let mut s = Session::new();
    new_sketch(&mut s);
    run(
        &mut s,
        "sketch.ellipse",
        json!({"center": [0, 0], "major": [5, 0], "minor": 3}),
    );
    run(
        &mut s,
        "sketch.line",
        json!({"start": [-6, 0], "end": [6, 0]}),
    );
    let r = run(
        &mut s,
        "model.extrude",
        json!({"distance": 2, "profiles": [[0, 1]]}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let b = run(&mut s, "body.info", json!({"body": body}));
    assert_eq!(b["validation_issues"], json!([]), "{b}");
    let expect = PI * 5.0 * 3.0 / 2.0 * 2.0;
    assert_close(
        b["volume"].as_f64().unwrap(),
        expect,
        expect * 0.01,
        "half ellipse",
    );

    // An ellipse inscribed in a rectangle: extrude one of the four corners.
    let mut s = Session::new();
    new_sketch(&mut s);
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [-5, -3], "corner2": [5, 3]}),
    );
    let r = run(
        &mut s,
        "sketch.ellipse",
        json!({"center": [0, 0], "major": [5, 0], "minor": 3}),
    );
    assert_eq!(r["profiles"], 5);
    let r = run(
        &mut s,
        "model.extrude",
        json!({"distance": 2, "profiles": [[4.5, 2.7]]}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let b = run(&mut s, "body.info", json!({"body": body}));
    assert_eq!(b["validation_issues"], json!([]), "{b}");
    let expect = (60.0 - PI * 15.0) / 4.0 * 2.0;
    assert_close(
        b["volume"].as_f64().unwrap(),
        expect,
        expect * 0.03,
        "corner volume",
    );
}

#[test]
fn remote_bridge_poll_with_serves_ui_commands() {
    use crate::remote::{RemoteClient, RemoteServer};
    let server = RemoteServer::start(0).unwrap();
    let addr = server.addr().to_string();
    let mut session = Session::new();
    let handle = std::thread::spawn(move || {
        let mut client = RemoteClient::connect(&addr).unwrap();
        // A UI-only command is answered by the host's dispatcher...
        let r = client.execute("view.fit", json!({})).unwrap();
        assert_eq!(r["fitted"], true);
        // ...while registry commands still reach the session.
        let r = client
            .execute("model.box", json!({"corner": [0, 0, 0], "size": [1, 1, 1]}))
            .unwrap();
        assert_eq!(r["feature"]["status"], "ok");
    });
    let mut fits = 0;
    while !handle.is_finished() {
        server.poll_with(|name, args| {
            if name == "view.fit" {
                fits += 1;
                Ok(json!({"fitted": true}))
            } else {
                crate::execute(&mut session, name, args)
            }
        });
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    handle.join().unwrap();
    assert_eq!(fits, 1);
    assert_eq!(session.document.bodies().len(), 1);
}

// ---------------------------------------------------------------------
// Sketch modify tools
// ---------------------------------------------------------------------

/// Entities of the active sketch as listed by `sketch.info`.
fn modify_entities(s: &mut Session) -> Vec<Value> {
    run(s, "sketch.info", json!({}))["entities"]
        .as_array()
        .unwrap()
        .clone()
}

fn modify_of_kind(s: &mut Session, kind: &str) -> Vec<Value> {
    modify_entities(s)
        .into_iter()
        .filter(|e| e["kind"] == kind)
        .collect()
}

fn modify_constraints(s: &mut Session, kind: &str) -> usize {
    run(s, "sketch.info", json!({}))["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == kind)
        .count()
}

fn modify_close(a: &Value, x: f64, y: f64) -> bool {
    (a[0].as_f64().unwrap() - x).abs() < 1e-6 && (a[1].as_f64().unwrap() - y).abs() < 1e-6
}

/// Pins a rectangle made by `sketch.rectangle`: its first corner and the
/// lengths of the first two sides (width and height as drawn).
fn modify_pin_rectangle(s: &mut Session, lines: &[Value]) {
    let first = modify_entities(s)
        .into_iter()
        .find(|e| e["id"] == lines[0])
        .unwrap();
    run(
        s,
        "sketch.constrain",
        json!({"kind": "fix", "entities": [first["start"]]}),
    );
    run(
        s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [lines[0]]}),
    );
    run(
        s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [lines[1]]}),
    );
}

fn modify_profile_areas(s: &mut Session) -> Vec<f64> {
    run(s, "sketch.info", json!({}))["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["area"].as_f64().unwrap())
        .collect()
}

#[test]
fn sketch_modify_registry_entries() {
    for name in [
        "sketch.fillet",
        "sketch.trim",
        "sketch.extend",
        "sketch.break",
        "sketch.offset",
        "sketch.mirror",
        "sketch.pattern_rectangular",
        "sketch.pattern_circular",
    ] {
        let spec = find_command(name).unwrap_or_else(|| panic!("{name} is not registered"));
        assert!(!spec.ui_only);
        assert!(spec.applies(&[crate::Context::Sketch]));
        assert!(!spec.applies(&[crate::Context::Model]));
        assert_eq!(spec.category, "Sketch");
        assert_eq!(spec.schema()["type"], "object");
    }
    let hits = matching_commands("fillet", &[crate::Context::Sketch]);
    assert_eq!(hits[0].spec.name, "sketch.fillet");
    assert!(
        matching_commands("fillet", &[crate::Context::Model])
            .iter()
            .all(|m| m.spec.name != "sketch.fillet")
    );
    let hits = matching_commands("trim", &[crate::Context::Sketch]);
    assert_eq!(hits[0].spec.name, "sketch.trim");
    // The model mirror and pattern commands keep their own entries.
    let hits = matching_commands(
        "mirror",
        &[crate::Context::Sketch, crate::Context::HasBodies],
    );
    assert!(hits.iter().any(|m| m.spec.name == "sketch.mirror"));
    assert!(hits.iter().any(|m| m.spec.name == "model.mirror"));
    // Underscore tool names resolve too (MCP).
    assert!(find_command("sketch_pattern_circular").is_some());
}

#[test]
fn sketch_modify_fillet_command_with_parameter_and_extrude() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "r", "expression": "3 mm"}),
    );
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    let rect = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [40, 20]}),
    );
    let lines: Vec<u64> = rect["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.as_u64().unwrap())
        .collect();
    modify_pin_rectangle(&mut s, rect["entities"].as_array().unwrap());
    assert_eq!(
        run(&mut s, "sketch.info", json!({}))["degrees_of_freedom"],
        0
    );
    let depth = s.document.undo_depth();
    let r = run(
        &mut s,
        "sketch.fillet",
        json!({"entities": [lines[0], lines[1]], "radius": "r"}),
    );
    // One undo step for the whole command.
    assert_eq!(s.document.undo_depth(), depth + 1);
    let arc = r["arc"].as_u64().unwrap();
    assert_eq!(r["entities"], json!([arc]));
    assert_eq!(r["modified"].as_array().unwrap().len(), 2);
    assert!(modify_close(&r["center"], 37.0, 3.0), "{}", r["center"]);
    assert_eq!(r["profiles"], 1);
    assert_eq!(r["solve"]["status"], "Ok");
    // Coincident x2, tangent x2, radius x1 were added, plus the virtual sharp
    // at the old corner that keeps the rectangle's two lengths in force
    // (two point-on-curve constraints, two distances).
    assert_eq!(r["constraints"].as_array().unwrap().len(), 5 + 2 + 2);
    assert_eq!(r["replaced_constraints"].as_array().unwrap().len(), 2);
    assert!(r["virtual_sharp"].is_number());
    // The parameter drives the radius: change it and the arc follows.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "r", "expression": "5 mm"}),
    );
    let arcs = modify_of_kind(&mut s, "arc");
    assert_eq!(arcs.len(), 1);
    assert!((arcs[0]["radius"].as_f64().unwrap() - 5.0).abs() < 1e-3);
    // The rectangle is still 40 x 20: only the corner changed.
    let areas = modify_profile_areas(&mut s);
    let expect_area = 800.0 - 25.0 * (1.0 - std::f64::consts::FRAC_PI_4);
    assert!(
        (areas[0] - expect_area).abs() < 0.1,
        "{areas:?} vs {expect_area}"
    );
    // Extrude: 40 x 20 less one rounded corner of radius 5, 10 thick.
    let r = run(&mut s, "model.extrude", json!({"distance": "10"}));
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let info = run(&mut s, "body.info", json!({"body": body}));
    let expect = (800.0 - 25.0 * (1.0 - std::f64::consts::FRAC_PI_4)) * 10.0;
    let v = info["volume"].as_f64().unwrap();
    assert!((v - expect).abs() < expect * 2e-3, "{v} vs {expect}");
}

#[test]
fn sketch_modify_fillet_corner_point_and_errors() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({}));
    let line = run(
        &mut s,
        "sketch.polyline",
        json!({"points": [[0, 0], [10, 0], [10, 10]]}),
    );
    let ids = line["entities"].as_array().unwrap().clone();
    // The shared corner is the end point of the first line.
    let first = modify_entities(&mut s)
        .into_iter()
        .find(|e| e["id"] == ids[0])
        .unwrap();
    let corner = first["end"].as_u64().unwrap();
    let r = run(
        &mut s,
        "sketch.fillet",
        json!({"entities": [corner], "radius": 2}),
    );
    assert!(modify_close(&r["center"], 8.0, 2.0), "{}", r["center"]);
    // A radius that does not fit is an error and changes nothing.
    let depth = s.document.undo_depth();
    let before = run(&mut s, "sketch.info", json!({}))["entities"].clone();
    let err = execute(
        &mut s,
        "sketch.fillet",
        &json!({"entities": [ids[0], ids[1]], "radius": 500}),
    )
    .unwrap_err();
    assert!(matches!(err, crate::ApiError::Failed(_)), "{err}");
    assert_eq!(s.document.undo_depth(), depth);
    assert_eq!(run(&mut s, "sketch.info", json!({}))["entities"], before);
    let err = execute(
        &mut s,
        "sketch.fillet",
        &json!({"entities": [ids[0]], "radius": 1}),
    )
    .unwrap_err();
    assert!(matches!(err, crate::ApiError::InvalidParam(_)), "{err}");
    let err = execute(
        &mut s,
        "sketch.fillet",
        &json!({"entities": [1, 2, 3], "radius": 1}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("two curves"), "{err}");
    // Outside sketch mode there is no sketch to act on.
    run(&mut s, "sketch.finish", json!({}));
    let err = execute(&mut s, "sketch.trim", &json!({"at": [1, 1]})).unwrap_err();
    assert!(err.to_string().contains("no sketch"), "{err}");
}

#[test]
fn sketch_modify_trim_extend_break_commands() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({}));
    let a = run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [10, 0]}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "sketch.line",
        json!({"start": [3, -1], "end": [3, 1]}),
    );
    run(
        &mut s,
        "sketch.line",
        json!({"start": [7, -1], "end": [7, 1]}),
    );
    // Trim by clicking: the nearest curve to the click is used.
    let r = run(&mut s, "sketch.trim", json!({"at": [5, 0.05]}));
    assert_eq!(r["modified"], json!([a]));
    assert_eq!(r["created"].as_array().unwrap().len(), 1);
    assert_eq!(modify_of_kind(&mut s, "line").len(), 4);
    assert_eq!(modify_constraints(&mut s, "Point on curve"), 2);
    assert_eq!(modify_constraints(&mut s, "Collinear"), 1);
    // The right part is now [7, 10]. Its start touches the line at x = 7,
    // so extending it runs on to the line at x = 3.
    let second = r["created"][0].as_u64().unwrap();
    let r = run(
        &mut s,
        "sketch.extend",
        json!({"at": [7.1, 0], "entity": second}),
    );
    assert_eq!(r["modified"], json!([second]));
    let lines = modify_of_kind(&mut s, "line");
    let ext = lines.iter().find(|l| l["id"] == second).unwrap();
    assert!(modify_close(&ext["from"], 3.0, 0.0), "{}", ext["from"]);
    // Break the left part at x = 1.
    let r = run(&mut s, "sketch.break", json!({"at": [1, 0], "entity": a}));
    assert_eq!(r["created"].as_array().unwrap().len(), 1);
    assert!(modify_constraints(&mut s, "Coincident") >= 1);
    // A circle breaks into two arcs.
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [20, 20], "radius": 2}),
    );
    let before = modify_of_kind(&mut s, "arc").len();
    run(&mut s, "sketch.break", json!({"at": [22, 20]}));
    assert_eq!(modify_of_kind(&mut s, "arc").len(), before + 2);
    // Errors.
    let err = execute(
        &mut s,
        "sketch.extend",
        &json!({"at": [20, 20], "entity": 9999}),
    )
    .unwrap_err();
    assert!(matches!(err, crate::ApiError::InvalidParam(_)), "{err}");
    let err = execute(&mut s, "sketch.break", &json!({"at": [500, 500]})).unwrap_err();
    assert!(err.to_string().contains("no curve"), "{err}");
}

#[test]
fn sketch_modify_trim_overlapping_rectangles_into_a_cross() {
    // Two overlapping rectangles trimmed into a plus-shaped outline: the
    // pieces inside the other rectangle are removed.
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({}));
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [10, 4]}),
    );
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [3, -3], "corner2": [7, 7]}),
    );
    // The wide rectangle's top and bottom edges inside the tall one, and the
    // tall rectangle's side edges inside the wide one.
    run(&mut s, "sketch.trim", json!({"at": [5, 0]}));
    run(&mut s, "sketch.trim", json!({"at": [5, 4]}));
    run(&mut s, "sketch.trim", json!({"at": [3, 2]}));
    run(&mut s, "sketch.trim", json!({"at": [7, 2]}));
    // One closed plus-shaped outline of area 10*4 + 4*10 - 4*4 = 64 is left.
    let areas = modify_profile_areas(&mut s);
    assert_eq!(areas.len(), 1, "{areas:?}");
    assert!((areas[0] - 64.0).abs() < 1e-6, "{areas:?}");
}

#[test]
fn sketch_offset_is_one_associative_dimension() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({}));
    let rect = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [20, 10]}),
    );
    let first = rect["entities"][0].as_u64().unwrap();
    modify_pin_rectangle(&mut s, rect["entities"].as_array().unwrap());
    let r = run(
        &mut s,
        "sketch.offset",
        json!({"entities": [first], "distance": -2}),
    );
    assert_eq!(r["associative"], true);
    let dims = r["distance_constraints"].as_array().unwrap();
    assert_eq!(dims.len(), 1, "{r}");
    let dim = dims[0].as_u64().unwrap();
    let info = run(&mut s, "sketch.info", json!({}));
    assert_eq!(info["degrees_of_freedom"], 0);
    // One value moves the whole offset: 20 x 10 less a 3 wide ring.
    run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": dim, "value": 3}),
    );
    let a = modify_profile_areas(&mut s);
    assert!(a.iter().any(|x| (x - 14.0 * 4.0).abs() < 1e-6), "{a:?}");
    // Match Topology: an offset that would turn the inner lines
    // round (more than half the height) is refused.
    let err = execute(
        &mut s,
        "sketch.set_dimension",
        &json!({"constraint": dim, "value": 6}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("topology"), "{err}");
    let a = modify_profile_areas(&mut s);
    assert!(a.iter().any(|x| (x - 14.0 * 4.0).abs() < 1e-6), "{a:?}");
    // Deleting the dimension keeps the offset associative with a free
    // (driven) distance; one undo step.
    let depth = s.document.undo_depth();
    run(&mut s, "sketch.delete", json!({"free": [dim]}));
    assert_eq!(s.document.undo_depth(), depth + 1);
    let info = run(&mut s, "sketch.info", json!({}));
    assert_eq!(info["degrees_of_freedom"], 1, "{info}");
    let c = info["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == dim)
        .unwrap()
        .clone();
    assert_eq!(c["driven"], true, "{c}");
    assert_eq!(c["kind"], "Offset");
    assert_eq!(c["pairs"].as_array().unwrap().len(), 4, "{c}");
    // Add Offset Dimension: driving again.
    run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": dim, "driven": false}),
    );
    let info = run(&mut s, "sketch.info", json!({}));
    assert_eq!(info["degrees_of_freedom"], 0);
    // Deleting the constraint breaks the link; 'free' takes only offsets.
    let err = execute(&mut s, "sketch.delete", &json!({"free": [first]})).unwrap_err();
    assert!(err.to_string().contains("not an offset"), "{err}");
    run(&mut s, "sketch.delete", json!({"constraints": [dim]}));
    let info = run(&mut s, "sketch.info", json!({}));
    assert!(info["degrees_of_freedom"].as_u64().unwrap() > 0, "{info}");
}

/// The pattern `pid` as `sketch.info` lists it.
fn pattern_info(s: &mut Session, pid: u64) -> Value {
    let info = run(s, "sketch.info", json!({}));
    info["patterns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == pid)
        .cloned()
        .unwrap_or_else(|| panic!("no pattern {pid}: {}", info["patterns"]))
}

fn circle_count(s: &mut Session) -> usize {
    let info = run(s, "sketch.info", json!({}));
    info["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "circle")
        .count()
}

#[test]
fn sketch_patterns_are_associative() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "holes", "expression": "3"}),
    );
    run(&mut s, "sketch.create", json!({}));
    let c = run(
        &mut s,
        "sketch.circle",
        json!({"center": [0, 0], "radius": 1}),
    );
    let circle = c["entities"][0].as_u64().unwrap();
    let r = run(
        &mut s,
        "sketch.pattern_rectangular",
        json!({"entities": [circle], "count": "holes", "distance": 20}),
    );
    let pid = r["pattern"].as_u64().expect("a pattern id");
    assert_eq!(circle_count(&mut s), 3);
    let p = pattern_info(&mut s, pid);
    assert_eq!(p["kind"], "rectangular");
    assert_eq!(p["directions"][0]["extent"], true);
    assert_eq!(p["expressions"][0]["expression"], "holes");
    // The parameter drives the quantity: the instances are regenerated
    // and kept in the document (commands find the new copies).
    run(
        &mut s,
        "parameter.set",
        json!({"name": "holes", "expression": "5"}),
    );
    assert_eq!(circle_count(&mut s), 5);
    let p = pattern_info(&mut s, pid);
    assert_eq!(p["instances"].as_array().unwrap().len(), 4);
    let last = p["instances"][3]["entities"][0].as_u64().unwrap();
    let sketch = s.active_sketch.unwrap();
    assert!(
        s.document
            .sketch(sketch)
            .unwrap()
            .sketch
            .entities
            .contains_key(&cad_sketch::EntityId(last as u32))
    );
    // The extent stays 20: the last copy is at x = 20.
    let info = run(&mut s, "sketch.info", json!({}));
    let at = info["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == last)
        .unwrap()["at"]
        .clone();
    assert!(modify_close(&at, 20.0, 0.0), "{at}");
    // Edit: a plain quantity drops the expression; suppress one instance.
    let depth = s.document.undo_depth();
    let e = run(
        &mut s,
        "sketch.pattern_edit",
        json!({"pattern": pid, "count": 4, "suppress": [[2, 0]]}),
    );
    assert_eq!(s.document.undo_depth(), depth + 1);
    assert_eq!(e["suppressed"], json!([[2, 0]]));
    assert_eq!(circle_count(&mut s), 3);
    assert!(
        pattern_info(&mut s, pid)["expressions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    run(
        &mut s,
        "sketch.pattern_edit",
        json!({"entity": circle, "unsuppress": [[2, 0]], "spacing": 5}),
    );
    assert_eq!(circle_count(&mut s), 4);
    assert_eq!(pattern_info(&mut s, pid)["directions"][0]["extent"], false);
    let info = run(&mut s, "sketch.info", json!({}));
    assert_eq!(info["degrees_of_freedom"], 3, "the circle alone is free");
    // Bad edits are refused.
    let err = execute(
        &mut s,
        "sketch.pattern_edit",
        &json!({"pattern": pid, "suppress": [[9, 0]]}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("no instance"), "{err}");
    let err = execute(&mut s, "sketch.pattern_edit", &json!({"pattern": 77})).unwrap_err();
    assert!(err.to_string().contains("no pattern"), "{err}");
    // A circular pattern about a point of the sketch.
    let pt = run(&mut s, "sketch.point", json!({"at": [-10, 0]}));
    let center = pt["entities"][0].as_u64().unwrap();
    let r = run(
        &mut s,
        "sketch.pattern_circular",
        json!({"entities": [circle], "center_point": center, "count": 4, "angle": 90, "symmetric": true}),
    );
    let cp = r["pattern"].as_u64().unwrap();
    let p = pattern_info(&mut s, cp);
    assert_eq!(p["center"]["point"], center);
    assert_eq!(p["symmetric"], true);
    run(
        &mut s,
        "sketch.pattern_edit",
        json!({"pattern": cp, "count": 3, "angle": 60}),
    );
    assert_eq!(
        pattern_info(&mut s, cp)["instances"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn sketch_modify_offset_command_with_parameter() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "wall", "expression": "2 mm"}),
    );
    run(&mut s, "sketch.create", json!({}));
    let rect = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [20, 10]}),
    );
    let first = rect["entities"][0].as_u64().unwrap();
    modify_pin_rectangle(&mut s, rect["entities"].as_array().unwrap());
    let r = run(
        &mut s,
        "sketch.offset",
        json!({"entities": [first], "distance": "-wall"}),
    );
    assert_eq!(r["chains"].as_array().unwrap().len(), 1);
    assert_eq!(r["chains"][0].as_array().unwrap().len(), 4);
    assert_eq!(r["associative"], true);
    assert!(!r["distance_constraints"].as_array().unwrap().is_empty());
    // The inner rectangle is 16 x 6 = 96; the ring around it 200 - 96 = 104.
    let a = modify_profile_areas(&mut s);
    assert!(a.iter().any(|x| (x - 104.0).abs() < 1e-6), "{a:?}");
    assert!(a.iter().any(|x| (x - 96.0).abs() < 1e-6), "{a:?}");
    // The parameter drives every offset distance.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "wall", "expression": "1 mm"}),
    );
    let a = modify_profile_areas(&mut s);
    assert!(
        a.iter().any(|x| (x - (200.0 - 18.0 * 8.0)).abs() < 1e-6),
        "{a:?}"
    );
    // `toward` picks the side: outwards from a point outside, with rounded
    // corners; the copies can be made construction geometry.
    let r = run(
        &mut s,
        "sketch.offset",
        json!({"entities": [first], "distance": 3, "toward": [100, 100], "construction": true}),
    );
    assert_eq!(r["chains"][0].as_array().unwrap().len(), 8);
    let construction = modify_entities(&mut s)
        .iter()
        .filter(|e| e["construction"] == true)
        .count();
    assert_eq!(construction, 8);
    // Collapsing offsets are reported.
    let err = execute(
        &mut s,
        "sketch.offset",
        &json!({"entities": [first], "distance": -6}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("collapses"), "{err}");
    // A circle offsets on its own, with the selection as default input.
    let c = run(
        &mut s,
        "sketch.circle",
        json!({"center": [50, 50], "radius": 4}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    run(&mut s, "select.set", json!({"entities": [c]}));
    let r = run(&mut s, "sketch.offset", json!({"distance": 1.5}));
    let ids = r["chains"][0].as_array().unwrap();
    let off = modify_of_kind(&mut s, "circle")
        .into_iter()
        .find(|e| e["id"] == ids[0])
        .unwrap();
    assert!((off["radius"].as_f64().unwrap() - 5.5).abs() < 1e-9);
}

#[test]
fn sketch_modify_mirror_and_patterns() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({}));
    let axis = run(
        &mut s,
        "sketch.line",
        json!({"start": [0, -20], "end": [0, 20], "construction": true}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    let circle = run(
        &mut s,
        "sketch.circle",
        json!({"center": [5, 3], "radius": 1}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    let line = run(
        &mut s,
        "sketch.line",
        json!({"start": [2, 5], "end": [8, 9]}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    let r = run(
        &mut s,
        "sketch.mirror",
        json!({"entities": [circle, line], "axis": axis}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 2);
    assert_eq!(r["mapping"].as_array().unwrap().len(), 2 + 3);
    assert_eq!(modify_constraints(&mut s, "Symmetric"), 1 + 2);
    let circles = modify_of_kind(&mut s, "circle");
    assert_eq!(circles.len(), 2);
    let mirrored = circles
        .iter()
        .find(|c| c["id"] == r["entities"][0])
        .unwrap();
    assert!(
        modify_close(&mirrored["at"], -5.0, 3.0),
        "{}",
        mirrored["at"]
    );
    // Rectangular pattern of the circle: 3 across by 2 down, with the total
    // distance given for the first direction.
    let r = run(
        &mut s,
        "sketch.pattern_rectangular",
        json!({"entities": [circle], "count": 3, "distance": 20, "count2": 2, "spacing2": -6}),
    );
    assert_eq!(r["copies"].as_array().unwrap().len(), 5);
    let centres: Vec<(f64, f64)> = modify_of_kind(&mut s, "circle")
        .iter()
        .filter(|c| r["entities"].as_array().unwrap().contains(&c["id"]))
        .map(|c| (c["at"][0].as_f64().unwrap(), c["at"][1].as_f64().unwrap()))
        .collect();
    assert_eq!(centres.len(), 5);
    for (x, y) in [
        (15.0, 3.0),
        (25.0, 3.0),
        (5.0, -3.0),
        (15.0, -3.0),
        (25.0, -3.0),
    ] {
        assert!(
            centres
                .iter()
                .any(|c| (c.0 - x).abs() < 1e-9 && (c.1 - y).abs() < 1e-9),
            "missing ({x}, {y}) in {centres:?}"
        );
    }
    // Circular pattern: 6 around the origin makes 5 copies of the line.
    let n = modify_of_kind(&mut s, "line").len();
    let r = run(
        &mut s,
        "sketch.pattern_circular",
        json!({"entities": [line], "center": [0, 0], "count": 6}),
    );
    assert_eq!(r["copies"].as_array().unwrap().len(), 5);
    assert_eq!(r["solve"]["status"], "Ok");
    assert_eq!(modify_of_kind(&mut s, "line").len(), n + 5);
    // The whole command is one undo step.
    run(&mut s, "document.undo", json!({}));
    assert_eq!(modify_of_kind(&mut s, "line").len(), n);
    // Errors: missing spacing, bad axis, nothing selected.
    let err = execute(
        &mut s,
        "sketch.pattern_rectangular",
        &json!({"entities": [circle], "count": 3}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("spacing"), "{err}");
    let err = execute(
        &mut s,
        "sketch.mirror",
        &json!({"entities": [circle], "axis": circle}),
    )
    .unwrap_err();
    assert!(matches!(err, crate::ApiError::InvalidParam(_)), "{err}");
    run(&mut s, "select.clear", json!({}));
    let err = execute(&mut s, "sketch.mirror", &json!({"axis": axis})).unwrap_err();
    assert!(err.to_string().contains("none selected"), "{err}");
}

#[test]
fn sketch_modify_cleans_up_dimension_expressions() {
    // Dimension expressions of constraints a tool removed go away with them,
    // and the document still regenerates and survives a save round trip.
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "len", "expression": "10 mm"}),
    );
    let sketch = run(&mut s, "sketch.create", json!({}))["sketch"]
        .as_u64()
        .unwrap();
    let l = run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [10, 0]}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "sketch.line",
        json!({"start": [4, -2], "end": [4, 2]}),
    );
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l], "value": "len"}),
    );
    // Trimming the end shortens the line: its length dimension goes away,
    // and the stale expression with it.
    let r = run(&mut s, "sketch.trim", json!({"at": [8, 0], "entity": l}));
    assert!(
        r["dropped_constraints"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["kind"] == "Length")
    );
    let info = run(&mut s, "sketch.info", json!({}));
    assert!(
        info["dimension_expressions"].as_array().unwrap().is_empty(),
        "{info}"
    );
    assert_eq!(info["solve"]["status"], "Ok");
    run(
        &mut s,
        "parameter.set",
        json!({"name": "len", "expression": "12 mm"}),
    );
    let dir = std::env::temp_dir().join(format!("cad-api-modify-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("m.cadt");
    run(
        &mut s,
        "document.save",
        json!({"path": path.display().to_string()}),
    );
    run(
        &mut s,
        "document.open",
        json!({"path": path.display().to_string()}),
    );
    run(&mut s, "sketch.activate", json!({"id": sketch}));
    assert_eq!(modify_of_kind(&mut s, "line").len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sketch_modify_takes_entities_from_the_selection() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({}));
    let lines = run(
        &mut s,
        "sketch.polyline",
        json!({"points": [[0, 0], [10, 0], [10, 10]]}),
    );
    let ids = lines["entities"].as_array().unwrap().clone();
    run(&mut s, "select.set", json!({"entities": ids}));
    // The selection feeds the fillet; crossing picks are optional.
    let r = run(
        &mut s,
        "sketch.fillet",
        json!({"radius": 2.5, "picks": [[5, 0], [10, 5]]}),
    );
    assert!(modify_close(&r["center"], 7.5, 2.5), "{}", r["center"]);
    // End points in a selection are ignored by the offset tool.
    let all: Vec<u64> = modify_entities(&mut s)
        .iter()
        .map(|e| e["id"].as_u64().unwrap())
        .collect();
    run(&mut s, "select.set", json!({"entities": all}));
    let r = run(&mut s, "sketch.offset", json!({"distance": 1}));
    assert_eq!(r["chains"].as_array().unwrap().len(), 1);
}

#[test]
fn sketch_modify_refuses_absurd_results() {
    // Distances that would blow the sketch up to astronomical size are
    // refused (profile extraction on a circle of radius 1e12 never ends) and
    // change nothing.
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({}));
    let c = run(
        &mut s,
        "sketch.circle",
        json!({"center": [0, 0], "radius": 5}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    let depth = s.document.undo_depth();
    for (name, args) in [
        ("sketch.offset", json!({"entities": [c], "distance": 1e12})),
        (
            "sketch.pattern_rectangular",
            json!({"entities": [c], "count": 3, "spacing": 1e12}),
        ),
        (
            "sketch.pattern_circular",
            json!({"entities": [c], "center": [1e13, 0], "count": 3}),
        ),
    ] {
        let err = execute(&mut s, name, &args).unwrap_err();
        assert!(
            matches!(err, crate::ApiError::InvalidParam(_)),
            "{name}: {err}"
        );
        assert!(err.to_string().contains("across"), "{name}: {err}");
        assert_eq!(
            s.document.undo_depth(),
            depth,
            "{name} changed the document"
        );
    }
    // Sensible large values are fine: a metre away is not astronomical.
    run(
        &mut s,
        "sketch.pattern_rectangular",
        json!({"entities": [c], "count": 2, "spacing": 1000}),
    );
    // Without a sketch there is nothing to act on.
    run(&mut s, "sketch.finish", json!({}));
    let err = execute(
        &mut s,
        "sketch.mirror",
        &json!({"axis": 1, "entities": [c]}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("no sketch"), "{err}");
}

/// The sketch modify commands never panic and never leave the document in a
/// state that fails to regenerate, whatever the arguments.
#[test]
fn sketch_modify_commands_survive_arbitrary_arguments() {
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
        fn unit(&mut self) -> f64 {
            (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }
        fn pick(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }
    let names = [
        "sketch.fillet",
        "sketch.trim",
        "sketch.extend",
        "sketch.break",
        "sketch.offset",
        "sketch.mirror",
        "sketch.pattern_rectangular",
        "sketch.pattern_circular",
    ];
    for seed in 1..=60u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut s = Session::new();
        run(&mut s, "sketch.create", json!({}));
        run(
            &mut s,
            "sketch.polyline",
            json!({"points": [[0, 0], [20, 0], [20, 10], [0, 10]], "closed": true}),
        );
        run(
            &mut s,
            "sketch.circle",
            json!({"center": [10, 5], "radius": 3}),
        );
        run(
            &mut s,
            "sketch.arc",
            json!({"start": [30, 0], "end": [30, 10], "mid": [35, 5]}),
        );
        run(
            &mut s,
            "sketch.line",
            json!({"start": [-5, -5], "end": [30, 15]}),
        );
        run(
            &mut s,
            "sketch.spline",
            json!({"points": [[0, 20], [5, 25], [10, 20]]}),
        );
        let setup_depth = s.document.undo_depth();
        for _ in 0..60 {
            let name = names[rng.pick(names.len())];
            // Mostly ids that exist, sometimes ones that do not.
            let id = |rng: &mut Rng| -> Value {
                match rng.pick(12) {
                    0 => json!(9999),
                    1 => json!(-3),
                    2 => json!("x"),
                    3 => Value::Null,
                    _ => json!(rng.pick(24)),
                }
            };
            let num = |rng: &mut Rng| -> Value {
                match rng.pick(10) {
                    0 => json!(0),
                    1 => json!(-1.5),
                    2 => json!("2*3"),
                    3 => json!("nonsense"),
                    4 => json!(1e12),
                    _ => json!(rng.unit() * 8.0),
                }
            };
            let pt = |rng: &mut Rng| json!([rng.unit() * 40.0 - 5.0, rng.unit() * 30.0 - 5.0]);
            let args = match name {
                "sketch.fillet" => json!({
                    "entities": [id(&mut rng), id(&mut rng)],
                    "radius": num(&mut rng),
                    "picks": [pt(&mut rng), pt(&mut rng)],
                }),
                "sketch.trim" | "sketch.extend" => {
                    json!({"at": pt(&mut rng), "entity": id(&mut rng)})
                }
                "sketch.break" => {
                    json!({"at": pt(&mut rng), "entity": id(&mut rng), "at2": pt(&mut rng)})
                }
                "sketch.offset" => json!({
                    "entities": [id(&mut rng)],
                    "distance": num(&mut rng),
                    "toward": pt(&mut rng),
                }),
                "sketch.mirror" => json!({
                    "entities": [id(&mut rng), id(&mut rng), id(&mut rng)],
                    "axis": id(&mut rng),
                }),
                "sketch.pattern_rectangular" => json!({
                    "entities": [id(&mut rng), id(&mut rng)],
                    "count": rng.pick(6),
                    "spacing": num(&mut rng),
                    "count2": rng.pick(3),
                    "distance2": num(&mut rng),
                    "symmetric": rng.pick(2) == 0,
                }),
                _ => json!({
                    "entities": [id(&mut rng), id(&mut rng)],
                    "center": pt(&mut rng),
                    "count": rng.pick(7),
                    "angle": num(&mut rng),
                }),
            };
            let depth = s.document.undo_depth();
            match execute(&mut s, name, &args) {
                Ok(v) => assert!(v["sketch"].is_number(), "{name} {args}: {v}"),
                Err(_) => assert_eq!(
                    s.document.undo_depth(),
                    depth,
                    "{name} {args}: a failed command must not change the document"
                ),
            }
            // The sketch always solves cleanly and its entities stay finite.
            let info = run(&mut s, "sketch.info", json!({}));
            assert_eq!(info["solve"]["status"], "Ok", "{name} {args}");
            for e in info["entities"].as_array().unwrap() {
                for key in ["at", "from", "to"] {
                    if let Some(p) = e[key].as_array() {
                        assert!(p.iter().all(|x| x.as_f64().is_some_and(f64::is_finite)));
                    }
                }
            }
            if rng.pick(8) == 0 && s.document.undo_depth() > setup_depth {
                run(&mut s, "document.undo", json!({}));
            }
        }
    }
}

// ---------------------------------------------------------------------
// Sketch foundations: origin point, conflict refusal, anchored solving
// ---------------------------------------------------------------------

#[test]
fn new_sketches_carry_an_origin_point_that_cannot_be_deleted() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    let info = run(&mut s, "sketch.info", json!({}));
    let origin = info["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == cad_sketch::Sketch::ORIGIN.0)
        .cloned()
        .expect("origin point listed");
    assert_eq!(origin["kind"], "point");
    assert_eq!(origin["reference"], true);
    // Deleting it is refused (it used to succeed and change nothing).
    let depth = s.document.undo_depth();
    let e = execute(
        &mut s,
        "sketch.delete",
        &json!({"entities": [cad_sketch::Sketch::ORIGIN.0]}),
    )
    .expect_err("the origin cannot be deleted");
    assert!(e.to_string().contains("origin"), "{e}");
    assert_eq!(s.document.undo_depth(), depth);
    let info = run(&mut s, "sketch.info", json!({}));
    assert!(
        info["entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["id"] == cad_sketch::Sketch::ORIGIN.0),
        "the origin survives a delete"
    );
    // A point snapped to the origin is pinned there.
    let line = run(
        &mut s,
        "sketch.line",
        json!({"start": [0.0, 0.0], "end": [10.0, 0.0]}),
    );
    let start = line["points"]["start"]
        .as_u64()
        .or_else(|| line["start"].as_u64())
        .unwrap_or_else(|| {
            let sk = s.document.sketch(s.active_sketch.unwrap()).unwrap();
            match sk.sketch.entities
                [&cad_sketch::EntityId(line["entities"][0].as_u64().unwrap() as u32)]
            {
                cad_sketch::Entity::Line { start, .. } => start.0 as u64,
                _ => unreachable!(),
            }
        });
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "coincident", "entities": [start, cad_sketch::Sketch::ORIGIN.0]}),
    );
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [line["entities"][0]], "value": 10}),
    );
    assert_eq!(r["solve"]["dof"], 1, "{r}");
}

#[test]
fn a_conflicting_constraint_is_refused_and_the_sketch_stays_solved() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    let line = run(
        &mut s,
        "sketch.line",
        json!({"start": [0.0, 0.0], "end": [10.0, 0.0]}),
    );
    let l = line["entities"][0].clone();
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l], "value": 10}),
    );
    let before = run(&mut s, "sketch.info", json!({}));
    let err = execute(
        &mut s,
        "sketch.constrain",
        &json!({"kind": "length", "entities": [l], "value": 25}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("conflicts"), "{err}");
    let after = run(&mut s, "sketch.info", json!({}));
    assert_eq!(
        after["constraints"].as_array().unwrap().len(),
        before["constraints"].as_array().unwrap().len(),
        "the refused constraint was not kept"
    );
    assert_eq!(after["solve"]["status"], "Ok");
    // A dimension value the sketch cannot satisfy is refused the same way.
    let cid = before["constraints"][0]["id"].clone();
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "fix", "entities": [line["entities"][0]]}),
    );
    let err = execute(
        &mut s,
        "sketch.set_dimension",
        &json!({"constraint": cid, "value": 99}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("not changed"), "{err}");
}

#[test]
fn a_refused_sketch_edit_leaves_nothing_to_redo() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    let line = run(
        &mut s,
        "sketch.line",
        json!({"start": [0.0, 0.0], "end": [10.0, 0.0]}),
    );
    let l = line["entities"][0].clone();
    let cid = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l], "value": 10}),
    )["constraint"]
        .clone();
    let constraints = |s: &mut Session| {
        run(s, "sketch.info", json!({}))["constraints"]
            .as_array()
            .unwrap()
            .len()
    };
    // A refused constraint is rolled back as if it had never been made:
    // redo (Ctrl+Y in the app) must not bring it back.
    let depth = s.document.undo_depth();
    assert!(
        execute(
            &mut s,
            "sketch.constrain",
            &json!({"kind": "length", "entities": [l], "value": 25})
        )
        .is_err()
    );
    assert_eq!(s.document.undo_depth(), depth);
    assert!(!s.document.can_redo());
    let err = execute(&mut s, "document.redo", &json!({})).unwrap_err();
    assert!(err.to_string().contains("nothing to redo"), "{err}");
    assert_eq!(constraints(&mut s), 1);
    assert_eq!(
        run(&mut s, "sketch.info", json!({}))["solve"]["status"],
        "Ok"
    );
    // The same for a dimension value the sketch cannot satisfy.
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "fix", "entities": [l]}),
    );
    let with_fix = constraints(&mut s);
    let depth = s.document.undo_depth();
    assert!(
        execute(
            &mut s,
            "sketch.set_dimension",
            &json!({"constraint": cid, "value": 99})
        )
        .is_err()
    );
    assert_eq!(s.document.undo_depth(), depth);
    assert!(!s.document.can_redo());
    assert!(execute(&mut s, "document.redo", &json!({})).is_err());
    assert_eq!(constraints(&mut s), with_fix);
    // The history before the refused edits is intact: undo takes the fix
    // away and redo brings it back.
    run(&mut s, "document.undo", json!({}));
    assert_eq!(constraints(&mut s), 1);
    run(&mut s, "document.redo", json!({}));
    assert_eq!(constraints(&mut s), with_fix);
}

#[test]
fn constraining_keeps_the_first_pick_still() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    let a = run(
        &mut s,
        "sketch.line",
        json!({"start": [0.0, 0.0], "end": [10.0, 0.0]}),
    )["entities"][0]
        .clone();
    let b = run(
        &mut s,
        "sketch.line",
        json!({"start": [0.0, 5.0], "end": [10.0, 8.0]}),
    )["entities"][0]
        .clone();
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "parallel", "entities": [a, b]}),
    );
    let info = run(&mut s, "sketch.info", json!({}));
    let ents = info["entities"].as_array().unwrap();
    let line_a = ents.iter().find(|e| e["id"] == a).unwrap();
    let line_b = ents.iter().find(|e| e["id"] == b).unwrap();
    assert!(
        (line_a["to"][1].as_f64().unwrap()).abs() < 1e-4,
        "a stayed horizontal: {line_a}"
    );
    assert!(
        (line_b["from"][1].as_f64().unwrap() - line_b["to"][1].as_f64().unwrap()).abs() < 1e-4,
        "b turned parallel: {line_b}"
    );
}

// ---------------------------------------------------------------------
// Project / Include
// ---------------------------------------------------------------------

#[test]
fn projected_edges_follow_the_model() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "20 mm"}),
    );
    let b = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": ["w", "10", "5"]}),
    );
    let body = b["feature"]["created"][0].as_str().unwrap().to_string();
    let faces = run(&mut s, "body.faces", json!({"body": body}));
    let top = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["normal"][2].as_f64().unwrap() > 0.9)
        .unwrap()["name"]
        .as_str()
        .unwrap()
        .to_string();
    run(
        &mut s,
        "sketch.create",
        json!({"plane": format!("{body}/{top}")}),
    );
    let edges = run(&mut s, "body.edges", json!({"body": body}));
    let top_edges: Vec<String> = edges["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["mid"][2].as_f64().unwrap() > 4.9)
        .map(|e| format!("{body}/{}", e["name"].as_str().unwrap()))
        .collect();
    assert_eq!(top_edges.len(), 4, "{edges}");
    let r = run(&mut s, "sketch.project", json!({"edges": top_edges}));
    assert_eq!(r["entities"].as_array().unwrap().len(), 4);
    assert_eq!(r["profiles"], 1);
    let info = run(&mut s, "sketch.info", json!({}));
    let lines: Vec<&Value> = info["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "line")
        .collect();
    assert_eq!(lines.len(), 4);
    assert!(lines.iter().all(|e| e["reference"] == true));
    assert_eq!(info["solve"]["dof"], 0, "projected geometry is pinned");
    assert_eq!(info["projections"].as_array().unwrap().len(), 4);
    let ex = run(
        &mut s,
        "model.extrude",
        json!({"distance": 3, "operation": "join"}),
    );
    assert_eq!(ex["feature"]["status"], "ok", "{ex}");
    let v1 = run(&mut s, "body.info", json!({"body": body}))["volume"]
        .as_f64()
        .unwrap();
    assert!((v1 - 20.0 * 10.0 * 8.0).abs() < 1e-3, "{v1}");
    // Widen the box: the projected lines follow and the extrusion with them.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "30 mm"}),
    );
    let v2 = run(&mut s, "body.info", json!({"body": body}))["volume"]
        .as_f64()
        .unwrap();
    assert!((v2 - 30.0 * 10.0 * 8.0).abs() < 1e-3, "{v2}");
    let d = run(&mut s, "document.info", json!({}));
    assert!(d["problems"].as_array().unwrap().is_empty(), "{d}");
}

#[test]
fn projected_sketch_geometry_follows_its_source_until_the_link_breaks() {
    let mut s = Session::new();
    let a = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"]
        .as_u64()
        .unwrap();
    let c = run(
        &mut s,
        "sketch.circle",
        json!({"center": [10, 10], "radius": 3}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    run(&mut s, "sketch.finish", json!({}));
    let plane = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 5}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    let b = run(&mut s, "sketch.create", json!({"plane": plane}))["sketch"]
        .as_u64()
        .unwrap();
    let r = run(
        &mut s,
        "sketch.project",
        json!({"sketch_entities": [{"sketch": a, "entity": c}]}),
    );
    let pc = r["entities"][0].as_u64().unwrap();
    let circle_of = |s: &mut Session| -> Value {
        run(s, "sketch.info", json!({"sketch": b}))["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == pc)
            .cloned()
            .unwrap()
    };
    let circle = circle_of(&mut s);
    assert_eq!(circle["kind"], "circle");
    assert_eq!(circle["reference"], true);
    assert!(
        (circle["radius"].as_f64().unwrap() - 3.0).abs() < 1e-6,
        "{circle}"
    );
    assert_eq!(r["profiles"], 1);
    // Change the source: the projection follows.
    run(
        &mut s,
        "sketch.constrain",
        json!({"sketch": a, "kind": "diameter", "entities": [c], "value": 10}),
    );
    let circle = circle_of(&mut s);
    assert!(
        (circle["radius"].as_f64().unwrap() - 5.0).abs() < 1e-6,
        "{circle}"
    );
    // Break the link: ordinary geometry from now on.
    run(
        &mut s,
        "sketch.break_link",
        json!({"sketch": b, "entities": [pc]}),
    );
    let circle = circle_of(&mut s);
    assert_eq!(circle["reference"], false);
    let info = run(&mut s, "sketch.info", json!({"sketch": b}));
    assert!(info["projections"].as_array().unwrap().is_empty());
    let dim = run(&mut s, "sketch.info", json!({"sketch": a}))["constraints"][0]["id"].clone();
    run(
        &mut s,
        "sketch.set_dimension",
        json!({"sketch": a, "constraint": dim, "value": 2}),
    );
    let circle = circle_of(&mut s);
    assert!(
        (circle["radius"].as_f64().unwrap() - 5.0).abs() < 1e-6,
        "unlinked: {circle}"
    );
}
/// A box `w` × 10 × 10 (parameter `w` = 20 mm) and a sketch on a plane
/// half way up it. Returns the body id and the sketch id.
fn intersect_box_and_mid_plane(s: &mut Session) -> (String, u64) {
    run(
        s,
        "parameter.set",
        json!({"name": "w", "expression": "20 mm"}),
    );
    let b = run(
        s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": ["w", "10", "10"]}),
    );
    let body = b["feature"]["created"][0].as_str().unwrap().to_string();
    let plane = run(
        s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 5}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    let sketch = run(s, "sketch.create", json!({"plane": plane}))["sketch"]
        .as_u64()
        .unwrap();
    (body, sketch)
}

/// The `[from, to]` end points of a sketch line as listed by `sketch.info`.
fn line_ends(s: &mut Session, line: u64) -> (Value, Value) {
    let sk = info(s);
    let e = sk["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == line)
        .cloned()
        .unwrap();
    let at = |id: &Value| {
        sk["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == *id)
            .unwrap()["at"]
            .clone()
    };
    (at(&e["start"]), at(&e["end"]))
}

#[test]
fn intersected_box_section_follows_the_model() {
    let mut s = Session::new();
    let (body, _) = intersect_box_and_mid_plane(&mut s);
    let r = run(&mut s, "sketch.intersect", json!({"bodies": [body]}));
    assert_eq!(r["entities"].as_array().unwrap().len(), 4, "{r}");
    assert_eq!(r["points"].as_array().unwrap().len(), 4, "{r}");
    assert_eq!(r["profiles"], 1);
    let sk = info(&mut s);
    let lines: Vec<&Value> = sk["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "line")
        .collect();
    assert_eq!(lines.len(), 4);
    assert!(lines.iter().all(|e| e["reference"] == true));
    assert_eq!(sk["solve"]["dof"], 0, "section geometry is pinned");
    let projections = sk["projections"].as_array().unwrap();
    assert_eq!(projections.len(), 4);
    for p in projections {
        let src = &p["source"]["Intersect"];
        assert_eq!(src["body"], json!({"feature": 1, "index": 0}), "{p}");
        assert!(src["face"].is_object() && src["hint"].is_array(), "{p}");
    }
    assert_close(
        sk["profiles"][0]["area"].as_f64().unwrap(),
        200.0,
        1e-6,
        "section area",
    );
    // A slab extruded from the section follows the box.
    let ex = run(&mut s, "model.extrude", json!({"distance": 3}));
    assert_eq!(ex["feature"]["status"], "ok", "{ex}");
    let slab = ex["feature"]["created"][0].as_str().unwrap().to_string();
    let volume = |s: &mut Session| {
        run(s, "body.info", json!({"body": slab}))["volume"]
            .as_f64()
            .unwrap()
    };
    assert_close(volume(&mut s), 20.0 * 10.0 * 3.0, 1e-3, "slab");
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "30 mm"}),
    );
    assert_close(volume(&mut s), 30.0 * 10.0 * 3.0, 1e-3, "widened slab");
    let d = run(&mut s, "document.info", json!({}));
    assert!(d["problems"].as_array().unwrap().is_empty(), "{d}");
    // Raising the plane above the box loses the curves: the sketch warns
    // and keeps their last geometry.
    let plane = run(&mut s, "feature.list", json!({}))["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["kind"] == "Plane")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "feature.edit",
        json!({"id": plane, "changes": {"distance": 50}}),
    );
    let d = run(&mut s, "document.info", json!({}));
    let problems = d["problems"].to_string();
    assert!(problems.contains("lost"), "{d}");
}

#[test]
fn intersecting_a_cylinder_with_a_tilted_plane_gives_an_ellipse() {
    use std::f64::consts::PI;
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "r", "expression": "2 mm"}),
    );
    let c = run(
        &mut s,
        "model.cylinder",
        json!({"base": [0, 0, -10], "radius": "r", "height": 20}),
    );
    let body = c["feature"]["created"][0].as_str().unwrap().to_string();
    let plane = run(
        &mut s,
        "model.plane_angled",
        json!({"angle": 30, "axis_origin": [0, 0], "axis_dir": [1, 0]}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    run(&mut s, "sketch.create", json!({"plane": plane}));
    let r = run(&mut s, "sketch.intersect", json!({"bodies": [body]}));
    assert_eq!(r["entities"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(r["profiles"], 1);
    let ellipse = |s: &mut Session| -> Value {
        info(s)["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["kind"] == "ellipse")
            .cloned()
            .unwrap()
    };
    let cos30 = 30f64.to_radians().cos();
    let e = ellipse(&mut s);
    assert_eq!(e["reference"], true);
    assert_close(
        e["major_radius"].as_f64().unwrap(),
        2.0 / cos30,
        1e-6,
        "major",
    );
    assert_close(e["minor_radius"].as_f64().unwrap(), 2.0, 1e-6, "minor");
    assert_eq!(dof(&mut s), 0);
    // The ellipse follows the cylinder.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "r", "expression": "3 mm"}),
    );
    let e = ellipse(&mut s);
    assert_close(
        e["major_radius"].as_f64().unwrap(),
        3.0 / cos30,
        1e-6,
        "major",
    );
    assert_close(e["minor_radius"].as_f64().unwrap(), 3.0, 1e-6, "minor");
    let expect = PI * 3.0 * 3.0 / cos30;
    assert_close(area(&mut s), expect, expect * 5e-3, "ellipse area");
}

#[test]
fn intersected_curves_unlink_with_break_link() {
    let mut s = Session::new();
    let (body, _) = intersect_box_and_mid_plane(&mut s);
    let r = run(&mut s, "sketch.intersect", json!({"bodies": [body]}));
    let lines = ids(&r["entities"]);
    let freed = run(&mut s, "sketch.break_link", json!({"entities": lines}));
    assert_eq!(ids(&freed["entities"]).len(), 4, "{freed}");
    let sk = info(&mut s);
    assert!(sk["projections"].as_array().unwrap().is_empty());
    for l in &lines {
        let e = sk["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == *l)
            .unwrap();
        assert_eq!(e["reference"], false, "{e}");
    }
    assert!(dof(&mut s) > 0, "free lines can move");
    // The model no longer drives them.
    let before: Vec<(Value, Value)> = lines.iter().map(|l| line_ends(&mut s, *l)).collect();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "30 mm"}),
    );
    let after: Vec<(Value, Value)> = lines.iter().map(|l| line_ends(&mut s, *l)).collect();
    assert_eq!(before, after);
    assert_close(area(&mut s), 200.0, 1e-6, "unlinked section");
}

#[test]
fn intersect_faces_include_and_refusals() {
    let mut s = Session::new();
    let (body, sketch) = intersect_box_and_mid_plane(&mut s);
    // Only the curves on the chosen faces.
    let faces = run(&mut s, "body.faces", json!({"body": body}));
    let face_with = |n: usize, sign: f64| {
        faces["faces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["normal"][n].as_f64().unwrap() * sign > 0.9)
            .unwrap()["name"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let right = format!("{body}/{}", face_with(0, 1.0));
    let r = run(&mut s, "sketch.intersect", json!({"faces": [right]}));
    let line = ids(&r["entities"]);
    assert_eq!(line.len(), 1, "{r}");
    let (a, b) = line_ends(&mut s, line[0]);
    assert_close(a[0].as_f64().unwrap(), 20.0, 1e-9, "right side");
    assert_close(b[0].as_f64().unwrap(), 20.0, 1e-9, "right side");
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "25 mm"}),
    );
    let (a, _) = line_ends(&mut s, line[0]);
    assert_close(a[0].as_f64().unwrap(), 25.0, 1e-9, "moved right side");
    // Selected faces are used when nothing is given.
    let front = face_with(1, -1.0);
    run(
        &mut s,
        "select.set",
        json!({"faces": [format!("{body}/{front}")]}),
    );
    let r = run(&mut s, "sketch.intersect", json!({}));
    assert_eq!(ids(&r["entities"]).len(), 1, "{r}");
    run(&mut s, "select.clear", json!({}));
    // Refusals change nothing.
    let depth = s.document.undo_depth();
    let count = info(&mut s)["projections"].as_array().unwrap().len();
    for args in [
        json!({}),
        json!({"faces": [format!("{body}/999:1")]}),
        json!({"bodies": ["77:0"]}),
        json!({"faces": ["nonsense"]}),
    ] {
        assert!(
            execute(&mut s, "sketch.intersect", &args).is_err(),
            "{args}"
        );
    }
    assert_eq!(s.document.undo_depth(), depth);
    assert_eq!(info(&mut s)["projections"].as_array().unwrap().len(), count);
    // A plane missing the body creates nothing.
    let high = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 50}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    let above = run(&mut s, "sketch.create", json!({"plane": high}))["sketch"]
        .as_u64()
        .unwrap();
    let depth = s.document.undo_depth();
    let err = execute(&mut s, "sketch.intersect", &json!({"bodies": [body]})).unwrap_err();
    assert!(err.to_string().contains("does not cut"), "{err}");
    assert_eq!(s.document.undo_depth(), depth);
    let none = run(&mut s, "sketch.info", json!({"sketch": above}));
    assert!(none["projections"].as_array().unwrap().is_empty());
    let first = run(&mut s, "sketch.info", json!({"sketch": sketch}));
    assert_eq!(first["projections"].as_array().unwrap().len(), count);

    // Include: edges in the sketch plane come in linked, others are refused.
    let top = format!("{body}/{}", face_with(2, 1.0));
    run(&mut s, "sketch.create", json!({"plane": top}));
    let edges = run(&mut s, "body.edges", json!({"body": body}));
    let pick = |z: f64| -> Vec<String> {
        edges["edges"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| (e["mid"][2].as_f64().unwrap() - z).abs() < 1e-9)
            .map(|e| format!("{body}/{}", e["name"].as_str().unwrap()))
            .collect()
    };
    let top_edges = pick(10.0);
    assert_eq!(top_edges.len(), 4);
    let r = run(&mut s, "sketch.include", json!({"edges": top_edges}));
    assert_eq!(ids(&r["entities"]).len(), 4, "{r}");
    assert_eq!(r["profiles"], 1);
    assert_eq!(dof(&mut s), 0);
    let depth = s.document.undo_depth();
    let side_edge = pick(5.0)[0].clone();
    let err = execute(&mut s, "sketch.include", &json!({"edges": [side_edge]})).unwrap_err();
    assert!(err.to_string().contains("3D sketches"), "{err}");
    let bottom_vertex = edges["vertices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["point"][2].as_f64().unwrap().abs() < 1e-9)
        .map(|v| format!("{body}/{}", v["name"].as_str().unwrap()))
        .unwrap();
    let err = execute(
        &mut s,
        "sketch.include",
        &json!({"vertices": [bottom_vertex]}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("off the sketch plane"), "{err}");
    assert!(execute(&mut s, "sketch.include", &json!({})).is_err());
    assert_eq!(s.document.undo_depth(), depth);
    // The palette finds both commands in sketch mode.
    let hits = matching_commands("intersect", &[crate::Context::Sketch]);
    assert_eq!(hits[0].spec.name, "sketch.intersect");
    let hits = matching_commands("include 3d", &[crate::Context::Sketch]);
    assert_eq!(hits[0].spec.name, "sketch.include");
}

#[test]
fn faces_and_body_outlines_project_each_curve_once_and_stay_linked() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "20 mm"}),
    );
    let b = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": ["w", "10", "5"]}),
    );
    let body = b["feature"]["created"][0].as_str().unwrap().to_string();
    let c = run(
        &mut s,
        "model.cylinder",
        json!({"base": [40, 5, 0], "radius": 4, "height": 6}),
    );
    let cylinder = c["feature"]["created"][0].as_str().unwrap().to_string();
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    // A body stands for its outline seen along the normal: the box's top
    // and bottom edges fall on each other and the vertical edges are seen
    // end-on, so its four sides come in once; the cylinder gives its rim.
    let r = run(
        &mut s,
        "sketch.project",
        json!({"bodies": [body.clone(), cylinder]}),
    );
    assert_eq!(r["profiles"], 2, "{r}");
    let sk = info(&mut s);
    let projected: Vec<&Value> = sk["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["reference"] == true && e["kind"] != "point")
        .collect();
    let lines = projected.iter().filter(|e| e["kind"] == "line").count();
    assert_eq!(lines, 4, "{projected:?}");
    assert!(
        projected
            .iter()
            .all(|e| e["kind"] == "line" || e["kind"] == "circle" || e["kind"] == "arc")
    );
    let mut areas: Vec<f64> = sk["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["area"].as_f64().unwrap())
        .collect();
    areas.sort_by(f64::total_cmp);
    assert_close(areas[1], 200.0, 1e-6, "the box outline");
    // (Profile areas of curved outlines come from a polygon.)
    let rim = std::f64::consts::PI * 16.0;
    assert_close(areas[0], rim, rim * 5e-3, "the cylinder rim");
    // A wall seen edge-on is one line, and the top face adds only the three
    // edges the wall did not bring.
    let faces = run(&mut s, "body.faces", json!({"body": body}));
    let face_with = |n: usize| {
        let f = faces["faces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["normal"][n].as_f64().unwrap() > 0.9)
            .unwrap();
        format!("{body}/{}", f["name"].as_str().unwrap())
    };
    let (right, top) = (face_with(0), face_with(2));
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    let r = run(&mut s, "sketch.project", json!({"faces": [right]}));
    let wall = ids(&r["entities"]);
    assert_eq!(wall.len(), 1, "{r}");
    let (a, b) = line_ends(&mut s, wall[0]);
    assert_close(a[0].as_f64().unwrap(), 20.0, 1e-9, "the wall");
    assert_close(b[0].as_f64().unwrap(), 20.0, 1e-9, "the wall");
    // The projections follow the model.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "30 mm"}),
    );
    let (a, _) = line_ends(&mut s, wall[0]);
    assert_close(a[0].as_f64().unwrap(), 30.0, 1e-9, "the moved wall");
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    let r = run(
        &mut s,
        "sketch.project",
        json!({"faces": [right.clone(), top.clone()]}),
    );
    assert_eq!(ids(&r["entities"]).len(), 4, "{r}");
    assert_eq!(r["profiles"], 1);
    assert_close(area(&mut s), 300.0, 1e-6, "the top face");
    // Include takes a face lying in the sketch plane, and refuses one that
    // does not.
    run(&mut s, "sketch.create", json!({"plane": top.clone()}));
    let r = run(&mut s, "sketch.include", json!({"faces": [top]}));
    assert_eq!(ids(&r["entities"]).len(), 4, "{r}");
    assert_eq!(r["profiles"], 1);
    let err = execute(&mut s, "sketch.include", &json!({"faces": [right]})).unwrap_err();
    assert!(err.to_string().contains("3D sketches"), "{err}");
    // Nothing given, or an unknown face: an error and no change.
    let depth = s.document.undo_depth();
    for args in [
        json!({}),
        json!({"faces": [format!("{body}/999:1")]}),
        json!({"bodies": ["77:0"]}),
    ] {
        assert!(execute(&mut s, "sketch.project", &args).is_err(), "{args}");
    }
    assert_eq!(s.document.undo_depth(), depth);
}

#[test]
fn intersect_and_include_survive_arbitrary_arguments() {
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
        fn pick(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }
    let names_of = |v: &Value, key: &str, body: &str| -> Vec<String> {
        v[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| format!("{body}/{}", e["name"].as_str().unwrap()))
            .collect()
    };
    let mut created = 0;
    for seed in 1..=12u64 {
        let mut rng = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
        let mut s = Session::new();
        let (body, sketch) = intersect_box_and_mid_plane(&mut s);
        let topo = run(&mut s, "body.edges", json!({"body": body}));
        let faces = run(&mut s, "body.faces", json!({"body": body}));
        let pools = [
            names_of(&topo, "edges", &body),
            names_of(&topo, "vertices", &body),
            names_of(&faces, "faces", &body),
        ];
        for _ in 0..30 {
            let refs = |rng: &mut Rng| -> Value {
                let one = |rng: &mut Rng| -> Value {
                    match rng.pick(9) {
                        0 => json!("1:0/7:7"),
                        1 => json!("garbage"),
                        2 => json!(42),
                        3 => Value::Null,
                        4 => json!({"body": "1:0"}),
                        5 => json!(body.clone()),
                        _ => {
                            let pool = &pools[rng.pick(pools.len())];
                            json!(pool[rng.pick(pool.len())])
                        }
                    }
                };
                match rng.pick(4) {
                    0 => one(rng),
                    1 => json!([]),
                    _ => Value::Array((0..1 + rng.pick(3)).map(|_| one(rng)).collect()),
                }
            };
            let name = ["sketch.intersect", "sketch.include"][rng.pick(2)];
            let mut args = serde_json::Map::new();
            // Half the calls only pass well-formed references.
            let clean = rng.pick(2) == 0;
            for (key, pool) in [
                ("bodies", None),
                ("faces", Some(&pools[2])),
                ("edges", Some(&pools[0])),
                ("vertices", Some(&pools[1])),
            ] {
                if rng.pick(2) == 0 {
                    let v = match (clean, pool) {
                        (false, _) => refs(&mut rng),
                        (true, None) => json!([body.clone()]),
                        (true, Some(pool)) => Value::Array(
                            (0..1 + rng.pick(3))
                                .map(|_| json!(pool[rng.pick(pool.len())]))
                                .collect(),
                        ),
                    };
                    args.insert(key.into(), v);
                }
            }
            match rng.pick(4) {
                0 => {
                    args.insert("sketch".into(), json!(sketch));
                }
                1 => {
                    args.insert("sketch".into(), json!(rng.pick(20)));
                }
                _ => {}
            }
            let args = Value::Object(args);
            let depth = s.document.undo_depth();
            match execute(&mut s, name, &args) {
                Ok(r) => {
                    created += 1;
                    // Whatever was created can be unlinked again.
                    if rng.pick(3) == 0 {
                        let sk = r["sketch"].clone();
                        run(
                            &mut s,
                            "sketch.break_link",
                            json!({"sketch": sk, "entities": r["entities"]}),
                        );
                    }
                }
                Err(_) => assert_eq!(s.document.undo_depth(), depth, "{name} {args}"),
            }
        }
        let d = run(&mut s, "document.info", json!({}));
        assert!(d["problems"].as_array().unwrap().is_empty(), "{d}");
    }
    assert!(created > 10, "only {created} calls succeeded");
}

// ---------------------------------------------------------------------
// Sketch chamfer, scale and move/copy
// ---------------------------------------------------------------------

fn transform_ids(v: &Value) -> Vec<u64> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|e| e.as_u64().unwrap())
        .collect()
}

/// A 40 x 20 rectangle from `sketch.rectangle`, pinned at its first corner
/// with both sides dimensioned. Returns the line ids and the fixed corner.
fn transform_pinned_rectangle(s: &mut Session) -> (Vec<u64>, u64) {
    let rect = run(
        s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [40, 20]}),
    );
    modify_pin_rectangle(s, rect["entities"].as_array().unwrap());
    let lines = transform_ids(&rect["entities"]);
    let first = modify_entities(s)
        .into_iter()
        .find(|e| e["id"] == lines[0])
        .unwrap();
    (lines, first["start"].as_u64().unwrap())
}

/// The end point id of a line.
fn transform_line_end(s: &mut Session, line: u64) -> u64 {
    modify_entities(s)
        .into_iter()
        .find(|e| e["id"] == line)
        .unwrap()["end"]
        .as_u64()
        .unwrap()
}

#[test]
fn sketch_transform_registry_entries() {
    for name in ["sketch.chamfer", "sketch.scale", "sketch.move"] {
        let spec = find_command(name).unwrap_or_else(|| panic!("{name} is not registered"));
        assert!(!spec.ui_only);
        assert!(spec.applies(&[crate::Context::Sketch]));
        assert!(!spec.applies(&[crate::Context::Model]));
        assert_eq!(spec.category, "Sketch");
        assert_eq!(spec.schema()["type"], "object");
    }
    let first = |q: &str| matching_commands(q, &[crate::Context::Sketch])[0].spec.name;
    assert_eq!(first("chamfer"), "sketch.chamfer");
    assert_eq!(first("scale"), "sketch.scale");
    assert_eq!(first("move copy"), "sketch.move");
    // "move" also finds point dragging; both are on top.
    let top: Vec<&str> = matching_commands("move", &[crate::Context::Sketch])
        .iter()
        .take(2)
        .map(|m| m.spec.name)
        .collect();
    assert!(top.contains(&"sketch.move"), "{top:?}");
    assert!(
        matching_commands("copy", &[crate::Context::Sketch])
            .iter()
            .any(|m| m.spec.name == "sketch.move")
    );
    // The body move keeps its own entry outside sketches.
    assert!(
        matching_commands("move", &[crate::Context::Sketch])
            .iter()
            .all(|m| m.spec.name != "model.move")
    );
    assert!(find_command("sketch_chamfer").is_some());
    assert_eq!(
        find_command("sketch.chamfer").unwrap().schema()["required"],
        json!(["distance"])
    );
    assert_eq!(
        find_command("sketch.scale").unwrap().schema()["required"],
        json!(["factor"])
    );
}

#[test]
fn sketch_chamfer_command_types_and_parameters() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "c", "expression": "3 mm"}),
    );
    run(&mut s, "sketch.create", json!({}));
    let (lines, _) = transform_pinned_rectangle(&mut s);
    // CHA-01: an equal-distance chamfer at the corner point of the first two
    // sides, driven by a parameter.
    let corner = transform_line_end(&mut s, lines[0]);
    let depth = s.document.undo_depth();
    let r = run(
        &mut s,
        "sketch.chamfer",
        json!({"entities": [corner], "distance": "c"}),
    );
    assert_eq!(s.document.undo_depth(), depth + 1);
    assert_eq!(r["type"], "equal_distance");
    assert!(modify_close(&r["points"][0], 37.0, 0.0), "{}", r["points"]);
    assert!(modify_close(&r["points"][1], 40.0, 3.0), "{}", r["points"]);
    assert!(modify_close(&r["corner"], 40.0, 0.0));
    assert_eq!(r["virtual_sharp"], corner);
    assert_eq!(r["legs"].as_array().unwrap().len(), 2);
    assert_eq!(r["distance_constraints"].as_array().unwrap().len(), 1);
    assert!(r["angle_constraint"].is_null());
    assert_eq!(r["modified"], json!([lines[0], lines[1]]));
    assert_eq!(r["entities"].as_array().unwrap().len(), 3);
    assert_eq!(r["solve"]["status"], "Ok");
    assert_eq!(r["profiles"], 1);
    let info = run(&mut s, "sketch.info", json!({}));
    assert_eq!(info["degrees_of_freedom"], 0);
    assert!((modify_profile_areas(&mut s)[0] - (800.0 - 4.5)).abs() < 1e-6);
    // Both distances follow the parameter, and the one dimension.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "c", "expression": "5 mm"}),
    );
    assert!((modify_profile_areas(&mut s)[0] - (800.0 - 12.5)).abs() < 1e-5);
    let dim = r["distance_constraints"][0].as_u64().unwrap();
    run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": dim, "value": 4}),
    );
    assert!((modify_profile_areas(&mut s)[0] - (800.0 - 8.0)).abs() < 1e-5);
    // CHA-02: two distances at the next corner, given as the two lines.
    let r = run(
        &mut s,
        "sketch.chamfer",
        json!({"entities": [lines[1], lines[2]], "type": "two_distances", "distance": 2, "distance2": 6}),
    );
    assert!(modify_close(&r["points"][0], 40.0, 18.0), "{}", r["points"]);
    assert!(modify_close(&r["points"][1], 34.0, 20.0), "{}", r["points"]);
    let dims = transform_ids(&r["distance_constraints"]);
    assert_eq!(dims.len(), 2);
    run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": dims[0], "value": 3}),
    );
    let lines_now = modify_of_kind(&mut s, "line");
    let third = lines_now.iter().find(|l| l["id"] == lines[2]).unwrap();
    assert!(
        modify_close(&third["from"], 34.0, 20.0),
        "{}",
        third["from"]
    );
    // CHA-03: distance and angle at the third corner, the angle given in
    // degrees as an expression string.
    let corner = transform_line_end(&mut s, lines[2]);
    let r = run(
        &mut s,
        "sketch.chamfer",
        json!({"entities": [corner], "type": "distance_angle", "distance": 4, "angle": "30 deg"}),
    );
    assert_eq!(r["type"], "distance_angle");
    assert!((r["angle"].as_f64().unwrap() - 30.0).abs() < 1e-9);
    let d2 = 4.0 * 30f64.to_radians().tan();
    assert!(
        modify_close(&r["points"][1], 0.0, 20.0 - d2),
        "{}",
        r["points"]
    );
    let ac = r["angle_constraint"].as_u64().unwrap();
    let info = run(&mut s, "sketch.info", json!({}));
    let angle = info["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == ac)
        .unwrap();
    assert_eq!(angle["kind"], "Angle");
    assert!((angle["value"].as_f64().unwrap() - 30.0).abs() < 1e-6);
    assert!(
        info["dimension_expressions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["constraint"] == ac && e["expression"] == "30 deg")
    );
    assert_eq!(info["degrees_of_freedom"], 0);
    let expect = 800.0 - 8.0 - 0.5 * 3.0 * 6.0 - 0.5 * 4.0 * d2;
    assert!((modify_profile_areas(&mut s)[0] - expect).abs() < 1e-5);
    // Extrude the chamfered plate.
    let r = run(&mut s, "model.extrude", json!({"distance": "10"}));
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let v = run(&mut s, "body.info", json!({"body": body}))["volume"]
        .as_f64()
        .unwrap();
    assert!((v - expect * 10.0).abs() < expect * 10.0 * 1e-3, "{v}");
}

#[test]
fn sketch_chamfer_command_errors_change_nothing() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({}));
    let line = run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [10, 0]}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    let arc = run(
        &mut s,
        "sketch.arc",
        json!({"start": [10, 0], "end": [20, 10], "center": [10, 10]}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    let other = run(
        &mut s,
        "sketch.line",
        json!({"start": [10, 0], "end": [10, -10]}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    let depth = s.document.undo_depth();
    for (args, invalid) in [
        (json!({"entities": [line, arc], "distance": 1}), true),
        (
            json!({"entities": [line, other], "distance": 1, "type": "fancy"}),
            true,
        ),
        (json!({"entities": [line, other], "distance": 0}), true),
        (json!({"entities": [line], "distance": 1}), true),
        (json!({"entities": [line, other], "distance": 50}), false),
        (
            json!({"entities": [line, other], "distance": 1, "type": "distance_angle", "angle": 120}),
            false,
        ),
        (
            json!({"entities": [line, other], "distance": 1, "type": "distance_angle", "angle": "3 mm"}),
            true,
        ),
    ] {
        let err = execute(&mut s, "sketch.chamfer", &args).unwrap_err();
        assert_eq!(
            matches!(err, crate::ApiError::InvalidParam(_)),
            invalid,
            "{args}: {err}"
        );
        assert_eq!(s.document.undo_depth(), depth, "{args}");
    }
    // Two lines from the selection, end points included, are fine.
    let sel: Vec<u64> = modify_entities(&mut s)
        .iter()
        .filter(|e| e["kind"] == "point" || e["id"] == line || e["id"] == other)
        .map(|e| e["id"].as_u64().unwrap())
        .collect();
    run(&mut s, "select.set", json!({"entities": sel}));
    let r = run(&mut s, "sketch.chamfer", json!({"distance": 2}));
    assert!(modify_close(&r["points"][0], 8.0, 0.0), "{}", r["points"]);
    assert!(modify_close(&r["points"][1], 10.0, -2.0), "{}", r["points"]);
}

#[test]
fn sketch_scale_command() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "40 mm"}),
    );
    run(&mut s, "sketch.create", json!({}));
    let rect = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [40, 20]}),
    );
    let lines = transform_ids(&rect["entities"]);
    let first = modify_entities(&mut s)
        .into_iter()
        .find(|e| e["id"] == lines[0])
        .unwrap();
    let corner = first["start"].as_u64().unwrap();
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "fix", "entities": [corner]}),
    );
    let width = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [lines[0]], "value": "w"}),
    )["constraint"]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [lines[1]], "value": 20}),
    );
    // SCL-01: twice the size about the fixed corner.
    let depth = s.document.undo_depth();
    let r = run(
        &mut s,
        "sketch.scale",
        json!({"entities": lines, "point": [0, 0], "factor": 2}),
    );
    assert_eq!(s.document.undo_depth(), depth + 1);
    assert_eq!(r["status"], "complete");
    assert_eq!(r["achieved_factor"], 2.0);
    assert_eq!(r["scaled_constraints"].as_array().unwrap().len(), 2);
    assert_eq!(r["modified"].as_array().unwrap().len(), 4);
    assert_eq!(r["solve"]["status"], "Ok");
    assert!((modify_profile_areas(&mut s)[0] - 3200.0).abs() < 1e-6);
    // The width followed 'w'; it keeps its scaled value instead.
    assert_eq!(r["dropped_expressions"][0]["constraint"], width);
    assert_eq!(r["dropped_expressions"][0]["expression"], "w");
    assert!(
        r["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str().unwrap().contains("no longer follows"))
    );
    let info = run(&mut s, "sketch.info", json!({}));
    assert!(info["dimension_expressions"].as_array().unwrap().is_empty());
    assert_eq!(info["degrees_of_freedom"], 0);
    // One undo step restores the size and the expression.
    run(&mut s, "document.undo", json!({}));
    assert!((modify_profile_areas(&mut s)[0] - 800.0).abs() < 1e-6);
    let info = run(&mut s, "sketch.info", json!({}));
    assert_eq!(info["dimension_expressions"].as_array().unwrap().len(), 1);
    run(&mut s, "document.redo", json!({}));
    assert!((modify_profile_areas(&mut s)[0] - 3200.0).abs() < 1e-6);
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "50 mm"}),
    );
    assert!((modify_profile_areas(&mut s)[0] - 3200.0).abs() < 1e-6);
    // About the fixed corner given as a point entity, by a factor expression.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "k", "expression": "0.5"}),
    );
    let r = run(
        &mut s,
        "sketch.scale",
        json!({"entities": lines, "point_entity": corner, "factor": "k"}),
    );
    assert_eq!(r["status"], "complete");
    assert!(modify_close(&r["center"], 0.0, 0.0));
    assert!((modify_profile_areas(&mut s)[0] - 800.0).abs() < 1e-6);
    // About the middle: the fixed corner stays and the rectangle grows from
    // there.
    let r = run(
        &mut s,
        "sketch.scale",
        json!({"entities": lines, "point": [20, 10], "factor": 2}),
    );
    assert_eq!(r["status"], "partial");
    assert_eq!(r["held"], json!([corner]));
    assert!(!r["holding_constraints"].as_array().unwrap().is_empty());
    assert!((modify_profile_areas(&mut s)[0] - 3200.0).abs() < 1e-5);
    // A line fixed at both ends cannot be scaled: nothing changes.
    let fixed = run(
        &mut s,
        "sketch.line",
        json!({"start": [100, 0], "end": [110, 0]}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    let fixed_line = modify_entities(&mut s)
        .into_iter()
        .find(|e| e["id"] == fixed)
        .unwrap();
    for key in ["start", "end"] {
        run(
            &mut s,
            "sketch.constrain",
            json!({"kind": "fix", "entities": [fixed_line[key]]}),
        );
    }
    let depth = s.document.undo_depth();
    let r = run(
        &mut s,
        "sketch.scale",
        json!({"entities": [fixed], "point": [0, 0], "factor": 3}),
    );
    assert_eq!(r["status"], "blocked");
    assert_eq!(r["achieved_factor"], 1.0);
    assert!(r["modified"].as_array().unwrap().is_empty());
    assert_eq!(s.document.undo_depth(), depth);
    // Errors.
    for args in [
        json!({"entities": lines, "point": [0, 0], "factor": 0}),
        json!({"entities": lines, "point": [0, 0], "factor": "2 mm"}),
        json!({"entities": lines, "factor": 2}),
        json!({"entities": lines, "point_entity": lines[0], "factor": 2}),
        json!({"entities": lines, "point": [0, 0], "factor": 1}),
    ] {
        let err = execute(&mut s, "sketch.scale", &args).unwrap_err();
        assert!(
            matches!(err, crate::ApiError::InvalidParam(_)),
            "{args}: {err}"
        );
        assert_eq!(s.document.undo_depth(), depth, "{args}");
    }
}

#[test]
fn sketch_move_command_modes() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({}));
    let features = s.document.features().len();
    let lines = transform_ids(
        &run(
            &mut s,
            "sketch.polyline",
            json!({"points": [[0, 0], [10, 0], [10, 10]]}),
        )["entities"],
    );
    // Translate the selection: the shared corner moves with it, the other
    // line stretches.
    run(&mut s, "select.set", json!({"entities": [lines[0]]}));
    let depth = s.document.undo_depth();
    let r = run(&mut s, "sketch.move", json!({"delta": [0, 5]}));
    assert_eq!(s.document.undo_depth(), depth + 1);
    assert_eq!(r["mode"], "translate");
    assert_eq!(r["status"], "complete");
    assert!(modify_close(&r["achieved"]["delta"], 0.0, 5.0));
    assert_eq!(r["modified"], json!(lines));
    assert!(r["entities"].as_array().unwrap().is_empty());
    assert_eq!(r["moved"].as_array().unwrap().len(), 2);
    let now = modify_of_kind(&mut s, "line");
    assert!(modify_close(&now[1]["from"], 10.0, 5.0) && modify_close(&now[1]["to"], 10.0, 10.0));
    // MOV-03: moving inside a sketch adds no timeline feature.
    assert_eq!(s.document.features().len(), features);
    // Point to point.
    let r = run(
        &mut s,
        "sketch.move",
        json!({"entities": lines, "mode": "point_to_point", "from": [0, 5], "to": [10, 15]}),
    );
    assert!(modify_close(&r["achieved"]["delta"], 10.0, 10.0));
    let now = modify_of_kind(&mut s, "line");
    assert!(
        modify_close(&now[0]["from"], 10.0, 15.0),
        "{}",
        now[0]["from"]
    );
    // Rotate a rectangle: horizontal/vertical become parallel/perpendicular.
    let rect = transform_ids(
        &run(
            &mut s,
            "sketch.rectangle",
            json!({"corner1": [50, 0], "corner2": [54, 2]}),
        )["entities"],
    );
    let r = run(
        &mut s,
        "sketch.move",
        json!({"entities": rect, "mode": "rotate", "center": [50, 0], "angle": 30}),
    );
    assert_eq!(r["status"], "complete");
    assert!((r["achieved"]["angle"].as_f64().unwrap() - 30.0).abs() < 1e-9);
    assert_eq!(r["dropped_constraints"].as_array().unwrap().len(), 4);
    assert_eq!(modify_constraints(&mut s, "Horizontal"), 0);
    assert_eq!(modify_constraints(&mut s, "Parallel"), 1);
    assert_eq!(modify_constraints(&mut s, "Perpendicular"), 2);
    assert!(
        modify_profile_areas(&mut s)
            .iter()
            .any(|a| (a - 8.0).abs() < 1e-9)
    );
    let corner = modify_of_kind(&mut s, "line")
        .into_iter()
        .find(|l| l["id"] == rect[0])
        .unwrap();
    let c = 30f64.to_radians();
    assert!(modify_close(
        &corner["to"],
        50.0 + 4.0 * c.cos(),
        4.0 * c.sin()
    ));
    // Errors.
    let depth = s.document.undo_depth();
    for args in [
        json!({"entities": lines, "mode": "fly", "delta": [1, 0]}),
        json!({"entities": lines, "mode": "rotate", "angle": 10}),
        json!({"entities": lines, "mode": "rotate", "center": [0, 0]}),
        json!({"entities": lines, "delta": [0, 0]}),
        json!({"entities": lines}),
        json!({"entities": [9999], "delta": [1, 0]}),
    ] {
        let err = execute(&mut s, "sketch.move", &args).unwrap_err();
        assert!(
            matches!(err, crate::ApiError::InvalidParam(_)),
            "{args}: {err}"
        );
        assert_eq!(s.document.undo_depth(), depth, "{args}");
    }
}

/// Free Move turns about the pivot and then shifts, in one undo step: what
/// the manipulator of the Move/Copy dialog does.
#[test]
fn sketch_move_free_move_turns_about_the_pivot_then_shifts() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({}));
    let rect = transform_ids(
        &run(
            &mut s,
            "sketch.rectangle",
            json!({"corner1": [0, 0], "corner2": [4, 2]}),
        )["entities"],
    );
    let depth = s.document.undo_depth();
    let r = run(
        &mut s,
        "sketch.move",
        json!({"entities": rect, "mode": "free_move", "center": [0, 0], "angle": 90, "delta": [10, 0]}),
    );
    assert_eq!(s.document.undo_depth(), depth + 1);
    assert_eq!(r["mode"], "free_move");
    assert_eq!(r["status"], "complete");
    let first = modify_of_kind(&mut s, "line")
        .into_iter()
        .find(|l| l["id"] == rect[0])
        .unwrap();
    assert!(modify_close(&first["from"], 10.0, 0.0), "{}", first["from"]);
    assert!(modify_close(&first["to"], 10.0, 4.0), "{}", first["to"]);
    assert!(
        modify_profile_areas(&mut s)
            .iter()
            .any(|a| (a - 8.0).abs() < 1e-9)
    );
    // Without an angle it is a translation; the angle needs its pivot.
    let r = run(
        &mut s,
        "sketch.move",
        json!({"entities": rect, "mode": "free_move", "delta": [0, 5]}),
    );
    assert!(
        modify_close(&r["achieved"]["delta"], 0.0, 5.0),
        "{}",
        r["achieved"]
    );
    let depth = s.document.undo_depth();
    for args in [
        json!({"entities": rect, "mode": "free_move", "angle": 30}),
        json!({"entities": rect, "mode": "free_move"}),
        json!({"entities": rect, "mode": "free_move", "center": [0, 0], "angle": 360}),
    ] {
        let err = execute(&mut s, "sketch.move", &args).unwrap_err();
        assert!(
            matches!(err, crate::ApiError::InvalidParam(_)),
            "{args}: {err}"
        );
        assert_eq!(s.document.undo_depth(), depth, "{args}");
    }
}

#[test]
fn sketch_move_command_copies_and_constraints() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "h", "expression": "2 mm"}),
    );
    run(&mut s, "sketch.create", json!({}));
    let rect = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [4, 2]}),
    );
    let lines = transform_ids(&rect["entities"]);
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [lines[0]], "value": 4}),
    );
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [lines[1]], "value": "h"}),
    );
    let first = modify_entities(&mut s)
        .into_iter()
        .find(|e| e["id"] == lines[0])
        .unwrap();
    // The width is already defined, so the horizontal dimension can only be
    // a driven (reference) one.
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "horizontal_distance", "entities": [first["start"], first["end"]], "value": 4, "driven": "auto"}),
    );
    assert_eq!(r["driven"], true, "{r}");
    // MOV-02: a rotated copy keeps the internal constraints but not the
    // horizontal dimension.
    let r = run(
        &mut s,
        "sketch.move",
        json!({"entities": lines, "mode": "rotate", "center": [10, 0], "angle": 90, "copy": true}),
    );
    assert_eq!(r["status"], "complete");
    assert_eq!(r["copy"], true);
    let copies = transform_ids(&r["copies"]);
    assert_eq!(copies.len(), 4);
    assert_eq!(r["entities"], json!(copies));
    assert_eq!(modify_of_kind(&mut s, "line").len(), 8);
    assert_eq!(modify_constraints(&mut s, "Horizontal distance"), 1);
    assert_eq!(modify_constraints(&mut s, "Length"), 4);
    assert_eq!(modify_constraints(&mut s, "Parallel"), 1);
    assert_eq!(modify_constraints(&mut s, "Perpendicular"), 2);
    // The copied height follows the same parameter.
    let info = run(&mut s, "sketch.info", json!({}));
    let followers = info["dimension_expressions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["expression"] == "h")
        .count();
    assert_eq!(followers, 2);
    run(
        &mut s,
        "parameter.set",
        json!({"name": "h", "expression": "3 mm"}),
    );
    let areas = modify_profile_areas(&mut s);
    assert_eq!(areas.len(), 2);
    assert!(areas.iter().all(|a| (a - 12.0).abs() < 1e-5), "{areas:?}");
    assert_eq!(
        run(&mut s, "sketch.info", json!({}))["solve"]["status"],
        "Ok"
    );
    // A fixed circle does not move: blocked, nothing changes.
    let c = run(
        &mut s,
        "sketch.circle",
        json!({"center": [30, 30], "radius": 2}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    let centre = modify_entities(&mut s)
        .into_iter()
        .find(|e| e["id"] == c)
        .unwrap()["center"]
        .clone();
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "fix", "entities": [centre]}),
    );
    let depth = s.document.undo_depth();
    let r = run(
        &mut s,
        "sketch.move",
        json!({"entities": [c], "delta": [5, 0]}),
    );
    assert_eq!(r["status"], "blocked");
    assert_eq!(r["held"], json!([centre]));
    assert!(modify_close(&r["achieved"]["delta"], 0.0, 0.0));
    assert!(
        r["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str().unwrap().contains("nothing was changed"))
    );
    assert_eq!(s.document.undo_depth(), depth);
    // A copy of it is free to go.
    let r = run(
        &mut s,
        "sketch.move",
        json!({"entities": [c], "delta": [5, 0], "copy": true}),
    );
    assert_eq!(r["status"], "complete");
    let copy = r["copies"][0].as_u64().unwrap();
    let moved = modify_entities(&mut s)
        .into_iter()
        .find(|e| e["id"] == copy)
        .unwrap();
    assert!(modify_close(&moved["at"], 35.0, 30.0));
    // A dimension to a fixed point lets the circle move only one way.
    let anchor = run(&mut s, "sketch.point", json!({"at": [60, 60]}))["entities"][0]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "fix", "entities": [anchor]}),
    );
    let free = run(
        &mut s,
        "sketch.circle",
        json!({"center": [65, 65], "radius": 1}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    let free_centre = modify_entities(&mut s)
        .into_iter()
        .find(|e| e["id"] == free)
        .unwrap()["center"]
        .clone();
    let hd = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "horizontal_distance", "entities": [anchor, free_centre], "value": 5}),
    )["constraint"]
        .clone();
    let r = run(
        &mut s,
        "sketch.move",
        json!({"entities": [free], "delta": [10, 10]}),
    );
    assert_eq!(r["status"], "partial");
    assert!(
        modify_close(&r["achieved"]["delta"], 0.0, 10.0),
        "{}",
        r["achieved"]
    );
    assert!(r["holding_constraints"].as_array().unwrap().contains(&hd));
    assert!((r["max_deviation"].as_f64().unwrap() - 10.0).abs() < 1e-6);
    assert_eq!(r["solve"]["status"], "Ok");
}

/// The new commands never panic and never leave the document unsolvable,
/// whatever the arguments.
#[test]
fn sketch_transform_commands_survive_arbitrary_arguments() {
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
        fn unit(&mut self) -> f64 {
            (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }
        fn pick(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }
    let names = ["sketch.chamfer", "sketch.scale", "sketch.move"];
    for seed in 1..=40u64 {
        let mut rng = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
        let mut s = Session::new();
        run(&mut s, "sketch.create", json!({}));
        run(
            &mut s,
            "sketch.polyline",
            json!({"points": [[0, 0], [20, 0], [20, 10], [0, 10]], "closed": true}),
        );
        run(
            &mut s,
            "sketch.circle",
            json!({"center": [10, 5], "radius": 3}),
        );
        run(
            &mut s,
            "sketch.arc",
            json!({"start": [30, 0], "end": [30, 10], "mid": [35, 5]}),
        );
        run(
            &mut s,
            "sketch.line",
            json!({"start": [-5, -5], "end": [30, 15]}),
        );
        run(
            &mut s,
            "sketch.constrain",
            json!({"kind": "fix", "entities": [0]}),
        );
        let setup_depth = s.document.undo_depth();
        for _ in 0..50 {
            let name = names[rng.pick(names.len())];
            let id = |rng: &mut Rng| -> Value {
                match rng.pick(12) {
                    0 => json!(9999),
                    1 => json!(-3),
                    2 => json!("x"),
                    3 => Value::Null,
                    _ => json!(rng.pick(20)),
                }
            };
            let num = |rng: &mut Rng| -> Value {
                match rng.pick(10) {
                    0 => json!(0),
                    1 => json!(-1.5),
                    2 => json!("2*3"),
                    3 => json!("nonsense"),
                    4 => json!(1e12),
                    _ => json!(rng.unit() * 8.0),
                }
            };
            let pt = |rng: &mut Rng| json!([rng.unit() * 40.0 - 5.0, rng.unit() * 30.0 - 5.0]);
            let ty = ["equal_distance", "two_distances", "distance_angle", "x"][rng.pick(4)];
            let mode = ["translate", "rotate", "point_to_point"][rng.pick(3)];
            // Half of the chamfers get two neighbouring sides of the closed
            // polyline (entities 4 to 7).
            let corner = if rng.pick(2) == 0 {
                let k = rng.pick(4);
                json!([4 + k, 4 + (k + 1) % 4])
            } else {
                json!([id(&mut rng), id(&mut rng)])
            };
            let args = match name {
                "sketch.chamfer" => json!({
                    "entities": corner,
                    "type": ty,
                    "distance": num(&mut rng),
                    "distance2": num(&mut rng),
                    "angle": num(&mut rng),
                    "picks": [pt(&mut rng)],
                }),
                "sketch.scale" => json!({
                    "entities": [id(&mut rng), id(&mut rng)],
                    "point": pt(&mut rng),
                    "factor": num(&mut rng),
                }),
                _ => json!({
                    "entities": [id(&mut rng), id(&mut rng)],
                    "mode": mode,
                    "delta": pt(&mut rng),
                    "center": pt(&mut rng),
                    "angle": num(&mut rng),
                    "from": pt(&mut rng),
                    "to": pt(&mut rng),
                    "copy": rng.pick(2) == 0,
                }),
            };
            let depth = s.document.undo_depth();
            match execute(&mut s, name, &args) {
                Ok(v) => {
                    assert!(v["sketch"].is_number(), "{name} {args}: {v}");
                    if v["status"] == "blocked" {
                        assert_eq!(s.document.undo_depth(), depth, "{name} {args}");
                    }
                }
                Err(_) => assert_eq!(
                    s.document.undo_depth(),
                    depth,
                    "{name} {args}: a failed command must not change the document"
                ),
            }
            let info = run(&mut s, "sketch.info", json!({}));
            assert_eq!(info["solve"]["status"], "Ok", "{name} {args}");
            for e in info["entities"].as_array().unwrap() {
                for key in ["at", "from", "to"] {
                    if let Some(p) = e[key].as_array() {
                        assert!(p.iter().all(|x| x.as_f64().is_some_and(f64::is_finite)));
                    }
                }
            }
            if rng.pick(8) == 0 && s.document.undo_depth() > setup_depth {
                run(&mut s, "document.undo", json!({}));
            }
        }
    }
}

// ---------------------------------------------------------------------
// AutoConstrain and Fully Define Sketch
// ---------------------------------------------------------------------

/// Four separate lines that look like a 40 × 20 rectangle drawn by hand:
/// corners up to 0.005 mm apart, sides up to 0.3° off the axes.
fn auto_hand_drawn_rectangle(s: &mut Session) {
    for (a, b) in [
        ([10.0, 5.0], [50.0, 5.12]),
        ([50.003, 5.118], [50.1, 25.05]),
        ([50.096, 25.053], [9.92, 24.97]),
        ([9.922, 24.974], [9.997, 5.002]),
    ] {
        run(s, "sketch.line", json!({"start": a, "end": b}));
    }
}

#[test]
fn auto_constraint_registry_entries() {
    for name in ["sketch.auto_constrain", "sketch.auto_dimension"] {
        let spec = find_command(name).unwrap_or_else(|| panic!("{name} is not registered"));
        assert!(!spec.ui_only);
        assert!(spec.applies(&[crate::Context::Sketch]));
        assert!(!spec.applies(&[crate::Context::Model]));
        assert_eq!(spec.category, "Sketch");
        assert_eq!(spec.schema()["required"], json!([]));
    }
    assert_eq!(
        find_command("sketch_auto_constrain").unwrap().title,
        "AutoConstrain"
    );
    let first = |q: &str| matching_commands(q, &[crate::Context::Sketch])[0].spec.name;
    assert_eq!(first("autoconstrain"), "sketch.auto_constrain");
    assert_eq!(first("auto dimension"), "sketch.auto_dimension");
    for (q, name) in [
        ("fully define", "sketch.auto_dimension"),
        ("finish with autoconstrain", "sketch.auto_constrain"),
    ] {
        assert!(
            matching_commands(q, &[crate::Context::Sketch])
                .iter()
                .any(|m| m.spec.name == name),
            "{q}"
        );
    }
    let props = &find_command("sketch.auto_constrain").unwrap().schema()["properties"];
    assert_eq!(props["kinds"]["type"], "array");
    assert_eq!(props["tolerance"]["type"], json!(["number", "string"]));
    assert_eq!(props["angle"]["type"], json!(["number", "string"]));
    assert_eq!(props["finish"]["type"], "boolean");
    let props = &find_command("sketch.auto_dimension").unwrap().schema()["properties"];
    assert_eq!(props["entities"]["type"], "array");
    assert_eq!(props["datum"]["type"], "integer");
    assert_eq!(props["scheme"]["type"], "string");
}

#[test]
fn auto_constrain_ties_up_a_hand_drawn_rectangle_in_one_undo_step() {
    let mut s = Session::new();
    new_sketch(&mut s);
    auto_hand_drawn_rectangle(&mut s);
    assert!(info(&mut s)["profiles"].as_array().unwrap().is_empty());
    let depth = s.document.undo_depth();
    let r = run(&mut s, "sketch.auto_constrain", json!({}));
    assert_eq!(s.document.undo_depth(), depth + 1, "one undo step");
    assert_eq!(r["by_kind"]["coincident"], 4, "{r}");
    assert_eq!(r["by_kind"]["horizontal"], 2, "{r}");
    assert_eq!(r["by_kind"]["vertical"], 2, "{r}");
    assert_eq!(
        r["by_kind"]["parallel"], 0,
        "implied by the horizontals: {r}"
    );
    assert_eq!(r["added"], 8);
    assert_eq!(
        (r["dof_before"].as_u64(), r["dof"].as_u64()),
        (Some(16), Some(4))
    );
    assert_eq!(dof(&mut s), 4);
    let list = r["constraints"].as_array().unwrap();
    assert_eq!(list.len(), 8);
    assert!(
        list.iter()
            .all(|c| c["id"].is_number() && c["rule"].is_string())
    );
    assert!(r["max_move"].as_f64().unwrap() < 0.15, "{r}");
    // The corners closed: the rectangle is a profile now.
    let profiles = info(&mut s)["profiles"].clone();
    assert_eq!(profiles.as_array().unwrap().len(), 1, "{profiles}");
    assert_close(
        profiles[0]["area"].as_f64().unwrap(),
        800.0,
        8.0,
        "area of the profile",
    );
    // Nothing is left to add: no new undo step.
    let depth = s.document.undo_depth();
    let again = run(&mut s, "sketch.auto_constrain", json!({}));
    assert_eq!(again["added"], 0);
    assert!(again["note"].is_string());
    assert_eq!(s.document.undo_depth(), depth);
    // One undo takes all of it back.
    run(&mut s, "document.undo", json!({}));
    assert_eq!(dof(&mut s), 16);
    assert!(constraint_kinds(&mut s).is_empty());
    // AutoConstrain, then Auto Dimension: fully defined.
    run(&mut s, "sketch.auto_constrain", json!({}));
    let r = run(&mut s, "sketch.auto_dimension", json!({}));
    assert_eq!(r["dof"], 0, "{r}");
    assert_eq!(r["dimensions"].as_array().unwrap().len(), 4);
}

#[test]
fn auto_dimension_fully_defines_a_rectangle_with_a_hole() {
    let mut s = Session::new();
    new_sketch(&mut s);
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [10, 5], "corner2": [50, 25]}),
    );
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [30, 15], "radius": 4}),
    );
    assert_eq!(dof(&mut s), 7);
    let depth = s.document.undo_depth();
    let r = run(&mut s, "sketch.auto_dimension", json!({}));
    assert_eq!(s.document.undo_depth(), depth + 1, "one undo step");
    assert_eq!(
        (r["dof_before"].as_u64(), r["dof"].as_u64()),
        (Some(7), Some(0))
    );
    assert_eq!(r["fully_constrained"], true);
    assert_eq!(
        (r["scheme"].as_str(), r["datum"].as_u64()),
        (Some("baseline"), Some(u64::from(u32::MAX)))
    );
    let dims = r["dimensions"].as_array().unwrap().clone();
    // Sizes, then positions from the origin: named, driving, measured.
    let names: Vec<&str> = dims.iter().map(|d| d["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["d1", "d2", "d3", "d4", "d5", "d6", "d7"]);
    let values: Vec<f64> = dims.iter().map(|d| d["value"].as_f64().unwrap()).collect();
    assert_eq!(values, [40.0, 20.0, 8.0, 10.0, 30.0, 5.0, 15.0]);
    let kinds: Vec<&str> = dims.iter().map(|d| d["kind"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        [
            "Horizontal distance",
            "Vertical distance",
            "Diameter",
            "Horizontal distance",
            "Horizontal distance",
            "Vertical distance",
            "Vertical distance"
        ]
    );
    assert!(
        dims.iter()
            .all(|d| d["driven"] == false && d["unit"] == "mm")
    );
    let solve = info(&mut s)["solve"].clone();
    assert_eq!(solve["status"], "Ok");
    assert_eq!(solve["redundant"], 0, "never over-constrained");
    assert!(
        run(&mut s, "parameter.list", json!({}))["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "d7" && p["kind"] == "model")
    );
    // A second run has nothing to do.
    let again = run(&mut s, "sketch.auto_dimension", json!({}));
    assert_eq!(again["added"], 0);
    assert!(
        again["note"]
            .as_str()
            .unwrap()
            .contains("fully constrained")
    );
    assert_eq!(s.document.undo_depth(), depth + 1);
    // They are ordinary dimensions: one made driven frees its geometry, and
    // a new value moves it.
    run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": dims[0]["constraint"], "driven": true}),
    );
    assert_eq!(dof(&mut s), 1);
    run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": dims[2]["constraint"], "value": 5}),
    );
    let circle = modify_of_kind(&mut s, "circle").remove(0);
    assert_close(circle["radius"].as_f64().unwrap(), 2.5, 1e-9, "radius");
}

#[test]
fn auto_dimension_schemes_datum_and_entities() {
    let mut s = Session::new();
    new_sketch(&mut s);
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [10, 5], "corner2": [30, 15]}),
    );
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [55, 8], "corner2": [75, 18]}),
    );
    let hole = run(
        &mut s,
        "sketch.circle",
        json!({"center": [20, 10], "radius": 2}),
    )["entities"][0]
        .clone();
    // Only the hole.
    let r = run(&mut s, "sketch.auto_dimension", json!({"entities": [hole]}));
    assert_eq!(r["dimensions"].as_array().unwrap().len(), 3);
    assert_eq!(r["dof"], 8, "the rectangles are still free");
    run(&mut s, "document.undo", json!({}));
    // Chain: the second rectangle is placed 25 from the right edge of the
    // first (baseline: 55 from the origin).
    let placed = |r: &Value, value: f64, from_origin: bool| {
        let origin = json!(u32::MAX);
        r["dimensions"].as_array().unwrap().iter().any(|d| {
            d["kind"] == "Horizontal distance"
                && d["value"] == value
                && d["entities"].as_array().unwrap().contains(&origin) == from_origin
        })
    };
    let r = run(&mut s, "sketch.auto_dimension", json!({"scheme": "chain"}));
    assert_eq!(
        (r["scheme"].as_str(), r["dof"].as_u64()),
        (Some("chain"), Some(0))
    );
    assert!(placed(&r, 25.0, false) && !placed(&r, 55.0, true), "{r}");
    run(&mut s, "document.undo", json!({}));
    let r = run(&mut s, "sketch.auto_dimension", json!({}));
    assert!(placed(&r, 55.0, true) && !placed(&r, 25.0, false), "{r}");
    let origin = json!(u32::MAX);
    run(&mut s, "document.undo", json!({}));
    // From a datum point (located from the origin first), "origin" by name.
    let datum = run(&mut s, "sketch.point", json!({"at": [5, 5]}))["entities"][0].clone();
    let r = run(&mut s, "sketch.auto_dimension", json!({"datum": datum}));
    assert_eq!(
        (r["datum"].clone(), r["dof"].as_u64()),
        (datum.clone(), Some(0))
    );
    run(&mut s, "document.undo", json!({}));
    let r = run(&mut s, "sketch.auto_dimension", json!({"datum": "origin"}));
    assert_eq!((r["datum"].clone(), r["dof"].as_u64()), (origin, Some(0)));
    run(&mut s, "document.undo", json!({}));
    // Refusals change nothing.
    for args in [
        json!({"scheme": "ordinate"}),
        json!({"datum": hole}),
        json!({"datum": -4}),
        json!({"entities": [9999]}),
        json!({"tolerance": -1}),
    ] {
        let depth = s.document.undo_depth();
        assert!(
            execute(&mut s, "sketch.auto_dimension", &args).is_err(),
            "{args}"
        );
        assert_eq!(s.document.undo_depth(), depth, "{args}");
    }
}

#[test]
fn finish_with_auto_constrain_and_refusals() {
    let mut s = Session::new();
    let sk = new_sketch(&mut s);
    // Exactly horizontal (made so, it does not move), its start 0.005 from
    // the origin.
    run(
        &mut s,
        "sketch.line",
        json!({"start": [0.004, 0.003], "end": [30, 0.003]}),
    );
    for args in [
        json!({"kinds": ["fix"]}),
        json!({"kinds": []}),
        json!({"kinds": 3}),
        json!({"angle": 60}),
        json!({"angle": "x"}),
        json!({"tolerance": -1}),
        json!({"finish": true, "kinds": ["nonsense"]}),
    ] {
        let depth = s.document.undo_depth();
        assert!(
            execute(&mut s, "sketch.auto_constrain", &args).is_err(),
            "{args}"
        );
        assert_eq!(s.document.undo_depth(), depth, "{args}");
        assert_eq!(s.active_sketch.map(|f| u64::from(f.0)), Some(sk), "{args}");
    }
    // Some kinds only, as a list or as one string.
    let r = run(
        &mut s,
        "sketch.auto_constrain",
        json!({"kinds": "horizontal, vertical"}),
    );
    assert_eq!(r["by_kind"], json!({"horizontal": 1, "vertical": 0}));
    assert_eq!(r["kinds"], json!(["horizontal", "vertical"]));
    // Finish with AutoConstrain: the line end goes onto the origin, then the
    // sketch is finished.
    let r = run(&mut s, "sketch.auto_constrain", json!({"finish": true}));
    assert_eq!(r["finished"], true);
    assert_eq!(r["by_kind"]["coincident"], 1, "{r}");
    assert!(s.active_sketch.is_none());
    // A sketch that does not solve is left alone; Finish with AutoConstrain
    // still finishes it and says that nothing was applied.
    let mut s = Session::new();
    let sk = new_sketch(&mut s);
    let line = run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [10, 0.1]}),
    )["entities"][0]
        .as_u64()
        .unwrap() as u32;
    let length = |v: f64| cad_sketch::ConstraintKind::Length(cad_sketch::EntityId(line), v);
    s.document
        .edit_sketch(cad_doc::FeatureId(sk as u32), |k| {
            k.add_constraint(length(10.0));
            k.add_constraint(length(12.0));
        })
        .unwrap();
    s.regenerate();
    let err = execute(&mut s, "sketch.auto_constrain", &json!({})).unwrap_err();
    assert!(err.to_string().contains("does not solve"), "{err}");
    assert!(execute(&mut s, "sketch.auto_dimension", &json!({})).is_err());
    let depth = s.document.undo_depth();
    let r = run(&mut s, "sketch.auto_constrain", json!({"finish": true}));
    assert_eq!(
        (r["finished"].clone(), r["added"].clone()),
        (json!(true), json!(0))
    );
    assert!(
        r["note"].as_str().unwrap().contains("applied nothing"),
        "{r}"
    );
    assert_eq!(s.document.undo_depth(), depth);
    assert!(s.active_sketch.is_none());
}

/// The automatic commands never panic and never leave the sketch
/// unsolvable or over-constrained, whatever the arguments.
#[test]
fn auto_commands_survive_arbitrary_arguments() {
    let mut s = Session::new();
    new_sketch(&mut s);
    auto_hand_drawn_rectangle(&mut s);
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [30, 15], "radius": 3}),
    );
    run(
        &mut s,
        "sketch.arc",
        json!({"start": [60, 0], "end": [60, 10], "mid": [65, 5]}),
    );
    run(
        &mut s,
        "sketch.spline",
        json!({"points": [[0, -10], [10, -12], [20, -9]]}),
    );
    let values = [
        Value::Null,
        json!(-1),
        json!(0),
        json!(0.5),
        json!(3),
        json!(90),
        json!("x"),
        json!(1e9),
        json!([1, 2]),
    ];
    let mut state = 7u64;
    let mut pick = |n: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((state >> 33) as usize) % n
    };
    for _ in 0..30 {
        let (name, args) = if pick(2) == 0 {
            let kinds = [
                json!(["coincident", "equal"]),
                json!("all"),
                json!(["bogus"]),
                Value::Null,
            ];
            (
                "sketch.auto_constrain",
                json!({
                    "tolerance": values[pick(values.len())],
                    "angle": values[pick(values.len())],
                    "kinds": kinds[pick(kinds.len())],
                }),
            )
        } else {
            let schemes = [json!("baseline"), json!("chain"), json!("x"), Value::Null];
            (
                "sketch.auto_dimension",
                json!({
                    "scheme": schemes[pick(schemes.len())],
                    "datum": values[pick(values.len())],
                    "entities": [pick(30), pick(30)],
                    "tolerance": values[pick(values.len())],
                }),
            )
        };
        let depth = s.document.undo_depth();
        if execute(&mut s, name, &args).is_err() {
            assert_eq!(s.document.undo_depth(), depth, "{name} {args}");
        }
        let solve = info(&mut s)["solve"].clone();
        assert_eq!(solve["status"], "Ok", "{name} {args}");
        assert_eq!(solve["redundant"], 0, "{name} {args}");
        if pick(4) == 0 {
            let _ = execute(&mut s, "document.undo", &json!({}));
        }
    }
}

#[test]
fn coincident_sketch_curves_keep_the_profile() {
    // A curve drawn exactly over another leaves the region intact:
    // the profile count stays 1.
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [20, 10]}),
    );
    let r = run(
        &mut s,
        "sketch.line",
        json!({"start": [20, 0], "end": [20, 10]}),
    );
    assert_eq!(r["profiles"], 1);
    let r = run(
        &mut s,
        "sketch.line",
        json!({"start": [5, 0], "end": [30, 0]}),
    );
    assert_eq!(r["profiles"], 1);
    let area = info(&mut s)["profiles"][0]["area"].as_f64().unwrap();
    assert!((area - 200.0).abs() < 1e-6, "{area}");

    // A projected model edge lying on an existing sketch line.
    let mut s = Session::new();
    let b = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [20, 10, 5]}),
    );
    let body = b["feature"]["created"][0].as_str().unwrap().to_string();
    let faces = run(&mut s, "body.faces", json!({"body": body}));
    let top = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["normal"][2].as_f64().unwrap() > 0.9)
        .unwrap()["name"]
        .as_str()
        .unwrap()
        .to_string();
    run(
        &mut s,
        "sketch.create",
        json!({"plane": format!("{body}/{top}")}),
    );
    let edges = run(&mut s, "body.edges", json!({"body": body}));
    let top_edges: Vec<String> = edges["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["mid"][2].as_f64().unwrap() > 4.9)
        .map(|e| format!("{body}/{}", e["name"].as_str().unwrap()))
        .collect();
    let r = run(&mut s, "sketch.project", json!({"edges": top_edges}));
    assert_eq!(r["profiles"], 1);
    let line = info(&mut s)["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "line")
        .cloned()
        .unwrap();
    let r = run(
        &mut s,
        "sketch.line",
        json!({"start": line["from"], "end": line["to"]}),
    );
    assert_eq!(r["profiles"], 1, "{r}");
    let area = info(&mut s)["profiles"][0]["area"].as_f64().unwrap();
    assert!((area - 200.0).abs() < 1e-6, "{area}");
}

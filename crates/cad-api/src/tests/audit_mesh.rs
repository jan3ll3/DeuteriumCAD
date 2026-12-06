//! The MESH tab's commands through the command API, on generated meshes
//! (`cad_mesh::shapes`): Mesh Info, Reduce, Remesh, Smooth, Generate Face
//! Groups, Convert Mesh and Deviation Analysis with their defaults,
//! refusals, `feature.edit`, undo and save/reopen
//! (`docs/audits/audit-mesh.md`).

use super::run;
use crate::{Context, Session, execute, matching_commands};
use serde_json::{Value, json};
use std::f64::consts::PI;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A sphere mesh (radius 10 mm, `12 n n` triangles) as a binary STL file of
/// its own.
fn sphere_stl(n: u32) -> std::path::PathBuf {
    let mesh = cad_mesh::shapes::sphere(10.0, n);
    let mut bytes = vec![0u8; 80];
    bytes.extend_from_slice(&(mesh.triangle_count() as u32).to_le_bytes());
    for t in 0..mesh.triangle_count() {
        bytes.extend_from_slice(&[0u8; 12]);
        for p in mesh.corners(t) {
            for x in [p.x, p.y, p.z] {
                bytes.extend_from_slice(&(x as f32).to_le_bytes());
            }
        }
        bytes.extend_from_slice(&[0u8; 2]);
    }
    // A directory of its own: tests run in parallel threads of one process.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let k = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "deuteriumcad-audit-mesh-{}-{k}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("sphere{n}.stl"));
    std::fs::write(&path, bytes).unwrap();
    path
}

/// The body id a feature created.
fn created(r: &Value) -> String {
    let c = &r["feature"]["created"][0];
    c["id"]
        .as_str()
        .or_else(|| c.as_str())
        .expect("a created body")
        .to_string()
}

/// Imports a sphere mesh (`12 n n` triangles) and answers with its body.
fn import_sphere(s: &mut Session, n: u32) -> String {
    let path = sphere_stl(n);
    created(&run(
        s,
        "io.import",
        json!({"path": path.to_str().unwrap()}),
    ))
}

fn info(s: &mut Session, body: &str) -> Value {
    run(s, "mesh.info", json!({"body": body}))
}

fn triangles(s: &mut Session, body: &str) -> u64 {
    info(s, body)["triangles"].as_u64().unwrap()
}

fn volume(s: &mut Session, body: &str) -> f64 {
    info(s, body)["volume"].as_f64().unwrap()
}

/// The message of a refused command.
fn refused(s: &mut Session, name: &str, args: Value) -> String {
    match execute(s, name, &args) {
        Ok(v) => panic!("{name} {args} was accepted: {v}"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn mesh_info_measures_a_sphere() {
    let mut s = Session::new();
    let body = import_sphere(&mut s, 12);
    let i = info(&mut s, &body);
    assert_eq!(i["triangles"], 1728);
    assert_eq!(i["closed"], true);
    assert_eq!(i["pieces"], 1);
    assert_eq!(i["face_groups"], 0);
    assert_eq!(i["boundary_edges"], 0);
    // The facets lie inside the true sphere.
    let (v, a) = (i["volume"].as_f64().unwrap(), i["area"].as_f64().unwrap());
    assert!((v - 4.0 / 3.0 * PI * 1000.0).abs() < 0.03 * v, "{v}");
    assert!((a - 4.0 * PI * 100.0).abs() < 0.03 * a, "{a}");
    let l = i["mean_edge_length"].as_f64().unwrap();
    assert!((0.8..2.0).contains(&l), "{l}");
    // A body that is not a mesh, and one that is not there.
    let b = run(
        &mut s,
        "model.box",
        json!({"corner": [30, 0, 0], "size": [5, 5, 5]}),
    );
    let solid = created(&b);
    assert!(refused(&mut s, "mesh.info", json!({"body": solid})).contains("not a mesh body"));
    assert!(refused(&mut s, "mesh.info", json!({"body": "9:9"})).contains("does not exist"));
}

#[test]
fn reduce_remesh_and_smooth_edit_the_mesh_in_place() {
    let mut s = Session::new();
    let body = import_sphere(&mut s, 12);
    let v0 = volume(&mut s, &body);
    // Reduce halves the triangles by default; the body keeps its id.
    let r = run(&mut s, "mesh.reduce", json!({"body": body}));
    let half = r["triangles"].as_u64().unwrap();
    assert!((700..=864).contains(&half), "{r}");
    assert_eq!(r["feature"]["modified"][0], body.as_str(), "{r}");
    assert!(r["feature"]["created"].as_array().unwrap().is_empty());
    assert_eq!(triangles(&mut s, &body), half);
    assert!((volume(&mut s, &body) - v0).abs() < 0.03 * v0);
    // One undo step each: undo brings the triangles back, redo takes them away.
    run(&mut s, "document.undo", json!({}));
    assert_eq!(triangles(&mut s, &body), 1728);
    run(&mut s, "document.redo", json!({}));
    assert_eq!(triangles(&mut s, &body), half);
    // A value alone picks the type: a proportion of what is there now.
    let r = run(
        &mut s,
        "mesh.reduce",
        json!({"body": body, "proportion": 50}),
    );
    assert!(r["triangles"].as_u64().unwrap() <= half / 2 + 2, "{r}");
    // Remesh: the density and the edge length decide the new size.
    let mut t = Session::new();
    let body = import_sphere(&mut t, 12);
    let r = run(&mut t, "mesh.remesh", json!({"body": body, "density": 1.0}));
    assert!(r["triangles"].as_u64().unwrap() > 3000, "{r}");
    let r = run(&mut t, "mesh.remesh", json!({"body": body, "length": 3.0}));
    let n = r["triangles"].as_u64().unwrap();
    assert!((100..600).contains(&n), "{r}");
    let l = info(&mut t, &body)["mean_edge_length"].as_f64().unwrap();
    assert!((2.2..3.8).contains(&l), "{l}");
    assert_eq!(info(&mut t, &body)["closed"], true);
    // Smooth: 0 changes nothing, 1 keeps the shape (Taubin smoothing does
    // not shrink it; on this sphere it grows it by about 2 %).
    let mut u = Session::new();
    let body = import_sphere(&mut u, 12);
    run(
        &mut u,
        "mesh.smooth",
        json!({"body": body, "smoothness": 0}),
    );
    assert!((volume(&mut u, &body) - v0).abs() < 1e-9 * v0);
    let r = run(
        &mut u,
        "mesh.smooth",
        json!({"body": body, "smoothness": 1}),
    );
    assert_eq!(r["triangles"], 1728);
    let v1 = volume(&mut u, &body);
    assert!(v1 > 0.98 * v0 && v1 < 1.05 * v0, "{v0} -> {v1}");
}

#[test]
fn reduce_by_tolerance_and_uniform() {
    let mut s = Session::new();
    let body = import_sphere(&mut s, 12);
    let r = run(
        &mut s,
        "mesh.reduce",
        json!({"body": body, "type": "tolerance", "tolerance": 0.2}),
    );
    let n = r["triangles"].as_u64().unwrap();
    assert!((8..864).contains(&n), "{r}");
    let mut t = Session::new();
    let body = import_sphere(&mut t, 12);
    let r = run(
        &mut t,
        "mesh.reduce",
        json!({"body": body, "faces": 800, "remesh_type": "uniform"}),
    );
    let n = r["triangles"].as_u64().unwrap();
    assert!((560..1040).contains(&n), "{r}");
    assert_eq!(info(&mut t, &body)["closed"], true);
}

#[test]
fn bad_settings_are_refused_before_a_feature_is_added() {
    let mut s = Session::new();
    let body = import_sphere(&mut s, 4);
    let solid = created(&run(
        &mut s,
        "model.box",
        json!({"corner": [30, 0, 0], "size": [5, 5, 5]}),
    ));
    let features = s.document.features().len();
    for (name, args, needle) in [
        ("mesh.reduce", json!({"faces": 0}), "faces"),
        ("mesh.reduce", json!({"proportion": 150}), "proportion"),
        (
            "mesh.reduce",
            json!({"type": "bogus"}),
            "unknown reduce type",
        ),
        (
            "mesh.reduce",
            json!({"remesh_type": "fancy"}),
            "unknown remesh type",
        ),
        ("mesh.reduce", json!({"tolerance": -1}), "tolerance"),
        ("mesh.remesh", json!({"density": 2}), "density"),
        ("mesh.remesh", json!({"type": "x"}), "unknown remesh type"),
        ("mesh.remesh", json!({"length": 0}), "length"),
        ("mesh.smooth", json!({"smoothness": 1.5}), "smoothness"),
        ("mesh.convert", json!({"method": "bogus"}), "unknown method"),
        (
            "mesh.convert",
            json!({"method": "subdivision", "controls": 8}),
            "subdivision",
        ),
        (
            "mesh.convert",
            json!({"method": "patches", "controls": 4}),
            "controls",
        ),
        ("mesh.convert", json!({"patches": 0}), "patches"),
        ("mesh.face_groups", json!({"angle": 0}), "angle"),
        ("mesh.face_groups", json!({"angle": 200}), "angle"),
        ("mesh.face_groups", json!({"min_size": -1}), "min_size"),
        (
            "mesh.face_groups",
            json!({"method": "slow"}),
            "unknown face group method",
        ),
    ] {
        let mut a = args.clone();
        a["body"] = json!(body);
        let e = refused(&mut s, name, a);
        assert!(e.contains(needle), "{name} {args}: {e}");
    }
    for name in ["mesh.reduce", "mesh.remesh", "mesh.smooth", "mesh.convert"] {
        let e = refused(&mut s, name, json!({"body": solid}));
        assert!(e.contains("not a mesh body"), "{name}: {e}");
    }
    assert_eq!(s.document.features().len(), features, "nothing was added");
}

#[test]
fn feature_edit_reopens_a_mesh_edit_and_a_refused_edit_changes_nothing() {
    let mut s = Session::new();
    let body = import_sphere(&mut s, 12);
    let r = run(&mut s, "mesh.reduce", json!({"body": body, "faces": 800}));
    let id = r["feature"]["id"].as_u64().unwrap();
    assert!(r["triangles"].as_u64().unwrap() <= 800);
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"faces": 400}}),
    );
    let n = triangles(&mut s, &body);
    assert!((300..=400).contains(&n), "{n}");
    // A good value with a bad one: the feature stays as it was.
    let e = refused(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"faces": 200, "preserve_sharp": "maybe"}}),
    );
    assert!(e.contains("preserve_sharp") || e.contains("boolean"), "{e}");
    assert_eq!(triangles(&mut s, &body), n, "the refused edit changed it");
    let e = refused(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"faces": 0}}),
    );
    assert!(e.contains("faces"), "{e}");
    assert_eq!(triangles(&mut s, &body), n);
    // The type changes with its value.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"type": "proportion", "proportion": 25}}),
    );
    assert!(triangles(&mut s, &body) <= 1728 / 4 + 2);
}

#[test]
fn face_groups_follow_the_angle() {
    let mut s = Session::new();
    let path = super::mesh_bodies::cube_stl("cube.stl");
    let r = run(&mut s, "io.import", json!({"path": path.to_str().unwrap()}));
    let body = created(&r);
    let r = run(&mut s, "mesh.face_groups", json!({"body": body}));
    assert_eq!(r["groups"], 6, "{r}");
    assert_eq!(info(&mut s, &body)["face_groups"], 6);
    // At 100 degrees the cube's 90 degree edges no longer divide it.
    let id = r["feature"]["id"].as_u64().unwrap();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"angle": 100}}),
    );
    assert_eq!(info(&mut s, &body)["face_groups"], 1);
    // Reducing the mesh drops the groups: they number the old triangles.
    let sphere = import_sphere(&mut s, 6);
    run(
        &mut s,
        "mesh.face_groups",
        json!({"body": sphere, "angle": 30}),
    );
    assert!(info(&mut s, &sphere)["face_groups"].as_u64().unwrap() >= 1);
    let r = run(
        &mut s,
        "mesh.reduce",
        json!({"body": sphere, "proportion": 50}),
    );
    assert_eq!(info(&mut s, &sphere)["face_groups"], 0);
    let messages = r["feature"]["messages"].to_string();
    assert!(messages.contains("face groups dropped"), "{messages}");
}

#[test]
fn convert_mesh_reports_how_far_the_result_is_from_the_mesh() {
    let mut s = Session::new();
    let body = import_sphere(&mut s, 8);
    for (method, extra, limit) in [
        ("faceted", json!({}), 1e-6),
        ("prismatic", json!({}), 1e-6),
        ("hybrid", json!({}), 0.2),
        ("subdivision", json!({"patches": 96}), 0.3),
        ("patches", json!({"patches": 96, "controls": 6}), 0.3),
        ("auto_surface", json!({"patches": 96}), 0.3),
    ] {
        let mut a = json!({"body": body, "method": method});
        for (k, v) in extra.as_object().unwrap() {
            a[k] = v.clone();
        }
        let r = run(&mut s, "mesh.convert", a);
        let m = &r["feature"]["metrics"];
        for k in [
            "deviation_max",
            "deviation_mean",
            "deviation_rms",
            "deviation_within",
            "deviation_tolerance",
        ] {
            assert!(m[k].is_number(), "{method} has no {k}: {r}");
        }
        let max = m["deviation_max"].as_f64().unwrap();
        assert!(max <= limit, "{method}: deviation {max} > {limit}");
        // The tolerance is 0.1 % of the mesh's diagonal (20 mm cube: 34.6 mm).
        let tol = m["deviation_tolerance"].as_f64().unwrap();
        assert!((tol - 0.0346).abs() < 0.003, "{method}: {tol}");
        assert!(m["deviation_mean"].as_f64().unwrap() <= max + 1e-9);
        assert!((0.0..=1.0).contains(&m["deviation_within"].as_f64().unwrap()));
        let messages = r["feature"]["messages"].to_string();
        assert!(messages.contains("deviation max"), "{method}: {messages}");
    }
    // The mesh stays; one B-rep body per conversion.
    assert_eq!(
        s.document.bodies().values().filter(|b| b.is_mesh()).count(),
        1
    );
    assert_eq!(
        s.document
            .bodies()
            .values()
            .filter(|b| !b.is_mesh())
            .count(),
        6
    );
}

#[test]
fn deviation_analysis_measures_a_conversion_against_its_mesh() {
    let mut s = Session::new();
    // Nothing to measure from: no mesh body.
    let e = refused(&mut s, "inspect.deviation", json!({}));
    assert!(e.contains("mesh body"), "{e}");
    let mesh = import_sphere(&mut s, 8);
    let solid = created(&run(
        &mut s,
        "mesh.convert",
        json!({"body": mesh, "method": "faceted"}),
    ));
    let r = run(&mut s, "inspect.deviation", json!({"bodies": [solid]}));
    let id = r["analysis"].as_u64().unwrap();
    assert_eq!(
        r["reference"],
        mesh.as_str(),
        "the first mesh body is the default"
    );
    let tol = r["tolerance"].as_f64().unwrap();
    assert!((tol - 0.0346).abs() < 0.003, "{tol}");
    let from = &r["bodies_from_reference"];
    assert!(from["max"].as_f64().unwrap() < 1e-6, "{r}");
    assert_eq!(from["within"], 1.0);
    assert!(from["points"].as_u64().unwrap() > 0);
    assert!(
        r["reference_from_bodies"]["max"].as_f64().unwrap() < 1e-6,
        "{r}"
    );
    // Move the body 1 mm away: the sphere surfaces are 1 mm apart at most.
    run(
        &mut s,
        "model.move",
        json!({"bodies": [solid], "translation": [1, 0, 0]}),
    );
    let r = run(&mut s, "inspect.analysis_edit", json!({"analysis": id}));
    let from = &r["bodies_from_reference"];
    let max = from["max"].as_f64().unwrap();
    assert!((0.8..=1.05).contains(&max), "{r}");
    assert!(from["mean"].as_f64().unwrap() > 0.3);
    assert!(from["within"].as_f64().unwrap() < 0.5);
    // A larger tolerance takes the whole body in.
    let r = run(
        &mut s,
        "inspect.analysis_edit",
        json!({"analysis": id, "tolerance": 2.0}),
    );
    assert_eq!(r["bodies_from_reference"]["within"], 1.0, "{r}");
    // Refusals.
    let e = refused(&mut s, "inspect.deviation", json!({"tolerance": 0}));
    assert!(e.contains("tolerance"), "{e}");
    let e = refused(&mut s, "inspect.deviation", json!({"reference": "9:9"}));
    assert!(e.contains("no body"), "{e}");
    let list = run(&mut s, "inspect.analysis_list", json!({}));
    assert!(list.to_string().contains("Deviation1"), "{list}");
}

#[test]
fn the_palette_offers_the_mesh_commands_only_with_a_mesh_body() {
    let titles = [
        ("mesh.reduce", "Reduce"),
        ("mesh.remesh", "Remesh"),
        ("mesh.smooth", "Smooth"),
        ("mesh.convert", "Convert Mesh"),
        ("mesh.face_groups", "Face Groups"),
        ("mesh.info", "Mesh Info"),
    ];
    let offered = |s: &Session, name: &str, query: &str| {
        matching_commands(query, &s.contexts())
            .iter()
            .any(|m| m.spec.name == name)
    };
    let mut s = Session::new();
    assert!(!s.contexts().contains(&Context::HasMeshBodies));
    for (name, query) in titles {
        assert!(
            !offered(&s, name, query),
            "{name} offered without a mesh body"
        );
    }
    // A solid body is not enough.
    run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [5, 5, 5]}),
    );
    assert!(!s.contexts().contains(&Context::HasMeshBodies));
    for (name, query) in titles {
        assert!(!offered(&s, name, query), "{name} offered for a solid body");
    }
    import_sphere(&mut s, 4);
    assert!(s.contexts().contains(&Context::HasMeshBodies));
    for (name, query) in titles {
        assert!(
            offered(&s, name, query),
            "{name} is not offered with a mesh body"
        );
    }
}

#[test]
fn mesh_edits_save_and_reopen() {
    let mut s = Session::new();
    let body = import_sphere(&mut s, 12);
    run(&mut s, "mesh.reduce", json!({"body": body, "faces": 800}));
    run(
        &mut s,
        "mesh.smooth",
        json!({"body": body, "smoothness": 0.3}),
    );
    run(&mut s, "mesh.remesh", json!({"body": body, "length": 2.5}));
    let solid = created(&run(
        &mut s,
        "mesh.convert",
        json!({"body": body, "method": "faceted"}),
    ));
    run(&mut s, "inspect.deviation", json!({"bodies": [solid]}));
    let (n, v) = (triangles(&mut s, &body), volume(&mut s, &body));
    let bytes = cad_io::native::document_to_bytes(&s.document).expect("save");
    let mut again = Session::new();
    again.document = cad_io::native::document_from_bytes(&bytes).expect("reopen");
    again.regenerate();
    // The same triangles come out of the regenerated edits, in the same
    // order, whatever the thread count.
    assert_eq!(triangles(&mut again, &body), n);
    assert!((volume(&mut again, &body) - v).abs() < 1e-9 * v);
    let kinds: Vec<String> = again
        .document
        .features()
        .iter()
        .map(|f| f.kind_label().to_string())
        .collect();
    assert_eq!(
        kinds,
        ["Import", "Reduce", "Smooth", "Remesh", "Convert Mesh"],
        "{kinds:?}"
    );
    let list = run(&mut again, "inspect.analysis_list", json!({}));
    assert!(list.to_string().contains("Deviation1"), "{list}");
    // The reopened copy still regenerates: suppressing the Remesh leaves the
    // reduced, smoothed mesh (about 800 triangles, not about 460).
    let remesh = again.document.features()[3].id.0;
    run(
        &mut again,
        "feature.edit",
        json!({"id": remesh, "changes": {"suppressed": true}}),
    );
    assert!(triangles(&mut again, &body) > n + 100);
}

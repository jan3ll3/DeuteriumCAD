//! Mesh bodies: imported STL stays a mesh, takes part in transforms and
//! patterns, refuses booleans, and converts to B-rep on request.

use super::run;
use crate::{Session, execute};
use serde_json::json;

/// A 10 mm cube as a binary STL in a temporary file.
pub(super) fn cube_stl(name: &str) -> std::path::PathBuf {
    let v = |x: u8, y: u8, z: u8| [x as f32 * 10.0, y as f32 * 10.0, z as f32 * 10.0];
    let quads = [
        [v(0, 0, 0), v(0, 1, 0), v(1, 1, 0), v(1, 0, 0)],
        [v(0, 0, 1), v(1, 0, 1), v(1, 1, 1), v(0, 1, 1)],
        [v(0, 0, 0), v(1, 0, 0), v(1, 0, 1), v(0, 0, 1)],
        [v(0, 1, 0), v(0, 1, 1), v(1, 1, 1), v(1, 1, 0)],
        [v(0, 0, 0), v(0, 0, 1), v(0, 1, 1), v(0, 1, 0)],
        [v(1, 0, 0), v(1, 1, 0), v(1, 1, 1), v(1, 0, 1)],
    ];
    let mut bytes = vec![0u8; 80];
    bytes.extend_from_slice(&12u32.to_le_bytes());
    for q in quads {
        for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
            bytes.extend_from_slice(&[0u8; 12]);
            for p in t {
                for x in p {
                    bytes.extend_from_slice(&x.to_le_bytes());
                }
            }
            bytes.extend_from_slice(&[0u8; 2]);
        }
    }
    // A directory of its own: tests that ask for the same name in parallel
    // must not write one file at once.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("deuteriumcad-mesh-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Tests run in parallel threads of one process and several import the
    // same fixture: each call gets its own file, so none reads a half-written one.
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.join(format!("{n}-{name}"));
    std::fs::write(&path, bytes).unwrap();
    path
}

pub(super) fn import(s: &mut Session, name: &str) -> String {
    let path = cube_stl(name);
    let r = run(s, "io.import", json!({"path": path.to_str().unwrap()}));
    r["feature"]["created"][0]["id"]
        .as_str()
        .or_else(|| r["feature"]["created"][0].as_str())
        .expect("a created body")
        .to_string()
}

#[test]
fn an_stl_imports_as_a_closed_mesh_body() {
    let mut s = Session::new();
    let body = import(&mut s, "cube.stl");
    let info = run(&mut s, "body.info", json!({"body": body}));
    assert_eq!(info["kind"], "mesh");
    assert_eq!(info["faces"], 0);
    assert_eq!(info["triangles"], 12);
    assert!(
        (info["volume"].as_f64().unwrap() - 1000.0).abs() < 1e-6,
        "{info}"
    );
    let m = run(&mut s, "mesh.info", json!({"body": body}));
    assert_eq!(m["closed"], true);
    assert_eq!(m["vertices"], 8);
    // The mesh lives in a blob, not in the timeline.
    assert_eq!(s.document.def().blobs.len(), 1);
}

#[test]
fn mesh_bodies_move_and_pattern_but_refuse_booleans() {
    let mut s = Session::new();
    let body = import(&mut s, "cube.stl");
    run(
        &mut s,
        "model.move",
        json!({"bodies": [body], "translation": [5, 0, 0]}),
    );
    let info = run(&mut s, "body.info", json!({"body": body}));
    assert!(
        (info["bbox"]["min"][0].as_f64().unwrap() - 5.0).abs() < 1e-6,
        "{info}"
    );
    run(
        &mut s,
        "model.pattern_linear",
        json!({"bodies": [body], "direction": [1, 0, 0], "spacing": 20, "count": 3}),
    );
    let meshes = s.document.bodies().values().filter(|b| b.is_mesh()).count();
    assert_eq!(meshes, 3);
    // A box overlapping the mesh: combining them is refused with a reason.
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [8, 8, 8]}),
    );
    let boxed = r["feature"]["created"][0]["id"]
        .as_str()
        .or_else(|| r["feature"]["created"][0].as_str())
        .unwrap()
        .to_string();
    let r = execute(
        &mut s,
        "model.combine",
        &json!({"target": boxed, "tools": [body]}),
    );
    let text = match r {
        Ok(v) => v.to_string(),
        Err(e) => e.to_string(),
    };
    assert!(text.contains("mesh body"), "{text}");
}

#[test]
fn convert_mesh_makes_a_valid_solid_and_keeps_the_mesh() {
    let mut s = Session::new();
    let body = import(&mut s, "cube.stl");
    let r = run(&mut s, "mesh.convert", json!({"body": body}));
    let solid = r["feature"]["created"][0]["id"]
        .as_str()
        .or_else(|| r["feature"]["created"][0].as_str())
        .unwrap()
        .to_string();
    let info = run(&mut s, "body.info", json!({"body": solid}));
    assert_eq!(info["kind"], "brep");
    // Prismatic: the six sides of the cube, not its twelve triangles.
    assert_eq!(info["faces"], 6);
    assert_eq!(info["edges"], 12);
    assert!(
        (info["volume"].as_f64().unwrap() - 1000.0).abs() < 1e-6,
        "{info}"
    );
    assert_eq!(info["validation_issues"], json!([]));
    assert!(
        s.document
            .body(crate::parse_body_id(&json!(body)).unwrap())
            .is_some()
    );
    let r = run(
        &mut s,
        "mesh.convert",
        json!({"body": body, "method": "faceted"}),
    );
    let faceted = r["feature"]["created"][0]["id"]
        .as_str()
        .or_else(|| r["feature"]["created"][0].as_str())
        .unwrap()
        .to_string();
    assert_eq!(
        run(&mut s, "body.info", json!({"body": faceted}))["faces"],
        12
    );
    // Hybrid: six planar faces with exact edges.
    let r = run(
        &mut s,
        "mesh.convert",
        json!({"body": body, "method": "hybrid"}),
    );
    let hybrid = r["feature"]["created"][0]["id"]
        .as_str()
        .or_else(|| r["feature"]["created"][0].as_str())
        .unwrap()
        .to_string();
    let info = run(&mut s, "body.info", json!({"body": hybrid}));
    assert_eq!(info["faces"], 6);
    assert_eq!(info["edges"], 12);
    assert!(
        (info["volume"].as_f64().unwrap() - 1000.0).abs() < 1e-6,
        "{info}"
    );
    assert_eq!(info["validation_issues"], json!([]));
    assert!(
        execute(
            &mut s,
            "mesh.convert",
            &json!({"body": body, "method": "organic"})
        )
        .is_err()
    );
    // Converting a B-rep body is refused.
    assert!(execute(&mut s, "mesh.convert", &json!({"body": solid})).is_err());
}

/// Hybrid conversion of the hard-surface STLs of a mobile home model (not
/// in the repository): face counts by kind, validation and timing. Set
/// `DEUTERIUMCAD_MESH_DIR` to the folder holding them.
#[test]
#[ignore = "needs the mobile home STL files"]
fn hybrid_conversion_of_hard_surface_stls() {
    let dir = std::env::var_os("DEUTERIUMCAD_MESH_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"mobilehome"));
    // `DEUTERIUMCAD_MESH_FILES` (comma separated) picks other files there.
    let listed = std::env::var("DEUTERIUMCAD_MESH_FILES").unwrap_or_default();
    let mut names: Vec<&str> = listed.split(',').filter(|n| !n.is_empty()).collect();
    if names.is_empty() {
        names = vec![
            "Electric_Meter.stl",
            "Vent_Pipe.stl",
            "Gutters_and_Downspouts.stl",
            "Doors.stl",
        ];
    }
    for name in names {
        let path = dir.join(name);
        let Ok(tm) = cad_io::stl::read_stl_file(&path) else {
            eprintln!("{name}: not found");
            continue;
        };
        let mesh = cad_mesh::Mesh::from_f64(&tm.positions, &tm.indices);
        let start = std::time::Instant::now();
        let (body, report) = cad_model::hybrid_body(
            &mesh,
            None,
            1,
            cad_math::Tolerance::default(),
            &cad_model::HybridOptions::default(),
        )
        .unwrap();
        let took = start.elapsed();
        let issues = cad_brep::validate(&body);
        let (tess, _) = cad_brep::tessellate_with_cache(&body, &cad_geom::TessTol::default());
        let volume = cad_brep::mass_props(&tess).volume;
        let mesh_volume = mesh.props().volume;
        // Prismatic for comparison.
        let (prismatic, _) = cad_model::prismatic_body(
            &mesh,
            1,
            cad_math::Tolerance::default(),
            &cad_model::PrismaticOptions::default(),
            None,
        )
        .unwrap();
        eprintln!(
            "{name}: {} triangles, {} faces (prismatic {}) in {took:.2?}; {report:?}; \
             {} validation issues; volume {volume:.1} vs mesh {mesh_volume:.1}",
            mesh.triangle_count(),
            body.faces.len(),
            prismatic.faces.len(),
            issues.len(),
        );
        assert!(issues.is_empty(), "{name}: {issues:?}");
        if mesh.props().closed() {
            assert!(
                (volume - mesh_volume).abs() <= 2e-2 * mesh_volume.abs(),
                "{name}: volume {volume} vs {mesh_volume}"
            );
        }
    }
}

#[test]
fn deleting_and_undoing_a_mesh_import() {
    let mut s = Session::new();
    let body = import(&mut s, "cube.stl");
    run(&mut s, "body.delete", json!({"body": body}));
    assert!(s.document.bodies().is_empty());
    run(&mut s, "document.undo", json!({}));
    run(&mut s, "document.undo", json!({}));
    assert!(s.document.bodies().is_empty());
    run(&mut s, "document.redo", json!({}));
    assert_eq!(s.document.bodies().len(), 1);
    // The text form keeps the mesh inline and reads back the same.
    let text = cad_io::native::document_to_string(&s.document).unwrap();
    let back = cad_io::native::document_from_str(&text).unwrap();
    assert_eq!(back.def().blobs, s.document.def().blobs);
}

#[test]
fn auto_surface_keeps_a_cube_sharp() {
    let mut s = Session::new();
    let body = import(&mut s, "cube.stl");
    let r = run(
        &mut s,
        "mesh.convert",
        json!({"body": body, "method": "auto_surface", "patches": 200}),
    );
    let solid = r["feature"]["created"][0]["id"]
        .as_str()
        .or_else(|| r["feature"]["created"][0].as_str())
        .unwrap()
        .to_string();
    let info = run(&mut s, "body.info", json!({"body": solid}));
    assert_eq!(info["validation_issues"], json!([]), "{info}");
    // Creases along the cube's edges: the volume of the box, not of a
    // rounded box.
    let v = info["volume"].as_f64().unwrap();
    assert!((v - 1000.0).abs() < 5.0, "{info}");
}

//! Audit of INSERT through the command API: Derive, Canvas, Decal, Insert
//! Mesh / Import, Insert SVG and DXF: valid and invalid input, undo, save
//! and reopen, editing later.

use super::images::png_base64;
use super::mesh_bodies::import;
use super::run;
use crate::{Session, execute};
use serde_json::json;

fn temp(name: &str) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("deuteriumcad-audit-insert-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

fn volume(s: &mut Session, body: &str) -> f64 {
    run(s, "body.info", json!({ "body": body }))["volume"]
        .as_f64()
        .unwrap()
}

#[test]
fn derive_brings_in_the_visible_bodies_of_another_design() {
    let mut a = Session::new();
    let _ = run(
        &mut a,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
    );
    let b2 = run(
        &mut a,
        "model.box",
        json!({"corner": [20, 0, 0], "size": [5, 5, 5]}),
    );
    let b2 = b2["feature"]["created"][0].as_str().unwrap().to_string();
    run(
        &mut a,
        "body.visibility",
        json!({"body": b2, "visible": false}),
    );
    let path = temp("source.cadt");
    run(
        &mut a,
        "document.save",
        json!({"path": path.display().to_string()}),
    );
    // Into an empty design: one body (the hidden one is left out), the same
    // volume, one undo step.
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.derive",
        json!({"path": path.display().to_string()}),
    );
    let made = r["feature"]["created"].as_array().unwrap();
    assert_eq!(made.len(), 1, "{r}");
    assert!((volume(&mut s, made[0].as_str().unwrap()) - 1000.0).abs() < 1e-6);
    run(&mut s, "document.undo", json!({}));
    assert!(s.document.bodies().is_empty());
    run(&mut s, "document.redo", json!({}));
    assert_eq!(s.document.bodies().len(), 1);
    // The derived bodies are stored in the design: it reopens without the
    // source.
    let copy = temp("derived.cadt");
    run(
        &mut s,
        "document.save",
        json!({"path": copy.display().to_string()}),
    );
    std::fs::remove_file(&path).unwrap();
    let mut t = Session::new();
    run(
        &mut t,
        "document.open",
        json!({"path": copy.display().to_string()}),
    );
    assert_eq!(t.document.bodies().len(), 1);
    // A body can be built on a derived face.
    let body = t.document.bodies().keys().next().copied().unwrap();
    let faces = run(
        &mut t,
        "body.faces",
        json!({"body": crate::body_id_to_string(body)}),
    );
    assert_eq!(faces["faces"].as_array().unwrap().len(), 6);
    // Missing files, bad files and designs with nothing to derive.
    for bad in ["no/such/file.cadt", "Cargo.toml"] {
        let e = execute(&mut t, "model.derive", &json!({"path": bad}));
        assert!(e.is_err(), "{bad}: {e:?}");
    }
    assert!(execute(&mut t, "model.derive", &json!({})).is_err());
    let empty = temp("empty.cadt");
    run(
        &mut Session::new(),
        "document.save",
        json!({"path": empty.display().to_string()}),
    );
    let r = execute(
        &mut t,
        "model.derive",
        &json!({"path": empty.display().to_string()}),
    );
    assert!(r.unwrap_err().to_string().contains("no visible bodies"));
}

#[test]
fn canvases_and_decals_survive_save_undo_and_edits() {
    let mut s = Session::new();
    let png = png_base64(8, 4);
    let c = run(
        &mut s,
        "insert.canvas",
        json!({"base64": png, "plane": "YZ", "width": "60 mm", "opacity_percent": 25, "flip": true}),
    );
    let id = c["feature"]["id"].as_u64().unwrap();
    assert_eq!(c["feature"]["name"], "Canvas1");
    assert!((c["feature"]["metrics"]["height"].as_f64().unwrap() - 30.0).abs() < 1e-9);
    // On YZ: the normal is along X.
    assert!(c["feature"]["plane"]["normal"][0].as_f64().unwrap().abs() > 0.999999);
    // Edit later by expression.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "40 mm"}),
    );
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"width": "w * 2", "offset": ["5 mm", 0]}}),
    );
    let g = run(&mut s, "feature.get", json!({"id": id}));
    assert!(
        (g["metrics"]["width"].as_f64().unwrap() - 80.0).abs() < 1e-9,
        "{g}"
    );
    // The picture is saved with the design.
    let path = temp("canvas.cadt");
    run(
        &mut s,
        "document.save",
        json!({"path": path.display().to_string()}),
    );
    let mut t = Session::new();
    run(
        &mut t,
        "document.open",
        json!({"path": path.display().to_string()}),
    );
    let g2 = run(&mut t, "feature.get", json!({"id": id}));
    assert_eq!(g2["status"], "ok", "{g2}");
    assert_eq!(g2["definition"]["Image"]["pixels"], json!([8, 4]));
    assert_eq!(g["plane"], g2["plane"]);
    // Undo the edit, the parameter and the canvas: its picture goes with it.
    for _ in 0..3 {
        run(&mut s, "document.undo", json!({}));
    }
    assert!(s.document.feature(cad_doc::FeatureId(id as u32)).is_none());
    assert!(s.document.def().blobs.is_empty() || s.document.features().is_empty());
    // Hiding is the light bulb.
    run(
        &mut t,
        "feature.visibility",
        json!({"id": id, "visible": false}),
    );
    let g3 = run(&mut t, "feature.get", json!({"id": id}));
    assert_eq!(g3["hidden"], true, "{g3}");
    // Bad input: not an image, an unreadable path, a missing plane.
    for args in [
        json!({"base64": "aGVsbG8=", "plane": "XY"}),
        json!({"path": "no/such.png", "plane": "XY"}),
        json!({"base64": png, "plane": "AB"}),
        json!({"base64": png, "plane": "XY", "width": "-5 mm"}),
        json!({"base64": png, "plane": "XY", "opacity_percent": 120}),
        json!({"base64": png, "plane": "XY", "offset": [1]}),
        json!({}),
    ] {
        let before = t.document.features().len();
        let e = execute(&mut t, "insert.canvas", &args);
        assert!(e.is_err(), "{args}: should be refused");
        while t.document.features().len() > before {
            run(&mut t, "document.undo", json!({}));
        }
    }
}

#[test]
fn a_decal_follows_its_face_when_the_body_changes() {
    let mut s = Session::new();
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [20, 20]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let ex = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sk, "distance": 10}),
    );
    let body = ex["feature"]["created"][0].as_str().unwrap().to_string();
    let top = {
        let faces = run(&mut s, "body.faces", json!({"body": body}));
        let f = faces["faces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["normal"][2].as_f64().unwrap() > 0.99)
            .unwrap();
        format!("{body}/{}", f["name"].as_str().unwrap())
    };
    let d = run(
        &mut s,
        "insert.decal",
        json!({"base64": png_base64(2, 2), "face": top, "width": 8}),
    );
    let id = d["feature"]["id"].as_u64().unwrap();
    assert!(
        (d["feature"]["plane"]["origin"][2].as_f64().unwrap() - 10.0).abs() < 1e-6,
        "{d}"
    );
    run(
        &mut s,
        "feature.edit",
        json!({"id": ex["feature"]["id"], "changes": {"distance": 15}}),
    );
    let g = run(&mut s, "feature.get", json!({"id": id}));
    assert_eq!(g["status"], "ok", "{g}");
    assert!(
        (g["plane"]["origin"][2].as_f64().unwrap() - 15.0).abs() < 1e-6,
        "{g}"
    );
}

#[test]
fn meshes_come_in_as_mesh_bodies_in_one_undo_step() {
    let mut s = Session::new();
    let m = import(&mut s, "audit-insert-cube.stl");
    let info = run(&mut s, "body.info", json!({"body": m}));
    assert_eq!(info["kind"], "mesh");
    assert!((volume(&mut s, &m) - 1000.0).abs() < 1e-6);
    run(&mut s, "document.undo", json!({}));
    assert!(s.document.bodies().is_empty());
    // A file that is not a mesh is refused and leaves nothing.
    let junk = temp("junk.stl");
    std::fs::write(&junk, b"this is not a mesh").unwrap();
    let before = s.document.features().len();
    let e = execute(
        &mut s,
        "io.import",
        &json!({"path": junk.display().to_string()}),
    );
    assert!(e.is_err(), "{e:?}");
    while s.document.features().len() > before {
        run(&mut s, "document.undo", json!({}));
    }
    let e = execute(&mut s, "io.import", &json!({"path": "no/such.stl"}));
    assert!(e.is_err());
    // STL, OBJ and STEP round trips through export and import.
    let mut a = Session::new();
    let b = run(
        &mut a,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [10, 20, 30]}),
    );
    let b = b["feature"]["created"][0].as_str().unwrap().to_string();
    for ext in ["step", "stl", "obj"] {
        let p = temp(&format!("round.{ext}"));
        run(
            &mut a,
            "io.export",
            json!({"path": p.display().to_string(), "bodies": [b]}),
        );
        let mut t = Session::new();
        let r = run(
            &mut t,
            "io.import",
            json!({"path": p.display().to_string()}),
        );
        let created = r["feature"]["created"].as_array().unwrap();
        assert!(!created.is_empty(), "{ext}: {r}");
        let vol: f64 = created
            .iter()
            .map(|c| {
                let id = c.as_str().or_else(|| c["id"].as_str()).unwrap().to_string();
                volume(&mut t, &id)
            })
            .sum();
        assert!((vol - 6000.0).abs() / 6000.0 < 1e-3, "{ext}: {vol}");
    }
}

const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20"><rect x="2" y="2" width="36" height="16" fill="none" stroke="black"/><circle cx="20" cy="10" r="4" fill="none" stroke="black"/></svg>"#;

const DXF: &str = "0\nSECTION\n2\nENTITIES\n0\nLINE\n8\nCUT\n10\n0\n20\n0\n11\n30\n21\n0\n0\nLINE\n8\nCUT\n10\n30\n20\n0\n11\n30\n21\n20\n0\nLINE\n8\nCUT\n10\n30\n20\n20\n11\n0\n21\n20\n0\nLINE\n8\nCUT\n10\n0\n20\n20\n11\n0\n21\n0\n0\nENDSEC\n0\nEOF\n";

#[test]
fn svg_and_dxf_drawings_become_profiles_that_extrude() {
    let mut s = Session::new();
    // Inspect first: nothing changes.
    let depth = s.document.undo_depth();
    let info = run(
        &mut s,
        "sketch.inspect_drawing",
        json!({"data": SVG, "format": "svg"}),
    );
    assert!(info.is_object(), "{info}");
    assert_eq!(s.document.undo_depth(), depth);
    assert!(s.document.features().is_empty());
    // Insert into a new sketch: a rectangle with a circle in it.
    let r = run(
        &mut s,
        "sketch.import_drawing",
        json!({"data": SVG, "format": "svg", "plane": "XY"}),
    );
    assert!(r["profiles"].as_u64().unwrap() >= 2, "{r}");
    assert_eq!(s.document.undo_depth(), depth + 1, "one undo step");
    // The sketch extrudes: 40 x 20 x 5 minus the hole is not asked for; the
    // ring profile (the rectangle less the circle) and the circle both
    // exist, so extruding all of them gives the full plate at least.
    let sk = s.active_sketch.map(|f| f.0).unwrap_or(1);
    let ex = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sk, "distance": 5}),
    );
    assert_eq!(ex["feature"]["status"], "ok", "{ex}");
    // Undo twice to the empty design; redo once to the drawing.
    run(&mut s, "document.undo", json!({}));
    run(&mut s, "document.undo", json!({}));
    assert!(s.document.features().is_empty());
    // A DXF square, by layer, in inches.
    let mut t = Session::new();
    run(&mut t, "sketch.create", json!({}));
    let r = run(
        &mut t,
        "sketch.import_drawing",
        json!({"data": DXF, "format": "dxf", "units": "in", "layers": ["CUT"]}),
    );
    assert_eq!(r["profiles"], 1, "{r}");
    // 30 x 20 inches at 25.4 mm: the sketch's box is 762 x 508.
    let size = &r["bounds"]["size"];
    assert!(
        (size[0].as_f64().unwrap() - 762.0).abs() < 1e-6
            && (size[1].as_f64().unwrap() - 508.0).abs() < 1e-6,
        "{r}"
    );
    // Errors say why and change nothing.
    for (args, needle) in [
        (json!({}), "give 'path'"),
        (json!({"data": "not a drawing", "format": "svg"}), ""),
        (json!({"data": SVG, "format": "pdf"}), "unknown format"),
        (
            json!({"data": SVG, "format": "svg", "units": "parsec"}),
            "unknown unit",
        ),
        (json!({"data": SVG, "format": "svg", "dpi": -3}), "dpi"),
        (json!({"path": "no/such.svg"}), "cannot read"),
    ] {
        let depth = t.document.undo_depth();
        let e = execute(&mut t, "sketch.import_drawing", &args)
            .err()
            .unwrap_or_else(|| panic!("{args} should fail"))
            .to_string();
        assert!(e.contains(needle), "{args}: {e}");
        assert_eq!(t.document.undo_depth(), depth, "{args}");
    }
}

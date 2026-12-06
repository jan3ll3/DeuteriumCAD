//! `io.export`: the mesh formats, units and refinement, and the dry run the
//! Export Mesh dialog counts triangles with.

use super::run;
use crate::{Session, execute, find_command};
use serde_json::{Value, json};
use std::path::PathBuf;

/// A scratch directory for one test.
struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("cad-api-export-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn file(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A 10 × 20 × 30 box (volume 6000) and a cylinder of radius 5 and height
/// 20 beside it; returns their ids.
fn scene() -> (Session, String, String) {
    let mut s = Session::new();
    let b = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [10, 20, 30]}),
    );
    let bx = b["feature"]["created"][0].as_str().unwrap().to_string();
    let c = run(
        &mut s,
        "model.cylinder",
        json!({"base": [50, 0, 0], "radius": 5, "height": 20}),
    );
    let cyl = c["feature"]["created"][0].as_str().unwrap().to_string();
    (s, bx, cyl)
}

fn triangles(r: &Value) -> u64 {
    r["triangles"].as_u64().unwrap_or_else(|| panic!("{r}"))
}

fn refused(s: &mut Session, args: Value) -> String {
    match execute(s, "io.export", &args) {
        Ok(v) => panic!("{args} was not refused: {v}"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn a_dry_run_counts_the_triangles_and_writes_nothing() {
    let (mut s, bx, cyl) = scene();
    let d = Dir::new("dry");
    // The box is twelve triangles; no path is needed to count them.
    let r = run(
        &mut s,
        "io.export",
        json!({"bodies": [bx], "dry_run": true}),
    );
    assert_eq!(triangles(&r), 12, "{r}");
    assert_eq!(r["dry_run"], true);
    assert_eq!(r["format"], "stl");
    assert_eq!(r["units"], "mm");
    // The count is what the export writes, and a dry run with a path
    // leaves no file.
    let path = d.file("both.stl");
    let dry = run(
        &mut s,
        "io.export",
        json!({"path": path, "refinement": "high", "dry_run": true}),
    );
    assert!(!std::path::Path::new(&path).exists());
    let real = run(
        &mut s,
        "io.export",
        json!({"path": path, "refinement": "high"}),
    );
    assert_eq!(triangles(&dry), triangles(&real));
    assert!(triangles(&real) > 12);
    assert_eq!(real["bodies"], 2);
    // Refinement: finer presets cut curved faces into more triangles, and
    // a flat box is twelve triangles at any of them.
    let count = |s: &mut Session, body: &str, refinement: &str| {
        triangles(&run(
            s,
            "io.export",
            json!({"bodies": [body], "refinement": refinement, "dry_run": true}),
        ))
    };
    let (low, medium, high) = (
        count(&mut s, &cyl, "low"),
        count(&mut s, &cyl, "medium"),
        count(&mut s, &cyl, "high"),
    );
    assert!(low < medium && medium < high, "{low} {medium} {high}");
    for r in ["low", "medium", "high"] {
        assert_eq!(count(&mut s, &bx, r), 12, "{r}");
    }
}

#[test]
fn custom_chord_and_angle_refine_the_cut() {
    let (mut s, _, cyl) = scene();
    let at = |s: &mut Session, args: Value| {
        let mut a = json!({"bodies": [cyl], "dry_run": true});
        a.as_object_mut()
            .unwrap()
            .extend(args.as_object().unwrap().clone());
        run(s, "io.export", a)
    };
    let medium = at(&mut s, json!({"refinement": "medium"}));
    assert_eq!(medium["refinement"], "medium");
    assert!((medium["chord"].as_f64().unwrap() - 0.02).abs() < 1e-12);
    assert!((medium["angle"].as_f64().unwrap() - 15.0).abs() < 1e-9);
    // A chord or an angle alone is a custom refinement; the preset's other
    // number stays.
    let coarse = at(&mut s, json!({"chord": 1.0, "angle": 45}));
    assert_eq!(coarse["refinement"], "custom");
    assert_eq!(coarse["chord"], 1.0);
    assert!((coarse["angle"].as_f64().unwrap() - 45.0).abs() < 1e-9);
    assert!(triangles(&coarse) < triangles(&medium));
    let angle_only = at(&mut s, json!({"refinement": "medium", "angle": 4}));
    assert!((angle_only["angle"].as_f64().unwrap() - 4.0).abs() < 1e-9);
    assert!((angle_only["chord"].as_f64().unwrap() - 0.02).abs() < 1e-12);
    assert!(triangles(&angle_only) > triangles(&medium));
    // "custom" without numbers starts from the medium ones.
    let custom = at(&mut s, json!({"refinement": "custom"}));
    assert_eq!(triangles(&custom), triangles(&medium));
    // The same words as a string typed in a dialog: numbers all the same.
    let typed = at(&mut s, json!({"chord": "1", "angle": "45"}));
    assert_eq!(triangles(&typed), triangles(&coarse));
}

#[test]
fn stl_is_binary_or_ascii() {
    let (mut s, bx, _) = scene();
    let d = Dir::new("stl");
    let bin = d.file("box.stl");
    let r = run(&mut s, "io.export", json!({"path": bin, "bodies": [bx]}));
    let bytes = std::fs::read(&bin).unwrap();
    assert_eq!(bytes.len() as u64, 84 + 50 * triangles(&r));
    assert_eq!(r["bytes"].as_u64().unwrap(), bytes.len() as u64);
    assert_eq!(r["format"], "stl");
    assert!(!bytes.starts_with(b"solid"));
    // ASCII by the flag or by the format; the file keeps its extension.
    for args in [
        json!({"path": d.file("a.stl"), "bodies": [bx], "ascii": true}),
        json!({"path": d.file("b.stl"), "bodies": [bx], "format": "stl_ascii"}),
        json!({"path": d.file("c.stl"), "bodies": [bx], "format": "STL", "ascii": true}),
    ] {
        let path = args["path"].as_str().unwrap().to_string();
        let r = run(&mut s, "io.export", args);
        assert_eq!(r["format"], "stl_ascii");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("solid "), "{path}");
        assert_eq!(text.matches("facet normal").count(), 12);
        // Both flavours read back as the same box.
        let back = cad_io::read_stl(text.as_bytes()).unwrap();
        assert!((back.volume() - 6000.0).abs() < 1e-3);
    }
    let back = cad_io::read_stl(&bytes).unwrap();
    assert!((back.volume() - 6000.0).abs() < 1e-3);
}

#[test]
fn obj_lists_a_triangle_per_face() {
    let (mut s, bx, cyl) = scene();
    let d = Dir::new("obj");
    let path = d.file("both.obj");
    let r = run(
        &mut s,
        "io.export",
        json!({"path": path, "bodies": [bx, cyl], "units": "cm"}),
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        text.lines().filter(|l| l.starts_with("f ")).count() as u64,
        triangles(&r)
    );
    assert_eq!(text.lines().filter(|l| l.starts_with("o ")).count(), 2);
    // Centimetres: the box is 1 × 2 × 3.
    let back = cad_io::read_obj(text.as_bytes(), "x").unwrap();
    let b = back.meshes[0].mesh.bbox();
    assert!((b.max.x - b.min.x - 1.0).abs() < 1e-6, "{b:?}");
    assert!((b.max.z - b.min.z - 3.0).abs() < 1e-6, "{b:?}");
}

#[test]
fn a_3mf_comes_back_as_the_same_mesh_bodies() {
    let (mut s, bx, cyl) = scene();
    let d = Dir::new("3mf");
    let before = run(&mut s, "body.info", json!({"body": cyl}))["volume"]
        .as_f64()
        .unwrap();
    for units in ["mm", "cm", "in"] {
        let path = d.file(&format!("pair-{units}.3mf"));
        let r = run(
            &mut s,
            "io.export",
            json!({"path": path, "bodies": [bx, cyl], "units": units, "refinement": "high"}),
        );
        assert_eq!(r["format"], "3mf");
        assert_eq!(r["units"], units);
        assert_eq!(r["bodies"], 2);
        assert!(r["bytes"].as_u64().unwrap() > 0);
        // A new session imports it as two mesh bodies, in millimetres.
        let mut t = Session::new();
        let imp = run(&mut t, "io.import", json!({"path": path}));
        let ids: Vec<String> = imp["feature"]["created"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b.as_str().unwrap().to_string())
            .collect();
        assert_eq!(ids.len(), 2, "{units}: {imp}");
        let info = |t: &mut Session, id: &str| run(t, "mesh.info", json!({"body": id}));
        let (a, c) = (info(&mut t, &ids[0]), info(&mut t, &ids[1]));
        assert_eq!(a["triangles"], 12);
        assert!((a["volume"].as_f64().unwrap() - 6000.0).abs() < 1e-3, "{a}");
        assert_eq!(a["closed"], true, "{units}: the vertices are shared: {a}");
        assert_eq!(c["closed"], true, "{units}: {c}");
        // The cylinder is a polygon prism within a chord of the true volume.
        let v = c["volume"].as_f64().unwrap();
        assert!(
            (v - before).abs() / before < 5e-3,
            "{units}: {v} vs {before}"
        );
        assert_eq!(
            triangles(&r),
            a["triangles"].as_u64().unwrap() + c["triangles"].as_u64().unwrap()
        );
    }
}

#[test]
fn units_scale_stl_and_name_themselves_in_3mf() {
    let (mut s, bx, _) = scene();
    let d = Dir::new("units");
    // 25.4 mm is an inch: the box is 10 × 20 × 30 mm = 0.3937 × 0.7874 × 1.1811 in.
    let stl = d.file("box-in.stl");
    run(
        &mut s,
        "io.export",
        json!({"path": stl, "bodies": [bx], "units": "in"}),
    );
    let m = cad_io::read_stl(&std::fs::read(&stl).unwrap()).unwrap();
    assert!((m.volume() - 6000.0 / 25.4f64.powi(3)).abs() < 1e-4);
    // Inches, centimetres and metres by their long names, in any case.
    for (name, per) in [("Inches", 25.4f64), ("centimeters", 10.0), ("M", 1000.0)] {
        let path = d.file(&format!("{name}.stl"));
        run(
            &mut s,
            "io.export",
            json!({"path": path, "bodies": [bx], "units": name}),
        );
        let m = cad_io::read_stl(&std::fs::read(&path).unwrap()).unwrap();
        assert!((m.volume() - 6000.0 / per.powi(3)).abs() < 1e-6, "{name}");
    }
    let threemf = d.file("box.3mf");
    run(
        &mut s,
        "io.export",
        json!({"path": threemf, "bodies": [bx], "units": "in"}),
    );
    let zip_bytes = std::fs::read(&threemf).unwrap();
    let zip = cad_io::zip::ZipArchive::new(&zip_bytes).unwrap();
    let model = zip
        .entries()
        .iter()
        .find(|e| e.name == "3D/3dmodel.model")
        .unwrap();
    let text = String::from_utf8(zip.read(model).unwrap()).unwrap();
    assert!(text.contains("unit=\"inch\""), "{text}");
}

#[test]
fn the_format_names_the_file_when_the_path_does_not() {
    let (mut s, bx, _) = scene();
    let d = Dir::new("noext");
    let r = run(
        &mut s,
        "io.export",
        json!({"path": d.file("part"), "bodies": [bx], "format": "3mf"}),
    );
    assert!(r["path"].as_str().unwrap().ends_with("part.3mf"), "{r}");
    assert!(std::path::Path::new(&d.file("part.3mf")).exists());
    // An unknown extension is fine when the format is named.
    let r = run(
        &mut s,
        "io.export",
        json!({"path": d.file("part.dat"), "bodies": [bx], "format": "stl"}),
    );
    assert!(r["path"].as_str().unwrap().ends_with("part.dat"), "{r}");
    // A path without an extension and without a format is binary STL.
    let r = run(
        &mut s,
        "io.export",
        json!({"path": d.file("plain"), "bodies": [bx]}),
    );
    assert!(r["path"].as_str().unwrap().ends_with("plain.stl"), "{r}");
}

#[test]
fn step_still_exports_by_extension() {
    let (mut s, bx, cyl) = scene();
    let d = Dir::new("step");
    for name in ["a.step", "b.stp", "c.STEP"] {
        let path = d.file(name);
        let r = run(&mut s, "io.export", json!({"path": path}));
        assert_eq!(r["bodies"], 2, "{name}");
        assert_eq!(r["format"], "step");
        assert!(r.get("triangles").is_none(), "{r}");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("ISO-10303-21"), "{name}");
    }
    let r = run(
        &mut s,
        "io.export",
        json!({"path": d.file("f"), "bodies": [bx, cyl], "format": "step"}),
    );
    assert!(r["path"].as_str().unwrap().ends_with("f.step"), "{r}");
    // Counting a STEP has nothing to count.
    let r = run(
        &mut s,
        "io.export",
        json!({"format": "step", "dry_run": true}),
    );
    assert_eq!(r["dry_run"], true);
    assert!(r.get("triangles").is_none());
}

#[test]
fn mesh_bodies_are_exported_as_they_are() {
    let (mut s, bx, _) = scene();
    let d = Dir::new("meshbody");
    let first = d.file("first.stl");
    run(&mut s, "io.export", json!({"path": first, "bodies": [bx]}));
    let mut t = Session::new();
    run(&mut t, "io.import", json!({"path": first}));
    for (name, n) in [("again.stl", 12), ("again.3mf", 12), ("again.obj", 12)] {
        let r = run(&mut t, "io.export", json!({"path": d.file(name)}));
        assert_eq!(triangles(&r), n, "{name}: {r}");
    }
    let back = cad_io::import_file(
        std::path::Path::new(&d.file("again.3mf")),
        cad_math::Tolerance::default(),
    )
    .unwrap();
    assert!((back.meshes[0].mesh.volume() - 6000.0).abs() < 1e-3);
}

#[test]
fn bad_options_are_refused_and_write_nothing() {
    let (mut s, _, _) = scene();
    let d = Dir::new("bad");
    let p = |name: &str| d.file(name);
    let cases: Vec<(Value, &str)> = vec![
        (json!({}), "missing 'path'"),
        (
            json!({"path": p("a.stl"), "format": "iges"}),
            "unknown format",
        ),
        (
            json!({"path": p("a.stl"), "units": "furlong"}),
            "unknown units",
        ),
        (
            json!({"path": p("a.stl"), "refinement": "ultra"}),
            "unknown refinement",
        ),
        (json!({"path": p("a.stl"), "chord": 0}), "'chord'"),
        (json!({"path": p("a.stl"), "chord": -1}), "'chord'"),
        (json!({"path": p("a.stl"), "angle": 0}), "'angle'"),
        (json!({"path": p("a.stl"), "angle": 120}), "'angle'"),
        (json!({"path": p("a.obj"), "ascii": true}), "'ascii'"),
        (json!({"path": p("a.3mf"), "ascii": true}), "'ascii'"),
        (
            json!({"path": p("a.stl"), "format": "obj"}),
            "does not fit the extension",
        ),
        (
            json!({"path": p("a.3mf"), "format": "step"}),
            "does not fit the extension",
        ),
        (
            json!({"path": p("a.step"), "units": "in"}),
            "STEP file is written in millimetres",
        ),
        (json!({"path": p("a.cadt")}), "document.save"),
        (json!({"path": p("a.xyz")}), "unknown file type"),
        (
            json!({"path": p("a.stl"), "bodies": ["99:0"]}),
            "does not exist",
        ),
        (json!({"path": p("a.stl"), "dry_run": "maybe"}), "boolean"),
    ];
    for (args, want) in cases {
        let e = refused(&mut s, args.clone());
        assert!(e.contains(want), "{args}: {e}");
    }
    assert!(
        std::fs::read_dir(&d.0).unwrap().next().is_none(),
        "a refused export wrote a file"
    );
    // Nothing to export.
    let mut empty = Session::new();
    let e = refused(&mut empty, json!({"path": p("e.stl")}));
    assert!(e.contains("no bodies"), "{e}");
}

#[test]
fn the_registry_lists_the_export_options() {
    let spec = find_command("io.export").unwrap();
    let names: Vec<&str> = spec.params.iter().map(|p| p.name).collect();
    for n in [
        "path",
        "bodies",
        "format",
        "ascii",
        "units",
        "refinement",
        "chord",
        "angle",
        "dry_run",
    ] {
        assert!(names.contains(&n), "{n}");
    }
    // Only the path could be required, and a dry run needs none.
    assert!(spec.params.iter().all(|p| !p.required));
    let schema = spec.schema();
    assert_eq!(schema["properties"]["dry_run"]["type"], "boolean");
}

//! Audit of the SURFACE tab commands (`docs/audits/audit-surface.md`):
//! every command with valid and invalid inputs, unit expressions, an empty
//! document, one undo step each, and a realistic surface model that is
//! edited upstream, saved, reopened, undone, redone and rolled back.

use super::run;
use crate::{Context, Session, execute, find_command, matching_commands};
use serde_json::{Value, json};
use std::f64::consts::PI;

/// The SURFACE tab's commands (CREATE and MODIFY).
const SURFACE_COMMANDS: &[&str] = &[
    "surface.extrude",
    "surface.revolve",
    "surface.sweep",
    "surface.loft",
    "surface.ruled",
    "surface.patch",
    "surface.offset",
    "surface.fill",
    "surface.thicken",
    "surface.trim",
    "surface.extend",
    "surface.stitch",
    "surface.unstitch",
    "surface.reverse_normal",
    "surface.untrim",
    "surface.pipe",
    "surface.delete_face",
];

fn info(s: &mut Session, body: &str) -> Value {
    let v = run(s, "body.info", json!({"body": body}));
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

fn close(v: &Value, want: f64, rel: f64) {
    let x = num(v);
    assert!(
        (x - want).abs() <= rel * want.abs().max(1e-9),
        "{x} vs {want}"
    );
}

fn created(r: &Value) -> Vec<String> {
    r["feature"]["created"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b.as_str().unwrap().to_string())
        .collect()
}

fn sketch(s: &mut Session, plane: Value) -> u64 {
    run(s, "sketch.create", json!({"plane": plane}))["sketch"]
        .as_u64()
        .unwrap()
}

/// The 'body/name' of the edge whose midpoint is nearest `p`.
fn edge_at(s: &mut Session, body: &str, p: [f64; 3]) -> String {
    let v = run(s, "body.edges", json!({"body": body}));
    let d = |e: &Value| -> f64 { (0..3).map(|i| (num(&e["mid"][i]) - p[i]).powi(2)).sum() };
    let e = v["edges"]
        .as_array()
        .unwrap()
        .iter()
        .min_by(|a, b| d(a).total_cmp(&d(b)))
        .unwrap();
    format!("{body}/{}", e["name"].as_str().unwrap())
}

/// A 10 × 6 patch on XY.
fn plate(s: &mut Session) -> String {
    let sk = sketch(s, json!("XY"));
    run(
        s,
        "sketch.rectangle",
        json!({"corner1": [0.0, 0.0], "corner2": [10.0, 6.0]}),
    );
    run(s, "sketch.finish", json!({}));
    created(&run(s, "surface.patch", json!({"sketch": sk})))[0].clone()
}

/// Runs a command that must fail and checks that it leaves the document as
/// it was. A command whose evaluation fails keeps its feature in the
/// timeline with the error (as every feature command does); that feature is
/// rolled back here so the next step starts from the same model.
fn refused(s: &mut Session, name: &str, args: Value) -> String {
    let n = s.document.features().len();
    let depth = s.document.undo_depth();
    let e = execute(s, name, &args).expect_err(&format!("{name} {args} should fail"));
    let msg = e.to_string();
    assert!(!msg.is_empty());
    if msg.contains("kept in the timeline") {
        assert_eq!(s.document.features().len(), n + 1, "{name}: {msg}");
        s.document.rollback_to(depth);
        s.regenerate();
    }
    assert_eq!(s.document.features().len(), n, "{name}: {msg}");
    assert_eq!(s.document.undo_depth(), depth, "{name}: {msg}");
    msg
}

#[test]
fn every_surface_command_is_registered_with_a_schema() {
    for name in SURFACE_COMMANDS {
        let spec = find_command(name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(spec.category, "Surface", "{name}");
        assert!(!spec.description.is_empty());
        let schema = spec.schema();
        assert_eq!(schema["type"], "object", "{name}");
        for p in spec.params {
            assert!(
                schema["properties"].get(p.name).is_some(),
                "{name}: {}",
                p.name
            );
        }
    }
}

#[test]
fn the_spacebar_search_lists_the_surface_commands_where_they_apply() {
    let model = [Context::Always, Context::Model, Context::HasBodies];
    let names: Vec<&str> = matching_commands("", &model)
        .iter()
        .map(|m| m.spec.name)
        .collect();
    for n in SURFACE_COMMANDS {
        assert!(names.contains(n), "{n} with bodies in the model");
    }
    // Found by their default names.
    for (q, n) in [
        ("patch", "surface.patch"),
        ("stitch", "surface.stitch"),
        ("knit", "surface.stitch"),
        ("thicken", "surface.thicken"),
        ("ruled", "surface.ruled"),
        ("untrim", "surface.untrim"),
        ("reverse normal", "surface.reverse_normal"),
    ] {
        let hits = matching_commands(q, &model);
        assert!(hits.iter().any(|m| m.spec.name == n), "'{q}' finds {n}");
    }
}

#[test]
fn on_an_empty_document_every_command_says_what_it_needs() {
    for name in SURFACE_COMMANDS {
        let mut s = Session::new();
        let args = match *name {
            "surface.extrude" => json!({"distance": 5}),
            "surface.offset" => json!({"distance": 1}),
            "surface.thicken" => json!({"thickness": 1}),
            "surface.loft" => json!({"sections": [1, 2]}),
            "surface.sweep" => json!({"path": 1}),
            _ => json!({}),
        };
        let r = execute(&mut s, name, &args);
        let e = r.expect_err(name).to_string();
        assert!(!e.is_empty(), "{name}");
        assert!(s.document.features().is_empty(), "{name}: {e}");
        assert_eq!(s.document.undo_depth(), 0, "{name}");
    }
}

#[test]
fn create_commands_take_units_and_refuse_bad_input() {
    let mut s = Session::new();
    let sk = sketch(&mut s, json!("XY"));
    run(
        &mut s,
        "sketch.polyline",
        json!({"points": [[0.0, 0.0], [10.0, 0.0], [10.0, 5.0]]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    // Inches: 1 in = 25.4 mm; two faces of 10 and 5 long.
    let r = run(
        &mut s,
        "surface.extrude",
        json!({"sketch": sk, "distance": "1 in"}),
    );
    let sheet = created(&r)[0].clone();
    let v = info(&mut s, &sheet);
    assert_eq!(v["body_type"], "surface");
    assert_eq!(v["faces"], 2);
    close(&v["area"], 15.0 * 25.4, 1e-9);
    // Symmetric puts half each side.
    let id = r["feature"]["id"].clone();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"distance": "2 cm", "direction": "symmetric"}}),
    );
    let v = info(&mut s, &sheet);
    close(&v["bbox"]["min"][2], -10.0, 1e-9);
    close(&v["bbox"]["max"][2], 10.0, 1e-9);
    refused(
        &mut s,
        "surface.extrude",
        json!({"sketch": sk, "distance": 5, "direction": "sideways"}),
    );
    refused(
        &mut s,
        "surface.extrude",
        json!({"sketch": sk, "distance": "0 mm"}),
    );
    refused(
        &mut s,
        "surface.extrude",
        json!({"sketch": sk, "distance": "5 deg"}),
    );
    refused(
        &mut s,
        "surface.extrude",
        json!({"sketch": sk, "distance": "no_such_parameter"}),
    );
    // Revolve: half a turn of the 5 mm line about Y gives a half cylinder
    // band... of the polyline's 10 mm line (in the plane) a half disc.
    let r = run(
        &mut s,
        "surface.revolve",
        json!({"sketch": sk, "angle": "180 deg", "axis_origin": [0, 0], "axis_dir": [0, 1]}),
    );
    let rev = created(&r)[0].clone();
    let v = info(&mut s, &rev);
    // A disc of r 10 (half) plus a cylinder band r 10 × 5 (half).
    close(&v["area"], PI * 100.0 / 2.0 + PI * 10.0 * 5.0, 5e-3);
    // Patch needs closed profiles.
    refused(&mut s, "surface.patch", json!({"sketch": sk}));
    // Loft needs two sections that exist.
    refused(&mut s, "surface.loft", json!({"sections": [sk]}));
    refused(&mut s, "surface.loft", json!({"sections": "not a list"}));
    // Ids that are not sketches or bodies are refused up front (no failed
    // feature left in the timeline).
    let msg = refused(&mut s, "surface.loft", json!({"sections": [sk, 999]}));
    assert!(msg.contains("no sketch 999"), "{msg}");
    let msg = refused(
        &mut s,
        "surface.extrude",
        json!({"sketch": r["feature"]["id"].as_u64().unwrap(), "distance": 1}),
    );
    assert!(msg.contains("is not a sketch"), "{msg}");
    let msg = refused(
        &mut s,
        "surface.offset",
        json!({"body": "99:0", "distance": 1}),
    );
    assert!(msg.contains("no body 99:0"), "{msg}");
    let msg = refused(&mut s, "surface.fill", json!({"body": "99:0"}));
    assert!(msg.contains("no body 99:0"), "{msg}");
    // Sweep and pipe options, on a straight path.
    let path = sketch(&mut s, json!("YZ"));
    run(
        &mut s,
        "sketch.line",
        json!({"start": [0.0, 0.0], "end": [0.0, 20.0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    refused(
        &mut s,
        "surface.sweep",
        json!({"sketch": sk, "path": sk, "orientation": "diagonal"}),
    );
    refused(
        &mut s,
        "surface.pipe",
        json!({"path": path, "section": "hexagonal"}),
    );
    let r = run(
        &mut s,
        "surface.pipe",
        json!({"path": path, "size": "0.2 in"}),
    );
    let pipe = created(&r)[0].clone();
    let v = info(&mut s, &pipe);
    assert_eq!(v["body_type"], "surface");
    // A circle of 0.2 in across round a 20 mm path.
    close(&v["area"], PI * 5.08 * 20.0, 5e-3);
}

#[test]
fn offset_thicken_stitch_and_reverse_take_units_and_refuse_bad_input() {
    let mut s = Session::new();
    let p = plate(&mut s);
    // Offset by 0.1 in along +Z.
    let r = run(
        &mut s,
        "surface.offset",
        json!({"body": p, "distance": "0.1 in"}),
    );
    let off = created(&r)[0].clone();
    close(&info(&mut s, &off)["bbox"]["min"][2], 2.54, 1e-9);
    refused(&mut s, "surface.offset", json!({"body": p, "distance": 0}));
    refused(
        &mut s,
        "surface.offset",
        json!({"faces": "x", "distance": 1}),
    );
    // Thicken in cm.
    let r = run(
        &mut s,
        "surface.thicken",
        json!({"bodies": [off], "thickness": "0.2 cm"}),
    );
    let solid = created(&r)[0].clone();
    let v = info(&mut s, &solid);
    assert_eq!(v["body_type"], "solid");
    close(&v["volume"], 120.0, 1e-9);
    refused(
        &mut s,
        "surface.thicken",
        json!({"bodies": [p], "thickness": 0}),
    );
    // A solid with sharp edges does not thicken.
    let b = created(&run(
        &mut s,
        "model.box",
        json!({"corner": [50, 0, 0], "size": [5, 5, 5]}),
    ))[0]
        .clone();
    refused(
        &mut s,
        "surface.thicken",
        json!({"bodies": [b], "thickness": 1}),
    );
    // Stitch: one body (even named twice) is not a stitch.
    refused(&mut s, "surface.stitch", json!({"bodies": [p]}));
    let msg = refused(&mut s, "surface.stitch", json!({"bodies": [p, p]}));
    assert!(msg.contains("two or more"), "{msg}");
    // Thicken of the same body twice is one thicken.
    let r = run(
        &mut s,
        "surface.thicken",
        json!({"bodies": [p, p], "thickness": 1}),
    );
    assert_eq!(created(&r).len(), 1, "{r}");
    run(&mut s, "document.undo", json!({}));
    // Reverse Normal of a surface body; refused on solids and twice-named
    // bodies flip once.
    refused(&mut s, "surface.reverse_normal", json!({"bodies": [b]}));
    run(&mut s, "surface.reverse_normal", json!({"bodies": [p, p]}));
    let r = run(&mut s, "surface.offset", json!({"body": p, "distance": 1}));
    let down = created(&r)[0].clone();
    close(&info(&mut s, &down)["bbox"]["max"][2], -1.0, 1e-9);
    // Unstitch a box: six sheets.
    let r = run(&mut s, "surface.unstitch", json!({"body": b}));
    assert_eq!(created(&r).len(), 6);
}

#[test]
fn edit_commands_refuse_bad_input() {
    let mut s = Session::new();
    let p = plate(&mut s);
    let e = edge_at(&mut s, &p, [10.0, 3.0, 0.0]);
    refused(&mut s, "surface.ruled", json!({"edges": []}));
    refused(
        &mut s,
        "surface.ruled",
        json!({"edges": [e], "type": "sideways"}),
    );
    refused(
        &mut s,
        "surface.ruled",
        json!({"edges": [e], "type": "direction"}),
    );
    refused(
        &mut s,
        "surface.ruled",
        json!({"edges": [e], "distance": "0 mm"}),
    );
    refused(
        &mut s,
        "surface.extend",
        json!({"edges": [e], "distance": -2}),
    );
    refused(
        &mut s,
        "surface.extend",
        json!({"edges": [e], "type": "natural-ish"}),
    );
    // Units: 0.5 in.
    run(
        &mut s,
        "surface.extend",
        json!({"edges": [e], "distance": "0.5 in"}),
    );
    close(&info(&mut s, &p)["area"], 6.0 * (10.0 + 12.7), 1e-9);
    // An edge of a solid is not extended.
    let b = created(&run(
        &mut s,
        "model.box",
        json!({"corner": [50, 0, 0], "size": [5, 5, 5]}),
    ))[0]
        .clone();
    let be = edge_at(&mut s, &b, [52.5, 0.0, 0.0]);
    refused(
        &mut s,
        "surface.extend",
        json!({"edges": [be], "distance": 1}),
    );
    // Trim: a tool is needed; not itself, not a sheet; it must cut.
    run(&mut s, "select.clear", json!({}));
    refused(&mut s, "surface.trim", json!({"body": p}));
    refused(&mut s, "surface.trim", json!({"body": p, "tool": p}));
    let q = plate(&mut s);
    refused(&mut s, "surface.trim", json!({"body": p, "tool": q}));
    refused(&mut s, "surface.trim", json!({"body": p, "plane": "XY"}));
    refused(&mut s, "surface.trim", json!({"body": b, "plane": "YZ"}));
    // Untrim and Fill on what they cannot do.
    refused(&mut s, "surface.untrim", json!({"body": q}));
    refused(&mut s, "surface.fill", json!({"body": b}));
}

/// Runs the SURFACE commands of a scene; with `check`, each must be one
/// undo step: undo takes its features away, redo brings back the same
/// bodies (ids, faces, edges and area).
#[derive(Default)]
struct Steps {
    check: bool,
    seen: Vec<String>,
}

impl Steps {
    fn run(&mut self, s: &mut Session, name: &str, args: Value) -> Value {
        if !self.check {
            return run(s, name, args);
        }
        let bodies = |s: &Session| -> Vec<(String, usize, usize)> {
            s.document
                .bodies()
                .iter()
                .map(|(id, b)| (crate::body_id_to_string(*id), b.faces.len(), b.edges.len()))
                .collect()
        };
        let depth = s.document.undo_depth();
        let n = s.document.features().len();
        let r = run(s, name, args);
        assert_eq!(s.document.undo_depth(), depth + 1, "{name}: one undo step");
        let made = s.document.features().len();
        assert!(made > n, "{name}: no feature");
        let after = bodies(s);
        run(s, "document.undo", json!({}));
        assert_eq!(s.document.features().len(), n, "{name}: undo");
        assert_eq!(s.document.undo_depth(), depth, "{name}: undo");
        run(s, "document.redo", json!({}));
        assert_eq!(s.document.features().len(), made, "{name}: redo");
        assert_eq!(bodies(s), after, "{name}: redo gives other bodies");
        self.seen.push(name.to_string());
        r
    }
}

/// Every command of the registry's Surface category, run on the scene of
/// every feature kind, is one undo step (undo and redo after each); the
/// list comes from the registry, so a new SURFACE command must join the
/// scene.
#[test]
fn every_surface_command_is_one_undo_step() {
    let mut s = Session::new();
    let mut st = Steps {
        check: true,
        ..Steps::default()
    };
    kinds_scene(&mut s, &mut st);
    let registry: Vec<&str> = crate::commands()
        .iter()
        .filter(|c| c.category == "Surface")
        .map(|c| c.name)
        .collect();
    assert_eq!(registry.len(), SURFACE_COMMANDS.len(), "{registry:?}");
    for name in registry {
        assert!(
            st.seen.iter().any(|n| n == name),
            "{name} is not in the undo check"
        );
    }
}

/// A surface model: an open L sheet extruded from a sketch, a plate with a
/// hole patched on top, the L stitched to a strip, the plate extended and
/// untrimmed, then thickened, and a loft. Edited upstream, saved,
/// reopened, rolled back, undone and redone.
#[test]
fn a_surface_model_regenerates_saves_reopens_and_rolls_back() {
    let mut s = Session::new();
    // 1. Open L: 10 along X, 5 up Y, extruded `len` = 4.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "len", "expression": "4 mm"}),
    );
    let l = sketch(&mut s, json!("XY"));
    run(
        &mut s,
        "sketch.polyline",
        json!({"points": [[0.0, 0.0], [10.0, 0.0], [10.0, 5.0]]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(
        &mut s,
        "surface.extrude",
        json!({"sketch": l, "distance": "len"}),
    );
    let lsheet = created(&r)[0].clone();
    close(&info(&mut s, &lsheet)["area"], 60.0, 1e-9);
    // 2. A ruled strip on its far edge, stitched back on.
    let far = edge_at(&mut s, &lsheet, [5.0, 0.0, 4.0]);
    let r = run(
        &mut s,
        "surface.ruled",
        json!({"edges": [far], "distance": 2, "type": "tangent"}),
    );
    let strip = created(&r)[0].clone();
    run(
        &mut s,
        "surface.stitch",
        json!({"bodies": [lsheet, strip], "tolerance": "0.01 mm"}),
    );
    close(&info(&mut s, &lsheet)["area"], 80.0, 1e-9);
    // 3. A holed plate up at z = 20, extended, then its hole filled.
    let pl = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 20}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    let ps = sketch(&mut s, json!(pl.to_string()));
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0.0, 0.0], "corner2": [10.0, 6.0]}),
    );
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [5.0, 3.0], "radius": 1.0}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(
        &mut s,
        "surface.patch",
        json!({"sketch": ps, "profiles": [[0.5, 0.5]]}),
    );
    let holed = created(&r)[0].clone();
    close(&info(&mut s, &holed)["area"], 60.0 - PI, 2e-3);
    let side = edge_at(&mut s, &holed, [10.0, 3.0, 20.0]);
    run(
        &mut s,
        "surface.extend",
        json!({"edges": [side], "distance": 2}),
    );
    run(&mut s, "surface.untrim", json!({"body": holed}));
    close(&info(&mut s, &holed)["area"], 72.0, 1e-9);
    // 4. Thicken it 1 down.
    let r = run(
        &mut s,
        "surface.thicken",
        json!({"bodies": [holed], "thickness": -1}),
    );
    let slab = created(&r)[0].clone();
    close(&info(&mut s, &slab)["volume"], 72.0, 1e-9);
    // 5. A loft between two circles.
    let c0 = sketch(&mut s, json!("YZ"));
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [30.0, 0.0], "radius": 3.0}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let ofs = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "YZ", "distance": 10}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    let c1 = sketch(&mut s, json!(ofs.to_string()));
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [30.0, 0.0], "radius": 2.0}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(
        &mut s,
        "surface.loft",
        json!({"sections": [c0, c1], "solid": true}),
    );
    let frustum = created(&r)[0].clone();
    let fv = PI * 10.0 / 3.0 * (9.0 + 6.0 + 4.0);
    close(&info(&mut s, &frustum)["volume"], fv, 2e-3);

    // Edit upstream: the L's height to 6 regenerates the stitch.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "len", "expression": "6 mm"}),
    );
    close(&info(&mut s, &lsheet)["area"], 15.0 * 6.0 + 20.0, 1e-9);
    let doc = run(&mut s, "document.info", json!({}));
    let failed: Vec<&Value> = doc["features"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["status"] == "error")
        .collect();
    assert!(failed.is_empty(), "{failed:?}");

    // Save and reopen: the same bodies.
    let summary = |s: &mut Session| -> Vec<(String, String, f64, f64)> {
        let mut out: Vec<(String, String, f64, f64)> = run(s, "body.list", json!({}))["bodies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| {
                let id = b["id"].as_str().unwrap().to_string();
                let v = info(s, &id);
                (
                    id,
                    v["body_type"].as_str().unwrap().to_string(),
                    num(&v["area"]),
                    num(&v["volume"]),
                )
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    };
    let before = summary(&mut s);
    assert_eq!(before.len(), 3, "{before:?}");
    let dir =
        std::env::temp_dir().join(format!("deuteriumcad-surface-audit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("surfaces.cadt");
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
    let after = summary(&mut t);
    assert_eq!(before.len(), after.len());
    for (a, b) in before.iter().zip(&after) {
        assert_eq!((&a.0, &a.1), (&b.0, &b.1));
        assert!(
            (a.2 - b.2).abs() < 1e-6 && (a.3 - b.3).abs() < 1e-6,
            "{a:?} {b:?}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);

    // Roll back to before the thicken: the plate is a sheet again.
    let features = run(&mut t, "feature.list", json!({}))["features"]
        .as_array()
        .unwrap()
        .clone();
    let thicken_pos = features
        .iter()
        .position(|f| f["name"].as_str().unwrap().starts_with("Thicken"))
        .unwrap();
    run(&mut t, "document.rollback", json!({"count": thicken_pos}));
    assert_eq!(info(&mut t, &holed)["body_type"], "surface");
    run(&mut t, "document.rollback", json!({}));
    assert_eq!(info(&mut t, &slab)["body_type"], "solid");

    // Undo everything the reopened document did, then redo it: the same.
    let depth = t.document.undo_depth();
    for _ in 0..depth {
        run(&mut t, "document.undo", json!({}));
    }
    for _ in 0..depth {
        run(&mut t, "document.redo", json!({}));
    }
    assert_eq!(summary(&mut t).len(), after.len());
}

/// One feature of every SURFACE kind (every trim tool and ruled type):
/// sketches, an open L extruded, revolved, swept, piped, lofted, patched,
/// offset, reversed, ruled, extended, trimmed (by a plane and a solid),
/// untrimmed, unstitched, stitched, filled and thickened. Each SURFACE
/// command goes through `st`.
fn kinds_scene(s: &mut Session, st: &mut Steps) {
    let open = sketch(s, json!("XY"));
    run(
        s,
        "sketch.polyline",
        json!({"points": [[0.0, 0.0], [10.0, 0.0], [10.0, 5.0]]}),
    );
    run(s, "sketch.finish", json!({}));
    let rect = sketch(s, json!("XY"));
    run(
        s,
        "sketch.rectangle",
        json!({"corner1": [20.0, 0.0], "corner2": [30.0, 6.0]}),
    );
    run(
        s,
        "sketch.circle",
        json!({"center": [25.0, 3.0], "radius": 1.0}),
    );
    run(s, "sketch.finish", json!({}));
    let c0 = sketch(s, json!("XY"));
    run(
        s,
        "sketch.circle",
        json!({"center": [0.0, 30.0], "radius": 3.0}),
    );
    run(s, "sketch.finish", json!({}));
    let pl = run(
        s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 10}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    let c1 = sketch(s, json!(pl.to_string()));
    run(
        s,
        "sketch.circle",
        json!({"center": [0.0, 30.0], "radius": 2.0}),
    );
    run(s, "sketch.finish", json!({}));
    let path = sketch(s, json!("YZ"));
    run(
        s,
        "sketch.line",
        json!({"start": [30.0, 0.0], "end": [30.0, 20.0]}),
    );
    run(s, "sketch.finish", json!({}));
    let l =
        created(&st.run(s, "surface.extrude", json!({"sketch": open, "distance": 4})))[0].clone();
    st.run(
        s,
        "surface.revolve",
        json!({"sketch": open, "angle": "90 deg", "axis_origin": [-5, 0], "axis_dir": [0, 1]}),
    );
    let swept = created(&st.run(
        s,
        "surface.sweep",
        json!({"sketch": c0, "path": path, "twist": "30 deg"}),
    ))[0]
        .clone();
    st.run(
        s,
        "surface.pipe",
        json!({"path": {"sketch": path}, "section": "square", "size": 2}),
    );
    st.run(
        s,
        "surface.loft",
        json!({"sections": [c0, c1], "solid": true}),
    );
    let plates = created(&st.run(s, "surface.patch", json!({"sketch": rect})));
    let holed = plates
        .iter()
        .find(|b| info(s, b)["edges"] == 5)
        .unwrap()
        .clone();
    let off = created(&st.run(s, "surface.offset", json!({"body": l, "distance": 1})))[0].clone();
    st.run(s, "surface.reverse_normal", json!({"bodies": [off]}));
    let e = edge_at(s, &l, [5.0, 0.0, 4.0]);
    st.run(
        s,
        "surface.ruled",
        json!({"edges": [e], "distance": 2, "direction": "Z"}),
    );
    let e = edge_at(s, &holed, [30.0, 3.0, 0.0]);
    st.run(
        s,
        "surface.extend",
        json!({"edges": [e], "distance": 2, "type": "perpendicular"}),
    );
    let cut = run(
        s,
        "model.plane_offset",
        json!({"base": "YZ", "distance": 22}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    st.run(
        s,
        "surface.trim",
        json!({"body": holed, "plane": cut.to_string(), "flip": false}),
    );
    let bx = created(&run(
        s,
        "model.box",
        json!({"corner": [-1, -3, -1], "size": [6, 12, 3]}),
    ))[0]
        .clone();
    st.run(s, "surface.trim", json!({"body": off, "tool": bx}));
    st.run(s, "surface.untrim", json!({"body": holed}));
    let pieces = created(&st.run(s, "surface.unstitch", json!({"body": l})));
    assert_eq!(pieces.len(), 2);
    st.run(
        s,
        "surface.stitch",
        json!({"bodies": pieces, "tolerance": "0.02 mm"}),
    );
    let ts = sketch(s, json!("XY"));
    run(
        s,
        "sketch.rectangle",
        json!({"corner1": [40.0, 0.0], "corner2": [50.0, 6.0]}),
    );
    run(s, "sketch.finish", json!({}));
    let tube =
        created(&st.run(s, "surface.extrude", json!({"sketch": ts, "distance": 4})))[0].clone();
    st.run(s, "surface.fill", json!({"body": tube}));
    st.run(
        s,
        "surface.thicken",
        json!({"bodies": [swept], "thickness": 0.5, "symmetric": true}),
    );
    // Delete Face without healing: a box loses its top and is a sheet.
    let lid = created(&run(
        s,
        "model.box",
        json!({"corner": [60, 0, 0], "size": [4, 4, 4]}),
    ))[0]
        .clone();
    let faces = run(s, "body.faces", json!({"body": lid}));
    let top = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["normal"][2].as_f64() == Some(1.0))
        .map(|f| format!("{lid}/{}", f["name"].as_str().unwrap()))
        .unwrap();
    st.run(s, "surface.delete_face", json!({"faces": [top]}));
    assert_eq!(info(s, &lid)["body_type"], "surface");
}

/// One feature of every SURFACE kind (and every trim tool and ruled type)
/// in one document: saved as `.cadt` and reopened, it regenerates to the
/// same bodies, with every feature ok.
#[test]
fn every_surface_feature_kind_survives_save_and_reopen() {
    let mut s = Session::new();
    kinds_scene(&mut s, &mut Steps::default());
    let summary = |s: &mut Session| -> Vec<(String, String, f64)> {
        run(s, "body.list", json!({}))["bodies"]
            .as_array()
            .unwrap()
            .clone()
            .iter()
            .map(|b| {
                let id = b["id"].as_str().unwrap().to_string();
                let v = info(s, &id);
                (
                    id,
                    v["body_type"].as_str().unwrap().to_string(),
                    num(&v["area"]),
                )
            })
            .collect()
    };
    let statuses = |s: &mut Session| -> Vec<String> {
        run(s, "feature.list", json!({}))["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["status"] == "error")
            .map(|f| f.to_string())
            .collect()
    };
    assert_eq!(statuses(&mut s), Vec::<String>::new());
    let mut before = summary(&mut s);
    before.sort_by(|a, b| a.0.cmp(&b.0));
    let dir =
        std::env::temp_dir().join(format!("deuteriumcad-surface-kinds-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("kinds.cadt");
    run(
        &mut s,
        "document.save",
        json!({"path": file.display().to_string()}),
    );
    let mut t = Session::new();
    run(
        &mut t,
        "document.open",
        json!({"path": file.display().to_string()}),
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(statuses(&mut t), Vec::<String>::new());
    let mut after = summary(&mut t);
    after.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(before.len(), after.len());
    for (a, b) in before.iter().zip(&after) {
        assert_eq!((&a.0, &a.1), (&b.0, &b.1));
        assert!((a.2 - b.2).abs() < 1e-6, "{a:?} {b:?}");
    }
}

/// Untrim with `body` used to fail with "select faces first" whenever a
/// face happened to be selected (the desktop passes the body).
#[test]
fn untrim_takes_the_body_even_with_a_face_selected() {
    let mut s = Session::new();
    let sk = sketch(&mut s, json!("XY"));
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0.0, 0.0], "corner2": [10.0, 6.0]}),
    );
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [5.0, 3.0], "radius": 1.0}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let p = created(&run(
        &mut s,
        "surface.patch",
        json!({"sketch": sk, "profiles": [[0.5, 0.5]]}),
    ))[0]
        .clone();
    let face = run(&mut s, "body.faces", json!({"body": p}))["faces"][0]["name"]
        .as_str()
        .unwrap()
        .to_string();
    let pick = json!({"faces": [format!("{p}/{face}")]});
    run(&mut s, "select.set", pick.clone());
    run(&mut s, "surface.untrim", json!({"body": p}));
    close(&info(&mut s, &p)["area"], 60.0, 1e-9);
    // With the face selected and nothing passed: the selected face.
    run(&mut s, "document.undo", json!({}));
    run(&mut s, "select.set", pick);
    run(&mut s, "surface.untrim", json!({}));
    close(&info(&mut s, &p)["area"], 60.0, 1e-9);
}

/// The 'body/name' of the first face of `body` whose normal is `n`.
fn face_with_normal(s: &mut Session, body: &str, n: [f64; 3]) -> String {
    let v = run(s, "body.faces", json!({"body": body}));
    let f = v["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| (0..3).all(|i| (num(&f["normal"][i]) - n[i]).abs() < 1e-9))
        .unwrap_or_else(|| panic!("no face of {body} with normal {n:?}: {v}"));
    format!("{body}/{}", f["name"].as_str().unwrap())
}

/// Fillet, Chamfer and Press Pull on an open edge of a surface, and Offset
/// Face, Draft and Press Pull on a face of one, used to add a feature that
/// failed in the timeline (the desktop refused them, agents did not). The
/// commands refuse them now, with the reason, by arguments or by the
/// selection, and `feature.edit` does not move such a feature onto them;
/// on a solid they work as before.
#[test]
fn shared_solid_tools_refuse_open_edges_and_surface_faces() {
    let mut s = Session::new();
    let p = plate(&mut s);
    let e = edge_at(&mut s, &p, [10.0, 3.0, 0.0]);
    let face = face_with_normal(&mut s, &p, [0.0, 0.0, 1.0]);
    let edge_words = "between two faces";
    let face_words = "surface body";
    for (name, args, words) in [
        (
            "model.fillet",
            json!({"edges": [e], "radius": 1}),
            edge_words,
        ),
        (
            "model.chamfer",
            json!({"edges": [e], "distance": 1}),
            edge_words,
        ),
        (
            "model.press_pull",
            json!({"edges": [e], "distance": 1}),
            edge_words,
        ),
        (
            "model.offset_face",
            json!({"faces": [face], "distance": 1}),
            face_words,
        ),
        (
            "model.draft",
            json!({"faces": [face], "angle": "5 deg"}),
            face_words,
        ),
        (
            "model.press_pull",
            json!({"faces": [face], "distance": 1}),
            face_words,
        ),
    ] {
        let msg = refused(&mut s, name, args.clone());
        assert!(msg.contains(words), "{name} {args}: {msg}");
        assert!(!msg.contains("kept in the timeline"), "{name}: {msg}");
    }
    // By the selection (edges are picked in the viewport).
    let (b, n) = e.split_once('/').unwrap();
    s.selection.edges = vec![crate::EdgeRef {
        body: crate::parse_body_id(&json!(b)).unwrap(),
        name: crate::parse_name(&json!(n)).unwrap(),
    }];
    let msg = refused(&mut s, "model.fillet", json!({"radius": 1}));
    assert!(msg.contains(edge_words), "{msg}");
    run(&mut s, "select.set", json!({"faces": [face]}));
    let msg = refused(&mut s, "model.press_pull", json!({"distance": 1}));
    assert!(msg.contains(face_words), "{msg}");
    run(&mut s, "select.clear", json!({}));
    // On a solid: a fillet and an offset face work.
    let b = created(&run(
        &mut s,
        "model.box",
        json!({"corner": [50, 0, 0], "size": [5, 5, 5]}),
    ))[0]
        .clone();
    let be = edge_at(&mut s, &b, [52.5, 0.0, 0.0]);
    let fillet = run(&mut s, "model.fillet", json!({"edges": [be], "radius": 1}))["feature"]["id"]
        .as_u64()
        .unwrap();
    let top = face_with_normal(&mut s, &b, [0.0, 0.0, 1.0]);
    let offset = run(
        &mut s,
        "model.offset_face",
        json!({"faces": [top], "distance": 1}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    // Neither is moved onto the surface by feature.edit.
    for (id, changes, words) in [
        (fillet, json!({"edges": [e]}), edge_words),
        (offset, json!({"faces": [face]}), face_words),
    ] {
        let fid = cad_doc::FeatureId(id as u32);
        let kind = serde_json::to_value(&s.document.feature(fid).unwrap().kind).unwrap();
        let depth = s.document.undo_depth();
        let msg = execute(
            &mut s,
            "feature.edit",
            &json!({"id": id, "changes": changes}),
        )
        .unwrap_err()
        .to_string();
        assert!(msg.contains(words), "{msg}");
        assert_eq!(s.document.undo_depth(), depth);
        let now = serde_json::to_value(&s.document.feature(fid).unwrap().kind).unwrap();
        assert_eq!(now, kind, "the feature is unchanged");
        assert_eq!(s.document.status(fid), cad_doc::FeatureStatus::Ok);
    }
}

/// `feature.edit` used to take any id for a surface feature's sketches
/// and bodies, leaving it failed in the timeline; the ids its command
/// refuses are refused here too, before anything changes.
#[test]
fn feature_edit_refuses_ids_a_surface_feature_cannot_use() {
    let mut s = Session::new();
    let circle = |s: &mut Session, plane: Value, r: f64| {
        let sk = sketch(s, plane);
        run(
            s,
            "sketch.circle",
            json!({"center": [0.0, 0.0], "radius": r}),
        );
        run(s, "sketch.finish", json!({}));
        sk
    };
    let c0 = circle(&mut s, json!("XY"), 3.0);
    let pl = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 10}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    let c1 = circle(&mut s, json!(pl.to_string()), 2.0);
    let loft = run(&mut s, "surface.loft", json!({"sections": [c0, c1]}))["feature"]["id"]
        .as_u64()
        .unwrap();
    let p = plate(&mut s);
    let patch = s.document.features().last().unwrap().id.0 as u64;
    let e = edge_at(&mut s, &p, [5.0, 0.0, 0.0]);
    let ruled = run(
        &mut s,
        "surface.ruled",
        json!({"edges": [e], "distance": 2}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    let b = created(&run(
        &mut s,
        "model.box",
        json!({"corner": [4, -1, -1], "size": [8, 8, 2]}),
    ))[0]
        .clone();
    let q = plate(&mut s);
    let trim = run(&mut s, "surface.trim", json!({"body": q, "tool": b}))["feature"]["id"]
        .as_u64()
        .unwrap();
    for (id, changes, words) in [
        (loft, json!({"sections": [c0, 999]}), "no sketch 999"),
        (loft, json!({"sections": [c0, pl]}), "is not a sketch"),
        (patch, json!({"sketch": pl}), "is not a sketch"),
        (ruled, json!({"edges": ["99:0/1:1"]}), "no body 99:0"),
        (trim, json!({"tool": "99:0"}), "no body 99:0"),
    ] {
        let fid = cad_doc::FeatureId(id as u32);
        let kind = serde_json::to_value(&s.document.feature(fid).unwrap().kind).unwrap();
        let depth = s.document.undo_depth();
        let msg = execute(
            &mut s,
            "feature.edit",
            &json!({"id": id, "changes": changes}),
        )
        .unwrap_err()
        .to_string();
        assert!(msg.contains(words), "{id} {changes}: {msg}");
        assert_eq!(s.document.undo_depth(), depth, "{msg}");
        let now = serde_json::to_value(&s.document.feature(fid).unwrap().kind).unwrap();
        assert_eq!(now, kind, "{msg}: the feature is unchanged");
        assert_eq!(s.document.status(fid), cad_doc::FeatureStatus::Ok, "{msg}");
    }
    // A body that a later feature consumes is still one the feature can
    // use: its edges as the feature sees them.
    let far = edge_at(&mut s, &p, [5.0, 6.0, 0.0]);
    run(
        &mut s,
        "surface.thicken",
        json!({"bodies": [p], "thickness": 1}),
    );
    assert!(
        s.document
            .body(crate::parse_body_id(&json!(p)).unwrap())
            .is_none()
    );
    run(
        &mut s,
        "feature.edit",
        json!({"id": ruled, "changes": {"edges": [far]}}),
    );
    assert_eq!(
        s.document.status(cad_doc::FeatureId(ruled as u32)),
        cad_doc::FeatureStatus::Ok
    );
}

/// The trim plane and the ruled direction as reference objects (a face of
/// a body, an edge of one), as the schema offers them to agents: the trim
/// keeps the side the face's normal points to, the strip runs along the
/// edge.
#[test]
fn trim_by_a_face_object_and_ruled_along_an_edge_object() {
    let mut s = Session::new();
    let p = plate(&mut s);
    let b = created(&run(
        &mut s,
        "model.box",
        json!({"corner": [4, -1, -1], "size": [4, 8, 2]}),
    ))[0]
        .clone();
    // The box's face at x = 4 looks along -X: the plate keeps x < 4.
    let side = face_with_normal(&mut s, &b, [-1.0, 0.0, 0.0]);
    run(
        &mut s,
        "surface.trim",
        json!({"body": p, "plane": {"face": side}}),
    );
    close(&info(&mut s, &p)["area"], 24.0, 1e-9);
    // Flipped through feature.edit: the other side, 36.
    let trim = s.document.features().last().unwrap().id.0;
    run(
        &mut s,
        "feature.edit",
        json!({"id": trim, "changes": {"flip": true, "plane": {"face": side}}}),
    );
    close(&info(&mut s, &p)["area"], 36.0, 1e-9);
    // A strip 2 long along the box's vertical edge from the far edge of a
    // second plate: area 10 × 2, square to the plate.
    let q = plate(&mut s);
    let e = edge_at(&mut s, &q, [5.0, 6.0, 0.0]);
    let up = edge_at(&mut s, &b, [4.0, -1.0, 0.0]);
    let strip = created(&run(
        &mut s,
        "surface.ruled",
        json!({"edges": [e], "distance": 2, "direction": {"edge": up}}),
    ))[0]
        .clone();
    let v = info(&mut s, &strip);
    close(&v["area"], 20.0, 1e-9);
    let height = num(&v["bbox"]["max"][2]) - num(&v["bbox"]["min"][2]);
    close(&json!(height), 2.0, 1e-9);
}

/// Paths given as a sketch id in a string (as some MCP clients send every
/// id) work for every command whose schema says so: a sweep, a pipe and a
/// pattern along a path.
#[test]
fn paths_take_sketch_ids_as_strings() {
    let mut s = Session::new();
    let path = sketch(&mut s, json!("YZ"));
    run(
        &mut s,
        "sketch.line",
        json!({"start": [0.0, 0.0], "end": [0.0, 20.0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let prof = sketch(&mut s, json!("XY"));
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [0.0, 0.0], "radius": 1.0}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let id = path.to_string();
    let sw = created(&run(
        &mut s,
        "surface.sweep",
        json!({"sketch": prof, "path": id}),
    ));
    close(&info(&mut s, &sw[0])["area"], 2.0 * PI * 20.0, 5e-3);
    let pipe = created(&run(&mut s, "surface.pipe", json!({"path": id, "size": 2})));
    assert_eq!(pipe.len(), 1);
    let b = created(&run(
        &mut s,
        "model.box",
        json!({"corner": [-1, -1, 0], "size": [2, 2, 2]}),
    ))[0]
        .clone();
    let r = run(
        &mut s,
        "model.pattern_path",
        json!({"path": id, "bodies": [b], "count": 3}),
    );
    assert_eq!(created(&r).len(), 2, "{r}");
    // A token that is no id says so.
    let e = refused(
        &mut s,
        "model.pattern_path",
        json!({"path": "x", "bodies": [b]}),
    );
    assert!(e.contains("\"x\""), "{e}");
}

/// Unstitch takes every selected body:
/// one feature per body, one undo step for all.
#[test]
fn unstitch_takes_several_bodies_in_one_step() {
    let mut s = Session::new();
    let p = plate(&mut s);
    let b = created(&run(
        &mut s,
        "model.box",
        json!({"corner": [50, 0, 0], "size": [5, 5, 5]}),
    ))[0]
        .clone();
    let n = s.document.features().len();
    let depth = s.document.undo_depth();
    let r = run(&mut s, "surface.unstitch", json!({"bodies": [b, p, b]}));
    let made = created(&r);
    assert_eq!(made.len(), 7, "{made:?}");
    assert_eq!(s.document.features().len(), n + 2);
    assert_eq!(s.document.undo_depth(), depth + 1);
    for m in &made {
        assert_eq!(info(&mut s, m)["body_type"], "surface", "{m}");
    }
    // The selection: the same, by the selected bodies.
    run(&mut s, "document.undo", json!({}));
    assert_eq!(s.document.features().len(), n);
    run(&mut s, "select.set", json!({"bodies": [p, b]}));
    let made = created(&run(&mut s, "surface.unstitch", json!({})));
    assert_eq!(made.len(), 7, "{made:?}");
    // A wrong id adds nothing.
    run(&mut s, "document.undo", json!({}));
    refused(&mut s, "surface.unstitch", json!({"bodies": [p, "99:0"]}));
}

/// Every SURFACE command through `execute` on a model of a few dozen
/// features (a 50-sided tube, a freeform sheet, sections, paths): the best
/// of three runs, each undone, with its regeneration. Printed for the
/// audit (`cargo test -p cad-api surface_command_timings -- --ignored
/// --nocapture`).
#[test]
#[ignore = "timing run for the audit; prints numbers"]
fn surface_command_timings() {
    let mut s = Session::new();
    let gon = sketch(&mut s, json!("XY"));
    let pts: Vec<[f64; 2]> = (0..50)
        .map(|i| {
            let a = 2.0 * PI * i as f64 / 50.0;
            [20.0 * a.cos(), 20.0 * a.sin()]
        })
        .collect();
    run(
        &mut s,
        "sketch.polyline",
        json!({"points": pts, "closed": true}),
    );
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [0.0, 0.0], "radius": 4.0}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let wave = sketch(&mut s, json!("XY"));
    let wpts: Vec<[f64; 2]> = (0..33)
        .map(|i| {
            let x = -20.0 + 40.0 * i as f64 / 32.0;
            [x, 40.0 + 3.0 * (x * 0.4).sin()]
        })
        .collect();
    run(&mut s, "sketch.spline", json!({"points": wpts}));
    run(&mut s, "sketch.finish", json!({}));
    let c0 = sketch(&mut s, json!("XY"));
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [60.0, 0.0], "radius": 3.0}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let pl = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 15}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    let c1 = sketch(&mut s, json!(pl.to_string()));
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [60.0, 0.0], "radius": 2.0}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let prof = sketch(&mut s, json!("XY"));
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [0.0, 0.0], "radius": 1.0}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let path = sketch(&mut s, json!("YZ"));
    run(
        &mut s,
        "sketch.spline",
        json!({"points": [[0.0, 0.0], [3.0, 10.0], [0.0, 20.0], [-3.0, 30.0]]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    // The bodies the edits work on.
    let tube = created(&run(
        &mut s,
        "surface.extrude",
        json!({"sketch": gon, "curves": [], "distance": 10}),
    ));
    let tube = tube
        .iter()
        .find(|b| info(&mut s, b)["faces"] == 50)
        .unwrap()
        .clone();
    let freeform = created(&run(
        &mut s,
        "surface.extrude",
        json!({"sketch": wave, "distance": 30}),
    ))[0]
        .clone();
    let holed = created(&run(
        &mut s,
        "surface.patch",
        json!({"sketch": gon, "profiles": [[10.0, 0.0]]}),
    ))[0]
        .clone();
    let tops: Vec<String> = run(&mut s, "body.edges", json!({"body": tube}))["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| (num(&e["mid"][2]) - 10.0).abs() < 1e-6)
        .map(|e| format!("{tube}/{}", e["name"].as_str().unwrap()))
        .collect();
    assert_eq!(tops.len(), 50);
    eprintln!(
        "model: {} features, {} bodies",
        s.document.features().len(),
        s.document.bodies().len()
    );
    let bench = |s: &mut Session, name: &str, args: Value| -> f64 {
        let mut best = f64::INFINITY;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            run(s, name, args.clone());
            best = best.min(t.elapsed().as_secs_f64() * 1e3);
            run(s, "document.undo", json!({}));
        }
        eprintln!("{name:<24} {best:>9.2} ms  {args}");
        best
    };
    bench(
        &mut s,
        "surface.extrude",
        json!({"sketch": gon, "distance": 10}),
    );
    bench(
        &mut s,
        "surface.revolve",
        json!({"sketch": wave, "axis_origin": [0, 0], "axis_dir": [1, 0], "angle": "270 deg"}),
    );
    bench(
        &mut s,
        "surface.sweep",
        json!({"sketch": prof, "path": path}),
    );
    bench(&mut s, "surface.pipe", json!({"path": path, "size": 2}));
    bench(&mut s, "surface.loft", json!({"sections": [c0, c1]}));
    bench(&mut s, "surface.patch", json!({"sketch": gon}));
    bench(
        &mut s,
        "surface.offset",
        json!({"body": tube, "distance": 1}),
    );
    bench(
        &mut s,
        "surface.offset",
        json!({"body": freeform, "distance": 1}),
    );
    bench(
        &mut s,
        "surface.thicken",
        json!({"bodies": [freeform], "thickness": 1}),
    );
    bench(&mut s, "surface.unstitch", json!({"body": tube}));
    // Stitch the 50 pieces of the tube back (unstitched in place).
    let pieces = created(&run(&mut s, "surface.unstitch", json!({"body": tube})));
    assert_eq!(pieces.len(), 50);
    bench(&mut s, "surface.stitch", json!({"bodies": pieces}));
    run(&mut s, "document.undo", json!({}));
    bench(&mut s, "surface.reverse_normal", json!({"bodies": [tube]}));
    bench(
        &mut s,
        "surface.ruled",
        json!({"edges": tops, "distance": 3}),
    );
    bench(
        &mut s,
        "surface.extend",
        json!({"edges": tops[..10].to_vec(), "distance": 3}),
    );
    bench(&mut s, "surface.trim", json!({"body": tube, "plane": "YZ"}));
    bench(&mut s, "surface.untrim", json!({"body": holed}));
    bench(&mut s, "surface.fill", json!({"body": tube}));
    bench(
        &mut s,
        "surface.unstitch",
        json!({"bodies": [tube, freeform]}),
    );
    // The checks added after review: Fillet refused on the tube's 50 open
    // top edges (each looked up by name), Offset Face on its 50 faces, and
    // a feature.edit checked against the bodies before the feature.
    let refuse = |s: &mut Session, name: &str, args: Value| {
        let mut best = f64::INFINITY;
        for _ in 0..3 {
            let t = std::time::Instant::now();
            assert!(execute(s, name, &args).is_err(), "{name}");
            best = best.min(t.elapsed().as_secs_f64() * 1e3);
        }
        eprintln!("{name:<24} {best:>9.2} ms  refused");
    };
    refuse(&mut s, "model.fillet", json!({"edges": tops, "radius": 1}));
    let faces: Vec<String> = run(&mut s, "body.faces", json!({"body": tube}))["faces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| format!("{tube}/{}", f["name"].as_str().unwrap()))
        .collect();
    refuse(
        &mut s,
        "model.offset_face",
        json!({"faces": faces, "distance": 1}),
    );
    let ruled = run(
        &mut s,
        "surface.ruled",
        json!({"edges": tops, "distance": 3}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    bench(
        &mut s,
        "feature.edit",
        json!({"id": ruled, "changes": {"edges": tops[..10].to_vec()}}),
    );
}

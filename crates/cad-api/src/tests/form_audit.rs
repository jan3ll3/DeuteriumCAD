//! Audit of the FORM commands (docs/audits/audit-form.md): valid and
//! invalid inputs, expressions with units, symmetry, the timeline (undo,
//! redo, save and reopen, rollback, editing an earlier form) and the bugs
//! the audit fixed.

use super::run;
use crate::{Context, Session, execute, matching_commands};
use serde_json::{Value, json};

fn info(s: &mut Session) -> Value {
    run(s, "form.info", json!({}))["bodies"].clone()
}

fn last(s: &mut Session) -> Value {
    let b = info(s);
    b[b.as_array().unwrap().len() - 1].clone()
}

fn body_of(r: &Value) -> String {
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

fn props(s: &mut Session, body: &str) -> Value {
    let v = run(s, "body.info", json!({"body": body}));
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v
}

fn err(s: &mut Session, name: &str, args: Value) -> String {
    match execute(s, name, &args) {
        Ok(v) => panic!("{name} {args} should fail, gave {v}"),
        Err(e) => e.to_string(),
    }
}

fn pos(cage: &Value, v: usize) -> [f64; 3] {
    [0, 1, 2].map(|k| cage["vertices"][v][k].as_f64().unwrap())
}

fn nverts(cage: &Value) -> usize {
    cage["vertices"].as_array().unwrap().len()
}

fn nfaces(cage: &Value) -> usize {
    cage["faces"].as_array().unwrap().len()
}

/// A `form.info` body as a kernel cage.
fn to_cage(c: &Value) -> cad_subd::Cage {
    cad_subd::Cage {
        positions: (0..nverts(c))
            .map(|v| cad_math::Point3::from_array(pos(c, v)))
            .collect(),
        quads: serde_json::from_value(c["faces"].clone()).unwrap(),
        creases: serde_json::from_value(c["creases"].clone()).unwrap(),
        corners: serde_json::from_value(c["corners"].clone()).unwrap(),
    }
}

#[test]
fn shapes_take_expressions_with_units_and_refuse_bad_sizes() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "15 mm"}),
    );
    // 2 cm by 2·w: a 20 × 30 sheet.
    let r = run(
        &mut s,
        "form.plane",
        json!({"length": "2 cm", "width": "2*w", "faces_x": 2, "faces_y": 3}),
    );
    let b = body_of(&r);
    let area = props(&mut s, &b)["area"].as_f64().unwrap();
    assert!((area - 600.0).abs() < 1e-6, "{area}");
    let r = run(
        &mut s,
        "form.cylinder",
        json!({"diameter": "0.5 in", "height": 10}),
    );
    let cage = last(&mut s);
    assert_eq!(r["feature"]["name"], "Form1");
    // Its surface at radius 6.35 (half of 0.5 in) at every cage vertex,
    // the ends included (open cylinder), and the body valid.
    let _ = props(&mut s, &body_of(&r));
    let lim = cad_subd::form::limit_points(&to_cage(&cage)).unwrap();
    assert_eq!(lim.len(), nverts(&cage));
    for p in &lim {
        let r = (p.x * p.x + p.y * p.y).sqrt();
        assert!((r - 6.35).abs() < 1e-6, "radius {r} at {p}");
    }
    for (name, args, want) in [
        ("form.box", json!({"size": [10, -2, 4]}), "positive"),
        ("form.box", json!({"size": [10, 0, 4]}), "positive"),
        ("form.plane", json!({"length": "0"}), "positive"),
        ("form.cylinder", json!({"diameter": "90 deg"}), "angle"),
        ("form.sphere", json!({"diameter": -4}), "positive"),
        (
            "form.torus",
            json!({"major_diameter": 10, "minor_diameter": 12}),
            "thinner",
        ),
        ("form.box", json!({"faces_x": 1000}), "at most 500"),
        ("form.box", json!({"symmetry": "diagonal"}), "symmetry"),
        ("form.quadball", json!({"diameter": "nope"}), "nope"),
        (
            "form.face",
            json!({"points": [[0, 0, 0], [0, 0, 0], [1, 1, 0], [0, 1, 0]]}),
            "apart",
        ),
    ] {
        let e = err(&mut s, name, args.clone());
        assert!(e.contains(want), "{name} {args}: {e}");
    }
    // Refused shapes leave nothing behind.
    assert_eq!(info(&mut s).as_array().unwrap().len(), 2);
}

#[test]
fn a_shape_goes_into_the_given_form_and_a_bad_form_is_refused() {
    let mut s = Session::new();
    let r = run(&mut s, "form.box", json!({}));
    let f1 = r["feature"]["id"].as_u64().unwrap();
    let r = run(&mut s, "form.sphere", json!({"new": true}));
    let f2 = r["feature"]["id"].as_u64().unwrap();
    assert_eq!(r["feature"]["name"], "Form2");
    // Into Form1 by id, though Form2 is the last.
    let r = run(
        &mut s,
        "form.torus",
        json!({"form": f1, "center": [60, 0, 0]}),
    );
    assert_eq!(r["feature"]["id"].as_u64(), Some(f1));
    let n1 = run(&mut s, "form.info", json!({"form": f1}))["bodies"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(n1, 2);
    // A form id that is not a form is an error, not a new Form feature.
    let features = s.document.features().len();
    let e = err(&mut s, "form.box", json!({"form": 999}));
    assert!(e.contains("not a form"), "{e}");
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(&mut s, "sketch.finish", json!({}));
    let e = err(&mut s, "form.plane", json!({"form": sk}));
    assert!(e.contains("not a form"), "{e}");
    assert_eq!(s.document.features().len(), features + 1);
    let _ = f2;
}

#[test]
fn picks_out_of_range_are_refused_not_a_crash() {
    let mut s = Session::new();
    run(&mut s, "form.box", json!({}));
    for (name, args, want) in [
        (
            "form.edit",
            json!({"vertices": [9999], "translate": [1, 0, 0]}),
            "26 vertices",
        ),
        (
            "form.flatten",
            json!({"vertices": [0, 1, 4000]}),
            "26 vertices",
        ),
        ("form.interpolate", json!({"vertices": [77]}), "26 vertices"),
        (
            "form.edit",
            json!({"faces": [24], "extrude": 2}),
            "24 faces",
        ),
        ("form.crease", json!({"edges": [[0, 25]]}), "not an edge"),
        (
            "form.edit",
            json!({"edges": [[0, 1, 2]], "translate": [1, 0, 0]}),
            "[a, b]",
        ),
        ("form.weld", json!({"vertices": [0, 1, 2]}), "pairs"),
        ("form.edit", json!({"faces": [0], "extrude": 0}), "zero"),
        (
            "form.edit",
            json!({"vertices": [0], "scale": -1}),
            "positive",
        ),
        (
            "form.edit",
            json!({"vertices": [0], "rotate": 30, "rotate_axis": [0, 0, 0]}),
            "zero",
        ),
        ("form.thicken", json!({}), "closed"),
        ("form.circular_internal", json!({"axis": [0, 0, 0]}), "zero"),
        ("form.circular_internal", json!({"count": 200}), "2 to 64"),
        (
            "form.subdivide",
            json!({"mode": "loose"}),
            "exact or simple",
        ),
        ("form.subdivide", json!({"levels": 9}), "1 to 4"),
        (
            "form.interpolate",
            json!({"mode": "sideways"}),
            "surface_to_points",
        ),
        (
            "form.pull",
            json!({"vertices": [0], "target": ["1:0"], "pull_type": "x"}),
            "pull_type",
        ),
        ("form.edit", json!({"body": 3, "vertices": [0]}), "bodies"),
        ("form.erase_fill", json!({}), "select"),
        ("form.delete", json!({}), "select"),
    ] {
        let depth = s.document.undo_depth();
        let e = err(&mut s, name, args.clone());
        assert!(e.contains(want), "{name} {args}: {e}");
        assert_eq!(s.document.undo_depth(), depth, "{name} left an undo step");
    }
    // Without rotate_axis a turn is about z.
    let cage = last(&mut s);
    let top: Vec<u64> = (0..nverts(&cage))
        .filter(|v| pos(&cage, *v)[2] > 9.0)
        .map(|v| v as u64)
        .collect();
    run(&mut s, "form.edit", json!({"vertices": top, "rotate": 90}));
    let after = last(&mut s);
    for v in &top {
        let (a, b) = (pos(&cage, *v as usize), pos(&after, *v as usize));
        assert!(
            (a[2] - b[2]).abs() < 1e-9
                && (a[0] * a[0] + a[1] * a[1] - b[0] * b[0] - b[1] * b[1]).abs() < 1e-6
        );
    }
}

#[test]
fn symmetry_at_creation_mirrors_later_edits() {
    let mut s = Session::new();
    run(
        &mut s,
        "form.box",
        json!({"size": [20, 10, 10], "symmetry": "length", "center": [5, 0, 0]}),
    );
    let cage = last(&mut s);
    assert!(cage["symmetry"]["Mirror"].is_object(), "{cage}");
    // The plane through the box's middle across x (x = 5).
    assert!((cage["symmetry"]["Mirror"]["origin"][0].as_f64().unwrap() - 5.0).abs() < 1e-9);
    let v = (0..nverts(&cage))
        .find(|v| pos(&cage, *v) == [15.0, 5.0, 5.0])
        .unwrap();
    let partner = (0..nverts(&cage))
        .find(|v| pos(&cage, *v) == [-5.0, 5.0, 5.0])
        .unwrap();
    run(
        &mut s,
        "form.edit",
        json!({"vertices": [v], "translate": [2, 0, 1]}),
    );
    let after = last(&mut s);
    let p = pos(&after, partner);
    assert!(
        (p[0] + 7.0).abs() < 1e-9 && (p[2] - 6.0).abs() < 1e-9,
        "{p:?}"
    );
}

#[test]
fn exact_subdivide_keeps_the_shape_and_simple_does_not() {
    let mut s = Session::new();
    let r = run(&mut s, "form.box", json!({"size": [20, 20, 20]}));
    let b = body_of(&r);
    let v0 = props(&mut s, &b)["volume"].as_f64().unwrap();
    run(&mut s, "form.subdivide", json!({}));
    let c = last(&mut s);
    assert_eq!(nfaces(&c), 96);
    let v1 = props(&mut s, &b)["volume"].as_f64().unwrap();
    assert!((v1 - v0).abs() / v0 < 1e-2, "{v0} vs {v1}");
    run(&mut s, "document.undo", json!({}));
    run(&mut s, "form.subdivide", json!({"mode": "simple"}));
    let v2 = props(&mut s, &b)["volume"].as_f64().unwrap();
    assert!(
        v2 > v0 * 1.05,
        "simple keeps the cage, the surface grows: {v0} vs {v2}"
    );
    run(&mut s, "document.undo", json!({}));
    run(&mut s, "form.subdivide", json!({"levels": 2}));
    assert_eq!(nfaces(&last(&mut s)), 24 * 16);
    // Too big is refused before it is built: 2400 faces, three levels.
    run(
        &mut s,
        "form.box",
        json!({"faces_x": 20, "faces_y": 20, "faces_z": 20, "new": true}),
    );
    let depth = s.document.undo_depth();
    let e = err(&mut s, "form.subdivide", json!({"levels": 3}));
    assert!(e.contains("153600 faces"), "{e}");
    let e = err(
        &mut s,
        "form.subdivide",
        json!({"levels": 3, "mode": "simple"}),
    );
    assert!(e.contains("most"), "{e}");
    assert_eq!(s.document.undo_depth(), depth);
}

#[test]
fn erase_and_fill_on_an_open_form_fills_its_own_hole() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "form.cylinder",
        json!({"diameter": 10, "height": 20, "faces_height": 4}),
    );
    let b = body_of(&r);
    let cage = last(&mut s);
    let wall = (0..nverts(&cage))
        .find(|v| (pos(&cage, *v)[2] - 10.0).abs() < 1e-9)
        .unwrap();
    run(&mut s, "form.erase_fill", json!({"vertices": [wall]}));
    let after = last(&mut s);
    // Both ends still open, the wall whole: 8 + 8 open edges.
    assert_eq!(after["open_edges"].as_array().unwrap().len(), 16, "{after}");
    assert_eq!(nfaces(&after), nfaces(&cage));
    assert_eq!(props(&mut s, &b)["body_type"], "surface");
    let open = after["open_edges"][0][0].as_u64().unwrap();
    let e = err(&mut s, "form.erase_fill", json!({"vertices": [open]}));
    assert!(e.contains("open edge"), "{e}");
}

#[test]
fn a_pipe_over_the_top_does_not_twist_and_a_sweep_turns() {
    let mut s = Session::new();
    // A half circle in a vertical plane: its tangent turns through
    // vertical half way.
    let sk = run(&mut s, "sketch.create", json!({"plane": "ZX"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.arc",
        json!({"start": [-20, 0], "mid": [0, 20], "end": [20, 0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(
        &mut s,
        "form.pipe",
        json!({"sketch": sk, "diameter": 4, "faces": 16, "faces_around": 8}),
    );
    let b = body_of(&r);
    let area = props(&mut s, &b)["area"].as_f64().unwrap();
    let want = 2.0 * std::f64::consts::PI * 2.0 * std::f64::consts::PI * 20.0;
    assert!((area - want).abs() / want < 0.1, "{area} vs {want}");
    // Ring after ring, each vertex steps along the path (a twisted ring
    // would jump across the tube).
    let cage = last(&mut s);
    let seg = std::f64::consts::PI * 20.0 / 16.0;
    for i in 0..16 {
        for j in 0..8 {
            let (a, b) = (pos(&cage, i * 8 + j), pos(&cage, (i + 1) * 8 + j));
            let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
            assert!(d < 1.25 * seg, "ring {i} vertex {j}: {d} vs {seg}");
        }
    }
    // A sweep of a short line along a quarter circle in the XY plane.
    let path = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.arc",
        json!({"mode": "center_point", "center": [0, 20], "start": [0, 0], "end": [20, 20]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let prof = run(&mut s, "sketch.create", json!({"plane": "YZ"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.line",
        json!({"start": [-2, 0], "end": [2, 0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(
        &mut s,
        "form.sweep",
        json!({"sketch": prof, "path": path, "faces": 2, "faces_along": 8, "new": true}),
    );
    let b = body_of(&r);
    let v = props(&mut s, &b);
    assert_eq!(v["body_type"], "surface");
    // The last row lies across the path's end (20, 20): along x there.
    let cage = last(&mut s);
    let n = nverts(&cage);
    let ends: Vec<[f64; 3]> = (n - 3..n).map(|v| pos(&cage, v)).collect();
    for p in &ends {
        assert!((p[1] - 20.0).abs() < 0.05, "{ends:?}");
    }
    let e = err(&mut s, "form.sweep", json!({"sketch": prof, "path": prof}));
    assert!(e.contains("own"), "{e}");
}

#[test]
fn a_half_circle_revolved_about_its_ends_is_a_closed_ball() {
    let mut s = Session::new();
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.arc",
        json!({"start": [0, -10], "mid": [10, 0], "end": [0, 10]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = run(&mut s, "form.revolve", json!({"sketch": sk, "faces": 8}));
    let b = body_of(&r);
    let v = props(&mut s, &b);
    assert_eq!(v["body_type"], "solid", "{v}");
    let vol = v["volume"].as_f64().unwrap();
    assert!(vol > 0.7 * 4188.79 && vol < 4188.8, "{vol}");
    let e = err(&mut s, "form.revolve", json!({"sketch": sk, "angle": 90}));
    assert!(e.contains("partial"), "{e}");
}

#[test]
fn every_form_command_is_one_undo_step_and_survives_save_and_reopen() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "form.box",
        json!({"size": [20, 20, 20], "faces_x": 2}),
    );
    let b = body_of(&r);
    let cage = last(&mut s);
    let top: Vec<u64> = (0..nverts(&cage))
        .filter(|v| pos(&cage, *v)[2] > 9.0)
        .map(|v| v as u64)
        .collect();
    // Each step's edge: the first edge of the first face as the cage is
    // when it runs.
    let edge = "EDGE";
    let steps: Vec<(&str, Value)> = vec![
        (
            "form.edit",
            json!({"vertices": top, "translate": [0, 0, 4]}),
        ),
        ("form.crease", json!({"edges": edge})),
        ("form.uncrease", json!({"edges": edge})),
        (
            "form.insert_edge",
            json!({"edges": edge, "position": 0.3, "other_side": true}),
        ),
        ("form.insert_point", json!({"edges": edge})),
        ("form.freeze", json!({"vertices": [0]})),
        ("form.unfreeze", json!({"vertices": [0]})),
        ("form.bevel", json!({"edges": edge})),
        ("form.slide", json!({"edges": edge, "amount": 0.2})),
        ("form.mirror_internal", json!({"plane": "YZ"})),
        ("form.clear_symmetry", json!({})),
        ("form.circular_internal", json!({"count": 4})),
        ("form.isolate_symmetry", json!({})),
        ("form.make_uniform", json!({"iterations": 2})),
        ("form.interpolate", json!({"mode": "points_to_surface"})),
        ("form.interpolate", json!({})),
        ("form.repair", json!({})),
        ("form.subdivide", json!({})),
    ];
    for (name, args) in &steps {
        let mut args = args.clone();
        if args["edges"] == edge {
            let c = last(&mut s);
            let f0 = c["faces"][0].clone();
            args["edges"] = json!([[f0[0], f0[1]]]);
        }
        let args = &args;
        let depth = s.document.undo_depth();
        let before = last(&mut s);
        let r = execute(&mut s, name, args).unwrap_or_else(|e| panic!("{name} {args}: {e}"));
        assert_eq!(s.document.undo_depth(), depth + 1, "{name}: {r}");
        let _ = props(&mut s, &b);
        // Undo takes it back, redo brings it again.
        run(&mut s, "document.undo", json!({}));
        assert_eq!(last(&mut s), before, "{name} undo");
        run(&mut s, "document.redo", json!({}));
    }
    let v_end = props(&mut s, &b)["volume"].as_f64().unwrap();
    let cage_end = last(&mut s);
    // Save and reopen: the same cage and the same volume.
    let dir = std::env::temp_dir().join(format!("deuteriumcad-form-audit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("form.cadt");
    run(
        &mut s,
        "document.save",
        json!({"path": path.to_string_lossy()}),
    );
    let mut t = Session::new();
    run(
        &mut t,
        "document.open",
        json!({"path": path.to_string_lossy()}),
    );
    assert_eq!(last(&mut t), cage_end);
    let v = props(&mut t, &b)["volume"].as_f64().unwrap();
    assert!((v - v_end).abs() < 1e-6 * v_end, "{v} vs {v_end}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_earlier_form_edited_later_in_the_timeline_regenerates_what_follows() {
    let mut s = Session::new();
    let r = run(&mut s, "form.box", json!({"size": [20, 20, 20]}));
    let form = r["feature"]["id"].as_u64().unwrap();
    let b = body_of(&r);
    // A move after it, and an unrelated box.
    run(
        &mut s,
        "model.move",
        json!({"bodies": [b], "translation": [50, 0, 0]}),
    );
    run(
        &mut s,
        "model.box",
        json!({"corner": [0, 40, 0], "size": [5, 5, 5]}),
    );
    // A second Form feature after them.
    let later = run(
        &mut s,
        "form.sphere",
        json!({"new": true, "center": [0, -60, 0]}),
    );
    let later_body = body_of(&later);
    let later_volume = props(&mut s, &later_body)["volume"].as_f64().unwrap();
    let v0 = props(&mut s, &b)["volume"].as_f64().unwrap();
    let cage = run(&mut s, "form.info", json!({"form": form}))["bodies"][0].clone();
    let top: Vec<u64> = (0..nverts(&cage))
        .filter(|v| pos(&cage, *v)[2] > 9.0)
        .map(|v| v as u64)
        .collect();
    let r = run(
        &mut s,
        "form.edit",
        json!({"form": form, "vertices": top, "translate": [0, 0, 10]}),
    );
    // The form and the move are evaluated again, the box and the later
    // form are reused.
    assert_eq!(r["regeneration"]["evaluated"], 2, "{r}");
    assert_eq!(r["regeneration"]["reused"], 2, "{r}");
    let v = props(&mut s, &later_body)["volume"].as_f64().unwrap();
    assert!((v - later_volume).abs() < 1e-9 * later_volume);
    // An edit of the later form evaluates it alone.
    let r = run(
        &mut s,
        "form.edit",
        json!({"vertices": [0], "translate": [0, 0, 1]}),
    );
    assert_eq!(r["feature"]["id"], later["feature"]["id"]);
    assert_eq!(r["regeneration"]["evaluated"], 1, "{r}");
    assert_eq!(r["regeneration"]["reused"], 3, "{r}");
    run(&mut s, "document.undo", json!({}));
    let v1 = props(&mut s, &b)["volume"].as_f64().unwrap();
    assert!(v1 > v0 * 1.3);
    let bb = run(&mut s, "body.info", json!({"body": b}));
    let min_x = bb["bbox"]["min"][0].as_f64().unwrap_or(40.0);
    assert!(min_x > 30.0, "the moved body stays moved: {bb}");
    // Rolled back before the form: no body; forward again: back.
    run(&mut s, "document.rollback", json!({"count": 0}));
    assert!(
        s.document
            .body(crate::parse_body_id(&json!(b)).unwrap())
            .is_none()
    );
    run(&mut s, "document.rollback", json!({}));
    assert!((props(&mut s, &b)["volume"].as_f64().unwrap() - v1).abs() < 1e-6);
    // Behind the freeze bar a form refuses edits.
    run(&mut s, "timeline.freeze", json!({"count": 1}));
    let e = err(
        &mut s,
        "form.edit",
        json!({"form": form, "vertices": [0], "translate": [1, 0, 0]}),
    );
    assert!(e.contains("frozen"), "{e}");
    let e = err(&mut s, "form.sphere", json!({"form": form}));
    assert!(e.contains("frozen"), "{e}");
    // With every form behind the bar, a shape with no 'form' starts a
    // Form feature of its own (the default form cannot take it).
    run(&mut s, "timeline.freeze", json!({"count": 4}));
    let forms = |s: &Session| {
        s.document
            .features()
            .iter()
            .filter(|f| matches!(f.kind, cad_doc::FeatureKind::Form(_)))
            .count()
    };
    let n = forms(&s);
    let r = run(&mut s, "form.box", json!({"center": [0, 0, 80]}));
    assert_eq!(forms(&s), n + 1, "{r}");
    assert_eq!(r["feature"]["name"], "Form3");
}

#[test]
fn pull_interpolate_weld_and_convert() {
    let mut s = Session::new();
    // A target slab above a plane form.
    run(
        &mut s,
        "model.box",
        json!({"corner": [-20, -20, 5], "size": [40, 40, 2]}),
    );
    let target = s
        .document
        .bodies()
        .keys()
        .next()
        .map(|b| crate::body_id_to_string(*b))
        .unwrap();
    let r = run(
        &mut s,
        "form.plane",
        json!({"length": 20, "width": 20, "faces_x": 4, "faces_y": 4}),
    );
    let b = body_of(&r);
    let cage = last(&mut s);
    let inner: Vec<u64> = (0..nverts(&cage))
        .filter(|v| {
            let p = pos(&cage, *v);
            p[0].abs() < 9.0 && p[1].abs() < 9.0
        })
        .map(|v| v as u64)
        .collect();
    assert_eq!(inner.len(), 9);
    let r = run(
        &mut s,
        "form.pull",
        json!({"vertices": inner, "target": [target]}),
    );
    assert_eq!(r["note"], "9 vertices moved");
    let c = last(&mut s);
    for v in &inner {
        assert!((pos(&c, *v as usize)[2] - 5.0).abs() < 1e-9);
    }
    run(&mut s, "document.undo", json!({}));
    // Surface points: the surface (not the cage) touches the slab.
    run(
        &mut s,
        "form.pull",
        json!({"vertices": inner, "target": [target], "pull_type": "surface_points"}),
    );
    let c = last(&mut s);
    let top = (0..nverts(&c))
        .map(|v| pos(&c, v)[2])
        .fold(f64::MIN, f64::max);
    assert!(
        top > 5.0,
        "the cage goes past the slab so its surface meets it: {top}"
    );
    let _ = props(&mut s, &b);
    // The surface (the cage's limit) is on the slab at those vertices.
    let cage = cad_subd::Cage {
        positions: (0..nverts(&c))
            .map(|v| cad_math::Point3::from_array(pos(&c, v)))
            .collect(),
        quads: serde_json::from_value(c["faces"].clone()).unwrap(),
        creases: vec![],
        corners: vec![],
    };
    let lim = cad_subd::form::limit_points(&cage).unwrap();
    for v in &inner {
        assert!(
            (lim[*v as usize].z - 5.0).abs() < 1e-5,
            "{}",
            lim[*v as usize]
        );
    }
    // Weld the first vertex onto the second: the end face of a strip of
    // three collapses, the second vertex stays where it was.
    run(
        &mut s,
        "form.plane",
        json!({"length": 30, "width": 10, "faces_x": 3, "faces_y": 1, "new": true}),
    );
    let c = last(&mut s);
    let to = pos(&c, 1);
    run(
        &mut s,
        "form.weld",
        json!({"vertices": [0, 1], "mode": "to_second"}),
    );
    let c = last(&mut s);
    assert_eq!(nfaces(&c), 2);
    assert!((0..nverts(&c)).any(|v| pos(&c, v) == to));
    // Form → Base Feature.
    let r = run(&mut s, "form.convert", json!({}));
    assert!(r["feature"].is_object(), "{r}");
}

#[test]
fn typed_form_values_follow_the_document_units() {
    let mut s = Session::new();
    run(
        &mut s,
        "document.set_settings",
        json!({"settings": {"length_unit": "in"}}),
    );
    // "2" typed in an inch document is 50.8 mm; counts stay counts.
    let r = run(
        &mut s,
        "form.plane",
        json!({"length": "2", "width": "1 in", "faces_x": "2", "faces_y": "1"}),
    );
    let b = body_of(&r);
    let area = props(&mut s, &b)["area"].as_f64().unwrap();
    assert!((area - 50.8 * 25.4).abs() < 1e-6, "{area}");
    run(&mut s, "form.subdivide", json!({"levels": "2"}));
    assert_eq!(nfaces(&last(&mut s)), 2 * 16);
    // Face's corners and a move typed with units.
    run(
        &mut s,
        "form.face",
        json!({"points": [["0", "0", "1"], ["1", "0", "1"], ["1", "1", "1"], ["0", "1 in", "1"]], "new": true}),
    );
    let c = last(&mut s);
    assert!((pos(&c, 2)[0] - 25.4).abs() < 1e-9, "{c}");
    run(
        &mut s,
        "form.edit",
        json!({"vertices": [0], "translate": ["0", "0", "10 mm"]}),
    );
    assert!((pos(&last(&mut s), 0)[2] - 35.4).abs() < 1e-9);
}

#[test]
fn the_form_tools_are_listed_when_there_is_a_form() {
    let mut s = Session::new();
    let names = |s: &Session| -> Vec<&'static str> {
        matching_commands("", &s.contexts())
            .iter()
            .map(|m| m.spec.name)
            .collect()
    };
    let before = names(&s);
    assert!(before.contains(&"form.box"));
    assert!(!before.contains(&"form.insert_edge"));
    run(&mut s, "form.box", json!({}));
    assert!(s.contexts().contains(&Context::Form));
    let after = names(&s);
    for n in [
        "form.edit",
        "form.insert_edge",
        "form.subdivide",
        "form.display_mode",
    ] {
        assert!(after.contains(&n), "{n}");
    }
    // Not while a sketch is edited.
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    assert!(!s.contexts().contains(&Context::Form));
    assert!(!names(&s).contains(&"form.box"));
    // Display settings: checked, then left to the application.
    run(&mut s, "sketch.finish", json!({}));
    let r = run(&mut s, "form.display_mode", json!({"mode": "Box"}));
    assert_eq!(r["mode"], "box");
    let e = err(&mut s, "form.display_mode", json!({"mode": "sparkly"}));
    assert!(e.contains("box, frame or smooth"), "{e}");
}

/// The timeline as it stands: every feature and what it holds.
fn timeline(s: &Session) -> Vec<String> {
    s.document
        .features()
        .iter()
        .map(|f| format!("{} {:?}", f.name, f.kind))
        .collect()
}

/// Every B-rep body of the document is valid.
fn all_valid(s: &Session, what: &str) {
    for (id, b) in s.document.bodies() {
        if b.is_mesh() {
            continue;
        }
        let issues = cad_brep::validate::validate(b);
        assert!(issues.is_empty(), "{what}: body {id:?}: {issues:?}");
    }
}

/// Runs a command that must change the model in one undo step; undo puts
/// the timeline back as it was, redo brings the change again (and keeps
/// it), every body stays valid.
fn one_step(s: &mut Session, name: &str, args: Value) -> Value {
    let depth = s.document.undo_depth();
    let before = timeline(s);
    let r = execute(s, name, &args).unwrap_or_else(|e| panic!("{name} {args}: {e}"));
    assert_eq!(s.document.undo_depth(), depth + 1, "{name}: {r}");
    let after = timeline(s);
    assert_ne!(after, before, "{name} {args} changed nothing");
    all_valid(s, name);
    run(s, "document.undo", json!({}));
    assert_eq!(timeline(s), before, "{name}: undo");
    run(s, "document.redo", json!({}));
    assert_eq!(timeline(s), after, "{name}: redo");
    all_valid(s, name);
    r
}

fn id_of(r: &Value) -> u64 {
    r["feature"]["id"].as_u64().unwrap()
}

fn info_of(s: &mut Session, form: u64) -> Value {
    run(s, "form.info", json!({"form": form}))["bodies"][0].clone()
}

/// The vertex of form `form` at `p`.
fn vertex(s: &mut Session, form: u64, p: [f64; 3]) -> u64 {
    let c = info_of(s, form);
    (0..nverts(&c))
        .find(|v| (0..3).all(|k| (pos(&c, *v)[k] - p[k]).abs() < 1e-9))
        .unwrap_or_else(|| panic!("no vertex at {p:?}")) as u64
}

#[test]
fn every_create_and_edit_command_is_one_undo_step_and_survives_save_and_reopen() {
    let mut s = Session::new();
    // Sketches for the curve tools.
    let sketch = |s: &mut Session, plane: Value, lines: &[[[f64; 2]; 2]]| {
        let id = run(s, "sketch.create", json!({"plane": plane}))["sketch"].clone();
        for [a, b] in lines {
            run(s, "sketch.line", json!({"start": a, "end": b}));
        }
        run(s, "sketch.finish", json!({}));
        id
    };
    let sk = sketch(
        &mut s,
        json!("XY"),
        &[[[0.0, 0.0], [20.0, 0.0]], [[20.0, 0.0], [20.0, 10.0]]],
    );
    let rv = sketch(&mut s, json!("XY"), &[[[10.0, 0.0], [10.0, 10.0]]]);
    let path = sketch(&mut s, json!("YZ"), &[[[0.0, 0.0], [0.0, 30.0]]]);
    let top = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 15}),
    )["feature"]["id"]
        .clone();
    let sk2 = sketch(
        &mut s,
        top,
        &[[[0.0, 0.0], [20.0, 5.0]], [[20.0, 5.0], [25.0, 10.0]]],
    );
    // CREATE: each shape a Form feature of its own (the first), then into
    // the form being edited.
    for (name, args) in [
        ("form.box", json!({"size": [20, 20, 20]})),
        ("form.plane", json!({"center": [0, 0, 40]})),
        (
            "form.cylinder",
            json!({"capped": true, "center": [40, 0, 0]}),
        ),
        ("form.sphere", json!({"center": [80, 0, 0]})),
        ("form.torus", json!({"center": [0, 80, 0]})),
        ("form.quadball", json!({"center": [-40, 0, 0]})),
        (
            "form.face",
            json!({"points": [[0, 0, 90], [10, 0, 90], [10, 10, 90], [0, 10, 90]]}),
        ),
        ("form.pipe", json!({"sketch": sk, "diameter": 3})),
        ("form.extrude", json!({"sketch": sk, "distance": 5})),
        ("form.revolve", json!({"sketch": rv})),
        ("form.sweep", json!({"sketch": sk, "path": path})),
        ("form.loft", json!({"sections": [sk, sk2]})),
    ] {
        let n = execute(&mut s, "form.info", &json!({}))
            .map_or(0, |v| v["bodies"].as_array().unwrap().len());
        let r = one_step(&mut s, name, args);
        assert_eq!(r["feature"]["name"], "Form1", "{name} went into the form");
        assert_eq!(info(&mut s).as_array().unwrap().len(), n + 1, "{name}");
    }
    // MODIFY, SYMMETRY and UTILITIES on forms that suit each tool. A box
    // for the extrusion, the hole and its fill.
    let new_box = |s: &mut Session, z: f64| {
        id_of(&run(
            s,
            "form.box",
            json!({"size": [20, 20, 20], "center": [0, 0, z], "new": true}),
        ))
    };
    let bx = new_box(&mut s, 200.0);
    one_step(
        &mut s,
        "form.edit",
        json!({"form": bx, "faces": [0], "extrude": 2}),
    );
    one_step(&mut s, "form.delete", json!({"form": bx, "faces": [0]}));
    one_step(&mut s, "form.fill_hole", json!({"form": bx}));
    // A box for Erase And Fill at the middle of its top, then Flatten of
    // three top corners and a bottom one (found by position: the numbers
    // change as faces go).
    let b2 = new_box(&mut s, 300.0);
    let middle = vertex(&mut s, b2, [0.0, 0.0, 310.0]);
    one_step(
        &mut s,
        "form.erase_fill",
        json!({"form": b2, "vertices": [middle]}),
    );
    let ring = [
        vertex(&mut s, b2, [10.0, -10.0, 310.0]),
        vertex(&mut s, b2, [10.0, 10.0, 310.0]),
        vertex(&mut s, b2, [-10.0, 10.0, 310.0]),
        vertex(&mut s, b2, [-10.0, -10.0, 290.0]),
    ];
    one_step(
        &mut s,
        "form.flatten",
        json!({"form": b2, "vertices": ring}),
    );
    // Pull and Match onto a slab above a third box.
    let b3 = new_box(&mut s, 400.0);
    let slab = body_of(&run(
        &mut s,
        "model.box",
        json!({"corner": [-30, -30, 430], "size": [60, 60, 2]}),
    ));
    let top_vertex = vertex(&mut s, b3, [10.0, -10.0, 410.0]);
    for (name, kind) in [
        ("form.pull", "control_points"),
        ("form.pull", "surface_points"),
        ("form.match", "control_points"),
    ] {
        let r = one_step(
            &mut s,
            name,
            json!({"form": b3, "vertices": [top_vertex], "target": [slab], "pull_type": kind}),
        );
        assert!(r["note"].as_str().unwrap().contains("moved"), "{r}");
        run(&mut s, "document.undo", json!({}));
    }
    // A strip, a sheet cut in two, a half sheet, a quarter and a tube with
    // a gap.
    let strip = id_of(&run(
        &mut s,
        "form.plane",
        json!({"length": 30, "width": 10, "faces_x": 3, "faces_y": 1, "center": [0, 300, 0], "new": true}),
    ));
    one_step(
        &mut s,
        "form.weld",
        json!({"form": strip, "vertices": [0, 1], "mode": "to_second"}),
    );
    one_step(
        &mut s,
        "form.thicken",
        json!({"form": strip, "thickness": 1}),
    );
    let sheet = id_of(&run(
        &mut s,
        "form.plane",
        json!({"faces_x": 2, "faces_y": 1, "center": [0, -300, 0], "new": true}),
    ));
    let c = info_of(&mut s, sheet);
    let cut: Vec<u64> = (0..nverts(&c))
        .filter(|v| pos(&c, *v)[0].abs() < 1e-9)
        .map(|v| v as u64)
        .collect();
    one_step(
        &mut s,
        "form.unweld",
        json!({"form": sheet, "edges": [[cut[0], cut[1]]]}),
    );
    one_step(
        &mut s,
        "form.merge_edge",
        json!({"form": sheet, "tolerance": 0.01}),
    );
    // Welded again, the vertices are numbered anew.
    let c = info_of(&mut s, sheet);
    let cut: Vec<u64> = (0..nverts(&c))
        .filter(|v| pos(&c, *v)[0].abs() < 1e-9)
        .map(|v| v as u64)
        .collect();
    assert_eq!(cut.len(), 2);
    one_step(
        &mut s,
        "form.unweld",
        json!({"form": sheet, "edges": [[cut[0], cut[1]]]}),
    );
    one_step(
        &mut s,
        "form.weld",
        json!({"form": sheet, "tolerance": 0.01}),
    );
    let half = id_of(&run(
        &mut s,
        "form.plane",
        json!({"length": 20, "width": 10, "center": [15, 0, -300], "new": true}),
    ));
    one_step(
        &mut s,
        "form.mirror_duplicate",
        json!({"form": half, "plane": "YZ"}),
    );
    let quarter = id_of(&run(
        &mut s,
        "form.plane",
        json!({"length": 10, "width": 10, "faces_x": 1, "faces_y": 1, "center": [10, 10, -400], "new": true}),
    ));
    one_step(
        &mut s,
        "form.circular_duplicate",
        json!({"form": quarter, "count": 4, "origin": [0, 0, -400]}),
    );
    let tube = id_of(&run(
        &mut s,
        "form.cylinder",
        json!({"diameter": 10, "height": 30, "faces_height": 3, "center": [300, 0, 0], "new": true}),
    ));
    let c = info_of(&mut s, tube);
    let gap: Vec<u64> = (0..nfaces(&c))
        .filter(|f| {
            c["faces"][*f]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| (9.0..21.0).contains(&pos(&c, v.as_u64().unwrap() as usize)[2]))
        })
        .map(|f| f as u64)
        .collect();
    run(&mut s, "form.delete", json!({"form": tube, "faces": gap}));
    let c = info_of(&mut s, tube);
    let on = |h: f64| {
        (0..nverts(&c))
            .find(|v| {
                let p = pos(&c, *v);
                (p[2] - h).abs() < 1e-9 && p[1].abs() < 1e-9 && p[0] > 300.0
            })
            .unwrap()
    };
    let r = one_step(
        &mut s,
        "form.bridge",
        json!({"form": tube, "vertices": [on(10.0), on(20.0)], "faces": 2}),
    );
    assert!(r["feature"].is_object());
    assert_eq!(
        info_of(&mut s, tube)["open_edges"]
            .as_array()
            .unwrap()
            .len(),
        16
    );
    // UTILITIES: a form into a Base Feature, a closed mesh into a form.
    one_step(&mut s, "form.convert", json!({"form": bx}));
    let stl = super::mesh_bodies::cube_stl("form-convert.stl");
    let r = run(&mut s, "io.import", json!({"path": stl.to_string_lossy()}));
    let mesh = r["feature"]["created"][0]["id"]
        .as_str()
        .or_else(|| r["feature"]["created"][0].as_str())
        .unwrap()
        .to_string();
    let r = one_step(&mut s, "form.convert", json!({"mesh": [mesh]}));
    assert!(r["feature"]["name"].as_str().unwrap().starts_with("Form"));
    // Save and reopen: the same timeline, every body valid, the same
    // volumes.
    let volumes = |s: &Session| -> Vec<(String, f64)> {
        let t = cad_geom::TessTol::fine();
        let mut v: Vec<(String, f64)> = s
            .document
            .bodies()
            .iter()
            .filter(|(_, b)| !b.is_mesh() && !b.is_sheet())
            .map(|(id, b)| {
                (
                    crate::body_id_to_string(*id),
                    cad_brep::props::mass_props(&cad_brep::tessellate(b, &t)).volume,
                )
            })
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    };
    let before = (timeline(&s), volumes(&s));
    let dir = std::env::temp_dir().join(format!("deuteriumcad-form-steps-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("steps.cadt");
    run(
        &mut s,
        "document.save",
        json!({"path": file.to_string_lossy()}),
    );
    let mut t = Session::new();
    run(
        &mut t,
        "document.open",
        json!({"path": file.to_string_lossy()}),
    );
    all_valid(&t, "reopened");
    let after = (timeline(&t), volumes(&t));
    assert_eq!(after.0, before.0);
    assert_eq!(after.1.len(), before.1.len());
    for ((a, va), (b, vb)) in after.1.iter().zip(&before.1) {
        assert_eq!(a, b);
        assert!(
            (va - vb).abs() <= 1e-9 * vb.abs().max(1.0),
            "{a}: {va} vs {vb}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(stl);
}

#[test]
fn inputs_are_checked_before_anything_is_built_or_changed() {
    let mut s = Session::new();
    // The faces of a primitive are counted before its cage is built.
    for (name, args) in [
        (
            "form.box",
            json!({"faces_x": 400, "faces_y": 400, "faces_z": 400}),
        ),
        ("form.plane", json!({"faces_x": 400, "faces_y": 400})),
        (
            "form.cylinder",
            json!({"faces_around": 400, "faces_height": 400}),
        ),
        (
            "form.sphere",
            json!({"faces_around": 400, "faces_height": 400}),
        ),
        (
            "form.torus",
            json!({"faces_around": 400, "faces_tube": 400}),
        ),
        ("form.quadball", json!({"faces": 200})),
    ] {
        let t = std::time::Instant::now();
        let e = err(&mut s, name, args.clone());
        assert!(e.contains("the most is 100000"), "{name} {args}: {e}");
        // Refused at once, not after building a cage of a million faces.
        assert!(
            t.elapsed().as_secs_f64() < 2.0,
            "{name} took {:?}",
            t.elapsed()
        );
    }
    assert!(s.document.features().is_empty());
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.line",
        json!({"start": [10, 0], "end": [10, 10]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let e = err(&mut s, "form.revolve", json!({"sketch": sk, "angle": 400}));
    assert!(e.contains("at most 360"), "{e}");
    let e = err(
        &mut s,
        "form.revolve",
        json!({"sketch": sk, "angle": "-2 * 360 deg"}),
    );
    assert!(e.contains("at most 360"), "{e}");
    // A full turn either way is fine.
    run(&mut s, "form.revolve", json!({"sketch": sk, "angle": -360}));
    let r = run(&mut s, "form.box", json!({"new": true}));
    let bx = id_of(&r);
    for (name, args, want) in [
        (
            "form.subdivide",
            json!({"form": bx, "faces": [0], "levels": 2}),
            "split once",
        ),
        (
            "form.subdivide",
            json!({"form": bx, "faces": [0], "mode": "exact"}),
            "mode simple",
        ),
        ("form.weld", json!({"form": bx, "vertices": [3]}), "pairs"),
        (
            "form.merge_edge",
            json!({"form": bx, "vertices": [3]}),
            "pairs",
        ),
        (
            "form.make_uniform",
            json!({"form": bx, "iterations": 200}),
            "1 to 100",
        ),
        (
            "form.make_uniform",
            json!({"form": bx, "iterations": 0}),
            "1 to 100",
        ),
        (
            "form.circular_internal",
            json!({"form": bx, "count": 1}),
            "2 to 64",
        ),
        (
            "form.circular_duplicate",
            json!({"form": bx, "count": 65}),
            "2 to 64",
        ),
        (
            "form.edit",
            json!({"form": bx, "vertices": [0.5], "translate": [1, 0, 0]}),
            "vertex or face numbers",
        ),
        (
            "form.crease",
            json!({"form": bx, "edges": [[0.5, 1]]}),
            "[a, b]",
        ),
    ] {
        let depth = s.document.undo_depth();
        let before = timeline(&s);
        let e = err(&mut s, name, args.clone());
        assert!(e.contains(want), "{name} {args}: {e}");
        assert_eq!(s.document.undo_depth(), depth, "{name}");
        assert_eq!(timeline(&s), before, "{name}");
    }
    // Picked faces split once, by edge loops, without a mode.
    let r = run(&mut s, "form.subdivide", json!({"form": bx, "faces": [0]}));
    assert!(r["note"].as_str().unwrap().contains("edge loops"), "{r}");
    run(&mut s, "document.undo", json!({}));
    // Whole floats are vertex numbers too (as some JSON clients write them).
    let c = info_of(&mut s, bx);
    let q = c["faces"][0].clone();
    let (a, b) = (q[0].as_u64().unwrap(), q[1].as_u64().unwrap());
    run(
        &mut s,
        "form.crease",
        json!({"form": bx, "edges": [[a as f64, b as f64]]}),
    );
    assert_eq!(info_of(&mut s, bx)["creases"].as_array().unwrap().len(), 1);
    run(
        &mut s,
        "form.edit",
        json!({"form": bx, "vertices": [0.0], "translate": [0, 0, 1]}),
    );
    assert!((pos(&info_of(&mut s, bx), 0)[2] - pos(&c, 0)[2] - 1.0).abs() < 1e-9);
    // A weld that would leave a body with no faces is refused, nothing
    // changed.
    let one = id_of(&run(
        &mut s,
        "form.plane",
        json!({"faces_x": 1, "faces_y": 1, "new": true}),
    ));
    let depth = s.document.undo_depth();
    let before = timeline(&s);
    let e = err(
        &mut s,
        "form.weld",
        json!({"form": one, "vertices": [0, 1]}),
    );
    assert!(e.contains("no faces"), "{e}");
    assert_eq!(s.document.undo_depth(), depth);
    assert_eq!(timeline(&s), before);
}

#[test]
fn a_face_joins_the_last_body_only_where_it_meets_it() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "form.plane",
        json!({"length": 10, "width": 10, "faces_x": 1, "faces_y": 1}),
    );
    let f = id_of(&r);
    // Sharing the plane's edge x = 5: one sheet of two faces.
    run(
        &mut s,
        "form.face",
        json!({"points": [[5, -5, 0], [15, -5, 0], [15, 5, 0], [5, 5, 0]]}),
    );
    let b = run(&mut s, "form.info", json!({"form": f}))["bodies"].clone();
    assert_eq!(b.as_array().unwrap().len(), 1);
    assert_eq!(nfaces(&b[0]), 2);
    assert_eq!(nverts(&b[0]), 6);
    // Apart from it: a body of its own (the sheet is not changed).
    run(
        &mut s,
        "form.face",
        json!({"points": [[0, 40, 0], [10, 40, 0], [10, 50, 0], [0, 50, 0]]}),
    );
    let b = run(&mut s, "form.info", json!({"form": f}))["bodies"].clone();
    assert_eq!(b.as_array().unwrap().len(), 2);
    assert_eq!(nfaces(&b[0]), 2);
    assert_eq!(nfaces(&b[1]), 1);
    all_valid(&s, "faces");
}

#[test]
fn pull_and_interpolate_through_the_api_are_the_same_for_1_4_and_7_threads() {
    let run_in = |threads: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let mut s = Session::new();
                run(
                    &mut s,
                    "model.box",
                    json!({"corner": [-30, -30, 25], "size": [60, 60, 3]}),
                );
                let slab = s
                    .document
                    .bodies()
                    .keys()
                    .map(|b| crate::body_id_to_string(*b))
                    .next()
                    .unwrap();
                // 13 a side: 1014 faces.
                let r = run(
                    &mut s,
                    "form.box",
                    json!({"size": [40, 40, 40], "faces_x": 13, "faces_y": 13, "faces_z": 13}),
                );
                let form = id_of(&r);
                let c = info_of(&mut s, form);
                let top: Vec<u64> = (0..nverts(&c))
                    .filter(|v| pos(&c, *v)[2] > 19.0)
                    .map(|v| v as u64)
                    .collect();
                assert!(top.len() > 150);
                run(
                    &mut s,
                    "form.pull",
                    json!({"vertices": top, "target": [slab], "pull_type": "surface_points"}),
                );
                let side: Vec<u64> = (0..nverts(&c))
                    .filter(|v| pos(&c, *v)[0] > 19.0)
                    .map(|v| v as u64)
                    .collect();
                run(
                    &mut s,
                    "form.edit",
                    json!({"vertices": side, "translate": [3, 0, 0]}),
                );
                run(&mut s, "form.interpolate", json!({"vertices": side}));
                run(
                    &mut s,
                    "form.pull",
                    json!({"vertices": side, "target": [slab]}),
                );
                let body = s
                    .document
                    .result(cad_doc::FeatureId(form as u32))
                    .unwrap()
                    .created[0]
                    .0;
                (
                    info_of(&mut s, form),
                    s.document.body(body).unwrap().clone(),
                )
            })
    };
    let one = run_in(1);
    assert!(cad_brep::validate::validate(&one.1).is_empty());
    for n in [4, 7] {
        let other = run_in(n);
        assert!(other.0 == one.0, "{n} threads: the cage differs");
        assert!(other.1 == one.1, "{n} threads: the body differs");
    }
}

/// Every FORM command timed on a realistic form, a 29 × 29 × 29 box of 5046
/// faces (the shapes at their default sizes and at 30 faces a side), best
/// of three, each from the same model (undone in between, with a new value
/// each round so nothing comes from the regeneration cache); the rows are
/// printed as a Markdown table:
/// `cargo test -p cad-api form_command_timings -- --ignored --nocapture`.
#[test]
#[ignore]
fn form_command_timings() {
    use std::time::Instant;
    let mut rows: Vec<(String, f64)> = Vec::new();
    let mut s = Session::new();
    // Sketches for the curve tools.
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.arc",
        json!({"start": [-40, 0], "mid": [0, 40], "end": [40, 0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let path = run(&mut s, "sketch.create", json!({"plane": "YZ"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [0, 60]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let off = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 30}),
    );
    let sk2 = run(
        &mut s,
        "sketch.create",
        json!({"plane": off["feature"]["id"]}),
    )["sketch"]
        .clone();
    run(
        &mut s,
        "sketch.arc",
        json!({"start": [-30, 0], "mid": [0, 20], "end": [30, 0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let base = s.document.undo_depth();
    let mut time = |s: &mut Session, label: &str, name: &str, args: &dyn Fn(usize) -> Value| {
        let mut best = f64::MAX;
        for i in 0..3 {
            let depth = s.document.undo_depth();
            let t = Instant::now();
            run(s, name, args(i));
            best = best.min(t.elapsed().as_secs_f64() * 1e3);
            s.document.rollback_to(depth);
            s.regenerate();
        }
        eprintln!("{label}: {best:.1} ms");
        rows.push((label.to_string(), best));
    };
    let n30 = |i: usize| 30 + i;
    for (name, args) in [
        ("form.box", json!({"new": true})),
        ("form.plane", json!({"new": true})),
        ("form.cylinder", json!({"new": true})),
        ("form.sphere", json!({"new": true})),
        ("form.torus", json!({"new": true})),
        ("form.quadball", json!({"new": true})),
        (
            "form.face",
            json!({"points": [[0, 0, 0], [10, 0, 0], [10, 10, 0], [0, 10, 0]], "new": true}),
        ),
        ("form.pipe", json!({"sketch": sk, "new": true})),
        ("form.extrude", json!({"sketch": sk, "new": true})),
        (
            "form.revolve",
            json!({"sketch": sk, "axis_origin": [60, 0, 0], "axis": [0, 1, 0], "new": true}),
        ),
        (
            "form.sweep",
            json!({"sketch": sk, "path": path, "new": true}),
        ),
        ("form.loft", json!({"sections": [sk, sk2], "new": true})),
    ] {
        let label = format!("{name} (defaults)");
        time(&mut s, &label, name, &|i| {
            let mut a = args.clone();
            a["center"] = json!([i as f64, 0, 0]);
            if name == "form.face" {
                a.as_object_mut().unwrap().remove("center");
                a["points"][0][2] = json!(i as f64 * 0.1);
            }
            a
        });
    }
    for (name, args) in [
        (
            "form.box",
            json!({"faces_x": 30, "faces_y": 30, "faces_z": 30, "new": true}),
        ),
        (
            "form.plane",
            json!({"faces_x": 30, "faces_y": 30, "new": true}),
        ),
        (
            "form.cylinder",
            json!({"faces_around": 30, "faces_height": 30, "new": true}),
        ),
        (
            "form.sphere",
            json!({"faces_around": 30, "faces_height": 30, "new": true}),
        ),
        (
            "form.torus",
            json!({"faces_around": 30, "faces_tube": 30, "new": true}),
        ),
        ("form.quadball", json!({"faces": 30, "new": true})),
        (
            "form.pipe",
            json!({"sketch": sk, "faces": 30, "faces_around": 30, "new": true}),
        ),
        (
            "form.sweep",
            json!({"sketch": sk, "path": path, "faces": 30, "faces_along": 30, "new": true}),
        ),
    ] {
        let label = format!("{name} (30 faces a side)");
        time(&mut s, &label, name, &|i| {
            let mut a = args.clone();
            if !matches!(name, "form.pipe" | "form.sweep") {
                a["center"] = json!([i as f64, 0, 0]);
            } else {
                a["faces"] = json!(n30(i));
            }
            a
        });
    }
    assert_eq!(s.document.undo_depth(), base);
    // The 5046-face form the edits run on.
    let r = run(
        &mut s,
        "form.box",
        json!({"size": [100, 100, 100], "faces_x": 29, "faces_y": 29, "faces_z": 29, "new": true}),
    );
    let form = r["feature"]["id"].clone();
    let cage = last(&mut s);
    let nv = nverts(&cage);
    let top: Vec<u64> = (0..nv)
        .filter(|v| pos(&cage, *v)[2] > 49.0)
        .map(|v| v as u64)
        .collect();
    let edge = json!([[cage["faces"][0][0], cage["faces"][0][1]]]);
    let wall = (0..nv)
        .find(|v| {
            let p = pos(&cage, *v);
            p[2] > 49.0 && p[0].abs() < 2.0 && p[1].abs() < 2.0
        })
        .unwrap();
    let top_faces: Vec<u64> = (0..nfaces(&cage))
        .filter(|f| {
            cage["faces"][*f]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| pos(&cage, v.as_u64().unwrap() as usize)[2] > 49.0)
        })
        .map(|f| f as u64)
        .collect();
    run(
        &mut s,
        "model.box",
        json!({"corner": [-60, -60, 60], "size": [120, 120, 5]}),
    );
    let target = s
        .document
        .bodies()
        .keys()
        .map(|k| crate::body_id_to_string(*k))
        .find(|k| !k.starts_with(&format!("{form}:")))
        .unwrap();
    let f = |a: Value| {
        let mut a = a;
        a["form"] = form.clone();
        a
    };
    let edits: Vec<(&str, Value)> = vec![
        (
            "form.edit",
            f(json!({"vertices": top, "translate": [0, 0, 5]})),
        ),
        ("form.edit", f(json!({"vertices": [0], "rotate": 10}))),
        (
            "form.edit",
            f(json!({"faces": [top_faces[0]], "extrude": 5})),
        ),
        ("form.insert_edge", f(json!({"edges": edge}))),
        ("form.insert_point", f(json!({"edges": edge}))),
        ("form.subdivide", f(json!({}))),
        ("form.subdivide", f(json!({"mode": "simple"}))),
        ("form.subdivide", f(json!({"faces": [top_faces[0]]}))),
        ("form.crease", f(json!({"edges": edge}))),
        ("form.uncrease", f(json!({"edges": edge}))),
        ("form.delete", f(json!({"faces": top_faces}))),
        ("form.erase_fill", f(json!({"vertices": [wall]}))),
        ("form.weld", f(json!({"tolerance": 0.01}))),
        ("form.merge_edge", f(json!({"tolerance": 0.01}))),
        ("form.unweld", f(json!({"edges": edge}))),
        ("form.bevel", f(json!({"edges": edge}))),
        ("form.slide", f(json!({"edges": edge, "amount": 0.2}))),
        ("form.pull", f(json!({"vertices": top, "target": [target]}))),
        (
            "form.pull",
            f(json!({"vertices": top, "target": [target], "pull_type": "surface_points"})),
        ),
        (
            "form.match",
            f(json!({"vertices": top, "target": [target]})),
        ),
        ("form.flatten", f(json!({"vertices": top}))),
        ("form.interpolate", f(json!({"vertices": top}))),
        ("form.interpolate", f(json!({"mode": "points_to_surface"}))),
        ("form.freeze", f(json!({"vertices": top}))),
        ("form.unfreeze", f(json!({"vertices": top}))),
        ("form.mirror_internal", f(json!({"plane": "YZ"}))),
        ("form.circular_internal", f(json!({"count": 4}))),
        ("form.clear_symmetry", f(json!({}))),
        ("form.isolate_symmetry", f(json!({}))),
        ("form.repair", f(json!({}))),
        ("form.make_uniform", f(json!({}))),
        ("form.info", f(json!({}))),
        ("form.display_mode", json!({"mode": "box"})),
        ("form.performance", json!({"on": true})),
    ];
    for (name, args) in &edits {
        let label = format!("{name} {}", {
            let mut a = args.clone();
            let o = a.as_object_mut().unwrap();
            o.remove("form");
            for k in ["vertices", "faces", "edges", "target"] {
                if let Some(v) = o.get_mut(k)
                    && v.as_array().is_some_and(|x| x.len() > 2)
                {
                    *v = json!(format!("{} picks", v.as_array().unwrap().len()));
                }
            }
            Value::Object(o.clone())
        });
        time(&mut s, &label, name, &|i| {
            let mut a = args.clone();
            // A new value each round: nothing from the regeneration cache.
            if let Some(t) = a.get_mut("translate") {
                t[2] = json!(5.0 + i as f64);
            }
            if let Some(r) = a.get_mut("rotate") {
                *r = json!(10.0 + i as f64);
            }
            if let Some(e) = a.get_mut("extrude") {
                *e = json!(5.0 + i as f64);
            }
            if let Some(e) = a.get_mut("amount") {
                *e = json!(0.2 + 0.01 * i as f64);
            }
            a
        });
    }
    // With symmetry on, an edit moves the partners too.
    run(&mut s, "form.mirror_internal", f(json!({"plane": "YZ"})));
    time(
        &mut s,
        "form.edit with Mirror - Internal (900 picks)",
        "form.edit",
        &|i| f(json!({"vertices": top, "translate": [1.0 + i as f64, 0, 0]})),
    );
    run(&mut s, "form.clear_symmetry", f(json!({})));
    // The tools that need another model: an opening to fill, a sheet to
    // thicken and duplicate, two openings to bridge (about 5000 faces each).
    run(&mut s, "form.delete", f(json!({"faces": top_faces})));
    time(
        &mut s,
        "form.fill_hole (an opening of 116 edges)",
        "form.fill_hole",
        &|_| f(json!({})),
    );
    run(&mut s, "document.undo", json!({}));
    let sheet = run(
        &mut s,
        "form.plane",
        json!({"length": 100, "width": 100, "faces_x": 70, "faces_y": 70, "center": [60, 0, 0], "new": true}),
    );
    let sf = sheet["feature"]["id"].clone();
    time(
        &mut s,
        "form.thicken (4900-face sheet)",
        "form.thicken",
        &|i| json!({"form": sf, "thickness": 2.0 + i as f64}),
    );
    time(
        &mut s,
        "form.mirror_duplicate (4900-face sheet)",
        "form.mirror_duplicate",
        &|_| json!({"form": sf, "plane": "YZ"}),
    );
    let quarter = run(
        &mut s,
        "form.plane",
        json!({"length": 100, "width": 100, "faces_x": 70, "faces_y": 70, "center": [50, 50, 0], "new": true}),
    );
    let qf = quarter["feature"]["id"].clone();
    time(
        &mut s,
        "form.circular_duplicate (4900-face quarter, 4 copies)",
        "form.circular_duplicate",
        &|_| json!({"form": qf, "count": 4}),
    );
    let tube = run(
        &mut s,
        "form.cylinder",
        json!({"diameter": 50, "height": 300, "faces_around": 64, "faces_height": 78, "center": [0, 200, 0], "new": true}),
    );
    let tf = tube["feature"]["id"].clone();
    let c = last(&mut s);
    let z = |c: &Value, v: usize| c["vertices"][v][2].as_f64().unwrap();
    let middle: Vec<u64> = (0..nfaces(&c))
        .filter(|f| {
            c["faces"][*f]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| (99.9..200.1).contains(&z(&c, v.as_u64().unwrap() as usize)))
        })
        .map(|f| f as u64)
        .collect();
    run(&mut s, "form.delete", json!({"form": tf, "faces": middle}));
    let c = last(&mut s);
    // The rings at z = 100 and z = 200, on +x.
    let at = |c: &Value, h: f64| {
        (0..nverts(c))
            .find(|v| {
                let p = pos(c, *v);
                (p[2] - h).abs() < 1e-6 && (p[1] - 200.0).abs() < 1e-6 && p[0] > 0.0
            })
            .unwrap()
    };
    let (a, b) = (at(&c, 100.0), at(&c, 200.0));
    time(
        &mut s,
        "form.bridge (two openings of 64 edges, 20 faces across)",
        "form.bridge",
        &|i| json!({"form": tf, "vertices": [a, b], "faces": 20 + i}),
    );
    time(
        &mut s,
        "form.convert (5046-face form to a Base Feature)",
        "form.convert",
        &|_| f(json!({})),
    );
    // Exact Subdivide at level 2 end to end, once (80 736 faces made and
    // regenerated); level 3 (322 944 faces) is over the 100 000 a form body
    // may have and refused before anything is built.
    let depth = s.document.undo_depth();
    let t = Instant::now();
    run(&mut s, "form.subdivide", f(json!({"levels": 2})));
    rows.push((
        "form.subdivide levels 2 (→ 80 736 faces, regenerated)".into(),
        t.elapsed().as_secs_f64() * 1e3,
    ));
    s.document.rollback_to(depth);
    s.regenerate();
    let t = Instant::now();
    let e = execute(&mut s, "form.subdivide", &f(json!({"levels": 3}))).unwrap_err();
    assert!(e.to_string().contains("322944 faces"), "{e}");
    rows.push((
        "form.subdivide levels 3 (refused: 322 944 faces)".into(),
        t.elapsed().as_secs_f64() * 1e3,
    ));
    // Saving and reopening the 5046-face form.
    let dir = std::env::temp_dir().join(format!("deuteriumcad-form-timing-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("big.cadt");
    let t = Instant::now();
    run(
        &mut s,
        "document.save",
        json!({"path": file.to_string_lossy()}),
    );
    let save = t.elapsed().as_secs_f64() * 1e3;
    let mut u = Session::new();
    let t = Instant::now();
    run(
        &mut u,
        "document.open",
        json!({"path": file.to_string_lossy()}),
    );
    let open = t.elapsed().as_secs_f64() * 1e3;
    let _ = std::fs::remove_dir_all(&dir);
    let t = Instant::now();
    run(&mut u, "document.regenerate", json!({}));
    let regen = t.elapsed().as_secs_f64() * 1e3;
    rows.push(("document.save (5046-face form)".into(), save));
    rows.push(("document.open + regeneration".into(), open));
    rows.push(("document.regenerate, nothing changed".into(), regen));
    eprintln!("\n| Operation | ms |\n|---|---|");
    for (l, ms) in &rows {
        eprintln!("| {l} | {ms:.1} |");
    }
}

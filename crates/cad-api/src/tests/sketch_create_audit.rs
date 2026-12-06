//! Audit of the sketch creation commands (`docs/audits/audit-sketch-create.md`):
//! every `sketch.*` creation command and mode on an empty document, with
//! valid, invalid and arbitrary arguments, with sizes given as expressions
//! with units, on a realistic model, and through regeneration, save and
//! reopen, undo and redo, rollback and a later edit of the sketch plane.
//! Closed shapes are extruded and their volumes compared with the analytic
//! values; every body is validated.

use super::run;
use crate::{ApiError, Session, execute, find_command};
use serde_json::{Value, json};
use std::f64::consts::PI;

/// The creation commands of the area, each with valid arguments.
fn valid_calls() -> Vec<(&'static str, Value)> {
    vec![
        ("sketch.point", json!({"at": [1, 2]})),
        ("sketch.line", json!({"start": [0, 0], "end": [10, 0]})),
        (
            "sketch.rectangle",
            json!({"corner1": [0, 0], "corner2": [10, 5]}),
        ),
        ("sketch.circle", json!({"center": [0, 0], "radius": 5})),
        (
            "sketch.arc",
            json!({"start": [10, 0], "mid": [0, 10], "end": [-10, 0]}),
        ),
        (
            "sketch.polyline",
            json!({"points": [[0, 0], [10, 0], [10, 10]]}),
        ),
        (
            "sketch.polygon",
            json!({"mode": "inscribed", "center": [0, 0], "radius": 5, "sides": 6}),
        ),
        (
            "sketch.spline",
            json!({"points": [[0, 0], [5, 5], [10, 0]]}),
        ),
        (
            "sketch.slot",
            json!({"start": [0, 0], "end": [20, 0], "width": 6}),
        ),
        (
            "sketch.ellipse",
            json!({"center": [0, 0], "major": [10, 0], "minor": 4}),
        ),
        (
            "sketch.conic",
            json!({"start": [0, 0], "end": [10, 0], "apex": [5, 5]}),
        ),
        (
            "sketch.text",
            json!({"content": "A", "corner": [0, 0], "corner2": [20, 10]}),
        ),
    ]
}

fn sketch_on(s: &mut Session, plane: &str) -> u64 {
    run(s, "sketch.create", json!({"plane": plane}))["sketch"]
        .as_u64()
        .unwrap()
}

/// The user entities of the active sketch (the projected origin left out).
fn user_entities(s: &mut Session) -> usize {
    run(s, "sketch.info", json!({}))["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["reference"] != true)
        .count()
}

fn profile_areas(s: &mut Session) -> Vec<f64> {
    let mut a: Vec<f64> = run(s, "sketch.info", json!({}))["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["area"].as_f64().unwrap())
        .collect();
    a.sort_by(f64::total_cmp);
    a
}

fn assert_solved(s: &mut Session, what: &str) {
    let info = run(s, "sketch.info", json!({}));
    assert_eq!(info["solve"]["status"], "Ok", "{what}: {}", info["solve"]);
}

fn close(a: f64, b: f64, rel: f64) -> bool {
    (a - b).abs() <= rel * b.abs().max(1.0)
}

/// A tessellation fine enough for 1e-3 on the volume of curved bodies (2°
/// per facet: a circle's polygon is 2e-4 short).
const FINE: cad_geom::TessTol = cad_geom::TessTol {
    chord: 1e-3,
    angle: 2.0 * PI / 180.0,
    max_len: 0.0,
};

/// Volume of every valid body (panics on an invalid one).
fn volumes(s: &Session) -> Vec<f64> {
    let mut v: Vec<f64> = s
        .document
        .bodies()
        .values()
        .map(|b| {
            let issues = cad_brep::validate::validate(b);
            assert!(issues.is_empty(), "invalid body: {issues:?}");
            cad_brep::mass_props(&cad_brep::tessellate(b, &FINE)).volume
        })
        .collect();
    v.sort_by(f64::total_cmp);
    v
}

// ---------------------------------------------------------------------
// Registry, empty document
// ---------------------------------------------------------------------

#[test]
fn creation_commands_are_registered_for_sketch_mode() {
    for (name, _) in valid_calls() {
        let spec = find_command(name).unwrap_or_else(|| panic!("{name} missing"));
        assert!(!spec.ui_only, "{name} is for agents too");
        assert!(
            spec.contexts.contains(&crate::Context::Sketch),
            "{name}: the spacebar search lists it in sketch mode"
        );
        assert_eq!(spec.category, "Sketch", "{name}");
        assert!(spec.description.len() > 10, "{name}");
    }
    // Entering and leaving.
    for (name, ctx) in [
        ("sketch.create", crate::Context::Model),
        ("sketch.activate", crate::Context::Model),
        ("sketch.finish", crate::Context::Sketch),
        ("sketch.project", crate::Context::Sketch),
        ("sketch.intersect", crate::Context::Sketch),
        ("sketch.include", crate::Context::Sketch),
    ] {
        let spec = find_command(name).unwrap();
        assert!(spec.contexts.contains(&ctx), "{name}");
    }
}

#[test]
fn creation_commands_need_a_sketch_and_change_nothing_without_one() {
    for (name, args) in valid_calls() {
        let mut s = Session::new();
        let depth = s.document.undo_depth();
        let err = execute(&mut s, name, &args).unwrap_err();
        assert!(
            matches!(err, ApiError::State(_)) && err.to_string().contains("no sketch"),
            "{name}: {err}"
        );
        assert_eq!(s.document.undo_depth(), depth, "{name}");
        assert!(s.document.features().is_empty(), "{name}");
    }
    // Leaving a sketch that is not there is harmless; sketch.info says why.
    let mut s = Session::new();
    let r = run(&mut s, "sketch.finish", json!({}));
    assert_eq!(r["sketch"], Value::Null);
    assert!(execute(&mut s, "sketch.info", &json!({})).is_err());
    assert!(execute(&mut s, "sketch.activate", &json!({"id": 7})).is_err());
}

#[test]
fn every_creation_command_is_one_undo_step_and_redoes() {
    for (name, args) in valid_calls() {
        let mut s = Session::new();
        sketch_on(&mut s, "XY");
        let depth = s.document.undo_depth();
        let before = user_entities(&mut s);
        let r = run(&mut s, name, args.clone());
        assert!(r["sketch"].is_number(), "{name}: {r}");
        assert_eq!(s.document.undo_depth(), depth + 1, "{name}: one undo step");
        let made = user_entities(&mut s);
        assert!(made > before, "{name} made nothing");
        assert_solved(&mut s, name);
        run(&mut s, "document.undo", json!({}));
        assert_eq!(user_entities(&mut s), before, "{name}: undo");
        run(&mut s, "document.redo", json!({}));
        assert_eq!(user_entities(&mut s), made, "{name}: redo");
    }
}

// ---------------------------------------------------------------------
// Each mode: shape, profile area, extruded volume
// ---------------------------------------------------------------------

/// A shape, the area of its profile (if it is closed) and the number of
/// normal curves it should have.
struct Case {
    name: &'static str,
    args: Value,
    area: Option<f64>,
    curves: usize,
}

fn cases() -> Vec<Case> {
    let hex = |r: f64| 1.5 * 3f64.sqrt() * r * r;
    vec![
        Case {
            name: "sketch.rectangle",
            args: json!({"corner1": [0, 0], "corner2": [40, 20]}),
            area: Some(800.0),
            curves: 4,
        },
        Case {
            name: "sketch.rectangle",
            args: json!({"mode": "Three-Point", "corner1": [0, 0], "corner2": [30, 40], "corner3": [-8, 6]}),
            area: Some(500.0),
            curves: 4,
        },
        Case {
            name: "sketch.rectangle",
            args: json!({"mode": "centre", "center": [5, 5], "corner1": [15, 10]}),
            area: Some(200.0),
            curves: 4,
        },
        Case {
            name: "sketch.circle",
            args: json!({"center": [0, 0], "diameter": 20}),
            area: Some(PI * 100.0),
            curves: 1,
        },
        Case {
            name: "sketch.circle",
            args: json!({"mode": "two_point", "point1": [0, 0], "point2": [0, 10]}),
            area: Some(PI * 25.0),
            curves: 1,
        },
        Case {
            name: "sketch.circle",
            args: json!({"mode": "three_point", "point1": [5, 0], "point2": [0, 5], "point3": [-5, 0]}),
            area: Some(PI * 25.0),
            curves: 1,
        },
        Case {
            name: "sketch.polygon",
            args: json!({"mode": "inscribed", "center": [0, 0], "radius": 10, "sides": 6}),
            area: Some(hex(10.0)),
            curves: 6,
        },
        Case {
            name: "sketch.polygon",
            args: json!({"mode": "circumscribed", "center": [0, 0], "radius": 10, "sides": 6}),
            // Inradius 10: circumradius 10 / cos 30°.
            area: Some(hex(10.0 / (PI / 6.0).cos())),
            curves: 6,
        },
        Case {
            name: "sketch.polygon",
            args: json!({"mode": "edge", "point1": [0, 0], "point2": [10, 0], "sides": 4}),
            area: Some(100.0),
            curves: 4,
        },
        Case {
            name: "sketch.polygon",
            args: json!({"center": [0, 0], "radius": 10, "sides": 6}),
            area: Some(hex(10.0)),
            curves: 6,
        },
        Case {
            name: "sketch.slot",
            args: json!({"start": [0, 0], "end": [30, 0], "width": 10}),
            area: Some(300.0 + PI * 25.0),
            curves: 4,
        },
        Case {
            name: "sketch.slot",
            args: json!({"mode": "overall", "start": [0, 0], "end": [40, 0], "width": 10}),
            area: Some(300.0 + PI * 25.0),
            curves: 4,
        },
        Case {
            name: "sketch.slot",
            args: json!({"mode": "center_point", "center": [0, 0], "end": [15, 0], "width": 10}),
            area: Some(300.0 + PI * 25.0),
            curves: 4,
        },
        Case {
            name: "sketch.slot",
            // Centre arc of radius 30 over 90°, width 8: an annular sector
            // plus two half discs.
            args: json!({"mode": "center_point_arc", "center": [0, 0], "start": [30, 0], "end": [0, 30], "width": 8}),
            area: Some(0.25 * PI * (34.0 * 34.0 - 26.0 * 26.0) + PI * 16.0),
            curves: 4,
        },
        Case {
            name: "sketch.slot",
            args: json!({"mode": "three_point_arc", "start": [30, 0], "mid": [0, 30], "end": [-30, 0], "width": 8}),
            area: Some(0.5 * PI * (34.0 * 34.0 - 26.0 * 26.0) + PI * 16.0),
            curves: 4,
        },
        Case {
            name: "sketch.ellipse",
            args: json!({"center": [0, 0], "major": [10, 0], "minor": 4}),
            area: Some(PI * 40.0),
            curves: 1,
        },
        Case {
            name: "sketch.ellipse",
            // Through (6, 4): b = 4 / sqrt(1 - 0.36) = 5.
            args: json!({"center": [0, 0], "major": [0, 10], "through": [-4, 6], "axis_lines": true}),
            area: Some(PI * 50.0),
            curves: 1,
        },
        Case {
            name: "sketch.polyline",
            args: json!({"points": [[0, 0], [10, 0], [10, 10], [0, 10]], "closed": true}),
            area: Some(100.0),
            curves: 4,
        },
        Case {
            // A closed fit point spline bounds a profile (no analytic area:
            // NAN asks for one profile, its volume checked against it).
            name: "sketch.spline",
            args: json!({"points": [[0, 0], [10, 0], [10, 10], [0, 10]], "closed": true}),
            area: Some(f64::NAN),
            curves: 1,
        },
        Case {
            name: "sketch.spline",
            args: json!({"mode": "control_point", "points": [[0, 0], [5, 8], [10, 0]], "degree": 2}),
            area: None,
            curves: 1,
        },
        Case {
            name: "sketch.line",
            args: json!({"mode": "midpoint", "midpoint": [5, 5], "end": [10, 5]}),
            area: None,
            curves: 1,
        },
        Case {
            name: "sketch.arc",
            args: json!({"mode": "center_point", "center": [0, 0], "start": [10, 0], "end": [0, 10]}),
            area: None,
            curves: 1,
        },
        Case {
            name: "sketch.conic",
            args: json!({"start": [0, 0], "end": [10, 0], "apex": [5, 5], "rho": 0.5}),
            area: None,
            curves: 1,
        },
    ]
}

#[test]
fn every_mode_makes_its_shape_with_the_analytic_area_and_volume() {
    for c in cases() {
        let what = format!("{} {}", c.name, c.args);
        let mut s = Session::new();
        let sk = sketch_on(&mut s, "XY");
        let r = run(&mut s, c.name, c.args.clone());
        assert_eq!(
            r["entities"].as_array().map(Vec::len),
            Some(c.curves),
            "{what}: {r}"
        );
        assert_solved(&mut s, &what);
        let areas = profile_areas(&mut s);
        match c.area {
            Some(a) => {
                assert_eq!(areas.len(), 1, "{what}: {areas:?}");
                let a = if a.is_nan() { areas[0] } else { a };
                assert!(close(areas[0], a, 1e-6), "{what}: area {} vs {a}", areas[0]);
                // Extruded, the volume is the area times the distance.
                let e = run(
                    &mut s,
                    "model.extrude",
                    json!({"distance": "4 mm", "sketch": sk}),
                );
                assert_eq!(e["feature"]["status"], "ok", "{what}: {e}");
                let v = volumes(&s);
                assert_eq!(v.len(), 1, "{what}");
                // Faceted NURBS ellipse sides: 5e-3; analytic surfaces 1e-3.
                let rel = if c.name == "sketch.ellipse" {
                    5e-3
                } else {
                    1e-3
                };
                assert!(
                    close(v[0], a * 4.0, rel),
                    "{what}: volume {} vs {}",
                    v[0],
                    a * 4.0
                );
            }
            None => assert!(areas.is_empty(), "{what}: {areas:?}"),
        }
    }
}

#[test]
fn a_closed_fit_point_spline_is_smooth_through_its_first_point() {
    let mut s = Session::new();
    sketch_on(&mut s, "XY");
    let r = run(
        &mut s,
        "sketch.spline",
        json!({"points": [[0, 0], [10, 0], [10, 10], [0, 10]], "closed": true}),
    );
    let id = cad_sketch::EntityId(r["entities"][0].as_u64().unwrap() as u32);
    let sk = &s
        .document
        .solved_sketch(s.active_sketch.unwrap())
        .unwrap()
        .sketch;
    let g = sk.curve(id).unwrap();
    let (t0, t1) = (g.interval.t0, g.interval.t1);
    let h = (t1 - t0) * 1e-6;
    let d0 = (g.curve.eval(t0 + h) - g.curve.eval(t0)) / h;
    let d1 = (g.curve.eval(t1) - g.curve.eval(t1 - h)) / h;
    assert!(
        (d0.normalize() - d1.normalize()).length() < 1e-4,
        "{d0:?} vs {d1:?}: the seam has a corner"
    );
    // It bounds a profile.
    assert_eq!(profile_areas(&mut s).len(), 1);
}

/// How the time of one extrude cut grows with the number of holes in its
/// sketch (an open issue of the audit: hundreds of holes in one cut take
/// minutes). Ignored timing test:
/// `cargo test -p cad-api cut_time_by_hole_count -- --ignored --nocapture`.
#[test]
#[ignore = "timing; run with --ignored --nocapture"]
fn cut_time_by_hole_count() {
    for n in [4usize, 9, 16, 36, 64] {
        let mut s = Session::new();
        run(
            &mut s,
            "model.box",
            json!({"corner": [-10, -10, 0], "size": [260, 245, 10]}),
        );
        let sk = sketch_on(&mut s, "XY");
        let k = (n as f64).sqrt() as usize;
        let id = s.active_sketch.unwrap();
        s.document
            .edit_sketch(id, |sk| {
                for i in 0..k {
                    for j in 0..k {
                        sk.add_circle_center(
                            cad_math::Vec2::new(i as f64 * 12.0 + 1.0, j as f64 * 11.0 + 1.0),
                            1.5,
                        )
                        .unwrap();
                    }
                }
            })
            .unwrap();
        s.regenerate();
        let t = std::time::Instant::now();
        let r = run(
            &mut s,
            "model.extrude",
            json!({"distance": 10, "operation": "cut", "sketch": sk}),
        );
        eprintln!(
            "{n} holes: {:.1} ms ({})",
            t.elapsed().as_secs_f64() * 1e3,
            r["feature"]["status"]
        );
    }
}

/// The slow cut of `cut_time_by_hole_count` narrowed down: the same four
/// holes with and without faces coplanar with the plate's, in a big and a
/// small plate.
#[test]
#[ignore = "timing; run with --ignored --nocapture"]
fn cut_time_variants() {
    for (what, size, z0, depth) in [
        ("big plate, flush cut", [260.0, 245.0, 10.0], 0.0, 10.0),
        ("big plate, cut through", [260.0, 245.0, 10.0], -1.0, 12.0),
        ("small plate, flush cut", [40.0, 40.0, 10.0], 0.0, 10.0),
        ("small plate, cut through", [40.0, 40.0, 10.0], -1.0, 12.0),
    ] {
        let mut s = Session::new();
        run(
            &mut s,
            "model.box",
            json!({"corner": [-10, -10, 0], "size": size}),
        );
        let p = run(
            &mut s,
            "model.plane_offset",
            json!({"base": "XY", "distance": z0}),
        );
        let plane = p["feature"]["id"].as_u64().unwrap();
        let sk = run(&mut s, "sketch.create", json!({"plane": plane}))["sketch"]
            .as_u64()
            .unwrap();
        for (x, y) in [(1.0, 1.0), (13.0, 1.0), (1.0, 12.0), (13.0, 12.0)] {
            run(
                &mut s,
                "sketch.circle",
                json!({"center": [x, y], "radius": 1.5}),
            );
        }
        let t = std::time::Instant::now();
        let r = run(
            &mut s,
            "model.extrude",
            json!({"distance": depth, "operation": "cut", "sketch": sk}),
        );
        eprintln!(
            "{what}: {:.1} ms ({})",
            t.elapsed().as_secs_f64() * 1e3,
            r["feature"]["status"]
        );
    }
}

// ---------------------------------------------------------------------
// Profiles (PRO-01, PRO-02, PRO-06)
// ---------------------------------------------------------------------

#[test]
fn profiles_split_overlaps_keep_islands_and_skip_construction() {
    // PRO-01: two overlapping circles, two crescents and the lens.
    let mut s = Session::new();
    let sk = sketch_on(&mut s, "XY");
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [0, 0], "radius": 10}),
    );
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [10, 0], "radius": 10}),
    );
    let areas = profile_areas(&mut s);
    assert_eq!(areas.len(), 3, "{areas:?}");
    // Lens of two r = 10 circles 10 apart: 2 r² acos(d / 2r) - d/2 sqrt(4r² - d²).
    let lens = 2.0 * 100.0 * (0.5f64).acos() - 5.0 * (400.0f64 - 100.0).sqrt();
    assert!(close(areas[0], lens, 1e-6), "{areas:?} vs {lens}");
    assert!(close(areas[1], PI * 100.0 - lens, 1e-6));
    assert!(close(areas[2], PI * 100.0 - lens, 1e-6));
    // Nothing was trimmed: still two circles.
    let info = run(&mut s, "sketch.info", json!({}));
    let circles = info["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "circle")
        .count();
    assert_eq!(circles, 2);
    // Extruding all three profiles gives the union of the two discs.
    run(
        &mut s,
        "model.extrude",
        json!({"distance": 2, "sketch": sk}),
    );
    let v: f64 = volumes(&s).iter().sum();
    assert!(close(v, 2.0 * (2.0 * PI * 100.0 - lens), 2e-3), "{v}");

    // PRO-02: a rectangle with a circle inside, the ring and the disc;
    // picking both extrudes the whole rectangle.
    let mut s = Session::new();
    let sk = sketch_on(&mut s, "XY");
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [40, 30]}),
    );
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [20, 15], "radius": 5}),
    );
    let areas = profile_areas(&mut s);
    assert_eq!(areas.len(), 2);
    assert!(close(areas[0], PI * 25.0, 1e-6) && close(areas[1], 1200.0 - PI * 25.0, 1e-6));
    run(
        &mut s,
        "model.extrude",
        json!({"distance": 5, "sketch": sk, "profiles": [[2, 2]]}),
    );
    assert!(close(volumes(&s)[0], (1200.0 - PI * 25.0) * 5.0, 1e-3));
    run(&mut s, "document.undo", json!({}));
    run(
        &mut s,
        "model.extrude",
        json!({"distance": 5, "sketch": sk, "profiles": [[2, 2], [20, 15]]}),
    );
    let v: f64 = volumes(&s).iter().sum();
    assert!(close(v, 6000.0, 1e-3), "{v}");

    // PRO-06: a closed loop of construction lines is no profile; a
    // centerline loop is (PAL-03).
    let mut s = Session::new();
    sketch_on(&mut s, "XY");
    let r = run(
        &mut s,
        "sketch.polyline",
        json!({"points": [[0, 0], [10, 0], [10, 10], [0, 10]], "closed": true}),
    );
    run(
        &mut s,
        "sketch.construction",
        json!({"entities": r["entities"]}),
    );
    assert!(profile_areas(&mut s).is_empty());
    run(
        &mut s,
        "sketch.construction",
        json!({"entities": r["entities"], "construction": false}),
    );
    run(
        &mut s,
        "sketch.centerline",
        json!({"entities": r["entities"]}),
    );
    let areas = profile_areas(&mut s);
    assert!(
        areas.len() == 1 && close(areas[0], 100.0, 1e-9),
        "{areas:?}"
    );
    // Points bound nothing.
    run(&mut s, "sketch.point", json!({"at": [5, 5]}));
    assert_eq!(profile_areas(&mut s).len(), 1);
}

// ---------------------------------------------------------------------
// Invalid arguments
// ---------------------------------------------------------------------

#[test]
fn invalid_arguments_are_refused_and_change_nothing() {
    let bad: Vec<(&str, Value, &str)> = vec![
        ("sketch.point", json!({"at": [1]}), "[x, y]"),
        ("sketch.point", json!({}), "missing 'at'"),
        (
            "sketch.line",
            json!({"start": [0, 0], "end": [0, 0]}),
            "must differ",
        ),
        (
            "sketch.line",
            json!({"start": [0, 0], "end": [1e-9, 0]}),
            "must differ",
        ),
        (
            "sketch.line",
            json!({"start": [0, 0], "end": ["a", 0]}),
            "unknown parameter `a`",
        ),
        (
            "sketch.line",
            json!({"mode": "midpoint", "midpoint": [1, 1], "end": [1, 1]}),
            "differ",
        ),
        (
            "sketch.line",
            json!({"mode": "diagonal", "start": [0, 0], "end": [1, 1]}),
            "unknown line mode",
        ),
        (
            "sketch.polyline",
            json!({"points": [[0, 0], [0, 0]]}),
            "at least 2 distinct",
        ),
        (
            "sketch.polyline",
            json!({"points": [[0, 0], [10, 0]], "closed": true}),
            "at least 3 distinct",
        ),
        (
            "sketch.polyline",
            json!({"points": [[0, 0], [10, 0], [0, 0]], "closed": true}),
            "at least 3 distinct",
        ),
        (
            "sketch.rectangle",
            json!({"corner1": [0, 0], "corner2": [10, 0]}),
            "differ in x and y",
        ),
        (
            "sketch.rectangle",
            json!({"mode": "nope", "corner1": [0, 0], "corner2": [10, 5]}),
            "unknown rectangle mode",
        ),
        (
            "sketch.rectangle",
            json!({"mode": "three_point", "corner1": [0, 0], "corner2": [10, 0], "corner3": [5, 0]}),
            "on the first edge",
        ),
        (
            "sketch.rectangle",
            json!({"mode": "center", "center": [0, 0]}),
            "needs 'corner1'",
        ),
        (
            "sketch.circle",
            json!({"center": [0, 0]}),
            "'radius' or 'diameter'",
        ),
        (
            "sketch.circle",
            json!({"center": [0, 0], "diameter": -4}),
            "positive",
        ),
        (
            "sketch.circle",
            json!({"center": [0, 0], "radius": 1e-9}),
            "positive",
        ),
        (
            "sketch.circle",
            json!({"center": [0, 0], "radius": "30 deg"}),
            "expected a length, got an angle",
        ),
        (
            "sketch.circle",
            json!({"center": [0, 0], "radius": "Nope * 2"}),
            "unknown parameter `Nope`",
        ),
        (
            "sketch.circle",
            json!({"center": [0, 0], "radius": "inf"}),
            "finite",
        ),
        (
            "sketch.circle",
            json!({"mode": "three_point", "point1": [0, 0], "point2": [5, 0], "point3": [10, 0]}),
            "collinear",
        ),
        (
            "sketch.circle",
            json!({"mode": "two_tangent", "lines": [0], "radius": 3}),
            "two line ids",
        ),
        (
            "sketch.circle",
            json!({"mode": "two_tangent", "lines": [0, 0], "radius": 3}),
            "line",
        ),
        (
            "sketch.arc",
            json!({"start": [0, 0], "mid": [5, 0], "end": [10, 0]}),
            "collinear",
        ),
        (
            "sketch.arc",
            json!({"start": [10, 0], "end": [0, 10]}),
            "needs 'center' or 'mid'",
        ),
        (
            "sketch.arc",
            json!({"mode": "tangent", "curve": 0, "end": [5, 5]}),
            "line or an arc",
        ),
        (
            "sketch.arc",
            json!({"mode": "spiral", "start": [0, 0], "end": [1, 1]}),
            "unknown arc mode",
        ),
        (
            "sketch.polygon",
            json!({"center": [0, 0], "radius": 5, "sides": 2}),
            "3..360 sides",
        ),
        (
            "sketch.polygon",
            json!({"mode": "inscribed", "center": [0, 0], "radius": 5, "sides": 361}),
            "3 to 360 sides",
        ),
        (
            "sketch.polygon",
            json!({"mode": "inscribed", "center": [0, 0], "radius": 0, "sides": 6}),
            "positive",
        ),
        (
            "sketch.polygon",
            json!({"mode": "inscribed", "center": [0, 0], "sides": 6}),
            "needs 'radius'",
        ),
        (
            "sketch.polygon",
            json!({"mode": "edge", "point1": [0, 0], "point2": [0, 0], "sides": 5}),
            "positive",
        ),
        (
            "sketch.polygon",
            json!({"mode": "inscribed", "center": [0, 0], "radius": 5, "sides": 6, "rotation": "3 mm"}),
            "expected an angle, got a length",
        ),
        (
            "sketch.slot",
            json!({"start": [0, 0], "end": [10, 0], "width": 0}),
            "width must be positive",
        ),
        (
            "sketch.slot",
            json!({"start": [0, 0], "end": [0, 0], "width": 2}),
            "must differ",
        ),
        (
            "sketch.slot",
            json!({"mode": "overall", "start": [0, 0], "end": [5, 0], "width": 6}),
            "exceed its width",
        ),
        (
            "sketch.slot",
            json!({"mode": "center_point_arc", "center": [0, 0], "start": [2, 0], "end": [0, 2], "width": 6}),
            "half the slot width",
        ),
        (
            "sketch.slot",
            json!({"start": [0, 0], "end": [10, 0]}),
            "missing 'width'",
        ),
        (
            "sketch.ellipse",
            json!({"center": [0, 0], "major": [0, 0], "minor": 2}),
            "zero length",
        ),
        (
            "sketch.ellipse",
            json!({"center": [0, 0], "major": [10, 0], "minor": 2, "through": [1, 1]}),
            "not both",
        ),
        (
            "sketch.ellipse",
            json!({"center": [0, 0], "major": [10, 0]}),
            "'through'",
        ),
        (
            "sketch.ellipse",
            json!({"center": [0, 0], "major": [10, 0], "through": [5, 0]}),
            "major axis",
        ),
        (
            "sketch.ellipse",
            json!({"center": [0, 0], "major": [10, 0], "through": [12, 1]}),
            "beyond the ends",
        ),
        (
            "sketch.spline",
            json!({"points": [[0, 0]]}),
            "at least two points",
        ),
        (
            "sketch.spline",
            json!({"points": [[0, 0], [0, 0]]}),
            "distinct",
        ),
        (
            "sketch.spline",
            json!({"points": [[0, 0], [5, 5], [10, 0]], "mode": "control_point", "degree": 9}),
            "between 1 and 5",
        ),
        (
            "sketch.spline",
            json!({"points": [[0, 0], [5, 5]], "closed": true}),
            "at least 3",
        ),
        (
            "sketch.spline",
            json!({"points": [[0, 0], [5, 5]], "mode": "bezier"}),
            "unknown spline mode",
        ),
        (
            "sketch.conic",
            json!({"start": [0, 0], "end": [10, 0], "apex": [5, 0]}),
            "off the line",
        ),
        (
            "sketch.conic",
            json!({"start": [0, 0], "end": [10, 0], "apex": [5, 5], "rho": 1}),
            "between 0 and 1",
        ),
        (
            "sketch.text",
            json!({"content": "A", "corner": [0, 0], "corner2": [0, 0]}),
            "",
        ),
        (
            "sketch.line",
            json!({"start": [0, 0], "end": [10, 0], "sketch": 99}),
            "",
        ),
    ];
    let mut s = Session::new();
    sketch_on(&mut s, "XY");
    run(
        &mut s,
        "sketch.line",
        json!({"start": [20, 20], "end": [30, 20]}),
    );
    let entities = user_entities(&mut s);
    let mut wrong = Vec::new();
    for (name, args, says) in bad {
        let depth = s.document.undo_depth();
        let err = match execute(&mut s, name, &args) {
            Ok(v) => panic!("{name} {args}: accepted: {v}"),
            Err(e) => e.to_string(),
        };
        if !err.contains(says) {
            wrong.push(format!("{name} {args}: '{err}' does not say '{says}'"));
        }
        assert_eq!(s.document.undo_depth(), depth, "{name} {args}: undo step");
        assert_eq!(user_entities(&mut s), entities, "{name} {args}: entities");
        assert_solved(&mut s, name);
    }
    assert!(
        wrong.is_empty(),
        "{}",
        wrong.join(
            "
"
        )
    );
}

// ---------------------------------------------------------------------
// Sizes as expressions with units and parameters
// ---------------------------------------------------------------------

#[test]
fn sizes_take_expressions_with_units_and_parameters() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "W", "expression": "12 mm"}),
    );
    sketch_on(&mut s, "XY");
    let radius = |s: &mut Session, r: &Value| -> f64 {
        let id = r["entities"][0].as_u64().unwrap();
        let info = run(s, "sketch.info", json!({}));
        info["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap()["radius"]
            .as_f64()
            .unwrap()
    };
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"center": [0, 0], "radius": "0.5 in"}),
    );
    assert!(close(radius(&mut s, &r), 12.7, 1e-9));
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"center": [50, 0], "diameter": "W"}),
    );
    assert!(close(radius(&mut s, &r), 6.0, 1e-9));
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"center": [100, 0], "radius": "2 cm - W/4"}),
    );
    assert!(close(radius(&mut s, &r), 17.0, 1e-9));
    // A plain number in a string is millimetres, as a number is.
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"center": [150, 0], "radius": "4"}),
    );
    assert!(close(radius(&mut s, &r), 4.0, 1e-9));
    // The value is taken now: the circle does not follow the parameter.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "W", "expression": "40 mm"}),
    );
    let info = run(&mut s, "sketch.info", json!({}));
    assert!(
        info["constraints"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["kind"] != "diameter" && c["kind"] != "radius"),
        "no dimension was made"
    );
    // Slots, polygons (size and rotation) and ellipses too.
    let r = run(
        &mut s,
        "sketch.slot",
        json!({"start": [0, 50], "end": [30, 50], "width": "W / 4"}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 4);
    let areas = profile_areas(&mut s);
    let slot = 300.0 + PI * 25.0;
    assert!(areas.iter().any(|a| close(*a, slot, 1e-6)), "{areas:?}");
    run(
        &mut s,
        "sketch.polygon",
        json!({"mode": "inscribed", "center": [0, 100], "radius": "1 cm", "sides": 4, "rotation": "45 deg"}),
    );
    let info = run(&mut s, "sketch.info", json!({}));
    // A square of circumradius 10 whose first vertex is at 45°.
    let h = 10.0 * 0.5f64.sqrt();
    let corner = info["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "point")
        .any(|e| {
            let at = &e["at"];
            (at[0].as_f64().unwrap() - h).abs() < 1e-6
                && (at[1].as_f64().unwrap() - (100.0 + h)).abs() < 1e-6
        });
    assert!(corner, "the first vertex at 45°");
    let r = run(
        &mut s,
        "sketch.ellipse",
        json!({"center": [100, 100], "major": [120, 100], "minor": "W / 8"}),
    );
    let id = r["entities"][0].as_u64().unwrap();
    let info = run(&mut s, "sketch.info", json!({}));
    let e = info["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
        .unwrap()
        .clone();
    assert!(close(e["minor_radius"].as_f64().unwrap(), 5.0, 1e-9), "{e}");
    assert_solved(&mut s, "expressions");
    // In an inch document bare text is inches; JSON numbers stay mm.
    run(
        &mut s,
        "document.set_settings",
        json!({"settings": {"length_unit": "in"}}),
    );
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"center": [0, 200], "radius": "1"}),
    );
    assert!(close(radius(&mut s, &r), 25.4, 1e-9));
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"center": [60, 200], "radius": 1}),
    );
    assert!(close(radius(&mut s, &r), 1.0, 1e-9));
}

// ---------------------------------------------------------------------
// Arbitrary arguments
// ---------------------------------------------------------------------

#[test]
fn creation_commands_survive_arbitrary_arguments() {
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
        "sketch.point",
        "sketch.line",
        "sketch.rectangle",
        "sketch.circle",
        "sketch.arc",
        "sketch.polyline",
        "sketch.polygon",
        "sketch.spline",
        "sketch.slot",
        "sketch.ellipse",
        "sketch.conic",
        "sketch.text",
    ];
    const TEXTS: [&str; 3] = ["A", "", "Hi there"];
    let modes = [
        Value::Null,
        json!("two_point"),
        json!("midpoint"),
        json!("three_point"),
        json!("center"),
        json!("center_diameter"),
        json!("two_tangent"),
        json!("three_tangent"),
        json!("tangent"),
        json!("center_point"),
        json!("inscribed"),
        json!("circumscribed"),
        json!("edge"),
        json!("overall"),
        json!("three_point_arc"),
        json!("center_point_arc"),
        json!("control_point"),
        json!("bogus"),
    ];
    for seed in 1..=40u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut s = Session::new();
        sketch_on(&mut s, "XY");
        run(
            &mut s,
            "sketch.polyline",
            json!({"points": [[0, 0], [20, 0], [20, 10], [0, 10]], "closed": true}),
        );
        run(
            &mut s,
            "sketch.arc",
            json!({"start": [30, 0], "end": [30, 10], "mid": [35, 5]}),
        );
        for _ in 0..50 {
            let name = names[rng.pick(names.len())];
            // Mostly near the existing geometry, sometimes the same spot
            // twice, sometimes absurd.
            let pt = |rng: &mut Rng| -> Value {
                match rng.pick(14) {
                    0 => json!([0, 0]),
                    1 => json!([1e12, -1e12]),
                    2 => json!(["x", 1]),
                    3 => json!([20, 0]),
                    _ => json!([
                        (rng.unit() * 40.0 - 5.0).round() / 2.0,
                        (rng.unit() * 30.0 - 5.0).round() / 2.0
                    ]),
                }
            };
            let num = |rng: &mut Rng| -> Value {
                match rng.pick(10) {
                    0 => json!(0),
                    1 => json!(-1.5),
                    2 => json!("2 mm * 3"),
                    3 => json!("nonsense"),
                    4 => json!(1e12),
                    5 => json!("45 deg"),
                    _ => json!(rng.unit() * 8.0),
                }
            };
            let id = |rng: &mut Rng| -> Value {
                match rng.pick(6) {
                    0 => json!(9999),
                    1 => json!(-3),
                    _ => json!(rng.pick(16)),
                }
            };
            let args = json!({
                "mode": modes[rng.pick(modes.len())],
                "at": pt(&mut rng), "start": pt(&mut rng), "end": pt(&mut rng),
                "mid": pt(&mut rng), "midpoint": pt(&mut rng), "center": pt(&mut rng),
                "corner1": pt(&mut rng), "corner2": pt(&mut rng), "corner3": pt(&mut rng),
                "point1": pt(&mut rng), "point2": pt(&mut rng), "point3": pt(&mut rng),
                "major": pt(&mut rng), "through": if rng.pick(2) == 0 { pt(&mut rng) } else { Value::Null },
                "apex": pt(&mut rng),
                "points": [pt(&mut rng), pt(&mut rng), pt(&mut rng)],
                "radius": num(&mut rng), "width": num(&mut rng),
                "minor": if rng.pick(2) == 0 { num(&mut rng) } else { Value::Null },
                "sides": rng.pick(9), "rotation": num(&mut rng),
                "rho": rng.unit() * 1.4 - 0.2,
                "degree": rng.pick(7),
                "closed": rng.pick(3) == 0,
                "right": rng.pick(2) == 0,
                "lines": [id(&mut rng), id(&mut rng), id(&mut rng)],
                "curve": id(&mut rng),
                "construction": rng.pick(4) == 0,
                // Text: a frame from two corners, or a path curve.
                "content": TEXTS[rng.pick(3)],
                "corner": pt(&mut rng), "corner2": pt(&mut rng),
                "height": num(&mut rng),
                "path": if rng.pick(4) == 0 { id(&mut rng) } else { Value::Null },
            });
            let depth = s.document.undo_depth();
            match execute(&mut s, name, &args) {
                Ok(v) => {
                    assert!(v["sketch"].is_number(), "{name} {args}: {v}");
                    assert_eq!(s.document.undo_depth(), depth + 1, "{name} {args}");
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
                        assert!(
                            p.iter().all(|x| x.as_f64().is_some_and(f64::is_finite)),
                            "{name} {args}: {e}"
                        );
                    }
                }
                // No line of zero length.
                if e["kind"] == "line" {
                    let (a, b) = (&e["from"], &e["to"]);
                    let d = (a[0].as_f64().unwrap() - b[0].as_f64().unwrap())
                        .hypot(a[1].as_f64().unwrap() - b[1].as_f64().unwrap());
                    assert!(d > 1e-7, "{name} {args}: a line of no length {e}");
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Entering and leaving; planes
// ---------------------------------------------------------------------

#[test]
fn sketches_on_every_kind_of_plane_extrude_where_they_should() {
    let mut s = Session::new();
    // Origin planes: the profile's normal is the plane's.
    for (plane, axis) in [("XY", 2), ("YZ", 0), ("ZX", 1), ("XZ", 1)] {
        let sk = sketch_on(&mut s, plane);
        run(
            &mut s,
            "sketch.circle",
            json!({"center": [30, 30], "radius": 2}),
        );
        let r = run(
            &mut s,
            "model.extrude",
            json!({"distance": 3, "sketch": sk}),
        );
        let body = r["feature"]["created"][0].as_str().unwrap().to_string();
        let info = run(&mut s, "body.info", json!({"body": body}));
        // (The box is padded by a few micrometres.)
        let (lo, hi) = (&info["bbox"]["min"], &info["bbox"]["max"]);
        let extent = hi[axis].as_f64().unwrap() - lo[axis].as_f64().unwrap();
        assert!((extent - 3.0).abs() < 1e-2, "{plane}: {info}");
        for v in volumes(&s) {
            assert!(close(v, PI * 12.0, 1e-3), "{plane}: {v}");
        }
    }
    // An unknown plane is refused without a new feature.
    let n = s.document.features().len();
    let err = execute(&mut s, "sketch.create", &json!({"plane": "QQ"})).unwrap_err();
    assert!(err.to_string().contains("plane"), "{err}");
    assert_eq!(s.document.features().len(), n);
    // A construction plane: 10 mm above XY.
    let p = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 10}),
    );
    let plane = p["feature"]["id"].as_u64().unwrap();
    let r = run(
        &mut s,
        "sketch.create",
        json!({"plane": plane, "name": "Up"}),
    );
    let up = r["sketch"].as_u64().unwrap();
    assert_eq!(
        s.document
            .feature(cad_doc::FeatureId(up as u32))
            .unwrap()
            .name,
        "Up"
    );
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [100, 100], "corner2": [110, 105]}),
    );
    let r = run(
        &mut s,
        "model.extrude",
        json!({"distance": 2, "sketch": up}),
    );
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let info = run(&mut s, "body.info", json!({"body": body}));
    assert!(
        (info["bbox"]["min"][2].as_f64().unwrap() - 10.0).abs() < 1e-2,
        "{info}"
    );
    // Edit Sketch and Finish: the sketch becomes active and is left again.
    run(&mut s, "sketch.activate", json!({"id": up}));
    assert_eq!(s.active_sketch, Some(cad_doc::FeatureId(up as u32)));
    let r = run(&mut s, "sketch.finish", json!({}));
    assert_eq!(r["sketch"], up);
    assert!(s.active_sketch.is_none());
    // Edit Sketch of a feature that is not a sketch is refused.
    assert!(execute(&mut s, "sketch.activate", &json!({"id": plane})).is_err());
}

#[test]
fn a_sketch_on_a_face_cuts_the_body_and_follows_it_through_the_timeline() {
    let mut s = Session::new();
    // A 40 × 30 × 10 plate.
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [40, 30, 10]}),
    );
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let faces = run(&mut s, "body.faces", json!({"body": body}));
    let top = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["normal"][2].as_f64().unwrap() > 0.99)
        .unwrap()["name"]
        .as_str()
        .unwrap()
        .to_string();
    let sk = sketch_on(&mut s, &format!("{body}/{top}"));
    // Every create command on the face: a slot, a hexagon, an ellipse, a
    // circle and a rectangle, cut 4 deep.
    run(
        &mut s,
        "sketch.slot",
        json!({"start": [5, 5], "end": [15, 5], "width": 4}),
    );
    run(
        &mut s,
        "sketch.polygon",
        json!({"mode": "inscribed", "center": [30, 8], "radius": 4, "sides": 6}),
    );
    run(
        &mut s,
        "sketch.ellipse",
        json!({"center": [10, 20], "major": [15, 20], "minor": 3}),
    );
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [30, 22], "radius": 3}),
    );
    run(
        &mut s,
        "sketch.rectangle",
        json!({"mode": "center", "center": [20, 15], "corner1": [22, 17]}),
    );
    let areas = profile_areas(&mut s);
    assert_eq!(areas.len(), 5, "{areas:?}");
    let cut: f64 = areas.iter().sum();
    let expected_cut = 40.0 + PI * 4.0 + 1.5 * 3f64.sqrt() * 16.0 + PI * 15.0 + PI * 9.0 + 16.0;
    assert!(close(cut, expected_cut, 1e-6), "{cut} vs {expected_cut}");
    let r = run(
        &mut s,
        "model.extrude",
        json!({"distance": -4, "operation": "cut", "sketch": sk}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let full = 40.0 * 30.0 * 10.0;
    let v = volumes(&s);
    assert_eq!(v.len(), 1);
    assert!(close(v[0], full - 4.0 * expected_cut, 2e-3), "{v:?}");
    // Regeneration from scratch gives the same body.
    run(&mut s, "document.regenerate", json!({}));
    assert!(close(volumes(&s)[0], v[0], 1e-9));
    // Rolled back before the sketch: the plate alone; forward again: cut.
    run(&mut s, "document.rollback", json!({"count": 1}));
    assert!(close(volumes(&s)[0], full, 1e-6));
    run(&mut s, "document.rollback", json!({}));
    assert!(close(volumes(&s)[0], v[0], 1e-9));
    // Save, reopen: the same sketch and the same body.
    let dir = std::env::temp_dir().join(format!(
        "deuteriumcad-audit-sketch-create-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("plate.cadt");
    let info_before = run(&mut s, "sketch.info", json!({"sketch": sk}));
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
    let info_after = run(&mut t, "sketch.info", json!({"sketch": sk}));
    assert_eq!(info_before["entities"], info_after["entities"]);
    assert_eq!(info_before["constraints"], info_after["constraints"]);
    assert_eq!(info_before["profiles"], info_after["profiles"]);
    assert!(close(volumes(&t)[0], v[0], 1e-9));
    let _ = std::fs::remove_dir_all(&dir);
    // Edit Sketch later: a sixth hole goes through with the cut.
    run(&mut s, "sketch.activate", json!({"id": sk}));
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [35, 15], "diameter": "3 mm"}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let v2 = volumes(&s)[0];
    assert!(close(v2, v[0] - 4.0 * PI * 2.25, 2e-3), "{v2}");
    // Redefine the sketch plane (feature.edit plane): the cut moves to the
    // bottom face plane (XY), cutting from z = 0 downwards into nothing:
    // the body is whole again.
    run(
        &mut s,
        "feature.edit",
        json!({"id": sk, "changes": {"plane": "XY"}}),
    );
    let v3 = volumes(&s);
    assert!(close(v3[0], full, 1e-6), "{v3:?}");
    run(&mut s, "document.undo", json!({}));
    assert!(close(volumes(&s)[0], v2, 1e-9));
}

#[test]
fn creation_in_a_sketch_that_is_not_active_and_construction_geometry() {
    let mut s = Session::new();
    let a = sketch_on(&mut s, "XY");
    run(&mut s, "sketch.finish", json!({}));
    // `sketch` names the target; nothing needs to be active.
    let r = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [10, 10], "sketch": a, "construction": true}),
    );
    assert_eq!(r["sketch"], a);
    assert_eq!(r["profiles"], 0, "construction bounds no profile");
    assert!(s.active_sketch.is_none());
    let r = run(
        &mut s,
        "sketch.point",
        json!({"at": [5, 5], "sketch": a, "construction": true}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 1);
    // A sketch selected in the browser is the target when none is named.
    s.selection.features = vec![cad_doc::FeatureId(a as u32)];
    let r = run(
        &mut s,
        "sketch.circle",
        json!({"center": [5, 5], "radius": 2}),
    );
    assert_eq!(r["sketch"], a);
    assert_eq!(r["profiles"], 1);
    // A feature id that is not a sketch is refused.
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [50, 0, 0], "size": [1, 1, 1]}),
    );
    let bx = r["feature"]["id"].as_u64().unwrap();
    let err = execute(
        &mut s,
        "sketch.line",
        &json!({"start": [0, 0], "end": [1, 1], "sketch": bx}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("sketch"), "{err}");
}

// ---------------------------------------------------------------------
// Redefine Sketch Plane (`feature.edit {plane}` on a sketch)
// ---------------------------------------------------------------------

/// A 60 × 40 × 5 plate extruded from a sketch on XY: the sketch and the
/// body.
fn plate(s: &mut Session) -> (u64, String) {
    let sk = sketch_on(s, "XY");
    run(
        s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [60, 40]}),
    );
    let r = run(s, "model.extrude", json!({"distance": 5, "sketch": sk}));
    (sk, r["feature"]["created"][0].as_str().unwrap().to_string())
}

/// The `body/face` reference of the face of `body` whose normal has
/// z = `nz` (1: the top).
fn face_of(s: &mut Session, body: &str, nz: f64) -> String {
    let faces = run(s, "body.faces", json!({"body": body}));
    let name = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| (f["normal"][2].as_f64().unwrap() - nz).abs() < 1e-9)
        .unwrap_or_else(|| panic!("no face with normal z {nz}: {faces}"))["name"]
        .as_str()
        .unwrap()
        .to_string();
    format!("{body}/{name}")
}

fn status_of(s: &Session, id: u64) -> cad_doc::FeatureStatus {
    s.document.status(cad_doc::FeatureId(id as u32))
}

#[test]
fn redefine_sketch_plane_refuses_a_plane_built_later_and_changes_nothing() {
    let mut s = Session::new();
    let (sk, body) = plate(&mut s);
    let top = face_of(&mut s, &body, 1.0);
    // Something to redo: the refusal must leave the redo stack alone.
    run(&mut s, "sketch.activate", json!({"id": sk}));
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [30, 20], "radius": 4}),
    );
    run(&mut s, "document.undo", json!({}));
    run(&mut s, "sketch.finish", json!({}));
    assert!(s.document.can_redo());
    let depth = s.document.undo_depth();
    let full = 60.0 * 40.0 * 5.0;
    // The plate's own top face: its body comes from this sketch.
    let err = execute(
        &mut s,
        "feature.edit",
        &json!({"id": sk, "changes": {"plane": top}}),
    )
    .unwrap_err();
    assert!(matches!(err, ApiError::InvalidParam(_)), "{err:?}");
    assert!(err.to_string().contains("later in the timeline"), "{err}");
    // A construction plane made after the sketch.
    let p = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 10}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    run(&mut s, "document.undo", json!({}));
    run(&mut s, "document.redo", json!({}));
    let depth_p = s.document.undo_depth();
    let err = execute(
        &mut s,
        "feature.edit",
        &json!({"id": sk, "changes": {"plane": p}}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("later in the timeline"), "{err}");
    assert_eq!(s.document.undo_depth(), depth_p);
    // A plane feature that does not exist.
    let err = execute(
        &mut s,
        "feature.edit",
        &json!({"id": sk, "changes": {"plane": 999}}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("does not exist"), "{err}");
    // Nothing changed: the sketch is fine, the plate whole.
    assert_ne!(status_of(&s, sk), cad_doc::FeatureStatus::Error);
    assert!(close(volumes(&s)[0], full, 1e-9));
    run(&mut s, "document.undo", json!({}));
    assert_eq!(s.document.undo_depth(), depth);
    // The redo entry from before the refusals is still there.
    assert!(s.document.can_redo());
}

#[test]
fn redefine_sketch_plane_rolls_back_a_plane_the_sketch_cannot_solve_on() {
    let mut s = Session::new();
    // A cylinder first, then a sketch with a rectangle extruded.
    let a = sketch_on(&mut s, "XY");
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [100, 0], "radius": 5}),
    );
    let r = run(&mut s, "model.extrude", json!({"distance": 8, "sketch": a}));
    let cyl = r["feature"]["created"][0].as_str().unwrap().to_string();
    let b = sketch_on(&mut s, "XY");
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [10, 10]}),
    );
    run(&mut s, "model.extrude", json!({"distance": 2, "sketch": b}));
    let before = volumes(&s);
    // The cylinder's side is made before the sketch, but is not planar:
    // the sketch would fail on it, so the edit is taken back.
    let faces = run(&mut s, "body.faces", json!({"body": cyl}));
    let side = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["normal"][2].as_f64().unwrap().abs() < 0.5)
        .map(|f| format!("{cyl}/{}", f["name"].as_str().unwrap()))
        .unwrap_or_else(|| panic!("no side face: {faces}"));
    let depth = s.document.undo_depth();
    let err = execute(
        &mut s,
        "feature.edit",
        &json!({"id": b, "changes": {"plane": side}}),
    )
    .unwrap_err();
    assert!(matches!(err, ApiError::InvalidParam(_)), "{err:?}");
    assert!(err.to_string().contains("not planar"), "{err}");
    assert!(err.to_string().contains("nothing was changed"), "{err}");
    assert_eq!(s.document.undo_depth(), depth);
    assert!(!s.document.can_redo(), "the bad edit cannot come back");
    assert_eq!(status_of(&s, b), cad_doc::FeatureStatus::Ok);
    assert_eq!(volumes(&s), before);
    // A redo does nothing either.
    assert!(execute(&mut s, "document.redo", &json!({})).is_err() || volumes(&s) == before);
    assert_eq!(status_of(&s, b), cad_doc::FeatureStatus::Ok);
    // The cylinder's top face is fine: the sketch moves up there.
    let top = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["normal"][2].as_f64().unwrap() > 0.9)
        .map(|f| format!("{cyl}/{}", f["name"].as_str().unwrap()))
        .unwrap();
    run(
        &mut s,
        "feature.edit",
        json!({"id": b, "changes": {"plane": top}}),
    );
    assert_eq!(s.document.undo_depth(), depth + 1, "one undo step");
    assert_eq!(status_of(&s, b), cad_doc::FeatureStatus::Ok);
    let v = volumes(&s);
    assert_eq!(v.len(), 2);
    assert!(
        close(v[0], 200.0, 1e-9) && close(v[1], PI * 25.0 * 8.0, 1e-3),
        "{v:?}"
    );
}

#[test]
fn redefine_sketch_plane_repairs_a_sketch_that_had_failed() {
    let mut s = Session::new();
    let (_plate, body) = plate(&mut s);
    let top = face_of(&mut s, &body, 1.0);
    // A sketch on the plate's top face, with a hole cut through the plate.
    let hole = sketch_on(&mut s, &top);
    run(
        &mut s,
        "sketch.circle",
        json!({"center": [30, 20], "radius": 3}),
    );
    run(&mut s, "sketch.finish", json!({}));
    // Suppress the plate: the face sketch has no face to stand on.
    let plate_feature = s.document.features()[1].id;
    run(
        &mut s,
        "feature.suppress",
        json!({"id": plate_feature.0, "suppressed": true}),
    );
    assert_eq!(status_of(&s, hole), cad_doc::FeatureStatus::Error);
    // Moving it to XY repairs it (a failing sketch can always be moved).
    run(
        &mut s,
        "feature.edit",
        json!({"id": hole, "changes": {"plane": "XY"}}),
    );
    assert_eq!(status_of(&s, hole), cad_doc::FeatureStatus::Ok);
}

// ---------------------------------------------------------------------
// The creation guards: Text, and a sketch that already fails
// ---------------------------------------------------------------------

#[test]
fn text_far_out_is_refused_like_the_other_shapes() {
    let mut s = Session::new();
    sketch_on(&mut s, "XY");
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [10, 10]}),
    );
    let depth = s.document.undo_depth();
    let params = s.document.parameters().items.len();
    let err = execute(
        &mut s,
        "sketch.text",
        &json!({"content": "far", "corner": [0, 0], "corner2": [1e12, 1e12]}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("across"), "{err}");
    assert_eq!(s.document.undo_depth(), depth);
    assert_eq!(s.document.parameters().items.len(), params, "no TextHeight");
    // Text of a sensible size goes in, one undo step.
    let r = run(
        &mut s,
        "sketch.text",
        json!({"content": "ok", "corner": [0, 20], "corner2": [30, 30]}),
    );
    assert!(r["text"].is_u64(), "{r}");
    assert_eq!(s.document.undo_depth(), depth + 1);
    assert_solved(&mut s, "text");
}

#[test]
fn creating_in_a_sketch_that_already_conflicts_keeps_it_no_worse() {
    let mut s = Session::new();
    let sk = sketch_on(&mut s, "XY");
    let l = run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [10, 0]}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    // Two lengths on one line (the command refuses that; written directly).
    let id = cad_doc::FeatureId(sk as u32);
    let le = cad_sketch::EntityId(l as u32);
    s.document
        .edit_sketch(id, |k| {
            k.add_constraint(cad_sketch::ConstraintKind::Length(le, 10.0));
            k.add_constraint(cad_sketch::ConstraintKind::Length(le, 25.0));
        })
        .unwrap();
    s.regenerate();
    let solve = |s: &mut Session| run(s, "sketch.info", json!({}))["solve"].clone();
    let before = solve(&mut s);
    assert_eq!(before["status"], "Conflicting", "{before}");
    // A separate shape goes in and the sketch fails as it did.
    let depth = s.document.undo_depth();
    let r = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [50, 50], "corner2": [60, 55]}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 4);
    assert_eq!(s.document.undo_depth(), depth + 1);
    let after = solve(&mut s);
    assert_eq!(after["status"], before["status"], "{after}");
    let violated = |v: &Value| v["violated"].as_array().map_or(0, |a| a.len());
    assert!(violated(&after) <= violated(&before), "{before} -> {after}");
}

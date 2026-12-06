//! Audit of the sketch modify tools, the constraints, the dimensions and the
//! solver through the command API (`docs/audits/audit-sketch-modify-constrain.md`).
//!
//! Every command of the area runs on a realistic model (a part extruded from
//! a parametric sketch, and a working sketch full of other geometry) with
//! valid arguments, with expressions and units, and with invalid arguments,
//! and also on an empty document. A valid run must be one undo step that
//! undoes and redoes exactly, survive a save and reopen, leave every body
//! valid and the sketch solved; an invalid run must fail without changing
//! anything or leaving an undo step.
//!
//! `cargo test -p cad-api audit_sketch_modify -- --nocapture` prints the
//! table with the time of each command on the realistic model.

use super::run;
use crate::{Session, execute};
use cad_doc::FeatureId;
use serde_json::{Value, json};
use std::time::Instant;

/// The ids a case needs: what its setup made.
#[derive(Default, Clone, Debug)]
struct Ids {
    lines: Vec<u64>,
    points: Vec<u64>,
    circles: Vec<u64>,
    constraints: Vec<u64>,
    pattern: Option<u64>,
}

/// The realistic model: a 60 × 40 plate extruded 10 from a fully
/// dimensioned sketch (its width the user parameter `W`), and an active
/// working sketch with a dimensioned slot, a bolt circle of holes, a
/// construction centreline and a free spline. Returns the session and the
/// working sketch.
fn model() -> (Session, u64) {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "W", "expression": "60 mm"}),
    );
    run(
        &mut s,
        "parameter.set",
        json!({"name": "T", "expression": "4 mm"}),
    );
    run(
        &mut s,
        "parameter.set",
        json!({"name": "K", "expression": "2"}),
    );
    let base = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    let r = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [60, 40]}),
    );
    let lines: Vec<u64> = r["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_u64)
        .collect();
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [lines[0]], "value": "W"}),
    );
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [lines[1]], "value": 40}),
    );
    run(&mut s, "sketch.finish", json!({}));
    run(
        &mut s,
        "model.extrude",
        json!({"sketch": base, "distance": 10}),
    );
    let work = run(
        &mut s,
        "sketch.create",
        json!({"plane": "XY", "name": "Work"}),
    )["sketch"]
        .as_u64()
        .unwrap();
    // Background geometry every case shares: a slot, holes on a bolt circle,
    // a construction centreline and a spline.
    run(
        &mut s,
        "sketch.slot",
        json!({"start": [-80, -40], "end": [-60, -40], "width": 8}),
    );
    for k in 0..6 {
        let a = k as f64 * std::f64::consts::TAU / 6.0;
        let r = run(
            &mut s,
            "sketch.circle",
            json!({"center": [-70.0 + 15.0 * a.cos(), 30.0 + 15.0 * a.sin()], "radius": 2.5}),
        );
        let c = r["entities"][0].as_u64().unwrap();
        run(
            &mut s,
            "sketch.constrain",
            json!({"kind": "diameter", "entities": [c], "value": 5}),
        );
    }
    let cl = run(
        &mut s,
        "sketch.line",
        json!({"start": [-100, 0], "end": [-100, 60]}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "sketch.construction",
        json!({"entities": [cl], "construction": true}),
    );
    run(
        &mut s,
        "sketch.spline",
        json!({"points": [[-120, -60], [-110, -50], [-100, -62], [-90, -48]]}),
    );
    (s, work)
}

fn info(s: &mut Session, sketch: u64) -> Value {
    run(s, "sketch.info", json!({ "sketch": sketch }))
}

/// The sketch feature's definition, to compare states by.
fn def(s: &Session, sketch: u64) -> Value {
    serde_json::to_value(&s.document.feature(FeatureId(sketch as u32)).unwrap().kind).unwrap()
}

fn created(r: &Value) -> Vec<u64> {
    r["entities"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default()
}

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) -> u64 {
    created(&run(s, "sketch.line", json!({"start": a, "end": b})))[0]
}

fn polyline(s: &mut Session, pts: &[[f64; 2]], closed: bool) -> Vec<u64> {
    created(&run(
        s,
        "sketch.polyline",
        json!({"points": pts, "closed": closed}),
    ))
}

fn circle(s: &mut Session, c: [f64; 2], r: f64) -> u64 {
    created(&run(s, "sketch.circle", json!({"center": c, "radius": r})))[0]
}

fn point(s: &mut Session, at: [f64; 2]) -> u64 {
    created(&run(s, "sketch.point", json!({ "at": at })))[0]
}

/// The point ids of a line.
fn ends(s: &mut Session, sketch: u64, l: u64) -> (u64, u64) {
    let i = info(s, sketch);
    let e = i["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == l)
        .unwrap()
        .clone();
    (e["start"].as_u64().unwrap(), e["end"].as_u64().unwrap())
}

/// One command of the area: how to set it up on the realistic model, valid
/// arguments, invalid ones (each must fail and change nothing) and a check
/// of the valid result.
struct Case {
    command: &'static str,
    what: &'static str,
    setup: fn(&mut Session, u64) -> Ids,
    valid: fn(&Ids) -> Value,
    invalid: fn(&Ids) -> Vec<Value>,
    check: fn(&mut Session, u64, &Ids, &Value) -> Result<(), String>,
}

fn ok(_: &mut Session, _: u64, _: &Ids, _: &Value) -> Result<(), String> {
    Ok(())
}

fn corner(s: &mut Session, _: u64) -> Ids {
    Ids {
        lines: polyline(s, &[[130.0, 0.0], [100.0, 0.0], [100.0, 25.0]], false),
        ..Ids::default()
    }
}

fn crossed(s: &mut Session, _: u64) -> Ids {
    let a = line(s, [100.0, 50.0], [160.0, 50.0]);
    let b = line(s, [115.0, 40.0], [115.0, 60.0]);
    let c = line(s, [145.0, 40.0], [145.0, 60.0]);
    Ids {
        lines: vec![a, b, c],
        ..Ids::default()
    }
}

fn short_of(s: &mut Session, _: u64) -> Ids {
    let a = line(s, [100.0, 80.0], [130.0, 80.0]);
    let b = line(s, [150.0, 70.0], [150.0, 90.0]);
    Ids {
        lines: vec![a, b],
        ..Ids::default()
    }
}

fn square(s: &mut Session, _: u64) -> Ids {
    Ids {
        lines: polyline(
            s,
            &[
                [100.0, 100.0],
                [120.0, 100.0],
                [120.0, 120.0],
                [100.0, 120.0],
            ],
            true,
        ),
        ..Ids::default()
    }
}

fn hole_and_axis(s: &mut Session, _: u64) -> Ids {
    let c = circle(s, [110.0, 150.0], 3.0);
    let axis = line(s, [125.0, 130.0], [125.0, 170.0]);
    Ids {
        lines: vec![axis],
        circles: vec![c],
        ..Ids::default()
    }
}

fn pattern_of_holes(s: &mut Session, _: u64) -> Ids {
    let c = circle(s, [100.0, 200.0], 2.0);
    let r = run(
        s,
        "sketch.pattern_rectangular",
        json!({"entities": [c], "count": 3, "spacing": 8}),
    );
    Ids {
        circles: vec![c],
        pattern: r["pattern"].as_u64(),
        ..Ids::default()
    }
}

fn two_lines_apart(s: &mut Session, _: u64) -> Ids {
    let a = line(s, [100.0, 250.0], [120.0, 250.0]);
    let b = line(s, [130.0, 260.0], [150.0, 260.0]);
    Ids {
        lines: vec![a, b],
        ..Ids::default()
    }
}

fn nearly_square(s: &mut Session, _: u64) -> Ids {
    // A hand-drawn rectangle: corners a hair apart, sides a hair off.
    let a = line(s, [200.0, 0.0], [230.0, 0.001]);
    let b = line(s, [230.004, 0.003], [230.0, 20.0]);
    let c = line(s, [230.0, 20.0], [200.0, 20.002]);
    let d = line(s, [200.0, 20.0], [200.003, 0.004]);
    Ids {
        lines: vec![a, b, c, d],
        ..Ids::default()
    }
}

fn free_rectangle(s: &mut Session, _: u64) -> Ids {
    let r = run(
        s,
        "sketch.rectangle",
        json!({"corner1": [200, 50], "corner2": [230, 70]}),
    );
    Ids {
        lines: created(&r),
        ..Ids::default()
    }
}

fn dimensioned_line(s: &mut Session, sketch: u64) -> Ids {
    let l = line(s, [200.0, 100.0], [230.0, 100.0]);
    let r = run(
        s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l], "value": 30}),
    );
    let (a, b) = ends(s, sketch, l);
    Ids {
        lines: vec![l],
        points: vec![a, b],
        constraints: vec![r["constraint"].as_u64().unwrap()],
        ..Ids::default()
    }
}

fn dimensioned_circle(s: &mut Session, _: u64) -> Ids {
    let c = circle(s, [200.0, 150.0], 5.0);
    let r = run(
        s,
        "sketch.constrain",
        json!({"kind": "radius", "entities": [c], "value": 5}),
    );
    Ids {
        circles: vec![c],
        constraints: vec![r["constraint"].as_u64().unwrap()],
        ..Ids::default()
    }
}

fn free_point(s: &mut Session, _: u64) -> Ids {
    Ids {
        points: vec![point(s, [200.0, 200.0])],
        ..Ids::default()
    }
}

/// The entities of a case's geometry are where the check expects them.
fn sketch_entity(s: &mut Session, sketch: u64, id: u64) -> Option<Value> {
    info(s, sketch)["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
        .cloned()
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            command: "sketch.fillet",
            what: "two lines at a corner, radius in cm",
            setup: corner,
            valid: |i| json!({"entities": [i.lines[0], i.lines[1]], "radius": "0.5 cm"}),
            invalid: |i| {
                vec![
                    json!({"entities": [i.lines[0], i.lines[1]], "radius": -1}),
                    json!({"entities": [i.lines[0], i.lines[1]], "radius": 0}),
                    json!({"entities": [i.lines[0], i.lines[1]], "radius": "2*nope"}),
                    json!({"entities": [i.lines[0], i.lines[1]], "radius": "30 deg"}),
                    json!({"entities": [i.lines[0], i.lines[1]], "radius": 500}),
                    json!({"entities": [i.lines[0], 999_999], "radius": 2}),
                    json!({"entities": [i.lines[0]], "radius": 2}),
                    json!({"radius": 2}),
                ]
            },
            check: |s, sk, _, r| {
                let arc = r["arc"].as_u64().ok_or("no arc")?;
                let e = sketch_entity(s, sk, arc).ok_or("arc missing")?;
                let rad = e["radius"].as_f64().unwrap_or(0.0);
                ((rad - 5.0).abs() < 1e-6)
                    .then_some(())
                    .ok_or(format!("radius {rad}"))
            },
        },
        Case {
            command: "sketch.chamfer",
            what: "two distances, one a parameter",
            setup: corner,
            valid: |i| json!({"entities": [i.lines[0], i.lines[1]], "type": "two_distances", "distance": "T", "distance2": 3}),
            invalid: |i| {
                vec![
                    json!({"entities": [i.lines[0], i.lines[1]], "type": "bogus", "distance": 2}),
                    json!({"entities": [i.lines[0], i.lines[1]], "distance": 0}),
                    json!({"entities": [i.lines[0], i.lines[1]], "distance": 1000}),
                    json!({"entities": [i.lines[0], i.lines[1]], "type": "distance_angle", "distance": 2, "angle": "3 mm"}),
                    json!({"entities": [i.lines[0], i.lines[1]], "type": "distance_angle", "distance": 2, "angle": 180}),
                    json!({"entities": [i.lines[0]], "distance": 2}),
                ]
            },
            check: ok,
        },
        Case {
            command: "sketch.trim",
            what: "the span between two crossings",
            setup: crossed,
            valid: |i| json!({"entity": i.lines[0], "at": [130, 50]}),
            invalid: |_| {
                vec![
                    json!({"at": [5000, 5000]}),
                    json!({"entity": 999_999, "at": [130, 50]}),
                    json!({}),
                    json!({"at": "here"}),
                ]
            },
            check: |s, sk, i, _| {
                let n = info(s, sk)["entities"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|e| e["kind"] == "line" && e["from"][1] == 50.0 && e["to"][1] == 50.0)
                    .count();
                let _ = i;
                (n == 2).then_some(()).ok_or(format!("{n} pieces"))
            },
        },
        Case {
            command: "sketch.extend",
            what: "a line up to the next one",
            setup: short_of,
            valid: |i| json!({"entity": i.lines[0], "at": [129, 80]}),
            invalid: |i| {
                vec![
                    json!({"entity": 999_999, "at": [129, 80]}),
                    json!({"at": [5000, 5000]}),
                    json!({"entity": i.lines[1], "at": [150, 89]}),
                ]
            },
            check: |s, sk, i, _| {
                let e = sketch_entity(s, sk, i.lines[0]).ok_or("line gone")?;
                let x = e["to"][0].as_f64().unwrap_or(0.0);
                ((x - 150.0).abs() < 1e-6)
                    .then_some(())
                    .ok_or(format!("end at {x}"))
            },
        },
        Case {
            command: "sketch.break",
            what: "a line at a point",
            setup: crossed,
            valid: |i| json!({"entity": i.lines[0], "at": [130, 50]}),
            invalid: |_| {
                vec![
                    json!({"at": [5000, 5000]}),
                    json!({"entity": 999_999, "at": [130, 50]}),
                ]
            },
            check: ok,
        },
        Case {
            command: "sketch.offset",
            what: "a closed square by an expression",
            setup: square,
            valid: |i| json!({"entities": [i.lines[0]], "distance": "T/2"}),
            invalid: |i| {
                vec![
                    json!({"entities": [i.lines[0]], "distance": 0}),
                    json!({"entities": [i.lines[0]], "distance": 1e12}),
                    json!({"entities": [i.lines[0]], "distance": "45 deg"}),
                    json!({"entities": [i.lines[0]], "distance": -15}),
                    json!({"entities": [999_999], "distance": 2}),
                    json!({"distance": 2}),
                ]
            },
            check: |s, sk, _, r| {
                let n = r["created"].as_array().map_or(0, Vec::len);
                let i = info(s, sk);
                let offset = i["constraints"].as_array().unwrap().iter().any(|c| {
                    c["kind"]
                        .as_str()
                        .is_some_and(|k| k.eq_ignore_ascii_case("offset"))
                        && c["expression"].as_str().is_some_and(|e| e.contains("T/2"))
                });
                (n >= 4 && offset)
                    .then_some(())
                    .ok_or(format!("{n} curves, offset dimension {offset}"))
            },
        },
        Case {
            command: "sketch.mirror",
            what: "a hole about a line",
            setup: hole_and_axis,
            valid: |i| json!({"entities": [i.circles[0]], "axis": i.lines[0]}),
            invalid: |i| {
                vec![
                    json!({"entities": [i.circles[0]], "axis": i.circles[0]}),
                    json!({"entities": [i.circles[0]], "axis": 999_999}),
                    json!({"entities": [i.circles[0]]}),
                    json!({"entities": [999_999], "axis": i.lines[0]}),
                ]
            },
            check: ok,
        },
        Case {
            command: "sketch.pattern_rectangular",
            what: "a hole, spacing from a parameter",
            setup: hole_and_axis,
            valid: |i| json!({"entities": [i.circles[0]], "count": 3, "spacing": "W/6", "count2": 2, "spacing2": 12}),
            invalid: |i| {
                vec![
                    json!({"entities": [i.circles[0]], "count": 0, "spacing": 5}),
                    json!({"entities": [i.circles[0]], "count": "abc", "spacing": 5}),
                    json!({"entities": [i.circles[0]], "count": 3, "spacing": "5 deg"}),
                    json!({"entities": [i.circles[0]], "count": 3, "spacing": 1e12}),
                    json!({"entities": [i.circles[0]], "count": 3, "direction": [0, 0], "spacing": 5}),
                    json!({"entities": [999_999], "count": 3, "spacing": 5}),
                ]
            },
            check: |s, sk, _, _| {
                let i = info(s, sk);
                let p = i["patterns"].as_array().unwrap().last().cloned().unwrap();
                let d = p["directions"][0]["spacing"].as_f64().unwrap_or(0.0);
                ((d - 10.0).abs() < 1e-9)
                    .then_some(())
                    .ok_or(format!("spacing {d}"))
            },
        },
        Case {
            command: "sketch.pattern_circular",
            what: "a hole round a centre",
            setup: hole_and_axis,
            valid: |i| json!({"entities": [i.circles[0]], "center": [110, 140], "count": 4, "angle": "180 deg"}),
            invalid: |i| {
                vec![
                    json!({"entities": [i.circles[0]], "center": [110, 140], "count": 0}),
                    json!({"entities": [i.circles[0]], "center": [110, 140], "count": 4, "angle": "5 mm"}),
                    json!({"entities": [i.circles[0]], "count": 4}),
                    json!({"entities": [i.circles[0]], "center_point": 999_999, "count": 4}),
                ]
            },
            check: |s, sk, _, _| {
                let i = info(s, sk);
                let p = i["patterns"].as_array().unwrap().last().cloned().unwrap();
                let a = p["angle"].as_f64().unwrap_or(0.0);
                ((a - 180.0).abs() < 1e-9)
                    .then_some(())
                    .ok_or(format!("angle {a}"))
            },
        },
        Case {
            command: "sketch.pattern_edit",
            what: "the quantity and spacing of a pattern",
            setup: pattern_of_holes,
            valid: |i| json!({"pattern": i.pattern, "count": 5, "spacing": "T*2"}),
            invalid: |i| {
                vec![
                    json!({"pattern": 999_999, "count": 5}),
                    json!({"pattern": i.pattern, "count": 0}),
                    json!({"pattern": i.pattern, "spacing": "1 deg"}),
                    json!({}),
                ]
            },
            check: |s, sk, i, _| {
                let info = info(s, sk);
                let p = info["patterns"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|p| p["id"].as_u64() == i.pattern)
                    .cloned()
                    .ok_or("pattern gone")?;
                let n = p["directions"][0]["count"].as_u64().unwrap_or(0);
                let d = p["directions"][0]["spacing"].as_f64().unwrap_or(0.0);
                (n == 5 && (d - 8.0).abs() < 1e-9)
                    .then_some(())
                    .ok_or(format!("{n} instances at {d}"))
            },
        },
        Case {
            command: "sketch.move",
            what: "a rotated copy of a square",
            setup: square,
            valid: |i| json!({"entities": i.lines, "mode": "rotate", "center": [110, 110], "angle": "45 deg", "copy": true}),
            invalid: |i| {
                vec![
                    json!({"entities": i.lines, "mode": "spin", "delta": [1, 1]}),
                    json!({"entities": i.lines, "mode": "rotate", "angle": 45}),
                    json!({"entities": i.lines, "mode": "rotate", "center": [0, 0], "angle": "3 mm"}),
                    json!({"entities": i.lines}),
                    json!({"entities": [999_999], "delta": [1, 1]}),
                    json!({"entities": i.lines, "delta": [1e12, 0]}),
                ]
            },
            check: |_, _, _, r| {
                let n = r["created"].as_array().map_or(0, Vec::len);
                (n >= 4).then_some(()).ok_or(format!("{n} copies"))
            },
        },
        Case {
            command: "sketch.scale",
            what: "a square about its corner",
            setup: square,
            valid: |i| json!({"entities": i.lines, "point": [100, 100], "factor": "K"}),
            invalid: |i| {
                vec![
                    json!({"entities": i.lines, "point": [100, 100], "factor": 0}),
                    json!({"entities": i.lines, "point": [100, 100], "factor": -2}),
                    json!({"entities": i.lines, "point": [100, 100], "factor": "2 mm"}),
                    json!({"entities": i.lines, "point": [100, 100], "factor": 1e12}),
                    json!({"entities": i.lines, "factor": 2, "point_entity": 999_999}),
                    json!({"entities": [999_999], "point": [0, 0], "factor": 2}),
                ]
            },
            check: |s, sk, i, _| {
                let e = sketch_entity(s, sk, i.lines[0]).ok_or("line gone")?;
                let x = e["to"][0].as_f64().unwrap_or(0.0);
                ((x - 140.0).abs() < 1e-6)
                    .then_some(())
                    .ok_or(format!("end at {x}"))
            },
        },
        Case {
            command: "sketch.blend",
            what: "a curvature blend between two lines",
            setup: two_lines_apart,
            valid: |i| json!({"entities": i.lines, "continuity": "g2", "picks": [[119, 250], [131, 260]]}),
            invalid: |i| {
                vec![
                    json!({"entities": i.lines, "continuity": "g3"}),
                    json!({"entities": [i.lines[0]]}),
                    json!({"entities": i.lines, "picks": [[0, 0]]}),
                    json!({"entities": [i.lines[0], 999_999]}),
                ]
            },
            check: ok,
        },
        Case {
            command: "sketch.auto_constrain",
            what: "a hand-drawn rectangle",
            setup: nearly_square,
            valid: |_| json!({"tolerance": 0.01, "angle": 0.5}),
            invalid: |_| {
                vec![
                    json!({"angle": 90}),
                    json!({"tolerance": -1}),
                    json!({"kinds": ["bogus"]}),
                ]
            },
            check: |_, _, _, r| {
                let n = r["added"]
                    .as_u64()
                    .or_else(|| r["constraints"].as_array().map(|a| a.len() as u64));
                (n.unwrap_or(0) > 0)
                    .then_some(())
                    .ok_or(format!("nothing added: {r}"))
            },
        },
        Case {
            command: "sketch.auto_dimension",
            what: "a free rectangle, chain scheme",
            setup: free_rectangle,
            valid: |i| json!({"entities": i.lines, "scheme": "chain"}),
            invalid: |i| {
                vec![
                    json!({"entities": i.lines, "scheme": "bogus"}),
                    json!({"entities": i.lines, "datum": 999_999}),
                    json!({"entities": [999_999]}),
                ]
            },
            check: ok,
        },
        Case {
            command: "sketch.constrain",
            what: "perpendicular lines of a free rectangle's corner",
            setup: two_lines_apart,
            valid: |i| json!({"kind": "perpendicular", "entities": i.lines}),
            invalid: |i| {
                vec![
                    json!({"kind": "perpendicular", "entities": [i.lines[0]]}),
                    json!({"kind": "perpendicular", "entities": i.lines, "value": 3}),
                    json!({"kind": "perpendicular", "entities": i.lines, "driven": true}),
                    json!({"kind": "bogus", "entities": i.lines}),
                    json!({"kind": "parallel", "entities": [i.lines[0], 999_999]}),
                    json!({"kind": "tangent", "entities": i.lines}),
                ]
            },
            check: ok,
        },
        Case {
            command: "sketch.constrain",
            what: "a length dimension Name=value with units",
            setup: two_lines_apart,
            valid: |i| json!({"kind": "length", "entities": [i.lines[0]], "value": "Len=2.5 cm"}),
            invalid: |i| {
                vec![
                    json!({"kind": "length", "entities": [i.lines[0]], "value": "W="}),
                    json!({"kind": "length", "entities": [i.lines[0]], "value": "W=5"}),
                    json!({"kind": "length", "entities": [i.lines[0]], "value": "nope*2"}),
                    json!({"kind": "length", "entities": [i.lines[0]], "value": "10 deg"}),
                    json!({"kind": "length", "entities": [i.lines[0]], "value": -5}),
                    json!({"kind": "length", "entities": [i.lines[0]], "orientation": "diagonal"}),
                    json!({"kind": "angle", "entities": [i.lines[0]], "value": 30}),
                ]
            },
            check: |s, _, _, _| {
                let l = run(s, "parameter.list", json!({}));
                let len = l["parameters"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|p| p["name"] == "Len")
                    .cloned()
                    .ok_or("no parameter Len")?;
                let v = len["value"].as_f64().unwrap_or(0.0);
                ((v - 25.0).abs() < 1e-9)
                    .then_some(())
                    .ok_or(format!("Len = {v}"))
            },
        },
        Case {
            command: "sketch.constrain",
            what: "an angle dimension in degrees between two lines",
            setup: corner,
            valid: |i| json!({"kind": "angle", "entities": i.lines, "value": "80 deg"}),
            invalid: |i| {
                vec![
                    json!({"kind": "angle", "entities": i.lines, "value": "10 mm"}),
                    json!({"kind": "angle", "entities": [i.lines[0]], "value": 10}),
                ]
            },
            check: ok,
        },
        Case {
            command: "sketch.set_dimension",
            what: "a length dimension to an expression",
            setup: dimensioned_line,
            valid: |i| json!({"constraint": i.constraints[0], "value": "W/2 + 1 cm"}),
            invalid: |i| {
                vec![
                    json!({"constraint": 999_999, "value": 5}),
                    json!({"constraint": i.constraints[0], "value": "abc"}),
                    json!({"constraint": i.constraints[0], "value": "5 deg"}),
                    json!({"constraint": i.constraints[0], "kind": "diameter"}),
                    json!({"constraint": i.constraints[0], "value": -3}),
                    json!({"constraint": i.constraints[0], "value": 0}),
                ]
            },
            check: |s, sk, i, _| {
                let e = sketch_entity(s, sk, i.lines[0]).ok_or("line gone")?;
                let (a, b) = (&e["from"], &e["to"]);
                let len = ((b[0].as_f64().unwrap() - a[0].as_f64().unwrap()).powi(2)
                    + (b[1].as_f64().unwrap() - a[1].as_f64().unwrap()).powi(2))
                .sqrt();
                ((len - 40.0).abs() < 1e-6)
                    .then_some(())
                    .ok_or(format!("length {len}"))
            },
        },
        Case {
            command: "sketch.set_dimension",
            what: "a radius dimension switched to a diameter, then driven",
            setup: dimensioned_circle,
            valid: |i| json!({"constraint": i.constraints[0], "kind": "diameter", "driven": true}),
            invalid: |i| {
                vec![
                    json!({"constraint": i.constraints[0], "kind": "length"}),
                    json!({"constraint": i.constraints[0], "driven": "maybe"}),
                ]
            },
            check: ok,
        },
        Case {
            command: "sketch.rename_dimension",
            what: "a dimension renamed",
            setup: dimensioned_line,
            valid: |i| json!({"constraint": i.constraints[0], "name": "Slot_len"}),
            invalid: |i| {
                vec![
                    json!({"constraint": i.constraints[0], "name": "W"}),
                    json!({"constraint": i.constraints[0], "name": "2bad"}),
                    json!({"constraint": i.constraints[0], "name": ""}),
                    json!({"constraint": 999_999, "name": "Other"}),
                ]
            },
            check: ok,
        },
        Case {
            command: "sketch.move_point",
            what: "a free point dragged",
            setup: free_point,
            valid: |i| json!({"point": i.points[0], "to": [205, 207]}),
            invalid: |_| {
                vec![
                    json!({"point": 999_999, "to": [205, 207]}),
                    json!({"to": [205, 207]}),
                ]
            },
            check: |s, sk, i, _| {
                let e = sketch_entity(s, sk, i.points[0]).ok_or("point gone")?;
                (e["at"] == json!([205.0, 207.0]))
                    .then_some(())
                    .ok_or(format!("at {}", e["at"]))
            },
        },
        Case {
            command: "sketch.delete",
            what: "a dimension",
            setup: dimensioned_line,
            valid: |i| json!({"constraints": [i.constraints[0]]}),
            invalid: |_| {
                vec![
                    json!({"constraints": [999_999]}),
                    json!({"entities": [999_999]}),
                ]
            },
            check: ok,
        },
        Case {
            command: "parameter.rename",
            what: "a user parameter that dimensions use",
            setup: dimensioned_line,
            valid: |_| json!({"old": "W", "new": "Width"}),
            invalid: |_| {
                vec![
                    json!({"old": "W", "new": "T"}),
                    json!({"old": "Nope", "new": "Other"}),
                    json!({"old": "W", "new": "1x"}),
                ]
            },
            check: |s, _, _, _| {
                let l = run(s, "parameter.list", json!({}));
                let gone = !l["parameters"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p["name"] == "W");
                let problems = run(s, "document.info", json!({}))["problems"].clone();
                (gone && problems == json!([]))
                    .then_some(())
                    .ok_or(format!("W still there or problems {problems}"))
            },
        },
    ]
}

/// The problems of a document after a command: failed features, invalid
/// bodies, a sketch that no longer solves.
fn health(s: &mut Session, sketch: u64) -> Vec<String> {
    let mut out = Vec::new();
    let d = run(s, "document.info", json!({}));
    for p in d["problems"].as_array().unwrap() {
        if p["status"] == "error" {
            out.push(format!("feature {} failed: {}", p["name"], p["messages"]));
        }
    }
    for b in d["bodies"].as_array().unwrap() {
        let id = b["id"].as_str().unwrap().to_string();
        let v = run(s, "body.info", json!({ "body": id }));
        if v["validation_issues"] != json!([]) {
            out.push(format!("body {id}: {}", v["validation_issues"]));
        }
    }
    let i = info(s, sketch);
    if i["solve"]["status"] != "Ok" {
        out.push(format!("sketch solve {}", i["solve"]));
    }
    // The degrees of freedom the solve reports (and sketch.info shows) are
    // those an independent count gives on the solved geometry.
    let counted = s
        .document
        .solved_sketch(FeatureId(sketch as u32))
        .map(|x| cad_sketch::solver::degrees_of_freedom(&x.sketch));
    if counted != i["solve"]["dof"].as_u64().map(|d| d as usize)
        || i["solve"]["dof"] != i["degrees_of_freedom"]
    {
        out.push(format!(
            "dof {} and degrees_of_freedom {} vs a count of {counted:?}",
            i["solve"]["dof"], i["degrees_of_freedom"]
        ));
    }
    out
}

/// What a save and reopen must keep of a sketch.
fn summary(i: &Value) -> Value {
    json!({
        "entities": i["entities"].as_array().map(Vec::len),
        "constraints": i["constraints"],
        "patterns": i["patterns"].as_array().map(Vec::len),
        "dof": i["solve"]["dof"],
        "profiles": i["profiles"].as_array().map(Vec::len),
    })
}

#[test]
fn audit_sketch_modify_and_constrain_commands() {
    let mut problems: Vec<String> = Vec::new();
    let mut rows: Vec<String> = Vec::new();
    for case in cases() {
        let what = format!("{} ({})", case.command, case.what);
        let (mut s, sketch) = model();
        let ids = (case.setup)(&mut s, sketch);
        let before = def(&s, sketch);
        let depth = s.document.undo_depth();
        // Invalid arguments fail and change nothing.
        for bad in (case.invalid)(&ids) {
            match execute(&mut s, case.command, &bad) {
                Ok(v) => problems.push(format!("{what}: {bad} was accepted: {v}")),
                Err(e) => {
                    if e.to_string().trim().is_empty() {
                        problems.push(format!("{what}: {bad}: empty error message"));
                    }
                }
            }
            if s.document.undo_depth() != depth {
                problems.push(format!("{what}: {bad} left an undo step"));
            }
            if def(&s, sketch) != before {
                problems.push(format!("{what}: {bad} changed the sketch"));
            }
        }
        // The valid call: one undo step, a healthy document.
        let args = (case.valid)(&ids);
        let t = Instant::now();
        let r = execute(&mut s, case.command, &args);
        let ms = t.elapsed().as_secs_f64() * 1e3;
        let r = match r {
            Ok(r) => r,
            Err(e) => {
                problems.push(format!("{what}: {args} failed: {e}"));
                continue;
            }
        };
        if s.document.undo_depth() != depth + 1 {
            problems.push(format!(
                "{what}: {} undo steps",
                s.document.undo_depth() - depth
            ));
        }
        if let Err(e) = (case.check)(&mut s, sketch, &ids, &r) {
            problems.push(format!("{what}: {e}"));
        }
        for p in health(&mut s, sketch) {
            problems.push(format!("{what}: {p}"));
        }
        let after = def(&s, sketch);
        let after_info = summary(&info(&mut s, sketch));
        // Undo restores the sketch exactly, redo brings the edit back.
        run(&mut s, "document.undo", json!({}));
        if case.command.starts_with("parameter.") {
            // (the parameter lives outside the sketch)
        } else if def(&s, sketch) != before {
            problems.push(format!("{what}: undo did not restore the sketch"));
        }
        run(&mut s, "document.redo", json!({}));
        if def(&s, sketch) != after {
            problems.push(format!("{what}: redo did not bring the edit back"));
        }
        // Save and reopen.
        let bytes = cad_io::native::document_to_bytes(&s.document).expect("save");
        let mut reopened = Session::new();
        reopened.document = cad_io::native::document_from_bytes(&bytes).expect("reopen");
        reopened.regenerate();
        reopened.active_sketch = Some(FeatureId(sketch as u32));
        let again = summary(&info(&mut reopened, sketch));
        if again != after_info {
            problems.push(format!(
                "{what}: reopened sketch differs:\n  saved {after_info}\n  reopened {again}"
            ));
        }
        for p in health(&mut reopened, sketch) {
            problems.push(format!("{what}: after reopening: {p}"));
        }
        // Roll the timeline back before the working sketch and forward.
        let features = run(&mut s, "feature.list", json!({}));
        let n = features["features"]
            .as_array()
            .or_else(|| features.as_array())
            .map_or(0, Vec::len);
        run(&mut s, "document.rollback", json!({"count": n - 1}));
        run(&mut s, "document.rollback", json!({}));
        if summary(&info(&mut s, sketch)) != after_info {
            problems.push(format!(
                "{what}: rolling back and forward changed the sketch"
            ));
        }
        // Change the parameter the model is built on: everything regenerates.
        if !case.command.starts_with("parameter.") {
            run(
                &mut s,
                "parameter.set",
                json!({"name": "W", "expression": "70 mm"}),
            );
            for p in health(&mut s, sketch) {
                problems.push(format!("{what}: after W = 70: {p}"));
            }
        }
        rows.push(format!("| {} | {} | {ms:.1} |", case.command, case.what));
    }
    eprintln!(
        "| command | case | ms |\n|---|---|---|\n{}",
        rows.join("\n")
    );
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// Every command of the area on a document without a sketch, and with a
/// sketch that is not active: a clear refusal, nothing changed.
#[test]
fn audit_area_commands_on_an_empty_document() {
    let commands = [
        ("sketch.fillet", json!({"entities": [1, 2], "radius": 2})),
        ("sketch.chamfer", json!({"entities": [1, 2], "distance": 2})),
        ("sketch.trim", json!({"at": [0, 0]})),
        ("sketch.extend", json!({"at": [0, 0]})),
        ("sketch.break", json!({"at": [0, 0]})),
        ("sketch.offset", json!({"entities": [1], "distance": 2})),
        ("sketch.mirror", json!({"entities": [1], "axis": 2})),
        (
            "sketch.pattern_rectangular",
            json!({"entities": [1], "count": 2, "spacing": 3}),
        ),
        (
            "sketch.pattern_circular",
            json!({"entities": [1], "count": 2, "center": [0, 0]}),
        ),
        ("sketch.pattern_edit", json!({"pattern": 0, "count": 3})),
        ("sketch.move", json!({"entities": [1], "delta": [1, 1]})),
        (
            "sketch.scale",
            json!({"entities": [1], "factor": 2, "point": [0, 0]}),
        ),
        ("sketch.blend", json!({"entities": [1, 2]})),
        ("sketch.auto_constrain", json!({})),
        ("sketch.auto_dimension", json!({})),
        (
            "sketch.constrain",
            json!({"kind": "horizontal", "entities": [1]}),
        ),
        ("sketch.set_dimension", json!({"constraint": 0, "value": 3})),
        (
            "sketch.rename_dimension",
            json!({"constraint": 0, "name": "A"}),
        ),
        ("sketch.move_point", json!({"point": 1, "to": [1, 1]})),
        ("sketch.delete", json!({"constraints": [0]})),
        ("sketch.info", json!({})),
    ];
    let mut problems = Vec::new();
    for (name, args) in &commands {
        let mut s = Session::new();
        match execute(&mut s, name, args) {
            Ok(v) => problems.push(format!("{name} on an empty document: {v}")),
            Err(e) => {
                let m = e.to_string();
                if !m.contains("sketch") {
                    problems.push(format!("{name}: unhelpful message '{m}'"));
                }
            }
        }
        if s.document.undo_depth() != 0 || !s.document.features().is_empty() {
            problems.push(format!("{name}: changed the empty document"));
        }
        // A sketch that exists but is not active: the commands that fall
        // back to the active sketch say so.
        let mut s = Session::new();
        run(&mut s, "sketch.create", json!({"plane": "XY"}));
        run(&mut s, "sketch.finish", json!({}));
        let depth = s.document.undo_depth();
        if *name != "sketch.info"
            && let Ok(v) = execute(&mut s, name, args)
        {
            problems.push(format!("{name} with no active sketch: {v}"));
        }
        if s.document.undo_depth() != depth {
            problems.push(format!("{name}: left an undo step with no active sketch"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Every constraint kind and every dimension kind of `sketch.constrain`
/// once, on geometry it takes, in one realistic sketch: each is one undo
/// step and leaves the sketch solved, and the whole set survives a save
/// and reopen with the same degrees of freedom.
#[test]
fn audit_every_constraint_and_dimension_kind() {
    let (mut s, sketch) = model();
    let mut problems = Vec::new();
    let l1 = line(&mut s, [300.0, 0.0], [330.0, 2.0]);
    let l2 = line(&mut s, [300.0, 10.0], [329.0, 13.0]);
    let l3 = line(&mut s, [300.0, 30.0], [301.0, 50.0]);
    let l4 = line(&mut s, [340.0, 0.0], [370.0, 1.0]);
    let l5 = line(&mut s, [380.0, 0.0], [410.0, 0.5]);
    let axis = line(&mut s, [350.0, 20.0], [350.0, 60.0]);
    let c1 = circle(&mut s, [400.0, 40.0], 5.0);
    let c2 = circle(&mut s, [401.0, 41.0], 8.0);
    let c3 = circle(&mut s, [420.0, 40.0], 4.0);
    let p1 = point(&mut s, [340.0, 30.0]);
    let p2 = point(&mut s, [360.0, 31.0]);
    let p3 = point(&mut s, [315.0, 5.0]);
    let p4 = point(&mut s, [380.0, 70.0]);
    let (l3a, _) = ends(&mut s, sketch, l3);
    let (_, l2b) = ends(&mut s, sketch, l2);
    let centerline = line(&mut s, [300.0, -20.0], [400.0, -20.0]);
    run(
        &mut s,
        "sketch.centerline",
        json!({"entities": [centerline]}),
    );
    let p5 = point(&mut s, [320.0, -10.0]);
    let kinds: Vec<(&str, Value)> = vec![
        ("horizontal", json!([l1])),
        ("parallel", json!([l1, l2])),
        ("vertical", json!([l3])),
        ("collinear", json!([l1, l4])),
        ("equal", json!([l1, l4, l5])),
        ("coincident", json!([l2b, l3a])),
        ("midpoint", json!([p3, l1])),
        ("concentric", json!([c1, c2])),
        ("symmetric", json!([p1, p2, axis])),
        ("fix", json!([c3])),
        ("unfix", json!([c3])),
        ("point_on_curve", json!([p4, c1])),
        ("tangent", json!([l5, c3])),
        ("perpendicular", json!([l2, l3])),
    ];
    for (kind, ents) in &kinds {
        let depth = s.document.undo_depth();
        match execute(
            &mut s,
            "sketch.constrain",
            &json!({"kind": kind, "entities": ents}),
        ) {
            Ok(_) => {
                if s.document.undo_depth() != depth + 1 {
                    problems.push(format!("{kind}: not one undo step"));
                }
                for p in health(&mut s, sketch) {
                    problems.push(format!("{kind}: {p}"));
                }
            }
            Err(e) => problems.push(format!("{kind} {ents}: {e}")),
        }
    }
    let dims: Vec<(&str, Value, Value)> = vec![
        ("length", json!([l1]), json!("30 mm")),
        ("distance", json!([p1, p2]), json!(20)),
        ("point_line_distance", json!([p4, l1]), json!("5 cm")),
        ("horizontal_distance", json!([l3a, p1]), json!(40)),
        ("vertical_distance", json!([l3a, p1]), json!(0.5)),
        ("radius", json!([c1]), json!(5)),
        ("diameter", json!([c3]), json!("T*2")),
        ("concentric_distance", json!([c1, c2]), json!(3)),
        ("angle", json!([l2, l5]), json!("90 deg")),
        ("linear_diameter", json!([p5, centerline]), json!(20)),
    ];
    for (kind, ents, value) in &dims {
        let depth = s.document.undo_depth();
        match execute(
            &mut s,
            "sketch.constrain",
            &json!({"kind": kind, "entities": ents, "value": value, "driven": "auto"}),
        ) {
            Ok(v) => {
                if s.document.undo_depth() != depth + 1 {
                    problems.push(format!("{kind}: not one undo step"));
                }
                if v["name"].as_str().is_none_or(|n| !n.starts_with('d')) {
                    problems.push(format!("{kind}: no model parameter name: {v}"));
                }
                for p in health(&mut s, sketch) {
                    problems.push(format!("{kind}: {p}"));
                }
            }
            Err(e) => problems.push(format!("{kind} {ents} = {value}: {e}")),
        }
    }
    let i = info(&mut s, sketch);
    let bytes = cad_io::native::document_to_bytes(&s.document).expect("save");
    let mut reopened = Session::new();
    reopened.document = cad_io::native::document_from_bytes(&bytes).expect("reopen");
    reopened.regenerate();
    let again = info(&mut reopened, sketch);
    if summary(&again) != summary(&i) {
        problems.push(format!(
            "reopened differs:\n{}\n{}",
            summary(&i),
            summary(&again)
        ));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The bugs the audit found, one check each (they used to succeed and leave
/// an undo step, or say nothing).
#[test]
fn regressions_found_by_the_audit() {
    let mut s = Session::new();
    let sketch = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"]
        .as_u64()
        .unwrap();
    let l = line(&mut s, [0.0, 0.0], [20.0, 0.0]);
    let c = circle(&mut s, [40.0, 0.0], 5.0);
    let d = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l], "value": 20}),
    )["constraint"]
        .as_u64()
        .unwrap();
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "radius", "entities": [c], "value": 5}),
    )["constraint"]
        .as_u64()
        .unwrap();
    let before = def(&s, sketch);
    let depth = s.document.undo_depth();
    let refused = |s: &mut Session, name: &str, args: Value| -> String {
        let e = execute(s, name, &args).expect_err(name).to_string();
        assert_eq!(
            s.document.undo_depth(),
            depth,
            "{name} {args}: no undo step"
        );
        assert_eq!(def(s, sketch), before, "{name} {args}: nothing changed");
        e
    };
    // sketch.delete of ids that do not exist, of nothing, of the origin.
    let e = refused(&mut s, "sketch.delete", json!({"constraints": [999]}));
    assert!(e.contains("constraint 999 does not exist"), "{e}");
    let e = refused(&mut s, "sketch.delete", json!({"entities": [999]}));
    assert!(e.contains("entity 999 does not exist"), "{e}");
    let e = refused(&mut s, "sketch.delete", json!({"texts": [3]}));
    assert!(e.contains("text 3 does not exist"), "{e}");
    let e = refused(&mut s, "sketch.delete", json!({}));
    assert!(e.contains("nothing to delete"), "{e}");
    let origin = cad_sketch::Sketch::ORIGIN.0;
    let e = refused(&mut s, "sketch.delete", json!({ "entities": [origin] }));
    assert!(e.contains("origin"), "{e}");
    // sketch.move_point of something that is not a point.
    let e = refused(
        &mut s,
        "sketch.move_point",
        json!({"point": l, "to": [1, 1]}),
    );
    assert!(e.contains("not a point"), "{e}");
    let e = refused(
        &mut s,
        "sketch.move_point",
        json!({"point": 999, "to": [1, 1]}),
    );
    assert!(e.contains("not a point"), "{e}");
    // A zero length, a zero or negative radius.
    for (cid, v) in [
        (d, json!(0)),
        (d, json!("0 mm")),
        (r, json!(0)),
        (r, json!(-2)),
    ] {
        let e = refused(
            &mut s,
            "sketch.set_dimension",
            json!({"constraint": cid, "value": v}),
        );
        assert!(
            e.contains("zero") || e.contains("positive") || e.contains("solved"),
            "{e}"
        );
    }
    let e = refused(
        &mut s,
        "sketch.constrain",
        json!({"kind": "diameter", "entities": [c], "value": 0, "driven": "auto"}),
    );
    assert!(e.contains("zero"), "{e}");
    // A boolean that is neither yes nor no.
    let e = refused(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": d, "driven": "maybe"}),
    );
    assert!(e.contains("must be a boolean"), "{e}");
    let e = refused(
        &mut s,
        "sketch.move",
        json!({"entities": [l], "delta": [1, 1], "copy": "ture"}),
    );
    assert!(e.contains("must be a boolean"), "{e}");
    // Words that are booleans still work.
    run(
        &mut s,
        "sketch.move",
        json!({"entities": [l], "delta": [1, 1], "copy": "yes"}),
    );
    // The degrees of freedom sketch.info reports are the solve's.
    let i = info(&mut s, sketch);
    assert_eq!(i["degrees_of_freedom"], i["solve"]["dof"]);
}

/// Asserts that `name` with `args` is refused with a message containing
/// `needle`, and that it left the sketch, the undo history and the redo
/// stack as they were.
fn assert_refused(s: &mut Session, sketch: u64, name: &str, args: Value, needle: &str) -> String {
    let before = def(s, sketch);
    let depth = s.document.undo_depth();
    let redo = s.document.can_redo();
    let e = execute(s, name, &args)
        .expect_err(&format!("{name} {args} is refused"))
        .to_string();
    assert!(e.contains(needle), "{name} {args}: '{e}' lacks '{needle}'");
    assert_eq!(
        s.document.undo_depth(),
        depth,
        "{name} {args}: no undo step"
    );
    assert_eq!(
        s.document.can_redo(),
        redo,
        "{name} {args}: nothing to redo"
    );
    assert_eq!(def(s, sketch), before, "{name} {args}: nothing changed");
    e
}

/// `sketch.move_point` changes nothing and leaves no undo step where the
/// drag does nothing: where the constraints cannot follow the point (a
/// point on a fixed circle dragged to the circle's centre, where its
/// equation has no direction to go), and where nothing would move (a fixed
/// point, the origin, a fully constrained point, a point already at the
/// target). A drag the constraints can follow moves the point in one undo
/// step that undoes exactly.
#[test]
fn move_point_refuses_drags_that_move_nothing() {
    let mut s = Session::new();
    let sketch = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"]
        .as_u64()
        .unwrap();
    let c = circle(&mut s, [40.0, 0.0], 5.0);
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "radius", "entities": [c], "value": 5}),
    );
    let centre = info(&mut s, sketch)["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == c)
        .and_then(|e| e["center"].as_u64())
        .expect("the circle's centre point");
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "fix", "entities": [centre]}),
    );
    let p = point(&mut s, [45.0, 0.0]);
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "point_on_curve", "entities": [p, c]}),
    );
    // The centre of the circle the point is held on: no way to get there.
    assert_refused(
        &mut s,
        sketch,
        "sketch.move_point",
        json!({"point": p, "to": [40, 0]}),
        "cannot follow",
    );
    // A fixed point, the origin.
    assert_refused(
        &mut s,
        sketch,
        "sketch.move_point",
        json!({"point": centre, "to": [10, 10]}),
        "did not move",
    );
    assert_refused(
        &mut s,
        sketch,
        "sketch.move_point",
        json!({"point": cad_sketch::Sketch::ORIGIN.0, "to": [10, 10]}),
        "did not move",
    );
    // Where it is already.
    assert_refused(
        &mut s,
        sketch,
        "sketch.move_point",
        json!({"point": p, "to": [45, 0]}),
        "there already",
    );
    // A fully constrained point: the end of a fixed, dimensioned line.
    let l = line(&mut s, [0.0, 20.0], [10.0, 20.0]);
    let (a, b) = ends(&mut s, sketch, l);
    for (kind, ents, value) in [
        ("fix", json!([a]), None),
        ("horizontal", json!([l]), None),
        ("length", json!([l]), Some(10)),
    ] {
        let mut args = json!({"kind": kind, "entities": ents});
        if let Some(v) = value {
            args["value"] = json!(v);
        }
        run(&mut s, "sketch.constrain", args);
    }
    assert_refused(
        &mut s,
        sketch,
        "sketch.move_point",
        json!({"point": b, "to": [30, 30]}),
        "constraints hold it",
    );
    // A drag the constraints follow: the point goes round the circle.
    let depth = s.document.undo_depth();
    let before = def(&s, sketch);
    let r = run(
        &mut s,
        "sketch.move_point",
        json!({"point": p, "to": [40, 10]}),
    );
    assert_eq!(r["status"], "Ok", "{r}");
    assert_eq!(s.document.undo_depth(), depth + 1);
    let at = sketch_entity(&mut s, sketch, p).unwrap()["at"].clone();
    let (x, y) = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    assert!(
        (x - 40.0).abs() < 1e-6 && (y - 5.0).abs() < 1e-6,
        "on the circle, nearest the cursor: {at}"
    );
    run(&mut s, "document.undo", json!({}));
    assert_eq!(def(&s, sketch), before, "undo restores the sketch exactly");
}

/// A dimension that comes to zero, or a length below zero, by any road is
/// refused: a value or expression (`sketch.set_dimension`), a dimension
/// added without a value whose measured value is zero (`sketch.constrain`,
/// what the Dimension tool sends), a user parameter the dimension uses
/// (`parameter.set`), and a dimension another one's expression refers to.
#[test]
fn zero_dimensions_are_refused_by_every_road() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "W", "expression": "20 mm"}),
    );
    let sketch = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"]
        .as_u64()
        .unwrap();
    // Two points one above the other: no horizontal distance to measure.
    let p = point(&mut s, [10.0, 0.0]);
    let q = point(&mut s, [10.0, 15.0]);
    let e = assert_refused(
        &mut s,
        sketch,
        "sketch.constrain",
        json!({"kind": "horizontal_distance", "entities": [p, q]}),
        "zero",
    );
    assert!(
        e.contains("horizontal_distance") || e.contains("dimension"),
        "{e}"
    );
    // Their vertical distance is fine, and signed.
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "vertical_distance", "entities": [p, q], "value": -15}),
    );
    // A line driven by W, a second one by an expression of the first.
    let l1 = line(&mut s, [0.0, 30.0], [20.0, 30.0]);
    let d1 = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l1], "value": "W"}),
    );
    let l2 = line(&mut s, [0.0, 40.0], [10.0, 40.0]);
    let name1 = d1["name"].as_str().unwrap().to_string();
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l2], "value": format!("{name1} - 10 mm")}),
    );
    let w_before = run(&mut s, "parameter.list", json!({}))["parameters"][0]["value"].clone();
    for bad in ["0 mm", "10 mm - 10 mm", "-5 mm"] {
        assert_refused(
            &mut s,
            sketch,
            "parameter.set",
            json!({"name": "W", "expression": bad}),
            "was not set",
        );
    }
    // W = 10 would make the second line zero long.
    let e = assert_refused(
        &mut s,
        sketch,
        "parameter.set",
        json!({"name": "W", "expression": "10 mm"}),
        "would be wrong",
    );
    assert!(e.contains("zero"), "{e}");
    let w_after = run(&mut s, "parameter.list", json!({}))["parameters"][0]["value"].clone();
    assert_eq!(w_before, w_after, "W keeps its value");
    // The same through the first dimension.
    let cid = d1["constraint"].as_u64().unwrap();
    let e = assert_refused(
        &mut s,
        sketch,
        "sketch.set_dimension",
        json!({"constraint": cid, "value": 10}),
        "would make dimension",
    );
    assert!(e.contains("zero"), "{e}");
    // A value that keeps both positive is fine.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "W", "expression": "25 mm"}),
    );
    let problems = health(&mut s, sketch);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// A truss of `n` triangles drawn straight into the active sketch: every
/// bar dimensioned, the first point fixed and the first bar horizontal, so
/// the whole truss is one block of `2 (n + 2)` variables that does not
/// peel: above 256 variables the solver takes its sparse path. Returns the
/// bars and the points.
fn truss_in(s: &mut Session, sketch: u64, n: usize) -> (Vec<u64>, Vec<u64>) {
    use cad_sketch::ConstraintKind as K;
    let (bars, points) = s
        .document
        .edit_sketch(FeatureId(sketch as u32), |sk| {
            let mut pts = Vec::new();
            for i in 0..n + 2 {
                let x = i as f64 * 5.0 + 200.0;
                let y = if i % 2 == 0 { 0.0 } else { 8.0 };
                pts.push(sk.add_point(cad_math::Vec2::new(x, y)));
            }
            let mut bars = Vec::new();
            for i in 0..n + 1 {
                bars.push(sk.add_line_between(pts[i], pts[i + 1]));
                if i + 2 < pts.len() {
                    bars.push(sk.add_line_between(pts[i], pts[i + 2]));
                }
            }
            for &b in &bars {
                let (p, q) = sk.endpoints(b).unwrap();
                let d = sk.point(p).unwrap().distance(sk.point(q).unwrap());
                sk.add_constraint(K::Length(b, d));
            }
            sk.add_constraint(K::Fix(pts[0]));
            sk.add_constraint(K::Horizontal(bars[1]));
            (
                bars.iter().map(|e| e.0 as u64).collect::<Vec<_>>(),
                pts.iter().map(|e| e.0 as u64).collect::<Vec<_>>(),
            )
        })
        .unwrap();
    s.regenerate();
    (bars, points)
}

/// The refusals of `sketch.constrain` and `sketch.set_dimension` on a
/// sketch whose block is on the solver's sparse path (a truss of 304
/// variables): a dimension the others imply is refused as over-constraining
/// (and added as driven with `driven: "auto"`), one the truss cannot reach
/// is refused as conflicting, a bar set longer than its triangle allows is
/// refused, and the degrees of freedom are an independent count's.
#[test]
fn refusals_on_a_sketch_on_the_sparse_path() {
    let mut s = Session::new();
    let sketch = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"]
        .as_u64()
        .unwrap();
    let (bars, pts) = truss_in(&mut s, sketch, 150);
    assert!(2 * pts.len() > 256, "a block for the sparse path");
    let i = info(&mut s, sketch);
    assert_eq!(i["solve"]["status"], "Ok", "{}", i["solve"]);
    assert_eq!(i["solve"]["dof"], 0, "{}", i["solve"]);
    assert!(health(&mut s, sketch).is_empty());
    // The distance between two nodes the bars already hold.
    let (a, b) = (pts[40], pts[42]);
    let e = assert_refused(
        &mut s,
        sketch,
        "sketch.constrain",
        json!({"kind": "distance", "entities": [a, b], "value": 10}),
        "over-constrain",
    );
    assert!(e.contains("driven"), "{e}");
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "distance", "entities": [a, b], "driven": "auto"}),
    );
    assert_eq!(r["driven"], true, "{r}");
    // A distance the truss cannot have.
    assert_refused(
        &mut s,
        sketch,
        "sketch.constrain",
        json!({"kind": "distance", "entities": [pts[10], pts[100]], "value": 3}),
        "",
    );
    // A bar longer than the other two sides of its triangle together.
    let bar = bars[81];
    let cid = info(&mut s, sketch)["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "Length" && c["entities"][0] == bar)
        .and_then(|c| c["id"].as_u64())
        .expect("the bar's length");
    assert_refused(
        &mut s,
        sketch,
        "sketch.set_dimension",
        json!({"constraint": cid, "value": 40}),
        "cannot be solved",
    );
    // A small change it can take: one undo step, still fully constrained.
    let depth = s.document.undo_depth();
    run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": cid, "value": 9.6}),
    );
    assert_eq!(s.document.undo_depth(), depth + 1);
    assert!(health(&mut s, sketch).is_empty());
    assert_eq!(info(&mut s, sketch)["solve"]["dof"], 0);
}

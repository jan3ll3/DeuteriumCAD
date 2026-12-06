//! Spline edits: open/close, insert point, tangent handles and tangency to
//! a line ending at the spline.

use super::{ids, info, new_sketch, run};
use crate::{Session, execute};
use serde_json::{Value, json};

fn entity(s: &mut Session, id: u64) -> Value {
    info(s)["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
        .unwrap()
        .clone()
}

fn wave(s: &mut Session) -> u64 {
    let r = run(
        s,
        "sketch.spline",
        json!({"points": [[0, 0], [10, 6], [20, -2], [30, 5]]}),
    );
    ids(&r["entities"])[0]
}

#[test]
fn open_close_and_insert_are_one_undo_step_each() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let sp = wave(&mut s);
    let r = run(&mut s, "sketch.spline_close", json!({"entity": sp}));
    assert_eq!(r["closed"], true);
    assert_eq!(entity(&mut s, sp)["closed"], true);
    // Closed, the wave's return run crosses its middle span: the crossing
    // splits the loop into two lobes, two profiles (EXT-M2).
    assert_eq!(info(&mut s)["profiles"].as_array().map(Vec::len), Some(2));
    run(&mut s, "document.undo", json!({}));
    assert_eq!(entity(&mut s, sp)["closed"], false);
    // Found by a point near it.
    let r = run(&mut s, "sketch.spline_insert_point", json!({"at": [15, 3]}));
    let p = r["point"].as_u64().unwrap();
    let pts = ids(&entity(&mut s, sp)["points"]);
    assert_eq!(pts.len(), 5);
    assert_eq!(pts[2], p);
    run(&mut s, "document.undo", json!({}));
    assert_eq!(ids(&entity(&mut s, sp)["points"]).len(), 4);
    // Far from any spline: refused.
    assert!(
        execute(
            &mut s,
            "sketch.spline_insert_point",
            &json!({"at": [200, 200]})
        )
        .is_err()
    );
}

#[test]
fn a_tangent_handle_is_a_construction_line_that_toggles() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let sp = wave(&mut s);
    let fit = ids(&entity(&mut s, sp)["points"])[1];
    let r = run(&mut s, "sketch.spline_handle", json!({"point": fit}));
    let line = r["handle"].as_u64().unwrap();
    let l = entity(&mut s, line);
    assert_eq!(l["kind"], "line");
    assert_eq!(l["construction"], true);
    assert_eq!(entity(&mut s, sp)["handles"][0]["line"], line);
    // Horizontal handle: the curve is level at the fit point.
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "horizontal", "entities": [line]}),
    );
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
    let r = run(&mut s, "sketch.spline_handle", json!({"point": fit}));
    assert!(r["handle"].is_null());
    assert!(
        !info(&mut s)["entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["id"] == line)
    );
    // Control point splines have no handles.
    let r = run(
        &mut s,
        "sketch.spline",
        json!({"mode": "control_point", "points": [[0, 20], [10, 30], [20, 20]]}),
    );
    let c = ids(&r["entities"])[0];
    let cp = ids(&entity(&mut s, c)["points"])[1];
    assert!(execute(&mut s, "sketch.spline_handle", &json!({"point": cp})).is_err());
}

#[test]
fn a_spline_can_be_tangent_to_the_line_it_starts_on() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.line",
        json!({"start": [-10, -10], "end": [0, 0]}),
    );
    let line = ids(&r["entities"])[0];
    let sp = wave(&mut s);
    let end = entity(&mut s, line)["end"].as_u64().unwrap();
    let first = ids(&entity(&mut s, sp)["points"])[0];
    // Not joined yet: refused.
    assert!(
        execute(
            &mut s,
            "sketch.constrain",
            &json!({"kind": "tangent", "entities": [line, sp]})
        )
        .is_err()
    );
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "coincident", "entities": [end, first]}),
    );
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "tangent", "entities": [line, sp]}),
    );
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
}

#[test]
fn a_conic_takes_a_rho_and_can_be_tangent_to_a_line() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.conic",
        json!({"start": [0, 0], "end": [20, 0], "apex": [8, 10], "rho": 0.4}),
    );
    let c = ids(&r["entities"])[0];
    let e = entity(&mut s, c);
    assert_eq!(e["kind"], "conic");
    assert_eq!(e["rho"], 0.4);
    run(&mut s, "sketch.conic_rho", json!({"entity": c, "rho": 0.7}));
    assert_eq!(entity(&mut s, c)["rho"], 0.7);
    for bad in [0.0, 1.0, 2.0] {
        assert!(
            execute(
                &mut s,
                "sketch.conic_rho",
                &json!({"entity": c, "rho": bad})
            )
            .is_err()
        );
    }
    // A line ending at the start: tangent keeps the apex on the line.
    let r = run(
        &mut s,
        "sketch.line",
        json!({"start": [-10, 5], "end": [0, 0]}),
    );
    let line = ids(&r["entities"])[0];
    let end = entity(&mut s, line)["end"].as_u64().unwrap();
    let start = entity(&mut s, c)["start"].as_u64().unwrap();
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "coincident", "entities": [end, start]}),
    );
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "tangent", "entities": [line, c]}),
    );
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
    let e = entity(&mut s, c);
    let l = entity(&mut s, line);
    let p = |v: &Value| (v[0].as_f64().unwrap(), v[1].as_f64().unwrap());
    let (a, f, t) = (p(&e["apex_at"]), p(&l["from"]), p(&l["to"]));
    // The sine of the angle between the line and the way to the apex
    // (positions come rounded to 1e-6 mm).
    let (lx, ly, ax, ay) = (t.0 - f.0, t.1 - f.1, a.0 - f.0, a.1 - f.1);
    let sine = (lx * ay - ly * ax) / (lx.hypot(ly) * ax.hypot(ay));
    assert!(sine.abs() < 1e-6, "apex off the line: {sine}");
}

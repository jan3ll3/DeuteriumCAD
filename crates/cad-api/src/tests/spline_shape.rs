//! Change Spline Degree, Convert Spline, and trim, extend and break of
//! splines and conics through the commands.

use super::{ids, info, new_sketch, run};
use crate::{Session, execute};
use serde_json::{Value, json};

fn entity(s: &mut Session, id: u64) -> Value {
    info(s)["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
        .unwrap_or_else(|| panic!("no entity {id}"))
        .clone()
}

fn entities_of(s: &mut Session, kind: &str) -> Vec<u64> {
    info(s)["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == kind)
        .map(|e| e["id"].as_u64().unwrap())
        .collect()
}

fn control(s: &mut Session, degree: u64) -> u64 {
    let r = run(
        s,
        "sketch.spline",
        json!({
            "mode": "control_point",
            "degree": degree,
            "points": [[0, 0], [10, 12], [20, -6], [30, 10], [40, -4], [50, 6]]
        }),
    );
    ids(&r["entities"])[0]
}

fn fit(s: &mut Session) -> u64 {
    let r = run(
        s,
        "sketch.spline",
        json!({"points": [[0, 0], [10, 12], [20, -6], [30, 10], [40, -4], [50, 6]]}),
    );
    ids(&r["entities"])[0]
}

#[test]
fn change_spline_degree_raises_and_lowers_in_one_undo_step() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let sp = control(&mut s, 3);
    let before = ids(&entity(&mut s, sp)["points"]).len();
    let r = run(
        &mut s,
        "sketch.spline_degree",
        json!({"entity": sp, "degree": 5}),
    );
    assert_eq!(r["degree"], 5);
    let e = entity(&mut s, sp);
    assert_eq!(e["degree"], 5);
    let after = ids(&e["points"]).len();
    assert!(after > before, "{before} -> {after}");
    assert_eq!(r["control_points"].as_u64(), Some(after as u64));
    run(&mut s, "document.undo", json!({}));
    assert_eq!(entity(&mut s, sp)["degree"], 3);
    // Found by a point near it; back down to 3.
    run(
        &mut s,
        "sketch.spline_degree",
        json!({"at": [50, 6], "degree": 5}),
    );
    run(
        &mut s,
        "sketch.spline_degree",
        json!({"at": [0, 0], "degree": 3}),
    );
    let e = entity(&mut s, sp);
    assert_eq!(e["degree"], 3);
    assert_eq!(ids(&e["points"]).len(), before);
    // Refused: a bad degree, a fit point spline.
    assert!(
        execute(
            &mut s,
            "sketch.spline_degree",
            &json!({"entity": sp, "degree": 9})
        )
        .is_err()
    );
    let f = fit(&mut s);
    assert!(
        execute(
            &mut s,
            "sketch.spline_degree",
            &json!({"entity": f, "degree": 5})
        )
        .is_err()
    );
}

#[test]
fn convert_spline_toggles_between_fit_and_control_points() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let sp = fit(&mut s);
    let r = run(&mut s, "sketch.spline_convert", json!({"entity": sp}));
    assert_eq!(r["type"], "control_point");
    assert_eq!(entity(&mut s, sp)["fit"], false);
    let r = run(
        &mut s,
        "sketch.spline_convert",
        json!({"entity": sp, "to": "fit"}),
    );
    assert_eq!(r["type"], "fit_point");
    assert_eq!(entity(&mut s, sp)["fit"], true);
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
    run(&mut s, "document.undo", json!({}));
    assert_eq!(entity(&mut s, sp)["fit"], false);
    assert!(
        execute(
            &mut s,
            "sketch.spline_convert",
            &json!({"entity": sp, "to": "bezier"})
        )
        .is_err()
    );
}

#[test]
fn trim_extend_and_break_take_splines_and_conics() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let sp = control(&mut s, 3);
    run(
        &mut s,
        "sketch.line",
        json!({"start": [15, -30], "end": [15, 30]}),
    );
    run(
        &mut s,
        "sketch.line",
        json!({"start": [35, -30], "end": [35, 30]}),
    );
    let r = run(&mut s, "sketch.trim", json!({"at": [25, 2], "entity": sp}));
    assert_eq!(ids(&r["created"]).len(), 1, "{r}");
    assert_eq!(entities_of(&mut s, "spline").len(), 2);
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
    // Break the first piece.
    run(&mut s, "sketch.break", json!({"entity": sp, "at": [8, 6]}));
    assert_eq!(entities_of(&mut s, "spline").len(), 3);
    run(&mut s, "document.undo", json!({}));
    run(&mut s, "document.undo", json!({}));
    assert_eq!(entities_of(&mut s, "spline").len(), 1);

    // A conic extended to a line along the same conic.
    let r = run(
        &mut s,
        "sketch.conic",
        json!({"start": [100, 0], "end": [120, 0], "apex": [110, 10], "rho": 0.5}),
    );
    let c = ids(&r["entities"])[0];
    run(
        &mut s,
        "sketch.line",
        json!({"start": [130, -40], "end": [130, 40]}),
    );
    run(
        &mut s,
        "sketch.extend",
        json!({"entity": c, "at": [119, 1]}),
    );
    let e = entity(&mut s, c);
    let end = e["to"][0].as_f64().unwrap();
    assert!((end - 130.0).abs() < 1e-6, "{e}");
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
}

#[test]
fn a_curvature_handle_is_an_arc_that_toggles_with_its_tangent_handle() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let sp = fit(&mut s);
    let pt = ids(&entity(&mut s, sp)["points"])[2];
    let r = run(
        &mut s,
        "sketch.spline_curvature_handle",
        json!({"point": pt, "radius": 12}),
    );
    let arc = r["arc"].as_u64().unwrap();
    let a = entity(&mut s, arc);
    assert_eq!(a["kind"], "arc");
    assert_eq!(a["construction"], true);
    let e = entity(&mut s, sp);
    assert_eq!(e["curvature_handles"][0]["arc"], arc);
    assert_eq!(e["curvature_handles"][0]["index"], 2);
    assert_eq!(e["handles"][0]["index"], 2, "the tangent handle came along");
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
    // A radius dimension on the arc drives the curvature.
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "radius", "entities": [arc], "value": 20}),
    );
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
    // Toggle off: the arc goes, the tangent handle stays; one undo brings
    // the arc back.
    let r = run(
        &mut s,
        "sketch.spline_curvature_handle",
        json!({"point": pt}),
    );
    assert!(r["arc"].is_null());
    assert_eq!(entity(&mut s, sp)["curvature_handles"], json!([]));
    run(&mut s, "document.undo", json!({}));
    assert_eq!(entity(&mut s, sp)["curvature_handles"][0]["arc"], arc);
    // Control point splines have none.
    let c = control(&mut s, 3);
    let cp = ids(&entity(&mut s, c)["points"])[1];
    assert!(
        execute(
            &mut s,
            "sketch.spline_curvature_handle",
            &json!({"point": cp, "entity": c})
        )
        .is_err()
    );
}

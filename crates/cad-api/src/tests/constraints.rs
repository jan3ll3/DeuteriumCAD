//! Geometric constraints through `sketch.constrain`, the way the
//! constraint tools take their picks (`docs/behaviour/sketch.md`
//! 5.1 to 5.3, 5.6): what each takes and the message for what it does not,
//! the reference pick staying still, several entities at once, Fix/UnFix,
//! over-constraint refusals, and one undo step per command.

use super::*;

fn line(s: &mut Session, a: [f64; 2], b: [f64; 2]) -> u64 {
    run(s, "sketch.line", json!({"start": a, "end": b}))["entities"][0]
        .as_u64()
        .unwrap()
}

fn point(s: &mut Session, at: [f64; 2]) -> u64 {
    run(s, "sketch.point", json!({"at": at}))["entities"][0]
        .as_u64()
        .unwrap()
}

fn circle(s: &mut Session, c: [f64; 2], r: f64) -> u64 {
    run(s, "sketch.circle", json!({"center": c, "radius": r}))["entities"][0]
        .as_u64()
        .unwrap()
}

fn entity(s: &mut Session, id: u64) -> Value {
    info(s)["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("no entity {id}"))
}

fn xy(v: &Value) -> (f64, f64) {
    (v[0].as_f64().unwrap(), v[1].as_f64().unwrap())
}

/// The end points of a line.
fn ends(s: &mut Session, l: u64) -> ((f64, f64), (f64, f64)) {
    let e = entity(s, l);
    (xy(&e["from"]), xy(&e["to"]))
}

fn length(s: &mut Session, l: u64) -> f64 {
    let (a, b) = ends(s, l);
    ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
}

fn kinds(s: &mut Session) -> Vec<String> {
    info(s)["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["kind"].as_str().unwrap().to_string())
        .collect()
}

fn constrain(s: &mut Session, kind: &str, entities: &[u64]) -> Result<Value, crate::ApiError> {
    execute(
        s,
        "sketch.constrain",
        &json!({"kind": kind, "entities": entities, "redundant": "refuse"}),
    )
}

fn refused(s: &mut Session, kind: &str, entities: &[u64]) -> String {
    let n = kinds(s).len();
    let err = constrain(s, kind, entities).expect_err("refused");
    assert_eq!(kinds(s).len(), n, "nothing was added");
    err.to_string()
}

#[test]
fn wrong_entities_are_refused_saying_what_the_constraint_takes() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let a = line(&mut s, [0.0, 0.0], [20.0, 2.0]);
    let b = line(&mut s, [0.0, 10.0], [20.0, 15.0]);
    let c = circle(&mut s, [40.0, 0.0], 5.0);
    let p = point(&mut s, [5.0, 30.0]);
    for (kind, ents, want) in [
        (
            "parallel",
            vec![a, c],
            "Parallel takes two lines (not a circle)",
        ),
        ("parallel", vec![a], "Parallel takes two lines"),
        ("tangent", vec![a, b], "Two lines cannot be tangent"),
        ("coincident", vec![a, c], "not two curves"),
        ("midpoint", vec![p, c], "not a circle"),
        ("concentric", vec![c, a], "not a line"),
        ("collinear", vec![a, c], "not a circle"),
        ("equal", vec![a, c], "not both"),
        ("symmetric", vec![p, a], "Symmetry takes"),
        ("horizontal_vertical", vec![c], "not a circle"),
        ("perpendicular", vec![p, a], "not a point"),
        ("curvature", vec![a, c], "not a circle"),
        (
            "curvature",
            vec![a, b],
            "lines and arcs cannot be curvature continuous",
        ),
    ] {
        let msg = refused(&mut s, kind, &ents);
        assert!(msg.contains(want), "{kind}: {msg}");
    }
    // A value, a driven flag or an orientation make no sense for them.
    for extra in [
        json!({"value": 3}),
        json!({"driven": true}),
        json!({"orientation": "horizontal"}),
    ] {
        let mut args = json!({"kind": "parallel", "entities": [a, b]});
        for (k, v) in extra.as_object().unwrap() {
            args[k] = v.clone();
        }
        assert!(
            execute(&mut s, "sketch.constrain", &args).is_err(),
            "{args}"
        );
    }
    let bad = json!({"kind": "parallel", "entities": [a, b], "redundant": "maybe"});
    assert!(execute(&mut s, "sketch.constrain", &bad).is_err());
}

#[test]
fn coincident_with_a_curve_and_midpoint_in_either_order_do_what_they_say() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let l = line(&mut s, [0.0, 0.0], [20.0, 0.0]);
    let p = point(&mut s, [7.0, 5.0]);
    // Coincident of a point and a curve puts the point on the curve (it used
    // to add a coincidence that did nothing).
    let r = constrain(&mut s, "coincident", &[l, p]).unwrap();
    assert_eq!(r["constraints"].as_array().unwrap().len(), 1);
    assert!(kinds(&mut s).contains(&"Point on curve".to_string()));
    // (The reference moves a millionth of the way: the anchored solve.)
    let at = xy(&entity(&mut s, p)["at"]);
    assert!(at.1.abs() < 1e-4, "{at:?}");
    // Midpoint with the line picked first: the point moves, the line stays.
    let q = point(&mut s, [3.0, 9.0]);
    constrain(&mut s, "midpoint", &[l, q]).unwrap();
    let at = xy(&entity(&mut s, q)["at"]);
    assert!((at.0 - 10.0).abs() < 1e-4 && at.1.abs() < 1e-4, "{at:?}");
    assert!((length(&mut s, l) - 20.0).abs() < 1e-4, "the line stayed");
    // ...and on an arc, the middle of the arc.
    let arc = run(
        &mut s,
        "sketch.arc",
        json!({"start": [40.0, 0.0], "end": [30.0, 10.0], "center": [30.0, 0.0]}),
    )["entities"][0]
        .as_u64()
        .unwrap();
    let m = point(&mut s, [50.0, 20.0]);
    constrain(&mut s, "midpoint", &[m, arc]).unwrap();
    let at = xy(&entity(&mut s, m)["at"]);
    let r = 10.0 / 2f64.sqrt();
    assert!(
        (at.0 - 30.0 - r).abs() < 1e-4 && (at.1 - r).abs() < 1e-4,
        "{at:?}"
    );
}

#[test]
fn horizontal_vertical_takes_the_nearer_axis() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let deg = |d: f64| [20.0 * d.to_radians().cos(), 20.0 * d.to_radians().sin()];
    let flat = line(&mut s, [0.0, 0.0], deg(10.0));
    let steep = line(&mut s, [0.0, 0.0], deg(80.0));
    constrain(&mut s, "horizontal_vertical", &[flat, steep]).unwrap();
    let k = kinds(&mut s);
    assert!(
        k.contains(&"Horizontal".into()) && k.contains(&"Vertical".into()),
        "{k:?}"
    );
    let (a, b) = ends(&mut s, flat);
    assert!((a.1 - b.1).abs() < 1e-6);
    let (a, b) = ends(&mut s, steep);
    assert!((a.0 - b.0).abs() < 1e-6);
    // Two points: the second lines up with the first, which stays.
    let p = point(&mut s, [40.0, 10.0]);
    let q = point(&mut s, [70.0, 14.0]);
    constrain(&mut s, "horizontal_vertical", &[p, q]).unwrap();
    let (a, b) = (xy(&entity(&mut s, p)["at"]), xy(&entity(&mut s, q)["at"]));
    assert!(
        (a.0 - 40.0).abs() < 1e-4 && (a.1 - 10.0).abs() < 1e-4,
        "{a:?}"
    );
    assert!(
        (b.1 - a.1).abs() < 1e-6 && (b.0 - 70.0).abs() < 1e-4,
        "{b:?}"
    );
}

#[test]
fn equal_concentric_and_collinear_take_any_number_after_the_reference_in_one_undo_step() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let a = line(&mut s, [0.0, 0.0], [30.0, 0.0]);
    let b = line(&mut s, [0.0, 10.0], [12.0, 14.0]);
    let c = line(&mut s, [0.0, 20.0], [5.0, 30.0]);
    let r = constrain(&mut s, "equal", &[a, b, c]).unwrap();
    assert_eq!(r["constraints"].as_array().unwrap().len(), 2);
    assert_close(
        length(&mut s, a),
        30.0,
        1e-4,
        "the reference keeps its size",
    );
    for l in [b, c] {
        assert_close(length(&mut s, l), length(&mut s, a), 1e-6, "takes the size");
    }
    run(&mut s, "document.undo", json!({}));
    assert!(kinds(&mut s).is_empty(), "one command, one undo step");
    // Concentric: the later centres move onto the first.
    let c1 = circle(&mut s, [50.0, 0.0], 5.0);
    let c2 = circle(&mut s, [58.0, 3.0], 2.0);
    let c3 = circle(&mut s, [45.0, -6.0], 8.0);
    constrain(&mut s, "concentric", &[c1, c2, c3]).unwrap();
    for c in [c1, c2, c3] {
        let at = xy(&entity(&mut s, c)["at"]);
        assert!(
            (at.0 - 50.0).abs() < 1e-4 && at.1.abs() < 1e-4,
            "{c}: {at:?}"
        );
    }
    // Collinear: onto the line of the first.
    let d = line(&mut s, [40.0, 30.0], [50.0, 32.0]);
    constrain(&mut s, "collinear", &[a, d]).unwrap();
    let ((x0, y0), (x1, y1)) = ends(&mut s, a);
    assert!(y0.abs() < 1e-3 && y1.abs() < 1e-3, "the reference stayed");
    // (sketch.info rounds to micrometres.)
    for (px, py) in [ends(&mut s, d).0, ends(&mut s, d).1] {
        let cross = (x1 - x0) * (py - y0) - (y1 - y0) * (px - x0);
        assert!(cross.abs() / (x1 - x0).hypot(y1 - y0) < 1e-5, "{px} {py}");
    }
}

#[test]
fn fix_locks_geometry_and_unfix_releases_it() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let l = line(&mut s, [0.0, 0.0], [20.0, 5.0]);
    let free = dof(&mut s);
    constrain(&mut s, "fix", &[l]).unwrap();
    assert_eq!(dof(&mut s), free - 4);
    let msg = refused(&mut s, "fix", &[l]);
    assert!(
        msg.contains("fixed already") && msg.contains("unfix"),
        "{msg}"
    );
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "unfix", "entities": [l]}),
    );
    assert_eq!(r["removed"].as_array().unwrap().len(), 1);
    assert_eq!(dof(&mut s), free);
    let msg = execute(
        &mut s,
        "sketch.constrain",
        &json!({"kind": "unfix", "entities": [l]}),
    )
    .unwrap_err()
    .to_string();
    assert!(msg.contains("not fixed"), "{msg}");
    // Projected geometry is fixed already.
    let origin = info(&mut s)["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["reference"] == true)
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    assert!(refused(&mut s, "fix", &[origin]).contains("projected"));
}

#[test]
fn a_conflicting_or_redundant_constraint_on_a_defined_rectangle_is_refused() {
    // CST-13: a fully constrained rectangle.
    let mut s = Session::new();
    new_sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0.0, 0.0], "corner2": [40.0, 20.0]}),
    );
    let lines: Vec<u64> = r["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_u64)
        .collect();
    let corner = info(&mut s)["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "point" && e["reference"] != true)
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    constrain(&mut s, "fix", &[corner]).unwrap();
    for l in &lines[..2] {
        run(
            &mut s,
            "sketch.constrain",
            json!({"kind": "length", "entities": [l]}),
        );
    }
    assert_eq!(dof(&mut s), 0);
    let before = kinds(&mut s);
    // The bottom made parallel to the right side conflicts...
    let msg = refused(&mut s, "parallel", &[lines[0], lines[1]]);
    assert!(msg.contains("conflicts"), "{msg}");
    // ...and the bottom made parallel to the top is implied already.
    let msg = refused(&mut s, "parallel", &[lines[0], lines[2]]);
    assert!(msg.contains("over-constrain"), "{msg}");
    assert_eq!(kinds(&mut s), before);
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
    // Undo has nothing of them to take back.
    assert!(!s.document.can_redo());
}

#[test]
fn symmetric_lines_mirror_each_other_about_the_line_of_symmetry() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let axis = line(&mut s, [0.0, -10.0], [0.0, 30.0]);
    constrain(&mut s, "fix", &[axis]).unwrap();
    let a = line(&mut s, [-5.0, 0.0], [-12.0, 18.0]);
    let b = line(&mut s, [6.0, 1.0], [11.0, 17.0]);
    // Picked in any order: the line among two lines is the last pick, among
    // two points or circles the one line.
    constrain(&mut s, "symmetric", &[a, b, axis]).unwrap();
    let (p, q) = ends(&mut s, a);
    let (m, n) = ends(&mut s, b);
    assert!(
        (m.0 + p.0).abs() < 1e-6 && (m.1 - p.1).abs() < 1e-6,
        "{m:?} {p:?}"
    );
    assert!(
        (n.0 + q.0).abs() < 1e-6 && (n.1 - q.1).abs() < 1e-6,
        "{n:?} {q:?}"
    );
    let c1 = circle(&mut s, [-20.0, 5.0], 3.0);
    let c2 = circle(&mut s, [18.0, 7.0], 4.0);
    constrain(&mut s, "symmetric", &[axis, c1, c2]).unwrap();
    let (e1, e2) = (entity(&mut s, c1), entity(&mut s, c2));
    let (a1, a2) = (xy(&e1["at"]), xy(&e2["at"]));
    assert!((a1.0 + a2.0).abs() < 1e-6 && (a1.1 - a2.1).abs() < 1e-6);
    assert_close(
        e1["radius"].as_f64().unwrap(),
        e2["radius"].as_f64().unwrap(),
        1e-6,
        "radii",
    );
}

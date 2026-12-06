//! Dimensions through the commands: driven
//! (reference) dimensions and the over-constraint alternative, named
//! dimensions as model parameters, `Name=value`, the radius/diameter switch
//! and the orientation of distances.

use super::*;

/// A constraint of the active sketch as `sketch.info` lists it.
fn constraint(s: &mut Session, id: &Value) -> Value {
    info(s)["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == *id)
        .cloned()
        .unwrap_or_else(|| panic!("no constraint {id}"))
}

/// The id of the first constraint of a kind on an entity.
fn constraint_on(s: &mut Session, kind: &str, entity: u64) -> Value {
    info(s)["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == kind && c["entities"].as_array().unwrap().contains(&json!(entity)))
        .map(|c| c["id"].clone())
        .unwrap_or_else(|| panic!("no {kind} on {entity}"))
}

fn constraint_count(s: &mut Session) -> usize {
    info(s)["constraints"].as_array().unwrap().len()
}

/// A parameter of `parameter.list` by name (null when there is none).
fn param(s: &mut Session, name: &str) -> Value {
    run(s, "parameter.list", json!({}))["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == name)
        .cloned()
        .unwrap_or(Value::Null)
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

fn line_length(s: &mut Session, line: u64) -> f64 {
    let e = modify_entities(s)
        .into_iter()
        .find(|e| e["id"] == line)
        .unwrap();
    let (a, b) = (&e["from"], &e["to"]);
    (num(&a[0]) - num(&b[0])).hypot(num(&a[1]) - num(&b[1]))
}

fn new_line(s: &mut Session, from: [f64; 2], to: [f64; 2]) -> u64 {
    run(s, "sketch.line", json!({"start": from, "end": to}))["entities"][0]
        .as_u64()
        .unwrap()
}

/// The start and end point ids of a line.
fn line_ends(s: &mut Session, line: u64) -> (Value, Value) {
    let e = modify_entities(s)
        .into_iter()
        .find(|e| e["id"] == line)
        .unwrap();
    (e["start"].clone(), e["end"].clone())
}

#[test]
fn dimension_command_schemas() {
    let constrain = find_command("sketch.constrain").unwrap().schema();
    let props = &constrain["properties"];
    assert_eq!(props["driven"]["type"], json!(["boolean", "string"]));
    assert!(
        props["driven"]["description"]
            .as_str()
            .unwrap()
            .contains("auto")
    );
    assert_eq!(props["orientation"]["type"], "string");
    assert_eq!(constrain["required"], json!(["kind", "entities"]));
    let set = find_command("sketch.set_dimension").unwrap().schema();
    assert_eq!(
        set["required"],
        json!(["constraint"]),
        "value is optional now"
    );
    assert_eq!(
        set["properties"]["value"]["type"],
        json!(["string", "number"])
    );
    assert_eq!(set["properties"]["driven"]["type"], "boolean");
    assert_eq!(set["properties"]["kind"]["type"], "string");
    let rename = find_command("sketch_rename_dimension").expect("MCP tool name");
    assert_eq!(rename.schema()["required"], json!(["constraint", "name"]));
    assert!(
        matching_commands("rename dimension", &[crate::Context::Sketch])
            .iter()
            .any(|m| m.spec.name == "sketch.rename_dimension")
    );
    let list = find_command("parameter.list").unwrap();
    assert!(list.description.contains("model parameters"));
}

#[test]
fn driven_dimensions_measure_and_toggle() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let (lines, p0) = transform_pinned_rectangle(&mut s);
    assert_eq!(dof(&mut s), 0);
    let p2 = transform_line_end(&mut s, lines[1]);
    // DIM-13: a diagonal on a defined rectangle would over-constrain it.
    let err = execute(
        &mut s,
        "sketch.constrain",
        &json!({"kind": "distance", "entities": [p0, p2]}),
    )
    .unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("over-constrain") && msg.contains("driven"),
        "{msg}"
    );
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "distance", "entities": [p0, p2], "driven": true}),
    );
    assert_eq!(
        (&r["driven"], &r["name"], &r["unit"]),
        (&json!(true), &json!("d3"), &json!("mm"))
    );
    assert_close(num(&r["value"]), 2000f64.sqrt(), 1e-6, "measured diagonal");
    let diagonal = r["constraint"].clone();
    assert_eq!(
        dof(&mut s),
        0,
        "a driven dimension takes no degree of freedom"
    );
    assert_eq!(info(&mut s)["solve"]["redundant"], 0);
    let c = constraint(&mut s, &diagonal);
    assert_eq!((&c["driven"], &c["name"]), (&json!(true), &json!("d3")));
    // It follows the geometry it measures.
    let width = constraint_on(&mut s, "Length", lines[0]);
    run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": width, "value": 60}),
    );
    let measured = num(&constraint(&mut s, &diagonal)["value"]);
    assert_close(measured, 4000f64.sqrt(), 1e-6, "diagonal after the resize");
    // It takes no value...
    let err = execute(
        &mut s,
        "sketch.set_dimension",
        &json!({"constraint": diagonal, "value": 50}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("driven"), "{err}");
    assert!(
        execute(
            &mut s,
            "sketch.constrain",
            &json!({"kind": "distance", "entities": [p0, p2], "driven": true, "value": 5}),
        )
        .is_err()
    );
    // ...and making it driving would over-constrain the sketch (DIM-14).
    let err = execute(
        &mut s,
        "sketch.set_dimension",
        &json!({"constraint": diagonal, "driven": false}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("over-constrain"), "{err}");
    assert_eq!(
        constraint(&mut s, &diagonal)["driven"],
        true,
        "it stays driven"
    );
    // Toggle Driven on the width frees it; then the diagonal can drive.
    let r = run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": width, "driven": true}),
    );
    assert_eq!(r["driven"], true);
    assert_eq!(dof(&mut s), 1, "the width is free now");
    let r = run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": diagonal, "driven": false, "value": 50}),
    );
    assert_eq!(r["driven"], false);
    assert_eq!(dof(&mut s), 0);
    let measured = num(&constraint(&mut s, &width)["value"]);
    assert_close(measured, 2100f64.sqrt(), 1e-6, "the width measures");
    // Only dimensions can be driven.
    let h = constraint_on(&mut s, "Horizontal", lines[0]);
    assert!(
        execute(
            &mut s,
            "sketch.set_dimension",
            &json!({"constraint": h, "driven": true}),
        )
        .is_err()
    );
    // Each toggle is one undo step.
    run(&mut s, "document.undo", json!({}));
    assert_eq!(constraint(&mut s, &diagonal)["driven"], true);
    assert_eq!(dof(&mut s), 1);
}

#[test]
fn an_over_constraining_dimension_names_the_driven_alternative() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let l = new_line(&mut s, [0.0, 0.0], [10.0, 0.0]);
    let (start, end) = line_ends(&mut s, l);
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "fix", "entities": [start]}),
    );
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "horizontal", "entities": [l]}),
    );
    let len = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l], "value": 10}),
    );
    assert_eq!(len["name"], "d1");
    let n = constraint_count(&mut s);
    // Consistent but redundant: refused, naming the alternative.
    let err = execute(
        &mut s,
        "sketch.constrain",
        &json!({"kind": "distance", "entities": [start, end], "value": 10}),
    )
    .unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("over-constrain") && msg.contains("driven: \"auto\""),
        "{msg}"
    );
    assert_eq!(constraint_count(&mut s), n, "nothing was added");
    // Conflicting: refused as before, with the same alternative.
    let err = execute(
        &mut s,
        "sketch.constrain",
        &json!({"kind": "length", "entities": [l], "value": 25}),
    )
    .unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("conflicts") && msg.contains("driven"), "{msg}");
    // "auto" adds it as a driven dimension instead of failing.
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "distance", "entities": [start, end], "value": 25, "driven": "auto"}),
    );
    assert_eq!(
        (&r["driven"], &r["over_constrained"]),
        (&json!(true), &json!(true)),
        "{r}"
    );
    assert_close(
        num(&r["value"]),
        10.0,
        1e-9,
        "the measurement, not the value asked for",
    );
    assert_eq!(constraint_count(&mut s), n + 1);
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
    // ...and drives when it can.
    let free = new_line(&mut s, [0.0, 5.0], [7.0, 5.0]);
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [free], "value": 12, "driven": "auto"}),
    );
    assert_eq!(r["driven"], false);
    assert!(r["over_constrained"].is_null());
    assert_close(line_length(&mut s, free), 12.0, 1e-6, "driving length");
    // Every command above is one undo step, the fallback included.
    for _ in 0..3 {
        run(&mut s, "document.undo", json!({}));
    }
    assert_eq!(constraint_count(&mut s), n);
    // Geometric constraints refuse only conflicts by default (the drawing
    // tools' automatic constraints rely on it); the constraint tools
    // pass redundant: "refuse", and then one the others already imply
    // over-constrains the sketch too (5.6). They cannot be driven.
    let n = constraint_count(&mut s);
    let err = execute(
        &mut s,
        "sketch.constrain",
        &json!({"kind": "horizontal", "entities": [l], "redundant": "refuse"}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("over-constrain"), "{err}");
    assert_eq!(constraint_count(&mut s), n);
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "horizontal", "entities": [l]}),
    );
    assert!(
        execute(
            &mut s,
            "sketch.constrain",
            &json!({"kind": "vertical", "entities": [l], "driven": "auto"}),
        )
        .is_err()
    );
    // Dimensioning the line again without a value returns its dimension.
    let n = constraint_count(&mut s);
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l]}),
    );
    assert_eq!(
        (&r["existing"], &r["constraint"]),
        (&json!(true), &len["constraint"])
    );
    assert_eq!(constraint_count(&mut s), n);
}

#[test]
fn name_equals_value_creates_a_parameter() {
    let mut s = Session::new();
    new_sketch(&mut s);
    // DIM-11: `Width=50` in the value of a new dimension.
    let l = new_line(&mut s, [0.0, 0.0], [10.0, 0.0]);
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l], "value": "Width=50"}),
    );
    assert_eq!(
        (&r["expression"], &r["name"]),
        (&json!("Width"), &json!("d1"))
    );
    let width = param(&mut s, "Width");
    assert_eq!(
        (&width["kind"], &width["expression"], &width["unit"]),
        (&json!("user"), &json!("50 mm"), &json!("mm"))
    );
    assert_close(num(&width["value"]), 50.0, 1e-12, "Width");
    assert_close(line_length(&mut s, l), 50.0, 1e-6, "bound to Width");
    run(
        &mut s,
        "parameter.set",
        json!({"name": "Width", "expression": "70 mm"}),
    );
    assert_close(line_length(&mut s, l), 70.0, 1e-6, "follows Width");
    // On an existing dimension (spec 6.4).
    let m = new_line(&mut s, [0.0, 10.0], [5.0, 10.0]);
    let d2 = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [m]}),
    )["constraint"]
        .clone();
    let r = run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": d2, "value": "Depth = 2*6"}),
    );
    assert_eq!(r["expression"], "Depth");
    assert_eq!(param(&mut s, "Depth")["expression"], "2*6");
    assert_close(line_length(&mut s, m), 12.0, 1e-6, "Depth");
    // The name must be new and valid; a failure changes nothing.
    let err = execute(
        &mut s,
        "sketch.set_dimension",
        &json!({"constraint": d2, "value": "Width=80"}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("already exists"), "{err}");
    assert_eq!(param(&mut s, "Width")["expression"], "70 mm");
    assert_eq!(constraint(&mut s, &d2)["expression"], "Depth");
    for bad in ["2x=5", "mm=5", "W=", "W=1=2"] {
        assert!(
            execute(
                &mut s,
                "sketch.set_dimension",
                &json!({"constraint": d2, "value": bad}),
            )
            .is_err(),
            "{bad}"
        );
    }
    // Angles get degrees.
    let a = new_line(&mut s, [20.0, 0.0], [30.0, 0.0]);
    let b = new_line(&mut s, [20.0, 2.0], [28.0, 8.0]);
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "angle", "entities": [a, b], "value": "Tilt=30"}),
    );
    assert_eq!(param(&mut s, "Tilt")["expression"], "30 deg");
    assert_close(num(&r["value"]), 30.0, 1e-9, "angle");
    assert_eq!(r["unit"], "deg");
    // A parameter a dimension uses cannot be deleted.
    let err = execute(&mut s, "parameter.remove", &json!({"name": "Width"})).unwrap_err();
    assert!(err.to_string().contains("d1"), "{err}");
    // Creating the parameter and the dimension was one undo step.
    run(&mut s, "document.undo", json!({}));
    assert!(param(&mut s, "Tilt").is_null());
    assert_eq!(modify_constraints(&mut s, "Angle"), 0);
}

#[test]
fn dimensions_are_model_parameters() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "tilt", "expression": "30 deg"}),
    );
    let sketch = new_sketch(&mut s);
    transform_pinned_rectangle(&mut s);
    let list = run(&mut s, "parameter.list", json!({}))["parameters"].clone();
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 3, "{list:?}");
    let user = &list[0];
    assert_eq!(
        (&user["name"], &user["kind"], &user["unit"]),
        (&json!("tilt"), &json!("user"), &json!("deg"))
    );
    assert_close(num(&user["value"]), 30.0, 1e-12, "angles are degrees");
    let d1 = &list[1];
    assert_eq!(
        (
            &d1["name"],
            &d1["kind"],
            &d1["unit"],
            &d1["expression"],
            &d1["comment"]
        ),
        (
            &json!("d1"),
            &json!("model"),
            &json!("mm"),
            &json!("40 mm"),
            &json!("")
        )
    );
    assert_eq!(
        (&d1["sketch"], &d1["driven"], &d1["dimension"]),
        (&json!(sketch), &json!(false), &json!("Length"))
    );
    assert!(d1["constraint"].is_u64());
    assert_close(num(&d1["value"]), 40.0, 1e-12, "d1");
    assert_eq!(
        run(&mut s, "document.info", json!({}))["parameters"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    // A feature value references a dimension.
    run(&mut s, "sketch.finish", json!({}));
    let ex = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sketch, "distance": "d1 / 4"}),
    );
    let body = ex["feature"]["created"][0].as_str().unwrap().to_string();
    let extrude = ex["feature"]["id"].clone();
    let volume = |s: &mut Session| num(&run(s, "body.info", json!({"body": body}))["volume"]);
    assert_close(volume(&mut s), 40.0 * 20.0 * 10.0, 1e-3, "d1 / 4");
    // parameter.set on a model parameter sets the dimension.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "d1", "expression": 60}),
    );
    assert_close(volume(&mut s), 60.0 * 20.0 * 15.0, 1e-3, "d1 = 60");
    let r = run(
        &mut s,
        "parameter.set",
        json!({"name": "d2", "expression": "d1 / 2"}),
    );
    assert_eq!(r["kind"], "model");
    assert_close(volume(&mut s), 60.0 * 30.0 * 15.0, 1e-3, "d2 = d1 / 2");
    let d2 = param(&mut s, "d2");
    assert_eq!(
        (&d2["expression"], &d2["bound"]),
        (&json!("d1 / 2"), &json!(true))
    );
    assert!(
        execute(
            &mut s,
            "parameter.set",
            &json!({"name": "d1", "expression": 10, "comment": "no"}),
        )
        .is_err(),
        "model parameters have no comment"
    );
    // Renaming rewrites every reference.
    run(
        &mut s,
        "parameter.rename",
        json!({"old": "d1", "new": "Width"}),
    );
    let f = run(&mut s, "feature.get", json!({"id": extrude}));
    assert_eq!(f["definition"]["Extrude"]["distance"], "Width / 4");
    assert_eq!(param(&mut s, "d2")["expression"], "Width / 2");
    run(&mut s, "sketch.activate", json!({"id": sketch}));
    let height = param(&mut s, "d2")["constraint"].clone();
    let r = run(
        &mut s,
        "sketch.rename_dimension",
        json!({"constraint": height, "name": "Height"}),
    );
    assert_eq!(
        (&r["old_name"], &r["name"]),
        (&json!("d2"), &json!("Height"))
    );
    assert_eq!(constraint(&mut s, &height)["name"], "Height");
    for taken in ["Width", "tilt", "sin", "1x"] {
        assert!(
            execute(
                &mut s,
                "sketch.rename_dimension",
                &json!({"constraint": height, "name": taken}),
            )
            .is_err(),
            "{taken}"
        );
    }
    assert_close(
        volume(&mut s),
        60.0 * 30.0 * 15.0,
        1e-3,
        "renames change nothing",
    );
    // Model parameters go away with their dimension only; a user parameter
    // a dimension uses cannot be deleted.
    assert!(execute(&mut s, "parameter.remove", &json!({"name": "Width"})).is_err());
    run(
        &mut s,
        "parameter.set",
        json!({"name": "h", "expression": "25 mm"}),
    );
    run(
        &mut s,
        "parameter.set",
        json!({"name": "Height", "expression": "h"}),
    );
    assert_close(volume(&mut s), 60.0 * 25.0 * 15.0, 1e-3, "Height = h");
    let err = execute(&mut s, "parameter.remove", &json!({"name": "h"})).unwrap_err();
    assert!(err.to_string().contains("Height in Sketch1"), "{err}");
    run(&mut s, "parameter.remove", json!({"name": "tilt"}));
}

#[test]
fn a_dimension_replaced_by_a_modify_tool_keeps_its_name() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let (lines, _) = transform_pinned_rectangle(&mut s);
    run(
        &mut s,
        "sketch.fillet",
        json!({"entities": [lines[0], lines[1]], "radius": 3}),
    );
    // The width and height now run to the virtual sharp of the old corner,
    // under their old names; the fillet radius is the next dimension.
    assert_eq!(param(&mut s, "d1")["dimension"], "Distance");
    assert_eq!(param(&mut s, "d2")["dimension"], "Distance");
    assert_eq!(param(&mut s, "d3")["dimension"], "Radius");
    run(
        &mut s,
        "parameter.set",
        json!({"name": "d1", "expression": 50}),
    );
    let expect = 50.0 * 20.0 - 9.0 * (1.0 - std::f64::consts::FRAC_PI_4);
    assert_close(
        modify_profile_areas(&mut s)[0],
        expect,
        0.1,
        "d1 still drives the width",
    );
}

#[test]
fn radius_and_diameter_switch_keeps_the_geometry() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "dia", "expression": "12 mm"}),
    );
    new_sketch(&mut s);
    let c = run(
        &mut s,
        "sketch.circle",
        json!({"center": [0, 0], "radius": 5}),
    )["entities"][0]
        .clone();
    let radius = |s: &mut Session, id: &Value| {
        num(&modify_entities(s)
            .into_iter()
            .find(|e| e["id"] == *id)
            .unwrap()["radius"])
    };
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "diameter", "entities": [c], "value": "dia"}),
    );
    let dim = r["constraint"].clone();
    let name = r["name"].clone();
    assert_close(num(&r["value"]), 12.0, 1e-9, "diameter");
    assert_close(radius(&mut s, &c), 6.0, 1e-6, "radius");
    // DIM-07: switch to radius and back; the geometry and the name stay.
    let r = run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": dim, "kind": "radius"}),
    );
    assert_eq!(
        (&r["kind"], &r["expression"], &r["name"]),
        (&json!("Radius"), &json!("(dia)/2"), &name)
    );
    assert_close(num(&r["value"]), 6.0, 1e-9, "radius value");
    assert_close(radius(&mut s, &c), 6.0, 1e-6, "radius kept");
    let r = run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": dim, "kind": "diameter"}),
    );
    assert_eq!(
        (&r["kind"], &r["expression"]),
        (&json!("Diameter"), &json!("dia"))
    );
    assert_close(num(&r["value"]), 12.0, 1e-9, "unwrapped");
    // A plain value halves or doubles.
    run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": dim, "value": 20}),
    );
    let r = run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": dim, "kind": "radius"}),
    );
    assert!(r["expression"].is_null());
    assert_close(num(&r["value"]), 10.0, 1e-9, "radius of 20");
    assert_close(radius(&mut s, &c), 10.0, 1e-6, "circle");
    // Arcs too, driven ones included.
    let a = run(
        &mut s,
        "sketch.arc",
        json!({"center": [30, 0], "start": [34, 0], "end": [30, 4]}),
    )["entities"][0]
        .clone();
    let ra = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "radius", "entities": [a], "driven": true}),
    );
    let r = run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": ra["constraint"], "kind": "diameter"}),
    );
    assert_eq!(
        (&r["kind"], &r["driven"]),
        (&json!("Diameter"), &json!(true))
    );
    assert_close(num(&r["value"]), 8.0, 1e-9, "arc diameter");
    // Only radius and diameter dimensions switch.
    let l = new_line(&mut s, [0.0, 20.0], [5.0, 20.0]);
    let len = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l]}),
    )["constraint"]
        .clone();
    for (cid, kind) in [(&len, "radius"), (&dim, "chord")] {
        assert!(
            execute(
                &mut s,
                "sketch.set_dimension",
                &json!({"constraint": cid, "kind": kind}),
            )
            .is_err(),
            "{kind}"
        );
    }
    assert!(execute(&mut s, "sketch.set_dimension", &json!({"constraint": dim})).is_err());
}

#[test]
fn distance_dimensions_take_an_orientation() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let point = |s: &mut Session, x: f64, y: f64| {
        run(s, "sketch.point", json!({"at": [x, y]}))["entities"][0].clone()
    };
    // DIM-03: horizontal, vertical or aligned between two points.
    let (p, q) = (point(&mut s, 0.0, 0.0), point(&mut s, 30.0, 10.0));
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "distance", "entities": [q, p], "orientation": "horizontal"}),
    );
    assert_eq!(r["kind"], "Horizontal distance");
    assert_close(
        num(&r["value"]),
        30.0,
        1e-9,
        "a size, whatever the pick order",
    );
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "distance", "entities": [p, q], "orientation": "vertical"}),
    );
    assert_eq!(r["kind"], "Vertical distance");
    assert_close(num(&r["value"]), 10.0, 1e-9, "vertical");
    let (a, b) = (point(&mut s, 0.0, 50.0), point(&mut s, 3.0, 54.0));
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "distance", "entities": [a, b], "orientation": "aligned"}),
    );
    assert_eq!(r["kind"], "Distance");
    assert_close(num(&r["value"]), 5.0, 1e-9, "aligned");
    // A value drives the chosen direction.
    let (c, d) = (point(&mut s, 0.0, 80.0), point(&mut s, 10.0, 85.0));
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "distance", "entities": [c, d], "orientation": "horizontal", "value": 40}),
    );
    let at = |s: &mut Session, id: &Value| {
        modify_entities(s)
            .into_iter()
            .find(|e| e["id"] == *id)
            .unwrap()["at"]
            .clone()
    };
    let (pc, pd) = (at(&mut s, &c), at(&mut s, &d));
    assert_close(num(&pd[0]) - num(&pc[0]), 40.0, 1e-6, "horizontal 40");
    // One line: its horizontal or vertical extent, or its length.
    let l = new_line(&mut s, [50.0, 0.0], [55.0, 8.0]);
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l], "orientation": "vertical"}),
    );
    assert_eq!(r["kind"], "Vertical distance");
    assert_close(num(&r["value"]), 8.0, 1e-9, "line height");
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "distance", "entities": [l], "orientation": "aligned"}),
    );
    assert_eq!(r["kind"], "Length");
    // The plain kinds work as before.
    let (e, f) = (point(&mut s, 70.0, 0.0), point(&mut s, 60.0, 3.0));
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "horizontal_distance", "entities": [e, f]}),
    );
    assert_close(num(&r["value"]), -10.0, 1e-9, "signed, in pick order");
    for bad in [
        json!({"kind": "radius", "entities": [l], "orientation": "horizontal"}),
        json!({"kind": "distance", "entities": [e, f], "orientation": "diagonal"}),
        json!({"kind": "distance", "entities": [e], "orientation": "horizontal"}),
    ] {
        assert!(execute(&mut s, "sketch.constrain", &bad).is_err(), "{bad}");
    }
}

#[test]
fn dimension_labels_are_placed_moved_and_reported() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let l = new_line(&mut s, [0.0, 0.0], [40.0, 0.0]);
    // Placed by a position (label_at) when the dimension is made: one undo
    // step for both.
    let depth = s.document.undo_depth();
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l], "label_at": [20.0, -12.0]}),
    );
    assert_eq!(s.document.undo_depth(), depth + 1);
    let cid = r["constraint"].clone();
    assert!(modify_close(&r["label"], 0.0, -12.0), "{}", r["label"]);
    assert!(modify_close(&r["label_at"], 20.0, -12.0));
    let c = constraint(&mut s, &cid);
    assert!(modify_close(&c["label"], 0.0, -12.0), "{c}");
    // The label follows its anchor (the middle of the line) when the
    // geometry changes.
    run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": cid, "value": 60}),
    );
    let c = constraint(&mut s, &cid);
    let anchor_x = num(&c["label_at"][0]);
    let (a, b) = line_ends(&mut s, l);
    let ends: Vec<f64> = modify_entities(&mut s)
        .into_iter()
        .filter(|e| e["id"] == a || e["id"] == b)
        .map(|e| num(&e["at"][0]))
        .collect();
    assert_close(
        anchor_x,
        (ends[0] + ends[1]) * 0.5,
        1e-6,
        "label at the middle",
    );
    // Moving only the label: an offset, then back to automatic; the sketch is
    // not solved again.
    let r = run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": cid, "label": [5.0, 9.0]}),
    );
    assert!(modify_close(&r["label"], 5.0, 9.0));
    assert_eq!(r["regeneration"]["evaluated"], 0, "{r}");
    let r = run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": cid, "label": "auto"}),
    );
    assert!(r["label"].is_null() && r["label_at"].is_null(), "{r}");
    // Dimensions made without a label are laid out automatically.
    let p = run(&mut s, "sketch.point", json!({"at": [10.0, 30.0]}))["entities"][0].clone();
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "point_line_distance", "entities": [p, l]}),
    );
    assert!(r["label"].is_null());
    // An existing dimension picked again takes the new label.
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l], "label": [0.0, 7.0]}),
    );
    assert_eq!((&r["existing"], &r["constraint"]), (&json!(true), &cid));
    assert!(modify_close(&r["label"], 0.0, 7.0));
    // Refusals.
    let h = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "horizontal", "entities": [l]}),
    )["constraint"]
        .clone();
    for bad in [
        json!({"constraint": h, "label": [1.0, 1.0]}),
        json!({"constraint": cid, "label": [1.0, 1.0], "label_at": [2.0, 2.0]}),
        json!({"constraint": cid, "label": [1e12, 0.0]}),
        json!({"constraint": cid, "label": "here"}),
        json!({"constraint": 999, "label": [1.0, 1.0]}),
    ] {
        assert!(
            execute(&mut s, "sketch.set_dimension", &bad).is_err(),
            "{bad}"
        );
    }
    assert!(
        execute(
            &mut s,
            "sketch.constrain",
            &json!({"kind": "parallel", "entities": [l, l], "label": [1.0, 1.0]})
        )
        .is_err()
    );
    let schema = find_command("sketch.set_dimension").unwrap().schema();
    assert_eq!(
        schema["properties"]["label"]["type"],
        json!(["array", "string"])
    );
}

#[test]
fn a_scaled_sketch_takes_its_placed_labels_along() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let l = new_line(&mut s, [10.0, 0.0], [30.0, 0.0]);
    let cid = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [l], "label": [0.0, -5.0]}),
    )["constraint"]
        .clone();
    run(
        &mut s,
        "sketch.scale",
        json!({"entities": [l], "point": [0.0, 0.0], "factor": 2}),
    );
    let c = constraint(&mut s, &cid);
    assert_close(num(&c["value"]), 40.0, 1e-6, "scaled length");
    assert!(modify_close(&c["label"], 0.0, -10.0), "{c}");
    assert!(modify_close(&c["label_at"], 40.0, -10.0), "{c}");
}

#[test]
fn concentric_circles_take_a_radial_distance() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let outer = run(
        &mut s,
        "sketch.circle",
        json!({"center": [0, 0], "radius": 10}),
    )["entities"][0]
        .clone();
    let inner = run(
        &mut s,
        "sketch.circle",
        json!({"center": [0, 0], "radius": 6}),
    )["entities"][0]
        .clone();
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "concentric", "entities": [outer, inner]}),
    );
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "radius", "entities": [inner], "value": 6}),
    );
    let r = run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "concentric_distance", "entities": [inner, outer]}),
    );
    assert_eq!(r["kind"], "Concentric distance");
    assert_close(num(&r["value"]), 4.0, 1e-9, "measured gap");
    let gap = r["constraint"].clone();
    run(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": gap, "value": "gap=2.5"}),
    );
    let radius = |s: &mut Session, id: &Value| {
        num(&modify_entities(s)
            .into_iter()
            .find(|e| e["id"] == *id)
            .unwrap()["radius"])
    };
    assert_close(radius(&mut s, &outer), 8.5, 1e-6, "outer follows the gap");
    assert_close(radius(&mut s, &inner), 6.0, 1e-6, "inner keeps its radius");
    assert_eq!(param(&mut s, "gap")["expression"], "2.5 mm");
    // Lines have no radius.
    let l = new_line(&mut s, [0.0, 20.0], [5.0, 20.0]);
    assert!(
        execute(
            &mut s,
            "sketch.constrain",
            &json!({"kind": "concentric_distance", "entities": [inner, l]})
        )
        .is_err()
    );
}

#[test]
fn modify_values_can_define_a_parameter_inline() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let rect = run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [40, 20]}),
    );
    let lines = ids(&rect["entities"]);
    // `R=4` in the fillet radius: the parameter drives the radius.
    let depth = s.document.undo_depth();
    let r = run(
        &mut s,
        "sketch.fillet",
        json!({"entities": [lines[0], lines[1]], "radius": "R=4"}),
    );
    assert_eq!(s.document.undo_depth(), depth + 1, "one undo step");
    assert_close(num(&r["radius"]), 4.0, 1e-9, "radius");
    assert_eq!(param(&mut s, "R")["expression"], "4 mm");
    run(
        &mut s,
        "parameter.set",
        json!({"name": "R", "expression": "5 mm"}),
    );
    let arcs = modify_of_kind(&mut s, "arc");
    assert_close(num(&arcs[0]["radius"]), 5.0, 1e-3, "follows R");
    // A command that fails creates nothing.
    let err = execute(
        &mut s,
        "sketch.fillet",
        &json!({"entities": [lines[2], lines[2]], "radius": "Q=3"}),
    );
    assert!(err.is_err());
    assert!(param(&mut s, "Q").is_null(), "rolled back");
    assert!(
        execute(
            &mut s,
            "sketch.offset",
            &json!({"entities": [lines[2]], "distance": "R=2"}),
        )
        .is_err(),
        "R exists already"
    );
}

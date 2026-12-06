//! CONSTRUCT through the commands: planes, axes and points from faces,
//! edges, vertices, the origin and each other, from parameters or the
//! selection.

use super::run;
use crate::{FaceRef, Session, execute, parse_body_id};
use serde_json::{Value, json};

pub(super) fn v3(v: &Value) -> [f64; 3] {
    [0, 1, 2].map(|i| v[i].as_f64().unwrap())
}

pub(super) fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6)
}

/// A 20 × 10 × 6 box and a cylinder of radius 3 standing at (40, 0, 0).
pub(super) fn setup(s: &mut Session) -> (String, String) {
    let b = run(
        s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [20, 10, 6]}),
    );
    let c = run(
        s,
        "model.cylinder",
        json!({"base": [40.0, 0.0, 0.0], "axis": [0.0, 0.0, 1.0], "radius": 3, "height": 8}),
    );
    (
        b["feature"]["created"][0].as_str().unwrap().into(),
        c["feature"]["created"][0].as_str().unwrap().into(),
    )
}

/// The face of a body whose plane or surface contains `p` and whose
/// middle lies nearest it.
pub(super) fn face(s: &Session, body: &str, p: [f64; 3]) -> String {
    let id = parse_body_id(&json!(body)).unwrap();
    let b = s.document.body(id).unwrap();
    let pt = cad_math::Point3::new(p[0], p[1], p[2]);
    let (_, f) = b
        .faces
        .iter()
        .find(|(_, f)| f.surface.distance(pt) < 1e-6)
        .unwrap();
    format!("{body}/{}", crate::name_to_string(f.name))
}

pub(super) fn edge(s: &Session, body: &str, p: [f64; 3]) -> String {
    let b = s
        .document
        .body(parse_body_id(&json!(body)).unwrap())
        .unwrap();
    let pt = cad_math::Point3::new(p[0], p[1], p[2]);
    let (_, e) = b
        .edges
        .iter()
        .min_by(|(_, x), (_, y)| {
            let d = |e: &cad_brep::Edge| e.curve.eval(e.interval.mid()).distance(pt);
            d(x).total_cmp(&d(y))
        })
        .unwrap();
    format!("{body}/{}", crate::name_to_string(e.name))
}

pub(super) fn vertex(s: &Session, body: &str, p: [f64; 3]) -> String {
    let b = s
        .document
        .body(parse_body_id(&json!(body)).unwrap())
        .unwrap();
    let pt = cad_math::Point3::new(p[0], p[1], p[2]);
    let (_, v) = b
        .vertices
        .iter()
        .find(|(_, v)| v.point.distance(pt) < 1e-9)
        .unwrap();
    format!("{body}/{}", crate::name_to_string(v.name))
}

#[test]
fn every_construct_method_is_a_command() {
    for name in [
        "model.plane_offset",
        "model.plane_angled",
        "model.plane_tangent",
        "model.plane_midplane",
        "model.plane_perpendicular",
        "model.plane_two_edges",
        "model.plane_three_points",
        "model.plane_along_path",
        "model.axis_cylinder",
        "model.axis_perpendicular",
        "model.axis_two_planes",
        "model.axis_two_points",
        "model.axis_edge",
        "model.point_vertex",
        "model.point_two_edges",
        "model.point_three_planes",
        "model.point_center",
        "model.point_edge_plane",
        "model.point_along_path",
    ] {
        assert!(crate::find_command(name).is_some(), "{name}");
    }
}

#[test]
fn planes_from_faces_edges_vertices_and_the_selection() {
    let mut s = Session::new();
    let (b, c) = setup(&mut s);
    let left = face(&s, &b, [0.0, 5.0, 3.0]);
    let right = face(&s, &b, [20.0, 5.0, 3.0]);
    let r = run(
        &mut s,
        "model.plane_midplane",
        json!({"a": left, "b": right}),
    );
    assert_eq!(r["feature"]["name"], "Plane1", "{r}");
    let mid = r["feature"]["id"].as_u64().unwrap();
    assert!(
        (v3(&r["feature"]["plane"]["origin"])[0] - 10.0).abs() < 1e-9,
        "{r}"
    );
    // Offset to an object: through the far top corner.
    let corner = vertex(&s, &b, [20.0, 10.0, 6.0]);
    let r = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "to": corner, "distance": 1}),
    );
    assert!(
        (v3(&r["feature"]["plane"]["origin"])[2] - 7.0).abs() < 1e-9,
        "{r}"
    );
    // At angle about the box's top front edge: 90° stands upright.
    let top_front = edge(&s, &b, [10.0, 0.0, 6.0]);
    let r = run(
        &mut s,
        "model.plane_angled",
        json!({"line": top_front, "angle": 90}),
    );
    let n = v3(&r["feature"]["plane"]["normal"]);
    assert!(n[2].abs() < 1e-9 && n[1].abs() > 0.999, "{r}");
    // Tangent to the cylinder at 90° from its seam direction.
    let side = face(&s, &c, [43.0, 0.0, 4.0]);
    let r = run(
        &mut s,
        "model.plane_tangent",
        json!({"face": side, "angle": 0}),
    );
    let o = v3(&r["feature"]["plane"]["origin"]);
    assert!(
        (((o[0] - 40.0).powi(2) + o[1].powi(2)).sqrt() - 3.0).abs() < 1e-9,
        "{r}"
    );
    // Three vertices; two parallel edges.
    let points = json!([
        vertex(&s, &b, [0.0, 0.0, 0.0]),
        vertex(&s, &b, [20.0, 0.0, 0.0]),
        vertex(&s, &b, [0.0, 10.0, 6.0])
    ]);
    let r = run(
        &mut s,
        "model.plane_three_points",
        json!({ "points": points }),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let a = edge(&s, &b, [10.0, 0.0, 0.0]);
    let e2 = edge(&s, &b, [10.0, 10.0, 6.0]);
    let r = run(&mut s, "model.plane_two_edges", json!({"a": a, "b": e2}));
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    // Along a path, perpendicular to a face.
    let r = run(
        &mut s,
        "model.plane_along_path",
        json!({"path": a, "distance": 0.5}),
    );
    assert!(
        (v3(&r["feature"]["plane"]["origin"])[0] - 10.0).abs() < 1e-9,
        "{r}"
    );
    let top = face(&s, &b, [10.0, 5.0, 6.0]);
    let r = run(
        &mut s,
        "model.plane_perpendicular",
        json!({"face": top, "at": [5.0, 5.0, 6.0]}),
    );
    assert!(v3(&r["feature"]["plane"]["normal"])[2].abs() < 1e-9, "{r}");
    // From the selection: two faces make a midplane, the construction
    // plane counts as a plane input too.
    s.selection.clear();
    s.selection.features = vec![cad_doc::FeatureId(mid as u32)];
    let bid = parse_body_id(&json!(b)).unwrap();
    let bottom = face(&s, &b, [10.0, 5.0, 0.0]);
    let name = |r: &str| cad_api_name(r);
    s.selection.faces = vec![FaceRef {
        body: bid,
        name: name(&bottom),
    }];
    let r = run(&mut s, "model.axis_two_planes", json!({}));
    let ax = &r["feature"]["axis"];
    assert!(
        v3(&ax["direction"])[1].abs() > 0.999 && (v3(&ax["origin"])[0] - 10.0).abs() < 1e-9,
        "{r}"
    );
    // Errors name the missing input.
    s.selection.clear();
    let e = execute(&mut s, "model.plane_midplane", &json!({})).unwrap_err();
    assert!(e.to_string().contains("'a'"), "{e}");
}

fn cad_api_name(r: &str) -> cad_brep::TopoName {
    crate::parse_name(&json!(r.split_once('/').unwrap().1)).unwrap()
}

#[test]
fn axes_points_and_editing() {
    let mut s = Session::new();
    let (b, c) = setup(&mut s);
    let side = face(&s, &c, [43.0, 0.0, 4.0]);
    let r = run(&mut s, "model.axis_cylinder", json!({"face": side}));
    assert_eq!(r["feature"]["name"], "Axis1");
    let ax = &r["feature"]["axis"];
    assert!(
        near(v3(&ax["direction"]).map(f64::abs), [0.0, 0.0, 1.0]),
        "{r}"
    );
    let far = vertex(&s, &b, [20.0, 10.0, 6.0]);
    let r = run(
        &mut s,
        "model.axis_two_points",
        json!({"a": "origin", "b": far}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let e = edge(&s, &b, [20.0, 5.0, 6.0]);
    let r = run(&mut s, "model.axis_edge", json!({ "edge": e }));
    assert!(
        v3(&r["feature"]["axis"]["direction"])[1].abs() > 0.999,
        "{r}"
    );
    let r = run(
        &mut s,
        "model.axis_perpendicular",
        json!({"face": "XY", "at": [3.0, 4.0, 9.0]}),
    );
    assert!(
        near(v3(&r["feature"]["axis"]["direction"]), [0.0, 0.0, 1.0]),
        "{r}"
    );
    let o = v3(&r["feature"]["axis"]["origin"]);
    assert!(
        (o[0] - 3.0).abs() < 1e-9 && (o[1] - 4.0).abs() < 1e-9,
        "{r}"
    );
    // Points.
    let r = run(
        &mut s,
        "model.point_three_planes",
        json!({"planes": ["XY", "YZ", "ZX"]}),
    );
    assert_eq!(r["feature"]["name"], "Point1");
    assert!(near(v3(&r["feature"]["point"]), [0.0; 3]), "{r}");
    let rim = edge(&s, &c, [37.0, 0.0, 8.0]);
    let r = run(&mut s, "model.point_center", json!({"entity": rim}));
    assert!(near(v3(&r["feature"]["point"]), [40.0, 0.0, 8.0]), "{r}");
    let top = face(&s, &b, [10.0, 5.0, 6.0]);
    let r = run(
        &mut s,
        "model.point_edge_plane",
        json!({"edge": "Z", "plane": top}),
    );
    assert!(near(v3(&r["feature"]["point"]), [0.0, 0.0, 6.0]), "{r}");
    let (e1, e2) = (
        edge(&s, &b, [10.0, 0.0, 6.0]),
        edge(&s, &b, [20.0, 0.0, 3.0]),
    );
    let r = run(&mut s, "model.point_two_edges", json!({"a": e1, "b": e2}));
    assert!(near(v3(&r["feature"]["point"]), [20.0, 0.0, 6.0]), "{r}");
    let bottom_front = edge(&s, &b, [10.0, 0.0, 0.0]);
    let r = run(
        &mut s,
        "model.point_along_path",
        json!({"path": bottom_front, "distance": 5, "type": "physical"}),
    );
    let p = v3(&r["feature"]["point"]);
    assert!(
        (p[0] - 5.0).abs() < 1e-9 || (p[0] - 15.0).abs() < 1e-9,
        "{r}"
    );
    let along = r["feature"]["id"].clone();
    let v = vertex(&s, &b, [20.0, 10.0, 0.0]);
    let r = run(&mut s, "model.point_vertex", json!({ "point": v }));
    assert!(near(v3(&r["feature"]["point"]), [20.0, 10.0, 0.0]), "{r}");
    // A construction point is an input of a later feature, and editing it
    // regenerates the dependants.
    let r = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "YZ", "to": along.clone()}),
    );
    let plane = r["feature"]["id"].clone();
    run(
        &mut s,
        "feature.edit",
        json!({"id": along, "changes": {"distance": 0.5, "type": "proportional"}}),
    );
    let info = run(&mut s, "feature.get", json!({ "id": plane }));
    assert!(
        (v3(&info["plane"]["origin"])[0] - 10.0).abs() < 1e-9,
        "{info}"
    );
}

#[test]
fn a_ucs_is_a_plane_to_sketch_on() {
    let mut s = Session::new();
    let (b, _) = setup(&mut s);
    let corner = vertex(&s, &b, [20.0, 10.0, 6.0]);
    let r = run(
        &mut s,
        "model.ucs",
        json!({"origin": corner, "z_axis": "X", "angles": [0, 0, 90], "offsets": [1, 0, 0]}),
    );
    assert_eq!(r["feature"]["name"], "UCS1", "{r}");
    let id = r["feature"]["id"].clone();
    let p = &r["feature"]["plane"];
    assert!(near(v3(&p["normal"]), [1.0, 0.0, 0.0]), "{r}");
    // A sketch on it, and an edit of an angle.
    run(&mut s, "sketch.create", json!({ "plane": id }));
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"y_angle": 90}}),
    );
    let info = run(&mut s, "feature.get", json!({ "id": id }));
    assert_eq!(info["status"], "ok", "{info}");
}

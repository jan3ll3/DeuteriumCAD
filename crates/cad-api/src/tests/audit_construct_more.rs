//! More CONSTRUCT audit: no bodies at all, a torus and wrong kinds of
//! face, and editing, suppressing and reordering construction features.

use super::construct::{face, setup, v3, vertex};
use super::run;
use crate::{Session, execute, parse_body_id};
use cad_geom::Surface;
use cad_math::DVec3;
use serde_json::{Value, json};

fn plane(r: &Value) -> (DVec3, DVec3) {
    let p = &r["feature"]["plane"];
    assert!(p.is_object(), "no plane in {r}");
    let d = |v: &Value| {
        let a = v3(v);
        DVec3::new(a[0], a[1], a[2])
    };
    (d(&p["origin"]), d(&p["normal"]))
}

fn axis(r: &Value) -> (DVec3, DVec3) {
    let a = &r["feature"]["axis"];
    assert!(a.is_object(), "no axis in {r}");
    let d = |v: &Value| {
        let a = v3(v);
        DVec3::new(a[0], a[1], a[2])
    };
    (d(&a["origin"]), d(&a["direction"]))
}

fn point(r: &Value) -> DVec3 {
    let a = v3(&r["feature"]["point"]);
    DVec3::new(a[0], a[1], a[2])
}

fn off(r: &Value, p: DVec3) -> f64 {
    let (o, n) = plane(r);
    n.dot(p - o)
}

fn face_where(s: &Session, body: &str, pick: impl Fn(&Surface) -> bool) -> String {
    let id = parse_body_id(&json!(body)).unwrap();
    let b = s.document.body(id).unwrap();
    let (_, f) = b.faces.iter().find(|(_, f)| pick(&f.surface)).unwrap();
    format!("{body}/{}", crate::name_to_string(f.name))
}

/// Construction needs no body: the origin, literal points and each other.
#[test]
fn construction_works_on_an_empty_document() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "ZX", "distance": 5}),
    );
    assert!(off(&r, DVec3::new(0.0, 5.0, 0.0)).abs() < 1e-9, "{r}");
    let r = run(
        &mut s,
        "model.plane_angled",
        json!({"line": "X", "angle": 90}),
    );
    assert!(plane(&r).1.dot(DVec3::X).abs() < 1e-9, "{r}");
    let r = run(
        &mut s,
        "model.plane_three_points",
        json!({"points": [[0, 0, 0], [1, 0, 0], [0, 0, 1]]}),
    );
    assert!(plane(&r).1.dot(DVec3::Y).abs() > 0.999999, "{r}");
    let r = run(
        &mut s,
        "model.plane_midplane",
        json!({"a": "XY", "b": "YZ"}),
    );
    assert!(off(&r, DVec3::ZERO).abs() < 1e-9, "{r}");
    let r = run(
        &mut s,
        "model.plane_along_path",
        json!({"path": "Z", "distance": 4}),
    );
    assert!((plane(&r).0.z - 4.0).abs() < 1e-9, "{r}");
    let r = run(&mut s, "model.plane_two_edges", json!({"a": "X", "b": "Y"}));
    assert!(plane(&r).1.dot(DVec3::Z).abs() > 0.999999, "{r}");
    let r = run(
        &mut s,
        "model.axis_two_planes",
        json!({"a": "XY", "b": "YZ"}),
    );
    assert!(axis(&r).1.dot(DVec3::Y).abs() > 0.999999, "{r}");
    let r = run(&mut s, "model.axis_edge", json!({"edge": "Z"}));
    assert!(axis(&r).1.dot(DVec3::Z).abs() > 0.999999, "{r}");
    let r = run(
        &mut s,
        "model.axis_perpendicular",
        json!({"face": "YZ", "at": [3, 4, 5]}),
    );
    let (o, d) = axis(&r);
    assert!(
        d.dot(DVec3::X).abs() > 0.999999 && (o.y - 4.0).abs() < 1e-9,
        "{r}"
    );
    let r = run(
        &mut s,
        "model.point_edge_plane",
        json!({"edge": "X", "plane": "YZ"}),
    );
    assert!(point(&r).length() < 1e-9, "{r}");
    let r = run(&mut s, "model.point_two_edges", json!({"a": "X", "b": "Y"}));
    assert!(point(&r).length() < 1e-9, "{r}");
    let r = run(
        &mut s,
        "model.point_along_path",
        json!({"path": "Y", "distance": 3}),
    );
    assert!(
        (point(&r) - DVec3::new(0.0, 3.0, 0.0)).length() < 1e-9,
        "{r}"
    );
    let r = run(&mut s, "model.ucs", json!({"origin": [1, 1, 1]}));
    assert_eq!(r["feature"]["status"], "ok");
    // A body that is not there is refused with a reason.
    let e = execute(&mut s, "model.plane_offset", &json!({"base": "1:1/1:1"})).unwrap_err();
    assert!(!e.to_string().is_empty());
    // Every one of them is one undo step.
    let n = s.document.features().len();
    for _ in 0..n {
        run(&mut s, "document.undo", json!({}));
    }
    assert_eq!(s.document.features().len(), 0);
}

/// A torus has an axis, a centre and tangent planes; wrong kinds of face
/// are refused by every method that needs a particular surface.
#[test]
fn a_torus_and_the_wrong_kind_of_face() {
    let mut s = Session::new();
    let (b, c) = setup(&mut s);
    let sp = run(
        &mut s,
        "model.sphere",
        json!({"center": [70.0, 0.0, 0.0], "radius": 5}),
    );
    let sp = sp["feature"]["created"][0].as_str().unwrap().to_string();
    let t = run(
        &mut s,
        "model.torus",
        json!({"center": [0, 40, 0], "axis": [0, 0, 1], "major": 15, "minor": 4}),
    );
    let t = t["feature"]["created"][0].as_str().unwrap().to_string();
    let ring = face_where(&s, &t, |sf| matches!(sf, Surface::Torus(_)));
    let r = run(&mut s, "model.axis_cylinder", json!({"face": ring}));
    let (o, d) = axis(&r);
    assert!(
        d.dot(DVec3::Z).abs() > 0.999999 && (o.x.powi(2) + (o.y - 40.0).powi(2)).sqrt() < 1e-9,
        "{r}"
    );
    let r = run(&mut s, "model.point_center", json!({"entity": ring}));
    assert!(
        (point(&r) - DVec3::new(0.0, 40.0, 0.0)).length() < 1e-9,
        "{r}"
    );
    // Tangent to the torus: the tube radius (4) from the tube's core circle
    // at the touching point, square to the plane's normal.
    let r = run(
        &mut s,
        "model.plane_tangent",
        json!({"face": ring, "angle": 0}),
    );
    let (o, n) = plane(&r);
    let radial = DVec3::new(o.x, o.y - 40.0, 0.0).normalize();
    let core = radial * 15.0 + DVec3::new(0.0, 40.0, 0.0);
    // The core point under the touching point (same azimuth, tube centre).
    let tube = DVec3::new(core.x, core.y, 0.0);
    assert!(((o - tube).length() - 4.0).abs() < 1e-3, "{r}");
    assert!((o - tube).normalize().dot(n).abs() > 1.0 - 1e-5, "{r}");
    // Wrong kinds.
    let flat = face(&s, &b, [10.0, 5.0, 6.0]);
    let side = face_where(&s, &c, |sf| matches!(sf, Surface::Cylinder(_)));
    let ball = face_where(&s, &sp, |sf| matches!(sf, Surface::Sphere(_)));
    for (cmd, args) in [
        ("model.plane_offset", json!({"base": side})),
        ("model.plane_midplane", json!({"a": flat, "b": side})),
        ("model.plane_midplane", json!({"a": ring, "b": flat})),
        ("model.plane_along_path", json!({"path": flat})),
        ("model.point_center", json!({"entity": flat})),
        ("model.axis_two_planes", json!({"a": flat, "b": ball})),
        (
            "model.point_edge_plane",
            json!({"edge": flat, "plane": "XY"}),
        ),
        ("model.plane_two_edges", json!({"a": ring, "b": flat})),
    ] {
        let before = s.document.features().len();
        let e = execute(&mut s, cmd, &args);
        assert!(e.is_err(), "{cmd} {args} should be refused: {e:?}");
        while s.document.features().len() > before {
            run(&mut s, "document.undo", json!({}));
        }
    }
}

/// Editing a construction feature later changes what depends on it;
/// suppressing it breaks its dependants visibly.
#[test]
fn editing_suppressing_and_reordering_construction() {
    let mut s = Session::new();
    let (b, _) = setup(&mut s);
    let p1 = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 5}),
    );
    let id1 = p1["feature"]["id"].as_u64().unwrap();
    let p2 = run(
        &mut s,
        "model.plane_offset",
        json!({"base": id1, "distance": 3}),
    );
    let id2 = p2["feature"]["id"].as_u64().unwrap();
    assert!(
        (v3(&p2["feature"]["plane"]["origin"])[2] - 8.0).abs() < 1e-9,
        "{p2}"
    );
    // Edit the base's distance: the dependant follows.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id1, "changes": {"distance": "10 mm"}}),
    );
    let g = run(&mut s, "feature.get", json!({"id": id2}));
    assert!((v3(&g["plane"]["origin"])[2] - 13.0).abs() < 1e-9, "{g}");
    // Re-base the first plane on another origin plane.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id1, "changes": {"base": "YZ"}}),
    );
    let g = run(&mut s, "feature.get", json!({"id": id2}));
    assert!((v3(&g["plane"]["origin"])[0] - 13.0).abs() < 1e-9, "{g}");
    // Suppress the first: the second cannot be built.
    run(
        &mut s,
        "feature.suppress",
        json!({"id": id1, "suppressed": true}),
    );
    let g = run(&mut s, "feature.get", json!({"id": id2}));
    assert_ne!(g["status"], "ok", "a plane on a suppressed plane: {g}");
    run(
        &mut s,
        "feature.suppress",
        json!({"id": id1, "suppressed": false}),
    );
    let g = run(&mut s, "feature.get", json!({"id": id2}));
    assert_eq!(g["status"], "ok", "{g}");
    // Edit the inputs of a midplane.
    let (left, right, top) = (
        face(&s, &b, [0.0, 5.0, 3.0]),
        face(&s, &b, [20.0, 5.0, 3.0]),
        face(&s, &b, [10.0, 5.0, 6.0]),
    );
    let m = run(
        &mut s,
        "model.plane_midplane",
        json!({"a": left, "b": right}),
    );
    let mid = m["feature"]["id"].as_u64().unwrap();
    let bottom = face(&s, &b, [10.0, 5.0, 0.0]);
    run(
        &mut s,
        "feature.edit",
        json!({"id": mid, "changes": {"a": bottom, "b": top}}),
    );
    let g = run(&mut s, "feature.get", json!({"id": mid}));
    assert!((v3(&g["plane"]["origin"])[2] - 3.0).abs() < 1e-6, "{g}");
    // A bad edit is refused and changes nothing.
    let before = run(&mut s, "feature.get", json!({"id": mid}));
    let e = execute(
        &mut s,
        "feature.edit",
        &json!({"id": mid, "changes": {"a": null}}),
    );
    let after = run(&mut s, "feature.get", json!({"id": mid}));
    assert_eq!(before["plane"], after["plane"], "{e:?}");
    // The inputs of a construction feature are references, not typed
    // lengths: a vertex given as text moves the point (the unit conversion of
    // `feature.edit` must leave it alone).
    let v1 = vertex(&s, &b, [0.0, 0.0, 0.0]);
    let v2 = vertex(&s, &b, [20.0, 10.0, 6.0]);
    let pt = run(&mut s, "model.point_vertex", json!({"point": v1}));
    let pid = pt["feature"]["id"].as_u64().unwrap();
    run(
        &mut s,
        "feature.edit",
        json!({"id": pid, "changes": {"point": v2}}),
    );
    let g = run(&mut s, "feature.get", json!({"id": pid}));
    assert!((v3(&g["point"])[0] - 20.0).abs() < 1e-9, "{g}");
    // Moving a dependant before what it reads is refused or shows an
    // error, never a wrong plane.
    let moved = execute(&mut s, "feature.move", &json!({"id": id2, "to": 0}));
    let g = run(&mut s, "feature.get", json!({"id": id2}));
    assert!(moved.is_err() || g["status"] != "ok", "{moved:?} {g}");
}

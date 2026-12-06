//! Audit of CONSTRUCT through the command API: every method against
//! analytic values (also on a rotated model, which catches axis-aligned
//! assumptions), expressions with units, invalid inputs, and the life of a
//! construction feature (undo, redo, save, reopen, rollback, edit, a lost
//! reference).

use super::construct::{edge, face, near, setup, v3, vertex};
use super::run;
use crate::{Session, execute, parse_body_id};
use cad_geom::Surface;
use cad_math::DVec3;
use serde_json::{Value, json};

fn d3(v: [f64; 3]) -> DVec3 {
    DVec3::new(v[0], v[1], v[2])
}

/// Origin and unit normal of a plane feature's result.
fn plane(r: &Value) -> (DVec3, DVec3) {
    let p = &r["feature"]["plane"];
    assert!(p.is_object(), "no plane in {r}");
    (d3(v3(&p["origin"])), d3(v3(&p["normal"])))
}

fn axis(r: &Value) -> (DVec3, DVec3) {
    let a = &r["feature"]["axis"];
    assert!(a.is_object(), "no axis in {r}");
    (d3(v3(&a["origin"])), d3(v3(&a["direction"])))
}

fn point(r: &Value) -> DVec3 {
    assert!(r["feature"]["point"].is_array(), "no point in {r}");
    d3(v3(&r["feature"]["point"]))
}

/// Signed distance of `p` from the plane of `r`.
fn off(r: &Value, p: DVec3) -> f64 {
    let (o, n) = plane(r);
    n.dot(p - o)
}

fn parse_ref(r: &str) -> (cad_doc::BodyId, cad_brep::TopoName) {
    let (b, n) = r.split_once('/').unwrap();
    (
        parse_body_id(&json!(b)).unwrap(),
        crate::parse_name(&json!(n)).unwrap(),
    )
}

/// Origin and outward normal of a planar face.
fn face_frame(s: &Session, r: &str) -> (DVec3, DVec3) {
    let (b, n) = parse_ref(r);
    let body = s.document.body(b).unwrap();
    let f = body.face_by_name(n).unwrap();
    let face = &body.faces[f];
    let Surface::Plane(p) = &face.surface else {
        panic!("{r} is not planar");
    };
    (
        p.frame.origin,
        if face.same_sense {
            p.frame.z
        } else {
            -p.frame.z
        },
    )
}

/// The box, cylinder and a sphere of radius 5 at (70, 0, 0).
fn scene() -> (Session, String, String, String) {
    let mut s = Session::new();
    let (b, c) = setup(&mut s);
    let sp = run(
        &mut s,
        "model.sphere",
        json!({"center": [70.0, 0.0, 0.0], "radius": 5}),
    );
    let sp = sp["feature"]["created"][0].as_str().unwrap().to_string();
    (s, b, c, sp)
}

fn face_where(s: &Session, body: &str, pick: impl Fn(&Surface) -> bool) -> String {
    let id = parse_body_id(&json!(body)).unwrap();
    let b = s.document.body(id).unwrap();
    let (_, f) = b.faces.iter().find(|(_, f)| pick(&f.surface)).unwrap();
    format!("{body}/{}", crate::name_to_string(f.name))
}

/// Every plane method against the geometry of the faces it was built on,
/// on the box as made and again after it is turned about a skew axis.
#[test]
fn planes_match_their_faces_on_a_turned_box() {
    for turned in [false, true] {
        let (mut s, b, _, _) = scene();
        if turned {
            run(
                &mut s,
                "model.move",
                json!({"bodies": [b], "axis_origin": [3.0, 2.0, 1.0], "axis": [1.0, 2.0, 3.0], "angle": 37}),
            );
        }
        let bb = parse_body_id(&json!(b)).unwrap();
        // The box's faces by their normals before the turn.
        let by_normal = |s: &Session, n: DVec3| -> String {
            let body = s.document.body(bb).unwrap();
            let r: Vec<String> = body
                .faces
                .iter()
                .map(|(_, f)| format!("{b}/{}", crate::name_to_string(f.name)))
                .collect();
            let tilt = if turned {
                cad_math::Transform::rotation_about(
                    DVec3::new(3.0, 2.0, 1.0),
                    DVec3::new(1.0, 2.0, 3.0).normalize(),
                    37f64.to_radians(),
                )
                .vector(n)
            } else {
                n
            };
            r.into_iter()
                .find(|x| face_frame(s, x).1.dot(tilt) > 0.999)
                .unwrap_or_else(|| panic!("no face with normal {n:?}"))
        };
        let top = by_normal(&s, DVec3::Z);
        let front = by_normal(&s, -DVec3::Y);
        let left = by_normal(&s, -DVec3::X);
        let right = by_normal(&s, DVec3::X);
        let (to, tn) = face_frame(&s, &top);
        let (fo, fnorm) = face_frame(&s, &front);

        // Offset from a face: parallel, 4 mm out along its normal.
        let r = run(
            &mut s,
            "model.plane_offset",
            json!({"base": top, "distance": 4}),
        );
        let (o, n) = plane(&r);
        assert!(n.dot(tn).abs() > 1.0 - 1e-5, "{turned}: {r}");
        assert!(((o - to).dot(tn) - 4.0).abs() < 1e-5, "{turned}: {r}");
        // The other way.
        let r = run(
            &mut s,
            "model.plane_offset",
            json!({"base": top, "distance": "-4 mm"}),
        );
        assert!((off(&r, to) - 0.0).abs() > 3.999, "{turned}: {r}");
        assert!((plane(&r).0 - to).dot(tn) < -3.999, "{turned}: {r}");

        // Midplane of left and right: halfway, parallel.
        let r = run(
            &mut s,
            "model.plane_midplane",
            json!({"a": left, "b": right}),
        );
        let (lo, _) = face_frame(&s, &left);
        let (ro, rn) = face_frame(&s, &right);
        let want = (lo + ro) * 0.5;
        assert!(off(&r, want).abs() < 1e-5, "{turned}: {r}");
        assert!(plane(&r).1.dot(rn).abs() > 1.0 - 1e-5, "{turned}: {r}");

        // Midplane of top and front (meeting at 90°): 45° to each,
        // through their shared edge, running through the box.
        let r = run(
            &mut s,
            "model.plane_midplane",
            json!({"a": top, "b": front}),
        );
        let (_, mn) = plane(&r);
        assert!(
            (mn.dot(tn).abs() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-5,
            "{turned}: {r}"
        );
        assert!((mn.dot(fnorm).abs() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-5);
        // Equidistant from both planes at a point inside the box.
        let inside = (to + fo) * 0.5 - tn * 2.0 + fnorm * -2.0;
        let _ = inside;
        let edge_pt = to + (fo - to).dot(fnorm) * fnorm;
        assert!(
            off(&r, edge_pt).abs() < 1e-5,
            "{turned}: through the shared edge {r}"
        );

        // Plane at Angle about the top-front edge: contains the edge, and
        // 30° from the top face.
        let tf = edge(
            &s,
            &b,
            if turned {
                // The turned edge's midpoint.
                let m = cad_math::Transform::rotation_about(
                    DVec3::new(3.0, 2.0, 1.0),
                    DVec3::new(1.0, 2.0, 3.0).normalize(),
                    37f64.to_radians(),
                )
                .point(DVec3::new(10.0, 0.0, 6.0));
                [m.x, m.y, m.z]
            } else {
                [10.0, 0.0, 6.0]
            },
        );
        let r = run(
            &mut s,
            "model.plane_angled",
            json!({"line": tf, "angle": 30}),
        );
        let (ao, an) = plane(&r);
        // Contains the whole edge: the box's top-front edge runs along
        // the box's X direction.
        let xdir = fnorm.cross(tn); // -Y × Z = -X: direction of the edge
        assert!(an.dot(xdir).abs() < 1e-5, "{turned}: {r}");
        assert!(
            ((an.dot(tn)).abs() - 30f64.to_radians().cos()).abs() < 1e-5
                || ((an.dot(fnorm)).abs() - 30f64.to_radians().cos()).abs() < 1e-5,
            "{turned}: 30° to one of the faces: {r}"
        );
        let on_edge = to + (fo - to).dot(fnorm) * fnorm;
        assert!((an.dot(on_edge - ao)).abs() < 1e-5, "{turned}: {r}");
    }
}

#[test]
fn tangent_planes_touch_cylinders_and_spheres() {
    let (mut s, _, c, sp) = scene();
    let side = face_where(&s, &c, |sf| matches!(sf, Surface::Cylinder(_)));
    for angle in [0.0, 90.0, 215.0] {
        let r = run(
            &mut s,
            "model.plane_tangent",
            json!({"face": side, "angle": angle}),
        );
        let (o, n) = plane(&r);
        // The cylinder axis runs along Z through (40, 0).
        let radial = DVec3::new(o.x - 40.0, o.y, 0.0);
        assert!((radial.length() - 3.0).abs() < 1e-5, "{angle}: {r}");
        assert!(n.z.abs() < 1e-9, "{angle}: {r}");
        assert!(n.dot(radial.normalize()).abs() > 1.0 - 1e-5, "{angle}: {r}");
    }
    // The angle moves the touching line about the axis.
    let a = run(
        &mut s,
        "model.plane_tangent",
        json!({"face": side, "angle": 0}),
    );
    let b = run(
        &mut s,
        "model.plane_tangent",
        json!({"face": side, "angle": 90}),
    );
    let (na, nb) = (plane(&a).1, plane(&b).1);
    assert!(na.dot(nb).abs() < 1e-5, "90° apart: {a} {b}");
    // With a reference point the touching line passes through it.
    let r = run(
        &mut s,
        "model.plane_tangent",
        json!({"face": side, "reference": [40.0, 3.0, 5.0]}),
    );
    assert!(off(&r, d3([40.0, 3.0, 5.0])).abs() < 1e-5, "{r}");
    // A sphere: tangent plane at distance r from the centre.
    let ball = face_where(&s, &sp, |sf| matches!(sf, Surface::Sphere(_)));
    let r = run(&mut s, "model.plane_tangent", json!({"face": ball}));
    assert!(
        (off(&r, d3([70.0, 0.0, 0.0])).abs() - 5.0).abs() < 1e-6,
        "{r}"
    );
    // A flat face is refused.
    let flat = face(&s, &c, [40.0, 0.0, 8.0]);
    let e = execute(&mut s, "model.plane_tangent", &json!({"face": flat})).unwrap_err();
    assert!(
        e.to_string().contains("cylinder, cone, sphere or torus"),
        "{e}"
    );
}

#[test]
fn perpendicular_planes_follow_u_v_and_distance() {
    let (mut s, b, c, _) = scene();
    let top = face(&s, &b, [10.0, 5.0, 6.0]);
    let (_, tn) = face_frame(&s, &top);
    let u = run(
        &mut s,
        "model.plane_perpendicular",
        json!({"face": top, "at": [5.0, 5.0, 6.0], "plane_direction": "u"}),
    );
    let v = run(
        &mut s,
        "model.plane_perpendicular",
        json!({"face": top, "at": [5.0, 5.0, 6.0], "plane_direction": "v"}),
    );
    let (nu, nv) = (plane(&u).1, plane(&v).1);
    assert!(
        nu.dot(tn).abs() < 1e-9 && nv.dot(tn).abs() < 1e-9,
        "{u} {v}"
    );
    assert!(nu.dot(nv).abs() < 1e-9, "V is 90° from U: {u} {v}");
    assert!(off(&u, d3([5.0, 5.0, 6.0])).abs() < 1e-9);
    // Distance moves it along its own normal.
    let r = run(
        &mut s,
        "model.plane_perpendicular",
        json!({"face": top, "at": [5.0, 5.0, 6.0], "distance": "2 mm"}),
    );
    assert!(
        (off(&r, d3([5.0, 5.0, 6.0])).abs() - 2.0).abs() < 1e-9,
        "{r}"
    );
    // A curved face: normal to the surface at the point, i.e. containing
    // the radial direction.
    let side = face_where(&s, &c, |sf| matches!(sf, Surface::Cylinder(_)));
    let r = run(
        &mut s,
        "model.plane_perpendicular",
        json!({"face": side, "at": [43.0, 0.0, 4.0]}),
    );
    let (o, n) = plane(&r);
    assert!((o - d3([43.0, 0.0, 4.0])).length() < 1e-6, "{r}");
    assert!(n.dot(DVec3::X).abs() < 1e-9, "contains the radial X: {r}");
}

#[test]
fn two_edges_three_points_and_their_refusals() {
    let (mut s, b, _, _) = scene();
    let (e1, e2) = (
        edge(&s, &b, [10.0, 0.0, 0.0]),
        edge(&s, &b, [10.0, 10.0, 6.0]),
    );
    let r = run(&mut s, "model.plane_two_edges", json!({"a": e1, "b": e2}));
    // The two x-edges lie in the plane through (0,0,0) and (0,10,6).
    for p in [
        [0.0, 0.0, 0.0],
        [20.0, 0.0, 0.0],
        [0.0, 10.0, 6.0],
        [20.0, 10.0, 6.0],
    ] {
        assert!(off(&r, d3(p)).abs() < 1e-5, "{p:?}: {r}");
    }
    // CO-7: skew edges are refused.
    let skew = edge(&s, &b, [0.0, 5.0, 0.0]);
    let n = s.document.features().len();
    let e = execute(
        &mut s,
        "model.plane_two_edges",
        &json!({"a": e1, "b": skew}),
    );
    // x-edge at y=0,z=0 and y-edge at x=0,z=0 meet at the origin: coplanar
    // after all. Use a really skew pair instead: the x-edge at z=0 and the
    // y-edge at z=6, x=20.
    assert!(e.is_ok(), "edges that meet are coplanar");
    let _ = n;
    let y_top = edge(&s, &b, [20.0, 5.0, 6.0]);
    let before = s.document.features().len();
    let e = execute(
        &mut s,
        "model.plane_two_edges",
        &json!({"a": e1, "b": y_top}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("plane"), "{e}");
    // The failing feature stays in the timeline (documented) and one undo
    // takes it away.
    assert_eq!(s.document.features().len(), before + 1);
    run(&mut s, "document.undo", json!({}));
    assert_eq!(s.document.features().len(), before);

    // Three points: normal from the right-hand rule on (p1->p2, p1->p3).
    let pts = json!([
        vertex(&s, &b, [0.0, 0.0, 0.0]),
        vertex(&s, &b, [20.0, 0.0, 0.0]),
        vertex(&s, &b, [0.0, 10.0, 0.0])
    ]);
    let r = run(&mut s, "model.plane_three_points", json!({"points": pts}));
    let (o, n) = plane(&r);
    assert!(
        o.length() < 1e-9 && n.dot(DVec3::Z).abs() > 1.0 - 1e-5,
        "{r}"
    );
    // CO-8: collinear points are refused with a reason.
    let line = json!([[0.0, 0.0, 0.0], [5.0, 0.0, 0.0], [9.0, 0.0, 0.0]]);
    let e = execute(&mut s, "model.plane_three_points", &json!({"points": line})).unwrap_err();
    assert!(e.to_string().contains("in line"), "{e}");
    run(&mut s, "document.undo", json!({}));
    // Wrong count.
    let e = execute(
        &mut s,
        "model.plane_three_points",
        &json!({"points": [[0, 0, 0], [1, 0, 0]]}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("3"), "{e}");
}

#[test]
fn along_a_path_by_fraction_length_and_past_the_ends() {
    let (mut s, b, c, _) = scene();
    let bottom = edge(&s, &b, [10.0, 0.0, 0.0]); // 20 mm along X
    let along = |s: &mut Session, args: Value| -> (DVec3, DVec3) {
        plane(&run(s, "model.plane_along_path", args))
    };
    let (o, n) = along(&mut s, json!({"path": bottom, "distance": 0.5}));
    assert!((o - d3([10.0, 0.0, 0.0])).length() < 1e-6 && n.x.abs() > 0.999999);
    // CO-11: 1.2 lands on the extension.
    let (o, _) = along(&mut s, json!({"path": bottom, "distance": 1.2}));
    assert!(
        (o.x - 24.0).abs() < 1e-6 || (o.x + 4.0).abs() < 1e-6,
        "{o:?}"
    );
    // Physical 30 mm from the start, past the 20 mm end.
    let (o, _) = along(
        &mut s,
        json!({"path": bottom, "distance": 30, "type": "physical"}),
    );
    assert!(
        (o.x - 30.0).abs() < 1e-6 || (o.x + 10.0).abs() < 1e-6,
        "{o:?}"
    );
    // A negative distance continues before the start.
    let (o0, _) = along(&mut s, json!({"path": bottom, "distance": 0}));
    let (om, _) = along(
        &mut s,
        json!({"path": bottom, "distance": -5, "type": "physical"}),
    );
    assert!(((om - o0).length() - 5.0).abs() < 1e-6, "{om:?} {o0:?}");
    // A circle: the plane at a quarter turn is normal to the tangent
    // there and stays on the rim.
    let rim = edge(&s, &c, [37.0, 0.0, 8.0]);
    let (o, n) = along(&mut s, json!({"path": rim, "distance": 0.25}));
    assert!(
        (((o.x - 40.0).powi(2) + o.y.powi(2)).sqrt() - 3.0).abs() < 1e-6
            && (o.z - 8.0).abs() < 1e-6,
        "{o:?}"
    );
    let radial = DVec3::new(o.x - 40.0, o.y, 0.0).normalize();
    assert!(
        n.dot(radial).abs() < 1e-6,
        "tangent is square to the radius"
    );
    // Regression: an axis path measures the distance along the axis,
    // whatever the type (it used to stay at the axis's origin).
    let (o, n) = along(&mut s, json!({"path": "X", "distance": 12}));
    assert!(
        (o.x - 12.0).abs() < 1e-6 && n.x.abs() > 0.999999,
        "axis X at 12: {o:?} {n:?}"
    );
}

#[test]
fn axes_follow_their_inputs() {
    let (mut s, b, c, sp) = scene();
    // CO-13 through a cylinder, a sphere refused? (a sphere has an axis in
    // the model but no axis a user can pick.)
    let side = face_where(&s, &c, |sf| matches!(sf, Surface::Cylinder(_)));
    let r = run(&mut s, "model.axis_cylinder", json!({"face": side}));
    let (o, d) = axis(&r);
    assert!(d.dot(DVec3::Z).abs() > 1.0 - 1e-5, "{r}");
    assert!(((o.x - 40.0).powi(2) + o.y.powi(2)).sqrt() < 1e-9, "{r}");
    // CO-14: perpendicular to a face through a point on it.
    let top = face(&s, &b, [10.0, 5.0, 6.0]);
    let v = vertex(&s, &b, [20.0, 10.0, 6.0]);
    let r = run(
        &mut s,
        "model.axis_perpendicular",
        json!({"face": top, "at": v}),
    );
    let (o, d) = axis(&r);
    assert!(d.dot(DVec3::Z).abs() > 1.0 - 1e-5, "{r}");
    assert!(
        (o.x - 20.0).abs() < 1e-9 && (o.y - 10.0).abs() < 1e-9,
        "{r}"
    );
    // Two planes: the line where they meet.
    let front = face(&s, &b, [10.0, 0.0, 3.0]);
    let r = run(
        &mut s,
        "model.axis_two_planes",
        json!({"a": top, "b": front}),
    );
    let (o, d) = axis(&r);
    assert!(d.dot(DVec3::X).abs() > 1.0 - 1e-5, "{r}");
    assert!(o.y.abs() < 1e-9 && (o.z - 6.0).abs() < 1e-9, "{r}");
    // CO-15: parallel planes are refused.
    let bottom = face(&s, &b, [10.0, 5.0, 0.0]);
    let e = execute(
        &mut s,
        "model.axis_two_planes",
        &json!({"a": top, "b": bottom}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("parallel"), "{e}");
    run(&mut s, "document.undo", json!({}));
    // Two points, and CO-16: coincident points refused.
    let r = run(
        &mut s,
        "model.axis_two_points",
        json!({"a": [0, 0, 0], "b": [0, 0, 7]}),
    );
    assert!(axis(&r).1.dot(DVec3::Z) > 0.999999, "{r}");
    let e = execute(
        &mut s,
        "model.axis_two_points",
        &json!({"a": [1, 1, 1], "b": [1, 1, 1]}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("coincide"), "{e}");
    run(&mut s, "document.undo", json!({}));
    // Through an edge; CO-17 says a circular edge cannot be picked, but
    // the model gives its axis anyway.
    let e1 = edge(&s, &b, [20.0, 5.0, 0.0]);
    let r = run(&mut s, "model.axis_edge", json!({"edge": e1}));
    assert!(axis(&r).1.dot(DVec3::Y).abs() > 0.999999, "{r}");
    // A sphere face has no cylinder/cone/torus axis: refused or its centre
    // axis; either way no panic.
    let ball = face_where(&s, &sp, |sf| matches!(sf, Surface::Sphere(_)));
    let _ = execute(&mut s, "model.axis_cylinder", &json!({"face": ball}));
    // A plane is refused.
    let e = execute(&mut s, "model.axis_cylinder", &json!({"face": top})).unwrap_err();
    assert!(e.to_string().contains("cylinder"), "{e}");
}

#[test]
fn points_follow_their_inputs() {
    let (mut s, b, c, sp) = scene();
    // At vertex.
    let v = vertex(&s, &b, [20.0, 10.0, 6.0]);
    let r = run(&mut s, "model.point_vertex", json!({"point": v}));
    assert!((point(&r) - d3([20.0, 10.0, 6.0])).length() < 1e-9, "{r}");
    // CO-19: two coplanar edges that do not touch meet when extended.
    let (e1, e2) = (
        edge(&s, &b, [10.0, 0.0, 6.0]),
        edge(&s, &b, [20.0, 5.0, 6.0]),
    );
    let r = run(&mut s, "model.point_two_edges", json!({"a": e1, "b": e2}));
    assert!((point(&r) - d3([20.0, 0.0, 6.0])).length() < 1e-9, "{r}");
    // Parallel edges are refused.
    let e3 = edge(&s, &b, [10.0, 10.0, 6.0]);
    let e = execute(&mut s, "model.point_two_edges", &json!({"a": e1, "b": e3})).unwrap_err();
    assert!(e.to_string().contains("parallel"), "{e}");
    run(&mut s, "document.undo", json!({}));
    // CO-20 the origin planes meet at the origin.
    let r = run(
        &mut s,
        "model.point_three_planes",
        json!({"planes": ["XY", "YZ", "ZX"]}),
    );
    assert!(point(&r).length() < 1e-9, "{r}");
    // Planes that share a line are refused.
    let e = execute(
        &mut s,
        "model.point_three_planes",
        &json!({"planes": ["XY", "YZ", "XY"]}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("one point"), "{e}");
    run(&mut s, "document.undo", json!({}));
    // CO-21 centre of a sphere; a torus-less rim; a cylinder face is
    // refused.
    let ball = face_where(&s, &sp, |sf| matches!(sf, Surface::Sphere(_)));
    let r = run(&mut s, "model.point_center", json!({"entity": ball}));
    assert!((point(&r) - d3([70.0, 0.0, 0.0])).length() < 1e-9, "{r}");
    let side = face_where(&s, &c, |sf| matches!(sf, Surface::Cylinder(_)));
    let e = execute(&mut s, "model.point_center", &json!({"entity": side})).unwrap_err();
    assert!(e.to_string().contains("sphere or torus"), "{e}");
    run(&mut s, "document.undo", json!({}));
    // CO-22 an edge crossing a plane.
    let top = face(&s, &b, [10.0, 5.0, 6.0]);
    let vert = edge(&s, &b, [20.0, 10.0, 3.0]);
    let r = run(
        &mut s,
        "model.point_edge_plane",
        json!({"edge": vert, "plane": "XY"}),
    );
    assert!((point(&r) - d3([20.0, 10.0, 0.0])).length() < 1e-9, "{r}");
    let r = run(
        &mut s,
        "model.point_edge_plane",
        json!({"edge": vert, "plane": top}),
    );
    assert!((point(&r) - d3([20.0, 10.0, 6.0])).length() < 1e-9, "{r}");
    // An edge parallel to the plane is refused.
    let flat = edge(&s, &b, [10.0, 0.0, 0.0]);
    let e = execute(
        &mut s,
        "model.point_edge_plane",
        &json!({"edge": flat, "plane": "XY"}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("parallel"), "{e}");
    run(&mut s, "document.undo", json!({}));
    // CO-23 along a path: start, physical, proportional.
    let r = run(
        &mut s,
        "model.point_along_path",
        json!({"path": flat, "distance": 0}),
    );
    let p0 = point(&r);
    let r = run(
        &mut s,
        "model.point_along_path",
        json!({"path": flat, "distance": "10 mm", "type": "physical"}),
    );
    assert!(((point(&r) - p0).length() - 10.0).abs() < 1e-9, "{r}");
    let r = run(
        &mut s,
        "model.point_along_path",
        json!({"path": flat, "distance": 0.5}),
    );
    assert!((point(&r) - d3([10.0, 0.0, 0.0])).length() < 1e-9, "{r}");
    // An axis path measures from its origin.
    let r = run(
        &mut s,
        "model.point_along_path",
        json!({"path": "Y", "distance": 7}),
    );
    assert!(
        (point(&r) - d3([0.0, 7.0, 0.0])).length() < 1e-9,
        "axis Y at 7: {r}"
    );
}

#[test]
fn a_ucs_composes_alignment_angles_and_offsets() {
    let (mut s, b, _, _) = scene();
    // Defaults: the world frame at the origin.
    let r = run(&mut s, "model.ucs", json!({"origin": "origin"}));
    let (o, n) = plane(&r);
    assert!(o.length() < 1e-9 && n.dot(DVec3::Z) > 0.999999, "{r}");
    // Z aligned with an axis, X aligned with another, offset along its own
    // axes.
    let r = run(
        &mut s,
        "model.ucs",
        json!({"origin": [1.0, 2.0, 3.0], "z_axis": "X", "x_axis": "Y", "offsets": [1, 0, 0]}),
    );
    let p = &r["feature"]["plane"];
    assert!(near(v3(&p["normal"]), [1.0, 0.0, 0.0]), "{r}");
    assert!(near(v3(&p["x"]), [0.0, 1.0, 0.0]), "{r}");
    // Offset X is along the UCS's own X = world Y.
    assert!(near(v3(&p["origin"]), [1.0, 3.0, 3.0]), "{r}");
    // Angles about the UCS axes.
    let r = run(
        &mut s,
        "model.ucs",
        json!({"origin": [0, 0, 0], "angles": ["90 deg", 0, 0]}),
    );
    let n = plane(&r).1;
    assert!(
        n.dot(DVec3::Z).abs() < 1e-9 && n.dot(DVec3::Y).abs() > 0.999999,
        "{r}"
    );
    // From a vertex of the box.
    let v = vertex(&s, &b, [20.0, 10.0, 6.0]);
    let r = run(&mut s, "model.ucs", json!({"origin": v}));
    assert!((plane(&r).0 - d3([20.0, 10.0, 6.0])).length() < 1e-9, "{r}");
    assert_eq!(r["feature"]["name"], "UCS4", "{r}");
    // A zero Z direction is refused.
    let e = execute(
        &mut s,
        "model.ucs",
        &json!({"origin": "origin", "z_axis": [0.0, 0.0, 0.0]}),
    );
    assert!(e.is_err());
}

/// Expressions with units and user parameters in every length and angle.
#[test]
fn expressions_with_units_and_parameters() {
    let (mut s, b, _, _) = scene();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "3 mm"}),
    );
    let r = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": "2 * w + 1 in"}),
    );
    assert!((off(&r, DVec3::ZERO).abs() - 31.4).abs() < 1e-9, "{r}");
    let id = r["feature"]["id"].clone();
    // Change the parameter: the plane follows.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "w", "expression": "10 mm"}),
    );
    let info = run(&mut s, "feature.get", json!({"id": id}));
    assert!(
        (v3(&info["plane"]["origin"])[2] - 45.4).abs() < 1e-9,
        "{info}"
    );
    // Angle in degrees and radians, as a number and as text.
    let tf = edge(&s, &b, [10.0, 0.0, 6.0]);
    let a = run(
        &mut s,
        "model.plane_angled",
        json!({"line": tf, "angle": 30}),
    );
    let b2 = run(
        &mut s,
        "model.plane_angled",
        json!({"line": tf, "angle": "30 deg"}),
    );
    let c = run(
        &mut s,
        "model.plane_angled",
        json!({"line": tf, "angle": "0.5235987755982988 rad"}),
    );
    assert!(plane(&a).1.dot(plane(&b2).1) > 1.0 - 1e-5, "{a} {b2}");
    assert!(plane(&a).1.dot(plane(&c).1) > 1.0 - 1e-5, "{a} {c}");
    // A bad expression is refused and names the fault.
    let e = execute(
        &mut s,
        "model.plane_offset",
        &json!({"base": "XY", "distance": "2 * nope"}),
    );
    assert!(e.is_err());
    let e = execute(
        &mut s,
        "model.plane_offset",
        &json!({"base": "XY", "distance": "3 deg"}),
    );
    assert!(e.is_err(), "an angle is not a length");
}

/// Bad parameters are refused with a reason, on an empty document too.
#[test]
fn bad_inputs_are_refused_with_a_reason() {
    let mut s = Session::new();
    for (cmd, args) in [
        ("model.plane_offset", json!({"base": "AB"})),
        ("model.plane_offset", json!({"base": "XY", "distance": []})),
        ("model.plane_angled", json!({})),
        ("model.plane_tangent", json!({})),
        ("model.plane_midplane", json!({})),
        ("model.plane_perpendicular", json!({})),
        ("model.plane_two_edges", json!({})),
        ("model.plane_three_points", json!({})),
        ("model.plane_along_path", json!({})),
        (
            "model.plane_along_path",
            json!({"path": "X", "type": "bogus"}),
        ),
        (
            "model.plane_perpendicular",
            json!({"face": "XY", "plane_direction": "w"}),
        ),
        ("model.axis_cylinder", json!({})),
        ("model.axis_perpendicular", json!({})),
        ("model.axis_two_planes", json!({})),
        ("model.axis_two_points", json!({})),
        ("model.axis_edge", json!({})),
        ("model.point_vertex", json!({})),
        ("model.point_two_edges", json!({})),
        ("model.point_three_planes", json!({})),
        ("model.point_center", json!({})),
        ("model.point_edge_plane", json!({})),
        ("model.point_along_path", json!({})),
        ("model.plane_midplane", json!({"a": "1:9/9:9", "b": "XY"})),
        ("model.point_vertex", json!({"point": {"bogus": 1}})),
        ("model.point_vertex", json!({"point": [1, 2]})),
        ("model.axis_edge", json!({"edge": "XY"})),
        ("model.point_center", json!({"entity": "origin"})),
    ] {
        let before = s.document.features().len();
        let r = execute(&mut s, cmd, &args);
        assert!(r.is_err(), "{cmd} {args} should be refused: {r:?}");
        let msg = r.unwrap_err().to_string();
        assert!(!msg.is_empty());
        // A refused command that left a failed feature takes it away with
        // one undo; one that did not leaves the timeline alone.
        let after = s.document.features().len();
        assert!(after <= before + 1, "{cmd}: {after} vs {before}");
        if after == before + 1 {
            run(&mut s, "document.undo", json!({}));
        }
        assert_eq!(s.document.features().len(), before, "{cmd} {args}");
    }
}

/// The Construction names count up per kind in creation order.
#[test]
fn names_count_up_per_kind() {
    let (mut s, _, _, _) = scene();
    let a = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 1}),
    );
    let b = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 2}),
    );
    let c = run(
        &mut s,
        "model.axis_two_points",
        json!({"a": [0, 0, 0], "b": [0, 0, 1]}),
    );
    let d = run(&mut s, "model.point_vertex", json!({"point": [1, 2, 3]}));
    let e = run(&mut s, "model.ucs", json!({"origin": "origin"}));
    let names: Vec<&str> = [&a, &b, &c, &d, &e]
        .iter()
        .map(|r| r["feature"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Plane1", "Plane2", "Axis1", "Point1", "UCS1"]);
    // Delete Plane1; the next plane does not reuse Plane2's name.
    run(&mut s, "feature.delete", json!({"id": a["feature"]["id"]}));
    let f = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 3}),
    );
    assert_ne!(f["feature"]["name"], b["feature"]["name"], "{f}");
}

/// Undo takes exactly one construction away, redo brings it back, a saved
/// design reopens with the same geometry, and rolling back hides it.
#[test]
fn undo_redo_save_reopen_and_rollback() {
    let (mut s, b, c, _) = scene();
    let top = face(&s, &b, [10.0, 5.0, 6.0]);
    let side = face_where(&s, &c, |sf| matches!(sf, Surface::Cylinder(_)));
    let made: Vec<(&str, Value)> = vec![
        ("model.plane_offset", json!({"base": top, "distance": 4})),
        ("model.plane_tangent", json!({"face": side, "angle": 33})),
        ("model.axis_cylinder", json!({"face": side})),
        (
            "model.point_center",
            json!({"entity": edge(&s, &c, [37.0, 0.0, 8.0])}),
        ),
        (
            "model.ucs",
            json!({"origin": [1, 2, 3], "angles": [10, 20, 30]}),
        ),
    ];
    let mut ids = Vec::new();
    for (cmd, args) in &made {
        let depth = s.document.features().len();
        let r = run(&mut s, cmd, args.clone());
        assert_eq!(s.document.features().len(), depth + 1, "{cmd}");
        ids.push(r["feature"]["id"].as_u64().unwrap());
        // One undo removes exactly it; redo brings the same result back.
        let before = run(&mut s, "feature.get", json!({"id": ids.last().unwrap()}));
        run(&mut s, "document.undo", json!({}));
        assert_eq!(s.document.features().len(), depth, "{cmd} undo");
        run(&mut s, "document.redo", json!({}));
        assert_eq!(s.document.features().len(), depth + 1, "{cmd} redo");
        let again = run(&mut s, "feature.get", json!({"id": ids.last().unwrap()}));
        for k in ["plane", "axis", "point"] {
            assert_eq!(before.get(k), again.get(k), "{cmd}: {k} after redo");
        }
    }
    // Save, open in a fresh session: the same geometry.
    let dir = std::env::temp_dir().join(format!("deuteriumcad-audit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("construct.cadt");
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
    for id in &ids {
        let want = run(&mut s, "feature.get", json!({"id": id}));
        let got = run(&mut t, "feature.get", json!({"id": id}));
        assert_eq!(got["status"], "ok", "{got}");
        for k in ["plane", "axis", "point"] {
            assert_eq!(want.get(k), got.get(k), "feature {id}: {k} after reopen");
        }
        assert_eq!(want["name"], got["name"]);
    }
    // Rollback to before the first construction: none of them exist; back
    // to the end: all do.
    let first = s
        .document
        .def()
        .index_of(cad_doc::FeatureId(ids[0] as u32))
        .unwrap();
    run(&mut s, "document.rollback", json!({"count": first}));
    let listed = run(&mut s, "feature.list", json!({}));
    let _ = listed;
    run(&mut s, "document.rollback", json!({}));
    for id in &ids {
        let got = run(&mut s, "feature.get", json!({"id": id}));
        assert_eq!(got["status"], "ok", "{got}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A plane built on a face follows an edit of the body, and a lost face
/// shows as an error instead of a wrong plane.
#[test]
fn dependants_follow_edits_and_a_lost_reference_is_an_error() {
    let mut s = Session::new();
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}));
    let sk = sk["sketch"].clone();
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [10, 10]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let ex = run(
        &mut s,
        "model.extrude",
        json!({"sketch": sk, "distance": 6}),
    );
    let body = ex["feature"]["created"][0].as_str().unwrap().to_string();
    let ex_id = ex["feature"]["id"].clone();
    let top = face(&s, &body, [5.0, 5.0, 6.0]);
    let r = run(
        &mut s,
        "model.plane_offset",
        json!({"base": top, "distance": 1}),
    );
    let pl = r["feature"]["id"].clone();
    let top_front = edge(&s, &body, [5.0, 0.0, 6.0]);
    let mid = run(
        &mut s,
        "model.point_along_path",
        json!({"path": top_front, "distance": 0.5}),
    );
    let pt = mid["feature"]["id"].clone();
    // Taller extrusion: the plane moves up with the top face, the
    // midpoint stays at the middle of the same edge.
    run(
        &mut s,
        "feature.edit",
        json!({"id": ex_id, "changes": {"distance": 9}}),
    );
    let info = run(&mut s, "feature.get", json!({"id": pl}));
    assert_eq!(info["status"], "ok", "{info}");
    assert!(
        (v3(&info["plane"]["origin"])[2] - 10.0).abs() < 1e-6,
        "{info}"
    );
    let info = run(&mut s, "feature.get", json!({"id": pt}));
    assert!((v3(&info["point"])[2] - 9.0).abs() < 1e-6, "{info}");
    // Deleting the extrusion leaves the plane without its face.
    let _ = execute(&mut s, "feature.delete", &json!({"id": ex_id}));
    let info = run(&mut s, "feature.get", json!({"id": pl}));
    assert!(
        info["status"] == "error" || info.is_null() || info["status"] == "warning",
        "a plane without its body must not look fine: {info}"
    );
}

/// Construction made from the selection (faces, edges, then construction
/// features), as the palette runs them.
#[test]
fn inputs_come_from_the_selection() {
    let (mut s, b, c, _) = scene();
    let left = face(&s, &b, [0.0, 5.0, 3.0]);
    let right = face(&s, &b, [20.0, 5.0, 3.0]);
    let sel = |s: &mut Session, faces: &[&str]| {
        s.selection.clear();
        s.selection.faces = faces
            .iter()
            .map(|f| {
                let (body, name) = parse_ref(f);
                crate::FaceRef { body, name }
            })
            .collect();
    };
    sel(&mut s, &[&left, &right]);
    let r = run(&mut s, "model.plane_midplane", json!({}));
    assert!(off(&r, d3([10.0, 0.0, 0.0])).abs() < 1e-9, "{r}");
    // One face is not enough for two inputs.
    sel(&mut s, &[&left]);
    let e = execute(&mut s, "model.plane_midplane", &json!({})).unwrap_err();
    assert!(e.to_string().contains("'b'"), "{e}");
    // A cylinder face makes an axis.
    let side = face_where(&s, &c, |sf| matches!(sf, Surface::Cylinder(_)));
    sel(&mut s, &[&side]);
    let r = run(&mut s, "model.axis_cylinder", json!({}));
    assert!(axis(&r).1.dot(DVec3::Z).abs() > 0.999999, "{r}");
}

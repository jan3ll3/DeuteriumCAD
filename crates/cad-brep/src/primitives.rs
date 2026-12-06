//! Construction of simple bodies: polyhedra, boxes and cylinders. Used as
//! fixtures and as the base of modelling operations.

use crate::name::TopoName;
use crate::topo::{Body, EdgeId, VertexId};
use crate::{BrepError, BrepResult};
use cad_geom::curve2::Line2;
use cad_geom::pcurve::linear_uv;
use cad_geom::{Circle2, Curve2, Curve3, Line3, Surface};
use cad_math::{Frame, Interval, Plane, Point3, Tolerance, Vec2, Vec3};
use std::collections::HashMap;
use std::f64::consts::TAU;

/// Builds a closed polyhedral body from points and faces. Each face lists
/// vertex indices counter-clockwise when seen from outside.
pub fn from_polyhedron(
    points: &[Point3],
    faces: &[Vec<usize>],
    feature: u32,
    tol: Tolerance,
) -> BrepResult<Body> {
    let mut body = Body {
        tol,
        ..Default::default()
    };
    let vids: Vec<VertexId> = points
        .iter()
        .enumerate()
        .map(|(i, &p)| body.add_vertex(p, TopoName::new(feature, 1_000_000 + i as u64)))
        .collect();
    let mut edge_map: HashMap<(usize, usize), EdgeId> = HashMap::new();
    let mut face_ids = Vec::with_capacity(faces.len());
    for (fi, face) in faces.iter().enumerate() {
        if face.len() < 3 {
            return Err(BrepError::Degenerate(format!(
                "face {fi} has fewer than three vertices"
            )));
        }
        let pts: Vec<Point3> = face.iter().map(|&i| points[i]).collect();
        let plane = Plane::fit(&pts, &tol)
            .ok_or_else(|| BrepError::Degenerate(format!("face {fi} is degenerate")))?;
        let frame = Frame::from_normal(plane.origin, plane.normal);
        let fid = body.add_face(
            Surface::plane(frame),
            true,
            TopoName::new(feature, fi as u64),
        );
        let lp = body.add_loop(fid, true);
        let n = face.len();
        for k in 0..n {
            let a = face[k];
            let b = face[(k + 1) % n];
            let key = (a.min(b), a.max(b));
            let (eid, forward) = match edge_map.get(&key) {
                Some(&e) => (e, body.edges[e].start == vids[a]),
                None => {
                    let pa = points[a];
                    let pb = points[b];
                    let line = Line3::through(pa, pb)
                        .ok_or_else(|| BrepError::Degenerate("zero-length edge".into()))?;
                    let len = pa.distance(pb);
                    let name = TopoName::derived(
                        feature,
                        "edge",
                        &[body.vertices[vids[a]].name, body.vertices[vids[b]].name],
                    );
                    let e = body.add_edge(
                        Curve3::Line(line),
                        Interval::raw(0.0, len),
                        vids[a],
                        vids[b],
                        name,
                    );
                    edge_map.insert(key, e);
                    (e, true)
                }
            };
            let e = &body.edges[eid];
            let start_uv = frame.world_to_uv(body.vertices[e.start].point);
            let end_uv = frame.world_to_uv(body.vertices[e.end].point);
            let dir = (end_uv - start_uv).normalize_or_zero();
            let pc = Curve2::Line(Line2 {
                origin: start_uv,
                dir,
            });
            body.add_coedge(lp, eid, forward, pc);
        }
        face_ids.push(fid);
    }
    body.add_shell(face_ids, true);
    Ok(body)
}

/// Axis-aligned box.
pub fn box_body(min: Point3, max: Point3, feature: u32, tol: Tolerance) -> BrepResult<Body> {
    if max.x - min.x <= tol.linear || max.y - min.y <= tol.linear || max.z - min.z <= tol.linear {
        return Err(BrepError::Degenerate("box with zero extent".into()));
    }
    let (a, b) = (min, max);
    let p = [
        Vec3::new(a.x, a.y, a.z),
        Vec3::new(b.x, a.y, a.z),
        Vec3::new(b.x, b.y, a.z),
        Vec3::new(a.x, b.y, a.z),
        Vec3::new(a.x, a.y, b.z),
        Vec3::new(b.x, a.y, b.z),
        Vec3::new(b.x, b.y, b.z),
        Vec3::new(a.x, b.y, b.z),
    ];
    let faces = vec![
        vec![0, 3, 2, 1], // bottom (-z)
        vec![4, 5, 6, 7], // top (+z)
        vec![0, 1, 5, 4], // front (-y)
        vec![1, 2, 6, 5], // right (+x)
        vec![2, 3, 7, 6], // back (+y)
        vec![3, 0, 4, 7], // left (-x)
    ];
    from_polyhedron(&p, &faces, feature, tol)
}

/// Right circular cylinder with its base centred at `frame.origin` and axis
/// along `frame.z`. The side face has a seam at `u = 0`.
pub fn cylinder_body(
    frame: Frame,
    radius: f64,
    height: f64,
    feature: u32,
    tol: Tolerance,
) -> BrepResult<Body> {
    if radius <= tol.linear || height.abs() <= tol.linear {
        return Err(BrepError::Degenerate(
            "cylinder with zero radius or height".into(),
        ));
    }
    let mut body = Body {
        tol,
        ..Default::default()
    };
    let (frame, height) = if height < 0.0 {
        (frame.flipped(), -height)
    } else {
        (frame, height)
    };
    let base = frame.origin;
    let top = frame.origin + frame.z * height;
    let v0 = body.add_vertex(base + frame.x * radius, TopoName::new(feature, 1));
    let v1 = body.add_vertex(top + frame.x * radius, TopoName::new(feature, 2));
    let bottom_circle = body.add_edge(
        Curve3::Circle(cad_geom::Circle3 { frame, radius }),
        Interval::raw(0.0, TAU),
        v0,
        v0,
        TopoName::new(feature, 10),
    );
    let top_circle = body.add_edge(
        Curve3::Circle(cad_geom::Circle3 {
            frame: Frame {
                origin: top,
                ..frame
            },
            radius,
        }),
        Interval::raw(0.0, TAU),
        v1,
        v1,
        TopoName::new(feature, 11),
    );
    let seam = body.add_edge(
        Curve3::Line(Line3 {
            origin: base + frame.x * radius,
            dir: frame.z,
        }),
        Interval::raw(0.0, height),
        v0,
        v1,
        TopoName::new(feature, 12),
    );
    // Side face.
    let side = body.add_face(
        Surface::cylinder(frame, radius),
        true,
        TopoName::new(feature, 100),
    );
    let lp = body.add_loop(side, true);
    body.add_coedge(
        lp,
        bottom_circle,
        true,
        linear_uv(
            Vec2::new(0.0, 0.0),
            Vec2::new(TAU, 0.0),
            Interval::raw(0.0, TAU),
        ),
    );
    body.add_coedge(
        lp,
        seam,
        true,
        linear_uv(
            Vec2::new(TAU, 0.0),
            Vec2::new(TAU, height),
            Interval::raw(0.0, height),
        ),
    );
    body.add_coedge(
        lp,
        top_circle,
        false,
        linear_uv(
            Vec2::new(0.0, height),
            Vec2::new(TAU, height),
            Interval::raw(0.0, TAU),
        ),
    );
    body.add_coedge(
        lp,
        seam,
        false,
        linear_uv(
            Vec2::new(0.0, 0.0),
            Vec2::new(0.0, height),
            Interval::raw(0.0, height),
        ),
    );
    // Bottom cap: plane with the cylinder frame, normal pointing -z.
    let bottom = body.add_face(Surface::plane(frame), false, TopoName::new(feature, 101));
    let lp = body.add_loop(bottom, true);
    body.add_coedge(
        lp,
        bottom_circle,
        false,
        Curve2::Circle(Circle2 {
            center: Vec2::ZERO,
            radius,
            cw: false,
        }),
    );
    // Top cap.
    let top_face = body.add_face(
        Surface::plane(Frame {
            origin: top,
            ..frame
        }),
        true,
        TopoName::new(feature, 102),
    );
    let lp = body.add_loop(top_face, true);
    body.add_coedge(
        lp,
        top_circle,
        true,
        Curve2::Circle(Circle2 {
            center: Vec2::ZERO,
            radius,
            cw: false,
        }),
    );
    body.add_shell(vec![side, bottom, top_face], true);
    Ok(body)
}

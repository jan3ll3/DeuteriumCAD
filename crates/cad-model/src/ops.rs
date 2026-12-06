//! Rigid transforms, mirroring and patterns of bodies.

use cad_brep::{Body, TopoName};
use cad_math::{Plane, Point3, Transform, Vec3};

/// A transformed copy of a body whose entities are renamed as derived from
/// the originals under `feature`.
pub fn transformed_copy(body: &Body, t: &Transform, feature: u32, instance: u32) -> Body {
    let mut b = body.clone();
    b.transform(t);
    let role = format!("copy{instance}");
    for (_, v) in b.vertices.iter_mut() {
        v.name = TopoName::derived(feature, &role, &[v.name]);
    }
    for (_, e) in b.edges.iter_mut() {
        e.name = TopoName::derived(feature, &role, &[e.name]);
    }
    for (_, f) in b.faces.iter_mut() {
        f.name = TopoName::derived(feature, &role, &[f.name]);
    }
    b
}

/// Mirror image of a body through a plane.
pub fn mirror(body: &Body, plane: &Plane, feature: u32) -> Body {
    transformed_copy(body, &Transform::mirror(plane), feature, 0)
}

/// Linear pattern: `count` instances (including the original) spaced by
/// `spacing` along `dir`. The original is not returned.
pub fn pattern_linear(
    body: &Body,
    dir: Vec3,
    spacing: f64,
    count: usize,
    feature: u32,
) -> Vec<Body> {
    let d = dir.normalize_or_zero();
    (1..count)
        .map(|i| {
            transformed_copy(
                body,
                &Transform::translation(d * (spacing * i as f64)),
                feature,
                i as u32,
            )
        })
        .collect()
}

/// Circular pattern: `count` instances spread over `total_angle` radians
/// about the axis. The original is not returned.
pub fn pattern_circular(
    body: &Body,
    origin: Point3,
    axis: Vec3,
    count: usize,
    total_angle: f64,
    feature: u32,
) -> Vec<Body> {
    if count < 2 {
        return vec![];
    }
    let full = (total_angle - std::f64::consts::TAU).abs() < 1e-9;
    let step = if full {
        total_angle / count as f64
    } else {
        total_angle / (count - 1) as f64
    };
    (1..count)
        .map(|i| {
            transformed_copy(
                body,
                &Transform::rotation_about(origin, axis, step * i as f64),
                feature,
                i as u32,
            )
        })
        .collect()
}

/// Pattern along a path: copies at `stations` (point and unit tangent; the
/// first is where the body is). With `aligned` each copy turns with the
/// path's tangent; otherwise it is only moved. The original is not
/// returned.
pub fn pattern_path(
    body: &Body,
    stations: &[(Point3, Vec3)],
    aligned: bool,
    feature: u32,
) -> Vec<Body> {
    let Some(&(p0, t0)) = stations.first() else {
        return vec![];
    };
    stations
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, &(p, t))| {
            let mut tr = Transform::translation(p - p0);
            if aligned {
                let axis = t0.cross(t);
                let angle = t0.angle_between(t);
                if let Some(axis) = axis.try_normalize()
                    && angle.is_finite()
                {
                    tr = Transform::rotation_about(p, axis, angle) * tr;
                } else if t0.dot(t) < 0.0 {
                    // Turned right round: about any perpendicular.
                    tr = Transform::rotation_about(
                        p,
                        t0.any_orthonormal_vector(),
                        std::f64::consts::PI,
                    ) * tr;
                }
            }
            transformed_copy(body, &tr, feature, i as u32)
        })
        .collect()
}

/// Split Body by a plane: the part on the side the plane's normal points
/// to, and the part on the other side. Fails when the plane misses the
/// body.
pub fn split_by_plane(
    body: &Body,
    plane: &Plane,
    feature: u32,
) -> crate::ModelResult<(Body, Body)> {
    let bb = body.bbox();
    let n = plane.normal.normalize();
    let corners = bb.corners();
    let (lo, hi) = corners
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), c| {
            let d = n.dot(*c - plane.origin);
            (a.min(d), b.max(d))
        });
    let tol = body.tol.linear * 10.0;
    if lo >= -tol || hi <= tol {
        return Err(crate::ModelError::Degenerate(
            "the plane does not cut the body".into(),
        ));
    }
    let slab = half_space(body, plane, feature)?;
    let above = crate::boolean(body, &slab, crate::BoolOp::Intersect, feature)?;
    let below = crate::boolean(body, &slab, crate::BoolOp::Subtract, feature)?;
    Ok((above, below))
}

/// A slab on the positive side of `plane`, larger than the body, with one
/// face on the plane: the plane as a body for booleans.
fn half_space(body: &Body, plane: &Plane, feature: u32) -> crate::ModelResult<Body> {
    use crate::extrude::{ExtrudeParams, extrude};
    let bb = body.bbox();
    let n = plane.normal.normalize();
    let size = bb.diagonal() * 2.0 + 1.0;
    // On the plane, under the body's centre.
    let c = bb.center();
    let frame = cad_math::Frame::from_normal(c - n * n.dot(c - plane.origin), n);
    let mut sk = cad_sketch::Sketch::new();
    let h = size / 2.0;
    sk.add_rectangle(cad_math::Vec2::new(-h, -h), cad_math::Vec2::new(h, h));
    let profile = cad_sketch::extract_profiles(&sk, &body.tol)
        .into_iter()
        .next()
        .ok_or_else(|| crate::ModelError::Degenerate("no splitting profile".into()))?;
    extrude(
        &profile,
        &frame,
        &ExtrudeParams::distance(size),
        feature,
        body.tol,
    )
}

/// Does `plane` pass through a pole of one of `faces` (a degenerate
/// edge's point: a sphere's poles) within the body's tolerance?
fn plane_through_pole(body: &Body, faces: &[cad_brep::FaceId], plane: &Plane) -> bool {
    let tol = body.tol.linear;
    faces.iter().any(|&f| {
        body.face_coedges(f).into_iter().any(|c| {
            let e = &body.edges[body.coedges[c].edge];
            e.degenerate && plane.signed_distance(body.vertices[e.start].point).abs() <= tol
        })
    })
}

/// Split Face by a plane: the faces (all crossing faces when empty) are
/// split where the plane crosses them; the body keeps its shape.
pub fn split_faces_by_plane(
    body: &Body,
    faces: &[cad_brep::FaceId],
    plane: &Plane,
    feature: u32,
) -> crate::ModelResult<Body> {
    // A plane through a pole (a sphere's) cannot be cut there: the split
    // would search for long and then fail, so it is refused at once.
    let considered: Vec<cad_brep::FaceId> = if faces.is_empty() {
        body.faces.ids()
    } else {
        faces.to_vec()
    };
    if plane_through_pole(body, &considered, plane) {
        return Err(crate::ModelError::Unsupported(
            "the plane runs through a pole of a face (a sphere's pole); move or tilt it a little"
                .into(),
        ));
    }
    let slab = half_space(body, plane, feature)?;
    let only = (!faces.is_empty()).then_some(faces);
    let out = crate::boolean::imprint(body, &slab, only, feature)?;
    if !cad_brep::validate(&out).is_empty() {
        return Err(crate::ModelError::Boolean(
            "the plane runs along an edge or through a pole of a face; move it a little".into(),
        ));
    }
    if out.faces.len() == body.faces.len() {
        return Err(crate::ModelError::Degenerate(
            "the plane does not cross the faces".into(),
        ));
    }
    Ok(out)
}

/// Silhouette Split: the faces (all when empty) are split along their
/// outline seen along `view`: spheres at the great circle square to it,
/// cylinders across it along the two outline lines. Other faces are left.
pub fn silhouette_split(
    body: &Body,
    faces: &[cad_brep::FaceId],
    view: cad_math::Vec3,
    feature: u32,
) -> crate::ModelResult<Body> {
    use cad_geom::Surface;
    let d = view
        .try_normalize()
        .ok_or_else(|| crate::ModelError::Degenerate("no view direction".into()))?;
    let ids: Vec<cad_brep::FaceId> = if faces.is_empty() {
        body.faces.ids()
    } else {
        faces.to_vec()
    };
    // The cutting planes, one per curved face (duplicates merged).
    let mut planes: Vec<(Plane, Vec<cad_brep::FaceId>)> = Vec::new();
    for &f in &ids {
        let plane = match &body.faces[f].surface {
            Surface::Sphere(s) => {
                // Seen square to the sphere's axis the outline runs through
                // both poles, which the split cannot cut: said at once. The
                // poles are r·|z·d| from the outline's plane (`d` and the
                // frame's axis are unit vectors).
                if s.radius * s.frame.z.dot(d).abs() <= body.tol.linear {
                    return Err(crate::ModelError::Unsupported(
                        "the view direction is square to the sphere's axis, so the outline \
                         would run through its poles; view it along another direction (its \
                         axis splits it at the equator)"
                            .into(),
                    ));
                }
                Some(Plane::new(s.frame.origin, d))
            }
            Surface::Cylinder(c) => {
                let n = c.frame.z.cross(d);
                n.try_normalize().map(|n| Plane::new(c.frame.origin, n))
            }
            _ => None,
        };
        let Some(p) = plane else { continue };
        match planes
            .iter_mut()
            .find(|(q, _)| q.is_coplanar(&p, &body.tol))
        {
            Some((_, fs)) => fs.push(f),
            None => planes.push((p, vec![f])),
        }
    }
    if planes.is_empty() {
        return Err(crate::ModelError::Unsupported(
            "no sphere or cylinder (across the view) among the faces".into(),
        ));
    }
    let mut out = body.clone();
    for (p, fs) in planes {
        // The faces by name: ids change as faces split.
        let names: Vec<_> = fs.iter().map(|f| body.faces[*f].name).collect();
        let now: Vec<cad_brep::FaceId> = out
            .faces
            .iter()
            .filter(|(_, face)| names.contains(&face.name))
            .map(|(id, _)| id)
            .collect();
        out = split_faces_by_plane(&out, &now, &p, feature)?;
    }
    Ok(out)
}

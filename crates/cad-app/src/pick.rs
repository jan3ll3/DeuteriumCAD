//! CPU picking of bodies, faces and edges from the tessellated scene.

use crate::camera::Camera;
use crate::scene::Scene;
use cad_brep::{EdgeId, FaceId};
use cad_doc::BodyId;
use cad_math::{DVec2, DVec3, Ray3};

/// What the cursor is over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Body.
    pub body: BodyId,
    /// Face hit (when not an edge).
    pub face: Option<FaceId>,
    /// Edge hit (within the pixel threshold).
    pub edge: Option<EdgeId>,
    /// World point.
    pub point: DVec3,
    /// Distance along the ray.
    pub t: f64,
}

fn ray_triangle(ray: &Ray3, a: DVec3, b: DVec3, c: DVec3) -> Option<f64> {
    let e1 = b - a;
    let e2 = c - a;
    let p = ray.dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-14 {
        return None;
    }
    let inv = 1.0 / det;
    let s = ray.origin - a;
    let u = s.dot(p) * inv;
    if !(-1e-9..=1.0 + 1e-9).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = ray.dir.dot(q) * inv;
    if v < -1e-9 || u + v > 1.0 + 1e-9 {
        return None;
    }
    let t = e2.dot(q) * inv;
    (t > 1e-9).then_some(t)
}

/// Picks the closest face under a pixel, then checks for a nearby edge:
/// the closest edge within `edge_px` pixels wins over the face (the
/// pre-highlight), as long as it is not hidden behind other faces.
pub fn pick(
    scene: &Scene,
    camera: &Camera,
    px: DVec2,
    hidden: &dyn Fn(BodyId) -> bool,
    edge_px: f64,
) -> Option<Hit> {
    pick_with_edges(scene, camera, px, hidden, edge_px, false)
}

/// Blend tools prefer edges in a wider aperture and can reach them
/// through faces. A face still wins when no edge is close to the cursor.
pub fn pick_blend_edges(
    scene: &Scene,
    camera: &Camera,
    px: DVec2,
    hidden: &dyn Fn(BodyId) -> bool,
    edge_px: f64,
) -> Option<Hit> {
    pick_with_edges(scene, camera, px, hidden, edge_px * 1.75, true)
}

fn pick_with_edges(
    scene: &Scene,
    camera: &Camera,
    px: DVec2,
    hidden: &dyn Fn(BodyId) -> bool,
    edge_px: f64,
    through: bool,
) -> Option<Hit> {
    let ray = camera.ray(px);
    let best = face_hit(scene, &ray, hidden);
    if edge_px <= 0.0 {
        return best;
    }
    // Edges: the closest in screen space within the threshold that is not
    // hidden. The depth of an edge is that of its point nearest the ray
    // (under perspective the point at the screen fraction along a segment
    // lies elsewhere on it, deeper or shallower than what the cursor sees).
    let mut candidates: Vec<(f64, BodyId, EdgeId, DVec3)> = Vec::new();
    // The projection of this view once (building its matrix per point took
    // 17 ms per hover with a thousand bodies).
    let proj = camera.projector();
    for (id, c) in &scene.bodies {
        if hidden(*id) || !c.current {
            continue;
        }
        // A body whose box is clear of the cursor has no edge near it.
        if clear_of(&proj, &c.bbox, px, edge_px) {
            continue;
        }
        for (eid, pl) in &c.edges {
            let screen: Vec<Option<DVec2>> = pl
                .iter()
                .map(|p| proj.project(*p).map(|(q, _)| q))
                .collect();
            let mut near: Option<(f64, DVec3)> = None;
            for (k, w) in pl.windows(2).enumerate() {
                let (Some(a), Some(b)) = (screen[k], screen[k + 1]) else {
                    continue;
                };
                let (d, _) = point_segment_distance(px, a, b);
                if d > edge_px || near.is_some_and(|(n, _)| n <= d) {
                    continue;
                }
                near = Some((d, segment_point_nearest_ray(w[0], w[1], &ray)));
            }
            if let Some((d, p)) = near {
                candidates.push((d, *id, *eid, p));
            }
        }
    }
    candidates.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then_with(|| {
                (a.3 - ray.origin)
                    .dot(ray.dir)
                    .total_cmp(&(b.3 - ray.origin).dot(ray.dir))
            })
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    for (_, body, eid, p) in candidates {
        if through || edge_visible(scene, camera, hidden, body, eid, p) {
            return Some(Hit {
                body,
                face: None,
                edge: Some(eid),
                point: p,
                t: (p - ray.origin).dot(ray.dir),
            });
        }
    }
    best
}

/// The point of segment `a`-`b` nearest the ray.
fn segment_point_nearest_ray(a: DVec3, b: DVec3, ray: &Ray3) -> DVec3 {
    let u = b - a;
    let w = a - ray.origin;
    let (uu, uv, vv) = (u.dot(u), u.dot(ray.dir), ray.dir.dot(ray.dir));
    let (uw, vw) = (u.dot(w), ray.dir.dot(w));
    let den = uu * vv - uv * uv;
    let s = if uu < 1e-18 {
        0.0
    } else if den.abs() < 1e-18 {
        // Parallel to the ray: its nearer end.
        if (a - ray.origin).dot(ray.dir) <= (b - ray.origin).dot(ray.dir) {
            0.0
        } else {
            1.0
        }
    } else {
        ((uv * vw - vv * uw) / den).clamp(0.0, 1.0)
    };
    a + u * s
}

/// Is point `p` of edge `eid` of `body` in view: does the ray through its
/// pixel meet nothing before it (a face the edge bounds does not count, and
/// neither does what lies within a few pixels' depth of it)?
fn edge_visible(
    scene: &Scene,
    camera: &Camera,
    hidden: &dyn Fn(BodyId) -> bool,
    body: BodyId,
    eid: EdgeId,
    p: DVec3,
) -> bool {
    let Some((q, _)) = camera.project(p) else {
        return false;
    };
    let ray = camera.ray(q);
    let Some(h) = face_hit(scene, &ray, hidden) else {
        return true;
    };
    if h.body == body
        && let (Some(f), Some(c)) = (h.face, scene.bodies.get(&body))
        && c.body.edges.get(eid).is_some()
        && c.body.edge_faces(eid).contains(&f)
    {
        return true;
    }
    let t = (p - ray.origin).dot(ray.dir);
    t <= h.t + camera.pixel_size_at(p) * 3.0
}

/// The closest face (or mesh triangle) the ray meets.
fn face_hit(scene: &Scene, ray: &Ray3, hidden: &dyn Fn(BodyId) -> bool) -> Option<Hit> {
    let ray = *ray;
    let mut best: Option<Hit> = None;
    for (id, c) in &scene.bodies {
        // A mesh waiting for its new version is not picked.
        if hidden(*id) || !c.current {
            continue;
        }
        if c.bbox.is_empty() || c.bbox.expanded(1e-6).intersect_ray(&ray).is_none() {
            continue;
        }
        for (fid, range) in &c.faces {
            let idx = &c.indices[range.start as usize..range.end as usize];
            for tri in idx.as_chunks::<3>().0 {
                let (a, b, cc) = (
                    c.positions[tri[0] as usize],
                    c.positions[tri[1] as usize],
                    c.positions[tri[2] as usize],
                );
                if let Some(t) = ray_triangle(&ray, a, b, cc)
                    && best.is_none_or(|h| t < h.t)
                {
                    best = Some(Hit {
                        body: *id,
                        face: Some(*fid),
                        edge: None,
                        point: ray.origin + ray.dir * t,
                        t,
                    });
                }
            }
        }
        // A mesh body is picked as a whole.
        for (bb, range) in &c.loose {
            let Some(enter) = bb.expanded(1e-6).intersect_ray(&ray) else {
                continue;
            };
            if best.is_some_and(|h| h.t < enter.0) {
                continue;
            }
            let idx = &c.indices[range.start as usize..range.end as usize];
            for tri in idx.as_chunks::<3>().0 {
                let (a, b, cc) = (
                    c.positions[tri[0] as usize],
                    c.positions[tri[1] as usize],
                    c.positions[tri[2] as usize],
                );
                if let Some(t) = ray_triangle(&ray, a, b, cc)
                    && best.is_none_or(|h| t < h.t)
                {
                    best = Some(Hit {
                        body: *id,
                        face: None,
                        edge: None,
                        point: ray.origin + ray.dir * t,
                        t,
                    });
                }
            }
        }
    }
    best
}

/// Is the screen footprint of `bbox`, grown by `margin` pixels, clear of
/// `px`? (False when a corner is behind the camera: nothing is known.)
fn clear_of(
    proj: &crate::camera::Projector,
    bbox: &cad_math::Aabb3,
    px: DVec2,
    margin: f64,
) -> bool {
    if bbox.is_empty() {
        return false;
    }
    let (mut lo, mut hi) = (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY));
    for c in bbox.corners() {
        let Some((q, _)) = proj.project(c) else {
            return false;
        };
        lo = lo.min(q);
        hi = hi.max(q);
    }
    px.x < lo.x - margin || px.x > hi.x + margin || px.y < lo.y - margin || px.y > hi.y + margin
}

/// Distance from a point to a segment in 2D and the parameter of the
/// closest point.
pub fn point_segment_distance(p: DVec2, a: DVec2, b: DVec2) -> (f64, f64) {
    let ab = b - a;
    let len2 = ab.length_squared();
    let s = if len2 < 1e-18 {
        0.0
    } else {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    };
    ((a + ab * s).distance(p), s)
}

/// Intersects a ray with a plane; returns the hit point.
pub fn ray_plane(ray: &Ray3, origin: DVec3, normal: DVec3) -> Option<DVec3> {
    let denom = ray.dir.dot(normal);
    if denom.abs() < 1e-12 {
        return None;
    }
    let t = (origin - ray.origin).dot(normal) / denom;
    (t > 0.0 || true).then(|| ray.origin + ray.dir * t)
}

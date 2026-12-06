//! Tessellation of bodies into triangle meshes for display and analysis.
//!
//! Edges are tessellated once and their points are shared by the adjacent
//! faces, so meshes are watertight. Each face is triangulated in its
//! parameter space with a constrained Delaunay triangulation of the loop
//! polygons (scaled by the surface metric) plus interior sample points for
//! curved surfaces; triangles are kept when their centroid lies inside the
//! loops under the even-odd rule.

use crate::topo::{Body, EdgeId, FaceId};
use cad_geom::{Surface, TessTol};
use cad_math::predicates::point_in_polygon;
use cad_math::{Aabb3, Interval, Point3, Vec2, Vec3};
use rayon::prelude::*;
use spade::{ConstrainedDelaunayTriangulation, HasPosition, Point2, Triangulation};
use std::collections::HashMap;

/// Tessellated edge.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgePolyline {
    /// Edge.
    pub edge: EdgeId,
    /// Curve parameters of the samples.
    pub params: Vec<f64>,
    /// Sample points.
    pub points: Vec<Point3>,
}

/// Tessellated face.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FaceMesh {
    /// Face.
    pub face: Option<FaceId>,
    /// Vertex positions.
    pub positions: Vec<Point3>,
    /// Vertex normals (face normal, accounting for orientation).
    pub normals: Vec<Vec3>,
    /// Vertex surface parameters.
    pub uvs: Vec<Vec2>,
    /// Triangle indices, wound counter-clockwise about the face normal.
    pub indices: Vec<u32>,
}

/// Loop polygons of a face in parameter space (unwrapped across seams).
#[derive(Clone, Debug, PartialEq)]
pub struct FaceUvLoops {
    /// Face.
    pub face: FaceId,
    /// One polygon per loop (outer first).
    pub loops: Vec<Vec<Vec2>>,
    /// Period in `u`, if any.
    pub period_u: Option<f64>,
    /// Period in `v`, if any.
    pub period_v: Option<f64>,
    /// The box of each loop: a point outside a loop's box is neither in it
    /// nor near its edge, so containment looks at the loops around the
    /// point only (a plate with hundreds of holes).
    boxes: Vec<cad_math::Aabb2>,
}

/// Containment of a parameter point in a face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UvContainment {
    /// Strictly inside the face.
    Inside,
    /// Outside the face.
    Outside,
    /// On (or within `eps` of) the loop boundary.
    Boundary,
}

impl FaceUvLoops {
    /// The loops of `face` (outer first) and the surface's periods.
    pub fn new(
        face: FaceId,
        loops: Vec<Vec<Vec2>>,
        period_u: Option<f64>,
        period_v: Option<f64>,
    ) -> Self {
        let boxes = loops
            .iter()
            .map(|l| cad_math::Aabb2::from_points(l.iter().copied()))
            .collect();
        Self {
            face,
            loops,
            period_u,
            period_v,
            boxes,
        }
    }

    /// Classifies a parameter point, trying periodic shifts so that seam
    /// crossings and unwrapped loops are handled.
    pub fn contains(&self, uv: Vec2, eps: f64) -> UvContainment {
        let su: &[f64] = match self.period_u {
            Some(p) => &[0.0, p, -p],
            None => &[0.0],
        };
        let sv: &[f64] = match self.period_v {
            Some(p) => &[0.0, p, -p],
            None => &[0.0],
        };
        let mut best = UvContainment::Outside;
        for &du in su {
            for &dv in sv {
                let q = uv + Vec2::new(du, dv);
                let mut count = 0;
                let mut boundary = false;
                for (i, poly) in self.loops.iter().enumerate() {
                    if poly.len() < 3 {
                        continue;
                    }
                    // Outside the loop's box (by more than eps): neither
                    // inside it nor on it.
                    if self
                        .boxes
                        .get(i)
                        .is_some_and(|b| !b.contains(q, eps.max(0.0) * 2.0 + 1e-12))
                    {
                        continue;
                    }
                    if eps > 0.0 && dist_to_polygon(q, poly) <= eps {
                        boundary = true;
                    }
                    if point_in_polygon(q, poly) {
                        count += 1;
                    }
                }
                if boundary {
                    return UvContainment::Boundary;
                }
                if count % 2 == 1 {
                    best = UvContainment::Inside;
                }
            }
        }
        best
    }

    /// Bounding box of the outer loop.
    pub fn outer_bbox(&self) -> cad_math::Aabb2 {
        cad_math::Aabb2::from_points(self.loops.first().into_iter().flatten().copied())
    }
}

fn dist_to_polygon(p: Vec2, poly: &[Vec2]) -> f64 {
    let n = poly.len();
    let mut best = f64::INFINITY;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let d = b - a;
        let l2 = d.length_squared();
        let s = if l2 == 0.0 {
            0.0
        } else {
            ((p - a).dot(d) / l2).clamp(0.0, 1.0)
        };
        best = best.min((a + d * s).distance(p));
    }
    best
}

/// A tessellated body.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BodyMesh {
    /// Face meshes.
    pub faces: Vec<FaceMesh>,
    /// Edge polylines.
    pub edges: Vec<EdgePolyline>,
    /// Bounding box.
    pub bbox: Aabb3,
}

impl BodyMesh {
    /// Total triangle count.
    pub fn triangle_count(&self) -> usize {
        self.faces.iter().map(|f| f.indices.len() / 3).sum()
    }
}

/// Normals of a mesh body split at edges sharper than this.
pub const MESH_CREASE_ANGLE: f64 = 30.0 * std::f64::consts::PI / 180.0;

/// The display mesh of a mesh body: one face mesh without a face (a mesh
/// body is picked as a whole) and no edges.
fn mesh_body_display(m: &cad_mesh::Mesh) -> BodyMesh {
    let d = m.display(MESH_CREASE_ANGLE);
    let f = |p: [f32; 3]| Vec3::new(p[0] as f64, p[1] as f64, p[2] as f64);
    BodyMesh {
        faces: vec![FaceMesh {
            face: None,
            positions: d.positions.into_iter().map(f).collect(),
            normals: d.normals.into_iter().map(f).collect(),
            uvs: Vec::new(),
            indices: d.indices,
        }],
        edges: Vec::new(),
        bbox: m.bbox(),
    }
}

/// Per-body cache of edge tessellations and face parameter loops.
#[derive(Clone, Debug, Default)]
pub struct TessCache {
    /// Edge polylines.
    pub edges: HashMap<EdgeId, EdgePolyline>,
    /// Face loops in parameter space.
    pub faces: HashMap<FaceId, FaceUvLoops>,
}

/// The edge polylines and face loops of a body, as
/// [`tessellate_with_cache`] makes them, without triangulating the faces:
/// what booleans and point classification need (a face with hundreds of
/// holes takes far longer to triangulate than to bound). Edges and faces
/// are done in parallel; the cache is the same for any thread count.
pub fn tess_cache(body: &Body, tol: &TessTol) -> TessCache {
    let mut cache = TessCache::default();
    if body.mesh.is_some() {
        return cache;
    }
    let edges: Vec<(EdgeId, EdgePolyline)> = body
        .edges
        .ids()
        .into_par_iter()
        .map(|eid| {
            let edge = &body.edges[eid];
            let params = body.edge_params(eid, tol);
            let points = params.iter().map(|&t| edge.curve.eval(t)).collect();
            (
                eid,
                EdgePolyline {
                    edge: eid,
                    params,
                    points,
                },
            )
        })
        .collect();
    cache.edges.extend(edges);
    let polylines = &cache.edges;
    let faces: Vec<(FaceId, FaceUvLoops)> = body
        .faces
        .ids()
        .into_par_iter()
        .map(|fid| (fid, face_uv_loops(body, fid, polylines)))
        .collect();
    cache.faces.extend(faces);
    cache
}

/// Tessellates a body.
pub fn tessellate(body: &Body, tol: &TessTol) -> BodyMesh {
    tessellate_with_cache(body, tol).0
}

/// Tessellates several bodies in parallel, in order: the same meshes as one
/// call each, for analyses and measurements over many bodies.
pub fn tessellate_all(bodies: &[&Body], tol: &TessTol) -> Vec<BodyMesh> {
    bodies.par_iter().map(|b| tessellate(b, tol)).collect()
}

/// Tessellates a body and returns the cache used.
pub fn tessellate_with_cache(body: &Body, tol: &TessTol) -> (BodyMesh, TessCache) {
    if let Some(m) = &body.mesh {
        return (mesh_body_display(m), TessCache::default());
    }
    let mut cache = TessCache::default();
    for (eid, edge) in body.edges.iter() {
        let params = body.edge_params(eid, tol);
        let points = params.iter().map(|&t| edge.curve.eval(t)).collect();
        cache.edges.insert(
            eid,
            EdgePolyline {
                edge: eid,
                params,
                points,
            },
        );
    }
    let mut mesh = BodyMesh::default();
    let mut bbox = Aabb3::EMPTY;
    // Faces are independent once the shared edge polylines exist, so they
    // are triangulated in parallel and assembled in deterministic order.
    let face_ids: Vec<FaceId> = body.faces.iter().map(|(id, _)| id).collect();
    let edges = &cache.edges;
    let results: Vec<(FaceId, FaceMesh, FaceUvLoops)> = face_ids
        .par_iter()
        .map(|&fid| {
            // A malformed face must never bring the application down: the
            // triangulator's internal assertions are caught and the face is
            // left without triangles (its loops are still reported).
            let attempt = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                tessellate_face(body, fid, edges, tol)
            }));
            match attempt {
                Ok((fm, loops)) => (fid, fm, loops),
                Err(_) => {
                    log::warn!("tessellation failed for face {:?}", fid);
                    let loops = face_uv_loops(body, fid, edges);
                    (
                        fid,
                        FaceMesh {
                            face: Some(fid),
                            ..Default::default()
                        },
                        loops,
                    )
                }
            }
        })
        .collect();
    for (fid, fm, loops) in results {
        for p in &fm.positions {
            bbox.add_point(*p);
        }
        mesh.faces.push(fm);
        cache.faces.insert(fid, loops);
    }
    mesh.edges = cache.edges.values().cloned().collect();
    mesh.bbox = bbox;
    (mesh, cache)
}

/// Computes the parameter-space loops of a face (without triangulating).
pub fn face_uv_loops(
    body: &Body,
    fid: FaceId,
    edges: &HashMap<EdgeId, EdgePolyline>,
) -> FaceUvLoops {
    let (boundary, _) = face_boundary(body, fid, edges);
    let face = &body.faces[fid];
    FaceUvLoops::new(
        fid,
        boundary
            .into_iter()
            .map(|l| l.into_iter().map(|(uv, _)| uv).collect())
            .collect(),
        face.surface.period_u(),
        face.surface.period_v(),
    )
}

/// Boundary of a face as loops of `(uv, point)` with shared 3D points.
fn face_boundary(
    body: &Body,
    fid: FaceId,
    edges: &HashMap<EdgeId, EdgePolyline>,
) -> (Vec<Vec<(Vec2, Point3)>>, usize) {
    let face = &body.faces[fid];
    let mut out = Vec::with_capacity(face.loops.len());
    let mut total = 0;
    for &lid in &face.loops {
        let lp = &body.loops[lid];
        let mut ring: Vec<(Vec2, Point3)> = Vec::new();
        for (k, &cid) in lp.coedges.iter().enumerate() {
            let ce = &body.coedges[cid];
            let pl = &edges[&ce.edge];
            let n = pl.params.len();
            let order: Vec<usize> = if ce.forward {
                (0..n).collect()
            } else {
                (0..n).rev().collect()
            };
            for (j, &i) in order.iter().enumerate() {
                if j == 0 && k > 0 {
                    continue;
                }
                let t = pl.params[i];
                ring.push((ce.pcurve.eval(t), pl.points[i]));
            }
        }
        // Drop the closing duplicate.
        if ring.len() > 1 {
            let first = ring[0].1;
            if ring
                .last()
                .map(|l| l.1.distance(first) <= body.tol.linear)
                .unwrap_or(false)
            {
                ring.pop();
            }
        }
        total += ring.len();
        out.push(ring);
    }
    (out, total)
}

#[derive(Clone, Copy)]
struct UvVert {
    p: Point2<f64>,
}

impl HasPosition for UvVert {
    type Scalar = f64;
    fn position(&self) -> Point2<f64> {
        self.p
    }
}

fn interior_grid(surface: &Surface, loops: &FaceUvLoops, tol: &TessTol) -> Vec<Vec2> {
    let bb = loops.outer_bbox();
    if bb.is_empty() {
        return vec![];
    }
    let span = bb.size();
    // Does the boundary pass between the lowest and the highest v (a pocket
    // cut by a boolean), or only run along them and straight between them
    // (the wall of an extrusion)? Only the first needs interior rows on a
    // surface that is straight in v.
    let ev = 1e-9 * span.y.max(1e-300);
    let between_v = loops
        .loops
        .iter()
        .flatten()
        .any(|p| p.y > bb.min.y + ev && p.y < bb.max.y - ev);
    let eu = 1e-9 * span.x.max(1e-300);
    let between_u = loops
        .loops
        .iter()
        .flatten()
        .any(|p| p.x > bb.min.x + eu && p.x < bb.max.x - eu);
    let (nu, nv) = match surface {
        Surface::Plane(_) => {
            if tol.max_len > 0.0 {
                (
                    (span.x / tol.max_len).ceil() as usize,
                    (span.y / tol.max_len).ceil() as usize,
                )
            } else {
                return vec![];
            }
        }
        // Ruled surfaces: columns follow the arc sampling; rows every half
        // radius keep triangles short in the curved direction when the
        // boundary leaves pockets (e.g. after booleans). A plain wall (the
        // boundary only at the lowest and highest v) needs none: the walls
        // of extruded tiny arcs used to get dozens of rows each.
        Surface::Cylinder(c) => (
            tol.arc_segments(c.radius, span.x),
            if between_v {
                rows_for(span.y, c.radius, tol)
            } else {
                // One middle row keeps the triangles local.
                len_segments(span.y, tol).max(2)
            },
        ),
        Surface::Cone(c) => {
            let r = (c.radius + bb.min.y * c.half_angle.tan())
                .abs()
                .max((c.radius + bb.max.y * c.half_angle.tan()).abs());
            let rows = if between_v {
                rows_for(span.y, r, tol)
            } else {
                len_segments(span.y, tol).max(2)
            };
            (tol.arc_segments(r, span.x), rows)
        }
        Surface::Sphere(c) => (
            tol.arc_segments(c.radius, span.x),
            tol.arc_segments(c.radius, span.y),
        ),
        Surface::Torus(c) => (
            tol.arc_segments(c.major + c.minor, span.x),
            tol.arc_segments(c.minor, span.y),
        ),
        // Columns and rows as dense as the iso-curves through the face need
        // to stay within the tolerance (a few control points can carry a
        // strongly curved span), and no fewer than three per control point.
        Surface::BSpline(n) => {
            let (iu, iv) = (
                Interval::raw(bb.min.x, bb.max.x),
                Interval::raw(bb.min.y, bb.max.y),
            );
            let segments = |f: &dyn Fn(f64) -> Point3, iv: Interval| {
                cad_geom::tess::adaptive_params(f, iv, tol, 4).len() - 1
            };
            let across = |s: f64| {
                let v = iv.lerp(s);
                segments(&|u| n.eval(u, v), iu)
            };
            let along = |s: f64| {
                let u = iu.lerp(s);
                segments(&|v| n.eval(u, v), iv)
            };
            let nu = [0.0, 0.5, 1.0].map(across).into_iter().max().unwrap_or(1);
            let nv = [0.0, 0.5, 1.0].map(along).into_iter().max().unwrap_or(1);
            let (mut nu, mut nv) = (nu.max((n.nu * 3).max(6)), nv.max((n.nv * 3).max(6)));
            // Straight in one direction (the wall of an extruded spline or
            // conic) with the boundary only at its two ends: one middle
            // row keeps the triangles local; more only add triangles.
            if n.degree_v == 1 && n.nv == 2 && !between_v {
                nv = len_segments(span.y, tol).max(2);
            }
            if n.degree_u == 1 && n.nu == 2 && !between_u {
                nu = len_segments(span.x, tol).max(2);
            }
            // Where the boundary runs inside the face, rows (columns) must
            // follow the curvature across them, as on a cylinder: sparse
            // rows on a face curved in u give long triangles in u whose
            // chords cut through the surface (a tube swept or lofted from a
            // small circle lost volume that way).
            let bend = |f: &dyn Fn(f64) -> Point3, iv: Interval| -> (f64, f64) {
                let pts: Vec<Point3> = (0..=32).map(|i| f(iv.lerp(i as f64 / 32.0))).collect();
                let len: f64 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
                let turn: f64 = pts
                    .windows(3)
                    .map(|w| (w[1] - w[0]).angle_between(w[2] - w[1]))
                    .filter(|a| a.is_finite())
                    .sum();
                (len, turn)
            };
            let (len_u, turn_u) = bend(&|u| n.eval(u, iv.mid()), iu);
            let (len_v, turn_v) = bend(&|v| n.eval(iu.mid(), v), iv);
            if between_v && turn_u > 0.05 {
                nv = nv.max(rows_for(len_v, len_u / turn_u, tol));
            }
            if between_u && turn_v > 0.05 {
                nu = nu.max(rows_for(len_u, len_v / turn_v, tol));
            }
            (nu, nv)
        }
    };
    let nu = nu.clamp(1, 512);
    let nv = nv.clamp(1, 512);
    if nu < 2 && nv < 2 {
        return vec![];
    }
    let du = span.x / nu as f64;
    let dv = span.y / nv as f64;
    let margin = 0.3 * du.min(dv);
    let mut out = Vec::new();
    if loops.period_u.is_none() && loops.period_v.is_none() && margin > 0.0 {
        // Row by row (the same points as testing each one with
        // `contains`, in the same order).
        let xs: Vec<f64> = (1..nu).map(|i| bb.min.x + du * i as f64).collect();
        let ys: Vec<f64> = (1..nv).map(|j| bb.min.y + dv * j as f64).collect();
        let inside = grid_inside(loops, &xs, &ys, margin);
        for (i, &x) in xs.iter().enumerate() {
            for (j, &y) in ys.iter().enumerate() {
                if inside[j][i] {
                    out.push(Vec2::new(x, y));
                }
            }
        }
        return out;
    }
    for i in 1..nu {
        for j in 1..nv {
            let uv = Vec2::new(bb.min.x + du * i as f64, bb.min.y + dv * j as f64);
            if loops.contains(uv, margin) == UvContainment::Inside {
                out.push(uv);
            }
        }
    }
    // Rows/columns only (when one direction has a single segment) still
    // benefit from points along the other direction.
    if nv == 1 && nu >= 2 {
        // Nothing: boundary curves already carry the angular sampling.
    }
    out
}

/// `inside[j][i]`: is `(xs[i], ys[j])` inside loops without periods by more
/// than `eps` (`loops.contains(uv, eps) == Inside`)? The same answer for
/// every point, found row by row: each loop edge is tested only against
/// the points of the rows it crosses or comes within `eps` of (testing every
/// point against every edge made the interior grid of a large freeform face
/// the slowest step of its tessellation). `xs` must be ascending. Rows run
/// in parallel; the result does not depend on the thread count.
fn grid_inside(loops: &FaceUvLoops, xs: &[f64], ys: &[f64], eps: f64) -> Vec<Vec<bool>> {
    // Distance of `p` to a segment, as `dist_to_polygon` measures it.
    let seg_dist = |p: Vec2, a: Vec2, b: Vec2| -> f64 {
        let d = b - a;
        let l2 = d.length_squared();
        let s = if l2 == 0.0 {
            0.0
        } else {
            ((p - a).dot(d) / l2).clamp(0.0, 1.0)
        };
        (a + d * s).distance(p)
    };
    // Candidates for the distance test: a little wider than `eps`, so that
    // rounding never drops an edge the exact test would count.
    let pad = eps * (1.0 + 1e-9) + 1e-300;
    ys.par_iter()
        .with_min_len(8)
        .map(|&y| {
            let mut boundary = vec![false; xs.len()];
            let mut containing = vec![0u32; xs.len()];
            let mut crossings: Vec<(f64, i32)> = Vec::new();
            for poly in &loops.loops {
                let n = poly.len();
                if n < 3 {
                    continue;
                }
                crossings.clear();
                for k in 0..n {
                    let (a, b) = (poly[k], poly[(k + 1) % n]);
                    if y >= a.y.min(b.y) - pad && y <= a.y.max(b.y) + pad {
                        let (lo, hi) = (a.x.min(b.x) - pad, a.x.max(b.x) + pad);
                        let first = xs.partition_point(|&x| x < lo);
                        for (c, &x) in xs.iter().enumerate().skip(first) {
                            if x > hi {
                                break;
                            }
                            if !boundary[c] && seg_dist(Vec2::new(x, y), a, b) <= eps {
                                boundary[c] = true;
                            }
                        }
                    }
                    // The winding rule of `point_in_polygon`: an edge going
                    // up counts +1, one going down -1, for every point left
                    // of where it crosses the row (half-open in y).
                    let up = a.y <= y && b.y > y;
                    let down = a.y > y && b.y <= y;
                    if up || down {
                        let xc = a.x + (y - a.y) * (b.x - a.x) / (b.y - a.y);
                        crossings.push((xc, if up { 1 } else { -1 }));
                    }
                }
                crossings.sort_by(|p, q| p.0.total_cmp(&q.0));
                // Sweep from the right: the winding number of a point is the
                // sum over the crossings to its right.
                let mut wn = 0i32;
                let mut k = crossings.len();
                for c in (0..xs.len()).rev() {
                    while k > 0 && crossings[k - 1].0 > xs[c] {
                        k -= 1;
                        wn += crossings[k].1;
                    }
                    if wn != 0 {
                        containing[c] += 1;
                    }
                }
            }
            (0..xs.len())
                .map(|c| !boundary[c] && containing[c] % 2 == 1)
                .collect()
        })
        .collect()
}

fn rows_for(len: f64, radius: f64, tol: &TessTol) -> usize {
    let by_radius = (len / (0.5 * radius.max(1e-9))).ceil() as usize;
    by_radius.max(len_segments(len, tol)).clamp(1, 64)
}

fn len_segments(len: f64, tol: &TessTol) -> usize {
    if tol.max_len > 0.0 {
        ((len / tol.max_len).ceil() as usize).max(1)
    } else {
        1
    }
}

/// Tessellates a single face.
pub fn tessellate_face(
    body: &Body,
    fid: FaceId,
    edges: &HashMap<EdgeId, EdgePolyline>,
    tol: &TessTol,
) -> (FaceMesh, FaceUvLoops) {
    let face = &body.faces[fid];
    let surface = &face.surface;
    let (boundary, _) = face_boundary(body, fid, edges);
    let loops = FaceUvLoops::new(
        fid,
        boundary
            .iter()
            .map(|l| l.iter().map(|(uv, _)| *uv).collect())
            .collect(),
        surface.period_u(),
        surface.period_v(),
    );
    let mut fm = FaceMesh {
        face: Some(fid),
        ..Default::default()
    };
    if boundary.is_empty() || boundary[0].len() < 3 {
        return (fm, loops);
    }
    // Metric scaling for triangulation quality.
    let center = {
        let outer = &boundary[0];
        outer.iter().fold(Vec2::ZERO, |a, (uv, _)| a + *uv) / outer.len() as f64
    };
    let d = surface.derivs(center.x, center.y);
    let su = d.du.length().max(1e-9);
    let sv = d.dv.length().max(1e-9);
    let scale = Vec2::new(su, sv);

    let mut cdt = ConstrainedDelaunayTriangulation::<UvVert>::new();
    // Spade refuses coordinates below `spade::MIN_ALLOWED_VALUE` (~1e-43)
    // other than zero; a pcurve on an iso-line (a revolved spline's rim at
    // v = 0) evaluates to such values, and the boundary point left out
    // opened a crack against the neighbouring face. They become zero.
    let cdt_point = |uv: Vec2| UvVert {
        p: spade::mitigate_underflow(Point2::new(uv.x * scale.x, uv.y * scale.y)),
    };
    let mut handle_idx: Vec<u32> = Vec::new();
    // A vertex with the surface's normal `n` at `uv` (turned with the
    // face): the one way vertices enter the mesh, whether their normal is
    // evaluated here or ahead in parallel.
    let push_sample = |fm: &mut FaceMesh, uv: Vec2, p: Point3, n: Vec3| -> u32 {
        let idx = fm.positions.len() as u32;
        fm.positions.push(p);
        fm.uvs.push(uv);
        fm.normals.push(if face.same_sense { n } else { -n });
        idx
    };
    let push_vertex = |fm: &mut FaceMesh, uv: Vec2, p: Point3| -> u32 {
        push_sample(fm, uv, p, surface.normal(uv.x, uv.y))
    };
    let record = |h: spade::handles::FixedVertexHandle, idx: u32, handle_idx: &mut Vec<u32>| {
        let i = h.index();
        if handle_idx.len() <= i {
            handle_idx.resize(i + 1, u32::MAX);
        }
        if handle_idx[i] == u32::MAX {
            handle_idx[i] = idx;
        }
    };
    // Boundary points this close in (scaled) parameter space are one vertex,
    // as spade makes of equal ones: a loop whose closing point missed its
    // start in 3D (a loose exporter) kept both a rounding error apart, and
    // the constraint between them could turn whole triangles at that corner
    // outside.
    let merge = {
        let bb = loops.outer_bbox();
        let sz = bb.size() * scale;
        1e-9 * sz.length()
    };
    for ring in &boundary {
        let mut handles: Vec<spade::handles::FixedVertexHandle> = Vec::with_capacity(ring.len());
        let mut kept: Vec<Point2<f64>> = Vec::with_capacity(ring.len());
        for (i, &(uv, p)) in ring.iter().enumerate() {
            let q = cdt_point(uv).p;
            let near =
                |k: Option<&Point2<f64>>| k.is_some_and(|k| (k.x - q.x).hypot(k.y - q.y) <= merge);
            if near(kept.last()) || (i + 1 == ring.len() && near(kept.first())) {
                continue;
            }
            let idx = push_vertex(&mut fm, uv, p);
            kept.push(q);
            match cdt.insert(cdt_point(uv)) {
                Ok(h) => {
                    record(h, idx, &mut handle_idx);
                    handles.push(h);
                }
                Err(_) => continue,
            }
        }
        let n = handles.len();
        for i in 0..n {
            let a = handles[i];
            let b = handles[(i + 1) % n];
            if a != b {
                cdt.add_constraint_and_split(a, b, |p| UvVert { p });
            }
        }
    }
    // The interior points and normals are evaluated in parallel (a large
    // freeform face has thousands), then inserted in order.
    let grid = interior_grid(surface, &loops, tol);
    let samples: Vec<(Point3, Vec3)> = grid
        .par_iter()
        .with_min_len(64)
        .map(|uv| (surface.eval(uv.x, uv.y), surface.normal(uv.x, uv.y)))
        .collect();
    for (&uv, (p, n)) in grid.iter().zip(samples) {
        let idx = push_sample(&mut fm, uv, p, n);
        if let Ok(h) = cdt.insert(cdt_point(uv)) {
            record(h, idx, &mut handle_idx);
        }
    }
    // Inside or outside by parity on surfaces without a seam: walking in
    // from the hull, every boundary edge crossed flips it. Linear, where
    // testing each triangle against every loop was quadratic (a cap with
    // thousands of holes took seconds). Periodic surfaces keep the loop
    // test, as their loops may wrap round the seam.
    let parity: Option<Vec<Option<bool>>> =
        (surface.period_u().is_none() && surface.period_v().is_none()).then(|| {
            let mut inside: Vec<Option<bool>> = vec![None; cdt.num_all_faces()];
            let mut queue = std::collections::VecDeque::new();
            for f in cdt.inner_faces() {
                for e in f.adjacent_edges() {
                    if e.rev().face().as_inner().is_none() {
                        let at = f.fix().index();
                        if inside[at].is_none() {
                            inside[at] = Some(cdt.is_constraint_edge(e.as_undirected().fix()));
                            queue.push_back(f);
                        }
                    }
                }
            }
            while let Some(f) = queue.pop_front() {
                let here = inside[f.fix().index()].unwrap_or(false);
                for e in f.adjacent_edges() {
                    let Some(g) = e.rev().face().as_inner() else {
                        continue;
                    };
                    let at = g.fix().index();
                    if inside[at].is_none() {
                        inside[at] = Some(here ^ cdt.is_constraint_edge(e.as_undirected().fix()));
                        queue.push_back(g);
                    }
                }
            }
            inside
        });
    let mut extra: HashMap<usize, u32> = HashMap::new();
    let uv_scale_area = {
        let bb = loops.outer_bbox();
        let sz = bb.size();
        (sz.x * sz.y).max(1e-300)
    };
    for tri in cdt.inner_faces() {
        let vs = tri.vertices();
        let mut ids = [0u32; 3];
        let mut uvs = [Vec2::ZERO; 3];
        for k in 0..3 {
            let h = vs[k].fix();
            let pos = vs[k].position();
            let uv = Vec2::new(pos.x / scale.x, pos.y / scale.y);
            uvs[k] = uv;
            let i = h.index();
            let idx = handle_idx.get(i).copied().unwrap_or(u32::MAX);
            ids[k] = if idx != u32::MAX {
                idx
            } else {
                *extra.entry(i).or_insert_with(|| {
                    let p = surface.eval(uv.x, uv.y);
                    push_vertex(&mut fm, uv, p)
                })
            };
        }
        // Reject slivers that are degenerate in parameter space: they arise
        // from rounding noise on collinear boundary points and would map
        // to real (overlapping) triangles in 3D.
        let area_uv = cad_math::predicates::orient2d(uvs[0], uvs[1], uvs[2]).abs();
        if area_uv <= 1e-12 * uv_scale_area {
            continue;
        }
        let keep = match parity.as_ref().and_then(|p| p[tri.fix().index()]) {
            Some(k) => k,
            None => {
                let centroid = (uvs[0] + uvs[1] + uvs[2]) / 3.0;
                loops.contains(centroid, 0.0) == UvContainment::Inside
            }
        };
        if !keep {
            continue;
        }
        let (a, b, c) = (
            fm.positions[ids[0] as usize],
            fm.positions[ids[1] as usize],
            fm.positions[ids[2] as usize],
        );
        if cad_math::tri::tri_area(a, b, c) <= 0.0 {
            continue;
        }
        if face.same_sense {
            fm.indices.extend_from_slice(&[ids[0], ids[1], ids[2]]);
        } else {
            fm.indices.extend_from_slice(&[ids[0], ids[2], ids[1]]);
        }
    }
    (fm, loops)
}

#[cfg(test)]
mod grid_tests {
    use super::*;

    /// The row-by-row classification of the interior grid gives exactly
    /// what testing each point with `contains` gives: a wavy outer loop with
    /// a round and a square hole (the square one clockwise, the other
    /// counter-clockwise), grids that hit vertices and edges exactly.
    #[test]
    fn grid_inside_matches_contains_point_by_point() {
        let star: Vec<Vec2> = (0..97)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / 97.0;
                let r = 10.0 + 2.5 * (5.0 * a).sin();
                Vec2::new(r * a.cos(), r * a.sin())
            })
            .collect();
        let round: Vec<Vec2> = (0..40)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / 40.0;
                Vec2::new(2.0 + 1.5 * a.cos(), 1.0 + 1.5 * a.sin())
            })
            .collect();
        let square = vec![
            Vec2::new(-5.0, -5.0),
            Vec2::new(-5.0, -2.0),
            Vec2::new(-2.0, -2.0),
            Vec2::new(-2.0, -5.0),
        ];
        let loops = FaceUvLoops::new(FaceId::from_bits(0), vec![star, round, square], None, None);
        for (n, eps) in [(41usize, 0.15), (60, 0.3), (17, 0.01), (100, 0.0599)] {
            let step = 30.0 / n as f64;
            let xs: Vec<f64> = (1..n).map(|i| -15.0 + step * i as f64).collect();
            let ys: Vec<f64> = (1..n).map(|j| -15.0 + step * j as f64).collect();
            let fast = grid_inside(&loops, &xs, &ys, eps);
            let mut inside = 0;
            for (j, &y) in ys.iter().enumerate() {
                for (i, &x) in xs.iter().enumerate() {
                    let slow = loops.contains(Vec2::new(x, y), eps) == UvContainment::Inside;
                    assert_eq!(fast[j][i], slow, "({x}, {y}) eps {eps}");
                    inside += usize::from(slow);
                }
            }
            assert!(inside > 0);
        }
    }
}

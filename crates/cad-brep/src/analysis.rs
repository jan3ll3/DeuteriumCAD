//! Surface analyses (the INSPECT menu): the values the analyses colour
//! or draw, computed on a body's tessellation so they line up with what is
//! on screen.
//!
//! * [`curvatures`]: principal curvatures at every mesh vertex, from the
//!   face's surface (exact second derivatives) or, for mesh bodies, from
//!   the triangles. Convex is positive (normals point out).
//! * [`draft_angles`]: the draft of every vertex's normal to a pull
//!   direction, in degrees (positive: facing the pull).
//! * [`accessible`]: whether a tool coming from a direction reaches a
//!   vertex (it faces the direction and nothing of the body is in the way).
//! * [`mesh_section`] and [`section_cap`]: where a plane cuts the mesh, as
//!   closed loops, and the triangles that fill them.
//! * [`isocurves`]: the u and v parameter lines of faces, trimmed to them.
//! * [`edge_comb`]: a curvature comb along an edge.
//!
//! Every per-vertex result is laid out like the mesh: one vector per face
//! mesh, one value per vertex of it.

use crate::tess::{BodyMesh, UvContainment, face_uv_loops};
use crate::topo::{Body, EdgeId, FaceId};
use cad_geom::surface::SurfDerivs;
use cad_math::{Interval, Plane, Point3, Vec2, Vec3};
use rayon::prelude::*;
use std::collections::HashMap;

/// Principal curvatures `(k_min, k_max)` of a surface point with the unit
/// normal `n` taken as outward: convex is positive.
pub fn principal_curvatures(d: &SurfDerivs, n: Vec3) -> (f64, f64) {
    let (e, f, g) = (d.du.dot(d.du), d.du.dot(d.dv), d.dv.dot(d.dv));
    // Second fundamental form against the inward normal, so a convex
    // surface (bending away from its outward normal) comes out positive.
    let (l, m, nn) = (-d.duu.dot(n), -d.duv.dot(n), -d.dvv.dot(n));
    let det = e * g - f * f;
    if det.abs() <= f64::MIN_POSITIVE {
        return (0.0, 0.0);
    }
    let k_gauss = (l * nn - m * m) / det;
    let k_mean = (e * nn - 2.0 * f * m + g * l) / (2.0 * det);
    let disc = (k_mean * k_mean - k_gauss).max(0.0).sqrt();
    (k_mean - disc, k_mean + disc)
}

/// Principal curvatures `(k_min, k_max)` at every vertex of `mesh` (one
/// vector per face mesh). Planar and faceted faces are flat.
pub fn curvatures(body: &Body, mesh: &BodyMesh) -> Vec<Vec<(f64, f64)>> {
    mesh.faces
        .par_iter()
        .map(|fm| {
            let Some(fid) = fm.face else {
                return mesh_body_curvatures(body, fm.positions.len());
            };
            let Some(face) = body.faces.get(fid) else {
                return vec![(0.0, 0.0); fm.positions.len()];
            };
            fm.uvs
                .iter()
                .enumerate()
                .map(|(i, uv)| {
                    let d = face.surface.derivs(uv.x, uv.y);
                    let mut n = d.normal();
                    // Outward: the mesh normal accounts for the face's sense.
                    if let Some(mn) = fm.normals.get(i)
                        && n.dot(*mn) < 0.0
                    {
                        n = -n;
                    }
                    principal_curvatures(&d, n)
                })
                .collect()
        })
        .collect()
}

/// The triangle-based curvature of a mesh body, when the mesh has `count`
/// vertices (else flat).
fn mesh_body_curvatures(body: &Body, count: usize) -> Vec<(f64, f64)> {
    let Some(m) = body.mesh.as_ref() else {
        return vec![(0.0, 0.0); count];
    };
    let topo = cad_mesh::MeshTopology::new(m);
    let c = m.curvature(&topo, &cad_mesh::curvature::CurvatureOptions::default());
    if c.k_min.len() != count {
        return vec![(0.0, 0.0); count];
    }
    c.k_min
        .iter()
        .zip(&c.k_max)
        .map(|(a, b)| (*a as f64, *b as f64))
        .collect()
}

/// Draft angle (degrees) of every vertex normal to the pull direction:
/// 90° faces the pull, 0° is parallel to it (no draft), negative faces away.
pub fn draft_angles(mesh: &BodyMesh, pull: Vec3) -> Vec<Vec<f64>> {
    let d = pull.normalize_or_zero();
    mesh.faces
        .iter()
        .map(|fm| {
            fm.normals
                .iter()
                .map(|n| n.dot(d).clamp(-1.0, 1.0).asin().to_degrees())
                .collect()
        })
        .collect()
}

/// A uniform grid of triangles projected along a direction, for ray casts
/// along it.
struct RayGrid {
    origin: Vec2,
    cell: f64,
    n: usize,
    cells: Vec<Vec<usize>>,
    tris: Vec<[Point3; 3]>,
    u: Vec3,
    v: Vec3,
}

impl RayGrid {
    fn new(mesh: &BodyMesh, dir: Vec3) -> RayGrid {
        let u = dir.any_orthonormal_vector();
        let v = dir.cross(u);
        let mut tris = Vec::new();
        for fm in &mesh.faces {
            for t in fm.indices.as_chunks::<3>().0 {
                tris.push([
                    fm.positions[t[0] as usize],
                    fm.positions[t[1] as usize],
                    fm.positions[t[2] as usize],
                ]);
            }
        }
        let proj = |p: Point3| Vec2::new(p.dot(u), p.dot(v));
        let (mut lo, mut hi) = (Vec2::splat(f64::MAX), Vec2::splat(f64::MIN));
        for t in &tris {
            for p in t {
                lo = lo.min(proj(*p));
                hi = hi.max(proj(*p));
            }
        }
        let n = ((tris.len() as f64).sqrt().ceil() as usize).clamp(1, 256);
        let span = (hi - lo).max_element().max(1e-9);
        let cell = span / n as f64 * 1.0001;
        let mut cells = vec![Vec::new(); n * n];
        let idx = |q: Vec2| {
            let i = (((q.x - lo.x) / cell) as usize).min(n - 1);
            let j = (((q.y - lo.y) / cell) as usize).min(n - 1);
            (i, j)
        };
        for (k, t) in tris.iter().enumerate() {
            let (mut a, mut b) = (Vec2::splat(f64::MAX), Vec2::splat(f64::MIN));
            for p in t {
                a = a.min(proj(*p));
                b = b.max(proj(*p));
            }
            let (i0, j0) = idx(a);
            let (i1, j1) = idx(b);
            for i in i0..=i1 {
                for j in j0..=j1 {
                    cells[j * n + i].push(k);
                }
            }
        }
        RayGrid {
            origin: lo,
            cell,
            n,
            cells,
            tris,
            u,
            v,
        }
    }

    /// Does the ray from `p` along `dir` hit a triangle?
    fn hits(&self, p: Point3, dir: Vec3) -> bool {
        let q = Vec2::new(p.dot(self.u), p.dot(self.v)) - self.origin;
        if q.x < 0.0 || q.y < 0.0 {
            return false;
        }
        let (i, j) = ((q.x / self.cell) as usize, (q.y / self.cell) as usize);
        if i >= self.n || j >= self.n {
            return false;
        }
        self.cells[j * self.n + i]
            .iter()
            .any(|&k| ray_triangle(p, dir, &self.tris[k]))
    }
}

/// Möller–Trumbore: does the ray `p + t·d` (t > 0) cross the triangle?
fn ray_triangle(p: Point3, d: Vec3, t: &[Point3; 3]) -> bool {
    let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
    let h = d.cross(e2);
    let a = e1.dot(h);
    if a.abs() < 1e-14 {
        return false;
    }
    let f = 1.0 / a;
    let s = p - t[0];
    let u = f * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = s.cross(e1);
    let v = f * d.dot(q);
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    f * e2.dot(q) > 1e-9
}

/// Can a tool coming from `dir` (it moves against `dir`) reach each
/// vertex? The vertex must face the tool and the way to it must be free.
pub fn accessible(mesh: &BodyMesh, dir: Vec3) -> Vec<Vec<bool>> {
    let d = dir.normalize_or_zero();
    if d == Vec3::ZERO {
        return mesh
            .faces
            .iter()
            .map(|f| vec![false; f.positions.len()])
            .collect();
    }
    let grid = RayGrid::new(mesh, d);
    let size = mesh.bbox.diagonal().max(1e-9);
    mesh.faces
        .par_iter()
        .map(|fm| {
            fm.positions
                .iter()
                .zip(&fm.normals)
                .map(|(p, n)| {
                    if n.dot(d) < 1e-6 {
                        return false;
                    }
                    let start = *p + *n * (size * 1e-6) + d * (size * 1e-6);
                    !grid.hits(start, d)
                })
                .collect()
        })
        .collect()
}

/// Closed loops where `plane` cuts the triangles of `mesh` (open chains
/// where the mesh is open).
pub fn mesh_section(mesh: &BodyMesh, plane: &Plane) -> Vec<Vec<Point3>> {
    let mut segs: Vec<(Point3, Point3)> = Vec::new();
    let dist = |p: Point3| plane.signed_distance(p);
    for fm in &mesh.faces {
        for t in fm.indices.as_chunks::<3>().0 {
            let p = [
                fm.positions[t[0] as usize],
                fm.positions[t[1] as usize],
                fm.positions[t[2] as usize],
            ];
            let d = p.map(dist);
            let mut cut = Vec::with_capacity(2);
            for k in 0..3 {
                let (a, b) = (k, (k + 1) % 3);
                if (d[a] < 0.0) != (d[b] < 0.0) {
                    let s = d[a] / (d[a] - d[b]);
                    cut.push(p[a] + (p[b] - p[a]) * s);
                }
            }
            if cut.len() == 2 && cut[0].distance(cut[1]) > 1e-12 {
                segs.push((cut[0], cut[1]));
            }
        }
    }
    chain(segs, mesh.bbox.diagonal().max(1e-9) * 1e-7)
}

/// Chains segments that share end points (within `eps`) into polylines;
/// a closed chain ends on its first point.
fn chain(segs: Vec<(Point3, Point3)>, eps: f64) -> Vec<Vec<Point3>> {
    let key = |p: Point3| {
        (
            (p.x / eps).round() as i64,
            (p.y / eps).round() as i64,
            (p.z / eps).round() as i64,
        )
    };
    let mut at: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::new();
    for (i, (a, b)) in segs.iter().enumerate() {
        at.entry(key(*a)).or_default().push(i);
        at.entry(key(*b)).or_default().push(i);
    }
    let mut used = vec![false; segs.len()];
    let mut out = Vec::new();
    for start in 0..segs.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let mut pts = vec![segs[start].0, segs[start].1];
        // Grow forwards, then backwards.
        for forward in [true, false] {
            loop {
                let end = if forward { pts[pts.len() - 1] } else { pts[0] };
                let next = at
                    .get(&key(end))
                    .and_then(|c| c.iter().find(|&&i| !used[i]).copied());
                let Some(i) = next else {
                    break;
                };
                used[i] = true;
                let (a, b) = segs[i];
                let other = if key(a) == key(end) { b } else { a };
                if forward {
                    pts.push(other);
                } else {
                    pts.insert(0, other);
                }
            }
        }
        out.push(pts);
    }
    out
}

/// Triangles filling the closed section loops (even-odd: holes stay open).
pub fn section_cap(loops: &[Vec<Point3>], plane: &Plane) -> Vec<[Point3; 3]> {
    use spade::{ConstrainedDelaunayTriangulation, Point2 as SP, Triangulation};
    let frame = plane.frame();
    let closed: Vec<Vec<Vec2>> = loops
        .iter()
        .filter(|l| l.len() > 3 && l[0].distance(l[l.len() - 1]) < 1e-6 * (1.0 + l[0].length()))
        .map(|l| {
            l[..l.len() - 1]
                .iter()
                .map(|p| frame.world_to_uv(*p))
                .collect()
        })
        .collect();
    let mut cdt = ConstrainedDelaunayTriangulation::<SP<f64>>::new();
    for l in &closed {
        let handles: Vec<_> = l
            .iter()
            .filter_map(|p| cdt.insert(SP::new(p.x, p.y)).ok())
            .collect();
        for k in 0..handles.len() {
            let (a, b) = (handles[k], handles[(k + 1) % handles.len()]);
            if a != b && cdt.can_add_constraint(a, b) {
                cdt.add_constraint(a, b);
            }
        }
    }
    // Even-odd over the loops; a loop's box rejects most centres before
    // the polygon test (the section of a big mesh has thousands of
    // triangles and loops).
    let boxes: Vec<(Vec2, Vec2)> = closed
        .iter()
        .map(|l| {
            l.iter().fold(
                (Vec2::splat(f64::INFINITY), Vec2::splat(f64::NEG_INFINITY)),
                |(lo, hi), p| (lo.min(*p), hi.max(*p)),
            )
        })
        .collect();
    let inside = |c: Vec2| {
        closed
            .iter()
            .zip(&boxes)
            .filter(|(l, (lo, hi))| {
                c.x >= lo.x
                    && c.x <= hi.x
                    && c.y >= lo.y
                    && c.y <= hi.y
                    && cad_math::predicates::point_in_polygon(c, l)
            })
            .count()
            % 2
            == 1
    };
    let mut out = Vec::new();
    for f in cdt.inner_faces() {
        let v = f.vertices().map(|h| {
            let p = h.position();
            Vec2::new(p.x, p.y)
        });
        let c = (v[0] + v[1] + v[2]) / 3.0;
        if inside(c) {
            out.push(v.map(|p| frame.uv_to_world(p)));
        }
    }
    out
}

/// Which parameter lines [`isocurves`] draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IsoDirection {
    /// Lines of constant u and of constant v.
    Both,
    /// Lines of constant u.
    U,
    /// Lines of constant v.
    V,
}

/// The parameter lines of a face (`count` per direction, evenly over its
/// parameter box), trimmed to the face: polylines in model space.
pub fn isocurves(
    body: &Body,
    mesh: &BodyMesh,
    face: FaceId,
    dir: IsoDirection,
    count: usize,
) -> Vec<Vec<Point3>> {
    let Some(f) = body.faces.get(face) else {
        return Vec::new();
    };
    let edges: HashMap<EdgeId, crate::tess::EdgePolyline> =
        mesh.edges.iter().map(|e| (e.edge, e.clone())).collect();
    let loops = face_uv_loops(body, face, &edges);
    let bb = loops.outer_bbox();
    if bb.is_empty() || count == 0 {
        return Vec::new();
    }
    let samples = 64;
    let (iu, iv) = (
        Interval::raw(bb.min.x, bb.max.x),
        Interval::raw(bb.min.y, bb.max.y),
    );
    let eps = 1e-9 * (iu.length() + iv.length());
    let mut out = Vec::new();
    let mut trace = |at: &dyn Fn(f64) -> Vec2| {
        let mut run: Vec<Point3> = Vec::new();
        for k in 0..=samples {
            let uv = at(k as f64 / samples as f64);
            if loops.contains(uv, eps) != UvContainment::Outside {
                run.push(f.surface.eval(uv.x, uv.y));
            } else if run.len() > 1 {
                out.push(std::mem::take(&mut run));
            } else {
                run.clear();
            }
        }
        if run.len() > 1 {
            out.push(run);
        }
    };
    for i in 0..count {
        let s = (i as f64 + 0.5) / count as f64;
        if matches!(dir, IsoDirection::Both | IsoDirection::U) {
            let u = iu.lerp(s);
            trace(&|t| Vec2::new(u, iv.lerp(t)));
        }
        if matches!(dir, IsoDirection::Both | IsoDirection::V) {
            let v = iv.lerp(s);
            trace(&|t| Vec2::new(iu.lerp(t), v));
        }
    }
    out
}

/// A curvature comb along an edge: `density` teeth from points on the edge,
/// each along the curvature vector reversed (away from the centre of
/// curvature) and as long as the curvature times `scale`, and the envelope
/// through the tips.
pub struct Comb {
    /// Teeth: foot on the edge, tip.
    pub teeth: Vec<(Point3, Point3)>,
    /// The tips in order.
    pub envelope: Vec<Point3>,
    /// The largest curvature along the edge (1/mm).
    pub max_curvature: f64,
}

/// The comb of edge `edge` with `density` teeth whose tips are
/// `scale · κ` from the edge.
pub fn edge_comb(body: &Body, edge: EdgeId, density: usize, scale: f64) -> Option<Comb> {
    let e = body.edges.get(edge)?;
    let iv = e.interval;
    let n = density.max(2);
    let h = iv.length() * 1e-4;
    let mut teeth = Vec::with_capacity(n);
    let mut kmax: f64 = 0.0;
    for i in 0..n {
        let t = iv.lerp(i as f64 / (n - 1) as f64);
        let (t0, t1) = ((t - h).max(iv.t0), (t + h).min(iv.t1));
        let tm = 0.5 * (t0 + t1);
        let (p0, pm, p1) = (e.curve.eval(t0), e.curve.eval(tm), e.curve.eval(t1));
        let dt = 0.5 * (t1 - t0);
        let d1 = (p1 - p0) / (2.0 * dt);
        let d2 = (p1 - pm * 2.0 + p0) / (dt * dt);
        let speed2 = d1.length_squared();
        let foot = e.curve.eval(t);
        if speed2 <= f64::MIN_POSITIVE {
            teeth.push((foot, foot));
            continue;
        }
        let tangent = d1 / speed2.sqrt();
        let kvec = (d2 - tangent * d2.dot(tangent)) / speed2;
        kmax = kmax.max(kvec.length());
        teeth.push((foot, foot - kvec * scale));
    }
    let envelope = teeth.iter().map(|t| t.1).collect();
    Some(Comb {
        teeth,
        envelope,
        max_curvature: kmax,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::{box_body, cylinder_body};
    use crate::section::tests::sphere_body;
    use crate::tessellate;
    use cad_geom::TessTol;
    use cad_math::{Frame, Tolerance};

    fn fine() -> TessTol {
        TessTol {
            chord: 0.01,
            angle: 8f64.to_radians(),
            max_len: 0.0,
        }
    }

    #[test]
    fn a_sphere_is_convex_with_one_over_r_everywhere() {
        let s = sphere_body(Point3::ZERO, 4.0);
        let m = tessellate(&s, &fine());
        for (lo, hi) in curvatures(&s, &m).into_iter().flatten() {
            assert!(
                (lo - 0.25).abs() < 1e-6 && (hi - 0.25).abs() < 1e-6,
                "{lo} {hi}"
            );
        }
    }

    #[test]
    fn a_cylinder_curves_one_way_and_its_caps_are_flat() {
        let c = cylinder_body(Frame::IDENTITY, 5.0, 10.0, 0, Tolerance::default()).unwrap();
        let m = tessellate(&c, &fine());
        let k = curvatures(&c, &m);
        let mut side = 0;
        for (fm, ks) in m.faces.iter().zip(&k) {
            let f = &c.faces[fm.face.unwrap()];
            for (lo, hi) in ks {
                if matches!(f.surface, cad_geom::Surface::Cylinder(_)) {
                    assert!(lo.abs() < 1e-9 && (hi - 0.2).abs() < 1e-6, "{lo} {hi}");
                    side += 1;
                } else {
                    assert!(lo.abs() < 1e-12 && hi.abs() < 1e-12);
                }
            }
        }
        assert!(side > 0);
    }

    #[test]
    fn draft_of_a_box_is_ninety_on_top_and_zero_on_the_sides() {
        let b = box_body(
            Point3::ZERO,
            Point3::new(10.0, 10.0, 10.0),
            0,
            Tolerance::default(),
        )
        .unwrap();
        let m = tessellate(&b, &fine());
        let angles = draft_angles(&m, Vec3::Z);
        let mut seen = [false; 3];
        for (fm, a) in m.faces.iter().zip(angles) {
            let n = fm.normals[0];
            let want = if n.z > 0.5 {
                seen[0] = true;
                90.0
            } else if n.z < -0.5 {
                seen[1] = true;
                -90.0
            } else {
                seen[2] = true;
                0.0
            };
            assert!(a.iter().all(|x| (x - want).abs() < 1e-9));
        }
        assert_eq!(seen, [true; 3]);
    }

    #[test]
    fn the_inside_of_a_cup_is_hidden_from_below() {
        // An L-shaped block: the inner corner's floor is reachable from
        // above, not from below; the top of the tall part from above.
        let a = box_body(
            Point3::ZERO,
            Point3::new(10.0, 10.0, 2.0),
            0,
            Tolerance::default(),
        )
        .unwrap();
        let m = tessellate(&a, &fine());
        let up = accessible(&m, Vec3::Z);
        let down = accessible(&m, -Vec3::Z);
        for ((fm, u), d) in m.faces.iter().zip(&up).zip(&down) {
            let n = fm.normals[0];
            if n.z > 0.5 {
                assert!(u.iter().all(|x| *x) && d.iter().all(|x| !*x));
            }
            if n.z < -0.5 {
                assert!(d.iter().all(|x| *x) && u.iter().all(|x| !*x));
            }
        }
    }

    #[test]
    fn a_plane_through_a_box_gives_one_square_loop_and_its_cap() {
        let b = box_body(
            Point3::ZERO,
            Point3::new(10.0, 20.0, 30.0),
            0,
            Tolerance::default(),
        )
        .unwrap();
        let m = tessellate(&b, &fine());
        let plane = Plane::new(Point3::new(0.0, 0.0, 15.0), Vec3::Z);
        let loops = mesh_section(&m, &plane);
        assert_eq!(loops.len(), 1);
        let l = &loops[0];
        assert!(l[0].distance(l[l.len() - 1]) < 1e-9, "closed");
        let cap = section_cap(&loops, &plane);
        let area: f64 = cap
            .iter()
            .map(|t| 0.5 * (t[1] - t[0]).cross(t[2] - t[0]).length())
            .sum();
        assert!((area - 200.0).abs() < 1e-6, "{area}");
    }

    #[test]
    fn a_cap_fills_many_loops_and_leaves_the_holes_open() {
        let plane = Plane::new(Point3::ZERO, Vec3::Z);
        let square = |x: f64, y: f64, s: f64| -> Vec<Point3> {
            vec![
                Point3::new(x, y, 0.0),
                Point3::new(x + s, y, 0.0),
                Point3::new(x + s, y + s, 0.0),
                Point3::new(x, y + s, 0.0),
                Point3::new(x, y, 0.0),
            ]
        };
        // A 100 square with a 20 square hole, an island of 10, and 300
        // islands of 1: 9600 + 100 + 300.
        let mut loops = vec![
            square(0.0, 0.0, 100.0),
            square(40.0, 40.0, 20.0),
            square(200.0, 0.0, 10.0),
        ];
        for i in 0..300 {
            loops.push(square(300.0 + 3.0 * i as f64, 0.0, 1.0));
        }
        let area: f64 = section_cap(&loops, &plane)
            .iter()
            .map(|t| 0.5 * (t[1] - t[0]).cross(t[2] - t[0]).length())
            .sum();
        assert!((area - 10_000.0).abs() < 1e-6, "{area}");
    }

    #[test]
    fn isocurves_cover_a_cylinder_side() {
        let c = cylinder_body(Frame::IDENTITY, 5.0, 10.0, 0, Tolerance::default()).unwrap();
        let m = tessellate(&c, &fine());
        let side = c
            .faces
            .iter()
            .find(|(_, f)| matches!(f.surface, cad_geom::Surface::Cylinder(_)))
            .map(|(id, _)| id)
            .unwrap();
        let lines = isocurves(&c, &m, side, IsoDirection::Both, 4);
        assert!(lines.len() >= 8, "{}", lines.len());
        for l in &lines {
            for p in l {
                let r = (p.x * p.x + p.y * p.y).sqrt();
                assert!((r - 5.0).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn the_comb_of_a_circle_is_even() {
        let c = cylinder_body(Frame::IDENTITY, 5.0, 10.0, 0, Tolerance::default()).unwrap();
        let (eid, _) = c
            .edges
            .iter()
            .find(|(_, e)| matches!(e.curve, cad_geom::Curve3::Circle(_)))
            .unwrap();
        let comb = edge_comb(&c, eid, 12, 10.0).unwrap();
        assert!(
            (comb.max_curvature - 0.2).abs() < 1e-4,
            "{}",
            comb.max_curvature
        );
        for (foot, tip) in &comb.teeth {
            assert!((foot.distance(*tip) - 2.0).abs() < 1e-3);
            // Away from the axis.
            let r = |p: &Point3| (p.x * p.x + p.y * p.y).sqrt();
            assert!(r(tip) > r(foot));
        }
    }
}

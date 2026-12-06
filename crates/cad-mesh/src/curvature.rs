//! Vertex normals and principal curvatures.
//!
//! Curvature follows Rusinkiewicz, "Estimating curvatures and their
//! derivatives on triangle meshes" (3DPVT 2004): on each triangle the second
//! fundamental form is fitted by least squares to how the vertex normals
//! change along its three edges; every vertex then averages the tensors of
//! its triangles, each turned into the vertex's tangent frame and weighted by
//! the vertex's (mixed Voronoi) share of the triangle's area. The estimate
//! uses only the one-ring, works on irregular triangles, and optional
//! smoothing passes average the tensors over neighbours for noisy scans.
//!
//! The fit uses Max-weighted vertex normals ([`vertex_normals_max`], exact
//! for vertices on a sphere), which keeps it within a few percent on
//! irregular triangulations; [`vertex_normals`] gives the angle-weighted
//! normals other code wants.
//!
//! Sign convention: with normals pointing out, a convex surface has positive
//! curvature (a sphere of radius `r` has `k_max = k_min = 1 / r`).

use crate::Mesh;
use crate::topology::MeshTopology;
use cad_math::Vec3;
use rayon::prelude::*;

/// Settings for [`curvature`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CurvatureOptions {
    /// Passes averaging each vertex's curvature tensor with its neighbours'
    /// (area weighted). 0 for clean meshes; 1-3 for scans.
    pub smoothing: u32,
}

/// Per-vertex curvature of a mesh (`f32`, one entry per vertex).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Curvature {
    /// Unit normals the curvature was fitted with ([`vertex_normals_max`];
    /// [`vertex_normals`] gives angle-weighted ones).
    pub normals: Vec<[f32; 3]>,
    /// Larger principal curvature, 1/mm.
    pub k_max: Vec<f32>,
    /// Smaller principal curvature, 1/mm (`k_min <= k_max`).
    pub k_min: Vec<f32>,
    /// Unit tangent direction of `k_max`.
    pub dir_max: Vec<[f32; 3]>,
    /// Unit tangent direction of `k_min` (normal × `dir_max`).
    pub dir_min: Vec<[f32; 3]>,
    /// Mixed Voronoi area of each vertex, mm² (they sum to the mesh area).
    pub areas: Vec<f32>,
}

impl Curvature {
    /// Mean curvature `(k_max + k_min) / 2`.
    pub fn mean(&self, v: u32) -> f64 {
        0.5 * (self.k_max[v as usize] as f64 + self.k_min[v as usize] as f64)
    }

    /// Gaussian curvature `k_max * k_min`.
    pub fn gaussian(&self, v: u32) -> f64 {
        self.k_max[v as usize] as f64 * self.k_min[v as usize] as f64
    }

    /// Curvedness `sqrt((k_max² + k_min²) / 2)` (Koenderink): how strongly
    /// the surface bends, whatever its shape.
    pub fn curvedness(&self, v: u32) -> f64 {
        let (a, b) = (self.k_max[v as usize] as f64, self.k_min[v as usize] as f64);
        (0.5 * (a * a + b * b)).sqrt()
    }

    /// Shape index in [-1, 1] (Koenderink): 1 a cap, 0.5 a ridge, 0 a
    /// saddle, -0.5 a valley, -1 a cup; 0 where the surface is flat.
    pub fn shape_index(&self, v: u32) -> f64 {
        let (a, b) = (self.k_max[v as usize] as f64, self.k_min[v as usize] as f64);
        if a == b {
            return if a > 0.0 {
                1.0
            } else if a < 0.0 {
                -1.0
            } else {
                0.0
            };
        }
        std::f64::consts::FRAC_2_PI * ((a + b) / (a - b)).atan()
    }

    /// Mean curvature of every vertex.
    pub fn mean_all(&self) -> Vec<f32> {
        self.k_max
            .iter()
            .zip(&self.k_min)
            .map(|(a, b)| 0.5 * (a + b))
            .collect()
    }

    /// Gaussian curvature of every vertex.
    pub fn gaussian_all(&self) -> Vec<f32> {
        self.k_max
            .iter()
            .zip(&self.k_min)
            .map(|(a, b)| a * b)
            .collect()
    }

    /// Normal of vertex `v` in `f64`.
    pub fn normal(&self, v: u32) -> Vec3 {
        to_vec3(self.normals[v as usize])
    }
}

#[inline]
pub(crate) fn to_vec3(p: [f32; 3]) -> Vec3 {
    Vec3::new(p[0] as f64, p[1] as f64, p[2] as f64)
}

#[inline]
pub(crate) fn to_f32(v: Vec3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

/// Angle-weighted unit vertex normals (Thürmer and Wüthrich): each
/// triangle's normal counts with its angle at the vertex, so the result does
/// not depend on how the surface around a vertex is split into triangles.
/// An unused or fully degenerate vertex gets +Z.
pub fn vertex_normals(mesh: &Mesh, topo: &MeshTopology) -> Vec<Vec3> {
    (0..mesh.positions.len() as u32)
        .into_par_iter()
        .map(|v| {
            let mut n = Vec3::ZERO;
            for &c in topo.vertex_corners(v) {
                let tri = mesh.triangles[(c / 3) as usize];
                let k = (c % 3) as usize;
                let p0 = mesh.point(tri[k]);
                let e1 = mesh.point(tri[(k + 1) % 3]) - p0;
                let e2 = mesh.point(tri[(k + 2) % 3]) - p0;
                let cr = e1.cross(e2);
                let len = cr.length();
                if len > 0.0 {
                    n += cr * (len.atan2(e1.dot(e2)) / len);
                }
            }
            n.try_normalize().unwrap_or(Vec3::Z)
        })
        .collect()
}

/// Unit vertex normals with Max's weights ("Weights for computing vertex
/// normals from facet normals", 1999): each triangle's normal divided by the
/// squared lengths of its two edges at the vertex. Exact for vertices on a
/// sphere, so it is what the curvature fit uses.
pub fn vertex_normals_max(mesh: &Mesh, topo: &MeshTopology) -> Vec<Vec3> {
    (0..mesh.positions.len() as u32)
        .into_par_iter()
        .map(|v| {
            let mut n = Vec3::ZERO;
            for &c in topo.vertex_corners(v) {
                let tri = mesh.triangles[(c / 3) as usize];
                let k = (c % 3) as usize;
                let p0 = mesh.point(tri[k]);
                let e1 = mesh.point(tri[(k + 1) % 3]) - p0;
                let e2 = mesh.point(tri[(k + 2) % 3]) - p0;
                let d = e1.length_squared() * e2.length_squared();
                if d > 0.0 {
                    n += e1.cross(e2) / d;
                }
            }
            n.try_normalize().unwrap_or(Vec3::Z)
        })
        .collect()
}

/// The vertices' shares of a triangle's area (Meyer et al. mixed Voronoi
/// areas, as computed in trimesh2): Voronoi regions for acute triangles,
/// half / quarter splits for obtuse ones.
pub(crate) fn corner_areas(p: [Vec3; 3]) -> [f64; 3] {
    let e = [p[2] - p[1], p[0] - p[2], p[1] - p[0]];
    let area = 0.5 * e[0].cross(e[1]).length();
    if area <= 0.0 {
        return [0.0; 3];
    }
    let l2 = [
        e[0].length_squared(),
        e[1].length_squared(),
        e[2].length_squared(),
    ];
    let bcw = [
        l2[0] * (l2[1] + l2[2] - l2[0]),
        l2[1] * (l2[2] + l2[0] - l2[1]),
        l2[2] * (l2[0] + l2[1] - l2[2]),
    ];
    let mut ca = [0.0; 3];
    if bcw[0] <= 0.0 {
        ca[1] = -0.25 * l2[2] * area / e[0].dot(e[2]);
        ca[2] = -0.25 * l2[1] * area / e[0].dot(e[1]);
        ca[0] = area - ca[1] - ca[2];
    } else if bcw[1] <= 0.0 {
        ca[2] = -0.25 * l2[0] * area / e[1].dot(e[0]);
        ca[0] = -0.25 * l2[2] * area / e[1].dot(e[2]);
        ca[1] = area - ca[2] - ca[0];
    } else if bcw[2] <= 0.0 {
        ca[0] = -0.25 * l2[1] * area / e[2].dot(e[1]);
        ca[1] = -0.25 * l2[0] * area / e[2].dot(e[0]);
        ca[2] = area - ca[0] - ca[1];
    } else {
        let scale = 0.5 * area / (bcw[0] + bcw[1] + bcw[2]);
        for j in 0..3 {
            ca[j] = scale * (bcw[(j + 1) % 3] + bcw[(j + 2) % 3]);
        }
    }
    if ca.iter().any(|a| !a.is_finite()) {
        return [area / 3.0; 3];
    }
    ca
}

/// A curvature tensor `[[ku, kuv], [kuv, kv]]` in the tangent frame
/// `(u, v)`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tensor {
    pub u: Vec3,
    pub v: Vec3,
    pub k: [f64; 3],
}

/// The second fundamental form of a triangle fitted to the change of its
/// vertex normals `n` along its edges, in the triangle's own frame.
pub(crate) fn face_tensor(p: [Vec3; 3], n: [Vec3; 3]) -> Option<Tensor> {
    let e = [p[2] - p[1], p[0] - p[2], p[1] - p[0]];
    let t = e[0].try_normalize()?;
    let nf = e[0].cross(e[1]);
    let b = nf.cross(t).try_normalize()?;
    let (mut w00, mut w01, mut w22) = (0.0, 0.0, 0.0);
    let mut m = [0.0; 3];
    for j in 0..3 {
        let u = e[j].dot(t);
        let v = e[j].dot(b);
        w00 += u * u;
        w01 += u * v;
        w22 += v * v;
        let dn = n[(j + 2) % 3] - n[(j + 1) % 3];
        let (dnu, dnv) = (dn.dot(t), dn.dot(b));
        m[0] += dnu * u;
        m[1] += dnu * v + dnv * u;
        m[2] += dnv * v;
    }
    let w = cad_math::DMat3::from_cols(
        Vec3::new(w00, w01, 0.0),
        Vec3::new(w01, w00 + w22, w01),
        Vec3::new(0.0, w01, w22),
    );
    let det = w.determinant();
    let scale = w00 + w22;
    if det.is_nan() || det.abs() <= 1e-12 * scale * scale * scale {
        return None;
    }
    let x = w.inverse() * Vec3::from_array(m);
    Some(Tensor {
        u: t,
        v: b,
        k: [x.x, x.y, x.z],
    })
}

/// Turns the frame `(u, v)` about the axis perpendicular to both normals so
/// its normal becomes `new_norm` (trimesh2 `rot_coord_sys`).
fn rot_coord_sys(u: Vec3, v: Vec3, new_norm: Vec3) -> (Vec3, Vec3) {
    let old_norm = u.cross(v);
    let ndot = old_norm.dot(new_norm);
    if ndot <= -1.0 {
        return (-u, -v);
    }
    let perp_old = new_norm - old_norm * ndot;
    let dperp = (old_norm + new_norm) * (1.0 / (1.0 + ndot));
    (u - dperp * u.dot(perp_old), v - dperp * v.dot(perp_old))
}

/// Re-expresses tensor `t` in the frame `(nu, nv)` (trimesh2 `proj_curv`).
pub(crate) fn project_tensor(t: &Tensor, nu: Vec3, nv: Vec3) -> [f64; 3] {
    let (ru, rv) = rot_coord_sys(nu, nv, t.u.cross(t.v));
    let (u1, v1) = (ru.dot(t.u), ru.dot(t.v));
    let (u2, v2) = (rv.dot(t.u), rv.dot(t.v));
    let [ku, kuv, kv] = t.k;
    [
        ku * u1 * u1 + kuv * (2.0 * u1 * v1) + kv * v1 * v1,
        ku * u1 * u2 + kuv * (u1 * v2 + u2 * v1) + kv * v1 * v2,
        ku * u2 * u2 + kuv * (2.0 * u2 * v2) + kv * v2 * v2,
    ]
}

/// Principal curvatures `(k_max, k_min, dir_max, dir_min)` of tensor `t`
/// whose frame lies in the tangent plane of `normal`.
fn diagonalize(t: &Tensor, normal: Vec3) -> (f64, f64, Vec3, Vec3) {
    let (ru, rv) = rot_coord_sys(t.u, t.v, normal);
    let [ku, kuv, kv] = t.k;
    let (mut c, mut s, mut tt) = (1.0, 0.0, 0.0);
    if kuv != 0.0 {
        let h = 0.5 * (kv - ku) / kuv;
        tt = if h < 0.0 {
            1.0 / (h - (1.0 + h * h).sqrt())
        } else {
            1.0 / (h + (1.0 + h * h).sqrt())
        };
        c = 1.0 / (1.0 + tt * tt).sqrt();
        s = tt * c;
    }
    let mut k1 = ku - tt * kuv;
    let mut k2 = kv + tt * kuv;
    let mut d1 = ru * c - rv * s;
    if k1 < k2 {
        std::mem::swap(&mut k1, &mut k2);
        d1 = ru * s + rv * c;
    }
    let d1 = d1.try_normalize().unwrap_or(ru);
    (k1, k2, d1, normal.cross(d1))
}

/// A tangent frame `(u, v)` at a vertex with normal `n`, `u` along `hint`
/// projected into the tangent plane.
fn tangent_frame(n: Vec3, hint: Vec3) -> (Vec3, Vec3) {
    let u = hint
        .cross(n)
        .try_normalize()
        .unwrap_or_else(|| n.any_orthonormal_vector());
    (u, n.cross(u))
}

/// Curvature of every vertex of `mesh` (see the module documentation).
pub fn curvature(mesh: &Mesh, topo: &MeshTopology, opts: &CurvatureOptions) -> Curvature {
    let nv = mesh.positions.len();
    let normals = vertex_normals_max(mesh, topo);
    // Per-vertex tensor in the vertex frame, and the vertex area.
    let mut tensors: Vec<(Tensor, f64)> = (0..nv as u32)
        .into_par_iter()
        .map(|v| {
            let n = normals[v as usize];
            let corners = topo.vertex_corners(v);
            let hint = corners
                .first()
                .map(|&c| {
                    let tri = mesh.triangles[(c / 3) as usize];
                    mesh.point(tri[((c % 3 + 1) % 3) as usize]) - mesh.point(v)
                })
                .unwrap_or(Vec3::X);
            let (u, w) = tangent_frame(n, hint);
            let mut k = [0.0; 3];
            let (mut wsum, mut area) = (0.0, 0.0);
            for &c in corners {
                let tri = mesh.triangles[(c / 3) as usize];
                let p = tri.map(|i| mesh.point(i));
                let ca = corner_areas(p)[(c % 3) as usize];
                area += ca;
                let Some(ft) = face_tensor(p, tri.map(|i| normals[i as usize])) else {
                    continue;
                };
                let pk = project_tensor(&ft, u, w);
                for j in 0..3 {
                    k[j] += ca * pk[j];
                }
                wsum += ca;
            }
            if wsum > 0.0 {
                for x in &mut k {
                    *x /= wsum;
                }
            }
            (Tensor { u, v: w, k }, area)
        })
        .collect();
    for _ in 0..opts.smoothing {
        tensors = (0..nv as u32)
            .into_par_iter()
            .map(|v| {
                let (own, area) = tensors[v as usize];
                let mut k = own.k.map(|x| x * area);
                let mut wsum = area;
                for &o in topo.vertex_neighbors(v) {
                    let (t, a) = &tensors[o as usize];
                    let pk = project_tensor(t, own.u, own.v);
                    for j in 0..3 {
                        k[j] += a * pk[j];
                    }
                    wsum += a;
                }
                if wsum > 0.0 {
                    for x in &mut k {
                        *x /= wsum;
                    }
                }
                (Tensor { k, ..own }, area)
            })
            .collect();
    }
    let per_vertex: Vec<_> = tensors
        .par_iter()
        .zip(normals.par_iter())
        .map(|((t, a), n)| {
            let (k1, k2, d1, d2) = diagonalize(t, *n);
            (
                to_f32(*n),
                k1 as f32,
                k2 as f32,
                to_f32(d1),
                to_f32(d2),
                *a as f32,
            )
        })
        .collect();
    let mut out = Curvature {
        normals: Vec::with_capacity(nv),
        k_max: Vec::with_capacity(nv),
        k_min: Vec::with_capacity(nv),
        dir_max: Vec::with_capacity(nv),
        dir_min: Vec::with_capacity(nv),
        areas: Vec::with_capacity(nv),
    };
    for (n, k1, k2, d1, d2, a) in per_vertex {
        out.normals.push(n);
        out.k_max.push(k1);
        out.k_min.push(k2);
        out.dir_max.push(d1);
        out.dir_min.push(d2);
        out.areas.push(a);
    }
    out
}

impl Mesh {
    /// Curvature of every vertex (see [`curvature`]).
    pub fn curvature(&self, topo: &MeshTopology, opts: &CurvatureOptions) -> Curvature {
        curvature(self, topo, opts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{Lcg, grid, icosphere, tube, uv_sphere};

    fn rel(a: f64, b: f64) -> f64 {
        (a - b).abs() / b.abs()
    }

    #[test]
    fn a_sphere_curves_by_one_over_its_radius_everywhere() {
        let r = 10.0;
        for m in [icosphere(r, 4), uv_sphere(r, 64, 32)] {
            let topo = m.topology();
            let c = curvature(&m, &topo, &CurvatureOptions::default());
            let mut worst: f64 = 0.0;
            for v in 0..m.vertex_count() as u32 {
                worst = worst
                    .max(rel(c.k_max[v as usize] as f64, 1.0 / r))
                    .max(rel(c.k_min[v as usize] as f64, 1.0 / r))
                    .max(rel(c.gaussian(v), 1.0 / (r * r)) / 2.0);
                let n = c.normal(v);
                assert!(n.dot(m.point(v).normalize()) > 0.999);
            }
            assert!(worst < 0.05, "worst relative error {worst}");
            let area: f64 = c.areas.iter().map(|&a| a as f64).sum();
            assert!(rel(area, m.props().area) < 1e-4);
        }
    }

    #[test]
    fn a_jittered_sphere_is_still_estimated_within_five_percent() {
        let r = 5.0;
        let mut m = icosphere(r, 4);
        let mut rng = Lcg(7);
        // Move every vertex along the surface by up to 30 % of an edge.
        let edge = 0.27;
        for p in &mut m.positions {
            let v = to_vec3(*p);
            let (u, w) = tangent_frame(v.normalize(), Vec3::X);
            let d = u * (rng.next_f64() - 0.5) + w * (rng.next_f64() - 0.5);
            *p = to_f32((v + d * (0.6 * edge)).normalize() * r);
        }
        let topo = m.topology();
        let c = curvature(&m, &topo, &CurvatureOptions::default());
        let mut errors: Vec<f64> = (0..m.vertex_count() as u32)
            .map(|v| rel(c.mean(v), 1.0 / r))
            .collect();
        errors.sort_by(f64::total_cmp);
        let p95 = errors[errors.len() * 95 / 100];
        assert!(p95 < 0.05, "95th percentile error {p95}");
        // Smoothing pulls the worst vertices in.
        let s = curvature(&m, &topo, &CurvatureOptions { smoothing: 2 });
        let worst = (0..m.vertex_count() as u32)
            .map(|v| rel(s.mean(v), 1.0 / r))
            .fold(0.0, f64::max);
        assert!(worst < 0.05, "worst smoothed error {worst}");
    }

    #[test]
    fn a_cylinder_curves_around_and_not_along() {
        let (r, h) = (4.0, 20.0);
        let (nu, nv) = (64, 40);
        let m = tube(r, h, nu, nv);
        let topo = m.topology();
        let c = curvature(&m, &topo, &CurvatureOptions::default());
        for v in 0..m.vertex_count() as u32 {
            let ring = v / nu;
            if ring < 2 || ring > nv - 2 {
                continue;
            }
            let i = v as usize;
            assert!(
                rel(c.k_max[i] as f64, 1.0 / r) < 0.05,
                "k_max {}",
                c.k_max[i]
            );
            assert!((c.k_min[i] as f64).abs() < 0.05 / r, "k_min {}", c.k_min[i]);
            assert!(rel(c.mean(v), 0.5 / r) < 0.05);
            assert!(c.gaussian(v).abs() < 0.05 / (r * r));
            // Bends around the axis, straight along it.
            assert!(c.dir_max[i][2].abs() < 0.05, "dir_max {:?}", c.dir_max[i]);
            assert!(c.dir_min[i][2].abs() > 0.99, "dir_min {:?}", c.dir_min[i]);
            assert!((c.shape_index(v) - 0.5).abs() < 0.05);
        }
    }

    #[test]
    fn angle_weighted_normals_do_not_depend_on_the_triangulation() {
        // Each cube corner sees 90° of each of its three faces, however the
        // faces are split into triangles.
        let m = Mesh::from_soup(&crate::tests::cube_soup());
        let topo = m.topology();
        let n = vertex_normals(&m, &topo);
        for v in 0..8 {
            let expect = (m.point(v) - Vec3::splat(0.5)).normalize();
            assert!(
                n[v as usize].dot(expect) > 1.0 - 1e-12,
                "{v}: {:?}",
                n[v as usize]
            );
        }
    }

    #[test]
    fn a_plane_is_flat_and_an_inside_out_sphere_is_concave() {
        let m = grid(6, 6, 1.0);
        let topo = m.topology();
        let c = curvature(&m, &topo, &CurvatureOptions::default());
        assert!(c.k_max.iter().chain(&c.k_min).all(|k| k.abs() < 1e-9));
        assert!(c.normals.iter().all(|n| n[2] > 0.999));
        let m = icosphere(2.0, 3).reversed();
        let topo = m.topology();
        let c = curvature(&m, &topo, &CurvatureOptions::default());
        assert!((0..m.vertex_count() as u32).all(|v| rel(c.mean(v), -0.5) < 0.05));
    }
}

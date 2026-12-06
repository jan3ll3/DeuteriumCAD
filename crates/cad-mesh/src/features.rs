//! Sharp edges, feature lines and per-vertex feature scores.
//!
//! A sharp edge is one whose two triangles turn by more than an angle.
//! Sharp edges on a scan are broken and noisy, so [`feature_lines`] closes
//! short gaps along weaker edges that continue a line (hysteresis, as in
//! Canny edge detection), drops short dangling or isolated chains, and
//! returns the lines as ordered vertex chains split at junctions.
//! [`vertex_sharpness`] and [`saliency`] give per-vertex scores for
//! segmentation.

use crate::Mesh;
use crate::curvature::Curvature;
use crate::topology::{MeshTopology, NONE};
use cad_math::Vec3;
use rayon::prelude::*;

/// Unit normal of triangle `t` (zero when degenerate).
pub(crate) fn triangle_normal(mesh: &Mesh, t: u32) -> Vec3 {
    let [a, b, c] = mesh.corners(t as usize);
    (b - a).cross(c - a).try_normalize().unwrap_or(Vec3::ZERO)
}

/// Signed dihedral angle of every edge, radians: 0 where the two triangles
/// are coplanar, positive where the surface folds outwards (a convex edge),
/// negative inwards (a concave edge). NaN on open and non-manifold edges
/// and next to degenerate triangles.
pub fn dihedral_angles(mesh: &Mesh, topo: &MeshTopology) -> Vec<f32> {
    (0..topo.edge_count() as u32)
        .into_par_iter()
        .map(|e| {
            let hes = topo.edge_half_edges(e);
            if hes.len() != 2 {
                return f32::NAN;
            }
            let (t0, t1) = (hes[0] / 3, hes[1] / 3);
            let (n0, n1) = (triangle_normal(mesh, t0), triangle_normal(mesh, t1));
            if n0 == Vec3::ZERO || n1 == Vec3::ZERO {
                return f32::NAN;
            }
            let angle = n0.dot(n1).clamp(-1.0, 1.0).acos();
            // The far corner of the second triangle below the first's plane:
            // convex.
            let [a, b] = topo.edge(e);
            let far = topo.triangles()[t1 as usize]
                .into_iter()
                .find(|&v| v != a && v != b)
                .unwrap_or(a);
            let below = n0.dot(mesh.point(far) - mesh.point(a)) < 0.0;
            (if below { angle } else { -angle }) as f32
        })
        .collect()
}

/// Edges whose triangles turn by more than `angle` radians (either way).
/// Non-manifold edges count as sharp; open edges do not.
pub fn sharp_edges(mesh: &Mesh, topo: &MeshTopology, angle: f64) -> Vec<bool> {
    let d = dihedral_angles(mesh, topo);
    (0..topo.edge_count() as u32)
        .map(|e| {
            let a = d[e as usize];
            if a.is_nan() {
                topo.edge_valence(e) > 2
            } else {
                a.abs() as f64 > angle
            }
        })
        .collect()
}

/// Settings for [`feature_lines`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FeatureOptions {
    /// Dihedral angle above which an edge is sharp, radians.
    pub angle: f64,
    /// Weaker angle an edge needs to bridge a gap in a line, radians.
    pub weak_angle: f64,
    /// Longest gap closed, in edges.
    pub max_gap: u32,
    /// Chains shorter than this (mm) with a free end, or closed and on their
    /// own, are dropped; `0` picks four times the mean edge length.
    pub min_length: f64,
}

impl Default for FeatureOptions {
    fn default() -> Self {
        Self {
            angle: 40f64.to_radians(),
            weak_angle: 20f64.to_radians(),
            max_gap: 3,
            min_length: 0.0,
        }
    }
}

/// A chain of feature edges.
#[derive(Clone, Debug, PartialEq)]
pub struct FeatureLine {
    /// Vertices in order (the first is repeated at the end of a closed
    /// line, so `vertices.len() == edges.len() + 1`).
    pub vertices: Vec<u32>,
    /// Edges in order.
    pub edges: Vec<u32>,
    /// The line is a loop.
    pub closed: bool,
    /// Length, mm.
    pub length: f64,
}

/// The result of [`feature_lines`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeatureSet {
    /// Per edge: part of a feature line.
    pub edges: Vec<bool>,
    /// The lines, split where three or more meet.
    pub lines: Vec<FeatureLine>,
}

impl FeatureSet {
    /// Number of feature edges at each vertex (0: smooth, 2: on a line,
    /// 1 or 3+: a line end or a corner).
    pub fn vertex_degrees(&self, topo: &MeshTopology) -> Vec<u32> {
        let mut deg = vec![0u32; topo.vertex_count()];
        for (e, &f) in self.edges.iter().enumerate() {
            if f {
                let [a, b] = topo.edge(e as u32);
                deg[a as usize] += 1;
                deg[b as usize] += 1;
            }
        }
        deg
    }
}

/// Feature lines of a mesh: sharp edges, short gaps along weaker edges
/// closed, small clusters and short stray chains dropped, chained into
/// lines.
pub fn feature_lines(mesh: &Mesh, topo: &MeshTopology, opts: &FeatureOptions) -> FeatureSet {
    let dihedral = dihedral_angles(mesh, topo);
    let mut feat: Vec<bool> = (0..topo.edge_count())
        .map(|e| {
            let a = dihedral[e];
            if a.is_nan() {
                topo.edge_valence(e as u32) > 2
            } else {
                a.abs() as f64 > opts.angle
            }
        })
        .collect();
    let mut deg = vec![0u32; topo.vertex_count()];
    recount(topo, &feat, &mut deg);
    close_gaps(mesh, topo, &dihedral, opts, &mut feat, &mut deg);
    let min_length = if opts.min_length > 0.0 {
        opts.min_length
    } else {
        4.0 * mean_edge_length(mesh, topo)
    };
    drop_small_clusters(mesh, topo, &mut feat, min_length);
    recount(topo, &feat, &mut deg);
    // Drop short chains that end freely (or loop on their own), repeatedly:
    // removing a spur can leave another one behind.
    for _ in 0..8 {
        let lines = chain(mesh, topo, &feat, &deg);
        let mut changed = false;
        for l in &lines {
            let free = l.closed && l.vertices.iter().all(|&v| deg[v as usize] == 2)
                || deg[l.vertices[0] as usize] == 1
                || deg[*l.vertices.last().unwrap() as usize] == 1;
            if free && l.length < min_length {
                for &e in &l.edges {
                    feat[e as usize] = false;
                }
                changed = true;
            }
        }
        recount(topo, &feat, &mut deg);
        if !changed {
            break;
        }
    }
    let lines = chain(mesh, topo, &feat, &deg);
    FeatureSet { edges: feat, lines }
}

/// Feature edges at each vertex.
fn recount(topo: &MeshTopology, feat: &[bool], deg: &mut [u32]) {
    deg.iter_mut().for_each(|d| *d = 0);
    for (e, &f) in feat.iter().enumerate() {
        if f {
            let [a, b] = topo.edge(e as u32);
            deg[a as usize] += 1;
            deg[b as usize] += 1;
        }
    }
}

/// Removes connected groups of feature edges whose total length is below
/// `min_length` (specks of noise, small tangles).
fn drop_small_clusters(mesh: &Mesh, topo: &MeshTopology, feat: &mut [bool], min_length: f64) {
    let nv = topo.vertex_count();
    let mut parent: Vec<u32> = (0..nv as u32).collect();
    fn find(parent: &mut [u32], mut x: u32) -> u32 {
        while parent[x as usize] != x {
            let p = parent[x as usize];
            parent[x as usize] = parent[p as usize];
            x = p;
        }
        x
    }
    for (e, &f) in feat.iter().enumerate() {
        if f {
            let [a, b] = topo.edge(e as u32);
            let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
            if ra != rb {
                parent[ra.max(rb) as usize] = ra.min(rb);
            }
        }
    }
    let mut length = vec![0.0; nv];
    for (e, &f) in feat.iter().enumerate() {
        if f {
            let [a, b] = topo.edge(e as u32);
            let r = find(&mut parent, a) as usize;
            length[r] += (mesh.point(a) - mesh.point(b)).length();
        }
    }
    for e in 0..feat.len() {
        if feat[e] {
            let [a, _] = topo.edge(e as u32);
            if length[find(&mut parent, a) as usize] < min_length {
                feat[e] = false;
            }
        }
    }
}

/// Mean edge length.
pub(crate) fn mean_edge_length(mesh: &Mesh, topo: &MeshTopology) -> f64 {
    let n = topo.edge_count();
    if n == 0 {
        return 0.0;
    }
    let sum: f64 = topo
        .edges()
        .par_chunks(65536)
        .map(|c| {
            c.iter()
                .map(|&[a, b]| (mesh.point(a) - mesh.point(b)).length())
                .sum::<f64>()
        })
        .collect::<Vec<_>>()
        .into_iter()
        .sum();
    sum / n as f64
}

/// Extends every line end along weak edges continuing its direction until
/// it meets another feature edge, within `max_gap` edges.
fn close_gaps(
    mesh: &Mesh,
    topo: &MeshTopology,
    dihedral: &[f32],
    opts: &FeatureOptions,
    feat: &mut [bool],
    deg: &mut [u32],
) {
    if opts.max_gap == 0 {
        return;
    }
    let mut path: Vec<(u32, u32)> = Vec::new();
    for v0 in 0..topo.vertex_count() as u32 {
        if deg[v0 as usize] != 1 {
            continue;
        }
        // Direction of the line arriving at the end.
        let Some(back) = topo
            .vertex_edges(v0)
            .iter()
            .position(|&e| feat[e as usize])
            .map(|i| topo.vertex_neighbors(v0)[i])
        else {
            continue;
        };
        let mut dir = (mesh.point(v0) - mesh.point(back))
            .try_normalize()
            .unwrap_or(Vec3::ZERO);
        let mut cur = v0;
        path.clear();
        let mut joined = false;
        for _ in 0..opts.max_gap {
            let mut best = (0.0, NONE, NONE);
            for (&w, &e) in topo
                .vertex_neighbors(cur)
                .iter()
                .zip(topo.vertex_edges(cur))
            {
                if feat[e as usize] || w == back || path.iter().any(|&(_, x)| x == w) {
                    continue;
                }
                let a = dihedral[e as usize];
                if a.is_nan() || (a.abs() as f64) < opts.weak_angle {
                    continue;
                }
                let d = (mesh.point(w) - mesh.point(cur))
                    .try_normalize()
                    .unwrap_or(Vec3::ZERO);
                let along = d.dot(dir);
                if along < 0.5 {
                    continue;
                }
                let score = along * a.abs() as f64;
                if score > best.0 {
                    best = (score, e, w);
                }
            }
            if best.1 == NONE {
                break;
            }
            path.push((best.1, best.2));
            let w = best.2;
            dir = (mesh.point(w) - mesh.point(cur))
                .try_normalize()
                .unwrap_or(dir);
            cur = w;
            if deg[w as usize] > 0 {
                joined = true;
                break;
            }
        }
        if joined {
            let mut a = v0;
            for &(e, w) in &path {
                feat[e as usize] = true;
                deg[a as usize] += 1;
                deg[w as usize] += 1;
                a = w;
            }
        }
    }
}

/// Splits the feature edges into chains between vertices whose degree is
/// not 2; what is left are loops.
fn chain(mesh: &Mesh, topo: &MeshTopology, feat: &[bool], deg: &[u32]) -> Vec<FeatureLine> {
    let mut used = vec![false; feat.len()];
    let mut lines = Vec::new();
    let walk = |start: u32, first_edge: u32, used: &mut Vec<bool>| {
        let mut line = FeatureLine {
            vertices: vec![start],
            edges: Vec::new(),
            closed: false,
            length: 0.0,
        };
        let (mut cur, mut e) = (start, first_edge);
        loop {
            used[e as usize] = true;
            let [a, b] = topo.edge(e);
            let next = if a == cur { b } else { a };
            line.length += (mesh.point(next) - mesh.point(cur)).length();
            line.edges.push(e);
            line.vertices.push(next);
            cur = next;
            if cur == start {
                line.closed = true;
                break;
            }
            if deg[cur as usize] != 2 {
                break;
            }
            match topo
                .vertex_edges(cur)
                .iter()
                .find(|&&x| feat[x as usize] && !used[x as usize])
            {
                Some(&x) => e = x,
                None => break,
            }
        }
        line
    };
    for v in 0..topo.vertex_count() as u32 {
        if deg[v as usize] == 0 || deg[v as usize] == 2 {
            continue;
        }
        for &e in topo.vertex_edges(v) {
            if feat[e as usize] && !used[e as usize] {
                lines.push(walk(v, e, &mut used));
            }
        }
    }
    // Loops: every vertex has degree 2.
    for v in 0..topo.vertex_count() as u32 {
        if deg[v as usize] != 2 {
            continue;
        }
        for &e in topo.vertex_edges(v) {
            if feat[e as usize] && !used[e as usize] {
                lines.push(walk(v, e, &mut used));
            }
        }
    }
    lines
}

/// The largest turn (absolute dihedral angle, radians) among the edges at
/// each vertex; open edges count as 0 and non-manifold ones as π.
pub fn vertex_sharpness(topo: &MeshTopology, dihedral: &[f32]) -> Vec<f32> {
    (0..topo.vertex_count() as u32)
        .into_par_iter()
        .map(|v| {
            topo.vertex_edges(v)
                .iter()
                .map(|&e| {
                    let a = dihedral[e as usize];
                    if a.is_nan() {
                        if topo.edge_valence(e) > 2 {
                            std::f32::consts::PI
                        } else {
                            0.0
                        }
                    } else {
                        a.abs()
                    }
                })
                .fold(0.0, f32::max)
        })
        .collect()
}

/// Averages `values` over each vertex and its neighbours, `passes` times.
pub(crate) fn diffuse(topo: &MeshTopology, values: &[f32], passes: u32) -> Vec<f32> {
    let mut cur = values.to_vec();
    for _ in 0..passes {
        cur = (0..topo.vertex_count() as u32)
            .into_par_iter()
            .map(|v| {
                let n = topo.vertex_neighbors(v);
                let s: f32 = n.iter().map(|&o| cur[o as usize]).sum();
                (cur[v as usize] + s) / (n.len() + 1) as f32
            })
            .collect();
    }
    cur
}

/// A per-vertex saliency score in [0, 1] (after Lee, Varshney and Jacobs,
/// "Mesh saliency", 2005): the difference between the curvedness averaged
/// over a small and over a large neighbourhood (`rings` diffusion passes,
/// the small one a quarter of that), divided by its 99th percentile.
/// High where the surface bends differently from its surroundings: ridges,
/// creases, holes, small bumps; low on planes, cylinders and spheres
/// whatever their size, which makes it a segmentation boundary cue.
pub fn saliency(topo: &MeshTopology, curvature: &Curvature, rings: u32) -> Vec<f32> {
    let rings = rings.max(2);
    let c: Vec<f32> = (0..topo.vertex_count() as u32)
        .map(|v| curvature.curvedness(v) as f32)
        .collect();
    let fine = diffuse(topo, &c, rings / 4);
    let coarse = diffuse(topo, &fine, rings - rings / 4);
    let s: Vec<f32> = fine
        .iter()
        .zip(&coarse)
        .map(|(a, b)| (a - b).abs())
        .collect();
    normalize_by_percentile(s, 0.99)
}

/// Divides by the given percentile and clamps to [0, 1].
pub(crate) fn normalize_by_percentile(mut s: Vec<f32>, p: f64) -> Vec<f32> {
    if s.is_empty() {
        return s;
    }
    let mut sorted = s.clone();
    let k = ((sorted.len() - 1) as f64 * p) as usize;
    let (_, &mut q, _) = sorted.select_nth_unstable_by(k, f32::total_cmp);
    let q = if q > 0.0 {
        q
    } else {
        s.iter().copied().fold(0.0, f32::max)
    };
    if q > 0.0 {
        for x in &mut s {
            *x = (*x / q).min(1.0);
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CurvatureOptions;
    use crate::tests::{cube_soup, grid, tube};
    use std::f64::consts::FRAC_PI_2;

    /// A cube of side 4 with every face split into a 4 x 4 grid.
    fn fine_cube() -> Mesh {
        let mut soup = Vec::new();
        let n = 4;
        let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
            ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
            ([0.0, 0.0, 4.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            ([0.0, 4.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
            ([4.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        ];
        for (o, u, v) in faces {
            let at = |i: u32, j: u32| {
                std::array::from_fn::<f32, 3, _>(|k| o[k] + u[k] * i as f32 + v[k] * j as f32)
            };
            for j in 0..n {
                for i in 0..n {
                    let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
                    soup.extend([a, b, c, a, c, d]);
                }
            }
        }
        Mesh::from_soup(&soup)
    }

    #[test]
    fn cube_edges_are_convex_right_angles_and_face_diagonals_flat() {
        let m = Mesh::from_soup(&cube_soup());
        let topo = m.topology();
        let d = dihedral_angles(&m, &topo);
        let sharp = d
            .iter()
            .filter(|a| (a.abs() as f64 - FRAC_PI_2).abs() < 1e-6)
            .count();
        assert_eq!(sharp, 12);
        assert!(d.iter().all(|&a| a >= -1e-6));
        assert_eq!(
            sharp_edges(&m, &topo, 0.5).iter().filter(|&&s| s).count(),
            12
        );
        // Inside out: concave.
        let r = m.reversed();
        let d = dihedral_angles(&r, &r.topology());
        assert!(d.iter().all(|&a| a <= 1e-6));
    }

    #[test]
    fn a_cube_has_twelve_lines_meeting_at_eight_corners() {
        let m = fine_cube();
        let topo = m.topology();
        let f = feature_lines(&m, &topo, &FeatureOptions::default());
        assert_eq!(f.lines.len(), 12);
        for l in &f.lines {
            assert!(!l.closed);
            assert_eq!(l.edges.len(), 4);
            assert!((l.length - 4.0).abs() < 1e-9);
        }
        let deg = f.vertex_degrees(&topo);
        assert_eq!(deg.iter().filter(|&&d| d == 3).count(), 8);
        let sharp = vertex_sharpness(&topo, &dihedral_angles(&m, &topo));
        let centre = (0..m.vertex_count() as u32)
            .find(|&v| m.positions[v as usize] == [2.0, 2.0, 0.0])
            .unwrap();
        assert_eq!(sharp[centre as usize], 0.0);
        assert!((sharp[0] as f64 - FRAC_PI_2).abs() < 1e-6);
    }

    #[test]
    fn gaps_are_bridged_and_specks_dropped() {
        // A grid folded along x = 5 by 50°, except that rows 5 and 6 fold
        // by 35° only (a gap in the sharp edges), plus a lone spike.
        let mut m = grid(10, 10, 1.0);
        for (v, p) in m.positions.iter_mut().enumerate() {
            let angle = if v / 11 == 5 || v / 11 == 6 {
                35f64
            } else {
                50f64
            }
            .to_radians();
            let x = p[0] as f64 - 5.0;
            if x > 0.0 {
                p[0] = (5.0 + x * angle.cos()) as f32;
                p[2] = (x * angle.sin()) as f32;
            }
        }
        let spike = 11 + 1;
        m.positions[spike][2] = 0.5;
        let topo = m.topology();
        let raw = sharp_edges(&m, &topo, 40f64.to_radians());
        let on_fold = |e: usize| topo.edge(e as u32).iter().all(|&v| v % 11 == 5);
        let raw_fold = (0..raw.len()).filter(|&e| raw[e] && on_fold(e)).count();
        assert!(raw_fold < 10, "the fold should have a gap");
        assert!(
            (0..raw.len()).any(|e| raw[e] && !on_fold(e)),
            "the spike is sharp"
        );
        let f = feature_lines(
            &m,
            &topo,
            &FeatureOptions {
                angle: 40f64.to_radians(),
                weak_angle: 15f64.to_radians(),
                max_gap: 3,
                min_length: 4.0,
            },
        );
        // One line along the whole fold, no specks.
        assert_eq!(f.lines.len(), 1, "{:?}", f.lines);
        let l = &f.lines[0];
        assert!(l.vertices.iter().all(|&v| v % 11 == 5));
        assert_eq!(l.edges.len(), 10);
        // Without gap closing the fold stays in pieces.
        let f = feature_lines(
            &m,
            &topo,
            &FeatureOptions {
                max_gap: 0,
                min_length: 1.0,
                ..FeatureOptions::default()
            },
        );
        assert!(
            f.lines
                .iter()
                .filter(|l| on_fold(l.edges[0] as usize))
                .count()
                >= 2
        );
    }

    #[test]
    fn saliency_marks_the_rim_of_a_tube_not_its_middle() {
        let m = tube(4.0, 20.0, 48, 30);
        let topo = m.topology();
        let c = crate::curvature::curvature(&m, &topo, &CurvatureOptions::default());
        let s = saliency(&topo, &c, 8);
        assert!(s.iter().all(|x| (0.0..=1.0).contains(x)));
        let middle = (14 * 48..16 * 48).map(|v| s[v]).fold(0.0, f32::max);
        let rim = (0..48).map(|v| s[v]).fold(0.0, f32::max);
        assert!(middle < 0.1 && rim > 0.5, "middle {middle} rim {rim}");
    }
}

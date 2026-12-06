//! Smoothing and hole filling.
//!
//! [`smooth_taubin`] is Taubin's λ|μ smoothing ("A signal processing
//! approach to fair surface design", 1995): a shrinking Laplacian step
//! followed by an inflating one, which removes noise without the shrinkage
//! of plain Laplacian smoothing. Vertices on sharp feature lines and on
//! boundaries are smoothed only along their line (corners stay put), so
//! creases and outlines survive. [`fill_holes`] closes small boundary loops
//! by cutting ears, smallest angle first.

use crate::curvature::{to_f32, to_vec3};
use crate::features::sharp_edges;
use crate::topology::MeshTopology;
use crate::{Mesh, MeshGroup};
use cad_math::Vec3;
use rayon::prelude::*;

/// Settings for [`smooth_taubin`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmoothOptions {
    /// λ|μ step pairs.
    pub iterations: u32,
    /// Shrinking step, in (0, 1).
    pub lambda: f64,
    /// Inflating step, negative with `|mu| > lambda` (pass-band
    /// `1/λ + 1/μ ≈ 0.1`).
    pub mu: f64,
    /// Boundary vertices stay where they are (otherwise they are smoothed
    /// along the boundary).
    pub pin_boundary: bool,
    /// Edges sharper than this (radians) form feature lines that vertices
    /// are smoothed along only; `None` smooths across everything.
    pub feature_angle: Option<f64>,
}

impl Default for SmoothOptions {
    fn default() -> Self {
        Self {
            iterations: 10,
            lambda: 0.5,
            mu: -0.53,
            pin_boundary: true,
            feature_angle: Some(40f64.to_radians()),
        }
    }
}

/// How a vertex may move while smoothing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// Toward the mean of all neighbours.
    Free,
    /// Toward the mean of its two neighbours along a line (feature or
    /// boundary).
    Line(u32, u32),
    /// Not at all.
    Pinned,
}

/// Taubin-smoothed copy of `mesh` (same triangles, new positions).
pub fn smooth_taubin(mesh: &Mesh, topo: &MeshTopology, opts: &SmoothOptions) -> Mesh {
    let nv = mesh.positions.len();
    let sharp = opts
        .feature_angle
        .map(|a| sharp_edges(mesh, topo, a))
        .unwrap_or_else(|| vec![false; topo.edge_count()]);
    let roles: Vec<Role> = (0..nv as u32)
        .into_par_iter()
        .map(|v| {
            if topo.is_nonmanifold_vertex(v) || topo.vertex_corners(v).is_empty() {
                return Role::Pinned;
            }
            let boundary = topo.is_boundary_vertex(v);
            if boundary && opts.pin_boundary {
                return Role::Pinned;
            }
            // Neighbours along lines: boundary edges for a boundary vertex,
            // otherwise feature edges.
            let line: Vec<u32> = topo
                .vertex_neighbors(v)
                .iter()
                .zip(topo.vertex_edges(v))
                .filter(|&(_, &e)| {
                    if boundary {
                        topo.is_boundary_edge(e)
                    } else {
                        sharp[e as usize]
                    }
                })
                .map(|(&w, _)| w)
                .collect();
            match line.len() {
                0 if !boundary => Role::Free,
                2 => Role::Line(line[0], line[1]),
                _ => Role::Pinned,
            }
        })
        .collect();
    let mut pos: Vec<Vec3> = mesh.positions.iter().map(|&p| to_vec3(p)).collect();
    for _ in 0..opts.iterations {
        for f in [opts.lambda, opts.mu] {
            pos = (0..nv as u32)
                .into_par_iter()
                .map(|v| {
                    let p = pos[v as usize];
                    let mean = match roles[v as usize] {
                        Role::Pinned => return p,
                        Role::Line(a, b) => (pos[a as usize] + pos[b as usize]) * 0.5,
                        Role::Free => {
                            let n = topo.vertex_neighbors(v);
                            n.iter().map(|&o| pos[o as usize]).sum::<Vec3>() / n.len() as f64
                        }
                    };
                    p + (mean - p) * f
                })
                .collect();
        }
    }
    Mesh {
        positions: pos.into_iter().map(to_f32).collect(),
        triangles: mesh.triangles.clone(),
        groups: mesh.groups.clone(),
    }
}

/// Closes every boundary loop of at most `max_edges` edges with triangles
/// (ear cutting, smallest angle first, in the plane of the loop's area
/// normal) oriented like the surrounding surface. Returns the new mesh and
/// the number of holes filled. When the mesh has groups, the new triangles
/// form a group named "Filled holes".
pub fn fill_holes(mesh: &Mesh, topo: &MeshTopology, max_edges: usize) -> (Mesh, usize) {
    let mut out = mesh.clone();
    let start = out.triangles.len() as u32;
    let mut filled = 0;
    for l in topo.boundary_loops() {
        if l.len() < 3 || l.len() > max_edges {
            continue;
        }
        // The fill runs against the loop.
        let poly: Vec<u32> = l.iter().rev().copied().collect();
        if let Some(tris) = ear_cut(mesh, topo, &poly) {
            out.triangles.extend(tris);
            filled += 1;
        }
    }
    let added = out.triangles.len() as u32 - start;
    if added > 0 && !out.groups.is_empty() {
        out.groups.push(MeshGroup {
            name: "Filled holes".into(),
            start,
            count: added,
        });
    }
    (out, filled)
}

/// Triangulates the polygon `poly` (vertex ids, counter-clockwise about its
/// area normal); `None` if it would duplicate an existing edge everywhere.
fn ear_cut(mesh: &Mesh, topo: &MeshTopology, poly: &[u32]) -> Option<Vec<[u32; 3]>> {
    let pts: Vec<Vec3> = poly.iter().map(|&v| mesh.point(v)).collect();
    let n = poly.len();
    // Newell normal.
    let mut normal = Vec3::ZERO;
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        normal += Vec3::new(
            (a.y - b.y) * (a.z + b.z),
            (a.z - b.z) * (a.x + b.x),
            (a.x - b.x) * (a.y + b.y),
        );
    }
    let normal = normal.try_normalize().unwrap_or(Vec3::Z);
    let mut ring: Vec<usize> = (0..n).collect();
    let mut diagonals: Vec<(u32, u32)> = Vec::new();
    let angle = |ring: &[usize], j: usize| {
        let m = ring.len();
        let (p, c, nx) = (ring[(j + m - 1) % m], ring[j], ring[(j + 1) % m]);
        let a = pts[nx] - pts[c];
        let b = pts[p] - pts[c];
        let ang = normal.dot(a.cross(b)).atan2(a.dot(b));
        if ang < 0.0 {
            ang + std::f64::consts::TAU
        } else {
            ang
        }
    };
    let mut tris = Vec::with_capacity(n - 2);
    while ring.len() > 3 {
        let m = ring.len();
        let mut best: Option<(f64, usize)> = None;
        for j in 0..m {
            let (p, nx) = (poly[ring[(j + m - 1) % m]], poly[ring[(j + 1) % m]]);
            // The new diagonal must not be an existing edge.
            let key = (p.min(nx), p.max(nx));
            if topo.edge_between(p, nx) != crate::topology::NONE || diagonals.contains(&key) {
                continue;
            }
            let a = angle(&ring, j);
            if best.is_none_or(|(ba, _)| a < ba) {
                best = Some((a, j));
            }
        }
        let (_, j) = best?;
        let (p, c, nx) = (ring[(j + m - 1) % m], ring[j], ring[(j + 1) % m]);
        tris.push([poly[p], poly[c], poly[nx]]);
        let (a, b) = (poly[p], poly[nx]);
        diagonals.push((a.min(b), a.max(b)));
        ring.remove(j);
    }
    tris.push([poly[ring[0]], poly[ring[1]], poly[ring[2]]]);
    Some(tris)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{Lcg, cube_soup, grid, icosphere};

    #[test]
    fn taubin_removes_noise_without_shrinking() {
        let r = 10.0;
        let clean = icosphere(r, 4);
        let mut noisy = clean.clone();
        let mut rng = Lcg(3);
        for p in &mut noisy.positions {
            let v = to_vec3(*p);
            *p = to_f32(v * (1.0 + 0.01 * (rng.next_f64() - 0.5)));
        }
        let rms = |m: &Mesh| {
            let s: f64 = m
                .positions
                .iter()
                .map(|&p| (to_vec3(p).length() - r).powi(2))
                .sum();
            (s / m.positions.len() as f64).sqrt()
        };
        let topo = noisy.topology();
        let smooth = smooth_taubin(&noisy, &topo, &SmoothOptions::default());
        assert!(
            rms(&smooth) < 0.5 * rms(&noisy),
            "{} vs {}",
            rms(&smooth),
            rms(&noisy)
        );
        // The volume barely changes.
        let (v0, v1) = (clean.props().volume, smooth.props().volume);
        assert!((v1 - v0).abs() / v0 < 0.01, "{v0} -> {v1}");
    }

    #[test]
    fn creases_and_boundaries_hold_still() {
        let m = Mesh::from_soup(&cube_soup());
        let topo = m.topology();
        let s = smooth_taubin(&m, &topo, &SmoothOptions::default());
        assert_eq!(s.positions, m.positions);
        // An open grid: boundary pinned, so a flat grid stays exactly flat
        // and in place.
        let g = grid(5, 5, 1.0);
        let s = smooth_taubin(&g, &g.topology(), &SmoothOptions::default());
        for (a, b) in g.positions.iter().zip(&s.positions) {
            assert!((to_vec3(*a) - to_vec3(*b)).length() < 1e-6);
        }
    }

    #[test]
    fn holes_are_filled_facing_out() {
        let full = icosphere(3.0, 2);
        // Cut out the triangles around vertex 0 (a hole of 5 edges) and
        // around vertex 3.
        let cut: Vec<[u32; 3]> = full
            .triangles
            .iter()
            .copied()
            .filter(|t| !t.contains(&0) && !t.contains(&3))
            .collect();
        let open = Mesh::new(full.positions.clone(), cut);
        let topo = open.topology();
        assert_eq!(topo.boundary_loop_count(), 2);
        let (filled, n) = fill_holes(&open, &topo, 10);
        assert_eq!(n, 2);
        let p = filled.props();
        assert!(p.closed(), "{p:?}");
        let t = filled.topology();
        assert_eq!(t.inconsistent_edge_count(), 0);
        assert!(p.volume > 0.9 * full.props().volume);
        // A limit below the loop size leaves the holes.
        assert_eq!(fill_holes(&open, &topo, 4).1, 0);
    }
}

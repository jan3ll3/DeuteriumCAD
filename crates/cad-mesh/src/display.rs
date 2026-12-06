//! Per-vertex normals for drawing a mesh.
//!
//! Smooth normals across a sharp edge make a hard-surface part (a printed
//! bracket, a scanned housing) look melted; flat normals make an organic
//! scan look faceted. So a vertex is split where the triangles around it
//! turn by more than a crease angle: each side of a sharp edge gets its own
//! normal, smooth regions share one.

use crate::Mesh;
use cad_math::Vec3;
use rayon::prelude::*;

/// Vertices ready to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DisplayMesh {
    /// Positions.
    pub positions: Vec<[f32; 3]>,
    /// Unit normals, one per position.
    pub normals: Vec<[f32; 3]>,
    /// Triangle indices into `positions` (three per triangle, in the order
    /// of [`Mesh::triangles`]).
    pub indices: Vec<u32>,
}

/// Vertices per parallel block.
const BLOCK: usize = 8192;

impl Mesh {
    /// Display vertices with normals split at edges sharper than `crease`
    /// (radians between triangle normals).
    pub fn display(&self, crease: f64) -> DisplayMesh {
        let nv = self.positions.len();
        let nt = self.triangles.len();
        let cos = crease.cos();
        // Triangle normals (length is twice the area: area weighting).
        let tri_n: Vec<Vec3> = self
            .triangles
            .par_iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| self.point(i));
                (b - a).cross(c - a)
            })
            .collect();
        // Triangles around each vertex (CSR), and where each corner sits in
        // its vertex's list.
        let mut offsets = vec![0u32; nv + 1];
        for t in &self.triangles {
            for &i in t {
                offsets[i as usize + 1] += 1;
            }
        }
        for v in 0..nv {
            offsets[v + 1] += offsets[v];
        }
        let mut fill = offsets.clone();
        let mut incident = vec![0u32; nt * 3];
        let mut corner_slot = vec![0u32; nt * 3];
        for (t, tri) in self.triangles.iter().enumerate() {
            for (k, &i) in tri.iter().enumerate() {
                let s = fill[i as usize];
                fill[i as usize] += 1;
                incident[s as usize] = t as u32;
                corner_slot[t * 3 + k] = s;
            }
        }
        drop(fill);
        // Per vertex: cluster the incident triangles by normal. Blocks of
        // vertices own contiguous slot ranges.
        let mut cluster_of_slot = vec![0u32; nt * 3];
        let mut slices: Vec<(usize, &mut [u32])> = Vec::new();
        {
            let mut rest: &mut [u32] = &mut cluster_of_slot;
            let mut v0 = 0;
            while v0 < nv {
                let v1 = (v0 + BLOCK).min(nv);
                let len = (offsets[v1] - offsets[v0]) as usize;
                let (head, tail) = rest.split_at_mut(len);
                slices.push((v0, head));
                rest = tail;
                v0 = v1;
            }
        }
        // (cluster count per vertex, cluster normals) per block.
        let blocks: Vec<(Vec<u32>, Vec<[f32; 3]>)> = slices
            .into_par_iter()
            .map(|(v0, out)| {
                let v1 = (v0 + BLOCK).min(nv);
                let base = offsets[v0] as usize;
                let mut counts = Vec::with_capacity(v1 - v0);
                let mut normals = Vec::new();
                let mut seeds: Vec<(Vec3, Vec3)> = Vec::new();
                for v in v0..v1 {
                    seeds.clear();
                    for s in offsets[v] as usize..offsets[v + 1] as usize {
                        let n = tri_n[incident[s] as usize];
                        let len = n.length();
                        let c = if len <= 1e-20 {
                            // A degenerate triangle joins the first cluster.
                            if seeds.is_empty() {
                                seeds.push((Vec3::ZERO, Vec3::ZERO));
                            }
                            0
                        } else {
                            let u = n / len;
                            match seeds
                                .iter()
                                .position(|(seed, _)| *seed == Vec3::ZERO || seed.dot(u) >= cos)
                            {
                                Some(c) => {
                                    if seeds[c].0 == Vec3::ZERO {
                                        seeds[c].0 = u;
                                    }
                                    seeds[c].1 += n;
                                    c
                                }
                                None => {
                                    seeds.push((u, n));
                                    seeds.len() - 1
                                }
                            }
                        };
                        out[s - base] = c as u32;
                    }
                    if seeds.is_empty() {
                        seeds.push((Vec3::Z, Vec3::Z));
                    }
                    counts.push(seeds.len() as u32);
                    for (seed, sum) in &seeds {
                        let n = sum.try_normalize().unwrap_or(*seed);
                        let n = if n == Vec3::ZERO { Vec3::Z } else { n };
                        normals.push([n.x as f32, n.y as f32, n.z as f32]);
                    }
                }
                (counts, normals)
            })
            .collect();
        // First output vertex of each input vertex.
        let mut first = Vec::with_capacity(nv);
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut v = 0;
        for (counts, ns) in blocks {
            let mut k = 0;
            for c in counts {
                first.push(positions.len() as u32);
                for _ in 0..c {
                    positions.push(self.positions[v]);
                    normals.push(ns[k]);
                    k += 1;
                }
                v += 1;
            }
        }
        let indices = self
            .triangles
            .par_iter()
            .enumerate()
            .flat_map_iter(|(t, tri)| {
                let first = &first;
                let cluster = &cluster_of_slot;
                let slot = &corner_slot;
                (0..3).map(move |k| first[tri[k] as usize] + cluster[slot[t * 3 + k] as usize])
            })
            .collect();
        DisplayMesh {
            positions,
            normals,
            indices,
        }
    }
}

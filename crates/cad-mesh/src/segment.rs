//! Face groups: dividing a mesh into regions.
//!
//! [`fast_groups`] is the *Fast* method: a boundary wherever two
//! neighbouring triangles turn by more than an angle, then groups smaller
//! than a share of the mesh's area are merged into the neighbour they share
//! the longest boundary with. The other methods (by curvature, accurate
//! fitting) build on the same [`FaceGroups`] result.

use crate::Mesh;
use cad_math::Vec3;
use std::collections::HashMap;

/// A group id per triangle, ids `0..count` numbered in order of each
/// group's first triangle (so the numbering is stable for a given mesh and
/// settings).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FaceGroups {
    /// Group of each triangle.
    pub of_triangle: Vec<u32>,
    /// Number of groups.
    pub count: u32,
}

impl FaceGroups {
    /// Triangles of each group.
    pub fn members(&self) -> Vec<Vec<u32>> {
        let mut out = vec![Vec::new(); self.count as usize];
        for (t, &g) in self.of_triangle.iter().enumerate() {
            out[g as usize].push(t as u32);
        }
        out
    }

    /// Renumbers groups in order of first triangle and drops empty ids.
    pub fn normalised(of_triangle: Vec<u32>) -> FaceGroups {
        let mut map: HashMap<u32, u32> = HashMap::new();
        let of_triangle: Vec<u32> = of_triangle
            .into_iter()
            .map(|g| {
                let n = map.len() as u32;
                *map.entry(g).or_insert(n)
            })
            .collect();
        FaceGroups {
            count: map.len() as u32,
            of_triangle,
        }
    }
}

/// Settings of [`fast_groups`].
#[derive(Clone, Copy, Debug)]
pub struct FastOptions {
    /// Neighbouring triangles turning by more than this (radians) are in
    /// different groups.
    pub angle: f64,
    /// Groups below this share of the total area (0..1) are merged into a
    /// neighbour.
    pub min_area: f64,
}

impl Default for FastOptions {
    fn default() -> Self {
        Self {
            angle: 20f64.to_radians(),
            min_area: 0.001,
        }
    }
}

/// Neighbour across each edge of each triangle (manifold edges only).
pub fn triangle_neighbours(mesh: &Mesh) -> Vec<[u32; 3]> {
    let mut by_edge: HashMap<(u32, u32), Vec<u32>> =
        HashMap::with_capacity(mesh.triangles.len() * 2);
    for (t, tri) in mesh.triangles.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            by_edge
                .entry((a.min(b), a.max(b)))
                .or_default()
                .push(t as u32);
        }
    }
    mesh.triangles
        .iter()
        .enumerate()
        .map(|(t, tri)| {
            [0, 1, 2].map(|k| {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                match by_edge[&(a.min(b), a.max(b))].as_slice() {
                    [x, y] => {
                        if *x == t as u32 {
                            *y
                        } else {
                            *x
                        }
                    }
                    _ => u32::MAX,
                }
            })
        })
        .collect()
}

/// The Fast method (see the module documentation).
pub fn fast_groups(mesh: &Mesh, opts: &FastOptions) -> FaceGroups {
    let nt = mesh.triangles.len();
    let nbr = triangle_neighbours(mesh);
    let normals: Vec<Vec3> = (0..nt)
        .map(|t| {
            let [a, b, c] = mesh.corners(t);
            (b - a).cross(c - a)
        })
        .collect();
    let areas: Vec<f64> = normals.iter().map(|n| 0.5 * n.length()).collect();
    let units: Vec<Vec3> = normals.iter().map(|n| n.normalize_or_zero()).collect();
    let cos = opts.angle.cos();
    // Flood fill over smooth edges.
    let mut group = vec![u32::MAX; nt];
    let mut count = 0u32;
    let mut stack = Vec::new();
    for seed in 0..nt {
        if group[seed] != u32::MAX {
            continue;
        }
        group[seed] = count;
        stack.push(seed);
        while let Some(t) = stack.pop() {
            for &u in &nbr[t] {
                if u == u32::MAX || group[u as usize] != u32::MAX {
                    continue;
                }
                if units[t].dot(units[u as usize]) >= cos {
                    group[u as usize] = count;
                    stack.push(u as usize);
                }
            }
        }
        count += 1;
    }
    FaceGroups::normalised(merge_small(mesh, &nbr, &areas, group, count, opts.min_area))
}

/// Merges groups smaller than `min_share` of the total area, smallest
/// first, into the neighbour they share the longest boundary with.
fn merge_small(
    mesh: &Mesh,
    nbr: &[[u32; 3]],
    areas: &[f64],
    group: Vec<u32>,
    count: u32,
    min_share: f64,
) -> Vec<u32> {
    use std::cmp::Reverse;
    use std::collections::{BTreeMap, BinaryHeap};
    let n = count as usize;
    let total: f64 = areas.iter().sum();
    let min_area = min_share * total;
    let mut area = vec![0.0; n];
    for (t, &g) in group.iter().enumerate() {
        area[g as usize] += areas[t];
    }
    // Shared boundary length between groups (ordered maps: deterministic).
    let mut adj: Vec<BTreeMap<u32, f64>> = vec![BTreeMap::new(); n];
    for (t, tri) in mesh.triangles.iter().enumerate() {
        for k in 0..3 {
            let u = nbr[t][k];
            if u == u32::MAX || (u as usize) < t {
                continue;
            }
            let (g, h) = (group[t], group[u as usize]);
            if g != h {
                let len = mesh.point(tri[k]).distance(mesh.point(tri[(k + 1) % 3]));
                *adj[g as usize].entry(h).or_default() += len;
                *adj[h as usize].entry(g).or_default() += len;
            }
        }
    }
    let mut into: Vec<u32> = (0..count).collect();
    let key = |a: f64| a.to_bits();
    let mut heap: BinaryHeap<Reverse<(u64, u32)>> = (0..count)
        .filter(|&g| area[g as usize] < min_area)
        .map(|g| Reverse((key(area[g as usize]), g)))
        .collect();
    while let Some(Reverse((a, g))) = heap.pop() {
        let gi = g as usize;
        if into[gi] != g || key(area[gi]) != a || area[gi] >= min_area {
            continue;
        }
        let Some((&h, _)) = adj[gi]
            .iter()
            .max_by(|x, y| x.1.total_cmp(y.1).then(y.0.cmp(x.0)))
        else {
            continue;
        };
        let hi = h as usize;
        into[gi] = h;
        area[hi] += area[gi];
        let gone = std::mem::take(&mut adj[gi]);
        adj[hi].remove(&g);
        for (x, l) in gone {
            if x == h {
                continue;
            }
            *adj[hi].entry(x).or_default() += l;
            let xa = &mut adj[x as usize];
            xa.remove(&g);
            *xa.entry(h).or_default() += l;
        }
        if area[hi] < min_area {
            heap.push(Reverse((key(area[hi]), h)));
        }
    }
    let root = |mut g: u32| {
        while into[g as usize] != g {
            g = into[g as usize];
        }
        g
    };
    group.into_iter().map(root).collect()
}

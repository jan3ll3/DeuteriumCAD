//! The orientation (4-RoSy cross) field and the position field of Instant
//! Meshes (Jakob, Tarini, Panozzo, Sorkine-Hornung, "Instant Field-Aligned
//! Meshes", SIGGRAPH Asia 2015), solved on a multi-resolution hierarchy of
//! the vertex graph.
//!
//! Every vertex `i` carries a position `p`, a unit normal `n`, a tangent
//! direction `q` standing for the cross `{±q, ±n×q}`, and a lattice point
//! `o` in its tangent plane: the field's quad lattice near `i` is
//! `o + h (a q + b n×q)` for integers `a`, `b`. Both fields are smoothed by
//! the extrinsic Gauss-Seidel rules of the paper: each neighbour's cross
//! (lattice) is matched to the vertex's by the best of the 4 (16) integer
//! rotations (translations) and averaged in. Gauss-Seidel runs colour by
//! colour of a greedy graph colouring, each colour in parallel, so the
//! result does not depend on the thread count.
//!
//! Constraints (QuadWild style, feature lines become lattice lines):
//! - a vertex on a feature line has its direction fixed to the line's
//!   tangent and its lattice point kept on the line, so a lattice line runs
//!   along the feature;
//! - a feature corner (a line end, a junction, a sharp turn) is a lattice
//!   point;
//! - where the surface's curvature is anisotropic the cross is pulled
//!   softly toward the principal directions (the alignment term of Knöppel,
//!   Crane, Pinkall, Schröder, "Globally Optimal Direction Fields", 2013,
//!   applied as an extra neighbour in the Gauss-Seidel sweep).
//!
//! The hierarchy merges matched vertex pairs level by level (best-aligned
//! normals and most unequal areas first, as Instant Meshes does), but never
//! a free vertex with a feature vertex, two feature vertices off the same
//! straight stretch of line, or a corner: a coarse vertex straddling a
//! crease would have a tilted tangent plane, and its lattice, carried down,
//! would be off by a fraction of a cell. Both fields are solved coarse to
//! fine, each level starting from its parent's solution projected onto its
//! tangent planes (and constrained). The position field starts on the
//! coarsest level from the lattice carried outward from the corners along
//! shortest paths, so a lattice consistent with all the corners (a box whose
//! sides are multiples of `h`) is found exactly. Levels much finer than `h`
//! get only a few sweeps: they just polish.

use cad_math::Vec3;
use rayon::prelude::*;

/// "No such vertex".
const NONE: u32 = u32::MAX;

/// A position constraint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Pin {
    /// Unconstrained.
    Free,
    /// The lattice point stays on the line through this point along this
    /// unit direction (the feature's tangent).
    Line(Vec3, Vec3),
    /// This point is a lattice point (a feature corner).
    Point(Vec3),
}

/// A weighted graph in compressed rows (neighbours ascending).
#[derive(Clone, Debug, Default)]
pub(crate) struct Graph {
    pub offsets: Vec<u32>,
    pub nbrs: Vec<u32>,
    pub weights: Vec<f64>,
}

impl Graph {
    #[inline]
    pub fn row(&self, i: usize) -> (&[u32], &[f64]) {
        let (a, b) = (self.offsets[i] as usize, self.offsets[i + 1] as usize);
        (&self.nbrs[a..b], &self.weights[a..b])
    }

    fn len(&self) -> usize {
        self.offsets.len() - 1
    }
}

/// One level of the hierarchy.
#[derive(Clone, Debug, Default)]
pub(crate) struct Level {
    pub p: Vec<Vec3>,
    pub n: Vec<Vec3>,
    pub area: Vec<f64>,
    pub graph: Graph,
    /// Vertices of each colour.
    colors: Vec<Vec<u32>>,
    /// Coarse level only: the (one or two) finer vertices merged into each
    /// vertex.
    children: Vec<[u32; 2]>,
    /// Fixed direction (zero: free).
    pub cq: Vec<Vec3>,
    pub pin: Vec<Pin>,
    /// Preferred direction scaled by alignment strength times area.
    soft: Vec<Vec3>,
    pub q: Vec<Vec3>,
    pub o: Vec<Vec3>,
}

impl Level {
    pub fn len(&self) -> usize {
        self.p.len()
    }

    /// Mean length of the graph's edges.
    fn mean_edge(&self) -> f64 {
        let (mut s, mut k) = (0.0, 0usize);
        for i in 0..self.len() {
            for &j in self.graph.row(i).0 {
                s += (self.p[i] - self.p[j as usize]).length();
                k += 1;
            }
        }
        if k == 0 { f64::INFINITY } else { s / k as f64 }
    }

    /// The constrained lattice point of vertex `i` nearest its position,
    /// starting from `o` (any point of the lattice).
    fn constrained(&self, i: usize, o: Vec3, h: f64) -> Vec3 {
        let (p, n) = (self.p[i], self.n[i]);
        let mut o = o - n * n.dot(o - p);
        match self.pin[i] {
            Pin::Point(x) => return x,
            Pin::Line(x, d) => {
                let x = x - n * n.dot(x - p);
                o = x + d * d.dot(o - x);
            }
            Pin::Free => {}
        }
        round_position(o, self.q[i], n, p, h)
    }
}

/// Starting lattice: carried from vertex to vertex along shortest paths
/// from the corners (or from one vertex per piece without corners), so
/// it is exact wherever the cross field has no holonomy and the
/// dislocations end up far from the features.
fn integrate_positions(lv: &mut Level, h: f64) {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    /// A distance ordered by `total_cmp`.
    struct D(f64);
    impl PartialEq for D {
        fn eq(&self, o: &Self) -> bool {
            self.0.total_cmp(&o.0).is_eq()
        }
    }
    impl Eq for D {}
    impl PartialOrd for D {
        fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(o))
        }
    }
    impl Ord for D {
        fn cmp(&self, o: &Self) -> std::cmp::Ordering {
            self.0.total_cmp(&o.0)
        }
    }
    let n = lv.len();
    let mut dist = vec![f64::INFINITY; n];
    let mut from = vec![NONE; n];
    let mut done = vec![false; n];
    let mut heap: BinaryHeap<Reverse<(D, u32)>> = BinaryHeap::new();
    let mut seeds: Vec<u32> = (0..n as u32)
        .filter(|&i| matches!(lv.pin[i as usize], Pin::Point(_)))
        .collect();
    let lines: Vec<u32> = (0..n as u32)
        .filter(|&i| matches!(lv.pin[i as usize], Pin::Line(..)))
        .collect();
    let mut next_seed = 0usize;
    loop {
        if heap.is_empty() {
            // A new piece: a corner, else a feature vertex, else any.
            let s = seeds
                .iter()
                .chain(lines.iter())
                .copied()
                .find(|&s| !done[s as usize])
                .or_else(|| {
                    while next_seed < n && done[next_seed] {
                        next_seed += 1;
                    }
                    (next_seed < n).then_some(next_seed as u32)
                });
            let Some(s) = s else { break };
            if matches!(lv.pin[s as usize], Pin::Point(_)) {
                // All corners start together.
                for &c in &seeds {
                    if !done[c as usize] && dist[c as usize] > 0.0 {
                        dist[c as usize] = 0.0;
                        heap.push(Reverse((D(0.0), c)));
                    }
                }
            } else {
                dist[s as usize] = 0.0;
                heap.push(Reverse((D(0.0), s)));
            }
            seeds.retain(|&c| !done[c as usize] && dist[c as usize] > 0.0);
        }
        let Some(Reverse((D(d), i))) = heap.pop() else {
            continue;
        };
        let iu = i as usize;
        if done[iu] || d > dist[iu] {
            continue;
        }
        done[iu] = true;
        let start = if from[iu] == NONE {
            lv.p[iu]
        } else {
            lv.o[from[iu] as usize]
        };
        lv.o[iu] = lv.constrained(iu, start, h);
        let (nb, _) = lv.graph.row(iu);
        for &j in nb {
            let ju = j as usize;
            if done[ju] {
                continue;
            }
            let nd = d + (lv.p[iu] - lv.p[ju]).length();
            if nd < dist[ju] || (nd == dist[ju] && i < from[ju]) {
                dist[ju] = nd;
                from[ju] = i;
                heap.push(Reverse((D(nd), j)));
            }
        }
    }
}

// --- Matching rules (extrinsic, 4-RoSy), after Instant Meshes' extrinsic.h.

/// The representatives of the crosses `(q0, n0)` and `(q1, n1)` closest to
/// each other.
#[inline]
pub(crate) fn compat_orientation(q0: Vec3, n0: Vec3, q1: Vec3, n1: Vec3) -> (Vec3, Vec3) {
    let a = [q0, n0.cross(q0)];
    let b = [q1, n1.cross(q1)];
    let (mut bi, mut bj, mut best) = (0, 0, f64::NEG_INFINITY);
    for i in 0..2 {
        for j in 0..2 {
            let s = a[i].dot(b[j]).abs();
            if s > best {
                (bi, bj, best) = (i, j, s);
            }
        }
    }
    let d = a[bi].dot(b[bj]);
    (a[bi], if d < 0.0 { -b[bj] } else { b[bj] })
}

/// Rotation indices `(a, b)` with `rot^a(q0) ≈ rot^b(q1)`, where `rot`
/// turns a tangent vector by a quarter turn about its normal.
#[inline]
pub(crate) fn compat_orientation_index(q0: Vec3, n0: Vec3, q1: Vec3, n1: Vec3) -> (i32, i32) {
    let a = [q0, n0.cross(q0)];
    let b = [q1, n1.cross(q1)];
    let (mut bi, mut bj, mut best) = (0, 0, f64::NEG_INFINITY);
    for i in 0..2 {
        for j in 0..2 {
            let s = a[i].dot(b[j]).abs();
            if s > best {
                (bi, bj, best) = (i, j, s);
            }
        }
    }
    if a[bi].dot(b[bj]) < 0.0 {
        bj += 2;
    }
    (bi as i32, bj as i32)
}

/// `q` turned by `k` quarter turns about `n`.
#[inline]
pub(crate) fn rotate(q: Vec3, n: Vec3, k: i32) -> Vec3 {
    match k.rem_euclid(4) {
        0 => q,
        1 => n.cross(q),
        2 => -q,
        _ => -n.cross(q),
    }
}

/// The point nearest to `p0` and `p1` on both tangent planes (regularised
/// where the planes are parallel).
#[inline]
fn middle_point(p0: Vec3, n0: Vec3, p1: Vec3, n1: Vec3) -> Vec3 {
    let (n0p0, n0p1, n1p0, n1p1) = (n0.dot(p0), n0.dot(p1), n1.dot(p0), n1.dot(p1));
    let n0n1 = n0.dot(n1);
    let denom = 1.0 / (1.0 - n0n1 * n0n1 + 1e-4);
    let l0 = 2.0 * (n0p1 - n0p0 - n0n1 * (n1p0 - n1p1)) * denom;
    let l1 = 2.0 * (n1p0 - n1p1 - n0n1 * (n0p1 - n0p0)) * denom;
    (p0 + p1) * 0.5 - (n0 * l0 + n1 * l1) * 0.25
}

/// The lattice point `(o, q, t, h)` at the lower corner of the cell
/// containing `p`, as integer steps from `o`.
#[inline]
fn floor_index(o: Vec3, q: Vec3, t: Vec3, p: Vec3, inv: f64) -> [i64; 2] {
    let d = p - o;
    [
        (q.dot(d) * inv).floor() as i64,
        (t.dot(d) * inv).floor() as i64,
    ]
}

/// The lattice point of `(o, q, n, h)` nearest to `p`.
#[inline]
pub(crate) fn round_position(o: Vec3, q: Vec3, n: Vec3, p: Vec3, h: f64) -> Vec3 {
    let t = n.cross(q);
    let d = p - o;
    let inv = 1.0 / h;
    o + q * ((q.dot(d) * inv).round() * h) + t * ((t.dot(d) * inv).round() * h)
}

/// The integer lattice steps `(s0, s1)` at which the lattices of vertex 0
/// and vertex 1 have their closest pair of points near the two vertices,
/// and the squared distance between that pair. `q1` must already be the
/// representative matching `q0`.
#[allow(clippy::too_many_arguments)]
#[inline]
pub(crate) fn compat_position_index(
    p0: Vec3,
    n0: Vec3,
    q0: Vec3,
    o0: Vec3,
    p1: Vec3,
    n1: Vec3,
    q1: Vec3,
    o1: Vec3,
    h: f64,
) -> ([i64; 2], [i64; 2], f64) {
    let inv = 1.0 / h;
    let (t0, t1) = (n0.cross(q0), n1.cross(q1));
    let mid = middle_point(p0, n0, p1, n1);
    let f0 = floor_index(o0, q0, t0, mid, inv);
    let f1 = floor_index(o1, q1, t1, mid, inv);
    let (mut best, mut bi, mut bj) = (f64::INFINITY, [0i64; 2], [0i64; 2]);
    for i in 0..4 {
        let si = [f0[0] + (i & 1), f0[1] + ((i & 2) >> 1)];
        let a = o0 + (q0 * si[0] as f64 + t0 * si[1] as f64) * h;
        for j in 0..4 {
            let sj = [f1[0] + (j & 1), f1[1] + ((j & 2) >> 1)];
            let b = o1 + (q1 * sj[0] as f64 + t1 * sj[1] as f64) * h;
            let c = (a - b).length_squared();
            if c < best {
                (best, bi, bj) = (c, si, sj);
            }
        }
    }
    (bi, bj, best)
}

/// The closest pair of lattice points of vertex 0 and vertex 1 near them.
#[allow(clippy::too_many_arguments)]
#[inline]
fn compat_position(
    p0: Vec3,
    n0: Vec3,
    q0: Vec3,
    o0: Vec3,
    p1: Vec3,
    n1: Vec3,
    q1: Vec3,
    o1: Vec3,
    h: f64,
) -> (Vec3, Vec3) {
    let (si, sj, _) = compat_position_index(p0, n0, q0, o0, p1, n1, q1, o1, h);
    let (t0, t1) = (n0.cross(q0), n1.cross(q1));
    (
        o0 + (q0 * si[0] as f64 + t0 * si[1] as f64) * h,
        o1 + (q1 * sj[0] as f64 + t1 * sj[1] as f64) * h,
    )
}

/// `v` in the plane normal to `n`.
#[inline]
fn tangent(v: Vec3, n: Vec3) -> Vec3 {
    v - n * n.dot(v)
}

/// A unit tangent at normal `n` from a hash of `i` (the starting field).
fn hashed_tangent(i: u64, n: Vec3) -> Vec3 {
    let mut x = i.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut next = || {
        x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    };
    let v = Vec3::new(next(), next(), next());
    any_tangent(tangent(v, n), n)
}

/// `v` normalised, or some unit tangent at `n` if `v` vanishes.
#[inline]
fn any_tangent(v: Vec3, n: Vec3) -> Vec3 {
    if let Some(u) = v.try_normalize() {
        return u;
    }
    let a = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    tangent(a, n).try_normalize().unwrap_or(Vec3::X)
}

// --- Hierarchy.

/// Vertices grouped by a greedy colouring (no two neighbours share one).
fn colour(graph: &Graph) -> Vec<Vec<u32>> {
    let n = graph.len();
    let mut color = vec![u32::MAX; n];
    let mut used: Vec<u32> = Vec::new();
    let mut groups: Vec<Vec<u32>> = Vec::new();
    for i in 0..n {
        used.clear();
        for &j in graph.row(i).0 {
            let c = color[j as usize];
            if c != u32::MAX {
                used.push(c);
            }
        }
        used.sort_unstable();
        used.dedup();
        let mut c = 0;
        for &u in &used {
            if u == c {
                c += 1;
            } else if u > c {
                break;
            }
        }
        color[i] = c;
        if groups.len() <= c as usize {
            groups.resize_with(c as usize + 1, Vec::new);
        }
        groups[c as usize].push(i as u32);
    }
    groups
}

/// May vertices `i` and `j` merge? Never across a feature: two free
/// vertices facing about the same way, or two vertices on the same straight
/// stretch of a feature line; corners stay alone. Coarse vertices then
/// never straddle a crease, whose tilted tangent plane would bend the
/// lattice.
fn mergeable(lv: &Level, i: usize, j: usize) -> bool {
    match (lv.pin[i], lv.pin[j]) {
        (Pin::Free, Pin::Free) => lv.n[i].dot(lv.n[j]) > 0.5,
        (Pin::Line(_, a), Pin::Line(_, b)) => {
            let d = lv.p[j] - lv.p[i];
            a.dot(b).abs() > 0.95 && a.dot(d).abs() >= 0.95 * d.length()
        }
        _ => false,
    }
}

/// The next coarser level: matched vertex pairs merge.
fn coarsen(fine: &Level) -> (Level, Vec<u32>) {
    let n = fine.len();
    let mut entries: Vec<(f64, u32, u32)> = Vec::with_capacity(fine.graph.nbrs.len() / 2);
    for i in 0..n {
        for &j in fine.graph.row(i).0 {
            if (j as usize) > i && mergeable(fine, i, j as usize) {
                let (ai, aj) = (fine.area[i], fine.area[j as usize]);
                let ratio = if ai > aj {
                    ai / aj.max(1e-300)
                } else {
                    aj / ai.max(1e-300)
                };
                let s = fine.n[i].dot(fine.n[j as usize]) * ratio;
                entries.push((s, i as u32, j));
            }
        }
    }
    entries
        .par_sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut parent = vec![NONE; n];
    let mut children: Vec<[u32; 2]> = Vec::with_capacity(n / 2 + 1);
    for &(_, i, j) in &entries {
        if parent[i as usize] == NONE && parent[j as usize] == NONE {
            let c = children.len() as u32;
            parent[i as usize] = c;
            parent[j as usize] = c;
            children.push([i, j]);
        }
    }
    for i in 0..n {
        if parent[i] == NONE {
            parent[i] = children.len() as u32;
            children.push([i as u32, NONE]);
        }
    }
    let m = children.len();
    let mut lv = Level {
        children,
        ..Level::default()
    };
    let merged: Vec<_> = lv
        .children
        .par_iter()
        .map(|ch| {
            let mut area = 0.0;
            let mut p = Vec3::ZERO;
            let mut nn = Vec3::ZERO;
            let mut cq = Vec3::ZERO;
            let mut soft = Vec3::ZERO;
            let mut pin = Pin::Free;
            for &c in ch.iter().filter(|&&c| c != NONE) {
                let c = c as usize;
                let a = fine.area[c];
                area += a;
                p += fine.p[c] * a;
                nn += fine.n[c] * a;
            }
            let p = if area > 0.0 {
                p / area
            } else {
                fine.p[ch[0] as usize]
            };
            let nn = nn.try_normalize().unwrap_or(fine.n[ch[0] as usize]);
            for &c in ch.iter().filter(|&&c| c != NONE) {
                let c = c as usize;
                let d = fine.cq[c];
                if d != Vec3::ZERO {
                    let d = tangent(d, nn);
                    cq = if cq == Vec3::ZERO {
                        d
                    } else {
                        let (a, b) = compat_orientation(cq, nn, d, nn);
                        a + b
                    };
                }
                let s = fine.soft[c];
                if s != Vec3::ZERO {
                    let s = tangent(s, nn);
                    soft = if soft == Vec3::ZERO {
                        s
                    } else {
                        let (a, b) = compat_orientation(soft, nn, s, nn);
                        a + b
                    };
                }
                // Only like vertices merge (see `mergeable`).
                pin = match fine.pin[c] {
                    Pin::Point(x) => Pin::Point(x),
                    Pin::Line(_, d) => Pin::Line(p, d),
                    Pin::Free => Pin::Free,
                };
            }
            let cq = if cq == Vec3::ZERO {
                cq
            } else {
                any_tangent(cq, nn)
            };
            if matches!(pin, Pin::Line(..)) && cq == Vec3::ZERO {
                pin = Pin::Free;
            }
            (p, nn, area, cq, soft, pin)
        })
        .collect();
    lv.p = merged.iter().map(|m| m.0).collect();
    lv.n = merged.iter().map(|m| m.1).collect();
    lv.area = merged.iter().map(|m| m.2).collect();
    lv.cq = merged.iter().map(|m| m.3).collect();
    lv.soft = merged.iter().map(|m| m.4).collect();
    lv.pin = merged.iter().map(|m| m.5).collect();
    // Coarse edges: the children's edges between different parents, weights
    // summed.
    let rows: Vec<Vec<(u32, f64)>> = lv
        .children
        .par_iter()
        .enumerate()
        .map(|(c, ch)| {
            let mut row: Vec<(u32, f64)> = Vec::new();
            for &k in ch.iter().filter(|&&k| k != NONE) {
                let (nb, w) = fine.graph.row(k as usize);
                for (&j, &w) in nb.iter().zip(w) {
                    let pj = parent[j as usize];
                    if pj as usize != c {
                        row.push((pj, w));
                    }
                }
            }
            row.sort_by_key(|a| a.0);
            let mut out: Vec<(u32, f64)> = Vec::with_capacity(row.len());
            for (j, w) in row {
                match out.last_mut() {
                    Some(l) if l.0 == j => l.1 += w,
                    _ => out.push((j, w)),
                }
            }
            out
        })
        .collect();
    let mut g = Graph {
        offsets: Vec::with_capacity(m + 1),
        ..Graph::default()
    };
    g.offsets.push(0);
    for r in rows {
        for (j, w) in r {
            g.nbrs.push(j);
            g.weights.push(w);
        }
        g.offsets.push(g.nbrs.len() as u32);
    }
    lv.graph = g;
    lv.colors = colour(&lv.graph);
    lv.q = vec![Vec3::ZERO; m];
    lv.o = vec![Vec3::ZERO; m];
    (lv, parent)
}

/// The input of [`solve`] for the finest level.
pub(crate) struct FieldInput {
    pub p: Vec<Vec3>,
    pub n: Vec<Vec3>,
    pub area: Vec<f64>,
    pub graph: Graph,
    pub cq: Vec<Vec3>,
    pub pin: Vec<Pin>,
    /// Preferred direction per vertex, length = alignment strength in
    /// [0, 1] (zero: none).
    pub soft: Vec<Vec3>,
}

/// Settings of the solve.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FieldSettings {
    pub h: f64,
    pub iterations: u32,
    pub alignment: f64,
}

/// The hierarchy and the solved fields.
pub(crate) struct Fields {
    pub levels: Vec<Level>,
}

impl Fields {
    pub fn finest(&self) -> &Level {
        &self.levels[0]
    }
}

/// Builds the hierarchy and solves both fields.
pub(crate) fn solve(input: FieldInput, s: &FieldSettings) -> Fields {
    let nv = input.p.len();
    let soft = input
        .soft
        .iter()
        .zip(&input.area)
        .map(|(d, a)| *d * *a)
        .collect();
    let mut l0 = Level {
        p: input.p,
        n: input.n,
        area: input.area,
        graph: input.graph,
        colors: Vec::new(),
        children: Vec::new(),
        cq: input.cq,
        pin: input.pin,
        soft,
        q: vec![Vec3::ZERO; nv],
        o: vec![Vec3::ZERO; nv],
    };
    l0.colors = colour(&l0.graph);
    let mut levels = vec![l0];
    let mut parents: Vec<Vec<u32>> = Vec::new();
    while levels.len() < 40 {
        let last = levels.last().unwrap();
        if last.len() <= 8 {
            break;
        }
        let (c, parent) = coarsen(last);
        if c.len() as f64 > 0.97 * last.len() as f64 {
            break;
        }
        parents.push(parent);
        levels.push(c);
    }
    // Starting directions on the coarsest level.
    {
        let top = levels.last_mut().unwrap();
        for i in 0..top.len() {
            top.q[i] = if top.cq[i] != Vec3::ZERO {
                top.cq[i]
            } else {
                hashed_tangent(i as u64, top.n[i])
            };
        }
    }
    let last = levels.len() - 1;
    let sweeps: Vec<u32> = levels
        .iter()
        .enumerate()
        .map(|(l, lv)| level_iterations(lv, l, s))
        .collect();
    // Orientation, coarse to fine.
    for l in (0..=last).rev() {
        if l < last {
            let (fine, coarse) = levels.split_at_mut(l + 1);
            let (fine, coarse) = (&mut fine[l], &coarse[0]);
            let parent = &parents[l];
            fine.q = (0..fine.len())
                .into_par_iter()
                .map(|i| {
                    if fine.cq[i] != Vec3::ZERO {
                        fine.cq[i]
                    } else {
                        any_tangent(tangent(coarse.q[parent[i] as usize], fine.n[i]), fine.n[i])
                    }
                })
                .collect();
        }
        smooth_orientation(&mut levels[l], sweeps[l], s.alignment);
    }
    // Position, coarse to fine, starting from the lattice integrated
    // outward from the corners on the coarsest level.
    integrate_positions(&mut levels[last], s.h);
    for l in (0..=last).rev() {
        if l < last {
            let (fine, coarse) = levels.split_at_mut(l + 1);
            let (fine, coarse) = (&mut fine[l], &coarse[0]);
            let parent = &parents[l];
            fine.o = (0..fine.len())
                .into_par_iter()
                .map(|i| fine.constrained(i, coarse.o[parent[i] as usize], s.h))
                .collect();
        }
        smooth_position(&mut levels[l], sweeps[l], s.h);
    }
    Fields { levels }
}

/// Sweeps on level `l`: levels much finer than the lattice only polish what
/// the coarser ones settled, so they get a few; the finest level that is
/// not much finer gets twice the usual.
fn level_iterations(lv: &Level, l: usize, s: &FieldSettings) -> u32 {
    if lv.mean_edge() < 0.2 * s.h {
        3
    } else if l == 0 {
        s.iterations * 2
    } else {
        s.iterations
    }
}

/// Neighbours whose direction means nothing (an unconstrained corner).
#[inline]
fn direction_free(lv: &Level, j: usize) -> bool {
    matches!(lv.pin[j], Pin::Point(_)) && lv.cq[j] == Vec3::ZERO
}

fn smooth_orientation(lv: &mut Level, iterations: u32, alignment: f64) {
    for _ in 0..iterations {
        for color in &lv.colors {
            let new: Vec<Vec3> = color
                .par_iter()
                .map(|&i| orientation_update(lv, i as usize, alignment))
                .collect();
            for (&i, q) in color.iter().zip(new) {
                lv.q[i as usize] = q;
            }
        }
    }
}

fn orientation_update(lv: &Level, i: usize, alignment: f64) -> Vec3 {
    if lv.cq[i] != Vec3::ZERO {
        return lv.cq[i];
    }
    let n = lv.n[i];
    let mut sum = lv.q[i];
    let mut wsum = 0.0;
    let (nb, ws) = lv.graph.row(i);
    let add = |sum: &mut Vec3, wsum: &mut f64, qj: Vec3, nj: Vec3, w: f64| {
        let (a, b) = compat_orientation(*sum, n, qj, nj);
        let s = a * *wsum + b * w;
        let s = tangent(s, n);
        *wsum += w;
        if let Some(u) = s.try_normalize() {
            *sum = u;
        }
    };
    let s = lv.soft[i];
    if alignment > 0.0 && s != Vec3::ZERO && lv.area[i] > 0.0 {
        let strength = (s.length() / lv.area[i]).min(1.0);
        let wtot: f64 = ws.iter().sum();
        let d = tangent(s, n);
        if let Some(d) = d.try_normalize() {
            add(&mut sum, &mut wsum, d, n, alignment * strength * wtot);
        }
    }
    for (&j, &w) in nb.iter().zip(ws) {
        let j = j as usize;
        if direction_free(lv, j) || w <= 0.0 {
            continue;
        }
        add(&mut sum, &mut wsum, lv.q[j], lv.n[j], w);
    }
    if wsum > 0.0 { sum } else { lv.q[i] }
}

fn smooth_position(lv: &mut Level, iterations: u32, h: f64) {
    for _ in 0..iterations {
        for color in &lv.colors {
            let new: Vec<Vec3> = color
                .par_iter()
                .map(|&i| position_update(lv, i as usize, h))
                .collect();
            for (&i, o) in color.iter().zip(new) {
                lv.o[i as usize] = o;
            }
        }
    }
}

fn position_update(lv: &Level, i: usize, h: f64) -> Vec3 {
    let (p, n, q) = (lv.p[i], lv.n[i], lv.q[i]);
    if let Pin::Point(x) = lv.pin[i] {
        return x;
    }
    let mut sum = lv.o[i];
    let mut wsum = 0.0;
    let (nb, ws) = lv.graph.row(i);
    for (&j, &w) in nb.iter().zip(ws) {
        let j = j as usize;
        if w <= 0.0 {
            continue;
        }
        let (a, b) = if let Pin::Point(x) = lv.pin[j] {
            let target = x - n * n.dot(x - p);
            (round_position(sum, q, n, target, h), target)
        } else {
            let (_, qj) = compat_orientation(q, n, lv.q[j], lv.n[j]);
            compat_position(p, n, q, sum, lv.p[j], lv.n[j], qj, lv.o[j], h)
        };
        sum = (a * wsum + b * w) / (wsum + w);
        wsum += w;
        sum -= n * n.dot(sum - p);
    }
    if wsum == 0.0 {
        return lv.o[i];
    }
    if let Pin::Line(x, d) = lv.pin[i] {
        let x = x - n * n.dot(x - p);
        sum = x + d * d.dot(sum - x);
    }
    round_position(sum, q, n, p, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotations_match_the_index() {
        let n = Vec3::Z;
        let q0 = Vec3::new(1.0, 0.1, 0.0).normalize();
        for k in 0..4 {
            let q1 = rotate(Vec3::new(0.0, 1.0, 0.0), n, k);
            let (a, b) = compat_orientation_index(q0, n, q1, n);
            let r0 = rotate(q0, n, a);
            let r1 = rotate(q1, n, b);
            assert!(r0.dot(r1) > 0.9, "{k}: {r0} {r1}");
            let (u, v) = compat_orientation(q0, n, q1, n);
            assert!(u.dot(v) > 0.9);
        }
    }

    #[test]
    fn lattice_offsets_are_integer_steps() {
        let n = Vec3::Z;
        let q = Vec3::X;
        let o0 = Vec3::new(0.1, 0.0, 0.0);
        let o1 = Vec3::new(2.1, 1.0, 0.0);
        let (s0, s1, c) = compat_position_index(
            Vec3::new(0.4, 0.3, 0.0),
            n,
            q,
            o0,
            Vec3::new(1.4, 0.8, 0.0),
            n,
            q,
            o1,
            1.0,
        );
        assert!(c < 1e-18);
        // o1 - o0 = (2, 1) steps = s0 - s1.
        assert_eq!([s0[0] - s1[0], s0[1] - s1[1]], [2, 1]);
    }
}

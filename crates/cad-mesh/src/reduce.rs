//! Decimation by quadric error (Garland and Heckbert, "Surface
//! simplification using quadric error metrics", 1997).
//!
//! Every vertex carries the sum of the (area weighted) squared-distance
//! quadrics of the planes of its triangles. Edges are collapsed cheapest
//! first into the point that minimises the summed quadric, until the mesh
//! has the target number of triangles or the next collapse would move the
//! surface by more than the allowed error.
//!
//! Boundaries and sharp feature lines are kept: their edges add penalty
//! quadrics (planes through the edge, perpendicular to its triangles), a
//! vertex on a boundary or line only merges along it, a smooth vertex merges
//! into a boundary or feature vertex and never the other way, and the
//! corners where lines meet or a boundary turns by more than the feature
//! angle never move. A collapse is refused when it would
//! make the surface non-manifold (link condition), duplicate a triangle,
//! flip a triangle or create a needle. The collapses run in a fixed order
//! (cost, then vertex indices), so the result does not depend on the number
//! of threads; the quadrics and initial costs are computed in parallel.

use crate::curvature::to_f32;
use crate::features::sharp_edges;
use crate::topology::{MeshTopology, NONE, prev};
use crate::{Mesh, MeshGroup};
use cad_math::{DMat3, Vec3};
use rayon::prelude::*;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

/// A multiplicative hash for `u64` edge keys (the default SipHash is slow
/// for millions of lookups, and this one is the same in every run).
#[derive(Default)]
struct EdgeHasher(u64);

impl Hasher for EdgeHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }
    fn write_u64(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

type EdgeSet = HashSet<u64, BuildHasherDefault<EdgeHasher>>;

/// Settings for [`reduce`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReduceOptions {
    /// Stop at this many triangles (0: only `max_error` limits).
    pub target_triangles: usize,
    /// Largest allowed error, mm: the area-weighted root-mean-square
    /// distance of a merged vertex from the planes of the original triangles
    /// it stands for (a single point of the result may be further from the
    /// input, typically up to twice this). Infinity: only
    /// `target_triangles` limits.
    pub max_error: f64,
    /// Edges sharper than this (radians) are kept as feature lines; `None`
    /// treats every edge as smooth.
    pub feature_angle: Option<f64>,
    /// Boundary vertices never move or merge (otherwise boundaries are
    /// simplified along themselves).
    pub lock_boundary: bool,
    /// Weight of the boundary and feature penalty quadrics relative to the
    /// triangle quadrics.
    pub penalty: f64,
}

impl Default for ReduceOptions {
    fn default() -> Self {
        Self {
            target_triangles: 0,
            max_error: f64::INFINITY,
            feature_angle: Some(40f64.to_radians()),
            lock_boundary: false,
            penalty: 100.0,
        }
    }
}

impl ReduceOptions {
    /// Reduce to `n` triangles.
    pub fn to_triangles(n: usize) -> Self {
        Self {
            target_triangles: n,
            ..Self::default()
        }
    }

    /// Reduce as far as the error stays within `e` mm.
    pub fn to_error(e: f64) -> Self {
        Self {
            max_error: e,
            ..Self::default()
        }
    }
}

/// The result of [`reduce`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reduced {
    /// The decimated mesh (triangles in their original order, groups
    /// shrunk to match).
    pub mesh: Mesh,
    /// For every input vertex, the output vertex it was merged into
    /// ([`NONE`] for a vertex no triangle used).
    pub vertex_map: Vec<u32>,
    /// The largest error (as in [`ReduceOptions::max_error`]) of a collapse
    /// that was made, mm.
    pub max_error: f64,
}

/// A symmetric quadric `vᵀ A v + 2 bᵀ v + c` and the triangle area it
/// stands for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Quadric {
    a: [f64; 6],
    b: [f64; 3],
    c: f64,
    area: f64,
}

impl Quadric {
    /// Squared distance to the plane through `p` with unit normal `n`, times
    /// `w`.
    fn plane(n: Vec3, p: Vec3, w: f64) -> Self {
        let d = -n.dot(p);
        Quadric {
            a: [
                w * n.x * n.x,
                w * n.x * n.y,
                w * n.x * n.z,
                w * n.y * n.y,
                w * n.y * n.z,
                w * n.z * n.z,
            ],
            b: [w * d * n.x, w * d * n.y, w * d * n.z],
            c: w * d * d,
            area: 0.0,
        }
    }

    fn add(&mut self, o: &Quadric) {
        for i in 0..6 {
            self.a[i] += o.a[i];
        }
        for i in 0..3 {
            self.b[i] += o.b[i];
        }
        self.c += o.c;
        self.area += o.area;
    }

    fn sum(&self, o: &Quadric) -> Quadric {
        let mut s = *self;
        s.add(o);
        s
    }

    fn eval(&self, v: Vec3) -> f64 {
        let [xx, xy, xz, yy, yz, zz] = self.a;
        let av = Vec3::new(
            xx * v.x + xy * v.y + xz * v.z,
            xy * v.x + yy * v.y + yz * v.z,
            xz * v.x + yz * v.y + zz * v.z,
        );
        (v.dot(av) + 2.0 * Vec3::from_array(self.b).dot(v) + self.c).max(0.0)
    }

    /// The point of least error, if the quadric pins one down.
    fn minimum(&self) -> Option<Vec3> {
        let [xx, xy, xz, yy, yz, zz] = self.a;
        let m = DMat3::from_cols(
            Vec3::new(xx, xy, xz),
            Vec3::new(xy, yy, yz),
            Vec3::new(xz, yz, zz),
        );
        let det = m.determinant();
        let scale = xx + yy + zz;
        if det.is_nan() || det.abs() <= 1e-9 * scale * scale * scale {
            return None;
        }
        let v = m.inverse() * -Vec3::from_array(self.b);
        v.is_finite().then_some(v)
    }
}

/// Meshes with at least two of these per piece are decimated in parallel
/// pieces first.
const CHUNK_TRIANGLES: usize = 125_000;

/// Vertex flags.
const BOUNDARY: u8 = 1;
const FEATURE: u8 = 2;
/// Never moves (pinch, line corner, locked boundary).
const FIXED: u8 = 4;
/// Takes no part in any collapse (shared by pieces decimated separately:
/// their link conditions cannot see each other's triangles).
const FROZEN: u8 = 8;

/// A candidate collapse: `remove` merges into `keep`, which moves to `pos`.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    cost: f64,
    keep: u32,
    remove: u32,
    pos: Vec3,
}

/// A heap entry (kept small: the heap holds several per edge). It is
/// current when recomputing the candidate gives the same cost.
#[derive(Clone, Copy, Debug)]
struct Entry {
    cost: f64,
    keep: u32,
    remove: u32,
}

impl From<&Candidate> for Entry {
    fn from(c: &Candidate) -> Self {
        Entry {
            cost: c.cost,
            keep: c.keep,
            remove: c.remove,
        }
    }
}

impl PartialEq for Entry {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Entry {}
impl PartialOrd for Entry {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Entry {
    /// Reversed, so the max-heap pops the cheapest first.
    fn cmp(&self, o: &Self) -> Ordering {
        o.cost
            .total_cmp(&self.cost)
            .then(o.keep.cmp(&self.keep))
            .then(o.remove.cmp(&self.remove))
    }
}

fn edge_key(a: u32, b: u32) -> u64 {
    ((a.min(b) as u64) << 32) | a.max(b) as u64
}

struct State {
    pos: Vec<Vec3>,
    quad: Vec<Quadric>,
    tris: Vec<[u32; 3]>,
    tri_alive: Vec<bool>,
    vtris: Vec<Vec<u32>>,
    flags: Vec<u8>,
    parent: Vec<u32>,
    feature_edges: EdgeSet,
    alive_tris: usize,
}

impl State {
    /// Triangles shared by `a` and `b`.
    fn shared(&self, a: u32, b: u32) -> usize {
        self.vtris[a as usize]
            .iter()
            .filter(|&&t| self.tris[t as usize].contains(&b))
            .count()
    }

    fn neighbors(&self, v: u32, out: &mut Vec<u32>) {
        out.clear();
        for &t in &self.vtris[v as usize] {
            out.extend(self.tris[t as usize].iter().filter(|&&x| x != v));
        }
        out.sort_unstable();
        out.dedup();
    }

    /// The best collapse of edge `(a, b)` under the boundary / feature /
    /// fixed rules, if any is allowed.
    fn candidate(&self, a: u32, b: u32) -> Option<Candidate> {
        let (fa, fb) = (self.flags[a as usize], self.flags[b as usize]);
        if (fa | fb) & FROZEN != 0 {
            return None;
        }
        // Which end must stay where it is (None: free to move both).
        let mut forced: Option<u32> = None;
        let mut force = |v: u32| -> bool {
            match forced {
                Some(f) if f != v => false,
                _ => {
                    forced = Some(v);
                    true
                }
            }
        };
        if fa & FIXED != 0 && !force(a) || fb & FIXED != 0 && !force(b) {
            return None;
        }
        let (ba, bb) = (fa & BOUNDARY != 0, fb & BOUNDARY != 0);
        if ba && bb {
            if self.shared(a, b) != 1 {
                return None;
            }
        } else if ba && !force(a) || bb && !force(b) {
            return None;
        }
        let (ea, eb) = (fa & FEATURE != 0, fb & FEATURE != 0);
        if ea && eb {
            if !self.feature_edges.contains(&edge_key(a, b)) && !(ba && bb) {
                return None;
            }
        } else if ea && !force(a) || eb && !force(b) {
            return None;
        }
        let q = self.quad[a as usize].sum(&self.quad[b as usize]);
        let (pa, pb) = (self.pos[a as usize], self.pos[b as usize]);
        let (keep, remove, pos) = match forced {
            Some(k) => (k, if k == a { b } else { a }, self.pos[k as usize]),
            None => {
                let (keep, remove) = (a.min(b), a.max(b));
                let len = (pa - pb).length();
                let pos = q
                    .minimum()
                    .filter(|p| (*p - (pa + pb) * 0.5).length() <= 2.0 * len)
                    .unwrap_or_else(|| {
                        let mid = (pa + pb) * 0.5;
                        [pa, mid, pb]
                            .into_iter()
                            .min_by(|x, y| q.eval(*x).total_cmp(&q.eval(*y)))
                            .unwrap()
                    });
                (keep, remove, pos)
            }
        };
        Some(Candidate {
            cost: q.eval(pos),
            keep,
            remove,
            pos,
        })
    }

    /// May `c.remove` merge into `c.keep` at `c.pos`?
    fn collapse_ok(&self, c: &Candidate, na: &mut Vec<u32>, nb: &mut Vec<u32>) -> bool {
        let (k, r) = (c.keep, c.remove);
        // Link condition: the common neighbours are exactly the corners
        // opposite the edge.
        self.neighbors(k, na);
        self.neighbors(r, nb);
        let opposite = self.shared(k, r);
        if opposite == 0 {
            return false;
        }
        let common = na.iter().filter(|x| nb.binary_search(x).is_ok()).count();
        if common != opposite {
            return false;
        }
        // An interior edge whose opposite corners would be left with two
        // triangles folds the surface flat.
        if opposite == 2 && na.len() + nb.len() <= 6 {
            return false;
        }
        // Moved triangles: no duplicates, no flips, no needles.
        for (v, other) in [(k, r), (r, k)] {
            for &t in &self.vtris[v as usize] {
                let tri = self.tris[t as usize];
                if tri.contains(&other) {
                    continue;
                }
                let old = tri.map(|x| self.pos[x as usize]);
                let new = tri.map(|x| if x == v { c.pos } else { self.pos[x as usize] });
                let n_old = (old[1] - old[0]).cross(old[2] - old[0]);
                let n_new = (new[1] - new[0]).cross(new[2] - new[0]);
                let (lo, ln) = (n_old.length(), n_new.length());
                if ln <= 1e-14 || n_old.dot(n_new) < 0.2 * lo * ln {
                    return false;
                }
                let quality = |p: [Vec3; 3], area2: f64| {
                    let s = (p[1] - p[0]).length_squared()
                        + (p[2] - p[1]).length_squared()
                        + (p[0] - p[2]).length_squared();
                    if s > 0.0 {
                        2.0 * 3f64.sqrt() * area2 / s
                    } else {
                        0.0
                    }
                };
                let (q_old, q_new) = (quality(old, lo), quality(new, ln));
                if q_new < 0.02 && q_new < q_old {
                    return false;
                }
                if v == r {
                    // After the merge, does this triangle already exist at k?
                    let mut s = tri.map(|x| if x == r { k } else { x });
                    s.sort_unstable();
                    for &u in &self.vtris[k as usize] {
                        let mut o = self.tris[u as usize];
                        o.sort_unstable();
                        if o == s {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    fn collapse(&mut self, c: &Candidate, nbuf: &mut Vec<u32>) {
        let (k, r) = (c.keep, c.remove);
        self.neighbors(r, nbuf);
        for &x in nbuf.iter() {
            if self.feature_edges.remove(&edge_key(r, x)) && x != k {
                self.feature_edges.insert(edge_key(k, x));
            }
        }
        self.pos[k as usize] = c.pos;
        let qr = self.quad[r as usize];
        self.quad[k as usize].add(&qr);
        self.parent[r as usize] = k;
        let rt = std::mem::take(&mut self.vtris[r as usize]);
        for t in rt {
            let tri = self.tris[t as usize];
            if tri.contains(&k) {
                self.tri_alive[t as usize] = false;
                self.alive_tris -= 1;
                for x in tri {
                    if x != r {
                        self.vtris[x as usize].retain(|&y| y != t);
                    }
                }
            } else {
                self.tris[t as usize] = tri.map(|x| if x == r { k } else { x });
                self.vtris[k as usize].push(t);
            }
        }
        self.flags[k as usize] |= self.flags[r as usize] & BOUNDARY;
        // Feature corner check after the merge.
        self.neighbors(k, nbuf);
        let deg = nbuf
            .iter()
            .filter(|&&x| self.feature_edges.contains(&edge_key(k, x)))
            .count();
        if deg > 0 {
            self.flags[k as usize] |= FEATURE;
            if deg != 2 {
                self.flags[k as usize] |= FIXED;
            }
        }
    }

    /// Greedy collapses, cheapest first, until `target` triangles are left
    /// or nothing more is allowed; returns the largest error made.
    fn run(&mut self, target: usize, max_err2: f64) -> f64 {
        let mut max_seen: f64 = 0.0;
        let (mut na, mut nb) = (Vec::new(), Vec::new());
        for _round in 0..4 {
            if self.alive_tris <= target {
                break;
            }
            // All current edges.
            let edges: Vec<(u32, u32)> = {
                let mut e: Vec<(u32, u32)> = self
                    .tris
                    .par_iter()
                    .zip(self.tri_alive.par_iter())
                    .filter(|&(_, &alive)| alive)
                    .flat_map_iter(|(t, _)| {
                        let t = *t;
                        (0..3).map(move |k| {
                            let (a, b) = (t[k], t[(k + 1) % 3]);
                            (a.min(b), a.max(b))
                        })
                    })
                    .collect();
                e.par_sort_unstable();
                e.dedup();
                e
            };
            let mut heap: BinaryHeap<Entry> = BinaryHeap::from(
                edges
                    .par_iter()
                    .filter_map(|&(a, b)| self.candidate(a, b).map(|c| Entry::from(&c)))
                    .collect::<Vec<_>>(),
            );
            let before = self.alive_tris;
            while let Some(entry) = heap.pop() {
                if self.alive_tris <= target {
                    break;
                }
                let (k, r) = (entry.keep as usize, entry.remove as usize);
                if self.parent[k] != entry.keep || self.parent[r] != entry.remove {
                    continue;
                }
                // Stale entries (an end moved since) no longer match.
                let Some(c) = self.candidate(entry.keep, entry.remove) else {
                    continue;
                };
                if c.keep != entry.keep || c.cost.to_bits() != entry.cost.to_bits() {
                    continue;
                }
                let area = self.quad[k].area + self.quad[r].area;
                let err2 = if area > 0.0 { c.cost / area } else { 0.0 };
                if err2 > max_err2 {
                    continue;
                }
                if !self.collapse_ok(&c, &mut na, &mut nb) {
                    continue;
                }
                self.collapse(&c, &mut na);
                max_seen = max_seen.max(err2.sqrt());
                self.neighbors(c.keep, &mut nb);
                for &x in &nb {
                    if let Some(nc) = self.candidate(c.keep, x) {
                        heap.push(Entry::from(&nc));
                    }
                }
            }
            if self.alive_tris == before {
                break;
            }
        }
        max_seen
    }

    /// Decimates `chunks` pieces of the mesh (runs of triangles in Morton
    /// order of their centres) in parallel, the vertices they share left
    /// out of every collapse,
    /// each to twice its share of `target`, and merges the results. The
    /// pieces depend only on the mesh, so the result does not depend on the
    /// number of threads. Returns the largest error made.
    fn chunked(&mut self, chunks: usize, target: usize, max_err2: f64) -> f64 {
        let alive: Vec<u32> = (0..self.tris.len() as u32)
            .filter(|&t| self.tri_alive[t as usize])
            .collect();
        let n = alive.len();
        // Morton order of the triangle centres.
        let (mut lo, mut hi) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for p in &self.pos {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        let scale = (hi - lo).max_element().max(1e-300);
        let spread = |x: u64| {
            let mut x = x & 0x1f_ffff;
            x = (x | x << 32) & 0x1f_0000_0000_ffff;
            x = (x | x << 16) & 0x1f_0000_ff00_00ff;
            x = (x | x << 8) & 0x100f_00f0_0f00_f00f;
            x = (x | x << 4) & 0x10c3_0c30_c30c_30c3;
            (x | x << 2) & 0x1249_2492_4924_9249
        };
        let mut order: Vec<(u64, u32)> = alive
            .par_iter()
            .map(|&t| {
                let c = self.tris[t as usize]
                    .iter()
                    .map(|&v| self.pos[v as usize])
                    .sum::<Vec3>()
                    / 3.0;
                let q =
                    ((c - lo) / scale * 2_097_151.0).clamp(Vec3::ZERO, Vec3::splat(2_097_151.0));
                let code = spread(q.x as u64) | spread(q.y as u64) << 1 | spread(q.z as u64) << 2;
                (code, t)
            })
            .collect();
        order.par_sort_unstable();
        // Piece c holds order[c n / chunks .. (c + 1) n / chunks].
        let range = |c: usize| c * n / chunks..(c + 1) * n / chunks;
        let mut chunk_of = vec![u32::MAX; self.tris.len()];
        for c in 0..chunks {
            for &(_, t) in &order[range(c)] {
                chunk_of[t as usize] = c as u32;
            }
        }
        // Vertices used by several pieces stay frozen there.
        let border: Vec<bool> = self
            .vtris
            .par_iter()
            .map(|ts| {
                ts.first().is_some_and(|&t0| {
                    ts.iter()
                        .any(|&t| chunk_of[t as usize] != chunk_of[t0 as usize])
                })
            })
            .collect();
        let pieces: Vec<Vec<u32>> = (0..chunks)
            .map(|c| order[range(c)].iter().map(|&(_, t)| t).collect())
            .collect();
        let this = &*self;
        let results: Vec<(Vec<u32>, State, f64)> = pieces
            .par_iter()
            .map(|tris| {
                let mut gv: Vec<u32> = tris.iter().flat_map(|&t| this.tris[t as usize]).collect();
                gv.sort_unstable();
                gv.dedup();
                let local = |g: u32| gv.binary_search(&g).unwrap() as u32;
                let ltris: Vec<[u32; 3]> = tris
                    .iter()
                    .map(|&t| this.tris[t as usize].map(local))
                    .collect();
                let mut vtris = vec![Vec::new(); gv.len()];
                for (j, t) in ltris.iter().enumerate() {
                    for &v in t {
                        vtris[v as usize].push(j as u32);
                    }
                }
                let mut feature_edges = EdgeSet::default();
                for t in tris {
                    let tri = this.tris[*t as usize];
                    for k in 0..3 {
                        let (a, b) = (tri[k], tri[(k + 1) % 3]);
                        if this.feature_edges.contains(&edge_key(a, b)) {
                            feature_edges.insert(edge_key(local(a), local(b)));
                        }
                    }
                }
                let mut st = State {
                    pos: gv.iter().map(|&g| this.pos[g as usize]).collect(),
                    quad: gv.iter().map(|&g| this.quad[g as usize]).collect(),
                    tri_alive: vec![true; ltris.len()],
                    alive_tris: ltris.len(),
                    tris: ltris,
                    vtris,
                    flags: gv
                        .iter()
                        .map(|&g| {
                            this.flags[g as usize] | if border[g as usize] { FROZEN } else { 0 }
                        })
                        .collect(),
                    parent: (0..gv.len() as u32).collect(),
                    feature_edges,
                };
                let share = if target == 0 {
                    0
                } else {
                    (2 * target * tris.len()).div_ceil(n)
                };
                let err = st.run(share, max_err2);
                (gv, st, err)
            })
            .collect();
        // Merge in piece order.
        let mut max_seen: f64 = 0.0;
        let mut feature_edges = EdgeSet::default();
        for ((gv, st, err), tris) in results.into_iter().zip(&pieces) {
            max_seen = max_seen.max(err);
            for (i, &g) in gv.iter().enumerate() {
                let g = g as usize;
                if !border[g] {
                    self.pos[g] = st.pos[i];
                    self.quad[g] = st.quad[i];
                    self.flags[g] = st.flags[i];
                    self.parent[g] = gv[st.parent[i] as usize];
                }
            }
            for (j, &t) in tris.iter().enumerate() {
                if st.tri_alive[j] {
                    self.tris[t as usize] = st.tris[j].map(|v| gv[v as usize]);
                } else {
                    self.tri_alive[t as usize] = false;
                }
            }
            for &key in &st.feature_edges {
                let (a, b) = ((key >> 32) as usize, (key & 0xffff_ffff) as usize);
                feature_edges.insert(edge_key(gv[a], gv[b]));
            }
        }
        self.feature_edges = feature_edges;
        for l in &mut self.vtris {
            l.clear();
        }
        self.alive_tris = 0;
        for (t, tri) in self.tris.iter().enumerate() {
            if self.tri_alive[t] {
                self.alive_tris += 1;
                for &v in tri {
                    self.vtris[v as usize].push(t as u32);
                }
            }
        }
        max_seen
    }
}

/// Decimates `mesh` (see the module documentation).
pub fn reduce(mesh: &Mesh, topo: &MeshTopology, opts: &ReduceOptions) -> Reduced {
    let nv = mesh.positions.len();
    let sharp = opts
        .feature_angle
        .map(|a| sharp_edges(mesh, topo, a))
        .unwrap_or_else(|| vec![false; topo.edge_count()]);
    let pos: Vec<Vec3> = (0..nv as u32).map(|v| mesh.point(v)).collect();
    // Flags.
    let mut flags = vec![0u8; nv];
    let mut feature_edges = EdgeSet::default();
    let mut feature_deg = vec![0u32; nv];
    for e in 0..topo.edge_count() as u32 {
        let [a, b] = topo.edge(e);
        if topo.is_boundary_edge(e) {
            flags[a as usize] |= BOUNDARY;
            flags[b as usize] |= BOUNDARY;
        } else if sharp[e as usize] {
            feature_edges.insert(edge_key(a, b));
            feature_deg[a as usize] += 1;
            feature_deg[b as usize] += 1;
        }
    }
    // Boundary corners: where the boundary turns by more than the feature
    // angle (or branches).
    let mut boundary_nb: Vec<[u32; 2]> = vec![[NONE; 2]; nv];
    let mut boundary_deg = vec![0u32; nv];
    for e in 0..topo.edge_count() as u32 {
        if topo.is_boundary_edge(e) {
            let [a, b] = topo.edge(e);
            for (x, y) in [(a, b), (b, a)] {
                let d = &mut boundary_deg[x as usize];
                if *d < 2 {
                    boundary_nb[x as usize][*d as usize] = y;
                }
                *d += 1;
            }
        }
    }
    let corner_cos = opts.feature_angle.map_or(-1.0, f64::cos);
    for v in 0..nv {
        match boundary_deg[v] {
            0 => {}
            2 => {
                let [a, b] = boundary_nb[v];
                let p = pos[v];
                let (da, db) = (
                    (p - pos[a as usize]).normalize(),
                    (pos[b as usize] - p).normalize(),
                );
                if da.dot(db) < corner_cos {
                    flags[v] |= FIXED;
                }
            }
            _ => flags[v] |= FIXED,
        }
        if feature_deg[v] > 0 {
            flags[v] |= FEATURE;
            if feature_deg[v] != 2 {
                flags[v] |= FIXED;
            }
        }
        if topo.is_nonmanifold_vertex(v as u32)
            || opts.lock_boundary && flags[v] & BOUNDARY != 0
            || topo.vertex_corners(v as u32).is_empty()
        {
            flags[v] |= FIXED;
        }
    }
    // Quadrics: triangle planes weighted by area, plus penalty planes on
    // boundary and feature edges.
    let quad: Vec<Quadric> = (0..nv as u32)
        .into_par_iter()
        .map(|v| {
            let mut q = Quadric::default();
            for &c in topo.vertex_corners(v) {
                let t = c / 3;
                let [a, b, cc] = mesh.corners(t as usize);
                let cr = (b - a).cross(cc - a);
                let area = 0.5 * cr.length();
                let Some(n) = cr.try_normalize() else {
                    continue;
                };
                let mut fq = Quadric::plane(n, a, area);
                fq.area = area;
                q.add(&fq);
                for h in [c, prev(c)] {
                    let e = topo.half_edge_edge(h);
                    if e == NONE || !(topo.is_boundary_edge(e) || sharp[e as usize]) {
                        continue;
                    }
                    let [x, y] = topo.edge(e);
                    let (px, py) = (mesh.point(x), mesh.point(y));
                    let d = py - px;
                    if let Some(pn) = d.cross(n).try_normalize() {
                        q.add(&Quadric::plane(pn, px, opts.penalty * d.length_squared()));
                    }
                }
            }
            q
        })
        .collect();
    let mut vtris: Vec<Vec<u32>> = (0..nv as u32)
        .into_par_iter()
        .map(|v| topo.vertex_triangles(v).collect())
        .collect();
    for l in &mut vtris {
        l.dedup();
    }
    let mut st = State {
        pos,
        quad,
        tris: mesh.triangles.clone(),
        tri_alive: vec![true; mesh.triangles.len()],
        vtris,
        flags,
        parent: (0..nv as u32).collect(),
        feature_edges,
        alive_tris: mesh.triangles.len(),
    };
    // Degenerate triangles (a repeated vertex) are dropped up front.
    for t in 0..st.tris.len() {
        let [a, b, c] = st.tris[t];
        if a == b || b == c || a == c {
            st.tri_alive[t] = false;
            st.alive_tris -= 1;
            for x in [a, b, c] {
                st.vtris[x as usize].retain(|&y| y != t as u32);
            }
        }
    }
    let max_err2 = opts.max_error * opts.max_error;
    let mut max_seen: f64 = 0.0;
    let chunks = st.alive_tris / CHUNK_TRIANGLES;
    if chunks >= 2 && st.alive_tris > opts.target_triangles {
        max_seen = st.chunked(chunks, opts.target_triangles, max_err2);
    }
    max_seen = max_seen.max(st.run(opts.target_triangles, max_err2));
    finish(mesh, st, max_seen)
}

/// Compacts the surviving triangles and vertices.
fn finish(mesh: &Mesh, st: State, max_error: f64) -> Reduced {
    let nv = mesh.positions.len();
    let mut used = vec![false; nv];
    for (t, tri) in st.tris.iter().enumerate() {
        if st.tri_alive[t] {
            for &v in tri {
                used[v as usize] = true;
            }
        }
    }
    let mut new_index = vec![NONE; nv];
    let mut positions = Vec::new();
    for v in 0..nv {
        if used[v] {
            new_index[v] = positions.len() as u32;
            positions.push(to_f32(st.pos[v]));
        }
    }
    let root = |mut v: u32| {
        while st.parent[v as usize] != v {
            v = st.parent[v as usize];
        }
        v
    };
    let vertex_map = (0..nv as u32)
        .map(|v| new_index[root(v) as usize])
        .collect();
    let mut triangles = Vec::with_capacity(st.alive_tris);
    let mut groups = Vec::with_capacity(mesh.groups.len());
    for g in &mesh.groups {
        let start = triangles.len() as u32;
        for t in g.start as usize..(g.start + g.count) as usize {
            if st.tri_alive[t] {
                triangles.push(st.tris[t].map(|v| new_index[v as usize]));
            }
        }
        groups.push(MeshGroup {
            name: g.name.clone(),
            start,
            count: triangles.len() as u32 - start,
        });
    }
    if mesh.groups.is_empty() {
        for (t, tri) in st.tris.iter().enumerate() {
            if st.tri_alive[t] {
                triangles.push(tri.map(|v| new_index[v as usize]));
            }
        }
    }
    Reduced {
        mesh: Mesh {
            positions,
            triangles,
            groups,
        },
        vertex_map,
        max_error,
    }
}

impl Mesh {
    /// Decimated copy (see [`reduce`]).
    pub fn reduce(&self, topo: &MeshTopology, opts: &ReduceOptions) -> Reduced {
        reduce(self, topo, opts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{cube_soup, cube_sphere, grid, icosphere, tube};

    fn fine_box() -> Mesh {
        // A 4 x 2 x 1 box with every face finely gridded.
        let mut soup = Vec::new();
        let size = [4.0f32, 2.0, 1.0];
        let n = 16;
        for axis in 0..3 {
            for side in [0.0f32, 1.0] {
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let at = |i: u32, j: u32| {
                    let mut p = [0.0f32; 3];
                    p[axis] = side * size[axis];
                    p[u] = size[u] * i as f32 / n as f32;
                    p[v] = size[v] * j as f32 / n as f32;
                    p
                };
                for j in 0..n {
                    for i in 0..n {
                        let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
                        if side == 0.0 {
                            soup.extend([a, c, b, a, d, c]);
                        } else {
                            soup.extend([a, b, c, a, c, d]);
                        }
                    }
                }
            }
        }
        Mesh::from_soup(&soup)
    }

    #[test]
    fn a_sphere_reduces_to_the_target_and_stays_closed_and_round() {
        let m = icosphere(10.0, 5); // 20 480 triangles
        let topo = m.topology();
        let r = reduce(&m, &topo, &ReduceOptions::to_triangles(2000));
        assert!(r.mesh.triangle_count() <= 2000 && r.mesh.triangle_count() >= 1990);
        let p = r.mesh.props();
        assert!(p.closed());
        let t = r.mesh.topology();
        assert!(t.is_closed_manifold());
        let v0 = 4.0 / 3.0 * std::f64::consts::PI * 1000.0;
        assert!((p.volume - v0).abs() / v0 < 0.01, "{}", p.volume);
        for q in &r.mesh.positions {
            let d = crate::curvature::to_vec3(*q).length();
            assert!((d - 10.0).abs() < 0.1, "{d}");
        }
        // Every input vertex maps to an output vertex.
        assert!(
            r.vertex_map
                .iter()
                .all(|&v| (v as usize) < r.mesh.vertex_count())
        );
    }

    #[test]
    fn a_box_keeps_its_corners_edges_and_volume() {
        let m = fine_box();
        let topo = m.topology();
        let r = reduce(&m, &topo, &ReduceOptions::to_triangles(0));
        let p = r.mesh.props();
        assert!(p.closed());
        assert!((p.volume - 8.0).abs() < 1e-4, "{}", p.volume);
        assert!((p.area - 28.0).abs() < 1e-4, "{}", p.area);
        // Flat faces collapse to almost nothing.
        assert!(r.mesh.triangle_count() < 100, "{}", r.mesh.triangle_count());
        assert!(r.max_error < 1e-6);
        // Corners stay.
        for corner in [[0.0, 0.0, 0.0], [4.0, 2.0, 1.0], [4.0, 0.0, 1.0]] {
            assert!(r.mesh.positions.contains(&corner));
        }
        let c = Mesh::from_soup(&cube_soup());
        let rc = reduce(&c, &c.topology(), &ReduceOptions::to_triangles(0));
        assert_eq!(rc.mesh.triangle_count(), 12);
    }

    #[test]
    fn the_error_limit_stops_reduction_and_boundaries_stay() {
        let m = tube(5.0, 10.0, 64, 20);
        let topo = m.topology();
        let loose = reduce(&m, &topo, &ReduceOptions::to_error(0.05));
        let tight = reduce(&m, &topo, &ReduceOptions::to_error(0.001));
        assert!(loose.mesh.triangle_count() < tight.mesh.triangle_count());
        assert!(loose.max_error <= 0.05 && tight.max_error <= 0.001);
        // Both rims are still boundary loops at z = 0 and z = 10.
        let t = loose.mesh.topology();
        assert_eq!(t.boundary_loop_count(), 2);
        for l in t.boundary_loops() {
            let z: Vec<f32> = l
                .iter()
                .map(|&v| loose.mesh.positions[v as usize][2])
                .collect();
            assert!(z.iter().all(|&x| (x - z[0]).abs() < 1e-3), "{z:?}");
            assert!(z[0].abs() < 1e-3 || (z[0] - 10.0).abs() < 1e-3);
            for &v in l {
                let p = loose.mesh.positions[v as usize];
                // A root-mean-square limit: single vertices may sit further
                // out (QEM puts them where tangent planes meet).
                assert!(((p[0] * p[0] + p[1] * p[1]).sqrt() - 5.0).abs() < 0.15);
            }
        }
        // A locked boundary keeps every rim vertex.
        let locked = reduce(
            &m,
            &topo,
            &ReduceOptions {
                lock_boundary: true,
                ..ReduceOptions::to_triangles(100)
            },
        );
        let t = locked.mesh.topology();
        assert_eq!(t.boundary_loops().map(|l| l.len()).sum::<usize>(), 128);
        // A flat grid reduces to two triangles' worth of boundary.
        let g = grid(10, 10, 1.0);
        let rg = reduce(&g, &g.topology(), &ReduceOptions::to_triangles(0));
        assert!((rg.mesh.props().area - 100.0).abs() < 1e-4);
        assert!(
            rg.mesh.triangle_count() <= 4,
            "{}",
            rg.mesh.triangle_count()
        );
    }

    #[test]
    fn large_meshes_reduce_in_pieces_without_seams() {
        // 270 000 triangles: two pieces decimated in parallel, then merged.
        let m = cube_sphere(20.0, 150);
        assert!(m.triangle_count() >= 2 * CHUNK_TRIANGLES);
        let topo = m.topology();
        let opts = ReduceOptions::to_triangles(4000);
        let r = reduce(&m, &topo, &opts);
        assert!(r.mesh.triangle_count() <= 4000 && r.mesh.triangle_count() > 3900);
        let t = r.mesh.topology();
        assert!(t.is_closed_manifold());
        for q in &r.mesh.positions {
            let d = crate::curvature::to_vec3(*q).length();
            assert!((d - 20.0).abs() < 0.1, "{d}");
        }
        // Even edge lengths: no dense seam left where the pieces met.
        let lens: Vec<f64> = t
            .edges()
            .iter()
            .map(|&[a, b]| (r.mesh.point(a) - r.mesh.point(b)).length())
            .collect();
        let mean = lens.iter().sum::<f64>() / lens.len() as f64;
        let short = lens.iter().filter(|&&l| l < 0.25 * mean).count();
        assert!(
            short < lens.len() / 100,
            "{short} short edges of {}",
            lens.len()
        );
        let one = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap()
            .install(|| reduce(&m, &topo, &opts));
        assert_eq!(r, one);
    }

    #[test]
    fn reduction_is_repeatable() {
        let m = icosphere(3.0, 4);
        let topo = m.topology();
        let a = reduce(&m, &topo, &ReduceOptions::to_triangles(500));
        let b = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap()
            .install(|| reduce(&m, &topo, &ReduceOptions::to_triangles(500)));
        assert_eq!(a, b);
    }
}

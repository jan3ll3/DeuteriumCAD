//! Turning the position field into a polygon mesh.
//!
//! Instant Meshes collapses the vertex graph by lattice point and then
//! searches the graph for faces, which can leave holes and non-manifold
//! spots. Here the extraction works on the triangle mesh itself so every
//! step keeps a valid 2-manifold:
//!
//! 1. every mesh edge is classified by the integer lattice offset between
//!    its ends: zero (same lattice point), a unit step, a diagonal step, or
//!    longer;
//! 2. edges with zero offset are collapsed (the vertex farther from its
//!    lattice point into the nearer one, feature vertices only along their
//!    line, corners never) under the link condition, so each lattice point
//!    ends up as one vertex and the topology never changes; then edges much
//!    shorter than the lattice spacing that are left (a lattice point the
//!    link condition kept in two pieces, a feature line crossing the
//!    lattice at an angle) go the same way, shortest first;
//! 3. what is left is a triangulation of the lattice points: each lattice
//!    cell is two triangles meeting at a diagonal edge, so the diagonals
//!    are dissolved (best pairs first, never a feature edge, never leaving
//!    a vertex with fewer than three edges), then leftover triangle pairs
//!    that make well-shaped quads.
//!
//! Orientation singularities and places where the lattice does not close
//! up leave triangles (`cleanup.rs` pairs most of them off later); the
//! topology always matches the input's. A vertex is placed at the mean of
//! its cluster's lattice points (a feature vertex at the mean of its
//! cluster's feature members, a corner at the corner).

use super::Kind;
use super::field::{Level, compat_orientation_index, compat_position_index, rotate};
use crate::Mesh;
use crate::remesh::Hm;
use crate::topology::{MeshTopology, NONE, next, prev};
use cad_math::Vec3;

/// Edges shorter than this many lattice spacings are collapsed at the end.
const SHORT: f64 = 0.35;

/// How two lattice points relate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Zero,
    Unit,
    Diagonal,
    Long,
}

fn class_of(d: [i64; 2]) -> Class {
    match (d[0].abs(), d[1].abs()) {
        (0, 0) => Class::Zero,
        (1, 0) | (0, 1) => Class::Unit,
        (1, 1) => Class::Diagonal,
        _ => Class::Long,
    }
}

/// The lattice offset from vertex `i`'s lattice point to vertex `j`'s, in
/// steps of `i`'s cross.
pub(crate) fn offset(lv: &Level, kind: &[Kind], i: usize, j: usize, h: f64) -> [i64; 2] {
    let (ci, cj) = (kind[i] == Kind::Corner, kind[j] == Kind::Corner);
    if ci && cj {
        let d = (lv.p[i] - lv.p[j]).length() / h;
        return if d < 0.5 {
            [0, 0]
        } else if d < 1.25 {
            [1, 0]
        } else if d < 1.6 {
            [1, 1]
        } else {
            [2, 0]
        };
    }
    if ci {
        let d = offset(lv, kind, j, i, h);
        return [-d[0], -d[1]];
    }
    let (p, n, q, o) = (lv.p[i], lv.n[i], lv.q[i], lv.o[i]);
    if cj {
        let x = lv.p[j];
        let target = x - n * n.dot(x - p);
        let d = target - o;
        let t = n.cross(q);
        return [(q.dot(d) / h).round() as i64, (t.dot(d) / h).round() as i64];
    }
    let (a, b) = compat_orientation_index(q, n, lv.q[j], lv.n[j]);
    let qj = rotate(lv.q[j], lv.n[j], b - a);
    let (s0, s1, _) = compat_position_index(p, n, q, o, lv.p[j], lv.n[j], qj, lv.o[j], h);
    [s0[0] - s1[0], s0[1] - s1[1]]
}

/// The extracted mesh before projection.
pub(crate) struct Extracted {
    /// Lattice positions of the output vertices.
    pub positions: Vec<Vec3>,
    /// Working-mesh vertex each output vertex stands for.
    pub source: Vec<u32>,
    /// Kind of each output vertex.
    pub kind: Vec<Kind>,
    pub faces: Vec<Vec<u32>>,
    /// Feature edges between two faces.
    pub creases: Vec<[u32; 2]>,
}

/// Rank of a vertex as a collapse target: corners first, then feature
/// vertices, then the vertex nearest its lattice point.
#[inline]
fn rank(kind: Kind) -> u8 {
    match kind {
        Kind::Corner => 0,
        Kind::Feature => 1,
        Kind::Interior => 2,
    }
}

/// Extracts the polygon mesh from the solved fields on the working mesh.
pub(crate) fn extract(
    mesh: &Mesh,
    topo: &MeshTopology,
    feat: &[bool],
    kind: &[Kind],
    lv: &Level,
    h: f64,
) -> Extracted {
    let nv = mesh.vertex_count();
    let mut hm = Hm::from_mesh(mesh, topo, feat, -1.0);
    let dist: Vec<f64> = (0..nv).map(|i| (lv.p[i] - lv.o[i]).length()).collect();
    let better = |b: usize, a: usize| {
        (rank(kind[b]), dist[b], b)
            .partial_cmp(&(rank(kind[a]), dist[a], a))
            .is_some_and(|o| o.is_lt())
    };
    // Cluster sums: all members' lattice points, and the feature members'.
    let mut sum_all: Vec<Vec3> = lv.o.clone();
    let mut cnt_all = vec![1u32; nv];
    let mut sum_feat: Vec<Vec3> = (0..nv)
        .map(|i| {
            if kind[i] == Kind::Interior {
                Vec3::ZERO
            } else {
                lv.o[i]
            }
        })
        .collect();
    let mut cnt_feat: Vec<u32> = (0..nv)
        .map(|i| (kind[i] != Kind::Interior) as u32)
        .collect();

    let mut order: Vec<u32> = (0..nv as u32).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (a as usize, b as usize);
        rank(kind[b])
            .cmp(&rank(kind[a]))
            .then(dist[b].total_cmp(&dist[a]))
            .then(a.cmp(&b))
    });
    let (mut hes, mut n0, mut n1) = (Vec::new(), Vec::new(), Vec::new());
    let mut cands: Vec<(u32, u32)> = Vec::new();
    for pass in 0..2 {
        for _round in 0..8 {
            let mut changed = 0usize;
            for &a in &order {
                let ai = a as usize;
                if hm.vout[ai] == NONE || kind[ai] == Kind::Corner || hm.vpinch[ai] {
                    continue;
                }
                // Neighbours with the half-edge joining them.
                hm.outgoing_into(a, &mut hes);
                cands.clear();
                for &e in &hes {
                    cands.push((hm.vtx[next(e) as usize], e));
                }
                if hm.is_boundary(a)
                    && let Some(&last) = hes.last()
                {
                    let e = prev(last);
                    cands.push((hm.vtx[e as usize], e));
                }
                cands.retain(|&(b, e)| {
                    let bi = b as usize;
                    b != a
                        && !hm.vpinch[bi]
                        && better(bi, ai)
                        && (kind[ai] == Kind::Interior || hm.feat[e as usize])
                        && class_of(offset(lv, kind, ai, bi, h)) == Class::Zero
                });
                cands.sort_by(|x, y| {
                    let (bx, by) = (x.0 as usize, y.0 as usize);
                    (rank(kind[bx]), dist[bx], bx)
                        .partial_cmp(&(rank(kind[by]), dist[by], by))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                for k in 0..cands.len() {
                    let (b, e) = cands[k];
                    if !hm.collapse_topology_ok_open(e, &mut hes, &mut n0, &mut n1) {
                        continue;
                    }
                    if pass == 0 && !hm.collapse_geometry_ok(a, b, f64::INFINITY, &mut hes) {
                        continue;
                    }
                    hm.collapse(e, a, &mut hes);
                    let bi = b as usize;
                    sum_all[bi] = sum_all[bi] + sum_all[ai];
                    cnt_all[bi] += cnt_all[ai];
                    sum_feat[bi] = sum_feat[bi] + sum_feat[ai];
                    cnt_feat[bi] += cnt_feat[ai];
                    changed += 1;
                    break;
                }
            }
            if changed == 0 {
                break;
            }
        }
    }

    // Short edges left over (a lattice point split between clusters the
    // link condition kept apart, a feature line the lattice crosses at an
    // angle): shortest first, under the same feature rules.
    let place =
        |v: usize, sum_all: &[Vec3], cnt_all: &[u32], sum_feat: &[Vec3], cnt_feat: &[u32]| {
            match kind[v] {
                Kind::Corner => lv.p[v],
                Kind::Feature if cnt_feat[v] > 0 => sum_feat[v] / cnt_feat[v] as f64,
                _ => sum_all[v] / cnt_all[v] as f64,
            }
        };
    for _ in 0..4 {
        let mut short: Vec<(f64, u32, u32)> = Vec::new();
        for hh in 0..hm.vtx.len() as u32 {
            let g = hm.twin[hh as usize];
            if !hm.tri_alive[(hh / 3) as usize] || (g != NONE && g < hh) {
                continue;
            }
            let (a, b) = (hm.vtx[hh as usize], hm.vtx[next(hh) as usize]);
            let pa = place(a as usize, &sum_all, &cnt_all, &sum_feat, &cnt_feat);
            let pb = place(b as usize, &sum_all, &cnt_all, &sum_feat, &cnt_feat);
            let d = (pa - pb).length();
            if d < SHORT * h {
                short.push((d, a, b));
            }
        }
        short.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
        let mut changed = 0usize;
        for (_, a, b) in short {
            let (ai, bi) = (a as usize, b as usize);
            if hm.vout[ai] == NONE || hm.vout[bi] == NONE || hm.vpinch[ai] || hm.vpinch[bi] {
                continue;
            }
            let (remove, keep) = if better(bi, ai) { (a, b) } else { (b, a) };
            let (ri, ki) = (remove as usize, keep as usize);
            if kind[ri] == Kind::Corner {
                continue;
            }
            // The half-edge joining them, if they are still neighbours.
            hm.outgoing_into(remove, &mut hes);
            let mut e = hes
                .iter()
                .copied()
                .find(|&e| hm.vtx[next(e) as usize] == keep);
            if e.is_none()
                && hm.is_boundary(remove)
                && let Some(&last) = hes.last()
                && hm.vtx[prev(last) as usize] == keep
            {
                e = Some(prev(last));
            }
            let Some(e) = e else { continue };
            if kind[ri] == Kind::Feature && !hm.feat[e as usize] {
                continue;
            }
            if !hm.collapse_topology_ok_open(e, &mut hes, &mut n0, &mut n1)
                || !hm.collapse_geometry_ok(remove, keep, f64::INFINITY, &mut hes)
            {
                continue;
            }
            hm.collapse(e, remove, &mut hes);
            sum_all[ki] = sum_all[ki] + sum_all[ri];
            cnt_all[ki] += cnt_all[ri];
            sum_feat[ki] = sum_feat[ki] + sum_feat[ri];
            cnt_feat[ki] += cnt_feat[ri];
            changed += 1;
        }
        if changed == 0 {
            break;
        }
    }
    // The surviving vertices, numbered in order.
    let mut index = vec![NONE; nv];
    let mut ext = Extracted {
        positions: Vec::new(),
        source: Vec::new(),
        kind: Vec::new(),
        faces: Vec::new(),
        creases: Vec::new(),
    };
    let nt = hm.tri_alive.len();
    for t in 0..nt {
        if !hm.tri_alive[t] {
            continue;
        }
        for k in 0..3 {
            let v = hm.vtx[t * 3 + k] as usize;
            if index[v] == NONE {
                index[v] = ext.positions.len() as u32;
                ext.positions
                    .push(place(v, &sum_all, &cnt_all, &sum_feat, &cnt_feat));
                ext.source.push(v as u32);
                ext.kind.push(kind[v]);
            }
        }
    }
    let nout = ext.positions.len();
    // Valence of each output vertex (edges), for the dissolve guard.
    let mut valence = vec![0u32; nout];
    let mut boundary = vec![false; nout];
    for hh in 0..nt * 3 {
        if !hm.tri_alive[hh / 3] {
            continue;
        }
        let tw = hm.twin[hh];
        let a = index[hm.vtx[hh] as usize] as usize;
        let b = index[hm.vtx[next(hh as u32) as usize] as usize] as usize;
        if tw == NONE {
            valence[a] += 1;
            valence[b] += 1;
            boundary[a] = true;
            boundary[b] = true;
        } else if (hh as u32) < tw {
            valence[a] += 1;
            valence[b] += 1;
        }
    }
    // Candidate pairs across non-feature edges.
    let pos = &ext.positions;
    let mut pairs: Vec<(u8, f64, u32)> = Vec::new();
    for hh in 0..(nt * 3) as u32 {
        let g = hm.twin[hh as usize];
        if !hm.tri_alive[(hh / 3) as usize] || g == NONE || hh > g || hm.feat[hh as usize] {
            continue;
        }
        let (a, b) = (hm.vtx[hh as usize], hm.vtx[next(hh) as usize]);
        let (c, d) = (hm.vtx[prev(hh) as usize], hm.vtx[prev(g) as usize]);
        if c == d {
            continue;
        }
        let cls = class_of(offset(lv, kind, a as usize, b as usize, h));
        let quad = [a, d, b, c].map(|v| pos[index[v as usize] as usize]);
        let q = quad_quality(&quad);
        let tier = match cls {
            Class::Diagonal if q > 0.0 => 2,
            Class::Zero | Class::Long | Class::Diagonal if q > 0.4 => 1,
            Class::Unit if q > 0.5 => 0,
            _ => continue,
        };
        pairs.push((tier, q, hh));
    }
    pairs.sort_by(|x, y| y.0.cmp(&x.0).then(y.1.total_cmp(&x.1)).then(x.2.cmp(&y.2)));
    let mut used = vec![false; nt];
    let mut dissolved = vec![false; nt * 3];
    for &(_, _, hh) in &pairs {
        let g = hm.twin[hh as usize];
        let (t0, t1) = ((hh / 3) as usize, (g / 3) as usize);
        if used[t0] || used[t1] {
            continue;
        }
        let a = index[hm.vtx[hh as usize] as usize] as usize;
        let b = index[hm.vtx[next(hh) as usize] as usize] as usize;
        let min = |v: usize| if boundary[v] { 3 } else { 4 };
        if valence[a] < min(a) || valence[b] < min(b) {
            continue;
        }
        used[t0] = true;
        used[t1] = true;
        valence[a] -= 1;
        valence[b] -= 1;
        dissolved[hh as usize] = true;
        dissolved[g as usize] = true;
    }
    for t in 0..nt {
        if !hm.tri_alive[t] {
            continue;
        }
        let k = (0..3).find(|&k| dissolved[t * 3 + k]);
        match k {
            None => ext
                .faces
                .push((0..3).map(|k| index[hm.vtx[t * 3 + k] as usize]).collect()),
            Some(k) => {
                let hh = (t * 3 + k) as u32;
                let g = hm.twin[hh as usize];
                if g < hh {
                    // Emitted with the other triangle.
                    continue;
                }
                let (a, b) = (hm.vtx[hh as usize], hm.vtx[next(hh) as usize]);
                let (c, d) = (hm.vtx[prev(hh) as usize], hm.vtx[prev(g) as usize]);
                ext.faces
                    .push([a, d, b, c].iter().map(|&v| index[v as usize]).collect());
            }
        }
    }
    for hh in 0..(nt * 3) as u32 {
        let g = hm.twin[hh as usize];
        if hm.tri_alive[(hh / 3) as usize] && hm.feat[hh as usize] && g != NONE && hh < g {
            let a = index[hm.vtx[hh as usize] as usize];
            let b = index[hm.vtx[next(hh) as usize] as usize];
            ext.creases.push([a.min(b), a.max(b)]);
        }
    }
    ext.creases.sort_unstable();
    ext
}

/// How square a quad is: 1 for right angles, falling to 0 as a corner
/// reaches 0° or 180°; negative when it is not convex.
pub(crate) fn quad_quality(p: &[Vec3; 4]) -> f64 {
    let mut normal = Vec3::ZERO;
    for i in 0..4 {
        normal += p[i].cross(p[(i + 1) % 4]);
    }
    let mut worst: f64 = 0.0;
    for i in 0..4 {
        let (a, b, c) = (p[(i + 3) % 4], p[i], p[(i + 1) % 4]);
        let (u, v) = (c - b, a - b);
        let (lu, lv) = (u.length(), v.length());
        if lu <= 0.0 || lv <= 0.0 {
            return -1.0;
        }
        if u.cross(v).dot(normal) <= 0.0 {
            return -1.0;
        }
        let ang = (u.dot(v) / (lu * lv)).clamp(-1.0, 1.0).acos();
        worst = worst.max((ang - std::f64::consts::FRAC_PI_2).abs());
    }
    1.0 - worst / std::f64::consts::FRAC_PI_2
}

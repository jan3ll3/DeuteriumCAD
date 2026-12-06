//! Exact Catmull-Clark refinement (FORM > Subdivide, Exact).
//!
//! One step splits every quad into four and places the new and the old
//! vertices by the Catmull-Clark rules, so the limit surface stays the one
//! the cage had (the limit position of every old vertex is unchanged, and
//! regular regions keep their patches exactly):
//!
//! - **face point**: the middle of the quad's corners;
//! - **edge point**: `(a + b + f₀ + f₁) / 4` for a smooth edge between two
//!   quads, the middle `(a + b) / 2` of a crease or an open edge;
//! - **vertex point**: `(F + 2R + (n − 3)·v) / n` for a smooth vertex of
//!   valence `n` (`F` the mean of its face points, `R` of its edges'
//!   middles); `(u + 6v + w) / 8` on a crease or an open edge through
//!   `u`, `v`, `w`; corners stay (a marked corner, three or more crease or
//!   open edges, or an open-edge vertex of a single quad, as in
//!   [`Cage::topology_open`]).
//!
//! Old vertices keep their numbers; edge points follow (in the order of
//! their sorted vertex pairs), then face points (in quad order). Creases
//! split into two creases. Every value is a fixed-order sum of its
//! inputs, computed in parallel over faces, edges and vertices: the result
//! is the same for any number of threads.

use crate::{Cage, SubdError, SubdResult};
use cad_math::Point3;
use rayon::prelude::*;

/// An edge of the cage: its vertices (smaller first) and the one or two
/// quads using it.
#[derive(Clone, Copy, Debug)]
struct Edge {
    v: [u32; 2],
    quads: [u32; 2],
    /// A crease.
    crease: bool,
    /// A crease or an open edge.
    sharp: bool,
}

const NONE: u32 = u32::MAX;

/// Parallel loops over fewer items than this run as one task: below it
/// rayon's splitting costs more than the work (the result is the same
/// either way).
const MIN_LEN: usize = 2048;

/// The cage's edges, sorted by vertex pair, and for each quad the index of
/// its edge `k` (from corner `k` to `k + 1`).
///
/// The quad sides are bucketed under their smaller vertex (a counting
/// sort, linear in the cage) and each vertex's few sides sorted: the same
/// order as sorting every side by (smaller, larger vertex, quad, side).
fn edges(c: &Cage) -> SubdResult<(Vec<Edge>, Vec<[u32; 4]>)> {
    let nv = c.positions.len();
    let mut start = vec![0usize; nv + 1];
    for (q, quad) in c.quads.iter().enumerate() {
        for k in 0..4 {
            let (a, b) = (quad[k], quad[(k + 1) % 4]);
            if a as usize >= nv || b as usize >= nv || a == b {
                return Err(SubdError::Topology(format!("quad {q} is invalid")));
            }
            start[a.min(b) as usize + 1] += 1;
        }
    }
    for i in 0..nv {
        start[i + 1] += start[i];
    }
    // (larger vertex, quad, side) under each smaller vertex.
    let mut sides: Vec<(u32, u32, u8)> = vec![(0, 0, 0); start[nv]];
    let mut fill = start.clone();
    for (q, quad) in c.quads.iter().enumerate() {
        for k in 0..4 {
            let (a, b) = (quad[k], quad[(k + 1) % 4]);
            let lo = a.min(b) as usize;
            sides[fill[lo]] = (a.max(b), q as u32, k as u8);
            fill[lo] += 1;
        }
    }
    let mut out: Vec<Edge> = Vec::with_capacity(sides.len() / 2 + 1);
    let mut of_quad = vec![[NONE; 4]; c.quads.len()];
    for a in 0..nv {
        let list = &mut sides[start[a]..start[a + 1]];
        list.sort_unstable();
        let mut i = 0;
        while i < list.len() {
            let (b, q, k) = list[i];
            let mut e = Edge {
                v: [a as u32, b],
                quads: [q, NONE],
                crease: false,
                sharp: false,
            };
            of_quad[q as usize][k as usize] = out.len() as u32;
            let mut j = i + 1;
            while j < list.len() && list[j].0 == b {
                if j - i >= 2 {
                    return Err(SubdError::Topology(format!(
                        "edge {a}-{b} has more than two quads"
                    )));
                }
                e.quads[1] = list[j].1;
                of_quad[list[j].1 as usize][list[j].2 as usize] = out.len() as u32;
                j += 1;
            }
            e.sharp = e.quads[1] == NONE;
            out.push(e);
            i = j;
        }
    }
    for &[a, b] in &c.creases {
        let key = [a.min(b), a.max(b)];
        match out.binary_search_by(|e| e.v.cmp(&key)) {
            Ok(i) => {
                out[i].crease = true;
                out[i].sharp = true;
            }
            Err(_) => {
                return Err(SubdError::Topology(format!(
                    "crease {a}-{b} is not an edge of the cage"
                )));
            }
        }
    }
    Ok((out, of_quad))
}

/// Compressed lists per vertex: `start[v]..start[v + 1]` index `items`.
struct Lists {
    start: Vec<usize>,
    items: Vec<u32>,
}

impl Lists {
    fn build(n: usize, pairs: impl Iterator<Item = (u32, u32)> + Clone) -> Self {
        let mut count = vec![0usize; n + 1];
        for (v, _) in pairs.clone() {
            count[v as usize + 1] += 1;
        }
        for i in 0..n {
            count[i + 1] += count[i];
        }
        let mut fill = count.clone();
        let mut items = vec![0u32; count[n]];
        for (v, x) in pairs {
            items[fill[v as usize]] = x;
            fill[v as usize] += 1;
        }
        Self {
            start: count,
            items,
        }
    }

    fn of(&self, v: usize) -> &[u32] {
        &self.items[self.start[v]..self.start[v + 1]]
    }
}

/// One exact Catmull-Clark step (see the module documentation). The cage
/// must be one [`crate::form::check`] accepts.
pub fn catmull_clark(c: &Cage) -> SubdResult<Cage> {
    let nv = c.positions.len();
    let nq = c.quads.len();
    let (edges, of_quad) = edges(c)?;
    let ne = edges.len();
    let p = &c.positions;
    // Old vertices, then edge points, then face points, written in place.
    let mut positions = vec![Point3::ZERO; nv + ne + nq];
    let (verts, rest) = positions.split_at_mut(nv);
    let (edge_pts, faces) = rest.split_at_mut(ne);
    faces
        .par_iter_mut()
        .with_min_len(MIN_LEN)
        .zip(c.quads.par_iter())
        .for_each(|(f, q)| {
            *f = (p[q[0] as usize] + p[q[1] as usize] + p[q[2] as usize] + p[q[3] as usize]) * 0.25;
        });
    let faces = &*faces;
    edge_pts
        .par_iter_mut()
        .with_min_len(MIN_LEN)
        .zip(edges.par_iter())
        .for_each(|(out, e)| {
            let (a, b) = (p[e.v[0] as usize], p[e.v[1] as usize]);
            *out = if e.sharp {
                (a + b) * 0.5
            } else {
                (a + b + faces[e.quads[0] as usize] + faces[e.quads[1] as usize]) * 0.25
            };
        });
    // Per vertex: its quads and its edges, in index order.
    let vq = Lists::build(
        nv,
        c.quads
            .iter()
            .enumerate()
            .flat_map(|(q, quad)| quad.iter().map(move |v| (*v, q as u32))),
    );
    let ve = Lists::build(
        nv,
        edges
            .iter()
            .enumerate()
            .flat_map(|(i, e)| [(e.v[0], i as u32), (e.v[1], i as u32)]),
    );
    let mut corner = vec![false; nv];
    for &v in &c.corners {
        if let Some(x) = corner.get_mut(v as usize) {
            *x = true;
        }
    }
    verts
        .par_iter_mut()
        .with_min_len(MIN_LEN)
        .enumerate()
        .for_each(|(v, out)| {
            let pv = p[v];
            let es = ve.of(v);
            if es.is_empty() {
                // Not used by any quad (check refuses these).
                *out = pv;
                return;
            }
            // The first two sharp neighbours (in edge order) and how many.
            let mut sharp = [0u32; 2];
            let mut n_sharp = 0usize;
            let mut open = false;
            for &i in es {
                let e = &edges[i as usize];
                open |= e.quads[1] == NONE;
                if e.sharp {
                    if n_sharp < 2 {
                        sharp[n_sharp] = if e.v[0] as usize == v { e.v[1] } else { e.v[0] };
                    }
                    n_sharp += 1;
                }
            }
            let single = vq.of(v).len() == 1;
            *out = if corner[v] || n_sharp >= 3 || (open && single) {
                pv
            } else if n_sharp == 2 {
                (p[sharp[0] as usize] + pv * 6.0 + p[sharp[1] as usize]) / 8.0
            } else {
                let n = es.len() as f64;
                let f = vq
                    .of(v)
                    .iter()
                    .fold(Point3::ZERO, |s, q| s + faces[*q as usize])
                    / vq.of(v).len() as f64;
                let r = es.iter().fold(Point3::ZERO, |s, e| {
                    let e = &edges[*e as usize];
                    s + (p[e.v[0] as usize] + p[e.v[1] as usize]) * 0.5
                }) / n;
                (f + r * 2.0 + pv * (n - 3.0)) / n
            };
        });
    let (e0, f0) = (nv as u32, (nv + ne) as u32);
    let quads: Vec<[u32; 4]> = c
        .quads
        .par_iter()
        .with_min_len(MIN_LEN)
        .enumerate()
        .map(|(q, quad)| {
            let ek = of_quad[q];
            std::array::from_fn::<[u32; 4], 4, _>(|k| {
                [quad[k], e0 + ek[k], f0 + q as u32, e0 + ek[(k + 3) % 4]]
            })
        })
        .collect::<Vec<[[u32; 4]; 4]>>()
        .into_flattened();
    let creases: Vec<[u32; 2]> = edges
        .iter()
        .enumerate()
        .filter(|(_, e)| e.crease)
        .flat_map(|(i, e)| [[e.v[0], e0 + i as u32], [e0 + i as u32, e.v[1]]])
        .collect();
    debug_assert_eq!(quads.len(), nq * 4);
    Ok(Cage {
        positions,
        quads,
        creases,
        corners: c.corners.clone(),
    })
}

/// `levels` exact Catmull-Clark steps.
pub fn catmull_clark_levels(c: &Cage, levels: usize) -> SubdResult<Cage> {
    let mut out = c.clone();
    for _ in 0..levels {
        out = catmull_clark(&out)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests;

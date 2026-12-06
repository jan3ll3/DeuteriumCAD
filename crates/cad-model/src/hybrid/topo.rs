//! Topology of the hybrid conversion, read from the mesh: the boundary
//! chains between regions (runs of mesh edges between corners, or closed
//! runs without one) and each region's loops of chains.

use std::collections::BTreeMap;

/// No region: the mesh border.
pub(super) const NONE: usize = usize::MAX;

/// A run of mesh edges between two regions.
#[derive(Clone, Debug)]
pub(super) struct Chain {
    /// Mesh vertices, in the direction `left` runs its boundary
    /// (counter-clockwise about its outward normal). A closed chain repeats
    /// its first vertex at the end.
    pub verts: Vec<usize>,
    /// The region on the left.
    pub left: usize,
    /// The region on the right, or [`NONE`] on a mesh border.
    pub right: usize,
    /// No corner on it: a closed loop.
    pub closed: bool,
}

/// One use of a chain in a region's loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Use {
    pub chain: usize,
    /// Along the chain's direction (the region is its left side).
    pub along: bool,
}

/// The boundary structure.
pub(super) struct Boundary {
    pub chains: Vec<Chain>,
    /// Mesh vertices where three or more regions (or a border) meet.
    pub corner: Vec<bool>,
    /// Per region, its loops (in no particular order).
    pub loops: Vec<Vec<Vec<Use>>>,
}

/// Chains and loops of the regions. `Err` names regions whose boundary
/// could not be traced (non-manifold edges, pinched loops).
pub(super) fn boundary(
    tris: &[[usize; 3]],
    nbr: &[[Option<usize>; 3]],
    region_of: &[usize],
    nregions: usize,
    nverts: usize,
) -> Result<Boundary, Vec<usize>> {
    // Boundary mesh edges keyed by their vertices: (a, b) as `left` runs
    // it, left, right. A border edge is keyed by its triangle too: where
    // several triangles meet at an edge (bodies touching), each runs its
    // own border and the faces only touch.
    #[allow(clippy::type_complexity)]
    let mut found: BTreeMap<(usize, usize, usize), Vec<(usize, usize, usize, usize)>> =
        BTreeMap::new();
    for (t, tri) in tris.iter().enumerate() {
        let r = region_of[t];
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            let other = nbr[t][k].map_or(NONE, |u| region_of[u]);
            if other == r {
                continue;
            }
            if other == NONE || r < other {
                let key = if other == NONE { t } else { NONE };
                found
                    .entry((a.min(b), a.max(b), key))
                    .or_default()
                    .push((a, b, r, other));
            }
        }
    }
    let mut bad: Vec<usize> = Vec::new();
    let mut edges: Vec<(usize, usize, usize, usize)> = Vec::with_capacity(found.len());
    for list in found.values() {
        if list.len() == 1 {
            edges.push(list[0]);
        } else {
            bad.extend(list.iter().map(|e| e.2));
        }
    }
    if !bad.is_empty() {
        bad.sort_unstable();
        bad.dedup();
        return Err(bad);
    }
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nverts];
    for (i, e) in edges.iter().enumerate() {
        adj[e.0].push(i);
        adj[e.1].push(i);
    }
    let pair = |i: usize| (edges[i].2, edges[i].3);
    let corner: Vec<bool> = adj
        .iter()
        .map(|a| !a.is_empty() && !(a.len() == 2 && pair(a[0]) == pair(a[1])))
        .collect();
    let other_end = |i: usize, v: usize| {
        if edges[i].0 == v {
            edges[i].1
        } else {
            edges[i].0
        }
    };
    let mut visited = vec![false; edges.len()];
    let mut chains: Vec<Chain> = Vec::new();
    for v in 0..nverts {
        if !corner[v] {
            continue;
        }
        for &e in &adj[v] {
            if visited[e] {
                continue;
            }
            let mut verts = vec![v];
            let (mut cur, mut at) = (e, v);
            loop {
                visited[cur] = true;
                let w = other_end(cur, at);
                verts.push(w);
                if corner[w] {
                    break;
                }
                let Some(&next) = adj[w].iter().find(|&&x| x != cur) else {
                    break;
                };
                cur = next;
                at = w;
            }
            if edges[e].0 != v {
                verts.reverse();
            }
            chains.push(Chain {
                verts,
                left: edges[e].2,
                right: edges[e].3,
                closed: false,
            });
        }
    }
    for e in 0..edges.len() {
        if visited[e] {
            continue;
        }
        let (a, b) = (edges[e].0, edges[e].1);
        let mut verts = vec![a, b];
        let (mut cur, mut at) = (e, b);
        visited[e] = true;
        while at != a {
            let Some(&next) = adj[at].iter().find(|&&x| x != cur) else {
                break;
            };
            visited[next] = true;
            let w = other_end(next, at);
            verts.push(w);
            cur = next;
            at = w;
            if verts.len() > edges.len() + 2 {
                break;
            }
        }
        if at != a {
            bad.push(edges[e].2);
            continue;
        }
        chains.push(Chain {
            verts,
            left: edges[e].2,
            right: edges[e].3,
            closed: true,
        });
    }
    // Loops: closed chains alone, open chains linked at their corners.
    let mut loops: Vec<Vec<Vec<Use>>> = vec![Vec::new(); nregions];
    let mut out: Vec<BTreeMap<usize, Vec<Use>>> = vec![BTreeMap::new(); nregions];
    for (c, ch) in chains.iter().enumerate() {
        let sides = [(ch.left, true), (ch.right, false)];
        for (r, along) in sides {
            if r == NONE {
                continue;
            }
            let u = Use { chain: c, along };
            if ch.closed {
                loops[r].push(vec![u]);
            } else {
                let start = if along {
                    ch.verts[0]
                } else {
                    *ch.verts.last().unwrap()
                };
                out[r].entry(start).or_default().push(u);
            }
        }
    }
    let end_of = |u: Use| {
        let v = &chains[u.chain].verts;
        if u.along { *v.last().unwrap() } else { v[0] }
    };
    for (r, map) in out.iter_mut().enumerate() {
        let starts: Vec<usize> = map.keys().copied().collect();
        'starts: for s in starts {
            while let Some(first) = map.get_mut(&s).and_then(|v| v.pop()) {
                let mut lp = vec![first];
                let mut at = end_of(first);
                while at != s {
                    match map.get_mut(&at).and_then(|v| v.pop()) {
                        Some(u) => {
                            lp.push(u);
                            at = end_of(u);
                        }
                        None => {
                            bad.push(r);
                            break 'starts;
                        }
                    }
                }
                loops[r].push(lp);
            }
        }
        if map.values().any(|v| !v.is_empty()) {
            bad.push(r);
        }
    }
    if !bad.is_empty() {
        bad.sort_unstable();
        bad.dedup();
        return Err(bad);
    }
    Ok(Boundary {
        chains,
        corner,
        loops,
    })
}

/// The positions along a loop: `(chain, from, to)` segments in traversal
/// order, where positions index the chain's vertices.
pub(super) fn loop_segments(lp: &[Use], chains: &[Chain]) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    for u in lp {
        let n = chains[u.chain].verts.len() - 1;
        for k in 0..n {
            if u.along {
                out.push((u.chain, k, k + 1));
            } else {
                out.push((u.chain, n - k, n - k - 1));
            }
        }
    }
    out
}

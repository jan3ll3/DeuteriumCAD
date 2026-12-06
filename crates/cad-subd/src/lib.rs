//! Subdivision surfaces.
//!
//! A [`Cage`] is a closed all-quad control mesh. Its Catmull-Clark limit
//! surface is represented, face by face, by bicubic Bézier patches
//! ([`acc`]): exactly the limit surface wherever the four corners are
//! regular (valence 4), and a close approximation that joins its
//! neighbours continuously around extraordinary vertices (Loop and
//! Schaefer's approximate Catmull-Clark scheme). Every patch control point
//! is a fixed linear combination of cage vertices, so fitting a cage to a
//! mesh ([`fit`]) is a linear least-squares problem, alternated with
//! projecting the mesh onto the current surface. [`brep`] turns the patches
//! into a B-rep body: a face per cage quad, sharing exact boundary curves.
//!
//! This is the "subdivision fit" of `docs/behaviour/mesh-to-cad.md`
//! and the start of editable freeform ("form") bodies: the cage is what a
//! user will push and pull.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![allow(clippy::needless_range_loop)]

pub mod acc;
pub mod bezier;
pub mod brep;
pub mod fit;
pub mod form;
pub mod patches;
pub mod quads;
pub mod refine;

#[cfg(test)]
mod tests;

use cad_math::Point3;
use std::collections::HashMap;

/// Errors.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SubdError {
    /// The cage is not a closed manifold quad mesh (open edges are allowed
    /// where the evaluation takes them).
    #[error("the control cage is not closed and manifold: {0}")]
    Topology(String),
    /// A FORM edit cannot be made as asked.
    #[error("{0}")]
    Edit(String),
    /// Fitting failed.
    #[error("fitting failed: {0}")]
    Fit(String),
}

/// Result alias.
pub type SubdResult<T> = Result<T, SubdError>;

/// A closed all-quad control mesh. Quads list their corners counter-
/// clockwise seen from outside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cage {
    /// Vertex positions.
    pub positions: Vec<Point3>,
    /// Quads.
    pub quads: Vec<[u32; 4]>,
    /// Sharp edges (creases), as vertex pairs in either order: the surface
    /// is continuous across them but not tangent, and along a chain of them
    /// it follows the cubic B-spline of the chain's vertices.
    pub creases: Vec<[u32; 2]>,
    /// Corner vertices: the surface passes through them (with creases or
    /// a boundary, the end of the crease curve).
    pub corners: Vec<u32>,
}

/// How a cage vertex is treated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VertexKind {
    /// No crease edges (or a single one: a dart, treated as smooth).
    Smooth,
    /// Two crease edges: on a crease curve through these neighbours.
    Crease(u32, u32),
    /// Three or more crease edges: a corner the surface passes through.
    Corner,
}

/// Where a quad's edge continues: the quad across it and that quad's edge
/// index (edge `k` runs from corner `k` to corner `k + 1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Across {
    /// The neighbouring quad.
    pub quad: u32,
    /// Its edge.
    pub edge: u8,
}

/// Adjacency of a cage.
#[derive(Clone, Debug)]
pub struct Topology {
    /// Per quad and edge, the quad across.
    pub across: Vec<[Across; 4]>,
    /// Valence of each vertex.
    pub valence: Vec<u32>,
    /// Per vertex, the quads around it with the corner index of the vertex
    /// in each, in order.
    pub ring: Vec<Vec<(u32, u8)>>,
    /// Crease edges (smaller vertex first).
    pub crease: std::collections::HashSet<(u32, u32)>,
    /// Kind of each vertex.
    pub kind: Vec<VertexKind>,
}

impl Topology {
    /// Is the edge between `a` and `b` a crease?
    pub fn is_crease(&self, a: u32, b: u32) -> bool {
        self.crease.contains(&(a.min(b), a.max(b)))
    }
}

/// `Across::quad` of an open edge (no quad across it).
pub const OPEN: u32 = u32::MAX;

impl Cage {
    /// Checks the cage and builds its adjacency (a closed cage).
    pub fn topology(&self) -> SubdResult<Topology> {
        self.adjacency(false)
    }

    /// Checks the cage and builds its adjacency, open edges allowed: they
    /// have no quad across ([`OPEN`]) and count as creases, so the surface
    /// along them follows the cubic B-spline of their vertices, and an
    /// open-edge vertex of a single quad is a corner (the surface passes
    /// through it). The patches of an open cage depend on its own vertices
    /// only.
    pub fn topology_open(&self) -> SubdResult<Topology> {
        self.adjacency(true)
    }

    fn adjacency(&self, open: bool) -> SubdResult<Topology> {
        let nv = self.positions.len();
        let mut by_edge: HashMap<(u32, u32), (u32, u8)> =
            HashMap::with_capacity(self.quads.len() * 4);
        for (q, quad) in self.quads.iter().enumerate() {
            for k in 0..4 {
                let (a, b) = (quad[k], quad[(k + 1) % 4]);
                if a as usize >= nv || b as usize >= nv || a == b {
                    return Err(SubdError::Topology(format!("quad {q} is invalid")));
                }
                if by_edge.insert((a, b), (q as u32, k as u8)).is_some() {
                    return Err(SubdError::Topology(format!(
                        "edge {a}-{b} is used twice in the same direction"
                    )));
                }
            }
        }
        let mut across = vec![
            [Across {
                quad: OPEN,
                edge: 0
            }; 4];
            self.quads.len()
        ];
        let mut open_edges: Vec<(u32, u32)> = Vec::new();
        for (q, quad) in self.quads.iter().enumerate() {
            for k in 0..4 {
                let (a, b) = (quad[k], quad[(k + 1) % 4]);
                match by_edge.get(&(b, a)) {
                    Some(&(o, e)) => across[q][k] = Across { quad: o, edge: e },
                    None if open => open_edges.push((a.min(b), a.max(b))),
                    None => {
                        return Err(SubdError::Topology(format!("edge {a}-{b} is open")));
                    }
                }
            }
        }
        // Rings: walk around each vertex through `across`, from its first
        // corner (or, on an open edge, from the corner after the opening).
        let mut corners_of: Vec<Vec<(u32, u8)>> = vec![Vec::new(); nv];
        for (q, quad) in self.quads.iter().enumerate() {
            for k in 0..4 {
                corners_of[quad[k] as usize].push((q as u32, k as u8));
            }
        }
        let mut ring = Vec::with_capacity(nv);
        let mut valence = Vec::with_capacity(nv);
        let mut faces_at = vec![0u32; nv];
        for (v, cs) in corners_of.iter().enumerate() {
            let Some(&first) = cs.first() else {
                return Err(SubdError::Topology(format!("vertex {v} is unused")));
            };
            faces_at[v] = cs.len() as u32;
            // A corner whose edge into the vertex (edge k - 1) is open
            // starts the fan.
            let starts: Vec<(u32, u8)> = cs
                .iter()
                .copied()
                .filter(|(q, k)| across[*q as usize][((*k + 3) % 4) as usize].quad == OPEN)
                .collect();
            if starts.len() > 1 {
                return Err(SubdError::Topology(format!(
                    "vertex {v} joins two separate fans"
                )));
            }
            let start = starts.first().copied().unwrap_or(first);
            let mut r = vec![start];
            let (mut q, mut k) = start;
            loop {
                // The next quad around the vertex: across edge k (from the
                // vertex outward); the vertex is the end of the edge across,
                // its corner a.edge + 1.
                let a = across[q as usize][k as usize];
                if a.quad == OPEN {
                    break;
                }
                let (nq, nk) = (a.quad, (a.edge + 1) % 4);
                if (nq, nk) == start {
                    break;
                }
                if r.len() > self.quads.len() {
                    return Err(SubdError::Topology(format!(
                        "vertex {v} is not a simple fan"
                    )));
                }
                r.push((nq, nk));
                q = nq;
                k = nk;
            }
            if r.len() != cs.len() {
                return Err(SubdError::Topology(format!(
                    "vertex {v} joins two separate fans"
                )));
            }
            valence.push(r.len() as u32);
            ring.push(r);
        }
        let mut crease = std::collections::HashSet::new();
        let mut crease_nbrs: Vec<Vec<u32>> = vec![Vec::new(); nv];
        let mut on_open = vec![false; nv];
        for &(a, b) in &open_edges {
            on_open[a as usize] = true;
            on_open[b as usize] = true;
        }
        let given = self.creases.iter().map(|&[a, b]| (a, b));
        for (a, b) in given.chain(open_edges.iter().copied()) {
            let key = (a.min(b), a.max(b));
            if !by_edge.contains_key(&(a, b)) && !by_edge.contains_key(&(b, a)) {
                return Err(SubdError::Topology(format!(
                    "crease {a}-{b} is not an edge of the cage"
                )));
            }
            if crease.insert(key) {
                crease_nbrs[a as usize].push(b);
                crease_nbrs[b as usize].push(a);
            }
        }
        let mut kind: Vec<VertexKind> = crease_nbrs
            .iter()
            .map(|n| match n.as_slice() {
                [] | [_] => VertexKind::Smooth,
                [u, w] => VertexKind::Crease(*u, *w),
                _ => VertexKind::Corner,
            })
            .collect();
        for (v, k) in kind.iter_mut().enumerate() {
            if on_open[v] && faces_at[v] == 1 {
                *k = VertexKind::Corner;
            }
        }
        for &c in &self.corners {
            if let Some(k) = kind.get_mut(c as usize) {
                *k = VertexKind::Corner;
            }
        }
        Ok(Topology {
            across,
            valence,
            ring,
            crease,
            kind,
        })
    }
}

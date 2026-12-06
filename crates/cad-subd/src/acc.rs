//! Bicubic patches approximating the Catmull-Clark limit surface.
//!
//! For each quad, 16 Bézier control points `b[i][j]` (`i` along the edge
//! from corner 0 to corner 1, `j` from corner 0 to corner 3), each a linear
//! combination of cage vertices:
//!
//! - **interior** point near a corner of valence `n`:
//!   `(n·v + 2·(e₊ + e₋) + d) / (n + 5)`, with `e₊`, `e₋` the corner's two
//!   neighbours in the quad and `d` the opposite corner;
//! - **edge** point near a corner: the mean of the two interior points next
//!   to it on either side of the edge (so both quads compute the same
//!   boundary: the surface is continuous everywhere);
//! - **corner** point: the Catmull-Clark limit position
//!   `(n²·v + 4·Σeᵢ + Σdᵢ) / (n·(n + 5))`.
//!
//! Where all four corners have valence 4 these are exactly the Bézier
//! points of the uniform bicubic B-spline patch, i.e. the limit surface,
//! curvature-continuous with its neighbours. Around extraordinary vertices
//! the patches meet continuously and nearly tangentially (Loop and
//! Schaefer 2008).

use crate::{Cage, Topology};

/// A control point as a combination of cage vertices.
pub type Weights = Vec<(u32, f64)>;

/// The 16 control points of each quad's patch, `[i * 4 + j]`.
pub type PatchWeights = Vec<[Weights; 16]>;

fn add(out: &mut Weights, w: &Weights, s: f64) {
    for &(v, x) in w {
        push(out, v, x * s);
    }
}

fn push(out: &mut Weights, v: u32, x: f64) {
    match out.iter_mut().find(|(u, _)| *u == v) {
        Some(e) => e.1 += x,
        None => out.push((v, x)),
    }
}

/// Interior point of quad `q` near its corner `k`.
fn interior(cage: &Cage, topo: &Topology, q: usize, k: usize) -> Weights {
    let quad = cage.quads[q];
    let v = quad[k];
    // On creases and corners each side is a boundary of its own: the
    // regular (tensor product) weights.
    let n = match topo.kind[v as usize] {
        crate::VertexKind::Smooth => topo.valence[v as usize] as f64,
        _ => 4.0,
    };
    let d = n + 5.0;
    vec![
        (v, n / d),
        (quad[(k + 1) % 4], 2.0 / d),
        (quad[(k + 3) % 4], 2.0 / d),
        (quad[(k + 2) % 4], 1.0 / d),
    ]
}

/// Limit position of vertex `v`.
fn corner(cage: &Cage, topo: &Topology, v: u32) -> Weights {
    match topo.kind[v as usize] {
        crate::VertexKind::Smooth => {}
        // The cubic B-spline of the crease chain.
        crate::VertexKind::Crease(u, w) => {
            return vec![(v, 4.0 / 6.0), (u, 1.0 / 6.0), (w, 1.0 / 6.0)];
        }
        crate::VertexKind::Corner => return vec![(v, 1.0)],
    }
    let ring = &topo.ring[v as usize];
    let n = ring.len() as f64;
    let den = n * (n + 5.0);
    let mut w: Weights = Vec::with_capacity(1 + 2 * ring.len());
    w.push((v, n * n / den));
    for &(q, k) in ring {
        let quad = cage.quads[q as usize];
        let k = k as usize;
        push(&mut w, quad[(k + 1) % 4], 4.0 / den);
        push(&mut w, quad[(k + 2) % 4], 1.0 / den);
    }
    w
}

/// The limit position of vertex `v` as a combination of cage vertices
/// (its Catmull-Clark limit stencil; on creases the cubic B-spline of the
/// crease, corners themselves).
pub fn limit_stencil(cage: &Cage, topo: &Topology, v: u32) -> Weights {
    corner(cage, topo, v)
}

/// Position of corner `k` in the 4x4 net: (i, j).
fn corner_ij(k: usize) -> (usize, usize) {
    [(0, 0), (3, 0), (3, 3), (0, 3)][k]
}

/// The control points of every quad. Each vertex's limit stencil and each
/// corner's interior point are worked out once and shared by the patches
/// that use them.
pub fn patch_weights(cage: &Cage, topo: &Topology) -> PatchWeights {
    use rayon::prelude::*;
    let corners: Vec<Weights> = (0..cage.positions.len() as u32)
        .into_par_iter()
        .map(|v| {
            if topo.ring.get(v as usize).is_some_and(|r| !r.is_empty()) {
                corner(cage, topo, v)
            } else {
                Weights::new()
            }
        })
        .collect();
    let inner: Vec<[Weights; 4]> = (0..cage.quads.len())
        .into_par_iter()
        .map(|q| std::array::from_fn(|k| interior(cage, topo, q, k)))
        .collect();
    (0..cage.quads.len())
        .into_par_iter()
        .map(|q| {
            let mut b: [Weights; 16] = Default::default();
            let quad = cage.quads[q];
            for k in 0..4 {
                let (ci, cj) = corner_ij(k);
                // Corner.
                b[ci * 4 + cj] = corners[quad[k] as usize].clone();
                // Interior point near corner k.
                let (ii, ij) = (if ci == 0 { 1 } else { 2 }, if cj == 0 { 1 } else { 2 });
                b[ii * 4 + ij] = inner[q][k].clone();
                // Edge points near corner k on its two edges: edge k (to
                // corner k+1) and edge k-1 (from corner k-1).
                for (edge, toward) in [(k, (k + 1) % 4), ((k + 3) % 4, (k + 3) % 4)] {
                    let a = topo.across[q][edge];
                    // In the quad across, our corner's vertex is at corner
                    // a.edge + 1 when the edge is edge k (we are its start),
                    // and at corner a.edge when it is edge k-1 (we are its
                    // end).
                    let other_k = if edge == k {
                        (a.edge as usize + 1) % 4
                    } else {
                        a.edge as usize
                    };
                    let other = cage.quads[q][toward];
                    let w = if topo.is_crease(quad[k], other) {
                        // Along a crease: the B-spline of the chain alone,
                        // so both sides share it exactly.
                        vec![(quad[k], 2.0 / 3.0), (other, 1.0 / 3.0)]
                    } else {
                        let mut w = inner[q][k].clone();
                        add(&mut w, &inner[a.quad as usize][other_k], 1.0);
                        for e in &mut w {
                            e.1 *= 0.5;
                        }
                        w
                    };
                    // Its place: one step from the corner toward `toward`.
                    let (ti, tj) = corner_ij(toward);
                    let step = |c: usize, t: usize| {
                        if t > c {
                            c + 1
                        } else if t < c {
                            c - 1
                        } else {
                            c
                        }
                    };
                    let (ei, ej) = (step(ci, ti), step(cj, tj));
                    b[ei * 4 + ej] = w;
                }
            }
            b
        })
        .collect()
}

/// Evaluates the control points of every patch for the cage's positions.
pub fn control_points(cage: &Cage, weights: &PatchWeights) -> Vec<[cad_math::Point3; 16]> {
    use rayon::prelude::*;
    weights
        .par_iter()
        .map(|b| {
            std::array::from_fn(|i| {
                b[i].iter().fold(cad_math::Point3::ZERO, |acc, &(v, w)| {
                    acc + cage.positions[v as usize] * w
                })
            })
        })
        .collect()
}

/// The control points of every patch worked out from the cage's positions
/// directly: the points [`control_points`] gives for [`patch_weights`],
/// without building the weights (a form's regeneration needs only the
/// points). Parallel over vertices and quads; each point is a fixed-order
/// sum, the same for any number of threads.
pub fn control_nets(cage: &Cage, topo: &Topology) -> Vec<[cad_math::Point3; 16]> {
    use cad_math::Point3;
    use rayon::prelude::*;
    let p = &cage.positions;
    let corners: Vec<Point3> = (0..p.len() as u32)
        .into_par_iter()
        .map(|v| {
            corner(cage, topo, v)
                .iter()
                .fold(Point3::ZERO, |a, &(u, w)| a + p[u as usize] * w)
        })
        .collect();
    let inner: Vec<[Point3; 4]> = cage
        .quads
        .par_iter()
        .map(|quad| {
            std::array::from_fn(|k| {
                let v = quad[k];
                let n = match topo.kind[v as usize] {
                    crate::VertexKind::Smooth => topo.valence[v as usize] as f64,
                    _ => 4.0,
                };
                let d = n + 5.0;
                p[v as usize] * (n / d)
                    + p[quad[(k + 1) % 4] as usize] * (2.0 / d)
                    + p[quad[(k + 3) % 4] as usize] * (2.0 / d)
                    + p[quad[(k + 2) % 4] as usize] * (1.0 / d)
            })
        })
        .collect();
    (0..cage.quads.len())
        .into_par_iter()
        .map(|q| {
            let mut b = [Point3::ZERO; 16];
            let quad = cage.quads[q];
            for k in 0..4 {
                let (ci, cj) = corner_ij(k);
                b[ci * 4 + cj] = corners[quad[k] as usize];
                let (ii, ij) = (if ci == 0 { 1 } else { 2 }, if cj == 0 { 1 } else { 2 });
                b[ii * 4 + ij] = inner[q][k];
                for (edge, toward) in [(k, (k + 1) % 4), ((k + 3) % 4, (k + 3) % 4)] {
                    let a = topo.across[q][edge];
                    let other_k = if edge == k {
                        (a.edge as usize + 1) % 4
                    } else {
                        a.edge as usize
                    };
                    let other = quad[toward];
                    let w = if topo.is_crease(quad[k], other) {
                        p[quad[k] as usize] * (2.0 / 3.0) + p[other as usize] * (1.0 / 3.0)
                    } else {
                        (inner[q][k] + inner[a.quad as usize][other_k]) * 0.5
                    };
                    let (ti, tj) = corner_ij(toward);
                    let step = |c: usize, t: usize| {
                        if t > c {
                            c + 1
                        } else if t < c {
                            c - 1
                        } else {
                            c
                        }
                    };
                    b[step(ci, ti) * 4 + step(cj, tj)] = w;
                }
            }
            b
        })
        .collect()
}

/// The limit position of every cage vertex.
pub fn limit_positions(cage: &Cage, topo: &Topology) -> Vec<cad_math::Point3> {
    (0..cage.positions.len() as u32)
        .map(|v| {
            corner(cage, topo, v)
                .iter()
                .fold(cad_math::Point3::ZERO, |acc, &(u, w)| {
                    acc + cage.positions[u as usize] * w
                })
        })
        .collect()
}

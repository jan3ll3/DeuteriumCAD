//! Patch surfacing: a denser B-spline patch per cage quad.
//!
//! The fitted subdivision surface gives the patch layout (one patch per
//! cage quad) and a parameterisation of the mesh (every point's quad and
//! parameters). Each patch is then a bicubic B-spline with `m × m` control
//! points, all fitted together by least squares:
//!
//! - patches share their boundary control points (corners are shared by all
//!   the patches at a vertex), so the surface is continuous by
//!   construction;
//! - a continuity term pulls the control points on either side of every
//!   shared edge into line with it (tangent continuity; exact where the
//!   layout is regular, as close as it gets at extraordinary corners);
//! - a fairness term on second differences keeps sparse areas smooth.
//!
//! More control points per patch follow the mesh more closely; the patch
//! layout stays the cage's, like Geomagic's "fit surface patches" over a
//! patch network.

use crate::acc::{control_points, patch_weights};
use crate::bezier::eval;
use crate::fit::{Deviation, Foot, deviation, project};
use crate::{Cage, SubdError, SubdResult, Topology};
use cad_math::Point3;
use rayon::prelude::*;
use std::collections::HashMap;

/// Settings.
#[derive(Clone, Copy, Debug)]
pub struct PatchOptions {
    /// Control points per patch side (4 is a single Bézier patch).
    pub controls: usize,
    /// Fairness weight (per point).
    pub smoothing: f64,
    /// Tangent continuity weight (per point).
    pub continuity: f64,
    /// Projection / solve rounds.
    pub iterations: usize,
    /// Tolerance for the deviation report.
    pub tolerance: f64,
}

impl Default for PatchOptions {
    fn default() -> Self {
        Self {
            controls: 6,
            smoothing: 0.002,
            continuity: 0.5,
            iterations: 2,
            tolerance: 0.05,
        }
    }
}

/// A patch surface: an `m × m` control net per cage quad (`[i * m + j]`, `i`
/// along `u`).
#[derive(Clone, Debug)]
pub struct PatchSurface {
    /// Control points per side.
    pub m: usize,
    /// Nets, one per quad.
    pub nets: Vec<Vec<Point3>>,
    /// Deviation of the points.
    pub deviation: Deviation,
    /// Each point's distance from the surface.
    pub distances: Vec<f64>,
}

/// Clamped uniform cubic knots for `m` control points.
pub fn knots(m: usize) -> Vec<f64> {
    let spans = m - 3;
    let mut k = vec![0.0; 4];
    for s in 1..spans {
        k.push(s as f64 / spans as f64);
    }
    k.extend([1.0; 4]);
    k
}

/// The four non-zero cubic B-spline basis values at `t` and the index of
/// the first.
pub fn basis(m: usize, t: f64) -> (usize, [f64; 4]) {
    let kn = knots(m);
    let spans = m - 3;
    let span = ((t * spans as f64).floor() as usize).min(spans - 1) + 3;
    // Cox-de Boor (The NURBS Book A2.2).
    let mut n = [0.0; 4];
    let mut left = [0.0; 4];
    let mut right = [0.0; 4];
    n[0] = 1.0;
    for j in 1..=3 {
        left[j] = t - kn[span + 1 - j];
        right[j] = kn[span + j] - t;
        let mut saved = 0.0;
        for r in 0..j {
            let den = right[r + 1] + left[j - r];
            let tmp = if den.abs() > 0.0 { n[r] / den } else { 0.0 };
            n[r] = saved + right[r + 1] * tmp;
            saved = left[j - r] * tmp;
        }
        n[j] = saved;
    }
    (span - 3, n)
}

/// Evaluates a net.
pub fn eval_net(net: &[Point3], m: usize, u: f64, v: f64) -> Point3 {
    let (iu, bu) = basis(m, u);
    let (iv, bv) = basis(m, v);
    let mut p = Point3::ZERO;
    for a in 0..4 {
        for b in 0..4 {
            p += net[(iu + a) * m + iv + b] * (bu[a] * bv[b]);
        }
    }
    p
}

/// Global unknown of each net node: cage vertex at corners, shared nodes
/// along edges, own nodes inside.
fn node_ids(cage: &Cage, m: usize) -> (Vec<Vec<u32>>, usize) {
    let nv = cage.positions.len();
    let mut next = nv as u32;
    let mut edge_nodes: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    let mut ids = Vec::with_capacity(cage.quads.len());
    for quad in &cage.quads {
        let mut id = vec![u32::MAX; m * m];
        // Corners.
        id[0] = quad[0];
        id[(m - 1) * m] = quad[1];
        id[(m - 1) * m + m - 1] = quad[2];
        id[m - 1] = quad[3];
        // Edges: nodes s = 1..m-2 from corner k toward corner k+1.
        for k in 0..4 {
            let (a, b) = (quad[k], quad[(k + 1) % 4]);
            let key = (a.min(b), a.max(b));
            let shared = edge_nodes.entry(key).or_insert_with(|| {
                let v: Vec<u32> = (0..m - 2).map(|i| next + i as u32).collect();
                next += (m - 2) as u32;
                v
            });
            for s in 1..m - 1 {
                // Index along the key's direction (from key.0).
                let t = if a < b { s - 1 } else { m - 2 - s };
                let (i, j) = edge_node(k, s, m);
                id[i * m + j] = shared[t];
            }
        }
        for i in 1..m - 1 {
            for j in 1..m - 1 {
                id[i * m + j] = next;
                next += 1;
            }
        }
        ids.push(id);
    }
    (ids, next as usize)
}

/// Net position of node `s` (from corner `k`) on edge `k`.
fn edge_node(k: usize, s: usize, m: usize) -> (usize, usize) {
    match k {
        0 => (s, 0),
        1 => (m - 1, s),
        2 => (m - 1 - s, m - 1),
        _ => (0, m - 1 - s),
    }
}

/// The node one step inside the patch from edge node `s` of edge `k`.
fn inward(k: usize, s: usize, m: usize) -> (usize, usize) {
    match k {
        0 => (s, 1),
        1 => (m - 2, s),
        2 => (m - 1 - s, m - 2),
        _ => (1, m - 1 - s),
    }
}

struct Rows {
    rows: Vec<HashMap<u32, f64>>,
    rhs: Vec<[f64; 3]>,
}

impl Rows {
    /// Adds w·(Σ c·x − target)².
    fn add(&mut self, terms: &[(u32, f64)], target: [f64; 3], w: f64) {
        for &(a, ca) in terms {
            for &(b, cb) in terms {
                *self.rows[a as usize].entry(b).or_default() += w * ca * cb;
            }
            for c in 0..3 {
                self.rhs[a as usize][c] += w * ca * target[c];
            }
        }
    }
}

/// Fits patches over the layout of a fitted `cage` to `points`.
pub fn fit_patches(
    cage: &Cage,
    points: &[Point3],
    normals: Option<&[cad_math::Vec3]>,
    opts: &PatchOptions,
) -> SubdResult<PatchSurface> {
    let m = opts.controls.max(4);
    let topo = cage.topology()?;
    let weights = patch_weights(cage, &topo);
    let base = control_points(cage, &weights);
    let (ids, n) = node_ids(cage, m);
    // Start from the subdivision surface: nodes at their Greville points.
    let greville: Vec<f64> = {
        let k = knots(m);
        (0..m)
            .map(|i| (k[i + 1] + k[i + 2] + k[i + 3]) / 3.0)
            .collect()
    };
    let mut x = vec![Point3::ZERO; n];
    for (q, id) in ids.iter().enumerate() {
        for i in 0..m {
            for j in 0..m {
                x[id[i * m + j] as usize] = eval(&base[q], greville[i], greville[j]);
            }
        }
    }
    let mut feet = project(cage, &topo, &weights, points, normals);
    let nets_of = |x: &[Point3]| -> Vec<Vec<Point3>> {
        ids.iter()
            .map(|id| id.iter().map(|&k| x[k as usize]).collect())
            .collect()
    };
    for round in 0..opts.iterations.max(1) {
        if round > 0 {
            feet = reproject(&nets_of(&x), m, &topo, points, &feet);
        }
        x = solve(cage, &topo, &ids, n, m, points, &feet, opts, &x)?;
    }
    let nets = nets_of(&x);
    // The report: every point from its last foot, wherever it faces.
    let all: Vec<Foot> = feet
        .iter()
        .zip(project(cage, &topo, &weights, points, None))
        .map(|(f, g)| if f.dist.is_finite() { *f } else { g })
        .collect();
    let feet = reproject(&nets, m, &topo, points, &all);
    Ok(PatchSurface {
        m,
        deviation: deviation(&feet, opts.tolerance),
        distances: feet.iter().map(|f| f.dist).collect(),
        nets,
    })
}

#[allow(clippy::too_many_arguments)]
fn solve(
    cage: &Cage,
    topo: &Topology,
    ids: &[Vec<u32>],
    n: usize,
    m: usize,
    points: &[Point3],
    feet: &[Foot],
    opts: &PatchOptions,
    start: &[Point3],
) -> SubdResult<Vec<Point3>> {
    let mut rows = Rows {
        rows: vec![HashMap::new(); n],
        rhs: vec![[0.0; 3]; n],
    };
    // Data: dense normal equations per patch (in parallel), then merged.
    let mut by_quad: Vec<Vec<usize>> = vec![Vec::new(); cage.quads.len()];
    for (i, f) in feet.iter().enumerate() {
        if f.dist.is_finite() {
            by_quad[f.quad as usize].push(i);
        }
    }
    let mm = m * m;
    let blocks: Vec<(usize, Vec<f64>, Vec<[f64; 3]>)> = by_quad
        .par_iter()
        .enumerate()
        .filter(|(_, pts)| !pts.is_empty())
        .map(|(q, pts)| {
            let mut ata = vec![0.0; mm * mm];
            let mut atb = vec![[0.0; 3]; mm];
            for &i in pts {
                let f = feet[i];
                let p = points[i];
                let (iu, bu) = basis(m, f.u);
                let (iv, bv) = basis(m, f.v);
                let mut idx = [0usize; 16];
                let mut w = [0.0; 16];
                for a in 0..4 {
                    for b in 0..4 {
                        idx[a * 4 + b] = (iu + a) * m + iv + b;
                        w[a * 4 + b] = bu[a] * bv[b];
                    }
                }
                for k in 0..16 {
                    for l in 0..16 {
                        ata[idx[k] * mm + idx[l]] += w[k] * w[l];
                    }
                    atb[idx[k]][0] += w[k] * p.x;
                    atb[idx[k]][1] += w[k] * p.y;
                    atb[idx[k]][2] += w[k] * p.z;
                }
            }
            (q, ata, atb)
        })
        .collect();
    for (q, ata, atb) in blocks {
        let id = &ids[q];
        for k in 0..mm {
            let gk = id[k] as usize;
            for c in 0..3 {
                rows.rhs[gk][c] += atb[k][c];
            }
            for l in 0..mm {
                let a = ata[k * mm + l];
                if a != 0.0 {
                    *rows.rows[gk].entry(id[l]).or_default() += a;
                }
            }
        }
    }
    let per_patch = (points.len() as f64 / cage.quads.len() as f64).max(1.0);
    // Fairness: second differences along rows and columns of every net.
    let ws = opts.smoothing * per_patch / (m * m) as f64 * 16.0;
    for id in ids {
        for i in 0..m {
            for j in 0..m {
                if i + 2 < m {
                    rows.add(
                        &[
                            (id[i * m + j], 1.0),
                            (id[(i + 1) * m + j], -2.0),
                            (id[(i + 2) * m + j], 1.0),
                        ],
                        [0.0; 3],
                        ws,
                    );
                }
                if j + 2 < m {
                    rows.add(
                        &[
                            (id[i * m + j], 1.0),
                            (id[i * m + j + 1], -2.0),
                            (id[i * m + j + 2], 1.0),
                        ],
                        [0.0; 3],
                        ws,
                    );
                }
            }
        }
    }
    // Tangent continuity across shared edges (each edge once).
    let wc = opts.continuity * per_patch / m as f64;
    for (q, _) in cage.quads.iter().enumerate() {
        for k in 0..4 {
            let a = topo.across[q][k];
            if (a.quad as usize) < q {
                continue;
            }
            // Creases stay sharp.
            let quad = cage.quads[q];
            if topo.is_crease(quad[k], quad[(k + 1) % 4]) {
                continue;
            }
            let (ka, kb) = (k, a.edge as usize);
            for s in 0..m {
                // Node s from our corner k is node m-1-s from its corner.
                let (bi, bj) = edge_node(ka, s, m);
                let (ai, aj) = inward(ka, s, m);
                let (ci, cj) = inward(kb, m - 1 - s, m);
                let b = ids[q][bi * m + bj];
                let i1 = ids[q][ai * m + aj];
                let i2 = ids[a.quad as usize][ci * m + cj];
                rows.add(&[(i1, 1.0), (i2, 1.0), (b, -2.0)], [0.0; 3], wc);
            }
        }
    }
    // Solve each coordinate.
    let a: Vec<Vec<(u32, f64)>> = rows
        .rows
        .into_iter()
        .map(|r| {
            let mut v: Vec<(u32, f64)> = r.into_iter().collect();
            v.sort_unstable_by_key(|e| e.0);
            v
        })
        .collect();
    let rhs = rows.rhs;
    let solved: Vec<Vec<f64>> = (0..3)
        .into_par_iter()
        .map(|c| {
            let b: Vec<f64> = rhs.iter().map(|r| r[c]).collect();
            let mut x: Vec<f64> = start.iter().map(|p| p[c]).collect();
            crate::fit::cg_rows(&a, &b, &mut x, 1e-9, 1500);
            x
        })
        .collect();
    let out: Vec<Point3> = (0..n)
        .map(|i| Point3::new(solved[0][i], solved[1][i], solved[2][i]))
        .collect();
    if out.iter().any(|p| !p.is_finite()) {
        return Err(SubdError::Fit("the patch solve diverged".into()));
    }
    Ok(out)
}

/// Moves each point's foot to the closest point of the patch nets, from its
/// previous foot (Newton on the patch, then its neighbour when it runs into
/// an edge).
fn reproject(
    nets: &[Vec<Point3>],
    m: usize,
    topo: &Topology,
    points: &[Point3],
    feet: &[Foot],
) -> Vec<Foot> {
    points
        .par_iter()
        .zip(feet.par_iter())
        .map(|(&p, f)| {
            if !f.dist.is_finite() {
                return *f;
            }
            let (u, v, d) = closest_net(&nets[f.quad as usize], m, p, (f.u, f.v));
            let mut best = Foot {
                quad: f.quad,
                u,
                v,
                dist: d,
            };
            let edge = if v <= 1e-9 {
                Some((0usize, u))
            } else if u >= 1.0 - 1e-9 {
                Some((1, v))
            } else if v >= 1.0 - 1e-9 {
                Some((2, 1.0 - u))
            } else if u <= 1e-9 {
                Some((3, 1.0 - v))
            } else {
                None
            };
            if let Some((k, t)) = edge {
                const UV: [(f64, f64); 4] = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
                let a = topo.across[best.quad as usize][k];
                let e = a.edge as usize;
                let (p0, p1) = (UV[e], UV[(e + 1) % 4]);
                let s = 1.0 - t;
                let seed = (p0.0 + (p1.0 - p0.0) * s, p0.1 + (p1.1 - p0.1) * s);
                let (nu, nv, nd) = closest_net(&nets[a.quad as usize], m, p, seed);
                if nd < best.dist {
                    best = Foot {
                        quad: a.quad,
                        u: nu,
                        v: nv,
                        dist: nd,
                    };
                }
            }
            best
        })
        .collect()
}

/// Closest point on a net by Newton with numeric derivatives.
fn closest_net(net: &[Point3], m: usize, p: Point3, seed: (f64, f64)) -> (f64, f64, f64) {
    let (mut u, mut v) = seed;
    let h = 1e-5;
    for _ in 0..12 {
        let s = eval_net(net, m, u, v);
        let su = (eval_net(net, m, (u + h).min(1.0), v) - eval_net(net, m, (u - h).max(0.0), v))
            / ((u + h).min(1.0) - (u - h).max(0.0));
        let sv = (eval_net(net, m, u, (v + h).min(1.0)) - eval_net(net, m, u, (v - h).max(0.0)))
            / ((v + h).min(1.0) - (v - h).max(0.0));
        let r = s - p;
        let (a11, a12, a22) = (su.dot(su), su.dot(sv), sv.dot(sv));
        let (b1, b2) = (su.dot(r), sv.dot(r));
        let det = a11 * a22 - a12 * a12;
        if det.abs() < 1e-30 {
            break;
        }
        let du = (a22 * b1 - a12 * b2) / det;
        let dv = (a11 * b2 - a12 * b1) / det;
        let (nu, nv) = ((u - du).clamp(0.0, 1.0), (v - dv).clamp(0.0, 1.0));
        let moved = (nu - u).abs() + (nv - v).abs();
        u = nu;
        v = nv;
        if moved < 1e-10 {
            break;
        }
    }
    (u, v, eval_net(net, m, u, v).distance(p))
}

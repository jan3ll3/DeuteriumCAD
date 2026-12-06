//! Fitting a cage to points (a mesh's vertices).
//!
//! Alternates two steps: every point is projected onto the current surface
//! (its patch and parameters), then the cage vertices are solved for by
//! linear least squares so that the surface at those parameters lands on
//! the points, with a small fairness term (the cage's umbrella Laplacian)
//! that keeps vertices with few points well placed. Each patch point is a
//! fixed combination of cage vertices ([`crate::acc`]), so the second step
//! is a sparse symmetric positive definite system, solved per coordinate
//! by preconditioned conjugate gradients.

use crate::acc::{PatchWeights, control_points, patch_weights};
use crate::bezier::{bernstein, closest};
use crate::{Cage, SubdError, SubdResult, Topology};
use cad_math::Point3;
use rayon::prelude::*;
use std::collections::HashMap;

/// Settings.
#[derive(Clone, Copy, Debug)]
pub struct FitOptions {
    /// Project / solve rounds.
    pub iterations: usize,
    /// Weight of the fairness term relative to the data (per point).
    pub smoothing: f64,
    /// Distance counted as "within tolerance" in the deviation report.
    pub tolerance: f64,
}

impl Default for FitOptions {
    fn default() -> Self {
        Self {
            iterations: 6,
            smoothing: 0.02,
            tolerance: 0.05,
        }
    }
}

/// How far the points are from the fitted surface.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Deviation {
    /// Largest distance.
    pub max: f64,
    /// Mean distance.
    pub mean: f64,
    /// Root mean square distance.
    pub rms: f64,
    /// Fraction of the points within the tolerance.
    pub within: f64,
    /// The tolerance used.
    pub tolerance: f64,
}

/// A point's place on the surface.
#[derive(Clone, Copy, Debug)]
pub struct Foot {
    /// Patch (quad).
    pub quad: u32,
    /// Parameters.
    pub u: f64,
    /// Parameters.
    pub v: f64,
    /// Distance.
    pub dist: f64,
}

/// The fitted cage and how close it came.
#[derive(Clone, Debug)]
pub struct FitResult {
    /// The cage.
    pub cage: Cage,
    /// Deviation of the points from its surface.
    pub deviation: Deviation,
    /// Each point's distance from the surface.
    pub distances: Vec<f64>,
}

/// Uniform grid of patch samples for nearest-sample queries.
struct Grid {
    cell: f64,
    min: Point3,
    cells: HashMap<(i32, i32, i32), Vec<Sample>>,
}

/// A point of a patch: position, unit normal, patch and parameters.
type Sample = (Point3, cad_math::Vec3, u32, f64, f64);

impl Grid {
    fn key(&self, p: Point3) -> (i32, i32, i32) {
        let d = (p - self.min) / self.cell;
        (d.x.floor() as i32, d.y.floor() as i32, d.z.floor() as i32)
    }

    /// The nearest sample whose normal `accept`s.
    fn nearest(
        &self,
        p: Point3,
        accept: impl Fn(cad_math::Vec3) -> bool,
    ) -> Option<(u32, f64, f64)> {
        let c = self.key(p);
        let mut best: Option<(f64, u32, f64, f64)> = None;
        for r in 0i32..64 {
            // Shell r.
            for dx in -r..=r {
                for dy in -r..=r {
                    for dz in -r..=r {
                        if dx.abs().max(dy.abs()).max(dz.abs()) != r {
                            continue;
                        }
                        if let Some(v) = self.cells.get(&(c.0 + dx, c.1 + dy, c.2 + dz)) {
                            for &(s, n, q, u, w) in v {
                                if !accept(n) {
                                    continue;
                                }
                                let d = s.distance_squared(p);
                                if best.is_none_or(|b| d < b.0) {
                                    best = Some((d, q, u, w));
                                }
                            }
                        }
                    }
                }
            }
            // Anything in a farther shell is at least r * cell away.
            if let Some(b) = best
                && b.0.sqrt() <= r as f64 * self.cell
            {
                break;
            }
        }
        best.map(|b| (b.1, b.2, b.3))
    }
}

const UV_CORNERS: [(f64, f64); 4] = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];

/// Projects every point onto the surface of `cage`. With `normals` (one
/// per point, pointing out), a point only lands where the surface faces the
/// same way, so on a thin wall it does not land on the far side; points
/// that cannot are given an infinite distance (left out of a fit).
pub fn project(
    cage: &Cage,
    topo: &Topology,
    weights: &PatchWeights,
    points: &[Point3],
    normals: Option<&[cad_math::Vec3]>,
) -> Vec<Foot> {
    let patches = control_points(cage, weights);
    // Samples: 6 x 6 per patch.
    const N: usize = 6;
    let samples: Vec<Sample> = patches
        .par_iter()
        .enumerate()
        .flat_map_iter(|(q, b)| {
            (0..N).flat_map(move |i| {
                (0..N).map(move |j| {
                    let (u, v) = ((i as f64 + 0.5) / N as f64, (j as f64 + 0.5) / N as f64);
                    let d = crate::bezier::derivs(b, u, v);
                    (d[0], d[1].cross(d[2]).normalize_or_zero(), q as u32, u, v)
                })
            })
        })
        .collect();
    let bb = cad_math::Aabb3::from_points(samples.iter().map(|s| s.0));
    let extent = (bb.max - bb.min).max_element().max(1e-9);
    let cell = (extent / (samples.len() as f64).cbrt()).max(1e-9) * 2.0;
    let mut grid = Grid {
        cell,
        min: bb.min,
        cells: HashMap::new(),
    };
    for s in &samples {
        let k = grid.key(s.0);
        grid.cells.entry(k).or_default().push(*s);
    }
    points
        .par_iter()
        .enumerate()
        .map(|(i, &p)| {
            let np = normals.map(|n| n[i]);
            let facing = |n: cad_math::Vec3| np.is_none_or(|m| n.dot(m) > 0.0);
            let found = grid.nearest(p, facing).or_else(|| {
                if np.is_some() {
                    None
                } else {
                    grid.nearest(p, |_| true)
                }
            });
            let Some((q, u, v)) = found else {
                return Foot {
                    quad: 0,
                    u: 0.5,
                    v: 0.5,
                    dist: f64::INFINITY,
                };
            };
            let mut best = {
                let (u, v, d) = closest(&patches[q as usize], p, (u, v));
                Foot {
                    quad: q,
                    u,
                    v,
                    dist: d,
                }
            };
            // On an edge of the patch: the neighbour may be closer.
            for _ in 0..2 {
                let Foot { quad, u, v, .. } = best;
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
                let Some((k, t)) = edge else { break };
                let a = topo.across[quad as usize][k];
                let e = a.edge as usize;
                let (p0, p1) = (UV_CORNERS[e], UV_CORNERS[(e + 1) % 4]);
                let s = 1.0 - t;
                let seed = (p0.0 + (p1.0 - p0.0) * s, p0.1 + (p1.1 - p0.1) * s);
                let (nu, nv, d) = closest(&patches[a.quad as usize], p, seed);
                if d < best.dist - 1e-12 {
                    best = Foot {
                        quad: a.quad,
                        u: nu,
                        v: nv,
                        dist: d,
                    };
                } else {
                    break;
                }
            }
            if let Some(m) = np {
                let d = crate::bezier::derivs(&patches[best.quad as usize], best.u, best.v);
                if d[1].cross(d[2]).dot(m) <= 0.0 {
                    best.dist = f64::INFINITY;
                }
            }
            best
        })
        .collect()
}

/// Deviation statistics of projected points.
pub fn deviation(feet: &[Foot], tolerance: f64) -> Deviation {
    if feet.is_empty() {
        return Deviation {
            tolerance,
            ..Default::default()
        };
    }
    let n = feet.len() as f64;
    let max = feet.iter().map(|f| f.dist).fold(0.0, f64::max);
    let mean = feet.iter().map(|f| f.dist).sum::<f64>() / n;
    let rms = (feet.iter().map(|f| f.dist * f.dist).sum::<f64>() / n).sqrt();
    let within = feet.iter().filter(|f| f.dist <= tolerance).count() as f64 / n;
    Deviation {
        max,
        mean,
        rms,
        within,
        tolerance,
    }
}

/// Sparse symmetric matrix in rows.
struct Sparse<'a> {
    rows: &'a [Vec<(u32, f64)>],
}

/// Preconditioned conjugate gradients on a sparse symmetric positive
/// definite matrix given by rows of (column, value).
pub(crate) fn cg_rows(a: &[Vec<(u32, f64)>], b: &[f64], x: &mut [f64], tol: f64, max_iter: usize) {
    cg(&Sparse { rows: a }, b, x, tol, max_iter);
}

impl Sparse<'_> {
    fn mul(&self, x: &[f64], out: &mut [f64]) {
        out.par_iter_mut().enumerate().for_each(|(i, o)| {
            *o = self.rows[i].iter().map(|&(j, a)| a * x[j as usize]).sum();
        });
    }
}

/// Preconditioned conjugate gradients.
fn cg(a: &Sparse, b: &[f64], x: &mut [f64], tol: f64, max_iter: usize) {
    let n = b.len();
    let diag: Vec<f64> = (0..n)
        .map(|i| {
            a.rows[i]
                .iter()
                .find(|(j, _)| *j as usize == i)
                .map_or(1.0, |e| e.1)
                .max(1e-300)
        })
        .collect();
    let mut r = vec![0.0; n];
    a.mul(x, &mut r);
    for i in 0..n {
        r[i] = b[i] - r[i];
    }
    let mut z: Vec<f64> = (0..n).map(|i| r[i] / diag[i]).collect();
    let mut p = z.clone();
    let mut rz: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
    let bnorm = b.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-300);
    let mut ap = vec![0.0; n];
    for _ in 0..max_iter {
        let rn = r.iter().map(|v| v * v).sum::<f64>().sqrt();
        if rn <= tol * bnorm {
            break;
        }
        a.mul(&p, &mut ap);
        let pap: f64 = p.iter().zip(&ap).map(|(a, b)| a * b).sum();
        if pap.abs() < 1e-300 {
            break;
        }
        let alpha = rz / pap;
        for i in 0..n {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
            z[i] = r[i] / diag[i];
        }
        let rz_new: f64 = r.iter().zip(&z).map(|(a, b)| a * b).sum();
        let beta = rz_new / rz;
        rz = rz_new;
        for i in 0..n {
            p[i] = z[i] + beta * p[i];
        }
    }
}

/// One least-squares solve of the cage positions for projected points.
fn solve(
    cage: &Cage,
    topo: &Topology,
    weights: &PatchWeights,
    points: &[Point3],
    feet: &[Foot],
    smoothing: f64,
) -> Vec<Point3> {
    let nv = cage.positions.len();
    // Points by patch.
    let mut by_quad: Vec<Vec<usize>> = vec![Vec::new(); cage.quads.len()];
    for (i, f) in feet.iter().enumerate() {
        if f.dist.is_finite() {
            by_quad[f.quad as usize].push(i);
        }
    }
    // Per patch: local cage vertices, local normal equations.
    let blocks: Vec<(Vec<u32>, Vec<f64>, Vec<[f64; 3]>)> = (0..cage.quads.len())
        .into_par_iter()
        .map(|q| {
            let mut local: Vec<u32> = weights[q]
                .iter()
                .flat_map(|w| w.iter().map(|e| e.0))
                .collect();
            local.sort_unstable();
            local.dedup();
            let m = local.len();
            let idx = |v: u32| local.binary_search(&v).unwrap_or(0);
            // 16 x m matrix.
            let mut g = vec![0.0; 16 * m];
            for (c, w) in weights[q].iter().enumerate() {
                for &(v, x) in w {
                    g[c * m + idx(v)] += x;
                }
            }
            let mut ata = vec![0.0; m * m];
            let mut atb = vec![[0.0; 3]; m];
            let mut row = vec![0.0; m];
            for &i in &by_quad[q] {
                let f = feet[i];
                let (bu, bv) = (bernstein(f.u), bernstein(f.v));
                row.iter_mut().for_each(|r| *r = 0.0);
                for a in 0..4 {
                    for b in 0..4 {
                        let s = bu[a] * bv[b];
                        let gr = &g[(a * 4 + b) * m..(a * 4 + b + 1) * m];
                        for k in 0..m {
                            row[k] += s * gr[k];
                        }
                    }
                }
                let p = points[i];
                for k in 0..m {
                    if row[k] == 0.0 {
                        continue;
                    }
                    for l in 0..m {
                        ata[k * m + l] += row[k] * row[l];
                    }
                    atb[k][0] += row[k] * p.x;
                    atb[k][1] += row[k] * p.y;
                    atb[k][2] += row[k] * p.z;
                }
            }
            (local, ata, atb)
        })
        .collect();
    let mut rows: Vec<HashMap<u32, f64>> = vec![HashMap::new(); nv];
    let mut rhs = vec![[0.0f64; 3]; nv];
    for (local, ata, atb) in &blocks {
        let m = local.len();
        for k in 0..m {
            let gk = local[k] as usize;
            for c in 0..3 {
                rhs[gk][c] += atb[k][c];
            }
            for l in 0..m {
                let a = ata[k * m + l];
                if a != 0.0 {
                    *rows[gk].entry(local[l]).or_default() += a;
                }
            }
        }
    }
    // Fairness: lambda * |L x|^2 with L the umbrella operator
    // (x_v - mean of the edge neighbours), lambda per vertex scaled to the
    // number of points.
    let lambda = smoothing * (points.len() as f64 / nv as f64).max(1.0);
    // Crease vertices are smoothed along their crease only; corners not at
    // all.
    let neighbours: Vec<Vec<u32>> = topo
        .ring
        .iter()
        .enumerate()
        .map(|(v, r)| match topo.kind[v] {
            crate::VertexKind::Smooth => r
                .iter()
                .map(|&(q, k)| cage.quads[q as usize][(k as usize + 1) % 4])
                .collect(),
            crate::VertexKind::Crease(u, w) => vec![u, w],
            crate::VertexKind::Corner => Vec::new(),
        })
        .collect();
    for v in 0..nv {
        if neighbours[v].is_empty() {
            continue;
        }
        // Row of L for vertex v: +1 at v, -1/n at each neighbour.
        let n = neighbours[v].len() as f64;
        let mut lrow: Vec<(u32, f64)> = vec![(v as u32, 1.0)];
        lrow.extend(neighbours[v].iter().map(|&w| (w, -1.0 / n)));
        for &(a, wa) in &lrow {
            for &(b, wb) in &lrow {
                *rows[a as usize].entry(b).or_default() += lambda * wa * wb;
            }
        }
    }
    let rows: Vec<Vec<(u32, f64)>> = rows
        .into_iter()
        .map(|r| {
            let mut v: Vec<(u32, f64)> = r.into_iter().collect();
            v.sort_unstable_by_key(|e| e.0);
            v
        })
        .collect();
    let a = Sparse { rows: &rows };
    let mut out = cage.positions.clone();
    let solved: Vec<Vec<f64>> = (0..3)
        .into_par_iter()
        .map(|c| {
            let b: Vec<f64> = rhs.iter().map(|r| r[c]).collect();
            let mut x: Vec<f64> = cage.positions.iter().map(|p| p[c]).collect();
            cg(&a, &b, &mut x, 1e-10, 4 * nv + 100);
            x
        })
        .collect();
    for v in 0..nv {
        out[v] = Point3::new(solved[0][v], solved[1][v], solved[2][v]);
    }
    out
}

/// Fits `cage` to `points`.
pub fn fit_cage(
    mut cage: Cage,
    points: &[Point3],
    normals: Option<&[cad_math::Vec3]>,
    opts: &FitOptions,
) -> SubdResult<FitResult> {
    if points.is_empty() {
        return Err(SubdError::Fit("no points".into()));
    }
    let topo = cage.topology()?;
    let weights = patch_weights(&cage, &topo);
    for _ in 0..opts.iterations.max(1) {
        let feet = project(&cage, &topo, &weights, points, normals);
        cage.positions = solve(&cage, &topo, &weights, points, &feet, opts.smoothing);
        if cage.positions.iter().any(|p| !p.is_finite()) {
            return Err(SubdError::Fit("the solve diverged".into()));
        }
    }
    // The report measures every point to wherever it is closest.
    let feet = project(&cage, &topo, &weights, points, None);
    Ok(FitResult {
        deviation: deviation(&feet, opts.tolerance),
        distances: feet.iter().map(|f| f.dist).collect(),
        cage,
    })
}

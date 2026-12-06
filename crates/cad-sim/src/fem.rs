//! Trilinear hexahedra (8 nodes) on the voxel grid: element matrices for
//! linear elasticity and heat conduction, and a matrix-free operator with a
//! Jacobi-preconditioned conjugate-gradient solver. Products gather per
//! node, so they run in parallel and give the same result on any number of
//! threads.

use crate::grid::{CORNERS, Grid};
use cad_math::Vec3;
use rayon::prelude::*;

/// Natural coordinates of the corners (±1).
fn corner_xi(a: usize) -> [f64; 3] {
    CORNERS[a].map(|c| if c == 0 { -1.0 } else { 1.0 })
}

/// Derivatives of the eight shape functions with respect to x, y, z at a
/// natural point, for a brick of sides `step`.
pub fn shape_gradients(xi: [f64; 3], step: Vec3) -> [[f64; 3]; 8] {
    let mut g = [[0.0; 3]; 8];
    for (a, ga) in g.iter_mut().enumerate() {
        let c = corner_xi(a);
        let f = [1.0 + c[0] * xi[0], 1.0 + c[1] * xi[1], 1.0 + c[2] * xi[2]];
        // dN/dξ scaled by dξ/dx = 2/step.
        ga[0] = 2.0 / step.x / 8.0 * c[0] * f[1] * f[2];
        ga[1] = 2.0 / step.y / 8.0 * c[1] * f[0] * f[2];
        ga[2] = 2.0 / step.z / 8.0 * c[2] * f[0] * f[1];
    }
    g
}

const GAUSS: f64 = 0.577_350_269_189_625_8;

fn gauss_points() -> impl Iterator<Item = [f64; 3]> {
    (0..8).map(|i| {
        [
            if i & 1 == 0 { -GAUSS } else { GAUSS },
            if i & 2 == 0 { -GAUSS } else { GAUSS },
            if i & 4 == 0 { -GAUSS } else { GAUSS },
        ]
    })
}

/// Strain-displacement matrix (6 × 24; Voigt order xx, yy, zz, xy, yz,
/// zx with engineering shear) at a natural point.
pub fn strain_matrix(xi: [f64; 3], step: Vec3) -> [[f64; 24]; 6] {
    let g = shape_gradients(xi, step);
    let mut b = [[0.0; 24]; 6];
    for a in 0..8 {
        let [dx, dy, dz] = g[a];
        let c = 3 * a;
        b[0][c] = dx;
        b[1][c + 1] = dy;
        b[2][c + 2] = dz;
        b[3][c] = dy;
        b[3][c + 1] = dx;
        b[4][c + 1] = dz;
        b[4][c + 2] = dy;
        b[5][c] = dz;
        b[5][c + 2] = dx;
    }
    b
}

/// Isotropic elasticity matrix (6 × 6) for Young's modulus `e`.
pub fn elasticity(e: f64, nu: f64) -> [[f64; 6]; 6] {
    let l = e * nu / ((1.0 + nu) * (1.0 - 2.0 * nu));
    let m = e / (2.0 * (1.0 + nu));
    let mut d = [[0.0; 6]; 6];
    for i in 0..3 {
        for j in 0..3 {
            d[i][j] = l;
        }
        d[i][i] = l + 2.0 * m;
        d[i + 3][i + 3] = m;
    }
    d
}

/// Element stiffness (24 × 24, row-major) of a brick of sides `step` with
/// unit Young's modulus.
pub fn stiffness(step: Vec3, nu: f64) -> Vec<f64> {
    let d = elasticity(1.0, nu);
    let w = step.x * step.y * step.z / 8.0;
    let mut k = vec![0.0; 24 * 24];
    for xi in gauss_points() {
        let b = strain_matrix(xi, step);
        // D·B (6 × 24).
        let mut db = [[0.0; 24]; 6];
        for i in 0..6 {
            for j in 0..24 {
                db[i][j] = (0..6).map(|m| d[i][m] * b[m][j]).sum();
            }
        }
        for r in 0..24 {
            for c in 0..24 {
                let v: f64 = (0..6).map(|m| b[m][r] * db[m][c]).sum();
                k[r * 24 + c] += v * w;
            }
        }
    }
    k
}

/// Element conduction matrix (8 × 8) of a brick of sides `step` with unit
/// conductivity.
pub fn conduction(step: Vec3) -> Vec<f64> {
    let w = step.x * step.y * step.z / 8.0;
    let mut k = vec![0.0; 64];
    for xi in gauss_points() {
        let g = shape_gradients(xi, step);
        for a in 0..8 {
            for b in 0..8 {
                k[a * 8 + b] += w * (g[a][0] * g[b][0] + g[a][1] * g[b][1] + g[a][2] * g[b][2]);
            }
        }
    }
    k
}

/// `K = Σ scale_e · KE` over the grid's elements, applied without
/// assembling it.
pub struct Operator<'a> {
    /// The grid.
    pub grid: &'a Grid,
    /// Element matrix, row-major, `(8 · dofs)²`.
    pub ke: &'a [f64],
    /// Degrees of freedom per node (3 elastic, 1 thermal).
    pub dofs: usize,
    /// Factor per element (0: no contribution).
    pub scale: &'a [f64],
    /// Extra diagonal terms (convection), per dof.
    pub diag_extra: Option<&'a [f64]>,
}

impl Operator<'_> {
    fn n(&self) -> usize {
        8 * self.dofs
    }

    /// `y = K x`.
    pub fn apply(&self, x: &[f64], y: &mut [f64]) {
        let d = self.dofs;
        let n = self.n();
        y.par_chunks_mut(d).enumerate().for_each(|(node, yn)| {
            yn.fill(0.0);
            for (e, a) in self.grid.node_elements(node) {
                let s = self.scale[e];
                if s == 0.0 {
                    continue;
                }
                let nodes = self.grid.element_nodes(e);
                for di in 0..d {
                    let row = &self.ke[(a * d + di) * n..(a * d + di + 1) * n];
                    let mut acc = 0.0;
                    for (b, &nb) in nodes.iter().enumerate() {
                        for dj in 0..d {
                            acc += row[b * d + dj] * x[nb * d + dj];
                        }
                    }
                    yn[di] += s * acc;
                }
            }
            if let Some(extra) = self.diag_extra {
                for di in 0..d {
                    yn[di] += extra[node * d + di] * x[node * d + di];
                }
            }
        });
    }

    /// The diagonal of `K`.
    pub fn diagonal(&self) -> Vec<f64> {
        let d = self.dofs;
        let n = self.n();
        let mut out = vec![0.0; self.grid.node_count() * d];
        out.par_chunks_mut(d).enumerate().for_each(|(node, on)| {
            for (e, a) in self.grid.node_elements(node) {
                for di in 0..d {
                    let i = a * d + di;
                    on[di] += self.scale[e] * self.ke[i * n + i];
                }
            }
            if let Some(extra) = self.diag_extra {
                for di in 0..d {
                    on[di] += extra[node * d + di];
                }
            }
        });
        out
    }

    /// Element energy density `u_eᵀ KE u_e` (unscaled) of every element.
    pub fn element_energy(&self, u: &[f64]) -> Vec<f64> {
        let d = self.dofs;
        let n = self.n();
        (0..self.grid.element_count())
            .into_par_iter()
            .map(|e| {
                if !self.grid.solid[e] {
                    return 0.0;
                }
                let nodes = self.grid.element_nodes(e);
                let ue: Vec<f64> = nodes
                    .iter()
                    .flat_map(|&nb| (0..d).map(move |dj| u[nb * d + dj]))
                    .collect();
                let mut s = 0.0;
                for r in 0..n {
                    let row = &self.ke[r * n..(r + 1) * n];
                    s += ue[r] * row.iter().zip(&ue).map(|(a, b)| a * b).sum::<f64>();
                }
                s
            })
            .collect()
    }
}

/// The dot product, summed in fixed chunks (each in order, then the chunks
/// in order) so it is the same on any number of threads: a parallel
/// `sum` splits where the threads steal work, and float sums depend on
/// the order.
pub(crate) fn dot(a: &[f64], b: &[f64]) -> f64 {
    const CHUNK: usize = 4096;
    let partial: Vec<f64> = a
        .par_chunks(CHUNK)
        .zip(b.par_chunks(CHUNK))
        .map(|(x, y)| x.iter().zip(y).map(|(p, q)| p * q).sum::<f64>())
        .collect();
    partial.iter().sum()
}

/// Solves `K x = b` for the free dofs (`fixed[i]` keeps `x[i]` as given)
/// with Jacobi-preconditioned conjugate gradients. Returns the iteration
/// count, or `None` if it did not converge.
pub fn solve(
    op: &Operator,
    b: &[f64],
    x: &mut [f64],
    fixed: &[bool],
    tol: f64,
    max_iter: usize,
) -> Option<usize> {
    let len = b.len();
    let diag = op.diagonal();
    let inv: Vec<f64> = diag
        .iter()
        .zip(fixed)
        .map(|(d, f)| if *f || *d <= 0.0 { 0.0 } else { 1.0 / d })
        .collect();
    let mut ax = vec![0.0; len];
    op.apply(x, &mut ax);
    let mut r: Vec<f64> = (0..len)
        .map(|i| if fixed[i] { 0.0 } else { b[i] - ax[i] })
        .collect();
    // Relative to the load, or to the first residual when the fixed values
    // drive the problem alone (no load: `b` is zero).
    let bnorm = dot(b, b).sqrt().max(dot(&r, &r).sqrt()).max(1e-300);
    let mut z: Vec<f64> = r.iter().zip(&inv).map(|(r, m)| r * m).collect();
    let mut p = z.clone();
    let mut rz = dot(&r, &z);
    let mut ap = vec![0.0; len];
    for it in 0..max_iter {
        if dot(&r, &r).sqrt() <= tol * bnorm {
            return Some(it);
        }
        op.apply(&p, &mut ap);
        for i in 0..len {
            if fixed[i] {
                ap[i] = 0.0;
            }
        }
        let pap = dot(&p, &ap);
        if pap <= 0.0 {
            return None;
        }
        let alpha = rz / pap;
        x.par_iter_mut()
            .zip(&p)
            .for_each(|(xi, pi)| *xi += alpha * pi);
        r.par_iter_mut()
            .zip(&ap)
            .for_each(|(ri, ai)| *ri -= alpha * ai);
        z.par_iter_mut()
            .zip(&r)
            .zip(&inv)
            .for_each(|((zi, ri), m)| *zi = ri * m);
        let rz_new = dot(&r, &z);
        let beta = rz_new / rz;
        rz = rz_new;
        p.par_iter_mut()
            .zip(&z)
            .for_each(|(pi, zi)| *pi = zi + beta * *pi);
    }
    (dot(&r, &r).sqrt() <= tol * bnorm * 10.0).then_some(max_iter)
}

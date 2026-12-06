//! Linear static stress, modal (natural frequencies) and steady-state
//! thermal studies on a voxel grid. Units: millimetres, newtons,
//! megapascals, tonnes (so frequencies come out in hertz), watts, kelvin.

use crate::fem::{Operator, conduction, elasticity, solve, stiffness, strain_matrix};
use crate::grid::Grid;
use crate::{SimError, SimResult};
use cad_math::Vec3;
use nalgebra::{DMatrix, SymmetricEigen};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// Mechanical properties.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Elastic {
    /// Young's modulus, MPa.
    pub youngs: f64,
    /// Poisson's ratio.
    pub poisson: f64,
    /// Density, g/cm³.
    pub density: f64,
    /// Yield strength, MPa.
    pub yield_strength: f64,
}

impl Elastic {
    /// Density in t/mm³ (consistent with N, mm, s).
    pub fn density_t_mm3(&self) -> f64 {
        self.density * 1e-9
    }
}

/// A force spread evenly over nodes.
#[derive(Clone, Debug, PartialEq)]
pub struct Load {
    /// Nodes.
    pub nodes: Vec<usize>,
    /// Total force, N.
    pub force: Vec3,
}

/// Result of a static study.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StaticResult {
    /// Displacement per node (x, y, z), mm.
    pub displacement: Vec<f64>,
    /// Von Mises stress per element (0 for void), MPa.
    pub von_mises: Vec<f64>,
    /// Largest displacement magnitude, mm.
    pub max_displacement: f64,
    /// Largest von Mises stress, MPa.
    pub max_von_mises: f64,
    /// Yield strength over the largest stress.
    pub safety_factor: f64,
    /// Sum of the reaction forces at the fixed nodes, N.
    pub reaction: Vec3,
    /// Solver iterations.
    pub iterations: usize,
}

fn solid_scale(grid: &Grid, value: f64) -> Vec<f64> {
    grid.solid
        .iter()
        .map(|s| if *s { value } else { 0.0 })
        .collect()
}

/// Dofs that do not move: the fixed nodes and every node outside the
/// solid.
fn fixed_mask(grid: &Grid, fixed: &[usize], dofs: usize) -> Vec<bool> {
    let mut mask: Vec<bool> = (0..grid.node_count())
        .flat_map(|n| std::iter::repeat_n(!grid.node_active(n), dofs))
        .collect();
    for &n in fixed {
        for d in 0..dofs {
            mask[n * dofs + d] = true;
        }
    }
    mask
}

fn max_iter(grid: &Grid) -> usize {
    (grid.node_count() * 3).clamp(2000, 60_000)
}

/// Von Mises stress at element centres for unit Young's modulus scaled by
/// `scale`.
fn von_mises(grid: &Grid, u: &[f64], nu: f64, scale: &[f64]) -> Vec<f64> {
    let b = strain_matrix([0.0; 3], grid.step);
    let d = elasticity(1.0, nu);
    (0..grid.element_count())
        .into_par_iter()
        .map(|e| {
            if scale[e] == 0.0 {
                return 0.0;
            }
            let nodes = grid.element_nodes(e);
            let mut ue = [0.0; 24];
            for (a, &n) in nodes.iter().enumerate() {
                for k in 0..3 {
                    ue[3 * a + k] = u[3 * n + k];
                }
            }
            let mut eps = [0.0; 6];
            for (i, row) in b.iter().enumerate() {
                eps[i] = row.iter().zip(&ue).map(|(a, b)| a * b).sum();
            }
            let mut s = [0.0; 6];
            for i in 0..6 {
                s[i] = scale[e] * (0..6).map(|m| d[i][m] * eps[m]).sum::<f64>();
            }
            let (sx, sy, sz, txy, tyz, tzx) = (s[0], s[1], s[2], s[3], s[4], s[5]);
            (0.5 * ((sx - sy).powi(2) + (sy - sz).powi(2) + (sz - sx).powi(2))
                + 3.0 * (txy * txy + tyz * tyz + tzx * tzx))
                .sqrt()
        })
        .collect()
}

/// Spreads loads (and optionally gravity, mm/s²) into a force vector.
fn force_vector(grid: &Grid, mat: &Elastic, loads: &[Load], gravity: Option<Vec3>) -> Vec<f64> {
    let mut f = vec![0.0; grid.node_count() * 3];
    for l in loads {
        if l.nodes.is_empty() {
            continue;
        }
        let share = l.force / l.nodes.len() as f64;
        for &n in &l.nodes {
            f[3 * n] += share.x;
            f[3 * n + 1] += share.y;
            f[3 * n + 2] += share.z;
        }
    }
    if let Some(g) = gravity {
        let m = mat.density_t_mm3() * grid.element_volume() / 8.0;
        for (e, s) in grid.solid.iter().enumerate() {
            if !s {
                continue;
            }
            for n in grid.element_nodes(e) {
                f[3 * n] += m * g.x;
                f[3 * n + 1] += m * g.y;
                f[3 * n + 2] += m * g.z;
            }
        }
    }
    f
}

/// Linear static stress.
pub fn solve_static(
    grid: &Grid,
    mat: &Elastic,
    fixed: &[usize],
    loads: &[Load],
    gravity: Option<Vec3>,
) -> SimResult<StaticResult> {
    if fixed.is_empty() {
        return Err(SimError::Setup(
            "add a fixed constraint: an unsupported body has no static solution".into(),
        ));
    }
    let ke = stiffness(grid.step, mat.poisson);
    let scale = solid_scale(grid, mat.youngs);
    let op = Operator {
        grid,
        ke: &ke,
        dofs: 3,
        scale: &scale,
        diag_extra: None,
    };
    let f = force_vector(grid, mat, loads, gravity);
    let mask = fixed_mask(grid, fixed, 3);
    let mut u = vec![0.0; f.len()];
    let iterations = solve(&op, &f, &mut u, &mask, 1e-8, max_iter(grid))
        .ok_or_else(|| SimError::Solver("the stress solution did not converge".into()))?;
    let vm = von_mises(grid, &u, mat.poisson, &scale);
    let max_displacement = u
        .as_chunks::<3>()
        .0
        .iter()
        .map(|d| Vec3::new(d[0], d[1], d[2]).length())
        .fold(0.0, f64::max);
    let max_von_mises = vm.iter().copied().fold(0.0, f64::max);
    // Reactions: K u at the fixed nodes.
    let mut ku = vec![0.0; u.len()];
    op.apply(&u, &mut ku);
    let mut reaction = Vec3::ZERO;
    for &n in fixed {
        reaction += Vec3::new(ku[3 * n], ku[3 * n + 1], ku[3 * n + 2])
            - Vec3::new(f[3 * n], f[3 * n + 1], f[3 * n + 2]);
    }
    Ok(StaticResult {
        displacement: u,
        von_mises: vm,
        max_displacement,
        max_von_mises,
        safety_factor: if max_von_mises > 0.0 {
            mat.yield_strength / max_von_mises
        } else {
            f64::INFINITY
        },
        reaction,
        iterations,
    })
}

/// Result of a modal study.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModalResult {
    /// Natural frequencies, Hz, ascending.
    pub frequencies: Vec<f64>,
    /// Mode shapes (displacement per node, mass-normalised).
    pub shapes: Vec<Vec<f64>>,
}

/// The lowest natural frequencies and mode shapes (subspace iteration
/// with a lumped mass matrix).
pub fn solve_modal(
    grid: &Grid,
    mat: &Elastic,
    fixed: &[usize],
    modes: usize,
) -> SimResult<ModalResult> {
    if fixed.is_empty() {
        return Err(SimError::Setup(
            "add a fixed constraint (free-free modes are not supported)".into(),
        ));
    }
    let modes = modes.clamp(1, 20);
    let q = (2 * modes).min(modes + 8);
    let ke = stiffness(grid.step, mat.poisson);
    let scale = solid_scale(grid, mat.youngs);
    let op = Operator {
        grid,
        ke: &ke,
        dofs: 3,
        scale: &scale,
        diag_extra: None,
    };
    let mask = fixed_mask(grid, fixed, 3);
    let len = grid.node_count() * 3;
    let mut mass = vec![0.0; len];
    let m_node = mat.density_t_mm3() * grid.element_volume() / 8.0;
    for (e, s) in grid.solid.iter().enumerate() {
        if *s {
            for n in grid.element_nodes(e) {
                for d in 0..3 {
                    mass[3 * n + d] += m_node;
                }
            }
        }
    }
    // Starting vectors: smooth fields in each direction.
    let size = Vec3::new(
        grid.dims[0] as f64,
        grid.dims[1] as f64,
        grid.dims[2] as f64,
    ) * grid.step;
    let mut x: Vec<Vec<f64>> = (0..q)
        .map(|c| {
            (0..len)
                .map(|i| {
                    if mask[i] {
                        return 0.0;
                    }
                    let p = (grid.node_pos(i / 3) - grid.origin) / size;
                    let dir = i % 3;
                    let w = (c / 3 + 1) as f64;
                    let base = (std::f64::consts::PI * w * (p.x + 0.7 * p.y + 0.3 * p.z)).sin()
                        + 0.1 * (p.x * 3.1 + p.y * 1.7 + p.z * 2.3 + c as f64).cos();
                    if dir == c % 3 { base } else { 0.1 * base }
                })
                .collect()
        })
        .collect();
    let mut lambda_prev = vec![0.0; modes];
    let mut lambdas = Vec::new();
    let mut y: Vec<Vec<f64>> = vec![vec![0.0; len]; q];
    for _ in 0..40 {
        // Y = K⁻¹ M X.
        let solved: Vec<Option<Vec<f64>>> = x
            .par_iter()
            .zip(y.par_iter())
            .map(|(xc, yc)| {
                let rhs: Vec<f64> = xc.iter().zip(&mass).map(|(a, m)| a * m).collect();
                let mut sol = yc.clone();
                solve(&op, &rhs, &mut sol, &mask, 1e-9, max_iter(grid)).map(|_| sol)
            })
            .collect();
        y = solved
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| SimError::Solver("the modal solution did not converge".into()))?;
        // Rayleigh–Ritz on span(Y).
        let ky: Vec<Vec<f64>> = y
            .iter()
            .map(|v| {
                let mut out = vec![0.0; len];
                op.apply(v, &mut out);
                out
            })
            .collect();
        let kr = DMatrix::from_fn(q, q, |i, j| dotv(&y[i], &ky[j]));
        let mr = DMatrix::from_fn(q, q, |i, j| {
            y[i].iter()
                .zip(&y[j])
                .zip(&mass)
                .map(|((a, b), m)| a * b * m)
                .sum()
        });
        let chol = nalgebra::Cholesky::new(mr)
            .ok_or_else(|| SimError::Solver("the modal subspace collapsed".into()))?;
        let l_inv = chol
            .l()
            .try_inverse()
            .ok_or_else(|| SimError::Solver("the modal subspace collapsed".into()))?;
        let c = &l_inv * &kr * l_inv.transpose();
        let c = (&c + c.transpose()) * 0.5;
        let eig = SymmetricEigen::new(c);
        let mut order: Vec<usize> = (0..q).collect();
        order.sort_by(|&a, &b| eig.eigenvalues[a].total_cmp(&eig.eigenvalues[b]));
        let phi = l_inv.transpose() * &eig.eigenvectors;
        x = order
            .iter()
            .map(|&k| {
                (0..len)
                    .map(|i| (0..q).map(|j| y[j][i] * phi[(j, k)]).sum())
                    .collect()
            })
            .collect();
        lambdas = order.iter().map(|&k| eig.eigenvalues[k]).collect();
        let converged = (0..modes)
            .all(|i| (lambdas[i] - lambda_prev[i]).abs() <= 1e-7 * lambdas[i].abs().max(1e-30));
        lambda_prev = lambdas[..modes].to_vec();
        if converged {
            break;
        }
    }
    Ok(ModalResult {
        frequencies: lambdas[..modes]
            .iter()
            .map(|l| l.max(0.0).sqrt() / (2.0 * std::f64::consts::PI))
            .collect(),
        shapes: x.into_iter().take(modes).collect(),
    })
}

fn dotv(a: &[f64], b: &[f64]) -> f64 {
    crate::fem::dot(a, b)
}

/// Convection on a set of nodes.
#[derive(Clone, Debug, PartialEq)]
pub struct Convection {
    /// Nodes.
    pub nodes: Vec<usize>,
    /// Area the nodes cover, mm².
    pub area: f64,
    /// Coefficient, W/(m²·K).
    pub coefficient: f64,
    /// Ambient temperature.
    pub ambient: f64,
}

/// Result of a thermal study.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThermalResult {
    /// Temperature per node.
    pub temperature: Vec<f64>,
    /// Mean temperature per element (0 for void).
    pub element_temperature: Vec<f64>,
    /// Lowest temperature in the solid.
    pub min: f64,
    /// Highest temperature in the solid.
    pub max: f64,
    /// Solver iterations.
    pub iterations: usize,
}

/// Steady-state heat conduction: fixed temperatures, heat inputs (W) and
/// convection on node sets; `conductivity` in W/(m·K).
pub fn solve_thermal(
    grid: &Grid,
    conductivity: f64,
    temperatures: &[(Vec<usize>, f64)],
    heat: &[(Vec<usize>, f64)],
    convection: &[Convection],
) -> SimResult<ThermalResult> {
    if temperatures.is_empty() && convection.is_empty() {
        return Err(SimError::Setup(
            "add a fixed temperature or convection: heat must leave somewhere".into(),
        ));
    }
    let ke = conduction(grid.step);
    // W/(m·K) → W/(mm·K).
    let scale = solid_scale(grid, conductivity * 1e-3);
    let n = grid.node_count();
    let mut extra = vec![0.0; n];
    let mut f = vec![0.0; n];
    for c in convection {
        if c.nodes.is_empty() {
            continue;
        }
        // W/(m²·K) → W/(mm²·K), shared over the nodes.
        let ha = c.coefficient * 1e-6 * c.area / c.nodes.len() as f64;
        for &i in &c.nodes {
            extra[i] += ha;
            f[i] += ha * c.ambient;
        }
    }
    for (nodes, power) in heat {
        if nodes.is_empty() {
            continue;
        }
        let share = power / nodes.len() as f64;
        for &i in nodes {
            f[i] += share;
        }
    }
    let op = Operator {
        grid,
        ke: &ke,
        dofs: 1,
        scale: &scale,
        diag_extra: Some(&extra),
    };
    let mut fixed: Vec<bool> = (0..n).map(|i| !grid.node_active(i)).collect();
    let mut t = vec![0.0; n];
    for (nodes, value) in temperatures {
        for &i in nodes {
            fixed[i] = true;
            t[i] = *value;
        }
    }
    let iterations = solve(&op, &f, &mut t, &fixed, 1e-10, max_iter(grid))
        .ok_or_else(|| SimError::Solver("the thermal solution did not converge".into()))?;
    let element_temperature: Vec<f64> = (0..grid.element_count())
        .map(|e| {
            if grid.solid[e] {
                grid.element_nodes(e).iter().map(|&i| t[i]).sum::<f64>() / 8.0
            } else {
                0.0
            }
        })
        .collect();
    let active: Vec<f64> = (0..n)
        .filter(|&i| grid.node_active(i))
        .map(|i| t[i])
        .collect();
    Ok(ThermalResult {
        min: active.iter().copied().fold(f64::INFINITY, f64::min),
        max: active.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        temperature: t,
        element_temperature,
        iterations,
    })
}

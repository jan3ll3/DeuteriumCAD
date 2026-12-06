//! Topology optimisation: SIMP (solid isotropic material with
//! penalisation) minimising compliance under a volume fraction, with a
//! sensitivity filter and optimality-criteria updates (Sigmund's 99-line
//! method on the voxel grid), and the iso-surface of the result as a
//! triangle mesh (marching tetrahedra).

use crate::fem::{Operator, solve, stiffness};
use crate::grid::{CORNERS, Grid};
use crate::progress::Progress;
use crate::studies::{Elastic, Load};
use crate::{SimError, SimResult};
use cad_math::Point3;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Settings of an optimisation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TopoParams {
    /// Share of the volume to keep (0 to 1).
    pub volume_fraction: f64,
    /// Penalisation exponent (3).
    pub penalty: f64,
    /// Filter radius in elements (1.5).
    pub filter_radius: f64,
    /// Iterations.
    pub iterations: usize,
}

impl Default for TopoParams {
    fn default() -> Self {
        Self {
            volume_fraction: 0.4,
            penalty: 3.0,
            filter_radius: 1.5,
            iterations: 30,
        }
    }
}

/// Result of an optimisation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TopoResult {
    /// Density per element (0 for void elements of the grid).
    pub density: Vec<f64>,
    /// Compliance per iteration (N·mm).
    pub compliance: Vec<f64>,
    /// Final volume fraction of the design space.
    pub volume_fraction: f64,
}

/// Runs SIMP over the grid's solid elements.
pub fn optimize(
    grid: &Grid,
    mat: &Elastic,
    fixed: &[usize],
    loads: &[Load],
    p: &TopoParams,
) -> SimResult<TopoResult> {
    optimize_pinned(grid, mat, fixed, loads, p, &[])
}

/// Runs SIMP over the grid's solid elements, holding the `pinned` ones
/// (preserved regions; empty for none) fully solid. The volume fraction
/// applies to the other solid elements.
pub fn optimize_pinned(
    grid: &Grid,
    mat: &Elastic,
    fixed: &[usize],
    loads: &[Load],
    p: &TopoParams,
    pinned: &[bool],
) -> SimResult<TopoResult> {
    optimize_watched(grid, mat, fixed, loads, p, pinned, &Progress::default())
}

/// [`optimize_pinned`] reporting each iteration to `progress` and stopping
/// (with [`SimError::Cancelled`]) when it is cancelled.
pub fn optimize_watched(
    grid: &Grid,
    mat: &Elastic,
    fixed: &[usize],
    loads: &[Load],
    p: &TopoParams,
    pinned: &[bool],
    progress: &Progress,
) -> SimResult<TopoResult> {
    let is_pinned = |e: usize| pinned.get(e).copied().unwrap_or(false);
    if fixed.is_empty() || loads.iter().all(|l| l.nodes.is_empty()) {
        return Err(SimError::Setup(
            "topology optimisation needs a fixed constraint and a load".into(),
        ));
    }
    if !(p.volume_fraction > 0.05 && p.volume_fraction < 1.0) {
        return Err(SimError::Setup(
            "the volume fraction is between 0.05 and 1".into(),
        ));
    }
    let ke = stiffness(grid.step, mat.poisson);
    let ne = grid.element_count();
    let design: Vec<usize> = (0..ne)
        .filter(|&e| grid.solid[e] && !is_pinned(e))
        .collect();
    if design.is_empty() {
        return Err(SimError::Setup("nothing is left to design".into()));
    }
    let mut x = vec![0.0; ne];
    for &e in &design {
        x[e] = p.volume_fraction;
    }
    for e in 0..ne {
        if grid.solid[e] && is_pinned(e) {
            x[e] = 1.0;
        }
    }
    // Filter neighbourhoods (within the design space).
    let r = p.filter_radius.max(1.0);
    let reach = r.ceil() as isize;
    let neighbours: Vec<Vec<(usize, f64)>> = design
        .par_iter()
        .map(|&e| {
            let [i, j, k] = grid.element_ijk(e).map(|v| v as isize);
            let mut out = Vec::new();
            for dk in -reach..=reach {
                for dj in -reach..=reach {
                    for di in -reach..=reach {
                        let (a, b, c) = (i + di, j + dj, k + dk);
                        if a < 0 || b < 0 || c < 0 {
                            continue;
                        }
                        let (a, b, c) = (a as usize, b as usize, c as usize);
                        if a >= grid.dims[0] || b >= grid.dims[1] || c >= grid.dims[2] {
                            continue;
                        }
                        let f = grid.element(a, b, c);
                        let w = r - ((di * di + dj * dj + dk * dk) as f64).sqrt();
                        if w > 0.0 && grid.solid[f] {
                            out.push((f, w));
                        }
                    }
                }
            }
            out
        })
        .collect();
    let mask = {
        let mut m: Vec<bool> = (0..grid.node_count())
            .flat_map(|n| std::iter::repeat_n(!grid.node_active(n), 3))
            .collect();
        for &n in fixed {
            for d in 0..3 {
                m[3 * n + d] = true;
            }
        }
        m
    };
    let mut f = vec![0.0; grid.node_count() * 3];
    for l in loads {
        if l.nodes.is_empty() {
            continue;
        }
        let s = l.force / l.nodes.len() as f64;
        for &n in &l.nodes {
            f[3 * n] += s.x;
            f[3 * n + 1] += s.y;
            f[3 * n + 2] += s.z;
        }
    }
    let e_min = 1e-9;
    let mut u = vec![0.0; f.len()];
    let mut history = Vec::with_capacity(p.iterations);
    let max_iter = (grid.node_count() * 3).clamp(2000, 60_000);
    progress.start_iterations(p.iterations.max(1));
    for _ in 0..p.iterations.max(1) {
        progress.check()?;
        let scale: Vec<f64> = x
            .iter()
            .enumerate()
            .map(|(e, &xe)| {
                if grid.solid[e] {
                    mat.youngs * (e_min + xe.powf(p.penalty) * (1.0 - e_min))
                } else {
                    0.0
                }
            })
            .collect();
        let op = Operator {
            grid,
            ke: &ke,
            dofs: 3,
            scale: &scale,
            diag_extra: None,
        };
        solve(&op, &f, &mut u, &mask, 1e-6, max_iter)
            .ok_or_else(|| SimError::Solver("the optimisation's solve did not converge".into()))?;
        let energy = op.element_energy(&u);
        let compliance: f64 = (0..ne).map(|e| scale[e] * energy[e]).sum();
        history.push(compliance);
        // Sensitivities and their filter.
        let dc: Vec<f64> = (0..ne)
            .map(|e| {
                if grid.solid[e] {
                    -p.penalty * x[e].powf(p.penalty - 1.0) * mat.youngs * (1.0 - e_min) * energy[e]
                } else {
                    0.0
                }
            })
            .collect();
        let filtered: Vec<f64> = design
            .par_iter()
            .zip(&neighbours)
            .map(|(&e, nb)| {
                let (mut num, mut den) = (0.0, 0.0);
                for &(g, w) in nb {
                    num += w * x[g] * dc[g];
                    den += w;
                }
                num / (x[e].max(1e-3) * den)
            })
            .collect();
        // Optimality criteria with bisection on the volume multiplier.
        let target = p.volume_fraction * design.len() as f64;
        let (mut lo, mut hi) = (1e-9, 1e9);
        let mv = 0.2;
        let mut new = x.clone();
        while (hi - lo) / (hi + lo) > 1e-4 {
            let mid = 0.5 * (lo + hi);
            let mut vol = 0.0;
            for (k, &e) in design.iter().enumerate() {
                let be = (-filtered[k] / mid).max(0.0).sqrt();
                let v = (x[e] * be).clamp(x[e] - mv, x[e] + mv).clamp(1e-3, 1.0);
                new[e] = v;
                vol += v;
            }
            if vol > target {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        x = new;
        progress.iteration_done();
    }
    let volume_fraction = design.iter().map(|&e| x[e]).sum::<f64>() / design.len() as f64;
    Ok(TopoResult {
        density: x,
        compliance: history,
        volume_fraction,
    })
}

/// The six tetrahedra of a cube (corners in [`CORNERS`] order) sharing the
/// diagonal 0–6.
const TETS: [[usize; 4]; 6] = [
    [0, 1, 2, 6],
    [0, 2, 3, 6],
    [0, 3, 7, 6],
    [0, 7, 4, 6],
    [0, 4, 5, 6],
    [0, 5, 1, 6],
];

/// The surface where the node-averaged density crosses `iso`, as a welded
/// triangle mesh with outward normals.
pub fn density_mesh(grid: &Grid, density: &[f64], iso: f64) -> (Vec<Point3>, Vec<u32>) {
    let [nx, ny, nz] = grid.dims;
    // Node values: the mean of the eight element slots around a node
    // (outside the grid or void: 0), so the surface closes.
    let node_value = |n: usize| -> f64 {
        let [i, j, k] = grid.node_ijk(n);
        let mut s = 0.0;
        for c in CORNERS {
            let (Some(a), Some(b), Some(d)) = (
                i.checked_sub(c[0]),
                j.checked_sub(c[1]),
                k.checked_sub(c[2]),
            ) else {
                continue;
            };
            if a < nx && b < ny && d < nz {
                let e = grid.element(a, b, d);
                if grid.solid[e] {
                    s += density[e];
                }
            }
        }
        s / 8.0
    };
    // Values exactly at the level would put surface vertices on nodes and
    // leave zero-area triangles: nudge them outside (the grid's border
    // nodes reach the level at most, and must stay outside to close it).
    let raw: Vec<f64> = (0..grid.node_count())
        .into_par_iter()
        .map(|n| {
            let v = node_value(n);
            if (v - iso).abs() < 1e-7 {
                iso - 1e-7
            } else {
                v
            }
        })
        .collect();
    iso_mesh(grid, &raw, iso)
}

/// The surface where a field given at the grid's nodes crosses `iso`
/// (above: inside), as a welded triangle mesh with outward normals, by
/// marching tetrahedra.
pub fn iso_mesh(grid: &Grid, field: &[f64], iso: f64) -> (Vec<Point3>, Vec<u32>) {
    let [nx, ny, nz] = grid.dims;
    // Values exactly at the level would put surface vertices on nodes and
    // leave zero-area triangles: nudge them outside (the grid's border
    // nodes reach the level at most, and must stay outside to close it).
    let values: Vec<f64> = field
        .iter()
        .map(|&v| {
            if (v - iso).abs() < 1e-7 {
                iso - 1e-7
            } else {
                v
            }
        })
        .collect();
    let mut verts: Vec<Point3> = Vec::new();
    let mut index: HashMap<(usize, usize), u32> = HashMap::new();
    let mut tris: Vec<u32> = Vec::new();
    let mut vertex = |a: usize, b: usize, verts: &mut Vec<Point3>| -> u32 {
        let key = if a < b { (a, b) } else { (b, a) };
        *index.entry(key).or_insert_with(|| {
            let (va, vb) = (values[a], values[b]);
            let t = ((iso - va) / (vb - va)).clamp(0.0, 1.0);
            let p = grid.node_pos(a).lerp(grid.node_pos(b), t);
            verts.push(p);
            (verts.len() - 1) as u32
        })
    };
    // Cubes in a fixed order: the mesh is the same on any thread count.
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                let e = grid.element(i, j, k);
                let nodes = grid.element_nodes(e);
                let vals = nodes.map(|n| values[n]);
                if vals.iter().all(|v| *v <= iso) || vals.iter().all(|v| *v > iso) {
                    continue;
                }
                for tet in TETS {
                    let ids = tet.map(|c| nodes[c]);
                    let inside: Vec<usize> = (0..4).filter(|&q| values[ids[q]] > iso).collect();
                    let outside: Vec<usize> = (0..4).filter(|&q| values[ids[q]] <= iso).collect();
                    // The density's gradient in this tetrahedron: the
                    // surface faces down it (out of the material).
                    let p0 = grid.node_pos(ids[0]);
                    let m = cad_math::DMat3::from_cols(
                        grid.node_pos(ids[1]) - p0,
                        grid.node_pos(ids[2]) - p0,
                        grid.node_pos(ids[3]) - p0,
                    )
                    .transpose();
                    let df = cad_math::Vec3::new(
                        values[ids[1]] - values[ids[0]],
                        values[ids[2]] - values[ids[0]],
                        values[ids[3]] - values[ids[0]],
                    );
                    let grad = m.inverse() * df;
                    let mut emit = |a: u32, b: u32, c: u32, verts: &Vec<Point3>| {
                        let (pa, pb, pc) =
                            (verts[a as usize], verts[b as usize], verts[c as usize]);
                        let nrm = (pb - pa).cross(pc - pa);
                        if nrm.dot(grad) <= 0.0 {
                            tris.extend_from_slice(&[a, b, c]);
                        } else {
                            tris.extend_from_slice(&[a, c, b]);
                        }
                    };
                    match (inside.len(), outside.len()) {
                        (1, 3) | (3, 1) => {
                            let lone = if inside.len() == 1 {
                                inside[0]
                            } else {
                                outside[0]
                            };
                            let others: Vec<usize> = (0..4).filter(|&q| q != lone).collect();
                            let v: Vec<u32> = others
                                .iter()
                                .map(|&q| vertex(ids[lone], ids[q], &mut verts))
                                .collect();
                            emit(v[0], v[1], v[2], &verts);
                        }
                        (2, 2) => {
                            let (a, b) = (inside[0], inside[1]);
                            let (c, d) = (outside[0], outside[1]);
                            let ac = vertex(ids[a], ids[c], &mut verts);
                            let ad = vertex(ids[a], ids[d], &mut verts);
                            let bc = vertex(ids[b], ids[c], &mut verts);
                            let bd = vertex(ids[b], ids[d], &mut verts);
                            emit(ac, ad, bd, &verts);
                            emit(ac, bd, bc, &verts);
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    (verts, tris)
}

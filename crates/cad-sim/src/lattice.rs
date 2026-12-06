//! Procedural lattices: triply periodic minimal surfaces (gyroid, Schwarz
//! P, diamond) thickened into shells, and cubic strut lattices, clipped to
//! a body's voxel grid. The field is positive inside the lattice and the
//! body; its zero level is the lattice's surface.

use crate::grid::{CORNERS, Grid};
use cad_math::{Point3, Vec3};
use rayon::prelude::*;
use std::f64::consts::TAU;

/// A lattice pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LatticeKind {
    /// Schoen's gyroid.
    Gyroid,
    /// Schwarz P (primitive).
    SchwarzP,
    /// Schwarz D (diamond).
    Diamond,
    /// Struts along the edges of cubic cells.
    Cubic,
}

impl LatticeKind {
    /// By name.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "gyroid" => LatticeKind::Gyroid,
            "schwarz_p" | "schwarz" | "primitive" => LatticeKind::SchwarzP,
            "diamond" | "schwarz_d" => LatticeKind::Diamond,
            "cubic" | "struts" => LatticeKind::Cubic,
            _ => return None,
        })
    }
}

/// Signed distance-like value of the lattice at `p` (positive inside the
/// walls or struts) for `cell` size and wall or strut `thickness`.
pub fn lattice_value(kind: LatticeKind, p: Point3, cell: f64, thickness: f64) -> f64 {
    let k = TAU / cell;
    let (x, y, z) = (p.x * k, p.y * k, p.z * k);
    let (sx, cx) = x.sin_cos();
    let (sy, cy) = y.sin_cos();
    let (sz, cz) = z.sin_cos();
    let (g, grad) = match kind {
        LatticeKind::Gyroid => (
            sx * cy + sy * cz + sz * cx,
            Vec3::new(cx * cy - sz * sx, cy * cz - sx * sy, cz * cx - sy * sz),
        ),
        LatticeKind::SchwarzP => (cx + cy + cz, Vec3::new(-sx, -sy, -sz)),
        LatticeKind::Diamond => (
            sx * sy * sz + sx * cy * cz + cx * sy * cz + cx * cy * sz,
            Vec3::new(
                cx * sy * sz + cx * cy * cz - sx * sy * cz - sx * cy * sz,
                sx * cy * sz - sx * sy * cz + cx * cy * cz - cx * sy * sz,
                sx * sy * cz - sx * cy * sz - cx * sy * sz + cx * cy * cz,
            ),
        ),
        LatticeKind::Cubic => {
            let d = |v: f64| {
                let m = v.rem_euclid(cell);
                m.min(cell - m)
            };
            let (dx, dy, dz) = (d(p.x), d(p.y), d(p.z));
            let to_strut = (dy * dy + dz * dz)
                .sqrt()
                .min((dx * dx + dz * dz).sqrt())
                .min((dx * dx + dy * dy).sqrt());
            return thickness / 2.0 - to_strut;
        }
    };
    let slope = (grad.length() * k).max(1e-9);
    thickness / 2.0 - g.abs() / slope
}

/// The lattice field at every node of the grid, clipped to the grid's
/// solid (the body): the smaller of the lattice value and the distance-like
/// depth inside the body.
pub fn lattice_field(grid: &Grid, kind: LatticeKind, cell: f64, thickness: f64) -> Vec<f64> {
    let h = grid.h();
    let [nx, ny, nz] = grid.dims;
    (0..grid.node_count())
        .into_par_iter()
        .map(|n| {
            let [i, j, k] = grid.node_ijk(n);
            let mut solid = 0;
            for c in CORNERS {
                let (Some(a), Some(b), Some(d)) = (
                    i.checked_sub(c[0]),
                    j.checked_sub(c[1]),
                    k.checked_sub(c[2]),
                ) else {
                    continue;
                };
                if a < nx && b < ny && d < nz && grid.solid[grid.element(a, b, d)] {
                    solid += 1;
                }
            }
            let inside = (solid as f64 / 8.0 - 0.5) * h;
            inside.min(lattice_value(kind, grid.node_pos(n), cell, thickness))
        })
        .collect()
}

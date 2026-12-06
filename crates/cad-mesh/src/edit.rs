//! Mesh > Modify > Reduce, Remesh and Smooth
//! (`docs/behaviour/mesh-to-cad.md` §1.5, §2.5) in their dialogs'
//! terms, over [`crate::reduce`], [`crate::remesh`] and [`crate::smooth`].
//!
//! Each takes a mesh and gives a new one with a one-line account of what
//! changed. The algorithms underneath run in a fixed order, so the result
//! does not depend on the number of threads.

use crate::reduce::{ReduceOptions, reduce};
use crate::remesh::{RemeshOptions, remesh};
use crate::smooth::{SmoothOptions, smooth_taubin};
use crate::{Mesh, MeshTopology};

/// Edges sharper than this stay as feature lines when "Preserve Sharp
/// Edges" is on (the algorithms' default).
pub const SHARP_ANGLE_DEG: f64 = 40.0;

/// What Reduce aims for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReduceTarget {
    /// About this many triangles.
    FaceCount(usize),
    /// This share of the triangles (0 to 1).
    Proportion(f64),
    /// As few triangles as stay within this deviation, mm.
    Tolerance(f64),
}

/// Reduce settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReduceSettings {
    /// What to aim for.
    pub target: ReduceTarget,
    /// Uniform (faces of similar size: an isotropic remesh to the count)
    /// instead of adaptive (quadric error decimation: small faces where the
    /// shape has detail). Tolerance is always adaptive.
    pub uniform: bool,
    /// Keep sharp edges as lines.
    pub preserve_sharp: bool,
    /// Boundary vertices never move.
    pub preserve_boundaries: bool,
}

/// Remesh settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemeshSettings {
    /// Edge lengths follow the curvature (short where it curves, long where
    /// flat) instead of being even.
    pub adaptive: bool,
    /// 0 to 1: 0.5 keeps the mean edge length, 1 halves it (about four
    /// times the triangles), 0 doubles it (a quarter).
    pub density: f64,
    /// Target edge length, mm (overrides `density`).
    pub length: Option<f64>,
    /// Keep sharp edges as lines.
    pub preserve_sharp: bool,
}

/// Smooth settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmoothSettings {
    /// 0 (unchanged) to 1 (strongest).
    pub smoothness: f64,
    /// Smooth vertices on sharp edges only along the edge line.
    pub preserve_sharp: bool,
    /// Boundary vertices never move.
    pub preserve_boundaries: bool,
}

/// Mean edge length of a mesh, mm (0 without edges).
pub fn mean_edge_length(mesh: &Mesh, topo: &MeshTopology) -> f64 {
    let n = topo.edge_count();
    if n == 0 {
        return 0.0;
    }
    topo.edges()
        .iter()
        .map(|&[a, b]| (mesh.point(a) - mesh.point(b)).length())
        .sum::<f64>()
        / n as f64
}

fn sharp(on: bool) -> Option<f64> {
    on.then(|| SHARP_ANGLE_DEG.to_radians())
}

/// Reduce: fewer triangles. Errors on bad settings.
pub fn reduce_mesh(mesh: &Mesh, s: &ReduceSettings) -> Result<(Mesh, String), String> {
    let n = mesh.triangle_count();
    if n == 0 {
        return Err("the mesh is empty".into());
    }
    let topo = mesh.topology();
    let target = match s.target {
        ReduceTarget::FaceCount(c) => {
            if c == 0 {
                return Err("the face count must be at least 1".into());
            }
            Some(c.min(n))
        }
        ReduceTarget::Proportion(p) => {
            if !(p > 0.0 && p <= 1.0) {
                return Err("the proportion must be above 0 % and at most 100 %".into());
            }
            Some(((n as f64 * p).round() as usize).max(1))
        }
        ReduceTarget::Tolerance(t) => {
            if !(t > 0.0 && t.is_finite()) {
                return Err("the tolerance must be a positive length".into());
            }
            None
        }
    };
    let out = match (target, s.uniform) {
        (Some(count), true) => {
            // Even faces: the edge length of equilateral triangles that
            // tile the area in `count`.
            let area = mesh.props().area;
            let h = (4.0 * area / (3f64.sqrt() * count as f64)).sqrt();
            remesh(
                mesh,
                &topo,
                &RemeshOptions {
                    feature_angle: sharp(s.preserve_sharp),
                    ..RemeshOptions::uniform(h)
                },
            )
        }
        _ => {
            let opts = ReduceOptions {
                target_triangles: target.unwrap_or(0),
                max_error: match s.target {
                    ReduceTarget::Tolerance(t) => t,
                    _ => f64::INFINITY,
                },
                feature_angle: sharp(s.preserve_sharp),
                lock_boundary: s.preserve_boundaries,
                ..ReduceOptions::default()
            };
            reduce(mesh, &topo, &opts).mesh
        }
    };
    let msg = format!(
        "reduced {} to {} triangles ({:.0} %)",
        n,
        out.triangle_count(),
        100.0 * out.triangle_count() as f64 / n as f64
    );
    Ok((out, msg))
}

/// Remesh: even (or curvature-following) triangles of a new size.
pub fn remesh_mesh(mesh: &Mesh, s: &RemeshSettings) -> Result<(Mesh, String), String> {
    let n = mesh.triangle_count();
    if n == 0 {
        return Err("the mesh is empty".into());
    }
    let topo = mesh.topology();
    let length = match s.length {
        Some(l) if l > 0.0 && l.is_finite() => l,
        Some(_) => return Err("the edge length must be a positive length".into()),
        None => {
            if !(0.0..=1.0).contains(&s.density) {
                return Err("the density goes from 0 to 1".into());
            }
            mean_edge_length(mesh, &topo) * 2f64.powf(1.0 - 2.0 * s.density)
        }
    };
    // Too many triangles would take minutes and gigabytes.
    let area = mesh.props().area;
    let expected = 4.0 * area / (3f64.sqrt() * length * length);
    if expected > 5.0e6 {
        return Err(format!(
            "an edge length of {length:.4} mm would make about {:.1} million triangles",
            expected / 1e6
        ));
    }
    let base = if s.adaptive {
        RemeshOptions::adaptive(length / 4.0, length * 2.0, length * 0.02)
    } else {
        RemeshOptions::uniform(length)
    };
    let out = remesh(
        mesh,
        &topo,
        &RemeshOptions {
            feature_angle: sharp(s.preserve_sharp),
            ..base
        },
    );
    let msg = format!(
        "remeshed {} to {} triangles, edges about {:.4} mm",
        n,
        out.triangle_count(),
        length
    );
    Ok((out, msg))
}

/// Smooth: Taubin smoothing, `smoothness` 0 to 1 (up to 30 step pairs).
pub fn smooth_mesh(mesh: &Mesh, s: &SmoothSettings) -> Result<(Mesh, String), String> {
    if !(0.0..=1.0).contains(&s.smoothness) {
        return Err("the smoothness goes from 0 to 1".into());
    }
    if mesh.is_empty() {
        return Err("the mesh is empty".into());
    }
    // Taubin's λ|μ pairs (pass-band k_PB ≈ 0.1: noise at the scale of the
    // triangles goes, the shape stays), up to 30 of them.
    let iterations = (s.smoothness * 30.0).round() as u32;
    if iterations == 0 {
        return Ok((mesh.clone(), "smoothness 0: unchanged".into()));
    }
    let topo = mesh.topology();
    let out = smooth_taubin(
        mesh,
        &topo,
        &SmoothOptions {
            iterations,
            pin_boundary: s.preserve_boundaries,
            feature_angle: sharp(s.preserve_sharp),
            ..SmoothOptions::default()
        },
    );
    let moved = mesh
        .positions
        .iter()
        .zip(&out.positions)
        .map(|(a, b)| {
            let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
            ((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) as f64).sqrt()
        })
        .fold(0.0, f64::max);
    Ok((
        out,
        format!("smoothed {iterations} steps, vertices moved up to {moved:.4} mm"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes;

    #[test]
    fn reduce_by_count_proportion_and_tolerance() {
        let m = shapes::sphere(10.0, 20);
        let n = m.triangle_count();
        let v = m.props().volume;
        let settings = |target| ReduceSettings {
            target,
            uniform: false,
            preserve_sharp: true,
            preserve_boundaries: true,
        };
        let (r, msg) = reduce_mesh(&m, &settings(ReduceTarget::FaceCount(1000))).unwrap();
        assert!(
            r.triangle_count() <= 1000 && r.triangle_count() > 900,
            "{msg}"
        );
        assert!(r.props().closed());
        assert!((r.props().volume - v).abs() < 0.02 * v);
        let (r, _) = reduce_mesh(&m, &settings(ReduceTarget::Proportion(0.25))).unwrap();
        assert!(r.triangle_count() <= n / 4 + 2);
        let (r, _) = reduce_mesh(&m, &settings(ReduceTarget::Tolerance(0.01))).unwrap();
        assert!(r.triangle_count() < n && r.triangle_count() > 100);
        // Uniform: even triangles near the count.
        let (r, _) = reduce_mesh(
            &m,
            &ReduceSettings {
                uniform: true,
                ..settings(ReduceTarget::FaceCount(1200))
            },
        )
        .unwrap();
        let c = r.triangle_count() as f64;
        assert!((c - 1200.0).abs() < 0.3 * 1200.0, "{c}");
        assert!(r.props().closed());
        for bad in [
            ReduceTarget::FaceCount(0),
            ReduceTarget::Proportion(0.0),
            ReduceTarget::Proportion(1.5),
            ReduceTarget::Tolerance(-1.0),
        ] {
            assert!(reduce_mesh(&m, &settings(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn remesh_density_and_length() {
        let m = shapes::sphere(10.0, 12);
        let topo = m.topology();
        let mean = mean_edge_length(&m, &topo);
        let s = |density, length| RemeshSettings {
            adaptive: false,
            density,
            length,
            preserve_sharp: true,
        };
        let (finer, _) = remesh_mesh(&m, &s(1.0, None)).unwrap();
        let (same, _) = remesh_mesh(&m, &s(0.5, None)).unwrap();
        assert!(finer.triangle_count() > 2 * same.triangle_count());
        let l = mean_edge_length(&same, &same.topology());
        assert!((l - mean).abs() < 0.25 * mean, "{l} vs {mean}");
        let (r, _) = remesh_mesh(&m, &s(0.5, Some(1.0))).unwrap();
        let l = mean_edge_length(&r, &r.topology());
        assert!((l - 1.0).abs() < 0.25, "{l}");
        assert!(r.props().closed());
        // On the input's facets: its volume, not the true sphere's.
        let v = m.props().volume;
        assert!((r.props().volume - v).abs() < 0.01 * v);
        let (a, _) = remesh_mesh(
            &m,
            &RemeshSettings {
                adaptive: true,
                ..s(0.5, Some(2.0))
            },
        )
        .unwrap();
        assert!(a.props().closed());
        assert!(remesh_mesh(&m, &s(2.0, None)).is_err());
        assert!(remesh_mesh(&m, &s(0.5, Some(0.0))).is_err());
        assert!(
            remesh_mesh(&m, &s(0.5, Some(1e-4))).is_err(),
            "too many triangles"
        );
    }

    #[test]
    fn smooth_removes_noise_and_zero_changes_nothing() {
        let noisy = shapes::blob(20.0, 40, 0.2);
        let clean = shapes::blob(20.0, 40, 0.0);
        // Distance from the clean surface (vertices also slide along the
        // surface, which does not count).
        let near = crate::Proximity::new(&clean);
        let rough = |m: &Mesh| {
            let pts: Vec<_> = (0..m.vertex_count() as u32).map(|i| m.point(i)).collect();
            crate::Deviation::of(&near.distances(&pts), 0.0).rms
        };
        let s = |smoothness| SmoothSettings {
            smoothness,
            preserve_sharp: true,
            preserve_boundaries: true,
        };
        let (same, _) = smooth_mesh(&noisy, &s(0.0)).unwrap();
        assert_eq!(same, noisy);
        // Smoothing keeps the shape: a clean mesh stays on itself.
        let (kept, _) = smooth_mesh(&clean, &s(1.0)).unwrap();
        assert!(rough(&kept) < 0.03, "{}", rough(&kept));
        let (smooth, msg) = smooth_mesh(&noisy, &s(0.5)).unwrap();
        let (a, b) = (rough(&smooth), rough(&noisy));
        // Taubin keeps low frequencies, so part of white noise stays.
        assert!(a < 0.75 * b, "{msg}: {a} vs {b}");
        let (more, _) = smooth_mesh(&noisy, &s(1.0)).unwrap();
        assert!(rough(&more) <= a + 1e-6);
        assert_eq!(smooth.triangles, noisy.triangles);
        assert!(smooth_mesh(&noisy, &s(-0.1)).is_err());
    }
}

//! Procedural meshes with known measurements: a sphere, a cylinder with
//! rounded edges and a noisy organic blob that looks like scan data.
//!
//! They are the test corpus of mesh to CAD (`docs/behaviour/mesh-to-cad.md`):
//! the kernel, command, MCP and UI tests and the timing tests build them at
//! any size instead of reading files from outside the repository. Every
//! shape is closed, consistently oriented (counter-clockwise seen from
//! outside) and deterministic.

use crate::Mesh;
use cad_math::Vec3;
use std::f64::consts::PI;

/// A cube with every face split into `n` x `n` squares (two triangles
/// each), pushed onto a sphere of radius `r` centred at the origin: 12 n²
/// triangles of regular valence.
pub fn sphere(r: f64, n: u32) -> Mesh {
    cube_grid(n.max(1), |d| d * r)
}

/// A cylinder of radius `r` and height `h` standing on the XY plane with
/// both rims rounded by `fillet` (clamped below `r` and `h / 2`):
/// `segments` around, the rounds split into `segments / 8` steps, the side
/// and the caps into steps about as long as the segments.
pub fn filleted_cylinder(r: f64, h: f64, fillet: f64, segments: u32) -> Mesh {
    let f = fillet.clamp(0.0, (r.min(h / 2.0)) * 0.999);
    let segments = segments.max(8);
    let step = 2.0 * PI * r / segments as f64;
    // No round: the caps meet the side at the rims.
    let arc = if f > 0.0 { (segments / 8).max(2) } else { 0 };
    let steps = |len: f64| ((len / step).round() as u32).max(1);
    // Profile from the bottom centre to the top centre, (radius, height).
    let mut profile: Vec<(f64, f64)> = Vec::new();
    let cap = steps(r - f);
    for k in 0..cap {
        profile.push(((r - f) * k as f64 / cap as f64, 0.0));
    }
    for k in 0..arc {
        let a = -PI / 2.0 + PI / 2.0 * k as f64 / arc as f64;
        profile.push((r - f + f * a.cos(), f + f * a.sin()));
    }
    let side = steps(h - 2.0 * f);
    for k in 0..side {
        profile.push((r, f + (h - 2.0 * f) * k as f64 / side as f64));
    }
    for k in 0..arc {
        let a = PI / 2.0 * k as f64 / arc as f64;
        profile.push((r - f + f * a.cos(), h - f + f * a.sin()));
    }
    for k in 0..=cap {
        profile.push(((r - f) * (1.0 - k as f64 / cap as f64), h));
    }
    revolve_profile(&profile, segments)
}

/// Volume of [`filleted_cylinder`]'s exact shape (Pappus: the cylinder less
/// the two revolved corner spandrels).
pub fn filleted_cylinder_volume(r: f64, h: f64, fillet: f64) -> f64 {
    let f = fillet.clamp(0.0, (r.min(h / 2.0)) * 0.999);
    // The spandrel between a square corner and its round: area and the
    // distance of its centroid from the corner along each side.
    let area = f * f * (1.0 - PI / 4.0);
    let c = f * (10.0 - 3.0 * PI) / (12.0 - 3.0 * PI);
    PI * r * r * h - 2.0 * 2.0 * PI * (r - c) * area
}

/// An organic, egg-like blob of about radius `r` with smooth bumps and, if
/// `noise` > 0, scanner noise: every vertex moved along the radius by up to
/// `noise` mm either way (a fixed pseudo-random sequence). 12 n² triangles;
/// `n = 92` gives about 100 000.
pub fn blob(r: f64, n: u32, noise: f64) -> Mesh {
    let mut m = cube_grid(n.max(1), |d| {
        let bump = 1.0
            + 0.16 * (3.0 * d.x + 0.4).sin() * (2.0 * d.y).cos()
            + 0.10 * (4.0 * d.z + 1.1 * d.x).sin()
            + 0.06 * (5.0 * d.y - 2.0 * d.z).cos();
        // Longer along X, flatter along Z: an ocarina-like body.
        let p = d * (r * bump);
        Vec3::new(p.x * 1.4, p.y, p.z * 0.8)
    });
    if noise > 0.0 {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        for p in &mut m.positions {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let x = ((seed >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0;
            let v = Vec3::new(p[0] as f64, p[1] as f64, p[2] as f64);
            let q = v + v.normalize_or_zero() * (x * noise);
            *p = [q.x as f32, q.y as f32, q.z as f32];
        }
    }
    m
}

/// A cube split into `n` x `n` squares per side, each point mapped by
/// `place` from its unit direction.
fn cube_grid(n: u32, place: impl Fn(Vec3) -> Vec3) -> Mesh {
    let faces: [([f64; 3], [f64; 3], [f64; 3]); 6] = [
        ([-1.0, -1.0, -1.0], [0.0, 2.0, 0.0], [2.0, 0.0, 0.0]),
        ([-1.0, -1.0, 1.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]),
        ([-1.0, -1.0, -1.0], [2.0, 0.0, 0.0], [0.0, 0.0, 2.0]),
        ([-1.0, 1.0, -1.0], [0.0, 0.0, 2.0], [2.0, 0.0, 0.0]),
        ([-1.0, -1.0, -1.0], [0.0, 0.0, 2.0], [0.0, 2.0, 0.0]),
        ([1.0, -1.0, -1.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]),
    ];
    let mut soup = Vec::with_capacity((36 * n * n) as usize);
    for (o, u, v) in faces {
        let at = |i: u32, j: u32| {
            let (s, t) = (i as f64 / n as f64, j as f64 / n as f64);
            let p = Vec3::new(
                o[0] + u[0] * s + v[0] * t,
                o[1] + u[1] * s + v[1] * t,
                o[2] + u[2] * s + v[2] * t,
            );
            place(p.normalize()).to_array().map(|x| x as f32)
        };
        for j in 0..n {
            for i in 0..n {
                let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
                soup.extend([a, b, c, a, c, d]);
            }
        }
    }
    Mesh::from_soup(&soup)
}

/// A closed surface of revolution about Z: `profile` runs from a point on
/// the axis to another one, `segments` around.
fn revolve_profile(profile: &[(f64, f64)], segments: u32) -> Mesh {
    let rings = profile.len() - 2;
    let mut p = vec![[0.0, 0.0, profile[0].1 as f32]];
    for &(rho, z) in &profile[1..profile.len() - 1] {
        for i in 0..segments {
            let a = 2.0 * PI * i as f64 / segments as f64;
            p.push([(rho * a.cos()) as f32, (rho * a.sin()) as f32, z as f32]);
        }
    }
    let top = p.len() as u32;
    p.push([0.0, 0.0, profile[profile.len() - 1].1 as f32]);
    let id = |i: u32, j: usize| 1 + j as u32 * segments + i % segments;
    let mut t = Vec::new();
    for i in 0..segments {
        t.push([0, id(i + 1, 0), id(i, 0)]);
        t.push([id(i, rings - 1), id(i + 1, rings - 1), top]);
    }
    for j in 0..rings - 1 {
        for i in 0..segments {
            t.push([id(i, j), id(i + 1, j), id(i + 1, j + 1)]);
            t.push([id(i, j), id(i + 1, j + 1), id(i, j + 1)]);
        }
    }
    Mesh::new(p, t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shapes_are_closed_and_measure_right() {
        let s = sphere(10.0, 24);
        assert_eq!(s.triangle_count(), 12 * 24 * 24);
        let p = s.props();
        assert!(p.closed(), "{p:?}");
        let exact = 4.0 / 3.0 * PI * 1000.0;
        assert!((p.volume - exact).abs() < 5e-3 * exact, "{}", p.volume);

        let c = filleted_cylinder(10.0, 30.0, 3.0, 96);
        let p = c.props();
        assert!(p.closed(), "{p:?}");
        let exact = filleted_cylinder_volume(10.0, 30.0, 3.0);
        assert!(
            (p.volume - exact).abs() < 2e-3 * exact,
            "{} vs {exact}",
            p.volume
        );
        // Without a round it is the plain cylinder.
        assert!((filleted_cylinder_volume(10.0, 30.0, 0.0) - PI * 3000.0).abs() < 1e-9);

        let b = blob(20.0, 40, 0.02);
        assert_eq!(b.triangle_count(), 12 * 40 * 40);
        let p = b.props();
        assert!(p.closed() && p.volume > 0.0, "{p:?}");
        assert_eq!(b.topology().inconsistent_edge_count(), 0);
        // Deterministic.
        assert_eq!(b, blob(20.0, 40, 0.02));
    }
}

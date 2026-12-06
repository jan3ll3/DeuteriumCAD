//! Distances between points and a triangle surface: the deviation of a
//! fitted body from the mesh it was fitted to
//! (`docs/behaviour/mesh-to-cad.md` §2.3) and the colour map that
//! shows it.
//!
//! [`Proximity`] holds a bounding volume hierarchy over the triangles;
//! [`Proximity::distances`] measures many points in parallel (each point on
//! its own, so the result does not depend on the thread count) with a sign
//! (positive outside, along the nearest triangle's normal) and
//! [`Deviation::of`] sums them up.

use crate::Mesh;
use crate::bvh::{Bvh, closest_on_triangle};
use cad_math::Vec3;
use rayon::prelude::*;

/// Closest-point queries against a set of triangles.
#[derive(Clone, Debug, Default)]
pub struct Proximity {
    tri: Vec<[Vec3; 3]>,
    normal: Vec<Vec3>,
    bvh: Bvh,
}

/// The point of the surface nearest to a query point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Closest {
    /// The nearest point.
    pub point: Vec3,
    /// Its triangle.
    pub triangle: u32,
    /// Distance, positive on the side the triangle faces, negative behind
    /// it.
    pub signed: f64,
}

impl Proximity {
    /// Queries against the triangles of `mesh`.
    pub fn new(mesh: &Mesh) -> Self {
        let tri: Vec<[Vec3; 3]> = (0..mesh.triangle_count())
            .into_par_iter()
            .map(|t| mesh.corners(t))
            .collect();
        Self::from_corners(tri)
    }

    /// Queries against triangles given by `positions` and index triples.
    pub fn from_triangles(positions: &[Vec3], triangles: &[[u32; 3]]) -> Self {
        let tri = triangles
            .par_iter()
            .map(|t| t.map(|i| positions[i as usize]))
            .collect();
        Self::from_corners(tri)
    }

    fn from_corners(tri: Vec<[Vec3; 3]>) -> Self {
        let normal = tri
            .par_iter()
            .map(|[a, b, c]| (*b - *a).cross(*c - *a).normalize_or_zero())
            .collect();
        let boxes: Vec<_> = tri
            .iter()
            .map(|t| (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2])))
            .collect();
        Self {
            bvh: Bvh::new(&boxes),
            tri,
            normal,
        }
    }

    /// No triangles?
    pub fn is_empty(&self) -> bool {
        self.tri.is_empty()
    }

    /// The nearest point of the surface to `p` (`None` without triangles).
    pub fn closest(&self, p: Vec3) -> Option<Closest> {
        let (t, d2, q) = self.bvh.closest(p, |i| {
            let [a, b, c] = self.tri[i as usize];
            let (q, _) = closest_on_triangle(p, a, b, c);
            ((q - p).length_squared(), q)
        })?;
        let d = d2.sqrt();
        let side = (p - q).dot(self.normal[t as usize]);
        Some(Closest {
            point: q,
            triangle: t,
            signed: if side < 0.0 { -d } else { d },
        })
    }

    /// Signed distances of `points` (in parallel; infinite without
    /// triangles).
    pub fn distances(&self, points: &[Vec3]) -> Vec<f64> {
        points
            .par_iter()
            .map(|&p| self.closest(p).map_or(f64::INFINITY, |c| c.signed))
            .collect()
    }
}

/// How far points are from a surface.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Deviation {
    /// Largest distance.
    pub max: f64,
    /// Mean distance.
    pub mean: f64,
    /// Root mean square distance.
    pub rms: f64,
    /// Share of the points within the tolerance (0 to 1).
    pub within: f64,
    /// The tolerance.
    pub tolerance: f64,
    /// Points measured.
    pub points: usize,
}

impl Deviation {
    /// Statistics of distances (their absolute values; infinite ones
    /// count as outside the tolerance and are left out of the sums).
    pub fn of(distances: &[f64], tolerance: f64) -> Self {
        let finite: Vec<f64> = distances
            .iter()
            .filter(|d| d.is_finite())
            .map(|d| d.abs())
            .collect();
        let n = distances.len();
        if finite.is_empty() {
            return Self {
                tolerance,
                points: n,
                max: if n > 0 { f64::INFINITY } else { 0.0 },
                ..Default::default()
            };
        }
        let m = finite.len() as f64;
        Self {
            max: finite.iter().copied().fold(0.0, f64::max),
            mean: finite.iter().sum::<f64>() / m,
            rms: (finite.iter().map(|d| d * d).sum::<f64>() / m).sqrt(),
            within: finite.iter().filter(|&&d| d <= tolerance).count() as f64 / n as f64,
            tolerance,
            points: n,
        }
    }
}

impl std::fmt::Display for Deviation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "deviation max {:.4} mm, mean {:.4} mm, RMS {:.4} mm, {:.1} % within {:.4} mm",
            self.max,
            self.mean,
            self.rms,
            self.within * 100.0,
            self.tolerance
        )
    }
}

/// Colour of a deviation of `d` at tolerance `tol`: green within it, then
/// yellow to red for points outside the surface (positive) and cyan to
/// blue for points inside, saturated at three tolerances.
pub fn deviation_color(d: f64, tol: f64) -> [f32; 3] {
    let tol = tol.max(1e-12);
    if !d.is_finite() {
        return [0.55, 0.55, 0.55];
    }
    let a = d.abs();
    if a <= tol {
        return [0.2, 0.78, 0.32];
    }
    let t = ((a - tol) / (2.0 * tol)).clamp(0.0, 1.0) as f32;
    if d > 0.0 {
        // Yellow to red.
        [0.95, 0.88 - 0.66 * t, 0.2]
    } else {
        // Cyan to blue.
        [0.2 - 0.05 * t, 0.75 - 0.4 * t, 0.92]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes;

    #[test]
    fn distances_to_a_sphere_have_signs() {
        let m = shapes::sphere(10.0, 16);
        let px = Proximity::new(&m);
        let d = px.distances(&[Vec3::new(12.0, 0.0, 0.0), Vec3::new(0.0, 7.0, 0.0)]);
        assert!((d[0] - 2.0).abs() < 0.05, "{d:?}");
        assert!((d[1] + 3.0).abs() < 0.05, "{d:?}");
        // The mesh's own vertices are on it.
        let own: Vec<Vec3> = (0..m.vertex_count() as u32).map(|i| m.point(i)).collect();
        let s = Deviation::of(&px.distances(&own), 1e-6);
        assert_eq!(s.within, 1.0);
        assert!(s.max < 1e-9);
        assert_eq!(s.points, own.len());
    }

    #[test]
    fn statistics_and_colours() {
        let s = Deviation::of(&[0.0, -0.1, 0.3, f64::INFINITY], 0.1);
        assert!((s.max - 0.3).abs() < 1e-12);
        assert!((s.mean - 0.4 / 3.0).abs() < 1e-12);
        assert_eq!(s.within, 0.5);
        assert_eq!(Deviation::of(&[], 0.1).max, 0.0);
        assert_eq!(deviation_color(0.05, 0.1), [0.2, 0.78, 0.32]);
        assert!(deviation_color(0.3, 0.1)[0] > 0.9);
        assert!(deviation_color(-0.3, 0.1)[2] > 0.9);
        assert!(Proximity::default().closest(Vec3::ZERO).is_none());
    }
}

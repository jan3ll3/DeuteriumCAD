//! Rays and ray queries.

use crate::{Point3, Vec3};
use serde::{Deserialize, Serialize};

/// A half-line `origin + t·dir`, `t ≥ 0`, with unit direction.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ray3 {
    /// Start point.
    pub origin: Point3,
    /// Unit direction.
    pub dir: Vec3,
}

/// Result of a ray/triangle hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TriHit {
    /// Ray parameter.
    pub t: f64,
    /// Barycentric coordinate of vertex `b`.
    pub u: f64,
    /// Barycentric coordinate of vertex `c`.
    pub v: f64,
}

impl Ray3 {
    /// Creates a ray; the direction is normalised.
    pub fn new(origin: Point3, dir: Vec3) -> Self {
        Self {
            origin,
            dir: dir.normalize(),
        }
    }

    /// Point at parameter `t`.
    #[inline]
    pub fn at(&self, t: f64) -> Point3 {
        self.origin + self.dir * t
    }

    /// Parameter of the point on the ray's line closest to `p`.
    #[inline]
    pub fn closest_param(&self, p: Point3) -> f64 {
        (p - self.origin).dot(self.dir)
    }

    /// Distance from `p` to the ray's line.
    #[inline]
    pub fn distance_to_point(&self, p: Point3) -> f64 {
        (p - self.at(self.closest_param(p))).length()
    }

    /// Möller–Trumbore ray/triangle intersection. Hits on edges are
    /// accepted (with a small epsilon); back faces are accepted too.
    pub fn intersect_triangle(&self, a: Point3, b: Point3, c: Point3) -> Option<TriHit> {
        let e1 = b - a;
        let e2 = c - a;
        let p = self.dir.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-300 {
            return None;
        }
        let inv = 1.0 / det;
        let s = self.origin - a;
        let u = s.dot(p) * inv;
        const EPS: f64 = 1e-9;
        if !(-EPS..=1.0 + EPS).contains(&u) {
            return None;
        }
        let q = s.cross(e1);
        let v = self.dir.dot(q) * inv;
        if v < -EPS || u + v > 1.0 + EPS {
            return None;
        }
        let t = e2.dot(q) * inv;
        if t < 0.0 {
            return None;
        }
        Some(TriHit { t, u, v })
    }

    /// Closest points between the ray's line and a segment `p0p1`.
    /// Returns `(t_ray, s_segment ∈ [0,1], distance)`.
    pub fn closest_to_segment(&self, p0: Point3, p1: Point3) -> (f64, f64, f64) {
        let d1 = self.dir;
        let d2 = p1 - p0;
        let r = self.origin - p0;
        let a = d1.dot(d1);
        let b = d1.dot(d2);
        let c = d2.dot(d2);
        let d = d1.dot(r);
        let e = d2.dot(r);
        let denom = a * c - b * b;
        let (mut t, mut s);
        if denom.abs() < 1e-14 * a * c.max(1e-300) || c == 0.0 {
            s = 0.0;
            t = -d / a;
        } else {
            s = (a * e - b * d) / denom;
            s = s.clamp(0.0, 1.0);
            t = (b * s - d) / a;
        }
        if t < 0.0 {
            t = 0.0;
            s = if c == 0.0 {
                0.0
            } else {
                (e / c).clamp(0.0, 1.0)
            };
        }
        let dist = (self.at(t) - (p0 + d2 * s)).length();
        (t, s, dist)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangle_hit() {
        let r = Ray3::new(Vec3::new(0.25, 0.25, 5.0), -Vec3::Z);
        let h = r.intersect_triangle(Vec3::ZERO, Vec3::X, Vec3::Y).unwrap();
        assert!((h.t - 5.0).abs() < 1e-12);
        assert!((h.u - 0.25).abs() < 1e-12 && (h.v - 0.25).abs() < 1e-12);
        let miss = Ray3::new(Vec3::new(2.0, 2.0, 5.0), -Vec3::Z);
        assert!(
            miss.intersect_triangle(Vec3::ZERO, Vec3::X, Vec3::Y)
                .is_none()
        );
    }

    #[test]
    fn segment_distance() {
        let r = Ray3::new(Vec3::ZERO, Vec3::X);
        let (t, s, d) = r.closest_to_segment(Vec3::new(2.0, 1.0, 0.0), Vec3::new(2.0, 3.0, 0.0));
        assert!((t - 2.0).abs() < 1e-12);
        assert!(s.abs() < 1e-12);
        assert!((d - 1.0).abs() < 1e-12);
    }
}

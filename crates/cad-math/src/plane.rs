//! Infinite planes.

use crate::{Frame, Point3, Ray3, Tolerance, Vec3};
use serde::{Deserialize, Serialize};

/// An oriented infinite plane given by a point and a unit normal.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plane {
    /// A point on the plane.
    pub origin: Point3,
    /// Unit normal.
    pub normal: Vec3,
}

impl Plane {
    /// The XY plane with +Z normal.
    pub const XY: Plane = Plane {
        origin: Vec3::ZERO,
        normal: Vec3::Z,
    };
    /// The YZ plane with +X normal.
    pub const YZ: Plane = Plane {
        origin: Vec3::ZERO,
        normal: Vec3::X,
    };
    /// The ZX plane with +Y normal.
    pub const ZX: Plane = Plane {
        origin: Vec3::ZERO,
        normal: Vec3::Y,
    };

    /// Creates a plane; the normal is normalised.
    pub fn new(origin: Point3, normal: Vec3) -> Self {
        Self {
            origin,
            normal: normal.normalize(),
        }
    }

    /// Creates the plane through three points, or `None` when they are
    /// collinear.
    pub fn from_points(a: Point3, b: Point3, c: Point3, tol: &Tolerance) -> Option<Self> {
        let n = (b - a).cross(c - a);
        let len = n.length();
        if len <= tol.linear * tol.linear {
            return None;
        }
        Some(Self {
            origin: a,
            normal: n / len,
        })
    }

    /// Best-fit plane through a set of points (Newell's method for the
    /// normal, centroid for the origin). Returns `None` for fewer than three
    /// points or a degenerate (collinear) set.
    pub fn fit(points: &[Point3], tol: &Tolerance) -> Option<Self> {
        if points.len() < 3 {
            return None;
        }
        let n = points.len();
        let mut normal = Vec3::ZERO;
        let mut centroid = Vec3::ZERO;
        for i in 0..n {
            let p = points[i];
            let q = points[(i + 1) % n];
            normal.x += (p.y - q.y) * (p.z + q.z);
            normal.y += (p.z - q.z) * (p.x + q.x);
            normal.z += (p.x - q.x) * (p.y + q.y);
            centroid += p;
        }
        let len = normal.length();
        if len <= tol.linear * tol.linear {
            return None;
        }
        Some(Self {
            origin: centroid / n as f64,
            normal: normal / len,
        })
    }

    /// Signed distance from the plane (positive on the normal side).
    #[inline]
    pub fn signed_distance(&self, p: Point3) -> f64 {
        self.normal.dot(p - self.origin)
    }

    /// Orthogonal projection of a point onto the plane.
    #[inline]
    pub fn project(&self, p: Point3) -> Point3 {
        p - self.normal * self.signed_distance(p)
    }

    /// Does the plane contain the point?
    #[inline]
    pub fn contains(&self, p: Point3, tol: &Tolerance) -> bool {
        self.signed_distance(p).abs() <= tol.linear
    }

    /// The plane with the opposite normal.
    #[inline]
    pub fn flipped(&self) -> Plane {
        Plane {
            origin: self.origin,
            normal: -self.normal,
        }
    }

    /// Plane offset along its normal.
    #[inline]
    pub fn offset(&self, d: f64) -> Plane {
        Plane {
            origin: self.origin + self.normal * d,
            normal: self.normal,
        }
    }

    /// Parameter `t` where the line `p + t·d` meets the plane, or `None` when
    /// the line is parallel to it.
    pub fn intersect_line(&self, p: Point3, d: Vec3, tol: &Tolerance) -> Option<f64> {
        let denom = self.normal.dot(d);
        if denom.abs() <= tol.angular * d.length().max(1.0) {
            return None;
        }
        Some(-self.signed_distance(p) / denom)
    }

    /// Ray parameter of the hit, if the ray meets the plane going forward.
    pub fn intersect_ray(&self, ray: &Ray3, tol: &Tolerance) -> Option<f64> {
        self.intersect_line(ray.origin, ray.dir, tol)
            .filter(|t| *t >= 0.0)
    }

    /// Line of intersection with another plane as `(point, unit direction)`,
    /// or `None` when the planes are parallel.
    pub fn intersect_plane(&self, other: &Plane, tol: &Tolerance) -> Option<(Point3, Vec3)> {
        let dir = self.normal.cross(other.normal);
        let len = dir.length();
        if len <= tol.angular {
            return None;
        }
        let dir = dir / len;
        // Solve for a point on both planes closest to self.origin:
        // p = o1 + a*n1 + b*n2  with n1·(p-o1)=0, n2·(p-o2)=0.
        let n1 = self.normal;
        let n2 = other.normal;
        let d2 = n2.dot(other.origin - self.origin);
        let n1n2 = n1.dot(n2);
        let det = 1.0 - n1n2 * n1n2;
        // det = |n1 × n2|^2 = len^2 > 0 here
        let a = (-d2 * n1n2) / det;
        let b = d2 / det;
        let p = self.origin + n1 * a + n2 * b;
        Some((p, dir))
    }

    /// Are the two planes the same plane (ignoring orientation)?
    pub fn is_coplanar(&self, other: &Plane, tol: &Tolerance) -> bool {
        tol.dir_parallel(self.normal, other.normal)
            && self.signed_distance(other.origin).abs() <= tol.linear
    }

    /// Are the two planes the same plane with the same orientation?
    pub fn is_same_oriented(&self, other: &Plane, tol: &Tolerance) -> bool {
        tol.dir_eq(self.normal, other.normal)
            && self.signed_distance(other.origin).abs() <= tol.linear
    }

    /// A right-handed frame lying in the plane with `z` along the normal.
    pub fn frame(&self) -> Frame {
        Frame::from_normal(self.origin, self.normal)
    }

    /// Mirror a point through the plane.
    pub fn mirror_point(&self, p: Point3) -> Point3 {
        p - self.normal * (2.0 * self.signed_distance(p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use approx::assert_abs_diff_eq;

    #[test]
    fn distances_and_projection() {
        let p = Plane::new(Vec3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 0.0, 5.0));
        assert_abs_diff_eq!(p.signed_distance(Vec3::new(1.0, 1.0, 5.0)), 3.0);
        assert_eq!(
            p.project(Vec3::new(1.0, 1.0, 5.0)),
            Vec3::new(1.0, 1.0, 2.0)
        );
        assert_eq!(
            p.mirror_point(Vec3::new(1.0, 1.0, 5.0)),
            Vec3::new(1.0, 1.0, -1.0)
        );
    }

    #[test]
    fn plane_plane() {
        let tol = Tolerance::default();
        let a = Plane::XY;
        let b = Plane::new(Vec3::new(3.0, 0.0, 0.0), Vec3::X);
        let (p, d) = a.intersect_plane(&b, &tol).unwrap();
        assert!(a.contains(p, &tol) && b.contains(p, &tol));
        assert!(tol.dir_parallel(d, Vec3::Y));
        assert!(a.intersect_plane(&a.offset(1.0), &tol).is_none());
        assert!(a.is_coplanar(&a.flipped(), &tol));
        assert!(!a.is_same_oriented(&a.flipped(), &tol));
    }

    #[test]
    fn fit_plane() {
        let tol = Tolerance::default();
        let pts = [
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(0.0, 1.0, 1.0),
        ];
        let p = Plane::fit(&pts, &tol).unwrap();
        assert!(tol.dir_eq(p.normal, Vec3::Z));
        assert_abs_diff_eq!(p.origin.z, 1.0);
        assert!(Plane::fit(&pts[..2], &tol).is_none());
    }
}

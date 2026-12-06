//! Axis-aligned bounding boxes.

use crate::{Point2, Point3, Ray3, Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// 3D axis-aligned bounding box. An empty box has `min > max`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aabb3 {
    /// Minimum corner.
    pub min: Point3,
    /// Maximum corner.
    pub max: Point3,
}

impl Default for Aabb3 {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Aabb3 {
    /// The empty box.
    pub const EMPTY: Aabb3 = Aabb3 {
        min: Vec3::splat(f64::INFINITY),
        max: Vec3::splat(f64::NEG_INFINITY),
    };

    /// Box from two corners (ordered component-wise).
    pub fn new(a: Point3, b: Point3) -> Self {
        Self {
            min: a.min(b),
            max: a.max(b),
        }
    }

    /// Box containing all points.
    pub fn from_points(points: impl IntoIterator<Item = Point3>) -> Self {
        let mut b = Self::EMPTY;
        for p in points {
            b.add_point(p);
        }
        b
    }

    /// Box centred at `c` with half extents `h`.
    pub fn from_center_half(c: Point3, h: Vec3) -> Self {
        Self {
            min: c - h,
            max: c + h,
        }
    }

    /// Is the box empty?
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.min.x > self.max.x || self.min.y > self.max.y || self.min.z > self.max.z
    }

    /// Grows the box to contain the point.
    #[inline]
    pub fn add_point(&mut self, p: Point3) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }

    /// Grows the box to contain another box.
    #[inline]
    pub fn add_box(&mut self, b: &Aabb3) {
        self.min = self.min.min(b.min);
        self.max = self.max.max(b.max);
    }

    /// Union of two boxes.
    #[inline]
    pub fn union(&self, b: &Aabb3) -> Aabb3 {
        Aabb3 {
            min: self.min.min(b.min),
            max: self.max.max(b.max),
        }
    }

    /// Intersection, or `None` if the boxes do not overlap.
    pub fn intersection(&self, b: &Aabb3) -> Option<Aabb3> {
        let r = Aabb3 {
            min: self.min.max(b.min),
            max: self.max.min(b.max),
        };
        if r.is_empty() { None } else { Some(r) }
    }

    /// Box expanded by `d` on all sides.
    #[inline]
    pub fn expanded(&self, d: f64) -> Aabb3 {
        Aabb3 {
            min: self.min - Vec3::splat(d),
            max: self.max + Vec3::splat(d),
        }
    }

    /// Centre of the box.
    #[inline]
    pub fn center(&self) -> Point3 {
        0.5 * (self.min + self.max)
    }

    /// Size along each axis.
    #[inline]
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    /// Length of the diagonal (0 for an empty box).
    #[inline]
    pub fn diagonal(&self) -> f64 {
        if self.is_empty() {
            0.0
        } else {
            self.size().length()
        }
    }

    /// Does the box contain the point (with tolerance)?
    #[inline]
    pub fn contains(&self, p: Point3, tol: f64) -> bool {
        p.x >= self.min.x - tol
            && p.y >= self.min.y - tol
            && p.z >= self.min.z - tol
            && p.x <= self.max.x + tol
            && p.y <= self.max.y + tol
            && p.z <= self.max.z + tol
    }

    /// Do the boxes overlap (with tolerance)?
    #[inline]
    pub fn intersects(&self, b: &Aabb3, tol: f64) -> bool {
        self.min.x <= b.max.x + tol
            && self.max.x >= b.min.x - tol
            && self.min.y <= b.max.y + tol
            && self.max.y >= b.min.y - tol
            && self.min.z <= b.max.z + tol
            && self.max.z >= b.min.z - tol
    }

    /// Ray/box slab test. Returns the entry and exit parameters.
    pub fn intersect_ray(&self, ray: &Ray3) -> Option<(f64, f64)> {
        let mut tmin = f64::NEG_INFINITY;
        let mut tmax = f64::INFINITY;
        for i in 0..3 {
            let o = ray.origin[i];
            let d = ray.dir[i];
            if d.abs() < 1e-300 {
                if o < self.min[i] || o > self.max[i] {
                    return None;
                }
            } else {
                let inv = 1.0 / d;
                let mut t0 = (self.min[i] - o) * inv;
                let mut t1 = (self.max[i] - o) * inv;
                if t0 > t1 {
                    std::mem::swap(&mut t0, &mut t1);
                }
                tmin = tmin.max(t0);
                tmax = tmax.min(t1);
                if tmin > tmax {
                    return None;
                }
            }
        }
        if tmax < 0.0 {
            None
        } else {
            Some((tmin.max(0.0), tmax))
        }
    }

    /// The eight corners.
    pub fn corners(&self) -> [Point3; 8] {
        let (a, b) = (self.min, self.max);
        [
            Vec3::new(a.x, a.y, a.z),
            Vec3::new(b.x, a.y, a.z),
            Vec3::new(b.x, b.y, a.z),
            Vec3::new(a.x, b.y, a.z),
            Vec3::new(a.x, a.y, b.z),
            Vec3::new(b.x, a.y, b.z),
            Vec3::new(b.x, b.y, b.z),
            Vec3::new(a.x, b.y, b.z),
        ]
    }

    /// Surface area (0 for an empty box).
    pub fn surface_area(&self) -> f64 {
        if self.is_empty() {
            return 0.0;
        }
        let s = self.size();
        2.0 * (s.x * s.y + s.y * s.z + s.z * s.x)
    }

    /// Index of the longest axis.
    pub fn longest_axis(&self) -> usize {
        let s = self.size();
        if s.x >= s.y && s.x >= s.z {
            0
        } else if s.y >= s.z {
            1
        } else {
            2
        }
    }
}

/// 2D axis-aligned bounding box.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aabb2 {
    /// Minimum corner.
    pub min: Point2,
    /// Maximum corner.
    pub max: Point2,
}

impl Default for Aabb2 {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Aabb2 {
    /// The empty box.
    pub const EMPTY: Aabb2 = Aabb2 {
        min: Vec2::splat(f64::INFINITY),
        max: Vec2::splat(f64::NEG_INFINITY),
    };

    /// Box from two corners.
    pub fn new(a: Point2, b: Point2) -> Self {
        Self {
            min: a.min(b),
            max: a.max(b),
        }
    }

    /// Box containing all points.
    pub fn from_points(points: impl IntoIterator<Item = Point2>) -> Self {
        let mut b = Self::EMPTY;
        for p in points {
            b.add_point(p);
        }
        b
    }

    /// Is the box empty?
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.min.x > self.max.x || self.min.y > self.max.y
    }

    /// Grows the box to contain the point.
    #[inline]
    pub fn add_point(&mut self, p: Point2) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }

    /// Grows the box to contain another box.
    #[inline]
    pub fn add_box(&mut self, b: &Aabb2) {
        self.min = self.min.min(b.min);
        self.max = self.max.max(b.max);
    }

    /// Box expanded by `d` on all sides.
    #[inline]
    pub fn expanded(&self, d: f64) -> Aabb2 {
        Aabb2 {
            min: self.min - Vec2::splat(d),
            max: self.max + Vec2::splat(d),
        }
    }

    /// Centre.
    #[inline]
    pub fn center(&self) -> Point2 {
        0.5 * (self.min + self.max)
    }

    /// Size.
    #[inline]
    pub fn size(&self) -> Vec2 {
        self.max - self.min
    }

    /// Diagonal length (0 when empty).
    #[inline]
    pub fn diagonal(&self) -> f64 {
        if self.is_empty() {
            0.0
        } else {
            self.size().length()
        }
    }

    /// Does the box contain the point?
    #[inline]
    pub fn contains(&self, p: Point2, tol: f64) -> bool {
        p.x >= self.min.x - tol
            && p.y >= self.min.y - tol
            && p.x <= self.max.x + tol
            && p.y <= self.max.y + tol
    }

    /// Do the boxes overlap?
    #[inline]
    pub fn intersects(&self, b: &Aabb2, tol: f64) -> bool {
        self.min.x <= b.max.x + tol
            && self.max.x >= b.min.x - tol
            && self.min.y <= b.max.y + tol
            && self.max.y >= b.min.y - tol
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes() {
        let b = Aabb3::from_points([Vec3::new(1.0, 2.0, 3.0), Vec3::new(-1.0, 0.0, 5.0)]);
        assert_eq!(b.min, Vec3::new(-1.0, 0.0, 3.0));
        assert_eq!(b.max, Vec3::new(1.0, 2.0, 5.0));
        assert!(b.contains(Vec3::new(0.0, 1.0, 4.0), 0.0));
        assert!(!b.contains(Vec3::new(0.0, 1.0, 6.0), 0.0));
        assert!(Aabb3::EMPTY.is_empty());
        assert_eq!(Aabb3::EMPTY.diagonal(), 0.0);
        let ray = Ray3::new(Vec3::new(0.0, 1.0, -10.0), Vec3::Z);
        let (t0, t1) = b.intersect_ray(&ray).unwrap();
        assert_eq!((t0, t1), (13.0, 15.0));
        assert!(
            b.intersect_ray(&Ray3::new(Vec3::new(5.0, 1.0, -10.0), Vec3::Z))
                .is_none()
        );
        assert_eq!(b.longest_axis(), 0);
    }
}

//! Triangle utilities.

use crate::{Point3, Vec3};

/// Unnormalised normal (`(b-a) × (c-a)`), whose length is twice the area.
#[inline]
pub fn tri_normal_raw(a: Point3, b: Point3, c: Point3) -> Vec3 {
    (b - a).cross(c - a)
}

/// Unit normal, or zero for a degenerate triangle.
#[inline]
pub fn tri_normal(a: Point3, b: Point3, c: Point3) -> Vec3 {
    tri_normal_raw(a, b, c).normalize_or_zero()
}

/// Area of the triangle.
#[inline]
pub fn tri_area(a: Point3, b: Point3, c: Point3) -> f64 {
    0.5 * tri_normal_raw(a, b, c).length()
}

/// Signed volume of the tetrahedron `(origin, a, b, c)` — summing over a
/// closed, outward-oriented triangle mesh yields the enclosed volume.
#[inline]
pub fn tet_volume(a: Point3, b: Point3, c: Point3) -> f64 {
    a.dot(b.cross(c)) / 6.0
}

/// Closest point on triangle `abc` to `p` (Ericson, Real-Time Collision
/// Detection).
pub fn closest_point_on_triangle(p: Point3, a: Point3, b: Point3, c: Point3) -> Point3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closest() {
        let (a, b, c) = (Vec3::ZERO, Vec3::X, Vec3::Y);
        let q = closest_point_on_triangle(Vec3::new(0.25, 0.25, 3.0), a, b, c);
        assert!((q - Vec3::new(0.25, 0.25, 0.0)).length() < 1e-12);
        let q = closest_point_on_triangle(Vec3::new(2.0, 2.0, 0.0), a, b, c);
        assert!((q - Vec3::new(0.5, 0.5, 0.0)).length() < 1e-12);
        let q = closest_point_on_triangle(Vec3::new(-1.0, -1.0, 0.0), a, b, c);
        assert_eq!(q, a);
        assert!((tri_area(a, b, c) - 0.5).abs() < 1e-15);
    }
}

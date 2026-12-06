//! Exact geometric predicates (adaptive precision, via the `robust` crate).

use crate::{Point2, Point3};
use std::cmp::Ordering;

#[inline]
fn c2(p: Point2) -> robust::Coord<f64> {
    robust::Coord { x: p.x, y: p.y }
}

#[inline]
fn c3(p: Point3) -> robust::Coord3D<f64> {
    robust::Coord3D {
        x: p.x,
        y: p.y,
        z: p.z,
    }
}

/// Twice the signed area of triangle `abc`: positive when `c` lies to the
/// left of `a → b` (counter-clockwise). Exact sign.
#[inline]
pub fn orient2d(a: Point2, b: Point2, c: Point2) -> f64 {
    robust::orient2d(c2(a), c2(b), c2(c))
}

/// Exact orientation as an ordering: `Greater` = counter-clockwise,
/// `Less` = clockwise, `Equal` = collinear.
#[inline]
pub fn orient2d_ord(a: Point2, b: Point2, c: Point2) -> Ordering {
    orient2d(a, b, c)
        .partial_cmp(&0.0)
        .unwrap_or(Ordering::Equal)
}

/// Positive when `d` lies inside the circle through `a`, `b`, `c` (given
/// counter-clockwise). Exact sign.
#[inline]
pub fn incircle(a: Point2, b: Point2, c: Point2, d: Point2) -> f64 {
    robust::incircle(c2(a), c2(b), c2(c), c2(d))
}

/// Positive when `d` lies below the plane through `a`, `b`, `c` (viewed so
/// that `abc` appears counter-clockwise). Exact sign.
#[inline]
pub fn orient3d(a: Point3, b: Point3, c: Point3, d: Point3) -> f64 {
    robust::orient3d(c3(a), c3(b), c3(c), c3(d))
}

/// Do segments `ab` and `cd` properly or improperly intersect? Uses exact
/// orientation tests; touching endpoints count as intersecting.
pub fn segments_intersect(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let o1 = orient2d_ord(a, b, c);
    let o2 = orient2d_ord(a, b, d);
    let o3 = orient2d_ord(c, d, a);
    let o4 = orient2d_ord(c, d, b);
    if o1 != o2 && o3 != o4 && o1 != Ordering::Equal && o2 != Ordering::Equal
        || (o1 != o2 && o3 != o4)
    {
        // General case (allowing one collinear endpoint still counts).
        if o1 != Ordering::Equal
            && o2 != Ordering::Equal
            && o3 != Ordering::Equal
            && o4 != Ordering::Equal
        {
            return true;
        }
    }
    let on_seg = |p: Point2, q: Point2, r: Point2| {
        r.x >= p.x.min(q.x) && r.x <= p.x.max(q.x) && r.y >= p.y.min(q.y) && r.y <= p.y.max(q.y)
    };
    (o1 == Ordering::Equal && on_seg(a, b, c))
        || (o2 == Ordering::Equal && on_seg(a, b, d))
        || (o3 == Ordering::Equal && on_seg(c, d, a))
        || (o4 == Ordering::Equal && on_seg(c, d, b))
        || (o1 != o2 && o3 != o4)
}

/// Winding-number point-in-polygon test (non-zero rule). Points on the
/// boundary are reported as inside.
pub fn point_in_polygon(p: Point2, poly: &[Point2]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut wn = 0i32;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let o = orient2d_ord(a, b, p);
        if o == Ordering::Equal {
            let on = p.x >= a.x.min(b.x)
                && p.x <= a.x.max(b.x)
                && p.y >= a.y.min(b.y)
                && p.y <= a.y.max(b.y);
            if on {
                return true;
            }
        }
        if a.y <= p.y {
            if b.y > p.y && o == Ordering::Greater {
                wn += 1;
            }
        } else if b.y <= p.y && o == Ordering::Less {
            wn -= 1;
        }
    }
    wn != 0
}

/// Signed area of a simple polygon (positive when counter-clockwise).
pub fn polygon_area(poly: &[Point2]) -> f64 {
    let n = poly.len();
    let mut s = 0.0;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        s += a.x * b.y - b.x * a.y;
    }
    0.5 * s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Vec2;

    #[test]
    fn orientation() {
        assert!(orient2d(Vec2::ZERO, Vec2::X, Vec2::Y) > 0.0);
        assert!(orient2d(Vec2::ZERO, Vec2::Y, Vec2::X) < 0.0);
        assert_eq!(orient2d(Vec2::ZERO, Vec2::X, Vec2::new(2.0, 0.0)), 0.0);
    }

    #[test]
    fn polygon() {
        let sq = [Vec2::ZERO, Vec2::X, Vec2::new(1.0, 1.0), Vec2::Y];
        assert_eq!(polygon_area(&sq), 1.0);
        assert!(point_in_polygon(Vec2::new(0.5, 0.5), &sq));
        assert!(!point_in_polygon(Vec2::new(1.5, 0.5), &sq));
        assert!(point_in_polygon(Vec2::new(1.0, 0.5), &sq));
        assert!(segments_intersect(
            Vec2::ZERO,
            Vec2::new(1.0, 1.0),
            Vec2::X,
            Vec2::Y
        ));
        assert!(!segments_intersect(
            Vec2::ZERO,
            Vec2::X,
            Vec2::new(0.0, 1.0),
            Vec2::new(1.0, 1.0)
        ));
        assert!(segments_intersect(
            Vec2::ZERO,
            Vec2::X,
            Vec2::new(0.5, 0.0),
            Vec2::new(0.5, 1.0)
        ));
    }
}

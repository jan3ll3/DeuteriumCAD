//! Uniform-grid spatial hash for merging and locating points.

use crate::Point3;
use std::collections::HashMap;

/// A hash grid over 3D points with a fixed cell size, supporting radius
/// queries that look at the 27 neighbouring cells. Intended for merging
/// nearly coincident vertices and for seeding intersections.
#[derive(Clone, Debug)]
pub struct SpatialHash3<T> {
    cell: f64,
    inv: f64,
    cells: HashMap<(i64, i64, i64), Vec<(Point3, T)>>,
    len: usize,
}

impl<T: Copy> SpatialHash3<T> {
    /// Creates a grid with the given cell size (use the query radius).
    pub fn new(cell_size: f64) -> Self {
        let cell = cell_size.max(1e-12);
        Self {
            cell,
            inv: 1.0 / cell,
            cells: HashMap::new(),
            len: 0,
        }
    }

    #[inline]
    fn key(&self, p: Point3) -> (i64, i64, i64) {
        (
            (p.x * self.inv).floor() as i64,
            (p.y * self.inv).floor() as i64,
            (p.z * self.inv).floor() as i64,
        )
    }

    /// Inserts a point with its payload.
    pub fn insert(&mut self, p: Point3, value: T) {
        self.cells.entry(self.key(p)).or_default().push((p, value));
        self.len += 1;
    }

    /// Cell size of the grid.
    pub fn cell_size(&self) -> f64 {
        self.cell
    }

    /// Number of stored points.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Is the grid empty?
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Visits all points within `radius` of `p` (radius must not exceed the
    /// cell size for completeness).
    pub fn query(&self, p: Point3, radius: f64, mut visit: impl FnMut(Point3, T)) {
        let (kx, ky, kz) = self.key(p);
        let r2 = radius * radius;
        let reach = (radius * self.inv).ceil() as i64;
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                for dz in -reach..=reach {
                    if let Some(bucket) = self.cells.get(&(kx + dx, ky + dy, kz + dz)) {
                        for &(q, v) in bucket {
                            if q.distance_squared(p) <= r2 {
                                visit(q, v);
                            }
                        }
                    }
                }
            }
        }
    }

    /// The nearest stored point within `radius`, if any.
    pub fn nearest(&self, p: Point3, radius: f64) -> Option<(Point3, T)> {
        let mut best: Option<(f64, Point3, T)> = None;
        self.query(p, radius, |q, v| {
            let d = q.distance_squared(p);
            if best.is_none_or(|(bd, _, _)| d < bd) {
                best = Some((d, q, v));
            }
        });
        best.map(|(_, q, v)| (q, v))
    }

    /// Finds an existing point within `radius` or inserts `p` with the value
    /// produced by `make`. Returns the payload of the match or the new entry.
    pub fn find_or_insert(&mut self, p: Point3, radius: f64, make: impl FnOnce() -> T) -> T {
        if let Some((_, v)) = self.nearest(p, radius) {
            return v;
        }
        let v = make();
        self.insert(p, v);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Vec3;

    #[test]
    fn merge_points() {
        let mut g = SpatialHash3::new(1e-3);
        let a = g.find_or_insert(Vec3::new(1.0, 1.0, 1.0), 1e-3, || 0usize);
        let b = g.find_or_insert(Vec3::new(1.0, 1.0, 1.0 + 5e-4), 1e-3, || 1usize);
        let c = g.find_or_insert(Vec3::new(1.0, 1.0, 1.1), 1e-3, || 2usize);
        assert_eq!((a, b, c), (0, 0, 2));
        assert_eq!(g.len(), 2);
        // Cell boundary straddling must still match.
        let mut g = SpatialHash3::new(1.0);
        g.insert(Vec3::new(0.9999, 0.0, 0.0), 7u8);
        assert_eq!(
            g.nearest(Vec3::new(1.0001, 0.0, 0.0), 0.01).map(|x| x.1),
            Some(7)
        );
    }
}

//! Area, volume and closedness of a mesh.

use crate::Mesh;
use cad_math::{Point3, Vec3};
use rayon::prelude::*;

/// Measurements of a mesh.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeshProps {
    /// Surface area, mm².
    pub area: f64,
    /// Enclosed volume, mm³ (signed sum; meaningful when the mesh is
    /// closed).
    pub volume: f64,
    /// Centre of the enclosed volume (of the area when the volume is 0).
    pub centroid: Point3,
    /// Edges used by one triangle only (holes).
    pub boundary_edges: usize,
    /// Edges used by more than two triangles.
    pub nonmanifold_edges: usize,
    /// Triangles with (nearly) no area.
    pub degenerate: usize,
}

impl MeshProps {
    /// Watertight: every edge has exactly two triangles.
    pub fn closed(&self) -> bool {
        self.boundary_edges == 0 && self.nonmanifold_edges == 0
    }
}

impl Mesh {
    /// Measures the mesh.
    pub fn props(&self) -> MeshProps {
        // Sums are taken over fixed chunks in order, so the result does not
        // depend on the number of threads.
        let (area, volume, cv, ca, degenerate) = self
            .triangles
            .par_chunks(65536)
            .map(|chunk| {
                let mut s = (0.0, 0.0, Vec3::ZERO, Vec3::ZERO, 0usize);
                for t in chunk {
                    let [a, b, c] = t.map(|i| self.point(i));
                    let n = (b - a).cross(c - a);
                    let ar = 0.5 * n.length();
                    if ar <= 1e-12 {
                        s.4 += 1;
                    }
                    let v = a.dot(b.cross(c)) / 6.0;
                    s.0 += ar;
                    s.1 += v;
                    s.2 += (a + b + c) * (v / 4.0);
                    s.3 += (a + b + c) * (ar / 3.0);
                }
                s
            })
            .collect::<Vec<_>>()
            .into_iter()
            .fold((0.0, 0.0, Vec3::ZERO, Vec3::ZERO, 0usize), |x, y| {
                (x.0 + y.0, x.1 + y.1, x.2 + y.2, x.3 + y.3, x.4 + y.4)
            });
        let centroid = if volume.abs() > 1e-12 {
            cv / volume
        } else if area > 0.0 {
            ca / area
        } else {
            Point3::ZERO
        };
        let (boundary_edges, nonmanifold_edges) = self.edge_stats();
        MeshProps {
            area,
            volume,
            centroid,
            boundary_edges,
            nonmanifold_edges,
            degenerate,
        }
    }

    /// (boundary, non-manifold) edge counts.
    fn edge_stats(&self) -> (usize, usize) {
        let mut keys: Vec<u64> = self
            .triangles
            .par_iter()
            .flat_map_iter(|t| {
                (0..3).filter_map(move |k| {
                    let (a, b) = (t[k], t[(k + 1) % 3]);
                    (a != b).then(|| {
                        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
                        ((lo as u64) << 32) | hi as u64
                    })
                })
            })
            .collect();
        keys.par_sort_unstable();
        let (mut boundary, mut nonmanifold) = (0, 0);
        let mut i = 0;
        while i < keys.len() {
            let mut j = i + 1;
            while j < keys.len() && keys[j] == keys[i] {
                j += 1;
            }
            match j - i {
                1 => boundary += 1,
                2 => {}
                _ => nonmanifold += 1,
            }
            i = j;
        }
        (boundary, nonmanifold)
    }
}

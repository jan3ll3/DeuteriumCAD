//! Polygon meshes: the output of the quad remesher.

use crate::Mesh;
use cad_math::{Point3, Vec3};
use std::collections::HashMap;
use std::fmt::Write as _;

/// A polygon mesh (quads, with some triangles and pentagons where the
/// layout needs them).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PolyMesh {
    /// Vertex positions, mm.
    pub positions: Vec<Point3>,
    /// Unit surface normal at each vertex (of the input surface).
    pub normals: Vec<Vec3>,
    /// Faces, corners counter-clockwise seen from outside.
    pub faces: Vec<Vec<u32>>,
    /// Feature (crease) edges between two faces, smaller vertex first,
    /// sorted. Open edges (boundaries) are features too but are not listed.
    pub creases: Vec<[u32; 2]>,
}

/// Counts describing a [`PolyMesh`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PolyStats {
    /// Vertices.
    pub vertices: usize,
    /// Faces.
    pub faces: usize,
    /// Four-sided faces.
    pub quads: usize,
    /// Three-sided faces.
    pub triangles: usize,
    /// Faces with five or more sides.
    pub others: usize,
    /// Vertices whose valence is not 4 (inside) or 3 (on a boundary).
    pub irregular: usize,
    /// Crease edges.
    pub creases: usize,
    /// Open edges.
    pub boundary_edges: usize,
    /// Faces facing against the input surface's normals.
    pub flipped: usize,
    /// Every edge has at most two faces running it opposite ways and every
    /// vertex's faces form one fan.
    pub manifold: bool,
    /// Vertices - edges + faces.
    pub euler: i64,
}

impl PolyMesh {
    /// The edges (smaller vertex first) with the faces' half-edges on them:
    /// `(a, b) -> [(face, a -> b?)]`.
    fn edge_map(&self) -> HashMap<(u32, u32), Vec<(u32, bool)>> {
        let mut m: HashMap<(u32, u32), Vec<(u32, bool)>> = HashMap::new();
        for (f, face) in self.faces.iter().enumerate() {
            let n = face.len();
            for k in 0..n {
                let (a, b) = (face[k], face[(k + 1) % n]);
                m.entry((a.min(b), a.max(b)))
                    .or_default()
                    .push((f as u32, a < b));
            }
        }
        m
    }

    /// Valence (number of edges) of every vertex.
    pub fn valences(&self) -> Vec<u32> {
        let mut v = vec![0u32; self.positions.len()];
        for &(a, b) in self.edge_map().keys() {
            v[a as usize] += 1;
            v[b as usize] += 1;
        }
        v
    }

    /// A valid oriented 2-manifold: faces have three or more distinct
    /// vertices, every edge has one face or two running it opposite ways,
    /// and the faces around each vertex form a single fan.
    pub fn is_manifold(&self) -> bool {
        let nv = self.positions.len();
        for f in &self.faces {
            if f.len() < 3 || f.iter().any(|&v| v as usize >= nv) {
                return false;
            }
            let mut s = f.clone();
            s.sort_unstable();
            s.dedup();
            if s.len() != f.len() {
                return false;
            }
        }
        let edges = self.edge_map();
        // Corners: (face, position) numbered in face order.
        let mut first = Vec::with_capacity(self.faces.len() + 1);
        let mut total = 0usize;
        for f in &self.faces {
            first.push(total);
            total += f.len();
        }
        let corner = |f: u32, v: u32| -> usize {
            let face = &self.faces[f as usize];
            first[f as usize] + face.iter().position(|&x| x == v).unwrap_or(0)
        };
        let mut dsu: Vec<usize> = (0..total).collect();
        fn find(d: &mut [usize], mut x: usize) -> usize {
            while d[x] != x {
                d[x] = d[d[x]];
                x = d[x];
            }
            x
        }
        for (&(a, b), uses) in &edges {
            match uses.as_slice() {
                [_] => {}
                [(f0, d0), (f1, d1)] if d0 != d1 => {
                    for v in [a, b] {
                        let (x, y) = (corner(*f0, v), corner(*f1, v));
                        let (rx, ry) = (find(&mut dsu, x), find(&mut dsu, y));
                        if rx != ry {
                            dsu[rx.max(ry)] = rx.min(ry);
                        }
                    }
                }
                _ => return false,
            }
        }
        let mut root_of_vertex = vec![usize::MAX; nv];
        for (f, face) in self.faces.iter().enumerate() {
            for (k, &v) in face.iter().enumerate() {
                let r = find(&mut dsu, first[f] + k);
                let slot = &mut root_of_vertex[v as usize];
                if *slot == usize::MAX {
                    *slot = r;
                } else if *slot != r {
                    return false;
                }
            }
        }
        true
    }

    /// Statistics.
    pub fn stats(&self) -> PolyStats {
        let edges = self.edge_map();
        let mut valence = vec![0u32; self.positions.len()];
        let mut boundary = vec![false; self.positions.len()];
        let mut boundary_edges = 0;
        for (&(a, b), uses) in &edges {
            valence[a as usize] += 1;
            valence[b as usize] += 1;
            if uses.len() == 1 {
                boundary_edges += 1;
                boundary[a as usize] = true;
                boundary[b as usize] = true;
            }
        }
        let mut used = vec![false; self.positions.len()];
        for f in &self.faces {
            for &v in f {
                used[v as usize] = true;
            }
        }
        let irregular = (0..self.positions.len())
            .filter(|&v| used[v] && valence[v] != if boundary[v] { 3 } else { 4 })
            .count();
        let flipped = self
            .faces
            .iter()
            .filter(|f| {
                let n = self.face_normal(f);
                let s: Vec3 = f
                    .iter()
                    .filter_map(|&v| self.normals.get(v as usize))
                    .copied()
                    .sum();
                n.dot(s) < 0.0
            })
            .count();
        PolyStats {
            vertices: used.iter().filter(|&&u| u).count(),
            faces: self.faces.len(),
            quads: self.faces.iter().filter(|f| f.len() == 4).count(),
            triangles: self.faces.iter().filter(|f| f.len() == 3).count(),
            others: self.faces.iter().filter(|f| f.len() > 4).count(),
            irregular,
            creases: self.creases.len(),
            boundary_edges,
            flipped,
            manifold: self.is_manifold(),
            euler: used.iter().filter(|&&u| u).count() as i64 - edges.len() as i64
                + self.faces.len() as i64,
        }
    }

    /// Area-weighted normal of a face (Newell), not normalised.
    pub fn face_normal(&self, f: &[u32]) -> Vec3 {
        let n = f.len();
        let mut s = Vec3::ZERO;
        for k in 0..n {
            let (a, b) = (
                self.positions[f[k] as usize],
                self.positions[f[(k + 1) % n] as usize],
            );
            s += a.cross(b);
        }
        s * 0.5
    }

    /// The faces as quads, if every face is one.
    pub fn quads(&self) -> Option<Vec<[u32; 4]>> {
        self.faces
            .iter()
            .map(|f| <[u32; 4]>::try_from(f.as_slice()).ok())
            .collect()
    }

    /// The faces split into triangle fans.
    pub fn triangulate(&self) -> Mesh {
        let positions = self
            .positions
            .iter()
            .map(|p| [p.x as f32, p.y as f32, p.z as f32])
            .collect();
        let mut tris = Vec::new();
        for f in &self.faces {
            for k in 1..f.len().saturating_sub(1) {
                tris.push([f[0], f[k], f[k + 1]]);
            }
        }
        Mesh::new(positions, tris)
    }

    /// Wavefront OBJ text (vertices, faces; creases as `l` lines).
    pub fn to_obj(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "# DeuteriumCAD quad remesh");
        for p in &self.positions {
            let _ = writeln!(s, "v {} {} {}", p.x, p.y, p.z);
        }
        for f in &self.faces {
            s.push('f');
            for &v in f {
                let _ = write!(s, " {}", v + 1);
            }
            s.push('\n');
        }
        for [a, b] in &self.creases {
            let _ = writeln!(s, "l {} {}", a + 1, b + 1);
        }
        s
    }
}

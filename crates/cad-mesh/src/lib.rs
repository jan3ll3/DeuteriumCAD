//! Triangle mesh bodies.
//!
//! A [`Mesh`] is what an imported STL, OBJ or 3MF (or a scan) stays as: an
//! indexed triangle list with `f32` positions (the precision those formats
//! carry; half the memory of `f64` for meshes of millions of triangles) and
//! named triangle ranges. It is never turned into B-rep faces unless asked:
//! a mesh of a million triangles costs a few tens of megabytes, where a
//! polyhedral solid of it costs gigabytes.
//!
//! [`Mesh::encode`] / [`Mesh::decode`] are the compact binary form stored in
//! design files; [`Mesh::display`] the per-vertex normals used to draw it;
//! [`Mesh::props`] area, volume and how closed it is.
//!
//! Mesh preparation (the base of mesh-to-CAD conversion, see
//! `docs/behaviour/mesh-to-cad.md` §2.4):
//! - [`topology`]: [`MeshTopology`], adjacency, boundary loops, pieces,
//!   non-manifold detection, ordered one-rings;
//! - [`curvature`]: vertex normals, principal curvatures and directions;
//! - [`features`]: dihedral angles, sharp edges, feature lines, per-vertex
//!   sharpness and saliency;
//! - [`reduce`]: quadric error decimation;
//! - [`remesh`]: isotropic (or curvature-adaptive) remeshing;
//! - [`quadmesh`]: feature-aligned quad remeshing (cross field, position
//!   field, manifold extraction, all-quad split);
//! - [`smooth`]: Taubin smoothing and hole filling;
//! - [`deviation`]: signed distances of points from the mesh (deviation
//!   maps);
//! - [`edit`]: the Reduce, Remesh and Smooth settings over the above.
//!
//! [`shapes`] builds closed test meshes with known measurements (a sphere,
//! a cylinder with rounded rims, a noisy organic blob).
//!
//! All of them are deterministic: the result does not depend on the number
//! of threads.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![allow(clippy::needless_range_loop)]

mod bvh;
pub mod curvature;
pub mod deviation;
mod display;
pub mod edit;
mod encode;
pub mod features;
mod props;
pub mod quadmesh;
pub mod reduce;
pub mod remesh;
mod repair;
pub mod segment;
pub mod shapes;
pub mod smooth;
pub mod texture;
pub mod topology;

#[cfg(test)]
mod tests;

pub use curvature::{Curvature, CurvatureOptions};
pub use deviation::{Closest, Deviation, Proximity, deviation_color};
pub use display::DisplayMesh;
pub use encode::DecodeError;
pub use features::{FeatureLine, FeatureOptions, FeatureSet};
pub use props::MeshProps;
pub use quadmesh::{
    PolyMesh, PolyStats, QuadFeatures, QuadRemesh, QuadRemeshError, QuadRemeshOptions,
    QuadRemeshStats, quad_remesh,
};
pub use reduce::{ReduceOptions, Reduced};
pub use remesh::RemeshOptions;
pub use repair::orient_triangles;
pub use segment::{FaceGroups, FastOptions, fast_groups};
pub use smooth::{SmoothOptions, fill_holes, smooth_taubin};
pub use texture::{TextureMask, TextureOptions, TexturePattern, texture};
pub use topology::{MeshTopology, OneRing};

use cad_math::{Aabb3, Point3, Transform};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A named range of triangles (an STL solid, an OBJ object or group, a 3MF
/// object).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshGroup {
    /// Name as the source file gave it.
    pub name: String,
    /// First triangle.
    pub start: u32,
    /// Number of triangles.
    pub count: u32,
}

/// An indexed triangle mesh.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mesh {
    /// Vertex positions in millimetres.
    pub positions: Vec<[f32; 3]>,
    /// Triangles, counter-clockwise seen from outside.
    pub triangles: Vec<[u32; 3]>,
    /// Named triangle ranges (may be empty: one unnamed group).
    pub groups: Vec<MeshGroup>,
}

impl Mesh {
    /// A mesh from positions and triangles.
    pub fn new(positions: Vec<[f32; 3]>, triangles: Vec<[u32; 3]>) -> Self {
        Self {
            positions,
            triangles,
            groups: Vec::new(),
        }
    }

    /// A mesh from `f64` positions and a flat index list (three per
    /// triangle; a trailing partial triangle is ignored).
    pub fn from_f64(positions: &[Point3], indices: &[u32]) -> Self {
        Self::new(
            positions
                .iter()
                .map(|p| [p.x as f32, p.y as f32, p.z as f32])
                .collect(),
            indices.as_chunks::<3>().0.to_vec(),
        )
    }

    /// A mesh from a triangle soup (three corners per triangle, as STL
    /// stores them): corners with bit-identical coordinates become one
    /// vertex.
    pub fn from_soup(corners: &[[f32; 3]]) -> Self {
        let mut index: HashMap<[u32; 3], u32> = HashMap::with_capacity(corners.len() / 4);
        let mut positions = Vec::with_capacity(corners.len() / 4);
        let mut ids = Vec::with_capacity(corners.len());
        for c in corners {
            // -0 and 0 are the same point.
            let key = c.map(|x| if x == 0.0 { 0 } else { x.to_bits() });
            let id = *index.entry(key).or_insert_with(|| {
                positions.push(*c);
                (positions.len() - 1) as u32
            });
            ids.push(id);
        }
        Self::new(positions, ids.as_chunks::<3>().0.to_vec())
    }

    /// Number of triangles.
    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    /// Number of vertices.
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    /// No triangles?
    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    /// Position of vertex `i` in `f64`.
    pub fn point(&self, i: u32) -> Point3 {
        let p = self.positions[i as usize];
        Point3::new(p[0] as f64, p[1] as f64, p[2] as f64)
    }

    /// The three corners of triangle `t`.
    pub fn corners(&self, t: usize) -> [Point3; 3] {
        self.triangles[t].map(|i| self.point(i))
    }

    /// Bounding box.
    pub fn bbox(&self) -> Aabb3 {
        if self.positions.is_empty() {
            return Aabb3::EMPTY;
        }
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for p in &self.positions {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        Aabb3::new(
            Point3::new(lo[0] as f64, lo[1] as f64, lo[2] as f64),
            Point3::new(hi[0] as f64, hi[1] as f64, hi[2] as f64),
        )
    }

    /// The mesh moved by `t` (a mirror reverses the triangles so they stay
    /// counter-clockwise seen from outside).
    pub fn transformed(&self, t: &Transform) -> Mesh {
        use rayon::prelude::*;
        let positions = self
            .positions
            .par_iter()
            .map(|p| {
                let q = t.point(Point3::new(p[0] as f64, p[1] as f64, p[2] as f64));
                [q.x as f32, q.y as f32, q.z as f32]
            })
            .collect();
        let mirror = t.0.matrix3.determinant() < 0.0;
        let triangles = if mirror {
            self.triangles.iter().map(|&[a, b, c]| [a, c, b]).collect()
        } else {
            self.triangles.clone()
        };
        Mesh {
            positions,
            triangles,
            groups: self.groups.clone(),
        }
    }

    /// The same mesh facing the other way.
    pub fn reversed(&self) -> Mesh {
        Mesh {
            positions: self.positions.clone(),
            triangles: self.triangles.iter().map(|&[a, b, c]| [a, c, b]).collect(),
            groups: self.groups.clone(),
        }
    }

    /// Appends `other` as a new group named `name`.
    pub fn append(&mut self, other: &Mesh, name: &str) {
        let base = self.positions.len() as u32;
        let start = self.triangles.len() as u32;
        self.positions.extend_from_slice(&other.positions);
        self.triangles
            .extend(other.triangles.iter().map(|t| t.map(|i| i + base)));
        if other.groups.is_empty() {
            self.groups.push(MeshGroup {
                name: name.to_string(),
                start,
                count: other.triangles.len() as u32,
            });
        } else {
            for g in &other.groups {
                self.groups.push(MeshGroup {
                    name: g.name.clone(),
                    start: start + g.start,
                    count: g.count,
                });
            }
        }
    }

    /// Checks the indices; the first problem found.
    pub fn check(&self) -> Result<(), String> {
        let n = self.positions.len() as u32;
        if let Some(t) = self
            .triangles
            .iter()
            .position(|t| t.iter().any(|&i| i >= n))
        {
            return Err(format!(
                "triangle {t} refers to a vertex that does not exist"
            ));
        }
        if let Some(p) = self
            .positions
            .iter()
            .position(|p| p.iter().any(|x| !x.is_finite()))
        {
            return Err(format!("vertex {p} is not a finite point"));
        }
        let total = self.triangles.len() as u64;
        for g in &self.groups {
            if g.start as u64 + g.count as u64 > total {
                return Err(format!("group '{}' goes past the last triangle", g.name));
            }
        }
        Ok(())
    }
}

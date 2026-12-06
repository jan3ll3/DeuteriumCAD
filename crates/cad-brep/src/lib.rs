//! Boundary representation for the DeuteriumCAD kernel.
//!
//! A [`Body`] owns arenas of vertices, edges, coedges, loops, faces and
//! shells. Faces reference exact surfaces, edges exact curves, and each
//! coedge carries the pcurve (image of its edge in the face's parameter
//! space). All entities carry persistent names so that parametric features
//! can refer to topology robustly.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![allow(clippy::needless_range_loop)]

pub mod analysis;
pub mod arena;
pub mod chains;
pub mod classify;
pub mod measure;
pub mod name;
pub mod primitives;
pub mod props;
pub mod section;
pub mod tess;
pub mod topo;
pub mod validate;

#[cfg(test)]
mod tests;

pub use arena::{Arena, Id};
pub use classify::{PointClass, classify_point};
pub use name::{NameKind, TopoName};
pub use props::{MassProps, mass_props};
pub use section::{SectionCurve, section};
pub use tess::{BodyMesh, EdgePolyline, FaceMesh, FaceUvLoops, tessellate, tessellate_with_cache};
pub use topo::{
    Body, Coedge, CoedgeId, Edge, EdgeId, Face, FaceId, Loop, LoopId, Shell, ShellId, Vertex,
    VertexId,
};
pub use validate::{ValidationIssue, validate};

/// Errors from topology operations.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BrepError {
    /// A handle did not refer to a live entity.
    #[error("stale or invalid handle")]
    InvalidHandle,
    /// Operation requires a manifold edge (exactly two coedges).
    #[error("non-manifold edge")]
    NonManifold,
    /// The input geometry was degenerate.
    #[error("degenerate input: {0}")]
    Degenerate(String),
    /// Tessellation failed.
    #[error("tessellation failed: {0}")]
    Tessellation(String),
}

/// Result alias.
pub type BrepResult<T> = Result<T, BrepError>;

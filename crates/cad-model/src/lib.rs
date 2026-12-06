//! Solid modelling operations on B-rep bodies: extrude, revolve,
//! transforms, patterns and booleans.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![allow(clippy::needless_range_loop, clippy::too_many_arguments)]

pub mod blend;
pub mod boolean;
pub mod boundary;
pub mod builder;
pub mod construct;
pub mod deform;
pub mod extrude;
pub mod generators;
pub mod hole;
pub mod hybrid;
pub mod interference;
pub mod joint;
pub mod merge;
pub mod mesh;
pub mod ops;
pub mod organic;
pub mod pipe;
pub mod revolve;
pub mod rib;
pub mod surface;
pub mod surface_edit;
pub mod sweep;
pub mod tweak;

pub use blend::{
    AdaptiveBlend, Blend, BlendOptions, Chain, EdgeReport, Method, Reason, ToolNames,
    blend_adaptive, blend_chains, blend_check, blend_edges, blend_edges_with, blend_tool_names,
    blend_with_path,
};
pub use boolean::{BoolOp, boolean};
pub use boundary::{Cell, boundary_cells};
pub use deform::{DeformMap, Lattice, deform};
pub use extrude::{ExtrudeParams, extrude, extrude_surface, face_profile};
pub use hole::{HoleHead, HoleSpec, drill, hole_tool};
pub use hybrid::{HybridOptions, HybridReport, hybrid_body};
pub use merge::{Merged, merge_faces};
pub use mesh::{
    PrismaticOptions, PrismaticReport, deviation_tolerance, faceted_body, mesh_deviation,
    prismatic_body, proximity_of,
};
pub use ops::{
    mirror, pattern_circular, pattern_linear, pattern_path, silhouette_split, split_by_plane,
    split_faces_by_plane, transformed_copy,
};
pub use organic::{OrganicOptions, OrganicReport, organic_body};
pub use pipe::{PipeSection, pipe};
pub use revolve::{RevolveParams, revolve, revolve_surface};
pub use rib::{ThinKind, ThinParams, thin_feature};
pub use surface::{
    LoftSection, chain_segments, extract_faces, loft, offset_faces, patch, reverse_normals, stitch,
    thicken, unstitch,
};
pub use surface_edit::{RuledMode, TrimTool, delete_faces, extend, fill, ruled, trim, untrim};
pub use sweep::{SweepOrientation, SweepParams, path_stations, sweep};
pub use tweak::{ShellDirection, draft, emboss, offset_face, replace_face, shell, tweak};

/// Errors from modelling operations.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ModelError {
    /// Input was degenerate (zero distance, empty profile, ...).
    #[error("degenerate input: {0}")]
    Degenerate(String),
    /// Unsupported geometry for the operation.
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// The profile is invalid for the operation (e.g. crosses the axis).
    #[error("invalid profile: {0}")]
    InvalidProfile(String),
    /// A boolean operation failed.
    #[error("boolean failed: {0}")]
    Boolean(String),
    /// A B-rep operation was given a mesh body.
    #[error("a mesh body cannot take part; convert it to a solid first (Convert Mesh)")]
    MeshBody,
    /// Error from the topology layer.
    #[error(transparent)]
    Brep(#[from] cad_brep::BrepError),
}

/// Result alias.
pub type ModelResult<T> = Result<T, ModelError>;

#[cfg(test)]
mod blend_tests;
#[cfg(test)]
mod merge_tests;
#[cfg(test)]
mod mesh_tests;
#[cfg(test)]
mod modify_tests;
#[cfg(test)]
mod split_tests;
#[cfg(test)]
mod surface_audit_tests;
#[cfg(test)]
mod surface_tests;
#[cfg(test)]
mod tests;

//! 2D parametric sketching: entities, geometric and dimensional
//! constraints, a numeric solver and closed-profile extraction.
//!
//! A sketch lives in its own 2D coordinate system; the owning document maps
//! it onto a plane in space. Curves own their defining points (lines have
//! two endpoints, arcs a centre and two ends, circles a centre and a
//! radius), and constraints relate points, curves and numeric values. The
//! solver treats every point coordinate and circle radius as a variable and
//! drives all constraint residuals to zero with damped Newton iteration
//! using minimum-norm steps, so under-constrained sketches move as little as
//! possible — the behaviour users expect while dragging.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![allow(clippy::needless_range_loop)]

pub mod auto;
pub mod constraint;
pub mod constraint_tools;
pub mod create;
pub mod entity;
pub mod modify;
pub mod pattern;
pub mod profile;
pub mod solver;
pub mod text;

pub use constraint::{Constraint, ConstraintId, ConstraintKind, OffsetPair};
pub use constraint_tools::{ConstraintTool, Picks};
pub use create::Created;
pub use entity::{Entity, EntityId, Sketch, conic_nurbs, conic_shoulder};
pub use pattern::{
    PatternAxis, PatternCenter, PatternDir, PatternId, PatternInstance, PatternLayout,
    PatternValue, SketchPattern,
};
pub use profile::{
    Profile, ProfileMemo, ProfileSegment, extract_profiles, extract_profiles_with, loop_area,
    merge_profiles,
};
pub use solver::{
    DragCache, SolveResult, SolveStatus, solve, solve_anchored, solve_with_drag,
    solve_with_drag_cached, solve_with_rim_drag, solve_with_rim_drag_cached,
};
pub use text::{HAlign, SketchText, TextFont, TextId, TextPlacement, VAlign};

/// Errors from sketch operations.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SketchError {
    /// Referenced entity does not exist.
    #[error("unknown entity {0:?}")]
    UnknownEntity(EntityId),
    /// Constraint references an entity of the wrong kind.
    #[error("constraint {0} does not apply to the referenced entities")]
    BadReference(&'static str),
    /// Geometry is degenerate.
    #[error("degenerate geometry: {0}")]
    Degenerate(String),
}

/// Result alias.
pub type SketchResult<T> = Result<T, SketchError>;

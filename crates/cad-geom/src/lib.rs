//! Geometry for the DeuteriumCAD kernel: curves, surfaces, evaluation,
//! projection, tessellation and intersection.
//!
//! Curves and surfaces are closed enums rather than trait objects so that the
//! kernel can match on surface pairs for exact analytic intersections and
//! keep data contiguous. Every analytic type has an exact parameterisation;
//! free-form geometry is NURBS. Curves that only exist as approximations
//! (surface/surface intersections) are stored as interpolating cubic
//! B-splines together with the tolerance they were fitted to.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Index-based loops mirror the published NURBS algorithms and are clearer
// than iterator chains for this numeric code.
#![allow(clippy::needless_range_loop, clippy::manual_memcpy)]

pub mod curve2;
pub mod curve3;
pub mod fit;
pub mod fit_surface;
pub mod intersect2;
pub mod intersect3;
pub mod linalg;
pub mod nurbs;
pub mod nurbs_edit;
pub mod pcurve;
pub mod region;
pub mod ssi;
pub mod surface;
pub mod tess;

pub use curve2::{Circle2, Curve2, Ellipse2, Line2, Polyline2};
pub use curve3::{Circle3, Curve3, Ellipse3, Line3, Polyline3};
pub use nurbs::{Nurbs, NurbsSurface};
pub use surface::{Cone, Cylinder, PlaneSurface, SeedGrid, Sphere, Surface, Torus};
pub use tess::TessTol;

/// Errors produced by geometric operations.
#[derive(Debug, thiserror::Error, Clone, PartialEq)]
pub enum GeomError {
    /// Input geometry was degenerate (zero length, zero radius, ...).
    #[error("degenerate geometry: {0}")]
    Degenerate(String),
    /// An iterative method did not converge.
    #[error("no convergence: {0}")]
    NoConvergence(String),
    /// Invalid NURBS data (knot vector, control point count, ...).
    #[error("invalid nurbs: {0}")]
    InvalidNurbs(String),
    /// A linear system was singular.
    #[error("singular system")]
    Singular,
}

/// Result alias for geometric operations.
pub type GeomResult<T> = Result<T, GeomError>;

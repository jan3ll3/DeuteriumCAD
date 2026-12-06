//! Foundation math for the DeuteriumCAD kernel.
//!
//! Everything in the kernel is computed in `f64`. Model length units are
//! millimetres; angles are radians. The crate re-exports the `glam` double
//! precision types under CAD-flavoured names and adds the pieces a B-rep
//! kernel needs on top: a tolerance model, planes, frames (coordinate
//! systems), bounding boxes, rigid/affine transforms, parameter intervals,
//! low-degree polynomial root finding, exact geometric predicates, rays and a
//! spatial hash for point merging.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod angle;
pub mod bbox;
pub mod frame;
pub mod interval;
pub mod plane;
pub mod poly;
pub mod predicates;
pub mod ray;
pub mod spatial;
pub mod tol;
pub mod transform;
pub mod tri;

pub use glam;
pub use glam::{DAffine2, DAffine3, DMat2, DMat3, DMat4, DQuat, DVec2, DVec3, DVec4};

/// A 2D point or vector.
pub type Vec2 = DVec2;
/// A 3D point or vector.
pub type Vec3 = DVec3;
/// A 2D point (alias of [`Vec2`] used for intent).
pub type Point2 = DVec2;
/// A 3D point (alias of [`Vec3`] used for intent).
pub type Point3 = DVec3;

pub use angle::*;
pub use bbox::{Aabb2, Aabb3};
pub use frame::Frame;
pub use interval::Interval;
pub use plane::Plane;
pub use ray::Ray3;
pub use spatial::SpatialHash3;
pub use tol::{ANGULAR_TOL, LINEAR_TOL, PARAM_TOL, Tolerance};
pub use transform::Transform;

/// Commonly used items.
pub mod prelude {
    pub use crate::angle::*;
    pub use crate::bbox::{Aabb2, Aabb3};
    pub use crate::frame::Frame;
    pub use crate::interval::Interval;
    pub use crate::plane::Plane;
    pub use crate::ray::Ray3;
    pub use crate::tol::{ANGULAR_TOL, LINEAR_TOL, PARAM_TOL, Tolerance};
    pub use crate::transform::Transform;
    pub use crate::{DAffine2, DAffine3, DMat2, DMat3, DMat4, DQuat, Point2, Point3, Vec2, Vec3};
}

/// Linear interpolation between two scalars.
#[inline]
pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Inverse linear interpolation: the `t` for which `lerp(a, b, t) == x`.
/// Returns `0.0` when `a == b`.
#[inline]
pub fn inv_lerp(a: f64, b: f64, x: f64) -> f64 {
    let d = b - a;
    if d == 0.0 { 0.0 } else { (x - a) / d }
}

/// Clamps `x` into `[0, 1]`.
#[inline]
pub fn clamp01(x: f64) -> f64 {
    x.clamp(0.0, 1.0)
}

/// Returns `true` when `a` and `b` differ by at most `tol`.
#[inline]
pub fn approx_eq(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

/// Returns `true` when `x` is within `tol` of zero.
#[inline]
pub fn approx_zero(x: f64, tol: f64) -> bool {
    x.abs() <= tol
}

/// Square of a scalar.
#[inline]
pub fn sq(x: f64) -> f64 {
    x * x
}

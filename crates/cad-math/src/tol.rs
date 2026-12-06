//! Tolerance model.
//!
//! The kernel works in millimetres with a fixed absolute linear resolution.
//! Two points closer than [`LINEAR_TOL`] are the same point; two unit vectors
//! whose angle is below [`ANGULAR_TOL`] are parallel; two curve parameters
//! closer than [`PARAM_TOL`] (relative to the parameter range) are equal.

use crate::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Absolute linear resolution in model units (mm).
pub const LINEAR_TOL: f64 = 1e-6;
/// Angular resolution in radians.
pub const ANGULAR_TOL: f64 = 1e-9;
/// Parametric resolution (unitless, relative to a curve's parameter span).
pub const PARAM_TOL: f64 = 1e-9;

/// A bundle of tolerances passed through kernel operations.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tolerance {
    /// Linear resolution in model units.
    pub linear: f64,
    /// Angular resolution in radians.
    pub angular: f64,
    /// Parametric resolution.
    pub param: f64,
}

impl Default for Tolerance {
    fn default() -> Self {
        Self {
            linear: LINEAR_TOL,
            angular: ANGULAR_TOL,
            param: PARAM_TOL,
        }
    }
}

impl Tolerance {
    /// Creates a tolerance bundle with the given linear resolution and
    /// default angular/parametric values.
    pub fn with_linear(linear: f64) -> Self {
        Self {
            linear,
            ..Default::default()
        }
    }

    /// Scales the linear tolerance (for example when the model is rescaled).
    pub fn scaled(self, factor: f64) -> Self {
        Self {
            linear: self.linear * factor,
            ..self
        }
    }

    /// Are two 3D points coincident?
    #[inline]
    pub fn pt_eq(&self, a: Vec3, b: Vec3) -> bool {
        a.distance_squared(b) <= self.linear * self.linear
    }

    /// Are two 2D points coincident?
    #[inline]
    pub fn pt2_eq(&self, a: Vec2, b: Vec2) -> bool {
        a.distance_squared(b) <= self.linear * self.linear
    }

    /// Is a scalar length zero?
    #[inline]
    pub fn zero(&self, x: f64) -> bool {
        x.abs() <= self.linear
    }

    /// Are two scalar lengths equal?
    #[inline]
    pub fn eq(&self, a: f64, b: f64) -> bool {
        (a - b).abs() <= self.linear
    }

    /// Is a vector (not necessarily unit) of negligible length?
    #[inline]
    pub fn vec_zero(&self, v: Vec3) -> bool {
        v.length_squared() <= self.linear * self.linear
    }

    /// Are two unit vectors parallel (same direction)?
    #[inline]
    pub fn dir_eq(&self, a: Vec3, b: Vec3) -> bool {
        // |a × b| = sin(theta) for unit vectors, and a·b > 0 for same sense.
        a.dot(b) > 0.0 && a.cross(b).length_squared() <= self.angular * self.angular
    }

    /// Are two unit vectors parallel ignoring sense?
    #[inline]
    pub fn dir_parallel(&self, a: Vec3, b: Vec3) -> bool {
        a.cross(b).length_squared() <= self.angular * self.angular
    }

    /// Are two unit vectors perpendicular?
    #[inline]
    pub fn dir_perp(&self, a: Vec3, b: Vec3) -> bool {
        a.dot(b).abs() <= self.angular
    }

    /// Are two angles equal?
    #[inline]
    pub fn angle_eq(&self, a: f64, b: f64) -> bool {
        (a - b).abs() <= self.angular
    }

    /// Are two parameters equal, given the span of the parameter range?
    #[inline]
    pub fn param_eq(&self, a: f64, b: f64, span: f64) -> bool {
        (a - b).abs() <= self.param * span.abs().max(1.0)
    }
}

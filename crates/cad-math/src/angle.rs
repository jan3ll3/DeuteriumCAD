//! Angle helpers.

use crate::Vec2;
use std::f64::consts::{PI, TAU};

/// Wraps an angle into `[0, 2π)`.
#[inline]
pub fn wrap_tau(a: f64) -> f64 {
    let r = a.rem_euclid(TAU);
    if r >= TAU { 0.0 } else { r }
}

/// Wraps an angle into `(-π, π]`.
#[inline]
pub fn wrap_pi(a: f64) -> f64 {
    let r = wrap_tau(a);
    if r > PI { r - TAU } else { r }
}

/// Smallest signed difference `b - a` wrapped into `(-π, π]`.
#[inline]
pub fn angle_delta(a: f64, b: f64) -> f64 {
    wrap_pi(b - a)
}

/// Counter-clockwise sweep from angle `a` to angle `b` in `[0, 2π)`.
#[inline]
pub fn ccw_sweep(a: f64, b: f64) -> f64 {
    wrap_tau(b - a)
}

/// Angle of a 2D vector measured counter-clockwise from +X, in `(-π, π]`.
#[inline]
pub fn vec_angle(v: Vec2) -> f64 {
    v.y.atan2(v.x)
}

/// Signed angle from `a` to `b` (counter-clockwise positive).
#[inline]
pub fn signed_angle(a: Vec2, b: Vec2) -> f64 {
    a.perp_dot(b).atan2(a.dot(b))
}

/// Unit vector at angle `t` from +X.
#[inline]
pub fn unit_at(t: f64) -> Vec2 {
    Vec2::new(t.cos(), t.sin())
}

/// Degrees to radians.
#[inline]
pub fn deg(d: f64) -> f64 {
    d.to_radians()
}

/// Radians to degrees.
#[inline]
pub fn to_deg(r: f64) -> f64 {
    r.to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;
    use approx::assert_abs_diff_eq;

    #[test]
    fn wraps() {
        assert_abs_diff_eq!(wrap_tau(-0.5), TAU - 0.5, epsilon = 1e-12);
        assert_abs_diff_eq!(wrap_tau(TAU), 0.0, epsilon = 1e-12);
        assert_abs_diff_eq!(wrap_pi(3.5), 3.5 - TAU, epsilon = 1e-12);
        assert_abs_diff_eq!(angle_delta(0.1, TAU - 0.1), -0.2, epsilon = 1e-12);
        assert_abs_diff_eq!(ccw_sweep(1.0, 0.5), TAU - 0.5, epsilon = 1e-12);
    }

    #[test]
    fn signed() {
        assert_abs_diff_eq!(signed_angle(Vec2::X, Vec2::Y), PI / 2.0, epsilon = 1e-12);
        assert_abs_diff_eq!(signed_angle(Vec2::Y, Vec2::X), -PI / 2.0, epsilon = 1e-12);
    }
}

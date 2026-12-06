//! Affine transforms with correct handling of normals and mirroring.

use crate::{DAffine3, DMat3, DQuat, Frame, Plane, Point3, Vec3};
use serde::{Deserialize, Serialize};
use std::ops::Mul;

/// An affine transform of 3D space.
///
/// Thin wrapper over [`DAffine3`] adding constructors for the operations a CAD
/// kernel needs (rotation about an arbitrary axis, mirroring through a plane,
/// frame changes) and a separate [`Transform::normal`] that maps surface
/// normals correctly under non-rigid or mirroring maps.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform(pub DAffine3);

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    /// The identity transform.
    pub const IDENTITY: Transform = Transform(DAffine3::IDENTITY);

    /// Pure translation.
    pub fn translation(v: Vec3) -> Self {
        Self(DAffine3::from_translation(v))
    }

    /// Rotation by `angle` radians about an axis through the origin.
    pub fn rotation(axis: Vec3, angle: f64) -> Self {
        Self(DAffine3::from_quat(DQuat::from_axis_angle(
            axis.normalize(),
            angle,
        )))
    }

    /// Rotation by `angle` radians about an axis through `center`.
    pub fn rotation_about(center: Point3, axis: Vec3, angle: f64) -> Self {
        Self::translation(center) * Self::rotation(axis, angle) * Self::translation(-center)
    }

    /// Uniform scale about the origin.
    pub fn scale(s: f64) -> Self {
        Self(DAffine3::from_scale(Vec3::splat(s)))
    }

    /// Uniform scale about `center`.
    pub fn scale_about(center: Point3, s: f64) -> Self {
        Self::translation(center) * Self::scale(s) * Self::translation(-center)
    }

    /// Reflection through a plane.
    pub fn mirror(plane: &Plane) -> Self {
        let n = plane.normal;
        // Householder reflection I - 2 n nᵀ
        let m = DMat3::from_cols(
            Vec3::new(1.0 - 2.0 * n.x * n.x, -2.0 * n.y * n.x, -2.0 * n.z * n.x),
            Vec3::new(-2.0 * n.x * n.y, 1.0 - 2.0 * n.y * n.y, -2.0 * n.z * n.y),
            Vec3::new(-2.0 * n.x * n.z, -2.0 * n.y * n.z, 1.0 - 2.0 * n.z * n.z),
        );
        let d = n.dot(plane.origin);
        Self(DAffine3::from_mat3_translation(m, n * (2.0 * d)))
    }

    /// Transform mapping coordinates in `from` to coordinates in `to`
    /// (both expressed in world space).
    pub fn frame_to_frame(from: &Frame, to: &Frame) -> Self {
        Self(to.to_affine() * from.to_affine().inverse())
    }

    /// Transform from frame-local coordinates to world coordinates.
    pub fn from_frame(frame: &Frame) -> Self {
        Self(frame.to_affine())
    }

    /// The inverse transform.
    pub fn inverse(&self) -> Self {
        Self(self.0.inverse())
    }

    /// Applies the transform to a point.
    #[inline]
    pub fn point(&self, p: Point3) -> Point3 {
        self.0.transform_point3(p)
    }

    /// Applies the linear part to a direction vector (no translation).
    #[inline]
    pub fn vector(&self, v: Vec3) -> Vec3 {
        self.0.transform_vector3(v)
    }

    /// Applies the transform to a unit normal (inverse-transpose of the
    /// linear part), returning a unit vector. Under mirroring the normal is
    /// mapped geometrically, i.e. it keeps pointing out of the mirrored
    /// surface.
    pub fn normal(&self, n: Vec3) -> Vec3 {
        let m = self.0.matrix3;
        let it = m.inverse().transpose();
        (it * n).normalize()
    }

    /// Determinant of the linear part.
    #[inline]
    pub fn det(&self) -> f64 {
        self.0.matrix3.determinant()
    }

    /// Does the transform flip handedness?
    #[inline]
    pub fn is_mirroring(&self) -> bool {
        self.det() < 0.0
    }

    /// Is the transform a rigid motion possibly with a reflection
    /// (orthonormal linear part)?
    pub fn is_orthonormal(&self, eps: f64) -> bool {
        let m = self.0.matrix3;
        let i = m.transpose() * m;
        (i - DMat3::IDENTITY)
            .to_cols_array()
            .iter()
            .all(|v| v.abs() <= eps)
    }

    /// Is the transform a proper rigid motion (rotation + translation)?
    pub fn is_rigid(&self, eps: f64) -> bool {
        self.is_orthonormal(eps) && self.det() > 0.0
    }

    /// Uniform scale factor of the linear part (cube root of |det|).
    pub fn scale_factor(&self) -> f64 {
        self.det().abs().cbrt()
    }

    /// Composition `self ∘ other` (apply `other` first).
    #[inline]
    pub fn then_after(&self, other: &Transform) -> Transform {
        Transform(self.0 * other.0)
    }
}

impl Mul for Transform {
    type Output = Transform;
    /// `a * b` applies `b` first, then `a`.
    fn mul(self, rhs: Transform) -> Transform {
        Transform(self.0 * rhs.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tolerance;
    use std::f64::consts::FRAC_PI_2;

    #[test]
    fn rotation_about_axis() {
        let tol = Tolerance::default();
        let t = Transform::rotation_about(Vec3::new(1.0, 0.0, 0.0), Vec3::Z, FRAC_PI_2);
        let p = t.point(Vec3::new(2.0, 0.0, 0.0));
        assert!(tol.pt_eq(p, Vec3::new(1.0, 1.0, 0.0)));
        assert!(t.is_rigid(1e-12));
        assert!(!t.is_mirroring());
        let back = t.inverse().point(p);
        assert!(tol.pt_eq(back, Vec3::new(2.0, 0.0, 0.0)));
    }

    #[test]
    fn mirror() {
        let tol = Tolerance::default();
        let plane = Plane::new(Vec3::new(0.0, 0.0, 1.0), Vec3::Z);
        let t = Transform::mirror(&plane);
        assert!(t.is_mirroring());
        assert!(t.is_orthonormal(1e-12));
        assert!(tol.pt_eq(t.point(Vec3::new(1.0, 2.0, 3.0)), Vec3::new(1.0, 2.0, -1.0)));
        // A normal pointing +Z maps to -Z under the mirror.
        assert!(tol.dir_eq(t.normal(Vec3::Z), -Vec3::Z));
        assert!(tol.dir_eq(t.normal(Vec3::X), Vec3::X));
    }

    #[test]
    fn normals_under_scale() {
        let tol = Tolerance::default();
        let t = Transform(DAffine3::from_scale(Vec3::new(2.0, 1.0, 1.0)));
        let n = Vec3::new(1.0, 1.0, 0.0).normalize();
        let tn = t.normal(n);
        // Tangent (−1, 1, 0) scales to (−2, 1, 0); the normal must stay
        // perpendicular to it.
        let tangent = t.vector(Vec3::new(-1.0, 1.0, 0.0));
        assert!(tol.zero(tn.dot(tangent)));
    }
}

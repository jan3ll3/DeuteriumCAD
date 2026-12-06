//! Right-handed orthonormal coordinate frames.

use crate::{DAffine3, DMat3, Plane, Point3, Tolerance, Transform, Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// A right-handed orthonormal frame: an origin plus unit axes `x`, `y`, `z`
/// with `z = x × y`.
///
/// Frames are used for sketch planes, surface parameterisations and local
/// coordinate systems. Points are mapped between frame-local coordinates and
/// world coordinates with [`Frame::to_local`] / [`Frame::to_world`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    /// Origin of the frame in world coordinates.
    pub origin: Point3,
    /// Unit X axis.
    pub x: Vec3,
    /// Unit Y axis.
    pub y: Vec3,
    /// Unit Z axis (`x × y`).
    pub z: Vec3,
}

impl Default for Frame {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Frame {
    /// The world frame.
    pub const IDENTITY: Frame = Frame {
        origin: Vec3::ZERO,
        x: Vec3::X,
        y: Vec3::Y,
        z: Vec3::Z,
    };
    /// Frame of the XY plane (normal +Z).
    pub const XY: Frame = Frame::IDENTITY;
    /// Frame of the YZ plane (normal +X): x = Y, y = Z.
    pub const YZ: Frame = Frame {
        origin: Vec3::ZERO,
        x: Vec3::Y,
        y: Vec3::Z,
        z: Vec3::X,
    };
    /// Frame of the ZX plane (normal +Y): x = Z, y = X.
    pub const ZX: Frame = Frame {
        origin: Vec3::ZERO,
        x: Vec3::Z,
        y: Vec3::X,
        z: Vec3::Y,
    };

    /// Builds a frame from an origin, an X direction and an approximate Y
    /// direction. `y` is re-orthogonalised against `x`. Returns `None` when
    /// the directions are degenerate or parallel.
    pub fn new(origin: Point3, x: Vec3, y_hint: Vec3) -> Option<Self> {
        let x = x.try_normalize()?;
        let z = x.cross(y_hint).try_normalize()?;
        let y = z.cross(x);
        Some(Self { origin, x, y, z })
    }

    /// Builds a frame whose `z` axis is `normal`, choosing `x` with a stable
    /// rule: when the normal is (anti)parallel to world Z, `x` is world X;
    /// otherwise `x` is horizontal (`Z × n`) so that `y` points "up".
    pub fn from_normal(origin: Point3, normal: Vec3) -> Self {
        let z = normal.normalize();
        let x = if z.z.abs() > 1.0 - 1e-9 {
            // World X made perpendicular to the normal: a normal a hair off
            // vertical must not get a skewed frame.
            (Vec3::X - z * z.x).normalize()
        } else {
            Vec3::Z.cross(z).normalize()
        };
        let y = z.cross(x).normalize();
        Self { origin, x, y, z }
    }

    /// Builds a frame with the given `z` axis and a hint for the `x` axis.
    /// Falls back to [`Frame::from_normal`] when the hint is parallel to `z`.
    pub fn from_normal_x(origin: Point3, normal: Vec3, x_hint: Vec3) -> Self {
        let z = normal.normalize();
        let x = x_hint - z * z.dot(x_hint);
        match x.try_normalize() {
            Some(x) => Self {
                origin,
                x,
                y: z.cross(x),
                z,
            },
            None => Self::from_normal(origin, normal),
        }
    }

    /// Frame of a plane using the stable X rule.
    pub fn from_plane(plane: &Plane) -> Self {
        Self::from_normal(plane.origin, plane.normal)
    }

    /// The plane spanned by `x` and `y`.
    #[inline]
    pub fn plane(&self) -> Plane {
        Plane {
            origin: self.origin,
            normal: self.z,
        }
    }

    /// World point of local coordinates.
    #[inline]
    pub fn to_world(&self, local: Vec3) -> Point3 {
        self.origin + self.x * local.x + self.y * local.y + self.z * local.z
    }

    /// Local coordinates of a world point.
    #[inline]
    pub fn to_local(&self, p: Point3) -> Vec3 {
        let d = p - self.origin;
        Vec3::new(d.dot(self.x), d.dot(self.y), d.dot(self.z))
    }

    /// World vector of local vector components.
    #[inline]
    pub fn vec_to_world(&self, v: Vec3) -> Vec3 {
        self.x * v.x + self.y * v.y + self.z * v.z
    }

    /// Local components of a world vector.
    #[inline]
    pub fn vec_to_local(&self, v: Vec3) -> Vec3 {
        Vec3::new(v.dot(self.x), v.dot(self.y), v.dot(self.z))
    }

    /// World point of in-plane coordinates `(u, v)`.
    #[inline]
    pub fn uv_to_world(&self, uv: Vec2) -> Point3 {
        self.origin + self.x * uv.x + self.y * uv.y
    }

    /// In-plane coordinates of a world point (its projection onto the plane).
    #[inline]
    pub fn world_to_uv(&self, p: Point3) -> Vec2 {
        let d = p - self.origin;
        Vec2::new(d.dot(self.x), d.dot(self.y))
    }

    /// In-plane components of a world vector.
    #[inline]
    pub fn vec_to_uv(&self, v: Vec3) -> Vec2 {
        Vec2::new(v.dot(self.x), v.dot(self.y))
    }

    /// World vector of in-plane vector components.
    #[inline]
    pub fn uv_vec_to_world(&self, v: Vec2) -> Vec3 {
        self.x * v.x + self.y * v.y
    }

    /// Rotation matrix whose columns are the axes (local → world).
    #[inline]
    pub fn rotation(&self) -> DMat3 {
        DMat3::from_cols(self.x, self.y, self.z)
    }

    /// Affine map local → world.
    #[inline]
    pub fn to_affine(&self) -> DAffine3 {
        DAffine3::from_mat3_translation(self.rotation(), self.origin)
    }

    /// Transform mapping local coordinates to world coordinates.
    #[inline]
    pub fn to_transform(&self) -> Transform {
        Transform(self.to_affine())
    }

    /// Frame with the same origin and axes but `z` (and `y`) flipped.
    #[inline]
    pub fn flipped(&self) -> Frame {
        Frame {
            origin: self.origin,
            x: self.x,
            y: -self.y,
            z: -self.z,
        }
    }

    /// Applies a transform to the frame (rigid or mirroring; scale is
    /// removed by renormalisation).
    pub fn transformed(&self, t: &Transform) -> Frame {
        let origin = t.point(self.origin);
        let x = t.vector(self.x).normalize();
        let y = t.vector(self.y);
        let y = (y - x * x.dot(y)).normalize();
        let z = x.cross(y);
        Frame { origin, x, y, z }
    }

    /// Checks orthonormality and handedness.
    pub fn is_valid(&self, tol: &Tolerance) -> bool {
        let unit = |v: Vec3| (v.length() - 1.0).abs() <= 1e-9;
        unit(self.x)
            && unit(self.y)
            && unit(self.z)
            && tol.dir_perp(self.x, self.y)
            && tol.dir_eq(self.x.cross(self.y), self.z)
    }

    /// Translates the frame by a world vector.
    #[inline]
    pub fn translated(&self, d: Vec3) -> Frame {
        Frame {
            origin: self.origin + d,
            ..*self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_normal_a_hair_off_vertical_gets_an_orthonormal_frame() {
        let n = Vec3::new(-3.09e-5, 1.3e-5, 1.0).normalize();
        let f = Frame::from_normal(Vec3::ZERO, n);
        assert!(f.x.dot(f.z).abs() < 1e-15, "{f:?}");
        assert!(f.y.dot(f.z).abs() < 1e-15 && f.x.dot(f.y).abs() < 1e-15);
        assert!(f.x.dot(Vec3::X) > 1.0 - 1e-9);
        assert_eq!(Frame::from_normal(Vec3::ZERO, Vec3::Z).x, Vec3::X);
    }

    #[test]
    fn round_trip() {
        let tol = Tolerance::default();
        let f = Frame::from_normal(Vec3::new(1.0, 2.0, 3.0), Vec3::new(1.0, 1.0, 0.5));
        assert!(f.is_valid(&tol));
        let p = Vec3::new(-4.0, 2.5, 7.0);
        let l = f.to_local(p);
        assert!(tol.pt_eq(f.to_world(l), p));
        let uv = f.world_to_uv(p);
        assert!(f.plane().contains(f.uv_to_world(uv), &tol));
        let a = f.to_affine();
        assert!(tol.pt_eq(a.transform_point3(l), p));
    }

    #[test]
    fn stable_axes() {
        let f = Frame::from_normal(Vec3::ZERO, Vec3::Z);
        assert_eq!(f, Frame::IDENTITY);
        let tol = Tolerance::default();
        let f = Frame::from_normal(Vec3::ZERO, -Vec3::Z);
        assert_eq!(f.x, Vec3::X);
        assert!(tol.dir_eq(f.y, -Vec3::Y));
        // A vertical wall: x is horizontal, y is up.
        let f = Frame::from_normal(Vec3::ZERO, Vec3::X);
        assert!(tol.dir_eq(f.x, Vec3::Y));
        assert!(tol.dir_eq(f.y, Vec3::Z));
        assert!(Frame::YZ.is_valid(&Tolerance::default()));
        assert!(Frame::ZX.is_valid(&Tolerance::default()));
    }
}

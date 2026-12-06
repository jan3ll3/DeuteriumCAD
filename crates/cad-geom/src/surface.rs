//! Surfaces: analytic primitives and NURBS.
//!
//! Every surface has a parameterisation `S(u, v)`, first and second partial
//! derivatives, and a geometric unit normal `S_u × S_v` which for the closed
//! primitives (cylinder, cone, sphere, torus) points outward. Faces in the
//! B-rep carry a separate orientation flag relative to this normal.

use crate::curve3::{Circle3, Curve3, Line3};
use crate::nurbs::{Nurbs, NurbsSurface};
use cad_math::{
    Aabb3, DAffine2, Frame, Interval, Plane, Point3, Tolerance, Transform, Vec2, Vec3, wrap_tau,
};
use serde::{Deserialize, Serialize};
use std::f64::consts::{FRAC_PI_2, TAU};

/// The seed grid of a B-spline surface's closest-point search, built on
/// first use by [`Surface::closest_point_near_in`] and reused for every
/// later point on the same surface. One per surface and thread.
#[derive(Debug, Default)]
pub struct SeedGrid(std::cell::OnceCell<Vec<(f64, f64, Point3)>>);

/// Plane `S(u,v) = origin + u·x + v·y`, normal `z`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaneSurface {
    /// Frame of the plane.
    pub frame: Frame,
}

/// Right circular cylinder `S(u,v) = o + r(cos u·x + sin u·y) + v·z`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cylinder {
    /// Axis frame (`z` is the axis).
    pub frame: Frame,
    /// Radius.
    pub radius: f64,
}

/// Right circular cone `S(u,v) = o + (r + v·tan α)(cos u·x + sin u·y) + v·z`
/// where `r` is the radius at `v = 0` and `α` the half angle (signed:
/// positive widens with increasing `v`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cone {
    /// Axis frame.
    pub frame: Frame,
    /// Radius at `v = 0`.
    pub radius: f64,
    /// Half angle in radians, `|α| < π/2`.
    pub half_angle: f64,
}

/// Sphere `S(u,v) = c + R(cos v cos u·x + cos v sin u·y + sin v·z)`,
/// `u ∈ [0, 2π)`, `v ∈ [-π/2, π/2]`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sphere {
    /// Centre frame.
    pub frame: Frame,
    /// Radius.
    pub radius: f64,
}

/// Torus `S(u,v) = c + (R + r cos v)(cos u·x + sin u·y) + r sin v·z`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Torus {
    /// Centre frame (`z` is the axis).
    pub frame: Frame,
    /// Major radius `R`.
    pub major: f64,
    /// Minor radius `r`.
    pub minor: f64,
}

/// A surface.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Surface {
    /// Plane.
    Plane(PlaneSurface),
    /// Cylinder.
    Cylinder(Cylinder),
    /// Cone.
    Cone(Cone),
    /// Sphere.
    Sphere(Sphere),
    /// Torus.
    Torus(Torus),
    /// NURBS surface.
    BSpline(NurbsSurface),
}

/// Surface point and partial derivatives up to second order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfDerivs {
    /// Point.
    pub p: Point3,
    /// `∂S/∂u`.
    pub du: Vec3,
    /// `∂S/∂v`.
    pub dv: Vec3,
    /// `∂²S/∂u²`.
    pub duu: Vec3,
    /// `∂²S/∂u∂v`.
    pub duv: Vec3,
    /// `∂²S/∂v²`.
    pub dvv: Vec3,
}

impl SurfDerivs {
    /// Unit normal `du × dv` (zero at singular points).
    #[inline]
    pub fn normal(&self) -> Vec3 {
        self.du.cross(self.dv).normalize_or_zero()
    }
}

/// Result of transforming a surface: the new surface, the map from old
/// `(u, v)` to new `(u, v)` and whether the geometric normal flipped
/// relative to the mapped old normal.
#[derive(Clone, Debug, PartialEq)]
pub struct TransformedSurface {
    /// Transformed surface.
    pub surface: Surface,
    /// Affine map applied to parameters.
    pub uv_map: DAffine2,
    /// True when `transform.normal(old_normal) == -new_normal`.
    pub normal_flipped: bool,
}

/// Kind tag used for matching surface pairs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SurfaceKind {
    /// Plane.
    Plane,
    /// Cylinder.
    Cylinder,
    /// Cone.
    Cone,
    /// Sphere.
    Sphere,
    /// Torus.
    Torus,
    /// NURBS.
    BSpline,
}

#[inline]
fn radial(frame: &Frame, u: f64) -> Vec3 {
    frame.x * u.cos() + frame.y * u.sin()
}
#[inline]
fn radial_perp(frame: &Frame, u: f64) -> Vec3 {
    -frame.x * u.sin() + frame.y * u.cos()
}

impl Surface {
    /// Plane from a frame.
    pub fn plane(frame: Frame) -> Self {
        Surface::Plane(PlaneSurface { frame })
    }
    /// Plane from a [`Plane`] with the stable frame rule.
    pub fn from_plane(plane: &Plane) -> Self {
        Surface::Plane(PlaneSurface {
            frame: plane.frame(),
        })
    }
    /// Cylinder.
    pub fn cylinder(frame: Frame, radius: f64) -> Self {
        Surface::Cylinder(Cylinder { frame, radius })
    }
    /// Cone.
    pub fn cone(frame: Frame, radius: f64, half_angle: f64) -> Self {
        Surface::Cone(Cone {
            frame,
            radius,
            half_angle,
        })
    }
    /// Sphere.
    pub fn sphere(frame: Frame, radius: f64) -> Self {
        Surface::Sphere(Sphere { frame, radius })
    }
    /// Torus.
    pub fn torus(frame: Frame, major: f64, minor: f64) -> Self {
        Surface::Torus(Torus {
            frame,
            major,
            minor,
        })
    }

    /// Kind tag.
    pub fn kind(&self) -> SurfaceKind {
        match self {
            Surface::Plane(_) => SurfaceKind::Plane,
            Surface::Cylinder(_) => SurfaceKind::Cylinder,
            Surface::Cone(_) => SurfaceKind::Cone,
            Surface::Sphere(_) => SurfaceKind::Sphere,
            Surface::Torus(_) => SurfaceKind::Torus,
            Surface::BSpline(_) => SurfaceKind::BSpline,
        }
    }

    /// The frame of an analytic surface.
    pub fn frame(&self) -> Option<&Frame> {
        match self {
            Surface::Plane(s) => Some(&s.frame),
            Surface::Cylinder(s) => Some(&s.frame),
            Surface::Cone(s) => Some(&s.frame),
            Surface::Sphere(s) => Some(&s.frame),
            Surface::Torus(s) => Some(&s.frame),
            Surface::BSpline(_) => None,
        }
    }

    /// Point at `(u, v)`.
    pub fn eval(&self, u: f64, v: f64) -> Point3 {
        match self {
            Surface::Plane(s) => s.frame.origin + s.frame.x * u + s.frame.y * v,
            Surface::Cylinder(s) => s.frame.origin + radial(&s.frame, u) * s.radius + s.frame.z * v,
            Surface::Cone(s) => {
                let rho = s.radius + v * s.half_angle.tan();
                s.frame.origin + radial(&s.frame, u) * rho + s.frame.z * v
            }
            Surface::Sphere(s) => {
                s.frame.origin + (radial(&s.frame, u) * v.cos() + s.frame.z * v.sin()) * s.radius
            }
            Surface::Torus(s) => {
                let rho = s.major + s.minor * v.cos();
                s.frame.origin + radial(&s.frame, u) * rho + s.frame.z * (s.minor * v.sin())
            }
            Surface::BSpline(s) => s.eval(u, v),
        }
    }

    /// Point and derivatives at `(u, v)`.
    pub fn derivs(&self, u: f64, v: f64) -> SurfDerivs {
        match self {
            Surface::Plane(s) => SurfDerivs {
                p: s.frame.origin + s.frame.x * u + s.frame.y * v,
                du: s.frame.x,
                dv: s.frame.y,
                duu: Vec3::ZERO,
                duv: Vec3::ZERO,
                dvv: Vec3::ZERO,
            },
            Surface::Cylinder(s) => {
                let e = radial(&s.frame, u);
                let ep = radial_perp(&s.frame, u);
                SurfDerivs {
                    p: s.frame.origin + e * s.radius + s.frame.z * v,
                    du: ep * s.radius,
                    dv: s.frame.z,
                    duu: -e * s.radius,
                    duv: Vec3::ZERO,
                    dvv: Vec3::ZERO,
                }
            }
            Surface::Cone(s) => {
                let ta = s.half_angle.tan();
                let rho = s.radius + v * ta;
                let e = radial(&s.frame, u);
                let ep = radial_perp(&s.frame, u);
                SurfDerivs {
                    p: s.frame.origin + e * rho + s.frame.z * v,
                    du: ep * rho,
                    dv: e * ta + s.frame.z,
                    duu: -e * rho,
                    duv: ep * ta,
                    dvv: Vec3::ZERO,
                }
            }
            Surface::Sphere(s) => {
                let e = radial(&s.frame, u);
                let ep = radial_perp(&s.frame, u);
                let (sv, cv) = v.sin_cos();
                let r = s.radius;
                SurfDerivs {
                    p: s.frame.origin + (e * cv + s.frame.z * sv) * r,
                    du: ep * (r * cv),
                    dv: (-e * sv + s.frame.z * cv) * r,
                    duu: -e * (r * cv),
                    duv: -ep * (r * sv),
                    dvv: -(e * cv + s.frame.z * sv) * r,
                }
            }
            Surface::Torus(s) => {
                let e = radial(&s.frame, u);
                let ep = radial_perp(&s.frame, u);
                let (sv, cv) = v.sin_cos();
                let rho = s.major + s.minor * cv;
                SurfDerivs {
                    p: s.frame.origin + e * rho + s.frame.z * (s.minor * sv),
                    du: ep * rho,
                    dv: -e * (s.minor * sv) + s.frame.z * (s.minor * cv),
                    duu: -e * rho,
                    duv: -ep * (s.minor * sv),
                    dvv: -e * (s.minor * cv) - s.frame.z * (s.minor * sv),
                }
            }
            Surface::BSpline(s) => {
                let d = s.derivs(u, v, 2);
                SurfDerivs {
                    p: d[0][0],
                    du: d[1][0],
                    dv: d[0][1],
                    duu: d[2][0],
                    duv: d[1][1],
                    dvv: d[0][2],
                }
            }
        }
    }

    /// Unit normal at `(u, v)`; outward for closed primitives.
    pub fn normal(&self, u: f64, v: f64) -> Vec3 {
        match self {
            Surface::Plane(s) => s.frame.z,
            Surface::Cylinder(s) => radial(&s.frame, u),
            Surface::Cone(s) => {
                let (sa, ca) = s.half_angle.sin_cos();
                radial(&s.frame, u) * ca - s.frame.z * sa
            }
            Surface::Sphere(s) => radial(&s.frame, u) * v.cos() + s.frame.z * v.sin(),
            Surface::Torus(s) => radial(&s.frame, u) * v.cos() + s.frame.z * v.sin(),
            Surface::BSpline(s) => s.normal(u, v),
        }
    }

    /// Parameter domains (`±∞` for unbounded directions).
    pub fn domain(&self) -> (Interval, Interval) {
        let inf = Interval::raw(f64::NEG_INFINITY, f64::INFINITY);
        match self {
            Surface::Plane(_) => (inf, inf),
            Surface::Cylinder(_) => (Interval::raw(0.0, TAU), inf),
            Surface::Cone(s) => {
                let ta = s.half_angle.tan();
                let v = if ta.abs() < 1e-15 {
                    inf
                } else {
                    let apex = -s.radius / ta;
                    if ta > 0.0 {
                        Interval::raw(apex, f64::INFINITY)
                    } else {
                        Interval::raw(f64::NEG_INFINITY, apex)
                    }
                };
                (Interval::raw(0.0, TAU), v)
            }
            Surface::Sphere(_) => (
                Interval::raw(0.0, TAU),
                Interval::raw(-FRAC_PI_2, FRAC_PI_2),
            ),
            Surface::Torus(_) => (Interval::raw(0.0, TAU), Interval::raw(0.0, TAU)),
            Surface::BSpline(s) => s.domain(),
        }
    }

    /// Period in `u`, if periodic.
    pub fn period_u(&self) -> Option<f64> {
        match self {
            Surface::Cylinder(_) | Surface::Cone(_) | Surface::Sphere(_) | Surface::Torus(_) => {
                Some(TAU)
            }
            _ => None,
        }
    }

    /// Period in `v`, if periodic.
    pub fn period_v(&self) -> Option<f64> {
        match self {
            Surface::Torus(_) => Some(TAU),
            _ => None,
        }
    }

    /// Parameters of the closest point on the surface to `p`.
    pub fn closest_point(&self, p: Point3) -> (f64, f64) {
        match self {
            Surface::Plane(s) => {
                let d = p - s.frame.origin;
                (d.dot(s.frame.x), d.dot(s.frame.y))
            }
            Surface::Cylinder(s) => {
                let l = s.frame.to_local(p);
                (wrap_tau(l.y.atan2(l.x)), l.z)
            }
            Surface::Cone(s) => {
                let l = s.frame.to_local(p);
                let u = wrap_tau(l.y.atan2(l.x));
                let rho = (l.x * l.x + l.y * l.y).sqrt();
                let (sa, ca) = s.half_angle.sin_cos();
                let t = (rho - s.radius) * sa + l.z * ca;
                let v = t * ca;
                let (_, dv) = self.domain();
                (u, dv.clamp(v))
            }
            Surface::Sphere(s) => {
                let l = s.frame.to_local(p);
                let rho = (l.x * l.x + l.y * l.y).sqrt();
                let u = if rho == 0.0 {
                    0.0
                } else {
                    wrap_tau(l.y.atan2(l.x))
                };
                (u, l.z.atan2(rho))
            }
            Surface::Torus(s) => {
                let l = s.frame.to_local(p);
                let rho = (l.x * l.x + l.y * l.y).sqrt();
                let u = if rho == 0.0 {
                    0.0
                } else {
                    wrap_tau(l.y.atan2(l.x))
                };
                (u, wrap_tau(l.z.atan2(rho - s.major)))
            }
            Surface::BSpline(s) => s.closest_point(p),
        }
    }

    /// Like [`Surface::closest_point`] but chooses the periodic branch
    /// closest to `hint` so that consecutive samples stay continuous
    /// across seams.
    pub fn closest_point_near(&self, p: Point3, hint: Vec2) -> Vec2 {
        self.closest_point_near_in(p, hint, &SeedGrid::default())
    }

    /// [`Surface::closest_point_near`] from a hint known to be on the right
    /// part of the surface (a neighbouring point of a curve already tracked
    /// with the global fallback): a B-spline surface is searched from the
    /// hint only.
    pub fn closest_point_from(&self, p: Point3, hint: Vec2) -> Vec2 {
        if let Surface::BSpline(n) = self {
            let (u, v) = n.closest_point_seeded(p, (hint.x, hint.y));
            return Vec2::new(u, v);
        }
        self.closest_point_near(p, hint)
    }

    /// [`Surface::closest_point_near`] for many points on one surface: the
    /// global search of a B-spline surface is seeded from `grid`, built on
    /// first use and kept (the same results, at a fraction of the cost).
    pub fn closest_point_near_in(&self, p: Point3, hint: Vec2, grid: &SeedGrid) -> Vec2 {
        if let Surface::BSpline(n) = self {
            // Track locally from the hint; fall back to the global search
            // when the local branch is clearly worse.
            let local = n.closest_point_seeded(p, (hint.x, hint.y));
            let dl = n.eval(local.0, local.1).distance(p);
            // The local point wins whenever dl <= dg + 1e-6 (1 + dg), which
            // holds for any dg >= 0 once dl <= 1e-6: a point on the surface
            // needs no global search (it was most of the import time of
            // B-spline parts).
            if dl <= 1e-6 {
                return Vec2::new(local.0, local.1);
            }
            let global = n.closest_point_in(p, grid.0.get_or_init(|| n.seed_grid()));
            let dg = n.eval(global.0, global.1).distance(p);
            return if dl <= dg + 1e-6 * (1.0 + dg) {
                Vec2::new(local.0, local.1)
            } else {
                Vec2::new(global.0, global.1)
            };
        }
        let (mut u, mut v) = self.closest_point(p);
        if let Some(pu) = self.period_u() {
            u = nearest_branch(u, hint.x, pu);
        }
        if let Some(pv) = self.period_v() {
            v = nearest_branch(v, hint.y, pv);
        }
        Vec2::new(u, v)
    }

    /// Signed implicit distance for analytic surfaces: positive on the
    /// normal side (outside closed primitives). `None` for NURBS.
    pub fn implicit(&self, p: Point3) -> Option<f64> {
        match self {
            Surface::Plane(s) => Some((p - s.frame.origin).dot(s.frame.z)),
            Surface::Cylinder(s) => {
                let l = s.frame.to_local(p);
                Some((l.x * l.x + l.y * l.y).sqrt() - s.radius)
            }
            Surface::Cone(s) => {
                let l = s.frame.to_local(p);
                let rho = (l.x * l.x + l.y * l.y).sqrt();
                let (sa, ca) = s.half_angle.sin_cos();
                Some((rho - s.radius) * ca - l.z * sa)
            }
            Surface::Sphere(s) => Some(p.distance(s.frame.origin) - s.radius),
            Surface::Torus(s) => {
                let l = s.frame.to_local(p);
                let rho = (l.x * l.x + l.y * l.y).sqrt();
                Some(((rho - s.major).powi(2) + l.z * l.z).sqrt() - s.minor)
            }
            Surface::BSpline(_) => None,
        }
    }

    /// Distance from `p` to the surface (unsigned).
    pub fn distance(&self, p: Point3) -> f64 {
        if let Some(d) = self.implicit(p) {
            return d.abs();
        }
        let (u, v) = self.closest_point(p);
        self.eval(u, v).distance(p)
    }

    /// The plane of a planar surface.
    pub fn as_plane(&self) -> Option<Plane> {
        match self {
            Surface::Plane(s) => Some(s.frame.plane()),
            _ => None,
        }
    }

    /// Iso-parametric curve at constant `u` (parameterised by `v` for the
    /// analytic surfaces except the cone, whose generator is parameterised
    /// by arc length).
    pub fn iso_u(&self, u: f64) -> Curve3 {
        match self {
            Surface::Plane(s) => Curve3::Line(Line3 {
                origin: s.frame.origin + s.frame.x * u,
                dir: s.frame.y,
            }),
            Surface::Cylinder(s) => Curve3::Line(Line3 {
                origin: s.frame.origin + radial(&s.frame, u) * s.radius,
                dir: s.frame.z,
            }),
            Surface::Cone(s) => {
                let e = radial(&s.frame, u);
                let dir = (e * s.half_angle.tan() + s.frame.z).normalize();
                Curve3::Line(Line3 {
                    origin: s.frame.origin + e * s.radius,
                    dir,
                })
            }
            Surface::Sphere(s) => {
                let e = radial(&s.frame, u);
                Curve3::Circle(Circle3 {
                    frame: Frame {
                        origin: s.frame.origin,
                        x: e,
                        y: s.frame.z,
                        z: e.cross(s.frame.z),
                    },
                    radius: s.radius,
                })
            }
            Surface::Torus(s) => {
                let e = radial(&s.frame, u);
                Curve3::Circle(Circle3 {
                    frame: Frame {
                        origin: s.frame.origin + e * s.major,
                        x: e,
                        y: s.frame.z,
                        z: e.cross(s.frame.z),
                    },
                    radius: s.minor,
                })
            }
            Surface::BSpline(s) => {
                let (_, dv) = s.domain();
                let n = (s.nv * 4).max(8);
                let pts: Vec<Point3> = (0..=n)
                    .map(|i| s.eval(u, dv.lerp(i as f64 / n as f64)))
                    .collect();
                let params: Vec<f64> = (0..=n).map(|i| dv.lerp(i as f64 / n as f64)).collect();
                Curve3::BSpline(
                    Nurbs::interpolate_with_params(&pts, &params, 3)
                        .unwrap_or_else(|_| Nurbs::clamped_uniform(1, &[pts[0], pts[n]]).unwrap()),
                )
            }
        }
    }

    /// Iso-parametric curve at constant `v`, parameterised by `u`.
    pub fn iso_v(&self, v: f64) -> Curve3 {
        match self {
            Surface::Plane(s) => Curve3::Line(Line3 {
                origin: s.frame.origin + s.frame.y * v,
                dir: s.frame.x,
            }),
            Surface::Cylinder(s) => Curve3::Circle(Circle3 {
                frame: Frame {
                    origin: s.frame.origin + s.frame.z * v,
                    ..s.frame
                },
                radius: s.radius,
            }),
            Surface::Cone(s) => Curve3::Circle(Circle3 {
                frame: Frame {
                    origin: s.frame.origin + s.frame.z * v,
                    ..s.frame
                },
                radius: s.radius + v * s.half_angle.tan(),
            }),
            Surface::Sphere(s) => Curve3::Circle(Circle3 {
                frame: Frame {
                    origin: s.frame.origin + s.frame.z * (s.radius * v.sin()),
                    ..s.frame
                },
                radius: s.radius * v.cos(),
            }),
            Surface::Torus(s) => Curve3::Circle(Circle3 {
                frame: Frame {
                    origin: s.frame.origin + s.frame.z * (s.minor * v.sin()),
                    ..s.frame
                },
                radius: s.major + s.minor * v.cos(),
            }),
            Surface::BSpline(s) => {
                let (du, _) = s.domain();
                let n = (s.nu * 4).max(8);
                let pts: Vec<Point3> = (0..=n)
                    .map(|i| s.eval(du.lerp(i as f64 / n as f64), v))
                    .collect();
                let params: Vec<f64> = (0..=n).map(|i| du.lerp(i as f64 / n as f64)).collect();
                Curve3::BSpline(
                    Nurbs::interpolate_with_params(&pts, &params, 3)
                        .unwrap_or_else(|_| Nurbs::clamped_uniform(1, &[pts[0], pts[n]]).unwrap()),
                )
            }
        }
    }

    /// Bounding box of the surface over a parameter rectangle (sampled and
    /// padded; conservative for reasonable sample counts).
    pub fn bbox(&self, u: Interval, v: Interval) -> Aabb3 {
        let n = 24;
        let mut b = Aabb3::EMPTY;
        let (ud, vd) = self.domain();
        let ui = clamp_finite(u, ud);
        let vi = clamp_finite(v, vd);
        for i in 0..=n {
            for j in 0..=n {
                b.add_point(self.eval(ui.lerp(i as f64 / n as f64), vi.lerp(j as f64 / n as f64)));
            }
        }
        // Pad by the maximum sagitta for curved surfaces.
        let r = match self {
            Surface::Plane(_) => 0.0,
            Surface::Cylinder(s) => s.radius,
            Surface::Cone(s) => (s.radius + vi.t0 * s.half_angle.tan())
                .abs()
                .max((s.radius + vi.t1 * s.half_angle.tan()).abs()),
            Surface::Sphere(s) => s.radius,
            Surface::Torus(s) => s.major + s.minor,
            Surface::BSpline(_) => {
                return b.union(&b).expanded(0.0).union(&match self {
                    Surface::BSpline(s) => s.bbox(),
                    _ => Aabb3::EMPTY,
                });
            }
        };
        let step = (ui.length().max(vi.length()) / n as f64).min(TAU);
        b.expanded(r * (1.0 - (step / 2.0).cos()) + 1e-9)
    }

    /// Applies a transform (rigid, uniform scale or mirror).
    pub fn transformed(&self, t: &Transform) -> TransformedSurface {
        let s = t.scale_factor();
        let mirror = t.is_mirroring();
        let map_frame = |f: &Frame| -> Frame {
            let origin = t.point(f.origin);
            let x = t.vector(f.x).normalize();
            let z = t.vector(f.z).normalize();
            let y = if mirror {
                z.cross(x)
            } else {
                t.vector(f.y).normalize()
            };
            Frame {
                origin,
                x,
                y,
                z: x.cross(y),
            }
        };
        let flip_u = if mirror {
            DAffine2::from_scale(Vec2::new(-1.0, 1.0))
        } else {
            DAffine2::IDENTITY
        };
        match self {
            Surface::Plane(p) => {
                let frame = map_frame(&p.frame);
                let uv_map = if mirror {
                    DAffine2::from_scale(Vec2::new(s, -s))
                } else {
                    DAffine2::from_scale(Vec2::new(s, s))
                };
                TransformedSurface {
                    surface: Surface::Plane(PlaneSurface { frame }),
                    uv_map,
                    normal_flipped: false,
                }
            }
            Surface::Cylinder(c) => TransformedSurface {
                surface: Surface::Cylinder(Cylinder {
                    frame: map_frame(&c.frame),
                    radius: c.radius * s,
                }),
                uv_map: DAffine2::from_scale(Vec2::new(1.0, s)) * flip_u,
                normal_flipped: false,
            },
            Surface::Cone(c) => TransformedSurface {
                surface: Surface::Cone(Cone {
                    frame: map_frame(&c.frame),
                    radius: c.radius * s,
                    half_angle: c.half_angle,
                }),
                uv_map: DAffine2::from_scale(Vec2::new(1.0, s)) * flip_u,
                normal_flipped: false,
            },
            Surface::Sphere(c) => TransformedSurface {
                surface: Surface::Sphere(Sphere {
                    frame: map_frame(&c.frame),
                    radius: c.radius * s,
                }),
                uv_map: flip_u,
                normal_flipped: false,
            },
            Surface::Torus(c) => TransformedSurface {
                surface: Surface::Torus(Torus {
                    frame: map_frame(&c.frame),
                    major: c.major * s,
                    minor: c.minor * s,
                }),
                uv_map: flip_u,
                normal_flipped: false,
            },
            Surface::BSpline(n) => TransformedSurface {
                surface: Surface::BSpline(n.transformed(t)),
                uv_map: DAffine2::IDENTITY,
                normal_flipped: mirror,
            },
        }
    }

    /// Are two surfaces the same point set with the same normal
    /// orientation (within tolerance)? Used to detect coincident faces.
    pub fn same_as(&self, other: &Surface, tol: &Tolerance) -> bool {
        match (self, other) {
            (Surface::Plane(a), Surface::Plane(b)) => {
                a.frame.plane().is_same_oriented(&b.frame.plane(), tol)
            }
            (Surface::Cylinder(a), Surface::Cylinder(b)) => {
                tol.dir_parallel(a.frame.z, b.frame.z)
                    && tol.eq(a.radius, b.radius)
                    && Line3 {
                        origin: a.frame.origin,
                        dir: a.frame.z,
                    }
                    .distance(b.frame.origin)
                        <= tol.linear
            }
            (Surface::Cone(a), Surface::Cone(b)) => {
                if !tol.dir_eq(
                    a.frame.z * a.half_angle.signum(),
                    b.frame.z * b.half_angle.signum(),
                ) {
                    return false;
                }
                if !tol.angle_eq(a.half_angle.abs(), b.half_angle.abs()) {
                    return false;
                }
                // Same apex
                let apex = |c: &Cone| c.frame.origin - c.frame.z * (c.radius / c.half_angle.tan());
                if a.half_angle.tan().abs() < 1e-12 {
                    return false;
                }
                tol.pt_eq(apex(a), apex(b))
            }
            (Surface::Sphere(a), Surface::Sphere(b)) => {
                tol.pt_eq(a.frame.origin, b.frame.origin) && tol.eq(a.radius, b.radius)
            }
            (Surface::Torus(a), Surface::Torus(b)) => {
                tol.pt_eq(a.frame.origin, b.frame.origin)
                    && tol.dir_parallel(a.frame.z, b.frame.z)
                    && tol.eq(a.major, b.major)
                    && tol.eq(a.minor, b.minor)
            }
            _ => false,
        }
    }

    /// Is the surface singular (zero radius, degenerate frame)?
    pub fn is_degenerate(&self, tol: &Tolerance) -> bool {
        match self {
            Surface::Plane(_) => false,
            Surface::Cylinder(s) => s.radius <= tol.linear,
            Surface::Cone(s) => s.half_angle.abs() >= FRAC_PI_2 - tol.angular,
            Surface::Sphere(s) => s.radius <= tol.linear,
            Surface::Torus(s) => s.minor <= tol.linear || s.major < 0.0,
            Surface::BSpline(s) => s.bbox().diagonal() <= tol.linear,
        }
    }
}

fn nearest_branch(x: f64, hint: f64, period: f64) -> f64 {
    let k = ((hint - x) / period).round();
    x + k * period
}

fn clamp_finite(iv: Interval, dom: Interval) -> Interval {
    let fin = |x: f64, fallback: f64| if x.is_finite() { x } else { fallback };
    let t0 = fin(iv.t0, fin(dom.t0, -1.0));
    let t1 = fin(iv.t1, fin(dom.t1, 1.0));
    Interval::new(dom.clamp(t0), dom.clamp(t1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surfaces() -> Vec<Surface> {
        let f = Frame::from_normal(Vec3::new(1.0, -2.0, 0.5), Vec3::new(0.2, 0.3, 1.0));
        vec![
            Surface::plane(f),
            Surface::cylinder(f, 2.0),
            Surface::cone(f, 2.0, 0.4),
            Surface::sphere(f, 2.0),
            Surface::torus(f, 3.0, 1.0),
            Surface::BSpline(NurbsSurface::bilinear(
                Vec3::ZERO,
                Vec3::new(2.0, 0.0, 0.5),
                Vec3::new(0.0, 3.0, 0.0),
                Vec3::new(2.0, 3.0, 1.0),
            )),
        ]
    }

    #[test]
    fn derivatives_match_finite_differences() {
        for s in surfaces() {
            let (u, v) = (0.7, 0.3);
            let d = s.derivs(u, v);
            let h = 1e-6;
            let du = (s.eval(u + h, v) - s.eval(u - h, v)) / (2.0 * h);
            let dv = (s.eval(u, v + h) - s.eval(u, v - h)) / (2.0 * h);
            assert!(d.du.distance(du) < 1e-6, "{:?} du", s.kind());
            assert!(d.dv.distance(dv) < 1e-6, "{:?} dv", s.kind());
            let duu = (s.eval(u + h, v) - s.eval(u, v) * 2.0 + s.eval(u - h, v)) / (h * h);
            let dvv = (s.eval(u, v + h) - s.eval(u, v) * 2.0 + s.eval(u, v - h)) / (h * h);
            let duv = (s.eval(u + h, v + h) - s.eval(u + h, v - h) - s.eval(u - h, v + h)
                + s.eval(u - h, v - h))
                / (4.0 * h * h);
            assert!(
                d.duu.distance(duu) < 1e-3,
                "{:?} duu {:?} {:?}",
                s.kind(),
                d.duu,
                duu
            );
            assert!(d.dvv.distance(dvv) < 1e-3, "{:?} dvv", s.kind());
            assert!(d.duv.distance(duv) < 1e-3, "{:?} duv", s.kind());
            assert!(d.p.distance(s.eval(u, v)) < 1e-12);
            // Normal agrees with du × dv
            let n = s.normal(u, v);
            assert!(
                n.distance(d.normal()) < 1e-9,
                "{:?} normal {:?} vs {:?}",
                s.kind(),
                n,
                d.normal()
            );
        }
    }

    #[test]
    fn closest_point_round_trip() {
        let tol = Tolerance::default();
        for s in surfaces() {
            for &(u, v) in &[(0.3, 0.2), (2.5, 0.8), (5.9, -0.3)] {
                let (ud, vd) = s.domain();
                let u = if ud.t1.is_finite() { ud.clamp(u) } else { u };
                let v = if vd.t1.is_finite() && vd.t0.is_finite() {
                    vd.clamp(v)
                } else {
                    v.max(vd.t0 + 0.1)
                };
                let p = s.eval(u, v);
                let (cu, cv) = s.closest_point(p);
                assert!(
                    tol.pt_eq(s.eval(cu, cv), p),
                    "{:?} ({u},{v}) -> ({cu},{cv})",
                    s.kind()
                );
                // Implicit distance of a point pushed along the normal
                if let Some(d) = s.implicit(p + s.normal(u, v) * 0.5) {
                    assert!((d - 0.5).abs() < 1e-9, "{:?} implicit {d}", s.kind());
                }
            }
        }
    }

    #[test]
    fn iso_curves_lie_on_surface() {
        for s in surfaces() {
            let (ud, vd) = s.domain();
            let u = if ud.t1.is_finite() { 1.1 } else { 0.4 };
            let v = if vd.t0.is_finite() && vd.t1.is_finite() {
                vd.lerp(0.3)
            } else {
                0.6
            };
            let cu = s.iso_u(u);
            let cv = s.iso_v(v);
            for i in 0..5 {
                let t = i as f64 * 0.37;
                assert!(s.distance(cu.eval(t)) < 1e-9, "{:?} iso_u", s.kind());
                assert!(s.distance(cv.eval(t)) < 1e-9, "{:?} iso_v", s.kind());
            }
            // iso_v parameterised by u: point matches eval(u, v) for analytic
            if !matches!(s, Surface::BSpline(_)) {
                assert!(
                    cv.eval(1.3).distance(s.eval(1.3, v)) < 1e-9,
                    "{:?} iso_v param",
                    s.kind()
                );
            }
        }
    }

    #[test]
    fn transformed_surfaces_map_points() {
        let tol = Tolerance::default();
        let transforms = [
            Transform::rotation_about(Vec3::new(1.0, 1.0, 0.0), Vec3::new(0.0, 1.0, 1.0), 0.8)
                * Transform::scale(1.5),
            Transform::mirror(&Plane::new(
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
            )),
        ];
        for s in surfaces() {
            for t in &transforms {
                let ts = s.transformed(t);
                for &(u, v) in &[(0.3f64, 0.2f64), (2.5, 0.8), (4.0, -0.2)] {
                    let (_, vd) = s.domain();
                    let v = v.max(vd.t0 + 0.05);
                    let p = t.point(s.eval(u, v));
                    let uv = ts.uv_map.transform_point2(Vec2::new(u, v));
                    let q = ts.surface.eval(uv.x, uv.y);
                    assert!(
                        tol.pt_eq(p, q),
                        "{:?} mirror={} p={p:?} q={q:?}",
                        s.kind(),
                        t.is_mirroring()
                    );
                    let n_expected = t.normal(s.normal(u, v));
                    let n_actual = ts.surface.normal(uv.x, uv.y);
                    let n_actual = if ts.normal_flipped {
                        -n_actual
                    } else {
                        n_actual
                    };
                    assert!(
                        tol.dir_eq(n_expected, n_actual),
                        "{:?} normal mirror={}",
                        s.kind(),
                        t.is_mirroring()
                    );
                }
            }
        }
    }

    #[test]
    fn same_surface_detection() {
        let tol = Tolerance::default();
        let f = Frame::IDENTITY;
        let a = Surface::cylinder(f, 2.0);
        let b = Surface::cylinder(Frame::from_normal(Vec3::new(0.0, 0.0, 5.0), -Vec3::Z), 2.0);
        assert!(a.same_as(&b, &tol));
        assert!(!a.same_as(&Surface::cylinder(f, 2.1), &tol));
        assert!(
            Surface::plane(f).same_as(&Surface::plane(Frame::from_normal(Vec3::X, Vec3::Z)), &tol)
        );
        assert!(!Surface::plane(f).same_as(&Surface::plane(f.flipped()), &tol));
    }
}

//! Space curves.

use crate::nurbs::Nurbs;
use crate::tess::{TessTol, adaptive_params};
use cad_math::{Aabb3, Frame, Interval, Plane, Point3, Tolerance, Transform, Vec3, wrap_tau};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

/// Infinite line `origin + t·dir`, unit direction, `t` is arc length.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line3 {
    /// A point on the line.
    pub origin: Point3,
    /// Unit direction.
    pub dir: Vec3,
}

/// Circle in the plane of `frame`, centred at the frame origin, traversed
/// counter-clockwise about the frame's `z`; the parameter is the angle
/// from the frame's `x`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Circle3 {
    /// Centre and orientation.
    pub frame: Frame,
    /// Radius.
    pub radius: f64,
}

/// Ellipse in the plane of `frame` with semi-axes `a` along `x` and `b`
/// along `y`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ellipse3 {
    /// Centre and orientation.
    pub frame: Frame,
    /// Semi-axis along `x`.
    pub a: f64,
    /// Semi-axis along `y`.
    pub b: f64,
}

/// Polyline with parameter equal to the segment index plus the fraction
/// along the segment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Polyline3 {
    /// Vertices.
    pub points: Vec<Point3>,
}

/// A curve in space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Curve3 {
    /// Infinite line.
    Line(Line3),
    /// Full circle.
    Circle(Circle3),
    /// Full ellipse.
    Ellipse(Ellipse3),
    /// NURBS curve.
    BSpline(Nurbs),
    /// Polyline.
    Polyline(Polyline3),
}

impl Line3 {
    /// Line through two points.
    pub fn through(a: Point3, b: Point3) -> Option<Self> {
        Some(Self {
            origin: a,
            dir: (b - a).try_normalize()?,
        })
    }
    /// Point at parameter.
    #[inline]
    pub fn at(&self, t: f64) -> Point3 {
        self.origin + self.dir * t
    }
    /// Parameter of the projection of `p`.
    #[inline]
    pub fn param(&self, p: Point3) -> f64 {
        (p - self.origin).dot(self.dir)
    }
    /// Distance from `p` to the line.
    #[inline]
    pub fn distance(&self, p: Point3) -> f64 {
        (p - self.at(self.param(p))).length()
    }
}

impl Circle3 {
    /// Circle from centre, normal and radius (stable x axis).
    pub fn new(center: Point3, normal: Vec3, radius: f64) -> Self {
        Self {
            frame: Frame::from_normal(center, normal),
            radius,
        }
    }
    /// Point at angle `t`.
    #[inline]
    pub fn at(&self, t: f64) -> Point3 {
        self.frame.uv_to_world(cad_math::unit_at(t) * self.radius)
    }
    /// Angle parameter of the projection of `p` onto the circle plane.
    #[inline]
    pub fn param(&self, p: Point3) -> f64 {
        let uv = self.frame.world_to_uv(p);
        if uv.length_squared() == 0.0 {
            0.0
        } else {
            wrap_tau(uv.y.atan2(uv.x))
        }
    }
    /// Centre.
    #[inline]
    pub fn center(&self) -> Point3 {
        self.frame.origin
    }
    /// Normal.
    #[inline]
    pub fn normal(&self) -> Vec3 {
        self.frame.z
    }
}

impl Ellipse3 {
    /// Point at parameter.
    #[inline]
    pub fn at(&self, t: f64) -> Point3 {
        self.frame
            .uv_to_world(cad_math::Vec2::new(self.a * t.cos(), self.b * t.sin()))
    }
}

impl Polyline3 {
    /// Number of segments.
    #[inline]
    pub fn segments(&self) -> usize {
        self.points.len().saturating_sub(1)
    }
    /// Point at parameter.
    pub fn at(&self, t: f64) -> Point3 {
        let n = self.segments();
        if n == 0 {
            return self.points.first().copied().unwrap_or(Vec3::ZERO);
        }
        let t = t.clamp(0.0, n as f64);
        let i = (t.floor() as usize).min(n - 1);
        self.points[i].lerp(self.points[i + 1], t - i as f64)
    }
}

impl Curve3 {
    /// Line through two points.
    pub fn line_through(a: Point3, b: Point3) -> Option<Self> {
        Line3::through(a, b).map(Curve3::Line)
    }

    /// Line from origin and direction.
    pub fn line(origin: Point3, dir: Vec3) -> Self {
        Curve3::Line(Line3 {
            origin,
            dir: dir.normalize(),
        })
    }

    /// Circle from centre, normal and radius.
    pub fn circle(center: Point3, normal: Vec3, radius: f64) -> Self {
        Curve3::Circle(Circle3::new(center, normal, radius))
    }

    /// Point at `t`.
    pub fn eval(&self, t: f64) -> Point3 {
        match self {
            Curve3::Line(l) => l.at(t),
            Curve3::Circle(c) => c.at(t),
            Curve3::Ellipse(e) => e.at(t),
            Curve3::BSpline(n) => n.eval(t),
            Curve3::Polyline(p) => p.at(t),
        }
    }

    /// First derivative at `t`.
    pub fn deriv(&self, t: f64) -> Vec3 {
        match self {
            Curve3::Line(l) => l.dir,
            Curve3::Circle(c) => c
                .frame
                .uv_vec_to_world(cad_math::Vec2::new(-t.sin(), t.cos()) * c.radius),
            Curve3::Ellipse(e) => e
                .frame
                .uv_vec_to_world(cad_math::Vec2::new(-e.a * t.sin(), e.b * t.cos())),
            Curve3::BSpline(n) => n.deriv(t),
            Curve3::Polyline(p) => {
                let n = p.segments();
                if n == 0 {
                    return Vec3::ZERO;
                }
                let i = (t.floor().max(0.0) as usize).min(n - 1);
                p.points[i + 1] - p.points[i]
            }
        }
    }

    /// Second derivative at `t`.
    pub fn deriv2(&self, t: f64) -> Vec3 {
        match self {
            Curve3::Line(_) | Curve3::Polyline(_) => Vec3::ZERO,
            Curve3::Circle(c) => c
                .frame
                .uv_vec_to_world(cad_math::Vec2::new(-t.cos(), -t.sin()) * c.radius),
            Curve3::Ellipse(e) => e
                .frame
                .uv_vec_to_world(cad_math::Vec2::new(-e.a * t.cos(), -e.b * t.sin())),
            Curve3::BSpline(n) => n.derivs(t, 2)[2],
        }
    }

    /// Unit tangent.
    pub fn tangent(&self, t: f64) -> Vec3 {
        self.deriv(t).normalize_or_zero()
    }

    /// Parameter domain (unbounded for lines).
    pub fn domain(&self) -> Interval {
        match self {
            Curve3::Line(_) => Interval::raw(f64::NEG_INFINITY, f64::INFINITY),
            Curve3::Circle(_) | Curve3::Ellipse(_) => Interval::raw(0.0, TAU),
            Curve3::BSpline(n) => n.domain(),
            Curve3::Polyline(p) => Interval::raw(0.0, p.segments() as f64),
        }
    }

    /// Period for periodic curves.
    pub fn period(&self) -> Option<f64> {
        match self {
            Curve3::Circle(_) | Curve3::Ellipse(_) => Some(TAU),
            _ => None,
        }
    }

    /// Is the curve periodic?
    pub fn is_periodic(&self) -> bool {
        self.period().is_some()
    }

    /// Is the full curve closed?
    pub fn is_closed(&self, tol: f64) -> bool {
        match self {
            Curve3::Line(_) => false,
            Curve3::Circle(_) | Curve3::Ellipse(_) => true,
            Curve3::BSpline(n) => n.is_closed(tol),
            Curve3::Polyline(p) => {
                p.points.len() > 2 && p.points[0].distance(*p.points.last().unwrap()) <= tol
            }
        }
    }

    /// Closest point on the (full) curve: `(parameter, point)`.
    pub fn closest_point(&self, p: Point3) -> (f64, Point3) {
        match self {
            Curve3::Line(l) => {
                let t = l.param(p);
                (t, l.at(t))
            }
            Curve3::Circle(c) => {
                let t = c.param(p);
                (t, c.at(t))
            }
            Curve3::Ellipse(e) => {
                let mut best = (0.0, f64::INFINITY);
                for i in 0..32 {
                    let t = TAU * i as f64 / 32.0;
                    let d = e.at(t).distance_squared(p);
                    if d < best.1 {
                        best = (t, d);
                    }
                }
                let mut t = best.0;
                for _ in 0..20 {
                    let q = e.at(t) - p;
                    let d1 = self.deriv(t);
                    let d2 = self.deriv2(t);
                    let f = d1.dot(q);
                    let fp = d2.dot(q) + d1.length_squared();
                    if fp.abs() < 1e-300 {
                        break;
                    }
                    let step = f / fp;
                    t -= step;
                    if step.abs() < 1e-14 {
                        break;
                    }
                }
                let t = wrap_tau(t);
                (t, e.at(t))
            }
            Curve3::BSpline(n) => n.closest_point(p),
            Curve3::Polyline(pl) => {
                let mut best = (
                    0.0,
                    pl.points.first().copied().unwrap_or(Vec3::ZERO),
                    f64::INFINITY,
                );
                for (i, w) in pl.points.windows(2).enumerate() {
                    let d = w[1] - w[0];
                    let l2 = d.length_squared();
                    let s = if l2 == 0.0 {
                        0.0
                    } else {
                        ((p - w[0]).dot(d) / l2).clamp(0.0, 1.0)
                    };
                    let q = w[0] + d * s;
                    let dist = q.distance_squared(p);
                    if dist < best.2 {
                        best = (i as f64 + s, q, dist);
                    }
                }
                (best.0, best.1)
            }
        }
    }

    /// Closest point restricted to a parameter interval (periodic curves
    /// handle wrap-around).
    pub fn closest_point_in(&self, p: Point3, interval: Interval) -> (f64, Point3) {
        let (t, q) = self.closest_point(p);
        if let Some(period) = self.period() {
            // Bring t into [t0, t0 + period)
            let t = interval.t0 + (t - interval.t0).rem_euclid(period);
            if t <= interval.t1 + 1e-12 {
                return (t, q);
            }
        } else if interval.contains(t, 0.0) {
            return (t, q);
        }
        let a = self.eval(interval.t0);
        let b = self.eval(interval.t1);
        if a.distance_squared(p) <= b.distance_squared(p) {
            (interval.t0, a)
        } else {
            (interval.t1, b)
        }
    }

    /// Bounding box of the portion over `interval`.
    pub fn bbox(&self, interval: Interval) -> Aabb3 {
        match self {
            Curve3::Line(l) => Aabb3::from_points([l.at(interval.t0), l.at(interval.t1)]),
            Curve3::Circle(_) | Curve3::Ellipse(_) => {
                let n = 64;
                let mut b = Aabb3::EMPTY;
                for i in 0..=n {
                    b.add_point(self.eval(interval.lerp(i as f64 / n as f64)));
                }
                // Pad by the maximum sagitta of a 1/64 step.
                let r = match self {
                    Curve3::Circle(c) => c.radius,
                    Curve3::Ellipse(e) => e.a.max(e.b),
                    _ => 0.0,
                };
                let step = interval.length() / n as f64;
                b.expanded(r * (1.0 - (step / 2.0).cos()))
            }
            // An edge along a stretch of a long intersection curve (a
            // plane's cut of a closed profile, ended by a face's side) has
            // the box of its stretch, not of the whole curve.
            Curve3::BSpline(n) => n.bbox_over(interval.t0, interval.t1),
            Curve3::Polyline(p) => Aabb3::from_points(p.points.iter().copied()),
        }
    }

    /// Arc length over `interval`.
    pub fn length(&self, interval: Interval) -> f64 {
        match self {
            Curve3::Line(_) => interval.length().abs(),
            Curve3::Circle(c) => c.radius * interval.length().abs(),
            Curve3::Polyline(p) => {
                let params = self.tessellate(interval, &TessTol::default());
                let _ = p;
                params
                    .windows(2)
                    .map(|w| self.eval(w[0]).distance(self.eval(w[1])))
                    .sum()
            }
            _ => {
                let n = 32;
                let mut s = 0.0;
                for i in 0..n {
                    let a = interval.lerp(i as f64 / n as f64);
                    let b = interval.lerp((i + 1) as f64 / n as f64);
                    s += crate::curve2::gauss_legendre(|t| self.deriv(t).length(), a, b);
                }
                s
            }
        }
    }

    /// Parameters approximating the curve over `interval` within `tol`.
    pub fn tessellate(&self, interval: Interval, tol: &TessTol) -> Vec<f64> {
        match self {
            Curve3::Line(_) => {
                let mut n = 1;
                if tol.max_len > 0.0 {
                    n = ((interval.length() / tol.max_len).ceil() as usize).max(1);
                }
                interval.samples(n).collect()
            }
            Curve3::Circle(c) => {
                let n = tol.arc_segments(c.radius, interval.length());
                interval.samples(n).collect()
            }
            Curve3::Ellipse(e) => {
                let n = tol.arc_segments(e.a.max(e.b), interval.length());
                interval.samples(n).collect()
            }
            Curve3::Polyline(p) => {
                let mut out = vec![interval.t0];
                let lo = interval.t0.floor() as usize + 1;
                let hi = interval.t1.ceil() as usize;
                for i in lo..hi.min(p.points.len()) {
                    let t = i as f64;
                    if t > interval.t0 && t < interval.t1 {
                        out.push(t);
                    }
                }
                out.push(interval.t1);
                out
            }
            Curve3::BSpline(n) => {
                let f = |t: f64| n.eval(t);
                adaptive_params(&f, interval, tol, (n.len() / 2).clamp(4, 512))
            }
        }
    }

    /// Coarse tessellation for intersection seeding: splines start from a
    /// handful of segments and rely on adaptive refinement.
    pub fn tessellate_coarse(&self, interval: Interval, tol: &TessTol) -> Vec<f64> {
        match self {
            Curve3::BSpline(n) => {
                let f = |t: f64| n.eval(t);
                adaptive_params(&f, interval, tol, 8)
            }
            _ => self.tessellate(interval, tol),
        }
    }

    /// Applies a transform. Non-uniform scaling converts circles to
    /// B-splines is not supported: analytic types assume orthonormal maps
    /// with optional uniform scale.
    pub fn transformed(&self, t: &Transform) -> Curve3 {
        let s = t.scale_factor();
        match self {
            Curve3::Line(l) => Curve3::Line(Line3 {
                origin: t.point(l.origin),
                dir: t.vector(l.dir).normalize(),
            }),
            Curve3::Circle(c) => {
                let mut frame = c.frame.transformed(t);
                if t.is_mirroring() {
                    // Keep the parameterisation direction: a mirrored frame
                    // flips handedness, so rebuild with x, y mapped directly.
                    let x = t.vector(c.frame.x).normalize();
                    let y = t.vector(c.frame.y).normalize();
                    frame = Frame {
                        origin: t.point(c.frame.origin),
                        x,
                        y,
                        z: x.cross(y),
                    };
                }
                Curve3::Circle(Circle3 {
                    frame,
                    radius: c.radius * s,
                })
            }
            Curve3::Ellipse(e) => {
                let x = t.vector(e.frame.x).normalize();
                let y = t.vector(e.frame.y).normalize();
                let frame = Frame {
                    origin: t.point(e.frame.origin),
                    x,
                    y,
                    z: x.cross(y),
                };
                Curve3::Ellipse(Ellipse3 {
                    frame,
                    a: e.a * s,
                    b: e.b * s,
                })
            }
            Curve3::BSpline(n) => Curve3::BSpline(n.transformed(t)),
            Curve3::Polyline(p) => Curve3::Polyline(Polyline3 {
                points: p.points.iter().map(|q| t.point(*q)).collect(),
            }),
        }
    }

    /// The plane containing a planar curve, if the curve is planar by
    /// construction (lines are not reported as planar).
    pub fn plane(&self) -> Option<Plane> {
        match self {
            Curve3::Circle(c) => Some(c.frame.plane()),
            Curve3::Ellipse(e) => Some(e.frame.plane()),
            _ => None,
        }
    }

    /// Is the curve degenerate (zero radius / zero length)?
    pub fn is_degenerate(&self, tol: &Tolerance) -> bool {
        match self {
            Curve3::Line(_) => false,
            Curve3::Circle(c) => c.radius <= tol.linear,
            Curve3::Ellipse(e) => e.a <= tol.linear || e.b <= tol.linear,
            Curve3::BSpline(n) => n.bbox().diagonal() <= tol.linear,
            Curve3::Polyline(p) => p.points.len() < 2,
        }
    }

    /// Are two curves geometrically identical (same point set and
    /// parameterisation) within tolerance? Compares by sampling.
    pub fn same_as(&self, other: &Curve3, interval: Interval, tol: &Tolerance) -> bool {
        for i in 0..=8 {
            let t = interval.lerp(i as f64 / 8.0);
            if !tol.pt_eq(self.eval(t), other.eval(t)) {
                return false;
            }
        }
        true
    }

    /// A B-spline approximation of the curve over `interval` (exact for
    /// B-splines, interpolated through tessellation samples otherwise).
    pub fn to_bspline(&self, interval: Interval, tol: &TessTol) -> Nurbs {
        if let Curve3::BSpline(n) = self {
            return n.trimmed(interval.t0, interval.t1);
        }
        let fine = TessTol {
            chord: tol.chord * 0.1,
            angle: tol.angle * 0.5,
            max_len: tol.max_len,
        };
        let params = self.tessellate(interval, &fine);
        let pts: Vec<Point3> = params.iter().map(|&t| self.eval(t)).collect();
        Nurbs::interpolate_with_params(&pts, &params, 3).unwrap_or_else(|_| {
            Nurbs::clamped_uniform(1, &[self.eval(interval.t0), self.eval(interval.t1)]).unwrap()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circle_param_round_trip() {
        let c = Curve3::circle(Vec3::new(1.0, 2.0, 3.0), Vec3::new(0.0, 1.0, 1.0), 2.0);
        for i in 0..12 {
            let t = i as f64 * 0.5;
            let p = c.eval(t);
            let (t2, q) = c.closest_point(p + Vec3::Z * 0.0);
            assert!(q.distance(p) < 1e-12);
            assert!((wrap_tau(t) - t2).abs() < 1e-12 || (wrap_tau(t) - t2).abs() > TAU - 1e-12);
            let h = 1e-6;
            let fd = (c.eval(t + h) - c.eval(t - h)) / (2.0 * h);
            assert!(c.deriv(t).distance(fd) < 1e-6);
        }
        assert!((c.length(Interval::new(0.0, TAU)) - 2.0 * TAU).abs() < 1e-12);
        let n = c
            .tessellate(Interval::new(0.0, TAU), &TessTol::default())
            .len();
        assert!(n > 20);
    }

    #[test]
    fn transformed_circle() {
        let tol = Tolerance::default();
        let c = Curve3::circle(Vec3::ZERO, Vec3::Z, 1.0);
        let m = Transform::mirror(&Plane::XY.offset(1.0));
        let mc = c.transformed(&m);
        for i in 0..8 {
            let t = i as f64 * 0.7;
            assert!(tol.pt_eq(mc.eval(t), m.point(c.eval(t))));
        }
        let r = Transform::rotation_about(Vec3::X, Vec3::Y, 1.0) * Transform::scale(2.0);
        let rc = c.transformed(&r);
        for i in 0..8 {
            let t = i as f64 * 0.7;
            assert!(tol.pt_eq(rc.eval(t), r.point(c.eval(t))));
        }
    }

    #[test]
    fn closest_in_interval_periodic() {
        let c = Curve3::circle(Vec3::ZERO, Vec3::Z, 1.0);
        // Arc from 3π/2 to 5π/2 (crosses the seam)
        let iv = Interval::raw(1.5 * std::f64::consts::PI, 2.5 * std::f64::consts::PI);
        let (t, q) = c.closest_point_in(Vec3::new(1.0, 0.1, 0.0), iv);
        assert!(iv.contains(t, 1e-12));
        assert!(q.distance(Vec3::new(1.0, 0.1, 0.0).normalize()) < 1e-12);
        let (t, _) = c.closest_point_in(Vec3::new(-1.0, 0.0, 0.0), iv);
        assert!((t - iv.t0).abs() < 1e-12 || (t - iv.t1).abs() < 1e-12);
    }

    #[test]
    fn bspline_conversion() {
        let c = Curve3::circle(Vec3::ZERO, Vec3::Z, 5.0);
        let b = c.to_bspline(Interval::new(0.0, 1.0), &TessTol::default());
        for i in 0..=10 {
            let t = i as f64 / 10.0;
            assert!(b.eval(t).distance(c.eval(t)) < 1e-3);
        }
    }
}

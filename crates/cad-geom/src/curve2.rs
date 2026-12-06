//! Planar curves in a 2D parameter or sketch space.

use crate::nurbs::Nurbs;
use crate::tess::{TessTol, adaptive_params};
use cad_math::{Aabb2, DAffine2, DVec4, Interval, Point2, Vec2, Vec3, wrap_tau};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

/// Infinite line `origin + t·dir` with unit direction; `t` is arc length.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line2 {
    /// A point on the line.
    pub origin: Point2,
    /// Unit direction.
    pub dir: Vec2,
}

/// Circle traversed counter-clockwise; the parameter is the angle from +X.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Circle2 {
    /// Centre.
    pub center: Point2,
    /// Radius.
    pub radius: f64,
    /// Traverse clockwise (`t ↦ (cos t, −sin t)`) instead of
    /// counter-clockwise. Produced by reflections in parameter space.
    #[serde(default)]
    pub cw: bool,
}

/// Ellipse with semi-axes `a` along `xdir` and `b` along its perpendicular.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ellipse2 {
    /// Centre.
    pub center: Point2,
    /// Unit major-axis direction.
    pub xdir: Vec2,
    /// Semi-axis along `xdir`.
    pub a: f64,
    /// Semi-axis along the perpendicular of `xdir`.
    pub b: f64,
    /// Traverse clockwise instead of counter-clockwise.
    #[serde(default)]
    pub cw: bool,
}

/// Polyline with parameter equal to the segment index plus the fraction
/// along the segment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Polyline2 {
    /// Vertices.
    pub points: Vec<Point2>,
}

/// A planar curve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Curve2 {
    /// Infinite line.
    Line(Line2),
    /// Full circle.
    Circle(Circle2),
    /// Full ellipse.
    Ellipse(Ellipse2),
    /// NURBS (z ignored).
    BSpline(Nurbs),
    /// Polyline.
    Polyline(Polyline2),
}

#[inline]
fn to3(p: Point2) -> Vec3 {
    Vec3::new(p.x, p.y, 0.0)
}
#[inline]
fn to2(p: Vec3) -> Point2 {
    Vec2::new(p.x, p.y)
}

impl Line2 {
    /// Line through two points.
    pub fn through(a: Point2, b: Point2) -> Option<Self> {
        Some(Self {
            origin: a,
            dir: (b - a).try_normalize()?,
        })
    }
    /// Parameter of the projection of `p`.
    #[inline]
    pub fn param(&self, p: Point2) -> f64 {
        (p - self.origin).dot(self.dir)
    }
    /// Signed distance of `p` from the line (positive to the left).
    #[inline]
    pub fn signed_distance(&self, p: Point2) -> f64 {
        self.dir.perp_dot(p - self.origin)
    }
    /// Point at parameter.
    #[inline]
    pub fn at(&self, t: f64) -> Point2 {
        self.origin + self.dir * t
    }
}

impl Circle2 {
    /// Counter-clockwise circle.
    pub fn new(center: Point2, radius: f64) -> Self {
        Self {
            center,
            radius,
            cw: false,
        }
    }
    /// Sign of the `sin` term (`-1` for clockwise circles).
    #[inline]
    pub fn sign(&self) -> f64 {
        if self.cw { -1.0 } else { 1.0 }
    }
    /// Point at angle `t`.
    #[inline]
    pub fn at(&self, t: f64) -> Point2 {
        self.center + Vec2::new(t.cos(), self.sign() * t.sin()) * self.radius
    }
    /// Angle parameter of the direction from the centre to `p`.
    #[inline]
    pub fn param(&self, p: Point2) -> f64 {
        let d = p - self.center;
        if d.length_squared() == 0.0 {
            0.0
        } else {
            wrap_tau((self.sign() * d.y).atan2(d.x))
        }
    }
}

impl Ellipse2 {
    /// Sign of the `sin` term (`-1` for clockwise ellipses).
    #[inline]
    pub fn sign(&self) -> f64 {
        if self.cw { -1.0 } else { 1.0 }
    }
    /// Point at parameter `t`.
    #[inline]
    pub fn at(&self, t: f64) -> Point2 {
        self.center
            + self.xdir * (self.a * t.cos())
            + self.xdir.perp() * (self.sign() * self.b * t.sin())
    }
}

impl Polyline2 {
    /// Number of segments.
    #[inline]
    pub fn segments(&self) -> usize {
        self.points.len().saturating_sub(1)
    }
    /// Point at parameter `t ∈ [0, segments]`.
    pub fn at(&self, t: f64) -> Point2 {
        let n = self.segments();
        if n == 0 {
            return self.points.first().copied().unwrap_or(Vec2::ZERO);
        }
        let t = t.clamp(0.0, n as f64);
        let i = (t.floor() as usize).min(n - 1);
        let f = t - i as f64;
        self.points[i].lerp(self.points[i + 1], f)
    }
}

impl Curve2 {
    /// Line through two points.
    pub fn line_through(a: Point2, b: Point2) -> Option<Self> {
        Line2::through(a, b).map(Curve2::Line)
    }

    /// Circle.
    pub fn circle(center: Point2, radius: f64) -> Self {
        Curve2::Circle(Circle2 {
            center,
            radius,
            cw: false,
        })
    }

    /// Point at `t`.
    pub fn eval(&self, t: f64) -> Point2 {
        match self {
            Curve2::Line(l) => l.at(t),
            Curve2::Circle(c) => c.at(t),
            Curve2::Ellipse(e) => e.at(t),
            Curve2::BSpline(n) => to2(n.eval(t)),
            Curve2::Polyline(p) => p.at(t),
        }
    }

    /// First derivative at `t`.
    pub fn deriv(&self, t: f64) -> Vec2 {
        match self {
            Curve2::Line(l) => l.dir,
            Curve2::Circle(c) => Vec2::new(-t.sin(), c.sign() * t.cos()) * c.radius,
            Curve2::Ellipse(e) => {
                e.xdir * (-e.a * t.sin()) + e.xdir.perp() * (e.sign() * e.b * t.cos())
            }
            Curve2::BSpline(n) => to2(n.deriv(t)),
            Curve2::Polyline(p) => {
                let n = p.segments();
                if n == 0 {
                    return Vec2::ZERO;
                }
                let i = (t.floor().max(0.0) as usize).min(n - 1);
                p.points[i + 1] - p.points[i]
            }
        }
    }

    /// Unit tangent at `t` (zero when degenerate).
    pub fn tangent(&self, t: f64) -> Vec2 {
        self.deriv(t).normalize_or_zero()
    }

    /// Parameter domain. Lines are unbounded.
    pub fn domain(&self) -> Interval {
        match self {
            Curve2::Line(_) => Interval::raw(f64::NEG_INFINITY, f64::INFINITY),
            Curve2::Circle(_) | Curve2::Ellipse(_) => Interval::raw(0.0, TAU),
            Curve2::BSpline(n) => n.domain(),
            Curve2::Polyline(p) => Interval::raw(0.0, p.segments() as f64),
        }
    }

    /// Period of a periodic curve.
    pub fn period(&self) -> Option<f64> {
        match self {
            Curve2::Circle(_) | Curve2::Ellipse(_) => Some(TAU),
            _ => None,
        }
    }

    /// Is the whole curve closed?
    pub fn is_closed(&self, tol: f64) -> bool {
        match self {
            Curve2::Line(_) => false,
            Curve2::Circle(_) | Curve2::Ellipse(_) => true,
            Curve2::BSpline(n) => n.is_closed(tol),
            Curve2::Polyline(p) => {
                p.points.len() > 2 && p.points[0].distance(*p.points.last().unwrap()) <= tol
            }
        }
    }

    /// Closest point: `(parameter, point)`.
    pub fn closest_point(&self, p: Point2) -> (f64, Point2) {
        match self {
            Curve2::Line(l) => {
                let t = l.param(p);
                (t, l.at(t))
            }
            Curve2::Circle(c) => {
                let t = c.param(p);
                (t, c.at(t))
            }
            Curve2::Ellipse(e) => {
                // Newton on the angle with sampled seed.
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
                    let d2 =
                        e.xdir * (-e.a * t.cos()) + e.xdir.perp() * (-e.sign() * e.b * t.sin());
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
            Curve2::BSpline(n) => {
                let (t, q) = n.closest_point(to3(p));
                (t, to2(q))
            }
            Curve2::Polyline(pl) => {
                let mut best = (
                    0.0,
                    pl.points.first().copied().unwrap_or(Vec2::ZERO),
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

    /// Bounding box of the portion over `interval`.
    pub fn bbox(&self, interval: Interval) -> Aabb2 {
        match self {
            Curve2::Line(l) => Aabb2::from_points([l.at(interval.t0), l.at(interval.t1)]),
            Curve2::Circle(_) | Curve2::Ellipse(_) => {
                let n = 64;
                let mut b = Aabb2::from_points([self.eval(interval.t0), self.eval(interval.t1)]);
                for i in 0..=n {
                    b.add_point(self.eval(interval.lerp(i as f64 / n as f64)));
                }
                // Add exact axis extremes for circles ...
                if let Curve2::Circle(c) = self {
                    for k in 0..4 {
                        let t = k as f64 * std::f64::consts::FRAC_PI_2;
                        if interval_contains_periodic(interval, t) {
                            b.add_point(c.at(t));
                        }
                    }
                }
                // ... and ellipses: x'(t) = 0 and y'(t) = 0 give the angles.
                if let Curve2::Ellipse(e) = self {
                    let (cos_phi, sin_phi, s) = (e.xdir.x, e.xdir.y, e.sign());
                    let tx = (-s * e.b * sin_phi).atan2(e.a * cos_phi);
                    let ty = (s * e.b * cos_phi).atan2(e.a * sin_phi);
                    for t in [tx, tx + std::f64::consts::PI, ty, ty + std::f64::consts::PI] {
                        if interval_contains_periodic(interval, t) {
                            b.add_point(e.at(t));
                        }
                    }
                }
                b
            }
            Curve2::BSpline(n) => {
                let b3 = n.bbox();
                Aabb2::new(to2(b3.min), to2(b3.max))
            }
            Curve2::Polyline(p) => Aabb2::from_points(p.points.iter().copied()),
        }
    }

    /// Arc length over `interval`.
    pub fn length(&self, interval: Interval) -> f64 {
        match self {
            Curve2::Line(_) => interval.length().abs(),
            Curve2::Circle(c) => c.radius * interval.length().abs(),
            _ => {
                // Gauss–Legendre on sub-intervals.
                let n = 32;
                let mut s = 0.0;
                for i in 0..n {
                    let a = interval.lerp(i as f64 / n as f64);
                    let b = interval.lerp((i + 1) as f64 / n as f64);
                    s += gauss_legendre(|t| self.deriv(t).length(), a, b);
                }
                s
            }
        }
    }

    /// Parameters approximating the curve over `interval` within `tol`.
    pub fn tessellate(&self, interval: Interval, tol: &TessTol) -> Vec<f64> {
        match self {
            Curve2::Line(_) => vec![interval.t0, interval.t1],
            Curve2::Circle(c) => {
                let n = tol.arc_segments(c.radius, interval.length());
                interval.samples(n).collect()
            }
            Curve2::Ellipse(e) => {
                let n = tol.arc_segments(e.a.max(e.b), interval.length());
                interval.samples(n).collect()
            }
            Curve2::Polyline(p) => {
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
            Curve2::BSpline(n) => {
                let f = |t: f64| n.eval(t);
                adaptive_params(&f, interval, tol, (n.len() * 2).max(4))
            }
        }
    }

    /// Applies a 2D affine transform. Similarity maps (rotation, uniform
    /// scale, translation, reflection) keep analytic types exactly, with
    /// reflections toggling the traversal direction; general affine maps
    /// convert circles and ellipses into interpolating B-splines that keep
    /// the parameterisation.
    pub fn transformed(&self, m: &DAffine2) -> Curve2 {
        match self {
            Curve2::Line(l) => Curve2::Line(Line2 {
                origin: m.transform_point2(l.origin),
                dir: m.transform_vector2(l.dir).normalize(),
            }),
            Curve2::Circle(c) => {
                let center = m.transform_point2(c.center);
                let ax = m.transform_vector2(Vec2::X * c.radius);
                let by = m.transform_vector2(Vec2::Y * (c.sign() * c.radius));
                conic_image(self, m, center, ax, by)
            }
            Curve2::Ellipse(e) => {
                let center = m.transform_point2(e.center);
                let ax = m.transform_vector2(e.xdir * e.a);
                let by = m.transform_vector2(e.xdir.perp() * (e.sign() * e.b));
                conic_image(self, m, center, ax, by)
            }
            Curve2::BSpline(n) => {
                let ctrl = n
                    .ctrl
                    .iter()
                    .map(|c| {
                        let p = m.transform_point2(Vec2::new(c.x, c.y) / c.w);
                        DVec4::new(p.x * c.w, p.y * c.w, 0.0, c.w)
                    })
                    .collect();
                Curve2::BSpline(Nurbs {
                    degree: n.degree,
                    knots: n.knots.clone(),
                    ctrl,
                })
            }
            Curve2::Polyline(p) => Curve2::Polyline(Polyline2 {
                points: p.points.iter().map(|q| m.transform_point2(*q)).collect(),
            }),
        }
    }

    /// The same geometry with reversed parameter direction (lines and
    /// analytic closed curves are returned as reversed B-splines only when
    /// necessary; callers normally reverse at the coedge level instead).
    pub fn reversed_polyline(&self) -> Option<Curve2> {
        match self {
            Curve2::Polyline(p) => Some(Curve2::Polyline(Polyline2 {
                points: p.points.iter().rev().copied().collect(),
            })),
            Curve2::BSpline(n) => Some(Curve2::BSpline(n.reversed())),
            _ => None,
        }
    }
}

/// Image of a conic `center + ax·cos t + by·sin t` under an affine map:
/// exact when the mapped axes remain perpendicular, otherwise an
/// interpolating B-spline with the same parameterisation.
fn conic_image(orig: &Curve2, m: &DAffine2, center: Point2, ax: Vec2, by: Vec2) -> Curve2 {
    let la = ax.length();
    let lb = by.length();
    if la > 0.0 && lb > 0.0 && ax.dot(by).abs() <= 1e-12 * la * lb {
        let xdir = ax / la;
        let cw = xdir.perp().dot(by) < 0.0;
        if (la - lb).abs() <= 1e-12 * la && xdir.distance(Vec2::X) <= 1e-12 {
            return Curve2::Circle(Circle2 {
                center,
                radius: la,
                cw,
            });
        }
        return Curve2::Ellipse(Ellipse2 {
            center,
            xdir,
            a: la,
            b: lb,
            cw,
        });
    }
    let n = 64;
    let pts: Vec<Vec3> = (0..=n)
        .map(|i| {
            let t = TAU * i as f64 / n as f64;
            let p = m.transform_point2(orig.eval(t));
            Vec3::new(p.x, p.y, 0.0)
        })
        .collect();
    let params: Vec<f64> = (0..=n).map(|i| TAU * i as f64 / n as f64).collect();
    match Nurbs::interpolate_with_params(&pts, &params, 3) {
        Ok(nb) => Curve2::BSpline(nb),
        Err(_) => orig.clone(),
    }
}

fn interval_contains_periodic(iv: Interval, t: f64) -> bool {
    let t = wrap_tau(t);
    let a = iv.t0;
    let span = iv.length();
    if span >= TAU {
        return true;
    }
    let d = wrap_tau(t - a);
    d <= span
}

/// Five-point Gauss–Legendre quadrature of `f` on `[a, b]`.
pub fn gauss_legendre(f: impl Fn(f64) -> f64, a: f64, b: f64) -> f64 {
    const X: [f64; 5] = [
        -0.906_179_845_938_664,
        -0.538_469_310_105_683,
        0.0,
        0.538_469_310_105_683,
        0.906_179_845_938_664,
    ];
    const W: [f64; 5] = [
        0.236_926_885_056_189,
        0.478_628_670_499_366,
        0.568_888_888_888_889,
        0.478_628_670_499_366,
        0.236_926_885_056_189,
    ];
    let c = 0.5 * (b - a);
    let m = 0.5 * (a + b);
    let mut s = 0.0;
    for i in 0..5 {
        s += W[i] * f(m + c * X[i]);
    }
    s * c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circle_and_line() {
        let c = Curve2::circle(Vec2::new(1.0, 1.0), 2.0);
        let (t, q) = c.closest_point(Vec2::new(5.0, 1.0));
        assert!(t.abs() < 1e-12 && q.distance(Vec2::new(3.0, 1.0)) < 1e-12);
        assert!((c.length(Interval::new(0.0, TAU)) - 2.0 * TAU).abs() < 1e-12);
        let l = Curve2::line_through(Vec2::ZERO, Vec2::new(2.0, 0.0)).unwrap();
        let (t, q) = l.closest_point(Vec2::new(3.0, 4.0));
        assert!((t - 3.0).abs() < 1e-12 && q.distance(Vec2::new(3.0, 0.0)) < 1e-12);
        let b = c.bbox(Interval::new(0.0, TAU));
        assert!(
            b.min.distance(Vec2::new(-1.0, -1.0)) < 1e-12
                && b.max.distance(Vec2::new(3.0, 3.0)) < 1e-12
        );
    }

    #[test]
    fn ellipse_closest_and_transform() {
        let e = Curve2::Ellipse(Ellipse2 {
            center: Vec2::ZERO,
            xdir: Vec2::X,
            a: 3.0,
            b: 1.0,
            cw: false,
        });
        let (_, q) = e.closest_point(Vec2::new(10.0, 0.0));
        assert!(q.distance(Vec2::new(3.0, 0.0)) < 1e-9);
        assert!((e.length(Interval::new(0.0, TAU)) - 13.364_893_220_555_26).abs() < 1e-6);
        // Non-uniform scale of a circle becomes an ellipse.
        let c = Curve2::circle(Vec2::ZERO, 1.0);
        let m = DAffine2::from_scale(Vec2::new(3.0, 1.0));
        match c.transformed(&m) {
            Curve2::Ellipse(e) => {
                assert!((e.a - 3.0).abs() < 1e-12 && (e.b - 1.0).abs() < 1e-12);
                assert!(e.xdir.abs().distance(Vec2::X) < 1e-12);
            }
            other => panic!("expected ellipse, got {other:?}"),
        }
        let rot = DAffine2::from_angle(0.3);
        let rc = c.transformed(&rot);
        assert!(matches!(rc, Curve2::Ellipse(_)));
        for i in 0..8 {
            let t = i as f64 * 0.7;
            assert!(rc.eval(t).distance(rot.transform_point2(c.eval(t))) < 1e-12);
        }
        // Reflection keeps the parameterisation by turning the circle clockwise.
        let refl = DAffine2::from_scale(Vec2::new(1.0, -1.0));
        let mc = c.transformed(&refl);
        match &mc {
            Curve2::Circle(cc) => assert!(cc.cw),
            other => panic!("expected circle, got {other:?}"),
        }
        for i in 0..8 {
            let t = i as f64 * 0.7;
            assert!(mc.eval(t).distance(refl.transform_point2(c.eval(t))) < 1e-12);
            let (tt, q) = mc.closest_point(mc.eval(t));
            assert!(q.distance(mc.eval(t)) < 1e-12 && (wrap_tau(tt) - wrap_tau(t)).abs() < 1e-9);
        }
        // General affine map falls back to a B-spline with the same parameterisation.
        let shear = DAffine2::from_cols(Vec2::new(1.0, 0.5), Vec2::new(0.0, 1.0), Vec2::ZERO);
        let sc = c.transformed(&shear);
        assert!(matches!(sc, Curve2::BSpline(_)));
        for i in 0..8 {
            let t = i as f64 * 0.7;
            assert!(sc.eval(t).distance(shear.transform_point2(c.eval(t))) < 1e-3);
        }
    }

    #[test]
    fn ellipse_bbox_is_exact() {
        // Rotated by 0.6 rad: half extents sqrt(a²cos² + b²sin²) and
        // sqrt(a²sin² + b²cos²), reached between the 64 sample points.
        let phi: f64 = 0.6;
        let e = Ellipse2 {
            center: Vec2::new(1.0, -2.0),
            xdir: Vec2::from_angle(phi),
            a: 5.0,
            b: 2.0,
            cw: false,
        };
        let hx = (25.0 * phi.cos().powi(2) + 4.0 * phi.sin().powi(2)).sqrt();
        let hy = (25.0 * phi.sin().powi(2) + 4.0 * phi.cos().powi(2)).sqrt();
        let c = Curve2::Ellipse(e);
        let b = c.bbox(Interval::new(0.0, TAU));
        assert!(
            b.min.distance(Vec2::new(1.0 - hx, -2.0 - hy)) < 1e-12,
            "{b:?}"
        );
        assert!(
            b.max.distance(Vec2::new(1.0 + hx, -2.0 + hy)) < 1e-12,
            "{b:?}"
        );
        // A partial arc only reaches the extremes it contains.
        let arc = c.bbox(Interval::new(0.0, 0.3));
        assert!(arc.max.x < 1.0 + hx - 1e-3 && arc.min.x > 1.0 - hx);
        for i in 0..=30 {
            let p = c.eval(0.3 * i as f64 / 30.0);
            assert!(p.x >= arc.min.x - 1e-12 && p.x <= arc.max.x + 1e-12);
            assert!(p.y >= arc.min.y - 1e-12 && p.y <= arc.max.y + 1e-12);
        }
    }

    #[test]
    fn polyline() {
        let p = Curve2::Polyline(Polyline2 {
            points: vec![Vec2::ZERO, Vec2::X, Vec2::new(1.0, 1.0)],
        });
        assert_eq!(p.eval(1.5), Vec2::new(1.0, 0.5));
        let (t, q) = p.closest_point(Vec2::new(0.5, -1.0));
        assert!((t - 0.5).abs() < 1e-12 && q.distance(Vec2::new(0.5, 0.0)) < 1e-12);
        assert_eq!(
            p.tessellate(Interval::new(0.0, 2.0), &TessTol::default()),
            vec![0.0, 1.0, 2.0]
        );
        assert!((p.length(Interval::new(0.0, 2.0)) - 2.0).abs() < 1e-9);
    }
}

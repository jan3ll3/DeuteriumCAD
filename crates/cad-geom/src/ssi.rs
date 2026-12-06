//! Surface/surface intersection.
//!
//! Pairs of analytic surfaces with closed-form intersections (plane/plane,
//! plane/cylinder, plane/sphere, sphere/sphere, parallel cylinders, …) are
//! solved exactly. Every other pair goes through a mesh-seeded marching
//! scheme: both surfaces are sampled into triangle meshes over the parameter
//! rectangles of interest, triangle pairs are intersected to seed polylines,
//! each vertex is projected onto the true intersection with Newton
//! iteration on `(u1, v1, u2, v2)`, the polyline is refined until the chord
//! deviation is below the fit tolerance and the result is interpolated by
//! cubic B-splines in space and in both parameter spaces.

use crate::curve2::{Curve2, Ellipse2};
use crate::curve3::{Circle3, Curve3, Ellipse3, Line3};
use crate::intersect2::{CircleCircle2, circle_circle};
use crate::nurbs::{MAX_INTERPOLATION_POINTS, Nurbs, NurbsSurface};
use crate::pcurve::fit_pcurve;
use crate::surface::{PlaneSurface, Surface};
use crate::tess::TessTol;
use cad_math::spatial::SpatialHash3;
use cad_math::{Aabb3, DMat4, DVec4, Frame, Interval, Point3, Tolerance, Vec2, Vec3};
use std::collections::HashMap;
use std::f64::consts::TAU;

/// A rectangle in a surface's parameter space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UvRect {
    /// Range in `u`.
    pub u: Interval,
    /// Range in `v`.
    pub v: Interval,
}

impl UvRect {
    /// Creates a rectangle.
    pub fn new(u: Interval, v: Interval) -> Self {
        Self { u, v }
    }
    /// Rectangle expanded by a fraction of its size on every side.
    pub fn expanded_by_fraction(&self, f: f64) -> Self {
        let du = self.u.length() * f;
        let dv = self.v.length() * f;
        Self {
            u: self.u.expanded(du),
            v: self.v.expanded(dv),
        }
    }
    /// Does the rectangle contain the parameters (with tolerance)?
    pub fn contains(&self, uv: Vec2, tol: f64) -> bool {
        self.u.contains(uv.x, tol) && self.v.contains(uv.y, tol)
    }
    /// Rectangle restricted to the finite part of a surface domain, with
    /// unbounded directions replaced by `fallback` ranges.
    pub fn clamp_to_surface(&self, s: &Surface) -> Self {
        let (du, dv) = s.domain();
        let fix = |iv: Interval, d: Interval| {
            let t0 = if d.t0.is_finite() {
                iv.t0.max(d.t0)
            } else {
                iv.t0
            };
            let t1 = if d.t1.is_finite() && s.period_u().is_none() {
                iv.t1.min(d.t1)
            } else {
                iv.t1
            };
            Interval::new(t0, t1)
        };
        Self {
            u: fix(self.u, du),
            v: fix(self.v, dv),
        }
    }
}

/// One intersection curve with its parameter-space images.
#[derive(Clone, Debug, PartialEq)]
pub struct SsiCurve {
    /// The 3D curve.
    pub curve: Curve3,
    /// Parameter range of the curve.
    pub interval: Interval,
    /// Image on the first surface.
    pub pc_a: Curve2,
    /// Image on the second surface.
    pub pc_b: Curve2,
    /// Is the curve a closed loop?
    pub closed: bool,
}

/// Result of intersecting two surfaces.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SsiResult {
    /// Intersection curves.
    pub curves: Vec<SsiCurve>,
    /// The surfaces coincide (same point set) over the region.
    pub coincident: bool,
}

/// Intersects two surfaces over the given parameter rectangles.
pub fn surface_surface(
    a: &Surface,
    ra: &UvRect,
    b: &Surface,
    rb: &UvRect,
    tol: &Tolerance,
    fit_tol: f64,
) -> SsiResult {
    let ra = ra.clamp_to_surface(a);
    let rb = rb.clamp_to_surface(b);
    if a.same_as(b, tol) || coincident_flipped(a, b, tol) {
        return SsiResult {
            curves: vec![],
            coincident: true,
        };
    }
    if let Some(res) = analytic(a, &ra, b, &rb, tol, fit_tol) {
        return res;
    }
    march(a, &ra, b, &rb, tol, fit_tol)
}

fn coincident_flipped(a: &Surface, b: &Surface, tol: &Tolerance) -> bool {
    match (a, b) {
        (Surface::Plane(pa), Surface::Plane(pb)) => {
            pa.frame.plane().is_coplanar(&pb.frame.plane(), tol)
        }
        _ => false,
    }
}

/// Builds the SSI record for a finished 3D curve by fitting pcurves.
fn finish(
    curve: Curve3,
    interval: Interval,
    a: &Surface,
    b: &Surface,
    tol: &Tolerance,
    fit_tol: f64,
    closed: bool,
) -> SsiCurve {
    let pc_a = fit_pcurve(&curve, interval, a, tol, fit_tol, None);
    let pc_b = fit_pcurve(&curve, interval, b, tol, fit_tol, None);
    SsiCurve {
        curve,
        interval,
        pc_a,
        pc_b,
        closed,
    }
}

/// Clips an infinite line (whose pcurve on `s` is affine in `t`) to the
/// rectangle; returns the parameter interval kept.
fn clip_line_to_rect(
    line: &Line3,
    s: &Surface,
    rect: &UvRect,
    tol: &Tolerance,
) -> Option<Interval> {
    // The pcurve of a line on a plane/cylinder/cone is affine in t.
    let pc = fit_pcurve(
        &Curve3::Line(*line),
        Interval::new(0.0, 1.0),
        s,
        tol,
        1e-6,
        None,
    );
    let p0 = pc.eval(0.0);
    let p1 = pc.eval(1.0);
    let d = p1 - p0;
    let mut t0 = f64::NEG_INFINITY;
    let mut t1 = f64::INFINITY;
    for (p, dd, iv) in [(p0.x, d.x, rect.u), (p0.y, d.y, rect.v)] {
        if dd.abs() < 1e-14 {
            if p < iv.t0 - 1e-9 || p > iv.t1 + 1e-9 {
                return None;
            }
        } else {
            let a = (iv.t0 - p) / dd;
            let b = (iv.t1 - p) / dd;
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
        }
    }
    if t0 >= t1 || !t0.is_finite() || !t1.is_finite() {
        return None;
    }
    Some(Interval::new(t0, t1))
}

fn line_curve(
    line: Line3,
    a: &Surface,
    ra: &UvRect,
    b: &Surface,
    rb: &UvRect,
    tol: &Tolerance,
    fit_tol: f64,
) -> Option<SsiCurve> {
    let ia = clip_line_to_rect(&line, a, ra, tol)?;
    let ib = clip_line_to_rect(&line, b, rb, tol)?;
    let iv = ia.intersect(&ib)?;
    if iv.length() <= tol.linear {
        return None;
    }
    Some(finish(Curve3::Line(line), iv, a, b, tol, fit_tol, false))
}

fn circle_curve(c: Circle3, a: &Surface, b: &Surface, tol: &Tolerance, fit_tol: f64) -> SsiCurve {
    finish(
        Curve3::Circle(c),
        Interval::raw(0.0, TAU),
        a,
        b,
        tol,
        fit_tol,
        true,
    )
}

fn analytic(
    a: &Surface,
    ra: &UvRect,
    b: &Surface,
    rb: &UvRect,
    tol: &Tolerance,
    fit_tol: f64,
) -> Option<SsiResult> {
    // Normalise order so that the plane comes first where relevant.
    let swap = matches!(
        (a, b),
        (Surface::Cylinder(_), Surface::Plane(_))
            | (Surface::Sphere(_), Surface::Plane(_))
            | (Surface::Cone(_), Surface::Plane(_))
            | (Surface::Torus(_), Surface::Plane(_))
            | (Surface::BSpline(_), Surface::Plane(_))
            | (Surface::Sphere(_), Surface::Cylinder(_))
            | (Surface::Cone(_), Surface::Cylinder(_))
            | (Surface::Torus(_), Surface::Cylinder(_))
    );
    if swap {
        let mut r = analytic(b, rb, a, ra, tol, fit_tol)?;
        for c in &mut r.curves {
            std::mem::swap(&mut c.pc_a, &mut c.pc_b);
        }
        return Some(r);
    }
    let mut curves = Vec::new();
    match (a, b) {
        (Surface::Plane(pa), Surface::Plane(pb)) => {
            let (p, d) = pa.frame.plane().intersect_plane(&pb.frame.plane(), tol)?;
            curves.extend(line_curve(
                Line3 { origin: p, dir: d },
                a,
                ra,
                b,
                rb,
                tol,
                fit_tol,
            ));
        }
        (Surface::Plane(pl), Surface::Cylinder(cy)) => {
            let n = pl.frame.z;
            let z = cy.frame.z;
            let plane = pl.frame.plane();
            let c = n.dot(z);
            if c.abs() <= tol.angular {
                // Plane parallel to the axis: lines.
                let axis_dist = plane.signed_distance(cy.frame.origin);
                if axis_dist.abs() > cy.radius + tol.linear {
                    return Some(SsiResult::default());
                }
                let foot = cy.frame.origin - n * axis_dist;
                let m = z.cross(n).normalize();
                let h2 = cy.radius * cy.radius - axis_dist * axis_dist;
                let offsets: Vec<f64> = if h2 <= tol.linear * cy.radius {
                    vec![0.0]
                } else {
                    let h = h2.sqrt();
                    vec![-h, h]
                };
                for off in offsets {
                    curves.extend(line_curve(
                        Line3 {
                            origin: foot + m * off,
                            dir: z,
                        },
                        a,
                        ra,
                        b,
                        rb,
                        tol,
                        fit_tol,
                    ));
                }
            } else if (1.0 - c.abs()) <= tol.angular {
                // Plane perpendicular to the axis: a circle.
                let t = plane.intersect_line(cy.frame.origin, z, tol)?;
                let center = cy.frame.origin + z * t;
                let circle = Circle3 {
                    frame: Frame {
                        origin: center,
                        ..cy.frame
                    },
                    radius: cy.radius,
                };
                curves.push(circle_curve(circle, a, b, tol, fit_tol));
            } else {
                // Oblique: an ellipse.
                let t = plane.intersect_line(cy.frame.origin, z, tol)?;
                let center = cy.frame.origin + z * t;
                let l = (z - n * c).normalize();
                let m = n.cross(l);
                let frame = Frame {
                    origin: center,
                    x: l,
                    y: m,
                    z: n,
                };
                let major = cy.radius / c.abs();
                let e = Ellipse3 {
                    frame,
                    a: major,
                    b: cy.radius,
                };
                let curve = Curve3::Ellipse(e);
                let iv = Interval::raw(0.0, TAU);
                let pc_a = Curve2::Ellipse(Ellipse2 {
                    center: pl.frame.world_to_uv(center),
                    xdir: pl.frame.vec_to_uv(l).normalize(),
                    a: major,
                    b: cy.radius,
                    cw: false,
                });
                let pc_b = fit_pcurve(&curve, iv, b, tol, fit_tol, None);
                curves.push(SsiCurve {
                    curve,
                    interval: iv,
                    pc_a,
                    pc_b,
                    closed: true,
                });
            }
        }
        (Surface::Plane(pl), Surface::Sphere(sp)) => {
            let plane = pl.frame.plane();
            let d = plane.signed_distance(sp.frame.origin);
            if d.abs() > sp.radius + tol.linear {
                return Some(SsiResult::default());
            }
            let r2 = sp.radius * sp.radius - d * d;
            if r2 <= tol.linear * sp.radius {
                return Some(SsiResult::default());
            }
            let center = sp.frame.origin - plane.normal * d;
            let circle = Circle3 {
                frame: Frame {
                    origin: center,
                    ..pl.frame
                },
                radius: r2.sqrt(),
            };
            curves.push(circle_curve(circle, a, b, tol, fit_tol));
        }
        (Surface::Plane(pl), Surface::Cone(co)) => {
            let c = pl.frame.z.dot(co.frame.z);
            if (1.0 - c.abs()) > tol.angular {
                return None;
            }
            let plane = pl.frame.plane();
            let t = plane.intersect_line(co.frame.origin, co.frame.z, tol)?;
            let r = co.radius + t * co.half_angle.tan();
            if r <= tol.linear {
                return Some(SsiResult::default());
            }
            let circle = Circle3 {
                frame: Frame {
                    origin: co.frame.origin + co.frame.z * t,
                    ..co.frame
                },
                radius: r,
            };
            curves.push(circle_curve(circle, a, b, tol, fit_tol));
        }
        // Coaxial cylinder and cone (a chamfer's cut at a hole): the circle
        // where the cone's radius is the cylinder's.
        (Surface::Cylinder(cy), Surface::Cone(co)) => {
            let z = cy.frame.z;
            if !tol.dir_parallel(z, co.frame.z)
                || (co.frame.origin - cy.frame.origin).cross(z).length() > tol.linear
            {
                return None;
            }
            let slope = co.half_angle.tan();
            if slope.abs() <= tol.angular {
                // A cone of no angle is a cylinder: apart or the same.
                return Some(SsiResult::default());
            }
            let t = (cy.radius - co.radius) / slope;
            let circle = Circle3 {
                frame: Frame {
                    origin: co.frame.origin + co.frame.z * t,
                    ..cy.frame
                },
                radius: cy.radius,
            };
            curves.push(circle_curve(circle, a, b, tol, fit_tol));
        }
        // Coaxial cylinder and torus (a fillet at a hole): the latitudes where
        // the torus's radius R + r cos v is the cylinder's.
        (Surface::Cylinder(cy), Surface::Torus(to)) => {
            let z = to.frame.z;
            if !tol.dir_parallel(cy.frame.z, z)
                || (to.frame.origin - cy.frame.origin).cross(z).length() > tol.linear
            {
                return None;
            }
            let c = (cy.radius - to.major) / to.minor;
            if c.abs() > 1.0 + tol.linear / to.minor {
                return Some(SsiResult::default());
            }
            let s = (1.0 - c * c).max(0.0).sqrt() * to.minor;
            let heights: Vec<f64> = if s <= (tol.linear * to.minor).sqrt() {
                vec![0.0]
            } else {
                vec![-s, s]
            };
            for h in heights {
                let circle = Circle3 {
                    frame: Frame {
                        origin: to.frame.origin + z * h,
                        ..to.frame
                    },
                    radius: cy.radius,
                };
                curves.push(circle_curve(circle, a, b, tol, fit_tol));
            }
        }
        (Surface::Plane(pl), Surface::Torus(to)) => {
            let c = pl.frame.z.dot(to.frame.z);
            if (1.0 - c.abs()) > tol.angular {
                return None;
            }
            let plane = pl.frame.plane();
            // The circles' height along the torus axis: where the axis meets
            // the plane (it used to be mirrored about the centre, putting
            // the circles off the plane).
            let h = plane.signed_distance(to.frame.origin) * -c.signum();
            if h.abs() > to.minor + tol.linear {
                return Some(SsiResult::default());
            }
            let w2 = to.minor * to.minor - h * h;
            let center = to.frame.origin + to.frame.z * h;
            if w2 <= tol.linear * to.minor {
                let circle = Circle3 {
                    frame: Frame {
                        origin: center,
                        ..to.frame
                    },
                    radius: to.major,
                };
                curves.push(circle_curve(circle, a, b, tol, fit_tol));
            } else {
                let w = w2.sqrt();
                for r in [to.major - w, to.major + w] {
                    if r > tol.linear {
                        let circle = Circle3 {
                            frame: Frame {
                                origin: center,
                                ..to.frame
                            },
                            radius: r,
                        };
                        curves.push(circle_curve(circle, a, b, tol, fit_tol));
                    }
                }
            }
        }
        (Surface::Cylinder(ca), Surface::Cylinder(cb)) => {
            if !tol.dir_parallel(ca.frame.z, cb.frame.z) {
                return None;
            }
            // Parallel axes: 2D circle/circle in the plane normal to the axis.
            let f = ca.frame;
            let ob = f.world_to_uv(cb.frame.origin);
            let c1 = crate::curve2::Circle2 {
                center: Vec2::ZERO,
                radius: ca.radius,
                cw: false,
            };
            let c2 = crate::curve2::Circle2 {
                center: ob,
                radius: cb.radius,
                cw: false,
            };
            match circle_circle(&c1, &c2, tol) {
                CircleCircle2::Points(pts) => {
                    for p in pts {
                        let origin = f.uv_to_world(p.p);
                        curves.extend(line_curve(
                            Line3 { origin, dir: f.z },
                            a,
                            ra,
                            b,
                            rb,
                            tol,
                            fit_tol,
                        ));
                    }
                }
                CircleCircle2::Coincident => {
                    return Some(SsiResult {
                        curves: vec![],
                        coincident: true,
                    });
                }
                CircleCircle2::None => {}
            }
        }
        (Surface::Sphere(sa), Surface::Sphere(sb)) => {
            let d = sb.frame.origin - sa.frame.origin;
            let dist = d.length();
            if dist <= tol.linear {
                return Some(SsiResult::default());
            }
            if dist > sa.radius + sb.radius + tol.linear
                || dist < (sa.radius - sb.radius).abs() - tol.linear
            {
                return Some(SsiResult::default());
            }
            let x = (dist * dist + sa.radius * sa.radius - sb.radius * sb.radius) / (2.0 * dist);
            let r2 = sa.radius * sa.radius - x * x;
            if r2 <= tol.linear * sa.radius {
                return Some(SsiResult::default());
            }
            let n = d / dist;
            let circle = Circle3::new(sa.frame.origin + n * x, n, r2.sqrt());
            curves.push(circle_curve(circle, a, b, tol, fit_tol));
        }
        (Surface::Cylinder(cy), Surface::Sphere(sp)) => {
            // Sphere centred on the axis: circles.
            let axis = Line3 {
                origin: cy.frame.origin,
                dir: cy.frame.z,
            };
            if axis.distance(sp.frame.origin) > tol.linear {
                return None;
            }
            if sp.radius < cy.radius - tol.linear {
                return Some(SsiResult::default());
            }
            let h2 = sp.radius * sp.radius - cy.radius * cy.radius;
            let base = axis.param(sp.frame.origin);
            let hs: Vec<f64> = if h2 <= tol.linear * sp.radius {
                vec![0.0]
            } else {
                let h = h2.sqrt();
                vec![-h, h]
            };
            for h in hs {
                let circle = Circle3 {
                    frame: Frame {
                        origin: cy.frame.origin + cy.frame.z * (base + h),
                        ..cy.frame
                    },
                    radius: cy.radius,
                };
                curves.push(circle_curve(circle, a, b, tol, fit_tol));
            }
        }
        // A plane across an extruded profile's side: the profile carried
        // onto the plane (marching lost it on long, tightly bent profiles).
        (Surface::Plane(pl), Surface::BSpline(ns)) => {
            let ext = linear_extrusion(ns, tol)?;
            return plane_extrusion(pl, a, b, rb, &ext, tol, fit_tol);
        }
        _ => return None,
    }
    Some(SsiResult {
        curves,
        coincident: false,
    })
}

/// A B-spline surface swept by a curve along a fixed vector: an extruded
/// profile's side. It is linear in one parameter, and the two control
/// points of every pair along that parameter are the same translate apart
/// with equal weights, so `S = C(t) + λ·sweep` with `C` the profile.
#[derive(Clone, Debug)]
struct Extrusion {
    /// The surface at the low end of the linear parameter.
    profile: Nurbs,
    /// From the low end of the linear parameter to the high end.
    sweep: Vec3,
    /// Is the profile parameter `u` (the surface linear in `v`)?
    profile_u: bool,
    /// The linear parameter's range (`λ` 0 to 1 over it).
    linear: Interval,
}

/// The extrusion a B-spline surface is, if it is one.
fn linear_extrusion(s: &NurbsSurface, tol: &Tolerance) -> Option<Extrusion> {
    let (du, dv) = s.domain();
    let (profile_u, n, linear) = if s.degree_v == 1 && s.nv == 2 {
        (true, s.nu, dv)
    } else if s.degree_u == 1 && s.nu == 2 {
        (false, s.nv, du)
    } else {
        return None;
    };
    if linear.length() <= 0.0 {
        return None;
    }
    // The control point of profile index `k` at the low (0) or high (1)
    // end of the linear parameter.
    let ctrl = |k: usize, l: usize| {
        if profile_u {
            s.ctrl[k * s.nv + l]
        } else {
            s.ctrl[l * s.nv + k]
        }
    };
    let mut sweep: Option<Vec3> = None;
    let mut profile = Vec::with_capacity(n);
    for k in 0..n {
        let (c0, c1) = (ctrl(k, 0), ctrl(k, 1));
        if c0.w <= 0.0 || (c0.w - c1.w).abs() > 1e-12 * c0.w {
            return None;
        }
        let d = c1.truncate() / c1.w - c0.truncate() / c0.w;
        match sweep {
            None => sweep = Some(d),
            Some(s0) if (d - s0).length() > tol.linear => return None,
            Some(_) => {}
        }
        profile.push(c0);
    }
    let sweep = sweep?;
    if sweep.length() <= tol.linear {
        return None;
    }
    let (degree, knots) = if profile_u {
        (s.degree_u, s.knots_u.clone())
    } else {
        (s.degree_v, s.knots_v.clone())
    };
    Some(Extrusion {
        profile: Nurbs {
            degree,
            knots,
            ctrl: profile,
        },
        sweep,
        profile_u,
        linear,
    })
}

/// A plane meets an extrusion it is not parallel to in one curve: the
/// profile carried onto the plane along the sweep, whose control net is
/// the profile's mapped by that (affine) projection, so the curve is exact
/// and shares the profile's parameter. Square to the sweep it is an
/// iso-curve of the surface. It is kept where it lies on the surface's
/// rectangle `rs`; a closed profile gives a closed curve across the
/// surface's seam, its pcurve running from one side of the seam to the
/// other. A plane nearly parallel to the sweep is left to marching.
fn plane_extrusion(
    pl: &PlaneSurface,
    plane: &Surface,
    s: &Surface,
    rs: &UvRect,
    ext: &Extrusion,
    tol: &Tolerance,
    fit_tol: f64,
) -> Option<SsiResult> {
    let n = pl.frame.z;
    let p0 = pl.frame.origin;
    let len = ext.sweep.length();
    let nd = n.dot(ext.sweep);
    if nd.abs() <= 1e-3 * len {
        return None;
    }
    let lambda = |p: Point3| n.dot(p0 - p) / nd;
    let pts: Vec<Point3> = ext
        .profile
        .ctrl
        .iter()
        .map(|h| h.truncate() / h.w)
        .collect();
    let lams: Vec<f64> = pts.iter().map(|&p| lambda(p)).collect();
    let (lo, hi) = lams
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &l| {
            (a.min(l), b.max(l))
        });
    // Square to the sweep (a planar profile on a plane parallel to its
    // own): one fraction of the sweep everywhere, the iso-curve.
    let constant = (hi - lo) * len <= tol.linear * 0.1;
    let mean = 0.5 * (lo + hi);
    let ctrl: Vec<DVec4> = ext
        .profile
        .ctrl
        .iter()
        .zip(pts.iter().zip(&lams))
        .map(|(h, (&p, &l))| {
            let q = p + ext.sweep * if constant { mean } else { l };
            DVec4::new(q.x * h.w, q.y * h.w, q.z * h.w, h.w)
        })
        .collect();
    let curve = Nurbs {
        degree: ext.profile.degree,
        knots: ext.profile.knots.clone(),
        ctrl,
    };
    let (prect, lrect) = if ext.profile_u {
        (rs.u, rs.v)
    } else {
        (rs.v, rs.u)
    };
    let pdom = ext.profile.domain();
    let prange = prect.intersect(&pdom)?;
    let lrange = lrect.intersect(&ext.linear)?;
    // The surface's linear parameter at a profile parameter.
    let span = ext.linear.length();
    let lin_at = |t: f64| ext.linear.t0 + lambda(ext.profile.eval(t)) * span;
    let pieces: Vec<Interval> = if constant {
        // On the rectangle to within the linear tolerance along the sweep.
        let slack = tol.linear / len * span;
        let l = ext.linear.t0 + mean * span;
        if l >= lrange.t0 - slack && l <= lrange.t1 + slack {
            vec![prange]
        } else {
            vec![]
        }
    } else {
        // Ends exactly on the rectangle's edge: past it the curve leaves
        // the surface.
        let inside = |x: f64| x >= lrange.t0 && x <= lrange.t1;
        ranges_inside(&ext.profile, prange, &lin_at, &inside)
    };
    let uv = |t: f64, l: f64| {
        if ext.profile_u {
            Vec2::new(t, l)
        } else {
            Vec2::new(l, t)
        }
    };
    let rational = curve
        .ctrl
        .iter()
        .any(|h| (h.w - curve.ctrl[0].w).abs() > 1e-12 * curve.ctrl[0].w.abs());
    // The pcurve on the extrusion: `(t, linear(t))`. A spline's parameter is
    // the spline of its Greville abscissae, so for a polynomial profile the
    // pcurve's control net is exact; a rational one is fitted.
    let surface_pcurve = |iv: Interval| -> Curve2 {
        if constant {
            let l = ext.linear.t0 + mean * span;
            let (origin, dir) = if ext.profile_u {
                (Vec2::new(0.0, l), Vec2::X)
            } else {
                (Vec2::new(l, 0.0), Vec2::Y)
            };
            Curve2::Line(crate::curve2::Line2 { origin, dir })
        } else if !rational {
            let p = curve.degree;
            let net = lams
                .iter()
                .enumerate()
                .map(|(k, &l)| {
                    let g = curve.knots[k + 1..=k + p].iter().sum::<f64>() / p as f64;
                    let q = uv(g, ext.linear.t0 + l * span);
                    DVec4::new(q.x, q.y, 0.0, 1.0)
                })
                .collect();
            Curve2::BSpline(Nurbs {
                degree: p,
                knots: curve.knots.clone(),
                ctrl: net,
            })
        } else {
            fit_pcurve(&Curve3::BSpline(curve.clone()), iv, s, tol, fit_tol, None)
        }
    };
    let closed_profile = ext.profile.is_closed(tol.linear);
    let curves = pieces
        .into_iter()
        .filter(|iv| iv.length() > 0.0)
        .map(|iv| {
            let c3 = Curve3::BSpline(curve.clone());
            let pc_a = fit_pcurve(&c3, iv, plane, tol, fit_tol, None);
            let pc_b = surface_pcurve(iv);
            let closed = closed_profile
                && (iv.t0 - pdom.t0).abs() <= 1e-12 * pdom.length()
                && (pdom.t1 - iv.t1).abs() <= 1e-12 * pdom.length();
            SsiCurve {
                curve: c3,
                interval: iv,
                pc_a,
                pc_b,
                closed,
            }
        })
        .collect();
    Some(SsiResult {
        curves,
        coincident: false,
    })
}

/// The sub-intervals of `range` over which `inside(f(t))` holds, found by
/// sampling every knot span of `c` and bisecting each change.
fn ranges_inside(
    c: &Nurbs,
    range: Interval,
    f: &dyn Fn(f64) -> f64,
    inside: &dyn Fn(f64) -> bool,
) -> Vec<Interval> {
    // Sample parameters: each knot span in the range, finely.
    let per_span = 8 * (c.degree + 1);
    let mut ts = vec![range.t0];
    let mut knots: Vec<f64> = c
        .knots
        .iter()
        .copied()
        .filter(|&k| k > range.t0 && k < range.t1)
        .collect();
    knots.dedup();
    knots.push(range.t1);
    let mut prev = range.t0;
    for k in knots {
        for i in 1..=per_span {
            ts.push(prev + (k - prev) * i as f64 / per_span as f64);
        }
        prev = k;
    }
    let edge = |a: f64, b: f64, a_in: bool| -> f64 {
        let (mut lo, mut hi) = (a, b);
        for _ in 0..60 {
            let m = 0.5 * (lo + hi);
            if inside(f(m)) == a_in {
                lo = m;
            } else {
                hi = m;
            }
        }
        if a_in { lo } else { hi }
    };
    let mut out = Vec::new();
    let mut start = inside(f(ts[0])).then_some(ts[0]);
    for w in ts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (ia, ib) = (inside(f(a)), inside(f(b)));
        if ia == ib {
            continue;
        }
        let t = edge(a, b, ia);
        if ia {
            if let Some(s) = start.take() {
                out.push(Interval::raw(s, t));
            }
        } else {
            start = Some(t);
        }
    }
    if let Some(s) = start {
        out.push(Interval::raw(s, range.t1));
    }
    out
}

// ---------------------------------------------------------------------------
// Marching

struct Mesh {
    pts: Vec<Point3>,
    uvs: Vec<Vec2>,
    tris: Vec<[u32; 3]>,
}

fn grid_counts(s: &Surface, rect: &UvRect) -> (usize, usize) {
    let coarse = |r: f64, span: f64| {
        let t = TessTol {
            chord: (r * 0.004).max(1e-6),
            angle: 0.35,
            max_len: 0.0,
        };
        t.arc_segments(r, span).clamp(4, 96)
    };
    match s {
        Surface::Plane(_) => (2, 2),
        Surface::Cylinder(c) => (coarse(c.radius, rect.u.length()), 3),
        Surface::Cone(c) => {
            let r = (c.radius + rect.v.t0 * c.half_angle.tan())
                .abs()
                .max((c.radius + rect.v.t1 * c.half_angle.tan()).abs());
            (coarse(r, rect.u.length()), 4)
        }
        Surface::Sphere(c) => (
            coarse(c.radius, rect.u.length()),
            coarse(c.radius, rect.v.length()),
        ),
        Surface::Torus(c) => (
            coarse(c.major + c.minor, rect.u.length()),
            coarse(c.minor, rect.v.length()),
        ),
        Surface::BSpline(n) => ((n.nu * 4).clamp(4, 64), (n.nv * 4).clamp(4, 64)),
    }
}

fn sample_mesh(s: &Surface, rect: &UvRect) -> Mesh {
    let (nu, nv) = grid_counts(s, rect);
    let mut pts = Vec::with_capacity((nu + 1) * (nv + 1));
    let mut uvs = Vec::with_capacity((nu + 1) * (nv + 1));
    for i in 0..=nu {
        let u = rect.u.lerp(i as f64 / nu as f64);
        for j in 0..=nv {
            let v = rect.v.lerp(j as f64 / nv as f64);
            pts.push(s.eval(u, v));
            uvs.push(Vec2::new(u, v));
        }
    }
    let idx = |i: usize, j: usize| (i * (nv + 1) + j) as u32;
    let mut tris = Vec::with_capacity(nu * nv * 2);
    for i in 0..nu {
        for j in 0..nv {
            tris.push([idx(i, j), idx(i + 1, j), idx(i + 1, j + 1)]);
            tris.push([idx(i, j), idx(i + 1, j + 1), idx(i, j + 1)]);
        }
    }
    Mesh { pts, uvs, tris }
}

#[derive(Clone, Copy, Debug)]
struct Seed {
    p: Point3,
    uva: Vec2,
    uvb: Vec2,
}

fn barycentric(p: Point3, a: Point3, b: Point3, c: Point3) -> (f64, f64, f64) {
    let v0 = b - a;
    let v1 = c - a;
    let v2 = p - a;
    let d00 = v0.dot(v0);
    let d01 = v0.dot(v1);
    let d11 = v1.dot(v1);
    let d20 = v2.dot(v0);
    let d21 = v2.dot(v1);
    let denom = d00 * d11 - d01 * d01;
    if denom.abs() < 1e-300 {
        return (1.0, 0.0, 0.0);
    }
    let v = (d11 * d20 - d01 * d21) / denom;
    let w = (d00 * d21 - d01 * d20) / denom;
    (1.0 - v - w, v, w)
}

/// Crossing points of a triangle's edges with a plane, with the uv of the
/// crossing point interpolated. Edges are processed with canonical vertex
/// order so adjacent triangles produce bit-identical points.
fn edge_crossings(tri: [u32; 3], mesh: &Mesh, n: Vec3, p0: Point3) -> Vec<(Point3, Vec2)> {
    let mut out = Vec::with_capacity(2);
    for k in 0..3 {
        let (mut i, mut j) = (tri[k], tri[(k + 1) % 3]);
        if i > j {
            std::mem::swap(&mut i, &mut j);
        }
        let pi = mesh.pts[i as usize];
        let pj = mesh.pts[j as usize];
        let di = n.dot(pi - p0);
        let dj = n.dot(pj - p0);
        let si = di >= 0.0;
        let sj = dj >= 0.0;
        if si != sj {
            let t = di / (di - dj);
            let p = pi + (pj - pi) * t;
            let uv = mesh.uvs[i as usize] + (mesh.uvs[j as usize] - mesh.uvs[i as usize]) * t;
            out.push((p, uv));
        }
    }
    out
}

fn tri_tri(ta: [u32; 3], ma: &Mesh, tb: [u32; 3], mb: &Mesh) -> Option<(Seed, Seed)> {
    let a = [
        ma.pts[ta[0] as usize],
        ma.pts[ta[1] as usize],
        ma.pts[ta[2] as usize],
    ];
    let b = [
        mb.pts[tb[0] as usize],
        mb.pts[tb[1] as usize],
        mb.pts[tb[2] as usize],
    ];
    let na = (a[1] - a[0]).cross(a[2] - a[0]);
    let nb = (b[1] - b[0]).cross(b[2] - b[0]);
    if na.length_squared() < 1e-300 || nb.length_squared() < 1e-300 {
        return None;
    }
    let ca = edge_crossings(ta, ma, nb, b[0]);
    if ca.len() != 2 {
        return None;
    }
    let cb = edge_crossings(tb, mb, na, a[0]);
    if cb.len() != 2 {
        return None;
    }
    let dir = na.cross(nb);
    if dir.length_squared() < 1e-300 {
        return None;
    }
    let proj = |p: Point3| p.dot(dir);
    let (a0, a1) = (proj(ca[0].0), proj(ca[1].0));
    let (b0, b1) = (proj(cb[0].0), proj(cb[1].0));
    let (alo, ahi) = if a0 <= a1 { (0usize, 1usize) } else { (1, 0) };
    let (blo, bhi) = if b0 <= b1 { (0usize, 1usize) } else { (1, 0) };
    let lo_a = proj(ca[alo].0);
    let hi_a = proj(ca[ahi].0);
    let lo_b = proj(cb[blo].0);
    let hi_b = proj(cb[bhi].0);
    let lo = lo_a.max(lo_b);
    let hi = hi_a.min(hi_b);
    if lo >= hi {
        return None;
    }
    let make = |from_a: Option<usize>, from_b: Option<usize>| -> Seed {
        if let Some(i) = from_a {
            let (p, uva) = ca[i];
            let (w0, w1, w2) = barycentric(p, b[0], b[1], b[2]);
            let uvb = mb.uvs[tb[0] as usize] * w0
                + mb.uvs[tb[1] as usize] * w1
                + mb.uvs[tb[2] as usize] * w2;
            Seed { p, uva, uvb }
        } else {
            let (p, uvb) = cb[from_b.unwrap()];
            let (w0, w1, w2) = barycentric(p, a[0], a[1], a[2]);
            let uva = ma.uvs[ta[0] as usize] * w0
                + ma.uvs[ta[1] as usize] * w1
                + ma.uvs[ta[2] as usize] * w2;
            Seed { p, uva, uvb }
        }
    };
    let s0 = if lo_a >= lo_b {
        make(Some(alo), None)
    } else {
        make(None, Some(blo))
    };
    let s1 = if hi_a <= hi_b {
        make(Some(ahi), None)
    } else {
        make(None, Some(bhi))
    };
    Some((s0, s1))
}

/// Uniform grid over triangle bounding boxes for pair culling.
struct TriGrid {
    cell: f64,
    cells: HashMap<(i64, i64, i64), Vec<u32>>,
}

impl TriGrid {
    fn build(mesh: &Mesh) -> Self {
        let mut total = 0.0;
        let boxes: Vec<Aabb3> = mesh
            .tris
            .iter()
            .map(|t| {
                let b = Aabb3::from_points(t.iter().map(|&i| mesh.pts[i as usize]));
                total += b.size().max_element();
                b
            })
            .collect();
        let cell = (total / boxes.len().max(1) as f64).max(1e-6);
        let mut cells: HashMap<(i64, i64, i64), Vec<u32>> = HashMap::new();
        for (i, b) in boxes.iter().enumerate() {
            for key in cell_keys(b, cell) {
                cells.entry(key).or_default().push(i as u32);
            }
        }
        Self { cell, cells }
    }

    fn query(&self, b: &Aabb3, out: &mut Vec<u32>, stamp: &mut [u32], generation: u32) {
        out.clear();
        for key in cell_keys(b, self.cell) {
            if let Some(list) = self.cells.get(&key) {
                for &t in list {
                    if stamp[t as usize] != generation {
                        stamp[t as usize] = generation;
                        out.push(t);
                    }
                }
            }
        }
    }
}

fn cell_keys(b: &Aabb3, cell: f64) -> impl Iterator<Item = (i64, i64, i64)> {
    let lo = (b.min / cell).floor();
    let hi = (b.max / cell).floor();
    let (x0, y0, z0) = (lo.x as i64, lo.y as i64, lo.z as i64);
    let (x1, y1, z1) = (hi.x as i64, hi.y as i64, hi.z as i64);
    (x0..=x1).flat_map(move |x| (y0..=y1).flat_map(move |y| (z0..=z1).map(move |z| (x, y, z))))
}

/// Newton projection of a seed onto the exact intersection, constrained
/// to the plane through `anchor` with normal `tangent`.
fn refine_seed(
    a: &Surface,
    b: &Surface,
    seed: &Seed,
    anchor: Point3,
    tangent: Vec3,
    tol: &Tolerance,
) -> Option<Seed> {
    let mut uva = seed.uva;
    let mut uvb = seed.uvb;
    let mut t = tangent;
    for _ in 0..30 {
        let da = a.derivs(uva.x, uva.y);
        let db = b.derivs(uvb.x, uvb.y);
        let f = da.p - db.p;
        if t.length_squared() < 1e-24 {
            t = da.normal().cross(db.normal());
            if t.length_squared() < 1e-24 {
                t = da.du;
            }
        }
        let g = t.dot(da.p - anchor);
        if f.length() <= tol.linear * 0.05 && g.abs() <= tol.linear * 0.05 {
            break;
        }
        let j = DMat4::from_cols(
            DVec4::new(da.du.x, da.du.y, da.du.z, t.dot(da.du)),
            DVec4::new(da.dv.x, da.dv.y, da.dv.z, t.dot(da.dv)),
            DVec4::new(-db.du.x, -db.du.y, -db.du.z, 0.0),
            DVec4::new(-db.dv.x, -db.dv.y, -db.dv.z, 0.0),
        );
        if j.determinant().abs() < 1e-300 {
            return None;
        }
        let rhs = -DVec4::new(f.x, f.y, f.z, g);
        let d = j.inverse() * rhs;
        if !d.is_finite() {
            return None;
        }
        uva += Vec2::new(d.x, d.y);
        uvb += Vec2::new(d.z, d.w);
    }
    let pa = a.eval(uva.x, uva.y);
    let pb = b.eval(uvb.x, uvb.y);
    if pa.distance(pb) > tol.linear {
        return alternate_projection(a, b, seed, tol);
    }
    Some(Seed {
        p: (pa + pb) * 0.5,
        uva,
        uvb,
    })
}

/// Slow but robust fallback near tangencies: alternately project onto the
/// two surfaces until the points agree.
fn alternate_projection(a: &Surface, b: &Surface, seed: &Seed, tol: &Tolerance) -> Option<Seed> {
    let mut p = seed.p;
    let mut uva = seed.uva;
    let mut uvb = seed.uvb;
    for _ in 0..200 {
        uva = a.closest_point_near(p, uva);
        let pa = a.eval(uva.x, uva.y);
        uvb = b.closest_point_near(pa, uvb);
        let pb = b.eval(uvb.x, uvb.y);
        if pa.distance(pb) <= tol.linear {
            return Some(Seed {
                p: (pa + pb) * 0.5,
                uva,
                uvb,
            });
        }
        p = pb;
    }
    None
}

fn march(
    a: &Surface,
    ra: &UvRect,
    b: &Surface,
    rb: &UvRect,
    tol: &Tolerance,
    fit_tol: f64,
) -> SsiResult {
    let ma = sample_mesh(a, ra);
    let mb = sample_mesh(b, rb);
    let grid = TriGrid::build(&mb);
    let mut stamp = vec![0u32; mb.tris.len()];
    let mut cands = Vec::new();
    let mut segs: Vec<(Seed, Seed)> = Vec::new();
    for (ia, ta) in ma.tris.iter().enumerate() {
        let bb = Aabb3::from_points(ta.iter().map(|&i| ma.pts[i as usize]));
        grid.query(&bb, &mut cands, &mut stamp, ia as u32 + 1);
        for &ib in &cands {
            if let Some(seg) = tri_tri(*ta, &ma, mb.tris[ib as usize], &mb) {
                segs.push(seg);
            }
        }
    }
    if segs.is_empty() {
        return SsiResult::default();
    }
    // Chain segments by endpoint identity.
    let size = ma
        .pts
        .iter()
        .chain(mb.pts.iter())
        .fold(Aabb3::EMPTY, |mut b, &p| {
            b.add_point(p);
            b
        });
    let merge_r = (size.diagonal() * 1e-9).max(1e-12);
    let mut hash: SpatialHash3<u32> = SpatialHash3::new(merge_r * 4.0);
    let mut nodes: Vec<Seed> = Vec::new();
    let mut adj: Vec<Vec<u32>> = Vec::new();
    // Nodes are merged only when both the position and the parameters
    // agree, so that chains stop at periodic seams instead of jumping by a
    // period in parameter space.
    let uv_eps = 1e-6;
    let mut node_of = |s: &Seed, nodes: &mut Vec<Seed>, adj: &mut Vec<Vec<u32>>| -> u32 {
        let mut found = None;
        hash.query(s.p, merge_r, |_, id| {
            let n = &nodes[id as usize];
            if found.is_none()
                && (n.uva - s.uva).abs().max_element() <= uv_eps * (1.0 + s.uva.abs().max_element())
                && (n.uvb - s.uvb).abs().max_element() <= uv_eps * (1.0 + s.uvb.abs().max_element())
            {
                found = Some(id);
            }
        });
        if let Some(id) = found {
            return id;
        }
        let id = nodes.len() as u32;
        hash.insert(s.p, id);
        nodes.push(*s);
        adj.push(Vec::new());
        id
    };
    let mut links: Vec<(u32, u32)> = Vec::with_capacity(segs.len());
    for (s0, s1) in &segs {
        let n0 = node_of(s0, &mut nodes, &mut adj);
        let n1 = node_of(s1, &mut nodes, &mut adj);
        if n0 != n1 && !adj[n0 as usize].contains(&n1) {
            adj[n0 as usize].push(n1);
            adj[n1 as usize].push(n0);
            links.push((n0, n1));
        }
    }
    // Walk chains. Nodes whose degree is not two are endpoints (open ends
    // and branch points such as tangential crossings); chains never pass
    // through them. Remaining links form closed loops.
    let n_nodes = nodes.len();
    let mut used: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::new();
    let key = |a: u32, b: u32| if a < b { (a, b) } else { (b, a) };
    let mut chains: Vec<(Vec<u32>, bool)> = Vec::new();
    for e in 0..n_nodes {
        if adj[e].len() == 2 {
            continue;
        }
        for &nb in &adj[e] {
            if used.contains(&key(e as u32, nb)) {
                continue;
            }
            used.insert(key(e as u32, nb));
            let mut chain = vec![e as u32];
            let mut prev = e as u32;
            let mut cur = nb;
            loop {
                chain.push(cur);
                if adj[cur as usize].len() != 2 {
                    break;
                }
                let Some(next) = adj[cur as usize].iter().copied().find(|&n| n != prev) else {
                    break;
                };
                if used.contains(&key(cur, next)) {
                    break;
                }
                used.insert(key(cur, next));
                prev = cur;
                cur = next;
            }
            chains.push((chain, false));
        }
    }
    for e in 0..n_nodes {
        for &nb in &adj[e] {
            if used.contains(&key(e as u32, nb)) {
                continue;
            }
            used.insert(key(e as u32, nb));
            let mut chain = vec![e as u32];
            let mut prev = e as u32;
            let mut cur = nb;
            let mut closed = false;
            loop {
                if cur == e as u32 {
                    closed = true;
                    break;
                }
                chain.push(cur);
                let Some(next) = adj[cur as usize].iter().copied().find(|&n| n != prev) else {
                    break;
                };
                if used.contains(&key(cur, next)) {
                    break;
                }
                used.insert(key(cur, next));
                prev = cur;
                cur = next;
            }
            chains.push((chain, closed));
        }
    }
    let _ = links.len();
    // Refine chain nodes onto the exact intersection.
    let mut polylines: Vec<(Vec<Seed>, bool)> = Vec::new();
    for (chain, closed) in chains {
        if chain.len() < 2 {
            continue;
        }
        let mut pts: Vec<Seed> = Vec::with_capacity(chain.len());
        for (k, &n) in chain.iter().enumerate() {
            let s = nodes[n as usize];
            let prev = if k > 0 {
                nodes[chain[k - 1] as usize].p
            } else if closed {
                nodes[*chain.last().unwrap() as usize].p
            } else {
                s.p
            };
            let next = if k + 1 < chain.len() {
                nodes[chain[k + 1] as usize].p
            } else if closed {
                nodes[chain[0] as usize].p
            } else {
                s.p
            };
            let tangent = (next - prev).normalize_or_zero();
            if let Some(r) = refine_seed(a, b, &s, s.p, tangent, tol) {
                pts.push(r);
            }
        }
        // Drop near-duplicates.
        let mut clean: Vec<Seed> = Vec::with_capacity(pts.len());
        for s in pts {
            if clean.last().is_none_or(|l| l.p.distance(s.p) > tol.linear) {
                clean.push(s);
            }
        }
        if clean.len() >= 2 {
            polylines.push((clean, closed));
        }
    }
    // Tangential crossings: trim branch-hopping tails, close gaps by
    // tracing, and snap chain ends onto common junction points.
    let span = size.diagonal().max(1.0);
    let slop = (tol.linear * span).sqrt();
    repair_tangencies(a, ra, b, rb, &mut polylines, tol, slop);
    let mut curves = Vec::new();
    for (clean, closed) in polylines {
        if let Some(c) = fit_chain(a, b, clean, closed, tol, fit_tol) {
            curves.push(c);
        }
    }
    SsiResult {
        curves,
        coincident: false,
    }
}

/// Sine of the angle between the surface normals at a seed (zero at a
/// tangential contact).
fn normal_sin(a: &Surface, b: &Surface, s: &Seed) -> f64 {
    a.normal(s.uva.x, s.uva.y)
        .cross(b.normal(s.uvb.x, s.uvb.y))
        .length()
}

/// Distance from a point to a polyline.
fn dist_to_polyline(p: Point3, pts: &[Seed]) -> f64 {
    let mut best = f64::INFINITY;
    for w in pts.windows(2) {
        let (_, _, d) = crate::intersect3::segment_segment_closest(p, p, w[0].p, w[1].p);
        best = best.min(d);
    }
    if pts.len() == 1 {
        best = best.min(pts[0].p.distance(p));
    }
    best
}

const TANGENT_SIN: f64 = 0.03;

/// Post-processes marching chains around tangential contacts.
fn repair_tangencies(
    a: &Surface,
    ra: &UvRect,
    b: &Surface,
    rb: &UvRect,
    chains: &mut Vec<(Vec<Seed>, bool)>,
    tol: &Tolerance,
    slop: f64,
) {
    let overlap_tol = (tol.linear * 100.0).max(slop * 0.5);
    // 1. Trim tails that overlap another chain (a branch hop past a tangency).
    let n = chains.len();
    for i in 0..n {
        for at_end in [true, false] {
            loop {
                let (pts, closed) = &chains[i];
                if *closed || pts.len() < 3 {
                    break;
                }
                let p = if at_end {
                    pts[pts.len() - 1].p
                } else {
                    pts[0].p
                };
                let on_other = (0..n).any(|j| {
                    j != i
                        && !chains[j].0.is_empty()
                        && dist_to_polyline(p, &chains[j].0) <= overlap_tol
                });
                if !on_other {
                    break;
                }
                let pts = &mut chains[i].0;
                if at_end {
                    pts.pop();
                } else {
                    pts.remove(0);
                }
            }
        }
    }
    chains.retain(|(pts, _)| pts.len() >= 2);
    // 2. Extend dangling ends by tracing along the intersection.
    let on_rect = |s: &Seed| -> bool {
        let m = 1e-6;
        let near = |x: f64, iv: Interval| {
            (x - iv.t0).abs() <= m * iv.length().max(1.0) + 1e-9
                || (x - iv.t1).abs() <= m * iv.length().max(1.0) + 1e-9
        };
        near(s.uva.x, ra.u) || near(s.uva.y, ra.v) || near(s.uvb.x, rb.u) || near(s.uvb.y, rb.v)
    };
    let n = chains.len();
    for i in 0..n {
        if chains[i].1 {
            continue;
        }
        for at_end in [false, true] {
            let pts = &chains[i].0;
            let end = if at_end { pts[pts.len() - 1] } else { pts[0] };
            if on_rect(&end) || normal_sin(a, b, &end) < TANGENT_SIN {
                continue;
            }
            // Another chain end nearby closes the gap directly.
            let near_other = (0..n).any(|j| {
                j != i && {
                    let o = &chains[j].0;
                    o.first()
                        .is_some_and(|f| f.p.distance(end.p) <= overlap_tol)
                        || o.last().is_some_and(|l| l.p.distance(end.p) <= overlap_tol)
                }
            });
            if near_other {
                continue;
            }
            let mut extension = trace_from(a, ra, b, rb, &chains[i].0, at_end, tol, slop);
            if extension.is_empty() {
                continue;
            }
            // Stop the extension where it meets another chain.
            let mut cut_at = extension.len();
            for (k, s) in extension.iter().enumerate() {
                let hits_other =
                    (0..n).any(|j| j != i && dist_to_polyline(s.p, &chains[j].0) <= overlap_tol);
                if hits_other {
                    cut_at = k + 1;
                    break;
                }
            }
            extension.truncate(cut_at);
            let pts = &mut chains[i].0;
            if at_end {
                pts.extend(extension);
            } else {
                extension.reverse();
                extension.append(pts);
                *pts = extension;
            }
        }
    }
    // 3. Junctions. Tangential contacts are located exactly (a point on
    // both surfaces with parallel normals); chains passing through one are
    // split there, and chain ends inside the ill-conditioned zone around a
    // junction are replaced by the junction itself.
    let zone = TANGENT_SIN * 2.0;
    // Split chains at interior tangency minima.
    let mut k = 0;
    while k < chains.len() {
        let n = chains[k].0.len();
        let mut split_at = None;
        for i in 1..n.saturating_sub(1) {
            let s = normal_sin(a, b, &chains[k].0[i]);
            if s < TANGENT_SIN
                && s <= normal_sin(a, b, &chains[k].0[i - 1])
                && s <= normal_sin(a, b, &chains[k].0[i + 1])
            {
                split_at = Some(i);
                break;
            }
        }
        match split_at {
            Some(i) => {
                let (pts, closed) = chains[k].clone();
                if closed {
                    // Rotate so the junction becomes the open end.
                    let mut rotated: Vec<Seed> = pts[i..].to_vec();
                    rotated.extend_from_slice(&pts[1..=i]);
                    chains[k] = (rotated, false);
                } else {
                    let second = pts[i..].to_vec();
                    chains[k].0.truncate(i + 1);
                    chains.push((second, false));
                }
            }
            None => k += 1,
        }
    }
    chains.retain(|(pts, _)| pts.len() >= 2);
    let snap_r = (slop * 40.0).max(tol.linear * 100.0);
    let mut tangent_ends: Vec<(usize, bool, Point3)> = Vec::new();
    for (i, (pts, closed)) in chains.iter().enumerate() {
        if *closed {
            continue;
        }
        for at_end in [false, true] {
            let s = if at_end { pts[pts.len() - 1] } else { pts[0] };
            if normal_sin(a, b, &s) < zone {
                tangent_ends.push((i, at_end, s.p));
            }
        }
    }
    let mut assigned = vec![false; tangent_ends.len()];
    for i in 0..tangent_ends.len() {
        if assigned[i] {
            continue;
        }
        let mut members = vec![i];
        assigned[i] = true;
        for j in (i + 1)..tangent_ends.len() {
            if !assigned[j] && tangent_ends[j].2.distance(tangent_ends[i].2) <= snap_r {
                assigned[j] = true;
                members.push(j);
            }
        }
        let mut avg = Vec3::ZERO;
        for &m in &members {
            avg += tangent_ends[m].2;
        }
        avg /= members.len() as f64;
        let (ua, va) = a.closest_point(avg);
        let (ub, vb) = b.closest_point(avg);
        let seed = Seed {
            p: avg,
            uva: Vec2::new(ua, va),
            uvb: Vec2::new(ub, vb),
        };
        let junction = solve_tangency(a, b, &seed, tol)
            .or_else(|| alternate_projection(a, b, &seed, tol))
            .unwrap_or(seed);
        for &m in &members {
            let (ci, at_end, _) = tangent_ends[m];
            let pts = &mut chains[ci].0;
            // Drop the points inside the zone next to this end.
            if at_end {
                while pts.len() > 2 && normal_sin(a, b, &pts[pts.len() - 1]) < zone {
                    pts.pop();
                }
            } else {
                while pts.len() > 2 && normal_sin(a, b, &pts[0]) < zone {
                    pts.remove(0);
                }
            }
            let hint = if at_end { pts[pts.len() - 1] } else { pts[0] };
            let uva = a.closest_point_near(junction.p, hint.uva);
            let uvb = b.closest_point_near(junction.p, hint.uvb);
            let j = Seed {
                p: junction.p,
                uva,
                uvb,
            };
            if at_end {
                pts.push(j);
            } else {
                pts.insert(0, j);
            }
        }
    }
    // 4. Closed chains: ends that meet, in space and in both parameter
    // spaces. Ends that meet in space only are a closed intersection
    // running across a seam (a periodic surface's, or a closed profile's
    // extrusion side): they stay open, each end keeping its own
    // parameters. Closing them sent the last span's pcurve back across
    // the whole face.
    let near = |p: Vec2, q: Vec2, r: &UvRect| {
        (p.x - q.x).abs() <= 1e-3 * r.u.length() && (p.y - q.y).abs() <= 1e-3 * r.v.length()
    };
    for (pts, closed) in chains.iter_mut() {
        let last = pts.len() - 1;
        if !*closed
            && pts.len() > 3
            && pts[0].p.distance(pts[last].p) <= tol.linear * 10.0
            && near(pts[0].uva, pts[last].uva, ra)
            && near(pts[0].uvb, pts[last].uvb, rb)
        {
            *closed = true;
            pts[last] = pts[0];
        }
    }
}

/// Locates a tangential contact of two surfaces near a seed: the point
/// that lies on both surfaces with parallel normals, by damped
/// Gauss–Newton on the six residuals `S_a − S_b` and `n_a × n_b`.
fn solve_tangency(a: &Surface, b: &Surface, seed: &Seed, tol: &Tolerance) -> Option<Seed> {
    let mut x = [seed.uva.x, seed.uva.y, seed.uvb.x, seed.uvb.y];
    let residual = |x: &[f64; 4]| -> [f64; 6] {
        let pa = a.eval(x[0], x[1]);
        let pb = b.eval(x[2], x[3]);
        let d = pa - pb;
        let c = a.normal(x[0], x[1]).cross(b.normal(x[2], x[3]));
        [d.x, d.y, d.z, c.x, c.y, c.z]
    };
    let norm2 = |r: &[f64; 6]| r.iter().map(|v| v * v).sum::<f64>();
    let mut lambda = 1e-6;
    let mut r = residual(&x);
    for _ in 0..60 {
        if norm2(&r).sqrt() <= tol.linear * 0.1 {
            break;
        }
        // Numeric Jacobian (6 × 4).
        let mut j = [[0.0f64; 4]; 6];
        for c in 0..4 {
            let h = 1e-7 * (1.0 + x[c].abs());
            let mut xp = x;
            xp[c] += h;
            let rp = residual(&xp);
            for row in 0..6 {
                j[row][c] = (rp[row] - r[row]) / h;
            }
        }
        // Normal equations with damping.
        let mut jtj = DMat4::ZERO;
        let mut jtr = DVec4::ZERO;
        for row in 0..6 {
            for c in 0..4 {
                jtr[c] += j[row][c] * r[row];
                for d in 0..4 {
                    jtj.col_mut(c)[d] += j[row][d] * j[row][c];
                }
            }
        }
        let mut improved = false;
        for _ in 0..8 {
            let mut m = jtj;
            for c in 0..4 {
                m.col_mut(c)[c] += lambda * (1.0 + jtj.col(c)[c]);
            }
            if m.determinant().abs() < 1e-300 {
                lambda *= 10.0;
                continue;
            }
            let delta = m.inverse() * (-jtr);
            let xn = [
                x[0] + delta.x,
                x[1] + delta.y,
                x[2] + delta.z,
                x[3] + delta.w,
            ];
            let rn = residual(&xn);
            if norm2(&rn) < norm2(&r) {
                x = xn;
                r = rn;
                lambda = (lambda / 4.0).max(1e-12);
                improved = true;
                break;
            }
            lambda *= 10.0;
        }
        if !improved {
            break;
        }
    }
    let pa = a.eval(x[0], x[1]);
    let pb = b.eval(x[2], x[3]);
    if pa.distance(pb) > tol.linear * 10.0 {
        return None;
    }
    Some(Seed {
        p: (pa + pb) * 0.5,
        uva: Vec2::new(x[0], x[1]),
        uvb: Vec2::new(x[2], x[3]),
    })
}

/// Traces the intersection onward from a chain end until the parameter
/// rectangles are left, a tangential contact is reached, or the step
/// fails. Returns the new points in order of travel.
fn trace_from(
    a: &Surface,
    ra: &UvRect,
    b: &Surface,
    rb: &UvRect,
    pts: &[Seed],
    at_end: bool,
    tol: &Tolerance,
    slop: f64,
) -> Vec<Seed> {
    let (end, prev) = if at_end {
        (pts[pts.len() - 1], pts[pts.len() - 2])
    } else {
        (pts[0], pts[1])
    };
    let mut step = end
        .p
        .distance(prev.p)
        .max(tol.linear * 100.0)
        .min(slop * 50.0);
    let mut dir = (end.p - prev.p).normalize_or_zero();
    let mut cur = end;
    let mut out = Vec::new();
    // A step across the seam of a surface that closes on itself without
    // being periodic (a closed profile's extrusion or revolution, as a
    // B-spline) projects onto the far side of its rectangle: it leaves the
    // rectangle as surely as one past a periodic surface's seam, and was
    // taken on, sending the pcurve back across the whole face. Such a step
    // moves a parameter much farther than the distance travelled can.
    let jumped = |p: &Seed, q: &Seed| -> bool {
        let d = p.p.distance(q.p);
        let far = |x0: f64, x1: f64, span: f64, speed: f64| {
            let dx = (x1 - x0).abs();
            dx > 0.25 * span && dx * speed > 4.0 * d
        };
        let sa = a.derivs(p.uva.x, p.uva.y);
        let sb = b.derivs(p.uvb.x, p.uvb.y);
        far(p.uva.x, q.uva.x, ra.u.length(), sa.du.length())
            || far(p.uva.y, q.uva.y, ra.v.length(), sa.dv.length())
            || far(p.uvb.x, q.uvb.x, rb.u.length(), sb.du.length())
            || far(p.uvb.y, q.uvb.y, rb.v.length(), sb.dv.length())
    };
    for _ in 0..400 {
        let guess = Seed {
            p: cur.p + dir * step,
            uva: a.closest_point_near(cur.p + dir * step, cur.uva),
            uvb: b.closest_point_near(cur.p + dir * step, cur.uvb),
        };
        let Some(next) = refine_seed(a, b, &guess, guess.p, dir, tol) else {
            step *= 0.5;
            if step < tol.linear * 10.0 {
                break;
            }
            continue;
        };
        let moved = next.p - cur.p;
        let d = moved.length();
        if d > step * 2.0 || d < tol.linear {
            step *= 0.5;
            if step < tol.linear * 10.0 {
                break;
            }
            continue;
        }
        let ndir = moved / d;
        if ndir.dot(dir) < 0.5 {
            // Sharp turn: likely a branch hop.
            break;
        }
        let leaves =
            !ra.contains(next.uva, 0.0) || !rb.contains(next.uvb, 0.0) || jumped(&cur, &next);
        if leaves {
            // Bisect onto the rectangle boundary so the chain ends exactly
            // on the seam instead of overshooting it.
            let (mut lo, mut hi) = (cur, next);
            for _ in 0..40 {
                if lo.p.distance(hi.p) <= tol.linear {
                    break;
                }
                let mp = (lo.p + hi.p) * 0.5;
                let guess = Seed {
                    p: mp,
                    uva: a.closest_point_near(mp, lo.uva),
                    uvb: b.closest_point_near(mp, lo.uvb),
                };
                let Some(m) = refine_seed(a, b, &guess, mp, dir, tol) else {
                    break;
                };
                if ra.contains(m.uva, 0.0) && rb.contains(m.uvb, 0.0) && !jumped(&lo, &m) {
                    lo = m;
                } else {
                    hi = m;
                }
            }
            if lo.p.distance(cur.p) > tol.linear {
                out.push(lo);
            }
            break;
        }
        out.push(next);
        if normal_sin(a, b, &next) < TANGENT_SIN {
            break;
        }
        dir = ndir;
        cur = next;
    }
    out
}

/// Refines a chain until every chord's midpoint lies within `chord_tol` of
/// the intersection (at most eight halvings).
fn refine_chords(
    a: &Surface,
    b: &Surface,
    chain: &[Seed],
    chord_tol: f64,
    tol: &Tolerance,
) -> Vec<Seed> {
    let mut clean = chain.to_vec();
    for _ in 0..8 {
        let mut refined: Vec<Seed> = Vec::with_capacity(clean.len() * 2);
        let mut changed = false;
        let n = clean.len();
        for i in 0..n - 1 {
            let s0 = clean[i];
            let s1 = clean[i + 1];
            refined.push(s0);
            let chord = s1.p - s0.p;
            let len = chord.length();
            if len <= tol.linear * 4.0 {
                continue;
            }
            // Inside a tangential contact zone the intersection is only
            // defined to within the slop: refinement would scatter.
            if normal_sin(a, b, &s0) < TANGENT_SIN * 2.0
                || normal_sin(a, b, &s1) < TANGENT_SIN * 2.0
            {
                continue;
            }
            let mid = Seed {
                p: (s0.p + s1.p) * 0.5,
                uva: (s0.uva + s1.uva) * 0.5,
                uvb: (s0.uvb + s1.uvb) * 0.5,
            };
            if let Some(m) = refine_seed(a, b, &mid, mid.p, chord / len, tol) {
                let dev = (m.p - (s0.p + chord * 0.5)).length();
                // Reject refinements that jump away from the chord.
                if dev > chord_tol && dev < len && refined.len() < 20_000 {
                    refined.push(m);
                    changed = true;
                }
            }
        }
        refined.push(clean[n - 1]);
        clean = refined;
        if !changed {
            break;
        }
    }
    clean
}

/// Fits an interpolating spline through a refined chain, verifying the
/// result against the true intersection at parameter midpoints.
fn fit_chain(
    a: &Surface,
    b: &Surface,
    clean: Vec<Seed>,
    closed: bool,
    tol: &Tolerance,
    fit_tol: f64,
) -> Option<SsiCurve> {
    // Chord-based refinement first, to the fit tolerance. A long, tightly
    // bent intersection (an extruded spline profile's) needs more points
    // than an interpolation takes at that chord, and then no curve came out
    // at all: the chord is loosened until the points fit, and the cubic's
    // own check below adds the points it needs.
    let budget = MAX_INTERPOLATION_POINTS / 2;
    let mut chord_tol = fit_tol;
    let mut clean = loop {
        let refined = refine_chords(a, b, &clean, chord_tol, tol);
        if refined.len() <= budget || chord_tol >= fit_tol * 1e4 {
            break refined;
        }
        chord_tol *= 10.0;
    };
    // A marched chain longer than that even unrefined keeps every few
    // points.
    if clean.len() > budget {
        let step = clean.len().div_ceil(budget);
        let last = *clean.last().unwrap();
        clean = clean.into_iter().step_by(step).collect();
        if clean.last().is_some_and(|l| l.p != last.p) {
            clean.push(last);
        }
    }
    if closed
        && let Some(first) = clean.first().copied()
        && clean
            .last()
            .is_some_and(|l| l.p.distance(first.p) > tol.linear)
    {
        clean.push(first);
    }
    if clean.len() < 2 {
        return None;
    }
    let mut fitted = None;
    for _round in 0..8 {
        let mut params = vec![0.0; clean.len()];
        for i in 1..clean.len() {
            params[i] = params[i - 1] + clean[i].p.distance(clean[i - 1].p);
        }
        let p3: Vec<Point3> = clean.iter().map(|s| s.p).collect();
        let pa: Vec<Point3> = clean
            .iter()
            .map(|s| Vec3::new(s.uva.x, s.uva.y, 0.0))
            .collect();
        let pb: Vec<Point3> = clean
            .iter()
            .map(|s| Vec3::new(s.uvb.x, s.uvb.y, 0.0))
            .collect();
        let (Ok(c3), Ok(ca), Ok(cb)) = (
            Nurbs::interpolate_with_params(&p3, &params, 3),
            Nurbs::interpolate_with_params(&pa, &params, 3),
            Nurbs::interpolate_with_params(&pb, &params, 3),
        ) else {
            break;
        };
        let mut next: Vec<Seed> = Vec::with_capacity(clean.len() * 2);
        let mut inserted = false;
        for i in 0..clean.len() - 1 {
            next.push(clean[i]);
            if params[i + 1] - params[i] <= tol.linear * 4.0 {
                continue;
            }
            if normal_sin(a, b, &clean[i]) < TANGENT_SIN * 2.0
                || normal_sin(a, b, &clean[i + 1]) < TANGENT_SIN * 2.0
            {
                continue;
            }
            let tm = 0.5 * (params[i] + params[i + 1]);
            let q = c3.eval(tm);
            let tangent = c3.deriv(tm).normalize_or_zero();
            let ua = ca.eval(tm);
            let ub = cb.eval(tm);
            let seed = Seed {
                p: q,
                uva: Vec2::new(ua.x, ua.y),
                uvb: Vec2::new(ub.x, ub.y),
            };
            if let Some(r) = refine_seed(a, b, &seed, q, tangent, tol) {
                let chord = clean[i + 1].p.distance(clean[i].p);
                let dev =
                    r.p.distance(q)
                        .max(a.eval(ua.x, ua.y).distance(q))
                        .max(b.eval(ub.x, ub.y).distance(q));
                if dev > fit_tol && r.p.distance(q) < chord && next.len() < 20_000 {
                    next.push(r);
                    inserted = true;
                }
            }
        }
        next.push(*clean.last().unwrap());
        fitted = Some((c3, ca, cb));
        if !inserted || next.len() > 20_000 {
            break;
        }
        clean = next;
    }
    let (c3, ca, cb) = fitted?;
    let interval = c3.domain();
    Some(SsiCurve {
        curve: Curve3::BSpline(c3),
        interval,
        pc_a: Curve2::BSpline(ca),
        pc_b: Curve2::BSpline(cb),
        closed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pcurve::pcurve_deviation;
    use cad_math::Plane;

    fn check_curve(c: &SsiCurve, a: &Surface, b: &Surface, tol: f64) {
        for i in 0..=40 {
            let t = c.interval.lerp(i as f64 / 40.0);
            let p = c.curve.eval(t);
            assert!(
                a.distance(p) < tol,
                "point off surface a by {}",
                a.distance(p)
            );
            assert!(
                b.distance(p) < tol,
                "point off surface b by {}",
                b.distance(p)
            );
        }
        assert!(pcurve_deviation(&c.curve, c.interval, a, &c.pc_a, 40) < tol * 10.0);
        assert!(pcurve_deviation(&c.curve, c.interval, b, &c.pc_b, 40) < tol * 10.0);
    }

    #[test]
    fn plane_plane_and_plane_cylinder() {
        let tol = Tolerance::default();
        let big = UvRect::new(Interval::new(-10.0, 10.0), Interval::new(-10.0, 10.0));
        let a = Surface::plane(Frame::IDENTITY);
        let b = Surface::plane(Frame::from_normal(Vec3::new(2.0, 0.0, 0.0), Vec3::X));
        let r = surface_surface(&a, &big, &b, &big, &tol, 1e-4);
        assert_eq!(r.curves.len(), 1);
        assert!(!r.closed_any());
        check_curve(&r.curves[0], &a, &b, 1e-9);
        assert!((r.curves[0].interval.length() - 20.0).abs() < 1e-9);
        // Oblique plane through a cylinder: ellipse
        let cyl = Surface::cylinder(Frame::IDENTITY, 2.0);
        let cyl_rect = UvRect::new(Interval::new(0.0, TAU), Interval::new(-5.0, 5.0));
        let tilted = Surface::plane(Frame::from_normal(Vec3::ZERO, Vec3::new(0.0, 1.0, 1.0)));
        let r = surface_surface(&tilted, &big, &cyl, &cyl_rect, &tol, 1e-4);
        assert_eq!(r.curves.len(), 1);
        assert!(matches!(r.curves[0].curve, Curve3::Ellipse(_)));
        check_curve(&r.curves[0], &tilted, &cyl, 1e-4);
        // Plane parallel to the axis: two lines
        let side = Surface::plane(Frame::from_normal(Vec3::new(1.0, 0.0, 0.0), Vec3::X));
        let r = surface_surface(&side, &big, &cyl, &cyl_rect, &tol, 1e-4);
        assert_eq!(r.curves.len(), 2);
        for c in &r.curves {
            check_curve(c, &side, &cyl, 1e-9);
            assert!(
                (c.interval.length() - 10.0).abs() < 1e-6,
                "{:?}",
                c.interval
            );
        }
        // Perpendicular: circle
        let top = Surface::plane(Frame::from_normal(Vec3::new(0.0, 0.0, 1.0), Vec3::Z));
        let r = surface_surface(&top, &big, &cyl, &cyl_rect, &tol, 1e-4);
        assert_eq!(r.curves.len(), 1);
        assert!(r.curves[0].closed);
        check_curve(&r.curves[0], &top, &cyl, 1e-9);
        // Coincident planes
        let r = surface_surface(
            &a,
            &big,
            &Surface::plane(Frame::IDENTITY.flipped()),
            &big,
            &tol,
            1e-4,
        );
        assert!(r.coincident);
    }

    impl SsiResult {
        fn closed_any(&self) -> bool {
            self.curves.iter().any(|c| c.closed)
        }
    }

    #[test]
    fn spheres_and_parallel_cylinders() {
        let tol = Tolerance::default();
        let sa = Surface::sphere(Frame::IDENTITY, 2.0);
        let sb = Surface::sphere(Frame::from_normal(Vec3::new(3.0, 0.0, 0.0), Vec3::Z), 2.0);
        let full = UvRect::new(Interval::new(0.0, TAU), Interval::new(-1.5, 1.5));
        let r = surface_surface(&sa, &full, &sb, &full, &tol, 1e-4);
        assert_eq!(r.curves.len(), 1);
        check_curve(&r.curves[0], &sa, &sb, 1e-4);
        let ca = Surface::cylinder(Frame::IDENTITY, 2.0);
        let cb = Surface::cylinder(Frame::from_normal(Vec3::new(3.0, 0.0, 0.0), Vec3::Z), 2.0);
        let rect = UvRect::new(Interval::new(0.0, TAU), Interval::new(0.0, 4.0));
        let r = surface_surface(&ca, &rect, &cb, &rect, &tol, 1e-4);
        assert_eq!(r.curves.len(), 2);
        for c in &r.curves {
            check_curve(c, &ca, &cb, 1e-9);
            assert!((c.interval.length() - 4.0).abs() < 1e-6);
        }
        let plane = Surface::plane(Frame::from_normal(Vec3::new(0.0, 0.0, 1.0), Vec3::Z));
        let big = UvRect::new(Interval::new(-10.0, 10.0), Interval::new(-10.0, 10.0));
        let r = surface_surface(&plane, &big, &sa, &full, &tol, 1e-4);
        assert_eq!(r.curves.len(), 1);
        check_curve(&r.curves[0], &plane, &sa, 1e-9);
        match &r.curves[0].curve {
            Curve3::Circle(c) => assert!((c.radius - 3f64.sqrt()).abs() < 1e-12),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn marching_crossed_cylinders() {
        let tol = Tolerance::default();
        let ca = Surface::cylinder(Frame::IDENTITY, 1.0);
        let cb = Surface::cylinder(Frame::from_normal(Vec3::ZERO, Vec3::X), 1.0);
        let rect = UvRect::new(Interval::new(0.0, TAU), Interval::new(-3.0, 3.0));
        let r = surface_surface(&ca, &rect, &cb, &rect, &tol, 1e-4);
        assert!(!r.coincident);
        assert!(!r.curves.is_empty(), "no curves");
        let mut total_len = 0.0;
        for c in &r.curves {
            check_curve(c, &ca, &cb, 2e-4);
            total_len += c.curve.length(c.interval);
        }
        // Two equal cylinders meet in two ellipses of semi-axes (√2, 1):
        // perimeter ≈ 7.6404 each.
        assert!(
            (total_len - 2.0 * 7.640_395_578).abs() < 0.05,
            "total length {total_len}"
        );
        // Torus/plane oblique via marching
        let torus = Surface::torus(Frame::IDENTITY, 3.0, 1.0);
        let plane = Surface::plane(Frame::from_normal(Vec3::ZERO, Vec3::new(0.0, 0.3, 1.0)));
        let big = UvRect::new(Interval::new(-10.0, 10.0), Interval::new(-10.0, 10.0));
        let tr = UvRect::new(Interval::new(0.0, TAU), Interval::new(0.0, TAU));
        let r = surface_surface(&plane, &big, &torus, &tr, &tol, 1e-4);
        assert!(!r.curves.is_empty());
        for c in &r.curves {
            check_curve(c, &plane, &torus, 2e-4);
        }
        let _ = Plane::XY;
    }

    /// Coaxial cylinders meet cones and tori in circles, found exactly (a
    /// chamfer's or fillet's tool at a hole; marching them took tenths of a
    /// second each).
    #[test]
    fn coaxial_cylinder_cone_and_torus() {
        let tol = Tolerance::default();
        let cyl = Surface::cylinder(Frame::IDENTITY, 2.0);
        let cr = UvRect::new(Interval::new(0.0, TAU), Interval::new(-5.0, 15.0));
        // A cone r 2.5 at z 10 narrowing downwards to r 2 at z 9.5.
        let cone = Surface::Cone(crate::surface::Cone {
            frame: Frame::from_normal(Vec3::new(0.0, 0.0, 10.0), Vec3::Z),
            radius: 2.5,
            half_angle: std::f64::consts::FRAC_PI_4,
        });
        let kr = UvRect::new(Interval::new(0.0, TAU), Interval::new(-1.0, 0.0));
        for (a, ra, b, rb) in [(&cyl, &cr, &cone, &kr), (&cone, &kr, &cyl, &cr)] {
            let r = surface_surface(a, ra, b, rb, &tol, 1e-4);
            assert_eq!(r.curves.len(), 1);
            check_curve(&r.curves[0], a, b, 1e-9);
            let p = r.curves[0].curve.eval(0.3);
            assert!((p.z - 9.5).abs() < 1e-9, "{p:?}");
        }
        // A fillet's torus tangent to the hole's wall, and one crossing it.
        let tr = UvRect::new(Interval::new(0.0, TAU), Interval::new(0.0, TAU));
        for (major, n) in [(2.5, 1), (2.3, 2)] {
            let torus = Surface::torus(
                Frame::from_normal(Vec3::new(0.0, 0.0, 9.5), Vec3::Z),
                major,
                0.5,
            );
            let r = surface_surface(&cyl, &cr, &torus, &tr, &tol, 1e-4);
            assert_eq!(r.curves.len(), n, "R {major}");
            for c in &r.curves {
                check_curve(c, &cyl, &torus, 1e-7);
            }
        }
    }

    /// A closed, tightly bent profile (a handle's outline in the x-z plane)
    /// extruded 30 along +y from y = -15: the side's ruled B-spline.
    fn handle_side() -> (Nurbs, Surface) {
        let pts: Vec<Point3> = [
            [-5.0, 2.0],
            [-45.0, -2.0],
            [-90.0, -12.0],
            [-130.0, -22.0],
            [-150.0, -30.0],
            [-158.0, -45.0],
            [-150.0, -62.0],
            [-110.0, -63.0],
            [-70.0, -53.0],
            [-35.0, -45.0],
            [-5.0, -41.0],
            [8.0, -20.0],
        ]
        .iter()
        .map(|p| Vec3::new(p[1], -15.0, p[0]))
        .collect();
        let profile = Nurbs::interpolate_closed(&pts, &vec![None; pts.len()], 3).unwrap();
        let sweep = Vec3::new(0.0, 30.0, 0.0);
        let mut ctrl = Vec::new();
        for c in &profile.ctrl {
            ctrl.push(*c);
            ctrl.push(*c + DVec4::new(sweep.x, sweep.y, sweep.z, 0.0) * c.w);
        }
        let s = NurbsSurface::new(
            profile.degree,
            1,
            profile.knots.clone(),
            vec![0.0, 0.0, 1.0, 1.0],
            profile.ctrl.len(),
            2,
            ctrl,
        )
        .unwrap();
        (profile, Surface::BSpline(s))
    }

    /// The curve lies on both surfaces exactly, by its pcurves (a
    /// B-spline's closest-point search stops at 1e-6).
    fn exact_on(c: &SsiCurve, a: &Surface, b: &Surface) {
        for (s, pc) in [(a, &c.pc_a), (b, &c.pc_b)] {
            let dev = pcurve_deviation(&c.curve, c.interval, s, pc, 400);
            assert!(dev < 1e-9, "pcurve off {:?} by {dev}: {pc:?}", s.kind());
            if let Some(f) = s.implicit(c.curve.eval(c.interval.mid())) {
                assert!(f.abs() < 1e-9, "off the plane by {f}");
            }
        }
    }

    /// A plane across an extruded profile meets it in the profile carried
    /// onto the plane, exactly; square to the sweep it is an iso-curve
    /// closing across the side's seam. Marching found no curve at all here
    /// (more points than an interpolation takes), and a plane split of a
    /// closed spline extrusion came back empty.
    #[test]
    fn plane_across_an_extrusion_is_exact() {
        let tol = Tolerance::default();
        let (profile, side) = handle_side();
        let (du, dv) = side.domain();
        let rect = UvRect::new(du, dv);
        let big = UvRect::new(Interval::new(-500.0, 500.0), Interval::new(-500.0, 500.0));
        let length = Curve3::BSpline(profile.clone()).length(profile.domain());
        let square = Surface::plane(Frame::from_normal(Vec3::new(0.0, 3.0, 0.0), Vec3::Y));
        for (a, ra, b, rb, plane_first) in [
            (&square, &big, &side, &rect, true),
            (&side, &rect, &square, &big, false),
        ] {
            let r = surface_surface(a, ra, b, rb, &tol, 1e-5);
            assert_eq!(r.curves.len(), 1);
            let c = &r.curves[0];
            assert!(c.closed);
            exact_on(c, a, b);
            assert!((c.curve.length(c.interval) - length).abs() < 1e-9 * length);
            // On the side: v = 0.6 from one side of the seam to the other.
            let pc = if plane_first { &c.pc_b } else { &c.pc_a };
            assert!(matches!(pc, Curve2::Line(_)), "{pc:?}");
            assert!(pc.eval(c.interval.t0).distance(Vec2::new(du.t0, 0.6)) < 1e-12);
            assert!(pc.eval(c.interval.t1).distance(Vec2::new(du.t1, 0.6)) < 1e-12);
        }
        // Tilted, through the far cap: pieces of the carried profile, kept
        // on the side, each ending on a cap's edge (v = 0 or 1).
        let tilted = Surface::plane(Frame::from_normal(
            Vec3::new(-20.0, 0.0, -80.0),
            Vec3::new(0.0, 1.0, 0.3).normalize(),
        ));
        let r = surface_surface(&tilted, &big, &side, &rect, &tol, 1e-5);
        assert!(r.curves.len() >= 2, "{} curves", r.curves.len());
        for c in &r.curves {
            assert!(!c.closed);
            exact_on(c, &tilted, &side);
            for t in [c.interval.t0, c.interval.t1] {
                let v = c.pc_b.eval(t).y;
                let on_seam = (c.pc_b.eval(t).x - du.t0).abs() < 1e-12
                    || (c.pc_b.eval(t).x - du.t1).abs() < 1e-12;
                assert!(v.abs() < 1e-6 || (v - 1.0).abs() < 1e-6 || on_seam, "v {v}");
            }
        }
        // Parallel to the sweep: left to marching (lines along y).
        let along = Surface::plane(Frame::from_normal(Vec3::new(-30.0, 0.0, 0.0), Vec3::X));
        let r = surface_surface(&along, &big, &side, &rect, &tol, 1e-5);
        assert!(!r.curves.is_empty());
        for c in &r.curves {
            check_curve(c, &along, &side, 1e-4);
        }
    }

    /// The same intersection marched: a long, tightly bent curve needs more
    /// points at the fit tolerance's chord than an interpolation takes (no
    /// curve came out), and it closes across the side's seam, where the
    /// chain's ends must keep their own sides of the seam (the last span's
    /// pcurve ran back across the whole face).
    #[test]
    fn marching_a_long_closed_intersection_across_a_seam() {
        let tol = Tolerance::default();
        let (profile, side) = handle_side();
        let (du, dv) = side.domain();
        let rect = UvRect::new(du, dv);
        let big = UvRect::new(Interval::new(-500.0, 500.0), Interval::new(-500.0, 500.0));
        let length = Curve3::BSpline(profile.clone()).length(profile.domain());
        let square = Surface::plane(Frame::from_normal(Vec3::new(0.0, 3.0, 0.0), Vec3::Y));
        let r = march(&side, &rect, &square, &big, &tol, 1e-5);
        assert!(!r.curves.is_empty(), "no curve");
        let mut total = 0.0;
        for c in &r.curves {
            check_curve(c, &side, &square, 1e-4);
            // Fine sampling: no span of the pcurve jumps across the face.
            let dev = pcurve_deviation(&c.curve, c.interval, &side, &c.pc_a, 5000);
            assert!(dev < 1e-3, "pcurve off by {dev}");
            total += c.curve.length(c.interval);
        }
        assert!(
            (total - length).abs() < 1e-3 * length,
            "{total} vs {length}"
        );
    }

    /// A plane square to a torus's axis off its centre meets it in circles
    /// on the plane (they used to come out mirrored about the centre, off
    /// the plane, and a fillet's tangent circle was then fitted slowly).
    #[test]
    fn plane_square_to_a_torus_axis_off_its_centre() {
        let tol = Tolerance::default();
        let torus = Surface::torus(Frame::IDENTITY, 3.0, 0.5);
        let tr = UvRect::new(Interval::new(0.0, TAU), Interval::new(0.0, TAU));
        let big = UvRect::new(Interval::new(-10.0, 10.0), Interval::new(-10.0, 10.0));
        for (z, n, radii) in [
            (0.3, Vec3::Z, vec![2.6, 3.4]),
            (0.3, -Vec3::Z, vec![2.6, 3.4]),
            (-0.3, Vec3::Z, vec![2.6, 3.4]),
            (0.5, Vec3::Z, vec![3.0]),
            (-0.5, -Vec3::Z, vec![3.0]),
        ] {
            let plane = Surface::plane(Frame::from_normal(Vec3::new(0.0, 0.0, z), n));
            let r = surface_surface(&plane, &big, &torus, &tr, &tol, 1e-4);
            assert_eq!(r.curves.len(), radii.len(), "z {z}");
            for (c, want) in r.curves.iter().zip(&radii) {
                check_curve(c, &plane, &torus, 1e-9);
                match &c.curve {
                    Curve3::Circle(ci) => assert!((ci.radius - want).abs() < 1e-9),
                    other => panic!("not a circle: {other:?}"),
                }
            }
        }
    }
}

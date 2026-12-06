//! Parameter-space curves (pcurves): the image of a 3D edge curve in a
//! surface's `(u, v)` domain, sharing the 3D curve's parameterisation.

use crate::curve2::{Circle2, Curve2, Line2};
use crate::curve3::Curve3;
use crate::fit::interpolate_fn;
use crate::nurbs::Nurbs;
use crate::surface::{SeedGrid, Surface};
use cad_math::{DVec4, Interval, Tolerance, Vec2, Vec3};
use std::f64::consts::{PI, TAU};

/// Builds a pcurve for `curve` over `interval` on `surface`.
///
/// Exact 2D primitives are produced where the parameterisations line up
/// (lines and circles on aligned planes, iso-lines on cylinders and cones);
/// otherwise an interpolating cubic B-spline in `(u, v)` is fitted so that
/// `surface.eval(pcurve(t)) ≈ curve.eval(t)` within `fit_tol`.
/// `hint` selects the periodic branch / seam side at `interval.t0`.
pub fn fit_pcurve(
    curve: &Curve3,
    interval: Interval,
    surface: &Surface,
    tol: &Tolerance,
    fit_tol: f64,
    hint: Option<Vec2>,
) -> Curve2 {
    fit_pcurve_hinted(curve, interval, surface, tol, fit_tol, hint, false)
}

/// Like [`fit_pcurve`], with the hint applying at `interval.t1` when
/// `hint_at_end` is set (the traversal start of a reversed coedge). The
/// parameter-space image is tracked continuously from the hinted end.
pub fn fit_pcurve_hinted(
    curve: &Curve3,
    interval: Interval,
    surface: &Surface,
    tol: &Tolerance,
    fit_tol: f64,
    hint: Option<Vec2>,
    hint_at_end: bool,
) -> Curve2 {
    let grid = SeedGrid::default();
    fit_pcurve_in(
        curve,
        interval,
        surface,
        tol,
        fit_tol,
        hint,
        hint_at_end,
        &grid,
    )
}

/// [`fit_pcurve_hinted`] with the global search of a B-spline surface
/// seeded from `grid` (see [`Surface::closest_point_near_in`]), shared by
/// every pcurve fitted on the same surface.
#[allow(clippy::too_many_arguments)]
pub fn fit_pcurve_in(
    curve: &Curve3,
    interval: Interval,
    surface: &Surface,
    tol: &Tolerance,
    fit_tol: f64,
    hint: Option<Vec2>,
    hint_at_end: bool,
    grid: &SeedGrid,
) -> Curve2 {
    if let Some(exact) = exact_pcurve(curve, interval, surface, tol, hint, hint_at_end) {
        return exact;
    }
    let from_end = hint.is_some() && hint_at_end;
    let seed_uv = match hint {
        Some(h) => {
            let t = if hint_at_end {
                interval.t1
            } else {
                interval.t0
            };
            surface.closest_point_near_in(curve.eval(t), h, grid)
        }
        None => {
            // Seed from a point slightly inside the interval so that curve
            // ends lying on a surface seam resolve to a consistent branch.
            let inner = curve.eval(interval.lerp(1e-3));
            let (u, v) = surface.closest_point(inner);
            surface.closest_point_near_in(curve.eval(interval.t0), Vec2::new(u, v), grid)
        }
    };
    // Track uv continuously along the curve from the seeded end.
    let steps = 64usize;
    // Each tracked point keeps its distance from the curve (B-spline
    // surfaces only; the others project exactly).
    let spline = matches!(surface, Surface::BSpline(_));
    let gap = |uv: Vec2, p: Vec3| {
        if spline {
            surface.eval(uv.x, uv.y).distance(p)
        } else {
            0.0
        }
    };
    let mut track: Vec<(f64, Vec2, f64)> = vec![(0.0, Vec2::ZERO, 0.0); steps + 1];
    let mut h = seed_uv;
    for k in 0..=steps {
        let i = if from_end { steps - k } else { k };
        let t = interval.lerp(i as f64 / steps as f64);
        let p = curve.eval(t);
        let uv = surface.closest_point_near_in(p, h, grid);
        track[i] = (t, uv, gap(uv, p));
        h = uv;
    }
    // The samples of the fit start from the nearest tracked point, at most
    // half a tracking step away. A sample that lands no farther off the
    // surface than the tracked points around it is where the checked
    // track is, and needs no global search (that search was most of the
    // fitting time of edges lying off their surface); one that lands
    // farther gets it.
    let lookup = move |t: f64| -> Vec3 {
        let idx = (((t - interval.t0) / interval.length().max(1e-300)) * steps as f64)
            .round()
            .clamp(0.0, steps as f64) as usize;
        let p = curve.eval(t);
        let mut uv = surface.closest_point_from(p, track[idx].1);
        if spline {
            let around = track[idx.saturating_sub(1)..=(idx + 1).min(steps)]
                .iter()
                .fold(0.0f64, |m, x| m.max(x.2));
            let d = gap(uv, p);
            if d > 1e-6 && d > 2.0 * around + 1e-6 {
                uv = surface.closest_point_near_in(p, track[idx].1, grid);
            }
        }
        Vec3::new(uv.x, uv.y, 0.0)
    };
    let d = surface.derivs(seed_uv.x, seed_uv.y);
    let metric = d.du.length().max(d.dv.length()).max(1e-9);
    let uv_tol = (fit_tol / metric).max(1e-9);
    let (nurbs, _) = interpolate_fn(&lookup, interval, uv_tol, 8);
    Curve2::BSpline(nurbs)
}

fn exact_pcurve(
    curve: &Curve3,
    interval: Interval,
    surface: &Surface,
    tol: &Tolerance,
    hint: Option<Vec2>,
    at_end: bool,
) -> Option<Curve2> {
    let hx = hint.map(|h| h.x);
    let hy = hint.map(|h| h.y);
    let span = interval.length();
    match (surface, curve) {
        (Surface::Plane(ps), Curve3::Line(l)) => {
            let f = &ps.frame;
            if !tol.dir_perp(l.dir, f.z) || f.plane().signed_distance(l.origin).abs() > tol.linear {
                return None;
            }
            Some(Curve2::Line(Line2 {
                origin: f.world_to_uv(l.origin),
                dir: f.vec_to_uv(l.dir).normalize(),
            }))
        }
        (Surface::Plane(ps), Curve3::BSpline(n)) => {
            // A B-spline in the plane: its image in the plane's coordinates
            // is the affine image of its control net, exact and in the same
            // parameterisation (fitting it took most of the time of walls
            // and caps along splines).
            let f = &ps.frame;
            let plane = f.plane();
            let ctrl = n
                .ctrl
                .iter()
                .map(|h| {
                    let p = Vec3::new(h.x, h.y, h.z) / h.w;
                    (plane.signed_distance(p).abs() <= tol.linear).then(|| {
                        let uv = f.world_to_uv(p);
                        DVec4::new(uv.x * h.w, uv.y * h.w, 0.0, h.w)
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            Some(Curve2::BSpline(Nurbs {
                degree: n.degree,
                knots: n.knots.clone(),
                ctrl,
            }))
        }
        (Surface::Plane(ps), Curve3::Circle(c)) => {
            let f = &ps.frame;
            if !tol.dir_parallel(c.frame.z, f.z)
                || f.plane().signed_distance(c.frame.origin).abs() > tol.linear
            {
                return None;
            }
            let center = f.world_to_uv(c.frame.origin);
            if tol.dir_eq(c.frame.z, f.z) && tol.dir_eq(c.frame.x, f.x) {
                return Some(Curve2::Circle(Circle2 {
                    center,
                    radius: c.radius,
                    cw: false,
                }));
            }
            // A circle in the plane starting elsewhere or running the other
            // way: the same circle in parameter space, turned (an ellipse
            // with equal axes keeps the phase).
            let xdir = f.vec_to_uv(c.frame.x).normalize();
            let ydir = f.vec_to_uv(c.frame.y);
            Some(Curve2::Ellipse(crate::curve2::Ellipse2 {
                center,
                xdir,
                a: c.radius,
                b: c.radius,
                cw: xdir.perp().dot(ydir) < 0.0,
            }))
        }
        (Surface::Cylinder(cy), Curve3::Line(l)) => {
            if !tol.dir_parallel(l.dir, cy.frame.z) || (surface.distance(l.origin)) > tol.linear {
                return None;
            }
            let (u, v0) = surface.closest_point(l.origin);
            let u = branch_span(u, 0.0, hx, at_end, TAU);
            let sign = l.dir.dot(cy.frame.z).signum();
            Some(linear_uv(
                Vec2::new(u, v0 + interval.t0 * sign),
                Vec2::new(u, v0 + interval.t1 * sign),
                interval,
            ))
        }
        (Surface::Cylinder(cy), Curve3::Circle(c)) => {
            if !tol.dir_eq(c.frame.z, cy.frame.z)
                || !tol.dir_eq(c.frame.x, cy.frame.x)
                || !tol.eq(c.radius, cy.radius)
            {
                return None;
            }
            let d = c.frame.origin - cy.frame.origin;
            if d.cross(cy.frame.z).length() > tol.linear {
                return None;
            }
            let v = d.dot(cy.frame.z);
            let u0 = branch_span(interval.t0, span, hx, at_end, TAU);
            Some(linear_uv(
                Vec2::new(u0, v),
                Vec2::new(u0 + span, v),
                interval,
            ))
        }
        (Surface::Cone(co), Curve3::Circle(c)) => {
            if !tol.dir_eq(c.frame.z, co.frame.z) || !tol.dir_eq(c.frame.x, co.frame.x) {
                return None;
            }
            let d = c.frame.origin - co.frame.origin;
            if d.cross(co.frame.z).length() > tol.linear {
                return None;
            }
            let v = d.dot(co.frame.z);
            if !tol.eq(co.radius + v * co.half_angle.tan(), c.radius) {
                return None;
            }
            let u0 = branch_span(interval.t0, span, hx, at_end, TAU);
            Some(linear_uv(
                Vec2::new(u0, v),
                Vec2::new(u0 + span, v),
                interval,
            ))
        }
        (Surface::Cone(co), Curve3::Line(l)) => {
            if surface.distance(l.at(interval.t0)) > tol.linear
                || surface.distance(l.at(interval.t1)) > tol.linear
            {
                return None;
            }
            let (u0, v0) = surface.closest_point(l.at(interval.t0));
            let (u1, v1) = surface.closest_point(l.at(interval.t1));
            // The angle is undefined at the apex: take it from the end that
            // is farther from the axis.
            let rho = |v: f64| (co.radius + v * co.half_angle.tan()).abs();
            let (apex0, apex1) = (rho(v0) < tol.linear * 10.0, rho(v1) < tol.linear * 10.0);
            if apex0 && apex1 {
                return None;
            }
            let u = if apex0 {
                u1
            } else if apex1 {
                u0
            } else {
                if !tol.angle_eq(u0, u1) && (u0 - u1).abs() < TAU - 1e-6 {
                    return None;
                }
                u0
            };
            let u = branch_span(u, 0.0, hx, at_end, TAU);
            Some(linear_uv(Vec2::new(u, v0), Vec2::new(u, v1), interval))
        }
        (Surface::Sphere(sp), Curve3::Circle(c)) => {
            // Meridian (great circle whose plane contains the axis): the
            // pcurve is a straight line at constant `u` with `v` affine in
            // the circle parameter, as long as the arc stays on one side of
            // the poles.
            if tol.dir_perp(c.frame.z, sp.frame.z)
                && c.frame.origin.distance(sp.frame.origin) <= tol.linear
                && tol.eq(c.radius, sp.radius)
            {
                let alpha = c.frame.x.dot(sp.frame.z).atan2(c.frame.y.dot(sp.frame.z));
                // Shift so the mid-parameter lies in [-π/2, 3π/2).
                let mid = interval.mid() + alpha;
                let k = ((mid + PI / 2.0) / TAU).floor();
                let w = mid - k * TAU;
                let (v0, v1) = if w <= PI / 2.0 + tol.angular {
                    (interval.t0 + alpha - k * TAU, interval.t1 + alpha - k * TAU)
                } else {
                    (
                        PI - (interval.t0 + alpha - k * TAU),
                        PI - (interval.t1 + alpha - k * TAU),
                    )
                };
                let lim = PI / 2.0 + tol.angular * 10.0;
                if v0.abs() > lim || v1.abs() > lim {
                    return None;
                }
                let pm = c.at(interval.mid()) - sp.frame.origin;
                let (px, py) = (pm.dot(sp.frame.x), pm.dot(sp.frame.y));
                if px.hypot(py) <= tol.linear {
                    return None;
                }
                let u = branch_span(py.atan2(px), 0.0, hx, at_end, TAU);
                let v0 = v0.clamp(-PI / 2.0, PI / 2.0);
                let v1 = v1.clamp(-PI / 2.0, PI / 2.0);
                return Some(linear_uv(Vec2::new(u, v0), Vec2::new(u, v1), interval));
            }
            if !tol.dir_eq(c.frame.z, sp.frame.z) || !tol.dir_eq(c.frame.x, sp.frame.x) {
                return None;
            }
            let d = c.frame.origin - sp.frame.origin;
            if d.cross(sp.frame.z).length() > tol.linear {
                return None;
            }
            let z = d.dot(sp.frame.z);
            let v = (z / sp.radius).clamp(-1.0, 1.0).asin();
            if !tol.eq(sp.radius * v.cos(), c.radius) {
                return None;
            }
            let u0 = branch_span(interval.t0, span, hx, at_end, TAU);
            Some(linear_uv(
                Vec2::new(u0, v),
                Vec2::new(u0 + span, v),
                interval,
            ))
        }
        (Surface::Torus(to), Curve3::Circle(c)) => {
            if tol.dir_eq(c.frame.z, to.frame.z) && tol.dir_eq(c.frame.x, to.frame.x) {
                let d = c.frame.origin - to.frame.origin;
                if d.cross(to.frame.z).length() > tol.linear {
                    return None;
                }
                let (u, v) = surface.closest_point(c.frame.uv_to_world(Vec2::new(c.radius, 0.0)));
                if !tol.pt_eq(surface.eval(u, v), c.at(0.0)) {
                    return None;
                }
                let u0 = branch_span(interval.t0, span, hx, at_end, TAU);
                let v = branch_span(v, 0.0, hy, at_end, TAU);
                return Some(linear_uv(
                    Vec2::new(u0, v),
                    Vec2::new(u0 + span, v),
                    interval,
                ));
            }
            if tol.dir_eq(c.frame.y, to.frame.z) && tol.eq(c.radius, to.minor) {
                let (u, v0) = surface.closest_point(c.at(0.0));
                if !tol.pt_eq(surface.eval(u, v0), c.at(0.0))
                    || !tol.pt_eq(surface.eval(u, v0 + 0.5), c.at(0.5))
                {
                    return None;
                }
                let u = branch_span(u, 0.0, hx, at_end, TAU);
                let v_start = branch_span(v0 + interval.t0, span, hy, at_end, TAU);
                return Some(linear_uv(
                    Vec2::new(u, v_start),
                    Vec2::new(u, v_start + span),
                    interval,
                ));
            }
            None
        }
        _ => None,
    }
}

/// Chooses the periodic branch of a linear parameter run `x(t0) = start`,
/// `x(t1) = start + delta` so that the hinted end lands near the hint.
fn branch_span(start: f64, delta: f64, hint: Option<f64>, at_end: bool, period: f64) -> f64 {
    match hint {
        None => start,
        Some(h) => {
            if at_end {
                let end = start + delta;
                end + ((h - end) / period).round() * period - delta
            } else {
                start + ((h - start) / period).round() * period
            }
        }
    }
}

/// Degree-1 B-spline in uv from `a` (at `interval.t0`) to `b` (at
/// `interval.t1`), sharing the curve parameterisation exactly.
pub fn linear_uv(a: Vec2, b: Vec2, interval: Interval) -> Curve2 {
    Curve2::BSpline(Nurbs {
        degree: 1,
        knots: vec![interval.t0, interval.t0, interval.t1, interval.t1],
        ctrl: vec![
            DVec4::new(a.x, a.y, 0.0, 1.0),
            DVec4::new(b.x, b.y, 0.0, 1.0),
        ],
    })
}

/// Maximum deviation between `surface(pcurve(t))` and `curve(t)` over
/// sampled parameters — a validation helper.
pub fn pcurve_deviation(
    curve: &Curve3,
    interval: Interval,
    surface: &Surface,
    pc: &Curve2,
    samples: usize,
) -> f64 {
    let mut worst = 0.0f64;
    for i in 0..=samples {
        let t = interval.lerp(i as f64 / samples as f64);
        let uv = pc.eval(t);
        worst = worst.max(surface.eval(uv.x, uv.y).distance(curve.eval(t)));
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_math::Frame;
    use std::f64::consts::{PI, TAU};

    #[test]
    fn exact_and_fitted_pcurves() {
        let tol = Tolerance::default();
        let f = Frame::IDENTITY;
        let cyl = Surface::cylinder(f, 2.0);
        // Circle on the cylinder at height 3
        let c = Curve3::circle(Vec3::new(0.0, 0.0, 3.0), Vec3::Z, 2.0);
        let pc = fit_pcurve(&c, Interval::new(0.0, TAU), &cyl, &tol, 1e-4, None);
        assert!(pcurve_deviation(&c, Interval::new(0.0, TAU), &cyl, &pc, 50) < 1e-9);
        // Generator line
        let l = Curve3::line(Vec3::new(2.0, 0.0, 0.0), Vec3::Z);
        let pc = fit_pcurve(&l, Interval::new(-1.0, 4.0), &cyl, &tol, 1e-4, None);
        assert!(pcurve_deviation(&l, Interval::new(-1.0, 4.0), &cyl, &pc, 20) < 1e-9);
        // Tilted plane section of the cylinder: an ellipse, fitted pcurve
        let plane = cad_math::Plane::new(Vec3::ZERO, Vec3::new(0.0, 1.0, 1.0));
        let n = plane.normal;
        let m = Vec3::Z.cross(n).normalize();
        let l_dir = n.cross(m).normalize();
        let a = 2.0 / n.dot(Vec3::Z).abs();
        let e = Curve3::Ellipse(crate::curve3::Ellipse3 {
            frame: Frame {
                origin: Vec3::ZERO,
                x: l_dir,
                y: m,
                z: l_dir.cross(m),
            },
            a,
            b: 2.0,
        });
        for i in 0..8 {
            assert!(cyl.distance(e.eval(i as f64 * 0.8)) < 1e-9);
        }
        let pc = fit_pcurve(&e, Interval::new(0.0, TAU), &cyl, &tol, 1e-5, None);
        let dev = pcurve_deviation(&e, Interval::new(0.0, TAU), &cyl, &pc, 200);
        assert!(dev < 2e-5, "deviation {dev}");
        // Sphere parallel circle
        let sph = Surface::sphere(f, 2.0);
        let v: f64 = 0.4;
        let pc_c = Curve3::circle(Vec3::new(0.0, 0.0, 2.0 * v.sin()), Vec3::Z, 2.0 * v.cos());
        let pc = fit_pcurve(&pc_c, Interval::new(0.0, PI), &sph, &tol, 1e-5, None);
        assert!(pcurve_deviation(&pc_c, Interval::new(0.0, PI), &sph, &pc, 40) < 1e-9);
        // Plane line / circle
        let pl = Surface::plane(f);
        let l = Curve3::line(Vec3::new(1.0, 1.0, 0.0), Vec3::new(1.0, 2.0, 0.0));
        match fit_pcurve(&l, Interval::new(0.0, 3.0), &pl, &tol, 1e-5, None) {
            Curve2::Line(_) => {}
            other => panic!("expected exact line, got {other:?}"),
        }
        let c = Curve3::circle(Vec3::new(1.0, 1.0, 0.0), Vec3::Z, 0.5);
        match fit_pcurve(&c, Interval::new(0.0, 1.0), &pl, &tol, 1e-5, None) {
            Curve2::Circle(c2) => assert!((c2.radius - 0.5).abs() < 1e-12),
            other => panic!("expected exact circle, got {other:?}"),
        }
        // A circle in the plane with its own start and either sense: exact
        // too (an ellipse with equal axes keeps the phase).
        for (x, z) in [
            (Vec3::new(0.6, 0.8, 0.0), Vec3::Z),
            (Vec3::new(0.0, 1.0, 0.0), -Vec3::Z),
        ] {
            let c = Curve3::Circle(crate::curve3::Circle3 {
                frame: Frame {
                    origin: Vec3::new(2.0, -1.0, 0.0),
                    x,
                    y: z.cross(x),
                    z,
                },
                radius: 1.5,
            });
            let iv = Interval::new(0.3, 5.0);
            let pc = fit_pcurve(&c, iv, &pl, &tol, 1e-5, None);
            assert!(matches!(pc, Curve2::Ellipse(_)), "{pc:?}");
            assert!(pcurve_deviation(&c, iv, &pl, &pc, 50) < 1e-9);
        }
    }

    /// A torus latitude (a fillet's tangent circle on a plate) has an exact
    /// pcurve, a straight segment of constant v, at any latitude.
    #[test]
    fn torus_latitudes_have_exact_pcurves() {
        let tol = Tolerance::default();
        let to = Surface::Torus(crate::surface::Torus {
            frame: Frame::IDENTITY,
            major: 3.0,
            minor: 0.5,
        });
        for v in [0.0f64, 0.7, PI / 2.0, -PI / 2.0, 2.5] {
            let c = Curve3::circle(
                Vec3::new(0.0, 0.0, 0.5 * v.sin()),
                Vec3::Z,
                3.0 + 0.5 * v.cos(),
            );
            let iv = Interval::new(0.0, TAU);
            let pc = fit_pcurve(&c, iv, &to, &tol, 1e-5, None);
            assert!(
                matches!(&pc, Curve2::BSpline(n) if n.degree == 1),
                "{v}: {pc:?}"
            );
            assert!(pcurve_deviation(&c, iv, &to, &pc, 40) < 1e-9, "{v}");
        }
        // Not a latitude (off the axis): fitted as before.
        let c = Curve3::circle(Vec3::new(0.1, 0.0, 0.5), Vec3::Z, 3.0);
        let pc = fit_pcurve(&c, Interval::new(0.0, 1.0), &to, &tol, 1e-5, None);
        assert!(!matches!(&pc, Curve2::BSpline(n) if n.degree == 1));
    }

    #[test]
    fn seam_branch_with_hint() {
        let tol = Tolerance::default();
        let cyl = Surface::cylinder(Frame::IDENTITY, 1.0);
        let c = Curve3::circle(Vec3::ZERO, Vec3::Z, 1.0);
        // Arc from 1.5π to 2.5π with hint near u=2π should stay continuous.
        let iv = Interval::raw(1.5 * PI, 2.5 * PI);
        let pc = fit_pcurve(&c, iv, &cyl, &tol, 1e-5, Some(Vec2::new(TAU, 0.0)));
        let a = pc.eval(iv.t0);
        let b = pc.eval(iv.t1);
        assert!((b.x - a.x - PI).abs() < 1e-9, "{a:?} {b:?}");
    }
}

//! Revolution of sketch profiles about an axis in the sketch plane.

use crate::builder::{build_shells, curve_to_3d, name_from, orient_loop, point_to_3d};
use crate::{ModelError, ModelResult};
use cad_brep::{Body, EdgeId, TopoName, VertexId};
use cad_geom::curve3::Circle3;
use cad_geom::pcurve::linear_uv;
use cad_geom::{Curve2, Curve3, Nurbs, NurbsSurface, Surface};
use cad_math::{DVec4, Frame, Interval, Point3, Tolerance, Transform, Vec2, Vec3};
use cad_sketch::{Profile, ProfileSegment};
use std::collections::HashMap;
use std::f64::consts::TAU;

/// Revolve axis (in sketch coordinates) and sweep angle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RevolveParams {
    /// A point on the axis.
    pub axis_origin: Vec2,
    /// Axis direction.
    pub axis_dir: Vec2,
    /// Sweep angle in radians, `0 < angle ≤ 2π`.
    pub angle: f64,
}

/// Revolves a closed profile lying in `frame` about an axis in the same
/// plane. The profile must lie on one side of the axis (touching allowed).
pub fn revolve(
    profile: &Profile,
    frame: &Frame,
    params: &RevolveParams,
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Body> {
    let loops: Vec<&[ProfileSegment]> = profile.loops().map(|l| l.as_slice()).collect();
    revolve_loops(
        &loops,
        profile.interior_point,
        profile.outer_polygon(),
        frame,
        params,
        feature,
        tol,
        true,
    )
}

/// Revolves chains of sketch curves (open or closed, each ordered head to
/// tail) into a surface body: the revolved faces without end caps. The
/// curves must lie on one side of the axis (touching allowed).
pub fn revolve_surface(
    chains: &[Vec<ProfileSegment>],
    frame: &Frame,
    params: &RevolveParams,
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Body> {
    let tess = cad_geom::TessTol::default();
    let samples: Vec<Vec2> = chains
        .iter()
        .flatten()
        .flat_map(|s| s.polyline(&tess))
        .collect();
    let dir = params
        .axis_dir
        .try_normalize()
        .ok_or_else(|| ModelError::Degenerate("zero axis direction".into()))?;
    // The side of the axis the curves lie on: their farthest sample.
    let side = samples
        .iter()
        .copied()
        .max_by(|a, b| {
            let da = (*a - params.axis_origin).perp_dot(dir).abs();
            let db = (*b - params.axis_origin).perp_dot(dir).abs();
            da.total_cmp(&db)
        })
        .ok_or_else(|| ModelError::Degenerate("no curves to revolve".into()))?;
    if (side - params.axis_origin).perp_dot(dir).abs() <= tol.linear * 10.0 {
        return Err(ModelError::Degenerate("the curves lie on the axis".into()));
    }
    let loops: Vec<&[ProfileSegment]> = chains.iter().map(|l| l.as_slice()).collect();
    revolve_loops(&loops, side, &samples, frame, params, feature, tol, false)
}

/// Revolves loops of profile segments; `side` is a point on the side of
/// the axis the material lies on and `check` the points that must not
/// cross the axis. `caps` closes a partial revolution with the profile
/// region at both ends (the first loop is the outer one).
fn revolve_loops(
    loops: &[&[ProfileSegment]],
    side: Vec2,
    check: &[Vec2],
    frame: &Frame,
    params: &RevolveParams,
    feature: u32,
    tol: Tolerance,
    caps: bool,
) -> ModelResult<Body> {
    let angle = params.angle;
    if !(angle > tol.angular && angle <= TAU + tol.angular) {
        return Err(ModelError::Degenerate("revolve angle out of range".into()));
    }
    let full = (angle - TAU).abs() <= tol.angular;
    let theta = if full { TAU } else { angle };
    let mut u2 = params
        .axis_dir
        .try_normalize()
        .ok_or_else(|| ModelError::Degenerate("zero axis direction".into()))?;
    let p2 = params.axis_origin;
    let mut er2 = Vec2::new(u2.y, -u2.x);
    // Put the profile on the positive radial side.
    if (side - p2).dot(er2) < 0.0 {
        u2 = -u2;
        er2 = -er2;
    }
    let rho = |q: Vec2| (q - p2).dot(er2);
    let hgt = |q: Vec2| (q - p2).dot(u2);
    for q in check {
        if rho(*q) < -tol.linear * 10.0 {
            return Err(ModelError::InvalidProfile(
                "profile crosses the revolve axis".into(),
            ));
        }
    }
    let origin = frame.uv_to_world(p2);
    let axis = frame.uv_vec_to_world(u2).normalize();
    let er = frame.uv_vec_to_world(er2).normalize();
    let sweep_dir = axis.cross(er);
    let surf_frame = |h: f64| Frame {
        origin: origin + axis * h,
        x: er,
        y: sweep_dir,
        z: axis,
    };
    let rot = Transform::rotation_about(origin, axis, theta);

    let mut body = Body {
        tol,
        ..Default::default()
    };
    let merge = tol.linear.max(1e-9) * 10.0;

    // Vertex data per unique profile point.
    struct VData {
        v0: VertexId,
        v1: VertexId,
        circle: Option<EdgeId>,
        on_axis: bool,
        h: f64,
    }
    let mut vmap: HashMap<(i64, i64), VData> = HashMap::new();
    let mut vertex_data =
        |body: &mut Body, q: Vec2| -> (VertexId, VertexId, Option<EdgeId>, bool, f64) {
            let key = crate::builder::key2(q, merge);
            if let Some(v) = vmap.get(&key) {
                return (v.v0, v.v1, v.circle, v.on_axis, v.h);
            }
            let r = rho(q);
            let h = hgt(q);
            let on_axis = r <= tol.linear * 10.0;
            let tag = ((key.0 as u64) << 32) ^ (key.1 as u64 & 0xffff_ffff);
            let p0 = origin + axis * h + er * r.max(0.0);
            let v0 = body.add_vertex(p0, name_from(feature, "rv0", &[tag]));
            let v1 = if full || on_axis {
                v0
            } else {
                body.add_vertex(rot.point(p0), name_from(feature, "rv1", &[tag]))
            };
            let circle = if on_axis {
                None
            } else {
                let c = Circle3 {
                    frame: surf_frame(h),
                    radius: r,
                };
                Some(body.add_edge(
                    Curve3::Circle(c),
                    Interval::raw(0.0, theta),
                    v0,
                    v1,
                    name_from(feature, "circle", &[tag]),
                ))
            };
            vmap.insert(
                key,
                VData {
                    v0,
                    v1,
                    circle,
                    on_axis,
                    h,
                },
            );
            (v0, v1, circle, on_axis, h)
        };

    struct SegEdges {
        e0: EdgeId,
        e1: EdgeId,
        forward: bool,
        pcurve: Curve2,
    }
    let mut cap_loops: Vec<(Vec<SegEdges>, bool)> = Vec::new();

    for (li, lp) in loops.iter().enumerate() {
        let mut seg_edges = Vec::new();
        for (si, seg) in lp.iter().enumerate() {
            let a2 = seg.start();
            let b2 = seg.end();
            let (a0, a1, ca, a_axis, _) = vertex_data(&mut body, a2);
            let (b0, b1, cb, b_axis, _) = vertex_data(&mut body, b2);
            let keys = [seg.entity.0 as u64, li as u64, si as u64];
            let on_axis = a_axis && b_axis && matches!(seg.curve, Curve2::Line(_));
            // Profile edges at angle 0 and theta (shared when full, and for
            // a segment on the axis, which the turn leaves where it is: the
            // two caps of a part turn meet there).
            let c0 = curve_to_3d(&seg.curve, frame, 0.0);
            let (s0, e0v) = if seg.reversed { (b0, a0) } else { (a0, b0) };
            let e0 = body.add_edge(
                c0.clone(),
                seg.interval,
                s0,
                e0v,
                name_from(feature, "prof0", &keys),
            );
            let e1 = if full || on_axis {
                e0
            } else {
                let (s1, e1v) = if seg.reversed { (b1, a1) } else { (a1, b1) };
                body.add_edge(
                    c0.transformed(&rot),
                    seg.interval,
                    s1,
                    e1v,
                    name_from(feature, "prof1", &keys),
                )
            };
            seg_edges.push(SegEdges {
                e0,
                e1,
                forward: !seg.reversed,
                pcurve: seg.curve.clone(),
            });
            // Segment entirely on the axis: no revolved face.
            if on_axis {
                continue;
            }
            let (surface, same_sense) = revolved_surface(
                seg,
                frame,
                &surf_frame,
                &rho,
                &hgt,
                theta,
                origin,
                axis,
                tol,
            )?;
            let is_plane = matches!(surface, Surface::Plane(_));
            // On the revolved B-spline of a spline the profile edges are
            // the iso-lines u = 0 and u = 1 and the circles iso-lines in v:
            // their pcurves are written down rather than fitted by
            // projection (a second per circle).
            let iso = matches!(surface, Surface::BSpline(_)).then(|| {
                let t = seg.interval;
                let arcs = revolve_arcs(theta);
                let at = |p: Point3| {
                    if c0.eval(t.t0).distance(p) <= c0.eval(t.t1).distance(p) {
                        t.t0
                    } else {
                        t.t1
                    }
                };
                let circle = |c: Option<EdgeId>, body: &Body| {
                    c.map(|c| {
                        let e = &body.edges[c];
                        let r = match &e.curve {
                            Curve3::Circle(k) => k.radius,
                            _ => 1.0,
                        };
                        revolved_circle_pcurve(
                            theta,
                            arcs,
                            at(body.vertices[e.start].point),
                            r,
                            &tol,
                        )
                    })
                };
                (
                    circle(ca, &body),
                    circle(cb, &body),
                    linear_uv(Vec2::new(0.0, t.t0), Vec2::new(0.0, t.t1), t),
                    linear_uv(Vec2::new(1.0, t.t0), Vec2::new(1.0, t.t1), t),
                )
            });
            let face = body.add_face(surface, same_sense, name_from(feature, "rev", &keys));
            if is_plane && full {
                // Disc or annulus: circles only.
                let (inner, outer) = if rho(a2) < rho(b2) {
                    ((ca, a_axis), cb)
                } else {
                    ((cb, b_axis), ca)
                };
                let lo = body.add_loop(face, true);
                body.add_coedge_auto(lo, outer.expect("outer circle"), true);
                orient_loop(&mut body, lo);
                if let (Some(ic), false) = inner {
                    let li2 = body.add_loop(face, false);
                    body.add_coedge_auto(li2, ic, true);
                    orient_loop(&mut body, li2);
                }
                continue;
            }
            let lp_id = body.add_loop(face, true);
            let (pc_a, pc_b, pc_0, pc_1) = match iso {
                Some((a, b, p0, p1)) => (a, b, Some(p0), Some(p1)),
                None => (None, None, None, None),
            };
            let add = |body: &mut Body, e: EdgeId, forward: bool, pc: Option<Curve2>| match pc {
                Some(pc) => {
                    body.add_coedge(lp_id, e, forward, pc);
                }
                None => {
                    body.add_coedge_auto(lp_id, e, forward);
                }
            };
            // Loop: circle at start (0 → theta), profile at theta, circle at end (back), profile at 0 (back).
            match ca {
                Some(c) => add(&mut body, c, true, pc_a),
                None if !is_plane => {
                    let de = body.add_degenerate_edge(
                        a0,
                        Interval::raw(0.0, theta),
                        name_from(feature, "apex", &[keys[0], keys[1], keys[2], 0]),
                    );
                    body.add_coedge_auto(lp_id, de, true);
                }
                None => {}
            }
            add(&mut body, e1, !seg.reversed, pc_1);
            match cb {
                Some(c) => add(&mut body, c, false, pc_b),
                None if !is_plane => {
                    let de = body.add_degenerate_edge(
                        b0,
                        Interval::raw(0.0, theta),
                        name_from(feature, "apex", &[keys[0], keys[1], keys[2], 1]),
                    );
                    body.add_coedge_auto(lp_id, de, false);
                }
                None => {}
            }
            add(&mut body, e0, seg.reversed, pc_0);
            orient_loop(&mut body, lp_id);
        }
        cap_loops.push((seg_edges, li == 0));
    }
    if caps && !full {
        // Caps: the profile region at angle 0 and at theta.
        let cap0_sense = frame.z.dot(-sweep_dir) > 0.0;
        let cap0 = body.add_face(
            Surface::plane(*frame),
            cap0_sense,
            TopoName::new(feature, 1),
        );
        let cap1 = body.add_face(
            Surface::plane(frame.transformed(&rot)),
            !cap0_sense,
            TopoName::new(feature, 2),
        );
        for (segs, outer) in &cap_loops {
            let l0 = body.add_loop(cap0, *outer);
            let l1 = body.add_loop(cap1, *outer);
            for s in segs {
                body.add_coedge(l0, s.e0, s.forward, s.pcurve.clone());
                body.add_coedge(l1, s.e1, s.forward, s.pcurve.clone());
            }
            orient_loop(&mut body, l0);
            orient_loop(&mut body, l1);
        }
    }
    // A full turn leaves the profile edges of segments that revolve into a
    // disc (bounded by its circles) or lie on the axis on no face. Such a
    // wire edge is not part of the solid, and an operation that moves its
    // vertices (Shell, Offset Face) left it behind off them.
    let unused: Vec<EdgeId> = body
        .edges
        .iter()
        .filter(|(_, e)| e.coedges.is_empty())
        .map(|(id, _)| id)
        .collect();
    for e in unused {
        body.remove_edge(e);
    }
    build_shells(&mut body);
    Ok(body)
}

type RhoFn<'a> = &'a dyn Fn(Vec2) -> f64;

/// Surface of revolution of a profile segment and the face orientation.
fn revolved_surface(
    seg: &ProfileSegment,
    frame: &Frame,
    surf_frame: &dyn Fn(f64) -> Frame,
    rho: RhoFn,
    hgt: RhoFn,
    theta: f64,
    origin: Point3,
    axis: Vec3,
    tol: Tolerance,
) -> ModelResult<(Surface, bool)> {
    let surface = match &seg.curve {
        Curve2::Line(_) => {
            let a = seg.start();
            let b = seg.end();
            let (ra, ha) = (rho(a), hgt(a));
            let (rb, hb) = (rho(b), hgt(b));
            if (hb - ha).abs() <= tol.linear {
                Surface::plane(surf_frame(ha))
            } else if (rb - ra).abs() <= tol.linear {
                Surface::cylinder(surf_frame(ha), ra)
            } else {
                let half = ((rb - ra) / (hb - ha)).atan();
                Surface::cone(surf_frame(ha), ra, half)
            }
        }
        Curve2::Circle(c) => {
            let (rc, hc) = (rho(c.center), hgt(c.center));
            // Check the trimmed arc, not its supporting circle. A large
            // fillet can revolve the outer portion of a spindle torus
            // while the unused circle crosses the axis. Test endpoints
            // and the radial minimum analytically, so a short crossing
            // between profile polygon samples is still rejected.
            let x = rho(c.center + Vec2::X) - rc;
            let y = (rho(c.center + Vec2::Y) - rc) * c.sign();
            let minimum_angle = (-y).atan2(-x);
            let t = seg.interval.t0 + (minimum_angle - seg.interval.t0).rem_euclid(TAU);
            let mut minimum_radius = rho(seg.start()).min(rho(seg.end()));
            if t <= seg.interval.t1 + tol.param {
                minimum_radius = minimum_radius.min(rho(seg.curve.eval(t)));
            }
            if minimum_radius < -tol.linear * 10.0 {
                return Err(ModelError::InvalidProfile(
                    "arc crosses the revolve axis".into(),
                ));
            }
            if rc.abs() <= tol.linear * 10.0 {
                Surface::sphere(surf_frame(hc), c.radius)
            } else {
                Surface::torus(surf_frame(hc), rc, c.radius)
            }
        }
        Curve2::BSpline(n) => {
            let c3 = match curve_to_3d(&Curve2::BSpline(n.clone()), frame, 0.0) {
                Curve3::BSpline(n) => n,
                _ => unreachable!(),
            };
            Surface::BSpline(revolve_nurbs(&c3, origin, axis, theta))
        }
        Curve2::Ellipse(_) => {
            return Err(ModelError::Unsupported(
                "elliptical profile segments".into(),
            ));
        }
        Curve2::Polyline(_) => {
            return Err(ModelError::Unsupported("polyline profile segments".into()));
        }
    };
    // Orientation from the profile's outward side at the segment midpoint.
    let tm = seg.interval.mid();
    let m2 = seg.curve.eval(tm);
    let mut tangent2 = seg.curve.tangent(tm);
    if seg.reversed {
        tangent2 = -tangent2;
    }
    let outward2 = Vec2::new(tangent2.y, -tangent2.x);
    let outward3 = frame.uv_vec_to_world(outward2);
    let m3 = point_to_3d(m2, frame, 0.0);
    let (u, v) = surface.closest_point(m3);
    let n = surface.normal(u, v);
    Ok((surface, n.dot(outward3) > 0.0))
}

/// Rational B-spline surface of revolution of a generatrix curve about an
/// axis (Piegl & Tiller A8.1). `u` sweeps the angle `[0, theta]` over the
/// domain `[0, 1]`; `v` is the generatrix parameter.
pub fn revolve_nurbs(generatrix: &Nurbs, origin: Point3, axis: Vec3, theta: f64) -> NurbsSurface {
    let narcs = revolve_arcs(theta);
    let dtheta = theta / narcs as f64;
    let nu = 2 * narcs + 1;
    let mut knots_u = vec![0.0, 0.0, 0.0];
    for i in 1..narcs {
        let k = i as f64 / narcs as f64;
        knots_u.push(k);
        knots_u.push(k);
    }
    knots_u.extend([1.0, 1.0, 1.0]);
    let wm = (dtheta / 2.0).cos();
    let nv = generatrix.ctrl.len();
    let mut ctrl = vec![DVec4::ZERO; nu * nv];
    for j in 0..nv {
        let cj = generatrix.ctrl[j];
        let wj = cj.w;
        let pj = Vec3::new(cj.x, cj.y, cj.z) / wj;
        let oj = origin + axis * (pj - origin).dot(axis);
        let mut x = pj - oj;
        let r = x.length();
        if r > 1e-15 {
            x /= r;
        } else {
            x = axis.any_orthonormal_vector();
        }
        let y = axis.cross(x);
        let mut p0 = pj;
        let mut t0 = y;
        let set = |ctrl: &mut Vec<DVec4>, i: usize, p: Vec3, w: f64| {
            ctrl[i * nv + j] = DVec4::new(p.x * w, p.y * w, p.z * w, w);
        };
        set(&mut ctrl, 0, p0, wj);
        let mut index = 0;
        let mut angle = 0.0;
        for _ in 1..=narcs {
            angle += dtheta;
            let p2 = oj + x * (r * angle.cos()) + y * (r * angle.sin());
            set(&mut ctrl, index + 2, p2, wj);
            let t2 = -x * angle.sin() + y * angle.cos();
            // Intersect the tangent lines p0 + s t0 and p2 + t t2.
            let p1 = if r > 1e-15 {
                line_intersect(p0, t0, p2, t2)
            } else {
                p0
            };
            set(&mut ctrl, index + 1, p1, wm * wj);
            index += 2;
            p0 = p2;
            t0 = t2;
        }
    }
    NurbsSurface {
        degree_u: 2,
        degree_v: generatrix.degree,
        knots_u,
        knots_v: generatrix.knots.clone(),
        nu,
        nv,
        ctrl,
    }
}

/// The number of rational quadratic arcs [`revolve_nurbs`] sweeps `theta`
/// with (at most a quarter turn each).
fn revolve_arcs(theta: f64) -> usize {
    if theta <= std::f64::consts::FRAC_PI_2 + 1e-12 {
        1
    } else if theta <= std::f64::consts::PI + 1e-12 {
        2
    } else if theta <= 1.5 * std::f64::consts::PI + 1e-12 {
        3
    } else {
        4
    }
}

/// The `u` at which [`revolve_nurbs`]'s surface reaches sweep angle `angle`.
/// Each of the `arcs` equal arcs is a rational quadratic with weights
/// `(1, cos α, 1)` over half-angle `α`; at local parameter `s` it has turned
/// `α + 2 atan((2s − 1) tan(α/2))` (the point is `z²/|z|²` with
/// `z = (1 − s) e^{−iα/2} + s e^{iα/2}`), so `s` follows in closed form.
fn revolve_u(theta: f64, arcs: usize, angle: f64) -> f64 {
    let d = theta / arcs as f64;
    let k = ((angle / d).floor().max(0.0) as usize).min(arcs - 1);
    let phi = angle - k as f64 * d;
    let half = d / 2.0;
    let s = (((phi - half) / 2.0).tan() / (half / 2.0).tan() + 1.0) / 2.0;
    (k as f64 + s.clamp(0.0, 1.0)) / arcs as f64
}

/// The pcurve of a circle of the revolution at generatrix parameter `v`:
/// `(u(angle), v)` over the circle's angle `[0, theta]`, interpolated from
/// [`revolve_u`] to within the linear tolerance on a circle of `radius`.
fn revolved_circle_pcurve(theta: f64, arcs: usize, v: f64, radius: f64, tol: &Tolerance) -> Curve2 {
    let f = |a: f64| Point3::new(revolve_u(theta, arcs, a), v, 0.0);
    // `u` runs over the whole sweep: a step in it moves `radius · theta`.
    let u_tol = (tol.linear / (radius * theta).max(1e-9)).max(1e-15);
    let (n, _) = cad_geom::fit::interpolate_fn(&f, Interval::raw(0.0, theta), u_tol, 8 * arcs);
    Curve2::BSpline(n)
}

fn line_intersect(p0: Vec3, t0: Vec3, p2: Vec3, t2: Vec3) -> Vec3 {
    // Closest point of the two (coplanar) lines.
    let w = p0 - p2;
    let a = t0.dot(t0);
    let b = t0.dot(t2);
    let c = t2.dot(t2);
    let d = t0.dot(w);
    let e = t2.dot(w);
    let denom = a * c - b * b;
    if denom.abs() < 1e-300 {
        return p0;
    }
    let s = (b * e - c * d) / denom;
    p0 + t0 * s
}

#[cfg(test)]
mod arc_axis_tests {
    use super::*;

    #[test]
    fn trimmed_spindle_arcs_are_allowed_but_a_short_axis_crossing_is_refused() {
        let make = |interval| ProfileSegment {
            entity: cad_sketch::EntityId(0),
            curve: Curve2::circle(Vec2::new(2.0, 0.0), 2.0001),
            interval,
            reversed: false,
        };
        let surface = |seg: &ProfileSegment| {
            revolved_surface(
                seg,
                &Frame::IDENTITY,
                &|h| Frame::from_normal(Point3::new(0.0, h, 0.0), Vec3::Y),
                &|p| p.x,
                &|p| p.y,
                TAU,
                Point3::ZERO,
                Vec3::Y,
                Tolerance::default(),
            )
        };
        for interval in [
            Interval::raw(-0.02, 0.02),
            Interval::raw(TAU - 0.02, TAU + 0.02),
        ] {
            assert!(matches!(
                surface(&make(interval)).unwrap().0,
                Surface::Torus(_)
            ));
        }
        let crossing = make(Interval::raw(
            std::f64::consts::PI - 0.02,
            std::f64::consts::PI + 0.02,
        ));
        assert!(crossing.start().x > 0.0 && crossing.end().x > 0.0);
        assert!(
            matches!(surface(&crossing), Err(ModelError::InvalidProfile(message)) if message.contains("crosses the revolve axis"))
        );
    }
}

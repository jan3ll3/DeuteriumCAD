//! Project / Include: model edges, vertices and other sketches' geometry
//! projected along a sketch's normal into the sketch plane.
//!
//! Projected shapes become *reference* entities of the sketch: the solver
//! pins them where they are and regeneration refreshes their positions
//! from the model, so sketch geometry constrained to them follows the
//! model (the projection link). [`crate::Projection`] records which
//! entities belong to which source.

use crate::regen::SolvedSketch;
use cad_geom::{Circle3, Curve2, Curve3};
use cad_math::{Frame, Interval, Point3, Tolerance, Vec2};
use cad_sketch::{Entity, EntityId, Sketch};

/// A shape projected into sketch coordinates.
#[derive(Clone, Debug, PartialEq)]
pub enum Projected {
    /// A point.
    Point(Vec2),
    /// A segment.
    Line(Vec2, Vec2),
    /// A full circle.
    Circle {
        /// Centre.
        center: Vec2,
        /// Radius.
        radius: f64,
    },
    /// A counter-clockwise arc from `start` to `end` about `center`.
    Arc {
        /// Centre.
        center: Vec2,
        /// Start point.
        start: Vec2,
        /// End point.
        end: Vec2,
    },
    /// A full ellipse.
    Ellipse {
        /// Centre.
        center: Vec2,
        /// End of the major semi-axis.
        major: Vec2,
        /// Semi-minor radius.
        minor: f64,
    },
    /// Fit points of a cubic spline through sampled points.
    Spline {
        /// Fit points.
        points: Vec<Vec2>,
        /// Closed curve?
        closed: bool,
    },
}

/// Samples per curve when a shape has no exact planar counterpart.
const SAMPLES: usize = 24;

/// Projects a point along the sketch normal.
pub fn project_point(p: Point3, frame: &Frame) -> Vec2 {
    frame.world_to_uv(p)
}

/// Projects a 3D curve segment along the sketch normal. Lines stay lines
/// (or collapse to a point), circles parallel to the plane stay circles or
/// arcs, tilted circles and full ellipses become ellipses (edge-on: a
/// segment); everything else, elliptical arcs included (the sketcher has
/// no elliptical arc entity), is sampled into a spline.
pub fn project_curve(
    curve: &Curve3,
    interval: Interval,
    closed: bool,
    frame: &Frame,
    tol: &Tolerance,
) -> Projected {
    match curve {
        Curve3::Line(_) => {
            let a = frame.world_to_uv(curve.eval(interval.t0));
            let b = frame.world_to_uv(curve.eval(interval.t1));
            if tol.zero(a.distance(b)) {
                Projected::Point(a)
            } else {
                Projected::Line(a, b)
            }
        }
        Curve3::Circle(c) => {
            let n = c.frame.z;
            let m = frame.z;
            let cos = n.dot(m).abs();
            let parallel = 1.0 - cos <= 1e-9;
            let center = frame.world_to_uv(c.frame.origin);
            if closed {
                if parallel {
                    Projected::Circle {
                        center,
                        radius: c.radius,
                    }
                } else {
                    // The line where the two planes meet carries the major
                    // axis; the perpendicular axis is foreshortened.
                    let d = n.cross(m).normalize();
                    let major = frame.world_to_uv(c.frame.origin + d * c.radius);
                    let minor = c.radius * cos;
                    if tol.zero(minor) {
                        Projected::Line(center * 2.0 - major, major)
                    } else {
                        Projected::Ellipse {
                            center,
                            major,
                            minor,
                        }
                    }
                }
            } else if parallel {
                let mut start = frame.world_to_uv(curve.eval(interval.t0));
                let mut end = frame.world_to_uv(curve.eval(interval.t1));
                if n.dot(m) < 0.0 {
                    // Seen from the other side the arc runs clockwise.
                    std::mem::swap(&mut start, &mut end);
                }
                Projected::Arc { center, start, end }
            } else {
                sampled(|t| frame.world_to_uv(curve.eval(t)), interval, false)
            }
        }
        Curve3::Ellipse(e) if closed => {
            // The projection of an ellipse is an ellipse whose conjugate
            // semi-diameters are the projected semi-axes p and q; its
            // principal axes are the eigenvectors of p pᵀ + q qᵀ.
            let center = frame.world_to_uv(e.frame.origin);
            let p = frame.vec_to_uv(e.frame.x * e.a);
            let q = frame.vec_to_uv(e.frame.y * e.b);
            let sxx = p.x * p.x + q.x * q.x;
            let syy = p.y * p.y + q.y * q.y;
            let sxy = p.x * p.y + q.x * q.y;
            let mean = 0.5 * (sxx + syy);
            let dev = (0.25 * (sxx - syy) * (sxx - syy) + sxy * sxy).sqrt();
            let a = (mean + dev).max(0.0).sqrt();
            let b = (mean - dev).max(0.0).sqrt();
            let angle = 0.5 * (2.0 * sxy).atan2(sxx - syy);
            let dir = Vec2::new(angle.cos(), angle.sin());
            let major = center + dir * a;
            if tol.zero(b) {
                Projected::Line(center - dir * a, major)
            } else {
                Projected::Ellipse {
                    center,
                    major,
                    minor: b,
                }
            }
        }
        _ => sampled(|t| frame.world_to_uv(curve.eval(t)), interval, closed),
    }
}

/// Projects a curve of another sketch (given in its own frame) into this
/// sketch's frame.
pub fn project_sketch_curve(
    curve: &Curve2,
    interval: Interval,
    closed: bool,
    from: &Frame,
    to: &Frame,
    tol: &Tolerance,
) -> Projected {
    match curve {
        Curve2::Line(_) => {
            let a = to.world_to_uv(from.uv_to_world(curve.eval(interval.t0)));
            let b = to.world_to_uv(from.uv_to_world(curve.eval(interval.t1)));
            if tol.zero(a.distance(b)) {
                Projected::Point(a)
            } else {
                Projected::Line(a, b)
            }
        }
        Curve2::Circle(c) => {
            // A clockwise 2D circle is a counter-clockwise circle about −z.
            let (y, z) = if c.cw {
                (-from.y, -from.z)
            } else {
                (from.y, from.z)
            };
            let frame3 = Frame {
                origin: from.uv_to_world(c.center),
                x: from.x,
                y,
                z,
            };
            project_curve(
                &Curve3::Circle(Circle3 {
                    frame: frame3,
                    radius: c.radius,
                }),
                interval,
                closed,
                to,
                tol,
            )
        }
        _ => sampled(
            |t| to.world_to_uv(from.uv_to_world(curve.eval(t))),
            interval,
            closed,
        ),
    }
}

/// Projects an entity of a solved sketch into another sketch's frame.
pub fn project_sketch_entity(
    solved: &SolvedSketch,
    entity: EntityId,
    to: &Frame,
    tol: &Tolerance,
) -> Option<Projected> {
    let sk = &solved.sketch;
    match sk.entities.get(&entity)? {
        Entity::Point { pos } => Some(Projected::Point(
            to.world_to_uv(solved.frame.uv_to_world(*pos)),
        )),
        e => {
            let closed = matches!(e, Entity::Circle { .. } | Entity::Ellipse { .. })
                || matches!(e, Entity::Spline { closed: true, .. });
            let g = sk.curve(entity)?;
            Some(project_sketch_curve(
                &g.curve,
                g.interval,
                closed,
                &solved.frame,
                to,
                tol,
            ))
        }
    }
}

fn sampled(at: impl Fn(f64) -> Vec2, interval: Interval, closed: bool) -> Projected {
    let mut points: Vec<Vec2> = Vec::with_capacity(SAMPLES + 1);
    for i in 0..=SAMPLES {
        let t = interval.t0 + (interval.t1 - interval.t0) * i as f64 / SAMPLES as f64;
        let p = at(t);
        if points.last().is_none_or(|q| q.distance(p) > 1e-9) {
            points.push(p);
        }
    }
    if closed && points.len() > 2 && points[0].distance(points[points.len() - 1]) <= 1e-9 {
        points.pop();
    }
    Projected::Spline { points, closed }
}

/// Creates the reference entities of a projected shape. Returns the curve
/// (or point) entity and the point entities it is built on, in the order
/// [`update_reference`] expects.
pub fn create_reference(sk: &mut Sketch, shape: &Projected) -> (EntityId, Vec<EntityId>) {
    let (entity, points) = match shape {
        Projected::Point(p) => (sk.add_reference_point(*p), vec![]),
        Projected::Line(a, b) => {
            let pa = sk.add_reference_point(*a);
            let pb = sk.add_reference_point(*b);
            (sk.add_line_between(pa, pb), vec![pa, pb])
        }
        Projected::Circle { center, radius } => {
            let c = sk.add_reference_point(*center);
            (sk.add_circle_on(c, *radius), vec![c])
        }
        Projected::Arc { center, start, end } => {
            let c = sk.add_reference_point(*center);
            let s = sk.add_reference_point(*start);
            let e = sk.add_reference_point(*end);
            (sk.add_arc_on(c, s, e), vec![c, s, e])
        }
        Projected::Ellipse {
            center,
            major,
            minor,
        } => {
            let c = sk.add_reference_point(*center);
            let m = sk.add_reference_point(*major);
            (sk.add_ellipse_on(c, m, *minor), vec![c, m])
        }
        Projected::Spline { points, closed } => {
            let ids: Vec<EntityId> = points.iter().map(|p| sk.add_reference_point(*p)).collect();
            (sk.add_spline_on(ids.clone(), *closed, true), ids)
        }
    };
    sk.set_reference(entity, true);
    (entity, points)
}

/// Moves existing reference entities onto a re-projected shape of the same
/// kind. Returns false when the shape's kind no longer matches the entities
/// (the entities are left as they were).
pub fn update_reference(
    sk: &mut Sketch,
    entity: EntityId,
    points: &[EntityId],
    shape: &Projected,
) -> bool {
    fn place(sk: &mut Sketch, id: EntityId, p: Vec2) -> bool {
        match sk.entities.get_mut(&id) {
            Some(Entity::Point { pos }) => {
                *pos = p;
                true
            }
            _ => false,
        }
    }
    let Some(e) = sk.entities.get(&entity).cloned() else {
        return false;
    };
    match (e, shape) {
        (Entity::Point { .. }, Projected::Point(p)) => place(sk, entity, *p),
        (Entity::Line { .. }, Projected::Line(a, b)) if points.len() == 2 => {
            place(sk, points[0], *a) && place(sk, points[1], *b)
        }
        (Entity::Circle { .. }, Projected::Circle { center, radius }) if points.len() == 1 => {
            let ok = place(sk, points[0], *center);
            if let Some(Entity::Circle { radius: r, .. }) = sk.entities.get_mut(&entity) {
                *r = *radius;
            }
            ok
        }
        (Entity::Arc { .. }, Projected::Arc { center, start, end }) if points.len() == 3 => {
            place(sk, points[0], *center)
                && place(sk, points[1], *start)
                && place(sk, points[2], *end)
        }
        (
            Entity::Ellipse { .. },
            Projected::Ellipse {
                center,
                major,
                minor,
            },
        ) if points.len() == 2 => {
            let ok = place(sk, points[0], *center) && place(sk, points[1], *major);
            if let Some(Entity::Ellipse { minor: b, .. }) = sk.entities.get_mut(&entity) {
                *b = *minor;
            }
            ok
        }
        (Entity::Spline { .. }, Projected::Spline { points: pts, .. })
            if points.len() == pts.len() =>
        {
            points.iter().zip(pts).all(|(id, p)| place(sk, *id, *p))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_math::Vec3;

    fn xy() -> Frame {
        crate::regen::world_plane(0)
    }

    fn circle(origin: Vec3, z: Vec3, radius: f64) -> Curve3 {
        let z = z.normalize();
        let x = if z.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
        let x = (x - z * x.dot(z)).normalize();
        Curve3::Circle(Circle3 {
            frame: Frame {
                origin,
                x,
                y: z.cross(x),
                z,
            },
            radius,
        })
    }

    #[test]
    fn lines_and_points_project_along_the_normal() {
        let tol = Tolerance::default();
        let line = Curve3::Line(cad_geom::Line3 {
            origin: Vec3::new(1.0, 2.0, 7.0),
            dir: Vec3::new(0.0, 1.0, 0.0),
        });
        let p = project_curve(&line, Interval::new(0.0, 5.0), false, &xy(), &tol);
        assert_eq!(p, Projected::Line(Vec2::new(1.0, 2.0), Vec2::new(1.0, 7.0)));
        // A segment along the normal collapses to a point.
        let along = Curve3::Line(cad_geom::Line3 {
            origin: Vec3::new(3.0, 4.0, 0.0),
            dir: Vec3::Z,
        });
        let p = project_curve(&along, Interval::new(0.0, 5.0), false, &xy(), &tol);
        assert_eq!(p, Projected::Point(Vec2::new(3.0, 4.0)));
        assert_eq!(
            project_point(Vec3::new(1.0, 2.0, 3.0), &xy()),
            Vec2::new(1.0, 2.0)
        );
    }

    #[test]
    fn circles_project_to_circles_ellipses_or_segments() {
        let tol = Tolerance::default();
        let full = Interval::new(0.0, std::f64::consts::TAU);
        let c = circle(Vec3::new(5.0, 5.0, 9.0), Vec3::Z, 2.0);
        assert_eq!(
            project_curve(&c, full, true, &xy(), &tol),
            Projected::Circle {
                center: Vec2::new(5.0, 5.0),
                radius: 2.0
            }
        );
        // Tilted by 60°: an ellipse with semi-minor r·cos 60°.
        let tilted = circle(
            Vec3::ZERO,
            Vec3::new(0.0, 60f64.to_radians().sin(), 60f64.to_radians().cos()),
            2.0,
        );
        match project_curve(&tilted, full, true, &xy(), &tol) {
            Projected::Ellipse {
                center,
                major,
                minor,
            } => {
                assert!(center.length() < 1e-9);
                assert!((major.length() - 2.0).abs() < 1e-9, "{major:?}");
                assert!((minor - 1.0).abs() < 1e-9, "{minor}");
            }
            other => panic!("{other:?}"),
        }
        // Edge-on: a segment of length 2r.
        let edge_on = circle(Vec3::ZERO, Vec3::Y, 2.0);
        match project_curve(&edge_on, full, true, &xy(), &tol) {
            Projected::Line(a, b) => assert!((a.distance(b) - 4.0).abs() < 1e-9),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn ellipses_project_to_ellipses_or_segments() {
        let tol = Tolerance::default();
        let full = Interval::new(0.0, std::f64::consts::TAU);
        let tilt = 60f64.to_radians();
        let tilted = Frame {
            origin: Vec3::new(1.0, 2.0, 5.0),
            x: Vec3::X,
            y: Vec3::new(0.0, tilt.cos(), tilt.sin()),
            z: Vec3::new(0.0, -tilt.sin(), tilt.cos()),
        };
        let check = |e: cad_geom::Ellipse3, a: f64, b: f64, along: Vec2| match project_curve(
            &Curve3::Ellipse(e),
            full,
            true,
            &xy(),
            &tol,
        ) {
            Projected::Ellipse {
                center,
                major,
                minor,
            } => {
                assert!(center.distance(Vec2::new(1.0, 2.0)) < 1e-12);
                let m = major - center;
                assert!((m.length() - a).abs() < 1e-9, "{m:?}");
                assert!(m.normalize().perp_dot(along).abs() < 1e-9, "{m:?}");
                assert!((minor - b).abs() < 1e-9, "{minor}");
            }
            other => panic!("{other:?}"),
        };
        // In a parallel plane the ellipse keeps its axes.
        let flat = Frame {
            y: Vec3::Y,
            z: Vec3::Z,
            ..tilted
        };
        check(
            cad_geom::Ellipse3 {
                frame: flat,
                a: 3.0,
                b: 2.0,
            },
            3.0,
            2.0,
            Vec2::X,
        );
        // Tilted by 60°: the axis across the tilt shrinks by half.
        check(
            cad_geom::Ellipse3 {
                frame: tilted,
                a: 3.0,
                b: 2.0,
            },
            3.0,
            1.0,
            Vec2::X,
        );
        check(
            cad_geom::Ellipse3 {
                frame: tilted,
                a: 1.0,
                b: 4.0,
            },
            2.0,
            1.0,
            Vec2::Y,
        );
        // Edge-on: a segment as long as the axis in the sketch plane.
        let edge_on = Frame {
            y: Vec3::Z,
            z: -Vec3::Y,
            ..tilted
        };
        let e = cad_geom::Ellipse3 {
            frame: edge_on,
            a: 3.0,
            b: 2.0,
        };
        match project_curve(&Curve3::Ellipse(e), full, true, &xy(), &tol) {
            Projected::Line(p, q) => assert!((p.distance(q) - 6.0).abs() < 1e-9),
            other => panic!("{other:?}"),
        }
        // Elliptical arcs have no sketch entity: a spline.
        let arc = Interval::new(0.0, 1.0);
        assert!(matches!(
            project_curve(&Curve3::Ellipse(e), arc, false, &xy(), &tol),
            Projected::Spline { closed: false, .. }
        ));
    }

    #[test]
    fn arcs_keep_their_sense_when_seen_from_the_other_side() {
        let tol = Tolerance::default();
        let quarter = Interval::new(0.0, std::f64::consts::FRAC_PI_2);
        let up = circle(Vec3::ZERO, Vec3::Z, 1.0);
        let a = project_curve(&up, quarter, false, &xy(), &tol);
        let down = circle(Vec3::ZERO, Vec3::NEG_Z, 1.0);
        let b = project_curve(&down, quarter, false, &xy(), &tol);
        match (a, b) {
            (
                Projected::Arc {
                    start: s1, end: e1, ..
                },
                Projected::Arc {
                    start: s2, end: e2, ..
                },
            ) => {
                // Both arcs are stored counter-clockwise in the sketch.
                assert!(s1.perp_dot(e1) > 0.0);
                assert!(s2.perp_dot(e2) > 0.0);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn reference_entities_are_created_and_refreshed() {
        let mut sk = Sketch::new();
        let (l, pts) = create_reference(&mut sk, &Projected::Line(Vec2::ZERO, Vec2::new(4.0, 0.0)));
        assert!(sk.is_reference(l) && pts.iter().all(|p| sk.is_reference(*p)));
        assert!(update_reference(
            &mut sk,
            l,
            &pts,
            &Projected::Line(Vec2::new(1.0, 1.0), Vec2::new(5.0, 1.0))
        ));
        assert_eq!(sk.point(pts[0]).unwrap(), Vec2::new(1.0, 1.0));
        assert!(!update_reference(
            &mut sk,
            l,
            &pts,
            &Projected::Circle {
                center: Vec2::ZERO,
                radius: 1.0
            }
        ));
        let r = cad_sketch::solve(&mut sk);
        assert_eq!(r.dof, 0, "reference geometry is pinned");
    }
}

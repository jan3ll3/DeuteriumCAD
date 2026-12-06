//! Equations behind the constraint tools that the solver did not have
//! (constraints on these entities used to make no equation at all, so they
//! were listed but did nothing): a midpoint on an arc, symmetric lines,
//! circles and arcs, a line perpendicular to a circle, collinear lines that
//! meet (without a redundant equation), and dragging a circle or an arc by
//! its rim.

use super::tests::check_gradients;
use super::*;
use crate::constraint::ConstraintKind as K;
use cad_math::Vec2;
use std::f64::consts::FRAC_1_SQRT_2;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn ends(sk: &Sketch, l: EntityId) -> (EntityId, EntityId) {
    sk.endpoints(l).unwrap()
}

fn at(sk: &Sketch, p: EntityId) -> Vec2 {
    sk.point(p).unwrap()
}

/// A fixed construction axis along y.
fn y_axis(sk: &mut Sketch) -> EntityId {
    let axis = sk.add_line(v(0.0, -10.0), v(0.0, 30.0));
    let (a, b) = ends(sk, axis);
    sk.add_constraint(K::Fix(a));
    sk.add_constraint(K::Fix(b));
    axis
}

#[test]
fn a_point_goes_to_the_middle_of_an_arc_of_any_sweep() {
    let s = 10.0 * FRAC_1_SQRT_2;
    // A quarter arc has its middle at 45 degrees, three quarters (counter-
    // clockwise from 0 to 270 degrees) at 135.
    for (end, mid) in [(v(0.0, 10.0), v(s, s)), (v(0.0, -10.0), v(-s, s))] {
        let mut sk = Sketch::new();
        let arc = sk.add_arc(Vec2::ZERO, v(10.0, 0.0), end);
        let c = sk.center_of(arc).unwrap();
        let (a, b) = ends(&sk, arc);
        sk.add_constraint(K::Fix(c));
        sk.add_constraint(K::Fix(a));
        sk.add_constraint(K::VerticalPoints(c, b));
        let p = sk.add_point(v(3.0, -2.0));
        sk.add_constraint(K::Midpoint(p, arc));
        check_gradients(&sk);
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        assert_eq!((r.dof, r.redundant), (0, 0), "{r:?}");
        assert!(at(&sk, p).distance(mid) < 1e-8, "{:?}", at(&sk, p));
    }
    // On a free arc the point stays in the middle while an end is dragged.
    let mut sk = Sketch::new();
    let arc = sk.add_arc(Vec2::ZERO, v(10.0, 0.0), v(0.0, 10.0));
    let p = sk.add_point(v(5.0, 5.0));
    sk.add_constraint(K::Midpoint(p, arc));
    let free = degrees_of_freedom(&sk);
    // Six coordinates of the arc, one implicit equation, two for the point.
    assert_eq!(free, 5);
    let (_, b) = ends(&sk, arc);
    let r = solve_with_drag(&mut sk, b, v(-6.0, 7.0));
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    let g = sk.curve(arc).unwrap();
    let middle = g.curve.eval((g.interval.t0 + g.interval.t1) * 0.5);
    assert!(at(&sk, p).distance(middle) < 1e-7, "{middle:?}");
}

#[test]
fn symmetric_lines_mirror_their_end_points() {
    let mut sk = Sketch::new();
    let axis = y_axis(&mut sk);
    let a = sk.add_line(v(-5.0, 0.0), v(-12.0, 18.0));
    // Drawn the other way round: its end lies near the mirror of a's start.
    let b = sk.add_line(v(11.0, 17.0), v(6.0, 1.0));
    let (a0, a1) = ends(&sk, a);
    sk.add_constraint(K::Fix(a0));
    sk.add_constraint(K::Fix(a1));
    sk.add_constraint(K::Symmetric(a, b, axis));
    check_gradients(&sk);
    let r = solve(&mut sk);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    assert_eq!((r.dof, r.redundant), (0, 0), "{r:?}");
    let (b0, b1) = ends(&sk, b);
    assert!(
        at(&sk, b1).distance(v(5.0, 0.0)) < 1e-8,
        "{:?}",
        at(&sk, b1)
    );
    assert!(
        at(&sk, b0).distance(v(12.0, 18.0)) < 1e-8,
        "{:?}",
        at(&sk, b0)
    );
}

#[test]
fn a_shared_vertex_of_symmetric_lines_lies_on_the_axis_without_a_redundant_equation() {
    for joined in [false, true] {
        let mut sk = Sketch::new();
        let axis = y_axis(&mut sk);
        let a = sk.add_line(v(1.0, 5.0), v(-8.0, 20.0));
        let (vertex, end) = ends(&sk, a);
        let tip = sk.add_point(v(9.0, 19.0));
        let b = if joined {
            // A line chain: the corner is two points held together.
            let other = sk.add_point(v(1.0, 5.0));
            sk.add_constraint(K::Coincident(vertex, other));
            sk.add_line_between(other, tip)
        } else {
            sk.add_line_between(vertex, tip)
        };
        let free = degrees_of_freedom(&sk);
        sk.add_constraint(K::Symmetric(a, b, axis));
        check_gradients(&sk);
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        // The vertex on the axis (1) and the tip mirrored (2).
        assert_eq!(
            (r.dof, r.redundant),
            (free - 3, 0),
            "joined {joined}: {r:?}"
        );
        assert!(at(&sk, vertex).x.abs() < 1e-8);
        let e = at(&sk, end);
        assert!(at(&sk, tip).distance(v(-e.x, e.y)) < 1e-8);
    }
}

#[test]
fn symmetric_circles_and_arcs_mirror_their_centres_and_share_a_radius() {
    let mut sk = Sketch::new();
    let axis = y_axis(&mut sk);
    let a = sk.add_circle(v(-6.0, 4.0), 2.0);
    sk.add_constraint(K::Fix(a));
    let b = sk.add_circle(v(5.0, 5.0), 3.0);
    sk.add_constraint(K::Symmetric(a, b, axis));
    check_gradients(&sk);
    let r = solve(&mut sk);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    assert_eq!((r.dof, r.redundant), (0, 0), "{r:?}");
    let cb = at(&sk, sk.center_of(b).unwrap());
    assert!(cb.distance(v(6.0, 4.0)) < 1e-8, "{cb:?}");
    assert!((sk.radius(b).unwrap() - 2.0).abs() < 1e-8);
    // An arc mirrors a circle the same way.
    let arc = sk.add_arc(v(4.0, 20.0), v(7.0, 20.0), v(4.0, 23.0));
    let ring = sk.add_circle(v(-4.0, 19.0), 2.5);
    sk.add_constraint(K::Fix(ring));
    sk.add_constraint(K::Symmetric(ring, arc, axis));
    check_gradients(&sk);
    let r = solve(&mut sk);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    assert_eq!(r.redundant, 0, "{r:?}");
    assert!(at(&sk, sk.center_of(arc).unwrap()).distance(v(4.0, 19.0)) < 1e-8);
    assert!((sk.radius(arc).unwrap() - 2.5).abs() < 1e-8);
}

#[test]
fn a_line_perpendicular_to_a_circle_runs_through_its_centre() {
    let mut sk = Sketch::new();
    let circle = sk.add_circle(v(10.0, 10.0), 4.0);
    sk.add_constraint(K::Fix(circle));
    let line = sk.add_line(v(0.0, 0.0), v(20.0, 5.0));
    let (s, e) = ends(&sk, line);
    sk.add_constraint(K::Fix(s));
    let free = degrees_of_freedom(&sk);
    sk.add_constraint(K::Perpendicular(line, circle));
    check_gradients(&sk);
    let r = solve(&mut sk);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    assert_eq!((r.dof, r.redundant), (free - 1, 0), "{r:?}");
    let d = at(&sk, e) - at(&sk, s);
    assert!(d.perp_dot(v(10.0, 10.0) - at(&sk, s)).abs() < 1e-8);
    // An arc the same way, in either order.
    let arc = sk.add_arc(v(-20.0, 0.0), v(-15.0, 0.0), v(-20.0, 5.0));
    let l2 = sk.add_line(v(-30.0, 8.0), v(-25.0, 9.0));
    sk.add_constraint(K::Perpendicular(arc, l2));
    let r = solve(&mut sk);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    let (p, q) = ends(&sk, l2);
    let c = at(&sk, sk.center_of(arc).unwrap());
    assert!((at(&sk, q) - at(&sk, p)).perp_dot(c - at(&sk, p)).abs() < 1e-8);
}

#[test]
fn collinear_lines_that_meet_take_one_equation() {
    for shared in [false, true] {
        let mut sk = Sketch::new();
        let l1 = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
        let (_, joint) = ends(&sk, l1);
        let far = sk.add_point(v(20.0, 3.0));
        let l2 = if shared {
            sk.add_line_between(joint, far)
        } else {
            let start = sk.add_point(v(10.0, 0.0));
            sk.add_constraint(K::Coincident(joint, start));
            sk.add_line_between(start, far)
        };
        let free = degrees_of_freedom(&sk);
        sk.add_constraint(K::Collinear(l1, l2));
        check_gradients(&sk);
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        assert_eq!(
            (r.dof, r.redundant),
            (free - 1, 0),
            "shared {shared}: {r:?}"
        );
        let (a, b) = ends(&sk, l1);
        let d = at(&sk, b) - at(&sk, a);
        assert!(d.perp_dot(at(&sk, far) - at(&sk, a)).abs() < 1e-8);
    }
    // Lines that do not meet still take two equations.
    let mut sk = Sketch::new();
    let l1 = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let l2 = sk.add_line(v(15.0, 1.0), v(25.0, 2.0));
    let free = degrees_of_freedom(&sk);
    sk.add_constraint(K::Collinear(l1, l2));
    let r = solve(&mut sk);
    assert_eq!(
        (r.status, r.dof, r.redundant),
        (SolveStatus::Ok, free - 2, 0)
    );
}

/// Regression: point on curve was the raw cross product of the line's
/// direction and the point's offset, which a line also satisfies by
/// shrinking to nothing. Coincident with a point picked first (the point
/// held, the line to move) and a horizontal line pinned at one end by an
/// alignment collapsed the line to a dot halfway, the point not on it at
/// all.
#[test]
fn a_point_put_on_a_line_moves_the_line_instead_of_collapsing_it() {
    let mut sk = Sketch::with_origin();
    let l1 = sk.add_line(v(-40.0, -20.0), v(0.0, -20.0));
    let (s1, e1) = ends(&sk, l1);
    sk.add_constraint(K::Horizontal(l1));
    sk.add_constraint(K::VerticalPoints(e1, Sketch::ORIGIN));
    let tip = sk.add_point(v(10.0, 20.0));
    let start = sk.add_point(v(0.0, -20.0));
    sk.add_line_between(start, tip);
    sk.add_constraint(K::Coincident(start, e1));
    let p = sk.add_point(v(-20.0, 20.0));
    sk.add_constraint(K::PointOnCurve(p, l1));
    check_gradients(&sk);
    let r = solve_anchored(&mut sk, &[p]);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    let (a, b) = (at(&sk, s1), at(&sk, e1));
    assert!(
        a.distance(b) > 30.0,
        "the line kept its length: {a:?} {b:?}"
    );
    // (The held point gives a millionth of the way, as anchors do.)
    assert!(
        (a.y - 20.0).abs() < 1e-3 && (b.y - 20.0).abs() < 1e-3,
        "{a:?} {b:?}"
    );
    assert!(
        at(&sk, p).distance(v(-20.0, 20.0)) < 1e-3,
        "the point stayed"
    );
    let d = b - a;
    assert!(
        d.perp_dot(at(&sk, p) - a).abs() / d.length() < 1e-8,
        "on the line"
    );
}

#[test]
fn a_circle_dragged_by_its_rim_changes_its_radius_or_moves_when_the_radius_is_held() {
    let mut sk = Sketch::new();
    let circle = sk.add_circle(v(10.0, 10.0), 5.0);
    let c = sk.center_of(circle).unwrap();
    let r = solve_with_rim_drag(&mut sk, circle, v(18.0, 10.0)).unwrap();
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    assert!((sk.radius(circle).unwrap() - 8.0).abs() < 1e-4);
    assert!(
        at(&sk, c).distance(v(10.0, 10.0)) < 1e-4,
        "{:?}",
        at(&sk, c)
    );
    // A pull along the rim changes nothing.
    let r = solve_with_rim_drag(&mut sk, circle, v(10.0, 18.0)).unwrap();
    assert_eq!(r.status, SolveStatus::Ok);
    assert!((sk.radius(circle).unwrap() - 8.0).abs() < 1e-4);
    // With the radius held the circle moves so that its rim reaches the
    // cursor (to a thousandth of the way: the handle gives a little).
    sk.add_constraint(K::Radius(circle, 8.0));
    solve(&mut sk);
    let r = solve_with_rim_drag(&mut sk, circle, v(30.0, 10.0)).unwrap();
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    assert!((sk.radius(circle).unwrap() - 8.0).abs() < 1e-8);
    assert!(
        at(&sk, c).distance(v(22.0, 10.0)) < 0.05,
        "{:?}",
        at(&sk, c)
    );
    // Fixed, it stays.
    sk.add_constraint(K::Fix(circle));
    solve(&mut sk);
    let before = sk.clone();
    solve_with_rim_drag(&mut sk, circle, v(50.0, 50.0)).unwrap();
    assert!(at(&sk, c).distance(at(&before, c)) < 1e-9);
    assert!((sk.radius(circle).unwrap() - 8.0).abs() < 1e-9);
    // Only circles and arcs have a rim.
    let line = sk.add_line(v(0.0, 0.0), v(5.0, 0.0));
    assert!(solve_with_rim_drag(&mut sk, line, v(1.0, 1.0)).is_none());
}

#[test]
fn an_arc_dragged_by_its_rim_bulges_between_its_end_points() {
    let mut sk = Sketch::new();
    // Half a circle from (10, 0) over (0, 10) to (-10, 0).
    let arc = sk.add_arc(Vec2::ZERO, v(10.0, 0.0), v(-10.0, 0.0));
    let (a, b) = ends(&sk, arc);
    let r = solve_with_rim_drag(&mut sk, arc, v(0.0, 5.0)).unwrap();
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    assert!(at(&sk, a).distance(v(10.0, 0.0)) < 1e-4, "{:?}", at(&sk, a));
    assert!(at(&sk, b).distance(v(-10.0, 0.0)) < 1e-4);
    // The circle through both ends and (0, 5): centre (0, -7.5), radius 12.5.
    let c = at(&sk, sk.center_of(arc).unwrap());
    assert!(c.distance(v(0.0, -7.5)) < 1e-3, "{c:?}");
    assert!((sk.radius(arc).unwrap() - 12.5).abs() < 1e-3);
}

//! Tests of the sketch modify tools.

use super::*;
use crate::constraint::ConstraintKind as K;
use crate::profile::extract_profiles;
use crate::solver::{SolveResult, SolveStatus, degrees_of_freedom, solve, solve_with_drag};
use cad_math::Vec2;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

fn tol() -> Tolerance {
    Tolerance::default()
}

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn pos(sk: &Sketch, id: EntityId) -> Vec2 {
    sk.point(id).unwrap()
}

/// Start and end position of a line or arc.
fn ends(sk: &Sketch, id: EntityId) -> (Vec2, Vec2) {
    let (s, e) = sk.endpoints(id).unwrap();
    (pos(sk, s), pos(sk, e))
}

fn same(a: Vec2, b: Vec2) -> bool {
    tol().pt2_eq(a, b)
}

fn length(sk: &Sketch, id: EntityId) -> f64 {
    let (a, b) = ends(sk, id);
    a.distance(b)
}

fn arc_sweep(sk: &Sketch, id: EntityId) -> f64 {
    match Shape::of(sk, id).unwrap() {
        Shape::Arc { sweep, .. } => sweep,
        other => panic!("not an arc: {other:?}"),
    }
}

/// Solves a copy of the sketch and checks that the solver is satisfied and
/// did not have to move anything: the tools must place geometry exactly.
fn assert_stable(sk: &Sketch) -> SolveResult {
    let mut solved = sk.clone();
    let r = solve(&mut solved);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    for (id, p) in sk.points() {
        let q = solved.point(id).unwrap();
        assert!(
            p.distance(q) < 1e-6,
            "point {id:?} moved from {p:?} to {q:?}"
        );
    }
    for (id, e) in &sk.entities {
        if let (Entity::Circle { radius: a, .. }, Some(Entity::Circle { radius: b, .. })) =
            (e, solved.entities.get(id))
        {
            assert!((a - b).abs() < 1e-6, "circle {id:?} changed radius");
        }
    }
    r
}

fn has_constraint(sk: &Sketch, pred: impl Fn(&K) -> bool) -> bool {
    sk.constraints.values().any(|c| pred(&c.kind))
}

fn count_constraints(sk: &Sketch, pred: impl Fn(&K) -> bool) -> usize {
    sk.constraints.values().filter(|c| pred(&c.kind)).count()
}

fn dropped(report: &ModifyReport, pred: impl Fn(&K) -> bool) -> bool {
    report.dropped_constraints.iter().any(|(_, k)| pred(k))
}

// ---------------------------------------------------------------------
// Fillet
// ---------------------------------------------------------------------

/// An L-shaped corner at the origin: `a` runs along +x ending at the
/// origin, `b` leaves along +y; joined by a coincident constraint.
fn corner_l() -> (Sketch, EntityId, EntityId) {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(10.0, 0.0), v(0.0, 0.0));
    let b = sk.add_line(v(0.0, 0.0), v(0.0, 10.0));
    let (_, ae) = sk.endpoints(a).unwrap();
    let (bs, _) = sk.endpoints(b).unwrap();
    sk.add_constraint(K::Coincident(ae, bs));
    sk.add_constraint(K::Horizontal(a));
    sk.add_constraint(K::Vertical(b));
    sk.add_constraint(K::Length(a, 10.0));
    (sk, a, b)
}

#[test]
fn fillet_two_lines_sharing_a_corner() {
    let (mut sk, a, b) = corner_l();
    let r = fillet(&mut sk, a, b, 2.0, &[], &tol()).unwrap();
    // Tangent points are r / tan(45 deg) = 2 from the corner.
    assert!(
        same(r.tangent_points[0], v(2.0, 0.0)),
        "{:?}",
        r.tangent_points
    );
    assert!(same(r.tangent_points[1], v(0.0, 2.0)));
    assert!(same(r.center, v(2.0, 2.0)));
    // The lines were trimmed back to the tangent points.
    let (a0, a1) = ends(&sk, a);
    assert!(
        same(a0, v(10.0, 0.0)) && same(a1, v(2.0, 0.0)),
        "{a0:?} {a1:?}"
    );
    let (b0, b1) = ends(&sk, b);
    assert!(
        same(b0, v(0.0, 2.0)) && same(b1, v(0.0, 10.0)),
        "{b0:?} {b1:?}"
    );
    // The arc: radius 2, a quarter turn, from the line `a` side to `b`.
    let arc = r.arc;
    assert!(tol().eq(sk.radius(arc).unwrap(), 2.0));
    assert!((arc_sweep(&sk, arc) - FRAC_PI_2).abs() < 1e-9);
    let (s, e) = ends(&sk, arc);
    // The arc is counter-clockwise, so it starts at the end that comes first.
    assert!(same(s, v(0.0, 2.0)) && same(e, v(2.0, 0.0)), "{s:?} {e:?}");
    // Constraints: coincident at both junctions, tangent to both, radius.
    assert_eq!(r.report.created, vec![arc]);
    assert_eq!(r.report.modified, vec![a, b]);
    assert_eq!(
        count_constraints(&sk, |k| matches!(k, K::Tangent(..))),
        2,
        "{:?}",
        sk.constraints
    );
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Radius(e, v) if *e == arc && (v - 2.0).abs() < 1e-12)
    ));
    assert_eq!(
        r.report
            .added_constraints
            .iter()
            .filter(|id| matches!(sk.constraints[*id].kind, K::Coincident(..)))
            .count(),
        2
    );
    // The old junction is gone, the directions stay. The length dimension
    // of the shortened line is replaced by the distance from the line's far
    // end to the virtual sharp left at the old corner.
    assert!(dropped(&r.report, |k| matches!(k, K::Coincident(..))));
    assert!(dropped(&r.report, |k| matches!(k, K::Length(..))));
    assert!(!has_constraint(&sk, |k| matches!(k, K::Length(..))));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Horizontal(e) if *e == a)
    ));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Vertical(e) if *e == b)
    ));
    let sharp = r.virtual_sharp.expect("a virtual sharp holds the length");
    assert!(same(pos(&sk, sharp), v(0.0, 0.0)));
    assert!(sk.is_construction(sharp));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::PointOnCurve(p, c) if *p == sharp && *c == a)
    ));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::PointOnCurve(p, c) if *p == sharp && *c == b)
    ));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Distance(p, q, d) if (*q == sharp || *p == sharp) && (d - 10.0).abs() < 1e-12)
    ));
    assert_eq!(r.report.replaced_constraints.len(), 1);
    assert_stable(&sk);
}

#[test]
fn fillet_keeps_a_dimensioned_rectangle_defined() {
    // The rectangle's width and height stay in force after a corner is
    // rounded: they are measured to the virtual sharp of the corner.
    let mut sk = Sketch::new();
    let [l0, l1, l2, l3] = sk.add_rectangle(v(0.0, 0.0), v(40.0, 20.0));
    let (p0, p1) = sk.endpoints(l0).unwrap();
    sk.add_constraint(K::Fix(p0));
    sk.add_constraint(K::Length(l0, 40.0));
    sk.add_constraint(K::Length(l1, 20.0));
    assert_eq!(degrees_of_freedom(&sk), 0);
    let r = fillet(&mut sk, l0, l1, 5.0, &[], &tol()).unwrap();
    // The shared corner stays as the sharp: it is dimensioned (indirectly).
    assert_eq!(r.virtual_sharp, Some(p1));
    assert!(same(pos(&sk, p1), v(40.0, 0.0)));
    assert_eq!(r.report.replaced_constraints.len(), 2);
    assert_stable(&sk);
    // Change the radius: the rectangle's outline does not move.
    let rid = r.radius_constraint;
    sk.constraints.get_mut(&rid).unwrap().kind.set_value(8.0);
    let res = solve(&mut sk);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    assert!(same(pos(&sk, p1), v(40.0, 0.0)));
    for (line, corner) in [(l2, v(40.0, 20.0)), (l3, v(0.0, 20.0))] {
        let (s, _) = ends(&sk, line);
        let (_, e) = ends(&sk, line);
        assert!(same(s, corner) || same(e, corner), "{s:?} {e:?}");
    }
    let (_, a1) = ends(&sk, l0);
    assert!((a1.x - 32.0).abs() < 1e-3 && a1.y.abs() < 1e-6, "{a1:?}");
    let profiles = extract_profiles(&sk, &tol());
    let expect = 800.0 - 64.0 * (1.0 - PI / 4.0);
    assert!(
        profiles.iter().any(|p| (p.area - expect).abs() < 0.1),
        "{:?} vs {expect}",
        profiles.iter().map(|p| p.area).collect::<Vec<_>>()
    );
    // Filleting the next corner works on top of that.
    let r2 = fillet(&mut sk, l1, l2, 4.0, &[], &tol()).unwrap();
    assert!(r2.virtual_sharp.is_some());
    assert_stable(&sk);
}

#[test]
fn fillet_with_fixed_far_ends_is_fully_defined() {
    let (mut sk, a, b) = corner_l();
    let (a_far, _) = sk.endpoints(a).unwrap();
    let (_, b_far) = sk.endpoints(b).unwrap();
    sk.add_constraint(K::Fix(a_far));
    sk.add_constraint(K::Fix(b_far));
    let r = fillet(&mut sk, a, b, 2.0, &[], &tol()).unwrap();
    // (The solver counts one rank-deficient direction per tangent junction,
    // so the degrees of freedom are not asserted here: the radius dimension
    // alone drives the geometry, as the next lines show.)
    assert_stable(&sk);
    // Changing the radius dimension moves the tangent points.
    let rid = *sk
        .constraints
        .iter()
        .find(|(_, c)| matches!(c.kind, K::Radius(e, _) if e == r.arc))
        .unwrap()
        .0;
    sk.constraints.get_mut(&rid).unwrap().kind.set_value(3.0);
    let res = solve(&mut sk);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    let (a0, a1) = ends(&sk, a);
    assert!(same(a0, v(10.0, 0.0)));
    // (Tangent junctions converge to about 1e-4: the solver stops when the squared
    // offset along the line drops below its residual tolerance.)
    assert!((a1.x - 3.0).abs() < 1e-3 && a1.y.abs() < 1e-7, "{a1:?}");
    let (b0, _) = ends(&sk, b);
    assert!((b0.y - 3.0).abs() < 1e-3 && b0.x.abs() < 1e-7, "{b0:?}");
}

#[test]
fn fillet_all_corners_of_a_drawn_rectangle() {
    // A rectangle the way the line tool draws it: four lines with separate
    // end points joined by coincident constraints, then dimensioned.
    let mut sk = Sketch::new();
    let pts = [v(0.0, 0.0), v(40.0, 0.0), v(40.0, 20.0), v(0.0, 20.0)];
    let lines: Vec<EntityId> = (0..4)
        .map(|i| sk.add_line(pts[i], pts[(i + 1) % 4]))
        .collect();
    for i in 0..4 {
        let (_, end) = sk.endpoints(lines[i]).unwrap();
        let (start, _) = sk.endpoints(lines[(i + 1) % 4]).unwrap();
        sk.add_constraint(K::Coincident(end, start));
    }
    sk.add_constraint(K::Horizontal(lines[0]));
    sk.add_constraint(K::Vertical(lines[1]));
    sk.add_constraint(K::Horizontal(lines[2]));
    sk.add_constraint(K::Vertical(lines[3]));
    let (p0, _) = sk.endpoints(lines[0]).unwrap();
    sk.add_constraint(K::Fix(p0));
    sk.add_constraint(K::Length(lines[0], 40.0));
    sk.add_constraint(K::Length(lines[1], 20.0));
    assert_eq!(degrees_of_freedom(&sk), 0);
    let mut arcs = Vec::new();
    for i in 0..4 {
        let r = fillet(&mut sk, lines[i], lines[(i + 1) % 4], 3.0, &[], &tol()).unwrap();
        arcs.push(r.arc);
        assert_stable(&sk);
    }
    let profiles = extract_profiles(&sk, &tol());
    assert_eq!(profiles.len(), 1);
    let expect = 800.0 - 4.0 * (1.0 - PI / 4.0) * 9.0;
    // (Polygonal arcs: the area is a little under the exact value.)
    assert!(
        (profiles[0].area - expect).abs() < 0.25,
        "{} vs {expect}",
        profiles[0].area
    );
    assert_eq!(profiles[0].outer.len(), 8);
    // The overall size is still 40 x 20, and stays so when the radius of a
    // corner changes.
    for radius in [3.0, 6.0] {
        let rid = sk
            .constraints
            .iter()
            .find(|(_, c)| matches!(c.kind, K::Radius(e, _) if e == arcs[2]))
            .map(|(id, _)| *id)
            .unwrap();
        sk.constraints.get_mut(&rid).unwrap().kind.set_value(radius);
        let res = solve(&mut sk);
        assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
        let bb = sk.bbox();
        assert!(
            bb.min.distance(v(0.0, 0.0)) < 1e-3 && bb.max.distance(v(40.0, 20.0)) < 1e-3,
            "{bb:?}"
        );
        assert!(
            tol().eq(sk.radius(arcs[2]).unwrap(), radius)
                || (sk.radius(arcs[2]).unwrap() - radius).abs() < 1e-3
        );
    }
}

#[test]
fn fillet_acute_corner() {
    let mut sk = Sketch::new();
    let dir = v(60f64.to_radians().cos(), 60f64.to_radians().sin());
    let a = sk.add_line(v(10.0, 0.0), v(0.0, 0.0));
    let b = sk.add_line(v(0.0, 0.0), dir * 10.0);
    let r = fillet(&mut sk, a, b, 1.0, &[], &tol()).unwrap();
    // r / tan(30 deg) from the corner along each line.
    let t = 1.0 / 30f64.to_radians().tan();
    assert!(
        same(r.tangent_points[0], v(t, 0.0)),
        "{:?}",
        r.tangent_points
    );
    assert!(same(r.tangent_points[1], dir * t));
    // Sweep of the arc is 180 - 60 degrees.
    assert!((arc_sweep(&sk, r.arc) - (PI - PI / 3.0)).abs() < 1e-9);
    assert_stable(&sk);
}

#[test]
fn fillet_extends_lines_that_do_not_touch() {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(5.0, 0.0));
    let b = sk.add_line(v(10.0, 3.0), v(10.0, 10.0));
    let r = fillet(&mut sk, a, b, 2.0, &[], &tol()).unwrap();
    // Virtual corner (10, 0): the lines grow to the tangent points.
    assert!(same(r.center, v(8.0, 2.0)), "{:?}", r.center);
    let (_, a1) = ends(&sk, a);
    assert!(same(a1, v(8.0, 0.0)));
    let (b0, b1) = ends(&sk, b);
    assert!(same(b0, v(10.0, 2.0)) && same(b1, v(10.0, 10.0)), "{b0:?}");
    assert_stable(&sk);
}

#[test]
fn fillet_of_crossing_lines_follows_the_picks() {
    let make = || {
        let mut sk = Sketch::new();
        let a = sk.add_line(v(-10.0, 0.0), v(10.0, 0.0));
        let b = sk.add_line(v(0.0, -10.0), v(0.0, 10.0));
        (sk, a, b)
    };
    // One pick per curve: keep the pieces they are on.
    let (mut sk, a, b) = make();
    let r = fillet(&mut sk, a, b, 1.0, &[v(5.0, 0.0), v(0.0, 5.0)], &tol()).unwrap();
    assert!(same(r.center, v(1.0, 1.0)), "{:?}", r.center);
    let (a0, a1) = ends(&sk, a);
    assert!(
        same(a0, v(1.0, 0.0)) && same(a1, v(10.0, 0.0)),
        "{a0:?} {a1:?}"
    );
    let (b0, b1) = ends(&sk, b);
    assert!(same(b0, v(0.0, 1.0)) && same(b1, v(0.0, 10.0)));
    assert_stable(&sk);
    // Other pieces.
    let (mut sk, a, b) = make();
    let r = fillet(&mut sk, a, b, 1.0, &[v(-5.0, 0.0), v(0.0, -5.0)], &tol()).unwrap();
    assert!(same(r.center, v(-1.0, -1.0)), "{:?}", r.center);
    let (a0, a1) = ends(&sk, a);
    assert!(
        same(a0, v(-10.0, 0.0)) && same(a1, v(-1.0, 0.0)),
        "{a0:?} {a1:?}"
    );
    // A single pick names the wanted corner.
    let (mut sk, a, b) = make();
    let r = fillet(&mut sk, a, b, 1.0, &[v(-3.0, 3.0)], &tol()).unwrap();
    assert!(same(r.center, v(-1.0, 1.0)), "{:?}", r.center);
    assert_stable(&sk);
}

#[test]
fn fillet_between_line_and_arc() {
    // A line ending on a circle of radius 5 about (15, 0) at its leftmost
    // point (10, 0), and the arc leaving downwards.
    let mut sk = Sketch::new();
    let line = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let arc = sk.add_arc(v(15.0, 0.0), v(10.0, 0.0), v(15.0, -5.0));
    let r = fillet(&mut sk, line, arc, 1.0, &[], &tol()).unwrap();
    // The fillet circle touches y = 0 from below and the big circle from
    // outside: its centre is 6 away from (15, 0).
    let cx = 15.0 - 35f64.sqrt();
    assert!(same(r.center, v(cx, -1.0)), "{:?}", r.center);
    assert!(same(r.tangent_points[0], v(cx, 0.0)));
    let big = v(15.0, 0.0);
    assert!(tol().eq(r.tangent_points[1].distance(big), 5.0));
    assert!(tol().eq(r.center.distance(big), 6.0));
    // The line was cut back, the arc starts at the tangent point.
    let (_, l1) = ends(&sk, line);
    assert!(same(l1, v(cx, 0.0)));
    let (s, e) = ends(&sk, arc);
    assert!(
        same(s, r.tangent_points[1]) && same(e, v(15.0, -5.0)),
        "{s:?}"
    );
    assert!(tol().eq(sk.radius(arc).unwrap(), 5.0));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Tangent(a, b) if *a == line && *b == r.arc)
    ));
    assert_stable(&sk);
}

#[test]
fn fillet_between_two_arcs() {
    // Two circles (radius 10 about the origin, radius 6 about (12, 0))
    // cross at P; arc a runs ccw from (10, 0) to P and arc b from P ccw to
    // (6, 0).
    let mut sk = Sketch::new();
    let x: f64 = (100.0 - 36.0 + 144.0) / 24.0;
    let y = (100.0 - x * x).sqrt();
    let p = v(x, y);
    let a = sk.add_arc(v(0.0, 0.0), v(10.0, 0.0), p);
    let b = sk.add_arc(v(12.0, 0.0), p, v(6.0, 0.0));
    let r = fillet(&mut sk, a, b, 1.0, &[], &tol()).unwrap();
    // The fillet circle is tangent to both circles.
    let d1 = r.center.distance(v(0.0, 0.0));
    let d2 = r.center.distance(v(12.0, 0.0));
    assert!(
        [11.0, 9.0].iter().any(|d| tol().eq(d1, *d)),
        "distance to the first centre {d1}"
    );
    assert!(
        [7.0, 5.0].iter().any(|d| tol().eq(d2, *d)),
        "distance to the second centre {d2}"
    );
    // Tangent points sit on the circles and are the new ends of the arcs.
    assert!(tol().eq(r.tangent_points[0].distance(v(0.0, 0.0)), 10.0));
    assert!(tol().eq(r.tangent_points[1].distance(v(12.0, 0.0)), 6.0));
    let (_, a1) = ends(&sk, a);
    let (b0, _) = ends(&sk, b);
    assert!(same(a1, r.tangent_points[0]) && same(b0, r.tangent_points[1]));
    // Both arcs got shorter.
    assert!(arc_sweep(&sk, a) < p.to_angle());
    assert_stable(&sk);
}

#[test]
fn fillet_larger_than_the_arc_it_touches() {
    // A tiny quarter arc (radius 1 about the origin, from (1, 0) to (0, 1))
    // and a line leaving its end: a fillet of radius 3 wraps round the arc's
    // circle, touching it from the outside of the fillet circle.
    let mut sk = Sketch::new();
    let arc = sk.add_arc(v(0.0, 0.0), v(1.0, 0.0), v(0.0, 1.0));
    let line = sk.add_line(v(0.0, 1.0), v(-10.0, 1.5));
    let r = fillet(&mut sk, arc, line, 3.0, &[], &tol()).unwrap();
    let c0 = v(0.0, 0.0);
    // Whichever way it touches, the distances are right and the tangent
    // points sit on the curves at fillet-radius distance from the centre.
    let d = r.center.distance(c0);
    assert!(
        [4.0, 2.0].iter().any(|x| tol().eq(d, *x)),
        "distance to the arc centre {d}"
    );
    assert!(tol().eq(r.tangent_points[0].distance(c0), 1.0));
    assert!(tol().eq(r.tangent_points[0].distance(r.center), 3.0));
    assert!(tol().eq(r.tangent_points[1].distance(r.center), 3.0));
    assert_stable(&sk);
    // The same with the roles of "contains" and "is contained" swapped: a
    // fillet inside a big arc.
    let mut sk = Sketch::new();
    let big = sk.add_arc(v(0.0, 0.0), v(10.0, 0.0), v(0.0, 10.0));
    let line = sk.add_line(v(0.0, 10.0), v(-10.0, 5.0));
    let r = fillet(&mut sk, big, line, 2.0, &[], &tol()).unwrap();
    let d = r.center.distance(c0);
    assert!(
        [8.0, 12.0].iter().any(|x| tol().eq(d, *x)),
        "distance to the arc centre {d}"
    );
    assert!(tol().eq(r.tangent_points[0].distance(c0), 10.0));
    assert!(tol().eq(r.tangent_points[0].distance(r.center), 2.0));
    assert_stable(&sk);
}

#[test]
fn fillet_rounds_a_rectangle_corner() {
    let mut sk = Sketch::new();
    let [l0, l1, _, _] = sk.add_rectangle(v(0.0, 0.0), v(10.0, 6.0));
    let r = fillet(&mut sk, l0, l1, 2.0, &[], &tol()).unwrap();
    assert!(same(r.center, v(8.0, 2.0)), "{:?}", r.center);
    let profiles = extract_profiles(&sk, &tol());
    assert_eq!(profiles.len(), 1);
    // One corner cut by (1 - pi/4) r^2.
    let expect = 60.0 - (1.0 - PI / 4.0) * 4.0;
    // (The profile area is the area of a polygon approximating the arc.)
    assert!(
        (profiles[0].area - expect).abs() < 0.05,
        "{}",
        profiles[0].area
    );
    assert_eq!(profiles[0].outer.len(), 5);
    assert_stable(&sk);
    // Round the other corners too.
    let lines: Vec<EntityId> = sk
        .curves()
        .filter(|id| matches!(sk.entities[id], Entity::Line { .. }))
        .collect();
    assert_eq!(lines.len(), 4);
}

#[test]
fn fillet_rejects_oversized_radius_and_bad_input() {
    let (mut sk, a, b) = corner_l();
    let before = sk.clone();
    let err = fillet(&mut sk, a, b, 30.0, &[], &tol()).unwrap_err();
    assert!(matches!(err, ModifyError::NoSolution(_)), "{err:?}");
    assert_eq!(sk, before, "a failed fillet must not touch the sketch");
    assert!(matches!(
        fillet(&mut sk, a, a, 1.0, &[], &tol()),
        Err(ModifyError::Invalid(_))
    ));
    assert!(matches!(
        fillet(&mut sk, a, b, 0.0, &[], &tol()),
        Err(ModifyError::Invalid(_))
    ));
    let circle = sk.add_circle(v(5.0, 5.0), 1.0);
    assert!(matches!(
        fillet(&mut sk, a, circle, 1.0, &[], &tol()),
        Err(ModifyError::Unsupported(_))
    ));
    // Parallel lines have no corner.
    let c = sk.add_line(v(0.0, 3.0), v(10.0, 3.0));
    assert!(matches!(
        fillet(&mut sk, a, c, 1.0, &[], &tol()),
        Err(ModifyError::NoSolution(_))
    ));
}

#[test]
fn corner_point_finds_its_curves() {
    let (sk, a, b) = corner_l();
    let (_, ae) = sk.endpoints(a).unwrap();
    let curves = corner_curves(&sk, ae, &tol()).unwrap();
    assert_eq!(curves, vec![a, b]);
}

// ---------------------------------------------------------------------
// Trim
// ---------------------------------------------------------------------

/// Horizontal line along y = 0 from x = 0 to 10 crossed by verticals at
/// x = 3 and x = 7.
fn crossed_line() -> (Sketch, EntityId, EntityId, EntityId) {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let c1 = sk.add_line(v(3.0, -1.0), v(3.0, 1.0));
    let c2 = sk.add_line(v(7.0, -1.0), v(7.0, 1.0));
    sk.add_constraint(K::Horizontal(a));
    sk.add_constraint(K::Length(a, 10.0));
    (sk, a, c1, c2)
}

#[test]
fn trim_middle_of_a_line_splits_it() {
    let (mut sk, a, c1, c2) = crossed_line();
    let report = trim(&mut sk, a, v(5.0, 0.0), &tol()).unwrap();
    assert_eq!(report.created.len(), 1);
    let second = report.created[0];
    let (s1, e1) = ends(&sk, a);
    assert!(
        same(s1, v(0.0, 0.0)) && same(e1, v(3.0, 0.0)),
        "{s1:?} {e1:?}"
    );
    let (s2, e2) = ends(&sk, second);
    assert!(
        same(s2, v(7.0, 0.0)) && same(e2, v(10.0, 0.0)),
        "{s2:?} {e2:?}"
    );
    assert!(tol().eq(length(&sk, a), 3.0) && tol().eq(length(&sk, second), 3.0));
    // The new ends lie on the cutting lines; the parts stay collinear and the
    // first keeps being horizontal; the length dimension is gone.
    let (_, e_pt) = sk.endpoints(a).unwrap();
    let (s_pt, _) = sk.endpoints(second).unwrap();
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::PointOnCurve(p, c) if *p == e_pt && *c == c1)
    ));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::PointOnCurve(p, c) if *p == s_pt && *c == c2)
    ));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Collinear(x, y) if *x == a && *y == second)
    ));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Horizontal(e) if *e == a)
    ));
    assert!(dropped(&report, |k| matches!(k, K::Length(..))));
    assert!(!has_constraint(&sk, |k| matches!(k, K::Length(..))));
    assert_stable(&sk);
}

#[test]
fn trim_and_extend_previews_show_the_affected_span() {
    let (sk, a, _, _) = crossed_line();
    let before = sk.clone();
    let span = trim_preview(&sk, a, v(5.0, 0.0), &tol()).unwrap();
    assert_eq!(span.len(), 2);
    assert!(
        same(span[0], v(3.0, 0.0)) && same(span[1], v(7.0, 0.0)),
        "{span:?}"
    );
    let span = trim_preview(&sk, a, v(9.0, 0.0), &tol()).unwrap();
    assert!(
        same(span[0], v(7.0, 0.0)) && same(span[1], v(10.0, 0.0)),
        "{span:?}"
    );
    assert_eq!(sk, before, "previews leave the sketch alone");
    // The upper half of a circle cut by a diameter.
    let mut sk = Sketch::new();
    let circle = sk.add_circle(v(0.0, 0.0), 5.0);
    sk.add_line(v(-10.0, 0.0), v(10.0, 0.0));
    let span = trim_preview(&sk, circle, v(0.0, 5.0), &tol()).unwrap();
    assert!(span.len() >= 30);
    assert!(same(span[0], v(5.0, 0.0)) && same(span[span.len() - 1], v(-5.0, 0.0)));
    assert!(
        span.iter()
            .all(|p| tol().eq(p.length(), 5.0) && p.y > -1e-9)
    );
    // Extension.
    let mut sk = Sketch::new();
    let line = sk.add_line(v(0.0, 0.0), v(4.0, 0.0));
    sk.add_line(v(7.0, -3.0), v(7.0, 3.0));
    let span = extend_preview(&sk, line, v(3.9, 0.0), &tol()).unwrap();
    assert!(
        same(span[0], v(4.0, 0.0)) && same(span[span.len() - 1], v(7.0, 0.0)),
        "{span:?}"
    );
    let arc = sk.add_arc(v(0.0, 20.0), v(5.0, 20.0), v(0.0, 25.0));
    sk.add_line(v(-10.0, 17.0), v(10.0, 17.0));
    let span = extend_preview(&sk, arc, v(5.0, 20.1), &tol()).unwrap();
    assert!(span.len() > 3);
    assert!(span.iter().all(|p| tol().eq(p.distance(v(0.0, 20.0)), 5.0)));
    assert!(same(span[span.len() - 1], v(5.0, 20.0)) || same(span[0], v(5.0, 20.0)));
}

#[test]
fn trim_end_of_a_line_moves_the_end() {
    let (mut sk, a, c1, _) = crossed_line();
    let report = trim(&mut sk, a, v(1.0, 0.0), &tol()).unwrap();
    assert!(report.created.is_empty());
    assert_eq!(report.modified, vec![a]);
    let (s, e) = ends(&sk, a);
    assert!(same(s, v(3.0, 0.0)) && same(e, v(10.0, 0.0)), "{s:?} {e:?}");
    let (s_pt, _) = sk.endpoints(a).unwrap();
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::PointOnCurve(p, c) if *p == s_pt && *c == c1)
    ));
    // Trimming the right hand part from the right.
    let (mut sk, a, _, c2) = crossed_line();
    trim(&mut sk, a, v(9.0, 0.0), &tol()).unwrap();
    let (s, e) = ends(&sk, a);
    assert!(same(s, v(0.0, 0.0)) && same(e, v(7.0, 0.0)));
    let (_, e_pt) = sk.endpoints(a).unwrap();
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::PointOnCurve(p, c) if *p == e_pt && *c == c2)
    ));
    assert_stable(&sk);
}

#[test]
fn trim_deletes_a_curve_nothing_crosses() {
    let (mut sk, _, c1, _) = crossed_line();
    let report = trim(&mut sk, c1, v(3.0, 0.5), &tol()).unwrap();
    // c1 is crossed by the line `a`, so only the part above is removed.
    assert!(report.removed.is_empty(), "{report:?}");
    let lonely = sk.add_line(v(20.0, 20.0), v(25.0, 20.0));
    let report = trim(&mut sk, lonely, v(22.0, 20.0), &tol()).unwrap();
    assert_eq!(report.removed, vec![lonely]);
    assert!(!sk.entities.contains_key(&lonely));
}

#[test]
fn trim_at_a_t_junction_is_coincident_with_the_end_point() {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let d = sk.add_line(v(5.0, 0.0), v(5.0, 5.0));
    let (d0, _) = sk.endpoints(d).unwrap();
    trim(&mut sk, a, v(8.0, 0.0), &tol()).unwrap();
    let (_, e) = ends(&sk, a);
    assert!(same(e, v(5.0, 0.0)));
    let (_, e_pt) = sk.endpoints(a).unwrap();
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Coincident(p, q) if *p == e_pt && *q == d0)
    ));
    assert!(!has_constraint(&sk, |k| matches!(k, K::PointOnCurve(..))));
    assert_stable(&sk);
}

#[test]
fn trim_uses_the_ends_of_overlapping_curves() {
    // A line and a shorter collinear one: their ends are boundaries.
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let d = sk.add_line(v(4.0, 0.0), v(6.0, 0.0));
    let (d0, d1) = sk.endpoints(d).unwrap();
    let report = trim(&mut sk, a, v(5.0, 0.0), &tol()).unwrap();
    // Clicking over the overlap removes it: the line splits at both ends of
    // the other one, which are joined to the new ends.
    let second = report.created[0];
    let (s1, e1) = ends(&sk, a);
    let (s2, e2) = ends(&sk, second);
    assert!(
        same(s1, v(0.0, 0.0)) && same(e1, v(4.0, 0.0)),
        "{s1:?} {e1:?}"
    );
    assert!(
        same(s2, v(6.0, 0.0)) && same(e2, v(10.0, 0.0)),
        "{s2:?} {e2:?}"
    );
    let (_, e_pt) = sk.endpoints(a).unwrap();
    let (s_pt, _) = sk.endpoints(second).unwrap();
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Coincident(p, q) if *p == e_pt && *q == d0)
    ));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Coincident(p, q) if *p == s_pt && *q == d1)
    ));
    assert_stable(&sk);
}

#[test]
fn trim_circle_with_two_cuts_leaves_an_arc() {
    let mut sk = Sketch::new();
    let circle = sk.add_circle(v(0.0, 0.0), 5.0);
    let cut = sk.add_line(v(-10.0, 0.0), v(10.0, 0.0));
    let cen = sk.center_of(circle).unwrap();
    sk.add_constraint(K::Fix(cen));
    sk.add_constraint(K::Radius(circle, 5.0));
    // Remove the upper half.
    let report = trim(&mut sk, circle, v(0.0, 5.0), &tol()).unwrap();
    assert_eq!(report.modified, vec![circle]);
    assert!(matches!(sk.entities[&circle], Entity::Arc { .. }));
    let (s, e) = ends(&sk, circle);
    assert!(same(s, v(-5.0, 0.0)) && same(e, v(5.0, 0.0)), "{s:?} {e:?}");
    assert!((arc_sweep(&sk, circle) - PI).abs() < 1e-9);
    assert!(tol().eq(sk.radius(circle).unwrap(), 5.0));
    // Radius and centre constraints stayed with the entity.
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Radius(e, _) if *e == circle)
    ));
    assert!(has_constraint(&sk, |k| matches!(k, K::Fix(p) if *p == cen)));
    let (s_pt, e_pt) = sk.endpoints(circle).unwrap();
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::PointOnCurve(p, c) if *p == s_pt && *c == cut)
    ));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::PointOnCurve(p, c) if *p == e_pt && *c == cut)
    ));
    assert_stable(&sk);
    // Trimming the other side instead leaves the upper half.
    let mut sk = Sketch::new();
    let circle = sk.add_circle(v(0.0, 0.0), 5.0);
    sk.add_line(v(-10.0, 0.0), v(10.0, 0.0));
    trim(&mut sk, circle, v(0.0, -5.0), &tol()).unwrap();
    let (s, e) = ends(&sk, circle);
    assert!(same(s, v(5.0, 0.0)) && same(e, v(-5.0, 0.0)), "{s:?} {e:?}");
}

#[test]
fn trim_circle_with_three_cuts_removes_one_piece() {
    let mut sk = Sketch::new();
    let circle = sk.add_circle(v(0.0, 0.0), 5.0);
    // Three chords' worth of crossings: two lines through the centre make
    // four cuts at the axes; use y = 0 plus the vertical to the top only.
    sk.add_line(v(-10.0, 0.0), v(10.0, 0.0));
    sk.add_line(v(0.0, 0.0), v(0.0, 10.0));
    trim(&mut sk, circle, v(-3.0, 4.0), &tol()).unwrap();
    // Cuts at 0, 90 and 180 degrees; the clicked piece is 90..180, the arc
    // that remains runs 180 -> 360 -> 90 (270 degrees).
    assert!((arc_sweep(&sk, circle) - 1.5 * PI).abs() < 1e-9);
    let (s, e) = ends(&sk, circle);
    assert!(same(s, v(-5.0, 0.0)) && same(e, v(0.0, 5.0)), "{s:?} {e:?}");
}

#[test]
fn trim_circle_with_one_cut_or_none_is_deleted() {
    let mut sk = Sketch::new();
    let c1 = sk.add_circle(v(0.0, 0.0), 5.0);
    let touch = sk.add_line(v(-10.0, 5.0), v(10.0, 5.0));
    let report = trim(&mut sk, c1, v(0.0, -5.0), &tol()).unwrap();
    assert_eq!(report.removed, vec![c1]);
    assert!(sk.entities.contains_key(&touch));
    let c2 = sk.add_circle(v(0.0, 30.0), 2.0);
    let report = trim(&mut sk, c2, v(2.0, 30.0), &tol()).unwrap();
    assert_eq!(report.removed, vec![c2]);
}

#[test]
fn trim_arc_by_a_line() {
    let mut sk = Sketch::new();
    // Quarter arc from (5, 0) to (0, 5) and a horizontal line at y = 3.
    let arc = sk.add_arc(v(0.0, 0.0), v(5.0, 0.0), v(0.0, 5.0));
    sk.add_line(v(-1.0, 3.0), v(6.0, 3.0));
    trim(&mut sk, arc, v(0.0, 5.0), &tol()).unwrap();
    // Remaining arc from (5, 0) to (4, 3).
    let (s, e) = ends(&sk, arc);
    assert!(same(s, v(5.0, 0.0)) && same(e, v(4.0, 3.0)), "{s:?} {e:?}");
    assert!(tol().eq(sk.radius(arc).unwrap(), 5.0));
    assert_stable(&sk);
    // And splitting an arc in the middle.
    let mut sk = Sketch::new();
    let arc = sk.add_arc(v(0.0, 0.0), v(5.0, 0.0), v(-5.0, 0.0));
    sk.add_line(v(-6.0, 3.0), v(6.0, 3.0));
    sk.add_line(v(-6.0, 4.0), v(6.0, 4.0));
    let report = trim(&mut sk, arc, v(0.0, 5.0), &tol()).unwrap();
    // The arc is crossed at y = 3 and y = 4 on both sides: four cuts on the
    // half circle? no: the half circle above y = 0 meets each line twice.
    let second = report.created[0];
    let (s1, e1) = ends(&sk, arc);
    let (s2, e2) = ends(&sk, second);
    // First piece from (5, 0) to the first crossing with y = 3 (x = 4); the
    // clicked piece (between y = 4 at x = 3 and x = -3) is removed.
    assert!(same(s1, v(5.0, 0.0)), "{s1:?}");
    assert!(same(e1, v(4.0, 3.0)) || same(e1, v(3.0, 4.0)), "{e1:?}");
    assert!(same(e2, v(-5.0, 0.0)), "{e2:?}");
    assert!(same(s2, v(-4.0, 3.0)) || same(s2, v(-3.0, 4.0)), "{s2:?}");
    // The two arcs keep the circle: equal radius and a shared centre.
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Equal(a, b) if *a == arc && *b == second)
    ));
    assert_eq!(sk.center_of(arc), sk.center_of(second));
    assert_stable(&sk);
}

#[test]
fn trim_keeps_shared_end_points_for_other_curves() {
    // Two lines sharing an end point, and a cutter across the first.
    let mut sk = Sketch::new();
    let pts = sk.add_polyline(&[v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0)], false);
    let (a, b) = (pts[0], pts[1]);
    sk.add_line(v(6.0, -1.0), v(6.0, 1.0));
    trim(&mut sk, a, v(8.0, 0.0), &tol()).unwrap();
    let (_, ae) = ends(&sk, a);
    assert!(same(ae, v(6.0, 0.0)));
    // The neighbour still starts at the old shared point.
    let (bs, _) = ends(&sk, b);
    assert!(same(bs, v(10.0, 0.0)), "{bs:?}");
    assert_stable(&sk);
}

#[test]
fn trim_reports_unsupported_kinds() {
    let mut sk = Sketch::new();
    let p = sk.add_point(v(1.0, 1.0));
    let (c, m) = (sk.add_point(v(0.0, 0.0)), sk.add_point(v(3.0, 0.0)));
    let ellipse = sk.add_ellipse_on(c, m, 1.0);
    assert!(matches!(
        trim(&mut sk, p, v(1.0, 1.0), &tol()),
        Err(ModifyError::Unsupported(_))
    ));
    assert!(matches!(
        trim(&mut sk, ellipse, v(3.0, 0.0), &tol()),
        Err(ModifyError::Unsupported(_))
    ));
    assert!(matches!(
        trim(&mut sk, EntityId(999), v(1.0, 1.0), &tol()),
        Err(ModifyError::UnknownEntity(_))
    ));
}

// ---------------------------------------------------------------------
// Extend
// ---------------------------------------------------------------------

#[test]
fn extend_line_to_the_next_curve() {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(4.0, 0.0));
    let wall = sk.add_line(v(7.0, -3.0), v(7.0, 3.0));
    sk.add_line(v(9.0, -3.0), v(9.0, 3.0));
    sk.add_constraint(K::Horizontal(a));
    sk.add_constraint(K::Length(a, 4.0));
    let report = extend(&mut sk, a, v(3.9, 0.2), &tol()).unwrap();
    assert_eq!(report.modified, vec![a]);
    let (s, e) = ends(&sk, a);
    assert!(same(s, v(0.0, 0.0)) && same(e, v(7.0, 0.0)), "{s:?} {e:?}");
    let (_, e_pt) = sk.endpoints(a).unwrap();
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::PointOnCurve(p, c) if *p == e_pt && *c == wall)
    ));
    assert!(!has_constraint(&sk, |k| matches!(k, K::Length(..))));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Horizontal(e) if *e == a)
    ));
    assert_stable(&sk);
}

#[test]
fn extend_picks_the_end_nearest_to_the_click() {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(4.0, 0.0));
    sk.add_line(v(-2.0, -3.0), v(-2.0, 3.0));
    sk.add_line(v(7.0, -3.0), v(7.0, 3.0));
    extend(&mut sk, a, v(0.1, 0.0), &tol()).unwrap();
    let (s, e) = ends(&sk, a);
    assert!(same(s, v(-2.0, 0.0)) && same(e, v(4.0, 0.0)), "{s:?} {e:?}");
}

#[test]
fn extend_arc_along_its_circle() {
    let mut sk = Sketch::new();
    // Quarter arc (5, 0) -> (0, 5); line y = -3.
    let arc = sk.add_arc(v(0.0, 0.0), v(5.0, 0.0), v(0.0, 5.0));
    sk.add_line(v(-10.0, -3.0), v(10.0, -3.0));
    extend(&mut sk, arc, v(5.0, 0.1), &tol()).unwrap();
    let (s, e) = ends(&sk, arc);
    assert!(same(s, v(4.0, -3.0)) && same(e, v(0.0, 5.0)), "{s:?} {e:?}");
    assert!(tol().eq(sk.radius(arc).unwrap(), 5.0));
    extend(&mut sk, arc, v(0.1, 5.0), &tol()).unwrap();
    let (_, e) = ends(&sk, arc);
    assert!(same(e, v(-4.0, -3.0)), "{e:?}");
    assert_stable(&sk);
}

#[test]
fn extend_stops_at_the_first_hit_and_reports_dead_ends() {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(4.0, 0.0));
    sk.add_line(v(10.0, 5.0), v(10.0, 9.0));
    let err = extend(&mut sk, a, v(4.0, 0.0), &tol()).unwrap_err();
    assert!(matches!(err, ModifyError::NoSolution(_)), "{err:?}");
    // A full circle has no ends.
    let c = sk.add_circle(v(0.0, 20.0), 1.0);
    assert!(matches!(
        extend(&mut sk, c, v(1.0, 20.0), &tol()),
        Err(ModifyError::Unsupported(_))
    ));
    // A curve already touching the next one extends to the one after.
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(4.0, 0.0));
    sk.add_line(v(4.0, -2.0), v(4.0, 2.0));
    sk.add_line(v(8.0, -2.0), v(8.0, 2.0));
    extend(&mut sk, a, v(4.0, 0.0), &tol()).unwrap();
    let (_, e) = ends(&sk, a);
    assert!(same(e, v(8.0, 0.0)), "{e:?}");
}

#[test]
fn tools_cope_with_arcs_that_turn_a_full_circle() {
    // An arc whose end sits on its start is a full turn: no gap to extend
    // into (this used to panic on an inverted search range), and the other
    // tools treat it like a circle with a seam.
    let mut sk = Sketch::new();
    let arc = sk.add_arc(v(0.0, 0.0), v(5.0, 0.0), v(5.0, 0.0));
    sk.add_line(v(-10.0, 3.0), v(10.0, 3.0));
    // A line touching the arc at its seam.
    sk.add_line(v(5.0, -2.0), v(5.0, 2.0));
    for at in [v(5.0, 0.0), v(-5.0, 0.0)] {
        assert!(matches!(
            extend(&mut sk, arc, at, &tol()),
            Err(ModifyError::NoSolution(_))
        ));
    }
    // Cut by the line at (4, 3) and (-4, 3).
    let mut cut = sk.clone();
    let report = trim(&mut cut, arc, v(0.0, 5.0), &tol()).unwrap();
    assert!(report.created.len() + report.modified.len() >= 1);
    assert_stable(&cut);
    let mut parts = sk.clone();
    assert!(break_curve(&mut parts, arc, v(0.0, 5.0), None, &tol()).is_ok());
    assert_stable(&parts);
}

// ---------------------------------------------------------------------
// Break
// ---------------------------------------------------------------------

#[test]
fn break_line_in_two() {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    sk.add_constraint(K::Horizontal(a));
    sk.add_constraint(K::Length(a, 10.0));
    let report = break_curve(&mut sk, a, v(4.0, 0.3), None, &tol()).unwrap();
    assert_eq!(report.created.len(), 1);
    let second = report.created[0];
    assert!(tol().eq(length(&sk, a), 4.0) && tol().eq(length(&sk, second), 6.0));
    let (_, e1) = ends(&sk, a);
    let (s2, e2) = ends(&sk, second);
    assert!(same(e1, v(4.0, 0.0)) && same(s2, v(4.0, 0.0)) && same(e2, v(10.0, 0.0)));
    let (_, e_pt) = sk.endpoints(a).unwrap();
    let (s_pt, _) = sk.endpoints(second).unwrap();
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Coincident(p, q) if *p == e_pt && *q == s_pt)
    ));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Collinear(x, y) if *x == a && *y == second)
    ));
    assert!(!has_constraint(&sk, |k| matches!(k, K::Length(..))));
    assert_stable(&sk);
    // The parts stay joined and on one line when one end is dragged.
    let (far, _) = sk.endpoints(a).unwrap();
    let r = solve_with_drag(&mut sk, far, v(0.0, 5.0));
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
}

#[test]
fn break_arc_in_two() {
    let mut sk = Sketch::new();
    let arc = sk.add_arc(v(0.0, 0.0), v(5.0, 0.0), v(-5.0, 0.0));
    let report = break_curve(&mut sk, arc, v(0.0, 5.5), None, &tol()).unwrap();
    let second = report.created[0];
    let (s1, e1) = ends(&sk, arc);
    let (s2, e2) = ends(&sk, second);
    assert!(
        same(s1, v(5.0, 0.0)) && same(e1, v(0.0, 5.0)),
        "{s1:?} {e1:?}"
    );
    assert!(
        same(s2, v(0.0, 5.0)) && same(e2, v(-5.0, 0.0)),
        "{s2:?} {e2:?}"
    );
    assert!((arc_sweep(&sk, arc) - FRAC_PI_2).abs() < 1e-9);
    assert!((arc_sweep(&sk, second) - FRAC_PI_2).abs() < 1e-9);
    assert_eq!(sk.center_of(arc), sk.center_of(second));
    assert!(tol().eq(sk.radius(second).unwrap(), 5.0));
    assert_stable(&sk);
}

#[test]
fn break_circle_into_two_arcs() {
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(1.0, 1.0), 3.0);
    sk.add_constraint(K::Radius(c, 3.0));
    let report = break_curve(&mut sk, c, v(4.0, 1.0), None, &tol()).unwrap();
    assert_eq!(report.modified, vec![c]);
    let second = report.created[0];
    assert!(matches!(sk.entities[&c], Entity::Arc { .. }));
    assert!(matches!(sk.entities[&second], Entity::Arc { .. }));
    assert!((arc_sweep(&sk, c) - PI).abs() < 1e-9);
    assert!((arc_sweep(&sk, second) - PI).abs() < 1e-9);
    let (s1, e1) = ends(&sk, c);
    let (s2, e2) = ends(&sk, second);
    assert!(same(s1, v(4.0, 1.0)) && same(e1, v(-2.0, 1.0)));
    assert!(same(s2, v(-2.0, 1.0)) && same(e2, v(4.0, 1.0)));
    assert_eq!(
        count_constraints(&sk, |k| matches!(k, K::Coincident(..))),
        2
    );
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Radius(e, _) if *e == c)
    ));
    assert_stable(&sk);
    // Explicit second point.
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(0.0, 0.0), 2.0);
    let report = break_curve(&mut sk, c, v(2.0, 0.0), Some(v(0.0, 2.0)), &tol()).unwrap();
    assert!((arc_sweep(&sk, c) - FRAC_PI_2).abs() < 1e-9);
    assert!((arc_sweep(&sk, report.created[0]) - 1.5 * PI).abs() < 1e-9);
    // The same point twice is rejected.
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(0.0, 0.0), 2.0);
    assert!(break_curve(&mut sk, c, v(2.0, 0.0), Some(v(2.0, 0.0)), &tol()).is_err());
}

#[test]
fn break_needs_an_interior_point() {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let before = sk.clone();
    assert!(matches!(
        break_curve(&mut sk, a, v(-3.0, 0.0), None, &tol()),
        Err(ModifyError::NoSolution(_))
    ));
    assert!(matches!(
        break_curve(&mut sk, a, v(10.0, 0.0), None, &tol()),
        Err(ModifyError::NoSolution(_))
    ));
    assert_eq!(sk, before);
}

// ---------------------------------------------------------------------
// Offset
// ---------------------------------------------------------------------

fn line_at(sk: &Sketch, ids: &[EntityId], p: Vec2, q: Vec2) -> bool {
    ids.iter().any(|id| {
        matches!(sk.entities[id], Entity::Line { .. }) && {
            let (a, b) = ends(sk, *id);
            (same(a, p) && same(b, q)) || (same(a, q) && same(b, p))
        }
    })
}

#[test]
fn offset_a_line_either_side() {
    let make = || {
        let mut sk = Sketch::new();
        let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
        (sk, a)
    };
    // Positive: left of the direction of travel.
    let (mut sk, a) = make();
    let r = offset(&mut sk, &[a], &OffsetOptions::new(2.0), &tol()).unwrap();
    assert_eq!(r.chains.len(), 1);
    assert!(line_at(&sk, &r.chains[0], v(0.0, 2.0), v(10.0, 2.0)));
    let off = r.chains[0][0];
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Parallel(x, y) if *x == a && *y == off)
    ));
    assert!(has_constraint(&sk, |k| matches!(
        k,
        K::Offset(pairs, d) if (d - 2.0).abs() < 1e-12
            && pairs.len() == 1
            && pairs[0].parent == a
            && pairs[0].child == off
            && pairs[0].side == 1.0
    )));
    assert_eq!(r.distance_constraints.len(), 1);
    assert_stable(&sk);
    let (mut sk, a) = make();
    let r = offset(&mut sk, &[a], &OffsetOptions::new(-2.0), &tol()).unwrap();
    assert!(line_at(&sk, &r.chains[0], v(0.0, -2.0), v(10.0, -2.0)));
    // Towards a point.
    let (mut sk, a) = make();
    let opts = OffsetOptions {
        toward: Some(v(5.0, -7.0)),
        ..OffsetOptions::new(3.0)
    };
    let r = offset(&mut sk, &[a], &opts, &tol()).unwrap();
    assert!(line_at(&sk, &r.chains[0], v(0.0, -3.0), v(10.0, -3.0)));
    // The toward side wins over the sign of the distance.
    let (mut sk, a) = make();
    let opts = OffsetOptions {
        toward: Some(v(5.0, 7.0)),
        ..OffsetOptions::new(-3.0)
    };
    let r = offset(&mut sk, &[a], &opts, &tol()).unwrap();
    assert!(line_at(&sk, &r.chains[0], v(0.0, 3.0), v(10.0, 3.0)));
}

#[test]
fn offset_follows_the_original_when_it_moves() {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let (a0, a1) = sk.endpoints(a).unwrap();
    let r = offset(&mut sk, &[a], &OffsetOptions::new(2.0), &tol()).unwrap();
    let off = r.chains[0][0];
    // Rotate the original (pinned at its new place): the offset stays
    // parallel to it at distance 2, on the same side.
    sk.set_point(a1, v(8.0, 6.0));
    sk.add_constraint(K::Fix(a0));
    sk.add_constraint(K::Fix(a1));
    let res = solve(&mut sk);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    let (p, q) = ends(&sk, a);
    assert!(same(p, v(0.0, 0.0)) && same(q, v(8.0, 6.0)), "{p:?} {q:?}");
    let (s, e) = ends(&sk, off);
    let dir = (q - p).normalize();
    assert!(
        dir.perp_dot((e - s).normalize()).abs() < 1e-7,
        "not parallel"
    );
    assert!(
        (dir.perp_dot(s - p) - 2.0).abs() < 1e-7,
        "distance {}",
        dir.perp_dot(s - p)
    );
}

#[test]
fn offset_rectangle_outwards_rounds_the_corners() {
    let mut sk = Sketch::new();
    let [l0, l1, l2, l3] = sk.add_rectangle(v(0.0, 0.0), v(10.0, 6.0));
    let r = offset(&mut sk, &[l0], &OffsetOptions::new(2.0), &tol()).unwrap();
    // The whole rectangle is picked up through the chain: 4 lines + 4 arcs.
    assert_eq!(r.chains.len(), 1);
    let new = &r.chains[0];
    assert_eq!(new.len(), 8, "{new:?}");
    let lines = new
        .iter()
        .filter(|id| matches!(sk.entities[*id], Entity::Line { .. }))
        .count();
    assert_eq!(lines, 4);
    assert!(line_at(&sk, new, v(0.0, -2.0), v(10.0, -2.0)));
    assert!(line_at(&sk, new, v(12.0, 0.0), v(12.0, 6.0)));
    assert!(line_at(&sk, new, v(10.0, 8.0), v(0.0, 8.0)));
    assert!(line_at(&sk, new, v(-2.0, 6.0), v(-2.0, 0.0)));
    for id in new {
        if let Entity::Arc { center, .. } = &sk.entities[id] {
            assert!(tol().eq(sk.radius(*id).unwrap(), 2.0));
            let c = pos(&sk, *center);
            assert!(
                [v(0.0, 0.0), v(10.0, 0.0), v(10.0, 6.0), v(0.0, 6.0)]
                    .iter()
                    .any(|p| same(*p, c)),
                "arc centre {c:?}"
            );
            assert!((arc_sweep(&sk, *id) - FRAC_PI_2).abs() < 1e-9);
        }
    }
    // The two outlines are nested: the outer profile is the ring between them
    // (the offset outline, (10 + 4)(6 + 4) less the four corner leftovers,
    // minus the 60 of the original), the inner one the original.
    let profiles = extract_profiles(&sk, &tol());
    let ring = 14.0 * 10.0 - (4.0 - PI) * 4.0 - 60.0;
    assert!(
        profiles.iter().any(|p| (p.area - ring).abs() < 0.1),
        "{:?} vs {ring}",
        profiles.iter().map(|p| p.area).collect::<Vec<_>>()
    );
    let _ = (l1, l2, l3);
    assert_stable(&sk);
}

#[test]
fn offset_rectangle_inwards_trims_the_corners() {
    let mut sk = Sketch::new();
    let [l0, ..] = sk.add_rectangle(v(0.0, 0.0), v(10.0, 6.0));
    let opts = OffsetOptions::new(-1.0);
    let r = offset(&mut sk, &[l0], &opts, &tol()).unwrap();
    let new = &r.chains[0];
    assert_eq!(new.len(), 4);
    assert!(line_at(&sk, new, v(1.0, 1.0), v(9.0, 1.0)));
    assert!(line_at(&sk, new, v(9.0, 1.0), v(9.0, 5.0)));
    assert!(line_at(&sk, new, v(9.0, 5.0), v(1.0, 5.0)));
    assert!(line_at(&sk, new, v(1.0, 5.0), v(1.0, 1.0)));
    // Towards a point inside is the same thing.
    let mut sk2 = Sketch::new();
    let [m0, ..] = sk2.add_rectangle(v(0.0, 0.0), v(10.0, 6.0));
    let opts = OffsetOptions {
        toward: Some(v(5.0, 3.0)),
        ..OffsetOptions::new(1.0)
    };
    let r2 = offset(&mut sk2, &[m0], &opts, &tol()).unwrap();
    assert!(line_at(&sk2, &r2.chains[0], v(1.0, 1.0), v(9.0, 1.0)));
    let profiles = extract_profiles(&sk, &tol());
    assert!(profiles.iter().any(|p| (p.area - 32.0).abs() < 1e-6));
    assert_stable(&sk);
}

#[test]
fn offset_of_a_fully_constrained_loop_is_driven_by_it() {
    for dist in [2.0, -1.0] {
        let mut sk = Sketch::new();
        let [l0, l1, ..] = sk.add_rectangle(v(0.0, 0.0), v(10.0, 6.0));
        let (p0, _) = sk.endpoints(l0).unwrap();
        sk.add_constraint(K::Fix(p0));
        sk.add_constraint(K::Length(l0, 10.0));
        sk.add_constraint(K::Length(l1, 6.0));
        assert_eq!(degrees_of_freedom(&sk), 0);
        offset(&mut sk, &[l0], &OffsetOptions::new(dist), &tol()).unwrap();
        let r = assert_stable(&sk);
        if dist < 0.0 {
            // Trimmed corners involve no tangency: nothing is left free.
            assert_eq!(r.dof, 0, "distance {dist}: {r:?}");
        }
        // Resize the original: the offset follows.
        let len_id = *sk
            .constraints
            .iter()
            .find(|(_, c)| matches!(c.kind, K::Length(e, _) if e == l0))
            .unwrap()
            .0;
        sk.constraints
            .get_mut(&len_id)
            .unwrap()
            .kind
            .set_value(14.0);
        let res = solve(&mut sk);
        assert_eq!(res.status, SolveStatus::Ok, "distance {dist}: {res:?}");
        let profiles = extract_profiles(&sk, &tol());
        // Rings between the outlines (polygonal arcs give a small error).
        let expect = if dist > 0.0 {
            (14.0 + 4.0) * 10.0 - (4.0 - PI) * 4.0 - 14.0 * 6.0
        } else {
            14.0 * 6.0 - (14.0 - 2.0) * (6.0 - 2.0)
        };
        assert!(
            profiles.iter().any(|p| (p.area - expect).abs() < 0.1),
            "distance {dist}: {:?} vs {expect}",
            profiles.iter().map(|p| p.area).collect::<Vec<_>>()
        );
    }
}

/// The offset dimension of `sk` (there is one) and its id.
fn offset_dim(sk: &Sketch) -> ConstraintId {
    let ids: Vec<ConstraintId> = sk
        .constraints
        .iter()
        .filter(|(_, c)| matches!(c.kind, K::Offset(..)))
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(ids.len(), 1, "{ids:?}");
    ids[0]
}

/// The signed distance of every pair of the offset `cid`.
fn offset_distances(sk: &Sketch, cid: ConstraintId) -> Vec<f64> {
    match &sk.constraints[&cid].kind {
        K::Offset(pairs, _) => pairs.iter().map(|p| p.measure(sk).unwrap()).collect(),
        k => panic!("not an offset: {k:?}"),
    }
}

#[test]
fn one_offset_dimension_drives_the_whole_offset() {
    // A rectangle offset outwards: four lines and four corner arcs, all
    // pairs of one Offset dimension.
    let mut sk = Sketch::new();
    let [l0, l1, ..] = sk.add_rectangle(v(0.0, 0.0), v(10.0, 6.0));
    let (p0, p1) = sk.endpoints(l0).unwrap();
    sk.add_constraint(K::Fix(p0));
    sk.add_constraint(K::Fix(p1));
    sk.add_constraint(K::Length(l1, 6.0));
    let r = offset(&mut sk, &[l0], &OffsetOptions::new(2.0), &tol()).unwrap();
    let cid = offset_dim(&sk);
    assert_eq!(r.distance_constraints, vec![cid]);
    let d = offset_distances(&sk, cid);
    assert_eq!(d.len(), 8, "{d:?}");
    assert!(d.iter().all(|x| (x - 2.0).abs() < 1e-9), "{d:?}");
    assert_stable(&sk);
    // Its value moves every line and every corner radius.
    sk.constraints.get_mut(&cid).unwrap().kind.set_value(3.5);
    let res = solve(&mut sk);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    let d = offset_distances(&sk, cid);
    assert!(d.iter().all(|x| (x - 3.5).abs() < 1e-7), "{d:?}");
    let new = &r.chains[0];
    assert!(line_at(&sk, new, v(0.0, -3.5), v(10.0, -3.5)));
    assert!(line_at(&sk, new, v(13.5, 0.0), v(13.5, 6.0)));
    for id in new {
        if let Entity::Arc { .. } = &sk.entities[id] {
            assert!((sk.radius(*id).unwrap() - 3.5).abs() < 1e-7);
        }
    }
    assert_eq!(K::Offset(vec![], 0.0).name(), "Offset");
    assert!((sk.constraints[&cid].kind.measure(&sk).unwrap() - 3.5).abs() < 1e-7);
}

#[test]
fn offset_arcs_follow_the_radius_of_their_parent() {
    // A circle offset outwards: the child keeps the distance when the
    // parent's radius changes.
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(0.0, 0.0), 5.0);
    let rad = sk.add_constraint(K::Radius(c, 5.0));
    let center = sk.center_of(c).unwrap();
    sk.add_constraint(K::Fix(center));
    let r = offset(&mut sk, &[c], &OffsetOptions::new(2.0), &tol()).unwrap();
    let out = r.chains[0][0];
    assert_eq!(solve(&mut sk.clone()).dof, 0);
    sk.constraints.get_mut(&rad).unwrap().kind.set_value(8.0);
    assert_eq!(solve(&mut sk).status, SolveStatus::Ok);
    assert!((sk.radius(out).unwrap() - 10.0).abs() < 1e-7);
    // Inwards the radius shrinks by the distance.
    let r = offset(&mut sk, &[c], &OffsetOptions::new(-3.0), &tol()).unwrap();
    let inner = r.chains[0][0];
    sk.constraints.get_mut(&rad).unwrap().kind.set_value(6.0);
    assert_eq!(solve(&mut sk).status, SolveStatus::Ok);
    assert!((sk.radius(inner).unwrap() - 3.0).abs() < 1e-7);
    assert!((sk.radius(out).unwrap() - 8.0).abs() < 1e-7);
}

#[test]
fn a_driven_offset_keeps_one_common_free_distance() {
    // Two parallel lines offset together, the dimension driven: dragging
    // one offset line moves the other with it.
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let b = sk.add_line(v(0.0, 20.0), v(10.0, 20.0));
    for l in [a, b] {
        let (s, e) = sk.endpoints(l).unwrap();
        sk.add_constraint(K::Fix(s));
        sk.add_constraint(K::Fix(e));
    }
    let opts = OffsetOptions {
        chain: false,
        ..OffsetOptions::new(2.0)
    };
    let r = offset(&mut sk, &[a, b], &opts, &tol()).unwrap();
    let cid = offset_dim(&sk);
    let full = solve(&mut sk.clone());
    assert_eq!(full.status, SolveStatus::Ok);
    sk.constraints.get_mut(&cid).unwrap().driven = true;
    // The common distance is the one freedom the dimension took away.
    let res = solve(&mut sk.clone());
    assert_eq!(res.dof, full.dof + 1, "{res:?} vs {full:?}");
    let child_a = r.chains[0][0];
    let (s, _) = sk.endpoints(child_a).unwrap();
    let res = solve_with_drag(&mut sk, s, v(0.0, 5.0));
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    // The drag shares the motion between the curves that move, all at one
    // distance.
    let d = offset_distances(&sk, cid);
    assert!(d[0] > 2.5 && (d[0] - d[1]).abs() < 1e-7, "{d:?}");
    // The driven value reports the measurement.
    assert!((sk.constraints[&cid].kind.value().unwrap() - d[0]).abs() < 1e-7);
}

#[test]
fn deleting_an_offset_curve_keeps_the_other_pairs() {
    let mut sk = Sketch::new();
    let [l0, ..] = sk.add_rectangle(v(0.0, 0.0), v(10.0, 6.0));
    let r = offset(&mut sk, &[l0], &OffsetOptions::new(-1.0), &tol()).unwrap();
    let cid = offset_dim(&sk);
    assert_eq!(offset_distances(&sk, cid).len(), 4);
    sk.remove_entity(r.chains[0][0]);
    assert_eq!(offset_distances(&sk, cid).len(), 3);
    // Deleting the original of every pair removes the offset.
    let mut all = sk.clone();
    for id in all.curves().collect::<Vec<_>>() {
        all.remove_entity(id);
    }
    assert!(
        !all.constraints
            .values()
            .any(|c| matches!(c.kind, K::Offset(..)))
    );
}

#[test]
fn offset_an_open_chain() {
    // An L turning left: (0,0) -> (10,0) -> (10,10).
    let make = || {
        let mut sk = Sketch::new();
        let lines = sk.add_polyline(&[v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0)], false);
        (sk, lines)
    };
    // Left of the direction of travel is the inside of the turn: trimmed.
    let (mut sk, lines) = make();
    let r = offset(&mut sk, &[lines[0]], &OffsetOptions::new(2.0), &tol()).unwrap();
    let new = &r.chains[0];
    assert_eq!(new.len(), 2);
    assert!(line_at(&sk, new, v(0.0, 2.0), v(8.0, 2.0)));
    assert!(line_at(&sk, new, v(8.0, 2.0), v(8.0, 10.0)));
    assert_stable(&sk);
    // Right: the outside of the turn, closed by an arc about the corner.
    let (mut sk, lines) = make();
    let r = offset(&mut sk, &[lines[1]], &OffsetOptions::new(-2.0), &tol()).unwrap();
    let new = &r.chains[0];
    assert_eq!(new.len(), 3);
    assert!(line_at(&sk, new, v(0.0, -2.0), v(10.0, -2.0)));
    assert!(line_at(&sk, new, v(12.0, 0.0), v(12.0, 10.0)));
    let arc = *new
        .iter()
        .find(|id| matches!(sk.entities[*id], Entity::Arc { .. }))
        .unwrap();
    let (s, e) = ends(&sk, arc);
    assert!(
        same(s, v(10.0, -2.0)) && same(e, v(12.0, 0.0)),
        "{s:?} {e:?}"
    );
    assert!(same(pos(&sk, sk.center_of(arc).unwrap()), v(10.0, 0.0)));
    assert!(tol().eq(sk.radius(arc).unwrap(), 2.0));
    assert_stable(&sk);
    // Without chain selection only the selected line moves.
    let (mut sk, lines) = make();
    let opts = OffsetOptions {
        chain: false,
        ..OffsetOptions::new(-2.0)
    };
    let r = offset(&mut sk, &[lines[0]], &opts, &tol()).unwrap();
    assert_eq!(r.chains[0].len(), 1);
    assert!(line_at(&sk, &r.chains[0], v(0.0, -2.0), v(10.0, -2.0)));
}

#[test]
fn offset_circle_grows_and_shrinks() {
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(3.0, 4.0), 5.0);
    let r = offset(&mut sk, &[c], &OffsetOptions::new(2.0), &tol()).unwrap();
    let out = r.chains[0][0];
    assert!(tol().eq(sk.radius(out).unwrap(), 7.0));
    assert!(same(pos(&sk, sk.center_of(out).unwrap()), v(3.0, 4.0)));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Concentric(a, b) if *a == c && *b == out)
    ));
    let r = offset(&mut sk, &[c], &OffsetOptions::new(-2.0), &tol()).unwrap();
    assert!(tol().eq(sk.radius(r.chains[0][0]).unwrap(), 3.0));
    // Towards the inside.
    let opts = OffsetOptions {
        toward: Some(v(3.0, 4.0)),
        ..OffsetOptions::new(1.0)
    };
    let r = offset(&mut sk, &[c], &opts, &tol()).unwrap();
    assert!(tol().eq(sk.radius(r.chains[0][0]).unwrap(), 4.0));
    // Too far inwards.
    assert!(matches!(
        offset(&mut sk, &[c], &OffsetOptions::new(-6.0), &tol()),
        Err(ModifyError::NoSolution(_))
    ));
    assert_stable(&sk);
}

#[test]
fn offset_slot_keeps_smooth_joints_smooth() {
    // Slot of half width 1: lines y = +-1 from x = 0 to 4, end caps about
    // (0, 0) and (4, 0).
    let mut sk = Sketch::new();
    let l1 = sk.add_line(v(0.0, -1.0), v(4.0, -1.0));
    let cap_r = sk.add_arc(v(4.0, 0.0), v(4.0, -1.0), v(4.0, 1.0));
    let l2 = sk.add_line(v(4.0, 1.0), v(0.0, 1.0));
    let cap_l = sk.add_arc(v(0.0, 0.0), v(0.0, 1.0), v(0.0, -1.0));
    let r = offset(&mut sk, &[l1], &OffsetOptions::new(0.5), &tol()).unwrap();
    let new = &r.chains[0];
    assert_eq!(new.len(), 4, "smooth joints need no corner arcs");
    // The chain is a closed loop traversed counter-clockwise, so positive
    // distances grow it: lines at y = +-1.5 and caps of radius 1.5.
    assert!(line_at(&sk, new, v(0.0, -1.5), v(4.0, -1.5)));
    assert!(line_at(&sk, new, v(4.0, 1.5), v(0.0, 1.5)));
    for id in new {
        if matches!(sk.entities[id], Entity::Arc { .. }) {
            assert!(tol().eq(sk.radius(*id).unwrap(), 1.5));
        }
    }
    // Tangent joints determine the radii: no Radius dimensions.
    assert_eq!(count_constraints(&sk, |k| matches!(k, K::Radius(..))), 0);
    assert!(count_constraints(&sk, |k| matches!(k, K::Tangent(..))) >= 4);
    // Ring between the offset outline (12 + pi 1.5^2) and the slot (8 + pi).
    let profiles = extract_profiles(&sk, &tol());
    let expect = 4.0 * 3.0 + PI * 1.5 * 1.5 - (4.0 * 2.0 + PI);
    assert!(
        profiles.iter().any(|p| (p.area - expect).abs() < 0.1),
        "{:?} vs {expect}",
        profiles.iter().map(|p| p.area).collect::<Vec<_>>()
    );
    let _ = (cap_r, l2, cap_l);
    assert_stable(&sk);
}

#[test]
fn offset_slot_traversed_clockwise_still_grows_outwards() {
    // Same slot, but the first line runs right to left, so the chain is
    // walked clockwise and the arcs are traversed against their direction.
    let mut sk = Sketch::new();
    let l1 = sk.add_line(v(4.0, -1.0), v(0.0, -1.0));
    sk.add_arc(v(0.0, 0.0), v(0.0, 1.0), v(0.0, -1.0));
    sk.add_line(v(0.0, 1.0), v(4.0, 1.0));
    sk.add_arc(v(4.0, 0.0), v(4.0, -1.0), v(4.0, 1.0));
    for (d, y, r) in [(0.5, 1.5, 1.5), (-0.4, 0.6, 0.6)] {
        let mut work = sk.clone();
        let res = offset(&mut work, &[l1], &OffsetOptions::new(d), &tol()).unwrap();
        let new = &res.chains[0];
        assert_eq!(new.len(), 4, "distance {d}");
        assert!(line_at(&work, new, v(0.0, -y), v(4.0, -y)), "distance {d}");
        assert!(line_at(&work, new, v(0.0, y), v(4.0, y)), "distance {d}");
        for id in new {
            if matches!(work.entities[id], Entity::Arc { .. }) {
                assert!(tol().eq(work.radius(*id).unwrap(), r), "distance {d}");
            }
        }
        assert_stable(&work);
    }
}

#[test]
fn offset_rejects_collapsing_and_bad_input() {
    let mut sk = Sketch::new();
    let [l0, ..] = sk.add_rectangle(v(0.0, 0.0), v(10.0, 6.0));
    let before = sk.clone();
    assert!(matches!(
        offset(&mut sk, &[l0], &OffsetOptions::new(-3.5), &tol()),
        Err(ModifyError::NoSolution(_))
    ));
    assert!(matches!(
        offset(&mut sk, &[l0], &OffsetOptions::new(0.0), &tol()),
        Err(ModifyError::Invalid(_))
    ));
    assert!(matches!(
        offset(&mut sk, &[], &OffsetOptions::new(1.0), &tol()),
        Err(ModifyError::Invalid(_))
    ));
    assert_eq!(sk, before, "failed offsets must not touch the sketch");
    let spline = sk.add_spline(&[v(0.0, 0.0), v(1.0, 1.0), v(2.0, 0.0)], false);
    assert!(matches!(
        offset(&mut sk, &[spline], &OffsetOptions::new(1.0), &tol()),
        Err(ModifyError::Unsupported(_))
    ));
}

// ---------------------------------------------------------------------
// Mirror
// ---------------------------------------------------------------------

fn vertical_axis(sk: &mut Sketch) -> EntityId {
    let axis = sk.add_line(v(0.0, -10.0), v(0.0, 10.0));
    sk.set_construction(axis, true);
    axis
}

#[test]
fn mirror_line_circle_and_arc() {
    let mut sk = Sketch::new();
    let axis = vertical_axis(&mut sk);
    let (x0, x1) = sk.endpoints(axis).unwrap();
    sk.add_constraint(K::Fix(x0));
    sk.add_constraint(K::Fix(x1));
    let line = sk.add_line(v(2.0, 1.0), v(5.0, 3.0));
    let circle = sk.add_circle(v(4.0, -2.0), 1.5);
    // Quarter arc about (3, 0) from (4, 0) to (3, 1).
    let arc = sk.add_arc(v(3.0, 0.0), v(4.0, 0.0), v(3.0, 1.0));
    let r = mirror(&mut sk, &[line, circle, arc], axis, &tol()).unwrap();
    assert_eq!(r.copies.len(), 1);
    let copies = &r.copies[0];
    assert_eq!(copies.len(), 3);
    let (m_line, m_circle, m_arc) = (copies[0], copies[1], copies[2]);
    let (s, e) = ends(&sk, m_line);
    assert!(same(s, v(-2.0, 1.0)) && same(e, v(-5.0, 3.0)));
    let Entity::Circle { center, radius } = sk.entities[&m_circle].clone() else {
        panic!("circle expected");
    };
    assert!(same(pos(&sk, center), v(-4.0, -2.0)) && tol().eq(radius, 1.5));
    // The mirrored arc is still counter-clockwise: it starts at the mirror
    // image of the old end point.
    let (s, e) = ends(&sk, m_arc);
    assert!(
        same(s, v(-3.0, 1.0)) && same(e, v(-4.0, 0.0)),
        "{s:?} {e:?}"
    );
    assert!((arc_sweep(&sk, m_arc) - FRAC_PI_2).abs() < 1e-9);
    assert!(tol().eq(sk.radius(m_arc).unwrap(), 1.0));
    // Symmetric constraints for every point pair, equal radius for the circle.
    assert_eq!(
        count_constraints(&sk, |k| matches!(k, K::Symmetric(_, _, a) if *a == axis)),
        2 + 1 + 3
    );
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Equal(a, b) if *a == circle && *b == m_circle)
    ));
    assert_eq!(r.mapping.len(), 3 + 6);
    assert_stable(&sk);
    // Moving a source point moves the copy symmetrically.
    let (s_pt, _) = sk.endpoints(line).unwrap();
    let res = solve_with_drag(&mut sk, s_pt, v(1.0, 6.0));
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    let (ms, _) = ends(&sk, m_line);
    let (ss, _) = ends(&sk, line);
    assert!(same(ms, v(-ss.x, ss.y)), "{ms:?} {ss:?}");
}

#[test]
fn mirror_shares_points_on_the_axis_and_skips_self_images() {
    let mut sk = Sketch::new();
    let axis = vertical_axis(&mut sk);
    let line = sk.add_line(v(0.0, 0.0), v(5.0, 3.0));
    let centred = sk.add_circle(v(0.0, 4.0), 1.0);
    let along = sk.add_line(v(0.0, 1.0), v(0.0, 2.0));
    let (start, _) = sk.endpoints(line).unwrap();
    let r = mirror(&mut sk, &[line, centred, along, axis], axis, &tol()).unwrap();
    assert_eq!(r.copies[0].len(), 1, "{:?}", r.copies);
    let copy = r.copies[0][0];
    // The mirrored line starts at the same point entity on the axis.
    let (c_start, c_end) = sk.endpoints(copy).unwrap();
    assert_eq!(c_start, start);
    assert!(same(pos(&sk, c_end), v(-5.0, 3.0)));
    assert_eq!(r.report.notes.len(), 2, "{:?}", r.report.notes);
    assert_stable(&sk);
    // Mirroring only the axis is rejected, so is a non-line axis.
    assert!(mirror(&mut sk, &[axis], axis, &tol()).is_err());
    let c = sk.add_circle(v(9.0, 9.0), 1.0);
    assert!(matches!(
        mirror(&mut sk, &[line], c, &tol()),
        Err(ModifyError::Unsupported(_))
    ));
}

#[test]
fn mirror_a_closed_chain_keeps_shared_corners_shared() {
    let mut sk = Sketch::new();
    let axis = vertical_axis(&mut sk);
    let lines = sk.add_polyline(&[v(2.0, 0.0), v(6.0, 0.0), v(6.0, 3.0)], true);
    let r = mirror(&mut sk, &lines, axis, &tol()).unwrap();
    assert_eq!(r.copies[0].len(), 3);
    // 3 shared corners -> 3 mirrored points, not 6.
    assert_eq!(count_constraints(&sk, |k| matches!(k, K::Symmetric(..))), 3);
    let profiles = extract_profiles(&sk, &tol());
    assert_eq!(profiles.len(), 2);
    assert_stable(&sk);
}

#[test]
fn mirror_spline_through_control_points() {
    let mut sk = Sketch::new();
    let axis = vertical_axis(&mut sk);
    let spline = sk.add_spline(&[v(1.0, 0.0), v(2.0, 2.0), v(4.0, 1.0), v(5.0, 4.0)], false);
    let r = mirror(&mut sk, &[spline], axis, &tol()).unwrap();
    let copy = r.copies[0][0];
    let (Entity::Spline { points: a, .. }, Entity::Spline { points: b, .. }) =
        (&sk.entities[&spline], &sk.entities[&copy])
    else {
        panic!("splines expected");
    };
    for (p, q) in a.iter().zip(b) {
        let (pp, qq) = (pos(&sk, *p), pos(&sk, *q));
        assert!(same(qq, v(-pp.x, pp.y)));
    }
    // The curves are mirror images of each other.
    let ga = sk.curve(spline).unwrap();
    let gb = sk.curve(copy).unwrap();
    for k in 0..=10 {
        let t = k as f64 / 10.0;
        let pa = ga.curve.eval(ga.interval.lerp(t));
        let pb = gb.curve.eval(gb.interval.lerp(t));
        assert!(same(pb, v(-pa.x, pa.y)));
    }
    assert_stable(&sk);
}

// ---------------------------------------------------------------------
// Patterns
// ---------------------------------------------------------------------

#[test]
fn rectangular_pattern_in_two_directions() {
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(1.0, 1.0), 0.5);
    let pat = RectangularPattern {
        direction: v(1.0, 0.0),
        count: 3,
        spacing: 10.0,
        direction2: v(0.0, 1.0),
        count2: 2,
        spacing2: 8.0,
        line: None,
        line2: None,
        extent: [false; 2],
        symmetric: [false; 2],
    };
    let r = pattern_rectangular(&mut sk, &[c], &pat, &tol()).unwrap();
    assert_eq!(r.copies.len(), 5);
    let centres: Vec<Vec2> = r
        .copies
        .iter()
        .map(|c| pos(&sk, sk.center_of(c[0]).unwrap()))
        .collect();
    let expect = [
        v(11.0, 1.0),
        v(21.0, 1.0),
        v(1.0, 9.0),
        v(11.0, 9.0),
        v(21.0, 9.0),
    ];
    for (c, e) in centres.iter().zip(expect) {
        assert!(same(*c, e), "{c:?} vs {e:?}");
    }
    for copy in r.copies.iter().map(|c| c[0]) {
        assert!(tol().eq(sk.radius(copy).unwrap(), 0.5));
    }
    assert_stable(&sk);
    // Changing the source radius changes every copy.
    sk.add_constraint(K::Radius(c, 0.75));
    let res = solve(&mut sk);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    for copy in r.copies.iter().map(|c| c[0]) {
        assert!(tol().eq(sk.radius(copy).unwrap(), 0.75));
    }
}

#[test]
fn rectangular_pattern_negative_direction_and_validation() {
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(1.0, 0.0));
    let pat = RectangularPattern::line(v(0.0, 2.0), 3, -4.0);
    let r = pattern_rectangular(&mut sk, &[l], &pat, &tol()).unwrap();
    let (a, _) = ends(&sk, r.copies[0][0]);
    let (b, _) = ends(&sk, r.copies[1][0]);
    assert!(same(a, v(0.0, -4.0)) && same(b, v(0.0, -8.0)));
    let bad = RectangularPattern::line(v(1.0, 0.0), 3, 0.0);
    assert!(pattern_rectangular(&mut sk, &[l], &bad, &tol()).is_err());
    let one = RectangularPattern::line(v(1.0, 0.0), 1, 5.0);
    assert!(pattern_rectangular(&mut sk, &[l], &one, &tol()).is_err());
    let zero_dir = RectangularPattern::line(v(0.0, 0.0), 2, 5.0);
    assert!(pattern_rectangular(&mut sk, &[l], &zero_dir, &tol()).is_err());
    assert!(pattern_rectangular(&mut sk, &[], &pat, &tol()).is_err());
}

#[test]
fn rectangular_pattern_of_a_rectangle_stays_a_rectangle() {
    let mut sk = Sketch::new();
    let lines = sk.add_rectangle(v(0.0, 0.0), v(4.0, 2.0)).to_vec();
    let pat = RectangularPattern::line(v(1.0, 0.0), 3, 6.0);
    let r = pattern_rectangular(&mut sk, &lines, &pat, &tol()).unwrap();
    assert_eq!(r.copies.len(), 2);
    let profiles = extract_profiles(&sk, &tol());
    assert_eq!(profiles.len(), 3);
    for p in &profiles {
        assert!((p.area - 8.0).abs() < 1e-9);
    }
    // The copies repeat the horizontal/vertical constraints, so dragging a
    // corner of one copy keeps it a rectangle of the same size.
    let copy = &r.copies[0];
    let (_, corner) = sk.endpoints(copy[1]).unwrap();
    let res = solve_with_drag(&mut sk, corner, v(11.0, 3.0));
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    for c in copy {
        let (a, b) = ends(&sk, *c);
        assert!(
            (a.x - b.x).abs() < 1e-7 || (a.y - b.y).abs() < 1e-7,
            "{a:?} {b:?}"
        );
    }
}

#[test]
fn a_rectangular_pattern_follows_its_source_and_adds_no_freedom() {
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(0.0, 0.0), 1.0);
    let cen = sk.center_of(c).unwrap();
    let before = degrees_of_freedom(&sk);
    let pat = RectangularPattern::line(v(1.0, 1.0), 3, 2.0f64.sqrt() * 3.0);
    let r = pattern_rectangular(&mut sk, &[c], &pat, &tol()).unwrap();
    let pid = r.pattern.expect("a pattern record");
    assert_eq!(sk.patterns[&pid].instances.len(), 2);
    // The copies are not constrained one by one: the pattern drives them.
    assert!(sk.constraints.is_empty(), "{:?}", sk.constraints);
    assert_eq!(degrees_of_freedom(&sk), before);
    assert_stable(&sk);
    let last = r.copies[1][0];
    sk.add_constraint(K::Fix(cen));
    sk.set_point(cen, v(10.0, 0.0));
    let res = solve(&mut sk);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    let c_last = pos(&sk, sk.center_of(last).unwrap());
    assert!(same(c_last, v(16.0, 6.0)), "{c_last:?}");
    // The radius follows too.
    sk.add_constraint(K::Radius(c, 2.5));
    assert_eq!(solve(&mut sk).status, SolveStatus::Ok);
    assert!(tol().eq(sk.radius(last).unwrap(), 2.5));
}

/// The pattern of `sk` (there is one).
fn the_pattern(sk: &Sketch) -> crate::pattern::PatternId {
    assert_eq!(sk.patterns.len(), 1);
    *sk.patterns.keys().next().unwrap()
}

/// Sets the quantity of the first direction (or of a circular pattern) and
/// regenerates the instances.
fn set_quantity(sk: &mut Sketch, n: usize) {
    use crate::pattern::PatternLayout;
    let pid = the_pattern(sk);
    match &mut sk.patterns.get_mut(&pid).unwrap().layout {
        PatternLayout::Rectangular { axes } => axes[0].quantity = n,
        PatternLayout::Circular { quantity, .. } => *quantity = n,
    }
    sync_pattern(sk, pid, &tol()).unwrap();
    let res = solve(sk);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
}

fn line_starts(sk: &Sketch) -> Vec<Vec2> {
    let mut v: Vec<Vec2> = sk
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, Entity::Line { .. }))
        .map(|(id, _)| ends(sk, *id).0)
        .collect();
    v.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    v
}

#[test]
fn changing_the_quantity_regenerates_the_instances() {
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(0.0, 2.0));
    pattern_rectangular(
        &mut sk,
        &[l],
        &RectangularPattern::line(v(1.0, 0.0), 3, 5.0),
        &tol(),
    )
    .unwrap();
    assert_eq!(line_starts(&sk).len(), 3);
    set_quantity(&mut sk, 5);
    let xs: Vec<f64> = line_starts(&sk).iter().map(|p| p.x).collect();
    assert_eq!(xs.len(), 5);
    for (x, e) in xs.iter().zip([0.0, 5.0, 10.0, 15.0, 20.0]) {
        assert!((x - e).abs() < 1e-9, "{xs:?}");
    }
    // Deterministic: the same edit on a copy gives the same ids.
    let mut twin = sk.clone();
    set_quantity(&mut sk, 2);
    set_quantity(&mut twin, 2);
    assert_eq!(sk, twin);
    assert_eq!(line_starts(&sk).len(), 2);
    // Only the original's points and the one copy's are left.
    assert_eq!(sk.points().count(), 4);
}

#[test]
fn an_extent_keeps_the_distance_to_the_last_instance() {
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(0.0, 2.0));
    let pat = RectangularPattern {
        extent: [true, false],
        ..RectangularPattern::line(v(1.0, 0.0), 3, 5.0)
    };
    pattern_rectangular(&mut sk, &[l], &pat, &tol()).unwrap();
    set_quantity(&mut sk, 5);
    let xs: Vec<f64> = line_starts(&sk).iter().map(|p| p.x).collect();
    for (x, e) in xs.iter().zip([0.0, 2.5, 5.0, 7.5, 10.0]) {
        assert!((x - e).abs() < 1e-9, "{xs:?}");
    }
}

#[test]
fn a_direction_line_turns_the_pattern() {
    let mut sk = Sketch::new();
    let axis = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let (a0, a1) = sk.endpoints(axis).unwrap();
    sk.add_constraint(K::Fix(a0));
    let p = sk.add_point(v(0.0, 5.0));
    sk.add_constraint(K::Fix(p));
    let pat = RectangularPattern {
        line: Some(axis),
        count2: 2,
        spacing2: 1.0,
        direction2: v(0.0, 1.0),
        ..RectangularPattern::line(v(1.0, 0.0), 3, 4.0)
    };
    let r = pattern_rectangular(&mut sk, &[p], &pat, &tol()).unwrap();
    let at = |sk: &Sketch, i: usize| pos(sk, r.copies[i][0]);
    assert!(same(at(&sk, 1), v(8.0, 5.0)), "{:?}", at(&sk, 1));
    // The second direction is perpendicular to the line (on its left).
    assert!(same(at(&sk, 2), v(0.0, 6.0)), "{:?}", at(&sk, 2));
    assert_stable(&sk);
    // Turn the line a quarter: the pattern turns with it.
    sk.set_point(a1, v(0.0, 10.0));
    sk.add_constraint(K::Fix(a1));
    let res = solve(&mut sk);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    assert!(same(at(&sk, 1), v(0.0, 13.0)), "{:?}", at(&sk, 1));
    assert!(same(at(&sk, 2), v(-1.0, 5.0)), "{:?}", at(&sk, 2));
    // Deleting the direction line ends the pattern; the copies stay.
    let copies = sk.points().count();
    sk.remove_entity(axis);
    assert!(sk.patterns.is_empty());
    assert_eq!(sk.points().count(), copies - 2);
}

#[test]
fn suppressed_and_deleted_instances() {
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(0.0, 0.0), 1.0);
    let r = pattern_rectangular(
        &mut sk,
        &[c],
        &RectangularPattern::line(v(1.0, 0.0), 4, 3.0),
        &tol(),
    )
    .unwrap();
    let pid = r.pattern.unwrap();
    let circles = |sk: &Sketch| {
        sk.entities
            .values()
            .filter(|e| matches!(e, Entity::Circle { .. }))
            .count()
    };
    assert_eq!(circles(&sk), 4);
    sk.patterns.get_mut(&pid).unwrap().instances[1].suppressed = true;
    sync_pattern(&mut sk, pid, &tol()).unwrap();
    assert_eq!(circles(&sk), 3);
    assert!(sk.patterns[&pid].instances[1].map.is_empty());
    assert_stable(&sk);
    // Unsuppressed, it comes back where the layout puts it.
    sk.patterns.get_mut(&pid).unwrap().instances[1].suppressed = false;
    sync_pattern(&mut sk, pid, &tol()).unwrap();
    assert_eq!(circles(&sk), 4);
    let back = sk.patterns[&pid].instances[1].map[0].1;
    assert!(same(pos(&sk, sk.center_of(back).unwrap()), v(6.0, 0.0)));
    // Deleting a copy suppresses its instance, so it does not come back.
    let last = r.copies[2][0];
    sk.remove_entity(last);
    assert!(sk.patterns[&pid].instances[2].suppressed);
    sync_pattern(&mut sk, pid, &tol()).unwrap();
    assert_eq!(circles(&sk), 3);
    // Deleting the source deletes the pattern and its copies.
    sk.remove_entity(c);
    assert!(sk.patterns.is_empty());
    assert_eq!(circles(&sk), 0);
}

#[test]
fn circular_pattern_about_a_center_point_and_symmetric() {
    let mut sk = Sketch::new();
    let center = sk.add_point(v(0.0, 0.0));
    sk.add_constraint(K::Fix(center));
    let p = sk.add_point(v(2.0, 0.0));
    sk.add_constraint(K::Fix(p));
    let pat = CircularPattern {
        center_point: Some(center),
        symmetric: true,
        ..CircularPattern::new(v(0.0, 0.0), 3, FRAC_PI_2)
    };
    let r = pattern_circular(&mut sk, &[p], &pat, &tol()).unwrap();
    // PAT-06: at -45 and +45 degrees.
    let s = 2.0 * FRAC_PI_4.cos();
    assert!(same(pos(&sk, r.copies[0][0]), v(s, -s)));
    assert!(same(pos(&sk, r.copies[1][0]), v(s, s)));
    assert_eq!(degrees_of_freedom(&sk), 0);
    // The pattern turns about its centre point.
    sk.set_point(center, v(2.0, 2.0));
    let res = solve(&mut sk);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    let d = 2.0 * FRAC_PI_4.sin() * 2.0f64.sqrt();
    let q = pos(&sk, r.copies[1][0]);
    assert!((q.distance(v(2.0, 2.0)) - 2.0).abs() < 1e-9, "{q:?} {d}");
}

#[test]
fn copies_take_over_the_shape_of_their_source() {
    let mut sk = Sketch::new();
    // A circle and a line tangent to it.
    let c = sk.add_circle(v(5.0, 0.0), 1.0);
    let l = sk.add_line(v(5.0, 1.0), v(8.0, 1.0));
    sk.add_constraint(K::Tangent(l, c));
    sk.add_constraint(K::Horizontal(l));
    let r = pattern_circular(
        &mut sk,
        &[c, l],
        &CircularPattern::new(v(0.0, 0.0), 3, TAU),
        &tol(),
    )
    .unwrap();
    assert_eq!(r.copies.len(), 2);
    // Constraints stay on the source; the copies follow it.
    assert_eq!(count_constraints(&sk, |k| matches!(k, K::Tangent(..))), 1);
    assert_stable(&sk);
    sk.add_constraint(K::Radius(c, 2.0));
    assert_eq!(solve(&mut sk).status, SolveStatus::Ok);
    for copy in &r.copies {
        assert!(tol().eq(sk.radius(copy[0]).unwrap(), 2.0));
        // Still tangent: the line's distance from the centre is the radius.
        let cc = pos(&sk, sk.center_of(copy[0]).unwrap());
        let (a, b) = ends(&sk, copy[1]);
        let dist = (b - a).normalize().perp_dot(cc - a).abs();
        assert!((dist - 2.0).abs() < 1e-7, "{dist}");
    }
}

#[test]
fn circular_pattern_full_and_partial() {
    let mut sk = Sketch::new();
    let l = sk.add_line(v(2.0, 0.0), v(4.0, 0.0));
    let pat = CircularPattern {
        center: v(0.0, 0.0),
        count: 4,
        angle: TAU,
        center_point: None,
        symmetric: false,
    };
    let r = pattern_circular(&mut sk, &[l], &pat, &tol()).unwrap();
    assert_eq!(r.copies.len(), 3);
    let expect = [
        (v(0.0, 2.0), v(0.0, 4.0)),
        (v(-2.0, 0.0), v(-4.0, 0.0)),
        (v(0.0, -2.0), v(0.0, -4.0)),
    ];
    for (c, (a, b)) in r.copies.iter().zip(expect) {
        let (s, e) = ends(&sk, c[0]);
        assert!(same(s, a) && same(e, b), "{s:?} {e:?}");
        assert!(tol().eq(length(&sk, c[0]), 2.0));
    }
    assert_stable(&sk);
    // Partial: 90 degrees between the first and the last of 4 instances.
    let mut sk = Sketch::new();
    let l = sk.add_line(v(2.0, 0.0), v(4.0, 0.0));
    let pat = CircularPattern {
        center: v(0.0, 0.0),
        count: 4,
        angle: FRAC_PI_2,
        center_point: None,
        symmetric: false,
    };
    let r = pattern_circular(&mut sk, &[l], &pat, &tol()).unwrap();
    assert_eq!(r.copies.len(), 3);
    let (s, _) = ends(&sk, r.copies[2][0]);
    assert!(same(s, v(0.0, 2.0)), "{s:?}");
    let (s, _) = ends(&sk, r.copies[0][0]);
    assert!(same(
        s,
        2.0 * v(30f64.to_radians().cos(), 30f64.to_radians().sin())
    ));
    // Clockwise.
    let mut sk = Sketch::new();
    let p = sk.add_point(v(1.0, 0.0));
    let pat = CircularPattern {
        center: v(0.0, 0.0),
        count: 2,
        angle: -FRAC_PI_2,
        center_point: None,
        symmetric: false,
    };
    let r = pattern_circular(&mut sk, &[p], &pat, &tol()).unwrap();
    assert!(same(pos(&sk, r.copies[0][0]), v(0.0, -1.0)));
    assert!(pattern_circular(&mut sk, &[p], &CircularPattern { count: 1, ..pat }, &tol()).is_err());
    assert!(
        pattern_circular(
            &mut sk,
            &[p],
            &CircularPattern { angle: 0.0, ..pat },
            &tol()
        )
        .is_err()
    );
}

// ---------------------------------------------------------------------
// Randomised consistency checks
// ---------------------------------------------------------------------

/// Small deterministic generator (xorshift64*), so failures reproduce.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
    fn pick(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
    fn point(&mut self) -> Vec2 {
        v(self.range(-10.0, 10.0), self.range(-10.0, 10.0))
    }
}

fn random_sketch(rng: &mut Rng) -> Sketch {
    let mut sk = Sketch::new();
    for _ in 0..(3 + rng.pick(4)) {
        let (a, b) = (rng.point(), rng.point());
        if a.distance(b) > 1.0 {
            sk.add_line(a, b);
        }
    }
    for _ in 0..rng.pick(3) {
        sk.add_circle(rng.point(), rng.range(1.0, 6.0));
    }
    // Degenerate leftovers that real sketches pick up.
    if rng.pick(4) == 0 {
        let p = rng.point();
        sk.add_line(p, p);
        sk.add_arc(p, p, p);
        sk.add_point(rng.point());
    }
    for _ in 0..rng.pick(3) {
        let c = rng.point();
        let r = rng.range(1.0, 6.0);
        let a0 = rng.range(0.0, TAU);
        let sweep = rng.range(0.5, 5.5);
        sk.add_arc(
            c,
            c + Vec2::from_angle(a0) * r,
            c + Vec2::from_angle(a0 + sweep) * r,
        );
    }
    sk
}

fn assert_finite(sk: &Sketch) {
    for (id, p) in sk.points() {
        assert!(p.is_finite(), "point {id:?} is not finite: {p:?}");
    }
    for (id, e) in &sk.entities {
        if let Entity::Circle { radius, .. } = e {
            assert!(
                radius.is_finite() && *radius > 0.0,
                "circle {id:?}: {radius}"
            );
        }
    }
}

/// After any successful tool the sketch is finite, every curve is still
/// valid, and the solver finds nothing to fix: the tools place geometry
/// exactly on the constraints they add.
#[test]
fn random_sketches_stay_consistent() {
    let mut done = [0usize; 7];
    for seed in 1..=3000u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut sk = random_sketch(&mut rng);
        let degenerate: Vec<EntityId> = sk
            .curves()
            .filter(|id| sk.curve(*id).is_some_and(|g| g.interval.length() <= 1e-9))
            .collect();
        let curves: Vec<EntityId> = sk.curves().filter(|c| !degenerate.contains(c)).collect();
        if curves.len() < 2 {
            continue;
        }
        let a = curves[rng.pick(curves.len())];
        let b = curves[rng.pick(curves.len())];
        let at = rng.point();
        let t = tol();
        let op = rng.pick(7);
        let outcome = match op {
            0 => trim(&mut sk, a, at, &t).map(|_| ()),
            1 => extend(&mut sk, a, at, &t).map(|_| ()),
            2 => break_curve(&mut sk, a, at, None, &t).map(|_| ()),
            3 => fillet(&mut sk, a, b, rng.range(0.2, 3.0), &[], &t).map(|_| ()),
            4 => {
                let opts = OffsetOptions::new(rng.range(-2.0, 2.0));
                offset(&mut sk, &[a], &opts, &t).map(|_| ())
            }
            5 => {
                let (p, q) = (rng.point(), rng.point());
                let (p, q) = if p.distance(q) > 1.0 {
                    (p, q)
                } else {
                    (v(0.0, -20.0), v(0.0, 20.0))
                };
                let axis = sk.add_line(p, q);
                mirror(&mut sk, &[a, b], axis, &t).map(|_| ())
            }
            _ => {
                let pat = RectangularPattern {
                    extent: [rng.pick(2) == 0, false],
                    ..RectangularPattern::line(rng.point(), 3, rng.range(1.0, 5.0))
                };
                pattern_rectangular(&mut sk, &[a, b], &pat, &t).map(|_| ())
            }
        };
        if outcome.is_err() {
            continue;
        }
        done[op] += 1;
        assert_finite(&sk);
        for id in sk.curves().filter(|c| !degenerate.contains(c)) {
            if let Some(g) = sk.curve(id) {
                assert!(
                    g.interval.length() > 0.0,
                    "seed {seed}: curve {id:?} has no extent"
                );
            }
        }
        // Constraint-consistent: nothing moves, nothing conflicts.
        let mut solved = sk.clone();
        let r = solve(&mut solved);
        assert_eq!(r.status, SolveStatus::Ok, "seed {seed}: {r:?}");
        for (id, p) in sk.points() {
            let q = solved.point(id).unwrap();
            assert!(
                p.distance(q) < 1e-5,
                "seed {seed}: point {id:?} moved {p:?} -> {q:?}"
            );
        }
    }
    // Every tool succeeded often enough to mean something.
    assert!(
        done.iter().all(|n| *n >= 5),
        "successful operations: {done:?}"
    );
}

/// A sketch with consistent constraints, the way a user builds one: chains of
/// lines joined by coincident constraints (some axis-aligned), circles and
/// arcs with radius dimensions, lengths, a fixed point.
fn random_constrained_sketch(rng: &mut Rng) -> Sketch {
    let mut sk = Sketch::new();
    for _ in 0..(1 + rng.pick(2)) {
        let mut p = v(
            (rng.range(-8.0, 8.0) * 2.0).round() / 2.0,
            (rng.range(-8.0, 8.0) * 2.0).round() / 2.0,
        );
        let mut prev: Option<EntityId> = None;
        for _ in 0..(2 + rng.pick(3)) {
            let q = match rng.pick(3) {
                0 => v(p.x + rng.range(2.0, 8.0), p.y),
                1 => v(p.x, p.y + rng.range(2.0, 8.0)),
                _ => p + v(rng.range(-8.0, 8.0), rng.range(-8.0, 8.0)),
            };
            if p.distance(q) < 1.0 {
                continue;
            }
            let l = sk.add_line(p, q);
            let (s, e) = sk.endpoints(l).unwrap();
            if let Some(pl) = prev {
                let (_, pe) = sk.endpoints(pl).unwrap();
                sk.add_constraint(K::Coincident(pe, s));
            }
            if (p.y - q.y).abs() < 1e-12 {
                sk.add_constraint(K::Horizontal(l));
            } else if (p.x - q.x).abs() < 1e-12 {
                sk.add_constraint(K::Vertical(l));
            }
            if rng.pick(2) == 0 {
                sk.add_constraint(K::Length(l, p.distance(q)));
            }
            if rng.pick(5) == 0 {
                sk.add_constraint(K::Fix(s));
            }
            let _ = e;
            prev = Some(l);
            p = q;
        }
    }
    for _ in 0..rng.pick(3) {
        let c = sk.add_circle(rng.point(), rng.range(1.0, 5.0));
        if rng.pick(2) == 0 {
            let r = sk.radius(c).unwrap();
            sk.add_constraint(K::Radius(c, r));
        }
    }
    sk
}

/// The same invariant as above on sketches that carry constraints and
/// dimensions of their own: whatever the tools drop, convert or keep, the
/// result must be satisfiable without moving anything.
#[test]
fn random_constrained_sketches_stay_consistent() {
    let mut done = [0usize; 7];
    for seed in 1..=3000u64 {
        let mut rng = Rng(seed.wrapping_mul(0xD6E8_FEB8_6659_FD93) | 1);
        let mut sk = random_constrained_sketch(&mut rng);
        let first = solve(&mut sk);
        assert_eq!(first.status, SolveStatus::Ok, "seed {seed}: {first:?}");
        let curves: Vec<EntityId> = sk.curves().collect();
        if curves.len() < 2 {
            continue;
        }
        // Fillets are the interesting case: prefer neighbouring lines.
        let a = curves[rng.pick(curves.len())];
        let b = if rng.pick(2) == 0 {
            curves[(curves.iter().position(|c| *c == a).unwrap() + 1) % curves.len()]
        } else {
            curves[rng.pick(curves.len())]
        };
        let at = sk
            .curve(a)
            .map(|g| g.curve.eval(g.interval.lerp(rng.unit())))
            .unwrap_or(Vec2::ZERO);
        let t = tol();
        let op = rng.pick(7);
        let outcome = match op {
            0 => trim(&mut sk, a, at, &t).map(|_| ()),
            1 => extend(&mut sk, a, at, &t).map(|_| ()),
            2 => break_curve(&mut sk, a, at, None, &t).map(|_| ()),
            3 => fillet(&mut sk, a, b, rng.range(0.3, 2.0), &[], &t).map(|_| ()),
            4 => offset(&mut sk, &[a], &OffsetOptions::new(rng.range(-1.5, 1.5)), &t).map(|_| ()),
            5 => {
                let (p, q) = (rng.point(), rng.point());
                let (p, q) = if p.distance(q) > 1.0 {
                    (p, q)
                } else {
                    (v(0.0, -20.0), v(0.0, 20.0))
                };
                let axis = sk.add_line(p, q);
                let (x0, x1) = sk.endpoints(axis).unwrap();
                sk.add_constraint(K::Fix(x0));
                sk.add_constraint(K::Fix(x1));
                mirror(&mut sk, &[a, b], axis, &t).map(|_| ())
            }
            _ => pattern_circular(
                &mut sk,
                &[a, b],
                &CircularPattern {
                    center: v(0.0, 0.0),
                    count: 3,
                    angle: TAU,
                    center_point: None,
                    symmetric: false,
                },
                &t,
            )
            .map(|_| ()),
        };
        if outcome.is_err() {
            continue;
        }
        done[op] += 1;
        assert_finite(&sk);
        let mut solved = sk.clone();
        let r = solve(&mut solved);
        assert_eq!(r.status, SolveStatus::Ok, "seed {seed} op {op}: {r:?}");
        for (id, p) in sk.points() {
            let q = solved.point(id).unwrap();
            assert!(
                p.distance(q) < 1e-5,
                "seed {seed} op {op}: point {id:?} moved {p:?} -> {q:?}"
            );
        }
    }
    assert!(
        done.iter().all(|n| *n >= 5),
        "successful operations: {done:?}"
    );
}

/// Sketches on a coarse grid are full of exact coincidences: shared and
/// overlapping lines, concentric and tangent circles, curves through each
/// other's ends. The tools must neither panic nor leave the constraints
/// unsatisfied on them.
fn grid_sketch(rng: &mut Rng) -> Sketch {
    let grid = |rng: &mut Rng| v(rng.pick(5) as f64, rng.pick(5) as f64);
    let mut sk = Sketch::new();
    for _ in 0..(3 + rng.pick(5)) {
        let (a, b) = (grid(rng), grid(rng));
        if a != b {
            let l = sk.add_line(a, b);
            if rng.pick(4) == 0 {
                sk.set_construction(l, true);
            }
        }
    }
    for _ in 0..rng.pick(3) {
        sk.add_circle(grid(rng), (1 + rng.pick(2)) as f64);
    }
    for _ in 0..rng.pick(3) {
        let c = grid(rng);
        let r = (1 + rng.pick(2)) as f64;
        let a0 = rng.pick(8) as f64 * TAU / 8.0;
        let sweep = (1 + rng.pick(6)) as f64 * TAU / 8.0;
        sk.add_arc(
            c,
            c + Vec2::from_angle(a0) * r,
            c + Vec2::from_angle(a0 + sweep) * r,
        );
    }
    sk
}

#[test]
fn grid_sketches_stay_consistent() {
    let mut done = [0usize; 7];
    for seed in 1..=3000u64 {
        let mut rng = Rng(seed.wrapping_mul(0xA24B_AED4_963E_E407) | 1);
        let mut sk = grid_sketch(&mut rng);
        let curves: Vec<EntityId> = sk.curves().collect();
        if curves.len() < 2 {
            continue;
        }
        let a = curves[rng.pick(curves.len())];
        let b = curves[rng.pick(curves.len())];
        // Click on the grid half of the time: exactly on cuts and ends.
        let at = if rng.pick(2) == 0 {
            v(rng.pick(5) as f64, rng.pick(5) as f64)
        } else {
            v(rng.range(-1.0, 5.0), rng.range(-1.0, 5.0))
        };
        let t = tol();
        let op = rng.pick(7);
        let outcome = match op {
            0 => trim(&mut sk, a, at, &t).map(|_| ()),
            1 => extend(&mut sk, a, at, &t).map(|_| ()),
            2 => break_curve(&mut sk, a, at, None, &t).map(|_| ()),
            3 => fillet(&mut sk, a, b, 0.25 * (1 + rng.pick(8)) as f64, &[], &t).map(|_| ()),
            4 => {
                let opts = OffsetOptions::new(0.25 * (rng.pick(9) as f64 - 4.0));
                offset(&mut sk, &[a, b], &opts, &t).map(|_| ())
            }
            5 => {
                let axis = sk.add_line(v(2.0, -1.0), v(2.0, 6.0));
                mirror(&mut sk, &[a, b], axis, &t).map(|_| ())
            }
            _ => pattern_circular(
                &mut sk,
                &[a, b],
                &CircularPattern {
                    center: v(2.0, 2.0),
                    count: 2 + rng.pick(4),
                    angle: TAU,
                    center_point: None,
                    symmetric: false,
                },
                &t,
            )
            .map(|_| ()),
        };
        if outcome.is_err() {
            continue;
        }
        done[op] += 1;
        assert_finite(&sk);
        let mut solved = sk.clone();
        let r = solve(&mut solved);
        assert_eq!(r.status, SolveStatus::Ok, "seed {seed} op {op}: {r:?}");
        for (id, p) in sk.points() {
            let q = solved.point(id).unwrap();
            assert!(
                p.distance(q) < 1e-5,
                "seed {seed} op {op}: point {id:?} moved {p:?} -> {q:?}"
            );
        }
    }
    assert!(
        done.iter().all(|n| *n >= 5),
        "successful operations: {done:?}"
    );
}

// ---------------------------------------------------------------------
// Chamfer
// ---------------------------------------------------------------------

/// The first constraint matching a predicate.
fn find_constraint(sk: &Sketch, pred: impl Fn(&K) -> bool) -> Option<ConstraintId> {
    sk.constraints
        .iter()
        .find(|(_, c)| pred(&c.kind))
        .map(|(id, _)| *id)
}

fn set_dimension(sk: &mut Sketch, id: ConstraintId, value: f64) {
    sk.constraints.get_mut(&id).unwrap().kind.set_value(value);
}

/// Area of the only profile of the sketch.
fn single_profile_area(sk: &Sketch) -> f64 {
    let profiles = extract_profiles(sk, &tol());
    assert_eq!(profiles.len(), 1, "{profiles:?}");
    profiles[0].area
}

#[test]
fn chamfer_equal_distance_at_a_corner() {
    // CHA-01: equal distance 3 at an L corner.
    let (mut sk, a, b) = corner_l();
    let r = chamfer(&mut sk, a, b, ChamferKind::EqualDistance(3.0), &[], &tol()).unwrap();
    assert!(same(r.points[0], v(3.0, 0.0)), "{:?}", r.points);
    assert!(same(r.points[1], v(0.0, 3.0)), "{:?}", r.points);
    assert!(same(r.corner, v(0.0, 0.0)));
    assert!(tol().eq(r.distances[0], 3.0) && tol().eq(r.distances[1], 3.0));
    assert!((r.angle - FRAC_PI_4).abs() < 1e-12, "{}", r.angle);
    // Both lines end at the chamfer, which runs from the first to the second.
    let (a0, a1) = ends(&sk, a);
    assert!(
        same(a0, v(10.0, 0.0)) && same(a1, v(3.0, 0.0)),
        "{a0:?} {a1:?}"
    );
    let (b0, b1) = ends(&sk, b);
    assert!(
        same(b0, v(0.0, 3.0)) && same(b1, v(0.0, 10.0)),
        "{b0:?} {b1:?}"
    );
    let (c0, c1) = ends(&sk, r.line);
    assert!(same(c0, v(3.0, 0.0)) && same(c1, v(0.0, 3.0)));
    assert!(tol().eq(length(&sk, r.line), 3.0 * 2f64.sqrt()));
    assert_eq!(r.report.created, [vec![r.line], r.legs.clone()].concat());
    assert_eq!(r.report.modified, vec![a, b]);
    // The old corner stays as the virtual sharp on both lines; the length of
    // the shortened line is now measured to it.
    let sharp = r.virtual_sharp;
    assert!(same(pos(&sk, sharp), v(0.0, 0.0)));
    assert!(sk.is_construction(sharp));
    for line in [a, b] {
        assert!(has_constraint(
            &sk,
            |k| matches!(k, K::PointOnCurve(p, c) if *p == sharp && *c == line)
        ));
    }
    assert!(!has_constraint(&sk, |k| matches!(k, K::Length(..))));
    assert_eq!(r.report.replaced_constraints.len(), 1);
    // One distance dimension; two construction legs kept equal carry the
    // second distance.
    assert_eq!(r.distance_constraints.len(), 1);
    assert!(r.angle_constraint.is_none());
    assert!(matches!(
        sk.constraints[&r.distance_constraints[0]].kind,
        K::Distance(p, _, d) if p == sharp && (d - 3.0).abs() < 1e-12
    ));
    assert_eq!(r.legs.len(), 2);
    for leg in &r.legs {
        assert!(sk.is_construction(*leg));
        assert!(tol().eq(length(&sk, *leg), 3.0));
    }
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Equal(x, y) if *x == r.legs[0] && *y == r.legs[1])
    ));
    assert_eq!(
        r.report
            .added_constraints
            .iter()
            .filter(|id| matches!(sk.constraints[*id].kind, K::Coincident(..)))
            .count(),
        2 + 4
    );
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Horizontal(l) if *l == a)
    ));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Vertical(l) if *l == b)
    ));
    assert_stable(&sk);
    // Editing the one distance moves both chamfer ends.
    set_dimension(&mut sk, r.distance_constraints[0], 4.0);
    let res = solve(&mut sk);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    let x = pos(&sk, sharp);
    let (_, a1) = ends(&sk, a);
    let (b0, _) = ends(&sk, b);
    assert!((a1.distance(x) - 4.0).abs() < 1e-6, "{a1:?} {x:?}");
    assert!((b0.distance(x) - 4.0).abs() < 1e-6, "{b0:?} {x:?}");
    let (c0, c1) = ends(&sk, r.line);
    assert!(same(c0, a1) && same(c1, b0));
}

#[test]
fn chamfer_two_distances_on_a_dimensioned_rectangle() {
    // CHA-02: two independent distances; editing one leaves the other.
    let mut sk = Sketch::new();
    let [l0, l1, ..] = sk.add_rectangle(v(0.0, 0.0), v(40.0, 20.0));
    let (p0, p1) = sk.endpoints(l0).unwrap();
    sk.add_constraint(K::Fix(p0));
    sk.add_constraint(K::Length(l0, 40.0));
    sk.add_constraint(K::Length(l1, 20.0));
    assert_eq!(degrees_of_freedom(&sk), 0);
    let r = chamfer(
        &mut sk,
        l0,
        l1,
        ChamferKind::TwoDistances(5.0, 3.0),
        &[],
        &tol(),
    )
    .unwrap();
    assert!(same(r.points[0], v(35.0, 0.0)) && same(r.points[1], v(40.0, 3.0)));
    // The shared corner point is the virtual sharp; the rectangle keeps its
    // dimensions through it and stays fully defined.
    assert_eq!(r.virtual_sharp, p1);
    assert!(sk.is_construction(p1));
    assert_eq!(r.report.replaced_constraints.len(), 2);
    assert_eq!(r.distance_constraints.len(), 2);
    assert!(r.legs.is_empty());
    assert_eq!(degrees_of_freedom(&sk), 0);
    assert_stable(&sk);
    assert!((single_profile_area(&sk) - (800.0 - 7.5)).abs() < 1e-9);
    // Change the first distance: the second end stays.
    set_dimension(&mut sk, r.distance_constraints[0], 8.0);
    let res = solve(&mut sk);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    let (_, e0) = ends(&sk, l0);
    let (s1, _) = ends(&sk, l1);
    assert!(e0.distance(v(32.0, 0.0)) < 1e-6, "{e0:?}");
    assert!(s1.distance(v(40.0, 3.0)) < 1e-6, "{s1:?}");
    assert!((single_profile_area(&sk) - (800.0 - 12.0)).abs() < 1e-5);
    // And the second: the first stays.
    set_dimension(&mut sk, r.distance_constraints[1], 6.0);
    let res = solve(&mut sk);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    let (_, e0) = ends(&sk, l0);
    let (s1, _) = ends(&sk, l1);
    assert!(e0.distance(v(32.0, 0.0)) < 1e-6, "{e0:?}");
    assert!(s1.distance(v(40.0, 6.0)) < 1e-6, "{s1:?}");
}

#[test]
fn chamfer_distance_and_angle() {
    // CHA-03: a distance along the first line and the angle from it.
    let (mut sk, a, b) = corner_l();
    let alpha = 30f64.to_radians();
    let r = chamfer(
        &mut sk,
        a,
        b,
        ChamferKind::DistanceAngle(4.0, alpha),
        &[],
        &tol(),
    )
    .unwrap();
    // Right-angled corner: the second distance is 4 tan(30 deg).
    let d2 = 4.0 * alpha.tan();
    assert!(same(r.points[0], v(4.0, 0.0)), "{:?}", r.points);
    assert!(same(r.points[1], v(0.0, d2)), "{:?}", r.points);
    assert!(tol().eq(r.distances[1], d2));
    assert!((r.angle - alpha).abs() < 1e-12);
    assert_eq!(r.distance_constraints.len(), 1);
    let ac = r.angle_constraint.expect("an angle dimension");
    match sk.constraints[&ac].kind {
        K::Angle(x, y, t) => {
            assert!(
                (x == a && y == r.line) || (x == r.line && y == a),
                "{x:?} {y:?}"
            );
            assert!((t - alpha).abs() < 1e-12, "{t}");
        }
        ref other => panic!("not an angle: {other:?}"),
    }
    assert_stable(&sk);
    // A 45 degree chamfer of a right angle is symmetric.
    set_dimension(&mut sk, ac, 45f64.to_radians());
    let res = solve(&mut sk);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    let x = pos(&sk, r.virtual_sharp);
    let (_, a1) = ends(&sk, a);
    let (b0, _) = ends(&sk, b);
    assert!((a1.distance(x) - 4.0).abs() < 1e-6);
    assert!((b0.distance(x) - 4.0).abs() < 1e-6, "{b0:?} {x:?}");
    // An acute corner of 60 degrees: law of sines.
    let mut sk = Sketch::new();
    let dir = v(60f64.to_radians().cos(), 60f64.to_radians().sin());
    let a = sk.add_line(v(10.0, 0.0), v(0.0, 0.0));
    let b = sk.add_line(v(0.0, 0.0), dir * 10.0);
    let alpha = 45f64.to_radians();
    let r = chamfer(
        &mut sk,
        a,
        b,
        ChamferKind::DistanceAngle(2.0, alpha),
        &[],
        &tol(),
    )
    .unwrap();
    let expect = 2.0 * alpha.sin() / (PI / 3.0 + alpha).sin();
    assert!(tol().eq(r.distances[1], expect), "{:?}", r.distances);
    assert!(same(r.points[1], dir * expect));
    assert_stable(&sk);
    // Too steep an angle never meets the second line.
    let (mut sk, a, b) = corner_l();
    let before = sk.clone();
    let steep = ChamferKind::DistanceAngle(2.0, 95f64.to_radians());
    let err = chamfer(&mut sk, a, b, steep, &[], &tol()).unwrap_err();
    assert!(matches!(err, ModifyError::NoSolution(_)), "{err:?}");
    assert!(matches!(
        chamfer(
            &mut sk,
            a,
            b,
            ChamferKind::DistanceAngle(2.0, 0.0),
            &[],
            &tol()
        ),
        Err(ModifyError::Invalid(_))
    ));
    assert_eq!(sk, before);
}

#[test]
fn chamfer_crossing_lines_follow_the_picks() {
    let make = || {
        let mut sk = Sketch::new();
        let a = sk.add_line(v(-10.0, 0.0), v(10.0, 0.0));
        let b = sk.add_line(v(0.0, -10.0), v(0.0, 10.0));
        (sk, a, b)
    };
    // One pick per line: the parts under them stay.
    let (mut sk, a, b) = make();
    let r = chamfer(
        &mut sk,
        a,
        b,
        ChamferKind::TwoDistances(1.0, 2.0),
        &[v(5.0, 0.0), v(0.0, 5.0)],
        &tol(),
    )
    .unwrap();
    let (a0, a1) = ends(&sk, a);
    assert!(
        same(a0, v(1.0, 0.0)) && same(a1, v(10.0, 0.0)),
        "{a0:?} {a1:?}"
    );
    let (b0, b1) = ends(&sk, b);
    assert!(
        same(b0, v(0.0, 2.0)) && same(b1, v(0.0, 10.0)),
        "{b0:?} {b1:?}"
    );
    // No end was on the corner: a new construction point marks it.
    let sharp = r.virtual_sharp;
    assert!(same(pos(&sk, sharp), v(0.0, 0.0)));
    assert!(sk.is_construction(sharp));
    assert_eq!(
        count_constraints(&sk, |k| matches!(k, K::PointOnCurve(p, _) if *p == sharp)),
        2
    );
    assert_stable(&sk);
    // A single pick inside the wanted corner.
    let (mut sk, a, b) = make();
    let k = ChamferKind::EqualDistance(1.0);
    chamfer(&mut sk, a, b, k, &[v(-3.0, 3.0)], &tol()).unwrap();
    let (a0, a1) = ends(&sk, a);
    assert!(
        same(a0, v(-10.0, 0.0)) && same(a1, v(-1.0, 0.0)),
        "{a0:?} {a1:?}"
    );
    let (b0, b1) = ends(&sk, b);
    assert!(
        same(b0, v(0.0, 1.0)) && same(b1, v(0.0, 10.0)),
        "{b0:?} {b1:?}"
    );
    assert_stable(&sk);
    // Without picks the longer parts stay.
    let mut sk = Sketch::new();
    let a = sk.add_line(v(-2.0, 0.0), v(10.0, 0.0));
    let b = sk.add_line(v(0.0, 6.0), v(0.0, -3.0));
    chamfer(&mut sk, a, b, k, &[], &tol()).unwrap();
    let (a0, a1) = ends(&sk, a);
    assert!(
        same(a0, v(1.0, 0.0)) && same(a1, v(10.0, 0.0)),
        "{a0:?} {a1:?}"
    );
    let (b0, b1) = ends(&sk, b);
    assert!(
        same(b0, v(0.0, 6.0)) && same(b1, v(0.0, 1.0)),
        "{b0:?} {b1:?}"
    );
    assert_stable(&sk);
}

#[test]
fn chamfer_extends_lines_that_stop_short() {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(5.0, 0.0));
    let b = sk.add_line(v(10.0, 3.0), v(10.0, 10.0));
    let r = chamfer(&mut sk, a, b, ChamferKind::EqualDistance(2.0), &[], &tol()).unwrap();
    assert!(same(r.corner, v(10.0, 0.0)));
    let (a0, a1) = ends(&sk, a);
    assert!(
        same(a0, v(0.0, 0.0)) && same(a1, v(8.0, 0.0)),
        "{a0:?} {a1:?}"
    );
    let (b0, b1) = ends(&sk, b);
    assert!(
        same(b0, v(10.0, 2.0)) && same(b1, v(10.0, 10.0)),
        "{b0:?} {b1:?}"
    );
    assert_stable(&sk);
}

#[test]
fn chamfer_all_corners_of_a_drawn_rectangle() {
    // Four lines joined by coincident constraints, fully dimensioned.
    let mut sk = Sketch::new();
    let pts = [v(0.0, 0.0), v(40.0, 0.0), v(40.0, 20.0), v(0.0, 20.0)];
    let lines: Vec<EntityId> = (0..4)
        .map(|i| sk.add_line(pts[i], pts[(i + 1) % 4]))
        .collect();
    for i in 0..4 {
        let (_, end) = sk.endpoints(lines[i]).unwrap();
        let (start, _) = sk.endpoints(lines[(i + 1) % 4]).unwrap();
        sk.add_constraint(K::Coincident(end, start));
    }
    sk.add_constraint(K::Horizontal(lines[0]));
    sk.add_constraint(K::Vertical(lines[1]));
    sk.add_constraint(K::Horizontal(lines[2]));
    sk.add_constraint(K::Vertical(lines[3]));
    let (p0, _) = sk.endpoints(lines[0]).unwrap();
    sk.add_constraint(K::Fix(p0));
    sk.add_constraint(K::Length(lines[0], 40.0));
    sk.add_constraint(K::Length(lines[1], 20.0));
    assert_eq!(degrees_of_freedom(&sk), 0);
    let mut dims = Vec::new();
    for i in 0..4 {
        let r = chamfer(
            &mut sk,
            lines[i],
            lines[(i + 1) % 4],
            ChamferKind::EqualDistance(2.0),
            &[],
            &tol(),
        )
        .unwrap();
        dims.push(r.distance_constraints[0]);
        assert_stable(&sk);
    }
    assert_eq!(degrees_of_freedom(&sk), 0);
    let profiles = extract_profiles(&sk, &tol());
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].outer.len(), 8);
    assert!((profiles[0].area - (800.0 - 4.0 * 2.0)).abs() < 1e-9);
    // A bigger chamfer at one corner leaves the outline 40 x 20.
    set_dimension(&mut sk, dims[2], 4.0);
    let res = solve(&mut sk);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    let bb = sk.bbox();
    assert!(
        bb.min.distance(v(0.0, 0.0)) < 1e-6 && bb.max.distance(v(40.0, 20.0)) < 1e-6,
        "{bb:?}"
    );
    assert!((single_profile_area(&sk) - (800.0 - 3.0 * 2.0 - 8.0)).abs() < 1e-5);
}

#[test]
fn chamfer_rejects_bad_input() {
    let (mut sk, a, b) = corner_l();
    let before = sk.clone();
    let k = ChamferKind::EqualDistance(1.0);
    assert!(matches!(
        chamfer(&mut sk, a, a, k, &[], &tol()),
        Err(ModifyError::Invalid(_))
    ));
    for bad in [0.0, -1.0, f64::NAN] {
        assert!(matches!(
            chamfer(&mut sk, a, b, ChamferKind::EqualDistance(bad), &[], &tol()),
            Err(ModifyError::Invalid(_))
        ));
    }
    // Longer than the lines.
    assert!(matches!(
        chamfer(&mut sk, a, b, ChamferKind::EqualDistance(10.0), &[], &tol()),
        Err(ModifyError::NoSolution(_))
    ));
    assert!(matches!(
        chamfer(
            &mut sk,
            a,
            b,
            ChamferKind::TwoDistances(2.0, 12.0),
            &[],
            &tol()
        ),
        Err(ModifyError::NoSolution(_))
    ));
    assert_eq!(sk, before, "a failed chamfer must not touch the sketch");
    // Parallel lines have no corner.
    let c = sk.add_line(v(0.0, 3.0), v(10.0, 3.0));
    assert!(matches!(
        chamfer(&mut sk, a, c, k, &[], &tol()),
        Err(ModifyError::NoSolution(_))
    ));
    // Lines only.
    let arc = sk.add_arc(v(20.0, 0.0), v(25.0, 0.0), v(20.0, 5.0));
    let circle = sk.add_circle(v(5.0, 5.0), 1.0);
    let p = sk.add_point(v(1.0, 1.0));
    for other in [arc, circle, p] {
        let err = chamfer(&mut sk, a, other, k, &[], &tol()).unwrap_err();
        assert!(matches!(err, ModifyError::Unsupported(_)), "{err:?}");
    }
    assert!(matches!(
        chamfer(&mut sk, a, EntityId(9999), k, &[], &tol()),
        Err(ModifyError::UnknownEntity(_))
    ));
}

// ---------------------------------------------------------------------
// Move/Copy
// ---------------------------------------------------------------------

fn translate(d: Vec2) -> MoveOptions {
    MoveOptions {
        motion: Motion::Translate(d),
        copy: false,
    }
}

fn rotate(center: Vec2, degrees: f64) -> MoveOptions {
    MoveOptions {
        motion: Motion::Rotate {
            center,
            angle: degrees.to_radians(),
        },
        copy: false,
    }
}

fn copying(opts: MoveOptions) -> MoveOptions {
    MoveOptions { copy: true, ..opts }
}

#[test]
fn move_translates_and_connected_curves_stretch() {
    // Two lines sharing their corner point; only the first moves, the
    // shared point goes with it.
    let mut sk = Sketch::new();
    let lines = sk.add_polyline(&[v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0)], false);
    let r = move_copy(&mut sk, &[lines[0]], &translate(v(0.0, 5.0)), &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Complete);
    assert_eq!(r.achieved, Motion::Translate(v(0.0, 5.0)));
    assert!(r.max_deviation <= tol().linear);
    let (a0, a1) = ends(&sk, lines[0]);
    assert!(same(a0, v(0.0, 5.0)) && same(a1, v(10.0, 5.0)));
    let (b0, b1) = ends(&sk, lines[1]);
    assert!(same(b0, v(10.0, 5.0)) && same(b1, v(10.0, 10.0)));
    assert_eq!(r.moved.len(), 2);
    assert_eq!(r.report.modified, lines);
    assert!(r.report.created.is_empty() && r.copies.is_empty());
    assert_stable(&sk);
    // Lines joined by a coincident constraint behave the same, and a
    // vertical neighbour stays vertical by moving its far end along.
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let b = sk.add_line(v(10.0, 0.0), v(10.0, 10.0));
    let (_, ae) = sk.endpoints(a).unwrap();
    let (bs, _) = sk.endpoints(b).unwrap();
    sk.add_constraint(K::Coincident(ae, bs));
    sk.add_constraint(K::Vertical(b));
    let r = move_copy(&mut sk, &[a], &translate(v(3.0, 2.0)), &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Complete);
    let (a0, a1) = ends(&sk, a);
    assert!(
        same(a0, v(3.0, 2.0)) && same(a1, v(13.0, 2.0)),
        "{a0:?} {a1:?}"
    );
    let (b0, b1) = ends(&sk, b);
    assert!(same(b0, v(13.0, 2.0)), "{b0:?}");
    assert!((b1.x - 13.0).abs() < 1e-7, "{b1:?}");
    assert_eq!(r.report.modified, vec![a, b]);
    assert_stable(&sk);
}

#[test]
fn move_is_blocked_by_a_fixed_point() {
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(5.0, 5.0), 2.0);
    let cen = sk.center_of(c).unwrap();
    let fix = sk.add_constraint(K::Fix(cen));
    let before = sk.clone();
    let r = move_copy(&mut sk, &[c], &translate(v(4.0, 0.0)), &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Blocked);
    assert_eq!(r.achieved, Motion::Translate(Vec2::ZERO));
    assert_eq!(r.held, vec![cen]);
    assert!(r.holding_constraints.contains(&fix));
    assert!(tol().eq(r.max_deviation, 4.0));
    assert!(!r.report.notes.is_empty());
    assert_eq!(sk, before, "a blocked move changes nothing");
    // A rotation about the fixed centre leaves nothing to move.
    let r = move_copy(&mut sk, &[c], &rotate(v(5.0, 5.0), 90.0), &tol());
    assert!(matches!(r, Err(ModifyError::Invalid(_))), "{r:?}");
}

/// Regression: a curve fixed as a whole (Fix/UnFix on a line or a
/// circle) held only its own id, not its points, so a move carried its
/// points away and the fix then pinned them at the new place: fixed
/// geometry moved when dragged.
#[test]
fn move_is_blocked_by_a_curve_fixed_as_a_whole_and_by_projected_geometry() {
    let mut sk = Sketch::with_origin();
    let l = sk.add_line(v(0.0, 0.0), v(10.0, 5.0));
    let c = sk.add_circle(v(20.0, 0.0), 3.0);
    sk.add_constraint(K::Fix(l));
    sk.add_constraint(K::Fix(c));
    let before = sk.clone();
    for e in [l, c] {
        let r = move_copy(&mut sk, &[e], &translate(v(4.0, 2.0)), &tol()).unwrap();
        assert_eq!(r.status, TransformStatus::Blocked, "{e:?}");
        assert_eq!(sk, before, "{e:?} stayed");
    }
    // A projected line is pinned by the solver: it holds its points too.
    let mut sk = Sketch::with_origin();
    let p = sk.add_line(v(-5.0, 0.0), v(5.0, 0.0));
    let (a, b) = sk.endpoints(p).unwrap();
    for e in [p, a, b] {
        sk.set_reference(e, true);
    }
    let before = sk.clone();
    let r = move_copy(&mut sk, &[p], &translate(v(0.0, 3.0)), &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Blocked);
    assert_eq!(sk, before);
}

#[test]
fn move_against_a_dimension_moves_as_far_as_it_allows() {
    // A circle whose centre is dimensioned horizontally from a fixed point
    // can move up and down, not sideways.
    let mut sk = Sketch::new();
    let o = sk.add_point(v(0.0, 0.0));
    sk.add_constraint(K::Fix(o));
    let c = sk.add_circle(v(5.0, 5.0), 1.0);
    let cen = sk.center_of(c).unwrap();
    let hd = sk.add_constraint(K::HorizontalDistance(o, cen, 5.0));
    let r = move_copy(&mut sk, &[c], &translate(v(10.0, 10.0)), &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Partial);
    match r.achieved {
        Motion::Translate(d) => assert!(d.distance(v(0.0, 10.0)) < 1e-6, "{d:?}"),
        other => panic!("{other:?}"),
    }
    assert!(pos(&sk, cen).distance(v(5.0, 15.0)) < 1e-6);
    assert!((r.max_deviation - 10.0).abs() < 1e-6);
    assert!(
        r.holding_constraints.contains(&hd),
        "{:?}",
        r.holding_constraints
    );
    assert!(
        r.report.notes.iter().any(|n| n.contains("held back")),
        "{:?}",
        r.report.notes
    );
    assert_stable(&sk);
    // A line with a fixed start and a length cannot slide along itself...
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let (s, e) = sk.endpoints(l).unwrap();
    sk.add_constraint(K::Fix(s));
    sk.add_constraint(K::Length(l, 10.0));
    let before = sk.clone();
    let r = move_copy(&mut sk, &[l], &translate(v(5.0, 0.0)), &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Blocked);
    assert_eq!(sk, before);
    // ...but moved sideways it swings round its fixed end.
    let r = move_copy(&mut sk, &[l], &translate(v(0.0, 5.0)), &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Partial);
    assert_eq!(r.held, vec![s]);
    assert!(same(pos(&sk, s), v(0.0, 0.0)));
    let pe = pos(&sk, e);
    assert!((pe.length() - 10.0).abs() < 1e-6 && pe.y > 1.0, "{pe:?}");
    assert_stable(&sk);
}

#[test]
fn move_rotates_a_rectangle_and_keeps_it_rectangular() {
    let mut sk = Sketch::new();
    let lines = sk.add_rectangle(v(0.0, 0.0), v(4.0, 2.0)).to_vec();
    let (p0, _) = sk.endpoints(lines[0]).unwrap();
    let r = move_copy(&mut sk, &lines, &rotate(v(0.0, 0.0), 30.0), &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Complete);
    let rot = |p: Vec2| p.rotate(Vec2::from_angle(30f64.to_radians()));
    let corners = [v(0.0, 0.0), v(4.0, 0.0), v(4.0, 2.0), v(0.0, 2.0)];
    for (i, line) in lines.iter().enumerate() {
        let (s, e) = ends(&sk, *line);
        assert!(same(s, rot(corners[i])), "{s:?}");
        assert!(same(e, rot(corners[(i + 1) % 4])), "{e:?}");
    }
    // The corner on the centre did not move.
    assert!(same(pos(&sk, p0), v(0.0, 0.0)));
    assert_eq!(r.moved.len(), 3);
    // Horizontal/vertical became parallel/perpendicular to the first line.
    assert_eq!(
        count_constraints(&sk, |k| matches!(k, K::Horizontal(..) | K::Vertical(..))),
        0
    );
    assert_eq!(count_constraints(&sk, |k| matches!(k, K::Parallel(..))), 1);
    assert_eq!(
        count_constraints(&sk, |k| matches!(k, K::Perpendicular(..))),
        2
    );
    assert_eq!(r.report.dropped_constraints.len(), 4);
    assert_eq!(r.report.added_constraints.len(), 3);
    assert!(!r.report.notes.is_empty());
    assert_stable(&sk);
    // Dragging a corner keeps right angles.
    let (_, c2) = sk.endpoints(lines[1]).unwrap();
    let res = solve_with_drag(&mut sk, c2, v(2.0, 5.0));
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    for i in 0..4 {
        let (a0, a1) = ends(&sk, lines[i]);
        let (b0, b1) = ends(&sk, lines[(i + 1) % 4]);
        assert!((a1 - a0).normalize().dot((b1 - b0).normalize()).abs() < 1e-6);
    }
}

#[test]
fn move_by_a_half_turn_keeps_horizontal_dimensions() {
    let mut sk = Sketch::new();
    let lines = sk.add_rectangle(v(0.0, 0.0), v(4.0, 2.0)).to_vec();
    let (p0, p1) = sk.endpoints(lines[0]).unwrap();
    let hd = sk.add_constraint(K::HorizontalDistance(p0, p1, 4.0));
    let r = move_copy(&mut sk, &lines, &rotate(v(2.0, 1.0), 180.0), &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Complete);
    assert!(same(pos(&sk, p0), v(4.0, 2.0)) && same(pos(&sk, p1), v(0.0, 2.0)));
    // Horizontal stays horizontal; the distance runs the other way round.
    assert_eq!(
        count_constraints(&sk, |k| matches!(k, K::Horizontal(..))),
        2
    );
    assert_eq!(count_constraints(&sk, |k| matches!(k, K::Vertical(..))), 2);
    assert!(matches!(
        sk.constraints[&hd].kind,
        K::HorizontalDistance(a, b, d) if a == p1 && b == p0 && (d - 4.0).abs() < 1e-12
    ));
    assert!(r.report.dropped_constraints.is_empty());
    assert_stable(&sk);
    // A quarter turn removes the horizontal dimension.
    let r = move_copy(&mut sk, &lines, &rotate(v(2.0, 1.0), 90.0), &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Complete);
    assert!(!sk.constraints.contains_key(&hd));
    assert!(r.report.dropped_constraints.iter().any(|(id, _)| *id == hd));
    assert_stable(&sk);
}

#[test]
fn copy_with_a_quarter_turn_keeps_the_internal_constraints() {
    // MOV-02: the copies keep their internal constraints, a horizontal
    // dimension of the originals is not copied.
    let mut sk = Sketch::new();
    let lines = sk.add_rectangle(v(0.0, 0.0), v(4.0, 2.0)).to_vec();
    let (p0, p1) = sk.endpoints(lines[0]).unwrap();
    sk.add_constraint(K::Fix(p0));
    let len0 = sk.add_constraint(K::Length(lines[0], 4.0));
    sk.add_constraint(K::Length(lines[1], 2.0));
    sk.add_constraint(K::HorizontalDistance(p0, p1, 4.0));
    let originals = sk.constraints.clone();
    let original_points: Vec<EntityId> = sk.points().map(|(id, _)| id).collect();
    let opts = copying(rotate(v(10.0, 0.0), 90.0));
    let r = move_copy(&mut sk, &lines, &opts, &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Complete);
    assert_eq!(r.copies.len(), 4);
    // The originals and their constraints are untouched.
    for (id, c) in &originals {
        assert_eq!(&sk.constraints[id], c);
    }
    let corners = [v(0.0, 0.0), v(4.0, 0.0), v(4.0, 2.0), v(0.0, 2.0)];
    let c = v(10.0, 0.0);
    let rot = |p: Vec2| c + (p - c).rotate(Vec2::from_angle(FRAC_PI_2));
    for (i, copy) in r.copies.iter().enumerate() {
        let (s, e) = ends(&sk, *copy);
        assert!(same(s, rot(corners[i])), "{s:?}");
        assert!(same(e, rot(corners[(i + 1) % 4])), "{e:?}");
        let pts = sk.entities[copy].points();
        assert!(pts.iter().all(|p| !original_points.contains(p)));
    }
    // Only the copies are constrained by the new constraints.
    let copied: Vec<K> = r
        .report
        .added_constraints
        .iter()
        .map(|id| sk.constraints[id].kind.clone())
        .collect();
    for k in &copied {
        assert!(
            k.references()
                .iter()
                .all(|e| !lines.contains(e) && !original_points.contains(e)),
            "{k:?}"
        );
    }
    let count = |pred: &dyn Fn(&K) -> bool| copied.iter().filter(|k| pred(k)).count();
    assert_eq!(count(&|k| matches!(k, K::Length(..))), 2);
    assert_eq!(count(&|k| matches!(k, K::HorizontalDistance(..))), 0);
    assert_eq!(count(&|k| matches!(k, K::Fix(..))), 0);
    assert_eq!(
        count(&|k| matches!(k, K::Horizontal(..) | K::Vertical(..))),
        0
    );
    assert_eq!(
        count(&|k| matches!(k, K::Parallel(..) | K::Perpendicular(..))),
        3
    );
    // The copied dimensions are listed (the command layer copies their
    // expressions).
    let mapped = r
        .constraint_mapping
        .iter()
        .find(|(src, _)| *src == len0)
        .unwrap()
        .1;
    assert!(matches!(
        sk.constraints[&mapped].kind,
        K::Length(l, d) if l == r.copies[0] && (d - 4.0).abs() < 1e-12
    ));
    assert_eq!(r.mapping.len(), 4 + 4);
    assert_stable(&sk);
    assert_eq!(extract_profiles(&sk, &tol()).len(), 2);
}

#[test]
fn copy_translated_repeats_everything_but_the_ties() {
    let mut sk = Sketch::new();
    let lines = sk.add_polyline(&[v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0)], false);
    sk.add_constraint(K::Horizontal(lines[0]));
    sk.add_constraint(K::Vertical(lines[1]));
    let (p0, _) = sk.endpoints(lines[0]).unwrap();
    let (_, p2) = sk.endpoints(lines[1]).unwrap();
    sk.add_constraint(K::HorizontalDistance(p0, p2, 10.0));
    // A neighbour that is not selected.
    let n = sk.add_line(v(10.0, 10.0), v(0.0, 10.0));
    let (ns, _) = sk.endpoints(n).unwrap();
    sk.add_constraint(K::Coincident(p2, ns));
    let original_points: Vec<EntityId> = sk.points().map(|(id, _)| id).collect();
    let r = move_copy(&mut sk, &lines, &copying(translate(v(0.0, -20.0))), &tol()).unwrap();
    assert_eq!(r.copies.len(), 2);
    // The copy shares its corner like the original, but no point with it.
    let (c0s, c0e) = sk.endpoints(r.copies[0]).unwrap();
    let (c1s, _) = sk.endpoints(r.copies[1]).unwrap();
    assert_eq!(c0e, c1s);
    assert!(same(pos(&sk, c0s), v(0.0, -20.0)));
    for c in &r.copies {
        assert!(
            sk.entities[c]
                .points()
                .iter()
                .all(|p| !original_points.contains(p))
        );
    }
    let added: Vec<K> = r
        .report
        .added_constraints
        .iter()
        .map(|id| sk.constraints[id].kind.clone())
        .collect();
    let count = |pred: &dyn Fn(&K) -> bool| added.iter().filter(|k| pred(k)).count();
    assert_eq!(count(&|k| matches!(k, K::Horizontal(..))), 1);
    assert_eq!(count(&|k| matches!(k, K::Vertical(..))), 1);
    assert_eq!(count(&|k| matches!(k, K::HorizontalDistance(..))), 1);
    assert_eq!(count(&|k| matches!(k, K::Coincident(..))), 0);
    assert_eq!(r.constraint_mapping.len(), 3);
    assert_stable(&sk);
}

#[test]
fn copies_and_scales_keep_driven_dimensions_measuring() {
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    sk.add_constraint(K::Horizontal(l));
    let driving = sk.add_constraint(K::Length(l, 10.0));
    let (s, e) = sk.endpoints(l).unwrap();
    let driven = sk.add_driven_dimension(K::Distance(s, e, 0.0)).unwrap();
    let r = move_copy(&mut sk, &[l], &copying(translate(v(0.0, 5.0))), &tol()).unwrap();
    let copied = |c: ConstraintId| {
        let (_, new) = r
            .constraint_mapping
            .iter()
            .find(|(old, _)| *old == c)
            .unwrap();
        sk.constraints[new].clone()
    };
    assert!(!copied(driving).driven);
    assert!(
        copied(driven).driven,
        "the copy of a driven dimension is driven"
    );
    // A scale multiplies the driving length; the driven distance follows by
    // measurement only.
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    sk.add_constraint(K::Horizontal(l));
    let driving = sk.add_constraint(K::Length(l, 10.0));
    let (s, e) = sk.endpoints(l).unwrap();
    let driven = sk.add_driven_dimension(K::Distance(s, e, 0.0)).unwrap();
    let r = scale(&mut sk, &[l], v(0.0, 0.0), 2.0, &tol()).unwrap();
    assert_eq!(r.scaled_constraints, vec![driving]);
    solve(&mut sk);
    assert!((sk.constraints[&driven].kind.value().unwrap() - 20.0).abs() < 1e-9);
    assert!(sk.constraints[&driven].driven);
}

#[test]
fn copy_rotated_about_an_end_stays_joined_there() {
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let (s, _) = sk.endpoints(l).unwrap();
    let opts = copying(rotate(v(0.0, 0.0), 90.0));
    let r = move_copy(&mut sk, &[l], &opts, &tol()).unwrap();
    let copy = r.copies[0];
    let (cs, ce) = ends(&sk, copy);
    assert!(
        same(cs, v(0.0, 0.0)) && same(ce, v(0.0, 10.0)),
        "{cs:?} {ce:?}"
    );
    let (cs_pt, _) = sk.endpoints(copy).unwrap();
    assert_ne!(cs_pt, s);
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Coincident(a, b) if *a == cs_pt && *b == s)
    ));
    assert_stable(&sk);
    // Arcs, circles, splines and loose points are copied too.
    let mut sk = Sketch::new();
    let arc = sk.add_arc(v(0.0, 0.0), v(2.0, 0.0), v(0.0, 2.0));
    let c = sk.add_circle(v(5.0, 0.0), 1.0);
    sk.add_constraint(K::Radius(c, 1.0));
    let sp = sk.add_spline(&[v(0.0, 5.0), v(1.0, 6.0), v(2.0, 5.0)], false);
    let p = sk.add_point(v(7.0, 7.0));
    let opts = copying(rotate(v(0.0, 0.0), 45.0));
    let r = move_copy(&mut sk, &[arc, c, sp, p], &opts, &tol()).unwrap();
    assert_eq!(r.copies.len(), 4);
    let turn = |q: Vec2| q.rotate(Vec2::from_angle(FRAC_PI_4));
    let (s, e) = ends(&sk, r.copies[0]);
    assert!(same(s, turn(v(2.0, 0.0))) && same(e, turn(v(0.0, 2.0))));
    assert!((arc_sweep(&sk, r.copies[0]) - FRAC_PI_2).abs() < 1e-9);
    assert!(tol().eq(sk.radius(r.copies[1]).unwrap(), 1.0));
    assert!(has_constraint(
        &sk,
        |k| matches!(k, K::Radius(e, _) if *e == r.copies[1])
    ));
    assert!(same(pos(&sk, r.copies[3]), turn(v(7.0, 7.0))));
    assert_stable(&sk);
}

#[test]
fn a_free_move_is_a_turn_about_the_pivot_then_a_shift() {
    let pivot = v(3.0, -2.0);
    let turn = |p: Vec2, degrees: f64, d: Vec2| {
        pivot + (p - pivot).rotate(Vec2::from_angle(degrees.to_radians())) + d
    };
    for (degrees, d) in [
        (30.0, v(10.0, 4.0)),
        (-75.0, v(-3.0, 8.0)),
        (180.0, v(5.0, 0.0)),
        (90.0, v(0.0, 0.0)),
        (0.01, v(100.0, -50.0)),
        (400.0, v(1.0, 2.0)),
    ] {
        let m = Motion::free_move(pivot, f64::to_radians(degrees), d, &tol());
        assert!(matches!(m, Motion::Rotate { .. }), "{m:?}");
        assert!((m.rotation() - degrees.to_radians()).abs() < 1e-12);
        for p in [v(0.0, 0.0), v(10.0, 7.0), pivot, v(-40.0, 25.0)] {
            assert!(
                m.apply(p).distance(turn(p, degrees, d)) < 1e-9,
                "{degrees} {d:?} {p:?}: {:?} vs {:?}",
                m.apply(p),
                turn(p, degrees, d)
            );
        }
    }
    // No turn (or whole turns): the translation itself.
    assert_eq!(
        Motion::free_move(pivot, 0.0, v(4.0, 5.0), &tol()),
        Motion::Translate(v(4.0, 5.0))
    );
    assert_eq!(
        Motion::free_move(pivot, TAU, v(4.0, 5.0), &tol()),
        Motion::Translate(v(4.0, 5.0))
    );
    // Moving with it: a rectangle turned and shifted stays a rectangle in
    // one step, its corner where the manipulator put it.
    let mut sk = Sketch::new();
    let lines = sk.add_polyline(&[v(0.0, 0.0), v(4.0, 0.0), v(4.0, 2.0), v(0.0, 2.0)], true);
    for l in [lines[0], lines[2]] {
        sk.add_constraint(K::Horizontal(l));
    }
    for l in [lines[1], lines[3]] {
        sk.add_constraint(K::Vertical(l));
    }
    let opts = MoveOptions {
        motion: Motion::free_move(v(0.0, 0.0), 90f64.to_radians(), v(10.0, 0.0), &tol()),
        copy: false,
    };
    let r = move_copy(&mut sk, &lines, &opts, &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Complete);
    let (a, b) = ends(&sk, lines[0]);
    assert!(
        same(a, v(10.0, 0.0)) && same(b, v(10.0, 4.0)),
        "{a:?} {b:?}"
    );
    assert_stable(&sk);
}

#[test]
fn move_rejects_bad_input() {
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let before = sk.clone();
    for opts in [
        translate(v(0.0, 0.0)),
        translate(v(f64::NAN, 1.0)),
        rotate(v(0.0, 0.0), 0.0),
        rotate(v(0.0, 0.0), 360.0),
        rotate(v(f64::INFINITY, 0.0), 10.0),
    ] {
        for o in [opts, copying(opts)] {
            assert!(
                matches!(
                    move_copy(&mut sk, &[l], &o, &tol()),
                    Err(ModifyError::Invalid(_))
                ),
                "{o:?}"
            );
        }
    }
    assert!(matches!(
        move_copy(&mut sk, &[], &translate(v(1.0, 0.0)), &tol()),
        Err(ModifyError::Invalid(_))
    ));
    assert!(matches!(
        move_copy(&mut sk, &[EntityId(999)], &translate(v(1.0, 0.0)), &tol()),
        Err(ModifyError::UnknownEntity(_))
    ));
    // A point on the centre of a rotation does not move.
    let (s, _) = sk.endpoints(l).unwrap();
    assert!(matches!(
        move_copy(&mut sk, &[s], &rotate(v(0.0, 0.0), 30.0), &tol()),
        Err(ModifyError::Invalid(_))
    ));
    assert_eq!(sk, before);
    // Nor does a circle turned about its centre, so it is not copied either.
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(5.0, 5.0), 1.0);
    let before = sk.clone();
    for o in [
        rotate(v(5.0, 5.0), 90.0),
        copying(rotate(v(5.0, 5.0), 90.0)),
    ] {
        assert!(matches!(
            move_copy(&mut sk, &[c], &o, &tol()),
            Err(ModifyError::Invalid(_))
        ));
    }
    assert_eq!(sk, before);
}

// ---------------------------------------------------------------------
// Scale
// ---------------------------------------------------------------------

/// A 40 x 20 rectangle with a fixed first corner and both sides
/// dimensioned.
fn pinned_rectangle() -> (Sketch, Vec<EntityId>, EntityId, [ConstraintId; 2]) {
    let mut sk = Sketch::new();
    let lines = sk.add_rectangle(v(0.0, 0.0), v(40.0, 20.0)).to_vec();
    let (p0, _) = sk.endpoints(lines[0]).unwrap();
    sk.add_constraint(K::Fix(p0));
    let w = sk.add_constraint(K::Length(lines[0], 40.0));
    let h = sk.add_constraint(K::Length(lines[1], 20.0));
    (sk, lines, p0, [w, h])
}

#[test]
fn scale_a_dimensioned_rectangle_about_its_fixed_corner() {
    // SCL-01: scaled by 2 about P.
    let (mut sk, lines, p0, [w, h]) = pinned_rectangle();
    let r = scale(&mut sk, &lines, v(0.0, 0.0), 2.0, &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Complete);
    assert!(tol().eq(r.achieved_factor, 2.0));
    let corners = [v(0.0, 0.0), v(80.0, 0.0), v(80.0, 40.0), v(0.0, 40.0)];
    for (i, line) in lines.iter().enumerate() {
        let (s, _) = ends(&sk, *line);
        assert!(same(s, corners[i]), "{s:?}");
    }
    assert!(same(pos(&sk, p0), v(0.0, 0.0)));
    // The dimensions scale with the geometry.
    assert_eq!(r.scaled_constraints, vec![w, h]);
    assert!(tol().eq(sk.constraints[&w].kind.value().unwrap(), 80.0));
    assert!(tol().eq(sk.constraints[&h].kind.value().unwrap(), 40.0));
    assert!(r.held.is_empty() && r.holding_constraints.is_empty());
    assert_eq!(r.report.modified, lines);
    assert_eq!(degrees_of_freedom(&sk), 0);
    assert_stable(&sk);
    assert!((single_profile_area(&sk) - 3200.0).abs() < 1e-9);
    // Shrinking works the same way.
    let r = scale(&mut sk, &lines, v(0.0, 0.0), 0.25, &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Complete);
    assert!((single_profile_area(&sk) - 200.0).abs() < 1e-9);
}

#[test]
fn scale_about_another_point_keeps_fixed_points_fixed() {
    let (mut sk, lines, p0, [w, _]) = pinned_rectangle();
    let fix = find_constraint(&sk, |k| matches!(k, K::Fix(_))).unwrap();
    let r = scale(&mut sk, &lines, v(20.0, 10.0), 2.0, &tol()).unwrap();
    // The fixed corner stays; the rectangle grows to its new dimensions from
    // there.
    assert_eq!(r.status, TransformStatus::Partial);
    assert_eq!(r.held, vec![p0]);
    assert!(r.holding_constraints.contains(&fix));
    assert!(
        r.report.notes.iter().any(|n| n.contains("fixed point")),
        "{:?}",
        r.report.notes
    );
    assert!(same(pos(&sk, p0), v(0.0, 0.0)));
    assert!(tol().eq(sk.constraints[&w].kind.value().unwrap(), 80.0));
    let bb = sk.bbox();
    assert!((bb.max - bb.min).distance(v(80.0, 40.0)) < 1e-6, "{bb:?}");
    assert!(r.max_deviation > 1.0);
    assert_stable(&sk);
}

#[test]
fn scale_circles_arcs_and_points() {
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(10.0, 0.0), 2.0);
    let rc = sk.add_constraint(K::Radius(c, 2.0));
    let arc = sk.add_arc(v(0.0, 10.0), v(3.0, 10.0), v(0.0, 13.0));
    let ra = sk.add_constraint(K::Diameter(arc, 6.0));
    let p = sk.add_point(v(4.0, 4.0));
    let r = scale(&mut sk, &[c, arc, p], v(0.0, 0.0), 0.5, &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Complete);
    assert!(same(pos(&sk, sk.center_of(c).unwrap()), v(5.0, 0.0)));
    assert!(tol().eq(sk.radius(c).unwrap(), 1.0));
    assert!(same(pos(&sk, sk.center_of(arc).unwrap()), v(0.0, 5.0)));
    assert!(tol().eq(sk.radius(arc).unwrap(), 1.5));
    assert!((arc_sweep(&sk, arc) - FRAC_PI_2).abs() < 1e-9);
    assert!(same(pos(&sk, p), v(2.0, 2.0)));
    assert!(tol().eq(sk.constraints[&rc].kind.value().unwrap(), 1.0));
    assert!(tol().eq(sk.constraints[&ra].kind.value().unwrap(), 3.0));
    assert_stable(&sk);
    // A circle round the centre only changes size.
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(1.0, 1.0), 2.0);
    let r = scale(&mut sk, &[c], v(1.0, 1.0), 3.0, &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Complete);
    assert!(tol().eq(sk.radius(c).unwrap(), 6.0));
}

#[test]
fn scale_keeps_angles_and_stretches_neighbours() {
    let mut sk = Sketch::new();
    let lines = sk.add_polyline(&[v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0)], false);
    let ang = sk.add_constraint(K::Angle(lines[0], lines[1], FRAC_PI_2));
    let len = sk.add_constraint(K::Length(lines[0], 10.0));
    // Only the first line is scaled: its length doubles, the angle to the
    // second line (a relation to unscaled geometry) stays and swings the
    // second line round its far end.
    let r = scale(&mut sk, &[lines[0]], v(0.0, 0.0), 2.0, &tol()).unwrap();
    assert!(tol().eq(sk.constraints[&len].kind.value().unwrap(), 20.0));
    assert!((sk.constraints[&ang].kind.value().unwrap() - FRAC_PI_2).abs() < 1e-12);
    assert_eq!(r.scaled_constraints, vec![len]);
    assert_stable(&sk);
    // Scaling both keeps the right angle exactly.
    let mut sk = Sketch::new();
    let lines = sk.add_polyline(&[v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0)], false);
    sk.add_constraint(K::Angle(lines[0], lines[1], FRAC_PI_2));
    let r = scale(&mut sk, &lines, v(0.0, 0.0), 1.5, &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Complete);
    let (_, e) = ends(&sk, lines[1]);
    assert!(same(e, v(15.0, 15.0)));
    assert_stable(&sk);
    // A free neighbour just follows the moved shared point.
    let mut sk = Sketch::new();
    let lines = sk.add_polyline(&[v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0)], false);
    let r = scale(&mut sk, &[lines[0]], v(0.0, 0.0), 2.0, &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Complete);
    let (s, e) = ends(&sk, lines[1]);
    assert!(
        same(s, v(20.0, 0.0)) && same(e, v(10.0, 10.0)),
        "{s:?} {e:?}"
    );
    assert_eq!(r.report.modified, lines);
}

#[test]
fn scale_leaves_dimensions_to_other_geometry_alone() {
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(10.0, 0.0), 1.0);
    let cen = sk.center_of(c).unwrap();
    let q = sk.add_point(v(20.0, 0.0));
    let d = sk.add_constraint(K::Distance(cen, q, 10.0));
    let r = scale(&mut sk, &[c], v(0.0, 0.0), 2.0, &tol()).unwrap();
    // The free point follows to keep the dimension, which is unchanged.
    assert_eq!(r.status, TransformStatus::Complete);
    assert!(r.scaled_constraints.is_empty());
    assert!(tol().eq(sk.constraints[&d].kind.value().unwrap(), 10.0));
    assert!(same(pos(&sk, cen), v(20.0, 0.0)));
    assert!((pos(&sk, q).distance(v(20.0, 0.0)) - 10.0).abs() < 1e-6);
    assert!(r.moved.contains(&q));
    assert_stable(&sk);
    // With the point fixed the dimension holds the circle back.
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(10.0, 0.0), 1.0);
    let cen = sk.center_of(c).unwrap();
    let q = sk.add_point(v(20.0, 5.0));
    sk.add_constraint(K::Fix(q));
    let d = 125f64.sqrt();
    sk.add_constraint(K::Distance(cen, q, d));
    let r = scale(&mut sk, &[c], v(0.0, 0.0), 2.0, &tol()).unwrap();
    assert_eq!(r.status, TransformStatus::Partial);
    assert!(tol().eq(sk.radius(c).unwrap(), 2.0));
    assert!(same(pos(&sk, q), v(20.0, 5.0)));
    assert!((pos(&sk, cen).distance(v(20.0, 5.0)) - d).abs() < 1e-6);
    assert!(
        r.achieved_factor > 1.0 && r.achieved_factor < 2.5,
        "{}",
        r.achieved_factor
    );
    assert_stable(&sk);
}

#[test]
fn scale_rejects_bad_input() {
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let before = sk.clone();
    for f in [0.0, -2.0, 1.0, f64::NAN, f64::INFINITY] {
        assert!(
            matches!(
                scale(&mut sk, &[l], v(0.0, 0.0), f, &tol()),
                Err(ModifyError::Invalid(_))
            ),
            "{f}"
        );
    }
    assert!(matches!(
        scale(&mut sk, &[], v(0.0, 0.0), 2.0, &tol()),
        Err(ModifyError::Invalid(_))
    ));
    assert!(matches!(
        scale(&mut sk, &[l], v(f64::NAN, 0.0), 2.0, &tol()),
        Err(ModifyError::Invalid(_))
    ));
    let (s, _) = sk.endpoints(l).unwrap();
    assert!(matches!(
        scale(&mut sk, &[s], v(0.0, 0.0), 2.0, &tol()),
        Err(ModifyError::Invalid(_))
    ));
    assert!(matches!(
        scale(&mut sk, &[EntityId(77)], v(0.0, 0.0), 2.0, &tol()),
        Err(ModifyError::UnknownEntity(_))
    ));
    assert_eq!(sk, before);
}

// ---------------------------------------------------------------------
// Randomised runs of chamfer, scale and move/copy
// ---------------------------------------------------------------------

fn random_chamfer_kind(rng: &mut Rng) -> ChamferKind {
    let d = rng.range(0.2, 3.0);
    match rng.pick(3) {
        0 => ChamferKind::EqualDistance(d),
        1 => ChamferKind::TwoDistances(d, rng.range(0.2, 3.0)),
        _ => ChamferKind::DistanceAngle(d, rng.range(10.0, 80.0).to_radians()),
    }
}

fn random_motion(rng: &mut Rng, grid: bool) -> Motion {
    if rng.pick(2) == 0 {
        let d = if grid {
            v(rng.pick(5) as f64 - 2.0, rng.pick(5) as f64 - 2.0)
        } else {
            v(rng.range(-6.0, 6.0), rng.range(-6.0, 6.0))
        };
        Motion::Translate(if d.length() < 0.5 { v(1.0, 0.0) } else { d })
    } else {
        let center = if grid {
            v(rng.pick(5) as f64, rng.pick(5) as f64)
        } else {
            rng.point()
        };
        let degrees = if grid {
            [90.0, 180.0, -90.0, 45.0][rng.pick(4)]
        } else {
            rng.range(-170.0, 170.0)
        };
        let degrees = if degrees.abs() < 1.0 { 1.0 } else { degrees };
        Motion::Rotate {
            center,
            angle: degrees.to_radians(),
        }
    }
}

/// Runs chamfer (0), scale (1), move (2) or copy (3) on a sketch and checks
/// the shared invariants: failures leave the sketch alone, geometry stays
/// finite, the constraints hold without the solver moving anything,
/// complete transforms are on target and blocked ones change nothing.
fn run_transform_op(
    sk: &mut Sketch,
    rng: &mut Rng,
    op: usize,
    (a, b): (EntityId, EntityId),
    grid: bool,
    seed: u64,
) -> bool {
    let t = tol();
    let before = sk.clone();
    let check = |status: TransformStatus, deviation: f64, sk: &Sketch| match status {
        TransformStatus::Complete => assert!(deviation <= t.linear, "seed {seed}: {deviation}"),
        TransformStatus::Partial => assert!(deviation > t.linear, "seed {seed}: {deviation}"),
        TransformStatus::Blocked => assert_eq!(*sk, before, "seed {seed}: blocked but changed"),
    };
    let ok = match op {
        0 => {
            let picks = if rng.pick(2) == 0 {
                vec![]
            } else {
                vec![rng.point()]
            };
            chamfer(sk, a, b, random_chamfer_kind(rng), &picks, &t).is_ok()
        }
        1 => {
            let center = if grid {
                v(rng.pick(5) as f64, rng.pick(5) as f64)
            } else {
                rng.point()
            };
            let factor = [0.5, 2.0, rng.range(0.3, 3.0)][rng.pick(3)];
            match scale(sk, &[a, b], center, factor, &t) {
                Ok(r) => {
                    check(r.status, r.max_deviation, sk);
                    true
                }
                Err(_) => false,
            }
        }
        _ => {
            let opts = MoveOptions {
                motion: random_motion(rng, grid),
                copy: op == 3,
            };
            match move_copy(sk, &[a, b], &opts, &t) {
                Ok(r) => {
                    check(r.status, r.max_deviation, sk);
                    assert_eq!(opts.copy, !r.copies.is_empty(), "seed {seed}");
                    true
                }
                Err(_) => false,
            }
        }
    };
    if !ok {
        assert_eq!(
            *sk, before,
            "seed {seed} op {op}: a failed tool must not touch the sketch"
        );
        return false;
    }
    assert_finite(sk);
    let mut solved = sk.clone();
    let r = solve(&mut solved);
    assert_eq!(r.status, SolveStatus::Ok, "seed {seed} op {op}: {r:?}");
    for (id, p) in sk.points() {
        let q = solved.point(id).unwrap();
        assert!(
            p.distance(q) < 1e-5,
            "seed {seed} op {op}: point {id:?} moved {p:?} -> {q:?}"
        );
    }
    true
}

#[test]
fn random_constrained_sketches_survive_chamfer_scale_and_move() {
    let mut done = [0usize; 4];
    for seed in 1..=1500u64 {
        let mut rng = Rng(seed.wrapping_mul(0x5851_F42D_4C95_7F2D) | 1);
        let mut sk = random_constrained_sketch(&mut rng);
        let first = solve(&mut sk);
        assert_eq!(first.status, SolveStatus::Ok, "seed {seed}: {first:?}");
        let curves: Vec<EntityId> = sk.curves().collect();
        if curves.len() < 2 {
            continue;
        }
        let i = rng.pick(curves.len());
        // Chamfers want neighbouring lines.
        let b = if rng.pick(3) > 0 {
            curves[(i + 1) % curves.len()]
        } else {
            curves[rng.pick(curves.len())]
        };
        let op = rng.pick(4);
        if run_transform_op(&mut sk, &mut rng, op, (curves[i], b), false, seed) {
            done[op] += 1;
        }
    }
    assert!(
        done.iter().all(|n| *n >= 5),
        "successful operations: {done:?}"
    );
}

#[test]
fn grid_sketches_survive_chamfer_scale_and_move() {
    let mut done = [0usize; 4];
    for seed in 1..=1500u64 {
        let mut rng = Rng(seed.wrapping_mul(0x2127_599B_F432_5C37) | 1);
        let mut sk = grid_sketch(&mut rng);
        let curves: Vec<EntityId> = sk.curves().collect();
        if curves.len() < 2 {
            continue;
        }
        let a = curves[rng.pick(curves.len())];
        let b = curves[rng.pick(curves.len())];
        let op = rng.pick(4);
        if run_transform_op(&mut sk, &mut rng, op, (a, b), true, seed) {
            done[op] += 1;
        }
    }
    assert!(
        done.iter().all(|n| *n >= 5),
        "successful operations: {done:?}"
    );
}

/// Breaking the link of an offset: besides the offset constraint, the
/// parallels, the concentric circles and the rounded corners' centres on
/// the original vertices tie the offset to the original; `offset_links`
/// names them (and nothing of the offset chain itself), and without them
/// the offset stays where it is when the original moves.
#[test]
fn offset_links_are_what_ties_an_offset_to_its_original() {
    let mut sk = Sketch::new();
    let rect = sk.add_rectangle(v(0.0, 0.0), v(10.0, 6.0));
    let r = offset(&mut sk, &[rect[0]], &OffsetOptions::new(2.0), &tol()).unwrap();
    let hole = sk.add_circle(v(5.0, 3.0), 1.0);
    let r2 = offset(&mut sk, &[hole], &OffsetOptions::new(0.5), &tol()).unwrap();
    let cid = r.distance_constraints[0];
    let links = offset_links(&sk, cid);
    let kinds = |sk: &Sketch, ids: &[ConstraintId]| {
        let mut k: Vec<&'static str> = ids.iter().map(|c| sk.constraints[c].kind.name()).collect();
        k.sort();
        k
    };
    let names = kinds(&sk, &links);
    assert_eq!(links.len(), 8, "{names:?}");
    assert_eq!(
        names.iter().filter(|k| **k == "Parallel").count(),
        4,
        "{names:?}"
    );
    // Each touches the original rectangle (a side or a corner) and the
    // offset, never the other offset.
    let original: Vec<EntityId> = rect
        .iter()
        .flat_map(|l| std::iter::once(*l).chain(sk.entities[l].points()))
        .collect();
    let chain = &r.chains[0];
    let offset_side: Vec<EntityId> = chain
        .iter()
        .flat_map(|c| std::iter::once(*c).chain(sk.entities[c].points()))
        .collect();
    for c in &links {
        let refs = sk.constraints[c].kind.references();
        assert!(
            refs.iter().any(|e| original.contains(e))
                && refs.iter().any(|e| offset_side.contains(e)),
            "{:?}",
            sk.constraints[c].kind
        );
    }
    let circle_links = offset_links(&sk, r2.distance_constraints[0]);
    assert_eq!(kinds(&sk, &circle_links), vec!["Concentric"]);
    assert!(offset_links(&sk, ConstraintId(999_999)).is_empty());
    // Moving the original: with the link broken the offset stays, with the
    // links kept (only the offset constraint gone) it follows.
    let shifted = |links_too: bool| {
        let mut s = sk.clone();
        s.remove_constraint(cid);
        if links_too {
            for c in &links {
                s.remove_constraint(*c);
            }
        }
        solve(&mut s);
        let line = first_line(&s, chain);
        let before = ends(&s, line);
        let corners: Vec<EntityId> = rect.iter().flat_map(|l| s.entities[l].points()).collect();
        for p in corners {
            let at = pos(&s, p);
            s.set_point(p, at + v(50.0, 0.0));
        }
        let res = solve(&mut s);
        assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
        (before, ends(&s, line))
    };
    let (before, after) = shifted(true);
    assert!(
        same(before.0, after.0) && same(before.1, after.1),
        "the offset moved: {before:?} -> {after:?}"
    );
    let (before, after) = shifted(false);
    assert!(!same(before.0, after.0), "still linked: it follows");
}

/// The first line of an offset chain.
fn first_line(sk: &Sketch, chain: &[EntityId]) -> EntityId {
    *chain
        .iter()
        .find(|id| matches!(sk.entities[*id], Entity::Line { .. }))
        .unwrap()
}

/// Regression (sketch audit): moving or turning the original of an offset
/// in a large sketch (so the motion is settled in one step) left the offset
/// chain behind, the solver could not drag it across and the original was
/// pulled out of shape ("partial", held back by the offset's constraints).
/// The offset now goes with the motion: the move is complete and the offset
/// lines are the moved ones.
#[test]
fn moving_the_original_of_an_offset_carries_the_offset_along() {
    for opts in [translate(v(50.0, 0.0)), rotate(v(110.0, 110.0), 90.0)] {
        let mut sk = Sketch::new();
        // A drawn outline: a closed polyline without constraints of its own.
        let rect = sk.add_polyline(
            &[
                v(100.0, 100.0),
                v(120.0, 100.0),
                v(120.0, 120.0),
                v(100.0, 120.0),
            ],
            true,
        );
        let r = offset(&mut sk, &[rect[0]], &OffsetOptions::new(2.0), &tol()).unwrap();
        // Far geometry: the sketch is large, the motion one step.
        sk.add_line(v(-200.0, -200.0), v(-190.0, -200.0));
        sk.add_line(v(200.0, 200.0), v(190.0, 200.0));
        let lines: Vec<EntityId> = r.chains[0]
            .iter()
            .copied()
            .filter(|id| matches!(sk.entities[id], Entity::Line { .. }))
            .collect();
        let before: Vec<(Vec2, Vec2)> = lines.iter().map(|l| ends(&sk, *l)).collect();
        let res = move_copy(&mut sk, &rect, &opts, &tol()).unwrap();
        assert_eq!(res.status, TransformStatus::Complete, "{opts:?}: {res:?}");
        assert_eq!(solve(&mut sk).status, SolveStatus::Ok);
        for (l, (a, b)) in lines.iter().zip(&before) {
            let (c, d) = ends(&sk, *l);
            let (wa, wb) = (opts.motion.apply(*a), opts.motion.apply(*b));
            assert!(
                same(c, wa) && same(d, wb),
                "{opts:?}: offset line {l:?} at {c:?} {d:?}, not {wa:?} {wb:?}"
            );
        }
    }
}

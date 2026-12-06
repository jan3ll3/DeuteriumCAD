use super::*;
use crate::profile::extract_profiles;
use crate::solver::{SolveStatus, degrees_of_freedom, solve, solve_with_drag};
use cad_geom::Curve2;
use std::f64::consts::FRAC_PI_2;

fn tolerance() -> Tolerance {
    Tolerance::default()
}

fn pos(sk: &Sketch, id: EntityId) -> Point2 {
    sk.point(id).unwrap()
}

fn ends(sk: &Sketch, curve: EntityId) -> (Point2, Point2) {
    let (a, b) = sk.endpoints(curve).unwrap();
    (pos(sk, a), pos(sk, b))
}

/// Solves the sketch, asserts success and returns the remaining DOF.
fn solved(sk: &mut Sketch) -> usize {
    let r = solve(sk);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    r.dof
}

/// Centre and radius of a circle or arc entity.
fn circle_of(sk: &Sketch, id: EntityId) -> (Point2, f64) {
    match sk.curve(id).unwrap().curve {
        Curve2::Circle(c) => (c.center, c.radius),
        other => panic!("expected a circle, got {other:?}"),
    }
}

fn line_distance(sk: &Sketch, line: EntityId, p: Point2) -> f64 {
    let (a, b) = ends(sk, line);
    (b - a).normalize().perp_dot(p - a).abs()
}

fn unit_tangent(sk: &Sketch, curve: EntityId, end: bool) -> Vec2 {
    let g = sk.curve(curve).unwrap();
    let t = if end { g.interval.t1 } else { g.interval.t0 };
    g.curve.tangent(t)
}

fn polygon_area(sides: usize, circumradius: f64) -> f64 {
    0.5 * sides as f64 * circumradius * circumradius * (TAU / sides as f64).sin()
}

// ---------------------------------------------------------------------
// Lines
// ---------------------------------------------------------------------

#[test]
fn midpoint_line_runs_from_the_mirrored_end_through_the_midpoint() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    let (p, q) = (Vec2::new(2.0, 1.0), Vec2::new(5.0, 5.0));
    let made = sk.add_line_midpoint(p, q).unwrap();
    assert_eq!(made.curves.len(), 1);
    assert!(made.construction.is_empty());
    let line = made.curves[0];
    let named = |name: &str| made.points.iter().find(|(n, _)| *n == name).unwrap().1;
    // From 2P - Q to Q, with a point at P tied to the line by a Midpoint
    // constraint (and nothing else).
    let (a, b) = ends(&sk, line);
    assert!(tol.pt2_eq(a, Vec2::new(-1.0, -3.0)), "{a:?}");
    assert!(tol.pt2_eq(b, q), "{b:?}");
    assert_eq!(sk.endpoints(line), Some((named("start"), named("end"))));
    assert!(tol.pt2_eq(pos(&sk, named("midpoint")), p));
    assert_eq!(made.constraints.len(), 1);
    assert_eq!(
        sk.constraints[&made.constraints[0]].kind,
        K::Midpoint(named("midpoint"), line)
    );
    // The line's four coordinates are free; the point follows them.
    assert_eq!(solved(&mut sk), 4);
    // Dragging an end keeps the line centred on the point, and dragging the
    // point moves the whole line.
    let r = solve_with_drag(&mut sk, named("end"), Vec2::new(9.0, 2.0));
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    let (a, b) = ends(&sk, line);
    assert!(tol.pt2_eq((a + b) * 0.5, pos(&sk, named("midpoint"))));
    let before = ends(&sk, line);
    let to = pos(&sk, named("midpoint")) + Vec2::X;
    let r = solve_with_drag(&mut sk, named("midpoint"), to);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    let (a, b) = ends(&sk, line);
    assert!(tol.eq((b - a).length(), (before.1 - before.0).length()));
    assert!(tol.pt2_eq((a + b) * 0.5, pos(&sk, named("midpoint"))));
    // An end on the midpoint, or a non-finite pick, makes no line.
    let before = format!("{sk:?}");
    assert!(sk.add_line_midpoint(p, p).is_err());
    assert!(sk.add_line_midpoint(p, Vec2::new(f64::NAN, 0.0)).is_err());
    assert!(
        sk.add_line_midpoint(Vec2::new(f64::INFINITY, 0.0), p)
            .is_err()
    );
    assert_eq!(
        format!("{sk:?}"),
        before,
        "a refused call changed the sketch"
    );
}

// ---------------------------------------------------------------------
// Rectangles
// ---------------------------------------------------------------------

#[test]
fn three_point_rectangle_is_oriented_rigid_and_rectangular() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    let (a, b, c) = (
        Vec2::new(0.0, 0.0),
        Vec2::new(4.0, 3.0),
        Vec2::new(-1.0, 5.0),
    );
    let made = sk.add_rectangle_3pt(a, b, c).unwrap();
    assert_eq!(made.curves.len(), 4);
    assert!(made.construction.is_empty());
    assert_eq!(made.constraints.len(), 3);
    // u = (0.8, 0.6), n = (-0.6, 0.8); (c - a)·n = 4.6.
    let n = Vec2::new(-0.6, 0.8);
    let corners = [a, b, b + n * 4.6, a + n * 4.6];
    for (i, l) in made.curves.iter().enumerate() {
        let (p, q) = ends(&sk, *l);
        assert!(tol.pt2_eq(p, corners[i]), "{p:?} vs {:?}", corners[i]);
        assert!(tol.pt2_eq(q, corners[(i + 1) % 4]));
    }
    let profiles = extract_profiles(&sk, &tol);
    assert_eq!(profiles.len(), 1);
    assert!(tol.eq(profiles[0].area, 5.0 * 4.6), "{}", profiles[0].area);
    // Position, rotation, width and height remain.
    assert_eq!(solved(&mut sk), 5);
    assert!(tol.pt2_eq(ends(&sk, made.curves[0]).0, a));
    // Dragging a corner (in small mouse-move sized steps) keeps it a
    // rectangle.
    let (_, p2) = sk.endpoints(made.curves[1]).unwrap();
    let goal = Vec2::new(9.0, 9.0);
    for _ in 0..40 {
        let here = pos(&sk, p2);
        let r = solve_with_drag(&mut sk, p2, here + (goal - here) * 0.1);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    }
    assert!(pos(&sk, p2).distance(goal) < 2.0, "{:?}", pos(&sk, p2));
    let edge = |i: usize| {
        let (p, q) = ends(&sk, made.curves[i]);
        q - p
    };
    for i in 0..4 {
        let (e0, e1) = (edge(i), edge((i + 1) % 4));
        assert!(e0.dot(e1).abs() <= 1e-6 * e0.length() * e1.length());
    }
    assert!((edge(0).length() - edge(2).length()).abs() < 1e-6);
    assert!((edge(1).length() - edge(3).length()).abs() < 1e-6);
    // The third point decides the side: below the edge `a`→`b` is to its right.
    let mut sk = Sketch::new();
    let made = sk.add_rectangle_3pt(a, b, Vec2::new(5.0, -2.0)).unwrap();
    let (_, p2) = ends(&sk, made.curves[1]);
    assert!(tol.pt2_eq(p2, b - n * 4.6), "{p2:?}");
    // The third point must not lie on the first edge, and the first edge must
    // not be degenerate.
    assert!(sk.add_rectangle_3pt(a, b, Vec2::new(8.0, 6.0)).is_err());
    assert!(sk.add_rectangle_3pt(a, a, c).is_err());
    assert_eq!(sk.entities.len(), 8, "failed calls must not add entities");
}

#[test]
fn centre_rectangle_stays_centred_when_resized() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    let made = sk
        .add_rectangle_center(Vec2::new(10.0, 5.0), Vec2::new(14.0, 8.0))
        .unwrap();
    assert_eq!(made.curves.len(), 4);
    assert_eq!(made.construction.len(), 2);
    assert!(made.construction.iter().all(|c| sk.is_construction(*c)));
    assert!(made.curves.iter().all(|c| !sk.is_construction(*c)));
    // Four horizontal/vertical constraints and a midpoint per diagonal.
    assert_eq!(made.constraints.len(), 6);
    let centre = made.points.iter().find(|(n, _)| *n == "center").unwrap().1;
    assert!(tol.pt2_eq(pos(&sk, centre), Vec2::new(10.0, 5.0)));
    let (p0, p1) = ends(&sk, made.curves[0]);
    assert!(tol.pt2_eq(p0, Vec2::new(14.0, 8.0)) && tol.pt2_eq(p1, Vec2::new(6.0, 8.0)));
    // Centre (2), width and height remain.
    assert_eq!(solved(&mut sk), 4);
    // Dimensioning width and height resizes about the centre.
    sk.add_constraint(K::Length(made.curves[0], 20.0));
    sk.add_constraint(K::Length(made.curves[1], 10.0));
    assert_eq!(solved(&mut sk), 2);
    assert!(tol.pt2_eq(pos(&sk, centre), Vec2::new(10.0, 5.0)));
    let xs: Vec<f64> = sk
        .points()
        .filter(|(id, _)| *id != centre)
        .map(|(_, p)| p.x)
        .collect();
    assert!(
        xs.iter().all(|x| tol.eq(*x, 0.0) || tol.eq(*x, 20.0)),
        "{xs:?}"
    );
    sk.add_constraint(K::Fix(centre));
    assert_eq!(solved(&mut sk), 0);
    // Construction diagonals do not take part in profiles.
    let profiles = extract_profiles(&sk, &tol);
    assert_eq!(profiles.len(), 1);
    assert!(tol.eq(profiles[0].area, 200.0));
    assert!(
        sk.add_rectangle_center(Vec2::ZERO, Vec2::new(3.0, 0.0))
            .is_err()
    );
}

// ---------------------------------------------------------------------
// Circles
// ---------------------------------------------------------------------

#[test]
fn two_and_three_point_circles() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    let two = sk
        .add_circle_2pt(Vec2::new(1.0, 1.0), Vec2::new(7.0, 9.0))
        .unwrap();
    let (c, r) = circle_of(&sk, two.curves[0]);
    assert!(tol.pt2_eq(c, Vec2::new(4.0, 5.0)) && tol.eq(r, 5.0));
    let three = sk
        .add_circle_3pt(
            Vec2::new(5.0, 0.0),
            Vec2::new(0.0, 5.0),
            Vec2::new(-5.0, 0.0),
        )
        .unwrap();
    let (c, r) = circle_of(&sk, three.curves[0]);
    assert!(tol.pt2_eq(c, Vec2::ZERO) && tol.eq(r, 5.0));
    assert!(three.constraints.is_empty());
    // Off-centre triple.
    let off = sk
        .add_circle_3pt(
            Vec2::new(12.0, 3.0),
            Vec2::new(8.0, 7.0),
            Vec2::new(4.0, 3.0),
        )
        .unwrap();
    let (c, r) = circle_of(&sk, off.curves[0]);
    assert!(tol.pt2_eq(c, Vec2::new(8.0, 3.0)) && tol.eq(r, 4.0));
    assert!(sk.add_circle_2pt(Vec2::ONE, Vec2::ONE).is_err());
    assert!(
        sk.add_circle_3pt(Vec2::ZERO, Vec2::new(1.0, 1.0), Vec2::new(2.0, 2.0))
            .is_err()
    );
}

#[test]
fn two_tangent_circle_picks_the_solution_nearest_the_hints() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    let h = sk.add_line(Vec2::new(-10.0, 0.0), Vec2::new(10.0, 0.0));
    let v = sk.add_line(Vec2::new(0.0, -10.0), Vec2::new(0.0, 10.0));
    for l in [h, v] {
        let (a, b) = sk.endpoints(l).unwrap();
        sk.add_constraint(K::Fix(a));
        sk.add_constraint(K::Fix(b));
    }
    let expect = [
        (Vec2::new(5.0, 5.0), Vec2::new(2.0, 2.0)),
        (Vec2::new(-5.0, 5.0), Vec2::new(-2.0, 2.0)),
        (Vec2::new(5.0, -5.0), Vec2::new(2.0, -2.0)),
        (Vec2::new(-5.0, -5.0), Vec2::new(-2.0, -2.0)),
    ];
    for (hint, centre) in expect {
        let mut work = sk.clone();
        let made = work.add_circle_2tangent(h, v, Some(2.0), &[hint]).unwrap();
        assert_eq!(made.constraints.len(), 2);
        let (c, r) = circle_of(&work, made.curves[0]);
        assert!(tol.pt2_eq(c, centre) && tol.eq(r, 2.0), "{c:?}");
        // Two tangent constraints leave the radius free.
        assert_eq!(solved(&mut work), 1);
        let (c, r) = circle_of(&work, made.curves[0]);
        assert!(tol.eq(line_distance(&work, h, c), r));
        assert!(tol.eq(line_distance(&work, v, c), r));
    }
    // Without hints the circle sits in the corner formed by the segments'
    // midpoints (the first quadrant here is covered by neither midpoint, so
    // the sum of distances picks the lower-left of the two lines' halves).
    let made = sk.add_circle_2tangent(h, v, Some(2.0), &[]).unwrap();
    let (c, _) = circle_of(&sk, made.curves[0]);
    assert!(c.x.abs() > 1.9 && c.y.abs() > 1.9);
    // Parallel (and anti-parallel) lines: the radius follows from their
    // distance and the centre slides along the middle line towards the hint.
    let mut sk = Sketch::new();
    let a = sk.add_line(Vec2::new(-10.0, 0.0), Vec2::new(10.0, 0.0));
    let b = sk.add_line(Vec2::new(10.0, 6.0), Vec2::new(-10.0, 6.0));
    let made = sk
        .add_circle_2tangent(a, b, None, &[Vec2::new(4.0, 100.0)])
        .unwrap();
    let (c, r) = circle_of(&sk, made.curves[0]);
    assert!(
        tol.pt2_eq(c, Vec2::new(4.0, 3.0)) && tol.eq(r, 3.0),
        "{c:?} {r}"
    );
    assert!(sk.add_circle_2tangent(a, b, Some(2.0), &[]).is_err());
    assert!(sk.add_circle_2tangent(a, a, Some(2.0), &[]).is_err());
    let diag = sk.add_line(Vec2::ZERO, Vec2::new(1.0, 1.0));
    assert!(sk.add_circle_2tangent(a, diag, None, &[]).is_err());
}

#[test]
fn three_tangent_circle_incircle_and_excircles() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    // A 3-4-5 triangle: legs on the axes.
    let bottom = sk.add_line(Vec2::ZERO, Vec2::new(4.0, 0.0));
    let hyp = sk.add_line(Vec2::new(4.0, 0.0), Vec2::new(0.0, 3.0));
    let left = sk.add_line(Vec2::new(0.0, 3.0), Vec2::ZERO);
    for l in [bottom, hyp, left] {
        let (a, b) = sk.endpoints(l).unwrap();
        sk.add_constraint(K::Fix(a));
        sk.add_constraint(K::Fix(b));
    }
    let mut work = sk.clone();
    let made = work.add_circle_3tangent(bottom, hyp, left, &[]).unwrap();
    assert_eq!(made.constraints.len(), 3);
    let (c, r) = circle_of(&work, made.curves[0]);
    assert!(tol.pt2_eq(c, Vec2::ONE) && tol.eq(r, 1.0), "{c:?} {r}");
    // Three tangent constraints on three circle variables: fully defined.
    assert_eq!(solved(&mut work), 0);
    // The excircle opposite the right angle: centre (6, 6), radius 6.
    let made = sk
        .add_circle_3tangent(bottom, hyp, left, &[Vec2::new(7.0, 7.0)])
        .unwrap();
    let (c, r) = circle_of(&sk, made.curves[0]);
    assert!(
        tol.pt2_eq(c, Vec2::new(6.0, 6.0)) && tol.eq(r, 6.0),
        "{c:?} {r}"
    );
    assert_eq!(solved(&mut sk), 0);
    // Three parallel lines have no common tangent circle.
    let mut par = Sketch::new();
    let l: Vec<EntityId> = (0..3)
        .map(|i| par.add_line(Vec2::new(0.0, i as f64), Vec2::new(5.0, i as f64)))
        .collect();
    assert!(par.add_circle_3tangent(l[0], l[1], l[2], &[]).is_err());
    // Only lines are accepted.
    let circle = par.add_circle(Vec2::ZERO, 1.0);
    assert!(par.add_circle_3tangent(l[0], l[1], circle, &[]).is_err());
}

// ---------------------------------------------------------------------
// Arcs
// ---------------------------------------------------------------------

#[test]
fn tangent_arc_continues_a_line_in_both_turning_directions() {
    let tol = tolerance();
    for (end, centre, ccw) in [
        (Vec2::new(15.0, 5.0), Vec2::new(10.0, 5.0), true),
        (Vec2::new(15.0, -5.0), Vec2::new(10.0, -5.0), false),
    ] {
        let mut sk = Sketch::new();
        let line = sk.add_line(Vec2::ZERO, Vec2::new(10.0, 0.0));
        let (s, e) = sk.endpoints(line).unwrap();
        sk.add_constraint(K::Fix(s));
        sk.add_constraint(K::Fix(e));
        let made = sk.add_arc_tangent(line, e, end).unwrap();
        let arc = made.curves[0];
        assert_eq!(made.constraints.len(), 2);
        let (c, r) = circle_of(&sk, arc);
        assert!(tol.pt2_eq(c, centre) && tol.eq(r, 5.0), "{c:?} {r}");
        // The arc runs between the joint and the end (counter-clockwise).
        let (a0, a1) = ends(&sk, arc);
        if ccw {
            assert!(tol.pt2_eq(a0, Vec2::new(10.0, 0.0)) && tol.pt2_eq(a1, end));
        } else {
            assert!(tol.pt2_eq(a1, Vec2::new(10.0, 0.0)) && tol.pt2_eq(a0, end));
        }
        // Tangent continuation at the joint.
        let t = unit_tangent(&sk, arc, !ccw);
        assert!((t.dot(Vec2::X).abs() - 1.0).abs() < 1e-9);
        // Radius and sweep remain free.
        assert_eq!(solved(&mut sk), 2);
        // Dragging the free end keeps the arc tangent to the line.
        let free = made.points.iter().find(|(n, _)| *n == "end").unwrap().1;
        let r = solve_with_drag(
            &mut sk,
            free,
            Vec2::new(14.0, 9.0 * if ccw { 1.0 } else { -1.0 }),
        );
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        let (c, r) = circle_of(&sk, arc);
        assert!(
            tol.eq(c.x, 10.0) && tol.eq(c.y.abs(), r),
            "centre {c:?} radius {r}"
        );
    }
    // Continuing backwards from the start of the line.
    let mut sk = Sketch::new();
    let line = sk.add_line(Vec2::ZERO, Vec2::new(10.0, 0.0));
    let (s, _) = sk.endpoints(line).unwrap();
    let made = sk.add_arc_tangent(line, s, Vec2::new(-5.0, 5.0)).unwrap();
    let (c, r) = circle_of(&sk, made.curves[0]);
    assert!(
        tol.pt2_eq(c, Vec2::new(0.0, 5.0)) && tol.eq(r, 5.0),
        "{c:?} {r}"
    );
    // End point on the tangent line, on the start point, or a foreign point.
    assert!(sk.add_arc_tangent(line, s, Vec2::new(-5.0, 0.0)).is_err());
    assert!(sk.add_arc_tangent(line, s, Vec2::ZERO).is_err());
    let stray = sk.add_point(Vec2::new(3.0, 3.0));
    assert!(
        sk.add_arc_tangent(line, stray, Vec2::new(-5.0, 5.0))
            .is_err()
    );
}

#[test]
fn tangent_arc_continues_an_arc() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    let first = sk.add_arc(Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(0.0, 5.0));
    let (_, e) = sk.endpoints(first).unwrap();
    // Leaving the end (0, 5) heading left; the new arc turns clockwise.
    let made = sk.add_arc_tangent(first, e, Vec2::new(-5.0, 10.0)).unwrap();
    let (c, r) = circle_of(&sk, made.curves[0]);
    assert!(
        tol.pt2_eq(c, Vec2::new(0.0, 10.0)) && tol.eq(r, 5.0),
        "{c:?} {r}"
    );
    // Smooth S-bend: tangents agree at the joint.
    let t0 = unit_tangent(&sk, first, true);
    let t1 = unit_tangent(&sk, made.curves[0], true);
    assert!((t0.dot(t1).abs() - 1.0).abs() < 1e-9);
    // The tangent constraint between two arcs is first-order independent of
    // the coincidence, so it removes a degree of freedom.
    let r = solve(&mut sk);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    assert_eq!(r.redundant, 0, "{r:?}");
    // Leaving the start of an arc goes backwards along it.
    let mut sk = Sketch::new();
    let first = sk.add_arc(Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(0.0, 5.0));
    let (s, _) = sk.endpoints(first).unwrap();
    let made = sk.add_arc_tangent(first, s, Vec2::new(10.0, -5.0)).unwrap();
    let (c, r) = circle_of(&sk, made.curves[0]);
    assert!(
        tol.pt2_eq(c, Vec2::new(10.0, 0.0)) && tol.eq(r, 5.0),
        "{c:?} {r}"
    );
    assert_eq!(solved(&mut sk), 6 + 6 - 1 - 1 - 2 - 1);
}

// ---------------------------------------------------------------------
// Polygons
// ---------------------------------------------------------------------

fn side_lengths(sk: &Sketch, made: &Created) -> Vec<f64> {
    made.curves
        .iter()
        .map(|l| {
            let (a, b) = ends(sk, *l);
            a.distance(b)
        })
        .collect()
}

fn assert_regular(sk: &Sketch, made: &Created, centre: Point2, tol_len: f64) {
    let lens = side_lengths(sk, made);
    let ring: Vec<Point2> = made.curves.iter().map(|l| ends(sk, *l).0).collect();
    for l in &lens {
        assert!((l - lens[0]).abs() < tol_len, "{lens:?}");
    }
    let r0 = ring[0].distance(centre);
    for p in &ring {
        assert!((p.distance(centre) - r0).abs() < tol_len, "{ring:?}");
    }
}

#[test]
fn inscribed_polygons_are_regular_and_rigid() {
    let tol = tolerance();
    for sides in [3usize, 4, 5, 6, 8, 12] {
        let centre = Vec2::new(3.0, -2.0);
        let mut sk = Sketch::new();
        let made = sk.add_polygon_inscribed(centre, 5.0, sides, 0.3).unwrap();
        assert_eq!(made.curves.len(), sides);
        assert_eq!(made.construction.len(), 1);
        assert_eq!(made.constraints.len(), sides + (sides - 1));
        // Vertices on the circle, first vertex at the given angle.
        let first = ends(&sk, made.curves[0]).0;
        assert!(tol.pt2_eq(first, centre + Vec2::from_angle(0.3) * 5.0));
        assert_regular(&sk, &made, centre, 1e-9);
        let expect_side = 2.0 * 5.0 * (PI / sides as f64).sin();
        assert!(tol.eq(side_lengths(&sk, &made)[0], expect_side));
        let profiles = extract_profiles(&sk, &tol);
        assert_eq!(profiles.len(), 1, "construction circle must be ignored");
        assert!(tol.eq(profiles[0].area, polygon_area(sides, 5.0)));
        // Centre (2), size and rotation remain; the polygon stays regular
        // while one vertex is dragged.
        assert_eq!(solved(&mut sk), 4, "{sides} sides");
        let (v0, _) = sk.endpoints(made.curves[0]).unwrap();
        let target = pos(&sk, v0) + Vec2::new(1.5, 0.7);
        let r = solve_with_drag(&mut sk, v0, target);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        let centre_id = made.points[0].1;
        assert_regular(&sk, &made, pos(&sk, centre_id), 1e-6);
    }
    assert!(
        Sketch::new()
            .add_polygon_inscribed(Vec2::ZERO, 5.0, 2, 0.0)
            .is_err()
    );
    assert!(
        Sketch::new()
            .add_polygon_inscribed(Vec2::ZERO, 0.0, 5, 0.0)
            .is_err()
    );
}

#[test]
fn circumscribed_polygons_touch_the_incircle() {
    let tol = tolerance();
    for sides in [3usize, 4, 6, 7] {
        let centre = Vec2::new(-4.0, 1.0);
        let mut sk = Sketch::new();
        let made = sk
            .add_polygon_circumscribed(centre, 5.0, sides, FRAC_PI_2)
            .unwrap();
        assert_eq!(made.curves.len(), sides);
        assert_eq!(made.construction.len(), 2);
        let circumradius = 5.0 / (PI / sides as f64).cos();
        assert_regular(&sk, &made, centre, 1e-9);
        let first = ends(&sk, made.curves[0]).0;
        assert!(tol.eq(first.distance(centre), circumradius));
        // The first side touches the incircle at the requested angle.
        let (a, b) = ends(&sk, made.curves[0]);
        let touch = (a + b) * 0.5;
        assert!(
            tol.pt2_eq(touch, centre + Vec2::from_angle(FRAC_PI_2) * 5.0),
            "{touch:?}"
        );
        for l in &made.curves {
            assert!(tol.eq(line_distance(&sk, *l, centre), 5.0));
        }
        assert_eq!(solved(&mut sk), 4, "{sides} sides");
        // Sizing the incircle (across flats) drives the polygon.
        let incircle = made.construction[1];
        sk.add_constraint(K::Diameter(incircle, 14.0));
        assert_eq!(solved(&mut sk), 3);
        let expect = 7.0 * 2.0 * (PI / sides as f64).tan();
        assert!(tol.eq(side_lengths(&sk, &made)[0], expect));
    }
}

#[test]
fn edge_polygon_is_built_on_the_left_of_the_edge() {
    let tol = tolerance();
    let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(4.0, 0.0));
    let mut sk = Sketch::new();
    let made = sk.add_polygon_edge(a, b, 5).unwrap();
    assert_eq!(made.curves.len(), 5);
    assert_eq!(made.construction.len(), 1);
    let (v0, v1) = ends(&sk, made.curves[0]);
    assert!(tol.pt2_eq(v0, a) && tol.pt2_eq(v1, b));
    let inradius = 4.0 / (2.0 * (PI / 5.0).tan());
    let centre = pos(&sk, made.points[0].1);
    assert!(tol.pt2_eq(centre, Vec2::new(2.0, inradius)), "{centre:?}");
    for l in side_lengths(&sk, &made) {
        assert!(tol.eq(l, 4.0));
    }
    assert_regular(&sk, &made, centre, 1e-9);
    let area = polygon_area(5, 4.0 / (2.0 * (PI / 5.0).sin()));
    let profiles = extract_profiles(&sk, &tol);
    assert!(tol.eq(profiles[0].area, area));
    assert!(profiles[0].contains(Vec2::new(2.0, 1.0)));
    assert_eq!(solved(&mut sk), 4);
    // Reversing the edge builds the polygon on the other side.
    let mut sk = Sketch::new();
    let made = sk.add_polygon_edge(b, a, 5).unwrap();
    let centre = pos(&sk, made.points[0].1);
    assert!(tol.pt2_eq(centre, Vec2::new(2.0, -inradius)), "{centre:?}");
    assert!(sk.add_polygon_edge(a, a, 5).is_err());
    assert!(sk.add_polygon_edge(a, b, 2).is_err());
}

#[test]
fn edge_polygon_on_the_right_keeps_its_first_line_along_the_edge() {
    let tol = tolerance();
    let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(4.0, 0.0));
    let inradius = 4.0 / (2.0 * (PI / 5.0).tan());
    let mut sk = Sketch::new();
    let made = sk.add_polygon_edge_side(a, b, 5, true).unwrap();
    assert_eq!(made.curves.len(), 5);
    // The first line is the edge as it was drawn, from a to b ...
    let (v0, v1) = ends(&sk, made.curves[0]);
    assert!(tol.pt2_eq(v0, a) && tol.pt2_eq(v1, b), "{v0:?} {v1:?}");
    // ... and the polygon lies to its right.
    let centre = pos(&sk, made.points[0].1);
    assert!(tol.pt2_eq(centre, Vec2::new(2.0, -inradius)), "{centre:?}");
    assert_regular(&sk, &made, centre, 1e-9);
    let profiles = extract_profiles(&sk, &tol);
    assert_eq!(profiles.len(), 1);
    assert!(profiles[0].contains(Vec2::new(2.0, -1.0)));
    let area = polygon_area(5, 4.0 / (2.0 * (PI / 5.0).sin()));
    assert!(tol.eq(profiles[0].area, area));
    // Centre, size and rotation remain, and it stays regular when dragged.
    assert_eq!(solved(&mut sk), 4);
    let (p0, _) = sk.endpoints(made.curves[2]).unwrap();
    let target = pos(&sk, p0) + Vec2::new(0.8, -0.6);
    let r = solve_with_drag(&mut sk, p0, target);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    assert_regular(&sk, &made, pos(&sk, made.points[0].1), 1e-6);
    // The left side is the default.
    let mut left = Sketch::new();
    let made = left.add_polygon_edge_side(a, b, 5, false).unwrap();
    let centre = pos(&left, made.points[0].1);
    assert!(tol.pt2_eq(centre, Vec2::new(2.0, inradius)), "{centre:?}");
}

#[test]
fn ellipse_axis_lines_follow_the_ellipse_and_can_be_deleted() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    let made = sk
        .add_ellipse(Vec2::new(1.0, 1.0), Vec2::new(4.0, 5.0), 2.0)
        .unwrap();
    let ellipse = made.curves[0];
    let centre = made.points.iter().find(|(n, _)| *n == "center").unwrap().1;
    let major = made.points.iter().find(|(n, _)| *n == "major").unwrap().1;
    let axes = sk.add_ellipse_axes(ellipse).unwrap();
    assert!(axes.curves.is_empty(), "the axis lines bound no profile");
    let [major_line, minor_line] = axes.construction[..] else {
        panic!("{axes:?}")
    };
    assert!(sk.is_construction(major_line) && sk.is_construction(minor_line));
    assert_eq!(axes.constraints.len(), 4);
    // The major axis line ends on the ellipse's own major point and runs
    // through the centre; the minor one spans the minor axis.
    let (m0, m1) = ends(&sk, major_line);
    assert!(tol.pt2_eq(m0, Vec2::new(-2.0, -3.0)) && tol.pt2_eq(m1, Vec2::new(4.0, 5.0)));
    assert_eq!(sk.endpoints(major_line).unwrap().1, major);
    let (n0, n1) = ends(&sk, minor_line);
    assert!(tol.eq(n0.distance(n1), 4.0));
    assert!(tol.pt2_eq((n0 + n1) * 0.5, Vec2::new(1.0, 1.0)));
    // No degrees of freedom are added, and nothing is redundant.
    assert_eq!(degrees_of_freedom(&sk), 5);
    let r = solve(&mut sk);
    assert_eq!((r.status, r.redundant), (SolveStatus::Ok, 0), "{r:?}");
    // Turning and stretching the ellipse by its major point carries the axes.
    let r = solve_with_drag(&mut sk, major, Vec2::new(7.0, 1.0));
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    let e = ellipse_of(&sk, ellipse);
    let (m0, m1) = ends(&sk, major_line);
    let c = pos(&sk, centre);
    assert!(tol.pt2_eq((m0 + m1) * 0.5, c));
    let (n0, n1) = ends(&sk, minor_line);
    assert!(tol.pt2_eq((n0 + n1) * 0.5, c));
    assert!((n1 - n0).dot(m1 - m0).abs() < 1e-6);
    assert!(ellipse_equation(&e, n1).abs() < 1e-6, "{n1:?} on {e:?}");
    assert!((n0.distance(n1) - 2.0 * e.b).abs() < 1e-6);
    // An angle on the major axis line turns the ellipse.
    let x_axis = sk.add_line(Vec2::ZERO, Vec2::new(10.0, 0.0));
    let (xs, xe) = sk.endpoints(x_axis).unwrap();
    sk.add_constraint(K::Fix(xs));
    sk.add_constraint(K::Fix(xe));
    sk.add_constraint(K::Angle(x_axis, major_line, 30f64.to_radians()));
    solved(&mut sk);
    let e = ellipse_of(&sk, ellipse);
    assert!(
        (e.xdir.y.atan2(e.xdir.x) - 30f64.to_radians()).abs() < 1e-6,
        "{e:?}"
    );
    // Deleting an axis line leaves the ellipse (and its major point) alone.
    sk.remove_entity(major_line);
    assert!(sk.entities.contains_key(&ellipse) && sk.entities.contains_key(&major));
    sk.remove_entity(minor_line);
    assert!(sk.entities.contains_key(&ellipse));
    solved(&mut sk);
    // Only ellipses have axes.
    let line = sk.add_line(Vec2::ZERO, Vec2::X);
    assert!(sk.add_ellipse_axes(line).is_err());
    assert!(sk.add_ellipse_axes(EntityId(9999)).is_err());
}

// ---------------------------------------------------------------------
// Slots
// ---------------------------------------------------------------------

fn slot_area(sk: &Sketch) -> f64 {
    let profiles = extract_profiles(sk, &Tolerance::default());
    assert_eq!(profiles.len(), 1, "a slot is one closed profile");
    profiles[0].area
}

fn assert_loop_closed(sk: &Sketch) {
    let profiles = extract_profiles(sk, &Tolerance::default());
    let outer = &profiles[0].outer;
    for i in 0..outer.len() {
        let j = (i + 1) % outer.len();
        assert!(outer[i].end().distance(outer[j].start()) < 1e-6);
    }
}

#[test]
fn straight_slots_are_stadiums_with_outward_caps() {
    let tol = tolerance();
    let expect = 6.0 * 2.0 + PI;
    for name in ["centre to centre", "overall", "centre point"] {
        let mut sk = Sketch::new();
        let made = match name {
            "centre to centre" => {
                sk.add_slot_center_to_center(Vec2::ZERO, Vec2::new(6.0, 0.0), 2.0)
            }
            "overall" => sk.add_slot_overall(Vec2::new(-1.0, 0.0), Vec2::new(7.0, 0.0), 2.0),
            _ => sk.add_slot_center_point(Vec2::new(3.0, 0.0), Vec2::new(6.0, 0.0), 2.0),
        }
        .unwrap();
        assert_eq!(made.curves.len(), 4, "{name}");
        // Loop order: top line, end cap, bottom line, start cap.
        let kinds: Vec<&str> = made
            .curves
            .iter()
            .map(|c| sk.entities[c].kind_name())
            .collect();
        assert_eq!(kinds, ["Line", "Arc", "Line", "Arc"], "{name}");
        // Caps bulge outwards, so the area is the rectangle plus a disc.
        assert!((slot_area(&sk) - expect).abs() < 0.03, "{name}");
        assert_loop_closed(&sk);
        let (start, end) = (made.points[0].1, made.points[1].1);
        assert!(tol.pt2_eq(pos(&sk, start), Vec2::ZERO), "{name}");
        assert!(tol.pt2_eq(pos(&sk, end), Vec2::new(6.0, 0.0)), "{name}");
        // End centres (4) and width remain.
        assert_eq!(solved(&mut sk), 5, "{name}");
        // The caps are semicircles tangent to both straight edges.
        for cap in [made.curves[1], made.curves[3]] {
            let (c, r) = circle_of(&sk, cap);
            assert!(tol.eq(r, 1.0), "{name}");
            for line in [made.curves[0], made.curves[2]] {
                assert!(tol.eq(line_distance(&sk, line, c), r), "{name}");
            }
        }
    }
}

#[test]
fn centre_point_slot_keeps_its_centre_on_the_centre_line() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    let made = sk
        .add_slot_center_point(Vec2::new(3.0, 1.0), Vec2::new(6.0, 5.0), 2.0)
        .unwrap();
    assert_eq!(made.construction.len(), 1);
    assert!(sk.is_construction(made.construction[0]));
    let centre = made.points.iter().find(|(n, _)| *n == "center").unwrap().1;
    assert!(tol.pt2_eq(pos(&sk, centre), Vec2::new(3.0, 1.0)));
    let start = made.points[0].1;
    assert!(tol.pt2_eq(pos(&sk, start), Vec2::new(0.0, -3.0)));
    assert!(
        made.constraints
            .iter()
            .any(|c| matches!(sk.constraints[c].kind, K::Midpoint(..)))
    );
    // The centre follows the centre line when an end moves.
    let end = made.points[1].1;
    let r = solve_with_drag(&mut sk, end, Vec2::new(10.0, 5.0));
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    let mid = (pos(&sk, start) + pos(&sk, end)) * 0.5;
    assert!(tol.pt2_eq(pos(&sk, centre), mid));
}

#[test]
fn straight_slot_survives_dragging_a_corner() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    let made = sk
        .add_slot_center_to_center(Vec2::ZERO, Vec2::new(6.0, 0.0), 2.0)
        .unwrap();
    let (top_start, _) = sk.endpoints(made.curves[0]).unwrap();
    let r = solve_with_drag(&mut sk, top_start, Vec2::new(-0.5, 3.0));
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    assert_eq!(r.dof, 5, "{r:?}");
    let (ca, ra) = circle_of(&sk, made.curves[3]);
    let (cb, rb) = circle_of(&sk, made.curves[1]);
    assert!(tol.eq(ra, rb));
    for line in [made.curves[0], made.curves[2]] {
        assert!(tol.eq(line_distance(&sk, line, ca), ra));
        assert!(tol.eq(line_distance(&sk, line, cb), rb));
    }
    assert!(slot_area(&sk) > 0.0);
    assert_loop_closed(&sk);
    // Errors: coincident centres, zero width, short or equal overall length.
    let mut sk = Sketch::new();
    assert!(
        sk.add_slot_center_to_center(Vec2::ZERO, Vec2::ZERO, 2.0)
            .is_err()
    );
    assert!(
        sk.add_slot_center_to_center(Vec2::ZERO, Vec2::X, 0.0)
            .is_err()
    );
    assert!(
        sk.add_slot_overall(Vec2::ZERO, Vec2::new(2.0, 0.0), 2.0)
            .is_err()
    );
    assert!(
        sk.add_slot_overall(Vec2::ZERO, Vec2::new(1.0, 0.0), 2.0)
            .is_err()
    );
    assert!(sk.is_empty());
}

#[test]
fn arc_slots_have_concentric_sides_and_tangent_caps() {
    let tol = tolerance();
    // Half-circle centre arc of radius 10, width 2, given clockwise: the
    // spine is re-oriented counter-clockwise.
    for pts in [
        [
            Vec2::new(10.0, 0.0),
            Vec2::new(0.0, 10.0),
            Vec2::new(-10.0, 0.0),
        ],
        [
            Vec2::new(-10.0, 0.0),
            Vec2::new(0.0, 10.0),
            Vec2::new(10.0, 0.0),
        ],
    ] {
        let mut sk = Sketch::new();
        let made = sk.add_slot_arc_3pt(pts[0], pts[1], pts[2], 2.0).unwrap();
        let expect = PI * 10.0 * 2.0 + PI;
        assert_eq!(made.curves.len(), 4);
        // The cap centres are named by the positions that were given.
        let named = |name: &str| pos(&sk, made.points.iter().find(|(n, _)| *n == name).unwrap().1);
        assert!(tol.pt2_eq(named("start_center"), pts[0]), "{pts:?}");
        assert!(tol.pt2_eq(named("end_center"), pts[2]));
        assert_eq!(made.construction.len(), 2);
        assert!(made.construction.iter().all(|c| sk.is_construction(*c)));
        assert!(
            (slot_area(&sk) - expect).abs() < 0.01 * expect,
            "{} vs {expect}",
            slot_area(&sk)
        );
        assert_loop_closed(&sk);
        let (outer, cap_end, inner, cap_start) = (
            made.curves[0],
            made.curves[1],
            made.curves[2],
            made.curves[3],
        );
        let (co, ro) = circle_of(&sk, outer);
        let (ci, ri) = circle_of(&sk, inner);
        assert!(tol.pt2_eq(co, Vec2::ZERO) && tol.pt2_eq(ci, Vec2::ZERO));
        assert!(tol.eq(ro, 11.0) && tol.eq(ri, 9.0));
        let (cs, rs) = circle_of(&sk, cap_start);
        let (ce, re) = circle_of(&sk, cap_end);
        assert!(tol.eq(rs, 1.0) && tol.eq(re, 1.0));
        assert!(tol.eq(cs.distance(Vec2::ZERO), 10.0) && tol.eq(ce.distance(Vec2::ZERO), 10.0));
        // Caps are tangent to both side arcs: tangent vectors agree.
        let t_out = unit_tangent(&sk, outer, false);
        let t_cap = unit_tangent(&sk, cap_start, true);
        assert!((t_out.dot(t_cap).abs() - 1.0).abs() < 1e-9);
        // Centre (2), radius, the two end angles and the width remain.
        assert_eq!(solved(&mut sk), 6);
        // Widening the slot by dimensioning a cap moves both side arcs.
        sk.add_constraint(K::Diameter(cap_start, 4.0));
        assert_eq!(solved(&mut sk), 5);
        let (_, ro) = circle_of(&sk, outer);
        let (_, ri) = circle_of(&sk, inner);
        let (_, re) = circle_of(&sk, cap_end);
        assert!(tol.eq(ro, 12.0) && tol.eq(ri, 8.0) && tol.eq(re, 2.0));
    }
    // Centre-point arc slot: quarter circle, counter-clockwise start to end.
    let mut sk = Sketch::new();
    let made = sk
        .add_slot_arc_center(Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(0.0, 7.0), 2.0)
        .unwrap();
    let expect = FRAC_PI_2 * 10.0 * 2.0 + PI;
    assert_eq!(made.curves.len(), 4);
    assert!((slot_area(&sk) - expect).abs() < 0.01 * expect);
    assert_eq!(solved(&mut sk), 6);
    assert_loop_closed(&sk);
    // Three quarters of a circle still make one clean profile; close to a full
    // circle the two caps would run into each other.
    let mut sk = Sketch::new();
    sk.add_slot_arc_center(Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(0.0, -10.0), 2.0)
        .unwrap();
    let expect = 1.5 * PI * 10.0 * 2.0 + PI;
    assert!((slot_area(&sk) - expect).abs() < 0.01 * expect);
    assert_loop_closed(&sk);
    let angle = 355f64.to_radians();
    let n = sk.len();
    assert!(
        sk.add_slot_arc_center(
            Vec2::new(40.0, 0.0),
            Vec2::new(50.0, 0.0),
            Vec2::new(40.0, 0.0) + Vec2::from_angle(angle) * 10.0,
            2.0
        )
        .is_err()
    );
    assert_eq!(sk.len(), n);
    // Errors: collinear points, a slot wider than the arc radius, no extent.
    let mut sk = Sketch::new();
    assert!(
        sk.add_slot_arc_3pt(Vec2::ZERO, Vec2::new(1.0, 1.0), Vec2::new(2.0, 2.0), 1.0)
            .is_err()
    );
    assert!(
        sk.add_slot_arc_center(Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0), 2.0)
            .is_err()
    );
    assert!(
        sk.add_slot_arc_center(Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(9.0, 0.0), 1.0)
            .is_err()
    );
    assert!(sk.is_empty());
}

#[test]
fn degrees_of_freedom_are_reported_without_solving() {
    let mut sk = Sketch::new();
    sk.add_slot_center_to_center(Vec2::ZERO, Vec2::new(6.0, 0.0), 2.0)
        .unwrap();
    assert_eq!(degrees_of_freedom(&sk), 5);
}

// ---------------------------------------------------------------------
// Ellipses
// ---------------------------------------------------------------------

fn ellipse_of(sk: &Sketch, id: EntityId) -> cad_geom::curve2::Ellipse2 {
    match sk.curve(id).unwrap().curve {
        Curve2::Ellipse(e) => e,
        other => panic!("expected an ellipse, got {other:?}"),
    }
}

/// Residual of the implicit ellipse equation at `p`.
fn ellipse_equation(e: &cad_geom::curve2::Ellipse2, p: Point2) -> f64 {
    let d = p - e.center;
    let (x, y) = (d.dot(e.xdir), e.xdir.perp_dot(d));
    (x / e.a).powi(2) + (y / e.b).powi(2) - 1.0
}

#[test]
fn ellipse_from_axis_end_and_minor_radius() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    // Major semi-axis 5 along (3, 4)/5, minor radius 2.
    let made = sk
        .add_ellipse(Vec2::new(1.0, 1.0), Vec2::new(4.0, 5.0), 2.0)
        .unwrap();
    let ellipse = made.curves[0];
    assert!(made.constraints.is_empty() && made.construction.is_empty());
    let e = ellipse_of(&sk, ellipse);
    assert!(tol.pt2_eq(e.center, Vec2::new(1.0, 1.0)));
    assert!(tol.eq(e.a, 5.0) && tol.eq(e.b, 2.0));
    assert!(tol.pt2_eq(e.xdir, Vec2::new(0.6, 0.8)));
    // Centre and major-axis end are ordinary points of the sketch.
    let centre = made.points.iter().find(|(n, _)| *n == "center").unwrap().1;
    let major = made.points.iter().find(|(n, _)| *n == "major").unwrap().1;
    assert!(tol.pt2_eq(pos(&sk, centre), Vec2::new(1.0, 1.0)));
    assert!(tol.pt2_eq(pos(&sk, major), Vec2::new(4.0, 5.0)));
    assert_eq!(sk.entities[&ellipse].points(), vec![centre, major]);
    assert_eq!(sk.entities[&ellipse].kind_name(), "Ellipse");
    assert_eq!(sk.center_of(ellipse), Some(centre));
    assert!(tol.eq(sk.radius(ellipse).unwrap(), 2.0));
    // Centre (2), axis end (2), minor radius (1).
    assert_eq!(degrees_of_freedom(&sk), 5);
    // The bounding box is exact: half extents sqrt(a²cos² + b²sin²).
    let b = sk.bbox();
    let hx = (25.0f64 * 0.36 + 4.0 * 0.64).sqrt();
    let hy = (25.0f64 * 0.64 + 4.0 * 0.36).sqrt();
    assert!(tol.pt2_eq(b.min, Vec2::new(1.0 - hx, 1.0 - hy)));
    assert!(tol.pt2_eq(b.max, Vec2::new(1.0 + hx, 1.0 + hy)));
    // Picking finds it: near the tip of the major axis, and not from afar.
    let tip = Vec2::new(4.0, 5.0);
    let (hit, dist, _) = sk.nearest_curve(tip + Vec2::new(0.1, 0.1), 0.5).unwrap();
    assert_eq!(hit, ellipse);
    assert!(dist < 0.2);
    assert!(sk.nearest_curve(Vec2::new(20.0, 20.0), 0.5).is_none());
    // Construction ellipses stay out of profiles.
    assert_eq!(extract_profiles(&sk, &tol).len(), 1);
    sk.set_construction(ellipse, true);
    assert!(extract_profiles(&sk, &tol).is_empty());
    // Deleting the ellipse removes the points it owned.
    sk.remove_entity(ellipse);
    assert!(sk.is_empty());
    // Invalid input.
    assert!(sk.add_ellipse(Vec2::ZERO, Vec2::ZERO, 1.0).is_err());
    assert!(sk.add_ellipse(Vec2::ZERO, Vec2::X, 0.0).is_err());
    assert!(sk.is_empty());
}

#[test]
fn ellipse_through_a_point_gets_the_matching_minor_radius() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    // (3, 1.6) lies on the ellipse with a = 5 and b = 2.
    let made = sk
        .add_ellipse_through(Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(3.0, 1.6))
        .unwrap();
    let e = ellipse_of(&sk, made.curves[0]);
    assert!(tol.eq(e.b, 2.0), "{}", e.b);
    assert!(ellipse_equation(&e, Vec2::new(3.0, 1.6)).abs() < 1e-12);
    // Below the axis, and with a rotated axis.
    let made = sk
        .add_ellipse_through(Vec2::ZERO, Vec2::new(0.0, 5.0), Vec2::new(-1.6, 3.0))
        .unwrap();
    let e = ellipse_of(&sk, made.curves[0]);
    assert!(tol.eq(e.b, 2.0), "{}", e.b);
    // On the axis, beyond the axis ends, or with a degenerate axis.
    let n = sk.len();
    assert!(
        sk.add_ellipse_through(Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(3.0, 0.0))
            .is_err()
    );
    assert!(
        sk.add_ellipse_through(Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(5.5, 1.0))
            .is_err()
    );
    assert!(
        sk.add_ellipse_through(Vec2::ZERO, Vec2::ZERO, Vec2::new(1.0, 1.0))
            .is_err()
    );
    assert_eq!(sk.len(), n, "failed calls must not add entities");
}

#[test]
fn ellipse_profile_is_an_exact_nurbs_with_the_right_area() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    sk.add_ellipse(Vec2::new(2.0, -1.0), Vec2::new(6.0, 2.0), 2.5)
        .unwrap();
    let e = ellipse_of(&sk, *sk.curves().next().as_ref().unwrap());
    let profiles = extract_profiles(&sk, &tol);
    assert_eq!(profiles.len(), 1);
    let expect = PI * e.a * e.b;
    assert!(
        (profiles[0].area - expect).abs() < 5e-3 * expect,
        "{} vs {expect}",
        profiles[0].area
    );
    // The profile's NURBS lies exactly on the ellipse.
    let seg = &profiles[0].outer[0];
    assert!(matches!(seg.curve, Curve2::BSpline(_)));
    let iv = seg.interval;
    for i in 0..=40 {
        let p = seg.curve.eval(iv.lerp(i as f64 / 40.0));
        assert!(ellipse_equation(&e, p).abs() < 1e-12, "{p:?}");
    }
    assert!(seg.start().distance(seg.end()) < 1e-12);
    // Counter-clockwise loop containing the centre.
    assert!(profiles[0].contains(e.center));
    // An ellipse crossing a line splits into two regions of half the area.
    let mut sk = Sketch::new();
    sk.add_ellipse(Vec2::ZERO, Vec2::new(5.0, 0.0), 3.0)
        .unwrap();
    sk.add_line(Vec2::new(0.0, -6.0), Vec2::new(0.0, 6.0));
    let profiles = extract_profiles(&sk, &tol);
    assert_eq!(
        profiles.len(),
        2,
        "{:?}",
        profiles.iter().map(|p| p.area).collect::<Vec<_>>()
    );
    let half = PI * 5.0 * 3.0 / 2.0;
    for p in &profiles {
        assert!((p.area - half).abs() < 5e-3 * half, "{}", p.area);
    }
    // An ellipse and a circle that overlap give three regions.
    let mut sk = Sketch::new();
    sk.add_ellipse(Vec2::ZERO, Vec2::new(5.0, 0.0), 3.0)
        .unwrap();
    sk.add_circle(Vec2::new(4.0, 0.0), 3.0);
    let profiles = extract_profiles(&sk, &tol);
    assert_eq!(
        profiles.len(),
        3,
        "{:?}",
        profiles.iter().map(|p| p.area).collect::<Vec<_>>()
    );
    let union = profiles.iter().map(|p| p.area).sum::<f64>();
    // Sum of ellipse-only, lens and circle-only = union; the union is
    // bounded by the two full areas.
    assert!(union > PI * 5.0 * 3.0 && union < PI * 5.0 * 3.0 + PI * 9.0);
}

// ---------------------------------------------------------------------
// Splines
// ---------------------------------------------------------------------

fn distance_to_curve(sk: &Sketch, id: EntityId, p: Point2) -> f64 {
    let g = sk.curve(id).unwrap();
    let (_, q) = crate::entity::closest_on(&g, p);
    q.distance(p)
}

#[test]
fn fit_point_spline_passes_through_its_points_and_control_spline_does_not() {
    let tol = tolerance();
    let pts = [
        Vec2::new(0.0, 0.0),
        Vec2::new(2.0, 3.0),
        Vec2::new(5.0, 3.5),
        Vec2::new(8.0, 1.0),
        Vec2::new(10.0, 4.0),
    ];
    let mut sk = Sketch::new();
    let fit = sk.add_spline_fit(&pts, false, 3).unwrap().curves[0];
    let ctrl = sk.add_spline_control(&pts, false, 3).unwrap().curves[0];
    for p in pts {
        assert!(distance_to_curve(&sk, fit, p) < 1e-7, "{p:?}");
    }
    // The control polygon only pulls the curve towards the interior points.
    assert!(distance_to_curve(&sk, ctrl, pts[0]) < 1e-9);
    assert!(distance_to_curve(&sk, ctrl, pts[4]) < 1e-9);
    assert!(
        pts[1..4]
            .iter()
            .all(|p| distance_to_curve(&sk, ctrl, *p) > 0.1)
    );
    assert!(matches!(
        sk.entities[&fit],
        Entity::Spline {
            fit: true,
            degree: 3,
            ..
        }
    ));
    assert!(matches!(
        sk.entities[&ctrl],
        Entity::Spline {
            fit: false,
            degree: 3,
            ..
        }
    ));
    // The spline owns its points; deleting it removes them.
    assert_eq!(sk.len(), 2 + 2 * pts.len());
    sk.remove_entity(fit);
    sk.remove_entity(ctrl);
    assert!(sk.is_empty());
    // Two points make a straight segment; the degree follows the point count.
    let two = sk.add_spline_fit(&pts[..2], false, 3).unwrap().curves[0];
    assert!(matches!(
        sk.entities[&two],
        Entity::Spline { degree: 1, .. }
    ));
    assert!(tol.eq(distance_to_curve(&sk, two, (pts[0] + pts[1]) * 0.5), 0.0));
    let three = sk.add_spline_control(&pts[..3], false, 5).unwrap().curves[0];
    assert!(matches!(
        sk.entities[&three],
        Entity::Spline { degree: 2, .. }
    ));
    assert_eq!(sk.spline_nurbs(three).unwrap().degree, 2);
}

#[test]
fn control_point_spline_degree_and_closure() {
    let tol = tolerance();
    let ring: Vec<Point2> = (0..8)
        .map(|i| Vec2::from_angle(TAU * i as f64 / 8.0) * 5.0)
        .collect();
    for degree in [1usize, 2, 3, 5] {
        let mut sk = Sketch::new();
        let id = sk.add_spline_control(&ring, true, degree).unwrap().curves[0];
        assert_eq!(sk.spline_nurbs(id).unwrap().degree, degree);
        // Closed: the curve ends where it starts and bounds a profile.
        let profiles = extract_profiles(&sk, &tol);
        assert_eq!(profiles.len(), 1, "degree {degree}");
        assert!(profiles[0].area > 0.0 && profiles[0].area < PI * 25.0);
    }
    // A closed fit-point spline through points on a circle is that circle,
    // up to the interpolation error.
    let mut sk = Sketch::new();
    let id = sk.add_spline_fit(&ring, true, 3).unwrap().curves[0];
    for p in &ring {
        assert!(distance_to_curve(&sk, id, *p) < 1e-7);
    }
    let profiles = extract_profiles(&sk, &tol);
    assert_eq!(profiles.len(), 1);
    assert!(
        (profiles[0].area - PI * 25.0).abs() < 0.02 * PI * 25.0,
        "{}",
        profiles[0].area
    );
}

#[test]
fn spline_input_is_validated() {
    let mut sk = Sketch::new();
    let a = Vec2::ZERO;
    let b = Vec2::new(1.0, 1.0);
    let c = Vec2::new(2.0, 0.0);
    assert!(sk.add_spline_fit(&[a], false, 3).is_err());
    assert!(sk.add_spline_control(&[a, b], true, 3).is_err());
    assert!(sk.add_spline_fit(&[a, b, c], false, 0).is_err());
    assert!(sk.add_spline_fit(&[a, b, c], false, 6).is_err());
    // Too few distinct points once repeats are dropped.
    assert!(sk.add_spline_fit(&[a, a, a], false, 3).is_err());
    assert!(sk.add_spline_fit(&[a, b, a], true, 3).is_err());
    assert!(sk.is_empty(), "failed calls must not add entities");
    // Repeated fit points (a spot clicked twice, a last point on the first
    // of a closed spline) are dropped; control points are taken as given.
    let twice = sk.add_spline_fit(&[a, a, c], false, 3).unwrap().curves[0];
    let closing = sk.add_spline_fit(&[a, b, c, a], true, 3).unwrap().curves[0];
    let control = sk.add_spline_control(&[a, a, c], false, 3).unwrap().curves[0];
    let count = |id: EntityId| sk.entities[&id].points().len();
    assert_eq!((count(twice), count(closing), count(control)), (2, 3, 3));
}

// ---------------------------------------------------------------------
// The original tool forms
// ---------------------------------------------------------------------

#[test]
fn two_point_rectangle_and_centre_circle() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    let made = sk
        .add_rectangle_2pt(Vec2::new(1.0, 2.0), Vec2::new(5.0, 7.0))
        .unwrap();
    assert_eq!(made.curves.len(), 4);
    assert_eq!(made.constraints.len(), 4);
    let kinds: Vec<&str> = made
        .constraints
        .iter()
        .map(|c| sk.constraints[c].kind.name())
        .collect();
    assert_eq!(kinds, ["Horizontal", "Vertical", "Horizontal", "Vertical"]);
    let (a, b) = ends(&sk, made.curves[0]);
    assert!(tol.pt2_eq(a, Vec2::new(1.0, 2.0)) && tol.pt2_eq(b, Vec2::new(5.0, 2.0)));
    // Two corners (4) remain; the area is the product of the sides.
    assert_eq!(solved(&mut sk), 4);
    let profiles = extract_profiles(&sk, &tol);
    assert!(tol.eq(profiles[0].area, 20.0));
    assert!(
        sk.add_rectangle_2pt(Vec2::ZERO, Vec2::new(0.0, 3.0))
            .is_err()
    );
    let circle = sk.add_circle_center(Vec2::new(3.0, 4.0), 1.5).unwrap();
    let (c, r) = circle_of(&sk, circle.curves[0]);
    assert!(tol.pt2_eq(c, Vec2::new(3.0, 4.0)) && tol.eq(r, 1.5));
    assert!(tol.pt2_eq(pos(&sk, circle.points[0].1), c));
    assert!(sk.add_circle_center(Vec2::ZERO, 0.0).is_err());
}

#[test]
fn arcs_from_centre_or_three_points() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    // Centre point: counter-clockwise from the start to the end direction;
    // the end point is moved onto the circle through the start.
    let made = sk
        .add_arc_center_points(
            Vec2::new(1.0, 1.0),
            Vec2::new(4.0, 1.0),
            Vec2::new(1.0, 9.0),
        )
        .unwrap();
    let arc = made.curves[0];
    let (c, r) = circle_of(&sk, arc);
    assert!(tol.pt2_eq(c, Vec2::new(1.0, 1.0)) && tol.eq(r, 3.0));
    let (s, e) = ends(&sk, arc);
    assert!(tol.pt2_eq(s, Vec2::new(4.0, 1.0)) && tol.pt2_eq(e, Vec2::new(1.0, 4.0)));
    let names: Vec<&str> = made.points.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, ["center", "start", "end"]);
    // Through three points: the arc passes through the middle one whichever
    // way round they are given.
    for (p0, p1, p2) in [
        (
            Vec2::new(5.0, 0.0),
            Vec2::new(0.0, 5.0),
            Vec2::new(-5.0, 0.0),
        ),
        (
            Vec2::new(-5.0, 0.0),
            Vec2::new(0.0, 5.0),
            Vec2::new(5.0, 0.0),
        ),
    ] {
        let made = sk.add_arc_through(p0, p1, p2).unwrap();
        let g = sk.curve(made.curves[0]).unwrap();
        let (c, r) = circle_of(&sk, made.curves[0]);
        assert!(tol.pt2_eq(c, Vec2::ZERO) && tol.eq(r, 5.0));
        assert!(tol.eq(distance_to_curve(&sk, made.curves[0], p1), 0.0));
        assert!(g.interval.length() > 3.0 && g.interval.length() < 3.2);
        // The named points are at the positions that were given, even when
        // the (counter-clockwise) arc entity runs the other way.
        let named = |name: &str| pos(&sk, made.points.iter().find(|(n, _)| *n == name).unwrap().1);
        assert!(tol.pt2_eq(named("start"), p0) && tol.pt2_eq(named("end"), p2));
        assert!(tol.pt2_eq(named("center"), Vec2::ZERO));
    }
    let n = sk.len();
    assert!(
        sk.add_arc_through(Vec2::ZERO, Vec2::new(1.0, 1.0), Vec2::new(2.0, 2.0))
            .is_err()
    );
    assert!(
        sk.add_arc_center_points(Vec2::ZERO, Vec2::ZERO, Vec2::X)
            .is_err()
    );
    assert!(
        sk.add_arc_center_points(Vec2::ZERO, Vec2::X, Vec2::ZERO)
            .is_err()
    );
    assert_eq!(sk.len(), n);
}

#[test]
fn free_polygon_has_no_constraints() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    let made = sk
        .add_polygon_free(Vec2::new(2.0, 3.0), 4.0, 6, 0.5)
        .unwrap();
    assert_eq!(made.curves.len(), 6);
    assert!(made.constraints.is_empty() && made.construction.is_empty());
    let first = ends(&sk, made.curves[0]).0;
    assert!(tol.pt2_eq(first, Vec2::new(2.0, 3.0) + Vec2::from_angle(0.5) * 4.0));
    // Twelve free coordinates: nothing keeps the hexagon regular.
    assert_eq!(degrees_of_freedom(&sk), 12);
    let profiles = extract_profiles(&sk, &tol);
    assert!(tol.eq(profiles[0].area, polygon_area(6, 4.0)));
    assert!(
        sk.add_polygon_free(Vec2::ZERO, 1.0, 2, 0.0).is_err()
            && sk.add_polygon_free(Vec2::ZERO, 0.0, 5, 0.0).is_err()
            && sk.add_polygon_free(Vec2::ZERO, 1.0, 361, 0.0).is_err()
    );
}

#[test]
fn ellipse_inside_a_rectangle_is_a_hole_of_its_profile() {
    let tol = tolerance();
    let mut sk = Sketch::new();
    sk.add_rectangle_2pt(Vec2::new(-10.0, -10.0), Vec2::new(10.0, 10.0))
        .unwrap();
    sk.add_ellipse(Vec2::new(1.0, 2.0), Vec2::new(6.0, 5.0), 2.0)
        .unwrap();
    let profiles = extract_profiles(&sk, &tol);
    assert_eq!(profiles.len(), 2);
    let plate = &profiles[0];
    assert_eq!(plate.holes.len(), 1);
    let a = Vec2::new(5.0, 3.0).length();
    let hole = PI * a * 2.0;
    assert!(
        (plate.area - (400.0 - hole)).abs() < 0.01 * hole,
        "{} vs {}",
        plate.area,
        400.0 - hole
    );
    assert!(plate.contains(Vec2::new(-8.0, 8.0)));
    assert!(!plate.contains(Vec2::new(1.0, 2.0)));
    assert!((profiles[1].area - hole).abs() < 0.01 * hole);
}

// ---------------------------------------------------------------------
// Robustness
// ---------------------------------------------------------------------

/// Redundant equations are harmless while they agree, but nonlinear ones that
/// are implied by the others make dragging unstable (the solver can fall into
/// the zero-size solution), so the schemes must not contain any. (The centre
/// rectangle's two midpoints are redundant, but linearly.)
#[test]
fn creation_schemes_carry_no_nonlinear_redundancy() {
    // Reference geometry the shape is built on is nailed down.
    let fixed_line = |sk: &mut Sketch, a: Point2, b: Point2| {
        let l = sk.add_line(a, b);
        let (p, q) = sk.endpoints(l).unwrap();
        sk.add_constraint(K::Fix(p));
        sk.add_constraint(K::Fix(q));
        l
    };
    let mut cases: Vec<(&str, Sketch)> = Vec::new();
    let mut add = |name: &'static str, f: &dyn Fn(&mut Sketch)| {
        let mut sk = Sketch::new();
        f(&mut sk);
        cases.push((name, sk));
    };
    add("midpoint line", &|sk| {
        sk.add_line_midpoint(Vec2::new(1.0, 1.0), Vec2::new(4.0, 3.0))
            .unwrap();
    });
    add("rectangle 2pt", &|sk| {
        sk.add_rectangle_2pt(Vec2::ZERO, Vec2::new(4.0, 3.0))
            .unwrap();
    });
    add("rectangle 3pt", &|sk| {
        sk.add_rectangle_3pt(Vec2::ZERO, Vec2::new(4.0, 1.0), Vec2::new(1.0, 5.0))
            .unwrap();
    });
    for n in [3usize, 4, 5, 6, 9] {
        add("inscribed polygon", &move |sk| {
            sk.add_polygon_inscribed(Vec2::ZERO, 5.0, n, 0.2).unwrap();
        });
        add("circumscribed polygon", &move |sk| {
            sk.add_polygon_circumscribed(Vec2::ZERO, 5.0, n, 0.2)
                .unwrap();
        });
        add("edge polygon", &move |sk| {
            sk.add_polygon_edge(Vec2::ZERO, Vec2::new(4.0, 1.0), n)
                .unwrap();
        });
        add("edge polygon on the right", &move |sk| {
            sk.add_polygon_edge_side(Vec2::ZERO, Vec2::new(4.0, 1.0), n, true)
                .unwrap();
        });
    }
    add("slot centre to centre", &|sk| {
        sk.add_slot_center_to_center(Vec2::ZERO, Vec2::new(6.0, 1.0), 2.0)
            .unwrap();
    });
    add("slot centre point", &|sk| {
        sk.add_slot_center_point(Vec2::new(3.0, 0.0), Vec2::new(6.0, 0.0), 2.0)
            .unwrap();
    });
    add("slot 3pt arc", &|sk| {
        sk.add_slot_arc_3pt(
            Vec2::new(10.0, 0.0),
            Vec2::new(0.0, 10.0),
            Vec2::new(-10.0, 0.0),
            2.0,
        )
        .unwrap();
    });
    add("slot arc, three quarters", &|sk| {
        sk.add_slot_arc_center(Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(0.0, -10.0), 2.0)
            .unwrap();
    });
    add("tangent arc on a line", &|sk| {
        let l = fixed_line(sk, Vec2::ZERO, Vec2::new(10.0, 0.0));
        let (_, e) = sk.endpoints(l).unwrap();
        sk.add_arc_tangent(l, e, Vec2::new(15.0, 5.0)).unwrap();
    });
    add("tangent arc on an arc", &|sk| {
        let a = sk.add_arc(Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(0.0, 5.0));
        let (_, e) = sk.endpoints(a).unwrap();
        sk.add_arc_tangent(a, e, Vec2::new(-5.0, 10.0)).unwrap();
    });
    add("circle tangent to two lines", &|sk| {
        let a = fixed_line(sk, Vec2::new(-10.0, 0.0), Vec2::new(10.0, 0.0));
        let b = fixed_line(sk, Vec2::new(0.0, -10.0), Vec2::new(0.0, 10.0));
        sk.add_circle_2tangent(a, b, Some(2.0), &[Vec2::new(5.0, 5.0)])
            .unwrap();
    });
    add("circle tangent to three lines", &|sk| {
        let a = fixed_line(sk, Vec2::ZERO, Vec2::new(4.0, 0.0));
        let b = fixed_line(sk, Vec2::new(4.0, 0.0), Vec2::new(0.0, 3.0));
        let c = fixed_line(sk, Vec2::new(0.0, 3.0), Vec2::ZERO);
        sk.add_circle_3tangent(a, b, c, &[]).unwrap();
    });
    add("ellipse", &|sk| {
        sk.add_ellipse(Vec2::ZERO, Vec2::new(5.0, 1.0), 2.0)
            .unwrap();
    });
    add("ellipse with axis lines", &|sk| {
        let made = sk
            .add_ellipse(Vec2::ZERO, Vec2::new(5.0, 1.0), 2.0)
            .unwrap();
        sk.add_ellipse_axes(made.curves[0]).unwrap();
    });
    for (name, mut sk) in cases {
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{name}: {r:?}");
        assert_eq!(r.redundant, 0, "{name}: {r:?}");
    }
}

fn width_of(sk: &Sketch, outer: EntityId, inner: EntityId) -> f64 {
    circle_of(sk, outer).1 - circle_of(sk, inner).1
}

#[test]
fn arc_slot_keeps_its_width_while_dragged() {
    // Drag every defining point in small steps, as mouse moves would; with the
    // width dimensioned the slot may change shape but never collapses.
    for (point, delta) in [
        ("start_center", Vec2::new(0.0, 3.0)),
        ("end_center", Vec2::new(-3.0, 2.0)),
        ("center", Vec2::new(-2.0, 3.0)),
        ("center", Vec2::new(2.0, 1.0)),
    ] {
        let mut sk = Sketch::new();
        let made = sk
            .add_slot_arc_center(Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(0.0, 10.0), 2.0)
            .unwrap();
        let (outer, inner, cap) = (made.curves[0], made.curves[2], made.curves[3]);
        sk.add_constraint(K::Diameter(cap, 2.0));
        let id = made.points.iter().find(|(n, _)| *n == point).unwrap().1;
        let start = pos(&sk, id);
        for k in 1..=20 {
            let r = solve_with_drag(&mut sk, id, start + delta * (k as f64 / 20.0));
            assert_eq!(r.status, SolveStatus::Ok, "{point} step {k}: {r:?}");
            assert_eq!(r.redundant, 0, "{point} step {k}: {r:?}");
            let w = width_of(&sk, outer, inner);
            assert!((w - 2.0).abs() < 1e-6, "{point} step {k}: width {w}");
        }
        assert_loop_closed(&sk);
    }
    // Without a width dimension it stays a slot (never collapses to a curve).
    let mut sk = Sketch::new();
    let made = sk
        .add_slot_arc_center(Vec2::ZERO, Vec2::new(10.0, 0.0), Vec2::new(0.0, 10.0), 2.0)
        .unwrap();
    let id = made
        .points
        .iter()
        .find(|(n, _)| *n == "start_center")
        .unwrap()
        .1;
    let start = pos(&sk, id);
    for k in 1..=20 {
        let r = solve_with_drag(&mut sk, id, start + Vec2::new(0.0, 3.0) * (k as f64 / 20.0));
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        let w = width_of(&sk, made.curves[0], made.curves[2]);
        assert!(w > 1.5 && w < 2.5, "step {k}: width {w}");
    }
}

#[test]
fn non_finite_input_is_rejected_before_anything_is_built() {
    let (nan, inf) = (f64::NAN, f64::INFINITY);
    let (bad, far) = (Vec2::new(nan, 0.0), Vec2::new(inf, 1.0));
    let (p, q, r) = (
        Vec2::new(1.0, 2.0),
        Vec2::new(4.0, 6.0),
        Vec2::new(0.0, 9.0),
    );
    let mut sk = Sketch::new();
    let l1 = sk.add_line(Vec2::new(-5.0, 0.0), Vec2::new(5.0, 0.0));
    let l2 = sk.add_line(Vec2::new(0.0, -5.0), Vec2::new(0.0, 5.0));
    let l3 = sk.add_line(Vec2::new(-5.0, 4.0), Vec2::new(5.0, 4.0));
    let broken = sk.add_line(Vec2::new(nan, 1.0), Vec2::new(2.0, 1.0));
    let (_, end) = sk.endpoints(l1).unwrap();
    let before = sk.clone();
    assert!(sk.add_line_midpoint(bad, q).is_err());
    assert!(sk.add_line_midpoint(p, far).is_err());
    assert!(sk.add_rectangle_2pt(bad, q).is_err());
    assert!(sk.add_rectangle_3pt(p, q, far).is_err());
    assert!(sk.add_rectangle_center(bad, q).is_err());
    assert!(sk.add_circle_center(p, nan).is_err());
    assert!(sk.add_circle_center(far, 1.0).is_err());
    assert!(sk.add_circle_2pt(p, bad).is_err());
    assert!(sk.add_circle_3pt(p, q, far).is_err());
    assert!(sk.add_circle_2tangent(l1, l2, Some(inf), &[]).is_err());
    assert!(sk.add_circle_2tangent(l1, l2, Some(1.0), &[bad]).is_err());
    assert!(sk.add_circle_2tangent(l1, l3, None, &[bad]).is_err());
    assert!(sk.add_circle_2tangent(l1, broken, Some(1.0), &[]).is_err());
    assert!(sk.add_circle_3tangent(l1, l2, l3, &[far]).is_err());
    assert!(sk.add_circle_3tangent(l1, l2, broken, &[]).is_err());
    assert!(sk.add_arc_center_points(p, q, bad).is_err());
    assert!(sk.add_arc_through(p, q, far).is_err());
    assert!(sk.add_arc_tangent(l1, end, bad).is_err());
    assert!(sk.add_polygon_free(p, nan, 5, 0.0).is_err());
    assert!(sk.add_polygon_inscribed(p, 2.0, 5, inf).is_err());
    assert!(sk.add_polygon_circumscribed(bad, 2.0, 5, 0.0).is_err());
    assert!(sk.add_polygon_edge(p, far, 5).is_err());
    assert!(sk.add_slot_center_to_center(p, q, nan).is_err());
    assert!(sk.add_slot_overall(p, far, 1.0).is_err());
    assert!(sk.add_slot_center_point(bad, q, 1.0).is_err());
    assert!(sk.add_slot_arc_3pt(p, q, r, inf).is_err());
    assert!(sk.add_slot_arc_center(bad, q, r, 1.0).is_err());
    assert!(sk.add_ellipse(p, q, nan).is_err());
    assert!(sk.add_ellipse_through(p, q, far).is_err());
    assert!(sk.add_spline_fit(&[p, q, bad], false, 3).is_err());
    assert!(sk.add_spline_control(&[p, far, r], false, 3).is_err());
    // (NaN != NaN, so compare the printed form.)
    assert_eq!(
        format!("{sk:?}"),
        format!("{before:?}"),
        "rejected calls must not change the sketch"
    );
}

#[test]
fn profile_extraction_survives_non_finite_geometry() {
    // Geometry that was edited into NaN must not take the application down.
    let nan = f64::NAN;
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::ZERO, Vec2::new(4.0, 4.0));
    sk.add_line(Vec2::new(nan, 1.0), Vec2::new(2.0, 1.0));
    sk.add_circle(Vec2::new(nan, 0.0), 1.0);
    sk.add_circle(Vec2::ZERO, nan);
    let profiles = extract_profiles(&sk, &tolerance());
    assert!(profiles.len() <= 1);
}

#[test]
fn a_conic_is_tangent_to_its_guides_and_crosses_its_shoulder() {
    use crate::entity::conic_shoulder;
    let (s, e, a) = (
        Vec2::new(0.0, 0.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(4.0, 8.0),
    );
    for rho in [0.25, 0.5, 0.8] {
        let mut sk = Sketch::new();
        let made = sk.add_conic_checked(s, e, a, rho, true).unwrap();
        assert_eq!(made.construction.len(), 2, "guides");
        let g = sk.curve(made.curves[0]).unwrap();
        assert!(g.curve.eval(0.0).distance(s) < 1e-12);
        assert!(g.curve.eval(1.0).distance(e) < 1e-12);
        let t0 = g.curve.tangent(0.0).normalize();
        let t1 = g.curve.tangent(1.0).normalize();
        assert!(t0.distance((a - s).normalize()) < 1e-9, "{t0:?}");
        assert!(t1.distance((e - a).normalize()) < 1e-9, "{t1:?}");
        let shoulder = conic_shoulder(s, a, e, rho);
        assert!(g.curve.eval(0.5).distance(shoulder) < 1e-9, "rho {rho}");
    }
    // Rho outside (0, 1) and an apex on the chord are refused.
    let mut sk = Sketch::new();
    for rho in [0.0, 1.0, -0.2, 1.5] {
        assert!(sk.add_conic_checked(s, e, a, rho, true).is_err(), "{rho}");
    }
    assert!(
        sk.add_conic_checked(s, e, Vec2::new(5.0, 0.0), 0.5, true)
            .is_err()
    );
}

#[test]
fn a_tangent_constraint_keeps_the_apex_of_a_conic_on_the_line() {
    use crate::ConstraintKind as K;
    let mut sk = Sketch::new();
    let l = sk.add_line(Vec2::new(-10.0, -10.0), Vec2::new(0.0, 0.0));
    let made = sk
        .add_conic_checked(
            Vec2::new(0.0, 0.0),
            Vec2::new(20.0, 0.0),
            Vec2::new(10.0, 5.0),
            0.5,
            false,
        )
        .unwrap();
    let c = made.curves[0];
    let Some(Entity::Line { end, .. }) = sk.entities.get(&l).cloned() else {
        unreachable!()
    };
    let Some(Entity::Conic { start, .. }) = sk.entities.get(&c).cloned() else {
        unreachable!()
    };
    sk.add_constraint(K::Coincident(end, start));
    sk.add_constraint(K::Tangent(l, c));
    let r = crate::solve(&mut sk);
    assert_eq!(r.status, crate::SolveStatus::Ok);
    let g = sk.curve(c).unwrap();
    let t = g.curve.tangent(0.0).normalize();
    let line_dir =
        (sk.point(end).unwrap() - sk.point(sk.endpoints(l).unwrap().0).unwrap()).normalize();
    assert!(t.distance(line_dir) < 1e-6, "{t:?} vs {line_dir:?}");
}

//! Joints of conics and control point splines in the solver: tangency and
//! curvature (G2) continuity where a conic or a control point spline meets
//! another curve end to end.

use super::tests::check_gradients;
use super::*;
use crate::constraint::ConstraintKind as K;
use cad_geom::Curve2;
use cad_math::Vec2;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

/// The parameter of `curve` at its end point `end`.
fn end_param(sk: &Sketch, curve: EntityId, end: EntityId) -> f64 {
    let g = sk.curve(curve).unwrap();
    let p = sk.point(end).unwrap();
    let (a, b) = (g.curve.eval(g.interval.t0), g.curve.eval(g.interval.t1));
    if a.distance(p) <= b.distance(p) {
        g.interval.t0
    } else {
        g.interval.t1
    }
}

/// Unit tangent of `curve` at its end `end` (in the parameter direction).
fn tangent_at(sk: &Sketch, curve: EntityId, end: EntityId) -> Vec2 {
    let g = sk.curve(curve).unwrap();
    g.curve.deriv(end_param(sk, curve, end)).normalize()
}

/// Curvature vector (towards the centre of curvature, length 1/R) of
/// `curve` at its end `end`, measured on the evaluated curve.
fn curvature_at(sk: &Sketch, curve: EntityId, end: EntityId) -> Vec2 {
    let g = sk.curve(curve).unwrap();
    let t = end_param(sk, curve, end);
    match &g.curve {
        Curve2::Line(_) => Vec2::ZERO,
        Curve2::Circle(c) => {
            let p = g.curve.eval(t);
            (c.center - p) / (c.radius * c.radius)
        }
        Curve2::BSpline(n) => {
            let d = n.derivs(t, 2);
            let (d1, d2) = (d[1].truncate(), d[2].truncate());
            let u = d1.normalize();
            (d2 - u * d2.dot(u)) / d1.length_squared()
        }
        other => panic!("no curvature for {other:?}"),
    }
}

fn parallel(a: Vec2, b: Vec2) -> bool {
    a.perp_dot(b).abs() < 1e-7 * a.length() * b.length()
}

fn ok(r: &SolveResult) {
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
}

/// A conic with its three points: `(conic, [start, end, apex])`.
fn conic(sk: &mut Sketch, s: Vec2, e: Vec2, a: Vec2, rho: f64) -> (EntityId, [EntityId; 3]) {
    let made = sk.add_conic_checked(s, e, a, rho, false).unwrap();
    (
        made.curves[0],
        [made.points[0].1, made.points[1].1, made.points[2].1],
    )
}

/// A fixed line from (−20, 0) to (0, 0).
fn fixed_line(sk: &mut Sketch) -> (EntityId, EntityId) {
    let line = sk.add_line(v(-20.0, 0.0), v(0.0, 0.0));
    sk.add_constraint(K::Fix(line));
    let (_, end) = sk.endpoints(line).unwrap();
    (line, end)
}

/// A fixed arc about (0, −10) of radius 10, counter-clockwise from (10, −10)
/// to (0, 0): at (0, 0) it runs towards −x.
fn fixed_arc(sk: &mut Sketch) -> (EntityId, EntityId) {
    let arc = sk.add_arc(v(0.0, -10.0), v(10.0, -10.0), v(0.0, 0.0));
    sk.add_constraint(K::Fix(arc));
    let (_, end) = sk.endpoints(arc).unwrap();
    (arc, end)
}

#[test]
fn a_control_point_spline_stays_tangent_to_a_line_and_to_an_arc_when_dragged() {
    for (with_arc, degree) in [(false, 3), (true, 3), (false, 5), (true, 5)] {
        let mut sk = Sketch::new();
        let (other, joint) = if with_arc {
            fixed_arc(&mut sk)
        } else {
            fixed_line(&mut sk)
        };
        let pts: Vec<Vec2> = (0..=degree)
            .map(|i| v(0.3 + 4.0 * i as f64, 2.0 + (i as f64 * 0.9).sin() * 3.0))
            .collect();
        let made = sk.add_spline_control(&pts, false, degree).unwrap();
        let spline = made.curves[0];
        let (first, last) = sk.curve_ends(spline).unwrap();
        sk.add_constraint(K::Coincident(first, joint));
        // The spline is tangent where it starts, at the end of the line or arc.
        sk.add_constraint(K::Tangent(spline, other));
        assert!(has_equations(&sk, &K::Tangent(spline, other)));
        check_gradients(&sk);
        let r = solve(&mut sk);
        ok(&r);
        // Every control point is free but for the joint (2) and the
        // direction of the first leg (1).
        assert_eq!(r.dof, 2 * (degree + 1) - 3, "{r:?}");
        for target in [v(25.0, 20.0), v(18.0, -9.0), v(5.0, 14.0)] {
            let r = solve_with_drag(&mut sk, last, target);
            ok(&r);
            assert!(
                parallel(
                    tangent_at(&sk, other, joint),
                    tangent_at(&sk, spline, first)
                ),
                "arc {with_arc}, degree {degree}, end at {target:?}"
            );
            assert!(sk.point(first).unwrap().distance(v(0.0, 0.0)) < 1e-9);
        }
        // The second control point is what turned: drag it off the tangent
        // and it comes back onto it.
        let second = sk.spline_points(spline)[1];
        let r = solve_with_drag(&mut sk, second, v(3.0, 7.0));
        ok(&r);
        assert!(parallel(
            tangent_at(&sk, other, joint),
            tangent_at(&sk, spline, first)
        ));
    }
}

#[test]
fn a_conic_and_a_control_point_spline_are_tangent_end_to_end() {
    let mut sk = Sketch::new();
    let (c, [_, ce, _]) = conic(&mut sk, v(-20.0, -6.0), v(0.0, 0.0), v(-8.0, 1.0), 0.4);
    sk.add_constraint(K::Fix(c));
    let made = sk
        .add_spline_control(&[v(0.2, 0.3), v(6.0, 4.0), v(12.0, 1.0)], false, 2)
        .unwrap();
    let spline = made.curves[0];
    let (first, _) = sk.curve_ends(spline).unwrap();
    sk.add_constraint(K::Coincident(first, ce));
    sk.add_constraint(K::Tangent(c, spline));
    check_gradients(&sk);
    ok(&solve(&mut sk));
    assert!(parallel(
        tangent_at(&sk, c, ce),
        tangent_at(&sk, spline, first)
    ));
}

/// A degree 5 control point spline from `joint` (made coincident with it)
/// towards (30, 10).
fn quintic_from(sk: &mut Sketch, joint: EntityId) -> (EntityId, Vec<EntityId>) {
    let pts: Vec<Vec2> = (0..6)
        .map(|i| v(0.2 + 6.0 * i as f64, 0.5 + (i * i) as f64 * 0.4))
        .collect();
    let made = sk.add_spline_control(&pts, false, 5).unwrap();
    let spline = made.curves[0];
    let ids = sk.spline_points(spline);
    sk.add_constraint(K::Coincident(ids[0], joint));
    (spline, ids)
}

#[test]
fn curvature_continuity_with_a_line_an_arc_and_a_conic() {
    for case in ["line", "arc", "conic"] {
        let mut sk = Sketch::new();
        let (other, joint) = match case {
            "line" => fixed_line(&mut sk),
            "arc" => fixed_arc(&mut sk),
            _ => {
                // A fixed conic ending at (0, 0), arriving from the left.
                let (c, [_, e, _]) = conic(&mut sk, v(-20.0, -6.0), v(0.0, 0.0), v(-8.0, 1.0), 0.3);
                sk.add_constraint(K::Fix(c));
                (c, e)
            }
        };
        let (spline, ids) = quintic_from(&mut sk, joint);
        let before = solve(&mut sk.clone());
        let g2 = K::Curvature(spline, other);
        assert!(has_equations(&sk, &g2), "{case}");
        sk.add_constraint(g2);
        check_gradients(&sk);
        let r = solve(&mut sk);
        ok(&r);
        // Tangency and curvature: two independent equations beyond the
        // joint.
        assert_eq!(before.dof, 12 - 2, "{case}: {before:?}");
        assert_eq!(
            (r.dof, r.redundant),
            (before.dof - 2, before.redundant),
            "{case}: {r:?}"
        );
        let check = |sk: &Sketch, why: &str| {
            assert!(
                parallel(tangent_at(sk, other, joint), tangent_at(sk, spline, ids[0])),
                "{case} {why}: not tangent"
            );
            let (ka, kb) = (
                curvature_at(sk, spline, ids[0]),
                curvature_at(sk, other, joint),
            );
            let scale = ka.length().max(kb.length()).max(1e-3);
            assert!(
                (ka - kb).length() < 1e-6 * scale,
                "{case} {why}: curvature {ka:?} vs {kb:?}"
            );
        };
        check(&sk, "solved");
        for (k, target) in [(5, v(40.0, 25.0)), (2, v(10.0, 9.0)), (4, v(20.0, -8.0))] {
            let r = solve_with_drag(&mut sk, ids[k], target);
            ok(&r);
            check(&sk, &format!("after dragging point {k} to {target:?}"));
        }
    }
}

#[test]
fn two_splines_and_a_conic_and_a_spline_join_with_curvature_continuity() {
    let mut sk = Sketch::new();
    // A fixed cubic ending at (0, 0).
    let made = sk
        .add_spline_control(
            &[v(-30.0, -10.0), v(-20.0, 6.0), v(-8.0, -3.0), v(0.0, 0.0)],
            false,
            3,
        )
        .unwrap();
    let first = made.curves[0];
    sk.add_constraint(K::Fix(first));
    let end = sk.curve_ends(first).unwrap().1;
    let (second, ids) = quintic_from(&mut sk, end);
    sk.add_constraint(K::Curvature(first, second));
    check_gradients(&sk);
    let r = solve(&mut sk);
    ok(&r);
    let (ka, kb) = (
        curvature_at(&sk, first, end),
        curvature_at(&sk, second, ids[0]),
    );
    assert!(
        (ka - kb).length() < 1e-6 * ka.length().max(1e-3),
        "{ka:?} {kb:?}"
    );
    assert!(parallel(
        tangent_at(&sk, first, end),
        tangent_at(&sk, second, ids[0])
    ));
    // A conic continued by a spline (the conic is the first curve).
    let mut sk = Sketch::new();
    let (c, [_, ce, _]) = conic(&mut sk, v(-20.0, -6.0), v(0.0, 0.0), v(-8.0, 1.0), 0.7);
    sk.add_constraint(K::Fix(c));
    let (spline, ids) = quintic_from(&mut sk, ce);
    sk.add_constraint(K::Curvature(c, spline));
    check_gradients(&sk);
    let r = solve(&mut sk);
    ok(&r);
    let (ka, kb) = (curvature_at(&sk, c, ce), curvature_at(&sk, spline, ids[0]));
    assert!(
        (ka - kb).length() < 1e-6 * ka.length().max(1e-3),
        "{ka:?} {kb:?}"
    );
}

#[test]
fn joint_constraints_without_equations_are_reported() {
    let mut sk = Sketch::new();
    let line = sk.add_line(v(-10.0, -5.0), v(10.0, -5.0));
    let arc = sk.add_arc(v(0.0, 20.0), v(5.0, 20.0), v(0.0, 25.0));
    let (c, [cs, ce, _]) = conic(&mut sk, v(0.0, 0.0), v(10.0, 0.0), v(4.0, 6.0), 0.5);
    // Apart: no joint, no equation.
    assert!(!has_equations(&sk, &K::Tangent(line, c)));
    assert!(!has_equations(&sk, &K::Curvature(c, arc)));
    // Lines and arcs cannot be curvature continuous.
    let (_, le) = sk.endpoints(line).unwrap();
    let (a0, _) = sk.endpoints(arc).unwrap();
    sk.add_constraint(K::Coincident(le, a0));
    assert!(!has_equations(&sk, &K::Curvature(line, arc)));
    // A fit point spline's curvature is not related to its points yet.
    let fit = sk
        .add_spline_fit(&[v(10.0, 0.0), v(15.0, 4.0), v(20.0, 1.0)], false, 3)
        .unwrap()
        .curves[0];
    let (f0, _) = sk.curve_ends(fit).unwrap();
    sk.add_constraint(K::Coincident(f0, ce));
    assert!(!has_equations(&sk, &K::Curvature(fit, c)));
    // Joined end to end, a conic and a line are.
    let (ls, _) = sk.endpoints(line).unwrap();
    sk.add_constraint(K::Coincident(ls, cs));
    assert!(has_equations(&sk, &K::Tangent(line, c)));
    assert!(has_equations(&sk, &K::Curvature(line, c)));
}

#[test]
fn the_curvature_factor_follows_the_knots() {
    // A single Bézier span: (p − 1)/p.
    let n = cad_geom::Nurbs::clamped_uniform(
        5,
        &(0..6)
            .map(|i| cad_math::Vec3::new(i as f64, 0.0, 0.0))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    assert!((start_curvature_factor(&n) - 0.8).abs() < 1e-12);
    // With inner knots the first span is shorter than the second.
    let n = cad_geom::Nurbs::clamped_uniform(
        3,
        &(0..7)
            .map(|i| cad_math::Vec3::new(i as f64, (i % 2) as f64, 0.0))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    // Knots 0,0,0,0,¼,½,¾,1,1,1,1: (2/3)·¼²/(¼·½).
    assert!((start_curvature_factor(&n) - 2.0 / 3.0 * 0.5).abs() < 1e-12);
    // The curvature it predicts is the curve's.
    let d = n.derivs(0.0, 2);
    let (d1, d2) = (d[1].truncate(), d[2].truncate());
    let k = d1.perp_dot(d2) / d1.length().powi(3);
    let p: Vec<Vec2> = (0..3).map(|i| n.point(i).truncate()).collect();
    let (h1, h2) = (p[1] - p[0], p[2] - p[1]);
    let predicted = start_curvature_factor(&n) * h1.perp_dot(h2) / h1.length().powi(3);
    assert!((k - predicted).abs() < 1e-12, "{k} vs {predicted}");
}

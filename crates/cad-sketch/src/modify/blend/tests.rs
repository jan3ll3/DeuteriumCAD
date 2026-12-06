use super::*;
use crate::solver::{SolveStatus, solve, solve_with_drag};
use cad_math::Vec2;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn tol() -> Tolerance {
    Tolerance::default()
}

/// Outward unit tangent and curvature vector of `curve` at its end point
/// `end`, measured on the evaluated curve.
fn at_end(sk: &Sketch, curve: EntityId, end: EntityId) -> (Vec2, Vec2) {
    let (_, out, k) = end_state(sk, curve, end).unwrap();
    (out, k)
}

/// The blend leaves each curve smoothly: its end tangents continue the
/// curves', and with `g2` its curvature vectors are theirs.
fn assert_joins(sk: &Sketch, r: &BlendResult, curves: [EntityId; 2], g2: bool, why: &str) {
    let ends = [r.control_points[0], *r.control_points.last().unwrap()];
    for i in 0..2 {
        let p = sk.point(ends[i]).unwrap();
        let q = sk.point(r.joined[i]).unwrap();
        assert!(p.distance(q) < 1e-9, "{why}: joint {i} apart");
        let (t_curve, k_curve) = at_end(sk, curves[i], r.joined[i]);
        let (t_blend, k_blend) = at_end(sk, r.spline, ends[i]);
        // The curve continues into the blend: opposite outward tangents.
        assert!(
            (t_curve + t_blend).length() < 1e-7,
            "{why}: joint {i} not tangent: {t_curve:?} {t_blend:?}"
        );
        if g2 {
            let scale = k_curve.length().max(k_blend.length()).max(1e-3);
            assert!(
                (k_curve - k_blend).length() < 1e-6 * scale,
                "{why}: joint {i} curvature {k_curve:?} vs {k_blend:?}"
            );
        }
    }
}

/// An arc about (0, 0) of radius 10 from (10, 0) to (0, 10).
fn quarter_arc(sk: &mut Sketch) -> (EntityId, EntityId) {
    let arc = sk.add_arc(v(0.0, 0.0), v(10.0, 0.0), v(0.0, 10.0));
    let (_, end) = sk.endpoints(arc).unwrap();
    (arc, end)
}

#[test]
fn a_tangent_blend_joins_two_lines_with_a_cubic() {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let b = sk.add_line(v(30.0, 10.0), v(40.0, 10.0));
    let (_, ea) = sk.endpoints(a).unwrap();
    let (eb, _) = sk.endpoints(b).unwrap();
    let r = blend(&mut sk, a, ea, b, eb, Continuity::Tangent, &tol()).unwrap();
    assert_eq!(r.control_points.len(), 4);
    match &sk.entities[&r.spline] {
        Entity::Spline {
            degree,
            fit,
            closed,
            ..
        } => assert!(*degree == 3 && !*fit && !*closed),
        other => panic!("{other:?}"),
    }
    assert_eq!(r.report.created, vec![r.spline]);
    let kinds: Vec<ConstraintKind> = r
        .joints
        .iter()
        .map(|c| sk.constraints[c].kind.clone())
        .collect();
    assert_eq!(
        kinds,
        [
            ConstraintKind::Coincident(r.control_points[0], ea),
            ConstraintKind::Coincident(r.control_points[3], eb),
            ConstraintKind::Tangent(r.spline, a),
            ConstraintKind::Tangent(r.spline, b),
        ]
    );
    // The blend is made where its constraints hold: solving moves nothing.
    let before = sk.clone();
    let s = solve(&mut sk);
    assert_eq!(s.status, SolveStatus::Ok, "{s:?}");
    for (id, p) in before.points() {
        assert!(sk.point(id).unwrap().distance(p) < 1e-9);
    }
    assert_joins(&sk, &r, [a, b], false, "made");
    // Dragging the blend's free control points or the lines keeps it so.
    let r2 = solve_with_drag(&mut sk, r.control_points[1], v(14.0, 6.0));
    assert_eq!(r2.status, SolveStatus::Ok);
    assert_joins(&sk, &r, [a, b], false, "inner point dragged");
    let (sa, _) = sk.endpoints(a).unwrap();
    let r2 = solve_with_drag(&mut sk, sa, v(-3.0, -8.0));
    assert_eq!(r2.status, SolveStatus::Ok);
    assert_joins(&sk, &r, [a, b], false, "a line dragged");
}

#[test]
fn a_curvature_blend_matches_the_curvature_of_arcs_lines_conics_and_splines() {
    for case in ["arc-line", "arc-arc", "arc-conic", "line-spline"] {
        let mut sk = Sketch::new();
        let (a, ea) = match case {
            "line-spline" => {
                let l = sk.add_line(v(-10.0, 0.0), v(10.0, 0.0));
                let (_, e) = sk.endpoints(l).unwrap();
                (l, e)
            }
            _ => quarter_arc(&mut sk),
        };
        let (b, eb) = match case {
            "arc-line" => {
                let l = sk.add_line(v(40.0, 30.0), v(60.0, 30.0));
                (l, sk.endpoints(l).unwrap().0)
            }
            "arc-arc" => {
                let arc = sk.add_arc(v(40.0, 20.0), v(40.0, 26.0), v(34.0, 20.0));
                (arc, sk.endpoints(arc).unwrap().1)
            }
            "arc-conic" => {
                let made = sk
                    .add_conic_checked(v(30.0, 25.0), v(55.0, 5.0), v(50.0, 30.0), 0.7, false)
                    .unwrap();
                (made.curves[0], made.points[0].1)
            }
            _ => {
                let made = sk
                    .add_spline_control(
                        &[v(30.0, 12.0), v(38.0, 20.0), v(45.0, 10.0), v(52.0, 18.0)],
                        false,
                        3,
                    )
                    .unwrap();
                let sp = made.curves[0];
                (sp, sk.curve_ends(sp).unwrap().0)
            }
        };
        let r = blend(&mut sk, a, ea, b, eb, Continuity::Curvature, &tol()).unwrap();
        assert_eq!(r.control_points.len(), 6, "{case}");
        assert!(matches!(
            sk.constraints[&r.joints[2]].kind,
            ConstraintKind::Curvature(..)
        ));
        // Made G2: measured on the curves before any solve.
        assert_joins(&sk, &r, [a, b], true, &format!("{case} as made"));
        let before = sk.clone();
        let s = solve(&mut sk);
        assert_eq!(s.status, SolveStatus::Ok, "{case}: {s:?}");
        for (id, p) in before.points() {
            assert!(
                sk.point(id).unwrap().distance(p) < 1e-7,
                "{case}: the solve moved {id:?}"
            );
        }
        assert_joins(&sk, &r, [a, b], true, case);
        // The first curve's end moves out: the blend follows with the
        // curve's new curvature.
        let target = sk.point(r.joined[0]).unwrap() * 1.3;
        let r2 = solve_with_drag(&mut sk, r.joined[0], target);
        assert_eq!(r2.status, SolveStatus::Ok, "{case}");
        assert_joins(&sk, &r, [a, b], true, &format!("{case} after a drag"));
    }
}

#[test]
fn a_tangent_blend_is_g1_but_not_g2() {
    let mut sk = Sketch::new();
    let (a, ea) = quarter_arc(&mut sk);
    let l = sk.add_line(v(40.0, 30.0), v(60.0, 30.0));
    let (eb, _) = sk.endpoints(l).unwrap();
    let r = blend(&mut sk, a, ea, l, eb, Continuity::Tangent, &tol()).unwrap();
    assert_joins(&sk, &r, [a, l], false, "g1");
    // The cubic leaves the arc with a curvature of its own.
    let (_, k_arc) = at_end(&sk, a, ea);
    let (_, k_blend) = at_end(&sk, r.spline, r.control_points[0]);
    assert!((k_arc - k_blend).length() > 1e-3 * k_arc.length());
}

#[test]
fn picks_choose_the_ends_and_the_closest_ends_are_the_default() {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let b = sk.add_line(v(30.0, 10.0), v(20.0, 10.0));
    let (a0, a1) = sk.endpoints(a).unwrap();
    let (b0, b1) = sk.endpoints(b).unwrap();
    assert_eq!(closest_ends(&sk, a, b), Some((a1, b1)));
    assert_eq!(nearest_curve_end(&sk, a, v(1.0, 1.0)), Some(a0));
    assert_eq!(nearest_curve_end(&sk, b, v(29.0, 9.0)), Some(b0));
    let r = blend_picked(&mut sk.clone(), a, b, None, Continuity::Tangent, &tol()).unwrap();
    assert_eq!(r.joined, [a1, b1]);
    // The far ends can be joined too (the blend loops round).
    let r = blend_picked(
        &mut sk,
        a,
        b,
        Some([v(1.0, 1.0), v(29.0, 9.0)]),
        Continuity::Tangent,
        &tol(),
    )
    .unwrap();
    assert_eq!(r.joined, [a0, b0]);
    assert_eq!(solve(&mut sk).status, SolveStatus::Ok);
}

#[test]
fn what_cannot_be_blended_is_refused_and_nothing_changes() {
    let mut sk = Sketch::new();
    let line = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let (_, le) = sk.endpoints(line).unwrap();
    let circle = sk.add_circle(v(30.0, 0.0), 5.0);
    let fit = sk
        .add_spline_fit(&[v(20.0, 10.0), v(25.0, 14.0), v(30.0, 11.0)], false, 3)
        .unwrap()
        .curves[0];
    let (f0, _) = sk.curve_ends(fit).unwrap();
    let other = sk.add_line(v(10.0, 0.0), v(10.0, 8.0));
    let (o0, _) = sk.endpoints(other).unwrap();
    let before = sk.clone();
    let c = sk.center_of(circle).unwrap();
    for (b, eb, what) in [
        (circle, c, "circle"),
        (fit, f0, "fit point spline"),
        (line, le, "same curve"),
        (other, o0, "same place"),
    ] {
        let err = blend(&mut sk, line, le, b, eb, Continuity::Tangent, &tol()).unwrap_err();
        assert_eq!(sk, before, "{what}: {err}");
        assert!(!err.to_string().is_empty(), "{what}");
    }
    assert!(!blendable(&sk, circle) && !blendable(&sk, fit) && blendable(&sk, line));
    // A point that is not an end of the curve.
    let mid = sk.add_point(v(5.0, 0.0));
    let err = blend(&mut sk, line, mid, other, o0, Continuity::Curvature, &tol());
    assert!(err.is_err());
}

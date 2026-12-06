//! Inference rules, tolerance edges, refusals and determinism of the
//! automatic constraints, and the dimension scheme of Fully Define Sketch.

use super::*;
use crate::solver::solve;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn only(kinds: &[AutoKind]) -> AutoConstrainOptions {
    AutoConstrainOptions {
        kinds: kinds.to_vec(),
        ..Default::default()
    }
}

fn with_tol(linear: f64, angle_deg: f64) -> AutoConstrainOptions {
    AutoConstrainOptions {
        tol: Tolerance {
            linear,
            angular: angle_deg.to_radians(),
            param: PARAM_TOL,
        },
        ..Default::default()
    }
}

/// Runs AutoConstrain and checks what every run must leave behind: a sketch
/// that solves, has no more redundant equations than before and has the
/// degrees of freedom the result reports.
fn constrain(sk: &mut Sketch, opts: &AutoConstrainOptions) -> AutoConstrainResult {
    let before = solve(&mut sk.clone());
    let r = auto_constrain(sk, opts).expect("auto constrain");
    let after = solve(&mut sk.clone());
    assert_eq!(after.status, SolveStatus::Ok, "{r:?}");
    assert_eq!(after.redundant, before.redundant, "{r:?}");
    assert_eq!(after.dof, r.dof_after, "{r:?}");
    assert_eq!(r.dof_before, before.dof);
    assert_eq!(
        r.dof_before - r.dof_after,
        r.added
            .iter()
            .map(|(id, _)| equations(sk, &sk.constraints[id].kind))
            .sum::<usize>(),
        "every added equation took a degree of freedom: {r:?}"
    );
    r
}

/// Equations a constraint contributes.
fn equations(sk: &Sketch, k: &K) -> usize {
    match k {
        K::Coincident(..) | K::Concentric(..) | K::Midpoint(..) | K::Symmetric(..) => 2,
        K::Collinear(..) => 2,
        K::PointOnCurve(..)
        | K::Tangent(..)
        | K::Horizontal(..)
        | K::Vertical(..)
        | K::Parallel(..)
        | K::Perpendicular(..)
        | K::Equal(..)
        | K::HorizontalPoints(..)
        | K::VerticalPoints(..) => 1,
        k if k.is_dimension() => 1,
        _ => {
            let _ = sk;
            0
        }
    }
}

/// The added constraints, with the rule that found each.
fn added(sk: &Sketch, r: &AutoConstrainResult) -> Vec<(AutoKind, K)> {
    r.added
        .iter()
        .map(|(id, k)| (*k, sk.constraints[id].kind.clone()))
        .collect()
}

fn ends(sk: &Sketch, l: EntityId) -> (EntityId, EntityId) {
    sk.endpoints(l).unwrap()
}

fn pos(sk: &Sketch, p: EntityId) -> Vec2 {
    sk.point(p).unwrap()
}

/// Four separate lines that look like a 40 × 20 rectangle drawn by hand:
/// corners up to 0.005 mm apart, sides up to 0.3° off the axes.
fn hand_drawn_rectangle(sk: &mut Sketch) -> [EntityId; 4] {
    let c0 = v(0.0, 0.0);
    let c1 = v(40.0, 0.12);
    let c2 = v(40.1, 20.05);
    let c3 = v(-0.08, 19.97);
    [
        sk.add_line(c0, c1),
        sk.add_line(c1 + v(0.003, -0.002), c2),
        sk.add_line(c2 + v(-0.004, 0.003), c3),
        sk.add_line(c3 + v(0.002, 0.004), c0 + v(-0.003, 0.002)),
    ]
}

#[test]
fn a_hand_drawn_rectangle_gets_coincident_corners_and_horizontal_vertical_sides() {
    let mut sk = Sketch::new();
    let [l0, l1, l2, l3] = hand_drawn_rectangle(&mut sk);
    let r = constrain(&mut sk, &AutoConstrainOptions::default());
    assert_eq!(r.count(AutoKind::Coincident), 4, "{:?}", added(&sk, &r));
    assert_eq!(r.count(AutoKind::Horizontal), 2, "{:?}", added(&sk, &r));
    assert_eq!(r.count(AutoKind::Vertical), 2, "{:?}", added(&sk, &r));
    assert_eq!(
        r.added.len(),
        8,
        "nothing implied was added: {:?}",
        added(&sk, &r)
    );
    let kinds = added(&sk, &r);
    for (l, h) in [(l0, true), (l1, false), (l2, true), (l3, false)] {
        let want = if h { K::Horizontal(l) } else { K::Vertical(l) };
        assert!(
            kinds.iter().any(|(_, k)| *k == want),
            "{want:?} in {kinds:?}"
        );
    }
    // Position, width and height are left; the geometry is now exact and
    // moved by about the size of the gaps it closed.
    assert_eq!((r.dof_before, r.dof_after), (16, 4));
    for l in [l0, l2] {
        let (a, b) = ends(&sk, l);
        assert!((pos(&sk, a).y - pos(&sk, b).y).abs() < 1e-9);
    }
    for l in [l1, l3] {
        let (a, b) = ends(&sk, l);
        assert!((pos(&sk, a).x - pos(&sk, b).x).abs() < 1e-9);
    }
    let (_, e0) = ends(&sk, l0);
    let (s1, _) = ends(&sk, l1);
    assert!(pos(&sk, e0).distance(pos(&sk, s1)) < 1e-9);
    assert!(r.max_move > 0.0 && r.max_move < 0.15, "{}", r.max_move);
    // A second run finds everything in place.
    let again = constrain(&mut sk, &AutoConstrainOptions::default());
    assert!(again.added.is_empty(), "{:?}", added(&sk, &again));
}

#[test]
fn coincidence_respects_the_distance_tolerance() {
    for (gap, tolerance, expected) in [
        (0.009, DEFAULT_TOLERANCE, 1),
        (0.011, DEFAULT_TOLERANCE, 0),
        (0.011, 0.02, 1),
        (0.0, DEFAULT_TOLERANCE, 1),
    ] {
        let mut sk = Sketch::new();
        let a = sk.add_line(v(0.0, 0.0), v(30.0, 10.0));
        let b = sk.add_line(v(30.0 + gap, 10.0), v(50.0, -20.0));
        let r = constrain(&mut sk, &with_tol(tolerance, 0.5));
        assert_eq!(
            r.count(AutoKind::Coincident),
            expected,
            "gap {gap}, tolerance {tolerance}"
        );
        if expected == 1 {
            let k = added(&sk, &r)[0].1.clone();
            assert_eq!(k, K::Coincident(ends(&sk, a).1, ends(&sk, b).0));
        }
    }
}

#[test]
fn points_near_the_origin_are_tied_to_it() {
    let mut sk = Sketch::with_origin();
    let l = sk.add_line(v(0.004, -0.003), v(25.0, 13.0));
    let r = constrain(&mut sk, &only(&[AutoKind::Coincident]));
    assert_eq!(
        added(&sk, &r),
        vec![(
            AutoKind::Coincident,
            K::Coincident(ends(&sk, l).0, Sketch::ORIGIN)
        )]
    );
    // The origin is pinned: the line end moved onto it.
    assert!(pos(&sk, ends(&sk, l).0).length() < 1e-9);
    assert!(pos(&sk, Sketch::ORIGIN).length() < 1e-9);
}

#[test]
fn circles_and_arcs_with_nearby_centres_become_concentric() {
    let mut sk = Sketch::new();
    let c = sk.add_circle(v(10.0, 10.0), 5.0);
    let a = sk.add_arc(v(10.003, 9.998), v(18.0, 9.998), v(10.003, 17.998));
    // Coincident alone does not tie two centres: that is concentric's job.
    let r = constrain(&mut sk.clone(), &only(&[AutoKind::Coincident]));
    assert!(r.added.is_empty());
    let r = constrain(&mut sk, &AutoConstrainOptions::default());
    let kinds = added(&sk, &r);
    assert!(
        kinds.contains(&(AutoKind::Concentric, K::Concentric(c, a))),
        "{kinds:?}"
    );
    let (cc, ca) = (sk.center_of(c).unwrap(), sk.center_of(a).unwrap());
    assert!(pos(&sk, cc).distance(pos(&sk, ca)) < 1e-9);
}

#[test]
fn midpoints_and_points_on_curves() {
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(40.0, 0.0));
    let circle = sk.add_circle(v(0.0, 30.0), 10.0);
    let mid = sk.add_point(v(20.004, 0.003));
    let on = sk.add_point(v(31.0, -0.006));
    let on_circle = sk.add_point(v(10.007, 30.0));
    // Beyond the end of the segment: no constraint.
    let beyond = sk.add_point(v(45.0, 0.002));
    let r = constrain(
        &mut sk,
        &only(&[AutoKind::Midpoint, AutoKind::PointOnCurve]),
    );
    assert_eq!(
        added(&sk, &r),
        vec![
            (AutoKind::Midpoint, K::Midpoint(mid, l)),
            (AutoKind::PointOnCurve, K::PointOnCurve(on, l)),
            (AutoKind::PointOnCurve, K::PointOnCurve(on_circle, circle)),
        ],
        "the midpoint is not also put on the line, the far point is left alone"
    );
    assert!(pos(&sk, beyond).distance(v(45.0, 0.002)) < 1e-12);
    let (a, b) = ends(&sk, l);
    assert!(pos(&sk, mid).distance((pos(&sk, a) + pos(&sk, b)) * 0.5) < 1e-9);
}

/// A horizontal line from the origin to (20, 0) and an arc of radius 10
/// starting at its end, whose tangent there is `deg` degrees off the line.
fn line_and_arc(deg: f64, shared: bool) -> (Sketch, EntityId, EntityId) {
    let mut sk = Sketch::new();
    let line = sk.add_line(v(0.0, 0.0), v(20.0, 0.0));
    let tilt = deg.to_radians();
    // The radius at the joint is perpendicular to the line when tilt = 0.
    let center = v(20.0, 0.0) + Vec2::from_angle(FRAC_PI_2 + tilt) * 10.0;
    let start = v(20.0, 0.0);
    let end = center + (start - center).rotate(Vec2::from_angle(1.2));
    let arc = sk.add_arc(center, start, end);
    if shared {
        let (_, joint) = ends(&sk, line);
        let (old, _) = ends(&sk, arc);
        if let Some(Entity::Arc { start, .. }) = sk.entities.get_mut(&arc) {
            *start = joint;
        }
        sk.entities.shift_remove(&old);
        sk.meta.shift_remove(&old);
    }
    (sk, line, arc)
}

#[test]
fn tangency_is_inferred_at_joints_within_the_angle_tolerance() {
    for (deg, shared, expected) in [
        (0.2, true, true),
        (0.2, false, true),
        (0.45, true, true),
        (0.8, true, false),
        (2.0, false, false),
    ] {
        let (mut sk, line, arc) = line_and_arc(deg, shared);
        let r = constrain(&mut sk, &AutoConstrainOptions::default());
        let kinds = added(&sk, &r);
        let found = kinds
            .iter()
            .any(|(k, c)| *k == AutoKind::Tangent && *c == K::Tangent(line, arc));
        assert_eq!(found, expected, "{deg}° shared {shared}: {kinds:?}");
        if !shared {
            // The joint itself was found first.
            assert_eq!(r.count(AutoKind::Coincident), 1, "{kinds:?}");
        }
    }
    // Two arcs meeting smoothly.
    let mut sk = Sketch::new();
    let a = sk.add_arc(v(0.0, 0.0), v(10.0, 0.0), v(0.0, 10.0));
    let b = sk.add_arc(v(0.0, 20.0), v(0.0, 10.002), v(-10.0 + 0.001, 20.0));
    let r = constrain(&mut sk, &AutoConstrainOptions::default());
    let kinds = added(&sk, &r);
    assert!(
        kinds.contains(&(AutoKind::Tangent, K::Tangent(a, b))),
        "{kinds:?}"
    );
}

#[test]
fn collinear_lines() {
    // Slanted: one collinear constraint, no parallel on top.
    let mut sk = Sketch::new();
    let dir = Vec2::from_angle(30f64.to_radians());
    let normal = dir.perp();
    let a = sk.add_line(v(0.0, 0.0), dir * 20.0);
    let b = sk.add_line(dir * 30.0 + normal * 0.002, dir * 55.0 - normal * 0.001);
    let r = constrain(&mut sk, &AutoConstrainOptions::default());
    assert_eq!(
        added(&sk, &r),
        vec![(AutoKind::Collinear, K::Collinear(a, b))]
    );
    // Lines that are horizontal already only need to share a height: the
    // start of the second is put on the first.
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 5.0), v(10.0, 5.0));
    let b = sk.add_line(v(20.0, 5.004), v(35.0, 5.004));
    sk.add_constraint(K::Horizontal(a));
    sk.add_constraint(K::Horizontal(b));
    let r = constrain(&mut sk, &AutoConstrainOptions::default());
    assert_eq!(
        added(&sk, &r),
        vec![(AutoKind::Collinear, K::PointOnCurve(ends(&sk, b).0, a))]
    );
    // Lines that meet are parallel, not collinear (that would be redundant).
    let mut sk = Sketch::new();
    let pts = [v(0.0, 0.0), dir * 10.0, dir * 25.0 + normal * 0.03];
    let chain = sk.add_polyline(&pts, false);
    let r = constrain(&mut sk, &AutoConstrainOptions::default());
    assert_eq!(
        added(&sk, &r),
        vec![(AutoKind::Parallel, K::Parallel(chain[0], chain[1]))]
    );
}

#[test]
fn points_mirrored_about_a_construction_line_become_symmetric() {
    let mut sk = Sketch::new();
    let axis = sk.add_line(v(0.0, -10.0), v(0.0, 30.0));
    sk.set_construction(axis, true);
    let p = sk.add_point(v(-12.0, 7.0));
    let q = sk.add_point(v(12.004, 7.003));
    let far = sk.add_point(v(12.0, 18.0));
    let r = constrain(&mut sk, &only(&[AutoKind::Symmetric]));
    assert_eq!(
        added(&sk, &r),
        vec![(AutoKind::Symmetric, K::Symmetric(p, q, axis))]
    );
    assert!(pos(&sk, far).distance(v(12.0, 18.0)) < 1e-12);
    // A normal line is no symmetry axis.
    let mut sk = Sketch::new();
    sk.add_line(v(0.0, -10.0), v(0.0, 30.0));
    sk.add_point(v(-12.0, 7.0));
    sk.add_point(v(12.004, 7.003));
    assert!(
        constrain(&mut sk, &only(&[AutoKind::Symmetric]))
            .added
            .is_empty()
    );
}

#[test]
fn horizontal_and_vertical_respect_the_angle_tolerance() {
    let line_at = |sk: &mut Sketch, x: f64, deg: f64| {
        let a = v(x, 0.0);
        sk.add_line(a, a + Vec2::from_angle(deg.to_radians()) * 30.0)
    };
    let mut sk = Sketch::new();
    let h = line_at(&mut sk, 0.0, 0.4);
    let h_back = line_at(&mut sk, 100.0, 179.7);
    let off = line_at(&mut sk, 200.0, 0.6);
    let vert = line_at(&mut sk, 300.0, 89.6);
    let vert_down = line_at(&mut sk, 400.0, -90.3);
    let kinds = |sk: &mut Sketch, opts: &AutoConstrainOptions| {
        let r = constrain(sk, opts);
        added(sk, &r)
    };
    let hv = only(&[AutoKind::Horizontal, AutoKind::Vertical]);
    assert_eq!(
        kinds(&mut sk.clone(), &hv),
        vec![
            (AutoKind::Horizontal, K::Horizontal(h)),
            (AutoKind::Horizontal, K::Horizontal(h_back)),
            (AutoKind::Vertical, K::Vertical(vert)),
            (AutoKind::Vertical, K::Vertical(vert_down)),
        ]
    );
    // A wider angle takes the 0.6° line too.
    let wide = AutoConstrainOptions {
        kinds: hv.kinds.clone(),
        ..with_tol(DEFAULT_TOLERANCE, 1.0)
    };
    let found = kinds(&mut sk.clone(), &wide);
    assert!(found.contains(&(AutoKind::Horizontal, K::Horizontal(off))));
    // Only the kinds asked for.
    let found = kinds(&mut sk, &only(&[AutoKind::Vertical]));
    assert!(
        found.iter().all(|(k, _)| *k == AutoKind::Vertical),
        "{found:?}"
    );
    assert_eq!(found.len(), 2);
}

#[test]
fn parallel_perpendicular_and_equal() {
    let mut sk = Sketch::new();
    let dir = |deg: f64| Vec2::from_angle(deg.to_radians());
    // Two separate lines at 30° and 30.2°.
    let a = sk.add_line(v(0.0, 0.0), dir(30.0) * 20.0);
    let b = sk.add_line(v(0.0, 40.0), v(0.0, 40.0) + dir(30.2) * 30.0);
    // A corner of 90.3° and a far line at right angles to it (not touching).
    let c = sk.add_line(v(100.0, 0.0), v(100.0, 0.0) + dir(20.0) * 25.0);
    let (_, corner) = ends(&sk, c);
    let corner_at = pos(&sk, corner);
    let d_end = sk.add_point(corner_at + dir(110.3) * 15.0);
    let d = sk.add_line_between(corner, d_end);
    let far = sk.add_line(v(200.0, 0.0), v(200.0, 0.0) + dir(110.0) * 40.0);
    // Two circles of radius 5 and 5.004 far apart.
    let c1 = sk.add_circle(v(0.0, -50.0), 5.0);
    let c2 = sk.add_circle(v(40.0, -50.0), 5.004);
    let r = constrain(&mut sk, &AutoConstrainOptions::default());
    let kinds = added(&sk, &r);
    assert!(
        kinds.contains(&(AutoKind::Parallel, K::Parallel(a, b))),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(AutoKind::Perpendicular, K::Perpendicular(c, d))),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&(AutoKind::Parallel, K::Parallel(d, far))),
        "{kinds:?}"
    );
    assert!(
        !kinds.iter().any(
            |(_, k)| matches!(k, K::Perpendicular(_, x) | K::Perpendicular(x, _) if *x == far)
        ),
        "lines that do not touch get no perpendicular: {kinds:?}"
    );
    assert!(
        kinds.contains(&(AutoKind::Equal, K::Equal(c1, c2))),
        "{kinds:?}"
    );
    assert!((sk.radius(c1).unwrap() - sk.radius(c2).unwrap()).abs() < 1e-9);
    // Equal lengths within the tolerance only.
    let mut sk = Sketch::new();
    let l1 = sk.add_line(v(0.0, 0.0), v(20.0, 7.0));
    let len = v(20.0, 7.0).length();
    let l2 = sk.add_line(v(0.0, 30.0), v(0.0, 30.0) + dir(-40.0) * (len + 0.006));
    let l3 = sk.add_line(v(0.0, 60.0), v(0.0, 60.0) + dir(-70.0) * (len + 0.02));
    let r = constrain(&mut sk, &only(&[AutoKind::Equal]));
    assert_eq!(added(&sk, &r), vec![(AutoKind::Equal, K::Equal(l1, l2))]);
    let _ = l3;
}

#[test]
fn implied_constraints_are_not_added() {
    // A rectangle from the rectangle tool: its sides are parallel,
    // perpendicular and equal in pairs already.
    let mut sk = Sketch::new();
    sk.add_rectangle(v(0.0, 0.0), v(30.0, 20.0));
    let r = constrain(&mut sk, &AutoConstrainOptions::default());
    assert!(r.added.is_empty(), "{:?}", added(&sk, &r));
    assert!(
        r.redundant > 0,
        "the equal sides were judged redundant: {r:?}"
    );
    // A square: one equal makes the four sides equal.
    let mut sk = Sketch::new();
    let sides = sk.add_rectangle(v(0.0, 0.0), v(20.0, 20.004));
    let r = constrain(&mut sk, &AutoConstrainOptions::default());
    assert_eq!(
        added(&sk, &r),
        vec![(AutoKind::Equal, K::Equal(sides[0], sides[1]))]
    );
}

#[test]
fn conflicting_candidates_are_refused() {
    // A line held 0.3° off a fixed horizontal line by an angle dimension is
    // within the angle tolerance of horizontal and parallel, but neither can
    // be added.
    let mut sk = Sketch::new();
    let base = sk.add_line(v(0.0, 0.0), v(50.0, 0.0));
    sk.add_constraint(K::Fix(base));
    let theta = 0.3f64.to_radians();
    let l = sk.add_line(v(0.0, 10.0), v(0.0, 10.0) + Vec2::from_angle(theta) * 40.0);
    let angle = sk.add_constraint(K::Angle(base, l, theta));
    assert_eq!(solve(&mut sk).status, SolveStatus::Ok);
    let r = constrain(&mut sk, &AutoConstrainOptions::default());
    let kinds = added(&sk, &r);
    assert!(
        !kinds.iter().any(|(_, k)| matches!(
            k,
            K::Horizontal(x) | K::Parallel(_, x) | K::Parallel(x, _) if *x == l
        )),
        "{kinds:?}"
    );
    assert!(r.rejected >= 2, "{r:?}");
    assert_eq!(sk.constraints[&angle].kind, K::Angle(base, l, theta));
    let (a, b) = ends(&sk, l);
    let tilt = (pos(&sk, b) - pos(&sk, a)).to_angle();
    assert!(
        (tilt - theta).abs() < 1e-9,
        "the line kept its angle: {tilt}"
    );
}

#[test]
fn a_large_tolerance_does_not_collapse_small_features() {
    let mut sk = Sketch::new();
    sk.add_polyline(
        &[v(0.0, 0.0), v(40.0, 0.0), v(40.0, 20.0), v(0.0, 20.0)],
        true,
    );
    // A 0.5 mm line 0.3 mm from a corner.
    let tiny = sk.add_line(v(40.3, 0.0), v(40.8, 0.0));
    let r = constrain(&mut sk, &with_tol(1.0, 0.5));
    let (a, b) = ends(&sk, tiny);
    for (_, k) in added(&sk, &r) {
        if let K::Coincident(p, q) = k {
            assert!(![p, q].contains(&a) && ![p, q].contains(&b), "{k:?}");
        }
    }
    assert!((pos(&sk, b).x - pos(&sk, a).x - 0.5).abs() < 1e-6);
}

#[test]
fn an_unsolvable_sketch_is_refused_and_left_alone() {
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(10.0, 0.1));
    sk.add_constraint(K::Length(l, 10.0));
    sk.add_constraint(K::Length(l, 12.0));
    let before = sk.clone();
    assert!(matches!(
        auto_constrain(&mut sk, &AutoConstrainOptions::default()),
        Err(AutoError::Unsolvable(_))
    ));
    assert!(matches!(
        auto_dimension(&mut sk, &AutoDimensionOptions::default()),
        Err(AutoError::Unsolvable(_))
    ));
    assert_eq!(sk, before);
    // Tolerances out of range.
    let bad = with_tol(-1.0, 0.5);
    assert!(matches!(
        auto_constrain(&mut sk, &bad),
        Err(AutoError::Invalid(_))
    ));
    let bad = with_tol(0.01, 60.0);
    assert!(matches!(
        auto_constrain(&mut sk, &bad),
        Err(AutoError::Invalid(_))
    ));
}

/// A sketch with something for most rules.
fn mixed_sketch() -> Sketch {
    let mut sk = Sketch::with_origin();
    hand_drawn_rectangle(&mut sk);
    sk.add_circle(v(10.0, 10.003), 3.0);
    sk.add_circle(v(30.004, 10.0), 3.002);
    let axis = sk.add_line(v(20.0, -5.0), v(20.0, 25.0));
    sk.set_construction(axis, true);
    sk.add_line(v(50.0, 0.0), v(70.0, 10.004));
    sk.add_line(v(50.002, 20.0), v(70.0, 30.0));
    sk
}

#[test]
fn the_result_is_deterministic() {
    let sk = mixed_sketch();
    let opts = AutoConstrainOptions::default();
    let mut first = sk.clone();
    let r1 = constrain(&mut first, &opts);
    let mut second = sk.clone();
    let r2 = constrain(&mut second, &opts);
    assert_eq!(r1, r2);
    assert_eq!(first, second);
    // The order the entities are stored in does not matter: they are
    // visited by id.
    let mut shuffled = sk.clone();
    shuffled.entities.reverse();
    shuffled.meta.reverse();
    let r3 = constrain(&mut shuffled, &opts);
    assert_eq!(added(&first, &r1), added(&shuffled, &r3));
    assert!(r1.added.len() >= 10, "{:?}", added(&first, &r1));
    // Every rule found something here.
    for kind in [
        AutoKind::Coincident,
        AutoKind::Horizontal,
        AutoKind::Vertical,
        AutoKind::Symmetric,
        AutoKind::Equal,
        AutoKind::Parallel,
    ] {
        assert!(r1.count(kind) > 0, "{kind:?}: {:?}", added(&first, &r1));
    }
}

/// [`mixed_sketch`] with a projected (reference) line touched by two
/// separate parts, a line built on the origin itself and a fixed circle.
fn mixed_sketch_with_references() -> Sketch {
    let mut sk = mixed_sketch();
    let projected = sk.add_line(v(-30.0, -10.0), v(-30.0, 40.0));
    let (pa, pb) = ends(&sk, projected);
    for e in [projected, pa, pb] {
        sk.set_reference(e, true);
    }
    sk.add_point(v(-30.004, 5.0));
    sk.add_point(v(-29.996, 25.0));
    let tip = sk.add_point(v(-12.0, -14.0));
    sk.add_line_between(Sketch::ORIGIN, tip);
    let fixed = sk.add_circle(v(60.0, -20.0), 2.0);
    sk.add_constraint(K::Fix(fixed));
    sk
}

/// Solving only the parts a candidate touches decides every candidate as
/// solving the whole sketch does.
#[test]
fn part_by_part_trials_match_whole_sketch_trials() {
    let sk = mixed_sketch_with_references();
    let mut work = sk.clone();
    let r0 = solve_counts(&mut work);
    assert_eq!(r0.status, SolveStatus::Ok);
    let opts = AutoConstrainOptions::default();
    let (local, el) = constrain_run(&work, r0.dof, r0.redundant, &opts, true);
    let (whole, ew) = constrain_run(&work, r0.dof, r0.redundant, &opts, false);
    assert!(el.consistent());
    assert_eq!(added(&el.sk, &local), added(&ew.sk, &whole));
    assert_eq!(
        (
            local.dof_after,
            local.tried,
            local.redundant,
            local.rejected
        ),
        (
            whole.dof_after,
            whole.tried,
            whole.redundant,
            whole.rejected
        )
    );
    for (id, e) in &el.sk.entities {
        if let Entity::Point { pos: p } = e {
            assert!(pos(&ew.sk, *id).distance(*p) < 1e-8, "{id:?}");
        }
    }
    assert!(
        local.count(AutoKind::PointOnCurve) >= 2,
        "{:?}",
        added(&el.sk, &local)
    );
    // The same for the dimensions, on what AutoConstrain left.
    let mut work = el.sk.clone();
    let r1 = solve(&mut work);
    let under: HashSet<EntityId> = r1.under_constrained.iter().copied().collect();
    let dopts = AutoDimensionOptions::default();
    let (local, el) = dimension_run(&work, r1.dof, r1.redundant, &under, &dopts, true);
    let (whole, ew) = dimension_run(&work, r1.dof, r1.redundant, &under, &dopts, false);
    assert!(el.consistent());
    assert_eq!(local, whole);
    assert_eq!(local.dof_after, 0, "{local:?}");
    assert_eq!(
        kinds_of(&el.sk, &local.dimensions),
        kinds_of(&ew.sk, &whole.dimensions)
    );
}

#[test]
fn kind_names_round_trip() {
    for k in AutoKind::ALL {
        assert_eq!(AutoKind::from_name(k.name()), Some(k));
    }
    assert_eq!(
        AutoKind::from_name("Point On Curve"),
        Some(AutoKind::PointOnCurve)
    );
    assert_eq!(AutoKind::from_name("colinear"), Some(AutoKind::Collinear));
    assert_eq!(AutoKind::from_name("fix"), None);
    assert_eq!(
        DimensionScheme::from_name("Chain"),
        Some(DimensionScheme::Chain)
    );
    assert_eq!(DimensionScheme::from_name("ordinate"), None);
}

// ---------------------------------------------------------------------
// Fully Define Sketch
// ---------------------------------------------------------------------

fn dimension(sk: &mut Sketch, opts: &AutoDimensionOptions) -> AutoDimensionResult {
    let r = auto_dimension(sk, opts).expect("auto dimension");
    let check = solve(&mut sk.clone());
    assert_eq!(check.status, SolveStatus::Ok, "{r:?}");
    assert_eq!(check.redundant, 0, "never over-constrained: {r:?}");
    assert_eq!(check.dof, r.dof_after, "{r:?}");
    r
}

fn kinds_of(sk: &Sketch, ids: &[ConstraintId]) -> Vec<K> {
    ids.iter()
        .map(|id| sk.constraints[id].kind.clone())
        .collect()
}

fn approx(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn a_rectangle_with_a_hole_is_fully_defined() {
    let mut sk = Sketch::with_origin();
    let [bottom, right, top, left] = sk.add_rectangle(v(10.0, 5.0), v(50.0, 25.0));
    let hole = sk.add_circle(v(30.0, 15.0), 4.0);
    let before = sk.clone();
    let r = dimension(&mut sk, &AutoDimensionOptions::default());
    assert_eq!((r.dof_before, r.dof_after), (7, 0), "{r:?}");
    assert!(r.constraints.is_empty());
    let dims = kinds_of(&sk, &r.dimensions);
    let (p0, p1) = ends(&sk, bottom);
    let (_, p2) = ends(&sk, right);
    let center = sk.center_of(hole).unwrap();
    let o = Sketch::ORIGIN;
    assert_eq!(
        dims,
        vec![
            K::HorizontalDistance(p0, p1, 40.0),
            K::VerticalDistance(p1, p2, 20.0),
            K::Diameter(hole, 8.0),
            K::HorizontalDistance(o, p0, 10.0),
            K::HorizontalDistance(o, center, 30.0),
            K::VerticalDistance(o, p0, 5.0),
            K::VerticalDistance(o, center, 15.0),
        ]
    );
    let _ = (top, left);
    // Measured values: nothing moved.
    for (id, e) in &before.entities {
        if let Entity::Point { pos: p } = e {
            assert!(pos(&sk, *id).distance(*p) < 1e-9);
        }
    }
    // A second run has nothing left to do.
    let again = dimension(&mut sk, &AutoDimensionOptions::default());
    assert!(again.dimensions.is_empty() && again.constraints.is_empty());
    assert_eq!(again.tried, 0);
}

#[test]
fn slanted_lines_get_a_length_and_an_angle() {
    let mut sk = Sketch::with_origin();
    let lines = sk.add_polyline(&[v(5.0, 3.0), v(45.0, 3.0), v(60.0, 23.0)], false);
    sk.add_constraint(K::Horizontal(lines[0]));
    let r = dimension(&mut sk, &AutoDimensionOptions::default());
    assert_eq!(r.dof_after, 0, "{r:?}");
    let dims = kinds_of(&sk, &r.dimensions);
    assert!(dims.contains(&K::Length(lines[1], 25.0)), "{dims:?}");
    let angle = dims
        .iter()
        .find_map(|k| match k {
            K::Angle(a, b, t) if *a == lines[0] && *b == lines[1] => Some(*t),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no angle in {dims:?}"));
    assert!(approx(angle, (20f64).atan2(15.0)), "{}", angle.to_degrees());
    assert_eq!(
        dims.len(),
        5,
        "width, length, angle and the start: {dims:?}"
    );
    // A triangle with three lengths needs no angle.
    let mut sk = Sketch::with_origin();
    let tri = sk.add_polyline(&[v(5.0, 3.0), v(45.0, 3.0), v(20.0, 28.0)], true);
    sk.add_constraint(K::Horizontal(tri[0]));
    let r = dimension(&mut sk, &AutoDimensionOptions::default());
    assert_eq!(r.dof_after, 0);
    let dims = kinds_of(&sk, &r.dimensions);
    assert!(!dims.iter().any(|k| matches!(k, K::Angle(..))), "{dims:?}");
}

#[test]
fn chain_positions_follow_the_previous_point() {
    let build = || {
        let mut sk = Sketch::with_origin();
        let a = sk.add_rectangle(v(10.0, 5.0), v(30.0, 15.0));
        let b = sk.add_rectangle(v(50.0, 8.0), v(70.0, 18.0));
        (sk, a, b)
    };
    let o = Sketch::ORIGIN;
    let (mut sk, _, b) = build();
    let r = dimension(&mut sk, &AutoDimensionOptions::default());
    assert_eq!(r.dof_after, 0);
    let (b0, _) = ends(&sk, b[0]);
    let dims = kinds_of(&sk, &r.dimensions);
    assert!(
        dims.contains(&K::HorizontalDistance(o, b0, 50.0)),
        "{dims:?}"
    );
    assert!(dims.contains(&K::VerticalDistance(o, b0, 8.0)), "{dims:?}");
    let (mut sk, a, b) = build();
    let chain = AutoDimensionOptions {
        scheme: DimensionScheme::Chain,
        ..Default::default()
    };
    let r = dimension(&mut sk, &chain);
    assert_eq!(r.dof_after, 0);
    let dims = kinds_of(&sk, &r.dimensions);
    let (a0, a1) = ends(&sk, a[0]);
    let (_, a2) = ends(&sk, a[1]);
    let (b0, _) = ends(&sk, b[0]);
    // The second rectangle is placed from the first: 20 to its left edge.
    assert!(
        dims.contains(&K::HorizontalDistance(o, a0, 10.0)),
        "{dims:?}"
    );
    assert!(
        dims.contains(&K::HorizontalDistance(a2, b0, 20.0))
            || dims.contains(&K::HorizontalDistance(a1, b0, 20.0)),
        "{dims:?}"
    );
    // Vertically it is 3 above the bottom of the first.
    assert!(
        dims.contains(&K::VerticalDistance(a0, b0, 3.0))
            || dims.contains(&K::VerticalDistance(a1, b0, 3.0)),
        "{dims:?}"
    );
    assert!(
        !dims
            .iter()
            .any(|k| matches!(k, K::HorizontalDistance(x, y, _) if *x == o && *y == b0))
    );
}

#[test]
fn a_zero_offset_becomes_an_alignment() {
    let mut sk = Sketch::with_origin();
    let c = sk.add_circle(v(0.0, 12.0), 3.0);
    let r = dimension(&mut sk, &AutoDimensionOptions::default());
    assert_eq!(r.dof_after, 0);
    let center = sk.center_of(c).unwrap();
    assert_eq!(
        kinds_of(&sk, &r.constraints),
        vec![K::VerticalPoints(Sketch::ORIGIN, center)]
    );
    assert_eq!(
        kinds_of(&sk, &r.dimensions),
        vec![
            K::Diameter(c, 6.0),
            K::VerticalDistance(Sketch::ORIGIN, center, 12.0)
        ]
    );
}

#[test]
fn a_datum_and_an_entity_selection() {
    let mut sk = Sketch::with_origin();
    let rect = sk.add_rectangle(v(10.0, 8.0), v(30.0, 18.0));
    let hole = sk.add_circle(v(20.0, 13.0), 2.0);
    let datum = sk.add_point(v(5.0, 5.0));
    // Only the hole: its size and position, the rectangle stays free.
    let mut only_hole = sk.clone();
    let r = dimension(
        &mut only_hole,
        &AutoDimensionOptions {
            entities: vec![hole],
            ..Default::default()
        },
    );
    assert_eq!(r.dimensions.len(), 3);
    assert_eq!(r.dof_after, 4 + 2, "the rectangle and the datum point");
    // From a datum point: located from the origin, then the rest from it.
    let r = dimension(
        &mut sk,
        &AutoDimensionOptions {
            datum: Some(datum),
            ..Default::default()
        },
    );
    assert_eq!(r.dof_after, 0);
    assert_eq!(r.datum, Some(datum));
    let dims = kinds_of(&sk, &r.dimensions);
    let o = Sketch::ORIGIN;
    let (p0, _) = ends(&sk, rect[0]);
    assert!(
        dims.contains(&K::HorizontalDistance(o, datum, 5.0)),
        "{dims:?}"
    );
    assert!(
        dims.contains(&K::VerticalDistance(o, datum, 5.0)),
        "{dims:?}"
    );
    assert!(
        dims.contains(&K::HorizontalDistance(datum, p0, 5.0)),
        "{dims:?}"
    );
    assert!(
        dims.contains(&K::VerticalDistance(datum, p0, 3.0)),
        "{dims:?}"
    );
    // A curve is no datum; unknown entities are reported.
    assert!(matches!(
        auto_dimension(
            &mut sk.clone(),
            &AutoDimensionOptions {
                datum: Some(hole),
                ..Default::default()
            }
        ),
        Err(AutoError::Invalid(_))
    ));
    assert!(matches!(
        auto_dimension(
            &mut sk,
            &AutoDimensionOptions {
                entities: vec![EntityId(999)],
                ..Default::default()
            }
        ),
        Err(AutoError::UnknownEntity(EntityId(999)))
    ));
}

#[test]
fn arcs_ellipses_and_splines_are_fully_defined() {
    let mut sk = Sketch::with_origin();
    sk.add_arc(v(20.0, 10.0), v(28.0, 10.0), v(20.0, 18.0));
    sk.add_ellipse(v(-20.0, 10.0), v(-10.0, 14.0), 3.0)
        .expect("ellipse");
    sk.add_spline(&[v(0.0, -20.0), v(10.0, -15.0), v(20.0, -22.0)], false);
    sk.add_point(v(-7.0, -9.0));
    // Both schemes get there.
    for scheme in [DimensionScheme::Baseline, DimensionScheme::Chain] {
        let mut work = sk.clone();
        let opts = AutoDimensionOptions {
            scheme,
            ..Default::default()
        };
        let r = dimension(&mut work, &opts);
        assert_eq!((r.dof_before, r.dof_after), (18, 0), "{scheme:?}: {r:?}");
        assert!(
            r.dimensions
                .iter()
                .any(|id| matches!(work.constraints[id].kind, K::Radius(..))),
            "the arc's radius"
        );
        let again = dimension(&mut work, &opts);
        assert!(again.dimensions.is_empty() && again.constraints.is_empty());
    }
}

/// Repeated hand-drawn features: each gets its corners and sides, the
/// equal ones are tied together once, and the dimensions then size the
/// first of each kind and place every one.
#[test]
fn a_grid_of_hand_drawn_rectangles_is_fully_defined() {
    let mut sk = Sketch::with_origin();
    for i in 0..2 {
        for j in 0..2 {
            let o = v(60.0 * i as f64 + 7.0, 40.0 * j as f64 + 3.0);
            let c1 = o + v(40.0, 0.12);
            let c2 = o + v(40.1, 20.05);
            let c3 = o + v(-0.08, 19.97);
            sk.add_line(o, c1);
            sk.add_line(c1 + v(0.003, -0.002), c2);
            sk.add_line(c2 + v(-0.004, 0.003), c3);
            sk.add_line(c3 + v(0.002, 0.004), o + v(-0.003, 0.002));
            sk.add_circle(o + v(20.0, 10.0), 4.0);
        }
    }
    let r = constrain(&mut sk, &AutoConstrainOptions::default());
    assert_eq!(r.count(AutoKind::Coincident), 16);
    assert_eq!(
        r.count(AutoKind::Horizontal) + r.count(AutoKind::Vertical),
        16
    );
    // Equal sides across the rectangles and equal holes: one each per copy.
    assert_eq!(r.count(AutoKind::Equal), 9, "{:?}", added(&sk, &r));
    assert_eq!(r.dof_after, 4 * 4 + 4 * 3 - 9);
    let d = dimension(&mut sk, &AutoDimensionOptions::default());
    assert_eq!(d.dof_after, 0, "{d:?}");
    // Width, height and diameter once, then where each rectangle and hole is.
    assert_eq!(d.dimensions.len(), 3 + 4 * 2 + 4 * 2, "{d:?}");
}

#[test]
fn auto_constrain_then_auto_dimension_fully_defines_a_hand_drawn_sketch() {
    let mut sk = Sketch::with_origin();
    hand_drawn_rectangle(&mut sk);
    sk.add_circle(v(20.0, 10.0), 4.0);
    constrain(&mut sk, &AutoConstrainOptions::default());
    let r = dimension(&mut sk, &AutoDimensionOptions::default());
    assert_eq!(r.dof_after, 0, "{r:?}");
}

// ---------------------------------------------------------------------
// Decisions without a solve, and the rules as they were written before
// ---------------------------------------------------------------------

/// An imported drawing: `n` octagons of separate lines, each line's ends a
/// hair from its neighbours' (as `solver_perf_large_constrained_sketches`
/// has it).
fn octagons(n: usize) -> Sketch {
    let mut sk = Sketch::with_origin();
    for k in 0..n {
        let c = v((k % 5) as f64 * 20.0 + 10.0, (k / 5) as f64 * 20.0 + 10.0);
        let corner =
            |i: usize| c + Vec2::from_angle(i as f64 / 8.0 * std::f64::consts::TAU + 0.3) * 6.0;
        for i in 0..8 {
            sk.add_line(corner(i) + v(0.002, -0.001), corner(i + 1));
        }
    }
    sk
}

/// Hand-drawn rectangles in a grid, each with a hole (as in
/// `a_grid_of_hand_drawn_rectangles_is_fully_defined`).
fn rectangle_grid(rows: usize, cols: usize) -> Sketch {
    let mut sk = Sketch::with_origin();
    for i in 0..cols {
        for j in 0..rows {
            let o = v(60.0 * i as f64 + 7.0, 40.0 * j as f64 + 3.0);
            let c1 = o + v(40.0, 0.12);
            let c2 = o + v(40.1, 20.05);
            let c3 = o + v(-0.08, 19.97);
            sk.add_line(o, c1);
            sk.add_line(c1 + v(0.003, -0.002), c2);
            sk.add_line(c2 + v(-0.004, 0.003), c3);
            sk.add_line(c3 + v(0.002, 0.004), o + v(-0.003, 0.002));
            sk.add_circle(o + v(20.0, 10.0), 4.0 + 0.001 * (i + j) as f64);
        }
    }
    sk
}

/// Lines and arcs for the rules the others do not reach: tangent joints,
/// collinear pieces, a point near the middle of a line, a T junction at
/// right angles, an ellipse, a spline and a free point.
fn curves_sketch() -> Sketch {
    let (mut sk, _, _) = line_and_arc(0.2, false);
    sk.add_arc(v(0.0, 0.0), v(-10.0, 0.0), v(0.0, -10.002));
    sk.add_line(v(30.0, -5.0), v(40.0, -5.002));
    sk.add_line(v(45.0, -5.001), v(60.0, -5.0));
    sk.add_point(v(35.0, -4.999));
    sk.add_line(v(50.0, -5.003), v(50.004, 10.0));
    sk.add_ellipse(v(-20.0, 10.0), v(-10.0, 14.0), 3.0)
        .expect("ellipse");
    sk.add_spline(&[v(0.0, -20.0), v(10.0, -15.0), v(20.0, -22.0)], false);
    sk.add_point(v(-7.0, -9.0));
    // A tangency and a collinearity stated before AutoConstrain closes the
    // gaps at their joints: the tangency's equation takes another form once
    // the joint is there, the collinearity loses one.
    let l = sk.add_line(v(70.0, 0.0), v(80.0, 0.0));
    let arc = sk.add_arc(v(80.0, 5.0), v(80.003, 0.0), v(85.0, 5.0));
    sk.add_constraint(K::Tangent(l, arc));
    let a = sk.add_line(v(90.0, 30.0), v(100.0, 30.0));
    let b = sk.add_line(v(100.004, 30.0), v(110.0, 30.0));
    sk.add_constraint(K::Collinear(a, b));
    sk
}

/// AutoConstrain, then Auto Dimension with `scheme`, on a copy of `sk`;
/// with `exact` the solver decides every candidate.
fn auto_both(
    sk: &Sketch,
    scheme: DimensionScheme,
    exact: bool,
) -> (Sketch, AutoConstrainResult, AutoDimensionResult) {
    let _exact = exact.then(ExactTrials::set);
    let mut work = sk.clone();
    let ac = auto_constrain(&mut work, &AutoConstrainOptions::default()).expect("autoconstrain");
    let opts = AutoDimensionOptions {
        scheme,
        ..Default::default()
    };
    let ad = auto_dimension(&mut work, &opts).expect("auto dimension");
    (work, ac, ad)
}

/// The candidates that hold already are decided from the factorization of
/// the Jacobian kept as constraints are added (`solver::Incremental`), the
/// others by solving the parts they touch: the constraints and dimensions
/// added, their values, the counts and every coordinate are those of
/// deciding every candidate by solving. (Every candidate also checks, in
/// debug builds, that the system kept is the one the solver builds.)
#[test]
fn candidates_decided_without_a_solve_are_decided_as_the_solver_decides() {
    let fixtures = [
        ("mixed", mixed_sketch()),
        ("mixed, with references", mixed_sketch_with_references()),
        ("octagons", octagons(12)),
        ("rectangles", rectangle_grid(2, 3)),
        ("curves", curves_sketch()),
    ];
    for (name, sk) in &fixtures {
        for scheme in [DimensionScheme::Baseline, DimensionScheme::Chain] {
            let before = decided_without_solve();
            let fast = auto_both(sk, scheme, false);
            let decided = decided_without_solve() - before;
            let exact = auto_both(sk, scheme, true);
            assert_eq!(fast.1, exact.1, "{name} {scheme:?}: AutoConstrain");
            assert_eq!(fast.2, exact.2, "{name} {scheme:?}: Auto Dimension");
            assert_eq!(fast.0, exact.0, "{name} {scheme:?}: the sketch");
            assert!(
                decided > 0,
                "{name} {scheme:?}: some candidates hold already"
            );
        }
    }
    // Most of an import is decided without a solve.
    let before = decided_without_solve();
    let (_, ac, ad) = auto_both(&octagons(12), DimensionScheme::Baseline, false);
    let decided = decided_without_solve() - before;
    assert!(
        decided * 10 > (ac.tried + ad.tried) * 6,
        "{decided} of {} candidates",
        ac.tried + ad.tried
    );
}

/// What deciding a candidate without a solve says is what solving the sketch
/// with it says: the degrees of freedom and redundant equations before and
/// after.
#[test]
fn a_decision_without_a_solve_counts_as_the_solver_counts() {
    let mut sk = Sketch::with_origin();
    let r = sk.add_rectangle(v(0.0, 0.0), v(10.0, 6.0));
    let (a, b) = ends(&sk, r[0]);
    let (_, d) = ends(&sk, r[1]);
    solve(&mut sk);
    let solver_says = |sk: &Sketch, k: &K| {
        let base = solve(&mut sk.clone());
        let mut trial = sk.clone();
        trial.add_constraint(k.clone());
        let r = solve(&mut trial);
        if r.dof >= base.dof {
            Decision::Implied
        } else if r.redundant > base.redundant {
            Decision::Redundant
        } else {
            Decision::Independent(base.dof - r.dof)
        }
    };
    let mut fast = crate::solver::Incremental::new(&sk).expect("a plain sketch");
    for k in [
        // The opposite sides are parallel already.
        K::Parallel(r[0], r[2]),
        K::Equal(r[0], r[2]),
        // A size and a position.
        K::Length(r[0], 10.0),
        K::HorizontalDistance(Sketch::ORIGIN, a, 0.0),
        // One equation, implied (the ends of a horizontal side are level).
        K::HorizontalPoints(a, b),
        K::Symmetric(a, d, r[1]),
    ] {
        let said = solver_says(&sk, &k);
        if let Some(decided) = fast.decide(&sk, &k) {
            assert_eq!(decided, said, "{k:?}");
        }
    }
    assert_eq!(
        fast.decide(&sk, &K::Parallel(r[0], r[2])),
        Some(Decision::Implied)
    );
    // A candidate that does not hold moves the geometry: the solver decides.
    assert_eq!(fast.decide(&sk, &K::Length(r[0], 12.0)), None);
    // Added, it changes what follows.
    assert_eq!(
        fast.decide(&sk, &K::Length(r[0], 10.0)),
        Some(Decision::Independent(1))
    );
    let id = sk.add_constraint(K::Length(r[0], 10.0));
    fast.accept(&sk, id);
    assert!(fast.matches(&sk));
    assert_eq!(
        fast.decide(&sk, &K::Length(r[2], 10.0)),
        Some(Decision::Implied)
    );
}

/// [`Parts::sketch_of`] goes from the parts to their constraints; the copy
/// it makes is the one a scan of the whole sketch makes.
#[test]
fn the_copy_of_some_parts_is_that_of_a_scan_of_the_sketch() {
    // The scan: every active constraint on the parts, every entity they
    // use, in the order of the sketch.
    fn scanned(p: &Parts, sk: &Sketch, roots: &[EntityId], also: &[EntityId]) -> Sketch {
        let keep: HashSet<EntityId> = roots
            .iter()
            .filter_map(|r| p.members.get(r))
            .flatten()
            .copied()
            .collect();
        let mut extra: HashSet<EntityId> = also
            .iter()
            .filter(|id| !keep.contains(id))
            .copied()
            .collect();
        let mut constraints = Vec::new();
        for (cid, c) in &sk.constraints {
            let refs = c.kind.references();
            if c.is_active() && refs.iter().any(|r| keep.contains(r)) {
                extra.extend(refs.into_iter().filter(|r| !keep.contains(r)));
                constraints.push((*cid, c.clone()));
            }
        }
        let points: Vec<EntityId> = keep
            .iter()
            .chain(extra.iter())
            .filter_map(|id| sk.entities.get(id))
            .flat_map(|e| e.points())
            .collect();
        extra.extend(points.into_iter().filter(|p| !keep.contains(p)));
        let mut sub = Sketch::new();
        for (id, e) in &sk.entities {
            if keep.contains(id) || extra.contains(id) {
                sub.entities.insert(*id, e.clone());
                sub.meta
                    .insert(*id, sk.meta.get(id).cloned().unwrap_or_default());
            }
        }
        for (cid, c) in constraints {
            sub.constraints.insert(cid, c);
        }
        sub
    }
    let mut sk = mixed_sketch_with_references();
    auto_constrain(
        &mut sk,
        &only(&[AutoKind::Coincident, AutoKind::Horizontal]),
    )
    .expect("autoconstrain");
    // A driven dimension takes no part.
    let l = lines(&sk)[0];
    let driven = sk.add_constraint(K::Length(l, 5.0));
    sk.constraints.get_mut(&driven).unwrap().driven = true;
    let p = Parts::of(&sk);
    let mut roots: Vec<EntityId> = p.members.keys().copied().collect();
    roots.sort();
    for (i, r) in roots.iter().enumerate() {
        let also = [Sketch::ORIGIN, *r];
        assert_eq!(
            p.sketch_of(&sk, &[*r], &also),
            scanned(&p, &sk, &[*r], &also)
        );
        if let Some(s) = roots.get(i + 1) {
            assert_eq!(
                p.sketch_of(&sk, &[*r, *s], &[]),
                scanned(&p, &sk, &[*r, *s], &[])
            );
        }
    }
}

/// The rules as they were written before the line pairs and their classes
/// were worked out once per rule (the reference of
/// `the_rules_find_the_candidates_they_found_before`).
mod before {
    use super::super::*;

    pub fn parallel_dirs(rel: &Relations, a: Dir, b: Dir) -> bool {
        if rel.dir.same(a, b) {
            return true;
        }
        let pb = rel.partners(b);
        rel.partners(a).iter().any(|x| pb.contains(x))
    }

    pub fn perpendicular_dirs(rel: &Relations, a: Dir, b: Dir) -> bool {
        rel.partners(a).contains(&rel.dir.find(b))
    }

    pub fn implied(rel: &Relations, sk: &Sketch, c: &Cand) -> bool {
        if let Some((a, b)) = c.carrier {
            return rel.carrier.same(a, b);
        }
        if rel.exists(&c.kind) {
            return true;
        }
        match &c.kind {
            K::Coincident(a, b) | K::Symmetric(a, b, _) => rel.same.same(*a, *b),
            K::Concentric(a, b) => match (sk.center_of(*a), sk.center_of(*b)) {
                (Some(x), Some(y)) => rel.same.same(x, y),
                _ => false,
            },
            K::Midpoint(p, l) | K::PointOnCurve(p, l) => sk
                .endpoints(*l)
                .is_some_and(|(s, e)| rel.same.same(*p, s) || rel.same.same(*p, e)),
            K::Horizontal(l) => parallel_dirs(rel, Dir::Line(*l), Dir::Horizontal),
            K::Vertical(l) => parallel_dirs(rel, Dir::Line(*l), Dir::Vertical),
            K::Parallel(a, b) => parallel_dirs(rel, Dir::Line(*a), Dir::Line(*b)),
            K::Perpendicular(a, b) => perpendicular_dirs(rel, Dir::Line(*a), Dir::Line(*b)),
            K::Equal(a, b) => rel.size.same(*a, *b),
            _ => false,
        }
    }

    pub fn midpoint(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
        let mut out = Vec::new();
        for l in lines(sk) {
            let Some(s) = seg(sk, l) else { continue };
            if tol.zero(s.len()) {
                continue;
            }
            let m = s.mid();
            for &(p, pp) in &topo.points {
                if s.ends().iter().any(|e| rel.same.same(p, *e))
                    || (topo.is_ref(p) && topo.is_ref(l))
                {
                    continue;
                }
                if small_gap(tol, pp.distance(m), s.len().min(topo.scale(sk, p))) {
                    out.push(Cand::new(K::Midpoint(p, l)));
                }
            }
        }
        out
    }

    pub fn tangent(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
        let curves = ids_where(sk, |e| {
            matches!(e, Entity::Line { .. } | Entity::Arc { .. })
        });
        let mut out = Vec::new();
        for (i, &a) in curves.iter().enumerate() {
            for &b in &curves[i + 1..] {
                if topo.is_ref(a) && topo.is_ref(b) {
                    continue;
                }
                let Some((angle, _)) = tangent_deviation(sk, &rel.joint, a, b) else {
                    continue;
                };
                if tol.angle_eq(angle, 0.0) {
                    out.push(Cand::new(K::Tangent(a, b)));
                }
            }
        }
        out
    }

    pub fn collinear(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
        let segs: Vec<(EntityId, Seg)> = lines(sk)
            .into_iter()
            .filter_map(|l| Some((l, seg(sk, l)?)))
            .filter(|(_, s)| !tol.zero(s.len()))
            .collect();
        let mut out = Vec::new();
        for (i, &(a, s)) in segs.iter().enumerate() {
            for &(b, t) in &segs[i + 1..] {
                if (topo.is_ref(a) && topo.is_ref(b)) || rel.carrier.same(a, b) || rel.meet(&s, &t)
                {
                    continue;
                }
                if !tol.angle_eq(angle_between(s.dir(), t.dir()), 0.0) {
                    continue;
                }
                let offset = s
                    .carrier_distance(t.a)
                    .max(s.carrier_distance(t.b))
                    .max(t.carrier_distance(s.a))
                    .max(t.carrier_distance(s.b));
                if !small_gap(tol, offset, s.len().min(t.len())) {
                    continue;
                }
                let kind = if parallel_dirs(rel, Dir::Line(a), Dir::Line(b)) {
                    K::PointOnCurve(t.start, a)
                } else {
                    K::Collinear(a, b)
                };
                out.push(Cand {
                    kind,
                    carrier: Some((a, b)),
                });
            }
        }
        out
    }

    fn line_pairs(
        sk: &Sketch,
        topo: &Topo,
        tol: &Tolerance,
        mut keep: impl FnMut(EntityId, &Seg, EntityId, &Seg) -> bool,
    ) -> Vec<(EntityId, EntityId)> {
        let segs: Vec<(EntityId, Seg)> = lines(sk)
            .into_iter()
            .filter_map(|l| Some((l, seg(sk, l)?)))
            .filter(|(_, s)| !tol.zero(s.len()))
            .collect();
        let mut out = Vec::new();
        for (i, (a, s)) in segs.iter().enumerate() {
            for (b, t) in &segs[i + 1..] {
                if !(topo.is_ref(*a) && topo.is_ref(*b)) && keep(*a, s, *b, t) {
                    out.push((*a, *b));
                }
            }
        }
        out
    }

    pub fn parallel(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
        line_pairs(sk, topo, tol, |a, s, b, t| {
            !parallel_dirs(rel, Dir::Line(a), Dir::Line(b))
                && tol.angle_eq(angle_between(s.dir(), t.dir()), 0.0)
        })
        .into_iter()
        .map(|(a, b)| Cand::new(K::Parallel(a, b)))
        .collect()
    }

    pub fn perpendicular(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
        let touch = |s: &Seg, t: &Seg| {
            rel.meet(s, t)
                || [t.a, t.b].iter().any(|p| tol.zero(s.distance(*p)))
                || [s.a, s.b].iter().any(|p| tol.zero(t.distance(*p)))
        };
        line_pairs(sk, topo, tol, |a, s, b, t| {
            touch(s, t)
                && !perpendicular_dirs(rel, Dir::Line(a), Dir::Line(b))
                && tol.angle_eq(FRAC_PI_2 - angle_between(s.dir(), t.dir()), 0.0)
        })
        .into_iter()
        .map(|(a, b)| Cand::new(K::Perpendicular(a, b)))
        .collect()
    }

    pub fn equal(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
        let mut pairs = line_pairs(sk, topo, tol, |a, s, b, t| {
            !rel.size.same(a, b) && small_gap(tol, (s.len() - t.len()).abs(), s.len().min(t.len()))
        });
        let rounds: Vec<(EntityId, f64)> = ids_where(sk, |e| {
            matches!(e, Entity::Circle { .. } | Entity::Arc { .. })
        })
        .into_iter()
        .filter_map(|id| Some((id, sk.radius(id).ok()?)))
        .filter(|(_, r)| !tol.zero(*r))
        .collect();
        for (i, &(a, ra)) in rounds.iter().enumerate() {
            for &(b, rb) in &rounds[i + 1..] {
                if !(topo.is_ref(a) && topo.is_ref(b))
                    && !rel.size.same(a, b)
                    && small_gap(tol, (ra - rb).abs(), ra.min(rb))
                {
                    pairs.push((a, b));
                }
            }
        }
        pairs.sort();
        pairs
            .into_iter()
            .map(|(a, b)| Cand::new(K::Equal(a, b)))
            .collect()
    }

    pub fn angle_dim(sk: &Sketch, rel: &Relations, l: EntityId, tol: &Tolerance) -> Option<K> {
        let s = seg(sk, l)?;
        let axis = |m: EntityId| {
            parallel_dirs(rel, Dir::Line(m), Dir::Horizontal)
                || parallel_dirs(rel, Dir::Line(m), Dir::Vertical)
        };
        if tol.zero(s.len()) || axis(l) {
            return None;
        }
        let others: Vec<(EntityId, Seg)> = lines(sk)
            .into_iter()
            .filter(|m| *m != l)
            .filter_map(|m| Some((m, seg(sk, m)?)))
            .filter(|(_, t)| {
                !tol.zero(t.len()) && !tol.angle_eq(angle_between(s.dir(), t.dir()), 0.0)
            })
            .collect();
        let reference = others
            .iter()
            .filter(|(_, t)| rel.meet(&s, t))
            .min_by_key(|(m, _)| (!axis(*m), *m))
            .or_else(|| others.iter().find(|(m, _)| axis(*m)))
            .map(|(m, _)| *m)?;
        let theta = K::Angle(reference, l, FRAC_PI_2).measure(sk)?;
        Some(K::Angle(reference, l, theta))
    }
}

/// The rules for pairs of lines work their classes out once per rule and
/// test the cheap things first, the angle dimensions look only at the lines
/// that meet: what they find is what the rules as they were written before
/// find, in the same order, on sketches with and without relations, with
/// the default and with a coarse tolerance.
#[test]
fn the_rules_find_the_candidates_they_found_before() {
    let mut cases: Vec<(String, Sketch)> = Vec::new();
    for (name, sk) in [
        ("mixed", mixed_sketch()),
        ("mixed, with references", mixed_sketch_with_references()),
        ("octagons", octagons(6)),
        ("rectangles", rectangle_grid(2, 2)),
        ("curves", curves_sketch()),
    ] {
        cases.push((name.into(), sk.clone()));
        // With joints, directions and sizes known.
        for kinds in [
            vec![AutoKind::Coincident],
            vec![
                AutoKind::Coincident,
                AutoKind::Horizontal,
                AutoKind::Vertical,
                AutoKind::Perpendicular,
            ],
            AutoKind::ALL.to_vec(),
        ] {
            let mut work = sk.clone();
            auto_constrain(&mut work, &only(&kinds)).expect("autoconstrain");
            cases.push((format!("{name} after {kinds:?}"), work));
        }
    }
    // A comb of lines at right angles to one spine, every tooth constrained
    // perpendicular: more than sixteen pairs at right angles.
    let mut comb = Sketch::with_origin();
    let spine = comb.add_line(v(0.0, 0.0), v(200.0, 0.0));
    for i in 0..20 {
        let x = 5.0 + 10.0 * i as f64;
        let tooth = comb.add_line(v(x, 0.0), v(x + 0.01 * i as f64, 20.0));
        comb.add_constraint(K::Perpendicular(spine, tooth));
    }
    comb.add_line(v(0.0, 30.0), v(200.0, 30.05));
    comb.add_line(v(3.0, 0.0), v(3.0, 25.0));
    cases.push(("comb".into(), comb));
    let coarse = Tolerance {
        linear: 0.05,
        angular: 2f64.to_radians(),
        param: PARAM_TOL,
    };
    type Rule = fn(&Sketch, &Topo, &Relations, &Tolerance) -> Vec<Cand>;
    let rules: [(AutoKind, Rule); 6] = [
        (AutoKind::Midpoint, before::midpoint),
        (AutoKind::Tangent, before::tangent),
        (AutoKind::Collinear, before::collinear),
        (AutoKind::Parallel, before::parallel),
        (AutoKind::Perpendicular, before::perpendicular),
        (AutoKind::Equal, before::equal),
    ];
    for (name, sk) in &cases {
        for tol in [default_tolerance(), coarse] {
            let topo = Topo::of(sk);
            let rel = Relations::of(sk);
            for (kind, old) in rules {
                let new = candidates(kind, sk, &topo, &rel, &tol);
                let was = old(sk, &topo, &rel, &tol);
                assert_eq!(
                    format!("{new:?}"),
                    format!("{was:?}"),
                    "{name}: {kind:?} at {tol:?}"
                );
                for c in &new {
                    assert_eq!(
                        implied(&rel, sk, c),
                        before::implied(&rel, sk, c),
                        "{name}: {c:?}"
                    );
                }
            }
            // The relations between every two directions.
            let mut dirs = vec![Dir::Horizontal, Dir::Vertical];
            dirs.extend(lines(sk).into_iter().map(Dir::Line));
            for &a in &dirs {
                for &b in &dirs {
                    assert_eq!(
                        rel.parallel(a, b),
                        before::parallel_dirs(&rel, a, b),
                        "{name}: {a:?} {b:?}"
                    );
                    assert_eq!(
                        rel.perpendicular(a, b),
                        before::perpendicular_dirs(&rel, a, b),
                        "{name}: {a:?} {b:?}"
                    );
                }
            }
            // The angle dimension of every line.
            let index = LineIndex::of(sk, &rel);
            for l in lines(sk) {
                assert_eq!(
                    angle_dim(sk, &rel, &index, l, &tol),
                    before::angle_dim(sk, &rel, l, &tol),
                    "{name}: {l:?}"
                );
            }
        }
    }
}

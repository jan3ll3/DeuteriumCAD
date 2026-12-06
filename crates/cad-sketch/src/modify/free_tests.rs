//! Tests of the spline and conic edits: degree change, fit/control
//! conversion, and trim, extend and break of splines and conics.

use super::*;
use crate::constraint::ConstraintKind as K;
use crate::solver::{SolveStatus, solve};
use cad_geom::Nurbs;
use cad_math::{Point3, Vec2};

fn tol() -> Tolerance {
    Tolerance::default()
}

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn nurbs(sk: &Sketch, id: EntityId) -> Nurbs {
    match sk.curve(id).unwrap().curve {
        Curve2::BSpline(n) => n,
        other => panic!("not a spline: {other:?}"),
    }
}

/// Points along a curve entity.
fn sample(sk: &Sketch, id: EntityId, n: usize) -> Vec<Vec2> {
    let c = nurbs(sk, id);
    let d = c.domain();
    (0..=n)
        .map(|i| {
            let p = c.eval(d.lerp(i as f64 / n as f64));
            v(p.x, p.y)
        })
        .collect()
}

/// Distance from `p` to the curve `c`.
fn off(c: &Nurbs, p: Vec2) -> f64 {
    free::closest(c, p).1.distance(p)
}

/// The largest distance of the points of `id` from the curve `c`.
fn deviation(sk: &Sketch, id: EntityId, c: &Nurbs) -> f64 {
    sample(sk, id, 200)
        .into_iter()
        .map(|p| off(c, p))
        .fold(0.0, f64::max)
}

/// Solving does not move anything: the edits place geometry exactly.
fn assert_stable(sk: &Sketch) {
    let mut solved = sk.clone();
    let r = solve(&mut solved);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    for (id, p) in sk.points() {
        let q = solved.point(id).unwrap();
        assert!(p.distance(q) < 1e-6, "point {id:?} moved {p:?} -> {q:?}");
    }
}

const WAVE: [(f64, f64); 6] = [
    (0.0, 0.0),
    (10.0, 12.0),
    (20.0, -6.0),
    (30.0, 10.0),
    (40.0, -4.0),
    (50.0, 6.0),
];

fn spline(sk: &mut Sketch, fit: bool, degree: usize) -> EntityId {
    let pts: Vec<Vec2> = WAVE.iter().map(|&(x, y)| v(x, y)).collect();
    if fit {
        sk.add_spline_fit(&pts, false, degree).unwrap().curves[0]
    } else {
        sk.add_spline_control(&pts, false, degree).unwrap().curves[0]
    }
}

fn spline_of(sk: &Sketch, id: EntityId) -> (Vec<EntityId>, usize, bool, bool) {
    match &sk.entities[&id] {
        Entity::Spline {
            points,
            degree,
            closed,
            fit,
            ..
        } => (points.clone(), *degree, *closed, *fit),
        other => panic!("not a spline: {other:?}"),
    }
}

fn splines(sk: &Sketch) -> Vec<EntityId> {
    sk.entities
        .iter()
        .filter(|(_, e)| matches!(e, Entity::Spline { .. }))
        .map(|(id, _)| *id)
        .collect()
}

fn conics(sk: &Sketch) -> Vec<EntityId> {
    sk.entities
        .iter()
        .filter(|(_, e)| matches!(e, Entity::Conic { .. }))
        .map(|(id, _)| *id)
        .collect()
}

// ---------------------------------------------------------------------
// Change Spline Degree
// ---------------------------------------------------------------------

#[test]
fn raising_the_degree_keeps_the_shape_and_adds_control_points() {
    let mut sk = Sketch::new();
    let s = spline(&mut sk, false, 3);
    let before = nurbs(&sk, s);
    let (pts0, ..) = spline_of(&sk, s);
    set_spline_degree(&mut sk, s, 5, &tol()).unwrap();
    let (pts, degree, ..) = spline_of(&sk, s);
    assert_eq!(degree, 5);
    assert!(pts.len() > pts0.len(), "{} -> {}", pts0.len(), pts.len());
    // The same curve, point for point.
    let after = nurbs(&sk, s);
    for i in 0..=100 {
        let u = i as f64 / 100.0;
        assert!(before.eval(u).distance(after.eval(u)) < 1e-9, "{u}");
    }
    // The end points are the same entities.
    assert_eq!(pts[0], pts0[0]);
    assert_eq!(pts[pts.len() - 1], pts0[pts0.len() - 1]);
    assert_stable(&sk);
    // Back to 3: exactly the original curve and point count.
    set_spline_degree(&mut sk, s, 3, &tol()).unwrap();
    let (pts, degree, ..) = spline_of(&sk, s);
    assert_eq!((pts.len(), degree), (pts0.len(), 3));
    assert!(deviation(&sk, s, &before) < 1e-9);
}

#[test]
fn lowering_the_degree_removes_points_and_keeps_the_ends() {
    let mut sk = Sketch::new();
    let s = spline(&mut sk, false, 5);
    let before = nurbs(&sk, s);
    let (pts0, ..) = spline_of(&sk, s);
    let ends0 = (sk.point(pts0[0]).unwrap(), sk.point(pts0[5]).unwrap());
    set_spline_degree(&mut sk, s, 3, &tol()).unwrap();
    let (pts, degree, ..) = spline_of(&sk, s);
    assert_eq!(degree, 3);
    assert!(pts.len() < pts0.len());
    let after = nurbs(&sk, s);
    let d = after.domain();
    let (a, b) = (after.eval(d.t0), after.eval(d.t1));
    assert!(v(a.x, a.y).distance(ends0.0) < 1e-12 && v(b.x, b.y).distance(ends0.1) < 1e-12);
    // An approximation: close, not the same.
    let dev = deviation(&sk, s, &before);
    assert!(dev < 5.0, "{dev}");
}

#[test]
fn the_degree_of_a_closed_control_spline_rises_exactly() {
    let mut sk = Sketch::new();
    let pts = [v(0.0, 0.0), v(20.0, 0.0), v(25.0, 15.0), v(5.0, 20.0)];
    let s = sk.add_spline_control(&pts, true, 3).unwrap().curves[0];
    let before = nurbs(&sk, s);
    set_spline_degree(&mut sk, s, 5, &tol()).unwrap();
    let (_, degree, closed, _) = spline_of(&sk, s);
    assert!(closed);
    assert_eq!(degree, 5);
    let after = nurbs(&sk, s);
    for i in 0..=100 {
        let u = i as f64 / 100.0;
        assert!(
            before.eval(u).distance(after.eval(u)) < 1e-9,
            "{u} {:?} {:?} {after:?}",
            before.eval(u),
            after.eval(u)
        );
    }
}

#[test]
fn a_fit_point_spline_has_no_degree_to_change() {
    let mut sk = Sketch::new();
    let s = spline(&mut sk, true, 3);
    assert!(matches!(
        set_spline_degree(&mut sk, s, 5, &tol()),
        Err(ModifyError::Unsupported(_))
    ));
    let c = spline(&mut sk, false, 3);
    assert!(set_spline_degree(&mut sk, c, 7, &tol()).is_err());
}

// ---------------------------------------------------------------------
// Convert
// ---------------------------------------------------------------------

#[test]
fn converting_a_fit_spline_to_control_points_is_exact() {
    let mut sk = Sketch::new();
    let s = spline(&mut sk, true, 3);
    let (fit0, ..) = spline_of(&sk, s);
    set_spline_handle(&mut sk, s, 2, true, None).unwrap();
    let before = nurbs(&sk, s);
    let r = convert_spline(&mut sk, s, false, &tol()).unwrap();
    let (pts, _, _, fit) = spline_of(&sk, s);
    assert!(!fit);
    assert_eq!(r.removed.len(), 1, "the handle goes: {r:?}");
    assert_eq!(pts[0], fit0[0]);
    assert_eq!(pts[pts.len() - 1], fit0[fit0.len() - 1]);
    let after = nurbs(&sk, s);
    for i in 0..=100 {
        let u = i as f64 / 100.0;
        assert!(before.eval(u).distance(after.eval(u)) < 1e-9, "{u}");
    }
    assert_stable(&sk);
}

#[test]
fn converting_a_closed_fit_spline_keeps_it_closed_and_smooth() {
    let mut sk = Sketch::new();
    let pts = [v(0.0, 0.0), v(20.0, -3.0), v(25.0, 15.0), v(5.0, 20.0)];
    let s = sk.add_spline_fit(&pts, true, 3).unwrap().curves[0];
    let before = nurbs(&sk, s);
    convert_spline(&mut sk, s, false, &tol()).unwrap();
    let (_, _, closed, fit) = spline_of(&sk, s);
    assert!(closed && !fit);
    assert!(deviation(&sk, s, &before) < 1e-9);
}

#[test]
fn converting_a_control_spline_to_fit_points_follows_the_curve() {
    let mut sk = Sketch::new();
    let s = spline(&mut sk, false, 5);
    let before = nurbs(&sk, s);
    let (pts0, ..) = spline_of(&sk, s);
    convert_spline(&mut sk, s, true, &tol()).unwrap();
    let (pts, _, _, fit) = spline_of(&sk, s);
    assert!(fit);
    assert_eq!(pts[0], pts0[0]);
    assert_eq!(pts[pts.len() - 1], pts0[pts0.len() - 1]);
    // Every fit point is on the original curve, and the curve follows it
    // within the re-fit tolerance (a ten-thousandth of the size).
    for p in &pts {
        assert!(off(&before, sk.point(*p).unwrap()) < 1e-9);
    }
    let size = {
        let b = before.bbox();
        (b.max - b.min).length()
    };
    let dev = deviation(&sk, s, &before);
    assert!(dev <= 1e-4 * size * 1.01, "{dev}");
    assert_stable(&sk);
}

// ---------------------------------------------------------------------
// Trim
// ---------------------------------------------------------------------

/// A vertical line across the wave at `x`.
fn cutter(sk: &mut Sketch, x: f64) -> EntityId {
    sk.add_line(v(x, -30.0), v(x, 30.0))
}

#[test]
fn trimming_the_middle_of_a_control_spline_leaves_two_exact_pieces() {
    let mut sk = Sketch::new();
    let s = spline(&mut sk, false, 3);
    let (l1, l2) = (cutter(&mut sk, 15.0), cutter(&mut sk, 35.0));
    let before = nurbs(&sk, s);
    let r = trim(&mut sk, s, v(25.0, 2.0), &tol()).unwrap();
    assert_eq!(r.created.len(), 1, "{r:?}");
    let second = r.created[0];
    // Both pieces lie on the original curve.
    for id in [s, second] {
        assert!(deviation(&sk, id, &before) < 1e-9, "{id:?}");
    }
    // The cut ends are on both curves and tied to the cutters.
    let (p1, ..) = spline_of(&sk, s);
    let (p2, ..) = spline_of(&sk, second);
    let (e1, s2) = (
        sk.point(p1[p1.len() - 1]).unwrap(),
        sk.point(p2[0]).unwrap(),
    );
    assert!(
        (e1.x - 15.0).abs() < 1e-9 && (s2.x - 35.0).abs() < 1e-9,
        "{e1:?} {s2:?} {:?}",
        sk.entities
    );
    assert!(off(&before, e1) < 1e-9 && off(&before, s2) < 1e-9);
    let on = |p, l| {
        sk.constraints
            .values()
            .any(|c| c.kind == K::PointOnCurve(p, l))
    };
    assert!(on(p1[p1.len() - 1], l1) && on(p2[0], l2));
    // Together they cover the original outside the removed span.
    let pts: Vec<Vec2> = sample(&sk, s, 50)
        .into_iter()
        .chain(sample(&sk, second, 50))
        .collect();
    assert!(pts.iter().all(|p| p.x <= 15.0 + 1e-9 || p.x >= 35.0 - 1e-9));
    assert_stable(&sk);
}

#[test]
fn trimming_an_end_of_a_spline_shortens_it_and_no_cut_deletes_it() {
    let mut sk = Sketch::new();
    let s = spline(&mut sk, false, 5);
    let (pts0, ..) = spline_of(&sk, s);
    cutter(&mut sk, 30.0);
    let before = nurbs(&sk, s);
    let r = trim(&mut sk, s, v(45.0, 3.0), &tol()).unwrap();
    assert!(r.created.is_empty() && r.modified == vec![s]);
    let (pts, degree, ..) = spline_of(&sk, s);
    assert_eq!(degree, 5);
    assert_eq!(pts[0], pts0[0], "the start keeps its point");
    assert!(deviation(&sk, s, &before) < 1e-9);
    let end = sk.point(pts[pts.len() - 1]).unwrap();
    assert!((end.x - 30.0).abs() < 1e-9);
    // A spline nothing crosses goes.
    let mut sk = Sketch::new();
    let s = spline(&mut sk, false, 3);
    let r = trim(&mut sk, s, v(25.0, 2.0), &tol()).unwrap();
    assert_eq!(r.removed, vec![s]);
    assert!(splines(&sk).is_empty());
}

#[test]
fn trimming_a_fit_spline_keeps_the_handles_of_the_points_it_keeps() {
    let mut sk = Sketch::new();
    let s = spline(&mut sk, true, 3);
    let (_, kept) = set_spline_curvature_handle(&mut sk, s, 1, true, None).unwrap();
    let (_, gone) = set_spline_handle(&mut sk, s, 4, true, None).unwrap();
    let (kept, gone) = (kept.unwrap(), gone.unwrap());
    let line = sk.handle_owner_line(s, 1).unwrap();
    let before = nurbs(&sk, s);
    cutter(&mut sk, 25.0);
    trim(&mut sk, s, v(45.0, 3.0), &tol()).unwrap();
    assert_eq!(sk.curvature_owner(kept), Some((s, 1)));
    assert_eq!(sk.handle_owner(line), Some((s, 1)));
    assert!(!sk.entities.contains_key(&gone), "its fit point is gone");
    let b = before.bbox();
    let dev = deviation(&sk, s, &before);
    assert!(dev <= 1e-4 * (b.max - b.min).length() * 1.01, "{dev}");
    assert_stable(&sk);
}

#[test]
fn trimming_a_fit_spline_keeps_its_fit_points_and_follows_the_curve() {
    let mut sk = Sketch::new();
    let s = spline(&mut sk, true, 3);
    let (fit0, ..) = spline_of(&sk, s);
    cutter(&mut sk, 25.0);
    let before = nurbs(&sk, s);
    trim(&mut sk, s, v(45.0, 3.0), &tol()).unwrap();
    let (pts, _, _, fit) = spline_of(&sk, s);
    assert!(fit);
    // The fit points before the cut are kept as they were.
    for id in &fit0[..3] {
        assert!(pts.contains(id), "{id:?}");
    }
    assert!(!sk.entities.contains_key(&fit0[4]));
    let end = sk.point(pts[pts.len() - 1]).unwrap();
    assert!((end.x - 25.0).abs() < 1e-9 && off(&before, end) < 1e-9);
    let b = before.bbox();
    let dev = deviation(&sk, s, &before);
    assert!(dev <= 1e-4 * (b.max - b.min).length() * 1.01, "{dev}");
    assert_stable(&sk);
}

#[test]
fn trimming_a_closed_spline_cut_twice_opens_it() {
    for fit in [false, true] {
        let mut sk = Sketch::new();
        let pts = [v(0.0, 0.0), v(30.0, 0.0), v(30.0, 20.0), v(0.0, 20.0)];
        let s = if fit {
            sk.add_spline_fit(&pts, true, 3).unwrap().curves[0]
        } else {
            sk.add_spline_control(&pts, true, 3).unwrap().curves[0]
        };
        let before = nurbs(&sk, s);
        sk.add_line(v(15.0, -20.0), v(15.0, 40.0));
        // Remove the right half.
        let right = sample(&sk, s, 200)
            .into_iter()
            .max_by(|a, b| a.x.total_cmp(&b.x))
            .unwrap();
        trim(&mut sk, s, right, &tol()).unwrap();
        let (pts, _, closed, _) = spline_of(&sk, s);
        assert!(!closed, "fit {fit}");
        let (a, b) = (
            sk.point(pts[0]).unwrap(),
            sk.point(pts[pts.len() - 1]).unwrap(),
        );
        assert!((a.x - 15.0).abs() < 1e-9 && (b.x - 15.0).abs() < 1e-9);
        assert!(sample(&sk, s, 100).iter().all(|p| p.x <= 15.0 + 1e-6));
        let bb = before.bbox();
        let allowed = if fit {
            1e-4 * (bb.max - bb.min).length() * 1.01
        } else {
            1e-9
        };
        assert!(
            deviation(&sk, s, &before) <= allowed,
            "fit {fit} {} {:?} {:?}",
            deviation(&sk, s, &before),
            nurbs(&sk, s),
            before
        );
    }
}

/// A quarter of the circle of radius 10 about the origin as a conic, with
/// guides.
fn quarter(sk: &mut Sketch) -> EntityId {
    let w = std::f64::consts::FRAC_1_SQRT_2;
    sk.add_conic_checked(
        v(10.0, 0.0),
        v(0.0, 10.0),
        v(10.0, 10.0),
        w / (1.0 + w),
        true,
    )
    .unwrap()
    .curves[0]
}

fn conic_parts(sk: &Sketch, id: EntityId) -> (Vec2, Vec2, Vec2, f64) {
    match sk.entities[&id] {
        Entity::Conic {
            start,
            end,
            apex,
            rho,
        } => (
            sk.point(start).unwrap(),
            sk.point(apex).unwrap(),
            sk.point(end).unwrap(),
            rho,
        ),
        _ => panic!("not a conic"),
    }
}

/// Every point of the conic is on the circle of radius 10.
fn on_circle(sk: &Sketch, id: EntityId) -> f64 {
    sample(sk, id, 100)
        .into_iter()
        .map(|p| (p.length() - 10.0).abs())
        .fold(0.0, f64::max)
}

/// The guides of a conic run from its ends to its apex.
fn guides_follow(sk: &Sketch, id: EntityId) -> bool {
    let (a, b) = free::conic_guides(sk, id);
    a.is_some() && b.is_some()
}

#[test]
fn trimming_a_conic_leaves_conics_on_the_same_curve() {
    let mut sk = Sketch::new();
    let c = quarter(&mut sk);
    // A ray from the origin at 30° and one at 60°.
    let d30 = Vec2::from_angle(30f64.to_radians());
    let d60 = Vec2::from_angle(60f64.to_radians());
    sk.add_line(v(0.0, 0.0), d30 * 20.0);
    sk.add_line(v(0.0, 0.0), d60 * 20.0);
    let r = trim(
        &mut sk,
        c,
        Vec2::from_angle(45f64.to_radians()) * 10.0,
        &tol(),
    )
    .unwrap();
    assert_eq!(
        r.created.iter().filter(|e| conics(&sk).contains(e)).count(),
        1
    );
    let all = conics(&sk);
    assert_eq!(all.len(), 2);
    for id in &all {
        assert!(on_circle(&sk, *id) < 1e-9);
        let (_, _, _, rho) = conic_parts(&sk, *id);
        assert!(rho > 0.0 && rho < 1.0);
        assert!(guides_follow(&sk, *id), "{id:?}");
    }
    let (s, _, e, _) = conic_parts(&sk, c);
    assert!(s.distance(v(10.0, 0.0)) < 1e-9 && e.distance(d30 * 10.0) < 1e-9);
    // The apex of a piece is where its end tangents meet: the tangent at
    // 30° on the circle passes through it.
    let (_, apex, _, _) = conic_parts(&sk, c);
    assert!((apex - d30 * 10.0).dot(d30).abs() < 1e-9);
    assert_stable(&sk);
}

#[test]
fn breaking_a_conic_makes_two_conics_joined_at_the_point() {
    let mut sk = Sketch::new();
    let c = quarter(&mut sk);
    let at = Vec2::from_angle(50f64.to_radians()) * 10.0;
    let r = break_curve(&mut sk, c, at, None, &tol()).unwrap();
    let all = conics(&sk);
    assert_eq!(all.len(), 2);
    let other = all.into_iter().find(|x| *x != c).unwrap();
    assert!(r.created.contains(&other));
    let (_, _, e1, _) = conic_parts(&sk, c);
    let (s2, _, _, _) = conic_parts(&sk, other);
    assert!(e1.distance(at) < 1e-9 && s2.distance(at) < 1e-9);
    assert!(on_circle(&sk, c) < 1e-9 && on_circle(&sk, other) < 1e-9);
    assert!(
        sk.constraints
            .values()
            .any(|k| matches!(k.kind, K::Coincident(..)))
    );
    assert!(guides_follow(&sk, c) && guides_follow(&sk, other));
    assert_stable(&sk);
}

#[test]
fn breaking_a_spline_gives_pieces_that_reproduce_it() {
    let mut sk = Sketch::new();
    let s = spline(&mut sk, false, 5);
    let before = nurbs(&sk, s);
    let r = break_curve(&mut sk, s, v(22.0, 0.0), None, &tol()).unwrap();
    let second = r.created[0];
    assert!(deviation(&sk, s, &before) < 1e-9);
    assert!(deviation(&sk, second, &before) < 1e-9);
    let (p1, ..) = spline_of(&sk, s);
    let (p2, ..) = spline_of(&sk, second);
    let (a, b) = (p1[p1.len() - 1], p2[0]);
    assert!(sk.point(a).unwrap().distance(sk.point(b).unwrap()) < 1e-12);
    assert!(
        sk.constraints
            .values()
            .any(|c| c.kind == K::Coincident(a, b))
    );
    // A closed spline breaks into two at two points.
    let mut sk = Sketch::new();
    let pts = [v(0.0, 0.0), v(30.0, 0.0), v(30.0, 20.0), v(0.0, 20.0)];
    let s = sk.add_spline_control(&pts, true, 3).unwrap().curves[0];
    let before = nurbs(&sk, s);
    break_curve(&mut sk, s, v(15.0, 3.0), Some(v(15.0, 17.0)), &tol()).unwrap();
    let all = splines(&sk);
    assert_eq!(all.len(), 2);
    for id in all {
        assert!(!spline_of(&sk, id).2);
        assert!(deviation(&sk, id, &before) < 1e-9);
    }
    assert_stable(&sk);
}

// ---------------------------------------------------------------------
// Extend
// ---------------------------------------------------------------------

#[test]
fn extending_a_control_spline_continues_its_end_span() {
    let mut sk = Sketch::new();
    let s = spline(&mut sk, false, 3);
    let wall = sk.add_line(v(58.0, -40.0), v(58.0, 40.0));
    let before = nurbs(&sk, s);
    let (pts0, ..) = spline_of(&sk, s);
    extend(&mut sk, s, v(49.0, 6.0), &tol()).unwrap();
    let (pts, ..) = spline_of(&sk, s);
    assert_eq!(pts.len(), pts0.len());
    assert_eq!(pts[0], pts0[0]);
    let end = sk.point(pts[pts.len() - 1]).unwrap();
    assert!((end.x - 58.0).abs() < 1e-9, "{end:?}");
    assert!(
        sk.constraints
            .values()
            .any(|c| c.kind == K::PointOnCurve(pts[pts.len() - 1], wall))
    );
    // The original curve is part of the new one, and the new part is the
    // polynomial of the old end span carried on.
    let after = nurbs(&sk, s);
    for i in 0..=100 {
        let p = before.eval(i as f64 / 100.0);
        assert!(off(&after, v(p.x, p.y)) < 1e-9);
    }
    // Curvature runs on smoothly through the old end.
    let u_old = after.closest_point(Point3::new(50.0, 6.0, 0.0)).0;
    let k_before = before.curvature_2d(1.0);
    let k_after = after.curvature_2d(u_old);
    assert!((k_before - k_after).abs() < 1e-6, "{k_before} {k_after}");
    assert_stable(&sk);
}

#[test]
fn extending_a_conic_runs_on_along_the_same_conic() {
    let mut sk = Sketch::new();
    let c = quarter(&mut sk);
    // A line through the circle at 120°.
    let d = Vec2::from_angle(120f64.to_radians());
    let wall = sk.add_line(v(0.0, 0.0), d * 20.0);
    extend(&mut sk, c, v(0.5, 9.5), &tol()).unwrap();
    let (s, _, e, rho) = conic_parts(&sk, c);
    assert!(s.distance(v(10.0, 0.0)) < 1e-9);
    assert!(e.distance(d * 10.0) < 1e-9, "{e:?}");
    assert!(rho > 0.0 && rho < 1.0);
    assert!(on_circle(&sk, c) < 1e-9);
    assert!(guides_follow(&sk, c));
    let Entity::Conic { end, .. } = sk.entities[&c] else {
        unreachable!()
    };
    assert!(
        sk.constraints
            .values()
            .any(|k| k.kind == K::PointOnCurve(end, wall))
    );
    assert_stable(&sk);
}

#[test]
fn extending_a_fit_spline_keeps_its_fit_points_and_reaches_the_curve() {
    let mut sk = Sketch::new();
    let s = spline(&mut sk, true, 3);
    let (fit0, ..) = spline_of(&sk, s);
    // The start runs steeply down past its first fit point.
    sk.add_line(v(-30.0, -20.0), v(30.0, -20.0));
    extend(&mut sk, s, v(1.0, 0.5), &tol()).unwrap();
    let (pts, _, _, fit) = spline_of(&sk, s);
    assert!(fit);
    for id in &fit0 {
        assert!(pts.contains(id), "{id:?}");
    }
    let start = sk.point(pts[0]).unwrap();
    assert!((start.y + 20.0).abs() < 1e-9, "{start:?}");
    assert_stable(&sk);
}

#[test]
fn extending_with_nothing_in_the_way_fails() {
    let mut sk = Sketch::new();
    let s = spline(&mut sk, false, 3);
    assert!(matches!(
        extend(&mut sk, s, v(49.0, 6.0), &tol()),
        Err(ModifyError::NoSolution(_))
    ));
}

// ---------------------------------------------------------------------
// Lines against splines
// ---------------------------------------------------------------------

#[test]
fn a_line_cut_where_a_spline_ends_on_it_is_tied_to_the_spline_end() {
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(40.0, 0.0));
    let pts = [v(20.0, 0.0), v(25.0, 10.0), v(35.0, 15.0)];
    let s = sk.add_spline_fit(&pts, false, 3).unwrap().curves[0];
    let first = spline_of(&sk, s).0[0];
    trim(&mut sk, l, v(35.0, 0.0), &tol()).unwrap();
    let Entity::Line { end, .. } = sk.entities[&l] else {
        unreachable!()
    };
    assert!(
        sk.constraints
            .values()
            .any(|c| c.kind == K::Coincident(end, first) || c.kind == K::Coincident(first, end))
    );
}

#[test]
fn trim_and_extend_previews_cover_splines_and_conics() {
    let mut sk = Sketch::new();
    let s = spline(&mut sk, false, 3);
    cutter(&mut sk, 30.0);
    let removed = trim_preview(&sk, s, v(45.0, 3.0), &tol()).unwrap();
    assert!(removed.len() > 2);
    assert!(removed.iter().all(|p| p.x >= 30.0 - 1e-6));
    let c = quarter(&mut sk);
    sk.add_line(v(0.0, 0.0), Vec2::from_angle(120f64.to_radians()) * 20.0);
    let added = extend_preview(&sk, c, v(0.5, 9.5), &tol()).unwrap();
    assert!(added.len() > 2);
    assert!(added.iter().all(|p| (p.length() - 10.0).abs() < 1e-9));
}

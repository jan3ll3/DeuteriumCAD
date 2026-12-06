//! Pure tests of the modify helpers: chamfer geometry, chains, the tangent
//! circle parameters, the pattern dialog's arguments and the state.

#![allow(clippy::field_reassign_with_default)]

use super::chamfer::chamfer_geometry;
use super::corner::{chamfer_args, fillet_preview, tangent_preview, tangent2_params};
use super::offset::{chain_members, mirror_preview, offset_preview};
use super::pattern::{DistType, PatternDialog, PatternKind, build_circ, build_rect};
use super::*;
use cad_doc::Parameters;
use serde_json::json;

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn close(a: Vec2, b: Vec2) -> bool {
    (a - b).length() < 1e-9
}

fn tol() -> Tolerance {
    Tolerance::default()
}

/// Two lines meeting at the origin: along +X and along +Y, 100 long.
fn corner() -> (Sketch, EntityId, EntityId) {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(100.0, 0.0));
    let b = sk.add_line(v(0.0, 0.0), v(0.0, 100.0));
    (sk, a, b)
}

// -- nice numbers ------------------------------------------------------

#[test]
fn nice_numbers_round_down_to_one_two_or_five() {
    for (x, want) in [
        (1.0, 1.0),
        (1.9, 1.0),
        (2.0, 2.0),
        (4.9, 2.0),
        (5.0, 5.0),
        (9.99, 5.0),
        (10.0, 10.0),
        (16.0, 10.0),
        (23.0, 20.0),
        (0.3, 0.2),
        (0.04, 0.02),
        (1234.0, 1000.0),
    ] {
        assert!(
            (nice_below(x) - want).abs() < 1e-12,
            "{x} -> {}",
            nice_below(x)
        );
    }
    // Nonsense gets a usable default.
    for x in [0.0, -3.0, f64::NAN, f64::INFINITY] {
        assert_eq!(nice_below(x), 1.0);
    }
}

// -- chamfer geometry ----------------------------------------------------

#[test]
fn an_equal_chamfer_cuts_the_same_distance_from_the_corner_on_both_lines() {
    let (sk, a, b) = corner();
    let g = chamfer_geometry(
        &sk,
        a,
        b,
        &[],
        ChamferKind::EqualDistance,
        10.0,
        99.0,
        0.0,
        &tol(),
    )
    .unwrap();
    assert!(close(g.corner, v(0.0, 0.0)));
    assert!(
        close(g.p1, v(10.0, 0.0)) && close(g.p2, v(0.0, 10.0)),
        "{g:?}"
    );
}

#[test]
fn two_distances_are_independent() {
    let (sk, a, b) = corner();
    let g = chamfer_geometry(
        &sk,
        a,
        b,
        &[],
        ChamferKind::TwoDistances,
        10.0,
        25.0,
        0.0,
        &tol(),
    )
    .unwrap();
    assert!(
        close(g.p1, v(10.0, 0.0)) && close(g.p2, v(0.0, 25.0)),
        "{g:?}"
    );
}

#[test]
fn distance_and_angle_runs_the_cut_at_the_angle_from_the_first_line() {
    let (sk, a, b) = corner();
    // 45 degrees from a distance of 10 reaches 10 on the other line.
    let g = chamfer_geometry(
        &sk,
        a,
        b,
        &[],
        ChamferKind::DistanceAngle,
        10.0,
        0.0,
        45.0,
        &tol(),
    )
    .unwrap();
    assert!(close(g.p1, v(10.0, 0.0)));
    assert!((g.p2 - v(0.0, 10.0)).length() < 1e-9, "{g:?}");
    // 60 degrees is steeper: it meets the second line lower.
    let g = chamfer_geometry(
        &sk,
        a,
        b,
        &[],
        ChamferKind::DistanceAngle,
        10.0,
        0.0,
        60.0,
        &tol(),
    )
    .unwrap();
    assert!(
        (g.p2.y - 10.0 * 60f64.to_radians().tan()).abs() < 1e-9,
        "{g:?}"
    );
    // Angles outside (0, 180) are refused.
    for angle in [0.0, 180.0, -10.0, 270.0, f64::NAN] {
        assert!(
            chamfer_geometry(
                &sk,
                a,
                b,
                &[],
                ChamferKind::DistanceAngle,
                10.0,
                0.0,
                angle,
                &tol()
            )
            .is_err(),
            "{angle}"
        );
    }
}

#[test]
fn the_picks_choose_which_side_of_crossing_lines_stays() {
    // Two lines crossing at (50, 50).
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 50.0), v(100.0, 50.0));
    let b = sk.add_line(v(50.0, 0.0), v(50.0, 100.0));
    let pick = |pa: Vec2, pb: Vec2| {
        chamfer_geometry(
            &sk,
            a,
            b,
            &[pa, pb],
            ChamferKind::EqualDistance,
            10.0,
            0.0,
            0.0,
            &tol(),
        )
        .unwrap()
    };
    let g = pick(v(90.0, 50.0), v(50.0, 90.0));
    assert!(close(g.corner, v(50.0, 50.0)));
    assert!(
        close(g.p1, v(60.0, 50.0)) && close(g.p2, v(50.0, 60.0)),
        "{g:?}"
    );
    let g = pick(v(10.0, 50.0), v(50.0, 10.0));
    assert!(
        close(g.p1, v(40.0, 50.0)) && close(g.p2, v(50.0, 40.0)),
        "{g:?}"
    );
    // Without picks the longer side of each line stays.
    let g = chamfer_geometry(
        &sk,
        a,
        b,
        &[],
        ChamferKind::EqualDistance,
        10.0,
        0.0,
        0.0,
        &tol(),
    )
    .unwrap();
    assert_eq!(g.corner, v(50.0, 50.0));
}

#[test]
fn chamfers_of_parallel_lines_or_too_long_distances_are_refused() {
    let (mut sk, a, b) = corner();
    let c = sk.add_line(v(0.0, 20.0), v(100.0, 20.0));
    let err = chamfer_geometry(
        &sk,
        a,
        c,
        &[],
        ChamferKind::EqualDistance,
        5.0,
        0.0,
        0.0,
        &tol(),
    )
    .unwrap_err();
    assert!(err.contains("parallel"), "{err}");
    let err = chamfer_geometry(
        &sk,
        a,
        b,
        &[],
        ChamferKind::EqualDistance,
        150.0,
        0.0,
        0.0,
        &tol(),
    )
    .unwrap_err();
    assert!(err.contains("longer"), "{err}");
    let err = chamfer_geometry(
        &sk,
        a,
        b,
        &[],
        ChamferKind::TwoDistances,
        5.0,
        150.0,
        0.0,
        &tol(),
    )
    .unwrap_err();
    assert!(err.contains("second"), "{err}");
    for d in [0.0, -1.0, f64::NAN] {
        assert!(
            chamfer_geometry(
                &sk,
                a,
                b,
                &[],
                ChamferKind::EqualDistance,
                d,
                0.0,
                0.0,
                &tol()
            )
            .is_err()
        );
    }
    // A circle is not a line.
    let circle = sk.add_circle(v(50.0, 50.0), 10.0);
    assert!(
        chamfer_geometry(
            &sk,
            a,
            circle,
            &[],
            ChamferKind::EqualDistance,
            5.0,
            0.0,
            0.0,
            &tol()
        )
        .is_err()
    );
}

#[test]
fn chamfer_arguments_follow_the_command_schema() {
    let e = [EntityId(4), EntityId(7)];
    let picks = [v(60.0, 0.0), v(0.0, 70.0)];
    let args = chamfer_args(
        &e,
        &picks,
        ChamferKind::EqualDistance,
        json!(5.0),
        json!(9.0),
        33.0,
    );
    assert_eq!(
        args,
        json!({"entities": [4, 7], "type": "equal_distance", "distance": 5.0,
               "picks": [[60.0, 0.0], [0.0, 70.0]]})
    );
    let args = chamfer_args(
        &e,
        &[],
        ChamferKind::TwoDistances,
        json!("d1"),
        json!(9.0),
        33.0,
    );
    assert_eq!(
        args,
        json!({"entities": [4, 7], "type": "two_distances", "distance": "d1", "distance2": 9.0})
    );
    let args = chamfer_args(
        &e,
        &[],
        ChamferKind::DistanceAngle,
        json!(5.0),
        json!(9.0),
        33.0,
    );
    assert_eq!(
        args,
        json!({"entities": [4, 7], "type": "distance_angle", "distance": 5.0, "angle": 33.0})
    );
    for k in ChamferKind::ALL {
        assert!(!k.label().is_empty() && !k.arg().is_empty());
    }
    for m in MoveMode::ALL {
        assert!(!m.label().is_empty());
    }
}

// -- fillet, tangent circles, offset, mirror -------------------------------

#[test]
fn the_fillet_preview_is_what_the_kernel_makes() {
    let (sk, a, b) = corner();
    let p = fillet_preview(&sk, &[a, b], 10.0, &[v(50.0, 0.0), v(0.0, 50.0)], &tol()).unwrap();
    assert!(close(p.center, v(10.0, 10.0)), "{:?}", p.center);
    assert_eq!(p.radius, 10.0);
    // The arc is the first shape: it starts and ends on the tangent points.
    let Shape::Line(arc) = &p.shapes[0] else {
        panic!("not a polyline")
    };
    assert!((arc[0] - v(10.0, 0.0)).length() < 1e-6 || (arc[0] - v(0.0, 10.0)).length() < 1e-6);
    assert!((p.mid - v(10.0 - 10.0 / 2f64.sqrt(), 10.0 - 10.0 / 2f64.sqrt())).length() < 0.5);
    // A corner point stands for both curves.
    let corner_pt = sk.endpoints(a).unwrap().0;
    let q = fillet_preview(&sk, &[corner_pt], 10.0, &[], &tol()).unwrap();
    assert!(close(q.center, p.center));
    // Too large a radius, no curves, three curves: errors, not panics.
    assert!(fillet_preview(&sk, &[a, b], 500.0, &[], &tol()).is_err());
    assert!(fillet_preview(&sk, &[], 5.0, &[], &tol()).is_err());
    assert!(fillet_preview(&sk, &[a, b, a], 5.0, &[], &tol()).is_err());
    assert!(fillet_preview(&sk, &[a, a], 5.0, &[], &tol()).is_err());
}

#[test]
fn the_two_tangent_circle_follows_the_cursor_to_a_quadrant_and_a_radius() {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(-100.0, 0.0), v(100.0, 0.0));
    let b = sk.add_line(v(0.0, -100.0), v(0.0, 100.0));
    for (cursor, centre) in [
        (v(30.0, 30.0), v(30.0, 30.0)),
        (v(-20.0, 20.0), v(-20.0, 20.0)),
        (v(-25.0, -25.0), v(-25.0, -25.0)),
        (v(40.0, -10.0), v(25.0, -25.0)),
    ] {
        let (r, hint) = tangent2_params(&sk, a, b, cursor, None).unwrap();
        let r = r.unwrap();
        assert!(close(hint, centre), "{cursor:?}: {hint:?}");
        assert!((r - centre.x.abs()).abs() < 1e-9);
        let (c, rr) = tangent_preview(&sk, &[a, b], Some(r), &[hint]).unwrap();
        assert!(close(c, centre) && (rr - r).abs() < 1e-9, "{c:?} {rr}");
    }
    // A locked radius keeps the quadrant and puts the centre on the bisector.
    let (r, hint) = tangent2_params(&sk, a, b, v(70.0, 10.0), Some(-12.0)).unwrap();
    assert_eq!(r, Some(12.0));
    assert!(close(hint, v(12.0, 12.0)), "{hint:?}");
    // Parallel lines choose neither radius nor quadrant.
    let c = sk.add_line(v(-100.0, 40.0), v(100.0, 40.0));
    let (r, hint) = tangent2_params(&sk, a, c, v(33.0, 5.0), None).unwrap();
    assert_eq!(r, None);
    assert_eq!(hint, v(33.0, 5.0));
    let (centre, radius) = tangent_preview(&sk, &[a, c], None, &[hint]).unwrap();
    assert!((radius - 20.0).abs() < 1e-9 && (centre.y - 20.0).abs() < 1e-9);
    // Not lines: nothing.
    let circle = sk.add_circle(v(0.0, 0.0), 5.0);
    assert!(tangent2_params(&sk, a, circle, v(1.0, 1.0), None).is_none());
    assert!(tangent_preview(&sk, &[a], None, &[]).is_err());
}

#[test]
fn chains_follow_vertices_where_exactly_two_curve_ends_meet() {
    let t = tol();
    // A rectangle: any edge brings the other three.
    let mut sk = Sketch::new();
    let r = sk.add_rectangle(v(0.0, 0.0), v(10.0, 5.0));
    let all = chain_members(&sk, &[r[0]], true, &t);
    assert_eq!(all.len(), 4, "{all:?}");
    assert_eq!(all[0], r[0], "the picked curve comes first");
    assert_eq!(chain_members(&sk, &[r[2]], false, &t), vec![r[2]]);
    // An open chain of three, with a loose line elsewhere.
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let b = sk.add_line(v(10.0, 0.0), v(10.0, 10.0));
    let c = sk.add_line(v(10.0, 10.0), v(20.0, 10.0));
    let far = sk.add_line(v(50.0, 0.0), v(60.0, 0.0));
    let mut m = chain_members(&sk, &[b], true, &t);
    m.sort();
    assert_eq!(m, vec![a, b, c]);
    assert!(!m.contains(&far));
    // A third curve at a vertex ends the chain there.
    let d = sk.add_line(v(10.0, 0.0), v(10.0, -10.0));
    let mut m = chain_members(&sk, &[a], true, &t);
    m.sort();
    assert_eq!(m, vec![a], "three ends meet at (10, 0): {m:?}");
    let _ = (c, d);
    // Construction lines are not part of a chain, a circle is its own.
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let cons = sk.add_line(v(10.0, 0.0), v(10.0, 10.0));
    sk.set_construction(cons, true);
    assert_eq!(chain_members(&sk, &[a], true, &t), vec![a]);
    let circle = sk.add_circle(v(0.0, 0.0), 3.0);
    assert_eq!(chain_members(&sk, &[circle], true, &t), vec![circle]);
}

#[test]
fn offset_and_mirror_previews_run_on_a_copy() {
    let t = tol();
    let mut sk = Sketch::new();
    let r = sk.add_rectangle(v(0.0, 0.0), v(10.0, 5.0));
    let before = sk.clone();
    let shapes = offset_preview(&sk, &[r[0]], 2.0, v(5.0, -3.0), true, &t).unwrap();
    assert!(
        shapes.len() >= 4,
        "lines and rounded corners: {}",
        shapes.len()
    );
    assert_eq!(sk, before, "the sketch itself is untouched");
    assert!(offset_preview(&sk, &[r[0]], 0.0, v(5.0, -3.0), true, &t).is_err());
    let axis = sk.add_line(v(20.0, 0.0), v(20.0, 10.0));
    let ghosts = mirror_preview(&sk, &[r[0], r[1]], axis, &t).unwrap();
    assert_eq!(ghosts.len(), 2);
    assert!(ghosts.iter().all(|g| g.kind == GhostKind::Preview));
    assert!(mirror_preview(&sk, &[axis], axis, &t).is_err());
}

// -- the pattern dialog --------------------------------------------------

fn params() -> Parameters {
    let mut p = Parameters::new();
    p.set("gap", "12 mm").unwrap();
    p.evaluate();
    p
}

#[test]
fn a_rectangular_dialog_becomes_the_kernel_pattern_and_the_command_arguments() {
    let sk = Sketch::new();
    let mut d = PatternDialog::new(PatternKind::Rectangular);
    d.d1.count = "4".into();
    d.d1.distance = "gap".into();
    let (pat, args) = build_rect(&d, &sk, &params()).unwrap();
    assert_eq!((pat.count, pat.count2), (4, 1));
    assert!((pat.spacing - 12.0).abs() < 1e-12 && close(pat.direction, v(1.0, 0.0)));
    assert_eq!(
        args,
        json!({"direction": [1.0, 0.0], "count": 4, "spacing": 12.0})
    );
    // An extent spreads the distance over the gaps and is sent as a distance;
    // flipping reverses it.
    d.d1.dist_type = DistType::Extent;
    d.d1.distance = "30".into();
    d.d1.flip = true;
    let (pat, args) = build_rect(&d, &sk, &params()).unwrap();
    assert!((pat.spacing + 10.0).abs() < 1e-12, "{}", pat.spacing);
    assert_eq!(args["distance"], json!(-30.0));
    assert!(args.get("spacing").is_none());
    // A second direction adds its own count and distance.
    d.d1.flip = false;
    d.second = true;
    d.d2.count = "3".into();
    d.d2.distance = "8".into();
    let (pat, args) = build_rect(&d, &sk, &params()).unwrap();
    assert_eq!(pat.count2, 3);
    assert!((pat.spacing2 - 8.0).abs() < 1e-12 && close(pat.direction2, v(0.0, 1.0)));
    assert_eq!(args["count2"], json!(3));
    assert_eq!(args["spacing2"], json!(8.0));
    assert!(
        args.get("direction2").is_none(),
        "perpendicular is the default"
    );
    // A direction line gives the direction, and the perpendicular follows.
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(10.0, 10.0));
    d.d1.line = Some(l);
    let (pat, args) = build_rect(&d, &sk, &params()).unwrap();
    let s = 0.5f64.sqrt();
    assert!(close(pat.direction, v(s, s)), "{:?}", pat.direction);
    assert!(close(pat.direction2, v(-s, s)), "{:?}", pat.direction2);
    assert!((args["direction"][0].as_f64().unwrap() - s).abs() < 1e-12);
}

#[test]
fn bad_pattern_dialogs_say_what_is_wrong() {
    let sk = Sketch::new();
    let mut d = PatternDialog::new(PatternKind::Rectangular);
    let err = |d: &PatternDialog| build_rect(d, &sk, &params()).unwrap_err();
    d.d1.count = "0".into();
    assert!(err(&d).contains("quantity"));
    d.d1.count = "many".into();
    assert!(err(&d).contains("quantity"));
    d.d1.count = "1".into();
    assert!(err(&d).contains("two instances"));
    d.d1.count = "3".into();
    d.d1.distance = "".into();
    assert!(err(&d).contains("distance"));
    d.d1.distance = "0".into();
    assert!(!err(&d).is_empty());
    d.d1.distance = "5 deg".into();
    assert!(err(&d).contains("length"));
    d.d1.distance = "10".into();
    d.d1.dist_type = DistType::Extent;
    d.d1.count = "1".into();
    d.second = true;
    assert!(err(&d).contains("extent"));
    d.d1.count = "2001".into();
    assert!(err(&d).contains("quantity"));
    d.d1.count = "100".into();
    d.d1.dist_type = DistType::Spacing;
    d.d2.count = "100".into();
    assert!(err(&d).contains("5000"));
}

#[test]
fn a_circular_dialog_needs_a_centre_and_turns_degrees_into_radians() {
    let mut d = PatternDialog::new(PatternKind::Circular);
    assert!(build_circ(&d, &params()).unwrap_err().contains("centre"));
    d.center = Some(v(5.0, 6.0));
    d.count = "5".into();
    d.angle = "90".into();
    let (pat, args) = build_circ(&d, &params()).unwrap();
    assert_eq!(pat.count, 5);
    assert!((pat.angle - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    assert!(close(pat.center, v(5.0, 6.0)));
    assert_eq!(
        args,
        json!({"center": [5.0, 6.0], "count": 5, "angle": 90.0})
    );
    d.count = "1".into();
    assert!(build_circ(&d, &params()).is_err());
    d.count = "3".into();
    d.angle = "".into();
    assert!(build_circ(&d, &params()).is_err());
}

// -- state ---------------------------------------------------------------

#[test]
fn the_state_keeps_its_settings_and_drops_the_unfinished_work() {
    let mut m = ModifyState::default();
    assert!(m.opts.offset_chain, "chain selection is on by default");
    assert_eq!(m.opts.chamfer, ChamferKind::EqualDistance);
    assert_eq!(m.opts.move_mode, MoveMode::FreeMove, "the default");
    assert!(!m.opts.copy && m.opts.fillet_radius.is_none());
    m.opts.fillet_radius = Some(3.0);
    m.stage = 2;
    m.picks.push(v(1.0, 2.0));
    m.corner = Some(EntityId(3));
    m.break_first = Some((EntityId(4), v(0.0, 0.0)));
    m.cut_drag = Some(CutDrag {
        depth: 0,
        last: v(0.0, 0.0),
        done: vec![],
        changed: 0,
    });
    m.ghosts.push(Ghost {
        pts: vec![v(0.0, 0.0)],
        kind: GhostKind::Marker,
    });
    assert!(m.in_progress());
    m.adopted = true;
    m.cancel();
    assert!(!m.in_progress() && m.stage == 0 && m.picks.is_empty() && m.ghosts.is_empty());
    assert_eq!(m.opts.fillet_radius, Some(3.0), "settings survive");
    assert!(m.adopted, "the selection stays taken over");
    // Starting a tool takes the selection over again; patterns open a dialog.
    m.begin(SketchTool::Offset);
    assert!(!m.adopted && !m.dialog_open());
    m.begin(SketchTool::CircularPattern);
    assert!(m.dialog_open() && m.in_progress());
    assert_eq!(m.pattern.as_ref().unwrap().kind, PatternKind::Circular);
    m.begin(SketchTool::RectangularPattern);
    assert_eq!(m.pattern.as_ref().unwrap().kind, PatternKind::Rectangular);
    m.begin(SketchTool::Trim);
    assert!(!m.dialog_open());
    // Move/Copy opens its dialog; a preview it leaves behind when the tool
    // changes is rolled back to where it started.
    m.begin(SketchTool::Move);
    assert!(m.mover.is_some() && !m.in_progress());
    m.mover.as_mut().unwrap().preview_depth = Some(4);
    assert!(m.in_progress());
    m.begin(SketchTool::Select);
    assert!(m.mover.is_none());
    assert_eq!(m.rollback, Some(4));
}

#[test]
fn the_move_values_make_one_sketch_move() {
    use super::move_copy::MoveDialog;
    use cad_sketch::modify::Motion;
    let t = tol();
    let ids = [EntityId(3), EntityId(5)];
    let mut d = MoveDialog::new();
    d.pivot = Some(v(1.0, 2.0));
    // Nothing moved: nothing to run.
    assert!(d.motion(MoveMode::FreeMove, &t).is_none());
    assert!(
        d.command_args(MoveMode::FreeMove, &ids, false, &t)
            .is_none()
    );
    // A shift alone is a translation, a turn alone a rotation about the
    // pivot, both together a free move.
    d.delta = v(10.0, -4.0);
    assert_eq!(
        d.command_args(MoveMode::Translate, &ids, true, &t).unwrap(),
        json!({"mode": "translate", "delta": [10.0, -4.0], "entities": [3, 5], "copy": true})
    );
    assert_eq!(
        d.motion(MoveMode::FreeMove, &t),
        Some(Motion::Translate(v(10.0, -4.0)))
    );
    d.delta = v(0.0, 0.0);
    d.angle = 90.0;
    assert_eq!(
        d.command_args(MoveMode::Rotate, &ids, false, &t).unwrap(),
        json!({"mode": "rotate", "center": [1.0, 2.0], "angle": 90.0, "entities": [3, 5], "copy": false})
    );
    d.delta = v(5.0, 0.0);
    let args = d.command_args(MoveMode::FreeMove, &ids, false, &t).unwrap();
    assert_eq!(args["mode"], json!("free_move"));
    assert_eq!(args["center"], json!([1.0, 2.0]));
    assert_eq!(args["delta"], json!([5.0, 0.0]));
    // The motion is the turn about the pivot, then the shift.
    let m = d.motion(MoveMode::FreeMove, &t).unwrap();
    assert!(close(m.apply(v(1.0, 2.0)), v(6.0, 2.0)));
    assert!(close(m.apply(v(2.0, 2.0)), v(6.0, 3.0)));
    assert_eq!(d.origin(MoveMode::FreeMove), Some(v(6.0, 2.0)));
    // A whole turn does not turn.
    d.angle = 360.0;
    assert_eq!(
        d.command_args(MoveMode::FreeMove, &ids, false, &t).unwrap()["mode"],
        json!("translate")
    );
    // Point to Point uses its picks.
    assert!(
        d.command_args(MoveMode::PointToPoint, &ids, false, &t)
            .is_none()
    );
    d.from = Some(v(1.0, 1.0));
    d.to = Some(v(4.0, 5.0));
    assert_eq!(
        d.command_args(MoveMode::PointToPoint, &ids, false, &t)
            .unwrap(),
        json!({"mode": "point_to_point", "from": [1.0, 1.0], "to": [4.0, 5.0], "entities": [3, 5], "copy": false})
    );
    assert_eq!(
        d.motion(MoveMode::PointToPoint, &t),
        Some(Motion::Translate(v(3.0, 4.0)))
    );
    assert_eq!(d.origin(MoveMode::PointToPoint), None, "no manipulator");
    // Without entities there is nothing to move.
    assert!(d.command_args(MoveMode::FreeMove, &[], false, &t).is_none());
}

#[test]
fn set_pivot_moves_the_manipulator_and_not_the_geometry() {
    use super::move_copy::MoveDialog;
    let t = tol();
    let mut d = MoveDialog::new();
    d.pivot = Some(v(0.0, 0.0));
    d.angle = 90.0;
    d.delta = v(10.0, 0.0);
    let before = d.motion(MoveMode::FreeMove, &t).unwrap();
    d.place_pivot(v(3.0, 4.0));
    assert!(d.pivot_set);
    assert!(close(d.origin(MoveMode::FreeMove).unwrap(), v(3.0, 4.0)));
    let after = d.motion(MoveMode::FreeMove, &t).unwrap();
    for p in [v(0.0, 0.0), v(7.0, -2.0), v(-5.0, 9.0)] {
        assert!(
            (before.apply(p) - after.apply(p)).length() < 1e-9,
            "{p:?}: {:?} vs {:?}",
            before.apply(p),
            after.apply(p)
        );
    }
    // Without a turn the translation stays as it was.
    let mut d = MoveDialog::new();
    d.pivot = Some(v(1.0, 1.0));
    d.delta = v(2.0, 3.0);
    d.place_pivot(v(-4.0, 6.0));
    assert!(close(d.delta, v(2.0, 3.0)));
    assert!(close(d.pivot.unwrap(), v(-6.0, 3.0)));
}

#[test]
fn stale_references_are_dropped_from_the_state() {
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(1.0, 0.0));
    let mut m = ModifyState::default();
    m.corner = Some(EntityId(99));
    m.break_first = Some((EntityId(98), v(0.0, 0.0)));
    m.sanitize(&sk);
    assert!(m.corner.is_none() && m.break_first.is_none());
    m.corner = Some(l);
    m.sanitize(&sk);
    assert_eq!(m.corner, Some(l));
    // A dialog forgets lines that are gone.
    m.begin(SketchTool::RectangularPattern);
    m.pattern.as_mut().unwrap().d1.line = Some(EntityId(77));
    m.sanitize(&sk);
    assert!(m.pattern.as_ref().unwrap().d1.line.is_none());
}

#[test]
fn move_hints_follow_the_type_and_the_pick() {
    use super::move_copy::Arm;
    let mut m = ModifyState::default();
    assert!(m.hint(SketchTool::Move).is_none(), "no dialog");
    m.begin(SketchTool::Move);
    assert!(
        m.hint(SketchTool::Move)
            .unwrap()
            .contains("Click the curves")
    );
    m.mover.as_mut().unwrap().entities = vec![EntityId(1)];
    assert!(m.hint(SketchTool::Move).unwrap().contains("the ring"));
    m.opts.move_mode = MoveMode::Translate;
    assert!(m.hint(SketchTool::Move).unwrap().contains("type X and Y"));
    m.opts.move_mode = MoveMode::Rotate;
    assert!(m.hint(SketchTool::Move).unwrap().contains("15"));
    m.opts.move_mode = MoveMode::PointToPoint;
    m.mover.as_mut().unwrap().arm = Arm::Origin;
    assert!(m.hint(SketchTool::Move).unwrap().contains("move from"));
    m.mover.as_mut().unwrap().arm = Arm::Target;
    assert!(m.hint(SketchTool::Move).unwrap().contains("move to"));
    m.mover.as_mut().unwrap().arm = Arm::Pivot;
    assert!(m.hint(SketchTool::Move).unwrap().contains("manipulator"));
    assert!(m.hint(SketchTool::Fillet).is_none());
}

#[test]
fn curve_lengths_and_kinds() {
    let mut sk = Sketch::new();
    let l = sk.add_line(v(0.0, 0.0), v(3.0, 4.0));
    let c = sk.add_circle(v(0.0, 0.0), 10.0);
    assert!((curve_length(&sk, l) - 5.0).abs() < 1e-9);
    assert!((curve_length(&sk, c) - 2.0 * std::f64::consts::PI * 10.0).abs() < 0.1);
    assert!(is_line(&sk, l) && !is_line(&sk, c));
    assert!(is_line_or_arc(&sk, l) && !is_line_or_arc(&sk, c));
    assert_eq!(id_list(&[EntityId(2), EntityId(5)]), vec![2, 5]);
    assert_eq!(uv(v(1.0, 2.0)), json!([1.0, 2.0]));
    let shapes = shapes_of(&sk, &[l, c]);
    assert_eq!(shapes.len(), 2);
}

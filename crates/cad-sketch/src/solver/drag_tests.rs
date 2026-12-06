//! The drag cache ([`DragCache`]): what a gesture keeps from one pointer
//! move to the next gives the positions and results of solving every move
//! alone, bit for bit, keeps the orderings and factorizations of the large
//! blocks between moves, and follows a change of the constraints.

use super::perf_tests::{braced_grid, imported, pockets, staircase, truss};
use super::*;
use crate::constraint::ConstraintKind as K;

/// Drags `p` of `sk` towards `to` in `moves` pointer moves, each move solved
/// alone and with one cache; every result and every coordinate must be the
/// same. Returns the sketch where the drag left it and the cache.
fn drag_both_ways(
    name: &str,
    sk: &Sketch,
    p: EntityId,
    to: Vec2,
    moves: usize,
) -> (Sketch, DragCache) {
    let mut alone = sk.clone();
    let mut cached = sk.clone();
    let mut cache = DragCache::default();
    let from = sk.point(p).unwrap();
    for k in 1..=moves {
        let target = from + (to - from) * (k as f64 / moves as f64);
        let r = solve_with_drag(&mut alone, p, target);
        let rc = solve_with_drag_cached(&mut cached, p, target, &mut cache);
        assert_eq!(r, rc, "{name}: move {k}");
        assert_eq!(alone, cached, "{name}: move {k}: the same positions");
    }
    (cached, cache)
}

fn without_fix(sk: &Sketch) -> Sketch {
    let mut free = sk.clone();
    let fix: Vec<ConstraintId> = free
        .constraints
        .iter()
        .filter(|(_, c)| matches!(c.kind, K::Fix(_)))
        .map(|(id, _)| *id)
        .collect();
    for id in fix {
        free.remove_constraint(id);
    }
    free
}

/// An imported drawing after AutoConstrain and Auto Dimension: one block on
/// the sparse path whose hub lines (read by every Equal and Parallel
/// constraint) are dense columns, added back by Woodbury's identity.
fn constrained_import() -> Sketch {
    let mut sk = imported(12, 8);
    crate::auto::auto_constrain(&mut sk, &Default::default()).expect("autoconstrain");
    crate::auto::auto_dimension(&mut sk, &Default::default()).expect("autodim");
    sk
}

#[test]
fn cached_drags_solve_as_uncached_ones() {
    let v = Vec2::new;
    // A truss on the sparse path, free to slide.
    let (sk, _, pts) = truss(150);
    let free = without_fix(&sk);
    let p = pts[75];
    let to = free.point(p).unwrap() + v(3.0, 1.5);
    drag_both_ways("truss", &free, p, to, 6);
    // A braced grid, free.
    let (sk, _, nodes) = braced_grid(12);
    let free = without_fix(&sk);
    let p = nodes[nodes.len() / 2];
    let to = free.point(p).unwrap() + v(2.0, -1.0);
    drag_both_ways("braced grid", &free, p, to, 5);
    // A plate whose large block peels; one of its rectangles without its
    // position, so a corner moves.
    let (mut plate, curves) = pockets(80);
    let moved = plate.endpoints(curves[150]).unwrap().0;
    let loose: Vec<ConstraintId> = plate
        .constraints
        .iter()
        .filter(|(_, c)| {
            matches!(c.kind, K::HorizontalDistance(_, b, _) | K::VerticalDistance(_, b, _) if b == moved)
        })
        .map(|(id, _)| *id)
        .collect();
    for id in loose {
        plate.remove_constraint(id);
    }
    assert!(
        System::build(&plate)
            .blocks()
            .iter()
            .any(|b| !b.peeled.is_empty()),
        "the plate peels"
    );
    let to = plate.point(moved).unwrap() + v(1.0, 0.5);
    drag_both_ways("plate", &plate, moved, to, 5);
    // A staircase of lines, arcs, circles, an ellipse, a spline and a conic
    // on the sparse path, free.
    let (stairs, lines, _) = staircase(16);
    let free = without_fix(&stairs);
    let p = free.endpoints(lines[8]).unwrap().1;
    let to = free.point(p).unwrap() + v(-1.0, 2.0);
    drag_both_ways("staircase", &free, p, to, 5);
    // Small blocks on the dense path.
    let mut small = Sketch::with_origin();
    let r = small.add_rectangle(v(0.0, 0.0), v(10.0, 6.0));
    small.add_constraint(K::Length(r[0], 10.0));
    let c = small.add_circle(v(20.0, 3.0), 2.0);
    small.add_constraint(K::Tangent(r[1], c));
    let p = small.endpoints(r[2]).unwrap().0;
    drag_both_ways("rectangle and circle", &small, p, v(12.0, 9.0), 5);
    // The import: Woodbury's update on every step.
    let sk = constrained_import();
    let line = sk.curves().next().unwrap();
    let p = sk.endpoints(line).unwrap().0;
    let to = sk.point(p).unwrap() + v(0.5, 0.5);
    drag_both_ways("constrained import", &sk, p, to, 5);
}

/// The orderings and symbolic factorizations are worked out on the first
/// move and kept: later moves make none, and the rank analysis is left out.
#[test]
fn a_drag_cache_keeps_the_factorizations_between_moves() {
    let (sk, _, pts) = truss(150);
    let mut free = without_fix(&sk);
    solve(&mut free);
    let p = pts[75];
    let from = free.point(p).unwrap();
    let mut cache = DragCache::default();
    assert!(!cache.is_filled());
    let before = setups_made();
    solve_with_drag_cached(&mut free, p, from + Vec2::new(0.5, 0.0), &mut cache);
    let first = setups_made() - before;
    assert!(first >= 1, "the first move factors the block");
    assert!(cache.is_filled());
    for k in 2..=6 {
        let r = solve_with_drag_cached(
            &mut free,
            p,
            from + Vec2::new(0.5 * k as f64, 0.0),
            &mut cache,
        );
        assert_eq!(r.status, SolveStatus::Ok, "move {k}: {r:?}");
        assert_eq!(r.dof, 2, "move {k}: the first move's count");
    }
    assert_eq!(setups_made() - before, first, "later moves reuse it");
    // Without a cache every move works it out again.
    let before = setups_made();
    for k in 1..=3 {
        solve_with_drag(&mut free, p, from + Vec2::new(-0.5 * k as f64, 0.0));
    }
    assert_eq!(setups_made() - before, 3);
}

/// A constraint added or deleted during a drag changes the structure of the
/// system: the next move works everything out afresh (and counts the
/// degrees of freedom again), as an uncached solve does.
#[test]
fn a_drag_cache_follows_a_change_of_the_constraints() {
    let (sk, lines, pts) = truss(150);
    let free = without_fix(&sk);
    let p = pts[75];
    let from = free.point(p).unwrap();
    let (mut cached, mut cache) = drag_both_ways("truss", &free, p, from + Vec2::new(1.0, 0.5), 3);
    assert_eq!(
        solve_with_drag_cached(&mut cached, p, from + Vec2::new(1.2, 0.5), &mut cache).dof,
        2
    );
    // Mid-drag, the first bar is made horizontal and its start fixed.
    let mut alone = cached.clone();
    let mut added = Vec::new();
    for sk in [&mut cached, &mut alone] {
        let h = sk.add_constraint(K::Horizontal(lines[0]));
        let f = sk.add_constraint(K::Fix(pts[0]));
        added = vec![h, f];
    }
    for k in 1..=3 {
        let target = from + Vec2::new(1.2 + 0.2 * k as f64, 0.5);
        let r = solve_with_drag(&mut alone, p, target);
        let rc = solve_with_drag_cached(&mut cached, p, target, &mut cache);
        assert_eq!(r, rc, "after adding, move {k}");
        assert_eq!(alone, cached, "after adding, move {k}");
        assert_eq!(rc.dof, 0, "the new constraints count");
    }
    // And deleted again.
    for sk in [&mut cached, &mut alone] {
        for id in &added {
            sk.remove_constraint(*id);
        }
    }
    for k in 1..=3 {
        let target = from + Vec2::new(2.0 - 0.3 * k as f64, 0.2);
        let r = solve_with_drag(&mut alone, p, target);
        let rc = solve_with_drag_cached(&mut cached, p, target, &mut cache);
        assert_eq!(r, rc, "after deleting, move {k}");
        assert_eq!(alone, cached, "after deleting, move {k}");
        assert_eq!(rc.dof, 2);
    }
}

/// The blocks are kept only while the peeling's tests on the values come
/// out the same: a trace that no longer replays makes the move work the
/// blocks out again.
#[test]
fn a_drag_cache_peels_again_when_the_tests_come_out_differently() {
    let (plate, curves) = pockets(80);
    let p = plate.endpoints(curves[150]).unwrap().0;
    let from = plate.point(p).unwrap();
    let (mut cached, mut cache) = drag_both_ways("plate", &plate, p, from + Vec2::new(0.4, 0.0), 2);
    let trace = &cache.state.as_ref().expect("filled").trace;
    assert!(!trace.is_empty(), "the peeling made tests");
    assert!(System::build(&cached).replays(trace));
    // As if a test had come out the other way on the last values.
    let st = cache.state.as_mut().expect("filled");
    st.trace[0].passed = !st.trace[0].passed;
    let target = from + Vec2::new(0.6, 0.1);
    let mut alone = cached.clone();
    let r = solve_with_drag(&mut alone, p, target);
    let rc = solve_with_drag_cached(&mut cached, p, target, &mut cache);
    assert_eq!(r, rc);
    assert_eq!(alone, cached);
    let st = cache.state.as_ref().expect("filled again");
    assert!(System::build(&cached).replays(&st.trace), "a fresh trace");
}

#[test]
fn cached_rim_drags_solve_as_uncached_ones() {
    let v = Vec2::new;
    let mut sk = Sketch::with_origin();
    let r = sk.add_rectangle(v(0.0, 0.0), v(10.0, 6.0));
    let c = sk.add_circle(v(20.0, 3.0), 2.0);
    sk.add_constraint(K::Tangent(r[1], c));
    let a = sk.add_arc(v(-10.0, 0.0), v(-6.0, 0.0), v(-10.0, 4.0));
    let mut alone = sk.clone();
    let mut cached = sk.clone();
    for curve in [c, a] {
        let mut cache = DragCache::default();
        for k in 1..=5 {
            let at = if curve == c {
                v(20.0 + 2.5 + 0.2 * k as f64, 3.0)
            } else {
                v(-10.0 + 3.0, 3.0 + 0.3 * k as f64)
            };
            let r = solve_with_rim_drag(&mut alone, curve, at);
            let rc = solve_with_rim_drag_cached(&mut cached, curve, at, &mut cache);
            assert_eq!(r, rc, "{curve:?} move {k}");
            assert_eq!(alone, cached, "{curve:?} move {k}");
        }
    }
}

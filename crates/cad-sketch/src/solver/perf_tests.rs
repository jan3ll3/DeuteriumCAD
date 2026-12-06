//! Timings of the solver on large constrained sketches (the audit of the
//! sketch modify and constrain area, `docs/audits/audit-sketch-modify-constrain.md`).
//!
//! `cargo test -p cad-sketch solver_perf -- --ignored --nocapture` prints
//! the solve, drag and degree-of-freedom times for sketches of 500 and 2000
//! constrained curves (a drag move solved alone and with the gesture's
//! [`DragCache`]), and the times of AutoConstrain and Auto Dimension on
//! imported drawings of 500 and 2000 lines. The plain tests check the same
//! sketches for correctness (fully constrained, the drag follows) at a
//! smaller size.

use super::*;
use crate::constraint::ConstraintKind as K;
use std::time::{Duration, Instant};

/// A rigid truss: a strip of `n` triangles between two rows of points,
/// every bar dimensioned, the first bar horizontal and its start point
/// fixed. Every point is used by up to six distance equations, so nothing
/// peels: one coupled nonlinear block of `2 (n + 2)` variables. Returns the
/// sketch, the curves and the points.
pub(super) fn truss(n: usize) -> (Sketch, Vec<EntityId>, Vec<EntityId>) {
    let mut sk = Sketch::new();
    let h = 8.0;
    let mut pts = Vec::new();
    for i in 0..n + 2 {
        let x = i as f64 * 5.0;
        let y = if i % 2 == 0 { 0.0 } else { h };
        // A little noise so the solver has work to do.
        let wobble = ((i * 7919) % 13) as f64 * 0.01;
        pts.push(sk.add_point(Vec2::new(x + wobble, y - wobble)));
    }
    let mut lines = Vec::new();
    for i in 0..n + 1 {
        lines.push(sk.add_line_between(pts[i], pts[i + 1]));
        if i + 2 < pts.len() {
            lines.push(sk.add_line_between(pts[i], pts[i + 2]));
        }
    }
    for &l in &lines {
        let (a, b) = sk.endpoints(l).unwrap();
        let (pa, pb) = (sk.point(a).unwrap(), sk.point(b).unwrap());
        // Round lengths: the dimensioned truss is a little different from
        // the drawn one.
        let len = (pa.distance(pb) * 2.0).round() / 2.0;
        sk.add_constraint(K::Length(l, len));
    }
    sk.add_constraint(K::Fix(pts[0]));
    sk.add_constraint(K::Horizontal(lines[1]));
    (sk, lines, pts)
}

/// A plate outline with pockets as a designer draws it: `n` rectangles in
/// rows, each with horizontal/vertical sides, width and height dimensions,
/// positioned from its neighbour by horizontal and vertical distances, with
/// every fourth one a filleted-looking slot (an arc pair). Each rectangle
/// has its own corner points tied with coincident constraints, so the whole
/// sketch is one block that peels. Returns the sketch and the curves.
pub(super) fn pockets(n: usize) -> (Sketch, Vec<EntityId>) {
    let mut sk = Sketch::new();
    let origin = sk.add_reference_point(Vec2::ZERO);
    let mut curves = Vec::new();
    let mut prev: Option<EntityId> = None;
    for k in 0..n {
        let (col, row) = ((k % 25) as f64, (k / 25) as f64);
        let a = Vec2::new(col * 12.0 + 0.03 * (k % 7) as f64, row * 9.0);
        let b = a + Vec2::new(8.0, 5.0);
        let corners = [a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)];
        let mut lines = Vec::new();
        let mut ends = Vec::new();
        for i in 0..4 {
            let s = sk.add_point(corners[i]);
            let e = sk.add_point(corners[(i + 1) % 4]);
            lines.push(sk.add_line_between(s, e));
            ends.push((s, e));
        }
        for i in 0..4 {
            sk.add_constraint(K::Coincident(ends[i].1, ends[(i + 1) % 4].0));
        }
        sk.add_constraint(K::Horizontal(lines[0]));
        sk.add_constraint(K::Vertical(lines[1]));
        sk.add_constraint(K::Horizontal(lines[2]));
        sk.add_constraint(K::Vertical(lines[3]));
        sk.add_constraint(K::Length(lines[0], 8.0));
        sk.add_constraint(K::Length(lines[1], 5.0));
        let corner = ends[0].0;
        let anchor = prev.unwrap_or(origin);
        let (dx, dy) = match prev {
            None => (0.0, 0.0),
            Some(_) if k % 25 == 0 => (-24.0 * 12.0, 9.0),
            Some(_) => (12.0, 0.0),
        };
        sk.add_constraint(K::HorizontalDistance(anchor, corner, dx));
        sk.add_constraint(K::VerticalDistance(anchor, corner, dy));
        curves.extend(lines);
        prev = Some(corner);
    }
    (sk, curves)
}

/// A floor plan of `k × k` square rooms drawn wall by wall, as a DXF
/// import after AutoConstrain has it: every wall segment is a line of its
/// own, the segments meeting at a junction are tied by coincident
/// constraints, every wall is horizontal or vertical, the walls of the
/// first row and column are equal to their neighbours, the first wall of
/// each has a length and the corner is fixed: fully constrained, nothing
/// redundant. Returns the sketch and the walls.
pub(super) fn floor_plan(k: usize) -> (Sketch, Vec<EntityId>) {
    let mut sk = Sketch::new();
    let s = 10.0;
    let at = |i: usize, j: usize| {
        let wobble = (((i * 31 + j * 17) % 11) as f64 - 5.0) * 0.02;
        Vec2::new(i as f64 * s + wobble, j as f64 * s - wobble)
    };
    // Walls along x (between (i, j) and (i + 1, j)) and along y.
    let mut walls = Vec::new();
    let mut hx = vec![vec![None; k + 1]; k];
    let mut vy = vec![vec![None; k]; k + 1];
    for j in 0..=k {
        for i in 0..k {
            let l = sk.add_line(at(i, j), at(i + 1, j));
            hx[i][j] = Some(l);
            walls.push(l);
        }
    }
    for i in 0..=k {
        for j in 0..k {
            let l = sk.add_line(at(i, j), at(i, j + 1));
            vy[i][j] = Some(l);
            walls.push(l);
        }
    }
    let start = |sk: &Sketch, l: EntityId| sk.endpoints(l).unwrap().0;
    let end = |sk: &Sketch, l: EntityId| sk.endpoints(l).unwrap().1;
    for i in 0..=k {
        for j in 0..=k {
            // The ends meeting at junction (i, j).
            let mut ends = Vec::new();
            if i < k {
                ends.push(start(&sk, hx[i][j].unwrap()));
            }
            if j < k {
                ends.push(start(&sk, vy[i][j].unwrap()));
            }
            if i > 0 {
                ends.push(end(&sk, hx[i - 1][j].unwrap()));
            }
            if j > 0 {
                ends.push(end(&sk, vy[i][j - 1].unwrap()));
            }
            for w in ends.windows(2) {
                sk.add_constraint(K::Coincident(w[0], w[1]));
            }
        }
    }
    for row in &hx {
        for w in row {
            sk.add_constraint(K::Horizontal(w.unwrap()));
        }
    }
    for col in &vy {
        for w in col {
            sk.add_constraint(K::Vertical(w.unwrap()));
        }
    }
    for i in 1..k {
        sk.add_constraint(K::Equal(hx[i - 1][0].unwrap(), hx[i][0].unwrap()));
        sk.add_constraint(K::Equal(vy[0][i - 1].unwrap(), vy[0][i].unwrap()));
    }
    let first = hx[0][0].unwrap();
    sk.add_constraint(K::Length(first, s));
    sk.add_constraint(K::Length(vy[0][0].unwrap(), s));
    sk.add_constraint(K::Fix(start(&sk, first)));
    (sk, walls)
}

/// A braced grid framework of `k × k` square cells (Bolker and Crapo): the
/// bars between neighbouring nodes share their nodes, every bar has its
/// length, the cells of the first row and column carry a diagonal brace
/// (the `2k − 1` braces that make a square grid rigid), the first bar is
/// horizontal and the first node fixed: fully constrained, nothing
/// redundant, and every node coupled to its neighbours in two directions
/// (nothing peels). Returns the sketch, its bars and its nodes.
pub(super) fn braced_grid(k: usize) -> (Sketch, Vec<EntityId>, Vec<EntityId>) {
    let mut sk = Sketch::new();
    let s = 10.0;
    let mut nodes = Vec::new();
    for j in 0..=k {
        for i in 0..=k {
            let wobble = (((i * 31 + j * 17) % 11) as f64 - 5.0) * 0.03;
            nodes.push(sk.add_point(Vec2::new(i as f64 * s + wobble, j as f64 * s - wobble)));
        }
    }
    let at = |i: usize, j: usize| nodes[j * (k + 1) + i];
    let mut bars = Vec::new();
    for j in 0..=k {
        for i in 0..=k {
            if i < k {
                bars.push(sk.add_line_between(at(i, j), at(i + 1, j)));
            }
            if j < k {
                bars.push(sk.add_line_between(at(i, j), at(i, j + 1)));
            }
        }
    }
    for i in 0..k {
        bars.push(sk.add_line_between(at(i, 0), at(i + 1, 1)));
    }
    for j in 1..k {
        bars.push(sk.add_line_between(at(0, j), at(1, j + 1)));
    }
    for &b in &bars {
        let (p, q) = sk.endpoints(b).unwrap();
        let d = sk.point(p).unwrap().distance(sk.point(q).unwrap());
        // The design lengths: the square grid, whatever was drawn.
        let len = if d > 1.2 * s {
            s * std::f64::consts::SQRT_2
        } else {
            s
        };
        sk.add_constraint(K::Length(b, len));
    }
    sk.add_constraint(K::Horizontal(bars[0]));
    sk.add_constraint(K::Fix(at(0, 0)));
    (sk, bars, nodes)
}

/// An imported drawing: `n` closed outlines of `sides` lines, each line
/// with end points of its own a hair apart from its neighbours' (what a
/// DXF gives), nothing constrained. AutoConstrain and Auto Dimension run on
/// it; the outlines touch nothing, so each is a block of its own.
pub(super) fn imported(n: usize, sides: usize) -> Sketch {
    let mut sk = Sketch::with_origin();
    for k in 0..n {
        let c = Vec2::new((k % 25) as f64 * 20.0 + 10.0, (k / 25) as f64 * 20.0 + 10.0);
        let corner = |i: usize| {
            let a = i as f64 / sides as f64 * std::f64::consts::TAU + 0.3;
            c + Vec2::from_angle(a) * 6.0
        };
        for i in 0..sides {
            let gap = Vec2::new(0.002, -0.001);
            sk.add_line(corner(i) + gap, corner(i + 1));
        }
    }
    sk
}

/// AutoConstrain and then Auto Dimension on [`imported`] outlines of `n`
/// lines, `runs` times: the sketch and the results of the last run, and the
/// median times of each, in ms.
fn auto_import(
    n: usize,
    runs: usize,
) -> (
    Sketch,
    crate::auto::AutoConstrainResult,
    crate::auto::AutoDimensionResult,
    f64,
    f64,
) {
    let (mut ac_ms, mut ad_ms) = (Vec::new(), Vec::new());
    let mut last = None;
    for _ in 0..runs {
        let mut sk = imported(n / 8, 8);
        let t = Instant::now();
        let ac = crate::auto::auto_constrain(&mut sk, &Default::default()).expect("autoconstrain");
        ac_ms.push(t.elapsed().as_secs_f64() * 1e3);
        let t = Instant::now();
        let ad = crate::auto::auto_dimension(&mut sk, &Default::default()).expect("autodim");
        ad_ms.push(t.elapsed().as_secs_f64() * 1e3);
        last = Some((sk, ac, ad));
    }
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let (sk, ac, ad) = last.expect("one run at least");
    (sk, ac, ad, median(ac_ms), median(ad_ms))
}

/// Median of a few runs of `f`.
fn time(runs: usize, mut f: impl FnMut()) -> Duration {
    let mut t: Vec<Duration> = (0..runs)
        .map(|_| {
            let s = Instant::now();
            f();
            s.elapsed()
        })
        .collect();
    t.sort();
    t[t.len() / 2]
}

/// Prints the timings of one sketch: a full solve (with the per-entity
/// analysis), a counting solve, the degrees of freedom alone, and a drag of
/// `drag` towards `to` in ten pointer moves.
fn report(name: &str, sk: &Sketch, curves: usize, drag: EntityId, to: Vec2) -> SolveResult {
    let mut res = None;
    let full = time(3, || {
        let mut s = sk.clone();
        res = Some(solve(&mut s));
    });
    let res = res.unwrap();
    let counts = time(3, || {
        let mut s = sk.clone();
        solve_counts(&mut s);
    });
    let dof = time(3, || {
        degrees_of_freedom(sk);
    });
    let mut solved = sk.clone();
    solve(&mut solved);
    let from = solved.point(drag).unwrap();
    let mut alone = solved.clone();
    let mut cache = DragCache::default();
    let mut moves = Vec::new();
    let mut cached = Vec::new();
    for k in 1..=10 {
        let target = from + (to - from) * (k as f64 / 10.0);
        let t = Instant::now();
        let r = solve_with_drag(&mut alone, drag, target);
        moves.push(t.elapsed());
        assert_eq!(r.status, SolveStatus::Ok, "{name}: drag move {k}: {r:?}");
        let t = Instant::now();
        let rc = solve_with_drag_cached(&mut solved, drag, target, &mut cache);
        cached.push(t.elapsed());
        assert_eq!(r, rc, "{name}: drag move {k}");
        assert_eq!(alone, solved, "{name}: drag move {k}: the same positions");
    }
    moves.sort();
    cached.sort();
    eprintln!(
        "{name}: {curves} curves, {} entities, {} constraints, {} variables: solve {:.1} ms, \
         solve_counts {:.1} ms, degrees_of_freedom {:.1} ms, drag move median {:.1} ms (max {:.1} ms), \
         with the drag cache {:.1} ms (max {:.1} ms); dof {}, status {:?}",
        sk.entities.len(),
        sk.constraints.len(),
        2 * sk.points().count(),
        full.as_secs_f64() * 1e3,
        counts.as_secs_f64() * 1e3,
        dof.as_secs_f64() * 1e3,
        moves[moves.len() / 2].as_secs_f64() * 1e3,
        moves[moves.len() - 1].as_secs_f64() * 1e3,
        cached[cached.len() / 2].as_secs_f64() * 1e3,
        cached[cached.len() - 1].as_secs_f64() * 1e3,
        res.dof,
        res.status,
    );
    res
}

#[test]
fn a_dimensioned_truss_is_fully_constrained_and_drags() {
    let (sk, lines, pts) = truss(60);
    let mut s = sk.clone();
    let res = solve(&mut s);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    assert_eq!(res.dof, 0, "{res:?}");
    assert_eq!(res.redundant, 0);
    assert!(res.under_constrained.is_empty());
    assert_eq!(degrees_of_freedom(&sk), 0);
    for &l in &lines {
        let K::Length(_, len) = s
            .constraints
            .values()
            .find_map(|c| match c.kind {
                K::Length(id, v) if id == l => Some(K::Length(id, v)),
                _ => None,
            })
            .unwrap()
        else {
            unreachable!()
        };
        let (a, b) = s.endpoints(l).unwrap();
        let d = s.point(a).unwrap().distance(s.point(b).unwrap());
        assert!((d - len).abs() < 1e-8, "{d} {len}");
    }
    // Without the fix the truss slides and turns: three degrees of freedom.
    let mut free = sk.clone();
    let fix = free
        .constraints
        .iter()
        .find(|(_, c)| matches!(c.kind, K::Fix(_)))
        .map(|(id, _)| *id)
        .unwrap();
    free.remove_constraint(fix);
    let res = solve(&mut free);
    assert_eq!(res.dof, 2, "{res:?}");
    let target = free.point(pts[30]).unwrap() + Vec2::new(3.0, -1.0);
    let r = solve_with_drag(&mut free, pts[30], target);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
}

#[test]
fn pocketed_plate_is_fully_constrained() {
    let (sk, _) = pockets(60);
    let mut s = sk.clone();
    let res = solve(&mut s);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    assert_eq!(res.dof, 0, "{res:?}");
    assert!(res.under_constrained.is_empty(), "{res:?}");
    assert_eq!(degrees_of_freedom(&sk), 0);
}

#[test]
#[ignore = "timings: cargo test -p cad-sketch solver_perf -- --ignored --nocapture"]
fn solver_perf_large_constrained_sketches() {
    // `SOLVER_PERF_SIZES=500` measures one size only; `SOLVER_PERF_DENSE=1`
    // also times the truss, the plate and the braced grid of up to 500
    // curves with dense matrices only (the solver before the sparse path);
    // `SOLVER_PERF_EXACT=1` also runs AutoConstrain and Auto Dimension on
    // the import of up to 500 lines with the solver deciding every
    // candidate (as before the decisions without a solve), `=all` on every
    // size (minutes at 2000), and checks that the results are the same.
    let dense = std::env::var("SOLVER_PERF_DENSE").is_ok_and(|v| v == "1");
    let exact_var = std::env::var("SOLVER_PERF_EXACT").unwrap_or_default();
    let (exact, exact_all) = (exact_var == "1", exact_var == "all");
    let sizes: Vec<usize> = std::env::var("SOLVER_PERF_SIZES")
        .ok()
        .map(|v| v.split(',').filter_map(|x| x.trim().parse().ok()).collect())
        .unwrap_or_else(|| vec![500, 2000]);
    for n in sizes {
        // A truss of n bars.
        let (sk, lines, pts) = truss(n / 2);
        let mid = pts[pts.len() / 2];
        let to = sk.point(mid).unwrap() + Vec2::new(2.0, 1.0);
        // Fully constrained: the drag cannot move it; free the fix first.
        let mut free = sk.clone();
        let fix = free
            .constraints
            .iter()
            .find(|(_, c)| matches!(c.kind, K::Fix(_)))
            .map(|(id, _)| *id)
            .unwrap();
        free.remove_constraint(fix);
        let res = report(&format!("truss {n}"), &free, lines.len(), mid, to);
        if dense && n <= 500 {
            let _path = SparseThreshold::set(usize::MAX);
            report(&format!("truss {n} (dense)"), &free, lines.len(), mid, to);
        }
        assert_eq!(res.dof, 2);
        // A pocketed plate of n lines.
        let (sk, curves) = pockets(n / 4);
        let corner = sk.endpoints(curves[curves.len() / 2]).unwrap().0;
        let to = sk.point(corner).unwrap() + Vec2::new(0.5, 0.5);
        let res = report(&format!("plate {n}"), &sk, curves.len(), corner, to);
        if dense && n <= 500 {
            let _path = SparseThreshold::set(usize::MAX);
            report(&format!("plate {n} (dense)"), &sk, curves.len(), corner, to);
        }
        assert_eq!(res.dof, 0);
        // A braced grid of about n bars.
        let k = ((n as f64 / 2.0).sqrt()).round() as usize;
        let (sk, bars, nodes) = braced_grid(k);
        let mut free = sk.clone();
        let fix = free
            .constraints
            .iter()
            .find(|(_, c)| matches!(c.kind, K::Fix(_)))
            .map(|(id, _)| *id)
            .unwrap();
        free.remove_constraint(fix);
        let mid = nodes[nodes.len() / 2];
        let to = sk.point(mid).unwrap() + Vec2::new(1.0, 0.5);
        let res = report(&format!("braced grid {n}"), &free, bars.len(), mid, to);
        if dense && n <= 500 {
            let _path = SparseThreshold::set(usize::MAX);
            report(
                &format!("braced grid {n} (dense)"),
                &free,
                bars.len(),
                mid,
                to,
            );
        }
        assert_eq!(res.dof, 2);
        // A floor plan of about n walls.
        let k = ((n as f64 / 2.0).sqrt()).round() as usize;
        let (sk, walls) = floor_plan(k);
        let corner = sk.endpoints(walls[walls.len() / 2]).unwrap().0;
        let to = sk.point(corner).unwrap() + Vec2::new(0.5, 0.5);
        report(&format!("floor plan {n}"), &sk, walls.len(), corner, to);
        // An imported drawing of n lines: AutoConstrain, then Auto
        // Dimension (median of three), then the solve of the result.
        let (sk, ac, ad, ac_ms, ad_ms) = auto_import(n, 3);
        eprintln!(
            "import {n}: AutoConstrain {ac_ms:.0} ms ({} added, {} tried, dof {} -> {}), \
             Auto Dimension {ad_ms:.0} ms ({} added, {} tried, dof {})",
            ac.added.len(),
            ac.tried,
            ac.dof_before,
            ac.dof_after,
            ad.dimensions.len(),
            ad.tried,
            ad.dof_after,
        );
        if exact && n <= 500 || exact_all {
            // Every candidate decided by solving the parts it touches (the
            // runs before the decisions without a solve): the same result.
            let _exact = crate::auto::ExactTrials::set();
            let (sk_exact, ac_exact, ad_exact, ac_ms, ad_ms) = auto_import(n, 1);
            eprintln!(
                "import {n}, the solver deciding every candidate: AutoConstrain {ac_ms:.0} ms, \
                 Auto Dimension {ad_ms:.0} ms; the same constraints, dimensions and positions"
            );
            assert_eq!(ac_exact, ac, "import {n}: AutoConstrain");
            assert_eq!(ad_exact, ad, "import {n}: Auto Dimension");
            assert_eq!(sk_exact, sk, "import {n}: the sketch");
        }
        let line = sk.curves().next().unwrap();
        let p = sk.endpoints(line).unwrap().0;
        let to = sk.point(p).unwrap() + Vec2::new(0.5, 0.5);
        let curves = sk.curves().count();
        report(&format!("import {n} constrained"), &sk, curves, p, to);
    }
}

/// The degrees of freedom, redundant equations and free entities the dense
/// matrices give for the whole system of `sk` at its current geometry (an
/// SVD of the full Jacobian, the null space from the eigenvectors of JᵀJ).
fn dense_reference(sk: &Sketch) -> (usize, usize, Vec<EntityId>) {
    let sys = System::build(sk);
    let n = sys.vars.len();
    let all = Block {
        eqs: (0..sys.eqs.len()).collect(),
        vars: (0..n).collect(),
        // Every variable is a column (pinned ones too).
        pins: true,
        peeled: Vec::new(),
    };
    let col: Vec<usize> = (0..n).collect();
    let (_, j) = sys.block_residual_jacobian(&all, &col);
    let rank = numerical_rank(&j);
    let dof = n - rank;
    let mut free = vec![false; n];
    if dof > 0 {
        let jtj = j.transpose() * &j;
        let eig = jtj.symmetric_eigen();
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by(|a, b| eig.eigenvalues[*a].total_cmp(&eig.eigenvalues[*b]));
        for &k in order.iter().take(dof) {
            for (i, f) in free.iter_mut().enumerate() {
                if eig.eigenvectors.column(k)[i].abs() > 1e-6 {
                    *f = true;
                }
            }
        }
    }
    let mut ents: Vec<EntityId> = sk
        .entities
        .keys()
        .filter(|id| sys.entity_vars(sk, **id).iter().any(|&v| free[v]))
        .copied()
        .collect();
    ents.sort();
    (dof, sys.eqs.len() - rank, ents)
}

/// Large blocks go through the sparse factorizations: their degrees of
/// freedom, redundant equations and free entities are those of the dense
/// matrices.
#[test]
fn sparse_blocks_count_like_the_dense_matrices() {
    let fix_of = |sk: &Sketch| {
        sk.constraints
            .iter()
            .find(|(_, c)| matches!(c.kind, K::Fix(_)))
            .map(|(id, _)| *id)
            .unwrap()
    };
    let mut cases: Vec<(&str, Sketch)> = Vec::new();
    let (sk, _, _) = truss(150);
    cases.push(("fixed truss", sk.clone()));
    let mut free = sk.clone();
    free.remove_constraint(fix_of(&sk));
    cases.push(("free truss", free));
    let (mut redundant, lines, _) = truss(150);
    let len = redundant
        .constraints
        .values()
        .find_map(|c| match c.kind {
            K::Length(l, v) if l == lines[40] => Some(v),
            _ => None,
        })
        .unwrap();
    redundant.add_constraint(K::Length(lines[40], len));
    cases.push(("truss with a repeated bar", redundant));
    let (mut loose, lines, _) = truss(150);
    let drop: Vec<ConstraintId> = loose
        .constraints
        .iter()
        .filter(|(_, c)| matches!(c.kind, K::Length(l, _) if l == lines[60] || l == lines[200]))
        .map(|(id, _)| *id)
        .collect();
    for c in drop {
        loose.remove_constraint(c);
    }
    cases.push(("truss with two hinges", loose));
    let (grid, bars, _) = braced_grid(12);
    cases.push(("braced grid", grid.clone()));
    let mut open = grid.clone();
    let loose: Vec<ConstraintId> = open
        .constraints
        .iter()
        .filter(|(_, c)| matches!(c.kind, K::Length(l, _) if l == bars[5] || l == bars[100]))
        .map(|(id, _)| *id)
        .collect();
    for c in loose {
        open.remove_constraint(c);
    }
    cases.push(("braced grid with two bars free", open));
    let (mut over, _, nodes) = braced_grid(12);
    // A brace in a cell the others already hold square: redundant (and
    // consistent: as long as the square grid has it).
    let (p, q) = (nodes[40], nodes[54]);
    let mut square = over.clone();
    solve(&mut square);
    let d = square.point(p).unwrap().distance(square.point(q).unwrap());
    let extra = over.add_line_between(p, q);
    over.add_constraint(K::Length(extra, d));
    cases.push(("braced grid with an extra brace", over));
    // Every straight bar equal to the first instead of dimensioned: the
    // first bar's coordinates are read by hundreds of equations (dense
    // columns, handled as a low-rank update).
    let (mut star, bars, _) = braced_grid(12);
    let lengths: Vec<(ConstraintId, EntityId)> = star
        .constraints
        .iter()
        .filter_map(|(id, c)| match c.kind {
            K::Length(l, v) if (v - 10.0).abs() < 1e-9 && l != bars[0] => Some((*id, l)),
            _ => None,
        })
        .collect();
    for (id, l) in lengths {
        star.remove_constraint(id);
        star.add_constraint(K::Equal(bars[0], l));
    }
    cases.push(("braced grid of bars equal to the first", star));
    // A large block that peels, with a repeated constraint in it: the
    // redundant equation is counted (it used to be lost against the peeled
    // equations' rank).
    let (mut plate, curves) = pockets(40);
    plate.add_constraint(K::Horizontal(curves[9 * 4]));
    cases.push(("plate with a repeated horizontal", plate));
    for (name, sk) in cases {
        let fallbacks = dense_fallbacks();
        let mut solved = sk.clone();
        let res = solve(&mut solved);
        assert_eq!(
            dense_fallbacks(),
            fallbacks,
            "{name}: the sparse QR decided"
        );
        assert_eq!(res.status, SolveStatus::Ok, "{name}: {res:?}");
        let blocks = System::build(&solved).blocks();
        assert!(
            blocks
                .iter()
                .any(|b| System::is_sparse(b) || !b.peeled.is_empty()),
            "{name}: a block is large enough for the sparse path or peels"
        );
        let (dof, redundant, free) = dense_reference(&solved);
        assert_eq!(res.dof, dof, "{name}: degrees of freedom");
        assert_eq!(res.redundant, redundant, "{name}: redundant equations");
        assert_eq!(degrees_of_freedom(&solved), dof, "{name}");
        assert_eq!(res.under_constrained, free, "{name}: free entities");
    }
}

#[test]
fn a_floor_plan_and_a_braced_grid_are_fully_constrained() {
    let (sk, bars, _) = braced_grid(6);
    let mut s = sk.clone();
    let res = solve(&mut s);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    assert_eq!((res.dof, res.redundant), (0, 0), "{res:?}");
    for b in bars {
        let (p, q) = s.endpoints(b).unwrap();
        let d = s.point(p).unwrap().distance(s.point(q).unwrap());
        assert!(
            (d - 10.0).abs() < 1e-8 || (d - 200f64.sqrt()).abs() < 1e-8,
            "{d}"
        );
    }
    let (sk, walls) = floor_plan(4);
    let mut s = sk.clone();
    let res = solve(&mut s);
    assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
    assert_eq!((res.dof, res.redundant), (0, 0), "{res:?}");
    assert_eq!(res.dof, degrees_of_freedom(&sk), "{res:?}");
    // Every wall is still as long as its neighbour along the wall.
    let len = |l: EntityId| {
        let (a, b) = s.endpoints(l).unwrap();
        s.point(a).unwrap().distance(s.point(b).unwrap())
    };
    assert!((len(walls[0]) - 10.0).abs() < 1e-8);
    assert!((len(walls[0]) - len(walls[1])).abs() < 1e-8);
}

/// Solves a copy of `sk` with the blocks of more than `threshold` variables
/// on the sparse path (`usize::MAX`: every block dense).
fn solve_with(sk: &Sketch, threshold: usize) -> (Sketch, SolveResult) {
    let _path = SparseThreshold::set(threshold);
    let mut s = sk.clone();
    let r = solve(&mut s);
    (s, r)
}

/// Where solving `sk` with dense matrices only and with the sparse path for
/// the blocks above `threshold` differ: the status, the degrees of freedom,
/// the redundant equations, the violated constraints, the free entities,
/// the degrees of freedom counted alone, and the solved positions (within
/// `1e-7`).
fn path_differences(name: &str, sk: &Sketch, threshold: usize) -> Vec<String> {
    let (d, rd) = solve_with(sk, usize::MAX);
    let (s, rs) = solve_with(sk, threshold);
    let mut out = Vec::new();
    let mut differ = |what: &str, a: String, b: String| {
        if a != b {
            out.push(format!("{name}: {what}: dense {a}, sparse {b}"));
        }
    };
    differ(
        "status",
        format!("{:?}", rd.status),
        format!("{:?}", rs.status),
    );
    differ("dof", rd.dof.to_string(), rs.dof.to_string());
    differ(
        "redundant",
        rd.redundant.to_string(),
        rs.redundant.to_string(),
    );
    differ(
        "violated",
        format!("{:?}", rd.violated),
        format!("{:?}", rs.violated),
    );
    differ(
        "free entities",
        format!("{:?}", rd.under_constrained),
        format!("{:?}", rs.under_constrained),
    );
    let dof_dense = {
        let _path = SparseThreshold::set(usize::MAX);
        degrees_of_freedom(&d)
    };
    let dof_sparse = {
        let _path = SparseThreshold::set(threshold);
        degrees_of_freedom(&s)
    };
    differ(
        "degrees_of_freedom",
        dof_dense.to_string(),
        dof_sparse.to_string(),
    );
    let (at, gap) = d
        .points()
        .filter_map(|(id, p)| s.point(id).ok().map(|q| (id, p.distance(q))))
        .fold(
            (None, 0.0f64),
            |(at, m), (id, x)| {
                if x > m { (Some(id), x) } else { (at, m) }
            },
        );
    // A conflicting solve ends where the iteration stalls, which rounding
    // moves a little.
    let close = if rd.status == SolveStatus::Ok {
        1e-7
    } else {
        1e-4
    };
    if gap > close {
        out.push(format!("{name}: point {at:?} solved {gap:.2e} apart"));
    }
    out
}

/// A staircase of `steps` steps drawn as one chain of curves: horizontal
/// and vertical lines with a quarter arc at every corner, tangent to both
/// through the joint, every line dimensioned, every arc's radius
/// dimensioned, every second arc with a concentric circle held by a
/// concentric distance, an ellipse on the first arc's centre, and at the
/// top a control point spline joined to the last line with curvature
/// continuity and a conic tangent to the spline (both free otherwise). The
/// start is fixed. Returns the sketch, its lines and its arcs.
pub(super) fn staircase(steps: usize) -> (Sketch, Vec<EntityId>, Vec<EntityId>) {
    let mut sk = Sketch::new();
    let v = Vec2::new;
    let mut lines = Vec::new();
    let mut arcs = Vec::new();
    let mut prev_arc: Option<EntityId> = None;
    // A little noise so the solver has work to do.
    let wob = |k: usize| ((k * 7919) % 13) as f64 * 1e-3;
    for k in 0..=steps {
        let o = v(6.0 * k as f64, 6.0 * k as f64);
        let h = sk.add_line(o + v(wob(k), 0.0), o + v(4.0, wob(k + 1)));
        sk.add_constraint(K::Horizontal(h));
        sk.add_constraint(K::Length(h, 4.0));
        let (hs, he) = sk.endpoints(h).unwrap();
        if let Some(a) = prev_arc {
            let Entity::Arc { start, .. } = sk.entities[&a] else {
                unreachable!()
            };
            sk.add_constraint(K::Coincident(start, hs));
            sk.add_constraint(K::Tangent(h, a));
        } else {
            sk.add_constraint(K::Fix(hs));
        }
        lines.push(h);
        if k == steps {
            break;
        }
        let a1 = sk.add_arc(o + v(4.0, 1.0), o + v(4.0, 0.0), o + v(5.0, 1.0));
        let Entity::Arc {
            center: c1,
            start: s1,
            end: e1,
        } = sk.entities[&a1]
        else {
            unreachable!()
        };
        sk.add_constraint(K::Coincident(he, s1));
        sk.add_constraint(K::Tangent(h, a1));
        sk.add_constraint(K::Radius(a1, 1.0));
        let vl = sk.add_line(o + v(5.0, 1.0 + wob(k + 2)), o + v(5.0 - wob(k + 3), 5.0));
        let (vs, ve) = sk.endpoints(vl).unwrap();
        sk.add_constraint(K::Coincident(e1, vs));
        sk.add_constraint(K::Tangent(vl, a1));
        sk.add_constraint(K::Vertical(vl));
        sk.add_constraint(K::Length(vl, 4.0));
        let a2 = sk.add_arc(o + v(6.0, 5.0), o + v(6.0, 6.0), o + v(5.0, 5.0));
        let Entity::Arc { end: e2, .. } = sk.entities[&a2] else {
            unreachable!()
        };
        sk.add_constraint(K::Coincident(ve, e2));
        sk.add_constraint(K::Tangent(vl, a2));
        sk.add_constraint(K::Radius(a2, 1.0));
        if k % 2 == 0 {
            let c = sk.add_circle(o + v(4.0, 1.0 + wob(k)), 1.4);
            sk.add_constraint(K::Concentric(a1, c));
            sk.add_constraint(K::ConcentricDistance(a1, c, 0.5));
        }
        if k == 0 {
            let centre = sk.add_point(o + v(4.0, 1.0));
            let major = sk.add_point(o + v(4.6, 1.0));
            let el = sk.add_ellipse_on(centre, major, 0.3);
            sk.add_constraint(K::Coincident(c1, centre));
            sk.add_constraint(K::HorizontalPoints(centre, major));
            sk.add_constraint(K::Distance(centre, major, 0.6));
            sk.add_constraint(K::Radius(el, 0.3));
        }
        lines.push(vl);
        arcs.push(a1);
        arcs.push(a2);
        prev_arc = Some(a2);
    }
    // The spline and the conic at the top.
    let last = *lines.last().unwrap();
    let (_, end) = sk.endpoints(last).unwrap();
    let p = sk.point(end).unwrap();
    let mut cps = vec![end];
    for (dx, dy) in [(2.0, 0.0), (4.0, 0.3), (5.0, 2.0)] {
        cps.push(sk.add_point(p + v(dx, dy)));
    }
    let spline = sk.add_spline_on(cps.clone(), false, false);
    sk.add_constraint(K::Curvature(last, spline));
    let tip = sk.point(cps[3]).unwrap();
    let conic = sk.add_conic(tip, tip + v(2.0, 4.0), tip + v(1.0, 3.0), 0.4);
    let Entity::Conic { start, .. } = sk.entities[&conic] else {
        unreachable!()
    };
    sk.add_constraint(K::Coincident(cps[3], start));
    sk.add_constraint(K::Tangent(spline, conic));
    (sk, lines, arcs)
}

/// The sparse path gives what the dense matrices give on curves too: arcs
/// and circles, the tangency joints (whose distance form is rank
/// deficient), concentric circles, an ellipse, a control point spline with
/// a curvature joint and a conic, in a block of several hundred variables;
/// and on a corpus of small sketches with every block forced onto the
/// sparse path.
#[test]
fn sparse_and_dense_paths_agree_on_curves() {
    let mut problems = Vec::new();
    let (stairs, lines, _) = staircase(16);
    {
        let solved = solve_with(&stairs, SPARSE_MIN_VARS).0;
        let blocks = System::build(&solved).blocks();
        assert!(
            blocks.iter().any(System::is_sparse),
            "the staircase has a block on the sparse path: {:?}",
            blocks.iter().map(|b| b.vars.len()).max()
        );
    }
    let before = dense_fallbacks();
    problems.extend(path_differences("staircase", &stairs, SPARSE_MIN_VARS));
    let (_, r) = solve_with(&stairs, SPARSE_MIN_VARS);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    // The spline and the conic are free; the rest is held.
    assert!(r.dof > 0 && r.dof < 12, "{r:?}");
    assert_eq!(r.redundant, 0, "{r:?}");
    // Every block on the sparse path was decided by the sparse QR.
    assert_eq!(dense_fallbacks(), before, "no dense fallback");
    // Not fixed: the whole chain slides and turns.
    let mut free = stairs.clone();
    let fix = free
        .constraints
        .iter()
        .find(|(_, c)| matches!(c.kind, K::Fix(_)))
        .map(|(id, _)| *id)
        .unwrap();
    free.remove_constraint(fix);
    problems.extend(path_differences(
        "staircase, not fixed",
        &free,
        SPARSE_MIN_VARS,
    ));
    // A repeated radius: redundant.
    let mut repeated = stairs.clone();
    let arc = repeated
        .constraints
        .values()
        .find_map(|c| match c.kind {
            K::Radius(a, _) => Some(a),
            _ => None,
        })
        .unwrap();
    repeated.add_constraint(K::Radius(arc, 1.0));
    problems.extend(path_differences(
        "staircase with a repeated radius",
        &repeated,
        SPARSE_MIN_VARS,
    ));
    // A position the chain cannot reach: conflicting.
    let mut conflict = stairs.clone();
    let first = conflict.endpoints(lines[0]).unwrap().0;
    let far = conflict.endpoints(lines[10]).unwrap().1;
    conflict.add_constraint(K::HorizontalDistance(first, far, 3.0));
    problems.extend(path_differences(
        "staircase pulled out of reach",
        &conflict,
        SPARSE_MIN_VARS,
    ));
    let (_, r) = solve_with(&conflict, SPARSE_MIN_VARS);
    assert_ne!(r.status, SolveStatus::Ok, "{r:?}");
    assert!(!r.violated.is_empty(), "{r:?}");
    // Small sketches, every block on the sparse path.
    for (name, sk) in small_corpus() {
        problems.extend(path_differences(name, &sk, 0));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Small sketches of every kind of curve and constraint (for comparing
/// the paths with every block forced onto the sparse one).
fn small_corpus() -> Vec<(&'static str, Sketch)> {
    let v = Vec2::new;
    let mut out = Vec::new();
    // A slot: two lines and two arcs tangent at their joints.
    let mut slot = Sketch::with_origin();
    let l1 = slot.add_line(v(0.0, 0.0), v(10.0, 0.1));
    let l2 = slot.add_line(v(10.0, 4.0), v(0.1, 4.0));
    let a1 = slot.add_arc(v(10.0, 2.0), v(10.0, 0.1), v(10.0, 4.0));
    let a2 = slot.add_arc(v(0.0, 2.0), v(0.1, 4.0), v(0.0, 0.0));
    let ends = |sk: &Sketch, e: EntityId| match sk.entities[&e] {
        Entity::Arc { start, end, .. } => (start, end),
        _ => sk.endpoints(e).unwrap(),
    };
    for (a, b) in [(l1, a1), (a1, l2), (l2, a2), (a2, l1)] {
        let (_, ae) = ends(&slot, a);
        let (bs, _) = ends(&slot, b);
        slot.add_constraint(K::Coincident(ae, bs));
        let (line, arc) = if matches!(slot.entities[&a], Entity::Line { .. }) {
            (a, b)
        } else {
            (b, a)
        };
        slot.add_constraint(K::Tangent(line, arc));
    }
    slot.add_constraint(K::Horizontal(l1));
    slot.add_constraint(K::Length(l1, 10.0));
    slot.add_constraint(K::Radius(a1, 2.0));
    let start = ends(&slot, l1).0;
    slot.add_constraint(K::Coincident(Sketch::ORIGIN, start));
    out.push(("slot", slot.clone()));
    let mut loose = slot.clone();
    let r = loose
        .constraints
        .iter()
        .find(|(_, c)| matches!(c.kind, K::Radius(..)))
        .map(|(id, _)| *id)
        .unwrap();
    loose.remove_constraint(r);
    out.push(("slot without its radius", loose));
    // Circles: concentric, tangent to a line, equal, a point on one.
    let mut circles = Sketch::with_origin();
    let c1 = circles.add_circle(v(0.0, 0.0), 5.0);
    let c2 = circles.add_circle(v(0.1, 0.0), 7.0);
    let c3 = circles.add_circle(v(20.0, 1.0), 4.0);
    let l = circles.add_line(v(-10.0, -9.0), v(30.0, -8.0));
    let p = circles.add_point(v(20.0, 5.0));
    circles.add_constraint(K::Concentric(c1, c2));
    circles.add_constraint(K::ConcentricDistance(c1, c2, 2.0));
    circles.add_constraint(K::Tangent(l, c3));
    circles.add_constraint(K::Equal(c1, c3));
    circles.add_constraint(K::PointOnCurve(p, c3));
    circles.add_constraint(K::Horizontal(l));
    out.push(("circles", circles));
    // Nearly tangent circles, one fixed: both paths see the same rank.
    let mut kissing = Sketch::new();
    let k1 = kissing.add_circle(v(0.0, 0.0), 5.0);
    let k2 = kissing.add_circle(v(8.0 + 1e-7, 0.0), 3.0);
    kissing.add_constraint(K::Fix(k1));
    kissing.add_constraint(K::Radius(k2, 3.0));
    kissing.add_constraint(K::Tangent(k1, k2));
    out.push(("nearly tangent circles", kissing));
    // Splines and a conic joined to lines and arcs.
    let mut curves = Sketch::with_origin();
    let base = curves.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let (bs, be) = curves.endpoints(base).unwrap();
    let mut cps = vec![be];
    for (x, y) in [(13.0, 0.0), (15.0, 2.0), (16.0, 5.0)] {
        cps.push(curves.add_point(v(x, y)));
    }
    let sp = curves.add_spline_on(cps.clone(), false, false);
    curves.add_constraint(K::Curvature(base, sp));
    let fit = curves.add_spline(&[v(0.0, 10.0), v(4.0, 12.0), v(8.0, 9.0)], false);
    let arc = curves.add_arc(v(8.0, 6.0), v(8.0, 9.0), v(11.0, 6.0));
    let Entity::Spline { points, .. } = &curves.entities[&fit] else {
        unreachable!()
    };
    let fit_end = *points.last().unwrap();
    let Entity::Arc { start, .. } = curves.entities[&arc] else {
        unreachable!()
    };
    curves.add_constraint(K::Coincident(fit_end, start));
    curves.add_constraint(K::Tangent(fit, arc));
    let tip = curves.point(cps[3]).unwrap();
    let conic = curves.add_conic(tip, tip + v(3.0, 3.0), tip + v(0.5, 2.5), 0.5);
    let Entity::Conic { start, .. } = curves.entities[&conic] else {
        unreachable!()
    };
    curves.add_constraint(K::Coincident(cps[3], start));
    curves.add_constraint(K::Tangent(sp, conic));
    curves.add_constraint(K::Horizontal(base));
    curves.add_constraint(K::Fix(bs));
    out.push(("splines and a conic", curves));
    // Symmetry, midpoints, collinear lines, angles, an ellipse.
    let mut misc = Sketch::with_origin();
    let axis = misc.add_line(v(0.0, -10.0), v(0.0, 10.0));
    let a = misc.add_line(v(2.0, 0.0), v(5.0, 3.0));
    let b = misc.add_line(v(-2.1, 0.0), v(-5.0, 3.1));
    misc.add_constraint(K::Symmetric(a, b, axis));
    let c = misc.add_line(v(6.0, 0.0), v(9.0, 3.2));
    misc.add_constraint(K::Collinear(a, c));
    misc.add_constraint(K::Angle(a, axis, 0.7));
    let m = misc.add_point(v(3.5, 1.4));
    misc.add_constraint(K::Midpoint(m, a));
    let centre = misc.add_point(v(0.0, 8.0));
    let major = misc.add_point(v(4.0, 8.1));
    let el = misc.add_ellipse_on(centre, major, 2.0);
    misc.add_constraint(K::PointOnCurve(centre, axis));
    misc.add_constraint(K::Radius(el, 2.0));
    let d = misc.add_line(v(8.0, -2.0), v(12.0, -2.2));
    misc.add_constraint(K::Perpendicular(d, axis));
    out.push(("symmetry, angles and an ellipse", misc));
    // An offset chain and a pattern: the modify constraints.
    let mut modified = Sketch::with_origin();
    let rect = modified.add_rectangle(v(0.0, 0.0), v(10.0, 6.0));
    let tol = cad_math::Tolerance::default();
    let mut opts = crate::modify::OffsetOptions::new(1.5);
    opts.chain = true;
    crate::modify::offset(&mut modified, &[rect[0]], &opts, &tol).expect("offset");
    let hole = modified.add_circle(v(3.0, 3.0), 1.0);
    crate::modify::pattern_circular(
        &mut modified,
        &[hole],
        &crate::modify::CircularPattern::new(v(5.0, 3.0), 4, std::f64::consts::TAU),
        &tol,
    )
    .expect("pattern");
    out.push(("an offset chain and a circular pattern", modified));
    out
}

/// A conflicting dimension in a block on the sparse path: the solve says
/// so as the dense one does, with the same violated constraints, and the
/// geometry ends where the dense iteration leaves it.
#[test]
fn sparse_conflicts_are_reported_as_the_dense_path_reports_them() {
    let (mut sk, lines, _) = truss(150);
    // A bar of a triangle longer than the other two together.
    let bar = lines[41];
    let id = sk
        .constraints
        .iter()
        .find(|(_, c)| matches!(c.kind, K::Length(l, _) if l == bar))
        .map(|(id, _)| *id)
        .unwrap();
    if let Some(c) = sk.constraints.get_mut(&id) {
        c.kind = K::Length(bar, 40.0);
    }
    let problems = path_differences("truss with an impossible bar", &sk, SPARSE_MIN_VARS);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    let (_, r) = solve_with(&sk, SPARSE_MIN_VARS);
    assert_ne!(r.status, SolveStatus::Ok, "{r:?}");
    assert!(r.violated.contains(&id), "{r:?}");
    assert!(
        System::build(&sk).blocks().iter().any(System::is_sparse),
        "on the sparse path"
    );
}

/// Near-degenerate geometry on the sparse path: an exactly flat triangle in
/// a truss (its three bars dependent: one redundant equation, one more
/// degree of freedom), and triangles a hair from flat (independent to the
/// dense matrices or dependent to them, depending on how close): the sparse
/// counts are the dense ones in every case.
#[test]
fn near_degenerate_blocks_count_like_the_dense_matrices() {
    let mut problems = Vec::new();
    let (sk, lines, pts) = truss(150);
    let mut solved = sk.clone();
    solve(&mut solved);
    for (name, lift) in [
        ("flat", 0.0),
        ("1e-11 from flat", 1e-11),
        ("1e-9 from flat", 1e-9),
        ("1e-6 from flat", 1e-6),
        ("1e-4 from flat", 1e-4),
        ("1e-3 from flat", 1e-3),
    ] {
        let mut flat = solved.clone();
        let (a, apex, b) = (pts[60], pts[61], pts[62]);
        let (pa, pb) = (flat.point(a).unwrap(), flat.point(b).unwrap());
        let mid = (pa + pb) * 0.5 + (pb - pa).perp().normalize() * lift;
        if let Some(Entity::Point { pos }) = flat.entities.get_mut(&apex) {
            *pos = mid;
        }
        // Every bar at the apex takes its new length: the sketch is solved
        // as it is.
        let at_apex: Vec<EntityId> = lines
            .iter()
            .copied()
            .filter(|l| {
                let (s, e) = flat.endpoints(*l).unwrap();
                s == apex || e == apex
            })
            .collect();
        let at = |q: EntityId| {
            if q == apex {
                mid
            } else {
                solved.point(q).unwrap()
            }
        };
        for (_, c) in flat.constraints.iter_mut() {
            if let K::Length(l, _) = c.kind
                && at_apex.contains(&l)
            {
                let (s, e) = solved.endpoints(l).unwrap();
                c.kind = K::Length(l, at(s).distance(at(e)));
            }
        }
        let (dof, redundant, free) = dense_reference(&flat);
        let mut s = flat.clone();
        let r = solve(&mut s);
        let name = format!("truss with a triangle {name}");
        if (r.dof, r.redundant) != (dof, redundant) {
            problems.push(format!(
                "{name}: dof {} redundant {} (dense {dof} {redundant})",
                r.dof, r.redundant
            ));
        }
        if r.under_constrained != free {
            problems.push(format!("{name}: free entities differ"));
        }
        problems.extend(path_differences(&name, &flat, SPARSE_MIN_VARS));
        // The smallest singular value is about 2e-4 times the lift: up to
        // 1e-6 it is below the rank threshold (about 2e-9 here), from 1e-4
        // above it.
        let want = if lift <= 1e-6 { (1, 1) } else { (0, 0) };
        assert_eq!((r.dof, r.redundant), want, "{name}: {r:?}");
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The sparse QR's rank is checked: where its triangle is nearly singular
/// although its diagonal is not (Kahan's matrix), the dense SVD decides.
#[test]
fn a_nearly_singular_triangle_is_ranked_by_the_svd() {
    let j = super::sparse::tests::kahan(120, 0.25);
    let before = dense_fallbacks();
    let rank = block_rank_of(&j);
    assert!(matches!(rank, BlockRank::Dense(_)), "the SVD decided");
    assert_eq!(dense_fallbacks(), before + 1);
    assert_eq!(rank.rank(), numerical_rank(&j.to_dense()));
    assert!(rank.rank() < 120);
}

/// SLV-01: sketches of 2000 curves coupled into one block (a dimensioned
/// truss, a braced grid, a floor plan) take the sparse path and solve
/// fully constrained in a bounded number of steps without falling back to
/// dense matrices; their counts are the dense ones (checked where the
/// dense reference is affordable, and in
/// `sparse_blocks_count_like_the_dense_matrices`). The timings are
/// `solver_perf_large_constrained_sketches`.
#[test]
fn slv_01_large_coupled_blocks_solve_on_the_sparse_path() {
    let before = dense_fallbacks();
    let (truss2000, _, _) = truss(1000);
    let (grid, _, _) = braced_grid(31);
    let (plan, _) = floor_plan(31);
    for (name, sk) in [
        ("truss of 2001 bars", truss2000),
        ("braced grid of 2045 bars", grid),
        ("floor plan of 1984 walls", plan),
    ] {
        let blocks = System::build(&sk).blocks();
        if name.starts_with("floor plan") {
            // Its equations all peel off (each wall has a coordinate of
            // its own once the corner is a constant): nothing is left
            // to factor.
            assert!(
                blocks
                    .iter()
                    .any(|b| b.peeled.len() > 1000 && b.vars.is_empty()),
                "{name}: peels completely"
            );
        } else {
            assert!(
                blocks.iter().any(System::is_sparse),
                "{name}: a block on the sparse path"
            );
        }
        let mut s = sk.clone();
        let r = solve(&mut s);
        assert_eq!(r.status, SolveStatus::Ok, "{name}: {r:?}");
        assert_eq!((r.dof, r.redundant), (0, 0), "{name}: {r:?}");
        assert!(r.iterations <= 20, "{name}: {} iterations", r.iterations);
        assert!(r.under_constrained.is_empty(), "{name}");
    }
    assert_eq!(dense_fallbacks(), before, "nothing went dense");
    let (sk, _, _) = truss(300);
    let mut s = sk.clone();
    let r = solve(&mut s);
    let (dof, redundant, free) = dense_reference(&s);
    assert_eq!(
        (r.dof, r.redundant, r.under_constrained),
        (dof, redundant, free)
    );
}

/// SLV-02: dragging a point of such a sketch: each pointer move is one
/// solve on the sparse path that follows the cursor (the timings are
/// `solver_perf_large_constrained_sketches`).
#[test]
fn slv_02_a_drag_through_a_large_block_follows_on_the_sparse_path() {
    let before = dense_fallbacks();
    let (sk, _, pts) = truss(400);
    let mut free = sk.clone();
    let fix = free
        .constraints
        .iter()
        .find(|(_, c)| matches!(c.kind, K::Fix(_)))
        .map(|(id, _)| *id)
        .unwrap();
    free.remove_constraint(fix);
    solve(&mut free);
    let p = pts[200];
    let from = free.point(p).unwrap();
    for k in 1..=5 {
        let to = from + Vec2::new(0.4, 0.2) * k as f64;
        let was = free.point(p).unwrap();
        let r = solve_with_drag(&mut free, p, to);
        assert_eq!(r.status, SolveStatus::Ok, "move {k}: {r:?}");
        assert_eq!(r.dof, 2, "move {k}");
        assert!(r.iterations <= 30, "move {k}: {} iterations", r.iterations);
        // The truss is rigid: it slides along by the smallest change (the
        // minimum-norm step spreads the pull over every point), towards
        // the cursor, and every bar keeps its length.
        let now = free.point(p).unwrap();
        assert!(
            (now - was).dot(to - was) > 0.0,
            "move {k}: towards the cursor"
        );
        for (_, c) in &free.constraints {
            if let K::Length(l, len) = c.kind {
                let (a, b) = free.endpoints(l).unwrap();
                let d = free.point(a).unwrap().distance(free.point(b).unwrap());
                assert!(
                    (d - len).abs() < 1e-8,
                    "move {k}: a bar {d} long, not {len}"
                );
            }
        }
    }
    assert_eq!(dense_fallbacks(), before, "nothing went dense");
}

/// SLV-03: outlines dimensioned from the origin are independent blocks
/// (the origin is a constant), none large enough for the sparse path.
#[test]
fn slv_03_outlines_dimensioned_from_the_origin_stay_separate_blocks() {
    let n = 60;
    let mut sk = Sketch::with_origin();
    for k in 0..n {
        let a = Vec2::new((k % 10) as f64 * 20.0, (k / 10) as f64 * 15.0);
        // (A rectangle comes with its horizontal and vertical sides.)
        let r = sk.add_rectangle(a, a + Vec2::new(12.0, 8.0));
        sk.add_constraint(K::Length(r[0], 12.0));
        sk.add_constraint(K::Length(r[1], 8.0));
        let corner = sk.endpoints(r[0]).unwrap().0;
        sk.add_constraint(K::HorizontalDistance(Sketch::ORIGIN, corner, a.x));
        sk.add_constraint(K::VerticalDistance(Sketch::ORIGIN, corner, a.y));
    }
    let blocks = System::build(&sk).blocks();
    let outlines = blocks
        .iter()
        .filter(|b| !b.pins && !b.eqs.is_empty())
        .count();
    assert!(outlines >= n, "{outlines} blocks for {n} outlines");
    assert!(!blocks.iter().any(System::is_sparse), "no block is large");
    assert!(
        blocks.iter().all(|b| b.vars.len() <= 32),
        "each outline alone"
    );
    let mut s = sk.clone();
    let r = solve(&mut s);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    assert_eq!((r.dof, r.redundant), (0, 0), "{r:?}");
    assert_eq!(degrees_of_freedom(&sk), 0);
}

/// SLV-04 (at a size a test can afford; the 500 and 2000 line figures are
/// `solver_perf_large_constrained_sketches`): an imported drawing after
/// AutoConstrain and Auto Dimension is fully constrained, nothing
/// redundant, and a point of it drags.
#[test]
fn slv_04_an_import_after_autoconstrain_and_auto_dimension_drags() {
    let mut sk = imported(12, 8);
    let ac = crate::auto::auto_constrain(&mut sk, &Default::default()).expect("autoconstrain");
    assert!(!ac.added.is_empty());
    let ad = crate::auto::auto_dimension(&mut sk, &Default::default()).expect("autodim");
    assert_eq!(ad.dof_after, 0, "{ad:?}");
    let mut s = sk.clone();
    let r = solve(&mut s);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    assert_eq!((r.dof, r.redundant), (0, 0), "{r:?}");
    // Fully constrained: the drag cannot move it, and nothing breaks.
    let line = s.curves().next().unwrap();
    let p = s.endpoints(line).unwrap().0;
    let at = s.point(p).unwrap();
    let r = solve_with_drag(&mut s, p, at + Vec2::new(0.5, 0.5));
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    assert!(s.point(p).unwrap().distance(at) < 1e-6);
}

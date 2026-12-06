use super::*;

fn v(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

fn close(a: Point2, b: Point2) -> bool {
    a.distance(b) < 1e-9 * (1.0 + a.length().max(b.length()))
}

/// Every transform below, applied to `seg`, gives a segment whose points
/// are the transformed points of `seg` at the same fractions.
fn check_exact(seg: &Seg) {
    let xfs = [
        Affine2::IDENTITY,
        Affine2::scale(2.0, 0.5),
        Affine2::scale(-1.5, 1.5),
        Affine2::rotate(0.7).then_after(&Affine2::scale(3.0, 1.0)),
        Affine2::skew(0.4, 0.0),
        Affine2::skew(-0.3, 0.2).then_after(&Affine2::rotate(1.1)),
        Affine2::new(0.0, 1.0, 1.0, 0.0, 5.0, -2.0),
        Affine2::translate(v(10.0, -4.0)).then_after(&Affine2::scale(1.0, -1.0)),
    ];
    for xf in xfs {
        let t = seg.transformed(&xf);
        for i in 0..=16 {
            let u = i as f64 / 16.0;
            let want = xf.apply(seg.at(u));
            let got = t.at(u);
            assert!(
                close(want, got),
                "{seg:?} under {xf:?} at {u}: {got:?} vs {want:?}"
            );
        }
    }
}

#[test]
fn transforms_are_exact_for_every_segment_kind() {
    check_exact(&Seg::Line {
        a: v(1.0, 2.0),
        b: v(-3.0, 4.0),
    });
    check_exact(&Seg::circle(v(2.0, 1.0), 3.0));
    check_exact(&Seg::circular_arc(v(0.0, 0.0), 2.0, 0.3, 2.0));
    check_exact(&Seg::circular_arc(v(0.0, 0.0), 2.0, 0.3, -4.0));
    check_exact(&Seg::Arc {
        c: v(1.0, -1.0),
        rx: 4.0,
        ry: 1.5,
        rot: 0.6,
        t0: -0.4,
        sweep: 3.5,
    });
    check_exact(&Seg::Quad([v(0.0, 0.0), v(2.0, 3.0), v(4.0, 0.0)]));
    check_exact(&Seg::Cubic([
        v(0.0, 0.0),
        v(1.0, 3.0),
        v(3.0, -2.0),
        v(4.0, 1.0),
    ]));
    // A rational quadratic: a quarter circle.
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let quarter = Seg::Nurbs {
        degree: 2,
        knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        ctrl: vec![v(1.0, 0.0), v(1.0, 1.0), v(0.0, 1.0)],
        weights: vec![1.0, w, 1.0],
    };
    for i in 0..=8 {
        let p = quarter.at(i as f64 / 8.0);
        assert!((p.length() - 1.0).abs() < 1e-12, "{p:?}");
    }
    check_exact(&quarter);
}

#[test]
fn a_stretched_circle_is_an_ellipse_and_a_similarity_keeps_it_round() {
    let c = Seg::circle(v(0.0, 0.0), 2.0);
    match c.transformed(&Affine2::scale(3.0, 1.0)) {
        Seg::Arc { rx, ry, .. } => {
            let (a, b) = (rx.max(ry), rx.min(ry));
            assert!((a - 6.0).abs() < 1e-12 && (b - 2.0).abs() < 1e-12);
        }
        other => panic!("{other:?}"),
    }
    let sim = Affine2::rotate(0.4).then_after(&Affine2::scale(-2.0, 2.0));
    assert!(sim.is_similarity(1e-12));
    assert!(!Affine2::skew(0.1, 0.0).is_similarity(1e-12));
    match c.transformed(&sim) {
        Seg::Arc { rx, ry, sweep, .. } => {
            assert!((rx - 4.0).abs() < 1e-12 && (ry - 4.0).abs() < 1e-12);
            // A full circle stays full, whatever its direction.
            assert!((sweep.abs() - TAU).abs() < 1e-12);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn affine_algebra() {
    let a = Affine2::rotate(0.3).then_after(&Affine2::translate(v(1.0, 2.0)));
    let b = Affine2::skew(0.2, -0.1);
    let ab = a.then_after(&b);
    let p = v(3.0, -7.0);
    assert!(close(ab.apply(p), a.apply(b.apply(p))));
    let inv = ab.inverse().unwrap();
    assert!(close(inv.apply(ab.apply(p)), p));
    assert!(Affine2::scale(0.0, 1.0).inverse().is_none());
    assert!(Affine2::scale(1.0, -1.0).det() < 0.0);
}

#[test]
fn reversed_runs_the_other_way_and_bounds_hold_the_curve() {
    let segs = [
        Seg::Arc {
            c: v(0.0, 0.0),
            rx: 3.0,
            ry: 1.0,
            rot: 0.5,
            t0: 0.2,
            sweep: 4.0,
        },
        Seg::Cubic([v(0.0, 0.0), v(1.0, 3.0), v(3.0, -2.0), v(4.0, 1.0)]),
        Seg::Nurbs {
            degree: 3,
            knots: vec![0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0],
            ctrl: vec![
                v(0.0, 0.0),
                v(1.0, 2.0),
                v(2.0, -1.0),
                v(3.0, 3.0),
                v(4.0, 0.0),
            ],
            weights: vec![],
        },
    ];
    for s in segs {
        let r = s.reversed();
        assert!(close(r.start(), s.end()) && close(r.end(), s.start()));
        assert!(close(r.at(0.3), s.at(0.7)));
        let (lo, hi) = s.bounds();
        for p in s.flatten(1e-4, 10_000) {
            assert!(
                p.x >= lo.x - 1e-9
                    && p.y >= lo.y - 1e-9
                    && p.x <= hi.x + 1e-9
                    && p.y <= hi.y + 1e-9,
                "{p:?} outside {lo:?} {hi:?}"
            );
        }
        // The flattening is within its tolerance of the curve.
        let pts = s.flatten(1e-3, 10_000);
        for w in pts.windows(2) {
            let mid = (w[0] + w[1]) * 0.5;
            let near = (0..=40_000)
                .map(|i| s.at(i as f64 / 40_000.0).distance(mid))
                .fold(f64::INFINITY, f64::min);
            assert!(near < 2e-3, "{near}");
        }
    }
}

#[test]
fn notes_count_repeats_and_layers_are_unique() {
    let mut d = Drawing::default();
    d.note("skipped a TEXT entity", "TEXT 1A");
    d.note("skipped a TEXT entity", "TEXT 1B");
    assert_eq!(d.notes.len(), 1);
    assert_eq!(d.notes[0].count, 2);
    assert_eq!(d.layer("0"), 0);
    assert_eq!(d.layer("Cut"), 1);
    assert_eq!(d.layer("0"), 0);
}

use super::*;
use crate::drawing::heal::{HealOptions, heal};
use crate::drawing::{Contour, Drawing, Shape};
use cad_sketch::{SolveStatus, solve};

fn v(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

fn drawing(contours: Vec<Contour>) -> Drawing {
    let mut d = Drawing::default();
    d.layer("0");
    d.shapes.push(Shape {
        contours,
        ..Default::default()
    });
    d
}

fn open(segs: Vec<Seg>) -> Contour {
    Contour {
        segs,
        closed: false,
    }
}

/// Points along sketch curve `id`.
fn samples(sk: &Sketch, id: EntityId) -> Vec<Point2> {
    let g = sk.curve(id).expect("a curve");
    (0..=40)
        .map(|i| {
            let t = g.interval.t0 + (g.interval.t1 - g.interval.t0) * i as f64 / 40.0;
            g.curve.eval(t)
        })
        .collect()
}

/// Distance from `p` to the segment (dense sampling).
fn dist_to(seg: &Seg, p: Point2) -> f64 {
    (0..=20_000)
        .map(|i| seg.at(i as f64 / 20_000.0).distance(p))
        .fold(f64::INFINITY, f64::min)
}

fn convert(d: &Drawing) -> (Sketch, Inserted) {
    let h = heal(d, &HealOptions::default());
    let mut sk = Sketch::new();
    let ins = add_to_sketch(&mut sk, &h, &ToSketchOptions::default());
    (sk, ins)
}

/// The sketch solves without moving anything (the imported geometry is
/// consistent: arcs equidistant, nothing to pull).
fn solves_still(sk: &Sketch) {
    let mut moved = sk.clone();
    let r = solve(&mut moved);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    for (id, p) in sk.points() {
        let q = moved.point(id).unwrap();
        assert!(p.distance(q) < 1e-7, "{id:?} moved {p:?} -> {q:?}");
    }
}

#[test]
fn a_closed_outline_shares_its_corners_without_constraints() {
    let pts = [v(0.0, 0.0), v(10.0, 0.0), v(10.0, 5.0), v(0.0, 5.0)];
    let segs = (0..4)
        .map(|i| Seg::Line {
            a: pts[i],
            b: pts[(i + 1) % 4],
        })
        .collect();
    let (sk, ins) = convert(&drawing(vec![Contour { segs, closed: true }]));
    assert_eq!(ins.counts.lines, 4);
    assert_eq!(sk.points().count(), 4, "one point per corner");
    assert!(sk.constraints.is_empty());
    let profiles = cad_sketch::extract_profiles(&sk, &cad_math::Tolerance::default());
    assert_eq!(profiles.len(), 1);
    assert!((profiles[0].area - 50.0).abs() < 1e-9);
    solves_still(&sk);
}

#[test]
fn every_kind_of_segment_is_made_exactly() {
    let ell = Seg::Arc {
        c: v(1.0, -1.0),
        rx: 4.0,
        ry: 1.5,
        rot: 0.6,
        t0: -0.4,
        sweep: 3.5,
    };
    let cw_arc = Seg::circular_arc(v(20.0, 0.0), 2.0, 1.0, -2.5);
    let quad = Seg::Quad([v(30.0, 0.0), v(32.0, 3.0), v(34.0, 0.0)]);
    let cubic = Seg::Cubic([v(40.0, 0.0), v(41.0, 3.0), v(43.0, -2.0), v(44.0, 1.0)]);
    let nurbs = Seg::Nurbs {
        degree: 3,
        knots: vec![0.0, 0.0, 0.0, 0.0, 0.3, 1.0, 1.0, 1.0, 1.0],
        ctrl: vec![
            v(50.0, 0.0),
            v(51.0, 2.0),
            v(52.0, -1.0),
            v(53.0, 3.0),
            v(54.0, 0.0),
        ],
        weights: vec![],
    };
    let segs = [
        ell.clone(),
        cw_arc.clone(),
        quad.clone(),
        cubic.clone(),
        nurbs.clone(),
    ];
    let (sk, ins) = convert(&drawing(
        segs.iter().map(|s| open(vec![s.clone()])).collect(),
    ));
    assert_eq!(ins.counts.conics, 3, "3.5 rad in quarter turns");
    assert_eq!(ins.counts.arcs, 1);
    assert_eq!(ins.counts.splines, 3);
    assert!(ins.notes.is_empty());
    // Each sketch curve lies on its source.
    let mut curves = ins.curves.iter();
    for (k, seg) in segs.iter().enumerate() {
        let n = if k == 0 { 3 } else { 1 };
        for _ in 0..n {
            let id = *curves.next().unwrap();
            for p in samples(&sk, id) {
                let d = dist_to(seg, p);
                assert!(d < 2e-3, "segment {k}: {p:?} is {d} off");
            }
        }
    }
    // The conics are exactly on the ellipse (its implicit equation).
    let Seg::Arc { c, rx, ry, rot, .. } = ell else {
        unreachable!()
    };
    for id in &ins.curves[..3] {
        for p in samples(&sk, *id) {
            let q = Vec2::from_angle(-rot).rotate(p - c);
            let f = (q.x / rx).powi(2) + (q.y / ry).powi(2);
            assert!((f - 1.0).abs() < 1e-9, "{f}");
        }
    }
    // The clockwise arc runs between the right points.
    let cw = ins.curves[3];
    let g = samples(&sk, cw);
    let ends = [cw_arc.start(), cw_arc.end()];
    assert!(ends.iter().any(|e| e.distance(g[0]) < 1e-9));
    assert!(ends.iter().any(|e| e.distance(*g.last().unwrap()) < 1e-9));
    assert!(g[20].distance(cw_arc.at(0.5)) < 1e-9);
    solves_still(&sk);
}

#[test]
fn full_circles_and_ellipses_and_rational_splines() {
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let quarter = Seg::Nurbs {
        degree: 2,
        knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        ctrl: vec![v(1.0, 0.0), v(1.0, 1.0), v(0.0, 1.0)],
        weights: vec![1.0, w, 1.0],
    };
    let (sk, ins) = convert(&drawing(vec![
        Contour {
            segs: vec![Seg::circle(v(0.0, 0.0), 3.0)],
            closed: true,
        },
        Contour {
            segs: vec![Seg::Arc {
                c: v(10.0, 0.0),
                rx: 3.0,
                ry: 1.0,
                rot: 0.3,
                t0: 0.0,
                sweep: std::f64::consts::TAU,
            }],
            closed: true,
        },
        open(vec![quarter.clone()]),
    ]));
    assert_eq!(ins.counts.circles, 1);
    assert_eq!(ins.counts.ellipses, 1);
    assert_eq!(ins.counts.splines, 1);
    assert_eq!(ins.notes.len(), 1, "the rational spline is approximated");
    for p in samples(&sk, ins.curves[2]) {
        assert!((p.length() - 1.0).abs() < 1e-3, "{p:?}");
    }
    let profiles = cad_sketch::extract_profiles(&sk, &cad_math::Tolerance::default());
    assert_eq!(profiles.len(), 2);
}

#[test]
fn construction_option() {
    let (mut sk, _) = (Sketch::new(), ());
    let h = heal(
        &drawing(vec![open(vec![Seg::Line {
            a: v(0.0, 0.0),
            b: v(1.0, 0.0),
        }])]),
        &HealOptions::default(),
    );
    let ins = add_to_sketch(
        &mut sk,
        &h,
        &ToSketchOptions {
            construction: true,
            ..Default::default()
        },
    );
    assert!(sk.is_construction(ins.curves[0]));
}

/// A drawing of the size of the worst-case trace: 539 closed contours of
/// 20 mixed segments (lines, elliptical arcs, Béziers), in a grid.
pub(crate) fn big_drawing() -> Drawing {
    let mut contours = Vec::new();
    for k in 0..539 {
        let c = v((k % 25) as f64 * 12.0, (k / 25) as f64 * 12.0);
        let n = 20;
        let pt = |i: usize| {
            let a = i as f64 / n as f64 * std::f64::consts::TAU;
            c + Vec2::from_angle(a) * (4.0 + 0.5 * ((i % 3) as f64))
        };
        let segs = (0..n)
            .map(|i| {
                let (a, b) = (pt(i), pt((i + 1) % n));
                match i % 4 {
                    0 => Seg::Line { a, b },
                    1 => Seg::Quad([a, (a + b) * 0.5 + (a + b - c * 2.0) * 0.05, b]),
                    2 => Seg::Cubic([a, a + (b - a) * 0.3, a + (b - a) * 0.7, b]),
                    _ => {
                        // A shallow elliptical arc from a to b.
                        let m = (a + b) * 0.5;
                        let rx = a.distance(b) * 0.5;
                        let rot = (b - a).to_angle();
                        Seg::Arc {
                            c: m,
                            rx,
                            ry: rx * 0.3,
                            rot,
                            t0: std::f64::consts::PI,
                            sweep: -std::f64::consts::PI,
                        }
                    }
                }
            })
            .collect();
        contours.push(Contour { segs, closed: true });
    }
    drawing(contours)
}

#[test]
#[ignore = "timing; run with --ignored --nocapture"]
fn timing_of_a_big_drawing() {
    use std::time::Instant;
    let d = big_drawing();
    let t = Instant::now();
    let h = heal(&d, &HealOptions::default());
    let heal_t = t.elapsed();
    let mut sk = Sketch::new();
    let t = Instant::now();
    let ins = add_to_sketch(&mut sk, &h, &ToSketchOptions::default());
    let conv_t = t.elapsed();
    let t = Instant::now();
    let r = solve(&mut sk);
    let solve_t = t.elapsed();
    let t = Instant::now();
    let profiles = cad_sketch::extract_profiles(&sk, &cad_math::Tolerance::default());
    let prof_t = t.elapsed();
    eprintln!(
        "{} segments, {} curves, {} entities: heal {heal_t:?}, convert {conv_t:?}, solve {solve_t:?} ({:?}), profiles {prof_t:?} ({})",
        d.segment_count(),
        ins.curves.len(),
        sk.entities.len(),
        r.status,
        profiles.len()
    );
}

#[test]
#[ignore = "needs the user's worst-case SVG; run with --ignored --nocapture"]
fn worst_case_svg_end_to_end() {
    use crate::drawing::place::{Anchor, Placement};
    use crate::drawing::{Progress, SvgOptions, read_svg_bytes};
    use std::time::Instant;
    let path = r"C:\Users\jnlx16\Downloads\Pasted-20261009-142442.svg";
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("{path} not found; skipped");
        return;
    };
    let t = Instant::now();
    let d = read_svg_bytes(&bytes, &SvgOptions::default(), Progress::NONE).unwrap();
    let read_t = t.elapsed();
    let place = Placement {
        mm_per_unit: d.units.mm_per_unit,
        anchor: Anchor::Center,
        ..Default::default()
    };
    let t = Instant::now();
    let placed = d.transformed(&place.transform(&d).unwrap());
    let h = heal(&placed, &HealOptions::default());
    let heal_t = t.elapsed();
    let mut sk = Sketch::new();
    let t = Instant::now();
    let ins = add_to_sketch(&mut sk, &h, &ToSketchOptions::default());
    let conv_t = t.elapsed();
    let t = Instant::now();
    let r = solve(&mut sk);
    let solve_t = t.elapsed();
    let t = Instant::now();
    let profiles = cad_sketch::extract_profiles(&sk, &cad_math::Tolerance::default());
    let prof_t = t.elapsed();
    eprintln!(
        "read {read_t:?}; heal {heal_t:?}; convert {conv_t:?} ({:?}); solve {solve_t:?} ({:?}, dof {}); profiles {prof_t:?} ({})",
        ins.counts,
        r.status,
        r.dof,
        profiles.len()
    );
    eprintln!("{:?}", h.stats);
    eprintln!("notes {:?}", d.notes);
}

use super::path::{arc_seg, parse_path};
use super::*;
use crate::drawing::FillRule;
use std::f64::consts::{FRAC_PI_2, PI};

fn p(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

fn near(a: Point2, b: Point2) -> bool {
    a.distance(b) < 1e-9 * (1.0 + a.length().max(b.length()))
}

#[track_caller]
fn assert_near(a: Point2, b: Point2) {
    assert!(near(a, b), "{a:?} != {b:?}");
}

fn read(s: &str) -> Drawing {
    read_svg_str(s, &SvgOptions::default(), Progress::NONE).expect("reads")
}

fn read_with(s: &str, opts: &SvgOptions) -> Drawing {
    read_svg_str(s, opts, Progress::NONE).expect("reads")
}

/// A 100 × 100 document: drawing y = 100 − SVG y.
fn doc(body: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="100mm" height="100mm" viewBox="0 0 100 100">{body}</svg>"#
    )
}

fn up(x: f64, y: f64) -> Point2 {
    p(x, 100.0 - y)
}

fn has_note(d: &Drawing, needle: &str) -> bool {
    d.notes.iter().any(|n| n.message.contains(needle))
}

fn note_count(d: &Drawing, needle: &str) -> usize {
    d.notes
        .iter()
        .filter(|n| n.message.contains(needle))
        .map(|n| n.count)
        .sum()
}

/// Every segment follows the previous one, and a closed contour ends where
/// it starts.
#[track_caller]
fn assert_chained(c: &Contour) {
    for w in c.segs.windows(2) {
        assert!(
            w[0].end().distance(w[1].start()) < 1e-9,
            "gap between {:?} and {:?}",
            w[0],
            w[1]
        );
    }
    if c.closed {
        let (a, b) = (c.segs.last().unwrap().end(), c.segs[0].start());
        assert!(a.distance(b) < 1e-9, "not closed: {a:?} vs {b:?}");
    }
}

/// Compares two segments by sampling.
#[track_caller]
fn assert_same_seg(a: &Seg, b: &Seg) {
    assert_eq!(
        std::mem::discriminant(a),
        std::mem::discriminant(b),
        "{a:?} vs {b:?}"
    );
    for i in 0..=8 {
        let u = i as f64 / 8.0;
        assert!(near(a.at(u), b.at(u)), "{a:?} vs {b:?} at {u}");
    }
}

// ---------------------------------------------------------------------
// Path data
// ---------------------------------------------------------------------

#[test]
fn every_command_absolute_matches_hand_computed_geometry() {
    let d = parse_path(
        "M10 20 L30 20 H50 V40 C60 40 70 50 70 60 S80 80 90 80 Q100 80 100 90 T100 110 \
         A10 10 0 0 1 110 120 Z",
    );
    assert!(d.error.is_none(), "{:?}", d.error);
    assert_eq!(d.contours.len(), 1);
    let c = &d.contours[0];
    assert!(c.closed);
    assert_chained(c);
    let s = &c.segs;
    assert_eq!(s.len(), 9, "{s:#?}");
    assert_eq!(
        s[0],
        Seg::Line {
            a: p(10.0, 20.0),
            b: p(30.0, 20.0)
        }
    );
    assert_eq!(
        s[1],
        Seg::Line {
            a: p(30.0, 20.0),
            b: p(50.0, 20.0)
        }
    );
    assert_eq!(
        s[2],
        Seg::Line {
            a: p(50.0, 20.0),
            b: p(50.0, 40.0)
        }
    );
    assert_eq!(
        s[3],
        Seg::Cubic([p(50.0, 40.0), p(60.0, 40.0), p(70.0, 50.0), p(70.0, 60.0)])
    );
    // S reflects the previous second control point about the current point.
    assert_eq!(
        s[4],
        Seg::Cubic([p(70.0, 60.0), p(70.0, 70.0), p(80.0, 80.0), p(90.0, 80.0)])
    );
    assert_eq!(
        s[5],
        Seg::Quad([p(90.0, 80.0), p(100.0, 80.0), p(100.0, 90.0)])
    );
    // T reflects the previous quadratic control point.
    assert_eq!(
        s[6],
        Seg::Quad([p(100.0, 90.0), p(100.0, 100.0), p(100.0, 110.0)])
    );
    // A quarter circle of radius 10 centred at (100, 120), clockwise on
    // screen (sweep flag 1 = increasing angle in y-down coordinates).
    match &s[7] {
        Seg::Arc {
            c, rx, ry, sweep, ..
        } => {
            assert_near(*c, p(100.0, 120.0));
            assert!((rx - 10.0).abs() < 1e-12 && (ry - 10.0).abs() < 1e-12);
            assert!((sweep - FRAC_PI_2).abs() < 1e-12, "sweep {sweep}");
        }
        other => panic!("{other:?}"),
    }
    assert_near(s[7].start(), p(100.0, 110.0));
    assert_near(s[7].end(), p(110.0, 120.0));
    // Z closes with a line back to the start.
    assert_eq!(
        s[8],
        Seg::Line {
            a: p(110.0, 120.0),
            b: p(10.0, 20.0)
        }
    );
}

#[test]
fn relative_commands_give_the_same_geometry() {
    let abs = parse_path(
        "M10 20 L30 20 H50 V40 C60 40 70 50 70 60 S80 80 90 80 Q100 80 100 90 T100 110 \
         A10 10 0 0 1 110 120 Z",
    );
    let rel = parse_path(
        "m10 20 l20 0 h20 v20 c10 0 20 10 20 20 s10 20 20 20 q10 0 10 10 t0 20 \
         a10 10 0 0 1 10 10 z",
    );
    assert!(rel.error.is_none(), "{:?}", rel.error);
    assert_eq!(abs.contours.len(), rel.contours.len());
    let (a, r) = (&abs.contours[0], &rel.contours[0]);
    assert_eq!(a.segs.len(), r.segs.len());
    assert_eq!(a.closed, r.closed);
    for (x, y) in a.segs.iter().zip(&r.segs) {
        assert_same_seg(x, y);
    }
}

#[test]
fn implicit_repeats_and_moveto_lineto() {
    // After M, extra pairs are L; after m, l.
    let d = parse_path("M0 0 10 0 10 10");
    assert_eq!(d.contours[0].segs.len(), 2);
    assert_eq!(
        d.contours[0].segs[1],
        Seg::Line {
            a: p(10.0, 0.0),
            b: p(10.0, 10.0)
        }
    );
    let d = parse_path("m5 5 10 0 0 10");
    assert_eq!(
        d.contours[0].segs[1],
        Seg::Line {
            a: p(15.0, 5.0),
            b: p(15.0, 15.0)
        }
    );
    // Repeated curve commands.
    let d = parse_path("M0 0C1 1 2 1 3 0 4 -1 5 -1 6 0");
    assert_eq!(d.contours[0].segs.len(), 2);
    assert_eq!(d.contours[0].segs[1].end(), p(6.0, 0.0));
    let d = parse_path("M0 0h1 1 1v1 1");
    assert_eq!(d.contours[0].segs.len(), 5);
    assert_eq!(d.contours[0].segs[4].end(), p(3.0, 2.0));
    // A relative moveto after a closed sub-path is relative to its start.
    let d = parse_path("M10 10 h5 v5 z m1 1 h1 v1 z");
    assert_eq!(d.contours.len(), 2);
    assert_eq!(d.contours[1].segs[0].start(), p(11.0, 11.0));
}

#[test]
fn compact_number_syntax() {
    let d = parse_path("M1.5.5L-.5e-3-1e2l1e2.25");
    assert!(d.error.is_none(), "{:?}", d.error);
    let s = &d.contours[0].segs;
    assert_eq!(
        s[0],
        Seg::Line {
            a: p(1.5, 0.5),
            b: p(-0.0005, -100.0)
        }
    );
    assert_eq!(s[1].end(), p(-0.0005 + 100.0, -99.75));
    let d = parse_path("M0,0L+1,+2,3,4");
    assert_eq!(d.contours[0].segs.len(), 2);
    let d = parse_path("  M 0 , 0\n\tL\r\n1 ,2  ");
    assert!(d.error.is_none());
    assert_eq!(d.contours[0].segs.len(), 1);
}

#[test]
fn arc_flags_without_separators() {
    let d = parse_path("M0 0a1 1 0 001 1");
    assert!(d.error.is_none(), "{:?}", d.error);
    let s = &d.contours[0].segs[0];
    assert!(matches!(s, Seg::Arc { .. }));
    assert_near(s.end(), p(1.0, 1.0));
    let d = parse_path("M0 0a1,1,0,1,1,2,0");
    assert_near(d.contours[0].segs[0].end(), p(2.0, 0.0));
    let d = parse_path("M0 0a1 1 0 112 0");
    assert_near(d.contours[0].segs[0].end(), p(2.0, 0.0));
    // A flag must be 0 or 1.
    let d = parse_path("M0 0a1 1 0 2 1 2 0");
    assert!(d.error.is_some());
}

#[test]
fn semicircle_has_the_right_centre_and_direction() {
    let s = arc_seg(p(0.0, 0.0), 1.0, 1.0, 0.0, false, true, p(2.0, 0.0)).unwrap();
    let Seg::Arc { c, sweep, .. } = s else {
        panic!("{s:?}")
    };
    assert_near(c, p(1.0, 0.0));
    assert!((sweep.abs() - PI).abs() < 1e-12);
    assert_near(s.start(), p(0.0, 0.0));
    assert_near(s.end(), p(2.0, 0.0));
    // Sweep flag 1 goes through y = −1 (the top of the screen).
    assert_near(s.at(0.5), p(1.0, -1.0));
    let s = arc_seg(p(0.0, 0.0), 1.0, 1.0, 0.0, false, false, p(2.0, 0.0)).unwrap();
    assert_near(s.at(0.5), p(1.0, 1.0));
}

#[test]
fn arc_radii_too_small_are_scaled_up() {
    let s = arc_seg(p(0.0, 0.0), 0.5, 0.5, 0.0, false, true, p(4.0, 0.0)).unwrap();
    let Seg::Arc { c, rx, ry, .. } = s else {
        panic!()
    };
    assert!((rx - 2.0).abs() < 1e-12 && (ry - 2.0).abs() < 1e-12);
    assert_near(c, p(2.0, 0.0));
    assert_near(s.end(), p(4.0, 0.0));
    // Elliptical, rotated, too small: scaled keeping the ratio.
    let s = arc_seg(p(0.0, 0.0), 0.2, 0.1, 30.0, true, false, p(3.0, 1.0)).unwrap();
    let Seg::Arc { rx, ry, .. } = s else { panic!() };
    assert!((rx / ry - 2.0).abs() < 1e-9);
    assert_near(s.start(), p(0.0, 0.0));
    assert_near(s.end(), p(3.0, 1.0));
}

#[test]
fn large_and_sweep_flags_pick_the_four_arcs() {
    let (a, b) = (p(0.0, 0.0), p(6.0, 0.0));
    let mut centres = Vec::new();
    for large in [false, true] {
        for sweep in [false, true] {
            let s = arc_seg(a, 5.0, 5.0, 0.0, large, sweep, b).unwrap();
            let Seg::Arc {
                c, sweep: dt, rx, ..
            } = s
            else {
                panic!()
            };
            assert!((rx - 5.0).abs() < 1e-12);
            assert_near(s.start(), a);
            assert_near(s.end(), b);
            assert_eq!(dt.abs() > PI, large, "large {large} sweep {sweep}: {dt}");
            assert_eq!(dt > 0.0, sweep);
            centres.push(c);
        }
    }
    // Two centres, (3, ±4), each used twice.
    for c in &centres {
        assert!(near(*c, p(3.0, 4.0)) || near(*c, p(3.0, -4.0)), "{c:?}");
    }
    assert!(near(centres[0], centres[3]) && near(centres[1], centres[2]));
}

#[test]
fn rotated_ellipse_arcs_recover_the_ellipse() {
    let (c, rx, ry, phi) = (p(1.0, 2.0), 4.0, 2.0, 30f64.to_radians());
    let on = |t: f64| c + Vec2::from_angle(phi).rotate(Vec2::new(rx * t.cos(), ry * t.sin()));
    let (t1, t2) = (0.3, 2.0);
    for large in [false, true] {
        for sweep in [false, true] {
            let s = arc_seg(on(t1), rx, ry, 30.0, large, sweep, on(t2)).unwrap();
            let Seg::Arc {
                rx: srx,
                ry: sry,
                rot,
                ..
            } = s
            else {
                panic!()
            };
            assert!((srx - rx).abs() < 1e-9 && (sry - ry).abs() < 1e-9);
            assert!((rot - phi).abs() < 1e-12);
            assert_near(s.start(), on(t1));
            assert_near(s.end(), on(t2));
            if !large && sweep {
                // The arc of the original ellipse from t1 to t2.
                let Seg::Arc {
                    c: sc,
                    t0,
                    sweep: dt,
                    ..
                } = s
                else {
                    panic!()
                };
                assert_near(sc, c);
                assert!((t0 - t1).abs() < 1e-9 && (dt - (t2 - t1)).abs() < 1e-9);
                assert_near(s.at(0.5), on((t1 + t2) / 2.0));
            }
        }
    }
}

#[test]
fn random_arcs_end_where_the_data_says() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    for _ in 0..2000 {
        let a = p(rnd() * 100.0, rnd() * 100.0);
        let b = p(rnd() * 100.0, rnd() * 100.0);
        let scale = [0.01, 1.0, 100.0][(rnd() * 3.0) as usize % 3];
        let (rx, ry) = (rnd() * scale + 1e-3, rnd() * scale + 1e-3);
        let phi = rnd() * 720.0 - 360.0;
        let s = arc_seg(a, rx, ry, phi, rnd() < 0.5, rnd() < 0.5, b).unwrap();
        assert!(s.start().distance(a) < 1e-9, "{s:?} from {a:?}");
        assert!(s.end().distance(b) < 1e-9, "{s:?} to {b:?}");
    }
}

#[test]
fn degenerate_arcs() {
    // Zero radius: a straight line.
    let s = arc_seg(p(0.0, 0.0), 0.0, 3.0, 0.0, false, true, p(2.0, 1.0)).unwrap();
    assert_eq!(
        s,
        Seg::Line {
            a: p(0.0, 0.0),
            b: p(2.0, 1.0)
        }
    );
    // Same endpoints: nothing.
    assert!(arc_seg(p(1.0, 1.0), 2.0, 2.0, 0.0, true, true, p(1.0, 1.0)).is_none());
    let d = parse_path("M1 1 A2 2 0 1 1 1 1 L2 2");
    assert_eq!(d.contours[0].segs.len(), 1);
    // Negative radii use their absolute values.
    let s = arc_seg(p(0.0, 0.0), -1.0, -1.0, 0.0, false, true, p(2.0, 0.0)).unwrap();
    assert!(matches!(s, Seg::Arc { rx, .. } if (rx - 1.0).abs() < 1e-12));
}

#[test]
fn closing_and_sub_paths() {
    // Already back at the start: Z adds no zero-length line.
    let d = parse_path("M0 0 L10 0 L10 10 L0 0 Z");
    assert_eq!(d.contours[0].segs.len(), 3);
    assert!(d.contours[0].closed);
    let d = parse_path("M0 0 L10 0 L10 10 Z");
    assert_eq!(d.contours[0].segs.len(), 3);
    assert_chained(&d.contours[0]);
    // Several sub-paths, closed and open.
    let d = parse_path("M0 0 L1 0 L1 1 Z M5 5 L6 5 L6 6 Z M8 8 L9 9");
    assert_eq!(d.contours.len(), 3);
    assert!(d.contours[0].closed && d.contours[1].closed && !d.contours[2].closed);
    // Drawing on after Z starts a new contour at the sub-path's start.
    let d = parse_path("M0 0 L1 0 L1 1 Z L 2 2");
    assert_eq!(d.contours.len(), 2);
    assert_eq!(
        d.contours[1].segs[0],
        Seg::Line {
            a: p(0.0, 0.0),
            b: p(2.0, 2.0)
        }
    );
    // A lone moveto draws nothing.
    assert!(parse_path("M5 5").contours.is_empty());
    assert!(parse_path("M5 5 M6 6 z").contours.is_empty());
    assert!(parse_path("").contours.is_empty());
}

#[test]
fn path_errors_keep_what_came_before() {
    let d = parse_path("M0 0 L10 0 L5");
    assert_eq!(d.contours[0].segs.len(), 1);
    assert!(d.error.is_some());
    let d = parse_path("L1 1");
    assert!(d.contours.is_empty() && d.error.is_some());
    let d = parse_path("M0 0 L1 1 X 3 4");
    assert_eq!(d.contours[0].segs.len(), 1);
    assert!(d.error.unwrap().contains("unknown command"));
    let d = parse_path("M0 0 L1e999 0");
    assert!(d.error.unwrap().contains("out of range"));
    let d = parse_path("M0 0 L1 1 Z 5 5");
    assert_eq!(d.contours.len(), 1);
    assert!(d.error.is_some());
}

// ---------------------------------------------------------------------
// Shapes in documents
// ---------------------------------------------------------------------

#[test]
fn basic_shapes() {
    let d = read(&doc(r#"
        <rect id="r" x="10" y="20" width="30" height="40"/>
        <rect id="rr" x="10" y="20" width="30" height="40" rx="5"/>
        <circle id="c" cx="50" cy="50" r="10"/>
        <ellipse id="e" cx="50" cy="50" rx="20" ry="10"/>
        <line id="l" x1="0" y1="0" x2="10" y2="10" stroke="black"/>
        <polyline id="pl" points="0,0 10,0 10,10" fill="none" stroke="red"/>
        <polygon id="pg" points="0 0 10 0 10 10"/>
        <rect id="zero" width="0" height="10"/>
        <circle id="r0" r="0"/>
        "#));
    let by = |id: &str| {
        d.shapes.iter().find(|s| s.source == id).unwrap_or_else(|| {
            panic!(
                "{id} in {:?}",
                d.shapes.iter().map(|s| &s.source).collect::<Vec<_>>()
            )
        })
    };
    assert_eq!(d.shapes.len(), 7);
    let r = &by("rect#r").contours[0];
    assert!(r.closed);
    assert_eq!(r.segs.len(), 4);
    assert_chained(r);
    assert_near(r.segs[0].start(), up(10.0, 20.0));
    assert_near(r.segs[1].start(), up(40.0, 20.0));
    assert_near(r.segs[2].start(), up(40.0, 60.0));

    let rr = &by("rect#rr").contours[0];
    assert_eq!(rr.segs.len(), 8);
    assert_chained(rr);
    assert_eq!(
        rr.segs
            .iter()
            .filter(|s| matches!(s, Seg::Arc { .. }))
            .count(),
        4
    );
    assert_near(rr.segs[0].start(), up(15.0, 20.0));
    assert_near(rr.segs[1].end(), up(40.0, 25.0));

    let c = &by("circle#c").contours[0];
    assert!(c.closed && c.segs.len() == 1 && c.segs[0].is_full_ellipse());
    match c.segs[0] {
        Seg::Arc {
            c: centre, rx, ry, ..
        } => {
            assert_near(centre, up(50.0, 50.0));
            assert!((rx - 10.0).abs() < 1e-12 && (ry - 10.0).abs() < 1e-12);
        }
        _ => panic!(),
    }
    let e = &by("ellipse#e").contours[0];
    let (lo, hi) = e.segs[0].bounds();
    assert_near(lo, p(30.0, 40.0));
    assert_near(hi, p(70.0, 60.0));

    let l = by("line#l");
    assert!(!l.contours[0].closed);
    assert_eq!(
        l.contours[0].segs[0],
        Seg::Line {
            a: up(0.0, 0.0),
            b: up(10.0, 10.0)
        }
    );
    assert!(l.style.stroke);

    let pl = by("polyline#pl");
    assert!(!pl.contours[0].closed && pl.contours[0].segs.len() == 2);
    assert_eq!(pl.style.fill, None);
    assert_eq!(pl.style.color, Some([255, 0, 0]));
    let pg = &by("polygon#pg").contours[0];
    assert!(pg.closed && pg.segs.len() == 3);
    assert_chained(pg);
}

#[test]
fn rounded_rect_radii_follow_the_auto_rules() {
    // Only ry given: rx = ry; radii clamp to half the sides.
    let d = read(&doc(r#"<rect width="10" height="4" ry="3"/>"#));
    let c = &d.shapes[0].contours[0];
    assert_chained(c);
    for s in &c.segs {
        if let Seg::Arc { rx, ry, .. } = s {
            assert!(
                (rx - 3.0).abs() < 1e-12 && (ry - 2.0).abs() < 1e-12,
                "{s:?}"
            );
        }
    }
    // Vertical sides vanish when ry is half the height.
    assert_eq!(c.segs.len(), 6);
}

#[test]
fn odd_points_and_bad_points() {
    let d = read(&doc(
        r#"<polyline points="0 0 10 0 10"/><polygon points="0 0 5 0 5 x 9"/>"#,
    ));
    assert_eq!(d.shapes[0].contours[0].segs.len(), 1);
    assert!(has_note(&d, "odd number"));
    assert!(has_note(&d, "points list error"));
}

// ---------------------------------------------------------------------
// Transforms and viewports
// ---------------------------------------------------------------------

#[test]
fn transform_lists() {
    let t = parse_transform("translate(10) scale(2,3)").unwrap();
    assert_near(t.apply(p(1.0, 1.0)), p(12.0, 3.0));
    let t = parse_transform("translate(10, 20)").unwrap();
    assert_near(t.apply(p(0.0, 0.0)), p(10.0, 20.0));
    let t = parse_transform("rotate(90 10 0)").unwrap();
    assert_near(t.apply(p(20.0, 0.0)), p(10.0, 10.0));
    let t = parse_transform("rotate(90)").unwrap();
    assert_near(t.apply(p(1.0, 0.0)), p(0.0, 1.0));
    let t = parse_transform("skewX(45)").unwrap();
    assert_near(t.apply(p(0.0, 1.0)), p(1.0, 1.0));
    let t = parse_transform("skewY(45)").unwrap();
    assert_near(t.apply(p(1.0, 0.0)), p(1.0, 1.0));
    let t = parse_transform("matrix(1,2,3,4,5,6)").unwrap();
    assert_near(t.apply(p(1.0, 1.0)), p(9.0, 12.0));
    let t = parse_transform(" scale(2) ,translate(1,1)rotate(0)").unwrap();
    assert_near(t.apply(p(0.0, 0.0)), p(2.0, 2.0));
    assert!(parse_transform("").unwrap() == Affine2::IDENTITY);
    assert!(parse_transform("scale(1 2 3)").is_err());
    assert!(parse_transform("translate(1").is_err());
    assert!(parse_transform("wobble(1)").is_err());
    assert!(parse_transform("scale(1e999)").is_err());
}

#[test]
fn nested_transforms_are_applied_exactly() {
    let d = read(&doc(r#"
        <g transform="translate(10,0)">
          <g transform="scale(2)">
            <path id="a" d="M1 1 L2 1"/>
            <circle id="c" cx="5" cy="5" r="1" transform="scale(1 3)"/>
          </g>
        </g>"#));
    let a = &d.shapes[0].contours[0].segs[0];
    assert_eq!(
        *a,
        Seg::Line {
            a: up(12.0, 2.0),
            b: up(14.0, 2.0)
        }
    );
    // A circle under a non-uniform scale is an ellipse.
    let c = &d.shapes[1].contours[0].segs[0];
    let Seg::Arc {
        c: centre, rx, ry, ..
    } = c
    else {
        panic!()
    };
    assert_near(*centre, up(20.0, 30.0));
    assert!((rx.max(*ry) - 6.0).abs() < 1e-9 && (rx.min(*ry) - 2.0).abs() < 1e-9);
    assert!(c.is_full_ellipse());
}

#[test]
fn arcs_under_rotation_and_skew_stay_exact() {
    let body = r#"<g transform="rotate(25 5 5) skewX(20)"><path d="M0 0 A4 2 15 1 1 6 3"/></g>"#;
    let d = read(&doc(body));
    let seg = &d.shapes[0].contours[0].segs[0];
    let xf = Affine2::new(1.0, 0.0, 0.0, -1.0, 0.0, 100.0)
        .then_after(&parse_transform("rotate(25 5 5) skewX(20)").unwrap());
    let local = arc_seg(p(0.0, 0.0), 4.0, 2.0, 15.0, true, true, p(6.0, 3.0)).unwrap();
    for i in 0..=16 {
        let u = i as f64 / 16.0;
        assert_near(seg.at(u), xf.apply(local.at(u)));
    }
}

#[test]
fn viewbox_and_units() {
    let a4 = r#"<svg xmlns="http://www.w3.org/2000/svg" width="210mm" height="297mm" viewBox="0 0 210 297"><path d="M0 0 L10 0"/></svg>"#;
    let d = read(a4);
    assert!((d.units.mm_per_unit - 1.0).abs() < 1e-12);
    assert_eq!(d.units.source, UnitSource::Declared("millimetres".into()));
    assert_eq!(
        d.shapes[0].contours[0].segs[0],
        Seg::Line {
            a: p(0.0, 297.0),
            b: p(10.0, 297.0)
        }
    );

    // A viewBox in other units than the size: 1 unit = 0.1 mm.
    let d = read(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10cm" height="5cm" viewBox="0 0 1000 500"/>"#,
    );
    assert!((d.units.mm_per_unit - 0.1).abs() < 1e-12);
    assert_eq!(d.layers.len(), 1);

    // Inches, points, picas.
    for (w, mm) in [("2in", 25.4), ("144pt", 25.4), ("12pc", 25.4)] {
        let d = read(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" viewBox="0 0 2 1"/>"#
        ));
        assert!((d.units.mm_per_unit - mm).abs() < 1e-9, "{w}");
    }

    // No size: pixels at the dpi, assumed.
    let d = read(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 50 50"><path d="M0 0 L1 0"/></svg>"#,
    );
    assert!((d.units.mm_per_unit - 25.4 / 96.0).abs() < 1e-12);
    assert!(matches!(d.units.source, UnitSource::Assumed(_)));
    assert!(has_note(&d, "no width or height"));
    let opts = SvgOptions {
        dpi: 72.0,
        ..SvgOptions::default()
    };
    let d = read_with(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="100px" height="100px"/>"#,
        &opts,
    );
    assert!((d.units.mm_per_unit - 25.4 / 72.0).abs() < 1e-12);

    // No viewBox: user units are pixels, flipped about the height.
    let d = read(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="80"><path d="M0 0 L5 10"/></svg>"#,
    );
    assert_eq!(
        d.shapes[0].contours[0].segs[0],
        Seg::Line {
            a: p(0.0, 80.0),
            b: p(5.0, 70.0)
        }
    );

    // A viewBox with an offset: its bottom-left corner is the origin.
    let d = read(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-50 -50 100 100"><path d="M-50 -50 L50 50"/></svg>"#,
    );
    assert_eq!(
        d.shapes[0].contours[0].segs[0],
        Seg::Line {
            a: p(0.0, 100.0),
            b: p(100.0, 0.0)
        }
    );

    // Percent and em sizes are ignored with a note.
    let d = read(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="100%" height="10em" viewBox="0 0 10 10"/>"#,
    );
    assert!(has_note(&d, "percentage width"));
    assert!(has_note(&d, "relative height"));
    assert!(matches!(d.units.source, UnitSource::Assumed(_)));
}

#[test]
fn preserve_aspect_ratio() {
    // meet: the smaller scale, uniform.
    let d = read(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="100mm" viewBox="0 0 100 100"><path d="M0 0 L100 100"/></svg>"#,
    );
    assert!((d.units.mm_per_unit - 1.0).abs() < 1e-12);
    assert_eq!(
        d.shapes[0].contours[0].segs[0],
        Seg::Line {
            a: p(0.0, 100.0),
            b: p(100.0, 0.0)
        }
    );
    // slice: the larger.
    let d = read(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="100mm" viewBox="0 0 100 100" preserveAspectRatio="xMinYMin slice"/>"#,
    );
    assert!((d.units.mm_per_unit - 2.0).abs() < 1e-12);
    // none: x keeps the units, y is scaled to match.
    let d = read(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="200mm" height="100mm" viewBox="0 0 100 100" preserveAspectRatio="none"><path d="M0 0 L100 100"/></svg>"#,
    );
    assert!((d.units.mm_per_unit - 2.0).abs() < 1e-12);
    assert_eq!(
        d.shapes[0].contours[0].segs[0],
        Seg::Line {
            a: p(0.0, 50.0),
            b: p(100.0, 0.0)
        }
    );
    assert!(has_note(&d, "stretched"));
    // Nested viewport.
    let par = parse_aspect(Some("xMaxYMid meet"));
    let m = viewbox_map([0.0, 0.0, 10.0, 10.0], 40.0, 20.0, par);
    assert_near(m.apply(p(0.0, 0.0)), p(20.0, 0.0));
    assert_near(m.apply(p(10.0, 10.0)), p(40.0, 20.0));
}

#[test]
fn nested_svg_viewports() {
    let d = read(&doc(
        r#"<svg x="10" y="10" width="20" height="20" viewBox="0 0 2 2"><path d="M0 0 L2 2"/></svg>"#,
    ));
    assert_eq!(
        d.shapes[0].contours[0].segs[0],
        Seg::Line {
            a: up(10.0, 10.0),
            b: up(30.0, 30.0)
        }
    );
}

#[test]
fn units_on_lengths() {
    // 1 user unit is 1 px: 1in = 96 user units.
    let d = read(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200"><line x1="0" y1="0" x2="1in" y2="0"/><circle r="25.4mm" cx="50%" cy="0"/></svg>"#,
    );
    let s = &d.shapes[0].contours[0].segs[0];
    assert!((s.end().x - 96.0).abs() < 1e-9);
    let Seg::Arc { c, rx, .. } = d.shapes[1].contours[0].segs[0] else {
        panic!()
    };
    assert!((rx - 96.0).abs() < 1e-9);
    assert!((c.x - 100.0).abs() < 1e-9);
}

#[test]
fn singular_and_absurd_transforms() {
    let d = read(&doc(
        r#"<path transform="scale(0)" d="M0 0 L1 1"/><path transform="scale(1e13)" d="M0 0 L1 1"/><path transform="scale(1e200) scale(1e200)" d="M0 0 L1 1"/><path transform="bogus" d="M0 0 L1 1"/>"#,
    ));
    assert!(has_note(&d, "singular"));
    assert!(has_note(&d, "extreme transform"));
    assert!(has_note(&d, "invalid transform"));
    // The extreme one and the invalid (ignored) one are drawn.
    assert_eq!(d.shapes.len(), 2);
}

// ---------------------------------------------------------------------
// use, symbol, defs
// ---------------------------------------------------------------------

#[test]
fn use_symbol_and_defs() {
    let d = read(&doc(r##"
        <defs>
          <path id="p" d="M0 0 L1 0"/>
          <symbol id="s" viewBox="0 0 10 10"><path id="sp" d="M0 0 L10 0"/></symbol>
          <g id="grp"><use href="#p" x="1"/></g>
        </defs>
        <use id="u1" href="#p" x="10" y="5"/>
        <use id="u2" xlink:href="#p" transform="translate(0 20)"/>
        <use id="u3" href="#s" x="50" y="50" width="20" height="20"/>
        <use id="u4" href="#grp" y="40"/>
        <symbol id="never"><path d="M0 0 L5 5"/></symbol>
        <clipPath id="cp"><rect width="5" height="5"/></clipPath>
        <mask id="m"><rect width="5" height="5"/></mask>
        <marker id="mk"><path d="M0 0 L1 1"/></marker>
        <pattern id="pt"><path d="M0 0 L1 1"/></pattern>
        "##));
    assert_eq!(d.shapes.len(), 4, "{:#?}", d.shapes);
    assert_eq!(
        d.shapes[0].contours[0].segs[0],
        Seg::Line {
            a: up(10.0, 5.0),
            b: up(11.0, 5.0)
        }
    );
    assert_eq!(d.shapes[0].source, "path#p via use#u1");
    assert_eq!(
        d.shapes[1].contours[0].segs[0],
        Seg::Line {
            a: up(0.0, 20.0),
            b: up(1.0, 20.0)
        }
    );
    // The symbol's 10-unit viewBox fills the 20-unit use.
    assert_eq!(
        d.shapes[2].contours[0].segs[0],
        Seg::Line {
            a: up(50.0, 50.0),
            b: up(70.0, 50.0)
        }
    );
    // A group of uses, used again.
    assert_eq!(
        d.shapes[3].contours[0].segs[0],
        Seg::Line {
            a: up(1.0, 40.0),
            b: up(2.0, 40.0)
        }
    );
}

#[test]
fn use_recursion_and_missing_targets() {
    let d = read(&doc(r##"
        <g id="a"><path d="M0 0 L1 0"/><use href="#a" x="5"/></g>
        <use id="u1" href="#u2"/><use id="u2" href="#u1"/>
        <use href="#nothing"/>
        <use href="other.svg#x"/>
        <use/>
        "##));
    assert_eq!(d.shapes.len(), 1);
    assert!(has_note(&d, "recursive <use>"));
    assert!(has_note(&d, "missing element"));
    assert!(has_note(&d, "another file"));
    assert!(has_note(&d, "without a reference"));
}

#[test]
fn use_bombs_stop() {
    // 10^7 instances if expanded: reading stops at the budget.
    let mut body = String::from(r#"<defs><path id="l0" d="M0 0 L1 0"/>"#);
    for i in 1..=7 {
        body.push_str(&format!(r#"<g id="l{i}">"#));
        for _ in 0..10 {
            body.push_str(&format!(r##"<use href="#l{}"/>"##, i - 1));
        }
        body.push_str("</g>");
    }
    body.push_str(r##"</defs><use href="#l7"/>"##);
    let d = read(&doc(&body));
    assert!(has_note(&d, "too large"));
    assert!(d.shapes.len() < 2_000_000);
}

// ---------------------------------------------------------------------
// Style
// ---------------------------------------------------------------------

#[test]
fn css_classes_ids_and_elements() {
    let d = read(&doc(r##"
        <style>
          /* Illustrator style */
          .cls-1{fill:none;stroke:#ff0000}
          .cls-2, .cls-3 { fill: #00ff00 }
          #special { fill: rgb(0, 0, 255) }
          rect { fill: yellow }
          g.layer > circle { fill: #123 }
          g path.deep { fill: #abcdef }
          a:hover { fill: red }
          @media print { path { fill: red } }
        </style>
        <path id="a" class="cls-1" d="M0 0 L1 1"/>
        <path id="b" class="cls-3" fill="#000" d="M0 0 L1 1"/>
        <path id="special" class="cls-2" d="M0 0 L1 1"/>
        <rect id="r" width="1" height="1"/>
        <rect id="r2" width="1" height="1" class="cls-2" style="fill:#ffffff"/>
        <g class="layer"><circle id="c" r="1"/><g><path id="d" class="deep" d="M0 0 L1 1"/></g></g>
        "##));
    let st = |id: &str| {
        d.shapes
            .iter()
            .find(|s| s.source.ends_with(&format!("#{id}")))
            .unwrap()
            .style
            .clone()
    };
    let a = st("a");
    assert_eq!(a.fill, None);
    assert!(a.stroke);
    assert_eq!(a.color, Some([255, 0, 0]));
    // A class beats a presentation attribute.
    assert_eq!(st("b").color, Some([0, 255, 0]));
    // An id beats a class.
    assert_eq!(st("special").color, Some([0, 0, 255]));
    assert_eq!(st("r").color, Some([255, 255, 0]));
    // The style attribute beats everything.
    assert_eq!(st("r2").color, Some([255, 255, 255]));
    assert_eq!(st("c").color, Some([0x11, 0x22, 0x33]));
    assert_eq!(st("d").color, Some([0xab, 0xcd, 0xef]));
    assert!(has_note(&d, "unsupported selectors"));
}

#[test]
fn inheritance_and_colours() {
    let d = read(&doc(r##"
        <g fill="red" stroke="blue" fill-rule="evenodd">
          <path id="a" d="M0 0 L1 1"/>
          <g style="fill:inherit;color:#00ff00"><path id="b" fill="currentColor" d="M0 0 L1 1"/></g>
          <path id="c" fill="url(#grad)" d="M0 0 L1 1"/>
          <path id="d" fill="url(#grad) #808080" d="M0 0 L1 1"/>
          <path id="e" fill="none" stroke-width="0" d="M0 0 L1 1"/>
          <path id="f" fill="hsl(120, 100%, 50%)" d="M0 0 L1 1"/>
          <path id="g" fill="#F0F" fill-opacity="0" d="M0 0 L1 1"/>
          <path id="h" fill="rgb(100%, 0%, 50%)" d="M0 0 L1 1"/>
        </g>"##));
    let st = |i: usize| d.shapes[i].style.clone();
    assert_eq!(st(0).fill, Some(FillRule::EvenOdd));
    assert_eq!(st(0).color, Some([255, 0, 0]));
    assert!(st(0).stroke);
    assert_eq!(st(1).color, Some([0, 255, 0]));
    assert!(st(2).fill.is_some());
    assert_eq!(
        st(2).color,
        Some([0, 0, 255]),
        "gradient fill: the stroke colour"
    );
    assert_eq!(st(3).color, Some([128, 128, 128]));
    assert_eq!(st(4).fill, None);
    assert!(!st(4).stroke);
    assert_eq!(st(5).color, Some([0, 255, 0]));
    assert_eq!(st(6).fill, None);
    assert_eq!(st(7).color, Some([255, 0, 128]));
}

#[test]
fn hidden_elements() {
    let body = r#"
        <path id="a" style="display:none" d="M0 0 L1 1"/>
        <g display="none"><path id="b" d="M0 0 L1 1"/></g>
        <g visibility="hidden"><path id="c" d="M0 0 L1 1"/><path id="d" visibility="visible" d="M0 0 L1 1"/></g>
        <path id="e" opacity="0" d="M0 0 L1 1"/>
        <path id="f" opacity="0.5" d="M0 0 L1 1"/>
        <style>.hide{display:none}</style>
        <path id="g" class="hide" d="M0 0 L1 1"/>
        "#;
    let d = read(&doc(body));
    let ids: Vec<&str> = d.shapes.iter().map(|s| s.source.as_str()).collect();
    assert_eq!(ids, ["path#d", "path#f"]);
    assert_eq!(note_count(&d, "hidden element skipped"), 5);
    let all = read_with(
        &doc(body),
        &SvgOptions {
            include_hidden: true,
            ..SvgOptions::default()
        },
    );
    assert_eq!(all.shapes.len(), 7);
    assert!(!has_note(&all, "hidden"));
}

// ---------------------------------------------------------------------
// Layers, skipped content, sources
// ---------------------------------------------------------------------

#[test]
fn skipped_content_is_counted() {
    let d = read(&doc(r#"
        <text>a</text><text>b</text><g><text>c</text></g>
        <image href="x.png" width="1" height="1"/>
        <foreignObject width="1" height="1"><div xmlns="http://www.w3.org/1999/xhtml">x</div></foreignObject>
        <g clip-path="url(#c)"><path d="M0 0 L1 1"/></g>
        "#));
    assert_eq!(note_count(&d, "text skipped"), 3);
    assert_eq!(note_count(&d, "raster image"), 1);
    assert_eq!(note_count(&d, "foreignObject"), 1);
    assert_eq!(note_count(&d, "clip paths"), 1);
    assert_eq!(d.shapes.len(), 1);
}

#[test]
fn sources_name_the_element() {
    let d = read(
        "<svg xmlns=\"http://www.w3.org/2000/svg\">\n<path id=\"x\" d=\"M0 0 L1 1\"/>\n\n<rect width=\"1\" height=\"1\"/>\n</svg>",
    );
    assert_eq!(d.shapes[0].source, "path#x");
    assert_eq!(d.shapes[1].source, "rect (line 4)");
}

#[test]
fn layers_from_groups() {
    // Top-level groups with ids are layers; loose shapes go on "0".
    let d = read(&doc(r#"
        <g id="Outline"><path d="M0 0 L1 1"/><g id="inner"><path d="M0 0 L1 1"/></g></g>
        <g id="Layer_x0020_2" data-name="Holes"><circle r="1"/></g>
        <g id="Layer_x0020_3"><circle r="1"/></g>
        <path d="M0 0 L1 1"/>
        "#));
    let names: Vec<&str> = d.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Outline", "Holes", "Layer 3", "0"]);
    assert_eq!(
        d.shapes.iter().map(|s| s.layer).collect::<Vec<_>>(),
        [0, 0, 1, 2, 3]
    );
    // Without groups: one layer "0".
    let d = read(&doc(r#"<path d="M0 0 L1 1"/>"#));
    assert_eq!(d.layers.len(), 1);
    assert_eq!(d.layers[0].name, "0");
    let d = read(&doc(""));
    assert_eq!(d.layers.len(), 1);
}

// ---------------------------------------------------------------------
// Bytes, XML quirks, progress
// ---------------------------------------------------------------------

const SMALL: &str =
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M0 0 L5 5"/></svg>"#;

#[test]
fn encodings_and_compression() {
    let opts = SvgOptions::default();
    let read_b = |b: &[u8]| read_svg_bytes(b, &opts, Progress::NONE).expect("reads");
    assert_eq!(read_b(SMALL.as_bytes()).shapes.len(), 1);
    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend_from_slice(SMALL.as_bytes());
    assert_eq!(read_b(&bom).shapes.len(), 1);
    for le in [true, false] {
        let mut b = if le {
            vec![0xFF, 0xFE]
        } else {
            vec![0xFE, 0xFF]
        };
        for u in SMALL.encode_utf16() {
            b.extend_from_slice(&if le { u.to_le_bytes() } else { u.to_be_bytes() });
        }
        assert_eq!(read_b(&b).shapes.len(), 1);
    }
    // Latin-1, declared.
    let mut latin = br#"<?xml version="1.0" encoding="ISO-8859-1"?><svg xmlns="http://www.w3.org/2000/svg"><desc>caf"#.to_vec();
    latin.push(0xE9);
    latin.extend_from_slice(br#"</desc><path d="M0 0 L1 1"/></svg>"#);
    let d = read_b(&latin);
    assert_eq!(d.shapes.len(), 1);
    assert!(d.notes.is_empty() || !has_note(&d, "UTF-8"));
    // gzip (.svgz).
    let mut gz = vec![0x1f, 0x8b, 8, 8, 0, 0, 0, 0, 0, 255];
    gz.extend_from_slice(b"name.svg\0");
    gz.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(SMALL.as_bytes(), 6));
    gz.extend_from_slice(&[0; 8]);
    assert_eq!(read_b(&gz).shapes.len(), 1);
    assert!(matches!(
        read_svg_bytes(&gz[..12], &opts, Progress::NONE),
        Err(SvgError::Encoding(_))
    ));
}

#[test]
fn xml_quirks() {
    // An undeclared prefix (pasted snippets).
    let d = read(
        r##"<svg xmlns="http://www.w3.org/2000/svg"><defs><path id="p" d="M0 0 L1 1"/></defs><use xlink:href="#p" inkscape:label="x"/></svg>"##,
    );
    assert_eq!(d.shapes.len(), 1);
    assert!(has_note(&d, "xlink"));
    // DOCTYPE with entities, CDATA, comments, prefixed SVG elements.
    let d = read(
        r#"<?xml version="1.0"?>
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [
  <!ENTITY ns_svg "http://www.w3.org/2000/svg">
  <!ENTITY st0 "fill:#FF0000;">
]>
<!-- comment -->
<svg:svg xmlns:svg="&ns_svg;" viewBox="0 0 10 10">
  <svg:style><![CDATA[ .a { fill: #0000ff } ]]></svg:style>
  <svg:path style="&st0;" d="M0 0 L1 1"/>
  <svg:path class="a" d="M0 0 L1 1"/>
</svg:svg>"#,
    );
    assert_eq!(d.shapes.len(), 2);
    assert_eq!(d.shapes[0].style.color, Some([255, 0, 0]));
    assert_eq!(d.shapes[1].style.color, Some([0, 0, 255]));
    // No namespace at all.
    assert_eq!(read(r#"<svg><path d="M0 0 L1 1"/></svg>"#).shapes.len(), 1);
    // Not SVG, not XML.
    assert!(matches!(
        read_svg_str("<html/>", &SvgOptions::default(), Progress::NONE),
        Err(SvgError::NotSvg(_))
    ));
    assert!(matches!(
        read_svg_str("<svg><g></svg>", &SvgOptions::default(), Progress::NONE),
        Err(SvgError::Xml(_))
    ));
    assert!(read_svg_str("", &SvgOptions::default(), Progress::NONE).is_err());
    // Billion laughs: refused by the XML parser.
    let mut bomb = String::from("<!DOCTYPE svg [<!ENTITY a0 \"lol\">");
    for i in 1..10 {
        bomb.push_str(&format!(
            "<!ENTITY a{i} \"{}\">",
            format!("&a{};", i - 1).repeat(10)
        ));
    }
    bomb.push_str("]><svg><desc>&a9;</desc></svg>");
    let _ = read_svg_str(&bomb, &SvgOptions::default(), Progress::NONE);
}

#[test]
fn progress_and_cancel() {
    let mut body = String::new();
    for i in 0..2000 {
        body.push_str(&format!(r#"<path d="M{i} 0 L{i} 1"/>"#));
    }
    let text = doc(&body);
    let last = std::sync::Mutex::new(Vec::new());
    let cb = |f: f32| {
        last.lock().unwrap().push(f);
        true
    };
    let d = read_svg_str(&text, &SvgOptions::default(), Progress::new(&cb)).unwrap();
    assert_eq!(d.shapes.len(), 2000);
    let seen = last.lock().unwrap().clone();
    assert!(seen.len() > 3);
    assert!(seen.windows(2).all(|w| w[0] <= w[1]));
    assert_eq!(*seen.last().unwrap(), 1.0);
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let cancel = |_: f32| calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 2;
    assert_eq!(
        read_svg_str(&text, &SvgOptions::default(), Progress::new(&cancel)),
        Err(SvgError::Cancelled)
    );
}

// ---------------------------------------------------------------------
// Robustness
// ---------------------------------------------------------------------

#[test]
fn garbage_and_truncation_never_panic() {
    let samples = [
        INKSCAPE,
        ILLUSTRATOR,
        ILLUSTRATOR_EXPORT,
        CORELDRAW,
        AFFINITY,
        FIGMA,
        MATPLOTLIB,
    ];
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let opts = SvgOptions::default();
    for s in samples {
        let b = s.as_bytes();
        for cut in (0..b.len()).step_by(7) {
            let _ = read_svg_bytes(&b[..cut], &opts, Progress::NONE);
        }
        for _ in 0..300 {
            let mut m = b.to_vec();
            for _ in 0..1 + rnd() % 8 {
                let i = (rnd() as usize) % m.len();
                let junk = b"<>\"'&;#-.e0123456789MmAaZz ,()/\xff\x00"[(rnd() % 30) as usize];
                match rnd() % 3 {
                    0 => m[i] = junk,
                    1 => m.insert(i, junk),
                    _ => {
                        m.remove(i);
                    }
                }
            }
            let _ = read_svg_bytes(&m, &opts, Progress::NONE);
        }
    }
    // Random path data.
    let alphabet = b"MmLlHhVvCcSsQqTtAaZz0123456789.-+eE, ";
    for _ in 0..3000 {
        let n = (rnd() % 60) as usize;
        let d: String = (0..n)
            .map(|_| alphabet[(rnd() as usize) % alphabet.len()] as char)
            .collect();
        let _ = parse_path(&d);
    }
}

#[test]
fn deep_nesting_is_cut_off() {
    let nested = |depth: usize| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg">{}<path d="M0 0 L1 1"/>{}</svg>"#,
            "<g>".repeat(depth),
            "</g>".repeat(depth)
        )
    };
    // Run on a thread with a modest stack, like a GUI's main thread.
    std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || {
            // Deeper than the walk follows: read, with a note.
            let d = read(&nested(500));
            assert!(has_note(&d, "nested too deeply"));
            assert!(d.shapes.is_empty());
            let d = read(&nested(200));
            assert_eq!(d.shapes.len(), 1);
            // Deeper than the XML parser is trusted with: refused.
            let r = read_svg_str(&nested(100_000), &SvgOptions::default(), Progress::NONE);
            assert!(matches!(r, Err(SvgError::Xml(_))), "{r:?}");
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(
        xml_depth("<a><b/><c x='>/'><!-- <d> --><![CDATA[<e>]]></c></a>"),
        2
    );
}

// ---------------------------------------------------------------------
// Exporter samples (hand-written in each tool's style)
// ---------------------------------------------------------------------

const INKSCAPE: &str = r##"<?xml version="1.0" encoding="UTF-8" standalone="no"?>
<!-- Created with Inkscape (http://www.inkscape.org/) -->

<svg
   width="210mm"
   height="297mm"
   viewBox="0 0 210 297"
   version="1.1"
   id="svg5"
   inkscape:version="1.2.2 (b0a8486541, 2022-12-01)"
   sodipodi:docname="plate.svg"
   xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape"
   xmlns:sodipodi="http://sodipodi.sourceforge.net/DTD/sodipodi-0.dtd"
   xmlns="http://www.w3.org/2000/svg"
   xmlns:svg="http://www.w3.org/2000/svg">
  <sodipodi:namedview
     id="namedview7"
     pagecolor="#ffffff"
     inkscape:document-units="mm" />
  <defs
     id="defs2" />
  <g
     inkscape:label="Layer 1"
     inkscape:groupmode="layer"
     id="layer1">
    <rect
       style="fill:none;stroke:#000000;stroke-width:0.264583"
       id="rect234"
       width="50"
       height="30"
       x="20"
       y="40" />
    <ellipse
       style="fill:#ff0000;stroke:none"
       id="path345"
       cx="100"
       cy="100"
       rx="20"
       ry="10"
       transform="rotate(30)" />
    <path
       sodipodi:type="arc"
       style="fill:none;stroke:#000000;stroke-width:0.264583"
       id="path456"
       sodipodi:cx="150"
       sodipodi:cy="150"
       sodipodi:rx="10"
       sodipodi:ry="10"
       sodipodi:start="0"
       sodipodi:end="1.5707963"
       sodipodi:open="true"
       sodipodi:arc-type="arc"
       d="M 160,150 A 10,10 0 0 1 150,160" />
  </g>
  <g
     inkscape:groupmode="layer"
     id="layer2"
     inkscape:label="Holes"
     transform="translate(5,5)">
    <circle
       style="fill:#0000ff"
       id="hole1"
       cx="30"
       cy="30"
       r="5" />
    <g
       inkscape:groupmode="layer"
       id="layer3"
       inkscape:label="Sub">
      <path
         d="m 0,0 h 10 v 10 z"
         id="tri" />
    </g>
  </g>
  <g
     inkscape:groupmode="layer"
     id="layer4"
     inkscape:label="Hidden"
     style="display:none">
    <path
       d="M 0,0 H 10"
       id="hidden_line"
       style="stroke:#000000" />
  </g>
</svg>
"##;

#[test]
fn inkscape_sample() {
    let d = read(INKSCAPE);
    assert_eq!(d.units.source, UnitSource::Declared("millimetres".into()));
    assert!((d.units.mm_per_unit - 1.0).abs() < 1e-12);
    let names: Vec<&str> = d.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Layer 1", "Holes", "Sub"]);
    assert_eq!(d.shapes.len(), 5);
    assert!(has_note(&d, "hidden layer skipped"));
    // The hole: translated by the layer, flipped.
    let Seg::Arc { c, rx, .. } = d.shapes[3].contours[0].segs[0] else {
        panic!()
    };
    assert_near(c, p(35.0, 297.0 - 35.0));
    assert!((rx - 5.0).abs() < 1e-12);
    assert_eq!(d.shapes[3].layer, 1);
    assert_eq!(d.shapes[4].layer, 2);
    // The rotated ellipse keeps its axes.
    let Seg::Arc { rx, ry, rot, .. } = d.shapes[1].contours[0].segs[0] else {
        panic!()
    };
    assert!((rx - 20.0).abs() < 1e-9 && (ry - 10.0).abs() < 1e-9);
    assert!(
        ((rot.rem_euclid(PI)) - (PI - 30f64.to_radians())).abs() < 1e-9,
        "{rot}"
    );
    // The quarter arc ends where Inkscape says.
    let arc = &d.shapes[2].contours[0].segs[0];
    assert_near(arc.start(), p(160.0, 147.0));
    assert_near(arc.end(), p(150.0, 137.0));
    // Including hidden layers.
    let all = read_with(
        INKSCAPE,
        &SvgOptions {
            include_hidden: true,
            ..SvgOptions::default()
        },
    );
    assert_eq!(all.shapes.len(), 6);
    let hidden = all.layers.iter().find(|l| l.name == "Hidden").unwrap();
    assert!(!hidden.visible);
}

const ILLUSTRATOR: &str = r##"<?xml version="1.0" encoding="utf-8"?>
<!-- Generator: Adobe Illustrator 24.0.0, SVG Export Plug-In . SVG Version: 6.00 Build 0)  -->
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [
	<!ENTITY ns_extend "http://ns.adobe.com/Extensibility/1.0/">
	<!ENTITY ns_ai "http://ns.adobe.com/AdobeIllustrator/10.0/">
	<!ENTITY ns_graphs "http://ns.adobe.com/Graphs/1.0/">
	<!ENTITY ns_vars "http://ns.adobe.com/Variables/1.0/">
	<!ENTITY ns_imrep "http://ns.adobe.com/ImageReplacement/1.0/">
	<!ENTITY ns_sfw "http://ns.adobe.com/SaveForWeb/1.0/">
	<!ENTITY ns_custom "http://ns.adobe.com/GenericCustomNamespace/1.0/">
	<!ENTITY ns_adobe_xpath "http://ns.adobe.com/XPath/1.0/">
]>
<svg version="1.1" id="Layer_1" xmlns:x="&ns_extend;" xmlns:i="&ns_ai;" xmlns:graph="&ns_graphs;"
	 xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" x="0px" y="0px" width="595.28pt"
	 height="841.89pt" viewBox="0 0 595.28 841.89" style="enable-background:new 0 0 595.28 841.89;" xml:space="preserve">
<style type="text/css">
	.st0{fill:#E30613;}
	.st1{fill:none;stroke:#1D1D1B;stroke-miterlimit:10;}
	.st2{display:none;}
</style>
<switch>
	<foreignObject requiredExtensions="&ns_ai;" x="0" y="0" width="1" height="1">
		<i:pgfRef  xlink:href="#adobe_illustrator_pgf">
		</i:pgfRef>
	</foreignObject>
	<g i:extraneous="self">
		<rect x="56.69" y="56.69" class="st0" width="141.73" height="85.04"/>
		<circle class="st1" cx="297.64" cy="99.21" r="42.52"/>
		<path class="st1" d="M56.69,226.77c0-23.48,19.04-42.52,42.52-42.52s42.52,19.04,42.52,42.52"/>
		<polygon class="st0" points="368.5,141.73 425.2,56.69 481.89,141.73 	"/>
		<g class="st2">
			<rect x="10" y="10" width="5" height="5"/>
		</g>
	</g>
</switch>
<i:pgf  id="adobe_illustrator_pgf">
	<![CDATA[
	eJzsvWuTHMlxIPi9zep/5IWJZvHjKpk3lixVUkrdHcr8C4d=
	]]>
</i:pgf>
</svg>
"##;

const ILLUSTRATOR_EXPORT: &str = r##"<svg id="Layer_1" data-name="Layer 1" xmlns="http://www.w3.org/2000/svg" width="200px" height="100px" viewBox="0 0 200 100"><defs><style>.cls-1{fill:#e30613;}.cls-2{fill:none;stroke:#1d1d1b;stroke-miterlimit:10;}</style></defs><title>shapes</title><rect class="cls-1" x="10" y="10" width="50" height="30"/><circle class="cls-2" cx="120" cy="50" r="25"/><polygon class="cls-1" points="150 90 170 60 190 90 150 90"/><g id="Layer_2" data-name="Layer 2"><path class="cls-2" d="M10,80.5a20,20,0,0,1,40,0"/></g></svg>"##;

#[test]
fn illustrator_samples() {
    let d = read(ILLUSTRATOR);
    assert_eq!(d.units.source, UnitSource::Declared("points".into()));
    assert!((d.units.mm_per_unit - 25.4 / 72.0).abs() < 1e-12);
    assert_eq!(d.shapes.len(), 4, "{:#?}", d.shapes);
    assert_eq!(d.shapes[0].style.color, Some([0xE3, 0x06, 0x13]));
    assert_eq!(d.shapes[1].style.fill, None);
    assert!(d.shapes[1].style.stroke);
    // The relative cubic and its smooth continuation: a half circle.
    let c = &d.shapes[2].contours[0];
    assert_eq!(c.segs.len(), 2);
    assert_chained(c);
    assert_near(c.segs[1].end(), p(141.73, 841.89 - 226.77));
    // The polygon repeats its first point: no closing line.
    assert_eq!(d.shapes[3].contours[0].segs.len(), 3);
    assert!(has_note(&d, "hidden element"));
    assert!(!has_note(&d, "foreignObject"));

    // "Export As": px at 72 dpi, CSS classes, a named sub-layer.
    let opts = SvgOptions {
        dpi: 72.0,
        ..SvgOptions::default()
    };
    let d = read_with(ILLUSTRATOR_EXPORT, &opts);
    assert!((d.units.mm_per_unit - 25.4 / 72.0).abs() < 1e-12);
    assert_eq!(d.shapes.len(), 4);
    assert_eq!(d.shapes[0].style.color, Some([0xe3, 0x06, 0x13]));
    let arc = &d.shapes[3].contours[0].segs[0];
    assert!(matches!(arc, Seg::Arc { .. }));
    assert_near(arc.start(), p(10.0, 19.5));
    assert_near(arc.end(), p(50.0, 19.5));
    assert_near(arc.at(0.5), p(30.0, 39.5));
    let names: Vec<&str> = d.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["0", "Layer 2"]);
}

const CORELDRAW: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
<!-- Creator: CorelDRAW X8 -->
<svg xmlns="http://www.w3.org/2000/svg" xml:space="preserve" width="100mm" height="50mm" version="1.1" style="shape-rendering:geometricPrecision; text-rendering:geometricPrecision; image-rendering:optimizeQuality; fill-rule:evenodd; clip-rule:evenodd"
viewBox="0 0 10000 5000"
 xmlns:xlink="http://www.w3.org/1999/xlink">
 <defs>
  <style type="text/css">
   <![CDATA[
    .str0 {stroke:#2B2A29;stroke-width:7.62}
    .fil0 {fill:none}
    .fil1 {fill:#2B2A29}
   ]]>
  </style>
 </defs>
 <g id="Layer_x0020_1">
  <metadata id="CorelCorpID_0Corel-Layer"/>
  <rect class="fil0 str0" x="1000" y="1000" width="3000" height="2000"/>
  <path class="fil1" d="M6000 1000l2000 0 0 2000 -2000 0 0 -2000zm500 500l0 1000 1000 0 0 -1000 -1000 0z"/>
  <text x="1000" y="4500"  class="fil1" style="font-weight:normal;font-size:300px;font-family:'Arial'">Label</text>
 </g>
</svg>
"##;

#[test]
fn coreldraw_sample() {
    let d = read(CORELDRAW);
    assert!((d.units.mm_per_unit - 0.01).abs() < 1e-12);
    assert_eq!(d.layers[0].name, "Layer 1");
    assert_eq!(d.shapes.len(), 2);
    assert_eq!(d.shapes[0].style.fill, None);
    assert!(d.shapes[0].style.stroke);
    let s = &d.shapes[1];
    assert_eq!(s.style.fill, Some(FillRule::EvenOdd));
    assert_eq!(s.contours.len(), 2);
    for c in &s.contours {
        assert!(c.closed);
        assert_eq!(c.segs.len(), 4);
        assert_chained(c);
    }
    assert_near(s.contours[1].segs[0].start(), p(6500.0, 3500.0));
    assert_eq!(note_count(&d, "text skipped"), 1);
}

const AFFINITY: &str = r##"<?xml version="1.0" encoding="UTF-8" standalone="no"?>
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
<svg width="100%" height="100%" viewBox="0 0 400 300" version="1.1" xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" xml:space="preserve" xmlns:serif="http://www.serif.com/" style="fill-rule:evenodd;clip-rule:evenodd;stroke-linecap:round;stroke-linejoin:round;stroke-miterlimit:1.5;">
    <g id="Artboard1" transform="matrix(1,0,0,1,-50,-20)">
        <rect x="50" y="20" width="400" height="300" style="fill:none;"/>
        <clipPath id="_clip1">
            <rect x="50" y="20" width="400" height="300"/>
        </clipPath>
        <g clip-path="url(#_clip1)">
            <g transform="matrix(1.5,0,0,1.5,-25,-10)">
                <circle cx="100" cy="100" r="40" style="fill:rgb(235,87,87);stroke:black;stroke-width:1.33px;"/>
            </g>
            <path d="M300,100C300,100 350,50 400,100C450,150 350,200 300,100Z" style="fill:rgb(47,128,237);"/>
            <g id="Group" serif:id="My group">
                <path d="M60,280L440,280" style="fill:none;stroke:black;stroke-width:2px;"/>
            </g>
        </g>
    </g>
</svg>
"##;

#[test]
fn affinity_sample() {
    let d = read(AFFINITY);
    assert!(has_note(&d, "percentage width"));
    assert!((d.units.mm_per_unit - 25.4 / 96.0).abs() < 1e-12);
    assert_eq!(
        d.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
        ["Artboard1"]
    );
    assert_eq!(d.shapes.len(), 4);
    // The unfilled, unstroked artboard rectangle is still a shape.
    assert_eq!(d.shapes[0].style.fill, None);
    assert!(!d.shapes[0].style.stroke);
    assert_near(d.shapes[0].contours[0].segs[0].start(), p(0.0, 300.0));
    let Seg::Arc { c, rx, .. } = d.shapes[1].contours[0].segs[0] else {
        panic!()
    };
    assert_near(c, p(75.0, 180.0));
    assert!((rx - 60.0).abs() < 1e-12);
    assert_eq!(d.shapes[1].style.color, Some([235, 87, 87]));
    // A cubic path whose last point equals its start: Z adds nothing.
    assert_eq!(d.shapes[2].contours[0].segs.len(), 2);
    assert!(has_note(&d, "clip paths"));
}

const FIGMA: &str = r##"<svg width="24" height="24" viewBox="0 0 24 24" fill="none" xmlns="http://www.w3.org/2000/svg">
<g clip-path="url(#clip0_1_2)">
<path fill-rule="evenodd" clip-rule="evenodd" d="M12 2C6.47715 2 2 6.47715 2 12C2 17.5228 6.47715 22 12 22C17.5228 22 22 17.5228 22 12C22 6.47715 17.5228 2 12 2ZM12 4C7.58172 4 4 7.58172 4 12C4 16.4183 7.58172 20 12 20C16.4183 20 20 16.4183 20 12C20 7.58172 16.4183 4 12 4Z" fill="#1E1E1E"/>
<rect x="11" y="7" width="2" height="6" rx="1" fill="#1E1E1E"/>
</g>
<defs>
<clipPath id="clip0_1_2">
<rect width="24" height="24" fill="white"/>
</clipPath>
</defs>
</svg>
"##;

#[test]
fn figma_sample() {
    let d = read(FIGMA);
    assert!(matches!(d.units.source, UnitSource::Assumed(_)));
    assert!((d.units.mm_per_unit - 25.4 / 96.0).abs() < 1e-12);
    assert_eq!(d.shapes.len(), 2);
    let ring = &d.shapes[0];
    assert_eq!(ring.style.fill, Some(FillRule::EvenOdd));
    assert_eq!(ring.style.color, Some([0x1e, 0x1e, 0x1e]));
    assert_eq!(ring.contours.len(), 2);
    for c in &ring.contours {
        assert_eq!(c.segs.len(), 4);
        assert!(c.closed);
    }
    // A pill: rx = 1 is half the width, so the horizontal sides vanish.
    let pill = &d.shapes[1].contours[0];
    assert_eq!(pill.segs.len(), 6);
    assert_chained(pill);
    assert_eq!(d.layers[0].name, "0");
}

const MATPLOTLIB: &str = r##"<?xml version="1.0" encoding="utf-8" standalone="no"?>
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN"
  "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
<svg xmlns:xlink="http://www.w3.org/1999/xlink" width="460.8pt" height="345.6pt" viewBox="0 0 460.8 345.6" xmlns="http://www.w3.org/2000/svg" version="1.1">
 <metadata>
  <rdf:RDF xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:cc="http://creativecommons.org/ns#" xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
   <cc:Work>
    <dc:type rdf:resource="http://purl.org/dc/dcmitype/StillImage"/>
    <dc:creator>
     <cc:Agent>
      <dc:title>Matplotlib v3.8.0, https://matplotlib.org/</dc:title>
     </cc:Agent>
    </dc:creator>
   </cc:Work>
  </rdf:RDF>
 </metadata>
 <defs>
  <style type="text/css">*{stroke-linejoin: round; stroke-linecap: butt}</style>
 </defs>
 <g id="figure_1">
  <g id="patch_1">
   <path d="M 0 345.6
L 460.8 345.6
L 460.8 0
L 0 0
z
" style="fill: #ffffff"/>
  </g>
  <g id="axes_1">
   <g id="line2d_1">
    <path d="M 57.6 307.584
L 414.72 38.016
" clip-path="url(#p1)" style="fill: none; stroke: #1f77b4; stroke-width: 1.5; stroke-linecap: square"/>
   </g>
   <g id="xtick_1">
    <g id="line2d_2">
     <defs>
      <path id="m0" d="M 0 0
L 0 3.5
" style="stroke: #000000; stroke-width: 0.8"/>
     </defs>
     <g>
      <use xlink:href="#m0" x="73.832727" y="307.584" style="stroke: #000000; stroke-width: 0.8"/>
     </g>
    </g>
   </g>
   <g id="xtick_2">
    <g id="line2d_3">
     <g>
      <use xlink:href="#m0" x="138.763636" y="307.584" style="stroke: #000000; stroke-width: 0.8"/>
     </g>
    </g>
   </g>
  </g>
 </g>
 <defs>
  <clipPath id="p1">
   <rect x="57.6" y="41.472" width="357.12" height="266.112"/>
  </clipPath>
 </defs>
</svg>
"##;

#[test]
fn matplotlib_sample() {
    let d = read(MATPLOTLIB);
    assert_eq!(d.units.source, UnitSource::Declared("points".into()));
    assert!((d.units.mm_per_unit - 25.4 / 72.0).abs() < 1e-12);
    assert_eq!(
        d.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
        ["figure_1"]
    );
    assert_eq!(d.shapes.len(), 4);
    let bg = &d.shapes[0].contours[0];
    assert!(bg.closed);
    assert_eq!(bg.segs.len(), 4);
    assert_eq!(d.shapes[1].style.color, Some([0x1f, 0x77, 0xb4]));
    assert!(!has_note(&d, "unsupported selectors"));
    let tick = &d.shapes[2].contours[0].segs[0];
    assert_near(tick.start(), p(73.832727, 345.6 - 307.584));
    assert_near(tick.end(), p(73.832727, 345.6 - 307.584 - 3.5));
    assert_eq!(d.shapes[2].source, "path#m0 via use (line 43)");
    assert!(has_note(&d, "clip paths"));
}

// ---------------------------------------------------------------------
// The user's worst-case file (not in the repository)
// ---------------------------------------------------------------------

/// Counts the drawing commands of every `d="..."` in `text`.
fn count_commands(text: &str) -> std::collections::HashMap<char, usize> {
    let mut counts = std::collections::HashMap::new();
    let mut rest = text;
    while let Some(i) = rest.find(" d=\"") {
        let body = &rest[i + 4..];
        let end = body.find('"').unwrap_or(body.len());
        for c in body[..end].chars().filter(|c| c.is_ascii_alphabetic()) {
            *counts.entry(c).or_insert(0) += 1;
        }
        rest = &body[end..];
    }
    counts
}

#[test]
#[ignore = "reads a file from the user's Downloads folder"]
fn worst_case_file() {
    let path = r"C:\Users\jnlx16\Downloads\Pasted-20261009-142442.svg";
    let Ok(bytes) = std::fs::read(path) else {
        eprintln!("{path} not found; skipped");
        return;
    };
    let counts = count_commands(&String::from_utf8_lossy(&bytes));
    let n = |c: char| counts.get(&c).copied().unwrap_or(0);
    let moves = n('M') + n('m');
    let drawn = [
        'L', 'l', 'H', 'h', 'V', 'v', 'C', 'c', 'S', 's', 'Q', 'q', 'T', 't', 'A', 'a',
    ]
    .iter()
    .map(|&c| n(c))
    .sum::<usize>();
    let closes = n('Z') + n('z');
    let mut best = std::time::Duration::MAX;
    let mut d = Drawing::default();
    for _ in 0..5 {
        let t = std::time::Instant::now();
        d = read_svg_bytes(&bytes, &SvgOptions::default(), Progress::NONE).unwrap();
        best = best.min(t.elapsed());
    }
    let contours: usize = d.shapes.iter().map(|s| s.contours.len()).sum();
    let arcs = d
        .shapes
        .iter()
        .flat_map(|s| &s.contours)
        .flat_map(|c| &c.segs)
        .filter(|s| matches!(s, Seg::Arc { .. }))
        .count();
    eprintln!(
        "{} shapes, {contours} contours, {} segments ({arcs} arcs), commands: {counts:?}, best of 5: {best:?}",
        d.shapes.len(),
        d.segment_count()
    );
    assert_eq!(d.shapes.len(), 38);
    assert_eq!(contours, moves);
    assert_eq!(contours, 539);
    // Arcs with a zero radius are lines (the file has two: `A 0.13 0.00`).
    assert!(arcs <= n('A') + n('a') && arcs + 10 >= n('A') + n('a'));
    // Every drawn command is a segment; a Z adds one unless the sub-path
    // is already back at its start.
    assert!(d.segment_count() >= drawn && d.segment_count() <= drawn + closes);
    for c in d.shapes.iter().flat_map(|s| &s.contours) {
        assert!(c.closed);
        for w in c.segs.windows(2) {
            assert!(w[0].end().distance(w[1].start()) < 1e-6, "{w:?}");
        }
    }
    if !cfg!(debug_assertions) {
        assert!(best.as_millis() < 100, "{best:?}");
    }
}

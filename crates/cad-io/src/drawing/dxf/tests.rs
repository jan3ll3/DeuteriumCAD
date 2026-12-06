use super::lex::{Kind, SENTINEL, kind};
use super::*;
use crate::drawing::{Note, UnitSource};
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI};
use std::sync::Mutex;

// ---------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------

fn v(x: f64, y: f64) -> Point2 {
    Point2::new(x, y)
}

fn near(a: Point2, b: Point2) -> bool {
    a.distance(b) <= 1e-9 * (1.0 + a.length().max(b.length()))
}

#[track_caller]
fn assert_near(a: Point2, b: Point2) {
    assert!(near(a, b), "{a:?} != {b:?}");
}

/// DXF text from lines of `code value` (the value is the rest of the
/// line, possibly empty).
fn groups(src: &str) -> String {
    let mut out = String::new();
    for line in src.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (code, value) = line.split_once(' ').unwrap_or((line, ""));
        out.push_str(code);
        out.push('\n');
        out.push_str(value);
        out.push('\n');
    }
    out
}

/// The classic layout: codes right-aligned in three columns, CRLF.
fn column_layout(src: &str) -> String {
    let mut out = String::new();
    for line in src.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (code, value) = line.split_once(' ').unwrap_or((line, ""));
        out.push_str(&format!("{code:>3}\r\n{value}\r\n"));
    }
    out
}

/// An ENTITIES section around `body`.
fn entities(body: &str) -> String {
    groups(&format!("0 SECTION\n2 ENTITIES\n{body}\n0 ENDSEC\n0 EOF"))
}

fn read(text: &str) -> Drawing {
    read_dxf_str(text, &DxfOptions::default(), Progress::NONE).expect("readable DXF")
}

fn read_with(text: &str, opts: &DxfOptions) -> Drawing {
    read_dxf_str(text, opts, Progress::NONE).expect("readable DXF")
}

fn has_note(d: &Drawing, part: &str) -> bool {
    d.notes.iter().any(|n| n.message.contains(part))
}

fn segs(d: &Drawing, shape: usize) -> &[Seg] {
    &d.shapes[shape].contours[0].segs
}

/// Each segment starts where the previous ends (and the last ends at the
/// first's start when closed).
#[track_caller]
fn assert_chained(c: &Contour) {
    for w in c.segs.windows(2) {
        assert_near(w[0].end(), w[1].start());
    }
    if c.closed {
        assert_near(c.segs.last().unwrap().end(), c.segs[0].start());
    }
}

/// The sagitta point of a bulge segment: the arc's middle.
fn bulge_mid(p0: Point2, p1: Point2, b: f64) -> Point2 {
    let d = p1 - p0;
    (p0 + p1) * 0.5 - d.perp().normalize() * (b * d.length() * 0.5)
}

/// Arbitrary axis algorithm, written independently of the reader: OCS
/// point (x, y, z) → world XY.
fn aaa(n: Vec3, p: Vec3) -> Point2 {
    let n = n.normalize();
    let ax = if n.x.abs() < 1.0 / 64.0 && n.y.abs() < 1.0 / 64.0 {
        Vec3::new(n.z, 0.0, -n.x) // Wy × N
    } else {
        Vec3::new(-n.y, n.x, 0.0) // Wz × N
    }
    .normalize();
    let ay = n.cross(ax).normalize();
    let w = ax * p.x + ay * p.y + n * p.z;
    v(w.x, w.y)
}

/// A binary DXF with the same groups as an ASCII one.
fn to_binary(text: &str, two_byte: bool) -> Vec<u8> {
    let mut out = SENTINEL.to_vec();
    let lines: Vec<&str> = text.lines().collect();
    for pair in lines.chunks(2) {
        let code: i32 = pair[0].trim().parse().unwrap();
        let value = pair.get(1).copied().unwrap_or("").trim();
        if two_byte {
            out.extend((code as i16).to_le_bytes());
        } else if code < 255 {
            out.push(code as u8);
        } else {
            out.push(255);
            out.extend((code as i16).to_le_bytes());
        }
        match kind(code).unwrap() {
            Kind::Str => {
                out.extend(value.as_bytes());
                out.push(0);
            }
            Kind::F64 => out.extend(value.parse::<f64>().unwrap().to_le_bytes()),
            Kind::I16 => out.extend(value.parse::<i16>().unwrap().to_le_bytes()),
            Kind::I32 => out.extend(value.parse::<i32>().unwrap().to_le_bytes()),
            Kind::I64 => out.extend(value.parse::<i64>().unwrap().to_le_bytes()),
            Kind::Bool => out.push(value.parse::<u8>().unwrap()),
            Kind::Bin => {
                let bytes: Vec<u8> = (0..value.len() / 2)
                    .map(|i| u8::from_str_radix(&value[2 * i..2 * i + 2], 16).unwrap())
                    .collect();
                out.push(bytes.len() as u8);
                out.extend(bytes);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------
// Entities
// ---------------------------------------------------------------------

#[test]
fn line_point_and_source() {
    let d = read(&entities(
        "0 LINE\n5 1A\n8 Walls\n10 1.5\n20 -2\n30 0\n11 4\n21 2\n31 0\n\
         0 POINT\n8 Marks\n10 7\n20 8\n30 0",
    ));
    assert_eq!(d.format, Format::Dxf);
    assert_eq!(d.shapes.len(), 1);
    let s = &d.shapes[0];
    assert_eq!(s.source, "LINE #1A");
    assert_eq!(d.layers[s.layer].name, "Walls");
    assert!(s.style.stroke && s.style.fill.is_none());
    assert!(!s.contours[0].closed);
    assert_eq!(
        segs(&d, 0),
        &[Seg::Line {
            a: v(1.5, -2.0),
            b: v(4.0, 2.0)
        }]
    );
    assert_eq!(d.points.len(), 1);
    assert_eq!(d.points[0].0, v(7.0, 8.0));
    assert_eq!(d.layers[d.points[0].1].name, "Marks");
}

#[test]
fn source_falls_back_to_the_line_number() {
    let d = read(&entities("0 LINE\n10 0\n20 0\n11 1\n21 0"));
    // Line 1 SECTION, 3 ENTITIES, 5 LINE.
    assert_eq!(d.shapes[0].source, "LINE at line 5");
}

#[test]
fn arcs_and_circles() {
    let d = read(&entities(
        "0 ARC\n10 1\n20 2\n40 3\n50 30\n51 120\n\
         0 ARC\n10 0\n20 0\n40 2\n50 300\n51 60\n\
         0 CIRCLE\n10 0\n20 0\n40 2\n\
         0 ARC\n10 0\n20 0\n40 1\n50 45\n51 45",
    ));
    assert_eq!(d.shapes.len(), 4);
    let a = &segs(&d, 0)[0];
    let pol = |c: Point2, r: f64, deg: f64| c + Vec2::from_angle(deg.to_radians()) * r;
    assert_near(a.at(0.0), pol(v(1.0, 2.0), 3.0, 30.0));
    assert_near(a.at(0.5), pol(v(1.0, 2.0), 3.0, 75.0));
    assert_near(a.at(1.0), pol(v(1.0, 2.0), 3.0, 120.0));
    assert!(!d.shapes[0].contours[0].closed);
    // Through 0°: 300° → 60° is a 120° sweep.
    let b = &segs(&d, 1)[0];
    assert_near(b.at(0.5), v(2.0, 0.0));
    assert_near(b.at(1.0), pol(Point2::ZERO, 2.0, 60.0));
    let c = &segs(&d, 2)[0];
    assert!(c.is_full_ellipse() && d.shapes[2].contours[0].closed);
    // Equal angles: a full circle.
    assert!(segs(&d, 3)[0].is_full_ellipse());
}

#[test]
fn ellipses_full_partial_rotated_and_mirrored() {
    let d = read(&entities(
        "0 ELLIPSE\n10 10\n20 5\n30 0\n11 4\n21 0\n31 0\n40 0.5\n41 0\n42 6.283185307179586\n\
         0 ELLIPSE\n10 0\n20 0\n11 0\n21 3\n40 0.5\n41 1.5707963267948966\n42 3.141592653589793\n\
         0 ELLIPSE\n10 1\n20 1\n11 2\n21 0\n40 0.5\n41 0\n42 1.5707963267948966\n210 0\n220 0\n230 -1",
    ));
    assert_eq!(d.shapes.len(), 3);
    let full = &segs(&d, 0)[0];
    assert!(full.is_full_ellipse() && d.shapes[0].contours[0].closed);
    assert_near(full.at(0.0), v(14.0, 5.0));
    assert_near(full.at(0.25), v(10.0, 7.0));
    // Major axis along +y: P(t) = c + m cos t + ratio·perp(m) sin t.
    let part = &segs(&d, 1)[0];
    assert_near(part.at(0.0), v(-1.5, 0.0));
    assert_near(part.at(1.0), v(0.0, -3.0));
    assert!(!d.shapes[1].contours[0].closed);
    // Extrusion −Z: the minor axis is N × m = (0, −2)·ratio.
    let m = &segs(&d, 2)[0];
    assert_near(m.at(0.0), v(3.0, 1.0));
    assert_near(m.at(1.0), v(1.0, 0.0));
    let s = std::f64::consts::SQRT_2;
    assert_near(m.at(0.5), v(1.0 + s, 1.0 - s / 2.0));
    assert!(d.notes.is_empty(), "{:?}", d.notes);
}

#[test]
fn ellipse_in_a_tilted_plane_is_projected() {
    // N = (0, 0.6, 0.8); m = (3, 0, 0) lies in the plane.
    let d = read(&entities(
        "0 ELLIPSE\n10 1\n20 2\n30 0\n11 3\n21 0\n31 0\n40 0.5\n41 0\n42 3\n210 0\n220 0.6\n230 0.8",
    ));
    let e = &segs(&d, 0)[0];
    let n = Vec3::new(0.0, 0.6, 0.8);
    let m = Vec3::new(3.0, 0.0, 0.0);
    let minor = n.cross(m) * 0.5;
    for i in 0..=8 {
        let u = i as f64 / 8.0;
        let t = 3.0 * u;
        let p = Vec3::new(1.0, 2.0, 0.0) + m * t.cos() + minor * t.sin();
        assert_near(e.at(u), p.truncate());
    }
    assert!(has_note(&d, "projected"));
}

#[test]
fn lwpolyline_bulges_sign_and_major_arcs() {
    let b270 = (270f64.to_radians() / 4.0).tan();
    for b in [1.0, -1.0, 0.25, -0.6, b270, -b270] {
        let d = read(&entities(&format!(
            "0 LWPOLYLINE\n90 2\n70 0\n10 1\n20 2\n42 {b}\n10 5\n20 -1"
        )));
        let s = &segs(&d, 0)[0];
        let (p0, p1) = (v(1.0, 2.0), v(5.0, -1.0));
        assert_near(s.at(0.0), p0);
        assert_near(s.at(1.0), p1);
        assert_near(s.at(0.5), bulge_mid(p0, p1, b));
        match s {
            Seg::Arc { sweep, rx, ry, .. } => {
                assert!((sweep - 4.0 * b.atan()).abs() < 1e-12);
                assert_eq!(rx, ry);
            }
            _ => panic!("{s:?}"),
        }
    }
    // The 270° arc really is a major arc.
    let d = read(&entities(&format!(
        "0 LWPOLYLINE\n90 2\n10 0\n20 0\n42 {b270}\n10 2\n20 0"
    )));
    assert!(matches!(segs(&d, 0)[0], Seg::Arc { sweep, .. } if (sweep - 1.5 * PI).abs() < 1e-12));
}

#[test]
fn lwpolyline_closed_repeated_vertex_and_widths() {
    let d = read(&entities(
        "0 LWPOLYLINE\n90 4\n70 1\n43 0.5\n10 0\n20 0\n10 4\n20 0\n42 1\n10 4\n20 2\n10 0\n20 2\n\
         0 LWPOLYLINE\n90 5\n70 1\n10 0\n20 0\n10 1\n20 0\n10 1\n20 1\n10 0\n20 1\n10 0\n20 0\n\
         0 LWPOLYLINE\n90 1\n10 3\n20 3",
    ));
    assert_eq!(d.shapes.len(), 2);
    let c = &d.shapes[0].contours[0];
    assert!(c.closed);
    assert_eq!(c.segs.len(), 4);
    assert_chained(c);
    assert_near(c.segs[1].at(0.5), v(5.0, 1.0));
    let c = &d.shapes[1].contours[0];
    assert!(c.closed);
    assert_eq!(c.segs.len(), 4, "the repeated closing vertex adds nothing");
    assert_chained(c);
    assert!(has_note(&d, "widths are ignored"));
    assert!(has_note(&d, "fewer than two"));
}

#[test]
fn ocs_minus_z_mirrors_arcs_circles_polylines() {
    let d = read(&entities(
        "0 ARC\n10 5\n20 0\n30 0\n40 1\n50 0\n51 90\n210 0\n220 0\n230 -1\n\
         0 CIRCLE\n10 2\n20 3\n40 1\n230 -1\n\
         0 LWPOLYLINE\n90 2\n10 1\n20 0\n42 1\n10 3\n20 0\n230 -1",
    ));
    let a = &segs(&d, 0)[0];
    assert_near(a.at(0.0), v(-6.0, 0.0));
    assert_near(a.at(1.0), v(-5.0, 1.0));
    assert_near(a.at(0.5), v(-5.0 - FRAC_1_SQRT_2, FRAC_1_SQRT_2));
    match a {
        Seg::Arc {
            c,
            rx,
            ry,
            rot,
            sweep,
            ..
        } => {
            assert_near(*c, v(-5.0, 0.0));
            assert_eq!((*rx, *ry, *rot), (1.0, 1.0, 0.0));
            assert!(*sweep < 0.0, "mirrored arcs run clockwise");
        }
        _ => panic!(),
    }
    let c = &segs(&d, 1)[0];
    assert_near(c.at(0.25), v(-2.0, 4.0));
    let p = &segs(&d, 2)[0];
    assert_near(p.at(0.0), v(-1.0, 0.0));
    assert_near(p.at(1.0), v(-3.0, 0.0));
    assert_near(p.at(0.5), v(-2.0, -1.0));
    assert!(d.notes.is_empty(), "{:?}", d.notes);
}

#[test]
fn ocs_arbitrary_axis_projection() {
    // Arbitrary extrusions (both branches of the algorithm), circle and
    // arc with elevation.
    for n in [
        Vec3::new(0.6, 0.0, 0.8),
        Vec3::new(0.01, -0.005, 1.0),
        Vec3::new(0.0, -0.6, -0.8),
    ] {
        let d = read(&entities(&format!(
            "0 ARC\n10 1\n20 2\n30 3\n40 1.5\n50 10\n51 200\n210 {}\n220 {}\n230 {}",
            n.x, n.y, n.z
        )));
        let a = &segs(&d, 0)[0];
        for i in 0..=8 {
            let u = i as f64 / 8.0;
            let t = (10.0 + 190.0 * u).to_radians();
            let ocs = Vec3::new(1.0 + 1.5 * t.cos(), 2.0 + 1.5 * t.sin(), 3.0);
            assert_near(a.at(u), aaa(n, ocs));
        }
        assert!(has_note(&d, "projected"));
    }
    // Edge-on: skipped with a note.
    let d = read(&entities("0 CIRCLE\n10 0\n20 0\n40 1\n210 1\n220 0\n230 0"));
    assert!(d.shapes.is_empty() && has_note(&d, "edge-on"));
}

#[test]
fn solids_traces_and_faces() {
    let d = read(&entities(
        "0 SOLID\n10 0\n20 0\n11 4\n21 0\n12 0\n22 3\n13 4\n23 3\n\
         0 TRACE\n10 0\n20 0\n11 4\n21 0\n12 2\n22 3\n13 2\n23 3\n\
         0 SOLID\n10 0\n20 0\n11 4\n21 0\n12 0\n22 3\n13 4\n23 3\n230 -1",
    ));
    let c = &d.shapes[0].contours[0];
    assert!(c.closed && c.segs.len() == 4);
    let corners: Vec<Point2> = c.segs.iter().map(Seg::start).collect();
    assert_eq!(
        corners,
        vec![v(0.0, 0.0), v(4.0, 0.0), v(4.0, 3.0), v(0.0, 3.0)]
    );
    assert_eq!(d.shapes[0].style.fill, Some(FillRule::NonZero));
    assert_eq!(d.shapes[1].contours[0].segs.len(), 3);
    assert_eq!(d.shapes[2].contours[0].segs[1].start(), v(-4.0, 0.0));
}

// ---------------------------------------------------------------------
// POLYLINE
// ---------------------------------------------------------------------

#[test]
fn r12_polylines() {
    let d = read(&entities(
        "0 POLYLINE\n8 0\n66 1\n10 0\n20 0\n30 0\n70 1\n\
         0 VERTEX\n8 0\n10 0\n20 0\n30 0\n\
         0 VERTEX\n8 0\n10 10\n20 0\n42 1\n\
         0 VERTEX\n8 0\n10 10\n20 10\n\
         0 VERTEX\n8 0\n10 0\n20 10\n\
         0 SEQEND\n8 0\n\
         0 POLYLINE\n66 1\n70 8\n\
         0 VERTEX\n10 0\n20 0\n30 0\n70 32\n\
         0 VERTEX\n10 1\n20 1\n30 5\n70 32\n\
         0 SEQEND\n\
         0 POLYLINE\n66 1\n70 64\n71 3\n72 1\n\
         0 VERTEX\n10 0\n20 0\n70 192\n\
         0 SEQEND\n\
         0 LINE\n10 0\n20 0\n11 1\n21 1",
    ));
    assert_eq!(d.shapes.len(), 3);
    let c = &d.shapes[0].contours[0];
    assert!(c.closed && c.segs.len() == 4);
    assert_chained(c);
    assert_near(c.segs[1].at(0.5), v(15.0, 5.0));
    let c3 = &d.shapes[1].contours[0];
    assert_eq!(
        c3.segs,
        vec![Seg::Line {
            a: v(0.0, 0.0),
            b: v(1.0, 1.0)
        }]
    );
    assert!(has_note(&d, "3D polylines were projected"));
    assert!(has_note(&d, "polyface"));
    assert!(matches!(d.shapes[2].contours[0].segs[0], Seg::Line { .. }));
}

#[test]
fn spline_fit_polylines_use_the_fitted_vertices() {
    let d = read(&entities(
        "0 POLYLINE\n66 1\n70 4\n75 6\n\
         0 VERTEX\n10 0\n20 0\n70 16\n0 VERTEX\n10 1\n20 2\n70 16\n\
         0 VERTEX\n10 3\n20 2\n70 16\n0 VERTEX\n10 4\n20 0\n70 16\n\
         0 VERTEX\n10 0\n20 0\n70 8\n0 VERTEX\n10 1\n20 1.2\n70 8\n\
         0 VERTEX\n10 2\n20 1.5\n70 8\n0 VERTEX\n10 3\n20 1.2\n70 8\n0 VERTEX\n10 4\n20 0\n70 8\n\
         0 SEQEND\n\
         0 POLYLINE\n66 1\n70 4\n75 6\n\
         0 VERTEX\n10 0\n20 0\n70 16\n0 VERTEX\n10 1\n20 2\n70 16\n\
         0 VERTEX\n10 3\n20 2\n70 16\n0 VERTEX\n10 4\n20 0\n70 16\n\
         0 SEQEND",
    ));
    let fit = &d.shapes[0].contours[0].segs;
    assert_eq!(fit.len(), 4);
    assert_eq!(fit[1].start(), v(1.0, 1.2));
    match &d.shapes[1].contours[0].segs[0] {
        s @ Seg::Nurbs { degree, ctrl, .. } => {
            assert_eq!((*degree, ctrl.len()), (3, 4));
            assert_near(s.at(0.0), v(0.0, 0.0));
            assert_near(s.at(1.0), v(4.0, 0.0));
            assert_near(s.at(0.5), v(2.0, 1.5));
        }
        s => panic!("{s:?}"),
    }
}

// ---------------------------------------------------------------------
// SPLINE
// ---------------------------------------------------------------------

#[test]
fn rational_spline_is_an_exact_quarter_circle() {
    let w = FRAC_1_SQRT_2;
    let d = read(&entities(&format!(
        "0 SPLINE\n5 S1\n100 AcDbSpline\n70 12\n71 2\n72 6\n73 3\n74 0\n\
         40 0\n40 0\n40 0\n40 1\n40 1\n40 1\n41 1\n41 {w}\n41 1\n\
         10 1\n20 0\n30 0\n10 1\n20 1\n30 0\n10 0\n20 1\n30 0"
    )));
    let s = &segs(&d, 0)[0];
    for i in 0..=16 {
        let p = s.at(i as f64 / 16.0);
        assert!((p.length() - 1.0).abs() < 1e-12, "{p:?}");
    }
    assert!(matches!(s, Seg::Nurbs { weights, .. } if weights.len() == 3));
    // Unit weights are dropped (a plain B-spline).
    let d = read(&entities(
        "0 SPLINE\n70 8\n71 1\n72 4\n73 2\n40 0\n40 0\n40 1\n40 1\n41 1\n41 1\n\
         10 0\n20 0\n10 2\n20 2",
    ));
    assert!(matches!(&segs(&d, 0)[0], Seg::Nurbs { weights, .. } if weights.is_empty()));
    assert_near(segs(&d, 0)[0].at(0.5), v(1.0, 1.0));
}

#[test]
fn spline_knot_sanity() {
    let ctrl = "10 0\n20 0\n10 1\n20 2\n10 3\n20 2\n10 4\n20 0";
    // Too few knots for the degree: degree taken from the knot count
    // (7 knots, 4 points → quadratic).
    let d = read(&entities(&format!(
        "0 SPLINE\n71 3\n72 7\n73 4\n40 0\n40 0\n40 0\n40 0.5\n40 1\n40 1\n40 1\n{ctrl}"
    )));
    assert!(matches!(&segs(&d, 0)[0], Seg::Nurbs { degree: 2, .. }));
    assert!(has_note(&d, "taken from the knots"));
    // Decreasing knots: replaced by a uniform clamped vector.
    let d = read(&entities(&format!(
        "0 SPLINE\n71 3\n72 8\n73 4\n40 0\n40 0\n40 0\n40 0\n40 1\n40 0.5\n40 1\n40 1\n{ctrl}"
    )));
    let s = &segs(&d, 0)[0];
    assert!(has_note(&d, "knot vector invalid"));
    assert_near(s.at(0.0), v(0.0, 0.0));
    assert_near(s.at(1.0), v(4.0, 0.0));
    // No knots at all.
    let d = read(&entities(&format!("0 SPLINE\n71 3\n73 4\n{ctrl}")));
    assert!(matches!(&segs(&d, 0)[0], Seg::Nurbs { knots, .. } if knots.len() == 8));
    // Bad weights are dropped.
    let d = read(&entities(&format!(
        "0 SPLINE\n71 3\n72 8\n73 4\n40 0\n40 0\n40 0\n40 0\n40 1\n40 1\n40 1\n40 1\n\
         41 1\n41 -2\n41 1\n41 1\n{ctrl}"
    )));
    assert!(matches!(&segs(&d, 0)[0], Seg::Nurbs { weights, .. } if weights.is_empty()));
    assert!(has_note(&d, "weights invalid"));
    // Rounding noise in the knots is tolerated silently.
    let d = read(&entities(&format!(
        "0 SPLINE\n71 3\n72 8\n73 4\n40 0\n40 0\n40 0\n40 -1e-17\n40 1\n40 1\n40 1\n40 1\n{ctrl}"
    )));
    assert!(d.notes.is_empty(), "{:?}", d.notes);
}

#[test]
fn fit_point_splines_are_interpolated_through_their_points() {
    let pts = [
        v(0.0, 0.0),
        v(1.0, 1.0),
        v(2.5, 0.0),
        v(3.0, 1.0),
        v(5.0, 2.0),
    ];
    let mut body = String::from("0 SPLINE\n70 8\n71 3\n72 0\n73 0\n74 5\n");
    for p in pts {
        body.push_str(&format!("11 {}\n21 {}\n31 0\n", p.x, p.y));
    }
    let d = read(&entities(&body));
    let s = &segs(&d, 0)[0];
    let total: f64 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
    let mut u = 0.0;
    for k in 0..pts.len() {
        if k > 0 {
            u += pts[k - 1].distance(pts[k]) / total;
        }
        assert!(s.at(u).distance(pts[k]) < 1e-9, "{k}: {:?}", s.at(u));
    }
    assert!(has_note(&d, "interpolated"));
}

#[test]
fn periodic_spline_with_one_knot_per_span_closes() {
    let d = read(&entities(
        "0 SPLINE\n70 11\n71 3\n72 5\n73 4\n40 0\n40 1\n40 2\n40 3\n40 4\n\
         10 0\n20 0\n10 4\n20 0\n10 4\n20 4\n10 0\n20 4",
    ));
    let c = &d.shapes[0].contours[0];
    assert!(c.closed, "{:?}", c.segs);
    let s = &c.segs[0];
    // A uniform cubic loop on a square: symmetric about its centre.
    for i in 0..4 {
        let p = s.at(i as f64 / 8.0);
        let q = s.at(i as f64 / 8.0 + 0.5);
        assert_near(p + q, v(4.0, 4.0));
    }
}

#[test]
fn spline_controls_beat_fit_points_and_3d_is_noted() {
    let d = read(&entities(
        "0 SPLINE\n70 0\n71 1\n72 4\n73 2\n74 2\n40 0\n40 0\n40 1\n40 1\n\
         10 0\n20 0\n30 0\n10 2\n20 0\n30 1\n11 9\n21 9\n11 8\n21 8",
    ));
    assert_near(segs(&d, 0)[0].at(1.0), v(2.0, 0.0));
    assert!(has_note(&d, "3D splines"));
}

// ---------------------------------------------------------------------
// HATCH
// ---------------------------------------------------------------------

const HATCH: &str = "
0 HATCH
5 H1
100 AcDbEntity
8 Fill
100 AcDbHatch
10 0
20 0
30 0
210 0
220 0
230 1
2 SOLID
70 1
71 0
91 5
92 7
72 1
73 1
93 4
10 0
20 0
42 0
10 10
20 0
42 0
10 10
20 10
42 1
10 0
20 10
42 0
97 0
92 1
93 4
72 1
10 2
20 4
11 4
21 4
72 2
10 4
20 3
40 1
50 270
51 90
73 0
72 1
10 4
20 2
11 2
21 2
72 2
10 2
20 3
40 1
50 90
51 270
73 0
97 0
92 1
93 1
72 3
10 20
20 0
11 3
21 0
40 0.5
50 0
51 360
73 1
97 0
92 1
93 3
72 1
10 30
20 0
11 31
21 0
72 1
10 30
20 1
11 30
21 0
72 4
94 2
73 1
74 0
95 6
96 3
40 0
40 0
40 0
40 1
40 1
40 1
10 31
20 0
42 1
10 31
20 1
42 0.7071067811865476
10 30
20 1
42 1
97 0
92 16
93 1
72 3
10 0
20 -10
11 2
21 0
40 0.5
50 45
51 90
73 1
97 1
330 2F
75 1
76 1
98 1
10 5
20 5
";

#[test]
fn hatch_boundaries() {
    let d = read(&entities(HATCH));
    assert_eq!(d.shapes.len(), 1);
    let s = &d.shapes[0];
    assert_eq!(s.style.fill, Some(FillRule::EvenOdd));
    assert!(!s.style.stroke);
    assert_eq!(s.contours.len(), 5);
    for c in &s.contours[..4] {
        assert!(c.closed);
        assert_chained(c);
    }
    // Polyline path with a bulge: the arc bulges out to (5, 15).
    let p = &s.contours[0].segs;
    assert_eq!(p.len(), 4);
    assert_near(p[2].at(0.5), v(5.0, 15.0));
    // Clockwise arc edges (angles stored mirrored).
    let e = &s.contours[1].segs;
    assert_near(e[1].start(), v(4.0, 4.0));
    assert_near(e[1].at(0.5), v(5.0, 3.0));
    assert_near(e[1].end(), v(4.0, 2.0));
    assert_near(e[3].at(0.5), v(1.0, 3.0));
    assert!(s.contours[2].segs[0].is_full_ellipse());
    // The spline edge was written start-to-end against the lines; chaining
    // turned it around, and it is an exact quarter circle.
    let q = &s.contours[3].segs;
    for i in 0..=8 {
        let p = q[2].at(i as f64 / 8.0);
        assert!((p.distance(v(30.0, 0.0)) - 1.0).abs() < 1e-12);
    }
    // Ellipse edges store angles: the 45° edge starts on the 45° ray.
    let e = &s.contours[4].segs[0];
    let a = e.start() - v(0.0, -10.0);
    assert!((a.y.atan2(a.x) - PI / 4.0).abs() < 1e-12, "{a:?}");
    assert_near(e.end(), v(0.0, -9.0));
}

#[test]
fn hatch_spline_fit_data_and_source_counts_are_told_apart() {
    // R2010 writes fit data (97 = 0 here) after a spline edge, then the
    // path's own 97.
    let body = "0 HATCH\n70 0\n91 1\n92 1\n93 2\n\
        72 1\n10 0\n20 0\n11 2\n21 0\n\
        72 4\n94 1\n73 0\n74 0\n95 4\n96 2\n40 0\n40 0\n40 1\n40 1\n10 2\n20 0\n10 0\n20 0\n\
        97 0\n97 0\n75 1\n76 1\n98 0";
    let d = read(&entities(body));
    let c = &d.shapes[0].contours[0];
    assert_eq!(c.segs.len(), 2);
    assert!(d.notes.is_empty(), "{:?}", d.notes);
}

// ---------------------------------------------------------------------
// INSERT
// ---------------------------------------------------------------------

fn blocks(defs: &str, ents: &str) -> String {
    groups(&format!(
        "0 SECTION\n2 BLOCKS\n{defs}\n0 ENDSEC\n0 SECTION\n2 ENTITIES\n{ents}\n0 ENDSEC\n0 EOF"
    ))
}

#[test]
fn insert_places_scales_rotates_and_mirrors() {
    let defs = "0 BLOCK\n2 Tick\n70 0\n10 1\n20 1\n3 Tick\n\
                0 LINE\n8 0\n10 1\n20 1\n11 2\n21 1\n\
                0 ARC\n8 0\n10 1\n20 1\n40 1\n50 0\n51 90\n\
                0 ENDBLK";
    let d = read(&blocks(
        defs,
        "0 INSERT\n5 I1\n2 Tick\n10 10\n20 0\n41 2\n42 2\n50 90\n\
         0 INSERT\n5 I2\n2 TICK\n10 0\n20 0\n41 -1\n\
         0 INSERT\n5 I3\n2 Tick\n10 0\n20 0\n41 3\n42 1\n\
         0 INSERT\n5 I4\n2 Tick\n10 5\n20 0\n230 -1",
    ));
    assert_eq!(d.shapes.len(), 8);
    assert_eq!(d.shapes[0].source, "INSERT #I1 > LINE at line 17");
    // Base (1, 1) to (10, 0), doubled, quarter turn.
    assert_eq!(segs(&d, 0)[0].start(), v(10.0, 0.0));
    assert_near(segs(&d, 0)[0].end(), v(10.0, 2.0));
    assert_near(segs(&d, 1)[0].end(), v(8.0, 0.0));
    // Negative x scale mirrors (block names are case-insensitive).
    assert_near(segs(&d, 2)[0].end(), v(-1.0, 0.0));
    let arc = &segs(&d, 3)[0];
    assert_near(arc.at(1.0), v(0.0, 1.0));
    assert_near(arc.at(0.5), v(-FRAC_1_SQRT_2, FRAC_1_SQRT_2));
    assert!(matches!(arc, Seg::Arc { sweep, .. } if *sweep < 0.0));
    // Non-uniform scale: the arc becomes elliptical, exactly.
    let e = &segs(&d, 5)[0];
    assert_near(e.at(0.0), v(3.0, 0.0));
    assert_near(e.at(0.5), v(3.0 * FRAC_1_SQRT_2, FRAC_1_SQRT_2));
    // Extrusion −Z: the insertion point and the block are mirrored.
    assert_near(segs(&d, 6)[0].start(), v(-5.0, 0.0));
    assert_near(segs(&d, 6)[0].end(), v(-6.0, 0.0));
}

#[test]
fn insert_arrays_nesting_recursion_and_inheritance() {
    let defs = "0 BLOCK\n2 Dot\n10 0\n20 0\n\
                0 CIRCLE\n8 0\n62 0\n10 0\n20 0\n40 0.25\n\
                0 LINE\n8 Fixed\n10 0\n20 0\n11 0.1\n21 0\n\
                0 ENDBLK\n\
                0 BLOCK\n2 Row\n10 0\n20 0\n\
                0 INSERT\n8 0\n62 0\n2 Dot\n10 0\n20 0\n70 3\n44 2\n\
                0 ENDBLK\n\
                0 BLOCK\n2 Loop\n10 0\n20 0\n\
                0 LINE\n10 0\n20 0\n11 1\n21 1\n\
                0 INSERT\n2 Loop\n10 1\n20 0\n\
                0 ENDBLK";
    let d = read(&blocks(
        defs,
        "0 INSERT\n8 Holes\n62 3\n2 Row\n10 100\n20 0\n71 2\n45 10\n50 90\n\
         0 INSERT\n2 Loop\n10 0\n20 0\n\
         0 INSERT\n2 Missing\n10 0\n20 0",
    ));
    // 3 columns × 2 rows of (circle + line), then the loop's line once.
    let circles: Vec<&Shape> = d
        .shapes
        .iter()
        .filter(|s| s.contours[0].segs[0].is_full_ellipse())
        .collect();
    assert_eq!(circles.len(), 6);
    let mut centres: Vec<(i64, i64)> = circles
        .iter()
        .map(|s| match s.contours[0].segs[0] {
            Seg::Arc { c, .. } => (c.x.round() as i64, c.y.round() as i64),
            _ => unreachable!(),
        })
        .collect();
    centres.sort();
    // Rotated a quarter turn: columns go up, rows go left.
    assert_eq!(
        centres,
        vec![(90, 0), (90, 2), (90, 4), (100, 0), (100, 2), (100, 4)]
    );
    // Layer 0 inherits the reference's layer; BYBLOCK its colour.
    for s in &circles {
        assert_eq!(d.layers[s.layer].name, "Holes");
        assert_eq!(s.style.color, Some([0, 255, 0]));
    }
    let fixed = d
        .shapes
        .iter()
        .filter(|s| d.layers[s.layer].name == "Fixed")
        .count();
    assert_eq!(fixed, 6);
    assert!(has_note(&d, "recursive block references"));
    assert!(has_note(&d, "undefined blocks"));
    assert_eq!(d.shapes.len(), 13);
}

#[test]
fn huge_arrays_and_deep_nesting_are_bounded() {
    let d = read(&blocks(
        "0 BLOCK\n2 B\n10 0\n20 0\n0 POINT\n10 0\n20 0\n0 ENDBLK",
        "0 INSERT\n2 B\n70 30000\n71 30000\n44 1\n45 1",
    ));
    assert_eq!(d.points.len(), 90_000);
    assert!(has_note(&d, "arrays were cut"));
    let opts = DxfOptions {
        max_shapes: 10,
        ..Default::default()
    };
    let d = read_with(
        &blocks(
            "0 BLOCK\n2 B\n10 0\n20 0\n0 LINE\n10 0\n20 0\n11 1\n21 0\n0 ENDBLK",
            "0 INSERT\n2 B\n70 100\n44 1",
        ),
        &opts,
    );
    assert_eq!(d.shapes.len(), 10);
    assert!(has_note(&d, "more than 10 shapes"));
}

#[test]
fn dimension_blocks_are_optional() {
    let src = blocks(
        "0 BLOCK\n2 *D1\n70 1\n10 0\n20 0\n0 LINE\n10 0\n20 0\n11 5\n21 0\n0 ENDBLK",
        "0 DIMENSION\n2 *D1\n10 0\n20 0\n70 32",
    );
    let d = read(&src);
    assert!(d.shapes.is_empty() && has_note(&d, "dimensions are not imported"));
    let d = read_with(
        &src,
        &DxfOptions {
            dimension_geometry: true,
            ..Default::default()
        },
    );
    assert_eq!(d.shapes.len(), 1);
}

// ---------------------------------------------------------------------
// Header, tables, notes
// ---------------------------------------------------------------------

fn with_header(vars: &str) -> String {
    groups(&format!(
        "0 SECTION\n2 HEADER\n{vars}\n0 ENDSEC\n0 SECTION\n2 ENTITIES\n\
         0 LINE\n10 0\n20 0\n11 1\n21 0\n0 ENDSEC\n0 EOF"
    ))
}

#[test]
fn units_from_the_header() {
    let u = |vars: &str| read(&with_header(vars)).units;
    let inch = u("9 $ACADVER\n1 AC1015\n9 $INSUNITS\n70 1");
    assert_eq!(inch.mm_per_unit, 25.4);
    assert_eq!(inch.source, UnitSource::Declared("inches".into()));
    assert_eq!(u("9 $INSUNITS\n70 2").mm_per_unit, 304.8);
    assert_eq!(u("9 $INSUNITS\n70 5").mm_per_unit, 10.0);
    assert_eq!(u("9 $INSUNITS\n70 6").mm_per_unit, 1000.0);
    assert!((u("9 $INSUNITS\n70 8").mm_per_unit - 25.4e-6).abs() < 1e-18);
    assert!((u("9 $INSUNITS\n70 21").mm_per_unit - 304.800_609_6).abs() < 1e-6);
    let unitless_imperial = u("9 $INSUNITS\n70 0\n9 $MEASUREMENT\n70 0");
    assert_eq!(unitless_imperial.mm_per_unit, 25.4);
    assert!(matches!(unitless_imperial.source, UnitSource::Assumed(_)));
    let unitless_metric = u("9 $MEASUREMENT\n70 1\n9 $INSUNITS\n70 0");
    assert_eq!(unitless_metric.mm_per_unit, 1.0);
    assert!(matches!(unitless_metric.source, UnitSource::Assumed(_)));
    assert_eq!(u("9 $HANDSEED\n5 FFFF"), Units::default());
    let d = read(&with_header("9 $INSUNITS\n70 99"));
    assert_eq!(d.units, Units::default());
    assert!(has_note(&d, "unknown $INSUNITS"));
    // No header at all.
    assert_eq!(
        read(&entities("0 POINT\n10 0\n20 0")).units,
        Units::default()
    );
}

#[test]
fn layers_colours_frozen_and_off() {
    let d = read(&groups(
        "0 SECTION\n2 TABLES\n0 TABLE\n2 LTYPE\n70 1\n0 LTYPE\n2 CONTINUOUS\n70 0\n0 ENDTAB\n\
         0 TABLE\n2 LAYER\n70 4\n\
         0 LAYER\n2 Visible\n70 0\n62 1\n\
         0 LAYER\n2 Frozen\n70 1\n62 3\n\
         0 LAYER\n2 Off\n70 0\n62 -5\n\
         0 LAYER\n2 TC\n70 0\n62 7\n420 1193046\n\
         0 ENDTAB\n0 ENDSEC\n\
         0 SECTION\n2 ENTITIES\n\
         0 LINE\n8 Visible\n10 0\n20 0\n11 1\n21 0\n\
         0 LINE\n8 Frozen\n62 2\n10 0\n20 0\n11 1\n21 0\n\
         0 LINE\n8 off\n10 0\n20 0\n11 1\n21 0\n\
         0 LINE\n8 TC\n62 256\n10 0\n20 0\n11 1\n21 0\n\
         0 LINE\n8 New\n420 255\n10 0\n20 0\n11 1\n21 0\n\
         0 LINE\n8 New\n62 254\n10 0\n20 0\n11 1\n21 0\n\
         0 ENDSEC\n0 EOF",
    ));
    let layer = |name: &str| d.layers.iter().find(|l| l.name == name).unwrap();
    assert!(layer("Visible").visible);
    assert!(!layer("Frozen").visible);
    assert!(!layer("Off").visible);
    assert_eq!(layer("Off").color, Some([0, 0, 255]));
    assert_eq!(layer("TC").color, Some([0x12, 0x34, 0x56]));
    assert!(layer("New").visible && layer("New").color.is_none());
    let colors: Vec<Option<[u8; 3]>> = d.shapes.iter().map(|s| s.style.color).collect();
    assert_eq!(
        colors,
        vec![
            Some([255, 0, 0]),
            Some([255, 255, 0]),
            Some([0, 0, 255]),
            Some([0x12, 0x34, 0x56]),
            Some([0, 0, 255]),
            Some([214, 214, 214]),
        ]
    );
    assert_eq!(d.layers[d.shapes[2].layer].name, "Off");
    assert_eq!(d.layers.len(), 5);
}

#[test]
fn aci_palette() {
    assert_eq!(aci_rgb(1), Some([255, 0, 0]));
    assert_eq!(aci_rgb(7), Some([255, 255, 255]));
    assert_eq!(aci_rgb(10), Some([255, 0, 0]));
    assert_eq!(aci_rgb(11), Some([255, 170, 170]));
    assert_eq!(aci_rgb(50), Some([255, 255, 0]));
    assert_eq!(aci_rgb(170), Some([0, 0, 255]));
    assert_eq!(aci_rgb(250), Some([51, 51, 51]));
    assert_eq!(aci_rgb(0), None);
    assert_eq!(aci_rgb(256), None);
    for i in 1..=255 {
        assert!(aci_rgb(i).is_some());
    }
}

#[test]
fn skipped_content_is_noted() {
    let d = read(&entities(
        "0 TEXT\n5 T1\n10 0\n20 0\n40 2\n1 Hello\n\
         0 MTEXT\n10 0\n20 0\n1 World\n\
         0 DIMENSION\n10 0\n20 0\n\
         0 3DSOLID\n1 solid data\n\
         0 REGION\n\
         0 LEADER\n\
         0 XLINE\n\
         0 WEIRDTHING\n\
         0 LINE\n67 1\n10 0\n20 0\n11 1\n21 0\n\
         0 LINE\n60 1\n10 0\n20 0\n11 1\n21 0\n\
         0 LINE\n10 0\n20 0\n11 0\n21 0\n\
         0 CIRCLE\n10 0\n20 0\n40 -1",
    ));
    assert!(d.shapes.is_empty());
    for part in [
        "text is not imported",
        "dimensions",
        "3DSOLID entities (embedded solid",
        "REGION entities (embedded solid",
        "LEADER annotations",
        "XLINE",
        "unsupported WEIRDTHING",
        "paper-space",
        "invisible",
        "zero-length",
        "positive radius",
        "no importable geometry",
    ] {
        assert!(has_note(&d, part), "{part}: {:?}", d.notes);
    }
    let text = d.notes.iter().find(|n| n.message.contains("text")).unwrap();
    assert_eq!((text.count, text.source.as_str()), (2, "TEXT #T1"));
    let d = read_with(
        &entities("0 LINE\n67 1\n10 0\n20 0\n11 1\n21 0"),
        &DxfOptions {
            paper_space: true,
            ..Default::default()
        },
    );
    assert_eq!(d.shapes.len(), 1);
}

#[test]
fn duplicate_handles_and_out_of_range_values() {
    let d = read(&entities(
        "0 LINE\n5 A\n10 0\n20 0\n11 1\n21 0\n\
         0 LINE\n5 A\n10 0\n20 0\n11 2\n21 0\n\
         0 LINE\n10 1e300\n20 0\n11 1\n21 0\n\
         0 LINE\n10 nan\n20 0\n11 1\n21 0\n\
         0 CIRCLE\n10 0\n20 0\n40 1e200",
    ));
    assert!(has_note(&d, "duplicate entity handles"));
    assert!(has_note(&d, "out-of-range"));
    // NaN reads as missing (0): the line still exists.
    assert_eq!(d.shapes.len(), 3);
}

// ---------------------------------------------------------------------
// Structure and encodings
// ---------------------------------------------------------------------

#[test]
fn structure_tolerance() {
    let want = |d: &Drawing| {
        assert_eq!(d.shapes.len(), 2, "{:?}", d.notes);
        assert_eq!(segs(d, 1)[0].end(), v(3.0, 4.0));
    };
    let body = "0 LINE\n10 0\n20 0\n11 1\n21 0\n0 LINE\n10 0\n20 0\n11 3\n21 4";
    // Only an ENTITIES section, no EOF.
    want(&read(&groups(&format!(
        "0 SECTION\n2 ENTITIES\n{body}\n0 ENDSEC"
    ))));
    // No ENDSEC either.
    want(&read(&groups(&format!("0 SECTION\n2 ENTITIES\n{body}"))));
    // No sections at all.
    want(&read(&groups(body)));
    // Old Mac line endings, padded codes and values, trailing blanks.
    let cr = groups(body)
        .lines()
        .map(|l| format!("  {l}  "))
        .collect::<Vec<_>>()
        .join("\r");
    want(&read(&format!("{cr}\r\r\n\n")));
    // CRLF with a byte order mark and comments.
    let crlf = format!(
        "\u{feff}999\r\nmade by hand\r\n{}",
        groups(body).replace('\n', "\r\n")
    );
    want(&read(&crlf));
    // An unreadable line is skipped to get back in step.
    let broken = groups(body).replacen("10\n0\n20", "10\n0\nxx\n20", 1);
    let d = read(&broken);
    assert_eq!(d.shapes.len(), 2);
    assert!(has_note(&d, "unreadable group code"));
}

#[test]
fn text_encodings() {
    // Windows-1252 bytes (É = 0xC9, € = 0x80) in a pre-2007 file.
    let mut bytes = groups(
        "0 SECTION\n2 HEADER\n9 $DWGCODEPAGE\n3 ANSI_1252\n0 ENDSEC\n0 SECTION\n2 ENTITIES\n\
         0 LINE\n8 Xbauche\n10 0\n20 0\n11 1\n21 0\n0 ENDSEC\n0 EOF",
    )
    .into_bytes();
    let at = bytes.windows(7).position(|w| w == b"Xbauche").unwrap();
    bytes[at] = 0xC9;
    bytes.extend(b"\n");
    let d = read_dxf_bytes(&bytes, &DxfOptions::default(), Progress::NONE).unwrap();
    assert_eq!(d.layers[d.shapes[0].layer].name, "Ébauche");
    assert!(d.notes.is_empty(), "{:?}", d.notes);
    // A different declared code page is mentioned.
    let mut bytes2 = bytes.clone();
    let cp = bytes2.windows(9).position(|w| w == b"ANSI_1252").unwrap();
    bytes2[cp + 8] = b'1';
    let d = read_dxf_bytes(&bytes2, &DxfOptions::default(), Progress::NONE).unwrap();
    assert!(has_note(&d, "ANSI_1251"));
    // \U+ escapes and UTF-8.
    let d = read(&entities(
        "0 LINE\n8 Cote \\U+00E0 r\\U+00E9f\n10 0\n20 0\n11 1\n21 0\n\
         0 LINE\n8 Größe\n10 0\n20 0\n11 1\n21 0",
    ));
    assert_eq!(d.layers[d.shapes[0].layer].name, "Cote à réf");
    assert_eq!(d.layers[d.shapes[1].layer].name, "Größe");
    assert_eq!(lex::decode_1252(&[0x80, 0x9F, 0xFF]), "€Ÿÿ");
}

#[test]
fn not_dxf() {
    let opts = DxfOptions::default();
    let err = |b: &[u8]| read_dxf_bytes(b, &opts, Progress::NONE).unwrap_err();
    assert!(matches!(err(b""), DxfError::NotDxf(_)));
    assert!(matches!(err(b"  \n\r\n"), DxfError::NotDxf(_)));
    assert!(matches!(err(b"AC1027\0\0\0\0garbage"), DxfError::NotDxf(m) if m.contains("DWG")));
    assert!(matches!(
        err(b"<svg xmlns='x'><path d='M0 0'/></svg>"),
        DxfError::NotDxf(_)
    ));
    assert!(matches!(err(&[0u8; 64]), DxfError::NotDxf(_)));
    // A structure with nothing importable is still a drawing.
    let d = read(&groups("0 SECTION\n2 ENTITIES\n0 ENDSEC\n0 EOF"));
    assert!(d.shapes.is_empty() && has_note(&d, "no importable geometry"));
    assert_eq!(d.layers.len(), 1);
}

#[test]
fn progress_is_reported_and_cancellation_stops() {
    let src = big_drawing(3000);
    let seen = Mutex::new(Vec::<f32>::new());
    let cb = |f: f32| {
        seen.lock().unwrap().push(f);
        true
    };
    let d = read_dxf_str(&src, &DxfOptions::default(), Progress::new(&cb)).unwrap();
    assert_eq!(d.shapes.len(), 3000);
    let seen = seen.into_inner().unwrap();
    assert!(seen.len() > 3);
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "{seen:?}");
    assert_eq!(*seen.last().unwrap(), 1.0);
    let cancel = |f: f32| f < 0.5;
    let r = read_dxf_str(&src, &DxfOptions::default(), Progress::new(&cancel));
    assert_eq!(r.unwrap_err(), DxfError::Cancelled);
}

fn big_drawing(n: usize) -> String {
    let mut body = String::new();
    for i in 0..n {
        body.push_str(&format!(
            "0 LWPOLYLINE\n5 {:X}\n8 L{}\n90 3\n70 1\n10 {i}\n20 0\n10 {i}.5\n20 1\n42 0.3\n10 {i}\n20 1\n",
            i + 16,
            i % 7
        ));
    }
    entities(&body)
}

// ---------------------------------------------------------------------
// Binary
// ---------------------------------------------------------------------

/// A drawing touching most of the reader.
fn mixed() -> String {
    let w = FRAC_1_SQRT_2;
    groups(&format!(
        "0 SECTION\n2 HEADER\n9 $ACADVER\n1 AC1015\n9 $INSUNITS\n70 4\n9 $MEASUREMENT\n70 1\n0 ENDSEC\n\
         0 SECTION\n2 TABLES\n0 TABLE\n2 LAYER\n70 2\n\
         0 LAYER\n5 10\n2 0\n70 0\n62 7\n\
         0 LAYER\n5 11\n2 Cut\n70 0\n62 1\n290 1\n\
         0 ENDTAB\n0 ENDSEC\n\
         0 SECTION\n2 BLOCKS\n\
         0 BLOCK\n5 20\n8 0\n2 Hole\n70 0\n10 0\n20 0\n30 0\n3 Hole\n\
         0 CIRCLE\n5 21\n8 0\n10 0\n20 0\n30 0\n40 2.5\n\
         0 ENDBLK\n5 22\n\
         0 ENDSEC\n\
         0 SECTION\n2 ENTITIES\n\
         0 LINE\n5 30\n100 AcDbEntity\n8 Cut\n100 AcDbLine\n10 0.1\n20 0.2\n30 0\n11 100.3\n21 0.2\n31 0\n\
         0 LWPOLYLINE\n5 31\n8 Cut\n90 3\n70 1\n38 0\n43 0\n10 0\n20 0\n42 0.5\n10 50\n20 0\n10 50\n20 40\n\
         0 ARC\n5 32\n8 Cut\n10 5\n20 5\n30 0\n40 3\n50 10\n51 350\n230 -1\n\
         0 ELLIPSE\n5 33\n8 Cut\n10 20\n20 20\n30 0\n11 5\n21 5\n31 0\n40 0.3\n41 0.5\n42 4\n\
         0 SPLINE\n5 34\n8 Cut\n210 0\n220 0\n230 1\n70 12\n71 2\n72 6\n73 3\n74 0\n\
         40 0\n40 0\n40 0\n40 1\n40 1\n40 1\n41 1\n41 {w}\n41 1\n\
         10 1\n20 0\n30 0\n10 1\n20 1\n30 0\n10 0\n20 1\n30 0\n\
         0 INSERT\n5 35\n8 Cut\n2 Hole\n10 30\n20 30\n30 0\n41 1\n42 1\n43 1\n50 30\n70 2\n71 2\n44 10\n45 10\n\
         0 POINT\n5 36\n8 0\n10 1\n20 1\n30 0\n\
         0 POLYLINE\n5 37\n8 0\n66 1\n10 0\n20 0\n30 0\n70 0\n\
         0 VERTEX\n5 38\n8 0\n10 0\n20 0\n30 0\n42 -0.5\n\
         0 VERTEX\n5 39\n8 0\n10 5\n20 5\n30 0\n\
         0 SEQEND\n5 3A\n8 0\n\
         {}\
         0 ENDSEC\n\
         0 SECTION\n2 OBJECTS\n0 DICTIONARY\n5 C\n330 0\n100 AcDbDictionary\n3 ACAD_GROUP\n350 D\n\
         0 ENDSEC\n0 EOF",
        HATCH.trim_start()
    ))
}

#[test]
fn binary_and_ascii_give_the_same_drawing() {
    let text = mixed();
    let a = read(&text);
    assert_eq!(a.shapes.len(), 11, "{:?}", a.notes);
    assert!(a.notes.is_empty(), "{:?}", a.notes);
    for two_byte in [true, false] {
        let bin = to_binary(&text, two_byte);
        let b = read_dxf_bytes(&bin, &DxfOptions::default(), Progress::NONE).unwrap();
        assert_eq!(a.shapes, b.shapes);
        assert_eq!(a.layers, b.layers);
        assert_eq!(a.points, b.points);
        assert_eq!(a.units, b.units);
        let msgs = |d: &Drawing| {
            d.notes
                .iter()
                .map(|n| n.message.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(msgs(&a), msgs(&b));
    }
}

#[test]
fn binary_sources_and_truncation() {
    let bin = to_binary(
        &groups("0 SECTION\n2 ENTITIES\n0 LINE\n10 0\n20 0\n11 1\n21 0"),
        true,
    );
    let d = read_dxf_bytes(&bin, &DxfOptions::default(), Progress::NONE).unwrap();
    assert_eq!(
        d.shapes[0].source,
        format!("LINE at byte {}", SENTINEL.len() + 2 + 8 + 2 + 9)
    );
    let cut = &bin[..bin.len() - 3];
    let d = read_dxf_bytes(cut, &DxfOptions::default(), Progress::NONE).unwrap();
    assert!(has_note(&d, "ends in the middle"));
}

// ---------------------------------------------------------------------
// Fuzzing
// ---------------------------------------------------------------------

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn no_panic(bytes: &[u8]) {
    let opts = DxfOptions {
        max_shapes: 10_000,
        ..Default::default()
    };
    if let Ok(d) = read_dxf_bytes(bytes, &opts, Progress::NONE) {
        for s in &d.shapes {
            for c in &s.contours {
                for seg in &c.segs {
                    let _ = seg.at(0.5);
                    let _ = seg.bounds();
                }
            }
            assert!(s.layer < d.layers.len());
        }
        assert!(!d.layers.is_empty());
    }
}

#[test]
fn fuzz_truncation() {
    let text = mixed();
    let bytes = text.as_bytes();
    for n in (0..bytes.len()).step_by(3) {
        no_panic(&bytes[..n]);
    }
    let bin = to_binary(&text, true);
    for n in 0..bin.len() {
        no_panic(&bin[..n]);
    }
    let bin = to_binary(&text, false);
    for n in (0..bin.len()).step_by(2) {
        no_panic(&bin[..n]);
    }
}

#[test]
fn fuzz_mutations() {
    let mut rng = Lcg(0x5EED);
    let text = mixed();
    let lines: Vec<&str> = text.lines().collect();
    let odd_values = [
        "-1",
        "0",
        "1e308",
        "-1e308",
        "nan",
        "inf",
        "99999999999",
        "-32768",
        "1.5",
        "",
        "abc",
        "360",
        "1e-320",
        "2147483647",
        "*D1",
        "Hole",
    ];
    for _ in 0..400 {
        let mut l: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
        for _ in 0..1 + rng.below(6) {
            let i = rng.below(l.len());
            let new = match rng.below(5) {
                0 => odd_values[rng.below(odd_values.len())].to_string(),
                1 => format!("{}", rng.below(1100)),
                2 => String::new(),
                3 => {
                    l.remove(i);
                    continue;
                }
                _ => l[rng.below(l.len())].clone(),
            };
            l[i] = new;
        }
        no_panic(l.join("\n").as_bytes());
    }
    let bin = to_binary(&text, true);
    for _ in 0..400 {
        let mut b = bin.clone();
        for _ in 0..1 + rng.below(8) {
            let i = rng.below(b.len());
            b[i] = rng.next() as u8;
        }
        no_panic(&b);
    }
    for _ in 0..200 {
        let n = rng.below(400);
        let mut b: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
        if rng.below(2) == 0 {
            let mut s = SENTINEL.to_vec();
            s.append(&mut b);
            b = s;
        }
        no_panic(&b);
    }
    // Random group soup: every code with every odd value.
    let mut soup = String::new();
    for _ in 0..3000 {
        let code = [
            0, 2, 5, 8, 10, 20, 40, 42, 50, 62, 70, 71, 72, 73, 90, 91, 92, 93, 94, 95, 96, 97,
        ][rng.below(22)];
        let val = if code == 0 {
            [
                "LINE",
                "HATCH",
                "SPLINE",
                "INSERT",
                "POLYLINE",
                "VERTEX",
                "LWPOLYLINE",
                "BLOCK",
                "ENDBLK",
                "ELLIPSE",
                "ARC",
            ][rng.below(11)]
            .to_string()
        } else {
            odd_values[rng.below(odd_values.len())].to_string()
        };
        soup.push_str(&format!("{code}\n{val}\n"));
    }
    no_panic(soup.as_bytes());
}

// ---------------------------------------------------------------------
// Exporter fixtures
// ---------------------------------------------------------------------

/// R12: POLYLINE/VERTEX, blocks, no $INSUNITS.
const R12_FILE: &str = "
0 SECTION
2 HEADER
9 $ACADVER
1 AC1009
9 $INSBASE
10 0.0
20 0.0
30 0.0
9 $EXTMIN
10 -5.0
20 -5.0
30 0.0
0 ENDSEC
0 SECTION
2 TABLES
0 TABLE
2 LTYPE
70 1
0 LTYPE
2 CONTINUOUS
70 64
3 Solid line
72 65
73 0
40 0.0
0 ENDTAB
0 TABLE
2 LAYER
70 2
0 LAYER
2 0
70 0
62 7
6 CONTINUOUS
0 LAYER
2 OUTLINE
70 64
62 4
6 CONTINUOUS
0 ENDTAB
0 ENDSEC
0 SECTION
2 BLOCKS
0 BLOCK
8 0
2 $MODEL_SPACE
70 0
10 0.0
20 0.0
30 0.0
3 $MODEL_SPACE
0 ENDBLK
8 0
0 BLOCK
8 0
2 BOLT
70 0
10 0.0
20 0.0
30 0.0
3 BOLT
0 CIRCLE
8 0
10 0.0
20 0.0
30 0.0
40 3.0
0 POLYLINE
8 0
66 1
10 0.0
20 0.0
30 0.0
70 1
0 VERTEX
8 0
10 -2.0
20 0.0
30 0.0
42 1.0
0 VERTEX
8 0
10 2.0
20 0.0
30 0.0
42 1.0
0 SEQEND
8 0
0 ENDBLK
8 0
0 ENDSEC
0 SECTION
2 ENTITIES
0 POLYLINE
8 OUTLINE
66 1
10 0.0
20 0.0
30 0.0
70 1
0 VERTEX
8 OUTLINE
10 0.0
20 0.0
30 0.0
0 VERTEX
8 OUTLINE
10 100.0
20 0.0
30 0.0
42 0.414213562373095
0 VERTEX
8 OUTLINE
10 120.0
20 20.0
30 0.0
0 VERTEX
8 OUTLINE
10 120.0
20 60.0
30 0.0
0 VERTEX
8 OUTLINE
10 0.0
20 60.0
30 0.0
0 SEQEND
8 OUTLINE
0 INSERT
8 OUTLINE
2 BOLT
10 20.0
20 20.0
30 0.0
0 INSERT
8 OUTLINE
2 BOLT
10 100.0
20 40.0
30 0.0
41 1.5
42 1.5
43 1.5
0 ENDSEC
0 EOF
";

#[test]
fn r12_polylines_blocks_and_default_units() {
    let d = read(&column_layout(R12_FILE));
    assert_eq!(d.units, Units::default());
    assert_eq!(d.shapes.len(), 5);
    let outline = &d.shapes[0].contours[0];
    assert!(outline.closed && outline.segs.len() == 5);
    assert_chained(outline);
    // A 90° fillet from (100, 0) to (120, 20) around (100, 20).
    assert!(matches!(outline.segs[1], Seg::Arc { c, .. } if near(c, v(100.0, 20.0))));
    // Block contents on layer 0 land on the reference's layer, cyan.
    for s in &d.shapes[1..] {
        assert_eq!(d.layers[s.layer].name, "OUTLINE");
        assert_eq!(s.style.color, Some([0, 255, 255]));
    }
    assert!(
        matches!(segs(&d, 3)[0], Seg::Arc { c, rx, .. } if near(c, v(100.0, 40.0)) && rx == 4.5)
    );
    let slot = &d.shapes[2].contours[0];
    assert!(slot.closed && slot.segs.len() == 2);
    assert_chained(slot);
    assert!(d.notes.is_empty(), "{:?}", d.notes);
}

/// R2000+: subclass markers, handles, owners, LWPOLYLINE,
/// ELLIPSE, OBJECTS.
const R2000_FILE: &str = "
0 SECTION
2 HEADER
9 $ACADVER
1 AC1015
9 $DWGCODEPAGE
3 ANSI_1252
9 $INSUNITS
70 4
9 $MEASUREMENT
70 1
0 ENDSEC
0 SECTION
2 CLASSES
0 CLASS
1 ACDBDICTIONARYWDFLT
2 AcDbDictionaryWithDefault
3 ObjectDBX Classes
90 0
280 0
281 0
0 ENDSEC
0 SECTION
2 TABLES
0 TABLE
2 LAYER
5 2
330 0
100 AcDbSymbolTable
70 2
0 LAYER
5 10
330 2
100 AcDbSymbolTableRecord
100 AcDbLayerTableRecord
2 0
70 0
62 7
6 Continuous
370 -3
390 F
0 LAYER
5 40
330 2
100 AcDbSymbolTableRecord
100 AcDbLayerTableRecord
2 Profile
70 0
62 30
6 Continuous
370 -3
390 F
0 ENDTAB
0 TABLE
2 BLOCK_RECORD
5 1
330 0
100 AcDbSymbolTable
70 1
0 BLOCK_RECORD
5 1F
330 1
100 AcDbSymbolTableRecord
100 AcDbBlockTableRecord
2 *Model_Space
0 ENDTAB
0 ENDSEC
0 SECTION
2 BLOCKS
0 BLOCK
5 20
330 1F
100 AcDbEntity
8 0
100 AcDbBlockBegin
2 *Model_Space
70 0
10 0.0
20 0.0
30 0.0
3 *Model_Space
1
0 ENDBLK
5 21
330 1F
100 AcDbEntity
8 0
100 AcDbBlockEnd
0 ENDSEC
0 SECTION
2 ENTITIES
0 LWPOLYLINE
5 4A
330 1F
100 AcDbEntity
8 Profile
100 AcDbPolyline
90 4
70 1
43 0.0
10 0.0
20 0.0
10 80.0
20 0.0
42 -0.4142135623730951
10 100.0
20 20.0
10 0.0
20 20.0
0 ELLIPSE
5 4B
330 1F
100 AcDbEntity
8 Profile
100 AcDbEllipse
10 40.0
20 10.0
30 0.0
11 15.0
21 0.0
31 0.0
210 0.0
220 0.0
230 1.0
40 0.4
41 0.0
42 6.283185307179586
0 ENDSEC
0 SECTION
2 OBJECTS
0 DICTIONARY
5 C
330 0
100 AcDbDictionary
281 1
3 ACAD_GROUP
350 D
0 ENDSEC
0 EOF
";

#[test]
fn r2000_lwpolylines_ellipses_and_handles() {
    let d = read(&column_layout(R2000_FILE));
    assert_eq!(d.units.source, UnitSource::Declared("millimetres".into()));
    assert_eq!(d.shapes.len(), 2);
    let p = &d.shapes[0];
    assert_eq!(p.source, "LWPOLYLINE #4A");
    assert_eq!(p.style.color, aci_rgb(30));
    let c = &p.contours[0];
    assert!(c.closed && c.segs.len() == 4);
    assert_chained(c);
    // A clockwise 90° arc from (80, 0) to (100, 20) around (100, 0).
    assert!(
        matches!(c.segs[1], Seg::Arc { c, sweep, .. } if near(c, v(100.0, 0.0)) && sweep < 0.0)
    );
    assert!(d.shapes[1].contours[0].closed);
    assert!(d.notes.is_empty(), "{:?}", d.notes);
}

#[test]
fn r2000_with_explicit_linetype_and_lineweight_groups() {
    // R2000+, explicit linetype/lineweight groups,
    // control-point splines.
    let src = groups(
        "999 DXF writer 0.6.3
0 SECTION
2 HEADER
9 $ACADVER
1 AC1015
9 $HANDSEED
5 20000
9 $INSUNITS
70 4
0 ENDSEC
0 SECTION
2 ENTITIES
0 LINE
5 60
100 AcDbEntity
8 0
6 ByLayer
62 256
370 -1
100 AcDbLine
10 0
20 0
30 0
11 50
21 0
31 0
0 SPLINE
5 61
100 AcDbEntity
8 0
6 ByLayer
62 256
370 -1
100 AcDbSpline
210 0
220 0
230 1
70 8
71 3
72 8
73 4
74 0
42 1e-10
43 1e-10
40 0
40 0
40 0
40 0
40 1
40 1
40 1
40 1
10 50
20 0
30 0
10 60
20 10
30 0
10 40
20 30
30 0
10 50
20 40
30 0
0 ENDSEC
0 EOF",
    );
    let d = read(&src);
    assert_eq!(d.shapes.len(), 2);
    assert_near(segs(&d, 1)[0].start(), v(50.0, 0.0));
    assert_near(segs(&d, 1)[0].end(), v(50.0, 40.0));
    assert!(d.notes.is_empty(), "{:?}", d.notes);
}

#[test]
fn leading_comment_lf_endings_and_long_floats() {
    // A leading 999 comment, LF endings, floats with many
    // digits, an R12-style header with $INSUNITS.
    let src = groups(
        "999 DXF writer 3.26.4.0
0 SECTION
2 HEADER
9 $ACADVER
1 AC1015
9 $INSUNITS
70 1
9 $MEASUREMENT
70 0
0 ENDSEC
0 SECTION
2 ENTITIES
0 ARC
5 30
100 AcDbEntity
8 0
100 AcDbCircle
10 1.0000000000000000
20 1.0000000000000000
30 0.0
40 0.5000000000000000
100 AcDbArc
50 180.0000000000000000
51 0.0
0 CIRCLE
5 31
100 AcDbEntity
8 0
100 AcDbCircle
10 1.0
20 1.0
30 0.0
40 0.125
0 POINT
5 32
100 AcDbEntity
8 0
100 AcDbPoint
10 1.0
20 1.0
30 0.0
0 ENDSEC
0 EOF",
    );
    let d = read(&src);
    assert_eq!(d.units.mm_per_unit, 25.4);
    assert_eq!(d.shapes.len(), 2);
    assert_eq!(d.points.len(), 1);
    let a = &segs(&d, 0)[0];
    assert_near(a.at(0.5), v(1.0, 0.5));
}

#[test]
fn inkscape_r14() {
    // Inkscape's "Desktop Cutting Plotter (R14)" export.
    let src = groups(
        "0 SECTION
2 HEADER
9 $ACADVER
1 AC1014
9 $HANDSEED
5 FFFF
9 $INSUNITS
70 4
9 $MEASUREMENT
70 1
0 ENDSEC
0 SECTION
2 TABLES
0 TABLE
2 LAYER
5 2
100 AcDbSymbolTable
70 1
0 LAYER
5 10
100 AcDbSymbolTableRecord
100 AcDbLayerTableRecord
2 Layer 1
70 0
62 7
6 CONTINUOUS
0 ENDTAB
0 ENDSEC
0 SECTION
2 ENTITIES
0 LWPOLYLINE
5 100
100 AcDbEntity
8 Layer 1
62 256
100 AcDbPolyline
90 4
70 1
10 10.0
20 10.0
10 60.0
20 10.0
10 60.0
20 40.0
10 10.0
20 40.0
0 SPLINE
5 101
100 AcDbEntity
8 Layer 1
62 256
100 AcDbSpline
70 8
71 3
72 8
73 4
74 0
40 0.0
40 0.0
40 0.0
40 0.0
40 1.0
40 1.0
40 1.0
40 1.0
10 10.0
20 50.0
30 0.0
10 20.0
20 70.0
30 0.0
10 40.0
20 70.0
30 0.0
10 50.0
20 50.0
30 0.0
0 ENDSEC
0 SECTION
2 OBJECTS
0 DICTIONARY
5 C
100 AcDbDictionary
0 ENDSEC
0 EOF",
    );
    let d = read(&src);
    assert_eq!(d.shapes.len(), 2);
    assert_eq!(d.layers[d.shapes[0].layer].name, "Layer 1");
    assert!(d.shapes[0].contours[0].closed);
    assert_near(segs(&d, 1)[0].at(0.5), v(30.0, 65.0));
    assert_eq!(d.units.mm_per_unit, 1.0);
}

#[test]
fn illustrator() {
    // Illustrator: R12-style POLYLINEs on a layer with a space, 1252 text,
    // codes padded, values with trailing blanks.
    let mut bytes = column_layout(
        "0 SECTION
2 HEADER
9 $ACADVER
1 AC1009
0 ENDSEC
0 SECTION
2 TABLES
0 TABLE
2 LAYER
70 1
0 LAYER
2 Calque_1
70 0
62 7
6 CONTINUOUS
0 ENDTAB
0 ENDSEC
0 SECTION
2 ENTITIES
0 POLYLINE
8 Calque_1
66 1
70 1
0 VERTEX
8 Calque_1
10 12.25
20 30.5
0 VERTEX
8 Calque_1
10 52.25
20 30.5
0 VERTEX
8 Calque_1
10 32.25
20 60.5
0 SEQEND
8 Calque_1
0 POLYLINE
8 Calque_1
66 1
70 0
0 VERTEX
8 Calque_1
10 0
20 0
42 0.5
0 VERTEX
8 Calque_1
10 10
20 0
0 SEQEND
0 ENDSEC
0 EOF",
    )
    .replace("Calque_1", "Calque\u{1}1")
    .replace("\r\n", " \r\n")
    .into_bytes();
    for b in bytes.iter_mut() {
        if *b == 1 {
            *b = 0xA0; // non-breaking space in 1252
        }
    }
    let d = read_dxf_bytes(&bytes, &DxfOptions::default(), Progress::NONE).unwrap();
    assert_eq!(d.shapes.len(), 2);
    assert_eq!(d.layers.len(), 1);
    assert_eq!(d.layers[0].name, "Calque\u{a0}1");
    let tri = &d.shapes[0].contours[0];
    assert!(tri.closed && tri.segs.len() == 3);
    assert_near(
        segs(&d, 1)[0].at(0.5),
        bulge_mid(v(0.0, 0.0), v(10.0, 0.0), 0.5),
    );
}

#[test]
fn weighted_spline_ellipse_arcs_and_slots() {
    // Rational SPLINE with weights (flag 4), ELLIPSE arcs,
    // closed LWPOLYLINE slots.
    let src = groups(
        "0 SECTION
2 HEADER
9 $ACADVER
1 AC1018
9 $INSUNITS
70 4
9 $MEASUREMENT
70 1
0 ENDSEC
0 SECTION
2 ENTITIES
0 SPLINE
5 2B5
100 AcDbEntity
8 0
100 AcDbSpline
210 0.0
220 0.0
230 1.0
70 12
71 2
72 9
73 6
74 0
42 0.000000001
43 0.000000001
40 0.0
40 0.0
40 0.0
40 0.25
40 0.5
40 0.75
40 1.0
40 1.0
40 1.0
41 1.0
41 0.8
41 1.2
41 0.9
41 1.3
41 1.0
10 0.0
20 0.0
30 0.0
10 5.0
20 8.0
30 0.0
10 12.0
20 -3.0
30 0.0
10 18.0
20 6.0
30 0.0
10 25.0
20 2.0
30 0.0
10 30.0
20 0.0
30 0.0
0 ELLIPSE
5 2B6
100 AcDbEntity
8 0
100 AcDbEllipse
10 50.0
20 0.0
30 0.0
11 0.0
21 -10.0
31 0.0
210 0.0
220 0.0
230 1.0
40 0.6
41 1.0471975511965976
42 4.1887902047863905
0 ENDSEC
0 EOF",
    );
    let d = read(&src);
    let s = &segs(&d, 0)[0];
    assert!(matches!(s, Seg::Nurbs { weights, degree: 2, .. } if weights.len() == 6));
    assert_near(s.start(), v(0.0, 0.0));
    assert_near(s.end(), v(30.0, 0.0));
    let e = &segs(&d, 1)[0];
    let t: f64 = 1.0471975511965976;
    let p = v(50.0, 0.0) + v(0.0, -10.0) * t.cos() + v(10.0, 0.0) * 0.6 * t.sin();
    assert_near(e.start(), p);
    let t: f64 = 4.1887902047863905;
    let p = v(50.0, 0.0) + v(0.0, -10.0) * t.cos() + v(10.0, 0.0) * 0.6 * t.sin();
    assert_near(e.end(), p);
    assert!(d.notes.is_empty(), "{:?}", d.notes);
}

#[test]
fn centimetres_utf8_layers_and_true_colour() {
    // A sketch export: centimetres, UTF-8 layer names, weighted
    // spline, true-colour entities.
    let w = FRAC_1_SQRT_2;
    let src = groups(&format!(
        "0 SECTION
2 HEADER
9 $ACADVER
1 AC1021
9 $DWGCODEPAGE
3 ANSI_1252
9 $INSUNITS
70 5
0 ENDSEC
0 SECTION
2 TABLES
0 TABLE
2 LAYER
70 1
0 LAYER
2 Esquisse·1
70 0
62 7
420 16777215
0 ENDTAB
0 ENDSEC
0 SECTION
2 ENTITIES
0 SPLINE
5 A1
100 AcDbEntity
8 Esquisse·1
420 3355647
100 AcDbSpline
70 4
71 2
72 6
73 3
40 0
40 0
40 0
40 2
40 2
40 2
41 1
41 {w}
41 1
10 2
20 0
30 0
10 2
20 2
30 0
10 0
20 2
30 0
0 ELLIPSE
5 A2
100 AcDbEntity
8 Esquisse·1
100 AcDbEllipse
10 0
20 0
30 0
11 3
21 0
31 0
40 0.5
41 3.141592653589793
42 6.283185307179586
0 ENDSEC
0 EOF"
    ));
    let d = read(&src);
    assert_eq!(d.units.mm_per_unit, 10.0);
    assert_eq!(d.layers[d.shapes[0].layer].name, "Esquisse·1");
    assert_eq!(d.shapes[0].style.color, Some([0x33, 0x33, 0xFF]));
    assert_eq!(d.shapes[1].style.color, Some([255, 255, 255]));
    let q = &segs(&d, 0)[0];
    for i in 0..=8 {
        assert!((q.at(i as f64 / 8.0).length() - 2.0).abs() < 1e-12);
    }
    let e = &segs(&d, 1)[0];
    assert_near(e.at(0.5), v(0.0, -1.5));
    assert!(!d.shapes[1].contours[0].closed);
}

#[test]
fn laser_cutter_unitless() {
    // LightBurn / RDWorks style: no header, unitless, closed LWPOLYLINEs
    // and full circles, LF endings.
    let d = read(&groups(
        "0 SECTION
2 ENTITIES
0 LWPOLYLINE
8 CUT
62 1
90 4
70 1
10 0
20 0
10 200
20 0
10 200
20 100
10 0
20 100
0 CIRCLE
8 CUT
62 1
10 50
20 50
40 10
0 LWPOLYLINE
8 ENGRAVE
62 5
90 2
70 1
10 100
20 50
42 1
10 120
20 50
42 1
0 ENDSEC
0 EOF",
    ));
    assert!(matches!(d.units.source, UnitSource::Assumed(_)));
    assert_eq!(d.shapes.len(), 3);
    for s in &d.shapes {
        assert!(s.contours[0].closed);
        assert_chained(&s.contours[0]);
    }
    // Two semicircles make a circle of radius 10 around (110, 50).
    for seg in segs(&d, 2) {
        assert!(
            matches!(seg, Seg::Arc { c, rx, .. } if near(*c, v(110.0, 50.0)) && (*rx - 10.0).abs() < 1e-12)
        );
    }
    assert_eq!(d.shapes[2].style.color, Some([0, 0, 255]));
}

#[test]
fn notes_type_is_reexported() {
    // The reader's notes are the drawing model's.
    let d = read(&entities("0 TEXT\n10 0\n20 0"));
    let n: &Note = &d.notes[0];
    assert_eq!(n.count, 1);
    let _ = FRAC_PI_2;
}

#[test]
fn decimal_commas_are_read() {
    let d = read(&entities("0 LINE\n10 1,5\n20 0\n11 2,25\n21 1"));
    assert_eq!(
        segs(&d, 0)[0],
        Seg::Line {
            a: v(1.5, 0.0),
            b: v(2.25, 1.0)
        }
    );
}

#[test]
fn nested_arrays_stop_at_the_expansion_budget() {
    let d = read_with(
        &blocks(
            "0 BLOCK\n2 C\n10 0\n20 0\n0 POINT\n10 0\n20 0\n0 ENDBLK\n\
             0 BLOCK\n2 B\n10 0\n20 0\n0 INSERT\n2 C\n70 1000\n44 1\n0 ENDBLK\n\
             0 BLOCK\n2 A\n10 0\n20 0\n0 INSERT\n2 B\n70 1000\n44 1\n0 ENDBLK",
            "0 INSERT\n2 A\n70 1000\n44 1",
        ),
        &DxfOptions {
            max_shapes: 1000,
            ..Default::default()
        },
    );
    assert!(d.points.len() < 70_000);
    assert!(has_note(&d, "too many entities"));
}

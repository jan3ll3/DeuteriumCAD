//! Plane splits through spline extrusions and a thin seat cut in a
//! revolved barrel (faults found by an end-to-end modelling test).

use crate::extrude::{ExtrudeParams, extrude};
use crate::{BoolOp, boolean, split_by_plane};
use cad_brep::props::mass_props;
use cad_brep::tess::tessellate_with_cache;
use cad_brep::validate::validate;
use cad_brep::{Body, PointClass, classify_point};
use cad_geom::TessTol;
use cad_math::{Frame, Plane, Point3, Tolerance, Vec2, Vec3};
use cad_sketch::{Sketch, extract_profiles};
use std::f64::consts::TAU;

/// The sketch plane ZX: sketch x is world Z, sketch y is world X, the
/// normal +Y.
fn zx() -> Frame {
    Frame {
        origin: Point3::ZERO,
        x: Vec3::Z,
        y: Vec3::X,
        z: Vec3::Y,
    }
}

/// A hair dryer handle's outline on ZX: long, with a tight bend at the
/// bottom.
const HANDLE: [[f64; 2]; 12] = [
    [-5.0, 2.0],
    [-45.0, -2.0],
    [-90.0, -12.0],
    [-130.0, -22.0],
    [-150.0, -30.0],
    [-158.0, -45.0],
    [-150.0, -62.0],
    [-110.0, -63.0],
    [-70.0, -53.0],
    [-35.0, -45.0],
    [-5.0, -41.0],
    [8.0, -20.0],
];

fn pts(p: &[[f64; 2]]) -> Vec<Vec2> {
    p.iter().map(|q| Vec2::new(q[0], q[1])).collect()
}

fn volume(b: &Body) -> f64 {
    mass_props(&tessellate_with_cache(b, &TessTol::fine()).0).volume
}

/// The sketch's one profile extruded on ZX, and its exact volume.
fn extrude_sketch(sk: &Sketch, params: ExtrudeParams) -> (Body, f64) {
    let tol = Tolerance::default();
    let profiles = extract_profiles(sk, &tol);
    assert_eq!(profiles.len(), 1, "{} profiles", profiles.len());
    let body = extrude(&profiles[0], &zx(), &params, 1, tol).unwrap();
    let area = profiles[0].area;
    (body, area * (params.end - params.start))
}

/// The closed spline handle extruded 30 symmetric (y -15 to 15).
fn closed_handle() -> (Body, f64) {
    let mut sk = Sketch::new();
    sk.add_spline_fit(&pts(&HANDLE), true, 3).unwrap();
    extrude_sketch(&sk, ExtrudeParams::symmetric(30.0))
}

/// Both pieces valid and not empty, adding up to `whole`.
fn check_pieces(a: &Body, b: &Body, whole: f64) -> (f64, f64) {
    for (piece, name) in [(a, "first"), (b, "second")] {
        assert!(validate(piece).is_empty(), "{name}: {:?}", validate(piece));
        assert!(!piece.faces.is_empty(), "{name} is empty");
    }
    let (va, vb) = (volume(a), volume(b));
    assert!(
        ((va + vb) - whole).abs() / whole < 5e-3,
        "{va} + {vb} vs {whole}"
    );
    (va, vb)
}

/// Splits `body` by the plane `y = at` and checks both halves: valid, each
/// on its own side, adding up to the whole, the upper one `want_above`.
fn check_split(body: &Body, whole: f64, at: f64, want_above: Option<f64>) {
    assert!(validate(body).is_empty(), "{:?}", validate(body));
    let plane = Plane::new(Point3::new(0.0, at, 0.0), Vec3::Y);
    let (above, below) = split_by_plane(body, &plane, 2).unwrap();
    let (va, _) = check_pieces(&above, &below, whole);
    let (ba, bb) = (above.bbox(), below.bbox());
    assert!(ba.min.y >= at - 1e-3, "above reaches y {}", ba.min.y);
    assert!(bb.max.y <= at + 1e-3, "below reaches y {}", bb.max.y);
    if let Some(want) = want_above {
        assert!((va - want).abs() / whole < 5e-3, "above {va} vs {want}");
    }
}

/// A closed spline extrusion split across its direction came back as an
/// empty body and the whole one: the plane's section of the side, a closed
/// curve 390 mm long, was lost.
#[test]
fn split_a_closed_spline_extrusion_across_its_direction() {
    let (body, whole) = closed_handle();
    let v = volume(&body);
    assert!((v - whole).abs() / whole < 5e-3, "{v} vs {whole}");
    check_split(&body, whole, 0.0, Some(whole / 2.0));
    check_split(&body, whole, 5.0, Some(whole / 3.0));
}

#[test]
fn split_a_one_sided_closed_spline_extrusion() {
    let mut sk = Sketch::new();
    sk.add_spline_fit(&pts(&HANDLE), true, 3).unwrap();
    let (body, whole) = extrude_sketch(&sk, ExtrudeParams::distance(30.0));
    check_split(&body, whole, 10.0, Some(whole * 2.0 / 3.0));
}

/// An open spline closed by a line: only the line's face was cut, and
/// both "halves" spanned the whole width.
#[test]
fn split_an_open_spline_closed_by_a_line() {
    let mut sk = Sketch::new();
    sk.add_spline_fit(&pts(&HANDLE[..11]), false, 3).unwrap();
    sk.add_line(
        Vec2::new(HANDLE[10][0], HANDLE[10][1]),
        Vec2::new(HANDLE[0][0], HANDLE[0][1]),
    );
    let (body, whole) = extrude_sketch(&sk, ExtrudeParams::symmetric(30.0));
    check_split(&body, whole, 0.0, Some(whole / 2.0));
}

/// With its spline edges rounded R10: through the strip of the side left
/// between the rounds, and through a round (a marched intersection).
#[test]
fn split_a_rounded_closed_spline_extrusion() {
    use cad_geom::Curve3;
    let (body, _) = closed_handle();
    let edges: Vec<_> = body
        .edges
        .iter()
        .filter(|(_, e)| matches!(e.curve, Curve3::BSpline(_)))
        .map(|(id, _)| id)
        .collect();
    assert_eq!(edges.len(), 2);
    let round = crate::blend_edges(&body, &edges, crate::Blend::Fillet(10.0), 2).unwrap();
    let whole = volume(&round);
    check_split(&round, whole, 0.0, Some(whole / 2.0));
    check_split(&round, whole, 10.0, None);
}

/// Intersecting with a box is the same operation as a split, with one of
/// the box's sides, parallel to the sweep, crossing the side too.
#[test]
fn intersect_a_closed_spline_extrusion_with_a_box() {
    let (body, whole) = closed_handle();
    let block = cad_brep::primitives::box_body(
        Point3::new(-40.0, 0.0, -300.0),
        Point3::new(100.0, 50.0, 300.0),
        2,
        body.tol,
    )
    .unwrap();
    let inside = boolean(&body, &block, BoolOp::Intersect, 3).unwrap();
    let outside = boolean(&body, &block, BoolOp::Subtract, 3).unwrap();
    let (vi, _) = check_pieces(&inside, &outside, whole);
    let bi = inside.bbox();
    assert!(bi.min.y >= -1e-3 && bi.min.x >= -40.0 - 1e-3, "{bi:?}");
    // More than half the profile lies at x > -40: more than a quarter.
    assert!(vi > whole / 4.0 && vi < whole / 2.0, "{vi} of {whole}");
}

/// A curved cut across the same extrusion is marched: a big cylinder
/// whose surface crosses the side all the way round the profile. Where
/// the closed intersection crosses the side's seam, a step traced past it
/// landed on the seam's far side and the pcurve went back across the face
/// (the pieces came out 41,841 and 168,583 mm³).
#[test]
fn a_big_cylinder_across_a_closed_spline_extrusion() {
    let (body, whole) = closed_handle();
    // Axis along x, 1000 mm below: over the profile (z -158 to 8) its
    // surface lies between y = -4.1 and y = 0.
    let frame = Frame::from_normal(Point3::new(-200.0, -1000.0, -80.0), Vec3::X);
    let drum = cad_brep::primitives::cylinder_body(frame, 1000.0, 400.0, 2, body.tol).unwrap();
    let inside = boolean(&body, &drum, BoolOp::Intersect, 3).unwrap();
    let outside = boolean(&body, &drum, BoolOp::Subtract, 3).unwrap();
    let (vi, _) = check_pieces(&inside, &outside, whole);
    let (bi, bo) = (inside.bbox(), outside.bbox());
    assert!(bi.max.y <= 1e-3 && bi.min.y >= -15.0 - 1e-3, "{bi:?}");
    assert!(bo.min.y >= -4.2 && bo.max.y <= 15.0 + 1e-3, "{bo:?}");
    // Below the cut, between y = -4.1 and y = 0.
    assert!(
        vi > whole * 10.9 / 30.0 && vi < whole * 0.5,
        "{vi} of {whole}"
    );
}

/// Vertices on the line `y = r, z = 0` (a revolved barrel's seam), by x.
fn seam_vertices(b: &Body, r: f64) -> Vec<f64> {
    let mut xs: Vec<f64> = b
        .vertices
        .iter()
        .filter(|(_, v)| (v.point.y - r).abs() < 1e-3 && v.point.z.abs() < 1e-3)
        .map(|(_, v)| v.point.x)
        .collect();
    xs.sort_by(f64::total_cmp);
    xs
}

/// A thin seat cut next to where a join had crossed the barrel's seam.
/// The join's planes meet the barrel in whole circles, and every crossing
/// of the seam split it, even where the plane's face was nowhere near; a
/// later cut ending 0.01 mm from such a vertex could not join it, the
/// seam's face stayed whole, and the cut grew the target (by 6,364 mm³
/// here, 3,312 mm³ in the end-to-end test) with `validate` passing.
#[test]
fn a_seat_cut_next_to_where_a_join_crossed_the_seam() {
    use crate::revolve::{RevolveParams, revolve};
    let tol = Tolerance::default();
    let revolved = |lo: Vec2, hi: Vec2, angle: f64, feature: u32| {
        let mut sk = Sketch::new();
        sk.add_rectangle(lo, hi);
        let profiles = extract_profiles(&sk, &tol);
        let params = RevolveParams {
            axis_origin: Vec2::ZERO,
            axis_dir: Vec2::X,
            angle,
        };
        revolve(&profiles[0], &Frame::IDENTITY, &params, feature, tol).unwrap()
    };
    let barrel = revolved(Vec2::new(-50.0, 0.0), Vec2::new(50.0, 38.0), TAU, 1);
    assert_eq!(seam_vertices(&barrel, 38.0), vec![-50.0, 50.0]);
    // A handle under the barrel: its end faces x = ±10 meet the barrel in
    // whole circles, crossing the seam (at the top) far from the handle.
    let handle = cad_brep::primitives::box_body(
        Point3::new(-10.0, -15.0, -80.0),
        Point3::new(10.0, 15.0, -30.0),
        2,
        tol,
    )
    .unwrap();
    let joined = boolean(&barrel, &handle, BoolOp::Union, 3).unwrap();
    assert!(validate(&joined).is_empty(), "{:?}", validate(&joined));
    // Only the seam's own ends: nothing was cut there.
    assert_eq!(seam_vertices(&joined, 38.0), vec![-50.0, 50.0]);
    // The badge: a 1.2 mm plate 26° round, astride the seam, from x 10.01.
    let theta = 26f64.to_radians();
    let plate = revolved(Vec2::new(10.01, 37.7), Vec2::new(40.0, 38.9), theta, 4);
    let turn = if plate.bbox().max.z < 1.0 {
        theta / 2.0
    } else {
        -theta / 2.0
    };
    let badge = crate::transformed_copy(
        &plate,
        &cad_math::Transform::rotation_about(Point3::ZERO, Vec3::X, turn),
        5,
        0,
    );
    let bb = badge.bbox();
    assert!((bb.max.z + bb.min.z).abs() < 1e-6, "{bb:?}");
    let seat = boolean(&joined, &badge, BoolOp::Intersect, 6).unwrap();
    let cut = boolean(&joined, &badge, BoolOp::Subtract, 6).unwrap();
    for (piece, name) in [(&seat, "seat"), (&cut, "cut")] {
        assert!(validate(piece).is_empty(), "{name}: {:?}", validate(piece));
    }
    let props = |b: &Body| mass_props(&tessellate_with_cache(b, &TessTol::fine()).0);
    // The seat: between r 37.7 and 38, 26° round, 29.99 long.
    let length = 40.0 - 10.01;
    let ring = 38.0f64.powi(2) - 37.7f64.powi(2);
    let want = 0.5 * theta * ring * length;
    let (p0, p1, ps) = (props(&joined), props(&cut), props(&seat));
    assert!(
        (ps.volume - want).abs() < want * 2e-3,
        "seat {} vs {want}",
        ps.volume
    );
    // Taken away, not added. (The barrel's tessellation differs between
    // the two by more than the seat's volume, so the cut's own faces are
    // checked by area and by points.)
    assert!(p1.volume < p0.volume, "{} -> {}", p0.volume, p1.volume);
    // The cut loses the seat's strip of the barrel and gains its floor,
    // its ends and its sides.
    let strip = theta * length;
    let gained = strip * (37.7 - 38.0) + theta * ring + 2.0 * 0.3 * length;
    let da = p1.area - p0.area;
    assert!(
        (da - gained).abs() < 1.0,
        "area changed by {da}, not {gained}"
    );
    let (_, cache) = tessellate_with_cache(&cut, &TessTol::default());
    for (p, want) in [
        (Point3::new(25.0, 37.85, 0.0), PointClass::Outside),
        (Point3::new(25.0, 37.85, 6.0), PointClass::Outside),
        (Point3::new(25.0, 37.85, -6.0), PointClass::Outside),
        (Point3::new(25.0, 37.5, 0.0), PointClass::Inside),
        (Point3::new(5.0, 37.85, 0.0), PointClass::Inside),
        (Point3::new(45.0, 37.85, 0.0), PointClass::Inside),
    ] {
        assert_eq!(classify_point(&cut, &cache, p), want, "{p:?}");
    }
}

use crate::extrude::{ExtrudeParams, extrude};
use crate::revolve::{RevolveParams, revolve};
use cad_brep::props::mass_props;
use cad_brep::tess::tessellate_with_cache;
use cad_brep::validate::{euler_characteristic, validate};
use cad_brep::{Body, PointClass, classify_point};
use cad_geom::TessTol;
use cad_math::{Frame, Tolerance, Vec2, Vec3};
use cad_sketch::{Sketch, extract_profiles};
use std::f64::consts::{PI, TAU};

fn fine() -> TessTol {
    TessTol {
        chord: 0.002,
        angle: 3f64.to_radians(),
        max_len: 0.0,
    }
}

fn check_body(b: &Body) -> (f64, f64) {
    let issues = validate(b);
    assert!(issues.is_empty(), "{issues:?}");
    let (mesh, _) = tessellate_with_cache(b, &fine());
    let mp = mass_props(&mesh);
    assert!(mp.volume > 0.0, "volume {}", mp.volume);
    (mp.volume, mp.area)
}

#[test]
fn extrude_rectangle_is_box() {
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::new(1.0, 2.0), Vec2::new(5.0, 5.0));
    let profiles = extract_profiles(&sk, &Tolerance::default());
    let frame = Frame::from_normal(Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.3, 0.2, 1.0));
    let body = extrude(
        &profiles[0],
        &frame,
        &ExtrudeParams::distance(3.0),
        7,
        Tolerance::default(),
    )
    .unwrap();
    assert_eq!(body.counts(), (8, 12, 6));
    assert_eq!(euler_characteristic(&body), (2, 1));
    let (v, a) = check_body(&body);
    assert!((v - 36.0).abs() < 1e-9, "volume {v}");
    assert!((a - 2.0 * (12.0 + 12.0 + 9.0)).abs() < 1e-9);
    // Negative distance extrudes backwards.
    let back = extrude(
        &profiles[0],
        &Frame::IDENTITY,
        &ExtrudeParams::distance(-2.0),
        7,
        Tolerance::default(),
    )
    .unwrap();
    let bb = back.bbox();
    assert!((bb.min.z + 2.0).abs() < 1e-9 && bb.max.z.abs() < 1e-9);
    let sym = extrude(
        &profiles[0],
        &Frame::IDENTITY,
        &ExtrudeParams::symmetric(4.0),
        7,
        Tolerance::default(),
    )
    .unwrap();
    let bb = sym.bbox();
    assert!((bb.min.z + 2.0).abs() < 1e-9 && (bb.max.z - 2.0).abs() < 1e-9);
}

#[test]
fn extrude_plate_with_hole_and_slot() {
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::ZERO, Vec2::new(10.0, 6.0));
    sk.add_circle(Vec2::new(3.0, 3.0), 1.0);
    let profiles = extract_profiles(&sk, &Tolerance::default());
    let plate = profiles.iter().find(|p| !p.holes.is_empty()).unwrap();
    let body = extrude(
        plate,
        &Frame::IDENTITY,
        &ExtrudeParams::distance(2.0),
        3,
        Tolerance::default(),
    )
    .unwrap();
    assert_eq!(body.faces.len(), 7);
    let (v, _) = check_body(&body);
    let expect = (60.0 - PI) * 2.0;
    assert!((v - expect).abs() / expect < 2e-3, "volume {v} vs {expect}");
    let (_, cache) = tessellate_with_cache(&body, &TessTol::default());
    assert_eq!(
        classify_point(&body, &cache, Vec3::new(3.0, 3.0, 1.0)),
        PointClass::Outside
    );
    assert_eq!(
        classify_point(&body, &cache, Vec3::new(1.0, 1.0, 1.0)),
        PointClass::Inside
    );
    // Stadium (two arcs) extruded.
    let mut sk = Sketch::new();
    sk.add_line(Vec2::new(0.0, -1.0), Vec2::new(4.0, -1.0));
    sk.add_line(Vec2::new(4.0, 1.0), Vec2::new(0.0, 1.0));
    sk.add_arc(
        Vec2::new(4.0, 0.0),
        Vec2::new(4.0, -1.0),
        Vec2::new(4.0, 1.0),
    );
    sk.add_arc(
        Vec2::new(0.0, 0.0),
        Vec2::new(0.0, 1.0),
        Vec2::new(0.0, -1.0),
    );
    let profiles = extract_profiles(&sk, &Tolerance::default());
    let body = extrude(
        &profiles[0],
        &Frame::IDENTITY,
        &ExtrudeParams::distance(5.0),
        4,
        Tolerance::default(),
    )
    .unwrap();
    assert_eq!(body.faces.len(), 6);
    let (v, _) = check_body(&body);
    let expect = (8.0 + PI) * 5.0;
    assert!((v - expect).abs() / expect < 2e-3, "volume {v} vs {expect}");
}

#[test]
fn extrude_spline_profile() {
    let mut sk = Sketch::new();
    let spline = sk.add_spline(
        &[
            Vec2::ZERO,
            Vec2::new(2.0, 1.5),
            Vec2::new(4.0, 1.0),
            Vec2::new(6.0, 0.0),
        ],
        false,
    );
    let _ = spline;
    sk.add_polyline(
        &[
            Vec2::new(6.0, 0.0),
            Vec2::new(6.0, -3.0),
            Vec2::new(0.0, -3.0),
            Vec2::ZERO,
        ],
        false,
    );
    let profiles = extract_profiles(&sk, &Tolerance::default());
    assert_eq!(profiles.len(), 1, "{}", profiles.len());
    let body = extrude(
        &profiles[0],
        &Frame::IDENTITY,
        &ExtrudeParams::distance(2.0),
        5,
        Tolerance::default(),
    )
    .unwrap();
    assert_eq!(body.faces.len(), 6);
    let (v, _) = check_body(&body);
    let expect = profiles[0].area * 2.0;
    assert!((v - expect).abs() / expect < 5e-3, "volume {v} vs {expect}");
}

/// A closed fit-point spline is one segment whose start and end meet at
/// the seam: its side face must not take its pcurves from the wrong end of
/// the seam (the face came out twice its area).
#[test]
fn extrude_closed_fit_spline_ring() {
    let mut sk = Sketch::new();
    let ids: Vec<_> = (0..8)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / 8.0;
            sk.add_point(Vec2::new(5.0 * a.cos(), 5.0 * a.sin()))
        })
        .collect();
    sk.add_spline_on(ids, true, true);
    let profiles = extract_profiles(&sk, &Tolerance::default());
    assert_eq!(profiles.len(), 1);
    let body = extrude(
        &profiles[0],
        &Frame::IDENTITY,
        &ExtrudeParams::distance(2.0),
        5,
        Tolerance::default(),
    )
    .unwrap();
    assert_eq!(body.faces.len(), 3);
    let (v, _) = check_body(&body);
    let expect = profiles[0].area * 2.0;
    assert!((v - expect).abs() / expect < 5e-3, "volume {v} vs {expect}");
    assert!((expect - 2.0 * PI * 25.0).abs() / expect < 2e-2, "{expect}");
}

/// A conic (rational quadratic) closed by its chord: with rho 0.5 it is a
/// parabolic segment, whose area is two thirds of base times height.
#[test]
fn extrude_conic_segment() {
    let mut sk = Sketch::new();
    let c = sk
        .add_conic_checked(
            Vec2::ZERO,
            Vec2::new(10.0, 0.0),
            Vec2::new(5.0, 10.0),
            0.5,
            false,
        )
        .unwrap();
    let pts = c.points.clone();
    let start = pts.iter().find(|p| p.0 == "start").unwrap().1;
    let end = pts.iter().find(|p| p.0 == "end").unwrap().1;
    sk.add_line_between(end, start);
    let profiles = extract_profiles(&sk, &Tolerance::default());
    assert_eq!(profiles.len(), 1);
    // Shoulder at half the apex height: 2/3 * 10 * 5.
    let expect_area = 2.0 / 3.0 * 10.0 * 5.0;
    assert!(
        (profiles[0].area - expect_area).abs() / expect_area < 5e-3,
        "{}",
        profiles[0].area
    );
    let body = extrude(
        &profiles[0],
        &Frame::IDENTITY,
        &ExtrudeParams::distance(3.0),
        5,
        Tolerance::default(),
    )
    .unwrap();
    let (v, _) = check_body(&body);
    let expect = expect_area * 3.0;
    assert!((v - expect).abs() / expect < 5e-3, "volume {v} vs {expect}");
}

#[test]
fn revolve_rectangle_full_ring_and_cylinder() {
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::new(2.0, 0.0), Vec2::new(3.0, 4.0));
    let profiles = extract_profiles(&sk, &Tolerance::default());
    let params = RevolveParams {
        axis_origin: Vec2::ZERO,
        axis_dir: Vec2::Y,
        angle: TAU,
    };
    let ring = revolve(
        &profiles[0],
        &Frame::IDENTITY,
        &params,
        8,
        Tolerance::default(),
    )
    .unwrap();
    assert_eq!(ring.faces.len(), 4);
    let (v, a) = check_body(&ring);
    let expect = PI * (9.0 - 4.0) * 4.0;
    assert!((v - expect).abs() / expect < 2e-3, "volume {v} vs {expect}");
    let expect_a = 2.0 * PI * (2.0 + 3.0) * 4.0 + 2.0 * PI * (9.0 - 4.0);
    assert!(
        (a - expect_a).abs() / expect_a < 2e-3,
        "area {a} vs {expect_a}"
    );
    // Rectangle touching the axis: a cylinder with two discs.
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::new(0.0, 0.0), Vec2::new(3.0, 4.0));
    let profiles = extract_profiles(&sk, &Tolerance::default());
    let cyl = revolve(
        &profiles[0],
        &Frame::IDENTITY,
        &params,
        9,
        Tolerance::default(),
    )
    .unwrap();
    assert_eq!(cyl.faces.len(), 3, "{:?}", cyl.counts());
    let (v, _) = check_body(&cyl);
    let expect = PI * 9.0 * 4.0;
    assert!((v - expect).abs() / expect < 2e-3, "volume {v} vs {expect}");
}

#[test]
fn revolve_partial_cone_and_sphere() {
    // Triangle touching the axis -> cone, quarter turn.
    let mut sk = Sketch::new();
    sk.add_polyline(
        &[Vec2::ZERO, Vec2::new(3.0, 0.0), Vec2::new(0.0, 4.0)],
        true,
    );
    let profiles = extract_profiles(&sk, &Tolerance::default());
    let params = RevolveParams {
        axis_origin: Vec2::ZERO,
        axis_dir: Vec2::Y,
        angle: PI / 2.0,
    };
    let cone = revolve(
        &profiles[0],
        &Frame::IDENTITY,
        &params,
        10,
        Tolerance::default(),
    )
    .unwrap();
    let (v, _) = check_body(&cone);
    let expect = PI * 9.0 * 4.0 / 3.0 / 4.0;
    assert!((v - expect).abs() / expect < 3e-3, "volume {v} vs {expect}");
    // Full cone
    let full = RevolveParams {
        angle: TAU,
        ..params
    };
    let cone = revolve(
        &profiles[0],
        &Frame::IDENTITY,
        &full,
        10,
        Tolerance::default(),
    )
    .unwrap();
    let (v, _) = check_body(&cone);
    let expect = PI * 9.0 * 4.0 / 3.0;
    assert!((v - expect).abs() / expect < 3e-3, "volume {v} vs {expect}");
    // Half disc -> sphere
    let mut sk = Sketch::new();
    sk.add_line(Vec2::new(0.0, -2.0), Vec2::new(0.0, 2.0));
    sk.add_arc(Vec2::ZERO, Vec2::new(0.0, -2.0), Vec2::new(0.0, 2.0));
    let profiles = extract_profiles(&sk, &Tolerance::default());
    assert_eq!(profiles.len(), 1);
    let sphere = revolve(
        &profiles[0],
        &Frame::IDENTITY,
        &full,
        11,
        Tolerance::default(),
    )
    .unwrap();
    assert_eq!(sphere.faces.len(), 1);
    let (v, a) = check_body(&sphere);
    let expect = 4.0 / 3.0 * PI * 8.0;
    assert!((v - expect).abs() / expect < 5e-3, "volume {v} vs {expect}");
    let expect_a = 4.0 * PI * 4.0;
    assert!(
        (a - expect_a).abs() / expect_a < 5e-3,
        "area {a} vs {expect_a}"
    );
    // Torus from a circle away from the axis.
    let mut sk = Sketch::new();
    sk.add_circle(Vec2::new(5.0, 0.0), 1.0);
    let profiles = extract_profiles(&sk, &Tolerance::default());
    let torus = revolve(
        &profiles[0],
        &Frame::IDENTITY,
        &full,
        12,
        Tolerance::default(),
    )
    .unwrap();
    let (v, _) = check_body(&torus);
    let expect = 2.0 * PI * PI * 5.0 * 1.0;
    assert!((v - expect).abs() / expect < 5e-3, "volume {v} vs {expect}");
}

/// A profile edge on the axis is where the two caps of a part turn meet:
/// one edge on both (it was two coincident edges, one on each cap, and the
/// solid an open shell). A full turn leaves no edge on no face (the profile
/// edges of its end discs and of the axis were left behind as wires, which
/// Shell then trimmed off their moved vertices).
#[test]
fn revolve_leaves_no_wire_and_closes_part_turns_on_the_axis() {
    let mut sk = Sketch::new();
    sk.add_polyline(
        &[
            Vec2::ZERO,
            Vec2::new(3.0, 0.0),
            Vec2::new(3.0, 4.0),
            Vec2::new(0.0, 4.0),
        ],
        true,
    );
    let profiles = extract_profiles(&sk, &Tolerance::default());
    for angle in [PI / 2.0, 1.5 * PI, TAU] {
        let params = RevolveParams {
            axis_origin: Vec2::ZERO,
            axis_dir: Vec2::Y,
            angle,
        };
        let b = revolve(
            &profiles[0],
            &Frame::IDENTITY,
            &params,
            10,
            Tolerance::default(),
        )
        .unwrap();
        assert!(b.shells.iter().all(|(_, s)| s.closed), "{angle}");
        assert!(
            b.edges.iter().all(|(_, e)| !e.coedges.is_empty()),
            "{angle}"
        );
        let (v, _) = check_body(&b);
        let expect = PI * 9.0 * 4.0 * angle / TAU;
        assert!(
            (v - expect).abs() / expect < 2e-3,
            "{angle}: {v} vs {expect}"
        );
    }
}

#[test]
fn revolve_spline_profile() {
    let mut sk = Sketch::new();
    sk.add_spline(
        &[
            Vec2::new(1.0, 0.0),
            Vec2::new(2.0, 1.0),
            Vec2::new(1.5, 2.0),
            Vec2::new(1.0, 3.0),
        ],
        false,
    );
    sk.add_polyline(
        &[
            Vec2::new(1.0, 3.0),
            Vec2::new(0.5, 3.0),
            Vec2::new(0.5, 0.0),
            Vec2::new(1.0, 0.0),
        ],
        false,
    );
    let profiles = extract_profiles(&sk, &Tolerance::default());
    assert_eq!(profiles.len(), 1);
    let params = RevolveParams {
        axis_origin: Vec2::ZERO,
        axis_dir: Vec2::Y,
        angle: TAU,
    };
    let body = revolve(
        &profiles[0],
        &Frame::IDENTITY,
        &params,
        13,
        Tolerance::default(),
    )
    .unwrap();
    let (v, _) = check_body(&body);
    // Pappus: volume = 2π · (centroid radius) · area; approximate via polygon.
    let poly = profiles[0].outer_polygon();
    let mut a = 0.0;
    let mut cx = 0.0;
    for i in 0..poly.len() {
        let p = poly[i];
        let q = poly[(i + 1) % poly.len()];
        let cross = p.x * q.y - q.x * p.y;
        a += cross;
        cx += (p.x + q.x) * cross;
    }
    let area = a / 2.0;
    let centroid_x = cx / (6.0 * area);
    let expect = TAU * centroid_x * area;
    assert!((v - expect).abs() / expect < 1e-2, "volume {v} vs {expect}");
}

mod booleans {
    use super::{check_body, fine};
    use crate::boolean::{BoolOp, boolean};
    use cad_brep::primitives::{box_body, cylinder_body};
    use cad_brep::props::mass_props;
    use cad_brep::tess::tessellate_with_cache;
    use cad_brep::validate::euler_characteristic;
    use cad_math::{Frame, Tolerance, Vec3};
    use std::f64::consts::PI;

    fn vol(b: &cad_brep::Body) -> f64 {
        mass_props(&tessellate_with_cache(b, &fine()).0).volume
    }

    #[test]
    fn overlapping_boxes() {
        let t = Tolerance::default();
        let a = box_body(Vec3::ZERO, Vec3::splat(2.0), 1, t).unwrap();
        let b = box_body(Vec3::splat(1.0), Vec3::splat(3.0), 2, t).unwrap();
        let u = boolean(&a, &b, BoolOp::Union, 3).unwrap();
        let (v, _) = check_body(&u);
        assert!((v - 15.0).abs() < 1e-6, "union volume {v}");
        assert_eq!(euler_characteristic(&u), (2, 1));
        let i = boolean(&a, &b, BoolOp::Intersect, 4).unwrap();
        let (v, _) = check_body(&i);
        assert!((v - 1.0).abs() < 1e-6, "intersect volume {v}");
        assert_eq!(i.faces.len(), 6);
        let s = boolean(&a, &b, BoolOp::Subtract, 5).unwrap();
        let (v, _) = check_body(&s);
        assert!((v - 7.0).abs() < 1e-6, "subtract volume {v}");
        assert_eq!(euler_characteristic(&s), (2, 1));
    }

    #[test]
    fn box_minus_cylinder_through_hole() {
        let t = Tolerance::default();
        let a = box_body(Vec3::ZERO, Vec3::splat(2.0), 1, t).unwrap();
        let c = cylinder_body(
            Frame::from_normal(Vec3::new(1.0, 1.0, -1.0), Vec3::Z),
            0.5,
            4.0,
            2,
            t,
        )
        .unwrap();
        let s = boolean(&a, &c, BoolOp::Subtract, 3).unwrap();
        let (v, _) = check_body(&s);
        let expect = 8.0 - PI * 0.25 * 2.0;
        assert!((v - expect).abs() / expect < 2e-3, "volume {v} vs {expect}");
        assert_eq!(s.faces.len(), 7);
        // Through-hole: top and bottom faces get an inner loop.
        let holes = s.loops.iter().filter(|(_, l)| !l.outer).count();
        assert_eq!(holes, 2);
        let i = boolean(&a, &c, BoolOp::Intersect, 4).unwrap();
        let (v, _) = check_body(&i);
        let expect = PI * 0.25 * 2.0;
        assert!(
            (v - expect).abs() / expect < 2e-3,
            "intersect volume {v} vs {expect}"
        );
    }

    #[test]
    fn stacked_cylinder_on_box_coincident_faces() {
        let t = Tolerance::default();
        let a = box_body(Vec3::ZERO, Vec3::new(4.0, 4.0, 1.0), 1, t).unwrap();
        let c = cylinder_body(
            Frame::from_normal(Vec3::new(2.0, 2.0, 1.0), Vec3::Z),
            1.0,
            2.0,
            2,
            t,
        )
        .unwrap();
        let u = boolean(&a, &c, BoolOp::Union, 3).unwrap();
        let (v, _) = check_body(&u);
        let expect = 16.0 + PI * 2.0;
        assert!((v - expect).abs() / expect < 2e-3, "volume {v} vs {expect}");
        assert_eq!(euler_characteristic(&u), (2, 1));
        // The top face of the box now has a hole where the cylinder stands.
        let holes = u.loops.iter().filter(|(_, l)| !l.outer).count();
        assert_eq!(holes, 1);
    }

    #[test]
    fn crossed_cylinders_steinmetz() {
        let t = Tolerance::default();
        let a = cylinder_body(
            Frame::from_normal(Vec3::new(0.0, 0.0, -3.0), Vec3::Z),
            1.0,
            6.0,
            1,
            t,
        )
        .unwrap();
        let b = cylinder_body(
            Frame::from_normal(Vec3::new(-3.0, 0.0, 0.0), Vec3::X),
            1.0,
            6.0,
            2,
            t,
        )
        .unwrap();
        let i = boolean(&a, &b, BoolOp::Intersect, 3).unwrap();
        let (v, _) = check_body(&i);
        let expect = 16.0 / 3.0;
        assert!(
            (v - expect).abs() / expect < 1e-2,
            "intersect volume {v} vs {expect}"
        );
        let u = boolean(&a, &b, BoolOp::Union, 4).unwrap();
        let (v, _) = check_body(&u);
        let expect = 2.0 * PI * 6.0 - 16.0 / 3.0;
        assert!(
            (v - expect).abs() / expect < 1e-2,
            "union volume {v} vs {expect}"
        );
    }

    #[test]
    fn nested_and_disjoint() {
        let t = Tolerance::default();
        let a = box_body(Vec3::ZERO, Vec3::splat(4.0), 1, t).unwrap();
        let b = box_body(Vec3::splat(1.0), Vec3::splat(2.0), 2, t).unwrap();
        let s = boolean(&a, &b, BoolOp::Subtract, 3).unwrap();
        assert_eq!(s.shells.len(), 2);
        let v = vol(&s);
        assert!((v - 63.0).abs() < 1e-6, "cavity volume {v}");
        let u = boolean(&a, &b, BoolOp::Union, 4).unwrap();
        assert!((vol(&u) - 64.0).abs() < 1e-6);
        let far = box_body(Vec3::splat(10.0), Vec3::splat(11.0), 5, t).unwrap();
        let u = boolean(&a, &far, BoolOp::Union, 6).unwrap();
        assert_eq!(u.shells.len(), 2);
        assert!((vol(&u) - 65.0).abs() < 1e-6);
        let i = boolean(&a, &far, BoolOp::Intersect, 7).unwrap();
        assert!(i.is_empty());
    }
}

/// Plane sections (`cad_brep::section`) of modelled bodies: holes, curves
/// grazing a boundary and the marched (non-analytic) cases.
mod sections {
    use crate::boolean::{BoolOp, boolean};
    use crate::extrude::{ExtrudeParams, extrude};
    use crate::revolve::{RevolveParams, revolve};
    use cad_brep::primitives::{box_body, cylinder_body};
    use cad_brep::{Body, SectionCurve, section};
    use cad_geom::Curve3;
    use cad_math::{Frame, Plane, Tolerance, Vec2, Vec3};
    use cad_sketch::{Sketch, extract_profiles};
    use std::f64::consts::TAU;

    /// A 10 × 6 × 2 plate with a hole of radius 1 at (3, 3).
    fn plate() -> Body {
        let mut sk = Sketch::new();
        sk.add_rectangle(Vec2::ZERO, Vec2::new(10.0, 6.0));
        sk.add_circle(Vec2::new(3.0, 3.0), 1.0);
        let profiles = extract_profiles(&sk, &Tolerance::default());
        let p = profiles.iter().find(|p| !p.holes.is_empty()).unwrap();
        extrude(
            p,
            &Frame::IDENTITY,
            &ExtrudeParams::distance(2.0),
            3,
            Tolerance::default(),
        )
        .unwrap()
    }

    /// Every open curve end meets exactly one other curve end.
    fn assert_chains_close(cs: &[SectionCurve], eps: f64) {
        let ends: Vec<Vec3> = cs
            .iter()
            .filter(|c| !c.closed)
            .flat_map(|c| [c.start(), c.end()])
            .collect();
        for p in &ends {
            let n = ends.iter().filter(|q| q.distance(*p) <= eps).count();
            assert_eq!(n, 2, "{p:?} in {cs:?}");
        }
    }

    /// Every section point lies on the plane and on the body's faces.
    fn assert_on(cs: &[SectionCurve], body: &Body, plane: &Plane, eps: f64) {
        for c in cs {
            for i in 0..=16 {
                let p = c.curve.eval(c.interval.lerp(i as f64 / 16.0));
                assert!(plane.signed_distance(p).abs() <= eps, "{p:?} off the plane");
                let d = c
                    .faces
                    .iter()
                    .map(|f| body.faces[*f].surface.distance(p))
                    .fold(f64::INFINITY, f64::min);
                assert!(d <= eps, "{p:?} is {d} off its faces");
            }
        }
    }

    fn lines(cs: &[SectionCurve]) -> usize {
        cs.iter()
            .filter(|c| matches!(c.curve, Curve3::Line(_)))
            .count()
    }

    #[test]
    fn plate_with_a_hole_through_and_beside_the_hole() {
        let body = plate();
        let tol = Tolerance::default();
        // Through the hole's axis: two rectangles.
        let plane = Plane::new(Vec3::new(3.0, 0.0, 0.0), Vec3::X);
        let cs = section(&body, &plane, &tol);
        assert_eq!(cs.len(), 8, "{cs:?}");
        assert_eq!(lines(&cs), 8);
        assert_chains_close(&cs, 1e-9);
        let total: f64 = cs.iter().map(|c| c.length()).sum();
        assert!(
            (total - 2.0 * (2.0 * 2.0 + 2.0 * 2.0)).abs() < 1e-9,
            "{total}"
        );
        // Grazing the hole: the chord across it is a hair long, yet the
        // pieces of the plate on either side stay apart.
        for (x, expect) in [(3.999, 8), (4.001, 4), (3.0 + 0.5f64.sqrt(), 8)] {
            let plane = Plane::new(Vec3::new(x, 0.0, 0.0), Vec3::X);
            let cs = section(&body, &plane, &tol);
            assert_eq!(cs.len(), expect, "x = {x}: {cs:?}");
            assert_chains_close(&cs, 1e-9);
            assert_on(&cs, &body, &plane, 1e-9);
            let half = (1.0 - (x - 3.0) * (x - 3.0)).max(0.0).sqrt();
            let total: f64 = cs.iter().map(|c| c.length()).sum();
            // Top and bottom lose the chord, the hole adds two walls.
            let walls = if half > 0.0 {
                2.0 * 2.0 - 2.0 * 2.0 * half
            } else {
                0.0
            };
            let expect_len = 2.0 * 6.0 + 2.0 * 2.0 + walls;
            assert!(
                (total - expect_len).abs() < 1e-9,
                "x = {x}: {total} vs {expect_len}"
            );
        }
        // Across the hole's axis: an outline with a circular hole.
        let plane = Plane::new(Vec3::new(0.0, 0.0, 0.5), Vec3::Z);
        let cs = section(&body, &plane, &tol);
        assert_eq!(cs.len(), 5, "{cs:?}");
        let circle = cs.iter().find(|c| c.closed).unwrap();
        assert!(matches!(circle.curve, Curve3::Circle(_)));
        assert!((circle.length() - TAU).abs() < 1e-9);
    }

    #[test]
    fn boolean_results_section_like_the_solid_they_bound() {
        let t = Tolerance::default();
        let a = box_body(Vec3::ZERO, Vec3::new(8.0, 6.0, 4.0), 1, t).unwrap();
        let hole = cylinder_body(
            Frame::from_normal(Vec3::new(4.0, 3.0, -1.0), Vec3::Z),
            1.5,
            6.0,
            2,
            t,
        )
        .unwrap();
        let body = boolean(&a, &hole, BoolOp::Subtract, 3).unwrap();
        let plane = Plane::new(Vec3::new(0.0, 3.0, 0.0), Vec3::Y);
        let cs = section(&body, &plane, &t);
        assert_eq!(cs.len(), 8, "{cs:?}");
        assert_chains_close(&cs, 1e-6);
        assert_on(&cs, &body, &plane, 1e-6);
        let total: f64 = cs.iter().map(|c| c.length()).sum();
        let expect = 2.0 * (2.5 + 4.0 + 2.5 + 4.0);
        assert!((total - expect).abs() < 1e-6, "{total} vs {expect}");
    }

    #[test]
    fn oblique_cone_and_torus_sections_are_marched_into_closed_loops() {
        let t = Tolerance::default();
        let full = RevolveParams {
            axis_origin: Vec2::ZERO,
            axis_dir: Vec2::Y,
            angle: TAU,
        };
        // Cone about Y: apex (0, 4, 0), base radius 3.
        let mut sk = Sketch::new();
        sk.add_polyline(
            &[Vec2::ZERO, Vec2::new(3.0, 0.0), Vec2::new(0.0, 4.0)],
            true,
        );
        let profiles = extract_profiles(&sk, &t);
        let cone = revolve(&profiles[0], &Frame::IDENTITY, &full, 10, t).unwrap();
        let plane = Plane::new(Vec3::new(0.0, 1.5, 0.0), Vec3::new(0.3, 1.0, 0.0));
        let cs = section(&cone, &plane, &t);
        // One loop: the marched pieces either side of the seam are merged.
        assert_eq!(cs.len(), 1, "{cs:?}");
        assert!(cs[0].closed);
        assert!(matches!(cs[0].curve, Curve3::BSpline(_)));
        assert_on(&cs, &cone, &plane, 1e-4);
        // Torus about Y: tube radius 1 at distance 5.
        let mut sk = Sketch::new();
        sk.add_circle(Vec2::new(5.0, 0.0), 1.0);
        let profiles = extract_profiles(&sk, &t);
        let torus = revolve(&profiles[0], &Frame::IDENTITY, &full, 12, t).unwrap();
        // A plane through the centre, 60° off the axis, cuts the tube twice.
        let plane = Plane::new(Vec3::ZERO, Vec3::new(0.866, 0.5, 0.0));
        let cs = section(&torus, &plane, &t);
        assert_eq!(cs.len(), 2, "{cs:?}");
        assert!(cs.iter().all(|c| c.closed), "{cs:?}");
        assert_on(&cs, &torus, &plane, 1e-4);
        // Each loop is a little longer than the tube's circumference (the
        // cut is oblique): about an ellipse of semi-axes 1 and 1/cos 30°.
        for c in &cs {
            let l = c.length();
            assert!(l > TAU * 1.05 && l < TAU * 1.12, "{l}");
        }
    }
}

mod mesh_conversion {
    use super::check_body;
    use crate::boolean::{BoolOp, boolean};
    use crate::mesh::{PrismaticOptions, faceted_body, prismatic_body};
    use cad_brep::primitives::{box_body, cylinder_body};
    use cad_brep::tess::tessellate;
    use cad_brep::validate::euler_characteristic;
    use cad_geom::TessTol;
    use cad_math::{Frame, Tolerance, Vec3};

    /// The triangles of a body's tessellation as a welded mesh.
    fn mesh_of(b: &cad_brep::Body) -> cad_mesh::Mesh {
        let m = tessellate(b, &TessTol::default());
        let mut soup = Vec::new();
        for f in &m.faces {
            for &i in &f.indices {
                let p = f.positions[i as usize];
                soup.push([p.x as f32, p.y as f32, p.z as f32]);
            }
        }
        cad_mesh::Mesh::from_soup(&soup)
    }

    #[test]
    fn a_block_with_a_hole_comes_back_with_flat_sides_and_holed_caps() {
        let t = Tolerance::default();
        let a = box_body(Vec3::ZERO, Vec3::new(20.0, 10.0, 5.0), 1, t).unwrap();
        let c = cylinder_body(
            Frame::from_normal(Vec3::new(10.0, 5.0, -1.0), Vec3::Z),
            2.0,
            8.0,
            2,
            t,
        )
        .unwrap();
        let solid = boolean(&a, &c, BoolOp::Subtract, 3).unwrap();
        let mesh = mesh_of(&solid);
        let mesh_volume = mesh.props().volume;
        let (body, report) =
            prismatic_body(&mesh, 7, t, &PrismaticOptions::default(), None).unwrap();
        let (v, _) = check_body(&body);
        assert!(
            (v - mesh_volume).abs() / mesh_volume < 1e-6,
            "{v} vs {mesh_volume}"
        );
        // Six flat sides; the caps keep the hole as an inner loop; every
        // facet strip of the hole is a quad.
        let holes = body.loops.iter().filter(|(_, l)| !l.outer).count();
        assert_eq!(holes, 2);
        assert_eq!(report.triangles, 0, "{report:?}");
        assert_eq!(body.faces.len(), report.planes);
        assert!(body.faces.len() < mesh.triangle_count() / 2, "{report:?}");
        assert_eq!(euler_characteristic(&body).0, 0);
        // Faceted keeps every triangle.
        let f = faceted_body(&mesh, 8, t).unwrap();
        assert_eq!(f.faces.len(), mesh.triangle_count());
    }

    #[test]
    fn an_open_mesh_becomes_a_sheet_with_straight_borders() {
        // A 4 x 4 grid of squares, split into triangles, lying flat.
        let mut soup = Vec::new();
        for i in 0..4 {
            for j in 0..4 {
                let p = |x: i32, y: i32| [x as f32, y as f32, 0.0];
                let (a, b, c, d) = (p(i, j), p(i + 1, j), p(i + 1, j + 1), p(i, j + 1));
                soup.extend([a, b, c, a, c, d]);
            }
        }
        let mesh = cad_mesh::Mesh::from_soup(&soup);
        let (body, report) = prismatic_body(
            &mesh,
            1,
            Tolerance::default(),
            &PrismaticOptions::default(),
            None,
        )
        .unwrap();
        assert_eq!(report.planes, 1);
        assert_eq!(body.faces.len(), 1);
        // The border's middle points go: a square of four edges.
        assert_eq!(body.edges.len(), 4);
        assert!(!body.shells.iter().next().unwrap().1.closed);
    }
}

mod hybrid_conversion {
    use super::check_body;
    use crate::boolean::{BoolOp, boolean};
    use crate::hybrid::{HybridOptions, HybridReport, hybrid_body};
    use crate::revolve::{RevolveParams, revolve};
    use cad_brep::Body;
    use cad_brep::primitives::{box_body, cylinder_body};
    use cad_brep::tess::tessellate;
    use cad_geom::surface::SurfaceKind;
    use cad_geom::{Surface, TessTol};
    use cad_math::{Frame, Tolerance, Vec2, Vec3};
    use cad_sketch::{Sketch, extract_profiles};
    use std::f64::consts::TAU;

    /// The triangles of a body's tessellation as a welded mesh.
    fn mesh_of(b: &Body) -> cad_mesh::Mesh {
        cad_mesh::Mesh::from_soup(&soup_of(b, &TessTol::default()))
    }

    /// The corners of a body's tessellation triangles, in single precision
    /// (as an STL holds them).
    fn soup_of(b: &Body, tol: &TessTol) -> Vec<[f32; 3]> {
        let m = tessellate(b, tol);
        let mut soup = Vec::new();
        for f in &m.faces {
            for &i in &f.indices {
                let p = f.positions[i as usize];
                soup.push([p.x as f32, p.y as f32, p.z as f32]);
            }
        }
        soup
    }

    /// Edges of a triangle soup without exactly two triangles.
    fn open_edges(soup: &[[f32; 3]]) -> usize {
        let mut count: std::collections::HashMap<([u32; 3], [u32; 3]), u32> =
            std::collections::HashMap::new();
        for t in soup.chunks(3) {
            for k in 0..3 {
                let a = t[k].map(f32::to_bits);
                let b = t[(k + 1) % 3].map(f32::to_bits);
                *count.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        count.values().filter(|&&n| n != 2).count()
    }

    fn kinds(b: &Body) -> Vec<String> {
        let mut k: Vec<String> = b
            .faces
            .iter()
            .map(|(_, f)| format!("{:?}", f.surface.kind()))
            .collect();
        k.sort();
        k
    }

    /// Converts the tessellation of `original` and checks the result has the
    /// same faces, kinds and volume, and is valid.
    fn round_trip(original: &Body) -> (Body, HybridReport) {
        let mesh = mesh_of(original);
        let (body, report) = hybrid_body(
            &mesh,
            None,
            9,
            Tolerance::default(),
            &HybridOptions::default(),
        )
        .unwrap();
        assert!(!report.faceted && report.fallback.is_empty(), "{report:?}");
        assert_eq!(kinds(&body), kinds(original), "{report:?}");
        let (v0, _) = check_body(original);
        let (v, _) = check_body(&body);
        assert!((v - v0).abs() / v0 < 5e-3, "volume {v} vs {v0}");
        assert_eq!(report.max_gap, 0.0, "{report:?}");
        (body, report)
    }

    fn radius_of(b: &Body, kind: SurfaceKind) -> f64 {
        let s = b
            .faces
            .iter()
            .map(|(_, f)| &f.surface)
            .find(|s| s.kind() == kind)
            .unwrap();
        match s {
            Surface::Cylinder(c) => c.radius,
            Surface::Sphere(c) => c.radius,
            Surface::Torus(c) => c.minor,
            _ => panic!("no radius"),
        }
    }

    fn revolved(sk: &Sketch, angle: f64) -> Body {
        let profiles = extract_profiles(sk, &Tolerance::default());
        let params = RevolveParams {
            axis_origin: Vec2::ZERO,
            axis_dir: Vec2::Y,
            angle,
        };
        let frame = Frame::from_normal(Vec3::new(1.0, -2.0, 0.5), Vec3::new(0.2, -0.3, 1.0));
        revolve(&profiles[0], &frame, &params, 4, Tolerance::default()).unwrap()
    }

    #[test]
    fn a_box_comes_back_as_six_planes() {
        let t = Tolerance::default();
        let b = box_body(Vec3::new(-1.0, 2.0, 0.5), Vec3::new(9.0, 7.0, 4.0), 1, t).unwrap();
        let (_, report) = round_trip(&b);
        assert_eq!(report.planes, 6);
    }

    #[test]
    fn a_cylinder_comes_back_with_its_radius() {
        let t = Tolerance::default();
        let frame = Frame::from_normal(Vec3::new(1.0, 2.0, 3.0), Vec3::new(0.2, 0.3, 1.0));
        let b = cylinder_body(frame, 2.5, 6.0, 1, t).unwrap();
        let (h, report) = round_trip(&b);
        assert_eq!((report.planes, report.cylinders), (2, 1));
        let r = radius_of(&h, SurfaceKind::Cylinder);
        assert!((r - 2.5).abs() / 2.5 < 5e-3, "radius {r}");
    }

    #[test]
    fn a_block_with_a_hole_keeps_the_hole_cylindrical() {
        let t = Tolerance::default();
        let a = box_body(Vec3::ZERO, Vec3::new(20.0, 10.0, 5.0), 1, t).unwrap();
        let c = cylinder_body(
            Frame::from_normal(Vec3::new(10.0, 5.0, -1.0), Vec3::Z),
            2.0,
            8.0,
            2,
            t,
        )
        .unwrap();
        let solid = boolean(&a, &c, BoolOp::Subtract, 3).unwrap();
        let (h, report) = round_trip(&solid);
        assert_eq!((report.planes, report.cylinders), (6, 1));
        let r = radius_of(&h, SurfaceKind::Cylinder);
        assert!((r - 2.0).abs() / 2.0 < 5e-3, "radius {r}");
        // The hole's circles are exact.
        let circles = h
            .edges
            .iter()
            .filter(|(_, e)| matches!(e.curve, cad_geom::Curve3::Circle(_)))
            .count();
        assert_eq!(circles, 2);
    }

    #[test]
    fn a_frustum_comes_back_conical() {
        let mut sk = Sketch::new();
        sk.add_polyline(
            &[
                Vec2::ZERO,
                Vec2::new(3.0, 0.0),
                Vec2::new(2.0, 4.0),
                Vec2::new(0.0, 4.0),
            ],
            true,
        );
        let b = revolved(&sk, TAU);
        let (_, report) = round_trip(&b);
        assert_eq!((report.planes, report.cones), (2, 1));
    }

    #[test]
    fn a_pointed_cone_gets_its_apex() {
        let mut sk = Sketch::new();
        sk.add_polyline(
            &[Vec2::ZERO, Vec2::new(3.0, 0.0), Vec2::new(0.0, 4.0)],
            true,
        );
        let b = revolved(&sk, TAU);
        let (_, report) = round_trip(&b);
        assert_eq!((report.planes, report.cones), (1, 1));
    }

    #[test]
    fn a_domed_cylinder_gets_a_spherical_cap() {
        // A cylinder of radius 5 capped by a sphere of radius 8 (meeting it
        // at an angle, so the cap is its own face group).
        let c = 6.0 - 39f64.sqrt();
        let mut sk = Sketch::new();
        sk.add_line(Vec2::new(0.0, 8.0 + c), Vec2::ZERO);
        sk.add_line(Vec2::ZERO, Vec2::new(5.0, 0.0));
        sk.add_line(Vec2::new(5.0, 0.0), Vec2::new(5.0, 6.0));
        sk.add_arc(
            Vec2::new(0.0, c),
            Vec2::new(5.0, 6.0),
            Vec2::new(0.0, 8.0 + c),
        );
        let b = revolved(&sk, TAU);
        let (h, report) = round_trip(&b);
        assert_eq!((report.planes, report.cylinders, report.spheres), (1, 1, 1));
        let r = radius_of(&h, SurfaceKind::Sphere);
        assert!((r - 8.0).abs() / 8.0 < 5e-3, "radius {r}");
    }

    /// A cylinder of radius 5 and height 6 whose top is a sphere of radius
    /// `big`, bulging out or dished in.
    fn domed(big: f64, dished: bool) -> Body {
        let rise = big - (big * big - 25.0).sqrt();
        let mut sk = Sketch::new();
        if dished {
            let c = 6.0 + big - rise;
            sk.add_line(Vec2::new(0.0, 6.0 - rise), Vec2::ZERO);
            sk.add_line(Vec2::ZERO, Vec2::new(5.0, 0.0));
            sk.add_line(Vec2::new(5.0, 0.0), Vec2::new(5.0, 6.0));
            sk.add_arc(
                Vec2::new(0.0, c),
                Vec2::new(0.0, 6.0 - rise),
                Vec2::new(5.0, 6.0),
            );
        } else {
            let c = 6.0 + rise - big;
            sk.add_line(Vec2::new(0.0, 6.0 + rise), Vec2::ZERO);
            sk.add_line(Vec2::ZERO, Vec2::new(5.0, 0.0));
            sk.add_line(Vec2::new(5.0, 0.0), Vec2::new(5.0, 6.0));
            sk.add_arc(
                Vec2::new(0.0, c),
                Vec2::new(5.0, 6.0),
                Vec2::new(0.0, 6.0 + rise),
            );
        }
        revolved(&sk, TAU)
    }

    /// A cylinder of radius 5 whose top is a revolved spline.
    fn spline_topped() -> Body {
        let mut sk = Sketch::new();
        sk.add_polyline(
            &[
                Vec2::new(0.0, 7.5),
                Vec2::ZERO,
                Vec2::new(5.0, 0.0),
                Vec2::new(5.0, 6.0),
            ],
            false,
        );
        sk.add_spline(
            &[
                Vec2::new(5.0, 6.0),
                Vec2::new(3.5, 7.8),
                Vec2::new(2.0, 6.8),
                Vec2::new(0.0, 7.5),
            ],
            false,
        );
        revolved(&sk, TAU)
    }

    #[test]
    fn a_revolved_spline_rim_tessellates_watertight() {
        // The rim is the spline surface's iso-line v = 0; its pcurve gives
        // some samples a v of ~1e-49, which the triangulation refused, so
        // the top skipped those rim points and left a crack against the
        // cylinder (and the hybrid body an open shell). Densities that put
        // samples there: 5°, and 15° with a coarse chord.
        let b = spline_topped();
        for (chord, deg) in [(0.02, 5.0), (0.002, 8.0), (0.05, 15.0), (0.1, 25.0)] {
            let tol = TessTol {
                chord,
                angle: f64::to_radians(deg),
                max_len: 0.0,
            };
            let soup = soup_of(&b, &tol);
            assert_eq!(open_edges(&soup), 0, "chord {chord} angle {deg}");
            if deg == 15.0 {
                let mesh = cad_mesh::Mesh::from_soup(&soup);
                let (h, _) = hybrid_body(
                    &mesh,
                    None,
                    9,
                    Tolerance::default(),
                    &HybridOptions::default(),
                )
                .unwrap();
                assert!(h.shells.iter().all(|(_, s)| s.closed));
                assert!(cad_brep::validate::validate(&h).is_empty());
            }
        }
    }

    #[test]
    fn a_freeform_top_stays_faceted_on_an_exact_cylinder() {
        // A cylinder whose top is a revolved spline: no analytic surface
        // fits the top, so its triangles become planar faces whose corners
        // on the rim lie on the cylinder.
        let b = spline_topped();
        let mesh = mesh_of(&b);
        let (h, report) = hybrid_body(
            &mesh,
            None,
            9,
            Tolerance::default(),
            &HybridOptions::default(),
        )
        .unwrap();
        assert_eq!(
            (report.planes, report.cylinders, report.freeform),
            (1, 1, 1),
            "{report:?}"
        );
        assert!(report.facets + report.flat > 10, "{report:?}");
        assert!(h.shells.iter().all(|(_, s)| s.closed));
        let (v0, _) = check_body(&b);
        let (v, _) = check_body(&h);
        assert!((v - v0).abs() / v0 < 1e-2, "volume {v} vs {v0}");
        let r = radius_of(&h, SurfaceKind::Cylinder);
        assert!((r - 5.0).abs() / 5.0 < 5e-3, "radius {r}");
    }

    #[test]
    fn a_t_junction_closed_by_a_flat_triangle_stays_closed() {
        // A unit cube whose top has a vertex in the middle of its front
        // edge; the front face does not, and a zero-area triangle fills the
        // gap (as exporters write it).
        let p = |x: f32, y: f32, z: f32| [x, y, z];
        let positions = vec![
            p(0.0, 0.0, 0.0),
            p(1.0, 0.0, 0.0),
            p(1.0, 1.0, 0.0),
            p(0.0, 1.0, 0.0),
            p(0.0, 0.0, 1.0),
            p(1.0, 0.0, 1.0),
            p(1.0, 1.0, 1.0),
            p(0.0, 1.0, 1.0),
            p(0.5, 0.0, 1.0),
        ];
        let triangles = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 8, 7],
            [8, 6, 7],
            [8, 5, 6],
            [0, 1, 5],
            [0, 5, 4],
            [3, 7, 6],
            [3, 6, 2],
            [0, 4, 7],
            [0, 7, 3],
            [1, 2, 6],
            [1, 6, 5],
            [4, 5, 8],
        ];
        let mesh = cad_mesh::Mesh::new(positions, triangles);
        let t = Tolerance::default();
        let (h, report) = hybrid_body(&mesh, None, 1, t, &HybridOptions::default()).unwrap();
        assert_eq!(report.planes, 6, "{report:?}");
        assert!(h.shells.iter().all(|(_, s)| s.closed));
        let (v, _) = check_body(&h);
        assert!((v - 1.0).abs() < 1e-9, "volume {v}");
        let (p, _) = crate::mesh::prismatic_body(
            &mesh,
            2,
            t,
            &crate::mesh::PrismaticOptions::default(),
            None,
        )
        .unwrap();
        assert!(p.shells.iter().all(|(_, s)| s.closed));
        let (v, _) = check_body(&p);
        assert!((v - 1.0).abs() < 1e-9, "volume {v}");
    }

    #[test]
    fn a_box_with_a_ball_top_keeps_its_four_sided_cap() {
        // A square column whose top is the cap of a sphere: the cap's loop
        // is four arcs round the pole.
        let mut sk = Sketch::new();
        sk.add_line(Vec2::new(0.0, -8.0), Vec2::new(0.0, 8.0));
        sk.add_arc(Vec2::ZERO, Vec2::new(0.0, -8.0), Vec2::new(0.0, 8.0));
        let profiles = extract_profiles(&sk, &Tolerance::default());
        let params = RevolveParams {
            axis_origin: Vec2::ZERO,
            axis_dir: Vec2::Y,
            angle: TAU,
        };
        let ball = revolve(
            &profiles[0],
            &Frame::from_normal(Vec3::ZERO, Vec3::Y),
            &params,
            5,
            Tolerance::default(),
        )
        .unwrap();
        let t = Tolerance::default();
        let column = box_body(Vec3::new(-3.0, -3.0, 0.0), Vec3::new(3.0, 3.0, 12.0), 6, t).unwrap();
        let b = boolean(&column, &ball, BoolOp::Intersect, 7).unwrap();
        let (h, report) = round_trip(&b);
        assert_eq!((report.planes, report.spheres), (5, 1));
        let r = radius_of(&h, SurfaceKind::Sphere);
        assert!((r - 8.0).abs() / 8.0 < 5e-3, "radius {r}");
    }

    #[test]
    fn shallow_and_dished_spherical_tops() {
        for (big, dished) in [(40.0, false), (8.0, true), (40.0, true)] {
            let b = domed(big, dished);
            let (h, report) = round_trip(&b);
            assert_eq!(
                (report.planes, report.cylinders, report.spheres),
                (1, 1, 1),
                "{big} {dished}"
            );
            let r = radius_of(&h, SurfaceKind::Sphere);
            assert!((r - big).abs() / big < 5e-3, "radius {r}");
        }
    }

    #[test]
    fn a_quarter_elbow_comes_back_toroidal() {
        // A tube bent through a right angle: a torus band between two
        // round ends.
        let mut sk = Sketch::new();
        sk.add_circle(Vec2::new(6.0, 0.0), 1.5);
        let b = revolved(&sk, TAU / 4.0);
        let (h, report) = round_trip(&b);
        assert_eq!((report.planes, report.tori), (2, 1));
        let r = radius_of(&h, SurfaceKind::Torus);
        assert!((r - 1.5).abs() / 1.5 < 5e-3, "radius {r}");
    }
}

/// A triangle from a scanned ocarina whose normal is a hair off vertical:
/// its frame used to be skewed, so its pcurves missed their edges.
#[test]
#[allow(clippy::excessive_precision)] // the file's exact values
fn a_nearly_horizontal_triangle_converts_cleanly() {
    let m = cad_mesh::Mesh::new(
        vec![
            [38.785518646240234, 26.9930419921875, 45.03301239013672],
            [39.1978874206543, 27.960798263549805, 45.03301239013672],
            [33.68119812011719, 30.369163513183594, 45.03281021118164],
        ],
        vec![[0, 1, 2]],
    );
    let b = crate::mesh::faceted_body(&m, 1, Tolerance::default()).unwrap();
    let issues = validate(&b);
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn union_with_twin_edges_on_coplanar_ends_keeps_pcurves() {
    // A cove-shaped prism tucked into an L, its ends flush with the L's: the
    // end faces share edges whose stored twin has another parameterisation.
    let tol = Tolerance::default();
    let p0 = cad_math::Point3::ZERO;
    let a =
        cad_brep::primitives::box_body(p0, cad_math::Point3::new(10.0, 10.0, 2.0), 1, tol).unwrap();
    let b =
        cad_brep::primitives::box_body(p0, cad_math::Point3::new(2.0, 10.0, 10.0), 1, tol).unwrap();
    let l = crate::boolean(&a, &b, crate::BoolOp::Union, 1).unwrap();
    let mut sk = Sketch::new();
    let o = Vec2::new(2.0, 2.0);
    sk.add_line(o, Vec2::new(3.5, 2.0));
    sk.add_line(Vec2::new(2.0, 3.5), o);
    sk.add_arc(
        Vec2::new(3.5, 3.5),
        Vec2::new(2.0, 3.5),
        Vec2::new(3.5, 2.0),
    );
    let profile = extract_profiles(&sk, &tol).into_iter().next().unwrap();
    let frame = Frame {
        origin: cad_math::Point3::new(0.0, 10.0, 0.0),
        x: Vec3::X,
        y: Vec3::Z,
        z: -Vec3::Y,
    };
    let cove = extrude(&profile, &frame, &ExtrudeParams::distance(10.0), 2, tol).unwrap();
    let u = crate::boolean(&l, &cove, crate::BoolOp::Union, 3).unwrap();
    let (v, _) = check_body(&u);
    let want = 360.0 + (2.25 - PI * 2.25 / 4.0) * 10.0;
    assert!((v - want).abs() / want < 1e-3, "{v} vs {want}");
}

#[test]
fn split_a_box_and_a_cylinder_by_planes() {
    let tol = Tolerance::default();
    let b = cad_brep::primitives::box_body(
        cad_math::Point3::ZERO,
        cad_math::Point3::new(20.0, 10.0, 10.0),
        1,
        tol,
    )
    .unwrap();
    let plane = cad_math::Plane::new(cad_math::Point3::new(5.0, 0.0, 0.0), Vec3::X);
    let (above, below) = crate::ops::split_by_plane(&b, &plane, 2).unwrap();
    let (va, _) = check_body(&above);
    let (vb, _) = check_body(&below);
    assert!(
        (va - 1500.0).abs() < 1e-6 && (vb - 500.0).abs() < 1e-6,
        "{va} {vb}"
    );
    // A slanted cut through a cylinder keeps the whole volume.
    let c = cad_brep::primitives::cylinder_body(Frame::IDENTITY, 5.0, 10.0, 3, tol).unwrap();
    let plane = cad_math::Plane::new(
        cad_math::Point3::new(0.0, 0.0, 5.0),
        Vec3::new(0.3, 0.0, 1.0).normalize(),
    );
    let (a, d) = crate::ops::split_by_plane(&c, &plane, 4).unwrap();
    let (va, _) = check_body(&a);
    let (vd, _) = check_body(&d);
    let whole = PI * 25.0 * 10.0;
    assert!(
        ((va + vd) - whole).abs() / whole < 2e-3,
        "{va} + {vd} vs {whole}"
    );
    assert!((va - whole / 2.0).abs() / whole < 5e-3, "{va}");
    // A plane beside the body cuts nothing.
    let away = cad_math::Plane::new(cad_math::Point3::new(0.0, 0.0, 50.0), Vec3::Z);
    assert!(crate::ops::split_by_plane(&c, &away, 5).is_err());
}

#[test]
fn a_second_cut_through_a_face_with_a_hole_keeps_the_hole_open() {
    // Regression: splitting a face that already has an inner loop gave the
    // hole's own region back as a face, capping the first hole.
    let tol = Tolerance::default();
    let block =
        cad_brep::primitives::box_body(Vec3::ZERO, Vec3::new(40.0, 40.0, 20.0), 1, tol).unwrap();
    let pin = |x: f64| {
        let f = Frame::from_normal(Vec3::new(x, 20.0, -5.0), Vec3::Z);
        cad_brep::primitives::cylinder_body(f, 2.5, 30.0, 2, tol).unwrap()
    };
    let one = crate::boolean(&block, &pin(10.0), crate::BoolOp::Subtract, 3).unwrap();
    let two = crate::boolean(&one, &pin(30.0), crate::BoolOp::Subtract, 4).unwrap();
    // Six box faces and two bores.
    assert_eq!(two.faces.len(), 8);
    let (v, _) = check_body(&two);
    let want = 32000.0 - 2.0 * PI * 6.25 * 20.0;
    assert!((v - want).abs() / want < 1e-3, "volume {v} vs {want}");
}

#[test]
fn a_body_against_its_own_copy() {
    // Regression: coincident bodies found no crossing and classified a
    // vertex on the boundary as outside, so A - A gave A back.
    let tol = Tolerance::default();
    let a =
        cad_brep::primitives::box_body(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0), 1, tol).unwrap();
    let b =
        cad_brep::primitives::box_body(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0), 2, tol).unwrap();
    let d = crate::boolean(&a, &b, crate::BoolOp::Subtract, 3).unwrap();
    assert!(d.faces.is_empty(), "{} faces left", d.faces.len());
    let u = crate::boolean(&a, &b, crate::BoolOp::Union, 3).unwrap();
    let (v, _) = check_body(&u);
    assert!((v - 1000.0).abs() < 1.0, "{v}");
    let i = crate::boolean(&a, &b, crate::BoolOp::Intersect, 3).unwrap();
    let (v, _) = check_body(&i);
    assert!((v - 1000.0).abs() < 1.0, "{v}");
}

#[test]
fn boxes_overlapping_by_a_hundredth_of_a_millimetre_intersect() {
    // The tangency slop of the boolean once came from the model's size and
    // merged the two ends of a thin overlap: the intersection lost its
    // sides and its volume.
    use cad_brep::primitives::box_body;
    use cad_math::Point3;
    let t = Tolerance::default();
    let tessellate = |b: &Body, tol: &TessTol| tessellate_with_cache(b, tol).0;
    for d in [0.02, 0.0165, 0.01, 0.001] {
        let a = box_body(
            Point3::new(15.0, 18.0, 18.0 + d),
            Point3::new(25.0, 22.0, 20.0 + d),
            1,
            t,
        )
        .unwrap();
        let b = box_body(
            Point3::new(10.0, 10.0, 20.0),
            Point3::new(30.0, 30.0, 30.0),
            2,
            t,
        )
        .unwrap();
        let c = crate::boolean(&a, &b, crate::BoolOp::Intersect, 3).unwrap();
        assert!(validate(&c).is_empty(), "{d}: {:?}", validate(&c));
        let v = mass_props(&tessellate(&c, &TessTol::coarse())).volume;
        assert!((v - 40.0 * d).abs() < 1e-6 * 40.0 + 1e-9, "{d}: {v}");
    }
}

/// A plane through two opposite edges of a box: the cut runs along those
/// edges, and the slab's face must still be trimmed to the box.
#[test]
fn split_through_box_edges_trims_the_cut_face() {
    use cad_brep::primitives::box_body;
    use cad_math::Point3;
    let t = Tolerance::default();
    let b = box_body(Point3::splat(-5.0), Point3::splat(5.0), 1, t).unwrap();
    let n = Vec3::new(-1.0, 1.0, 0.0).normalize();
    let (a, c) = crate::split_by_plane(&b, &cad_math::Plane::new(Point3::ZERO, n), 2).unwrap();
    for piece in [&a, &c] {
        assert!(validate(piece).is_empty(), "{:?}", validate(piece));
        assert_eq!(
            (piece.faces.len(), piece.edges.len(), piece.vertices.len()),
            (5, 9, 6)
        );
        let bb = piece.bbox();
        assert!(bb.min.min_element() >= -5.0 - 1e-6 && bb.max.max_element() <= 5.0 + 1e-6);
        let v = mass_props(&tessellate_with_cache(piece, &TessTol::fine()).0).volume;
        assert!((v - 500.0).abs() < 0.5, "{v}");
    }
}

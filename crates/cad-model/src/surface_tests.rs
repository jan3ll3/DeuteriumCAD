//! Tests of the surface operations: areas and volumes against analytic
//! values, and valid topology.

use crate::extrude::{ExtrudeParams, extrude, extrude_surface};
use crate::revolve::{RevolveParams, revolve_surface};
use crate::surface::*;
use cad_brep::Body;
use cad_brep::props::mass_props;
use cad_brep::tess::tessellate;
use cad_brep::validate::validate;
use cad_geom::TessTol;
use cad_math::{Frame, Tolerance, Vec2, Vec3};
use cad_sketch::{Sketch, extract_profiles};
use std::f64::consts::{PI, TAU};

fn tol() -> Tolerance {
    Tolerance::default()
}

fn fine() -> TessTol {
    TessTol {
        chord: 0.002,
        angle: 3f64.to_radians(),
        max_len: 0.0,
    }
}

fn props(b: &Body) -> (f64, f64) {
    let issues = validate(b);
    assert!(issues.is_empty(), "{issues:?}");
    let mp = mass_props(&tessellate(b, &fine()));
    (mp.volume, mp.area)
}

fn is_sheet(b: &Body) -> bool {
    !b.shells.is_empty() && b.shells.iter().all(|(_, s)| !s.closed)
}

fn is_solid(b: &Body) -> bool {
    !b.shells.is_empty() && b.shells.iter().all(|(_, s)| s.closed)
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs()
}

fn chains(sk: &Sketch) -> Vec<Vec<cad_sketch::ProfileSegment>> {
    chain_segments(sketch_segments(sk, &[]), &tol()).unwrap()
}

#[test]
fn open_polyline_chains_head_to_tail() {
    let mut sk = Sketch::new();
    // Drawn out of order: the middle line first.
    sk.add_line(Vec2::new(10.0, 0.0), Vec2::new(10.0, 5.0));
    sk.add_line(Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0));
    sk.add_line(Vec2::new(4.0, 5.0), Vec2::new(10.0, 5.0));
    let cs = chains(&sk);
    assert_eq!(cs.len(), 1);
    let c = &cs[0];
    assert_eq!(c.len(), 3);
    for w in c.windows(2) {
        assert!(w[0].end().distance(w[1].start()) < 1e-9);
    }
    assert!(!chain_is_closed(c, &tol()));
    // A third curve at a joint is refused.
    sk.add_line(Vec2::new(10.0, 0.0), Vec2::new(15.0, -3.0));
    assert!(chain_segments(sketch_segments(&sk, &[]), &tol()).is_err());
}

#[test]
fn extrude_open_curves_into_a_sheet() {
    let mut sk = Sketch::new();
    sk.add_line(Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0));
    sk.add_line(Vec2::new(10.0, 0.0), Vec2::new(10.0, 5.0));
    let b = extrude_surface(
        &chains(&sk),
        &Frame::IDENTITY,
        &ExtrudeParams::distance(4.0),
        3,
        tol(),
    )
    .unwrap();
    assert!(is_sheet(&b));
    assert_eq!(b.faces.len(), 2);
    let (_, area) = props(&b);
    assert!(rel(area, 60.0) < 1e-9, "{area}");

    // An arc: half a cylinder.
    let mut sk = Sketch::new();
    sk.add_arc(Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(-5.0, 0.0));
    let b = extrude_surface(
        &chains(&sk),
        &Frame::IDENTITY,
        &ExtrudeParams::symmetric(3.0),
        3,
        tol(),
    )
    .unwrap();
    let (_, area) = props(&b);
    assert!(rel(area, PI * 5.0 * 3.0) < 1e-3, "{area}");

    // A circle: an open tube.
    let mut sk = Sketch::new();
    sk.add_circle(Vec2::ZERO, 2.0);
    let b = extrude_surface(
        &chains(&sk),
        &Frame::IDENTITY,
        &ExtrudeParams::distance(5.0),
        3,
        tol(),
    )
    .unwrap();
    assert!(is_sheet(&b));
    let (_, area) = props(&b);
    assert!(rel(area, 2.0 * PI * 2.0 * 5.0) < 1e-3, "{area}");
}

#[test]
fn revolve_curves_into_sheets() {
    let mut sk = Sketch::new();
    sk.add_line(Vec2::new(10.0, 0.0), Vec2::new(10.0, 20.0));
    let full = RevolveParams {
        axis_origin: Vec2::ZERO,
        axis_dir: Vec2::Y,
        angle: 2.0 * PI,
    };
    let b = revolve_surface(&chains(&sk), &Frame::IDENTITY, &full, 4, tol()).unwrap();
    assert!(is_sheet(&b));
    let (_, area) = props(&b);
    assert!(rel(area, 2.0 * PI * 10.0 * 20.0) < 1e-3, "{area}");

    // A quarter arc from the axis: a hemisphere, here half of it.
    let mut sk = Sketch::new();
    sk.add_arc(Vec2::ZERO, Vec2::new(6.0, 0.0), Vec2::new(0.0, 6.0));
    let half = RevolveParams { angle: PI, ..full };
    let b = revolve_surface(&chains(&sk), &Frame::IDENTITY, &half, 4, tol()).unwrap();
    let (_, area) = props(&b);
    assert!(rel(area, PI * 36.0) < 1e-3, "{area}");
    // Curves on both sides of the axis are refused.
    let mut sk = Sketch::new();
    sk.add_line(Vec2::new(-3.0, 0.0), Vec2::new(4.0, 2.0));
    assert!(revolve_surface(&chains(&sk), &Frame::IDENTITY, &full, 4, tol()).is_err());
}

#[test]
fn patch_fills_a_profile_and_keeps_its_holes() {
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::ZERO, Vec2::new(6.0, 4.0));
    sk.add_circle(Vec2::new(3.0, 2.0), 1.0);
    let profiles = extract_profiles(&sk, &tol());
    let plate = profiles.iter().find(|p| !p.holes.is_empty()).unwrap();
    let frame = Frame::IDENTITY.translated(Vec3::Z * 2.0);
    let b = patch(plate, &frame, 5, tol()).unwrap();
    assert!(is_sheet(&b));
    assert_eq!(b.faces.len(), 1);
    let (_, area) = props(&b);
    assert!(rel(area, 24.0 - PI) < 1e-3, "{area}");
    assert!(
        b.vertices
            .iter()
            .all(|(_, v)| (v.point.z - 2.0).abs() < 1e-9)
    );
}

fn square_sketch(half: f64) -> Sketch {
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::splat(-half), Vec2::splat(half));
    sk
}

fn circle_sketch(r: f64) -> Sketch {
    let mut sk = Sketch::new();
    sk.add_circle(Vec2::ZERO, r);
    sk
}

fn loft_of(sketches: &[(Sketch, f64)], solid: bool) -> ModelResult<Body> {
    let cs: Vec<(Vec<cad_sketch::ProfileSegment>, Frame)> = sketches
        .iter()
        .map(|(sk, z)| {
            let mut c = chains(sk);
            assert_eq!(c.len(), 1);
            (c.remove(0), Frame::IDENTITY.translated(Vec3::Z * *z))
        })
        .collect();
    let sections: Vec<LoftSection> = cs
        .iter()
        .map(|(c, f)| LoftSection {
            chain: c,
            frame: *f,
        })
        .collect();
    loft(&sections, solid, 6, tol())
}

use crate::ModelResult;

#[test]
fn loft_square_to_square_is_a_box() {
    let b = loft_of(
        &[(square_sketch(5.0), 0.0), (square_sketch(5.0), 10.0)],
        true,
    )
    .unwrap();
    assert!(is_solid(&b));
    assert_eq!(b.faces.len(), 6);
    let (v, a) = props(&b);
    assert!(rel(v, 1000.0) < 1e-9, "{v}");
    assert!(rel(a, 600.0) < 1e-9, "{a}");
    let s = loft_of(
        &[(square_sketch(5.0), 0.0), (square_sketch(5.0), 10.0)],
        false,
    )
    .unwrap();
    assert!(is_sheet(&s));
    let (_, a) = props(&s);
    assert!(rel(a, 400.0) < 1e-9, "{a}");
}

#[test]
fn loft_circle_to_circle_is_a_frustum() {
    let b = loft_of(
        &[(circle_sketch(5.0), 0.0), (circle_sketch(3.0), 10.0)],
        true,
    )
    .unwrap();
    assert!(is_solid(&b));
    let (v, _) = props(&b);
    let expected = PI * 10.0 / 3.0 * (25.0 + 15.0 + 9.0);
    assert!(rel(v, expected) < 1e-3, "{v} vs {expected}");
    // Three sections: a smooth bulge through the middle one.
    let b = loft_of(
        &[
            (circle_sketch(3.0), 0.0),
            (circle_sketch(5.0), 5.0),
            (circle_sketch(3.0), 10.0),
        ],
        true,
    )
    .unwrap();
    let (v, _) = props(&b);
    assert!(v > PI * 9.0 * 10.0 && v < PI * 25.0 * 10.0, "{v}");
}

#[test]
fn loft_square_to_circle_resamples() {
    let b = loft_of(
        &[(square_sketch(5.0), 0.0), (circle_sketch(4.0), 8.0)],
        true,
    )
    .unwrap();
    assert!(is_solid(&b));
    let (v, _) = props(&b);
    // Between the circle's cylinder and the square's prism.
    assert!(v > PI * 16.0 * 8.0 * 0.9 && v < 100.0 * 8.0, "{v}");
    // Open and closed sections do not mix.
    let mut open = Sketch::new();
    open.add_line(Vec2::ZERO, Vec2::X * 4.0);
    assert!(loft_of(&[(open, 0.0), (circle_sketch(4.0), 8.0)], false).is_err());
}

#[test]
fn offset_moves_faces_along_their_normals() {
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::ZERO, Vec2::new(10.0, 6.0));
    let profiles = extract_profiles(&sk, &tol());
    let plate = patch(&profiles[0], &Frame::IDENTITY, 5, tol()).unwrap();
    let up = offset_faces(&plate, &[], 3.0, 7).unwrap();
    let (_, a) = props(&up);
    assert!(rel(a, 60.0) < 1e-9);
    assert!((up.bbox().min.z - 3.0).abs() < 1e-9);

    // A half cylinder (normals outward from the axis or inward, depending
    // on how the arc runs): the offset's radius changes by the distance.
    let mut sk = Sketch::new();
    sk.add_arc(Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(-5.0, 0.0));
    let half = extrude_surface(
        &chains(&sk),
        &Frame::IDENTITY,
        &ExtrudeParams::distance(4.0),
        3,
        tol(),
    )
    .unwrap();
    let off = offset_faces(&half, &[], 1.0, 8).unwrap();
    let (_, a) = props(&off);
    let outward = PI * 6.0 * 4.0;
    let inward = PI * 4.0 * 4.0;
    assert!(rel(a, outward) < 1e-3 || rel(a, inward) < 1e-3, "{a}");

    // The faces of a box separate at its sharp edges.
    let solid = extrude(
        &profiles[0],
        &Frame::IDENTITY,
        &ExtrudeParams::distance(2.0),
        1,
        tol(),
    )
    .unwrap();
    let shell = offset_faces(&solid, &[], 1.0, 9).unwrap();
    assert_eq!(shell.faces.len(), 6);
    assert!(is_sheet(&shell));
    let (_, a) = props(&shell);
    assert!(rel(a, 2.0 * 60.0 + 2.0 * (10.0 + 6.0) * 2.0) < 1e-9, "{a}");
}

#[test]
fn offset_of_a_freeform_face_is_fitted() {
    // A twisted ruled sheet (one B-spline face).
    let mut a = Sketch::new();
    a.add_line(Vec2::new(-5.0, 0.0), Vec2::new(5.0, 0.0));
    let mut b = Sketch::new();
    b.add_line(Vec2::new(0.0, -5.0), Vec2::new(0.0, 5.0));
    let sheet = loft_of(&[(a, 0.0), (b, 10.0)], false).unwrap();
    assert!(matches!(
        sheet.faces.iter().next().unwrap().1.surface,
        cad_geom::Surface::BSpline(_)
    ));
    let off = offset_faces(&sheet, &[], 0.5, 8).unwrap();
    props(&off);
}

#[test]
fn thicken_a_plate_and_a_curved_strip() {
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::ZERO, Vec2::new(10.0, 6.0));
    let profiles = extract_profiles(&sk, &tol());
    let plate = patch(&profiles[0], &Frame::IDENTITY, 5, tol()).unwrap();
    for (t, sym) in [(2.0, false), (-2.0, false), (2.0, true)] {
        let b = thicken(&plate, t, sym, 7).unwrap();
        assert!(is_solid(&b), "{t} {sym}");
        assert_eq!(b.faces.len(), 6);
        let (v, _) = props(&b);
        assert!(rel(v, 120.0) < 1e-9, "{v}");
        let bb = b.bbox();
        let (lo, hi) = if sym {
            (-1.0, 1.0)
        } else if t > 0.0 {
            (0.0, 2.0)
        } else {
            (-2.0, 0.0)
        };
        assert!((bb.min.z - lo).abs() < 1e-9 && (bb.max.z - hi).abs() < 1e-9);
    }
    // A plate with a hole keeps the hole.
    sk.add_circle(Vec2::new(5.0, 3.0), 1.0);
    let profiles = extract_profiles(&sk, &tol());
    let holed = profiles.iter().find(|p| !p.holes.is_empty()).unwrap();
    let plate = patch(holed, &Frame::IDENTITY, 5, tol()).unwrap();
    let b = thicken(&plate, 1.5, false, 7).unwrap();
    let (v, _) = props(&b);
    assert!(rel(v, (60.0 - PI) * 1.5) < 1e-3, "{v}");

    // Half a cylinder of radius 5, 1 thick: a half annulus.
    let mut sk = Sketch::new();
    sk.add_arc(Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(-5.0, 0.0));
    let half = extrude_surface(
        &chains(&sk),
        &Frame::IDENTITY,
        &ExtrudeParams::distance(4.0),
        3,
        tol(),
    )
    .unwrap();
    let b = thicken(&half, 1.0, false, 9).unwrap();
    assert!(is_solid(&b));
    let (v, _) = props(&b);
    let outward = PI / 2.0 * (36.0 - 25.0) * 4.0;
    let inward = PI / 2.0 * (25.0 - 16.0) * 4.0;
    assert!(rel(v, outward) < 1e-3 || rel(v, inward) < 1e-3, "{v}");

    // Sharp edges are refused rather than left open.
    let mut sk = Sketch::new();
    sk.add_line(Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0));
    sk.add_line(Vec2::new(10.0, 0.0), Vec2::new(10.0, 5.0));
    let l = extrude_surface(
        &chains(&sk),
        &Frame::IDENTITY,
        &ExtrudeParams::distance(4.0),
        3,
        tol(),
    )
    .unwrap();
    assert!(thicken(&l, 1.0, false, 9).is_err());
}

#[test]
fn thicken_a_freeform_sheet() {
    let mut a = Sketch::new();
    a.add_line(Vec2::new(-5.0, 0.0), Vec2::new(5.0, 0.0));
    let mut b = Sketch::new();
    b.add_line(Vec2::new(-5.0, 2.0), Vec2::new(5.0, -2.0));
    let sheet = loft_of(&[(a, 0.0), (b, 10.0)], false).unwrap();
    let (_, area) = props(&sheet);
    let t = 0.2;
    let thick = thicken(&sheet, t, true, 7).unwrap();
    assert!(is_solid(&thick));
    let (v, _) = props(&thick);
    assert!(rel(v, area * t) < 5e-3, "{v} vs {}", area * t);
}

#[test]
fn unstitch_and_stitch_a_box() {
    let sk = square_sketch(5.0);
    let profiles = extract_profiles(&sk, &tol());
    let solid = extrude(
        &profiles[0],
        &Frame::IDENTITY,
        &ExtrudeParams::distance(10.0),
        1,
        tol(),
    )
    .unwrap();
    let pieces = unstitch(&solid).unwrap();
    assert_eq!(pieces.len(), 6);
    for p in &pieces {
        assert!(is_sheet(p));
        validate(p)
            .is_empty()
            .then_some(())
            .expect("valid face body");
    }
    // Turn one piece over: stitching puts it back the right way.
    let mut pieces = pieces;
    pieces[2].reverse_all();
    let refs: Vec<&Body> = pieces.iter().collect();
    let b = stitch(&refs, 1e-3, 2).unwrap();
    assert!(is_solid(&b));
    let (v, a) = props(&b);
    assert!(rel(v, 1000.0) < 1e-9, "{v}");
    assert!(rel(a, 600.0) < 1e-9);
    // Two open halves stay open where they do not meet.
    let refs: Vec<&Body> = pieces[..3].iter().collect();
    let part = stitch(&refs, 1e-3, 2).unwrap();
    assert!(is_sheet(&part));
    props(&part);
}

#[test]
fn reverse_normal_flips_every_face() {
    let sk = square_sketch(2.0);
    let profiles = extract_profiles(&sk, &tol());
    let plate = patch(&profiles[0], &Frame::IDENTITY, 5, tol()).unwrap();
    let flipped = reverse_normals(&plate).unwrap();
    let (_, a) = props(&flipped);
    assert!(rel(a, 16.0) < 1e-9);
    let (f0, f1) = (
        plate.faces.iter().next().unwrap().1,
        flipped.faces.iter().next().unwrap().1,
    );
    assert_ne!(f0.same_sense, f1.same_sense);
}

mod sweeps {
    use super::*;
    use crate::sweep::{SweepOrientation, SweepParams, sweep};

    /// A frame whose sketch x runs along world Z and y along world X.
    fn upright() -> Frame {
        Frame {
            origin: cad_math::Point3::ZERO,
            x: Vec3::Z,
            y: Vec3::X,
            z: Vec3::Y,
        }
    }

    fn path_line(len: f64) -> Vec<cad_sketch::ProfileSegment> {
        let mut sk = Sketch::new();
        sk.add_line(Vec2::ZERO, Vec2::new(len, 0.0));
        chains(&sk).remove(0)
    }

    fn solid_of(sk: &Sketch, path: &[cad_sketch::ProfileSegment], params: SweepParams) -> Body {
        let profiles = extract_profiles(sk, &tol());
        let p = profiles
            .iter()
            .max_by(|a, b| a.area.total_cmp(&b.area))
            .unwrap();
        let loops: Vec<&[cad_sketch::ProfileSegment]> = p.loops().map(|l| l.as_slice()).collect();
        sweep(
            &loops,
            &Frame::IDENTITY,
            path,
            &upright(),
            &params,
            true,
            9,
            tol(),
        )
        .unwrap()
    }

    #[test]
    fn a_rectangle_along_a_line_is_a_prism() {
        let b = solid_of(
            &square_sketch(2.0),
            &path_line(20.0),
            SweepParams::default(),
        );
        assert!(is_solid(&b));
        let (v, _) = props(&b);
        assert!(rel(v, 16.0 * 20.0) < 1e-9, "{v}");
        assert!((b.bbox().max.z - 20.0).abs() < 1e-6);
    }

    #[test]
    fn a_circle_along_a_quarter_arc_obeys_pappus() {
        let mut sk = Sketch::new();
        sk.add_arc(Vec2::new(0.0, 10.0), Vec2::ZERO, Vec2::new(10.0, 10.0));
        let path = chains(&sk).remove(0);
        let b = solid_of(&circle_sketch(1.0), &path, SweepParams::default());
        let (v, _) = props(&b);
        let expected = PI * 1.0 * (PI / 2.0 * 10.0);
        assert!(rel(v, expected) < 2e-3, "{v} vs {expected}");
        // The end cap lies in the plane x = 10 at the arc's end; the tube
        // reaches a radius beyond the arc's top.
        let bb = b.bbox();
        assert!((bb.max.x - 10.0).abs() < 1e-6, "{bb:?}");
        assert!((bb.max.z - 11.0).abs() < 0.05, "{bb:?}");
    }

    #[test]
    fn a_ring_profile_sweeps_into_a_tube() {
        let mut sk = circle_sketch(2.0);
        sk.add_circle(Vec2::ZERO, 1.0);
        let b = solid_of(&sk, &path_line(10.0), SweepParams::default());
        let (v, _) = props(&b);
        assert!(rel(v, PI * 3.0 * 10.0) < 1e-3, "{v}");
    }

    #[test]
    fn twist_keeps_the_volume_and_scale_tapers() {
        let twisted = solid_of(
            &square_sketch(2.0),
            &path_line(20.0),
            SweepParams {
                twist: PI / 2.0,
                ..Default::default()
            },
        );
        let (v, _) = props(&twisted);
        assert!(rel(v, 320.0) < 2e-3, "{v}");
        let tapered = solid_of(
            &square_sketch(2.0),
            &path_line(10.0),
            SweepParams {
                scale: 0.5,
                ..Default::default()
            },
        );
        let (v, _) = props(&tapered);
        let frustum = 10.0 / 3.0 * (16.0 + 4.0 + 8.0);
        assert!(rel(v, frustum) < 1e-6, "{v} vs {frustum}");
    }

    #[test]
    fn parallel_orientation_keeps_the_profile_upright() {
        let mut sk = Sketch::new();
        sk.add_arc(Vec2::new(0.0, 10.0), Vec2::ZERO, Vec2::new(10.0, 10.0));
        let path = chains(&sk).remove(0);
        let b = solid_of(
            &square_sketch(1.0),
            &path,
            SweepParams {
                orientation: SweepOrientation::Parallel,
                ..Default::default()
            },
        );
        // Every station is a translated copy: the end cap is still flat in Z.
        let top: Vec<_> = b
            .faces
            .iter()
            .filter_map(|(_, f)| f.surface.as_plane())
            .collect();
        assert!(top.iter().all(|p| p.normal.z.abs() > 1.0 - 1e-9));
        assert!(validate(&b).is_empty());
    }

    #[test]
    fn open_curves_sweep_into_a_surface_and_corners_are_refused() {
        let mut sk = Sketch::new();
        sk.add_line(Vec2::new(-2.0, 0.0), Vec2::new(3.0, 0.0));
        let c = chains(&sk);
        let loops: Vec<&[cad_sketch::ProfileSegment]> = c.iter().map(|l| l.as_slice()).collect();
        let b = sweep(
            &loops,
            &Frame::IDENTITY,
            &path_line(10.0),
            &upright(),
            &SweepParams::default(),
            false,
            9,
            tol(),
        )
        .unwrap();
        assert!(is_sheet(&b));
        let (_, a) = props(&b);
        assert!(rel(a, 50.0) < 1e-9);
        let mut corner = Sketch::new();
        corner.add_line(Vec2::ZERO, Vec2::new(10.0, 0.0));
        corner.add_line(Vec2::new(10.0, 0.0), Vec2::new(10.0, 5.0));
        let path = chains(&corner).remove(0);
        assert!(
            sweep(
                &loops,
                &Frame::IDENTITY,
                &path,
                &upright(),
                &SweepParams::default(),
                false,
                9,
                tol()
            )
            .is_err()
        );
    }
}
/// Regression: a ruled B-spline tube of small radius whose rails carry
/// interior points used to be tessellated with rows far apart, giving
/// triangles whose chords cut through the tube (5% of the volume lost).
#[test]
fn a_thin_ruled_tube_tessellates_to_its_volume() {
    use crate::sweep::{SweepParams, sweep};
    let sk = circle_sketch(1.0);
    let profiles = extract_profiles(&sk, &tol());
    let loops: Vec<&[cad_sketch::ProfileSegment]> =
        profiles[0].loops().map(|l| l.as_slice()).collect();
    let mut p = Sketch::new();
    p.add_line(Vec2::ZERO, Vec2::new(20.0, 0.0));
    let path = chains(&p).remove(0);
    let up = Frame {
        origin: cad_math::Point3::ZERO,
        x: Vec3::Z,
        y: Vec3::X,
        z: Vec3::Y,
    };
    let b = sweep(
        &loops,
        &Frame::IDENTITY,
        &path,
        &up,
        &SweepParams::default(),
        true,
        9,
        tol(),
    )
    .unwrap();
    for t in [TessTol::default(), fine()] {
        let v = mass_props(&tessellate(&b, &t)).volume;
        assert!(rel(v, PI * 20.0) < 3e-3, "{v}");
    }
}

mod generators {
    use super::*;
    use crate::generators::*;

    fn solid_props(b: &Body) -> f64 {
        assert!(is_solid(b));
        props(b).0
    }

    #[test]
    fn iso_fasteners_have_their_table_volumes() {
        let m8 = iso_size("m8").unwrap();
        let hex = 3f64.sqrt() / 2.0 * m8.across_flats * m8.across_flats;
        let bolt = fastener(&Frame::IDENTITY, FastenerKind::Bolt, m8, 20.0, 3, tol()).unwrap();
        let v = solid_props(&bolt);
        let want = hex * m8.head + PI * 16.0 * 20.0;
        assert!(rel(v, want) < 1e-3, "{v} vs {want}");
        let zs = bolt.vertices.iter().map(|(_, v)| v.point.z);
        let (lo, hi) = zs.fold((f64::MAX, f64::MIN), |(a, b), z| (a.min(z), b.max(z)));
        assert!(
            (lo + m8.head).abs() < 1e-9 && (hi - 20.0).abs() < 1e-9,
            "{lo} {hi}"
        );
        let nut = fastener(&Frame::IDENTITY, FastenerKind::Nut, m8, 0.0, 3, tol()).unwrap();
        let minor = 8.0 - 1.0825 * 1.25;
        let want = (hex - PI * minor * minor / 4.0) * m8.nut;
        assert!(rel(solid_props(&nut), want) < 1e-3);
        let washer = fastener(&Frame::IDENTITY, FastenerKind::Washer, m8, 0.0, 3, tol()).unwrap();
        let want = PI / 4.0 * (16.0 * 16.0 - 8.4 * 8.4) * 1.6;
        assert!(rel(solid_props(&washer), want) < 1e-3);
        assert!(iso_size("M7").is_none());
    }

    #[test]
    fn sphere_torus_and_coil() {
        let s = sphere(cad_math::Point3::new(1.0, 2.0, 3.0), 5.0, 3, tol()).unwrap();
        let v = solid_props(&s);
        // (Tessellation at the poles loses a little, as in the revolve tests.)
        assert!(rel(v, 4.0 / 3.0 * PI * 125.0) < 5e-3, "{v}");
        let t = torus(&Frame::IDENTITY, 10.0, 2.0, 3, tol()).unwrap();
        let v = solid_props(&t);
        assert!(rel(v, 2.0 * PI * PI * 10.0 * 4.0) < 3e-3, "{v}");
        let p = CoilParams {
            diameter: 20.0,
            pitch: 5.0,
            turns: 3.0,
            section: 2.0,
        };
        let c = coil(&Frame::IDENTITY, &p, 3, tol()).unwrap();
        // A tube along a curve: section area × centre-line length.
        let length = 3.0 * ((20.0 * PI).powi(2) + 25.0).sqrt();
        let v = solid_props(&c);
        assert!(rel(v, PI * length) < 3e-3, "{v} vs {}", PI * length);
        assert!(coil(&Frame::IDENTITY, &CoilParams { pitch: 1.0, ..p }, 3, tol()).is_err());
    }

    #[test]
    fn spur_gear_has_its_teeth_between_root_and_tip() {
        let p = GearParams {
            module: 2.0,
            teeth: 20,
            pressure_angle: 20f64.to_radians(),
            thickness: 8.0,
            bore: 10.0,
        };
        assert_eq!(p.pitch_radius(), 20.0);
        let g = spur_gear(&Frame::IDENTITY, &p, 3, tol()).unwrap();
        let v = solid_props(&g);
        let (ra, rf) = (p.outside_radius(), p.root_radius());
        let bore = PI * 25.0;
        let lo = (PI * rf * rf - bore) * 8.0;
        let hi = (PI * ra * ra - bore) * 8.0;
        assert!(v > lo && v < hi, "{v} not in {lo}..{hi}");
        // Teeth take about half the annulus between root and tip.
        let mid = (PI * (rf * rf + ra * ra) / 2.0 - bore) * 8.0;
        assert!(rel(v, mid) < 0.05, "{v} vs {mid}");
        let bb = g.bbox();
        assert!((bb.max.x - ra).abs() < 0.05, "{bb:?}");
        assert!(spur_gear(&Frame::IDENTITY, &GearParams { teeth: 3, ..p }, 3, tol()).is_err());
        assert!(spur_gear(&Frame::IDENTITY, &GearParams { bore: 40.0, ..p }, 3, tol()).is_err());
    }
}

mod deformations {
    use super::*;
    use crate::deform::{DeformMap, Lattice, deform};

    fn bar(w: f64, len: f64) -> Body {
        let sk = square_sketch(w / 2.0);
        let profiles = extract_profiles(&sk, &tol());
        extrude(
            &profiles[0],
            &Frame::IDENTITY,
            &ExtrudeParams::distance(len),
            1,
            tol(),
        )
        .unwrap()
    }

    fn solid_volume(b: &Body) -> f64 {
        let issues = validate(b);
        assert!(issues.is_empty(), "{issues:?}");
        mass_props(&tessellate(b, &fine())).volume
    }

    #[test]
    fn twist_and_shear_keep_the_volume_taper_makes_a_frustum() {
        let b = bar(10.0, 40.0);
        let twisted = deform(
            &b,
            &DeformMap::Twist {
                frame: Frame::IDENTITY,
                angle: PI / 2.0,
                length: 40.0,
            },
        )
        .unwrap();
        let v = solid_volume(&twisted);
        assert!(rel(v, 4000.0) < 2e-3, "{v}");
        // The top is turned a quarter: its corner went from (5, 5) to (-5, 5).
        let top: Vec<_> = twisted
            .vertices
            .iter()
            .map(|(_, v)| v.point)
            .filter(|p| (p.z - 40.0).abs() < 1e-9)
            .collect();
        assert!(
            top.iter()
                .any(|p| p.distance(cad_math::Point3::new(-5.0, 5.0, 40.0)) < 1e-9)
        );
        let sheared = deform(
            &b,
            &DeformMap::Shear {
                frame: Frame::IDENTITY,
                angle: 0.3,
                length: 40.0,
            },
        )
        .unwrap();
        assert!(rel(solid_volume(&sheared), 4000.0) < 1e-6);
        let tapered = deform(
            &b,
            &DeformMap::Taper {
                frame: Frame::IDENTITY,
                scale: 0.5,
                length: 40.0,
            },
        )
        .unwrap();
        let frustum = 40.0 / 3.0 * (100.0 + 25.0 + 50.0);
        assert!(rel(solid_volume(&tapered), frustum) < 1e-6);
    }

    #[test]
    fn bending_a_symmetric_bar_keeps_its_volume() {
        let b = bar(2.0, 30.0);
        let bent = deform(
            &b,
            &DeformMap::Bend {
                frame: Frame::IDENTITY,
                angle: PI / 2.0,
                length: 30.0,
            },
        )
        .unwrap();
        let v = solid_volume(&bent);
        assert!(rel(v, 120.0) < 2e-3, "{v}");
        // The end now points along +X: its face lies in the plane x = r
        // (the bend radius) and spans z = r ± 1.
        let r = 30.0 / (PI / 2.0);
        let bb = bent.bbox();
        assert!((bb.max.x - r).abs() < 0.05, "{bb:?}");
        assert!((bb.max.z - (r + 1.0)).abs() < 0.05, "{bb:?}");
    }

    #[test]
    fn a_cylinder_twisted_about_its_axis_is_unchanged() {
        let c = cad_brep::primitives::cylinder_body(Frame::IDENTITY, 5.0, 20.0, 1, tol()).unwrap();
        let v0 = solid_volume(&c);
        let t = deform(
            &c,
            &DeformMap::Twist {
                frame: Frame::IDENTITY,
                angle: 1.0,
                length: 20.0,
            },
        )
        .unwrap();
        assert!(rel(solid_volume(&t), v0) < 2e-3);
    }

    #[test]
    fn lattice_deformation() {
        let b = bar(10.0, 10.0);
        let bb = b.bbox();
        let mut l = Lattice::new(bb.min, bb.max, [2, 2, 2]).unwrap();
        // Untouched, the lattice is the identity.
        let same = deform(&b, &DeformMap::Lattice(l.clone())).unwrap();
        assert!(rel(solid_volume(&same), 1000.0) < 1e-6);
        // Pull the middle of the top face up: a dome.
        let i = l.index([1, 1, 2]).unwrap();
        l.points[i].z += 8.0;
        let domed = deform(&b, &DeformMap::Lattice(l)).unwrap();
        let v = solid_volume(&domed);
        // The top rises by 8·B1(s)·B1(t) on average 8/9 over the square.
        assert!(rel(v, 1000.0 + 100.0 * 8.0 / 9.0) < 2e-3, "{v}");
        assert!(Lattice::new(bb.min, bb.max, [0, 2, 2]).is_err());
    }
}

mod blends {
    use super::*;
    use crate::blend::{Blend, blend_edges};
    use cad_brep::EdgeId;
    use cad_math::Point3;

    fn cube() -> Body {
        cad_brep::primitives::box_body(Point3::ZERO, Point3::splat(10.0), 1, tol()).unwrap()
    }

    /// The edge whose midpoint is nearest `p`.
    fn edge_at(b: &Body, p: Point3) -> EdgeId {
        b.edges
            .iter()
            .min_by(|(_, x), (_, y)| {
                let m = |e: &cad_brep::Edge| e.curve.eval(e.interval.mid()).distance(p);
                m(x).total_cmp(&m(y))
            })
            .unwrap()
            .0
    }

    fn vol(b: &Body) -> f64 {
        let issues = validate(b);
        assert!(issues.is_empty(), "{issues:?}");
        assert!(is_solid(b));
        mass_props(&tessellate(b, &fine())).volume
    }

    #[test]
    fn fillet_and_chamfer_a_cube_edge() {
        let c = cube();
        let e = edge_at(&c, Point3::new(10.0, 5.0, 10.0));
        let f = blend_edges(&c, &[e], Blend::Fillet(2.0), 2).unwrap();
        let want = 1000.0 - (4.0 - PI) * 10.0;
        assert!(rel(vol(&f), want) < 1e-3, "{} vs {want}", vol(&f));
        let ch = blend_edges(&c, &[e], Blend::Chamfer(2.0, 2.0), 2).unwrap();
        assert!(rel(vol(&ch), 980.0) < 1e-6);
        // The four vertical edges at once.
        let vertical: Vec<EdgeId> = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]
            .iter()
            .map(|(x, y)| edge_at(&c, Point3::new(*x, *y, 5.0)))
            .collect();
        let round = blend_edges(&c, &vertical, Blend::Fillet(3.0), 2).unwrap();
        let want = 1000.0 - 4.0 * (9.0 - PI * 9.0 / 4.0) * 10.0;
        assert!(rel(vol(&round), want) < 1e-3, "{}", vol(&round));
    }

    #[test]
    fn fillet_a_cylinder_rim() {
        let c = cad_brep::primitives::cylinder_body(Frame::IDENTITY, 5.0, 10.0, 1, tol()).unwrap();
        let rim = c
            .edges
            .iter()
            .find(|(_, e)| {
                matches!(e.curve, cad_geom::Curve3::Circle(_)) && e.curve.eval(0.0).z > 5.0
            })
            .unwrap()
            .0;
        let f = blend_edges(&c, &[rim], Blend::Fillet(1.0), 2).unwrap();
        // Pappus: the corner region (1 − π/4)·r² at radius R − 0.2234·r.
        let area = 1.0 - PI / 4.0;
        let centroid = (10.0 - 3.0 * PI) / (12.0 - 3.0 * PI);
        let removed = TAU * (5.0 - centroid) * area;
        let want = PI * 25.0 * 10.0 - removed;
        assert!(rel(vol(&f), want) < 1e-3, "{} vs {want}", vol(&f));
        let ch = blend_edges(&c, &[rim], Blend::Chamfer(1.0, 1.0), 2).unwrap();
        let removed = TAU * (5.0 - 1.0 / 3.0) * 0.5;
        assert!(rel(vol(&ch), PI * 250.0 - removed) < 1e-3);
    }

    #[test]
    fn a_concave_fillet_adds_material() {
        // An L: two boxes joined; the inner edge runs along y at (2, ·, 2).
        let a =
            cad_brep::primitives::box_body(Point3::ZERO, Point3::new(10.0, 10.0, 2.0), 1, tol())
                .unwrap();
        let b =
            cad_brep::primitives::box_body(Point3::ZERO, Point3::new(2.0, 10.0, 10.0), 1, tol())
                .unwrap();
        let l = crate::boolean(&a, &b, crate::BoolOp::Union, 1).unwrap();
        let v0 = vol(&l);
        let inner = edge_at(&l, Point3::new(2.0, 5.0, 2.0));
        let f = blend_edges(&l, &[inner], Blend::Fillet(1.5), 2).unwrap();
        let want = v0 + (2.25 - PI * 2.25 / 4.0) * 10.0;
        assert!(rel(vol(&f), want) < 1e-3, "{} vs {want}", vol(&f));
    }
}

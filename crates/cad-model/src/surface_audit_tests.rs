//! Audit of the SURFACE tab operations (`docs/audits/audit-surface.md`):
//! regressions for the bugs the audit found, larger models than the unit
//! tests use (a 200 face stitch, a 50 curve trim, a freeform thicken), and
//! `#[ignore]` timing runs that print the numbers the audit reports
//! (`cargo test -p cad-model surface_audit -- --ignored --nocapture`).

use crate::extrude::{ExtrudeParams, extrude, extrude_surface};
use crate::surface::*;
use crate::surface_edit::{RuledMode, TrimTool, extend, fill, ruled, trim, untrim};
use cad_brep::Body;
use cad_brep::props::mass_props;
use cad_brep::tess::tessellate;
use cad_brep::validate::validate;
use cad_geom::TessTol;
use cad_math::{Frame, Plane, Point3, Tolerance, Vec2, Vec3};
use cad_sketch::{Sketch, extract_profiles};
use std::f64::consts::{PI, TAU};
use std::time::Instant;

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

/// Volume and area of a valid body.
fn props(b: &Body) -> (f64, f64) {
    let issues = validate(b);
    assert!(issues.is_empty(), "{issues:?}");
    let mp = mass_props(&tessellate(b, &fine()));
    (mp.volume, mp.area)
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs()
}

fn chains(sk: &Sketch) -> Vec<Vec<cad_sketch::ProfileSegment>> {
    chain_segments(sketch_segments(sk, &[]), &tol()).unwrap()
}

fn boundary(b: &Body) -> Vec<cad_brep::EdgeId> {
    b.edges
        .iter()
        .filter(|(_, e)| !e.degenerate && e.coedges.len() == 1)
        .map(|(id, _)| id)
        .collect()
}

/// A flat `w` × `h` sheet on XY with its corner at `at` (feature `fid`).
fn plate(at: Vec2, w: f64, h: f64, fid: u32) -> Body {
    let mut sk = Sketch::new();
    sk.add_rectangle(at, at + Vec2::new(w, h));
    let profiles = extract_profiles(&sk, &tol());
    patch(&profiles[0], &Frame::IDENTITY, fid, tol()).unwrap()
}

/// A regular `n`-gon of circumradius `r` about the origin.
fn polygon(n: usize, r: f64) -> Vec<Vec2> {
    (0..n)
        .map(|i| {
            let a = TAU * i as f64 / n as f64;
            Vec2::new(r * a.cos(), r * a.sin())
        })
        .collect()
}

fn polygon_area(n: usize, r: f64) -> f64 {
    0.5 * n as f64 * r * r * (TAU / n as f64).sin()
}

/// A wavy freeform sheet: a loft through `k` spline sections of `m` fit
/// points each (one B-spline face).
fn wavy_sheet(k: usize, m: usize) -> Body {
    let sketches: Vec<(Sketch, f64)> = (0..k)
        .map(|j| {
            let mut sk = Sketch::new();
            let pts: Vec<Vec2> = (0..m)
                .map(|i| {
                    let x = -20.0 + 40.0 * i as f64 / (m - 1) as f64;
                    let y = 2.0 * (x * 0.3 + j as f64).sin();
                    Vec2::new(x, y)
                })
                .collect();
            sk.add_spline(&pts, false);
            (sk, 10.0 * j as f64)
        })
        .collect();
    let cs: Vec<(Vec<cad_sketch::ProfileSegment>, Frame)> = sketches
        .iter()
        .map(|(sk, z)| {
            let mut c = chains(sk);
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
    loft(&sections, false, 6, tol()).unwrap()
}

// ---------------------------------------------------------------------
// Regressions
// ---------------------------------------------------------------------

/// Fill used to sample every edge of an opening in the edge's own
/// direction, not the loop's: two curves meeting head to head made a
/// polygon whose halves cancelled, so the opening read as not flat.
#[test]
fn fill_caps_an_opening_of_curves_that_run_against_each_other() {
    let mut sk = Sketch::new();
    // Two splines from the same start: the chain runs one of them backwards.
    sk.add_spline(
        &[
            Vec2::new(-5.0, 0.0),
            Vec2::new(0.0, 3.0),
            Vec2::new(5.0, 0.0),
        ],
        false,
    );
    sk.add_spline(
        &[
            Vec2::new(-5.0, 0.0),
            Vec2::new(0.0, -3.0),
            Vec2::new(5.0, 0.0),
        ],
        false,
    );
    let tube = extrude_surface(
        &chains(&sk),
        &Frame::IDENTITY,
        &ExtrudeParams::distance(4.0),
        3,
        tol(),
    )
    .unwrap();
    assert!(tube.is_sheet());
    let solid = fill(&tube, 4).unwrap();
    assert!(!solid.is_sheet(), "both ends capped");
    let (v, a) = props(&solid);
    // The caps: the region between the two splines.
    let profiles = extract_profiles(&sk, &tol());
    let cap = patch(&profiles[0], &Frame::IDENTITY, 9, tol()).unwrap();
    let (_, cap_area) = props(&cap);
    assert!(rel(v, cap_area * 4.0) < 1e-3, "{v} vs {}", cap_area * 4.0);
    assert!(a > 2.0 * cap_area);
}

/// Stitch used to panic ("stale arena handle") on edges that are full
/// circles: the closed edge's one vertex was merged away twice. A cylinder
/// unstitched into its side and caps stitches back into the solid, and the
/// round hole of a plate fills.
#[test]
fn stitch_and_fill_across_full_circle_edges() {
    let mut sk = Sketch::new();
    sk.add_circle(Vec2::ZERO, 4.0);
    let profiles = extract_profiles(&sk, &tol());
    let cyl = extrude(
        &profiles[0],
        &Frame::IDENTITY,
        &ExtrudeParams::distance(6.0),
        1,
        tol(),
    )
    .unwrap();
    let pieces = unstitch(&cyl).unwrap();
    assert_eq!(pieces.len(), 3);
    let refs: Vec<&Body> = pieces.iter().collect();
    let back = stitch(&refs, 0.01, 2).unwrap();
    assert!(!back.is_sheet());
    let (v, _) = props(&back);
    assert!(rel(v, PI * 16.0 * 6.0) < 1e-3, "{v}");
    // A plate with a round hole: Fill closes the hole.
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::ZERO, Vec2::new(10.0, 6.0));
    sk.add_circle(Vec2::new(5.0, 3.0), 1.0);
    let profiles = extract_profiles(&sk, &tol());
    let holed = profiles.iter().find(|p| !p.holes.is_empty()).unwrap();
    let sheet = patch(holed, &Frame::IDENTITY, 1, tol()).unwrap();
    let filled = fill(&sheet, 5).unwrap();
    let (_, a) = props(&filled);
    assert!(rel(a, 60.0) < 1e-3, "{a}");
}

/// Stitching a body with itself must not fold its open edges onto each
/// other (the commands dedupe; the kernel refuses).
#[test]
fn stitch_refuses_the_same_body_twice() {
    let p = plate(Vec2::ZERO, 10.0, 6.0, 1);
    assert!(stitch(&[&p, &p], 0.01, 2).is_err());
}

// ---------------------------------------------------------------------
// Larger models
// ---------------------------------------------------------------------

/// 200 separate square sheets in a 10 × 20 grid stitch into one sheet of
/// 200 faces, every inner edge shared.
fn grid_of_plates(nx: usize, ny: usize) -> Vec<Body> {
    let mut out = Vec::with_capacity(nx * ny);
    for j in 0..ny {
        for i in 0..nx {
            let fid = (1 + j * nx + i) as u32;
            out.push(plate(Vec2::new(i as f64, j as f64), 1.0, 1.0, fid));
        }
    }
    out
}

#[test]
fn stitch_of_200_faces_makes_one_sheet() {
    let plates = grid_of_plates(10, 20);
    let refs: Vec<&Body> = plates.iter().collect();
    let b = stitch(&refs, 0.01, 999).unwrap();
    assert!(b.is_sheet());
    assert_eq!(b.faces.len(), 200);
    assert_eq!(b.shells.len(), 1);
    // Outer boundary: 2 × (10 + 20) unit edges.
    assert_eq!(boundary(&b).len(), 60);
    let (_, a) = props(&b);
    assert!(rel(a, 200.0) < 1e-9, "{a}");
}

/// A 198-gon prism unstitched into 200 surface bodies stitches back to the
/// solid.
#[test]
fn a_198_gon_prism_unstitches_and_stitches_back() {
    let mut sk = Sketch::new();
    sk.add_polyline(&polygon(198, 20.0), true);
    let profiles = extract_profiles(&sk, &tol());
    let prism = extrude(
        &profiles[0],
        &Frame::IDENTITY,
        &ExtrudeParams::distance(5.0),
        1,
        tol(),
    )
    .unwrap();
    let pieces = unstitch(&prism).unwrap();
    assert_eq!(pieces.len(), 200);
    let refs: Vec<&Body> = pieces.iter().collect();
    let b = stitch(&refs, 0.01, 2).unwrap();
    assert!(!b.is_sheet());
    let (v, _) = props(&b);
    assert!(rel(v, polygon_area(198, 20.0) * 5.0) < 1e-9, "{v}");
}

/// A 50-gon sheet (50 boundary curves) cut through the middle by a plane:
/// half of it stays, either side.
#[test]
fn trim_a_50_curve_sheet_with_a_plane() {
    let mut sk = Sketch::new();
    sk.add_polyline(&polygon(50, 10.0), true);
    let profiles = extract_profiles(&sk, &tol());
    let sheet = patch(&profiles[0], &Frame::IDENTITY, 1, tol()).unwrap();
    let full = polygon_area(50, 10.0);
    // x = 0.1 misses the polygon's vertices.
    let plane = Plane {
        origin: Point3::new(0.1, 0.0, 0.0),
        normal: Vec3::X,
    };
    let a = trim(&sheet, TrimTool::Plane(plane), true, 2).unwrap();
    let b = trim(&sheet, TrimTool::Plane(plane), false, 2).unwrap();
    let (_, aa) = props(&a);
    let (_, ab) = props(&b);
    assert!(rel(aa + ab, full) < 1e-9, "{aa} + {ab} vs {full}");
    assert!(aa < ab);
}

/// A zig-zag sheet of 50 faces trimmed by a box over part of it.
#[test]
fn trim_a_50_face_sheet_with_a_solid() {
    let mut sk = Sketch::new();
    let pts: Vec<Vec2> = (0..=50)
        .map(|i| Vec2::new(i as f64 * 2.0, if i % 2 == 0 { 0.0 } else { 1.5 }))
        .collect();
    sk.add_polyline(&pts, false);
    let sheet = extrude_surface(
        &chains(&sk),
        &Frame::IDENTITY,
        &ExtrudeParams::distance(10.0),
        1,
        tol(),
    )
    .unwrap();
    assert_eq!(sheet.faces.len(), 50);
    let (_, full) = props(&sheet);
    // A box over z in [-1, 4]: keeps 4 of the 10 mm height.
    let mut bs = Sketch::new();
    bs.add_rectangle(Vec2::new(-5.0, -5.0), Vec2::new(105.0, 5.0));
    let bp = extract_profiles(&bs, &tol());
    let boxb = extrude(
        &bp[0],
        &Frame::IDENTITY.translated(Vec3::Z * -1.0),
        &ExtrudeParams::distance(5.0),
        7,
        tol(),
    )
    .unwrap();
    let kept = trim(&sheet, TrimTool::Solid(&boxb), true, 2).unwrap();
    let (_, a) = props(&kept);
    assert!(rel(a, full * 0.4) < 1e-9, "{a} vs {}", full * 0.4);
}

/// A freeform sheet thickens to a solid of about area × thickness.
#[test]
fn thicken_a_freeform_loft() {
    let sheet = wavy_sheet(4, 9);
    assert_eq!(sheet.faces.len(), 1);
    let (_, area) = props(&sheet);
    let t = 0.5;
    let solid = thicken(&sheet, t, true, 7).unwrap();
    assert!(!solid.is_sheet());
    let (v, _) = props(&solid);
    assert!(rel(v, area * t) < 5e-3, "{v} vs {}", area * t);
}

/// The seam of a closed freeform tube (a loft between two circles, whose
/// sides meet at a 0.36° crease) used to split when offset, so the tube
/// would not thicken ("sharp edges"): both sides now offset along the mean
/// normal.
#[test]
fn a_closed_freeform_tube_thickens() {
    let circle = |r: f64| {
        let mut sk = Sketch::new();
        sk.add_circle(Vec2::ZERO, r);
        chains(&sk).remove(0)
    };
    let (a, b) = (circle(5.0), circle(3.0));
    let sections = [
        LoftSection {
            chain: &a,
            frame: Frame::IDENTITY,
        },
        LoftSection {
            chain: &b,
            frame: Frame::IDENTITY.translated(Vec3::Z * 10.0),
        },
    ];
    let tube = loft(&sections, false, 6, tol()).unwrap();
    assert!(tube.is_sheet());
    let (_, area) = props(&tube);
    let solid = thicken(&tube, 0.4, true, 7).unwrap();
    assert!(!solid.is_sheet());
    let (v, _) = props(&solid);
    assert!(rel(v, area * 0.4) < 5e-3, "{v} vs {}", area * 0.4);
    // Its offset is one closed sheet too, not two halves of a seam.
    let off = offset_faces(&tube, &[], 0.5, 8).unwrap();
    assert_eq!(off.faces.len(), 1);
    props(&off);
}

/// A half cylinder of radius 5 about Z, 4 long (area 20π).
fn half_cylinder() -> Body {
    let mut half = Sketch::new();
    half.add_arc(Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(-5.0, 0.0));
    extrude_surface(
        &chains(&half),
        &Frame::IDENTITY,
        &ExtrudeParams::distance(4.0),
        3,
        tol(),
    )
    .unwrap()
}

/// Does the sheet's normal point away from the Z axis?
fn normal_points_out(sheet: &Body) -> bool {
    let mesh = tessellate(sheet, &fine());
    let f = &mesh.faces[0];
    let (p, n) = (f.positions[0], f.normals[0]);
    n.dot(Vec3::new(p.x, p.y, 0.0)) > 0.0
}

/// Thicken builds its solid outward without a volume check: every side,
/// on a freeform sheet and a half cylinder, as made and reversed, has a
/// positive volume, on the side the thickness's sign says. On the half
/// cylinder the volume is exact: `A·t·(1 ± t/2R)` one-sided, `A·t`
/// symmetric; on the freeform sheet symmetric is `A·t` (Steiner, to
/// `t³/12 ∫K`), one-sided within its mean curvature.
#[test]
fn thicken_is_outward_by_construction() {
    let cyl = half_cylinder();
    let wavy = wavy_sheet(3, 7);
    let r = 5.0;
    for (sheet, round) in [
        (wavy.clone(), false),
        (reverse_normals(&wavy).unwrap(), false),
        (cyl.clone(), true),
        (reverse_normals(&cyl).unwrap(), true),
    ] {
        let (_, area) = props(&sheet);
        let out = round && normal_points_out(&sheet);
        for (t, sym) in [(0.4, false), (-0.4, false), (0.4, true), (-0.4, true)] {
            let b = thicken(&sheet, t, sym, 7).unwrap();
            let (v, _) = props(&b);
            assert!(v > 0.0, "{t} {sym}: {v}");
            let tt = f64::abs(t);
            if sym {
                assert!(rel(v, area * tt) < 5e-3, "{t} sym: {v} vs {}", area * tt);
            } else if round {
                // The material is on the normal's side for t > 0.
                let side = if (t > 0.0) == out { 1.0 } else { -1.0 };
                let want = area * tt * (1.0 + side * tt / (2.0 * r));
                assert!(rel(v, want) < 5e-3, "{t}: {v} vs {want} (out {out})");
            } else {
                assert!(rel(v, area * tt) < 0.1, "{t}: {v} vs {}", area * tt);
            }
        }
    }
}

/// A thickness past the radius of curvature on the concave side cannot
/// be built (the offset would turn inside out): it is refused rather
/// than made into a body inside out; the other side works.
#[test]
fn thicken_past_the_radius_on_the_concave_side_is_refused() {
    let cyl = half_cylinder();
    let out = normal_points_out(&cyl);
    // Into the axis side by 6 > r = 5.
    let inward = if out { -6.0 } else { 6.0 };
    match thicken(&cyl, inward, false, 7) {
        Err(_) => {}
        Ok(b) => {
            let (v, _) = props(&b);
            panic!("thickened through the axis into a body of volume {v}");
        }
    }
    let b = thicken(&cyl, -inward, false, 7).unwrap();
    let (v, area) = (props(&b).0, 20.0 * PI);
    let want = area * 6.0 * (1.0 + 6.0 / 10.0);
    assert!(rel(v, want) < 5e-3, "{v} vs {want}");
}

/// Revolving a spline used to take seconds: every circle's pcurve on the
/// revolved B-spline was fitted by projection. They are written down now;
/// the surface keeps Pappus's area and every pcurve lies on its edge, also
/// for a spline that starts on the axis (a pole there) and one drawn
/// against the axis direction.
#[test]
fn a_revolved_spline_has_exact_iso_pcurves_and_pappus_area() {
    let wavy: Vec<Vec2> = (0..33)
        .map(|i| {
            let x = -20.0 + 40.0 * i as f64 / 32.0;
            Vec2::new(x, 40.0 + 3.0 * (x * 0.4).sin())
        })
        .collect();
    let from_axis: Vec<Vec2> = (0..9)
        .map(|i| {
            let x = 20.0 - 2.5 * i as f64;
            Vec2::new(x, 6.0 * (PI * i as f64 / 16.0).sin())
        })
        .collect();
    for pts in [wavy, from_axis] {
        revolve_spline_checks(&pts);
    }
}

fn revolve_spline_checks(pts: &[Vec2]) {
    let mut sk = Sketch::new();
    sk.add_spline(pts, false);
    let segs = chains(&sk);
    // ∫ r ds along the spline (r = y about the X axis).
    let seg = &segs[0][0];
    let n = 20000;
    let moment: f64 = (0..n)
        .map(|i| {
            let a = seg.curve.eval(seg.interval.lerp(i as f64 / n as f64));
            let b = seg.curve.eval(seg.interval.lerp((i + 1) as f64 / n as f64));
            0.5 * (a.y.abs() + b.y.abs()) * a.distance(b)
        })
        .sum();
    for angle in [0.5 * PI, 1.5 * PI, TAU] {
        let b = crate::revolve::revolve_surface(
            &segs,
            &Frame::IDENTITY,
            &crate::revolve::RevolveParams {
                axis_origin: Vec2::ZERO,
                axis_dir: Vec2::X,
                angle,
            },
            1,
            tol(),
        )
        .unwrap();
        // The regression is guarded by the pcurves' shape, not the clock:
        // on the revolved B-spline every edge's pcurve is an iso-line
        // (u fixed for the profile edges, v fixed for the circles), as
        // written down; a projection fit wanders in both.
        let mut iso = 0;
        for (cid, c) in b.coedges.iter() {
            let e = &b.edges[c.edge];
            let surface = &b.faces[b.coedge_face(cid)].surface;
            if e.degenerate {
                // The apex edge's pcurve runs across the surface's whole u
                // range and no further: it once ran from u = 1 to 1 − 2π,
                // so the face's parameter box was six times too wide and
                // its tessellation grid mostly fell outside the surface.
                if matches!(surface, cad_geom::Surface::BSpline(_)) {
                    let (p, q) = (c.pcurve.eval(e.interval.t0), c.pcurve.eval(e.interval.t1));
                    let (du, _) = surface.domain();
                    let inside = |u: f64| u >= du.t0 - 1e-9 && u <= du.t1 + 1e-9;
                    assert!(
                        inside(p.x)
                            && inside(q.x)
                            && ((p.x - q.x).abs() - du.length()).abs() < 1e-9,
                        "{angle}: the apex pcurve runs {p:?} to {q:?} on a domain {du:?}"
                    );
                }
                continue;
            }
            let dev =
                cad_geom::pcurve::pcurve_deviation(&e.curve, e.interval, surface, &c.pcurve, 400);
            assert!(dev < 1e-5, "{angle}: a pcurve is {dev} off its edge");
            if matches!(surface, cad_geom::Surface::BSpline(_)) {
                let uv: Vec<Vec2> = (0..=50)
                    .map(|k| c.pcurve.eval(e.interval.lerp(k as f64 / 50.0)))
                    .collect();
                let fixed =
                    |f: fn(&Vec2) -> f64| uv.iter().all(|p| (f(p) - f(&uv[0])).abs() < 1e-12);
                assert!(
                    fixed(|p| p.x) || fixed(|p| p.y),
                    "{angle}: a pcurve on the revolved spline is not an iso-line"
                );
                iso += 1;
            }
        }
        assert!(iso >= 3, "{angle}: {iso} iso-line pcurves");
        let (_, a) = props(&b);
        assert!(
            rel(a, angle * moment) < 1e-3,
            "{angle}: {a} vs {}",
            angle * moment
        );
    }
}

/// Extend and Ruled on every boundary edge of a holed plate.
#[test]
fn extend_and_ruled_around_a_holed_plate() {
    let mut sk = Sketch::new();
    sk.add_rectangle(Vec2::ZERO, Vec2::new(10.0, 6.0));
    sk.add_circle(Vec2::new(5.0, 3.0), 1.0);
    let profiles = extract_profiles(&sk, &tol());
    let holed = profiles.iter().find(|p| !p.holes.is_empty()).unwrap();
    let sheet = patch(holed, &Frame::IDENTITY, 1, tol()).unwrap();
    let (_, a0) = props(&sheet);
    // A fence round the outside, 2 high.
    let outer: Vec<_> = boundary(&sheet)
        .into_iter()
        .filter(|e| {
            let ed = &sheet.edges[*e];
            matches!(ed.curve, cad_geom::Curve3::Line(_))
        })
        .collect();
    assert_eq!(outer.len(), 4);
    let fence = ruled(&sheet, &outer, 2.0, RuledMode::Normal, 3).unwrap();
    let (_, af) = props(&fence);
    assert!(rel(af, 32.0 * 2.0) < 1e-9, "{af}");
    // One side carried on by 3.
    let e = outer
        .iter()
        .copied()
        .find(|e| {
            let ed = &sheet.edges[*e];
            ed.curve.eval(ed.interval.mid()).x > 9.99
        })
        .unwrap();
    let longer = extend(&sheet, &[e], 3.0, true, 4).unwrap();
    let (_, al) = props(&longer);
    assert!(rel(al, a0 + 18.0) < 1e-6, "{al}");
    // Untrim fills the hole back.
    let full = untrim(&sheet, &[]).unwrap();
    let (_, au) = props(&full);
    assert!(rel(au, 60.0) < 1e-9, "{au}");
    // The hole of the extended sheet fills flat too.
    let filled = fill(&sheet, 5).unwrap();
    let (_, afl) = props(&filled);
    assert!(rel(afl, 60.0) < 1e-3, "{afl}");
}

// ---------------------------------------------------------------------
// Timings
// ---------------------------------------------------------------------

fn time<T>(what: &str, runs: usize, f: impl Fn() -> T) -> T {
    let mut best = f64::INFINITY;
    let mut out = None;
    for _ in 0..runs {
        let t = Instant::now();
        let r = f();
        best = best.min(t.elapsed().as_secs_f64() * 1e3);
        out = Some(r);
    }
    eprintln!("{what:<48} {best:>10.2} ms");
    out.unwrap()
}

#[test]
#[ignore = "timing run for the audit; prints numbers"]
fn surface_audit_timings() {
    let plates = grid_of_plates(10, 20);
    let refs: Vec<&Body> = plates.iter().collect();
    let sheet200 = time("stitch 200 plates (10 x 20 grid)", 3, || {
        stitch(&refs, 0.01, 999).unwrap()
    });
    time("tessellate the 200 face sheet (default)", 3, || {
        tessellate(&sheet200, &TessTol::default())
    });
    let plates2000 = grid_of_plates(40, 50);
    let refs2000: Vec<&Body> = plates2000.iter().collect();
    time("stitch 2000 plates (40 x 50 grid)", 1, || {
        stitch(&refs2000, 0.01, 999).unwrap()
    });

    let mut sk = Sketch::new();
    sk.add_polyline(&polygon(198, 20.0), true);
    let profiles = extract_profiles(&sk, &tol());
    let prism = extrude(
        &profiles[0],
        &Frame::IDENTITY,
        &ExtrudeParams::distance(5.0),
        1,
        tol(),
    )
    .unwrap();
    let pieces = time("unstitch a 200 face prism", 3, || unstitch(&prism).unwrap());
    let refs: Vec<&Body> = pieces.iter().collect();
    time("stitch 200 faces back into a solid", 3, || {
        stitch(&refs, 0.01, 2).unwrap()
    });

    let mut sk = Sketch::new();
    sk.add_polyline(&polygon(50, 10.0), true);
    let profiles = extract_profiles(&sk, &tol());
    let gon = patch(&profiles[0], &Frame::IDENTITY, 1, tol()).unwrap();
    let plane = Plane {
        origin: Point3::new(0.1, 0.0, 0.0),
        normal: Vec3::X,
    };
    time("trim a 50 curve sheet with a plane", 3, || {
        trim(&gon, TrimTool::Plane(plane), true, 2).unwrap()
    });
    let mut zz = Sketch::new();
    let pts: Vec<Vec2> = (0..=50)
        .map(|i| Vec2::new(i as f64 * 2.0, if i % 2 == 0 { 0.0 } else { 1.5 }))
        .collect();
    zz.add_polyline(&pts, false);
    let zig = extrude_surface(
        &chains(&zz),
        &Frame::IDENTITY,
        &ExtrudeParams::distance(10.0),
        1,
        tol(),
    )
    .unwrap();
    let mut bs = Sketch::new();
    bs.add_rectangle(Vec2::new(-5.0, -5.0), Vec2::new(105.0, 5.0));
    let bp = extract_profiles(&bs, &tol());
    let boxb = extrude(
        &bp[0],
        &Frame::IDENTITY.translated(Vec3::Z * -1.0),
        &ExtrudeParams::distance(5.0),
        7,
        tol(),
    )
    .unwrap();
    time("trim a 50 face sheet with a solid", 3, || {
        trim(&zig, TrimTool::Solid(&boxb), true, 2).unwrap()
    });
    time("trim a 50 face sheet with a plane", 3, || {
        trim(
            &zig,
            TrimTool::Plane(Plane {
                origin: Point3::new(0.0, 0.0, 4.0),
                normal: Vec3::Z,
            }),
            true,
            2,
        )
        .unwrap()
    });

    let wavy = time("loft a freeform sheet (4 x 9 spline sections)", 3, || {
        wavy_sheet(4, 9)
    });
    let wavy_big = time("loft a freeform sheet (8 x 33 spline sections)", 3, || {
        wavy_sheet(8, 33)
    });
    time("tessellate the freeform sheet (default)", 3, || {
        tessellate(&wavy_big, &TessTol::default())
    });
    time("tessellate the freeform sheet (fine)", 3, || {
        tessellate(&wavy_big, &fine())
    });
    let thick = time("thicken the freeform sheet (4 x 9)", 3, || {
        thicken(&wavy, 0.5, true, 7).unwrap()
    });
    let thick_big = time("thicken the freeform sheet (8 x 33)", 3, || {
        thicken(&wavy_big, 0.5, true, 7).unwrap()
    });
    time("tessellate the thickened freeform (default)", 3, || {
        tessellate(&thick_big, &TessTol::default())
    });
    let _ = thick;
    time("offset the freeform sheet (8 x 33)", 3, || {
        offset_faces(&wavy_big, &[], 0.5, 8).unwrap()
    });
    time("offset a 200 face prism", 3, || {
        offset_faces(&prism, &[], 0.5, 8).unwrap()
    });
    time("reverse normals of the 200 face sheet", 3, || {
        reverse_normals(&sheet200).unwrap()
    });
    let edges = boundary(&sheet200);
    time("ruled strips on 60 boundary edges", 3, || {
        ruled(&sheet200, &edges, 1.0, RuledMode::Normal, 5).unwrap()
    });
    let side: Vec<_> = edges
        .iter()
        .copied()
        .filter(|e| {
            let ed = &sheet200.edges[*e];
            ed.curve.eval(ed.interval.mid()).x > 9.99
        })
        .collect();
    time("extend 20 edges of the 200 face sheet", 3, || {
        extend(&sheet200, &side, 1.0, true, 6).unwrap()
    });
    let mut tube = Sketch::new();
    tube.add_polyline(&polygon(100, 10.0), true);
    let t = extrude_surface(
        &chains(&tube),
        &Frame::IDENTITY,
        &ExtrudeParams::distance(5.0),
        1,
        tol(),
    )
    .unwrap();
    time("fill both ends of a 100-gon tube", 3, || {
        fill(&t, 2).unwrap()
    });
    // An extruded fit spline (a ruled B-spline face) and a revolved one.
    let mut sp = Sketch::new();
    let wpts: Vec<Vec2> = (0..33)
        .map(|i| {
            let x = -20.0 + 40.0 * i as f64 / 32.0;
            Vec2::new(x, 40.0 + 3.0 * (x * 0.4).sin())
        })
        .collect();
    sp.add_spline(&wpts, false);
    let ruled_sheet = time("extrude a 33 point spline", 3, || {
        extrude_surface(
            &chains(&sp),
            &Frame::IDENTITY,
            &ExtrudeParams::distance(30.0),
            1,
            tol(),
        )
        .unwrap()
    });
    time("offset the extruded spline", 1, || {
        offset_faces(&ruled_sheet, &[], 1.0, 2).unwrap()
    });
    time("thicken the extruded spline", 1, || {
        thicken(&ruled_sheet, 1.0, false, 2).unwrap()
    });
    time("revolve the spline 270 deg", 1, || {
        crate::revolve::revolve_surface(
            &chains(&sp),
            &Frame::IDENTITY,
            &crate::revolve::RevolveParams {
                axis_origin: Vec2::ZERO,
                axis_dir: Vec2::X,
                angle: 1.5 * PI,
            },
            1,
            tol(),
        )
        .unwrap()
    });
    let _ = PI;
}

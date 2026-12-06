//! Kernel regressions of the SOLID > MODIFY audit
//! (`docs/audits/audit-solid-modify.md`): faces a union only touched stay
//! whole, many blends go in together, many bodies unite in a tree, the
//! results do not depend on the thread count, and a silhouette through a
//! sphere's poles is refused at once.

use crate::boolean::union_all;
use crate::{Blend, BoolOp, ShellDirection, blend_edges, boolean, shell};
use cad_brep::primitives::{box_body, cylinder_body};
use cad_brep::validate::validate;
use cad_brep::{Body, mass_props, tessellate};
use cad_geom::{Curve3, Surface, TessTol};
use cad_math::{Frame, Point3, Tolerance, Transform, Vec3};
use std::collections::HashSet;
use std::f64::consts::PI;

fn fine() -> TessTol {
    TessTol {
        chord: 5e-4,
        angle: 2f64.to_radians(),
        max_len: 0.0,
    }
}

fn volume(b: &Body) -> f64 {
    let issues = validate(b);
    assert!(issues.is_empty(), "{issues:?}");
    mass_props(&tessellate(b, &fine())).volume
}

fn plate() -> Body {
    box_body(
        Point3::ZERO,
        Point3::new(80.0, 50.0, 10.0),
        1,
        Tolerance::default(),
    )
    .unwrap()
}

fn boss(x: f64, feature: u32) -> Body {
    cylinder_body(
        Frame::from_normal(Point3::new(x, 25.0, 0.0), Vec3::Z),
        8.0,
        25.0,
        feature,
        Tolerance::default(),
    )
    .unwrap()
}

/// Planar faces on z = 0 facing down.
fn bottoms(b: &Body) -> usize {
    b.faces
        .iter()
        .filter(|(_, f)| match &f.surface {
            Surface::Plane(p) => {
                let n = if f.same_sense { p.frame.z } else { -p.frame.z };
                n.z < -0.999 && p.frame.origin.z.abs() < 1e-9
            }
            _ => false,
        })
        .count()
}

/// A union whose tool stands on the target's bottom plane keeps that face
/// whole: the boss's bottom does not stay behind as a coplanar face
/// (before the audit it did, and Shell then refused the body: "two
/// neighbouring faces would lie on one surface").
#[test]
fn a_union_keeps_a_face_the_tool_only_touched_whole() {
    let mut b = plate();
    for (x, f) in [(20.0, 2), (60.0, 3)] {
        b = boolean(&b, &boss(x, f), BoolOp::Union, 4).unwrap();
    }
    assert_eq!(bottoms(&b), 1, "the bottom is one face");
    let want = 80.0 * 50.0 * 10.0 + 2.0 * PI * 64.0 * 15.0;
    assert!((volume(&b) - want).abs() / want < 1e-4);
    // Shell open at the bottom works now.
    let bottom = b
        .faces
        .iter()
        .find(|(_, f)| matches!(&f.surface, Surface::Plane(p) if p.frame.origin.z.abs() < 1e-9))
        .map(|(id, _)| id)
        .unwrap();
    let sh = shell(&b, &[bottom], 1.0, ShellDirection::Inside, 5).unwrap();
    let v = volume(&sh);
    assert!(v > 0.0 && v < want * 0.5, "{v}");
    // A cut whose tool reaches the plate's top from inside (a blind hole
    // from z 5 up to the top at z 10) leaves the top one face, with the
    // hole as its inner loop, and the bottom untouched.
    let hole = cylinder_body(
        Frame::from_normal(Point3::new(40.0, 25.0, 5.0), Vec3::Z),
        3.0,
        5.0,
        6,
        Tolerance::default(),
    )
    .unwrap();
    let cut = boolean(&plate(), &hole, BoolOp::Subtract, 7).unwrap();
    let want = 40000.0 - PI * 9.0 * 5.0;
    assert!((volume(&cut) - want).abs() / want < 1e-4);
    let tops: Vec<_> = cut
        .faces
        .iter()
        .filter(|(_, f)| match &f.surface {
            Surface::Plane(p) => {
                let n = if f.same_sense { p.frame.z } else { -p.frame.z };
                n.z > 0.999 && (p.frame.origin.z - 10.0).abs() < 1e-9
            }
            _ => false,
        })
        .map(|(_, f)| f.loops.len())
        .collect();
    assert_eq!(tops, vec![2], "one top face with the hole's loop");
    assert_eq!(bottoms(&cut), 1);
}

/// Several fillets in one feature: the faces each makes have names of
/// their own (before the audit every edge's round had the same names), and
/// blending them together gives the volume blending them one at a time
/// gives.
#[test]
fn many_blends_go_in_together_with_names_of_their_own() {
    let b = plate();
    let verticals: Vec<_> = b
        .edges
        .iter()
        .filter(|(_, e)| match &e.curve {
            Curve3::Line(l) => l.dir.normalize().z.abs() > 0.999,
            _ => false,
        })
        .map(|(id, _)| id)
        .collect();
    assert_eq!(verticals.len(), 4);
    let out = blend_edges(&b, &verticals, Blend::Fillet(5.0), 9).unwrap();
    let names: Vec<_> = out.faces.iter().map(|(_, f)| f.name).collect();
    let unique: HashSet<_> = names.iter().copied().collect();
    assert_eq!(names.len(), unique.len(), "duplicate face names");
    let want = 40000.0 - 4.0 * 25.0 * (1.0 - PI / 4.0) * 10.0;
    let v = volume(&out);
    assert!((v - want).abs() / want < 1e-5, "{v} vs {want}");
    // One at a time, the same body volume.
    let mut seq = b.clone();
    for &e in &verticals {
        let name = b.edges[e].name;
        let id = seq.edge_by_name(name).unwrap();
        seq = blend_edges(&seq, &[id], Blend::Fillet(5.0), 9).unwrap();
    }
    assert!((volume(&seq) - v).abs() < 1e-6 * v);
    // The top and bottom edges: corners where three blends meet.
    let all: Vec<_> = b.edges.iter().map(|(id, _)| id).collect();
    let out = blend_edges(&b, &all, Blend::Chamfer(1.0, 1.0), 9).unwrap();
    assert!(validate(&out).is_empty());
    assert!(volume(&out) < 40000.0);
}

/// The faces a fillet or chamfer trims keep their names (each keeps one
/// piece), so features after it still find them: before the audit the
/// plate's bottom was renamed by a corner round and a later Offset Face on
/// it failed ("a face of Body1 is gone").
#[test]
fn faces_a_blend_trims_keep_their_names() {
    let b = plate();
    let names: Vec<_> = b.faces.iter().map(|(_, f)| f.name).collect();
    let corner = b
        .edges
        .iter()
        .find(|(_, e)| {
            matches!(&e.curve, Curve3::Line(l) if l.dir.normalize().z.abs() > 0.999)
                && e.curve.eval(e.interval.mid()).truncate().length() < 1e-9
        })
        .map(|(id, _)| id)
        .unwrap();
    for blend in [Blend::Fillet(3.0), Blend::Chamfer(2.0, 2.0)] {
        let out = blend_edges(&b, &[corner], blend.clone(), 9).unwrap();
        for n in &names {
            assert!(out.face_by_name(*n).is_some(), "{blend:?}: {n:?} is gone");
        }
    }
    // A face split into two pieces that both stay derives a new name for
    // each: a slot across the plate leaves two tops.
    let top_of = |b: &Body| -> Vec<_> {
        b.faces
            .iter()
            .filter(|(_, f)| {
                matches!(&f.surface, Surface::Plane(p) if (p.frame.origin.z - 10.0).abs() < 1e-9)
            })
            .map(|(_, f)| f.name)
            .collect()
    };
    let top = top_of(&b)[0];
    let cut = boolean(
        &b,
        &box_body(
            Point3::new(39.0, -1.0, -1.0),
            Point3::new(41.0, 51.0, 11.0),
            3,
            Tolerance::default(),
        )
        .unwrap(),
        BoolOp::Subtract,
        4,
    )
    .unwrap();
    assert_eq!(cut.shells.len(), 2);
    let pieces = top_of(&cut);
    assert_eq!(pieces.len(), 2, "two tops");
    assert_ne!(pieces[0], pieces[1], "each piece a name of its own");
    for p in &pieces {
        assert_ne!(*p, top, "a piece is not the whole face");
        assert!(
            (0..8).any(|k| top.split(4, k) == *p),
            "derived from the top's name"
        );
    }
}

/// A row of overlapping copies united in a tree is the union of a chain of
/// booleans, and the same body whatever the number of threads.
#[test]
fn union_all_unites_a_row_of_copies_the_same_for_any_thread_count() {
    let unit = || {
        let b = box_body(
            Point3::ZERO,
            Point3::new(10.0, 10.0, 5.0),
            1,
            Tolerance::default(),
        )
        .unwrap();
        boolean(&b, &boss_at(5.0, 5.0, 3.0), BoolOp::Union, 2).unwrap()
    };
    let n = 12;
    let row: Vec<Body> = (0..n)
        .map(|i| {
            crate::transformed_copy(
                &unit(),
                &Transform::translation(Vec3::new(8.0 * i as f64, 0.0, 0.0)),
                3,
                i,
            )
        })
        .collect();
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| union_all(row.clone(), 3).unwrap())
    };
    let one = run(1);
    let four = run(4);
    assert_eq!(one.counts(), four.counts());
    let names = |b: &Body| -> Vec<_> { b.faces.iter().map(|(_, f)| f.name).collect() };
    assert_eq!(names(&one), names(&four));
    let want = (8.0 * (n - 1) as f64 + 10.0) * 10.0 * 5.0 + n as f64 * PI * 9.0 * 7.0;
    let v = volume(&one);
    assert!((v - want).abs() / want < 1e-4, "{v} vs {want}");
    // Bodies that do not touch are put together as they are.
    let apart: Vec<Body> = (0..3)
        .map(|i| {
            crate::transformed_copy(
                &unit(),
                &Transform::translation(Vec3::new(30.0 * i as f64, 0.0, 0.0)),
                3,
                i,
            )
        })
        .collect();
    let u = union_all(apart, 3).unwrap();
    assert_eq!(u.shells.len(), 3);
}

fn boss_at(x: f64, y: f64, r: f64) -> Body {
    cylinder_body(
        Frame::from_normal(Point3::new(x, y, 0.0), Vec3::Z),
        r,
        12.0,
        2,
        Tolerance::default(),
    )
    .unwrap()
}

/// Shell and Offset Face solve their vertices, edges and pcurves in
/// parallel: the same body for one thread and for four.
#[test]
fn face_tweaks_are_the_same_for_any_thread_count() {
    let mut b = plate();
    for (x, f) in [(20.0, 2), (60.0, 3)] {
        b = boolean(&b, &boss(x, f), BoolOp::Union, 4).unwrap();
    }
    let top = b
        .faces
        .iter()
        .find(|(_, f)| {
            matches!(&f.surface, Surface::Plane(p) if (p.frame.origin.z - 25.0).abs() < 1e-9)
        })
        .map(|(id, _)| id)
        .unwrap();
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| shell(&b, &[top], 1.5, ShellDirection::Inside, 5).unwrap())
    };
    let (one, four) = (run(1), run(4));
    assert_eq!(one.counts(), four.counts());
    for ((_, a), (_, b)) in one.vertices.iter().zip(four.vertices.iter()) {
        assert_eq!(a.point, b.point);
    }
    assert!(volume(&one) > 0.0);
    // Enough vertices and edges to be solved in parallel (small tweaks
    // run on the calling thread): a plate with 100 holes, its top raised.
    let p = perforated(10, 0.0, 0.0);
    let top = p
        .faces
        .iter()
        .find(|(_, f)| {
            matches!(&f.surface, Surface::Plane(s) if (s.frame.origin.z - 10.0).abs() < 1e-9)
        })
        .map(|(id, _)| id)
        .unwrap();
    let raise = |threads: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| crate::offset_face(&p, &[top], 2.0, 5).unwrap())
    };
    let (one, four) = (raise(1), raise(4));
    assert_eq!(one, four, "the same body");
    let want = (200.0 * 200.0 - 100.0 * PI * 4.0) * 12.0;
    assert!((volume(&one) - want).abs() / want < 1e-4);
}

/// The outline of a sphere seen square to its axis runs through its poles,
/// which a split cannot cut: refused at once (it used to search for half a
/// minute before failing). The message is the one the check before any
/// search gives.
#[test]
fn a_silhouette_through_a_spheres_poles_is_refused_at_once() {
    let s = crate::generators::sphere(Point3::ZERO, 10.0, 1, Tolerance::default()).unwrap();
    let e = crate::silhouette_split(&s, &[], Vec3::X, 2).unwrap_err();
    assert!(e.to_string().contains("square to the sphere's axis"), "{e}");
    // Off square by less than the tolerance at the poles: the same.
    let d = Vec3::new(1.0, 0.0, 0.5e-7).normalize();
    let e = crate::silhouette_split(&s, &[], d, 2).unwrap_err();
    assert!(e.to_string().contains("square to the sphere's axis"), "{e}");
    // Along its axis it splits at the equator.
    let split = crate::silhouette_split(&s, &[], Vec3::Z, 2).unwrap();
    assert!(split.faces.len() > s.faces.len());
}

/// Split Face with a plane through a sphere's poles is refused before the
/// split searches (`model.split_face`, sphere r 10, plane YZ: it searched
/// for about half a minute and then failed); a plane through one pole,
/// tilted, too. A plane clear of the poles splits the sphere.
#[test]
fn a_split_face_through_a_spheres_poles_is_refused_at_once() {
    let s = crate::generators::sphere(Point3::ZERO, 10.0, 1, Tolerance::default()).unwrap();
    for plane in [
        cad_math::Plane::new(Point3::ZERO, Vec3::X),
        cad_math::Plane::new(Point3::new(0.0, 0.0, 10.0), Vec3::new(1.0, 0.0, 1.0)),
    ] {
        let e = crate::split_faces_by_plane(&s, &[], &plane, 2).unwrap_err();
        assert!(e.to_string().contains("move or tilt it"), "{e}");
    }
    // A hundredth of a millimetre clear of the poles it splits.
    let plane = cad_math::Plane::new(Point3::new(0.01, 0.0, 0.0), Vec3::X);
    let split = crate::split_faces_by_plane(&s, &[], &plane, 2).unwrap();
    assert!(split.faces.len() > s.faces.len());
    let plane = cad_math::Plane::new(Point3::new(0.0, 0.0, 3.0), Vec3::Z);
    let split = crate::split_faces_by_plane(&s, &[], &plane, 2).unwrap();
    assert!(validate(&split).is_empty());
    assert!(split.faces.len() > s.faces.len());
    let v = volume(&split);
    let want = 4.0 / 3.0 * PI * 1000.0;
    assert!((v - want).abs() / want < 1e-3, "{v} vs {want}");
}

/// Offset Face and Draft of the bracket per call, on one thread and on a
/// 16-thread pool (ignored; the numbers are in the audit): small tweaks
/// run on the calling thread, so the pool costs nothing.
/// `cargo test -p cad-model tweak_timings_by_thread_count -- --ignored --nocapture`
#[test]
#[ignore]
fn tweak_timings_by_thread_count() {
    let mut b = plate();
    for (x, f) in [(20.0, 2), (60.0, 3)] {
        b = boolean(&b, &boss(x, f), BoolOp::Union, 4).unwrap();
    }
    let hole = cylinder_body(
        Frame::from_normal(Point3::new(20.0, 25.0, -5.0), Vec3::Z),
        4.0,
        40.0,
        6,
        Tolerance::default(),
    )
    .unwrap();
    b = boolean(&b, &hole, BoolOp::Subtract, 7).unwrap();
    let face = |z: f64, nz: f64| {
        b.faces
            .iter()
            .find(|(_, f)| match &f.surface {
                Surface::Plane(p) => {
                    let n = if f.same_sense { p.frame.z } else { -p.frame.z };
                    (n.z - nz).abs() < 1e-9 && (p.frame.origin.z - z).abs() < 1e-9
                }
                _ => false,
            })
            .map(|(id, _)| id)
            .unwrap()
    };
    let top = face(10.0, 1.0);
    let sides: Vec<_> = b
        .faces
        .iter()
        .filter(|(_, f)| matches!(&f.surface, Surface::Plane(p) if p.frame.z.x.abs() > 0.999))
        .map(|(id, _)| id)
        .collect();
    let n = 40;
    for threads in [1usize, 16] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| {
            let _ = crate::offset_face(&b, &[top], 1.0, 9).unwrap();
            let t = std::time::Instant::now();
            for _ in 0..n {
                let _ = crate::offset_face(&b, &[top], 1.0, 9).unwrap();
            }
            eprintln!(
                "{threads} threads: offset face {:.3} ms",
                t.elapsed().as_secs_f64() * 1e3 / n as f64
            );
            let pl = cad_math::Plane::new(Point3::ZERO, Vec3::Z);
            let t = std::time::Instant::now();
            for _ in 0..n {
                let _ = crate::draft(&b, &sides, &pl, 3f64.to_radians(), 9).unwrap();
            }
            eprintln!(
                "{threads} threads: draft {:.3} ms",
                t.elapsed().as_secs_f64() * 1e3 / n as f64
            );
        });
    }
}

/// A boolean runs the pipeline again with the pieces of touched faces only
/// when keeping them whole merged something and the result is open: the
/// fallback gives the pieces (which the face merge afterwards makes one
/// face of again), and a result that merged nothing is not run twice
/// (forced open through the test hook).
#[test]
fn the_whole_face_fallback_runs_only_when_a_face_was_merged() {
    use crate::boolean::hooks::{FORCE_OPEN, RERUNS};
    FORCE_OPEN.with(|f| f.set(true));
    RERUNS.with(|r| r.set(0));
    // A boss on the plate's bottom plane: its bottom is merged, the
    // fallback keeps it as a piece of its own, and `merge_faces` joins
    // the pieces (one bottom face).
    let b = boolean(&plate(), &boss(20.0, 2), BoolOp::Union, 4).unwrap();
    assert_eq!(RERUNS.with(std::cell::Cell::get), 1);
    assert_eq!(bottoms(&b), 1, "the pieces are merged again");
    let want = 40000.0 + PI * 64.0 * 15.0;
    assert!((volume(&b) - want).abs() / want < 1e-4);
    // A hole through the plate merges nothing: one run.
    let hole = cylinder_body(
        Frame::from_normal(Point3::new(40.0, 25.0, -5.0), Vec3::Z),
        3.0,
        20.0,
        6,
        Tolerance::default(),
    )
    .unwrap();
    let cut = boolean(&plate(), &hole, BoolOp::Subtract, 7).unwrap();
    assert_eq!(RERUNS.with(std::cell::Cell::get), 1, "no second run");
    FORCE_OPEN.with(|f| f.set(false));
    let want = 40000.0 - PI * 9.0 * 10.0;
    assert!((volume(&cut) - want).abs() / want < 1e-4);
}

/// Fillets of many edges are built in parallel and go in together: the
/// same body (counts, names, points) on one thread and on four; and a
/// boolean between two perforated plates likewise.
#[test]
fn blends_and_plate_booleans_are_the_same_for_any_thread_count() {
    let pool = |threads: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
    };
    let same = |one: &Body, four: &Body| {
        assert_eq!(one.counts(), four.counts());
        let faces = |b: &Body| -> Vec<_> { b.faces.iter().map(|(_, f)| f.name).collect() };
        let edges = |b: &Body| -> Vec<_> { b.edges.iter().map(|(_, e)| e.name).collect() };
        assert_eq!(faces(one), faces(four));
        assert_eq!(edges(one), edges(four));
        for ((_, a), (_, b)) in one.vertices.iter().zip(four.vertices.iter()) {
            assert_eq!(a.point, b.point);
        }
    };
    let plate = perforated(4, 0.0, 0.0);
    let tops = top_hole_edges(&plate);
    assert_eq!(tops.len(), 16);
    let blend = |threads: usize| {
        pool(threads).install(|| blend_edges(&plate, &tops, Blend::Fillet(0.5), 9).unwrap())
    };
    let (one, four) = (blend(1), blend(4));
    same(&one, &four);
    assert!(volume(&one) > 0.0);
    let other = perforated(4, 5.0, 3.0);
    let unite = |threads: usize| {
        pool(threads).install(|| boolean(&plate, &other, BoolOp::Union, 9).unwrap())
    };
    let (one, four) = (unite(1), unite(4));
    same(&one, &four);
    assert!(volume(&one) > 0.0);
}

/// The circular edges of the holes on the top (z 10) of a perforated plate
/// at z 0.
fn top_hole_edges(b: &Body) -> Vec<cad_brep::EdgeId> {
    let top = 10.0;
    b.edges
        .iter()
        .filter(|(_, e)| {
            matches!(e.curve, Curve3::Circle(_))
                && (e.curve.eval(e.interval.mid()).z - top).abs() < 1e-6
        })
        .map(|(id, _)| id)
        .collect()
}

/// A guard for the speed of fillets of many edges (not ignored): 25 hole
/// edges of a perforated plate go in together (one subtraction, not one
/// boolean per edge: before the audit 20 such edges took ten minutes), the
/// volume is the analytic one, and it takes well under a minute even in a
/// debug build on a busy machine.
#[test]
fn a_fillet_of_many_hole_edges_goes_in_together() {
    let plate = perforated(5, 0.0, 0.0);
    let tops = top_hole_edges(&plate);
    assert_eq!(tops.len(), 25);
    let t = std::time::Instant::now();
    let (out, together) =
        crate::blend::blend_edges_path(&plate, &tops, Blend::Fillet(0.5), 9).unwrap();
    let secs = t.elapsed().as_secs_f64();
    assert!(together, "the edges went in one at a time");
    assert!(secs < 60.0, "{secs} s");
    // Each round takes a ring off a hole's rim (r 2): the corner section
    // r²(1 − π/4) swept about the hole's axis at its centroid, R +
    // r(5/6 − π/4)/(1 − π/4) out (Pappus).
    let r = 0.5;
    let section = r * r * (1.0 - PI / 4.0);
    let ring = 2.0 * PI * (2.0 + r * (5.0 / 6.0 - PI / 4.0) / (1.0 - PI / 4.0)) * section;
    let removed = volume(&plate) - volume(&out);
    assert!(
        (removed - 25.0 * ring).abs() < 0.05 * 25.0 * ring,
        "{removed} vs {}",
        25.0 * ring
    );
    // The same as one round, 25 times (the same tessellation errors).
    let one = blend_edges(&plate, &tops[..1], Blend::Fillet(r), 9).unwrap();
    let per_hole = volume(&plate) - volume(&one);
    assert!(
        (removed - 25.0 * per_hole).abs() < 1e-3 * removed,
        "{removed} vs {per_hole}"
    );
}

/// A 200 × 200 × 10 plate with an n × n grid of r 2 holes 9 apart, lifted
/// by `z` and shifted by `shift` (n² + 6 faces).
fn perforated(n: usize, z: f64, shift: f64) -> Body {
    let mut sk = cad_sketch::Sketch::new();
    sk.add_rectangle(cad_math::Vec2::ZERO, cad_math::Vec2::new(200.0, 200.0));
    for i in 0..n {
        for j in 0..n {
            sk.add_circle(
                cad_math::Vec2::new(6.0 + shift + 9.0 * i as f64, 6.0 + shift + 9.0 * j as f64),
                2.0,
            );
        }
    }
    let tol = Tolerance::default();
    let profiles = cad_sketch::extract_profiles(&sk, &tol);
    let outer = profiles
        .iter()
        .max_by(|a, b| a.area.total_cmp(&b.area))
        .unwrap();
    crate::extrude(
        outer,
        &Frame::from_normal(Point3::new(0.0, 0.0, z), Vec3::Z),
        &crate::ExtrudeParams::distance(10.0),
        1,
        tol,
    )
    .unwrap()
}

/// Kernel timings of the audit (ignored):
/// `cargo test -p cad-model modify_kernel_timings -- --ignored --nocapture`
#[test]
#[ignore]
fn modify_kernel_timings() {
    let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1e3;
    // Booleans between two ~500-face bodies.
    let a = perforated(22, 0.0, 0.0);
    let b = perforated(22, 5.0, 4.5);
    for op in [BoolOp::Union, BoolOp::Subtract, BoolOp::Intersect] {
        let t = std::time::Instant::now();
        let r = boolean(&a, &b, op, 9).unwrap();
        eprintln!(
            "boolean {op:?} {} x {} faces: {:.1} ms ({} faces)",
            a.faces.len(),
            b.faces.len(),
            ms(t),
            r.faces.len()
        );
        assert!(validate(&r).is_empty());
    }
    // Fillet of 200 edges: together, and one at a time.
    let p = perforated(10, 0.0, 0.0);
    let holes: Vec<_> = p
        .edges
        .iter()
        .filter(|(_, e)| matches!(&e.curve, Curve3::Circle(c) if (c.radius - 2.0).abs() < 1e-9))
        .map(|(id, _)| id)
        .collect();
    assert_eq!(holes.len(), 200);
    let t = std::time::Instant::now();
    let together = blend_edges(&p, &holes, Blend::Fillet(0.5), 9).unwrap();
    eprintln!("fillet 200 edges together: {:.1} ms", ms(t));
    let t = std::time::Instant::now();
    let chamfered = blend_edges(&p, &holes, Blend::Chamfer(0.5, 0.5), 9).unwrap();
    eprintln!("chamfer 200 edges together: {:.1} ms", ms(t));
    assert!(validate(&chamfered).is_empty());
    let t = std::time::Instant::now();
    let mut seq = p.clone();
    for &e in holes.iter().take(20) {
        let id = seq.edge_by_name(p.edges[e].name).unwrap();
        seq = blend_edges(&seq, &[id], Blend::Fillet(0.5), 9).unwrap();
    }
    eprintln!(
        "fillet 20 of the edges one at a time (the old way): {:.1} ms",
        ms(t)
    );
    assert!(validate(&together).is_empty());
    // 100 overlapping copies united: a tree and a chain.
    let unit = box_body(
        Point3::ZERO,
        Point3::new(10.0, 10.0, 5.0),
        1,
        Tolerance::default(),
    )
    .unwrap();
    let unit = boolean(&unit, &boss_at(5.0, 5.0, 3.0), BoolOp::Union, 2).unwrap();
    let row: Vec<Body> = (0..100)
        .map(|i| {
            crate::transformed_copy(
                &unit,
                &Transform::translation(Vec3::new(8.0 * i as f64, 0.0, 0.0)),
                3,
                i,
            )
        })
        .collect();
    let t = std::time::Instant::now();
    let tree = union_all(row.clone(), 3).unwrap();
    eprintln!("union of 100 overlapping copies (tree): {:.1} ms", ms(t));
    let t = std::time::Instant::now();
    let mut chain = row[0].clone();
    for r in &row[1..] {
        chain = boolean(&chain, r, BoolOp::Union, 3).unwrap();
    }
    eprintln!(
        "union of 100 overlapping copies (chain, the old way): {:.1} ms",
        ms(t)
    );
    assert!((volume(&tree) - volume(&chain)).abs() < 1e-6 * volume(&chain));
    // Shell of a 300-face prism.
    let mut sk = cad_sketch::Sketch::new();
    let pts: Vec<cad_math::Vec2> = (0..298)
        .map(|i| {
            let a = i as f64 / 298.0 * std::f64::consts::TAU;
            cad_math::Vec2::new(50.0 * a.cos(), 50.0 * a.sin())
        })
        .collect();
    sk.add_polyline(&pts, true);
    let prof = cad_sketch::extract_profiles(&sk, &Tolerance::default());
    let prism = crate::extrude(
        &prof[0],
        &Frame::IDENTITY,
        &crate::ExtrudeParams::distance(40.0),
        1,
        Tolerance::default(),
    )
    .unwrap();
    let top = prism
        .faces
        .iter()
        .find(|(_, f)| {
            matches!(&f.surface, Surface::Plane(p) if (p.frame.origin.z - 40.0).abs() < 1e-9)
        })
        .map(|(id, _)| id)
        .unwrap();
    let t = std::time::Instant::now();
    let sh = shell(&prism, &[top], 2.0, ShellDirection::Inside, 5).unwrap();
    eprintln!("shell {} faces: {:.1} ms", prism.faces.len(), ms(t));
    assert!(validate(&sh).is_empty());
}

//! Studies on a bar checked against beam theory and conduction.

use crate::*;
use cad_math::{Point3, Vec3};
use std::collections::HashMap;

/// The 12 triangles of a box, outward.
fn box_tris(min: Point3, max: Point3) -> Vec<Tri> {
    let c = |x: usize, y: usize, z: usize| {
        Point3::new(
            if x == 0 { min.x } else { max.x },
            if y == 0 { min.y } else { max.y },
            if z == 0 { min.z } else { max.z },
        )
    };
    let quads = [
        [c(0, 0, 0), c(0, 1, 0), c(1, 1, 0), c(1, 0, 0)],
        [c(0, 0, 1), c(1, 0, 1), c(1, 1, 1), c(0, 1, 1)],
        [c(0, 0, 0), c(1, 0, 0), c(1, 0, 1), c(0, 0, 1)],
        [c(0, 1, 0), c(0, 1, 1), c(1, 1, 1), c(1, 1, 0)],
        [c(0, 0, 0), c(0, 0, 1), c(0, 1, 1), c(0, 1, 0)],
        [c(1, 0, 0), c(1, 1, 0), c(1, 1, 1), c(1, 0, 1)],
    ];
    quads
        .iter()
        .flat_map(|q| [[q[0], q[1], q[2]], [q[0], q[2], q[3]]])
        .collect()
}

/// The end faces of the bar along x.
fn end(x: f64) -> Vec<Tri> {
    box_tris(Point3::new(x, 0.0, 0.0), Point3::new(x, 10.0, 10.0))
}

fn steel() -> Elastic {
    Elastic {
        youngs: 210_000.0,
        poisson: 0.3,
        density: 7.85,
        yield_strength: 250.0,
    }
}

fn bar(res: usize) -> Grid {
    Grid::voxelize(&box_tris(Point3::ZERO, Point3::new(100.0, 10.0, 10.0)), res).unwrap()
}

#[test]
fn a_box_fills_its_grid() {
    let g = bar(40);
    assert_eq!(g.dims, [40, 4, 4]);
    assert_eq!(g.solid_count(), 640);
    let fixed = g.nodes_near(&end(0.0), g.h() * 0.5);
    assert_eq!(fixed.len(), 25);
}

#[test]
fn axial_stiffness_matches_pl_over_ea() {
    let g = bar(40);
    let fixed = g.nodes_near(&end(0.0), g.h() * 0.5);
    let tip = g.nodes_near(&end(100.0), g.h() * 0.5);
    let r = solve_static(
        &g,
        &steel(),
        &fixed,
        &[Load {
            nodes: tip.clone(),
            force: Vec3::new(1000.0, 0.0, 0.0),
        }],
        None,
    )
    .unwrap();
    let exact = 1000.0 * 100.0 / (210_000.0 * 100.0);
    // The mean end displacement (equal node shares pull the corners more).
    let mean = tip.iter().map(|&n| r.displacement[3 * n]).sum::<f64>() / tip.len() as f64;
    let ratio = mean / exact;
    assert!(ratio > 0.9 && ratio < 1.05, "{ratio}");
    // The support takes the load.
    assert!((r.reaction.x + 1000.0).abs() < 1.0, "{:?}", r.reaction);
    // Stress P/A away from the ends.
    let mid = g.element(20, 1, 1);
    assert!(
        (r.von_mises[mid] - 10.0).abs() < 0.5,
        "{}",
        r.von_mises[mid]
    );
}

#[test]
fn cantilever_deflection_and_root_stress() {
    let g = bar(40);
    let fixed = g.nodes_near(&end(0.0), g.h() * 0.5);
    let tip = g.nodes_near(&end(100.0), g.h() * 0.5);
    let r = solve_static(
        &g,
        &steel(),
        &fixed,
        &[Load {
            nodes: tip,
            force: Vec3::new(0.0, 0.0, -100.0),
        }],
        None,
    )
    .unwrap();
    let i = 10.0 * 1000.0 / 12.0;
    let exact = 100.0 * 1e6 / (3.0 * 210_000.0 * i);
    let ratio = r.max_displacement / exact;
    // Trilinear bricks are stiff in bending with four through the depth.
    assert!(ratio > 0.6 && ratio < 1.05, "deflection ratio {ratio}");
    let root = 100.0 * 100.0 * 5.0 / i;
    let sr = r.max_von_mises / root;
    assert!(sr > 0.5 && sr < 1.3, "stress ratio {sr}");
    assert!((r.safety_factor - 250.0 / r.max_von_mises).abs() < 1e-9);
    // Gravity alone bends it the same way.
    let gr = solve_static(
        &g,
        &steel(),
        &fixed,
        &[],
        Some(Vec3::new(0.0, 0.0, -9810.0)),
    )
    .unwrap();
    assert!(gr.max_displacement > 0.0);
    assert!(solve_static(&g, &steel(), &[], &[], None).is_err());
}

#[test]
fn first_bending_frequency() {
    let g = bar(30);
    let fixed = g.nodes_near(&end(0.0), g.h() * 0.5);
    let m = solve_modal(&g, &steel(), &fixed, 3).unwrap();
    let i: f64 = 10.0 * 1000.0 / 12.0;
    let rho_a = 7.85e-9 * 100.0;
    let exact =
        1.875f64.powi(2) / (2.0 * std::f64::consts::PI) * (210_000.0 * i / (rho_a * 1e8)).sqrt();
    let ratio = m.frequencies[0] / exact;
    assert!(
        ratio > 0.9 && ratio < 1.4,
        "f1 {} vs {exact}",
        m.frequencies[0]
    );
    // A square section bends alike both ways.
    assert!((m.frequencies[1] / m.frequencies[0] - 1.0).abs() < 0.02);
    assert!(m.frequencies[2] > m.frequencies[1]);
}

#[test]
fn conduction_along_a_bar() {
    let g = bar(40);
    let hot = g.nodes_near(&end(0.0), g.h() * 0.5);
    let cold = g.nodes_near(&end(100.0), g.h() * 0.5);
    let t = solve_thermal(&g, 50.0, &[(hot.clone(), 100.0), (cold, 0.0)], &[], &[]).unwrap();
    assert!((t.max - 100.0).abs() < 1e-9 && t.min.abs() < 1e-9);
    let mid = g.element(20, 1, 1);
    assert!(
        (t.element_temperature[mid] - 48.75).abs() < 0.5,
        "{}",
        t.element_temperature[mid]
    );
    // 10 W into the far end of a bar held at 0 at the near end: ΔT = QL/kA.
    let far = g.nodes_near(&end(100.0), g.h() * 0.5);
    let t = solve_thermal(&g, 50.0, &[(hot, 0.0)], &[(far, 10.0)], &[]).unwrap();
    let exact = 10.0 * 100.0 / (0.05 * 100.0);
    assert!((t.max / exact - 1.0).abs() < 0.03, "{} vs {exact}", t.max);
}

#[test]
fn topology_optimisation_lowers_compliance_and_meshes_closed() {
    let g = Grid::voxelize(&box_tris(Point3::ZERO, Point3::new(60.0, 4.0, 20.0)), 24).unwrap();
    let fixed = g.nodes_near(
        &box_tris(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 4.0, 20.0)),
        g.h() * 0.5,
    );
    let tip: Vec<usize> = g
        .nodes_near(
            &box_tris(Point3::new(60.0, 0.0, 0.0), Point3::new(60.0, 4.0, 20.0)),
            g.h() * 0.5,
        )
        .into_iter()
        .filter(|&n| g.node_pos(n).z < 2.0 * g.h())
        .collect();
    let r = optimize(
        &g,
        &steel(),
        &fixed,
        &[Load {
            nodes: tip,
            force: Vec3::new(0.0, 0.0, -100.0),
        }],
        &TopoParams {
            iterations: 12,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        (r.volume_fraction - 0.4).abs() < 0.01,
        "{}",
        r.volume_fraction
    );
    let c = &r.compliance;
    assert!(c[c.len() - 1] < c[1], "{c:?}");
    let (verts, tris) = density_mesh(&g, &r.density, 0.5);
    assert!(!tris.is_empty());
    // Closed: every edge used twice, once each way.
    let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
    for t in tris.as_chunks::<3>().0 {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *edges.entry((a, b)).or_default() += 1;
        }
    }
    for (&(a, b), &n) in &edges {
        assert_eq!(n, 1, "edge {a}-{b} used {n} times one way");
        assert!(edges.contains_key(&(b, a)), "open edge {a}-{b}");
    }
    assert!(verts.iter().all(|p| p.x > -1.0 && p.x < 61.0));
}

#[test]
fn gyroid_lattice_fills_about_its_share_and_closes() {
    let g = Grid::voxelize(&box_tris(Point3::ZERO, Point3::new(20.0, 20.0, 20.0)), 60).unwrap();
    let field = lattice_field(&g, LatticeKind::Gyroid, 10.0, 1.5);
    let (verts, tris) = iso_mesh(&g, &field, 0.0);
    assert!(!tris.is_empty());
    // Closed and consistently oriented.
    let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
    for t in tris.as_chunks::<3>().0 {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *edges.entry((a, b)).or_default() += 1;
        }
    }
    assert!(
        edges
            .iter()
            .all(|(&(a, b), &n)| n == 1 && edges.contains_key(&(b, a)))
    );
    // Volume by the divergence theorem: a gyroid wall of thickness t in
    // cells of size L fills about 3.1·t/L of space.
    let mut vol = 0.0;
    for t in tris.as_chunks::<3>().0 {
        let (a, b, c) = (
            verts[t[0] as usize],
            verts[t[1] as usize],
            verts[t[2] as usize],
        );
        vol += a.dot(b.cross(c)) / 6.0;
    }
    let share = vol / 8000.0;
    assert!(share > 0.3 && share < 0.65, "{share}");
    assert_eq!(LatticeKind::parse("Schwarz_P"), Some(LatticeKind::SchwarzP));
    assert!(LatticeKind::parse("foam").is_none());
}

mod generative {
    use super::*;
    use crate::{FaceLoad, GenerativeSetup, generate};

    fn steel() -> Elastic {
        Elastic {
            youngs: 200_000.0,
            poisson: 0.3,
            density: 7.85,
            yield_strength: 250.0,
        }
    }

    /// The face of a box at x = `x` (its triangles).
    fn x_face(lo: Point3, hi: Point3, x: f64) -> Vec<Tri> {
        box_tris(lo, hi)
            .into_iter()
            .filter(|t| t.iter().all(|p| (p.x - x).abs() < 1e-9))
            .collect()
    }

    /// Two pads 40 mm apart: the left one fixed on its outer face, the
    /// right one pulled down.
    fn bracket(obstacles: Vec<Vec<Tri>>) -> GenerativeSetup {
        let (a0, a1) = (Point3::new(0.0, 0.0, 0.0), Point3::new(4.0, 10.0, 10.0));
        let (b0, b1) = (Point3::new(44.0, 0.0, 0.0), Point3::new(48.0, 10.0, 10.0));
        GenerativeSetup {
            preserves: vec![box_tris(a0, a1), box_tris(b0, b1)],
            obstacles,
            space: None,
            margin: 2.0,
            fixed: x_face(a0, a1, 0.0),
            loads: vec![FaceLoad {
                tris: x_face(b0, b1, 48.0),
                force: Vec3::new(0.0, 0.0, -500.0),
            }],
            material: steel(),
            volume_fraction: 0.3,
            resolution: 32,
            iterations: 20,
        }
    }

    #[test]
    fn material_grows_between_the_preserves_and_carries_the_load() {
        let o = generate(&bracket(vec![])).unwrap();
        // One closed surface spanning both pads.
        let mesh = cad_mesh::Mesh::from_f64(&o.vertices, &o.triangles);
        let topo = cad_mesh::MeshTopology::new(&mesh);
        assert_eq!(topo.boundary_edge_count(), 0);
        // One piece: struts one element thick stay attached (they came
        // apart when the surface was taken from node averages).
        assert_eq!(topo.component_count(), 1);
        let (lo, hi) = (
            o.vertices
                .iter()
                .fold(Point3::splat(f64::MAX), |a, p| a.min(*p)),
            o.vertices
                .iter()
                .fold(Point3::splat(f64::MIN), |a, p| a.max(*p)),
        );
        assert!(lo.x < 1.0 && hi.x > 47.0, "{lo:?} {hi:?}");
        // More than the pads, far less than the box.
        let pads = 2.0 * 4.0 * 10.0 * 10.0;
        let space = 52.0 * 14.0 * 14.0;
        assert!(o.volume > pads && o.volume < 0.6 * space, "{}", o.volume);
        assert!((o.mass - o.volume * 7.85e-3).abs() < 1e-9);
        // It holds: finite stress below yield for 500 N in steel.
        assert!(
            o.max_von_mises > 0.0 && o.safety_factor > 1.0,
            "{o:?}",
            o = o.max_von_mises
        );
        // Compliance falls as the design forms.
        assert!(o.compliance.last().unwrap() < &o.compliance[0]);
    }

    #[test]
    fn obstacles_stay_empty() {
        // A block across the straight path between the pads, at mid height.
        let ob = box_tris(Point3::new(18.0, -2.0, 3.0), Point3::new(30.0, 12.0, 7.0));
        let o = generate(&bracket(vec![ob.clone()])).unwrap();
        let blocked = o.grid.inside(&ob);
        for (e, b) in blocked.iter().enumerate() {
            if *b {
                assert!(o.density[e] == 0.0, "element {e} in the obstacle");
            }
        }
        assert!(o.safety_factor > 1.0);
    }

    #[test]
    fn progress_counts_the_iterations_and_does_not_change_the_outcome() {
        let mut s = bracket(vec![]);
        s.resolution = 24;
        s.iterations = 10;
        let p = crate::Progress::default();
        assert_eq!(p.stage(), crate::Stage::Waiting);
        let watched = crate::generate_with(&s, &p).unwrap();
        assert_eq!(p.stage(), crate::Stage::Done);
        assert_eq!(p.iterations(), (10, 10));
        assert_eq!(p.fraction(), 1.0);
        let plain = generate(&s).unwrap();
        assert_eq!(watched.density, plain.density);
        assert_eq!(watched.vertices, plain.vertices);
    }

    #[test]
    fn a_cancelled_study_stops_with_cancelled() {
        let mut s = bracket(vec![]);
        s.resolution = 16;
        let p = std::sync::Arc::new(crate::Progress::default());
        p.cancel();
        assert_eq!(
            crate::generate_with(&s, &p).unwrap_err(),
            crate::SimError::Cancelled
        );
        assert_eq!(p.iterations().0, 0, "no iteration ran");
        // From another thread, while it runs.
        s.iterations = 400;
        let q = std::sync::Arc::new(crate::Progress::default());
        let q2 = q.clone();
        let t = std::thread::spawn(move || crate::generate_with(&s, &q2));
        while q.iterations().0 < 1 && !t.is_finished() {
            std::thread::yield_now();
        }
        q.cancel();
        assert_eq!(t.join().unwrap().unwrap_err(), crate::SimError::Cancelled);
        assert!(q.iterations().0 < 400);
    }

    #[test]
    fn the_outcome_is_the_same_on_any_number_of_threads() {
        // The conjugate gradients' dot products were parallel sums, whose
        // order (and so their last bits) followed the work stealing: an
        // outcome designed on the application's thread differed from the
        // regeneration's in the eighth digit.
        let mut s = bracket(vec![]);
        s.resolution = 24;
        s.iterations = 10;
        let on = |threads: usize| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| generate(&s).unwrap())
        };
        let (one, four) = (on(1), on(4));
        assert_eq!(one.density, four.density);
        assert_eq!(one.vertices, four.vertices);
        assert_eq!(one.mass.to_bits(), four.mass.to_bits());
        assert_eq!(one.compliance, four.compliance);
    }

    #[test]
    fn a_thin_grey_design_still_reaches_its_load() {
        // A small volume fraction on coarse elements after few iterations:
        // the elements over half dense miss the load; the densest ones, as
        // many as the volume fraction asks for, carry it.
        let mut s = bracket(vec![]);
        s.volume_fraction = 0.15;
        s.iterations = 10;
        s.resolution = 24;
        let o = generate(&s).unwrap();
        assert!(o.safety_factor > 1.0, "{}", o.safety_factor);
        let mesh = cad_mesh::Mesh::from_f64(&o.vertices, &o.triangles);
        assert_eq!(cad_mesh::MeshTopology::new(&mesh).component_count(), 1);
        let pads = 2.0 * 4.0 * 10.0 * 10.0;
        let space = 52.0 * 14.0 * 14.0;
        assert!(o.volume > pads && o.volume < 0.4 * space, "{}", o.volume);
    }

    /// How long the study window's defaults take on the wall bracket of
    /// the `cad-app` tests (`docs/simulation.md`): `cargo test -p cad-sim
    /// --release -- --ignored --nocapture wall_bracket`.
    #[test]
    #[ignore]
    fn time_the_wall_bracket_at_the_defaults() {
        let b = |lo: [f64; 3], size: [f64; 3]| {
            let lo = Point3::from_array(lo);
            (lo, lo + Vec3::from_array(size))
        };
        let (low, high, boss) = (
            b([0.0, -12.0, 0.0], [4.0, 24.0, 10.0]),
            b([0.0, -12.0, 40.0], [4.0, 24.0, 10.0]),
            b([60.0, -6.0, 18.0], [12.0, 12.0, 12.0]),
        );
        let block = b([24.0, -20.0, 20.0], [14.0, 40.0, 8.0]);
        let top: Vec<Tri> = box_tris(boss.0, boss.1)
            .into_iter()
            .filter(|t| t.iter().all(|p| (p.z - 30.0).abs() < 1e-9))
            .collect();
        // The automatic margin is a fifteenth of the preserves' diagonal
        // (it was a fifth, with a volume fraction of 0.3).
        let diagonal = (Point3::new(72.0, 12.0, 50.0) - Point3::new(0.0, -12.0, 0.0)).length();
        for (label, margin, volume_fraction, resolution) in [
            ("defaults", diagonal / 15.0, 0.2, 24),
            ("defaults", diagonal / 15.0, 0.2, 32),
            ("old defaults", diagonal / 5.0, 0.3, 32),
        ] {
            let s = GenerativeSetup {
                preserves: [low, high, boss].map(|(a, z)| box_tris(a, z)).to_vec(),
                obstacles: vec![box_tris(block.0, block.1)],
                space: None,
                margin,
                fixed: [low, high]
                    .iter()
                    .flat_map(|(a, z)| x_face(*a, *z, 0.0))
                    .collect(),
                loads: vec![FaceLoad {
                    tris: top.clone(),
                    force: Vec3::new(0.0, 0.0, -1000.0),
                }],
                material: steel(),
                volume_fraction,
                resolution,
                iterations: 25,
            };
            let t = std::time::Instant::now();
            let o = generate(&s).unwrap();
            eprintln!(
                "wall bracket, {label}, resolution {resolution}: {:.1} s, {:.0} g, safety factor {:.1}",
                t.elapsed().as_secs_f64(),
                o.mass,
                o.safety_factor
            );
        }
    }

    #[test]
    fn area_normal_of_a_face_is_its_area_along_its_outward_normal() {
        let (a0, a1) = (Point3::new(0.0, 0.0, 0.0), Point3::new(4.0, 10.0, 10.0));
        let n = crate::area_normal(&x_face(a0, a1, 4.0));
        assert!((n - Vec3::new(100.0, 0.0, 0.0)).length() < 1e-9, "{n:?}");
        assert!(crate::area_normal(&box_tris(a0, a1)).length() < 1e-9);
    }
}

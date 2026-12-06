use super::*;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// SplitMix64 with Box-Muller: deterministic noise for the tests.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn uniform(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    }
    fn gauss(&mut self) -> f64 {
        let (a, b) = (self.uniform(), self.uniform());
        (-2.0 * a.ln()).sqrt() * (TAU * b).cos()
    }
    fn gauss3(&mut self) -> Vec3 {
        Vec3::new(self.gauss(), self.gauss(), self.gauss())
    }
}

/// A frame away from the world axes so nothing is fitted by luck.
fn tilted(origin: Point3) -> Frame {
    Frame::from_normal_x(origin, Vec3::new(0.3, -0.5, 0.8), Vec3::new(1.0, 0.2, 0.1))
}

const ORIGIN: Point3 = Vec3::new(12.0, -7.0, 30.0);

/// Grid samples of `surface` over `u × v` (both ends included) with the
/// surface normals.
fn grid(surface: &Surface, u: (f64, f64), v: (f64, f64), nu: usize, nv: usize) -> Vec<FitSample> {
    let mut out = Vec::with_capacity(nu * nv);
    for i in 0..nu {
        let uu = u.0 + (u.1 - u.0) * i as f64 / (nu - 1) as f64;
        for j in 0..nv {
            let vv = v.0 + (v.1 - v.0) * j as f64 / (nv - 1) as f64;
            out.push(FitSample::new(surface.eval(uu, vv), surface.normal(uu, vv)));
        }
    }
    out
}

/// Gaussian noise of `sigma` on each point coordinate and about
/// `normal_sigma` radians on the normals.
fn noisy(samples: &[FitSample], sigma: f64, normal_sigma: f64, seed: u64) -> Vec<FitSample> {
    let mut rng = Rng(seed);
    samples
        .iter()
        .map(|s| {
            let p = s.point + rng.gauss3() * sigma;
            let n = (s.normal + rng.gauss3() * normal_sigma).normalize();
            FitSample::new(p, n)
        })
        .collect()
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs()
}

fn parallel(a: Vec3, b: Vec3) -> f64 {
    a.normalize().dot(b.normalize()).abs()
}

/// Distance from a point to the line through `o` along `a`.
fn line_dist(p: Point3, o: Point3, a: Vec3) -> f64 {
    let d = p - o;
    (d - a * d.dot(a)).length()
}

fn plane_frame(f: &SurfaceFit) -> Frame {
    match &f.surface {
        Surface::Plane(p) => p.frame,
        s => panic!("not a plane: {s:?}"),
    }
}

fn sphere_of(f: &SurfaceFit) -> crate::surface::Sphere {
    match &f.surface {
        Surface::Sphere(s) => *s,
        s => panic!("not a sphere: {s:?}"),
    }
}

fn cylinder_of(f: &SurfaceFit) -> crate::surface::Cylinder {
    match &f.surface {
        Surface::Cylinder(s) => *s,
        s => panic!("not a cylinder: {s:?}"),
    }
}

fn cone_of(f: &SurfaceFit) -> crate::surface::Cone {
    match &f.surface {
        Surface::Cone(s) => *s,
        s => panic!("not a cone: {s:?}"),
    }
}

fn torus_of(f: &SurfaceFit) -> crate::surface::Torus {
    match &f.surface {
        Surface::Torus(s) => *s,
        s => panic!("not a torus: {s:?}"),
    }
}

/// Radius of a fitted cone at the axial position of `p`.
fn cone_radius_at(c: &crate::surface::Cone, p: Point3) -> f64 {
    c.radius + (p - c.frame.origin).dot(c.frame.z) * c.half_angle.tan()
}

fn true_plane() -> Surface {
    Surface::plane(tilted(ORIGIN))
}
fn true_sphere() -> Surface {
    Surface::sphere(tilted(ORIGIN), 25.0)
}
fn true_cylinder() -> Surface {
    Surface::cylinder(tilted(ORIGIN), 8.0)
}
fn true_cone() -> Surface {
    Surface::cone(tilted(ORIGIN), 10.0, 0.3)
}
fn true_torus() -> Surface {
    Surface::torus(tilted(ORIGIN), 30.0, 6.0)
}

// --- exact recovery --------------------------------------------------------

#[test]
fn plane_is_recovered_and_follows_the_normals() {
    let s = grid(&true_plane(), (-20.0, 20.0), (-10.0, 15.0), 20, 20);
    let f = fit_plane(&s).unwrap();
    let fr = plane_frame(&f);
    assert!(f.max < 1e-9 && f.rms < 1e-9, "{f:?}");
    assert!(fr.z.dot(tilted(ORIGIN).z) > 1.0 - 1e-12);
    assert!(!f.reversed);
    // Normals pointing the other way flip the plane, not the orientation.
    let flipped: Vec<FitSample> = s
        .iter()
        .map(|x| FitSample::new(x.point, -x.normal))
        .collect();
    let g = fit_plane(&flipped).unwrap();
    assert!(plane_frame(&g).z.dot(tilted(ORIGIN).z) < -1.0 + 1e-12);
    assert!(!g.reversed);
}

#[test]
fn sphere_is_recovered_whole_and_from_a_cap() {
    let truth = true_sphere();
    let patches = [
        ((0.0, TAU), (-FRAC_PI_2 + 0.05, FRAC_PI_2 - 0.05)),
        // 30 degree cap round the pole.
        ((0.0, TAU), (PI / 3.0, FRAC_PI_2 - 0.01)),
        // A small patch on the side.
        ((0.0, 0.5), (-0.25, 0.25)),
    ];
    for (u, v) in patches {
        let s = grid(&truth, u, v, 30, 30);
        let f = fit_sphere(&s).unwrap();
        let sp = sphere_of(&f);
        assert!(f.max < 1e-7, "{u:?} {v:?} {f:?}");
        assert!(rel(sp.radius, 25.0) < 1e-9, "{sp:?}");
        assert!(sp.frame.origin.distance(ORIGIN) < 1e-7, "{sp:?}");
        assert!(!f.reversed);
    }
}

#[test]
fn cylinder_is_recovered_whole_and_from_a_slice() {
    let truth = true_cylinder();
    let ax = tilted(ORIGIN);
    for u in [(0.0, TAU), (0.4, 0.4 + 30f64.to_radians())] {
        let s = grid(&truth, u, (-10.0, 15.0), 30, 20);
        let f = fit_cylinder(&s).unwrap();
        let c = cylinder_of(&f);
        assert!(f.max < 1e-7, "{u:?} {f:?}");
        assert!(rel(c.radius, 8.0) < 1e-9, "{c:?}");
        assert!(parallel(c.frame.z, ax.z) > 1.0 - 1e-12);
        assert!(line_dist(ORIGIN, c.frame.origin, c.frame.z) < 1e-7);
    }
}

#[test]
fn cone_is_recovered_whole_and_partial() {
    let truth = true_cone();
    let ax = tilted(ORIGIN);
    for u in [(0.0, TAU), (1.0, 1.0 + 60f64.to_radians())] {
        let s = grid(&truth, u, (-5.0, 12.0), 30, 20);
        let f = fit_cone(&s).unwrap();
        let c = cone_of(&f);
        assert!(f.max < 1e-7, "{u:?} {f:?}");
        assert!((c.half_angle - 0.3).abs() < 1e-9, "{c:?}");
        assert!(parallel(c.frame.z, ax.z) > 1.0 - 1e-12);
        assert!(line_dist(ORIGIN, c.frame.origin, c.frame.z) < 1e-7);
        assert!(rel(cone_radius_at(&c, ORIGIN), 10.0) < 1e-9);
    }
}

#[test]
fn torus_is_recovered_whole_and_partial() {
    let truth = true_torus();
    let ax = tilted(ORIGIN);
    let patches = [
        ((0.0, TAU), (0.0, TAU)),
        // A quarter of the outer half: a fillet-like patch.
        ((0.3, 0.3 + FRAC_PI_2), (-FRAC_PI_2, FRAC_PI_2)),
    ];
    for (u, v) in patches {
        let s = grid(&truth, u, v, 40, 30);
        let f = fit_torus(&s).unwrap();
        let t = torus_of(&f);
        assert!(f.max < 1e-7, "{u:?} {v:?} {f:?}");
        assert!(
            rel(t.major, 30.0) < 1e-9 && rel(t.minor, 6.0) < 1e-9,
            "{t:?}"
        );
        assert!(parallel(t.frame.z, ax.z) > 1.0 - 1e-12);
        assert!(t.frame.origin.distance(ORIGIN) < 1e-7);
    }
}

/// Mesh-like input: the vertices of a coarse tessellation (on the surface)
/// carrying the normal of a neighbouring facet (off by half a segment).
#[test]
fn coarse_mesh_vertices_with_facet_normals_are_exact() {
    let seg = TAU / 12.0;
    let cyl = true_cylinder();
    let s: Vec<FitSample> = (0..12)
        .flat_map(|i| [-10.0, 0.0, 15.0].map(|v| (i as f64 * seg, v)))
        .map(|(u, v)| FitSample::new(cyl.eval(u, v), cyl.normal(u + 0.5 * seg, v)))
        .collect();
    let c = cylinder_of(&fit_best(&s, 1e-6).unwrap());
    assert!(rel(c.radius, 8.0) < 1e-9, "{c:?}");
    let sph = true_sphere();
    let s: Vec<FitSample> = (0..12)
        .flat_map(|i| (1..6).map(move |j| (i as f64 * seg, -FRAC_PI_2 + j as f64 * PI / 6.0)))
        .map(|(u, v)| FitSample::new(sph.eval(u, v), sph.normal(u + 0.5 * seg, v + 0.2)))
        .collect();
    let sp = sphere_of(&fit_best(&s, 1e-6).unwrap());
    assert!(rel(sp.radius, 25.0) < 1e-9, "{sp:?}");
}

// --- noise ----------------------------------------------------------------

/// 1 % noise on the points (and 2 degrees on the normals) still gives the
/// radius within 0.5 %.
#[test]
fn noisy_samples_give_radii_within_half_a_percent() {
    let ns = 2f64.to_radians();
    // Sphere: whole and a 60 degree cap.
    for v in [(-1.4, 1.4), (PI / 6.0, 1.55)] {
        let s = noisy(&grid(&true_sphere(), (0.0, TAU), v, 100, 100), 0.25, ns, 1);
        let sp = sphere_of(&fit_sphere(&s).unwrap());
        assert!(rel(sp.radius, 25.0) < 0.005, "{v:?} {sp:?}");
    }
    // Cylinder: whole and a 60 degree slice.
    for u in [(0.0, TAU), (0.0, PI / 3.0)] {
        let s = noisy(
            &grid(&true_cylinder(), u, (-10.0, 15.0), 100, 100),
            0.08,
            ns,
            2,
        );
        let c = cylinder_of(&fit_cylinder(&s).unwrap());
        assert!(rel(c.radius, 8.0) < 0.005, "{u:?} {c:?}");
    }
    // Cone: whole and a 90 degree sector.
    for u in [(0.0, TAU), (0.0, FRAC_PI_2)] {
        let s = noisy(&grid(&true_cone(), u, (-5.0, 12.0), 100, 100), 0.1, ns, 3);
        let c = cone_of(&fit_cone(&s).unwrap());
        assert!(rel(cone_radius_at(&c, ORIGIN), 10.0) < 0.005, "{u:?} {c:?}");
        assert!((c.half_angle - 0.3).abs() < 0.01, "{u:?} {c:?}");
    }
    // Torus: whole and a quarter of the outer half (noise 1 % of the tube).
    for (u, v) in [
        ((0.0, TAU), (0.0, TAU)),
        ((0.0, FRAC_PI_2), (-FRAC_PI_2, FRAC_PI_2)),
    ] {
        let s = noisy(&grid(&true_torus(), u, v, 100, 100), 0.06, ns, 4);
        let t = torus_of(&fit_torus(&s).unwrap());
        assert!(rel(t.major, 30.0) < 0.005, "{u:?} {t:?}");
        assert!(rel(t.minor, 6.0) < 0.005, "{u:?} {t:?}");
    }
}

// --- model selection --------------------------------------------------------

#[test]
fn a_plane_wins_over_a_huge_cylinder_within_tolerance() {
    let big = Surface::cylinder(tilted(ORIGIN), 1e4);
    // A 20 × 20 patch: sagitta 10² / 2e4 = 0.005.
    let s = grid(&big, (-1e-3, 1e-3), (-10.0, 10.0), 20, 20);
    assert_eq!(fit_best(&s, 0.01).unwrap().kind, SurfaceKind::Plane);
    let f = fit_best(&s, 1e-4).unwrap();
    assert_eq!(f.kind, SurfaceKind::Cylinder);
    assert!(rel(cylinder_of(&f).radius, 1e4) < 1e-6);
}

#[test]
fn a_cylinder_wins_over_a_cone_and_a_cone_is_found() {
    let s = grid(&true_cylinder(), (0.0, TAU), (-10.0, 15.0), 30, 20);
    assert_eq!(fit_best(&s, 1e-4).unwrap().kind, SurfaceKind::Cylinder);
    // The cone fit of a cylinder has a (near) zero angle.
    let c = cone_of(&fit_cone(&s).unwrap());
    assert!(c.half_angle.abs() < 1e-9, "{c:?}");
    let s = grid(&true_cone(), (0.0, TAU), (-5.0, 12.0), 30, 20);
    assert_eq!(fit_best(&s, 1e-4).unwrap().kind, SurfaceKind::Cone);
}

#[test]
fn a_sphere_wins_over_a_torus_and_a_torus_is_found() {
    let s = grid(&true_sphere(), (0.0, TAU), (-1.4, 1.4), 30, 30);
    assert_eq!(fit_best(&s, 1e-4).unwrap().kind, SurfaceKind::Sphere);
    let s = grid(&true_torus(), (0.0, TAU), (0.0, TAU), 40, 30);
    assert_eq!(fit_best(&s, 1e-4).unwrap().kind, SurfaceKind::Torus);
    let all = fit_all(&s);
    assert_eq!(all.last().unwrap().kind, SurfaceKind::Torus);
    assert!(
        all.iter()
            .all(|f| f.kind == SurfaceKind::Torus || f.max > 1.0)
    );
}

#[test]
fn plane_data_is_a_plane() {
    let s = noisy(
        &grid(&true_plane(), (-20.0, 20.0), (-20.0, 20.0), 50, 50),
        0.01,
        0.01,
        5,
    );
    let f = fit_best(&s, 0.06).unwrap();
    assert_eq!(f.kind, SurfaceKind::Plane);
    // Exact plane data has no cylinder (all normals parallel).
    let s = grid(&true_plane(), (-20.0, 20.0), (-20.0, 20.0), 20, 20);
    assert!(fit_cylinder(&s).is_none());
}

#[test]
fn quantile_criterion_ignores_a_few_outliers() {
    let mut s = noisy(
        &grid(&true_cylinder(), (0.0, TAU), (-10.0, 15.0), 60, 40),
        0.004,
        0.005,
        6,
    );
    let mut rng = Rng(7);
    for i in 0..20 {
        let p = s[i * 97].point + rng.gauss3() * 2.0;
        s[i * 97].point = p;
    }
    assert!(fit_best(&s, 0.05).is_none_or(|f| f.kind != SurfaceKind::Cylinder));
    let opts = FitOptions {
        tol: 0.05,
        quantile: 0.95,
    };
    let f = fit_best_with(&s, &opts).unwrap();
    assert_eq!(f.kind, SurfaceKind::Cylinder);
    assert!(rel(cylinder_of(&f).radius, 8.0) < 0.01, "{f:?}");
}

// --- weights, orientation, degenerate input ----------------------------------

#[test]
fn zero_weight_samples_do_not_pull_the_fit() {
    let mut s = grid(&true_cylinder(), (0.0, TAU), (-10.0, 15.0), 30, 20);
    for i in 0..50 {
        s.push(FitSample::weighted(
            ORIGIN + Vec3::new(i as f64, 3.0, -2.0),
            Vec3::X,
            0.0,
        ));
    }
    let f = fit_cylinder(&s).unwrap();
    assert!(rel(cylinder_of(&f).radius, 8.0) < 1e-9);
    assert!(f.rms < 1e-8, "{f:?}");
}

#[test]
fn inward_normals_mark_the_fit_reversed() {
    let s: Vec<FitSample> = grid(&true_cylinder(), (0.0, TAU), (-10.0, 15.0), 30, 20)
        .into_iter()
        .map(|x| FitSample::new(x.point, -x.normal))
        .collect();
    let f = fit_cylinder(&s).unwrap();
    assert!(f.reversed);
    assert!(rel(cylinder_of(&f).radius, 8.0) < 1e-9);
}

#[test]
fn degenerate_input_gives_none() {
    let p = |x: f64| FitSample::new(Vec3::new(x, 2.0 * x, 1.0), Vec3::Z);
    // Too few samples.
    assert!(fit_plane(&[p(0.0), p(1.0)]).is_none());
    let tri = [
        p(0.0),
        p(1.0),
        FitSample::new(Vec3::new(0.0, 1.0, 1.0), Vec3::Z),
    ];
    assert!(fit_plane(&tri).is_some());
    assert!(fit_sphere(&tri).is_none() && fit_torus(&tri).is_none());
    // Collinear and coincident points.
    let line: Vec<FitSample> = (0..50).map(|i| p(i as f64)).collect();
    assert!(fit_all(&line).is_empty());
    let same: Vec<FitSample> = (0..50).map(|_| p(1.0)).collect();
    assert!(fit_all(&same).is_empty());
    // Non-finite values and zero total weight.
    let mut bad = grid(&true_sphere(), (0.0, 1.0), (0.0, 1.0), 5, 5);
    bad[3].point.x = f64::NAN;
    assert!(fit_all(&bad).is_empty());
    let zero: Vec<FitSample> = grid(&true_sphere(), (0.0, 1.0), (0.0, 1.0), 5, 5)
        .into_iter()
        .map(|s| FitSample::weighted(s.point, s.normal, 0.0))
        .collect();
    assert!(fit_all(&zero).is_empty());
    assert!(
        fit_kind(
            &grid(&true_sphere(), (0.0, 1.0), (0.0, 1.0), 5, 5),
            SurfaceKind::BSpline
        )
        .is_none()
    );
}

#[test]
fn results_do_not_depend_on_the_thread_count() {
    let s = noisy(
        &grid(&true_torus(), (0.0, TAU), (0.0, TAU), 150, 100),
        0.06,
        0.03,
        8,
    );
    let one = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap()
        .install(|| fit_all(&s));
    let four = rayon::ThreadPoolBuilder::new()
        .num_threads(4)
        .build()
        .unwrap()
        .install(|| fit_all(&s));
    assert!(!one.is_empty());
    assert_eq!(one, four);
}

/// Timing on 100k samples per model:
/// `cargo test --release -p cad-geom fit_surface::tests::timing -- --ignored --nocapture`.
#[test]
#[ignore]
fn timing() {
    let n = (316, 316);
    let cases = [
        (
            SurfaceKind::Plane,
            true_plane(),
            (-20.0, 20.0),
            (-20.0, 20.0),
        ),
        (SurfaceKind::Sphere, true_sphere(), (0.0, TAU), (-1.4, 1.4)),
        (
            SurfaceKind::Cylinder,
            true_cylinder(),
            (0.0, TAU),
            (-10.0, 15.0),
        ),
        (SurfaceKind::Cone, true_cone(), (0.0, TAU), (-5.0, 12.0)),
        (SurfaceKind::Torus, true_torus(), (0.0, TAU), (0.0, TAU)),
    ];
    for (kind, surf, u, v) in cases {
        let s = noisy(&grid(&surf, u, v, n.0, n.1), 0.05, 0.02, 9);
        let t = std::time::Instant::now();
        let f = fit_kind(&s, kind).unwrap();
        let fit_ms = t.elapsed().as_secs_f64() * 1e3;
        let t = std::time::Instant::now();
        let best = fit_best(&s, 0.3).unwrap();
        let best_ms = t.elapsed().as_secs_f64() * 1e3;
        println!(
            "{kind:?}: {} samples, fit {fit_ms:.1} ms (rms {:.4}, max {:.4}), fit_best {best_ms:.1} ms -> {:?}",
            s.len(),
            f.rms,
            f.max,
            best.kind
        );
    }
}

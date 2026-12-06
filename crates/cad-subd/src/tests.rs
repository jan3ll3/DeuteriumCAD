use crate::acc::{control_points, patch_weights};
use crate::bezier::derivs;
use crate::fit::{FitOptions, fit_cage};
use crate::quads::cage_from_triangles;
use crate::*;
use cad_math::{Point3, Tolerance, Vec3};
use std::f64::consts::TAU;

/// A torus as a regular quad grid (every vertex valence 4).
fn torus_cage(n: usize, m: usize) -> Cage {
    let (big, small) = (10.0, 3.0);
    let mut positions = Vec::new();
    for i in 0..n {
        for j in 0..m {
            let (a, b) = (TAU * i as f64 / n as f64, TAU * j as f64 / m as f64);
            let r = big + small * b.cos();
            positions.push(Point3::new(r * a.cos(), r * a.sin(), small * b.sin()));
        }
    }
    let id = |i: usize, j: usize| ((i % n) * m + j % m) as u32;
    let mut quads = Vec::new();
    for i in 0..n {
        for j in 0..m {
            quads.push([id(i, j), id(i + 1, j), id(i + 1, j + 1), id(i, j + 1)]);
        }
    }
    Cage {
        positions,
        quads,
        creases: Vec::new(),
        corners: vec![],
    }
}

/// An icosahedron of radius `r` (outward triangles).
fn icosahedron(r: f64) -> (Vec<Point3>, Vec<[u32; 3]>) {
    let t = (1.0 + 5f64.sqrt()) / 2.0;
    let raw = [
        (-1.0, t, 0.0),
        (1.0, t, 0.0),
        (-1.0, -t, 0.0),
        (1.0, -t, 0.0),
        (0.0, -1.0, t),
        (0.0, 1.0, t),
        (0.0, -1.0, -t),
        (0.0, 1.0, -t),
        (t, 0.0, -1.0),
        (t, 0.0, 1.0),
        (-t, 0.0, -1.0),
        (-t, 0.0, 1.0),
    ];
    let pts = raw
        .iter()
        .map(|&(x, y, z)| Vec3::new(x, y, z).normalize() * r)
        .collect();
    let tris = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    (pts, tris)
}

fn sphere_points(r: f64, n: usize) -> Vec<Point3> {
    let mut out = Vec::new();
    for i in 1..n {
        let th = std::f64::consts::PI * i as f64 / n as f64;
        for j in 0..2 * n {
            let ph = TAU * j as f64 / (2 * n) as f64;
            out.push(Point3::new(
                r * th.sin() * ph.cos(),
                r * th.sin() * ph.sin(),
                r * th.cos(),
            ));
        }
    }
    out.push(Point3::new(0.0, 0.0, r));
    out.push(Point3::new(0.0, 0.0, -r));
    out
}

#[test]
fn a_regular_cage_gives_patches_that_join_smoothly() {
    let cage = torus_cage(8, 6);
    let topo = cage.topology().unwrap();
    assert!(topo.valence.iter().all(|&v| v == 4));
    let patches = control_points(&cage, &patch_weights(&cage, &topo));
    // Across every edge: same point, same derivative across (C1).
    for (q, quad) in cage.quads.iter().enumerate() {
        let _ = quad;
        let a = topo.across[q][1]; // edge u = 1
        let o = &patches[a.quad as usize];
        let b = &patches[q];
        for s in [0.1, 0.5, 0.9] {
            let here = derivs(b, 1.0, s);
            // In the neighbour this edge is its edge 3 (u = 0), run the
            // other way, which is the same v.
            let (u, v) = match a.edge {
                3 => (0.0, s),
                e => panic!("unexpected edge {e}"),
            };
            let there = derivs(o, u, v);
            assert!(here[0].distance(there[0]) < 1e-9);
            assert!(
                here[1].distance(there[1]) < 1e-9,
                "{:?} {:?}",
                here[1],
                there[1]
            );
        }
    }
}

#[test]
fn a_cage_fits_a_sphere_closely_and_becomes_a_valid_body() {
    let (pts, tris) = icosahedron(10.0);
    let cage = cage_from_triangles(&pts, &tris).unwrap();
    // 20 triangles: some pair into quads, the split makes 4 or 3 each.
    assert!(cage.quads.len() >= 40 && cage.quads.len() <= 60);
    let samples = sphere_points(10.0, 40);
    let fit = fit_cage(
        cage,
        &samples,
        None,
        &FitOptions {
            tolerance: 0.05,
            ..FitOptions::default()
        },
    )
    .unwrap();
    let d = fit.deviation;
    assert!(d.rms < 0.03 && d.max < 0.12, "{d:?}");
    let body = brep::to_body(&fit.cage, 1, Tolerance::default()).unwrap();
    let issues = cad_brep::validate::validate(&body);
    assert!(issues.is_empty(), "{issues:?}");
    let mesh = cad_brep::tess::tessellate(&body, &cad_geom::TessTol::default());
    let v = cad_brep::mass_props(&mesh).volume;
    let expect = 4.0 / 3.0 * std::f64::consts::PI * 1000.0;
    assert!((v - expect).abs() / expect < 0.01, "{v} vs {expect}");
}

#[test]
fn open_or_inconsistent_cages_are_refused() {
    let mut cage = torus_cage(4, 4);
    cage.quads.pop();
    assert!(cage.topology().is_err());
}

#[test]
fn patch_surfacing_follows_a_bumpy_shape_closer_than_the_cage() {
    // A sphere with a bump: the 42-quad cage cannot follow it exactly; 6x6
    // patches over the same layout can.
    let (pts, tris) = icosahedron(10.0);
    let cage = cage_from_triangles(&pts, &tris).unwrap();
    let samples: Vec<Point3> = sphere_points(10.0, 60)
        .into_iter()
        .map(|p| {
            let n = p.normalize();
            let bump = 1.5 * (-((n - Vec3::Z).length_squared()) * 8.0).exp();
            n * (10.0 + bump)
        })
        .collect();
    let fit = fit_cage(cage, &samples, None, &FitOptions::default()).unwrap();
    let patches = crate::patches::fit_patches(
        &fit.cage,
        &samples,
        None,
        &crate::patches::PatchOptions::default(),
    )
    .unwrap();
    eprintln!("cage {:?}\npatches {:?}", fit.deviation, patches.deviation);
    assert!(patches.deviation.rms < fit.deviation.rms * 0.6);
    let body =
        brep::nets_to_body(&fit.cage, &patches.nets, patches.m, 1, Tolerance::default()).unwrap();
    let issues = cad_brep::validate::validate(&body);
    assert!(issues.is_empty(), "{issues:?}");
}

/// A box cage, each face split into `n x n` quads; `crease` marks its 12
/// edges sharp.
fn box_cage(n: usize, size: Vec3, crease: bool) -> Cage {
    let (pts, tris) = {
        // Build quads on the 6 faces with shared vertices by position.
        let mut pos: Vec<Point3> = Vec::new();
        let mut index = std::collections::HashMap::new();
        let mut id = |p: Point3, pos: &mut Vec<Point3>| -> u32 {
            let key = (
                (p.x * 1e6).round() as i64,
                (p.y * 1e6).round() as i64,
                (p.z * 1e6).round() as i64,
            );
            *index.entry(key).or_insert_with(|| {
                pos.push(p);
                (pos.len() - 1) as u32
            })
        };
        let mut quads = Vec::new();
        // (origin, u, v) for each face, u x v outward.
        let faces = [
            (Vec3::ZERO, Vec3::Y, Vec3::X),
            (Vec3::Z, Vec3::X, Vec3::Y),
            (Vec3::ZERO, Vec3::X, Vec3::Z),
            (Vec3::Y, Vec3::Z, Vec3::X),
            (Vec3::ZERO, Vec3::Z, Vec3::Y),
            (Vec3::X, Vec3::Y, Vec3::Z),
        ];
        for (o, u, v) in faces {
            for i in 0..n {
                for j in 0..n {
                    let p = |a: usize, b: usize| {
                        let q = o + u * (a as f64 / n as f64) + v * (b as f64 / n as f64);
                        q * size
                    };
                    quads.push([
                        id(p(i, j), &mut pos),
                        id(p(i + 1, j), &mut pos),
                        id(p(i + 1, j + 1), &mut pos),
                        id(p(i, j + 1), &mut pos),
                    ]);
                }
            }
        }
        (pos, quads)
    };
    let mut cage = Cage {
        positions: pts,
        quads: tris,
        creases: Vec::new(),
        corners: vec![],
    };
    if crease {
        // Edges whose two quads are not coplanar.
        let topo = cage.topology().unwrap();
        let normal = |q: usize| {
            let p = cage.quads[q].map(|i| cage.positions[i as usize]);
            (p[1] - p[0]).cross(p[3] - p[0]).normalize()
        };
        for q in 0..cage.quads.len() {
            for k in 0..4 {
                let a = topo.across[q][k];
                if (a.quad as usize) > q && normal(q).dot(normal(a.quad as usize)) < 0.5 {
                    cage.creases
                        .push([cage.quads[q][k], cage.quads[q][(k + 1) % 4]]);
                }
            }
        }
    }
    cage
}

fn box_points(size: Vec3, n: usize) -> Vec<Point3> {
    let mut out = Vec::new();
    for i in 0..=n {
        for j in 0..=n {
            let (a, b) = (i as f64 / n as f64, j as f64 / n as f64);
            for p in [
                Vec3::new(a, b, 0.0),
                Vec3::new(a, b, 1.0),
                Vec3::new(a, 0.0, b),
                Vec3::new(a, 1.0, b),
                Vec3::new(0.0, a, b),
                Vec3::new(1.0, a, b),
            ] {
                out.push(p * size);
            }
        }
    }
    out
}

#[test]
fn a_creased_box_cage_is_exactly_a_box() {
    let size = Vec3::new(20.0, 10.0, 6.0);
    let cage = box_cage(2, size, true);
    assert_eq!(cage.creases.len(), 24);
    let topo = cage.topology().unwrap();
    assert_eq!(
        topo.kind
            .iter()
            .filter(|k| **k == VertexKind::Corner)
            .count(),
        8
    );
    // The cage on the box itself: its surface is the box.
    let body = brep::to_body(&cage, 1, Tolerance::default()).unwrap();
    assert!(cad_brep::validate::validate(&body).is_empty());
    let mesh = cad_brep::tess::tessellate(&body, &cad_geom::TessTol::default());
    let v = cad_brep::mass_props(&mesh).volume;
    assert!((v - 1200.0).abs() < 1e-6, "volume {v}");
    // Without creases the same cage rounds the box off.
    let smooth = brep::to_body(&box_cage(2, size, false), 1, Tolerance::default()).unwrap();
    let mesh = cad_brep::tess::tessellate(&smooth, &cad_geom::TessTol::default());
    assert!(cad_brep::mass_props(&mesh).volume < 1100.0);
    // Fitting a perturbed creased cage to the box's points brings it back.
    let mut cage = box_cage(2, size, true);
    for (i, p) in cage.positions.iter_mut().enumerate() {
        *p += Vec3::new(0.3, -0.2, 0.25) * ((i % 3) as f64 - 1.0);
    }
    let fit = fit_cage(cage, &box_points(size, 30), None, &FitOptions::default()).unwrap();
    let d = fit.deviation;
    assert!(d.rms < 0.02 && d.max < 0.1, "{d:?}");
}

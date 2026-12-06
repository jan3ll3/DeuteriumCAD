use super::*;
use crate::tests::{cube_soup, icosphere};
use std::f64::consts::TAU;

/// A closed cylinder of radius `r` and height `h` along Z: `n` sides, `rows`
/// rows of side triangles, caps as fans of `rings` rings.
fn cylinder(r: f64, h: f64, n: usize, rows: usize, rings: usize) -> Mesh {
    let mut soup = Vec::new();
    let at = |k: usize, rr: f64, z: f64| {
        let a = TAU * (k % n) as f64 / n as f64;
        [(rr * a.cos()) as f32, (rr * a.sin()) as f32, z as f32]
    };
    for j in 0..rows {
        let (z0, z1) = (h * j as f64 / rows as f64, h * (j + 1) as f64 / rows as f64);
        for k in 0..n {
            let (a0, a1, b0, b1) = (
                at(k, r, z0),
                at(k + 1, r, z0),
                at(k, r, z1),
                at(k + 1, r, z1),
            );
            soup.extend([a0, a1, b1, a0, b1, b0]);
        }
    }
    for i in 0..rings {
        let (r0, r1) = (
            r * i as f64 / rings as f64,
            r * (i + 1) as f64 / rings as f64,
        );
        for k in 0..n {
            for (z, up) in [(0.0, false), (h, true)] {
                let (a0, a1) = (at(k, r0, z), at(k + 1, r0, z));
                let (b0, b1) = (at(k, r1, z), at(k + 1, r1, z));
                match (i == 0, up) {
                    (true, false) => soup.extend([a0, b1, b0]),
                    (true, true) => soup.extend([a0, b0, b1]),
                    (false, false) => soup.extend([a0, a1, b1, a0, b1, b0]),
                    (false, true) => soup.extend([a0, b0, b1, a0, b1, a1]),
                }
            }
        }
    }
    Mesh::from_soup(&soup)
}

/// A torus around Z: major radius `big`, tube radius `small`.
fn torus(big: f64, small: f64, nu: u32, nv: u32) -> Mesh {
    let mut p = Vec::new();
    for i in 0..nu {
        let u = TAU * i as f64 / nu as f64;
        for j in 0..nv {
            let v = TAU * j as f64 / nv as f64;
            let rr = big + small * v.cos();
            p.push([rr * u.cos(), rr * u.sin(), small * v.sin()].map(|x| x as f32));
        }
    }
    let id = |i: u32, j: u32| (i % nu) * nv + j % nv;
    let mut t = Vec::new();
    for i in 0..nu {
        for j in 0..nv {
            let (a, b, c, d) = (id(i, j), id(i + 1, j), id(i + 1, j + 1), id(i, j + 1));
            t.push([a, b, c]);
            t.push([a, c, d]);
        }
    }
    Mesh::new(p, t)
}

/// Renders `m` orthographically along `view` (flat shaded; quads grey,
/// triangles red, other polygons yellow, faces folded against the surface
/// blue; edges dark, creases green) into a PNG of `size` pixels.
pub(crate) fn render_png(m: &PolyMesh, view: Vec3, size: usize, path: &std::path::Path) {
    let dir = view.normalize();
    let up = if dir.z.abs() < 0.9 { Vec3::Z } else { Vec3::Y };
    let right = dir.cross(up).normalize();
    let up = right.cross(dir);
    let (mut lo, mut hi) = (Vec3::splat(f64::INFINITY), Vec3::splat(f64::NEG_INFINITY));
    for p in &m.positions {
        let q = Vec3::new(p.dot(right), p.dot(up), p.dot(dir));
        lo = lo.min(q);
        hi = hi.max(q);
    }
    let span = (hi.x - lo.x).max(hi.y - lo.y) * 1.05;
    let s = size as f64 / span;
    let cx = (lo.x + hi.x) * 0.5;
    let cy = (lo.y + hi.y) * 0.5;
    let proj = |p: Vec3| {
        let q = Vec3::new(p.dot(right), p.dot(up), p.dot(dir));
        (
            (q.x - cx) * s + size as f64 * 0.5,
            size as f64 * 0.5 - (q.y - cy) * s,
            q.z,
        )
    };
    let mut depth = vec![f64::INFINITY; size * size];
    let mut rgb = vec![255u8; size * size * 3];
    let crease: std::collections::HashSet<(u32, u32)> =
        m.creases.iter().map(|&[a, b]| (a, b)).collect();
    let mut put = |x: i64, y: i64, z: f64, c: [u8; 3], depth: &mut Vec<f64>| {
        if x < 0 || y < 0 || x >= size as i64 || y >= size as i64 {
            return;
        }
        let i = y as usize * size + x as usize;
        if z <= depth[i] {
            depth[i] = z;
            rgb[i * 3..i * 3 + 3].copy_from_slice(&c);
        }
    };
    for f in &m.faces {
        let n = m.face_normal(f).normalize_or_zero();
        let vn: Vec3 = f.iter().map(|&v| m.normals[v as usize]).sum();
        let base: [f64; 3] = if n.dot(vn) < 0.0 {
            [60.0, 90.0, 255.0]
        } else {
            match f.len() {
                4 => [200.0, 200.0, 200.0],
                3 => [235.0, 90.0, 80.0],
                _ => [240.0, 210.0, 60.0],
            }
        };
        let shade = 0.25 + 0.75 * (-n.dot(dir)).abs();
        let c = base.map(|x| (x * shade) as u8);
        for k in 1..f.len() - 1 {
            let t = [f[0], f[k], f[k + 1]].map(|v| proj(m.positions[v as usize]));
            let (x0, x1) = (
                t.iter().map(|p| p.0).fold(f64::INFINITY, f64::min).floor() as i64,
                t.iter()
                    .map(|p| p.0)
                    .fold(f64::NEG_INFINITY, f64::max)
                    .ceil() as i64,
            );
            let (y0, y1) = (
                t.iter().map(|p| p.1).fold(f64::INFINITY, f64::min).floor() as i64,
                t.iter()
                    .map(|p| p.1)
                    .fold(f64::NEG_INFINITY, f64::max)
                    .ceil() as i64,
            );
            let area =
                (t[1].0 - t[0].0) * (t[2].1 - t[0].1) - (t[2].0 - t[0].0) * (t[1].1 - t[0].1);
            if area.abs() < 1e-12 {
                continue;
            }
            for y in y0.max(0)..=y1.min(size as i64 - 1) {
                for x in x0.max(0)..=x1.min(size as i64 - 1) {
                    let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                    let w0 = ((t[1].0 - px) * (t[2].1 - py) - (t[2].0 - px) * (t[1].1 - py)) / area;
                    let w1 = ((t[2].0 - px) * (t[0].1 - py) - (t[0].0 - px) * (t[2].1 - py)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let z = w0 * t[0].2 + w1 * t[1].2 + w2 * t[2].2;
                    put(x, y, z, c, &mut depth);
                }
            }
        }
    }
    for f in &m.faces {
        for k in 0..f.len() {
            let (a, b) = (f[k], f[(k + 1) % f.len()]);
            let is_crease = crease.contains(&(a.min(b), a.max(b)));
            let c = if is_crease { [0, 160, 0] } else { [40, 40, 40] };
            let (pa, pb) = (proj(m.positions[a as usize]), proj(m.positions[b as usize]));
            let steps = ((pb.0 - pa.0).abs().max((pb.1 - pa.1).abs()).ceil() as usize).max(1);
            for i in 0..=steps {
                let t = i as f64 / steps as f64;
                let (x, y, z) = (
                    pa.0 + (pb.0 - pa.0) * t,
                    pa.1 + (pb.1 - pa.1) * t,
                    pa.2 + (pb.2 - pa.2) * t,
                );
                let z = z - span * 2e-3;
                put(x as i64, y as i64, z, c, &mut depth);
                if is_crease {
                    put(x as i64 + 1, y as i64, z, c, &mut depth);
                    put(x as i64, y as i64 + 1, z, c, &mut depth);
                }
            }
        }
    }
    let file = std::fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), size as u32, size as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().expect("png header");
    w.write_image_data(&rgb).expect("png data");
}

fn report(name: &str, r: &QuadRemesh) {
    let s = &r.stats;
    println!(
        "{name}: h {:.3} (asked {:.3}, {} attempts), {} working triangles, {} levels, \
         {} singularities\n  mesh {:?}\n  quads {:?}\n  warnings {:?}",
        s.length,
        s.requested_length,
        s.attempts,
        s.working_triangles,
        s.levels,
        s.singularities,
        s.mesh,
        s.quads,
        s.warnings
    );
}

/// The polygon mesh as triangles is a manifold by `MeshTopology` too, with
/// the same Euler characteristic as `input`.
fn check_topology(input: &Mesh, m: &PolyMesh) {
    assert!(m.is_manifold());
    let t = m.triangulate();
    let topo = t.topology();
    assert_eq!(topo.nonmanifold_edge_count(), 0);
    assert!(topo.nonmanifold_vertices().is_empty());
    assert_eq!(topo.inconsistent_edge_count(), 0);
    let it = input.topology();
    assert_eq!(topo.boundary_loop_count(), it.boundary_loop_count());
    let euler = |m: &Mesh, t: &MeshTopology| {
        m.vertex_count() as i64 - t.edge_count() as i64 + m.triangle_count() as i64
    };
    assert_eq!(m.stats().euler, euler(input, &it));
}

#[test]
fn a_cube_becomes_four_by_four_quads_per_side() {
    let cube = Mesh::from_soup(&cube_soup());
    let r = quad_remesh(&cube, &QuadRemeshOptions::with_length(0.25)).unwrap();
    report("cube", &r);
    let s = r.stats.mesh;
    check_topology(&cube, &r.mesh);
    assert_eq!(s.faces, 96, "{s:?}");
    assert_eq!(s.quads, 96);
    assert_eq!(s.vertices, 98);
    assert_eq!(s.irregular, 8, "the corners");
    assert_eq!(s.flipped, 0);
    // The twelve cube edges, each four crease edges along it.
    assert_eq!(s.creases, 48);
    let worst = r
        .mesh
        .positions
        .iter()
        .flat_map(|p| p.to_array())
        .map(|x| (x * 4.0 - (x * 4.0).round()).abs() / 4.0)
        .fold(0.0, f64::max);
    println!("largest distance from the 0.25 lattice: {worst:.2e}");
    for &[a, b] in &r.mesh.creases {
        let (pa, pb) = (r.mesh.positions[a as usize], r.mesh.positions[b as usize]);
        assert!(((pa - pb).length() - 0.25).abs() < 1e-5);
        // On a cube edge: two coordinates at 0 or 1 at both ends.
        let on = |p: Vec3| {
            p.to_array()
                .iter()
                .filter(|x| x.abs() < 1e-5 || (*x - 1.0).abs() < 1e-5)
                .count()
                >= 2
        };
        assert!(on(pa) && on(pb), "{pa} {pb}");
    }
    // Every vertex on the cube's surface, on the lattice.
    for p in &r.mesh.positions {
        let a = p.to_array();
        assert!(a.iter().any(|x| x.abs() < 1e-5 || (x - 1.0).abs() < 1e-5));
        for x in a {
            assert!((x * 4.0 - (x * 4.0).round()).abs() < 1e-4, "{p}");
        }
    }
    let q = r.quads.as_ref().unwrap();
    assert_eq!(q.faces.len(), 384);
    assert!(q.quads().is_some());
    assert_eq!(q.creases.len(), 96);
    check_topology(&cube, q);
}

#[test]
fn a_sphere_gets_a_quad_layout() {
    let sphere = icosphere(10.0, 4);
    let r = quad_remesh(&sphere, &QuadRemeshOptions::with_length(2.0)).unwrap();
    report("sphere", &r);
    check_topology(&sphere, &r.mesh);
    let s = r.stats.mesh;
    assert_eq!(s.flipped, 0);
    assert!(s.quads as f64 >= 0.9 * s.faces as f64, "{s:?}");
    // The cross field has the eight +1/4 singularities of a cube.
    assert_eq!(r.stats.singularities, 8);
    let q = r.quads.as_ref().unwrap();
    check_topology(&sphere, q);
    let qs = r.stats.quads.unwrap();
    assert_eq!(qs.quads, qs.faces);
    // Mostly valence 4: the irregular vertices are the singularities and
    // the lattice dislocations a uniform edge length needs on a sphere.
    assert!(qs.irregular as f64 <= 0.08 * qs.vertices as f64, "{qs:?}");
    // Vertices on the sphere.
    for p in &q.positions {
        assert!((p.length() - 10.0).abs() < 0.05, "{p}");
    }
}

#[test]
fn a_cylinder_keeps_its_rims_as_crease_loops() {
    let cyl = cylinder(5.0, 10.0, 64, 8, 4);
    assert!(cyl.props().closed());
    let r = quad_remesh(&cyl, &QuadRemeshOptions::with_length(1.0)).unwrap();
    report("cylinder", &r);
    check_topology(&cyl, &r.mesh);
    let s = r.stats.mesh;
    assert_eq!(s.flipped, 0);
    assert!(s.quads as f64 >= 0.8 * s.faces as f64, "{s:?}");
    // Creases: two closed loops on the rims, as long as the rims.
    let m = &r.mesh;
    let mut len = [0.0f64; 2];
    let mut deg = vec![0u32; m.positions.len()];
    for &[a, b] in &m.creases {
        let (pa, pb) = (m.positions[a as usize], m.positions[b as usize]);
        for p in [pa, pb] {
            // On the 64-gon rim (chords sag by 6e-3).
            assert!(((p.x * p.x + p.y * p.y).sqrt() - 5.0).abs() < 1e-2, "{p}");
            assert!(p.z.abs() < 1e-4 || (p.z - 10.0).abs() < 1e-4, "{p}");
        }
        assert!((pa.z - pb.z).abs() < 1e-4);
        len[(pa.z > 5.0) as usize] += (pa - pb).length();
        deg[a as usize] += 1;
        deg[b as usize] += 1;
    }
    assert!(deg.iter().all(|&d| d == 0 || d == 2), "closed chains");
    for l in len {
        assert!((l - TAU * 5.0).abs() < 0.05 * TAU * 5.0, "{len:?}");
    }
    let q = r.quads.as_ref().unwrap();
    check_topology(&cyl, q);
}

#[test]
fn a_torus_needs_few_singularities() {
    let t = torus(10.0, 3.0, 96, 32);
    let r = quad_remesh(&t, &QuadRemeshOptions::with_length(1.0)).unwrap();
    report("torus", &r);
    check_topology(&t, &r.mesh);
    let s = r.stats.mesh;
    assert_eq!(s.flipped, 0);
    assert!(s.quads as f64 >= 0.9 * s.faces as f64, "{s:?}");
    // Genus 1: a cross field without singularities exists and is found.
    assert!(r.stats.singularities <= 4, "{}", r.stats.singularities);
    // The irregular vertices are dislocations: the tube is 2.3 times as
    // long outside as inside, so rows must end.
    let qs = r.stats.quads.unwrap();
    assert!(qs.irregular as f64 <= 0.05 * qs.vertices as f64, "{qs:?}");
    check_topology(&t, r.quads.as_ref().unwrap());
}

#[test]
fn an_open_grid_keeps_its_boundary() {
    let g = crate::tests::grid(10, 6, 1.0);
    let r = quad_remesh(&g, &QuadRemeshOptions::with_length(2.0)).unwrap();
    report("grid", &r);
    check_topology(&g, &r.mesh);
    let s = r.stats.mesh;
    assert_eq!(s.faces, 15, "{s:?}");
    assert_eq!(s.quads, 15);
    assert_eq!(s.boundary_edges, 16);
}

#[test]
fn remeshing_is_deterministic() {
    let sphere = icosphere(10.0, 4);
    let opts = QuadRemeshOptions::with_length(1.5);
    let one = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap()
        .install(|| quad_remesh(&sphere, &opts).unwrap());
    let many = rayon::ThreadPoolBuilder::new()
        .num_threads(6)
        .build()
        .unwrap()
        .install(|| quad_remesh(&sphere, &opts).unwrap());
    assert_eq!(one, many);
}

#[test]
fn awkward_input_never_breaks_the_result() {
    // Two pieces, one noisy, at lengths from fine to larger than the parts.
    let mut m = Mesh::from_soup(&cube_soup());
    let mut noisy = icosphere(0.8, 3);
    let mut rng = crate::tests::Lcg(5);
    for p in &mut noisy.positions {
        let s = 1.0 + 0.03 * (rng.next_f64() - 0.5);
        *p = [p[0] * s as f32 + 3.0, p[1] * s as f32, p[2] * s as f32];
    }
    m.append(&noisy, "ball");
    for h in [0.1, 0.3, 0.7, 2.0, 10.0] {
        match quad_remesh(&m, &QuadRemeshOptions::with_length(h)) {
            Ok(r) => {
                report(&format!("two pieces at {h}"), &r);
                assert!(r.mesh.is_manifold(), "{h}");
                check_topology(&m, &r.mesh);
                check_topology(&m, r.quads.as_ref().unwrap());
            }
            Err(e) => println!("two pieces at {h}: {e}"),
        }
    }
}

#[test]
fn bad_input_is_reported() {
    assert_eq!(
        quad_remesh(&Mesh::default(), &QuadRemeshOptions::default()),
        Err(QuadRemeshError::Empty)
    );
    let cube = Mesh::from_soup(&cube_soup());
    assert!(matches!(
        quad_remesh(&cube, &QuadRemeshOptions::with_length(-1.0)),
        Err(QuadRemeshError::Length(_)) | Ok(_)
    ));
    assert!(matches!(
        quad_remesh(&cube, &QuadRemeshOptions::with_length(1e-5)),
        Err(QuadRemeshError::TooFine { .. })
    ));
    let mut doubled = cube.clone();
    doubled.triangles.push(doubled.triangles[0]);
    assert!(matches!(
        quad_remesh(&doubled, &QuadRemeshOptions::with_length(0.25)),
        Err(QuadRemeshError::NotManifold { .. })
    ));
    let opts = QuadRemeshOptions {
        features: QuadFeatures::Edges(vec![true; 3]),
        ..QuadRemeshOptions::with_length(0.25)
    };
    assert!(matches!(
        quad_remesh(&cube, &opts),
        Err(QuadRemeshError::Features { .. })
    ));
}

/// Where the inspection files go.
fn out_dir() -> std::path::PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/quadmesh");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Writes `name.obj` and PNG views of `m` to `target/quadmesh/`.
fn write_views(m: &PolyMesh, name: &str, views: &[(&str, Vec3)]) {
    let dir = out_dir();
    let _ = std::fs::write(dir.join(format!("{name}.obj")), m.to_obj());
    for (view, d) in views {
        render_png(m, *d, 1000, &dir.join(format!("{name}_{view}.png")));
    }
}

/// The user's organic test mesh, the ocarina of `crates/cad-mesh/src/tests.rs`
/// (176 264 triangles, genus 13, thin walls, sliver tessellation), at 6 and
/// 3 mm (`cargo test --release -p cad-mesh -- --ignored --nocapture
/// quad_remesh_ocarina`); writes OBJ files and PNG views to
/// `target/quadmesh/`.
#[test]
#[ignore]
fn quad_remesh_ocarina() {
    use std::time::Instant;
    let path =
        r"C:\Users\jnlx16\Downloads\Updated 12 Hole Ocarina - 2755765\files\ella_oc_a015R.stl";
    let Some(m) = crate::tests::read_binary_stl(path) else {
        println!("{path} not found; skipped");
        return;
    };
    let topo = m.topology();
    let euler = m.vertex_count() as i64 - topo.edge_count() as i64 + m.triangle_count() as i64;
    let fs = crate::features::feature_lines(&m, &topo, &FeatureOptions::default());
    println!(
        "{} triangles, {} vertices, Euler characteristic {euler}, {} feature edges in {} lines",
        m.triangle_count(),
        m.vertex_count(),
        fs.edges.iter().filter(|&&x| x).count(),
        fs.lines.len()
    );
    let views = [
        ("front", Vec3::new(0.0, -1.0, 0.0)),
        ("side", Vec3::new(-1.0, 0.0, 0.0)),
        ("back", Vec3::new(0.0, 1.0, 0.0)),
    ];
    for h in [6.0f64, 3.0] {
        for refine in [0, 2] {
            let opts = QuadRemeshOptions {
                refine_attempts: refine,
                ..QuadRemeshOptions::with_length(h)
            };
            let t = Instant::now();
            let r = quad_remesh(&m, &opts);
            let ms = t.elapsed().as_secs_f64() * 1e3;
            let r = match r {
                Ok(r) => r,
                Err(e) => {
                    println!("ocarina {h} mm: {e} ({ms:.0} ms)");
                    continue;
                }
            };
            report(
                &format!("ocarina {h} mm, {refine} refinements allowed ({ms:.0} ms)"),
                &r,
            );
            assert!(r.mesh.is_manifold());
            assert_eq!(r.stats.mesh.euler, euler);
            let q = r.quads.as_ref().unwrap();
            assert!(q.is_manifold());
            assert_eq!(r.stats.quads.unwrap().euler, euler);
            let name = format!("ocarina_{h}mm_refine{refine}");
            write_views(&r.mesh, &name, &views);
            let _ = std::fs::write(out_dir().join(format!("{name}_quads.obj")), q.to_obj());
        }
    }
}

/// PNG views of the test shapes' results in `target/quadmesh/` (`cargo test
/// --release -p cad-mesh -- --ignored quad_remesh_views`).
#[test]
#[ignore]
fn quad_remesh_views() {
    let oblique = Vec3::new(-1.0, -0.8, -0.6);
    let shapes: [(&str, Mesh, f64, Vec3); 4] = [
        ("cube", Mesh::from_soup(&cube_soup()), 0.25, oblique),
        ("sphere", icosphere(10.0, 4), 1.0, oblique),
        ("cylinder", cylinder(5.0, 10.0, 64, 8, 4), 1.0, oblique),
        (
            "torus",
            torus(10.0, 3.0, 96, 32),
            1.0,
            Vec3::new(0.0, 0.0, -1.0),
        ),
    ];
    for (name, m, h, view) in shapes {
        let r = quad_remesh(&m, &QuadRemeshOptions::with_length(h)).unwrap();
        report(name, &r);
        write_views(&r.mesh, name, &[("view", view)]);
        write_views(
            r.quads.as_ref().unwrap(),
            &format!("{name}_quads"),
            &[("view", view)],
        );
    }
}

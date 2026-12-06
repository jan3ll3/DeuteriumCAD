use crate::*;
use approx::assert_relative_eq;

/// A unit cube as a triangle soup (12 triangles, outward).
pub(crate) fn cube_soup() -> Vec<[f32; 3]> {
    let v = |x: u8, y: u8, z: u8| [x as f32, y as f32, z as f32];
    let quads = [
        [v(0, 0, 0), v(0, 1, 0), v(1, 1, 0), v(1, 0, 0)],
        [v(0, 0, 1), v(1, 0, 1), v(1, 1, 1), v(0, 1, 1)],
        [v(0, 0, 0), v(1, 0, 0), v(1, 0, 1), v(0, 0, 1)],
        [v(0, 1, 0), v(0, 1, 1), v(1, 1, 1), v(1, 1, 0)],
        [v(0, 0, 0), v(0, 0, 1), v(0, 1, 1), v(0, 1, 0)],
        [v(1, 0, 0), v(1, 1, 0), v(1, 1, 1), v(1, 0, 1)],
    ];
    quads
        .iter()
        .flat_map(|q| [q[0], q[1], q[2], q[0], q[2], q[3]])
        .collect()
}

#[test]
fn a_soup_welds_and_measures_as_a_closed_cube() {
    let m = Mesh::from_soup(&cube_soup());
    assert_eq!(m.vertex_count(), 8);
    assert_eq!(m.triangle_count(), 12);
    let p = m.props();
    assert!(p.closed(), "{p:?}");
    assert_relative_eq!(p.area, 6.0, max_relative = 1e-9);
    assert_relative_eq!(p.volume, 1.0, max_relative = 1e-9);
    assert_relative_eq!(p.centroid.x, 0.5, epsilon = 1e-9);
    let open = Mesh::new(m.positions.clone(), m.triangles[..11].to_vec());
    assert_eq!(open.props().boundary_edges, 3);
}

#[test]
fn encoding_round_trips_and_rejects_corruption() {
    let mut m = Mesh::from_soup(&cube_soup());
    m.groups.push(MeshGroup {
        name: "cube".into(),
        start: 0,
        count: 12,
    });
    let bytes = m.encode();
    assert_eq!(Mesh::decode(&bytes).unwrap(), m);
    assert_eq!(Mesh::decode(b"nope"), Err(DecodeError::Magic));
    assert!(Mesh::decode(&bytes[..bytes.len() - 3]).is_err());
    // An index past the vertices.
    let mut bad = m.clone();
    bad.triangles[0][0] = 99;
    assert!(matches!(
        Mesh::decode(&bad.encode()),
        Err(DecodeError::Invalid(_))
    ));
}

#[test]
fn display_splits_vertices_at_sharp_edges_only() {
    let m = Mesh::from_soup(&cube_soup());
    // Every cube corner has three faces at 90°: three normals each.
    let sharp = m.display(30f64.to_radians());
    assert_eq!(sharp.positions.len(), 24);
    assert_eq!(sharp.indices.len(), 36);
    for (t, tri) in m.triangles.iter().enumerate() {
        let [a, b, c] = tri.map(|i| m.point(i));
        let n = (b - a).cross(c - a).normalize();
        for k in 0..3 {
            let i = sharp.indices[t * 3 + k] as usize;
            assert_eq!(sharp.positions[i], m.positions[tri[k] as usize]);
            let d = sharp.normals[i];
            let dot = n.x * d[0] as f64 + n.y * d[1] as f64 + n.z * d[2] as f64;
            assert!(dot > 0.999, "corner normal {d:?} vs face {n:?}");
        }
    }
    // With a wide crease angle the corners stay shared.
    let smooth = m.display(100f64.to_radians());
    assert_eq!(smooth.positions.len(), 8);
}

#[test]
fn a_mirror_keeps_the_mesh_facing_out() {
    let m = Mesh::from_soup(&cube_soup());
    let t = cad_math::Transform(cad_math::DAffine3::from_scale(cad_math::DVec3::new(
        -1.0, 1.0, 1.0,
    )));
    let p = m.transformed(&t).props();
    assert_relative_eq!(p.volume, 1.0, max_relative = 1e-9);
    assert_relative_eq!(p.centroid.x, -0.5, epsilon = 1e-9);
}

#[test]
fn orienting_turns_flipped_triangles_and_inside_out_pieces() {
    let good = Mesh::from_soup(&cube_soup());
    let mut m = good.clone();
    m.triangles[3].swap(1, 2);
    m.triangles[7].swap(1, 2);
    assert!(m.props().volume < 1.0);
    assert_eq!(m.orient(), 2);
    assert_eq!(m, good);
    // Inside out as a whole: every triangle turns.
    let mut inside_out = good.reversed();
    assert_eq!(inside_out.orient(), 12);
    assert_relative_eq!(inside_out.props().volume, 1.0, max_relative = 1e-9);
}

/// A flat grid of `nx` x `ny` squares of side `size` in the XY plane, two
/// triangles each (diagonals all the same way), facing +Z. Vertex `(i, j)`
/// is `j * (nx + 1) + i`.
pub(crate) fn grid(nx: u32, ny: u32, size: f32) -> Mesh {
    let mut p = Vec::new();
    for j in 0..=ny {
        for i in 0..=nx {
            p.push([i as f32 * size, j as f32 * size, 0.0]);
        }
    }
    let id = |i: u32, j: u32| j * (nx + 1) + i;
    let mut t = Vec::new();
    for j in 0..ny {
        for i in 0..nx {
            t.push([id(i, j), id(i + 1, j), id(i + 1, j + 1)]);
            t.push([id(i, j), id(i + 1, j + 1), id(i, j + 1)]);
        }
    }
    Mesh::new(p, t)
}

/// A UV sphere of radius `r` centred at the origin: `nu` segments around,
/// `nv` bands from pole to pole, facing out.
pub(crate) fn uv_sphere(r: f64, nu: u32, nv: u32) -> Mesh {
    use std::f64::consts::PI;
    let mut p = vec![[0.0, 0.0, r as f32]];
    for j in 1..nv {
        let th = PI * j as f64 / nv as f64;
        for i in 0..nu {
            let ph = 2.0 * PI * i as f64 / nu as f64;
            p.push(
                [
                    r * th.sin() * ph.cos(),
                    r * th.sin() * ph.sin(),
                    r * th.cos(),
                ]
                .map(|x| x as f32),
            );
        }
    }
    p.push([0.0, 0.0, -r as f32]);
    let south = p.len() as u32 - 1;
    let id = |i: u32, j: u32| 1 + (j - 1) * nu + i % nu;
    let mut t = Vec::new();
    for i in 0..nu {
        t.push([0, id(i, 1), id(i + 1, 1)]);
        t.push([south, id(i + 1, nv - 1), id(i, nv - 1)]);
    }
    for j in 1..nv - 1 {
        for i in 0..nu {
            t.push([id(i, j), id(i, j + 1), id(i + 1, j + 1)]);
            t.push([id(i, j), id(i + 1, j + 1), id(i + 1, j)]);
        }
    }
    Mesh::new(p, t)
}

/// An icosahedron subdivided `levels` times and pushed onto a sphere of
/// radius `r` (20 * 4^levels triangles, facing out).
pub(crate) fn icosphere(r: f64, levels: u32) -> Mesh {
    use std::collections::HashMap;
    let g = (1.0 + 5f64.sqrt()) / 2.0;
    let mut p: Vec<cad_math::Vec3> = [
        [-1.0, g, 0.0],
        [1.0, g, 0.0],
        [-1.0, -g, 0.0],
        [1.0, -g, 0.0],
        [0.0, -1.0, g],
        [0.0, 1.0, g],
        [0.0, -1.0, -g],
        [0.0, 1.0, -g],
        [g, 0.0, -1.0],
        [g, 0.0, 1.0],
        [-g, 0.0, -1.0],
        [-g, 0.0, 1.0],
    ]
    .iter()
    .map(|a| cad_math::Vec3::from_array(*a).normalize())
    .collect();
    let mut t: Vec<[u32; 3]> = vec![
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
    for _ in 0..levels {
        let mut mid: HashMap<(u32, u32), u32> = HashMap::new();
        let mut get = |a: u32, b: u32, p: &mut Vec<cad_math::Vec3>| {
            *mid.entry((a.min(b), a.max(b))).or_insert_with(|| {
                p.push(((p[a as usize] + p[b as usize]) * 0.5).normalize());
                p.len() as u32 - 1
            })
        };
        let mut nt = Vec::with_capacity(t.len() * 4);
        for &[a, b, c] in &t {
            let ab = get(a, b, &mut p);
            let bc = get(b, c, &mut p);
            let ca = get(c, a, &mut p);
            nt.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
        }
        t = nt;
    }
    let p = p
        .iter()
        .map(|v| (*v * r).to_array().map(|x| x as f32))
        .collect();
    Mesh::new(p, t)
}

/// An open tube of radius `r` along Z from 0 to `h`: `nu` segments around,
/// `nv` rings of triangles; alternate rings are turned by half a segment so
/// the triangles are not right-angled.
pub(crate) fn tube(r: f64, h: f64, nu: u32, nv: u32) -> Mesh {
    use std::f64::consts::PI;
    let mut p = Vec::new();
    for j in 0..=nv {
        let off = if j % 2 == 1 { 0.5 } else { 0.0 };
        for i in 0..nu {
            let ph = 2.0 * PI * (i as f64 + off) / nu as f64;
            p.push([r * ph.cos(), r * ph.sin(), h * j as f64 / nv as f64].map(|x| x as f32));
        }
    }
    let id = |i: u32, j: u32| j * nu + i % nu;
    let mut t = Vec::new();
    for j in 0..nv {
        for i in 0..nu {
            if j % 2 == 0 {
                t.push([id(i, j), id(i + 1, j), id(i, j + 1)]);
                t.push([id(i + 1, j), id(i + 1, j + 1), id(i, j + 1)]);
            } else {
                t.push([id(i, j), id(i + 1, j), id(i + 1, j + 1)]);
                t.push([id(i, j), id(i + 1, j + 1), id(i, j + 1)]);
            }
        }
    }
    Mesh::new(p, t)
}

/// A cube with every face split into `n` x `n` squares (two triangles
/// each), pushed onto a sphere of radius `r`: 12 n² triangles of regular
/// valence, facing out.
pub(crate) fn cube_sphere(r: f64, n: u32) -> Mesh {
    let mut soup = Vec::with_capacity((36 * n * n) as usize);
    let faces: [([f64; 3], [f64; 3], [f64; 3]); 6] = [
        ([-1.0, -1.0, -1.0], [0.0, 2.0, 0.0], [2.0, 0.0, 0.0]),
        ([-1.0, -1.0, 1.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]),
        ([-1.0, -1.0, -1.0], [2.0, 0.0, 0.0], [0.0, 0.0, 2.0]),
        ([-1.0, 1.0, -1.0], [0.0, 0.0, 2.0], [2.0, 0.0, 0.0]),
        ([-1.0, -1.0, -1.0], [0.0, 0.0, 2.0], [0.0, 2.0, 0.0]),
        ([1.0, -1.0, -1.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]),
    ];
    for (o, u, v) in faces {
        let at = |i: u32, j: u32| {
            let (s, t) = (i as f64 / n as f64, j as f64 / n as f64);
            let p = cad_math::Vec3::new(
                o[0] + u[0] * s + v[0] * t,
                o[1] + u[1] * s + v[1] * t,
                o[2] + u[2] * s + v[2] * t,
            );
            (p.normalize() * r).to_array().map(|x| x as f32)
        };
        for j in 0..n {
            for i in 0..n {
                let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
                soup.extend([a, b, c, a, c, d]);
            }
        }
    }
    Mesh::from_soup(&soup)
}

/// Reads a binary STL: 80-byte header, triangle count, 50 bytes per
/// triangle (normal, three corners, attribute).
pub(crate) fn read_binary_stl(path: &str) -> Option<Mesh> {
    let bytes = std::fs::read(path).ok()?;
    let n = u32::from_le_bytes(bytes.get(80..84)?.try_into().ok()?) as usize;
    let mut corners = Vec::with_capacity(n * 3);
    for t in 0..n {
        let rec = bytes.get(84 + t * 50..84 + t * 50 + 50)?;
        for c in 0..3 {
            let f = |k: usize| {
                let o = 12 + c * 12 + k * 4;
                f32::from_le_bytes(rec[o..o + 4].try_into().unwrap())
            };
            corners.push([f(0), f(1), f(2)]);
        }
    }
    Some(Mesh::from_soup(&corners))
}

/// A small deterministic pseudo-random generator for tests.
pub(crate) struct Lcg(pub u64);

impl Lcg {
    /// A value in [0, 1).
    pub(crate) fn next_f64(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[test]
fn the_test_shapes_are_closed_and_measure_right() {
    let s = uv_sphere(2.0, 32, 16).props();
    assert!(s.closed());
    assert_relative_eq!(
        s.volume,
        4.0 / 3.0 * std::f64::consts::PI * 8.0,
        max_relative = 0.03
    );
    let i = icosphere(2.0, 3).props();
    assert!(i.closed());
    assert_relative_eq!(
        i.volume,
        4.0 / 3.0 * std::f64::consts::PI * 8.0,
        max_relative = 0.03
    );
    let g = grid(3, 2, 2.0).props();
    assert_relative_eq!(g.area, 24.0, max_relative = 1e-9);
    let c = cube_sphere(2.0, 8).props();
    assert!(c.closed() && c.volume > 0.0);
    assert_relative_eq!(
        c.volume,
        4.0 / 3.0 * std::f64::consts::PI * 8.0,
        max_relative = 0.03
    );
    let t = tube(1.0, 3.0, 64, 10).props();
    assert_relative_eq!(
        t.area,
        2.0 * std::f64::consts::PI * 3.0,
        max_relative = 0.01
    );
}

/// Timings on real and large meshes (run with `cargo test --release -p
/// cad-mesh -- --ignored --nocapture timing`).
mod timing {
    use super::*;
    use crate::reduce::ReduceOptions;
    use crate::{CurvatureOptions, FeatureOptions, SmoothOptions};
    use std::time::Instant;

    const OCARINA: &str =
        r"C:\Users\jnlx16\Downloads\Updated 12 Hole Ocarina - 2755765\files\ella_oc_a015R.stl";

    fn time<T>(label: &str, f: impl FnOnce() -> T) -> T {
        let t = Instant::now();
        let r = f();
        println!("{label:<28} {:>9.1} ms", t.elapsed().as_secs_f64() * 1e3);
        r
    }

    fn run_all(m: &Mesh, remesh_length: Option<f64>) {
        let p = m.props();
        let bb = m.bbox();
        println!(
            "{} triangles, {} vertices, size {:.1} x {:.1} x {:.1} mm, closed {}",
            m.triangle_count(),
            m.vertex_count(),
            bb.max.x - bb.min.x,
            bb.max.y - bb.min.y,
            bb.max.z - bb.min.z,
            p.closed()
        );
        let topo = time("topology", || m.topology());
        println!(
            "  edges {}, boundary loops {}, components {}, non-manifold vertices {}",
            topo.edge_count(),
            topo.boundary_loop_count(),
            topo.component_count(),
            topo.nonmanifold_vertices().len()
        );
        let c = time("curvature", || {
            m.curvature(&topo, &CurvatureOptions::default())
        });
        let mut h: Vec<f32> = c.mean_all();
        h.sort_by(f32::total_cmp);
        println!(
            "  mean curvature 5/50/95 %: {:.3} {:.3} {:.3}",
            h[h.len() / 20],
            h[h.len() / 2],
            h[h.len() * 19 / 20]
        );
        let f = time("feature lines", || {
            crate::features::feature_lines(m, &topo, &FeatureOptions::default())
        });
        println!(
            "  {} feature edges in {} lines, longest {:.1} mm",
            f.edges.iter().filter(|&&x| x).count(),
            f.lines.len(),
            f.lines.iter().map(|l| l.length).fold(0.0, f64::max)
        );
        time("saliency", || crate::features::saliency(&topo, &c, 8));
        let r = time("reduce to 20k", || {
            m.reduce(&topo, &ReduceOptions::to_triangles(20_000))
        });
        let rp = r.mesh.props();
        println!(
            "  {} triangles, closed {}, volume {:.1} -> {:.1}",
            r.mesh.triangle_count(),
            rp.closed(),
            p.volume,
            rp.volume
        );
        if let Some(len) = remesh_length {
            let opts = crate::remesh::RemeshOptions::uniform(len);
            let rm = time("remesh", || crate::remesh::remesh(m, &topo, &opts));
            let rp = rm.props();
            println!(
                "  {} triangles, closed {}, volume {:.1}",
                rm.triangle_count(),
                rp.closed(),
                rp.volume
            );
        }
        time("smooth (10 iterations)", || {
            crate::smooth::smooth_taubin(m, &topo, &SmoothOptions::default())
        });
    }

    #[test]
    #[ignore]
    fn timing_ocarina() {
        let Some(m) = time("read STL", || read_binary_stl(OCARINA)) else {
            println!("{OCARINA} not found; skipped");
            return;
        };
        run_all(&m, Some(1.0));
    }

    #[test]
    #[ignore]
    fn timing_two_million_triangle_sphere() {
        // A cube sphere: regular valences (a UV sphere's poles have one
        // vertex with 1 414 neighbours, which no local operation likes).
        let m = time("generate", || cube_sphere(50.0, 408));
        run_all(&m, None);
    }
}
/// A closed cylinder (radius 5, height 10) with `n` sides.
fn cylinder(n: usize) -> Mesh {
    let mut soup = Vec::new();
    let p = |k: usize, z: f32| {
        let a = std::f32::consts::TAU * (k % n) as f32 / n as f32;
        [5.0 * a.cos(), 5.0 * a.sin(), z]
    };
    for k in 0..n {
        let (a0, a1, b0, b1) = (p(k, 0.0), p(k + 1, 0.0), p(k, 10.0), p(k + 1, 10.0));
        soup.extend([a0, a1, b1, a0, b1, b0]);
        soup.extend([[0.0, 0.0, 0.0], a1, a0]);
        soup.extend([[0.0, 0.0, 10.0], b0, b1]);
    }
    Mesh::from_soup(&soup)
}

#[test]
fn fast_face_groups_follow_sharp_edges() {
    let cube = Mesh::from_soup(&cube_soup());
    let g = fast_groups(&cube, &FastOptions::default());
    assert_eq!(g.count, 6);
    // Each side's two triangles share a group.
    for m in g.members() {
        assert_eq!(m.len(), 2);
    }
    let cyl = cylinder(48);
    assert!(cyl.props().closed());
    let g = fast_groups(&cyl, &FastOptions::default());
    assert_eq!(g.count, 3, "side and two caps");
    // A threshold below the facet angle (7.5°) splits the side apart, and
    // the strips are each far below a 10 % share: they merge back.
    let fine = FastOptions {
        angle: 5f64.to_radians(),
        min_area: 0.0,
    };
    assert!(fast_groups(&cyl, &fine).count > 40);
    let merged = FastOptions {
        angle: 5f64.to_radians(),
        min_area: 0.1,
    };
    assert!(fast_groups(&cyl, &merged).count <= 6);
}

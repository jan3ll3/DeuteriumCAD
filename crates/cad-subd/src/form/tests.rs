//! FORM cages: primitives, open cages and the edits.

use super::*;
use cad_brep::props::mass_props;
use cad_brep::tess::tessellate_with_cache;
use cad_brep::validate::validate;
use cad_geom::TessTol;

fn tol() -> Tolerance {
    Tolerance::default()
}

fn props(b: &Body) -> cad_brep::props::MassProps {
    let t = TessTol {
        chord: 1e-3,
        angle: 5f64.to_radians(),
        max_len: 0.0,
    };
    mass_props(&tessellate_with_cache(b, &t).0)
}

fn xy() -> Frame {
    Frame::from_normal(Point3::ZERO, Vec3::Z)
}

#[test]
fn an_open_plane_is_a_flat_sheet_through_its_corners() {
    let c = plane_cage(&xy(), [10.0, 6.0], [2, 3]);
    assert!(is_open(&c));
    assert_eq!(boundary_loops(&c).len(), 1);
    assert_eq!(boundary_loops(&c)[0].len(), 10);
    let b = surface_body(&c, 1, tol()).unwrap();
    assert!(b.is_sheet());
    assert!(validate(&b).is_empty(), "{:?}", validate(&b));
    let area = props(&b).area;
    assert!((area - 60.0).abs() < 1e-6, "{area}");
}

#[test]
fn closed_primitives_are_solids() {
    let boxed = box_cage(Point3::ZERO, Vec3::new(10.0, 8.0, 6.0), [2, 2, 2]);
    assert!(!is_open(&boxed));
    let b = surface_body(&boxed, 1, tol()).unwrap();
    assert!(!b.is_sheet() && validate(&b).is_empty());
    assert!(props(&b).volume > 100.0);
    // A sphere of radius 10: its surface within a couple of percent of it.
    let s = sphere_cage(&xy(), 10.0, [8, 6]).unwrap();
    let lim = limit_points(&s).unwrap();
    for p in &lim {
        assert!((p.length() - 10.0).abs() < 0.5, "{}", p.length());
    }
    let v = props(&surface_body(&s, 1, tol()).unwrap()).volume;
    let want = 4.0 / 3.0 * std::f64::consts::PI * 1000.0;
    assert!((v - want).abs() / want < 0.05, "{v}");
    let q = quadball_cage(Point3::ZERO, 5.0, 2).unwrap();
    assert!(validate(&surface_body(&q, 1, tol()).unwrap()).is_empty());
    let t = torus_cage(&xy(), 20.0, 5.0, [12, 8]);
    let tb = surface_body(&t, 1, tol()).unwrap();
    assert!(validate(&tb).is_empty());
    let want = 2.0 * std::f64::consts::PI.powi(2) * 20.0 * 25.0;
    let v = props(&tb).volume;
    assert!((v - want).abs() / want < 0.05, "{v} vs {want}");
}

#[test]
fn an_open_cylinder_keeps_its_radius_and_a_capped_one_is_closed() {
    let c = cylinder_cage(&xy(), 5.0, 20.0, [8, 4], false);
    assert_eq!(boundary_loops(&c).len(), 2);
    let lim = limit_points(&c).unwrap();
    for p in &lim {
        let r = (p.x * p.x + p.y * p.y).sqrt();
        assert!((r - 5.0).abs() < 1e-9, "{r}");
    }
    let b = surface_body(&c, 1, tol()).unwrap();
    assert!(b.is_sheet() && validate(&b).is_empty());
    let capped = cylinder_cage(&xy(), 5.0, 20.0, [8, 4], true);
    assert!(!is_open(&capped));
    assert!(validate(&surface_body(&capped, 1, tol()).unwrap()).is_empty());
}

#[test]
fn edge_loops_subdivision_and_creases() {
    let mut c = box_cage(Point3::ZERO, Vec3::splat(10.0), [1, 1, 1]);
    assert_eq!(c.quads.len(), 6);
    let [a, b] = [c.quads[0][0], c.quads[0][1]];
    insert_edge_loop(&mut c, a, b, 0.3).unwrap();
    // A ring of four faces around the box, each split.
    assert_eq!(c.quads.len(), 10);
    check(&c).unwrap();
    subdivide(&mut c, &[]).unwrap();
    assert_eq!(c.quads.len(), 40);
    check(&c).unwrap();
    // Creased edges make the surface pass closer to the cage.
    let mut sharp = box_cage(Point3::ZERO, Vec3::splat(10.0), [2, 2, 2]);
    let edges: Vec<[u32; 2]> = sharp
        .quads
        .iter()
        .flat_map(|q| (0..4).map(move |k| [q[k], q[(k + 1) % 4]]))
        .collect();
    set_creases(&mut sharp, &edges, true).unwrap();
    let v_sharp = props(&surface_body(&sharp, 1, tol()).unwrap()).volume;
    let soft = box_cage(Point3::ZERO, Vec3::splat(10.0), [2, 2, 2]);
    let v_soft = props(&surface_body(&soft, 1, tol()).unwrap()).volume;
    assert!(v_sharp > v_soft, "{v_sharp} vs {v_soft}");
    set_creases(&mut sharp, &edges, false).unwrap();
    assert!(sharp.creases.is_empty());
}

#[test]
fn delete_fill_weld_unweld_and_bridge() {
    let mut c = box_cage(Point3::ZERO, Vec3::splat(10.0), [2, 2, 2]);
    let top: Vec<u32> = (0..c.quads.len() as u32)
        .filter(|f| {
            c.quads[*f as usize]
                .iter()
                .all(|v| c.positions[*v as usize].z > 4.9)
        })
        .collect();
    assert_eq!(top.len(), 4);
    delete(&mut c, &[], &[], &top).unwrap();
    assert!(is_open(&c));
    let hole = boundary_loops(&c)[0].clone();
    assert_eq!(hole.len(), 8);
    fill_hole(&mut c, hole[0]).unwrap();
    assert!(!is_open(&c));
    assert!(validate(&surface_body(&c, 1, tol()).unwrap()).is_empty());
    // A plane cut along its middle edges, then joined again.
    let mut p = plane_cage(&xy(), [10.0, 10.0], [2, 1]);
    let n0 = p.positions.len();
    let mid: Vec<[u32; 2]> = {
        let shared: Vec<u32> = (0..p.positions.len() as u32)
            .filter(|v| p.positions[*v as usize].x.abs() < 1e-9)
            .collect();
        vec![[shared[0], shared[1]]]
    };
    unweld(&mut p, &mid).unwrap();
    assert_eq!(p.positions.len(), n0 + 2);
    assert_eq!(boundary_loops(&p).len(), 2);
    let welded = weld_within(&mut p, 1e-6).unwrap();
    assert_eq!(welded, 2);
    assert_eq!(p.positions.len(), n0);
    assert_eq!(boundary_loops(&p).len(), 1);
    // Two facing plates bridged into one tube.
    let mut a = plane_cage(&xy(), [10.0, 10.0], [2, 2]);
    let top = plane_cage(
        &Frame::from_normal(Point3::new(0.0, 0.0, 10.0), -Vec3::Z),
        [10.0, 10.0],
        [2, 2],
    );
    let off = a.positions.len() as u32;
    a.positions.extend(top.positions.iter().copied());
    a.quads.extend(top.quads.iter().map(|q| q.map(|v| v + off)));
    let la = boundary_loops(&a)[0][0];
    let lb = (off..a.positions.len() as u32)
        .filter(|v| boundary_loops(&a).iter().any(|l| l.contains(v)))
        .min_by(|x, y| {
            let d = |v: &u32| a.positions[*v as usize].distance(a.positions[la as usize]);
            d(x).total_cmp(&d(y))
        })
        .unwrap();
    bridge(&mut a, la, lb, 2).unwrap();
    assert!(!is_open(&a));
    assert!(validate(&surface_body(&a, 1, tol()).unwrap()).is_empty());
}

#[test]
fn thicken_extrude_mirror_and_circular() {
    let mut p = plane_cage(&xy(), [10.0, 10.0], [2, 2]);
    thicken(&mut p, 2.0).unwrap();
    assert!(!is_open(&p));
    assert!(validate(&surface_body(&p, 1, tol()).unwrap()).is_empty());
    let mut c = box_cage(Point3::ZERO, Vec3::splat(10.0), [1, 1, 1]);
    extrude_faces(&mut c, &[0], 5.0).unwrap();
    assert_eq!(c.quads.len(), 10);
    assert!(validate(&surface_body(&c, 1, tol()).unwrap()).is_empty());
    // Half a plate on x ≥ 0 mirrored about YZ: one plate, joined.
    let mut half = plane_cage(
        &Frame::from_normal(Point3::new(5.0, 0.0, 0.0), Vec3::Z),
        [10.0, 10.0],
        [2, 2],
    );
    let n = half.positions.len();
    mirror_duplicate(&mut half, &Frame::from_normal(Point3::ZERO, Vec3::X), 1e-6).unwrap();
    assert_eq!(half.positions.len(), 2 * n - 3);
    assert_eq!(boundary_loops(&half).len(), 1);
    let pairs = mirror_pairs(&half, &Frame::from_normal(Point3::ZERO, Vec3::X), 1e-6);
    assert_eq!(pairs.len(), n);
    // A quarter of a ring made whole.
    let mut quarter = plane_cage(
        &Frame::from_normal(Point3::new(10.0, 10.0, 0.0), Vec3::Z),
        [10.0, 10.0],
        [1, 1],
    );
    circular_duplicate(&mut quarter, (Point3::ZERO, Vec3::Z), 4, 1e-6).unwrap();
    assert_eq!(quarter.quads.len(), 4);
}

#[test]
fn interpolate_flatten_pull_and_repair() {
    let mut c = box_cage(Point3::ZERO, Vec3::splat(10.0), [2, 2, 2]);
    let before = c.positions.clone();
    interpolate(&mut c, &[]).unwrap();
    let lim = limit_points(&c).unwrap();
    for (p, q) in lim.iter().zip(&before) {
        assert!(p.distance(*q) < 1e-5, "{}", p.distance(*q));
    }
    let mut c = box_cage(Point3::ZERO, Vec3::splat(10.0), [2, 2, 2]);
    let top: Vec<u32> = (0..c.positions.len() as u32)
        .filter(|v| c.positions[*v as usize].z > 4.9)
        .collect();
    let mut t = Transform::translation(Vec3::new(0.0, 0.0, 1.0));
    transform_vertices(&mut c, &top[..2], &t);
    flatten(&mut c, &top, None).unwrap();
    let pts: Vec<Point3> = top.iter().map(|v| c.positions[*v as usize]).collect();
    let f = best_plane(&pts).unwrap();
    assert!(pts.iter().all(|p| (*p - f.origin).dot(f.z).abs() < 1e-9));
    t = Transform::IDENTITY;
    let _ = t;
    let moved = pull(&mut c, &top, |p| Some(Point3::new(p.x, p.y, 20.0)));
    assert_eq!(moved, top.len());
    // A flipped quad is turned back.
    let mut c = box_cage(Point3::ZERO, Vec3::splat(10.0), [1, 1, 1]);
    c.quads[2].reverse();
    assert!(check(&c).is_err());
    repair(&mut c);
    check(&c).unwrap();
    make_uniform(&mut c, 2);
}

#[test]
fn repair_turns_back_the_odd_face_even_when_it_is_the_first() {
    // The walk starts at quad 0: when that is the face turned the wrong
    // way, Repair once turned the other 23 to agree with it, leaving the
    // box inside out.
    let good = box_cage(Point3::ZERO, Vec3::splat(10.0), [2, 2, 2]);
    let volume = props(&surface_body(&good, 1, tol()).unwrap()).volume;
    assert!(volume > 0.0);
    let mut c = good.clone();
    c.quads[0].reverse();
    assert!(check(&c).is_err());
    assert_eq!(repair(&mut c), 1);
    assert_eq!(c, good);
    // An open sheet keeps the way most of its faces look.
    let sheet = plane_cage(&xy(), [10.0, 6.0], [3, 2]);
    let mut c = sheet.clone();
    c.quads[0].reverse();
    assert_eq!(repair(&mut c), 1);
    assert_eq!(c, sheet);
    // A sound cage needs nothing.
    let mut c = good.clone();
    assert_eq!(repair(&mut c), 0);
    assert_eq!(c, good);
}

#[test]
fn exact_subdivide_keeps_the_limit_surface() {
    use crate::refine::{catmull_clark, catmull_clark_levels};
    // Closed with valence-3 corners, poles, an open sheet, an open tube,
    // creases and corners: every old vertex keeps its limit position.
    let mut creased = box_cage(Point3::ZERO, Vec3::new(10.0, 8.0, 6.0), [2, 2, 2]);
    let top: Vec<[u32; 2]> = creased
        .quads
        .iter()
        .flat_map(|q| (0..4).map(move |k| [q[k], q[(k + 1) % 4]]))
        .filter(|[a, b]| {
            let p = |v: &u32| creased.positions[*v as usize];
            let rim = |v: &u32| p(v).z > 2.9 && (p(v).x.abs() > 1e-9 || p(v).y.abs() > 1e-9);
            rim(a) && rim(b)
        })
        .collect();
    // The rim of the top: a closed crease loop (a crease that ends inside
    // the surface, a dart, is evaluated as smooth, so exact subdivision
    // moves it a little).
    assert_eq!(top.len(), 16);
    set_creases(&mut creased, &top, true).unwrap();
    creased.corners.push(creased.quads[0][0]);
    let cages = [
        box_cage(Point3::ZERO, Vec3::new(10.0, 8.0, 6.0), [2, 2, 2]),
        sphere_cage(&xy(), 10.0, [8, 6]).unwrap(),
        plane_cage(&xy(), [10.0, 6.0], [3, 2]),
        cylinder_cage(&xy(), 5.0, 20.0, [8, 3], false),
        torus_cage(&xy(), 20.0, 5.0, [12, 8]),
        creased,
    ];
    for c in &cages {
        let before = limit_points(c).unwrap();
        let r = catmull_clark(c).unwrap();
        check(&r).unwrap();
        assert_eq!(r.quads.len(), 4 * c.quads.len());
        assert_eq!(r.creases.len(), 2 * c.creases.len());
        assert_eq!(r.corners, c.corners);
        let after = limit_points(&r).unwrap();
        for (v, p) in before.iter().enumerate() {
            assert!(
                p.distance(after[v]) < 1e-9,
                "vertex {v}: {p} vs {}",
                after[v]
            );
        }
        let b = surface_body(&r, 1, tol()).unwrap();
        assert!(validate(&b).is_empty(), "{:?}", validate(&b));
        assert_eq!(b.is_sheet(), is_open(c));
    }
    // The volume stays (the patches around extraordinary vertices get
    // closer to the exact limit surface, nothing more).
    let c = box_cage(Point3::ZERO, Vec3::splat(10.0), [2, 2, 2]);
    let v0 = props(&surface_body(&c, 1, tol()).unwrap()).volume;
    let r = catmull_clark_levels(&c, 2).unwrap();
    let v2 = props(&surface_body(&r, 1, tol()).unwrap()).volume;
    assert!((v2 - v0).abs() / v0 < 1e-2, "{v0} vs {v2}");
    // A regular torus keeps its surface exactly: its area is unchanged.
    let t = torus_cage(&xy(), 20.0, 5.0, [12, 8]);
    let a0 = props(&surface_body(&t, 1, tol()).unwrap()).area;
    let a1 = props(&surface_body(&catmull_clark(&t).unwrap(), 1, tol()).unwrap()).area;
    assert!((a1 - a0).abs() / a0 < 1e-4, "{a0} vs {a1}");
}

#[test]
fn surfaces_stencils_interpolation_and_pull_are_the_same_for_1_4_and_7_threads() {
    // Over a thousand faces each, so every parallel loop splits: a box with
    // a crease loop and a corner, an open sheet, a sphere with poles.
    let mut creased = box_cage(Point3::ZERO, Vec3::splat(40.0), [13, 13, 13]);
    let rim: Vec<[u32; 2]> = creased
        .quads
        .iter()
        .flat_map(|q| (0..4).map(move |k| [q[k], q[(k + 1) % 4]]))
        .filter(|[a, b]| {
            let on = |v: &u32| {
                let p = creased.positions[*v as usize];
                (p.z - 20.0).abs() < 1e-9
                    && ((p.x.abs() - 20.0).abs() < 1e-9 || (p.y.abs() - 20.0).abs() < 1e-9)
            };
            on(a) && on(b)
        })
        .collect();
    assert_eq!(
        rim.len(),
        2 * 4 * 13,
        "the top rim, each edge from both quads"
    );
    set_creases(&mut creased, &rim, true).unwrap();
    creased.corners.push(creased.quads[0][0]);
    let cages = [
        creased,
        plane_cage(&xy(), [40.0, 30.0], [40, 30]),
        sphere_cage(&xy(), 20.0, [32, 24]).unwrap(),
    ];
    let pools: Vec<rayon::ThreadPool> = [1, 4, 7]
        .into_iter()
        .map(|n| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(n)
                .build()
                .unwrap()
        })
        .collect();
    for c in &cages {
        assert!(c.quads.len() >= 700, "{}", c.quads.len());
        let run = |pool: &rayon::ThreadPool| {
            pool.install(|| {
                let topo = c.topology_open().unwrap();
                let nets = crate::acc::control_nets(c, &topo);
                let body = surface_body(c, 3, tol()).unwrap();
                let stencils = limit_stencils(c).unwrap();
                let lim = limit_points(c).unwrap();
                // Interpolate: every third vertex's surface point lifted by
                // a bump.
                let verts: Vec<u32> = (0..c.positions.len() as u32).step_by(3).collect();
                let targets: Vec<Point3> = verts
                    .iter()
                    .map(|v| {
                        let p = lim[*v as usize];
                        p + Vec3::Z * (0.1 * p.x).sin()
                    })
                    .collect();
                let mut moved = c.clone();
                interpolate_to(&mut moved, &verts, &targets).unwrap();
                // Pull every vertex onto a sphere of radius 25.
                let all: Vec<u32> = (0..c.positions.len() as u32).collect();
                let mut pulled = c.clone();
                let n = pull(&mut pulled, &all, |p| {
                    (p.length() > 1e-9).then(|| p.normalize() * 25.0)
                });
                (nets, body, stencils, moved, pulled, n)
            })
        };
        let one = run(&pools[0]);
        assert!(validate(&one.1).is_empty(), "{:?}", validate(&one.1));
        assert_eq!(one.1.faces.len(), c.quads.len());
        for pool in &pools[1..] {
            let other = run(pool);
            assert!(other.0 == one.0, "control nets differ");
            assert!(other.1 == one.1, "the B-rep bodies differ");
            assert!(other.2 == one.2, "limit stencils differ");
            assert!(other.3 == one.3, "interpolation differs");
            assert!(other.4 == one.4 && other.5 == one.5, "pull differs");
        }
    }
}

#[test]
fn erase_and_fill_fills_the_hole_it_made() {
    // An open tube has two openings already; erasing around a wall
    // vertex must fill the new hole, not an end.
    let mut c = cylinder_cage(&xy(), 5.0, 20.0, [8, 4], false);
    assert_eq!(boundary_loops(&c).len(), 2);
    let wall = (0..c.positions.len() as u32)
        .find(|v| (c.positions[*v as usize].z - 10.0).abs() < 1e-9)
        .unwrap();
    let faces_before = c.quads.len();
    erase_and_fill(&mut c, &[wall], &[]).unwrap();
    check(&c).unwrap();
    // The ends are still open; the wall is whole again.
    let loops = boundary_loops(&c);
    assert_eq!(loops.len(), 2, "{loops:?}");
    assert!(loops.iter().all(|l| l.len() == 8));
    assert_eq!(c.quads.len(), faces_before);
    // An open-edge vertex is refused.
    let end = boundary_loops(&c)[0][0];
    assert!(erase_and_fill(&mut c, &[end], &[]).is_err());
    // Faces: two of a box's top erased and filled; it stays closed.
    let mut b = box_cage(Point3::ZERO, Vec3::splat(10.0), [2, 2, 2]);
    erase_and_fill(&mut b, &[], &[0, 1]).unwrap();
    assert!(!is_open(&b));
    assert!(validate(&surface_body(&b, 1, tol()).unwrap()).is_empty());
}

#[test]
fn duplicates_keep_their_corners_and_welds_do_not_repeat_them() {
    let mut half = plane_cage(
        &Frame::from_normal(Point3::new(5.0, 0.0, 0.0), Vec3::Z),
        [10.0, 10.0],
        [2, 2],
    );
    // A corner off the mirror plane, and one on it.
    let off = (0..half.positions.len() as u32)
        .find(|v| (half.positions[*v as usize].x - 10.0).abs() < 1e-9)
        .unwrap();
    let on = (0..half.positions.len() as u32)
        .find(|v| half.positions[*v as usize].x.abs() < 1e-9)
        .unwrap();
    half.corners = vec![off, on];
    mirror_duplicate(&mut half, &Frame::from_normal(Point3::ZERO, Vec3::X), 1e-6).unwrap();
    assert_eq!(half.corners.len(), 3, "{:?}", half.corners);
    let xs: Vec<f64> = half
        .corners
        .iter()
        .map(|v| half.positions[*v as usize].x)
        .collect();
    assert!(xs.iter().any(|x| (*x + 10.0).abs() < 1e-9), "{xs:?}");
    let mut quarter = plane_cage(
        &Frame::from_normal(Point3::new(10.0, 10.0, 0.0), Vec3::Z),
        [10.0, 10.0],
        [1, 1],
    );
    quarter.corners = vec![0];
    circular_duplicate(&mut quarter, (Point3::ZERO, Vec3::Z), 4, 1e-6).unwrap();
    assert_eq!(quarter.corners.len(), 4);
    // Copies that overlap are refused, saying how to place the form (in
    // one sentence: the message once had a run of spaces in it).
    let mut across = plane_cage(&xy(), [10.0, 10.0], [2, 2]);
    let e = circular_duplicate(&mut across, (Point3::ZERO, Vec3::Z), 4, 1e-6)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("): place the form in one sector about the axis"),
        "{e}"
    );
}

#[test]
fn picks_by_number_are_checked() {
    let c = box_cage(Point3::ZERO, Vec3::splat(10.0), [1, 1, 1]);
    assert!(check_refs(&c, &[0, 7], &[], &[5]).is_ok());
    let e = check_refs(&c, &[8], &[], &[]).unwrap_err().to_string();
    assert!(e.contains("8 vertices"), "{e}");
    assert!(check_refs(&c, &[], &[], &[6]).is_err());
    let q = c.quads[0];
    assert!(check_refs(&c, &[], &[[q[1], q[0]]], &[]).is_ok());
    assert!(check_refs(&c, &[], &[[q[0], q[2]]], &[]).is_err());
}

#[test]
fn frames_along_a_path_do_not_twist_and_pipes_stay_round() {
    // A half circle over the top in the XZ plane: the tangent passes
    // through vertical, where a frame from the tangent alone flips.
    let pts: Vec<Point3> = (0..=16)
        .map(|i| {
            let a = std::f64::consts::PI * i as f64 / 16.0;
            Point3::new(-20.0 * a.cos(), 0.0, 20.0 * a.sin())
        })
        .collect();
    let frames = transport_frames(&pts, false);
    for w in frames.windows(2) {
        assert!(w[0].x.dot(w[1].x) > 0.95, "{} vs {}", w[0].x, w[1].x);
        assert!(w[1].z.dot(w[1].x).abs() < 1e-12);
    }
    let c = pipe_cage(&pts, false, 2.0, 8);
    check(&c).unwrap();
    let b = surface_body(&c, 1, tol()).unwrap();
    assert!(validate(&b).is_empty(), "{:?}", validate(&b));
    // Lateral area of half a torus: 2π r · π R (the open ends shorten it
    // a little: the surface stops short of the end rings).
    let want = 2.0 * std::f64::consts::PI * 2.0 * std::f64::consts::PI * 20.0;
    let area = props(&b).area;
    assert!((area - want).abs() / want < 0.1, "{area} vs {want}");
    // Round a closed loop the frames close up.
    let ring: Vec<Point3> = (0..24)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / 24.0;
            Point3::new(20.0 * a.cos(), 20.0 * a.sin(), 3.0 * (2.0 * a).sin())
        })
        .collect();
    let f = transport_frames(&ring, true);
    assert!(f[23].x.dot(f[0].x) > 0.9);
    let c = pipe_cage(&ring, true, 2.0, 8);
    assert!(!is_open(&c));
    assert!(validate(&surface_body(&c, 1, tol()).unwrap()).is_empty());
}

#[test]
fn a_sweep_turns_with_its_path() {
    // A short line profile across the start of a quarter circle path:
    // at the end it lies across the path's end.
    let path: Vec<Point3> = (0..=8)
        .map(|i| {
            let a = std::f64::consts::FRAC_PI_2 * i as f64 / 8.0;
            Point3::new(20.0 * a.sin(), 20.0 - 20.0 * a.cos(), 0.0)
        })
        .collect();
    // The path starts along +x at the origin; the profile runs along z.
    let profile = vec![Point3::new(0.0, 0.0, -2.0), Point3::new(0.0, 0.0, 2.0)];
    let c = sweep_cage(&profile, false, &path, false);
    check(&c).unwrap();
    // The last row: the profile moved to the path's end, still along z
    // (the path turns about z) and square to the path there.
    let n = c.positions.len();
    let (a, b) = (c.positions[n - 2], c.positions[n - 1]);
    assert!((a - Point3::new(20.0, 20.0, -2.0)).length() < 1e-6, "{a}");
    assert!((b - Point3::new(20.0, 20.0, 2.0)).length() < 1e-6, "{b}");
    // An offset profile keeps its offset to the path: inside the turn it
    // ends inside it.
    let profile = vec![Point3::new(0.0, 1.0, -2.0), Point3::new(0.0, 1.0, 2.0)];
    let c = sweep_cage(&profile, false, &path, false);
    let end = c.positions[c.positions.len() - 1];
    assert!(
        (end - Point3::new(19.0, 20.0, 2.0)).length() < 1e-2,
        "{end}"
    );
}

#[test]
fn interpolation_both_ways_welds_to_the_second_and_thin_thickens_are_refused() {
    let mut c = box_cage(Point3::ZERO, Vec3::splat(10.0), [2, 2, 2]);
    let top: Vec<u32> = (0..c.positions.len() as u32)
        .filter(|v| c.positions[*v as usize].z > 4.9)
        .collect();
    let want: Vec<Point3> = top
        .iter()
        .map(|v| c.positions[*v as usize] + Vec3::Z * 2.0)
        .collect();
    interpolate_to(&mut c, &top, &want).unwrap();
    let lim = limit_points(&c).unwrap();
    for (v, w) in top.iter().zip(&want) {
        assert!(lim[*v as usize].distance(*w) < 1e-6);
    }
    // Control points onto the surface.
    let mut c = box_cage(Point3::ZERO, Vec3::splat(10.0), [2, 2, 2]);
    let lim = limit_points(&c).unwrap();
    points_to_surface(&mut c, &[]).unwrap();
    assert_eq!(c.positions, lim);
    // Weld the first onto the second: the second stays where it is.
    let mut p = plane_cage(&xy(), [10.0, 10.0], [2, 2]);
    let n = p.positions.len();
    let (a, b) = (0u32, 1u32);
    let at_b = p.positions[b as usize];
    // Two opposite corners of the first row's quad pulled apart: welding
    // them collapses that quad, the rest stays.
    weld_to(&mut p, &[[a, b]], true).unwrap();
    assert_eq!(p.positions.len(), n - 1);
    assert!(p.positions.contains(&at_b));
    let mut s = plane_cage(&xy(), [10.0, 10.0], [2, 2]);
    assert!(thicken(&mut s, 0.0).is_err());
}

#[test]
fn a_profile_ending_on_the_axis_revolves_into_poles() {
    // A half circle from the south to the north pole about z.
    let half: Vec<Point3> = (0..=8)
        .map(|i| {
            let a = std::f64::consts::PI * i as f64 / 8.0;
            Point3::new(10.0 * a.sin(), 0.0, -10.0 * a.cos())
        })
        .collect();
    for (axis, faces) in [(Vec3::Z, 8), (-Vec3::Z, 7)] {
        let c = revolve_cage(
            &half,
            false,
            Point3::ZERO,
            axis,
            std::f64::consts::TAU,
            faces,
            1e-6,
        )
        .unwrap();
        assert!(!is_open(&c));
        let b = surface_body(&c, 1, tol()).unwrap();
        assert!(
            !b.is_sheet() && validate(&b).is_empty(),
            "{:?}",
            validate(&b)
        );
        // Outward whichever way the axis runs; a cage on the sphere makes
        // a ball a little smaller than it.
        let v = props(&b).volume;
        let want = 4.0 / 3.0 * std::f64::consts::PI * 1000.0;
        assert!(v > 0.7 * want && v < want, "{v} vs {want}");
    }
    // Touching the axis between the ends, or a partial turn onto it.
    let mut kink = half.clone();
    kink[4] = Point3::new(0.0, 0.0, 0.0);
    assert!(revolve_cage(&kink, false, Point3::ZERO, Vec3::Z, 6.0, 8, 1e-6).is_err());
    assert!(revolve_cage(&half, false, Point3::ZERO, Vec3::Z, 3.0, 8, 1e-6).is_err());
    // Off the axis: an open surface as before.
    let off: Vec<Point3> = half.iter().map(|p| *p + Vec3::X * 5.0).collect();
    let c = revolve_cage(
        &off,
        false,
        Point3::ZERO,
        Vec3::Z,
        std::f64::consts::TAU,
        8,
        1e-6,
    )
    .unwrap();
    assert_eq!(boundary_loops(&c).len(), 2);
}

#[test]
fn control_nets_are_the_weighted_control_points() {
    let mut creased = box_cage(Point3::ZERO, Vec3::new(10.0, 8.0, 6.0), [2, 2, 2]);
    let e = [creased.quads[0][0], creased.quads[0][1]];
    set_creases(&mut creased, &[e], true).unwrap();
    creased.corners.push(creased.quads[3][2]);
    for c in [
        creased,
        sphere_cage(&xy(), 10.0, [8, 6]).unwrap(),
        plane_cage(&xy(), [10.0, 6.0], [3, 2]),
        cylinder_cage(&xy(), 5.0, 20.0, [8, 3], true),
    ] {
        let topo = c.topology_open().unwrap();
        let direct = crate::acc::control_nets(&c, &topo);
        let weighted = crate::acc::control_points(&c, &crate::acc::patch_weights(&c, &topo));
        for (a, b) in direct.iter().zip(&weighted) {
            for i in 0..16 {
                assert!(a[i].distance(b[i]) < 1e-12, "{} vs {}", a[i], b[i]);
            }
        }
    }
}

#[test]
fn a_vertex_lookup_finds_the_lowest_numbered_match() {
    let pts = vec![
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(0.0, 0.0, 1e-9),
    ];
    let l = VertexLookup::new(&pts, 1e-6);
    assert_eq!(l.find(Point3::new(0.0, 0.0, 5e-10)), Some(1));
    assert_eq!(l.find(Point3::new(1.0, 0.0, 0.0)), Some(0));
    assert_eq!(l.find(Point3::new(0.5, 0.0, 0.0)), None);
}

/// Timings on a realistic cage (a 29 × 29 × 29 box: 5046 faces), best of
/// five on one thread and on four:
/// `cargo test -p cad-subd form_timings -- --ignored --nocapture`.
#[test]
#[ignore]
fn form_timings() {
    use std::time::Instant;
    let pools: Vec<(usize, rayon::ThreadPool)> = [1, 4]
        .into_iter()
        .map(|n| {
            (
                n,
                rayon::ThreadPoolBuilder::new()
                    .num_threads(n)
                    .build()
                    .unwrap(),
            )
        })
        .collect();
    let time = |what: &str, f: &mut (dyn FnMut() + Send)| {
        let mut out = format!("{what}:");
        for (n, pool) in &pools {
            let mut best = f64::MAX;
            for _ in 0..5 {
                let t = Instant::now();
                pool.install(&mut *f);
                best = best.min(t.elapsed().as_secs_f64() * 1e3);
            }
            out.push_str(&format!(
                " {best:.1} ms ({n} thread{})",
                if *n == 1 { "" } else { "s" }
            ));
        }
        eprintln!("{out}");
    };
    let c = box_cage(Point3::ZERO, Vec3::splat(100.0), [29, 29, 29]);
    eprintln!(
        "cage: {} faces, {} vertices",
        c.quads.len(),
        c.positions.len()
    );
    time("check", &mut || check(&c).unwrap());
    time("limit_points", &mut || {
        limit_points(&c).unwrap();
    });
    time("  topology", &mut || {
        c.topology_open().unwrap();
    });
    let topo = c.topology_open().unwrap();
    time("  patch_weights", &mut || {
        crate::acc::patch_weights(&c, &topo);
    });
    let w = crate::acc::patch_weights(&c, &topo);
    time("  control_points", &mut || {
        crate::acc::control_points(&c, &w);
    });
    let nets: Vec<Vec<Point3>> = crate::acc::control_points(&c, &w)
        .into_iter()
        .map(|b| b.to_vec())
        .collect();
    time("  control_nets (what surface_body uses)", &mut || {
        crate::acc::control_nets(&c, &topo);
    });
    time("  nets_to_faces", &mut || {
        crate::brep::nets_to_faces(&c.quads, &nets, 4, 1, tol(), true).unwrap();
    });
    time("surface_body (regeneration core)", &mut || {
        surface_body(&c, 1, tol()).unwrap();
    });
    time("mirror_pairs", &mut || {
        mirror_pairs(&c, &Frame::from_normal(Point3::ZERO, Vec3::X), 1e-6);
    });
    time("subdivide (simple, all faces)", &mut || {
        let mut s = c.clone();
        subdivide(&mut s, &[]).unwrap()
    });
    for levels in [1, 2, 3] {
        time(&format!("subdivide exact, level {levels}"), &mut || {
            let r = crate::refine::catmull_clark_levels(&c, levels).unwrap();
            assert_eq!(r.quads.len(), c.quads.len() * 4usize.pow(levels as u32));
        });
    }
    // What the 100 000-face limit of a form body guards: the B-rep of the
    // level-2 cage, once (level 3 would be four times as big).
    let l2 = crate::refine::catmull_clark_levels(&c, 2).unwrap();
    for (n, pool) in &pools {
        let t = Instant::now();
        let b = pool.install(|| surface_body(&l2, 1, tol()).unwrap());
        eprintln!(
            "surface_body of the level-2 cage ({} faces, {} B-rep edges): {:.0} ms ({n} thread{})",
            l2.quads.len(),
            b.edges.len(),
            t.elapsed().as_secs_f64() * 1e3,
            if *n == 1 { "" } else { "s" }
        );
    }
    let top: Vec<u32> = (0..c.positions.len() as u32)
        .filter(|v| c.positions[*v as usize].z > 49.0)
        .collect();
    time("interpolate (top vertices)", &mut || {
        let mut s = c.clone();
        interpolate(&mut s, &top).unwrap()
    });
    let [a, b] = [c.quads[0][0], c.quads[0][1]];
    time("insert_edge_loop", &mut || {
        let mut s = c.clone();
        insert_edge_loop(&mut s, a, b, 0.5).unwrap()
    });
    let v = (0..c.positions.len() as u32)
        .find(|v| {
            let p = c.positions[*v as usize];
            p.z > 49.0 && p.x.abs() < 2.0 && p.y.abs() < 2.0
        })
        .unwrap();
    time("erase_and_fill", &mut || {
        let mut s = c.clone();
        erase_and_fill(&mut s, &[v], &[]).unwrap()
    });
}

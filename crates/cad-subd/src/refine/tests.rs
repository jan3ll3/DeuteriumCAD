//! Exact subdivision against its implementation before the speed-up (kept
//! here as the reference): the same cages bit for bit, the same for any
//! number of threads, and the timings of both.

use super::*;
use crate::form::{box_cage, plane_cage, set_creases, sphere_cage};
use cad_math::{Frame, Vec3};

/// The edge table as it was: every quad side sorted in parallel.
fn edges_before(c: &Cage) -> SubdResult<(Vec<Edge>, Vec<[u32; 4]>)> {
    let nv = c.positions.len() as u32;
    let mut keys: Vec<(u32, u32, u32, u8)> = Vec::with_capacity(c.quads.len() * 4);
    for (q, quad) in c.quads.iter().enumerate() {
        for k in 0..4 {
            let (a, b) = (quad[k], quad[(k + 1) % 4]);
            if a >= nv || b >= nv || a == b {
                return Err(SubdError::Topology(format!("quad {q} is invalid")));
            }
            keys.push((a.min(b), a.max(b), q as u32, k as u8));
        }
    }
    // Unique tuples (a quad uses an edge once): the sort is deterministic.
    keys.par_sort_unstable();
    let mut out: Vec<Edge> = Vec::with_capacity(keys.len() / 2 + 1);
    let mut of_quad = vec![[NONE; 4]; c.quads.len()];
    let mut i = 0;
    while i < keys.len() {
        let (a, b, q, k) = keys[i];
        let mut e = Edge {
            v: [a, b],
            quads: [q, NONE],
            crease: false,
            sharp: false,
        };
        of_quad[q as usize][k as usize] = out.len() as u32;
        let mut j = i + 1;
        while j < keys.len() && keys[j].0 == a && keys[j].1 == b {
            if j - i >= 2 {
                return Err(SubdError::Topology(format!(
                    "edge {a}-{b} has more than two quads"
                )));
            }
            e.quads[1] = keys[j].2;
            of_quad[keys[j].2 as usize][keys[j].3 as usize] = out.len() as u32;
            j += 1;
        }
        e.sharp = e.quads[1] == NONE;
        out.push(e);
        i = j;
    }
    for &[a, b] in &c.creases {
        let key = [a.min(b), a.max(b)];
        match out.binary_search_by(|e| e.v.cmp(&key)) {
            Ok(i) => {
                out[i].crease = true;
                out[i].sharp = true;
            }
            Err(_) => {
                return Err(SubdError::Topology(format!(
                    "crease {a}-{b} is not an edge of the cage"
                )));
            }
        }
    }
    Ok((out, of_quad))
}

/// One exact step as it was (a `Vec` of sharp neighbours per vertex, the
/// output assembled by `extend` and `flat_map_iter`).
fn catmull_clark_before(c: &Cage) -> SubdResult<Cage> {
    let nv = c.positions.len();
    let nq = c.quads.len();
    let (edges, of_quad) = edges_before(c)?;
    let ne = edges.len();
    let p = &c.positions;
    let faces: Vec<Point3> = c
        .quads
        .par_iter()
        .map(|q| (p[q[0] as usize] + p[q[1] as usize] + p[q[2] as usize] + p[q[3] as usize]) * 0.25)
        .collect();
    let edge_pts: Vec<Point3> = edges
        .par_iter()
        .map(|e| {
            let (a, b) = (p[e.v[0] as usize], p[e.v[1] as usize]);
            if e.sharp {
                (a + b) * 0.5
            } else {
                (a + b + faces[e.quads[0] as usize] + faces[e.quads[1] as usize]) * 0.25
            }
        })
        .collect();
    // Per vertex: its quads and its edges, in index order.
    let vq = Lists::build(
        nv,
        c.quads
            .iter()
            .enumerate()
            .flat_map(|(q, quad)| quad.iter().map(move |v| (*v, q as u32))),
    );
    let ve = Lists::build(
        nv,
        edges
            .iter()
            .enumerate()
            .flat_map(|(i, e)| [(e.v[0], i as u32), (e.v[1], i as u32)]),
    );
    let mut corner = vec![false; nv];
    for &v in &c.corners {
        if let Some(x) = corner.get_mut(v as usize) {
            *x = true;
        }
    }
    let verts: Vec<Point3> = (0..nv)
        .into_par_iter()
        .map(|v| {
            let pv = p[v];
            let es = ve.of(v);
            if es.is_empty() {
                // Not used by any quad (check refuses these).
                return pv;
            }
            let sharp: Vec<u32> = es
                .iter()
                .filter(|e| edges[**e as usize].sharp)
                .map(|e| {
                    let e = &edges[*e as usize];
                    if e.v[0] as usize == v { e.v[1] } else { e.v[0] }
                })
                .collect();
            let open = es.iter().any(|e| edges[*e as usize].quads[1] == NONE);
            let single = vq.of(v).len() == 1;
            if corner[v] || sharp.len() >= 3 || (open && single) {
                return pv;
            }
            if let [u, w] = sharp.as_slice() {
                return (p[*u as usize] + pv * 6.0 + p[*w as usize]) / 8.0;
            }
            let n = es.len() as f64;
            let f = vq
                .of(v)
                .iter()
                .fold(Point3::ZERO, |s, q| s + faces[*q as usize])
                / vq.of(v).len() as f64;
            let r = es.iter().fold(Point3::ZERO, |s, e| {
                let e = &edges[*e as usize];
                s + (p[e.v[0] as usize] + p[e.v[1] as usize]) * 0.5
            }) / n;
            (f + r * 2.0 + pv * (n - 3.0)) / n
        })
        .collect();
    let mut positions = verts;
    positions.extend(edge_pts);
    positions.extend(faces);
    let (e0, f0) = (nv as u32, (nv + ne) as u32);
    let quads: Vec<[u32; 4]> = c
        .quads
        .par_iter()
        .enumerate()
        .flat_map_iter(|(q, quad)| {
            let ek = of_quad[q];
            (0..4).map(move |k| [quad[k], e0 + ek[k], f0 + q as u32, e0 + ek[(k + 3) % 4]])
        })
        .collect();
    let creases: Vec<[u32; 2]> = edges
        .iter()
        .enumerate()
        .filter(|(_, e)| e.crease)
        .flat_map(|(i, e)| [[e.v[0], e0 + i as u32], [e0 + i as u32, e.v[1]]])
        .collect();
    debug_assert_eq!(quads.len(), nq * 4);
    Ok(Cage {
        positions,
        quads,
        creases,
        corners: c.corners.clone(),
    })
}

fn cages() -> Vec<Cage> {
    let xy = Frame::from_normal(Point3::ZERO, Vec3::Z);
    let mut creased = box_cage(Point3::ZERO, Vec3::new(10.0, 8.0, 6.0), [3, 2, 2]);
    let e: Vec<[u32; 2]> = (0..3)
        .map(|k| [creased.quads[k][0], creased.quads[k][1]])
        .collect();
    set_creases(&mut creased, &e, true).unwrap();
    creased.corners.push(creased.quads[5][2]);
    vec![
        box_cage(Point3::ZERO, Vec3::splat(100.0), [29, 29, 29]),
        sphere_cage(&xy, 10.0, [16, 12]).unwrap(),
        plane_cage(&xy, [10.0, 6.0], [7, 5]),
        creased,
    ]
}

#[test]
fn the_faster_step_gives_the_same_cage_bit_for_bit() {
    for c in cages() {
        let mut a = c.clone();
        let mut b = c.clone();
        for _ in 0..2 {
            a = catmull_clark(&a).unwrap();
            b = catmull_clark_before(&b).unwrap();
            assert_eq!(a, b);
        }
    }
}

#[test]
fn exact_subdivision_is_the_same_for_1_4_and_7_threads() {
    // Big enough that the parallel loops split (past MIN_LEN).
    let c = box_cage(Point3::ZERO, Vec3::splat(100.0), [29, 29, 29]);
    let run = |threads: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| catmull_clark_levels(&c, 2).unwrap())
    };
    let one = run(1);
    assert_eq!(one.quads.len(), c.quads.len() * 16);
    assert_eq!(one, run(4));
    assert_eq!(one, run(7));
}

/// Exact subdivision of the 5046-face box cage at levels 1, 2 and 3, before
/// and after the speed-up, on 1, 4 and 8 threads (best of five):
/// `cargo test -p cad-subd subdivision_timings -- --ignored --nocapture`.
#[test]
#[ignore]
fn subdivision_timings() {
    use std::time::Instant;
    let c = box_cage(Point3::ZERO, Vec3::splat(100.0), [29, 29, 29]);
    eprintln!("cage: {} faces", c.quads.len());
    for threads in [1, 4, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        for levels in [1, 2, 3] {
            let best = |f: &(dyn Fn() -> Cage + Sync)| {
                let mut b = f64::MAX;
                for _ in 0..5 {
                    let t = Instant::now();
                    let r = pool.install(f);
                    b = b.min(t.elapsed().as_secs_f64() * 1e3);
                    assert_eq!(r.quads.len(), c.quads.len() * 4usize.pow(levels as u32));
                }
                b
            };
            let before = best(&|| {
                let mut out = c.clone();
                for _ in 0..levels {
                    out = catmull_clark_before(&out).unwrap();
                }
                out
            });
            let after = best(&|| catmull_clark_levels(&c, levels).unwrap());
            eprintln!("| {levels} | {threads} | {before:.1} | {after:.1} |");
        }
    }
}

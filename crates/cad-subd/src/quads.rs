//! Quad cages from triangle meshes.
//!
//! Neighbouring triangles are paired into quads where the quad comes out
//! well shaped (greedily, best pairs first); then one Catmull-Clark split
//! (a vertex at every face centre and edge middle, each n-sided face into n
//! quads) makes every face a quad. The split doubles the resolution and
//! leaves extraordinary vertices only where the triangles could not pair.

use crate::{Cage, SubdError, SubdResult};
use cad_math::Point3;
use std::collections::HashMap;

/// A quad cage over a closed, consistently oriented triangle mesh.
pub fn cage_from_triangles(positions: &[Point3], tris: &[[u32; 3]]) -> SubdResult<Cage> {
    let mut by_edge: HashMap<(u32, u32), usize> = HashMap::with_capacity(tris.len() * 3);
    for (t, tri) in tris.iter().enumerate() {
        for k in 0..3 {
            if by_edge.insert((tri[k], tri[(k + 1) % 3]), t).is_some() {
                return Err(SubdError::Topology(
                    "two triangles run an edge the same way".into(),
                ));
            }
        }
    }
    // Candidate pairs across each interior edge, scored by how far the
    // quad's corners are from right angles.
    let mut pairs: Vec<(f64, usize, usize, [u32; 4])> = Vec::new();
    for (t, tri) in tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            let Some(&u) = by_edge.get(&(b, a)) else {
                return Err(SubdError::Topology("the mesh is not closed".into()));
            };
            if u <= t {
                continue;
            }
            let c = tri[(k + 2) % 3];
            let d = tris[u]
                .iter()
                .copied()
                .find(|&x| x != a && x != b)
                .unwrap_or(a);
            // Quad a, d, b, c (counter-clockwise: t is a b c).
            let quad = [a, d, b, c];
            let p = quad.map(|i| positions[i as usize]);
            let mut score = 0.0f64;
            let mut ok = true;
            for i in 0..4 {
                let e1 = (p[(i + 1) % 4] - p[i]).normalize_or_zero();
                let e0 = (p[(i + 3) % 4] - p[i]).normalize_or_zero();
                let cos = e0.dot(e1);
                score = score.max(cos.abs());
                // Convex in the quad's own plane.
                let n0 = (p[(i + 1) % 4] - p[i]).cross(p[(i + 3) % 4] - p[i]);
                let nq = (p[2] - p[0]).cross(p[3] - p[1]);
                if n0.dot(nq) <= 0.0 {
                    ok = false;
                }
            }
            if ok && score < 0.75 {
                pairs.push((score, t, u, quad));
            }
        }
    }
    pairs.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
    let mut used = vec![false; tris.len()];
    let mut faces: Vec<Vec<u32>> = Vec::new();
    for (_, t, u, quad) in pairs {
        if used[t] || used[u] {
            continue;
        }
        used[t] = true;
        used[u] = true;
        faces.push(quad.to_vec());
    }
    for (t, tri) in tris.iter().enumerate() {
        if !used[t] {
            faces.push(tri.to_vec());
        }
    }
    Ok(split(positions, &faces))
}

/// One Catmull-Clark split of polygons into quads (positions: centroids and
/// midpoints, no smoothing).
pub fn split(positions: &[Point3], faces: &[Vec<u32>]) -> Cage {
    let mut pos: Vec<Point3> = positions.to_vec();
    let mut edge_mid: HashMap<(u32, u32), u32> = HashMap::new();
    let mut quads = Vec::with_capacity(faces.len() * 4);
    for f in faces {
        let n = f.len();
        let c = f.iter().map(|&i| positions[i as usize]).sum::<Point3>() / n as f64;
        pos.push(c);
        let fc = (pos.len() - 1) as u32;
        let mut mid = |a: u32, b: u32, pos: &mut Vec<Point3>| -> u32 {
            *edge_mid.entry((a.min(b), a.max(b))).or_insert_with(|| {
                pos.push((positions[a as usize] + positions[b as usize]) * 0.5);
                (pos.len() - 1) as u32
            })
        };
        for k in 0..n {
            let (prev, v, next) = (f[(k + n - 1) % n], f[k], f[(k + 1) % n]);
            let m_next = mid(v, next, &mut pos);
            let m_prev = mid(prev, v, &mut pos);
            quads.push([v, m_next, fc, m_prev]);
        }
    }
    Cage {
        positions: pos,
        quads,
        creases: Vec::new(),
        corners: vec![],
    }
}

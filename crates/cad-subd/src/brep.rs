//! Cage surfaces as B-rep bodies: a bicubic Bézier face per quad.

use crate::acc::{control_points, patch_weights};
use crate::{Cage, SubdError, SubdResult};
use cad_brep::{Body, EdgeId, TopoName, VertexId};
use cad_geom::curve2::Line2;
use cad_geom::nurbs::{Nurbs, NurbsSurface};
use cad_geom::{Curve2, Curve3, Surface};
use cad_math::{DVec4, Interval, Point3, Tolerance, Vec2};
use rayon::prelude::*;
use std::collections::HashMap;

const UV: [(f64, f64); 4] = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];

/// Control points along edge `k` of an `m × m` net (from corner `k` to
/// `k + 1`).
fn edge_points(b: &[Point3], m: usize, k: usize) -> Vec<Point3> {
    let at = |i: usize, j: usize| b[i * m + j];
    (0..m)
        .map(|s| match k {
            0 => at(s, 0),
            1 => at(m - 1, s),
            2 => at(m - 1 - s, m - 1),
            _ => at(0, m - 1 - s),
        })
        .collect()
}

/// The surface of `cage` (its bicubic patches) as a closed body.
pub fn to_body(cage: &Cage, feature: u32, tol: Tolerance) -> SubdResult<Body> {
    let topo = cage.topology()?;
    let nets: Vec<Vec<Point3>> = control_points(cage, &patch_weights(cage, &topo))
        .into_iter()
        .map(|b| b.to_vec())
        .collect();
    nets_to_body(cage, &nets, 4, feature, tol)
}

/// A closed body with a bicubic B-spline face per cage quad, from `m × m`
/// nets that share their boundary control points.
pub fn nets_to_body(
    cage: &Cage,
    nets: &[Vec<Point3>],
    m: usize,
    feature: u32,
    tol: Tolerance,
) -> SubdResult<Body> {
    nets_to_faces(&cage.quads, nets, m, feature, tol, true)
}

/// A body with a bicubic B-spline face per quad of `quads` (the first
/// `quads.len()` nets), its shell closed or open.
///
/// The surfaces and the edge curves are built in parallel (each from its
/// own net), then put together in quad order, so the body is the same for
/// any number of threads.
pub fn nets_to_faces(
    quads: &[[u32; 4]],
    nets: &[Vec<Point3>],
    m: usize,
    feature: u32,
    tol: Tolerance,
    closed: bool,
) -> SubdResult<Body> {
    let patches = nets;
    let knots = crate::patches::knots(m);
    let mut body = Body {
        tol,
        ..Default::default()
    };
    // Vertices at the corners' limit positions (corner points of patches).
    let mut vids: HashMap<u32, VertexId> = HashMap::with_capacity(quads.len());
    for (q, quad) in quads.iter().enumerate() {
        for k in 0..4 {
            let v = quad[k];
            if let std::collections::hash_map::Entry::Vacant(e) = vids.entry(v) {
                let (i, j) = [(0, 0), (m - 1, 0), (m - 1, m - 1), (0, m - 1)][k];
                e.insert(body.add_vertex(
                    patches[q][i * m + j],
                    TopoName::new(feature, 1_000_000 + v as u64),
                ));
            }
        }
    }
    // The edges in the order they are first met, with the quad and side
    // whose control points give their curve.
    let mut first: HashMap<(u32, u32), usize> = HashMap::with_capacity(quads.len() * 2);
    let mut edge_order: Vec<(usize, usize)> = Vec::with_capacity(quads.len() * 2);
    for (q, quad) in quads.iter().enumerate() {
        for k in 0..4 {
            let (a, c) = (quad[k], quad[(k + 1) % 4]);
            if let std::collections::hash_map::Entry::Vacant(e) = first.entry((a.min(c), a.max(c)))
            {
                e.insert(edge_order.len());
                edge_order.push((q, k));
            }
        }
    }
    let surfaces: Vec<NurbsSurface> = (0..quads.len())
        .into_par_iter()
        .map(|q| {
            let ctrl: Vec<DVec4> = patches[q]
                .iter()
                .map(|p| DVec4::new(p.x, p.y, p.z, 1.0))
                .collect();
            NurbsSurface::new(3, 3, knots.clone(), knots.clone(), m, m, ctrl)
                .map_err(|e| SubdError::Fit(e.to_string()))
        })
        .collect::<SubdResult<_>>()?;
    let curves: Vec<Nurbs> = edge_order
        .par_iter()
        .map(|&(q, k)| {
            Nurbs::from_points(3, knots.clone(), &edge_points(&patches[q], m, k))
                .map_err(|e| SubdError::Fit(e.to_string()))
        })
        .collect::<SubdResult<_>>()?;
    let mut curves: Vec<Option<Nurbs>> = curves.into_iter().map(Some).collect();
    let mut edges: Vec<Option<EdgeId>> = vec![None; edge_order.len()];
    let mut faces = Vec::with_capacity(quads.len());
    for ((q, quad), surf) in quads.iter().enumerate().zip(surfaces) {
        let fid = body.add_face(
            Surface::BSpline(surf),
            true,
            TopoName::new(feature, q as u64),
        );
        let lid = body.add_loop(fid, true);
        for k in 0..4 {
            let (a, c) = (quad[k], quad[(k + 1) % 4]);
            let slot = first[&(a.min(c), a.max(c))];
            let (eid, forward) = match edges[slot] {
                Some(e) => (e, false),
                None => {
                    let curve = curves[slot].take().expect("each edge is made once");
                    let name = TopoName::derived(
                        feature,
                        "edge",
                        &[body.vertices[vids[&a]].name, body.vertices[vids[&c]].name],
                    );
                    let e = body.add_edge(
                        Curve3::BSpline(curve),
                        Interval::raw(0.0, 1.0),
                        vids[&a],
                        vids[&c],
                        name,
                    );
                    edges[slot] = Some(e);
                    (e, true)
                }
            };
            // The pcurve runs with the edge's parameter: from the face's
            // corner at the edge's start.
            let (s, t) = if forward {
                (UV[k], UV[(k + 1) % 4])
            } else {
                (UV[(k + 1) % 4], UV[k])
            };
            let origin = Vec2::new(s.0, s.1);
            let pc = Curve2::Line(Line2 {
                origin,
                dir: Vec2::new(t.0 - s.0, t.1 - s.1),
            });
            body.add_coedge(lid, eid, forward, pc);
        }
        faces.push(fid);
    }
    body.add_shell(faces, closed);
    Ok(body)
}

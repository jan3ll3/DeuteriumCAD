//! Groups of edges and faces for selection: the tangent chain of an edge
//! (Tangent Chain, on by default in Fillet and Chamfer), the loop
//! an edge belongs to on a face, and the faces that meet a face smoothly.
//! The commands `select.chain`, `select.loop` and `select.tangent_faces`
//! and the Tangent Chain option of a fillet read these.
//!
//! Every result is in a deterministic order (the order the search reaches
//! the entities from the seeds), so the same body and seeds always give
//! the same list.

use crate::topo::{Body, EdgeId, FaceId, VertexId};
use cad_math::Vec3;
use std::collections::{HashSet, VecDeque};

/// Two directions within this cosine of each other count as tangent: about
/// 1.5 degrees, enough for tessellated and fitted curves to chain while a
/// real corner (a chamfer of a few degrees, say) does not.
pub const TANGENT_COS: f64 = 0.99966;

/// The unit direction in which `e` leaves its vertex `v` (into the edge).
/// `None` for a degenerate edge or one that does not touch `v`.
fn leaving(body: &Body, e: EdgeId, v: VertexId) -> Option<Vec3> {
    let edge = body.edges.get(e)?;
    if edge.degenerate {
        return None;
    }
    let d = if edge.start == v {
        edge.curve.tangent(edge.interval.t0)
    } else if edge.end == v {
        -edge.curve.tangent(edge.interval.t1)
    } else {
        return None;
    };
    d.try_normalize()
}

/// Does `g` continue `e` smoothly through their common vertex `v`?
fn continues(body: &Body, e: EdgeId, g: EdgeId, v: VertexId) -> bool {
    match (leaving(body, e, v), leaving(body, g, v)) {
        // The chain passes through `v`: one edge leaves it the way the
        // other arrives.
        (Some(a), Some(b)) => a.dot(b) < -TANGENT_COS,
        _ => false,
    }
}

/// The tangent chain of `seeds`: every edge reached from them through
/// vertices where an edge continues the one before it smoothly (a line, the
/// arc of a round, the line after it). The seeds come first, then the
/// chained edges in the order they are reached; degenerate and unknown
/// edges are left out.
pub fn tangent_chain(body: &Body, seeds: &[EdgeId]) -> Vec<EdgeId> {
    let mut seen: HashSet<EdgeId> = HashSet::new();
    let mut out = Vec::new();
    let mut queue: VecDeque<EdgeId> = VecDeque::new();
    for &e in seeds {
        if body.edges.get(e).is_some_and(|x| !x.degenerate) && seen.insert(e) {
            out.push(e);
            queue.push_back(e);
        }
    }
    while let Some(e) = queue.pop_front() {
        let edge = &body.edges[e];
        for v in [edge.start, edge.end] {
            let Some(vertex) = body.vertices.get(v) else {
                continue;
            };
            for &g in &vertex.edges {
                if g == e || seen.contains(&g) {
                    continue;
                }
                if continues(body, e, g, v) {
                    seen.insert(g);
                    out.push(g);
                    queue.push_back(g);
                }
            }
        }
    }
    out
}

/// The edges of the loop of `face` that runs along `edge`, in loop order
/// starting with `edge`; `face` `None` takes the first face the edge
/// bounds. `None` when the edge is not on that face.
pub fn edge_loop(body: &Body, edge: EdgeId, face: Option<FaceId>) -> Option<Vec<EdgeId>> {
    let e = body.edges.get(edge)?;
    let coedge = e
        .coedges
        .iter()
        .copied()
        .find(|&c| face.is_none_or(|f| body.coedge_face(c) == f))?;
    let lp = &body.loops[body.coedges[coedge].owner];
    let at = lp.coedges.iter().position(|&c| c == coedge)?;
    let n = lp.coedges.len();
    let mut out: Vec<EdgeId> = Vec::with_capacity(n);
    for k in 0..n {
        let x = body.coedges[lp.coedges[(at + k) % n]].edge;
        if !body.edges[x].degenerate && !out.contains(&x) {
            out.push(x);
        }
    }
    Some(out)
}

/// The face normal along `edge` on `face`, at the fraction `s` of the edge.
fn normal_along(body: &Body, edge: EdgeId, face: FaceId, s: f64) -> Option<Vec3> {
    let e = body.edges.get(edge)?;
    let c = e
        .coedges
        .iter()
        .copied()
        .find(|&c| body.coedge_face(c) == face)?;
    let t = e.interval.lerp(s);
    let uv = body.coedges[c].pcurve.eval(t);
    body.face_normal_at(face, uv).try_normalize()
}

/// Is `edge` smooth: do the two faces it joins have the same normal along
/// it (checked at a quarter, the middle and three quarters)? A seam (one
/// face on both sides) and an open edge are not.
pub fn is_smooth(body: &Body, edge: EdgeId) -> bool {
    let faces = body.edge_faces(edge);
    let [a, b] = faces.as_slice() else {
        return false;
    };
    if a == b {
        return false;
    }
    [0.25, 0.5, 0.75].iter().all(|&s| {
        match (
            normal_along(body, edge, *a, s),
            normal_along(body, edge, *b, s),
        ) {
            (Some(n), Some(m)) => n.dot(m) > TANGENT_COS,
            _ => false,
        }
    })
}

/// The faces reached from `seeds` across smooth edges ([`is_smooth`]): the
/// round of a fillet and the two faces it blends into, but not a face
/// across a sharp corner. The seeds come first.
pub fn tangent_faces(body: &Body, seeds: &[FaceId]) -> Vec<FaceId> {
    let mut seen: HashSet<FaceId> = HashSet::new();
    let mut out = Vec::new();
    let mut queue: VecDeque<FaceId> = VecDeque::new();
    for &f in seeds {
        if body.faces.get(f).is_some() && seen.insert(f) {
            out.push(f);
            queue.push_back(f);
        }
    }
    while let Some(f) = queue.pop_front() {
        for e in body.face_edges(f) {
            if !is_smooth(body, e) {
                continue;
            }
            for g in body.edge_faces(e) {
                if seen.insert(g) {
                    out.push(g);
                    queue.push_back(g);
                }
            }
        }
    }
    out
}

/// The faces a feature made: those whose persistent name carries its id,
/// in arena order.
pub fn feature_faces(body: &Body, feature: u32) -> Vec<FaceId> {
    body.faces
        .iter()
        .filter(|(_, f)| f.name.feature == feature)
        .map(|(id, _)| id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::{box_body, cylinder_body};
    use cad_math::{Frame, Tolerance};

    fn top_face(b: &Body, z: f64) -> FaceId {
        b.faces
            .iter()
            .find(|(_, f)| f.surface.distance(Vec3::new(0.5, 0.5, z)) < 1e-9)
            .map(|(id, _)| id)
            .unwrap()
    }

    #[test]
    fn a_box_edge_is_its_own_chain_and_its_loop_is_the_face_ring() {
        let b = box_body(
            Vec3::ZERO,
            Vec3::new(2.0, 3.0, 4.0),
            1,
            Tolerance::default(),
        )
        .unwrap();
        let top = top_face(&b, 4.0);
        let e = b.face_edges(top)[0];
        // The edges at a box corner meet square: no chain.
        assert_eq!(tangent_chain(&b, &[e]), vec![e]);
        let ring = edge_loop(&b, e, Some(top)).unwrap();
        assert_eq!(ring.len(), 4);
        assert_eq!(ring[0], e);
        let mut sorted = ring.clone();
        sorted.sort();
        let mut face = b.face_edges(top);
        face.sort();
        assert_eq!(sorted, face);
        // Without a face: the first face the edge bounds.
        assert_eq!(edge_loop(&b, e, None).unwrap().len(), 4);
        // A face the edge is not on.
        let bottom = top_face(&b, 0.0);
        assert!(edge_loop(&b, e, Some(bottom)).is_none());
        // Every box edge is sharp; a box face has no tangent neighbour.
        assert!(b.edges.iter().all(|(id, _)| !is_smooth(&b, id)));
        assert_eq!(tangent_faces(&b, &[top]), vec![top]);
        assert_eq!(feature_faces(&b, 1).len(), 6);
        assert!(feature_faces(&b, 2).is_empty());
    }

    #[test]
    fn a_cylinder_cap_circle_chains_alone_and_its_side_is_not_tangent_to_the_caps() {
        let c = cylinder_body(Frame::IDENTITY, 5.0, 10.0, 3, Tolerance::default()).unwrap();
        let side = c
            .faces
            .iter()
            .find(|(_, f)| matches!(f.surface, cad_geom::Surface::Cylinder(_)))
            .map(|(id, _)| id)
            .unwrap();
        assert_eq!(tangent_faces(&c, &[side]), vec![side]);
        // A cap circle: one closed edge, whose two ends are one vertex; the
        // seam line meets it square.
        let circle = c
            .edges
            .iter()
            .find(|(_, e)| matches!(e.curve, cad_geom::Curve3::Circle(_)))
            .map(|(id, _)| id)
            .unwrap();
        assert_eq!(tangent_chain(&c, &[circle]), vec![circle]);
    }
}

//! Tangent chains: edges that continue one another smoothly, blended as
//! one.

use cad_brep::{Body, EdgeId, FaceId, VertexId};

/// The angle within which two edges meeting at a vertex count as tangent.
const SMOOTH: f64 = 0.5 * std::f64::consts::PI / 180.0;

/// A chain of edges end to end: each `(edge, forward)` is traversed along
/// its parameter when `forward`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chain {
    /// The edges in order.
    pub edges: Vec<(EdgeId, bool)>,
    /// The last edge leads back into the first.
    pub closed: bool,
}

impl Chain {
    /// The vertex at the start (`end == false`) or end of the chain.
    pub fn vertex(&self, body: &Body, end: bool) -> VertexId {
        let (e, forward) = if end {
            *self.edges.last().unwrap()
        } else {
            self.edges[0]
        };
        let edge = &body.edges[e];
        if forward == end { edge.end } else { edge.start }
    }
}

/// The two faces of an edge, or none when it is not between two.
fn faces(body: &Body, e: EdgeId) -> Option<(FaceId, FaceId)> {
    let c = &body.edges[e].coedges;
    (c.len() == 2).then(|| (body.coedge_face(c[0]), body.coedge_face(c[1])))
}

/// The face among `candidates` (the faces of `other`) that continues `f`
/// (a face of `e`) at vertex `v`: `f` itself, or a face tangent to it
/// across another edge at `v`. The normals come from the edges' own
/// pcurves at the vertex (`Body::edge_normal`), never from the surfaces'
/// closest points, which are ambiguous where a wall passes through the
/// vertex twice (the crossing of a figure-8).
fn continues(
    body: &Body,
    f: FaceId,
    e: (EdgeId, f64),
    candidates: (FaceId, FaceId),
    other: (EdgeId, f64),
    v: VertexId,
) -> Option<FaceId> {
    if candidates.0 == f || candidates.1 == f {
        return Some(f);
    }
    let nf = body.edge_normal(e.0, f, e.1)?;
    let vertex_edges = &body.vertices[v].edges;
    for g in [candidates.0, candidates.1] {
        let shared = vertex_edges.iter().any(|&e| {
            faces(body, e).is_some_and(|(a, b)| (a == f && b == g) || (a == g && b == f))
        });
        if shared
            && let Some(ng) = body.edge_normal(other.0, g, other.1)
            && nf.dot(ng) > SMOOTH.cos()
        {
            return Some(g);
        }
    }
    None
}

/// The sign of the turn from the left face to the right one across edge
/// `e` at parameter `t`: negative at a convex edge, positive at a concave
/// one (see `station::sides`), zero where the faces are tangent.
fn turn_at(body: &Body, e: EdgeId, t: f64) -> f64 {
    let edge = &body.edges[e];
    let c = &edge.coedges;
    if c.len() != 2 {
        return 0.0;
    }
    let (f0, f1) = (body.coedge_face(c[0]), body.coedge_face(c[1]));
    let (left, right) = if body.coedges[c[0]].forward {
        (f0, f1)
    } else {
        (f1, f0)
    };
    let d = edge.curve.tangent(t);
    let (Some(nl), Some(nr)) = (body.edge_normal(e, left, t), body.edge_normal(e, right, t)) else {
        return 0.0;
    };
    let turn = nl.cross(d).dot(nr);
    if turn.abs() < body.tol.angular {
        0.0
    } else {
        turn.signum()
    }
}

/// Whether a ring edge (one that starts and ends at the same vertex) is
/// smooth through that vertex: a cap circle is, a lobe of a figure-8 that
/// closes with a corner at the crossing is not.
pub(crate) fn smooth_ring(body: &Body, e: EdgeId) -> bool {
    let edge = &body.edges[e];
    if edge.start != edge.end {
        return false;
    }
    let d0 = edge.curve.tangent(edge.interval.t0);
    let d1 = edge.curve.tangent(edge.interval.t1);
    d0.dot(d1) >= SMOOTH.cos()
}

/// The edge that continues `e` smoothly past its end (`end`) or start:
/// the other edge at the vertex whose tangent agrees within [`SMOOTH`],
/// whose faces continue `e`'s faces and whose material lies on the same
/// side (a chain never runs from a convex edge into a concave one), as
/// `(edge, forward)` in the direction leading away from `e`.
pub(crate) fn continuation(body: &Body, e: EdgeId, end: bool) -> Option<(EdgeId, bool)> {
    let edge = &body.edges[e];
    let v = if end { edge.end } else { edge.start };
    let t = if end {
        edge.interval.t1
    } else {
        edge.interval.t0
    };
    // The tangent leaving `e` at `v`.
    let out = edge.curve.tangent(t) * if end { 1.0 } else { -1.0 };
    let (fa, fb) = faces(body, e)?;
    let side = turn_at(body, e, t);
    let mut found: Option<(EdgeId, bool)> = None;
    for &other in &body.vertices[v].edges {
        if other == e || body.edges[other].degenerate {
            continue;
        }
        let o = &body.edges[other];
        let forward = o.start == v;
        if !forward && o.end != v {
            continue;
        }
        let to = if forward {
            o.interval.t0
        } else {
            o.interval.t1
        };
        let dir = o.curve.tangent(to) * if forward { 1.0 } else { -1.0 };
        if dir.dot(out) < SMOOTH.cos() {
            continue;
        }
        let Some(of) = faces(body, other) else {
            continue;
        };
        if side * turn_at(body, other, to) <= 0.0 {
            // The material side changes at the vertex (or a face is
            // tangent to the other there): no blend runs through it.
            continue;
        }
        let ca = continues(body, fa, (e, t), of, (other, to), v);
        let cb = continues(body, fb, (e, t), of, (other, to), v);
        match (ca, cb) {
            (Some(x), Some(y)) if x != y => {}
            _ => continue,
        }
        if found.is_some() {
            // Ambiguous: two smooth continuations. Stop the chain.
            return None;
        }
        found = Some((other, forward));
    }
    found
}

/// Groups `edges` into chains. With `tangent` on, every chain is extended
/// over the smooth continuations of its edges (edges not picked
/// included); otherwise every edge is a chain of its own. Chains come in
/// the order of their first picked edge.
pub(crate) fn chains(body: &Body, edges: &[EdgeId], tangent: bool) -> Vec<Chain> {
    let mut out = Vec::new();
    let mut used: Vec<EdgeId> = Vec::new();
    for &e in edges {
        if used.contains(&e) {
            continue;
        }
        // A ring is a closed chain of one edge only when it is smooth
        // through its vertex; a ring with a corner there is an open chain
        // whose two ends meet (a mitre).
        let ring = |e: EdgeId| smooth_ring(body, e);
        if !tangent {
            used.push(e);
            out.push(Chain {
                edges: vec![(e, true)],
                closed: ring(e),
            });
            continue;
        }
        // Walk back to the start.
        let mut first = (e, true);
        let mut closed = false;
        let mut guard = 0;
        loop {
            let (ce, cf) = first;
            let Some((prev, pf)) = continuation(body, ce, !cf) else {
                break;
            };
            // `pf` leads away from `ce`; in the chain `prev` is traversed
            // the other way.
            let prev = (prev, !pf);
            if prev.0 == e {
                closed = true;
                break;
            }
            first = prev;
            guard += 1;
            if guard > body.edges.len() {
                break;
            }
        }
        let mut chain = vec![first];
        let mut cur = first;
        while let Some(next) = continuation(body, cur.0, cur.1) {
            if next.0 == first.0 || chain.iter().any(|c| c.0 == next.0) {
                closed = true;
                break;
            }
            chain.push(next);
            cur = next;
            if chain.len() > body.edges.len() {
                break;
            }
        }
        if chain.len() == 1 {
            // A single edge is closed when it is a ring (a full circle).
            closed = ring(chain[0].0);
        }
        for c in &chain {
            used.push(c.0);
        }
        out.push(Chain {
            edges: chain,
            closed,
        });
    }
    out
}

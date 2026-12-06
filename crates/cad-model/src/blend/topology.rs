//! Building a chain's blend and applying it to the body: the geometry is
//! computed first (stations, surfaces, junction sections, end curves) and
//! only then is the topology rewired, so a chain that cannot be blended
//! leaves the body untouched. See `docs/kernel.md`, "Blends".

use super::chain::Chain;
use super::corner::CornerEnd;
use super::station::{Section, Sides, Solver, Station, Trouble, sides};
use super::surface::{BlendSurface, section_curve};
use crate::builder::{loop_uv_area, reverse_loop};
use crate::{ModelError, ModelResult};
use cad_brep::validate::pcurve_tolerance;
use cad_brep::{Body, CoedgeId, EdgeId, FaceId, LoopId, TopoName, VertexId};
use cad_geom::pcurve::fit_pcurve_hinted;
use cad_geom::{Curve2, Curve3, Nurbs, Surface};
use cad_math::{DAffine2, Interval, Point3, Vec2, Vec3};
use std::collections::{HashMap, HashSet};

/// Why a chain cannot be blended directly.
#[derive(Clone, Debug, PartialEq)]
pub enum Fail {
    /// A station could not be solved (at the edge parameter).
    Station(f64, Trouble),
    /// A contact curve leaves the face through an edge other than the
    /// one at the end of the chain (the blend is wider than the face).
    LeavesFace(FaceId),
    /// The blend's ends overlap: the edge is too short for the size.
    TooShort,
    /// The spine folds back: the size exceeds the edge's curvature radius.
    SelfIntersecting,
    /// The topology at an end or a junction is not handled.
    Topology(String),
    /// Anything else (a surface could not be fitted, ...).
    Other(String),
}

impl Fail {
    /// The message for users.
    pub fn message(&self) -> String {
        match self {
            Fail::Station(_, Trouble::NearlyTangent) => {
                "the faces are nearly tangent at the edge".into()
            }
            Fail::Station(_, Trouble::NoSolution) => {
                "the offsets of the faces do not meet (the blend does not fit)".into()
            }
            Fail::Station(_, Trouble::BadAngle) => {
                "the chamfer angle does not reach the other face".into()
            }
            Fail::LeavesFace(_) => "the blend is wider than an adjacent face".into(),
            Fail::TooShort => "the edge is too short for this size".into(),
            Fail::SelfIntersecting => {
                "the size exceeds the edge's radius of curvature (the spine folds back)".into()
            }
            Fail::Topology(s) => s.clone(),
            Fail::Other(s) => s.clone(),
        }
    }
}

impl From<Fail> for ModelError {
    fn from(f: Fail) -> Self {
        match f {
            Fail::Topology(s) => ModelError::Unsupported(s),
            other => ModelError::Degenerate(other.message()),
        }
    }
}

/// One edge of the chain with its blend surface.
pub(crate) struct Piece {
    pub sides: Sides,
    /// The chain traverses the edge along its parameter.
    pub forward: bool,
    pub surf: BlendSurface,
}

impl Piece {
    fn edge(&self) -> EdgeId {
        self.sides.edge
    }

    /// The piece's face on the chain's left (`chain_right == false`) or
    /// right.
    fn chain_face(&self, chain_right: bool) -> FaceId {
        if self.piece_right(chain_right) {
            self.sides.right
        } else {
            self.sides.left
        }
    }

    /// Whether the chain's left/right side is the piece's right side.
    fn piece_right(&self, chain_right: bool) -> bool {
        chain_right == self.forward
    }

    /// The edge parameter at the chain's start (`chain_end == false`) or
    /// end of this piece.
    fn t_at(&self, chain_end: bool) -> f64 {
        let iv = self.surf.stations.interval;
        if self.forward == chain_end {
            iv.t1
        } else {
            iv.t0
        }
    }

    /// Whether the chain's end of this piece is the edge's `t1` end.
    fn own_end(&self, chain_end: bool) -> bool {
        self.forward == chain_end
    }
}

/// The section where two pieces meet.
struct Junction {
    /// Contact points on the chain's left and right.
    pl: Point3,
    pr: Point3,
    /// The section from the chain's left contact to the right one.
    curve: Curve3,
    iv: Interval,
}

/// The end of an open chain against a third face.
struct Cap {
    /// Index of the piece.
    piece: usize,
    f3: FaceId,
    /// The chain vertex there.
    v: VertexId,
    /// The end curve from the piece's left contact (s = 0) to its right.
    curve: Curve3,
    iv: Interval,
    pc_blend: Curve2,
    /// Where the contact curves end and their points.
    tl: f64,
    tr: f64,
    pl: Point3,
    pr: Point3,
}

/// What closes an open chain's end: a third face across it, or a corner
/// shared with other chains.
enum EndClose {
    Cap(Cap),
    Corner(CornerEnd),
}

impl EndClose {
    /// Where the left or right contact curve ends.
    fn t(&self, right: bool) -> f64 {
        match self {
            EndClose::Cap(c) => cap_t(c, right),
            EndClose::Corner(c) => {
                if right {
                    c.tr
                } else {
                    c.tl
                }
            }
        }
    }
}

/// The vertices and edges the chains make at corners, shared between
/// them: a vertex per (corner vertex, face), the closing edges per
/// corner vertex, the unblended edges split at a mitre (per corner
/// vertex and edge: the new vertex and the doomed piece) and the doomed
/// pieces, removed once every chain has been applied.
#[derive(Default)]
pub(crate) struct CornerState {
    pub vertices: HashMap<(VertexId, FaceId), VertexId>,
    pub edges: Vec<(VertexId, EdgeId)>,
    pub splits: HashMap<(VertexId, EdgeId), (VertexId, EdgeId)>,
    pub doomed: Vec<EdgeId>,
    /// Over a corner arc (per corner key): each blend's trim on the arc's
    /// wall, which the corner puts in the wall's loop.
    pub over_arc: Vec<(VertexId, EdgeId)>,
    /// The corner arcs already left out of a shared face's loop (by the
    /// first of the two blends that meet over each).
    pub arcs_taken: Vec<EdgeId>,
}

impl CornerState {
    /// Removes the edges the corners doomed (the pieces of unblended
    /// edges above a mitre), after every chain has been applied.
    pub fn finish(&self, body: &mut Body) {
        for &d in &self.doomed {
            let Some(edge) = body.edges.get(d) else {
                continue;
            };
            let cs: Vec<CoedgeId> = edge.coedges.to_vec();
            for c in cs {
                detach(body, c);
            }
            body.remove_edge(d);
        }
    }
}

/// What applying a chain's blend made: the blend faces, the contact
/// edges per piece (`[left, right]` in piece terms) and the section
/// edges at the junctions, in chain order.
#[derive(Clone, Debug, Default)]
pub(crate) struct Applied {
    pub faces: Vec<FaceId>,
    pub contacts: Vec<[EdgeId; 2]>,
    pub junctions: Vec<EdgeId>,
}

/// A chain's blend, ready to apply.
pub(crate) struct ChainBlend {
    pub chain: Chain,
    pub pieces: Vec<Piece>,
    junctions: Vec<Junction>,
    ends: Vec<EndClose>,
    fit_tol: f64,
}

/// The neighbour of edge `e` in `face`'s loop at vertex `v`: the coedge
/// after `e`'s when `e` ends at `v`, before it otherwise, with its edge.
fn neighbor_at(body: &Body, face: FaceId, e: EdgeId, v: VertexId) -> Option<(CoedgeId, EdgeId)> {
    for &l in &body.faces[face].loops {
        let cs = &body.loops[l].coedges;
        let n = cs.len();
        for (i, &c) in cs.iter().enumerate() {
            if body.coedges[c].edge != e {
                continue;
            }
            let at_end = body.coedge_end(c) == v;
            let j = if at_end { (i + 1) % n } else { (i + n - 1) % n };
            let nc = cs[j];
            return Some((nc, body.coedges[nc].edge));
        }
    }
    None
}

/// The faces of an edge.
fn edge_faces(body: &Body, e: EdgeId) -> Vec<FaceId> {
    body.edge_faces(e).to_vec()
}

impl ChainBlend {
    /// Computes the blend of `chain` with the sections `sections` (one per
    /// edge, in the piece's own left/right terms). With `quick` set the
    /// stations are solved at the coarse sampling only (no refinement),
    /// enough to tell whether the blend fits (diagnostics), not to build
    /// it. The `fold_pieces` (edges split at a fold) may have a spine that
    /// runs backwards; the blend is trimmed there afterwards
    /// (`fold::trim`).
    pub fn compute_with(
        body: &Body,
        chain: &Chain,
        sections: &[Section],
        corner_ends: [Option<CornerEnd>; 2],
        quick: bool,
        fold_pieces: &HashSet<EdgeId>,
    ) -> Result<ChainBlend, Fail> {
        Self::compute_weighted(body, chain, sections, corner_ends, quick, fold_pieces, 1.0)
    }

    /// Computes a non-circular conic blend with unchanged contact curves.
    pub fn compute_weighted(
        body: &Body,
        chain: &Chain,
        sections: &[Section],
        corner_ends: [Option<CornerEnd>; 2],
        quick: bool,
        fold_pieces: &HashSet<EdgeId>,
        weight_scale: f64,
    ) -> Result<ChainBlend, Fail> {
        let tol = body.tol;
        let fit_tol = pcurve_tolerance(&tol) * 0.25;
        let mut pieces = Vec::with_capacity(chain.edges.len());
        for (k, &(e, forward)) in chain.edges.iter().enumerate() {
            let sd = sides(body, e).map_err(|e| Fail::Topology(e.to_string()))?;
            let section = sections[k].clone();
            let solver = Solver::new(body, sd, section.clone());
            let ext = if chain.closed {
                0.0
            } else {
                let size = section.size();
                let mut curvature_radius = 0.0_f64;
                if matches!(body.edges[e].curve, Curve3::Line(_)) {
                    // A line meeting a tangent curved wall needs more than
                    // O(r) extension: its cap reaches sqrt(2 R r) along
                    // the line. Small blends previously couldn't reach the
                    // outward root and took the untrimmed surface's other
                    // branch instead.
                    for v in [body.edges[e].start, body.edges[e].end] {
                        for &neighbor in &body.vertices[v].edges {
                            for face in body.edge_faces(neighbor) {
                                let radius = match &body.faces[face].surface {
                                    Surface::Cylinder(c) => c.radius,
                                    Surface::Sphere(s) => s.radius,
                                    _ => 0.0,
                                };
                                curvature_radius = curvature_radius.max(radius);
                            }
                        }
                    }
                }
                2.0 * size + (2.0 * curvature_radius * size).sqrt() + 100.0 * tol.linear
            };
            let folded = fold_pieces.contains(&e);
            let mut stations = solver
                .stations(fit_tol, ext, quick, folded)
                .map_err(|(t, tr)| Fail::Station(t, tr))?;
            stations.weight_scale = weight_scale;
            if !folded && !stations.monotone() {
                return Err(Fail::SelfIntersecting);
            }
            let surf = BlendSurface::build(
                stations,
                &body.edges[e].curve,
                (&body.faces[sd.left].surface, &body.faces[sd.right].surface),
                &tol,
                fit_tol,
            )
            .map_err(|e| Fail::Other(e.to_string()))?;
            pieces.push(Piece {
                sides: sd,
                forward,
                surf,
            });
        }
        let n = pieces.len();
        let mut junctions = Vec::new();
        let count = if chain.closed { n } else { n - 1 };
        for j in 0..count {
            let a = &pieces[j];
            let b = &pieces[(j + 1) % n];
            let st = *a.surf.stations.at_end(a.own_end(true));
            let (pl, pr) = if a.forward {
                (st.cl, st.cr)
            } else {
                (st.cr, st.cl)
            };
            // The next piece's start station must agree.
            let sb = b.surf.stations.at_end(b.own_end(false));
            let (bl, br) = if b.forward {
                (sb.cl, sb.cr)
            } else {
                (sb.cr, sb.cl)
            };
            let dev = bl.distance(pl).max(br.distance(pr));
            if dev > pcurve_tolerance(&tol) {
                return Err(Fail::Topology(format!(
                    "the blends of two tangent edges do not meet at their junction (off by {dev:.2e} mm)"
                )));
            }
            let chain_st = Station {
                cl: pl,
                cr: pr,
                ..st
            };
            let (curve, iv) =
                if (weight_scale < 1.0 || chain_st.conic.is_some()) && a.surf.stations.ball {
                    super::surface::conic_section(&chain_st, weight_scale)
                } else {
                    section_curve(&chain_st, a.surf.stations.ball)
                };
            junctions.push(Junction { pl, pr, curve, iv });
        }
        let mut ends = Vec::new();
        if !chain.closed {
            for chain_end in [false, true] {
                let k = if chain_end { n - 1 } else { 0 };
                ends.push(match &corner_ends[chain_end as usize] {
                    Some(c) => EndClose::Corner(c.clone()),
                    None => EndClose::Cap(cap(body, chain, &pieces, k, chain_end, fit_tol)?),
                });
            }
            // The contact curves must keep a length after trimming.
            for (k, p) in pieces.iter().enumerate() {
                let lo = |right: bool| -> f64 {
                    if p.forward {
                        if k == 0 {
                            ends[0].t(right)
                        } else {
                            p.t_at(false)
                        }
                    } else if k == n - 1 {
                        ends[1].t(right)
                    } else {
                        p.t_at(true)
                    }
                };
                let hi = |right: bool| -> f64 {
                    if p.forward {
                        if k == n - 1 {
                            ends[1].t(right)
                        } else {
                            p.t_at(true)
                        }
                    } else if k == 0 {
                        ends[0].t(right)
                    } else {
                        p.t_at(false)
                    }
                };
                for right in [false, true] {
                    let iv = Interval::raw(lo(right), hi(right));
                    if iv.length() <= 0.0 || p.surf.contact(right).length(iv) <= tol.linear * 10.0 {
                        return Err(Fail::TooShort);
                    }
                }
            }
        }
        Ok(ChainBlend {
            chain: chain.clone(),
            pieces,
            junctions,
            ends,
            fit_tol,
        })
    }

    /// Applies the blend to `body` (which must be the body it was computed
    /// on, possibly with other chains' blends already applied to other
    /// edges).
    pub fn apply(
        &self,
        body: &mut Body,
        feature: u32,
        blend_role: &str,
        corners: &mut CornerState,
    ) -> ModelResult<Applied> {
        let tol = body.tol;
        let pc_tol = pcurve_tolerance(&tol);
        let mut junction_edges: Vec<EdgeId> = Vec::with_capacity(n_junctions(self));
        let n = self.pieces.len();
        let mut doomed: Vec<EdgeId> = Vec::new();
        // Per piece and end (0: chain start side, 1: chain end side), the
        // vertices and parameters of the contacts, in piece terms, and the
        // end edge there.
        #[derive(Clone)]
        struct EndRes {
            vl: VertexId,
            vr: VertexId,
            tl: f64,
            tr: f64,
            edge: EdgeId,
            /// The end edge's pcurve on the blend, in the edge's own
            /// parameter, when known.
            pc: Option<Curve2>,
            /// A second end edge, from the vertex the first ends at on to
            /// the right contact's end (a corner over an arc), with its
            /// pcurve on the blend.
            via: Option<(VertexId, EdgeId, Option<Curve2>)>,
        }
        let mut ends: Vec<[Option<EndRes>; 2]> = vec![[None, None]; n];
        // Doomed pieces of the side faces' neighbouring edges, per chain
        // side, at the start and end of each piece's group boundary:
        // `boundary[k][side]` is the doomed edge at the junction after
        // piece k (or at the end cap for the last), `start_boundary` at
        // the start cap.
        let mut after: Vec<[Option<EdgeId>; 2]> = vec![[None, None]; n];
        let mut before_first: [Option<EdgeId>; 2] = [None, None];
        let mut cap_edges: Vec<(usize, EdgeId, EdgeId, EdgeId)> = Vec::new(); // (cap index, cap edge, doomed l, doomed r)
        let name_of = |body: &Body, e: EdgeId| body.edges[e].name;

        // Splits `e` at the point `p` (near its curve), returning the
        // vertex and the doomed piece (the one touching `v`).
        let split_at = |body: &mut Body,
                        e: EdgeId,
                        p: Point3,
                        v: VertexId,
                        vname: TopoName,
                        chain_edge: TopoName|
         -> Result<(VertexId, EdgeId), Fail> {
            let edge = &body.edges[e];
            let (t, q) = edge.curve.closest_point_in(p, edge.interval);
            let dist = q.distance(p);
            if dist > pc_tol * 2.0 {
                return Err(Fail::LeavesFace(body.coedge_face(edge.coedges[0])));
            }
            let iv = edge.interval;
            let far = if edge.end == v { iv.t0 } else { iv.t1 };
            let near = if edge.end == v { iv.t1 } else { iv.t0 };
            if (t - far).abs() <= tol.param * iv.length().max(1.0)
                || edge.curve.eval(t).distance(edge.curve.eval(far)) <= tol.linear * 10.0
            {
                // The contact lands on the far vertex: when that vertex
                // is another blend's contact of this feature, the two
                // contacts coincide and the whole piece between them is
                // doomed (the strip of the face is eliminated, FIL-17);
                // otherwise the blend is wider than the face.
                let far_v = if edge.end == v { edge.start } else { edge.end };
                if body.vertices[far_v].name.feature == feature {
                    return Ok((far_v, e));
                }
                return Err(Fail::LeavesFace(body.coedge_face(edge.coedges[0])));
            }
            if (t - near).abs() <= tol.param * iv.length().max(1.0)
                || edge.curve.eval(t).distance(edge.curve.eval(near)) <= tol.linear * 10.0
            {
                return Err(Fail::TooShort);
            }
            let original = edge.name;
            let doomed_name = TopoName::derived(feature, "doomed", &[original, chain_edge]);
            let ends_at_v = edge.end == v;
            let (nv, e2) = body.split_edge(e, t, vname, doomed_name);
            body.vertices[nv].tolerance = body.vertices[nv].tolerance.max(dist + tol.linear);
            if ends_at_v {
                // [t, t1] touches v: the new edge is doomed, `e` survives.
                Ok((nv, e2))
            } else {
                // [t0, t] touches v: `e` is doomed; the new piece keeps
                // the original name.
                body.edges[e2].name = original;
                body.edges[e].name = doomed_name;
                Ok((nv, e))
            }
        };

        // A. Ends: corners first (shared vertices), then caps.
        for (ci, close) in self.ends.iter().enumerate() {
            let EndClose::Corner(ce) = close else {
                continue;
            };
            let chain_end = ci == 1;
            let k = if chain_end { n - 1 } else { 0 };
            let p = &self.pieces[k];
            let e = p.edge();
            let ename = name_of(body, e);
            let vname = body.vertices[ce.vertex].name;
            // The corner's identity: the vertex, or over an arc (whose two
            // blends end at its two ends) the key they share.
            let corner_key = ce.via.as_ref().map_or(ce.vertex, |v| v.key);
            let at = |body: &mut Body, corners: &mut CornerState, face: FaceId, pt: Point3| {
                let key = (corner_key, face);
                if let Some(&v) = corners.vertices.get(&key) {
                    return v;
                }
                let fname = body.faces[face].name;
                let v = body.add_vertex(pt, TopoName::derived(feature, "corner", &[vname, fname]));
                corners.vertices.insert(key, v);
                v
            };
            // A contact ending on an unblended edge (a mitre): that edge
            // is split there once, shared by both blends, and its piece
            // at the vertex is doomed.
            let on_edge = |body: &mut Body,
                           corners: &mut CornerState,
                           right: bool,
                           e3: EdgeId,
                           pt: Point3|
             -> Result<VertexId, Fail> {
                let key = (corner_key, e3);
                if let Some(&(v, _)) = corners.splits.get(&key) {
                    return Ok(v);
                }
                let face = if right { p.sides.right } else { p.sides.left };
                // The edge as the body has it now: another chain's cap
                // may have split it at its far end and renumbered the
                // piece at this vertex (the edge at the corner on the
                // wall face that is not the chain's own).
                let e3 = if body.edges.get(e3).is_some() {
                    e3
                } else {
                    body.vertices[ce.vertex]
                        .edges
                        .iter()
                        .copied()
                        .find(|&x| x != e && body.edge_faces(x).contains(&face))
                        .ok_or_else(|| {
                            Fail::Topology("the edge the mitre ends on is gone".into())
                        })?
                };
                let vn = TopoName::derived(
                    feature,
                    "corner",
                    &[vname, body.edges[e3].name, body.faces[face].name],
                );
                let (v, d) = split_at(body, e3, pt, ce.vertex, vn, ename)?;
                corners.splits.insert(key, (v, d));
                corners.doomed.push(d);
                Ok(v)
            };
            let (vl, vr) = match ce.on_edge {
                Some((false, e3)) => {
                    let vl = on_edge(body, corners, false, e3, ce.pl)?;
                    (vl, at(body, corners, p.sides.right, ce.pr))
                }
                Some((true, e3)) => {
                    let vl = at(body, corners, p.sides.left, ce.pl);
                    (vl, on_edge(body, corners, true, e3, ce.pr)?)
                }
                None => {
                    let vl = at(body, corners, p.sides.left, ce.pl);
                    (vl, at(body, corners, p.sides.right, ce.pr))
                }
            };
            if let Some((right, e3)) = ce.on_edge {
                // The doomed piece leaves the side face's loop with the
                // chain's edge.
                let doomed_piece = corners.splits[&(corner_key, e3)].1;
                let chain_right = p.piece_right(right);
                let side = chain_right as usize;
                if chain_end {
                    after[n - 1][side] = Some(doomed_piece);
                } else {
                    before_first[side] = Some(doomed_piece);
                }
            }
            if let Some(via) = &ce.via {
                // Over an arc: the arc leaves the plane's loop with the
                // first of the two blends to get here.
                if !corners.arcs_taken.contains(&via.arc) {
                    corners.arcs_taken.push(via.arc);
                    let shared_right = !via.first_shared;
                    let side = p.piece_right(shared_right) as usize;
                    if chain_end {
                        after[n - 1][side] = Some(via.arc);
                    } else {
                        before_first[side] = Some(via.arc);
                    }
                }
                let vm = at(body, corners, via.face, via.point);
                // The crease is shared (made by the first blend), the trim
                // on the cylinder is the blend's own.
                let ends_of = |body: &Body, e: EdgeId| (body.edges[e].start, body.edges[e].end);
                let piece_edge = |body: &mut Body,
                                  corners: &mut CornerState,
                                  shared: bool,
                                  from: VertexId,
                                  to: VertexId,
                                  curve: &Curve3,
                                  iv: Interval,
                                  pc: &Curve2|
                 -> (EdgeId, Curve2) {
                    if shared
                        && let Some(&(_, e)) = corners.edges.iter().find(|(k, e)| {
                            *k == corner_key && {
                                let (a, b) = ends_of(body, *e);
                                (a == from && b == to) || (a == to && b == from)
                            }
                        })
                    {
                        let pc = if body.edges[e].start == from {
                            pc.clone()
                        } else {
                            match pc {
                                Curve2::BSpline(n) => Curve2::BSpline(n.reversed()),
                                other => other.clone(),
                            }
                        };
                        return (e, pc);
                    }
                    let e = body.add_edge(
                        curve.clone(),
                        iv,
                        from,
                        to,
                        TopoName::derived(
                            feature,
                            if shared { "crease" } else { "corner_trim" },
                            &[ename, vname],
                        ),
                    );
                    body.edges[e].tolerance = body.edges[e].tolerance.max(self.fit_tol * 4.0);
                    if shared {
                        corners.edges.push((corner_key, e));
                    } else {
                        corners.over_arc.push((corner_key, e));
                    }
                    (e, pc.clone())
                };
                let first_pc = ce
                    .pc_blend
                    .clone()
                    .ok_or_else(|| Fail::Topology("an end over an arc lacks its pcurve".into()))?;
                let (first, first_pc) = piece_edge(
                    body,
                    corners,
                    via.first_shared,
                    vl,
                    vm,
                    &ce.curve,
                    ce.iv,
                    &first_pc,
                );
                let (second, second_pc) = piece_edge(
                    body,
                    corners,
                    !via.first_shared,
                    vm,
                    vr,
                    &via.curve,
                    via.iv,
                    &via.pc_blend,
                );
                let slot = if chain_end { 1 } else { 0 };
                ends[k][slot] = Some(EndRes {
                    vl,
                    vr,
                    tl: ce.tl,
                    tr: ce.tr,
                    edge: first,
                    pc: Some(first_pc),
                    via: Some((vm, second, Some(second_pc))),
                });
                continue;
            }
            // The closing edge, shared when the other blend made it
            // already (a mitre).
            let existing = corners.edges.iter().find(|(v, e)| {
                *v == ce.vertex && {
                    let ed = &body.edges[*e];
                    (ed.start == vl && ed.end == vr) || (ed.start == vr && ed.end == vl)
                }
            });
            let edge = match existing {
                Some(&(_, e)) => e,
                None => {
                    let e = body.add_edge(
                        ce.curve.clone(),
                        ce.iv,
                        vl,
                        vr,
                        TopoName::derived(feature, "corner_edge", &[ename, vname]),
                    );
                    corners.edges.push((ce.vertex, e));
                    e
                }
            };
            // The pcurve follows the edge's parameter: reversed when the
            // other blend made the edge the other way round.
            let pc = ce.pc_blend.clone().map(|pc| {
                if body.edges[edge].start == vl {
                    pc
                } else {
                    match pc {
                        Curve2::BSpline(n) => Curve2::BSpline(n.reversed()),
                        other => other,
                    }
                }
            });
            let slot = if chain_end { 1 } else { 0 };
            ends[k][slot] = Some(EndRes {
                vl,
                vr,
                tl: ce.tl,
                tr: ce.tr,
                edge,
                pc,
                via: None,
            });
        }
        for (ci, close) in self.ends.iter().enumerate() {
            let EndClose::Cap(cap) = close else {
                continue;
            };
            let p = &self.pieces[cap.piece];
            let e = p.edge();
            let ename = name_of(body, e);
            let (_, el) = neighbor_at(body, p.sides.left, e, cap.v)
                .ok_or_else(|| Fail::Topology("the edge's left neighbour is missing".into()))?;
            let (_, er) = neighbor_at(body, p.sides.right, e, cap.v)
                .ok_or_else(|| Fail::Topology("the edge's right neighbour is missing".into()))?;
            let f3name = body.faces[cap.f3].name;
            let vl_name = TopoName::derived(
                feature,
                "vertex",
                &[ename, f3name, body.faces[p.sides.left].name],
            );
            let vr_name = TopoName::derived(
                feature,
                "vertex",
                &[ename, f3name, body.faces[p.sides.right].name],
            );
            let (vl, dl) = split_at(body, el, cap.pl, cap.v, vl_name, ename)?;
            let (vr, dr) = split_at(body, er, cap.pr, cap.v, vr_name, ename)?;
            doomed.push(dl);
            doomed.push(dr);
            let cap_edge = body.add_edge(
                cap.curve.clone(),
                cap.iv,
                vl,
                vr,
                TopoName::derived(feature, "cap", &[ename, f3name]),
            );
            body.edges[cap_edge].tolerance = body.edges[cap_edge].tolerance.max(self.fit_tol * 4.0);
            let chain_end = ci == 1;
            let slot = if chain_end { 1 } else { 0 };
            ends[cap.piece][slot] = Some(EndRes {
                vl,
                vr,
                tl: cap.tl,
                tr: cap.tr,
                edge: cap_edge,
                pc: Some(cap.pc_blend.clone()),
                via: None,
            });
            // Doomed neighbours in chain-side terms.
            let (cl_doomed, cr_doomed) = if p.forward { (dl, dr) } else { (dr, dl) };
            if chain_end {
                after[n - 1] = [Some(cl_doomed), Some(cr_doomed)];
            } else {
                before_first = [Some(cl_doomed), Some(cr_doomed)];
            }
            cap_edges.push((ci, cap_edge, dl, dr));
        }

        // B. Junctions.
        for (j, jn) in self.junctions.iter().enumerate() {
            let a = &self.pieces[j];
            let b = &self.pieces[(j + 1) % n];
            let v = self.chain_vertex(body, j);
            let (ea, eb) = (a.edge(), b.edge());
            let (na, nb) = (name_of(body, ea), name_of(body, eb));
            let mut vs: [Option<VertexId>; 2] = [None, None];
            for (side, chain_right) in [false, true].into_iter().enumerate() {
                let fa = a.chain_face(chain_right);
                let fb = b.chain_face(chain_right);
                let p = if chain_right { jn.pr } else { jn.pl };
                let vname = TopoName::derived(feature, "vertex", &[na, nb, body.faces[fa].name]);
                // The edge at v between the two faces (a seam of the face
                // when they are the same): it is cut back to the contact.
                let jedge = body.vertices[v].edges.iter().copied().find(|&x| {
                    x != ea && x != eb && {
                        let f = edge_faces(body, x);
                        f.len() == 2 && f.contains(&fa) && f.contains(&fb)
                    }
                });
                match jedge {
                    Some(jedge) => {
                        let (nv, d) = split_at(body, jedge, p, v, vname, na)?;
                        doomed.push(d);
                        after[j][side] = Some(d);
                        vs[side] = Some(nv);
                    }
                    None if fa == fb => {
                        vs[side] = Some(body.add_vertex(p, vname));
                    }
                    None => {
                        return Err(Fail::Topology(
                            "no edge between the side faces at a chain junction".into(),
                        )
                        .into());
                    }
                }
            }
            let (vs0, vs1) = (vs[0].unwrap(), vs[1].unwrap());
            let vs = [vs0, vs1];
            let sec = body.add_edge(
                jn.curve.clone(),
                jn.iv,
                vs[0],
                vs[1],
                TopoName::derived(feature, "section", &[na, nb]),
            );
            junction_edges.push(sec);
            let (al, ar) = if a.forward {
                (vs[0], vs[1])
            } else {
                (vs[1], vs[0])
            };
            let ta = a.t_at(true);
            ends[j][1] = Some(EndRes {
                vl: al,
                vr: ar,
                tl: ta,
                tr: ta,
                edge: sec,
                pc: None,
                via: None,
            });
            let (bl, br) = if b.forward {
                (vs[0], vs[1])
            } else {
                (vs[1], vs[0])
            };
            let tb = b.t_at(false);
            ends[(j + 1) % n][0] = Some(EndRes {
                vl: bl,
                vr: br,
                tl: tb,
                tr: tb,
                edge: sec,
                pc: None,
                via: None,
            });
        }

        // C. Contact edges and D. blend faces.
        let mut new_faces = Vec::with_capacity(n);
        let mut contacts: Vec<[EdgeId; 2]> = Vec::with_capacity(n);
        for (k, p) in self.pieces.iter().enumerate() {
            let e = p.edge();
            let ename = name_of(body, e);
            let [Some(e0), Some(e1)] = ends[k].clone() else {
                return Err(Fail::Topology("a piece's end is unresolved".into()).into());
            };
            let (lo, hi) = if p.forward { (e0, e1) } else { (e1, e0) };
            let mut edges: Vec<EdgeId> = Vec::with_capacity(2);
            let mut ivs = [Interval::raw(0.0, 0.0); 2];
            for (side, right) in [false, true].into_iter().enumerate() {
                let (va, vb, ta, tb) = if right {
                    (lo.vr, hi.vr, lo.tr, hi.tr)
                } else {
                    (lo.vl, hi.vl, lo.tl, hi.tl)
                };
                let iv = Interval::raw(ta, tb);
                if iv.length() <= 0.0 {
                    return Err(Fail::TooShort.into());
                }
                let face = if right { p.sides.right } else { p.sides.left };
                let ce = body.add_edge(
                    p.surf.contact(right).clone(),
                    iv,
                    va,
                    vb,
                    TopoName::derived(feature, "contact", &[ename, body.faces[face].name]),
                );
                body.edges[ce].tolerance = body.edges[ce].tolerance.max(self.fit_tol * 4.0);
                edges.push(ce);
                ivs[side] = iv;
            }
            let edges = [edges[0], edges[1]];
            contacts.push(edges);
            // The blend face.
            let st = p.surf.stations.nearest(p.surf.stations.interval.mid());
            let mid_uv = p.surf.uv(st.t, 0.5);
            let sn = p.surf.surface.normal(mid_uv.x, mid_uv.y);
            let same_sense = sn.dot(st.nl + st.nr) > 0.0;
            let face = body.add_face(
                p.surf.surface.clone(),
                same_sense,
                TopoName::derived(feature, blend_role, &[ename]),
            );
            let lp = body.add_loop(face, true);
            // Left contact forward, end edge at the high end (left to
            // right), right contact backward, end edge at the low end
            // (right to left).
            body.add_coedge(lp, edges[0], true, p.surf.contact_pcurve(false, ivs[0]));
            // An end edge traversed from `from` (at `s` across, at `t`):
            // its direction and the pcurve on the blend, the hint being
            // the parameter point where the traversal starts.
            let end_pcurve = |body: &Body,
                              edge: EdgeId,
                              from: VertexId,
                              t: f64,
                              s: f64,
                              cap_pc: Option<&Curve2>| {
                let forward = body.edges[edge].start == from;
                let hint = p.surf.uv(t, s);
                let pc = match cap_pc {
                    Some(pc) => pc.clone(),
                    None => {
                        let ed = &body.edges[edge];
                        let (curve, iv) = (ed.curve.clone(), ed.interval);
                        fit_pcurve_hinted(
                            &curve,
                            iv,
                            &p.surf.surface,
                            &tol,
                            self.fit_tol,
                            Some(hint),
                            !forward,
                        )
                    }
                };
                (forward, pc)
            };
            let (fwd, pc) = end_pcurve(body, hi.edge, hi.vl, hi.tl, 0.0, hi.pc.as_ref());
            body.add_coedge(lp, hi.edge, fwd, pc);
            if let Some((vm, second, spc)) = &hi.via {
                let (fwd, pc) = end_pcurve(body, *second, *vm, hi.tr, 1.0, spc.as_ref());
                body.add_coedge(lp, *second, fwd, pc);
            }
            body.add_coedge(lp, edges[1], false, p.surf.contact_pcurve(true, ivs[1]));
            // The low end from the right contact back to the left: over an
            // arc its second edge first.
            match &lo.via {
                Some((vm, second, spc)) => {
                    let (fwd, pc) = end_pcurve(body, *second, lo.vr, lo.tr, 1.0, spc.as_ref());
                    body.add_coedge(lp, *second, fwd, pc);
                    let (fwd, pc) = end_pcurve(body, lo.edge, *vm, lo.tl, 0.0, lo.pc.as_ref());
                    body.add_coedge(lp, lo.edge, fwd, pc);
                }
                None => {
                    let (fwd, pc) = end_pcurve(body, lo.edge, lo.vr, lo.tr, 1.0, lo.pc.as_ref());
                    body.add_coedge(lp, lo.edge, fwd, pc);
                }
            }
            let area = loop_uv_area(body, lp);
            if (area > 0.0) != same_sense {
                reverse_loop(body, lp);
            }
            new_faces.push(face);
        }

        // E. The side faces' loops.
        for chain_right in [false, true] {
            let side = chain_right as usize;
            // Groups of consecutive pieces on the same face.
            let mut groups: Vec<Vec<usize>> = Vec::new();
            for k in 0..n {
                let f = self.pieces[k].chain_face(chain_right);
                match groups.last_mut() {
                    Some(g) if self.pieces[*g.last().unwrap()].chain_face(chain_right) == f => {
                        g.push(k)
                    }
                    _ => groups.push(vec![k]),
                }
            }
            if self.chain.closed
                && groups.len() > 1
                && self.pieces[0].chain_face(chain_right)
                    == self.pieces[n - 1].chain_face(chain_right)
            {
                let last = groups.pop().unwrap();
                let mut first = last;
                first.extend(groups.remove(0));
                groups.insert(0, first);
            }
            for g in groups {
                let face = self.pieces[g[0]].chain_face(chain_right);
                let mut run: Vec<EdgeId> = Vec::new();
                let first = g[0];
                let last = *g.last().unwrap();
                let before = if first == 0 && !self.chain.closed {
                    before_first[side]
                } else {
                    after[(first + n - 1) % n][side]
                };
                if let Some(d) = before {
                    run.push(d);
                }
                for &k in &g {
                    run.push(self.pieces[k].edge());
                }
                if let Some(d) = after[last][side]
                    && !run.contains(&d)
                {
                    run.push(d);
                }
                let mut seq: Vec<(EdgeId, Option<bool>, Option<Curve2>)> = g
                    .iter()
                    .map(|&k| {
                        let p = &self.pieces[k];
                        let right = p.piece_right(chain_right);
                        let ce = contacts[k][right as usize];
                        let pc = if right {
                            p.surf.right_pc.clone()
                        } else {
                            p.surf.left_pc.clone()
                        };
                        (ce, Some(!right), pc)
                    })
                    .collect();
                if chain_right {
                    seq.reverse();
                }
                replace_run(body, face, &run, &seq, self.fit_tol)?;
            }
        }

        // F. The end faces' corners.
        for (ci, cap_edge, dl, dr) in &cap_edges {
            let EndClose::Cap(cap) = &self.ends[*ci] else {
                continue;
            };
            replace_run(
                body,
                cap.f3,
                &[*dl, *dr],
                &[(*cap_edge, None, None)],
                self.fit_tol,
            )?;
        }

        // G. The old edges go.
        for p in &self.pieces {
            let e = p.edge();
            let cs: Vec<CoedgeId> = body.edges[e].coedges.to_vec();
            for c in cs {
                detach(body, c);
            }
            body.remove_edge(e);
        }
        for d in doomed {
            let Some(edge) = body.edges.get(d) else {
                continue;
            };
            let cs: Vec<CoedgeId> = edge.coedges.to_vec();
            for c in cs {
                detach(body, c);
            }
            body.remove_edge(d);
        }

        // H. The shell.
        let shell = body.faces[self.pieces[0].sides.left].shell;
        for &f in &new_faces {
            body.faces[f].shell = shell;
            if let Some(s) = shell {
                body.shells[s].faces.push(f);
            }
        }
        Ok(Applied {
            faces: new_faces,
            contacts,
            junctions: junction_edges,
        })
    }

    /// The chain's vertex after piece `j`.
    fn chain_vertex(&self, body: &Body, j: usize) -> VertexId {
        let p = &self.pieces[j];
        let e = &body.edges[p.edge()];
        if p.forward { e.end } else { e.start }
    }
}

/// The parameter at which a cap trims the left or right contact curve.
fn cap_t(cap: &Cap, right: bool) -> f64 {
    if right { cap.tr } else { cap.tl }
}

/// The end of an open chain at piece `k` (`chain_end`: the chain's end,
/// else its start).
fn cap(
    body: &Body,
    chain: &Chain,
    pieces: &[Piece],
    k: usize,
    chain_end: bool,
    fit_tol: f64,
) -> Result<Cap, Fail> {
    let tol = body.tol;
    let p = &pieces[k];
    let e = p.edge();
    let v = chain.vertex(body, chain_end);
    let end = p.own_end(chain_end);
    let (_, el) = neighbor_at(body, p.sides.left, e, v)
        .ok_or_else(|| Fail::Topology("the edge's left neighbour is missing".into()))?;
    let (_, er) = neighbor_at(body, p.sides.right, e, v)
        .ok_or_else(|| Fail::Topology("the edge's right neighbour is missing".into()))?;
    let valence = body.vertices[v].edges.len();
    if valence != 3 || el == er {
        return Err(Fail::Topology(format!(
            "the blend ends at a vertex where {valence} edges meet; only corners of three edges (one face across the end) are handled"
        )));
    }
    let fl = edge_faces(body, el);
    let fr = edge_faces(body, er);
    let f3 = fl
        .iter()
        .copied()
        .find(|f| *f != p.sides.left && fr.contains(f))
        .ok_or_else(|| Fail::Topology("no single face closes the end of the edge".into()))?;
    let face3 = &body.faces[f3];
    let sense = if face3.same_sense { 1.0 } else { -1.0 };
    let samples = p
        .surf
        .end_samples(end, &face3.surface, sense, fit_tol, &tol)
        .map_err(|e| Fail::Topology(e.to_string()))?;
    let t_end = if end {
        p.surf.stations.interval.t1
    } else {
        p.surf.stations.interval.t0
    };
    let tl = samples[0].1;
    let tr = samples[samples.len() - 1].1;
    let pl = p.surf.eval(tl, 0.0);
    let pr = p.surf.eval(tr, 1.0);
    let exact = samples
        .iter()
        .all(|&(_, t)| (t - t_end).abs() <= 1e-9 * (1.0 + t_end.abs()));
    let (curve, iv, pc_blend) = if exact {
        let st = p.surf.stations.at_end(end);
        let (c, iv, pc) = p.surf.section(st);
        (c, iv, pc)
    } else {
        let ss: Vec<f64> = samples.iter().map(|s| s.0).collect();
        let pts: Vec<Point3> = samples.iter().map(|&(s, t)| p.surf.eval(t, s)).collect();
        let uvs: Vec<Vec3> = samples
            .iter()
            .map(|&(s, t)| {
                let uv = p.surf.uv(t, s);
                Vec3::new(uv.x, uv.y, 0.0)
            })
            .collect();
        let c = Nurbs::interpolate_with_params(&pts, &ss, 3)
            .map_err(|e| Fail::Other(format!("end curve: {e}")))?;
        let pc = Nurbs::interpolate_with_params(&uvs, &ss, 3)
            .map_err(|e| Fail::Other(format!("end pcurve: {e}")))?;
        (
            Curve3::BSpline(c),
            Interval::raw(0.0, 1.0),
            Curve2::BSpline(pc),
        )
    };
    // The contact ends must lie on the neighbouring edges.
    for (edge, pt) in [(el, pl), (er, pr)] {
        let ed = &body.edges[edge];
        let (_, q) = ed.curve.closest_point_in(pt, ed.interval);
        if q.distance(pt) > pcurve_tolerance(&tol) * 2.0 {
            let f = if edge == el {
                p.sides.left
            } else {
                p.sides.right
            };
            return Err(Fail::LeavesFace(f));
        }
    }
    Ok(Cap {
        piece: k,
        f3,
        v,
        curve,
        iv,
        pc_blend,
        tl,
        tr,
        pl,
        pr,
    })
}

/// The number of junctions of a chain blend.
fn n_junctions(cb: &ChainBlend) -> usize {
    cb.junctions.len()
}

/// Removes a coedge from its loop, its edge and the arena.
pub(crate) fn detach(body: &mut Body, c: CoedgeId) {
    let Some(ce) = body.coedges.remove(c) else {
        return;
    };
    if let Some(lp) = body.loops.get_mut(ce.owner) {
        lp.coedges.retain(|&x| x != c);
    }
    if let Some(e) = body.edges.get_mut(ce.edge) {
        e.coedges.retain(|x| *x != c);
    }
}

/// Shifts a pcurve by whole periods of the surface so that its point at
/// `t` is as close as possible to `want`.
fn align(pc: Curve2, surface: &Surface, t: f64, want: Vec2) -> Curve2 {
    let at = pc.eval(t);
    let shift = |period: Option<f64>, have: f64, want: f64| -> f64 {
        match period {
            Some(p) if p > 0.0 => ((want - have) / p).round() * p,
            _ => 0.0,
        }
    };
    let du = shift(surface.period_u(), at.x, want.x);
    let dv = shift(surface.period_v(), at.y, want.y);
    if du == 0.0 && dv == 0.0 {
        return pc;
    }
    pc.transformed(&DAffine2::from_translation(Vec2::new(du, dv)))
}

/// In the loop of `face` that holds the edges `run` (a contiguous run,
/// possibly wrapping), replaces their coedges with coedges of `seq`
/// (`(edge, forward, pcurve)`, the pcurve fitted when `None`) in loop
/// order.
pub(crate) fn replace_run(
    body: &mut Body,
    face: FaceId,
    run: &[EdgeId],
    seq: &[(EdgeId, Option<bool>, Option<Curve2>)],
    fit_tol: f64,
) -> ModelResult<()> {
    let tol = body.tol;
    let mut target: Option<(LoopId, usize)> = None;
    'outer: for &l in &body.faces[face].loops {
        let cs = &body.loops[l].coedges;
        let n = cs.len();
        let is_run = |i: usize| run.contains(&body.coedges[cs[i]].edge);
        // A seam's doomed piece appears twice in the loop, so the count
        // may exceed the run's length; the run must be contiguous.
        let count = (0..n).filter(|&i| is_run(i)).count();
        if count == 0 {
            continue;
        }
        // The start of the run: a run coedge whose predecessor is not one.
        let start = if count == n {
            0
        } else {
            match (0..n).find(|&i| is_run(i) && !is_run((i + n - 1) % n)) {
                Some(i) => i,
                None => continue 'outer,
            }
        };
        for k in 0..count {
            if !is_run((start + k) % n) {
                return Err(ModelError::Degenerate(
                    "a blend's edges are not contiguous in the face's loop".into(),
                ));
            }
        }
        target = Some((l, start));
        break;
    }
    let Some((lp, start)) = target else {
        return Err(ModelError::Degenerate(
            "the edges to blend are not in the face's loop".into(),
        ));
    };
    // Remove the run.
    let cs = body.loops[lp].coedges.clone();
    let n = cs.len();
    let count = cs
        .iter()
        .filter(|&&c| run.contains(&body.coedges[c].edge))
        .count();
    let removed: Vec<CoedgeId> = (0..count).map(|k| cs[(start + k) % n]).collect();
    // The vertex the run left from: the sequence continues from it.
    let mut from = body.coedge_start(removed[0]);
    for c in &removed {
        detach(body, *c);
    }
    // Insert the sequence where the run began (before the coedge that
    // followed it; at 0 when the run was the whole loop).
    let pos = body.loops[lp]
        .coedges
        .iter()
        .position(|&c| c == cs[(start + count) % n])
        .unwrap_or(0);
    let surface = body.faces[face].surface.clone();
    for (k, (edge, forward, pc)) in seq.iter().enumerate() {
        let pos = pos + k;
        let forward = forward.unwrap_or_else(|| body.edges[*edge].start == from);
        from = if forward {
            body.edges[*edge].end
        } else {
            body.edges[*edge].start
        };
        let hint = if body.loops[lp].coedges.is_empty() {
            None
        } else {
            let prev = body.loops[lp].coedges
                [(pos + body.loops[lp].coedges.len() - 1) % body.loops[lp].coedges.len()];
            Some(body.coedge_uv_end(prev))
        };
        let ed = &body.edges[*edge];
        let (curve, iv) = (ed.curve.clone(), ed.interval);
        let t_start = if forward { iv.t0 } else { iv.t1 };
        let pcurve = match pc {
            Some(pc) => match hint {
                Some(h) => align(pc.clone(), &surface, t_start, h),
                None => pc.clone(),
            },
            None => fit_pcurve_hinted(&curve, iv, &surface, &tol, fit_tol, hint, !forward),
        };
        let c = body.coedges.insert(cad_brep::Coedge {
            edge: *edge,
            forward,
            pcurve,
            owner: lp,
        });
        body.edges[*edge].coedges.push(c);
        body.loops[lp].coedges.insert(pos, c);
    }
    Ok(())
}

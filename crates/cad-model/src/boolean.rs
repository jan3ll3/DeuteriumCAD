//! Boolean operations on solid bodies.
//!
//! Pipeline:
//! 1. Intersect every overlapping face pair (in parallel). Each resulting
//!    curve is clipped against both faces; the pieces inside both become
//!    *cut edges*, and the crossings with face boundaries become edge split
//!    events. Coincident face pairs are handled by imprinting each face's
//!    boundary edges onto the other face.
//! 2. Split the affected edges, then split every affected face into
//!    regions of its parameter space bounded by boundary, cut and imprint
//!    pieces (generic planar region extraction).
//! 3. Classify each resulting face against the other solid with an exact
//!    ray cast from a point inside the face, select faces according to the
//!    operation, reverse tool faces for subtraction, and assemble a new body
//!    merging vertices and geometrically identical edges.

use crate::builder::{build_shells, reverse_loop};
use crate::{ModelError, ModelResult};
use cad_brep::tess::{FaceUvLoops, TessCache, UvContainment, tessellate_with_cache};
use cad_brep::{Body, CoedgeId, EdgeId, FaceId, PointClass, TopoName, VertexId, classify_point};
use cad_geom::intersect2::curve_curve;
use cad_geom::pcurve::fit_pcurve;
use cad_geom::region::{Piece2, RegionOptions, extract_regions, interior_point};
use cad_geom::ssi::{UvRect, surface_surface};
use cad_geom::{Curve2, Curve3, Surface, TessTol};
use cad_math::spatial::SpatialHash3;
use cad_math::{Aabb3, DAffine2, Interval, Point3, Tolerance, Vec2, Vec3};
use rayon::prelude::*;
use std::collections::HashMap;

/// Boolean operation kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoolOp {
    /// Union.
    Union,
    /// Subtract the tool from the target.
    Subtract,
    /// Intersection.
    Intersect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Side {
    A,
    B,
}

impl Side {
    fn other(self) -> Side {
        match self {
            Side::A => Side::B,
            Side::B => Side::A,
        }
    }
    fn idx(self) -> usize {
        match self {
            Side::A => 0,
            Side::B => 1,
        }
    }
}

/// Identifies a vertex of one of the input bodies by the edge it lies on
/// and the curve parameter, before and after edge splitting.
#[derive(Clone, Copy, Debug)]
struct VertexKey {
    side: Side,
    edge: EdgeId,
    t: f64,
}

/// A crossing of a curve with a face boundary edge.
#[derive(Clone, Copy, Debug)]
struct Crossing {
    t_curve: f64,
    key: VertexKey,
    /// Inside the edge (not at one of its ends): the edge is split there
    /// when a cut ends at the crossing.
    inner: bool,
}

impl Crossing {
    /// The edge split this crossing needs, if it is inside its edge.
    fn split(&self) -> Option<SplitEvent> {
        self.inner.then_some(SplitEvent {
            side: self.key.side,
            edge: self.key.edge,
            t: self.key.t,
        })
    }
}

/// A piece of an intersection curve lying inside both faces.
#[derive(Clone, Debug)]
struct Cut {
    curve: Curve3,
    interval: Interval,
    /// Parameter-space images on the A face and the B face.
    pc: [Curve2; 2],
    faces: [FaceId; 2],
    /// Boundary vertices at the piece ends, when the ends came from a
    /// boundary crossing.
    keys: [Option<VertexKey>; 2],
    /// The one side whose face the cut splits, when it runs along the
    /// other face's boundary (a plane through an edge of a box): that
    /// side's face is bounded there already.
    only: Option<Side>,
}

/// A piece of one body's edge lying on a coincident face of the other body.
#[derive(Clone, Debug)]
struct Imprint {
    side: Side,
    edge: EdgeId,
    interval: Interval,
    target_face: FaceId,
    pcurve: Curve2,
}

#[derive(Clone, Copy, Debug)]
struct SplitEvent {
    side: Side,
    edge: EdgeId,
    t: f64,
}

/// Reference to an edge of the result during assembly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum EdgeRef {
    Original(Side, EdgeId),
    Cut(usize),
}

#[derive(Clone, Debug)]
struct NewCoedge {
    edge: EdgeRef,
    forward: bool,
    pcurve: Curve2,
}

#[derive(Clone, Debug)]
struct NewFace {
    side: Side,
    surface: Surface,
    same_sense: bool,
    name: TopoName,
    /// Loops: outer first.
    loops: Vec<Vec<NewCoedge>>,
    test_point: Point3,
    source: FaceId,
    /// Loops come from region extraction (counter-clockwise in parameter
    /// space) rather than from the original face.
    from_regions: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Inside,
    Outside,
    SharedSame,
    SharedOpposite,
}

struct Work {
    body: Body,
    cache: TessCache,
    face_bbox: HashMap<FaceId, Aabb3>,
    /// The parameter-space box of every coedge's pcurve: a curve crossing a
    /// face is tested only against the boundary pieces near it (a plate's
    /// face with hundreds of holes has thousands of them).
    pc_box: HashMap<CoedgeId, cad_math::Aabb2>,
    /// The box of every edge: an edge apart from a coincident face cannot
    /// imprint on it.
    edge_box: HashMap<EdgeId, Aabb3>,
}

impl Work {
    /// The body and its tessellation cache without the face boxes: what
    /// classification needs of an input before its edges are split.
    fn unsplit(&self) -> Work {
        Work {
            body: self.body.clone(),
            cache: self.cache.clone(),
            face_bbox: HashMap::new(),
            pc_box: HashMap::new(),
            edge_box: HashMap::new(),
        }
    }
}

fn prepare(body: &Body, tess: &TessTol) -> Work {
    // The edge polylines and face loops, without triangulating the faces
    // (the boolean never uses the triangles; a face with hundreds of holes
    // took seconds to triangulate).
    let cache = cad_brep::tess::tess_cache(body, tess);
    // Each face's box: its boundary points (a planar face lies within
    // them), and for a curved face the surface over the loops' parameter
    // box too; padded by the polylines' chord.
    let face_bbox: HashMap<FaceId, Aabb3> = body
        .faces
        .ids()
        .into_par_iter()
        .map(|fid| {
            let f = &body.faces[fid];
            let mut b = Aabb3::EMPTY;
            if let Some(loops) = cache.faces.get(&fid) {
                for uv in loops.loops.iter().flatten() {
                    b.add_point(f.surface.eval(uv.x, uv.y));
                }
                let r = loops.outer_bbox();
                if !matches!(f.surface, Surface::Plane(_)) && !r.is_empty() {
                    b = b.union(&f.surface.bbox(
                        Interval::new(r.min.x, r.max.x),
                        Interval::new(r.min.y, r.max.y),
                    ));
                }
            }
            (fid, b.expanded(tess.chord * 2.0))
        })
        .collect();
    let pc_box = body
        .coedges
        .iter()
        .map(|(c, ce)| (c, ce.pcurve.bbox(body.edges[ce.edge].interval)))
        .collect();
    let edge_box = body
        .edges
        .iter()
        .filter(|(_, e)| !e.degenerate)
        .map(|(id, e)| (id, e.curve.bbox(e.interval)))
        .collect();
    Work {
        body: body.clone(),
        cache,
        face_bbox,
        pc_box,
        edge_box,
    }
}

/// Parameter-space epsilon equivalent to the linear tolerance on a face.
fn uv_eps(surface: &Surface, loops: &FaceUvLoops, tol: &Tolerance) -> f64 {
    let bb = loops.outer_bbox();
    let c = if bb.is_empty() {
        Vec2::ZERO
    } else {
        bb.center()
    };
    let d = surface.derivs(c.x, c.y);
    let m = d.du.length().max(d.dv.length()).max(1e-9);
    tol.linear * 10.0 / m
}

/// Shifts a pcurve by whole periods so that it overlaps the face's loops.
fn normalise_branch(
    pc: Curve2,
    interval: Interval,
    surface: &Surface,
    loops: &FaceUvLoops,
) -> Curve2 {
    let bb = loops.outer_bbox();
    if bb.is_empty() {
        return pc;
    }
    let mid = pc.eval(interval.mid());
    let mut shift = Vec2::ZERO;
    if let Some(p) = surface.period_u()
        && (mid.x < bb.min.x || mid.x > bb.max.x)
    {
        let target = bb.center().x;
        shift.x = ((target - mid.x) / p).round() * p;
    }
    if let Some(p) = surface.period_v()
        && (mid.y < bb.min.y || mid.y > bb.max.y)
    {
        let target = bb.center().y;
        shift.y = ((target - mid.y) / p).round() * p;
    }
    if shift == Vec2::ZERO {
        pc
    } else {
        pc.transformed(&DAffine2::from_translation(shift))
    }
}

/// Finds where a curve (given by its pcurve on `face`) crosses the face's
/// boundary edges. A crossing inside an edge splits it only where a cut
/// ends ([`Crossing::split`]): where the curve crosses the boundary
/// outside the other face nothing ends, and splitting there left stray
/// vertices on the edge that a later cut near them could not join.
fn boundary_crossings(
    work: &Work,
    side: Side,
    face: FaceId,
    pc: &Curve2,
    interval: Interval,
    eps: f64,
    tol: &Tolerance,
) -> Vec<Crossing> {
    let body = &work.body;
    let mut out = Vec::new();
    let tol_uv = Tolerance {
        linear: eps,
        ..*tol
    };
    // Boundary pieces whose box is apart from the curve's cannot meet it.
    let near = pc.bbox(interval).expanded(eps * 4.0 + 1e-12);
    for c in body.face_coedges(face) {
        let ce = &body.coedges[c];
        let e = &body.edges[ce.edge];
        if e.degenerate {
            continue;
        }
        if work
            .pc_box
            .get(&c)
            .is_some_and(|b| !b.intersects(&near, 0.0))
        {
            continue;
        }
        for hit in curve_curve(pc, interval, &ce.pcurve, e.interval, &tol_uv) {
            // A curve running along the boundary is an overlap, not a
            // crossing: it is handled by containment, never by splitting.
            let tc = pc.tangent(hit.ta);
            let te = ce.pcurve.tangent(hit.tb);
            if tc.perp_dot(te).abs() < 0.05 && tc.length() > 0.0 && te.length() > 0.0 {
                continue;
            }
            let span = e.interval.length().max(1e-300);
            let inner =
                (hit.tb - e.interval.t0) > 1e-7 * span && (e.interval.t1 - hit.tb) > 1e-7 * span;
            let t_edge = if inner {
                hit.tb
            } else if (hit.tb - e.interval.t0).abs() <= (hit.tb - e.interval.t1).abs() {
                e.interval.t0
            } else {
                e.interval.t1
            };
            out.push(Crossing {
                t_curve: hit.ta,
                key: VertexKey {
                    side,
                    edge: ce.edge,
                    t: t_edge,
                },
                inner,
            });
        }
    }
    out
}

/// The crossing nearest to a curve parameter, if within `eps`.
fn crossing_at(crossings: &[Crossing], t: f64, eps: f64) -> Option<usize> {
    crossings
        .iter()
        .enumerate()
        .filter(|(_, c)| (c.t_curve - t).abs() <= eps)
        .min_by(|(_, a), (_, b)| {
            (a.t_curve - t)
                .abs()
                .partial_cmp(&(b.t_curve - t).abs())
                .unwrap()
        })
        .map(|(k, _)| k)
}

/// Sub-intervals of `interval` split at `params`, with midpoints.
fn sub_intervals(interval: Interval, mut params: Vec<f64>, min_len: f64) -> Vec<Interval> {
    params.push(interval.t0);
    params.push(interval.t1);
    params.retain(|t| t.is_finite());
    params.sort_by(|a, b| a.partial_cmp(b).unwrap());
    params.dedup_by(|a, b| (*a - *b).abs() <= min_len);
    params
        .windows(2)
        .map(|w| Interval::raw(w[0], w[1]))
        .filter(|iv| iv.length() > min_len)
        .collect()
}

struct PairResult {
    cuts: Vec<Cut>,
    imprints: Vec<Imprint>,
    splits: Vec<SplitEvent>,
    coincident: Option<(FaceId, FaceId)>,
    /// Pairs of keys that denote the same point (a source edge crossing a
    /// target edge on a coincident face).
    aliases: Vec<(VertexKey, VertexKey)>,
}

fn intersect_pair(
    wa: &Work,
    wb: &Work,
    fa: FaceId,
    fb: FaceId,
    tol: &Tolerance,
    loose_r: f64,
) -> PairResult {
    let mut out = PairResult {
        cuts: vec![],
        imprints: vec![],
        splits: vec![],
        coincident: None,
        aliases: vec![],
    };
    let face_a = &wa.body.faces[fa];
    let face_b = &wb.body.faces[fb];
    let la = &wa.cache.faces[&fa];
    let lb = &wb.cache.faces[&fb];
    let ba = la.outer_bbox();
    let bb = lb.outer_bbox();
    if ba.is_empty() || bb.is_empty() {
        return out;
    }
    let ra = seed_rect(&face_a.surface, &ba);
    let rb = seed_rect(&face_b.surface, &bb);
    let fit_tol = (tol.linear * 10.0).max(1e-6);
    let res = surface_surface(&face_a.surface, &ra, &face_b.surface, &rb, tol, fit_tol);
    let eps_a = uv_eps(&face_a.surface, la, tol);
    let eps_b = uv_eps(&face_b.surface, lb, tol);
    if res.coincident {
        out.coincident = Some((fa, fb));
        // Imprint A's edges on B and B's edges on A.
        for (side, src, dst, src_face, dst_face, dst_loops, dst_eps) in [
            (Side::A, wa, wb, fa, fb, lb, eps_b),
            (Side::B, wb, wa, fb, fa, la, eps_a),
        ] {
            let dst_surface = &dst.body.faces[dst_face].surface;
            let dst_box = dst
                .face_bbox
                .get(&dst_face)
                .map(|b| b.expanded(tol.linear * 100.0));
            for c in src.body.face_coedges(src_face) {
                let ce = &src.body.coedges[c];
                let e = &src.body.edges[ce.edge];
                if e.degenerate {
                    continue;
                }
                // An edge apart from the other face neither imprints on it
                // nor crosses its boundary (a plate's face has hundreds of
                // hole edges; a ring touching it meets one).
                if let (Some(db), Some(eb)) = (&dst_box, src.edge_box.get(&ce.edge))
                    && !eb.intersects(db, 0.0)
                {
                    continue;
                }
                let pc = fit_pcurve(&e.curve, e.interval, dst_surface, tol, fit_tol, None);
                let pc = normalise_branch(pc, e.interval, dst_surface, dst_loops);
                let crossings =
                    boundary_crossings(dst, side.other(), dst_face, &pc, e.interval, dst_eps, tol);
                let splits_dst: Vec<SplitEvent> =
                    crossings.iter().filter_map(Crossing::split).collect();
                // Crossings also split the source edge, and the two split
                // vertices are the same point.
                let span = e.interval.length().max(1e-300);
                let mut params = Vec::new();
                for c in &crossings {
                    let t = c.t_curve;
                    let t_src =
                        if (t - e.interval.t0) > 1e-7 * span && (e.interval.t1 - t) > 1e-7 * span {
                            out.splits.push(SplitEvent {
                                side,
                                edge: ce.edge,
                                t,
                            });
                            t
                        } else if (t - e.interval.t0).abs() <= (t - e.interval.t1).abs() {
                            e.interval.t0
                        } else {
                            e.interval.t1
                        };
                    out.aliases.push((
                        VertexKey {
                            side,
                            edge: ce.edge,
                            t: t_src,
                        },
                        c.key,
                    ));
                    params.push(t);
                }
                out.splits.extend(splits_dst);
                let min_len = 1e-7 * e.interval.length().max(1.0);
                for iv in sub_intervals(e.interval, params, min_len) {
                    let mid = pc.eval(iv.mid());
                    if dst_loops.contains(mid, dst_eps) == UvContainment::Inside {
                        out.imprints.push(Imprint {
                            side,
                            edge: ce.edge,
                            interval: iv,
                            target_face: dst_face,
                            pcurve: pc.clone(),
                        });
                    }
                }
            }
        }
        return out;
    }
    for sc in res.curves {
        let pc_a = normalise_branch(sc.pc_a, sc.interval, &face_a.surface, la);
        let pc_b = normalise_branch(sc.pc_b, sc.interval, &face_b.surface, lb);
        let mut crossings = boundary_crossings(wa, Side::A, fa, &pc_a, sc.interval, eps_a, tol);
        crossings.extend(boundary_crossings(
            wb,
            Side::B,
            fb,
            &pc_b,
            sc.interval,
            eps_b,
            tol,
        ));
        // Crossings closer than the slop radius denote one point: keep a
        // representative parameter and alias the split vertices.
        crossings.sort_by(|x, y| x.t_curve.partial_cmp(&y.t_curve).unwrap());
        let mut reps: Vec<Crossing> = Vec::new();
        // The crossings each representative stands for (itself first).
        let mut members: Vec<Vec<Crossing>> = Vec::new();
        for c in &crossings {
            match reps.last() {
                Some(r)
                    if sc.curve.eval(r.t_curve).distance(sc.curve.eval(c.t_curve)) <= loose_r =>
                {
                    members.last_mut().unwrap().push(*c);
                }
                _ => {
                    reps.push(*c);
                    members.push(vec![*c]);
                }
            }
        }
        let crossings = reps;
        // The representatives a kept cut ends at: only their edges split.
        let mut used = vec![false; crossings.len()];
        let params: Vec<f64> = crossings.iter().map(|c| c.t_curve).collect();
        let min_len = 1e-7 * sc.interval.length().max(1.0);
        for iv in sub_intervals(sc.interval, params, min_len) {
            // Skip pieces shorter than the slop radius: their ends merge.
            if sc.curve.length(iv) <= loose_r * 2.0 {
                continue;
            }
            let ma = pc_a.eval(iv.mid());
            let mb = pc_b.eval(iv.mid());
            // Along a boundary only where the faces cross at an angle: a
            // tangent curve near a boundary is the slop of a blend.
            let crossing = || {
                let na = face_a.surface.normal(ma.x, ma.y);
                let nb = face_b.surface.normal(mb.x, mb.y);
                na.cross(nb).length() > 0.2
            };
            let only = match (la.contains(ma, eps_a), lb.contains(mb, eps_b)) {
                (UvContainment::Inside, UvContainment::Inside) => Some(None),
                (UvContainment::Boundary, UvContainment::Inside) if crossing() => {
                    Some(Some(Side::B))
                }
                (UvContainment::Inside, UvContainment::Boundary) if crossing() => {
                    Some(Some(Side::A))
                }
                _ => None,
            };
            if let Some(only) = only {
                let ends = [
                    crossing_at(&crossings, iv.t0, min_len * 2.0),
                    crossing_at(&crossings, iv.t1, min_len * 2.0),
                ];
                for k in ends.into_iter().flatten() {
                    used[k] = true;
                }
                let keys = ends.map(|k| k.map(|k| crossings[k].key));
                // Each piece is brought into the face's own period range.
                let pa = normalise_branch(pc_a.clone(), iv, &face_a.surface, la);
                let pb = normalise_branch(pc_b.clone(), iv, &face_b.surface, lb);
                out.cuts.push(Cut {
                    curve: sc.curve.clone(),
                    interval: iv,
                    pc: [pa, pb],
                    faces: [fa, fb],
                    keys,
                    only,
                });
            }
        }
        for (k, group) in members.iter().enumerate() {
            if !used[k] {
                continue;
            }
            out.splits.extend(group.iter().filter_map(Crossing::split));
            out.aliases
                .extend(group[1..].iter().map(|c| (group[0].key, c.key)));
        }
    }
    out
}

/// Parameter rectangle used to seed the intersection of a face: the loop
/// bounds expanded slightly, but never beyond one period of a periodic
/// surface so that marching chains cannot overlap themselves.
fn seed_rect(surface: &Surface, bb: &cad_math::Aabb2) -> UvRect {
    let margin = bb.diagonal() * 0.02 + 1e-6;
    let axis = |lo: f64, hi: f64, period: Option<f64>| -> Interval {
        let (mut a, mut b) = (lo - margin, hi + margin);
        if let Some(p) = period {
            let span = hi - lo;
            if span >= p - 1e-9 {
                return Interval::new(lo, hi);
            }
            let excess = (b - a) - p;
            if excess > 0.0 {
                a += excess / 2.0;
                b -= excess / 2.0;
            }
        }
        Interval::new(a, b)
    };
    UvRect::new(
        axis(bb.min.x, bb.max.x, surface.period_u()),
        axis(bb.min.y, bb.max.y, surface.period_v()),
    )
}

/// Splits edges at the recorded parameters; returns, per original edge, the
/// ordered list of piece edges. Parameters closer than `loose_r` (in
/// space) are clustered into one split, and splits that close to an edge
/// end are dropped, which absorbs the positional slop of tangential
/// intersections.
fn apply_splits(
    body: &mut Body,
    events: &[SplitEvent],
    feature: u32,
    loose_r: f64,
) -> HashMap<EdgeId, Vec<EdgeId>> {
    let mut by_edge: HashMap<EdgeId, Vec<f64>> = HashMap::new();
    for ev in events {
        by_edge.entry(ev.edge).or_default().push(ev.t);
    }
    let mut pieces: HashMap<EdgeId, Vec<EdgeId>> = HashMap::new();
    for (edge, mut ts) in by_edge {
        let (iv, curve) = {
            let e = &body.edges[edge];
            (e.interval, e.curve.clone())
        };
        ts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        // Cluster by spatial distance along the edge.
        let mut clusters: Vec<Vec<f64>> = Vec::new();
        for t in ts {
            match clusters.last_mut() {
                Some(c) if curve.eval(*c.last().unwrap()).distance(curve.eval(t)) <= loose_r => {
                    c.push(t)
                }
                _ => clusters.push(vec![t]),
            }
        }
        let p0 = curve.eval(iv.t0);
        let p1 = curve.eval(iv.t1);
        let mut chain = vec![edge];
        let mut current = edge;
        let mut k = 0u32;
        for c in clusters {
            let t = c.iter().sum::<f64>() / c.len() as f64;
            let p = curve.eval(t);
            if p.distance(p0) <= loose_r || p.distance(p1) <= loose_r {
                continue;
            }
            if t <= body.edges[current].interval.t0 || t >= iv.t1 {
                continue;
            }
            let name_v = TopoName::derived(
                feature,
                "splitv",
                &[body.edges[edge].name, TopoName::new(0, k as u64)],
            );
            let name_e = body.edges[edge].name.split(feature, k + 1);
            let (_, e2) = body.split_edge(current, t, name_v, name_e);
            chain.push(e2);
            current = e2;
            k += 1;
        }
        pieces.insert(edge, chain);
    }
    pieces
}

/// Finds the piece of a split edge containing a sub-interval.
fn piece_for(
    body: &Body,
    pieces: &HashMap<EdgeId, Vec<EdgeId>>,
    edge: EdgeId,
    iv: Interval,
) -> EdgeId {
    match pieces.get(&edge) {
        None => edge,
        Some(chain) => {
            let m = iv.mid();
            chain
                .iter()
                .copied()
                .find(|&e| body.edges[e].interval.contains(m, 1e-9))
                .unwrap_or(edge)
        }
    }
}

/// Vertex of a (split) body at a key.
fn resolve_key(body: &Body, pieces: &HashMap<EdgeId, Vec<EdgeId>>, key: &VertexKey) -> VertexId {
    let chain: Vec<EdgeId> = pieces
        .get(&key.edge)
        .cloned()
        .unwrap_or_else(|| vec![key.edge]);
    let mut best: Option<(f64, VertexId)> = None;
    for e in chain {
        let edge = &body.edges[e];
        for (t, v) in [(edge.interval.t0, edge.start), (edge.interval.t1, edge.end)] {
            let d = (t - key.t).abs();
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, v));
            }
        }
    }
    best.map(|b| b.1).expect("edge has vertices")
}

enum Tag {
    Boundary(CoedgeId),
    Cut(usize),
    Imprint(usize),
}

/// Splits one face into regions and produces the new faces.
fn split_face(
    work: &Work,
    side: Side,
    face: FaceId,
    cuts: &[Cut],
    cut_ids: &[usize],
    imprints: &[Imprint],
    imprint_ids: &[usize],
    pieces: &HashMap<EdgeId, Vec<EdgeId>>,
    other_pieces: &HashMap<EdgeId, Vec<EdgeId>>,
    other_body: &Body,
    tol: &Tolerance,
    feature: u32,
    loose_r: f64,
) -> Vec<NewFace> {
    let body = &work.body;
    let f = &body.faces[face];
    let loops = &work.cache.faces[&face];
    let eps = uv_eps(&f.surface, loops, tol);
    let mut tags: Vec<Tag> = Vec::new();
    let mut pcs: Vec<Piece2> = Vec::new();
    for c in body.face_coedges(face) {
        let ce = &body.coedges[c];
        let e = &body.edges[ce.edge];
        tags.push(Tag::Boundary(c));
        pcs.push(Piece2 {
            curve: ce.pcurve.clone(),
            interval: e.interval,
            tag: tags.len() - 1,
        });
    }
    for &ci in cut_ids {
        let cut = &cuts[ci];
        tags.push(Tag::Cut(ci));
        pcs.push(Piece2 {
            curve: cut.pc[side.idx()].clone(),
            interval: cut.interval,
            tag: tags.len() - 1,
        });
    }
    for &ii in imprint_ids {
        let im = &imprints[ii];
        tags.push(Tag::Imprint(ii));
        let tag = tags.len() - 1;
        // The source edge may have been split: one graph piece per edge piece.
        let chain: Vec<EdgeId> = other_pieces
            .get(&im.edge)
            .cloned()
            .unwrap_or_else(|| vec![im.edge]);
        for e in chain {
            let eiv = other_body.edges[e].interval;
            if let Some(iv) = eiv.intersect(&im.interval)
                && iv.length() > 1e-9 * im.interval.length().max(1.0)
            {
                pcs.push(Piece2 {
                    curve: im.pcurve.clone(),
                    interval: iv,
                    tag,
                });
            }
        }
    }
    let tol_uv = Tolerance {
        linear: eps,
        ..*tol
    };
    let loose_uv = {
        let bb = loops.outer_bbox();
        let c = if bb.is_empty() {
            Vec2::ZERO
        } else {
            bb.center()
        };
        let d = f.surface.derivs(c.x, c.y);
        let m = d.du.length().max(d.dv.length()).max(1e-9);
        loose_r / m
    };
    let opts = RegionOptions {
        split_intersections: false,
        merge_tol: (eps * 20.0).max(loose_uv),
        tess: TessTol {
            chord: eps * 5.0,
            angle: 10f64.to_radians(),
            max_len: 0.0,
        },
    };
    let regions = extract_regions(&pcs, &tol_uv, &opts);
    let mut out = Vec::new();
    let to_coedge = |seg: &cad_geom::region::SegRef| -> NewCoedge {
        let piece = &regions.pieces[seg.piece];
        let forward = !seg.reversed;
        match tags[piece.tag] {
            Tag::Boundary(c) => {
                let ce = &body.coedges[c];
                let e = piece_for(body, pieces, ce.edge, piece.interval);
                NewCoedge {
                    edge: EdgeRef::Original(side, e),
                    forward,
                    pcurve: ce.pcurve.clone(),
                }
            }
            Tag::Cut(ci) => NewCoedge {
                edge: EdgeRef::Cut(ci),
                forward,
                pcurve: cuts[ci].pc[side.idx()].clone(),
            },
            Tag::Imprint(ii) => {
                let im = &imprints[ii];
                let e = piece_for(other_body, other_pieces, im.edge, piece.interval);
                NewCoedge {
                    edge: EdgeRef::Original(side.other(), e),
                    forward,
                    pcurve: im.pcurve.clone(),
                }
            }
        }
    };
    let sliver = loose_uv * loose_uv * 4.0;
    for (k, r) in regions.regions.iter().enumerate() {
        if r.area.abs() < sliver {
            continue;
        }
        // The arrangement also bounds the face's own holes: those regions
        // are not part of the face.
        if loops.contains(r.interior_point, eps) == cad_brep::tess::UvContainment::Outside {
            continue;
        }
        let mut lps: Vec<Vec<NewCoedge>> = Vec::new();
        lps.push(r.outer.iter().map(&to_coedge).collect());
        for h in &r.holes {
            lps.push(h.iter().map(&to_coedge).collect());
        }
        let ip = r.interior_point;
        out.push(NewFace {
            side,
            surface: f.surface.clone(),
            same_sense: f.same_sense,
            name: if regions.regions.len() == 1 {
                f.name
            } else {
                f.name.split(feature, k as u32)
            },
            loops: lps,
            test_point: f.surface.eval(ip.x, ip.y),
            source: face,
            from_regions: true,
        });
    }
    out
}

/// Copies an unsplit face.
fn copy_face(
    work: &Work,
    side: Side,
    face: FaceId,
    pieces: &HashMap<EdgeId, Vec<EdgeId>>,
) -> NewFace {
    let body = &work.body;
    let f = &body.faces[face];
    let loops = &work.cache.faces[&face];
    let mut lps = Vec::new();
    for &l in &f.loops {
        let mut cs = Vec::new();
        for &c in &body.loops[l].coedges {
            let ce = &body.coedges[c];
            let _ = pieces;
            cs.push(NewCoedge {
                edge: EdgeRef::Original(side, ce.edge),
                forward: ce.forward,
                pcurve: ce.pcurve.clone(),
            });
        }
        lps.push(cs);
    }
    let ip = if loops.loops.is_empty() {
        Vec2::ZERO
    } else {
        interior_point(&loops.loops[0], &loops.loops[1..])
    };
    NewFace {
        side,
        surface: f.surface.clone(),
        same_sense: f.same_sense,
        name: f.name,
        loops: lps,
        test_point: f.surface.eval(ip.x, ip.y),
        source: face,
        from_regions: false,
    }
}

/// Performs a boolean operation between two solid bodies.
pub fn boolean(a: &Body, b: &Body, op: BoolOp, feature: u32) -> ModelResult<Body> {
    let mut merged = false;
    let mut out = run(a, b, op, None, feature, Some(&mut merged))?;
    // Keeping touched faces whole must not open the body; should it, the
    // pieces are kept as they are. Only then: a result open for another
    // reason would come out the same again.
    let open = out
        .edges
        .iter()
        .any(|(_, e)| !e.degenerate && e.coedges.len() == 1);
    #[cfg(test)]
    let open = open || hooks::FORCE_OPEN.with(std::cell::Cell::get);
    if merged && open && !(a.is_sheet() || b.is_sheet()) {
        #[cfg(test)]
        hooks::RERUNS.with(|r| r.set(r.get() + 1));
        out = run(a, b, op, None, feature, None)?;
    }
    // Faces of the two bodies that lie on one surface become one
    // (see `docs/kernel.md`, "Face merging").
    if !(a.is_sheet() || b.is_sheet()) {
        crate::merge::merge_faces(&mut out);
    }
    Ok(out)
}

/// The groups of `bodies` whose boxes touch (transitively), each in input
/// order, the groups ordered by their first body.
fn overlapping_groups(bodies: &[Body]) -> Vec<Vec<usize>> {
    let n = bodies.len();
    let boxes: Vec<Aabb3> = bodies.iter().map(Body::bbox).collect();
    let tol = bodies.first().map_or(1e-6, |b| b.tol.linear) * 10.0;
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    for i in 0..n {
        for j in i + 1..n {
            if boxes[i].intersects(&boxes[j], tol) {
                let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                if a != b {
                    parent[a.max(b)] = a.min(b);
                }
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut slot: HashMap<usize, usize> = HashMap::new();
    for i in 0..n {
        let r = find(&mut parent, i);
        let g = *slot.entry(r).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[g].push(i);
    }
    groups
}

/// Unites `bodies` into one body. Bodies whose boxes do not touch are put
/// together as they are; each group of touching bodies is united pairwise
/// in a balanced tree, the pairs of a level in parallel. The tree is fixed
/// by the input order, so the result is the same for any thread count;
/// it is the union a chain of [`boolean`] calls makes, at O(n log n)
/// rather than O(n²) faces for a row of copies.
pub fn union_all(bodies: Vec<Body>, feature: u32) -> ModelResult<Body> {
    if bodies.is_empty() {
        return Ok(Body::new());
    }
    if bodies.iter().any(Body::is_mesh) {
        return Err(ModelError::MeshBody);
    }
    let tol = bodies[0].tol;
    let groups = overlapping_groups(&bodies);
    let mut slots: Vec<Option<Body>> = bodies.into_iter().map(Some).collect();
    let mut united: Vec<Body> = Vec::with_capacity(groups.len());
    for g in &groups {
        let mut level: Vec<Body> = g.iter().map(|&i| slots[i].take().unwrap()).collect();
        while level.len() > 1 {
            let pairs: Vec<(Body, Option<Body>)> = {
                let mut it = level.into_iter();
                let mut out = Vec::new();
                while let Some(a) = it.next() {
                    out.push((a, it.next()));
                }
                out
            };
            level = pairs
                .into_par_iter()
                .map(|(a, b)| match b {
                    Some(b) => boolean(&a, &b, BoolOp::Union, feature),
                    None => Ok(a),
                })
                .collect::<ModelResult<Vec<Body>>>()?;
        }
        united.extend(level);
    }
    let mut out = Body {
        tol,
        ..Default::default()
    };
    for b in united {
        out.absorb(b);
    }
    Ok(out)
}

/// Imprint (Split Face): `a` with its faces split where `tool`'s faces
/// cross them; only `faces` (all when `None`) are split, the others keep
/// their shape (an edge of theirs may gain a vertex). Nothing of `tool`
/// is kept.
pub fn imprint(a: &Body, tool: &Body, faces: Option<&[FaceId]>, feature: u32) -> ModelResult<Body> {
    run(a, tool, BoolOp::Union, Some(faces), feature, None)
}

/// The boolean pipeline; `imprint` set keeps every piece of `a` and none
/// of `b`. With `whole`, faces the other body only touched stay whole, and
/// `whole` is set when one did.
fn run(
    a: &Body,
    b: &Body,
    op: BoolOp,
    imprint: Option<Option<&[FaceId]>>,
    feature: u32,
    whole: Option<&mut bool>,
) -> ModelResult<Body> {
    if a.is_mesh() || b.is_mesh() {
        return Err(ModelError::MeshBody);
    }
    let tol = a.tol;
    if imprint.is_some()
        && (a.is_empty() || b.is_empty() || !a.bbox().intersects(&b.bbox(), tol.linear))
    {
        return Ok(a.clone());
    }
    if a.is_empty() || b.is_empty() {
        return match op {
            BoolOp::Union => Ok(if a.is_empty() { b.clone() } else { a.clone() }),
            BoolOp::Subtract => Ok(a.clone()),
            BoolOp::Intersect => Ok(Body::new()),
        };
    }
    let tess = TessTol {
        chord: tol.linear * 100.0,
        angle: 10f64.to_radians(),
        max_len: 0.0,
    };
    // The two inputs are tessellated independently (in parallel; each
    // result is the same whatever the thread count).
    let (mut wa, mut wb) = rayon::join(|| prepare(a, &tess), || prepare(b, &tess));
    // Positional slop allowed for intersection points: near tangencies a
    // point within `tol` of both surfaces can slide by about sqrt(tol·R),
    // R the largest radius of curvature involved (the model's size for
    // cones and free-form faces). Planes have no tangencies to slide
    // along, so planar bodies keep only a small slop and thin overlaps
    // between them survive.
    let size = a.bbox().union(&b.bbox()).diagonal().max(1.0);
    let radius = a
        .faces
        .iter()
        .chain(b.faces.iter())
        .map(|(_, f)| match &f.surface {
            Surface::Plane(_) => 0.0,
            Surface::Cylinder(c) => c.radius,
            Surface::Sphere(s) => s.radius,
            Surface::Torus(t) => t.major + t.minor,
            _ => size,
        })
        .fold(0.0, f64::max)
        .min(size);
    let loose_r = ((tol.linear * radius).sqrt() * 3.0).max(tol.linear * 100.0);
    let original_vertices: [std::collections::HashSet<VertexId>; 2] = [
        a.vertices.iter().map(|(id, _)| id).collect(),
        b.vertices.iter().map(|(id, _)| id).collect(),
    ];
    // Quick reject.
    if !a.bbox().intersects(&b.bbox(), tol.linear) {
        return Ok(match op {
            BoolOp::Union => {
                let mut r = a.clone();
                r.absorb(b.clone());
                r
            }
            BoolOp::Subtract => a.clone(),
            BoolOp::Intersect => Body::new(),
        });
    }
    // 1. Face pairs (parallel).
    let pairs: Vec<(FaceId, FaceId)> = wa
        .body
        .faces
        .iter()
        .flat_map(|(fa, _)| wb.body.faces.iter().map(move |(fb, _)| (fa, fb)))
        .filter(
            |(fa, fb)| match (wa.face_bbox.get(fa), wb.face_bbox.get(fb)) {
                (Some(x), Some(y)) => x.intersects(y, tol.linear * 10.0),
                _ => false,
            },
        )
        .collect();
    let results: Vec<PairResult> = pairs
        .par_iter()
        .map(|&(fa, fb)| intersect_pair(&wa, &wb, fa, fb, &tol, loose_r))
        .collect();
    let mut cuts: Vec<Cut> = Vec::new();
    let mut imprints: Vec<Imprint> = Vec::new();
    let mut splits: Vec<SplitEvent> = Vec::new();
    let mut coincident: Vec<(FaceId, FaceId)> = Vec::new();
    let mut aliases: Vec<(VertexKey, VertexKey)> = Vec::new();
    for r in results {
        cuts.extend(r.cuts);
        imprints.extend(r.imprints);
        splits.extend(r.splits);
        coincident.extend(r.coincident);
        aliases.extend(r.aliases);
    }
    let mut touching_only = false;
    if cuts.is_empty() && imprints.is_empty() {
        if imprint.is_some() {
            return Ok(a.clone());
        }
        // No boundary interaction: containment decides. Bodies that
        // touch along whole faces (two boxes side by side: their
        // coincident faces imprint nothing on each other) go on through
        // the pipeline, which drops the shared faces and glues the rest.
        if coincident.is_empty() {
            return no_intersection_result(a, b, &wa, &wb, op);
        }
        touching_only = true;
    }
    // A curve along an edge of one body comes from both faces at the edge:
    // the other body's face takes it once, and not at all where that edge
    // is imprinted on it already (coincident faces).
    let imprinted: Vec<(Side, FaceId, &Curve3, Interval)> = imprints
        .iter()
        .map(|im| {
            let e = &[&wa, &wb][im.side.idx()].body.edges[im.edge];
            (im.side.other(), im.target_face, &e.curve, im.interval)
        })
        .collect();
    dedup_boundary_cuts(&mut cuts, &imprinted, loose_r);
    // 1b. Cuts crossing each other inside a face are split at the crossing
    // (with the tangency-scaled tolerance so junctions are found).
    split_cuts_mutually(&mut cuts, &tol, loose_r);
    // The unsplit inputs classify the new faces (step 4): kept from the
    // preparation rather than tessellated a second time.
    let orig = [wa.unsplit(), wb.unsplit()];
    // 2. Edge splits.
    let (sa, sb): (Vec<SplitEvent>, Vec<SplitEvent>) =
        splits.iter().partition(|s| s.side == Side::A);
    let pieces_a = apply_splits(&mut wa.body, &sa, feature, loose_r);
    let pieces_b = apply_splits(&mut wb.body, &sb, feature, loose_r);
    // Faces affected.
    let mut cuts_by_face: [HashMap<FaceId, Vec<usize>>; 2] = [HashMap::new(), HashMap::new()];
    for (i, c) in cuts.iter().enumerate() {
        for side in [Side::A, Side::B] {
            if c.only.is_none_or(|s| s == side) {
                cuts_by_face[side.idx()]
                    .entry(c.faces[side.idx()])
                    .or_default()
                    .push(i);
            }
        }
    }
    let mut imprints_by_face: [HashMap<FaceId, Vec<usize>>; 2] = [HashMap::new(), HashMap::new()];
    for (i, im) in imprints.iter().enumerate() {
        imprints_by_face[im.side.other().idx()]
            .entry(im.target_face)
            .or_default()
            .push(i);
    }
    // 3. Build new faces.
    let mut new_faces: Vec<NewFace> = Vec::new();
    for (side, work, other, pieces, other_pieces) in [
        (Side::A, &wa, &wb, &pieces_a, &pieces_b),
        (Side::B, &wb, &wa, &pieces_b, &pieces_a),
    ] {
        if imprint.is_some() && side == Side::B {
            continue;
        }
        // Each face is split on its own (in parallel, kept in face order,
        // so the result does not depend on the thread count).
        let ids: Vec<FaceId> = work.body.faces.iter().map(|(fid, _)| fid).collect();
        let (cuts_here, imprints_here) = (&cuts_by_face[side.idx()], &imprints_by_face[side.idx()]);
        let (cuts, imprints) = (&cuts, &imprints);
        let built: Vec<Vec<NewFace>> = ids
            .par_iter()
            .map(|&fid| {
                let ci = cuts_here.get(&fid).cloned().unwrap_or_default();
                let ii = imprints_here.get(&fid).cloned().unwrap_or_default();
                let left_whole = match imprint {
                    Some(Some(only)) => side == Side::A && !only.contains(&fid),
                    _ => false,
                };
                if (ci.is_empty() && ii.is_empty()) || left_whole {
                    vec![copy_face(work, side, fid, pieces)]
                } else {
                    split_face(
                        work,
                        side,
                        fid,
                        cuts,
                        &ci,
                        imprints,
                        &ii,
                        pieces,
                        other_pieces,
                        &other.body,
                        &tol,
                        feature,
                        loose_r,
                    )
                }
            })
            .collect();
        for f in built {
            new_faces.extend(f);
        }
    }
    // 4. Classify.
    let classes: Vec<Class> = new_faces
        .par_iter()
        .map(|nf| {
            let other = &orig[nf.side.other().idx()];
            let class = classify_point(&other.body, &other.cache, nf.test_point);
            match class {
                PointClass::Inside => Class::Inside,
                PointClass::Outside => Class::Outside,
                PointClass::OnBoundary => {
                    // Coincident region: compare normals with the partner face.
                    let partner = coincident.iter().find_map(|&(fa, fb)| match nf.side {
                        Side::A if fa == nf.source => Some(fb),
                        Side::B if fb == nf.source => Some(fa),
                        _ => None,
                    });
                    let n_self = {
                        let (u, v) = nf.surface.closest_point(nf.test_point);
                        let n = nf.surface.normal(u, v);
                        if nf.same_sense { n } else { -n }
                    };
                    let n_other = match partner {
                        Some(pf) => {
                            let of = &other.body.faces[pf];
                            let (u, v) = of.surface.closest_point(nf.test_point);
                            let n = of.surface.normal(u, v);
                            if of.same_sense { n } else { -n }
                        }
                        None => {
                            // Nearest face of the other body.
                            let mut best: Option<(f64, Vec3)> = None;
                            for (pf, of) in other.body.faces.iter() {
                                let d = of.surface.distance(nf.test_point);
                                if best.is_none_or(|(bd, _)| d < bd) {
                                    let (u, v) = of.surface.closest_point(nf.test_point);
                                    let n = of.surface.normal(u, v);
                                    let _ = pf;
                                    best = Some((d, if of.same_sense { n } else { -n }));
                                }
                            }
                            best.map(|b| b.1).unwrap_or(n_self)
                        }
                    };
                    if n_self.dot(n_other) > 0.0 {
                        Class::SharedSame
                    } else {
                        Class::SharedOpposite
                    }
                }
            }
        })
        .collect();
    // 5. Select.
    let mut keep: Vec<(usize, bool)> = Vec::new(); // (face index, reverse?)
    for (i, nf) in new_faces.iter().enumerate() {
        let c = classes[i];
        if imprint.is_some() {
            if nf.side == Side::A {
                keep.push((i, false));
            }
            continue;
        }
        let k = match (op, nf.side, c) {
            (BoolOp::Union, _, Class::Outside) => Some(false),
            (BoolOp::Union, Side::A, Class::SharedSame) => Some(false),
            (BoolOp::Intersect, _, Class::Inside) => Some(false),
            (BoolOp::Intersect, Side::A, Class::SharedSame) => Some(false),
            (BoolOp::Subtract, Side::A, Class::Outside) => Some(false),
            (BoolOp::Subtract, Side::B, Class::Inside) => Some(true),
            (BoolOp::Subtract, Side::A, Class::SharedOpposite) => Some(false),
            _ => None,
        };
        if let Some(rev) = k {
            keep.push((i, rev));
        }
    }
    // 5b. Faces the other body only touched stay whole.
    if let Some(merged) = whole
        && imprint.is_none()
    {
        *merged = keep_whole_faces(
            &mut new_faces,
            &mut keep,
            [&wa, &wb],
            [&pieces_a, &pieces_b],
        );
    }
    // 5c. A face of which one piece stays keeps its name (a fillet trims
    // the faces at its edge; references to them must survive). Faces left
    // in several pieces keep the derived names of the pieces.
    if imprint.is_none() {
        let mut kept_pieces: HashMap<(usize, FaceId), Vec<usize>> = HashMap::new();
        for &(i, _) in &keep {
            let nf = &new_faces[i];
            if nf.from_regions {
                kept_pieces
                    .entry((nf.side.idx(), nf.source))
                    .or_default()
                    .push(i);
            }
        }
        for ((side, source), idxs) in kept_pieces {
            if let [i] = idxs[..] {
                new_faces[i].name = [&wa, &wb][side].body.faces[source].name;
            }
        }
    }
    // 6. Assemble.
    let mut result = Body {
        tol,
        dissolved: a.dissolved.iter().chain(&b.dissolved).copied().collect(),
        ..Default::default()
    };
    let merge_r = tol.linear * 10.0;
    let works = [&wa, &wb];
    let pieces_all = [&pieces_a, &pieces_b];
    // Canonical source vertex for aliased keys.
    let mut canon: HashMap<(Side, VertexId), (Side, VertexId)> = HashMap::new();
    for (k1, k2) in &aliases {
        let v1 = (
            k1.side,
            resolve_key(&works[k1.side.idx()].body, pieces_all[k1.side.idx()], k1),
        );
        let v2 = (
            k2.side,
            resolve_key(&works[k2.side.idx()].body, pieces_all[k2.side.idx()], k2),
        );
        let c1 = *canon.get(&v1).unwrap_or(&v1);
        let c2 = *canon.get(&v2).unwrap_or(&v2);
        if c1 != c2 {
            canon.insert(c2, c1);
            canon.insert(v2, c1);
            canon.insert(v1, c1);
        }
    }
    let canonical = |v: (Side, VertexId)| -> (Side, VertexId) {
        let mut c = v;
        for _ in 0..8 {
            match canon.get(&c) {
                Some(&n) if n != c => c = n,
                _ => break,
            }
        }
        c
    };
    let mut vhash: SpatialHash3<VertexId> = SpatialHash3::new(loose_r * 4.0);
    let mut vmap: HashMap<(Side, VertexId), VertexId> = HashMap::new();
    let mut vertex_for = |result: &mut Body, side: Side, vid: VertexId| -> VertexId {
        let key = canonical((side, vid));
        if let Some(&v) = vmap.get(&key) {
            return v;
        }
        let src = &works[key.0.idx()].body.vertices[key.1];
        // Split vertices carry intersection slop; original ones are exact.
        let r = if original_vertices[key.0.idx()].contains(&key.1) {
            merge_r
        } else {
            loose_r
        };
        let v = match vhash.nearest(src.point, r) {
            Some((_, v)) => v,
            None => {
                let v = result.add_vertex(src.point, src.name);
                result.vertices[v].tolerance = r.max(src.tolerance);
                vhash.insert(src.point, v);
                v
            }
        };
        vmap.insert(key, v);
        v
    };
    let mut vertex_at = |result: &mut Body,
                         p: Point3,
                         name: TopoName,
                         vhash: &mut SpatialHash3<VertexId>|
     -> VertexId {
        if let Some((_, v)) = vhash.nearest(p, loose_r) {
            return v;
        }
        let v = result.add_vertex(p, name);
        vhash.insert(p, v);
        v
    };
    // Edge of the result for each reference, with a flag telling whether
    // the stored edge runs opposite to the referenced edge's
    // parameterisation (set when merging with a geometric twin).
    let mut edge_map: HashMap<EdgeRef, (EdgeId, bool)> = HashMap::new();
    // Edges made so far by their (unordered) end vertices, in the order
    // made: the twin search looks only at edges with the same ends.
    let mut edge_geom: HashMap<(VertexId, VertexId), Vec<(VertexId, Point3, EdgeId)>> =
        HashMap::new();
    let mut get_edge = |result: &mut Body, er: EdgeRef| -> (EdgeId, bool) {
        if let Some(&e) = edge_map.get(&er) {
            return e;
        }
        let (curve, interval, name, degenerate, v0, v1) = match er {
            EdgeRef::Original(side, e) => {
                let edge = &works[side.idx()].body.edges[e];
                let v0 = vertex_for(result, side, edge.start);
                let v1 = vertex_for(result, side, edge.end);
                (
                    edge.curve.clone(),
                    edge.interval,
                    edge.name,
                    edge.degenerate,
                    v0,
                    v1,
                )
            }
            EdgeRef::Cut(ci) => {
                let c = &cuts[ci];
                let fa = &wa.body.faces[c.faces[0]].name;
                let fb = &wb.body.faces[c.faces[1]].name;
                let name =
                    TopoName::derived(feature, "cut", &[*fa, *fb, TopoName::new(0, ci as u64)]);
                let mut ends = [VertexId::from_bits(0); 2];
                for k in 0..2 {
                    let t = if k == 0 { c.interval.t0 } else { c.interval.t1 };
                    ends[k] = match c.keys[k] {
                        Some(key) => {
                            let vid = resolve_key(
                                &works[key.side.idx()].body,
                                pieces_all[key.side.idx()],
                                &key,
                            );
                            vertex_for(result, key.side, vid)
                        }
                        None => {
                            let p = c.curve.eval(t);
                            // Position-based: reuse any vertex already created nearby.
                            let mut found = None;
                            if let Some((_, v)) = vhash_lookup(result, p, loose_r) {
                                found = Some(v);
                            }
                            match found {
                                Some(v) => v,
                                None => {
                                    let nm = TopoName::derived(
                                        feature,
                                        "v",
                                        &[name, TopoName::new(0, k as u64)],
                                    );
                                    let v = result.add_vertex(p, nm);
                                    result.vertices[v].tolerance = loose_r;
                                    v
                                }
                            }
                        }
                    };
                }
                (c.curve.clone(), c.interval, name, false, ends[0], ends[1])
            }
        };
        if degenerate {
            let e = result.add_degenerate_edge(v0, interval, name);
            edge_map.insert(er, (e, false));
            return (e, false);
        }
        // Merge with a geometrically identical edge (same vertices and midpoint).
        let mid = curve.eval(interval.mid());
        let ends = if v0 <= v1 { (v0, v1) } else { (v1, v0) };
        if let Some(twins) = edge_geom.get(&ends) {
            for &(a0, m, e) in twins {
                if m.distance(mid) <= loose_r {
                    let flip = v0 != v1 && a0 == v1;
                    edge_map.insert(er, (e, flip));
                    return (e, flip);
                }
            }
        }
        let e = result.add_edge(curve, interval, v0, v1, name);
        let etol = match er {
            EdgeRef::Cut(_) => loose_r,
            EdgeRef::Original(side, oe) => works[side.idx()].body.edges[oe].tolerance,
        };
        result.edges[e].tolerance = etol.max(tol.linear);
        edge_geom.entry(ends).or_default().push((v0, mid, e));
        edge_map.insert(er, (e, false));
        (e, false)
    };
    let _ = &mut vertex_at;
    for &(i, rev) in &keep {
        let nf = &new_faces[i];
        let f = result.add_face(nf.surface.clone(), nf.same_sense, nf.name);
        for (k, lp) in nf.loops.iter().enumerate() {
            let l = result.add_loop(f, k == 0);
            for nc in lp {
                let (e, flip) = get_edge(&mut result, nc.edge);
                // Edges whose ends merged into one vertex and that are
                // shorter than the slop radius are dropped.
                {
                    let edge = &result.edges[e];
                    if edge.start == edge.end
                        && !edge.degenerate
                        && result.edge_length(e) <= loose_r * 2.0
                    {
                        continue;
                    }
                }
                // When an edge was merged with its geometric twin from the
                // other body, the traversal direction follows the stored
                // edge's parameterisation.
                let forward = nc.forward ^ flip;
                // The pcurve follows the referenced edge's parameter; a twin
                // stored under another parameterisation needs it refitted.
                let pcurve = {
                    let edge = &result.edges[e];
                    let off = (0..=4).any(|k| {
                        let t = edge.interval.lerp(k as f64 / 4.0);
                        let uv = nc.pcurve.eval(t);
                        nf.surface.eval(uv.x, uv.y).distance(edge.curve.eval(t))
                            > edge.tolerance.max(tol.linear * 10.0)
                    });
                    if off {
                        let start = edge_start_uv(nc, &works, &cuts);
                        cad_geom::pcurve::fit_pcurve_hinted(
                            &edge.curve,
                            edge.interval,
                            &nf.surface,
                            &tol,
                            tol.linear,
                            Some(start),
                            !forward,
                        )
                    } else {
                        nc.pcurve.clone()
                    }
                };
                result.add_coedge(l, e, forward, pcurve);
            }
            if nf.from_regions && !nf.same_sense {
                // Region loops come out counter-clockwise; reversed faces
                // need the opposite orientation. Copied faces keep theirs.
                reverse_loop(&mut result, l);
            }
        }
        if rev {
            result.reverse_face(f);
        }
    }
    build_shells(&mut result);
    if result.is_empty() {
        // Bodies that only touch and leave nothing (a body less its own
        // copy, the intersection of two boxes side by side) have an
        // empty result, not a failed boolean.
        if touching_only && op != BoolOp::Union {
            return Ok(result);
        }
        return Err(ModelError::Boolean("empty result".into()));
    }
    Ok(result)
}

/// A face split where the other body touched it (a boss standing on the
/// plate's bottom plane imprints its circle there) whose pieces all stay,
/// the same way round, is kept whole: the pieces are
/// replaced by the face itself. Not when an edge inside it bounds any
/// other face that stays (the face is then really divided). True when a
/// face was kept whole.
fn keep_whole_faces(
    new_faces: &mut Vec<NewFace>,
    keep: &mut Vec<(usize, bool)>,
    works: [&Work; 2],
    pieces: [&HashMap<EdgeId, Vec<EdgeId>>; 2],
) -> bool {
    let kept: HashMap<usize, bool> = keep.iter().copied().collect();
    // The pieces of each split face, in face order.
    let mut groups: std::collections::BTreeMap<(usize, FaceId), Vec<usize>> =
        std::collections::BTreeMap::new();
    for (i, nf) in new_faces.iter().enumerate() {
        if nf.from_regions {
            groups
                .entry((nf.side.idx(), nf.source))
                .or_default()
                .push(i);
        }
    }
    // How many coedges of the faces that stay run along each edge.
    let mut uses: HashMap<EdgeRef, usize> = HashMap::new();
    for &(i, _) in keep.iter() {
        for c in new_faces[i].loops.iter().flatten() {
            *uses.entry(c.edge).or_default() += 1;
        }
    }
    let mut dropped: std::collections::HashSet<usize> = std::collections::HashSet::new();
    let mut whole: Vec<(NewFace, bool)> = Vec::new();
    for ((side, source), idxs) in groups {
        if idxs.len() < 2 {
            continue;
        }
        let Some(&rev) = kept.get(&idxs[0]) else {
            continue;
        };
        if !idxs.iter().all(|i| kept.get(i) == Some(&rev)) {
            continue;
        }
        let s = if side == 0 { Side::A } else { Side::B };
        let face = copy_face(works[side], s, source, pieces[side]);
        let boundary: std::collections::HashSet<EdgeRef> =
            face.loops.iter().flatten().map(|c| c.edge).collect();
        let mut inside: HashMap<EdgeRef, usize> = HashMap::new();
        for &i in &idxs {
            for c in new_faces[i].loops.iter().flatten() {
                if !boundary.contains(&c.edge) {
                    *inside.entry(c.edge).or_default() += 1;
                }
            }
        }
        // Every edge between the pieces runs between two of them and
        // bounds nothing else that stays.
        if inside.is_empty()
            || !inside
                .iter()
                .all(|(e, n)| *n == 2 && uses.get(e) == Some(&2))
        {
            continue;
        }
        dropped.extend(idxs.iter().copied());
        whole.push((face, rev));
    }
    if whole.is_empty() {
        return false;
    }
    keep.retain(|(i, _)| !dropped.contains(i));
    for (face, rev) in whole {
        keep.push((new_faces.len(), rev));
        new_faces.push(face);
    }
    true
}

/// The `(u, v)` where a coedge's traversal starts, from its own pcurve and
/// the parameterisation of the edge it references.
fn edge_start_uv(nc: &NewCoedge, works: &[&Work; 2], cuts: &[Cut]) -> Vec2 {
    let interval = match nc.edge {
        EdgeRef::Original(side, e) => works[side.idx()].body.edges[e].interval,
        EdgeRef::Cut(ci) => cuts[ci].interval,
    };
    nc.pcurve
        .eval(if nc.forward { interval.t0 } else { interval.t1 })
}

/// Splits cut curves where they cross or touch each other.
/// Drops cuts running along a boundary that repeat another cut of the same
/// face (same ends and midpoint) or lie on an imprint on it.
fn dedup_boundary_cuts(
    cuts: &mut Vec<Cut>,
    imprinted: &[(Side, FaceId, &Curve3, Interval)],
    loose_r: f64,
) {
    let ends = |c: &Cut| {
        [
            c.curve.eval(c.interval.t0),
            c.curve.eval(c.interval.mid()),
            c.curve.eval(c.interval.t1),
        ]
    };
    let mut kept: Vec<Cut> = Vec::with_capacity(cuts.len());
    for c in cuts.drain(..) {
        let dup = c.only.is_some_and(|side| {
            let [p0, pm, p1] = ends(&c);
            let on_imprint = imprinted.iter().any(|&(s, f, curve, iv)| {
                s == side
                    && f == c.faces[side.idx()]
                    && curve.closest_point_in(pm, iv).1.distance(pm) <= loose_r
            });
            on_imprint
                || kept.iter().any(|k| {
                    k.faces[side.idx()] == c.faces[side.idx()]
                        && k.only.is_none_or(|s| s == side)
                        && {
                            let [q0, qm, q1] = ends(k);
                            pm.distance(qm) <= loose_r
                                && (p0.distance(q0) <= loose_r && p1.distance(q1) <= loose_r
                                    || p0.distance(q1) <= loose_r && p1.distance(q0) <= loose_r)
                        }
                })
        });
        if !dup {
            kept.push(c);
        }
    }
    *cuts = kept;
}

fn split_cuts_mutually(cuts: &mut Vec<Cut>, tol: &Tolerance, loose_r: f64) {
    let loose = Tolerance {
        linear: loose_r,
        ..*tol
    };
    let n = cuts.len();
    let mut params: Vec<Vec<f64>> = vec![Vec::new(); n];
    let boxes: Vec<Aabb3> = cuts
        .iter()
        .map(|c| c.curve.bbox(c.interval).expanded(loose_r))
        .collect();
    for i in 0..n {
        for j in (i + 1)..n {
            if !boxes[i].intersects(&boxes[j], 0.0) {
                continue;
            }
            let hits = cad_geom::intersect3::curve_curve(
                &cuts[i].curve,
                cuts[i].interval,
                &cuts[j].curve,
                cuts[j].interval,
                &loose,
            );
            for (ta, tb, p) in hits {
                // Only genuine crossings split: branches running together
                // near a tangency are handled by vertex merging.
                let ti = cuts[i].curve.tangent(ta);
                let tj = cuts[j].curve.tangent(tb);
                if ti.cross(tj).length() < 0.2 {
                    continue;
                }
                for (k, t) in [(i, ta), (j, tb)] {
                    let c = &cuts[k];
                    let p0 = c.curve.eval(c.interval.t0);
                    let p1 = c.curve.eval(c.interval.t1);
                    if p.distance(p0) > loose_r && p.distance(p1) > loose_r {
                        params[k].push(t);
                    }
                }
            }
        }
    }
    let mut out = Vec::with_capacity(n);
    for (i, c) in cuts.drain(..).enumerate() {
        let mut ts = std::mem::take(&mut params[i]);
        if ts.is_empty() {
            out.push(c);
            continue;
        }
        ts.sort_by(|a, b| a.partial_cmp(b).unwrap());
        // Cluster parameters closer than the slop radius.
        let mut clusters: Vec<Vec<f64>> = Vec::new();
        for t in ts {
            match clusters.last_mut() {
                Some(cl)
                    if c.curve.eval(*cl.last().unwrap()).distance(c.curve.eval(t))
                        <= loose_r * 4.0 =>
                {
                    cl.push(t)
                }
                _ => clusters.push(vec![t]),
            }
        }
        let mut bounds = vec![c.interval.t0];
        for cl in clusters {
            bounds.push(cl.iter().sum::<f64>() / cl.len() as f64);
        }
        bounds.push(c.interval.t1);
        for (k, w) in bounds.windows(2).enumerate() {
            let iv = Interval::raw(w[0], w[1]);
            if iv.length() <= 0.0 {
                continue;
            }
            let keys = [
                if k == 0 { c.keys[0] } else { None },
                if k == bounds.len() - 2 {
                    c.keys[1]
                } else {
                    None
                },
            ];
            out.push(Cut {
                curve: c.curve.clone(),
                interval: iv,
                pc: c.pc.clone(),
                faces: c.faces,
                keys,
                only: c.only,
            });
        }
    }
    *cuts = out;
}

/// Nearest existing vertex of the result within `r` (linear scan; results
/// are small compared to the intersection work).
fn vhash_lookup(result: &Body, p: Point3, r: f64) -> Option<(f64, VertexId)> {
    let mut best: Option<(f64, VertexId)> = None;
    for (id, v) in result.vertices.iter() {
        let d = v.point.distance(p);
        if d <= r && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, id));
        }
    }
    best
}

/// Result when no face boundaries interact: bodies are disjoint or nested.
/// A point just inside a closed body: under the middle of its largest
/// boundary triangle.
fn interior_probe(b: &Body) -> Option<Point3> {
    let tess = TessTol {
        chord: b.tol.linear * 100.0,
        angle: 15f64.to_radians(),
        max_len: 0.0,
    };
    let (mesh, _) = tessellate_with_cache(b, &tess);
    let mut best: Option<(f64, Point3, Vec3)> = None;
    for fm in &mesh.faces {
        for t in fm.indices.as_chunks::<3>().0 {
            let [p, q, r] = [0, 1, 2].map(|k| fm.positions[t[k] as usize]);
            let n = (q - p).cross(r - p);
            let area = n.length();
            if best.is_none_or(|(a, _, _)| area > a) {
                best = Some((area, (p + q + r) / 3.0, n / area));
            }
        }
    }
    let (area, c, n) = best?;
    let depth = (area.sqrt() * 1e-3).max(b.tol.linear * 100.0);
    Some(c - n * depth)
}

fn no_intersection_result(
    a: &Body,
    b: &Body,
    wa: &Work,
    wb: &Work,
    op: BoolOp,
) -> ModelResult<Body> {
    let pa = a
        .vertices
        .iter()
        .next()
        .map(|(_, v)| v.point)
        .unwrap_or(Vec3::ZERO);
    let pb = b
        .vertices
        .iter()
        .next()
        .map(|(_, v)| v.point)
        .unwrap_or(Vec3::ZERO);
    // A vertex on the other's boundary (coincident bodies) says nothing:
    // then a point just inside the body decides.
    let inside =
        |of: &Body, p: Point3, other: &Work| match classify_point(&other.body, &other.cache, p) {
            PointClass::Inside => true,
            PointClass::Outside => false,
            PointClass::OnBoundary => interior_probe(of).is_some_and(|q| {
                classify_point(&other.body, &other.cache, q) == PointClass::Inside
            }),
        };
    let a_in_b = inside(a, pa, wb);
    let b_in_a = inside(b, pb, wa);
    Ok(match op {
        BoolOp::Union => {
            if a_in_b {
                b.clone()
            } else if b_in_a {
                a.clone()
            } else {
                let mut r = a.clone();
                r.absorb(b.clone());
                build_shells(&mut r);
                r
            }
        }
        BoolOp::Subtract => {
            if a_in_b {
                Body::new()
            } else if b_in_a {
                let mut r = a.clone();
                let mut hole = b.clone();
                hole.reverse_all();
                r.absorb(hole);
                build_shells(&mut r);
                r
            } else {
                a.clone()
            }
        }
        BoolOp::Intersect => {
            if a_in_b {
                a.clone()
            } else if b_in_a {
                b.clone()
            } else {
                Body::new()
            }
        }
    })
}

/// Test hooks of [`boolean`]'s fallback (read on the calling thread).
#[cfg(test)]
pub(crate) mod hooks {
    use std::cell::Cell;
    thread_local! {
        /// Treat every result as open (to exercise the fallback).
        pub(crate) static FORCE_OPEN: Cell<bool> = const { Cell::new(false) };
        /// How many times the fallback ran the pipeline again.
        pub(crate) static RERUNS: Cell<usize> = const { Cell::new(0) };
    }
}

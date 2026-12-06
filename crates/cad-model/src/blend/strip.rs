//! Rounds that meet on a face they share (FIL-17): the strip of the face
//! between the contact curves of two blends. Decided from the coarse
//! stations before any construction: contacts that cross leave no room
//! for the face between them and are refused with the radius at which
//! they would just touch; contacts that coincide (the radius is the
//! inradius of a regular prism: every side face is consumed at once)
//! make the direct construction eliminate the face, so that the blends
//! meet in a shared edge and the result is a full round.

use super::chain::Chain;
use super::station::{Section, Solver, sides};
use crate::ModelResult;
use cad_brep::validate::pcurve_tolerance;
use cad_brep::{Body, EdgeId, FaceId, TopoName};
use cad_math::{Point3, Vec3};
use std::collections::{HashMap, HashSet};

/// Two blends whose contact curves cross on a shared face.
#[derive(Clone, Debug)]
pub(crate) struct Overlap {
    pub edge_a: EdgeId,
    pub edge_b: EdgeId,
    pub face: FaceId,
    /// The size at which the contacts would just touch (first-order in
    /// the size, exact for straight edges between planes).
    pub limit: f64,
}

/// Two blends whose contact curves coincide on a shared face: the strip
/// between them has no width and the face goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Coincident {
    pub edge_a: EdgeId,
    pub edge_b: EdgeId,
    pub face: FaceId,
}

/// The contact samples of one blend piece on one face: `(contact point,
/// the edge point of the same station)`.
struct Trace {
    edge: EdgeId,
    samples: Vec<(Point3, Point3)>,
}

/// The point of the polyline through `pts` nearest `p`, with the edge
/// point interpolated at the same place, and whether `p` lies past an end
/// of the polyline (its nearest point is an end it projects beyond).
fn nearest_on(pts: &[(Point3, Point3)], p: Point3) -> (Point3, Point3, bool) {
    let mut best = (f64::INFINITY, pts[0], false);
    let last = pts.len().saturating_sub(2);
    for (k, w) in pts.windows(2).enumerate() {
        let (a, b) = (w[0].0, w[1].0);
        let d = b - a;
        let l2 = d.length_squared();
        let raw = if l2 > 0.0 { (p - a).dot(d) / l2 } else { 0.0 };
        let s = raw.clamp(0.0, 1.0);
        let q = a + d * s;
        let dist = q.distance(p);
        if dist < best.0 {
            let beyond = (k == 0 && raw < 0.0) || (k == last && raw > 1.0);
            best = (dist, (q, w[0].1 + (w[1].1 - w[0].1) * s), beyond);
        }
    }
    if pts.len() == 1 {
        best.1 = pts[0];
    }
    (best.1.0, best.1.1, best.2)
}

/// Whether the straight connector lies in the trimmed planar face. A
/// connector through a hole or notch is empty space, not a strip between
/// blends. Test its interior and boundary crossings, so even a narrow
/// intervening hole cannot be missed by a fixed number of samples.
fn material_between(
    surface: &cad_geom::Surface,
    loops: &cad_brep::tess::FaceUvLoops,
    a: Point3,
    b: Point3,
    near: f64,
) -> bool {
    let cad_geom::Surface::Plane(plane) = surface else {
        return true;
    };
    let a = plane.frame.world_to_uv(a);
    let b = plane.frame.world_to_uv(b);
    if loops.contains(a.lerp(b, 0.5), near) == cad_brep::tess::UvContainment::Outside {
        return false;
    }
    let d = b - a;
    let margin = near / d.length().max(near);
    for polygon in &loops.loops {
        for i in 0..polygon.len() {
            let c = polygon[i];
            let e = polygon[(i + 1) % polygon.len()] - c;
            let denom = d.perp_dot(e);
            if denom == 0.0 {
                continue;
            }
            let t = (c - a).perp_dot(e) / denom;
            let u = (c - a).perp_dot(d) / denom;
            if t > margin && t < 1.0 - margin && (0.0..=1.0).contains(&u) {
                return false;
            }
        }
    }
    true
}

/// How far the contact of `a` reaches into the strip of the face that
/// `b`'s blend consumes (positive: the contacts cross), at the worst
/// sample, with the widths of both blends on the face there and the
/// distance between the contacts.
fn reach(
    a: &Trace,
    b: &Trace,
    surface: &cad_geom::Surface,
    loops: &cad_brep::tess::FaceUvLoops,
    near: f64,
) -> (f64, f64, f64, f64) {
    let mut worst = (f64::NEG_INFINITY, 0.0, 0.0, 0.0);
    for &(p, ea) in &a.samples {
        let (q, eb, beyond) = nearest_on(&b.samples, p);
        // Past the end of `b`'s contact `p` is not beside the strip `b`
        // consumes: the half-plane through that end reached around the
        // outline (two rounds of one closed chain 33 mm apart, or the two
        // sides of a sliver edge, were reported as crossing).
        if beyond {
            continue;
        }
        let into = (eb - q).normalize_or_zero();
        let depth = (p - q).dot(into);
        // The projection alone tests an infinite half-plane. Across an
        // inner loop (or a notch) that half-plane includes empty space:
        // two outward-moving contacts on a hole were reported as crossing
        // even at tiny radii. Compare strips through the face's material.
        // Disjoint contacts need no boundary walk (large patterns may
        // have hundreds of holes on this face).
        if depth >= -near && !material_between(surface, loops, ea, eb, near) {
            continue;
        }
        if depth > worst.0 {
            worst = (depth, p.distance(ea), q.distance(eb), p.distance(q));
        }
    }
    worst
}

/// Checks every pair of blended edges that share a face without sharing
/// a vertex (edges meeting at a vertex are corners): the first pair whose
/// contacts cross is an error, the pairs whose contacts coincide are
/// returned for elimination.
pub(crate) fn check(
    body: &Body,
    chains: &[Chain],
    sections: &[Vec<Section>],
    size: f64,
    extra_cuts: &[(EdgeId, Point3, f64)],
) -> Result<Vec<Coincident>, Overlap> {
    let tol = body.tol;
    let fit_tol = pcurve_tolerance(&tol) * 0.25;
    let near = pcurve_tolerance(&tol) * 2.0;
    let picked: HashSet<EdgeId> = chains
        .iter()
        .flat_map(|c| c.edges.iter().map(|&(e, _)| e))
        .collect();
    // The direction of `e` leaving its vertex `v`.
    let leaving = |e: EdgeId, v: cad_brep::VertexId| -> Vec3 {
        let ed = &body.edges[e];
        if ed.start == v {
            ed.curve.tangent(ed.interval.t0)
        } else {
            -ed.curve.tangent(ed.interval.t1)
        }
    };
    let mut on_face: HashMap<FaceId, Vec<Trace>> = HashMap::new();
    for (chain, secs) in chains.iter().zip(sections) {
        for (&(e, _), section) in chain.edges.iter().zip(secs) {
            let Ok(sd) = sides(body, e) else { continue };
            let solver = Solver::new(body, sd, section.clone());
            let Ok(st) = solver.stations(fit_tol, 0.0, true, false) else {
                continue;
            };
            // A contact ends before a corner shared with another blended
            // edge (at the mitre or the corner patch): the samples within
            // reach of such a corner are left out, the reach being that
            // of two contacts of this width meeting at the corner's angle,
            // `2w·cot(θ/2)`, which is more than the mitre takes.
            let edge = &body.edges[e];
            let mut cut: Vec<(Point3, f64)> = Vec::new();
            for v in [edge.start, edge.end] {
                let other = body.vertices[v]
                    .edges
                    .iter()
                    .copied()
                    .find(|&o| o != e && picked.contains(&o));
                let Some(o) = other else { continue };
                let (d1, d2) = (leaving(e, v), leaving(o, v));
                let cos = d1.dot(d2).clamp(-1.0, 1.0);
                let half = 0.5 * cos.acos();
                let cot = if half.sin() < 1e-9 {
                    f64::INFINITY
                } else {
                    half.cos() / half.sin()
                };
                let end = st.at_end(v == edge.end);
                let w = end.cl.distance(end.e).max(end.cr.distance(end.e));
                cut.push((body.vertices[v].point, 2.0 * w * cot));
            }
            // Corners over an arc left out of the chains (over_arc).
            cut.extend(
                extra_cuts
                    .iter()
                    .filter(|(x, _, _)| *x == e)
                    .map(|&(_, p, reach)| (p, reach)),
            );
            let keep =
                |s: &super::station::Station| cut.iter().all(|&(p, reach)| s.e.distance(p) > reach);
            let mut left = Vec::with_capacity(st.list.len());
            let mut right = Vec::with_capacity(st.list.len());
            for s in st.list.iter().filter(|s| keep(s)) {
                left.push((s.cl, s.e));
                right.push((s.cr, s.e));
            }
            if left.is_empty() {
                continue;
            }
            on_face.entry(sd.left).or_default().push(Trace {
                edge: e,
                samples: left,
            });
            on_face.entry(sd.right).or_default().push(Trace {
                edge: e,
                samples: right,
            });
        }
    }
    let shares_vertex = |a: EdgeId, b: EdgeId| {
        let (ea, eb) = (&body.edges[a], &body.edges[b]);
        ea.start == eb.start || ea.start == eb.end || ea.end == eb.start || ea.end == eb.end
    };
    let mut faces: Vec<FaceId> = on_face.keys().copied().collect();
    faces.sort();
    let cache = cad_brep::tess::tess_cache(body, &cad_geom::TessTol::default());
    let mut coincident = Vec::new();
    for f in faces {
        let traces = &on_face[&f];
        let loops = &cache.faces[&f];
        for i in 0..traces.len() {
            for j in i + 1..traces.len() {
                let (a, b) = (&traces[i], &traces[j]);
                if a.edge == b.edge || shares_vertex(a.edge, b.edge) {
                    continue;
                }
                let (da, wa, wb, gap_a) = reach(a, b, &body.faces[f].surface, loops, near);
                let (db, wb2, wa2, gap_b) = reach(b, a, &body.faces[f].surface, loops, near);
                let (depth, wa, wb, gap) = if da >= db {
                    (da, wa, wb, gap_a)
                } else {
                    (db, wa2, wb2, gap_b)
                };
                if depth > near {
                    let widths = (wa + wb).max(1e-12);
                    return Err(Overlap {
                        edge_a: a.edge,
                        edge_b: b.edge,
                        face: f,
                        limit: size * (widths - depth) / widths,
                    });
                }
                if gap <= near && depth >= -near {
                    coincident.push(Coincident {
                        edge_a: a.edge,
                        edge_b: b.edge,
                        face: f,
                    });
                }
            }
        }
    }
    Ok(coincident)
}

/// Removes the faces whose loop has shrunk to two coincident contact
/// edges of this feature (the strip between two blends whose contacts
/// coincide): the second blend's loop takes the first blend's contact
/// edge, the face and the other edge go, and the face is recorded as
/// dissolved into the first blend's face. Returns the number of faces
/// eliminated.
pub(crate) fn eliminate(body: &mut Body, feature: u32) -> ModelResult<usize> {
    let tol = body.tol;
    let fit_tol = pcurve_tolerance(&tol) * 0.25;
    let near = pcurve_tolerance(&tol) * 4.0;
    let faces: Vec<FaceId> = body.faces.iter().map(|(id, _)| id).collect();
    let mut count = 0;
    for f in faces {
        let Some(face) = body.faces.get(f) else {
            continue;
        };
        if face.loops.len() != 1 {
            continue;
        }
        let cs = body.loops[face.loops[0]].coedges.clone();
        if cs.len() != 2 {
            continue;
        }
        let (e1, e2) = (body.coedges[cs[0]].edge, body.coedges[cs[1]].edge);
        if e1 == e2 {
            continue;
        }
        let (a, b) = (&body.edges[e1], &body.edges[e2]);
        if a.name.feature != feature || b.name.feature != feature {
            continue;
        }
        let same_ends =
            (a.start == b.start && a.end == b.end) || (a.start == b.end && a.end == b.start);
        if !same_ends || a.coedges.len() != 2 || b.coedges.len() != 2 {
            continue;
        }
        let close = a.interval.samples(7).all(|t| {
            let p = a.curve.eval(t);
            b.curve.closest_point_in(p, b.interval).1.distance(p) <= near
        });
        if !close {
            continue;
        }
        // The other faces of the two edges: the blends.
        let other = |body: &Body, e: EdgeId| -> Option<(cad_brep::CoedgeId, FaceId)> {
            body.edges[e]
                .coedges
                .iter()
                .copied()
                .find(|&c| body.coedge_face(c) != f)
                .map(|c| (c, body.coedge_face(c)))
        };
        let (Some((_, fa)), Some((_, fb))) = (other(body, e1), other(body, e2)) else {
            continue;
        };
        super::topology::replace_run(body, fb, &[e2], &[(e1, None, None)], fit_tol)?;
        let (fname, aname) = (body.faces[f].name, body.faces[fa].name);
        body.remove_face(f);
        body.dissolved.push((fname, aname));
        body.edges[e1].name = TopoName::derived(feature, "seam", &[body.edges[e1].name]);
        count += 1;
    }
    Ok(count)
}

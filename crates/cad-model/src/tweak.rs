//! Face tweaks: new geometry for some faces of a solid while its topology
//! stays (Offset Face, Press Pull on a face, Draft, Replace Face,
//! and the inner body of Shell). The neighbouring faces extend or shrink to
//! meet the moved faces: every vertex of a moved face is solved again on the
//! surfaces meeting there, every edge of a moved face is the intersection
//! of its two new surfaces between the new vertices, and the pcurves are
//! fitted again. Faces keep their names, so references survive.
//!
//! Some edges are found without intersecting: a seam is the iso-line of
//! its face's new surface; where two faces meet smoothly and both moved
//! the same distance along their normal the old edge is carried along it
//! (the surfaces touch there instead of crossing); where a plane meets a
//! B-spline along an iso-line that still lies in the plane (a revolved or
//! extruded spline against its end face) that iso-line is the edge.
//!
//! A tweak that would make a face vanish or turn inside out (an offset past
//! a neighbour, a radius offset to nothing), or move an opening of a face
//! past the face's edge, is refused.

use crate::boolean::{BoolOp, boolean};
use crate::surface::offset_surface;
use crate::{ModelError, ModelResult};
use cad_brep::{Body, EdgeId, FaceId, VertexId};
use cad_geom::Surface;
use cad_geom::curve3::{Curve3, Line3};
use cad_geom::pcurve::{fit_pcurve_hinted, linear_uv};
use cad_geom::ssi::{UvRect, surface_surface};
use cad_math::{DMat3, Frame, Interval, Plane, Point3, Vec2, Vec3};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

/// Below this many items a stage of [`tweak`] runs on the calling thread:
/// waking the thread pool costs more than solving a few vertices or edges
/// (Offset Face of the bracket's top: 0.04 ms on one thread, 0.5 ms through
/// a 16-thread pool).
const PARALLEL_FROM: usize = 64;

/// `f` over `items`, the results in order: in parallel when there are
/// many (the same results either way).
fn map_in_order<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync + Send) -> Vec<R> {
    if items.len() < PARALLEL_FROM {
        items.iter().map(f).collect()
    } else {
        items.par_iter().map(f).collect()
    }
}

/// Gives the faces in `surfaces` their new surface (with the face's
/// outward side given by `same_sense` as for [`cad_brep::Face`]) and
/// rebuilds the edges and vertices around them.
pub fn tweak(
    body: &Body,
    surfaces: &BTreeMap<FaceId, (Surface, bool)>,
    feature: u32,
) -> ModelResult<Body> {
    let _ = feature;
    if body.is_mesh() {
        return Err(ModelError::MeshBody);
    }
    // Edges on no face (a wire left on a solid) are not part of it, and
    // trimming one again at a moved vertex would leave it off the vertex:
    // they are dropped.
    let stripped;
    let body = if body.edges.iter().any(|(_, e)| e.coedges.is_empty()) {
        let mut b = body.clone();
        let wires: Vec<EdgeId> = b
            .edges
            .iter()
            .filter(|(_, e)| e.coedges.is_empty())
            .map(|(id, _)| id)
            .collect();
        for e in wires {
            b.remove_edge(e);
        }
        stripped = b;
        &stripped
    } else {
        body
    };
    let tol = body.tol;
    let mut out = body.clone();
    for (&f, (s, sense)) in surfaces {
        if !body.faces.contains(f) {
            return Err(ModelError::Degenerate("a face is not on the body".into()));
        }
        out.faces[f].surface = s.clone();
        out.faces[f].same_sense = *sense;
    }
    let moved: BTreeSet<FaceId> = surfaces.keys().copied().collect();
    // A moved face next to a face that stays on its old surface would need
    // a new face between them (a step): not made here.
    for &f in &moved {
        for e in body.face_edges(f) {
            for g in body.edge_faces(e) {
                if g != f
                    && !moved.contains(&g)
                    && body.faces[g].surface.same_as(&body.faces[f].surface, &tol)
                {
                    return Err(ModelError::Unsupported(
                        "a face moves away from a neighbour on the same surface (that needs a \
                         step face); move both, or neither"
                            .into(),
                    ));
                }
            }
        }
    }
    // The edges and vertices of the moved faces.
    let mut edges: BTreeSet<EdgeId> = BTreeSet::new();
    for &f in &moved {
        edges.extend(body.face_edges(f));
    }
    let mut verts: BTreeSet<VertexId> = BTreeSet::new();
    for &e in &edges {
        verts.insert(body.edges[e].start);
        verts.insert(body.edges[e].end);
    }
    // Edges that only need trimming again: those at a moved vertex.
    let mut trimmed: BTreeSet<EdgeId> = BTreeSet::new();
    for &v in &verts {
        trimmed.extend(body.vertices[v].edges.iter().copied());
    }
    // Each vertex, edge and pcurve below is solved on its own from the new
    // surfaces and the vertices before it, so they are solved in parallel
    // and applied in order: the first failure in order is reported, the
    // result does not depend on the thread count.
    // 1. The vertices, on every surface meeting there (a pole at the pole
    //    of its new surface).
    let verts: Vec<VertexId> = verts.into_iter().collect();
    let solved: Vec<ModelResult<Point3>> =
        map_in_order(&verts, |&v| match pole_vertex(body, &out, v)? {
            Some(p) => Ok(p),
            None => {
                let faces = body.vertex_faces(v);
                let p = solve_vertex(&out, &faces, body.vertices[v].point)?;
                on_seams(body, &out, v, &faces, p)
            }
        });
    for (&v, p) in verts.iter().zip(solved) {
        out.vertices[v].point = p?;
    }
    // 2. The edges.
    let fit_tol = (tol.linear * 10.0).max(1e-6);
    let trimmed_list: Vec<EdgeId> = trimmed.iter().copied().collect();
    let curves: Vec<ModelResult<Option<(Curve3, Interval, bool)>>> =
        map_in_order(&trimmed_list, |&e| {
            let old = &body.edges[e];
            if old.degenerate {
                return Ok(None);
            }
            let faces = body.edge_faces(e);
            let changed = faces.iter().any(|f| moved.contains(f));
            let (ps, pe) = (out.vertices[old.start].point, out.vertices[old.end].point);
            let closed = old.start == old.end;
            // An edge running backwards: a face turned inside out.
            let chord = body.vertices[old.end].point - body.vertices[old.start].point;
            if !closed && chord.length() > tol.linear * 100.0 && (pe - ps).dot(chord) <= 0.0 {
                return Err(ModelError::InvalidProfile(
                    "a face would turn inside out: the change is too large for the faces around \
                     it"
                    .into(),
                ));
            }
            let (curve, interval, flip) = if !changed {
                retrim(&old.curve, old.interval, ps, pe, closed)
            } else if faces.len() == 2 && faces[0] == faces[1] {
                seam_curve(body, &out, e, faces[0])?
            } else if faces.len() == 2 {
                new_edge_curve(body, &out, e, faces[0], faces[1], ps, pe, fit_tol)?
            } else {
                return Err(ModelError::Unsupported(
                    "an edge of the face is not shared by two faces".into(),
                ));
            };
            if !closed && interval.length() <= tol.linear {
                return Err(ModelError::InvalidProfile(
                    "an edge would vanish: the change is too large for the faces around it".into(),
                ));
            }
            Ok(Some((curve, interval, flip)))
        });
    for (&e, c) in trimmed_list.iter().zip(curves) {
        let Some((curve, interval, flip)) = c? else {
            continue;
        };
        let old = &body.edges[e];
        let edge = &mut out.edges[e];
        edge.curve = curve;
        edge.interval = interval;
        if flip {
            std::mem::swap(&mut edge.start, &mut edge.end);
            for &c in &old.coedges {
                out.coedges[c].forward = !out.coedges[c].forward;
            }
        }
    }
    // 3. The pcurves of every touched edge, tracked from the old ones.
    let mut refit: Vec<(EdgeId, cad_brep::CoedgeId)> = Vec::new();
    for &e in &trimmed {
        let old = &body.edges[e];
        if old.degenerate {
            // A pole moves with its vertex; its pcurve spans the same
            // parameters at the new surface's pole (an offset cone's apex
            // is at another `v`).
            let p = out.vertices[old.start].point;
            out.edges[e].curve = Curve3::Polyline(cad_geom::Polyline3 { points: vec![p, p] });
            if let Some(&c0) = old.coedges.first()
                && moved.contains(&body.coedge_face(c0))
            {
                let pole = pole_of(body, &out, e)?;
                for &c in &old.coedges {
                    let pc = &body.coedges[c].pcurve;
                    let (a, b) = (pc.eval(old.interval.t0), pc.eval(old.interval.t1));
                    out.coedges[c].pcurve = linear_uv(pole.at(a), pole.at(b), old.interval);
                }
            }
            continue;
        }
        refit.extend(old.coedges.iter().map(|&c| (e, c)));
    }
    let pcurves: Vec<cad_geom::Curve2> = map_in_order(&refit, |&(e, c)| {
        let old = &body.edges[e];
        let (curve, interval) = (&out.edges[e].curve, out.edges[e].interval);
        let f = out.coedge_face(c);
        let forward = out.coedges[c].forward;
        // The old traversal start, on the old pcurve.
        let old_c = &body.coedges[c];
        let surface = &out.faces[f].surface;
        // The pcurve is tracked from the traversal start, seeded from the
        // old pcurve there; from the other end when the start is at a pole
        // of the new surface (a cone's apex), where every `u` gives the
        // same point and the seed would fall on any branch (a seam's pcurve
        // on the far side of the period from its twin's).
        let seed = |at_start: bool| {
            let old_t = if old_c.forward == at_start {
                old.interval.t0
            } else {
                old.interval.t1
            };
            let hint_old = old_c.pcurve.eval(old_t);
            let t = if forward == at_start {
                interval.t0
            } else {
                interval.t1
            };
            let uv = surface.closest_point_near(curve.eval(t), hint_old);
            (uv, forward != at_start)
        };
        let (mut hint, mut at_end) = seed(true);
        if at_pole(surface, hint, tol.linear) {
            (hint, at_end) = seed(false);
        }
        fit_pcurve_hinted(
            curve,
            interval,
            surface,
            &tol,
            tol.linear,
            Some(hint),
            at_end,
        )
    });
    for (&(_, c), pc) in refit.iter().zip(pcurves) {
        out.coedges[c].pcurve = pc;
    }
    // 4. The result must hold together: every hole of a changed face still
    //    inside its outer loop (an opening moved past its face's edge needs
    //    the faces around it rearranged, which a tweak does not do: the
    //    outward offset of a handle joined to a barrel carries the
    //    junction off the barrel's cylinder onto the tangent torus beside
    //    it), and the topology and geometry consistent.
    let touched: BTreeSet<FaceId> = trimmed.iter().flat_map(|&e| body.edge_faces(e)).collect();
    for &f in &touched {
        if !holes_inside(&out, f) {
            return Err(ModelError::InvalidProfile(
                "an opening of a face would move past the face's edge: the change is too large \
                 for the faces around it"
                    .into(),
            ));
        }
    }
    let issues = cad_brep::validate(&out);
    if !issues.is_empty() {
        return Err(ModelError::InvalidProfile(format!(
            "the faces do not meet after the change ({:?})",
            issues[0]
        )));
    }
    Ok(out)
}

/// Do the holes of face `f` lie inside its outer loop, in its surface's
/// parameters (shifted by periods where the surface has them)?
fn holes_inside(b: &Body, f: FaceId) -> bool {
    use cad_brep::tess::{FaceUvLoops, UvContainment};
    let face = &b.faces[f];
    if face.loops.len() < 2 {
        return true;
    }
    let tess = cad_geom::TessTol::default();
    let polygon = |l: cad_brep::LoopId| -> Vec<Vec2> {
        let mut poly = Vec::new();
        for &c in &b.loops[l].coedges {
            let ce = &b.coedges[c];
            let mut ts = b.edge_params(ce.edge, &tess);
            if !ce.forward {
                ts.reverse();
            }
            poly.extend(ts.iter().map(|&t| ce.pcurve.eval(t)));
        }
        poly
    };
    let outer = FaceUvLoops::new(
        f,
        vec![polygon(face.loops[0])],
        face.surface.period_u(),
        face.surface.period_v(),
    );
    face.loops[1..].iter().all(|&l| {
        polygon(l)
            .iter()
            .all(|&p| outer.contains(p, 0.0) != UvContainment::Outside)
    })
}

/// The point nearest `start` on every surface of `faces`: Newton steps on
/// the distances to the surfaces' tangent planes (least squares when more
/// than three meet, minimum movement when fewer constrain it).
fn solve_vertex(body: &Body, faces: &[FaceId], start: Point3) -> ModelResult<Point3> {
    let tol = body.tol.linear;
    let mut p = start;
    let mut hints: Vec<Vec2> = faces
        .iter()
        .map(|&f| {
            let (u, v) = body.faces[f].surface.closest_point(p);
            Vec2::new(u, v)
        })
        .collect();
    for _ in 0..60 {
        // J dp = r with rows n_i, r_i = n_i·(q_i - p); minimum-norm dp.
        let mut rows: Vec<(Vec3, f64)> = Vec::with_capacity(faces.len());
        for (i, &f) in faces.iter().enumerate() {
            let s = &body.faces[f].surface;
            let uv = s.closest_point_near(p, hints[i]);
            hints[i] = uv;
            let q = s.eval(uv.x, uv.y);
            let n = s.normal(uv.x, uv.y);
            rows.push((n, n.dot(q - p)));
        }
        let worst = rows.iter().map(|(_, r)| r.abs()).fold(0.0, f64::max);
        if worst < tol * 1e-3 {
            return Ok(p);
        }
        // Normal equations of the minimum-norm solution: dp = Jᵀ (J Jᵀ)⁻¹ r,
        // here through (JᵀJ + εI) dp = Jᵀ r.
        let mut a = DMat3::ZERO;
        let mut b = Vec3::ZERO;
        for (n, r) in &rows {
            a += outer(*n, *n);
            b += *n * *r;
        }
        let eps = 1e-9;
        a += DMat3::IDENTITY * eps;
        let dp = a.inverse() * b;
        if !dp.is_finite() {
            break;
        }
        p += dp;
    }
    let worst = faces
        .iter()
        .map(|&f| body.faces[f].surface.distance(p))
        .fold(0.0, f64::max);
    if worst < tol * 10.0 {
        Ok(p)
    } else {
        Err(ModelError::InvalidProfile(
            "the faces around a corner no longer meet".into(),
        ))
    }
}

/// A vertex `p` solved on its faces, brought onto the seams through it:
/// on a face closed on itself the vertex must stay on the seam's iso-line
/// (the edge there is that iso-line of the new surface). Solving on the
/// surfaces alone can leave it a little along the curve where they meet
/// (10⁻⁵ on an offset closed spline: the normals of an approximated
/// surface lean that much), which is farther than a vertex may be from its
/// edge. Alternate between the seam and the faces until both hold.
fn on_seams(
    body: &Body,
    out: &Body,
    v: VertexId,
    faces: &[FaceId],
    p: Point3,
) -> ModelResult<Point3> {
    let mut p = p;
    for &e in &body.vertices[v].edges {
        let edge = &body.edges[e];
        let fs = body.edge_faces(e);
        if edge.degenerate || fs.len() != 2 || fs[0] != fs[1] {
            continue;
        }
        let pc = &body.coedges[edge.coedges[0]].pcurve;
        let (a, b) = (pc.eval(edge.interval.t0), pc.eval(edge.interval.t1));
        let s = &out.faces[fs[0]].surface;
        let iso = if (a.x - b.x).abs() < 1e-9 {
            iso_curve(s, true, a.x)
        } else if (a.y - b.y).abs() < 1e-9 {
            iso_curve(s, false, a.y)
        } else {
            continue;
        };
        for _ in 0..4 {
            let (_, q) = iso.closest_point(p);
            if q.distance(p) <= body.tol.linear * 1e-3 {
                break;
            }
            p = solve_vertex(out, faces, q)?;
        }
        p = iso.closest_point(p).1;
    }
    Ok(p)
}

fn outer(a: Vec3, b: Vec3) -> DMat3 {
    DMat3::from_cols(a * b.x, a * b.y, a * b.z)
}

/// The pole of a face's new surface: the point a degenerate edge of the
/// face collapses to.
struct Pole {
    /// The degenerate edge's pcurve runs along `u` (else along `v`).
    along_u: bool,
    /// The constant parameter of that pcurve at the new pole.
    at: f64,
    /// The pole.
    point: Point3,
}

impl Pole {
    /// `uv` with its constant coordinate moved to the pole.
    fn at(&self, uv: Vec2) -> Vec2 {
        if self.along_u {
            Vec2::new(uv.x, self.at)
        } else {
            Vec2::new(self.at, uv.y)
        }
    }
}

/// The pole of the new surface of the face that the degenerate edge `e`
/// of `body` lies on, tracked from the edge's old pcurve: the surface
/// collapses at the end of its domain on the old pole's side (an offset
/// cone's apex moves along the axis, a sphere's poles stay). A new surface
/// that does not come to a point there cannot keep the edge.
fn pole_of(body: &Body, out: &Body, e: EdgeId) -> ModelResult<Pole> {
    let edge = &body.edges[e];
    let Some(&c) = edge.coedges.first() else {
        return Err(ModelError::Degenerate(
            "a collapsed edge that lies on no face".into(),
        ));
    };
    let f = body.coedge_face(c);
    let pc = &body.coedges[c].pcurve;
    let (a, b) = (pc.eval(edge.interval.t0), pc.eval(edge.interval.t1));
    let along_u = (a.x - b.x).abs() >= (a.y - b.y).abs();
    let s = &out.faces[f].surface;
    let (du, dv) = s.domain();
    let (old, dom) = if along_u { (a.y, dv) } else { (a.x, du) };
    let at = [dom.t0, dom.t1]
        .into_iter()
        .filter(|t| t.is_finite())
        .min_by(|p, q| (p - old).abs().total_cmp(&(q - old).abs()))
        .unwrap_or(old);
    let uv = if along_u {
        Vec2::new(0.5 * (a.x + b.x), at)
    } else {
        Vec2::new(at, 0.5 * (a.y + b.y))
    };
    let d = s.derivs(uv.x, uv.y);
    let collapsed = if along_u { d.du } else { d.dv };
    if collapsed.length() > body.tol.linear {
        return Err(ModelError::Unsupported(
            "a face no longer comes to a point at its apex".into(),
        ));
    }
    Ok(Pole {
        along_u,
        at,
        point: d.p,
    })
}

/// The new position of a vertex that a degenerate edge collapses to (a
/// cone's apex, a sphere's pole): the pole of its face's new surface,
/// which the other faces meeting there must still pass through. `None`
/// for a vertex without one. Solving such a vertex as the nearest point
/// on the new surface instead put an offset cone's apex on a ring around
/// the axis, and the edge that was supposed to collapse there became a
/// circle its pcurve traced but its curve did not.
fn pole_vertex(body: &Body, out: &Body, v: VertexId) -> ModelResult<Option<Point3>> {
    let Some((e, &c)) = body.vertices[v].edges.iter().find_map(|&e| {
        let edge = &body.edges[e];
        edge.degenerate.then_some(e).zip(edge.coedges.first())
    }) else {
        return Ok(None);
    };
    let p = pole_of(body, out, e)?.point;
    let f = body.coedge_face(c);
    let off = body
        .vertex_faces(v)
        .into_iter()
        .filter(|&g| g != f)
        .map(|g| out.faces[g].surface.distance(p))
        .fold(0.0, f64::max);
    if off > body.tol.linear * 10.0 {
        return Err(ModelError::InvalidProfile(
            "the faces around a corner no longer meet".into(),
        ));
    }
    Ok(Some(p))
}

/// The old curve between new ends (for a periodic curve on the branch
/// nearest the old interval).
fn retrim(
    curve: &Curve3,
    old: Interval,
    ps: Point3,
    pe: Point3,
    closed: bool,
) -> (Curve3, Interval, bool) {
    if closed {
        return (curve.clone(), old, false);
    }
    let near = |p: Point3, hint: f64| -> f64 {
        let (t, _) = curve.closest_point(p);
        match curve.period() {
            Some(per) => t + ((hint - t) / per).round() * per,
            None => t,
        }
    };
    let t0 = near(ps, old.t0);
    let mut t1 = near(pe, old.t1);
    if let Some(per) = curve.period()
        && t1 <= t0
    {
        t1 += per;
    }
    if t1 >= t0 {
        (curve.clone(), Interval::new(t0, t1), false)
    } else {
        (curve.clone(), Interval::new(t1, t0), true)
    }
}

/// The seam of a periodic face: the iso-line of the new surface at the
/// seam's constant parameter.
fn seam_curve(
    body: &Body,
    out: &Body,
    e: EdgeId,
    f: FaceId,
) -> ModelResult<(Curve3, Interval, bool)> {
    let old = &body.edges[e];
    let c = old.coedges[0];
    let pc = &body.coedges[c].pcurve;
    let a = pc.eval(old.interval.t0);
    let b = pc.eval(old.interval.t1);
    let s = &out.faces[f].surface;
    let curve = if (a.x - b.x).abs() < 1e-9 {
        iso_curve(s, true, a.x)
    } else if (a.y - b.y).abs() < 1e-9 {
        iso_curve(s, false, a.y)
    } else {
        return Err(ModelError::Unsupported(
            "a seam that is not an iso-line".into(),
        ));
    };
    let ps = out.vertices[old.start].point;
    let pe = out.vertices[old.end].point;
    let (t0, _) = curve.closest_point(ps);
    let (t1, _) = curve.closest_point(pe);
    let Some(per) = curve.period() else {
        return Ok(if t1 >= t0 {
            (curve, Interval::new(t0, t1), false)
        } else {
            (curve, Interval::new(t1, t0), true)
        });
    };
    // A periodic seam (the meridian circle of a torus or sphere) runs one
    // of two ways round between its ends: the way through the old edge's
    // middle, carried onto the new surface by the old pcurve (the new
    // surface is parameterised like the old one).
    let mid = pc.eval(old.interval.mid());
    let (tm, _) = curve.closest_point(s.eval(mid.x, mid.y));
    let ahead = |from: f64, t: f64| from + (t - from).rem_euclid(per);
    let old_dir = old.curve.tangent(old.interval.mid());
    if old.start == old.end {
        // A full loop: one period from its vertex, the way the old one ran.
        let curve = if curve.tangent(tm).dot(old_dir) >= 0.0 {
            curve
        } else {
            reverse(&curve, Interval::new(t0, t0 + per))
        };
        let (t0, _) = curve.closest_point(ps);
        return Ok((curve, Interval::new(t0, t0 + per), false));
    }
    // Forward from the start the middle comes before the end: the edge
    // runs with the curve; otherwise from the end round to the start.
    let (tm_f, t1_f) = (ahead(t0, tm), ahead(t0, t1));
    Ok(if tm_f <= t1_f {
        (curve, Interval::new(t0, t1_f), false)
    } else {
        (curve, Interval::new(t1, ahead(t1, t0)), true)
    })
}

/// Is `uv` at a pole of `s` (a cone's apex, a sphere's pole), where one
/// parameter no longer moves the point?
fn at_pole(s: &Surface, uv: Vec2, tol: f64) -> bool {
    let d = s.derivs(uv.x, uv.y);
    d.du.length() <= tol || d.dv.length() <= tol
}

/// The edge between two faces with new surfaces: their intersection curve
/// nearest the old edge, from the new start vertex to the new end vertex.
#[allow(clippy::too_many_arguments)]
fn new_edge_curve(
    body: &Body,
    out: &Body,
    e: EdgeId,
    fa: FaceId,
    fb: FaceId,
    ps: Point3,
    pe: Point3,
    fit_tol: f64,
) -> ModelResult<(Curve3, Interval, bool)> {
    let tol = body.tol;
    let old = &body.edges[e];
    let closed = old.start == old.end;
    let (sa, sb) = (&out.faces[fa].surface, &out.faces[fb].surface);
    // Two planes: the line between the new vertices.
    if let (Surface::Plane(_), Surface::Plane(_)) = (sa, sb)
        && !closed
    {
        let Some(line) = Curve3::line_through(ps, pe) else {
            return Err(ModelError::InvalidProfile(
                "an edge would vanish: the change is too large for the faces around it".into(),
            ));
        };
        let len = ps.distance(pe);
        // The line must run the way the old edge did, else a face turned
        // inside out.
        let old_dir = old.curve.tangent(old.interval.lerp(0.5));
        let new_dir = (pe - ps) / len;
        if new_dir.dot(old_dir) < 0.0 && !old.curve.is_periodic() {
            return Err(ModelError::InvalidProfile(
                "a face would turn inside out: the change is too large".into(),
            ));
        }
        return Ok((line, Interval::new(0.0, len), false));
    }
    if let Some(curve) = carried_smooth_edge(body, out, e, fa, fb, fit_tol)
        .or_else(|| iso_edge_curve(body, out, e, fa, fb, fit_tol))
    {
        return Ok(place_like(curve, old, ps, pe));
    }
    // Sample the old edge, find the region of each new surface around it.
    let samples: Vec<Point3> = (0..=8)
        .map(|k| old.curve.eval(old.interval.lerp(k as f64 / 8.0)))
        .chain([ps, pe])
        .collect();
    let rect = |s: &Surface| -> UvRect {
        let mut lo = Vec2::splat(f64::INFINITY);
        let mut hi = Vec2::splat(f64::NEG_INFINITY);
        for p in &samples {
            let (u, v) = s.closest_point(*p);
            lo = lo.min(Vec2::new(u, v));
            hi = hi.max(Vec2::new(u, v));
        }
        let (du, dv) = s.domain();
        let u = if s.period_u().is_some() {
            du
        } else {
            Interval::new(lo.x, hi.x)
        };
        let v = if s.period_v().is_some() {
            dv
        } else {
            Interval::new(lo.y, hi.y)
        };
        let r = UvRect::new(u, v).expanded_by_fraction(0.5);
        // A flat box (a straight edge on a plane) still needs some width.
        let pad = 1.0 + samples[0].distance(samples[8]);
        UvRect::new(
            if r.u.length() < 1e-9 {
                Interval::new(r.u.t0 - pad, r.u.t1 + pad)
            } else {
                r.u
            },
            if r.v.length() < 1e-9 {
                Interval::new(r.v.t0 - pad, r.v.t1 + pad)
            } else {
                r.v
            },
        )
    };
    let res = surface_surface(sa, &rect(sa), sb, &rect(sb), &tol, fit_tol);
    if res.coincident {
        return Err(ModelError::InvalidProfile(
            "two neighbouring faces would lie on one surface".into(),
        ));
    }
    let mid_old = old.curve.eval(old.interval.lerp(0.5));
    let score = |c: &cad_geom::ssi::SsiCurve| -> f64 {
        let iv = c.interval;
        c.curve.closest_point_in(ps, iv).1.distance(ps)
            + c.curve.closest_point_in(pe, iv).1.distance(pe)
            + 0.1 * c.curve.closest_point_in(mid_old, iv).1.distance(mid_old)
    };
    let Some(best) = res
        .curves
        .iter()
        .min_by(|a, b| score(a).total_cmp(&score(b)))
    else {
        return Err(ModelError::InvalidProfile(
            "two neighbouring faces no longer meet".into(),
        ));
    };
    let reach = tol.linear.max(fit_tol) * 100.0;
    let iv = best.interval;
    let (t0, q0) = best.curve.closest_point_in(ps, iv);
    let (t1, q1) = best.curve.closest_point_in(pe, iv);
    if q0.distance(ps) > reach || q1.distance(pe) > reach {
        return Err(ModelError::InvalidProfile(
            "two neighbouring faces no longer meet along the edge".into(),
        ));
    }
    let old_dir = old.curve.tangent(old.interval.lerp(0.5));
    let tm = best.curve.closest_point_in(mid_old, iv).0;
    if closed {
        // A full loop from its vertex, run the way the old edge ran.
        let curve = if best.curve.tangent(tm).dot(old_dir) < 0.0 {
            reverse(&best.curve, iv)
        } else {
            best.curve.clone()
        };
        let (t0, _) = curve.closest_point_in(ps, iv);
        return Ok(match curve.period() {
            Some(per) => (curve, Interval::new(t0, t0 + per), false),
            None => (starting_at(&curve, iv, t0), iv, false),
        });
    }
    if let Some(per) = best.curve.period() {
        // Of the two arcs of a closed curve (an ellipse where a plane cuts
        // a cylinder) between the new ends, the one through the old edge's
        // middle: forward from the start when it meets the middle before
        // the end, else from the end round to the start.
        let ahead = |from: f64, t: f64| from + (t - from).rem_euclid(per);
        return Ok(if ahead(t0, tm) <= ahead(t0, t1) {
            (best.curve.clone(), Interval::new(t0, ahead(t0, t1)), false)
        } else {
            (best.curve.clone(), Interval::new(t1, ahead(t1, t0)), true)
        });
    }
    let (lo, hi, flip) = if t1 >= t0 {
        (t0, t1, false)
    } else {
        (t1, t0, true)
    };
    Ok((best.curve.clone(), Interval::new(lo, hi), flip))
}

/// A closed curve over `iv` restarted at its parameter `t`: the same loop
/// over the same range, beginning and ending at the point at `t` (a
/// marched intersection loop starts wherever the march did, a closed edge
/// at its vertex).
fn starting_at(c: &Curve3, iv: Interval, t: f64) -> Curve3 {
    let Curve3::BSpline(n) = c else {
        return c.clone();
    };
    let span = iv.length();
    if t - iv.t0 <= span * 1e-9 || iv.t1 - t <= span * 1e-9 {
        return c.clone();
    }
    let (head, tail) = (n.trimmed(iv.t0, t), n.trimmed(t, iv.t1));
    let mut joined = match tail.joined(&head) {
        Ok(j) => j,
        Err(_) => return c.clone(),
    };
    joined.reparam(iv.t0, iv.t1);
    Curve3::BSpline(joined)
}

/// A new edge curve that runs the way the old edge `old` ran, between the
/// new vertices at `ps` and `pe`: its interval (a full turn or the whole
/// curve for a closed edge) and whether the edge's ends swap. A periodic
/// curve is parameterised like the old one (the branch nearest the old
/// interval is taken).
fn place_like(
    curve: Curve3,
    old: &cad_brep::Edge,
    ps: Point3,
    pe: Point3,
) -> (Curve3, Interval, bool) {
    let closed = old.start == old.end;
    let (t0, _) = curve.closest_point(ps);
    let (t1, _) = curve.closest_point(pe);
    match curve.period() {
        Some(per) => {
            let t0 = t0 + ((old.interval.t0 - t0) / per).round() * per;
            let t1 = if closed {
                t0 + per
            } else {
                t0 + (t1 - t0).rem_euclid(per)
            };
            (curve, Interval::new(t0, t1), false)
        }
        None if closed => {
            // The whole closed curve, turned to run the old way.
            let dom = curve.domain();
            let (tm, _) = curve.closest_point(old.curve.eval(old.interval.mid()));
            if curve.tangent(tm).dot(old.curve.tangent(old.interval.mid())) >= 0.0 {
                (curve, dom, false)
            } else {
                (reverse(&curve, dom), dom, false)
            }
        }
        None if t1 >= t0 => (curve, Interval::new(t0, t1), false),
        None => (curve, Interval::new(t1, t0), true),
    }
}

/// The curve of `s` along which one parameter is `at` (`u` when
/// `const_u`), exact for a B-spline (its control points blended at `at`).
fn iso_curve(s: &Surface, const_u: bool, at: f64) -> Curve3 {
    let Surface::BSpline(n) = s else {
        return if const_u { s.iso_u(at) } else { s.iso_v(at) };
    };
    use cad_geom::nurbs::{basis_funs, find_span};
    let (du, dv) = n.domain();
    let (p, knots, count, t) = if const_u {
        (n.degree_u, &n.knots_u, n.nu, du.clamp(at))
    } else {
        (n.degree_v, &n.knots_v, n.nv, dv.clamp(at))
    };
    let span = find_span(count - 1, p, t, knots);
    let mut w = vec![0.0; p + 1];
    basis_funs(span, t, p, knots, &mut w);
    let ctrl: Vec<cad_math::DVec4> = if const_u {
        (0..n.nv)
            .map(|j| {
                (0..=p)
                    .map(|k| n.ctrl[(span - p + k) * n.nv + j] * w[k])
                    .sum()
            })
            .collect()
    } else {
        (0..n.nu)
            .map(|i| {
                (0..=p)
                    .map(|k| n.ctrl[i * n.nv + span - p + k] * w[k])
                    .sum()
            })
            .collect()
    };
    let (degree, knots) = if const_u {
        (n.degree_v, n.knots_v.clone())
    } else {
        (n.degree_u, n.knots_u.clone())
    };
    Curve3::BSpline(cad_geom::Nurbs {
        degree,
        knots,
        ctrl,
    })
}

/// The edge between a plane and a B-spline face that ran along an
/// iso-line of the B-spline (where a revolved spline meets an end disc,
/// an extruded spline a cap): when an iso-line of the new B-spline lies in
/// the new plane (both moved along the revolution's axis or the
/// extrusion), that iso-line, exact, or the circle it is. `None` for any
/// other edge.
fn iso_edge_curve(
    body: &Body,
    out: &Body,
    e: EdgeId,
    fa: FaceId,
    fb: FaceId,
    fit_tol: f64,
) -> Option<Curve3> {
    let old = &body.edges[e];
    let (plane, spline) = match (&out.faces[fa].surface, &out.faces[fb].surface) {
        (Surface::Plane(p), Surface::BSpline(_)) => (p, fb),
        (Surface::BSpline(_), Surface::Plane(p)) => (p, fa),
        _ => return None,
    };
    let s = &out.faces[spline].surface;
    let pc = &body.coedges[body.coedge_on(e, spline)?].pcurve;
    let uv: Vec<Vec2> = (0..=4)
        .map(|k| pc.eval(old.interval.lerp(k as f64 / 4.0)))
        .collect();
    let const_u = if uv.iter().all(|p| (p.x - uv[0].x).abs() <= 1e-9) {
        true
    } else if uv.iter().all(|p| (p.y - uv[0].y).abs() <= 1e-9) {
        false
    } else {
        return None;
    };
    // The other parameter's range along the old edge.
    let along: Vec<f64> = uv.iter().map(|p| if const_u { p.y } else { p.x }).collect();
    let (lo, hi) = along
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &t| {
            (a.min(t), b.max(t))
        });
    let at = |w: f64, t: f64| if const_u { (w, t) } else { (t, w) };
    let (n, o) = (plane.frame.z, plane.frame.origin);
    // The constant parameter where the iso-line crosses the new plane,
    // from the old one (Newton on the plane's distance).
    let mid = 0.5 * (lo + hi);
    let mut w = if const_u { uv[2].x } else { uv[2].y };
    for _ in 0..50 {
        let (u, v) = at(w, mid);
        let d = s.derivs(u, v);
        let f = n.dot(d.p - o);
        let df = n.dot(if const_u { d.du } else { d.dv });
        if f.abs() <= body.tol.linear * 1e-3 || df.abs() < 1e-14 {
            break;
        }
        w -= f / df;
    }
    // The whole iso-line on the plane, not just one point of it.
    let on_plane = (0..=32).all(|k| {
        let (u, v) = at(w, lo + (hi - lo) * k as f64 / 32.0);
        n.dot(s.eval(u, v) - o).abs() <= fit_tol
    });
    if !on_plane {
        return None;
    }
    let iso = iso_curve(s, const_u, w);
    // A circle of a revolution: the old circle's frame moved along its
    // axis and resized, so that the angle stays the parameter.
    if let Curve3::Circle(c) = &old.curve {
        let z = c.frame.z;
        let samples: Vec<Point3> = (0..=12)
            .map(|k| {
                let (u, v) = at(w, lo + (hi - lo) * k as f64 / 12.0);
                s.eval(u, v)
            })
            .collect();
        let h = samples
            .iter()
            .map(|q| (*q - c.frame.origin).dot(z))
            .sum::<f64>()
            / 13.0;
        let centre = c.frame.origin + z * h;
        let radius = samples
            .iter()
            .map(|q| (*q - centre).reject_from_normalized(z).length())
            .sum::<f64>()
            / 13.0;
        let circle = Curve3::Circle(cad_geom::Circle3 {
            frame: Frame {
                origin: centre,
                ..c.frame
            },
            radius,
        });
        if radius > body.tol.linear
            && samples
                .iter()
                .all(|q| circle.closest_point(*q).1.distance(*q) <= fit_tol)
        {
            return Some(circle);
        }
    }
    Some(iso)
}

/// The edge where two faces meet smoothly (the same outward normal all
/// along it), when both moved the same distance along that normal (an
/// offset of both, a shell's cavity): the old edge carried along the
/// normal, parameterised like the old one. Such surfaces touch along the
/// edge instead of crossing, where an intersection is ill-conditioned (the
/// offsets of a cone and the torus of a tangent arc of a revolved profile
/// came back with no curve). `None` for any other edge.
fn carried_smooth_edge(
    body: &Body,
    out: &Body,
    e: EdgeId,
    fa: FaceId,
    fb: FaceId,
    fit_tol: f64,
) -> Option<Curve3> {
    let tol = body.tol;
    let old = &body.edges[e];
    let (ca, cb) = (body.coedge_on(e, fa)?, body.coedge_on(e, fb)?);
    // A normal within this angle of the other counts as the same (a
    // tangent arc of a solved sketch meets its line to about 1e-9).
    let parallel = 1e-6;
    let (sa, sb) = (&out.faces[fa].surface, &out.faces[fb].surface);
    // The old edge point at `t` carried along the faces' normal, or `None`
    // when the faces are not smooth there or moved apart.
    let carry = |t: f64| -> Option<Point3> {
        let p = old.curve.eval(t);
        let (uva, uvb) = (
            body.coedges[ca].pcurve.eval(t),
            body.coedges[cb].pcurve.eval(t),
        );
        let na = body.face_normal_at(fa, uva);
        let nb = body.face_normal_at(fb, uvb);
        if na.dot(nb) <= 0.0 || na.cross(nb).length() > parallel {
            return None;
        }
        // How far along the normal each new surface is, and that it is
        // there along the normal (an offset, not a tilt).
        let along = |s: &Surface, uv: Vec2| -> Option<f64> {
            let uv = s.closest_point_near(p, uv);
            let q = s.eval(uv.x, uv.y);
            let d = (q - p).dot(na);
            ((q - (p + na * d)).length() <= tol.linear * 10.0).then_some(d)
        };
        let (da, db) = (along(sa, uva)?, along(sb, uvb)?);
        ((da - db).abs() <= tol.linear * 10.0).then(|| p + na * (0.5 * (da + db)))
    };
    let iv = old.interval;
    match &old.curve {
        Curve3::Line(l) => {
            let (q0, q1) = (carry(iv.t0)?, carry(iv.t1)?);
            let qm = carry(iv.mid())?;
            let line = Line3 {
                origin: q0 - l.dir * iv.t0,
                dir: l.dir,
            };
            let off = |q: Point3, t: f64| line.origin.distance(q - l.dir * t);
            (off(q1, iv.t1) <= fit_tol && off(qm, iv.mid()) <= fit_tol)
                .then_some(Curve3::Line(line))
        }
        Curve3::Circle(c) => {
            // About the same axis: a circle of the same frame moved along
            // its normal, the angle the parameter as before.
            let n = 12;
            let ts: Vec<f64> = (0..=n).map(|k| iv.lerp(k as f64 / n as f64)).collect();
            let qs: Vec<Point3> = ts.iter().map(|&t| carry(t)).collect::<Option<_>>()?;
            let z = c.frame.z;
            let h = qs.iter().map(|q| (*q - c.frame.origin).dot(z)).sum::<f64>() / qs.len() as f64;
            let centre = c.frame.origin + z * h;
            let radius = qs
                .iter()
                .map(|q| (*q - centre).reject_from_normalized(z).length())
                .sum::<f64>()
                / qs.len() as f64;
            let circle = Curve3::Circle(cad_geom::Circle3 {
                frame: Frame {
                    origin: centre,
                    ..c.frame
                },
                radius,
            });
            (radius > tol.linear
                && ts
                    .iter()
                    .zip(&qs)
                    .all(|(&t, q)| circle.eval(t).distance(*q) <= fit_tol))
            .then_some(circle)
        }
        _ => {
            // Any other curve: interpolated through carried points at the
            // old parameters, refined until the points between agree.
            let mut n = 16;
            loop {
                let ts: Vec<f64> = (0..=n).map(|k| iv.lerp(k as f64 / n as f64)).collect();
                let qs: Vec<Point3> = ts.iter().map(|&t| carry(t)).collect::<Option<_>>()?;
                let fit = cad_geom::Nurbs::interpolate_with_params(&qs, &ts, 3).ok()?;
                let mut ok = true;
                for k in 0..n {
                    let t = iv.lerp((k as f64 + 0.5) / n as f64);
                    if fit.eval(t).distance(carry(t)?) > fit_tol {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    return Some(Curve3::BSpline(fit));
                }
                if n >= 512 {
                    return None;
                }
                n *= 2;
            }
        }
    }
}

/// The curve run the other way over `iv` (same range).
fn reverse(c: &Curve3, iv: Interval) -> Curve3 {
    match c {
        Curve3::BSpline(n) => Curve3::BSpline(n.reversed()),
        Curve3::Circle(ci) => Curve3::circle(ci.center(), -ci.normal(), ci.radius),
        Curve3::Ellipse(el) => Curve3::Ellipse(cad_geom::curve3::Ellipse3 {
            frame: Frame {
                y: -el.frame.y,
                z: -el.frame.z,
                ..el.frame
            },
            ..*el
        }),
        other => {
            let _ = iv;
            other.clone()
        }
    }
}

// ---------------------------------------------------------------------
// The operations
// ---------------------------------------------------------------------

/// Offset Face (Press Pull on faces): the faces move `distance` along
/// their outward normals (negative: inward); the faces around them follow.
pub fn offset_face(
    body: &Body,
    faces: &[FaceId],
    distance: f64,
    feature: u32,
) -> ModelResult<Body> {
    if faces.is_empty() {
        return Err(ModelError::Degenerate("select faces to offset".into()));
    }
    if distance.abs() <= body.tol.linear {
        return Err(ModelError::Degenerate("the distance is zero".into()));
    }
    let mut map = BTreeMap::new();
    for &f in faces {
        map.insert(
            f,
            (offset_surface(body, f, distance)?, body.faces[f].same_sense),
        );
    }
    tweak(body, &map, feature)
}

/// Where Shell puts the wall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShellDirection {
    /// Inside the body (the outside stays).
    #[default]
    Inside,
    /// Outside the body (the inside becomes the cavity).
    Outside,
}

/// Shell: hollows the body to walls `thickness` thick, open at
/// `open_faces` (none: a closed hollow).
pub fn shell(
    body: &Body,
    open_faces: &[FaceId],
    thickness: f64,
    direction: ShellDirection,
    feature: u32,
) -> ModelResult<Body> {
    if thickness <= body.tol.linear * 10.0 {
        return Err(ModelError::Degenerate(
            "the thickness must be positive".into(),
        ));
    }
    let faces = body.faces.ids();
    if open_faces.len() >= faces.len() {
        return Err(ModelError::Degenerate(
            "leave at least one face closed".into(),
        ));
    }
    let offset = |d_open: f64, d_rest: f64| -> ModelResult<Body> {
        let mut map = BTreeMap::new();
        for &f in &faces {
            let d = if open_faces.contains(&f) {
                d_open
            } else {
                d_rest
            };
            if d != 0.0 {
                map.insert(f, (offset_surface(body, f, d)?, body.faces[f].same_sense));
            }
        }
        if map.is_empty() {
            return Ok(body.clone());
        }
        tweak(body, &map, feature)
    };
    // The wall directly: the body and its offset (the open faces staying
    // where they are) are one inside the other, meeting only on the open
    // faces, so the inner one turned inside out joins the outer one round
    // their openings. No intersection is needed, which is what made a
    // shell of a revolved or extruded spline fail (the boolean lost the
    // plane against the spline face's offset).
    let pair = match direction {
        ShellDirection::Inside => offset(0.0, -thickness).map(|inner| (body.clone(), inner)),
        ShellDirection::Outside => offset(0.0, thickness).map(|outer| (outer, body.clone())),
    };
    if let Ok((outer, inner)) = &pair
        && let Some(wall) = wall_between(outer, inner, open_faces, feature)
    {
        return Ok(wall);
    }
    // Otherwise (an open face with holes, an opening that does not nest)
    // the cavity, its open faces pushed through the wall, is cut out.
    let (outer, tool) = match direction {
        // The open faces of the cavity go past the wall so it opens.
        ShellDirection::Inside => (body.clone(), offset(thickness, -thickness)?),
        ShellDirection::Outside => (offset(0.0, thickness)?, offset(thickness, 0.0)?),
    };
    let tool = if open_faces.is_empty() && direction == ShellDirection::Outside {
        body.clone()
    } else {
        tool
    };
    boolean(&outer, &tool, BoolOp::Subtract, feature)
}

/// The wall between `outer` and `inner`, the same body before and after a
/// tweak (the same faces, edges and vertices), the inner one inside the
/// outer and meeting it only on the faces `open`, which lie on the same
/// planes in both: the outer body with the inner one's other faces turned
/// inside out, and each open face of the outer body holed by the inner
/// one's (the rim of the opening). With no open faces the inner body is a
/// void. The inner entities get names derived from the ones they come
/// from. `None` when the openings do not nest that simply (an open face
/// that is not planar or has holes, an inner opening not inside the outer
/// one) or the result does not hold together.
fn wall_between(outer: &Body, inner: &Body, open: &[FaceId], feature: u32) -> Option<Body> {
    use cad_brep::TopoName;
    use cad_math::predicates::point_in_polygon;
    let tol = outer.tol;
    // A loop as a fine polygon in its plane's parameters.
    let polygon = |b: &Body, f: FaceId| -> Vec<Vec2> {
        let tess = cad_geom::TessTol {
            chord: tol.linear * 100.0,
            angle: 2f64.to_radians(),
            max_len: 0.0,
        };
        let mut poly = Vec::new();
        for &c in &b.loops[b.faces[f].loops[0]].coedges {
            let ce = &b.coedges[c];
            let mut ts = b.edge_params(ce.edge, &tess);
            if !ce.forward {
                ts.reverse();
            }
            poly.extend(ts.iter().map(|&t| ce.pcurve.eval(t)));
        }
        poly
    };
    for &f in open {
        let (o, i) = (&outer.faces[f], &inner.faces[f]);
        if !matches!(o.surface, Surface::Plane(_))
            || !o.surface.same_as(&i.surface, &tol)
            || o.loops.len() != 1
            || i.loops.len() != 1
        {
            return None;
        }
        // Each opening strictly inside the other: every point of the inner
        // one inside the outer one and away from it, no point of the outer
        // one inside the inner one.
        let (po, pi) = (polygon(outer, f), polygon(inner, f));
        let gap = |p: Vec2, poly: &[Vec2]| -> f64 {
            (0..poly.len())
                .map(|k| {
                    let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
                    let ab = b - a;
                    let s = ((p - a).dot(ab) / ab.length_squared().max(1e-300)).clamp(0.0, 1.0);
                    p.distance(a + ab * s)
                })
                .fold(f64::INFINITY, f64::min)
        };
        let margin = tol.linear * 1000.0;
        if po.len() < 3
            || pi.len() < 3
            || !pi
                .iter()
                .all(|&p| point_in_polygon(p, &po) && gap(p, &po) > margin)
            || po.iter().any(|&p| point_in_polygon(p, &pi))
        {
            return None;
        }
    }
    let mut out = outer.clone();
    let wires: Vec<EdgeId> = out
        .edges
        .iter()
        .filter(|(_, e)| e.coedges.is_empty())
        .map(|(id, _)| id)
        .collect();
    for e in wires {
        out.remove_edge(e);
    }
    let name = |n: TopoName| TopoName::derived(feature, "shell", &[n]);
    // The vertices on the inner body's faces, then its edges.
    let mut vmap: BTreeMap<VertexId, VertexId> = BTreeMap::new();
    for (id, v) in inner.vertices.iter() {
        if v.edges.iter().all(|&e| inner.edges[e].coedges.is_empty()) {
            continue;
        }
        let nv = out.add_vertex(v.point, name(v.name));
        out.vertices[nv].tolerance = v.tolerance;
        vmap.insert(id, nv);
    }
    let mut emap: BTreeMap<EdgeId, EdgeId> = BTreeMap::new();
    for (id, e) in inner.edges.iter() {
        if e.coedges.is_empty() {
            continue;
        }
        let ne = if e.degenerate {
            out.add_degenerate_edge(vmap[&e.start], e.interval, name(e.name))
        } else {
            out.add_edge(
                e.curve.clone(),
                e.interval,
                vmap[&e.start],
                vmap[&e.end],
                name(e.name),
            )
        };
        out.edges[ne].tolerance = e.tolerance;
        emap.insert(id, ne);
    }
    for (id, f) in inner.faces.iter() {
        // An open face's loop becomes a hole of the outer one; every other
        // face turns inside out (each loop run backwards).
        let (target, outer_loops) = if open.contains(&id) {
            (id, false)
        } else {
            (
                out.add_face(f.surface.clone(), !f.same_sense, name(f.name)),
                true,
            )
        };
        for &l in &f.loops {
            let lp = &inner.loops[l];
            let nl = out.add_loop(target, outer_loops && lp.outer);
            for &c in lp.coedges.iter().rev() {
                let ce = &inner.coedges[c];
                out.add_coedge(nl, emap[&ce.edge], !ce.forward, ce.pcurve.clone());
            }
        }
    }
    crate::builder::build_shells(&mut out);
    cad_brep::validate(&out).is_empty().then_some(out)
}

/// Draft: the faces tilt by `angle` (radians) about where they cross the
/// neutral plane, leaning so that the body comes out of a mould along the
/// neutral plane's normal (`pull`). Planar faces stay planar, cylinders
/// along the pull become cones.
pub fn draft(
    body: &Body,
    faces: &[FaceId],
    neutral: &Plane,
    angle: f64,
    feature: u32,
) -> ModelResult<Body> {
    if faces.is_empty() {
        return Err(ModelError::Degenerate("select faces to draft".into()));
    }
    if angle.abs() >= 80f64.to_radians() {
        return Err(ModelError::Degenerate(
            "the draft angle must be under 80°".into(),
        ));
    }
    let d = neutral.normal;
    let (st, ct) = angle.sin_cos();
    let mut map = BTreeMap::new();
    for &f in faces {
        let face = &body.faces[f];
        let sense = if face.same_sense { 1.0 } else { -1.0 };
        let new = match &face.surface {
            Surface::Plane(p) => {
                // The outward normal, tilted towards the pull.
                let n = p.frame.z * sense;
                if n.cross(d).length() < 1e-6 {
                    return Err(ModelError::InvalidProfile(
                        "a face parallel to the neutral plane has no draft".into(),
                    ));
                }
                let w = d - n * n.dot(d);
                let s = (neutral.origin - p.frame.origin).dot(d) / w.dot(d);
                let hinge = p.frame.origin + w * s;
                let n2 = (n * ct + d * st).normalize();
                let axis = n.cross(d).normalize();
                let frame = Frame::from_normal_x(hinge, n2 * sense, axis);
                Surface::plane(frame)
            }
            Surface::Cylinder(c) => {
                let z = c.frame.z;
                if z.cross(d).length() > 1e-6 {
                    return Err(ModelError::Unsupported(
                        "a cylinder drafts only along its axis".into(),
                    ));
                }
                let z_sign = z.dot(d).signum();
                let v0 = (neutral.origin - c.frame.origin).dot(z);
                let tan_a = -sense * z_sign * angle.tan();
                let r0 = c.radius - v0 * tan_a;
                if r0 <= body.tol.linear * 10.0 {
                    return Err(ModelError::InvalidProfile(
                        "the draft closes the cylinder".into(),
                    ));
                }
                Surface::cone(c.frame, r0, tan_a.atan())
            }
            _ => {
                return Err(ModelError::Unsupported(
                    "draft works on planar and cylindrical faces".into(),
                ));
            }
        };
        map.insert(f, (new, face.same_sense));
    }
    tweak(body, &map, feature)
}

/// Replace Face: the faces take the surface of `target` (another body's
/// face or a construction plane); the faces around them extend or shrink to
/// meet it.
pub fn replace_face(
    body: &Body,
    faces: &[FaceId],
    target: &Surface,
    feature: u32,
) -> ModelResult<Body> {
    if faces.is_empty() {
        return Err(ModelError::Degenerate("select the faces to replace".into()));
    }
    let mut map = BTreeMap::new();
    for &f in faces {
        // The outward side: the side the old face pointed to.
        let face = &body.faces[f];
        let p = body.vertices[body.face_vertices(f)[0]].point;
        let (u, v) = face.surface.closest_point(p);
        let n_old = body.face_normal_at(f, Vec2::new(u, v));
        let (tu, tv) = target.closest_point(p);
        let n_new = target.normal(tu, tv);
        map.insert(f, (target.clone(), n_old.dot(n_new) >= 0.0));
    }
    tweak(body, &map, feature)
}

/// Emboss (SOLID > CREATE > Emboss): the regions of `prism` (sketch
/// profiles extruded through the body along their sketch normal) raised
/// `depth` off `faces`, or sunk `depth` into them when `deboss`; on a
/// curved face the profiles are projected onto it.
pub fn emboss(
    body: &Body,
    faces: &[FaceId],
    prism: &Body,
    depth: f64,
    deboss: bool,
    feature: u32,
) -> ModelResult<Body> {
    if depth <= body.tol.linear * 10.0 {
        return Err(ModelError::Degenerate("the depth must be positive".into()));
    }
    if faces.is_empty() {
        return Err(ModelError::Degenerate("select the faces to emboss".into()));
    }
    let out = if deboss {
        // What the profiles take out, down to the face moved in.
        let inner = offset_face(body, faces, -depth, feature)?;
        let cut = boolean(prism, &inner, BoolOp::Subtract, feature)?;
        boolean(body, &cut, BoolOp::Subtract, feature)?
    } else {
        // The skin over the faces moved out, where the profiles cross it.
        let outer = offset_face(body, faces, depth, feature)?;
        let skin = boolean(&outer, body, BoolOp::Subtract, feature)?;
        let raised = boolean(prism, &skin, BoolOp::Intersect, feature)?;
        if raised.faces.is_empty() {
            return Err(ModelError::InvalidProfile(
                "the profiles miss the faces".into(),
            ));
        }
        boolean(body, &raised, BoolOp::Union, feature)?
    };
    Ok(out)
}

#[cfg(test)]
mod shell_tests;
#[cfg(test)]
mod tests;

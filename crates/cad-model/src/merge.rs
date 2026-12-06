//! Face merging: adjacent faces that lie on one surface become one face,
//! the edges between them are dissolved and collinear edges joined, so that
//! a Combine or an extrude of adjacent profiles shows a single face
//! (`docs/kernel.md`, "Face merging"; `docs/behaviour/
//! solid-modify-construct.md`, COM-01..04).

use crate::builder::loop_uv_area;
use cad_brep::{Body, CoedgeId, EdgeId, FaceId, TopoName, VertexId};
use cad_geom::pcurve::fit_pcurve_hinted;
use cad_geom::{Curve2, Curve3, Surface, TessTol};
use cad_math::{DAffine2, Interval, Point3, Tolerance, Vec2};
use std::collections::{HashMap, HashSet};

/// What a merge did: the faces dissolved into others, `(old name, the
/// name of the face it is part of now)`, and the edges joined,
/// `(the name of the edge that went, the name of the edge it is part of)`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Merged {
    /// The dissolved faces.
    pub faces: Vec<(TopoName, TopoName)>,
    /// The joined edges.
    pub edges: Vec<(TopoName, TopoName)>,
}

/// Merges the faces of `body` that lie on one surface and touch along an
/// edge (coplanar planes facing the same way, cylinders about one axis
/// with one radius, and likewise cones, spheres and tori), dissolving the
/// edges between them, then joins the collinear and co-circular edges
/// left meeting at vertices of two edges. The merged face keeps the name
/// of the face that contributed the larger area; the dissolved names are
/// recorded on the body ([`Body::dissolved`]) and returned.
pub fn merge_faces(body: &mut Body) -> Merged {
    let mut out = Merged::default();
    if body.is_mesh() {
        return out;
    }
    let groups = groups(body);
    if groups.is_empty() {
        join_edges(body, &mut out);
        return out;
    }
    let areas = face_areas(body);
    for g in groups {
        if let Some(pairs) = merge_group(body, &g, &areas) {
            out.faces.extend(pairs);
        }
    }
    join_edges(body, &mut out);
    body.dissolved.extend(out.faces.iter().copied());
    out
}

/// Whether faces `a` and `b` (the two faces of edge `e`) lie on one
/// surface and face the same way.
fn same_surface(body: &Body, e: EdgeId, a: FaceId, b: FaceId) -> bool {
    let tol = body.tol;
    let (sa, sb) = (&body.faces[a].surface, &body.faces[b].surface);
    let edge = &body.edges[e];
    let t = edge.interval.mid();
    let normal = |f: FaceId| -> Option<cad_math::Vec3> {
        let c = edge
            .coedges
            .iter()
            .copied()
            .find(|&c| body.coedge_face(c) == f)?;
        let uv = body.coedges[c].pcurve.eval(t);
        Some(body.face_normal_at(f, uv))
    };
    let (Some(na), Some(nb)) = (normal(a), normal(b)) else {
        return false;
    };
    if !tol.dir_eq(na, nb) {
        return false;
    }
    let near = |p: Point3, q: Point3| p.distance(q) <= tol.linear * 10.0;
    let on_axis = |p: Point3, origin: Point3, axis: cad_math::Vec3| {
        (p - origin).cross(axis).length() <= tol.linear * 10.0
    };
    let len_eq = |x: f64, y: f64| (x - y).abs() <= tol.linear * 10.0;
    match (sa, sb) {
        (Surface::Plane(pa), Surface::Plane(pb)) => {
            tol.dir_parallel(pa.frame.z, pb.frame.z)
                && pa.frame.plane().signed_distance(pb.frame.origin).abs() <= tol.linear * 10.0
        }
        (Surface::Cylinder(ca), Surface::Cylinder(cb)) => {
            tol.dir_parallel(ca.frame.z, cb.frame.z)
                && on_axis(cb.frame.origin, ca.frame.origin, ca.frame.z)
                && len_eq(ca.radius, cb.radius)
        }
        (Surface::Cone(ca), Surface::Cone(cb)) => {
            let apex = |c: &cad_geom::surface::Cone| {
                let ta = c.half_angle.tan();
                if ta.abs() < 1e-15 {
                    None
                } else {
                    Some(c.frame.origin - c.frame.z * (c.radius / ta))
                }
            };
            match (apex(ca), apex(cb)) {
                (Some(pa), Some(pb)) => {
                    tol.dir_eq(ca.frame.z, cb.frame.z)
                        && near(pa, pb)
                        && tol.angle_eq(ca.half_angle, cb.half_angle)
                }
                _ => false,
            }
        }
        (Surface::Sphere(ca), Surface::Sphere(cb)) => {
            near(ca.frame.origin, cb.frame.origin) && len_eq(ca.radius, cb.radius)
        }
        (Surface::Torus(ta), Surface::Torus(tb)) => {
            tol.dir_parallel(ta.frame.z, tb.frame.z)
                && near(ta.frame.origin, tb.frame.origin)
                && len_eq(ta.major, tb.major)
                && len_eq(ta.minor, tb.minor)
        }
        _ => false,
    }
}

/// The groups of faces to merge (each in arena order, the groups by
/// their first face), with the edges between the group's faces.
fn groups(body: &Body) -> Vec<Vec<FaceId>> {
    let faces: Vec<FaceId> = body.faces.ids();
    let index: HashMap<FaceId, usize> = faces.iter().enumerate().map(|(i, &f)| (f, i)).collect();
    let mut parent: Vec<usize> = (0..faces.len()).collect();
    fn find(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let mut any = false;
    for (e, edge) in body.edges.iter() {
        if edge.degenerate || edge.coedges.len() != 2 {
            continue;
        }
        let (a, b) = (
            body.coedge_face(edge.coedges[0]),
            body.coedge_face(edge.coedges[1]),
        );
        if a == b || !same_surface(body, e, a, b) {
            continue;
        }
        let (ra, rb) = (find(&mut parent, index[&a]), find(&mut parent, index[&b]));
        if ra != rb {
            parent[ra.max(rb)] = ra.min(rb);
            any = true;
        }
    }
    if !any {
        return Vec::new();
    }
    let mut groups: Vec<Vec<FaceId>> = Vec::new();
    let mut slot: HashMap<usize, usize> = HashMap::new();
    for (i, &f) in faces.iter().enumerate() {
        let r = find(&mut parent, i);
        let g = *slot.entry(r).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[g].push(f);
    }
    groups.retain(|g| g.len() > 1);
    groups
}

/// The area of every face (tessellated coarsely).
fn face_areas(body: &Body) -> HashMap<FaceId, f64> {
    let mesh = cad_brep::tessellate(body, &TessTol::default());
    let mut areas = HashMap::new();
    for fm in &mesh.faces {
        let Some(f) = fm.face else { continue };
        let mut a = 0.0;
        for tri in fm.indices.as_chunks::<3>().0 {
            let (p, q, r) = (
                fm.positions[tri[0] as usize],
                fm.positions[tri[1] as usize],
                fm.positions[tri[2] as usize],
            );
            a += 0.5 * (q - p).cross(r - p).length();
        }
        areas.insert(f, a);
    }
    areas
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

/// A loop of the merged face: its coedges `(edge, forward, pcurve on the
/// keeper's surface)` in order.
type Ring = Vec<(EdgeId, bool, Curve2)>;

/// Merges one group of faces; `None` leaves the body as it was.
fn merge_group(
    body: &mut Body,
    group: &[FaceId],
    areas: &HashMap<FaceId, f64>,
) -> Option<Vec<(TopoName, TopoName)>> {
    let tol = body.tol;
    let in_group: HashSet<FaceId> = group.iter().copied().collect();
    let keeper = *group
        .iter()
        .max_by(|&&a, &&b| {
            areas
                .get(&a)
                .copied()
                .unwrap_or(0.0)
                .total_cmp(&areas.get(&b).copied().unwrap_or(0.0))
        })
        .unwrap();
    let surface = body.faces[keeper].surface.clone();
    let same_sense = body.faces[keeper].same_sense;
    // The edges between the group's faces, by name (the order seams are
    // chosen in).
    let mut shared: Vec<EdgeId> = body
        .edges
        .iter()
        .filter(|(_, e)| {
            e.coedges.len() == 2
                && !e.degenerate
                && e.coedges
                    .iter()
                    .all(|&c| in_group.contains(&body.coedge_face(c)))
                && body.coedge_face(e.coedges[0]) != body.coedge_face(e.coedges[1])
        })
        .map(|(id, _)| id)
        .collect();
    shared.sort_by_key(|&e| (body.edges[e].name.feature, body.edges[e].name.tag));
    let mut seams: Vec<EdgeId> = Vec::new();
    let rings = loop {
        let dissolved: HashSet<EdgeId> = shared
            .iter()
            .copied()
            .filter(|e| !seams.contains(e))
            .collect();
        let rings = walk(body, group, &dissolved)?;
        // Every loop must close in parameter space; one that winds round a
        // period needs a seam.
        let fitted: Vec<Ring> = rings
            .iter()
            .map(|r| fit_ring(body, r, &surface, keeper, &tol))
            .collect();
        let winds = fitted.iter().any(|r| {
            let (e0, f0, pc0) = &r[0];
            let (e1, f1, pc1) = &r[r.len() - 1];
            let start = pc0.eval(if *f0 {
                body.edges[*e0].interval.t0
            } else {
                body.edges[*e0].interval.t1
            });
            let end = pc1.eval(if *f1 {
                body.edges[*e1].interval.t1
            } else {
                body.edges[*e1].interval.t0
            });
            let gap = end - start;
            let off = |g: f64, period: Option<f64>| match period {
                Some(p) => (g / p).round().abs() >= 1.0,
                None => false,
            };
            off(gap.x, surface.period_u()) || off(gap.y, surface.period_v())
        });
        if !winds {
            break fitted;
        }
        let next = shared.iter().copied().find(|e| !seams.contains(e))?;
        seams.push(next);
    };
    // The new face, its loops, and which is the outer one.
    let face = body.add_face(surface.clone(), same_sense, body.faces[keeper].name);
    let mut loops = Vec::with_capacity(rings.len());
    for ring in &rings {
        let lp = body.add_loop(face, false);
        for (e, fwd, pc) in ring {
            body.add_coedge(lp, *e, *fwd, pc.clone());
        }
        loops.push(lp);
    }
    let areas_uv: Vec<f64> = loops.iter().map(|&l| loop_uv_area(body, l)).collect();
    let sign = if same_sense { 1.0 } else { -1.0 };
    let outer = (0..loops.len())
        .filter(|&i| areas_uv[i] * sign > 0.0)
        .max_by(|&i, &j| (areas_uv[i] * sign).total_cmp(&(areas_uv[j] * sign)));
    let positive = areas_uv.iter().filter(|&&a| a * sign > 0.0).count();
    let Some(outer) = outer.filter(|_| positive == 1) else {
        // Not a face: put things back.
        body.remove_face(face);
        return None;
    };
    body.loops[loops[outer]].outer = true;
    let mut order = vec![loops[outer]];
    order.extend(loops.iter().copied().filter(|&l| l != loops[outer]));
    body.faces[face].loops = order;
    let shell = body.faces[keeper].shell;
    body.faces[face].shell = shell;
    if let Some(s) = shell {
        body.shells[s].faces.push(face);
    }
    let keeper_name = body.faces[keeper].name;
    let mut pairs = Vec::new();
    for &f in group {
        if f != keeper {
            pairs.push((body.faces[f].name, keeper_name));
        }
        body.remove_face(f);
    }
    Some(pairs)
}

/// The loops of the union of `group`'s faces with `dissolved` edges gone:
/// the walk follows each loop and, at a dissolved edge, crosses to the
/// other face and continues after the partner coedge. Each loop's coedges
/// as `(coedge, edge, forward)`.
fn walk(body: &Body, group: &[FaceId], dissolved: &HashSet<EdgeId>) -> Option<Vec<Vec<CoedgeId>>> {
    let successor = |c: CoedgeId| -> CoedgeId {
        let lp = &body.loops[body.coedges[c].owner];
        let i = lp.coedges.iter().position(|&x| x == c).unwrap();
        lp.coedges[(i + 1) % lp.coedges.len()]
    };
    let partner = |c: CoedgeId| -> Option<CoedgeId> {
        let e = &body.edges[body.coedges[c].edge];
        e.coedges.iter().copied().find(|&x| x != c)
    };
    let total: usize = group
        .iter()
        .flat_map(|&f| body.faces[f].loops.iter())
        .map(|&l| body.loops[l].coedges.len())
        .sum();
    let next = |c: CoedgeId| -> Option<CoedgeId> {
        let mut s = successor(c);
        for _ in 0..total {
            if !dissolved.contains(&body.coedges[s].edge) {
                return Some(s);
            }
            s = successor(partner(s)?);
        }
        None
    };
    let mut seen: HashSet<CoedgeId> = HashSet::new();
    let mut rings = Vec::new();
    for &f in group {
        for &l in &body.faces[f].loops {
            for &c in &body.loops[l].coedges {
                if seen.contains(&c) || dissolved.contains(&body.coedges[c].edge) {
                    continue;
                }
                let mut ring = vec![c];
                seen.insert(c);
                let mut cur = c;
                for _ in 0..total {
                    let n = next(cur)?;
                    if n == c {
                        break;
                    }
                    if !seen.insert(n) {
                        return None;
                    }
                    ring.push(n);
                    cur = n;
                }
                rings.push(ring);
            }
        }
    }
    Some(rings)
}

/// The pcurves of a ring's coedges on the keeper's surface, continuous in
/// parameter space: the keeper's own coedges keep theirs (shifted by
/// periods to continue the loop), the others are fitted with the previous
/// end as the hint.
fn fit_ring(
    body: &Body,
    ring: &[CoedgeId],
    surface: &Surface,
    keeper: FaceId,
    tol: &Tolerance,
) -> Ring {
    let mut out: Ring = Vec::with_capacity(ring.len());
    let mut hint: Option<Vec2> = None;
    for &c in ring {
        let ce = &body.coedges[c];
        let e = &body.edges[ce.edge];
        let t_start = if ce.forward {
            e.interval.t0
        } else {
            e.interval.t1
        };
        let t_end = if ce.forward {
            e.interval.t1
        } else {
            e.interval.t0
        };
        let own =
            body.coedge_face(c) == keeper || body.faces[body.coedge_face(c)].surface == *surface;
        let pc = if own {
            match hint {
                Some(h) => align(ce.pcurve.clone(), surface, t_start, h),
                None => ce.pcurve.clone(),
            }
        } else {
            fit_pcurve_hinted(
                &e.curve,
                e.interval,
                surface,
                tol,
                tol.linear,
                hint,
                !ce.forward,
            )
        };
        hint = Some(pc.eval(t_end));
        out.push((ce.edge, ce.forward, pc));
    }
    out
}

/// Joins the edges meeting at vertices of exactly two edges that lie on
/// one line or circle and bound the same two faces.
fn join_edges(body: &mut Body, out: &mut Merged) {
    let tol = body.tol;
    let vertices: Vec<VertexId> = body.vertices.ids();
    for v in vertices {
        let Some(vertex) = body.vertices.get(v) else {
            continue;
        };
        let es = vertex.edges.clone();
        if es.len() != 2 || es[0] == es[1] {
            continue;
        }
        let (e1, e2) = (es[0], es[1]);
        let (a, b) = (&body.edges[e1], &body.edges[e2]);
        if a.degenerate || b.degenerate || a.coedges.len() != 2 || b.coedges.len() != 2 {
            continue;
        }
        if a.start == a.end || b.start == b.end {
            continue;
        }
        let fa: HashSet<FaceId> = body.edge_faces(e1).into_iter().collect();
        let fb: HashSet<FaceId> = body.edge_faces(e2).into_iter().collect();
        if fa != fb || fa.len() != 2 {
            continue;
        }
        // The merged curve: `a`'s, extended over `b`'s length.
        let (span_b, same) = match (&a.curve, &b.curve) {
            (Curve3::Line(la), Curve3::Line(lb)) => {
                let (da, db) = (la.dir.normalize(), lb.dir.normalize());
                if !tol.dir_parallel(da, db) {
                    continue;
                }
                (body.edge_length(e2) / la.dir.length(), true)
            }
            (Curve3::Circle(ca), Curve3::Circle(cb)) => {
                if !tol.dir_parallel(ca.frame.z, cb.frame.z)
                    || ca.frame.origin.distance(cb.frame.origin) > tol.linear * 10.0
                    || (ca.radius - cb.radius).abs() > tol.linear * 10.0
                {
                    continue;
                }
                (b.interval.length(), true)
            }
            _ => (0.0, false),
        };
        if !same {
            continue;
        }
        let a_ends_at_v = a.end == v;
        let far = if b.start == v { b.end } else { b.start };
        let iv = if a_ends_at_v {
            Interval::raw(a.interval.t0, a.interval.t1 + span_b)
        } else {
            Interval::raw(a.interval.t0 - span_b, a.interval.t1)
        };
        let (start, end) = if a_ends_at_v {
            (a.start, far)
        } else {
            (far, a.end)
        };
        // The far vertex must be where the extended curve says it is.
        let want = a.curve.eval(if a_ends_at_v { iv.t1 } else { iv.t0 });
        if want.distance(body.vertices[far].point) > tol.linear * 10.0 {
            continue;
        }
        // Two arcs closing a circle become a ring (a cap's edge); two
        // lines never close.
        let ring = start == end;
        if ring && !matches!(a.curve, Curve3::Circle(_)) {
            continue;
        }
        let (name, gone) = if body.edge_length(e1) >= body.edge_length(e2) {
            (a.name, b.name)
        } else {
            (b.name, a.name)
        };
        let etol = a.tolerance.max(b.tolerance);
        let curve = a.curve.clone();
        let merged = body.add_edge(curve, iv, start, end, name);
        body.edges[merged].tolerance = etol;
        // In each face's loop, the two coedges become one.
        let mut ok = true;
        let mut replaced: Vec<(cad_brep::LoopId, usize, CoedgeId, CoedgeId)> = Vec::new();
        for c1 in body.edges[e1].coedges.clone() {
            let lp = body.coedges[c1].owner;
            let cs = body.loops[lp].coedges.clone();
            let n = cs.len();
            let i = cs.iter().position(|&x| x == c1).unwrap();
            let fwd = body.coedges[c1].forward;
            // `b`'s coedge follows `a`'s when `a` is traversed towards `v`.
            let towards_v = fwd == a_ends_at_v;
            let j = if towards_v {
                (i + 1) % n
            } else {
                (i + n - 1) % n
            };
            let c2 = cs[j];
            if body.coedges[c2].edge != e2 || n < 2 || (n == 2 && !ring) {
                ok = false;
                break;
            }
            replaced.push((lp, if towards_v { i } else { j }, c1, c2));
        }
        if !ok {
            body.remove_edge(merged);
            continue;
        }
        for (lp, pos, c1, c2) in replaced {
            let fwd = body.coedges[c1].forward;
            let face = body.loops[lp].face;
            let surface = body.faces[face].surface.clone();
            for c in [c1, c2] {
                body.loops[lp].coedges.retain(|&x| x != c);
                let e = body.coedges[c].edge;
                body.edges[e].coedges.retain(|x| *x != c);
                body.coedges.remove(c);
            }
            // The merged coedge goes where the pair began (at the end
            // when the pair wrapped round the loop), continuing in
            // parameter space from the coedge before it.
            let pos = pos.min(body.loops[lp].coedges.len());
            let hint = (!body.loops[lp].coedges.is_empty()).then(|| {
                let n = body.loops[lp].coedges.len();
                body.coedge_uv_end(body.loops[lp].coedges[(pos + n - 1) % n])
            });
            let pc = fit_pcurve_hinted(
                &body.edges[merged].curve,
                iv,
                &surface,
                &tol,
                tol.linear,
                hint,
                !fwd,
            );
            let c = body.coedges.insert(cad_brep::Coedge {
                edge: merged,
                forward: fwd,
                pcurve: pc,
                owner: lp,
            });
            body.edges[merged].coedges.push(c);
            body.loops[lp].coedges.insert(pos, c);
        }
        body.remove_edge(e1);
        body.remove_edge(e2);
        out.edges.push((gone, name));
    }
}

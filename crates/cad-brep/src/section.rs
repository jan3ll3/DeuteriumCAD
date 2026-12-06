//! Plane sections: the curves where a plane cuts the faces of a body
//! (Project / Include > Intersect, "project cut edges").
//!
//! Each face's surface is intersected with the plane: a planar face gives
//! a line, the analytic pairs `cad_geom::ssi` solves in closed form give
//! exact lines, circles and ellipses (cylinders at any angle, spheres,
//! cones and tori cut across their axis), and every other face goes
//! through the general marching intersector. Each intersection curve is
//! then trimmed to the face: it is split where the face's boundary edges
//! meet the plane, and the pieces whose mid point lies inside the face are
//! kept. Edges lying in the plane are reported once, as themselves, rather
//! than once per face along them, so a plane through an edge or a vertex
//! gives no duplicates and a plane on a face gives the face's outline.
//! Pieces that continue one another on the same line, circle or ellipse
//! (across a seam or between faces) are merged, so a plane through a box
//! gives four lines and one through a cylinder a circle, an ellipse or two
//! lines.

use crate::tess::{EdgePolyline, FaceUvLoops, UvContainment, face_uv_loops};
use crate::topo::{Body, EdgeId, FaceId};
use cad_geom::intersect3::curve_surface;
use cad_geom::ssi::{UvRect, surface_surface};
use cad_geom::{Curve3, Line3, Surface, TessTol};
use cad_math::{Aabb2, Aabb3, Frame, Interval, Plane, Point3, Tolerance, Vec2};
use rayon::prelude::*;
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

/// A curve where a plane cuts a body.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionCurve {
    /// The curve; it lies in the plane.
    pub curve: Curve3,
    /// Parameter range of the section on `curve`. Circles and ellipses may
    /// run past `2π` when a piece crosses their parameter origin.
    pub interval: Interval,
    /// Is the section a closed loop (a full circle, ellipse or closed
    /// spline)?
    pub closed: bool,
    /// The face the curve lies on: the first of `faces`.
    pub face: FaceId,
    /// Every face the curve lies on, sorted: one face for a curve across a
    /// face, the faces along an edge for an edge lying in the plane, and
    /// all the contributing faces when pieces of several faces were merged.
    pub faces: Vec<FaceId>,
}

impl SectionCurve {
    /// Start point.
    pub fn start(&self) -> Point3 {
        self.curve.eval(self.interval.t0)
    }

    /// End point (the start point again for closed sections).
    pub fn end(&self) -> Point3 {
        self.curve.eval(self.interval.t1)
    }

    /// The point at the middle of the parameter range.
    pub fn mid(&self) -> Point3 {
        self.curve.eval(self.interval.mid())
    }

    /// Arc length.
    pub fn length(&self) -> f64 {
        self.curve.length(self.interval)
    }

    /// Distance from `p` to the section curve.
    pub fn distance(&self, p: Point3) -> f64 {
        self.curve.closest_point_in(p, self.interval).1.distance(p)
    }
}

/// Distance within which section points count as lying in the plane, on
/// an intersection curve or on an edge (looser than the modelling
/// resolution so that marched intersection curves, fitted to ten times
/// the resolution, still pick up the boundary points they pass through).
pub fn coincidence_tol(tol: &Tolerance) -> f64 {
    tol.linear * 100.0
}

/// Largest distance from the plane of a curve piece, sampled.
pub fn max_plane_distance(curve: &Curve3, interval: Interval, plane: &Plane) -> f64 {
    (0..=SAMPLES)
        .map(|i| {
            plane
                .signed_distance(curve.eval(interval.lerp(i as f64 / SAMPLES as f64)))
                .abs()
        })
        .fold(0.0, f64::max)
}

/// Samples used to decide whether an edge lies in the plane.
const SAMPLES: usize = 16;

/// The curves where `plane` cuts the faces of `body`, sorted by face and
/// then by parameter. A plane missing the body gives nothing; a plane
/// that only touches it at isolated points gives nothing either.
pub fn section(body: &Body, plane: &Plane, tol: &Tolerance) -> Vec<SectionCurve> {
    let ctx = Ctx::new(body, plane, tol);
    let mut pieces: Vec<Piece> = Vec::new();
    // Edges lying in the plane, once each.
    for (eid, edge) in body.edges.iter() {
        if !ctx.edges[&eid].in_plane {
            continue;
        }
        let mut faces: Vec<FaceId> = body.edge_faces(eid).into_iter().collect();
        faces.sort();
        faces.dedup();
        if faces.is_empty() {
            continue;
        }
        pieces.push(Piece {
            curve: edge.curve.clone(),
            interval: edge.interval,
            closed: edge.start == edge.end,
            faces,
        });
    }
    // Curves across faces; faces are independent, so they are cut in
    // parallel and gathered in face order.
    let face_ids: Vec<FaceId> = body.faces.ids();
    let per_face: Vec<Vec<Piece>> = face_ids
        .par_iter()
        .map(|&fid| face_pieces(&ctx, fid))
        .collect();
    pieces.extend(per_face.into_iter().flatten());
    let mut out = merge(pieces, ctx.on);
    out.sort_by(|a, b| {
        a.face
            .cmp(&b.face)
            .then(a.interval.t0.total_cmp(&b.interval.t0))
            .then_with(|| {
                let (p, q) = (a.start(), b.start());
                p.x.total_cmp(&q.x)
                    .then(p.y.total_cmp(&q.y))
                    .then(p.z.total_cmp(&q.z))
            })
    });
    out
}

/// What the plane does to one edge.
struct EdgeInfo {
    /// The whole edge lies in the plane.
    in_plane: bool,
    /// Points where the edge meets the plane (its end points when it lies
    /// in the plane).
    points: Vec<Point3>,
    /// Bounding box of the edge.
    bbox: Aabb3,
}

/// Shared state of one section computation.
struct Ctx<'a> {
    body: &'a Body,
    plane: Plane,
    /// The plane as a surface, for the surface/surface intersector.
    surface: Surface,
    frame: Frame,
    tol: Tolerance,
    /// See [`coincidence_tol`].
    on: f64,
    /// Fit tolerance of marched intersection curves.
    fit_tol: f64,
    /// Points closer than this to a face's boundary are classified against
    /// the exact boundary edges rather than the loop polygons.
    band: f64,
    edges: HashMap<EdgeId, EdgeInfo>,
    /// Edge tessellations behind the face loop polygons.
    polylines: HashMap<EdgeId, EdgePolyline>,
}

impl<'a> Ctx<'a> {
    fn new(body: &'a Body, plane: &Plane, tol: &Tolerance) -> Self {
        let frame = Frame::from_plane(plane);
        let surface = Surface::plane(frame);
        let on = coincidence_tol(tol);
        let band = tol.linear * 1e4;
        // The loop polygons only decide points farther than `band` from
        // the boundary, so they must be accurate to a fraction of it.
        let loop_tess = TessTol {
            chord: band / 4.0,
            angle: 10f64.to_radians(),
            max_len: 0.0,
        };
        let ids: Vec<EdgeId> = body.edges.ids();
        let analysed: Vec<(EdgeId, EdgeInfo, EdgePolyline)> = ids
            .par_iter()
            .map(|&eid| {
                let edge = &body.edges[eid];
                let in_plane =
                    !edge.degenerate && max_plane_distance(&edge.curve, edge.interval, plane) <= on;
                let mut points: Vec<Point3> = Vec::new();
                if edge.degenerate {
                    let p = edge.curve.eval(edge.interval.t0);
                    if plane.signed_distance(p).abs() <= on {
                        points.push(p);
                    }
                } else if in_plane {
                    push_unique(&mut points, edge.curve.eval(edge.interval.t0), on);
                    push_unique(&mut points, edge.curve.eval(edge.interval.t1), on);
                } else {
                    for hit in curve_surface(&edge.curve, edge.interval, &surface, tol) {
                        push_unique(&mut points, hit.p, on);
                    }
                }
                let bbox = if edge.degenerate {
                    let p = edge.curve.eval(edge.interval.t0);
                    Aabb3::new(p, p)
                } else {
                    edge.curve.bbox(edge.interval)
                };
                let params = body.edge_params(eid, &loop_tess);
                let pts = params.iter().map(|&t| edge.curve.eval(t)).collect();
                let polyline = EdgePolyline {
                    edge: eid,
                    params,
                    points: pts,
                };
                (
                    eid,
                    EdgeInfo {
                        in_plane,
                        points,
                        bbox,
                    },
                    polyline,
                )
            })
            .collect();
        let mut edges = HashMap::with_capacity(analysed.len());
        let mut polylines = HashMap::with_capacity(analysed.len());
        for (eid, info, pl) in analysed {
            edges.insert(eid, info);
            polylines.insert(eid, pl);
        }
        Self {
            body,
            plane: *plane,
            surface,
            frame,
            tol: *tol,
            on,
            fit_tol: (tol.linear * 10.0).max(1e-9),
            band,
            edges,
            polylines,
        }
    }
}

fn push_unique(points: &mut Vec<Point3>, p: Point3, eps: f64) {
    if !points.iter().any(|q| q.distance(p) <= eps) {
        points.push(p);
    }
}

/// A trimmed piece of a section curve before merging.
#[derive(Clone, Debug)]
struct Piece {
    curve: Curve3,
    interval: Interval,
    closed: bool,
    faces: Vec<FaceId>,
}

/// The pieces of the section curves of one face that lie inside it.
fn face_pieces(ctx: &Ctx, fid: FaceId) -> Vec<Piece> {
    let body = ctx.body;
    let face = &body.faces[fid];
    // Where the boundary meets the plane: every section piece of the face
    // starts and ends at one of these points.
    let mut points: Vec<Point3> = Vec::new();
    for e in body.face_edges(fid) {
        for p in &ctx.edges[&e].points {
            push_unique(&mut points, *p, ctx.on);
        }
    }
    let mut loops: Option<FaceUvLoops> = None;
    // A face without any boundary (an imported sphere bounded by vertex
    // loops only, say) covers its whole surface.
    let whole = body.face_coedges(fid).is_empty();
    let candidates: Vec<(Curve3, Interval, bool)> = match &face.surface {
        Surface::Plane(ps) => {
            // Parallel planes do not cross; a coplanar face is reported by
            // its boundary edges, which lie in the plane.
            match ps.frame.plane().intersect_plane(&ctx.plane, &ctx.tol) {
                Some((origin, dir)) => vec![(
                    Curve3::Line(Line3 { origin, dir }),
                    Interval::raw(f64::NEG_INFINITY, f64::INFINITY),
                    false,
                )],
                None => vec![],
            }
        }
        surface => {
            let rect = if whole {
                let (u, v) = surface.domain();
                if ![u.t0, u.t1, v.t0, v.t1].iter().all(|x| x.is_finite()) {
                    return vec![];
                }
                UvRect::new(u, v)
            } else {
                let l = face_uv_loops(body, fid, &ctx.polylines);
                let bb = l.outer_bbox();
                loops = Some(l);
                if bb.is_empty() {
                    return vec![];
                }
                seed_rect(surface, &bb)
            };
            let reach = surface.bbox(rect.u, rect.v);
            let (lo, hi) = reach
                .corners()
                .iter()
                .map(|c| ctx.plane.signed_distance(*c))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
                    (lo.min(d), hi.max(d))
                });
            if lo > ctx.on || hi < -ctx.on {
                return vec![];
            }
            let prect = plane_rect(ctx, &reach);
            let res = surface_surface(surface, &rect, &ctx.surface, &prect, &ctx.tol, ctx.fit_tol);
            if res.coincident {
                vec![]
            } else {
                res.curves
                    .into_iter()
                    .map(|c| (c.curve, c.interval, c.closed))
                    .collect()
            }
        }
    };
    if candidates.is_empty() || (whole && matches!(face.surface, Surface::Plane(_))) {
        return vec![];
    }
    let loops = loops.unwrap_or_else(|| face_uv_loops(body, fid, &ctx.polylines));
    let classifier = Classifier::new(ctx, fid, loops);
    let mut out = Vec::new();
    for (curve, interval, closed) in candidates {
        for (iv, piece_closed) in split(ctx, &curve, interval, closed, &points) {
            if whole || classifier.inside(curve.eval(iv.mid())) {
                out.push(Piece {
                    curve: curve.clone(),
                    interval: iv,
                    closed: piece_closed,
                    faces: vec![fid],
                });
            }
        }
    }
    out
}

/// Parameter rectangle in which to look for a face's section curves: the
/// loop bounds expanded slightly, but never beyond one period of a
/// periodic surface so that marched curves cannot overlap themselves.
fn seed_rect(surface: &Surface, bb: &Aabb2) -> UvRect {
    let margin = bb.diagonal() * 0.02 + 1e-6;
    let axis = |lo: f64, hi: f64, period: Option<f64>| -> Interval {
        let (mut a, mut b) = (lo - margin, hi + margin);
        if let Some(p) = period {
            if hi - lo >= p - 1e-9 {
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

/// Parameter rectangle of the cutting plane covering a box.
fn plane_rect(ctx: &Ctx, b: &Aabb3) -> UvRect {
    let r = Aabb2::from_points(b.corners().iter().map(|c| ctx.frame.world_to_uv(*c)));
    let margin = r.diagonal() * 0.1 + 1.0;
    let r = r.expanded(margin);
    UvRect::new(
        Interval::new(r.min.x, r.max.x),
        Interval::new(r.min.y, r.max.y),
    )
}

/// Splits a section curve of a face at the boundary points lying on it.
/// Returns the pieces with their closed flags (a piece is closed when it
/// is the whole of a closed curve).
fn split(
    ctx: &Ctx,
    curve: &Curve3,
    interval: Interval,
    closed: bool,
    points: &[Point3],
) -> Vec<(Interval, bool)> {
    let on = ctx.on;
    let mut ts: Vec<f64> = Vec::new();
    for p in points {
        let (t, q) = curve.closest_point(*p);
        if q.distance(*p) <= on {
            ts.push(t);
        }
    }
    let distinct = |ts: &mut Vec<f64>| {
        ts.sort_by(f64::total_cmp);
        let mut kept: Vec<f64> = Vec::with_capacity(ts.len());
        for &t in ts.iter() {
            if kept
                .last()
                .is_none_or(|&k| curve.eval(k).distance(curve.eval(t)) > on)
            {
                kept.push(t);
            }
        }
        *ts = kept;
    };
    let long_enough = |iv: &Interval| curve.length(*iv) > on;
    match curve {
        // A face is bounded: its part of an infinite line runs between
        // boundary points.
        Curve3::Line(_) => {
            distinct(&mut ts);
            ts.windows(2)
                .map(|w| Interval::raw(w[0], w[1]))
                .filter(long_enough)
                .map(|iv| (iv, false))
                .collect()
        }
        Curve3::Circle(_) | Curve3::Ellipse(_) => {
            let t0 = interval.t0;
            for t in &mut ts {
                *t = t0 + (*t - t0).rem_euclid(TAU);
            }
            distinct(&mut ts);
            if ts.len() > 1 && curve.eval(ts[0]).distance(curve.eval(ts[ts.len() - 1])) <= on {
                ts.pop();
            }
            match ts.len() {
                0 => vec![(Interval::raw(t0, t0 + TAU), true)],
                1 => vec![(Interval::raw(ts[0], ts[0] + TAU), true)],
                n => {
                    let mut out: Vec<(Interval, bool)> = ts
                        .windows(2)
                        .map(|w| (Interval::raw(w[0], w[1]), false))
                        .collect();
                    out.push((Interval::raw(ts[n - 1], ts[0] + TAU), false));
                    out.retain(|(iv, _)| long_enough(iv));
                    out
                }
            }
        }
        _ => {
            ts.retain(|t| interval.contains(*t, 1e-12 * interval.length().abs().max(1.0)));
            distinct(&mut ts);
            if ts.is_empty() {
                return vec![(interval, closed)];
            }
            let mut cuts = vec![interval.t0];
            cuts.extend(ts.iter().copied().filter(|&t| {
                curve.eval(t).distance(curve.eval(interval.t0)) > on
                    && curve.eval(t).distance(curve.eval(interval.t1)) > on
            }));
            cuts.push(interval.t1);
            if cuts.len() == 2 {
                return vec![(interval, closed)];
            }
            cuts.windows(2)
                .map(|w| Interval::raw(w[0], w[1]))
                .filter(long_enough)
                .map(|iv| (iv, false))
                .collect()
        }
    }
}

/// Point-in-face classification for points on a face's surface.
struct Classifier<'a> {
    ctx: &'a Ctx<'a>,
    face: FaceId,
    loops: FaceUvLoops,
    /// Coedges on the face's real boundary: seam edges (used twice by the
    /// face) and degenerate edges bound nothing.
    boundary: Vec<(EdgeId, bool)>,
}

impl<'a> Classifier<'a> {
    fn new(ctx: &'a Ctx<'a>, face: FaceId, loops: FaceUvLoops) -> Self {
        let body = ctx.body;
        let mut boundary = Vec::new();
        for c in body.face_coedges(face) {
            let ce = &body.coedges[c];
            let edge = &body.edges[ce.edge];
            if edge.degenerate {
                continue;
            }
            let uses = edge
                .coedges
                .iter()
                .filter(|&&o| body.coedge_face(o) == face)
                .count();
            if uses == 1 {
                boundary.push((ce.edge, ce.forward));
            }
        }
        Self {
            ctx,
            face,
            loops,
            boundary,
        }
    }

    /// Is `p` (a point on the face's surface) strictly inside the face?
    /// Points on the boundary are not: a piece running along an edge is
    /// reported by the edge.
    fn inside(&self, p: Point3) -> bool {
        let ctx = self.ctx;
        let body = ctx.body;
        // Near the boundary the loop polygons are not accurate enough:
        // decide by the side of the nearest boundary edge, on which the
        // face lies to the left of its coedge (seen from the face normal).
        let mut nearest: Option<(f64, Point3, f64, EdgeId, bool)> = None;
        for &(e, forward) in &self.boundary {
            if !ctx.edges[&e].bbox.contains(p, ctx.band) {
                continue;
            }
            let edge = &body.edges[e];
            let (t, q) = edge.curve.closest_point_in(p, edge.interval);
            let d = q.distance(p);
            if d <= ctx.band && nearest.is_none_or(|n| d < n.0) {
                nearest = Some((d, q, t, e, forward));
            }
        }
        if let Some((d, q, t, e, forward)) = nearest {
            if d <= ctx.on {
                return false;
            }
            let face = &body.faces[self.face];
            let (u, v) = face.surface.closest_point(q);
            let normal = body.face_normal_at(self.face, Vec2::new(u, v));
            let along = body.edges[e].curve.tangent(t);
            let along = if forward { along } else { -along };
            return (p - q).dot(normal.cross(along)) > 0.0;
        }
        let (u, v) = body.faces[self.face].surface.closest_point(p);
        self.loops.contains(Vec2::new(u, v), 0.0) == UvContainment::Inside
    }
}

// ---------------------------------------------------------------------
// Merging
// ---------------------------------------------------------------------

/// A group of pieces lying on one curve, with their intervals expressed
/// in the parameter of the group's representative curve.
struct Group {
    curve: Curve3,
    items: Vec<(Interval, bool, Vec<FaceId>)>,
}

/// Merges pieces that continue one another on the same curve.
fn merge(pieces: Vec<Piece>, on: f64) -> Vec<SectionCurve> {
    let mut groups: Vec<Group> = Vec::new();
    for p in pieces {
        match groups
            .iter_mut()
            .find(|g| same_curve(&g.curve, &p.curve, p.interval, on))
        {
            Some(g) => {
                let iv = reparam(&g.curve, &p.curve, p.interval);
                g.items.push((iv, p.closed, p.faces));
            }
            None => groups.push(Group {
                curve: p.curve,
                items: vec![(p.interval, p.closed, p.faces)],
            }),
        }
    }
    let mut out = Vec::new();
    for g in groups {
        let periodic = g.curve.period().is_some();
        for (interval, closed, mut faces) in merge_intervals(&g.curve, g.items, periodic, on) {
            faces.sort();
            faces.dedup();
            out.push(SectionCurve {
                curve: g.curve.clone(),
                interval,
                closed,
                face: faces[0],
                faces,
            });
        }
    }
    out
}

/// Does the piece `(c, iv)` lie on the curve `rep` (same line, circle or
/// ellipse, or the very same free-form curve)?
fn same_curve(rep: &Curve3, c: &Curve3, iv: Interval, on: f64) -> bool {
    let on_rep = |p: Point3| rep.closest_point(p).1.distance(p) <= on;
    match (rep, c) {
        (Curve3::Line(_), Curve3::Line(_)) => on_rep(c.eval(iv.t0)) && on_rep(c.eval(iv.t1)),
        // Three points fix a circle, five an ellipse.
        (Curve3::Circle(_), Curve3::Circle(_)) => {
            (0..3).all(|i| on_rep(c.eval(TAU * i as f64 / 3.0)))
        }
        (Curve3::Ellipse(_), Curve3::Ellipse(_)) => {
            (0..5).all(|i| on_rep(c.eval(TAU * i as f64 / 5.0)))
        }
        (Curve3::BSpline(_), Curve3::BSpline(_)) | (Curve3::Polyline(_), Curve3::Polyline(_)) => {
            rep == c
        }
        _ => false,
    }
}

/// The interval of `rep`'s parameter covering the piece `(c, iv)`.
fn reparam(rep: &Curve3, c: &Curve3, iv: Interval) -> Interval {
    match rep {
        Curve3::Line(l) => Interval::new(l.param(c.eval(iv.t0)), l.param(c.eval(iv.t1))),
        Curve3::Circle(_) | Curve3::Ellipse(_) => {
            // Equal circles and ellipses map parameters by t ↦ ±t + c, so
            // lengths are kept; the sense decides which end comes first.
            let tm = iv.mid();
            let (rm, _) = rep.closest_point(c.eval(tm));
            let same_sense = rep.deriv(rm).dot(c.deriv(tm)) >= 0.0;
            let first = if same_sense { iv.t0 } else { iv.t1 };
            let (start, _) = rep.closest_point(c.eval(first));
            let start = start.rem_euclid(TAU);
            Interval::raw(start, start + iv.length())
        }
        _ => iv,
    }
}

/// Merges overlapping or touching intervals of one curve.
fn merge_intervals(
    curve: &Curve3,
    mut items: Vec<(Interval, bool, Vec<FaceId>)>,
    periodic: bool,
    on: f64,
) -> Vec<(Interval, bool, Vec<FaceId>)> {
    let touches = |a: f64, b: f64| b <= a || curve.eval(a).distance(curve.eval(b)) <= on;
    if periodic {
        let full = |iv: &Interval| iv.length() >= TAU - 1e-9;
        if items.iter().any(|(iv, closed, _)| *closed || full(iv)) {
            let start = items
                .iter()
                .find(|(iv, closed, _)| *closed || full(iv))
                .map(|(iv, _, _)| iv.t0)
                .unwrap_or(0.0);
            let faces = items.into_iter().flat_map(|(_, _, f)| f).collect();
            return vec![(Interval::raw(start, start + TAU), true, faces)];
        }
        for (iv, _, _) in &mut items {
            let start = iv.t0.rem_euclid(TAU);
            *iv = Interval::raw(start, start + iv.length());
        }
        items.sort_by(|a, b| a.0.t0.total_cmp(&b.0.t0));
        let mut merged: Vec<(Interval, bool, Vec<FaceId>)> = Vec::new();
        for (iv, _, faces) in items {
            match merged.last_mut() {
                Some((cur, _, cf)) if touches(cur.t1, iv.t0) => {
                    cur.t1 = cur.t1.max(iv.t1);
                    cf.extend(faces);
                }
                _ => merged.push((iv, false, faces)),
            }
        }
        // The last piece may run on into the first one across 2π.
        if merged.len() > 1 {
            let first = merged[0].0;
            let last = merged[merged.len() - 1].0;
            if touches(last.t1, first.t0 + TAU) {
                let (_, _, faces) = merged.remove(0);
                let n = merged.len();
                let (cur, _, cf) = &mut merged[n - 1];
                cur.t1 = cur.t1.max(first.t1 + TAU);
                cf.extend(faces);
            }
        }
        for (iv, closed, _) in &mut merged {
            if full(iv) || (iv.length() > PI && curve.eval(iv.t0).distance(curve.eval(iv.t1)) <= on)
            {
                *iv = Interval::raw(iv.t0, iv.t0 + TAU);
                *closed = true;
            }
        }
        return merged;
    }
    items.sort_by(|a, b| a.0.t0.total_cmp(&b.0.t0));
    let mut merged: Vec<(Interval, bool, Vec<FaceId>)> = Vec::new();
    for (iv, closed, faces) in items {
        match merged.last_mut() {
            Some((cur, cur_closed, cf)) if touches(cur.t1, iv.t0) => {
                cur.t1 = cur.t1.max(iv.t1);
                *cur_closed |= closed;
                cf.extend(faces);
            }
            _ => merged.push((iv, closed, faces)),
        }
    }
    if let Curve3::BSpline(_) | Curve3::Polyline(_) = curve {
        let domain = curve.domain();
        for (iv, closed, _) in &mut merged {
            let whole = (iv.t0 - domain.t0).abs() <= 1e-9 * domain.length().abs().max(1.0)
                && (iv.t1 - domain.t1).abs() <= 1e-9 * domain.length().abs().max(1.0);
            if whole && curve.is_closed(on) {
                *closed = true;
            }
        }
    }
    merged
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::primitives::{box_body, cylinder_body};
    use crate::validate::validate;
    use crate::{Body, TopoName};
    use cad_geom::pcurve::linear_uv;
    use cad_geom::{Circle3, Curve3};
    use cad_math::{Frame, Vec3};
    use std::f64::consts::FRAC_PI_2;

    fn tol() -> Tolerance {
        Tolerance::default()
    }

    /// Lines of a section as (start, end) pairs.
    fn segments(cs: &[SectionCurve]) -> Vec<(Point3, Point3)> {
        cs.iter()
            .map(|c| {
                assert!(matches!(c.curve, Curve3::Line(_)), "{c:?}");
                (c.start(), c.end())
            })
            .collect()
    }

    /// Every end point is shared by exactly two segments: a closed polygon.
    fn assert_closed_polygon(segs: &[(Point3, Point3)]) {
        for (a, b) in segs {
            for p in [a, b] {
                let n = segs
                    .iter()
                    .flat_map(|(x, y)| [x, y])
                    .filter(|q| q.distance(*p) < 1e-9)
                    .count();
                assert_eq!(n, 2, "{p:?} in {segs:?}");
            }
        }
    }

    /// A sphere of radius `r` about `c` as one face with a seam meridian
    /// and degenerate edges at the poles.
    pub(crate) fn sphere_body(c: Point3, r: f64) -> Body {
        let mut b = Body {
            tol: tol(),
            ..Default::default()
        };
        let south = b.add_vertex(c - Vec3::Z * r, TopoName::new(1, 1));
        let north = b.add_vertex(c + Vec3::Z * r, TopoName::new(1, 2));
        // The meridian at u = 0: from the south pole through +x to the north
        // pole, parameterised by t ∈ [0, π] with v = t − π/2.
        let seam = b.add_edge(
            Curve3::Circle(Circle3 {
                frame: Frame {
                    origin: c,
                    x: -Vec3::Z,
                    y: Vec3::X,
                    z: -Vec3::Y,
                },
                radius: r,
            }),
            Interval::raw(0.0, PI),
            south,
            north,
            TopoName::new(1, 10),
        );
        let s_pole = b.add_degenerate_edge(south, Interval::raw(0.0, TAU), TopoName::new(1, 11));
        let n_pole = b.add_degenerate_edge(north, Interval::raw(0.0, TAU), TopoName::new(1, 12));
        let face = b.add_face(
            Surface::sphere(Frame::from_normal(c, Vec3::Z), r),
            true,
            TopoName::new(1, 100),
        );
        let lp = b.add_loop(face, true);
        let (lo, hi) = (-FRAC_PI_2, FRAC_PI_2);
        b.add_coedge(
            lp,
            s_pole,
            true,
            linear_uv(
                Vec2::new(0.0, lo),
                Vec2::new(TAU, lo),
                Interval::raw(0.0, TAU),
            ),
        );
        b.add_coedge(
            lp,
            seam,
            true,
            linear_uv(
                Vec2::new(TAU, lo),
                Vec2::new(TAU, hi),
                Interval::raw(0.0, PI),
            ),
        );
        b.add_coedge(
            lp,
            n_pole,
            false,
            linear_uv(
                Vec2::new(0.0, hi),
                Vec2::new(TAU, hi),
                Interval::raw(0.0, TAU),
            ),
        );
        b.add_coedge(
            lp,
            seam,
            false,
            linear_uv(
                Vec2::new(0.0, lo),
                Vec2::new(0.0, hi),
                Interval::raw(0.0, PI),
            ),
        );
        b.add_shell(vec![face], true);
        b
    }

    #[test]
    fn box_cut_by_an_offset_plane_gives_a_rectangle() {
        let b = box_body(Vec3::ZERO, Vec3::new(20.0, 10.0, 8.0), 1, tol()).unwrap();
        let plane = Plane::new(Vec3::new(0.0, 0.0, 3.0), Vec3::Z);
        let cs = section(&b, &plane, &tol());
        assert_eq!(cs.len(), 4, "{cs:?}");
        let segs = segments(&cs);
        assert_closed_polygon(&segs);
        let mut lengths: Vec<f64> = cs.iter().map(|c| c.length()).collect();
        lengths.sort_by(f64::total_cmp);
        for (l, e) in lengths.iter().zip([10.0, 10.0, 20.0, 20.0]) {
            assert!((l - e).abs() < 1e-9, "{lengths:?}");
        }
        for c in &cs {
            assert!(!c.closed);
            assert_eq!(c.faces, vec![c.face]);
            assert!(plane.signed_distance(c.start()).abs() < 1e-12);
            assert!(plane.signed_distance(c.end()).abs() < 1e-12);
        }
        // One curve per side face, in face order.
        let faces: Vec<FaceId> = cs.iter().map(|c| c.face).collect();
        let mut sorted = faces.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(faces, sorted);
        // A tilted plane through the side faces: a quadrilateral.
        let tilted = Plane::new(Vec3::new(10.0, 5.0, 4.0), Vec3::new(0.25, 0.15, 1.0));
        let cs = section(&b, &tilted, &tol());
        assert_eq!(cs.len(), 4, "{cs:?}");
        assert_closed_polygon(&segments(&cs));
        // A cube cut through its centre across the diagonal: a regular
        // hexagon.
        let cube = box_body(Vec3::ZERO, Vec3::splat(10.0), 1, tol()).unwrap();
        let cs = section(&cube, &Plane::new(Vec3::splat(5.0), Vec3::ONE), &tol());
        assert_eq!(cs.len(), 6, "{cs:?}");
        assert_closed_polygon(&segments(&cs));
        for c in &cs {
            assert!((c.length() - 50f64.sqrt()).abs() < 1e-9, "{c:?}");
        }
    }

    #[test]
    fn a_plane_missing_the_body_gives_nothing() {
        let b = box_body(Vec3::ZERO, Vec3::ONE, 1, tol()).unwrap();
        assert!(section(&b, &Plane::new(Vec3::new(0.0, 0.0, 2.0), Vec3::Z), &tol()).is_empty());
        let c = cylinder_body(Frame::IDENTITY, 1.0, 2.0, 2, tol()).unwrap();
        assert!(section(&c, &Plane::new(Vec3::new(0.0, 0.0, 5.0), Vec3::Z), &tol()).is_empty());
        assert!(section(&c, &Plane::new(Vec3::new(3.0, 0.0, 0.0), Vec3::X), &tol()).is_empty());
        let s = sphere_body(Vec3::ZERO, 2.0);
        assert!(section(&s, &Plane::new(Vec3::new(0.0, 3.0, 0.0), Vec3::Y), &tol()).is_empty());
    }

    #[test]
    fn cylinder_cut_across_its_axis_gives_a_circle() {
        let r = 1.5;
        let c = cylinder_body(Frame::IDENTITY, r, 4.0, 2, tol()).unwrap();
        let cs = section(&c, &Plane::new(Vec3::new(0.0, 0.0, 1.0), Vec3::Z), &tol());
        assert_eq!(cs.len(), 1, "{cs:?}");
        let s = &cs[0];
        assert!(s.closed);
        match &s.curve {
            Curve3::Circle(ci) => {
                assert!((ci.radius - r).abs() < 1e-12);
                assert!(ci.frame.origin.distance(Vec3::new(0.0, 0.0, 1.0)) < 1e-12);
            }
            other => panic!("{other:?}"),
        }
        assert!((s.length() - TAU * r).abs() < 1e-9);
        // Along the axis: two lines on the side and a chord on each cap.
        let cs = section(&c, &Plane::new(Vec3::new(0.5, 0.0, 0.0), Vec3::X), &tol());
        assert_eq!(cs.len(), 4, "{cs:?}");
        assert_closed_polygon(&segments(&cs));
        let mut lengths: Vec<f64> = cs.iter().map(|c| c.length()).collect();
        lengths.sort_by(f64::total_cmp);
        let chord = 2.0 * (r * r - 0.25f64).sqrt();
        for (l, e) in lengths.iter().zip([chord, chord, 4.0, 4.0]) {
            assert!((l - e).abs() < 1e-9, "{lengths:?}");
        }
        // On the top cap: its outline once, not once per face.
        let cs = section(&c, &Plane::new(Vec3::new(0.0, 0.0, 4.0), Vec3::Z), &tol());
        assert_eq!(cs.len(), 1, "{cs:?}");
        assert!(cs[0].closed);
        assert_eq!(cs[0].faces.len(), 2);
    }

    #[test]
    fn cylinder_cut_at_an_angle_gives_an_ellipse() {
        let r = 2.0;
        let c = cylinder_body(
            Frame::from_normal(Vec3::new(0.0, 0.0, -10.0), Vec3::Z),
            r,
            20.0,
            2,
            tol(),
        )
        .unwrap();
        let tilt = 35f64.to_radians();
        let plane = Plane::new(Vec3::ZERO, Vec3::new(0.0, tilt.sin(), tilt.cos()));
        let cs = section(&c, &plane, &tol());
        assert_eq!(cs.len(), 1, "{cs:?}");
        assert!(cs[0].closed);
        match &cs[0].curve {
            Curve3::Ellipse(e) => {
                let (major, minor) = (e.a.max(e.b), e.a.min(e.b));
                assert!((major - r / tilt.cos()).abs() < 1e-9, "{e:?}");
                assert!((minor - r).abs() < 1e-9, "{e:?}");
                assert!(e.frame.origin.length() < 1e-9);
            }
            other => panic!("{other:?}"),
        }
        // The section runs through the ends: an elliptical arc on the side
        // and a chord on each cap.
        let steep = 80f64.to_radians();
        let plane = Plane::new(Vec3::ZERO, Vec3::new(0.0, steep.sin(), steep.cos()));
        let cs = section(&c, &plane, &tol());
        let lines = cs
            .iter()
            .filter(|c| matches!(c.curve, Curve3::Line(_)))
            .count();
        let arcs = cs
            .iter()
            .filter(|c| matches!(c.curve, Curve3::Ellipse(_)))
            .count();
        assert_eq!((lines, arcs), (2, 2), "{cs:?}");
        assert!(cs.iter().all(|c| !c.closed));
        // The four pieces join end to end.
        for a in &cs {
            for p in [a.start(), a.end()] {
                let n = cs
                    .iter()
                    .flat_map(|c| [c.start(), c.end()])
                    .filter(|q| q.distance(p) < 1e-6)
                    .count();
                assert_eq!(n, 2, "{p:?} in {cs:?}");
            }
        }
    }

    #[test]
    fn sphere_gives_a_circle() {
        let s = sphere_body(Vec3::new(1.0, 2.0, 3.0), 5.0);
        assert!(validate(&s).is_empty(), "{:?}", validate(&s));
        let cs = section(&s, &Plane::new(Vec3::new(0.0, 0.0, 6.0), Vec3::Z), &tol());
        assert_eq!(cs.len(), 1, "{cs:?}");
        assert!(cs[0].closed);
        match &cs[0].curve {
            Curve3::Circle(ci) => {
                assert!((ci.radius - 4.0).abs() < 1e-9, "{ci:?}");
                assert!(ci.frame.origin.distance(Vec3::new(1.0, 2.0, 6.0)) < 1e-9);
            }
            other => panic!("{other:?}"),
        }
        // A plane through the poles crosses the seam meridian.
        let cs = section(&s, &Plane::new(Vec3::new(1.0, 2.0, 3.0), Vec3::X), &tol());
        assert_eq!(cs.len(), 1, "{cs:?}");
        assert!(cs[0].closed);
        assert!((cs[0].length() - TAU * 5.0).abs() < 1e-6);
    }

    #[test]
    fn a_face_without_boundary_covers_its_whole_surface() {
        let mut b = Body {
            tol: tol(),
            ..Default::default()
        };
        let f = b.add_face(
            Surface::sphere(Frame::IDENTITY, 2.0),
            true,
            TopoName::new(1, 1),
        );
        b.add_shell(vec![f], true);
        let cs = section(&b, &Plane::new(Vec3::new(0.0, 0.0, 1.0), Vec3::Z), &tol());
        assert_eq!(cs.len(), 1, "{cs:?}");
        assert!(cs[0].closed);
        assert!((cs[0].length() - TAU * 3f64.sqrt()).abs() < 1e-9);
        assert!(section(&b, &Plane::new(Vec3::new(0.0, 0.0, 3.0), Vec3::Z), &tol()).is_empty());
    }

    #[test]
    fn planes_through_vertices_and_edges_give_no_duplicates() {
        let b = box_body(Vec3::ZERO, Vec3::splat(10.0), 1, tol()).unwrap();
        // Through three corners: a triangle.
        let plane = Plane::new(Vec3::new(10.0, 0.0, 0.0), Vec3::ONE);
        let cs = section(&b, &plane, &tol());
        assert_eq!(cs.len(), 3, "{cs:?}");
        assert_closed_polygon(&segments(&cs));
        for c in &cs {
            assert!((c.length() - 200f64.sqrt()).abs() < 1e-9, "{c:?}");
        }
        // Touching a corner only: nothing.
        let corner = Plane::new(Vec3::ZERO, Vec3::ONE);
        assert!(section(&b, &corner, &tol()).is_empty());
        // Through two opposite edges: the edges once each and two diagonals.
        let diagonal = Plane::new(Vec3::ZERO, Vec3::new(1.0, -1.0, 0.0));
        let cs = section(&b, &diagonal, &tol());
        assert_eq!(cs.len(), 4, "{cs:?}");
        assert_closed_polygon(&segments(&cs));
        let mut lengths: Vec<f64> = cs.iter().map(|c| c.length()).collect();
        lengths.sort_by(f64::total_cmp);
        let d = 200f64.sqrt();
        for (l, e) in lengths.iter().zip([10.0, 10.0, d, d]) {
            assert!((l - e).abs() < 1e-9, "{lengths:?}");
        }
        let along_edges = cs.iter().filter(|c| c.faces.len() == 2).count();
        assert_eq!(along_edges, 2);
        // Touching along an edge from outside: that edge only.
        let touching = Plane::new(Vec3::ZERO, Vec3::new(1.0, 1.0, 0.0));
        let cs = section(&b, &touching, &tol());
        assert_eq!(cs.len(), 1, "{cs:?}");
        assert!((cs[0].length() - 10.0).abs() < 1e-9);
        // On a face: the face's outline once.
        let top = Plane::new(Vec3::new(0.0, 0.0, 10.0), Vec3::Z);
        let cs = section(&b, &top, &tol());
        assert_eq!(cs.len(), 4, "{cs:?}");
        assert_closed_polygon(&segments(&cs));
        // A cylinder cut through its seam line: a rectangle with the seam
        // once.
        let c = cylinder_body(Frame::IDENTITY, 1.0, 3.0, 2, tol()).unwrap();
        let cs = section(&c, &Plane::new(Vec3::ZERO, Vec3::Y), &tol());
        assert_eq!(cs.len(), 4, "{cs:?}");
        assert_closed_polygon(&segments(&cs));
        assert_eq!(
            cs.iter()
                .filter(|l| l.start().x > 0.5 && l.end().x > 0.5)
                .count(),
            1,
            "{cs:?}"
        );
    }

    #[test]
    fn collinear_pieces_of_split_edges_are_merged() {
        let mut b = box_body(Vec3::ZERO, Vec3::splat(10.0), 1, tol()).unwrap();
        // Split a bottom edge: the plane on the bottom face sees two
        // collinear edges, reported as one line.
        let e = b
            .edges
            .iter()
            .find(|(_, e)| {
                let m = e.curve.eval(e.interval.mid());
                m.z.abs() < 1e-9 && m.y.abs() < 1e-9
            })
            .map(|(id, _)| id)
            .unwrap();
        b.split_edge(e, 4.0, TopoName::new(9, 1), TopoName::new(9, 2));
        let cs = section(&b, &Plane::new(Vec3::ZERO, Vec3::Z), &tol());
        assert_eq!(cs.len(), 4, "{cs:?}");
        assert!(
            cs.iter()
                .any(|c| (c.length() - 10.0).abs() < 1e-9 && c.faces.len() == 2)
        );
    }

    #[test]
    fn sections_are_deterministic() {
        let b = box_body(Vec3::ZERO, Vec3::new(3.0, 4.0, 5.0), 1, tol()).unwrap();
        let plane = Plane::new(Vec3::new(1.0, 1.0, 1.0), Vec3::new(0.2, 0.5, 1.0));
        let first = section(&b, &plane, &tol());
        for _ in 0..4 {
            assert_eq!(section(&b, &plane, &tol()), first);
        }
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap();
        assert_eq!(pool.install(|| section(&b, &plane, &tol())), first);
    }
}

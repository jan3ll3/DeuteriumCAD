//! Shared helpers for building bodies from sketch geometry.

use cad_brep::{Body, EdgeId, FaceId, LoopId, TopoName};
use cad_geom::curve3::{Circle3, Ellipse3, Line3, Polyline3};
use cad_geom::{Curve2, Curve3, Nurbs, NurbsSurface, TessTol};
use cad_math::predicates::polygon_area;
use cad_math::{DVec4, Frame, Point2, Point3, Vec2, Vec3};
use std::collections::HashSet;

/// Maps a 2D point in a sketch frame to space, offset along the frame normal.
#[inline]
pub fn point_to_3d(p: Point2, frame: &Frame, offset: f64) -> Point3 {
    frame.uv_to_world(p) + frame.z * offset
}

/// Maps a planar curve into space with identical parameterisation.
pub fn curve_to_3d(curve: &Curve2, frame: &Frame, offset: f64) -> Curve3 {
    let f = frame.translated(frame.z * offset);
    match curve {
        Curve2::Line(l) => Curve3::Line(Line3 {
            origin: f.uv_to_world(l.origin),
            dir: f.uv_vec_to_world(l.dir).normalize(),
        }),
        Curve2::Circle(c) => {
            let origin = f.uv_to_world(c.center);
            let (y, z) = if c.cw { (-f.y, -f.z) } else { (f.y, f.z) };
            Curve3::Circle(Circle3 {
                frame: Frame {
                    origin,
                    x: f.x,
                    y,
                    z,
                },
                radius: c.radius,
            })
        }
        Curve2::Ellipse(e) => {
            let x = f.uv_vec_to_world(e.xdir).normalize();
            let y2 = f.uv_vec_to_world(e.xdir.perp() * e.sign()).normalize();
            Curve3::Ellipse(Ellipse3 {
                frame: Frame {
                    origin: f.uv_to_world(e.center),
                    x,
                    y: y2,
                    z: x.cross(y2),
                },
                a: e.a,
                b: e.b,
            })
        }
        Curve2::BSpline(n) => {
            let ctrl = n
                .ctrl
                .iter()
                .map(|c| {
                    let p = f.uv_to_world(Vec2::new(c.x, c.y) / c.w);
                    DVec4::new(p.x * c.w, p.y * c.w, p.z * c.w, c.w)
                })
                .collect();
            Curve3::BSpline(Nurbs {
                degree: n.degree,
                knots: n.knots.clone(),
                ctrl,
            })
        }
        Curve2::Polyline(p) => Curve3::Polyline(Polyline3 {
            points: p.points.iter().map(|q| f.uv_to_world(*q)).collect(),
        }),
    }
}

/// Ruled NURBS surface sweeping a planar B-spline along a direction:
/// `S(u, v) = C(u) + v·dir`, `v ∈ [0, 1]` scaled by `length`.
pub fn ruled_extrusion(curve: &Nurbs, dir: Vec3, length: f64) -> NurbsSurface {
    let nu = curve.ctrl.len();
    let mut ctrl = Vec::with_capacity(nu * 2);
    for c in &curve.ctrl {
        let p = Vec3::new(c.x, c.y, c.z) / c.w;
        let q = p + dir * length;
        ctrl.push(*c);
        ctrl.push(DVec4::new(q.x * c.w, q.y * c.w, q.z * c.w, c.w));
    }
    NurbsSurface {
        degree_u: curve.degree,
        degree_v: 1,
        knots_u: curve.knots.clone(),
        knots_v: vec![0.0, 0.0, 1.0, 1.0],
        nu,
        nv: 2,
        ctrl,
    }
}

/// Signed area of a loop in its face's parameter space (sampled pcurves).
pub fn loop_uv_area(body: &Body, lp: LoopId) -> f64 {
    polygon_area(&loop_uv_polygon(body, lp))
}

/// A rough polygon of a loop in parameter space: three points per coedge.
fn coarse_uv_polygon(body: &Body, lp: LoopId) -> Vec<Vec2> {
    let mut poly = Vec::with_capacity(body.loops[lp].coedges.len() * 3);
    for &c in &body.loops[lp].coedges {
        let ce = &body.coedges[c];
        let iv = body.edges[ce.edge].interval;
        for f in [0.0, 1.0 / 3.0, 2.0 / 3.0] {
            let s = if ce.forward { f } else { 1.0 - f };
            poly.push(ce.pcurve.eval(iv.lerp(s)));
        }
    }
    poly
}

/// Polygon of a loop in parameter space.
pub fn loop_uv_polygon(body: &Body, lp: LoopId) -> Vec<Vec2> {
    let tess = TessTol {
        chord: 0.05,
        angle: 15f64.to_radians(),
        max_len: 0.0,
    };
    let mut poly: Vec<Vec2> = Vec::new();
    for &c in &body.loops[lp].coedges {
        let ce = &body.coedges[c];
        let e = &body.edges[ce.edge];
        let mut params = body.edge_params(ce.edge, &tess);
        if !ce.forward {
            params.reverse();
        }
        for (i, t) in params.into_iter().enumerate() {
            if i == 0 && !poly.is_empty() {
                continue;
            }
            let _ = e;
            poly.push(ce.pcurve.eval(t));
        }
    }
    if poly.len() > 1 && poly[0].distance(*poly.last().unwrap()) < 1e-12 {
        poly.pop();
    }
    poly
}

/// Reverses the traversal direction of a loop.
pub fn reverse_loop(body: &mut Body, lp: LoopId) {
    let mut cs = body.loops[lp].coedges.clone();
    cs.reverse();
    for &c in &cs {
        let ce = &mut body.coedges[c];
        ce.forward = !ce.forward;
    }
    body.loops[lp].coedges = cs;
}

/// Makes a loop's orientation consistent with its face: outer loops run
/// counter-clockwise in parameter space when the face follows the surface
/// normal (clockwise otherwise); holes run the opposite way.
pub fn orient_loop(body: &mut Body, lp: LoopId) {
    let face = body.loops[lp].face;
    let same_sense = body.faces[face].same_sense;
    let outer = body.loops[lp].outer;
    let want_positive = same_sense == outer;
    // The sign is what matters: a few samples per coedge decide it unless
    // the loop is too thin for them, then the fine polygon does.
    let coarse = coarse_uv_polygon(body, lp);
    let area = polygon_area(&coarse);
    let bb = cad_math::Aabb2::from_points(coarse.iter().copied());
    let scale = bb.size().x.max(bb.size().y);
    let area = if area.abs() > 1e-3 * scale * scale {
        area
    } else {
        loop_uv_area(body, lp)
    };
    if (area > 0.0) != want_positive {
        reverse_loop(body, lp);
    }
}

/// Groups faces into shells by edge connectivity and records whether each
/// shell is closed (every non-degenerate edge used twice).
pub fn build_shells(body: &mut Body) {
    body.shells.clear();
    for (_, f) in body.faces.iter_mut() {
        f.shell = None;
    }
    let face_ids = body.faces.ids();
    let mut visited: HashSet<FaceId> = HashSet::new();
    for &start in &face_ids {
        if !visited.insert(start) {
            continue;
        }
        let mut comp = vec![start];
        let mut stack = vec![start];
        while let Some(f) = stack.pop() {
            for e in body.face_edges(f) {
                for g in body.edge_faces(e) {
                    if visited.insert(g) {
                        comp.push(g);
                        stack.push(g);
                    }
                }
            }
        }
        // Each edge once (a set: a cap of an imported drawing has tens of
        // thousands of edges).
        let mut seen: HashSet<EdgeId> = HashSet::new();
        let mut edges: Vec<EdgeId> = Vec::new();
        for &f in &comp {
            for e in body.face_edges(f) {
                if seen.insert(e) {
                    edges.push(e);
                }
            }
        }
        let closed = edges.iter().all(|&e| {
            let edge = &body.edges[e];
            edge.coedges.len() == 2 || (edge.degenerate && edge.coedges.len() == 1)
        });
        body.add_shell(comp, closed);
    }
}

/// Stable name helper: a name derived from a role and integer keys.
pub fn name_from(feature: u32, role: &str, keys: &[u64]) -> TopoName {
    let parents: Vec<TopoName> = keys.iter().map(|&k| TopoName::new(0, k)).collect();
    TopoName::derived(feature, role, &parents)
}

/// Quantised key for merging 2D points.
pub fn key2(p: Point2, tol: f64) -> (i64, i64) {
    ((p.x / tol).round() as i64, (p.y / tol).round() as i64)
}

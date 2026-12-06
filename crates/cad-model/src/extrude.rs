//! Extrusion of sketch profiles.

use crate::builder::{
    build_shells, curve_to_3d, name_from, orient_loop, point_to_3d, ruled_extrusion,
};
use crate::{ModelError, ModelResult};
use cad_brep::{Body, EdgeId, TopoName, VertexId};
use cad_geom::curve3::Line3;
use cad_geom::{Curve2, Curve3, Surface};
use cad_math::{Frame, Interval, Tolerance, Vec2};
use cad_sketch::{Profile, ProfileSegment};
use std::collections::HashMap;

/// Extrusion extents along the sketch normal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExtrudeParams {
    /// Offset of the start cap along the normal.
    pub start: f64,
    /// Offset of the end cap along the normal (`end > start`).
    pub end: f64,
}

impl ExtrudeParams {
    /// One-sided extrusion by `distance` (negative values go backwards).
    pub fn distance(distance: f64) -> Self {
        if distance >= 0.0 {
            Self {
                start: 0.0,
                end: distance,
            }
        } else {
            Self {
                start: distance,
                end: 0.0,
            }
        }
    }
    /// Symmetric extrusion of total `distance`.
    pub fn symmetric(distance: f64) -> Self {
        Self {
            start: -distance.abs() / 2.0,
            end: distance.abs() / 2.0,
        }
    }
}

/// Extrudes a closed profile lying in `frame` into a solid body.
pub fn extrude(
    profile: &Profile,
    frame: &Frame,
    params: &ExtrudeParams,
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Body> {
    if profile.outer.is_empty() {
        return Err(ModelError::Degenerate("empty profile".into()));
    }
    // A loop that crosses itself (a figure-8 drawn as one spline, taken
    // as one profile) would make a body that overlaps itself, which no
    // later operation can tell from a sound one; the sketch splits such
    // a spline at its crossing into lobes.
    for seg in profile.loops().flatten() {
        if !cad_geom::intersect2::self_intersections(&seg.curve, seg.interval, &tol).is_empty() {
            return Err(ModelError::InvalidProfile(
                "the profile's outline crosses itself".into(),
            ));
        }
    }
    let loops: Vec<&[ProfileSegment]> = profile.loops().map(|l| l.as_slice()).collect();
    let mut body = extrude_loops(&loops, frame, params, feature, tol, true)?;
    // An arc that crosses its circle's start is two pieces of the
    // profile and would be two faces of one cylinder: one face.
    crate::merge::merge_faces(&mut body);
    Ok(body)
}

/// The profile of a planar face, for an extrude of the face (the
/// Profiles input takes planar faces): its loops as curves in a frame on the
/// face's plane whose `z` is the face's outward normal, the outer loop
/// counter-clockwise about it and the holes clockwise. `key` goes into the
/// curves' entity ids with each edge's name, so the extrusion's faces get
/// stable names that differ from face to face. Refused for a curved face
/// and for edges a profile cannot hold (ellipses, polylines).
pub fn face_profile(
    body: &Body,
    face: cad_brep::FaceId,
    key: u32,
) -> ModelResult<(Profile, Frame)> {
    use std::hash::{Hash, Hasher};
    let f = body
        .faces
        .get(face)
        .ok_or_else(|| ModelError::Degenerate("the face is not on the body".into()))?;
    let Surface::Plane(plane) = &f.surface else {
        return Err(ModelError::Unsupported(
            "Extrude takes planar faces; this face is curved".into(),
        ));
    };
    // A face whose normal runs against its plane's is mapped through the
    // plane's mirror (v → −v), which turns its loops the right way round.
    let (frame, m) = if f.same_sense {
        (plane.frame, cad_math::DAffine2::IDENTITY)
    } else {
        let fr = plane.frame;
        (
            Frame {
                origin: fr.origin,
                x: fr.x,
                y: -fr.y,
                z: -fr.z,
            },
            cad_math::DAffine2::from_scale(Vec2::new(1.0, -1.0)),
        )
    };
    let mut loops: Vec<(bool, Vec<ProfileSegment>)> = Vec::new();
    for &l in &f.loops {
        let lp = &body.loops[l];
        let mut segs = Vec::with_capacity(lp.coedges.len());
        for &c in &lp.coedges {
            let ce = &body.coedges[c];
            let e = &body.edges[ce.edge];
            if e.degenerate {
                continue;
            }
            let curve = match &ce.pcurve {
                Curve2::Line(_) | Curve2::Circle(_) | Curve2::BSpline(_) => {
                    ce.pcurve.transformed(&m)
                }
                Curve2::Ellipse(_) => {
                    return Err(ModelError::Unsupported(
                        "elliptical edges cannot be extruded yet".into(),
                    ));
                }
                Curve2::Polyline(_) => {
                    return Err(ModelError::Unsupported(
                        "the face has faceted edges; convert the mesh first".into(),
                    ));
                }
            };
            let mut h = std::collections::hash_map::DefaultHasher::new();
            key.hash(&mut h);
            e.name.hash(&mut h);
            segs.push(ProfileSegment {
                entity: cad_sketch::EntityId(h.finish() as u32),
                curve,
                interval: e.interval,
                reversed: !ce.forward,
            });
        }
        if segs.is_empty() {
            continue;
        }
        // The loop must close: each piece starts where the one before ends.
        let gap = tol_gap(body);
        for (i, s) in segs.iter().enumerate() {
            let next = &segs[(i + 1) % segs.len()];
            if s.end().distance(next.start()) > gap {
                return Err(ModelError::InvalidProfile(
                    "the face's loop does not close in its plane".into(),
                ));
            }
        }
        loops.push((lp.outer, segs));
    }
    let Some(at) = loops.iter().position(|(outer, _)| *outer) else {
        return Err(ModelError::InvalidProfile(
            "the face has no outer loop".into(),
        ));
    };
    let (_, mut outer) = loops.remove(at);
    let mut holes: Vec<Vec<ProfileSegment>> = loops.into_iter().map(|(_, s)| s).collect();
    // Outer counter-clockwise, holes clockwise, whatever the face recorded.
    let flip = |segs: &mut Vec<ProfileSegment>| {
        segs.reverse();
        for s in segs.iter_mut() {
            s.reversed = !s.reversed;
        }
    };
    if cad_sketch::loop_area(&outer) < 0.0 {
        flip(&mut outer);
    }
    for h in holes.iter_mut() {
        if cad_sketch::loop_area(h) > 0.0 {
            flip(h);
        }
    }
    let profile = Profile::from_loops(outer, holes, &cad_geom::TessTol::default());
    if profile.area <= body.tol.linear * body.tol.linear {
        return Err(ModelError::Degenerate("the face has no area".into()));
    }
    Ok((profile, frame))
}

/// How far apart the ends of two pieces of a face loop may be.
fn tol_gap(body: &Body) -> f64 {
    (body.tol.linear * 100.0).max(1e-5)
}

/// Extrudes chains of sketch curves (open or closed, each ordered head to
/// tail) into a surface body: the side faces without caps.
pub fn extrude_surface(
    chains: &[Vec<ProfileSegment>],
    frame: &Frame,
    params: &ExtrudeParams,
    feature: u32,
    tol: Tolerance,
) -> ModelResult<Body> {
    if chains.iter().all(|c| c.is_empty()) {
        return Err(ModelError::Degenerate("no curves to extrude".into()));
    }
    let loops: Vec<&[ProfileSegment]> = chains.iter().map(|l| l.as_slice()).collect();
    extrude_loops(&loops, frame, params, feature, tol, false)
}

fn extrude_loops(
    loops: &[&[ProfileSegment]],
    frame: &Frame,
    params: &ExtrudeParams,
    feature: u32,
    tol: Tolerance,
    caps: bool,
) -> ModelResult<Body> {
    let height = params.end - params.start;
    if height <= tol.linear {
        return Err(ModelError::Degenerate("extrude distance is zero".into()));
    }
    let (s0, s1) = (params.start, params.end);
    let d = frame.z;
    let mut body = Body {
        tol,
        ..Default::default()
    };
    let f0 = frame.translated(d * s0);
    let f1 = frame.translated(d * s1);

    // Vertices at both levels, merged by 2D position.
    let merge = tol.linear.max(1e-9) * 10.0;
    let mut vmap: HashMap<(i64, i64), (VertexId, VertexId, EdgeId)> = HashMap::new();
    let mut vertex_pair =
        |body: &mut Body, p: Vec2, key_tag: u64| -> (VertexId, VertexId, EdgeId) {
            let key = crate::builder::key2(p, merge);
            if let Some(&v) = vmap.get(&key) {
                return v;
            }
            let v0 = body.add_vertex(
                point_to_3d(p, frame, s0),
                name_from(feature, "v0", &[key_tag]),
            );
            let v1 = body.add_vertex(
                point_to_3d(p, frame, s1),
                name_from(feature, "v1", &[key_tag]),
            );
            let line = Line3 {
                origin: point_to_3d(p, frame, s0),
                dir: d,
            };
            let e = body.add_edge(
                Curve3::Line(line),
                Interval::raw(0.0, height),
                v0,
                v1,
                name_from(feature, "vertical", &[key_tag]),
            );
            vmap.insert(key, (v0, v1, e));
            (v0, v1, e)
        };

    struct SegData {
        bottom: EdgeId,
        top: EdgeId,
        forward: bool,
        pcurve: Curve2,
    }
    let caps = caps.then(|| {
        (
            body.add_face(Surface::plane(f0), false, TopoName::new(feature, 1)),
            body.add_face(Surface::plane(f1), true, TopoName::new(feature, 2)),
        )
    });
    let mut cap_loops: Vec<(Vec<SegData>, bool)> = Vec::new();

    for (li, lp) in loops.iter().enumerate() {
        let mut segdata = Vec::with_capacity(lp.len());
        for (si, seg) in lp.iter().enumerate() {
            let a2 = seg.start();
            let b2 = seg.end();
            let key_a = key_tag(a2, merge);
            let key_b = key_tag(b2, merge);
            let (a0, a1, ea) = vertex_pair(&mut body, a2, key_a);
            let (b0, b1, eb) = vertex_pair(&mut body, b2, key_b);
            let seg_keys = [seg.entity.0 as u64, li as u64, si as u64];
            // Curve direction: edge runs from curve(t0) to curve(t1).
            let (c_start0, c_end0, c_start1, c_end1) = if seg.reversed {
                (b0, a0, b1, a1)
            } else {
                (a0, b0, a1, b1)
            };
            let bottom = body.add_edge(
                curve_to_3d(&seg.curve, frame, s0),
                seg.interval,
                c_start0,
                c_end0,
                name_from(feature, "bottom", &seg_keys),
            );
            let top = body.add_edge(
                curve_to_3d(&seg.curve, frame, s1),
                seg.interval,
                c_start1,
                c_end1,
                name_from(feature, "top", &seg_keys),
            );
            // Side face.
            let (surface, same_sense) = side_surface(seg, frame, s0, height)?;
            let side = body.add_face(surface, same_sense, name_from(feature, "side", &seg_keys));
            let slp = body.add_loop(side, true);
            let full_circle = ea == eb;
            // Loop: bottom (traversal direction), up at end, top (back), down at start.
            if let Curve2::BSpline(_) = &seg.curve {
                // The ruled surface's u is the curve parameter and v runs
                // 0..1 up the side, so the pcurves are known exactly; a
                // projection could start a closed curve on the wrong end of
                // its seam.
                let (t0, t1) = (seg.interval.t0, seg.interval.t1);
                let (ua, ub) = if seg.reversed { (t1, t0) } else { (t0, t1) };
                let along = |v: f64| {
                    Curve2::Line(cad_geom::curve2::Line2 {
                        origin: Vec2::new(0.0, v),
                        dir: Vec2::X,
                    })
                };
                body.add_coedge(slp, bottom, !seg.reversed, along(0.0));
                body.add_coedge(slp, eb, true, up_pcurve(ub, height));
                body.add_coedge(slp, top, seg.reversed, along(1.0));
                body.add_coedge(slp, ea, false, up_pcurve(ua, height));
            } else {
                body.add_coedge_auto(slp, bottom, !seg.reversed);
                body.add_coedge_auto(slp, eb, true);
                body.add_coedge_auto(slp, top, seg.reversed);
                body.add_coedge_auto(slp, ea, false);
            }
            let _ = full_circle;
            orient_loop(&mut body, slp);
            segdata.push(SegData {
                bottom,
                top,
                forward: !seg.reversed,
                pcurve: seg.curve.clone(),
            });
        }
        cap_loops.push((segdata, li == 0));
    }
    // Caps: pcurves are the 2D profile curves themselves.
    let Some((bottom_face, top_face)) = caps else {
        build_shells(&mut body);
        return Ok(body);
    };
    for (segs, outer) in &cap_loops {
        let lb = body.add_loop(bottom_face, *outer);
        let lt = body.add_loop(top_face, *outer);
        for s in segs {
            body.add_coedge(lb, s.bottom, s.forward, s.pcurve.clone());
            body.add_coedge(lt, s.top, s.forward, s.pcurve.clone());
        }
        orient_loop(&mut body, lb);
        orient_loop(&mut body, lt);
    }
    build_shells(&mut body);
    Ok(body)
}

/// Pcurve of a vertical edge (parameter `0..height`) at `u` on a ruled
/// extrusion whose `v` runs `0..1`.
fn up_pcurve(u: f64, height: f64) -> Curve2 {
    let n = cad_geom::Nurbs::new(
        1,
        vec![0.0, 0.0, height, height],
        vec![
            cad_math::DVec4::new(u, 0.0, 0.0, 1.0),
            cad_math::DVec4::new(u, 1.0, 0.0, 1.0),
        ],
    )
    .expect("a straight pcurve");
    Curve2::BSpline(n)
}

fn key_tag(p: Vec2, merge: f64) -> u64 {
    let (x, y) = crate::builder::key2(p, merge);
    ((x as u64) << 32) ^ (y as u64 & 0xffff_ffff)
}

/// Surface swept by a profile segment along the normal, with the face
/// orientation relative to it.
fn side_surface(
    seg: &ProfileSegment,
    frame: &Frame,
    s0: f64,
    height: f64,
) -> ModelResult<(Surface, bool)> {
    let d = frame.z;
    match &seg.curve {
        Curve2::Line(_) => {
            let a = point_to_3d(seg.start(), frame, s0);
            let b = point_to_3d(seg.end(), frame, s0);
            let x = (b - a)
                .try_normalize()
                .ok_or_else(|| ModelError::Degenerate("zero-length segment".into()))?;
            let f = Frame {
                origin: a,
                x,
                y: d,
                z: x.cross(d),
            };
            Ok((Surface::plane(f), true))
        }
        Curve2::Circle(c) => {
            let origin = point_to_3d(c.center, frame, s0);
            let f = Frame {
                origin,
                x: frame.x,
                y: frame.y,
                z: frame.z,
            };
            let ccw = seg.is_ccw_arc().unwrap_or(true);
            Ok((Surface::cylinder(f, c.radius), ccw))
        }
        Curve2::BSpline(n) => {
            let c3 = match curve_to_3d(&Curve2::BSpline(n.clone()), frame, s0) {
                Curve3::BSpline(n) => n,
                _ => unreachable!(),
            };
            let surf = ruled_extrusion(&c3, d, height);
            Ok((Surface::BSpline(surf), !seg.reversed))
        }
        Curve2::Ellipse(_) => Err(ModelError::Unsupported(
            "elliptical profile segments".into(),
        )),
        Curve2::Polyline(_) => Err(ModelError::Unsupported("polyline profile segments".into())),
    }
}

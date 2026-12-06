//! Construction planes, axes and points: their inputs resolved into
//! [`Geom`] values for `cad_model::construct`, which does the geometry.

use super::check::{Piece, Promise};
use super::{Ctx, EvalError, EvalResult, Output, solved_sketch};
use crate::feature::{
    AxisFeature, FaceEditFeature, FaceEditKind, Feature, FeatureKind, GeomRef, HoleFeature,
    HoleHeadDef, HolePlacement, ImageFeature, ImageKind, JointFeature, JointOriginFeature,
    JointType, PlaneFeature, PointFeature, SurfaceEditFeature, SurfaceEditKind, ThreadFeature,
    TrimToolDef,
};
use cad_brep::{Body, FaceId};
use cad_geom::Surface;
use cad_math::{Aabb3, Frame, Point3, Transform, Vec2, Vec3};
use cad_model::construct::{self as cs, Geom};

/// A resolved input and the points that size its display.
struct Input {
    geom: Geom,
    extent: Vec<Point3>,
}

/// A point inside a face: the mean of its outer loop in parameter space.
fn face_point(b: &Body, fid: FaceId) -> Point3 {
    let face = &b.faces[fid];
    let mut sum = Vec2::ZERO;
    let mut n = 0.0;
    if let Some(&l) = face.loops.first() {
        for &c in &b.loops[l].coedges {
            let ce = &b.coedges[c];
            let e = &b.edges[ce.edge];
            for k in 0..3 {
                sum += ce.pcurve.eval(e.interval.lerp(k as f64 / 2.0));
                n += 1.0;
            }
        }
    }
    let uv = if n > 0.0 { sum / n } else { Vec2::ZERO };
    face.surface.eval(uv.x, uv.y)
}

fn face_vertices(b: &Body, fid: FaceId) -> Vec<Point3> {
    let mut out = Vec::new();
    for &l in &b.faces[fid].loops {
        for &c in &b.loops[l].coedges {
            let e = &b.edges[b.coedges[c].edge];
            out.push(e.curve.eval(e.interval.t0));
            out.push(e.curve.eval(e.interval.mid()));
        }
    }
    out
}

impl Ctx<'_> {
    fn input(&self, pos: usize, r: &GeomRef, out: &mut Output) -> EvalResult<Input> {
        let one = |geom: Geom, p: Point3| Input {
            geom,
            extent: vec![p],
        };
        Ok(match r {
            GeomRef::Origin => one(Geom::Point(Point3::ZERO), Point3::ZERO),
            GeomRef::Axis(i) => {
                let (dir, reference) = match i {
                    0 => (Vec3::X, Vec3::Z),
                    1 => (Vec3::Y, Vec3::Z),
                    _ => (Vec3::Z, Vec3::Y),
                };
                one(
                    Geom::Line {
                        origin: Point3::ZERO,
                        dir,
                        reference: Some(reference),
                    },
                    Point3::ZERO,
                )
            }
            GeomRef::Plane(p) => {
                let (frame, w) = self.plane(pos, p)?;
                if let Some(w) = w {
                    out.messages.push(w);
                    out.warning = true;
                }
                one(Geom::Plane(frame), frame.origin)
            }
            GeomRef::Construction(f) => {
                let res = self.dep(*f)?;
                if let Some(frame) = res.plane {
                    one(Geom::Plane(frame), frame.origin)
                } else if let Some([a, b]) = res.axis {
                    Input {
                        geom: Geom::Line {
                            origin: a,
                            dir: (b - a).normalize(),
                            reference: None,
                        },
                        extent: vec![a, b],
                    }
                } else if let Some(p) = res.point {
                    one(Geom::Point(p), p)
                } else {
                    return Err(EvalError(format!(
                        "{} is not a plane, axis or point",
                        self.name(*f)
                    )));
                }
            }
            GeomRef::Face { body, name } => {
                let b = self.body_before(pos, body.0)?;
                let fid = self.face_named(pos, &b, *name).ok_or_else(|| {
                    EvalError(format!("a face of {} is gone", self.body_name(body.0)))
                })?;
                let face = &b.faces[fid];
                let at = face_point(&b, fid);
                let extent = face_vertices(&b, fid);
                let geom = match &face.surface {
                    Surface::Plane(ps) => {
                        let n = if face.same_sense {
                            ps.frame.z
                        } else {
                            -ps.frame.z
                        };
                        Geom::Plane(Frame::from_normal_x(at, n, ps.frame.x))
                    }
                    s => Geom::Face {
                        surface: s.clone(),
                        same_sense: face.same_sense,
                        at,
                    },
                };
                Input { geom, extent }
            }
            GeomRef::Edge { body, name } => {
                let b = self.body_before(pos, body.0)?;
                let eid = self.edge_named(pos, &b, *name).ok_or_else(|| {
                    EvalError(format!("an edge of {} is gone", self.body_name(body.0)))
                })?;
                let e = &b.edges[eid];
                // The 0° reference: a planar face next to the edge.
                let reference = b.edge_faces(eid).into_iter().find_map(|f| {
                    let face = &b.faces[f];
                    match &face.surface {
                        Surface::Plane(ps) => Some(if face.same_sense {
                            ps.frame.z
                        } else {
                            -ps.frame.z
                        }),
                        _ => None,
                    }
                });
                let iv = e.interval;
                Input {
                    extent: vec![
                        e.curve.eval(iv.t0),
                        e.curve.eval(iv.mid()),
                        e.curve.eval(iv.t1),
                    ],
                    geom: Geom::Curve {
                        curve: e.curve.clone(),
                        interval: iv,
                        reference,
                    },
                }
            }
            GeomRef::Vertex { body, name } => {
                let b = self.body_before(pos, body.0)?;
                let v = b.vertex_by_name(*name).ok_or_else(|| {
                    EvalError(format!("a vertex of {} is gone", self.body_name(body.0)))
                })?;
                let p = b.vertices[v].point;
                one(Geom::Point(p), p)
            }
            GeomRef::Sketch { sketch, entity } => {
                let solved = solved_sketch(self, *sketch)?;
                let frame = solved.frame;
                if let Ok(p) = solved.sketch.point(*entity) {
                    let p = frame.uv_to_world(p);
                    one(Geom::Point(p), p)
                } else if let Some(g) = solved.sketch.curve(*entity) {
                    let curve = cad_model::builder::curve_to_3d(&g.curve, &frame, 0.0);
                    let iv = g.interval;
                    Input {
                        extent: vec![curve.eval(iv.t0), curve.eval(iv.mid()), curve.eval(iv.t1)],
                        geom: Geom::Curve {
                            curve,
                            interval: iv,
                            reference: Some(frame.z),
                        },
                    }
                } else {
                    return Err(EvalError(format!(
                        "a sketch entity of {} is gone",
                        self.name(*sketch)
                    )));
                }
            }
            GeomRef::At(p) => one(Geom::Point(*p), *p),
        })
    }

    fn inputs<const N: usize>(
        &self,
        pos: usize,
        refs: [&GeomRef; N],
        out: &mut Output,
    ) -> EvalResult<[Input; N]> {
        let mut v = Vec::with_capacity(N);
        for r in refs {
            v.push(self.input(pos, r, out)?);
        }
        Ok(v.try_into().unwrap_or_else(|_| unreachable!("N inputs")))
    }
}

fn location(i: &Input, what: &str) -> EvalResult<Point3> {
    i.geom.point().ok_or_else(|| {
        EvalError(format!(
            "{what} must be a point, not {}",
            i.geom.kind_name()
        ))
    })
}

pub(super) fn eval_plane(ctx: &Ctx, pos: usize, p: &PlaneFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    let frame = match p {
        PlaneFeature::Offset { base, distance, to } => {
            let (frame, w) = ctx.plane(pos, base)?;
            if let Some(w) = w {
                out.messages.push(w);
                out.warning = true;
            }
            let d = ctx.eval_length(distance)?;
            match to {
                None => cs::offset_plane(&frame, d),
                Some(r) => {
                    let [i] = ctx.inputs(pos, [r], &mut out)?;
                    cs::offset_plane_through(&frame, location(&i, "the object")?, d)
                }
            }
        }
        PlaneFeature::Angled {
            base,
            axis_origin,
            axis_dir,
            angle,
        } => {
            let (frame, w) = ctx.plane(pos, base)?;
            if let Some(w) = w {
                out.messages.push(w);
                out.warning = true;
            }
            let a = ctx.eval_angle(angle)?;
            let origin = frame.uv_to_world(*axis_origin);
            let axis = frame.uv_vec_to_world(*axis_dir);
            if axis.length() < ctx.tol.linear {
                return Err(EvalError("zero axis direction".into()));
            }
            frame.transformed(&Transform::rotation_about(origin, axis.normalize(), a))
        }
        PlaneFeature::AtAngle { line, angle } => {
            let [l] = ctx.inputs(pos, [line], &mut out)?;
            cs::plane_at_angle(&l.geom, ctx.eval_angle(angle)?)?
        }
        PlaneFeature::Tangent {
            face,
            angle,
            reference,
        } => {
            let [f] = ctx.inputs(pos, [face], &mut out)?;
            let r = match reference {
                Some(r) => Some(ctx.input(pos, r, &mut out)?),
                None => None,
            };
            cs::tangent_plane(&f.geom, ctx.eval_angle(angle)?, r.as_ref().map(|r| &r.geom))?
        }
        PlaneFeature::Midplane { a, b } => {
            let [a, b] = ctx.inputs(pos, [a, b], &mut out)?;
            cs::midplane(&a.geom, &b.geom)?
        }
        PlaneFeature::Perpendicular {
            face,
            at,
            along_v,
            distance,
        } => {
            let [f, at] = ctx.inputs(pos, [face, at], &mut out)?;
            let d = ctx.eval_length(distance)?;
            cs::perpendicular_plane(&f.geom, location(&at, "the location")?, *along_v, d)?
        }
        PlaneFeature::TwoEdges { a, b } => {
            let [a, b] = ctx.inputs(pos, [a, b], &mut out)?;
            cs::plane_two_edges(&a.geom, &b.geom, &ctx.tol)?
        }
        PlaneFeature::ThreePoints { points } => {
            let [a, b, c] = ctx.inputs(pos, [&points[0], &points[1], &points[2]], &mut out)?;
            cs::plane_three_points(&a.geom, &b.geom, &c.geom, &ctx.tol)?
        }
        PlaneFeature::AlongPath {
            path,
            distance,
            proportional,
        } => {
            let [p] = ctx.inputs(pos, [path], &mut out)?;
            cs::plane_along_path(&p.geom, ctx.eval_length(distance)?, *proportional)?
        }
        PlaneFeature::Ucs {
            origin,
            z_axis,
            x_axis,
            angles,
            offsets,
        } => {
            let [o] = ctx.inputs(pos, [origin], &mut out)?;
            let dir = |r: &Option<GeomRef>, out: &mut Output| -> EvalResult<Option<Vec3>> {
                match r {
                    Some(r) => Ok(Some(cs::direction_of(&ctx.input(pos, r, out)?.geom)?)),
                    None => Ok(None),
                }
            };
            let z = dir(z_axis, &mut out)?;
            let x = dir(x_axis, &mut out)?;
            let mut a = [0.0; 3];
            let mut d = [0.0; 3];
            for i in 0..3 {
                a[i] = ctx.eval_angle(&angles[i])?;
                d[i] = ctx.eval_length(&offsets[i])?;
            }
            cs::ucs(location(&o, "the origin")?, z, x, a, d)?
        }
    };
    out.plane = Some(frame);
    Ok(out)
}

/// The displayed segment of an axis: the span of its inputs along it,
/// padded.
fn axis_span(axis: &cs::Axis, inputs: &[Input]) -> [Point3; 2] {
    let pts: Vec<Point3> = inputs
        .iter()
        .flat_map(|i| i.extent.iter().copied())
        .collect();
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut bb = Aabb3::EMPTY;
    for p in &pts {
        let s = axis.dir.dot(*p - axis.origin);
        lo = lo.min(s);
        hi = hi.max(s);
        bb.add_point(*p);
    }
    if !lo.is_finite() {
        (lo, hi) = (0.0, 0.0);
    }
    let size = if bb.is_empty() { 0.0 } else { bb.diagonal() };
    let pad = ((hi - lo) * 0.1).max(size * 0.25).max(2.0);
    [
        axis.origin + axis.dir * (lo - pad),
        axis.origin + axis.dir * (hi + pad),
    ]
}

pub(super) fn eval_axis(ctx: &Ctx, pos: usize, a: &AxisFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    let (axis, inputs) = match a {
        AxisFeature::ThroughFace { face } => {
            let [f] = ctx.inputs(pos, [face], &mut out)?;
            (cs::axis_through_face(&f.geom)?, vec![f])
        }
        AxisFeature::NormalToFace { face, at } => {
            let [f, at] = ctx.inputs(pos, [face, at], &mut out)?;
            let axis = cs::axis_normal_to_face(&f.geom, location(&at, "the location")?)?;
            (axis, vec![f, at])
        }
        AxisFeature::TwoPlanes { a, b } => {
            let [a, b] = ctx.inputs(pos, [a, b], &mut out)?;
            (cs::axis_two_planes(&a.geom, &b.geom)?, vec![a, b])
        }
        AxisFeature::TwoPoints { a, b } => {
            let [a, b] = ctx.inputs(pos, [a, b], &mut out)?;
            (cs::axis_two_points(&a.geom, &b.geom, &ctx.tol)?, vec![a, b])
        }
        AxisFeature::ThroughEdge { edge } => {
            let [e] = ctx.inputs(pos, [edge], &mut out)?;
            (cs::axis_through_edge(&e.geom)?, vec![e])
        }
    };
    out.axis = Some(axis_span(&axis, &inputs));
    Ok(out)
}

pub(super) fn eval_point(ctx: &Ctx, pos: usize, p: &PointFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    let point = match p {
        PointFeature::AtVertex { point } => {
            let [i] = ctx.inputs(pos, [point], &mut out)?;
            location(&i, "the point")?
        }
        PointFeature::TwoEdges { a, b } => {
            let [a, b] = ctx.inputs(pos, [a, b], &mut out)?;
            cs::point_two_edges(&a.geom, &b.geom, &ctx.tol)?
        }
        PointFeature::ThreePlanes { planes } => {
            let [a, b, c] = ctx.inputs(pos, [&planes[0], &planes[1], &planes[2]], &mut out)?;
            cs::point_three_planes(&a.geom, &b.geom, &c.geom)?
        }
        PointFeature::Center { entity } => {
            let [e] = ctx.inputs(pos, [entity], &mut out)?;
            cs::point_center(&e.geom)?
        }
        PointFeature::EdgeAndPlane { edge, plane } => {
            let [e, p] = ctx.inputs(pos, [edge, plane], &mut out)?;
            cs::point_edge_plane(&e.geom, &p.geom)?
        }
        PointFeature::AlongPath {
            path,
            distance,
            proportional,
        } => {
            let [p] = ctx.inputs(pos, [path], &mut out)?;
            cs::point_along_path(&p.geom, ctx.eval_length(distance)?, *proportional)?
        }
    };
    out.point = Some(point);
    Ok(out)
}

/// Offset Face, Shell, Draft and Replace Face (`cad_model::tweak`).
pub(super) fn eval_face_edit(
    ctx: &Ctx,
    pos: usize,
    f: &Feature,
    fe: &FaceEditFeature,
) -> EvalResult<Output> {
    let mut out = Output::default();
    let src = ctx.body_before(pos, fe.body.0)?;
    let mut faces = Vec::with_capacity(fe.faces.len());
    for n in &fe.faces {
        faces.push(
            ctx.face_named(pos, &src, *n).ok_or_else(|| {
                EvalError(format!("a face of {} is gone", ctx.body_name(fe.body.0)))
            })?,
        );
    }
    let need_faces = || -> EvalResult<()> {
        if faces.is_empty() {
            Err(EvalError("select faces of the body".into()))
        } else {
            Ok(())
        }
    };
    let piece = Piece::Modified(fe.body.0);
    let body = match &fe.kind {
        FaceEditKind::Offset { distance } => {
            need_faces()?;
            let d = ctx.eval_length(distance)?;
            cad_model::offset_face(&src, &faces, d, f.id.0)?
        }
        FaceEditKind::Shell { thickness, outside } => {
            let t = ctx.eval_length(thickness)?;
            if t <= ctx.tol.linear {
                return Err(EvalError("the thickness must be positive".into()));
            }
            let dir = if *outside {
                cad_model::ShellDirection::Outside
            } else {
                cad_model::ShellDirection::Inside
            };
            // Inward walls only remove material; outward ones leave the body
            // as the hollow, so the walls may weigh more or less than it.
            if !*outside {
                out.promises
                    .push(Promise::shrinks("the shell", piece, src.clone(), vec![]));
            }
            cad_model::shell(&src, &faces, t, dir, f.id.0)?
        }
        FaceEditKind::Draft {
            angle,
            neutral,
            flip,
        } => {
            need_faces()?;
            let a = ctx.eval_angle(angle)?;
            let input = ctx.input(pos, neutral, &mut out)?;
            let Geom::Plane(frame) = input.geom else {
                return Err(EvalError(format!(
                    "the neutral plane must be a plane, not {}",
                    input.geom.kind_name()
                )));
            };
            let mut plane = frame.plane();
            if *flip {
                plane.normal = -plane.normal;
            }
            cad_model::draft(&src, &faces, &plane, a, f.id.0)?
        }
        FaceEditKind::Replace { target } => {
            need_faces()?;
            let input = ctx.input(pos, target, &mut out)?;
            let surface = match input.geom {
                Geom::Plane(frame) => Surface::plane(frame),
                Geom::Face { surface, .. } => surface,
                g => {
                    return Err(EvalError(format!(
                        "the target must be a face or a plane, not {}",
                        g.kind_name()
                    )));
                }
            };
            cad_model::replace_face(&src, &faces, &surface, f.id.0)?
        }
        FaceEditKind::Split {
            tool,
            offset,
            angle,
        } => {
            let frame = split_frame(
                ctx,
                pos,
                tool,
                offset.as_deref(),
                angle.as_deref(),
                &mut out,
            )?;
            out.promises
                .push(Promise::keeps("splitting faces", piece, src.clone()));
            cad_model::split_faces_by_plane(&src, &faces, &frame.plane(), f.id.0)?
        }
        FaceEditKind::Emboss {
            sketch,
            profiles,
            depth,
            deboss,
        } => {
            need_faces()?;
            let d = ctx.eval_length(depth)?;
            let solved = solved_sketch(ctx, *sketch)?;
            let regions = super::select_profiles(solved, profiles)?;
            // Each region through everything along the sketch normal.
            let far =
                src.bbox().diagonal() * 2.0 + solved.frame.origin.distance(src.bbox().center());
            let mut prism: Option<cad_brep::Body> = None;
            for r in regions.iter() {
                let p = cad_model::extrude(
                    r,
                    &solved.frame,
                    &cad_model::ExtrudeParams {
                        start: -far,
                        end: far,
                    },
                    f.id.0,
                    ctx.tol,
                )?;
                prism = Some(match prism {
                    None => p,
                    Some(acc) => cad_model::boolean(&acc, &p, cad_model::BoolOp::Union, f.id.0)?,
                });
            }
            let prism = prism.ok_or_else(|| {
                EvalError(format!("{} has no closed profiles", ctx.name(*sketch)))
            })?;
            out.promises.push(if *deboss {
                Promise::shrinks("the emboss", piece, src.clone(), vec![])
            } else {
                Promise::grows("the emboss", piece, src.clone(), vec![])
            });
            cad_model::emboss(&src, &faces, &prism, d, *deboss, f.id.0)?
        }
        FaceEditKind::Silhouette { view } => {
            let input = ctx.input(pos, view, &mut out)?;
            let d = match &input.geom {
                Geom::Plane(frame) => frame.z,
                g => match g.line() {
                    Some((_, dir, _)) => dir,
                    None => {
                        return Err(EvalError(format!(
                            "the view direction must be an axis, a straight edge or a plane, \
                             not {}",
                            g.kind_name()
                        )));
                    }
                },
            };
            out.promises
                .push(Promise::keeps("splitting faces", piece, src.clone()));
            cad_model::silhouette_split(&src, &faces, d, f.id.0)?
        }
    };
    out.modified.push((fe.body.0, body));
    Ok(out)
}

/// Ruled, Extend, Trim, Untrim and Fill (`cad_model::surface_edit`).
pub(super) fn eval_surface_edit(
    ctx: &Ctx,
    pos: usize,
    f: &Feature,
    se: &SurfaceEditFeature,
) -> EvalResult<Output> {
    let mut out = Output::default();
    let src = ctx.body_before(pos, se.body.0)?;
    let gone = |what: &str| EvalError(format!("{what} of {} is gone", ctx.body_name(se.body.0)));
    let mut edges = Vec::with_capacity(se.edges.len());
    for n in &se.edges {
        edges.push(
            ctx.edge_named(pos, &src, *n)
                .ok_or_else(|| gone("an edge"))?,
        );
    }
    let mut faces = Vec::with_capacity(se.faces.len());
    for n in &se.faces {
        faces.push(
            ctx.face_named(pos, &src, *n)
                .ok_or_else(|| gone("a face"))?,
        );
    }
    let fid = f.id.0;
    match &se.kind {
        SurfaceEditKind::Ruled {
            distance,
            mode,
            direction,
        } => {
            let d = ctx.eval_length(distance)?;
            let mode = match mode.as_str() {
                "normal" => cad_model::RuledMode::Normal,
                "tangent" => cad_model::RuledMode::Tangent,
                "direction" => {
                    let Some(r) = direction else {
                        return Err(EvalError("pick the direction of the strips".into()));
                    };
                    let input = ctx.input(pos, r, &mut out)?;
                    let dir = match &input.geom {
                        Geom::Plane(frame) => frame.z,
                        g => match g.line() {
                            Some((_, dir, _)) => dir,
                            None => {
                                return Err(EvalError(format!(
                                    "the direction must be an axis, a straight edge or a \
                                     plane, not {}",
                                    g.kind_name()
                                )));
                            }
                        },
                    };
                    cad_model::RuledMode::Direction(dir)
                }
                other => {
                    return Err(EvalError(format!(
                        "unknown ruled type '{other}' (normal, tangent or direction)"
                    )));
                }
            };
            out.created = vec![cad_model::ruled(&src, &edges, d, mode, fid)?];
        }
        SurfaceEditKind::Extend { distance, tangent } => {
            let d = ctx.eval_length(distance)?;
            if d <= ctx.tol.linear {
                return Err(EvalError("the distance must be positive".into()));
            }
            if edges.is_empty() {
                return Err(EvalError("select boundary edges to extend".into()));
            }
            let body = cad_model::extend(&src, &edges, d, *tangent, fid)?;
            out.modified.push((se.body.0, body));
        }
        SurfaceEditKind::Trim { tool, flip } => {
            let body = match tool {
                TrimToolDef::Plane(r) => {
                    let input = ctx.input(pos, r, &mut out)?;
                    let Geom::Plane(frame) = input.geom else {
                        return Err(EvalError(format!(
                            "the trimming tool must be a plane, planar face or solid, not {}",
                            input.geom.kind_name()
                        )));
                    };
                    cad_model::trim(&src, cad_model::TrimTool::Plane(frame.plane()), !*flip, fid)?
                }
                TrimToolDef::Body(b) => {
                    if b.0 == se.body.0 {
                        return Err(EvalError("a surface cannot trim itself".into()));
                    }
                    let tool = ctx.body_before(pos, b.0)?;
                    if tool.is_sheet() {
                        return Err(EvalError(
                            "trim with a solid body, a plane or a planar face".into(),
                        ));
                    }
                    cad_model::trim(&src, cad_model::TrimTool::Solid(&tool), !*flip, fid)?
                }
            };
            out.modified.push((se.body.0, body));
        }
        SurfaceEditKind::Untrim => {
            out.modified
                .push((se.body.0, cad_model::untrim(&src, &faces)?));
        }
        SurfaceEditKind::Fill => {
            let body = cad_model::fill(&src, fid)?;
            if body.is_sheet() {
                out.messages
                    .push("open edges remain: the result is a surface".into());
            }
            out.modified.push((se.body.0, body));
        }
        SurfaceEditKind::DeleteFaces => {
            let body = cad_model::delete_faces(&src, &faces)?;
            if !src.is_sheet() {
                out.messages
                    .push("the solid is open now: it is a surface body".into());
            }
            out.modified.push((se.body.0, body));
        }
    }
    Ok(out)
}

/// Canvas and Decal: the image's frame (centre, its x and y along the
/// picture's width and height, z the target's normal) and size.
pub(super) fn eval_image(ctx: &Ctx, pos: usize, im: &ImageFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    let input = ctx.input(pos, &im.target, &mut out)?;
    let base = match (&input.geom, im.kind) {
        (Geom::Plane(frame), _) => *frame,
        (
            Geom::Face {
                surface,
                same_sense,
                at,
            },
            ImageKind::Decal,
        ) => {
            let (u, v) = surface.closest_point(*at);
            let mut n = surface.normal(u, v);
            if !*same_sense {
                n = -n;
            }
            Frame::from_normal(surface.eval(u, v), n)
        }
        (g, ImageKind::Canvas) => {
            return Err(EvalError(format!(
                "a canvas goes on a plane or planar face, not {}",
                g.kind_name()
            )));
        }
        (g, ImageKind::Decal) => {
            return Err(EvalError(format!(
                "a decal goes on a face, not {}",
                g.kind_name()
            )));
        }
    };
    let width = ctx.eval_length(&im.width)?;
    if width <= ctx.tol.linear {
        return Err(EvalError("the width must be positive".into()));
    }
    let [pw, ph] = im.pixels;
    let height = width * ph.max(1) as f64 / pw.max(1) as f64;
    let (ox, oy) = (
        ctx.eval_length(&im.offset[0])?,
        ctx.eval_length(&im.offset[1])?,
    );
    let a = ctx.eval_angle(&im.angle)?;
    let (s, c) = a.sin_cos();
    let x = base.x * c + base.y * s;
    let origin = base.origin + base.x * ox + base.y * oy;
    out.plane = Some(Frame::from_normal_x(origin, base.z, x));
    out.metrics = vec![("width".into(), width), ("height".into(), height)];
    Ok(out)
}

/// The kernel's joint type.
fn joint_kind(t: JointType) -> cad_model::joint::JointKind {
    use cad_model::joint::JointKind as K;
    match t {
        JointType::Rigid => K::Rigid,
        JointType::Revolute => K::Revolute,
        JointType::Slider => K::Slider,
        JointType::Cylindrical => K::Cylindrical,
        JointType::PinSlot => K::PinSlot,
        JointType::Planar => K::Planar,
        JointType::Ball => K::Ball,
    }
}

/// A joint's main value from an expression in its unit.
fn primary_value(ctx: &Ctx, t: JointType, e: &str) -> EvalResult<f64> {
    use cad_model::joint::Primary;
    match joint_kind(t).primary() {
        Primary::Angle => ctx.eval_angle(e),
        Primary::Slide => ctx.eval_length(e),
        Primary::None => Ok(0.0),
    }
}

/// The joint origin of a joint input. A Joint Origin on a body is placed
/// on the body as it is at `pos`, so it goes with its component when a
/// joint before `pos` has moved it.
fn joint_input_frame(ctx: &Ctx, pos: usize, r: &GeomRef, out: &mut Output) -> EvalResult<Frame> {
    if let GeomRef::Construction(id) = r
        && let Some(FeatureKind::JointOrigin(o)) = ctx.feature(*id).map(|f| &f.kind)
        && o.at.body_dep().is_some()
    {
        let base = cad_model::joint::origin_frame(&ctx.input(pos, &o.at, out)?.geom)?;
        return joint_origin_placed(ctx, o, base);
    }
    Ok(cad_model::joint::origin_frame(
        &ctx.input(pos, r, out)?.geom,
    )?)
}

/// A joint origin's frame from the frame of its geometry: flipped, moved
/// along and turned about its axis.
fn joint_origin_placed(ctx: &Ctx, o: &JointOriginFeature, base: Frame) -> EvalResult<Frame> {
    let base = if o.flip { base.flipped() } else { base };
    let d = ctx.eval_length(&o.offset)?;
    let a = ctx.eval_angle(&o.angle)?;
    let (s, c) = a.sin_cos();
    let x = base.x * c + base.y * s;
    Ok(Frame::from_normal_x(base.origin + base.z * d, base.z, x))
}

/// The grounded component among those whose bodies the joint moves.
fn grounded_mover<'a>(ctx: &Ctx<'a>, j: &JointFeature) -> Option<&'a str> {
    let comps = &ctx.def.components;
    j.moving.iter().find_map(|b| {
        let owner = comps
            .iter()
            .find(|c| c.bodies.contains(&b.0))
            .or_else(|| comps.iter().find(|c| c.owns_by_feature(b.0)))?;
        owner.grounded.then_some(owner.name.as_str())
    })
}

/// Joint: the moving bodies placed by the origins and moved by the values.
pub(super) fn eval_joint(ctx: &Ctx, pos: usize, j: &JointFeature) -> EvalResult<Output> {
    use cad_model::joint::{JointValues, joint_transform};
    let mut out = Output::default();
    if j.moving.is_empty() {
        return Err(EvalError("the component to move has no bodies".into()));
    }
    let kind = joint_kind(j.kind);
    let fixed = joint_input_frame(ctx, pos, &j.target, &mut out)?;
    let moving = match (&j.origin, j.as_built) {
        (_, true) => fixed,
        (Some(o), false) => joint_input_frame(ctx, pos, o, &mut out)?,
        (None, false) => {
            return Err(EvalError(
                "pick the joint origin on the component to move".into(),
            ));
        }
    };
    let mut v = JointValues {
        angle: ctx.eval_angle(&j.angle)?,
        angle2: ctx.eval_angle(&j.angle2)?,
        slide: ctx.eval_length(&j.slide)?,
        slide2: ctx.eval_length(&j.slide2)?,
        offset: ctx.eval_length(&j.offset)?,
    };
    if let Some(link) = &j.link {
        let Some(FeatureKind::Joint(lead)) = ctx.feature(link.joint).map(|f| &f.kind) else {
            return Err(EvalError("the linked joint is gone".into()));
        };
        let res = ctx.dep(link.joint)?;
        let lead_value = res
            .metrics
            .iter()
            .find(|(k, _)| k == "value")
            .map(|(_, v)| *v)
            .unwrap_or(0.0);
        let from = primary_value(ctx, lead.kind, &link.from)?;
        let to = primary_value(ctx, j.kind, &link.to)?;
        if from.abs() < 1e-12 {
            return Err(EvalError("the motion link's lead value is zero".into()));
        }
        v.set_primary(kind, lead_value * to / from);
    }
    if let Some([lo, hi]) = &j.limits {
        let (lo, hi) = (
            primary_value(ctx, j.kind, lo)?,
            primary_value(ctx, j.kind, hi)?,
        );
        let p = v.primary(kind);
        if lo <= hi && (p < lo || p > hi) {
            v.set_primary(kind, p.clamp(lo, hi));
            out.messages
                .push("the value is held at the joint's limit".into());
            out.warning = true;
        }
    }
    out.metrics = vec![("value".into(), v.primary(kind))];
    out.plane = Some(fixed);
    // Joints never move a grounded component: grounded after the
    // joint was made, it stays where it is.
    if let Some(name) = grounded_mover(ctx, j) {
        out.messages
            .push(format!("{name} is grounded: the joint does not move it"));
        out.warning = true;
        return Ok(out);
    }
    let t = joint_transform(&moving, &fixed, kind, &v, j.flip, j.as_built);
    for b in &j.moving {
        let src = ctx.body_before(pos, b.0)?;
        let mut moved = (*src).clone();
        moved.transform(&t);
        out.modified.push((b.0, moved));
    }
    Ok(out)
}

/// Joint Origin: a frame on geometry.
pub(super) fn eval_joint_origin(
    ctx: &Ctx,
    pos: usize,
    o: &JointOriginFeature,
) -> EvalResult<Output> {
    let mut out = Output::default();
    let input = ctx.input(pos, &o.at, &mut out)?;
    let base = cad_model::joint::origin_frame(&input.geom)?;
    out.plane = Some(joint_origin_placed(ctx, o, base)?);
    Ok(out)
}

/// The cutting plane of Split Face and Split Body: a plane moved `offset`
/// along its normal, or the plane through a line at `angle` from the line's
/// reference plane (then moved `offset`).
pub(super) fn split_frame(
    ctx: &Ctx,
    pos: usize,
    tool: &GeomRef,
    offset: Option<&str>,
    angle: Option<&str>,
    out: &mut Output,
) -> EvalResult<Frame> {
    let input = ctx.input(pos, tool, out)?;
    let frame = match &input.geom {
        Geom::Plane(frame) => {
            if angle.is_some_and(|a| ctx.eval_angle(a).is_ok_and(|v| v.abs() > 1e-12)) {
                return Err(EvalError(
                    "an angle turns the cut about a line: pick a line (an axis or straight \
                     edge) instead of a plane"
                        .into(),
                ));
            }
            *frame
        }
        g if g.line().is_some() => {
            let a = match angle {
                Some(a) => ctx.eval_angle(a)?,
                None => 0.0,
            };
            cs::plane_at_angle(g, a)?
        }
        g => {
            return Err(EvalError(format!(
                "the splitting tool must be a plane, planar face or line, not {}",
                g.kind_name()
            )));
        }
    };
    let d = match offset {
        Some(o) => ctx.eval_length(o)?,
        None => 0.0,
    };
    Ok(frame.translated(frame.z * d))
}

/// The motion of an Align feature.
pub(super) fn align(
    ctx: &Ctx,
    pos: usize,
    from: &GeomRef,
    to: &GeomRef,
    flip: bool,
    out: &mut Output,
) -> EvalResult<Transform> {
    let a = ctx.input(pos, from, out)?;
    let b = ctx.input(pos, to, out)?;
    Ok(cs::align_transform(&a.geom, &b.geom, flip)?)
}

/// Hole: the positions and direction from the placement, the shape from
/// the expressions, drilled with `cad_model::drill`.
pub(super) fn eval_hole(ctx: &Ctx, pos: usize, f: &Feature, h: &HoleFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    let src = ctx.body_before(pos, h.body.0)?;
    let (points, normal) = match &h.placement {
        HolePlacement::Points { face, points } => {
            let input = ctx.input(pos, face, &mut out)?;
            let Geom::Plane(frame) = input.geom else {
                return Err(EvalError(format!(
                    "holes go on a planar face or a plane, not {}",
                    input.geom.kind_name()
                )));
            };
            let n = frame.z;
            let on: Vec<Point3> = points
                .iter()
                .map(|p| *p - n * n.dot(*p - frame.origin))
                .collect();
            (on, n)
        }
        HolePlacement::Sketch { sketch, points } => {
            let solved = solved_sketch(ctx, *sketch)?;
            let sk = &solved.sketch;
            let ids: Vec<cad_sketch::EntityId> = if points.is_empty() {
                crate::feature::sketch_hole_points(sk)
            } else {
                points.clone()
            };
            let mut on = Vec::with_capacity(ids.len());
            for id in ids {
                let p = sk
                    .point(id)
                    .map_err(|_| EvalError(format!("a point of {} is gone", ctx.name(*sketch))))?;
                on.push(solved.frame.uv_to_world(p));
            }
            (on, solved.frame.z)
        }
    };
    if points.is_empty() {
        return Err(EvalError(
            "no hole positions: add points (or circles) to the sketch".into(),
        ));
    }
    let len = |e: &str| ctx.eval_length(e);
    let diameter = match &h.tap {
        Some(t) => {
            let size = cad_model::generators::iso_size(t)
                .ok_or_else(|| EvalError(format!("unknown thread '{t}' (M3 to M24)")))?;
            // The tap drill.
            size.d - size.pitch
        }
        None => len(&h.diameter)?,
    };
    let spec = cad_model::HoleSpec {
        diameter,
        depth: h.depth.as_deref().map(len).transpose()?,
        tip_angle: h
            .tip_angle
            .as_deref()
            .map(|a| ctx.eval_angle(a))
            .transpose()?,
        head: match &h.head {
            HoleHeadDef::Simple => cad_model::HoleHead::Simple,
            HoleHeadDef::Counterbore { diameter, depth } => cad_model::HoleHead::Counterbore {
                diameter: len(diameter)?,
                depth: len(depth)?,
            },
            HoleHeadDef::Countersink { diameter, angle } => cad_model::HoleHead::Countersink {
                diameter: len(diameter)?,
                angle: ctx.eval_angle(angle)?,
            },
        },
    };
    let dir = if h.flip { normal } else { -normal };
    out.modified.push((
        h.body.0,
        cad_model::drill(&src, &spec, &points, dir, f.id.0)?,
    ));
    out.promises.push(Promise::shrinks(
        "the hole",
        Piece::Modified(h.body.0),
        src,
        vec![],
    ));
    if let Some(t) = &h.tap {
        out.messages
            .push(format!("tapped {t}: the thread is cosmetic"));
    }
    Ok(out)
}

/// Thread: checks the faces, picks or checks the ISO size, and draws the
/// helix (the geometry is unchanged: the thread is cosmetic).
pub(super) fn eval_thread(ctx: &Ctx, pos: usize, t: &ThreadFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    let body = ctx.body_before(pos, t.body.0)?;
    if t.faces.is_empty() {
        return Err(EvalError("select cylindrical faces to thread".into()));
    }
    let offset = ctx.eval_length(&t.offset)?;
    let length = t
        .length
        .as_deref()
        .map(|l| ctx.eval_length(l))
        .transpose()?;
    let mut kinds = Vec::new();
    for n in &t.faces {
        let fid = ctx
            .face_named(pos, &body, *n)
            .ok_or_else(|| EvalError(format!("a face of {} is gone", ctx.body_name(t.body.0))))?;
        let face = &body.faces[fid];
        let Surface::Cylinder(c) = &face.surface else {
            return Err(EvalError("threads go on cylindrical faces".into()));
        };
        // A shaft's face points away from the axis, a hole's towards it.
        let external = face.same_sense;
        kinds.push(external);
        let d = 2.0 * c.radius;
        let size = match &t.size {
            Some(s) => cad_model::generators::iso_size(s)
                .ok_or_else(|| EvalError(format!("unknown thread '{s}' (M3 to M24)")))?,
            None => cad_model::generators::ISO_SIZES
                .iter()
                .min_by(|a, b| {
                    let fit = |s: &cad_model::generators::IsoSize| {
                        if external { s.d } else { s.d - s.pitch }
                    };
                    (fit(a) - d).abs().total_cmp(&(fit(b) - d).abs())
                })
                .ok_or_else(|| EvalError("no thread sizes".into()))?,
        };
        // The face's extent along the axis.
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for v in body.face_vertices(fid) {
            let s = (body.vertices[v].point - c.frame.origin).dot(c.frame.z);
            lo = lo.min(s);
            hi = hi.max(s);
        }
        if hi.is_nan() || lo.is_nan() || hi <= lo {
            return Err(EvalError("the face has no length to thread".into()));
        }
        let start = lo + offset;
        let end = match length {
            Some(l) => (start + l).min(hi),
            None => hi,
        };
        if end - start <= ctx.tol.linear {
            return Err(EvalError(
                "the thread is longer than its offset leaves room for".into(),
            ));
        }
        // The helix on the face, 24 points a turn.
        let turns = (end - start) / size.pitch;
        let n = ((turns * 24.0).ceil() as usize).max(2);
        let helix: Vec<Point3> = (0..=n)
            .map(|i| {
                let f = i as f64 / n as f64;
                let a = std::f64::consts::TAU * turns * f;
                c.frame.origin
                    + (c.frame.x * a.cos() + c.frame.y * a.sin()) * c.radius
                    + c.frame.z * (start + (end - start) * f)
            })
            .collect();
        out.decor.push(helix);
        out.messages.push(format!(
            "{}x{} {} thread, {:.2} mm long (cosmetic)",
            size.name,
            size.pitch,
            if external { "external" } else { "internal" },
            end - start
        ));
        out.metrics.push(("pitch".into(), size.pitch));
        out.metrics.push(("major_diameter".into(), size.d));
    }
    if kinds.iter().any(|k| *k != kinds[0]) {
        return Err(EvalError(
            "one Thread feature threads either shafts or holes, not both".into(),
        ));
    }
    Ok(out)
}

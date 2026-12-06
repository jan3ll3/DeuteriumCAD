//! Fillets and chamfers of edges (MODIFY > Fillet and Chamfer).
//!
//! Two constructions (`docs/kernel.md`, "Blends"):
//!
//! - The direct one (`chain`, `station`, `surface`, `topology`,
//!   `diagnose`): the rolling ball (or the cut) is solved station by
//!   station on the faces' own surfaces, the blend surface built through
//!   the stations (exact where the edge and faces allow it, a NURBS
//!   otherwise), and the body's topology rewired along the contact
//!   curves. It takes any edge between any two faces, tangent chains and
//!   closed chains, and reports why a size does not fit.
//! - The tool one (below): each edge is solved as a corner in the plane
//!   across it, the region between the corner and the arc or cut becomes
//!   a tool body (extruded along a straight edge between planes, revolved
//!   about the axis of a circular edge between coaxial planes, cylinders
//!   and cones) and is subtracted or united. It is kept for those cases
//!   when a single edge is blended on its own, because saved designs refer
//!   to the names it gives, and as the fallback when the direct one fails.
//!
//! [`blend_edges_with`] chooses; [`blend_edges`] is the old entry point.

mod axisymmetric;
mod chain;
mod corner;
mod diagnose;
mod fold;
mod limit;
mod over_arc;
mod station;
mod strip;
mod surface;
mod topology;

pub use chain::Chain;
pub use diagnose::{EdgeReport, Reason};
pub use limit::{AdaptiveBlend, blend_adaptive};
use station::Section;
use topology::{ChainBlend, Fail};

use crate::extrude::{ExtrudeParams, extrude};
use crate::revolve::{RevolveParams, revolve};
use crate::{BoolOp, ModelError, ModelResult, boolean};
use cad_brep::{Body, EdgeId, FaceId, PointClass, TopoName, classify_point};
use cad_geom::{Curve3, Surface};
use cad_math::{Frame, Point3, Vec2, Vec3};
use cad_sketch::{Sketch, extract_profiles};
use rayon::prelude::*;
use std::f64::consts::TAU;

/// What to do to an edge.
#[derive(Clone, Debug, PartialEq)]
pub enum Blend {
    /// A round of this radius.
    Fillet(f64),
    /// A round whose radius varies along the chain: `radii` are
    /// `(position along the chain by arc length, 0..1, radius)` in order;
    /// the radius is interpolated linearly or smoothly between them and
    /// held beyond the first and last.
    FilletVariable {
        /// `(position along the chain, radius)` stops in order.
        radii: Vec<(f64, f64)>,
        /// Smooth (else linear) transition between the stops.
        smooth: bool,
    },
    /// A round whose chord (the distance between its two contact curves)
    /// is constant; the radius follows the angle between the faces.
    FilletChord(f64),
    /// A tangent conic with independent contact lengths on the two faces.
    /// Lengths follow the same face ordering and Flip rule as chamfers.
    FilletTwoLengths(f64, f64),
    /// A flat cut setting back this far on each face (first face, second
    /// face).
    Chamfer(f64, f64),
    /// A flat cut setting back the distance on the first face and meeting
    /// the second at the angle (radians) from the first.
    ChamferAngle(f64, f64),
}

impl Blend {
    /// The size the blend is defined by: the radius (the largest of a
    /// variable one), the chord, or the first distance.
    pub fn size(&self) -> f64 {
        match self {
            Blend::Fillet(r) => *r,
            Blend::FilletVariable { radii, .. } => radii.iter().map(|s| s.1).fold(0.0, f64::max),
            Blend::FilletChord(c) => *c,
            Blend::FilletTwoLengths(a, _) | Blend::Chamfer(a, _) | Blend::ChamferAngle(a, _) => *a,
        }
    }

    /// The same blend with its size set (a two-distance chamfer keeps the
    /// ratio of its distances, a variable radius its proportions).
    pub fn with_size(&self, size: f64) -> Blend {
        match self {
            Blend::Fillet(_) => Blend::Fillet(size),
            Blend::FilletVariable { radii, smooth } => {
                let max = self.size();
                let f = if max > 0.0 { size / max } else { 1.0 };
                Blend::FilletVariable {
                    radii: radii.iter().map(|&(p, r)| (p, r * f)).collect(),
                    smooth: *smooth,
                }
            }
            Blend::FilletChord(_) => Blend::FilletChord(size),
            Blend::FilletTwoLengths(a, b) => {
                Blend::FilletTwoLengths(size, if *a > 0.0 { b * size / a } else { size })
            }
            Blend::Chamfer(a, b) => {
                Blend::Chamfer(size, if *a > 0.0 { b * size / a } else { size })
            }
            Blend::ChamferAngle(_, ang) => Blend::ChamferAngle(size, *ang),
        }
    }

    fn what(&self) -> &'static str {
        match self {
            Blend::Fillet(_) | Blend::FilletVariable { .. } => "radius",
            Blend::FilletChord(_) => "chord",
            _ => "distance",
        }
    }

    fn role(&self) -> &'static str {
        match self {
            Blend::Fillet(_)
            | Blend::FilletVariable { .. }
            | Blend::FilletChord(_)
            | Blend::FilletTwoLengths(..) => "fillet",
            _ => "chamfer",
        }
    }
}

/// The corner across an edge: the edge point at the origin, the outward
/// normals of the two faces.
struct Corner {
    n1: Vec2,
    n2: Vec2,
    convex: bool,
}

/// The tool's cross-section in the corner's plane, as a sketch.
fn section(c: &Corner, origin: Vec2, blend: Blend) -> ModelResult<Sketch> {
    let (n1, n2) = (c.n1, c.n2);
    let cos = n1.dot(n2);
    if cos.abs() > 0.999 {
        return Err(ModelError::Degenerate(
            "the faces at the edge are tangent or folded back".into(),
        ));
    }
    // Directions along each face away from the edge.
    let along = |n: Vec2, other: Vec2| {
        let e = n.perp();
        let s = if c.convex { -1.0 } else { 1.0 };
        if e.dot(other) * s > 0.0 { e } else { -e }
    };
    let (e1, e2) = (along(n1, n2), along(n2, n1));
    let mut sk = Sketch::new();
    match blend {
        Blend::ChamferAngle(..)
        | Blend::FilletVariable { .. }
        | Blend::FilletChord(_)
        | Blend::FilletTwoLengths(..) => {
            return Err(ModelError::Unsupported(
                "distance-angle chamfers and variable or chord fillets take the direct \
                 construction"
                    .into(),
            ));
        }
        Blend::Chamfer(d1, d2) => {
            if d1 <= 0.0 || d2 <= 0.0 {
                return Err(ModelError::Degenerate(
                    "the chamfer distance is zero".into(),
                ));
            }
            sk.add_polyline(&[origin, origin + e1 * d1, origin + e2 * d2], true);
        }
        Blend::Fillet(r) => {
            if r <= 0.0 {
                return Err(ModelError::Degenerate("the fillet radius is zero".into()));
            }
            let m = (n1 + n2) / (1.0 + cos);
            let (centre, t1, t2) = if c.convex {
                let centre = -m * r;
                (centre, centre + n1 * r, centre + n2 * r)
            } else {
                let centre = m * r;
                (centre, centre - n1 * r, centre - n2 * r)
            };
            let (centre, t1, t2) = (origin + centre, origin + t1, origin + t2);
            sk.add_line(origin, t1);
            sk.add_line(t2, origin);
            // The short arc between the tangent points (counter-clockwise
            // from one to the other).
            let a1 = (t1 - centre).to_angle();
            let a2 = (t2 - centre).to_angle();
            let ccw = (a2 - a1).rem_euclid(TAU);
            if ccw <= std::f64::consts::PI {
                sk.add_arc(centre, t1, t2);
            } else {
                sk.add_arc(centre, t2, t1);
            }
        }
    }
    Ok(sk)
}

fn face_normal_near(body: &Body, f: FaceId, p: Point3) -> Vec3 {
    let (u, v) = body.faces[f].surface.closest_point(p);
    body.face_normal_at(f, Vec2::new(u, v))
}

/// Builds the tool of one edge and whether it adds material.
fn tool(
    body: &Body,
    cache: &cad_brep::tess::TessCache,
    e: EdgeId,
    blend: &Blend,
    feature: u32,
) -> ModelResult<(Body, bool)> {
    let tol = body.tol;
    let edge = &body.edges[e];
    let faces = body.edge_faces(e);
    if faces.len() != 2 {
        return Err(ModelError::InvalidProfile(
            "only edges between two faces can be blended".into(),
        ));
    }
    let (f1, f2) = (faces[0], faces[1]);
    let iv = edge.interval;
    let size = blend.size();
    // Convexity is local topology, independent of the requested radius.
    // A size-scaled probe can jump across a thin wall at large radii and
    // turn a concave filler into a cutter.
    let convex = station::sides(body, e)?.convex;
    // Whether the edge's end at `p` is a reflex corner: a little beyond
    // it along `out` (the edge's direction leaving the end) is material.
    let reflex = |p: Point3, out: Vec3| -> bool {
        let q = p + out.normalize_or_zero() * (size * 0.05).max(tol.linear * 100.0);
        classify_point(body, cache, q) != PointClass::Outside
    };
    match &edge.curve {
        Curve3::Line(l) => {
            let planar = |f: FaceId| matches!(body.faces[f].surface, Surface::Plane(_));
            if !planar(f1) || !planar(f2) {
                return Err(ModelError::Unsupported(
                    "straight edges are blended between planar faces only".into(),
                ));
            }
            let pm = edge.curve.eval(iv.mid());
            let (n1, n2) = (
                face_normal_near(body, f1, pm),
                face_normal_near(body, f2, pm),
            );
            let d = l.dir.normalize();
            let x = (n1 - d * n1.dot(d)).normalize();
            let y = d.cross(x);
            let to2 = |v: Vec3| Vec2::new(v.dot(x), v.dot(y)).normalize();
            let corner = Corner {
                n1: to2(n1),
                n2: to2(n2),
                convex,
            };
            let sk = section(&corner, Vec2::ZERO, blend.clone())?;
            let profile = extract_profiles(&sk, &tol)
                .into_iter()
                .next()
                .ok_or_else(|| ModelError::Degenerate("the blend section is empty".into()))?;
            let (a, b) = (edge.curve.eval(iv.t0), edge.curve.eval(iv.t1));
            let (start, end) = if (b - a).dot(d) >= 0.0 {
                (a, b)
            } else {
                (b, a)
            };
            // Cutters reach a little past the ends, where the end lies
            // outside the body (past a reflex corner the extension would
            // notch the neighbouring face); fillers stop at them (past
            // the end they would add a lip).
            let ext = size * 0.02 + tol.linear * 100.0;
            let (ext0, ext1) = if corner.convex {
                (
                    if reflex(start, -d) { 0.0 } else { ext },
                    if reflex(end, d) { 0.0 } else { ext },
                )
            } else {
                (0.0, 0.0)
            };
            let frame = Frame {
                origin: start - d * ext0,
                x,
                y,
                z: d,
            };
            let len = start.distance(end) + ext0 + ext1;
            let body = extrude(
                &profile,
                &frame,
                &ExtrudeParams::distance(len),
                feature,
                tol,
            )?;
            Ok((body, !corner.convex))
        }
        Curve3::Circle(circle) => {
            let axis = circle.frame.z;
            let centre = circle.frame.origin;
            let coaxial = |f: FaceId| -> bool {
                match &body.faces[f].surface {
                    Surface::Plane(p) => p.frame.z.cross(axis).length() < 1e-9,
                    Surface::Cylinder(c) => {
                        c.frame.z.cross(axis).length() < 1e-9
                            && (centre - c.frame.origin).cross(axis).length() < tol.linear * 10.0
                    }
                    Surface::Cone(c) => {
                        c.frame.z.cross(axis).length() < 1e-9
                            && (centre - c.frame.origin).cross(axis).length() < tol.linear * 10.0
                    }
                    _ => false,
                }
            };
            if !coaxial(f1) || !coaxial(f2) {
                return Err(ModelError::Unsupported(
                    "circular edges are blended between coaxial planes, cylinders and cones only"
                        .into(),
                ));
            }
            let pm = edge.curve.eval(iv.mid());
            let (n1, n2) = (
                face_normal_near(body, f1, pm),
                face_normal_near(body, f2, pm),
            );
            let radial_mid = (pm - centre - axis * (pm - centre).dot(axis)).normalize();
            let to2 = |v: Vec3| Vec2::new(v.dot(radial_mid), v.dot(axis)).normalize();
            let corner = Corner {
                n1: to2(n1),
                n2: to2(n2),
                convex,
            };
            // Work in the half plane through the axis at the edge's start
            // (a cutter a little before it, so it overlaps the ends,
            // unless the end is a reflex corner).
            let full = (iv.t1 - iv.t0 - TAU).abs() < 1e-9;
            let ext = (size * 0.02 / circle.radius).min(0.05);
            let (ext0, ext1) = if full || !corner.convex {
                (0.0, 0.0)
            } else {
                let at = |t: f64| edge.curve.eval(t);
                let tangent = |t: f64| edge.curve.tangent(t);
                (
                    if reflex(at(iv.t0), -tangent(iv.t0)) {
                        0.0
                    } else {
                        ext
                    },
                    if reflex(at(iv.t1), tangent(iv.t1)) {
                        0.0
                    } else {
                        ext
                    },
                )
            };
            let t0 = iv.t0 - ext0;
            let span = if full {
                TAU
            } else {
                iv.t1 - iv.t0 + ext0 + ext1
            };
            let origin = Vec2::new(circle.radius, 0.0);
            let sk = section(&corner, origin, blend.clone())?;
            let profile = extract_profiles(&sk, &tol)
                .into_iter()
                .next()
                .ok_or_else(|| ModelError::Degenerate("the blend section is empty".into()))?;
            let radial0 = circle.frame.x * t0.cos() + circle.frame.y * t0.sin();
            let frame = Frame {
                origin: centre,
                x: radial0,
                y: axis,
                z: radial0.cross(axis),
            };
            let body = revolve(
                &profile,
                &frame,
                &RevolveParams {
                    axis_origin: Vec2::ZERO,
                    axis_dir: Vec2::Y,
                    angle: span,
                },
                feature,
                tol,
            )?;
            Ok((body, !corner.convex))
        }
        _ => Err(ModelError::Unsupported(
            "blends of curved (spline or elliptic) edges".into(),
        )),
    }
}

/// The tool's entities renamed after the edge it blends, so the faces of
/// one feature's blends have names of their own (derived, the same on
/// every regeneration).
fn name_after(mut tool: Body, edge: TopoName, feature: u32) -> Body {
    for (_, v) in tool.vertices.iter_mut() {
        v.name = TopoName::derived(feature, "blend", &[edge, v.name]);
    }
    for (_, e) in tool.edges.iter_mut() {
        e.name = TopoName::derived(feature, "blend", &[edge, e.name]);
    }
    for (_, f) in tool.faces.iter_mut() {
        f.name = TopoName::derived(feature, "blend", &[edge, f.name]);
    }
    tool
}

/// The names of one edge's blend tool as it is built, before
/// [`blend_edges`] names it after its edge.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolNames {
    /// Its faces' names.
    pub faces: Vec<TopoName>,
    /// Its edges' names.
    pub edges: Vec<TopoName>,
}

/// The names the tools of `edges` have as built (empty for an edge whose
/// tool cannot be built). Blends used to keep them, so that designs saved
/// before [`blend_edges`] named its tools after their edges refer to the
/// blends' faces and edges by them; see `cad_doc`'s legacy name
/// resolution.
pub fn blend_tool_names(
    body: &Body,
    edges: &[EdgeId],
    blend: Blend,
    feature: u32,
) -> Vec<ToolNames> {
    if body.is_mesh() {
        return vec![ToolNames::default(); edges.len()];
    }
    let cache = cad_brep::tess::tess_cache(body, &cad_geom::TessTol::default());
    edges
        .par_iter()
        .map(|&e| match tool(body, &cache, e, &blend, feature) {
            Ok((t, _)) => ToolNames {
                faces: t.faces.iter().map(|(_, f)| f.name).collect(),
                edges: t.edges.iter().map(|(_, e)| e.name).collect(),
            },
            Err(_) => ToolNames::default(),
        })
        .collect()
}

/// Fillets or chamfers edges of a body.
///
/// The tools of the edges are built independently (in parallel, kept in
/// edge order). Tools that do not touch go in together: one subtraction of
/// every cutter and one union of every filler (touching tools, at a corner,
/// are united first), which is what one boolean per edge gives, without
/// re-intersecting the growing body each time. When that fails, the edges
/// are blended one at a time as before.
pub fn blend_edges(body: &Body, edges: &[EdgeId], blend: Blend, feature: u32) -> ModelResult<Body> {
    blend_with_path(body, edges, blend, &BlendOptions::default(), feature).map(|(b, _)| b)
}

/// [`blend_edges`], and whether the edges went in together (false: one at
/// a time, the fallback, or a single edge).
pub(crate) fn blend_edges_path(
    body: &Body,
    edges: &[EdgeId],
    blend: Blend,
    feature: u32,
) -> ModelResult<(Body, bool)> {
    if body.is_mesh() {
        return Err(ModelError::MeshBody);
    }
    if edges.is_empty() {
        return Err(ModelError::Degenerate("no edges to blend".into()));
    }
    // Classification needs the face loops only, not their triangles.
    let cache = cad_brep::tess::tess_cache(body, &cad_geom::TessTol::default());
    let tools: Vec<(Body, bool)> = edges
        .par_iter()
        .map(|&e| {
            let (t, adds) = tool(body, &cache, e, &blend, feature)?;
            Ok((name_after(t, body.edges[e].name, feature), adds))
        })
        .collect::<ModelResult<Vec<_>>>()?;
    let (fillers, cutters): (Vec<(Body, bool)>, Vec<(Body, bool)>) =
        tools.into_iter().partition(|(_, adds)| *adds);
    let cutters: Vec<Body> = cutters.into_iter().map(|(t, _)| t).collect();
    let fillers: Vec<Body> = fillers.into_iter().map(|(t, _)| t).collect();
    let together = || -> ModelResult<Body> {
        let mut out = body.clone();
        if !cutters.is_empty() {
            let tool = crate::boolean::union_all(cutters.clone(), feature)?;
            out = boolean(&out, &tool, BoolOp::Subtract, feature)?;
        }
        if !fillers.is_empty() {
            let tool = crate::boolean::union_all(fillers.clone(), feature)?;
            out = boolean(&out, &tool, BoolOp::Union, feature)?;
        }
        Ok(out)
    };
    if edges.len() > 1
        && let Ok(out) = together()
        && cad_brep::validate(&out).is_empty()
    {
        return Ok((out, true));
    }
    let mut out = body.clone();
    for t in &cutters {
        out = boolean(&out, t, BoolOp::Subtract, feature)?;
    }
    for t in &fillers {
        out = boolean(&out, t, BoolOp::Union, feature)?;
    }
    Ok((out, false))
}

// ----- the direct construction and the choice between the two ----------

/// Which construction a blend uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Method {
    /// The tool construction for single straight edges between planes and
    /// circular edges between coaxial faces blended on their own (the
    /// names saved designs refer to), the direct one otherwise, and the
    /// tool one again should the direct one fail where it can help.
    #[default]
    Auto,
    /// The direct construction only.
    Direct,
    /// The tool construction only.
    Tool,
}

/// Options of a blend.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BlendOptions {
    /// Extend every picked edge over the edges that continue it smoothly
    /// and blend the chain as one.
    pub tangent_chain: bool,
    /// Swap the sides a chamfer's distances (or its distance and angle)
    /// apply to.
    pub flip: bool,
    /// Resolve consumed faces and overlapping blends with solid tool
    /// booleans where the edge/surface pair supports them. The requested
    /// size is retained; the result must be a closed, validated solid.
    pub resolve_overlaps: bool,
    /// Limit an oversized request to a tested valid size.
    pub auto_limit: bool,
    /// Beyond the radius limit, deform a constant fillet into a tangent
    /// conic where supported (implies automatic limiting).
    pub deform_beyond_limit: bool,
    /// Previously applied size, revalidated as a seed for bounded fitting
    /// of expensive spline/elliptic edges.
    pub limit_seed: Option<f64>,
    /// The construction.
    pub method: Method,
}

/// Whether the tool construction handles edge `e` (a straight edge
/// between planes, a circular edge between coaxial planes, cylinders and
/// cones).
fn tool_supports(body: &Body, e: EdgeId) -> bool {
    let edge = &body.edges[e];
    let faces = body.edge_faces(e);
    if faces.len() != 2 {
        return false;
    }
    let tol = body.tol;
    match &edge.curve {
        Curve3::Line(_) => faces
            .iter()
            .all(|&f| matches!(body.faces[f].surface, Surface::Plane(_))),
        Curve3::Circle(circle) => {
            let axis = circle.frame.z;
            let centre = circle.frame.origin;
            faces.iter().all(|&f| match &body.faces[f].surface {
                Surface::Plane(p) => p.frame.z.cross(axis).length() < 1e-9,
                Surface::Cylinder(c) => {
                    c.frame.z.cross(axis).length() < 1e-9
                        && (centre - c.frame.origin).cross(axis).length() < tol.linear * 10.0
                }
                Surface::Cone(c) => {
                    c.frame.z.cross(axis).length() < 1e-9
                        && (centre - c.frame.origin).cross(axis).length() < tol.linear * 10.0
                }
                _ => false,
            })
        }
        _ => false,
    }
}

/// The sections of a chain's pieces, in each piece's own left/right
/// terms: a chamfer's first distance goes on the first face (the face of
/// the edge's first coedge) of the chain's first edge and stays on that
/// side of the chain.
fn sections_for(body: &Body, chain: &Chain, blend: &Blend, flip: bool) -> Vec<Section> {
    let (e0, fwd0) = chain.edges[0];
    // Is the first face of the first edge its left face?
    let first_is_left = body.coedges[body.edges[e0].coedges[0]].forward;
    let first_on_left = first_is_left != flip;
    // Each piece's share of the chain's length, for variable radii.
    let lengths: Vec<f64> = chain
        .edges
        .iter()
        .map(|&(e, _)| body.edges[e].curve.length(body.edges[e].interval))
        .collect();
    let total: f64 = lengths.iter().sum::<f64>().max(1e-300);
    let mut from = 0.0;
    chain
        .edges
        .iter()
        .zip(lengths.iter())
        .map(|(&(_, fwd), &len)| {
            let (a, b) = (from / total, (from + len) / total);
            from += len;
            // The chain's left is the piece's left when the piece runs
            // forward; the first distance is on the chain's left when it
            // is on the first piece's left and that piece runs forward.
            let first_on_chain_left = first_on_left == fwd0;
            let first_on_piece_left = first_on_chain_left == fwd;
            match blend {
                Blend::Fillet(r) => Section::Ball(*r),
                Blend::FilletChord(c) => Section::Chord(*c),
                Blend::FilletVariable { radii, smooth } => {
                    // The stops within this piece, in its own parameter
                    // direction, with the ends' radii.
                    let at = |p: f64| station::interpolate_stops(radii, p, *smooth);
                    let span = (b - a).max(1e-300);
                    let mut stops: Vec<(f64, f64)> = vec![(0.0, at(a)), (1.0, at(b))];
                    for &(p, r) in radii {
                        if p > a && p < b {
                            stops.push(((p - a) / span, r));
                        }
                    }
                    if !fwd {
                        for s in &mut stops {
                            s.0 = 1.0 - s.0;
                        }
                    }
                    stops.sort_by(|x, y| x.0.total_cmp(&y.0));
                    Section::VarBall {
                        stops,
                        smooth: *smooth,
                    }
                }
                Blend::FilletTwoLengths(d1, d2) | Blend::Chamfer(d1, d2) => {
                    let (d1, d2) = (*d1, *d2);
                    let (left, right) = if first_on_piece_left {
                        (d1, d2)
                    } else {
                        (d2, d1)
                    };
                    if matches!(blend, Blend::FilletTwoLengths(..)) {
                        Section::TwoLengths { left, right }
                    } else {
                        Section::Cut { left, right }
                    }
                }
                Blend::ChamferAngle(d, angle) => Section::CutAngle {
                    distance: *d,
                    angle: *angle,
                    on_right: !first_on_piece_left,
                },
            }
        })
        .collect()
}

/// Whether two chains share a vertex (a corner: not handled by the
/// direct construction yet).
fn chains_touch(body: &Body, chains: &[Chain]) -> bool {
    let verts = |c: &Chain| -> Vec<cad_brep::VertexId> {
        c.edges
            .iter()
            .flat_map(|&(e, _)| [body.edges[e].start, body.edges[e].end])
            .collect()
    };
    let sets: Vec<Vec<cad_brep::VertexId>> = chains.iter().map(verts).collect();
    for i in 0..sets.len() {
        for j in i + 1..sets.len() {
            if sets[i].iter().any(|v| sets[j].contains(v)) {
                return true;
            }
        }
    }
    false
}

/// The direct construction of every chain (computed in parallel), applied
/// in order. Edges whose spine folds back are split at the folds first
/// and the blend trimmed there afterwards (FIL-14); faces whose strip
/// between two blends has no width are eliminated afterwards and the
/// blends left on one surface merged (FIL-17).
fn direct(
    body: &Body,
    chains: &[Chain],
    blend: &Blend,
    flip: bool,
    feature: u32,
    eliminate: bool,
    weight_scale: f64,
    arcs: &[over_arc::OverArc],
) -> Result<Body, (usize, Fail)> {
    let sections: Vec<Vec<Section>> = chains
        .iter()
        .map(|c| sections_for(body, c, blend, flip))
        .collect();
    let (work, chains, folds) =
        fold::split(body, chains, &sections, feature, false).map_err(|f| {
            // The chain that folds, so the failure is explained on it.
            let ci = (0..chains.len())
                .find(|&i| {
                    fold::split(body, &chains[i..=i], &sections[i..=i], feature, false).is_err()
                })
                .unwrap_or(0);
            (ci, f)
        })?;
    let body = &work;
    let chains = &chains[..];
    let fold_pieces = fold::fold_pieces(chains, &folds);
    let sections: Vec<Vec<Section>> = chains
        .iter()
        .map(|c| sections_for(body, c, blend, flip))
        .collect();
    // Corners: where chains meet, solved first and shared.
    let mut corners = corner::corners(body, chains, &sections, weight_scale).map_err(|f| (0, f))?;
    // Over the corner arcs the blend cannot go round.
    for oa in arcs {
        corners.push(
            over_arc::corner(body, oa, chains, &sections, weight_scale)
                .map_err(|f| (oa.ends[0].0, f))?,
        );
    }
    let mut corner_ends: Vec<[Option<corner::CornerEnd>; 2]> = vec![[None, None]; chains.len()];
    for c in &corners {
        for &(ci, end) in &c.ends {
            let ce = c
                .end_of(body, ci, &chains[ci], &sections[ci], end)
                .map_err(|f| (ci, f))?;
            corner_ends[ci][end as usize] = Some(ce);
        }
    }
    let computed: Vec<Result<ChainBlend, Fail>> = chains
        .par_iter()
        .zip(sections.par_iter())
        .zip(corner_ends.par_iter())
        .map(|((c, s), ce)| {
            ChainBlend::compute_weighted(body, c, s, ce.clone(), false, &fold_pieces, weight_scale)
        })
        .collect();
    let mut blends = Vec::with_capacity(computed.len());
    for (i, cb) in computed.into_iter().enumerate() {
        blends.push(cb.map_err(|f| (i, f))?);
    }
    let mut out = body.clone();
    let mut state = topology::CornerState::default();
    let mut applied = Vec::with_capacity(blends.len());
    for (i, cb) in blends.iter().enumerate() {
        applied.push(
            cb.apply(&mut out, feature, blend.role(), &mut state)
                .map_err(|e| (i, Fail::Other(e.to_string())))?,
        );
    }
    for c in &corners {
        corner::close(&mut out, c, &state, feature, blend.role()).map_err(|f| (c.ends[0].0, f))?;
    }
    state.finish(&mut out);
    for fj in &folds {
        fold::trim(
            &mut out,
            &blends[fj.chain],
            &mut applied[fj.chain],
            fj,
            feature,
        )
        .map_err(|f| (fj.chain, f))?;
    }
    if eliminate {
        let gone =
            strip::eliminate(&mut out, feature).map_err(|e| (0, Fail::Other(e.to_string())))?;
        if gone > 0 {
            crate::merge_faces(&mut out);
        }
    }
    let issues = cad_brep::validate(&out);
    if let Some(issue) = issues.first() {
        return Err((
            0,
            Fail::Other(format!("the blend's topology is invalid: {issue:?}")),
        ));
    }
    Ok(out)
}

/// The error for a chain the direct construction could not blend: the
/// diagnostics of its first edge that does not fit, else the failure.
/// Bounded in cost (a regeneration must fail at once): the reason is the
/// failure's and the limit an estimate; `blend_check` searches for it.
fn explain(body: &Body, chain: &Chain, blend: &Blend, flip: bool, fail: &Fail) -> ModelError {
    let what = blend.what();
    // A round that folds back is explained on the edge where it folds (an
    // arc tighter than the radius), not on the first edge of the chain.
    if matches!(fail, Fail::SelfIntersecting) && chain.edges.len() > 1 {
        let folds = chain
            .edges
            .iter()
            .find(|&&(e, _)| diagnose::fold_bound(body, e).is_some_and(|b| b < blend.size()));
        if let Some(&(e, _)) = folds {
            let single = Chain {
                edges: vec![(e, true)],
                closed: chain::smooth_ring(body, e),
            };
            let make = |s: f64| sections_for(body, &single, &blend.with_size(s), flip)[0].clone();
            let r = diagnose::quick_report(body, e, &make, blend.size(), what, fail);
            return ModelError::Degenerate(r.message);
        }
    }
    for &(e, _) in &chain.edges {
        let single = Chain {
            edges: vec![(e, true)],
            closed: chain::smooth_ring(body, e),
        };
        let make = |s: f64| sections_for(body, &single, &blend.with_size(s), flip)[0].clone();
        // A chain of one edge failed on that edge; in a longer chain the
        // first edge that does not fit on its own explains it.
        let own = if chain.edges.len() == 1 {
            Some(fail.clone())
        } else {
            diagnose::feasible_quick(body, e, make(blend.size())).err()
        };
        if let Some(own) = own {
            let r = diagnose::quick_report(body, e, &make, blend.size(), what, &own);
            return match own {
                Fail::Topology(_) => ModelError::Unsupported(r.message),
                _ => ModelError::Degenerate(r.message),
            };
        }
    }
    let names: Vec<String> = chain
        .edges
        .iter()
        .map(|&(e, _)| body.edges[e].name.to_string())
        .collect();
    let msg = format!(
        "{} of edge {}: {}",
        blend.role(),
        names.join(", "),
        fail.message()
    );
    match fail {
        Fail::Topology(_) => ModelError::Unsupported(msg),
        _ => ModelError::Degenerate(msg),
    }
}

/// Fillets or chamfers edges with options: tangent chains, flipped
/// chamfer sides and the construction. Returns the body and whether the
/// direct construction made it.
pub fn blend_with_path(
    body: &Body,
    edges: &[EdgeId],
    blend: Blend,
    opts: &BlendOptions,
    feature: u32,
) -> ModelResult<(Body, bool)> {
    blend_adaptive(body, edges, blend, opts, feature).map(|r| (r.body, r.direct))
}

fn strict_with_path(
    body: &Body,
    edges: &[EdgeId],
    blend: Blend,
    opts: &BlendOptions,
    feature: u32,
) -> ModelResult<(Body, bool)> {
    if body.is_mesh() {
        return Err(ModelError::MeshBody);
    }
    if edges.is_empty() {
        return Err(ModelError::Degenerate("no edges to blend".into()));
    }
    if !blend.size().is_finite() || blend.size() <= body.tol.linear {
        return Err(ModelError::Degenerate(format!(
            "the {} must be finite and positive",
            blend.what()
        )));
    }
    if let Blend::FilletTwoLengths(_, second) = blend
        && (!second.is_finite() || second <= body.tol.linear)
    {
        return Err(ModelError::Degenerate(
            "the second fillet length must be finite and positive".into(),
        ));
    }
    let chains = chain::chains(body, edges, opts.tangent_chain);
    // Corner arcs a fillet or chamfer of this size cannot go round leave
    // the chains: the blends either side meet over them (over_arc).
    let fold_size = match blend {
        Blend::Fillet(r) => Some(r),
        Blend::Chamfer(a, b) => Some(a.min(b)),
        _ => None,
    };
    let (chains, arcs) = match fold_size {
        Some(size) if opts.method != Method::Tool => over_arc::open_chains(body, &chains, size),
        _ => (chains, Vec::new()),
    };
    // Strict blends stop before contacts cross. Resolve Overlaps can
    // instead trim solid tools against one another and against the body.
    // Contacts that coincide still use direct face elimination (FIL-17).
    let sections: Vec<Vec<Section>> = chains
        .iter()
        .map(|c| sections_for(body, c, &blend, opts.flip))
        .collect();
    let expanded: Vec<EdgeId> = chains
        .iter()
        .flat_map(|c| c.edges.iter().map(|&(e, _)| e))
        .collect();
    let tool_ok = matches!(blend, Blend::Fillet(_) | Blend::Chamfer(..))
        && arcs.is_empty()
        && expanded.iter().all(|&e| tool_supports(body, e));
    let tool_blend = match blend {
        Blend::Chamfer(d1, d2) if opts.flip => Blend::Chamfer(d2, d1),
        ref b => b.clone(),
    };
    let tool = || {
        let b = if opts.resolve_overlaps
            && let Some(result) = axisymmetric::resolve(body, &expanded, &blend, feature)
        {
            result?
        } else {
            blend_edges_path(body, &expanded, tool_blend.clone(), feature)?.0
        };
        if b.is_empty() || b.shells.is_empty() || b.shells.iter().any(|(_, s)| !s.closed) {
            return Err(ModelError::Degenerate(
                "the blend consumes the solid or leaves an open shell".into(),
            ));
        }
        if let Some(issue) = cad_brep::validate(&b).first() {
            return Err(ModelError::Degenerate(format!(
                "the blend's solid tool result is invalid: {issue:?}"
            )));
        }
        Ok((b, false))
    };
    let cuts = over_arc::strip_cuts(body, &chains, &arcs, blend.size());
    let coincident = match strip::check(body, &chains, &sections, blend.size(), &cuts) {
        Ok(c) => c,
        Err(o) => {
            if opts.resolve_overlaps && tool_ok && opts.method != Method::Direct {
                return tool();
            }
            let name = |e: EdgeId| body.edges[e].name.to_string();
            return Err(ModelError::Degenerate(format!(
                "edge {}: {} {} does not fit (its {} meets the {} of edge {} on face {}); the largest {} that keeps them apart is about {:.4}",
                name(o.edge_a),
                blend.what(),
                blend.size(),
                blend.role(),
                blend.role(),
                name(o.edge_b),
                body.faces[o.face].name,
                blend.what(),
                o.limit
            )));
        }
    };
    let eliminate = !coincident.is_empty();
    let touching = chains_touch(body, &chains);
    let simple = tool_ok && chains.iter().all(|c| c.edges.len() == 1) && !touching && !eliminate;
    // The tool construction puts a chamfer's first distance on the edge's
    // first face (that of its first coedge), as the direct one does: Flip
    // swaps the distances for it.
    match opts.method {
        Method::Tool => return tool(),
        // The tool construction first for the simple cases (the names
        // saved designs refer to); where it fails (a cap round deeper
        // than half the cylinder's radius, say) the direct one takes
        // over and, failing too, explains.
        Method::Auto if simple => {
            if let Ok(b) = tool() {
                return Ok(b);
            }
        }
        _ => {}
    }
    match direct(
        body, &chains, &blend, opts.flip, feature, eliminate, 1.0, &arcs,
    ) {
        Ok(b) => Ok((b, true)),
        Err((ci, fail)) => {
            // Strict mode uses tools only for simple edges and unsupported
            // corner topology. Resolve Overlaps also tries consumed faces
            // and short ends, keeping the size and accepting only a solid.
            if opts.method == Method::Auto
                && tool_ok
                && (opts.resolve_overlaps || simple || matches!(fail, Fail::Topology(_)))
                && let Ok(b) = tool()
            {
                return Ok(b);
            }
            Err(explain(body, &chains[ci], &blend, opts.flip, &fail))
        }
    }
}

/// [`blend_with_path`] without the path.
pub fn blend_edges_with(
    body: &Body,
    edges: &[EdgeId],
    blend: Blend,
    opts: &BlendOptions,
    feature: u32,
) -> ModelResult<Body> {
    blend_with_path(body, edges, blend, opts, feature).map(|(b, _)| b)
}

/// The tangent chains the edges would be blended as.
pub fn blend_chains(body: &Body, edges: &[EdgeId], tangent_chain: bool) -> Vec<Chain> {
    chain::chains(body, edges, tangent_chain)
}

/// Reports, for every edge, whether the blend fits it, the largest size
/// that does and why a larger one does not. Each edge is judged on its
/// own.
pub fn blend_check(
    body: &Body,
    edges: &[EdgeId],
    blend: Blend,
    opts: &BlendOptions,
) -> Vec<EdgeReport> {
    if body.is_mesh() {
        return Vec::new();
    }
    let what = blend.what();
    edges
        .par_iter()
        .map(|&e| {
            if body.edges[e].coedges.len() != 2 {
                return EdgeReport {
                    edge: body.edges[e].name,
                    size: blend.size(),
                    fits: false,
                    max: None,
                    reason: Some(Reason::Topology),
                    message: format!(
                        "edge {}: only edges between two faces can be blended",
                        body.edges[e].name
                    ),
                };
            }
            let single = Chain {
                edges: vec![(e, true)],
                closed: chain::smooth_ring(body, e),
            };
            let make =
                |s: f64| sections_for(body, &single, &blend.with_size(s), opts.flip)[0].clone();
            diagnose::report(body, e, &make, blend.size(), what)
        })
        .collect()
}

//! The manipulators of a feature's dialog (`feature.handles`): for every
//! numeric input that has a canvas manipulator, where the handle
//! sits and how a drag maps to the value — an arrow along an axis for a
//! distance, a knob pulled across an edge or out of a hole for a radius or a
//! diameter, an arc about an axis for an angle, one arrow of a triad for a
//! component of a translation (`docs/behaviour/solid-create.md` 0.4,
//! MAN-xx in `solid-modify-construct.md`). DeuteriumCAD's own Offset and Angle
//! of Split Body and Split Face get the same: an arrow along the cutting
//! plane's normal at the middle of the cut, an arc about a line tool.
//!
//! The geometry is read from the document as the feature sees it: the
//! bodies before it, its sketch and profiles, its evaluated plane. The
//! desktop application draws the handles over the model, hit-tests and
//! drags them (`cad_app::manipulator`); agents read the same anchors here.
//! A handle's grip is at `origin + axis · value · scale` (an arc's at the
//! angle `value · scale` from `reference` about `axis`, at `radius`).

use super::*;
use cad_doc::{
    BlendFeature, BlendKind, Document, ExtrudeFeature, FaceEditFeature, FaceEditKind, GeomRef,
    HoleFeature, HolePlacement, RevolveFeature, SurfaceFeature, Unit,
};
use cad_math::{Aabb3, Frame, Plane, Transform};
use cad_model::construct::Geom;
use std::f64::consts::TAU;

/// What a handle looks like and how it is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandleKind {
    /// An arrow along `axis`: a distance. Dragged back through zero the
    /// value goes negative and the arrow points the other way.
    Arrow,
    /// A knob pulled along `axis`: a radius (a fillet's, pulled across its
    /// edge) or a diameter.
    Knob,
    /// An arc about `axis`: an angle.
    Arc,
    /// One arrow of a translation triad: the `component` of a vector.
    Triad,
}

impl HandleKind {
    /// The name `feature.handles` gives it.
    pub fn name(self) -> &'static str {
        match self {
            HandleKind::Arrow => "arrow",
            HandleKind::Knob => "knob",
            HandleKind::Arc => "arc",
            HandleKind::Triad => "triad",
        }
    }
}

/// One manipulator of a feature's dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct FeatureHandle {
    /// The `feature.edit` key it sets (the dialog field).
    pub key: &'static str,
    /// For a vector field, the component it sets (Move's translation).
    pub component: Option<usize>,
    /// What the dialog calls the value.
    pub label: &'static str,
    /// Arrow, knob, arc or triad arrow.
    pub kind: HandleKind,
    /// A length (mm) or an angle (radians).
    pub unit: Unit,
    /// Where the value is zero (an arc: its centre).
    pub origin: Point3,
    /// The unit direction the value grows along (an arc: its rotation
    /// axis, right-handed).
    pub axis: Vec3,
    /// An arc: the unit direction, square to `axis`, of the angle zero.
    pub reference: Vec3,
    /// An arc: its radius in mm (0: drawn at a fixed size on the screen).
    pub radius: f64,
    /// The value now, mm or radians.
    pub value: f64,
    /// Model length (an arc: angle) the grip moves per unit of value.
    pub scale: f64,
    /// The smallest value allowed.
    pub min: Option<f64>,
    /// The largest value allowed.
    pub max: Option<f64>,
}

impl FeatureHandle {
    fn new(
        key: &'static str,
        label: &'static str,
        kind: HandleKind,
        unit: Unit,
        origin: Point3,
        axis: Vec3,
        value: f64,
    ) -> Self {
        Self {
            key,
            component: None,
            label,
            kind,
            unit,
            origin,
            axis,
            reference: Vec3::ZERO,
            radius: 0.0,
            value,
            scale: 1.0,
            min: None,
            max: None,
        }
    }

    fn scaled(mut self, scale: f64) -> Self {
        self.scale = scale;
        self
    }

    fn at_least(mut self, min: f64) -> Self {
        self.min = Some(min);
        self
    }

    fn within(mut self, min: f64, max: f64) -> Self {
        self.min = Some(min);
        self.max = Some(max);
        self
    }

    /// An arc about `axis` through `centre`, its zero towards `reference`,
    /// `radius` mm out (0: a fixed size on the screen).
    fn arc(
        key: &'static str,
        label: &'static str,
        centre: Point3,
        axis: Vec3,
        reference: Vec3,
        radius: f64,
        value: f64,
    ) -> Self {
        let mut h = Self::new(
            key,
            label,
            HandleKind::Arc,
            Unit::Angle,
            centre,
            axis,
            value,
        );
        h.reference = reference;
        h.radius = radius;
        h
    }

    /// The point of an arc at `angle`, `radius` from its centre.
    pub fn arc_point(&self, angle: f64, radius: f64) -> Point3 {
        let side = self.axis.cross(self.reference);
        self.origin + (self.reference * angle.cos() + side * angle.sin()) * radius
    }

    /// Where the grip is: along the axis, or on the arc at `radius` (an
    /// arc drawn at a fixed size is given the radius it is drawn at).
    pub fn grip(&self, radius: f64) -> Point3 {
        match self.kind {
            HandleKind::Arc => self.arc_point(self.value * self.scale, radius),
            _ => self.origin + self.axis * (self.value * self.scale),
        }
    }

    /// The value with the limits applied.
    pub fn clamp(&self, v: f64) -> f64 {
        let v = self.min.map_or(v, |m| v.max(m));
        self.max.map_or(v, |m| v.min(m))
    }

    fn is_finite(&self) -> bool {
        self.origin.is_finite()
            && self.axis.is_finite()
            && self.reference.is_finite()
            && self.value.is_finite()
            && self.scale.is_finite()
            && self.scale.abs() > 1e-9
            && self.radius.is_finite()
            && (self.axis.length() - 1.0).abs() < 1e-6
    }

    /// What `feature.handles` says about it (lengths in mm, angles in
    /// degrees).
    pub fn to_json(&self) -> Value {
        let angle = self.unit == Unit::Angle;
        let out = |v: f64| if angle { v.to_degrees() } else { v };
        let v3 = |v: Vec3| json!([v.x, v.y, v.z]);
        let fixed = self.kind == HandleKind::Arc && self.radius <= 0.0;
        json!({
            "key": self.key,
            "component": self.component,
            "label": self.label,
            "kind": self.kind.name(),
            "unit": if angle { "angle" } else { "length" },
            "origin": v3(self.origin),
            "axis": v3(self.axis),
            "reference": (self.kind == HandleKind::Arc).then(|| v3(self.reference)),
            "radius": (self.kind == HandleKind::Arc).then_some(self.radius),
            "value": out(self.value),
            "scale": self.scale,
            "grip": (!fixed).then(|| v3(self.grip(self.radius))),
            "min": self.min.map(out),
            "max": self.max.map(out),
        })
    }
}

/// `feature.handles`: the feature's manipulators.
pub(super) fn run(s: &Session, args: &Value) -> ApiResult<Value> {
    let id = feature_req(args, "id")?;
    if s.document.feature(id).is_none() {
        return Err(ApiError::State(format!("feature {} does not exist", id.0)));
    }
    let handles: Vec<Value> = feature_handles(s, id)
        .iter()
        .map(FeatureHandle::to_json)
        .collect();
    Ok(json!({"feature": id.0, "handles": handles}))
}

/// The manipulators of feature `id`'s dialog, in dialog order; none for a
/// feature without a canvas handle, or whose inputs are gone.
pub fn feature_handles(s: &Session, id: FeatureId) -> Vec<FeatureHandle> {
    let doc = &s.document;
    let Some(f) = doc.feature(id) else {
        return Vec::new();
    };
    let at = doc.def().index_of(id).unwrap_or(0);
    let mut out = Vec::new();
    match &f.kind {
        FeatureKind::Extrude(e) => extrude(doc, at, e, &mut out),
        FeatureKind::Revolve(r) => revolve(doc, r, &mut out),
        FeatureKind::Blend(b) => blend(doc, at, id, b, &mut out),
        FeatureKind::FaceEdit(FaceEditFeature {
            body,
            kind:
                FaceEditKind::Split {
                    tool,
                    offset,
                    angle: a,
                },
            ..
        }) => {
            let split = Split {
                tool,
                offset: offset.as_deref(),
                angle: a.as_deref(),
            };
            split.handles(doc, at, id, body.0, &mut out);
        }
        FeatureKind::FaceEdit(fe) => face_edit(doc, at, fe, &mut out),
        FeatureKind::Plane(PlaneFeature::Offset { distance, .. }) => {
            if let (Some(frame), Some(d)) = (doc.plane_of(id), length(doc, distance)) {
                out.push(FeatureHandle::new(
                    "distance",
                    "Offset",
                    HandleKind::Arrow,
                    Unit::Length,
                    frame.origin - frame.z * d,
                    frame.z,
                    d,
                ));
            }
        }
        FeatureKind::Hole(h) => hole(doc, at, h, &mut out),
        FeatureKind::Transform(TransformFeature::Split {
            body,
            plane,
            line,
            offset,
            angle: a,
        }) => {
            let tool = match line {
                Some(l) => l.clone(),
                None => GeomRef::Plane(plane.clone()),
            };
            let split = Split {
                tool: &tool,
                offset: offset.as_deref(),
                angle: a.as_deref(),
            };
            split.handles(doc, at, id, body.0, &mut out);
        }
        FeatureKind::Transform(t) => transform(doc, at, t, &mut out),
        FeatureKind::Surface(SurfaceFeature::Thicken {
            bodies,
            thickness,
            symmetric,
        }) => {
            let before = doc.bodies_at(at);
            let first = bodies.first().and_then(|b| before.get(&b.0));
            if let Some(body) = first
                && let Some((_, f)) = body.faces.iter().next()
                && let Some(fid) = body.face_by_name(f.name)
                && let Some((p, n)) = face_middle(body, fid)
                && let Some(t) = length(doc, thickness)
            {
                push_sided(
                    &mut out,
                    FeatureHandle::new(
                        "thickness",
                        "Thickness",
                        HandleKind::Arrow,
                        Unit::Length,
                        p,
                        n,
                        t,
                    ),
                    *symmetric,
                );
            }
        }
        _ => {}
    }
    out.retain(FeatureHandle::is_finite);
    out
}

/// A length expression in mm (plain numbers are mm), as the regeneration
/// reads it.
fn length(doc: &Document, text: &str) -> Option<f64> {
    let env = cad_doc::expr::map_env(doc.parameter_values());
    let v = cad_doc::eval_expr(text, &env).ok()?;
    matches!(v.unit, Unit::Length | Unit::None).then_some(v.value)
}

/// An angle expression in radians (plain numbers are degrees).
fn angle(doc: &Document, text: &str) -> Option<f64> {
    let env = cad_doc::expr::map_env(doc.parameter_values());
    let v = cad_doc::eval_expr(text, &env).ok()?;
    match v.unit {
        Unit::Angle => Some(v.value),
        Unit::None => Some(v.value.to_radians()),
        Unit::Length => None,
    }
}

/// A count expression.
fn count(doc: &Document, text: &str) -> Option<usize> {
    let env = cad_doc::expr::map_env(doc.parameter_values());
    let v = cad_doc::eval_expr(text, &env).ok()?;
    (v.unit == Unit::None && v.value.is_finite() && v.value >= 1.0)
        .then(|| v.value.round() as usize)
}

/// A handle, or (symmetric: half the value each way) the same handle on
/// both sides.
fn push_sided(out: &mut Vec<FeatureHandle>, h: FeatureHandle, symmetric: bool) {
    if symmetric {
        let back = FeatureHandle {
            axis: -h.axis,
            ..h.clone()
        }
        .scaled(h.scale * 0.5);
        out.push(h.clone().scaled(h.scale * 0.5));
        out.push(back);
    } else {
        out.push(h);
    }
}

/// The centroid of a profile (its holes taken out), in its plane.
fn profile_centroid(p: &cad_sketch::Profile) -> Option<(Vec2, f64)> {
    let tess = cad_geom::TessTol::default();
    let mut area = 0.0;
    let mut moment = Vec2::ZERO;
    for (i, l) in p.loops().enumerate() {
        let mut poly: Vec<Vec2> = Vec::new();
        for s in l {
            let pts = s.polyline(&tess);
            let skip = usize::from(!poly.is_empty());
            poly.extend(pts.into_iter().skip(skip));
        }
        if poly.len() < 3 {
            continue;
        }
        let (mut a, mut m) = (0.0, Vec2::ZERO);
        for k in 0..poly.len() {
            let (p0, p1) = (poly[k], poly[(k + 1) % poly.len()]);
            let c = p0.perp_dot(p1);
            a += c;
            m += (p0 + p1) * c;
        }
        // |area| and its moment: the outer loop counts, holes come off.
        let sign = if a < 0.0 { -1.0 } else { 1.0 };
        let (a, m) = (a * 0.5 * sign, m / 6.0 * sign);
        if i == 0 {
            area += a;
            moment += m;
        } else {
            area -= a;
            moment -= m;
        }
    }
    (area > 1e-12).then(|| (moment / area, area))
}

/// The area-weighted centroid of profiles.
fn centroid_of<'a>(profiles: impl IntoIterator<Item = &'a cad_sketch::Profile>) -> Option<Vec2> {
    let (mut sum, mut total) = (Vec2::ZERO, 0.0);
    for p in profiles {
        if let Some((c, a)) = profile_centroid(p) {
            sum += c * a;
            total += a;
        }
    }
    (total > 1e-12).then(|| sum / total)
}

/// The profiles a feature takes from a solved sketch (all when none are
/// picked), as the regeneration selects them.
fn picked<'a>(
    solved: &'a cad_doc::SolvedSketch,
    selectors: &[ProfileSelector],
) -> Vec<&'a cad_sketch::Profile> {
    if selectors.is_empty() {
        return solved.profiles.iter().collect();
    }
    let mut out: Vec<&cad_sketch::Profile> = Vec::new();
    for s in selectors {
        if let Some(p) = solved.profiles.iter().rev().find(|p| p.contains(s.point))
            && !out.iter().any(|q| std::ptr::eq(*q, p))
        {
            out.push(p);
        }
    }
    out
}

/// Extrude (and Press Pull of a profile): an arrow at the middle of the
/// profiles (or of the first face) along the extrusion, at its far end;
/// symmetric, one each way.
fn extrude(doc: &Document, at: usize, e: &ExtrudeFeature, out: &mut Vec<FeatureHandle>) {
    let Some(d) = length(doc, &e.distance) else {
        return;
    };
    let source: Option<(Point3, Vec3)> = match e.sketch() {
        Some(sk) => doc.solved_sketch(sk).and_then(|solved| {
            let c = centroid_of(picked(solved, &e.profiles))?;
            Some((solved.frame.uv_to_world(c), solved.frame.z))
        }),
        None => e.faces.first().and_then(|face| {
            let before = doc.bodies_at(at);
            let body = before.get(&face.body.0)?;
            let fid = body.face_by_name(face.name)?;
            let (profile, frame) = cad_model::face_profile(body, fid, 0).ok()?;
            let c = centroid_of([&profile])?;
            Some((frame.uv_to_world(c), frame.z))
        }),
    };
    let Some((p, n)) = source else {
        return;
    };
    let (axis, symmetric) = match e.direction {
        Direction::Normal => (n, false),
        Direction::Reverse => (-n, false),
        Direction::Symmetric => (n, true),
    };
    push_sided(
        out,
        FeatureHandle::new(
            "distance",
            "Distance",
            HandleKind::Arrow,
            Unit::Length,
            p,
            axis,
            d,
        ),
        symmetric,
    );
}

/// Revolve: an arc about the axis that the middle of the profiles follows.
fn revolve(doc: &Document, r: &RevolveFeature, out: &mut Vec<FeatureHandle>) {
    let (Some(solved), Some(a)) = (doc.solved_sketch(r.sketch), angle(doc, &r.angle)) else {
        return;
    };
    let profiles = picked(solved, &r.profiles);
    let (Some(c), Some(first)) = (centroid_of(profiles.iter().copied()), profiles.first()) else {
        return;
    };
    let Some(mut u) = r.axis_dir.try_normalize() else {
        return;
    };
    // As `cad_model::revolve` orients it: the profile on the positive
    // radial side, the sweep right-handed about the axis.
    let mut er = Vec2::new(u.y, -u.x);
    if (first.interior_point - r.axis_origin).dot(er) < 0.0 {
        u = -u;
        er = -er;
    }
    let frame = &solved.frame;
    let rho = (c - r.axis_origin).dot(er);
    let h = (c - r.axis_origin).dot(u);
    let axis = frame.uv_vec_to_world(u).normalize();
    let reference = frame.uv_vec_to_world(er).normalize();
    let centre = frame.uv_to_world(r.axis_origin) + axis * h;
    out.push(
        FeatureHandle::arc(
            "angle",
            "Angle",
            centre,
            axis,
            reference,
            rho.max(0.0),
            a.abs(),
        )
        .within(0.0, TAU),
    );
}

/// An edge between two faces: its middle, the faces' outward normals
/// there, its tangent as the first face's loop runs it, and whether it is
/// convex (the material wedge under it narrower than a half turn).
struct Corner {
    at: Point3,
    n1: Vec3,
    n2: Vec3,
    tangent: Vec3,
    convex: bool,
}

impl Corner {
    fn of(body: &cad_brep::Body, e: cad_brep::EdgeId) -> Option<Corner> {
        let edge = body.edges.get(e)?;
        let &c0 = edge.coedges.first()?;
        let faces = body.edge_faces(e);
        if faces.len() != 2 || edge.degenerate {
            return None;
        }
        let f1 = body.coedge_face(c0);
        let f2 = if faces[0] == f1 { faces[1] } else { faces[0] };
        let t = edge.interval.mid();
        let at = edge.curve.eval(t);
        let normal = |f: cad_brep::FaceId| {
            let (u, v) = body.faces[f].surface.closest_point(at);
            body.face_normal_at(f, Vec2::new(u, v))
        };
        let (n1, n2) = (normal(f1), normal(f2));
        let sense = if body.coedges[c0].forward { 1.0 } else { -1.0 };
        let tangent = edge.curve.tangent(t).normalize_or_zero() * sense;
        // Loops run counter-clockwise about their face's outward normal:
        // at a convex edge n1 × n2 runs along the first face's loop.
        let convex = n1.cross(n2).dot(tangent) > 0.0;
        Some(Corner {
            at,
            n1,
            n2,
            tangent,
            convex,
        })
    }

    /// The direction along face `n` away from the edge, square to it.
    fn along(&self, n: Vec3, other: Vec3) -> Vec3 {
        let e = self.tangent.cross(n).normalize_or_zero();
        let s = if self.convex { -1.0 } else { 1.0 };
        if e.dot(other) * s > 0.0 { e } else { -e }
    }
}

/// Fillet: a knob on the middle of the round over the first edge, pulled
/// across the edge (into the material at a convex edge). Chamfer: an arrow
/// at the middle of the cut for equal distances, else one along each face
/// for its distance.
fn blend(doc: &Document, at: usize, id: FeatureId, b: &BlendFeature, out: &mut Vec<FeatureHandle>) {
    let metric = |key: &str| {
        doc.result(id)
            .and_then(|r| r.metrics.iter().find(|(k, _)| k == key).map(|(_, v)| *v))
    };
    let applied = metric("blend_applied_size");
    let limit = metric("blend_limit");
    let deformed = metric("blend_deformed") == Some(1.0);
    let before = doc.bodies_at(at);
    let Some(body) = before.get(&b.body.0) else {
        return;
    };
    let Some(c) = b
        .edges
        .first()
        .and_then(|n| body.edge_by_name(*n))
        .and_then(|e| Corner::of(body, e))
    else {
        return;
    };
    match &b.kind {
        BlendKind::Fillet {
            radius,
            length2,
            chord,
            radii,
            ..
        } => {
            // A variable radius does not use the radius field.
            if !radii.is_empty() {
                return;
            }
            let Some(r) = length(doc, radius) else {
                return;
            };
            let used = applied.unwrap_or(r);
            if let Some(second) = length2 {
                let Some(second) = length(doc, second) else {
                    return;
                };
                let e1 = c.along(c.n1, c.n2);
                let e2 = c.along(c.n2, c.n1);
                let (a, b2) = if b.flip { (e2, e1) } else { (e1, e2) };
                for (key, label, axis, value) in [
                    ("radius", "Length 1", a, r),
                    ("length2", "Length 2", b2, second),
                ] {
                    let mut h = FeatureHandle::new(
                        key,
                        label,
                        HandleKind::Arrow,
                        Unit::Length,
                        c.at,
                        axis,
                        value * used / r,
                    )
                    .at_least(0.0);
                    if b.auto_limit {
                        h.max = limit.map(|l| l * value / r);
                    }
                    out.push(h);
                }
                return;
            }
            let cos = c.n1.dot(c.n2).clamp(-0.999, 0.999);
            let bisector = (c.n1 + c.n2).normalize_or_zero();
            // The round's middle lies (√(2 / (1 + cos)) − 1) · r from the
            // edge along the bisector: into the material at a convex edge,
            // out of it at a concave one.
            let k = (2.0 / (1.0 + cos)).sqrt() - 1.0;
            let axis = if c.convex { -bisector } else { bisector };
            // A chord length: r = c / (2 sin(φ/2)), φ between the normals.
            let per = if *chord {
                k / (2.0 * ((1.0 - cos) / 2.0).sqrt())
            } else {
                k
            };
            let mut handle = FeatureHandle::new(
                "radius",
                if *chord {
                    "Chord Length"
                } else if b.deform_beyond_limit {
                    "Blend Size"
                } else {
                    "Radius"
                },
                HandleKind::Knob,
                Unit::Length,
                c.at,
                axis,
                if deformed { r } else { used },
            )
            .scaled(per.max(0.25))
            .at_least(0.0);
            if deformed {
                // Keep the grip on the actual conic while the drag still
                // drives the requested size with a stable length scale.
                let w = ((1.0 + cos) / 2.0).sqrt();
                let weight_scale = metric("blend_weight_scale").unwrap_or(1.0);
                let offset = per * used * (1.0 + w) / (1.0 + w * weight_scale);
                handle.origin += axis * (offset - r * handle.scale);
            } else if b.auto_limit && !b.deform_beyond_limit {
                handle.max = limit;
            }
            out.push(handle);
        }
        BlendKind::Chamfer {
            distance,
            distance2,
            angle: chamfer_angle,
        } => {
            let Some(d1) = length(doc, distance) else {
                return;
            };
            let ratio = applied.map_or(1.0, |v| v / d1);
            let (e1, e2) = (c.along(c.n1, c.n2), c.along(c.n2, c.n1));
            // The first distance goes on the face of the edge's first
            // coedge, the second on the other (Flip swaps them).
            let (a, b2) = if b.flip { (e2, e1) } else { (e1, e2) };
            let arrow = |key, label, dir: Vec3, v: f64| {
                let mut h = FeatureHandle::new(
                    key,
                    label,
                    HandleKind::Arrow,
                    Unit::Length,
                    c.at,
                    dir,
                    v * ratio,
                )
                .at_least(0.0);
                if b.auto_limit {
                    h.max = limit.map(|l| l * v / d1);
                }
                h
            };
            match (distance2, chamfer_angle) {
                (None, None) => {
                    // Equal distances: the middle of the cut.
                    let m = (e1 + e2) * 0.5;
                    let len = m.length();
                    if len > 1e-9 {
                        out.push(arrow("distance", "Distance", m / len, d1).scaled(len));
                    }
                }
                (Some(d2), None) => {
                    out.push(arrow("distance", "Distance", a, d1));
                    if let Some(d2) = length(doc, d2) {
                        out.push(arrow("distance2", "Distance 2", b2, d2));
                    }
                }
                (_, Some(_)) => out.push(arrow("distance", "Distance", a, d1)),
            }
        }
    }
}

/// A point in the middle of a face, on it, and its outward normal there:
/// the mean of its outer loop in parameter space.
fn face_middle(body: &cad_brep::Body, f: cad_brep::FaceId) -> Option<(Point3, Vec3)> {
    let face = body.faces.get(f)?;
    let l = face
        .loops
        .iter()
        .copied()
        .find(|l| body.loops[*l].outer)
        .or_else(|| face.loops.first().copied())?;
    let mut sum = Vec2::ZERO;
    let mut n = 0.0;
    for &c in &body.loops[l].coedges {
        let ce = &body.coedges[c];
        let e = &body.edges[ce.edge];
        for k in 0..4 {
            sum += ce.pcurve.eval(e.interval.lerp(k as f64 / 4.0));
            n += 1.0;
        }
    }
    if n == 0.0 {
        return None;
    }
    let uv = sum / n;
    let p = face.surface.eval(uv.x, uv.y);
    let normal = body.face_normal_at(f, uv).normalize_or_zero();
    (normal != Vec3::ZERO).then_some((p, normal))
}

/// The plane of a construction input (an origin or construction plane, a
/// planar face of the bodies before the feature): its frame, facing out of
/// a face's body.
fn plane_input(doc: &Document, at: usize, g: &GeomRef) -> Option<Frame> {
    let face_frame = |body: BodyId, name: cad_brep::TopoName| -> Option<Frame> {
        let before = doc.bodies_at(at);
        let b = before.get(&body)?;
        let fid = b.face_by_name(name)?;
        let face = &b.faces[fid];
        let Surface::Plane(p) = &face.surface else {
            return None;
        };
        let (pt, _) = face_middle(b, fid)?;
        let n = if face.same_sense {
            p.frame.z
        } else {
            -p.frame.z
        };
        Some(Frame::from_normal_x(pt, n, p.frame.x))
    };
    match g {
        GeomRef::Plane(PlaneRef::Face { body, name, .. }) | GeomRef::Face { body, name } => {
            face_frame(body.0, *name)
        }
        GeomRef::Plane(p) => doc.plane_frame(p),
        GeomRef::Construction(id) => doc.plane_of(*id),
        _ => None,
    }
}

/// Offset Face (and Press Pull of a face), Shell and Draft.
fn face_edit(doc: &Document, at: usize, fe: &FaceEditFeature, out: &mut Vec<FeatureHandle>) {
    let before = doc.bodies_at(at);
    let Some(body) = before.get(&fe.body.0) else {
        return;
    };
    let first = fe
        .faces
        .first()
        .and_then(|n| body.face_by_name(*n))
        .and_then(|f| face_middle(body, f));
    match &fe.kind {
        FaceEditKind::Offset { distance } => {
            if let (Some((p, n)), Some(d)) = (first, length(doc, distance)) {
                out.push(FeatureHandle::new(
                    "distance",
                    "Distance",
                    HandleKind::Arrow,
                    Unit::Length,
                    p,
                    n,
                    d,
                ));
            }
        }
        FaceEditKind::Shell { thickness, outside } => {
            // A closed shell has no open face: the top of the body.
            let face = first.or_else(|| {
                body.faces
                    .iter()
                    .filter_map(|(f, _)| face_middle(body, f))
                    .max_by(|a, b| a.0.z.total_cmp(&b.0.z))
            });
            if let (Some((p, n)), Some(t)) = (face, length(doc, thickness)) {
                let axis = if *outside { n } else { -n };
                out.push(
                    FeatureHandle::new(
                        "thickness",
                        "Thickness",
                        HandleKind::Arrow,
                        Unit::Length,
                        p,
                        axis,
                        t,
                    )
                    .at_least(0.0),
                );
            }
        }
        FaceEditKind::Draft {
            angle: a,
            neutral,
            flip,
        } => {
            let (Some((p, n)), Some(a), Some(frame)) =
                (first, angle(doc, a), plane_input(doc, at, neutral))
            else {
                return;
            };
            let pull = if *flip { -frame.z } else { frame.z };
            // The face turns about the line square to its normal and the
            // pull direction: a positive angle leans it in, away from its
            // normal, going up the pull (`cad_model::draft`).
            let Some(hinge) = n.cross(pull).try_normalize() else {
                return;
            };
            let max = 80f64.to_radians();
            out.push(
                FeatureHandle::arc("angle", "Angle", p, hinge, pull, 0.0, a).within(-max, max),
            );
        }
        _ => {}
    }
}

/// The inputs of a Split Body or Split Face: its splitting tool (a plane,
/// a planar face or a line) and the offset and angle expressions.
struct Split<'a> {
    tool: &'a GeomRef,
    offset: Option<&'a str>,
    angle: Option<&'a str>,
}

impl Split<'_> {
    /// An arrow along the cutting plane's normal at the middle of the cut
    /// for the Offset; with a line tool an arc about the line for the
    /// Angle, its knob in the cutting plane on the side of the cut. The
    /// plane is the one the regeneration cuts with (`cad_doc`'s
    /// `split_frame`): a plane input moved along its normal, or the plane
    /// through a line at the angle from the line's reference plane (Plane
    /// at Angle) and then moved.
    fn handles(
        &self,
        doc: &Document,
        at: usize,
        id: FeatureId,
        body: BodyId,
        out: &mut Vec<FeatureHandle>,
    ) {
        let d = self.offset.map_or(Some(0.0), |t| length(doc, t));
        let a = self.angle.map_or(Some(0.0), |t| angle(doc, t));
        let (Some(d), Some(a)) = (d, a) else {
            return;
        };
        let (frame, line) = match plane_input(doc, at, self.tool) {
            Some(frame) => (frame, None),
            None => {
                let Some(line) = line_input(doc, at, self.tool) else {
                    return;
                };
                let Ok(frame) = cad_model::construct::plane_at_angle(&line, a) else {
                    return;
                };
                (frame, Some(line))
            }
        };
        let n = frame.z;
        let middle = cut_middle(doc, at, id, body, &Plane::new(frame.origin + n * d, n));
        out.push(FeatureHandle::new(
            "offset",
            "Offset",
            HandleKind::Arrow,
            Unit::Length,
            middle - n * d,
            n,
            d,
        ));
        let Some(line) = &line else {
            return;
        };
        let (Some((o, dir, _)), Ok(zero)) =
            (line.line(), cad_model::construct::plane_at_angle(line, 0.0))
        else {
            return;
        };
        // The cutting plane at the angle runs along `frame.y` from the
        // line: the knob goes on the half of it towards the cut.
        let centre = o + dir * dir.dot(middle - o);
        let side = if (middle - centre).dot(frame.y) < 0.0 {
            -1.0
        } else {
            1.0
        };
        out.push(FeatureHandle::arc(
            "angle",
            "Angle",
            centre,
            dir,
            zero.y * side,
            0.0,
            a,
        ));
    }
}

/// A line input as the regeneration reads it (an origin or construction
/// axis, a straight edge of the bodies before the feature, a sketch line),
/// with the normal of its 0° reference plane where it has one (an edge's
/// planar face, a sketch line's sketch).
fn line_input(doc: &Document, at: usize, g: &GeomRef) -> Option<Geom> {
    let geom = match g {
        GeomRef::Axis(i) => {
            let (dir, reference) = match i {
                0 => (Vec3::X, Vec3::Z),
                1 => (Vec3::Y, Vec3::Z),
                _ => (Vec3::Z, Vec3::Y),
            };
            Geom::Line {
                origin: Point3::ZERO,
                dir,
                reference: Some(reference),
            }
        }
        GeomRef::Construction(f) => {
            let [a, b] = doc.axis_of(*f)?;
            Geom::Line {
                origin: a,
                dir: (b - a).try_normalize()?,
                reference: None,
            }
        }
        GeomRef::Edge { body, name } => {
            let before = doc.bodies_at(at);
            let b = before.get(&body.0)?;
            let e = b.edge_by_name(*name)?;
            let reference = b.edge_faces(e).into_iter().find_map(|f| {
                let face = &b.faces[f];
                match &face.surface {
                    Surface::Plane(p) if face.same_sense => Some(p.frame.z),
                    Surface::Plane(p) => Some(-p.frame.z),
                    _ => None,
                }
            });
            let edge = &b.edges[e];
            Geom::Curve {
                curve: edge.curve.clone(),
                interval: edge.interval,
                reference,
            }
        }
        GeomRef::Sketch { sketch, entity } => {
            let solved = doc.solved_sketch(*sketch)?;
            let c = solved.sketch.curve(*entity)?;
            Geom::Curve {
                curve: cad_model::builder::curve_to_3d(&c.curve, &solved.frame, 0.0),
                interval: c.interval,
                reference: Some(solved.frame.z),
            }
        }
        _ => return None,
    };
    geom.line().is_some().then_some(geom)
}

/// Where a split cuts along plane `cut`: the middle of the edges of its
/// result lying in the plane (the outline of the cut faces of Split Body,
/// the lines Split Face draws), else of where the plane crosses the box of
/// the body before it, else the middle of that box brought onto the plane.
fn cut_middle(doc: &Document, at: usize, id: FeatureId, body: BodyId, cut: &Plane) -> Point3 {
    let (mut sum, mut total) = (Vec3::ZERO, 0.0);
    if let Some(r) = doc.result(id) {
        for (_, b) in r.modified.iter().chain(&r.created) {
            let tol = 1e-5 * (1.0 + b.bbox().diagonal());
            for (_, e) in b.edges.iter() {
                if e.degenerate {
                    continue;
                }
                let pts: Vec<Point3> = (0..=8)
                    .map(|k| e.curve.eval(e.interval.lerp(k as f64 / 8.0)))
                    .collect();
                if pts.iter().any(|p| cut.signed_distance(*p).abs() > tol) {
                    continue;
                }
                for w in pts.windows(2) {
                    let len = w[0].distance(w[1]);
                    sum += (w[0] + w[1]) * 0.5 * len;
                    total += len;
                }
            }
        }
    }
    if total > 1e-12 {
        return sum / total;
    }
    let before = doc.bodies_at(at);
    let Some(bb) = before
        .get(&body)
        .map(|b| b.bbox())
        .filter(|bb| !bb.is_empty())
    else {
        return cut.origin;
    };
    // The box's twelve edges: the bottom, the top and the four uprights.
    let c = bb.corners();
    let (mut sum, mut n) = (Vec3::ZERO, 0.0);
    for k in 0..4 {
        for (i, j) in [(k, (k + 1) % 4), (k + 4, (k + 1) % 4 + 4), (k, k + 4)] {
            let (p, q) = (c[i], c[j]);
            let (dp, dq) = (cut.signed_distance(p), cut.signed_distance(q));
            if dp * dq <= 0.0 && (dp - dq).abs() > 1e-12 {
                sum += p + (q - p) * (dp / (dp - dq));
                n += 1.0;
            }
        }
    }
    if n > 0.0 {
        sum / n
    } else {
        cut.project(bb.center())
    }
}

/// Hole: the depth along the hole's axis from its first position, and a
/// knob on its rim for the diameter.
fn hole(doc: &Document, at: usize, h: &HoleFeature, out: &mut Vec<FeatureHandle>) {
    let placed: Option<(Point3, Frame)> = match &h.placement {
        HolePlacement::Points { face, points } => plane_input(doc, at, face).and_then(|f| {
            let p = *points.first()?;
            Some((p - f.z * f.z.dot(p - f.origin), f))
        }),
        HolePlacement::Sketch { sketch, points } => doc.solved_sketch(*sketch).and_then(|s| {
            let ids = if points.is_empty() {
                cad_doc::sketch_hole_points(&s.sketch)
            } else {
                points.clone()
            };
            let p = s.sketch.point(*ids.first()?).ok()?;
            Some((s.frame.uv_to_world(p), s.frame))
        }),
    };
    let Some((p, frame)) = placed else {
        return;
    };
    let down = if h.flip { frame.z } else { -frame.z };
    if h.tap.is_none()
        && let Some(d) = length(doc, &h.diameter)
    {
        out.push(
            FeatureHandle::new(
                "diameter",
                "Diameter",
                HandleKind::Knob,
                Unit::Length,
                p,
                frame.x,
                d,
            )
            .scaled(0.5)
            .at_least(0.0),
        );
    }
    if let Some(depth) = h.depth.as_deref().and_then(|t| length(doc, t)) {
        out.push(
            FeatureHandle::new(
                "depth",
                "Depth",
                HandleKind::Arrow,
                Unit::Length,
                p,
                down,
                depth,
            )
            .at_least(0.0),
        );
    }
}

/// The middle of the bounding box of bodies before the feature.
fn bodies_middle(doc: &Document, at: usize, bodies: &[cad_doc::BodyRef]) -> Option<Point3> {
    let before = doc.bodies_at(at);
    let mut bb = Aabb3::EMPTY;
    for b in bodies {
        if let Some(body) = before.get(&b.0) {
            bb.add_box(&body.bbox());
        }
    }
    (!bb.is_empty()).then(|| bb.center())
}

/// A unit vector square to `axis`, towards `hint` when it is not along it.
fn square_to(axis: Vec3, hint: Vec3) -> Vec3 {
    let off = hint - axis * hint.dot(axis);
    off.try_normalize().unwrap_or_else(|| {
        let other = if axis.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
        (other - axis * other.dot(axis)).normalize()
    })
}

/// Move/Copy: a triad at the middle of the bodies, where the move takes it,
/// and an arc about the rotation axis through its point. Rectangular
/// pattern: an arrow at the last copy. Circular pattern: an arc about the
/// axis at the middle of the bodies.
fn transform(doc: &Document, at: usize, t: &TransformFeature, out: &mut Vec<FeatureHandle>) {
    match t {
        TransformFeature::Move {
            bodies,
            translation,
            axis_origin,
            axis,
            angle: a,
            ..
        } => {
            let Some(c0) = bodies_middle(doc, at, bodies) else {
                return;
            };
            let a = angle(doc, a).unwrap_or(0.0);
            let ax = axis.try_normalize().unwrap_or(Vec3::Z);
            let turn = Transform::rotation_about(*axis_origin, ax, a);
            let at_now = turn.point(c0) + *translation;
            let labels = ["X Distance", "Y Distance", "Z Distance"];
            for (i, (e, label)) in [Vec3::X, Vec3::Y, Vec3::Z]
                .into_iter()
                .zip(labels)
                .enumerate()
            {
                let mut h = FeatureHandle::new(
                    "translation",
                    label,
                    HandleKind::Triad,
                    Unit::Length,
                    at_now - e * translation[i],
                    e,
                    translation[i],
                );
                h.component = Some(i);
                out.push(h);
            }
            let pivot = *axis_origin + *translation;
            // The angle zero half way between the two triad arrows square
            // to the axis (between X and Y for a turn about Z), clear of
            // both.
            let u = square_to(ax, if ax.x.abs() < 0.9 { Vec3::X } else { Vec3::Y });
            let reference = square_to(ax, u + ax.cross(u));
            out.push(FeatureHandle::arc(
                "angle", "Angle", pivot, ax, reference, 0.0, a,
            ));
        }
        TransformFeature::PatternLinear {
            bodies,
            direction,
            spacing,
            count: n,
            ..
        } => {
            let (Some(c0), Some(d), Some(s)) = (
                bodies_middle(doc, at, bodies),
                direction.try_normalize(),
                length(doc, spacing),
            ) else {
                return;
            };
            let n = count(doc, n).unwrap_or(2);
            let steps = n.saturating_sub(1).max(1) as f64;
            out.push(
                FeatureHandle::new(
                    "spacing",
                    "Spacing",
                    HandleKind::Arrow,
                    Unit::Length,
                    c0,
                    d,
                    s,
                )
                .scaled(steps),
            );
        }
        TransformFeature::PatternCircular {
            bodies,
            axis_origin,
            axis,
            total_angle,
            ..
        } => {
            let (Some(c0), Some(ax), Some(a)) = (
                bodies_middle(doc, at, bodies),
                axis.try_normalize(),
                angle(doc, total_angle),
            ) else {
                return;
            };
            let foot = *axis_origin + ax * (c0 - *axis_origin).dot(ax);
            let r = c0.distance(foot);
            let reference = square_to(ax, c0 - foot);
            out.push(
                FeatureHandle::arc(
                    "total_angle",
                    "Total angle",
                    foot,
                    ax,
                    reference,
                    if r > 1e-6 { r } else { 0.0 },
                    a,
                )
                .within(0.0, TAU),
            );
        }
        _ => {}
    }
}

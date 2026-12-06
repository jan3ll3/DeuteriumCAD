//! CONSTRUCT: construction planes, axes and points by every method of
//! the Construction Geometry dialog. Each command adds a timeline
//! feature; inputs come from parameters or, when left out, from the
//! selection (faces, edges, then construction features, in that order).
//!
//! An input ('geometry' parameter) is one of: "origin"; an origin axis "X",
//! "Y", "Z"; an origin plane "XY", "YZ", "ZX"; a construction feature id;
//! "body/name" (a face, edge or vertex); [x, y, z] (a fixed point); or an
//! object {face | edge | vertex: "body/name"}, {sketch, entity},
//! {point: [x, y, z]}, {feature: id}, {plane: ...}.

use super::*;
use cad_doc::{AxisFeature, GeomRef, PointFeature};
use std::collections::HashMap;

/// What an input may be, for taking it from the selection.
#[derive(Clone, Copy, PartialEq)]
enum Want {
    Plane,
    Line,
    Point,
    Face,
    Path,
}

impl Want {
    fn noun(self) -> &'static str {
        match self {
            Want::Plane => "a plane or planar face",
            Want::Line => "a straight edge, sketch line or axis",
            Want::Point => "a point or vertex",
            Want::Face => "a face",
            Want::Path => "an edge, sketch curve or axis",
        }
    }
}

/// Parses one geometric input.
pub(super) fn geom_of(s: &Session, v: &Value) -> ApiResult<GeomRef> {
    match v {
        Value::Number(n) => Ok(GeomRef::Construction(FeatureId(
            n.as_u64().unwrap_or(0) as u32
        ))),
        Value::Array(a) if a.len() == 3 => {
            let c: Vec<f64> = a.iter().filter_map(Value::as_f64).collect();
            if c.len() != 3 {
                return Err(ApiError::InvalidParam("a point is [x, y, z]".into()));
            }
            Ok(GeomRef::At(Point3::new(c[0], c[1], c[2])))
        }
        Value::String(t) => {
            let u = t.trim().to_ascii_uppercase();
            match u.as_str() {
                "ORIGIN" | "O" => return Ok(GeomRef::Origin),
                "X" | "X AXIS" => return Ok(GeomRef::Axis(0)),
                "Y" | "Y AXIS" => return Ok(GeomRef::Axis(1)),
                "Z" | "Z AXIS" => return Ok(GeomRef::Axis(2)),
                _ => {}
            }
            if let Ok(n) = u.parse::<u32>() {
                return Ok(GeomRef::Construction(FeatureId(n)));
            }
            if let Some((b, n)) = t.split_once('/') {
                let body = parse_body_id(&Value::String(b.trim().into()))?;
                let name = parse_name(&Value::String(n.trim().into()))?;
                return topo_ref(s, body, name, None);
            }
            Ok(GeomRef::Plane(plane_of(s, Some(v))?))
        }
        Value::Object(o) => {
            for kind in ["face", "edge", "vertex"] {
                if let Some(r) = o.get(kind) {
                    let (body, name) = sketch_project::parse_topo_ref(r)?;
                    return topo_ref(s, body, name, Some(kind));
                }
            }
            if let (Some(sk), Some(e)) = (o.get("sketch"), o.get("entity")) {
                return Ok(GeomRef::Sketch {
                    sketch: feature_id_of(sk, "sketch")?,
                    entity: EntityId(
                        e.as_u64()
                            .ok_or_else(|| ApiError::InvalidParam("'entity' is an id".into()))?
                            as u32,
                    ),
                });
            }
            if let Some(p) = o.get("point") {
                return geom_of(s, p);
            }
            if let Some(f) = o.get("feature") {
                return Ok(GeomRef::Construction(feature_id_of(f, "feature")?));
            }
            if let Some(p) = o.get("plane") {
                return Ok(GeomRef::Plane(plane_of(s, Some(p))?));
            }
            Err(ApiError::InvalidParam(
                "a geometry object needs face, edge, vertex, sketch+entity, point, feature or plane"
                    .into(),
            ))
        }
        _ => Err(ApiError::InvalidParam(
            "geometry is a name, an id, 'body/name', [x, y, z] or an object".into(),
        )),
    }
}

/// A face, edge or vertex of a body by name.
fn topo_ref(
    s: &Session,
    body: BodyId,
    name: cad_brep::TopoName,
    kind: Option<&str>,
) -> ApiResult<GeomRef> {
    let b = s.document.body(body).ok_or_else(|| {
        ApiError::State(format!("body {} does not exist", body_id_to_string(body)))
    })?;
    let r = BodyRef(body);
    let face = || {
        b.face_by_name(name)
            .map(|_| GeomRef::Face { body: r, name })
    };
    let edge = || {
        b.edge_by_name(name)
            .map(|_| GeomRef::Edge { body: r, name })
    };
    let vertex = || {
        b.vertex_by_name(name)
            .map(|_| GeomRef::Vertex { body: r, name })
    };
    let found = match kind {
        Some("face") => face(),
        Some("edge") => edge(),
        Some("vertex") => vertex(),
        _ => face().or_else(edge).or_else(vertex),
    };
    found.ok_or_else(|| {
        ApiError::State(format!(
            "{} has no {} {}",
            body_id_to_string(body),
            kind.unwrap_or("face, edge or vertex"),
            name_to_string(name)
        ))
    })
}

/// Inputs taken from the selection, in order.
struct Pool(Vec<GeomRef>);

impl Pool {
    fn of(s: &Session) -> Self {
        let mut v: Vec<GeomRef> = Vec::new();
        for f in &s.selection.faces {
            v.push(GeomRef::Face {
                body: BodyRef(f.body),
                name: f.name,
            });
        }
        for e in &s.selection.edges {
            v.push(GeomRef::Edge {
                body: BodyRef(e.body),
                name: e.name,
            });
        }
        for f in &s.selection.features {
            if let Some(feat) = s.document.feature(*f)
                && matches!(
                    feat.kind,
                    FeatureKind::Plane(_) | FeatureKind::Axis(_) | FeatureKind::Point(_)
                )
            {
                v.push(GeomRef::Construction(*f));
            }
        }
        Pool(v)
    }

    fn fits(s: &Session, r: &GeomRef, want: Want) -> bool {
        let construct = |f: &FeatureId| s.document.feature(*f).map(|f| &f.kind);
        match r {
            GeomRef::Face { .. } => matches!(want, Want::Plane | Want::Face),
            GeomRef::Edge { .. } => matches!(want, Want::Line | Want::Path),
            GeomRef::Construction(f) => match construct(f) {
                Some(FeatureKind::Plane(_)) => matches!(want, Want::Plane | Want::Face),
                Some(FeatureKind::Axis(_)) => matches!(want, Want::Line | Want::Path),
                Some(FeatureKind::Point(_)) => want == Want::Point,
                _ => false,
            },
            _ => false,
        }
    }

    fn take(&mut self, s: &Session, want: Want) -> Option<GeomRef> {
        let i = self.0.iter().position(|r| Self::fits(s, r, want))?;
        Some(self.0.remove(i))
    }
}

/// The input `key`, else the next fitting selected item.
fn input(s: &Session, args: &Value, pool: &mut Pool, key: &str, want: Want) -> ApiResult<GeomRef> {
    match get(args, key) {
        Some(v) => geom_of(s, v),
        None => pool.take(s, want).ok_or_else(|| {
            ApiError::InvalidParam(format!("'{key}': select or pass {}", want.noun()))
        }),
    }
}

fn input_opt(s: &Session, args: &Value, key: &str) -> ApiResult<Option<GeomRef>> {
    get(args, key).map(|v| geom_of(s, v)).transpose()
}

/// A list input (`points`, `planes`) of exactly `N`.
fn inputs<const N: usize>(
    s: &Session,
    args: &Value,
    pool: &mut Pool,
    key: &str,
    want: Want,
) -> ApiResult<[GeomRef; N]> {
    let v: Vec<GeomRef> = match get(args, key) {
        Some(Value::Array(a)) if a.len() == N && a.iter().all(|x| !x.is_number()) => {
            a.iter().map(|x| geom_of(s, x)).collect::<ApiResult<_>>()?
        }
        Some(Value::Array(a)) if a.len() == N => {
            a.iter().map(|x| geom_of(s, x)).collect::<ApiResult<_>>()?
        }
        Some(_) => {
            return Err(ApiError::InvalidParam(format!(
                "'{key}' is a list of {N} geometry references"
            )));
        }
        None => (0..N)
            .map(|_| {
                pool.take(s, want).ok_or_else(|| {
                    ApiError::InvalidParam(format!(
                        "'{key}': select or pass {N} of {}",
                        want.noun()
                    ))
                })
            })
            .collect::<ApiResult<_>>()?,
    };
    v.try_into()
        .map_err(|_| ApiError::InvalidParam(format!("'{key}' needs {N} items")))
}

/// A location on a face: `at`, else a point inside the face.
fn location(s: &Session, args: &Value, pool: &mut Pool, face: &GeomRef) -> ApiResult<GeomRef> {
    if let Some(v) = get(args, "at") {
        return geom_of(s, v);
    }
    if let Some(p) = pool.take(s, Want::Point) {
        return Ok(p);
    }
    let point = match face {
        GeomRef::Face { body, name } => s
            .document
            .body(body.0)
            .and_then(|b| b.face_by_name(*name).map(|f| face_point_normal(b, f).0)),
        GeomRef::Plane(PlaneRef::Face {
            hint: Some((p, _)), ..
        }) => Some(*p),
        _ => None,
    };
    Ok(GeomRef::At(point.unwrap_or(Point3::ZERO)))
}

/// Three expressions (`[x, y, z]`, default zeros).
fn triple(args: &Value, key: &str) -> ApiResult<[String; 3]> {
    match get(args, key) {
        None => Ok(["0".into(), "0".into(), "0".into()]),
        Some(Value::Array(a)) if a.len() == 3 => Ok([
            expr_of(&a[0], key)?,
            expr_of(&a[1], key)?,
            expr_of(&a[2], key)?,
        ]),
        Some(_) => Err(ApiError::InvalidParam(format!("'{key}' is [x, y, z]"))),
    }
}

/// `type`: proportional (default) or physical / absolute.
fn proportional(args: &Value) -> ApiResult<bool> {
    match str_opt(args, "type")? {
        None | Some("proportional") => Ok(true),
        Some("physical" | "absolute" | "distance") => Ok(false),
        Some(t) => Err(ApiError::InvalidParam(format!(
            "unknown type '{t}' (proportional | physical)"
        ))),
    }
}

fn direction_v(args: &Value) -> ApiResult<bool> {
    match str_opt(args, "plane_direction")? {
        None | Some("u" | "U") => Ok(false),
        Some("v" | "V") => Ok(true),
        Some(d) => Err(ApiError::InvalidParam(format!(
            "unknown direction '{d}' (u | v)"
        ))),
    }
}

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let mut pool = Pool::of(s);
    let pool = &mut pool;
    let kind = match name {
        "model.plane_offset" => FeatureKind::Plane(PlaneFeature::Offset {
            base: match get(args, "base") {
                Some(v) => plane_of(s, Some(v))?,
                None => match pool.take(s, Want::Plane) {
                    Some(GeomRef::Face { body, name }) => plane_of(
                        s,
                        Some(&json!(format!(
                            "{}/{}",
                            body_id_to_string(body.0),
                            name_to_string(name)
                        ))),
                    )?,
                    Some(GeomRef::Construction(f)) => PlaneRef::Plane(f),
                    _ => PlaneRef::XY,
                },
            },
            distance: expr_opt(args, "distance")?.unwrap_or_else(|| "0".into()),
            to: input_opt(s, args, "to")?,
        }),
        "model.plane_angled" => {
            if get(args, "axis_origin").is_some() || get(args, "axis_dir").is_some() {
                FeatureKind::Plane(PlaneFeature::Angled {
                    base: plane_of(s, get(args, "base"))?,
                    axis_origin: vec2_req(args, "axis_origin")?,
                    axis_dir: vec2_req(args, "axis_dir")?,
                    angle: angle_expr(args, "angle", "0")?,
                })
            } else {
                FeatureKind::Plane(PlaneFeature::AtAngle {
                    line: input(s, args, pool, "line", Want::Line)?,
                    angle: angle_expr(args, "angle", "0")?,
                })
            }
        }
        "model.plane_tangent" => FeatureKind::Plane(PlaneFeature::Tangent {
            face: input(s, args, pool, "face", Want::Face)?,
            angle: angle_expr(args, "angle", "0")?,
            reference: input_opt(s, args, "reference")?,
        }),
        "model.plane_midplane" => FeatureKind::Plane(PlaneFeature::Midplane {
            a: input(s, args, pool, "a", Want::Plane)?,
            b: input(s, args, pool, "b", Want::Plane)?,
        }),
        "model.plane_perpendicular" => {
            let face = input(s, args, pool, "face", Want::Plane)?;
            let at = location(s, args, pool, &face)?;
            FeatureKind::Plane(PlaneFeature::Perpendicular {
                face,
                at,
                along_v: direction_v(args)?,
                distance: expr_opt(args, "distance")?.unwrap_or_else(|| "0".into()),
            })
        }
        "model.plane_two_edges" => FeatureKind::Plane(PlaneFeature::TwoEdges {
            a: input(s, args, pool, "a", Want::Line)?,
            b: input(s, args, pool, "b", Want::Line)?,
        }),
        "model.plane_three_points" => FeatureKind::Plane(PlaneFeature::ThreePoints {
            points: inputs::<3>(s, args, pool, "points", Want::Point)?,
        }),
        "model.plane_along_path" => FeatureKind::Plane(PlaneFeature::AlongPath {
            path: input(s, args, pool, "path", Want::Path)?,
            distance: expr_opt(args, "distance")?.unwrap_or_else(|| "0".into()),
            proportional: proportional(args)?,
        }),
        "model.axis_cylinder" => FeatureKind::Axis(AxisFeature::ThroughFace {
            face: match get(args, "face") {
                Some(v) => geom_of(s, v)?,
                None => pool
                    .take(s, Want::Face)
                    .or_else(|| pool.take(s, Want::Path))
                    .ok_or_else(|| {
                        ApiError::InvalidParam(
                            "'face': select a cylinder, cone or torus face".into(),
                        )
                    })?,
            },
        }),
        "model.axis_perpendicular" => {
            let face = input(s, args, pool, "face", Want::Plane)?;
            let at = location(s, args, pool, &face)?;
            FeatureKind::Axis(AxisFeature::NormalToFace { face, at })
        }
        "model.axis_two_planes" => FeatureKind::Axis(AxisFeature::TwoPlanes {
            a: input(s, args, pool, "a", Want::Plane)?,
            b: input(s, args, pool, "b", Want::Plane)?,
        }),
        "model.axis_two_points" => FeatureKind::Axis(AxisFeature::TwoPoints {
            a: input(s, args, pool, "a", Want::Point)?,
            b: input(s, args, pool, "b", Want::Point)?,
        }),
        "model.axis_edge" => FeatureKind::Axis(AxisFeature::ThroughEdge {
            edge: input(s, args, pool, "edge", Want::Line)?,
        }),
        "model.point_vertex" => FeatureKind::Point(PointFeature::AtVertex {
            point: input(s, args, pool, "point", Want::Point)?,
        }),
        "model.point_two_edges" => FeatureKind::Point(PointFeature::TwoEdges {
            a: input(s, args, pool, "a", Want::Line)?,
            b: input(s, args, pool, "b", Want::Line)?,
        }),
        "model.point_three_planes" => FeatureKind::Point(PointFeature::ThreePlanes {
            planes: inputs::<3>(s, args, pool, "planes", Want::Plane)?,
        }),
        "model.point_center" => FeatureKind::Point(PointFeature::Center {
            entity: match get(args, "entity") {
                Some(v) => geom_of(s, v)?,
                None => pool
                    .take(s, Want::Path)
                    .or_else(|| pool.take(s, Want::Face))
                    .ok_or_else(|| {
                        ApiError::InvalidParam(
                            "'entity': select a circular edge or a sphere or torus face".into(),
                        )
                    })?,
            },
        }),
        "model.point_edge_plane" => FeatureKind::Point(PointFeature::EdgeAndPlane {
            edge: input(s, args, pool, "edge", Want::Line)?,
            plane: input(s, args, pool, "plane", Want::Plane)?,
        }),
        "model.ucs" => FeatureKind::Plane(PlaneFeature::Ucs {
            origin: match get(args, "origin") {
                Some(v) => geom_of(s, v)?,
                None => pool.take(s, Want::Point).unwrap_or(GeomRef::Origin),
            },
            z_axis: input_opt(s, args, "z_axis")?,
            x_axis: input_opt(s, args, "x_axis")?,
            angles: triple(args, "angles")?,
            offsets: triple(args, "offsets")?,
        }),
        "model.point_along_path" => FeatureKind::Point(PointFeature::AlongPath {
            path: input(s, args, pool, "path", Want::Path)?,
            distance: expr_opt(args, "distance")?.unwrap_or_else(|| "0".into()),
            proportional: proportional(args)?,
        }),
        other => return Err(ApiError::UnknownCommand(other.to_string())),
    };
    let id = s.document.add_feature(None, kind);
    finish_feature(s, id)
}

/// Input parameters a construction feature can change.
const REF_KEYS: &[&str] = &[
    "to",
    "line",
    "face",
    "reference",
    "a",
    "b",
    "at",
    "path",
    "edge",
    "point",
    "entity",
    "plane",
    "points",
    "planes",
    "origin",
    "z_axis",
    "x_axis",
];

/// Is `key` an input of a construction feature in `feature.edit` changes (a
/// geometry reference or a plane, never a number to convert)?
pub(super) fn is_input_key(key: &str) -> bool {
    key == "base" || REF_KEYS.contains(&key)
}

/// Inputs in `feature.edit` changes, parsed up front (`None`: cleared).
pub(super) struct RefChanges(HashMap<&'static str, Option<Vec<GeomRef>>>);

/// Parses the input changes of a construction feature.
pub(super) fn ref_changes(s: &Session, changes: &Value) -> ApiResult<RefChanges> {
    let mut map = HashMap::new();
    for &key in REF_KEYS {
        let Some(v) = get(changes, key) else {
            continue;
        };
        let parsed = match v {
            Value::Null => None,
            Value::Array(a) if key == "points" || key == "planes" => Some(
                a.iter()
                    .map(|x| geom_of(s, x))
                    .collect::<ApiResult<Vec<_>>>()?,
            ),
            v => Some(vec![geom_of(s, v)?]),
        };
        map.insert(key, parsed);
    }
    Ok(RefChanges(map))
}

/// Applies `feature.edit` changes to a construction feature: its
/// expressions, switches and any input by its parameter name.
pub(super) fn edit(refs: &RefChanges, kind: &mut FeatureKind, changes: &Value) -> ApiResult<()> {
    let set_expr = |slot: &mut String, key: &str| -> ApiResult<()> {
        if let Some(e) = expr_opt(changes, key)? {
            *slot = e;
        }
        Ok(())
    };
    let set_angle = |slot: &mut String| -> ApiResult<()> {
        if get(changes, "angle").is_some() {
            *slot = angle_expr(changes, "angle", "0")?;
        }
        Ok(())
    };
    let set_ref = |slot: &mut GeomRef, key: &str| -> ApiResult<()> {
        match refs.0.get(key) {
            Some(Some(v)) => *slot = v[0].clone(),
            Some(None) => return Err(ApiError::InvalidParam(format!("'{key}' cannot be cleared"))),
            None => {}
        }
        Ok(())
    };
    let set_opt = |slot: &mut Option<GeomRef>, key: &str| {
        if let Some(v) = refs.0.get(key) {
            *slot = v.as_ref().map(|v| v[0].clone());
        }
    };
    let set_list = |slots: &mut [GeomRef; 3], key: &str| -> ApiResult<()> {
        if let Some(v) = refs.0.get(key) {
            match v {
                Some(v) if v.len() == 3 => slots.clone_from_slice(v),
                _ => return Err(ApiError::InvalidParam(format!("'{key}' needs 3 items"))),
            }
        }
        Ok(())
    };
    let set_prop = |slot: &mut bool| -> ApiResult<()> {
        if get(changes, "type").is_some() {
            *slot = proportional(changes)?;
        }
        Ok(())
    };
    match kind {
        FeatureKind::Plane(p) => match p {
            PlaneFeature::Offset { distance, to, .. } => {
                set_expr(distance, "distance")?;
                set_opt(to, "to");
            }
            PlaneFeature::Angled { .. } => {}
            PlaneFeature::AtAngle { line, angle } => {
                set_ref(line, "line")?;
                set_angle(angle)?;
            }
            PlaneFeature::Tangent {
                face,
                angle,
                reference,
            } => {
                set_ref(face, "face")?;
                set_angle(angle)?;
                set_opt(reference, "reference");
            }
            PlaneFeature::Midplane { a, b } | PlaneFeature::TwoEdges { a, b } => {
                set_ref(a, "a")?;
                set_ref(b, "b")?;
            }
            PlaneFeature::Perpendicular {
                face,
                at,
                along_v,
                distance,
            } => {
                set_ref(face, "face")?;
                set_ref(at, "at")?;
                if get(changes, "plane_direction").is_some() {
                    *along_v = direction_v(changes)?;
                }
                set_expr(distance, "distance")?;
            }
            PlaneFeature::ThreePoints { points } => set_list(points, "points")?,
            PlaneFeature::AlongPath {
                path,
                distance,
                proportional,
            } => {
                set_ref(path, "path")?;
                set_expr(distance, "distance")?;
                set_prop(proportional)?;
            }
            PlaneFeature::Ucs {
                origin,
                z_axis,
                x_axis,
                angles,
                offsets,
            } => {
                set_ref(origin, "origin")?;
                set_opt(z_axis, "z_axis");
                set_opt(x_axis, "x_axis");
                if get(changes, "angles").is_some() {
                    *angles = triple(changes, "angles")?;
                }
                if get(changes, "offsets").is_some() {
                    *offsets = triple(changes, "offsets")?;
                }
                for (i, k) in ["x_angle", "y_angle", "z_angle"].iter().enumerate() {
                    set_expr(&mut angles[i], k)?;
                }
                for (i, k) in ["offset_x", "offset_y", "offset_z"].iter().enumerate() {
                    set_expr(&mut offsets[i], k)?;
                }
            }
        },
        FeatureKind::Axis(a) => match a {
            AxisFeature::ThroughFace { face } => set_ref(face, "face")?,
            AxisFeature::NormalToFace { face, at } => {
                set_ref(face, "face")?;
                set_ref(at, "at")?;
            }
            AxisFeature::TwoPlanes { a, b } | AxisFeature::TwoPoints { a, b } => {
                set_ref(a, "a")?;
                set_ref(b, "b")?;
            }
            AxisFeature::ThroughEdge { edge } => set_ref(edge, "edge")?,
        },
        FeatureKind::Point(p) => match p {
            PointFeature::AtVertex { point } => set_ref(point, "point")?,
            PointFeature::TwoEdges { a, b } => {
                set_ref(a, "a")?;
                set_ref(b, "b")?;
            }
            PointFeature::ThreePlanes { planes } => set_list(planes, "planes")?,
            PointFeature::Center { entity } => set_ref(entity, "entity")?,
            PointFeature::EdgeAndPlane { edge, plane } => {
                set_ref(edge, "edge")?;
                set_ref(plane, "plane")?;
            }
            PointFeature::AlongPath {
                path,
                distance,
                proportional,
            } => {
                set_ref(path, "path")?;
                set_expr(distance, "distance")?;
                set_prop(proportional)?;
            }
        },
        _ => {}
    }
    Ok(())
}

/// `model.align`: an Align transform feature.
pub(super) fn align(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let need = |key: &str| -> ApiResult<GeomRef> {
        match get(args, key) {
            Some(v) => geom_of(s, v),
            None => Err(ApiError::InvalidParam(format!(
                "'{key}': a face, edge, vertex, point or plane"
            ))),
        }
    };
    let from = need("from")?;
    let to = need("to")?;
    let bodies: Vec<BodyRef> = match (get(args, "bodies"), from.body_dep()) {
        (Some(_), _) | (None, None) => bodies_or_selection(s, args, "bodies")?
            .into_iter()
            .map(BodyRef)
            .collect(),
        (None, Some(b)) => vec![b],
    };
    if to.body_dep().is_some_and(|b| bodies.contains(&b)) {
        return Err(ApiError::InvalidParam(
            "'to' must not be on a body that moves".into(),
        ));
    }
    let id = s.document.add_transform(cad_doc::TransformFeature::Align {
        bodies,
        from,
        to,
        flip: bool_opt(args, "flip", false)?,
    });
    finish_feature(s, id)
}

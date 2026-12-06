//! `inspect.measure` (INSPECT > Measure): one or two selections,
//! each a sketch entity, a body vertex, edge or face, a whole body or a
//! point in space. For each it reports what it measures on its own
//! (position, length, radius and diameter, centre, area, loop length,
//! volume); for two, the minimum distance between them with the closest
//! points and their XYZ delta, the angle between lines and planes, and for
//! two circular selections the centre distance and the minimum and maximum
//! distances across their diameters. The geometry is `cad_brep::measure`.

use super::*;
use cad_brep::measure::{
    Direction, Exact, Info, Scope, Shape, angle_between, body_shape, edge_info, edge_shape,
    face_info, face_shape, min_distance, refine, vertex_info,
};
use cad_brep::tess::TessCache;
use cad_brep::tessellate_with_cache;
use cad_math::{Point3, Vec3};
use std::sync::Arc;

/// The tessellation the closest points are searched on. Coarse is enough:
/// it only has to find *where* the shapes are closest, and the exact
/// surfaces then give the distance (`cad_brep::measure::refine`), so a
/// sphere or torus is not meshed to a micrometre (seconds per body).
fn measure_tol() -> cad_geom::TessTol {
    cad_geom::TessTol {
        chord: 0.02,
        angle: 6f64.to_radians(),
        max_len: 0.0,
    }
}

/// The furthest a mesh point may lie from its exact surface: the chord of
/// [`measure_tol`] with room to spare.
const MESH_DEVIATION: f64 = 0.05;

/// A body kept with its tessellation cache, to move closest points found on
/// its mesh onto its exact geometry.
struct Held {
    body: Arc<cad_brep::Body>,
    cache: TessCache,
    scope: Scope,
}

impl Held {
    fn exact(&self) -> Exact<'_> {
        Exact {
            body: &self.body,
            cache: &self.cache,
            scope: self.scope,
        }
    }
}

/// One resolved selection: what it is made of, what it measures on its own
/// and, for model geometry, its exact surfaces.
struct Sel {
    shape: Shape,
    info: Info,
    exact: Option<Held>,
}

fn v3(p: Point3) -> Value {
    json!([p.x, p.y, p.z])
}

fn info_json(i: &Info) -> Value {
    let mut o = serde_json::Map::new();
    o.insert("kind".into(), json!(i.kind));
    let mut put = |k: &str, v: Option<Value>| {
        if let Some(v) = v {
            o.insert(k.into(), v);
        }
    };
    put("position", i.position.map(v3));
    put("length", i.length.map(|v| json!(v)));
    put("radius", i.radius.map(|v| json!(v)));
    put("diameter", i.radius.map(|v| json!(2.0 * v)));
    put("center", i.center.map(v3));
    put("area", i.area.map(|v| json!(v)));
    put("loop_length", i.loop_length.map(|v| json!(v)));
    put("volume", i.volume.map(|v| json!(v)));
    Value::Object(o)
}

/// A sketch entity: its polyline in model space and what it measures.
fn sketch_entity(s: &Session, sketch: FeatureId, id: EntityId) -> ApiResult<Sel> {
    let solved = s
        .document
        .solved_sketch(sketch)
        .ok_or_else(|| ApiError::State(format!("sketch {} is not solved", sketch.0)))?;
    let frame = s
        .document
        .plane_of(sketch)
        .ok_or_else(|| ApiError::State("the sketch has no plane".into()))?;
    let sk = &solved.sketch;
    let e = sk
        .entities
        .get(&id)
        .ok_or_else(|| ApiError::InvalidParam(format!("no entity {} in the sketch", id.0)))?;
    let world = |p: cad_math::Vec2| frame.uv_to_world(p);
    let mut info = Info {
        kind: e.kind_name().to_lowercase(),
        ..Info::default()
    };
    if let cad_sketch::Entity::Point { pos } = e {
        let p = world(*pos);
        info.position = Some(p);
        return Ok(Sel {
            shape: Shape::point(p),
            info,
            exact: None,
        });
    }
    let tess = cad_geom::TessTol {
        chord: 1e-4,
        angle: 1f64.to_radians(),
        max_len: 0.0,
    };
    let pts: Vec<Point3> = sk.polyline(id, &tess).into_iter().map(world).collect();
    let length: f64 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
    info.length = Some(length);
    match e {
        cad_sketch::Entity::Line { .. } => {
            if let [a, .., b] = pts.as_slice() {
                info.direction = Some(Direction::Line(*b - *a));
            }
        }
        cad_sketch::Entity::Circle { .. } | cad_sketch::Entity::Arc { .. } => {
            info.radius = sk.radius(id).ok();
            info.center = sk.center_of(id).and_then(|c| sk.point(c).ok()).map(world);
            if matches!(e, cad_sketch::Entity::Circle { .. }) {
                info.area = info.radius.map(|r| std::f64::consts::PI * r * r);
            }
        }
        _ => {}
    }
    Ok(Sel {
        shape: Shape::polyline(&pts),
        info,
        exact: None,
    })
}

/// A body vertex, edge or face given as `"body/name"`.
fn topo(s: &Session, kind: &str, v: &Value) -> ApiResult<Sel> {
    let (body_id, name) = sketch_project::parse_topo_ref(v)?;
    let body = s
        .document
        .body(body_id)
        .ok_or_else(|| ApiError::InvalidParam(format!("no body {}", body_id_to_string(body_id))))?
        .clone();
    let missing =
        || ApiError::InvalidParam(format!("the body has no {kind} {}", name_to_string(name)));
    if kind == "vertex" {
        let v = body.vertex_by_name(name).ok_or_else(missing)?;
        return Ok(Sel {
            shape: Shape::point(body.vertices[v].point),
            info: vertex_info(&body, v),
            exact: None,
        });
    }
    let (mesh, cache) = tessellate_with_cache(&body, &measure_tol());
    if kind == "edge" {
        let e = body.edge_by_name(name).ok_or_else(missing)?;
        return Ok(Sel {
            shape: edge_shape(&mesh, e),
            info: edge_info(&body, e),
            exact: Some(Held {
                body,
                cache,
                scope: Scope::Edge(e),
            }),
        });
    }
    let f = body.face_by_name(name).ok_or_else(missing)?;
    Ok(Sel {
        shape: face_shape(&mesh, f),
        info: face_info(&body, &mesh, f),
        exact: Some(Held {
            body,
            cache,
            scope: Scope::Face(f),
        }),
    })
}

/// Resolves one selection.
fn selection(s: &Session, v: &Value) -> ApiResult<Sel> {
    let o = v.as_object().ok_or_else(|| {
        ApiError::InvalidParam(
            "a selection is an object: {entity[, sketch]}, {vertex|edge|face: 'body/name'}, \
             {body} or {point: [x, y, z]}"
                .into(),
        )
    })?;
    if let Some(e) = o.get("entity") {
        let sketch = match o.get("sketch") {
            Some(x) => feature_id_of(x, "sketch")?,
            None => s.sketch_target(None)?,
        };
        let id = e
            .as_u64()
            .ok_or_else(|| ApiError::InvalidParam("'entity' must be an id".into()))?;
        return sketch_entity(s, sketch, EntityId(id as u32));
    }
    for kind in ["vertex", "edge", "face"] {
        if let Some(r) = o.get(kind) {
            return topo(s, kind, r);
        }
    }
    if let Some(b) = o.get("body") {
        let id = parse_body_id(b)?;
        let body = s
            .document
            .body(id)
            .ok_or_else(|| ApiError::InvalidParam(format!("no body {}", body_id_to_string(id))))?
            .clone();
        let (mesh, cache) = tessellate_with_cache(&body, &measure_tol());
        let props = cad_brep::mass_props(&mesh);
        let info = Info {
            kind: "body".into(),
            volume: Some(props.volume),
            area: Some(props.area),
            ..Info::default()
        };
        return Ok(Sel {
            shape: body_shape(&mesh),
            info,
            exact: Some(Held {
                body,
                cache,
                scope: Scope::Body,
            }),
        });
    }
    if o.contains_key("point") {
        let p = vec3_req(v, "point")?;
        let info = Info {
            kind: "point".into(),
            position: Some(p),
            ..Info::default()
        };
        return Ok(Sel {
            shape: Shape::point(p),
            info,
            exact: None,
        });
    }
    Err(ApiError::InvalidParam(
        "a selection needs 'entity', 'vertex', 'edge', 'face', 'body' or 'point'".into(),
    ))
}

/// `inspect.measure`.
pub(super) fn measure_cmd(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let a = selection(s, req(args, "a")?)?;
    let mut out = json!({"a": info_json(&a.info)});
    let Some(b) = get(args, "b") else {
        return Ok(out);
    };
    let b = selection(s, b)?;
    out["b"] = info_json(&b.info);
    if let Some(c) = min_distance(&a.shape, &b.shape) {
        let c = refine(
            a.exact.as_ref().map(Held::exact).as_ref(),
            b.exact.as_ref().map(Held::exact).as_ref(),
            c,
            MESH_DEVIATION,
        );
        out["distance"] = json!(c.distance);
        out["points"] = json!([v3(c.a), v3(c.b)]);
        let d: Vec3 = c.b - c.a;
        out["delta"] = v3(d);
    }
    let (ia, ib) = (&a.info, &b.info);
    if let (Some(da), Some(db)) = (ia.direction, ib.direction)
        && let Some(a) = angle_between(da, db)
    {
        out["angle"] = json!(a.to_degrees());
    }
    // Two circular selections: across their diameters.
    if let (Some(ca), Some(ra), Some(cb), Some(rb)) = (ia.center, ia.radius, ib.center, ib.radius) {
        let d = ca.distance(cb);
        out["center_distance"] = json!(d);
        out["min_distance"] = json!((d - ra - rb).max(0.0));
        out["max_distance"] = json!(d + ra + rb);
    }
    Ok(out)
}

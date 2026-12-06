//! Project / Include commands: `sketch.project` turns model edges, vertices,
//! faces (their edges), body outlines and other sketches' geometry into
//! reference entities of a sketch, `sketch.intersect` does the same with the
//! curves where the sketch plane cuts bodies or faces, `sketch.include`
//! brings in edges, vertices and faces lying in the sketch plane,
//! `sketch.break_link` makes projected geometry ordinary again, and
//! `body.edges` lists the edges and vertices an agent can project.

use super::*;
use cad_brep::{EdgeId, FaceId, TopoName};
use cad_doc::project::{self, Projected};
use cad_doc::{BodyRef, Projection, ProjectionSource, SketchFeature};
use cad_math::{Frame, Tolerance, Vec3};

/// Runs one of the projection commands.
pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "sketch.project" => project_cmd(s, args),
        "sketch.intersect" => intersect_cmd(s, args),
        "sketch.include" => include_cmd(s, args),
        "sketch.break_link" => break_link(s, args),
        "body.edges" => body_edges(s, args),
        other => Err(ApiError::UnknownCommand(other.to_string())),
    }
}

/// Parses `"feature:index/feature:tag"` (as `select.get` and `body.edges`
/// print it) or `{body, name}` into a body id and a topological name.
pub(super) fn parse_topo_ref(v: &Value) -> ApiResult<(BodyId, TopoName)> {
    match v {
        Value::String(text) => {
            let (b, n) = text.split_once('/').ok_or_else(|| {
                ApiError::InvalidParam(format!(
                    "'{text}' is not a 'body/name' reference (feature:index/feature:tag)"
                ))
            })?;
            Ok((
                parse_body_id(&Value::String(b.to_string()))?,
                parse_name(&Value::String(n.to_string()))?,
            ))
        }
        Value::Object(o) => {
            let b = o
                .get("body")
                .ok_or_else(|| ApiError::InvalidParam("reference needs 'body'".into()))?;
            let n = o
                .get("name")
                .ok_or_else(|| ApiError::InvalidParam("reference needs 'name'".into()))?;
            Ok((parse_body_id(b)?, parse_name(n)?))
        }
        _ => Err(ApiError::InvalidParam(
            "references must be strings 'feature:index/feature:tag'".into(),
        )),
    }
}

fn list(args: &Value, key: &str) -> Vec<Value> {
    args.get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// The body `body` as found among the bodies just before the sketch.
fn body_before(found: Option<&std::sync::Arc<Body>>, body: BodyId) -> ApiResult<&Body> {
    found.map(|b| &**b).ok_or_else(|| {
        ApiError::InvalidParam(format!(
            "body {} does not exist before the sketch",
            body_id_to_string(body)
        ))
    })
}

/// The projection of one edge and the source that keeps it linked.
fn edge_source(
    body: BodyId,
    b: &Body,
    eid: EdgeId,
    frame: &Frame,
    tol: &Tolerance,
) -> ApiResult<(ProjectionSource, Projected)> {
    let e = b
        .edges
        .get(eid)
        .ok_or_else(|| ApiError::State("invalid edge".into()))?;
    let closed = e.start == e.end && !e.degenerate;
    let shape = project::project_curve(&e.curve, e.interval, closed, frame, tol);
    let hint = Some(e.curve.eval((e.interval.t0 + e.interval.t1) * 0.5));
    Ok((
        ProjectionSource::Edge {
            body: BodyRef(body),
            name: e.name,
            hint,
        },
        shape,
    ))
}

/// Do two projected shapes lie on top of each other (the top and bottom
/// edges of a wall seen from above)?
fn same_shape(a: &Projected, b: &Projected, tol: &Tolerance) -> bool {
    let eq = |p: &cad_math::Vec2, q: &cad_math::Vec2| tol.pt2_eq(*p, *q);
    match (a, b) {
        (Projected::Point(p), Projected::Point(q)) => eq(p, q),
        (Projected::Line(a0, a1), Projected::Line(b0, b1)) => {
            (eq(a0, b0) && eq(a1, b1)) || (eq(a0, b1) && eq(a1, b0))
        }
        (
            Projected::Circle {
                center: c1,
                radius: r1,
            },
            Projected::Circle {
                center: c2,
                radius: r2,
            },
        ) => eq(c1, c2) && tol.zero(r1 - r2),
        (
            Projected::Arc {
                center: c1,
                start: s1,
                end: e1,
            },
            Projected::Arc {
                center: c2,
                start: s2,
                end: e2,
            },
        ) => eq(c1, c2) && eq(s1, s2) && eq(e1, e2),
        (
            Projected::Ellipse {
                center: c1,
                major: m1,
                minor: n1,
            },
            Projected::Ellipse {
                center: c2,
                major: m2,
                minor: n2,
            },
        ) => eq(c1, c2) && tol.zero(n1 - n2) && (eq(m1, m2) || eq(m1, &(*c2 * 2.0 - *m2))),
        (Projected::Spline { points: p, .. }, Projected::Spline { points: q, .. }) => {
            p.len() == q.len()
                && (p.iter().zip(q).all(|(a, b)| eq(a, b))
                    || p.iter().zip(q.iter().rev()).all(|(a, b)| eq(a, b)))
        }
        _ => false,
    }
}

/// Adds the projections of a set of edges (the boundary of a face, the
/// outline of a body). Degenerate edges, edges seen end-on (they project to
/// a point) and edges that are projected already, or whose projection lies
/// on top of one that is, are left out, so a face seen edge-on gives one
/// line and a prism seen along its axis gives its outline once.
fn add_edge_set(
    sources: &mut Vec<(ProjectionSource, Projected)>,
    body: BodyId,
    b: &Body,
    edges: &[EdgeId],
    frame: &Frame,
    tol: &Tolerance,
) -> ApiResult<()> {
    for &eid in edges {
        if b.edges.get(eid).is_none_or(|e| e.degenerate) {
            continue;
        }
        let (source, shape) = edge_source(body, b, eid, frame, tol)?;
        if matches!(shape, Projected::Point(_)) {
            continue;
        }
        let repeated = sources.iter().any(|(s, sh)| {
            let same_edge = matches!(
                (s, &source),
                (
                    ProjectionSource::Edge { body: b1, name: n1, .. },
                    ProjectionSource::Edge { body: b2, name: n2, .. },
                ) if b1 == b2 && n1 == n2
            );
            same_edge || same_shape(sh, &shape, tol)
        });
        if !repeated {
            sources.push((source, shape));
        }
    }
    Ok(())
}

/// The edges that outline a body seen along `dir` (the body
/// silhouette for Project): every edge between a face turned towards `dir`
/// and one turned away from it or seen edge-on, and the border edges of an
/// open sheet. The faces are compared at the middle of the edge. Contour
/// lines of curved faces that are not edges (the sides of a cylinder seen
/// across its axis) are not found.
pub(super) fn silhouette_edges(b: &Body, dir: Vec3) -> Vec<EdgeId> {
    /// A face whose normal is within this cosine of the view plane is seen
    /// edge-on.
    const EDGE_ON: f64 = 1e-6;
    let side = |c: cad_brep::CoedgeId| -> i8 {
        let ce = &b.coedges[c];
        let e = &b.edges[ce.edge];
        let uv = ce.pcurve.eval(e.interval.mid());
        let d = b
            .face_normal_at(b.coedge_face(c), uv)
            .normalize_or_zero()
            .dot(dir);
        if d > EDGE_ON {
            1
        } else if d < -EDGE_ON {
            -1
        } else {
            0
        }
    };
    b.edges
        .iter()
        .filter(|(_, e)| !e.degenerate)
        .filter(|(_, e)| {
            let sides: Vec<i8> = e.coedges.iter().map(|c| side(*c)).collect();
            match sides.as_slice() {
                [] | [_] => true,
                [first, rest @ ..] => rest.iter().any(|s| s != first),
            }
        })
        .map(|(id, _)| id)
        .collect()
}

fn project_cmd(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let (id, frame, pos) = sketch_and_plane(s, args)?;
    let bodies = s.document.bodies_at(pos);
    let tol = s.document.tol();
    let mut sources: Vec<(ProjectionSource, Projected)> = Vec::new();
    for v in list(args, "edges") {
        let (body, name) = parse_topo_ref(&v)?;
        let b = body_before(bodies.get(&body), body)?;
        let eid = b.edge_by_name(name).ok_or_else(|| {
            ApiError::InvalidParam(format!("edge {} not found", name_to_string(name)))
        })?;
        sources.push(edge_source(body, b, eid, &frame, &tol)?);
    }
    // A face stands for the edges around it.
    for v in list(args, "faces") {
        let (body, name) = parse_topo_ref(&v)?;
        let b = body_before(bodies.get(&body), body)?;
        let f = b.face_by_name(name).ok_or_else(|| {
            ApiError::InvalidParam(format!(
                "face {} not found on body {}",
                name_to_string(name),
                body_id_to_string(body)
            ))
        })?;
        add_edge_set(&mut sources, body, b, &b.face_edges(f), &frame, &tol)?;
    }
    // A body stands for its outline seen along the sketch normal.
    for body in bodies_opt(args, "bodies")? {
        let b = body_before(bodies.get(&body), body)?;
        add_edge_set(
            &mut sources,
            body,
            b,
            &silhouette_edges(b, frame.z),
            &frame,
            &tol,
        )?;
    }
    for v in list(args, "vertices") {
        let (body, name) = parse_topo_ref(&v)?;
        let b = body_before(bodies.get(&body), body)?;
        let vid = b.vertex_by_name(name).ok_or_else(|| {
            ApiError::InvalidParam(format!("vertex {} not found", name_to_string(name)))
        })?;
        let vtx = b
            .vertices
            .get(vid)
            .ok_or_else(|| ApiError::State("invalid vertex".into()))?;
        sources.push((
            ProjectionSource::Vertex {
                body: BodyRef(body),
                name,
                hint: Some(vtx.point),
            },
            Projected::Point(project::project_point(vtx.point, &frame)),
        ));
    }
    for v in list(args, "sketch_entities") {
        let sketch = v
            .get("sketch")
            .and_then(Value::as_u64)
            .map(|n| FeatureId(n as u32))
            .ok_or_else(|| ApiError::InvalidParam("sketch_entities need 'sketch'".into()))?;
        let entity = v
            .get("entity")
            .and_then(Value::as_u64)
            .map(|n| EntityId(n as u32))
            .ok_or_else(|| ApiError::InvalidParam("sketch_entities need 'entity'".into()))?;
        if sketch == id {
            return Err(ApiError::InvalidParam(
                "a sketch cannot project its own geometry".into(),
            ));
        }
        let solved = s.document.solved_sketch(sketch).ok_or_else(|| {
            ApiError::InvalidParam(format!("feature {} is not a solved sketch", sketch.0))
        })?;
        let shape =
            project::project_sketch_entity(solved, entity, &frame, &tol).ok_or_else(|| {
                ApiError::InvalidParam(format!(
                    "entity {} does not exist in sketch {}",
                    entity.0, sketch.0
                ))
            })?;
        sources.push((ProjectionSource::SketchEntity { sketch, entity }, shape));
    }
    if sources.is_empty() {
        return Err(ApiError::InvalidParam(
            "nothing to project: give 'edges', 'vertices', 'faces', 'bodies' or \
             'sketch_entities'"
                .into(),
        ));
    }
    add_references(s, id, sources)
}

/// The sketch a projection command works on, its plane and its position in
/// the timeline.
fn sketch_and_plane(s: &Session, args: &Value) -> ApiResult<(FeatureId, Frame, usize)> {
    let id = s.sketch_target(feature_opt(args, "sketch")?)?;
    // A missing feature or another kind of feature is refused here, before
    // anything is computed or recorded.
    s.document.sketch(id)?;
    let frame = s.document.plane_of(id).ok_or_else(|| {
        ApiError::State("the sketch has no plane yet; regenerate the document first".into())
    })?;
    let pos = s
        .document
        .def()
        .index_of(id)
        .ok_or_else(|| ApiError::State("the sketch is not in the timeline".into()))?;
    Ok((id, frame, pos))
}

/// Creates the reference entities of projected shapes, records their
/// sources and regenerates. Returns what `sketch.project` reports.
fn add_references(
    s: &mut Session,
    id: FeatureId,
    sources: Vec<(ProjectionSource, Projected)>,
) -> ApiResult<Value> {
    let created = s
        .document
        .edit_sketch_feature(id, |sf: &mut SketchFeature| {
            let mut out = Vec::new();
            for (source, shape) in sources {
                let (entity, points) = project::create_reference(&mut sf.sketch, &shape);
                sf.projections.push(Projection {
                    source,
                    entity,
                    points: points.clone(),
                });
                out.push((entity, points));
            }
            out
        })?;
    let regen = s.regenerate();
    let profiles = s
        .document
        .solved_sketch(id)
        .map(|x| x.profiles.len())
        .unwrap_or(0);
    Ok(json!({
        "sketch": id.0,
        "entities": created.iter().map(|(e, _)| e.0).collect::<Vec<_>>(),
        "points": created.iter().map(|(_, p)| p.iter().map(|q| q.0).collect::<Vec<_>>()).collect::<Vec<_>>(),
        "profiles": profiles,
        "regeneration": regen,
    }))
}

/// What `sketch.intersect` cuts, per body: `None` for the whole body,
/// `Some` for the listed faces only.
type IntersectTargets = Vec<(BodyId, Option<Vec<FaceId>>)>;

/// Adds a whole body to the intersect targets.
fn add_target_body(targets: &mut IntersectTargets, body: BodyId) {
    match targets.iter_mut().find(|(b, _)| *b == body) {
        Some((_, faces)) => *faces = None,
        None => targets.push((body, None)),
    }
}

/// Adds one face to the intersect targets (unless its whole body is cut).
fn add_target_face(
    targets: &mut IntersectTargets,
    b: Option<&Body>,
    body: BodyId,
    name: TopoName,
) -> ApiResult<()> {
    let b = b.ok_or_else(|| {
        ApiError::InvalidParam(format!(
            "body {} does not exist before the sketch",
            body_id_to_string(body)
        ))
    })?;
    let f = b.face_by_name(name).ok_or_else(|| {
        ApiError::InvalidParam(format!(
            "face {} not found on body {}",
            name_to_string(name),
            body_id_to_string(body)
        ))
    })?;
    match targets.iter_mut().find(|(t, _)| *t == body) {
        Some((_, None)) => {}
        Some((_, Some(faces))) => {
            if !faces.contains(&f) {
                faces.push(f);
            }
        }
        None => targets.push((body, Some(vec![f]))),
    }
    Ok(())
}

/// `sketch.intersect`: the curves where the sketch plane cuts whole bodies
/// or chosen faces, as linked reference geometry.
fn intersect_cmd(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let (id, frame, pos) = sketch_and_plane(s, args)?;
    let bodies = s.document.bodies_at(pos);
    let tol = s.document.tol();
    let mut targets = IntersectTargets::new();
    let given_bodies = bodies_opt(args, "bodies")?;
    let given_faces = list(args, "faces");
    if given_bodies.is_empty() && given_faces.is_empty() {
        // Fall back to the selection.
        for b in &s.selection.bodies {
            add_target_body(&mut targets, *b);
        }
        for f in &s.selection.faces {
            add_target_face(
                &mut targets,
                bodies.get(&f.body).map(|b| &**b),
                f.body,
                f.name,
            )?;
        }
    } else {
        for b in given_bodies {
            add_target_body(&mut targets, b);
        }
        for v in &given_faces {
            let (body, name) = parse_topo_ref(v)?;
            add_target_face(&mut targets, bodies.get(&body).map(|b| &**b), body, name)?;
        }
    }
    if targets.is_empty() {
        return Err(ApiError::InvalidParam(
            "nothing to intersect: give 'bodies' or 'faces' (or select them)".into(),
        ));
    }
    let plane = frame.plane();
    let mut sources: Vec<(ProjectionSource, Projected)> = Vec::new();
    for (body, faces) in &targets {
        let b = bodies.get(body).ok_or_else(|| {
            ApiError::InvalidParam(format!(
                "body {} does not exist before the sketch",
                body_id_to_string(*body)
            ))
        })?;
        for c in cad_brep::section(b, &plane, &tol) {
            // The face that keys the curve: its first face, or the first of
            // the chosen faces it lies on (curves off the chosen faces are
            // left out).
            let key = match faces {
                None => c.face,
                Some(chosen) => match c.faces.iter().find(|f| chosen.contains(f)) {
                    Some(f) => *f,
                    None => continue,
                },
            };
            let name = b.faces[key].name;
            let shape = project::project_curve(&c.curve, c.interval, c.closed, &frame, &tol);
            sources.push((
                ProjectionSource::Intersect {
                    body: BodyRef(*body),
                    face: (!name.is_none()).then_some(name),
                    hint: Some(c.mid()),
                },
                shape,
            ));
        }
    }
    if sources.is_empty() {
        return Err(ApiError::InvalidParam(
            "the sketch plane does not cut the given geometry; nothing was created".into(),
        ));
    }
    add_references(s, id, sources)
}

/// `sketch.include`: edges, vertices and faces (their edges) brought into
/// the sketch at their true position. Without 3D sketches only geometry
/// lying in the sketch plane can be included; it is then linked exactly like
/// `sketch.project`.
fn include_cmd(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let (id, frame, pos) = sketch_and_plane(s, args)?;
    let bodies = s.document.bodies_at(pos);
    let tol = s.document.tol();
    let plane = frame.plane();
    let on = cad_brep::section::coincidence_tol(&tol);
    let mut edges = list(args, "edges");
    let vertices = list(args, "vertices");
    // A face stands for the edges around it.
    for v in list(args, "faces") {
        let (body, name) = parse_topo_ref(&v)?;
        let b = body_before(bodies.get(&body), body)?;
        let f = b.face_by_name(name).ok_or_else(|| {
            ApiError::InvalidParam(format!(
                "face {} not found on body {}",
                name_to_string(name),
                body_id_to_string(body)
            ))
        })?;
        for e in b.face_edges(f) {
            if b.edges[e].degenerate {
                continue;
            }
            let r = json!(format!(
                "{}/{}",
                body_id_to_string(body),
                name_to_string(b.edges[e].name)
            ));
            if !edges.contains(&r) {
                edges.push(r);
            }
        }
    }
    if edges.is_empty() && vertices.is_empty() {
        return Err(ApiError::InvalidParam(
            "nothing to include: give 'edges', 'vertices' or 'faces'".into(),
        ));
    }
    let out_of_plane = |what: &str, name: TopoName, d: f64| {
        ApiError::InvalidParam(format!(
            "{what} {} lies {d:.4} mm off the sketch plane; including geometry outside the \
             plane needs 3D sketches, which are not supported yet (sketch.project flattens it \
             onto the plane instead)",
            name_to_string(name)
        ))
    };
    for v in &edges {
        let (body, name) = parse_topo_ref(v)?;
        if let Some(e) = bodies
            .get(&body)
            .and_then(|b| b.edge_by_name(name).map(|e| &b.edges[e]))
        {
            let d = cad_brep::section::max_plane_distance(&e.curve, e.interval, &plane);
            if d > on {
                return Err(out_of_plane("edge", name, d));
            }
        }
    }
    for v in &vertices {
        let (body, name) = parse_topo_ref(v)?;
        if let Some(p) = bodies
            .get(&body)
            .and_then(|b| b.vertex_by_name(name).map(|x| b.vertices[x].point))
        {
            let d = plane.signed_distance(p).abs();
            if d > on {
                return Err(out_of_plane("vertex", name, d));
            }
        }
    }
    // Missing bodies and names are reported by the projection itself.
    project_cmd(
        s,
        &json!({"sketch": id.0, "edges": edges, "vertices": vertices}),
    )
}

fn break_link(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = s.sketch_target(feature_opt(args, "sketch")?)?;
    let mut ids: Vec<u32> = ids_opt(args, "entities")?;
    if ids.is_empty() {
        ids = s.selection.sketch_entities.iter().map(|e| e.0).collect();
    }
    if ids.is_empty() {
        return Err(ApiError::InvalidParam(
            "give the projected 'entities' to unlink (or select them)".into(),
        ));
    }
    // Refuse before the sketch is touched: editing it records an undo step
    // (and drops the redo steps), which a refused command must not do.
    let linked = s
        .document
        .sketch(id)?
        .projections
        .iter()
        .any(|p| ids.contains(&p.entity.0) || p.points.iter().any(|q| ids.contains(&q.0)));
    if !linked {
        return Err(ApiError::InvalidParam(
            "none of the entities is projected geometry".into(),
        ));
    }
    // The definition still holds the geometry from when the projection was
    // made; the unlinked entities keep what the model projects now.
    let solved = s.document.solved_sketch(id).map(|x| x.sketch.clone());
    let freed = s
        .document
        .edit_sketch_feature(id, |sf: &mut SketchFeature| {
            let SketchFeature {
                sketch,
                projections,
                ..
            } = sf;
            let mut freed = Vec::new();
            projections.retain(|p| {
                let hit = ids.contains(&p.entity.0) || p.points.iter().any(|q| ids.contains(&q.0));
                if hit {
                    if let Some(current) = &solved {
                        for e in p.points.iter().chain(std::iter::once(&p.entity)) {
                            if let Some(now) = current.entities.get(e).cloned() {
                                sketch.entities.insert(*e, now);
                            }
                        }
                    }
                    sketch.set_reference(p.entity, false);
                    for q in &p.points {
                        sketch.set_reference(*q, false);
                    }
                    freed.push(p.entity.0);
                }
                !hit
            });
            freed
        })?;
    if freed.is_empty() {
        return Err(ApiError::InvalidParam(
            "none of the entities is projected geometry".into(),
        ));
    }
    let regen = s.regenerate();
    Ok(json!({"sketch": id.0, "entities": freed, "regeneration": regen}))
}

fn body_edges(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = body_req(args, "body")?;
    let body =
        s.document.body(id).cloned().ok_or_else(|| {
            ApiError::State(format!("body {} does not exist", body_id_to_string(id)))
        })?;
    let point_of = |v: cad_brep::VertexId| body.vertices.get(v).map(|x| v3(x.point));
    let edges: Vec<Value> = body
        .edges
        .iter()
        .map(|(_, e)| {
            let mid = e.curve.eval((e.interval.t0 + e.interval.t1) * 0.5);
            let kind = match &e.curve {
                cad_geom::Curve3::Line(_) => "line",
                cad_geom::Curve3::Circle(_) => "circle",
                cad_geom::Curve3::Ellipse(_) => "ellipse",
                cad_geom::Curve3::BSpline(_) => "spline",
                cad_geom::Curve3::Polyline(_) => "polyline",
            };
            json!({
                "name": name_to_string(e.name),
                "curve": kind,
                "start": point_of(e.start),
                "end": point_of(e.end),
                "mid": v3(mid),
                "closed": e.start == e.end && !e.degenerate,
                "degenerate": e.degenerate,
                "faces": e.coedges.len(),
            })
        })
        .collect();
    let vertices: Vec<Value> = body
        .vertices
        .iter()
        .map(|(_, v)| json!({"name": name_to_string(v.name), "point": v3(v.point), "edges": v.edges.len()}))
        .collect();
    Ok(json!({"body": body_id_to_string(id), "edges": edges, "vertices": vertices}))
}

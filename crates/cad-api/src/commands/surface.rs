//! The SURFACE tab (surface modelling): Extrude and Revolve of
//! open or closed sketch curves, Patch, Loft (also SOLID > Loft), Offset,
//! Thicken, Stitch, Unstitch and Reverse Normal. Each command adds a
//! `Surface` feature to the timeline; the geometry is
//! `cad_model::surface`.

use super::*;
use cad_brep::TopoName;
use cad_doc::{CurveSelection, SurfaceFeature};

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let feature = match name {
        "surface.extrude" => {
            let curves = curves_arg(s, args)?;
            SurfaceFeature::Extrude {
                curves,
                distance: expr_req(args, "distance")?,
                direction: direction_of(args, "direction")?,
            }
        }
        "surface.revolve" => {
            let curves = curves_arg(s, args)?;
            let (origin, dir) = axis_arg(s, curves.sketch, args)?;
            SurfaceFeature::Revolve {
                curves,
                axis_origin: origin,
                axis_dir: dir,
                angle: angle_expr(args, "angle", "360")?,
            }
        }
        "surface.patch" => SurfaceFeature::Patch {
            sketch: s.sketch_target(feature_opt(args, "sketch")?)?,
            profiles: profiles_of(args)?,
        },
        "surface.loft" | "model.loft" => SurfaceFeature::Loft {
            sections: sections_arg(args)?,
            solid: name == "model.loft" || bool_opt(args, "solid", false)?,
        },
        "surface.sweep" | "model.sweep" => {
            let solid = name == "model.sweep";
            let profile = curves_arg(s, args)?;
            let path = path_arg(args)?.ok_or_else(|| {
                ApiError::InvalidParam("'path' is the path sketch id or {sketch, curves}".into())
            })?;
            SurfaceFeature::Sweep {
                sketch: profile.sketch,
                profiles: if solid { profiles_of(args)? } else { vec![] },
                curves: if solid { vec![] } else { profile.curves },
                path,
                twist: angle_expr(args, "twist", "0")?,
                scale: expr_opt(args, "scale")?.unwrap_or_else(|| "1".into()),
                orientation: match str_opt(args, "orientation")? {
                    None | Some("perpendicular") => cad_doc::SweepOrientation::Perpendicular,
                    Some("parallel") => cad_doc::SweepOrientation::Parallel,
                    Some(o) => {
                        return Err(ApiError::InvalidParam(format!(
                            "unknown orientation '{o}' (perpendicular | parallel)"
                        )));
                    }
                },
                solid,
            }
        }
        "model.pipe" | "surface.pipe" => {
            let path = match path_arg(args)? {
                Some(p) => p,
                None => CurveSelection::all(s.sketch_target(None).map_err(|_| {
                    ApiError::InvalidParam(
                        "select the path sketch (or pass 'path': a sketch id or {sketch, curves})"
                            .into(),
                    )
                })?),
            };
            let section = str_opt(args, "section")?.unwrap_or("circular").to_string();
            if !matches!(section.as_str(), "circular" | "square" | "triangular") {
                return Err(ApiError::InvalidParam(format!(
                    "unknown section '{section}' (circular | square | triangular)"
                )));
            }
            SurfaceFeature::Pipe {
                path,
                section,
                size: expr_opt(args, "size")?.unwrap_or_else(|| "5 mm".into()),
                hollow: expr_opt(args, "hollow")?,
                solid: name == "model.pipe",
            }
        }
        "surface.offset" => {
            let (body, faces) = faces_arg(s, args)?;
            SurfaceFeature::Offset {
                body: BodyRef(body),
                faces,
                distance: expr_req(args, "distance")?,
            }
        }
        "surface.thicken" => SurfaceFeature::Thicken {
            bodies: sheets_arg(s, args)?,
            thickness: expr_req(args, "thickness")?,
            symmetric: bool_opt(args, "symmetric", false)?,
        },
        "surface.stitch" => {
            let bodies = sheets_arg(s, args)?;
            if bodies.len() < 2 {
                return Err(ApiError::InvalidParam(
                    "select two or more surface bodies to stitch".into(),
                ));
            }
            SurfaceFeature::Stitch {
                bodies,
                tolerance: expr_opt(args, "tolerance")?.unwrap_or_else(|| "0.01 mm".into()),
            }
        }
        "surface.unstitch" => return unstitch(s, args),
        "surface.reverse_normal" => SurfaceFeature::ReverseNormal {
            bodies: sheets_arg(s, args)?,
        },
        other => return Err(ApiError::UnknownCommand(other.to_string())),
    };
    let sketches = feature.sketches();
    // A wrong id is refused here, rather than kept as a failed feature.
    for sk in &sketches {
        sketch_exists(s, *sk)?;
    }
    for b in feature.bodies() {
        body_exists(s, b.0)?;
    }
    let id = s.document.add_surface(feature);
    if !sketches.is_empty() {
        s.active_sketch = None;
    }
    finish_feature(s, id).map(|mut done| {
        for sk in sketches {
            visibility::auto_hide_sketch(s, sk, id, &mut done);
        }
        done
    })
}

/// Unstitch: every face of each body (`body`, else `bodies`, else the
/// selected bodies) becomes a surface body of its own. One Unstitch
/// feature per body, all in one undo step; the result is the last
/// feature, with every body made in `created`.
fn unstitch(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let key = if get(args, "body").is_none() && get(args, "bodies").is_some() {
        "bodies"
    } else {
        "body"
    };
    let mut bodies: Vec<BodyId> = Vec::new();
    for b in bodies_or_selection(s, args, key)? {
        if !bodies.contains(&b) {
            bodies.push(b);
        }
    }
    // Every id is checked before anything is added.
    for b in &bodies {
        body_exists(s, *b)?;
    }
    let ids: Vec<FeatureId> = bodies
        .iter()
        .map(|b| {
            s.document
                .add_surface(SurfaceFeature::Unstitch { body: BodyRef(*b) })
        })
        .collect();
    let mut made: Vec<BodyId> = Vec::new();
    let mut last = Value::Null;
    for id in ids {
        last = finish_feature(s, id)?;
        if let Some(r) = s.document.result(id) {
            made.extend(r.created.iter().map(|(b, _)| *b));
        }
    }
    s.selection.clear();
    s.selection.bodies = made.clone();
    last["feature"]["created"] = json!(
        made.iter()
            .map(|b| body_id_to_string(*b))
            .collect::<Vec<_>>()
    );
    Ok(last)
}

/// Is `id` a sketch of the document?
pub(super) fn sketch_exists(s: &Session, id: FeatureId) -> ApiResult<()> {
    match s.document.feature(id) {
        Some(f) if matches!(f.kind, FeatureKind::Sketch(_)) => Ok(()),
        Some(f) => Err(ApiError::InvalidParam(format!(
            "{} (feature {}) is not a sketch",
            f.name, id.0
        ))),
        None => Err(ApiError::InvalidParam(format!(
            "there is no sketch {} (sketch ids are in document.info)",
            id.0
        ))),
    }
}

/// Is `b` a body of the model (as regenerated now)?
pub(super) fn body_exists(s: &Session, b: BodyId) -> ApiResult<()> {
    if s.document.body(b).is_some() {
        Ok(())
    } else {
        Err(ApiError::InvalidParam(format!(
            "there is no body {} (body ids are in body.list)",
            body_id_to_string(b)
        )))
    }
}

/// Body `b` as the feature `id` sees it: live before it in the timeline (a
/// later feature may have consumed a body it uses).
pub(super) fn body_before(
    s: &Session,
    id: FeatureId,
    b: BodyId,
) -> Option<std::sync::Arc<cad_brep::Body>> {
    let pos = s
        .document
        .def()
        .index_of(id)
        .unwrap_or(s.document.features().len());
    s.document.bodies_at(pos).get(&b).cloned()
}

/// Is `b` a body the feature `id` can use (live before it)?
pub(super) fn body_exists_before(s: &Session, id: FeatureId, b: BodyId) -> ApiResult<()> {
    if body_before(s, id, b).is_some() {
        Ok(())
    } else {
        Err(ApiError::InvalidParam(format!(
            "there is no body {} before this feature (body ids are in body.list)",
            body_id_to_string(b)
        )))
    }
}

/// Refuses `feature.edit` changes to a surface feature that name ids which
/// are not sketches (`sketch`, `sections`, `path`), as creating it does,
/// rather than leaving the feature failed in the timeline.
pub(super) fn check_edit(s: &Session, changes: &Value) -> ApiResult<()> {
    let mut sketches: Vec<FeatureId> = Vec::new();
    if let Some(f) = feature_opt(changes, "sketch")? {
        sketches.push(f);
    }
    if get(changes, "sections").is_some() {
        sketches.extend(sections_arg(changes)?.iter().map(|c| c.sketch));
    }
    if let Some(p) = path_arg(changes)? {
        sketches.push(p.sketch);
    }
    for sk in sketches {
        sketch_exists(s, sk)?;
    }
    Ok(())
}

/// The sketch and curves to build on: `sketch` (default: active or
/// selected) and `curves` (default: every curve that is neither
/// construction geometry nor a centerline; in a sketch, the selected
/// curves when there are any).
pub(super) fn curves_arg(s: &Session, args: &Value) -> ApiResult<CurveSelection> {
    let sketch = s.sketch_target(feature_opt(args, "sketch")?)?;
    let mut curves: Vec<EntityId> = ids_opt(args, "curves")?.into_iter().map(EntityId).collect();
    if curves.is_empty() && get(args, "curves").is_none() && s.active_sketch == Some(sketch) {
        let sk = &s.document.sketch(sketch)?.sketch;
        curves = s
            .selection
            .sketch_entities
            .iter()
            .copied()
            .filter(|e| sk.is_curve(*e))
            .collect();
    }
    Ok(CurveSelection { sketch, curves })
}

/// The revolve axis: given, else the sketch's only centerline, else the
/// sketch's Y axis.
fn axis_arg(s: &Session, sketch: FeatureId, args: &Value) -> ApiResult<(Vec2, Vec2)> {
    if let (Some(o), Some(d)) = (vec2_opt(args, "axis_origin")?, vec2_opt(args, "axis_dir")?) {
        return Ok((o, d));
    }
    let from_centerline = s.document.solved_sketch(sketch).and_then(|solved| {
        let sk = &solved.sketch;
        match sk.centerlines().as_slice() {
            [l] => {
                let (a, b) = sk.endpoints(*l)?;
                let (a, b) = (sk.point(a).ok()?, sk.point(b).ok()?);
                Some((a, b - a))
            }
            _ => None,
        }
    });
    Ok(from_centerline.unwrap_or((Vec2::ZERO, Vec2::Y)))
}

/// Loft sections: sketch ids, or `{sketch, curves}` objects.
fn sections_arg(args: &Value) -> ApiResult<Vec<CurveSelection>> {
    let list = req(args, "sections")?
        .as_array()
        .ok_or_else(|| ApiError::InvalidParam("'sections' must be a list".into()))?;
    let sections = list
        .iter()
        .map(|v| match v {
            Value::Object(o) => {
                let sk = o
                    .get("sketch")
                    .ok_or_else(|| ApiError::InvalidParam("a section needs 'sketch'".into()))?;
                Ok(CurveSelection {
                    sketch: FeatureId(feature_id_of(sk)?),
                    curves: match o.get("curves") {
                        Some(c) => ids_req(&json!({"curves": c}), "curves")?
                            .into_iter()
                            .map(EntityId)
                            .collect(),
                        None => vec![],
                    },
                })
            }
            other => Ok(CurveSelection::all(FeatureId(feature_id_of(other)?))),
        })
        .collect::<ApiResult<Vec<_>>>()?;
    if sections.len() < 2 {
        return Err(ApiError::InvalidParam(
            "a loft needs two or more sections".into(),
        ));
    }
    Ok(sections)
}

fn feature_id_of(v: &Value) -> ApiResult<u32> {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|t| t.trim().parse().ok()))
        .map(|n| n as u32)
        .ok_or_else(|| {
            ApiError::InvalidParam(format!("a sketch must be given by its feature id, not {v}"))
        })
}

/// The faces to offset: `faces` ('body/name'), else the selected faces,
/// else every face of `body` or the selected body.
fn faces_arg(s: &Session, args: &Value) -> ApiResult<(BodyId, Vec<TopoName>)> {
    let refs: Vec<(BodyId, TopoName)> = match get(args, "faces") {
        Some(Value::Array(a)) => a
            .iter()
            .map(sketch_project::parse_topo_ref)
            .collect::<ApiResult<_>>()?,
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'faces' is a list of 'body/name' references".into(),
            ));
        }
        None if get(args, "body").is_none() => {
            s.selection.faces.iter().map(|f| (f.body, f.name)).collect()
        }
        None => vec![],
    };
    if let Some((body, _)) = refs.first() {
        if refs.iter().any(|(b, _)| b != body) {
            return Err(ApiError::InvalidParam(
                "offset faces of one body at a time".into(),
            ));
        }
        return Ok((*body, refs.into_iter().map(|(_, n)| n).collect()));
    }
    let bodies = bodies_or_selection(s, args, "body")?;
    Ok((bodies[0], vec![]))
}

/// Bodies to work on (`bodies`, else the selection), each once: a body
/// named twice would be stitched to itself, thickened twice or flipped
/// back.
fn sheets_arg(s: &Session, args: &Value) -> ApiResult<Vec<BodyRef>> {
    let mut out: Vec<BodyRef> = Vec::new();
    for b in bodies_or_selection(s, args, "bodies")? {
        if !out.iter().any(|r| r.0 == b) {
            out.push(BodyRef(b));
        }
    }
    Ok(out)
}

/// Applies `feature.edit` changes to a surface feature.
pub(super) fn edit(sf: &mut SurfaceFeature, changes: &Value) -> ApiResult<()> {
    let expr = |key: &str| expr_opt(changes, key);
    match sf {
        SurfaceFeature::Extrude {
            curves,
            distance,
            direction,
        } => {
            if let Some(d) = expr("distance")? {
                *distance = d;
            }
            if get(changes, "direction").is_some() {
                *direction = direction_of(changes, "direction")?;
            }
            edit_curves(curves, changes)?;
        }
        SurfaceFeature::Revolve {
            curves,
            axis_origin,
            axis_dir,
            angle,
        } => {
            if let Some(a) = expr("angle")? {
                *angle = a;
            }
            if let Some(v) = vec2_opt(changes, "axis_origin")? {
                *axis_origin = v;
            }
            if let Some(v) = vec2_opt(changes, "axis_dir")? {
                *axis_dir = v;
            }
            edit_curves(curves, changes)?;
        }
        SurfaceFeature::Patch { sketch, profiles } => {
            if get(changes, "profiles").is_some() {
                *profiles = profiles_of(changes)?;
            }
            if let Some(f) = feature_opt(changes, "sketch")? {
                *sketch = f;
            }
        }
        SurfaceFeature::Loft { sections, solid } => {
            if get(changes, "sections").is_some() {
                *sections = sections_arg(changes)?;
            }
            *solid = bool_opt(changes, "solid", *solid)?;
        }
        SurfaceFeature::Sweep {
            twist,
            scale,
            orientation,
            profiles,
            ..
        } => {
            if let Some(t) = expr("twist")? {
                *twist = t;
            }
            if let Some(t) = expr("scale")? {
                *scale = t;
            }
            if get(changes, "profiles").is_some() {
                *profiles = profiles_of(changes)?;
            }
            match str_opt(changes, "orientation")? {
                Some("parallel") => *orientation = cad_doc::SweepOrientation::Parallel,
                Some("perpendicular") => *orientation = cad_doc::SweepOrientation::Perpendicular,
                Some(o) => {
                    return Err(ApiError::InvalidParam(format!("unknown orientation '{o}'")));
                }
                None => {}
            }
        }
        SurfaceFeature::Pipe {
            path,
            section,
            size,
            hollow,
            solid,
        } => {
            if let Some(p) = path_arg(changes)? {
                *path = p;
            }
            if let Some(x) = str_opt(changes, "section")? {
                if !matches!(x, "circular" | "square" | "triangular") {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown section '{x}' (circular | square | triangular)"
                    )));
                }
                *section = x.to_string();
            }
            if let Some(x) = expr("size")? {
                *size = x;
            }
            match get(changes, "hollow") {
                None => {}
                Some(Value::Null) | Some(Value::Bool(false)) => *hollow = None,
                Some(Value::Bool(true)) => {
                    if hollow.is_none() && *solid {
                        *hollow = Some("1 mm".into());
                    }
                }
                Some(_) => *hollow = expr("hollow")?,
            }
        }
        SurfaceFeature::Offset { distance, .. } => {
            if let Some(d) = expr("distance")? {
                *distance = d;
            }
        }
        SurfaceFeature::Thicken {
            thickness,
            symmetric,
            ..
        } => {
            if let Some(t) = expr("thickness")? {
                *thickness = t;
            }
            *symmetric = bool_opt(changes, "symmetric", *symmetric)?;
        }
        SurfaceFeature::Stitch { tolerance, .. } => {
            if let Some(t) = expr("tolerance")? {
                *tolerance = t;
            }
        }
        SurfaceFeature::Unstitch { .. } | SurfaceFeature::ReverseNormal { .. } => {}
    }
    Ok(())
}

fn edit_curves(curves: &mut CurveSelection, changes: &Value) -> ApiResult<()> {
    if get(changes, "curves").is_some() {
        curves.curves = ids_opt(changes, "curves")?
            .into_iter()
            .map(EntityId)
            .collect();
    }
    if let Some(f) = feature_opt(changes, "sketch")? {
        curves.sketch = f;
    }
    Ok(())
}

/// A path argument: a sketch id (every curve) or {sketch, curves}.
pub(super) fn path_arg(args: &Value) -> ApiResult<Option<CurveSelection>> {
    Ok(match get(args, "path") {
        Some(Value::Object(o)) => {
            let sk = o
                .get("sketch")
                .ok_or_else(|| ApiError::InvalidParam("'path' needs 'sketch'".into()))?;
            Some(CurveSelection {
                sketch: FeatureId(feature_id_of(sk)?),
                curves: match o.get("curves") {
                    Some(c) => ids_req(&json!({"curves": c}), "curves")?
                        .into_iter()
                        .map(EntityId)
                        .collect(),
                    None => vec![],
                },
            })
        }
        Some(v) => Some(CurveSelection::all(FeatureId(feature_id_of(v)?))),
        None => None,
    })
}

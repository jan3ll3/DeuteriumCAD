//! SURFACE > Ruled, Extend, Trim, Untrim and Fill: edits of a surface body,
//! each a `SurfaceEdit` timeline feature (the geometry is
//! `cad_model::surface_edit`).

use super::*;
use cad_brep::TopoName;
use cad_doc::{SurfaceEditFeature, SurfaceEditKind, TrimToolDef};

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let (body, edges, faces, kind) = match name {
        "surface.ruled" => {
            let (body, edges) = edges_arg(s, args)?;
            (body, edges, vec![], ruled_kind(s, args)?)
        }
        "surface.extend" => {
            let (body, edges) = edges_arg(s, args)?;
            let kind = SurfaceEditKind::Extend {
                distance: expr_opt(args, "distance")?.unwrap_or_else(|| "5 mm".into()),
                tangent: extend_tangent(args, true)?,
            };
            (body, edges, vec![], kind)
        }
        "surface.trim" => {
            let (body, tool) = trim_args(s, args)?;
            let kind = SurfaceEditKind::Trim {
                tool,
                flip: bool_opt(args, "flip", false)?,
            };
            (body, vec![], vec![], kind)
        }
        "surface.untrim" => {
            // `faces`, else `body` (every face), else the selected faces,
            // else the selected surface body.
            let by_faces = get(args, "faces").is_some()
                || (get(args, "body").is_none() && !s.selection.faces.is_empty());
            if by_faces {
                let (body, faces) = face_edit::faces_arg(s, args, false)?;
                (body, vec![], faces, SurfaceEditKind::Untrim)
            } else {
                let body = sheet_arg(s, args)?;
                (body, vec![], vec![], SurfaceEditKind::Untrim)
            }
        }
        "surface.fill" => (sheet_arg(s, args)?, vec![], vec![], SurfaceEditKind::Fill),
        other => return Err(ApiError::UnknownCommand(other.to_string())),
    };
    surface::body_exists(s, body)?;
    if let SurfaceEditKind::Trim {
        tool: TrimToolDef::Body(b),
        ..
    } = &kind
    {
        surface::body_exists(s, b.0)?;
    }
    let id = s.document.add_surface_edit(SurfaceEditFeature {
        body: BodyRef(body),
        edges,
        faces,
        kind,
    });
    finish_feature(s, id)
}

/// The kind of a Ruled surface from `distance`, `type` and `direction`.
fn ruled_kind(s: &Session, args: &Value) -> ApiResult<SurfaceEditKind> {
    let direction = get(args, "direction")
        .map(|v| construct::geom_of(s, v))
        .transpose()?;
    let mode = match str_opt(args, "type")? {
        None if direction.is_some() => "direction",
        None | Some("normal") => "normal",
        Some("tangent") => "tangent",
        Some("direction") => "direction",
        Some(t) => {
            return Err(ApiError::InvalidParam(format!(
                "unknown type '{t}' (normal | tangent | direction)"
            )));
        }
    };
    if mode == "direction" && direction.is_none() {
        return Err(ApiError::InvalidParam(
            "'direction': the axis, edge or plane the strips run along".into(),
        ));
    }
    Ok(SurfaceEditKind::Ruled {
        distance: expr_opt(args, "distance")?.unwrap_or_else(|| "5 mm".into()),
        mode: mode.into(),
        direction,
    })
}

/// Extend's `type`: tangent (along the face) or perpendicular.
fn extend_tangent(args: &Value, default: bool) -> ApiResult<bool> {
    match str_opt(args, "type")? {
        None => Ok(default),
        Some("tangent" | "natural") => Ok(true),
        Some("perpendicular") => Ok(false),
        Some(t) => Err(ApiError::InvalidParam(format!(
            "unknown type '{t}' (tangent | perpendicular)"
        ))),
    }
}

/// The edges: `edges` ('body/name'), else the selected edges; one body.
fn edges_arg(s: &Session, args: &Value) -> ApiResult<(BodyId, Vec<TopoName>)> {
    let refs: Vec<(BodyId, TopoName)> = match get(args, "edges") {
        Some(Value::Array(a)) => a
            .iter()
            .map(sketch_project::parse_topo_ref)
            .collect::<ApiResult<_>>()?,
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'edges' is a list of 'body/name' references".into(),
            ));
        }
        None => s.selection.edges.iter().map(|e| (e.body, e.name)).collect(),
    };
    let Some((body, _)) = refs.first().copied() else {
        return Err(ApiError::InvalidParam(
            "select edges first (or pass 'edges')".into(),
        ));
    };
    if refs.iter().any(|(b, _)| *b != body) {
        return Err(ApiError::InvalidParam(
            "pick edges of one body at a time".into(),
        ));
    }
    let mut names: Vec<TopoName> = Vec::with_capacity(refs.len());
    for (_, n) in refs {
        if !names.contains(&n) {
            names.push(n);
        }
    }
    Ok((body, names))
}

/// Is the body a surface body?
fn is_sheet(s: &Session, b: BodyId) -> bool {
    s.document.body(b).is_some_and(|b| b.is_sheet())
}

/// The surface body: `body`, else the selected surface body (else the only
/// selected body).
fn sheet_arg(s: &Session, args: &Value) -> ApiResult<BodyId> {
    if get(args, "body").is_some() {
        return Ok(bodies_or_selection(s, args, "body")?[0]);
    }
    s.selection
        .bodies
        .iter()
        .copied()
        .find(|b| is_sheet(s, *b))
        .or_else(|| s.selection.faces.first().map(|f| f.body))
        .or_else(|| s.selection.bodies.first().copied())
        .ok_or_else(|| ApiError::State("select a surface body first (or pass 'body')".into()))
}

/// Trim's surface body and tool: `tool` (a solid body) or `plane`, else
/// from the selection (a selected solid body, else a selected planar face).
fn trim_args(s: &Session, args: &Value) -> ApiResult<(BodyId, TrimToolDef)> {
    let body = sheet_arg(s, args)?;
    if let Some(t) = get(args, "tool") {
        let tool = parse_body_id(t)?;
        return Ok((body, TrimToolDef::Body(BodyRef(tool))));
    }
    if let Some(p) = get(args, "plane") {
        return Ok((body, TrimToolDef::Plane(construct::geom_of(s, p)?)));
    }
    if let Some(t) = s.selection.bodies.iter().copied().find(|b| *b != body) {
        return Ok((body, TrimToolDef::Body(BodyRef(t))));
    }
    if let Some(f) = s.selection.faces.iter().find(|f| f.body != body) {
        return Ok((
            body,
            TrimToolDef::Plane(cad_doc::GeomRef::Face {
                body: BodyRef(f.body),
                name: f.name,
            }),
        ));
    }
    Err(ApiError::InvalidParam(
        "'plane' or 'tool': the plane, planar face or solid to trim with".into(),
    ))
}

/// The references in `feature.edit` changes, parsed up front.
pub(super) struct Refs {
    edges: Option<(BodyId, Vec<TopoName>)>,
    direction: Option<cad_doc::GeomRef>,
    tool: Option<TrimToolDef>,
}

/// Parses the reference changes of a surface edit.
pub(super) fn ref_changes(s: &Session, changes: &Value) -> ApiResult<Refs> {
    Ok(Refs {
        edges: match get(changes, "edges") {
            Some(_) => Some(edges_arg(s, changes)?),
            None => None,
        },
        direction: get(changes, "direction")
            .map(|v| construct::geom_of(s, v))
            .transpose()?,
        tool: match (get(changes, "tool"), get(changes, "plane")) {
            (Some(t), _) => Some(TrimToolDef::Body(BodyRef(parse_body_id(t)?))),
            (None, Some(p)) => Some(TrimToolDef::Plane(construct::geom_of(s, p)?)),
            (None, None) => None,
        },
    })
}

/// Refuses `feature.edit` changes that name bodies the feature cannot see
/// (edges of a body that is not live before it, a missing trim tool), as
/// creating the feature does.
pub(super) fn check_refs(s: &Session, id: FeatureId, refs: &Refs) -> ApiResult<()> {
    if let Some((body, _)) = &refs.edges {
        surface::body_exists_before(s, id, *body)?;
    }
    if let Some(TrimToolDef::Body(b)) = &refs.tool {
        surface::body_exists_before(s, id, b.0)?;
    }
    Ok(())
}

/// Applies `feature.edit` changes to a surface edit.
pub(super) fn edit(se: &mut SurfaceEditFeature, refs: &Refs, changes: &Value) -> ApiResult<()> {
    if let Some((body, edges)) = &refs.edges {
        se.body = BodyRef(*body);
        se.edges = edges.clone();
    }
    match &mut se.kind {
        SurfaceEditKind::Ruled {
            distance,
            mode,
            direction,
        } => {
            if let Some(d) = expr_opt(changes, "distance")? {
                *distance = d;
            }
            if let Some(d) = &refs.direction {
                *direction = Some(d.clone());
            }
            match str_opt(changes, "type")? {
                None => {}
                Some(t @ ("normal" | "tangent" | "direction")) => *mode = t.into(),
                Some(t) => {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown type '{t}' (normal | tangent | direction)"
                    )));
                }
            }
        }
        SurfaceEditKind::Extend { distance, tangent } => {
            if let Some(d) = expr_opt(changes, "distance")? {
                *distance = d;
            }
            *tangent = extend_tangent(changes, *tangent)?;
        }
        SurfaceEditKind::Trim { tool, flip } => {
            if let Some(t) = &refs.tool {
                *tool = t.clone();
            }
            *flip = bool_opt(changes, "flip", *flip)?;
        }
        SurfaceEditKind::Untrim | SurfaceEditKind::Fill | SurfaceEditKind::DeleteFaces => {}
    }
    Ok(())
}

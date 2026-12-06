//! SOLID > CREATE > Create Base Feature and Derive (INSERT > Insert
//! Derive): bodies captured without history. A base feature holds the
//! selected bodies as they are now (their history no longer drives them);
//! Derive brings in the bodies of another DeuteriumCAD design.

use super::*;

/// `model.base_feature`: the bodies as they are, in a Base Feature that
/// replaces them.
pub(super) fn base_feature(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let bodies = bodies_or_selection(s, args, "bodies")?;
    let mut snap = Vec::with_capacity(bodies.len());
    let mut names = Vec::with_capacity(bodies.len());
    for b in &bodies {
        let body = s.document.body(*b).ok_or_else(|| {
            ApiError::State(format!("body {} does not exist", body_id_to_string(*b)))
        })?;
        snap.push((**body).clone());
        names.push(s.body_name(*b));
    }
    let fid = s.document.add_import("Base Feature", snap, vec![]);
    // The originals leave the model (a Remove each).
    for b in &bodies {
        s.document
            .add_boolean(BodyRef(*b), vec![], Operation::Cut, false);
    }
    let out = finish_feature(s, fid)?;
    // The captured bodies keep their names.
    for (i, name) in names.iter().enumerate() {
        let id = BodyId {
            feature: fid,
            index: i as u32,
        };
        if s.document.body(id).is_some() {
            s.document.rename_body(id, name);
        }
    }
    Ok(out)
}

/// `model.derive`: the visible bodies of a .cadt design, without history.
pub(super) fn derive(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let path = PathBuf::from(str_req(args, "path")?);
    let mut other = cad_io::load_document(&path)?;
    other.regenerate();
    let bodies: Vec<Body> = other
        .bodies()
        .iter()
        .filter(|(id, _)| !other.is_body_hidden(**id))
        .map(|(_, b)| (**b).clone())
        .collect();
    if bodies.is_empty() {
        return Err(ApiError::State(format!(
            "{} has no visible bodies to derive",
            path.display()
        )));
    }
    let fid = s
        .document
        .add_import(&path.display().to_string(), bodies, vec![]);
    finish_feature(s, fid)
}

/// `model.boundary_fill`: bodies from the cells the tools enclose.
pub(super) fn boundary_fill(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let tools: Vec<BodyRef> = bodies_or_selection(s, args, "tools")?
        .into_iter()
        .map(BodyRef)
        .collect();
    let planes: Vec<cad_doc::PlaneRef> = match get(args, "planes") {
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| plane_of(s, Some(v)))
            .collect::<ApiResult<_>>()?,
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'planes' is a list of planes (XY, a construction plane id, a face)".into(),
            ));
        }
        None => s
            .selection
            .features
            .iter()
            .filter(|f| {
                matches!(
                    s.document.feature(**f).map(|f| &f.kind),
                    Some(FeatureKind::Plane(_))
                )
            })
            .map(|f| cad_doc::PlaneRef::Plane(*f))
            .collect(),
    };
    let mut b = cad_doc::BoundaryFillFeature {
        tools,
        planes,
        cells: vec![],
        merge: false,
        remove_tools: false,
    };
    boundary_fill_edit(&mut b, args)?;
    let id = s.document.add_boundary_fill(b);
    finish_feature(s, id)
}

/// The cell choice and options, for creation and `feature.edit`.
pub(super) fn boundary_fill_edit(
    b: &mut cad_doc::BoundaryFillFeature,
    args: &Value,
) -> ApiResult<()> {
    match get(args, "cells") {
        None => {}
        Some(Value::Array(a)) => {
            b.cells = a
                .iter()
                .map(|v| {
                    v.as_u64()
                        .map(|n| n as u32)
                        .ok_or_else(|| ApiError::InvalidParam("cells are numbers from 1".into()))
                })
                .collect::<ApiResult<_>>()?;
        }
        Some(Value::String(t)) if t.trim().eq_ignore_ascii_case("all") || t.trim().is_empty() => {
            b.cells.clear()
        }
        Some(Value::String(t)) => {
            b.cells = t
                .split([',', ';', ' '])
                .filter(|p| !p.is_empty())
                .map(|p| {
                    p.trim()
                        .parse::<u32>()
                        .map_err(|_| ApiError::InvalidParam(format!("'{p}' is not a cell number")))
                })
                .collect::<ApiResult<_>>()?;
        }
        Some(Value::Number(n)) => b.cells = vec![n.as_u64().unwrap_or(0) as u32],
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'cells': numbers from 1, or \"all\"".into(),
            ));
        }
    }
    b.merge = bool_opt(args, "merge", b.merge)?;
    b.remove_tools = bool_opt(args, "remove_tools", b.remove_tools)?;
    Ok(())
}

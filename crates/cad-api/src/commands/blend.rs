//! SOLID > MODIFY > Fillet and Chamfer: constant-radius rounds and
//! constant-distance cuts of edges, each a `Blend` timeline feature on one
//! body (the geometry is `cad_model::blend`). A face stands for
//! all its edges, and Tangent Chain (on unless `tangent_chain: false`) takes
//! the edges that continue the picked ones smoothly, found again at every
//! regeneration. With `check: true` the command adds nothing and reports, per
//! edge, whether the size fits, the largest one that does and why a larger one
//! does not.

use super::*;
use cad_brep::TopoName;
use cad_doc::{BlendFeature, BlendKind};

/// The chamfer types.
const CHAMFER_TYPES: &str = "equal_distance | two_distances | distance_angle";

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let (body, edges) = edges_arg(s, args)?;
    between_two_faces(s.document.body(body).map(|b| &**b), &edges)?;
    let tangent_chain = bool_opt(args, "tangent_chain", true)?;
    let flip = bool_opt(args, "flip", false)?;
    let resolve_overlaps = bool_opt(args, "resolve_overlaps", false)?;
    let mut deform_beyond_limit = bool_opt(args, "deform_beyond_limit", false)?;
    let auto_limit = bool_opt(args, "auto_limit", true)? || deform_beyond_limit;
    let kind = match name {
        "model.fillet" => BlendKind::Fillet {
            radius: expr_req(args, "radius")?,
            length2: fillet_length2(args)?,
            chord: bool_opt(args, "chord", false)?,
            radii: radii_arg(args)?.unwrap_or_default(),
            smooth: match str_opt(args, "transition")? {
                None | Some("linear") => false,
                Some("smooth") => true,
                Some(t) => {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown transition '{t}' (linear | smooth)"
                    )));
                }
            },
        },
        "model.chamfer" => {
            let distance = expr_req(args, "distance")?;
            let distance2 = expr_opt(args, "distance2")?;
            let angle = expr_opt(args, "angle")?;
            match str_opt(args, "type")? {
                None | Some("equal_distance") => BlendKind::Chamfer {
                    distance,
                    distance2: None,
                    angle: None,
                },
                Some("two_distances") => BlendKind::Chamfer {
                    distance,
                    distance2: Some(distance2.ok_or_else(|| {
                        ApiError::InvalidParam("two_distances needs 'distance2'".into())
                    })?),
                    angle: None,
                },
                Some("distance_angle") => BlendKind::Chamfer {
                    distance,
                    distance2: None,
                    angle: Some(angle.unwrap_or_else(|| "45 deg".to_string())),
                },
                Some(t) => {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown chamfer type '{t}' ({CHAMFER_TYPES})"
                    )));
                }
            }
        }
        other => return Err(ApiError::UnknownCommand(other.to_string())),
    };
    validate_fillet_kind(&kind)?;
    if matches!(
        kind,
        BlendKind::Fillet {
            length2: Some(_),
            ..
        }
    ) {
        deform_beyond_limit = false;
    }
    let limit_seed = {
        let env = cad_doc::expr::map_env(s.document.parameter_values());
        let initial_size = match &kind {
            BlendKind::Fillet { radius, .. } => radius,
            BlendKind::Chamfer { distance, .. } => distance,
        };
        cad_doc::eval_expr(initial_size, &env)
            .ok()
            .map(|v| v.value)
            .filter(|v| v.is_finite() && *v > 0.0)
    };
    let feature = BlendFeature {
        body: BodyRef(body),
        edges,
        kind,
        tangent_chain,
        flip,
        resolve_overlaps,
        auto_limit,
        deform_beyond_limit,
        limit_seed,
    };
    if bool_opt(args, "check", false)? {
        return check(s, &feature);
    }
    let id = s.document.add_blend(feature);
    finish_feature(s, id)
}

/// The diagnostics of a blend on the body as it is now: nothing is
/// added.
fn check(s: &Session, f: &BlendFeature) -> ApiResult<Value> {
    let body = s
        .document
        .body(f.body.0)
        .map(|b| &**b)
        .ok_or_else(|| ApiError::InvalidParam("the body is gone".into()))?;
    let env = cad_doc::expr::map_env(s.document.parameter_values());
    let length = |text: &str| -> ApiResult<f64> {
        let v = cad_doc::eval_expr(text, &env)
            .map_err(|e| ApiError::InvalidParam(format!("'{text}': {e}")))?;
        if v.unit == cad_doc::Unit::Angle {
            return Err(ApiError::InvalidParam(format!("'{text}' is an angle")));
        }
        if v.value <= 0.0 {
            return Err(ApiError::InvalidParam(format!("'{text}' must be positive")));
        }
        Ok(v.value)
    };
    let blend = match &f.kind {
        BlendKind::Fillet {
            radius,
            length2,
            chord,
            radii,
            smooth,
        } => {
            if let Some(second) = length2 {
                cad_model::Blend::FilletTwoLengths(length(radius)?, length(second)?)
            } else if *chord {
                cad_model::Blend::FilletChord(length(radius)?)
            } else if radii.is_empty() {
                cad_model::Blend::Fillet(length(radius)?)
            } else {
                let mut stops = Vec::with_capacity(radii.len());
                for s in radii {
                    stops.push((s.position, length(&s.radius)?));
                }
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                cad_model::Blend::FilletVariable {
                    radii: stops,
                    smooth: *smooth,
                }
            }
        }
        BlendKind::Chamfer {
            distance,
            distance2,
            angle,
        } => {
            let d1 = length(distance)?;
            if let Some(a) = angle {
                let v = cad_doc::eval_expr(a, &env)
                    .map_err(|e| ApiError::InvalidParam(format!("'{a}': {e}")))?;
                let rad = match v.unit {
                    cad_doc::Unit::Angle => v.value,
                    cad_doc::Unit::None => v.value.to_radians(),
                    cad_doc::Unit::Length => {
                        return Err(ApiError::InvalidParam(format!("'{a}' is a length")));
                    }
                };
                cad_model::Blend::ChamferAngle(d1, rad)
            } else {
                let d2 = match distance2 {
                    Some(d) => length(d)?,
                    None => d1,
                };
                cad_model::Blend::Chamfer(d1, d2)
            }
        }
    };
    let mut ids = Vec::with_capacity(f.edges.len());
    for n in &f.edges {
        ids.push(
            body.edge_by_name(*n)
                .ok_or_else(|| ApiError::InvalidParam(format!("edge {n} is gone")))?,
        );
    }
    let opts = cad_model::BlendOptions {
        tangent_chain: f.tangent_chain,
        flip: f.flip,
        resolve_overlaps: f.resolve_overlaps,
        auto_limit: f.auto_limit,
        deform_beyond_limit: f.deform_beyond_limit,
        limit_seed: f.limit_seed,
        ..Default::default()
    };
    let chains: Vec<Vec<String>> = cad_model::blend_chains(body, &ids, f.tangent_chain)
        .iter()
        .map(|c| {
            c.edges
                .iter()
                .map(|&(e, _)| body.edges[e].name.to_string())
                .collect()
        })
        .collect();
    let reports = cad_model::blend_check(body, &ids, blend.clone(), &opts);
    // `fits` is about the requested size as requested: the per-edge limits,
    // or with Resolve Overlaps the whole selection built at that size.
    // Auto Limit and Deform Beyond Limit only say what a request that does
    // not fit would become (`applied_size`, `deformed`); they never turn a
    // request that does not fit into `fits: true`.
    let strict = cad_model::BlendOptions {
        auto_limit: false,
        deform_beyond_limit: false,
        ..opts
    };
    let (fits, mut resolution_error) = if f.resolve_overlaps {
        match cad_model::blend_adaptive(body, &ids, blend.clone(), &strict, u32::MAX) {
            Ok(_) => (true, None),
            Err(e) => (false, Some(e.to_string())),
        }
    } else {
        // Each edge judged on its own, else the selection built as a whole:
        // a chain can hold where an edge alone would not (rounds mitred
        // over a corner arc tighter than the radius).
        let whole =
            || cad_model::blend_adaptive(body, &ids, blend.clone(), &strict, u32::MAX).is_ok();
        (reports.iter().all(|r| r.fits) || whole(), None)
    };
    let (applied_size, deformed) = if fits {
        (Some(blend.size()), false)
    } else if f.auto_limit || f.deform_beyond_limit {
        match cad_model::blend_adaptive(body, &ids, blend.clone(), &opts, u32::MAX) {
            Ok(r) => (Some(r.applied_size), r.deformed),
            Err(e) => {
                resolution_error = Some(e.to_string());
                (None, false)
            }
        }
    } else {
        (None, false)
    };
    let what = match blend {
        cad_model::Blend::Fillet(_) | cad_model::Blend::FilletVariable { .. } => "max_radius",
        cad_model::Blend::FilletChord(_) => "max_chord",
        _ => "max_distance",
    };
    let edges: Vec<Value> = reports
        .iter()
        .map(|r| {
            json!({
                "edge": r.edge.to_string(),
                "size": r.size,
                "fits": r.fits,
                what: r.max,
                "reason": r.reason.map(|x| x.key()),
                "message": r.message,
            })
        })
        .collect();
    Ok(json!({
        "check": true,
        "fits": fits,
        "resolve_overlaps": f.resolve_overlaps,
        "auto_limit": f.auto_limit,
        "applied_size": applied_size,
        "deformed": deformed,
        "resolution_error": resolution_error,
        "edges": edges,
        "chains": chains,
    }))
}

/// The `radii` of a variable fillet: a list of `[position, radius]`
/// (position 0 to 1 along the chain, the radius an expression), or the
/// text `pos: radius, pos: radius` as the dialog takes it; an empty list
/// or text means a constant radius.
fn radii_arg(args: &Value) -> ApiResult<Option<Vec<cad_doc::RadiusStop>>> {
    let bad = || ApiError::InvalidParam("'radii' is a list of [position, radius]".into());
    let stop = |p: f64, r: String| -> ApiResult<cad_doc::RadiusStop> {
        if !(0.0..=1.0).contains(&p) {
            return Err(ApiError::InvalidParam(format!(
                "a radius position must be between 0 and 1, not {p}"
            )));
        }
        if r.trim().is_empty() {
            return Err(bad());
        }
        Ok(cad_doc::RadiusStop {
            position: p,
            radius: r,
        })
    };
    match get(args, "radii") {
        None => Ok(None),
        Some(Value::Array(a)) => {
            let mut out = Vec::with_capacity(a.len());
            for item in a {
                let Value::Array(pair) = item else {
                    return Err(bad());
                };
                let [p, r] = pair.as_slice() else {
                    return Err(bad());
                };
                let p = p.as_f64().ok_or_else(bad)?;
                let r = match r {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    _ => return Err(bad()),
                };
                out.push(stop(p, r)?);
            }
            Ok(Some(out))
        }
        Some(Value::String(text)) => {
            let mut out = Vec::new();
            for part in text.split([',', ';']) {
                let part = part.trim();
                if part.is_empty() {
                    continue;
                }
                let (p, r) = part.split_once([':', '=']).ok_or_else(bad)?;
                let p: f64 = p.trim().parse().map_err(|_| bad())?;
                out.push(stop(p, r.trim().to_string())?);
            }
            Ok(Some(out))
        }
        Some(_) => Err(bad()),
    }
}

/// Refuses open edges: an edge with one face (along the boundary of a
/// surface body) has nothing to round or cut, and the blend would only
/// stay in the timeline as a failed feature.
pub(super) fn between_two_faces(
    body: Option<&cad_brep::Body>,
    edges: &[TopoName],
) -> ApiResult<()> {
    let Some(b) = body else {
        return Ok(());
    };
    let open = edges.iter().any(|n| {
        b.edge_by_name(*n)
            .is_some_and(|e| !b.edges[e].degenerate && b.edges[e].coedges.len() < 2)
    });
    if open {
        return Err(ApiError::InvalidParam(
            "pick edges between two faces (an open edge of a surface has one)".into(),
        ));
    }
    Ok(())
}

/// The edges: `edges` ('body/name'), else the selected edges; and every
/// edge of the faces in `faces` (else of the selected faces, when neither
/// list is given).
fn edges_arg(s: &Session, args: &Value) -> ApiResult<(BodyId, Vec<TopoName>)> {
    let named = get(args, "edges").is_some() || get(args, "faces").is_some();
    let mut refs: Vec<(BodyId, TopoName)> = match get(args, "edges") {
        Some(Value::Array(a)) => a
            .iter()
            .map(sketch_project::parse_topo_ref)
            .collect::<ApiResult<_>>()?,
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'edges' is a list of 'body/name' references".into(),
            ));
        }
        None if named => vec![],
        None => s.selection.edges.iter().map(|e| (e.body, e.name)).collect(),
    };
    let faces: Vec<(BodyId, TopoName)> = match get(args, "faces") {
        Some(Value::Array(a)) => a
            .iter()
            .map(sketch_project::parse_topo_ref)
            .collect::<ApiResult<_>>()?,
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'faces' is a list of 'body/name' references".into(),
            ));
        }
        None if named => vec![],
        None => s.selection.faces.iter().map(|f| (f.body, f.name)).collect(),
    };
    for (b, n) in faces {
        let body = s
            .document
            .body(b)
            .ok_or_else(|| ApiError::InvalidParam(format!("no body {}", body_id_to_string(b))))?;
        let f = body.face_by_name(n).ok_or_else(|| {
            ApiError::InvalidParam(format!(
                "{} has no face {}",
                body_id_to_string(b),
                name_to_string(n)
            ))
        })?;
        for e in body.face_edges(f) {
            let edge = &body.edges[e];
            // A face's open (boundary) and collapsed edges have nothing to
            // round.
            if !edge.degenerate && edge.coedges.len() == 2 {
                refs.push((b, edge.name));
            }
        }
    }
    let Some((body, _)) = refs.first().copied() else {
        return Err(ApiError::InvalidParam("select edges to blend".into()));
    };
    if refs.iter().any(|(b, _)| *b != body) {
        return Err(ApiError::InvalidParam(
            "blend edges of one body at a time".into(),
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

/// Applies `feature.edit` changes to a fillet or chamfer.
pub(super) fn edit(b: &mut BlendFeature, changes: &Value) -> ApiResult<()> {
    if get(changes, "edges").is_some() {
        let (body, edges) = edges_arg_only(changes)?;
        b.body = BodyRef(body);
        b.edges = edges;
    }
    if get(changes, "tangent_chain").is_some() {
        b.tangent_chain = bool_opt(changes, "tangent_chain", b.tangent_chain)?;
    }
    if get(changes, "flip").is_some() {
        b.flip = bool_opt(changes, "flip", b.flip)?;
    }
    if get(changes, "resolve_overlaps").is_some() {
        b.resolve_overlaps = bool_opt(changes, "resolve_overlaps", b.resolve_overlaps)?;
    }
    if get(changes, "auto_limit").is_some() {
        b.auto_limit = bool_opt(changes, "auto_limit", b.auto_limit)?;
        if !b.auto_limit {
            b.deform_beyond_limit = false;
        }
    }
    if get(changes, "deform_beyond_limit").is_some() {
        b.deform_beyond_limit = bool_opt(changes, "deform_beyond_limit", b.deform_beyond_limit)?;
        if b.deform_beyond_limit {
            b.auto_limit = true;
        }
    }
    match &mut b.kind {
        BlendKind::Fillet {
            radius,
            length2,
            chord,
            radii,
            smooth,
        } => {
            if let Some(r) = expr_opt(changes, "radius")? {
                *radius = r;
            }
            match str_opt(changes, "type")? {
                Some("radius") => *length2 = None,
                Some("two_lengths") => {
                    *length2 = Some(
                        expr_opt(changes, "length2")?
                            .unwrap_or_else(|| length2.clone().unwrap_or_else(|| radius.clone())),
                    );
                    *chord = false;
                    radii.clear();
                    b.deform_beyond_limit = false;
                }
                None => {
                    if let Some(second) = expr_opt(changes, "length2")? {
                        *length2 = Some(second);
                    }
                }
                Some(t) => {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown fillet type '{t}' (radius | two_lengths)"
                    )));
                }
            }
            if get(changes, "chord").is_some() {
                *chord = bool_opt(changes, "chord", *chord)?;
            }
            if let Some(stops) = radii_arg(changes)? {
                *radii = stops;
            }
            match str_opt(changes, "transition")? {
                None => {}
                Some("linear") => *smooth = false,
                Some("smooth") => *smooth = true,
                Some(t) => {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown transition '{t}' (linear | smooth)"
                    )));
                }
            }
        }
        BlendKind::Chamfer {
            distance,
            distance2,
            angle,
        } => {
            if let Some(d) = expr_opt(changes, "distance")? {
                *distance = d;
            }
            let ty = str_opt(changes, "type")?;
            match ty {
                Some("equal_distance") => {
                    *distance2 = None;
                    *angle = None;
                }
                Some("two_distances") => {
                    *angle = None;
                    if distance2.is_none() {
                        // Switching to two distances: the second starts
                        // equal to the first.
                        *distance2 = Some(distance.clone());
                    }
                }
                Some("distance_angle") => {
                    *distance2 = None;
                    if angle.is_none() {
                        *angle = Some("45 deg".to_string());
                    }
                }
                None => {}
                Some(t) => {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown chamfer type '{t}' ({CHAMFER_TYPES})"
                    )));
                }
            }
            // A second distance or an angle given without a type selects
            // that type (as the dialog's value boxes do); with a type they
            // apply only when they belong to it.
            let d2 = expr_opt(changes, "distance2")?;
            let a = expr_opt(changes, "angle")?;
            match ty {
                Some("equal_distance") => {}
                Some("two_distances") => {
                    if let Some(d) = d2 {
                        *distance2 = Some(d);
                    }
                }
                Some("distance_angle") => {
                    if let Some(a) = a {
                        *angle = Some(a);
                    }
                }
                _ => {
                    if let Some(a) = a {
                        *angle = Some(a);
                        *distance2 = None;
                    } else if let Some(d) = d2 {
                        *distance2 = Some(d);
                        *angle = None;
                    }
                }
            }
        }
    }
    if matches!(
        b.kind,
        BlendKind::Fillet {
            length2: Some(_),
            ..
        }
    ) {
        b.deform_beyond_limit = false;
    }
    validate_fillet_kind(&b.kind)
}

fn fillet_length2(args: &Value) -> ApiResult<Option<String>> {
    match str_opt(args, "type")? {
        Some("radius") => Ok(None),
        Some("two_lengths") => Ok(Some(expr_req(args, "length2")?)),
        None if bool_opt(args, "two_lengths", false)? => Ok(Some(expr_req(args, "length2")?)),
        None if get(args, "two_lengths").is_some() => Ok(None),
        None => expr_opt(args, "length2"),
        Some(t) => Err(ApiError::InvalidParam(format!(
            "unknown fillet type '{t}' (radius | two_lengths)"
        ))),
    }
}

fn validate_fillet_kind(kind: &BlendKind) -> ApiResult<()> {
    if let BlendKind::Fillet {
        length2: Some(_),
        chord,
        radii,
        ..
    } = kind
        && (*chord || !radii.is_empty())
    {
        return Err(ApiError::InvalidParam(
            "two-length fillets cannot also use chord or variable radius".into(),
        ));
    }
    Ok(())
}

pub(super) fn edges_arg_only(changes: &Value) -> ApiResult<(BodyId, Vec<TopoName>)> {
    let Some(Value::Array(a)) = get(changes, "edges") else {
        return Err(ApiError::InvalidParam(
            "'edges' is a list of 'body/name' references".into(),
        ));
    };
    let refs: Vec<(BodyId, TopoName)> = a
        .iter()
        .map(sketch_project::parse_topo_ref)
        .collect::<ApiResult<_>>()?;
    let Some((body, _)) = refs.first().copied() else {
        return Err(ApiError::InvalidParam("'edges' is empty".into()));
    };
    if refs.iter().any(|(b, _)| *b != body) {
        return Err(ApiError::InvalidParam(
            "blend edges of one body at a time".into(),
        ));
    }
    Ok((body, refs.into_iter().map(|(_, n)| n).collect()))
}

/// Refuses `feature.edit` changes that name open edges (one face) of the
/// body as it is before the feature, as creating the blend does.
pub(super) fn check_edit(s: &Session, id: FeatureId, changes: &Value) -> ApiResult<()> {
    if get(changes, "edges").is_none() {
        return Ok(());
    }
    let (body, edges) = edges_arg_only(changes)?;
    let before = surface::body_before(s, id, body);
    between_two_faces(before.as_deref(), &edges)
}

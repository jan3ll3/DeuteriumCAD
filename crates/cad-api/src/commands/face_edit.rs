//! SOLID > MODIFY > Press Pull, Offset Face, Shell, Draft and Replace Face:
//! faces of a solid changed in place, each a `FaceEdit` timeline feature
//! (the geometry is `cad_model::tweak`).

use super::*;
use cad_brep::TopoName;
use cad_doc::{FaceEditFeature, FaceEditKind, GeomRef};

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    if name == "model.press_pull" {
        return press_pull(s, args);
    }
    let shell = matches!(
        name,
        "model.shell" | "model.split_face" | "model.silhouette_split"
    );
    let (body, faces) = faces_arg(s, args, shell)?;
    if matches!(name, "model.offset_face" | "model.draft") {
        faces_of_a_solid(s.document.body(body).map(|b| &**b))?;
    }
    let kind = match name {
        "model.offset_face" => FaceEditKind::Offset {
            distance: expr_req(args, "distance")?,
        },
        "model.shell" => FaceEditKind::Shell {
            thickness: expr_req(args, "thickness")?,
            outside: match str_opt(args, "direction")? {
                None | Some("inside") => false,
                Some("outside") => true,
                Some(d) => {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown direction '{d}' (inside | outside)"
                    )));
                }
            },
        },
        "model.draft" => FaceEditKind::Draft {
            angle: expr_req(args, "angle")?,
            neutral: match get(args, "neutral") {
                Some(v) => construct::geom_of(s, v)?,
                None => construct::geom_of(s, &json!("XY"))?,
            },
            flip: bool_opt(args, "flip", false)?,
        },
        "model.replace_face" => FaceEditKind::Replace {
            target: match get(args, "target") {
                Some(v) => construct::geom_of(s, v)?,
                None => {
                    return Err(ApiError::InvalidParam(
                        "'target': the face or plane to replace with".into(),
                    ));
                }
            },
        },
        "model.emboss" => FaceEditKind::Emboss {
            sketch: match feature_opt(args, "sketch")? {
                Some(f) => f,
                None => s
                    .selection
                    .features
                    .iter()
                    .copied()
                    .find(|f| {
                        matches!(
                            s.document.feature(*f).map(|f| &f.kind),
                            Some(FeatureKind::Sketch(_))
                        )
                    })
                    .or(s.active_sketch)
                    .ok_or_else(|| {
                        ApiError::InvalidParam(
                            "select the sketch with the profiles or text (or pass 'sketch')".into(),
                        )
                    })?,
            },
            profiles: profiles_of(args)?,
            depth: expr_opt(args, "depth")?.unwrap_or_else(|| "1 mm".into()),
            deboss: match str_opt(args, "type")? {
                None | Some("emboss") => false,
                Some("deboss") => true,
                Some(t) => {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown type '{t}' (emboss | deboss)"
                    )));
                }
            },
        },
        "model.silhouette_split" => FaceEditKind::Silhouette {
            view: construct::geom_of(s, get(args, "direction").unwrap_or(&json!("Z")))?,
        },
        "model.split_face" => FaceEditKind::Split {
            tool: match get(args, "line").or_else(|| get(args, "plane")) {
                Some(v) => construct::geom_of(s, v)?,
                None => {
                    return Err(ApiError::InvalidParam(
                        "'plane': the splitting plane or planar face (or 'line')".into(),
                    ));
                }
            },
            offset: split_value(args, "offset")?.flatten(),
            angle: split_value(args, "angle")?.flatten(),
        },
        other => return Err(ApiError::UnknownCommand(other.to_string())),
    };
    let id = s.document.add_face_edit(FaceEditFeature {
        body: BodyRef(body),
        faces,
        kind,
    });
    finish_feature(s, id)
}

/// Refuses faces of a surface body for Offset Face and Draft (and Press
/// Pull on faces): they move faces of solids, and on a surface's faces
/// the feature would only stay in the timeline as a failed one.
pub(super) fn faces_of_a_solid(body: Option<&cad_brep::Body>) -> ApiResult<()> {
    if body.is_some_and(|b| b.is_sheet()) {
        return Err(ApiError::InvalidParam(
            "the face is on a surface body; use SURFACE > Offset (surface.offset) for a copy \
             at a distance or Thicken (surface.thicken) for a solid"
                .into(),
        ));
    }
    Ok(())
}

/// Press Pull, where the selection decides: faces are offset, edges
/// filleted, a sketch's profiles extruded, by `distance`.
fn press_pull(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let distance = expr_req(args, "distance")?;
    let has = |key: &str| get(args, key).is_some();
    if has("faces") || (!has("edges") && !s.selection.faces.is_empty()) {
        let mut a = args.clone();
        a["distance"] = json!(distance);
        return run(s, "model.offset_face", &a);
    }
    if has("edges") || !s.selection.edges.is_empty() {
        // A fillet of the distance (negative pulls are not edges' business).
        let radius = distance.trim_start_matches('-').to_string();
        let mut a = json!({"radius": radius});
        if let Some(e) = get(args, "edges") {
            a["edges"] = e.clone();
        }
        return blend::run(s, "model.fillet", &a);
    }
    if s.active_sketch.is_some() || !s.selection.features.is_empty() {
        let mut a = args.clone();
        a["distance"] = json!(distance);
        return execute(s, "model.extrude", &a);
    }
    Err(ApiError::InvalidParam(
        "select faces, edges or a sketch to press pull".into(),
    ))
}

/// The faces: `faces` ('body/name'), else the selected faces; Shell also
/// takes a body with no faces (a closed hollow).
pub(super) fn faces_arg(
    s: &Session,
    args: &Value,
    shell: bool,
) -> ApiResult<(BodyId, Vec<TopoName>)> {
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
    if let Some((body, _)) = refs.first().copied() {
        if refs.iter().any(|(b, _)| *b != body) {
            return Err(ApiError::InvalidParam(
                "pick faces of one body at a time".into(),
            ));
        }
        let mut names: Vec<TopoName> = Vec::with_capacity(refs.len());
        for (_, n) in refs {
            if !names.contains(&n) {
                names.push(n);
            }
        }
        return Ok((body, names));
    }
    if shell {
        let bodies = bodies_or_selection(s, args, "body")?;
        return Ok((bodies[0], vec![]));
    }
    Err(ApiError::InvalidParam(
        "select faces first (or pass 'faces')".into(),
    ))
}

/// The references in `feature.edit` changes, parsed up front.
pub(super) struct Refs {
    faces: Option<(BodyId, Vec<TopoName>)>,
    neutral: Option<GeomRef>,
    target: Option<GeomRef>,
    tool: Option<GeomRef>,
    view: Option<GeomRef>,
}

/// Parses the reference changes of a face edit.
pub(super) fn ref_changes(s: &Session, changes: &Value, silhouette: bool) -> ApiResult<Refs> {
    Ok(Refs {
        faces: match get(changes, "faces") {
            Some(_) => Some(faces_arg(s, changes, true)?),
            None => None,
        },
        neutral: get(changes, "neutral")
            .map(|v| construct::geom_of(s, v))
            .transpose()?,
        target: get(changes, "target")
            .map(|v| construct::geom_of(s, v))
            .transpose()?,
        tool: get(changes, "tool")
            .or_else(|| get(changes, "line"))
            .or_else(|| get(changes, "plane"))
            .map(|v| construct::geom_of(s, v))
            .transpose()?,
        // Shell's 'direction' is inside | outside.
        view: get(changes, "direction")
            .filter(|_| silhouette)
            .map(|v| construct::geom_of(s, v))
            .transpose()?,
    })
}

/// Refuses `feature.edit` changes that move an Offset Face or Draft onto
/// faces of a surface body (as it is before the feature), as creating one
/// does.
pub(super) fn check_refs(
    s: &Session,
    id: FeatureId,
    fe: &FaceEditFeature,
    refs: &Refs,
) -> ApiResult<()> {
    let moves = matches!(
        fe.kind,
        FaceEditKind::Offset { .. } | FaceEditKind::Draft { .. }
    );
    match &refs.faces {
        Some((body, _)) if moves => faces_of_a_solid(surface::body_before(s, id, *body).as_deref()),
        _ => Ok(()),
    }
}

/// Applies `feature.edit` changes to a face edit.
pub(super) fn edit(fe: &mut FaceEditFeature, refs: &Refs, changes: &Value) -> ApiResult<()> {
    if let Some((body, faces)) = &refs.faces {
        fe.body = BodyRef(*body);
        fe.faces = faces.clone();
    }
    match &mut fe.kind {
        FaceEditKind::Offset { distance } => {
            if let Some(d) = expr_opt(changes, "distance")? {
                *distance = d;
            }
        }
        FaceEditKind::Shell { thickness, outside } => {
            if let Some(t) = expr_opt(changes, "thickness")? {
                *thickness = t;
            }
            match str_opt(changes, "direction")? {
                None => {}
                Some("inside") => *outside = false,
                Some("outside") => *outside = true,
                Some(d) => {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown direction '{d}' (inside | outside)"
                    )));
                }
            }
        }
        FaceEditKind::Draft {
            angle,
            neutral,
            flip,
        } => {
            if let Some(a) = expr_opt(changes, "angle")? {
                *angle = a;
            }
            if let Some(n) = &refs.neutral {
                *neutral = n.clone();
            }
            *flip = bool_opt(changes, "flip", *flip)?;
        }
        FaceEditKind::Replace { target } => {
            if let Some(t) = &refs.target {
                *target = t.clone();
            }
        }
        FaceEditKind::Split {
            tool,
            offset,
            angle,
        } => {
            if let Some(t) = &refs.tool {
                *tool = t.clone();
            }
            if let Some(v) = split_value(changes, "offset")? {
                *offset = v;
            }
            if let Some(v) = split_value(changes, "angle")? {
                *angle = v;
            }
        }
        FaceEditKind::Emboss { depth, deboss, .. } => {
            if let Some(d) = expr_opt(changes, "depth")? {
                *depth = d;
            }
            match str_opt(changes, "type")? {
                None => {}
                Some("emboss") => *deboss = false,
                Some("deboss") => *deboss = true,
                Some(t) => {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown type '{t}' (emboss | deboss)"
                    )));
                }
            }
        }
        FaceEditKind::Silhouette { view } => {
            if let Some(v) = &refs.view {
                *view = v.clone();
            }
        }
    }
    Ok(())
}

/// `model.thread`: a cosmetic Thread feature on cylindrical faces.
pub(super) fn thread(s: &mut Session, args: &Value) -> ApiResult<Value> {
    if bool_opt(args, "modeled", false)? {
        return Err(ApiError::InvalidParam(
            "modelled threads are not available yet; threads are cosmetic".into(),
        ));
    }
    let (body, faces) = faces_arg(s, args, false)?;
    let mut t = cad_doc::ThreadFeature {
        body: BodyRef(body),
        faces,
        size: None,
        length: None,
        offset: "0 mm".into(),
    };
    thread_edit(&mut t, args)?;
    let id = s.document.add_thread(t);
    finish_feature(s, id)
}

/// The size, length and offset keys of a thread.
pub(super) fn thread_edit(t: &mut cad_doc::ThreadFeature, args: &Value) -> ApiResult<()> {
    match get(args, "size") {
        None => {}
        Some(Value::String(v)) if v.eq_ignore_ascii_case("auto") || v.is_empty() => t.size = None,
        Some(Value::String(v)) => {
            if cad_model::generators::iso_size(v).is_none() {
                return Err(ApiError::InvalidParam(format!(
                    "unknown thread '{v}' (M3 to M24, or auto)"
                )));
            }
            t.size = Some(v.trim().to_ascii_uppercase());
        }
        Some(_) => return Err(ApiError::InvalidParam("'size' is a thread like M6".into())),
    }
    match get(args, "full_length") {
        Some(Value::Bool(true)) => t.length = None,
        Some(Value::Bool(false)) if t.length.is_none() => t.length = Some("10 mm".into()),
        _ => {}
    }
    match get(args, "length") {
        Some(Value::String(v)) if v.eq_ignore_ascii_case("full") => t.length = None,
        Some(_) => t.length = expr_opt(args, "length")?,
        None => {}
    }
    if let Some(o) = expr_opt(args, "offset")? {
        t.offset = o;
    }
    Ok(())
}

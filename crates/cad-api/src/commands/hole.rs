//! SOLID > CREATE > Hole: simple, counterbore and countersink holes, to a
//! depth or through all, at a sketch's points or at points on a face; a
//! `Hole` timeline feature (`cad_model::hole` does the geometry).

use super::*;
use cad_doc::{HoleFeature, HoleHeadDef, HolePlacement, PlaneRef};

pub(super) fn run(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let placement = placement(s, args)?;
    let body = target_body(s, args, &placement)?;
    let mut h = HoleFeature {
        body: BodyRef(body),
        placement,
        diameter: expr_opt(args, "diameter")?.unwrap_or_else(|| "5 mm".into()),
        depth: Some("10 mm".into()),
        tip_angle: Some("118 deg".into()),
        head: HoleHeadDef::Simple,
        flip: false,
        tap: None,
    };
    apply(&mut h, args)?;
    let id = s.document.add_hole(h);
    finish_feature(s, id)
}

/// Where the holes go: `sketch` (its points, or `points` as entity ids),
/// else `face` with `points` ([x, y, z] each), else the selected sketch.
fn placement(s: &Session, args: &Value) -> ApiResult<HolePlacement> {
    if let Some(f) = get(args, "face") {
        let face = construct::geom_of(s, f)?;
        let points = match get(args, "points") {
            Some(Value::Array(a)) => a
                .iter()
                .map(|p| vec3_of(p, "points"))
                .collect::<ApiResult<Vec<_>>>()?,
            _ => {
                return Err(ApiError::InvalidParam(
                    "'points': the hole centres on the face, [[x, y, z], ...]".into(),
                ));
            }
        };
        return Ok(HolePlacement::Points { face, points });
    }
    let sketch = match get(args, "sketch") {
        Some(v) => feature_id_of(v, "sketch")?,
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
            .ok_or_else(|| {
                ApiError::InvalidParam(
                    "select a sketch with points or circles where the holes go (or pass \
                     'sketch', or 'face' and 'points')"
                        .into(),
                )
            })?,
    };
    let points = match get(args, "points") {
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| {
                v.as_u64()
                    .map(|n| cad_sketch::EntityId(n as u32))
                    .ok_or_else(|| ApiError::InvalidParam("sketch points are entity ids".into()))
            })
            .collect::<ApiResult<Vec<_>>>()?,
        _ => vec![],
    };
    Ok(HolePlacement::Sketch { sketch, points })
}

/// The body drilled: `body`, else the face's body, else the body the
/// sketch lies on, else the only (or the selected) body.
fn target_body(s: &Session, args: &Value, p: &HolePlacement) -> ApiResult<BodyId> {
    if get(args, "body").is_some() {
        return body_req(args, "body");
    }
    match p {
        HolePlacement::Points { face, .. } => {
            if let Some(b) = face.body_dep() {
                return Ok(b.0);
            }
        }
        HolePlacement::Sketch { sketch, points } => {
            if let Some(FeatureKind::Sketch(sk)) = s.document.feature(*sketch).map(|f| &f.kind)
                && let PlaneRef::Face { body, .. } = &sk.plane
            {
                return Ok(body.0);
            }
            // The visible body around the first hole position.
            if let Some(solved) = s.document.solved_sketch(*sketch) {
                let ids = if points.is_empty() {
                    cad_doc::sketch_hole_points(&solved.sketch)
                } else {
                    points.clone()
                };
                if let Some(p) = ids
                    .first()
                    .and_then(|id| solved.sketch.point(*id).ok())
                    .map(|p| solved.frame.uv_to_world(p))
                {
                    let hit = s.document.bodies().iter().find(|(id, b)| {
                        !s.document.is_body_hidden(**id) && b.bbox().contains(p, 1e-6)
                    });
                    if let Some((id, _)) = hit {
                        return Ok(*id);
                    }
                }
            }
        }
    }
    if let Some(b) = s.selection.bodies_or_owners().first() {
        return Ok(*b);
    }
    let bodies = s.document.bodies();
    match bodies.len() {
        1 => Ok(*bodies.keys().next().unwrap_or_else(|| unreachable!())),
        0 => Err(ApiError::State("no body to drill".into())),
        _ => Err(ApiError::InvalidParam(
            "select the body to drill (or pass 'body')".into(),
        )),
    }
}

/// The shape keys, for creation and `feature.edit`.
fn apply(h: &mut HoleFeature, args: &Value) -> ApiResult<()> {
    if let Some(d) = expr_opt(args, "diameter")? {
        h.diameter = d;
    }
    match str_opt(args, "extent")? {
        None => {}
        Some("through" | "all") => h.depth = None,
        Some("distance") => {
            if h.depth.is_none() {
                h.depth = Some("10 mm".into());
            }
        }
        Some(e) => {
            return Err(ApiError::InvalidParam(format!(
                "unknown extent '{e}' (distance | through)"
            )));
        }
    }
    if bool_opt(args, "through", false)? {
        h.depth = None;
    }
    if let Some(d) = expr_opt(args, "depth")? {
        h.depth = Some(d);
    }
    match get(args, "tip_angle") {
        Some(Value::String(t)) if t.eq_ignore_ascii_case("flat") => h.tip_angle = None,
        Some(Value::Number(n)) if n.as_f64() == Some(0.0) => h.tip_angle = None,
        Some(_) => h.tip_angle = expr_opt(args, "tip_angle")?,
        None => {}
    }
    match str_opt(args, "drill_point")? {
        None => {}
        Some("flat") => h.tip_angle = None,
        Some("angle") => {
            if h.tip_angle.is_none() {
                h.tip_angle = Some("118 deg".into());
            }
        }
        Some(p) => {
            return Err(ApiError::InvalidParam(format!(
                "unknown drill point '{p}' (flat | angle)"
            )));
        }
    }
    let cb_d = expr_opt(args, "cbore_diameter")?;
    let cb_t = expr_opt(args, "cbore_depth")?;
    let cs_d = expr_opt(args, "csk_diameter")?;
    let cs_a = expr_opt(args, "csk_angle")?;
    let kind = str_opt(args, "type")?;
    h.head = match (kind, &h.head) {
        (Some("simple"), _) => HoleHeadDef::Simple,
        (Some("counterbore"), HoleHeadDef::Counterbore { .. })
        | (None, HoleHeadDef::Counterbore { .. }) => {
            let HoleHeadDef::Counterbore { diameter, depth } = h.head.clone() else {
                unreachable!()
            };
            HoleHeadDef::Counterbore {
                diameter: cb_d.unwrap_or(diameter),
                depth: cb_t.unwrap_or(depth),
            }
        }
        (Some("counterbore"), _) => HoleHeadDef::Counterbore {
            diameter: cb_d.unwrap_or_else(|| "10 mm".into()),
            depth: cb_t.unwrap_or_else(|| "3 mm".into()),
        },
        (Some("countersink"), HoleHeadDef::Countersink { .. })
        | (None, HoleHeadDef::Countersink { .. }) => {
            let HoleHeadDef::Countersink { diameter, angle } = h.head.clone() else {
                unreachable!()
            };
            HoleHeadDef::Countersink {
                diameter: cs_d.unwrap_or(diameter),
                angle: cs_a.unwrap_or(angle),
            }
        }
        (Some("countersink"), _) => HoleHeadDef::Countersink {
            diameter: cs_d.unwrap_or_else(|| "10 mm".into()),
            angle: cs_a.unwrap_or_else(|| "90 deg".into()),
        },
        (None, HoleHeadDef::Simple) => HoleHeadDef::Simple,
        (Some(t), _) => {
            return Err(ApiError::InvalidParam(format!(
                "unknown hole type '{t}' (simple | counterbore | countersink)"
            )));
        }
    };
    h.flip = bool_opt(args, "flip", h.flip)?;
    match get(args, "tap") {
        None => {}
        Some(Value::Null) => h.tap = None,
        Some(Value::String(t)) if t.is_empty() || t.eq_ignore_ascii_case("none") => h.tap = None,
        Some(Value::String(t)) => {
            if cad_model::generators::iso_size(t).is_none() {
                return Err(ApiError::InvalidParam(format!(
                    "unknown thread '{t}' (M3 to M24)"
                )));
            }
            h.tap = Some(t.trim().to_ascii_uppercase());
        }
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'tap' is a thread size like M6".into(),
            ));
        }
    }
    Ok(())
}

/// The point-list changes of `feature.edit`, parsed up front.
pub(super) fn edit(h: &mut HoleFeature, changes: &Value) -> ApiResult<()> {
    if let Some(Value::Array(a)) = get(changes, "points") {
        match &mut h.placement {
            HolePlacement::Points { points, .. } => {
                *points = a
                    .iter()
                    .map(|p| vec3_of(p, "points"))
                    .collect::<ApiResult<Vec<_>>>()?;
            }
            HolePlacement::Sketch { points, .. } => {
                *points = a
                    .iter()
                    .filter_map(|v| v.as_u64().map(|n| cad_sketch::EntityId(n as u32)))
                    .collect();
            }
        }
    }
    apply(h, changes)
}

/// `model.rib` / `model.web`: thin walls from the lines of a sketch.
pub(super) fn thin(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let curves = surface::curves_arg(s, args)?;
    let body = match get(args, "body") {
        Some(_) => body_req(args, "body")?,
        None => thin_body(s, &curves)?,
    };
    let mut t = cad_doc::ThinFeature {
        body: BodyRef(body),
        web: name == "model.web",
        curves,
        thickness: "2 mm".into(),
        symmetric: true,
        flip_side: false,
        depth: None,
        flip: false,
        extend: true,
    };
    thin_edit(&mut t, args)?;
    let id = s.document.add_thin(t);
    finish_feature(s, id)
}

/// The body a rib or web joins: the one its sketch lies on, else the only
/// one, else the selected one, else the one around the lines.
fn thin_body(s: &Session, curves: &cad_doc::CurveSelection) -> ApiResult<BodyId> {
    if let Some(FeatureKind::Sketch(sk)) = s.document.feature(curves.sketch).map(|f| &f.kind)
        && let PlaneRef::Face { body, .. } = &sk.plane
    {
        return Ok(body.0);
    }
    let bodies = s.document.bodies();
    if bodies.len() == 1 {
        return Ok(*bodies.keys().next().unwrap_or_else(|| unreachable!()));
    }
    if let Some(b) = s.selection.bodies_or_owners().first() {
        return Ok(*b);
    }
    if let Some(solved) = s.document.solved_sketch(curves.sketch) {
        let sk = &solved.sketch;
        let ids: Vec<cad_sketch::EntityId> = if curves.curves.is_empty() {
            sk.entities
                .keys()
                .copied()
                .filter(|e| sk.is_curve(*e))
                .collect()
        } else {
            curves.curves.clone()
        };
        let p = ids.iter().find_map(|e| {
            let g = sk.curve(*e)?;
            Some(solved.frame.uv_to_world(g.curve.eval(g.interval.mid())))
        });
        if let Some(p) = p {
            let near = bodies
                .iter()
                .filter(|(id, _)| !s.document.is_body_hidden(**id))
                .min_by(|a, b| {
                    let d = |bb: cad_math::Aabb3| bb.center().distance(p);
                    d(a.1.bbox()).total_cmp(&d(b.1.bbox()))
                });
            if let Some((id, _)) = near {
                return Ok(*id);
            }
        }
    }
    Err(ApiError::State("no body for the wall to join".into()))
}

/// The shape keys of a rib or web, for creation and `feature.edit`.
pub(super) fn thin_edit(t: &mut cad_doc::ThinFeature, args: &Value) -> ApiResult<()> {
    if let Some(x) = expr_opt(args, "thickness")? {
        t.thickness = x;
    }
    match str_opt(args, "thickness_direction")? {
        None => {}
        Some("symmetric") => t.symmetric = true,
        Some("one_side") => t.symmetric = false,
        Some(d) => {
            return Err(ApiError::InvalidParam(format!(
                "unknown thickness direction '{d}' (symmetric | one_side)"
            )));
        }
    }
    t.flip_side = bool_opt(args, "flip_side", t.flip_side)?;
    match str_opt(args, "extent")? {
        None => {}
        Some("to_next") => t.depth = None,
        Some("depth") => {
            if t.depth.is_none() {
                t.depth = Some("5 mm".into());
            }
        }
        Some(e) => {
            return Err(ApiError::InvalidParam(format!(
                "unknown extent '{e}' (to_next | depth)"
            )));
        }
    }
    if let Some(d) = expr_opt(args, "depth")? {
        t.depth = Some(d);
    }
    t.flip = bool_opt(args, "flip", t.flip)?;
    t.extend = bool_opt(args, "extend", t.extend)?;
    Ok(())
}

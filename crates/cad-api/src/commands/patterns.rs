//! Advanced patterns: along a path of sketch curves, and variable patterns
//! whose instances are placed by expressions in `i` and `n`.

use super::*;

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let bodies: Vec<BodyRef> = bodies_or_selection(s, args, "bodies")?
        .into_iter()
        .map(BodyRef)
        .collect();
    let join = bool_opt(args, "join", false)?;
    let feature = match name {
        "model.pattern_path" => {
            // A sketch id (a number or a string) or {sketch, curves}, as
            // the sweep and pipe paths take it.
            req(args, "path")?;
            let path = surface::path_arg(args)?.ok_or_else(|| {
                ApiError::InvalidParam("'path' is a sketch id or {sketch, curves}".into())
            })?;
            TransformFeature::PatternPath {
                bodies,
                path,
                count: expr_opt(args, "count")?.unwrap_or_else(|| "5".into()),
                spacing: expr_opt(args, "spacing")?.unwrap_or_default(),
                aligned: bool_opt(args, "aligned", true)?,
                join,
            }
        }
        "model.pattern_variable" => {
            let t = match get(args, "translation") {
                Some(Value::Array(a)) if a.len() == 3 => [
                    expr_of(&a[0], "translation")?,
                    expr_of(&a[1], "translation")?,
                    expr_of(&a[2], "translation")?,
                ],
                Some(_) => {
                    return Err(ApiError::InvalidParam(
                        "'translation' is three expressions [x, y, z] in i and n".into(),
                    ));
                }
                None => ["0".into(), "0".into(), "0".into()],
            };
            TransformFeature::PatternVariable {
                bodies,
                count: expr_req(args, "count")?,
                translation: t,
                axis_origin: vec3_opt(args, "axis_origin")?.unwrap_or(Vec3::ZERO),
                axis: vec3_opt(args, "axis")?.unwrap_or(Vec3::Z),
                angle: expr_opt(args, "angle")?.unwrap_or_else(|| "0".into()),
                scale: expr_opt(args, "scale")?.unwrap_or_else(|| "1".into()),
                join,
            }
        }
        other => return Err(ApiError::UnknownCommand(other.to_string())),
    };
    let id = s.document.add_transform(feature);
    finish_feature(s, id)
}

/// Applies `feature.edit` changes to the advanced patterns.
pub(super) fn edit(t: &mut TransformFeature, changes: &Value) -> ApiResult<()> {
    let set = |slot: &mut String, key: &str| -> ApiResult<()> {
        if let Some(e) = expr_opt(changes, key)? {
            *slot = e;
        }
        Ok(())
    };
    match t {
        TransformFeature::PatternPath {
            count,
            spacing,
            aligned,
            join,
            ..
        } => {
            set(count, "count")?;
            if let Some(v) = get(changes, "spacing") {
                *spacing = match v {
                    Value::String(x) if x.trim().is_empty() => String::new(),
                    _ => expr_of(v, "spacing")?,
                };
            }
            *aligned = bool_opt(changes, "aligned", *aligned)?;
            *join = bool_opt(changes, "join", *join)?;
        }
        TransformFeature::PatternVariable {
            count,
            translation,
            angle,
            scale,
            join,
            ..
        } => {
            set(count, "count")?;
            set(angle, "angle")?;
            set(scale, "scale")?;
            for (k, slot) in ["tx", "ty", "tz"].iter().zip(translation.iter_mut()) {
                set(slot, k)?;
            }
            *join = bool_opt(changes, "join", *join)?;
        }
        _ => {}
    }
    Ok(())
}

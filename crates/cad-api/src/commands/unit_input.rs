//! Convert typed text at the command boundary; JSON numbers stay canonical.
//! This gives native UI, generic forms and MCP clients the same unit behavior.

use super::*;
use cad_doc::{DocumentSettings, Unit};

/// Degrees of an angle in radians, snapped to the integer when conversion
/// noise is all that keeps it off one (`90.00000000000001`).
fn degrees(radians: f64) -> f64 {
    let degrees = radians.to_degrees();
    let integer = degrees.round();
    if (degrees - integer).abs() <= 4.0 * f64::EPSILON * degrees.abs() {
        integer
    } else {
        degrees
    }
}

/// Is `text` a value rather than an expression: a number, a number with a
/// unit, a fraction (`1/2in`) or a compound length (`5ft 3in`)? Operators,
/// parameters and functions make an expression, which stays bound to the
/// dimension or feature it was typed into.
fn is_literal(text: &str) -> bool {
    use cad_doc::Expr as E;
    let Ok(expr) = E::parse(text) else {
        return false;
    };
    match &expr {
        E::Literal(_) => true,
        E::Neg(inner) => matches!(**inner, E::Literal(_)),
        E::Binary(cad_doc::expr::Op::Add, a, b) => {
            !text.contains('+') && matches!((&**a, &**b), (E::Literal(_), E::Literal(_)))
        }
        _ => false,
    }
}

fn dimension_unit(s: &Session, args: &Value) -> Unit {
    if let Some(kind) = args.get("kind").and_then(Value::as_str) {
        return if kind == "angle" {
            Unit::Angle
        } else {
            Unit::Length
        };
    }
    let id = args.get("constraint").and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|v| v.parse().ok()))
    });
    if let (Some(sketch), Some(id)) = (s.active_sketch, id)
        && let Ok(sketch) = s.document.sketch(sketch)
        && let Some(c) = sketch.sketch.constraints.get(&ConstraintId(id as u32))
    {
        return if c.kind.is_angle() {
            Unit::Angle
        } else {
            Unit::Length
        };
    }
    Unit::Length
}

fn parameter_unit(s: &Session, args: &Value) -> Option<Unit> {
    let name = args.get("name")?.as_str()?;
    s.document
        .model_parameters()
        .iter()
        .find(|p| p.name == name)
        .map(|p| p.stored.unit)
        .or_else(|| {
            // User parameters infer their dimension. Bare scalar definitions
            // stay dimensionless; physically typed expressions use document defaults.
            let expression = args.get("expression")?.as_str()?;
            let values = cad_doc::expr::map_env(s.document.parameter_values());
            let env = |name: &str| {
                if name == "pi" {
                    Some(cad_doc::Value::number(std::f64::consts::PI))
                } else {
                    values(name)
                }
            };
            cad_doc::eval_expr(expression, &env)
                .ok()
                .map(|value| value.unit)
                .or_else(|| {
                    [Unit::Length, Unit::Angle].into_iter().find(|unit| {
                        s.document
                            .settings()
                            .parse_input(expression, *unit, &env)
                            .is_ok()
                    })
                })
        })
}

fn joint_unit(s: &Session, args: &Value, key: &str) -> ApiResult<Unit> {
    let id = feature_opt(args, key)?.or_else(|| {
        s.selection.features.iter().copied().find(|id| {
            matches!(
                s.document.feature(*id).map(|f| &f.kind),
                Some(FeatureKind::Joint(_))
            )
        })
    });
    Ok(
        match id.and_then(|id| s.document.feature(id)).map(|f| &f.kind) {
            Some(FeatureKind::Joint(j))
                if matches!(
                    j.kind,
                    cad_doc::JointType::Slider | cad_doc::JointType::Planar
                ) =>
            {
                Unit::Length
            }
            _ => Unit::Angle,
        },
    )
}

/// Physical kind of a registered input. Directions, ratios, counts and import
/// scaling factors are dimensionless, even when other inputs are lengths.
pub(super) fn field_unit(name: &str, key: &str) -> Unit {
    if key.ends_with("_angle")
        || matches!(
            key,
            "angle" | "angle2" | "angles" | "twist" | "rotation" | "rotate" | "skew_x" | "skew_y"
        )
        || (name == "inspect.draft" && matches!(key, "low" | "high"))
    {
        return Unit::Angle;
    }
    if name == "render.image" && matches!(key, "width" | "height") {
        return Unit::None;
    }
    if key.starts_with("faces_")
        || matches!(
            key,
            "axis"
                | "axis_dir"
                | "rotate_axis"
                | "direction"
                | "direction2"
                | "normal"
                | "count"
                | "count2"
                | "factor"
                | "scale"
                | "rho"
                | "patches"
                | "controls"
                | "spacing"
                | "min_size"
                | "proportion"
                | "smoothness"
                | "dpi"
                | "stretch_x"
                | "stretch_y"
                | "timeout"
                | "mm_per_unit"
                | "turns"
                | "teeth"
                | "steps"
                | "faces"
                | "body"
                | "position"
                | "amount"
                | "iterations"
                | "levels"
                | "min"
                | "max"
                | "density"
                | "youngs_modulus"
                | "poisson"
                | "yield_strength"
                | "tensile_strength"
                | "conductivity"
                | "specific_heat"
                | "expansion"
                | "color"
                | "metallic"
                | "roughness"
                | "opacity"
                | "opacity_percent"
                | "resolution"
                | "modes"
                | "volume_fraction"
                | "seed"
                | "samples"
                | "bounces"
        )
    {
        if key == "spacing" && !matches!(name, "sketch.text" | "sketch.text_edit") {
            return Unit::Length;
        }
        return Unit::None;
    }
    if key == "margin" && name != "generate.design" {
        return Unit::None;
    }
    Unit::Length
}

/// `literal_values`: a typed value (not an expression) in a document with
/// other units becomes a plain number in the commands' canonical units.
/// Off for `parameter.set`, whose expressions must carry their units.
fn convert_leaf(
    s: &Session,
    value: &Value,
    unit: Unit,
    expression: bool,
    literal_values: bool,
) -> ApiResult<Value> {
    let Value::String(text) = value else {
        return Ok(value.clone());
    };
    if text.trim().is_empty() {
        return Ok(value.clone());
    }
    if text
        .trim()
        .parse::<f64>()
        .is_ok_and(|number| !number.is_finite())
    {
        return Err(ApiError::InvalidParam("value must be finite".into()));
    }
    let env = cad_doc::expr::map_env(s.document.parameter_values());
    let settings = s.document.settings();
    if expression {
        // The inline definition must remain a definition, with its RHS pinned.
        let (name, rhs) = if let Some((name, rhs)) = text.split_once('=') {
            (Some(name.trim()), rhs.trim())
        } else {
            (None, text.as_str())
        };
        let legacy_default = match unit {
            Unit::Length => settings.length_unit == cad_doc::LengthUnit::Millimeter,
            Unit::Angle => settings.angle_unit == cad_doc::AngleUnit::Degree,
            Unit::None => true,
        };
        let mut normalized = match settings.input_expression(rhs, unit, &env) {
            Ok(text) => text,
            // Expressions may reference not-yet-evaluated parameters. Preserve
            // existing deferred evaluation/error reporting for those names.
            Err(cad_doc::expr::ExprError::UnknownIdent(_)) => rhs.to_string(),
            Err(e) => return Err(ApiError::InvalidParam(e.to_string())),
        };
        if literal_values && !legacy_default && is_literal(rhs) {
            // A value typed in a document with other units becomes the plain
            // number in the commands' canonical units (millimetres, degrees):
            // a dimension stays a value (editable and draggable, no `fx:`) and
            // the editors show it converted back. Only expressions keep their
            // text, with its meaning frozen.
            let parsed = settings
                .parse_input(rhs, unit, &env)
                .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
            let canonical = match unit {
                Unit::Angle => degrees(parsed.value),
                _ => parsed.value,
            };
            return Ok(match name {
                Some(name) => json!(format!("{name}={canonical}")),
                None => json!(canonical),
            });
        }
        if let (Ok(raw), Ok(pinned)) = (
            cad_doc::eval_expr(rhs, &env),
            cad_doc::eval_expr(&normalized, &env),
        ) {
            let raw_base = if raw.unit == Unit::None && unit == Unit::Angle {
                raw.value.to_radians()
            } else {
                raw.value
            };
            if (raw.unit == unit || (raw.unit == Unit::None && legacy_default))
                && raw_base == pinned.value
            {
                normalized = rhs.to_string();
            }
        }
        return Ok(json!(name.map_or_else(
            || normalized.clone(),
            |name| format!("{name}={normalized}")
        )));
    }
    let parsed = settings
        .parse_input(text, unit, &env)
        .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
    Ok(json!(if unit == Unit::Angle {
        parsed.value.to_degrees()
    } else {
        parsed.value
    }))
}

fn convert(
    s: &Session,
    value: &Value,
    unit: Unit,
    expression: bool,
    literal_values: bool,
) -> ApiResult<Value> {
    if let Value::Array(values) = value {
        return Ok(Value::Array(
            values
                .iter()
                .map(|v| convert(s, v, unit, expression, literal_values))
                .collect::<ApiResult<_>>()?,
        ));
    }
    convert_leaf(s, value, unit, expression, literal_values)
}

pub(crate) fn normalize(s: &Session, spec: &CommandSpec, args: &Value) -> ApiResult<Value> {
    let mut out = args.clone();
    // A user parameter's expression keeps its units ("25.4 mm"); everywhere
    // else a typed value is the plain number the command takes.
    let literal_values = spec.name != "parameter.set";
    for param in spec.params {
        let Some(value) = args.get(param.name) else {
            continue;
        };
        if !matches!(
            param.ty,
            "number" | "expr" | "vec2" | "vec3" | "points" | "points3" | "label"
        ) {
            continue;
        }
        if param.ty == "label" && value.as_str() == Some("auto") {
            continue;
        }
        if param.name == "tip_angle" && value.as_str() == Some("flat") {
            continue;
        }
        let unit = if spec.name == "assemble.drive" && param.name == "value" {
            joint_unit(s, args, "joint")?
        } else if spec.name == "assemble.motion_link" && matches!(param.name, "from" | "to") {
            joint_unit(
                s,
                args,
                if param.name == "from" {
                    "lead"
                } else {
                    "joint"
                },
            )?
        } else if spec.name == "assemble.motion_study" && matches!(param.name, "from" | "to") {
            joint_unit(s, args, "joint")?
        } else if spec.name == "parameter.set" {
            let Some(unit) = parameter_unit(s, args) else {
                continue;
            };
            unit
        } else if matches!(spec.name, "sketch.constrain" | "sketch.set_dimension")
            && param.name == "value"
        {
            dimension_unit(s, args)
        } else {
            field_unit(spec.name, param.name)
        };
        let expression = param.ty == "expr" || (spec.name == "model.box" && param.name == "size");
        out[param.name] = convert(s, value, unit, expression, literal_values)?;
    }
    // Joint limits are values of the joint's main motion: an angle, or a
    // distance for a slider or planar joint.
    if matches!(spec.name, "assemble.joint" | "assemble.as_built_joint")
        && let Some(limits) = args.get("limits")
    {
        let kind = args.get("type").and_then(Value::as_str).unwrap_or(
            if spec.name == "assemble.as_built_joint" {
                "revolute"
            } else {
                "rigid"
            },
        );
        out["limits"] = convert_limits(s, limits, joint_type_unit(kind))?;
    }
    if spec.name == "feature.edit" {
        let id = feature_req(args, "id")?;
        let Some(feature) = s.document.feature(id) else {
            return Ok(out);
        };
        let changes = req(args, "changes")?
            .as_object()
            .ok_or_else(|| ApiError::InvalidParam("'changes' must be an object".into()))?;
        let target = out["changes"].as_object_mut().expect("object cloned");
        for (key, value) in changes {
            if key == "limits"
                && let FeatureKind::Joint(j) = &feature.kind
            {
                let unit = match changes.get("type").and_then(Value::as_str) {
                    Some(t) => joint_type_unit(t),
                    None if super::assemble::slides(j.kind) => Unit::Length,
                    None => Unit::Angle,
                };
                target.insert(key.clone(), convert_limits(s, value, unit)?);
                continue;
            }
            // The inputs of a construction feature are references ("YZ",
            // "body/face", a feature id), not typed lengths.
            if matches!(
                feature.kind,
                FeatureKind::Plane(_) | FeatureKind::Axis(_) | FeatureKind::Point(_)
            ) && super::construct::is_input_key(key)
            {
                continue;
            }
            // Extrude directions are enums; pattern directions are vectors.
            if matches!(key.as_str(), "direction" | "axis" | "axis_dir") && value.is_string() {
                continue;
            }
            if key == "tip_angle" && value.as_str() == Some("flat") {
                continue;
            }
            if !matches!(
                key.as_str(),
                "distance"
                    | "distance2"
                    | "radius"
                    | "height"
                    | "spacing"
                    | "angle"
                    | "total_angle"
                    | "size"
                    | "translation"
                    | "axis_origin"
                    | "axis_dir"
                    | "axis"
                    | "corner"
                    | "base"
                    | "count"
                    | "count2"
                    | "direction"
                    | "length"
                    | "diameter"
                    | "major"
                    | "minor"
                    | "pitch"
                    | "turns"
                    | "section"
                    | "module"
                    | "teeth"
                    | "pressure_angle"
                    | "thickness"
                    | "bore"
                    | "depth"
                    | "tip_angle"
                    | "cbore_diameter"
                    | "cbore_depth"
                    | "csk_diameter"
                    | "csk_angle"
                    | "twist"
                    | "scale"
                    | "hollow"
                    | "tolerance"
                    | "angle2"
                    | "slide"
                    | "slide2"
                    | "offset"
                    | "width"
                    | "offset_x"
                    | "offset_y"
                    | "spacing2"
                    | "factor"
                    | "point"
                    | "min_size"
                    | "patches"
                    | "controls"
                    | "proportion"
                    | "density"
                    | "smoothness"
                    | "opacity_percent"
                    | "tx"
                    | "ty"
                    | "tz"
                    | "volume_fraction"
                    | "margin"
                    | "resolution"
                    | "iterations"
            ) {
                continue;
            }
            let expression = !matches!(
                key.as_str(),
                "translation"
                    | "axis_origin"
                    | "axis_dir"
                    | "axis"
                    | "corner"
                    | "base"
                    | "direction"
                    | "point"
                    | "min_size"
                    | "patches"
                    | "controls"
                    | "opacity_percent"
                    | "resolution"
                    | "iterations"
            ) && !(key == "angle"
                && matches!(
                    feature.kind,
                    FeatureKind::ConvertMesh(_) | FeatureKind::FaceGroups(_)
                ))
                // Mesh edits store plain numbers (mm, counts, shares).
                && !matches!(feature.kind, FeatureKind::MeshEdit(_));
            let unit = if key == "margin" && matches!(feature.kind, FeatureKind::Generative(_)) {
                Unit::Length
            } else {
                field_unit(spec.name, key)
            };
            target.insert(key.clone(), convert(s, value, unit, expression, true)?);
        }
    }
    Ok(out)
}

/// The unit of the main value of a joint type by name: a distance for
/// sliders and planar joints, else an angle.
fn joint_type_unit(kind: &str) -> Unit {
    use cad_model::joint::{JointKind, Primary};
    match JointKind::from_name(kind).map(JointKind::primary) {
        Some(Primary::Slide) => Unit::Length,
        _ => Unit::Angle,
    }
}

/// Joint limits typed in the document's units: `[min, max]`, or the
/// dialog's `"min, max"` text.
fn convert_limits(s: &Session, value: &Value, unit: Unit) -> ApiResult<Value> {
    match value {
        Value::String(text) if text.contains(',') => {
            let parts: Vec<String> = text
                .split(',')
                .map(|p| {
                    let p = p.trim();
                    if p.is_empty() {
                        return Ok(String::new());
                    }
                    Ok(match convert_leaf(s, &json!(p), unit, true, true)? {
                        Value::String(t) => t,
                        other => other.to_string(),
                    })
                })
                .collect::<ApiResult<_>>()?;
            Ok(json!(parts.join(", ")))
        }
        Value::Array(_) => convert(s, value, unit, true, true),
        other => Ok(other.clone()),
    }
}

pub(super) fn settings_json(s: &Session) -> Value {
    json!({"settings": s.document.settings(),
        "length_units": cad_doc::LengthUnit::ALL.iter().map(|u| json!({"symbol":u.symbol(),"millimeters":u.millimeters()})).collect::<Vec<_>>(),
        "angle_units": cad_doc::AngleUnit::ALL.iter().map(|u| json!({"symbol":u.symbol(),"radians":u.radians()})).collect::<Vec<_>>(),
        "numeric_coordinates": "millimeters", "numeric_angles": "degrees"})
}

pub(super) fn set_settings(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let mut value = serde_json::to_value(s.document.settings())
        .map_err(|e| ApiError::InvalidParam(e.to_string()))?;
    let changes = req(args, "settings")?
        .as_object()
        .ok_or_else(|| ApiError::InvalidParam("'settings' must be an object".into()))?;
    for (key, setting) in changes {
        if !matches!(
            key.as_str(),
            "length_unit"
                | "angle_unit"
                | "length_precision"
                | "angle_precision"
                | "grid_spacing_mm"
                | "snap_increment_mm"
        ) {
            return Err(ApiError::InvalidParam(format!(
                "Unknown document setting '{key}'"
            )));
        }
        value[key] = setting.clone();
    }
    let settings: DocumentSettings =
        serde_json::from_value(value).map_err(|e| ApiError::InvalidParam(e.to_string()))?;
    s.document.set_settings(settings)?;
    s.regenerate();
    Ok(settings_json(s))
}

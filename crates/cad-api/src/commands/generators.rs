//! Primitives and mechanical generators (CREATE > Sphere, Torus, Coil;
//! Spur Gear; ISO metric bolts, nuts and washers). Each is a parametric
//! primitive feature whose dimensions stay editable expressions.

use super::*;
use cad_doc::FastenerKind;

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let at = |key: &str| -> ApiResult<Point3> { Ok(vec3_opt(args, key)?.unwrap_or(Vec3::ZERO)) };
    let axis = || -> ApiResult<Vec3> {
        let a = vec3_opt(args, "axis")?.unwrap_or(Vec3::Z);
        if a.length() < 1e-12 {
            return Err(ApiError::InvalidParam("'axis' must not be zero".into()));
        }
        Ok(a)
    };
    let expr = |key: &str, default: &str| -> ApiResult<String> {
        Ok(expr_opt(args, key)?.unwrap_or_else(|| default.to_string()))
    };
    let p = match name {
        "model.sphere" => PrimitiveFeature::Sphere {
            center: at("center")?,
            radius: expr("radius", "10")?,
        },
        "model.torus" => PrimitiveFeature::Torus {
            center: at("center")?,
            axis: axis()?,
            major: expr("major", "20")?,
            minor: expr("minor", "5")?,
        },
        "model.coil" => PrimitiveFeature::Coil {
            base: at("base")?,
            axis: axis()?,
            diameter: expr("diameter", "20")?,
            pitch: expr("pitch", "5")?,
            turns: expr("turns", "5")?,
            section: expr("section", "2")?,
        },
        "generate.spur_gear" => PrimitiveFeature::SpurGear {
            center: at("center")?,
            axis: axis()?,
            module: expr("module", "2")?,
            teeth: expr("teeth", "20")?,
            pressure_angle: expr("pressure_angle", "20")?,
            thickness: expr("thickness", "10")?,
            bore: expr("bore", "0")?,
        },
        "generate.bolt" | "generate.nut" | "generate.washer" => {
            let size = str_opt(args, "size")?.unwrap_or("M8").to_string();
            if cad_model::generators::iso_size(&size).is_none() {
                return Err(ApiError::InvalidParam(format!(
                    "unknown size '{size}' ({})",
                    sizes()
                )));
            }
            PrimitiveFeature::Fastener {
                base: at("base")?,
                axis: axis()?,
                kind: match name {
                    "generate.bolt" => FastenerKind::Bolt,
                    "generate.nut" => FastenerKind::Nut,
                    _ => FastenerKind::Washer,
                },
                size,
                length: expr("length", "20")?,
            }
        }
        other => return Err(ApiError::UnknownCommand(other.to_string())),
    };
    let id = s.document.add_primitive(p);
    finish_feature(s, id)
}

fn sizes() -> String {
    cad_model::generators::ISO_SIZES
        .iter()
        .map(|s| s.name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Applies `feature.edit` changes to the primitives other than box and
/// cylinder.
pub(super) fn edit(p: &mut PrimitiveFeature, changes: &Value) -> ApiResult<()> {
    let set = |slot: &mut String, key: &str| -> ApiResult<()> {
        if let Some(e) = expr_opt(changes, key)? {
            *slot = e;
        }
        Ok(())
    };
    let set_v = |slot: &mut Vec3, key: &str| -> ApiResult<()> {
        if let Some(v) = vec3_opt(changes, key)? {
            *slot = v;
        }
        Ok(())
    };
    match p {
        PrimitiveFeature::Box { .. } | PrimitiveFeature::Cylinder { .. } => {}
        PrimitiveFeature::Sphere { center, radius } => {
            set(radius, "radius")?;
            set_v(center, "center")?;
        }
        PrimitiveFeature::Torus {
            center,
            axis,
            major,
            minor,
        } => {
            set(major, "major")?;
            set(minor, "minor")?;
            set_v(center, "center")?;
            set_v(axis, "axis")?;
        }
        PrimitiveFeature::Coil {
            base,
            axis,
            diameter,
            pitch,
            turns,
            section,
        } => {
            set(diameter, "diameter")?;
            set(pitch, "pitch")?;
            set(turns, "turns")?;
            set(section, "section")?;
            set_v(base, "base")?;
            set_v(axis, "axis")?;
        }
        PrimitiveFeature::SpurGear {
            center,
            axis,
            module,
            teeth,
            pressure_angle,
            thickness,
            bore,
        } => {
            set(module, "module")?;
            set(teeth, "teeth")?;
            set(pressure_angle, "pressure_angle")?;
            set(thickness, "thickness")?;
            set(bore, "bore")?;
            set_v(center, "center")?;
            set_v(axis, "axis")?;
        }
        PrimitiveFeature::Fastener {
            base,
            axis,
            size,
            length,
            ..
        } => {
            if let Some(sz) = str_opt(changes, "size")? {
                if cad_model::generators::iso_size(sz).is_none() {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown size '{sz}' ({})",
                        sizes()
                    )));
                }
                *size = sz.to_string();
            }
            set(length, "length")?;
            set_v(base, "base")?;
            set_v(axis, "axis")?;
        }
    }
    Ok(())
}

//! Deformations (Simple Deform and Lattice): bend, twist, taper
//! and shear about an axis, and free-form deformation by a control
//! lattice. Each is a timeline feature deforming the bodies in place.

use super::*;
use cad_doc::{Deformation, LatticeMove};

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "model.deform" => deform(s, args),
        "model.lattice" => lattice(s, args),
        "model.lattice_move" => lattice_move(s, args),
        other => Err(ApiError::UnknownCommand(other.to_string())),
    }
}

/// Bounding box of bodies.
fn bodies_box(s: &Session, bodies: &[BodyId]) -> ApiResult<cad_math::Aabb3> {
    let mut bb = cad_math::Aabb3::EMPTY;
    for b in bodies {
        let body = s.document.body(*b).ok_or_else(|| {
            ApiError::State(format!("body {} does not exist", body_id_to_string(*b)))
        })?;
        if body.is_mesh() {
            return Err(ApiError::InvalidParam(
                "mesh bodies cannot be deformed; convert them first".into(),
            ));
        }
        bb.add_box(&body.bbox());
    }
    Ok(bb)
}

fn deform(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let bodies = bodies_or_selection(s, args, "bodies")?;
    let bb = bodies_box(s, &bodies)?;
    let axis = vec3_opt(args, "axis")?.unwrap_or(Vec3::Z);
    let z = axis
        .try_normalize()
        .ok_or_else(|| ApiError::InvalidParam("'axis' must not be zero".into()))?;
    // Default range: the bodies' extent along the axis, from the centre of
    // their lowest section.
    let corners = bb.corners();
    let (lo, hi) = corners.iter().fold((f64::MAX, f64::MIN), |(a, b), c| {
        let d = c.dot(z);
        (a.min(d), b.max(d))
    });
    let centre = bb.center();
    let origin = vec3_opt(args, "origin")?.unwrap_or(centre + z * (lo - centre.dot(z)));
    let length = expr_opt(args, "length")?.unwrap_or_else(|| format!("{:.6}", (hi - lo).max(1e-6)));
    let direction = vec3_opt(args, "direction")?.unwrap_or_else(|| {
        let d = z.any_orthonormal_vector();
        if (Vec3::X - z * Vec3::X.dot(z)).length() > 0.5 {
            Vec3::X
        } else {
            d
        }
    });
    let angle = || angle_expr(args, "angle", "45");
    let deformation = match str_req(args, "type")? {
        "bend" => Deformation::Bend {
            origin,
            axis,
            direction,
            angle: angle()?,
            length,
        },
        "twist" => Deformation::Twist {
            origin,
            axis,
            angle: angle()?,
            length,
        },
        "taper" => Deformation::Taper {
            origin,
            axis,
            scale: expr_opt(args, "scale")?.unwrap_or_else(|| "0.5".into()),
            length,
        },
        "shear" => Deformation::Shear {
            origin,
            axis,
            direction,
            angle: angle_expr(args, "angle", "20")?,
            length,
        },
        other => {
            return Err(ApiError::InvalidParam(format!(
                "unknown deformation '{other}' (bend | twist | taper | shear)"
            )));
        }
    };
    let id = s.document.add_transform(TransformFeature::Deform {
        bodies: bodies.into_iter().map(BodyRef).collect(),
        deformation,
    });
    finish_feature(s, id)
}

fn moves_of(v: &Value) -> ApiResult<Vec<LatticeMove>> {
    let list = v
        .as_array()
        .ok_or_else(|| ApiError::InvalidParam("'moves' is a list of {index, offset}".into()))?;
    list.iter()
        .map(|m| {
            let index = ids_req(m, "index")?;
            if index.len() != 3 {
                return Err(ApiError::InvalidParam("'index' is [i, j, k]".into()));
            }
            Ok(LatticeMove {
                index: [index[0], index[1], index[2]],
                offset: vec3_req(m, "offset")?,
            })
        })
        .collect()
}

fn lattice(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let bodies = bodies_or_selection(s, args, "bodies")?;
    let bb = bodies_box(s, &bodies)?;
    let margin = f64_opt(args, "margin")?.unwrap_or(0.05).max(0.0);
    let pad = bb.size() * margin + Vec3::splat(1e-3);
    let divisions = match get(args, "divisions") {
        Some(_) => {
            let d = ids_req(args, "divisions")?;
            if d.len() != 3 || d.iter().any(|x| !(1..=12).contains(x)) {
                return Err(ApiError::InvalidParam(
                    "'divisions' is [l, m, n], each 1 to 12".into(),
                ));
            }
            [d[0], d[1], d[2]]
        }
        None => [2, 2, 2],
    };
    let moves = match get(args, "moves") {
        Some(v) => moves_of(v)?,
        None => vec![],
    };
    let id = s.document.add_transform(TransformFeature::Deform {
        bodies: bodies.into_iter().map(BodyRef).collect(),
        deformation: Deformation::Lattice {
            min: bb.min - pad,
            max: bb.max + pad,
            divisions,
            moves,
        },
    });
    let mut done = finish_feature(s, id)?;
    done["lattice"] = lattice_json(s, id);
    Ok(done)
}

/// The control points of a lattice feature, at rest and moved.
fn lattice_json(s: &Session, id: FeatureId) -> Value {
    let Some(FeatureKind::Transform(TransformFeature::Deform {
        deformation:
            Deformation::Lattice {
                min,
                max,
                divisions,
                moves,
            },
        ..
    })) = s.document.feature(id).map(|f| &f.kind)
    else {
        return Value::Null;
    };
    json!({
        "min": [min.x, min.y, min.z],
        "max": [max.x, max.y, max.z],
        "divisions": divisions,
        "moved": moves.iter().map(|m| json!({"index": m.index, "offset": [m.offset.x, m.offset.y, m.offset.z]})).collect::<Vec<_>>(),
    })
}

fn lattice_move(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = feature_req(args, "feature")?;
    let new = moves_of(req(args, "moves")?)?;
    let relative = bool_opt(args, "relative", false)?;
    // Checked before anything changes: a refused move leaves the lattice
    // and the undo history as they were.
    match s.document.feature(id).map(|f| &f.kind) {
        None => {
            return Err(ApiError::State(format!(
                "feature {} does not exist (feature.list lists the timeline)",
                id.0
            )));
        }
        Some(FeatureKind::Transform(TransformFeature::Deform {
            deformation: Deformation::Lattice { divisions, .. },
            ..
        })) => {
            if let Some(m) = new
                .iter()
                .find(|m| m.index.iter().zip(divisions.iter()).any(|(i, d)| i > d))
            {
                return Err(ApiError::InvalidParam(format!(
                    "no lattice point {:?}: the index runs to {:?}",
                    m.index, divisions
                )));
            }
        }
        Some(_) => {
            return Err(ApiError::InvalidParam(format!(
                "feature {} is not a lattice deformation",
                id.0
            )));
        }
    }
    not_frozen(s, id)?;
    let mut err = None;
    s.document.edit_feature(id, |f| {
        let FeatureKind::Transform(TransformFeature::Deform {
            deformation: Deformation::Lattice {
                divisions, moves, ..
            },
            ..
        }) = &mut f.kind
        else {
            err = Some("not a lattice deformation".to_string());
            return;
        };
        for m in new {
            if m.index.iter().zip(divisions.iter()).any(|(i, d)| i > d) {
                err = Some(format!("no lattice point {:?}", m.index));
                return;
            }
            match moves.iter_mut().find(|x| x.index == m.index) {
                Some(x) if relative => x.offset += m.offset,
                Some(x) => x.offset = m.offset,
                None => moves.push(m),
            }
        }
    })?;
    if let Some(e) = err {
        return Err(ApiError::InvalidParam(e));
    }
    let regen = s.regenerate();
    Ok(
        json!({"feature": feature_json(s, id, false), "lattice": lattice_json(s, id), "regeneration": regen}),
    )
}

/// Applies `feature.edit` changes to a deformation.
pub(super) fn edit(d: &mut Deformation, changes: &Value) -> ApiResult<()> {
    let set = |slot: &mut String, key: &str| -> ApiResult<()> {
        if let Some(e) = expr_opt(changes, key)? {
            *slot = e;
        }
        Ok(())
    };
    match d {
        Deformation::Bend { angle, length, .. }
        | Deformation::Twist { angle, length, .. }
        | Deformation::Shear { angle, length, .. } => {
            set(angle, "angle")?;
            set(length, "length")?;
        }
        Deformation::Taper { scale, length, .. } => {
            set(scale, "scale")?;
            set(length, "length")?;
        }
        Deformation::Lattice { moves, .. } => {
            if let Some(v) = get(changes, "moves") {
                *moves = moves_of(v)?;
            }
        }
    }
    Ok(())
}

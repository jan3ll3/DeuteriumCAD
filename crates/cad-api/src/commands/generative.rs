//! Generative Design (one outcome): `generate.design` adds a Generative
//! feature that grows material between preserve bodies to carry loads to
//! fixed faces, avoiding obstacle bodies. Faces are 'body/name'.
//!
//! A load is `{faces, force: [x, y, z]}` (N), or `{faces, magnitude,
//! direction, flip}`: the magnitude (N) normal to the faces pushing into
//! them (`direction` "normal", the default), along a vector ([x, y, z]) or
//! along a planar face's outward normal or a straight edge ('body/name'),
//! reversed with `flip` (the Normal and Vectors direction types and
//! Flip Direction).

use super::*;
use cad_doc::{FaceSel, GenerativeFeature, GenerativeLoad, LoadAlong, LoadDirection};

fn faces_of(v: &Value, key: &str) -> ApiResult<Vec<FaceSel>> {
    let list = v
        .as_array()
        .ok_or_else(|| ApiError::InvalidParam(format!("'{key}' is a list of 'body/name' faces")))?;
    list.iter().map(face_of).collect()
}

fn face_of(f: &Value) -> ApiResult<FaceSel> {
    let (body, name) = sketch_project::parse_topo_ref(f)?;
    Ok(FaceSel {
        body: BodyRef(body),
        name,
    })
}

/// A load's direction: "normal", [x, y, z] or a 'body/name' reference.
fn along_of(v: Option<&Value>) -> ApiResult<LoadAlong> {
    match v {
        None => Ok(LoadAlong::Normal),
        Some(Value::String(s)) if s.trim().eq_ignore_ascii_case("normal") => Ok(LoadAlong::Normal),
        Some(Value::Array(_)) => {
            let d = vec3_of(v.expect("matched"), "direction")?;
            if d.length() < 1e-12 {
                return Err(ApiError::InvalidParam(
                    "'direction' is a non-zero vector".into(),
                ));
            }
            Ok(LoadAlong::Vector([d.x, d.y, d.z]))
        }
        Some(r) => face_of(r).map(LoadAlong::Reference).map_err(|_| {
            ApiError::InvalidParam(
                "'direction' is \"normal\", [x, y, z] or a planar face or straight edge \
                 'body/name'"
                    .into(),
            )
        }),
    }
}

fn loads_of(v: &Value) -> ApiResult<Vec<GenerativeLoad>> {
    let list = v
        .as_array()
        .ok_or_else(|| ApiError::InvalidParam("'loads' is a list of {faces, force}".into()))?;
    list.iter()
        .map(|l| {
            let faces = faces_of(req(l, "faces")?, "faces")?;
            if let Some(f) = get(l, "force") {
                let f = f
                    .as_array()
                    .filter(|a| a.len() == 3)
                    .ok_or_else(|| ApiError::InvalidParam("'force' is [x, y, z] N".into()))?;
                return Ok(GenerativeLoad {
                    faces,
                    force: [
                        expr_of(&f[0], "force")?,
                        expr_of(&f[1], "force")?,
                        expr_of(&f[2], "force")?,
                    ],
                    direction: None,
                });
            }
            let Some(m) = get(l, "magnitude") else {
                return Err(ApiError::InvalidParam(
                    "a load needs 'force' [x, y, z] N, or a 'magnitude' N and a 'direction'".into(),
                ));
            };
            Ok(GenerativeLoad {
                faces,
                force: ["0".into(), "0".into(), "0".into()],
                direction: Some(LoadDirection {
                    magnitude: expr_of(m, "magnitude")?,
                    along: along_of(get(l, "direction"))?,
                    flip: bool_opt(l, "flip", false)?,
                }),
            })
        })
        .collect()
}

/// The study `generate.design` would add for `args`, checked against the
/// session (bodies exist, fixed faces and loads given, a known material),
/// without adding it: the application builds its setup with
/// `Document::generative_setup` to run it on another thread.
pub fn feature(s: &Session, args: &Value) -> ApiResult<GenerativeFeature> {
    let preserves = bodies_or_selection(s, args, "preserves")?;
    let obstacles = bodies_opt(args, "obstacles")?;
    let space = match get(args, "space") {
        Some(v) => Some(parse_body_id(v)?),
        None => None,
    };
    for b in preserves.iter().chain(&obstacles).chain(space.iter()) {
        if s.document.body(*b).is_none() {
            return Err(ApiError::State(format!(
                "body {} does not exist",
                body_id_to_string(*b)
            )));
        }
    }
    if let Some(b) = obstacles.iter().find(|b| preserves.contains(b)) {
        return Err(ApiError::InvalidParam(format!(
            "{} is both a preserve and an obstacle",
            s.document.body_name(*b)
        )));
    }
    let fixed = faces_of(req(args, "fixed")?, "fixed")?;
    let loads = loads_of(req(args, "loads")?)?;
    // A direction reference must be a planar face or a straight edge now.
    for l in &loads {
        if let Some(LoadDirection {
            along: LoadAlong::Reference(r),
            ..
        }) = &l.direction
        {
            let name = format!("{}/{}", body_id_to_string(r.body.0), name_to_string(r.name));
            super::simulate::reference_direction(s, &json!(name))?;
        }
    }
    if fixed.is_empty() || loads.is_empty() {
        return Err(ApiError::InvalidParam(
            "a generative study needs fixed faces and at least one load".into(),
        ));
    }
    // Box padding: a fifteenth of the preserves' size unless given (a
    // snug space keeps the elements fine on the part and the outcome lean).
    let margin = match expr_opt(args, "margin")? {
        Some(m) => m,
        None => {
            let mut bb = cad_math::Aabb3::EMPTY;
            for b in &preserves {
                bb.add_box(&s.document.body(*b).expect("checked").bbox());
            }
            format!("{:.3} mm", (bb.diagonal() / 15.0).max(1.0))
        }
    };
    let material = match str_opt(args, "material")? {
        Some(m) => {
            let known = cad_doc::material::find(m)
                .map(|x| x.key.to_string())
                .or_else(|| s.document.find_material(m).map(|x| x.key.clone()));
            known.ok_or_else(|| ApiError::InvalidParam(format!("unknown material '{m}'")))?
        }
        None => s.document.body_material(preserves[0]).key.clone(),
    };
    Ok(GenerativeFeature {
        preserves: preserves.iter().copied().map(BodyRef).collect(),
        obstacles: obstacles.iter().copied().map(BodyRef).collect(),
        space: space.map(BodyRef),
        margin,
        fixed,
        loads,
        material,
        volume_fraction: expr_opt(args, "volume_fraction")?.unwrap_or_else(|| "0.2".into()),
        resolution: f64_opt(args, "resolution")?
            .unwrap_or(32.0)
            .clamp(8.0, 96.0) as u32,
        iterations: f64_opt(args, "iterations")?
            .unwrap_or(25.0)
            .clamp(1.0, 200.0) as u32,
    })
}

pub(super) fn run(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let feature = feature(s, args)?;
    let id = s.document.add_generative(feature);
    finish_feature(s, id)
}

/// Applies `feature.edit` changes to a generative study.
pub(super) fn edit(g: &mut GenerativeFeature, changes: &Value) -> ApiResult<()> {
    if let Some(v) = expr_opt(changes, "volume_fraction")? {
        g.volume_fraction = v;
    }
    if let Some(v) = expr_opt(changes, "margin")? {
        g.margin = v;
    }
    if let Some(v) = f64_opt(changes, "resolution")? {
        g.resolution = v.clamp(8.0, 96.0) as u32;
    }
    if let Some(v) = f64_opt(changes, "iterations")? {
        g.iterations = v.clamp(1.0, 200.0) as u32;
    }
    if let Some(v) = str_opt(changes, "material")? {
        g.material = v.to_string();
    }
    if let Some(v) = get(changes, "fixed") {
        g.fixed = faces_of(v, "fixed")?;
    }
    if let Some(v) = get(changes, "loads") {
        g.loads = loads_of(v)?;
    }
    if get(changes, "preserves").is_some() {
        g.preserves = bodies_opt(changes, "preserves")?
            .into_iter()
            .map(BodyRef)
            .collect();
    }
    if get(changes, "obstacles").is_some() {
        g.obstacles = bodies_opt(changes, "obstacles")?
            .into_iter()
            .map(BodyRef)
            .collect();
    }
    Ok(())
}

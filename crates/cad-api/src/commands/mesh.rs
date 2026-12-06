//! MESH tab commands (`docs/behaviour/mesh-to-cad.md`): Generate
//! Face Groups, Reduce, Remesh, Smooth and Convert Mesh add timeline
//! features on a mesh body (one undo step each); Mesh Info measures one.
//! The settings are checked here, before a feature is added, and the same
//! code applies `feature.edit` changes, so the dialogs, the palette and MCP
//! clients get the same defaults and errors.

use super::*;
use cad_doc::{
    ConvertMeshFeature, ConvertMethod, FaceGroupsFeature, GroupMethod, MeshEdit, MeshEditFeature,
    MeshReduceTarget,
};
use serde_json::Map;

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "mesh.convert" => {
            let body = mesh_body(s, args)?;
            let mut method = ConvertMethod::Prismatic;
            apply_convert(&mut method, args)?;
            let id = s.document.add_convert_mesh(ConvertMeshFeature {
                body: BodyRef(body),
                method,
            });
            finish_feature(s, id)
        }
        "mesh.face_groups" => {
            let body = mesh_body(s, args)?;
            let mut method = GroupMethod::Fast {
                angle: 20f64.to_radians(),
                min_area: 0.001,
            };
            apply_groups(&mut method, args)?;
            let id = s.document.add_face_groups(FaceGroupsFeature {
                body: BodyRef(body),
                method,
            });
            let mut v = finish_feature(s, id)?;
            v["groups"] = json!(
                s.document
                    .body(body)
                    .and_then(|b| b.mesh_groups.as_ref())
                    .map_or(0, |g| g.count)
            );
            Ok(v)
        }
        "mesh.reduce" | "mesh.remesh" | "mesh.smooth" => {
            let body = mesh_body(s, args)?;
            let mut edit = default_edit(name, s.document.body(body).and_then(|b| b.mesh.clone()));
            apply_edit(&mut edit, args)?;
            let id = s.document.add_mesh_edit(MeshEditFeature {
                body: BodyRef(body),
                edit,
            });
            let mut v = finish_feature(s, id)?;
            if let Some(m) = s.document.body(body).and_then(|b| b.mesh.as_ref()) {
                v["triangles"] = json!(m.triangle_count());
                v["vertices"] = json!(m.vertex_count());
            }
            Ok(v)
        }
        "mesh.info" => info(s, args),
        other => Err(ApiError::UnknownCommand(other.to_string())),
    }
}

/// The `body` argument, which must be a mesh body.
fn mesh_body(s: &Session, args: &Value) -> ApiResult<BodyId> {
    let body = body_req(args, "body")?;
    match s.document.body(body) {
        Some(b) if b.is_mesh() => Ok(body),
        Some(_) => Err(ApiError::State(format!(
            "{} is not a mesh body",
            s.body_name(body)
        ))),
        None => Err(ApiError::State(format!(
            "body {} does not exist",
            body_id_to_string(body)
        ))),
    }
}

/// A number argument of `obj`, if present.
fn number(obj: &Value, key: &str) -> ApiResult<Option<f64>> {
    match f64_opt(obj, key)? {
        Some(x) if !x.is_finite() => Err(ApiError::InvalidParam(format!("'{key}' must be finite"))),
        x => Ok(x),
    }
}

fn flag(obj: &Value, key: &str) -> ApiResult<Option<bool>> {
    if get(obj, key).is_some() {
        Ok(Some(bool_opt(obj, key, true)?))
    } else {
        Ok(None)
    }
}

/// Applies `method`, `patches` and `controls` (the arguments of
/// `mesh.convert` or `feature.edit` changes) to a Convert Mesh method.
fn apply_convert(m: &mut ConvertMethod, args: &Value) -> ApiResult<()> {
    let patches = match number(args, "patches")? {
        Some(p) if !(1.0..=200_000.0).contains(&p) => {
            return Err(ApiError::InvalidParam(
                "'patches' is a count from 1 to 200000".into(),
            ));
        }
        p => p.map(|p| p.round() as u32),
    };
    let controls = number(args, "controls")?.map(|c| c.round() as i64);
    let (p0, c0) = match *m {
        ConvertMethod::Organic { patches, controls } => (Some(patches), Some(controls)),
        _ => (None, None),
    };
    let (pa, ca) = match *m {
        ConvertMethod::AutoSurface { patches, controls } => (Some(patches), Some(controls)),
        _ => (None, None),
    };
    if let Some(name) = str_opt(args, "method")? {
        *m = match name {
            "prismatic" => ConvertMethod::Prismatic,
            "faceted" => ConvertMethod::Faceted,
            "hybrid" => ConvertMethod::Hybrid,
            "subdivision" => {
                if controls.is_some_and(|c| c != 4) {
                    return Err(ApiError::InvalidParam(
                        "subdivision uses the cage's own 4 control points per side; \
                         method patches takes 'controls' 5 to 12"
                            .into(),
                    ));
                }
                ConvertMethod::Organic {
                    patches: p0.unwrap_or(400),
                    controls: 4,
                }
            }
            "patches" => ConvertMethod::Organic {
                patches: p0.unwrap_or(400),
                controls: c0.filter(|&c| c > 4).unwrap_or(6),
            },
            "auto_surface" => ConvertMethod::AutoSurface {
                patches: pa.unwrap_or(4000),
                controls: ca.unwrap_or(6),
            },
            other => {
                return Err(ApiError::InvalidParam(format!(
                    "unknown method '{other}' (prismatic, hybrid, faceted, subdivision, patches, \
                     auto_surface)"
                )));
            }
        };
    }
    let method = str_opt(args, "method")?;
    match m {
        ConvertMethod::Organic {
            patches: p,
            controls: c,
        } => {
            if let Some(x) = patches {
                *p = x.max(6);
            }
            if let Some(x) = controls {
                let lo = if method == Some("patches") { 5 } else { 4 };
                if !(lo..=12).contains(&x) {
                    return Err(ApiError::InvalidParam(format!(
                        "'controls' is {lo} to 12 control points per patch side"
                    )));
                }
                *c = x as u32;
            }
        }
        ConvertMethod::AutoSurface {
            patches: p,
            controls: c,
        } => {
            if let Some(x) = patches {
                *p = x.max(24);
            }
            if let Some(x) = controls {
                if !(4..=12).contains(&x) {
                    return Err(ApiError::InvalidParam(
                        "'controls' is 4 to 12 control points per patch side".into(),
                    ));
                }
                *c = x as u32;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Applies `method`, `angle` (degrees) and `min_size` (percent of the area)
/// to a face group method.
fn apply_groups(m: &mut GroupMethod, args: &Value) -> ApiResult<()> {
    match str_opt(args, "method")? {
        None | Some("fast") => {}
        Some(other) => {
            return Err(ApiError::InvalidParam(format!(
                "unknown face group method '{other}' (fast)"
            )));
        }
    }
    let GroupMethod::Fast { angle, min_area } = m;
    if let Some(a) = number(args, "angle")? {
        if !(a > 0.0 && a <= 180.0) {
            return Err(ApiError::InvalidParam(
                "'angle' is the threshold between neighbouring triangles, above 0 and at most \
                 180 degrees"
                    .into(),
            ));
        }
        *angle = a.to_radians();
    }
    if let Some(p) = number(args, "min_size")? {
        if !(0.0..=100.0).contains(&p) {
            return Err(ApiError::InvalidParam(
                "'min_size' is a percentage of the area from 0 to 100".into(),
            ));
        }
        *min_area = p / 100.0;
    }
    Ok(())
}

/// A Reduce, Remesh or Smooth with the defaults (Reduce: half the
/// faces, adaptive; Remesh: uniform at the current density; Smooth: 0.5),
/// sharp edges and boundaries preserved.
fn default_edit(name: &str, mesh: Option<std::sync::Arc<cad_mesh::Mesh>>) -> MeshEdit {
    match name {
        "mesh.reduce" => MeshEdit::Reduce {
            target: MeshReduceTarget::FaceCount(
                mesh.map_or(1000, |m| (m.triangle_count() / 2).max(1)) as u32,
            ),
            uniform: false,
            preserve_sharp: true,
            preserve_boundaries: true,
        },
        "mesh.remesh" => MeshEdit::Remesh {
            adaptive: false,
            density: 0.5,
            length: None,
            preserve_sharp: true,
        },
        _ => MeshEdit::Smooth {
            smoothness: 0.5,
            preserve_sharp: true,
            preserve_boundaries: true,
        },
    }
}

/// Applies the settings present in `args` to a mesh edit (the arguments
/// of `mesh.reduce` / `mesh.remesh` / `mesh.smooth` or `feature.edit`
/// changes).
fn apply_edit(e: &mut MeshEdit, args: &Value) -> ApiResult<()> {
    let bad = |m: &str| Err(ApiError::InvalidParam(m.to_string()));
    match e {
        MeshEdit::Reduce {
            target,
            uniform,
            preserve_sharp,
            preserve_boundaries,
        } => {
            let faces = number(args, "faces")?;
            let proportion = number(args, "proportion")?;
            let tolerance = number(args, "tolerance")?;
            // The type picks the target; a value alone picks its type.
            let kind = match str_opt(args, "type")? {
                Some(t) => t.to_string(),
                None if faces.is_some() => "face_count".into(),
                None if proportion.is_some() => "proportion".into(),
                None if tolerance.is_some() => "tolerance".into(),
                None => match target {
                    MeshReduceTarget::FaceCount(_) => "face_count".into(),
                    MeshReduceTarget::Proportion(_) => "proportion".into(),
                    MeshReduceTarget::Tolerance(_) => "tolerance".into(),
                },
            };
            *target = match kind.as_str() {
                "face_count" => {
                    let old = match target {
                        MeshReduceTarget::FaceCount(n) => *n as f64,
                        _ => 1000.0,
                    };
                    let n = faces.unwrap_or(old);
                    if !(1.0..=1e9).contains(&n) {
                        return bad("'faces' is a triangle count of at least 1");
                    }
                    MeshReduceTarget::FaceCount(n.round() as u32)
                }
                "proportion" => {
                    let old = match target {
                        MeshReduceTarget::Proportion(p) => *p * 100.0,
                        _ => 50.0,
                    };
                    let p = proportion.unwrap_or(old);
                    if !(p > 0.0 && p <= 100.0) {
                        return bad(
                            "'proportion' is the percentage of the triangles to keep, above 0 and at most 100",
                        );
                    }
                    MeshReduceTarget::Proportion(p / 100.0)
                }
                "tolerance" => {
                    let old = match target {
                        MeshReduceTarget::Tolerance(t) => *t,
                        _ => 0.05,
                    };
                    let t = tolerance.unwrap_or(old);
                    if t <= 0.0 {
                        return bad("'tolerance' is the largest deviation, a positive length");
                    }
                    MeshReduceTarget::Tolerance(t)
                }
                other => {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown reduce type '{other}' (face_count, proportion, tolerance)"
                    )));
                }
            };
            match str_opt(args, "remesh_type")? {
                None => {}
                Some("adaptive") => *uniform = false,
                Some("uniform") => *uniform = true,
                Some(other) => {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown remesh type '{other}' (adaptive, uniform)"
                    )));
                }
            }
            if let Some(x) = flag(args, "preserve_sharp")? {
                *preserve_sharp = x;
            }
            if let Some(x) = flag(args, "preserve_boundaries")? {
                *preserve_boundaries = x;
            }
        }
        MeshEdit::Remesh {
            adaptive,
            density,
            length,
            preserve_sharp,
        } => {
            match str_opt(args, "type")? {
                None => {}
                Some("uniform") => *adaptive = false,
                Some("adaptive") => *adaptive = true,
                Some(other) => {
                    return Err(ApiError::InvalidParam(format!(
                        "unknown remesh type '{other}' (uniform, adaptive)"
                    )));
                }
            }
            if let Some(d) = number(args, "density")? {
                if !(0.0..=1.0).contains(&d) {
                    return bad("'density' goes from 0 (coarser) to 1 (finer)");
                }
                *density = d;
                // A density replaces a length given before.
                if get(args, "length").is_none() {
                    *length = None;
                }
            }
            match get(args, "length") {
                None => {}
                // Cleared: the density decides.
                Some(Value::Null) => *length = None,
                Some(Value::String(t)) if t.trim().is_empty() => *length = None,
                Some(_) => {
                    let l = number(args, "length")?.unwrap_or(0.0);
                    if l <= 0.0 {
                        return bad("'length' is the target edge length, a positive length");
                    }
                    *length = Some(l);
                }
            }
            if let Some(x) = flag(args, "preserve_sharp")? {
                *preserve_sharp = x;
            }
        }
        MeshEdit::Smooth {
            smoothness,
            preserve_sharp,
            preserve_boundaries,
        } => {
            if let Some(x) = number(args, "smoothness")? {
                if !(0.0..=1.0).contains(&x) {
                    return bad("'smoothness' goes from 0 to 1");
                }
                *smoothness = x;
            }
            if let Some(x) = flag(args, "preserve_sharp")? {
                *preserve_sharp = x;
            }
            if let Some(x) = flag(args, "preserve_boundaries")? {
                *preserve_boundaries = x;
            }
        }
    }
    Ok(())
}

/// The first of `targets` in `feature.edit` changes (the mesh body).
fn target(changes: &Map<String, Value>) -> ApiResult<Option<BodyRef>> {
    if !changes.contains_key("targets") {
        return Ok(None);
    }
    let args = Value::Object(changes.clone());
    Ok(bodies_opt(&args, "targets")?.first().copied().map(BodyRef))
}

/// `feature.edit` of a Convert Mesh feature: `targets`, `method`,
/// `patches`, `controls`. A refused change leaves the feature as it was.
pub(super) fn edit_convert(
    c: &mut ConvertMeshFeature,
    changes: &Map<String, Value>,
) -> ApiResult<()> {
    let mut method = c.method;
    apply_convert(&mut method, &Value::Object(changes.clone()))?;
    let body = target(changes)?;
    c.method = method;
    c.body = body.unwrap_or(c.body);
    Ok(())
}

/// `feature.edit` of a Face Groups feature: `targets`, `method`, `angle`,
/// `min_size`. A refused change leaves the feature as it was.
pub(super) fn edit_groups(
    g: &mut FaceGroupsFeature,
    changes: &Map<String, Value>,
) -> ApiResult<()> {
    let mut method = g.method;
    apply_groups(&mut method, &Value::Object(changes.clone()))?;
    let body = target(changes)?;
    g.method = method;
    g.body = body.unwrap_or(g.body);
    Ok(())
}

/// `feature.edit` of a Reduce, Remesh or Smooth feature: `targets` and the
/// settings of its command. A refused change leaves the feature as it was.
pub(super) fn edit_mesh(m: &mut MeshEditFeature, changes: &Map<String, Value>) -> ApiResult<()> {
    let mut edit = m.edit;
    apply_edit(&mut edit, &Value::Object(changes.clone()))?;
    let body = target(changes)?;
    m.edit = edit;
    m.body = body.unwrap_or(m.body);
    Ok(())
}

/// Mesh Info: counts, area, volume, closedness, face groups and size.
fn info(s: &Session, args: &Value) -> ApiResult<Value> {
    let body = body_req(args, "body")?;
    let b = s.document.body(body).ok_or_else(|| {
        ApiError::State(format!("body {} does not exist", body_id_to_string(body)))
    })?;
    let mesh = b
        .mesh
        .as_ref()
        .ok_or_else(|| ApiError::State(format!("{} is not a mesh body", s.body_name(body))))?;
    let p = mesh.props();
    let bb = mesh.bbox();
    let topo = mesh.topology();
    Ok(json!({
        "body": body_id_to_string(body),
        "triangles": mesh.triangle_count(),
        "vertices": mesh.vertex_count(),
        "groups": mesh.groups.iter().map(|g| json!({"name": g.name, "triangles": g.count})).collect::<Vec<_>>(),
        "area": p.area,
        "volume": p.volume,
        "centroid": [p.centroid.x, p.centroid.y, p.centroid.z],
        "closed": p.closed(),
        "boundary_edges": p.boundary_edges,
        "nonmanifold_edges": p.nonmanifold_edges,
        "degenerate_triangles": p.degenerate,
        "pieces": topo.component_count(),
        "mean_edge_length": cad_mesh::edit::mean_edge_length(mesh, &topo),
        "face_groups": b.mesh_groups.as_ref().map_or(0, |g| g.count),
        "bbox": {"min": [bb.min.x, bb.min.y, bb.min.z], "max": [bb.max.x, bb.max.y, bb.max.z]},
    }))
}

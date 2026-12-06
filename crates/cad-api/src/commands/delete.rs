//! The Delete key by context (`edit.delete`) and the SURFACE tab's Delete
//! Face (`surface.delete_face`). The desktop's Delete key, its Edit menu and
//! right-click entries and an MCP client all run `edit.delete`, so they agree
//! on what a Delete does:
//!
//! - in a sketch, the selected sketch geometry, constraints and dimensions
//!   (`sketch.delete`, with the same arguments);
//! - timeline features, with the features that depend on them when
//!   `dependents` is set (refused, naming them, when it is not);
//! - bodies get Remove (a Remove feature each, `body.delete`);
//! - faces of a surface body, or any face with `surface` (the SURFACE tab),
//!   are deleted without healing: a Delete Face feature per body
//!   (`SurfaceEditKind::DeleteFaces`), a solid becoming a surface body;
//! - faces of a solid on the SOLID tab are refused: Delete Face heals the body
//!   there, which DeuteriumCAD's kernel cannot do yet;
//! - edges cannot be deleted.
//!
//! Whatever it removes is one undo step, and a refusal changes nothing.

use super::*;
use cad_doc::{SurfaceEditFeature, SurfaceEditKind};

/// `edit.delete`.
pub(super) fn run(s: &mut Session, args: &Value) -> ApiResult<Value> {
    if s.active_sketch.is_some() {
        let sel = &s.selection;
        if sel.sketch_entities.is_empty()
            && sel.sketch_constraints.is_empty()
            && s.selected_texts().is_empty()
            && get(args, "entities").is_none()
            && get(args, "constraints").is_none()
            && get(args, "texts").is_none()
        {
            return Err(ApiError::InvalidParam(
                "Delete: select sketch geometry, constraints or dimensions first".into(),
            ));
        }
        let mut sub = args.clone();
        if let Some(o) = sub.as_object_mut() {
            o.remove("surface");
            o.remove("dependents");
        }
        let r = execute(s, "sketch.delete", &sub)?;
        return Ok(json!({"deleted": "sketch geometry", "result": r}));
    }
    let surface = bool_opt(args, "surface", false)?;
    let with_dependents = bool_opt(args, "dependents", false)?;
    let sel = s.selection.clone();
    let doc = &s.document;
    // Features, latest first so the ids of the earlier ones stay valid, with
    // what depends on them.
    let mut features: Vec<FeatureId> = sel
        .features
        .iter()
        .copied()
        .filter(|f| doc.feature(*f).is_some())
        .collect();
    let dependents = dependents_of(s, &features);
    if !dependents.is_empty() && !with_dependents {
        let names: Vec<String> = dependents.iter().map(|f| feature_name(s, *f)).collect();
        let what: Vec<String> = features.iter().map(|f| feature_name(s, *f)).collect();
        return Err(ApiError::State(format!(
            "{} {} used by {}: pass 'dependents': true to delete {} too",
            what.join(", "),
            if what.len() == 1 { "is" } else { "are" },
            names.join(", "),
            if names.len() == 1 { "it" } else { "them" }
        )));
    }
    features.extend(dependents);
    features.sort_by_key(|f| std::cmp::Reverse(s.document.def().index_of(*f)));
    features.dedup();
    let bodies: Vec<BodyId> = sel
        .bodies
        .iter()
        .copied()
        .filter(|b| s.document.body(*b).is_some())
        .collect();
    // Faces of the bodies that stay, grouped by body.
    let mut faces: Vec<(BodyId, Vec<cad_brep::TopoName>)> = Vec::new();
    for f in &sel.faces {
        if bodies.contains(&f.body) {
            continue;
        }
        match faces.iter_mut().find(|(b, _)| *b == f.body) {
            Some((_, v)) => {
                if !v.contains(&f.name) {
                    v.push(f.name);
                }
            }
            None => faces.push((f.body, vec![f.name])),
        }
    }
    // A solid's faces on the SOLID tab: Delete Face heals the body,
    // which the kernel cannot do yet. Refused before anything is deleted.
    for (b, _) in &faces {
        let solid = s
            .document
            .body(*b)
            .is_some_and(|body| !body.is_sheet() && !body.is_mesh());
        if solid && !surface {
            return Err(ApiError::InvalidParam(format!(
                "Delete Face on a solid ({}) would remove the face and heal the body, which \
                 DeuteriumCAD cannot do yet; on the SURFACE tab Delete removes the face and leaves a \
                 surface body (surface.delete_face), and selecting the body removes the whole \
                 body",
                s.body_name(*b)
            )));
        }
    }
    if features.is_empty() && bodies.is_empty() && faces.is_empty() {
        return Err(ApiError::InvalidParam(
            if sel.edges.is_empty() {
                "Delete: select bodies, faces, sketches or features first"
            } else {
                "Delete: edges cannot be deleted; select their faces or body, or fillet or \
                 chamfer them"
            }
            .into(),
        ));
    }
    let depth = s.document.undo_depth();
    let mut done = json!({});
    let result = (|| -> ApiResult<()> {
        let mut deleted = Vec::new();
        for f in &features {
            if s.document.feature(*f).is_some() {
                execute(s, "feature.delete", &json!({"id": f.0}))?;
                deleted.push(f.0);
            }
        }
        let mut removed = Vec::new();
        for b in &bodies {
            if s.document.body(*b).is_some() {
                execute(s, "body.delete", &json!({"body": body_id_to_string(*b)}))?;
                removed.push(body_id_to_string(*b));
            }
        }
        let mut face_features = Vec::new();
        for (b, names) in &faces {
            // A body a deleted feature made is gone with its faces.
            if s.document.body(*b).is_none() {
                continue;
            }
            let id = add_delete_faces(s, *b, names.clone())?;
            face_features.push(id.0);
        }
        done = json!({
            "features": deleted,
            "bodies": removed,
            "face_features": face_features,
        });
        Ok(())
    })();
    if let Err(e) = result {
        s.document.rollback_to(depth);
        s.regenerate();
        return Err(e);
    }
    s.selection.clear();
    s.revision += 1;
    done["regeneration"] = s.regenerate();
    Ok(done)
}

/// The features that depend on `features` (transitively) and are not among
/// them: those that read a sketch, plane or other reference of one, a body
/// one made, or a dimension of one in an expression. (A later feature that
/// only changes the same body is not a dependent.)
fn dependents_of(s: &Session, features: &[FeatureId]) -> Vec<FeatureId> {
    let doc = &s.document;
    let mut out: Vec<FeatureId> = Vec::new();
    let mut todo: Vec<FeatureId> = features.to_vec();
    while let Some(f) = todo.pop() {
        for (child, why) in doc.feature_children(f) {
            if why == "changed a body it uses" {
                continue;
            }
            if !features.contains(&child) && !out.contains(&child) {
                out.push(child);
                todo.push(child);
            }
        }
    }
    out.sort_by_key(|f| doc.def().index_of(*f));
    out
}

fn feature_name(s: &Session, f: FeatureId) -> String {
    s.document
        .feature(f)
        .map(|x| x.name.clone())
        .unwrap_or_else(|| format!("feature {}", f.0))
}

/// Adds a Delete Face (surface) feature removing `names` from body `b`;
/// refused (and nothing left) when the body or a face does not exist or the
/// feature cannot be built.
fn add_delete_faces(
    s: &mut Session,
    b: BodyId,
    names: Vec<cad_brep::TopoName>,
) -> ApiResult<FeatureId> {
    let body = s
        .document
        .body(b)
        .ok_or_else(|| ApiError::InvalidParam(format!("no body {}", body_id_to_string(b))))?;
    if body.is_mesh() {
        return Err(ApiError::InvalidParam(format!(
            "{} is a mesh body: it has no faces to delete",
            s.body_name(b)
        )));
    }
    for n in &names {
        if body.face_by_name(*n).is_none() {
            return Err(ApiError::InvalidParam(format!(
                "{} has no face {}",
                body_id_to_string(b),
                name_to_string(*n)
            )));
        }
    }
    if names.len() >= body.faces.len() {
        return Err(ApiError::InvalidParam(format!(
            "deleting every face of {} leaves nothing: select the body to remove it",
            s.body_name(b)
        )));
    }
    let id = s.document.add_surface_edit(SurfaceEditFeature {
        body: BodyRef(b),
        edges: vec![],
        faces: names,
        kind: SurfaceEditKind::DeleteFaces,
    });
    finish_feature(s, id)?;
    Ok(id)
}

/// `surface.delete_face`: the faces named (else the selected faces) deleted
/// without healing, one feature per body, one undo step.
pub(super) fn surface_delete_faces(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let refs: Vec<(BodyId, cad_brep::TopoName)> = match get(args, "faces") {
        Some(Value::Array(a)) => a
            .iter()
            .map(super::sketch_project::parse_topo_ref)
            .collect::<ApiResult<_>>()?,
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'faces' is a list of 'body/name' references".into(),
            ));
        }
        None => s.selection.faces.iter().map(|f| (f.body, f.name)).collect(),
    };
    if refs.is_empty() {
        return Err(ApiError::InvalidParam(
            "select the faces to delete (or pass 'faces')".into(),
        ));
    }
    let mut groups: Vec<(BodyId, Vec<cad_brep::TopoName>)> = Vec::new();
    for (b, n) in refs {
        match groups.iter_mut().find(|(x, _)| *x == b) {
            Some((_, v)) => {
                if !v.contains(&n) {
                    v.push(n);
                }
            }
            None => groups.push((b, vec![n])),
        }
    }
    let depth = s.document.undo_depth();
    let mut made = Vec::new();
    for (b, names) in groups {
        match add_delete_faces(s, b, names) {
            Ok(id) => made.push(id),
            Err(e) => {
                s.document.rollback_to(depth);
                s.regenerate();
                return Err(e);
            }
        }
    }
    s.selection.clear();
    s.revision += 1;
    let features: Vec<Value> = made.iter().map(|f| feature_json(s, *f, false)).collect();
    Ok(json!({"features": features}))
}

//! SELECT: `select.set`, `select.all`, `select.invert`, `select.clear`,
//! `select.get`, and the groups selected in one go: `select.chain`
//! (Tangent Chain), `select.loop` (the ring of edges around a face, a
//! double-click on an edge), `select.tangent_faces`, `select.feature_faces`
//! and `select.body_faces`. The desktop application's clicks (plain, Shift
//! and Ctrl), Select All (`Ctrl+A`), the Invert Selection entry of the
//! SELECT panel and the right-click entries run these commands, so an agent
//! selects exactly as a person does.
//!
//! Everything named must exist: a body, feature, face, edge or sketch entity
//! that is not in the design is refused (the selection stays as it was)
//! instead of being dropped without a word. `mode` decides what happens to
//! the selection: `replace` (the default), `add`, `remove` or, for
//! `select.set`, `toggle`.

use super::*;
use crate::EdgeRef;
use cad_brep::{FaceId, chains};

pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "select.set" => set(s, args),
        "select.all" => all(s, args),
        "select.invert" => invert(s),
        "select.clear" => {
            s.selection.clear();
            s.revision += 1;
            Ok(selection_json(s))
        }
        "select.get" => Ok(selection_json(s)),
        "select.chain" => chain(s, args),
        "select.loop" => edge_loop(s, args),
        "select.tangent_faces" => tangent_faces(s, args),
        "select.feature_faces" => feature_faces(s, args),
        "select.body_faces" => body_faces(s, args),
        other => Err(ApiError::UnknownCommand(other.to_string())),
    }
}

/// What a selection command does with the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The named things become the selection.
    Replace,
    /// They are added to it.
    Add,
    /// They are taken from it.
    Remove,
    /// Each is added, or taken out when it is in it already.
    Toggle,
}

fn mode_of(args: &Value, toggle: bool) -> ApiResult<Mode> {
    match str_opt(args, "mode")?
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        None | Some("replace") | Some("set") => Ok(Mode::Replace),
        Some("add") => Ok(Mode::Add),
        Some("remove") => Ok(Mode::Remove),
        Some("toggle") if toggle => Ok(Mode::Toggle),
        Some(m) => Err(ApiError::InvalidParam(format!(
            "mode '{m}': replace, add{}",
            if toggle {
                ", remove or toggle"
            } else {
                " or remove"
            }
        ))),
    }
}

/// Merges `new` into `old` by `mode` (for replace the caller starts from an
/// empty selection).
fn merge<T: PartialEq + Copy>(old: &mut Vec<T>, new: &[T], mode: Mode) {
    for x in new {
        let at = old.iter().position(|o| o == x);
        match (mode, at) {
            (Mode::Replace | Mode::Add | Mode::Toggle, None) => old.push(*x),
            (Mode::Remove | Mode::Toggle, Some(i)) => {
                old.remove(i);
            }
            _ => {}
        }
    }
}

/// Applies the faces and edges a group command found to the selection.
fn apply_topology(s: &mut Session, mode: Mode, faces: &[FaceRef], edges: &[EdgeRef]) -> Value {
    if mode == Mode::Replace {
        s.selection.clear();
    }
    merge(&mut s.selection.faces, faces, mode);
    merge(&mut s.selection.edges, edges, mode);
    s.revision += 1;
    selection_json(s)
}

/// `"body/name"` strings of a list parameter.
fn topo_list(args: &Value, key: &str) -> ApiResult<Vec<(BodyId, cad_brep::TopoName)>> {
    let Some(v) = get(args, key) else {
        return Ok(vec![]);
    };
    let list = v.as_array().ok_or_else(|| {
        ApiError::InvalidParam(format!("'{key}' is a list of 'body/name' strings"))
    })?;
    list.iter()
        .map(|f| {
            let t = f.as_str().ok_or_else(|| {
                ApiError::InvalidParam(format!("'{key}' must be strings 'body/name'"))
            })?;
            let (b, n) = t
                .split_once('/')
                .ok_or_else(|| ApiError::InvalidParam(format!("bad reference '{t}' in '{key}'")))?;
            Ok((
                parse_body_id(&Value::String(b.trim().into()))?,
                parse_name(&Value::String(n.trim().into()))?,
            ))
        })
        .collect()
}

/// Appends without repeating, keeping the order given.
fn push_unique<T: PartialEq>(v: &mut Vec<T>, x: T) {
    if !v.contains(&x) {
        v.push(x);
    }
}

fn set(s: &mut Session, args: &Value) -> ApiResult<Value> {
    // Parse and check everything first: a refusal leaves the selection as
    // it was.
    let doc = &s.document;
    let mut bodies = Vec::new();
    for b in bodies_opt(args, "bodies")? {
        if doc.body(b).is_none() {
            return Err(ApiError::InvalidParam(format!(
                "no body {}",
                body_id_to_string(b)
            )));
        }
        push_unique(&mut bodies, b);
    }
    let mut features = Vec::new();
    for f in ids_opt(args, "features")? {
        if doc.feature(FeatureId(f)).is_none() {
            return Err(ApiError::InvalidParam(format!("no feature {f}")));
        }
        push_unique(&mut features, FeatureId(f));
    }
    let mut faces = Vec::new();
    for (b, n) in topo_list(args, "faces")? {
        let body = doc
            .body(b)
            .ok_or_else(|| ApiError::InvalidParam(format!("no body {}", body_id_to_string(b))))?;
        if body.face_by_name(n).is_none() {
            return Err(ApiError::InvalidParam(format!(
                "{} has no face {}",
                body_id_to_string(b),
                name_to_string(n)
            )));
        }
        push_unique(&mut faces, FaceRef { body: b, name: n });
    }
    let mut edges = Vec::new();
    for (b, n) in topo_list(args, "edges")? {
        let body = doc
            .body(b)
            .ok_or_else(|| ApiError::InvalidParam(format!("no body {}", body_id_to_string(b))))?;
        if body.edge_by_name(n).is_none() {
            return Err(ApiError::InvalidParam(format!(
                "{} has no edge {}",
                body_id_to_string(b),
                name_to_string(n)
            )));
        }
        push_unique(&mut edges, EdgeRef { body: b, name: n });
    }
    let mut entities: Vec<EntityId> = Vec::new();
    let ents = ids_opt(args, "entities")?;
    if !ents.is_empty() {
        let sk = s
            .active_sketch
            .and_then(|id| doc.sketch(id).ok())
            .map(|sf| &sf.sketch);
        for n in ents {
            let e = EntityId(n);
            if let Some(sk) = sk
                && !sk.entities.contains_key(&e)
            {
                return Err(ApiError::InvalidParam(format!(
                    "no entity {n} in the sketch"
                )));
            }
            push_unique(&mut entities, e);
        }
    }
    // A text is selected with the entities that hold it.
    let mut text_ids = Vec::new();
    let texts = ids_opt(args, "texts")?;
    if !texts.is_empty() {
        let sk = s
            .active_sketch
            .and_then(|id| doc.sketch(id).ok())
            .map(|sf| &sf.sketch);
        let Some(sk) = sk else {
            return Err(ApiError::State(
                "texts are selected in the active sketch: edit a sketch first".into(),
            ));
        };
        for n in texts {
            let tid = cad_sketch::TextId(n);
            let t = sk
                .texts
                .get(&tid)
                .ok_or_else(|| ApiError::InvalidParam(format!("no text {n} in the sketch")))?;
            let refs = match &t.placement {
                cad_sketch::TextPlacement::Frame { lines, .. } => lines.to_vec(),
                cad_sketch::TextPlacement::Path { curve, .. } => vec![*curve],
            };
            for r in refs {
                push_unique(&mut entities, r);
            }
            text_ids.push(tid);
        }
    }
    let mode = mode_of(args, true)?;
    if mode == Mode::Replace {
        s.selection.clear();
    }
    let sel = &mut s.selection;
    merge(&mut sel.bodies, &bodies, mode);
    merge(&mut sel.features, &features, mode);
    merge(&mut sel.faces, &faces, mode);
    merge(&mut sel.edges, &edges, mode);
    merge(&mut sel.sketch_entities, &entities, mode);
    merge(&mut sel.sketch_texts, &text_ids, mode);
    s.prune_selection();
    s.revision += 1;
    Ok(selection_json(s))
}

/// Select All: every visible body (model mode), or `kind` `faces` / `edges`
/// of every visible B-rep body; every entity of the active sketch.
fn all(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let kind = str_opt(args, "kind")?.map(str::to_ascii_lowercase);
    if let Some(sk) = s.active_sketch {
        if !matches!(kind.as_deref(), None | Some("entities")) {
            return Err(ApiError::InvalidParam(
                "in a sketch Select All takes the sketch's entities (kind 'entities')".into(),
            ));
        }
        let ents: Vec<EntityId> = s
            .document
            .sketch(sk)
            .map_err(|e| ApiError::State(e.to_string()))?
            .sketch
            .entities
            .keys()
            .copied()
            .collect();
        s.selection.clear();
        s.selection.sketch_entities = ents;
        s.revision += 1;
        return Ok(selection_json(s));
    }
    let kind = kind.unwrap_or_else(|| "bodies".into());
    let visible: Vec<BodyId> = s
        .document
        .bodies()
        .keys()
        .copied()
        .filter(|b| !s.document.is_body_hidden(*b))
        .collect();
    let mut sel = crate::Selection::default();
    match kind.as_str() {
        "bodies" => sel.bodies = visible,
        "faces" => {
            for b in visible {
                if let Some(body) = s.document.body(b) {
                    sel.faces.extend(body.faces.iter().map(|(_, f)| FaceRef {
                        body: b,
                        name: f.name,
                    }));
                }
            }
        }
        "edges" => {
            for b in visible {
                if let Some(body) = s.document.body(b) {
                    sel.edges
                        .extend(
                            body.edges
                                .iter()
                                .filter(|(_, e)| !e.degenerate)
                                .map(|(_, e)| EdgeRef {
                                    body: b,
                                    name: e.name,
                                }),
                        );
                }
            }
        }
        other => {
            return Err(ApiError::InvalidParam(format!(
                "kind '{other}': bodies, faces or edges"
            )));
        }
    }
    s.selection = sel;
    s.revision += 1;
    Ok(selection_json(s))
}

/// Invert Selection: the visible bodies (the entities of the active
/// sketch) that were not selected become the selection, and only they.
fn invert(s: &mut Session) -> ApiResult<Value> {
    if let Some(sk) = s.active_sketch {
        let was = std::mem::take(&mut s.selection.sketch_entities);
        let ents: Vec<EntityId> = s
            .document
            .sketch(sk)
            .map_err(|e| ApiError::State(e.to_string()))?
            .sketch
            .entities
            .keys()
            .copied()
            .filter(|e| !was.contains(e))
            .collect();
        s.selection.clear();
        s.selection.sketch_entities = ents;
    } else {
        let was = std::mem::take(&mut s.selection.bodies);
        let rest: Vec<BodyId> = s
            .document
            .bodies()
            .keys()
            .copied()
            .filter(|b| !was.contains(b) && !s.document.is_body_hidden(*b))
            .collect();
        s.selection.clear();
        s.selection.bodies = rest;
    }
    s.revision += 1;
    Ok(selection_json(s))
}

/// `"body/name"` references of `key` when it is given, else `fallback`
/// (taken from the selection).
fn refs_or_selected(
    args: &Value,
    key: &str,
    fallback: Vec<(BodyId, cad_brep::TopoName)>,
) -> ApiResult<Vec<(BodyId, cad_brep::TopoName)>> {
    if get(args, key).is_some() {
        topo_list(args, key)
    } else {
        Ok(fallback)
    }
}

/// The live body `b`, or a refusal.
fn live(s: &Session, b: BodyId) -> ApiResult<std::sync::Arc<cad_brep::Body>> {
    s.document
        .body(b)
        .cloned()
        .ok_or_else(|| ApiError::InvalidParam(format!("no body {}", body_id_to_string(b))))
}

/// Edge ids of named edges of `body`, refusing names it does not have.
fn edge_ids(
    body: &cad_brep::Body,
    b: BodyId,
    names: &[cad_brep::TopoName],
) -> ApiResult<Vec<cad_brep::EdgeId>> {
    names
        .iter()
        .map(|n| {
            body.edge_by_name(*n).ok_or_else(|| {
                ApiError::InvalidParam(format!(
                    "{} has no edge {}",
                    body_id_to_string(b),
                    name_to_string(*n)
                ))
            })
        })
        .collect()
}

/// Face ids of named faces of `body`, refusing names it does not have.
fn face_ids(
    body: &cad_brep::Body,
    b: BodyId,
    names: &[cad_brep::TopoName],
) -> ApiResult<Vec<FaceId>> {
    names
        .iter()
        .map(|n| {
            body.face_by_name(*n).ok_or_else(|| {
                ApiError::InvalidParam(format!(
                    "{} has no face {}",
                    body_id_to_string(b),
                    name_to_string(*n)
                ))
            })
        })
        .collect()
}

/// The references grouped by body, bodies in the order they come.
fn by_body(refs: &[(BodyId, cad_brep::TopoName)]) -> Vec<(BodyId, Vec<cad_brep::TopoName>)> {
    let mut out: Vec<(BodyId, Vec<cad_brep::TopoName>)> = Vec::new();
    for (b, n) in refs {
        match out.iter_mut().find(|(x, _)| x == b) {
            Some((_, v)) => push_unique(v, *n),
            None => out.push((*b, vec![*n])),
        }
    }
    out
}

/// `select.chain`: the tangent chains of the edges.
fn chain(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let mode = mode_of(args, false)?;
    let selected = s.selection.edges.iter().map(|e| (e.body, e.name)).collect();
    let refs = refs_or_selected(args, "edges", selected)?;
    if refs.is_empty() {
        return Err(ApiError::InvalidParam(
            "select an edge first (or pass 'edges')".into(),
        ));
    }
    let mut edges: Vec<EdgeRef> = Vec::new();
    for (b, names) in by_body(&refs) {
        let body = live(s, b)?;
        let seeds = edge_ids(&body, b, &names)?;
        for e in chains::tangent_chain(&body, &seeds) {
            push_unique(
                &mut edges,
                EdgeRef {
                    body: b,
                    name: body.edges[e].name,
                },
            );
        }
    }
    Ok(apply_topology(s, mode, &[], &edges))
}

/// `select.loop`: the ring of edges around a face that runs along an edge.
fn edge_loop(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let mode = mode_of(args, false)?;
    let edge = match get(args, "edge") {
        Some(v) => super::sketch_project::parse_topo_ref(v)?,
        None => s
            .selection
            .edges
            .first()
            .map(|e| (e.body, e.name))
            .ok_or_else(|| {
                ApiError::InvalidParam("select an edge first (or pass 'edge')".into())
            })?,
    };
    let body = live(s, edge.0)?;
    let eid = edge_ids(&body, edge.0, &[edge.1])?[0];
    let face = match get(args, "face") {
        Some(v) => {
            let (fb, fname) = super::sketch_project::parse_topo_ref(v)?;
            if fb != edge.0 {
                return Err(ApiError::InvalidParam(
                    "the face and the edge are on different bodies".into(),
                ));
            }
            Some(face_ids(&body, fb, &[fname])?[0])
        }
        // A selected face the edge bounds, else the edge's first face.
        None => s
            .selection
            .faces
            .iter()
            .filter(|f| f.body == edge.0)
            .filter_map(|f| body.face_by_name(f.name))
            .find(|f| body.edge_faces(eid).contains(f)),
    };
    let ring = chains::edge_loop(&body, eid, face)
        .ok_or_else(|| ApiError::InvalidParam("the edge does not bound that face".into()))?;
    let edges: Vec<EdgeRef> = ring
        .into_iter()
        .map(|e| EdgeRef {
            body: edge.0,
            name: body.edges[e].name,
        })
        .collect();
    Ok(apply_topology(s, mode, &[], &edges))
}

/// The faces of `faces` (or the selected faces), refusing an empty list.
fn face_refs(s: &Session, args: &Value) -> ApiResult<Vec<(BodyId, cad_brep::TopoName)>> {
    let selected = s.selection.faces.iter().map(|f| (f.body, f.name)).collect();
    let refs = refs_or_selected(args, "faces", selected)?;
    if refs.is_empty() {
        return Err(ApiError::InvalidParam(
            "select a face first (or pass 'faces')".into(),
        ));
    }
    Ok(refs)
}

/// `select.tangent_faces`: the faces reached across smooth edges.
fn tangent_faces(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let mode = mode_of(args, false)?;
    let refs = face_refs(s, args)?;
    let mut faces: Vec<FaceRef> = Vec::new();
    for (b, names) in by_body(&refs) {
        let body = live(s, b)?;
        let seeds = face_ids(&body, b, &names)?;
        for f in chains::tangent_faces(&body, &seeds) {
            push_unique(
                &mut faces,
                FaceRef {
                    body: b,
                    name: body.faces[f].name,
                },
            );
        }
    }
    Ok(apply_topology(s, mode, &faces, &[]))
}

/// `select.feature_faces`: the faces the feature that made a face made.
fn feature_faces(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let mode = mode_of(args, false)?;
    // (body, feature id) pairs to collect.
    let mut wanted: Vec<(BodyId, u32)> = Vec::new();
    if let Some(f) = feature_opt(args, "feature")? {
        if s.document.feature(f).is_none() {
            return Err(ApiError::InvalidParam(format!("no feature {}", f.0)));
        }
        let bodies: Vec<BodyId> = match get(args, "body") {
            Some(v) => vec![parse_body_id(v)?],
            None => s.document.bodies().keys().copied().collect(),
        };
        wanted.extend(bodies.into_iter().map(|b| (b, f.0)));
    } else {
        for (b, n) in face_refs(s, args)? {
            let body = live(s, b)?;
            face_ids(&body, b, &[n])?;
            push_unique(&mut wanted, (b, n.feature));
        }
    }
    let mut faces: Vec<FaceRef> = Vec::new();
    for (b, feature) in wanted {
        let body = live(s, b)?;
        for f in chains::feature_faces(&body, feature) {
            push_unique(
                &mut faces,
                FaceRef {
                    body: b,
                    name: body.faces[f].name,
                },
            );
        }
    }
    Ok(apply_topology(s, mode, &faces, &[]))
}

/// `select.body_faces`: every face of the bodies.
fn body_faces(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let mode = mode_of(args, false)?;
    let mut bodies = bodies_opt(args, "bodies")?;
    if bodies.is_empty() {
        bodies = s.selection.bodies_or_owners();
    }
    if bodies.is_empty() {
        return Err(ApiError::InvalidParam(
            "select a body, face or edge first (or pass 'bodies')".into(),
        ));
    }
    let mut faces: Vec<FaceRef> = Vec::new();
    for b in bodies {
        let body = live(s, b)?;
        faces.extend(body.faces.iter().map(|(_, f)| FaceRef {
            body: b,
            name: f.name,
        }));
    }
    Ok(apply_topology(s, mode, &faces, &[]))
}

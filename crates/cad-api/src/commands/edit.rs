//! Cut, copy and paste of sketch geometry: `edit.copy`, `edit.cut`,
//! `edit.paste` and `edit.clipboard`.
//!
//! The geometry work is `cad_sketch::modify::Fragment` (the machinery of
//! Move/Copy: new points, shared corners kept shared, the constraints and
//! dimensions among the copied entities repeated, never a fix constraint).
//! This module resolves the arguments, keeps the session's clipboard
//! ([`Clip`]) and, for a paste, goes through the commit path of the other
//! sketch modify commands: the solved target sketch is edited as one change,
//! an absurd result is refused and the sketch must still solve. What belongs
//! to the document rather than to the sketch (the expressions that drive the
//! dimensions, where their texts sit) is restored on the pasted dimensions.

use super::sketch_modify::{apply, finish, map_err};
use super::*;
use crate::clipboard::{Clip, ClipSource, summary};
use cad_sketch::TextId;
use cad_sketch::modify::Fragment;
use std::collections::HashMap;

/// Runs one of the edit commands. A command that fails changes nothing.
pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let depth = s.document.undo_depth();
    let result = match name {
        "edit.copy" => copy(s, args),
        "edit.cut" => cut(s, args),
        "edit.paste" => paste(s, args),
        "edit.clipboard" => clipboard(s, args),
        other => Err(ApiError::UnknownCommand(other.to_string())),
    };
    if result.is_err() && s.document.undo_depth() > depth {
        s.document.rollback_to(depth);
        s.regenerate();
    }
    result
}

/// What `edit.copy` and `edit.cut` took.
struct Taken {
    /// The sketch it was taken from.
    sketch: FeatureId,
    /// The entities that were asked for.
    ids: Vec<EntityId>,
    /// The clip.
    clip: Clip,
}

/// The entities to copy: `entities`, else the selection. Anything but sketch
/// geometry is not supported yet.
fn entities_to_copy(s: &Session, args: &Value) -> ApiResult<Vec<EntityId>> {
    let mut ids: Vec<EntityId> = ids_opt(args, "entities")?
        .into_iter()
        .map(EntityId)
        .collect();
    if ids.is_empty() {
        ids = s.selection.sketch_entities.clone();
    }
    if ids.is_empty() {
        let sel = &s.selection;
        let other = !sel.bodies.is_empty()
            || !sel.faces.is_empty()
            || !sel.edges.is_empty()
            || !sel.features.is_empty();
        if other {
            return Err(ApiError::State(
                "only sketch geometry can be copied yet".into(),
            ));
        }
        return Err(ApiError::InvalidParam(
            "no 'entities' given and none selected".into(),
        ));
    }
    Ok(ids)
}

/// Copies entities of a sketch into a clip (the sketch is not changed).
fn take(s: &Session, args: &Value, cut: bool) -> ApiResult<Taken> {
    let ids = entities_to_copy(s, args)?;
    let sketch = s.sketch_target(feature_opt(args, "sketch")?)?;
    let sf = s.document.sketch(sketch)?;
    // What the user sees: the solved geometry, with the parameters applied.
    let solved = s
        .document
        .solved_sketch(sketch)
        .map(|x| &x.sketch)
        .unwrap_or(&sf.sketch);
    let tol = s.document.tol();
    let geometry = Fragment::copy_from(solved, &ids, &tol).map_err(map_err)?;
    let expressions = geometry
        .constraint_sources
        .iter()
        .filter_map(|(copy, from)| Some((*copy, sf.dimension_expression(*from)?.to_string())))
        .collect();
    let labels = geometry
        .constraint_sources
        .iter()
        .filter_map(|(copy, from)| Some((*copy, sf.dimension_label(*from)?)))
        .collect();
    let name = s
        .document
        .feature(sketch)
        .map(|f| f.name.clone())
        .unwrap_or_default();
    let source = ClipSource {
        sketch: sketch.0,
        name,
    };
    // The texts that come along bring the definition of their heights.
    let heights = super::sketch_text::height_expressions(s, sketch);
    let text_heights: Vec<(TextId, String)> = geometry
        .text_sources
        .iter()
        .filter_map(|(copy, from)| {
            Some((*copy, heights.iter().find(|(t, _)| t == from)?.1.clone()))
        })
        .collect();
    let mut clip = Clip::new(geometry, Some(source), cut, expressions, labels);
    clip.text_heights = text_heights;
    Ok(Taken { sketch, ids, clip })
}

/// The entities of the source sketch the clip's objects were copied from.
fn source_ids(clip: &Clip) -> Vec<u32> {
    let sources: HashMap<EntityId, EntityId> = clip.geometry.sources.iter().copied().collect();
    clip.geometry
        .top_level()
        .iter()
        .map(|id| sources.get(id).unwrap_or(id).0)
        .collect()
}

fn copy(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let t = take(s, args, false)?;
    let out = json!({
        "sketch": t.sketch.0,
        "copied": t.clip.counts().entities(),
        "entities": source_ids(&t.clip),
        "notes": t.clip.geometry.notes,
        "clipboard": t.clip.summary(),
    });
    s.clipboard = Some(t.clip);
    Ok(out)
}

fn cut(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let t = take(s, args, true)?;
    // The deletion of the Delete key, in the same undo step.
    let ids: Vec<u32> = t.ids.iter().map(|e| e.0).collect();
    let deleted = super::execute(
        s,
        "sketch.delete",
        &json!({"sketch": t.sketch.0, "entities": ids}),
    )?;
    let out = json!({
        "sketch": t.sketch.0,
        "cut": t.clip.counts().entities(),
        "entities": source_ids(&t.clip),
        "notes": t.clip.geometry.notes,
        "clipboard": t.clip.summary(),
        "regeneration": deleted["regeneration"],
    });
    s.clipboard = Some(t.clip);
    Ok(out)
}

/// How far the clip is moved: `offset`, or by `at` so that the middle of its
/// bounding box lands there; in place without either.
fn placement(clip: &Clip, args: &Value) -> ApiResult<Vec2> {
    match (vec2_opt(args, "at")?, vec2_opt(args, "offset")?) {
        (Some(_), Some(_)) => Err(ApiError::InvalidParam(
            "give 'offset' or 'at', not both".into(),
        )),
        (Some(at), None) => {
            let center = clip
                .geometry
                .center()
                .ok_or_else(|| ApiError::State("the clipboard holds no geometry".into()))?;
            Ok(at - center)
        }
        (None, Some(offset)) => Ok(offset),
        (None, None) => Ok(Vec2::ZERO),
    }
}

/// Does `expression` still mean something here, as a length or an angle?
fn check_expression(s: &Session, expression: &str, angle: bool) -> Result<(), String> {
    let env = cad_doc::expr::map_env(s.document.parameter_values());
    let value =
        cad_doc::eval_expr(expression, &env).map_err(|e| format!("cannot be read here: {e}"))?;
    match (value.unit, angle) {
        (cad_doc::Unit::None, _)
        | (cad_doc::Unit::Angle, true)
        | (cad_doc::Unit::Length, false) => Ok(()),
        (cad_doc::Unit::Angle, false) => Err("is an angle, not a length".into()),
        (cad_doc::Unit::Length, true) => Err("is a length, not an angle".into()),
    }
}

/// Gives the pasted dimensions the expressions and label places of the
/// dimensions they were copied from. An expression that cannot be read here
/// any more (it named a dimension that was cut) is left out: the dimension
/// keeps its value.
fn restore_dimension_text(
    s: &mut Session,
    sketch: FeatureId,
    clip: &Clip,
    mapping: &[(ConstraintId, ConstraintId)],
    notes: &mut Vec<String>,
) -> ApiResult<()> {
    let new_of = |c: &ConstraintId| mapping.iter().find(|(f, _)| f == c).map(|(_, n)| *n);
    let mut expressions: Vec<(ConstraintId, String)> = Vec::new();
    for (c, e) in &clip.expressions {
        let Some(n) = new_of(c) else { continue };
        let kind = s
            .document
            .sketch(sketch)?
            .sketch
            .constraints
            .get(&n)
            .filter(|k| !k.is_driven_dimension() && k.kind.is_dimension())
            .map(|k| k.kind.is_angle());
        let Some(angle) = kind else { continue };
        match check_expression(s, e, angle) {
            Ok(()) => expressions.push((n, e.clone())),
            Err(why) => notes.push(format!(
                "dimension {} keeps its value: its expression '{e}' {why}",
                n.0
            )),
        }
    }
    let labels: Vec<(ConstraintId, Vec2)> = clip
        .labels
        .iter()
        .filter_map(|(c, at)| Some((new_of(c)?, *at)))
        .filter(|(_, at)| at.is_finite() && at.length() <= cad_doc::document::MAX_LABEL_OFFSET)
        .collect();
    if expressions.is_empty() && labels.is_empty() {
        return Ok(());
    }
    s.document.edit_sketch_feature(sketch, |sf| {
        for (c, e) in expressions {
            sf.dimension_expressions.retain(|(x, _)| *x != c);
            sf.dimension_expressions.push((c, e));
        }
        for (c, at) in labels {
            sf.dimension_labels.retain(|(x, _)| *x != c);
            sf.dimension_labels.push((c, at));
        }
    })?;
    Ok(())
}

fn paste(s: &mut Session, args: &Value) -> ApiResult<Value> {
    // A clip given as an argument is pasted instead of the clipboard (and
    // becomes the clipboard): one saved with `edit.clipboard` `json`, or
    // text that came from another instance.
    let clip = match get(args, "clip") {
        Some(v) => Clip::from_value(v).map_err(ApiError::InvalidParam)?,
        None => s.clipboard.clone().ok_or_else(|| {
            ApiError::State("the clipboard is empty: copy or cut sketch geometry first".into())
        })?,
    };
    let target = s.sketch_target(feature_opt(args, "sketch")?).map_err(|_| {
        ApiError::State(
            "pasting needs an active sketch: edit a sketch first, or pass 'sketch'".into(),
        )
    })?;
    let delta = placement(&clip, args)?;
    // Is there geometry where the copies are going to land?
    let stacked = {
        let sf = s.document.sketch(target)?;
        let there = s
            .document
            .solved_sketch(target)
            .map(|x| &x.sketch)
            .unwrap_or(&sf.sketch);
        clip.lands_on(there, delta, s.document.tol().linear)
    };
    let (id, res, mut report) = apply(s, args, |sk, tol| {
        let r = clip.geometry.paste_into(sk, delta, tol)?;
        let report = r.report.clone();
        Ok((r, report))
    })?;
    if stacked {
        report.notes.push(
            "the copies lie exactly on top of geometry that is already there; \
             pass 'offset' or 'at' to place them"
                .into(),
        );
    }
    restore_dimension_text(s, id, &clip, &res.constraint_mapping, &mut report.notes)?;
    // Pasted texts get a height parameter of their own, defined as the
    // copied text's was.
    let pasted_texts: Vec<(TextId, String)> = report
        .copied_texts
        .iter()
        .filter_map(|(from, new)| {
            let e = clip.text_heights.iter().find(|(t, _)| t == from)?.1.clone();
            Some((*new, e))
        })
        .collect();
    let text_parameters = super::sketch_text::adopt_texts(s, id, &pasted_texts)?;
    s.clipboard = Some(clip.clone());
    let sources: HashMap<EntityId, EntityId> = clip.geometry.sources.iter().copied().collect();
    let constraint_sources: HashMap<ConstraintId, ConstraintId> =
        clip.geometry.constraint_sources.iter().copied().collect();
    let mapping: Vec<Value> = res
        .mapping
        .iter()
        .map(|(from, new)| json!([sources.get(from).unwrap_or(from).0, new.0]))
        .collect();
    let constraint_mapping: Vec<Value> = res
        .constraint_mapping
        .iter()
        .map(|(from, new)| json!([constraint_sources.get(from).unwrap_or(from).0, new.0]))
        .collect();
    let mut out = finish(
        s,
        id,
        &report,
        json!({
            "pasted": res.copies.len(),
            "mapping": mapping,
            "constraint_mapping": constraint_mapping,
            "offset": [round6(delta.x), round6(delta.y)],
            "texts": report.copied_texts.iter().map(|(a, b)| json!([a.0, b.0])).collect::<Vec<_>>(),
            "text_parameters": text_parameters,
            "clipboard": clip.summary(),
        }),
    )?;
    // The pasted geometry is the selection (of the sketch being edited).
    let selected = s.active_sketch == Some(id);
    if selected {
        s.selection.sketch_entities = res.copies.clone();
        s.selection.sketch_constraints.clear();
        s.revision += 1;
    }
    out["selected"] = json!(selected);
    Ok(out)
}

fn clipboard(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let mut out = summary(s.clipboard.as_ref());
    if bool_opt(args, "json", false)?
        && let Some(clip) = &s.clipboard
        && let Ok(v) = serde_json::to_value(clip)
    {
        out["clip"] = v;
    }
    Ok(out)
}

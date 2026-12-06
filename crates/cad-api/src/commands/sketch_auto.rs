//! Automatic constraints and dimensions: `sketch.auto_constrain` (the
//! AutoConstrain, and with `finish` its Finish with AutoConstrain) and
//! `sketch.auto_dimension` (Fully Define Sketch).
//!
//! The inference rules, the dimension scheme and the solver checks live in
//! `cad_sketch::auto`. The commands run them on the solved geometry of the
//! sketch (what the user sees, with parameter-driven dimensions applied),
//! store the result as one edit of the sketch feature and judge the
//! regenerated sketch the way `sketch.constrain` judges a new dimension:
//! when it no longer solves, or has more redundant equations than before,
//! the edit is dropped (and does not come back with a redo). The new
//! dimensions are ordinary driving dimensions: the regeneration names them
//! `d1`, `d2`, … like every other, and `sketch.set_dimension` can make them
//! driven.

use super::*;
use cad_sketch::auto::{
    self, AutoConstrainOptions, AutoDimensionOptions, AutoError, AutoKind, DimensionScheme,
};
use cad_sketch::{Sketch, SolveStatus};

/// Runs one of the automatic constraint commands.
pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    match name {
        "sketch.auto_constrain" => auto_constrain(s, args),
        "sketch.auto_dimension" => auto_dimension(s, args),
        other => Err(ApiError::UnknownCommand(other.to_string())),
    }
}

fn map_err(e: AutoError) -> ApiError {
    match e {
        AutoError::Unsolvable(_) => ApiError::State(e.to_string()),
        AutoError::UnknownEntity(id) => {
            ApiError::InvalidParam(format!("entity {} does not exist in the sketch", id.0))
        }
        AutoError::Invalid(m) => ApiError::InvalidParam(m),
    }
}

fn kind_names() -> String {
    AutoKind::ALL
        .iter()
        .map(|k| k.name())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The kinds to infer: every kind, or those named in `kinds` (a list, or
/// one comma-separated string; `horizontal_vertical` names both and `all`
/// every kind).
fn kinds_of(args: &Value) -> ApiResult<Vec<AutoKind>> {
    let names: Vec<String> = match get(args, "kinds") {
        None => return Ok(AutoKind::ALL.to_vec()),
        Some(Value::String(t)) => t.split(',').map(str::to_string).collect(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|v| {
                v.as_str().map(str::to_string).ok_or_else(|| {
                    ApiError::InvalidParam("'kinds' must be a list of kind names".into())
                })
            })
            .collect::<ApiResult<_>>()?,
        Some(_) => {
            return Err(ApiError::InvalidParam(
                "'kinds' must be a list of kind names".into(),
            ));
        }
    };
    let mut kinds = Vec::new();
    for name in &names {
        let key = name
            .trim()
            .to_ascii_lowercase()
            .replace([' ', '-', '/'], "_");
        match key.as_str() {
            "" => {}
            "all" => kinds.extend(AutoKind::ALL),
            "horizontal_vertical" | "hv" => {
                kinds.extend([AutoKind::Horizontal, AutoKind::Vertical])
            }
            _ => kinds.push(AutoKind::from_name(&key).ok_or_else(|| {
                ApiError::InvalidParam(format!(
                    "unknown kind '{}': use {}",
                    name.trim(),
                    kind_names()
                ))
            })?),
        }
    }
    if kinds.is_empty() {
        return Err(ApiError::InvalidParam(format!(
            "'kinds' names no kind: use {}",
            kind_names()
        )));
    }
    kinds.sort();
    kinds.dedup();
    Ok(kinds)
}

/// The distance tolerance in mm (`tolerance`) and, for `with_angle`, the
/// angle tolerance in degrees (`angle`).
fn tolerance_of(args: &Value, with_angle: bool) -> ApiResult<cad_math::Tolerance> {
    let mut tol = auto::default_tolerance();
    if let Some(t) = f64_opt(args, "tolerance")? {
        if t < 0.0 {
            return Err(ApiError::InvalidParam(
                "'tolerance' must be a distance of 0 mm or more".into(),
            ));
        }
        tol.linear = t;
    }
    if with_angle && let Some(a) = f64_opt(args, "angle")? {
        if !(0.0..=45.0).contains(&a) {
            return Err(ApiError::InvalidParam(
                "'angle' must be between 0 and 45 degrees".into(),
            ));
        }
        tol.angular = a.to_radians();
    }
    Ok(tol)
}

/// The solved geometry of the sketch: what the user sees.
fn working_copy(s: &Session, id: FeatureId) -> ApiResult<Sketch> {
    Ok(match s.document.solved_sketch(id) {
        Some(solved) => solved.sketch.clone(),
        None => s.document.sketch(id)?.sketch.clone(),
    })
}

/// Stores the edited sketch as one edit and regenerates. The sketch must
/// still solve if it did and must not have more redundant equations than
/// before; otherwise the edit is dropped.
fn commit(s: &mut Session, id: FeatureId, work: Sketch) -> ApiResult<Value> {
    let state = |s: &Session| {
        s.document
            .solved_sketch(id)
            .map(|x| (x.solve.status == SolveStatus::Ok, x.solve.redundant))
    };
    let before = state(s);
    let failed_before = s.document.status(id) == FeatureStatus::Error;
    let depth = s.document.undo_depth();
    s.document.edit_sketch(id, |sk| *sk = work)?;
    let regen = s.regenerate();
    let failed = !failed_before && s.document.status(id) == FeatureStatus::Error;
    let worse = match (before, state(s)) {
        (Some((ok0, red0)), Some((ok1, red1))) => (ok0 && !ok1) || (ok1 && red1 > red0),
        _ => false,
    };
    if failed || worse {
        s.document.rollback_to(depth);
        s.regenerate();
        return Err(ApiError::Failed(
            "the regenerated sketch did not take the result (it would no longer solve, or be \
             over-constrained); nothing was changed"
                .into(),
        ));
    }
    Ok(regen)
}

fn solve_json(s: &Session, id: FeatureId) -> Value {
    s.document
        .solved_sketch(id)
        .map(|x| {
            json!({
                "status": format!("{:?}", x.solve.status),
                "dof": x.solve.dof,
                "redundant": x.solve.redundant,
            })
        })
        .unwrap_or(Value::Null)
}

fn ids_json(ids: &[EntityId]) -> Vec<u32> {
    ids.iter().map(|e| e.0).collect()
}

// ---------------------------------------------------------------------
// sketch.auto_constrain
// ---------------------------------------------------------------------

fn auto_constrain(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = s.sketch_target(feature_opt(args, "sketch")?)?;
    let opts = AutoConstrainOptions {
        kinds: kinds_of(args)?,
        tol: tolerance_of(args, true)?,
    };
    let finish = bool_opt(args, "finish", false)?;
    let outcome = constrain_sketch(s, id, &opts);
    if !finish {
        return outcome;
    }
    // Finish with AutoConstrain: the sketch is finished whatever happened,
    // and the result says when nothing was applied.
    let mut v = match outcome {
        Ok(v) => v,
        Err(e) => json!({
            "sketch": id.0,
            "added": 0,
            "note": format!("AutoConstrain applied nothing: {e}"),
        }),
    };
    let finished = s.active_sketch == Some(id);
    if finished {
        s.active_sketch = None;
        s.selection.sketch_entities.clear();
        s.selection.sketch_constraints.clear();
        s.revision += 1;
    }
    v["finished"] = json!(finished);
    Ok(v)
}

fn constrain_sketch(
    s: &mut Session,
    id: FeatureId,
    opts: &AutoConstrainOptions,
) -> ApiResult<Value> {
    let mut work = working_copy(s, id)?;
    let r = auto::auto_constrain(&mut work, opts).map_err(map_err)?;
    let constraints: Vec<Value> = r
        .added
        .iter()
        .map(|(cid, rule)| {
            let k = &work.constraints[cid].kind;
            json!({
                "id": cid.0,
                "kind": k.name(),
                "rule": rule.name(),
                "entities": ids_json(&k.references()),
            })
        })
        .collect();
    let mut by_kind = Map::new();
    for k in &opts.kinds {
        by_kind.insert(k.name().to_string(), json!(r.count(*k)));
    }
    let regen = if r.added.is_empty() {
        Value::Null
    } else {
        commit(s, id, work)?
    };
    let dof = s
        .document
        .solved_sketch(id)
        .map_or(r.dof_after, |x| x.solve.dof);
    let mut v = json!({
        "sketch": id.0,
        "added": r.added.len(),
        "by_kind": by_kind,
        "constraints": constraints,
        "tried": r.tried,
        "redundant": r.redundant,
        "rejected": r.rejected,
        "dof_before": r.dof_before,
        "dof": dof,
        "max_move": round6(r.max_move),
        "tolerance": opts.tol.linear,
        "angle": round6(opts.tol.angular.to_degrees()),
        "kinds": opts.kinds.iter().map(|k| k.name()).collect::<Vec<_>>(),
        "solve": solve_json(s, id),
        "regeneration": regen,
    });
    if r.added.is_empty() {
        v["note"] = json!("nothing to add: no constraint the geometry nearly satisfies is missing");
    }
    Ok(v)
}

// ---------------------------------------------------------------------
// sketch.auto_dimension
// ---------------------------------------------------------------------

/// The `datum` argument: a point id, or `"origin"`.
fn datum_of(args: &Value) -> ApiResult<Option<EntityId>> {
    match get(args, "datum") {
        None => Ok(None),
        Some(Value::String(t)) if t.trim().eq_ignore_ascii_case("origin") => {
            Ok(Some(Sketch::ORIGIN))
        }
        Some(_) => {
            let n = int_req(args, "datum")?;
            u32::try_from(n)
                .map(|n| Some(EntityId(n)))
                .map_err(|_| ApiError::InvalidParam("'datum' must be a point id".into()))
        }
    }
}

fn auto_dimension(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = s.sketch_target(feature_opt(args, "sketch")?)?;
    let scheme = match str_opt(args, "scheme")? {
        None => DimensionScheme::Baseline,
        Some(t) => DimensionScheme::from_name(t).ok_or_else(|| {
            ApiError::InvalidParam(format!("unknown scheme '{t}': use baseline or chain"))
        })?,
    };
    let opts = AutoDimensionOptions {
        entities: ids_opt(args, "entities")?
            .into_iter()
            .map(EntityId)
            .collect(),
        datum: datum_of(args)?,
        scheme,
        tol: tolerance_of(args, false)?,
    };
    let mut work = working_copy(s, id)?;
    let r = auto::auto_dimension(&mut work, &opts).map_err(map_err)?;
    let alignments: Vec<Value> = r
        .constraints
        .iter()
        .map(|cid| {
            let k = &work.constraints[cid].kind;
            json!({"id": cid.0, "kind": k.name(), "entities": ids_json(&k.references())})
        })
        .collect();
    let changed = !(r.dimensions.is_empty() && r.constraints.is_empty());
    let regen = if changed {
        commit(s, id, work)?
    } else {
        Value::Null
    };
    // The regeneration named the dimensions; describe them now.
    let sf = s.document.sketch(id)?;
    let solved = s.document.solved_sketch(id);
    let sk = solved.map_or(&sf.sketch, |x| &x.sketch);
    let dimensions: Vec<Value> = r
        .dimensions
        .iter()
        .filter_map(|cid| {
            let c = sk.constraints.get(cid)?;
            let value = c
                .kind
                .value()
                .map(|v| if c.kind.is_angle() { v.to_degrees() } else { v });
            let mut v = json!({
                "constraint": cid.0,
                "kind": c.kind.name(),
                "entities": ids_json(&c.kind.references()),
                "value": value.map(round6),
            });
            dimensions::dimension_fields(&mut v, sf, sk, *cid, c);
            Some(v)
        })
        .collect();
    let dof = solved.map_or(r.dof_after, |x| x.solve.dof);
    let mut v = json!({
        "sketch": id.0,
        "added": dimensions.len() + alignments.len(),
        "dimensions": dimensions,
        "constraints": alignments,
        "dof_before": r.dof_before,
        "dof": dof,
        "fully_constrained": dof == 0,
        "datum": r.datum.map(|d| d.0),
        "scheme": scheme.name(),
        "tried": r.tried,
        "redundant": r.redundant,
        "rejected": r.rejected,
        "solve": solve_json(s, id),
        "regeneration": regen,
    });
    if !changed {
        v["note"] = json!(if r.dof_before == 0 {
            "the sketch is fully constrained already"
        } else {
            "no dimension could be added without over-constraining the sketch"
        });
    }
    Ok(v)
}

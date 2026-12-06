//! Sketch modify commands: fillet, chamfer, trim, extend, break, offset,
//! mirror, the sketch patterns, scale, move/copy and blend curves.
//!
//! The geometry and constraint logic lives in `cad_sketch::modify`. Each
//! command here resolves its arguments, runs the tool on the *solved*
//! geometry of the sketch (what the user sees, with parameter-driven
//! dimensions applied), commits the result as one edit of the sketch
//! feature and describes what changed.

use super::*;
use cad_math::Tolerance;
use cad_sketch::modify::{self, ModifyError, ModifyReport, TransformStatus};
use cad_sketch::{Sketch, SolveStatus, TextId};
use std::collections::HashSet;

/// Runs one of the sketch modify commands. A value written `Name=expr`
/// (an inline parameter, typed into a value box) creates the user
/// parameter `Name` first and is then read as `Name`. A command that fails
/// changes nothing, a parameter it created included.
pub(super) fn run(s: &mut Session, name: &str, args: &Value) -> ApiResult<Value> {
    let depth = s.document.undo_depth();
    let result = inline_parameters(s, args).and_then(|args| {
        let args = &args;
        match name {
            "sketch.fillet" => fillet(s, args),
            "sketch.trim" => trim(s, args),
            "sketch.extend" => extend(s, args),
            "sketch.break" => break_curve(s, args),
            "sketch.offset" => offset(s, args),
            "sketch.mirror" => mirror(s, args),
            "sketch.pattern_rectangular" => pattern_rectangular(s, args),
            "sketch.pattern_circular" => pattern_circular(s, args),
            "sketch.pattern_edit" => pattern_edit(s, args),
            "sketch.chamfer" => chamfer(s, args),
            "sketch.scale" => scale(s, args),
            "sketch.move" => move_entities(s, args),
            "sketch.blend" => blend(s, args),
            "sketch.spline_close" => spline_close(s, args),
            "sketch.spline_insert_point" => spline_insert_point(s, args),
            "sketch.spline_handle" => spline_handle(s, args),
            "sketch.spline_degree" => spline_degree(s, args),
            "sketch.spline_convert" => spline_convert(s, args),
            "sketch.spline_curvature_handle" => spline_curvature_handle(s, args),
            other => Err(ApiError::UnknownCommand(other.to_string())),
        }
    });
    if result.is_err() && s.document.undo_depth() > depth {
        s.document.rollback_to(depth);
        s.regenerate();
    }
    result
}

/// The arguments of the modify commands that take expressions, and the
/// unit a plain number in them has.
const EXPRESSION_ARGS: &[(&str, cad_doc::Unit)] = &[
    ("radius", cad_doc::Unit::Length),
    ("distance", cad_doc::Unit::Length),
    ("distance2", cad_doc::Unit::Length),
    ("angle", cad_doc::Unit::Angle),
    ("factor", cad_doc::Unit::None),
];

/// Creates the user parameters of `Name=expr` values (see [`run`]) and
/// returns the arguments with each such value replaced by its name.
fn inline_parameters(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let mut out = args.clone();
    let mut created = false;
    for (key, unit) in EXPRESSION_ARGS {
        if let Some(Value::String(t)) = get(args, key)
            && t.contains('=')
        {
            let (name, rhs) = super::dimensions::inline_parameter(t)?;
            super::dimensions::create_inline_parameter(s, &name, &rhs, *unit)?;
            out[*key] = json!(name);
            created = true;
        }
    }
    if created {
        // The commands read parameter values from the last regeneration.
        s.regenerate();
    }
    Ok(out)
}

pub(super) fn map_err(e: ModifyError) -> ApiError {
    match e {
        ModifyError::NoSolution(m) => ApiError::Failed(m),
        ModifyError::Unsupported(m) | ModifyError::Invalid(m) => ApiError::InvalidParam(m),
        ModifyError::UnknownEntity(id) => {
            ApiError::InvalidParam(format!("entity {} does not exist in the sketch", id.0))
        }
    }
}

/// Runs a modify tool on a copy of the solved sketch and, if it succeeds,
/// stores the result in the sketch feature (one edit). The tool returns its
/// own result and the report of what it changed. Dimension expressions move
/// over to the dimensions that replaced theirs, and those of constraints the
/// tool removed are dropped with them.
pub(super) fn apply<R>(
    s: &mut Session,
    args: &Value,
    tool: impl FnOnce(&mut Sketch, &Tolerance) -> Result<(R, ModifyReport), ModifyError>,
) -> ApiResult<(FeatureId, R, ModifyReport)> {
    apply_unless(s, args, |sk, tol| {
        tool(sk, tol).map(|(result, report)| (result, report, true))
    })
}

/// [`apply`] for tools that may decline to change anything (a blocked move
/// or scale): when the tool says not to commit, the sketch is left alone and
/// no undo step is recorded, but the tool's result is still returned.
fn apply_unless<R>(
    s: &mut Session,
    args: &Value,
    tool: impl FnOnce(&mut Sketch, &Tolerance) -> Result<(R, ModifyReport, bool), ModifyError>,
) -> ApiResult<(FeatureId, R, ModifyReport)> {
    let id = s.sketch_target(feature_opt(args, "sketch")?)?;
    let tol = s.document.tol();
    let (mut work, was_solvable) = match s.document.solved_sketch(id) {
        Some(solved) => (
            solved.sketch.clone(),
            solved.solve.status == SolveStatus::Ok,
        ),
        None => (s.document.sketch(id)?.sketch.clone(), true),
    };
    let extent_before = extent(&work);
    let (result, report, commit) = tool(&mut work, &tol).map_err(map_err)?;
    if !commit {
        return Ok((id, result, report));
    }
    // Absurd arguments (an offset of 1e12 mm, a spacing of a million
    // kilometres) would make the sketch unusable; refuse them instead of
    // storing the result.
    let extent_after = extent(&work);
    if !extent_after.is_finite()
        || (extent_after > MAX_RESULT_EXTENT && extent_after > 100.0 * extent_before.max(1.0))
    {
        return Err(ApiError::InvalidParam(format!(
            "the result would be {extent_after:.3e} mm across; check the distances"
        )));
    }
    // Settle the geometry on the constraints (the tools place it exactly, so
    // this normally changes nothing). A sketch that solved before must still
    // solve.
    let solved = cad_sketch::solve(&mut work);
    if was_solvable && solved.status != SolveStatus::Ok {
        return Err(ApiError::Failed(format!(
            "the result does not solve ({:?}); nothing was changed",
            solved.status
        )));
    }
    let alive: HashSet<ConstraintId> = work.constraints.keys().copied().collect();
    s.document.edit_sketch(id, |sk| *sk = work)?;
    let expressions = s.document.sketch(id)?.dimension_expressions.clone();
    for (old, new) in &report.replaced_constraints {
        if let Some((_, e)) = expressions.iter().find(|(c, _)| c == old) {
            s.document.set_dimension_expression(id, *new, e)?;
        }
    }
    for (c, _) in &expressions {
        if !alive.contains(c) {
            s.document.set_dimension_expression(id, *c, "")?;
        }
    }
    // Model parameter names (and label positions) move over too, so
    // references to a replaced dimension (`d3` in an extrude distance) keep
    // working.
    let sf = s.document.sketch(id)?;
    let replaced = |c: &ConstraintId| report.replaced_constraints.iter().any(|(old, _)| old == c);
    let renamed = sf.dimension_names.iter().any(|(c, _)| replaced(c))
        || sf.dimension_labels.iter().any(|(c, _)| replaced(c));
    if renamed {
        s.document.edit_sketch_feature(id, |sf| {
            let new_of = |c: &ConstraintId| {
                report
                    .replaced_constraints
                    .iter()
                    .find(|(old, _)| old == c)
                    .map(|(_, new)| *new)
            };
            for (c, _) in sf.dimension_names.iter_mut() {
                if let Some(new) = new_of(c) {
                    *c = new;
                }
            }
            for (c, _) in sf.dimension_labels.iter_mut() {
                if let Some(new) = new_of(c) {
                    *c = new;
                }
            }
        })?;
    }
    Ok((id, result, report))
}

/// Results larger than this (and much larger than the sketch was) are
/// refused: 1 km.
pub(super) const MAX_RESULT_EXTENT: f64 = 1.0e6;

/// Diagonal of the bounding box of a sketch (0 when empty).
pub(super) fn extent(sk: &Sketch) -> f64 {
    let bb = sk.bbox();
    if bb.is_empty() { 0.0 } else { bb.diagonal() }
}

pub(super) fn id_list(ids: &[EntityId]) -> Vec<u32> {
    ids.iter().map(|e| e.0).collect()
}

/// Regenerates and describes the outcome of a modify command.
pub(super) fn finish(
    s: &mut Session,
    id: FeatureId,
    report: &ModifyReport,
    extra: Value,
) -> ApiResult<Value> {
    let regen = s.regenerate();
    let solved = s.document.solved_sketch(id);
    let profiles = solved.map(|x| x.profiles.len()).unwrap_or(0);
    let solve =
        solved.map(|x| json!({"status": format!("{:?}", x.solve.status), "dof": x.solve.dof}));
    let dropped: Vec<Value> = report
        .dropped_constraints
        .iter()
        .map(|(cid, k)| {
            json!({
                "id": cid.0,
                "kind": k.name(),
                "entities": k.references().iter().map(|e| e.0).collect::<Vec<_>>(),
            })
        })
        .collect();
    let mut v = json!({
        "sketch": id.0,
        "entities": id_list(&report.created),
        "created": id_list(&report.created),
        "modified": id_list(&report.modified),
        "removed": id_list(&report.removed),
        "constraints": report.added_constraints.iter().map(|c| c.0).collect::<Vec<_>>(),
        "dropped_constraints": dropped,
        "replaced_constraints": report
            .replaced_constraints
            .iter()
            .map(|(old, new)| json!([old.0, new.0]))
            .collect::<Vec<_>>(),
        "notes": report.notes,
        "profiles": profiles,
        "solve": solve,
        "regeneration": regen,
    });
    if let (Some(obj), Some(more)) = (v.as_object_mut(), extra.as_object()) {
        for (k, val) in more {
            obj.insert(k.clone(), val.clone());
        }
    }
    Ok(v)
}

/// A length argument: a number or an expression of parameters. Returns the
/// value in millimetres and the expression text when it was not a plain
/// number.
fn length_arg(s: &Session, v: &Value, key: &str) -> ApiResult<(f64, Option<String>)> {
    let bad = || ApiError::InvalidParam(format!("'{key}' must be a number or an expression"));
    match v {
        Value::Number(n) => Ok((n.as_f64().ok_or_else(bad)?, None)),
        Value::String(t) => {
            let t = t.trim();
            if let Ok(x) = t.parse::<f64>() {
                return Ok((x, None));
            }
            let val = cad_doc::eval_expr(t, &cad_doc::expr::map_env(s.document.parameter_values()))
                .map_err(|e| ApiError::InvalidParam(format!("'{key}': {e}")))?;
            match val.unit {
                cad_doc::Unit::Angle => Err(ApiError::InvalidParam(format!(
                    "'{key}' must be a length, '{t}' is an angle"
                ))),
                _ => Ok((val.value, Some(t.to_string()))),
            }
        }
        _ => Err(bad()),
    }
}

/// An angle argument: a number of degrees or an expression (plain numbers
/// in it are degrees, as in dimensions). Returns radians and the expression
/// text when it was not a plain number.
fn angle_arg(s: &Session, v: &Value, key: &str) -> ApiResult<(f64, Option<String>)> {
    let bad = || ApiError::InvalidParam(format!("'{key}' must be a number or an expression"));
    match v {
        Value::Number(n) => Ok((n.as_f64().ok_or_else(bad)?.to_radians(), None)),
        Value::String(t) => {
            let t = t.trim();
            if let Ok(x) = t.parse::<f64>() {
                return Ok((x.to_radians(), None));
            }
            let val = cad_doc::eval_expr(t, &cad_doc::expr::map_env(s.document.parameter_values()))
                .map_err(|e| ApiError::InvalidParam(format!("'{key}': {e}")))?;
            match val.unit {
                cad_doc::Unit::Angle => Ok((val.value, Some(t.to_string()))),
                cad_doc::Unit::None => Ok((val.value.to_radians(), Some(t.to_string()))),
                cad_doc::Unit::Length => Err(ApiError::InvalidParam(format!(
                    "'{key}' must be an angle, '{t}' is a length"
                ))),
            }
        }
        _ => Err(bad()),
    }
}

/// A plain-number argument that may be written as an expression of
/// parameters (a scale factor).
fn factor_arg(s: &Session, v: &Value, key: &str) -> ApiResult<f64> {
    let bad = || ApiError::InvalidParam(format!("'{key}' must be a number or an expression"));
    match v {
        Value::Number(n) => n.as_f64().ok_or_else(bad),
        Value::String(t) => {
            let t = t.trim();
            if let Ok(x) = t.parse::<f64>() {
                return Ok(x);
            }
            let val = cad_doc::eval_expr(t, &cad_doc::expr::map_env(s.document.parameter_values()))
                .map_err(|e| ApiError::InvalidParam(format!("'{key}': {e}")))?;
            match val.unit {
                cad_doc::Unit::None => Ok(val.value),
                _ => Err(ApiError::InvalidParam(format!(
                    "'{key}' must be a plain number, '{t}' has a unit"
                ))),
            }
        }
        _ => Err(bad()),
    }
}

/// Entity ids from `entities`, falling back to the sketch selection.
fn entity_list(s: &Session, args: &Value) -> ApiResult<Vec<EntityId>> {
    let mut ids: Vec<EntityId> = ids_opt(args, "entities")?
        .into_iter()
        .map(EntityId)
        .collect();
    if ids.is_empty() {
        ids = s.selection.sketch_entities.clone();
    }
    if ids.is_empty() {
        return Err(ApiError::InvalidParam(
            "no 'entities' given and none selected".into(),
        ));
    }
    Ok(ids)
}

fn entity_arg(args: &Value, key: &str) -> ApiResult<Option<EntityId>> {
    match int_opt(args, key)? {
        None => Ok(None),
        Some(n) => u32::try_from(n)
            .map(|n| Some(EntityId(n)))
            .map_err(|_| ApiError::InvalidParam(format!("'{key}' must be an entity id"))),
    }
}

/// The curve to act on: the one named, else the curve nearest to the pick.
fn curve_near(sk: &Sketch, named: Option<EntityId>, at: Vec2) -> Result<EntityId, ModifyError> {
    if let Some(id) = named {
        return Ok(id);
    }
    let bb = sk.bbox();
    let extent = if bb.is_empty() { 0.0 } else { bb.diagonal() };
    sk.nearest_curve(at, (extent * 0.05).max(1.0))
        .map(|(id, _, _)| id)
        .ok_or_else(|| ModifyError::NoSolution("there is no curve near the picked point".into()))
}

fn count_arg(args: &Value, key: &str, default: i64) -> ApiResult<usize> {
    let n = int_opt(args, key)?.unwrap_or(default);
    if !(1..=2000).contains(&n) {
        return Err(ApiError::InvalidParam(format!(
            "'{key}' must be between 1 and 2000"
        )));
    }
    Ok(n as usize)
}

// ---------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------

/// The `continuity` argument of `sketch.blend`.
fn continuity_arg(args: &Value) -> ApiResult<modify::Continuity> {
    match str_opt(args, "continuity")?.map(|c| c.trim().to_ascii_lowercase()) {
        None => Ok(modify::Continuity::Tangent),
        Some(c) => match c.as_str() {
            "g1" | "tangent" => Ok(modify::Continuity::Tangent),
            "g2" | "curvature" => Ok(modify::Continuity::Curvature),
            other => Err(ApiError::InvalidParam(format!(
                "unknown continuity '{other}' (use g1 or g2)"
            ))),
        },
    }
}

/// `sketch.blend`: Blend Curve between the ends of two curves.
fn blend(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let ids = entity_list(s, args)?;
    let &[a, b] = ids.as_slice() else {
        return Err(ApiError::InvalidParam(format!(
            "a blend joins two curves; 'entities' (or the selection) has {}",
            ids.len()
        )));
    };
    let picks = match get(args, "picks") {
        None => None,
        Some(_) => match points_req(args, "picks")?.as_slice() {
            [pa, pb] => Some([*pa, *pb]),
            other => {
                return Err(ApiError::InvalidParam(format!(
                    "'picks' needs one point per curve, got {}",
                    other.len()
                )));
            }
        },
    };
    let continuity = continuity_arg(args)?;
    let construction = bool_opt(args, "construction", false)?;
    let (id, res, report) = apply(s, args, |sk, tol| {
        let r = modify::blend_picked(sk, a, b, picks, continuity, tol)?;
        if construction {
            sk.set_construction(r.spline, true);
        }
        let report = r.report.clone();
        Ok((r, report))
    })?;
    let extra = json!({
        "spline": res.spline.0,
        "control_points": id_list(&res.control_points),
        "joined": id_list(&res.joined),
        "joints": res.joints.iter().map(|c| c.0).collect::<Vec<_>>(),
        "continuity": continuity.arg(),
    });
    finish(s, id, &report, extra)
}

fn fillet(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let ids = entity_list(s, args)?;
    let (radius, expr) = length_arg(s, req(args, "radius")?, "radius")?;
    let picks = if get(args, "picks").is_some() {
        points_req(args, "picks")?
    } else {
        Vec::new()
    };
    let (id, res, report) = apply(s, args, |sk, tol| {
        let (a, b) = match ids.as_slice() {
            [a, b] => (*a, *b),
            [corner] => {
                let curves = modify::corner_curves(sk, *corner, tol)?;
                match curves.as_slice() {
                    [a, b] => (*a, *b),
                    other => {
                        return Err(ModifyError::Invalid(format!(
                            "point {} is the end of {} lines/arcs; a corner fillet needs exactly two",
                            corner.0,
                            other.len()
                        )));
                    }
                }
            }
            _ => {
                return Err(ModifyError::Invalid(
                    "'entities' must name two curves or one corner point".into(),
                ));
            }
        };
        let r = modify::fillet(sk, a, b, radius, &picks, tol)?;
        let report = r.report.clone();
        Ok((r, report))
    })?;
    if let Some(e) = expr {
        s.document
            .set_dimension_expression(id, res.radius_constraint, &e)?;
    }
    let extra = json!({
        "arc": res.arc.0,
        "center": v2(res.center),
        "radius": round6(radius),
        "radius_constraint": res.radius_constraint.0,
        "tangent_points": [v2(res.tangent_points[0]), v2(res.tangent_points[1])],
        "virtual_sharp": res.virtual_sharp.map(|p| p.0),
    });
    finish(s, id, &report, extra)
}

fn trim(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let at = vec2_req(args, "at")?;
    let named = entity_arg(args, "entity")?;
    let (id, (), report) = apply(s, args, |sk, tol| {
        let curve = curve_near(sk, named, at)?;
        let report = modify::trim(sk, curve, at, tol)?;
        Ok(((), report))
    })?;
    finish(s, id, &report, json!({}))
}

fn extend(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let at = vec2_req(args, "at")?;
    let named = entity_arg(args, "entity")?;
    let (id, (), report) = apply(s, args, |sk, tol| {
        let curve = curve_near(sk, named, at)?;
        let report = modify::extend(sk, curve, at, tol)?;
        Ok(((), report))
    })?;
    finish(s, id, &report, json!({}))
}

fn break_curve(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let at = vec2_req(args, "at")?;
    let at2 = vec2_opt(args, "at2")?;
    let named = entity_arg(args, "entity")?;
    let (id, (), report) = apply(s, args, |sk, tol| {
        let curve = curve_near(sk, named, at)?;
        let report = modify::break_curve(sk, curve, at, at2, tol)?;
        Ok(((), report))
    })?;
    finish(s, id, &report, json!({}))
}

/// The spline to edit: the one named, else the spline nearest to `at`.
fn spline_near(
    sk: &Sketch,
    named: Option<EntityId>,
    at: Option<Vec2>,
) -> Result<EntityId, ModifyError> {
    if let Some(id) = named {
        return Ok(id);
    }
    let Some(at) = at else {
        return Err(ModifyError::Invalid(
            "name the spline ('entity') or a point near it ('at')".into(),
        ));
    };
    let near = curve_near(sk, None, at)?;
    if matches!(
        sk.entities.get(&near),
        Some(cad_sketch::Entity::Spline { .. })
    ) {
        Ok(near)
    } else {
        Err(ModifyError::NoSolution(
            "there is no spline near the picked point".into(),
        ))
    }
}

fn spline_close(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let named = entity_arg(args, "entity")?;
    let at = vec2_opt(args, "at")?;
    let flag = match get(args, "closed") {
        None => None,
        Some(_) => Some(bool_opt(args, "closed", true)?),
    };
    let (id, closed, report) = apply(s, args, |sk, _| {
        let spline = spline_near(sk, named, at)?;
        let was = matches!(
            sk.entities.get(&spline),
            Some(cad_sketch::Entity::Spline { closed: true, .. })
        );
        let closed = flag.unwrap_or(!was);
        let report = modify::set_spline_closed(sk, spline, closed)?;
        Ok((closed, report))
    })?;
    finish(s, id, &report, json!({"closed": closed}))
}

fn spline_insert_point(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let at = vec2_req(args, "at")?;
    let named = entity_arg(args, "entity")?;
    let (id, point, report) = apply(s, args, |sk, _| {
        let spline = spline_near(sk, named, Some(at))?;
        let (report, point) = modify::insert_spline_point(sk, spline, at)?;
        Ok((point, report))
    })?;
    finish(s, id, &report, json!({"point": point.0}))
}

fn spline_handle(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let point = EntityId(int_req(args, "point")? as u32);
    let named = entity_arg(args, "entity")?;
    let length = match get(args, "length") {
        None => None,
        Some(_) => Some(length_arg(s, req(args, "length")?, "length")?.0),
    };
    let flag = match get(args, "active") {
        None => None,
        Some(_) => Some(bool_opt(args, "active", true)?),
    };
    let (id, line, report) = apply(s, args, |sk, _| {
        // The fit point spline the point belongs to.
        let spline = match named {
            Some(id) => id,
            None => sk
                .entities
                .iter()
                .find(|(_, e)| matches!(e, cad_sketch::Entity::Spline { fit: true, points, .. } if points.contains(&point)))
                .map(|(id, _)| *id)
                .ok_or_else(|| ModifyError::Invalid(format!("point {} is not a fit point of a spline", point.0)))?,
        };
        let index = modify::spline_point_index(sk, spline, point).ok_or_else(|| {
            ModifyError::Invalid(format!(
                "point {} is not a point of spline {}",
                point.0, spline.0
            ))
        })?;
        let active = flag.unwrap_or_else(|| {
            !matches!(sk.entities.get(&spline), Some(cad_sketch::Entity::Spline { handles, .. }) if handles.iter().any(|(i, _)| *i == index))
        });
        let (report, line) = modify::set_spline_handle(sk, spline, index, active, length)?;
        Ok((line, report))
    })?;
    finish(s, id, &report, json!({"handle": line.map(|l| l.0)}))
}

fn spline_curvature_handle(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let point = EntityId(int_req(args, "point")? as u32);
    let named = entity_arg(args, "entity")?;
    let radius = match get(args, "radius") {
        None => None,
        Some(_) => Some(length_arg(s, req(args, "radius")?, "radius")?.0),
    };
    let flag = match get(args, "active") {
        None => None,
        Some(_) => Some(bool_opt(args, "active", true)?),
    };
    let (id, arc, report) = apply(s, args, |sk, _| {
        let spline = fit_spline_of(sk, named, point)?;
        let index = modify::spline_point_index(sk, spline, point).ok_or_else(|| {
            ModifyError::Invalid(format!(
                "point {} is not a point of spline {}",
                point.0, spline.0
            ))
        })?;
        let active = flag.unwrap_or_else(|| sk.curvature_handle(spline, index).is_none());
        let (report, arc) = modify::set_spline_curvature_handle(sk, spline, index, active, radius)?;
        Ok((arc, report))
    })?;
    finish(s, id, &report, json!({"arc": arc.map(|a| a.0)}))
}

/// The fit point spline `point` belongs to (the one named, if any).
fn fit_spline_of(
    sk: &Sketch,
    named: Option<EntityId>,
    point: EntityId,
) -> Result<EntityId, ModifyError> {
    if let Some(id) = named {
        return Ok(id);
    }
    sk.entities
        .iter()
        .find(|(_, e)| {
            matches!(e, cad_sketch::Entity::Spline { fit: true, points, .. } if points.contains(&point))
        })
        .map(|(id, _)| *id)
        .ok_or_else(|| {
            ModifyError::Invalid(format!("point {} is not a fit point of a spline", point.0))
        })
}

fn spline_degree(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let named = entity_arg(args, "entity")?;
    let at = vec2_opt(args, "at")?;
    let degree = int_req(args, "degree")?;
    if !(1..=5).contains(&degree) {
        return Err(ApiError::InvalidParam(
            "'degree' must be between 1 and 5 (the desktop application offers 3 and 5)".into(),
        ));
    }
    let (id, points, report) = apply(s, args, |sk, tol| {
        let spline = spline_near(sk, named, at)?;
        let report = modify::set_spline_degree(sk, spline, degree as usize, tol)?;
        Ok((sk.spline_points(spline).len(), report))
    })?;
    finish(
        s,
        id,
        &report,
        json!({"degree": degree, "control_points": points}),
    )
}

fn spline_convert(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let named = entity_arg(args, "entity")?;
    let at = vec2_opt(args, "at")?;
    let to = match get(args, "to").and_then(Value::as_str) {
        None => None,
        Some("fit" | "fit_point") => Some(true),
        Some("control" | "control_point") => Some(false),
        Some(other) => {
            return Err(ApiError::InvalidParam(format!(
                "'to' must be 'fit' or 'control', not '{other}'"
            )));
        }
    };
    let (id, fit, report) = apply(s, args, |sk, tol| {
        let spline = spline_near(sk, named, at)?;
        let was_fit = matches!(
            sk.entities.get(&spline),
            Some(cad_sketch::Entity::Spline { fit: true, .. })
        );
        let to_fit = to.unwrap_or(!was_fit);
        let report = modify::convert_spline(sk, spline, to_fit, tol)?;
        Ok((to_fit, report))
    })?;
    finish(
        s,
        id,
        &report,
        json!({"type": if fit { "fit_point" } else { "control_point" }}),
    )
}

fn offset(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let (distance, expr) = length_arg(s, req(args, "distance")?, "distance")?;
    let mut ids = entity_list(s, args)?;
    if ids_opt(args, "entities")?.is_empty() {
        // A selection often carries end points along; they are not curves.
        let sk = &s
            .document
            .sketch(s.sketch_target(feature_opt(args, "sketch")?)?)?
            .sketch;
        ids.retain(|id| sk.is_curve(*id));
    }
    let opts = modify::OffsetOptions {
        distance,
        toward: vec2_opt(args, "toward")?,
        chain: bool_opt(args, "chain", true)?,
        construction: match get(args, "construction") {
            None => None,
            Some(_) => Some(bool_opt(args, "construction", false)?),
        },
    };
    let (id, res, report) = apply(s, args, |sk, tol| {
        let r = modify::offset(sk, &ids, &opts, tol)?;
        let report = r.report.clone();
        Ok((r, report))
    })?;
    if let Some(e) = expr {
        // Dimensions are magnitudes; the sign only chooses the side.
        for c in &res.distance_constraints {
            s.document
                .set_dimension_expression(id, *c, &format!("abs({e})"))?;
        }
    }
    let extra = json!({
        "chains": res.chains.iter().map(|c| id_list(c)).collect::<Vec<_>>(),
        "distance_constraints": res.distance_constraints.iter().map(|c| c.0).collect::<Vec<_>>(),
        "associative": true,
    });
    finish(s, id, &report, extra)
}

fn copy_extra(res: &modify::CopyResult) -> Value {
    json!({
        "copies": res.copies.iter().map(|c| id_list(c)).collect::<Vec<_>>(),
        "mapping": res.mapping.iter().map(|(a, b)| json!([a.0, b.0])).collect::<Vec<_>>(),
    })
}

/// The height expressions of the texts of the sketch a command is about to
/// change (for [`texts_extra`]).
fn text_heights(s: &Session, args: &Value) -> Vec<(TextId, String)> {
    match feature_opt(args, "sketch") {
        Ok(explicit) => s
            .sketch_target(explicit)
            .map(|id| super::sketch_text::height_expressions(s, id))
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// A command that copied geometry carried along the texts whose frame or path
/// it copied: each copy gets a height parameter of its own (see
/// `sketch_text`). Returns what to add to the command's result.
fn texts_extra(
    s: &mut Session,
    sketch: FeatureId,
    before: &[(TextId, String)],
    report: &ModifyReport,
    mut extra: Value,
) -> ApiResult<Value> {
    if report.copied_texts.is_empty() {
        return Ok(extra);
    }
    let names = super::sketch_text::adopt_copies(s, sketch, before, &report.copied_texts)?;
    extra["copied_texts"] = json!(
        report
            .copied_texts
            .iter()
            .map(|(a, b)| json!([a.0, b.0]))
            .collect::<Vec<_>>()
    );
    extra["text_parameters"] = json!(names);
    Ok(extra)
}

fn mirror(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let axis =
        entity_arg(args, "axis")?.ok_or_else(|| ApiError::InvalidParam("missing 'axis'".into()))?;
    let ids = entity_list(s, args)?;
    let heights = text_heights(s, args);
    let (id, res, report) = apply(s, args, |sk, tol| {
        let r = modify::mirror(sk, &ids, axis, tol)?;
        let report = r.report.clone();
        Ok((r, report))
    })?;
    let extra = texts_extra(s, id, &heights, &report, copy_extra(&res))?;
    finish(s, id, &report, extra)
}

/// A count argument: an integer or an expression (a plain number). Returns
/// the count and the expression when it was not a plain integer.
fn count_expr_arg(
    s: &Session,
    args: &Value,
    key: &str,
    default: i64,
) -> ApiResult<(usize, Option<String>)> {
    let Some(v) = get(args, key) else {
        return Ok((count_arg(args, key, default)?, None));
    };
    let text = match v {
        Value::Number(_) => return Ok((count_arg(args, key, default)?, None)),
        Value::String(t) => t.trim(),
        _ => {
            return Err(ApiError::InvalidParam(format!(
                "'{key}' must be an integer or an expression"
            )));
        }
    };
    if let Ok(n) = text.parse::<i64>() {
        return Ok((count_arg(&json!({ key: n }), key, default)?, None));
    }
    let val = cad_doc::eval_expr(text, &cad_doc::expr::map_env(s.document.parameter_values()))
        .map_err(|e| ApiError::InvalidParam(format!("'{key}': {e}")))?;
    if val.unit != cad_doc::Unit::None || !(1.0..=2000.0).contains(&val.value) {
        return Err(ApiError::InvalidParam(format!(
            "'{key}' must be a plain number between 1 and 2000, '{text}' is not"
        )));
    }
    Ok((val.value.round() as usize, Some(text.to_string())))
}

/// The spacing of a direction from `spacing` or the total `distance` (a
/// number or an expression): the spacing, whether it was an extent, and the
/// expression of the value given.
fn spacing_expr_arg(
    s: &Session,
    args: &Value,
    spacing: &str,
    distance: &str,
    count: usize,
) -> ApiResult<(f64, bool, Option<String>)> {
    if let Some(v) = get(args, spacing) {
        let (sp, e) = length_arg(s, v, spacing)?;
        return Ok((sp, false, e));
    }
    if let Some(v) = get(args, distance) {
        let (d, e) = length_arg(s, v, distance)?;
        if count < 2 {
            return Err(ApiError::InvalidParam(format!(
                "'{distance}' needs more than one instance"
            )));
        }
        return Ok((d / (count - 1) as f64, true, e));
    }
    if count > 1 {
        return Err(ApiError::InvalidParam(format!(
            "give '{spacing}' or '{distance}'"
        )));
    }
    Ok((0.0, false, None))
}

/// Binds the expressions given for a new or edited pattern (a value given
/// as a plain number drops its expression).
fn bind_pattern_expressions(
    s: &mut Session,
    id: FeatureId,
    pid: cad_sketch::PatternId,
    values: &[(cad_sketch::PatternValue, Option<String>)],
) -> ApiResult<()> {
    s.document.edit_sketch_feature(id, |sf| {
        for (what, e) in values {
            sf.pattern_expressions
                .retain(|(p, w, _)| !(*p == pid && w == what));
            if let Some(e) = e {
                sf.pattern_expressions.push((pid, *what, e.clone()));
            }
        }
    })?;
    Ok(())
}

fn pattern_extra(res: &modify::CopyResult) -> Value {
    let mut v = copy_extra(res);
    v["pattern"] = json!(res.pattern.map(|p| p.0));
    v
}

fn pattern_rectangular(s: &mut Session, args: &Value) -> ApiResult<Value> {
    use cad_sketch::PatternValue as V;
    let ids = entity_list(s, args)?;
    let (count, ce) = count_expr_arg(s, args, "count", 2)?;
    let (count2, ce2) = count_expr_arg(s, args, "count2", 1)?;
    if count * count2 > 5000 {
        return Err(ApiError::InvalidParam(
            "a pattern may have at most 5000 instances".into(),
        ));
    }
    let direction = vec2_opt(args, "direction")?.unwrap_or(Vec2::X);
    let (spacing, extent, se) = spacing_expr_arg(s, args, "spacing", "distance", count)?;
    let (spacing2, extent2, se2) = spacing_expr_arg(s, args, "spacing2", "distance2", count2)?;
    let pat = modify::RectangularPattern {
        direction,
        count,
        spacing,
        direction2: vec2_opt(args, "direction2")?.unwrap_or_else(|| direction.perp()),
        count2,
        spacing2,
        line: entity_arg(args, "direction_line")?,
        line2: entity_arg(args, "direction2_line")?,
        extent: [extent, extent2],
        symmetric: [
            bool_opt(args, "symmetric", false)?,
            bool_opt(args, "symmetric2", false)?,
        ],
    };
    let heights = text_heights(s, args);
    let (id, res, report) = apply(s, args, |sk, tol| {
        let r = modify::pattern_rectangular(sk, &ids, &pat, tol)?;
        let report = r.report.clone();
        Ok((r, report))
    })?;
    if let Some(pid) = res.pattern {
        bind_pattern_expressions(
            s,
            id,
            pid,
            &[
                (V::Quantity(0), ce),
                (V::Distance(0), se),
                (V::Quantity(1), ce2),
                (V::Distance(1), se2),
            ],
        )?;
    }
    let extra = texts_extra(s, id, &heights, &report, pattern_extra(&res))?;
    finish(s, id, &report, extra)
}

fn pattern_circular(s: &mut Session, args: &Value) -> ApiResult<Value> {
    use cad_sketch::PatternValue as V;
    let ids = entity_list(s, args)?;
    let (count, ce) = count_expr_arg(s, args, "count", 2)?;
    let (angle, ae) = match get(args, "angle") {
        Some(v) => angle_arg(s, v, "angle")?,
        None => (std::f64::consts::TAU, None),
    };
    let center_point = entity_arg(args, "center_point")?;
    let center = match (vec2_opt(args, "center")?, center_point) {
        (Some(c), _) => c,
        (None, Some(p)) => s
            .document
            .solved_sketch(s.sketch_target(feature_opt(args, "sketch")?)?)
            .and_then(|x| x.sketch.point(p).ok())
            .ok_or_else(|| {
                ApiError::InvalidParam(format!("entity {} is not a point of the sketch", p.0))
            })?,
        (None, None) => {
            return Err(ApiError::InvalidParam(
                "give 'center' (a position) or 'center_point' (a point of the sketch)".into(),
            ));
        }
    };
    let pat = modify::CircularPattern {
        center,
        count,
        angle,
        center_point,
        symmetric: bool_opt(args, "symmetric", false)?,
    };
    let heights = text_heights(s, args);
    let (id, res, report) = apply(s, args, |sk, tol| {
        let r = modify::pattern_circular(sk, &ids, &pat, tol)?;
        let report = r.report.clone();
        Ok((r, report))
    })?;
    if let Some(pid) = res.pattern {
        bind_pattern_expressions(s, id, pid, &[(V::Quantity(0), ce), (V::Angle, ae)])?;
    }
    let extra = texts_extra(s, id, &heights, &report, pattern_extra(&res))?;
    finish(s, id, &report, extra)
}

/// The instance indices of a `suppress` / `unsuppress` list: `[i, j]` pairs
/// or plain numbers (`k` is `[k, 0]`).
fn instance_indices(args: &Value, key: &str) -> ApiResult<Vec<[i32; 2]>> {
    let Some(v) = get(args, key) else {
        return Ok(Vec::new());
    };
    let bad = || ApiError::InvalidParam(format!("'{key}' must list instances as [i, j] or k"));
    let arr = v.as_array().ok_or_else(bad)?;
    arr.iter()
        .map(|x| match x {
            Value::Number(n) => Ok([n.as_i64().ok_or_else(bad)? as i32, 0]),
            Value::Array(a) if a.len() == 2 => Ok([
                a[0].as_i64().ok_or_else(bad)? as i32,
                a[1].as_i64().ok_or_else(bad)? as i32,
            ]),
            _ => Err(bad()),
        })
        .collect()
}

/// `sketch.pattern_edit`: changes a pattern's quantities, distances, angle,
/// spacing types or suppressed instances and regenerates its instances.
fn pattern_edit(s: &mut Session, args: &Value) -> ApiResult<Value> {
    use cad_sketch::{PatternLayout, PatternValue as V};
    let id = s.sketch_target(feature_opt(args, "sketch")?)?;
    let sk = &s.document.sketch(id)?.sketch;
    let pid = match (int_opt(args, "pattern")?, entity_arg(args, "entity")?) {
        (Some(p), _) => cad_sketch::PatternId(p as u32),
        (None, Some(e)) => sk.pattern_of(e).ok_or_else(|| {
            ApiError::InvalidParam(format!("entity {} belongs to no pattern", e.0))
        })?,
        (None, None) => {
            return Err(ApiError::InvalidParam(
                "give 'pattern' (an id) or 'entity' (a source or a copy)".into(),
            ));
        }
    };
    let Some(rec) = sk.patterns.get(&pid) else {
        return Err(ApiError::InvalidParam(format!("no pattern {}", pid.0)));
    };
    let mut layout = rec.layout;
    let mut exprs: Vec<(V, Option<String>)> = Vec::new();
    let mut set = |what: V, v: f64, e: Option<String>, layout: &mut PatternLayout| {
        what.set(layout, v).map_err(ApiError::InvalidParam)?;
        exprs.push((what, e));
        ApiResult::Ok(())
    };
    match &mut layout {
        PatternLayout::Rectangular { axes } => {
            for (i, (c, sp, d, sym, ext)) in [
                ("count", "spacing", "distance", "symmetric", "extent"),
                ("count2", "spacing2", "distance2", "symmetric2", "extent2"),
            ]
            .into_iter()
            .enumerate()
            {
                if let Some(b) = get(args, sym) {
                    axes[i].symmetric = b.as_bool().ok_or_else(|| {
                        ApiError::InvalidParam(format!("'{sym}' must be true or false"))
                    })?;
                }
                if get(args, c).is_some() {
                    let (n, e) = count_expr_arg(s, args, c, 2)?;
                    let mut l = PatternLayout::Rectangular { axes: *axes };
                    set(V::Quantity(i as u8), n as f64, e, &mut l)?;
                    if let PatternLayout::Rectangular { axes: a } = l {
                        *axes = a;
                    }
                }
                let spacing = get(args, sp).map(|v| (v, false, sp));
                let distance = get(args, d).map(|v| (v, true, d));
                if let Some((v, extent, key)) = spacing.or(distance) {
                    let (x, e) = length_arg(s, v, key)?;
                    axes[i].extent = extent;
                    let mut l = PatternLayout::Rectangular { axes: *axes };
                    set(V::Distance(i as u8), x, e, &mut l)?;
                    if let PatternLayout::Rectangular { axes: a } = l {
                        *axes = a;
                    }
                } else if let Some(b) = get(args, ext) {
                    // Switching the distance type keeps the instances where
                    // they are.
                    let extent = b.as_bool().ok_or_else(|| {
                        ApiError::InvalidParam(format!("'{ext}' must be true or false"))
                    })?;
                    let a = &mut axes[i];
                    if extent != a.extent && a.quantity > 1 {
                        let n = (a.quantity - 1) as f64;
                        a.distance = if extent {
                            a.distance * n
                        } else {
                            a.distance / n
                        };
                        a.extent = extent;
                    }
                }
            }
        }
        PatternLayout::Circular { symmetric, .. } => {
            if let Some(b) = get(args, "symmetric") {
                *symmetric = b.as_bool().ok_or_else(|| {
                    ApiError::InvalidParam("'symmetric' must be true or false".into())
                })?;
            }
            if get(args, "count").is_some() {
                let (n, e) = count_expr_arg(s, args, "count", 2)?;
                set(V::Quantity(0), n as f64, e, &mut layout)?;
            }
            if let Some(v) = get(args, "angle") {
                let (a, e) = angle_arg(s, v, "angle")?;
                set(V::Angle, a, e, &mut layout)?;
            }
        }
    }
    let suppress = instance_indices(args, "suppress")?;
    let unsuppress = instance_indices(args, "unsuppress")?;
    // The new values replace their expressions first, so that regenerating
    // does not put the old ones back (a failure rolls both back).
    bind_pattern_expressions(s, id, pid, &exprs)?;
    let heights = text_heights(s, args);
    let (id, (), report) = apply(s, args, |sk, tol| {
        let rec = sk
            .patterns
            .get_mut(&pid)
            .ok_or_else(|| ModifyError::Invalid(format!("no pattern {}", pid.0)))?;
        rec.layout = layout;
        let wanted = layout.indices();
        for idx in suppress.iter().chain(&unsuppress) {
            if !wanted.contains(idx) {
                return Err(ModifyError::Invalid(format!(
                    "the pattern has no instance [{}, {}]",
                    idx[0], idx[1]
                )));
            }
        }
        for inst in &mut rec.instances {
            if suppress.contains(&inst.index) {
                inst.suppressed = true;
            }
            if unsuppress.contains(&inst.index) {
                inst.suppressed = false;
            }
        }
        let report = modify::sync_pattern(sk, pid, tol)?;
        Ok(((), report))
    })?;
    let extra = texts_extra(s, id, &heights, &report, json!({"pattern": pid.0}))?;
    let mut v = finish(s, id, &report, extra)?;
    if let Some(rec) = s
        .document
        .solved_sketch(id)
        .and_then(|x| x.sketch.patterns.get(&pid))
    {
        v["instances"] = json!(rec.instances.len());
        v["suppressed"] = json!(
            rec.instances
                .iter()
                .filter(|i| i.suppressed)
                .map(|i| i.index)
                .collect::<Vec<_>>()
        );
    }
    Ok(v)
}

// ---------------------------------------------------------------------
// Chamfer, scale, move/copy
// ---------------------------------------------------------------------

/// Lower-case, underscore-separated form of a keyword argument.
fn keyword(raw: &str) -> String {
    raw.trim().to_ascii_lowercase().replace([' ', '-'], "_")
}

/// The canonical name of the chamfer `type`.
fn chamfer_type(args: &Value) -> ApiResult<&'static str> {
    let raw = str_opt(args, "type")?.unwrap_or("equal_distance");
    match keyword(raw).as_str() {
        "equal_distance" | "equal" | "equal_distance_chamfer" => Ok("equal_distance"),
        "two_distances" | "two_distance" | "distance_distance" | "two_distance_chamfer" => {
            Ok("two_distances")
        }
        "distance_angle" | "distance_and_angle" | "angle" | "distance_and_angle_chamfer" => {
            Ok("distance_angle")
        }
        _ => Err(ApiError::InvalidParam(format!(
            "unknown chamfer type '{raw}': use equal_distance, two_distances or distance_angle"
        ))),
    }
}

/// The two curves of a corner: two curve ids, or one point where exactly two
/// curves end.
fn corner_pair(
    sk: &Sketch,
    ids: &[EntityId],
    tol: &Tolerance,
) -> Result<(EntityId, EntityId), ModifyError> {
    match ids {
        [a, b] => Ok((*a, *b)),
        [corner] if sk.is_curve(*corner) => Err(ModifyError::Invalid(format!(
            "entity {} is a curve; pass two lines or one corner point",
            corner.0
        ))),
        [corner] => {
            let curves = modify::corner_curves(sk, *corner, tol)?;
            match curves.as_slice() {
                [a, b] => Ok((*a, *b)),
                other => Err(ModifyError::Invalid(format!(
                    "point {} is the end of {} lines/arcs; a corner chamfer needs exactly two lines",
                    corner.0,
                    other.len()
                ))),
            }
        }
        _ => Err(ModifyError::Invalid(
            "'entities' must name two lines or one corner point".into(),
        )),
    }
}

fn chamfer(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let mut ids = entity_list(s, args)?;
    if ids_opt(args, "entities")?.is_empty() {
        // A selection of two lines often carries their end points along.
        let sk = &s
            .document
            .sketch(s.sketch_target(feature_opt(args, "sketch")?)?)?
            .sketch;
        if ids.iter().filter(|id| sk.is_curve(**id)).count() >= 2 {
            ids.retain(|id| sk.is_curve(*id));
        }
    }
    let ty = chamfer_type(args)?;
    let (d1, e1) = length_arg(s, req(args, "distance")?, "distance")?;
    let (d2, e2) = match get(args, "distance2") {
        Some(v) => length_arg(s, v, "distance2")?,
        None => (d1, e1.clone()),
    };
    let (angle, ea) = match get(args, "angle") {
        Some(v) => angle_arg(s, v, "angle")?,
        None => (45f64.to_radians(), None),
    };
    let kind = match ty {
        "two_distances" => modify::ChamferKind::TwoDistances(d1, d2),
        "distance_angle" => modify::ChamferKind::DistanceAngle(d1, angle),
        _ => modify::ChamferKind::EqualDistance(d1),
    };
    let picks = if get(args, "picks").is_some() {
        points_req(args, "picks")?
    } else {
        Vec::new()
    };
    let (id, res, report) = apply(s, args, |sk, tol| {
        let (a, b) = corner_pair(sk, &ids, tol)?;
        let r = modify::chamfer(sk, a, b, kind, &picks, tol)?;
        let report = r.report.clone();
        Ok((r, report))
    })?;
    // Expressions keep the chamfer editable through parameters.
    let mut exprs: Vec<(ConstraintId, String)> = Vec::new();
    if let (Some(e), Some(c)) = (e1, res.distance_constraints.first()) {
        exprs.push((*c, e));
    }
    if let (Some(e), Some(c)) = (e2, res.distance_constraints.get(1)) {
        exprs.push((*c, e));
    }
    if let (Some(e), Some(c)) = (ea, res.angle_constraint) {
        exprs.push((c, e));
    }
    for (c, e) in exprs {
        s.document.set_dimension_expression(id, c, &e)?;
    }
    let extra = json!({
        "type": ty,
        "line": res.line.0,
        "points": [v2(res.points[0]), v2(res.points[1])],
        "corner": v2(res.corner),
        "virtual_sharp": res.virtual_sharp.0,
        "distances": [round6(res.distances[0]), round6(res.distances[1])],
        "angle": round6(res.angle.to_degrees()),
        "distance_constraints": res.distance_constraints.iter().map(|c| c.0).collect::<Vec<_>>(),
        "angle_constraint": res.angle_constraint.map(|c| c.0),
        "legs": id_list(&res.legs),
    });
    finish(s, id, &report, extra)
}

fn constraint_list(ids: &[ConstraintId]) -> Vec<u32> {
    ids.iter().map(|c| c.0).collect()
}

/// The centre of a scale: a position or a point entity.
#[derive(Clone, Copy)]
enum Anchor {
    At(Vec2),
    Point(EntityId),
}

fn anchor_arg(args: &Value) -> ApiResult<Anchor> {
    if let Some(e) = entity_arg(args, "point_entity")? {
        return Ok(Anchor::Point(e));
    }
    match get(args, "point") {
        Some(Value::Array(_)) => Ok(Anchor::At(vec2_req(args, "point")?)),
        Some(_) => Ok(Anchor::Point(entity_arg(args, "point")?.ok_or_else(
            || ApiError::InvalidParam("'point' must be [x, y] or a point id".into()),
        )?)),
        None => Err(ApiError::InvalidParam(
            "give the scale centre as 'point' ([x, y]) or 'point_entity' (a point id)".into(),
        )),
    }
}

fn scale(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let ids = entity_list(s, args)?;
    let factor = factor_arg(s, req(args, "factor")?, "factor")?;
    let anchor = anchor_arg(args)?;
    let (id, (res, center), mut report) = apply_unless(s, args, |sk, tol| {
        let center = match anchor {
            Anchor::At(p) => p,
            Anchor::Point(e) => sk.point(e).map_err(|_| {
                ModifyError::Invalid(format!("entity {} is not a point of the sketch", e.0))
            })?,
        };
        let r = modify::scale(sk, &ids, center, factor, tol)?;
        let commit = r.status != TransformStatus::Blocked;
        let report = r.report.clone();
        Ok(((r, center), report, commit))
    })?;
    // An expression would put a scaled dimension back to its old value: the
    // dimension keeps its scaled number instead.
    let dropped: Vec<(ConstraintId, String, f64)> = {
        let sf = s.document.sketch(id)?;
        res.scaled_constraints
            .iter()
            .filter_map(|c| {
                let (_, e) = sf.dimension_expressions.iter().find(|(x, _)| x == c)?;
                let value = sf.sketch.constraints.get(c)?.kind.value()?;
                Some((*c, e.clone(), value))
            })
            .collect()
    };
    for (c, e, value) in &dropped {
        s.document.set_dimension_expression(id, *c, "")?;
        report.notes.push(format!(
            "dimension {} followed '{e}'; it is now {} and no longer follows the expression",
            c.0,
            round6(*value)
        ));
    }
    // The placed labels of the scaled dimensions keep their place relative
    // to the scaled geometry.
    let labels: Vec<(ConstraintId, Vec2)> = {
        let sf = s.document.sketch(id)?;
        res.scaled_constraints
            .iter()
            .filter_map(|c| Some((*c, sf.dimension_label(*c)? * res.achieved_factor)))
            .collect()
    };
    if !labels.is_empty() {
        s.document.edit_sketch_feature(id, |sf| {
            for (c, at) in sf.dimension_labels.iter_mut() {
                if let Some((_, scaled)) = labels.iter().find(|(x, _)| x == c) {
                    *at = *scaled;
                }
            }
        })?;
    }
    let extra = json!({
        "status": res.status.name(),
        "center": v2(center),
        "factor": factor,
        "achieved_factor": round6(res.achieved_factor),
        "max_deviation": round6(res.max_deviation),
        "moved": id_list(&res.moved),
        "held": id_list(&res.held),
        "holding_constraints": constraint_list(&res.holding_constraints),
        "scaled_constraints": constraint_list(&res.scaled_constraints),
        "dropped_expressions": dropped
            .iter()
            .map(|(c, e, _)| json!({"constraint": c.0, "expression": e}))
            .collect::<Vec<_>>(),
    });
    finish(s, id, &report, extra)
}

/// The canonical name of the move `mode`.
fn move_mode(args: &Value) -> ApiResult<&'static str> {
    let raw = str_opt(args, "mode")?.unwrap_or("translate");
    match keyword(raw).as_str() {
        "translate" | "move" => Ok("translate"),
        "free_move" | "free" => Ok("free_move"),
        "rotate" | "rotation" => Ok("rotate"),
        "point_to_point" | "p2p" => Ok("point_to_point"),
        _ => Err(ApiError::InvalidParam(format!(
            "unknown move mode '{raw}': use translate, free_move, rotate or point_to_point"
        ))),
    }
}

fn move_entities(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let ids = entity_list(s, args)?;
    let mode = move_mode(args)?;
    let motion = match mode {
        "rotate" => {
            let center = vec2_req(args, "center")?;
            let (angle, _) = angle_arg(s, req(args, "angle")?, "angle")?;
            modify::Motion::Rotate { center, angle }
        }
        "point_to_point" => {
            let (from, to) = (vec2_req(args, "from")?, vec2_req(args, "to")?);
            modify::Motion::Translate(to - from)
        }
        "free_move" => {
            // The manipulator's turn about its pivot, then its shift.
            let delta = vec2_opt(args, "delta")?.unwrap_or(Vec2::ZERO);
            let angle = match get(args, "angle") {
                Some(v) => angle_arg(s, v, "angle")?.0,
                None => 0.0,
            };
            let tol = s.document.tol();
            let center = match vec2_opt(args, "center")? {
                Some(c) => c,
                None if cad_math::wrap_pi(angle).abs() <= tol.angular => Vec2::ZERO,
                None => {
                    return Err(ApiError::InvalidParam(
                        "free_move with an 'angle' needs 'center', the point it turns about".into(),
                    ));
                }
            };
            modify::Motion::free_move(center, angle, delta, &tol)
        }
        _ => modify::Motion::Translate(vec2_req(args, "delta")?),
    };
    let copy = bool_opt(args, "copy", false)?;
    let opts = modify::MoveOptions { motion, copy };
    let heights = text_heights(s, args);
    let (id, res, report) = apply_unless(s, args, |sk, tol| {
        let r = modify::move_copy(sk, &ids, &opts, tol)?;
        let commit = r.status != TransformStatus::Blocked;
        let report = r.report.clone();
        Ok((r, report, commit))
    })?;
    // Copied dimensions follow the expressions of their originals.
    let expressions = s.document.sketch(id)?.dimension_expressions.clone();
    for (src, new) in &res.constraint_mapping {
        if let Some((_, e)) = expressions.iter().find(|(c, _)| c == src) {
            s.document.set_dimension_expression(id, *new, e)?;
        }
    }
    let achieved = match res.achieved {
        modify::Motion::Translate(d) => json!({"delta": v2(d)}),
        modify::Motion::Rotate { center, angle } => {
            json!({"center": v2(center), "angle": round6(angle.to_degrees())})
        }
    };
    let extra = json!({
        "mode": mode,
        "copy": copy,
        "status": res.status.name(),
        "achieved": achieved,
        "max_deviation": round6(res.max_deviation),
        "moved": id_list(&res.moved),
        "held": id_list(&res.held),
        "holding_constraints": constraint_list(&res.holding_constraints),
        "copies": id_list(&res.copies),
        "mapping": res.mapping.iter().map(|(a, b)| json!([a.0, b.0])).collect::<Vec<_>>(),
    });
    let extra = texts_extra(s, id, &heights, &report, extra)?;
    finish(s, id, &report, extra)
}

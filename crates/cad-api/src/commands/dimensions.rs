//! Sketch constraints, dimensions and parameters:
//!
//! - `sketch.constrain` adds geometric constraints the way the
//!   constraint tools take their picks (`cad_sketch::constraint_tools`: a
//!   wrong entity is refused saying what the constraint takes; Equal,
//!   Concentric and Collinear take any number of entities after the
//!   reference, Horizontal/Vertical any number of lines, Fix any geometry).
//!   The first pick stays where it is and the later ones move; a constraint
//!   the sketch cannot satisfy is refused and nothing changes, and so is one
//!   that other constraints already imply (it over-constrains the sketch)
//!   with `redundant: "refuse"`, which the application's constraint tools
//!   pass. `unfix` releases fixed geometry (Fix/UnFix applied
//!   again).
//! - `sketch.constrain` also adds dimensions. A dimension that
//!   would over-constrain the sketch (the solver finds it redundant or
//!   conflicting) is refused with the alternative named: `driven: true`
//!   adds it as a driven (reference) dimension that measures the geometry,
//!   and `driven: "auto"` falls back to that instead of failing (the
//!   "make it driven?" prompt). `orientation` picks a horizontal, vertical
//!   or aligned distance, and a value `Width=50` creates the user parameter
//!   `Width = 50 mm` and binds the dimension to it. Without a value, a
//!   dimension the entities already carry is returned (`existing: true`)
//!   rather than duplicated, so a dimension tool clicking a dimensioned line
//!   edits its dimension.
//! - `sketch.set_dimension` changes a dimension's value or expression,
//!   toggles driven/driving and switches radius/diameter.
//! - Every dimension is a model parameter (`d1`, `d2`, …): `parameter.list`
//!   lists them next to the user parameters, `parameter.set` sets their
//!   value or expression, and `parameter.rename` / `sketch.rename_dimension`
//!   rename them with every reference.

use super::*;
use cad_doc::Unit;
use cad_sketch::constraint_tools::{self, ConstraintTool, Picks};
use cad_sketch::{Constraint, SolveStatus};

/// The `driven` argument of `sketch.constrain`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Driven {
    /// A driving dimension; refused if it over-constrains the sketch.
    No,
    /// A driven (reference) dimension.
    Yes,
    /// Driving if possible, driven if it would over-constrain the sketch.
    Auto,
}

fn driven_of(args: &Value) -> ApiResult<Driven> {
    let bad = || ApiError::InvalidParam("'driven' must be true, false or \"auto\"".into());
    match get(args, "driven") {
        None | Some(Value::Bool(false)) => Ok(Driven::No),
        Some(Value::Bool(true)) => Ok(Driven::Yes),
        Some(Value::String(t)) => match t.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Driven::Auto),
            "true" | "yes" => Ok(Driven::Yes),
            "false" | "no" => Ok(Driven::No),
            _ => Err(bad()),
        },
        Some(_) => Err(bad()),
    }
}

/// What the last regeneration says about a sketch: whether it solves and
/// how many redundant equations it has (`None` without a solved result).
fn solve_state(s: &Session, id: FeatureId) -> Option<(bool, usize)> {
    s.document
        .solved_sketch(id)
        .map(|x| (x.solve.status == SolveStatus::Ok, x.solve.redundant))
}

/// The topology of the offsets of a sketch as last solved (see
/// [`cad_sketch::Sketch::offset_topology`]).
fn offset_topology(s: &Session, id: FeatureId) -> Vec<(ConstraintId, Vec<i8>)> {
    s.document
        .solved_sketch(id)
        .map(|x| x.sketch.offset_topology(s.document.tol().linear))
        .unwrap_or_default()
}

/// The state of a sketch before an edit, to judge the edit by.
#[derive(Clone)]
struct Before {
    solve: Option<(bool, usize)>,
    failed: bool,
    offsets: Vec<(ConstraintId, Vec<i8>)>,
}

impl Before {
    fn of(s: &Session, id: FeatureId) -> Self {
        Self {
            solve: solve_state(s, id),
            failed: s.document.status(id) == FeatureStatus::Error,
            offsets: offset_topology(s, id),
        }
    }
}

/// Why an edit is refused.
enum Refusal {
    /// The sketch solved before and no longer does.
    Conflict(String),
    /// The new equation is implied by the others (more redundant equations).
    OverConstrained,
    /// The sketch feature failed (an expression that cannot be evaluated).
    Failed(String),
}

/// Judges a regenerated edit. `redundancy` asks for the over-constraint
/// check (a new driving dimension or geometric constraint, not a fix);
/// conflicts and failures always count.
fn judge(s: &Session, id: FeatureId, before: Before, redundancy: bool) -> Option<Refusal> {
    if !before.failed && s.document.status(id) == FeatureStatus::Error {
        let msg = s
            .document
            .result(id)
            .and_then(|r| r.messages.first().cloned())
            .unwrap_or_default();
        return Some(Refusal::Failed(msg));
    }
    let (Some((ok0, red0)), Some((ok1, red1))) = (before.solve, solve_state(s, id)) else {
        return None;
    };
    if ok0 && !ok1 {
        let why = s
            .document
            .solved_sketch(id)
            .map(|x| {
                format!(
                    " ({:?}, residual {:.2e}, violated {:?})",
                    x.solve.status,
                    x.solve.residual,
                    x.solve.violated.iter().map(|c| c.0).collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default();
        return Some(Refusal::Conflict(why));
    }
    // Refuse an edit that would change the topology of an offset
    // (an offset line turned round or shrunk to nothing).
    if ok0 && ok1 {
        let after = offset_topology(s, id);
        for (cid, sig) in &before.offsets {
            if let Some((_, now)) = after.iter().find(|(c, _)| c == cid)
                && now != sig
            {
                return Some(Refusal::Failed(format!(
                    "the offset curves of constraint {} would change their topology",
                    cid.0
                )));
            }
        }
    }
    (redundancy && ok0 && ok1 && red1 > red0).then_some(Refusal::OverConstrained)
}

/// What is wrong with the value of a driving dimension after an edit (the
/// value box of the application refuses the same): no length dimension is
/// zero, and only horizontal and vertical distances (signed offsets) and
/// concentric distances (the second radius less the first) are negative.
/// Angles take any value.
fn bad_value(s: &Session, id: FeatureId, cid: ConstraintId) -> Option<String> {
    let c = s
        .document
        .solved_sketch(id)
        .and_then(|x| x.sketch.constraints.get(&cid))?;
    if c.is_driven_dimension() || c.kind.is_angle() {
        return None;
    }
    let v = c.kind.value()?;
    let signed = matches!(
        c.kind,
        ConstraintKind::HorizontalDistance(..)
            | ConstraintKind::VerticalDistance(..)
            | ConstraintKind::ConcentricDistance(..)
    );
    if !v.is_finite() {
        Some(format!("its value {v} is not a finite number"))
    } else if v.abs() <= s.document.tol().linear {
        Some("a length dimension must not be zero".into())
    } else if !signed && v < 0.0 {
        Some(format!("a length must be positive, not {v}"))
    } else {
        None
    }
}

/// A driving dimension with a wrong value: its sketch, its id and what is
/// wrong (see [`bad_value`]).
type BadDimension = (FeatureId, ConstraintId, String);

/// Every driving dimension of the document whose value is wrong.
fn bad_dimensions(s: &Session) -> Vec<BadDimension> {
    let mut out = Vec::new();
    for f in s.document.features() {
        let Some(solved) = s.document.solved_sketch(f.id) else {
            continue;
        };
        for cid in solved.sketch.constraints.keys() {
            if let Some(why) = bad_value(s, f.id, *cid) {
                out.push((f.id, *cid, why));
            }
        }
    }
    out
}

/// The first dimension that is wrong now (`bad_dimensions`) and was not
/// `before`, with the name of its model parameter: an edit that makes a
/// dimension elsewhere wrong (a parameter it uses, a dimension its
/// expression refers to) is refused as the value box refuses the value.
fn newly_bad(s: &Session, before: &[BadDimension]) -> Option<(String, FeatureId, String)> {
    bad_dimensions(s)
        .into_iter()
        .find(|(f, c, _)| !before.iter().any(|(g, d, _)| g == f && d == c))
        .map(|(f, c, why)| {
            let name = s
                .document
                .dimension_name(f, c)
                .map_or_else(|| format!("{}", c.0), str::to_string);
            (name, f, why)
        })
}

/// Drops every edit recorded after `depth` and regenerates. The edits are
/// forgotten rather than undone: a refused constraint must not come back
/// with a redo.
fn roll_back(s: &mut Session, depth: usize) {
    s.document.rollback_to(depth);
    s.regenerate();
}

/// The hint every over-constraint refusal carries.
const DRIVEN_HINT: &str = "pass driven: true (or driven: \"auto\") to add it as a driven \
     (reference) dimension that measures the geometry instead";

/// Splits an inline parameter definition `Name = expression`.
pub(super) fn inline_parameter(text: &str) -> ApiResult<(String, String)> {
    let (name, rhs) = text.split_once('=').unwrap_or((text, ""));
    let (name, rhs) = (name.trim(), rhs.trim());
    if !cad_doc::model_params::is_valid_name(name) {
        return Err(ApiError::InvalidParam(format!(
            "'{name}' cannot name a parameter ('Name=50' creates a user parameter called Name)"
        )));
    }
    if rhs.is_empty() || rhs.contains('=') {
        return Err(ApiError::InvalidParam(format!(
            "'{text}': write Name=expression, e.g. Width=50"
        )));
    }
    cad_doc::Expr::parse(rhs).map_err(|e| ApiError::InvalidParam(format!("'{rhs}': {e}")))?;
    Ok((name.to_string(), rhs.to_string()))
}

/// Creates the user parameter of an inline definition. A plain number gets
/// the unit of the value it stands for (`Width=50` on a length is `50 mm`,
/// on an angle `50 deg`; a plain number stays plain). The name must be new:
/// binding to an existing parameter is just its name.
pub(super) fn create_inline_parameter(
    s: &mut Session,
    name: &str,
    rhs: &str,
    unit: Unit,
) -> ApiResult<()> {
    if cad_doc::model_params::name_in_use(s.document.def(), name) {
        return Err(ApiError::InvalidParam(format!(
            "a parameter or dimension called '{name}' already exists; use \"{name}\" as the \
             value to reference it, or parameter.set to change it"
        )));
    }
    let expression = match (rhs.parse::<f64>(), unit) {
        (Ok(v), Unit::Length) if v.is_finite() => format!("{rhs} mm"),
        (Ok(v), Unit::Angle) if v.is_finite() => format!("{rhs} deg"),
        _ => rhs.to_string(),
    };
    s.document.set_parameter(name, &expression)?;
    Ok(())
}

/// The unit a dimension's value has.
fn unit_of(kind: &ConstraintKind) -> Unit {
    if kind.is_angle() {
        Unit::Angle
    } else {
        Unit::Length
    }
}

/// A value in the units of the command layer: millimetres or degrees.
fn display_value(v: cad_doc::Value) -> f64 {
    let x = match v.unit {
        Unit::Angle => v.value.to_degrees(),
        Unit::Length | Unit::None => v.value,
    };
    // Trim the noise of the degree conversion (30° must read 30).
    (x * 1e9).round() / 1e9
}

fn unit_label(u: Unit) -> &'static str {
    match u {
        Unit::Length => "mm",
        Unit::Angle => "deg",
        Unit::None => "",
    }
}

/// The dimension fields of `sketch.info` constraints and of the dimension
/// commands' results: `driven`, `name`, `expression`, `unit`, and where the
/// label is: `label` (the offset from the dimension's anchor, null when it
/// is placed automatically) and `label_at` (the label position on `sk`).
pub(super) fn dimension_fields(
    v: &mut Value,
    sf: &cad_doc::SketchFeature,
    sk: &cad_sketch::Sketch,
    id: ConstraintId,
    c: &Constraint,
) {
    v["driven"] = json!(c.is_driven_dimension());
    if c.kind.is_dimension() {
        v["name"] = json!(sf.dimension_name(id));
        v["expression"] = json!(sf.dimension_expression(id));
        v["unit"] = json!(if c.kind.is_angle() { "deg" } else { "mm" });
        let label = sf.dimension_label(id);
        v["label"] = json!(label.map(v2));
        v["label_at"] = json!(label.and_then(|o| Some(v2(c.kind.label_anchor(sk)? + o))));
    }
}

/// Where a dimension's label should go (`label` / `label_at` arguments).
#[derive(Clone, Copy, Debug, PartialEq)]
enum LabelArg {
    /// Not given.
    Keep,
    /// `label: "auto"`: automatic placement.
    Auto,
    /// `label: [x, y]`: an offset from the anchor.
    Offset(Vec2),
    /// `label_at: [x, y]`: a position in sketch coordinates.
    At(Vec2),
}

fn label_arg(args: &Value) -> ApiResult<LabelArg> {
    let at = vec2_opt(args, "label_at")?;
    let label = match get(args, "label") {
        None => None,
        Some(Value::String(t)) if t.trim().eq_ignore_ascii_case("auto") => Some(LabelArg::Auto),
        Some(v) => Some(LabelArg::Offset(vec2_of(v, "label")?)),
    };
    let too_far = |p: Vec2| p.length() > cad_doc::document::MAX_LABEL_OFFSET;
    match (label, at) {
        (Some(_), Some(_)) => Err(ApiError::InvalidParam(
            "give 'label' (an offset from the dimension's anchor) or 'label_at' (a position), \
             not both"
                .into(),
        )),
        (Some(LabelArg::Offset(p)), None) | (None, Some(p)) if too_far(p) => {
            Err(ApiError::InvalidParam(format!(
                "the label would be {:.3e} mm away; keep it near the sketch",
                p.length()
            )))
        }
        (Some(l), None) => Ok(l),
        (None, Some(p)) => Ok(LabelArg::At(p)),
        (None, None) => Ok(LabelArg::Keep),
    }
}

/// Places the label of a dimension a command made or found, and refreshes
/// the label fields of its result.
fn finish_label(
    s: &mut Session,
    id: FeatureId,
    cid: ConstraintId,
    label: LabelArg,
    mut v: Value,
) -> ApiResult<Value> {
    if label != LabelArg::Keep {
        place_label(s, id, cid, label)?;
        s.regenerate();
        let fresh = dimension_result(s, id, cid);
        v["label"] = fresh["label"].clone();
        v["label_at"] = fresh["label_at"].clone();
    }
    Ok(v)
}

/// Moves a dimension's label as `label` asks (on the solved geometry: a
/// `label_at` position becomes an offset from the current anchor).
fn place_label(
    s: &mut Session,
    id: FeatureId,
    cid: ConstraintId,
    label: LabelArg,
) -> ApiResult<()> {
    let offset = match label {
        LabelArg::Keep => return Ok(()),
        LabelArg::Auto => None,
        LabelArg::Offset(o) => Some(o),
        LabelArg::At(p) => {
            let anchor = s
                .document
                .solved_sketch(id)
                .and_then(|x| {
                    let c = x.sketch.constraints.get(&cid)?;
                    c.kind.label_anchor(&x.sketch)
                })
                .or_else(|| {
                    let sk = &s.document.sketch(id).ok()?.sketch;
                    sk.constraints.get(&cid)?.kind.label_anchor(sk)
                })
                .ok_or_else(|| {
                    ApiError::State(format!(
                        "dimension {} has no geometry to place its label by",
                        cid.0
                    ))
                })?;
            Some(p - anchor)
        }
    };
    s.document.set_dimension_label(id, cid, offset)?;
    Ok(())
}

/// Describes a dimension after an edit: its current (solved or measured)
/// value, name, expression and state.
fn dimension_result(s: &Session, id: FeatureId, cid: ConstraintId) -> Value {
    let Ok(sf) = s.document.sketch(id) else {
        return json!({"constraint": cid.0});
    };
    let solved = s.document.solved_sketch(id);
    let current = solved
        .and_then(|x| x.sketch.constraints.get(&cid))
        .or_else(|| sf.sketch.constraints.get(&cid));
    let Some(c) = current else {
        return json!({"constraint": cid.0});
    };
    let mut v = json!({
        "constraint": cid.0,
        "kind": c.kind.name(),
        "value": cad_doc::model_params::dimension_value(&c.kind).map(display_value),
        "solve": solved.map(|x| json!({"status": format!("{:?}", x.solve.status), "dof": x.solve.dof})),
    });
    let sk = solved.map_or(&sf.sketch, |x| &x.sketch);
    dimension_fields(&mut v, sf, sk, cid, c);
    v
}

/// An unsuppressed dimension of the same kind on the same entities as
/// `kind` (in any order), if the sketch has one.
fn same_dimension(s: &Session, id: FeatureId, kind: &ConstraintKind) -> Option<ConstraintId> {
    let sorted = |k: &ConstraintKind| {
        let mut r = k.references();
        r.sort();
        r
    };
    let refs = sorted(kind);
    s.document
        .sketch(id)
        .ok()?
        .sketch
        .constraints
        .iter()
        .find(|(_, c)| {
            !c.suppressed
                && std::mem::discriminant(&c.kind) == std::mem::discriminant(kind)
                && sorted(&c.kind) == refs
        })
        .map(|(cid, _)| *cid)
}

/// Adds a constraint (driving, for a dimension) with its expression and the
/// parameter of an inline `Name=value`, solving with the first pick
/// anchored. Not regenerated yet.
fn add_driving(
    s: &mut Session,
    id: FeatureId,
    kind: &ConstraintKind,
    expression: Option<&str>,
    inline: Option<&(String, String)>,
    anchor: Option<&EntityId>,
) -> ApiResult<ConstraintId> {
    if let Some((name, rhs)) = inline {
        create_inline_parameter(s, name, rhs, unit_of(kind))?;
    }
    let anchor = anchor.copied();
    let added = kind.clone();
    let cid = s.document.edit_sketch(id, |sk| {
        let cid = sk.add_constraint(added);
        // The first pick stays still and the later ones move.
        if let Some(a) = anchor {
            let _ = cad_sketch::solve_anchored(sk, &[a]);
        }
        cid
    })?;
    if let Some(e) = expression {
        s.document.set_dimension_expression(id, cid, e)?;
    }
    Ok(cid)
}

/// Adds a driven (reference) dimension and describes it.
fn add_driven(s: &mut Session, id: FeatureId, kind: ConstraintKind) -> ApiResult<Value> {
    let cid = s
        .document
        .edit_sketch(id, |sk| sk.add_driven_dimension(kind))?
        .ok_or_else(|| ApiError::InvalidParam("only dimensions can be driven".into()))?;
    let regen = s.regenerate();
    let mut v = dimension_result(s, id, cid);
    v["regeneration"] = regen;
    Ok(v)
}

// ---------------------------------------------------------------------
// sketch.constrain
// ---------------------------------------------------------------------

/// `sketch.constrain`: adds a constraint or dimension (see the module
/// documentation for driven dimensions, orientation and `Name=value`).
pub(super) fn constrain(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = s.sketch_target(feature_opt(args, "sketch")?)?;
    let kind = str_req(args, "kind")?.trim().to_ascii_lowercase();
    let ents: Vec<EntityId> = ids_req(args, "entities")?
        .into_iter()
        .map(EntityId)
        .collect();
    if matches!(kind.as_str(), "unfix" | "release") {
        return unfix(s, id, &ents);
    }
    if let Some(tool) = ConstraintTool::from_kind(&kind) {
        return constrain_geometric(s, id, tool, &kind, &ents, args);
    }
    let driven = driven_of(args)?;
    let orientation = str_opt(args, "orientation")?;
    let label = label_arg(args)?;
    let raw = get(args, "value").cloned();
    // `Width=50`: a new user parameter the dimension is bound to.
    let (value, inline) = match &raw {
        Some(Value::String(t)) if t.contains('=') => {
            let (name, rhs) = inline_parameter(t)?;
            (Some(Value::String(name.clone())), Some((name, rhs)))
        }
        other => (other.clone(), None),
    };
    let (ck, expr) = constraint_kind(s, id, &kind, &ents, value.as_ref(), orientation)?;
    let dimension = ck.is_dimension();
    if driven != Driven::No && !dimension {
        return Err(ApiError::InvalidParam(format!(
            "only dimensions can be driven; '{kind}' is not a dimension"
        )));
    }
    if label != LabelArg::Keep && !dimension {
        return Err(ApiError::InvalidParam(format!(
            "only dimensions have a label; '{kind}' is not a dimension"
        )));
    }
    if driven == Driven::Yes {
        if raw.is_some() {
            return Err(ApiError::InvalidParam(
                "a driven dimension measures the geometry: omit 'value' (or pass driven: \"auto\" \
                 to use the value when the dimension can drive)"
                    .into(),
            ));
        }
        let v = add_driven(s, id, ck)?;
        let cid = ConstraintId(v["constraint"].as_u64().unwrap_or_default() as u32);
        return finish_label(s, id, cid, label, v);
    }
    // Dimensioning what already carries that dimension, without a value,
    // gives the existing dimension back (to edit) instead of a redundant
    // duplicate; a label given moves the existing one's.
    if dimension
        && raw.is_none()
        && let Some(existing) = same_dimension(s, id, &ck)
    {
        let mut v = dimension_result(s, id, existing);
        v["existing"] = json!(true);
        v["note"] = json!(format!(
            "the {kind} dimension already exists (constraint {}); nothing was added",
            existing.0
        ));
        return finish_label(s, id, existing, label, v);
    }
    let before = Before::of(s, id);
    let depth = s.document.undo_depth();
    let cid = match add_driving(s, id, &ck, expr.as_deref(), inline.as_ref(), ents.first()) {
        Ok(cid) => cid,
        Err(e) => {
            roll_back(s, depth);
            return Err(e);
        }
    };
    let regen = s.regenerate();
    if dimension && let Some(why) = bad_value(s, id, cid) {
        roll_back(s, depth);
        return Err(ApiError::InvalidParam(format!(
            "the {kind} dimension was not added: {why}"
        )));
    }
    if let Some(refusal) = judge(s, id, before, dimension) {
        roll_back(s, depth);
        let what = if dimension { "dimension" } else { "constraint" };
        let fallback = driven == Driven::Auto && dimension;
        return match refusal {
            Refusal::OverConstrained | Refusal::Conflict(_) if fallback => {
                let mut v = add_driven(s, id, ck)?;
                v["over_constrained"] = json!(true);
                v["note"] = json!(format!(
                    "the {kind} dimension would over-constrain the sketch; it was added as a \
                     driven (reference) dimension"
                ));
                let cid = ConstraintId(v["constraint"].as_u64().unwrap_or_default() as u32);
                finish_label(s, id, cid, label, v)
            }
            Refusal::Conflict(why) => {
                let hint = if dimension {
                    format!("; {DRIVEN_HINT}")
                } else {
                    String::new()
                };
                Err(ApiError::State(format!(
                    "the {kind} {what} conflicts with the existing constraints and was not \
                     added{why}{hint}"
                )))
            }
            Refusal::OverConstrained => Err(ApiError::State(format!(
                "the {kind} dimension would over-constrain the sketch (the geometry it measures \
                 is already defined) and was not added; {DRIVEN_HINT}"
            ))),
            Refusal::Failed(msg) => Err(ApiError::State(format!(
                "the {kind} {what} was not added: {msg}"
            ))),
        };
    }
    if dimension {
        let mut v = dimension_result(s, id, cid);
        v["regeneration"] = regen;
        return finish_label(s, id, cid, label, v);
    }
    let solve = s
        .document
        .solved_sketch(id)
        .map(|x| json!({"status": format!("{:?}", x.solve.status), "dof": x.solve.dof}));
    Ok(json!({"constraint": cid.0, "solve": solve, "regeneration": regen}))
}

/// The status and degrees of freedom of the last solve.
fn solve_summary(s: &Session, id: FeatureId) -> Value {
    s.document
        .solved_sketch(id)
        .map(|x| json!({"status": format!("{:?}", x.solve.status), "dof": x.solve.dof}))
        .unwrap_or(Value::Null)
}

/// The geometry constraints are judged on: the solved sketch (the
/// definition keeps the positions from before the last solve) while it
/// matches the definition.
fn judged_sketch(s: &Session, id: FeatureId) -> ApiResult<&cad_sketch::Sketch> {
    let def = &s.document.sketch(id)?.sketch;
    Ok(s.document
        .solved_sketch(id)
        .map(|x| &x.sketch)
        .filter(|x| x.entities.len() == def.entities.len())
        .unwrap_or(def))
}

/// The `redundant` argument of `sketch.constrain` for geometric
/// constraints: is a constraint that the others already imply refused
/// (`"refuse"`) or added (`"allow"`, the default, which the
/// automatic constraints of the drawing tools rely on)?
fn refuse_redundant(args: &Value) -> ApiResult<bool> {
    let bad = || ApiError::InvalidParam("'redundant' must be \"allow\" or \"refuse\"".into());
    match get(args, "redundant") {
        None => Ok(false),
        Some(Value::String(t)) => match t.trim().to_ascii_lowercase().as_str() {
            "allow" => Ok(false),
            "refuse" => Ok(true),
            _ => Err(bad()),
        },
        Some(_) => Err(bad()),
    }
}

/// `sketch.constrain` with a geometric constraint (see the module
/// documentation): the picks are judged as the tool takes them, the
/// constraints go in as one undo step with the reference picks held still,
/// and the sketch must still solve; with `redundant: "refuse"` it must also
/// gain no redundant equation (Fix/UnFix excepted: it pins geometry where it
/// is).
fn constrain_geometric(
    s: &mut Session,
    id: FeatureId,
    tool: ConstraintTool,
    kind: &str,
    ents: &[EntityId],
    args: &Value,
) -> ApiResult<Value> {
    let not_a_dimension =
        |what: &str| ApiError::InvalidParam(format!("{what}; '{kind}' is not a dimension"));
    if get(args, "value").is_some() {
        return Err(ApiError::InvalidParam(format!("'{kind}' takes no value")));
    }
    if driven_of(args)? != Driven::No {
        return Err(not_a_dimension("only dimensions can be driven"));
    }
    if str_opt(args, "orientation")?.is_some() {
        return Err(not_a_dimension(
            "'orientation' applies to distance and length dimensions",
        ));
    }
    if label_arg(args)? != LabelArg::Keep {
        return Err(not_a_dimension("only dimensions have a label"));
    }
    let redundancy = refuse_redundant(args)? && tool != ConstraintTool::Fix;
    let name = tool.name();
    let (constraints, anchors) = {
        let sk = judged_sketch(s, id)?;
        match constraint_tools::evaluate(sk, tool, ents) {
            Picks::Done {
                constraints,
                anchors,
            } => (constraints, anchors),
            Picks::More(_) => {
                return Err(ApiError::InvalidParam(format!(
                    "{name} takes {}",
                    tool.takes()
                )));
            }
            Picks::Refused(why) => return Err(ApiError::InvalidParam(why)),
        }
    };
    if tool == ConstraintTool::Fix {
        let sk = &s.document.sketch(id)?.sketch;
        if let Some(e) = ents.iter().find(|e| constraint_tools::is_fixed(sk, **e)) {
            return Err(ApiError::State(format!(
                "entity {} is fixed already; kind 'unfix' releases it",
                e.0
            )));
        }
    }
    let before = Before::of(s, id);
    let depth = s.document.undo_depth();
    let edit = s.document.edit_sketch(id, |sk| {
        let cids: Vec<ConstraintId> = constraints
            .into_iter()
            .map(|k| sk.add_constraint(k))
            .collect();
        // The reference picks stay still and the others move.
        if !anchors.is_empty() {
            let _ = cad_sketch::solve_anchored(sk, &anchors);
        }
        cids
    });
    let cids = match edit {
        Ok(cids) => cids,
        Err(e) => {
            roll_back(s, depth);
            return Err(e.into());
        }
    };
    let regen = s.regenerate();
    if let Some(refusal) = judge(s, id, before, redundancy) {
        roll_back(s, depth);
        return Err(ApiError::State(match refusal {
            Refusal::Conflict(why) => format!(
                "the {name} constraint conflicts with the existing constraints and was not \
                 added{why}"
            ),
            Refusal::OverConstrained => format!(
                "the {name} constraint would over-constrain the sketch: other constraints \
                 already hold what it asks for, so it was not added"
            ),
            Refusal::Failed(msg) => format!("the {name} constraint was not added: {msg}"),
        }));
    }
    Ok(json!({
        "constraint": cids[0].0,
        "constraints": cids.iter().map(|c| c.0).collect::<Vec<_>>(),
        "solve": solve_summary(s, id),
        "regeneration": regen,
    }))
}

/// `sketch.constrain` kind `unfix`: releases fixed geometry (the
/// Fix/UnFix applied to fixed geometry). Every entity must be fixed.
fn unfix(s: &mut Session, id: FeatureId, ents: &[EntityId]) -> ApiResult<Value> {
    if ents.is_empty() {
        return Err(ApiError::InvalidParam(
            "'unfix' needs the entities to release".into(),
        ));
    }
    let sk = &s.document.sketch(id)?.sketch;
    let mut fixes = Vec::new();
    for e in ents {
        if !sk.entities.contains_key(e) {
            return Err(ApiError::InvalidParam(format!(
                "entity {} does not exist in the sketch",
                e.0
            )));
        }
        let mine: Vec<ConstraintId> = sk
            .constraints
            .iter()
            .filter(|(_, c)| c.kind == ConstraintKind::Fix(*e))
            .map(|(cid, _)| *cid)
            .collect();
        if mine.is_empty() {
            return Err(ApiError::State(format!("entity {} is not fixed", e.0)));
        }
        fixes.extend(mine);
    }
    let removed = fixes.clone();
    s.document.edit_sketch(id, |sk| {
        for cid in removed {
            sk.remove_constraint(cid);
        }
    })?;
    let regen = s.regenerate();
    Ok(json!({
        "removed": fixes.iter().map(|c| c.0).collect::<Vec<_>>(),
        "solve": solve_summary(s, id),
        "regeneration": regen,
    }))
}

// ---------------------------------------------------------------------
// sketch.set_dimension
// ---------------------------------------------------------------------

/// The expression of a radius as a diameter (`(e)*2`) or the other way
/// round (`(e)/2`). A conversion back unwraps the earlier one instead of
/// stacking factors.
fn rescale_expression(e: &str, to_diameter: bool) -> String {
    let (undo, apply) = if to_diameter {
        ("/2", "*2")
    } else {
        ("*2", "/2")
    };
    let e = e.trim();
    match e.strip_suffix(undo).and_then(unwrap_parens) {
        Some(inner) => inner.trim().to_string(),
        None => format!("({e}){apply}"),
    }
}

/// `inner` when `s` is `(inner)` with the outer parentheses matching.
fn unwrap_parens(s: &str) -> Option<&str> {
    let s = s.trim();
    if !s.starts_with('(') {
        return None;
    }
    let mut depth = 0usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return (i + 1 == s.len()).then(|| &s[1..i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Switches a radius dimension to a diameter or back, keeping the
/// geometry: the value doubles or halves and an expression is wrapped.
fn switch_radius_diameter(
    s: &mut Session,
    id: FeatureId,
    cid: ConstraintId,
    to: &str,
) -> ApiResult<()> {
    use ConstraintKind::{Diameter, Radius};
    let sf = s.document.sketch(id)?;
    let current = sf.sketch.constraints[&cid].kind.clone();
    let new = match (&current, to) {
        (Radius(e, r), "diameter") => Some(Diameter(*e, r * 2.0)),
        (Diameter(e, d), "radius") => Some(Radius(*e, d / 2.0)),
        (Radius(..), "radius") | (Diameter(..), "diameter") => None,
        (_, "radius" | "diameter") => {
            return Err(ApiError::InvalidParam(format!(
                "only radius and diameter dimensions switch between radius and diameter (this \
                 is a {})",
                current.name()
            )));
        }
        _ => {
            return Err(ApiError::InvalidParam(
                "'kind' must be radius or diameter".into(),
            ));
        }
    };
    let Some(new) = new else {
        return Ok(());
    };
    let to_diameter = matches!(new, Diameter(..));
    let expression = sf.dimension_expression(cid).map(str::to_string);
    s.document
        .edit_sketch(id, |sk| sk.constraints[&cid].kind = new)?;
    if let Some(e) = expression {
        s.document
            .set_dimension_expression(id, cid, &rescale_expression(&e, to_diameter))?;
    }
    Ok(())
}

/// Sets a dimension's value: a number (degrees for angles) replaces any
/// expression, text binds an expression (empty text removes the link) and
/// `Name=expr` creates the user parameter `Name` and binds to it.
fn set_value(s: &mut Session, id: FeatureId, cid: ConstraintId, value: &Value) -> ApiResult<()> {
    let c = s.document.sketch(id)?.sketch.constraints[&cid].clone();
    if c.is_driven_dimension() {
        return Err(ApiError::InvalidParam(format!(
            "dimension {} is driven: it measures the geometry; pass driven: false to make it \
             driving",
            cid.0
        )));
    }
    match value {
        Value::Number(_) => {
            let mut v = as_f64(value, "value")?;
            if c.kind.is_angle() {
                v = v.to_radians();
            }
            s.document
                .edit_sketch(id, |sk| sk.constraints[&cid].kind.set_value(v))?;
            s.document.set_dimension_expression(id, cid, "")?;
        }
        Value::String(t) if t.contains('=') => {
            let (name, rhs) = inline_parameter(t)?;
            create_inline_parameter(s, &name, &rhs, unit_of(&c.kind))?;
            s.document.set_dimension_expression(id, cid, &name)?;
        }
        Value::String(e) => s.document.set_dimension_expression(id, cid, e)?,
        _ => {
            return Err(ApiError::InvalidParam(
                "'value' must be a number or expression".into(),
            ));
        }
    }
    Ok(())
}

/// Applies the changes of `sketch.set_dimension` in order: radius/diameter,
/// driven/driving, value. Returns whether the dimension became driving.
fn change_dimension(
    s: &mut Session,
    id: FeatureId,
    cid: ConstraintId,
    value: Option<&Value>,
    driven: Option<bool>,
    kind: Option<&str>,
) -> ApiResult<bool> {
    if let Some(k) = kind {
        switch_radius_diameter(s, id, cid, k)?;
    }
    let mut made_driving = false;
    if let Some(d) = driven {
        let is_driven = s.document.sketch(id)?.sketch.constraints[&cid].driven;
        if d && !is_driven {
            // A dimension made driven loses its expression for good.
            s.document.set_dimension_expression(id, cid, "")?;
            s.document.edit_sketch(id, |sk| sk.set_driven(cid, true))?;
        } else if !d && is_driven {
            // Driving at the last measurement, so nothing moves.
            s.document.edit_sketch(id, |sk| sk.set_driven(cid, false))?;
            made_driving = true;
        }
    }
    if let Some(v) = value {
        set_value(s, id, cid, v)?;
    }
    Ok(made_driving)
}

/// Runs [`change_dimension`] as one checked edit: regenerates, and rolls
/// everything back when the sketch no longer solves, its feature fails, or
/// a dimension made driving over-constrains it.
fn checked_change(
    s: &mut Session,
    id: FeatureId,
    cid: ConstraintId,
    value: Option<&Value>,
    driven: Option<bool>,
    kind: Option<&str>,
) -> ApiResult<Value> {
    let c = s
        .document
        .sketch(id)?
        .sketch
        .constraints
        .get(&cid)
        .cloned()
        .ok_or_else(|| ApiError::State("no such constraint".into()))?;
    if !c.kind.is_dimension() {
        return Err(ApiError::InvalidParam(format!(
            "constraint {} ({}) is not a dimension",
            cid.0,
            c.kind.name()
        )));
    }
    let before = Before::of(s, id);
    let bad_before = bad_dimensions(s);
    let depth = s.document.undo_depth();
    let made_driving = match change_dimension(s, id, cid, value, driven, kind) {
        Ok(m) => m,
        Err(e) => {
            roll_back(s, depth);
            return Err(e);
        }
    };
    let regen = s.regenerate();
    if let Some(why) = bad_value(s, id, cid) {
        roll_back(s, depth);
        return Err(ApiError::InvalidParam(format!(
            "dimension {} was not changed: {why}",
            cid.0
        )));
    }
    if let Some((name, sketch, why)) = newly_bad(s, &bad_before) {
        roll_back(s, depth);
        return Err(ApiError::InvalidParam(format!(
            "dimension {} was not changed: it would make dimension {name} of sketch {} wrong \
             ({why})",
            cid.0, sketch.0
        )));
    }
    if let Some(refusal) = judge(s, id, before, made_driving) {
        roll_back(s, depth);
        return Err(ApiError::State(match refusal {
            Refusal::OverConstrained => format!(
                "making dimension {} driving would over-constrain the sketch; it stays driven",
                cid.0
            ),
            Refusal::Conflict(_) if made_driving => format!(
                "making dimension {} driving conflicts with the sketch; it stays driven",
                cid.0
            ),
            Refusal::Conflict(_) => {
                "the sketch cannot be solved with that value; the dimension was not changed".into()
            }
            Refusal::Failed(msg) => format!("the dimension was not changed: {msg}"),
        }));
    }
    let mut v = dimension_result(s, id, cid);
    v["regeneration"] = regen;
    Ok(v)
}

/// `sketch.set_dimension`: value or expression, driven/driving toggle and
/// radius/diameter switch of a dimension.
pub(super) fn set_dimension(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = s.sketch_target(feature_opt(args, "sketch")?)?;
    let cid = ConstraintId(int_req(args, "constraint")? as u32);
    let value = get(args, "value").cloned();
    let driven = match get(args, "driven") {
        Some(_) => Some(bool_opt(args, "driven", false)?),
        None => None,
    };
    let kind = str_opt(args, "kind")?.map(|k| k.trim().to_ascii_lowercase());
    let label = label_arg(args)?;
    if value.is_none() && driven.is_none() && kind.is_none() && label == LabelArg::Keep {
        return Err(ApiError::InvalidParam(
            "give 'value', 'driven', 'kind' or 'label'".into(),
        ));
    }
    if driven == Some(true) && value.is_some() {
        return Err(ApiError::InvalidParam(
            "a driven dimension measures the geometry and takes no value".into(),
        ));
    }
    if value.is_none() && driven.is_none() && kind.is_none() {
        // Only the label moves: nothing to solve or check.
        let is_dimension = s
            .document
            .sketch(id)?
            .sketch
            .constraints
            .get(&cid)
            .map(|c| c.kind.is_dimension());
        match is_dimension {
            Some(true) => {}
            Some(false) => {
                return Err(ApiError::InvalidParam(format!(
                    "constraint {} is not a dimension",
                    cid.0
                )));
            }
            None => return Err(ApiError::State("no such constraint".into())),
        }
        place_label(s, id, cid, label)?;
        let regen = s.regenerate();
        let mut v = dimension_result(s, id, cid);
        v["regeneration"] = regen;
        return Ok(v);
    }
    let v = checked_change(s, id, cid, value.as_ref(), driven, kind.as_deref())?;
    finish_label(s, id, cid, label, v)
}

/// `sketch.rename_dimension`: gives a dimension's model parameter a new
/// name, rewriting every reference.
pub(super) fn rename_dimension(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let id = s.sketch_target(feature_opt(args, "sketch")?)?;
    let cid = ConstraintId(int_req(args, "constraint")? as u32);
    let name = str_req(args, "name")?.trim().to_string();
    let old = s.document.dimension_name(id, cid).map(str::to_string);
    s.document.rename_dimension(id, cid, &name)?;
    let regen = s.regenerate();
    Ok(json!({"constraint": cid.0, "name": name, "old_name": old, "regeneration": regen}))
}

// ---------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------

/// `parameter.set`: a user parameter, or the value or expression of a
/// model parameter (sketch dimension), with the checks of
/// `sketch.set_dimension`.
pub(super) fn parameter_set(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let name = str_req(args, "name")?.trim().to_string();
    if let Some((sketch, cid)) = s.document.find_dimension(&name) {
        if get(args, "comment").is_some() {
            return Err(ApiError::InvalidParam(format!(
                "'{name}' is a model parameter (a dimension of sketch {}); model parameters have \
                 no comment",
                sketch.0
            )));
        }
        let value = req(args, "expression")?.clone();
        let mut v = checked_change(s, sketch, cid, Some(&value), None, None)?;
        v["kind"] = json!("model");
        v["sketch"] = json!(sketch.0);
        return Ok(v);
    }
    let expression = expr_req(args, "expression")?;
    let comment = str_opt(args, "comment")?;
    let bad_before = bad_dimensions(s);
    let depth = s.document.undo_depth();
    s.document.set_parameter(&name, &expression)?;
    if let Some(c) = comment
        && let Err(e) = s.document.set_parameter_comment(&name, c)
    {
        roll_back(s, depth);
        return Err(e.into());
    }
    let regen = s.regenerate();
    // A value that brings a driving dimension to zero (or a length below
    // zero) is refused, as the dimension's value box refuses it.
    if let Some((dim, sketch, why)) = newly_bad(s, &bad_before) {
        roll_back(s, depth);
        return Err(ApiError::InvalidParam(format!(
            "parameter {name} was not set to {expression}: dimension {dim} of sketch {} would \
             be wrong ({why})",
            sketch.0
        )));
    }
    let value = s.document.parameter_value(&name).map(|v| v.to_string());
    Ok(
        json!({"name": name, "kind": "user", "expression": expression, "value": value, "regeneration": regen}),
    )
}

/// `parameter.list`: user parameters, then the model parameters (every
/// sketch dimension) in timeline order. Values are millimetres or degrees.
pub(super) fn parameter_list(s: &Session) -> Value {
    let doc = &s.document;
    let values = doc.parameter_values();
    let errors: std::collections::HashMap<&str, String> = doc
        .parameter_errors()
        .iter()
        .map(|(n, e)| (n.as_str(), e.to_string()))
        .collect();
    let mut out: Vec<Value> = doc
        .parameters()
        .items
        .iter()
        .map(|(n, p)| {
            let v = values.get(n).copied();
            json!({
                "name": n,
                "kind": "user",
                "expression": p.expression,
                "comment": p.comment,
                "value": v.map(display_value),
                "unit": v.map(|v| unit_label(v.unit)),
                "display": v.map(|v| s.document.settings().format(v)),
                "display_unit": v.map(|v| s.document.settings().symbol(v.unit)),
                "error": errors.get(n.as_str()),
            })
        })
        .collect();
    for m in doc.model_parameters() {
        let v = values.get(&m.name).copied();
        out.push(json!({
            "name": m.name,
            "kind": "model",
            "expression": m.expression.clone().unwrap_or_else(|| m.stored.to_string()),
            "bound": m.expression.is_some(),
            "comment": "",
            "value": v.map(display_value),
            "unit": unit_label(m.stored.unit),
            "display": v.map(|v| s.document.settings().format(v)),
                "display_unit": v.map(|v| s.document.settings().symbol(v.unit)),
            "error": errors.get(m.name.as_str()),
            "sketch": m.sketch.0,
            "sketch_name": doc.feature(m.sketch).map(|f| f.name.clone()),
            "constraint": m.constraint.0,
            "dimension": m.kind,
            "driven": m.driven,
        }));
    }
    json!({ "parameters": out })
}

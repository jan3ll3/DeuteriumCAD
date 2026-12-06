//! Model parameters: every sketch dimension is a named parameter.
//!
//! Each sketch dimension gets a model parameter named `d1`, `d2`, …
//! in creation order; the name can be changed and used in any expression
//! (other dimensions, feature values such as an extrude distance, user
//! parameters). The names live on the sketch feature
//! ([`SketchFeature::dimension_names`](crate::SketchFeature)) and the counter
//! for default names in the definition
//! ([`DocumentDef::dimension_counter`]); the counter never goes back, so the
//! name of a deleted dimension is not handed out again. Names are given (and
//! the names and expressions of deleted dimensions dropped) when the
//! document regenerates, so every way of adding a dimension gets one.
//!
//! Values are kept simple and deterministic: a driving dimension with an
//! expression is evaluated from it, together with the user parameters and in
//! dependency order; every other dimension contributes the value stored in
//! its constraint at the start of regeneration — the set value of a driving
//! dimension, the last measurement of a driven one. Regeneration stores the
//! solved values back into the definition and runs once more when a driven
//! measurement that some expression references has changed, so such
//! references see the current measurement when
//! [`Document::regenerate`](crate::Document::regenerate) returns (a driving
//! dimension that depends on a driven one of its own sketch is a feedback
//! loop; it gets a few rounds, not a fixed point). A feature whose
//! expressions reference a dimension of an earlier sketch, directly or
//! through user parameters, depends on that sketch: it is evaluated after
//! it and again whenever it changes.

use crate::document::DocumentDef;
use crate::expr::{Expr, ExprError, Unit, Value};
use crate::feature::{Feature, FeatureId, FeatureKind};
use crate::params::Entry;
use crate::regen::FeatureResult;
use cad_sketch::{ConstraintId, ConstraintKind};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Can `name` be given to a new parameter or a dimension? It must be an
/// identifier and not a unit, function or constant of the expression
/// language.
pub fn is_valid_name(name: &str) -> bool {
    crate::expr::is_identifier(name) && !crate::expr::is_reserved(name)
}

/// Unit of a dimension's value: angle for angle dimensions, length for every
/// other dimension.
pub fn dimension_unit(kind: &ConstraintKind) -> Unit {
    if kind.is_angle() {
        Unit::Angle
    } else {
        Unit::Length
    }
}

/// The value of a dimensional constraint with its unit (millimetres or
/// radians).
pub fn dimension_value(kind: &ConstraintKind) -> Option<Value> {
    let v = kind.value()?;
    Some(if kind.is_angle() {
        Value::rad(v)
    } else {
        Value::mm(v)
    })
}

/// A sketch dimension seen as a model parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelParameter {
    /// Parameter name (`d1`, or the name given by the user).
    pub name: String,
    /// Sketch feature that owns the dimension.
    pub sketch: FeatureId,
    /// The dimensional constraint.
    pub constraint: ConstraintId,
    /// Kind of dimension ("Length", "Radius", …).
    pub kind: &'static str,
    /// Expression that drives the dimension, if any.
    pub expression: Option<String>,
    /// Value stored in the constraint (millimetres or radians): the set
    /// value, the last evaluated expression or the last measurement.
    pub stored: Value,
    /// Is it a driven (reference) dimension?
    pub driven: bool,
}

/// Every named dimension of the document: sketch features in timeline
/// order, dimensions in creation order.
pub fn model_parameters(def: &DocumentDef) -> Vec<ModelParameter> {
    let mut out = Vec::new();
    for f in &def.features {
        let FeatureKind::Sketch(s) = &f.kind else {
            continue;
        };
        for (cid, c) in &s.sketch.constraints {
            let (Some(name), Some(stored)) = (s.dimension_name(*cid), dimension_value(&c.kind))
            else {
                continue;
            };
            out.push(ModelParameter {
                name: name.to_string(),
                sketch: f.id,
                constraint: *cid,
                kind: c.kind.name(),
                expression: s.dimension_expression(*cid).map(str::to_string),
                stored,
                driven: c.driven,
            });
        }
    }
    out
}

/// The sketch and constraint of the dimension named `name`.
pub fn find_dimension(def: &DocumentDef, name: &str) -> Option<(FeatureId, ConstraintId)> {
    def.features.iter().find_map(|f| match &f.kind {
        FeatureKind::Sketch(s) => s.dimension_named(name).map(|c| (f.id, c)),
        _ => None,
    })
}

/// Is `name` taken by a user parameter or a dimension?
pub fn name_in_use(def: &DocumentDef, name: &str) -> bool {
    def.parameters.items.contains_key(name) || find_dimension(def, name).is_some()
}

/// Everything whose expression references `name`, described for a message:
/// user parameters, dimensions (by name and sketch) and other features.
pub fn users_of(def: &DocumentDef, name: &str) -> Vec<String> {
    let refers = |e: &str| crate::params::references(e, name);
    let mut out: Vec<String> = def
        .parameters
        .users_of(name)
        .into_iter()
        .map(|p| format!("parameter {p}"))
        .collect();
    for f in &def.features {
        if let FeatureKind::Sketch(s) = &f.kind {
            for (cid, e) in &s.dimension_expressions {
                if refers(e) {
                    let dim = s
                        .dimension_name(*cid)
                        .map_or_else(|| format!("dimension {}", cid.0), str::to_string);
                    out.push(format!("{dim} in {}", f.name));
                }
            }
            for (tid, e) in &s.text_expressions {
                if refers(e) {
                    out.push(format!("the height of text {} in {}", tid.0, f.name));
                }
            }
            for (pid, _, e) in &s.pattern_expressions {
                if refers(e) {
                    out.push(format!("pattern {} in {}", pid.0, f.name));
                }
            }
        } else if f.expressions().into_iter().any(refers) {
            out.push(f.name.clone());
        }
    }
    out
}

/// Gives every dimension without a name the next free default name `d<n>`,
/// and drops the names and expressions of constraints that are gone (or no
/// longer dimensions), the expressions of driven dimensions (a driven
/// dimension measures; its expression does not come back when
/// it is made driving again) and names that clash with a user parameter or
/// an earlier dimension. Returns whether anything changed.
pub(crate) fn normalize(def: &mut DocumentDef) -> bool {
    let mut changed = false;
    let mut used: HashSet<String> = def.parameters.items.keys().cloned().collect();
    for f in &mut def.features {
        let FeatureKind::Sketch(s) = &mut f.kind else {
            continue;
        };
        let constraints = &s.sketch.constraints;
        let is_dim = |c: &ConstraintId| constraints.get(c).is_some_and(|c| c.kind.is_dimension());
        let is_driving = |c: &ConstraintId| constraints.get(c).is_some_and(|c| !c.driven);
        let mut named: HashSet<ConstraintId> = HashSet::new();
        let before = (s.dimension_names.len(), s.dimension_expressions.len());
        s.dimension_names.retain(|(c, name)| {
            is_dim(c)
                && !named.contains(c)
                && is_valid_name(name)
                && used.insert(name.clone())
                && named.insert(*c)
        });
        let mut bound: HashSet<ConstraintId> = HashSet::new();
        s.dimension_expressions
            .retain(|(c, _)| is_dim(c) && is_driving(c) && bound.insert(*c));
        changed |= before != (s.dimension_names.len(), s.dimension_expressions.len());
        // Labels go with their dimensions.
        let mut placed: HashSet<ConstraintId> = HashSet::new();
        let labels = s.dimension_labels.len();
        s.dimension_labels
            .retain(|(c, at)| is_dim(c) && at.is_finite() && placed.insert(*c));
        changed |= labels != s.dimension_labels.len();
        // Text heights go with their texts.
        let texts = s.text_expressions.len();
        let alive = &s.sketch.texts;
        s.text_expressions.retain(|(t, _)| alive.contains_key(t));
        changed |= texts != s.text_expressions.len();
        // Pattern values go with their patterns.
        let patterns = s.pattern_expressions.len();
        let alive = &s.sketch.patterns;
        s.pattern_expressions
            .retain(|(p, _, _)| alive.contains_key(p));
        changed |= patterns != s.pattern_expressions.len();
    }
    for f in &mut def.features {
        let FeatureKind::Sketch(s) = &mut f.kind else {
            continue;
        };
        let unnamed: Vec<ConstraintId> = s
            .sketch
            .constraints
            .iter()
            .filter(|(c, k)| k.kind.is_dimension() && s.dimension_name(**c).is_none())
            .map(|(c, _)| *c)
            .collect();
        for c in unnamed {
            let name = loop {
                def.dimension_counter += 1;
                let candidate = format!("d{}", def.dimension_counter);
                if !used.contains(&candidate) {
                    break candidate;
                }
            };
            used.insert(name.clone());
            s.dimension_names.push((c, name));
            changed = true;
        }
    }
    changed
}

/// Evaluates the user parameters and the model parameters together (see
/// the module documentation), recording the user parameters' values.
pub(crate) fn evaluate(
    def: &mut DocumentDef,
) -> (HashMap<String, Value>, Vec<(String, ExprError)>) {
    let mut entries = def.parameters.entries();
    for m in model_parameters(def) {
        let entry = match m.expression {
            Some(text) if !m.driven => Entry::Expr {
                text,
                unit: Some(m.stored.unit),
            },
            _ => Entry::Value(m.stored),
        };
        entries.push((m.name, entry));
    }
    let (values, errors) = crate::params::evaluate_entries(&entries);
    def.parameters.store_values(&values);
    (values, errors)
}

/// Stores the solved values of driven and expression-driven dimensions in
/// the definition (the value of an expression-driven dimension is the
/// evaluated expression, that of a driven one the measurement). Returns the
/// names of the driven dimensions whose stored value changed.
pub(crate) fn store_solved_values(
    def: &mut DocumentDef,
    results: &HashMap<FeatureId, Arc<FeatureResult>>,
) -> Vec<String> {
    let mut changed = Vec::new();
    for f in &mut def.features {
        let FeatureKind::Sketch(s) = &mut f.kind else {
            continue;
        };
        let Some(solved) = results.get(&f.id).and_then(|r| r.sketch.as_ref()) else {
            continue;
        };
        let bound: HashSet<ConstraintId> =
            s.dimension_expressions.iter().map(|(c, _)| *c).collect();
        for (cid, c) in s.sketch.constraints.iter_mut() {
            if !c.kind.is_dimension() || !(c.driven || bound.contains(cid)) {
                continue;
            }
            let Some(now) = solved.sketch.constraints.get(cid) else {
                continue;
            };
            if std::mem::discriminant(&now.kind) != std::mem::discriminant(&c.kind) {
                continue;
            }
            let (Some(old), Some(new)) = (c.kind.value(), now.kind.value()) else {
                continue;
            };
            if new.is_finite() && old.to_bits() != new.to_bits() {
                c.kind.set_value(new);
                if c.driven
                    && let Some((_, name)) = s.dimension_names.iter().find(|(x, _)| x == cid)
                {
                    changed.push(name.clone());
                }
            }
        }
    }
    changed
}

/// Keeps the patterns that regeneration rebuilt (an expression changed a
/// quantity, distance or angle): the definition takes over the solved
/// sketch, so its instances and their entities exist where commands look
/// for them. Deterministic, so the next regeneration finds nothing to do.
pub(crate) fn store_synced_patterns(
    def: &mut DocumentDef,
    results: &HashMap<FeatureId, Arc<FeatureResult>>,
) {
    for f in &mut def.features {
        let FeatureKind::Sketch(s) = &mut f.kind else {
            continue;
        };
        let Some(solved) = results.get(&f.id).and_then(|r| r.sketch.as_ref()) else {
            continue;
        };
        if s.sketch.patterns != solved.sketch.patterns {
            s.sketch = solved.sketch.clone();
        }
    }
}

/// Does any expression of the document (user parameters, feature values,
/// dimension expressions) reference one of `names`?
pub(crate) fn is_referenced(def: &DocumentDef, names: &[String]) -> bool {
    let hit =
        |e: &str| Expr::parse(e).is_ok_and(|x| x.references().iter().any(|r| names.contains(r)));
    def.parameters.items.values().any(|p| hit(&p.expression))
        || def
            .features
            .iter()
            .any(|f| f.expressions().into_iter().any(hit))
}

/// Which sketch owns each dimension name.
pub(crate) fn dimension_owners(def: &DocumentDef) -> HashMap<String, FeatureId> {
    let mut out = HashMap::new();
    for f in &def.features {
        if let FeatureKind::Sketch(s) = &f.kind {
            for (_, name) in &s.dimension_names {
                out.entry(name.clone()).or_insert(f.id);
            }
        }
    }
    out
}

/// The sketches (other than `f` itself) whose dimensions the expressions of
/// `f` reference, directly or through user parameters.
pub(crate) fn referenced_sketches(
    def: &DocumentDef,
    owners: &HashMap<String, FeatureId>,
    f: &Feature,
) -> Vec<FeatureId> {
    let mut out = Vec::new();
    if owners.is_empty() {
        return out;
    }
    let refs = |e: &str| Expr::parse(e).map(|x| x.references()).unwrap_or_default();
    let mut stack: Vec<String> = f.expressions().into_iter().flat_map(refs).collect();
    let mut seen: HashSet<String> = HashSet::new();
    while let Some(name) = stack.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        if let Some(p) = def.parameters.items.get(&name) {
            stack.extend(refs(&p.expression));
        } else if let Some(&sketch) = owners.get(&name)
            && sketch != f.id
            && !out.contains(&sketch)
        {
            out.push(sketch);
        }
    }
    out
}

/// The feature as its regeneration signature sees it: dimension names and
/// label positions and the stored values of driven and expression-driven
/// dimensions are left out. Names and labels do not change the result,
/// driven values are outputs, and expression values are recomputed from the
/// expressions (whose inputs the signature covers), so storing them back
/// (or dragging a label) must not invalidate the cache.
pub(crate) fn signature_view(f: &Feature) -> Cow<'_, Feature> {
    let FeatureKind::Sketch(s) = &f.kind else {
        return Cow::Borrowed(f);
    };
    let bound = |c: &ConstraintId| s.dimension_expressions.iter().any(|(x, _)| x == c);
    let outputs: Vec<ConstraintId> = s
        .sketch
        .constraints
        .iter()
        .filter(|(cid, c)| c.kind.is_dimension() && (c.driven || bound(cid)))
        .map(|(cid, _)| *cid)
        .collect();
    if outputs.is_empty() && s.dimension_names.is_empty() && s.dimension_labels.is_empty() {
        return Cow::Borrowed(f);
    }
    let mut view = f.clone();
    if let FeatureKind::Sketch(s) = &mut view.kind {
        s.dimension_names.clear();
        s.dimension_labels.clear();
        for cid in outputs {
            if let Some(c) = s.sketch.constraints.get_mut(&cid) {
                c.kind.set_value(0.0);
            }
        }
    }
    Cow::Owned(view)
}

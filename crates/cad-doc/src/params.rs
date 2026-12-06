//! Named user parameters with expressions.

use crate::expr::{Expr, ExprError, Unit, Value};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// A user parameter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    /// Expression text.
    pub expression: String,
    /// Optional comment.
    pub comment: String,
    /// Last evaluated value (not authoritative; recomputed on evaluation).
    #[serde(default)]
    pub value: Option<Value>,
}

/// Ordered table of parameters.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Parameters {
    /// Parameters by name, in creation order.
    pub items: IndexMap<String, Parameter>,
}

impl Parameters {
    /// Empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets (or adds) a parameter expression. Returns the parse error if
    /// the expression is invalid (the table is left unchanged).
    pub fn set(&mut self, name: &str, expression: &str) -> Result<(), ExprError> {
        Expr::parse(expression)?;
        let entry = self.items.entry(name.to_string()).or_insert(Parameter {
            expression: String::new(),
            comment: String::new(),
            value: None,
        });
        entry.expression = expression.to_string();
        entry.value = None;
        Ok(())
    }

    /// Removes a parameter.
    pub fn remove(&mut self, name: &str) -> bool {
        self.items.shift_remove(name).is_some()
    }

    /// Renames a parameter, rewriting references in other expressions.
    pub fn rename(&mut self, old: &str, new: &str) -> bool {
        if !self.items.contains_key(old) || self.items.contains_key(new) {
            return false;
        }
        let entries: Vec<(String, Parameter)> = self
            .items
            .drain(..)
            .map(|(k, mut v)| {
                v.expression = rename_in_expression(&v.expression, old, new);
                v.value = None;
                (if k == old { new.to_string() } else { k }, v)
            })
            .collect();
        self.items = entries.into_iter().collect();
        true
    }

    /// Evaluates all parameters in dependency order, storing values and
    /// returning them. Errors are reported per parameter; parameters that
    /// cannot be evaluated are omitted from the result.
    pub fn evaluate(&mut self) -> (HashMap<String, Value>, Vec<(String, ExprError)>) {
        let (values, errors) = evaluate_entries(&self.entries());
        self.store_values(&values);
        (values, errors)
    }

    /// The parameters as entries of [`evaluate_entries`].
    pub(crate) fn entries(&self) -> Vec<(String, Entry)> {
        self.items
            .iter()
            .map(|(k, p)| {
                let entry = Entry::Expr {
                    text: p.expression.clone(),
                    unit: None,
                };
                (k.clone(), entry)
            })
            .collect()
    }

    /// Records evaluated values on the parameters.
    pub(crate) fn store_values(&mut self, values: &HashMap<String, Value>) {
        for (k, p) in self.items.iter_mut() {
            p.value = values.get(k).copied();
        }
    }

    /// Rewrites references to `old` as `new` in every parameter expression
    /// (for a renamed dimension; [`Parameters::rename`] renames a parameter).
    pub(crate) fn rewrite_references(&mut self, old: &str, new: &str) {
        for p in self.items.values_mut() {
            let rewritten = rename_in_expression(&p.expression, old, new);
            if rewritten != p.expression {
                p.expression = rewritten;
                p.value = None;
            }
        }
    }

    /// Names of the parameters whose expressions reference `name`.
    pub fn users_of(&self, name: &str) -> Vec<String> {
        self.items
            .iter()
            .filter(|(k, p)| *k != name && references(&p.expression, name))
            .map(|(k, _)| k.clone())
            .collect()
    }

    /// Evaluates an expression in the context of the current parameter
    /// values (parameters must have been evaluated).
    pub fn eval(&self, expression: &str) -> Result<Value, ExprError> {
        let env = |n: &str| {
            self.items
                .get(n)
                .and_then(|p| p.value)
                .or_else(|| (n == "pi").then_some(Value::number(std::f64::consts::PI)))
        };
        crate::expr::eval_expr(expression, &env)
    }

    /// Number of parameters.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Is the table empty?
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// What a name stands for in [`evaluate_entries`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Entry {
    /// An expression. With a unit the result is read the way a field of that
    /// unit reads its text: a plain number is millimetres for a length and
    /// degrees for an angle, and a value of another kind is an error.
    Expr {
        /// Expression text.
        text: String,
        /// Unit of the field the expression drives, if any.
        unit: Option<Unit>,
    },
    /// A known value.
    Value(Value),
}

/// Evaluates named entries in dependency order. The first entry of a name
/// wins. Errors are reported per name; names that cannot be evaluated are
/// left out of the values (and an entry that depends on one fails too).
pub(crate) fn evaluate_entries(
    entries: &[(String, Entry)],
) -> (HashMap<String, Value>, Vec<(String, ExprError)>) {
    let mut values: HashMap<String, Value> = HashMap::new();
    let mut errors: Vec<(String, ExprError)> = Vec::new();
    let mut failed: HashSet<String> = HashSet::new();
    let known: HashSet<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    let mut parsed: IndexMap<&str, (Expr, Option<Unit>)> = IndexMap::new();
    for (name, entry) in entries {
        if values.contains_key(name) || parsed.contains_key(name.as_str()) || failed.contains(name)
        {
            continue;
        }
        match entry {
            Entry::Value(v) => {
                values.insert(name.clone(), *v);
            }
            Entry::Expr { text, unit } => match Expr::parse(text) {
                Ok(e) => {
                    parsed.insert(name.as_str(), (e, *unit));
                }
                Err(e) => {
                    failed.insert(name.clone());
                    errors.push((name.clone(), e));
                }
            },
        }
    }
    let pi = Value::number(std::f64::consts::PI);
    // Iteratively evaluate those whose dependencies are available.
    let mut remaining: Vec<&str> = parsed.keys().copied().collect();
    loop {
        let mut progressed = false;
        let mut next = Vec::new();
        for name in remaining {
            let (expr, unit) = &parsed[name];
            let refs = expr.references();
            let outcome = if refs.iter().all(|r| values.contains_key(r) || r == "pi") {
                let env = |n: &str| values.get(n).copied().or((n == "pi").then_some(pi));
                Some(expr.eval(&env).and_then(|v| coerce(v, *unit)))
            } else if let Some(missing) = refs
                .iter()
                .find(|r| !known.contains(r.as_str()) && *r != "pi")
            {
                Some(Err(ExprError::UnknownIdent(missing.clone())))
            } else {
                refs.iter()
                    .find(|r| failed.contains(*r))
                    .map(|bad| Err(ExprError::Dependency(bad.clone())))
            };
            match outcome {
                Some(Ok(v)) => {
                    values.insert(name.to_string(), v);
                    progressed = true;
                }
                Some(Err(e)) => {
                    failed.insert(name.to_string());
                    errors.push((name.to_string(), e));
                    progressed = true;
                }
                None => next.push(name),
            }
        }
        remaining = next;
        if remaining.is_empty() {
            break;
        }
        if !progressed {
            for name in remaining {
                errors.push((name.to_string(), ExprError::Cycle(name.to_string())));
            }
            break;
        }
    }
    (values, errors)
}

/// Reads a value as a field of `unit` does (see [`Entry::Expr`]).
fn coerce(v: Value, unit: Option<Unit>) -> Result<Value, ExprError> {
    let label = |u: Unit| match u {
        Unit::None => "plain number",
        Unit::Length => "length",
        Unit::Angle => "angle",
    };
    match (unit, v.unit) {
        (None | Some(Unit::None), _) => Ok(v),
        (Some(Unit::Length), Unit::Length | Unit::None) => Ok(Value::mm(v.value)),
        (Some(Unit::Angle), Unit::Angle) => Ok(v),
        (Some(Unit::Angle), Unit::None) => Ok(Value::deg(v.value)),
        (Some(want), got) => Err(ExprError::Units(format!(
            "expected a {}, got a {}",
            label(want),
            label(got)
        ))),
    }
}

/// Does the expression reference `name`? (False for expressions that do
/// not parse.)
pub(crate) fn references(expression: &str, name: &str) -> bool {
    Expr::parse(expression).is_ok_and(|e| e.references().iter().any(|r| r == name))
}

pub(crate) fn rename_in_expression(src: &str, old: &str, new: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < bytes.len() && ((bytes[i] as char).is_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let ident = &src[start..i];
            out.push_str(if ident == old { new } else { ident });
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependency_order_and_errors() {
        let mut p = Parameters::new();
        p.set("depth", "height / 2").unwrap();
        p.set("height", "width * 0.5").unwrap();
        p.set("width", "40 mm").unwrap();
        p.set("bad", "nothing + 1").unwrap();
        p.set("loop_a", "loop_b + 1").unwrap();
        p.set("loop_b", "loop_a + 1").unwrap();
        let (vals, errs) = p.evaluate();
        assert!((vals["depth"].value - 10.0).abs() < 1e-12);
        assert!(
            errs.iter()
                .any(|(n, e)| n == "bad" && matches!(e, ExprError::UnknownIdent(_)))
        );
        assert!(
            errs.iter()
                .any(|(n, e)| n.starts_with("loop_") && matches!(e, ExprError::Cycle(_)))
        );
        assert!(p.rename("width", "w"));
        assert_eq!(p.items["height"].expression, "w * 0.5");
        let (vals, _) = p.evaluate();
        assert!((vals["height"].value - 20.0).abs() < 1e-12);
        assert!(p.eval("w + 1 mm").is_ok());
        assert!(p.set("x", "1 +").is_err());
    }

    #[test]
    fn entries_with_units_and_failed_dependencies() {
        let expr = |text: &str, unit: Option<Unit>| Entry::Expr {
            text: text.into(),
            unit,
        };
        let entries = vec![
            ("w".to_string(), expr("40", None)),
            ("len".to_string(), expr("w / 2", Some(Unit::Length))),
            ("tilt".to_string(), expr("30", Some(Unit::Angle))),
            ("fixed".to_string(), Entry::Value(Value::mm(7.0))),
            ("bad".to_string(), expr("tilt + fixed", None)),
            ("after_bad".to_string(), expr("bad * 2", None)),
            ("wrong_unit".to_string(), expr("10 mm", Some(Unit::Angle))),
            // The first entry of a name wins.
            ("w".to_string(), expr("1", None)),
        ];
        let (values, errors) = evaluate_entries(&entries);
        assert_eq!(values["w"], Value::number(40.0));
        assert_eq!(values["len"], Value::mm(20.0), "plain numbers are mm");
        assert_eq!(
            values["tilt"],
            Value::deg(30.0),
            "plain numbers are degrees"
        );
        assert_eq!(values["fixed"], Value::mm(7.0));
        let error = |n: &str| errors.iter().find(|(m, _)| m == n).map(|(_, e)| e.clone());
        assert!(matches!(error("bad"), Some(ExprError::Units(_))));
        assert_eq!(
            error("after_bad"),
            Some(ExprError::Dependency("bad".into())),
            "not reported as a cycle"
        );
        assert!(matches!(error("wrong_unit"), Some(ExprError::Units(_))));
        assert_eq!(errors.len(), 3, "{errors:?}");
    }
}

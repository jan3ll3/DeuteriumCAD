//! Expression language for parameters and dimensions.
//!
//! Grammar: numbers with optional unit suffix (`10 mm`, `2.5in`, `45 deg`),
//! identifiers (parameter names), `+ - * / ^`, unary minus, parentheses and
//! functions (`sin cos tan asin acos atan sqrt abs min max floor ceil round
//! pow`). Lengths evaluate to millimetres, angles to radians. Trigonometric
//! functions take angles (a plain number is interpreted as degrees)
//! and inverse functions return degrees-typed angles.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;

/// Physical dimension of a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Unit {
    /// Dimensionless.
    None,
    /// Length (stored in millimetres).
    Length,
    /// Angle (stored in radians).
    Angle,
}

/// A value with its dimension.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Value {
    /// Magnitude in base units.
    pub value: f64,
    /// Dimension.
    pub unit: Unit,
}

impl Value {
    /// Dimensionless value.
    pub const fn number(v: f64) -> Self {
        Self {
            value: v,
            unit: Unit::None,
        }
    }
    /// Length in millimetres.
    pub const fn mm(v: f64) -> Self {
        Self {
            value: v,
            unit: Unit::Length,
        }
    }
    /// Angle in radians.
    pub const fn rad(v: f64) -> Self {
        Self {
            value: v,
            unit: Unit::Angle,
        }
    }
    /// Angle in degrees.
    pub fn deg(v: f64) -> Self {
        Self {
            value: v.to_radians(),
            unit: Unit::Angle,
        }
    }
    /// Value as a plain number regardless of unit.
    pub fn as_f64(&self) -> f64 {
        self.value
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.unit {
            Unit::None => write!(f, "{}", trim(self.value)),
            Unit::Length => write!(f, "{} mm", trim(self.value)),
            Unit::Angle => write!(f, "{} deg", trim(self.value.to_degrees())),
        }
    }
}

fn trim(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        "0".into()
    } else {
        s.to_string()
    }
}

/// Errors from parsing or evaluating expressions.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ExprError {
    /// Syntax error.
    #[error("syntax error at {pos}: {msg}")]
    Syntax {
        /// Byte offset.
        pos: usize,
        /// Message.
        msg: String,
    },
    /// Unknown identifier.
    #[error("unknown parameter `{0}`")]
    UnknownIdent(String),
    /// Unknown function.
    #[error("unknown function `{0}`")]
    UnknownFunction(String),
    /// Unit mismatch.
    #[error("unit mismatch: {0}")]
    Units(String),
    /// Division by zero or invalid math.
    #[error("math error: {0}")]
    Math(String),
    /// Cyclic parameter dependency.
    #[error("cyclic dependency involving `{0}`")]
    Cycle(String),
    /// A referenced parameter has an error of its own.
    #[error("`{0}` cannot be evaluated")]
    Dependency(String),
}

/// A parsed expression tree.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Expr {
    /// Literal with unit.
    Literal(Value),
    /// Parameter reference.
    Ident(String),
    /// Negation.
    Neg(Box<Expr>),
    /// Binary operation.
    Binary(Op, Box<Expr>, Box<Expr>),
    /// Function call.
    Call(String, Vec<Expr>),
}

/// Binary operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    /// Addition.
    Add,
    /// Subtraction.
    Sub,
    /// Multiplication.
    Mul,
    /// Division.
    Div,
    /// Power.
    Pow,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Op(char),
    LParen,
    RParen,
    Comma,
}

fn tokenize(src: &str) -> Result<Vec<(Tok, usize)>, ExprError> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < src.len() {
        let c = src[i..].chars().next().expect("character boundary");
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        let start = i;
        if c.is_ascii_digit()
            || (c == '.' && src[i + 1..].starts_with(|c: char| c.is_ascii_digit()))
        {
            let bytes = src.as_bytes();
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
                let mut j = i + 1;
                if j < bytes.len() && matches!(bytes[j], b'+' | b'-') {
                    j += 1;
                }
                if j < bytes.len() && bytes[j].is_ascii_digit() {
                    i = j;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let text = &src[start..i];
            let v: f64 = text.parse().map_err(|_| ExprError::Syntax {
                pos: start,
                msg: format!("bad number `{text}`"),
            })?;
            if !v.is_finite() {
                return Err(ExprError::Math("number must be finite".into()));
            }
            out.push((Tok::Num(v), start));
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            i += c.len_utf8();
            while i < src.len() {
                let next = src[i..].chars().next().expect("character boundary");
                if !next.is_alphanumeric() && next != '_' {
                    break;
                }
                i += next.len_utf8();
            }
            out.push((Tok::Ident(src[start..i].to_string()), start));
            continue;
        }
        match c {
            '+' | '-' | '*' | '/' | '^' => out.push((Tok::Op(c), start)),
            '(' => out.push((Tok::LParen, start)),
            ')' => out.push((Tok::RParen, start)),
            ',' | ';' => out.push((Tok::Comma, start)),
            '\'' | '′' => out.push((Tok::Ident("ft".into()), start)),
            '"' | '″' => out.push((Tok::Ident("in".into()), start)),
            '°' => out.push((Tok::Ident("deg".into()), start)),
            _ => {
                return Err(ExprError::Syntax {
                    pos: start,
                    msg: format!("unexpected character `{c}`"),
                });
            }
        }
        i += c.len_utf8();
    }
    Ok(out)
}

struct Parser {
    toks: Vec<(Tok, usize)>,
    pos: usize,
    len: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos).map(|t| &t.0)
    }
    fn at(&self) -> usize {
        self.toks.get(self.pos).map(|t| t.1).unwrap_or(self.len)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).map(|t| t.0.clone());
        self.pos += 1;
        t
    }
    fn expr(&mut self) -> Result<Expr, ExprError> {
        let mut lhs = self.term()?;
        while let Some(Tok::Op(c)) = self.peek() {
            let op = match c {
                '+' => Op::Add,
                '-' => Op::Sub,
                _ => break,
            };
            self.next();
            let rhs = self.term()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }
    fn term(&mut self) -> Result<Expr, ExprError> {
        let mut lhs = self.factor()?;
        while let Some(Tok::Op(c)) = self.peek() {
            let op = match c {
                '*' => Op::Mul,
                '/' => Op::Div,
                _ => break,
            };
            self.next();
            let rhs = self.factor()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }
    fn factor(&mut self) -> Result<Expr, ExprError> {
        let base = self.unary()?;
        if let Some(Tok::Op('^')) = self.peek() {
            self.next();
            let exp = self.factor()?; // right associative
            return Ok(Expr::Binary(Op::Pow, Box::new(base), Box::new(exp)));
        }
        Ok(base)
    }
    fn unary(&mut self) -> Result<Expr, ExprError> {
        match self.peek() {
            Some(Tok::Op('-')) => {
                self.next();
                Ok(Expr::Neg(Box::new(self.unary()?)))
            }
            Some(Tok::Op('+')) => {
                self.next();
                self.unary()
            }
            _ => self.atom(),
        }
    }
    fn atom(&mut self) -> Result<Expr, ExprError> {
        let pos = self.at();
        match self.next() {
            Some(Tok::Num(mut v)) => {
                // Fractional inches: 1/2in and 2 1/2in apply the unit to
                // the whole fraction, rather than dividing by a length.
                let rest = &self.toks[self.pos..];
                if let [
                    (Tok::Num(n), _),
                    (Tok::Op('/'), _),
                    (Tok::Num(d), _),
                    (Tok::Ident(u), _),
                    ..,
                ] = rest
                    && unit_literal(1.0, u).is_some()
                {
                    if *d == 0.0 {
                        return Err(ExprError::Math("division by zero".into()));
                    }
                    v += n / d;
                    self.pos += 3;
                } else if let [(Tok::Op('/'), _), (Tok::Num(d), _), (Tok::Ident(u), _), ..] = rest
                    && unit_literal(1.0, u).is_some()
                {
                    if *d == 0.0 {
                        return Err(ExprError::Math("division by zero".into()));
                    }
                    v /= d;
                    self.pos += 2;
                }
                if let Some(Tok::Ident(u)) = self.peek().cloned()
                    && let Some(val) = unit_literal(v, &u)
                {
                    self.next();
                    // Feet and inches (5ft 3in) are a compound length.
                    if let Some(Tok::Num(_)) = self.peek()
                        && val.unit == Unit::Length
                    {
                        let following = self.atom()?;
                        if following
                            .eval(&|_| None)
                            .is_ok_and(|v| v.unit == Unit::Length)
                        {
                            return Ok(Expr::Binary(
                                Op::Add,
                                Box::new(Expr::Literal(val)),
                                Box::new(following),
                            ));
                        }
                        return Err(ExprError::Units(
                            "compound length needs a unit on each part".into(),
                        ));
                    }
                    return Ok(Expr::Literal(val));
                }
                Ok(Expr::Literal(Value::number(v)))
            }
            Some(Tok::Ident(name)) => {
                if let Some(Tok::LParen) = self.peek() {
                    self.next();
                    let mut args = Vec::new();
                    if let Some(Tok::RParen) = self.peek() {
                        self.next();
                        return Ok(Expr::Call(name, args));
                    }
                    loop {
                        args.push(self.expr()?);
                        match self.next() {
                            Some(Tok::Comma) => continue,
                            Some(Tok::RParen) => break,
                            _ => {
                                return Err(ExprError::Syntax {
                                    pos: self.at(),
                                    msg: "expected `,` or `)`".into(),
                                });
                            }
                        }
                    }
                    return Ok(Expr::Call(name, args));
                }
                Ok(Expr::Ident(name))
            }
            Some(Tok::LParen) => {
                let e = self.expr()?;
                match self.next() {
                    Some(Tok::RParen) => Ok(e),
                    _ => Err(ExprError::Syntax {
                        pos: self.at(),
                        msg: "expected `)`".into(),
                    }),
                }
            }
            // Said as the user typed it, not as the parser names it.
            other => Err(ExprError::Syntax {
                pos,
                msg: match other {
                    None => "a value is missing at the end".into(),
                    Some(Tok::Op(c)) => format!("unexpected `{c}`"),
                    Some(Tok::RParen) => "unexpected `)`".into(),
                    Some(Tok::Comma) => "unexpected `,`".into(),
                    Some(t) => format!("unexpected {t:?}"),
                },
            }),
        }
    }
}

/// Words of the expression language that cannot name a parameter: the unit
/// suffixes of [`unit_literal`], the functions of [`call`] and `pi`.
const RESERVED: &[&str] = &[
    "mm", "cm", "m", "in", "inch", "ft", "deg", "degree", "degrees", "rad", "radian", "radians",
    "pi", "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sqrt", "abs", "floor", "ceil",
    "round", "min", "max", "pow",
];

/// Is `name` a unit, function or constant of the expression language (and
/// so not usable as a parameter name)?
pub fn is_reserved(name: &str) -> bool {
    RESERVED.contains(&name) || unit_literal(1.0, name).is_some()
}

/// Is `name` an identifier the expression language reads as a parameter
/// reference: a letter or `_`, then letters, digits or `_`?
pub fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_')
}

fn unit_literal(v: f64, unit: &str) -> Option<Value> {
    if let Some(unit) = crate::units::LengthUnit::parse(unit) {
        return Some(Value::mm(v * unit.millimeters()));
    }
    crate::units::AngleUnit::parse(unit).map(|unit| Value::rad(v * unit.radians()))
}

impl Expr {
    /// Parses an expression.
    pub fn parse(src: &str) -> Result<Expr, ExprError> {
        let toks = tokenize(src)?;
        let mut p = Parser {
            toks,
            pos: 0,
            len: src.len(),
        };
        let e = p.expr()?;
        if p.pos < p.toks.len() {
            return Err(ExprError::Syntax {
                pos: p.at(),
                msg: "unexpected trailing input".into(),
            });
        }
        Ok(e)
    }

    /// Identifiers referenced by the expression.
    pub fn references(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.collect_refs(&mut out);
        out
    }

    fn collect_refs(&self, out: &mut Vec<String>) {
        match self {
            Expr::Literal(_) => {}
            Expr::Ident(n) => {
                if !out.contains(n) {
                    out.push(n.clone());
                }
            }
            Expr::Neg(e) => e.collect_refs(out),
            Expr::Binary(_, a, b) => {
                a.collect_refs(out);
                b.collect_refs(out);
            }
            Expr::Call(_, args) => {
                for a in args {
                    a.collect_refs(out);
                }
            }
        }
    }

    /// Evaluates with the given parameter values.
    pub fn eval(&self, env: &dyn Fn(&str) -> Option<Value>) -> Result<Value, ExprError> {
        match self {
            Expr::Literal(v) => Ok(*v),
            Expr::Ident(n) => env(n).ok_or_else(|| ExprError::UnknownIdent(n.clone())),
            Expr::Neg(e) => {
                let v = e.eval(env)?;
                Ok(Value {
                    value: -v.value,
                    unit: v.unit,
                })
            }
            Expr::Binary(op, a, b) => {
                let x = a.eval(env)?;
                let y = b.eval(env)?;
                binary(*op, x, y)
            }
            Expr::Call(name, args) => {
                let vals: Result<Vec<Value>, _> = args.iter().map(|a| a.eval(env)).collect();
                call(name, &vals?)
            }
        }
    }
}

fn binary(op: Op, x: Value, y: Value) -> Result<Value, ExprError> {
    match op {
        Op::Add | Op::Sub => {
            let unit = match (x.unit, y.unit) {
                (a, b) if a == b => a,
                (Unit::None, b) => b,
                (a, Unit::None) => a,
                (a, b) => return Err(ExprError::Units(format!("cannot add {a:?} and {b:?}"))),
            };
            let v = if op == Op::Add {
                x.value + y.value
            } else {
                x.value - y.value
            };
            Ok(Value { value: v, unit })
        }
        Op::Mul => {
            let unit = match (x.unit, y.unit) {
                (Unit::None, b) => b,
                (a, Unit::None) => a,
                (a, b) => return Err(ExprError::Units(format!("cannot multiply {a:?} by {b:?}"))),
            };
            Ok(Value {
                value: x.value * y.value,
                unit,
            })
        }
        Op::Div => {
            if y.value == 0.0 {
                return Err(ExprError::Math("division by zero".into()));
            }
            let unit = match (x.unit, y.unit) {
                (a, Unit::None) => a,
                (a, b) if a == b => Unit::None,
                (a, b) => return Err(ExprError::Units(format!("cannot divide {a:?} by {b:?}"))),
            };
            Ok(Value {
                value: x.value / y.value,
                unit,
            })
        }
        Op::Pow => {
            if y.unit != Unit::None {
                return Err(ExprError::Units("exponent must be dimensionless".into()));
            }
            let unit = if x.unit == Unit::None || y.value == 1.0 {
                x.unit
            } else {
                Unit::None
            };
            Ok(Value {
                value: x.value.powf(y.value),
                unit,
            })
        }
    }
}

fn angle_arg(v: Value) -> f64 {
    match v.unit {
        Unit::Angle => v.value,
        _ => v.value.to_radians(),
    }
}

fn call(name: &str, args: &[Value]) -> Result<Value, ExprError> {
    if matches!(
        name,
        "sin"
            | "cos"
            | "tan"
            | "asin"
            | "acos"
            | "atan"
            | "sqrt"
            | "abs"
            | "floor"
            | "ceil"
            | "round"
    ) && args.len() != 1
    {
        return Err(ExprError::Math(format!("{name} needs one argument")));
    }
    if matches!(name, "sin" | "cos" | "tan") && args[0].unit == Unit::Length {
        return Err(ExprError::Units(format!("{name} expects an angle")));
    }
    let one = |f: &dyn Fn(f64) -> f64| -> Result<Value, ExprError> {
        let a = args
            .first()
            .ok_or_else(|| ExprError::Math(format!("{name} needs an argument")))?;
        Ok(Value {
            value: f(a.value),
            unit: a.unit,
        })
    };
    match name {
        "sin" => Ok(Value::number(angle_arg(args[0]).sin())),
        "cos" => Ok(Value::number(angle_arg(args[0]).cos())),
        "tan" => Ok(Value::number(angle_arg(args[0]).tan())),
        "asin" => Ok(Value::rad(args[0].value.asin())),
        "acos" => Ok(Value::rad(args[0].value.acos())),
        "atan" => Ok(Value::rad(args[0].value.atan())),
        "atan2" => {
            if args.len() != 2 {
                return Err(ExprError::Math("atan2 needs two arguments".into()));
            }
            Ok(Value::rad(args[0].value.atan2(args[1].value)))
        }
        "sqrt" => one(&|x| x.sqrt()),
        "abs" => one(&|x| x.abs()),
        "floor" => one(&|x| x.floor()),
        "ceil" => one(&|x| x.ceil()),
        "round" => one(&|x| x.round()),
        "min" | "max" => {
            if args.is_empty() {
                return Err(ExprError::Math(format!("{name} needs arguments")));
            }
            let unit = args[0].unit;
            let mut v = args[0].value;
            for a in &args[1..] {
                if a.unit != unit && a.unit != Unit::None && unit != Unit::None {
                    return Err(ExprError::Units(format!("{name} with mixed units")));
                }
                v = if name == "min" {
                    v.min(a.value)
                } else {
                    v.max(a.value)
                };
            }
            Ok(Value { value: v, unit })
        }
        "pow" => {
            if args.len() != 2 {
                return Err(ExprError::Math("pow needs two arguments".into()));
            }
            binary(Op::Pow, args[0], args[1])
        }
        "pi" => Ok(Value::number(std::f64::consts::PI)),
        _ => Err(ExprError::UnknownFunction(name.to_string())),
    }
}

/// Parses and evaluates an expression against a parameter lookup.
pub fn eval_expr(src: &str, env: &dyn Fn(&str) -> Option<Value>) -> Result<Value, ExprError> {
    Expr::parse(src)?.eval(env)
}

/// Convenience lookup from a map.
pub fn map_env(map: &HashMap<String, Value>) -> impl Fn(&str) -> Option<Value> + '_ {
    move |n| {
        map.get(n).copied().or_else(|| {
            if n == "pi" {
                Some(Value::number(std::f64::consts::PI))
            } else {
                None
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A syntax error names what was typed, never the parser's own words
    /// ("unexpected token None" for `10 mm +`).
    #[test]
    fn syntax_errors_read_as_typed() {
        let e = HashMap::new();
        let e = map_env(&e);
        for (text, says) in [
            ("10 mm +", "a value is missing at the end"),
            ("10 * * 2", "unexpected `*`"),
            ("(2 + )", "unexpected `)`"),
            ("max(, 2)", "unexpected `,`"),
        ] {
            let msg = eval_expr(text, &e).unwrap_err().to_string();
            assert!(msg.contains(says), "{text}: {msg}");
            assert!(
                !msg.contains("None") && !msg.contains("Op("),
                "{text}: {msg}"
            );
        }
    }

    fn env() -> HashMap<String, Value> {
        let mut m = HashMap::new();
        m.insert("width".to_string(), Value::mm(100.0));
        m.insert("n".to_string(), Value::number(4.0));
        m.insert("tilt".to_string(), Value::deg(30.0));
        m
    }

    #[test]
    fn arithmetic_and_units() {
        let m = env();
        let e = map_env(&m);
        let v = eval_expr("width / n + 2.5 mm * 2", &e).unwrap();
        assert!((v.value - 30.0).abs() < 1e-12 && v.unit == Unit::Length);
        let v = eval_expr("1 in + 1 cm", &e).unwrap();
        assert!((v.value - 35.4).abs() < 1e-12);
        let v = eval_expr("2 ^ 3 ^ 2", &e).unwrap();
        assert_eq!(v.value, 512.0);
        let v = eval_expr("-(3 + 4) * 2", &e).unwrap();
        assert_eq!(v.value, -14.0);
        let v = eval_expr("sin(tilt) * width", &e).unwrap();
        assert!((v.value - 50.0).abs() < 1e-9 && v.unit == Unit::Length);
        let v = eval_expr("sin(30)", &e).unwrap();
        assert!((v.value - 0.5).abs() < 1e-12);
        let v = eval_expr("max(width, 120 mm) - min(3, 5)", &e).unwrap();
        assert!((v.value - 117.0).abs() < 1e-12);
        let v = eval_expr("45 deg", &e).unwrap();
        assert!((v.value - std::f64::consts::FRAC_PI_4).abs() < 1e-12 && v.unit == Unit::Angle);
        assert_eq!(format!("{v}"), "45 deg");
        assert_eq!(format!("{}", Value::mm(12.5)), "12.5 mm");
    }

    #[test]
    fn errors() {
        let m = env();
        let e = map_env(&m);
        assert!(matches!(
            eval_expr("width + tilt", &e),
            Err(ExprError::Units(_))
        ));
        assert!(matches!(
            eval_expr("foo * 2", &e),
            Err(ExprError::UnknownIdent(_))
        ));
        assert!(matches!(
            eval_expr("2 +", &e),
            Err(ExprError::Syntax { .. })
        ));
        assert!(matches!(eval_expr("1 / 0", &e), Err(ExprError::Math(_))));
        assert!(matches!(
            eval_expr("nope(1)", &e),
            Err(ExprError::UnknownFunction(_))
        ));
        assert_eq!(
            Expr::parse("a * (b + c) - sqrt(d)").unwrap().references(),
            vec!["a", "b", "c", "d"]
        );
    }
}

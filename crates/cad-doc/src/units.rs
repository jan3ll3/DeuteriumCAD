//! Document display units and dimension-aware input conversion.
//! Geometry always uses millimetres and radians; input defaults never rescale it.

use crate::expr::{Expr, ExprError, Op, Unit, Value};
use serde::{Deserialize, Serialize};

/// A length unit supported by documents and typed expressions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LengthUnit {
    /// Nanometres.
    #[serde(rename = "nm")]
    Nanometer,
    /// Micrometres.
    #[serde(rename = "um")]
    Micrometer,
    /// Millimetres, the modelling base unit.
    #[default]
    #[serde(rename = "mm")]
    Millimeter,
    /// Centimetres.
    #[serde(rename = "cm")]
    Centimeter,
    /// Decimetres.
    #[serde(rename = "dm")]
    Decimeter,
    /// Metres.
    #[serde(rename = "m")]
    Meter,
    /// Kilometres.
    #[serde(rename = "km")]
    Kilometer,
    /// Thousandths of an inch.
    #[serde(rename = "thou")]
    Thou,
    /// Inches.
    #[serde(rename = "in")]
    Inch,
    /// Feet.
    #[serde(rename = "ft")]
    Foot,
    /// Yards.
    #[serde(rename = "yd")]
    Yard,
    /// International miles.
    #[serde(rename = "mi")]
    Mile,
    /// Nautical miles.
    #[serde(rename = "nmi")]
    NauticalMile,
}

impl LengthUnit {
    /// All length presets.
    pub const ALL: [Self; 13] = [
        Self::Nanometer,
        Self::Micrometer,
        Self::Millimeter,
        Self::Centimeter,
        Self::Decimeter,
        Self::Meter,
        Self::Kilometer,
        Self::Thou,
        Self::Inch,
        Self::Foot,
        Self::Yard,
        Self::Mile,
        Self::NauticalMile,
    ];
    /// ASCII suffix accepted by the expression parser.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Nanometer => "nm",
            Self::Micrometer => "um",
            Self::Millimeter => "mm",
            Self::Centimeter => "cm",
            Self::Decimeter => "dm",
            Self::Meter => "m",
            Self::Kilometer => "km",
            Self::Thou => "thou",
            Self::Inch => "in",
            Self::Foot => "ft",
            Self::Yard => "yd",
            Self::Mile => "mi",
            Self::NauticalMile => "nmi",
        }
    }
    /// Number of millimetres in one unit.
    pub fn millimeters(self) -> f64 {
        match self {
            Self::Nanometer => 1e-6,
            Self::Micrometer => 1e-3,
            Self::Millimeter => 1.0,
            Self::Centimeter => 10.0,
            Self::Decimeter => 100.0,
            Self::Meter => 1000.0,
            Self::Kilometer => 1e6,
            Self::Thou => 0.0254,
            Self::Inch => 25.4,
            Self::Foot => 304.8,
            Self::Yard => 914.4,
            Self::Mile => 1_609_344.0,
            Self::NauticalMile => 1_852_000.0,
        }
    }
    /// Accept a suffix or common US/UK full name, without case sensitivity.
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text.to_lowercase().as_str() {
            "nm" | "nanometer" | "nanometers" | "nanometre" | "nanometres" => Self::Nanometer,
            "um" | "µm" | "μm" | "micron" | "microns" | "micrometer" | "micrometers"
            | "micrometre" | "micrometres" => Self::Micrometer,
            "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => Self::Millimeter,
            "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => Self::Centimeter,
            "dm" | "decimeter" | "decimeters" | "decimetre" | "decimetres" => Self::Decimeter,
            "m" | "meter" | "meters" | "metre" | "metres" => Self::Meter,
            "km" | "kilometer" | "kilometers" | "kilometre" | "kilometres" => Self::Kilometer,
            "thou" | "mil" | "mils" => Self::Thou,
            "in" | "inch" | "inches" | "\"" | "″" => Self::Inch,
            "ft" | "foot" | "feet" | "'" | "′" => Self::Foot,
            "yd" | "yard" | "yards" => Self::Yard,
            "mi" | "mile" | "miles" => Self::Mile,
            "nmi" | "nautical_mile" | "nautical_miles" => Self::NauticalMile,
            _ => return None,
        })
    }
}

/// An angular input/display unit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AngleUnit {
    /// Degrees, the default UI convention.
    #[default]
    #[serde(rename = "deg")]
    Degree,
    /// Radians, the modelling base unit.
    #[serde(rename = "rad")]
    Radian,
    /// Gradians (400 per turn).
    #[serde(rename = "grad")]
    Gradian,
    /// Full revolutions.
    #[serde(rename = "turn")]
    Turn,
    /// Arcminutes (60 per degree).
    #[serde(rename = "arcmin")]
    Arcminute,
    /// Arcseconds (3600 per degree).
    #[serde(rename = "arcsec")]
    Arcsecond,
}

impl AngleUnit {
    /// All angular presets.
    pub const ALL: [Self; 6] = [
        Self::Degree,
        Self::Radian,
        Self::Gradian,
        Self::Turn,
        Self::Arcminute,
        Self::Arcsecond,
    ];
    /// Canonical suffix.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Degree => "deg",
            Self::Radian => "rad",
            Self::Gradian => "grad",
            Self::Turn => "turn",
            Self::Arcminute => "arcmin",
            Self::Arcsecond => "arcsec",
        }
    }
    /// Radians per unit.
    pub fn radians(self) -> f64 {
        match self {
            Self::Degree => std::f64::consts::PI / 180.0,
            Self::Radian => 1.0,
            Self::Gradian => std::f64::consts::PI / 200.0,
            Self::Turn => std::f64::consts::TAU,
            Self::Arcminute => std::f64::consts::PI / 10800.0,
            Self::Arcsecond => std::f64::consts::PI / 648000.0,
        }
    }
    /// Recognizes common suffixes and full names.
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text.to_lowercase().as_str() {
            "deg" | "degree" | "degrees" | "°" => Self::Degree,
            "rad" | "radian" | "radians" => Self::Radian,
            "grad" | "gon" | "gradian" | "gradians" => Self::Gradian,
            "turn" | "turns" | "rev" | "revolution" | "revolutions" => Self::Turn,
            "arcmin" | "arcminute" | "arcminutes" => Self::Arcminute,
            "arcsec" | "arcsecond" | "arcseconds" => Self::Arcsecond,
            _ => return None,
        })
    }
}

/// Settings saved inside each native document, including library versions.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DocumentSettings {
    /// Unit for bare length text and length display.
    pub length_unit: LengthUnit,
    /// Unit for bare angular text and angle display.
    pub angle_unit: AngleUnit,
    /// Decimal places in length display, not modelling accuracy.
    pub length_precision: u8,
    /// Decimal places in angular display.
    pub angle_precision: u8,
    /// Fixed sketch grid spacing in millimetres; None uses automatic spacing.
    pub grid_spacing_mm: Option<f64>,
    /// Fixed snap increment in millimetres; None uses the grid spacing.
    pub snap_increment_mm: Option<f64>,
}

impl Default for DocumentSettings {
    fn default() -> Self {
        Self {
            length_unit: LengthUnit::Millimeter,
            angle_unit: AngleUnit::Degree,
            length_precision: 3,
            angle_precision: 2,
            grid_spacing_mm: None,
            snap_increment_mm: None,
        }
    }
}

impl DocumentSettings {
    /// Check settings before storing them; malformed files can be reported too.
    pub fn validate(&self) -> Result<(), String> {
        if self.length_precision > 9 || self.angle_precision > 9 {
            return Err("Display precision must be between 0 and 9".into());
        }
        for (name, value) in [
            ("Grid spacing", self.grid_spacing_mm),
            ("Snap increment", self.snap_increment_mm),
        ] {
            if value.is_some_and(|v| !v.is_finite() || v <= 0.0 || v > 1e9) {
                return Err(format!(
                    "{name} must be a positive finite length below 1e9 mm"
                ));
            }
        }
        Ok(())
    }
    /// Convert a base-unit value to the document's display magnitude.
    pub fn display_value(self, value: Value) -> f64 {
        match value.unit {
            Unit::Length => value.value / self.length_unit.millimeters(),
            Unit::Angle => value.value / self.angle_unit.radians(),
            Unit::None => value.value,
        }
    }
    /// Unit suffix for a physical dimension.
    pub fn symbol(self, unit: Unit) -> &'static str {
        match unit {
            Unit::Length => self.length_unit.symbol(),
            Unit::Angle => self.angle_unit.symbol(),
            Unit::None => "",
        }
    }
    /// Format a base value at the selected display precision.
    pub fn format(self, value: Value) -> String {
        let number = self.format_number(value);
        let unit = self.symbol(value.unit);
        if unit.is_empty() {
            number
        } else {
            format!("{number} {unit}")
        }
    }
    /// Number without a suffix, for editors that show the suffix separately.
    pub fn format_number(self, value: Value) -> String {
        let precision = if value.unit == Unit::Angle {
            self.angle_precision
        } else {
            self.length_precision
        }
        .min(9);
        let mut text = format!("{:.*}", precision as usize, self.display_value(value));
        if text.contains('.') {
            text = text.trim_end_matches('0').trim_end_matches('.').to_string();
        }
        if text == "-0" { "0".into() } else { text }
    }
    /// Format a derived length (e.g. an area or volume) in document units.
    pub fn format_power(self, value: f64, power: i32) -> String {
        let scaled = value / self.length_unit.millimeters().powi(power);
        format!(
            "{:.*} {}{}",
            self.length_precision.min(9) as usize,
            scaled,
            self.length_unit.symbol(),
            if power == 2 { "²" } else { "³" }
        )
    }
    /// Freeze the meaning of typed input in canonical expression text. Bare
    /// addends use document units; multiplication factors stay dimensionless.
    /// The resulting expression can be stored and evaluated after units change.
    pub fn input_expression(
        self,
        text: &str,
        unit: Unit,
        env: &dyn Fn(&str) -> Option<Value>,
    ) -> Result<String, ExprError> {
        let lookup = |name: &str| {
            env(name).or_else(|| (name == "pi").then_some(Value::number(std::f64::consts::PI)))
        };
        let env: &dyn Fn(&str) -> Option<Value> = &lookup;
        let expression = input_ast(text)?;
        let normalized = normalize(expression, unit, self, env)?;
        if !normalized.eval(env)?.value.is_finite() {
            return Err(ExprError::Math("value must be finite".into()));
        }
        Ok(expression_text(&normalized))
    }
    /// Evaluate typed text to a finite millimetre/radian/dimensionless value.
    pub fn parse_input(
        self,
        text: &str,
        unit: Unit,
        env: &dyn Fn(&str) -> Option<Value>,
    ) -> Result<Value, ExprError> {
        let lookup = |name: &str| {
            env(name).or_else(|| (name == "pi").then_some(Value::number(std::f64::consts::PI)))
        };
        let env: &dyn Fn(&str) -> Option<Value> = &lookup;
        let normalized = normalize(input_ast(text)?, unit, self, env)?;
        let value = normalized.eval(env)?;
        if value.unit != unit {
            return Err(ExprError::Units(format!(
                "expected {}, got {}",
                unit_name(unit),
                unit_name(value.unit)
            )));
        }
        if !value.value.is_finite() {
            return Err(ExprError::Math("value must be finite".into()));
        }
        Ok(value)
    }
}

fn input_ast(text: &str) -> Result<Expr, ExprError> {
    if text
        .trim()
        .parse::<f64>()
        .is_ok_and(|value| !value.is_finite())
    {
        return Err(ExprError::Math("value must be finite".into()));
    }
    Expr::parse(text)
}

fn unit_name(unit: Unit) -> &'static str {
    match unit {
        Unit::Length => "a length",
        Unit::Angle => "an angle",
        Unit::None => "a plain number",
    }
}

fn normalize(
    expr: Expr,
    unit: Unit,
    settings: DocumentSettings,
    env: &dyn Fn(&str) -> Option<Value>,
) -> Result<Expr, ExprError> {
    let expr = match expr {
        Expr::Binary(op @ (Op::Add | Op::Sub), a, b) => Expr::Binary(
            op,
            Box::new(normalize(*a, unit, settings, env)?),
            Box::new(normalize(*b, unit, settings, env)?),
        ),
        Expr::Neg(a) => Expr::Neg(Box::new(normalize(*a, unit, settings, env)?)),
        Expr::Call(name, args) if matches!(name.as_str(), "sin" | "cos" | "tan") => Expr::Call(
            name,
            args.into_iter()
                .map(|arg| normalize(arg, Unit::Angle, settings, env))
                .collect::<Result<_, _>>()?,
        ),
        Expr::Call(name, args) if matches!(name.as_str(), "min" | "max" | "abs") => Expr::Call(
            name,
            args.into_iter()
                .map(|a| normalize(a, unit, settings, env))
                .collect::<Result<_, _>>()?,
        ),
        Expr::Binary(op @ (Op::Mul | Op::Div), a, b) => {
            let au = inferred_unit(&a, env)?;
            let bu = inferred_unit(&b, env)?;
            Expr::Binary(
                op,
                Box::new(normalize(*a, au, settings, env)?),
                Box::new(normalize(*b, bu, settings, env)?),
            )
        }
        other => other,
    };
    let value = expr.eval(env)?;
    if value.unit == unit {
        return Ok(expr);
    }
    if value.unit != Unit::None || unit == Unit::None {
        return Err(ExprError::Units(format!(
            "expected {}, got {}",
            unit_name(unit),
            unit_name(value.unit)
        )));
    }
    let scale = match unit {
        Unit::Length => Value::mm(settings.length_unit.millimeters()),
        Unit::Angle => Value::rad(settings.angle_unit.radians()),
        Unit::None => Value::number(1.0),
    };
    Ok(Expr::Binary(
        Op::Mul,
        Box::new(expr),
        Box::new(Expr::Literal(scale)),
    ))
}

fn inferred_unit(expr: &Expr, env: &dyn Fn(&str) -> Option<Value>) -> Result<Unit, ExprError> {
    match expr {
        Expr::Binary(Op::Add | Op::Sub, a, b) => {
            let a = inferred_unit(a, env)?;
            let b = inferred_unit(b, env)?;
            if a == Unit::None {
                Ok(b)
            } else if b == Unit::None || a == b {
                Ok(a)
            } else {
                Err(ExprError::Units("incompatible dimensions".into()))
            }
        }
        Expr::Binary(op, a, b) => {
            let a = Expr::Literal(Value {
                value: 1.0,
                unit: inferred_unit(a, env)?,
            });
            let b = Expr::Literal(Value {
                value: 1.0,
                unit: inferred_unit(b, env)?,
            });
            Expr::Binary(*op, Box::new(a), Box::new(b))
                .eval(env)
                .map(|v| v.unit)
        }
        Expr::Neg(expr) => inferred_unit(expr, env),
        Expr::Call(name, args) if matches!(name.as_str(), "min" | "max" | "abs") => {
            let mut unit = Unit::None;
            for arg in args {
                let arg = inferred_unit(arg, env)?;
                if unit == Unit::None {
                    unit = arg;
                } else if arg != Unit::None && arg != unit {
                    return Err(ExprError::Units("incompatible dimensions".into()));
                }
            }
            Ok(unit)
        }
        other => other.eval(env).map(|v| v.unit),
    }
}

/// Canonical expression text keeps binary precedence and the full f64 value.
fn expression_text(expr: &Expr) -> String {
    match expr {
        Expr::Literal(v) => match v.unit {
            Unit::None => v.value.to_string(),
            Unit::Length => format!("{} mm", v.value),
            Unit::Angle => format!("{} rad", v.value),
        },
        Expr::Ident(name) => name.clone(),
        Expr::Neg(e) => format!("(-{})", expression_text(e)),
        Expr::Binary(op, a, b) => format!(
            "({} {} {})",
            expression_text(a),
            match op {
                Op::Add => "+",
                Op::Sub => "-",
                Op::Mul => "*",
                Op::Div => "/",
                Op::Pow => "^",
            },
            expression_text(b)
        ),
        Expr::Call(name, args) => format!(
            "{name}({})",
            args.iter()
                .map(expression_text)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_preset_round_trips_typed_units() {
        for unit in LengthUnit::ALL {
            let v = DocumentSettings::default()
                .parse_input(&format!("2 {}", unit.symbol()), Unit::Length, &|_| None)
                .unwrap();
            assert!((v.value / unit.millimeters() - 2.0).abs() < 1e-9);
        }
        for unit in AngleUnit::ALL {
            let v = DocumentSettings::default()
                .parse_input(&format!("2 {}", unit.symbol()), Unit::Angle, &|_| None)
                .unwrap();
            assert!((v.value / unit.radians() - 2.0).abs() < 1e-9);
        }
    }
    #[test]
    fn input_defaults_preserve_scalar_factors_and_freeze_expressions() {
        let settings = DocumentSettings {
            length_unit: LengthUnit::Inch,
            angle_unit: AngleUnit::Radian,
            ..Default::default()
        };
        let env = |name: &str| match name {
            "Width" => Some(Value::mm(50.8)),
            "pi" => Some(Value::number(std::f64::consts::PI)),
            _ => None,
        };
        for (text, expected) in [
            ("2", 50.8),
            ("Width * 2", 101.6),
            ("Width + 1", 76.2),
            ("1 in + 2 mm", 27.4),
            ("min(Width, 1)", 25.4),
            ("2 * (Width + 1)", 152.4),
            ("sin(pi/2) * Width", 50.8),
        ] {
            let expression = settings.input_expression(text, Unit::Length, &env).unwrap();
            let value = crate::eval_expr(&expression, &env).unwrap();
            assert!(
                (value.value - expected).abs() < 1e-9,
                "{text}: {expression}"
            );
        }
        assert_eq!(
            settings.parse_input("1", Unit::Angle, &env).unwrap(),
            Value::rad(1.0)
        );
        assert!(settings.parse_input("1 in", Unit::Angle, &env).is_err());
        assert!(settings.parse_input("1 deg", Unit::None, &env).is_err());
    }
    #[test]
    fn display_precision_changes_no_stored_values() {
        let settings = DocumentSettings {
            length_unit: LengthUnit::Inch,
            length_precision: 4,
            ..Default::default()
        };
        assert_eq!(settings.format(Value::mm(25.4)), "1 in");
        assert_eq!(settings.format_power(25.4 * 25.4, 2), "1.0000 in²");
        assert!(
            DocumentSettings {
                length_precision: 10,
                ..settings
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn aliases_fractions_unicode_and_compound_lengths() {
        for (text, expected) in [
            ("1 INCH", 25.4),
            ("2 1/2in", 63.5),
            ("1/2\"", 12.7),
            ("5′ 3″", 1600.2),
            ("1 µm", 0.001),
            ("1 μm", 0.001),
            ("2 millimetres", 2.0),
        ] {
            let v = DocumentSettings::default()
                .parse_input(text, Unit::Length, &|_| None)
                .unwrap();
            assert!((v.value - expected).abs() < 1e-9, "{text}");
        }
        let v = DocumentSettings::default()
            .parse_input("90°", Unit::Angle, &|_| None)
            .unwrap();
        assert!((v.value - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        for bad in [
            "1/0in", "sin()", "1e999 mm", "sqrt(-1)", "1 potato", "1 ft 2",
        ] {
            assert!(
                DocumentSettings::default()
                    .parse_input(bad, Unit::Length, &|_| None)
                    .is_err(),
                "{bad}"
            );
        }
    }
}

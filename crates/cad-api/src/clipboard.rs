//! The clipboard of a session: sketch geometry that was cut or copied and
//! waits to be pasted (commands `edit.copy`, `edit.cut`, `edit.paste` and
//! `edit.clipboard`; the desktop application also puts it on the system
//! clipboard as the JSON below, so it can be pasted into another running
//! instance).
//!
//! A [`Clip`] holds a [`Fragment`] (the copied entities with their geometry
//! and construction flags, and the constraints and dimensions among them,
//! see `cad_sketch::modify`) and what belongs to the *document* rather than
//! the sketch: the expressions that drive its dimensions and where the
//! dimension texts were placed. The whole clip serialises with serde:
//!
//! ```json
//! {"format": "deuteriumcad.sketch-clip", "version": 1,
//!  "source": {"sketch": 3, "name": "Sketch1"}, "cut": false,
//!  "geometry": {"sketch": {..entities, constraints..}, "sources": [..], ...},
//!  "expressions": [[4, "width * 2"]], "labels": [[5, [1.0, 2.0]]]}
//! ```

use cad_math::Vec2;
use cad_sketch::modify::{Fragment, FragmentCounts};
use cad_sketch::{ConstraintId, Sketch, TextId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The `format` of a serialised clip.
pub const CLIP_FORMAT: &str = "deuteriumcad.sketch-clip";
/// The clip format written before the rename to DeuteriumCAD; still read.
pub const LEGACY_CLIP_FORMAT: &str = "cadtool.sketch-clip";

/// The newest `version` of the serialised form this build reads and writes.
pub const CLIP_VERSION: u32 = 1;

/// How many points of a clip [`Clip::lands_on`] compares.
pub const STACK_SAMPLE: usize = 64;

/// How many slots [`Clip::free_offset`] tries.
pub const MAX_STACK: u32 = 100;

/// Where a clip came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipSource {
    /// The sketch feature the geometry was taken from.
    pub sketch: u32,
    /// Its name when it was copied.
    #[serde(default)]
    pub name: String,
}

/// Sketch geometry on the clipboard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// Always [`CLIP_FORMAT`].
    pub format: String,
    /// Version of the serialised form.
    pub version: u32,
    /// The sketch it was taken from (`None` for a clip that came from
    /// somewhere else: another document, another instance, a file).
    #[serde(default)]
    pub source: Option<ClipSource>,
    /// Was it cut (the geometry is gone from its source) rather than copied?
    #[serde(default)]
    pub cut: bool,
    /// The geometry, with the constraints and dimensions among it.
    pub geometry: Fragment,
    /// Expressions that drive dimensions of the geometry, by the dimension's
    /// id in `geometry`.
    #[serde(default)]
    pub expressions: Vec<(ConstraintId, String)>,
    /// Where the texts of the dimensions were placed (an offset from the
    /// dimension's anchor), by the dimension's id in `geometry`.
    #[serde(default)]
    pub labels: Vec<(ConstraintId, Vec2)>,
    /// The expression behind the height of each text of the geometry (the
    /// definition of its height parameter, or its height in millimetres), by
    /// the text's id in `geometry`: a pasted text gets a parameter of its own
    /// with this expression.
    #[serde(default)]
    pub text_heights: Vec<(TextId, String)>,
}

impl Clip {
    /// A clip of `geometry`.
    pub fn new(
        geometry: Fragment,
        source: Option<ClipSource>,
        cut: bool,
        expressions: Vec<(ConstraintId, String)>,
        labels: Vec<(ConstraintId, Vec2)>,
    ) -> Clip {
        Clip {
            format: CLIP_FORMAT.into(),
            version: CLIP_VERSION,
            source,
            cut,
            geometry,
            expressions,
            labels,
            text_heights: Vec::new(),
        }
    }

    /// The sketch the geometry was taken from.
    pub fn source_sketch(&self) -> Option<u32> {
        self.source.as_ref().map(|s| s.sketch)
    }

    /// Forgets where the clip came from (for a clip that arrives from
    /// outside the session: another document, another instance).
    pub fn forget_origin(&mut self) {
        self.source = None;
        self.cut = false;
    }

    /// Would pasting the clip moved by `offset` put it exactly on top of
    /// geometry the sketch has already: every one of its points (the first
    /// [`STACK_SAMPLE`] are looked at) on a point of the sketch, within
    /// `tol`? That is what pasting a copy onto its source does.
    pub fn lands_on(&self, sketch: &Sketch, offset: Vec2, tol: f64) -> bool {
        let mut any = false;
        for (_, p) in self.geometry.sketch.points().take(STACK_SAMPLE) {
            any = true;
            let at = p + offset;
            if !sketch.points().any(|(_, q)| q.distance(at) <= tol) {
                return false;
            }
        }
        any
    }

    /// The first of `0`, `step`, `2 * step`, ... at which a paste does not
    /// land on top of geometry that is there (see [`Clip::lands_on`]): where
    /// repeated pastes go, each beside the last, and where a paste after an
    /// undo goes back to. The last one tried when every slot is taken.
    pub fn free_offset(&self, sketch: &Sketch, step: Vec2, tol: f64) -> Vec2 {
        let mut offset = Vec2::ZERO;
        for k in 0..=MAX_STACK {
            offset = step * f64::from(k);
            if !self.lands_on(sketch, offset, tol) {
                break;
            }
        }
        offset
    }

    /// What the clip holds.
    pub fn counts(&self) -> FragmentCounts {
        self.geometry.counts()
    }

    /// The clip as compact JSON.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// A clip from JSON text (what [`Clip::to_json`] wrote).
    pub fn from_json(text: &str) -> Result<Clip, String> {
        let value: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
        Self::from_value(&value)
    }

    /// A clip from a JSON value. The `format` and `version` are checked and
    /// the geometry must not be empty.
    pub fn from_value(value: &Value) -> Result<Clip, String> {
        match value.get("format").and_then(Value::as_str) {
            Some(CLIP_FORMAT | LEGACY_CLIP_FORMAT) => {}
            _ => return Err(format!("not a clip: its 'format' must be '{CLIP_FORMAT}'")),
        }
        let clip: Clip = serde_json::from_value(value.clone())
            .map_err(|e| format!("not a readable clip: {e}"))?;
        if clip.version == 0 || clip.version > CLIP_VERSION {
            return Err(format!(
                "clip version {} is not supported (this build reads up to {CLIP_VERSION})",
                clip.version
            ));
        }
        if clip.geometry.is_empty() {
            return Err("the clip holds no geometry".into());
        }
        Ok(clip)
    }

    /// The contents in words: "4 lines, 1 circle; 6 constraints (2
    /// dimensions)".
    pub fn describe(&self) -> String {
        describe_counts(&self.counts())
    }

    /// The clip as a command result (`edit.clipboard`).
    pub fn summary(&self) -> Value {
        let n = self.counts();
        let g = &self.geometry;
        let r = |v: Vec2| json!([round6(v.x), round6(v.y)]);
        let bounds = g.bounds().map(|(lo, hi)| {
            json!({
                "min": r(lo),
                "max": r(hi),
                "size": r(hi - lo),
                "center": r((lo + hi) * 0.5),
            })
        });
        json!({
            "empty": false,
            "format": self.format,
            "version": self.version,
            "source": self.source.as_ref().map(|s| json!({"sketch": s.sketch, "name": s.name})),
            "cut": self.cut,
            "entities": n.entities(),
            "points": n.points,
            "lines": n.lines,
            "circles": n.circles,
            "arcs": n.arcs,
            "ellipses": n.ellipses,
            "splines": n.splines,
            "construction": n.construction,
            "texts": n.texts,
            "constraints": n.constraints,
            "dimensions": n.dimensions,
            "expressions": self.expressions.len(),
            "bounds": bounds,
            "text": describe_counts(&n),
        })
    }
}

/// "4 lines, 1 circle; 6 constraints (2 dimensions)".
fn describe_counts(n: &FragmentCounts) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (count, one, many) in [
        (n.points, "point", "points"),
        (n.lines, "line", "lines"),
        (n.circles, "circle", "circles"),
        (n.arcs, "arc", "arcs"),
        (n.ellipses, "ellipse", "ellipses"),
        (n.splines, "spline", "splines"),
    ] {
        if count > 0 {
            parts.push(plural(count, one, many));
        }
    }
    if n.texts > 0 {
        parts.push(plural(n.texts, "text", "texts"));
    }
    let mut text = parts.join(", ");
    if n.constraints > 0 {
        text.push_str(&format!(
            "; {}",
            plural(n.constraints, "constraint", "constraints")
        ));
        if n.dimensions > 0 {
            text.push_str(&format!(
                " ({})",
                plural(n.dimensions, "dimension", "dimensions")
            ));
        }
    }
    text
}

/// The result of `edit.clipboard` for a clipboard that may be empty.
pub fn summary(clip: Option<&Clip>) -> Value {
    match clip {
        Some(c) => c.summary(),
        None => json!({"empty": true, "entities": 0, "text": "the clipboard is empty"}),
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn round6(x: f64) -> f64 {
    (x * 1e6).round() / 1e6
}

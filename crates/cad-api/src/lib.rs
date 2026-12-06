//! The command layer.
//!
//! Every modelling operation is a named command with JSON parameters and a
//! JSON result, executed against a [`Session`] (document + selection +
//! sketch state). The desktop application runs commands from its command
//! palette and dialogs, the MCP server exposes the same commands as tools,
//! and a running application can accept commands from the MCP server over
//! a local socket (see [`remote`]). Keeping one registry means an agent and
//! a user always have the same capabilities.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod clipboard;
pub mod commands;
#[cfg(not(target_arch = "wasm32"))]
pub mod fonts;
pub mod library;
#[cfg(not(target_arch = "wasm32"))]
pub mod remote;
pub mod render;

pub use clipboard::Clip;
pub use commands::export::Refinement;
pub use commands::generative::feature as generative_feature;
pub use commands::handles::{FeatureHandle, HandleKind, feature_handles};
pub use commands::{
    CommandMatch, CommandSpec, Context, Param, commands, execute, find_command, fuzzy_match,
    makes_bodies, matching_commands, result_bodies,
};

use cad_brep::TopoName;
use cad_doc::{BodyId, Document, FeatureId, FeatureKind};
use cad_geom::TessTol;
use cad_sketch::EntityId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;

/// Errors from command execution.
#[derive(Debug, Clone, thiserror::Error, Serialize, Deserialize)]
pub enum ApiError {
    /// No command with that name.
    #[error("unknown command '{0}'")]
    UnknownCommand(String),
    /// A parameter is missing or malformed.
    #[error("invalid parameter: {0}")]
    InvalidParam(String),
    /// The command cannot run in the current state.
    #[error("{0}")]
    State(String),
    /// The command only exists in the desktop application.
    #[error("command '{0}' is only available in the desktop application")]
    UiOnly(String),
    /// A document or kernel error.
    #[error("{0}")]
    Failed(String),
}

/// Result alias.
pub type ApiResult<T> = Result<T, ApiError>;

impl From<cad_doc::DocError> for ApiError {
    fn from(e: cad_doc::DocError) -> Self {
        ApiError::Failed(e.to_string())
    }
}

impl From<cad_io::IoError> for ApiError {
    fn from(e: cad_io::IoError) -> Self {
        ApiError::Failed(e.to_string())
    }
}

/// A reference to a face of a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FaceRef {
    /// Body.
    pub body: BodyId,
    /// Persistent face name.
    pub name: TopoName,
}

/// A reference to an edge of a body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EdgeRef {
    /// Body.
    pub body: BodyId,
    /// Persistent edge name.
    pub name: TopoName,
}

/// What is selected.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    /// Selected bodies.
    pub bodies: Vec<BodyId>,
    /// Selected timeline features.
    pub features: Vec<FeatureId>,
    /// Selected faces.
    pub faces: Vec<FaceRef>,
    /// Selected edges.
    pub edges: Vec<EdgeRef>,
    /// Selected sketch entities (in the active sketch).
    pub sketch_entities: Vec<EntityId>,
    /// Selected sketch constraints.
    pub sketch_constraints: Vec<cad_sketch::ConstraintId>,
    /// Texts selected as a unit (picking a text by its glyphs). A text counts
    /// as selected only while its frame lines (or its path) are among the
    /// selected sketch entities too: [`Session::selected_texts`].
    pub sketch_texts: Vec<cad_sketch::TextId>,
    /// Closed profiles selected in the active sketch (a click inside one),
    /// each by a point inside it, as an extrude's profile selector names it.
    pub sketch_profiles: Vec<cad_math::Vec2>,
}

impl Selection {
    /// Clears everything.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Is nothing selected?
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
            && self.features.is_empty()
            && self.faces.is_empty()
            && self.edges.is_empty()
            && self.sketch_entities.is_empty()
            && self.sketch_constraints.is_empty()
            && self.sketch_texts.is_empty()
            && self.sketch_profiles.is_empty()
    }

    /// The selected bodies, then the bodies the selected faces and edges
    /// belong to, each once. A click on a face selects the face, not its
    /// body, so tools that take bodies as targets read
    /// [`Selection::bodies`]; this is for what acts on whatever body the
    /// selection is about: Hide / Show (`V`), the properties panel, a
    /// hole's body, an analysis, an appearance.
    pub fn bodies_or_owners(&self) -> Vec<BodyId> {
        let mut out: Vec<BodyId> = Vec::new();
        let owners = self
            .bodies
            .iter()
            .copied()
            .chain(self.faces.iter().map(|f| f.body))
            .chain(self.edges.iter().map(|e| e.body));
        for b in owners {
            if !out.contains(&b) {
                out.push(b);
            }
        }
        out
    }

    /// What is selected in words, for the status bar: "1 face, 2 edges";
    /// empty when nothing is.
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        let mut add = |n: usize, one: &str, many: &str| {
            if n > 0 {
                parts.push(format!("{n} {}", if n == 1 { one } else { many }));
            }
        };
        add(self.bodies.len(), "body", "bodies");
        add(self.faces.len(), "face", "faces");
        add(self.edges.len(), "edge", "edges");
        add(self.features.len(), "feature", "features");
        add(
            self.sketch_entities.len(),
            "sketch entity",
            "sketch entities",
        );
        add(self.sketch_constraints.len(), "constraint", "constraints");
        add(self.sketch_profiles.len(), "profile", "profiles");
        parts.join(", ")
    }
}

/// Settings that change how commands behave. They belong to the session, not
/// to the document: the desktop application keeps
/// them between runs, `preferences.set` changes them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preferences {
    /// Hide a sketch when the first extrude or revolve is built on it
    /// ("Auto hide sketch on feature creation", on by default).
    pub auto_hide_sketch: bool,
    /// Marking menu gestures (off by default): a quick right-button flick
    /// towards a wedge runs it instead of orbiting.
    pub marking_gestures: bool,
    /// What the eight wedges of the marking menu's first ring run, clockwise
    /// from the top: a [`MARKING_BUILTINS`] id or a command name.
    pub marking_slots: Vec<String>,
}

/// The built-in slot ids of the marking menu's first ring, clockwise from the
/// top: the defaults (Repeat last command, PressPull, Redo, Hole, the
/// Sketch ring, Move/Copy, Undo, Delete). A slot is one of these or the name
/// of any registered command.
pub const MARKING_BUILTINS: [&str; 8] = [
    "repeat",
    "press_pull",
    "redo",
    "hole",
    "sketch",
    "move",
    "undo",
    "delete",
];

impl Default for Preferences {
    fn default() -> Self {
        Self {
            auto_hide_sketch: true,
            marking_gestures: false,
            marking_slots: MARKING_BUILTINS.iter().map(|s| s.to_string()).collect(),
        }
    }
}

/// A modelling session: the document being edited plus interaction state.
#[derive(Debug)]
pub struct Session {
    /// Desktop previews keep temporary solid features until their dialog commits.
    /// Headless and MCP commands capture direct edits immediately by default.
    pub defer_direct_capture: bool,
    /// The document.
    pub document: Document,
    /// File the document was loaded from or saved to.
    pub path: Option<PathBuf>,
    /// Selection.
    pub selection: Selection,
    /// What was cut or copied last (sketch geometry), waiting to be pasted.
    pub clipboard: Option<Clip>,
    /// Sketch being edited (sketch mode), if any.
    pub active_sketch: Option<FeatureId>,
    /// Display tessellation tolerance.
    pub tess: TessTol,
    /// Recent messages (newest last).
    pub log: Vec<String>,
    /// Monotonic counter bumped whenever the document changes.
    pub revision: u64,
    /// Settings that change how commands behave.
    pub prefs: Preferences,
    /// The design library: hubs and where the open document lives in them.
    pub library: library::Library,
    /// The last simulation result, shown on its body (not saved).
    pub simulation: Option<SimView>,
}

/// A simulation result shown as a colour map on a body.
#[derive(Clone, Debug)]
pub struct SimView {
    /// The body.
    pub body: BodyId,
    /// What is shown ("Von Mises stress").
    pub title: String,
    /// Its unit ("MPa").
    pub unit: &'static str,
    /// The voxel grid of the study.
    pub grid: cad_sim::Grid,
    /// A value per grid element.
    pub values: Vec<f64>,
    /// Smallest value in the solid.
    pub min: f64,
    /// Largest value in the solid.
    pub max: f64,
    /// The command's answer (numbers for the legend and agents).
    pub summary: serde_json::Value,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    /// Empty session with a fresh document.
    pub fn new() -> Self {
        Self {
            defer_direct_capture: false,
            document: Document::new("Untitled"),
            path: None,
            selection: Selection::default(),
            clipboard: None,
            active_sketch: None,
            tess: TessTol::default(),
            log: Vec::new(),
            revision: 0,
            prefs: Preferences::default(),
            library: library::Library::default(),
            simulation: None,
        }
    }

    /// Session around an existing document.
    pub fn with_document(document: Document) -> Self {
        let mut s = Self::new();
        s.document = document;
        s
    }

    /// Appends a message to the log (kept to the last 500 entries).
    pub fn log(&mut self, msg: impl Into<String>) {
        self.log.push(msg.into());
        if self.log.len() > 500 {
            self.log.remove(0);
        }
    }

    /// [`Session::preview_sketch`] for a sketch the caller just solved
    /// (see [`cad_doc::Document::preview_solved_sketch`]).
    pub fn preview_solved_sketch(&mut self, id: FeatureId, solve: cad_sketch::SolveResult) {
        self.revision += 1;
        if !self.document.preview_solved_sketch(id, solve) {
            self.preview_sketch(id);
        }
    }

    /// Shows a sketch being edited interactively (a drag) without
    /// regenerating anything after it (see
    /// [`cad_doc::Document::preview_sketch`]); [`Session::regenerate`]
    /// brings the model up to date when the edit ends.
    pub fn preview_sketch(&mut self, id: FeatureId) {
        self.revision += 1;
        if !self.document.preview_sketch(id) {
            self.regenerate();
        }
    }

    /// Marks the document changed and regenerates it, returning a JSON
    /// summary of the regeneration.
    pub fn regenerate(&mut self) -> Value {
        self.revision += 1;
        let report = self.document.regenerate();
        for (id, msg) in &report.failed {
            let name = self
                .document
                .feature(*id)
                .map(|f| f.name.clone())
                .unwrap_or_default();
            self.log(format!("{name}: {msg}"));
        }
        self.prune_selection();
        json!({
            "evaluated": report.evaluated.len(),
            "reused": report.reused.len(),
            "failed": report.failed.iter().map(|(id, m)| json!({"feature": id.0, "message": m})).collect::<Vec<_>>(),
            "parameter_errors": report.parameter_errors.iter().map(|(n, m)| json!({"parameter": n, "message": m})).collect::<Vec<_>>(),
            "bodies": self.document.bodies().len(),
            "elapsed_ms": (report.elapsed_ms * 100.0).round() / 100.0,
        })
    }

    /// Drops selected items that no longer exist.
    pub fn prune_selection(&mut self) {
        let doc = &self.document;
        self.selection.bodies.retain(|b| doc.body(*b).is_some());
        self.selection
            .features
            .retain(|f| doc.feature(*f).is_some());
        self.selection.faces.retain(|f| {
            doc.body(f.body)
                .is_some_and(|b| b.face_by_name(f.name).is_some())
        });
        self.selection.edges.retain(|e| {
            doc.body(e.body)
                .is_some_and(|b| b.edge_by_name(e.name).is_some())
        });
        if let Some(s) = self.active_sketch {
            match doc.feature(s) {
                Some(f) if matches!(f.kind, FeatureKind::Sketch(_)) => {
                    if let Ok(sk) = doc.sketch(s) {
                        self.selection
                            .sketch_entities
                            .retain(|e| sk.sketch.entities.contains_key(e));
                        self.selection
                            .sketch_constraints
                            .retain(|c| sk.sketch.constraints.contains_key(c));
                        self.selection
                            .sketch_texts
                            .retain(|t| sk.sketch.texts.contains_key(t));
                    }
                    // A selected profile stays while a profile holds its
                    // point.
                    let profiles = doc.solved_sketch(s).map(|x| x.profiles.clone());
                    self.selection.sketch_profiles.retain(|p| {
                        profiles
                            .as_ref()
                            .is_some_and(|ps| ps.iter().any(|pr| pr.contains(*p)))
                    });
                }
                _ => {
                    self.active_sketch = None;
                    self.selection.sketch_entities.clear();
                    self.selection.sketch_constraints.clear();
                    self.selection.sketch_texts.clear();
                    self.selection.sketch_profiles.clear();
                }
            }
        } else {
            // Profiles are picked in the active sketch only.
            self.selection.sketch_profiles.clear();
        }
    }

    /// The texts of the active sketch that are selected as a unit: the ones
    /// in the selection whose frame lines (or path) are all selected too
    /// (a selection that changed since the text was picked no longer holds
    /// it).
    pub fn selected_texts(&self) -> Vec<cad_sketch::TextId> {
        let Some(sk) = self
            .active_sketch
            .and_then(|id| self.document.sketch(id).ok())
        else {
            return Vec::new();
        };
        self.selection
            .sketch_texts
            .iter()
            .copied()
            .filter(|tid| {
                sk.sketch.texts.get(tid).is_some_and(|t| {
                    let refs = match &t.placement {
                        cad_sketch::TextPlacement::Frame { lines, .. } => lines.to_vec(),
                        cad_sketch::TextPlacement::Path { curve, .. } => vec![*curve],
                    };
                    refs.iter()
                        .all(|r| self.selection.sketch_entities.contains(r))
                })
            })
            .collect()
    }

    /// The sketch a sketch command should act on: an explicit id, else the
    /// active sketch, else the single selected sketch feature.
    pub fn sketch_target(&self, explicit: Option<FeatureId>) -> ApiResult<FeatureId> {
        if let Some(id) = explicit {
            return Ok(id);
        }
        if let Some(id) = self.active_sketch {
            return Ok(id);
        }
        let sketches: Vec<FeatureId> = self
            .selection
            .features
            .iter()
            .copied()
            .filter(|f| {
                self.document
                    .feature(*f)
                    .is_some_and(|f| matches!(f.kind, FeatureKind::Sketch(_)))
            })
            .collect();
        match sketches.as_slice() {
            [one] => Ok(*one),
            _ => Err(ApiError::State(
                "no sketch selected: select one in the browser or timeline, or edit one (or pass 'sketch')".into(),
            )),
        }
    }

    /// Display name of a body.
    pub fn body_name(&self, id: BodyId) -> String {
        self.document.body_name(id)
    }

    /// Current contexts (for context-dependent command filtering).
    pub fn contexts(&self) -> Vec<Context> {
        let mut c = vec![Context::Always];
        if self.active_sketch.is_some() {
            c.push(Context::Sketch);
        } else {
            c.push(Context::Model);
        }
        if !self.selection.bodies.is_empty() {
            c.push(Context::BodySelected);
        }
        if !self.selection.faces.is_empty() {
            c.push(Context::FaceSelected);
        }
        if !self.selection.edges.is_empty() {
            c.push(Context::EdgeSelected);
        }
        if !self.selection.features.is_empty() {
            c.push(Context::FeatureSelected);
        }
        if !self.selection.sketch_entities.is_empty() || !self.selection.sketch_texts.is_empty() {
            c.push(Context::SketchEntitySelected);
        }
        if self.document.can_undo() {
            c.push(Context::CanUndo);
        }
        if self.document.can_redo() {
            c.push(Context::CanRedo);
        }
        if !self.document.bodies().is_empty() {
            c.push(Context::HasBodies);
        }
        if self.document.bodies().values().any(|b| b.is_mesh()) {
            c.push(Context::HasMeshBodies);
        }
        if self.active_sketch.is_none()
            && self
                .document
                .features()
                .iter()
                .any(|f| matches!(f.kind, FeatureKind::Form(_)))
        {
            c.push(Context::Form);
        }
        c
    }
}

/// Formats a body id as `"feature:index"`.
pub fn body_id_to_string(id: BodyId) -> String {
    format!("{}:{}", id.feature.0, id.index)
}

/// Parses a body id from `"feature:index"`, `"feature"` (index 0) or a
/// JSON object `{feature, index}`.
pub fn parse_body_id(v: &Value) -> ApiResult<BodyId> {
    match v {
        Value::String(s) => {
            let mut it = s.split(':');
            let f: u32 = it
                .next()
                .and_then(|t| t.trim().parse().ok())
                .ok_or_else(|| ApiError::InvalidParam(format!("bad body id '{s}'")))?;
            let i: u32 = match it.next() {
                Some(t) => t
                    .trim()
                    .parse()
                    .map_err(|_| ApiError::InvalidParam(format!("bad body id '{s}'")))?,
                None => 0,
            };
            Ok(BodyId::new(FeatureId(f), i))
        }
        Value::Number(n) => Ok(BodyId::new(FeatureId(n.as_u64().unwrap_or(0) as u32), 0)),
        Value::Object(o) => {
            let f = o
                .get("feature")
                .and_then(Value::as_u64)
                .ok_or_else(|| ApiError::InvalidParam("body id needs 'feature'".into()))?;
            let i = o.get("index").and_then(Value::as_u64).unwrap_or(0);
            Ok(BodyId::new(FeatureId(f as u32), i as u32))
        }
        _ => Err(ApiError::InvalidParam(
            "body id must be a string 'feature:index'".into(),
        )),
    }
}

/// Formats a topological name as `"feature:tag"`.
pub fn name_to_string(n: TopoName) -> String {
    format!("{}:{}", n.feature, n.tag)
}

/// Parses a topological name from `"feature:tag"`.
pub fn parse_name(v: &Value) -> ApiResult<TopoName> {
    let s = v
        .as_str()
        .ok_or_else(|| ApiError::InvalidParam("name must be a string 'feature:tag'".into()))?;
    let (f, t) = s
        .split_once(':')
        .ok_or_else(|| ApiError::InvalidParam(format!("bad name '{s}'")))?;
    let f: u32 = f
        .trim()
        .parse()
        .map_err(|_| ApiError::InvalidParam(format!("bad name '{s}'")))?;
    let t: u64 = t
        .trim()
        .parse()
        .map_err(|_| ApiError::InvalidParam(format!("bad name '{s}'")))?;
    Ok(TopoName::new(f, t))
}

#[cfg(test)]
mod tests;

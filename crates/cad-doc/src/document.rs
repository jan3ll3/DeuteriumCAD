//! The document: definition (parameters + timeline), edit API with undo,
//! and the regenerated model state.

use crate::blob::Blob;
use crate::expr::{ExprError, Value};
use crate::feature::{
    BlendFeature, BodyId, BodyRef, BooleanFeature, Direction, ExtrudeFeature, Feature, FeatureId,
    FeatureKind, ImportFeature, ImportedMesh, Operation, PlaneFeature, PlaneRef, PrimitiveFeature,
    ProfileSelector, RevolveFeature, SketchFeature, SurfaceFeature, TransformFeature,
};
use crate::params::Parameters;
use crate::regen::{FeatureResult, FeatureStatus, RegenReport, RegenState, SolvedSketch};
use cad_brep::Body;
use cad_math::{Tolerance, Vec2};
use cad_sketch::{ConstraintId, Sketch};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

mod modeling;
pub use modeling::ModelingMode;

/// Errors from document edits.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DocError {
    /// No such feature.
    #[error("unknown feature {} (feature.list lists the timeline)", .0.0)]
    UnknownFeature(FeatureId),
    /// The feature is not of the expected kind.
    #[error("feature {} is not a {}", .0.0, .1)]
    WrongKind(FeatureId, &'static str),
    /// No such parameter.
    #[error("unknown parameter '{0}'")]
    UnknownParameter(String),
    /// Parameter name already used or invalid.
    #[error("invalid parameter name '{0}'")]
    BadParameterName(String),
    /// The name already belongs to a user parameter or a sketch dimension.
    #[error("the name '{0}' is already used by a parameter or dimension")]
    NameInUse(String),
    /// The parameter is referenced and cannot be deleted.
    #[error("parameter '{0}' is used by {1}; change those expressions first")]
    ParameterInUse(String, String),
    /// No such dimension (or the constraint is not a dimension).
    #[error("{0}")]
    BadDimension(String),
    /// Expression error.
    #[error(transparent)]
    Expr(#[from] ExprError),
    /// Invalid timeline position.
    #[error("invalid timeline position {0}")]
    BadPosition(usize),
    /// Serialization failure.
    #[error("serialization: {0}")]
    Serialization(String),
    /// Anything else that cannot be done (the message says why).
    #[error("{0}")]
    Invalid(String),
}

/// Result alias.
pub type DocResult<T> = Result<T, DocError>;

/// Most regeneration rounds one [`Document::regenerate`] runs to let the
/// references to driven dimensions settle.
const REGEN_ROUNDS: usize = 4;

/// Largest dimension label offset accepted, in millimetres (1000 km).
pub const MAX_LABEL_OFFSET: f64 = 1e9;

/// The serializable definition of a document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocumentDef {
    /// Design history capture mode (older documents are parametric).
    #[serde(default)]
    pub modeling_mode: ModelingMode,
    /// Display name.
    pub name: String,
    /// Input/display units, precision and grid defaults of this document.
    #[serde(default)]
    pub settings: crate::DocumentSettings,
    /// User parameters.
    #[serde(default)]
    pub parameters: Parameters,
    /// Timeline.
    #[serde(default)]
    pub features: Vec<Feature>,
    /// Next feature id.
    #[serde(default)]
    pub next_feature: u32,
    /// Rollback marker: number of timeline entries that are active
    /// (`None` = all).
    #[serde(default)]
    pub rollback: Option<usize>,
    /// Modelling tolerance.
    #[serde(default)]
    pub tol: Tolerance,
    /// User-assigned body names.
    #[serde(default)]
    pub body_names: HashMap<BodyId, String>,
    /// The number the last automatically named body got (`Body<n>`).
    #[serde(default)]
    pub last_body_number: u32,
    /// The highest number each feature name base got (`Extrude` → 3), so
    /// a deleted feature's name is not given again.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub name_counters: BTreeMap<String, u32>,
    /// Hidden bodies.
    #[serde(default)]
    pub hidden_bodies: Vec<BodyId>,
    /// Hidden features: the sketches and construction planes whose light
    /// bulb is off (see [`Feature::has_visibility`]), sorted by id. Like
    /// the hidden bodies this is display state; the model is the same
    /// with them shown.
    #[serde(default)]
    pub hidden_features: Vec<FeatureId>,
    /// Number of default dimension names (`d1`, `d2`, …) handed out so far:
    /// the next one is `d<counter + 1>`. It never goes back, so the name of
    /// a deleted dimension is not reused.
    #[serde(default)]
    pub dimension_counter: u32,
    /// Imported data the features refer to by name (meshes, STEP bodies).
    /// A design file stores each as its own binary entry; plain RON text
    /// holds them inline.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub blobs: crate::blob::Blobs,
    /// The Analysis folder (display aids, not timeline features).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub analyses: Vec<crate::analysis::Analysis>,
    /// Next analysis id.
    #[serde(default)]
    pub next_analysis: u32,
    /// Physical materials assigned to bodies, by material key (unassigned
    /// bodies are [`crate::material::DEFAULT_MATERIAL`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub body_materials: BTreeMap<BodyId, String>,
    /// Appearances overriding the material's own, by appearance key.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub body_appearances: BTreeMap<BodyId, String>,
    /// Materials defined in this design (found before the library's).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub materials: Vec<crate::material::Material>,
    /// Components (ASSEMBLE).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<crate::feature::Component>,
    /// Next component id.
    #[serde(default)]
    pub next_component: u32,
    /// The active component: new features' bodies go into it.
    #[serde(default)]
    pub active_component: Option<u32>,
    /// Contact: components that stop each other when joints are driven
    /// (Enable Contact Sets); `None`: off.
    #[serde(default)]
    pub contact: Option<crate::feature::Contact>,
    /// Freeze bar: the first `frozen` timeline entries keep their last
    /// results and are not regenerated (nor edited) until thawed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frozen: Option<usize>,
    /// Configurations (parameter values and suppressed features).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub configurations: Vec<crate::feature::Configuration>,
    /// The configuration last activated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_configuration: Option<String>,
    /// Sensors.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sensors: Vec<crate::feature::Sensor>,
}

impl Default for DocumentDef {
    fn default() -> Self {
        Self {
            modeling_mode: ModelingMode::Parametric,
            name: "Untitled".into(),
            settings: Default::default(),
            parameters: Parameters::new(),
            features: Vec::new(),
            next_feature: 1,
            rollback: None,
            tol: Tolerance::default(),
            body_names: HashMap::new(),
            last_body_number: 0,
            name_counters: BTreeMap::new(),
            hidden_bodies: Vec::new(),
            hidden_features: Vec::new(),
            dimension_counter: 0,
            blobs: BTreeMap::new(),
            analyses: Vec::new(),
            next_analysis: 1,
            body_materials: BTreeMap::new(),
            body_appearances: BTreeMap::new(),
            materials: Vec::new(),
            components: Vec::new(),
            next_component: 1,
            active_component: None,
            contact: None,
            frozen: None,
            configurations: Vec::new(),
            active_configuration: None,
            sensors: Vec::new(),
        }
    }
}

impl DocumentDef {
    /// The blobs the features refer to.
    pub fn referenced_blobs(&self) -> std::collections::BTreeSet<crate::BlobId> {
        self.features
            .iter()
            .filter_map(|f| match &f.kind {
                FeatureKind::Import(im) => Some(im.blobs().collect::<Vec<_>>()),
                FeatureKind::Image(im) => Some(vec![im.image]),
                _ => None,
            })
            .flatten()
            .collect()
    }

    /// Drops the blobs no feature refers to any more (left by undone or
    /// deleted imports).
    pub fn drop_unused_blobs(&mut self) {
        let used = self.referenced_blobs();
        self.blobs.retain(|id, _| used.contains(id));
    }

    /// A blob by name.
    pub fn blob(&self, id: crate::BlobId) -> Option<&Blob> {
        self.blobs.get(&id)
    }

    /// Feature by id.
    pub fn feature(&self, id: FeatureId) -> Option<&Feature> {
        self.features.iter().find(|f| f.id == id)
    }

    /// Timeline index of a feature.
    pub fn index_of(&self, id: FeatureId) -> Option<usize> {
        self.features.iter().position(|f| f.id == id)
    }

    /// Number of active timeline entries.
    pub fn active_count(&self) -> usize {
        self.rollback
            .unwrap_or(self.features.len())
            .min(self.features.len())
    }

    /// Display name of a body.
    pub fn body_name(&self, id: BodyId) -> String {
        if let Some(n) = self.body_names.get(&id) {
            return n.clone();
        }
        let base = self
            .feature(id.feature)
            .map(|f| f.name.clone())
            .unwrap_or_else(|| "Body".into());
        if id.index == 0 {
            base
        } else {
            format!("{base} ({})", id.index + 1)
        }
    }

    /// The name of the next piece Split Body cuts off body `source`: its
    /// name with `-split1`, `-split2`, … (the first no body has yet).
    pub fn split_name(&self, source: BodyId) -> String {
        let base = self.body_name(source);
        (1..)
            .map(|k| format!("{base}-split{k}"))
            .find(|n| !self.body_names.values().any(|v| v == n))
            .unwrap_or(base)
    }

    /// The body a Split Body feature cuts: it keeps its id, and the pieces
    /// cut off are the feature's new bodies.
    pub fn split_source(&self, id: FeatureId) -> Option<BodyId> {
        match &self.feature(id)?.kind {
            FeatureKind::Transform(TransformFeature::Split { body, .. }) => Some(body.0),
            _ => None,
        }
    }
}

/// The rigid motion taking body `a` to `b` (the same body later in the
/// timeline): the motion of the frame of its first analytic face, checked
/// on its vertices. `None` when it did not move rigidly.
fn rigid_motion(a: &Body, b: &Body) -> Option<cad_math::Transform> {
    use cad_geom::Surface;
    let frame_of = |s: &Surface| -> Option<cad_math::Frame> {
        Some(match s {
            Surface::Plane(p) => p.frame,
            Surface::Cylinder(c) => c.frame,
            Surface::Cone(c) => c.frame,
            Surface::Sphere(c) => c.frame,
            Surface::Torus(c) => c.frame,
            _ => return None,
        })
    };
    let t = a.faces.iter().find_map(|(_, f)| {
        let fa = frame_of(&f.surface)?;
        let fb = frame_of(&b.faces[b.face_by_name(f.name)?].surface)?;
        Some(cad_math::Transform::frame_to_frame(&fa, &fb))
    })?;
    let size = a.bbox().diagonal().max(1.0);
    for (_, v) in a.vertices.iter().take(8) {
        let w = b.vertices[b.vertex_by_name(v.name)?].point;
        if t.point(v.point).distance(w) > 1e-6 * size {
            return None;
        }
    }
    Some(t)
}

/// A document: definition, undo history and regenerated state.
#[derive(Debug)]
pub struct Document {
    def: DocumentDef,
    undo: Vec<DocumentDef>,
    /// Snapshots dropped from the front of `undo` at the history cap, so
    /// [`Document::undo_depth`] stays an absolute position.
    undo_evicted: usize,
    redo: Vec<DocumentDef>,
    regen: RegenState,
    results: HashMap<FeatureId, Arc<FeatureResult>>,
    bodies: IndexMap<BodyId, Arc<Body>>,
    param_values: HashMap<String, Value>,
    param_errors: Vec<(String, ExprError)>,
    last_report: RegenReport,
    dirty: bool,
    /// Frames of joints and joint origins carried along by later joints
    /// ([`Document::assembly_frame`]).
    moved_frames: HashMap<FeatureId, cad_math::Frame>,
    /// Maximum undo depth.
    pub undo_limit: usize,
}

impl Default for Document {
    fn default() -> Self {
        Self::new("Untitled")
    }
}

impl Document {
    /// Empty document.
    pub fn new(name: &str) -> Self {
        Self::from_def(DocumentDef {
            name: name.into(),
            ..Default::default()
        })
    }

    /// Document from a definition (not yet regenerated).
    pub fn from_def(mut def: DocumentDef) -> Self {
        // Documents saved before sketches had a projected origin point get
        // one on load.
        for f in &mut def.features {
            if let FeatureKind::Sketch(s) = &mut f.kind {
                s.sketch.add_origin();
            }
        }
        // Lookups of hidden features bisect: a hand-edited file may list
        // them in any order, or twice.
        def.hidden_features.sort_unstable();
        def.hidden_features.dedup();
        // Imports written before blobs existed hold their bodies inline.
        for f in &mut def.features {
            if let FeatureKind::Import(im) = &mut f.kind
                && !im.bodies.is_empty()
                && im.brep.is_none()
            {
                let bodies = std::mem::take(&mut im.bodies);
                im.brep = Some(crate::blob::insert(
                    &mut def.blobs,
                    Blob::Brep(Arc::new(bodies)),
                ));
            }
        }
        Self {
            def,
            undo: Vec::new(),
            undo_evicted: 0,
            redo: Vec::new(),
            regen: RegenState::default(),
            results: HashMap::new(),
            bodies: IndexMap::new(),
            param_values: HashMap::new(),
            param_errors: Vec::new(),
            last_report: RegenReport::default(),
            dirty: true,
            moved_frames: HashMap::new(),
            undo_limit: 256,
        }
    }

    /// Serializes the definition as RON.
    pub fn to_ron(&self) -> DocResult<String> {
        ron::ser::to_string_pretty(&self.def, ron::ser::PrettyConfig::new().depth_limit(8))
            .map_err(|e| DocError::Serialization(e.to_string()))
    }

    /// Parses a RON definition.
    pub fn from_ron(text: &str) -> DocResult<Self> {
        let def: DocumentDef =
            ron::from_str(text).map_err(|e| DocError::Serialization(e.to_string()))?;
        Ok(Self::from_def(def))
    }

    // -----------------------------------------------------------------
    // Queries
    // -----------------------------------------------------------------

    /// The definition.
    pub fn def(&self) -> &DocumentDef {
        &self.def
    }

    /// Units and presentation settings, saved as part of the document.
    pub fn settings(&self) -> crate::DocumentSettings {
        self.def.settings
    }

    /// Change settings as one undoable edit without changing geometry sizes.
    pub fn set_settings(&mut self, settings: crate::DocumentSettings) -> DocResult<()> {
        settings.validate().map_err(DocError::Serialization)?;
        if self.def.settings != settings {
            self.snapshot();
            self.def.settings = settings;
            self.dirty = true;
        }
        Ok(())
    }

    /// Display name.
    pub fn name(&self) -> &str {
        &self.def.name
    }

    /// Timeline.
    pub fn features(&self) -> &[Feature] {
        &self.def.features
    }

    /// Feature by id.
    pub fn feature(&self, id: FeatureId) -> Option<&Feature> {
        self.def.feature(id)
    }

    /// Parameters.
    pub fn parameters(&self) -> &Parameters {
        &self.def.parameters
    }

    /// Evaluated parameter values (after regeneration).
    pub fn parameter_values(&self) -> &HashMap<String, Value> {
        &self.param_values
    }

    /// Parameter errors from the last regeneration.
    pub fn parameter_errors(&self) -> &[(String, ExprError)] {
        &self.param_errors
    }

    /// Has the definition changed since the last regeneration?
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Modelling tolerance.
    pub fn tol(&self) -> Tolerance {
        self.def.tol
    }

    /// Rollback marker.
    pub fn rollback(&self) -> Option<usize> {
        self.def.rollback
    }

    /// Result of a feature from the last regeneration.
    pub fn result(&self, id: FeatureId) -> Option<&Arc<FeatureResult>> {
        self.results.get(&id)
    }

    /// Status of a feature.
    pub fn status(&self, id: FeatureId) -> FeatureStatus {
        if let Some(r) = self.results.get(&id) {
            return r.status;
        }
        match self.def.feature(id) {
            Some(f) if f.suppressed => FeatureStatus::Suppressed,
            _ => FeatureStatus::RolledBack,
        }
    }

    /// Solved sketch of a sketch feature.
    pub fn solved_sketch(&self, id: FeatureId) -> Option<&Arc<SolvedSketch>> {
        self.results.get(&id).and_then(|r| r.sketch.as_ref())
    }

    /// Plane of a plane or sketch feature.
    pub fn plane_of(&self, id: FeatureId) -> Option<cad_math::Frame> {
        self.results.get(&id).and_then(|r| r.plane)
    }

    /// Where a joint or joint origin is now: its frame carried along when a
    /// later joint moved the body it lies on (the joint's target, the
    /// joint origin's geometry), else [`Document::plane_of`].
    pub fn assembly_frame(&self, id: FeatureId) -> Option<cad_math::Frame> {
        self.moved_frames
            .get(&id)
            .copied()
            .or_else(|| self.plane_of(id))
    }

    /// The body a joint's or joint origin's frame lies on.
    fn frame_body(&self, f: &Feature) -> Option<BodyId> {
        let on = |g: &crate::feature::GeomRef| -> Option<BodyId> {
            if let crate::feature::GeomRef::Construction(id) = g
                && let Some(FeatureKind::JointOrigin(o)) = self.def.feature(*id).map(|f| &f.kind)
            {
                return o.at.body_dep().map(|b| b.0);
            }
            g.body_dep().map(|b| b.0)
        };
        match &f.kind {
            FeatureKind::JointOrigin(o) => on(&o.at),
            FeatureKind::Joint(j) => on(&j.target),
            _ => None,
        }
    }

    /// The frames of joints and joint origins whose body a later joint
    /// moved, carried along by the body's rigid motion.
    fn compute_moved_frames(&self) -> HashMap<FeatureId, cad_math::Frame> {
        let mut out = HashMap::new();
        let features = &self.def.features[..self.def.active_count()];
        if !features
            .iter()
            .any(|f| matches!(f.kind, FeatureKind::Joint(_)))
        {
            return out;
        }
        let mut state: HashMap<BodyId, Arc<Body>> = HashMap::new();
        let mut marks: Vec<(FeatureId, cad_math::Frame, BodyId, Arc<Body>)> = Vec::new();
        for f in features {
            let Some(r) = self.results.get(&f.id) else {
                continue;
            };
            if let (Some(frame), Some(b)) = (r.plane, self.frame_body(f))
                && let Some(then) = state.get(&b)
            {
                marks.push((f.id, frame, b, then.clone()));
            }
            for id in &r.consumed {
                state.remove(id);
            }
            for (id, b) in r.modified.iter().chain(&r.created) {
                state.insert(*id, b.clone());
            }
        }
        for (id, frame, b, then) in marks {
            let Some(now) = state.get(&b) else {
                continue;
            };
            if Arc::ptr_eq(&then, now) {
                continue;
            }
            if let Some(t) = rigid_motion(&then, now) {
                out.insert(id, frame.transformed(&t));
            }
        }
        out
    }

    /// The displayed segment of a construction axis feature.
    pub fn axis_of(&self, id: FeatureId) -> Option<[cad_math::Point3; 2]> {
        self.results.get(&id).and_then(|r| r.axis)
    }

    /// The position of a construction point feature.
    pub fn point_of(&self, id: FeatureId) -> Option<cad_math::Point3> {
        self.results.get(&id).and_then(|r| r.point)
    }

    /// Live bodies at the end of the active timeline.
    pub fn bodies(&self) -> &IndexMap<BodyId, Arc<Body>> {
        &self.bodies
    }

    /// A live body.
    pub fn body(&self, id: BodyId) -> Option<&Arc<Body>> {
        self.bodies.get(&id)
    }

    /// Live bodies after the first `count` timeline entries.
    pub fn bodies_at(&self, count: usize) -> IndexMap<BodyId, Arc<Body>> {
        let count = count.min(self.def.active_count());
        crate::regen::fold_bodies(
            self.def.features[..count]
                .iter()
                .filter_map(|f| self.results.get(&f.id).map(|r| &**r)),
        )
    }

    /// Display name of a body.
    pub fn body_name(&self, id: BodyId) -> String {
        self.def.body_name(id)
    }

    /// Is the body hidden?
    pub fn is_body_hidden(&self, id: BodyId) -> bool {
        self.def.hidden_bodies.contains(&id)
    }

    /// Is the feature hidden? Only sketches and construction planes can be
    /// (see [`Feature::has_visibility`]); anything else, and an unknown id,
    /// is not. A hidden sketch is still part of the model, and the sketch
    /// being edited is shown whatever this says.
    pub fn is_feature_hidden(&self, id: FeatureId) -> bool {
        self.def.hidden_features.binary_search(&id).is_ok()
    }

    /// The hidden features, sorted by id.
    pub fn hidden_features(&self) -> &[FeatureId] {
        &self.def.hidden_features
    }

    /// The extrudes and revolves built on the profiles of a sketch, in
    /// timeline order.
    pub fn profile_consumers(&self, sketch: FeatureId) -> Vec<FeatureId> {
        self.def
            .features
            .iter()
            .filter(|f| f.consumes_profiles_of() == Some(sketch))
            .map(|f| f.id)
            .collect()
    }

    /// Report of the last regeneration.
    pub fn last_report(&self) -> &RegenReport {
        &self.last_report
    }

    /// Can undo?
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Can redo?
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    // -----------------------------------------------------------------
    // Regeneration
    // -----------------------------------------------------------------

    /// Regenerates the model incrementally. Cheap when nothing changed.
    ///
    /// Every sketch dimension is named first (`d1`, `d2`, …), then the user
    /// and model parameters are evaluated and the timeline regenerated; the
    /// solved dimension values are stored back into the definition, and when
    /// a driven measurement that an expression references changed, the
    /// parameters and the affected features are evaluated again (see
    /// [`crate::model_params`]).
    pub fn regenerate(&mut self) -> RegenReport {
        crate::model_params::normalize(&mut self.def);
        let mut evaluated: Vec<FeatureId> = Vec::new();
        let mut elapsed_ms = 0.0;
        let mut report = RegenReport::default();
        for _ in 0..REGEN_ROUNDS {
            let (values, errors) = crate::model_params::evaluate(&mut self.def);
            self.param_values = values;
            self.param_errors = errors;
            let (results, round) =
                crate::regen::regenerate(&self.def, &mut self.regen, &self.param_values);
            self.results = results;
            elapsed_ms += round.elapsed_ms;
            for id in &round.evaluated {
                if !evaluated.contains(id) {
                    evaluated.push(*id);
                }
            }
            report = round;
            let changed = crate::model_params::store_solved_values(&mut self.def, &self.results);
            // Joints follow their components' bodies as they now are (a
            // body made before a joint, consumed after it, taken out).
            let joints_changed = self.refresh_joints();
            if !joints_changed
                && (changed.is_empty() || !crate::model_params::is_referenced(&self.def, &changed))
            {
                break;
            }
        }
        crate::model_params::store_synced_patterns(&mut self.def, &self.results);
        report.reused.retain(|id| !evaluated.contains(id));
        report.evaluated = evaluated;
        report.elapsed_ms = elapsed_ms;
        report.parameter_errors = self
            .param_errors
            .iter()
            .map(|(n, e)| (n.clone(), e.to_string()))
            .collect();
        self.bodies = self.bodies_at(self.def.active_count());
        self.moved_frames = self.compute_moved_frames();
        self.name_new_bodies();
        self.dirty = false;
        self.last_report = report.clone();
        report
    }

    /// Bodies get default names when they first appear, `Body1`, `Body2`,
    /// … in timeline order, kept with the document (a later edit never
    /// renames them; renaming one replaces its name). A piece Split Body
    /// cuts off is named after the body it came from, `Body1-split1`.
    fn name_new_bodies(&mut self) {
        let mut new: Vec<BodyId> = self
            .bodies
            .keys()
            .filter(|b| !self.def.body_names.contains_key(b))
            .copied()
            .collect();
        new.sort_by_key(|b| (self.def.index_of(b.feature), b.index));
        for b in new {
            let name = match self.def.split_source(b.feature) {
                Some(source) => self.def.split_name(source),
                None => {
                    self.def.last_body_number += 1;
                    format!("Body{}", self.def.last_body_number)
                }
            };
            self.def.body_names.insert(b, name);
        }
    }

    /// Shows the edits of sketch `id` at once while they are being made
    /// (a point dragged): the sketch is solved again and its result
    /// replaced, keeping its last profiles; features after it keep their
    /// results. The document stays dirty, so the next [`Document::regenerate`]
    /// brings everything up to date (call it when the drag ends). Returns
    /// whether a preview was made.
    pub fn preview_sketch(&mut self, id: FeatureId) -> bool {
        let Some(r) = crate::regen::preview_sketch(
            &self.def,
            &mut self.regen,
            &self.results,
            &self.param_values,
            id,
        ) else {
            return false;
        };
        self.results.insert(id, Arc::new(r));
        true
    }

    /// [`Document::preview_sketch`] for a sketch that was just solved by
    /// the caller (a drag): its definition is shown as it is with `solve`
    /// (the free-entity list of the last result is kept when `solve` has
    /// none), without solving it a second time.
    pub fn preview_solved_sketch(&mut self, id: FeatureId, solve: cad_sketch::SolveResult) -> bool {
        let Some(last) = self.results.get(&id).cloned() else {
            return false;
        };
        let Some(ls) = last.sketch.as_ref() else {
            return false;
        };
        let Ok(sf) = self.sketch(id) else {
            return false;
        };
        let mut solve = solve;
        if solve.under_constrained.is_empty() {
            solve.under_constrained = ls.solve.under_constrained.clone();
        }
        let solved = crate::regen::SolvedSketch {
            sketch: sf.sketch.clone(),
            frame: ls.frame,
            profiles: ls.profiles.clone(),
            solve,
        };
        let mut r = (*last).clone();
        r.sketch = Some(Arc::new(solved));
        self.results.insert(id, Arc::new(r));
        true
    }

    /// Compute All: forgets every cached result (except those above the
    /// freeze bar, which keep theirs by definition) so the next
    /// [`Document::regenerate`] evaluates every feature again.
    pub fn forget_results(&mut self) {
        let frozen: HashSet<FeatureId> = self
            .def
            .features
            .iter()
            .take(self.def.frozen.unwrap_or(0))
            .map(|f| f.id)
            .collect();
        self.regen.cache.retain(|id, _| frozen.contains(id));
        if let Ok(mut m) = self.regen.profile_memos.lock() {
            m.clear();
        }
        if let Ok(mut m) = self.regen.outcomes.lock() {
            m.clear();
        }
        self.dirty = true;
    }

    /// What generative study `g` designs when it is added at the end of the
    /// active timeline (`before: None`) or stands where feature `before`
    /// does: the setup the regeneration builds for it, or why there is
    /// none. With it a study can run on another thread
    /// (`cad_sim::generate_with`, with progress and cancel) and hand its
    /// outcome back through [`Document::remember_generative`].
    pub fn generative_setup(
        &self,
        g: &crate::feature::GenerativeFeature,
        before: Option<FeatureId>,
    ) -> Result<cad_sim::GenerativeSetup, String> {
        let bodies = match before {
            Some(f) => {
                let i = self
                    .def
                    .index_of(f)
                    .ok_or_else(|| format!("feature {} does not exist", f.0))?;
                self.bodies_at(i)
            }
            None => self.bodies.clone(),
        };
        let body = |id: BodyId| {
            bodies.get(&id).cloned().ok_or_else(|| {
                format!(
                    "{} does not exist at this point of the timeline",
                    self.def.body_name(id)
                )
            })
        };
        let value = |e: &str| {
            let env = |n: &str| self.param_values.get(n).copied();
            crate::expr::eval_expr(e, &env).map_err(|err| format!("'{e}': {err}"))
        };
        let name = |id: BodyId| self.def.body_name(id);
        let inputs = crate::regen::GenerativeInputs {
            body: &body,
            value: &value,
            name: &name,
            materials: &self.def.materials,
        };
        crate::regen::setup_or_message(g, &inputs)
    }

    /// Keeps the outcome a generative study designed from `setup` (on
    /// another thread, from [`Document::generative_setup`]): the
    /// regeneration of a study with that setup takes it instead of
    /// designing it again. Only the last few are kept.
    pub fn remember_generative(&self, setup: cad_sim::GenerativeSetup, outcome: cad_sim::Outcome) {
        crate::regen::remember(&self.regen.outcomes, setup, Arc::new(outcome));
    }

    /// Regenerates only if the definition changed.
    pub fn regenerate_if_dirty(&mut self) -> Option<RegenReport> {
        self.dirty.then(|| self.regenerate())
    }

    // -----------------------------------------------------------------
    // Undo
    // -----------------------------------------------------------------

    fn snapshot(&mut self) {
        self.undo.push(self.def.clone());
        if self.undo.len() > self.undo_limit {
            self.undo.remove(0);
            self.undo_evicted += 1;
        }
        self.redo.clear();
        self.dirty = true;
    }

    /// Undoes the last edit. Returns false when there is nothing to undo.
    pub fn undo(&mut self) -> bool {
        match self.undo.pop() {
            Some(prev) => {
                let cur = std::mem::replace(&mut self.def, prev);
                self.redo.push(cur);
                self.dirty = true;
                true
            }
            None => false,
        }
    }

    /// Redoes the last undone edit.
    pub fn redo(&mut self) -> bool {
        match self.redo.pop() {
            Some(next) => {
                let cur = std::mem::replace(&mut self.def, next);
                self.undo.push(cur);
                self.dirty = true;
                true
            }
            None => false,
        }
    }

    /// Absolute undo position: the number of snapshots recorded so far,
    /// including those dropped at the history cap. Record it before a
    /// compound operation and pass it to [`Document::collapse_undo`].
    pub fn undo_depth(&self) -> usize {
        self.undo_evicted + self.undo.len()
    }

    /// Collapses every undo step recorded after `depth` into one, so a
    /// compound operation undoes as a whole. Works at the history cap too:
    /// the snapshot taken before the operation is kept unless the
    /// operation itself recorded more steps than the cap, in which case
    /// the oldest surviving snapshot is kept.
    pub fn collapse_undo(&mut self, depth: usize) {
        let keep = (depth + 1).saturating_sub(self.undo_evicted).max(1);
        if self.undo.len() > keep {
            self.undo.truncate(keep);
        }
    }

    /// Snapshots dropped at the history cap (tests).
    #[cfg(test)]
    pub(crate) fn undo_evicted_for_test(&self) -> usize {
        self.undo_evicted
    }

    /// Drops every edit recorded after `depth` and restores the definition
    /// from that point, without leaving the dropped edits on the redo stack
    /// (for abandoning a preview or an edit that turned out invalid, which
    /// must not come back with Ctrl+Y).
    pub fn rollback_to(&mut self, depth: usize) {
        while self.undo_depth() > depth {
            let Some(prev) = self.undo.pop() else {
                break;
            };
            self.def = prev;
            self.dirty = true;
        }
    }

    /// Replaces the whole definition (one undo step).
    pub fn set_def(&mut self, mut def: DocumentDef) {
        self.snapshot();
        def.hidden_features.sort_unstable();
        def.hidden_features.dedup();
        self.def = def;
    }

    // -----------------------------------------------------------------
    // Parameters
    // -----------------------------------------------------------------

    /// Sets or adds a user parameter. A new parameter needs a name that is
    /// an identifier, not a unit or function of the expression language and
    /// not the name of a sketch dimension (whose model parameter is set with
    /// [`Document::set_dimension_expression`]).
    pub fn set_parameter(&mut self, name: &str, expression: &str) -> DocResult<()> {
        let exists = self.def.parameters.items.contains_key(name);
        if !crate::expr::is_identifier(name) || (!exists && crate::expr::is_reserved(name)) {
            return Err(DocError::BadParameterName(name.into()));
        }
        if !exists && crate::model_params::find_dimension(&self.def, name).is_some() {
            return Err(DocError::NameInUse(name.into()));
        }
        crate::expr::Expr::parse(expression)?;
        self.snapshot();
        self.def.parameters.set(name, expression)?;
        Ok(())
    }

    /// Sets a parameter comment.
    pub fn set_parameter_comment(&mut self, name: &str, comment: &str) -> DocResult<()> {
        if !self.def.parameters.items.contains_key(name) {
            return Err(DocError::UnknownParameter(name.into()));
        }
        self.snapshot();
        self.def.parameters.items[name].comment = comment.into();
        Ok(())
    }

    /// Removes a user parameter. A parameter that an
    /// expression references (another parameter, a sketch dimension, a
    /// feature value) cannot be removed, and a dimension's model parameter
    /// goes away only with its dimension.
    pub fn remove_parameter(&mut self, name: &str) -> DocResult<()> {
        if !self.def.parameters.items.contains_key(name) {
            if let Some((sketch, _)) = crate::model_params::find_dimension(&self.def, name) {
                return Err(DocError::BadDimension(format!(
                    "'{name}' is a dimension of {}; a model parameter goes away with its dimension",
                    self.def
                        .feature(sketch)
                        .map_or("a sketch", |f| f.name.as_str())
                )));
            }
            return Err(DocError::UnknownParameter(name.into()));
        }
        let users = crate::model_params::users_of(&self.def, name);
        if !users.is_empty() {
            return Err(DocError::ParameterInUse(name.into(), users.join(", ")));
        }
        self.snapshot();
        self.def.parameters.remove(name);
        Ok(())
    }

    /// Renames a user parameter or a dimension's model parameter, rewriting
    /// every expression that references it. The new name must be valid and
    /// unused (by parameters and dimensions alike).
    pub fn rename_parameter(&mut self, old: &str, new: &str) -> DocResult<()> {
        if !self.def.parameters.items.contains_key(old) {
            return match crate::model_params::find_dimension(&self.def, old) {
                Some((sketch, constraint)) => self.rename_dimension(sketch, constraint, new),
                None => Err(DocError::UnknownParameter(old.into())),
            };
        }
        if old == new {
            return Ok(());
        }
        self.check_new_name(new)?;
        self.snapshot();
        self.def.parameters.rename(old, new);
        for f in &mut self.def.features {
            for e in feature_expressions_mut(f) {
                *e = crate::params::rename_in_expression(e, old, new);
            }
        }
        Ok(())
    }

    /// Can a parameter or dimension be given the name `name`?
    fn check_new_name(&self, name: &str) -> DocResult<()> {
        if !crate::model_params::is_valid_name(name) {
            return Err(DocError::BadParameterName(name.into()));
        }
        if crate::model_params::name_in_use(&self.def, name) {
            return Err(DocError::NameInUse(name.into()));
        }
        Ok(())
    }

    // -----------------------------------------------------------------
    // Model parameters (named sketch dimensions)
    // -----------------------------------------------------------------

    /// Every named sketch dimension, in timeline and creation order. Names
    /// are given at regeneration, so a dimension added since the last
    /// [`Document::regenerate`] is not listed yet.
    pub fn model_parameters(&self) -> Vec<crate::model_params::ModelParameter> {
        crate::model_params::model_parameters(&self.def)
    }

    /// The sketch and constraint of the dimension named `name`.
    pub fn find_dimension(&self, name: &str) -> Option<(FeatureId, ConstraintId)> {
        crate::model_params::find_dimension(&self.def, name)
    }

    /// Model parameter name of a dimension.
    pub fn dimension_name(&self, sketch: FeatureId, constraint: ConstraintId) -> Option<&str> {
        self.sketch(sketch).ok()?.dimension_name(constraint)
    }

    /// Renames a dimension's model parameter (`d1` → `Width`),
    /// rewriting every expression that references the old name. The name
    /// must be valid and not used by a user parameter or another dimension.
    pub fn rename_dimension(
        &mut self,
        sketch: FeatureId,
        constraint: ConstraintId,
        new: &str,
    ) -> DocResult<()> {
        let sf = self.sketch(sketch)?;
        match sf.sketch.constraints.get(&constraint) {
            Some(c) if c.kind.is_dimension() => {}
            Some(_) => {
                return Err(DocError::BadDimension(format!(
                    "constraint {} is not a dimension",
                    constraint.0
                )));
            }
            None => {
                return Err(DocError::BadDimension(format!(
                    "constraint {} does not exist in the sketch",
                    constraint.0
                )));
            }
        }
        let old = sf.dimension_name(constraint).map(str::to_string);
        if old.as_deref() == Some(new) {
            return Ok(());
        }
        self.check_new_name(new)?;
        self.snapshot();
        let idx = self
            .def
            .index_of(sketch)
            .ok_or(DocError::UnknownFeature(sketch))?;
        if let FeatureKind::Sketch(s) = &mut self.def.features[idx].kind {
            match s.dimension_names.iter_mut().find(|(c, _)| *c == constraint) {
                Some((_, name)) => *name = new.to_string(),
                None => s.dimension_names.push((constraint, new.to_string())),
            }
        }
        if let Some(old) = old {
            self.def.parameters.rewrite_references(&old, new);
            for f in &mut self.def.features {
                for e in feature_expressions_mut(f) {
                    *e = crate::params::rename_in_expression(e, &old, new);
                }
            }
        }
        Ok(())
    }

    /// Value of a parameter after the last regeneration.
    pub fn parameter_value(&self, name: &str) -> Option<Value> {
        self.param_values.get(name).copied()
    }

    // -----------------------------------------------------------------
    // Features
    // -----------------------------------------------------------------

    fn alloc_feature(&mut self) -> FeatureId {
        let id = FeatureId(self.def.next_feature);
        self.def.next_feature += 1;
        id
    }

    /// The next name for a feature of a kind: the
    /// label without spaces and one more than the highest number used so
    /// far (`RectangularPattern3`), so a deleted feature's name is not
    /// given again.
    fn auto_name(&self, label: &str) -> String {
        let base: String = label.split_whitespace().collect();
        let used = self
            .def
            .features
            .iter()
            .filter_map(|f| f.name.strip_prefix(base.as_str())?.parse::<u32>().ok())
            .max()
            .unwrap_or(0);
        let same_kind = self
            .def
            .features
            .iter()
            .filter(|f| f.kind_label() == label)
            .count() as u32;
        let counted = self.def.name_counters.get(&base).copied().unwrap_or(0);
        format!("{base}{}", used.max(same_kind).max(counted) + 1)
    }

    /// Remembers the number in an automatic feature name.
    fn count_name(&mut self, name: &str) {
        let split = name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        if let Ok(n) = name[split..].parse::<u32>() {
            let slot = self
                .def
                .name_counters
                .entry(name[..split].to_string())
                .or_insert(0);
            *slot = (*slot).max(n);
        }
    }

    /// Inserts a feature at the rollback marker (or at the end), returning
    /// its id. Takes one undo step.
    pub fn add_feature(&mut self, name: Option<&str>, kind: FeatureKind) -> FeatureId {
        self.snapshot();
        let id = self.alloc_feature();
        let probe = Feature {
            id,
            name: String::new(),
            kind,
            suppressed: false,
        };
        let name = name
            .map(str::to_string)
            .unwrap_or_else(|| self.auto_name(probe.kind_label()));
        self.count_name(&name);
        let feature = Feature { name, ..probe };
        // Its bodies go into the active component.
        if let Some(c) = self.def.active_component
            && let Some(comp) = self.def.components.iter_mut().find(|k| k.id == c)
        {
            comp.features.push(id);
        }
        match self.def.rollback {
            Some(n) if n < self.def.features.len() => {
                self.def.features.insert(n, feature);
                self.def.rollback = Some(n + 1);
            }
            _ => {
                self.def.features.push(feature);
                self.def.rollback = None;
            }
        }
        id
    }

    /// Adds a sketch on a plane.
    pub fn add_sketch(&mut self, plane: PlaneRef) -> FeatureId {
        self.add_feature(
            None,
            FeatureKind::Sketch(SketchFeature {
                plane,
                sketch: Sketch::with_origin(),
                dimension_expressions: vec![],
                projections: vec![],
                dimension_names: vec![],
                dimension_labels: vec![],
                text_expressions: vec![],
                pattern_expressions: vec![],
            }),
        )
    }

    /// Adds a sketch with content.
    pub fn add_sketch_with(&mut self, plane: PlaneRef, mut sketch: Sketch) -> FeatureId {
        sketch.add_origin();
        self.add_feature(
            None,
            FeatureKind::Sketch(SketchFeature {
                plane,
                sketch,
                dimension_expressions: vec![],
                projections: vec![],
                dimension_names: vec![],
                dimension_labels: vec![],
                text_expressions: vec![],
                pattern_expressions: vec![],
            }),
        )
    }

    /// Adds an extrude of all (or the selected) profiles of a sketch.
    pub fn add_extrude(
        &mut self,
        sketch: FeatureId,
        profiles: Vec<ProfileSelector>,
        distance: &str,
        direction: Direction,
        operation: Operation,
    ) -> FeatureId {
        self.add_feature(
            None,
            FeatureKind::Extrude(ExtrudeFeature {
                sketch,
                profiles,
                distance: distance.into(),
                direction,
                operation,
                targets: vec![],
                faces: vec![],
            }),
        )
    }

    /// Adds an extrude of planar faces of bodies (an Extrude with
    /// faces as the profiles): no sketch.
    pub fn add_face_extrude(
        &mut self,
        faces: Vec<crate::feature::FaceSel>,
        distance: &str,
        direction: Direction,
        operation: Operation,
    ) -> FeatureId {
        self.add_feature(
            None,
            FeatureKind::Extrude(ExtrudeFeature {
                sketch: FeatureId::NONE,
                profiles: vec![],
                distance: distance.into(),
                direction,
                operation,
                targets: vec![],
                faces,
            }),
        )
    }

    /// Adds a revolve.
    pub fn add_revolve(
        &mut self,
        sketch: FeatureId,
        profiles: Vec<ProfileSelector>,
        axis_origin: Vec2,
        axis_dir: Vec2,
        angle: &str,
        operation: Operation,
    ) -> FeatureId {
        self.add_feature(
            None,
            FeatureKind::Revolve(RevolveFeature {
                sketch,
                profiles,
                axis_origin,
                axis_dir,
                angle: angle.into(),
                operation,
                targets: vec![],
            }),
        )
    }

    /// Adds a SURFACE tab operation (or a solid loft).
    pub fn add_surface(&mut self, surface: SurfaceFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::Surface(surface))
    }

    /// Adds a generative design study (one outcome).
    pub fn add_generative(&mut self, g: crate::feature::GenerativeFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::Generative(g))
    }

    /// Adds a construction axis.
    pub fn add_axis(&mut self, axis: crate::feature::AxisFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::Axis(axis))
    }

    /// Adds a construction point.
    pub fn add_point(&mut self, point: crate::feature::PointFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::Point(point))
    }

    /// Adds a fillet or chamfer.
    pub fn add_blend(&mut self, blend: BlendFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::Blend(blend))
    }

    /// Adds a Boundary Fill.
    pub fn add_boundary_fill(&mut self, b: crate::feature::BoundaryFillFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::BoundaryFill(b))
    }

    /// Adds a Rib or Web.
    pub fn add_thin(&mut self, thin: crate::feature::ThinFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::Thin(thin))
    }

    /// Adds a Thread.
    pub fn add_thread(&mut self, thread: crate::feature::ThreadFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::Thread(thread))
    }

    /// The lines a feature draws over the model (a thread's helix).
    pub fn decor_of(&self, id: FeatureId) -> &[Vec<cad_math::Point3>] {
        self.results.get(&id).map_or(&[], |r| r.decor.as_slice())
    }

    /// Adds a Hole.
    pub fn add_hole(&mut self, hole: crate::feature::HoleFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::Hole(hole))
    }

    /// Adds an Offset Face, Shell, Draft or Replace Face.
    pub fn add_face_edit(&mut self, edit: crate::feature::FaceEditFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::FaceEdit(edit))
    }

    /// Adds a Ruled, Extend, Trim, Untrim or Fill.
    pub fn add_surface_edit(&mut self, edit: crate::feature::SurfaceEditFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::SurfaceEdit(edit))
    }

    /// The frame of a plane reference now: the origin planes, a
    /// construction plane, or a planar face (at its middle, facing out).
    pub fn plane_frame(&self, p: &crate::feature::PlaneRef) -> Option<cad_math::Frame> {
        use crate::feature::PlaneRef;
        match p {
            PlaneRef::XY => Some(crate::regen::world_plane(0)),
            PlaneRef::YZ => Some(crate::regen::world_plane(1)),
            PlaneRef::ZX => Some(crate::regen::world_plane(2)),
            PlaneRef::Plane(f) => self.plane_of(*f),
            PlaneRef::Face { body, name, .. } => {
                let b = self.body(body.0)?;
                let fid = b.face_by_name(*name)?;
                let face = &b.faces[fid];
                let cad_geom::Surface::Plane(ps) = &face.surface else {
                    return None;
                };
                let n = if face.same_sense {
                    ps.frame.z
                } else {
                    -ps.frame.z
                };
                let (lo, hi) = (b.bbox().min, b.bbox().max);
                let c = (lo + hi) * 0.5;
                let at = c - n * (c - ps.frame.origin).dot(n);
                Some(cad_math::Frame::from_normal_x(at, n, ps.frame.x))
            }
        }
    }

    // ----- components (ASSEMBLE) -----

    /// The components.
    pub fn components(&self) -> &[crate::feature::Component] {
        &self.def.components
    }

    /// A component by id.
    pub fn component(&self, id: u32) -> Option<&crate::feature::Component> {
        self.def.components.iter().find(|c| c.id == id)
    }

    /// The component a body belongs to: the one it was placed in, else the
    /// one whose feature made it (see [`crate::feature::ComponentOwners`]).
    pub fn component_of(&self, body: BodyId) -> Option<&crate::feature::Component> {
        let comps = &self.def.components;
        comps
            .iter()
            .find(|c| c.bodies.contains(&body))
            .or_else(|| comps.iter().find(|c| c.owns_by_feature(body)))
    }

    /// The component of every body now, built once for many lookups (the
    /// browser, component colours, contact).
    pub fn component_map(&self) -> HashMap<BodyId, u32> {
        let owners = crate::feature::ComponentOwners::new(&self.def.components);
        self.bodies
            .keys()
            .filter_map(|b| owners.owner(*b).map(|c| (*b, c)))
            .collect()
    }

    /// The bodies of every component now, in body order.
    pub fn bodies_by_component(&self) -> HashMap<u32, Vec<BodyId>> {
        let owners = crate::feature::ComponentOwners::new(&self.def.components);
        let mut out: HashMap<u32, Vec<BodyId>> = HashMap::new();
        for b in self.bodies.keys() {
            if let Some(c) = owners.owner(*b) {
                out.entry(c).or_default().push(*b);
            }
        }
        out
    }

    /// The bodies of a component now.
    pub fn component_bodies(&self, id: u32) -> Vec<BodyId> {
        if self.component(id).is_none() {
            return vec![];
        }
        let owners = crate::feature::ComponentOwners::new(&self.def.components);
        self.bodies
            .keys()
            .copied()
            .filter(|b| owners.owner(*b) == Some(id))
            .collect()
    }

    /// Places `bodies` in component `to` (index into the components), or
    /// out of every component with `None`: each leaves the component it
    /// was in, and stays out of the one whose feature made it.
    fn place_bodies(&mut self, to: Option<usize>, bodies: &[BodyId]) {
        for (k, c) in self.def.components.iter_mut().enumerate() {
            if Some(k) == to {
                c.removed.retain(|b| !bodies.contains(b));
                for b in bodies {
                    if !c.contains(*b) {
                        c.bodies.push(*b);
                    }
                }
            } else {
                c.bodies.retain(|b| !bodies.contains(b));
                for b in bodies {
                    if c.features.contains(&b.feature) && !c.removed.contains(b) {
                        c.removed.push(*b);
                    }
                }
            }
        }
    }

    /// Takes `bodies` out of component `id` (they belong to no component
    /// afterwards); one undo step.
    pub fn remove_from_component(&mut self, id: u32, bodies: &[BodyId]) -> DocResult<()> {
        let i = self.component_index(id)?;
        self.snapshot();
        let c = &mut self.def.components[i];
        c.bodies.retain(|b| !bodies.contains(b));
        for b in bodies {
            if c.features.contains(&b.feature) && !c.removed.contains(b) {
                c.removed.push(*b);
            }
        }
        self.refresh_joints();
        Ok(())
    }

    fn component_index(&self, id: u32) -> DocResult<usize> {
        self.def
            .components
            .iter()
            .position(|c| c.id == id)
            .ok_or_else(|| DocError::Invalid(format!("component {id} does not exist")))
    }

    /// New Component: a component holding `bodies` (taken out of any other
    /// component); with none it is empty and becomes the active component.
    pub fn create_component(&mut self, name: Option<&str>, bodies: &[BodyId]) -> u32 {
        self.snapshot();
        let id = self.def.next_component.max(1);
        self.def.next_component = id + 1;
        self.place_bodies(None, bodies);
        let name = name.map(str::to_string).unwrap_or_else(|| {
            let mut n = self.def.components.len() + 1;
            while self
                .def
                .components
                .iter()
                .any(|c| c.name == format!("Component{n}"))
            {
                n += 1;
            }
            format!("Component{n}")
        });
        self.def.components.push(crate::feature::Component {
            id,
            name,
            bodies: bodies.to_vec(),
            features: vec![],
            removed: vec![],
            grounded: false,
        });
        if bodies.is_empty() {
            self.def.active_component = Some(id);
        }
        self.refresh_joints();
        id
    }

    /// Activates a component (new features' bodies go into it), or the
    /// whole design with `None`.
    pub fn set_active_component(&mut self, id: Option<u32>) -> DocResult<()> {
        if let Some(c) = id
            && self.component(c).is_none()
        {
            return Err(DocError::Invalid(format!("component {c} does not exist")));
        }
        self.snapshot();
        self.def.active_component = id;
        Ok(())
    }

    /// Changes a component: its name, grounding or bodies. Bodies added to
    /// its `bodies` leave the components they were in.
    pub fn edit_component(
        &mut self,
        id: u32,
        edit: impl FnOnce(&mut crate::feature::Component),
    ) -> DocResult<()> {
        let i = self.component_index(id)?;
        self.snapshot();
        let before = self.def.components[i].bodies.clone();
        edit(&mut self.def.components[i]);
        let added: Vec<BodyId> = self.def.components[i]
            .bodies
            .iter()
            .filter(|b| !before.contains(b))
            .copied()
            .collect();
        self.place_bodies(Some(i), &added);
        self.refresh_joints();
        Ok(())
    }

    /// Removes a component (its bodies stay, outside any component). Its
    /// joints keep moving the bodies they moved; contact sets forget it.
    pub fn delete_component(&mut self, id: u32) -> DocResult<()> {
        if self.component(id).is_none() {
            return Err(DocError::Invalid(format!("component {id} does not exist")));
        }
        self.snapshot();
        self.def.components.retain(|c| c.id != id);
        if self.def.active_component == Some(id) {
            self.def.active_component = None;
        }
        if let Some(crate::feature::Contact::Sets(sets)) = &mut self.def.contact {
            for s in sets.iter_mut() {
                s.retain(|c| *c != id);
            }
            sets.retain(|s| s.len() >= 2);
            if sets.is_empty() {
                self.def.contact = None;
            }
        }
        self.refresh_joints();
        Ok(())
    }

    /// Moves the freeze bar: the first `count` timeline entries keep their
    /// results (`None` or 0 thaws everything).
    pub fn set_frozen(&mut self, count: Option<usize>) -> DocResult<()> {
        if !self.modeling_mode().is_parametric() {
            return Err(DocError::Invalid(
                "Resume parametric modeling before moving the freeze bar".into(),
            ));
        }
        let count = count.filter(|n| *n > 0);
        if let Some(n) = count
            && n > self.def.features.len()
        {
            return Err(DocError::BadPosition(n));
        }
        self.snapshot();
        self.def.frozen = count;
        Ok(())
    }

    /// Is the feature above the freeze bar?
    pub fn is_frozen(&self, id: FeatureId) -> bool {
        match (self.def.frozen, self.def.index_of(id)) {
            (Some(n), Some(i)) => i < n,
            _ => false,
        }
    }

    // ----- configurations, sensors, dependencies -----

    /// A configuration of the current parameter values and suppressed
    /// features (replacing one of the same name).
    pub fn capture_configuration(&mut self, name: &str) -> DocResult<()> {
        if name.trim().is_empty() {
            return Err(DocError::Invalid("a configuration needs a name".into()));
        }
        self.snapshot();
        let c = crate::feature::Configuration {
            name: name.to_string(),
            parameters: self
                .def
                .parameters
                .items
                .iter()
                .map(|(k, p)| (k.clone(), p.expression.clone()))
                .collect(),
            suppressed: self
                .def
                .features
                .iter()
                .filter(|f| f.suppressed)
                .map(|f| f.id)
                .collect(),
        };
        match self.def.configurations.iter_mut().find(|k| k.name == name) {
            Some(k) => *k = c,
            None => self.def.configurations.push(c),
        }
        self.def.active_configuration = Some(name.to_string());
        Ok(())
    }

    /// Edits the configurations (one undo step).
    pub fn edit_configurations(
        &mut self,
        edit: impl FnOnce(&mut Vec<crate::feature::Configuration>),
    ) {
        self.snapshot();
        edit(&mut self.def.configurations);
    }

    /// Applies a configuration: its parameter values and suppression.
    pub fn activate_configuration(&mut self, name: &str) -> DocResult<()> {
        let c = self
            .def
            .configurations
            .iter()
            .find(|k| k.name == name)
            .cloned()
            .ok_or_else(|| DocError::Invalid(format!("no configuration '{name}'")))?;
        self.snapshot();
        for (k, e) in &c.parameters {
            if let Some(p) = self.def.parameters.items.get_mut(k) {
                p.expression = e.clone();
            }
        }
        for f in &mut self.def.features {
            f.suppressed = c.suppressed.contains(&f.id);
        }
        self.def.active_configuration = Some(name.to_string());
        Ok(())
    }

    /// Sets the sensors (one undo step).
    pub fn edit_sensors(&mut self, edit: impl FnOnce(&mut Vec<crate::feature::Sensor>)) {
        self.snapshot();
        edit(&mut self.def.sensors);
    }

    /// The features a feature reads (its parents), each with why: its
    /// sketch or plane, the bodies it reads (their creators and the
    /// features that changed them before it), the sketches whose
    /// dimensions its expressions name.
    pub fn feature_parents(&self, id: FeatureId) -> Vec<(FeatureId, &'static str)> {
        let Some(pos) = self.def.index_of(id) else {
            return vec![];
        };
        let f = &self.def.features[pos];
        let mut out: Vec<(FeatureId, &'static str)> = Vec::new();
        let add = |out: &mut Vec<(FeatureId, &'static str)>, g: FeatureId, why| {
            if g != id && !out.iter().any(|(x, _)| *x == g) {
                out.push((g, why));
            }
        };
        for r in f.feature_refs() {
            add(&mut out, r, "sketch, plane or reference");
        }
        let owners = crate::model_params::dimension_owners(&self.def);
        for r in crate::model_params::referenced_sketches(&self.def, &owners, f) {
            add(&mut out, r, "dimension in an expression");
        }
        for b in f.body_refs() {
            add(&mut out, b.0.feature, "made a body it uses");
            for g in &self.def.features[..pos] {
                if g.id != b.0.feature && g.modified_bodies().contains(&b) {
                    add(&mut out, g.id, "changed a body it uses");
                }
            }
        }
        out.retain(|(g, _)| self.def.index_of(*g).is_some_and(|i| i < pos));
        out
    }

    /// The features that read a feature (its children).
    pub fn feature_children(&self, id: FeatureId) -> Vec<(FeatureId, &'static str)> {
        self.def
            .features
            .iter()
            .filter_map(|g| {
                self.feature_parents(g.id)
                    .into_iter()
                    .find(|(p, _)| *p == id)
                    .map(|(_, why)| (g.id, why))
            })
            .collect()
    }

    /// Sets which components touch when joints are driven.
    pub fn set_contact(&mut self, contact: Option<crate::feature::Contact>) {
        self.snapshot();
        self.def.contact = contact;
    }

    /// The components moving with `id`: itself and those in rigid groups
    /// with it (before timeline position `limit`), transitively.
    pub fn rigid_partners(&self, id: u32, limit: usize) -> Vec<u32> {
        let groups: Vec<&Vec<u32>> = self.def.features[..limit.min(self.def.features.len())]
            .iter()
            .filter(|f| !f.suppressed)
            .filter_map(|f| match &f.kind {
                FeatureKind::RigidGroup(g) => Some(&g.components),
                _ => None,
            })
            .collect();
        let mut out = vec![id];
        let mut i = 0;
        while i < out.len() {
            let c = out[i];
            for g in &groups {
                if g.contains(&c) {
                    for k in g.iter() {
                        if !out.contains(k) {
                            out.push(*k);
                        }
                    }
                }
            }
            i += 1;
        }
        out
    }

    /// Where each body of the last regeneration lives in the timeline: the
    /// index of the feature that made it and of the one that consumed it
    /// (`usize::MAX` while it lives on).
    fn body_lives(&self) -> HashMap<BodyId, (usize, usize)> {
        let mut lives: HashMap<BodyId, (usize, usize)> = HashMap::new();
        for (i, f) in self.def.features[..self.def.active_count()]
            .iter()
            .enumerate()
        {
            let Some(r) = self.results.get(&f.id) else {
                continue;
            };
            for (b, _) in &r.created {
                lives.insert(*b, (i, usize::MAX));
            }
            for b in &r.consumed {
                if let Some(l) = lives.get_mut(b)
                    && l.1 == usize::MAX
                {
                    l.1 = i;
                }
            }
        }
        lives
    }

    /// The bodies a joint at timeline index `index` on component `id`
    /// moves: those of the component and its rigid partners that exist
    /// just before it (made earlier and not yet consumed).
    pub fn joint_bodies(&self, id: u32, index: usize) -> Vec<BodyRef> {
        let owners = crate::feature::ComponentOwners::new(&self.def.components);
        self.joint_bodies_with(id, index, &owners, &self.body_lives())
    }

    fn joint_bodies_with(
        &self,
        id: u32,
        index: usize,
        owners: &crate::feature::ComponentOwners,
        lives: &HashMap<BodyId, (usize, usize)>,
    ) -> Vec<BodyRef> {
        let partners = self.rigid_partners(id, index);
        let alive = |b: &BodyId| lives.get(b).is_some_and(|(c, d)| *c < index && *d > index);
        let mut out: Vec<BodyRef> = Vec::new();
        for c in self
            .def
            .components
            .iter()
            .filter(|c| partners.contains(&c.id))
        {
            let made = c
                .features
                .iter()
                .filter_map(|f| self.results.get(f))
                .flat_map(|r| r.created.iter().map(|(b, _)| *b));
            for b in c.bodies.iter().copied().chain(made) {
                if owners.owner(b) == Some(c.id) && alive(&b) && !out.contains(&BodyRef(b)) {
                    out.push(BodyRef(b));
                }
            }
        }
        out.sort_by_key(|b| (b.0.feature.0, b.0.index));
        out
    }

    /// Brings every joint's moving bodies up to date with the components,
    /// the rigid groups and the bodies of the last regeneration (a joint
    /// moves its component's bodies that exist where it is in the
    /// timeline). A joint whose component was deleted keeps the bodies it
    /// moved; a frozen joint is left alone. Returns whether a joint changed.
    pub fn refresh_joints(&mut self) -> bool {
        if !self
            .def
            .features
            .iter()
            .any(|f| matches!(f.kind, FeatureKind::Joint(_)))
        {
            return false;
        }
        let owners = crate::feature::ComponentOwners::new(&self.def.components);
        let lives = self.body_lives();
        let limit = self.def.active_count();
        let frozen = self.def.frozen.unwrap_or(0);
        let mut updates: Vec<(usize, Option<Vec<BodyRef>>)> = Vec::new();
        for (i, f) in self
            .def
            .features
            .iter()
            .enumerate()
            .take(limit)
            .skip(frozen)
        {
            let FeatureKind::Joint(j) = &f.kind else {
                continue;
            };
            let Some(c) = j.component else {
                continue;
            };
            if self.component(c).is_none() {
                updates.push((i, None));
                continue;
            }
            let moving = self.joint_bodies_with(c, i, &owners, &lives);
            if moving != j.moving {
                updates.push((i, Some(moving)));
            }
        }
        let changed = !updates.is_empty();
        for (i, moving) in updates {
            if let FeatureKind::Joint(j) = &mut self.def.features[i].kind {
                match moving {
                    Some(m) => j.moving = m,
                    // Its component is gone: the bodies alone.
                    None => j.component = None,
                }
            }
        }
        changed
    }

    /// Adds a Canvas or Decal showing `bytes` (a PNG or JPEG file); the
    /// feature's `image` and `pixels` are set from them.
    pub fn add_image(
        &mut self,
        bytes: Vec<u8>,
        mut image: crate::feature::ImageFeature,
    ) -> Result<FeatureId, String> {
        let pixels =
            crate::blob::image_size(&bytes).ok_or_else(|| "not a PNG or JPEG image".to_string())?;
        image.pixels = [pixels.0, pixels.1];
        image.image =
            crate::blob::insert(&mut self.def.blobs, Blob::Image(std::sync::Arc::new(bytes)));
        Ok(self.add_feature(None, FeatureKind::Image(image)))
    }

    /// Adds a boolean between bodies.
    pub fn add_boolean(
        &mut self,
        target: BodyRef,
        tools: Vec<BodyRef>,
        operation: Operation,
        keep_tools: bool,
    ) -> FeatureId {
        self.add_feature(
            None,
            FeatureKind::Boolean(BooleanFeature {
                target,
                tools,
                operation,
                keep_tools,
            }),
        )
    }

    /// Adds a construction plane.
    pub fn add_plane(&mut self, plane: PlaneFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::Plane(plane))
    }

    /// Adds a primitive.
    pub fn add_primitive(&mut self, primitive: PrimitiveFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::Primitive(primitive))
    }

    /// Adds a transform or pattern.
    pub fn add_transform(&mut self, transform: TransformFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::Transform(transform))
    }

    /// Adds a Generate Face Groups feature on a mesh body.
    pub fn add_face_groups(&mut self, groups: crate::feature::FaceGroupsFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::FaceGroups(groups))
    }

    /// Adds a Reduce, Remesh or Smooth feature on a mesh body.
    pub fn add_mesh_edit(&mut self, edit: crate::feature::MeshEditFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::MeshEdit(edit))
    }

    /// Adds a Convert Mesh feature: a B-rep body made from a mesh body.
    pub fn add_convert_mesh(&mut self, convert: crate::feature::ConvertMeshFeature) -> FeatureId {
        self.add_feature(None, FeatureKind::ConvertMesh(convert))
    }

    /// Adds imported bodies as a feature.
    pub fn add_import(
        &mut self,
        source: &str,
        bodies: Vec<Body>,
        meshes: Vec<(String, cad_mesh::Mesh)>,
    ) -> FeatureId {
        let name = std::path::Path::new(source)
            .file_name()
            .and_then(|s| s.to_str())
            .map(str::to_string);
        // The blobs go in before the feature's undo snapshot is taken: an
        // undo leaves them unreferenced, and saving drops those.
        let brep = (!bodies.is_empty())
            .then(|| crate::blob::insert(&mut self.def.blobs, Blob::Brep(Arc::new(bodies))));
        let meshes = meshes
            .into_iter()
            .map(|(name, m)| ImportedMesh {
                name,
                blob: crate::blob::insert(&mut self.def.blobs, Blob::Mesh(Arc::new(m))),
            })
            .collect();
        self.add_feature(
            name.as_deref(),
            FeatureKind::Import(ImportFeature {
                source: source.into(),
                bodies: Vec::new(),
                brep,
                meshes,
                snapshot_ids: None,
            }),
        )
    }

    /// Edits a feature in place (one undo step).
    pub fn edit_feature<R>(
        &mut self,
        id: FeatureId,
        edit: impl FnOnce(&mut Feature) -> R,
    ) -> DocResult<R> {
        self.check_history_edit(id)?;
        let idx = self.def.index_of(id).ok_or(DocError::UnknownFeature(id))?;
        self.snapshot();
        Ok(edit(&mut self.def.features[idx]))
    }

    /// Changes a feature without recording an undo step, for previews that
    /// put it back afterwards (a motion study, the steps of a drive with
    /// contact, which record their one step first).
    pub fn edit_feature_no_snapshot<R>(
        &mut self,
        id: FeatureId,
        edit: impl FnOnce(&mut Feature) -> R,
    ) -> DocResult<R> {
        self.check_history_edit(id)?;
        let idx = self.def.index_of(id).ok_or(DocError::UnknownFeature(id))?;
        self.dirty = true;
        Ok(edit(&mut self.def.features[idx]))
    }

    /// Mutable access to a feature (one undo step).
    pub fn feature_mut(&mut self, id: FeatureId) -> DocResult<&mut Feature> {
        self.check_history_edit(id)?;
        let idx = self.def.index_of(id).ok_or(DocError::UnknownFeature(id))?;
        self.snapshot();
        Ok(&mut self.def.features[idx])
    }

    /// Mutable access to the sketch of a sketch feature (one undo step).
    pub fn sketch_mut(&mut self, id: FeatureId) -> DocResult<&mut Sketch> {
        let f = self.feature_mut(id)?;
        match &mut f.kind {
            FeatureKind::Sketch(s) => Ok(&mut s.sketch),
            _ => Err(DocError::WrongKind(id, "sketch")),
        }
    }

    /// Mutable access to a sketch without recording an undo step, for
    /// interactive edits (dragging) that follow an explicit snapshot.
    pub fn sketch_mut_no_snapshot(&mut self, id: FeatureId) -> DocResult<&mut Sketch> {
        let idx = self.def.index_of(id).ok_or(DocError::UnknownFeature(id))?;
        self.dirty = true;
        match &mut self.def.features[idx].kind {
            FeatureKind::Sketch(s) => Ok(&mut s.sketch),
            _ => Err(DocError::WrongKind(id, "sketch")),
        }
    }

    /// Edits the sketch of a sketch feature (one undo step).
    pub fn edit_sketch<R>(
        &mut self,
        id: FeatureId,
        edit: impl FnOnce(&mut Sketch) -> R,
    ) -> DocResult<R> {
        let s = self.sketch_mut(id)?;
        Ok(edit(s))
    }

    /// Sketch definition of a sketch feature.
    pub fn sketch(&self, id: FeatureId) -> DocResult<&SketchFeature> {
        match &self.feature(id).ok_or(DocError::UnknownFeature(id))?.kind {
            FeatureKind::Sketch(s) => Ok(s),
            _ => Err(DocError::WrongKind(id, "sketch")),
        }
    }

    /// Drives a dimensional constraint by an expression (empty expression
    /// removes the link and keeps the current value). A driven dimension
    /// measures the geometry and takes no expression.
    pub fn set_dimension_expression(
        &mut self,
        sketch: FeatureId,
        constraint: ConstraintId,
        expression: &str,
    ) -> DocResult<()> {
        if !expression.trim().is_empty() {
            crate::expr::Expr::parse(expression)?;
            let driven = self
                .sketch(sketch)?
                .sketch
                .constraints
                .get(&constraint)
                .is_some_and(|c| c.is_driven_dimension());
            if driven {
                return Err(DocError::BadDimension(format!(
                    "dimension {} is driven (it measures the geometry); make it driving first",
                    constraint.0
                )));
            }
        }
        let f = self.feature_mut(sketch)?;
        let FeatureKind::Sketch(s) = &mut f.kind else {
            return Err(DocError::WrongKind(sketch, "sketch"));
        };
        s.dimension_expressions.retain(|(c, _)| *c != constraint);
        if !expression.trim().is_empty() {
            s.dimension_expressions
                .push((constraint, expression.trim().to_string()));
        }
        Ok(())
    }

    /// Places a dimension's label at `offset` from the dimension's anchor
    /// (see [`SketchFeature::dimension_labels`]); `None` goes back to the
    /// automatic placement. One undo step. Only the display changes: the
    /// sketch is not solved again.
    pub fn set_dimension_label(
        &mut self,
        sketch: FeatureId,
        constraint: ConstraintId,
        offset: Option<Vec2>,
    ) -> DocResult<()> {
        match self.sketch(sketch)?.sketch.constraints.get(&constraint) {
            Some(c) if c.kind.is_dimension() => {}
            Some(_) => {
                return Err(DocError::BadDimension(format!(
                    "constraint {} is not a dimension",
                    constraint.0
                )));
            }
            None => {
                return Err(DocError::BadDimension(format!(
                    "constraint {} does not exist in the sketch",
                    constraint.0
                )));
            }
        }
        if offset.is_some_and(|o| !o.is_finite() || o.length() > MAX_LABEL_OFFSET) {
            return Err(DocError::BadDimension(format!(
                "a label offset must be finite and below {MAX_LABEL_OFFSET:e} mm"
            )));
        }
        let f = self.feature_mut(sketch)?;
        let FeatureKind::Sketch(s) = &mut f.kind else {
            return Err(DocError::WrongKind(sketch, "sketch"));
        };
        s.dimension_labels.retain(|(c, _)| *c != constraint);
        if let Some(o) = offset {
            s.dimension_labels.push((constraint, o));
        }
        Ok(())
    }

    /// Edits a sketch feature (sketch, dimension expressions, projections)
    /// as one undo step.
    pub fn edit_sketch_feature<R>(
        &mut self,
        id: FeatureId,
        edit: impl FnOnce(&mut SketchFeature) -> R,
    ) -> DocResult<R> {
        let f = self.feature_mut(id)?;
        let FeatureKind::Sketch(s) = &mut f.kind else {
            return Err(DocError::WrongKind(id, "sketch"));
        };
        Ok(edit(s))
    }

    /// Renames a feature.
    pub fn rename_feature(&mut self, id: FeatureId, name: &str) -> DocResult<()> {
        self.edit_feature(id, |f| f.name = name.to_string())
    }

    /// Suppresses or unsuppresses a feature.
    pub fn set_suppressed(&mut self, id: FeatureId, suppressed: bool) -> DocResult<()> {
        self.edit_feature(id, |f| f.suppressed = suppressed)
    }

    /// Deletes a feature.
    pub fn delete_feature(&mut self, id: FeatureId) -> DocResult<()> {
        self.check_history_edit(id)?;
        let idx = self.def.index_of(id).ok_or(DocError::UnknownFeature(id))?;
        self.snapshot();
        self.def.features.remove(idx);
        if let Some(n) = self.def.rollback
            && idx < n
        {
            self.def.rollback = Some(n - 1);
        }
        self.def.body_names.retain(|b, _| b.feature != id);
        self.def.hidden_bodies.retain(|b| b.feature != id);
        self.def.hidden_features.retain(|f| *f != id);
        Ok(())
    }

    /// Moves a feature to a new timeline index.
    pub fn move_feature(&mut self, id: FeatureId, to: usize) -> DocResult<()> {
        self.check_history_edit(id)?;
        if !self.modeling_mode().is_parametric() {
            return Err(DocError::Invalid(
                "Resume parametric modeling before reordering history".into(),
            ));
        }
        let idx = self.def.index_of(id).ok_or(DocError::UnknownFeature(id))?;
        if to >= self.def.features.len() {
            return Err(DocError::BadPosition(to));
        }
        self.snapshot();
        let f = self.def.features.remove(idx);
        self.def.features.insert(to, f);
        Ok(())
    }

    /// Sets the rollback marker (`None` = end of timeline).
    pub fn set_rollback(&mut self, count: Option<usize>) -> DocResult<()> {
        if !self.modeling_mode().is_parametric() {
            return Err(DocError::Invalid(
                "Resume parametric modeling before rolling history".into(),
            ));
        }
        if let Some(n) = count
            && n > self.def.features.len()
        {
            return Err(DocError::BadPosition(n));
        }
        self.snapshot();
        self.def.rollback = count.filter(|&n| n < self.def.features.len());
        Ok(())
    }

    /// Renames a body.
    pub fn rename_body(&mut self, id: BodyId, name: &str) {
        self.snapshot();
        self.def.body_names.insert(id, name.to_string());
    }

    /// A material by key or name: the design's own first, then the
    /// library's.
    pub fn find_material(&self, key: &str) -> Option<crate::material::Material> {
        let k = key.trim();
        self.def
            .materials
            .iter()
            .find(|m| m.key == k || m.name.eq_ignore_ascii_case(k))
            .cloned()
            .or_else(|| crate::material::find(k).cloned())
    }

    /// The materials defined in this design.
    pub fn custom_materials(&self) -> &[crate::material::Material] {
        &self.def.materials
    }

    /// Adds or replaces (same key) a material of this design; one undo step.
    pub fn define_material(&mut self, m: crate::material::Material) {
        self.snapshot();
        match self.def.materials.iter_mut().find(|x| x.key == m.key) {
            Some(slot) => *slot = m,
            None => self.def.materials.push(m),
        }
    }

    /// The material key assigned to a body, if any.
    pub fn assigned_material(&self, id: BodyId) -> Option<&str> {
        self.def.body_materials.get(&id).map(String::as_str)
    }

    /// The physical material of a body (Steel when none is assigned or the
    /// assigned one is unknown).
    pub fn body_material(&self, id: BodyId) -> crate::material::Material {
        self.assigned_material(id)
            .and_then(|k| self.find_material(k))
            .or_else(|| crate::material::find(crate::material::DEFAULT_MATERIAL).cloned())
            .expect("the default material is in the library")
    }

    /// Assigns a physical material (`None`: back to the default) to bodies;
    /// one undo step.
    pub fn set_body_material(&mut self, ids: &[BodyId], key: Option<&str>) {
        self.snapshot();
        for id in ids {
            match key {
                Some(k) => {
                    self.def.body_materials.insert(*id, k.to_string());
                }
                None => {
                    self.def.body_materials.remove(id);
                }
            }
        }
    }

    /// The appearance key overriding a body's material, if any.
    pub fn assigned_appearance(&self, id: BodyId) -> Option<&str> {
        self.def.body_appearances.get(&id).map(String::as_str)
    }

    /// How a body is drawn: its appearance override, else its assigned
    /// material's appearance; `None` for a body with neither (the default
    /// look).
    pub fn body_appearance(&self, id: BodyId) -> Option<crate::material::Appearance> {
        if let Some(k) = self.assigned_appearance(id) {
            return self
                .def
                .materials
                .iter()
                .find(|m| m.key == k)
                .map(|m| m.appearance)
                .or_else(|| crate::material::find_appearance(k));
        }
        self.assigned_material(id)
            .and_then(|k| self.find_material(k))
            .map(|m| m.appearance)
    }

    /// Sets (or clears) the appearance override of bodies; one undo step.
    pub fn set_body_appearance(&mut self, ids: &[BodyId], key: Option<&str>) {
        self.snapshot();
        for id in ids {
            match key {
                Some(k) => {
                    self.def.body_appearances.insert(*id, k.to_string());
                }
                None => {
                    self.def.body_appearances.remove(id);
                }
            }
        }
    }

    /// The Analysis folder.
    pub fn analyses(&self) -> &[crate::analysis::Analysis] {
        &self.def.analyses
    }

    /// An analysis.
    pub fn analysis(&self, id: crate::analysis::AnalysisId) -> Option<&crate::analysis::Analysis> {
        self.def.analyses.iter().find(|a| a.id == id)
    }

    /// Adds an analysis named after its kind ("Zebra1", …); one undo step.
    pub fn add_analysis(
        &mut self,
        kind: crate::analysis::AnalysisKind,
        bodies: Vec<BodyId>,
    ) -> crate::analysis::AnalysisId {
        self.snapshot();
        let id = crate::analysis::AnalysisId(self.def.next_analysis.max(1));
        self.def.next_analysis = id.0 + 1;
        let title = kind.title().replace(' ', "");
        let n = (1..)
            .find(|n| {
                let name = format!("{title}{n}");
                !self.def.analyses.iter().any(|a| a.name == name)
            })
            .unwrap_or(1);
        self.def.analyses.push(crate::analysis::Analysis {
            id,
            name: format!("{title}{n}"),
            visible: true,
            bodies,
            kind,
        });
        id
    }

    /// Changes an analysis (one undo step).
    pub fn edit_analysis(
        &mut self,
        id: crate::analysis::AnalysisId,
        edit: impl FnOnce(&mut crate::analysis::Analysis),
    ) -> DocResult<()> {
        let i = self
            .def
            .analyses
            .iter()
            .position(|a| a.id == id)
            .ok_or_else(|| DocError::BadDimension(format!("no analysis {}", id.0)))?;
        self.snapshot();
        edit(&mut self.def.analyses[i]);
        Ok(())
    }

    /// Deletes an analysis (one undo step).
    pub fn remove_analysis(&mut self, id: crate::analysis::AnalysisId) -> DocResult<()> {
        if !self.def.analyses.iter().any(|a| a.id == id) {
            return Err(DocError::BadDimension(format!("no analysis {}", id.0)));
        }
        self.snapshot();
        self.def.analyses.retain(|a| a.id != id);
        Ok(())
    }

    /// Shows or hides an analysis: display state, no undo step (like a
    /// body's light bulb).
    pub fn set_analysis_visible(&mut self, id: crate::analysis::AnalysisId, visible: bool) {
        if let Some(a) = self.def.analyses.iter_mut().find(|a| a.id == id) {
            a.visible = visible;
        }
    }

    /// Hides or shows a body: its light bulb (does not affect regeneration
    /// and takes no undo step). A light bulb is display state, not history:
    /// the definitions kept for undo and redo get the same bulb, so undoing
    /// or redoing an edit never hides a body the user showed (or shows one
    /// the user hid) since.
    pub fn set_body_hidden(&mut self, id: BodyId, hidden: bool) {
        let set = |def: &mut DocumentDef| {
            def.hidden_bodies.retain(|b| *b != id);
            if hidden {
                def.hidden_bodies.push(id);
            }
        };
        set(&mut self.def);
        self.undo
            .iter_mut()
            .chain(self.redo.iter_mut())
            .for_each(set);
    }

    /// Shows or hides a sketch or construction plane (its light bulb). This
    /// is display state: it does not affect regeneration and, like
    /// [`Document::set_body_hidden`], takes no undo step and holds for the
    /// whole undo history (each kept definition that has the feature gets
    /// the bulb).
    pub fn set_feature_hidden(&mut self, id: FeatureId, hidden: bool) -> DocResult<()> {
        self.set_feature_hidden_now(id, hidden)?;
        for def in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            if def.feature(id).is_some() {
                set_hidden_feature(def, id, hidden);
            }
        }
        Ok(())
    }

    /// [`Document::set_feature_hidden`] for the current definition only: a
    /// command that hides a sketch as part of its own step (Auto hide sketch
    /// on feature creation), which undoing that command shows again.
    pub fn set_feature_hidden_now(&mut self, id: FeatureId, hidden: bool) -> DocResult<()> {
        let feature = self.def.feature(id).ok_or(DocError::UnknownFeature(id))?;
        if !feature.has_visibility() {
            return Err(DocError::WrongKind(id, "sketch or construction plane"));
        }
        set_hidden_feature(&mut self.def, id, hidden);
        Ok(())
    }

    /// Sets the document name.
    pub fn set_name(&mut self, name: &str) {
        self.def.name = name.to_string();
    }
}

/// Puts `id` into (or takes it out of) the sorted hidden features of `def`.
fn set_hidden_feature(def: &mut DocumentDef, id: FeatureId, hidden: bool) {
    let at = def.hidden_features.binary_search(&id);
    match (at, hidden) {
        (Err(i), true) => def.hidden_features.insert(i, id),
        (Ok(i), false) => {
            def.hidden_features.remove(i);
        }
        _ => {}
    }
}

/// Mutable references to every expression string of a feature.
fn feature_expressions_mut(f: &mut Feature) -> Vec<&mut String> {
    match &mut f.kind {
        FeatureKind::Sketch(s) => s
            .dimension_expressions
            .iter_mut()
            .map(|(_, e)| e)
            .chain(s.text_expressions.iter_mut().map(|(_, e)| e))
            .chain(s.pattern_expressions.iter_mut().map(|(_, _, e)| e))
            .collect(),
        FeatureKind::Extrude(e) => vec![&mut e.distance],
        FeatureKind::Revolve(r) => vec![&mut r.angle],
        FeatureKind::Surface(sf) => sf.expressions_mut(),
        FeatureKind::Blend(b) => b.expressions_mut(),
        FeatureKind::FaceEdit(fe) => fe.expressions_mut(),
        FeatureKind::SurfaceEdit(se) => se.expressions_mut(),
        FeatureKind::Image(im) => im.expressions_mut(),
        FeatureKind::Joint(j) => j.expressions_mut(),
        FeatureKind::JointOrigin(o) => vec![&mut o.offset, &mut o.angle],
        FeatureKind::RigidGroup(_) | FeatureKind::Form(_) => vec![],
        FeatureKind::Hole(h) => h.expressions_mut(),
        FeatureKind::Thread(t) => std::iter::once(&mut t.offset)
            .chain(t.length.as_mut())
            .collect(),
        FeatureKind::Thin(t) => std::iter::once(&mut t.thickness)
            .chain(t.depth.as_mut())
            .collect(),
        FeatureKind::BoundaryFill(_) => vec![],
        FeatureKind::Generative(g) => g.expressions_mut(),
        FeatureKind::Boolean(_)
        | FeatureKind::Import(_)
        | FeatureKind::ConvertMesh(_)
        | FeatureKind::FaceGroups(_)
        | FeatureKind::MeshEdit(_) => vec![],
        FeatureKind::Plane(p) => p.expressions_mut(),
        FeatureKind::Axis(_) => vec![],
        FeatureKind::Point(crate::feature::PointFeature::AlongPath { distance, .. }) => {
            vec![distance]
        }
        FeatureKind::Point(_) => vec![],
        FeatureKind::Primitive(p) => p.expressions_mut(),
        FeatureKind::Transform(t) => match t {
            TransformFeature::Move { angle, .. } => vec![angle],
            TransformFeature::Scale { factor, .. } => vec![factor],
            TransformFeature::Split { offset, angle, .. } => {
                offset.iter_mut().chain(angle.iter_mut()).collect()
            }
            TransformFeature::Align { .. } => vec![],
            TransformFeature::Deform { deformation, .. } => deformation.expressions_mut(),
            TransformFeature::PatternPath { count, spacing, .. } => vec![count, spacing],
            TransformFeature::PatternVariable {
                count,
                translation,
                angle,
                scale,
                ..
            } => {
                let mut v = vec![count, angle, scale];
                v.extend(translation.iter_mut());
                v
            }
            TransformFeature::Mirror { .. } => vec![],
            TransformFeature::PatternLinear { spacing, count, .. } => vec![spacing, count],
            TransformFeature::PatternCircular {
                count, total_angle, ..
            } => vec![count, total_angle],
        },
    }
}

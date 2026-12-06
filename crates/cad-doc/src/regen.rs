//! Incremental regeneration of the feature timeline.
//!
//! Each feature's inputs are summarised by a signature: a hash of its
//! definition, of the values of the parameters it references and of the
//! *stamps* of the features it depends on (a stamp is a unique number
//! assigned whenever a result is computed, so a reused cached result keeps
//! its stamp and everything downstream stays cached). Features whose
//! signature matches the cached one are not recomputed.
//!
//! Dependencies are derived from the definitions: explicit feature
//! references (sketches, planes) plus, for every referenced body, the feature
//! that created it and every later feature that may have modified it.
//! Features at the same depth of the dependency graph are evaluated in
//! parallel. Body state along the timeline is kept as deltas (created,
//! modified, consumed bodies per feature) and folded on demand.

use crate::document::DocumentDef;
use crate::expr::{Expr, Unit, Value};
use crate::feature::ProjectionSource;
use crate::feature::{BlendFeature, CurveSelection, SurfaceFeature};
use crate::feature::{
    BodyId, BodyRef, BooleanFeature, Direction, ExtrudeFeature, Feature, FeatureId, FeatureKind,
    GeomRef, Operation, PlaneRef, PrimitiveFeature, ProfileSelector, RevolveFeature, SketchFeature,
    TransformFeature,
};
use crate::project::Projected;
use cad_brep::section::SectionCurve;
use cad_brep::{Body, TopoName};
use cad_geom::Surface;
use cad_math::{Frame, Plane, Point3, Tolerance, Transform, Vec3};
use cad_model::{BoolOp, ExtrudeParams, RevolveParams};
use cad_sketch::{Profile, Sketch, SolveResult, SolveStatus};
use indexmap::IndexMap;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Wall-clock stopwatch that degrades to zero on targets without a
/// monotonic clock (the browser).
#[derive(Clone, Copy)]
struct Stopwatch {
    #[cfg(not(target_arch = "wasm32"))]
    start: std::time::Instant,
}

impl Stopwatch {
    fn start() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            start: std::time::Instant::now(),
        }
    }

    fn elapsed_ms(&self) -> f64 {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.start.elapsed().as_secs_f64() * 1e3
        }
        #[cfg(target_arch = "wasm32")]
        {
            0.0
        }
    }
}

/// Status of a feature after regeneration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FeatureStatus {
    /// Computed without problems.
    Ok,
    /// Computed, but with warnings (e.g. an under-constrained sketch that
    /// still solved, or a hinted reference that had to be re-resolved).
    Warning,
    /// Failed; bodies pass through unchanged.
    Error,
    /// Skipped because suppressed.
    Suppressed,
    /// Not evaluated because it lies after the rollback marker.
    RolledBack,
}

use serde::{Deserialize, Serialize};

mod check;
mod construct;
mod generative;
pub use check::BodyCheck;
pub(crate) use generative::{Inputs as GenerativeInputs, OutcomeMemo, remember, setup_or_message};
mod legacy;

/// A sketch after expression evaluation and solving, placed in space.
#[derive(Clone, Debug)]
pub struct SolvedSketch {
    /// The solved sketch (positions updated).
    pub sketch: Sketch,
    /// Placement: sketch `x`/`y` map to `frame.x`/`frame.y`.
    pub frame: Frame,
    /// Closed profiles, largest first (shared: a drag preview keeps the
    /// last ones, see [`preview_sketch`]).
    pub profiles: Arc<Vec<Profile>>,
    /// Solver outcome.
    pub solve: SolveResult,
}

/// Result of evaluating one feature.
#[derive(Clone, Debug)]
pub struct FeatureResult {
    /// Feature.
    pub feature: FeatureId,
    /// Status.
    pub status: FeatureStatus,
    /// Error and warning messages.
    pub messages: Vec<String>,
    /// Solved sketch (sketch features).
    pub sketch: Option<Arc<SolvedSketch>>,
    /// Construction plane (plane features) or the sketch plane.
    pub plane: Option<Frame>,
    /// Construction axis (axis features): its displayed segment.
    pub axis: Option<[Point3; 2]>,
    /// Construction point (point features).
    pub point: Option<Point3>,
    /// Named results of a study (a generative outcome's mass, stress, ...).
    pub metrics: Vec<(String, f64)>,
    /// Lines drawn over the model (a cosmetic thread's helix).
    pub decor: Vec<Vec<Point3>>,
    /// Bodies created by the feature.
    pub created: Vec<(BodyId, Arc<Body>)>,
    /// Bodies modified in place.
    pub modified: Vec<(BodyId, Arc<Body>)>,
    /// Bodies consumed (removed from the model).
    pub consumed: Vec<BodyId>,
    /// What the checks after the evaluation found on the bodies created and
    /// modified (B-rep bodies of the features that are checked: see
    /// [`BodyCheck`]). A feature that failed its checks keeps them here,
    /// without the bodies.
    pub checks: Vec<(BodyId, Arc<BodyCheck>)>,
    /// Clears the prior solid state before applying this replacement snapshot.
    pub replaces_model: bool,
    /// Unique stamp of this computation.
    pub stamp: u64,
    /// Wall-clock time of the evaluation in milliseconds.
    pub elapsed_ms: f64,
}

impl FeatureResult {
    fn skipped(feature: FeatureId, status: FeatureStatus, stamp: u64) -> Self {
        Self {
            feature,
            status,
            messages: vec![],
            sketch: None,
            plane: None,
            axis: None,
            point: None,
            metrics: vec![],
            decor: vec![],
            created: vec![],
            modified: vec![],
            consumed: vec![],
            checks: vec![],
            replaces_model: false,
            stamp,
            elapsed_ms: 0.0,
        }
    }

    /// The body as left by this feature, if the feature created or
    /// modified it (`Some(None)` when it consumed it).
    pub fn body_after(&self, id: BodyId) -> Option<Option<&Arc<Body>>> {
        if self.consumed.contains(&id) {
            return Some(None);
        }
        self.modified
            .iter()
            .chain(self.created.iter())
            .find(|(b, _)| *b == id)
            .map(|(_, body)| Some(body))
    }

    /// Does the feature touch the body?
    pub fn touches(&self, id: BodyId) -> bool {
        self.body_after(id).is_some()
    }
}

/// Summary of a regeneration run.
#[derive(Clone, Debug, Default)]
pub struct RegenReport {
    /// Features that were (re)computed.
    pub evaluated: Vec<FeatureId>,
    /// Features whose cached result was reused.
    pub reused: Vec<FeatureId>,
    /// Features that failed, with their first message.
    pub failed: Vec<(FeatureId, String)>,
    /// Parameter evaluation errors.
    pub parameter_errors: Vec<(String, String)>,
    /// Total wall-clock time in milliseconds.
    pub elapsed_ms: f64,
    /// Number of dependency levels evaluated.
    pub levels: usize,
}

/// Cache entry.
#[derive(Clone, Debug)]
pub struct CacheEntry {
    /// Input signature the result was computed for.
    pub signature: u64,
    /// The result.
    pub result: Arc<FeatureResult>,
}

/// Regeneration state kept by the document between runs.
#[derive(Debug, Default)]
pub struct RegenState {
    /// Cached results by feature.
    pub cache: HashMap<FeatureId, CacheEntry>,
    /// Next stamp to hand out.
    pub next_stamp: u64,
    /// What each sketch's profile extraction keeps between runs (the
    /// curve-pair intersections), so an edit of a large sketch only
    /// intersects what it changed. Speed only: results never depend on it.
    pub profile_memos: std::sync::Mutex<HashMap<FeatureId, cad_sketch::ProfileMemo>>,
    /// The last generative outcomes by their setup (designed by the
    /// regeneration, or on another thread and handed over through
    /// `Document::remember_generative`). Speed only: an outcome is the one
    /// its setup gives.
    pub outcomes: OutcomeMemo,
}

/// Evaluation context shared by the evaluators of one run.
struct Ctx<'a> {
    def: &'a DocumentDef,
    /// Active features (not suppressed, before the rollback marker) in
    /// timeline order, with their index in `def.features`.
    active: &'a [usize],
    /// Results of already evaluated features (earlier levels).
    results: &'a HashMap<FeatureId, Arc<FeatureResult>>,
    params: &'a HashMap<String, Value>,
    tol: Tolerance,
    profile_memos: &'a std::sync::Mutex<HashMap<FeatureId, cad_sketch::ProfileMemo>>,
    /// Generative outcomes by setup ([`RegenState::outcomes`]).
    outcomes: &'a OutcomeMemo,
    /// A drag preview: sketches keep the profiles of their last result.
    preview: bool,
}

/// Error during feature evaluation.
#[derive(Debug, Clone)]
struct EvalError(String);

impl<T: std::fmt::Display> From<T> for EvalError {
    fn from(e: T) -> Self {
        EvalError(e.to_string())
    }
}

type EvalResult<T> = Result<T, EvalError>;

/// Output of one evaluator.
#[derive(Default)]
struct Output {
    messages: Vec<String>,
    warning: bool,
    sketch: Option<Arc<SolvedSketch>>,
    plane: Option<Frame>,
    axis: Option<[Point3; 2]>,
    point: Option<Point3>,
    metrics: Vec<(String, f64)>,
    decor: Vec<Vec<Point3>>,
    created: Vec<Body>,
    modified: Vec<(BodyId, Body)>,
    consumed: Vec<BodyId>,
    /// What the operation promises about the volumes it produced.
    promises: Vec<check::Promise>,
}

impl Ctx<'_> {
    fn feature(&self, id: FeatureId) -> Option<&Feature> {
        self.def.features.iter().find(|f| f.id == id)
    }

    fn eval_value(&self, expression: &str) -> EvalResult<Value> {
        let env = |n: &str| self.params.get(n).copied();
        crate::expr::eval_expr(expression, &env)
            .map_err(|e| EvalError(format!("'{expression}': {e}")))
    }

    /// Evaluates with extra plain-number variables (a pattern's `i`, `n`).
    fn eval_value_with(&self, expression: &str, extra: &[(&str, f64)]) -> EvalResult<Value> {
        let env = |n: &str| {
            extra
                .iter()
                .find(|(k, _)| *k == n)
                .map(|(_, v)| Value::number(*v))
                .or_else(|| self.params.get(n).copied())
        };
        crate::expr::eval_expr(expression, &env)
            .map_err(|e| EvalError(format!("'{expression}': {e}")))
    }

    /// Length in millimetres (plain numbers are millimetres).
    fn eval_length(&self, expression: &str) -> EvalResult<f64> {
        let v = self.eval_value(expression)?;
        match v.unit {
            Unit::Length | Unit::None => Ok(v.value),
            Unit::Angle => Err(EvalError(format!(
                "'{expression}' is an angle, expected a length"
            ))),
        }
    }

    /// Angle in radians (plain numbers are degrees).
    fn eval_angle(&self, expression: &str) -> EvalResult<f64> {
        let v = self.eval_value(expression)?;
        match v.unit {
            Unit::Angle => Ok(v.value),
            Unit::None => Ok(v.value.to_radians()),
            Unit::Length => Err(EvalError(format!(
                "'{expression}' is a length, expected an angle"
            ))),
        }
    }

    /// Dimensionless count.
    fn eval_count(&self, expression: &str) -> EvalResult<usize> {
        let v = self.eval_value(expression)?;
        if v.unit != Unit::None {
            return Err(EvalError(format!("'{expression}' must be a plain number")));
        }
        if !v.value.is_finite() || v.value < 1.0 {
            return Err(EvalError(format!("'{expression}' must be at least 1")));
        }
        Ok(v.value.round() as usize)
    }

    /// Result of a feature this one depends on.
    fn dep(&self, id: FeatureId) -> EvalResult<&Arc<FeatureResult>> {
        match self.results.get(&id) {
            Some(r) if r.status == FeatureStatus::Error => {
                Err(EvalError(format!("{} failed", self.name(id))))
            }
            Some(r) => Ok(r),
            None => match self.feature(id) {
                None => Err(EvalError(format!(
                    "referenced feature {} does not exist",
                    id.0
                ))),
                Some(f) if f.suppressed => Err(EvalError(format!("{} is suppressed", f.name))),
                Some(f) => Err(EvalError(format!(
                    "{} is not available (rolled back or later in the timeline)",
                    f.name
                ))),
            },
        }
    }

    fn name(&self, id: FeatureId) -> String {
        self.feature(id)
            .map(|f| f.name.clone())
            .unwrap_or_else(|| format!("feature {}", id.0))
    }

    /// The body as it exists just before feature at active position `pos`.
    fn body_before(&self, pos: usize, id: BodyId) -> EvalResult<Arc<Body>> {
        for &fi in self.active[..pos].iter().rev() {
            let f = &self.def.features[fi];
            if let Some(r) = self.results.get(&f.id) {
                match r.body_after(id) {
                    Some(Some(b)) => return Ok(b.clone()),
                    Some(None) => {
                        return Err(EvalError(format!(
                            "{} was consumed by {}",
                            self.body_name(id),
                            f.name
                        )));
                    }
                    None => {}
                }
                if r.replaces_model {
                    break;
                }
            }
        }
        Err(EvalError(format!(
            "{} does not exist at this point of the timeline",
            self.body_name(id)
        )))
    }

    fn body_name(&self, id: BodyId) -> String {
        self.def.body_name(id)
    }

    /// What the checks found on `body` when the feature that made it ran
    /// (`None` when that feature is not checked).
    fn stored_check(&self, body: &Arc<Body>) -> Option<Arc<BodyCheck>> {
        self.results.values().find_map(|r| {
            let (id, _) = r
                .created
                .iter()
                .chain(&r.modified)
                .find(|(_, b)| Arc::ptr_eq(b, body))?;
            r.checks
                .iter()
                .find(|(c, _)| c == id)
                .map(|(_, c)| c.clone())
        })
    }

    /// All live bodies just before active position `pos`.
    fn bodies_before(&self, pos: usize) -> IndexMap<BodyId, Arc<Body>> {
        let mut out = IndexMap::new();
        for &fi in &self.active[..pos] {
            let f = &self.def.features[fi];
            if let Some(r) = self.results.get(&f.id) {
                apply_delta(&mut out, r);
            }
        }
        out
    }

    /// Projects the source of a sketch projection into the sketch frame.
    /// The warning tells when a lost name was re-resolved from its hint.
    /// Intersect sources are best resolved together with the sketch's
    /// other ones, see [`Ctx::intersections`].
    fn project(
        &self,
        pos: usize,
        source: &ProjectionSource,
        frame: &Frame,
    ) -> EvalResult<(Projected, Option<String>)> {
        match source {
            ProjectionSource::Edge { body, name, hint } => {
                let b = self.body_before(pos, body.0)?;
                let (eid, warning) = match self.edge_named(pos, &b, *name) {
                    Some(e) => (e, None),
                    None => {
                        let h = hint.ok_or_else(|| {
                            EvalError("projected edge lost (no geometric hint)".into())
                        })?;
                        let e = nearest_edge(&b, h, &self.tol).ok_or_else(|| {
                            EvalError("projected edge lost: nothing matches its hint".into())
                        })?;
                        (
                            e,
                            Some("projected edge re-resolved from its geometric hint".to_string()),
                        )
                    }
                };
                let e = b
                    .edges
                    .get(eid)
                    .ok_or_else(|| EvalError("invalid edge".into()))?;
                let closed = e.start == e.end && !e.degenerate;
                Ok((
                    crate::project::project_curve(&e.curve, e.interval, closed, frame, &self.tol),
                    warning,
                ))
            }
            ProjectionSource::Vertex { body, name, hint } => {
                let b = self.body_before(pos, body.0)?;
                let (vid, warning) = match b.vertex_by_name(*name) {
                    Some(v) => (v, None),
                    None => {
                        let h = hint.ok_or_else(|| {
                            EvalError("projected vertex lost (no geometric hint)".into())
                        })?;
                        let v = nearest_vertex(&b, h, &self.tol).ok_or_else(|| {
                            EvalError("projected vertex lost: nothing matches its hint".into())
                        })?;
                        (
                            v,
                            Some(
                                "projected vertex re-resolved from its geometric hint".to_string(),
                            ),
                        )
                    }
                };
                let v = b
                    .vertices
                    .get(vid)
                    .ok_or_else(|| EvalError("invalid vertex".into()))?;
                Ok((
                    Projected::Point(crate::project::project_point(v.point, frame)),
                    warning,
                ))
            }
            ProjectionSource::SketchEntity { sketch, entity } => {
                let r = self.dep(*sketch)?;
                let solved = r
                    .sketch
                    .as_ref()
                    .ok_or_else(|| EvalError(format!("{} is not a sketch", self.name(*sketch))))?;
                let shape =
                    crate::project::project_sketch_entity(solved, *entity, frame, &self.tol)
                        .ok_or_else(|| {
                            EvalError(format!(
                                "projected entity {} no longer exists in {}",
                                entity.0,
                                self.name(*sketch)
                            ))
                        })?;
                Ok((shape, None))
            }
            ProjectionSource::Intersect { .. } => self
                .intersections(pos, &[source], frame)
                .pop()
                .flatten()
                .unwrap_or_else(|| Err(EvalError("not an intersection".into()))),
        }
    }

    /// Resolves the Intersect projections among `sources` (the entries of
    /// other kinds come back as `None`). Each body is sectioned once by the
    /// sketch plane, as it is before the sketch, and its curves are shared
    /// out: a projection looks for the curves on its face (or, when the
    /// face is gone, near its hint, with a warning), equal projections (a
    /// body intersected twice) get the same curve, and different ones on a
    /// face get different curves, closest pairs first, so they keep apart
    /// however far the model moves them.
    fn intersections(
        &self,
        pos: usize,
        sources: &[&ProjectionSource],
        frame: &Frame,
    ) -> Vec<Option<EvalResult<(Projected, Option<String>)>>> {
        let mut out: Vec<Option<EvalResult<(Projected, Option<String>)>>> =
            (0..sources.len()).map(|_| None).collect();
        // (source index, body, face, hint)
        let records: Vec<(usize, BodyId, Option<TopoName>, Option<Point3>)> = sources
            .iter()
            .enumerate()
            .filter_map(|(i, src)| match src {
                ProjectionSource::Intersect { body, face, hint } => Some((i, body.0, *face, *hint)),
                _ => None,
            })
            .collect();
        let mut bodies: Vec<BodyId> = Vec::new();
        for r in &records {
            if !bodies.contains(&r.1) {
                bodies.push(r.1);
            }
        }
        for body in bodies {
            let mine: Vec<&(usize, BodyId, Option<TopoName>, Option<Point3>)> =
                records.iter().filter(|r| r.1 == body).collect();
            let b = match self.body_before(pos, body) {
                Ok(b) => b,
                Err(e) => {
                    for r in mine {
                        out[r.0] = Some(Err(e.clone()));
                    }
                    continue;
                }
            };
            let curves = cad_brep::section(&b, &frame.plane(), &self.tol);
            // Equal records make one request.
            let mut requests: Vec<(Option<TopoName>, Option<Point3>)> = Vec::new();
            let request_of: Vec<usize> = mine
                .iter()
                .map(|r| {
                    let key = (r.2, r.3);
                    match requests.iter().position(|q| *q == key) {
                        Some(q) => q,
                        None => {
                            requests.push(key);
                            requests.len() - 1
                        }
                    }
                })
                .collect();
            let candidates: Vec<EvalResult<(Vec<usize>, bool)>> = requests
                .iter()
                .map(|(face, hint)| section_candidates(&b, &curves, *face, *hint, &self.tol))
                .collect();
            let chosen = share_out(&curves, &requests, &candidates);
            for (r, q) in mine.iter().zip(&request_of) {
                out[r.0] = Some(match (&candidates[*q], chosen[*q]) {
                    (Ok((_, by_hint)), Some(i)) => {
                        let c = &curves[i];
                        Ok((
                            crate::project::project_curve(
                                &c.curve, c.interval, c.closed, frame, &self.tol,
                            ),
                            by_hint.then(|| {
                                "intersection curve re-resolved from its geometric hint".to_string()
                            }),
                        ))
                    }
                    (Err(e), _) => Err(e.clone()),
                    (Ok(_), None) => Err(EvalError("no section curve is left for it".into())),
                });
            }
        }
        out
    }

    /// Resolves a plane reference to a frame. Returns a warning message
    /// when the reference had to be re-resolved from its geometric hint.
    fn plane(&self, pos: usize, p: &PlaneRef) -> EvalResult<(Frame, Option<String>)> {
        match p {
            PlaneRef::XY => Ok((world_plane(0), None)),
            PlaneRef::YZ => Ok((world_plane(1), None)),
            PlaneRef::ZX => Ok((world_plane(2), None)),
            PlaneRef::Plane(f) => {
                let r = self.dep(*f)?;
                r.plane
                    .map(|fr| (fr, None))
                    .ok_or_else(|| EvalError(format!("{} is not a plane", self.name(*f))))
            }
            PlaneRef::Face { body, name, hint } => {
                let b = self.body_before(pos, body.0)?;
                let found = self.face_named(pos, &b, *name);
                let (face, warning) = match found {
                    Some(f) => (f, None),
                    None => {
                        let (pt, n) = hint.ok_or_else(|| {
                            EvalError("face reference lost (no geometric hint)".into())
                        })?;
                        let f = find_planar_face(&b, pt, n, &self.tol).ok_or_else(|| {
                            EvalError("face reference lost: no planar face matches the hint".into())
                        })?;
                        (
                            f,
                            Some("face reference re-resolved from its geometric hint".to_string()),
                        )
                    }
                };
                let face = b
                    .faces
                    .get(face)
                    .ok_or_else(|| EvalError("invalid face".into()))?;
                let Surface::Plane(ps) = &face.surface else {
                    return Err(EvalError("referenced face is not planar".into()));
                };
                let normal = if face.same_sense {
                    ps.frame.z
                } else {
                    -ps.frame.z
                };
                let plane = Plane::new(ps.frame.origin, normal);
                Ok((sketch_frame(&plane), warning))
            }
        }
    }
}

/// Generate Face Groups: the mesh body with groups.
fn eval_face_groups(
    ctx: &Ctx,
    pos: usize,
    g: &crate::feature::FaceGroupsFeature,
) -> EvalResult<Output> {
    let body = ctx.body_before(pos, g.body.0)?;
    let mesh = body
        .mesh
        .as_ref()
        .ok_or_else(|| EvalError(format!("{} is not a mesh body", ctx.body_name(g.body.0))))?;
    let groups = match g.method {
        crate::feature::GroupMethod::Fast { angle, min_area } => cad_mesh::fast_groups(
            mesh,
            &cad_mesh::FastOptions {
                angle,
                min_area: min_area.clamp(0.0, 1.0),
            },
        ),
    };
    let mut out = Output::default();
    out.messages.push(format!("{} face groups", groups.count));
    let mut b = (*body).clone();
    b.mesh_groups = Some(Arc::new(groups));
    out.modified.push((g.body.0, b));
    Ok(out)
}

/// Reduce, Remesh or Smooth: the mesh body with the edited mesh.
fn eval_mesh_edit(
    ctx: &Ctx,
    pos: usize,
    m: &crate::feature::MeshEditFeature,
) -> EvalResult<Output> {
    use crate::feature::{MeshEdit, MeshReduceTarget};
    use cad_mesh::edit as me;
    let body = ctx.body_before(pos, m.body.0)?;
    let mesh = body
        .mesh
        .as_ref()
        .ok_or_else(|| EvalError(format!("{} is not a mesh body", ctx.body_name(m.body.0))))?;
    let done = match m.edit {
        MeshEdit::Reduce {
            target,
            uniform,
            preserve_sharp,
            preserve_boundaries,
        } => me::reduce_mesh(
            mesh,
            &me::ReduceSettings {
                target: match target {
                    MeshReduceTarget::FaceCount(n) => me::ReduceTarget::FaceCount(n as usize),
                    MeshReduceTarget::Proportion(p) => me::ReduceTarget::Proportion(p),
                    MeshReduceTarget::Tolerance(t) => me::ReduceTarget::Tolerance(t),
                },
                uniform,
                preserve_sharp,
                preserve_boundaries,
            },
        ),
        MeshEdit::Remesh {
            adaptive,
            density,
            length,
            preserve_sharp,
        } => me::remesh_mesh(
            mesh,
            &me::RemeshSettings {
                adaptive,
                density,
                length,
                preserve_sharp,
            },
        ),
        MeshEdit::Smooth {
            smoothness,
            preserve_sharp,
            preserve_boundaries,
        } => me::smooth_mesh(
            mesh,
            &me::SmoothSettings {
                smoothness,
                preserve_sharp,
                preserve_boundaries,
            },
        ),
    };
    let (edited, message) = done.map_err(EvalError)?;
    let mut out = Output::default();
    out.messages.push(message);
    if body.mesh_groups.is_some() {
        out.messages
            .push("face groups dropped: generate them again after this".into());
    }
    let mut b = (*body).clone();
    b.mesh = Some(Arc::new(edited));
    b.mesh_groups = None;
    out.modified.push((m.body.0, b));
    Ok(out)
}

/// Convert Mesh: a B-rep body from a mesh body.
fn eval_convert_mesh(
    ctx: &Ctx,
    pos: usize,
    f: &Feature,
    c: &crate::feature::ConvertMeshFeature,
) -> EvalResult<Output> {
    let body = ctx.body_before(pos, c.body.0)?;
    let mut out_messages = Vec::new();
    let mesh = body
        .mesh
        .as_ref()
        .ok_or_else(|| EvalError(format!("{} is not a mesh body", ctx.body_name(c.body.0))))?;
    // Deviation of the mesh vertices from the result: (max, mean, RMS,
    // share within, tolerance).
    let mut deviation: Option<[f64; 5]> = None;
    let converted = match c.method {
        crate::feature::ConvertMethod::Faceted => {
            let body = cad_model::faceted_body(mesh, f.id.0, ctx.tol)?;
            // Every triangle is a face: the mesh lies on the body.
            deviation = Some([0.0, 0.0, 0.0, 1.0, cad_model::deviation_tolerance(mesh)]);
            body
        }
        crate::feature::ConvertMethod::Organic { patches, controls }
        | crate::feature::ConvertMethod::AutoSurface { patches, controls } => {
            let (body, report) = cad_model::organic_body(
                mesh,
                f.id.0,
                ctx.tol,
                &cad_model::OrganicOptions {
                    patches: patches.max(6) as usize,
                    controls: controls.clamp(4, 12) as usize,
                    tolerance: None,
                    aligned: matches!(c.method, crate::feature::ConvertMethod::AutoSurface { .. }),
                },
            )?;
            let d = report.deviation;
            deviation = Some([d.max, d.mean, d.rms, d.within, d.tolerance]);
            out_messages.push(format!(
                "{} patches ({c}x{c} control points)",
                report.patches,
                c = report.controls,
            ));
            body
        }
        crate::feature::ConvertMethod::Prismatic => {
            let (body, report) = cad_model::prismatic_body(
                mesh,
                f.id.0,
                ctx.tol,
                &cad_model::PrismaticOptions::default(),
                body.mesh_groups.as_deref(),
            )?;
            out_messages.push(format!(
                "{} planar faces, {} faces left as triangles",
                report.planes, report.triangles
            ));
            body
        }
        crate::feature::ConvertMethod::Hybrid => {
            let (body, report) = cad_model::hybrid_body(
                mesh,
                body.mesh_groups.as_deref(),
                f.id.0,
                ctx.tol,
                &cad_model::HybridOptions::default(),
            )?;
            out_messages.push(hybrid_message(&report));
            body
        }
    };
    let [max, mean, rms, within, tolerance] = deviation.unwrap_or_else(|| {
        let (_, d) = cad_model::mesh_deviation(mesh, &converted, None);
        [d.max, d.mean, d.rms, d.within, d.tolerance]
    });
    out_messages.push(format!(
        "deviation max {max:.4} mm, mean {mean:.4} mm, RMS {rms:.4} mm, {:.1} % within {tolerance:.4} mm",
        within * 100.0
    ));
    let metrics = vec![
        ("deviation_max".to_string(), max),
        ("deviation_mean".to_string(), mean),
        ("deviation_rms".to_string(), rms),
        ("deviation_within".to_string(), within),
        ("deviation_tolerance".to_string(), tolerance),
    ];
    let mut out = Output {
        created: vec![converted],
        messages: out_messages,
        metrics,
        ..Default::default()
    };
    if !mesh.props().closed() {
        // First: the dialog and the timeline show a warning's first message.
        out.messages.insert(
            0,
            "the mesh is not closed: the result is a surface body".into(),
        );
        out.warning = true;
    }
    Ok(out)
}

/// What a hybrid conversion made, for the timeline.
fn hybrid_message(r: &cad_model::HybridReport) -> String {
    if r.faceted {
        return format!(
            "no analytic faces could be built: {} faces left as triangles",
            r.facets
        );
    }
    let mut parts = Vec::new();
    for (n, what) in [
        (r.planes, "planar"),
        (r.cylinders, "cylindrical"),
        (r.cones, "conical"),
        (r.spheres, "spherical"),
        (r.tori, "toroidal"),
    ] {
        if n > 0 {
            parts.push(format!("{n} {what}"));
        }
    }
    let mut msg = if parts.is_empty() {
        "no analytic faces".to_string()
    } else {
        format!("{} faces", parts.join(", "))
    };
    if r.facets > 0 {
        msg.push_str(&format!(
            "; {} faces left as triangles ({} freeform groups, {} groups that could not be built)",
            r.facets,
            r.freeform,
            r.fallback.len()
        ));
    }
    if r.max_gap > 0.0 {
        msg.push_str(&format!("; largest gap {:.4} mm", r.max_gap));
    }
    msg
}

/// The bodies of an import, from the document's blobs.
fn eval_import(ctx: &Ctx, im: &crate::feature::ImportFeature) -> EvalResult<Output> {
    let mut created = im.bodies.clone();
    let missing = |id: crate::BlobId| EvalError(format!("the imported data {id} is missing"));
    if let Some(id) = im.brep {
        match ctx.def.blob(id) {
            Some(crate::Blob::Brep(b)) => created.extend(b.iter().cloned()),
            _ => return Err(missing(id)),
        }
    }
    for m in &im.meshes {
        match ctx.def.blob(m.blob) {
            Some(crate::Blob::Mesh(mesh)) => created.push(Body {
                mesh: Some(mesh.clone()),
                tol: ctx.tol,
                ..Body::default()
            }),
            _ => return Err(missing(m.blob)),
        }
    }
    if let Some(ids) = &im.snapshot_ids
        && (ids.len() != created.len() || ids.iter().collect::<HashSet<_>>().len() != ids.len())
    {
        return Err(EvalError(
            "replacement snapshot has invalid body identities".into(),
        ));
    }
    Ok(Output {
        created,
        ..Default::default()
    })
}

/// The section curves an Intersect projection may refer to: the curves on
/// its face, or, when none lies on that face any more, the curves within
/// the hint radius of its hint (the flag tells the second case, which
/// warns when the projection had a face).
fn section_candidates(
    body: &Body,
    curves: &[SectionCurve],
    face: Option<TopoName>,
    hint: Option<Point3>,
    tol: &Tolerance,
) -> EvalResult<(Vec<usize>, bool)> {
    if let Some(name) = face {
        let on_face: Vec<usize> = (0..curves.len())
            .filter(|&i| {
                curves[i]
                    .faces
                    .iter()
                    .any(|f| body.faces.get(*f).is_some_and(|x| x.name == name))
            })
            .collect();
        if !on_face.is_empty() {
            return Ok((on_face, false));
        }
    }
    let h = hint.ok_or_else(|| {
        EvalError("no section curve lies on its face (and it has no geometric hint)".into())
    })?;
    let near: Vec<usize> = (0..curves.len())
        .filter(|&i| curves[i].distance(h) <= hint_radius(tol))
        .collect();
    if near.is_empty() {
        return Err(EvalError(
            "the sketch plane no longer cuts the body there".into(),
        ));
    }
    Ok((near, face.is_some()))
}

/// Shares section curves out among requests: pairs are taken closest
/// first (distance from the request's hint to the curve), each curve going
/// to one request; requests left over (more of them than curves) take
/// their nearest candidate. Ties go to the earlier request and curve, so
/// the result does not depend on anything but the input order.
fn share_out(
    curves: &[SectionCurve],
    requests: &[(Option<TopoName>, Option<Point3>)],
    candidates: &[EvalResult<(Vec<usize>, bool)>],
) -> Vec<Option<usize>> {
    let dist = |q: usize, c: usize| requests[q].1.map_or(0.0, |h| curves[c].distance(h));
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (q, cands) in candidates.iter().enumerate() {
        if let Ok((cands, _)) = cands {
            pairs.extend(cands.iter().map(|&c| (dist(q, c), q, c)));
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut chosen: Vec<Option<usize>> = vec![None; requests.len()];
    let mut taken = vec![false; curves.len()];
    for (_, q, c) in pairs {
        if chosen[q].is_none() && !taken[c] {
            chosen[q] = Some(c);
            taken[c] = true;
        }
    }
    for (q, cands) in candidates.iter().enumerate() {
        if chosen[q].is_none()
            && let Ok((cands, _)) = cands
        {
            chosen[q] = cands
                .iter()
                .copied()
                .min_by(|a, b| dist(q, *a).total_cmp(&dist(q, *b)));
        }
    }
    chosen
}

/// The three world planes as sketch frames: XY (x→X, y→Y), YZ (x→Y, y→Z)
/// and ZX (x→Z, y→X).
pub fn world_plane(which: usize) -> Frame {
    match which {
        0 => Frame {
            origin: Point3::ZERO,
            x: Vec3::X,
            y: Vec3::Y,
            z: Vec3::Z,
        },
        1 => Frame {
            origin: Point3::ZERO,
            x: Vec3::Y,
            y: Vec3::Z,
            z: Vec3::X,
        },
        _ => Frame {
            origin: Point3::ZERO,
            x: Vec3::Z,
            y: Vec3::X,
            z: Vec3::Y,
        },
    }
}

/// How far a re-resolved edge or vertex may sit from its recorded hint.
fn hint_radius(tol: &Tolerance) -> f64 {
    tol.linear * 1e3
}

/// The edge whose mid point is nearest to `hint`, within the hint radius.
fn nearest_edge(b: &Body, hint: Point3, tol: &Tolerance) -> Option<cad_brep::EdgeId> {
    b.edges
        .iter()
        .map(|(id, e)| {
            let mid = e.curve.eval((e.interval.t0 + e.interval.t1) * 0.5);
            (id, mid.distance(hint))
        })
        .filter(|(_, d)| *d <= hint_radius(tol))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

/// The vertex nearest to `hint`, within the hint radius.
fn nearest_vertex(b: &Body, hint: Point3, tol: &Tolerance) -> Option<cad_brep::VertexId> {
    b.vertices
        .iter()
        .map(|(id, v)| (id, v.point.distance(hint)))
        .filter(|(_, d)| *d <= hint_radius(tol))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

/// Stable sketch frame on a plane: origin at the projection of the world
/// origin, axes by the stable frame rule.
pub fn sketch_frame(plane: &Plane) -> Frame {
    Frame::from_normal(plane.project(Point3::ZERO), plane.normal)
}

fn find_planar_face(b: &Body, pt: Point3, n: Vec3, tol: &Tolerance) -> Option<cad_brep::FaceId> {
    let mut best: Option<(f64, cad_brep::FaceId)> = None;
    let (_, cache) = cad_brep::tessellate_with_cache(b, &cad_geom::TessTol::coarse());
    for (id, f) in b.faces.iter() {
        let Surface::Plane(ps) = &f.surface else {
            continue;
        };
        let normal = if f.same_sense {
            ps.frame.z
        } else {
            -ps.frame.z
        };
        if normal.dot(n.normalize_or_zero()) < 1.0 - 1e-6 {
            continue;
        }
        let d = (pt - ps.frame.origin).dot(normal).abs();
        if d > tol.linear * 100.0 {
            continue;
        }
        // Prefer the face that actually contains the point.
        let uv = ps.frame.world_to_uv(pt);
        let loops = cad_brep::tess::face_uv_loops(b, id, &cache.edges);
        let inside = matches!(
            loops.contains(uv, tol.linear),
            cad_brep::tess::UvContainment::Inside
        );
        let score = if inside { d } else { d + 1e6 };
        if best.is_none_or(|(s, _)| score < s) {
            best = Some((score, id));
        }
    }
    best.map(|(_, id)| id)
}

fn apply_delta(state: &mut IndexMap<BodyId, Arc<Body>>, r: &FeatureResult) {
    if r.replaces_model {
        state.clear();
    }
    for id in &r.consumed {
        state.shift_remove(id);
    }
    for (id, b) in &r.modified {
        state.insert(*id, b.clone());
    }
    for (id, b) in &r.created {
        state.insert(*id, b.clone());
    }
}

/// Folds the deltas of the given results (timeline order) into the live
/// body set.
pub fn fold_bodies<'a>(
    results: impl Iterator<Item = &'a FeatureResult>,
) -> IndexMap<BodyId, Arc<Body>> {
    let mut out = IndexMap::new();
    for r in results {
        apply_delta(&mut out, r);
    }
    out
}

// ---------------------------------------------------------------------
// Dependency analysis
// ---------------------------------------------------------------------

/// Dependencies of each active feature (indices into `active`).
fn dependencies(def: &DocumentDef, active: &[usize]) -> Vec<Vec<usize>> {
    let pos_of: HashMap<FeatureId, usize> = active
        .iter()
        .enumerate()
        .map(|(p, &fi)| (def.features[fi].id, p))
        .collect();
    let mut deps = vec![Vec::new(); active.len()];
    // Sketches owning the dimensions that expressions may reference.
    let owners = crate::model_params::dimension_owners(def);
    // The features that modify each body, and those that modify every
    // body, by active position: found once, not per reference (a large
    // assembly has a joint per component, each modifying its bodies).
    let mut modifiers: HashMap<BodyRef, Vec<usize>> = HashMap::new();
    let mut modify_all: Vec<usize> = Vec::new();
    let mut last_snapshot = None;
    let mut replacements = vec![None; active.len()];
    for (q, &qi) in active.iter().enumerate() {
        let g = &def.features[qi];
        replacements[q] = last_snapshot;
        if matches!(&g.kind, FeatureKind::Import(im) if im.snapshot_ids.is_some()) {
            last_snapshot = Some(q);
        }
        if g.modifies_all_bodies() {
            modify_all.push(q);
        }
        for b in g.modified_bodies() {
            modifiers.entry(b).or_default().push(q);
        }
    }
    for (p, &fi) in active.iter().enumerate() {
        let f = &def.features[fi];
        let mut set = HashSet::new();
        let dimension_refs = crate::model_params::referenced_sketches(def, &owners, f);
        for r in f.feature_refs().into_iter().chain(dimension_refs) {
            if let Some(&q) = pos_of.get(&r)
                && q < p
            {
                set.insert(q);
            }
        }
        let mut refs: Vec<BodyRef> = f.body_refs();
        // A joint reads the body under a Joint Origin it uses where that
        // body is now (moved by the joints before it).
        if let FeatureKind::Joint(j) = &f.kind {
            for r in j.inputs() {
                if let GeomRef::Construction(id) = r
                    && let Some(&q) = pos_of.get(id)
                    && let FeatureKind::JointOrigin(o) = &def.features[active[q]].kind
                {
                    refs.extend(o.at.body_dep());
                }
            }
        }
        for b in &refs {
            // The creator.
            let creator = match (replacements[p], pos_of.get(&b.0.feature).copied()) {
                (Some(snapshot), Some(created)) => Some(snapshot.max(created)),
                (snapshot, created) => snapshot.or(created),
            };
            if let Some(c) = creator
                && c < p
            {
                set.insert(c);
                // Possible modifiers between the creator and this feature.
                for &q in modifiers.get(b).map_or(&[][..], |v| &v[..]) {
                    if q > c && q < p {
                        set.insert(q);
                    }
                }
                for &q in &modify_all {
                    if q > c && q < p {
                        set.insert(q);
                    }
                }
            }
        }
        if f.modifies_all_bodies() {
            let start = replacements[p].unwrap_or(0);
            for (q, &qi) in active.iter().enumerate().take(p).skip(start) {
                if def.features[qi].affects_bodies() {
                    set.insert(q);
                }
            }
        }
        let mut v: Vec<usize> = set.into_iter().collect();
        v.sort_unstable();
        deps[p] = v;
    }
    deps
}

/// Depth of each feature in the dependency graph (longest path).
fn levels(deps: &[Vec<usize>]) -> Vec<usize> {
    let mut level = vec![0usize; deps.len()];
    for p in 0..deps.len() {
        level[p] = deps[p].iter().map(|&q| level[q] + 1).max().unwrap_or(0);
    }
    level
}

/// `prefix` summarises the active features up to and including `f`, in
/// order: a result may depend on what comes before a feature (its position,
/// the bodies that exist by then), never on what comes after, so appending
/// a feature leaves every earlier result valid while inserting, moving or
/// suppressing an earlier one invalidates the later ones.
fn signature(
    f: &Feature,
    params: &HashMap<String, Value>,
    dep_stamps: &[u64],
    tol: &Tolerance,
    prefix: u64,
) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    crate::hash_ser::hash_value(&*crate::model_params::signature_view(f), &mut h);
    let mut names: Vec<String> = Vec::new();
    for e in f.expressions() {
        if let Ok(x) = Expr::parse(e) {
            names.extend(x.references());
        }
    }
    names.sort();
    names.dedup();
    for n in names {
        n.hash(&mut h);
        if let Some(v) = params.get(&n) {
            v.value.to_bits().hash(&mut h);
            v.unit.hash(&mut h);
        } else {
            0u8.hash(&mut h);
        }
    }
    dep_stamps.hash(&mut h);
    tol.linear.to_bits().hash(&mut h);
    tol.angular.to_bits().hash(&mut h);
    prefix.hash(&mut h);
    h.finish()
}

// ---------------------------------------------------------------------
// Driver
// ---------------------------------------------------------------------

/// Regenerates the active part of the timeline, reusing cached results
/// whose inputs are unchanged. Returns the results of the active features
/// in timeline order and a report.
pub fn regenerate(
    def: &DocumentDef,
    state: &mut RegenState,
    params: &HashMap<String, Value>,
) -> (HashMap<FeatureId, Arc<FeatureResult>>, RegenReport) {
    let start = Stopwatch::start();
    let mut report = RegenReport::default();
    let tol = def.tol;
    let limit = def
        .rollback
        .unwrap_or(def.features.len())
        .min(def.features.len());
    let active: Vec<usize> = (0..limit)
        .filter(|&i| !def.features[i].suppressed)
        .collect();
    let deps = dependencies(def, &active);
    let lv = levels(&deps);
    // The ordered ids of the active features up to each one.
    let prefixes: Vec<u64> = {
        let mut h = std::hash::DefaultHasher::new();
        active
            .iter()
            .map(|&i| {
                def.features[i].id.hash(&mut h);
                h.finish()
            })
            .collect()
    };
    let n_levels = lv.iter().copied().max().map_or(0, |m| m + 1);
    report.levels = n_levels;
    // Which components hold their joints (grounded), for the joints'
    // signatures.
    let owners = crate::feature::ComponentOwners::new(&def.components);
    let grounded: HashSet<u32> = def
        .components
        .iter()
        .filter(|c| c.grounded)
        .map(|c| c.id)
        .collect();

    let mut results: HashMap<FeatureId, Arc<FeatureResult>> = HashMap::new();
    for level in 0..n_levels {
        let batch: Vec<usize> = (0..active.len()).filter(|&p| lv[p] == level).collect();
        // Decide, sequentially, which features need recomputation.
        let mut to_eval: Vec<(usize, u64, u64)> = Vec::new();
        for &p in &batch {
            let f = &def.features[active[p]];
            let dep_stamps: Vec<u64> = deps[p]
                .iter()
                .map(|&q| {
                    results
                        .get(&def.features[active[q]].id)
                        .map_or(0, |r| r.stamp)
                })
                .collect();
            let mut sig = signature(f, params, &dep_stamps, &tol, prefixes[p]);
            if let FeatureKind::Joint(j) = &f.kind {
                // Grounding a component it moves holds the joint.
                let held = j
                    .moving
                    .iter()
                    .any(|b| owners.owner(b.0).is_some_and(|c| grounded.contains(&c)));
                sig = sig.wrapping_add(u64::from(held));
            }
            // Above the freeze bar a cached result stands whatever changed.
            let frozen = def.frozen.is_some_and(|n| active[p] < n);
            if let Some(entry) = state.cache.get(&f.id)
                && (entry.signature == sig || frozen)
            {
                results.insert(f.id, entry.result.clone());
                report.reused.push(f.id);
                continue;
            }
            state.next_stamp += 1;
            to_eval.push((p, sig, state.next_stamp));
        }
        if to_eval.is_empty() {
            continue;
        }
        let ctx = Ctx {
            def,
            active: &active,
            results: &results,
            params,
            tol,
            profile_memos: &state.profile_memos,
            outcomes: &state.outcomes,
            preview: false,
        };
        let computed: Vec<(FeatureId, u64, FeatureResult)> = to_eval
            .par_iter()
            .map(|&(p, sig, stamp)| {
                let f = &def.features[active[p]];
                let t0 = Stopwatch::start();
                let r = evaluate(&ctx, p, f, stamp);
                let mut r = r;
                r.elapsed_ms = t0.elapsed_ms();
                (f.id, sig, r)
            })
            .collect();
        for (id, sig, r) in computed {
            if r.status == FeatureStatus::Error {
                report
                    .failed
                    .push((id, r.messages.first().cloned().unwrap_or_default()));
            }
            report.evaluated.push(id);
            let r = Arc::new(r);
            state.cache.insert(
                id,
                CacheEntry {
                    signature: sig,
                    result: r.clone(),
                },
            );
            results.insert(id, r);
        }
    }
    // Drop cache entries of features that no longer exist.
    let existing: HashSet<FeatureId> = def.features.iter().map(|f| f.id).collect();
    state.cache.retain(|id, _| existing.contains(id));
    if let Ok(mut m) = state.profile_memos.lock() {
        m.retain(|id, _| existing.contains(id));
    }
    report.elapsed_ms = start.elapsed_ms();
    (results, report)
}

/// Re-evaluates sketch `id` alone for interactive feedback (a point being
/// dragged): solved again from its definition, with the profiles of its
/// last result, nothing downstream. The next [`regenerate`] computes
/// everything properly (the sketch's signature has changed), so this never
/// leaves a wrong cached result behind.
pub fn preview_sketch(
    def: &DocumentDef,
    state: &mut RegenState,
    results: &HashMap<FeatureId, Arc<FeatureResult>>,
    params: &HashMap<String, Value>,
    id: FeatureId,
) -> Option<FeatureResult> {
    let limit = def
        .rollback
        .unwrap_or(def.features.len())
        .min(def.features.len());
    let active: Vec<usize> = (0..limit)
        .filter(|&i| !def.features[i].suppressed)
        .collect();
    let pos = active.iter().position(|&i| def.features[i].id == id)?;
    let f = &def.features[active[pos]];
    if !matches!(f.kind, FeatureKind::Sketch(_)) {
        return None;
    }
    let ctx = Ctx {
        def,
        active: &active,
        results,
        params,
        tol: def.tol,
        profile_memos: &state.profile_memos,
        outcomes: &state.outcomes,
        preview: true,
    };
    let stamp = results.get(&id).map_or(0, |r| r.stamp);
    Some(evaluate(&ctx, pos, f, stamp))
}

fn evaluate(ctx: &Ctx, pos: usize, f: &Feature, stamp: u64) -> FeatureResult {
    let outcome = match &f.kind {
        FeatureKind::Sketch(s) => eval_sketch(ctx, pos, s),
        FeatureKind::Extrude(e) => eval_extrude(ctx, pos, f, e),
        FeatureKind::Revolve(r) => eval_revolve(ctx, pos, f, r),
        FeatureKind::Boolean(b) => eval_boolean(ctx, pos, f, b),
        FeatureKind::Plane(p) => construct::eval_plane(ctx, pos, p),
        FeatureKind::Axis(a) => construct::eval_axis(ctx, pos, a),
        FeatureKind::Point(p) => construct::eval_point(ctx, pos, p),
        FeatureKind::Generative(g) => generative::eval_generative(ctx, pos, g),
        FeatureKind::Primitive(p) => eval_primitive(ctx, f, p),
        FeatureKind::Transform(t) => eval_transform(ctx, pos, f, t),
        FeatureKind::Import(im) => eval_import(ctx, im),
        FeatureKind::ConvertMesh(c) => eval_convert_mesh(ctx, pos, f, c),
        FeatureKind::FaceGroups(g) => eval_face_groups(ctx, pos, g),
        FeatureKind::MeshEdit(m) => eval_mesh_edit(ctx, pos, m),
        FeatureKind::Surface(sf) => eval_surface(ctx, pos, f, sf),
        FeatureKind::Blend(b) => eval_blend(ctx, pos, f, b),
        FeatureKind::FaceEdit(fe) => construct::eval_face_edit(ctx, pos, f, fe),
        FeatureKind::SurfaceEdit(se) => construct::eval_surface_edit(ctx, pos, f, se),
        FeatureKind::Image(im) => construct::eval_image(ctx, pos, im),
        FeatureKind::Joint(j) => construct::eval_joint(ctx, pos, j),
        FeatureKind::JointOrigin(o) => construct::eval_joint_origin(ctx, pos, o),
        FeatureKind::RigidGroup(_) => Ok(Output::default()),
        FeatureKind::Form(fm) => eval_form(ctx, f, fm),
        FeatureKind::Hole(h) => construct::eval_hole(ctx, pos, f, h),
        FeatureKind::Thread(t) => construct::eval_thread(ctx, pos, t),
        FeatureKind::Thin(t) => eval_thin(ctx, pos, f, t),
        FeatureKind::BoundaryFill(b) => eval_boundary_fill(ctx, pos, f, b),
    };
    match outcome {
        Ok(out) => {
            let snapshot_ids = match &f.kind {
                FeatureKind::Import(im) => im.snapshot_ids.as_deref(),
                _ => None,
            };
            let created: Vec<(BodyId, Arc<Body>)> = out
                .created
                .into_iter()
                .enumerate()
                .map(|(i, b)| {
                    (
                        snapshot_ids
                            .and_then(|ids| ids.get(i))
                            .copied()
                            .unwrap_or_else(|| BodyId::new(f.id, i as u32)),
                        Arc::new(b),
                    )
                })
                .collect();
            let modified: Vec<(BodyId, Arc<Body>)> = out
                .modified
                .into_iter()
                .map(|(id, b)| (id, Arc::new(b)))
                .collect();
            let mut messages = out.messages;
            let mut warning = out.warning;
            let checks = match check::run(
                ctx,
                f,
                &created,
                &modified,
                &out.promises,
                &mut messages,
                &mut warning,
            ) {
                Ok(c) => c,
                Err((e, checks)) => {
                    log::warn!("{}: {}", f.name, e);
                    let mut r = FeatureResult::skipped(f.id, FeatureStatus::Error, stamp);
                    r.messages.push(e);
                    r.checks = checks;
                    return r;
                }
            };
            FeatureResult {
                feature: f.id,
                status: if warning {
                    FeatureStatus::Warning
                } else {
                    FeatureStatus::Ok
                },
                messages,
                sketch: out.sketch,
                plane: out.plane,
                axis: out.axis,
                point: out.point,
                metrics: out.metrics,
                decor: out.decor,
                created,
                modified,
                consumed: out.consumed,
                checks,
                replaces_model: snapshot_ids.is_some(),
                stamp,
                elapsed_ms: 0.0,
            }
        }
        Err(e) => {
            log::warn!("{}: {}", f.name, e.0);
            let mut r = FeatureResult::skipped(f.id, FeatureStatus::Error, stamp);
            r.messages.push(e.0);
            r
        }
    }
}

// ---------------------------------------------------------------------
// Evaluators
// ---------------------------------------------------------------------

fn eval_sketch(ctx: &Ctx, pos: usize, s: &SketchFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    let (frame, warning) = ctx.plane(pos, &s.plane)?;
    if let Some(w) = warning {
        out.messages.push(w);
        out.warning = true;
    }
    let mut sketch = s.sketch.clone();
    // Projected geometry follows the model: refresh the reference entities
    // from their sources before solving.
    let sources: Vec<&ProjectionSource> = s.projections.iter().map(|p| &p.source).collect();
    let intersections = ctx.intersections(pos, &sources, &frame);
    for (pr, resolved) in s.projections.iter().zip(intersections) {
        let resolved = resolved.unwrap_or_else(|| ctx.project(pos, &pr.source, &frame));
        match resolved {
            Ok((shape, warning)) => {
                if let Some(w) = warning {
                    out.messages.push(w);
                    out.warning = true;
                }
                if !crate::project::update_reference(&mut sketch, pr.entity, &pr.points, &shape) {
                    out.messages.push(format!(
                        "projected entity {} changed its kind; its last geometry was kept",
                        pr.entity.0
                    ));
                    out.warning = true;
                }
            }
            Err(e) => {
                out.messages.push(format!(
                    "projection of entity {} lost: {}",
                    pr.entity.0, e.0
                ));
                out.warning = true;
            }
        }
    }
    for (cid, expr) in &s.dimension_expressions {
        let Some(c) = sketch.constraints.get_mut(cid) else {
            out.messages
                .push(format!("dimension {} no longer exists", cid.0));
            out.warning = true;
            continue;
        };
        let is_angle = matches!(c.kind, cad_sketch::ConstraintKind::Angle(..));
        let v = if is_angle {
            ctx.eval_angle(expr)?
        } else {
            ctx.eval_length(expr)?
        };
        c.kind.set_value(v);
    }
    // A text in a font this machine does not have is set in the fallback.
    for (tid, t) in &sketch.texts {
        if !t.font.is_available() {
            out.messages.push(format!(
                "text {} is set in {}, which is not installed: Ubuntu Light is used instead",
                tid.0,
                t.font.name()
            ));
            out.warning = true;
        }
    }
    for (tid, expr) in &s.text_expressions {
        let Some(t) = sketch.texts.get_mut(tid) else {
            continue;
        };
        let h = ctx.eval_length(expr)?;
        if h > 0.0 {
            t.height = h;
        } else {
            out.messages
                .push(format!("text {} has a height of {h} mm", tid.0));
            out.warning = true;
        }
    }
    // Pattern values driven by expressions; a changed pattern regenerates
    // its instances (deterministically) before the solve.
    let mut resync: Vec<cad_sketch::PatternId> = Vec::new();
    for (pid, what, expr) in &s.pattern_expressions {
        let Some(p) = sketch.patterns.get_mut(pid) else {
            continue;
        };
        let v = if what.is_count() {
            ctx.eval_count(expr)? as f64
        } else if *what == cad_sketch::PatternValue::Angle {
            ctx.eval_angle(expr)?
        } else {
            ctx.eval_length(expr)?
        };
        if what.get(&p.layout) == Some(v) {
            continue;
        }
        match what.set(&mut p.layout, v) {
            Ok(()) => {
                if !resync.contains(pid) {
                    resync.push(*pid);
                }
            }
            Err(e) => {
                out.messages.push(format!("pattern {}: {e}", pid.0));
                out.warning = true;
            }
        }
    }
    for pid in resync {
        if let Err(e) = cad_sketch::modify::sync_pattern(&mut sketch, pid, &ctx.tol) {
            out.messages.push(format!("pattern {}: {e}", pid.0));
            out.warning = true;
        }
    }
    let solve = cad_sketch::solve(&mut sketch);
    match solve.status {
        SolveStatus::Ok => {}
        SolveStatus::Conflicting => {
            out.messages.push(format!(
                "sketch constraints conflict ({} violated)",
                solve.violated.len()
            ));
            out.warning = true;
        }
        SolveStatus::NotConverged => {
            out.messages.push("sketch solver did not converge".into());
            out.warning = true;
        }
    }
    let feature_id = ctx.def.features[ctx.active[pos]].id;
    let last = ctx
        .results
        .get(&feature_id)
        .and_then(|r| r.sketch.as_ref())
        .map(|s| s.profiles.clone());
    let profiles = match last {
        Some(p) if ctx.preview => p,
        _ => {
            let mut memo = ctx
                .profile_memos
                .lock()
                .ok()
                .and_then(|mut m| m.remove(&feature_id))
                .unwrap_or_default();
            let profiles = cad_sketch::extract_profiles_with(&sketch, &ctx.tol, &mut memo);
            if let Ok(mut m) = ctx.profile_memos.lock() {
                m.insert(feature_id, memo);
            }
            Arc::new(profiles)
        }
    };
    out.plane = Some(frame);
    out.sketch = Some(Arc::new(SolvedSketch {
        sketch,
        frame,
        profiles,
        solve,
    }));
    Ok(out)
}

fn select_profiles<'a>(
    solved: &'a SolvedSketch,
    selectors: &[ProfileSelector],
) -> EvalResult<Vec<&'a Profile>> {
    if solved.profiles.is_empty() {
        return Err(EvalError("the sketch has no closed profiles".into()));
    }
    if selectors.is_empty() {
        return Ok(solved.profiles.iter().collect());
    }
    let mut out: Vec<&Profile> = Vec::new();
    for sel in selectors {
        // Profiles are sorted by decreasing area; the innermost region
        // containing the point is the one the user pointed at.
        let found = solved.profiles.iter().rev().find(|p| p.contains(sel.point));
        match found {
            Some(p) => {
                if !out.iter().any(|q| std::ptr::eq(*q, p)) {
                    out.push(p);
                }
            }
            None => {
                return Err(EvalError(format!(
                    "no profile contains the point ({:.3}, {:.3})",
                    sel.point.x, sel.point.y
                )));
            }
        }
    }
    Ok(out)
}

fn bool_op(op: Operation) -> BoolOp {
    match op {
        Operation::NewBody | Operation::Join => BoolOp::Union,
        Operation::Cut => BoolOp::Subtract,
        Operation::Intersect => BoolOp::Intersect,
    }
}

/// Combines tool bodies into the model according to `operation`.
fn combine(
    ctx: &Ctx,
    pos: usize,
    f: &Feature,
    operation: Operation,
    targets: &[BodyRef],
    tools: Vec<Body>,
    out: &mut Output,
) -> EvalResult<()> {
    if operation == Operation::NewBody {
        out.created = tools;
        return Ok(());
    }
    // Targets: explicit, or every live body whose box overlaps a tool.
    let targets: Vec<(BodyId, Arc<Body>)> = if targets.is_empty() {
        let live = ctx.bodies_before(pos);
        let boxes: Vec<_> = tools
            .iter()
            .map(|t| t.bbox().expanded(ctx.tol.linear))
            .collect();
        // Mesh bodies are never implicit targets.
        live.into_iter()
            .filter(|(_, b)| !b.is_mesh())
            .filter(|(_, b)| {
                boxes
                    .iter()
                    .any(|bx| bx.intersects(&b.bbox(), ctx.tol.linear))
            })
            .collect()
    } else {
        let mut v = Vec::new();
        for t in targets {
            v.push((t.0, ctx.body_before(pos, t.0)?));
        }
        v
    };
    if targets.is_empty() {
        match operation {
            Operation::Join => {
                out.messages
                    .push("nothing to join: created a new body".into());
                out.created = tools;
                return Ok(());
            }
            Operation::Cut | Operation::Intersect => {
                return Err(EvalError("No target body found to cut or intersect".into()));
            }
            Operation::NewBody => unreachable!(),
        }
    }
    // For intersect, the tool is the union of all tools.
    let tools: Vec<Body> = if operation == Operation::Intersect && tools.len() > 1 {
        let mut it = tools.into_iter();
        let mut acc = it.next().unwrap();
        for t in it {
            acc = cad_model::boolean(&acc, &t, BoolOp::Union, f.id.0)?;
        }
        vec![acc]
    } else {
        tools
    };
    let tools: Vec<Arc<Body>> = tools.into_iter().map(Arc::new).collect();
    let op = bool_op(operation);
    let results: Vec<EvalResult<(BodyId, Body)>> = targets
        .par_iter()
        .map(|(id, target)| {
            let mut acc: Body = (**target).clone();
            for t in &tools {
                acc = cad_model::boolean(&acc, t, op, f.id.0)?;
            }
            Ok((*id, acc))
        })
        .collect();
    for (r, (_, before)) in results.into_iter().zip(&targets) {
        let (id, body) = r?;
        if body.is_empty() {
            out.consumed.push(id);
            out.messages
                .push(format!("{} was removed entirely", ctx.body_name(id)));
        } else {
            out.modified.push((id, body));
            out.promises
                .push(boolean_promise(operation, id, before.clone(), &tools));
        }
    }
    Ok(())
}

/// What a boolean of `before` with `tools` (one, the union of all, for an
/// intersection) promises about the result.
fn boolean_promise(
    operation: Operation,
    id: BodyId,
    before: Arc<Body>,
    tools: &[Arc<Body>],
) -> check::Promise {
    let piece = check::Piece::Modified(id);
    match operation {
        Operation::Cut => check::Promise::shrinks("the cut", piece, before, tools.to_vec()),
        Operation::Intersect if tools.len() == 1 => {
            check::Promise::within(piece, before, tools[0].clone())
        }
        // Several tools are intersected one after the other: no larger
        // than the body, at least.
        Operation::Intersect => check::Promise::shrinks("the intersection", piece, before, vec![]),
        Operation::Join | Operation::NewBody => {
            check::Promise::grows("the join", piece, before, tools.to_vec())
        }
    }
}

fn eval_extrude(ctx: &Ctx, pos: usize, f: &Feature, e: &ExtrudeFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    // Sketch profiles, and planar faces of bodies (each in its own plane,
    // facing out of its body).
    let mut sources: Vec<(cad_sketch::Profile, cad_math::Frame)> = Vec::new();
    if let Some(sk) = e.sketch() {
        let sketch = ctx.dep(sk)?;
        let solved = sketch
            .sketch
            .as_ref()
            .ok_or_else(|| EvalError(format!("{} is not a sketch", ctx.name(sk))))?;
        let frame = solved.frame;
        // Adjacent profiles make one body: their union's regions.
        let picked = select_profiles(solved, &e.profiles)?;
        sources.extend(
            cad_sketch::merge_profiles(&picked, &ctx.tol)
                .into_iter()
                .map(|p| (p, frame)),
        );
    }
    for (i, face) in e.faces.iter().enumerate() {
        let src = ctx.body_before(pos, face.body.0)?;
        let fid = ctx.face_named(pos, &src, face.name).ok_or_else(|| {
            EvalError(format!("a face of {} is gone", ctx.body_name(face.body.0)))
        })?;
        sources.push(cad_model::face_profile(&src, fid, i as u32)?);
    }
    if sources.is_empty() {
        return Err(EvalError("select a profile or a planar face".into()));
    }
    let d = ctx.eval_length(&e.distance)?;
    if d.abs() <= ctx.tol.linear {
        return Err(EvalError("extrude distance is zero".into()));
    }
    let params = match e.direction {
        Direction::Normal => ExtrudeParams::distance(d),
        Direction::Reverse => ExtrudeParams::distance(-d),
        Direction::Symmetric => ExtrudeParams::symmetric(d),
    };
    let tools: Vec<EvalResult<Body>> = sources
        .par_iter()
        .map(|(p, frame)| {
            cad_model::extrude(p, frame, &params, f.id.0, ctx.tol).map_err(EvalError::from)
        })
        .collect();
    let tools = tools.into_iter().collect::<EvalResult<Vec<Body>>>()?;
    combine(ctx, pos, f, e.operation, &e.targets, tools, &mut out)?;
    Ok(out)
}

fn eval_revolve(ctx: &Ctx, pos: usize, f: &Feature, r: &RevolveFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    let sketch = ctx.dep(r.sketch)?;
    let solved = sketch
        .sketch
        .as_ref()
        .ok_or_else(|| EvalError(format!("{} is not a sketch", ctx.name(r.sketch))))?;
    let profiles = select_profiles(solved, &r.profiles)?;
    let angle = ctx.eval_angle(&r.angle)?;
    let params = RevolveParams {
        axis_origin: r.axis_origin,
        axis_dir: r.axis_dir,
        angle: angle.abs(),
    };
    let tools: Vec<EvalResult<Body>> = profiles
        .par_iter()
        .map(|p| {
            cad_model::revolve(p, &solved.frame, &params, f.id.0, ctx.tol).map_err(EvalError::from)
        })
        .collect();
    let tools = tools.into_iter().collect::<EvalResult<Vec<Body>>>()?;
    combine(ctx, pos, f, r.operation, &r.targets, tools, &mut out)?;
    Ok(out)
}

/// The solved sketch of a feature that reads one.
fn solved_sketch<'a>(ctx: &'a Ctx, id: FeatureId) -> EvalResult<&'a SolvedSketch> {
    ctx.dep(id)?
        .sketch
        .as_deref()
        .ok_or_else(|| EvalError(format!("{} is not a sketch", ctx.name(id))))
}

/// The selected curves of a sketch as chains joined head to tail.
fn curve_chains(
    ctx: &Ctx,
    sel: &CurveSelection,
) -> EvalResult<(Vec<Vec<cad_sketch::ProfileSegment>>, Frame)> {
    let solved = solved_sketch(ctx, sel.sketch)?;
    let missing = sel
        .curves
        .iter()
        .filter(|c| !solved.sketch.is_curve(**c))
        .count();
    if missing > 0 {
        return Err(EvalError(format!(
            "{missing} selected curve(s) are no longer in {}",
            ctx.name(sel.sketch)
        )));
    }
    let segs = cad_model::surface::sketch_segments(&solved.sketch, &sel.curves);
    if segs.is_empty() {
        return Err(EvalError(format!("{} has no curves", ctx.name(sel.sketch))));
    }
    Ok((cad_model::chain_segments(segs, &ctx.tol)?, solved.frame))
}

/// Body references in their order, each once (a body named twice would be
/// stitched to itself, thickened twice or flipped back).
fn unique_bodies(bodies: &[crate::feature::BodyRef]) -> Vec<crate::feature::BodyRef> {
    let mut out: Vec<crate::feature::BodyRef> = Vec::with_capacity(bodies.len());
    for b in bodies {
        if !out.contains(b) {
            out.push(*b);
        }
    }
    out
}

/// The SURFACE tab operations.
fn eval_surface(ctx: &Ctx, pos: usize, f: &Feature, sf: &SurfaceFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    let fid = f.id.0;
    let tol = ctx.tol;
    let collect = |r: Vec<Result<Body, cad_model::ModelError>>| -> EvalResult<Vec<Body>> {
        r.into_iter().map(|b| b.map_err(EvalError::from)).collect()
    };
    match sf {
        SurfaceFeature::Extrude {
            curves,
            distance,
            direction,
        } => {
            let (chains, frame) = curve_chains(ctx, curves)?;
            let d = ctx.eval_length(distance)?;
            if d.abs() <= tol.linear {
                return Err(EvalError("extrude distance is zero".into()));
            }
            let params = match direction {
                Direction::Normal => ExtrudeParams::distance(d),
                Direction::Reverse => ExtrudeParams::distance(-d),
                Direction::Symmetric => ExtrudeParams::symmetric(d),
            };
            out.created = collect(
                chains
                    .par_iter()
                    .map(|c| {
                        cad_model::extrude_surface(
                            std::slice::from_ref(c),
                            &frame,
                            &params,
                            fid,
                            tol,
                        )
                    })
                    .collect(),
            )?;
        }
        SurfaceFeature::Revolve {
            curves,
            axis_origin,
            axis_dir,
            angle,
        } => {
            let (chains, frame) = curve_chains(ctx, curves)?;
            let params = RevolveParams {
                axis_origin: *axis_origin,
                axis_dir: *axis_dir,
                angle: ctx.eval_angle(angle)?.abs(),
            };
            out.created = collect(
                chains
                    .par_iter()
                    .map(|c| {
                        cad_model::revolve_surface(
                            std::slice::from_ref(c),
                            &frame,
                            &params,
                            fid,
                            tol,
                        )
                    })
                    .collect(),
            )?;
        }
        SurfaceFeature::Patch { sketch, profiles } => {
            let solved = solved_sketch(ctx, *sketch)?;
            let profiles = select_profiles(solved, profiles)?;
            out.created = collect(
                profiles
                    .par_iter()
                    .map(|p| cad_model::patch(p, &solved.frame, fid, tol))
                    .collect(),
            )?;
        }
        SurfaceFeature::Loft { sections, solid } => {
            if sections.len() < 2 {
                return Err(EvalError("a loft needs two or more sections".into()));
            }
            let mut chains = Vec::with_capacity(sections.len());
            for (i, s) in sections.iter().enumerate() {
                let (c, frame) = curve_chains(ctx, s)?;
                if c.len() != 1 {
                    return Err(EvalError(format!(
                        "section {} must be one chain of curves (it has {})",
                        i + 1,
                        c.len()
                    )));
                }
                chains.push((c, frame));
            }
            let secs: Vec<cad_model::LoftSection> = chains
                .iter()
                .map(|(c, frame)| cad_model::LoftSection {
                    chain: &c[0],
                    frame: *frame,
                })
                .collect();
            out.created = vec![cad_model::loft(&secs, *solid, fid, tol)?];
        }
        SurfaceFeature::Pipe {
            path,
            section,
            size,
            hollow,
            solid,
        } => {
            // One pipe per chain of the path.
            let (chains, frame) = curve_chains(ctx, path)?;
            let section = match section.as_str() {
                "circular" => cad_model::PipeSection::Circular,
                "square" => cad_model::PipeSection::Square,
                "triangular" => cad_model::PipeSection::Triangular,
                s => {
                    return Err(EvalError(format!(
                        "unknown section '{s}' (circular | square | triangular)"
                    )));
                }
            };
            let size = ctx.eval_length(size)?;
            let hollow = hollow.as_deref().map(|w| ctx.eval_length(w)).transpose()?;
            out.created = collect(
                chains
                    .par_iter()
                    .map(|c| cad_model::pipe(c, &frame, section, size, hollow, *solid, fid, tol))
                    .collect(),
            )?;
        }
        SurfaceFeature::Sweep {
            sketch,
            profiles,
            curves,
            path,
            twist,
            scale,
            orientation,
            solid,
        } => {
            let (path_chains, path_frame) = curve_chains(ctx, path)?;
            if path_chains.len() != 1 {
                return Err(EvalError(format!(
                    "the path must be one chain of curves (it has {})",
                    path_chains.len()
                )));
            }
            let scale_v = ctx.eval_value(scale)?;
            if scale_v.unit != crate::expr::Unit::None
                || scale_v.value.is_nan()
                || scale_v.value <= 0.0
            {
                return Err(EvalError(format!("'{scale}' must be a positive number")));
            }
            let params = cad_model::SweepParams {
                twist: ctx.eval_angle(twist)?,
                scale: scale_v.value,
                orientation: match orientation {
                    crate::feature::SweepOrientation::Perpendicular => {
                        cad_model::SweepOrientation::Perpendicular
                    }
                    crate::feature::SweepOrientation::Parallel => {
                        cad_model::SweepOrientation::Parallel
                    }
                },
            };
            let path = &path_chains[0];
            if *solid {
                let solved = solved_sketch(ctx, *sketch)?;
                let regions = select_profiles(solved, profiles)?;
                out.created = collect(
                    regions
                        .par_iter()
                        .map(|p| {
                            let loops: Vec<&[cad_sketch::ProfileSegment]> =
                                p.loops().map(|l| l.as_slice()).collect();
                            cad_model::sweep(
                                &loops,
                                &solved.frame,
                                path,
                                &path_frame,
                                &params,
                                true,
                                fid,
                                tol,
                            )
                        })
                        .collect(),
                )?;
            } else {
                let sel = CurveSelection {
                    sketch: *sketch,
                    curves: curves.clone(),
                };
                let (chains, frame) = curve_chains(ctx, &sel)?;
                out.created = collect(
                    chains
                        .par_iter()
                        .map(|c| {
                            cad_model::sweep(
                                &[c.as_slice()],
                                &frame,
                                path,
                                &path_frame,
                                &params,
                                false,
                                fid,
                                tol,
                            )
                        })
                        .collect(),
                )?;
            }
        }
        SurfaceFeature::Offset {
            body,
            faces,
            distance,
        } => {
            let src = ctx.body_before(pos, body.0)?;
            let mut ids = Vec::with_capacity(faces.len());
            for n in faces {
                ids.push(ctx.face_named(pos, &src, *n).ok_or_else(|| {
                    EvalError(format!("a face of {} is gone", ctx.body_name(body.0)))
                })?);
            }
            let d = ctx.eval_length(distance)?;
            if d.abs() <= tol.linear {
                return Err(EvalError("offset distance is zero".into()));
            }
            out.created = vec![cad_model::offset_faces(&src, &ids, d, fid)?];
        }
        SurfaceFeature::Thicken {
            bodies,
            thickness,
            symmetric,
        } => {
            let bodies = &unique_bodies(bodies);
            let t = ctx.eval_length(thickness)?;
            let mut srcs = Vec::with_capacity(bodies.len());
            for b in bodies {
                srcs.push(ctx.body_before(pos, b.0)?);
            }
            out.created = collect(
                srcs.par_iter()
                    .map(|b| cad_model::thicken(b, t, *symmetric, fid))
                    .collect(),
            )?;
            out.consumed = bodies.iter().map(|b| b.0).collect();
        }
        SurfaceFeature::Stitch { bodies, tolerance } => {
            let bodies = &unique_bodies(bodies);
            if bodies.len() < 2 {
                return Err(EvalError("select two or more bodies to stitch".into()));
            }
            let gap = ctx.eval_length(tolerance)?;
            let mut srcs = Vec::with_capacity(bodies.len());
            for b in bodies {
                srcs.push(ctx.body_before(pos, b.0)?);
            }
            let refs: Vec<&Body> = srcs.iter().map(|b| &**b).collect();
            let stitched = cad_model::stitch(&refs, gap, fid)?;
            if stitched.is_sheet() {
                out.messages
                    .push("open edges remain: the result is a surface".into());
            }
            out.modified.push((bodies[0].0, stitched));
            out.consumed = bodies[1..].iter().map(|b| b.0).collect();
        }
        SurfaceFeature::Unstitch { body } => {
            let src = ctx.body_before(pos, body.0)?;
            out.created = cad_model::unstitch(&src)?;
            out.consumed.push(body.0);
        }
        SurfaceFeature::ReverseNormal { bodies } => {
            for b in &unique_bodies(bodies) {
                let src = ctx.body_before(pos, b.0)?;
                if !src.is_sheet() {
                    return Err(EvalError(format!(
                        "{} is not a surface body",
                        ctx.body_name(b.0)
                    )));
                }
                out.modified.push((b.0, cad_model::reverse_normals(&src)?));
            }
        }
    }
    Ok(out)
}

/// Form: a body per cage, its limit surface (a solid when closed).
fn eval_form(ctx: &Ctx, f: &Feature, fm: &crate::feature::FormFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    if fm.cages.is_empty() {
        out.messages
            .push("empty form: create a box, plane, cylinder or other shape".into());
        return Ok(out);
    }
    let bodies: Vec<Result<Body, String>> = fm
        .cages
        .par_iter()
        .map(|c| {
            cad_subd::form::surface_body(&crate::form::to_cage(c), f.id.0, ctx.tol)
                .map_err(|e| e.to_string())
        })
        .collect();
    for (i, b) in bodies.into_iter().enumerate() {
        out.created
            .push(b.map_err(|e| EvalError(format!("form body {}: {e}", i + 1)))?);
    }
    Ok(out)
}

fn eval_blend(ctx: &Ctx, pos: usize, f: &Feature, b: &BlendFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    let src = ctx.body_before(pos, b.body.0)?;
    if b.edges.is_empty() {
        return Err(EvalError("select edges to blend".into()));
    }
    let mut ids = Vec::with_capacity(b.edges.len());
    for n in &b.edges {
        ids.push(
            ctx.edge_named(pos, &src, *n).ok_or_else(|| {
                EvalError(format!("an edge of {} is gone", ctx.body_name(b.body.0)))
            })?,
        );
    }
    // Tangent Chain: the edges that continue the picked ones smoothly, as
    // the body is now (an upstream change can add some).
    if b.tangent_chain {
        ids = cad_brep::chains::tangent_chain(&src, &ids);
    }
    let blend = legacy::blend_value(ctx, b)?;
    let opts = cad_model::BlendOptions {
        tangent_chain: b.tangent_chain,
        flip: b.flip,
        resolve_overlaps: b.resolve_overlaps,
        auto_limit: b.auto_limit,
        deform_beyond_limit: b.deform_beyond_limit,
        limit_seed: b.limit_seed,
        ..Default::default()
    };
    let result = cad_model::blend_adaptive(&src, &ids, blend, &opts, f.id.0)?;
    out.metrics.extend([
        ("blend_requested_size".into(), result.requested_size),
        ("blend_applied_size".into(), result.applied_size),
        ("blend_weight_scale".into(), result.weight_scale),
        (
            "blend_deformed".into(),
            if result.deformed { 1.0 } else { 0.0 },
        ),
    ]);
    if let Some(limit) = result.limit {
        out.metrics.push(("blend_limit".into(), limit));
        out.warning = true;
        out.messages.push(if result.deformed {
            format!("Non-standard tangent curve beyond the {limit:.4} mm radius limit; contact size {:.4} mm", result.applied_size)
        } else {
            // Enough digits to tell the sizes apart (4.99996 is not 5).
            let (a, r) = (result.applied_size, result.requested_size);
            let d = if format!("{a:.4}") == format!("{r:.4}") { 6 } else { 4 };
            format!("Limited to {a:.d$} mm (requested {r:.4} mm){}",
                if b.deform_beyond_limit { "; deformation is unavailable for this selection" } else { "" })
        });
    }
    out.modified.push((b.body.0, result.body));
    Ok(out)
}

fn eval_boundary_fill(
    ctx: &Ctx,
    pos: usize,
    f: &Feature,
    b: &crate::feature::BoundaryFillFeature,
) -> EvalResult<Output> {
    let mut out = Output::default();
    let mut tools = Vec::with_capacity(b.tools.len());
    for t in &b.tools {
        tools.push(ctx.body_before(pos, t.0)?);
    }
    let mut planes = Vec::with_capacity(b.planes.len());
    for p in &b.planes {
        let (frame, w) = ctx.plane(pos, p)?;
        if let Some(w) = w {
            out.messages.push(w);
            out.warning = true;
        }
        planes.push(Plane::new(frame.origin, frame.z));
    }
    let refs: Vec<&Body> = tools.iter().map(|t| t.as_ref()).collect();
    let cells = cad_model::boundary_cells(&refs, &planes, f.id.0, ctx.tol)?;
    out.messages.push(format!(
        "{} cells: {}",
        cells.len(),
        cells
            .iter()
            .enumerate()
            .map(|(i, c)| format!(
                "#{} {:.1} mm³ at ({:.1}, {:.1}, {:.1})",
                i + 1,
                c.volume,
                c.centroid.x,
                c.centroid.y,
                c.centroid.z
            ))
            .collect::<Vec<_>>()
            .join("; ")
    ));
    out.metrics.push(("cells".into(), cells.len() as f64));
    let mut kept = Vec::new();
    for (i, c) in cells.into_iter().enumerate() {
        if b.cells.is_empty() || b.cells.contains(&(i as u32 + 1)) {
            kept.push(c.body);
        }
    }
    if let Some(n) = b.cells.iter().find(|n| **n == 0 || kept.is_empty()) {
        return Err(EvalError(format!("there is no cell #{n}")));
    }
    if kept.is_empty() {
        return Err(EvalError("no cell chosen".into()));
    }
    if b.merge {
        let mut acc = kept[0].clone();
        for k in &kept[1..] {
            acc = cad_model::boolean(&acc, k, cad_model::BoolOp::Union, f.id.0)?;
        }
        out.created = vec![acc];
    } else {
        out.created = kept;
    }
    if b.remove_tools {
        out.consumed.extend(b.tools.iter().map(|t| t.0));
    }
    Ok(out)
}

fn eval_thin(
    ctx: &Ctx,
    pos: usize,
    f: &Feature,
    t: &crate::feature::ThinFeature,
) -> EvalResult<Output> {
    let mut out = Output::default();
    let src = ctx.body_before(pos, t.body.0)?;
    let (chains, frame) = curve_chains(ctx, &t.curves)?;
    let p = cad_model::ThinParams {
        thickness: ctx.eval_length(&t.thickness)?,
        symmetric: t.symmetric,
        flip_side: t.flip_side,
        depth: t.depth.as_deref().map(|d| ctx.eval_length(d)).transpose()?,
        flip: t.flip,
        extend: t.extend,
    };
    let kind = if t.web {
        cad_model::ThinKind::Web
    } else {
        cad_model::ThinKind::Rib
    };
    out.modified.push((
        t.body.0,
        cad_model::thin_feature(&src, kind, &chains, &frame, &p, f.id.0)?,
    ));
    let what = if t.web { "the web" } else { "the rib" };
    out.promises.push(check::Promise::grows(
        what,
        check::Piece::Modified(t.body.0),
        src,
        vec![],
    ));
    Ok(out)
}

fn eval_boolean(ctx: &Ctx, pos: usize, f: &Feature, b: &BooleanFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    let target = ctx.body_before(pos, b.target.0)?;
    if b.tools.is_empty() && b.operation == Operation::Cut {
        // A cut with no tools removes the target: the "delete body" feature.
        out.consumed.push(b.target.0);
        return Ok(out);
    }
    let op = bool_op(b.operation);
    let mut acc: Body = (*target).clone();
    let mut tools = Vec::with_capacity(b.tools.len());
    for t in &b.tools {
        if *t == b.target {
            return Err(EvalError("a body cannot be its own tool".into()));
        }
        let tool = ctx.body_before(pos, t.0)?;
        acc = cad_model::boolean(&acc, &tool, op, f.id.0)?;
        if !b.keep_tools {
            out.consumed.push(t.0);
        }
        tools.push(tool);
    }
    if acc.is_empty() {
        out.consumed.push(b.target.0);
        out.messages.push(format!(
            "{} was removed entirely",
            ctx.body_name(b.target.0)
        ));
    } else {
        out.modified.push((b.target.0, acc));
        out.promises
            .push(boolean_promise(b.operation, b.target.0, target, &tools));
    }
    Ok(out)
}

/// A frame on `origin` with `z` along `axis` (x and y by the stable
/// frame rule).
fn axis_frame(origin: Point3, axis: Vec3) -> EvalResult<Frame> {
    let z = axis
        .try_normalize()
        .ok_or_else(|| EvalError("zero axis direction".into()))?;
    Ok(Frame::from_normal(origin, z))
}

fn eval_primitive(ctx: &Ctx, f: &Feature, p: &PrimitiveFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    match p {
        PrimitiveFeature::Box { corner, size } => {
            let sx = ctx.eval_length(&size[0])?;
            let sy = ctx.eval_length(&size[1])?;
            let sz = ctx.eval_length(&size[2])?;
            let other = *corner + Vec3::new(sx, sy, sz);
            let min = corner.min(other);
            let max = corner.max(other);
            out.created
                .push(cad_brep::primitives::box_body(min, max, f.id.0, ctx.tol)?);
        }
        PrimitiveFeature::Cylinder {
            base,
            axis,
            radius,
            height,
        } => {
            let r = ctx.eval_length(radius)?;
            let h = ctx.eval_length(height)?;
            if axis.length() < ctx.tol.linear {
                return Err(EvalError("zero axis direction".into()));
            }
            let frame = Frame::from_normal(*base, axis.normalize());
            out.created.push(cad_brep::primitives::cylinder_body(
                frame, r, h, f.id.0, ctx.tol,
            )?);
        }
        PrimitiveFeature::Sphere { center, radius } => {
            let r = ctx.eval_length(radius)?;
            out.created
                .push(cad_model::generators::sphere(*center, r, f.id.0, ctx.tol)?);
        }
        PrimitiveFeature::Torus {
            center,
            axis,
            major,
            minor,
        } => {
            let frame = axis_frame(*center, *axis)?;
            out.created.push(cad_model::generators::torus(
                &frame,
                ctx.eval_length(major)?,
                ctx.eval_length(minor)?,
                f.id.0,
                ctx.tol,
            )?);
        }
        PrimitiveFeature::Coil {
            base,
            axis,
            diameter,
            pitch,
            turns,
            section,
        } => {
            let frame = axis_frame(*base, *axis)?;
            let turns = ctx.eval_value(turns)?;
            if turns.unit != Unit::None {
                return Err(EvalError("the number of turns is a plain number".into()));
            }
            let p = cad_model::generators::CoilParams {
                diameter: ctx.eval_length(diameter)?,
                pitch: ctx.eval_length(pitch)?,
                turns: turns.value,
                section: ctx.eval_length(section)?,
            };
            out.created
                .push(cad_model::generators::coil(&frame, &p, f.id.0, ctx.tol)?);
        }
        PrimitiveFeature::SpurGear {
            center,
            axis,
            module,
            teeth,
            pressure_angle,
            thickness,
            bore,
        } => {
            let frame = axis_frame(*center, *axis)?;
            let p = cad_model::generators::GearParams {
                module: ctx.eval_length(module)?,
                teeth: ctx.eval_count(teeth)?,
                pressure_angle: ctx.eval_angle(pressure_angle)?,
                thickness: ctx.eval_length(thickness)?,
                bore: ctx.eval_length(bore)?,
            };
            out.created.push(cad_model::generators::spur_gear(
                &frame, &p, f.id.0, ctx.tol,
            )?);
        }
        PrimitiveFeature::Fastener {
            base,
            axis,
            kind,
            size,
            length,
        } => {
            let frame = axis_frame(*base, *axis)?;
            let iso = cad_model::generators::iso_size(size).ok_or_else(|| {
                EvalError(format!(
                    "unknown size '{size}' (M3, M4, M5, M6, M8, M10, M12, M16, M20, M24)"
                ))
            })?;
            let kind = match kind {
                crate::feature::FastenerKind::Bolt => cad_model::generators::FastenerKind::Bolt,
                crate::feature::FastenerKind::Nut => cad_model::generators::FastenerKind::Nut,
                crate::feature::FastenerKind::Washer => cad_model::generators::FastenerKind::Washer,
            };
            let len = ctx.eval_length(length)?;
            out.created.push(cad_model::generators::fastener(
                &frame, kind, iso, len, f.id.0, ctx.tol,
            )?);
        }
    }
    Ok(out)
}

/// The kernel map of a deformation feature.
fn deform_map(ctx: &Ctx, d: &crate::feature::Deformation) -> EvalResult<cad_model::DeformMap> {
    use crate::feature::Deformation as D;
    let frame = |origin: Point3, axis: Vec3, direction: Option<Vec3>| -> EvalResult<Frame> {
        let z = axis
            .try_normalize()
            .ok_or_else(|| EvalError("zero axis direction".into()))?;
        match direction {
            Some(d) => {
                let x = (d - z * d.dot(z))
                    .try_normalize()
                    .ok_or_else(|| EvalError("the direction runs along the axis".into()))?;
                Ok(Frame {
                    origin,
                    x,
                    y: z.cross(x),
                    z,
                })
            }
            None => Ok(Frame::from_normal(origin, z)),
        }
    };
    Ok(match d {
        D::Bend {
            origin,
            axis,
            direction,
            angle,
            length,
        } => cad_model::DeformMap::Bend {
            frame: frame(*origin, *axis, Some(*direction))?,
            angle: ctx.eval_angle(angle)?,
            length: ctx.eval_length(length)?,
        },
        D::Twist {
            origin,
            axis,
            angle,
            length,
        } => cad_model::DeformMap::Twist {
            frame: frame(*origin, *axis, None)?,
            angle: ctx.eval_angle(angle)?,
            length: ctx.eval_length(length)?,
        },
        D::Taper {
            origin,
            axis,
            scale,
            length,
        } => {
            let s = ctx.eval_value(scale)?;
            if s.unit != Unit::None {
                return Err(EvalError(format!("'{scale}' must be a plain number")));
            }
            cad_model::DeformMap::Taper {
                frame: frame(*origin, *axis, None)?,
                scale: s.value,
                length: ctx.eval_length(length)?,
            }
        }
        D::Shear {
            origin,
            axis,
            direction,
            angle,
            length,
        } => cad_model::DeformMap::Shear {
            frame: frame(*origin, *axis, Some(*direction))?,
            angle: ctx.eval_angle(angle)?,
            length: ctx.eval_length(length)?,
        },
        D::Lattice {
            min,
            max,
            divisions,
            moves,
        } => {
            let mut l = cad_model::Lattice::new(*min, *max, divisions.map(|d| d as usize))?;
            for m in moves {
                let i = l
                    .index(m.index.map(|d| d as usize))
                    .ok_or_else(|| EvalError(format!("no lattice point {:?}", m.index)))?;
                l.points[i] += m.offset;
            }
            cad_model::DeformMap::Lattice(l)
        }
    })
}

fn eval_transform(ctx: &Ctx, pos: usize, f: &Feature, t: &TransformFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    match t {
        TransformFeature::PatternPath {
            bodies,
            path,
            count,
            spacing,
            aligned,
            join,
        } => {
            let n = ctx.eval_count(count)?;
            let (chains, frame) = curve_chains(ctx, path)?;
            if chains.len() != 1 {
                return Err(EvalError(format!(
                    "the path must be one chain of curves (it has {})",
                    chains.len()
                )));
            }
            let spacing = if spacing.trim().is_empty() {
                None
            } else {
                Some(ctx.eval_length(spacing)?)
            };
            let stations = cad_model::path_stations(&chains[0], &frame, n, spacing)?;
            for b in bodies {
                let body = ctx.body_before(pos, b.0)?;
                // The pattern starts where the path does: the body keeps its
                // place, the copies follow the path from it.
                let instances = cad_model::pattern_path(&body, &stations, *aligned, f.id.0);
                pattern_result(ctx, f, b.0, body, instances, *join, &mut out)?;
            }
        }
        TransformFeature::PatternVariable {
            bodies,
            count,
            translation,
            axis_origin,
            axis,
            angle,
            scale,
            join,
        } => {
            let n = ctx.eval_count(count)?;
            let mut transforms = Vec::with_capacity(n.saturating_sub(1));
            for i in 1..n {
                let vars = [("i", i as f64), ("n", n as f64)];
                let len = |e: &str| -> EvalResult<f64> {
                    if e.trim().is_empty() {
                        return Ok(0.0);
                    }
                    let v = ctx.eval_value_with(e, &vars)?;
                    match v.unit {
                        Unit::Length | Unit::None => Ok(v.value),
                        Unit::Angle => {
                            Err(EvalError(format!("'{e}' is an angle, expected a length")))
                        }
                    }
                };
                let d = Vec3::new(
                    len(&translation[0])?,
                    len(&translation[1])?,
                    len(&translation[2])?,
                );
                let a = if angle.trim().is_empty() {
                    0.0
                } else {
                    let v = ctx.eval_value_with(angle, &vars)?;
                    match v.unit {
                        Unit::Angle => v.value,
                        Unit::None => v.value.to_radians(),
                        Unit::Length => {
                            return Err(EvalError(format!(
                                "'{angle}' is a length, expected an angle"
                            )));
                        }
                    }
                };
                let k = if scale.trim().is_empty() {
                    1.0
                } else {
                    let v = ctx.eval_value_with(scale, &vars)?;
                    if v.unit != Unit::None || v.value <= 0.0 {
                        return Err(EvalError(format!("'{scale}' must be a positive number")));
                    }
                    v.value
                };
                let mut tr = Transform::scale_about(*axis_origin, k);
                if a.abs() > 1e-12 {
                    let ax = axis
                        .try_normalize()
                        .ok_or_else(|| EvalError("zero rotation axis".into()))?;
                    tr = Transform::rotation_about(*axis_origin, ax, a) * tr;
                }
                transforms.push(Transform::translation(d) * tr);
            }
            for b in bodies {
                let body = ctx.body_before(pos, b.0)?;
                let instances: Vec<Body> = transforms
                    .iter()
                    .enumerate()
                    .map(|(i, t)| cad_model::transformed_copy(&body, t, f.id.0, i as u32 + 1))
                    .collect();
                pattern_result(ctx, f, b.0, body, instances, *join, &mut out)?;
            }
        }
        TransformFeature::Deform {
            bodies,
            deformation,
        } => {
            let map = deform_map(ctx, deformation)?;
            let mut srcs = Vec::with_capacity(bodies.len());
            for b in bodies {
                srcs.push((b.0, ctx.body_before(pos, b.0)?));
            }
            let done: Vec<EvalResult<(BodyId, Body)>> = srcs
                .par_iter()
                .map(|(id, b)| Ok((*id, cad_model::deform(b, &map)?)))
                .collect();
            for d in done {
                out.modified.push(d?);
            }
        }
        TransformFeature::Move {
            bodies,
            translation,
            axis_origin,
            axis,
            angle,
            copy,
        } => {
            let a = ctx.eval_angle(angle)?;
            let mut tr = Transform::translation(*translation);
            if a.abs() > ctx.tol.angular {
                if axis.length() < ctx.tol.linear {
                    return Err(EvalError("zero rotation axis".into()));
                }
                tr = tr * Transform::rotation_about(*axis_origin, axis.normalize(), a);
            }
            for (i, b) in bodies.iter().enumerate() {
                let src = ctx.body_before(pos, b.0)?;
                if *copy {
                    // A copy with names derived under this feature.
                    out.created
                        .push(cad_model::transformed_copy(&src, &tr, f.id.0, i as u32 + 1));
                } else {
                    let mut body: Body = (*src).clone();
                    body.transform(&tr);
                    out.modified.push((b.0, body));
                }
            }
        }
        TransformFeature::Align {
            bodies,
            from,
            to,
            flip,
        } => {
            let tr = construct::align(ctx, pos, from, to, *flip, &mut out)?;
            for b in bodies {
                let mut body: Body = (*ctx.body_before(pos, b.0)?).clone();
                body.transform(&tr);
                out.modified.push((b.0, body));
            }
        }
        TransformFeature::Scale {
            bodies,
            point,
            factor,
        } => {
            let v = ctx.eval_value(factor)?;
            if v.unit != Unit::None {
                return Err(EvalError(format!(
                    "the scale factor '{factor}' is a plain number, not a length or an angle"
                )));
            }
            let s = v.value;
            if !(s.is_finite() && s > 1e-6) {
                return Err(EvalError("the scale factor must be positive".into()));
            }
            let tr = Transform::scale_about(*point, s);
            for b in bodies {
                let mut body: Body = (*ctx.body_before(pos, b.0)?).clone();
                body.transform(&tr);
                out.modified.push((b.0, body));
            }
        }
        TransformFeature::Split {
            body,
            plane,
            line,
            offset,
            angle,
        } => {
            let frame = match line {
                Some(l) => construct::split_frame(
                    ctx,
                    pos,
                    l,
                    offset.as_deref(),
                    angle.as_deref(),
                    &mut out,
                )?,
                None => {
                    let (frame, w) = ctx.plane(pos, plane)?;
                    if let Some(w) = w {
                        out.messages.push(w);
                        out.warning = true;
                    }
                    if angle
                        .as_deref()
                        .is_some_and(|a| ctx.eval_angle(a).is_ok_and(|v| v.abs() > 1e-12))
                    {
                        return Err(EvalError(
                            "an angle turns the cut about a line: pick a line instead of a plane"
                                .into(),
                        ));
                    }
                    let d = match offset {
                        Some(o) => ctx.eval_length(o)?,
                        None => 0.0,
                    };
                    frame.translated(frame.z * d)
                }
            };
            let src = ctx.body_before(pos, body.0)?;
            let plane = Plane::new(frame.origin, frame.z);
            let (above, below) = cad_model::split_by_plane(&src, &plane, f.id.0)?;
            out.modified.push((body.0, above));
            out.created.push(below);
            out.promises.push(check::Promise::split(
                check::Piece::Modified(body.0),
                check::Piece::Created(out.created.len() - 1),
                src,
                plane,
            ));
        }
        TransformFeature::Mirror {
            bodies,
            plane,
            join,
        } => {
            let (frame, w) = ctx.plane(pos, plane)?;
            if let Some(w) = w {
                out.messages.push(w);
                out.warning = true;
            }
            let pl = frame.plane();
            for b in bodies {
                let body = ctx.body_before(pos, b.0)?;
                let image = cad_model::mirror(&body, &pl, f.id.0);
                if *join {
                    let joined = cad_model::boolean(&body, &image, BoolOp::Union, f.id.0)?;
                    out.modified.push((b.0, joined));
                    out.promises.push(check::Promise::grows(
                        "the mirror",
                        check::Piece::Modified(b.0),
                        body,
                        vec![],
                    ));
                } else {
                    out.created.push(image);
                }
            }
        }
        TransformFeature::PatternLinear {
            bodies,
            direction,
            spacing,
            count,
            join,
        } => {
            let s = ctx.eval_length(spacing)?;
            let n = ctx.eval_count(count)?;
            if direction.length() < ctx.tol.linear {
                return Err(EvalError("zero pattern direction".into()));
            }
            for b in bodies {
                let body = ctx.body_before(pos, b.0)?;
                let instances = cad_model::pattern_linear(&body, *direction, s, n, f.id.0);
                pattern_result(ctx, f, b.0, body, instances, *join, &mut out)?;
            }
        }
        TransformFeature::PatternCircular {
            bodies,
            axis_origin,
            axis,
            count,
            total_angle,
            join,
        } => {
            let n = ctx.eval_count(count)?;
            let a = ctx.eval_angle(total_angle)?;
            if axis.length() < ctx.tol.linear {
                return Err(EvalError("zero pattern axis".into()));
            }
            for b in bodies {
                let body = ctx.body_before(pos, b.0)?;
                let instances = cad_model::pattern_circular(
                    &body,
                    *axis_origin,
                    axis.normalize(),
                    n,
                    a,
                    f.id.0,
                );
                pattern_result(ctx, f, b.0, body, instances, *join, &mut out)?;
            }
        }
    }
    Ok(out)
}

fn pattern_result(
    _ctx: &Ctx,
    f: &Feature,
    id: BodyId,
    body: Arc<Body>,
    instances: Vec<Body>,
    join: bool,
    out: &mut Output,
) -> EvalResult<()> {
    if join {
        // The source and its copies united at once (a balanced tree of
        // unions, in parallel; the same body for any thread count).
        let mut all = Vec::with_capacity(instances.len() + 1);
        all.push((*body).clone());
        all.extend(instances);
        out.modified
            .push((id, cad_model::boolean::union_all(all, f.id.0)?));
        out.promises.push(check::Promise::grows(
            "the pattern",
            check::Piece::Modified(id),
            body,
            vec![],
        ));
    } else {
        out.created.extend(instances);
    }
    Ok(())
}

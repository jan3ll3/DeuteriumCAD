//! Generative design: the study's bodies and faces as triangles for
//! `cad_sim::generate`, and its outcome as a mesh body.
//!
//! [`setup`] builds what `cad_sim` designs from a feature's definition; the
//! regeneration and [`crate::Document::generative_setup`] (a study run on
//! another thread by the application) share it, so both build the same
//! setup from the same bodies. An outcome computed elsewhere is handed to
//! the document ([`crate::Document::remember_generative`]) and found here
//! by its setup, instead of designing again: the result is the one the
//! regeneration would compute, only sooner.

use super::{Ctx, EvalError, EvalResult, Output};
use crate::BodyId;
use crate::expr::{Unit, Value};
use crate::feature::{FaceSel, GenerativeFeature, LoadAlong};
use crate::material::Material;
use cad_brep::{Body, TopoName};
use cad_math::Vec3;
use cad_sim::{Elastic, FaceLoad, GenerativeSetup, Outcome, Tri};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Outcomes by the setup they were designed from, newest last.
pub type OutcomeMemo = Mutex<Vec<(GenerativeSetup, Arc<Outcome>)>>;

/// How many outcomes the memo keeps.
const MEMO_SIZE: usize = 4;

/// The outcome designed from `setup`, if the memo has it.
pub(crate) fn recall(memo: &OutcomeMemo, setup: &GenerativeSetup) -> Option<Arc<Outcome>> {
    let m = memo.lock().ok()?;
    m.iter()
        .rev()
        .find(|(s, _)| s == setup)
        .map(|(_, o)| o.clone())
}

/// Keeps an outcome (the oldest goes past [`MEMO_SIZE`]).
pub(crate) fn remember(memo: &OutcomeMemo, setup: GenerativeSetup, outcome: Arc<Outcome>) {
    if let Ok(mut m) = memo.lock() {
        m.retain(|(s, _)| *s != setup);
        m.push((setup, outcome));
        let extra = m.len().saturating_sub(MEMO_SIZE);
        m.drain(..extra);
    }
}

/// A body's triangles, all and by face name.
fn triangles(b: &Body) -> (Vec<Tri>, HashMap<TopoName, Vec<Tri>>) {
    if let Some(m) = &b.mesh {
        let p = |i: u32| {
            let v = m.positions[i as usize];
            cad_math::Point3::new(v[0] as f64, v[1] as f64, v[2] as f64)
        };
        let all = m
            .triangles
            .iter()
            .map(|t| [p(t[0]), p(t[1]), p(t[2])])
            .collect();
        return (all, HashMap::new());
    }
    let mesh = cad_brep::tessellate(b, &cad_geom::TessTol::default());
    let mut all = Vec::new();
    let mut faces: HashMap<TopoName, Vec<Tri>> = HashMap::new();
    for f in &mesh.faces {
        let tris: Vec<Tri> = f
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                [
                    f.positions[t[0] as usize],
                    f.positions[t[1] as usize],
                    f.positions[t[2] as usize],
                ]
            })
            .collect();
        all.extend_from_slice(&tris);
        if let Some(fid) = f.face {
            faces.entry(b.faces[fid].name).or_default().extend(tris);
        }
    }
    (all, faces)
}

/// Where a study's inputs come from: the bodies before the feature, the
/// parameter values and the document's materials.
pub(crate) struct Inputs<'a> {
    /// The body as it is before the feature.
    pub body: &'a dyn Fn(BodyId) -> Result<Arc<Body>, String>,
    /// An expression's value.
    pub value: &'a dyn Fn(&str) -> Result<Value, String>,
    /// A body's display name, for the messages.
    pub name: &'a dyn Fn(BodyId) -> String,
    /// The document's own materials.
    pub materials: &'a [Material],
}

/// The unit direction of a straight edge or the outward normal of a planar
/// face `r` (as the bodies before the feature have them).
fn reference_direction(inputs: &Inputs, r: &FaceSel) -> EvalResult<Vec3> {
    let b = (inputs.body)(r.body.0).map_err(EvalError)?;
    let gone = || {
        EvalError(format!(
            "the load direction's reference on {} is gone",
            (inputs.name)(r.body.0)
        ))
    };
    let refused =
        || EvalError("a load direction is a planar face's normal or a straight edge".into());
    if let Some(fid) = b.face_by_name(r.name) {
        if b.faces[fid].surface.as_plane().is_none() {
            return Err(refused());
        }
        return Ok(b.face_normal_at(fid, cad_math::Vec2::ZERO).normalize());
    }
    if let Some(eid) = b.edge_by_name(r.name) {
        let e = &b.edges[eid];
        let d = b.vertices[e.end].point - b.vertices[e.start].point;
        if !matches!(e.curve, cad_geom::Curve3::Line(_)) || d.length() < 1e-9 {
            return Err(refused());
        }
        return Ok(d.normalize());
    }
    Err(gone())
}

/// What `g` designs, from `inputs`; the material's name for the messages.
pub(crate) fn setup(
    g: &GenerativeFeature,
    inputs: &Inputs,
) -> EvalResult<(GenerativeSetup, String)> {
    let value = |e: &str| (inputs.value)(e).map_err(EvalError);
    let mut cache: HashMap<BodyId, (Vec<Tri>, HashMap<TopoName, Vec<Tri>>)> = HashMap::new();
    let mut tris_of = |id: BodyId| -> EvalResult<(Vec<Tri>, HashMap<TopoName, Vec<Tri>>)> {
        if let Some(t) = cache.get(&id) {
            return Ok(t.clone());
        }
        let b = (inputs.body)(id).map_err(EvalError)?;
        if b.is_sheet() {
            return Err(EvalError(format!(
                "{} is a surface; generative design needs closed bodies",
                (inputs.name)(id)
            )));
        }
        let t = triangles(&b);
        cache.insert(id, t.clone());
        Ok(t)
    };
    let mut preserves = Vec::new();
    for b in &g.preserves {
        preserves.push(tris_of(b.0)?.0);
    }
    let mut obstacles = Vec::new();
    for b in &g.obstacles {
        obstacles.push(tris_of(b.0)?.0);
    }
    let space = match g.space {
        Some(b) => Some(tris_of(b.0)?.0),
        None => None,
    };
    let mut faces = |sel: &[FaceSel]| -> EvalResult<Vec<Tri>> {
        let mut v = Vec::new();
        for s in sel {
            let (_, by_name) = tris_of(s.body.0)?;
            let t = by_name.get(&s.name).ok_or_else(|| {
                EvalError(format!("a face of {} is gone", (inputs.name)(s.body.0)))
            })?;
            v.extend_from_slice(t);
        }
        Ok(v)
    };
    let fixed = faces(&g.fixed)?;
    let mut loads = Vec::with_capacity(g.loads.len());
    for l in &g.loads {
        let tris = faces(&l.faces)?;
        let force = match &l.direction {
            None => Vec3::new(
                value(&l.force[0])?.value,
                value(&l.force[1])?.value,
                value(&l.force[2])?.value,
            ),
            Some(d) => {
                let magnitude = value(&d.magnitude)?.value;
                let unit = match &d.along {
                    // Into the faces: against their mean outward normal.
                    LoadAlong::Normal => {
                        let n = cad_sim::area_normal(&tris);
                        if n.length() < 1e-9 {
                            return Err(EvalError(
                                "the loaded faces have no mean normal (a closed or round set): \
                                 give the load a direction"
                                    .into(),
                            ));
                        }
                        -n.normalize()
                    }
                    LoadAlong::Vector(v) => {
                        let v = Vec3::new(v[0], v[1], v[2]);
                        if v.length() < 1e-12 {
                            return Err(EvalError("a load direction is a non-zero vector".into()));
                        }
                        v.normalize()
                    }
                    LoadAlong::Reference(r) => reference_direction(inputs, r)?,
                };
                unit * if d.flip { -magnitude } else { magnitude }
            }
        };
        loads.push(FaceLoad { tris, force });
    }
    let m = inputs
        .materials
        .iter()
        .find(|m| m.key == g.material)
        .cloned()
        .or_else(|| crate::material::find(&g.material).cloned())
        .ok_or_else(|| EvalError(format!("unknown material '{}'", g.material)))?;
    let volume_fraction = value(&g.volume_fraction)?.value;
    if !(0.05..=1.0).contains(&volume_fraction) {
        return Err(EvalError(
            "the volume fraction is between 0.05 and 1".into(),
        ));
    }
    let margin = value(&g.margin)?;
    if margin.unit == Unit::Angle {
        return Err(EvalError(format!(
            "'{}' is an angle, expected a length",
            g.margin
        )));
    }
    let setup = GenerativeSetup {
        preserves,
        obstacles,
        space,
        margin: margin.value,
        fixed,
        loads,
        material: Elastic {
            youngs: m.youngs_modulus,
            poisson: m.poisson,
            density: m.density,
            yield_strength: m.yield_strength,
        },
        volume_fraction: volume_fraction.min(0.99),
        resolution: g.resolution.clamp(8, 96) as usize,
        iterations: g.iterations.clamp(1, 200) as usize,
    };
    Ok((setup, m.name.clone()))
}

/// [`setup`] with the message of a refusal.
pub(crate) fn setup_or_message(
    g: &GenerativeFeature,
    inputs: &Inputs,
) -> Result<GenerativeSetup, String> {
    setup(g, inputs).map(|(s, _)| s).map_err(|e| e.0)
}

pub(super) fn eval_generative(ctx: &Ctx, pos: usize, g: &GenerativeFeature) -> EvalResult<Output> {
    let mut out = Output::default();
    let body = |id: BodyId| ctx.body_before(pos, id).map_err(|e| e.0);
    let value = |e: &str| ctx.eval_value(e).map_err(|e| e.0);
    let name = |id: BodyId| ctx.body_name(id);
    let inputs = Inputs {
        body: &body,
        value: &value,
        name: &name,
        materials: &ctx.def.materials,
    };
    let (setup, material) = setup(g, &inputs)?;
    let o = match recall(ctx.outcomes, &setup) {
        Some(o) => o,
        None => {
            let o = Arc::new(cad_sim::generate(&setup).map_err(|e| EvalError(e.to_string()))?);
            remember(ctx.outcomes, setup.clone(), o.clone());
            o
        }
    };
    let mesh = cad_mesh::Mesh::from_f64(&o.vertices, &o.triangles);
    let mut body = Body::from_mesh(mesh);
    body.tol = ctx.tol;
    out.created.push(body);
    out.metrics = vec![
        ("volume_mm3".into(), o.volume),
        ("mass_g".into(), o.mass),
        ("max_von_mises_mpa".into(), o.max_von_mises),
        ("max_displacement_mm".into(), o.max_displacement),
        ("safety_factor".into(), o.safety_factor),
        (
            "compliance".into(),
            o.compliance.last().copied().unwrap_or(0.0),
        ),
        ("element_size_mm".into(), o.grid.h()),
    ];
    out.messages.push(format!(
        "{:.1} g of {}, max stress {:.1} MPa, safety factor {:.2}",
        o.mass, material, o.max_von_mises, o.safety_factor
    ));
    if o.safety_factor < 1.0 {
        out.warning = true;
        out.messages
            .push("the outcome yields under the loads: raise the volume fraction".into());
    }
    Ok(out)
}

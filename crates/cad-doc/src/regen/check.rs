//! The checks of what a feature made, so that a wrong solid is never
//! reported as fine.
//!
//! After an evaluator returns, every B-rep body the feature created or
//! modified is tessellated once, at the default tolerance (the one volumes
//! are reported with), measured and validated: the topology checks of
//! [`cad_brep::validate::validate`] and, for closed solids, the geometric
//! ones of [`cad_brep::validate::geometry_issues`]. Operations that promise
//! something about volumes say so in their output ([`Promise`]): a cut
//! never makes its target larger nor removes more than its tools hold, a
//! join never makes it smaller nor larger than its parts together, an
//! intersection is no larger than either input, splitting faces keeps the
//! volume, and the pieces of a split body add up to it and lie on their own
//! sides of the plane.
//!
//! The policy:
//!
//! - The feature **fails** (an error naming the problem; the bodies stay as
//!   they were before it, as with any failed feature) when a body it made
//!   is empty, when a solid came out inside out or with its centroid outside
//!   its box (no real solid can), or when a promise is broken.
//! - A body with any other problem (topology, parameter curves, a face
//!   pointing into the material) is **kept with a warning** naming the
//!   problems.
//! - Imports and mesh conversions are reported, never failed: the file is
//!   what it is. Features that only move or copy bodies rigidly (and joints)
//!   are not measured: they cannot change what a body is; nor is the
//!   snapshot direct modelling keeps, whose bodies were checked when they
//!   were made. Forms get the topology checks only (no tessellation): they
//!   are edited by dragging, and tessellating a large limit surface takes
//!   several times longer than making it.
//! - A promise is not checked when one of its inputs is not a valid solid
//!   (its volume means nothing); the feature that made the input already
//!   said so.
//!
//! Volumes come from the tessellation, whose triangles cut under curved
//! faces by up to the chord tolerance: on a housing of 40,000 mm² that is
//! hundreds of mm³, and it changes with the tessellation's density, which a
//! boolean changes on faces it does not touch. So each triangle of a curved
//! face adds the cap between it and the surface (3/4 of the surface's height
//! over its centroid times its area: exact for a quadratic surface), which
//! leaves well under 0.1 % of that error on cylinders, spheres and tori.
//! Comparisons allow a twentieth of the caps of the faces that differ
//! between the two sides, plus a hundredth of the chord tolerance over
//! their area; faces whose triangles are identical on both sides cancel
//! exactly, and planar faces are exact.

use super::Ctx;
use crate::feature::{BodyId, Feature, FeatureKind, TransformFeature};
use cad_brep::validate::{self, ValidationIssue};
use cad_brep::{Body, BodyMesh};
use cad_geom::{Surface, TessTol};
use cad_math::Plane;
use rayon::prelude::*;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// What the checks found on one body a feature created or modified.
#[derive(Clone, Debug, Default)]
pub struct BodyCheck {
    /// Number of faces (0: the body is empty).
    pub faces: usize,
    /// Is it a closed solid (the volume checks apply)?
    pub solid: bool,
    /// The volume of a solid (mm³), from its tessellation at the default
    /// tolerance with the caps of curved faces added (see the module docs).
    pub volume: Option<f64>,
    /// What validation found.
    pub issues: Vec<ValidationIssue>,
    /// Every problem in words: the issues, then broken promises.
    pub problems: Vec<String>,
    /// Per face: the hash of its tessellation and its curved area.
    faces_seen: Vec<FaceSeen>,
}

impl BodyCheck {
    /// No problems at all?
    pub fn valid(&self) -> bool {
        self.faces > 0 && self.problems.is_empty()
    }

    /// The volume, when it can be trusted: a closed solid without
    /// geometric issues.
    fn volume_if_sound(&self) -> Option<f64> {
        if self.solid && !self.issues.iter().any(ValidationIssue::is_geometric) {
            self.volume
        } else {
            None
        }
    }
}

/// A face as the volume comparisons see it.
#[derive(Clone, Copy, Debug, Default)]
struct FaceSeen {
    /// Hash of the face's triangles (positions and indices).
    hash: u64,
    /// Its area when curved; planar faces tessellate exactly (0).
    curved_area: f64,
    /// The volume between its triangles and its surface (0 when planar).
    cap: f64,
}

/// One of the bodies a feature produced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Piece {
    /// A body it modified (by id).
    Modified(BodyId),
    /// The `n`th body it created.
    Created(usize),
}

/// What an operation promises about the volume of a body it produced,
/// checked once the bodies are measured.
pub(super) struct Promise {
    /// The operation, for messages ("the cut").
    what: &'static str,
    /// The body produced.
    piece: Piece,
    /// The body as it was before.
    before: Arc<Body>,
    kind: PromiseKind,
}

enum PromiseKind {
    /// No larger than before, and no smaller than before less the tools.
    Shrinks(Vec<Arc<Body>>),
    /// No smaller than before nor than any tool, and no larger than
    /// before and the tools together (when given).
    Grows(Vec<Arc<Body>>),
    /// No larger than before nor than the tool.
    Within(Arc<Body>),
    /// The same volume.
    Keeps,
    /// Split by `plane`: the piece is on the side the normal points to,
    /// `other` on the other side, and together they make the body.
    Split { other: Piece, plane: Plane },
}

impl Promise {
    /// A cut (or anything that only removes material) of `before`, by
    /// `tools` when they are known.
    pub(super) fn shrinks(
        what: &'static str,
        piece: Piece,
        before: Arc<Body>,
        tools: Vec<Arc<Body>>,
    ) -> Self {
        Self {
            what,
            piece,
            before,
            kind: PromiseKind::Shrinks(tools),
        }
    }

    /// A join (or anything that only adds material) to `before`, of `tools`
    /// when they are known.
    pub(super) fn grows(
        what: &'static str,
        piece: Piece,
        before: Arc<Body>,
        tools: Vec<Arc<Body>>,
    ) -> Self {
        Self {
            what,
            piece,
            before,
            kind: PromiseKind::Grows(tools),
        }
    }

    /// The intersection of `before` and `tool`.
    pub(super) fn within(piece: Piece, before: Arc<Body>, tool: Arc<Body>) -> Self {
        Self {
            what: "the intersection",
            piece,
            before,
            kind: PromiseKind::Within(tool),
        }
    }

    /// An operation that keeps the volume (splitting faces).
    pub(super) fn keeps(what: &'static str, piece: Piece, before: Arc<Body>) -> Self {
        Self {
            what,
            piece,
            before,
            kind: PromiseKind::Keeps,
        }
    }

    /// `before` split by `plane` into `piece` (on the normal's side) and
    /// `other`.
    pub(super) fn split(piece: Piece, other: Piece, before: Arc<Body>, plane: Plane) -> Self {
        Self {
            what: "the split",
            piece,
            before,
            kind: PromiseKind::Split { other, plane },
        }
    }
}

/// How a feature's results are checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Strictness {
    /// Not at all (rigid moves, joints, the snapshot of direct modelling,
    /// which holds bodies checked when they were made).
    Skip,
    /// Problems become warnings (imports).
    Report,
    /// An empty body fails the feature; the topology checks give warnings;
    /// nothing is tessellated. For forms: they are edited by dragging, and
    /// their limit surfaces take less time to make than to tessellate.
    Light,
    /// Wrong results fail the feature.
    Fail,
}

fn strictness(f: &Feature) -> Strictness {
    match &f.kind {
        FeatureKind::Import(im) if im.snapshot_ids.is_some() => Strictness::Skip,
        FeatureKind::Import(_) | FeatureKind::ConvertMesh(_) => Strictness::Report,
        FeatureKind::Form(_) => Strictness::Light,
        FeatureKind::Joint(_) | FeatureKind::JointOrigin(_) | FeatureKind::RigidGroup(_) => {
            Strictness::Skip
        }
        FeatureKind::Transform(t) => match t {
            TransformFeature::Align { .. }
            | TransformFeature::Scale { .. }
            | TransformFeature::Move { .. } => Strictness::Skip,
            TransformFeature::PatternLinear { join, .. }
            | TransformFeature::PatternCircular { join, .. }
            | TransformFeature::PatternPath { join, .. }
            | TransformFeature::PatternVariable { join, .. } => {
                if *join {
                    Strictness::Fail
                } else {
                    Strictness::Skip
                }
            }
            TransformFeature::Split { .. }
            | TransformFeature::Mirror { .. }
            | TransformFeature::Deform { .. } => Strictness::Fail,
        },
        _ => Strictness::Fail,
    }
}

/// Validates and measures `body` from one tessellation at the default
/// tolerance; the mesh is returned for checks that need its points.
fn measure(body: &Body) -> (BodyCheck, BodyMesh) {
    let tess = TessTol::default();
    let (mesh, mut issues) = rayon::join(
        || cad_brep::tessellate(body, &tess),
        || validate::validate(body),
    );
    let (geometric, faces_seen) = rayon::join(
        || validate::geometry_issues(body, &mesh),
        || {
            mesh.faces
                .par_iter()
                .map(|fm| face_seen(body, fm))
                .collect::<Vec<_>>()
        },
    );
    issues.extend(geometric);
    let solid = validate::is_closed_solid(body);
    let volume = solid.then(|| {
        cad_brep::mass_props(&mesh).volume + faces_seen.iter().map(|f| f.cap).sum::<f64>()
    });
    let problems = issues.iter().map(|i| i.message(body)).collect();
    (
        BodyCheck {
            faces: body.faces.len(),
            solid,
            volume,
            issues,
            problems,
            faces_seen,
        },
        mesh,
    )
}

/// A face's tessellation as the volume comparisons see it.
fn face_seen(body: &Body, fm: &cad_brep::FaceMesh) -> FaceSeen {
    let tris = fm.indices.as_chunks::<3>().0;
    // The triangles whatever their order and first corner (a loop may
    // start elsewhere after a boolean rebuilt the face).
    let bits = |i: u32| {
        let p = fm.positions[i as usize];
        [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]
    };
    let mut key: Vec<[[u64; 3]; 3]> = tris
        .iter()
        .map(|t| {
            let mut c = t.map(bits);
            let first = (0..3).min_by_key(|&k| c[k]).unwrap_or(0);
            c.rotate_left(first);
            c
        })
        .collect();
    key.sort_unstable();
    let mut h = std::hash::DefaultHasher::new();
    key.hash(&mut h);
    let surface = fm
        .face
        .and_then(|f| body.faces.get(f))
        .map(|f| &f.surface)
        .filter(|s| !matches!(s, Surface::Plane(_)));
    let (mut area, mut cap) = (0.0, 0.0);
    if let Some(surface) = surface
        && fm.uvs.len() == fm.positions.len()
    {
        for t in tris {
            let [a, b, c] = t.map(|i| fm.positions[i as usize]);
            let [ua, ub, uc] = t.map(|i| fm.uvs[i as usize]);
            let uv = (ua + ub + uc) / 3.0;
            // Twice the area, along the outward normal (the winding
            // follows the face's sense).
            let n = (b - a).cross(c - a);
            area += 0.5 * n.length();
            // The cap of a quadratic surface through the corners: 3/4 of
            // its height over the centroid times the area.
            cap += 0.375 * (surface.eval(uv.x, uv.y) - (a + b + c) / 3.0).dot(n);
        }
    }
    FaceSeen {
        hash: h.finish(),
        curved_area: area,
        cap,
    }
}

/// The topology checks of `body` alone: no tessellation, no volume.
fn topology_only(body: &Body) -> BodyCheck {
    let issues = validate::validate(body);
    BodyCheck {
        faces: body.faces.len(),
        solid: validate::is_closed_solid(body),
        volume: None,
        problems: issues.iter().map(|i| i.message(body)).collect(),
        issues,
        faces_seen: Vec::new(),
    }
}

/// The volume error a comparison of the bodies `a` with the bodies `b`
/// allows: over the faces not common to both sides, a twentieth of their
/// caps and a hundredth of the chord tolerance over their curved area; plus
/// rounding.
fn slack(a: &[&BodyCheck], b: &[&BodyCheck]) -> f64 {
    let mut count: HashMap<u64, (i64, FaceSeen)> = HashMap::new();
    for (side, list) in [(1i64, a), (-1i64, b)] {
        for c in list {
            for f in &c.faces_seen {
                count.entry(f.hash).or_insert((0, *f)).0 += side;
            }
        }
    }
    let differing: f64 = count
        .values()
        .map(|(n, f)| {
            n.unsigned_abs() as f64
                * (0.05 * f.cap.abs() + 0.01 * TessTol::default().chord * f.curved_area)
        })
        .sum();
    let scale: f64 = a
        .iter()
        .chain(b)
        .filter_map(|c| c.volume)
        .map(f64::abs)
        .sum();
    differing + 1e-6 * scale + 1e-6
}

/// Is `a` more than `slack` above `b`?
fn exceeds(a: f64, b: f64, slack: f64) -> bool {
    a > b + slack
}

/// A volume in a message.
fn v(x: f64) -> String {
    format!("{x:.1} mm³")
}

/// The farthest a piece's tessellation reaches past `plane` to the side it
/// must not be on (`sign` −1: below the plane, +1: above).
fn reach_past(mesh: &BodyMesh, plane: &Plane, sign: f64) -> f64 {
    let n = plane.normal.normalize_or_zero();
    mesh.faces
        .iter()
        .flat_map(|fm| fm.positions.iter())
        .map(|p| sign * n.dot(*p - plane.origin))
        .fold(0.0, f64::max)
}

/// The checks of a feature's bodies, by body.
pub(super) type Checks = Vec<(BodyId, Arc<BodyCheck>)>;

/// Checks the bodies a feature produced (see the module docs). Returns the
/// checks by body, or the message the feature fails with (and the checks);
/// warnings go to `messages` and set `warning`.
pub(super) fn run(
    ctx: &Ctx,
    f: &Feature,
    created: &[(BodyId, Arc<Body>)],
    modified: &[(BodyId, Arc<Body>)],
    promises: &[Promise],
    messages: &mut Vec<String>,
    warning: &mut bool,
) -> Result<Checks, (String, Checks)> {
    let strict = strictness(f);
    if strict == Strictness::Skip || (created.is_empty() && modified.is_empty()) {
        return Ok(Vec::new());
    }
    let all: Vec<(Piece, BodyId, &Arc<Body>)> = modified
        .iter()
        .map(|(id, b)| (Piece::Modified(*id), *id, b))
        .chain(
            created
                .iter()
                .enumerate()
                .map(|(i, (id, b))| (Piece::Created(i), *id, b)),
        )
        .collect();
    let name = |id: BodyId| ctx.body_name(id);
    let mut failures: Vec<String> = Vec::new();
    for (_, id, b) in &all {
        if b.is_empty() {
            failures.push(format!("{} came out empty (no faces)", name(*id)));
        }
    }
    // Every B-rep body, measured in parallel.
    let mut measured: Vec<(Piece, BodyId, BodyCheck, BodyMesh)> = all
        .par_iter()
        .filter(|(_, _, b)| !b.is_mesh() && !b.is_empty())
        .map(|(piece, id, b)| {
            let (c, m) = if strict == Strictness::Light {
                (topology_only(b), BodyMesh::default())
            } else {
                measure(b)
            };
            (*piece, *id, c, m)
        })
        .collect();
    let mut warnings: Vec<String> = Vec::new();
    for (_, id, c, _) in &measured {
        for (issue, text) in c.issues.iter().zip(&c.problems) {
            let line = format!("{}: {text}", name(*id));
            if matches!(
                issue,
                ValidationIssue::InsideOut { .. } | ValidationIssue::CentroidOutsideBox { .. }
            ) {
                failures.push(line);
            } else {
                warnings.push(line);
            }
        }
    }
    // The promises, against the bodies before (as measured by the feature
    // that made them, or now).
    let mut extra: Vec<(Piece, String)> = Vec::new();
    {
        let mut before_cache: Vec<(Arc<Body>, Arc<BodyCheck>)> = Vec::new();
        let mut checked = |b: &Arc<Body>| -> Arc<BodyCheck> {
            if let Some((_, c)) = before_cache.iter().find(|(x, _)| Arc::ptr_eq(x, b)) {
                return c.clone();
            }
            let c = ctx
                .stored_check(b)
                .unwrap_or_else(|| Arc::new(measure(b).0));
            before_cache.push((b.clone(), c.clone()));
            c
        };
        let find = |p: Piece| measured.iter().find(|(q, ..)| *q == p);
        // Each piece of a split on its own side of the plane, whether or
        // not the other piece came out (an empty piece and the whole body
        // as the other: the plane was lost).
        for pr in promises {
            let PromiseKind::Split { other, plane } = &pr.kind else {
                continue;
            };
            for (piece, sign) in [(pr.piece, -1.0), (*other, 1.0)] {
                let Some((_, pid, _, m)) = find(piece) else {
                    continue;
                };
                let d = reach_past(m, plane, sign);
                if d > 1e-3 + 1e-7 * m.bbox.diagonal() {
                    extra.push((
                        piece,
                        format!(
                            "{} reaches {d:.3} mm across the cutting plane: the split did not \
                             go through",
                            name(*pid)
                        ),
                    ));
                }
            }
        }
        for pr in promises {
            let Some((_, id, after, _)) = find(pr.piece) else {
                // Removed entirely, or not a B-rep body.
                continue;
            };
            let Some(va) = after.volume_if_sound() else {
                continue;
            };
            let before_check = checked(&pr.before);
            let before: &BodyCheck = &before_check;
            let Some(vb) = before.volume_if_sound() else {
                continue;
            };
            let body = name(*id);
            let what = pr.what;
            let mut broken = |piece: Piece, msg: String| extra.push((piece, msg));
            match &pr.kind {
                PromiseKind::Shrinks(tools) => {
                    if exceeds(va, vb, slack(&[after], &[before])) {
                        broken(
                            pr.piece,
                            format!(
                                "{what} made {body} larger: {} before, {} after",
                                v(vb),
                                v(va)
                            ),
                        );
                    }
                    let tools: Vec<Arc<BodyCheck>> = tools.iter().map(&mut checked).collect();
                    let vt: Option<f64> = tools.iter().map(|t| t.volume_if_sound()).sum();
                    if let Some(vt) = vt.filter(|_| !tools.is_empty()) {
                        let mut lhs: Vec<&BodyCheck> = vec![after];
                        lhs.extend(tools.iter().map(|t| &**t));
                        if exceeds(vb, va + vt, slack(&lhs, &[before])) {
                            broken(
                                pr.piece,
                                format!(
                                    "{what} removed more from {body} than its tools hold: {} \
                                 before, {} after, tools {}",
                                    v(vb),
                                    v(va),
                                    v(vt)
                                ),
                            );
                        }
                    }
                }
                PromiseKind::Grows(tools) => {
                    if exceeds(vb, va, slack(&[after], &[before])) {
                        broken(
                            pr.piece,
                            format!(
                                "{what} made {body} smaller: {} before, {} after",
                                v(vb),
                                v(va)
                            ),
                        );
                    }
                    let tools: Vec<Arc<BodyCheck>> = tools.iter().map(&mut checked).collect();
                    for t in &tools {
                        if let Some(vt) = t.volume_if_sound()
                            && exceeds(vt, va, slack(&[after], &[&**t]))
                        {
                            broken(
                                pr.piece,
                                format!(
                                    "{what} left {body} smaller than a tool: {} after, tool {}",
                                    v(va),
                                    v(vt)
                                ),
                            );
                        }
                    }
                    let vt: Option<f64> = tools.iter().map(|t| t.volume_if_sound()).sum();
                    if let Some(vt) = vt.filter(|_| !tools.is_empty()) {
                        let mut rhs: Vec<&BodyCheck> = vec![before];
                        rhs.extend(tools.iter().map(|t| &**t));
                        if exceeds(va, vb + vt, slack(&[after], &rhs)) {
                            broken(
                                pr.piece,
                                format!(
                                    "{what} made {body} larger than its parts together: {} before, \
                                 tools {}, {} after",
                                    v(vb),
                                    v(vt),
                                    v(va)
                                ),
                            );
                        }
                    }
                }
                PromiseKind::Within(tool) => {
                    if exceeds(va, vb, slack(&[after], &[before])) {
                        broken(
                            pr.piece,
                            format!(
                                "{what} is larger than {body} was: {} before, {} after",
                                v(vb),
                                v(va)
                            ),
                        );
                    }
                    let t = checked(tool);
                    if let Some(vt) = t.volume_if_sound()
                        && exceeds(va, vt, slack(&[after], &[&t]))
                    {
                        broken(
                            pr.piece,
                            format!(
                                "{what} is larger than the tool: tool {}, {} after",
                                v(vt),
                                v(va)
                            ),
                        );
                    }
                }
                PromiseKind::Keeps => {
                    let s = slack(&[after], &[before]);
                    if exceeds(va, vb, s) || exceeds(vb, va, s) {
                        broken(
                            pr.piece,
                            format!(
                                "{what} changed the volume of {body}: {} before, {} after",
                                v(vb),
                                v(va)
                            ),
                        );
                    }
                }
                PromiseKind::Split { other, .. } => {
                    // (The sides were checked above.)
                    let Some((_, _, other_check, _)) = find(*other) else {
                        continue;
                    };
                    if let Some(vo) = other_check.volume_if_sound() {
                        let s = slack(&[after, other_check], &[before]);
                        if exceeds(va + vo, vb, s) || exceeds(vb, va + vo, s) {
                            broken(
                                pr.piece,
                                format!(
                                    "the pieces of the split do not add up to the body: {} \
                                     before, {} + {} after",
                                    v(vb),
                                    v(va),
                                    v(vo)
                                ),
                            );
                        }
                    }
                }
            }
        }
    }
    for (piece, msg) in extra {
        if let Some((.., c, _)) = measured.iter_mut().find(|(q, ..)| *q == piece) {
            c.problems.push(msg.clone());
        }
        failures.push(msg);
    }
    // In the order the bodies came, empty ones included.
    let mut measured: Vec<Option<(BodyId, BodyCheck)>> = measured
        .into_iter()
        .map(|(_, id, c, _)| Some((id, c)))
        .collect();
    let checks: Checks = all
        .iter()
        .filter_map(|(_, id, b)| {
            if b.is_empty() {
                let problem = "it came out empty (no faces)".to_string();
                return Some((
                    *id,
                    Arc::new(BodyCheck {
                        problems: vec![problem],
                        ..BodyCheck::default()
                    }),
                ));
            }
            let slot = measured
                .iter_mut()
                .find(|m| m.as_ref().is_some_and(|(m, _)| m == id))?;
            slot.take().map(|(id, c)| (id, Arc::new(c)))
        })
        .collect();
    if !failures.is_empty() && matches!(strict, Strictness::Fail | Strictness::Light) {
        let msg = format!(
            "the result is wrong, so it was not applied: {}{}",
            capped(&failures),
            if warnings.is_empty() {
                String::new()
            } else {
                format!("; also {}", capped(&warnings))
            }
        );
        return Err((msg, checks));
    }
    warnings.splice(0..0, failures);
    if !warnings.is_empty() {
        *warning = true;
        messages.push(format!("the result has problems: {}", capped(&warnings)));
    }
    Ok(checks)
}

/// Problems joined for one message, at most eight of them.
fn capped(list: &[String]) -> String {
    const MAX: usize = 8;
    let mut s = list[..list.len().min(MAX)].join("; ");
    if list.len() > MAX {
        s.push_str(&format!("; and {} more", list.len() - MAX));
    }
    s
}

#[cfg(test)]
mod tests {
    //! The policy, on bodies made wrong on purpose: the checks must not
    //! depend on a kernel fault to be seen working.

    use super::*;
    use crate::document::DocumentDef;
    use crate::feature::{BodyRef, BooleanFeature, FeatureId, ImportFeature, Operation};
    use cad_brep::primitives::{box_body, cylinder_body};
    use cad_math::{Frame, Point3, Tolerance, Vec3};

    type Outcome = (Result<Checks, (String, Checks)>, Vec<String>, bool);

    fn tol() -> Tolerance {
        Tolerance::default()
    }

    fn block(min: [f64; 3], max: [f64; 3]) -> Arc<Body> {
        Arc::new(box_body(Point3::from(min), Point3::from(max), 1, tol()).unwrap())
    }

    fn cube(a: f64, b: f64) -> Arc<Body> {
        block([a; 3], [b; 3])
    }

    const TARGET: BodyId = BodyId {
        feature: FeatureId(1),
        index: 0,
    };

    fn feature(kind: FeatureKind) -> Feature {
        Feature {
            id: FeatureId(2),
            name: "Feature2".into(),
            kind,
            suppressed: false,
        }
    }

    fn boolean(operation: Operation) -> Feature {
        feature(FeatureKind::Boolean(BooleanFeature {
            target: BodyRef(TARGET),
            tools: vec![],
            operation,
            keep_tools: false,
        }))
    }

    /// The checks of `f` as if its evaluation had produced these bodies.
    fn check(
        f: &Feature,
        created: Vec<Arc<Body>>,
        modified: Vec<Arc<Body>>,
        promises: Vec<Promise>,
    ) -> Outcome {
        let def = DocumentDef::default();
        let results = HashMap::new();
        let params = HashMap::new();
        let memos = std::sync::Mutex::new(HashMap::new());
        let outcomes = Default::default();
        let ctx = Ctx {
            def: &def,
            active: &[],
            results: &results,
            params: &params,
            tol: tol(),
            profile_memos: &memos,
            outcomes: &outcomes,
            preview: false,
        };
        let created: Vec<(BodyId, Arc<Body>)> = created
            .into_iter()
            .enumerate()
            .map(|(i, b)| (BodyId::new(f.id, i as u32), b))
            .collect();
        let modified: Vec<(BodyId, Arc<Body>)> =
            modified.into_iter().map(|b| (TARGET, b)).collect();
        let mut messages = Vec::new();
        let mut warning = false;
        let r = run(
            &ctx,
            f,
            &created,
            &modified,
            &promises,
            &mut messages,
            &mut warning,
        );
        (r, messages, warning)
    }

    fn failure(o: &Outcome) -> &str {
        match &o.0 {
            Err((m, _)) => m,
            Ok(_) => panic!("expected a failure: {:?}", o.1),
        }
    }

    const ON: Piece = Piece::Modified(TARGET);

    #[test]
    fn a_correct_cut_passes_with_its_volume() {
        let before = cube(0.0, 2.0);
        let tool = cube(1.0, 3.0);
        let after = cad_model::boolean(&before, &tool, cad_model::BoolOp::Subtract, 2).unwrap();
        let o = check(
            &boolean(Operation::Cut),
            vec![],
            vec![Arc::new(after)],
            vec![Promise::shrinks("the cut", ON, before, vec![tool])],
        );
        let checks = o.0.expect("passes");
        assert!(!o.2, "{:?}", o.1);
        assert_eq!(checks.len(), 1);
        let (id, c) = &checks[0];
        assert_eq!(*id, TARGET);
        assert!(c.valid() && c.solid, "{c:?}");
        assert!((c.volume.unwrap() - 7.0).abs() < 1e-9, "{c:?}");
    }

    #[test]
    fn a_cut_that_makes_the_body_larger_fails() {
        let o = check(
            &boolean(Operation::Cut),
            vec![],
            vec![cube(0.0, 2.0)],
            vec![Promise::shrinks("the cut", ON, cube(0.0, 1.0), vec![])],
        );
        let m = failure(&o);
        assert!(
            m.contains("the cut made Body larger: 1.0 mm³ before, 8.0 mm³ after"),
            "{m}"
        );
        // The checks say it too.
        let (_, checks) = o.0.as_ref().unwrap_err();
        assert!(!checks[0].1.valid());
        assert!(checks[0].1.problems[0].contains("larger"), "{checks:?}");
    }

    #[test]
    fn a_cut_cannot_remove_more_than_its_tools_hold() {
        let o = check(
            &boolean(Operation::Cut),
            vec![],
            vec![cube(0.0, 1.0)],
            vec![Promise::shrinks(
                "the cut",
                ON,
                cube(0.0, 2.0),
                vec![cube(0.0, 0.5)],
            )],
        );
        let m = failure(&o);
        assert!(
            m.contains("removed more from Body than its tools hold"),
            "{m}"
        );
    }

    #[test]
    fn a_join_keeps_between_its_parts_and_their_sum() {
        let join = boolean(Operation::Join);
        // Smaller than the body before.
        let o = check(
            &join,
            vec![],
            vec![cube(0.0, 1.0)],
            vec![Promise::grows("the join", ON, cube(0.0, 2.0), vec![])],
        );
        assert!(failure(&o).contains("the join made Body smaller"), "{o:?}");
        // Smaller than a tool.
        let o = check(
            &join,
            vec![],
            vec![cube(0.0, 1.0)],
            vec![Promise::grows(
                "the join",
                ON,
                cube(0.0, 0.5),
                vec![cube(0.0, 2.0)],
            )],
        );
        assert!(failure(&o).contains("smaller than a tool"), "{o:?}");
        // Larger than both together.
        let o = check(
            &join,
            vec![],
            vec![cube(0.0, 3.0)],
            vec![Promise::grows(
                "the join",
                ON,
                cube(0.0, 1.0),
                vec![cube(5.0, 6.0)],
            )],
        );
        assert!(
            failure(&o).contains("larger than its parts together"),
            "{o:?}"
        );
        // Two blocks side by side joined into one: fine.
        let a = block([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        let b = block([1.0, 0.0, 0.0], [2.0, 1.0, 1.0]);
        let ab = cad_model::boolean(&a, &b, cad_model::BoolOp::Union, 2).unwrap();
        let o = check(
            &join,
            vec![],
            vec![Arc::new(ab)],
            vec![Promise::grows("the join", ON, a, vec![b])],
        );
        assert!(o.0.is_ok() && !o.2, "{o:?}");
    }

    #[test]
    fn an_intersection_is_no_larger_than_either_input() {
        let o = check(
            &boolean(Operation::Intersect),
            vec![],
            vec![cube(0.0, 1.5)],
            vec![Promise::within(ON, cube(0.0, 2.0), cube(0.0, 1.0))],
        );
        assert!(failure(&o).contains("larger than the tool"), "{o:?}");
        let o = check(
            &boolean(Operation::Intersect),
            vec![],
            vec![cube(0.0, 1.5)],
            vec![Promise::within(ON, cube(0.0, 1.0), cube(0.0, 2.0))],
        );
        assert!(failure(&o).contains("larger than Body was"), "{o:?}");
    }

    fn split() -> Feature {
        feature(FeatureKind::Transform(TransformFeature::Split {
            body: BodyRef(TARGET),
            plane: crate::feature::PlaneRef::XY,
            line: None,
            offset: None,
            angle: None,
        }))
    }

    #[test]
    fn split_pieces_add_up_and_stay_on_their_sides() {
        let plane = Plane::new(Vec3::new(0.0, 0.0, 1.0), Vec3::Z);
        let promise = |above| {
            vec![Promise::split(
                above,
                Piece::Created(0),
                cube(0.0, 2.0),
                plane,
            )]
        };
        // Right.
        let o = check(
            &split(),
            vec![block([0.0, 0.0, 0.0], [2.0, 2.0, 1.0])],
            vec![block([0.0, 0.0, 1.0], [2.0, 2.0, 2.0])],
            promise(ON),
        );
        assert!(o.0.is_ok() && !o.2, "{o:?}");
        // The upper piece reaches below the plane, and the pieces are more
        // than the body.
        let o = check(
            &split(),
            vec![block([0.0, 0.0, 0.0], [2.0, 2.0, 1.0])],
            vec![block([0.0, 0.0, 0.5], [2.0, 2.0, 2.0])],
            promise(ON),
        );
        let m = failure(&o);
        assert!(
            m.contains("Body reaches 0.500 mm across the cutting plane"),
            "{m}"
        );
        assert!(
            m.contains("do not add up to the body: 8.0 mm³ before, 6.0 mm³ + 4.0 mm³ after"),
            "{m}"
        );
        // One piece empty, the other the whole body (a split that lost the
        // plane): the volumes add up, but it fails.
        let o = check(
            &split(),
            vec![cube(0.0, 2.0)],
            vec![Arc::new(Body::new())],
            promise(ON),
        );
        let m = failure(&o);
        assert!(m.contains("Body came out empty (no faces)"), "{m}");
        assert!(m.contains("across the cutting plane"), "{m}");
        let (_, checks) = o.0.as_ref().unwrap_err();
        assert!(
            checks
                .iter()
                .any(|(id, c)| *id == TARGET && c.faces == 0 && !c.valid()),
            "{checks:?}"
        );
    }

    #[test]
    fn an_inside_out_solid_fails_but_an_imported_one_is_reported() {
        let mut inv = box_body(Vec3::ZERO, Vec3::ONE, 1, tol()).unwrap();
        inv.reverse_all();
        let inv = Arc::new(inv);
        let prim = feature(FeatureKind::Primitive(
            crate::feature::PrimitiveFeature::Box {
                corner: Vec3::ZERO,
                size: ["1".into(), "1".into(), "1".into()],
            },
        ));
        let o = check(&prim, vec![inv.clone()], vec![], vec![]);
        assert!(failure(&o).contains("inside out"), "{o:?}");
        let import = feature(FeatureKind::Import(ImportFeature {
            source: "part.step".into(),
            bodies: vec![],
            brep: None,
            meshes: vec![],
            snapshot_ids: None,
        }));
        let o = check(&import, vec![inv], vec![], vec![]);
        let checks = o.0.expect("an import is never failed");
        assert!(o.2, "a warning");
        assert!(o.1[0].contains("inside out"), "{:?}", o.1);
        assert!(!checks[0].1.valid());
    }

    #[test]
    fn other_problems_keep_the_result_with_a_warning() {
        // Two boxes overlapping in one body: faces inside the other box.
        let mut b = box_body(Vec3::ZERO, Vec3::splat(2.0), 1, tol()).unwrap();
        b.absorb(box_body(Vec3::new(1.0, -1.0, -1.0), Vec3::splat(3.0), 2, tol()).unwrap());
        let prim = feature(FeatureKind::Primitive(
            crate::feature::PrimitiveFeature::Box {
                corner: Vec3::ZERO,
                size: ["1".into(), "1".into(), "1".into()],
            },
        ));
        let o = check(&prim, vec![Arc::new(b)], vec![], vec![]);
        let checks = o.0.expect("kept");
        assert!(o.2);
        assert!(o.1[0].contains("points into the material"), "{:?}", o.1);
        assert!(!checks[0].1.valid());
    }

    #[test]
    fn a_promise_on_an_input_that_is_not_a_solid_is_not_checked() {
        let mut inv = box_body(Vec3::ZERO, Vec3::splat(2.0), 1, tol()).unwrap();
        inv.reverse_all();
        let o = check(
            &boolean(Operation::Cut),
            vec![],
            vec![cube(0.0, 3.0)],
            vec![Promise::shrinks("the cut", ON, Arc::new(inv), vec![])],
        );
        assert!(o.0.is_ok() && !o.2, "{o:?}");
    }

    #[test]
    fn rigid_moves_and_construction_are_not_measured() {
        let mv = feature(FeatureKind::Transform(TransformFeature::Move {
            bodies: vec![BodyRef(TARGET)],
            translation: Vec3::X,
            axis_origin: Vec3::ZERO,
            axis: Vec3::Z,
            angle: "0".into(),
            copy: false,
        }));
        let mut inv = box_body(Vec3::ZERO, Vec3::ONE, 1, tol()).unwrap();
        inv.reverse_all();
        let o = check(&mv, vec![], vec![Arc::new(inv.clone())], vec![]);
        assert!(o.0.unwrap().is_empty() && !o.2);
        // The snapshot of direct modelling holds bodies checked already.
        let snapshot = feature(FeatureKind::Import(ImportFeature {
            source: "Direct Edit".into(),
            bodies: vec![],
            brep: None,
            meshes: vec![],
            snapshot_ids: Some(vec![TARGET]),
        }));
        let o = check(&snapshot, vec![Arc::new(inv.clone())], vec![], vec![]);
        assert!(o.0.unwrap().is_empty() && !o.2);
        // A form gets the topology checks only, and fails when empty.
        let form = feature(FeatureKind::Form(crate::feature::FormFeature::default()));
        let o = check(&form, vec![Arc::new(inv)], vec![], vec![]);
        let checks = o.0.expect("not measured");
        assert!(!o.2 && checks[0].1.valid() && checks[0].1.volume.is_none());
        let o = check(&form, vec![Arc::new(Body::new())], vec![], vec![]);
        assert!(failure(&o).contains("came out empty"), "{o:?}");
    }

    #[test]
    fn caps_bring_curved_volumes_close_to_the_exact_ones() {
        use cad_model::generators::{sphere, torus};
        use std::f64::consts::PI;
        let frame = Frame::from_normal(Vec3::ZERO, Vec3::Z);
        let cases = [
            (
                cylinder_body(frame, 10.0, 20.0, 1, tol()).unwrap(),
                PI * 100.0 * 20.0,
            ),
            (
                sphere(Vec3::ZERO, 30.0, 1, tol()).unwrap(),
                4.0 / 3.0 * PI * 27000.0,
            ),
            (
                torus(&frame, 40.0, 6.0, 1, tol()).unwrap(),
                2.0 * PI * PI * 40.0 * 36.0,
            ),
        ];
        for (body, exact) in cases {
            let (c, mesh) = measure(&body);
            let raw = cad_brep::mass_props(&mesh).volume;
            let v = c.volume.unwrap();
            // The caps take away nearly all of the chords' error.
            assert!(
                (v - exact).abs() < 1e-5 * exact && (raw - exact).abs() > 100.0 * (v - exact).abs(),
                "raw {raw}, with caps {v}, exact {exact}"
            );
        }
        // A pocket in the top of a cylinder: the slack is held to a
        // fraction of what the chords alone could be off by.
        let cyl = cylinder_body(frame, 10.0, 20.0, 1, tol()).unwrap();
        let tool = box_body(
            Vec3::new(-2.0, -2.0, 15.0),
            Vec3::new(2.0, 2.0, 25.0),
            3,
            tol(),
        )
        .unwrap();
        let after = cad_model::boolean(&cyl, &tool, cad_model::BoolOp::Subtract, 4).unwrap();
        let (a, _) = measure(&cyl);
        let (b, _) = measure(&after);
        let chords = TessTol::default().chord * 2.0 * 2.0 * PI * 10.0 * 20.0;
        let s = slack(&[&b], &[&a]);
        assert!(s < 0.1 * chords, "slack {s} against {chords}");
        let removed = a.volume.unwrap() - b.volume.unwrap();
        assert!((removed - 80.0).abs() < s, "{removed}");
    }

    #[test]
    fn the_slack_counts_only_the_curved_faces_that_differ() {
        let c = cylinder_body(Frame::from_normal(Vec3::ZERO, Vec3::Z), 1.0, 2.0, 1, tol()).unwrap();
        let (cyl, _) = measure(&c);
        let (bx, _) = measure(&box_body(Vec3::ZERO, Vec3::ONE, 1, tol()).unwrap());
        let floor = |v: f64| 1e-6 * v + 1e-6;
        let vc = cyl.volume.unwrap();
        // Identical faces cancel; planar ones are exact.
        assert!((slack(&[&cyl], &[&cyl]) - floor(2.0 * vc)).abs() < 1e-12);
        assert!((slack(&[&bx], &[&cyl]) - floor(vc + 1.0)).abs() > 1e-3);
        let side: f64 = cyl.faces_seen.iter().map(|f| f.curved_area).sum();
        assert!((side - 4.0 * std::f64::consts::PI).abs() < 0.05, "{side}");
        let cap: f64 = cyl.faces_seen.iter().map(|f| f.cap).sum();
        assert!(cap > 0.0, "a convex face's chords cut under it");
        let expected = 0.05 * cap + 0.01 * TessTol::default().chord * side + floor(vc + 1.0);
        assert!((slack(&[&bx], &[&cyl]) - expected).abs() < 1e-9);
    }
}

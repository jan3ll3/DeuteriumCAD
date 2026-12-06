//! Automatic constraints and dimensions: **AutoConstrain** (which
//! **Finish with AutoConstrain** runs too) and **Fully Define
//! Sketch**.
//!
//! [`auto_constrain`] adds the geometric constraints that the geometry
//! already satisfies within a tolerance; [`auto_dimension`] adds driving
//! dimensions until nothing can move any more. Neither adds anything the
//! solver does not accept: every candidate is added on its own to a copy of
//! the sketch, the copy is solved, and the candidate is kept only when
//!
//! * the sketch still solves,
//! * the rank of the system grew by every equation the candidate brings:
//!   the degrees of freedom went down and no redundant equation appeared
//!   ([`SolveResult::redundant`](crate::SolveResult::redundant)), so a
//!   constraint that the others imply is skipped (two horizontal lines are
//!   parallel already, the opposite sides of a rectangle are equal already),
//! * no point and no radius moved more than twice the gap the candidate
//!   closes (measured on the geometry as it is when the candidate is tried),
//!   so a candidate the solver could only satisfy by rearranging the sketch
//!   is refused.
//!
//! The copy holds only the *parts* of the sketch the candidate touches:
//! entities that share no variable, directly or through constraints, form
//! separate blocks of the solver's system (reference geometry is pinned and
//! ties nothing together), so solving those parts decides the candidate
//! exactly as solving the whole sketch would, at the cost of the parts. One
//! solve of the whole sketch at the end confirms that the counts add up;
//! should they not, the run is repeated with whole-sketch copies. A
//! candidate found to hold already teaches the rules what is implied, so
//! its relatives are not tried one by one.
//!
//! Most candidates on a large drawing hold already (a dimension measures
//! its value; the sides of an imported outline are as parallel and equal
//! as its gaps, closed first, left them): solving with such a candidate
//! moves nothing, and only the rank decides it. Those are decided without a
//! solve, from a factorization of the Jacobian kept up to date as
//! constraints are added (`solver::Incremental`: the candidate's rows are
//! rotated into the sparse QR factor of the blocks they touch), where the
//! rank comes out clearly; the others are solved as above. The decisions,
//! the constraints and dimensions added, their values and the geometry are
//! the same either way (`candidates_decided_without_a_solve_are_decided_as_the_solver_decides`).
//! Candidates are found pair by pair with each line's direction and
//! classes worked out once per rule, and the angle dimensions look at the
//! lines that meet, so the rules find what they did, in the same order,
//! without going through every pair the slow way.
//!
//! Candidates are tried in a fixed order: by kind in the order of
//! [`AutoKind::ALL`], then by entity id (pairs and triples in lexicographic
//! order), so the result depends on nothing but the sketch and the options
//! (no hash order, no threads).
//!
//! # Inference rules of [`auto_constrain`]
//!
//! The tolerances are those of [`AutoConstrainOptions::tol`]: `linear` (mm)
//! for gaps and sizes, `angular` (radians) for directions. Every rule is
//! tested on the geometry the call started with; a gap must in addition be
//! at most a quarter of the size of the curves it joins (line length,
//! radius), so a large tolerance cannot collapse small features. Pairs whose
//! entities are all reference geometry (the origin, projected curves) are
//! skipped: the solver pins them.
//!
//! | Kind | Candidates | Test |
//! |------|------------|------|
//! | coincident | two points (end points, centres, free points, the origin) not on the same curve and not both centres | distance ≤ `linear` |
//! | concentric | two circles, arcs or ellipses | centres ≤ `linear` apart |
//! | midpoint | a point and a line it does not end | distance to the midpoint ≤ `linear` |
//! | point_on_curve | a point and a line, circle, arc or ellipse it does not belong to, away from the curve's ends | distance to the curve ≤ `linear` |
//! | tangent | a line and an arc, or two arcs, meeting at a shared or coincident end point | the directions at the joint differ by ≤ `angular` |
//! | collinear | two lines that do not meet | directions within `angular`, every end within `linear` of the other carrier line; lines already parallel get the start of the second on the first instead (one equation, not a redundant pair) |
//! | symmetric | two points off a construction line | the mirror image of the first is ≤ `linear` from the second |
//! | horizontal, vertical | a line (or an ellipse's major axis) | within `angular` of the axis |
//! | parallel | two lines | directions within `angular` |
//! | perpendicular | two lines that meet (shared or coincident end points, or an end on the other line) | within `angular` of a right angle |
//! | equal | two lines; two circles or arcs | lengths or radii within `linear` |
//!
//! The order makes the stronger statement win: a coincidence before the
//! tangency at that joint, collinear before horizontal (two collinear
//! horizontal lines get collinear and one horizontal, not two horizontals
//! and a redundant collinear), symmetric before the horizontal of a line it
//! mirrors, parallel and perpendicular after horizontal/vertical.
//!
//! # Dimension scheme of [`auto_dimension`]
//!
//! Only entities that are still under-constrained are dimensioned, and only
//! with measured values (nothing moves):
//!
//! 1. **Sizes**: a circle gets its diameter, an arc its radius, an ellipse
//!    the distance from its centre to its major-axis end and its minor
//!    radius; a horizontal (vertical) line the horizontal (vertical) distance
//!    between its ends, any other line its length. Curves held equal share
//!    the size of the first one.
//! 2. **Angles**: a line that is not horizontal or vertical gets the angle
//!    to a line it meets (a horizontal or vertical one first), or else to
//!    the first horizontal or vertical line of the sketch.
//! 3. **Positions**: the key points (line ends, centres, arc ends, ellipse
//!    axis ends, spline points, free points) get horizontal and vertical
//!    distances from the datum (the origin unless told otherwise): every one
//!    from the datum in the *baseline* scheme, nearest first; from the
//!    previous point along the axis in the *chain* scheme. An offset within
//!    `linear` of zero becomes an alignment (vertical points for a shared x,
//!    horizontal points for a shared y) instead of a zero dimension.

use crate::constraint::{ConstraintId, ConstraintKind as K};
use crate::entity::{CurveGeom, Entity, EntityId, Sketch, closest_on};
use crate::solver::{Decision, Incremental, SolveStatus, solve, solve_counts};
use cad_math::{Aabb2, LINEAR_TOL, PARAM_TOL, Point2, Tolerance, Vec2};
use std::collections::{HashMap, HashSet};
use std::f64::consts::FRAC_PI_2;
use std::hash::Hash;
use std::mem::{Discriminant, discriminant};

/// Distance tolerance of the default options, in mm.
pub const DEFAULT_TOLERANCE: f64 = 0.01;
/// Angle tolerance of the default options, in degrees.
pub const DEFAULT_ANGLE_DEG: f64 = 0.5;

/// The default tolerances: [`DEFAULT_TOLERANCE`] and [`DEFAULT_ANGLE_DEG`].
pub fn default_tolerance() -> Tolerance {
    Tolerance {
        linear: DEFAULT_TOLERANCE,
        angular: DEFAULT_ANGLE_DEG.to_radians(),
        param: PARAM_TOL,
    }
}

/// A candidate may move geometry up to this many times the gap it closes
/// (one side of a gap can be held while the other moves, and the solver
/// spreads a correction over connected geometry); more is a rearrangement.
const MOVE_FACTOR: f64 = 2.0;

/// Motion up to this is solver noise (mm).
const MOVE_FLOOR: f64 = 10.0 * LINEAR_TOL;

/// A gap may be at most this fraction of the size of the curves it joins.
const LOCAL: f64 = 0.25;

// ---------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------

/// A kind of geometric constraint [`auto_constrain`] infers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AutoKind {
    /// Points that (nearly) coincide.
    Coincident,
    /// Circles, arcs and ellipses with (nearly) the same centre.
    Concentric,
    /// A point at (or near) the middle of a line.
    Midpoint,
    /// A point on (or near) a line, circle, arc or ellipse, away from its
    /// ends.
    PointOnCurve,
    /// A line and an arc, or two arcs, that meet with (nearly) the same
    /// direction.
    Tangent,
    /// Two lines on (nearly) one carrier line.
    Collinear,
    /// Two points that are (nearly) mirror images about a construction line.
    Symmetric,
    /// A (nearly) horizontal line or ellipse axis.
    Horizontal,
    /// A (nearly) vertical line or ellipse axis.
    Vertical,
    /// Two (nearly) parallel lines.
    Parallel,
    /// Two lines that meet at (nearly) a right angle.
    Perpendicular,
    /// Two lines of (nearly) the same length, or two circles or arcs of
    /// (nearly) the same radius.
    Equal,
}

impl AutoKind {
    /// Every kind, in the order [`auto_constrain`] tries them.
    pub const ALL: [AutoKind; 12] = [
        AutoKind::Coincident,
        AutoKind::Concentric,
        AutoKind::Midpoint,
        AutoKind::PointOnCurve,
        AutoKind::Tangent,
        AutoKind::Collinear,
        AutoKind::Symmetric,
        AutoKind::Horizontal,
        AutoKind::Vertical,
        AutoKind::Parallel,
        AutoKind::Perpendicular,
        AutoKind::Equal,
    ];

    /// Name of the kind, as `sketch.constrain` spells the constraint.
    pub fn name(self) -> &'static str {
        match self {
            AutoKind::Coincident => "coincident",
            AutoKind::Concentric => "concentric",
            AutoKind::Midpoint => "midpoint",
            AutoKind::PointOnCurve => "point_on_curve",
            AutoKind::Tangent => "tangent",
            AutoKind::Collinear => "collinear",
            AutoKind::Symmetric => "symmetric",
            AutoKind::Horizontal => "horizontal",
            AutoKind::Vertical => "vertical",
            AutoKind::Parallel => "parallel",
            AutoKind::Perpendicular => "perpendicular",
            AutoKind::Equal => "equal",
        }
    }

    /// The kind with this name (case-insensitive; `-` and spaces count as
    /// `_`; `on_curve`, `colinear` and `symmetry` are accepted too).
    pub fn from_name(name: &str) -> Option<Self> {
        let key = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        match key.as_str() {
            "on_curve" => Some(AutoKind::PointOnCurve),
            "colinear" => Some(AutoKind::Collinear),
            "symmetry" => Some(AutoKind::Symmetric),
            _ => Self::ALL.into_iter().find(|k| k.name() == key),
        }
    }
}

/// Options of [`auto_constrain`].
#[derive(Clone, Debug, PartialEq)]
pub struct AutoConstrainOptions {
    /// The kinds to infer. The order does not matter: they are tried in the
    /// order of [`AutoKind::ALL`].
    pub kinds: Vec<AutoKind>,
    /// How far the geometry may be from satisfying a constraint: `linear`
    /// for gaps and sizes (mm), `angular` for directions (radians).
    pub tol: Tolerance,
}

impl Default for AutoConstrainOptions {
    fn default() -> Self {
        Self {
            kinds: AutoKind::ALL.to_vec(),
            tol: default_tolerance(),
        }
    }
}

/// What [`auto_constrain`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AutoConstrainResult {
    /// The constraints added, in the order they were added, with the rule
    /// that inferred each. (A collinear pair of lines that were parallel
    /// already is tied by a point-on-curve constraint.)
    pub added: Vec<(ConstraintId, AutoKind)>,
    /// Candidates handed to the solver.
    pub tried: usize,
    /// Candidates skipped because the constraints already there imply them.
    pub redundant: usize,
    /// Candidates refused because the sketch would no longer solve, or would
    /// have to move more than they explain.
    pub rejected: usize,
    /// Degrees of freedom before.
    pub dof_before: usize,
    /// Degrees of freedom after.
    pub dof_after: usize,
    /// The largest distance a point (or radius) moved, in mm.
    pub max_move: f64,
}

impl AutoConstrainResult {
    /// How many constraints of a kind were added.
    pub fn count(&self, kind: AutoKind) -> usize {
        self.added.iter().filter(|(_, k)| *k == kind).count()
    }
}

/// How [`auto_dimension`] places position dimensions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DimensionScheme {
    /// Every position is measured from the datum.
    #[default]
    Baseline,
    /// Positions are measured from the previous point along each axis,
    /// starting at the datum and going outwards on both sides of it.
    Chain,
}

impl DimensionScheme {
    /// Name of the scheme (`baseline`, `chain`).
    pub fn name(self) -> &'static str {
        match self {
            DimensionScheme::Baseline => "baseline",
            DimensionScheme::Chain => "chain",
        }
    }

    /// The scheme with this name (case-insensitive).
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "baseline" => Some(DimensionScheme::Baseline),
            "chain" => Some(DimensionScheme::Chain),
            _ => None,
        }
    }
}

/// Options of [`auto_dimension`].
#[derive(Clone, Debug, PartialEq)]
pub struct AutoDimensionOptions {
    /// Entities to dimension: a curve gets its size and the positions of
    /// its key points, a point its position. Empty: every entity of the
    /// sketch (fully constrained ones get nothing).
    pub entities: Vec<EntityId>,
    /// The point positions are measured from; `None` for the sketch origin
    /// ([`Sketch::ORIGIN`]), or the first key point in a sketch without one.
    /// A datum that can move is first located from the origin.
    pub datum: Option<EntityId>,
    /// Baseline or chain positions.
    pub scheme: DimensionScheme,
    /// `linear`: an offset this small becomes an alignment instead of a
    /// dimension; `angular`: lines this close to parallel get no angle.
    pub tol: Tolerance,
}

impl Default for AutoDimensionOptions {
    fn default() -> Self {
        Self {
            entities: Vec::new(),
            datum: None,
            scheme: DimensionScheme::default(),
            tol: default_tolerance(),
        }
    }
}

/// What [`auto_dimension`] did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AutoDimensionResult {
    /// The driving dimensions added, in order.
    pub dimensions: Vec<ConstraintId>,
    /// Alignments added where an offset was zero (horizontal or vertical
    /// points).
    pub constraints: Vec<ConstraintId>,
    /// The datum the positions were measured from.
    pub datum: Option<EntityId>,
    /// Candidates handed to the solver.
    pub tried: usize,
    /// Candidates skipped because the geometry they measure is determined
    /// already.
    pub redundant: usize,
    /// Candidates refused because the sketch would no longer solve.
    pub rejected: usize,
    /// Degrees of freedom before.
    pub dof_before: usize,
    /// Degrees of freedom after (0: fully defined).
    pub dof_after: usize,
}

/// Why an automatic constraint or dimension run did nothing.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AutoError {
    /// The sketch does not solve as it is.
    #[error("the sketch does not solve ({0:?}); resolve its conflicting constraints first")]
    Unsolvable(SolveStatus),
    /// A named entity does not exist.
    #[error("entity {0:?} does not exist in the sketch")]
    UnknownEntity(EntityId),
    /// An argument is out of range.
    #[error("{0}")]
    Invalid(String),
}

fn check_tol(tol: &Tolerance) -> Result<(), AutoError> {
    if !(tol.linear.is_finite() && tol.linear >= 0.0) {
        return Err(AutoError::Invalid(
            "the distance tolerance must be a finite length of 0 or more".into(),
        ));
    }
    if !(tol.angular.is_finite() && (0.0..=FRAC_PI_2 / 2.0).contains(&tol.angular)) {
        return Err(AutoError::Invalid(
            "the angle tolerance must be between 0 and 45 degrees".into(),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------
// Trying candidates
// ---------------------------------------------------------------------

/// Positions of the points and the radius-like variables, to measure motion.
#[derive(Clone, Debug, Default)]
struct Snapshot {
    points: HashMap<EntityId, Point2>,
    sizes: HashMap<EntityId, f64>,
}

impl Snapshot {
    fn of(sk: &Sketch) -> Self {
        let mut s = Snapshot::default();
        for (id, e) in &sk.entities {
            match e {
                Entity::Point { pos } => {
                    s.points.insert(*id, *pos);
                }
                Entity::Circle { radius, .. } => {
                    s.sizes.insert(*id, *radius);
                }
                Entity::Ellipse { minor, .. } => {
                    s.sizes.insert(*id, *minor);
                }
                _ => {}
            }
        }
        s
    }

    /// The largest change of a point or a size from `self` to `sk`
    /// (infinite when something became NaN).
    fn moved(&self, sk: &Sketch) -> f64 {
        let mut most = 0.0f64;
        for (id, e) in &sk.entities {
            let d = match e {
                Entity::Point { pos } => self.points.get(id).map(|p| p.distance(*pos)),
                Entity::Circle { radius, .. } => self.sizes.get(id).map(|r| (r - radius).abs()),
                Entity::Ellipse { minor, .. } => self.sizes.get(id).map(|r| (r - minor).abs()),
                _ => None,
            };
            match d {
                Some(d) if d.is_nan() => return f64::INFINITY,
                Some(d) => most = most.max(d),
                None => {}
            }
        }
        most
    }

    /// Takes over the positions and sizes of the entities of `sk` (not of
    /// its reference geometry, which [`write_back`] leaves alone too).
    fn update(&mut self, sk: &Sketch) {
        let new = Snapshot::of(sk);
        let keep = |id: &EntityId| !sk.is_reference(*id);
        self.points
            .extend(new.points.into_iter().filter(|(id, _)| keep(id)));
        self.sizes
            .extend(new.sizes.into_iter().filter(|(id, _)| keep(id)));
    }
}

/// Copies the solved geometry of `from` (all of a sketch, or some of its
/// parts) into `to`. Reference geometry is left alone: the solver pins it.
fn write_back(to: &mut Sketch, from: &Sketch) {
    for (id, e) in &from.entities {
        if from.is_reference(*id) {
            continue;
        }
        match (e, to.entities.get_mut(id)) {
            (Entity::Point { pos }, Some(Entity::Point { pos: dst })) => *dst = *pos,
            (Entity::Circle { radius, .. }, Some(Entity::Circle { radius: dst, .. })) => {
                *dst = *radius;
            }
            (Entity::Ellipse { minor, .. }, Some(Entity::Ellipse { minor: dst, .. })) => {
                *dst = *minor;
            }
            _ => {}
        }
    }
    to.update_driven();
}

#[cfg(test)]
thread_local! {
    /// Tests: decide every candidate with the solver (see
    /// [`ExactTrials`]).
    static EXACT_TRIALS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Tests: how many candidates were decided without a solve.
    static DECIDED_WITHOUT_SOLVE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many candidates were decided without a solve on this thread (tests).
#[cfg(test)]
pub(crate) fn decided_without_solve() -> usize {
    DECIDED_WITHOUT_SOLVE.with(|c| c.get())
}

/// While alive, every candidate is decided by solving the parts it touches,
/// none by [`Incremental`], so tests can compare the two (dropping it
/// restores the default).
#[cfg(test)]
pub(crate) struct ExactTrials(bool);

#[cfg(test)]
impl ExactTrials {
    pub(crate) fn set() -> Self {
        Self(EXACT_TRIALS.with(|c| c.replace(true)))
    }
}

#[cfg(test)]
impl Drop for ExactTrials {
    fn drop(&mut self) {
        EXACT_TRIALS.with(|c| c.set(self.0));
    }
}

/// Are candidates that hold already decided without a solve?
fn fast_decisions() -> bool {
    #[cfg(test)]
    if EXACT_TRIALS.with(|c| c.get()) {
        return false;
    }
    true
}

/// Id of the candidate in a trial copy of the sketch (no real constraint
/// gets it).
const TRIAL: ConstraintId = ConstraintId(u32::MAX);

/// How a candidate fared with the solver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    /// Added.
    Accepted(ConstraintId),
    /// Every equation it brings is implied by the constraints already there
    /// (it holds already: two horizontal lines are parallel).
    Implied,
    /// Some of its equations are implied, others are not: it would make the
    /// sketch redundant.
    Redundant,
    /// The sketch would not solve, or would move too far.
    Rejected,
}

/// The parts of a sketch that share no variables: a curve and its points
/// are one part, and every active constraint joins the parts of the
/// entities it relates. Reference geometry belongs to no part (the solver
/// pins it, so it ties nothing together); it is copied into every part
/// that uses it. The solver's system is block diagonal over the parts, so
/// solving the parts a candidate touches decides it exactly as solving the
/// whole sketch would, at a fraction of the cost.
#[derive(Clone, Debug, Default)]
struct Parts {
    root: HashMap<EntityId, EntityId>,
    members: HashMap<EntityId, Vec<EntityId>>,
    /// Degrees of freedom and redundant equations of a part, by root.
    counts: HashMap<EntityId, (usize, usize)>,
    /// The active constraints that refer to each entity, so a part's
    /// constraints are found without going through the whole sketch.
    uses: HashMap<EntityId, Vec<ConstraintId>>,
}

impl Parts {
    fn of(sk: &Sketch) -> Self {
        let mut p = Parts::default();
        for id in sk.entities.keys() {
            if !sk.is_reference(*id) {
                p.root.insert(*id, *id);
                p.members.insert(*id, vec![*id]);
            }
        }
        for (id, e) in &sk.entities {
            for q in e.points() {
                p.merge(*id, q);
            }
        }
        for (cid, c) in &sk.constraints {
            if c.is_active() {
                p.merge_all(&c.kind.references());
                p.note(*cid, &c.kind);
            }
        }
        p
    }

    /// Records the active constraint `id` of kind `k` in [`Parts::uses`].
    fn note(&mut self, id: ConstraintId, k: &K) {
        let mut refs = k.references();
        refs.sort();
        refs.dedup();
        for r in refs {
            self.uses.entry(r).or_default().push(id);
        }
    }

    /// Joins the parts of `a` and `b` (reference geometry joins nothing);
    /// returns the root of the joined part. The larger part keeps its root
    /// (the smaller id on a tie), so the result does not depend on hashing.
    fn merge(&mut self, a: EntityId, b: EntityId) -> Option<EntityId> {
        let (ra, rb) = (*self.root.get(&a)?, *self.root.get(&b)?);
        if ra == rb {
            return Some(ra);
        }
        let (la, lb) = (self.members[&ra].len(), self.members[&rb].len());
        let (keep, gone) = if la > lb || (la == lb && ra < rb) {
            (ra, rb)
        } else {
            (rb, ra)
        };
        let moved = self.members.remove(&gone).unwrap_or_default();
        for m in &moved {
            self.root.insert(*m, keep);
        }
        self.members.entry(keep).or_default().extend(moved);
        self.counts.remove(&keep);
        self.counts.remove(&gone);
        Some(keep)
    }

    fn merge_all(&mut self, ids: &[EntityId]) -> Option<EntityId> {
        let mut root: Option<EntityId> = None;
        for id in ids {
            root = match root {
                None => self.root.get(id).copied(),
                Some(r) => self.merge(r, *id).or(Some(r)),
            };
        }
        root
    }

    /// The parts a constraint touches, in id order.
    fn roots_of(&self, k: &K) -> Vec<EntityId> {
        let mut r: Vec<EntityId> = k
            .references()
            .iter()
            .filter_map(|e| self.root.get(e).copied())
            .collect();
        r.sort();
        r.dedup();
        r
    }

    /// The parts `roots` as a sketch of their own: their entities and active
    /// constraints and the reference geometry these (and `also`, the
    /// entities of a candidate) use, in the order of `sk`. Reference
    /// geometry is pinned, so it adds no freedom and no redundancy: the
    /// counts of the parts add up whatever reference geometry comes along.
    fn sketch_of(&self, sk: &Sketch, roots: &[EntityId], also: &[EntityId]) -> Sketch {
        let keep: HashSet<EntityId> = roots
            .iter()
            .filter_map(|r| self.members.get(r))
            .flatten()
            .copied()
            .collect();
        let mut extra: HashSet<EntityId> = also
            .iter()
            .filter(|id| !keep.contains(id))
            .copied()
            .collect();
        // The active constraints on the parts, in the order of the sketch.
        let mut cids: Vec<(usize, ConstraintId)> = keep
            .iter()
            .filter_map(|e| self.uses.get(e))
            .flatten()
            .filter_map(|cid| Some((sk.constraints.get_index_of(cid)?, *cid)))
            .collect();
        cids.sort_unstable();
        cids.dedup();
        let mut constraints = Vec::with_capacity(cids.len());
        for (_, cid) in cids {
            let c = &sk.constraints[&cid];
            extra.extend(
                c.kind
                    .references()
                    .into_iter()
                    .filter(|r| !keep.contains(r)),
            );
            constraints.push((cid, c.clone()));
        }
        let points: Vec<EntityId> = keep
            .iter()
            .chain(extra.iter())
            .filter_map(|id| sk.entities.get(id))
            .flat_map(|e| e.points())
            .collect();
        extra.extend(points.into_iter().filter(|p| !keep.contains(p)));
        // The entities, in the order of the sketch.
        let mut ids: Vec<(usize, EntityId)> = keep
            .iter()
            .chain(extra.iter())
            .filter_map(|id| Some((sk.entities.get_index_of(id)?, *id)))
            .collect();
        ids.sort_unstable();
        let mut sub = Sketch::new();
        for (_, id) in ids {
            sub.entities.insert(id, sk.entities[&id].clone());
            sub.meta
                .insert(id, sk.meta.get(&id).cloned().unwrap_or_default());
        }
        for (cid, c) in constraints {
            sub.constraints.insert(cid, c);
        }
        sub
    }

    /// Degrees of freedom and redundant equations of a part.
    fn counts(&mut self, sk: &Sketch, root: EntityId) -> (usize, usize) {
        if let Some(c) = self.counts.get(&root) {
            return *c;
        }
        let r = solve_counts(&mut self.sketch_of(sk, &[root], &[]));
        self.counts.insert(root, (r.dof, r.redundant));
        (r.dof, r.redundant)
    }
}

/// The sketch being constrained and the counts the next candidate is
/// judged against.
struct Engine {
    sk: Sketch,
    dof: usize,
    redundant: usize,
    /// Solve only the parts a candidate touches (`None`: the whole sketch,
    /// the fallback when the parts did not add up).
    parts: Option<Parts>,
    /// Decides the candidates that hold already without a solve (with the
    /// parts only; `None` for a sketch it does not handle).
    fast: Option<Incremental>,
    start: Snapshot,
    current: Snapshot,
    max_move: f64,
    /// How often the solver's geometry was taken over.
    moves: usize,
    tried: usize,
    redundant_count: usize,
    rejected_count: usize,
}

impl Engine {
    fn new(sk: Sketch, dof: usize, redundant: usize, local: bool) -> Self {
        let start = Snapshot::of(&sk);
        Self {
            parts: local.then(|| Parts::of(&sk)),
            fast: if local && fast_decisions() {
                Incremental::new(&sk)
            } else {
                None
            },
            current: start.clone(),
            start,
            sk,
            dof,
            redundant,
            max_move: 0.0,
            moves: 0,
            tried: 0,
            redundant_count: 0,
            rejected_count: 0,
        }
    }

    /// Adds `kind` to a copy of the sketch (of the parts it touches), solves
    /// it and keeps it when the sketch still solves, every new equation
    /// raised the rank and nothing moved more than twice the gap the
    /// constraint closes.
    fn try_add(&mut self, kind: K) -> Verdict {
        let verdict = self.decide_candidate(kind);
        // Tests: the system kept for the decisions without a solve is the
        // one the solver builds from the sketch, after every candidate.
        #[cfg(all(test, debug_assertions))]
        if let Some(fast) = &self.fast {
            assert!(fast.matches(&self.sk), "the system follows the sketch");
        }
        verdict
    }

    /// [`Engine::try_add`].
    fn decide_candidate(&mut self, kind: K) -> Verdict {
        self.tried += 1;
        let limit = MOVE_FACTOR * residual(&self.sk, &kind) + MOVE_FLOOR;
        let (mut trial, dof0, redundant0, roots) = match self.parts.as_mut() {
            Some(parts) => {
                let roots = parts.roots_of(&kind);
                if roots.is_empty() {
                    // Between pinned geometry only: nothing can give.
                    self.rejected_count += 1;
                    return Verdict::Rejected;
                }
                // A candidate the geometry satisfies already moves nothing:
                // the rank decides it, without a solve.
                if let Some(fast) = self.fast.as_mut()
                    && let Some(d) = fast.decide(&self.sk, &kind)
                {
                    #[cfg(test)]
                    DECIDED_WITHOUT_SOLVE.with(|c| c.set(c.get() + 1));
                    return match d {
                        Decision::Implied => {
                            self.redundant_count += 1;
                            Verdict::Implied
                        }
                        Decision::Redundant => {
                            self.redundant_count += 1;
                            Verdict::Redundant
                        }
                        Decision::Independent(n) => {
                            let id = self.sk.add_constraint(kind.clone());
                            fast.accept(&self.sk, id);
                            parts.note(id, &kind);
                            let known: Option<(usize, usize)> =
                                roots.iter().try_fold((0, 0), |(d, x), r| {
                                    let (dr, xr) = parts.counts.get(r)?;
                                    Some((d + dr, x + xr))
                                });
                            let root = parts.merge_all(&roots).unwrap_or(roots[0]);
                            if let Some((d, x)) = known {
                                parts.counts.insert(root, (d - n, x));
                            }
                            self.dof -= n;
                            Verdict::Accepted(id)
                        }
                    };
                }
                let (mut dof, mut redundant) = (0, 0);
                for r in &roots {
                    let (d, x) = parts.counts(&self.sk, *r);
                    dof += d;
                    redundant += x;
                }
                let sub = parts.sketch_of(&self.sk, &roots, &kind.references());
                (sub, dof, redundant, roots)
            }
            None => (self.sk.clone(), self.dof, self.redundant, Vec::new()),
        };
        trial
            .constraints
            .insert(TRIAL, crate::Constraint::new(kind.clone()));
        let r = solve_counts(&mut trial);
        if r.status != SolveStatus::Ok {
            self.rejected_count += 1;
            return Verdict::Rejected;
        }
        if r.redundant > redundant0 || r.dof >= dof0 {
            self.redundant_count += 1;
            return if r.dof >= dof0 {
                Verdict::Implied
            } else {
                Verdict::Redundant
            };
        }
        if self.current.moved(&trial) > limit {
            self.rejected_count += 1;
            return Verdict::Rejected;
        }
        self.max_move = self.max_move.max(self.start.moved(&trial));
        self.current.update(&trial);
        write_back(&mut self.sk, &trial);
        self.moves += 1;
        let id = self.sk.add_constraint(kind.clone());
        if let Some(parts) = self.parts.as_mut() {
            let root = parts.merge_all(&roots).unwrap_or(roots[0]);
            parts.counts.insert(root, (r.dof, r.redundant));
            parts.note(id, &kind);
        }
        // The system follows the geometry the solver left.
        if let Some(fast) = self.fast.as_mut()
            && !fast.sync(&self.sk, &trial, id)
        {
            self.fast = Incremental::new(&self.sk);
        }
        self.dof = self.dof + r.dof - dof0;
        self.redundant = self.redundant + r.redundant - redundant0;
        Verdict::Accepted(id)
    }

    /// Counts a candidate skipped without asking the solver.
    fn skip_implied(&mut self) {
        self.redundant_count += 1;
    }

    /// Do the parts add up: does the whole sketch solve with the degrees of
    /// freedom and redundant equations counted part by part? (Always true
    /// for whole-sketch trials.)
    fn consistent(&self) -> bool {
        if self.parts.is_none() {
            return true;
        }
        let r = solve_counts(&mut self.sk.clone());
        r.status == SolveStatus::Ok && r.dof == self.dof && r.redundant == self.redundant
    }
}

// ---------------------------------------------------------------------
// What the constraints already say
// ---------------------------------------------------------------------

/// Union-find over small copyable keys; the smaller key is the root.
#[derive(Clone, Debug)]
struct Uf<T> {
    parent: HashMap<T, T>,
}

impl<T> Default for Uf<T> {
    fn default() -> Self {
        Self {
            parent: HashMap::new(),
        }
    }
}

impl<T: Copy + Eq + Hash + Ord> Uf<T> {
    fn find(&self, mut x: T) -> T {
        while let Some(&p) = self.parent.get(&x) {
            x = p;
        }
        x
    }

    fn union(&mut self, a: T, b: T) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.parent.insert(ra.max(rb), ra.min(rb));
        }
    }

    fn same(&self, a: T, b: T) -> bool {
        a == b || self.find(a) == self.find(b)
    }
}

/// A direction class: the axes, or the direction of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Dir {
    Horizontal,
    Vertical,
    Line(EntityId),
}

/// What the active constraints imply already, so that candidates they make
/// redundant are skipped without asking the solver. Only true implications
/// are recorded; anything else is left to the solver.
#[derive(Clone, Debug, Default)]
struct Relations {
    /// Points that are one point: coincident points and (as centres)
    /// concentric curves.
    same: Uf<EntityId>,
    /// Points tied by coincident constraints: the joints the solver states
    /// tangency at.
    joint: Uf<EntityId>,
    /// Lines parallel to one another or to an axis.
    dir: Uf<Dir>,
    /// Direction classes at right angles.
    perp: Vec<(Dir, Dir)>,
    /// Lines on one carrier line.
    carrier: Uf<EntityId>,
    /// Lines of equal length; circles and arcs of equal radius.
    size: Uf<EntityId>,
    /// Active constraints by kind and sorted entities.
    existing: HashSet<(Discriminant<K>, Vec<EntityId>)>,
}

fn sorted_refs(k: &K) -> Vec<EntityId> {
    let mut r = k.references();
    r.sort();
    r
}

impl Relations {
    fn of(sk: &Sketch) -> Self {
        let mut r = Relations {
            perp: vec![(Dir::Horizontal, Dir::Vertical)],
            ..Default::default()
        };
        for c in sk.constraints.values() {
            if c.is_active() {
                r.record(sk, &c.kind);
            }
        }
        r
    }

    fn record(&mut self, sk: &Sketch, k: &K) {
        let is_point = |id: &EntityId| matches!(sk.entities.get(id), Some(Entity::Point { .. }));
        match k {
            K::Coincident(a, b) if is_point(a) && is_point(b) => {
                self.same.union(*a, *b);
                self.joint.union(*a, *b);
            }
            K::Concentric(a, b) => {
                if let (Some(ca), Some(cb)) = (sk.center_of(*a), sk.center_of(*b)) {
                    self.same.union(ca, cb);
                }
            }
            K::Horizontal(l) => self.dir.union(Dir::Line(*l), Dir::Horizontal),
            K::Vertical(l) => self.dir.union(Dir::Line(*l), Dir::Vertical),
            K::Parallel(a, b) => self.dir.union(Dir::Line(*a), Dir::Line(*b)),
            K::Collinear(a, b) => {
                self.dir.union(Dir::Line(*a), Dir::Line(*b));
                self.carrier.union(*a, *b);
            }
            K::Perpendicular(a, b) => self.perp.push((Dir::Line(*a), Dir::Line(*b))),
            K::Equal(a, b) => self.size.union(*a, *b),
            _ => {}
        }
        self.existing.insert((discriminant(k), sorted_refs(k)));
    }

    fn exists(&self, k: &K) -> bool {
        self.existing.contains(&(discriminant(k), sorted_refs(k)))
    }

    /// The direction classes known to be perpendicular to `a`'s.
    fn partners(&self, a: Dir) -> Vec<Dir> {
        let ra = self.dir.find(a);
        self.perp
            .iter()
            .filter_map(|(x, y)| {
                let (rx, ry) = (self.dir.find(*x), self.dir.find(*y));
                if rx == ra {
                    Some(ry)
                } else if ry == ra {
                    Some(rx)
                } else {
                    None
                }
            })
            .collect()
    }

    /// Are the directions known to be parallel: one class, or both at right
    /// angles to one class?
    fn parallel(&self, a: Dir, b: Dir) -> bool {
        if self.dir.same(a, b) {
            return true;
        }
        if self.perp.len() > 16 {
            let pb = self.partners(b);
            return self.partners(a).iter().any(|x| pb.contains(x));
        }
        // The same, without lists: a partner of `a` that is one of `b`.
        let (ra, rb) = (self.dir.find(a), self.dir.find(b));
        let partner = |r: Dir, x: Dir, y: Dir| {
            let (rx, ry) = (self.dir.find(x), self.dir.find(y));
            if rx == r {
                Some(ry)
            } else if ry == r {
                Some(rx)
            } else {
                None
            }
        };
        self.perp.iter().any(|&(x, y)| {
            partner(ra, x, y).is_some_and(|pa| {
                self.perp
                    .iter()
                    .any(|&(x2, y2)| partner(rb, x2, y2) == Some(pa))
            })
        })
    }

    /// Are the directions known to be perpendicular?
    fn perpendicular(&self, a: Dir, b: Dir) -> bool {
        let (ra, rb) = (self.dir.find(a), self.dir.find(b));
        self.perp.iter().any(|&(x, y)| {
            let (rx, ry) = (self.dir.find(x), self.dir.find(y));
            (rx == ra && ry == rb) || (ry == ra && rx == rb)
        })
    }

    /// Do two lines share an end point (the same entity or one made of
    /// coincident points)? (The rules ask [`LineInfo::meets`]; tests.)
    #[cfg(test)]
    fn meet(&self, s: &Seg, t: &Seg) -> bool {
        s.ends()
            .iter()
            .any(|x| t.ends().iter().any(|y| self.same.same(*x, *y)))
    }
}

/// A constraint the geometry nearly satisfies.
#[derive(Clone, Debug)]
struct Cand {
    kind: K,
    /// The lines a collinear candidate puts on one carrier line (its
    /// constraint can be a point on curve).
    carrier: Option<(EntityId, EntityId)>,
}

impl Cand {
    fn new(kind: K) -> Self {
        Self {
            kind,
            carrier: None,
        }
    }
}

/// Is the candidate implied by what is known already?
fn implied(rel: &Relations, sk: &Sketch, c: &Cand) -> bool {
    if let Some((a, b)) = c.carrier {
        return rel.carrier.same(a, b);
    }
    // (Both tests are pure: the cheaper one first.)
    let own = match &c.kind {
        K::Coincident(a, b) | K::Symmetric(a, b, _) => rel.same.same(*a, *b),
        K::Concentric(a, b) => match (sk.center_of(*a), sk.center_of(*b)) {
            (Some(x), Some(y)) => rel.same.same(x, y),
            _ => false,
        },
        K::Midpoint(p, l) | K::PointOnCurve(p, l) => sk
            .endpoints(*l)
            .is_some_and(|(s, e)| rel.same.same(*p, s) || rel.same.same(*p, e)),
        K::Horizontal(l) => rel.parallel(Dir::Line(*l), Dir::Horizontal),
        K::Vertical(l) => rel.parallel(Dir::Line(*l), Dir::Vertical),
        K::Parallel(a, b) => rel.parallel(Dir::Line(*a), Dir::Line(*b)),
        K::Perpendicular(a, b) => rel.perpendicular(Dir::Line(*a), Dir::Line(*b)),
        K::Equal(a, b) => rel.size.same(*a, *b),
        _ => false,
    };
    own || rel.exists(&c.kind)
}

// ---------------------------------------------------------------------
// Geometry
// ---------------------------------------------------------------------

/// A line entity with its end points.
#[derive(Clone, Copy, Debug)]
struct Seg {
    start: EntityId,
    end: EntityId,
    a: Point2,
    b: Point2,
}

impl Seg {
    fn len(&self) -> f64 {
        self.a.distance(self.b)
    }

    fn dir(&self) -> Vec2 {
        (self.b - self.a).normalize_or_zero()
    }

    fn mid(&self) -> Point2 {
        (self.a + self.b) * 0.5
    }

    fn ends(&self) -> [EntityId; 2] {
        [self.start, self.end]
    }

    /// Distance from `p` to the line through the segment.
    fn carrier_distance(&self, p: Point2) -> f64 {
        self.dir().perp_dot(p - self.a).abs()
    }

    /// Distance from `p` to the segment itself.
    fn distance(&self, p: Point2) -> f64 {
        let d = self.b - self.a;
        let l2 = d.length_squared();
        let t = if l2 > 0.0 {
            ((p - self.a).dot(d) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        p.distance(self.a + d * t)
    }

    /// Mirror image of `p` about the line through the segment.
    fn reflect(&self, p: Point2) -> Point2 {
        let u = self.dir();
        let w = p - self.a;
        self.a + u * (2.0 * w.dot(u)) - w
    }
}

fn seg(sk: &Sketch, id: EntityId) -> Option<Seg> {
    match sk.entities.get(&id)? {
        Entity::Line { start, end } => Some(Seg {
            start: *start,
            end: *end,
            a: sk.point(*start).ok()?,
            b: sk.point(*end).ok()?,
        }),
        _ => None,
    }
}

/// The vector a horizontal/vertical constraint acts on: a line from start
/// to end, an ellipse from its centre to its major-axis end.
fn axis_of(sk: &Sketch, id: EntityId) -> Option<Vec2> {
    match sk.entities.get(&id)? {
        Entity::Line { start, end } => Some(sk.point(*end).ok()? - sk.point(*start).ok()?),
        Entity::Ellipse { center, major, .. } => {
            Some(sk.point(*major).ok()? - sk.point(*center).ok()?)
        }
        _ => None,
    }
}

/// The angle between two directions regardless of their sense, in
/// `[0, π/2]`: 0 for parallel, π/2 for perpendicular.
fn angle_between(u: Vec2, v: Vec2) -> f64 {
    u.perp_dot(v).abs().atan2(u.dot(v).abs())
}

/// Size of a curve, for the local guard: the length of a line, the radius
/// of a circle or arc, the smaller semi-axis of an ellipse, the extent of a
/// spline; infinite for points.
fn curve_size(sk: &Sketch, id: EntityId) -> f64 {
    match sk.entities.get(&id) {
        Some(Entity::Line { .. }) => seg(sk, id).map_or(0.0, |s| s.len()),
        Some(Entity::Circle { .. } | Entity::Arc { .. }) => sk.radius(id).unwrap_or(0.0),
        Some(Entity::Ellipse { minor, .. }) => {
            axis_of(sk, id).map_or(0.0, |v| v.length().min(*minor))
        }
        Some(Entity::Spline { .. }) => sk
            .curve(id)
            .map_or(0.0, |g| g.curve.bbox(g.interval).diagonal()),
        _ => f64::INFINITY,
    }
}

fn center_pos(sk: &Sketch, id: EntityId) -> Option<Point2> {
    sk.point(sk.center_of(id)?).ok()
}

/// Every entity of a kind, in id order.
fn ids_where(sk: &Sketch, f: impl Fn(&Entity) -> bool) -> Vec<EntityId> {
    let mut v: Vec<EntityId> = sk
        .entities
        .iter()
        .filter(|(_, e)| f(e))
        .map(|(id, _)| *id)
        .collect();
    v.sort();
    v
}

fn lines(sk: &Sketch) -> Vec<EntityId> {
    ids_where(sk, |e| matches!(e, Entity::Line { .. }))
}

/// The joint of a tangency, found as the solver finds it: a line's end
/// joined to an arc's end (line ends first), or the end of the first arc
/// joined to an end of the second. Returns the end points (line or first
/// arc, other curve) that meet.
fn tangent_joint(
    sk: &Sketch,
    joint: &Uf<EntityId>,
    a: EntityId,
    b: EntityId,
) -> Option<(EntityId, EntityId)> {
    let is_line = |id| matches!(sk.entities.get(&id), Some(Entity::Line { .. }));
    let is_arc = |id| matches!(sk.entities.get(&id), Some(Entity::Arc { .. }));
    let (first, second) = match (is_line(a), is_arc(a), is_line(b), is_arc(b)) {
        (_, true, true, _) => (b, a),
        (true, _, _, true) | (_, true, _, true) => (a, b),
        _ => return None,
    };
    let (f0, f1) = sk.endpoints(first)?;
    let (s0, s1) = sk.endpoints(second)?;
    for p in [f0, f1] {
        for q in [s0, s1] {
            if joint.same(p, q) {
                return Some((p, q));
            }
        }
    }
    None
}

/// How far a tangency at a joint is from holding: the angle between the
/// curves' directions there, and the length scale it acts over.
fn tangent_deviation(
    sk: &Sketch,
    joint: &Uf<EntityId>,
    a: EntityId,
    b: EntityId,
) -> Option<(f64, f64)> {
    let (p, q) = tangent_joint(sk, joint, a, b)?;
    let scale = curve_size(sk, a).max(curve_size(sk, b));
    let (pp, qp) = (sk.point(p).ok()?, sk.point(q).ok()?);
    let line = [a, b].into_iter().find_map(|id| seg(sk, id));
    let angle = match line {
        // The radius at the joint is perpendicular to the line.
        Some(l) => {
            let arc = if seg(sk, a).is_some() { b } else { a };
            FRAC_PI_2 - angle_between(l.dir(), qp - center_pos(sk, arc)?)
        }
        // The joint lies on the line through both centres.
        None => angle_between(pp - center_pos(sk, a)?, qp - center_pos(sk, b)?),
    };
    Some((angle, scale))
}

/// Coincidences of the sketch's active constraints (the solver's joints).
fn joints_of(sk: &Sketch) -> Uf<EntityId> {
    Relations::of(sk).joint
}

/// How far the geometry is from satisfying `k`, as a distance in mm: the gap
/// the constraint closes, or for directions the sine of the angle times the
/// longer of the curves involved. Unknown or degenerate cases count as 0
/// (the candidate must then move nothing).
fn residual(sk: &Sketch, k: &K) -> f64 {
    residual_of(sk, k).filter(|r| r.is_finite()).unwrap_or(0.0)
}

fn residual_of(sk: &Sketch, k: &K) -> Option<f64> {
    let pos = |id: &EntityId| sk.point(*id).ok();
    let pair = |a: &EntityId, b: &EntityId| Some((pos(a)?, pos(b)?));
    let lines2 = |a: &EntityId, b: &EntityId| Some((seg(sk, *a)?, seg(sk, *b)?));
    Some(match k {
        K::Coincident(a, b) => {
            let (p, q) = pair(a, b)?;
            p.distance(q)
        }
        K::HorizontalPoints(a, b) => {
            let (p, q) = pair(a, b)?;
            (p.y - q.y).abs()
        }
        K::VerticalPoints(a, b) => {
            let (p, q) = pair(a, b)?;
            (p.x - q.x).abs()
        }
        K::Concentric(a, b) => center_pos(sk, *a)?.distance(center_pos(sk, *b)?),
        K::Midpoint(p, l) => pos(p)?.distance(seg(sk, *l)?.mid()),
        K::PointOnCurve(p, c) => {
            let p = pos(p)?;
            match sk.entities.get(c)? {
                Entity::Line { .. } => seg(sk, *c)?.carrier_distance(p),
                Entity::Circle { .. } | Entity::Arc { .. } => {
                    (p.distance(center_pos(sk, *c)?) - sk.radius(*c).ok()?).abs()
                }
                Entity::Ellipse { .. } => {
                    let mut g = sk.curve(*c)?;
                    g.interval = cad_math::Interval::raw(0.0, std::f64::consts::TAU);
                    closest_on(&g, p).1.distance(p)
                }
                _ => 0.0,
            }
        }
        K::Symmetric(a, b, l) => {
            let (p, q) = pair(a, b)?;
            seg(sk, *l)?.reflect(p).distance(q)
        }
        K::Horizontal(l) => axis_of(sk, *l)?.y.abs(),
        K::Vertical(l) => axis_of(sk, *l)?.x.abs(),
        K::Parallel(a, b) => {
            let (s, t) = lines2(a, b)?;
            s.len().max(t.len()) * s.dir().perp_dot(t.dir()).abs()
        }
        K::Perpendicular(a, b) => {
            let (s, t) = lines2(a, b)?;
            s.len().max(t.len()) * s.dir().dot(t.dir()).abs()
        }
        K::Collinear(a, b) => {
            let (s, t) = lines2(a, b)?;
            let angle = s.len().max(t.len()) * s.dir().perp_dot(t.dir()).abs();
            s.carrier_distance(t.a)
                .max(s.carrier_distance(t.b))
                .max(angle)
        }
        K::Equal(a, b) => match lines2(a, b) {
            Some((s, t)) => (s.len() - t.len()).abs(),
            None => (sk.radius(*a).ok()? - sk.radius(*b).ok()?).abs(),
        },
        K::Tangent(a, b) => {
            let (angle, scale) = tangent_deviation(sk, &joints_of(sk), *a, *b)?;
            scale * angle.sin()
        }
        k if k.is_dimension() => {
            let d = (k.measure(sk)? - k.value()?).abs();
            if k.is_angle() {
                let refs = k.references();
                let longest = refs
                    .iter()
                    .filter_map(|l| seg(sk, *l))
                    .map(|s| s.len())
                    .fold(0.0, f64::max);
                d.sin().abs() * longest
            } else {
                d
            }
        }
        _ => 0.0,
    })
}

/// Structure of the sketch: points, the curves they belong to, centres.
struct Topo {
    /// Point entities in id order.
    points: Vec<(EntityId, Point2)>,
    /// The curves each point belongs to.
    owners: HashMap<EntityId, Vec<EntityId>>,
    /// Points that are only ever the centre of circles, arcs or ellipses.
    pure_centers: HashSet<EntityId>,
    /// Reference entities (pinned by the solver).
    reference: HashSet<EntityId>,
}

impl Topo {
    fn of(sk: &Sketch) -> Self {
        let mut ids: Vec<EntityId> = sk.entities.keys().copied().collect();
        ids.sort();
        let mut t = Topo {
            points: Vec::new(),
            owners: HashMap::new(),
            pure_centers: HashSet::new(),
            reference: HashSet::new(),
        };
        let mut centers = HashSet::new();
        let mut other_use = HashSet::new();
        for id in ids {
            if sk.is_reference(id) {
                t.reference.insert(id);
            }
            let e = &sk.entities[&id];
            if let Entity::Point { pos } = e {
                t.points.push((id, *pos));
                continue;
            }
            let center = sk.center_of(id);
            for p in e.points() {
                t.owners.entry(p).or_default().push(id);
                if Some(p) == center {
                    centers.insert(p);
                } else {
                    other_use.insert(p);
                }
            }
        }
        t.pure_centers = centers.difference(&other_use).copied().collect();
        t
    }

    fn is_ref(&self, id: EntityId) -> bool {
        self.reference.contains(&id)
    }

    fn share_curve(&self, a: EntityId, b: EntityId) -> bool {
        match (self.owners.get(&a), self.owners.get(&b)) {
            (Some(oa), Some(ob)) => oa.iter().any(|c| ob.contains(c)),
            _ => false,
        }
    }

    /// The smallest size among the curves a point belongs to (infinite for
    /// a free point).
    fn scale(&self, sk: &Sketch, p: EntityId) -> f64 {
        self.owners.get(&p).map_or(f64::INFINITY, |cs| {
            cs.iter()
                .map(|c| curve_size(sk, *c))
                .fold(f64::INFINITY, f64::min)
        })
    }
}

// ---------------------------------------------------------------------
// AutoConstrain
// ---------------------------------------------------------------------

/// Infers and adds the geometric constraints the sketch nearly satisfies
/// (AutoConstrain). See the module documentation for the rules.
///
/// The sketch must solve. On success it holds the added constraints and the
/// geometry that satisfies them exactly (moved by no more than the gaps that
/// were closed); on error it is unchanged.
pub fn auto_constrain(
    sk: &mut Sketch,
    opts: &AutoConstrainOptions,
) -> Result<AutoConstrainResult, AutoError> {
    let tol = opts.tol;
    check_tol(&tol)?;
    let mut work = sk.clone();
    let r0 = solve_counts(&mut work);
    if r0.status != SolveStatus::Ok {
        return Err(AutoError::Unsolvable(r0.status));
    }
    for local in [true, false] {
        let (result, e) = constrain_run(&work, r0.dof, r0.redundant, opts, local);
        if e.consistent() {
            *sk = e.sk;
            return Ok(result);
        }
    }
    unreachable!("whole-sketch trials are always consistent")
}

/// One AutoConstrain run on a solved sketch: part by part (`local`) or on
/// the whole sketch every time.
fn constrain_run(
    work: &Sketch,
    dof: usize,
    redundant: usize,
    opts: &AutoConstrainOptions,
    local: bool,
) -> (AutoConstrainResult, Engine) {
    let tol = opts.tol;
    // The rules are tested on the geometry as it was drawn; the solver then
    // closes the gaps.
    let topo = Topo::of(work);
    let mut e = Engine::new(work.clone(), dof, redundant, local);
    let mut added = Vec::new();
    for kind in AutoKind::ALL {
        if e.dof == 0 {
            break;
        }
        if !opts.kinds.contains(&kind) {
            continue;
        }
        let mut rel = Relations::of(&e.sk);
        for c in candidates(kind, work, &topo, &rel, &tol) {
            if e.dof == 0 {
                break;
            }
            if implied(&rel, &e.sk, &c) {
                e.skip_implied();
                continue;
            }
            match e.try_add(c.kind.clone()) {
                Verdict::Accepted(id) => {
                    learn(&mut rel, &e.sk, &c, true);
                    added.push((id, kind));
                }
                // What holds already need not be tried again.
                Verdict::Implied => learn(&mut rel, &e.sk, &c, false),
                Verdict::Redundant | Verdict::Rejected => {}
            }
        }
    }
    let result = AutoConstrainResult {
        added,
        tried: e.tried,
        redundant: e.redundant_count,
        rejected: e.rejected_count,
        dof_before: dof,
        dof_after: e.dof,
        max_move: e.max_move,
    };
    (result, e)
}

/// Records what a candidate established: added to the sketch, or found to
/// hold already (a coincidence that holds already is no joint of the
/// solver, so only an added one counts as a joint).
fn learn(rel: &mut Relations, sk: &Sketch, c: &Cand, added: bool) {
    let joints = rel.joint.clone();
    rel.record(sk, &c.kind);
    if !added {
        rel.joint = joints;
    }
    if let Some((a, b)) = c.carrier {
        rel.carrier.union(a, b);
        rel.dir.union(Dir::Line(a), Dir::Line(b));
    }
}

/// The candidates of one kind, in entity id order, tested on `sk`.
fn candidates(
    kind: AutoKind,
    sk: &Sketch,
    topo: &Topo,
    rel: &Relations,
    tol: &Tolerance,
) -> Vec<Cand> {
    match kind {
        AutoKind::Coincident => coincident(sk, topo, rel, tol),
        AutoKind::Concentric => concentric(sk, topo, rel, tol),
        AutoKind::Midpoint => midpoint(sk, topo, rel, tol),
        AutoKind::PointOnCurve => point_on_curve(sk, topo, rel, tol),
        AutoKind::Tangent => tangent(sk, topo, rel, tol),
        AutoKind::Collinear => collinear(sk, topo, rel, tol),
        AutoKind::Symmetric => symmetric(sk, topo, rel, tol),
        AutoKind::Horizontal => axis_aligned(sk, topo, rel, tol, true),
        AutoKind::Vertical => axis_aligned(sk, topo, rel, tol, false),
        AutoKind::Parallel => parallel(sk, topo, rel, tol),
        AutoKind::Perpendicular => perpendicular(sk, topo, rel, tol),
        AutoKind::Equal => equal(sk, topo, rel, tol),
    }
}

/// Is a gap within the tolerance and small against the features it joins?
fn small_gap(tol: &Tolerance, gap: f64, scale: f64) -> bool {
    tol.zero(gap) && gap <= LOCAL * scale
}

fn coincident(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
    let mut out = Vec::new();
    let pts = &topo.points;
    for (i, &(p, pp)) in pts.iter().enumerate() {
        for &(q, qp) in &pts[i + 1..] {
            let gap = pp.distance(qp);
            if !tol.zero(gap)
                || (topo.is_ref(p) && topo.is_ref(q))
                || (topo.pure_centers.contains(&p) && topo.pure_centers.contains(&q))
                || rel.same.same(p, q)
                || topo.share_curve(p, q)
            {
                continue;
            }
            if small_gap(tol, gap, topo.scale(sk, p).min(topo.scale(sk, q))) {
                out.push(Cand::new(K::Coincident(p, q)));
            }
        }
    }
    out
}

fn concentric(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
    let rounds: Vec<(EntityId, EntityId, Point2)> = ids_where(sk, |e| {
        matches!(
            e,
            Entity::Circle { .. } | Entity::Arc { .. } | Entity::Ellipse { .. }
        )
    })
    .into_iter()
    .filter_map(|id| {
        let c = sk.center_of(id)?;
        Some((id, c, sk.point(c).ok()?))
    })
    .collect();
    let mut out = Vec::new();
    for (i, &(a, ca, pa)) in rounds.iter().enumerate() {
        for &(b, cb, pb) in &rounds[i + 1..] {
            if (topo.is_ref(a) && topo.is_ref(b)) || rel.same.same(ca, cb) {
                continue;
            }
            let scale = curve_size(sk, a).min(curve_size(sk, b));
            if small_gap(tol, pa.distance(pb), scale) {
                out.push(Cand::new(K::Concentric(a, b)));
            }
        }
    }
    out
}

fn midpoint(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
    let mut out = Vec::new();
    for l in lines(sk) {
        let Some(s) = seg(sk, l) else { continue };
        if tol.zero(s.len()) {
            continue;
        }
        let m = s.mid();
        for &(p, pp) in &topo.points {
            // Every test here is pure: the cheap one first.
            let gap = pp.distance(m);
            if !tol.zero(gap) {
                continue;
            }
            if s.ends().iter().any(|e| rel.same.same(p, *e)) || (topo.is_ref(p) && topo.is_ref(l)) {
                continue;
            }
            if small_gap(tol, gap, s.len().min(topo.scale(sk, p))) {
                out.push(Cand::new(K::Midpoint(p, l)));
            }
        }
    }
    out
}

fn point_on_curve(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
    // Curves the solver can hold a point on, with their geometry and box.
    let curves: Vec<(EntityId, CurveGeom, Aabb2)> = ids_where(sk, |e| {
        matches!(
            e,
            Entity::Line { .. }
                | Entity::Circle { .. }
                | Entity::Arc { .. }
                | Entity::Ellipse { .. }
        )
    })
    .into_iter()
    .filter_map(|id| {
        let g = sk.curve(id)?;
        let b = g.curve.bbox(g.interval).expanded(tol.linear);
        Some((id, g, b))
    })
    .collect();
    let mut out = Vec::new();
    for &(p, pp) in &topo.points {
        for (c, g, bbox) in &curves {
            let c = *c;
            if !bbox.contains(pp, 0.0)
                || sk.entities[&c].points().contains(&p)
                || (topo.is_ref(p) && topo.is_ref(c))
            {
                continue;
            }
            // At an end of a line or an arc the point is a coincidence.
            if let Some((s, e)) = sk.endpoints(c) {
                let near_end = [s, e].into_iter().any(|end| {
                    rel.same.same(p, end) || sk.point(end).is_ok_and(|q| tol.zero(q.distance(pp)))
                });
                if near_end {
                    continue;
                }
            }
            let gap = closest_on(g, pp).1.distance(pp);
            if small_gap(tol, gap, curve_size(sk, c).min(topo.scale(sk, p))) {
                out.push(Cand::new(K::PointOnCurve(p, c)));
            }
        }
    }
    out
}

fn tangent(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
    let curves: Vec<(EntityId, bool)> = ids_where(sk, |e| {
        matches!(e, Entity::Line { .. } | Entity::Arc { .. })
    })
    .into_iter()
    .map(|id| (id, matches!(sk.entities.get(&id), Some(Entity::Arc { .. }))))
    .collect();
    let mut out = Vec::new();
    for (i, &(a, a_arc)) in curves.iter().enumerate() {
        for &(b, b_arc) in &curves[i + 1..] {
            // Two lines have no tangency joint (`tangent_joint` finds none).
            if (!a_arc && !b_arc) || (topo.is_ref(a) && topo.is_ref(b)) {
                continue;
            }
            let Some((angle, _)) = tangent_deviation(sk, &rel.joint, a, b) else {
                continue;
            };
            if tol.angle_eq(angle, 0.0) {
                out.push(Cand::new(K::Tangent(a, b)));
            }
        }
    }
    out
}

fn collinear(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
    let infos = line_infos(sk, topo, rel, tol);
    let mut out = Vec::new();
    for (i, x) in infos.iter().enumerate() {
        for y in &infos[i + 1..] {
            let (a, s, b, t) = (x.id, x.seg, y.id, y.seg);
            // (Every test is pure: the cheap ones first.)
            if !roughly_parallel(x, y, tol) || !tol.angle_eq(angle_between(x.u, y.u), 0.0) {
                continue;
            }
            // Lines that meet are collinear as soon as they are parallel;
            // the parallel rule handles them.
            if (x.is_ref && y.is_ref) || x.carrier == y.carrier || x.meets(y) {
                continue;
            }
            let offset = s
                .carrier_distance(t.a)
                .max(s.carrier_distance(t.b))
                .max(t.carrier_distance(s.a))
                .max(t.carrier_distance(s.b));
            if !small_gap(tol, offset, s.len().min(t.len())) {
                continue;
            }
            // Parallel lines need only the start of the second on the first
            // (a collinear constraint would bring a redundant equation).
            let kind = if x.parallel(y) {
                K::PointOnCurve(t.start, a)
            } else {
                K::Collinear(a, b)
            };
            out.push(Cand {
                kind,
                carrier: Some((a, b)),
            });
        }
    }
    out
}

fn symmetric(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
    let mut out = Vec::new();
    for x in lines(sk) {
        if !sk.is_construction(x) {
            continue;
        }
        let Some(axis) = seg(sk, x) else { continue };
        if tol.zero(axis.len()) {
            continue;
        }
        // Points on the axis are their own mirror images.
        let side: Vec<(EntityId, Point2)> = topo
            .points
            .iter()
            .copied()
            .filter(|(p, pp)| {
                !axis.ends().iter().any(|e| rel.same.same(*p, *e))
                    && !tol.zero(axis.carrier_distance(*pp))
            })
            .collect();
        for (i, &(p, pp)) in side.iter().enumerate() {
            let mirror = axis.reflect(pp);
            for &(q, qp) in &side[i + 1..] {
                if (topo.is_ref(p) && topo.is_ref(q)) || rel.same.same(p, q) {
                    continue;
                }
                let scale = topo.scale(sk, p).min(topo.scale(sk, q));
                if small_gap(tol, mirror.distance(qp), scale) {
                    out.push(Cand::new(K::Symmetric(p, q, x)));
                }
            }
        }
    }
    out
}

fn axis_aligned(
    sk: &Sketch,
    topo: &Topo,
    rel: &Relations,
    tol: &Tolerance,
    horizontal: bool,
) -> Vec<Cand> {
    let (dir, target) = if horizontal {
        (Vec2::X, Dir::Horizontal)
    } else {
        (Vec2::Y, Dir::Vertical)
    };
    let mut out = Vec::new();
    for id in ids_where(sk, |e| {
        matches!(e, Entity::Line { .. } | Entity::Ellipse { .. })
    }) {
        let Some(v) = axis_of(sk, id) else { continue };
        if topo.is_ref(id) || tol.zero(v.length()) || rel.parallel(Dir::Line(id), target) {
            continue;
        }
        if tol.angle_eq(angle_between(v, dir), 0.0) {
            out.push(Cand::new(if horizontal {
                K::Horizontal(id)
            } else {
                K::Vertical(id)
            }));
        }
    }
    out
}

/// A line long enough to have a direction, with what the rules for pairs
/// of lines ask of it, worked out once per rule (the relations do not
/// change while a rule's candidates are found): its direction, and its
/// classes in the relations as they stand.
struct LineInfo {
    id: EntityId,
    seg: Seg,
    /// `seg.dir()`.
    u: Vec2,
    is_ref: bool,
    /// The classes of its end points in [`Relations::same`].
    ends: [EntityId; 2],
    /// Its classes in [`Relations::carrier`], [`Relations::size`] and
    /// [`Relations::dir`].
    carrier: EntityId,
    size: EntityId,
    dir: Dir,
    /// The direction classes at right angles to its own
    /// ([`Relations::partners`]).
    partners: Vec<Dir>,
}

impl LineInfo {
    /// Do the lines share an end point (the same entity or one made of
    /// coincident points)?
    fn meets(&self, o: &LineInfo) -> bool {
        self.ends.iter().any(|x| o.ends.contains(x))
    }

    /// [`Relations::parallel`].
    fn parallel(&self, o: &LineInfo) -> bool {
        self.dir == o.dir || self.partners.iter().any(|x| o.partners.contains(x))
    }

    /// [`Relations::perpendicular`].
    fn perpendicular(&self, o: &LineInfo) -> bool {
        self.partners.contains(&o.dir)
    }
}

/// The lines of the sketch, in id order, that are long enough to have a
/// direction, with their [`LineInfo`].
fn line_infos(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<LineInfo> {
    lines(sk)
        .into_iter()
        .filter_map(|l| Some((l, seg(sk, l)?)))
        .filter(|(_, s)| !tol.zero(s.len()))
        .map(|(id, s)| LineInfo {
            id,
            seg: s,
            u: s.dir(),
            is_ref: topo.is_ref(id),
            ends: [rel.same.find(s.start), rel.same.find(s.end)],
            carrier: rel.carrier.find(id),
            size: rel.size.find(id),
            dir: rel.dir.find(Dir::Line(id)),
            partners: rel.partners(Dir::Line(id)),
        })
        .collect()
}

/// Can the angle between the lines be within the angle tolerance at all?
/// (A test cheaper than `angle_between`, true whenever it is: the sine of
/// the angle between unit directions is their cross product.)
fn roughly_parallel(x: &LineInfo, y: &LineInfo, tol: &Tolerance) -> bool {
    x.u.perp_dot(y.u).abs() <= tol.angular.sin() + 1e-9
}

/// Can the lines be within the angle tolerance of a right angle at all?
/// (As [`roughly_parallel`], with the cosine.)
fn roughly_perpendicular(x: &LineInfo, y: &LineInfo, tol: &Tolerance) -> bool {
    x.u.dot(y.u).abs() <= tol.angular.sin() + 1e-9
}

/// Pairs of lines (in id order) that are long enough to have a direction,
/// not both reference geometry, and pass `keep`.
fn line_pairs(
    sk: &Sketch,
    topo: &Topo,
    rel: &Relations,
    tol: &Tolerance,
    mut keep: impl FnMut(&LineInfo, &LineInfo) -> bool,
) -> Vec<(EntityId, EntityId)> {
    let infos = line_infos(sk, topo, rel, tol);
    let mut out = Vec::new();
    for (i, x) in infos.iter().enumerate() {
        for y in &infos[i + 1..] {
            if !(x.is_ref && y.is_ref) && keep(x, y) {
                out.push((x.id, y.id));
            }
        }
    }
    out
}

fn parallel(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
    // (Every test is pure: the cheap ones first.)
    line_pairs(sk, topo, rel, tol, |x, y| {
        roughly_parallel(x, y, tol) && tol.angle_eq(angle_between(x.u, y.u), 0.0) && !x.parallel(y)
    })
    .into_iter()
    .map(|(a, b)| Cand::new(K::Parallel(a, b)))
    .collect()
}

fn perpendicular(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
    // Lines that meet: a shared or coincident end, or an end on the other.
    let touch = |x: &LineInfo, y: &LineInfo| {
        let (s, t) = (&x.seg, &y.seg);
        x.meets(y)
            || [t.a, t.b].iter().any(|p| tol.zero(s.distance(*p)))
            || [s.a, s.b].iter().any(|p| tol.zero(t.distance(*p)))
    };
    // (Every test is pure: the cheap ones first.)
    line_pairs(sk, topo, rel, tol, |x, y| {
        roughly_perpendicular(x, y, tol)
            && tol.angle_eq(FRAC_PI_2 - angle_between(x.u, y.u), 0.0)
            && touch(x, y)
            && !x.perpendicular(y)
    })
    .into_iter()
    .map(|(a, b)| Cand::new(K::Perpendicular(a, b)))
    .collect()
}

fn equal(sk: &Sketch, topo: &Topo, rel: &Relations, tol: &Tolerance) -> Vec<Cand> {
    let mut pairs = line_pairs(sk, topo, rel, tol, |x, y| {
        let (s, t) = (&x.seg, &y.seg);
        small_gap(tol, (s.len() - t.len()).abs(), s.len().min(t.len())) && x.size != y.size
    });
    let rounds: Vec<(EntityId, f64)> = ids_where(sk, |e| {
        matches!(e, Entity::Circle { .. } | Entity::Arc { .. })
    })
    .into_iter()
    .filter_map(|id| Some((id, sk.radius(id).ok()?)))
    .filter(|(_, r)| !tol.zero(*r))
    .collect();
    for (i, &(a, ra)) in rounds.iter().enumerate() {
        for &(b, rb) in &rounds[i + 1..] {
            if !(topo.is_ref(a) && topo.is_ref(b))
                && !rel.size.same(a, b)
                && small_gap(tol, (ra - rb).abs(), ra.min(rb))
            {
                pairs.push((a, b));
            }
        }
    }
    pairs.sort();
    pairs
        .into_iter()
        .map(|(a, b)| Cand::new(K::Equal(a, b)))
        .collect()
}

// ---------------------------------------------------------------------
// Fully Define Sketch
// ---------------------------------------------------------------------

/// Adds driving dimensions (and alignments where an offset is zero) until
/// the sketch has no degree of freedom left, or as few as the scheme can
/// reach (Fully Define Sketch). See the module documentation
/// for the scheme. Values are measured, so nothing moves; a dimension that
/// would make the sketch conflicting or redundant is not added.
///
/// The sketch must solve. On error it is unchanged.
pub fn auto_dimension(
    sk: &mut Sketch,
    opts: &AutoDimensionOptions,
) -> Result<AutoDimensionResult, AutoError> {
    check_tol(&opts.tol)?;
    for id in &opts.entities {
        if !sk.entities.contains_key(id) {
            return Err(AutoError::UnknownEntity(*id));
        }
    }
    if let Some(d) = opts.datum {
        match sk.entities.get(&d) {
            Some(Entity::Point { .. }) => {}
            Some(_) => {
                return Err(AutoError::Invalid(format!(
                    "the datum must be a point; entity {} is a curve",
                    d.0
                )));
            }
            None => return Err(AutoError::UnknownEntity(d)),
        }
    }
    let mut work = sk.clone();
    let r0 = solve(&mut work);
    if r0.status != SolveStatus::Ok {
        return Err(AutoError::Unsolvable(r0.status));
    }
    let under: HashSet<EntityId> = r0.under_constrained.iter().copied().collect();
    for local in [true, false] {
        let (result, e) = dimension_run(&work, r0.dof, r0.redundant, &under, opts, local);
        if e.consistent() {
            *sk = e.sk;
            return Ok(result);
        }
    }
    unreachable!("whole-sketch trials are always consistent")
}

/// One Fully Define Sketch run on a solved sketch whose movable entities
/// are `under`: part by part (`local`) or on the whole sketch every time.
fn dimension_run(
    work: &Sketch,
    dof: usize,
    redundant: usize,
    under: &HashSet<EntityId>,
    opts: &AutoDimensionOptions,
    local: bool,
) -> (AutoDimensionResult, Engine) {
    let origin = work
        .entities
        .contains_key(&Sketch::ORIGIN)
        .then_some(Sketch::ORIGIN);
    let mut targets: Vec<EntityId> = if opts.entities.is_empty() {
        work.entities.keys().copied().collect()
    } else {
        opts.entities.clone()
    };
    targets.sort();
    targets.dedup();
    let mut d = Dimensioner {
        engine: Engine::new(work.clone(), dof, redundant, local),
        under: under.clone(),
        tol: opts.tol,
        dimensions: Vec::new(),
        constraints: Vec::new(),
    };
    let mut datum = opts.datum.or(origin);
    if d.engine.dof > 0 {
        d.sizes(&targets);
        d.angles(&targets);
        let mut points = key_points(&d.engine.sk, &targets);
        if datum.is_none() && !points.is_empty() {
            // Without an origin the first key point is the base; it stays
            // free.
            datum = Some(points.remove(0));
        }
        if let Some(base) = datum {
            points.retain(|p| *p != base);
            if let Some(o) = origin.filter(|o| *o != base) {
                d.locate(base, o);
            }
            for axis in [Axis::X, Axis::Y] {
                d.sweep(&points, base, axis, opts.scheme);
            }
            // Whatever a chain could not reach is measured from the datum.
            if opts.scheme == DimensionScheme::Chain {
                for axis in [Axis::X, Axis::Y] {
                    d.sweep(&points, base, axis, DimensionScheme::Baseline);
                }
            }
        }
    }
    let e = d.engine;
    let result = AutoDimensionResult {
        dimensions: d.dimensions,
        constraints: d.constraints,
        datum,
        tried: e.tried,
        redundant: e.redundant_count,
        rejected: e.rejected_count,
        dof_before: dof,
        dof_after: e.dof,
    };
    (result, e)
}

/// An axis of the sketch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    X,
    Y,
}

impl Axis {
    fn of(self, p: Point2) -> f64 {
        match self {
            Axis::X => p.x,
            Axis::Y => p.y,
        }
    }
}

/// The dimension (or, for a zero offset, the alignment) that fixes `p`
/// along `axis` relative to `from`, with a positive value.
fn position(sk: &Sketch, from: EntityId, p: EntityId, axis: Axis, tol: &Tolerance) -> Option<K> {
    let offset = axis.of(sk.point(p).ok()?) - axis.of(sk.point(from).ok()?);
    if tol.zero(offset) {
        return Some(match axis {
            Axis::X => K::VerticalPoints(from, p),
            Axis::Y => K::HorizontalPoints(from, p),
        });
    }
    let (a, b, d) = if offset < 0.0 {
        (p, from, -offset)
    } else {
        (from, p, offset)
    };
    Some(match axis {
        Axis::X => K::HorizontalDistance(a, b, d),
        Axis::Y => K::VerticalDistance(a, b, d),
    })
}

/// The size dimensions of a curve.
fn size_dims(sk: &Sketch, rel: &Relations, id: EntityId, tol: &Tolerance) -> Vec<K> {
    match sk.entities.get(&id) {
        Some(Entity::Circle { radius, .. }) => vec![K::Diameter(id, 2.0 * radius)],
        Some(Entity::Arc { .. }) => sk
            .radius(id)
            .map(|r| vec![K::Radius(id, r)])
            .unwrap_or_default(),
        Some(Entity::Ellipse {
            center,
            major,
            minor,
        }) => {
            let Some(v) = axis_of(sk, id) else {
                return Vec::new();
            };
            vec![
                K::Distance(*center, *major, v.length()),
                K::Radius(id, *minor),
            ]
        }
        Some(Entity::Line { start, end }) => {
            let Some(s) = seg(sk, id) else {
                return Vec::new();
            };
            if tol.zero(s.len()) {
                return Vec::new();
            }
            let axis = if rel.parallel(Dir::Line(id), Dir::Horizontal) {
                Some(Axis::X)
            } else if rel.parallel(Dir::Line(id), Dir::Vertical) {
                Some(Axis::Y)
            } else {
                None
            };
            match axis {
                Some(axis) => position(sk, *start, *end, axis, tol)
                    .filter(|k| k.is_dimension())
                    .into_iter()
                    .collect(),
                None => vec![K::Length(id, s.len())],
            }
        }
        _ => Vec::new(),
    }
}

/// The lines of a sketch as [`angle_dim`] looks at them, worked out once for
/// all the lines it dimensions (the relations do not change while it does;
/// the geometry only where the solver moved something, and then the index
/// is made again): in id order with their segments, by the classes of
/// their end points (the lines that meet a line share one), and those
/// parallel to an axis.
struct LineIndex {
    lines: Vec<(EntityId, Option<Seg>)>,
    axis: Vec<bool>,
    by_end: HashMap<EntityId, Vec<usize>>,
}

impl LineIndex {
    fn of(sk: &Sketch, rel: &Relations) -> Self {
        let lines: Vec<(EntityId, Option<Seg>)> =
            lines(sk).into_iter().map(|m| (m, seg(sk, m))).collect();
        let axis = lines
            .iter()
            .map(|(m, _)| {
                rel.parallel(Dir::Line(*m), Dir::Horizontal)
                    || rel.parallel(Dir::Line(*m), Dir::Vertical)
            })
            .collect();
        let mut by_end: HashMap<EntityId, Vec<usize>> = HashMap::new();
        for (i, (_, t)) in lines.iter().enumerate() {
            if let Some(t) = t {
                let ends = [rel.same.find(t.start), rel.same.find(t.end)];
                for (k, r) in ends.iter().enumerate() {
                    if k == 0 || ends[0] != *r {
                        by_end.entry(*r).or_default().push(i);
                    }
                }
            }
        }
        Self {
            lines,
            axis,
            by_end,
        }
    }
}

/// The angle dimension of a line that is not horizontal or vertical: to a
/// line it meets (a horizontal or vertical one first, then the lowest id),
/// else to the first horizontal or vertical line of the sketch. `index` is
/// the [`LineIndex`] of `sk` and `rel`.
fn angle_dim(
    sk: &Sketch,
    rel: &Relations,
    index: &LineIndex,
    l: EntityId,
    tol: &Tolerance,
) -> Option<K> {
    let s = seg(sk, l)?;
    let axis = |m: EntityId| {
        rel.parallel(Dir::Line(m), Dir::Horizontal) || rel.parallel(Dir::Line(m), Dir::Vertical)
    };
    if tol.zero(s.len()) || axis(l) {
        return None;
    }
    // The other lines it can be dimensioned to: long enough to have a
    // direction, not parallel to it.
    let other = |i: usize| {
        let (m, t) = &index.lines[i];
        let t = t.as_ref()?;
        (*m != l && !tol.zero(t.len()) && !tol.angle_eq(angle_between(s.dir(), t.dir()), 0.0))
            .then_some(*m)
    };
    // Those that meet it share the class of one of its end points.
    let mut meeting: Vec<usize> = [rel.same.find(s.start), rel.same.find(s.end)]
        .iter()
        .filter_map(|r| index.by_end.get(r))
        .flatten()
        .copied()
        .collect();
    meeting.sort_unstable();
    meeting.dedup();
    let reference = meeting
        .into_iter()
        .filter_map(|i| Some((other(i)?, index.axis[i])))
        .min_by_key(|&(m, ax)| (!ax, m))
        .map(|(m, _)| m)
        .or_else(|| (0..index.lines.len()).find_map(|i| other(i).filter(|_| index.axis[i])))?;
    // Of the angles the constraint allows (it fixes the angle up to a half
    // turn) the one between 0 and 180 degrees.
    let theta = K::Angle(reference, l, FRAC_PI_2).measure(sk)?;
    Some(K::Angle(reference, l, theta))
}

/// The points whose positions define the entities: line ends, centres,
/// arc ends, the axis end of an ellipse, spline points and free points,
/// without reference geometry, in the order of the entities.
fn key_points(sk: &Sketch, targets: &[EntityId]) -> Vec<EntityId> {
    let mut out: Vec<EntityId> = Vec::new();
    for id in targets {
        let Some(e) = sk.entities.get(id) else {
            continue;
        };
        let pts = match e {
            Entity::Point { .. } => vec![*id],
            other => other.points(),
        };
        for p in pts {
            if !sk.is_reference(p) && !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// State of [`auto_dimension`].
struct Dimensioner {
    engine: Engine,
    /// Entities that could move before the first dimension; the others are
    /// left alone. (Whether one of these is determined by now, the solver
    /// tells when it is tried.)
    under: HashSet<EntityId>,
    tol: Tolerance,
    dimensions: Vec<ConstraintId>,
    constraints: Vec<ConstraintId>,
}

impl Dimensioner {
    fn add(&mut self, k: K) -> Verdict {
        if self.engine.dof == 0 {
            return Verdict::Implied;
        }
        let dimension = k.is_dimension();
        let v = self.engine.try_add(k);
        if let Verdict::Accepted(id) = v {
            if dimension {
                self.dimensions.push(id);
            } else {
                self.constraints.push(id);
            }
        }
        v
    }

    fn sizes(&mut self, targets: &[EntityId]) {
        let rel = Relations::of(&self.engine.sk);
        // Classes of equal lines and equal circles whose size is known: the
        // others of a class need no dimension (nor a trial to find that out).
        let mut sized: HashSet<EntityId> = HashSet::new();
        for &id in targets {
            if !self.under.contains(&id) {
                continue;
            }
            let class = rel.size.find(id);
            if sized.contains(&class) {
                self.engine.skip_implied();
                continue;
            }
            let dims = size_dims(&self.engine.sk, &rel, id, &self.tol);
            let mut known = !dims.is_empty();
            for k in dims {
                known &= matches!(self.add(k), Verdict::Accepted(_) | Verdict::Implied);
            }
            if known {
                sized.insert(class);
            }
        }
    }

    fn angles(&mut self, targets: &[EntityId]) {
        // Dimensions change no direction class, so the relations stay.
        let rel = Relations::of(&self.engine.sk);
        let mut index = LineIndex::of(&self.engine.sk, &rel);
        let mut moves = self.engine.moves;
        for &id in targets {
            if !self.under.contains(&id) {
                continue;
            }
            if self.engine.moves != moves {
                // The solver moved geometry: the segments are new.
                index = LineIndex::of(&self.engine.sk, &rel);
                moves = self.engine.moves;
            }
            if let Some(k) = angle_dim(&self.engine.sk, &rel, &index, id, &self.tol) {
                self.add(k);
            }
        }
    }

    /// Locates a movable datum from the origin.
    fn locate(&mut self, datum: EntityId, origin: EntityId) {
        if !self.under.contains(&datum) {
            return;
        }
        for axis in [Axis::X, Axis::Y] {
            if let Some(k) = position(&self.engine.sk, origin, datum, axis, &self.tol) {
                self.add(k);
            }
        }
    }

    /// Positions along `axis`: from the datum (baseline, nearest point
    /// first) or from the previous point on the same side of the datum
    /// (chain, outwards from the datum).
    fn sweep(&mut self, points: &[EntityId], datum: EntityId, axis: Axis, scheme: DimensionScheme) {
        let sk = &self.engine.sk;
        let Ok(base) = sk.point(datum) else {
            return;
        };
        let mut order: Vec<(f64, EntityId)> = points
            .iter()
            .filter_map(|p| {
                let q = sk.point(*p).ok()?;
                let key = match scheme {
                    DimensionScheme::Baseline => q.distance(base),
                    DimensionScheme::Chain => (axis.of(q) - axis.of(base)).abs(),
                };
                Some((key, *p))
            })
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let chain = scheme == DimensionScheme::Chain;
        // The chain's last point below and above the datum.
        let mut refs = [datum, datum];
        for (_, p) in order {
            if self.engine.dof == 0 {
                return;
            }
            let Ok(q) = self.engine.sk.point(p) else {
                continue;
            };
            let side = usize::from(axis.of(q) >= axis.of(base));
            if !self.under.contains(&p) {
                // Fully defined: the chain continues from it.
                refs[side] = p;
                continue;
            }
            let from = if chain { refs[side] } else { datum };
            let Some(k) = position(&self.engine.sk, from, p, axis, &self.tol) else {
                continue;
            };
            match self.add(k) {
                // Placed now, or its coordinate was determined already: the
                // chain can go on from it.
                Verdict::Accepted(_) | Verdict::Implied | Verdict::Redundant => refs[side] = p,
                Verdict::Rejected => {}
            }
        }
    }
}

#[cfg(test)]
mod tests;

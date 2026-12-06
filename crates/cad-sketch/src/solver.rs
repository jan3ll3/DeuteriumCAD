//! Numeric constraint solver.
//!
//! Variables are the coordinates of every point entity, the radius of every
//! circle and the semi-minor radius of every ellipse. Each constraint
//! contributes one or two scalar equations with analytic gradients, except
//! suppressed constraints and driven (reference) dimensions, which only
//! receive the measurement of the solved geometry (so they never change the
//! degrees of freedom or conflict with anything). The
//! system is solved by damped Newton iteration with minimum-norm steps
//! (`δ = Jᵀ(JJᵀ + λI)⁻¹(−r)`), which converges quadratically near a solution,
//! handles under-constrained systems by moving the geometry as little as
//! possible, and tolerates consistent redundant constraints. Degrees of
//! freedom are reported from the numerical rank of the Jacobian at the
//! solution.
//!
//! Redundant *nonlinear* equations (implied by the others only on the
//! solution manifold) are tolerated at the solution but make dragging
//! unstable: away from it they pull towards degenerate zero-size solutions.
//! The shapes built by `create` therefore avoid them.
//!
//! The system is split into independent blocks ([`System::blocks`]):
//! variables a one-variable equation holds (reference geometry, fixed
//! geometry, the distance of a driving offset) are constants for the other
//! equations and tie nothing together; large blocks are peeled
//! ([`System::peel`]); a core of more than 256 variables is solved with the
//! sparse factorizations of [`sparse`] (the same steps, ranks and free
//! directions as the dense matrices), smaller ones with dense matrices.
//! The sparse QR's rank is checked against an estimate of the smallest
//! singular value of its triangle; where that is close to the rank
//! threshold, the dense SVD decides (blocks of up to 1500 variables, see
//! [`block_rank_of`]). A solve keeps each block's rank analysis for the
//! free-entity analysis that follows it ([`Run`]).
//!
//! A drag solves the sketch once per pointer move with the same
//! constraints: [`DragCache`] keeps the blocks, the orderings and symbolic
//! factorizations of the large ones, the buffers of their Newton steps and
//! their ranks from one move to the next, so a move costs its Newton steps
//! ([`solve_with_drag_cached`]); the positions are those of solving every
//! move afresh, bit for bit. AutoConstrain and Auto Dimension decide the
//! candidates that hold already with [`Incremental`], which keeps the system
//! and the sparse QR factors of its blocks as constraints are added.

use crate::constraint::{ConstraintId, ConstraintKind};
use crate::entity::{Entity, EntityId, Sketch};
use cad_math::Vec2;
use nalgebra::{DMatrix, DVector};
use std::collections::HashMap;

/// Outcome category of a solve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SolveStatus {
    /// All constraints satisfied.
    Ok,
    /// Residuals could not be driven to zero: constraints conflict.
    Conflicting,
    /// Iteration limit reached without convergence.
    NotConverged,
}

/// Result of a solve.
#[derive(Clone, Debug, PartialEq)]
pub struct SolveResult {
    /// Status.
    pub status: SolveStatus,
    /// Remaining degrees of freedom (0 = fully defined).
    pub dof: usize,
    /// Number of redundant equations (consistent but dependent).
    pub redundant: usize,
    /// Final maximum residual.
    pub residual: f64,
    /// Iterations used.
    pub iterations: usize,
    /// Constraints whose equations are not satisfied (when conflicting).
    pub violated: Vec<ConstraintId>,
    /// Entities that still have a free degree of freedom (a point that
    /// can move, a radius that can change), sorted by id. Fully
    /// constrained entities are the complement; the list is only computed
    /// by [`solve`] and [`solve_anchored`], a drag solve leaves it empty.
    pub under_constrained: Vec<EntityId>,
}

impl SolveResult {
    /// Is the entity fully constrained (no free degree of freedom)?
    pub fn is_constrained(&self, id: EntityId) -> bool {
        self.under_constrained.binary_search(&id).is_err()
    }
}

/// Reference to a radius: a variable (circles) or the distance between two
/// point variables (arcs).
#[derive(Clone, Copy, Debug, PartialEq)]
enum RadiusRef {
    Var(usize),
    Pts { center: usize, start: usize },
}

/// A scalar equation.
#[derive(Clone, Debug, PartialEq)]
enum Eq {
    /// Σ c_i x_i − k = 0
    Linear { terms: Vec<(usize, f64)>, k: f64 },
    /// cross(l1 − l0, p − l0) = 0
    PtOnLine { p: usize, l0: usize, l1: usize },
    /// |p − c| − r = 0
    PtCircle { p: usize, c: usize, r: RadiusRef },
    /// |a − b| − d = 0
    Dist { a: usize, b: usize, d: f64 },
    /// cross(d1, d2) = 0
    Parallel {
        a0: usize,
        a1: usize,
        b0: usize,
        b1: usize,
    },
    /// dot(d1, d2) = 0
    Perp {
        a0: usize,
        a1: usize,
        b0: usize,
        b1: usize,
    },
    /// |d1| − |d2| = 0
    EqualLen {
        a0: usize,
        a1: usize,
        b0: usize,
        b1: usize,
    },
    /// r1 − r2 = 0
    EqualRadius { r1: RadiusRef, r2: RadiusRef },
    /// r2 − r1 − d = 0
    RadiusDiff {
        r1: RadiusRef,
        r2: RadiusRef,
        d: f64,
    },
    /// s·cross(d̂, c − l0) − r = 0
    TangentLineCircle {
        l0: usize,
        l1: usize,
        c: usize,
        r: RadiusRef,
        sign: f64,
    },
    /// |c1 − c2| − (r1 + s·r2) = 0
    TangentCircles {
        c1: usize,
        c2: usize,
        r1: RadiusRef,
        r2: RadiusRef,
        sign: f64,
    },
    /// s·cross(d̂, p − l0) − d = 0
    PtLineDist {
        p: usize,
        l0: usize,
        l1: usize,
        d: f64,
        sign: f64,
    },
    /// cross(d1,d2)·cos θ − dot(d1,d2)·sin θ = 0, normalised by |d1||d2|
    Angle {
        a0: usize,
        a1: usize,
        b0: usize,
        b1: usize,
        theta: f64,
    },
    /// r − v = 0
    RadiusValue { r: RadiusRef, v: f64 },
    /// (a − b) · (l1 − l0) = 0
    PerpToLine {
        a: usize,
        b: usize,
        l0: usize,
        l1: usize,
    },
    /// Midpoint of a,b lies on line: cross(l1 − l0, (a+b)/2 − l0) = 0
    MidOnLine {
        a: usize,
        b: usize,
        l0: usize,
        l1: usize,
    },
    /// One coordinate (`axis` 0 = x, 1 = y) of p − c − r·n̂ = 0: `p` is the
    /// middle of the counter-clockwise arc from `s` to `e` about `c`, with
    /// r = |s − c| and n̂ the unit normal on the right of the chord s → e
    /// (the side the middle of such an arc is on, whatever its sweep).
    ArcMidpoint {
        p: usize,
        c: usize,
        s: usize,
        e: usize,
        axis: usize,
    },
    /// Point on an ellipse with centre `c`, major-axis end `m` and semi-minor
    /// radius variable `b`: with `d = p − c`, `w = m − c`,
    /// (d·w)²/|w|⁴ + (w×d)²/(|w|² b²) − 1 = 0 (exact, algebraic).
    PtEllipse {
        p: usize,
        c: usize,
        m: usize,
        b: usize,
    },
    /// One coordinate (`axis`) of a pattern shift: `q − p − k − Σ t·u`,
    /// where each `u` is the unit direction of a line `l0 → l1` (turned a
    /// quarter to the left when `across`).
    Shift {
        p: usize,
        q: usize,
        axis: usize,
        k: f64,
        dirs: Vec<(usize, usize, f64, bool)>,
    },
    /// `eq − scale·x[var]`: an equation whose constant is a variable (the
    /// distance of an offset).
    Minus { eq: Box<Eq>, var: usize, scale: f64 },
    /// Curvature continuity at a joint, next to the tangency equation of
    /// the same joint. Curve A ends at `j` in Bézier form: its tangent runs
    /// along `d1 = h1 − j` and its curvature vector is `alpha·d2⊥/|d1|²`
    /// with `d2 = h2 − h1`. Curve B's curvature vector is `alpha_b·v⊥/L`
    /// with `v = v1 − v0`, `L = |l1 − l0|²` (zero for a line, `other` =
    /// `None`). Both are compared along the normal of A:
    /// `alpha·cross(d1, d2)/|d1| − alpha_b·cross(d1, v)·|d1|/L = 0`
    /// (a length: the curvatures times `|d1|²`).
    Curvature {
        j: usize,
        h1: usize,
        h2: usize,
        alpha: f64,
        other: Option<CurvatureOf>,
    },
}

/// The curvature vector of the second curve of an [`Eq::Curvature`]:
/// `alpha·(v1 − v0)⊥/|l1 − l0|²`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CurvatureOf {
    v0: usize,
    v1: usize,
    l0: usize,
    l1: usize,
    alpha: f64,
}

/// How a curve leaves one of its end points, for the constraints that act
/// at a joint of a conic or a control point spline (tangency and
/// curvature).
#[derive(Clone, Copy, Debug)]
enum EndGeom {
    /// The tangent runs from the end point `j` towards `h1` (a line's other
    /// end, a conic's apex, the next control point of a control point
    /// spline). The curvature vector there is `alpha·(h2 − h1)⊥/|h1 − j|²`;
    /// `h2` is `None` where the curvature is zero (a line, a degree 1
    /// spline).
    Handle {
        j: usize,
        h1: usize,
        h2: Option<usize>,
        alpha: f64,
    },
    /// An arc's end `j` about the centre `c`: the tangent is perpendicular
    /// to the radius, the curvature vector `(c − j)/|c − j|²`.
    Radial { j: usize, c: usize },
}

/// Tangency of two curves at their joint: the tangent directions are
/// parallel (two handles), perpendicular to the radius (a handle and an
/// arc), or the centres and the joint are collinear (two arcs).
fn joint_tangent(a: EndGeom, b: EndGeom) -> Eq {
    match (a, b) {
        (EndGeom::Handle { j: ja, h1: ha, .. }, EndGeom::Handle { j: jb, h1: hb, .. }) => {
            Eq::Parallel {
                a0: ja,
                a1: ha,
                b0: jb,
                b1: hb,
            }
        }
        (EndGeom::Handle { j, h1, .. }, EndGeom::Radial { j: jr, c })
        | (EndGeom::Radial { j: jr, c }, EndGeom::Handle { j, h1, .. }) => Eq::PerpToLine {
            a: jr,
            b: c,
            l0: j,
            l1: h1,
        },
        (EndGeom::Radial { j, c: ca }, EndGeom::Radial { c: cb, .. }) => Eq::PtOnLine {
            p: j,
            l0: ca,
            l1: cb,
        },
    }
}

/// Curvature continuity of two curves at their joint (with the tangency of
/// [`joint_tangent`]): the curvature vector of a spline or conic end equals
/// that of the other curve. `None` when neither end is a spline or conic
/// with a curvature (lines and arcs cannot be joined with G2).
fn joint_curvature(a: EndGeom, b: EndGeom) -> Option<Eq> {
    let bezier = |e: EndGeom| match e {
        EndGeom::Handle {
            j,
            h1,
            h2: Some(h2),
            alpha,
        } if alpha > 0.0 => Some((j, h1, h2, alpha)),
        _ => None,
    };
    let ((j, h1, h2, alpha), other) = match (bezier(a), bezier(b)) {
        (Some(first), _) => (first, b),
        (None, Some(first)) => (first, a),
        (None, None) => return None,
    };
    let other = match other {
        EndGeom::Handle {
            j: jb,
            h1: hb,
            h2: Some(h2b),
            alpha: ab,
        } if ab > 0.0 => Some(CurvatureOf {
            v0: hb,
            v1: h2b,
            l0: jb,
            l1: hb,
            alpha: ab,
        }),
        // A line (or a degree 1 spline): no curvature.
        EndGeom::Handle { .. } => None,
        EndGeom::Radial { j: jb, c } => Some(CurvatureOf {
            v0: jb,
            v1: c,
            l0: jb,
            l1: c,
            alpha: 1.0,
        }),
    };
    Some(Eq::Curvature {
        j,
        h1,
        h2,
        alpha,
        other,
    })
}

/// The factor `alpha` of a B-spline's curvature vector at its start,
/// `alpha·(P2 − P1)⊥/|P1 − P0|²`, from its degree and knots (Piegl &
/// Tiller's derivatives of a clamped curve at its first knot).
fn start_curvature_factor(n: &cad_geom::Nurbs) -> f64 {
    let p = n.degree;
    let k = &n.knots;
    if p < 2 || k.len() < p + 3 {
        return 0.0;
    }
    let (a, b, c) = (k[p + 1] - k[1], k[p + 1] - k[2], k[p + 2] - k[2]);
    if a <= 0.0 || b <= 0.0 || c <= 0.0 {
        return 0.0;
    }
    (p as f64 - 1.0) / p as f64 * a * a / (b * c)
}

/// An independent group of equations and the variables they use (see
/// [`System::blocks`]).
#[derive(Default)]
struct Block {
    eqs: Vec<usize>,
    vars: Vec<usize>,
    /// Every variable of the block is pinned (see [`System::pinned`]): its
    /// equations are pins, and equations between pinned variables only.
    pins: bool,
    /// Equations taken out of a large block before the dense work (see
    /// [`System::peel`]), in the order they were taken out, each with the
    /// variables only it used at that point.
    peeled: Vec<(usize, Vec<usize>)>,
}

/// A test [`System::peel`] made on the values of the variables: can
/// equation `eq` come out through its `private` variables (it moves
/// them, its derivative along them is not zero), and does it move its
/// `own` variables, those no other equation reads, rather than all the
/// private ones?
#[derive(Clone, Debug)]
struct PeelTest {
    eq: usize,
    private: Vec<usize>,
    own: Vec<usize>,
    passed: bool,
    chose_own: bool,
}

/// The test of [`PeelTest`] on the gradient `g` of the equation: does it
/// pass, and does the equation move its own variables?
fn peel_test(g: &Grad, private: &[usize], own: &[usize]) -> (bool, bool) {
    let scale = g.entries.iter().fold(0.0f64, |m, (_, d)| m.max(d.abs()));
    let mut slope = 0.0;
    for (v, d) in &g.entries {
        if private.contains(v) {
            slope += d * d;
        }
    }
    if slope.sqrt() <= 1e-9 * scale.max(1e-300) {
        return (false, false);
    }
    let chose_own = own.iter().any(|v| {
        g.entries
            .iter()
            .any(|(w, d)| w == v && d.abs() > 1e-9 * scale.max(1e-300))
    });
    (true, chose_own)
}

/// Blocks with more variables than this are peeled (see [`System::peel`]):
/// imported drawings make long chains of arcs whose implicit equations
/// would otherwise form one dense system of thousands of rows. Smaller
/// blocks are solved whole, exactly as before.
const PEEL_MIN_VARS: usize = 256;

/// Blocks (their cores, after peeling) with more variables than this are
/// solved with sparse factorizations ([`sparse`]); smaller ones with dense
/// matrices, exactly as before.
const SPARSE_MIN_VARS: usize = 256;

/// The largest block whose rank the dense SVD decides when the sparse QR
/// cannot be trusted (see [`block_rank_of`]); larger blocks keep the QR's
/// rank.
const DENSE_RANK_MAX_VARS: usize = 1500;

mod incremental;
mod sparse;

pub(crate) use incremental::{Decision, Incremental};

#[cfg(test)]
thread_local! {
    /// A test's override of [`SPARSE_MIN_VARS`] (see [`SparseThreshold`]).
    static SPARSE_THRESHOLD: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
    /// How often a block meant for the sparse path went dense (tests).
    static DENSE_FALLBACKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many orderings and symbolic factorizations of normal matrices
    /// were worked out (tests: a drag cache keeps them).
    static SETUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The number of normal-equation setups ([`NormalSetup::of`]) made on this
/// thread (tests).
#[cfg(test)]
pub(crate) fn setups_made() -> usize {
    SETUPS.with(|c| c.get())
}

/// While alive, blocks of more than `n` variables take the sparse path
/// (`0`: every block, `usize::MAX`: none), so tests can compare the two
/// paths on the same sketch; dropping it restores the default.
#[cfg(test)]
pub(crate) struct SparseThreshold(Option<usize>);

#[cfg(test)]
impl SparseThreshold {
    pub(crate) fn set(n: usize) -> Self {
        Self(SPARSE_THRESHOLD.with(|c| c.replace(Some(n))))
    }
}

#[cfg(test)]
impl Drop for SparseThreshold {
    fn drop(&mut self) {
        SPARSE_THRESHOLD.with(|c| c.set(self.0));
    }
}

/// The number of times a block meant for the sparse path was solved or
/// ranked densely on this thread (tests).
#[cfg(test)]
pub(crate) fn dense_fallbacks() -> usize {
    DENSE_FALLBACKS.with(|c| c.get())
}

fn note_dense_fallback() {
    #[cfg(test)]
    DENSE_FALLBACKS.with(|c| c.set(c.get() + 1));
}

fn sparse_min_vars() -> usize {
    #[cfg(test)]
    if let Some(n) = SPARSE_THRESHOLD.with(|c| c.get()) {
        return n;
    }
    SPARSE_MIN_VARS
}

/// Every variable an equation reads (a point index stands for its x and y).
fn vars_of(eq: &Eq, out: &mut Vec<usize>) {
    fn pt(out: &mut Vec<usize>, p: usize) {
        out.push(p);
        out.push(p + 1);
    }
    fn radius(r: &RadiusRef, out: &mut Vec<usize>) {
        match *r {
            RadiusRef::Var(i) => out.push(i),
            RadiusRef::Pts { center, start } => {
                out.extend([center, center + 1, start, start + 1]);
            }
        }
    }
    match eq {
        Eq::Linear { terms, .. } => {
            out.extend(terms.iter().map(|(v, _)| *v));
        }
        Eq::PtOnLine { p, l0, l1 } => [*p, *l0, *l1].into_iter().for_each(|p| pt(out, p)),
        Eq::PtCircle { p, c, r } => {
            pt(out, *p);
            pt(out, *c);
            radius(r, out);
        }
        Eq::Dist { a, b, .. } => [*a, *b].into_iter().for_each(|p| pt(out, p)),
        Eq::Parallel { a0, a1, b0, b1 }
        | Eq::Perp { a0, a1, b0, b1 }
        | Eq::EqualLen { a0, a1, b0, b1 }
        | Eq::Angle { a0, a1, b0, b1, .. } => {
            [*a0, *a1, *b0, *b1].into_iter().for_each(|p| pt(out, p))
        }
        Eq::EqualRadius { r1, r2 } | Eq::RadiusDiff { r1, r2, .. } => {
            radius(r1, out);
            radius(r2, out);
        }
        Eq::TangentLineCircle { l0, l1, c, r, .. } => {
            [*l0, *l1, *c].into_iter().for_each(|p| pt(out, p));
            radius(r, out);
        }
        Eq::TangentCircles { c1, c2, r1, r2, .. } => {
            [*c1, *c2].into_iter().for_each(|p| pt(out, p));
            radius(r1, out);
            radius(r2, out);
        }
        Eq::PtLineDist { p, l0, l1, .. } => [*p, *l0, *l1].into_iter().for_each(|p| pt(out, p)),
        Eq::RadiusValue { r, .. } => {
            radius(r, out);
        }
        Eq::PerpToLine { a, b, l0, l1 } | Eq::MidOnLine { a, b, l0, l1 } => {
            [*a, *b, *l0, *l1].into_iter().for_each(|p| pt(out, p))
        }
        Eq::ArcMidpoint { p, c, s, e, .. } => [*p, *c, *s, *e].into_iter().for_each(|p| pt(out, p)),
        Eq::PtEllipse { p, c, m, b } => {
            [*p, *c, *m].into_iter().for_each(|p| pt(out, p));
            out.push(*b);
        }
        Eq::Shift { p, q, dirs, .. } => {
            pt(out, *p);
            pt(out, *q);
            for (l0, l1, _, _) in dirs {
                pt(out, *l0);
                pt(out, *l1);
            }
        }
        Eq::Minus { eq, var, .. } => {
            vars_of(eq, out);
            out.push(*var);
        }
        Eq::Curvature {
            j, h1, h2, other, ..
        } => {
            [*j, *h1, *h2].into_iter().for_each(|p| pt(out, p));
            if let Some(o) = other {
                [o.v0, o.v1, o.l0, o.l1]
                    .into_iter()
                    .for_each(|p| pt(out, p));
            }
        }
    }
}

/// Flattened system built from a sketch.
struct System {
    /// Metric of the minimum-norm step: a variable with weight `w` moves
    /// `1/w` as far as a unit-weight variable (anchors get a large weight).
    weights: Vec<f64>,
    vars: Vec<f64>,
    /// Point entity → index of its x variable (y = index + 1).
    point_var: HashMap<EntityId, usize>,
    /// Circle entity → radius variable.
    radius_var: HashMap<EntityId, usize>,
    /// Union-find parents of points tied together by `Coincident`
    /// constraints (the smaller id is the root); used to recognise joints.
    joined: HashMap<EntityId, EntityId>,
    eqs: Vec<(Eq, Option<ConstraintId>)>,
    /// Variables a single-term linear equation holds at a value (reference
    /// geometry, fixed geometry, the distance of a driving offset): the
    /// other equations read them as constants (see [`System::blocks`]).
    pinned: Vec<bool>,
}

/// The point variable `p` lies on the line through `l0` and `l1`, stated as
/// its signed distance from the line (`Eq::PtLineDist` at zero). The plain
/// cross product `cross(l1 − l0, p − l0)` is also satisfied by a line that
/// shrinks to nothing, and Newton steps took that way out: a point put on a
/// line that could not turn collapsed the line instead of moving it.
fn on_line(p: usize, l0: usize, l1: usize) -> Eq {
    Eq::PtLineDist {
        p,
        l0,
        l1,
        d: 0.0,
        sign: 1.0,
    }
}

/// Root of a point in the coincidence union-find.
fn joint_root(parent: &HashMap<EntityId, EntityId>, mut id: EntityId) -> EntityId {
    while let Some(&p) = parent.get(&id) {
        if p == id {
            break;
        }
        id = p;
    }
    id
}

#[derive(Default)]
struct Grad {
    entries: Vec<(usize, f64)>,
}

impl Grad {
    #[inline]
    fn add(&mut self, var: usize, d: f64) {
        self.entries.push((var, d));
    }
    #[inline]
    fn add2(&mut self, p: usize, d: Vec2) {
        self.entries.push((p, d.x));
        self.entries.push((p + 1, d.y));
    }
}

#[inline]
fn pt(v: &[f64], i: usize) -> Vec2 {
    Vec2::new(v[i], v[i + 1])
}

fn radius_value(v: &[f64], r: RadiusRef) -> f64 {
    match r {
        RadiusRef::Var(i) => v[i],
        RadiusRef::Pts { center, start } => pt(v, start).distance(pt(v, center)),
    }
}

/// Adds the gradient of a radius expression scaled by `scale`.
fn radius_grad(v: &[f64], r: RadiusRef, scale: f64, g: &mut Grad) {
    match r {
        RadiusRef::Var(i) => g.add(i, scale),
        RadiusRef::Pts { center, start } => {
            let d = pt(v, start) - pt(v, center);
            let len = d.length();
            if len > 1e-300 {
                let u = d / len;
                g.add2(start, u * scale);
                g.add2(center, -u * scale);
            }
        }
    }
}

/// Evaluates one equation: residual and sparse gradient.
fn eval(eq: &Eq, v: &[f64], g: &mut Grad) -> f64 {
    g.entries.clear();
    match eq {
        Eq::Linear { terms, k } => {
            let mut s = -k;
            for &(i, c) in terms {
                s += c * v[i];
                g.add(i, c);
            }
            s
        }
        Eq::PtOnLine { p, l0, l1 } => {
            let a = pt(v, *l0);
            let b = pt(v, *l1);
            let q = pt(v, *p);
            let d = b - a;
            let w = q - a;
            // cross(d, w) = d.x w.y − d.y w.x
            g.add2(*l1, Vec2::new(w.y, -w.x));
            g.add2(*p, Vec2::new(-d.y, d.x));
            g.add2(*l0, Vec2::new(-w.y + d.y, w.x - d.x));
            d.perp_dot(w)
        }
        Eq::PtCircle { p, c, r } => {
            let d = pt(v, *p) - pt(v, *c);
            let len = d.length();
            if len > 1e-300 {
                let u = d / len;
                g.add2(*p, u);
                g.add2(*c, -u);
            }
            radius_grad(v, *r, -1.0, g);
            len - radius_value(v, *r)
        }
        Eq::Dist { a, b, d } => {
            let diff = pt(v, *a) - pt(v, *b);
            let len = diff.length();
            if len > 1e-300 {
                let u = diff / len;
                g.add2(*a, u);
                g.add2(*b, -u);
            }
            len - d
        }
        Eq::Parallel { a0, a1, b0, b1 } => {
            let d1 = pt(v, *a1) - pt(v, *a0);
            let d2 = pt(v, *b1) - pt(v, *b0);
            // cross(d1,d2) = d1.x d2.y − d1.y d2.x
            g.add2(*a1, Vec2::new(d2.y, -d2.x));
            g.add2(*a0, Vec2::new(-d2.y, d2.x));
            g.add2(*b1, Vec2::new(-d1.y, d1.x));
            g.add2(*b0, Vec2::new(d1.y, -d1.x));
            d1.perp_dot(d2)
        }
        Eq::Perp { a0, a1, b0, b1 } => {
            let d1 = pt(v, *a1) - pt(v, *a0);
            let d2 = pt(v, *b1) - pt(v, *b0);
            g.add2(*a1, d2);
            g.add2(*a0, -d2);
            g.add2(*b1, d1);
            g.add2(*b0, -d1);
            d1.dot(d2)
        }
        Eq::EqualLen { a0, a1, b0, b1 } => {
            let d1 = pt(v, *a1) - pt(v, *a0);
            let d2 = pt(v, *b1) - pt(v, *b0);
            let (l1, l2) = (d1.length(), d2.length());
            if l1 > 1e-300 {
                g.add2(*a1, d1 / l1);
                g.add2(*a0, -d1 / l1);
            }
            if l2 > 1e-300 {
                g.add2(*b1, -d2 / l2);
                g.add2(*b0, d2 / l2);
            }
            l1 - l2
        }
        Eq::EqualRadius { r1, r2 } => {
            radius_grad(v, *r1, 1.0, g);
            radius_grad(v, *r2, -1.0, g);
            radius_value(v, *r1) - radius_value(v, *r2)
        }
        Eq::Shift {
            p,
            q,
            axis,
            k,
            dirs,
        } => {
            let mut f = v[q + axis] - v[p + axis] - k;
            g.add(q + axis, 1.0);
            g.add(p + axis, -1.0);
            for &(l0, l1, t, across) in dirs {
                let d = pt(v, l1) - pt(v, l0);
                let len = d.length();
                if len <= 1e-300 {
                    continue;
                }
                let u = d / len;
                // The component of u (or of its left normal (−u.y, u.x))
                // along `axis`.
                let (comp, sign) = match (across, *axis) {
                    (false, a) => (a, 1.0),
                    (true, 0) => (1, -1.0),
                    (true, _) => (0, 1.0),
                };
                f -= t * sign * u[comp];
                let e = if comp == 0 { Vec2::X } else { Vec2::Y };
                let du = (e - u * u[comp]) * (sign / len);
                g.add2(l1, -du * t);
                g.add2(l0, du * t);
            }
            f
        }
        Eq::Minus { eq, var, scale } => {
            let f = eval(eq, v, g);
            g.add(*var, -scale);
            f - scale * v[*var]
        }
        Eq::RadiusDiff { r1, r2, d } => {
            radius_grad(v, *r2, 1.0, g);
            radius_grad(v, *r1, -1.0, g);
            radius_value(v, *r2) - radius_value(v, *r1) - d
        }
        Eq::TangentLineCircle { l0, l1, c, r, sign } => {
            let a = pt(v, *l0);
            let b = pt(v, *l1);
            let cc = pt(v, *c);
            let d = b - a;
            let len = d.length();
            if len <= 1e-300 {
                return 0.0;
            }
            let w = cc - a;
            let cr = d.perp_dot(w); // d.x w.y − d.y w.x
            let f = sign * cr / len;
            // ∂/∂b: sign * [ (w.y, -w.x)/len − cr * d/len³ ]
            let db = (Vec2::new(w.y, -w.x) / len - d * (cr / (len * len * len))) * *sign;
            // ∂/∂c: sign * (−d.y, d.x)/len
            let dc = Vec2::new(-d.y, d.x) / len * *sign;
            // ∂/∂a = −∂/∂b − ∂/∂c (f depends on a through d and w)
            let da = -db - dc;
            g.add2(*l1, db);
            g.add2(*c, dc);
            g.add2(*l0, da);
            radius_grad(v, *r, -1.0, g);
            f - radius_value(v, *r)
        }
        Eq::TangentCircles {
            c1,
            c2,
            r1,
            r2,
            sign,
        } => {
            let d = pt(v, *c1) - pt(v, *c2);
            let len = d.length();
            if len > 1e-300 {
                let u = d / len;
                g.add2(*c1, u);
                g.add2(*c2, -u);
            }
            radius_grad(v, *r1, -1.0, g);
            radius_grad(v, *r2, -sign, g);
            len - (radius_value(v, *r1) + sign * radius_value(v, *r2))
        }
        Eq::PtLineDist { p, l0, l1, d, sign } => {
            let a = pt(v, *l0);
            let b = pt(v, *l1);
            let q = pt(v, *p);
            let dir = b - a;
            let len = dir.length();
            if len <= 1e-300 {
                return 0.0;
            }
            let w = q - a;
            let cr = dir.perp_dot(w);
            let f = sign * cr / len;
            let db = (Vec2::new(w.y, -w.x) / len - dir * (cr / (len * len * len))) * *sign;
            let dq = Vec2::new(-dir.y, dir.x) / len * *sign;
            let da = -db - dq;
            g.add2(*l1, db);
            g.add2(*p, dq);
            g.add2(*l0, da);
            f - d
        }
        Eq::Angle {
            a0,
            a1,
            b0,
            b1,
            theta,
        } => {
            let d1 = pt(v, *a1) - pt(v, *a0);
            let d2 = pt(v, *b1) - pt(v, *b0);
            let (ct, st) = (theta.cos(), theta.sin());
            // f = (cross(d1,d2) cosθ − dot(d1,d2) sinθ) / (|d1||d2|) = sin(φ − θ)
            let (l1, l2) = (d1.length().max(1e-300), d2.length().max(1e-300));
            let gnum = d1.perp_dot(d2) * ct - d1.dot(d2) * st;
            let norm = l1 * l2;
            let f = gnum / norm;
            // ∂gnum/∂d1 = (d2.y cosθ − d2.x sinθ, −d2.x cosθ − d2.y sinθ)
            // ∂gnum/∂d2 = (−d1.y cosθ − d1.x sinθ, d1.x cosθ − d1.y sinθ)
            let g1 = Vec2::new(d2.y * ct - d2.x * st, -d2.x * ct - d2.y * st) / norm
                - d1 * (f / (l1 * l1));
            let g2 = Vec2::new(-d1.y * ct - d1.x * st, d1.x * ct - d1.y * st) / norm
                - d2 * (f / (l2 * l2));
            g.add2(*a1, g1);
            g.add2(*a0, -g1);
            g.add2(*b1, g2);
            g.add2(*b0, -g2);
            f
        }
        Eq::RadiusValue { r, v: val } => {
            radius_grad(v, *r, 1.0, g);
            radius_value(v, *r) - val
        }
        Eq::PerpToLine { a, b, l0, l1 } => {
            let d = pt(v, *l1) - pt(v, *l0);
            let w = pt(v, *a) - pt(v, *b);
            g.add2(*a, d);
            g.add2(*b, -d);
            g.add2(*l1, w);
            g.add2(*l0, -w);
            w.dot(d)
        }
        Eq::MidOnLine { a, b, l0, l1 } => {
            let p0 = pt(v, *l0);
            let p1 = pt(v, *l1);
            let m = (pt(v, *a) + pt(v, *b)) * 0.5;
            let d = p1 - p0;
            let w = m - p0;
            g.add2(*l1, Vec2::new(w.y, -w.x));
            g.add2(*a, Vec2::new(-d.y, d.x) * 0.5);
            g.add2(*b, Vec2::new(-d.y, d.x) * 0.5);
            g.add2(*l0, Vec2::new(-w.y + d.y, w.x - d.x));
            d.perp_dot(w)
        }
        Eq::ArcMidpoint { p, c, s, e, axis } => {
            let (cc, ss) = (pt(v, *c), pt(v, *s));
            let d = pt(v, *e) - ss;
            let len = d.length();
            let rv = ss - cc;
            let r = rv.length();
            if len <= 1e-300 || r <= 1e-300 {
                return 0.0;
            }
            let dh = d / len;
            let u = rv / r;
            // n̂ = R d̂ with R(x, y) = (y, −x); row `axis` of R.
            let (row, unit, nk) = if *axis == 0 {
                (Vec2::new(0.0, 1.0), Vec2::X, dh.y)
            } else {
                (Vec2::new(-1.0, 0.0), Vec2::Y, -dh.x)
            };
            // ∂n̂_k/∂d = (R_k − n̂_k d̂) / |d|; d = e − s.
            let dn = (row - dh * nk) / len;
            g.add2(*p, unit);
            g.add2(*c, -unit + u * nk);
            g.add2(*s, -u * nk + dn * r);
            g.add2(*e, -dn * r);
            let comp = |w: Vec2| if *axis == 0 { w.x } else { w.y };
            comp(pt(v, *p)) - comp(cc) - r * nk
        }
        Eq::PtEllipse { p, c, m, b } => {
            let d = pt(v, *p) - pt(v, *c);
            let w = pt(v, *m) - pt(v, *c);
            let minor = v[*b];
            let a2 = w.length_squared();
            if a2 <= 1e-300 || minor.abs() <= 1e-150 {
                return 0.0;
            }
            let dd = d.dot(w);
            let kk = w.perp_dot(d);
            let b2 = minor * minor;
            // q = D²/A⁴ + K²/(A² b²) with D = d·w, K = w×d, A = |w|².
            let q = dd * dd / (a2 * a2) + kk * kk / (a2 * b2);
            let q_d = 2.0 * dd / (a2 * a2);
            let q_k = 2.0 * kk / (a2 * b2);
            let q_a = -2.0 * dd * dd / (a2 * a2 * a2) - kk * kk / (a2 * a2 * b2);
            let q_b = -2.0 * kk * kk / (a2 * b2 * minor);
            // ∂D = (w; d; −w−d) on (p; m; c), ∂K = ((−w.y, w.x); (d.y, −d.x);
            // (w.y − d.y, d.x − w.x)), ∂A = (0; 2w; −2w).
            g.add2(*p, w * q_d + Vec2::new(-w.y, w.x) * q_k);
            g.add2(*m, d * q_d + Vec2::new(d.y, -d.x) * q_k + w * (2.0 * q_a));
            g.add2(
                *c,
                (-w - d) * q_d + Vec2::new(w.y - d.y, d.x - w.x) * q_k - w * (2.0 * q_a),
            );
            g.add(*b, q_b);
            q - 1.0
        }
        Eq::Curvature {
            j,
            h1,
            h2,
            alpha,
            other,
        } => {
            let (pj, p1, p2) = (pt(v, *j), pt(v, *h1), pt(v, *h2));
            let d1 = p1 - pj;
            let d2 = p2 - p1;
            let s = d1.length();
            if s <= 1e-300 {
                return 0.0;
            }
            // First term: alpha·cross(d1, d2)/|d1|.
            let x = d1.perp_dot(d2);
            let mut f = alpha * x / s;
            let mut gd1 = (Vec2::new(d2.y, -d2.x) / s - d1 * (x / (s * s * s))) * *alpha;
            let gd2 = Vec2::new(-d1.y, d1.x) * (*alpha / s);
            if let Some(b) = other {
                let vb = pt(v, b.v1) - pt(v, b.v0);
                let lb = pt(v, b.l1) - pt(v, b.l0);
                let l = lb.length_squared();
                if l <= 1e-300 {
                    return 0.0;
                }
                // Second term: alpha_b·cross(d1, v)·|d1|/L.
                let u = d1.perp_dot(vb);
                f -= b.alpha * u * s / l;
                gd1 -= (Vec2::new(vb.y, -vb.x) * s + d1 * (u / s)) * (b.alpha / l);
                let gvb = Vec2::new(-d1.y, d1.x) * (-b.alpha * s / l);
                let glb = lb * (2.0 * b.alpha * u * s / (l * l));
                g.add2(b.v1, gvb);
                g.add2(b.v0, -gvb);
                g.add2(b.l1, glb);
                g.add2(b.l0, -glb);
            }
            g.add2(*j, -gd1);
            g.add2(*h1, gd1 - gd2);
            g.add2(*h2, gd2);
            f
        }
    }
}

impl System {
    fn build(sketch: &Sketch) -> System {
        let mut vars = Vec::new();
        let mut point_var = HashMap::new();
        let mut radius_var = HashMap::new();
        let mut eqs: Vec<(Eq, Option<ConstraintId>)> = Vec::new();
        for (id, e) in &sketch.entities {
            match e {
                Entity::Point { pos } => {
                    point_var.insert(*id, vars.len());
                    vars.push(pos.x);
                    vars.push(pos.y);
                }
                Entity::Circle { radius, .. } => {
                    radius_var.insert(*id, vars.len());
                    vars.push(*radius);
                }
                Entity::Ellipse { minor, .. } => {
                    radius_var.insert(*id, vars.len());
                    vars.push(*minor);
                }
                _ => {}
            }
        }
        let mut joined: HashMap<EntityId, EntityId> = HashMap::new();
        for c in sketch.constraints.values() {
            // Only coincidences between two points tie anything together (a
            // coincident constraint on other entities produces no equation).
            if let (false, ConstraintKind::Coincident(a, b)) = (c.suppressed, &c.kind)
                && point_var.contains_key(a)
                && point_var.contains_key(b)
            {
                let (ra, rb) = (joint_root(&joined, *a), joint_root(&joined, *b));
                if ra != rb {
                    joined.insert(ra.max(rb), ra.min(rb));
                }
            }
        }
        let weights = vec![1.0; vars.len()];
        let mut sys = System {
            weights,
            vars,
            point_var,
            radius_var,
            joined,
            eqs: Vec::new(),
            pinned: Vec::new(),
        };
        // Reference geometry (the origin point, projected edges) is pinned
        // where it is: it drives the sketch but is never moved by it. Each
        // variable is pinned once: a projected line and its (reference) end
        // points pin the same coordinates, and repeated pins would count as
        // redundant equations.
        let mut pinned = std::collections::HashSet::new();
        for (id, m) in &sketch.meta {
            if m.reference {
                for var in sys.entity_vars(sketch, *id) {
                    if !pinned.insert(var) {
                        continue;
                    }
                    eqs.push((
                        Eq::Linear {
                            terms: vec![(var, 1.0)],
                            k: sys.vars[var],
                        },
                        None,
                    ));
                }
            }
        }
        // Implicit arc equations: |start − c| = |end − c|.
        for (_, e) in &sketch.entities {
            if let Entity::Arc { center, start, end } = e
                && let (Some(&c), Some(&s), Some(&en)) = (
                    sys.point_var.get(center),
                    sys.point_var.get(start),
                    sys.point_var.get(end),
                )
            {
                eqs.push((
                    Eq::EqualRadius {
                        r1: RadiusRef::Pts {
                            center: c,
                            start: s,
                        },
                        r2: RadiusRef::Pts {
                            center: c,
                            start: en,
                        },
                    },
                    None,
                ));
            }
        }
        for (cid, c) in &sketch.constraints {
            if let ConstraintKind::Offset(pairs, value) = &c.kind {
                if !c.suppressed {
                    let value = (!c.driven).then_some(*value);
                    let start = c.kind.measure(sketch).or(value).unwrap_or(0.0);
                    for eq in sys.offset_equations(sketch, pairs, value, start) {
                        eqs.push((eq, Some(*cid)));
                    }
                }
                continue;
            }
            // Driven dimensions measure the result instead of driving it.
            if !c.is_active() {
                continue;
            }
            for eq in sys.equations_for(sketch, &c.kind) {
                eqs.push((eq, Some(*cid)));
            }
        }
        for link in sketch.pattern_links() {
            for eq in sys.pattern_equations(sketch, &link) {
                eqs.push((eq, None));
            }
        }
        sys.eqs = eqs;
        sys.pinned = vec![false; sys.vars.len()];
        for (eq, _) in &sys.eqs {
            if let Eq::Linear { terms, .. } = eq
                && let [(v, c)] = terms.as_slice()
                && *c != 0.0
            {
                sys.pinned[*v] = true;
            }
        }
        sys
    }

    /// The equations that hold a pattern copy where its instance puts it.
    fn pattern_equations(&self, sk: &Sketch, link: &crate::pattern::PatternLink) -> Vec<Eq> {
        use crate::pattern::{PatternCenter, PatternDir, PatternLayout, PatternLink};
        let mut out = Vec::new();
        match *link {
            PatternLink::Size { source, copy } => {
                if let (Some(&rs), Some(&rc)) =
                    (self.radius_var.get(&source), self.radius_var.get(&copy))
                {
                    out.push(Eq::Linear {
                        terms: vec![(rc, 1.0), (rs, -1.0)],
                        k: 0.0,
                    });
                }
            }
            PatternLink::Point {
                source,
                copy,
                layout,
                index,
            } => {
                let (Some(p), Some(q)) = (self.pvar(source), self.pvar(copy)) else {
                    return out;
                };
                match layout {
                    PatternLayout::Rectangular { axes } => {
                        let mut k = Vec2::ZERO;
                        let mut dirs = Vec::new();
                        for (a, i) in axes.iter().zip(index) {
                            let t = a.step() * i as f64;
                            if i == 0 || t == 0.0 {
                                continue;
                            }
                            match a.dir {
                                PatternDir::Fixed(u) => k += u.normalize_or_zero() * t,
                                PatternDir::Line { line, flip }
                                | PatternDir::Across { line, flip } => {
                                    let Some((l0, l1)) = self.line_pts(sk, line) else {
                                        return Vec::new();
                                    };
                                    let across = matches!(a.dir, PatternDir::Across { .. });
                                    dirs.push((l0, l1, if flip { -t } else { t }, across));
                                }
                            }
                        }
                        for axis in 0..2 {
                            out.push(if dirs.is_empty() {
                                Eq::Linear {
                                    terms: vec![(q + axis, 1.0), (p + axis, -1.0)],
                                    k: k[axis],
                                }
                            } else {
                                Eq::Shift {
                                    p,
                                    q,
                                    axis,
                                    k: k[axis],
                                    dirs: dirs.clone(),
                                }
                            });
                        }
                    }
                    PatternLayout::Circular { center, .. } => {
                        let phi = layout.angle_step() * index[0] as f64;
                        let (sn, cs) = phi.sin_cos();
                        // q = c + R(phi)(p − c), coordinate by coordinate.
                        let rows = [
                            [(q, 1.0), (p, -cs), (p + 1, sn)],
                            [(q + 1, 1.0), (p, -sn), (p + 1, -cs)],
                        ];
                        // Coefficients of (cx, cy) in each row.
                        let cc = [[cs - 1.0, -sn], [sn, cs - 1.0]];
                        for (row, c) in rows.iter().zip(cc) {
                            let mut terms = row.to_vec();
                            let k = match center {
                                PatternCenter::Point(id) => {
                                    let Some(cv) = self.pvar(id) else {
                                        return Vec::new();
                                    };
                                    terms.push((cv, c[0]));
                                    terms.push((cv + 1, c[1]));
                                    0.0
                                }
                                PatternCenter::Fixed(at) => -(c[0] * at.x + c[1] * at.y),
                            };
                            out.push(Eq::Linear { terms, k });
                        }
                    }
                }
            }
        }
        out
    }

    fn pvar(&self, id: EntityId) -> Option<usize> {
        self.point_var.get(&id).copied()
    }

    /// Every variable an entity owns or is built on: the coordinates of its
    /// points and its radius / minor axis.
    fn entity_vars(&self, sk: &Sketch, id: EntityId) -> Vec<usize> {
        let mut out = Vec::new();
        let Some(e) = sk.entities.get(&id) else {
            return out;
        };
        if let Entity::Point { .. } = e
            && let Some(p) = self.pvar(id)
        {
            out.push(p);
            out.push(p + 1);
        }
        for p in e.points() {
            if let Some(p) = self.pvar(p) {
                out.push(p);
                out.push(p + 1);
            }
        }
        if let Some(&r) = self.radius_var.get(&id) {
            out.push(r);
        }
        out
    }

    fn line_pts(&self, sketch: &Sketch, id: EntityId) -> Option<(usize, usize)> {
        match sketch.entities.get(&id)? {
            Entity::Line { start, end } => Some((self.pvar(*start)?, self.pvar(*end)?)),
            _ => None,
        }
    }

    /// Are two points the same point or tied by coincident constraints?
    fn joined(&self, a: EntityId, b: EntityId) -> bool {
        a == b || joint_root(&self.joined, a) == joint_root(&self.joined, b)
    }

    /// Tangency of a line and an arc, or of two arcs, that meet at a joint
    /// (a shared or coincident end point), stated through the joint: the arc
    /// radius at the joint is perpendicular to the line, or the two centres
    /// and the joint are collinear. The distance formulation used for free
    /// curves (`Eq::TangentLineCircle`, `Eq::TangentCircles`) has a
    /// gradient that is a combination of the coincidence equations at a
    /// joint, so such a tangent constraint would remove no degree of
    /// freedom and would not be maintained while dragging.
    fn tangent_at_joint(&self, sk: &Sketch, a: EntityId, b: EntityId) -> Option<Eq> {
        let is_line = |id: EntityId| matches!(sk.entities.get(&id), Some(Entity::Line { .. }));
        let is_arc = |id: EntityId| matches!(sk.entities.get(&id), Some(Entity::Arc { .. }));
        // A conic leaves its ends towards its apex: tangent to a line that
        // ends there when the apex is on the line, to an arc when the
        // direction to the apex is square to the arc's radius.
        let conic = |id: EntityId| match sk.entities.get(&id) {
            Some(Entity::Conic {
                start, end, apex, ..
            }) => Some((*start, *end, *apex)),
            _ => None,
        };
        if let Some((c0, c1, apex)) = conic(b).or(conic(a)) {
            let other = if conic(b).is_some() { a } else { b };
            let (o0, o1) = sk.endpoints(other)?;
            for pc in [c0, c1] {
                for po in [o0, o1] {
                    if !self.joined(pc, po) {
                        continue;
                    }
                    if is_line(other) {
                        return Some(Eq::PtOnLine {
                            p: self.pvar(apex)?,
                            l0: self.pvar(o0)?,
                            l1: self.pvar(o1)?,
                        });
                    }
                    if is_arc(other) {
                        return Some(Eq::PerpToLine {
                            a: self.pvar(po)?,
                            b: self.pvar(sk.center_of(other)?)?,
                            l0: self.pvar(pc)?,
                            l1: self.pvar(apex)?,
                        });
                    }
                }
            }
            return None;
        }
        if is_arc(a) && is_line(b) {
            return self.tangent_at_joint(sk, b, a);
        }
        if is_line(a) && is_arc(b) {
            let (ls, le) = sk.endpoints(a)?;
            let (a0, a1) = sk.endpoints(b)?;
            let centre = self.pvar(sk.center_of(b)?)?;
            for pl in [ls, le] {
                for pa in [a0, a1] {
                    if self.joined(pl, pa) {
                        return Some(Eq::PerpToLine {
                            a: self.pvar(pa)?,
                            b: centre,
                            l0: self.pvar(ls)?,
                            l1: self.pvar(le)?,
                        });
                    }
                }
            }
        } else if is_arc(a) && is_arc(b) {
            let (a0, a1) = sk.endpoints(a)?;
            let (b0, b1) = sk.endpoints(b)?;
            let (ca, cb) = (self.pvar(sk.center_of(a)?)?, self.pvar(sk.center_of(b)?)?);
            for pa in [a0, a1] {
                for pb in [b0, b1] {
                    if self.joined(pa, pb) {
                        return Some(Eq::PtOnLine {
                            p: self.pvar(pa)?,
                            l0: ca,
                            l1: cb,
                        });
                    }
                }
            }
        }
        None
    }

    /// How `curve` leaves its end point `end` (see [`EndGeom`]): lines,
    /// arcs, conics and open control point splines. Fit point splines (whose
    /// end tangent depends on every fit point; a Tangent constraint is met
    /// when the spline is interpolated, see [`Sketch::spline_derivs`]) and
    /// curves without ends give `None`.
    fn end_geom(&self, sk: &Sketch, curve: EntityId, end: EntityId) -> Option<EndGeom> {
        let other_end = |a: EntityId, b: EntityId| {
            if a == end {
                Some(b)
            } else if b == end {
                Some(a)
            } else {
                None
            }
        };
        match sk.entities.get(&curve)? {
            Entity::Line { start, end: e } => Some(EndGeom::Handle {
                j: self.pvar(end)?,
                h1: self.pvar(other_end(*start, *e)?)?,
                h2: None,
                alpha: 0.0,
            }),
            Entity::Arc {
                center,
                start,
                end: e,
            } => {
                other_end(*start, *e)?;
                Some(EndGeom::Radial {
                    j: self.pvar(end)?,
                    c: self.pvar(*center)?,
                })
            }
            Entity::Conic {
                start,
                end: e,
                apex,
                rho,
            } => {
                // The rational quadratic Bézier start, apex, end with the
                // middle weight w: (n − 1)/n · w0·w2/w1² = 1/(2w²).
                let w = rho / (1.0 - rho);
                Some(EndGeom::Handle {
                    j: self.pvar(end)?,
                    h1: self.pvar(*apex)?,
                    h2: Some(self.pvar(other_end(*start, *e)?)?),
                    alpha: 1.0 / (2.0 * w * w),
                })
            }
            Entity::Spline {
                points,
                closed: false,
                fit: false,
                ..
            } if points.len() >= 2 => {
                let at_start = points.first() == Some(&end);
                if !at_start && points.last() != Some(&end) {
                    return None;
                }
                let n = sk.spline_nurbs(curve)?;
                let (inward, n): (Vec<EntityId>, _) = if at_start {
                    (points.clone(), n)
                } else {
                    (points.iter().rev().copied().collect(), n.reversed())
                };
                let alpha = start_curvature_factor(&n);
                let h2 = if inward.len() >= 3 && alpha > 0.0 {
                    Some(self.pvar(inward[2])?)
                } else {
                    None
                };
                Some(EndGeom::Handle {
                    j: self.pvar(inward[0])?,
                    h1: self.pvar(inward[1])?,
                    h2,
                    alpha,
                })
            }
            _ => None,
        }
    }

    /// The ends of `a` and `b` that meet at a joint (a shared or coincident
    /// end point) when one of them is a conic or a control point spline;
    /// lines and arcs among themselves keep [`System::tangent_at_joint`].
    fn curve_joint(&self, sk: &Sketch, a: EntityId, b: EntityId) -> Option<(EndGeom, EndGeom)> {
        let shaped = |id: EntityId| {
            matches!(
                sk.entities.get(&id),
                Some(Entity::Conic { .. } | Entity::Spline { fit: false, .. })
            )
        };
        if !shaped(a) && !shaped(b) {
            return None;
        }
        let (a0, a1) = sk.curve_ends(a)?;
        let (b0, b1) = sk.curve_ends(b)?;
        for pa in [a0, a1] {
            for pb in [b0, b1] {
                if self.joined(pa, pb) {
                    return Some((self.end_geom(sk, a, pa)?, self.end_geom(sk, b, pb)?));
                }
            }
        }
        None
    }

    /// The point pairs two symmetric entities are mirrored by, for an axis
    /// through the point variables `l0` and `l1`: two points themselves; the
    /// end points of two lines, paired so that the mirror image of the first
    /// line lies nearer the second; the centres of two circles or arcs (whose
    /// radii [`System::equations_for`] makes equal).
    fn mirrored_pairs(
        &self,
        sk: &Sketch,
        a: EntityId,
        b: EntityId,
        (l0, l1): (usize, usize),
    ) -> Vec<(EntityId, EntityId)> {
        match (sk.entities.get(&a), sk.entities.get(&b)) {
            (Some(Entity::Point { .. }), Some(Entity::Point { .. })) => vec![(a, b)],
            (
                Some(Entity::Line { start: a0, end: a1 }),
                Some(Entity::Line { start: b0, end: b1 }),
            ) => {
                let v = &self.vars;
                let (o, d) = (pt(v, l0), pt(v, l1) - pt(v, l0));
                let at = |p: EntityId| self.pvar(p).map(|i| pt(v, i));
                let mirror = |p: EntityId| {
                    let w = at(p)? - o;
                    let len2 = d.length_squared();
                    Some(if len2 > 1e-300 {
                        o + d * (2.0 * w.dot(d) / len2) - w
                    } else {
                        o + w
                    })
                };
                let gap = |x: EntityId, y: EntityId| match (mirror(x), at(y)) {
                    (Some(m), Some(q)) => m.distance(q),
                    _ => f64::INFINITY,
                };
                if gap(*a0, *b0) + gap(*a1, *b1) <= gap(*a0, *b1) + gap(*a1, *b0) {
                    vec![(*a0, *b0), (*a1, *b1)]
                } else {
                    vec![(*a0, *b1), (*a1, *b0)]
                }
            }
            _ => match (
                self.radius_ref(sk, a).and(sk.center_of(a)),
                self.radius_ref(sk, b).and(sk.center_of(b)),
            ) {
                (Some(ca), Some(cb)) => vec![(ca, cb)],
                _ => Vec::new(),
            },
        }
    }

    fn radius_ref(&self, sketch: &Sketch, id: EntityId) -> Option<(usize, RadiusRef)> {
        match sketch.entities.get(&id)? {
            Entity::Circle { center, .. } => Some((
                self.pvar(*center)?,
                RadiusRef::Var(*self.radius_var.get(&id)?),
            )),
            Entity::Arc { center, start, .. } => {
                let c = self.pvar(*center)?;
                Some((
                    c,
                    RadiusRef::Pts {
                        center: c,
                        start: self.pvar(*start)?,
                    },
                ))
            }
            _ => None,
        }
    }

    /// Variables of an ellipse: `(centre, major-axis end, semi-minor)`.
    fn ellipse_vars(&self, sketch: &Sketch, id: EntityId) -> Option<(usize, usize, usize)> {
        match sketch.entities.get(&id)? {
            Entity::Ellipse { center, major, .. } => Some((
                self.pvar(*center)?,
                self.pvar(*major)?,
                *self.radius_var.get(&id)?,
            )),
            _ => None,
        }
    }

    /// The two points whose connection is horizontal or vertical when the
    /// entity is made so: a line's end points, or an ellipse's centre and
    /// major-axis end.
    fn axis_pts(&self, sketch: &Sketch, id: EntityId) -> Option<(usize, usize)> {
        self.line_pts(sketch, id)
            .or_else(|| self.ellipse_vars(sketch, id).map(|(c, m, _)| (c, m)))
    }

    /// Centre variable of a circle, arc or ellipse.
    fn center_var(&self, sketch: &Sketch, id: EntityId) -> Option<usize> {
        self.radius_ref(sketch, id)
            .map(|(c, _)| c)
            .or_else(|| self.ellipse_vars(sketch, id).map(|(c, _, _)| c))
    }

    /// Radius of a circle or arc, or the semi-minor radius of an ellipse.
    fn radius_or_minor(&self, sketch: &Sketch, id: EntityId) -> Option<RadiusRef> {
        self.radius_ref(sketch, id).map(|(_, r)| r).or_else(|| {
            self.ellipse_vars(sketch, id)
                .map(|(_, _, b)| RadiusRef::Var(b))
        })
    }

    /// The equations of an offset: a variable for its distance, pinned to
    /// `value` when the offset is driving (a driven offset keeps every pair
    /// at one common, free distance), and one equation per pair relating
    /// the child to its parent by that distance.
    fn offset_equations(
        &mut self,
        sk: &Sketch,
        pairs: &[crate::constraint::OffsetPair],
        value: Option<f64>,
        start: f64,
    ) -> Vec<Eq> {
        let d = self.vars.len();
        self.vars.push(start);
        self.weights.push(1.0);
        let mut out = Vec::new();
        if let Some(v) = value {
            out.push(Eq::Linear {
                terms: vec![(d, 1.0)],
                k: v,
            });
        }
        for p in pairs {
            let eq = match sk.entities.get(&p.parent) {
                Some(Entity::Line { .. }) => {
                    let child_start = match sk.entities.get(&p.child) {
                        Some(Entity::Line { start, .. }) => self.pvar(*start),
                        _ => None,
                    };
                    match (self.line_pts(sk, p.parent), child_start) {
                        (Some((l0, l1)), Some(q)) => Some((
                            Eq::PtLineDist {
                                p: q,
                                l0,
                                l1,
                                d: 0.0,
                                sign: p.side,
                            },
                            1.0,
                        )),
                        _ => None,
                    }
                }
                Some(Entity::Point { .. }) => self
                    .radius_or_minor(sk, p.child)
                    .map(|r| (Eq::RadiusValue { r, v: 0.0 }, 1.0)),
                Some(_) => match (
                    self.radius_or_minor(sk, p.parent),
                    self.radius_or_minor(sk, p.child),
                ) {
                    (Some(r1), Some(r2)) => Some((Eq::RadiusDiff { r1, r2, d: 0.0 }, p.side)),
                    _ => None,
                },
                None => None,
            };
            if let Some((eq, scale)) = eq {
                out.push(Eq::Minus {
                    eq: Box::new(eq),
                    var: d,
                    scale,
                });
            }
        }
        out
    }

    fn equations_for(&self, sk: &Sketch, k: &ConstraintKind) -> Vec<Eq> {
        use ConstraintKind::*;
        let v = &self.vars;
        let mut out = Vec::new();
        match k {
            Coincident(a, b) => {
                if let (Some(a), Some(b)) = (self.pvar(*a), self.pvar(*b)) {
                    out.push(Eq::Linear {
                        terms: vec![(a, 1.0), (b, -1.0)],
                        k: 0.0,
                    });
                    out.push(Eq::Linear {
                        terms: vec![(a + 1, 1.0), (b + 1, -1.0)],
                        k: 0.0,
                    });
                }
            }
            PointOnCurve(p, c) => {
                if let Some(p) = self.pvar(*p) {
                    if let Some((l0, l1)) = self.line_pts(sk, *c) {
                        out.push(on_line(p, l0, l1));
                    } else if let Some((cc, r)) = self.radius_ref(sk, *c) {
                        out.push(Eq::PtCircle { p, c: cc, r });
                    } else if let Some((c, m, b)) = self.ellipse_vars(sk, *c) {
                        out.push(Eq::PtEllipse { p, c, m, b });
                    }
                }
            }
            Fix(e) => {
                // Pins every variable of the entity: a point, both ends of a
                // line, the centre and radius of a circle, and so on.
                for var in self.entity_vars(sk, *e) {
                    out.push(Eq::Linear {
                        terms: vec![(var, 1.0)],
                        k: v[var],
                    });
                }
            }
            Horizontal(l) => {
                if let Some((a, b)) = self.axis_pts(sk, *l) {
                    out.push(Eq::Linear {
                        terms: vec![(a + 1, 1.0), (b + 1, -1.0)],
                        k: 0.0,
                    });
                }
            }
            HorizontalPoints(a, b) => {
                if let (Some(a), Some(b)) = (self.pvar(*a), self.pvar(*b)) {
                    out.push(Eq::Linear {
                        terms: vec![(a + 1, 1.0), (b + 1, -1.0)],
                        k: 0.0,
                    });
                }
            }
            Vertical(l) => {
                if let Some((a, b)) = self.axis_pts(sk, *l) {
                    out.push(Eq::Linear {
                        terms: vec![(a, 1.0), (b, -1.0)],
                        k: 0.0,
                    });
                }
            }
            VerticalPoints(a, b) => {
                if let (Some(a), Some(b)) = (self.pvar(*a), self.pvar(*b)) {
                    out.push(Eq::Linear {
                        terms: vec![(a, 1.0), (b, -1.0)],
                        k: 0.0,
                    });
                }
            }
            Parallel(a, b) => {
                if let (Some((a0, a1)), Some((b0, b1))) =
                    (self.line_pts(sk, *a), self.line_pts(sk, *b))
                {
                    out.push(Eq::Parallel { a0, a1, b0, b1 });
                }
            }
            Perpendicular(a, b) => match (self.line_pts(sk, *a), self.line_pts(sk, *b)) {
                (Some((a0, a1)), Some((b0, b1))) => out.push(Eq::Perp { a0, a1, b0, b1 }),
                // A line normal to a circle or arc runs through its centre.
                (Some((l0, l1)), None) | (None, Some((l0, l1))) => {
                    let round = if self.line_pts(sk, *a).is_some() {
                        *b
                    } else {
                        *a
                    };
                    if let Some((c, _)) = self.radius_ref(sk, round) {
                        out.push(on_line(c, l0, l1));
                    }
                }
                (None, None) => {}
            },
            Equal(a, b) => {
                if let (Some((a0, a1)), Some((b0, b1))) =
                    (self.line_pts(sk, *a), self.line_pts(sk, *b))
                {
                    out.push(Eq::EqualLen { a0, a1, b0, b1 });
                } else if let (Some((_, r1)), Some((_, r2))) =
                    (self.radius_ref(sk, *a), self.radius_ref(sk, *b))
                {
                    out.push(Eq::EqualRadius { r1, r2 });
                }
            }
            Tangent(a, b) => {
                if let Some(eq) = self.tangent_at_joint(sk, *a, *b) {
                    out.push(eq);
                    return out;
                }
                // Control point splines (and conics among themselves or
                // with splines) are tangent where they meet end to end.
                if let Some((ea, eb)) = self.curve_joint(sk, *a, *b) {
                    out.push(joint_tangent(ea, eb));
                    return out;
                }
                let (line, circ) = if self.line_pts(sk, *a).is_some() {
                    (*a, *b)
                } else {
                    (*b, *a)
                };
                if let (Some((l0, l1)), Some((c, r))) =
                    (self.line_pts(sk, line), self.radius_ref(sk, circ))
                {
                    // Sign from the current configuration.
                    let d = pt(v, l1) - pt(v, l0);
                    let cr = d.perp_dot(pt(v, c) - pt(v, l0));
                    let sign = if cr >= 0.0 { 1.0 } else { -1.0 };
                    out.push(Eq::TangentLineCircle { l0, l1, c, r, sign });
                } else if let (Some((c1, r1)), Some((c2, r2))) =
                    (self.radius_ref(sk, *a), self.radius_ref(sk, *b))
                {
                    let dist = pt(v, c1).distance(pt(v, c2));
                    let (rv1, rv2) = (radius_value(v, r1), radius_value(v, r2));
                    // External tangency when the centres are farther apart than the larger radius.
                    let sign = if (dist - (rv1 + rv2)).abs() <= (dist - (rv1 - rv2).abs()).abs() {
                        1.0
                    } else {
                        -1.0
                    };
                    let sign = if sign < 0.0 && rv1 < rv2 { -1.0 } else { sign };
                    out.push(Eq::TangentCircles {
                        c1,
                        c2,
                        r1,
                        r2,
                        sign,
                    });
                }
            }
            Concentric(a, b) => {
                if let (Some(c1), Some(c2)) = (self.center_var(sk, *a), self.center_var(sk, *b)) {
                    out.push(Eq::Linear {
                        terms: vec![(c1, 1.0), (c2, -1.0)],
                        k: 0.0,
                    });
                    out.push(Eq::Linear {
                        terms: vec![(c1 + 1, 1.0), (c2 + 1, -1.0)],
                        k: 0.0,
                    });
                }
            }
            Midpoint(p, l) => {
                if let (Some(p), Some((a, b))) = (self.pvar(*p), self.line_pts(sk, *l)) {
                    out.push(Eq::Linear {
                        terms: vec![(p, 1.0), (a, -0.5), (b, -0.5)],
                        k: 0.0,
                    });
                    out.push(Eq::Linear {
                        terms: vec![(p + 1, 1.0), (a + 1, -0.5), (b + 1, -0.5)],
                        k: 0.0,
                    });
                } else if let (Some(p), Some(Entity::Arc { center, start, end })) =
                    (self.pvar(*p), sk.entities.get(l))
                    && let (Some(c), Some(s), Some(e)) =
                        (self.pvar(*center), self.pvar(*start), self.pvar(*end))
                {
                    for axis in 0..2 {
                        out.push(Eq::ArcMidpoint { p, c, s, e, axis });
                    }
                }
            }
            Symmetric(a, b, l) => {
                if let Some((l0, l1)) = self.line_pts(sk, *l) {
                    for (p, q) in self.mirrored_pairs(sk, *a, *b, (l0, l1)) {
                        let (pa, pb) = (self.pvar(p), self.pvar(q));
                        let (Some(pa), Some(pb)) = (pa, pb) else {
                            continue;
                        };
                        out.push(Eq::MidOnLine {
                            a: pa,
                            b: pb,
                            l0,
                            l1,
                        });
                        // A point mirrored onto itself only lies on the axis
                        // (the perpendicular equation would repeat the
                        // coincidence of the two).
                        if !self.joined(p, q) {
                            out.push(Eq::PerpToLine {
                                a: pa,
                                b: pb,
                                l0,
                                l1,
                            });
                        }
                    }
                    // Mirrored circles and arcs have one radius.
                    if let (Some((_, r1)), Some((_, r2))) =
                        (self.radius_ref(sk, *a), self.radius_ref(sk, *b))
                    {
                        out.push(Eq::EqualRadius { r1, r2 });
                    }
                }
            }
            Collinear(a, b) => {
                if let (Some((l0, l1)), Some((p0, p1)), Some((as_, ae)), Some((bs, be))) = (
                    self.line_pts(sk, *a),
                    self.line_pts(sk, *b),
                    sk.endpoints(*a),
                    sk.endpoints(*b),
                ) {
                    // An end of `b` joined to an end of `a` is on `a`'s line
                    // already: its equation would only repeat the joint.
                    let on_a = |q: EntityId| self.joined(q, as_) || self.joined(q, ae);
                    if !on_a(bs) {
                        out.push(on_line(p0, l0, l1));
                    }
                    if !on_a(be) {
                        out.push(on_line(p1, l0, l1));
                    }
                }
            }
            Distance(a, b, d) => {
                if let (Some(a), Some(b)) = (self.pvar(*a), self.pvar(*b)) {
                    out.push(Eq::Dist { a, b, d: *d });
                }
            }
            PointLineDistance(p, l, d) | LinearDiameter(p, l, d) => {
                // A linear diameter holds the point at half the value.
                let d = if matches!(k, LinearDiameter(..)) {
                    *d * 0.5
                } else {
                    *d
                };
                if let (Some(p), Some((l0, l1))) = (self.pvar(*p), self.line_pts(sk, *l)) {
                    let dir = pt(v, l1) - pt(v, l0);
                    let cr = dir.perp_dot(pt(v, p) - pt(v, l0));
                    let sign = if cr >= 0.0 { 1.0 } else { -1.0 };
                    out.push(Eq::PtLineDist { p, l0, l1, d, sign });
                }
            }
            HorizontalDistance(a, b, d) => {
                if let (Some(a), Some(b)) = (self.pvar(*a), self.pvar(*b)) {
                    out.push(Eq::Linear {
                        terms: vec![(b, 1.0), (a, -1.0)],
                        k: *d,
                    });
                }
            }
            VerticalDistance(a, b, d) => {
                if let (Some(a), Some(b)) = (self.pvar(*a), self.pvar(*b)) {
                    out.push(Eq::Linear {
                        terms: vec![(b + 1, 1.0), (a + 1, -1.0)],
                        k: *d,
                    });
                }
            }
            Length(l, d) => {
                if let Some((a, b)) = self.line_pts(sk, *l) {
                    out.push(Eq::Dist { a, b, d: *d });
                }
            }
            Angle(a, b, theta) => {
                if let (Some((a0, a1)), Some((b0, b1))) =
                    (self.line_pts(sk, *a), self.line_pts(sk, *b))
                {
                    out.push(Eq::Angle {
                        a0,
                        a1,
                        b0,
                        b1,
                        theta: *theta,
                    });
                }
            }
            Radius(c, r) => {
                if let Some(rr) = self.radius_or_minor(sk, *c) {
                    out.push(Eq::RadiusValue { r: rr, v: *r });
                }
            }
            Diameter(c, d) => {
                if let Some(rr) = self.radius_or_minor(sk, *c) {
                    out.push(Eq::RadiusValue { r: rr, v: *d * 0.5 });
                }
            }
            ConcentricDistance(a, b, d) => {
                if let (Some(r1), Some(r2)) =
                    (self.radius_or_minor(sk, *a), self.radius_or_minor(sk, *b))
                {
                    out.push(Eq::RadiusDiff { r1, r2, d: *d });
                }
            }
            // Built with its distance variable by `offset_equations`.
            Offset(..) => {}
            Curvature(a, b) => {
                // G2 includes G1: the tangency and the curvature equation.
                if let Some((ea, eb)) = self.curve_joint(sk, *a, *b)
                    && let Some(curv) = joint_curvature(ea, eb)
                {
                    out.push(joint_tangent(ea, eb));
                    out.push(curv);
                }
            }
        }
        out
    }

    /// The independent groups of the system: equations that share
    /// variables, directly or through other equations, with every variable
    /// they use. Variables in no equation belong to no block (they are free
    /// and nothing moves them). Blocks come in the order of their first
    /// equation, their equations and variables in increasing order, so the
    /// decomposition does not depend on anything but the system.
    fn blocks(&self) -> Vec<Block> {
        self.blocks_traced(None)
    }

    /// [`System::blocks`], noting in `trace` the tests the peeling made on
    /// the values of the variables (see [`PeelTest`]).
    fn blocks_traced(&self, mut trace: Option<&mut Vec<PeelTest>>) -> Vec<Block> {
        let n = self.vars.len();
        let pinned = |v: usize| self.pinned.get(v).copied().unwrap_or(false);
        let mut parent: Vec<usize> = (0..n).collect();
        fn root(parent: &mut [usize], mut i: usize) -> usize {
            while parent[i] != i {
                parent[i] = parent[parent[i]];
                i = parent[i];
            }
            i
        }
        let mut eq_vars: Vec<Vec<usize>> = Vec::with_capacity(self.eqs.len());
        for (eq, _) in &self.eqs {
            let mut vs = Vec::new();
            vars_of(eq, &mut vs);
            vs.retain(|v| *v < n);
            vs.sort_unstable();
            vs.dedup();
            // A pinned variable is a constant for an equation that also reads
            // free ones: it ties nothing together (a dimension from the
            // origin does not join everything dimensioned from the origin
            // into one block). Equations of pinned variables only join
            // their pins.
            if vs.iter().any(|v| !pinned(*v)) {
                vs.retain(|v| !pinned(*v));
            }
            for w in vs.windows(2) {
                let (a, b) = (root(&mut parent, w[0]), root(&mut parent, w[1]));
                if a != b {
                    parent[a.max(b)] = a.min(b);
                }
            }
            eq_vars.push(vs);
        }
        let mut index: std::collections::HashMap<usize, usize> = Default::default();
        let mut blocks: Vec<Block> = Vec::new();
        let mut in_block = vec![false; n];
        for (e, vs) in eq_vars.iter().enumerate() {
            let Some(&first) = vs.first() else {
                continue;
            };
            let r = root(&mut parent, first);
            let b = *index.entry(r).or_insert_with(|| {
                blocks.push(Block::default());
                blocks.len() - 1
            });
            blocks[b].eqs.push(e);
            for &v in vs {
                if !in_block[v] {
                    in_block[v] = true;
                    blocks[b].vars.push(v);
                }
            }
        }
        for b in &mut blocks {
            b.vars.sort_unstable();
            b.pins = b.vars.iter().all(|v| pinned(*v));
            self.peel(b, trace.as_deref_mut());
        }
        blocks
    }

    /// The structure of the system: the number of variables, the variables
    /// each equation reads and the pinned variables. Two systems with the
    /// same structure have the same blocks (as long as the peeling's tests
    /// come out the same, see [`PeelTest`]) and the same patterns and
    /// orderings in them.
    fn structure(&self) -> Vec<usize> {
        let mut out = vec![self.vars.len(), self.eqs.len()];
        let mut vs = Vec::new();
        for (eq, _) in &self.eqs {
            vs.clear();
            vars_of(eq, &mut vs);
            out.push(vs.len());
            out.extend_from_slice(&vs);
        }
        out.extend(self.pinned.iter().map(|&p| usize::from(p)));
        out
    }

    /// Do the tests of `trace`, made by the peeling of a system of the same
    /// structure, come out the same on the values of this one? Then the
    /// peeling would take out the same equations in the same order.
    fn replays(&self, trace: &[PeelTest]) -> bool {
        let mut g = Grad::default();
        trace.iter().all(|t| {
            eval(&self.eqs[t.eq].0, &self.vars, &mut g);
            let (passed, own) = peel_test(&g, &t.private, &t.own);
            passed == t.passed && (!passed || own == t.chose_own)
        })
    }

    /// Is `v` one of the variables of block `b` (its pinned variables are
    /// constants for the other blocks)?
    #[inline]
    fn in_block(&self, b: &Block, v: usize) -> bool {
        b.pins || !self.pinned.get(v).copied().unwrap_or(false)
    }

    /// The variables of equation `e` that are variables of block `b`.
    fn block_vars_of(&self, b: &Block, e: usize, out: &mut Vec<usize>) {
        let at = out.len();
        vars_of(&self.eqs[e].0, out);
        let mut k = at;
        for i in at..out.len() {
            if self.in_block(b, out[i]) {
                out[k] = out[i];
                k += 1;
            }
        }
        out.truncate(k);
    }

    /// Residuals and the dense Jacobian of one block (rows: its equations,
    /// columns: its variables; `col` maps a variable to its column).
    fn block_residual_jacobian(&self, b: &Block, col: &[usize]) -> (DVector<f64>, DMatrix<f64>) {
        let mut r = DVector::zeros(b.eqs.len());
        let mut j = DMatrix::zeros(b.eqs.len(), b.vars.len());
        let mut g = Grad::default();
        for (row, &e) in b.eqs.iter().enumerate() {
            r[row] = eval(&self.eqs[e].0, &self.vars, &mut g);
            for &(v, d) in &g.entries {
                if self.in_block(b, v) {
                    j[(row, col[v])] += d;
                }
            }
        }
        (r, j)
    }

    /// Is the block solved with sparse factorizations?
    fn is_sparse(b: &Block) -> bool {
        b.vars.len() > sparse_min_vars()
    }

    /// Residuals and the sparse Jacobian of one block (rows: its equations,
    /// columns: its variables).
    fn block_residual_rows(&self, b: &Block, col: &[usize]) -> (Vec<f64>, sparse::Rows) {
        let mut r = Vec::with_capacity(b.eqs.len());
        let mut j = sparse::Rows::new(b.vars.len());
        self.block_residual_rows_into(b, col, &mut r, &mut j);
        (r, j)
    }

    /// [`System::block_residual_rows`] into `r` and `j` (their contents are
    /// replaced).
    fn block_residual_rows_into(
        &self,
        b: &Block,
        col: &[usize],
        r: &mut Vec<f64>,
        j: &mut sparse::Rows,
    ) {
        r.clear();
        j.clear();
        j.ncols = b.vars.len();
        let mut g = Grad::default();
        let mut entries = Vec::new();
        for &e in &b.eqs {
            r.push(eval(&self.eqs[e].0, &self.vars, &mut g));
            entries.clear();
            entries.extend(
                g.entries
                    .iter()
                    .filter(|(v, _)| self.in_block(b, *v))
                    .map(|&(v, d)| (col[v], d)),
            );
            j.push(&mut entries);
        }
    }

    /// Residuals of one block.
    fn block_residuals(&self, b: &Block) -> Vec<f64> {
        let mut g = Grad::default();
        b.eqs
            .iter()
            .map(|&e| eval(&self.eqs[e].0, &self.vars, &mut g))
            .collect()
    }

    /// The numerical rank of a block's Jacobian (the singular values above
    /// `1e-9` of the largest, as [`numerical_rank`] counts them).
    fn block_rank(&self, b: &Block, col: &[usize]) -> usize {
        if b.eqs.is_empty() {
            return 0;
        }
        self.block_analysis(b, col).rank()
    }

    /// The rank analysis of a block's Jacobian at the current values: the
    /// sparse QR for a large block (or the dense SVD where that cannot be
    /// trusted), the dense SVD otherwise.
    fn block_analysis(&self, b: &Block, col: &[usize]) -> BlockRank {
        if Self::is_sparse(b) {
            let (_, j) = self.block_residual_rows(b, col);
            block_rank_of(&j)
        } else {
            BlockRank::Dense(numerical_rank(&self.block_residual_jacobian(b, col).1))
        }
    }

    /// Takes out of a large block every equation that has a variable no
    /// other remaining equation uses, with a non-zero derivative: its row
    /// has the only entry of that column, so it is independent of the rest
    /// (rank one) and can be satisfied afterwards by moving that variable
    /// alone. Repeats until nothing more comes out; what remains (the
    /// core) is the genuinely coupled part. Exact, and deterministic: the
    /// equations are visited in order.
    fn peel(&self, b: &mut Block, mut trace: Option<&mut Vec<PeelTest>>) {
        if b.vars.len() <= PEEL_MIN_VARS {
            return;
        }
        let mut eq_vars: Vec<Vec<usize>> = Vec::with_capacity(b.eqs.len());
        let mut count: std::collections::HashMap<usize, usize> = Default::default();
        let mut users: std::collections::HashMap<usize, Vec<usize>> = Default::default();
        for (k, &e) in b.eqs.iter().enumerate() {
            let mut vs = Vec::new();
            self.block_vars_of(b, e, &mut vs);
            vs.sort_unstable();
            vs.dedup();
            for &v in &vs {
                *count.entry(v).or_default() += 1;
                users.entry(v).or_default().push(k);
            }
            eq_vars.push(vs);
        }
        // Variables only one equation of the block uses at all (an arc's
        // centre): a peeled equation moves those when it has any, so shared
        // points (a dragged joint) stay where they are.
        let original = count.clone();
        let mut g = Grad::default();
        let mut gone = vec![false; b.eqs.len()];
        let mut queue: std::collections::VecDeque<usize> = (0..b.eqs.len()).collect();
        let mut queued = vec![true; b.eqs.len()];
        while let Some(k) = queue.pop_front() {
            queued[k] = false;
            if gone[k] {
                continue;
            }
            let private: Vec<usize> = eq_vars[k]
                .iter()
                .copied()
                .filter(|v| count[v] == 1)
                .collect();
            if private.is_empty() {
                continue;
            }
            eval(&self.eqs[b.eqs[k]].0, &self.vars, &mut g);
            let own: Vec<usize> = private
                .iter()
                .copied()
                .filter(|v| original[v] == 1)
                .collect();
            let (passed, chose_own) = peel_test(&g, &private, &own);
            if let Some(t) = trace.as_deref_mut() {
                t.push(PeelTest {
                    eq: b.eqs[k],
                    private: private.clone(),
                    own: own.clone(),
                    passed,
                    chose_own,
                });
            }
            if !passed {
                continue;
            }
            gone[k] = true;
            let moves = if chose_own { own } else { private };
            b.peeled.push((b.eqs[k], moves));
            for &v in &eq_vars[k] {
                let c = count.get_mut(&v).expect("counted");
                *c -= 1;
                if *c == 1 {
                    for &other in &users[&v] {
                        if !gone[other] && !queued[other] {
                            queued[other] = true;
                            queue.push_back(other);
                        }
                    }
                }
            }
        }
        if b.peeled.is_empty() {
            return;
        }
        let core: Vec<usize> = b
            .eqs
            .iter()
            .enumerate()
            .filter(|(k, _)| !gone[*k])
            .map(|(_, e)| *e)
            .collect();
        let mut core_vars: Vec<usize> = core
            .iter()
            .flat_map(|e| {
                let mut vs = Vec::new();
                self.block_vars_of(b, *e, &mut vs);
                vs
            })
            .collect();
        core_vars.sort_unstable();
        core_vars.dedup();
        b.eqs = core;
        b.vars = core_vars;
    }

    /// Satisfies the peeled equations of a block, the last taken out first,
    /// each by the smallest change of its own variables. Returns the
    /// equations left unsatisfied.
    fn solve_peeled(&mut self, b: &Block) -> Vec<usize> {
        let mut g = Grad::default();
        let mut failed = Vec::new();
        for (e, private) in b.peeled.iter().rev() {
            let mut ok = false;
            for _ in 0..30 {
                let r = eval(&self.eqs[*e].0, &self.vars, &mut g);
                if r.abs() <= RES_TOL {
                    ok = true;
                    break;
                }
                let mut grad: Vec<(usize, f64)> = Vec::new();
                for (v, d) in &g.entries {
                    if private.contains(v) {
                        match grad.iter_mut().find(|(w, _)| w == v) {
                            Some((_, x)) => *x += d,
                            None => grad.push((*v, *d)),
                        }
                    }
                }
                let n2: f64 = grad.iter().map(|(_, d)| d * d).sum();
                if n2 <= f64::MIN_POSITIVE {
                    break;
                }
                for (v, d) in grad {
                    self.vars[v] -= r * d / n2;
                }
            }
            if !ok {
                failed.push(*e);
            }
        }
        failed
    }

    /// The column of every variable inside its block (`usize::MAX` for
    /// variables in no block).
    fn columns(&self, blocks: &[Block]) -> Vec<usize> {
        let mut col = vec![usize::MAX; self.vars.len()];
        for b in blocks {
            for (i, &v) in b.vars.iter().enumerate() {
                col[v] = i;
            }
        }
        col
    }

    fn write_back(&self, sketch: &mut Sketch) {
        for (id, e) in sketch.entities.iter_mut() {
            match e {
                Entity::Point { pos } => {
                    if let Some(&i) = self.point_var.get(id) {
                        *pos = Vec2::new(self.vars[i], self.vars[i + 1]);
                    }
                }
                Entity::Circle { radius, .. } => {
                    if let Some(&i) = self.radius_var.get(id) {
                        *radius = self.vars[i].abs();
                    }
                }
                Entity::Ellipse { minor, .. } => {
                    if let Some(&i) = self.radius_var.get(id) {
                        *minor = self.vars[i].abs();
                    }
                }
                _ => {}
            }
        }
    }
}

/// Convergence tolerance on residuals (model units / dimensionless).
const RES_TOL: f64 = 1e-9;

/// Solves the sketch constraints in place. Driven dimensions are not
/// equations; they receive the measurements of the solved geometry.
pub fn solve(sketch: &mut Sketch) -> SolveResult {
    let mut sys = System::build(sketch);
    let out = run_keep(&mut sys);
    let free = sys.under_constrained(sketch, out.result.dof, &out);
    let mut res = out.result;
    res.under_constrained = free;
    sys.write_back(sketch);
    sketch.update_driven();
    res
}

/// Solves while keeping the `anchors` still: among all ways of satisfying
/// the constraints, the one that moves the anchored entities least is
/// taken, so applying a constraint moves the later picks towards the first
/// one. Anchors still move when nothing else can satisfy
/// the constraints.
pub fn solve_anchored(sketch: &mut Sketch, anchors: &[EntityId]) -> SolveResult {
    let mut sys = System::build(sketch);
    for a in anchors {
        for var in sys.entity_vars(sketch, *a) {
            sys.weights[var] = ANCHOR_WEIGHT;
        }
    }
    if sys.weights.iter().all(|w| *w == ANCHOR_WEIGHT) {
        // Anchoring everything anchors nothing.
        sys.weights.iter_mut().for_each(|w| *w = 1.0);
    }
    let out = run_keep(&mut sys);
    let free = sys.under_constrained(sketch, out.result.dof, &out);
    let mut res = out.result;
    res.under_constrained = free;
    sys.write_back(sketch);
    sketch.update_driven();
    res
}

/// Weight of an anchored variable in the step metric.
const ANCHOR_WEIGHT: f64 = 1e6;

impl System {
    /// Variables with a free direction in the null space of the Jacobian,
    /// which has `dof` dimensions (the degrees of freedom the rank leaves).
    /// `run` is what [`run`] worked out for the current values: its blocks
    /// and the rank analysis of each, which is reused rather than redone.
    fn free_variables(&self, dof: usize, run: &Run) -> Vec<bool> {
        let n = self.vars.len();
        if n == 0 || dof == 0 {
            return vec![false; n];
        }
        let blocks = &run.blocks;
        let col = self.columns(blocks);
        // A variable in no equation is free.
        let mut free: Vec<bool> = col.iter().map(|c| *c == usize::MAX).collect();
        // The private variables of a peeled equation are free unless the
        // equation pins its only one (its other variables all fixed):
        // decided after the cores, the last peeled first.
        let mut peeled_rules: Vec<(usize, Vec<usize>)> = Vec::new();
        for b in blocks {
            for (e, private) in &b.peeled {
                for v in private {
                    free[*v] = false;
                }
                peeled_rules.push((*e, private.clone()));
            }
        }
        for (k, b) in blocks.iter().enumerate().filter(|(_, b)| !b.eqs.is_empty()) {
            let computed;
            let analysis = match run.ranks.get(k).and_then(Option::as_ref) {
                Some(r) => r,
                None => {
                    computed = self.block_analysis(b, &col);
                    &computed
                }
            };
            let rank = match analysis {
                BlockRank::Sparse(qr, order) => {
                    for (i, f) in sparse_free_columns(qr, order).into_iter().enumerate() {
                        if f {
                            free[b.vars[i]] = true;
                        }
                    }
                    continue;
                }
                BlockRank::Dense(rank) => *rank,
            };
            let (_, j) = self.block_residual_jacobian(b, &col);
            let nb = b.vars.len();
            let dof_b = nb.saturating_sub(rank);
            if dof_b == 0 {
                continue;
            }
            if dof_b >= nb {
                b.vars.iter().for_each(|v| free[*v] = true);
                continue;
            }
            // The null space of J is the kernel of JᵀJ, spanned by the
            // eigenvectors of its `dof_b` smallest eigenvalues.
            // (Thresholding the eigenvalues instead loses free directions:
            // their rounding errors, about ε·λmax, are larger than the rank
            // threshold of 1e-18·λmax.)
            let jtj = j.transpose() * &j;
            let eig = jtj.symmetric_eigen();
            let mut order: Vec<usize> = (0..nb).collect();
            order.sort_by(|a, b| {
                eig.eigenvalues[*a]
                    .total_cmp(&eig.eigenvalues[*b])
                    .then(a.cmp(b))
            });
            for &k in order.iter().take(dof_b) {
                let column = eig.eigenvectors.column(k);
                for (i, v) in b.vars.iter().enumerate() {
                    if column[i].abs() > 1e-6 {
                        free[*v] = true;
                    }
                }
            }
        }
        // Peeled equations, in the reverse of the order they came out (the
        // variables they share with later ones are settled by then).
        for (e, private) in peeled_rules.iter().rev() {
            let mut vs = Vec::new();
            vars_of(&self.eqs[*e].0, &mut vs);
            vs.sort_unstable();
            vs.dedup();
            let others_free = vs.iter().any(|v| !private.contains(v) && free[*v]);
            if private.len() > 1 || others_free {
                for v in private {
                    free[*v] = true;
                }
            }
        }
        free
    }

    /// Entities that own or are built on a free variable, sorted by id;
    /// `dof` is the solve's count of degrees of freedom.
    fn under_constrained(&self, sketch: &Sketch, dof: usize, run: &Run) -> Vec<EntityId> {
        let free = self.free_variables(dof, run);
        let mut out: Vec<EntityId> = sketch
            .entities
            .keys()
            .filter(|id| self.entity_vars(sketch, **id).iter().any(|&v| free[v]))
            .copied()
            .collect();
        out.sort();
        out
    }
}

/// Solves while dragging `point` towards `target`: the point is moved to
/// the target first, then the minimum-norm Newton iteration pulls the
/// geometry back onto the constraints by the smallest possible change, so
/// the point stays as close to the target as the constraints allow.
pub fn solve_with_drag(sketch: &mut Sketch, point: EntityId, target: Vec2) -> SolveResult {
    solve_with_drag_cached(sketch, point, target, &mut DragCache::default())
}

/// [`solve_with_drag`] for one pointer move of a drag gesture: `cache`
/// lives for the gesture (a new one at the press, see [`DragCache`]) and
/// keeps what the moves share, so a move costs the Newton steps alone. The
/// solved positions are those of [`solve_with_drag`]; the degrees of
/// freedom and redundant equations are those of the first move (the
/// constraints are the same throughout, and a full solve on release counts
/// them again).
pub fn solve_with_drag_cached(
    sketch: &mut Sketch,
    point: EntityId,
    target: Vec2,
    cache: &mut DragCache,
) -> SolveResult {
    let mut sys = System::build(sketch);
    if let Some(p) = sys.pvar(point) {
        sys.vars[p] = target.x;
        sys.vars[p + 1] = target.y;
    }
    let res = run_drag(&mut sys, cache);
    sys.write_back(sketch);
    sketch.update_driven();
    res
}

/// What the pointer moves of one drag share: the decomposition of the
/// system into blocks (with what [`System::peel`] took out of them), the
/// minimum degree orderings and symbolic Cholesky factorizations of the
/// blocks on the sparse path, the buffers of their Newton steps, and the
/// rank of every block. Made empty at the press of a drag
/// ([`DragCache::default`]) and filled by the first move
/// ([`solve_with_drag_cached`], [`solve_with_rim_drag_cached`]). Each move
/// checks that the system has the same structure (the same variables, the
/// same equations on them, the same pinned variables) and that the peeling
/// would take out the same equations; when it does not (a constraint added
/// or deleted, a curve degenerating) the move works everything out afresh,
/// as an uncached solve does. A copy starts empty.
#[derive(Default)]
pub struct DragCache {
    state: Option<DragState>,
}

impl Clone for DragCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for DragCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DragCache")
            .field("filled", &self.state.is_some())
            .finish()
    }
}

impl DragCache {
    /// Has a move filled the cache? (Tests.)
    #[cfg(test)]
    fn is_filled(&self) -> bool {
        self.state.is_some()
    }
}

/// The contents of a [`DragCache`].
struct DragState {
    /// The structure the rest was worked out for ([`System::structure`]).
    structure: Vec<usize>,
    blocks: Vec<Block>,
    col: Vec<usize>,
    /// The tests the peeling of `blocks` made.
    trace: Vec<PeelTest>,
    /// The ordering and factorization of each block on the sparse path,
    /// once a move has needed it.
    setups: Vec<Option<NormalSetup>>,
    /// The rank of each block's core, from the first move.
    ranks: Option<Vec<usize>>,
}

/// One move of a drag: [`run`], with what `cache` holds for a system of the
/// same structure.
fn run_drag(sys: &mut System, cache: &mut DragCache) -> SolveResult {
    let structure = sys.structure();
    let same = cache
        .state
        .as_ref()
        .is_some_and(|s| s.structure == structure && sys.replays(&s.trace));
    if !same {
        let mut trace = Vec::new();
        let blocks = sys.blocks_traced(Some(&mut trace));
        let col = sys.columns(&blocks);
        let setups = (0..blocks.len()).map(|_| None).collect();
        cache.state = Some(DragState {
            structure,
            blocks,
            col,
            trace,
            setups,
            ranks: None,
        });
    }
    let st = cache.state.as_mut().expect("filled above");
    let (result, _, ranks) = run_blocks(
        sys,
        &st.blocks,
        &st.col,
        &mut st.setups,
        st.ranks.as_deref(),
    );
    if st.ranks.is_none() {
        st.ranks = Some(ranks);
    }
    result
}

/// Weight of the handle a rim drag pulls on: it stays at the cursor.
const HANDLE_WEIGHT: f64 = 1e9;

/// Weight of the points that hold a dragged circle or arc in its place (a
/// circle's centre, an arc's end points): they move only where the size of
/// the curve cannot change (a millionth of the change otherwise).
const STIFF_WEIGHT: f64 = 1e6;

/// Drags a circle or an arc by its rim towards `target`, the way the
/// Select tool does: a circle grows or shrinks about its centre and an arc
/// bulges between its end points, so that the curve passes through the
/// target. Where the constraints hold the size the curve moves instead, and
/// where they hold everything nothing moves. The rest of the sketch follows
/// with the smallest change, as in [`solve_with_drag`]. `None` (and nothing
/// changes) when `curve` is not a circle or an arc.
pub fn solve_with_rim_drag(
    sketch: &mut Sketch,
    curve: EntityId,
    target: Vec2,
) -> Option<SolveResult> {
    solve_with_rim_drag_cached(sketch, curve, target, &mut DragCache::default())
}

/// [`solve_with_rim_drag`] for one pointer move of a rim drag, with the
/// [`DragCache`] of the gesture (see [`solve_with_drag_cached`]).
pub fn solve_with_rim_drag_cached(
    sketch: &mut Sketch,
    curve: EntityId,
    target: Vec2,
    cache: &mut DragCache,
) -> Option<SolveResult> {
    let mut sys = System::build(sketch);
    let (c, r) = sys.radius_ref(sketch, curve)?;
    let stiff = match sketch.entities.get(&curve)? {
        Entity::Circle { .. } => vec![c, c + 1],
        Entity::Arc { start, end, .. } => {
            let (s, e) = (sys.pvar(*start)?, sys.pvar(*end)?);
            vec![s, s + 1, e, e + 1]
        }
        _ => return None,
    };
    for var in stiff {
        sys.weights[var] = STIFF_WEIGHT;
    }
    // A handle on the curve's circle, at the target.
    let h = sys.vars.len();
    sys.vars.extend([target.x, target.y]);
    sys.weights.extend([HANDLE_WEIGHT, HANDLE_WEIGHT]);
    sys.eqs.push((Eq::PtCircle { p: h, c, r }, None));
    let res = run_drag(&mut sys, cache);
    sys.write_back(sketch);
    sketch.update_driven();
    Some(res)
}

/// Solves like [`solve`] but leaves out the per-entity analysis
/// ([`SolveResult::under_constrained`] stays empty), which costs about as
/// much again as the solve on large sketches. For callers that only need
/// the status, the degrees of freedom and the count of redundant equations,
/// such as [`crate::auto`], which tries many candidate constraints.
pub fn solve_counts(sketch: &mut Sketch) -> SolveResult {
    let mut sys = System::build(sketch);
    let res = run(&mut sys);
    sys.write_back(sketch);
    sketch.update_driven();
    res
}

fn run(sys: &mut System) -> SolveResult {
    run_keep(sys).result
}

/// What [`run_keep`] worked out: the result, the blocks and the rank
/// analysis of each block at the solution (`None` for a block without
/// equations), for the free-entity analysis that may follow.
struct Run {
    result: SolveResult,
    blocks: Vec<Block>,
    ranks: Vec<Option<BlockRank>>,
}

/// The rank analysis of a block's Jacobian.
enum BlockRank {
    /// The numerical rank of the dense SVD.
    Dense(usize),
    /// The sparse QR factorization of the Jacobian (its columns in the
    /// order given).
    Sparse(sparse::SparseQr, Vec<usize>),
}

impl BlockRank {
    fn rank(&self) -> usize {
        match self {
            Self::Dense(r) => *r,
            Self::Sparse(qr, _) => qr.rank,
        }
    }
}

fn run_keep(sys: &mut System) -> Run {
    let blocks = sys.blocks();
    let col = sys.columns(&blocks);
    let mut setups: Vec<Option<NormalSetup>> = (0..blocks.len()).map(|_| None).collect();
    let (result, ranks, _) = run_blocks(sys, &blocks, &col, &mut setups, None);
    Run {
        result,
        blocks,
        ranks,
    }
}

/// Solves `blocks` (those of pinned variables first) and adds up what they
/// give: the result, the rank analysis of each block at the values it ended
/// with (`None` for a block without equations) and the rank of each block's
/// core. `setups` holds the ordering and symbolic factorization of each
/// block on the sparse path: worked out where it is `None`, kept for the
/// next solve of the same structure (see [`DragCache`]). `known`, the core
/// ranks of an earlier solve of the same structure, takes the place of the
/// rank analysis (none is made then).
fn run_blocks(
    sys: &mut System,
    blocks: &[Block],
    col: &[usize],
    setups: &mut [Option<NormalSetup>],
    known: Option<&[usize]>,
) -> (SolveResult, Vec<Option<BlockRank>>, Vec<usize>) {
    let n = sys.vars.len();
    let mut ranks: Vec<Option<BlockRank>> = (0..blocks.len()).map(|_| None).collect();
    let mut core_ranks = vec![0; blocks.len()];
    let mut total = SolveResult {
        status: SolveStatus::Ok,
        dof: n,
        redundant: 0,
        residual: 0.0,
        iterations: 0,
        violated: vec![],
        under_constrained: vec![],
    };
    // The violated constraints in the order of their equations.
    let mut violated: Vec<(usize, ConstraintId)> = Vec::new();
    // Pinned variables first: the other blocks read them as constants (a
    // dragged fixed point goes back where it is fixed before anything
    // reads it).
    let order: Vec<usize> = (0..blocks.len())
        .filter(|k| blocks[*k].pins)
        .chain((0..blocks.len()).filter(|k| !blocks[*k].pins))
        .collect();
    for k in order {
        let b = &blocks[k];
        let want_rank = known.is_none();
        let mut r = if b.eqs.is_empty() {
            BlockResult {
                status: SolveStatus::Ok,
                rank: 0,
                residual: 0.0,
                iterations: 0,
                violated: vec![],
                analysis: None,
            }
        } else if System::is_sparse(b) {
            run_block_sparse(sys, b, col, &mut setups[k], want_rank)
        } else {
            run_block(sys, b, col, want_rank)
        };
        if let Some(known) = known {
            r.rank = known[k];
        }
        core_ranks[k] = r.rank;
        // Redundancy is a property of the core: the peeled equations are
        // independent of the rest by construction (each has a variable of
        // its own), so they add as much rank as equations.
        let redundant = b.eqs.len().saturating_sub(r.rank);
        if !b.peeled.is_empty() {
            r.rank += b.peeled.len();
            let mut g = Grad::default();
            for e in sys.solve_peeled(b) {
                let res = eval(&sys.eqs[e].0, &sys.vars, &mut g).abs();
                r.residual = r.residual.max(res);
                if res > RES_TOL * 1000.0 {
                    if r.status == SolveStatus::Ok {
                        r.status = SolveStatus::NotConverged;
                    }
                    if let Some(c) = sys.eqs[e].1 {
                        r.violated.push((e, c));
                    }
                }
            }
        }
        ranks[k] = r.analysis.take();
        total.dof = total.dof.saturating_sub(r.rank);
        total.redundant += redundant;
        total.residual = total.residual.max(r.residual);
        total.iterations = total.iterations.max(r.iterations);
        violated.extend(r.violated);
        total.status = match (total.status, r.status) {
            (SolveStatus::Conflicting, _) | (_, SolveStatus::Conflicting) => {
                SolveStatus::Conflicting
            }
            (SolveStatus::NotConverged, _) | (_, SolveStatus::NotConverged) => {
                SolveStatus::NotConverged
            }
            _ => SolveStatus::Ok,
        };
    }
    violated.sort_by_key(|(e, _)| *e);
    for (_, c) in violated {
        if !total.violated.contains(&c) {
            total.violated.push(c);
        }
    }
    (total, ranks, core_ranks)
}

/// What solving one block gave.
struct BlockResult {
    status: SolveStatus,
    rank: usize,
    residual: f64,
    iterations: usize,
    /// `(equation, constraint)` of the equations left unsatisfied.
    violated: Vec<(usize, ConstraintId)>,
    /// The rank analysis of the block at the values it ended with (`None`
    /// when none was asked for).
    analysis: Option<BlockRank>,
}

/// Damped minimum-norm Newton iteration on one block: only its variables
/// move. Without `want_rank` the rank analysis at the end is left out (the
/// rank comes out as zero).
fn run_block(sys: &mut System, b: &Block, col: &[usize], want_rank: bool) -> BlockResult {
    let weights: Vec<f64> = b.vars.iter().map(|v| sys.weights[*v]).collect();
    // The damping floor lives in the weighted metric too, so uniformly
    // weighted variables solve exactly like unweighted ones.
    let floor = 1.0
        / weights
            .iter()
            .cloned()
            .fold(f64::INFINITY, f64::min)
            .clamp(1e-300, f64::INFINITY);
    let mut lambda = 1e-8;
    let mut iterations = 0;
    let mut stalled = false;
    for iter in 0..80 {
        iterations = iter + 1;
        let (r, j) = sys.block_residual_jacobian(b, col);
        if r.amax() <= RES_TOL {
            break;
        }
        let phi = r.norm_squared();
        // Minimum-norm damped step in the weighted metric:
        // δ = W⁻¹Jᵀ (J W⁻¹ Jᵀ + λ(I + diag)) ⁻¹ (−r).
        let mut jt = j.transpose();
        for (row, w) in weights.iter().enumerate() {
            if *w != 1.0 {
                let scale = 1.0 / w;
                for c in 0..jt.ncols() {
                    jt[(row, c)] *= scale;
                }
            }
        }
        let jjt = &j * &jt;
        let mut accepted = false;
        for _ in 0..12 {
            let mut a = jjt.clone();
            for i in 0..a.nrows() {
                a[(i, i)] += lambda * (floor + a[(i, i)]);
            }
            let Some(chol) = a.cholesky() else {
                lambda *= 10.0;
                continue;
            };
            let y = chol.solve(&(-&r));
            let delta = &jt * y;
            let old: Vec<f64> = b.vars.iter().map(|v| sys.vars[*v]).collect();
            for (k, v) in b.vars.iter().enumerate() {
                sys.vars[*v] = old[k] + delta[k];
            }
            let (r_new, _) = sys.block_residual_jacobian(b, col);
            let phi_new = r_new.norm_squared();
            if phi_new.is_finite() && phi_new < phi {
                accepted = true;
                lambda = (lambda / 4.0).max(1e-14);
                break;
            }
            for (k, v) in b.vars.iter().enumerate() {
                sys.vars[*v] = old[k];
            }
            lambda *= 10.0;
        }
        if !accepted {
            stalled = true;
            break;
        }
    }
    let (r, j) = sys.block_residual_jacobian(b, col);
    let residual = r.amax();
    let rank = if want_rank { numerical_rank(&j) } else { 0 };
    let analysis = want_rank.then_some(BlockRank::Dense(rank));
    let mut violated = Vec::new();
    let loose = RES_TOL * 1000.0;
    if residual > loose {
        for (row, &e) in b.eqs.iter().enumerate() {
            if r[row].abs() > loose
                && let Some(c) = sys.eqs[e].1
            {
                violated.push((e, c));
            }
        }
    }
    let status = if residual <= loose {
        SolveStatus::Ok
    } else if stalled {
        SolveStatus::Conflicting
    } else {
        SolveStatus::NotConverged
    };
    BlockResult {
        status,
        rank,
        residual,
        iterations,
        violated,
        analysis,
    }
}

/// [`run_block`] for a large block, with sparse matrices: the same damped
/// minimum-norm Newton iteration, its normal equations
/// `(J W⁻¹ Jᵀ + λ(floor + diag)) y = −r` factored by a sparse Cholesky in
/// minimum degree order, and the rank from a sparse QR. `setup` is the
/// block's ordering and symbolic factorization: worked out on the first step
/// when it is `None` (a block that is solved already, most of a sketch that
/// is being edited, needs none), and kept.
fn run_block_sparse(
    sys: &mut System,
    b: &Block,
    col: &[usize],
    setup: &mut Option<NormalSetup>,
    want_rank: bool,
) -> BlockResult {
    let m = b.eqs.len();
    let weights: Vec<f64> = b.vars.iter().map(|v| sys.weights[*v]).collect();
    let inv_w: Vec<f64> = weights.iter().map(|w| 1.0 / w).collect();
    let floor = 1.0
        / weights
            .iter()
            .cloned()
            .fold(f64::INFINITY, f64::min)
            .clamp(1e-300, f64::INFINITY);
    let mut lambda = 1e-8;
    let mut iterations = 0;
    let mut stalled = false;
    let mut r = Vec::with_capacity(m);
    let mut j = sparse::Rows::new(b.vars.len());
    // The residuals at the values the iteration ends with, when it has
    // them already.
    let mut done: Option<Vec<f64>> = None;
    for iter in 0..80 {
        iterations = iter + 1;
        sys.block_residual_rows_into(b, col, &mut r, &mut j);
        if r.iter().fold(0.0f64, |a, x| a.max(x.abs())) <= RES_TOL {
            done = Some(std::mem::take(&mut r));
            break;
        }
        let phi: f64 = r.iter().map(|x| x * x).sum();
        if setup.is_none() {
            *setup = Some(NormalSetup::of(sys, b, col, &j));
        }
        if !setup.as_mut().is_some_and(|s| s.assemble(&j, &inv_w)) {
            // The Jacobian has an entry the pattern lacks (an equation
            // whose gradient reads a variable its structure does not list,
            // which no equation does): the pattern is worked out again with
            // it, rather than going dense.
            let mut s = NormalSetup::of(sys, b, col, &j);
            assert!(
                s.assemble(&j, &inv_w),
                "the pattern holds the Jacobian it was made from"
            );
            *setup = Some(s);
        }
        let NormalSetup {
            order,
            pos,
            chol,
            dense,
            work,
            ..
        } = setup.as_mut().expect("set up above");
        let k = dense.len();
        let old: Vec<f64> = b.vars.iter().map(|v| sys.vars[*v]).collect();
        let mut accepted = false;
        let mut converged = false;
        for _ in 0..12 {
            // The damping of the dense path: λ(floor + the diagonal of N).
            work.damped.copy_values(&work.normal);
            for (d, n0) in work.damped.diag.iter_mut().zip(&work.full_diag) {
                *d += lambda * (floor + n0);
            }
            if !chol.factor(&work.damped) {
                lambda *= 10.0;
                continue;
            }
            work.y.clear();
            work.y.extend(order.iter().map(|&i| -r[i]));
            chol.solve(&mut work.y);
            if k > 0 && !woodbury(chol, work) {
                lambda *= 10.0;
                continue;
            }
            let y_rows: Vec<f64> = (0..m).map(|i| work.y[pos[i]]).collect();
            let delta = j.mul_t(&y_rows);
            for (k, v) in b.vars.iter().enumerate() {
                sys.vars[*v] = old[k] + delta[k] * inv_w[k];
            }
            let r_new = sys.block_residuals(b);
            let phi_new: f64 = r_new.iter().map(|x| x * x).sum();
            if phi_new.is_finite() && phi_new < phi {
                accepted = true;
                lambda = (lambda / 4.0).max(1e-14);
                // The next step would find these residuals within the
                // tolerance and stop: it stops now, counted as it was.
                if iter + 1 < 80 && r_new.iter().fold(0.0f64, |a, x| a.max(x.abs())) <= RES_TOL {
                    iterations = iter + 2;
                    done = Some(r_new);
                    converged = true;
                }
                break;
            }
            for (k, v) in b.vars.iter().enumerate() {
                sys.vars[*v] = old[k];
            }
            lambda *= 10.0;
        }
        if !accepted {
            stalled = true;
            break;
        }
        if converged {
            break;
        }
    }
    let (r, analysis) = if want_rank {
        sys.block_residual_rows_into(b, col, &mut r, &mut j);
        (r, Some(block_rank_of(&j)))
    } else {
        (done.unwrap_or_else(|| sys.block_residuals(b)), None)
    };
    let residual = r.iter().fold(0.0f64, |a, x| a.max(x.abs()));
    let rank = analysis.as_ref().map_or(0, BlockRank::rank);
    let mut violated = Vec::new();
    let loose = RES_TOL * 1000.0;
    if residual > loose {
        for (row, &e) in b.eqs.iter().enumerate() {
            if r[row].abs() > loose
                && let Some(c) = sys.eqs[e].1
            {
                violated.push((e, c));
            }
        }
    }
    let status = if residual <= loose {
        SolveStatus::Ok
    } else if stalled {
        SolveStatus::Conflicting
    } else {
        SolveStatus::NotConverged
    };
    BlockResult {
        status,
        rank,
        residual,
        iterations,
        violated,
        analysis,
    }
}

/// The pattern of the normal matrix `J W⁻¹ Jᵀ` of a block (rows sharing a
/// column are neighbours), its minimum degree order (`order[new] = old`,
/// `pos[old] = new`), its symbolic Cholesky factorization, and the buffers
/// the Newton steps fill.
struct NormalSetup {
    order: Vec<usize>,
    pos: Vec<usize>,
    chol: sparse::Cholesky,
    /// Dense columns (read by more than `√m` equations, at least 16: the
    /// coordinates of a line many Equal or Parallel constraints refer to):
    /// left out of the pattern, which they would fill with one clique of
    /// rows each, and added back as a low-rank update.
    dense: Vec<usize>,
    /// Is the column one of the dense ones?
    is_dense: Vec<bool>,
    /// Where the products of the entries of the Jacobian go in the normal
    /// matrix, for the pattern of the Jacobian it was worked out for.
    plan: Option<AssemblePlan>,
    work: NormalWork,
}

/// What [`NormalSetup::assemble`] does with a Jacobian of one pattern
/// (`start`, `cols` as in [`sparse::Rows`]), worked out once: entry `q` of
/// the Jacobian is `j.vals[q]`.
struct AssemblePlan {
    start: Vec<usize>,
    cols: Vec<usize>,
    /// Each dense column's entries as `(row position, q)`, in increasing
    /// positions.
    dense: Vec<Vec<(usize, usize)>>,
    /// The products of the other columns in the order they are added:
    /// `(column, q, q', target)`, the target being a diagonal entry (below
    /// the number of rows) or, past it, an entry left of the diagonal.
    terms: Vec<(usize, usize, usize, usize)>,
}

/// The values a Newton step of a block on the sparse path works with, kept
/// between steps (and between the moves of a drag) so they are not
/// allocated again.
struct NormalWork {
    /// `N = J W⁻¹ Jᵀ` without the dense columns, on the setup's pattern
    /// (rows in the factorization's order).
    normal: sparse::Symmetric,
    /// `N` damped, the matrix that is factored.
    damped: sparse::Symmetric,
    /// The dense columns as `U` (`N + U Uᵀ` is the whole normal matrix):
    /// each column's `(row, value)` in increasing rows.
    u: Vec<Vec<(usize, f64)>>,
    /// `A⁻¹ U` ([`woodbury`]), in groups of [`WOODBURY_GROUP`] columns: entry
    /// `i` of column `t` of a group of `k` columns at `[i * k + t]`.
    z: Vec<Vec<f64>>,
    /// The diagonal of the whole normal matrix.
    full_diag: Vec<f64>,
    /// The right-hand side and solution of the step.
    y: Vec<f64>,
}

/// At most this many dense columns are handled as a low-rank update; more
/// stay in the factorization.
const MAX_DENSE_COLUMNS: usize = 64;

/// The columns of `U` are solved for in groups of this many, the groups in
/// parallel (each column's solution is the same whatever the grouping).
const WOODBURY_GROUP: usize = 4;

/// Turns `y = A⁻¹ b` (in `work.y`) into `(A + U Uᵀ)⁻¹ b` with the
/// factorization of `A` (Woodbury: `y − Z (I + Uᵀ Z)⁻¹ Uᵀ y`,
/// `Z = A⁻¹ U`). False when the small system is not positive definite.
fn woodbury(chol: &sparse::Cholesky, work: &mut NormalWork) -> bool {
    use rayon::prelude::*;
    let k = work.u.len();
    let m = work.y.len();
    let NormalWork { u, z, y, .. } = work;
    z.resize_with(k.div_ceil(WOODBURY_GROUP), Vec::new);
    z.par_iter_mut().enumerate().for_each(|(g, zg)| {
        let cols = &u[g * WOODBURY_GROUP..(g * WOODBURY_GROUP + WOODBURY_GROUP).min(k)];
        let kg = cols.len();
        zg.clear();
        zg.resize(m * kg, 0.0);
        for (t, col) in cols.iter().enumerate() {
            for &(p, v) in col {
                zg[p * kg + t] = v;
            }
        }
        chol.solve_many(zg, kg);
    });
    let group = |t: usize| {
        let g = t / WOODBURY_GROUP;
        let kg = WOODBURY_GROUP.min(k - g * WOODBURY_GROUP);
        (&z[g], kg, t % WOODBURY_GROUP)
    };
    // The entries of U that are zero add nothing to these sums, and the
    // Cholesky factorization reads the lower triangle only.
    let mut s = DMatrix::<f64>::identity(k, k);
    for i in 0..k {
        for t in 0..=i {
            let (zg, kg, c) = group(t);
            s[(i, t)] += u[i].iter().map(|&(p, x)| x * zg[p * kg + c]).sum::<f64>();
        }
    }
    let rhs = DVector::from_iterator(
        k,
        u.iter()
            .map(|ui| ui.iter().map(|&(p, x)| x * y[p]).sum::<f64>()),
    );
    let Some(c) = s.cholesky() else {
        return false;
    };
    let t = c.solve(&rhs);
    // Each entry of y takes the columns' corrections in their order.
    for (j, yj) in y.iter_mut().enumerate() {
        for (tc, tt) in t.iter().enumerate() {
            let (zg, kg, c) = group(tc);
            *yj -= zg[j * kg + c] * tt;
        }
    }
    true
}

impl NormalSetup {
    /// The setup for the equations of block `b`: each row's pattern is
    /// the variables its equation reads and the entries of row `j` of the
    /// Jacobian.
    fn of(sys: &System, b: &Block, col: &[usize], j: &sparse::Rows) -> Self {
        #[cfg(test)]
        SETUPS.with(|c| c.set(c.get() + 1));
        let (m, n) = (b.eqs.len(), b.vars.len());
        let mut users: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (i, &e) in b.eqs.iter().enumerate() {
            let mut vs = Vec::new();
            sys.block_vars_of(b, e, &mut vs);
            let mut cs: Vec<usize> = vs.into_iter().map(|v| col[v]).collect();
            if i < j.nrows() {
                cs.extend_from_slice(j.row(i).0);
            }
            cs.sort_unstable();
            cs.dedup();
            for c in cs {
                users[c].push(i);
            }
        }
        let limit = ((m as f64).sqrt()).max(16.0) as usize;
        let mut dense: Vec<usize> = (0..n).filter(|c| users[*c].len() > limit).collect();
        if dense.len() > MAX_DENSE_COLUMNS {
            dense.clear();
        }
        let mut is_dense = vec![false; n];
        for &c in &dense {
            is_dense[c] = true;
        }
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); m];
        for (c, us) in users.iter().enumerate() {
            if is_dense[c] {
                continue;
            }
            for &a in us {
                adj[a].extend(us.iter().copied().filter(|&x| x != a));
            }
        }
        for a in &mut adj {
            a.sort_unstable();
            a.dedup();
        }
        let order = sparse::min_degree(&adj);
        let pos = sparse::inverse(&order);
        let template = sparse::Symmetric::new(
            m,
            adj.iter()
                .enumerate()
                .flat_map(|(i, ns)| ns.iter().map(move |&k| (i, k)))
                .map(|(i, k)| (pos[i], pos[k])),
        );
        let chol = sparse::Cholesky::symbolic(&template);
        let work = NormalWork {
            damped: template.clone(),
            normal: template,
            u: vec![Vec::new(); dense.len()],
            z: Vec::new(),
            full_diag: Vec::new(),
            y: Vec::new(),
        };
        Self {
            order,
            pos,
            chol,
            dense,
            is_dense,
            plan: None,
            work,
        }
    }

    /// The plan of [`NormalSetup::assemble`] for the pattern of `j`; `None`
    /// when `j` has an entry outside the pattern the setup was made for.
    fn plan_for(&self, j: &sparse::Rows) -> Option<AssemblePlan> {
        let (m, n) = (j.nrows(), j.ncols);
        let pos = &self.pos;
        // J by columns, each column's rows in increasing order.
        let mut by_col: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
        for i in 0..m {
            for q in j.start[i]..j.start[i + 1] {
                by_col[j.cols[q]].push((i, q));
            }
        }
        let dense = self
            .dense
            .iter()
            .map(|&c| {
                let mut d: Vec<(usize, usize)> =
                    by_col[c].iter().map(|&(a, q)| (pos[a], q)).collect();
                d.sort_unstable_by_key(|e| e.0);
                d
            })
            .collect();
        let normal = &self.work.normal;
        let mut terms = Vec::new();
        for (c, list) in by_col.iter().enumerate() {
            if self.is_dense[c] {
                continue;
            }
            for &(a, qa) in list {
                for &(o, qo) in list {
                    let (pa, po) = (pos[a], pos[o]);
                    if po > pa {
                        continue;
                    }
                    let target = if pa == po {
                        pa
                    } else {
                        let (s, e) = (normal.start[pa], normal.start[pa + 1]);
                        m + s + normal.cols[s..e].binary_search(&po).ok()?
                    };
                    terms.push((c, qa, qo, target));
                }
            }
        }
        Some(AssemblePlan {
            start: j.start.clone(),
            cols: j.cols.clone(),
            dense,
            terms,
        })
    }

    /// Fills the work buffers from the Jacobian `j`: the normal matrix
    /// `N = J W⁻¹ Jᵀ` without the dense columns (its rows in the
    /// factorization's order), those columns as `U` (`N = Nₛ + U Uᵀ`, added
    /// back by Woodbury's identity) and the diagonal of the whole `N`. False
    /// when `j` has an entry outside the pattern the setup was made for.
    fn assemble(&mut self, j: &sparse::Rows, inv_w: &[f64]) -> bool {
        let fits = self
            .plan
            .as_ref()
            .is_some_and(|p| p.start == j.start && p.cols == j.cols);
        if !fits {
            self.plan = self.plan_for(j);
        }
        let Some(plan) = &self.plan else {
            return false;
        };
        let m = j.nrows();
        let w = &mut self.work;
        w.normal.clear();
        w.full_diag.clear();
        w.full_diag.resize(m, 0.0);
        for ((u, d), &c) in w.u.iter_mut().zip(&plan.dense).zip(&self.dense) {
            let s = inv_w[c].sqrt();
            u.clear();
            for &(p, q) in d {
                let va = j.vals[q];
                u.push((p, va * s));
                w.full_diag[p] += va * va * inv_w[c];
            }
        }
        for &(c, qa, qo, target) in &plan.terms {
            let v = j.vals[qa] * j.vals[qo] * inv_w[c];
            let t = target;
            if t < m {
                w.normal.diag[t] += v;
            } else {
                w.normal.vals[t - m] += v;
            }
        }
        for (f, d) in w.full_diag.iter_mut().zip(&w.normal.diag) {
            *f += d;
        }
        true
    }
}

/// A relative bound under which [`block_rank_of`] does not trust a sparse
/// QR: ten times the rank threshold of [`numerical_rank`].
const RANK_CHECK: f64 = 1e-8;

/// The rank analysis of a large block's sparse Jacobian: its sparse QR,
/// checked. A QR without column pivoting finds an exact dependency (what
/// reaches the diagonal there is rounding noise, below the threshold), but
/// it can keep a set of columns that is only nearly independent: the
/// diagonal of `R` stays above the threshold while `R` itself is nearly
/// singular, and the rank comes out larger than the singular values say.
/// An estimate of the smallest singular value of `R` (inverse iteration,
/// which can only overestimate it) catches that, and the dense SVD then
/// decides, as for a small block; blocks of more than
/// [`DENSE_RANK_MAX_VARS`] variables keep the QR's rank.
fn block_rank_of(j: &sparse::Rows) -> BlockRank {
    let (qr, order, smax) = sparse_qr(j);
    if qr.rank > 0
        && j.ncols <= DENSE_RANK_MAX_VARS
        && qr.min_singular_estimate(8) <= RANK_CHECK * smax.max(1.0)
    {
        note_dense_fallback();
        return BlockRank::Dense(numerical_rank(&j.to_dense()));
    }
    BlockRank::Sparse(qr, order)
}

/// The QR factorization of a block's sparse Jacobian with its columns in
/// minimum degree order (of the graph of columns sharing a row), that
/// order, and the estimate of the largest singular value its threshold is
/// relative to. Entries up to `1e-9` of the largest singular value count
/// as zero, as in [`numerical_rank`].
fn sparse_qr(j: &sparse::Rows) -> (sparse::SparseQr, Vec<usize>, f64) {
    let n = j.ncols;
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..j.nrows() {
        let (cs, _) = j.row(i);
        for &a in cs {
            adj[a].extend(cs.iter().copied().filter(|&x| x != a));
        }
    }
    for a in &mut adj {
        a.sort_unstable();
        a.dedup();
    }
    let order = sparse::min_degree(&adj);
    let pos = sparse::inverse(&order);
    let mut permuted = sparse::Rows::new(n);
    let mut entries = Vec::new();
    for i in 0..j.nrows() {
        let (cs, vs) = j.row(i);
        entries.clear();
        entries.extend(cs.iter().zip(vs).map(|(c, v)| (pos[*c], *v)));
        permuted.push(&mut entries);
    }
    let smax = j.norm2();
    (
        sparse::SparseQr::new(&permuted, 1e-9 * smax.max(1.0)),
        order,
        smax,
    )
}

/// The columns of a sparse Jacobian with a free direction in its null
/// space, from its QR factorization `qr` (columns in the order `order`):
/// those with a component in either of two combinations of the null space
/// basis the factorization gives (with fixed coefficients, so a
/// cancellation would need an exact coincidence).
fn sparse_free_columns(qr: &sparse::SparseQr, order: &[usize]) -> Vec<bool> {
    let n = order.len();
    if qr.rank >= n {
        return vec![false; n];
    }
    let mut free = vec![false; n];
    for k in 0..2 {
        let x =
            qr.null_vector(|c| 1.0 + 0.37 * (((c * 7919 + k * 104_729) % 1000) as f64) / 1000.0);
        let big = x.iter().fold(0.0f64, |a, v| a.max(v.abs()));
        for (p, v) in x.iter().enumerate() {
            if v.abs() > 1e-7 * big {
                free[order[p]] = true;
            }
        }
    }
    free
}

fn numerical_rank(j: &DMatrix<f64>) -> usize {
    if j.nrows() == 0 || j.ncols() == 0 {
        return 0;
    }
    let svd = j.clone().svd(false, false);
    let smax = svd.singular_values.iter().cloned().fold(0.0f64, f64::max);
    if smax <= 0.0 {
        return 0;
    }
    svd.singular_values
        .iter()
        .filter(|&&s| s > 1e-9 * smax.max(1.0))
        .count()
}

/// Degrees of freedom of the sketch without modifying it.
pub fn degrees_of_freedom(sketch: &Sketch) -> usize {
    let sys = System::build(sketch);
    let blocks = sys.blocks();
    let col = sys.columns(&blocks);
    let rank: usize = blocks
        .iter()
        .map(|b| sys.block_rank(b, &col) + b.peeled.len())
        .sum();
    sys.vars.len().saturating_sub(rank)
}

/// Would the solver turn `kind` into equations in `sketch` as it is (with
/// its coincidences)? A constraint it has none for would be kept but never
/// enforced: a tangency or curvature constraint between curves that do not
/// meet end to end, a curvature constraint between a line and an arc, and
/// so on. The constraint tools refuse such picks.
pub fn has_equations(sketch: &Sketch, kind: &ConstraintKind) -> bool {
    let sys = System::build(sketch);
    !sys.equations_for(sketch, kind).is_empty()
}

#[cfg(test)]
mod joint_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constraint::ConstraintKind as K;
    use cad_math::Vec2;

    pub(super) fn check_gradients(sketch: &Sketch) {
        let sys = System::build(sketch);
        let mut g = Grad::default();
        for (eq, _) in &sys.eqs {
            let base = eval(eq, &sys.vars, &mut g);
            let grad = g.entries.clone();
            let h = 1e-7;
            for col in 0..sys.vars.len() {
                let mut v2 = sys.vars.clone();
                v2[col] += h;
                let mut g2 = Grad::default();
                let fd = (eval(eq, &v2, &mut g2) - base) / h;
                let an: f64 = grad.iter().filter(|(c, _)| *c == col).map(|(_, d)| d).sum();
                assert!(
                    (fd - an).abs() < 1e-5 * (1.0 + an.abs()),
                    "gradient mismatch {eq:?} col {col}: fd {fd} an {an}"
                );
            }
        }
    }

    #[test]
    fn rectangle_fully_defined() {
        let mut sk = Sketch::new();
        let [l0, l1, _l2, l3] = sk.add_rectangle(Vec2::new(0.1, -0.2), Vec2::new(4.3, 2.9));
        let (p0, _) = sk.endpoints(l0).unwrap();
        sk.add_constraint(K::Fix(p0));
        sk.add_constraint(K::Length(l0, 10.0));
        sk.add_constraint(K::Length(l1, 5.0));
        let _ = l3;
        check_gradients(&sk);
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        assert_eq!(r.dof, 0, "{r:?}");
        let (a, b) = sk.endpoints(l0).unwrap();
        assert!(sk.point(a).unwrap().distance(Vec2::new(0.1, -0.2)) < 1e-9);
        assert!((sk.point(b).unwrap().x - 10.1).abs() < 1e-9);
        let (_, c) = sk.endpoints(l1).unwrap();
        assert!((sk.point(c).unwrap().y - 4.8).abs() < 1e-9);
    }

    #[test]
    fn underconstrained_moves_minimally() {
        let mut sk = Sketch::new();
        let l = sk.add_line(Vec2::ZERO, Vec2::new(3.0, 1.0));
        sk.add_constraint(K::Horizontal(l));
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok);
        assert_eq!(r.dof, 3);
        let (a, b) = sk.endpoints(l).unwrap();
        let (pa, pb) = (sk.point(a).unwrap(), sk.point(b).unwrap());
        assert!((pa.y - pb.y).abs() < 1e-9);
        // Minimum-norm: both endpoints move by 0.5 towards each other in y.
        assert!((pa.y - 0.5).abs() < 1e-9 && (pb.y - 0.5).abs() < 1e-9);
    }

    #[test]
    fn tangent_arc_and_dimensions() {
        let mut sk = Sketch::new();
        let base = sk.add_line(Vec2::ZERO, Vec2::new(10.0, 0.0));
        let (b0, b1) = sk.endpoints(base).unwrap();
        sk.add_constraint(K::Fix(b0));
        sk.add_constraint(K::Horizontal(base));
        sk.add_constraint(K::Length(base, 10.0));
        let circle = sk.add_circle(Vec2::new(5.0, 2.5), 2.0);
        sk.add_constraint(K::Tangent(base, circle));
        sk.add_constraint(K::Radius(circle, 3.0));
        let c = sk.center_of(circle).unwrap();
        sk.add_constraint(K::VerticalPoints(c, b1));
        check_gradients(&sk);
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        let cp = sk.point(c).unwrap();
        assert!(
            (cp.y - 3.0).abs() < 1e-8 && (cp.x - 10.0).abs() < 1e-8,
            "{cp:?}"
        );
        assert!((sk.radius(circle).unwrap() - 3.0).abs() < 1e-9);
        assert_eq!(r.dof, 0, "{r:?}");
        // Angle + perpendicular + equal
        let mut sk = Sketch::new();
        let a = sk.add_line(Vec2::ZERO, Vec2::new(5.0, 0.0));
        let b = sk.add_line(Vec2::ZERO, Vec2::new(4.0, 3.9));
        let (a0, _) = sk.endpoints(a).unwrap();
        let (b0, _) = sk.endpoints(b).unwrap();
        sk.add_constraint(K::Fix(a0));
        sk.add_constraint(K::Horizontal(a));
        sk.add_constraint(K::Coincident(a0, b0));
        sk.add_constraint(K::Equal(a, b));
        sk.add_constraint(K::Angle(a, b, 60f64.to_radians()));
        sk.add_constraint(K::Length(a, 5.0));
        check_gradients(&sk);
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        assert_eq!(r.dof, 0);
        let (_, b1) = sk.endpoints(b).unwrap();
        let p = sk.point(b1).unwrap();
        assert!(
            p.distance(Vec2::new(2.5, 2.5 * 3f64.sqrt())) < 1e-8,
            "{p:?}"
        );
    }

    #[test]
    fn conflicting_constraints_reported() {
        let mut sk = Sketch::new();
        let l = sk.add_line(Vec2::ZERO, Vec2::new(1.0, 0.0));
        let c1 = sk.add_constraint(K::Length(l, 2.0));
        let c2 = sk.add_constraint(K::Length(l, 3.0));
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Conflicting, "{r:?}");
        assert!(r.violated.contains(&c1) || r.violated.contains(&c2));
    }

    #[test]
    fn drag_respects_constraints() {
        let mut sk = Sketch::new();
        let l = sk.add_line(Vec2::ZERO, Vec2::new(4.0, 0.0));
        let (a, b) = sk.endpoints(l).unwrap();
        sk.add_constraint(K::Fix(a));
        sk.add_constraint(K::Length(l, 4.0));
        let r = solve_with_drag(&mut sk, b, Vec2::new(0.0, 10.0));
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        let pb = sk.point(b).unwrap();
        assert!((pb.length() - 4.0).abs() < 1e-7, "{pb:?}");
        assert!(pb.y > 3.9, "{pb:?}");
    }

    #[test]
    fn symmetric_midpoint_collinear() {
        let mut sk = Sketch::new();
        let axis = sk.add_line(Vec2::new(0.0, -1.0), Vec2::new(0.0, 5.0));
        let (x0, x1) = sk.endpoints(axis).unwrap();
        sk.add_constraint(K::Fix(x0));
        sk.add_constraint(K::Fix(x1));
        let p = sk.add_point(Vec2::new(-2.0, 1.0));
        let q = sk.add_point(Vec2::new(3.0, 1.5));
        sk.add_constraint(K::Symmetric(p, q, axis));
        sk.add_constraint(K::Fix(p));
        let m = sk.add_point(Vec2::new(0.3, 0.3));
        let seg = sk.add_line_between(p, q);
        sk.add_constraint(K::Midpoint(m, seg));
        check_gradients(&sk);
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        let (pp, pq, pm) = (
            sk.point(p).unwrap(),
            sk.point(q).unwrap(),
            sk.point(m).unwrap(),
        );
        assert!(pq.distance(Vec2::new(2.0, 1.0)) < 1e-8, "{pq:?}");
        assert!(pm.distance(Vec2::new(0.0, 1.0)) < 1e-8, "{pm:?}");
        let _ = pp;
        assert_eq!(r.dof, 0);
    }

    /// A line and an arc meeting at a joint, with the line fixed.
    fn line_and_joined_arc(shared: bool) -> (Sketch, EntityId, EntityId) {
        let mut sk = Sketch::new();
        let line = sk.add_line(Vec2::ZERO, Vec2::new(10.0, 0.0));
        let (s, e) = sk.endpoints(line).unwrap();
        sk.add_constraint(K::Fix(s));
        sk.add_constraint(K::Fix(e));
        let arc = sk.add_arc(
            Vec2::new(10.0, 5.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(15.0, 5.0),
        );
        let (a0, a1) = sk.endpoints(arc).unwrap();
        if shared {
            // Make the arc start on the line's end point itself.
            if let Some(Entity::Arc { start, .. }) = sk.entities.get_mut(&arc) {
                *start = e;
            }
            sk.entities.shift_remove(&a0);
            sk.meta.shift_remove(&a0);
        } else {
            sk.add_constraint(K::Coincident(e, a0));
        }
        sk.add_constraint(K::Tangent(line, arc));
        let _ = a1;
        (sk, line, arc)
    }

    #[test]
    fn tangent_at_a_joint_removes_a_degree_of_freedom() {
        for shared in [false, true] {
            let (mut sk, line, arc) = line_and_joined_arc(shared);
            check_gradients(&sk);
            let r = solve(&mut sk);
            assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
            // The free arc keeps its radius and sweep (2 DOF): the tangent
            // constraint is independent of the coincidence at the joint.
            assert_eq!((r.dof, r.redundant), (2, 0), "shared: {shared}, {r:?}");
            // Dragging the arc's end moves the centre along the line's normal
            // so that the arc stays tangent at the joint.
            let (_, end) = sk.endpoints(arc).unwrap();
            let r = solve_with_drag(&mut sk, end, Vec2::new(14.0, 9.0));
            assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
            let centre = sk.point(sk.center_of(arc).unwrap()).unwrap();
            assert!((centre.x - 10.0).abs() < 1e-6, "{centre:?}");
            let radius = sk.radius(arc).unwrap();
            assert!((centre.y - radius).abs() < 1e-6, "{centre:?} {radius}");
            let _ = line;
        }
    }

    #[test]
    fn tangent_arcs_share_a_tangent_line_at_their_joint() {
        let mut sk = Sketch::new();
        let first = sk.add_arc(Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(0.0, 5.0));
        let second = sk.add_arc(
            Vec2::new(0.0, 10.0),
            Vec2::new(0.0, 5.0),
            Vec2::new(-5.0, 10.0),
        );
        let (_, a1) = sk.endpoints(first).unwrap();
        let (b0, _) = sk.endpoints(second).unwrap();
        sk.add_constraint(K::Coincident(a1, b0));
        sk.add_constraint(K::Tangent(first, second));
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        // 12 coordinates, two implicit equal-radius equations, the
        // coincidence (2) and the tangency (1).
        assert_eq!((r.dof, r.redundant), (12 - 2 - 2 - 1, 0), "{r:?}");
        let (ca, cb) = (
            sk.point(sk.center_of(first).unwrap()).unwrap(),
            sk.point(sk.center_of(second).unwrap()).unwrap(),
        );
        let joint = sk.point(a1).unwrap();
        assert!((ca - joint).perp_dot(cb - joint).abs() < 1e-8);
        // A tangent constraint between curves that do not meet keeps the
        // distance formulation (circle variables included).
        let mut free = Sketch::new();
        let line = free.add_line(Vec2::new(-5.0, 0.0), Vec2::new(5.0, 0.0));
        let (l0, l1) = free.endpoints(line).unwrap();
        free.add_constraint(K::Fix(l0));
        free.add_constraint(K::Fix(l1));
        let circle = free.add_circle(Vec2::new(0.0, 3.0), 2.0);
        free.add_constraint(K::Tangent(line, circle));
        check_gradients(&free);
        let r = solve(&mut free);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        let centre = free.point(free.center_of(circle).unwrap()).unwrap();
        assert!((centre.y - free.radius(circle).unwrap()).abs() < 1e-8);
    }

    #[test]
    fn coincident_constraints_on_non_points_do_not_create_joints() {
        // `Coincident` with a line produces no equation, so it must not make
        // two unrelated points look joined (which would turn the tangency
        // below into the joint form and leave it unsatisfied).
        let mut sk = Sketch::new();
        let line = sk.add_line(Vec2::new(-5.0, 0.0), Vec2::new(10.0, 0.0));
        let (s, e) = sk.endpoints(line).unwrap();
        sk.add_constraint(K::Fix(s));
        sk.add_constraint(K::Fix(e));
        let arc = sk.add_arc(
            Vec2::new(3.0, 6.0),
            Vec2::new(3.0, 2.0),
            Vec2::new(7.0, 6.0),
        );
        let (_, arc_end) = sk.endpoints(arc).unwrap();
        let other = sk.add_line(Vec2::new(0.0, 8.0), Vec2::new(9.0, 9.0));
        sk.add_constraint(K::Coincident(e, other));
        sk.add_constraint(K::Coincident(arc_end, other));
        sk.add_constraint(K::Tangent(line, arc));
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        let centre = sk.point(sk.center_of(arc).unwrap()).unwrap();
        assert!(
            (centre.y - sk.radius(arc).unwrap()).abs() < 1e-8,
            "centre {centre:?}, radius {}",
            sk.radius(arc).unwrap()
        );
    }

    fn ellipse_of(sk: &Sketch, id: EntityId) -> cad_geom::curve2::Ellipse2 {
        match sk.curve(id).unwrap().curve {
            cad_geom::Curve2::Ellipse(e) => e,
            other => panic!("expected an ellipse, got {other:?}"),
        }
    }

    #[test]
    fn point_on_ellipse_is_exact_and_differentiable() {
        let mut sk = Sketch::new();
        let made = sk
            .add_ellipse(Vec2::new(1.0, 2.0), Vec2::new(6.0, 4.0), 2.0)
            .unwrap();
        let e = made.curves[0];
        let p = sk.add_point(Vec2::new(3.0, 6.0));
        sk.add_constraint(K::PointOnCurve(p, e));
        check_gradients(&sk);
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        // A free ellipse (5), a free point (2) and one equation.
        assert_eq!((r.dof, r.redundant), (6, 0), "{r:?}");
        let el = ellipse_of(&sk, e);
        let d = sk.point(p).unwrap() - el.center;
        let (x, y) = (d.dot(el.xdir), el.xdir.perp_dot(d));
        let residual = (x / el.a).powi(2) + (y / el.b).powi(2) - 1.0;
        assert!(residual.abs() < 1e-8, "{residual}");
        // With the ellipse nailed down the point lands on it exactly.
        let (c, m) = (made.points[0].1, made.points[1].1);
        let a_before = ellipse_of(&sk, e).a;
        sk.add_constraint(K::Fix(c));
        sk.add_constraint(K::Fix(m));
        sk.add_constraint(K::Radius(e, 2.0));
        let target = Vec2::new(-4.0, 7.0);
        let r = solve_with_drag(&mut sk, p, target);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        assert_eq!(r.dof, 1, "{r:?}");
        let el = ellipse_of(&sk, e);
        assert!((el.a - a_before).abs() < 1e-8 && (el.b - 2.0).abs() < 1e-8);
        let d = sk.point(p).unwrap() - el.center;
        let (x, y) = (d.dot(el.xdir), el.xdir.perp_dot(d));
        assert!(((x / el.a).powi(2) + (y / el.b).powi(2) - 1.0).abs() < 1e-8);
    }

    #[test]
    fn ellipse_axes_are_driven_by_constraints() {
        let mut sk = Sketch::new();
        let made = sk
            .add_ellipse(Vec2::ZERO, Vec2::new(4.0, 1.0), 2.0)
            .unwrap();
        let e = made.curves[0];
        let (c, m) = (made.points[0].1, made.points[1].1);
        sk.add_constraint(K::Fix(c));
        sk.add_constraint(K::Horizontal(e));
        sk.add_constraint(K::Distance(c, m, 6.0));
        sk.add_constraint(K::Diameter(e, 5.0));
        check_gradients(&sk);
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        assert_eq!((r.dof, r.redundant), (0, 0), "{r:?}");
        let el = ellipse_of(&sk, e);
        assert!((el.a - 6.0).abs() < 1e-8 && (el.b - 2.5).abs() < 1e-8);
        assert!(el.xdir.y.abs() < 1e-8);
        // A vertical major axis, a radius dimension and a concentric circle.
        let mut sk = Sketch::new();
        let made = sk
            .add_ellipse(Vec2::ZERO, Vec2::new(1.0, 4.0), 2.0)
            .unwrap();
        let e = made.curves[0];
        let circle = sk.add_circle(Vec2::new(3.0, 3.0), 1.0);
        sk.add_constraint(K::Vertical(e));
        sk.add_constraint(K::Radius(e, 3.0));
        sk.add_constraint(K::Concentric(e, circle));
        check_gradients(&sk);
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        let el = ellipse_of(&sk, e);
        assert!(el.xdir.x.abs() < 1e-8 && (el.b - 3.0).abs() < 1e-8);
        let (c1, c2) = (
            sk.point(sk.center_of(e).unwrap()).unwrap(),
            sk.point(sk.center_of(circle).unwrap()).unwrap(),
        );
        assert!(c1.distance(c2) < 1e-8);
    }
}

#[cfg(test)]
mod scale_tests {
    use super::*;
    use crate::constraint::ConstraintKind as K;
    use std::time::Instant;

    /// `n` closed polygons of `sides` lines sharing their corners (what an
    /// import makes), laid out in a grid.
    fn polygons(n: usize, sides: usize) -> Sketch {
        let mut sk = Sketch::new();
        for k in 0..n {
            let c = Vec2::new((k % 100) as f64 * 10.0, (k / 100) as f64 * 10.0);
            let pts: Vec<EntityId> = (0..sides)
                .map(|i| {
                    let a = i as f64 / sides as f64 * std::f64::consts::TAU;
                    sk.add_point(c + Vec2::from_angle(a) * 4.0)
                })
                .collect();
            for i in 0..sides {
                sk.add_line_between(pts[i], pts[(i + 1) % sides]);
            }
        }
        sk
    }

    #[test]
    fn thousands_of_free_curves_cost_nothing_and_constraints_solve_locally() {
        // 20 000 lines and 20 000 points: 40 000 variables.
        let mut sk = polygons(2000, 10);
        let lines: Vec<EntityId> = sk
            .entities
            .iter()
            .filter(|(_, e)| matches!(e, Entity::Line { .. }))
            .map(|(id, _)| *id)
            .collect();
        // A few constraints on one polygon, and a fixed point elsewhere.
        sk.add_constraint(K::Horizontal(lines[0]));
        sk.add_constraint(K::Length(lines[0], 3.0));
        sk.add_constraint(K::Equal(lines[0], lines[1]));
        let far = lines[15_000];
        sk.add_constraint(K::Fix(far));
        let vars = 2 * sk.points().count();
        let t = Instant::now();
        let res = solve(&mut sk);
        let solve_time = t.elapsed();
        assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
        // Three equations on the first polygon, four pins on the fixed line.
        assert_eq!(res.dof, vars - 3 - 4);
        assert!(!res.is_constrained(lines[0]));
        let t = Instant::now();
        assert_eq!(degrees_of_freedom(&sk), vars - 7);
        let dof_time = t.elapsed();
        let t = Instant::now();
        let mut dragged = sk.clone();
        let (p, _) = dragged.endpoints(lines[5000]).unwrap();
        let target = dragged.point(p).unwrap() + Vec2::new(0.5, 0.5);
        let r = solve_with_drag(&mut dragged, p, target);
        let drag_time = t.elapsed();
        assert_eq!(r.status, SolveStatus::Ok);
        assert!(dragged.point(p).unwrap().distance(target) < 1e-9);
        // Generous bounds for a debug build on a slow machine; a dense
        // system of this size would not finish at all.
        for (what, d) in [
            ("solve", solve_time),
            ("dof", dof_time),
            ("drag", drag_time),
        ] {
            assert!(d.as_secs_f64() < 5.0, "{what} took {d:?}");
        }
        eprintln!("solve {solve_time:?}, dof {dof_time:?}, drag {drag_time:?}");
    }

    #[test]
    fn a_long_contour_of_arcs_stays_fast() {
        // One closed contour of 3000 quarter arcs sharing their ends (an
        // imported outline): every arc's implicit equation joins one block
        // of 3000 equations over 18 000 variables.
        let mut sk = Sketch::new();
        let n = 3000;
        let ends: Vec<EntityId> = (0..n)
            .map(|i| sk.add_point(Vec2::new(i as f64 * 2.0, 0.0)))
            .collect();
        for i in 0..n {
            let (a, b) = (ends[i], ends[(i + 1) % n]);
            let (pa, pb) = (sk.point(a).unwrap(), sk.point(b).unwrap());
            let c = sk.add_point((pa + pb) * 0.5);
            sk.entities.insert(
                EntityId(1_000_000 + i as u32),
                Entity::Arc {
                    center: c,
                    start: a,
                    end: b,
                },
            );
        }
        let t = Instant::now();
        let res = solve(&mut sk);
        let d = t.elapsed();
        assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
        assert_eq!(res.redundant, 0);
        assert_eq!(res.dof, 2 * sk.points().count() - n);
        assert!(d.as_secs_f64() < 10.0, "solve took {d:?}");
        eprintln!("{n} arcs: solve {d:?}");
        // Dragging a joint keeps both arcs on it arcs (their centres move).
        let target = Vec2::new(10.0, 3.0);
        let t = Instant::now();
        let res = solve_with_drag(&mut sk, ends[5], target);
        let d = t.elapsed();
        assert_eq!(res.status, SolveStatus::Ok, "{res:?}");
        assert!(sk.point(ends[5]).unwrap().distance(target) < 1e-9);
        for id in [EntityId(1_000_004), EntityId(1_000_005)] {
            let Entity::Arc { center, start, end } = sk.entities[&id] else {
                unreachable!()
            };
            let c = sk.point(center).unwrap();
            let (r0, r1) = (
                sk.point(start).unwrap().distance(c),
                sk.point(end).unwrap().distance(c),
            );
            assert!((r0 - r1).abs() < 1e-8, "{r0} {r1}");
        }
        assert!(d.as_secs_f64() < 10.0, "drag took {d:?}");
    }
}

#[cfg(test)]
mod foundation_tests {
    use super::*;
    use crate::constraint::ConstraintKind as K;
    use cad_math::Vec2;

    fn ends(sk: &Sketch, l: EntityId) -> (EntityId, EntityId) {
        match sk.entities[&l] {
            Entity::Line { start, end } => (start, end),
            _ => unreachable!(),
        }
    }

    #[test]
    fn reference_points_are_pinned_and_drive_the_sketch() {
        let mut sk = Sketch::with_origin();
        let l = sk.add_line(Vec2::new(1.0, 1.0), Vec2::new(11.0, 1.0));
        let (s, e) = ends(&sk, l);
        sk.add_constraint(K::Coincident(s, Sketch::ORIGIN));
        sk.add_constraint(K::Length(l, 10.0));
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok);
        // The origin stayed and pulled the start onto itself; only the
        // direction of the line is free.
        assert!(sk.point(Sketch::ORIGIN).unwrap().length() < 1e-9);
        assert!(sk.point(s).unwrap().length() < 1e-9);
        assert_eq!(r.dof, 1);
        assert!(r.is_constrained(Sketch::ORIGIN));
        assert!(r.is_constrained(s));
        assert!(!r.is_constrained(e));
        assert!(!r.is_constrained(l));
        // Dragging the origin does nothing.
        let r = solve_with_drag(&mut sk, Sketch::ORIGIN, Vec2::new(5.0, 5.0));
        assert_eq!(r.status, SolveStatus::Ok);
        assert!(sk.point(Sketch::ORIGIN).unwrap().length() < 1e-9);
    }

    #[test]
    fn fix_pins_whole_entities() {
        let mut sk = Sketch::new();
        let l = sk.add_line(Vec2::ZERO, Vec2::new(5.0, 3.0));
        let c = sk.add_circle(Vec2::new(20.0, 0.0), 4.0);
        sk.add_constraint(K::Fix(l));
        sk.add_constraint(K::Fix(c));
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok);
        assert_eq!(r.dof, 0);
        assert!(r.under_constrained.is_empty());
        let e = ends(&sk, l).1;
        let r = solve_with_drag(&mut sk, e, Vec2::new(50.0, 50.0));
        assert!(sk.point(e).unwrap().distance(Vec2::new(5.0, 3.0)) < 1e-6);
        assert_eq!(r.status, SolveStatus::Ok);
    }

    #[test]
    fn under_constrained_entities_are_listed() {
        let mut sk = Sketch::new();
        let l = sk.add_line(Vec2::ZERO, Vec2::new(10.0, 0.0));
        let (s, e) = ends(&sk, l);
        sk.add_constraint(K::Fix(s));
        sk.add_constraint(K::Length(l, 10.0));
        let r = solve(&mut sk);
        assert_eq!(r.under_constrained, vec![e, l]);
        assert!(r.is_constrained(s));
        sk.add_constraint(K::Horizontal(l));
        let r = solve(&mut sk);
        assert!(r.under_constrained.is_empty(), "{:?}", r.under_constrained);
        assert_eq!(r.dof, 0);
    }

    #[test]
    fn anchored_solve_keeps_the_first_entity_still() {
        let mut sk = Sketch::new();
        let a = sk.add_line(Vec2::ZERO, Vec2::new(10.0, 0.0));
        let b = sk.add_line(Vec2::new(0.0, 5.0), Vec2::new(10.0, 8.0));
        let (a0, a1) = ends(&sk, a);
        let (b0, b1) = ends(&sk, b);
        sk.add_constraint(K::Parallel(a, b));
        let r = solve_anchored(&mut sk, &[a]);
        assert_eq!(r.status, SolveStatus::Ok);
        // The anchor moves about 1/ANCHOR_WEIGHT of what the free line moves.
        assert!(sk.point(a0).unwrap().length() < 1e-4);
        assert!(sk.point(a1).unwrap().distance(Vec2::new(10.0, 0.0)) < 1e-4);
        let (p0, p1) = (sk.point(b0).unwrap(), sk.point(b1).unwrap());
        // Parallel within the solver's residual tolerance.
        assert!(
            (p0.y - p1.y).abs() < 1e-4,
            "b became horizontal: {p0:?} {p1:?}"
        );
        // Without an anchor both lines share the rotation.
        let mut sk2 = Sketch::new();
        let a = sk2.add_line(Vec2::ZERO, Vec2::new(10.0, 0.0));
        let b = sk2.add_line(Vec2::new(0.0, 5.0), Vec2::new(10.0, 8.0));
        let (_, a1) = ends(&sk2, a);
        sk2.add_constraint(K::Parallel(a, b));
        solve(&mut sk2);
        assert!(sk2.point(a1).unwrap().y.abs() > 1e-3, "a moved too");
    }

    #[test]
    fn deleting_a_point_removes_its_curves_and_the_origin_stays() {
        let mut sk = Sketch::with_origin();
        let l = sk.add_line(Vec2::ZERO, Vec2::new(1.0, 1.0));
        let (s, _) = ends(&sk, l);
        sk.remove_entity(s);
        assert!(!sk.entities.contains_key(&l));
        assert_eq!(sk.entities.len(), 1, "only the origin is left");
        sk.remove_entity(Sketch::ORIGIN);
        assert!(sk.entities.contains_key(&Sketch::ORIGIN));
        assert!(sk.is_reference(Sketch::ORIGIN));
    }

    /// A rectangle with a fixed corner, width 10 and height 5: fully defined.
    fn defined_rectangle() -> (Sketch, [EntityId; 4], ConstraintId) {
        let mut sk = Sketch::new();
        let lines = sk.add_rectangle(Vec2::ZERO, Vec2::new(9.0, 4.0));
        let (p0, _) = ends(&sk, lines[0]);
        sk.add_constraint(K::Fix(p0));
        let width = sk.add_constraint(K::Length(lines[0], 10.0));
        sk.add_constraint(K::Length(lines[1], 5.0));
        (sk, lines, width)
    }

    #[test]
    fn driven_dimensions_are_skipped_and_measured() {
        let (mut sk, lines, width) = defined_rectangle();
        let r0 = solve(&mut sk);
        assert_eq!((r0.status, r0.dof, r0.redundant), (SolveStatus::Ok, 0, 0));
        // The top edge is already 10 long: as a driving dimension it would
        // be redundant; as a driven one it is no equation at all, whatever
        // value it holds.
        let top = sk.add_constraint(K::Length(lines[2], 99.0));
        assert!(sk.set_driven(top, true));
        assert!(sk.constraints[&top].is_driven_dimension());
        assert!((sk.constraints[&top].kind.value().unwrap() - 10.0).abs() < 1e-9);
        sk.constraints[&top].kind.set_value(99.0);
        let (c0, _) = ends(&sk, lines[0]);
        let (_, c2) = ends(&sk, lines[1]);
        let diagonal = sk
            .add_driven_dimension(K::Distance(c0, c2, 0.0))
            .expect("a distance is a dimension");
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        assert_eq!((r.dof, r.redundant), (r0.dof, r0.redundant), "{r:?}");
        assert!(r.violated.is_empty());
        let value = |sk: &Sketch, c: ConstraintId| sk.constraints[&c].kind.value().unwrap();
        assert!((value(&sk, top) - 10.0).abs() < 1e-9, "measured top edge");
        assert!((value(&sk, diagonal) - 125f64.sqrt()).abs() < 1e-9);
        // Changing a driving dimension changes the measurements, not the
        // other way round.
        sk.constraints[&width].kind.set_value(20.0);
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok);
        assert!((value(&sk, top) - 20.0).abs() < 1e-9);
        assert!((value(&sk, diagonal) - 425f64.sqrt()).abs() < 1e-9);
        // Made driving again it holds its (measured) value.
        assert!(sk.set_driven(diagonal, false));
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok);
        assert_eq!(r.redundant, 1, "the diagonal is now an implied equation");
        // Non-dimensions cannot be driven.
        let h = sk.add_constraint(K::Horizontal(lines[0]));
        assert!(!sk.set_driven(h, true));
        assert!(sk.add_driven_dimension(K::Horizontal(lines[0])).is_none());
    }

    #[test]
    fn a_driven_dimension_leaves_the_degrees_of_freedom_alone() {
        let mut sk = Sketch::new();
        let l = sk.add_line(Vec2::ZERO, Vec2::new(3.0, 1.0));
        sk.add_constraint(K::Horizontal(l));
        let free = degrees_of_freedom(&sk);
        let len = sk.add_driven_dimension(K::Length(l, 0.0)).unwrap();
        assert_eq!(degrees_of_freedom(&sk), free);
        let r = solve(&mut sk);
        assert_eq!((r.status, r.dof), (SolveStatus::Ok, free));
        assert!(!r.under_constrained.is_empty());
        // Dragging an end point changes the measurement and nothing holds it.
        let (_, b) = ends(&sk, l);
        let r = solve_with_drag(&mut sk, b, Vec2::new(7.0, 0.5));
        assert_eq!(r.status, SolveStatus::Ok);
        let (a, _) = ends(&sk, l);
        let expected = sk.point(a).unwrap().distance(sk.point(b).unwrap());
        assert!((sk.constraints[&len].kind.value().unwrap() - expected).abs() < 1e-9);
        assert!(expected > 6.0, "the line stretched: {expected}");
        // Anchored solves measure too.
        sk.constraints[&len].kind.set_value(0.0);
        solve_anchored(&mut sk, &[a]);
        assert!((sk.constraints[&len].kind.value().unwrap() - expected).abs() < 1e-6);
    }

    #[test]
    fn measurements_of_every_dimension_kind() {
        let mut sk = Sketch::new();
        let a = sk.add_line(Vec2::ZERO, Vec2::new(4.0, 0.0));
        let b = sk.add_line(Vec2::new(1.0, 1.0), Vec2::new(1.0 + 3f64.sqrt(), 2.0));
        let p = sk.add_point(Vec2::new(2.0, -3.0));
        let (a0, a1) = ends(&sk, a);
        let circle = sk.add_circle(Vec2::new(10.0, 0.0), 2.5);
        let arc = sk.add_arc(Vec2::ZERO, Vec2::new(0.0, 6.0), Vec2::new(-6.0, 0.0));
        let inner = sk.add_circle(Vec2::new(10.0, 0.0), 1.0);
        let m = |k: K| k.measure(&sk).unwrap();
        let close = |x: f64, y: f64| (x - y).abs() < 1e-12;
        assert!(close(m(K::Distance(a0, p, 0.0)), 13f64.sqrt()));
        assert!(close(m(K::PointLineDistance(p, a, 0.0)), 3.0));
        assert!(close(m(K::HorizontalDistance(a1, p, 0.0)), -2.0));
        assert!(close(m(K::VerticalDistance(a0, p, 0.0)), -3.0));
        assert!(close(m(K::Length(b, 0.0)), 2.0));
        assert!(close(m(K::Radius(circle, 0.0)), 2.5));
        assert!(close(m(K::Diameter(circle, 0.0)), 5.0));
        assert!(close(m(K::Radius(arc, 0.0)), 6.0));
        // b is 30 degrees from a; of 30 + k·180 the one nearest the stored
        // value is reported.
        let deg = |v: f64| v.to_radians();
        assert!(close(m(K::Angle(a, b, 0.0)), deg(30.0)));
        assert!(close(m(K::Angle(a, b, deg(200.0))), deg(210.0)));
        assert!(close(m(K::Angle(a, b, deg(-100.0))), deg(-150.0)));
        assert!(close(m(K::Angle(b, a, deg(90.0))), deg(150.0)));
        // A measured angle satisfies the angle equation.
        let theta = m(K::Angle(a, b, deg(135.0)));
        let mut check = sk.clone();
        let c = check.add_constraint(K::Angle(a, b, theta));
        let r = solve(&mut check);
        assert_eq!(r.status, SolveStatus::Ok);
        assert_eq!(r.iterations, 1, "already satisfied: {r:?}");
        assert!(check.constraints.contains_key(&c));
        assert!(K::Coincident(a0, p).measure(&sk).is_none());
        assert!(K::Length(p, 1.0).measure(&sk).is_none(), "not a line");
        // The radial distance of two circles is signed in pick order.
        assert!(close(m(K::ConcentricDistance(inner, circle, 0.0)), 1.5));
        assert!(close(m(K::ConcentricDistance(circle, inner, 0.0)), -1.5));
        assert!(K::ConcentricDistance(p, circle, 0.0).measure(&sk).is_none());
    }

    #[test]
    fn a_concentric_distance_drives_the_radial_gap() {
        let mut sk = Sketch::new();
        let outer = sk.add_circle(Vec2::new(5.0, 5.0), 8.0);
        let c = sk.center_of(outer).unwrap();
        let inner = sk.add_circle_on(c, 5.0);
        sk.add_constraint(K::Radius(inner, 5.0));
        let free = degrees_of_freedom(&sk);
        let gap = sk.add_constraint(K::ConcentricDistance(inner, outer, 2.0));
        assert!(sk.constraints[&gap].kind.is_dimension());
        assert_eq!(sk.constraints[&gap].kind.references(), vec![inner, outer]);
        assert_eq!(degrees_of_freedom(&sk), free - 1);
        super::tests::check_gradients(&sk);
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        assert!((sk.radius(inner).unwrap() - 5.0).abs() < 1e-9);
        assert!((sk.radius(outer).unwrap() - 7.0).abs() < 1e-9);
        // Arcs count with their radius too; a driven gap only measures.
        let arc = sk.add_arc(
            Vec2::new(5.0, 5.0),
            Vec2::new(15.0, 5.0),
            Vec2::new(5.0, 15.0),
        );
        let measured = sk.add_driven_dimension(K::ConcentricDistance(outer, arc, 0.0));
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok);
        let v = sk.constraints[&measured.unwrap()].kind.value().unwrap();
        assert!((v - 3.0).abs() < 1e-9, "{v}");
    }

    #[test]
    fn a_linear_diameter_holds_a_point_at_half_its_value_from_the_centerline() {
        let mut sk = Sketch::new();
        let axis = sk.add_line(Vec2::new(0.0, -10.0), Vec2::new(0.0, 10.0));
        assert!(sk.set_centerline(axis, true) && sk.is_centerline(axis));
        sk.add_constraint(K::Fix(axis));
        let p = sk.add_point(Vec2::new(3.0, 1.0));
        assert!((K::LinearDiameter(p, axis, 0.0).measure(&sk).unwrap() - 6.0).abs() < 1e-12);
        // The label sits on the axis, between the point and its mirror.
        let at = K::LinearDiameter(p, axis, 0.0).label_anchor(&sk).unwrap();
        assert!((at - Vec2::new(0.0, 1.0)).length() < 1e-12, "{at:?}");
        let free = degrees_of_freedom(&sk);
        let d = sk.add_constraint(K::LinearDiameter(p, axis, 20.0));
        assert!(sk.constraints[&d].kind.is_dimension());
        assert_eq!(degrees_of_freedom(&sk), free - 1);
        super::tests::check_gradients(&sk);
        let r = solve(&mut sk);
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        // The point stays on its side, 10 from the axis.
        let q = sk.point(p).unwrap();
        assert!((q.x - 10.0).abs() < 1e-9, "{q:?}");
        // Only lines are centerlines; construction and centerline exclude
        // each other.
        let c = sk.add_circle(Vec2::ZERO, 1.0);
        assert!(!sk.set_centerline(c, true) && !sk.is_centerline(c));
        sk.set_construction(axis, true);
        assert!(!sk.is_centerline(axis));
        sk.set_centerline(axis, true);
        assert!(!sk.is_construction(axis));
        assert_eq!(sk.centerlines(), vec![axis]);
    }

    #[test]
    fn label_anchors_of_the_dimension_kinds() {
        let mut sk = Sketch::new();
        let a = sk.add_line(Vec2::ZERO, Vec2::new(4.0, 0.0));
        let b = sk.add_line(Vec2::new(6.0, 2.0), Vec2::new(6.0, 8.0));
        let p = sk.add_point(Vec2::new(2.0, -3.0));
        let (a0, a1) = ends(&sk, a);
        let circle = sk.add_circle(Vec2::new(10.0, 1.0), 2.5);
        let c = sk.add_line(Vec2::new(0.0, 2.0), Vec2::new(4.0, 2.0));
        let anchor = |k: K| k.label_anchor(&sk).unwrap();
        let close = |u: Vec2, w: Vec2| (u - w).length() < 1e-12;
        assert!(close(anchor(K::Length(a, 0.0)), Vec2::new(2.0, 0.0)));
        assert!(close(anchor(K::Distance(a0, p, 0.0)), Vec2::new(1.0, -1.5)));
        assert!(close(
            anchor(K::HorizontalDistance(a1, p, 0.0)),
            Vec2::new(3.0, -1.5)
        ));
        // Halfway between the point and its foot on the line.
        assert!(close(
            anchor(K::PointLineDistance(p, a, 0.0)),
            Vec2::new(2.0, -1.5)
        ));
        assert!(close(
            anchor(K::Diameter(circle, 0.0)),
            Vec2::new(10.0, 1.0)
        ));
        // Lines that do not touch meet where they would cross.
        assert!(close(anchor(K::Angle(a, b, 1.0)), Vec2::new(6.0, 0.0)));
        // Parallel lines: the middle of the four end points.
        assert!(close(anchor(K::Angle(a, c, 0.0)), Vec2::new(2.0, 1.0)));
        assert!(K::Coincident(a0, p).label_anchor(&sk).is_none());
        assert!(K::Length(p, 1.0).label_anchor(&sk).is_none(), "not a line");
    }

    /// Regression: the per-entity analysis thresholded the eigenvalues of
    /// JᵀJ below their rounding error and lost free directions, so a sized
    /// rectangle that could still slide around was reported as fixed.
    #[test]
    fn everything_that_can_still_move_is_under_constrained() {
        let mut sk = Sketch::with_origin();
        let [bottom, right, top, left] =
            sk.add_rectangle(Vec2::new(10.0, 5.0), Vec2::new(50.0, 25.0));
        let hole = sk.add_circle(Vec2::new(30.0, 15.0), 4.0);
        let (p0, p1) = ends(&sk, bottom);
        let (_, p2) = ends(&sk, right);
        let c = sk.center_of(hole).unwrap();
        let o = Sketch::ORIGIN;
        let rect: Vec<EntityId> = [p0, p1, p2, ends(&sk, top).1, bottom, right, top, left].into();
        let steps = [
            (K::HorizontalDistance(p0, p1, 40.0), 6, true),
            (K::VerticalDistance(p1, p2, 20.0), 5, true),
            (K::Diameter(hole, 8.0), 4, true),
            (K::HorizontalDistance(o, p0, 10.0), 3, true),
            (K::HorizontalDistance(o, c, 30.0), 2, true),
            (K::VerticalDistance(o, p0, 5.0), 1, false),
        ];
        for (k, dof, rect_moves) in steps {
            sk.add_constraint(k.clone());
            let r = solve(&mut sk.clone());
            assert_eq!(r.dof, dof, "{k:?}");
            for e in &rect {
                assert_eq!(!r.is_constrained(*e), rect_moves, "{k:?}: {e:?} in {r:?}");
            }
            assert!(!r.is_constrained(c) && !r.is_constrained(hole), "{k:?}");
            // The same answer from the anchored solve.
            let a = solve_anchored(&mut sk.clone(), &[p0]);
            assert_eq!(a.under_constrained, r.under_constrained, "{k:?}");
        }
        sk.add_constraint(K::VerticalDistance(o, c, 15.0));
        let r = solve(&mut sk);
        assert_eq!(r.dof, 0);
        assert!(r.under_constrained.is_empty(), "{r:?}");
    }

    /// Regression: a reference curve pinned the coordinates of its
    /// reference end points a second time, and the repeats counted as
    /// redundant equations (four per projected line).
    #[test]
    fn reference_geometry_is_pinned_once() {
        let mut sk = Sketch::with_origin();
        let projected = sk.add_line(Vec2::new(-5.0, 0.0), Vec2::new(5.0, 8.0));
        let (a, b) = ends(&sk, projected);
        for e in [projected, a, b] {
            sk.set_reference(e, true);
        }
        let circle = sk.add_circle(Vec2::new(10.0, 10.0), 2.0);
        sk.set_reference(circle, true);
        sk.set_reference(sk.center_of(circle).unwrap(), true);
        let p = sk.add_point(Vec2::new(1.0, 3.0));
        let r = solve(&mut sk);
        assert_eq!(
            (r.status, r.dof, r.redundant),
            (SolveStatus::Ok, 2, 0),
            "{r:?}"
        );
        sk.add_constraint(K::PointOnCurve(p, projected));
        let r = solve(&mut sk);
        assert_eq!((r.dof, r.redundant), (1, 0), "{r:?}");
        assert!(sk.point(a).unwrap().distance(Vec2::new(-5.0, 0.0)) < 1e-12);
    }
}

#[cfg(test)]
mod tool_tests;

#[cfg(test)]
mod perf_tests;

#[cfg(test)]
mod drag_tests;

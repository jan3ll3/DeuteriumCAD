//! Diagnostics of a blend: whether a size fits an edge, the largest one
//! that does, and why a larger one does not. Decided by the geometry
//! alone (stations, surfaces, end curves), never by editing a body.

use super::chain::Chain;
use super::station::{Section, Trouble};
use super::topology::{ChainBlend, Fail};
use cad_brep::{Body, EdgeId, TopoName};

/// Why a blend of a size does not fit an edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// A contact curve leaves a face through another edge: the blend is
    /// wider than the face.
    LeavesFace,
    /// The faces are nearly tangent at the edge.
    NearlyTangent,
    /// The spine folds back: the size exceeds the edge's radius of
    /// curvature.
    SelfIntersecting,
    /// The edge is too short for the size.
    TooShort,
    /// The topology at an end of the edge is not handled.
    Topology,
    /// The offsets do not meet.
    NoSolution,
    /// The chamfer angle does not reach the other face.
    BadAngle,
}

impl Reason {
    /// The identifier used in command results.
    pub fn key(&self) -> &'static str {
        match self {
            Reason::LeavesFace => "leaves_face",
            Reason::NearlyTangent => "nearly_tangent",
            Reason::SelfIntersecting => "self_intersecting",
            Reason::TooShort => "too_short",
            Reason::Topology => "topology",
            Reason::NoSolution => "no_solution",
            Reason::BadAngle => "bad_angle",
        }
    }

    pub(crate) fn of(f: &Fail) -> Reason {
        match f {
            Fail::Station(_, Trouble::NearlyTangent) => Reason::NearlyTangent,
            Fail::Station(_, Trouble::NoSolution) => Reason::NoSolution,
            Fail::Station(_, Trouble::BadAngle) => Reason::BadAngle,
            Fail::LeavesFace(_) => Reason::LeavesFace,
            Fail::TooShort => Reason::TooShort,
            Fail::SelfIntersecting => Reason::SelfIntersecting,
            Fail::Topology(_) => Reason::Topology,
            Fail::Other(_) => Reason::NoSolution,
        }
    }
}

/// The report on one edge.
#[derive(Clone, Debug, PartialEq)]
pub struct EdgeReport {
    /// The edge.
    pub edge: TopoName,
    /// The size asked for (radius or first distance).
    pub size: f64,
    /// Whether that size fits.
    pub fits: bool,
    /// The largest size that fits (none when the topology is not handled
    /// at any size).
    pub max: Option<f64>,
    /// Why a larger size does not fit (or why this one does not).
    pub reason: Option<Reason>,
    /// The message for users.
    pub message: String,
}

/// Whether `section` fits edge `e` on its own.
pub(crate) fn feasible(body: &Body, e: EdgeId, section: Section) -> Result<(), Fail> {
    feasible_with(body, e, section, false)
}

/// [`feasible`] at the coarse station sampling: enough to tell whether
/// the blend fits, at a fraction of the cost.
pub(crate) fn feasible_quick(body: &Body, e: EdgeId, section: Section) -> Result<(), Fail> {
    feasible_with(body, e, section, true)
}

/// [`feasible`], at the coarse station sampling when `quick`. An edge
/// whose spine folds back within it is split at the folds and judged as
/// the chain of its pieces (the blend is trimmed at the creases when it
/// is built, FIL-14); a fold that reaches an end still does not fit.
fn feasible_with(body: &Body, e: EdgeId, section: Section, quick: bool) -> Result<(), Fail> {
    let chain = Chain {
        edges: vec![(e, true)],
        closed: super::chain::smooth_ring(body, e),
    };
    let sections = vec![vec![section]];
    let (work, chains, folds) = super::fold::split(body, &[chain], &sections, 0, quick)?;
    let pieces = super::fold::fold_pieces(&chains, &folds);
    let sections: Vec<Section> = chains[0]
        .edges
        .iter()
        .map(|_| sections[0][0].clone())
        .collect();
    ChainBlend::compute_with(&work, &chains[0], &sections, [None, None], quick, &pieces).map(|_| ())
}

/// The number of samples [`fold_bound`] takes along the edge.
const FOLD_SAMPLES: usize = 4096;

/// The radius above which the spine of a round of edge `e` folds back,
/// estimated from the edge alone. The ball centre is `E + σ·r·m` with
/// `m = (nL + nR) / (1 + nL·nR)` from the faces' normals along the edge
/// (`σ = −1` at a convex edge, `+1` at a concave one), so the spine
/// advances by `|E'| + σ·r·(m'·d)` per unit of parameter and folds where
/// that turns negative: the bound is the smallest `|E'| / (−σ·m'·d)` over
/// the edge, or none when the spine never folds. Exact for an edge whose
/// faces are flat across it (an extruded profile's top edge: the bound is
/// the smallest radius of curvature of the profile's spans that curve
/// towards the material), a first-order estimate otherwise; it costs
/// [`FOLD_SAMPLES`] surface evaluations and no solve.
pub(crate) fn fold_bound(body: &Body, e: EdgeId) -> Option<f64> {
    let edge = &body.edges[e];
    if edge.coedges.len() != 2 {
        return None;
    }
    let sd = super::station::sides(body, e).ok()?;
    let sigma = if sd.convex { -1.0 } else { 1.0 };
    let (c0, c1) = (edge.coedges[0], edge.coedges[1]);
    let iv = edge.interval;
    let samples: Vec<(cad_math::Point3, Option<cad_math::Vec3>)> = (0..=FOLD_SAMPLES)
        .map(|i| {
            let t = iv.lerp(i as f64 / FOLD_SAMPLES as f64);
            let n = |c: cad_brep::CoedgeId| {
                let uv = body.coedges[c].pcurve.eval(t);
                body.face_normal_at(body.coedge_face(c), uv)
            };
            let (nl, nr) = (n(c0), n(c1));
            let cos = nl.dot(nr);
            let m = (1.0 + cos > 1e-6).then(|| (nl + nr) / (1.0 + cos));
            (edge.curve.eval(t), m)
        })
        .collect();
    let mut bound: Option<f64> = None;
    for w in samples.windows(2) {
        let (Some(m0), Some(m1)) = (w[0].1, w[1].1) else {
            continue;
        };
        let de = w[1].0 - w[0].0;
        let len = de.length();
        if len <= 0.0 {
            continue;
        }
        let a = sigma * (m1 - m0).dot(de / len);
        if a < 0.0 {
            let r = len / (-a);
            bound = Some(bound.map_or(r, |b: f64| b.min(r)));
        }
    }
    bound
}

/// The steps of the coarse bisection a failure message affords.
const QUICK_STEPS: usize = 6;

/// The report on edge `e` for a blend that has already failed with
/// `fail`, at a bounded cost (for the error of a regeneration: a failing
/// blend must fail at once). The reason is `fail`'s; the largest size is
/// estimated, not searched for: from the edge's curvature when the spine
/// folds back (a round), else by [`QUICK_STEPS`] steps of bisection
/// between zero and `size` on the coarse stations. `check` gives the
/// exact limit ([`report`]).
pub(crate) fn quick_report(
    body: &Body,
    e: EdgeId,
    make: &dyn Fn(f64) -> Section,
    size: f64,
    what: &str,
    fail: &Fail,
) -> EdgeReport {
    let name = body.edges[e].name;
    let reason = Reason::of(fail);
    let ball = matches!(
        make(size),
        Section::Ball(_) | Section::VarBall { .. } | Section::Chord(_)
    );
    let bound = match fail {
        Fail::SelfIntersecting if ball => fold_bound(body, e).filter(|&b| b < size),
        _ => None,
    };
    let (max, how) = match bound {
        Some(b) => (Some(b), "from the edge's curvature"),
        None if matches!(fail, Fail::Topology(_)) => (None, ""),
        None => {
            let (mut lo, mut hi) = (0.0, size);
            for _ in 0..QUICK_STEPS {
                let mid = 0.5 * (lo + hi);
                if feasible_with(body, e, make(mid), true).is_ok() {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            (
                (lo > 0.0).then_some(lo),
                "a coarse search; check gives the exact limit",
            )
        }
    };
    let message = match max {
        Some(m) => format!(
            "edge {name}: {what} {size} does not fit ({}); the largest {what} that fits is about {m:.4} mm ({how})",
            fail.message()
        ),
        None => format!(
            "edge {name}: {what} {size} does not fit ({})",
            fail.message()
        ),
    };
    EdgeReport {
        edge: name,
        size,
        fits: false,
        max,
        reason: Some(reason),
        message,
    }
}

/// The largest size at which `make(size)` fits edge `e`, to 0.5 %, and
/// the failure just above it. `size` is the size asked for and `upper`
/// a bound (the body's size) above which no search is made.
pub(crate) fn max_size(
    body: &Body,
    e: EdgeId,
    make: &dyn Fn(f64) -> Section,
    size: f64,
    upper: f64,
) -> (Option<f64>, Option<Fail>) {
    let fits = |s: f64| feasible(body, e, make(s));
    let (mut lo, mut hi, mut fail) = match fits(size) {
        Ok(()) => {
            // Grow until it no longer fits.
            let mut lo = size;
            let mut hi = size;
            let mut fail = None;
            for _ in 0..40 {
                hi = (hi * 1.5).min(upper);
                match fits(hi) {
                    Ok(()) => {
                        lo = hi;
                        if hi >= upper {
                            return (Some(upper), None);
                        }
                    }
                    Err(f) => {
                        fail = Some(f);
                        break;
                    }
                }
            }
            (lo, hi, fail)
        }
        Err(f) => {
            if matches!(f, Fail::Topology(_)) {
                // No size changes the topology.
                return (None, Some(f));
            }
            (0.0, size, Some(f))
        }
    };
    // Bisect to 0.5 % of the size.
    for _ in 0..40 {
        if hi - lo <= 0.005 * hi {
            break;
        }
        let mid = 0.5 * (lo + hi);
        match fits(mid) {
            Ok(()) => lo = mid,
            Err(f) => {
                hi = mid;
                fail = Some(f);
            }
        }
    }
    if lo <= 0.0 {
        return (None, fail);
    }
    (Some(lo), fail)
}

/// The report on edge `e` for the size asked for.
pub(crate) fn report(
    body: &Body,
    e: EdgeId,
    make: &dyn Fn(f64) -> Section,
    size: f64,
    what: &str,
) -> EdgeReport {
    let name = body.edges[e].name;
    let upper = body.bbox().diagonal().max(size * 4.0);
    let fits = feasible(body, e, make(size));
    let (max, fail) = max_size(body, e, make, size, upper);
    let reason = fail.as_ref().map(Reason::of);
    let message = match (&fits, max) {
        (Ok(()), Some(m)) if m >= upper => {
            format!("edge {name}: {what} {size} fits; no limit found up to {upper:.3} mm")
        }
        (Ok(()), Some(m)) => format!(
            "edge {name}: {what} {size} fits; the largest {what} that fits is {m:.4} mm ({})",
            fail.as_ref().map(|f| f.message()).unwrap_or_default()
        ),
        (Ok(()), None) => format!("edge {name}: {what} {size} fits"),
        (Err(f), Some(m)) => format!(
            "edge {name}: {what} {size} does not fit ({}); the largest {what} that fits is {m:.4} mm",
            f.message()
        ),
        (Err(f), None) => format!("edge {name}: {what} {size} does not fit ({})", f.message()),
    };
    EdgeReport {
        edge: name,
        size,
        fits: fits.is_ok(),
        max,
        reason,
        message,
    }
}

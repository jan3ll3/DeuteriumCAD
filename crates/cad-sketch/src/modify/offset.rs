//! Offset of chains of lines and arcs, loops and circles.
//!
//! The offset of a chain is built segment by segment (lines shift, arcs
//! change radius) and joined at the corners of the original: where the
//! offset side is the inside of a turn the neighbouring offset curves are
//! trimmed to their intersection, where it is the outside they leave a gap
//! that is closed by an arc of the offset distance around the original
//! vertex (a rounded corner).
//!
//! The new geometry is tied to the original as an associative
//! offset ties it: one [`ConstraintKind::Offset`] dimension holds every
//! offset curve at the distance from its parent (lines parallel at that
//! distance, arcs and circles concentric with their radius changed by it,
//! rounded corners of that radius about the original vertex), so editing the
//! one value, or the original, moves the whole offset. `Parallel` and
//! `Concentric` give the directions and centres, `Coincident` joins the
//! junctions and `Tangent` holds smooth junctions and rounded corners.

use super::fillet::{Locus, locus_points};
use super::{Edit, ModifyError, ModifyReport, ModifyResult, Shape, point_of};
use crate::constraint::{ConstraintId, ConstraintKind, OffsetPair};
use crate::entity::{Entity, EntityId, Sketch};
use cad_geom::curve2::{Circle2, Line2};
use cad_math::predicates::{point_in_polygon, polygon_area};
use cad_math::{Point2, Tolerance, Vec2, wrap_tau};

/// Options of [`offset`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OffsetOptions {
    /// Offset distance. For loops and circles positive is outwards; for
    /// open chains positive is to the left of the chain direction (the
    /// direction of the first listed curve).
    pub distance: f64,
    /// Offset towards this point instead (the sign of `distance` is then
    /// ignored).
    pub toward: Option<Point2>,
    /// Extend the selection to the lines and arcs connected to it.
    pub chain: bool,
    /// Construction flag of the new curves; `None` copies it from the
    /// source curves.
    pub construction: Option<bool>,
}

impl OffsetOptions {
    /// Offset by a signed distance with chain selection.
    pub fn new(distance: f64) -> Self {
        OffsetOptions {
            distance,
            toward: None,
            chain: true,
            construction: None,
        }
    }
}

/// Result of [`offset`].
#[derive(Clone, Debug, PartialEq)]
pub struct OffsetResult {
    /// The new curves of each chain, in chain order (rounded-corner arcs
    /// included).
    pub chains: Vec<Vec<EntityId>>,
    /// The dimension that carries the offset distance: one
    /// [`ConstraintKind::Offset`] for everything the call offset.
    pub distance_constraints: Vec<ConstraintId>,
    /// Everything that changed.
    pub report: ModifyReport,
}

// ---------------------------------------------------------------------
// Oriented paths
// ---------------------------------------------------------------------

/// A line or circular arc traversed from its start to its end.
#[derive(Clone, Copy, Debug)]
enum Path {
    Line {
        a: Point2,
        b: Point2,
    },
    Arc {
        c: Point2,
        r: f64,
        /// Angle at the start of the path.
        a0: f64,
        /// Angle swept (positive).
        sweep: f64,
        /// Counter-clockwise traversal?
        ccw: bool,
    },
}

impl Path {
    fn from_shape(shape: &Shape, reversed: bool) -> Option<Path> {
        match *shape {
            Shape::Line { a, dir, len } => {
                let b = a + dir * len;
                Some(if reversed {
                    Path::Line { a: b, b: a }
                } else {
                    Path::Line { a, b }
                })
            }
            Shape::Arc { c, r, a0, sweep } => Some(if reversed {
                Path::Arc {
                    c,
                    r,
                    a0: a0 + sweep,
                    sweep,
                    ccw: false,
                }
            } else {
                Path::Arc {
                    c,
                    r,
                    a0,
                    sweep,
                    ccw: true,
                }
            }),
            Shape::Circle { .. } => None,
        }
    }

    fn angle_end(&self) -> f64 {
        match *self {
            Path::Arc { a0, sweep, ccw, .. } => {
                if ccw {
                    a0 + sweep
                } else {
                    a0 - sweep
                }
            }
            Path::Line { .. } => 0.0,
        }
    }

    fn start(&self) -> Point2 {
        match *self {
            Path::Line { a, .. } => a,
            Path::Arc { c, r, a0, .. } => c + Vec2::from_angle(a0) * r,
        }
    }

    fn end(&self) -> Point2 {
        match *self {
            Path::Line { b, .. } => b,
            Path::Arc { c, r, .. } => c + Vec2::from_angle(self.angle_end()) * r,
        }
    }

    fn start_tangent(&self) -> Vec2 {
        match *self {
            Path::Line { a, b } => (b - a).normalize_or_zero(),
            Path::Arc { a0, ccw, .. } => {
                let t = Vec2::from_angle(a0).perp();
                if ccw { t } else { -t }
            }
        }
    }

    fn end_tangent(&self) -> Vec2 {
        match *self {
            Path::Line { a, b } => (b - a).normalize_or_zero(),
            Path::Arc { ccw, .. } => {
                let t = Vec2::from_angle(self.angle_end()).perp();
                if ccw { t } else { -t }
            }
        }
    }

    /// The path shifted to its left by `delta` (negative: to the right).
    /// `None` when an arc shrinks to nothing.
    fn offset(&self, delta: f64, tol: &Tolerance) -> Option<Path> {
        match *self {
            Path::Line { a, b } => {
                let n = (b - a).normalize_or_zero().perp() * delta;
                Some(Path::Line { a: a + n, b: b + n })
            }
            Path::Arc {
                c,
                r,
                a0,
                sweep,
                ccw,
            } => {
                // The left of a counter-clockwise arc is towards the centre.
                let r2 = if ccw { r - delta } else { r + delta };
                (r2 > tol.linear).then_some(Path::Arc {
                    c,
                    r: r2,
                    a0,
                    sweep,
                    ccw,
                })
            }
        }
    }

    fn with_end(&self, p: Point2) -> Path {
        match *self {
            Path::Line { a, .. } => Path::Line { a, b: p },
            Path::Arc { c, r, a0, ccw, .. } => {
                let ang = (p - c).to_angle();
                let sweep = if ccw {
                    wrap_tau(ang - a0)
                } else {
                    wrap_tau(a0 - ang)
                };
                Path::Arc {
                    c,
                    r,
                    a0,
                    sweep,
                    ccw,
                }
            }
        }
    }

    fn with_start(&self, p: Point2) -> Path {
        match *self {
            Path::Line { b, .. } => Path::Line { a: p, b },
            Path::Arc { c, r, ccw, .. } => {
                let end = self.angle_end();
                let a0 = (p - c).to_angle();
                let sweep = if ccw {
                    wrap_tau(end - a0)
                } else {
                    wrap_tau(a0 - end)
                };
                Path::Arc {
                    c,
                    r,
                    a0,
                    sweep,
                    ccw,
                }
            }
        }
    }

    /// The unbounded carrier.
    fn locus(&self) -> Option<Locus> {
        match *self {
            Path::Line { a, b } => Line2::through(a, b).map(Locus::Line),
            Path::Arc { c, r, .. } => Some(Locus::Circle(Circle2::new(c, r))),
        }
    }

    fn is_arc(&self) -> bool {
        matches!(self, Path::Arc { .. })
    }

    fn radius(&self) -> f64 {
        match *self {
            Path::Arc { r, .. } => r,
            Path::Line { .. } => 0.0,
        }
    }

    /// Points along the path (start included, end excluded).
    fn sample(&self, n: usize) -> Vec<Point2> {
        match *self {
            Path::Line { a, .. } => vec![a],
            Path::Arc {
                c,
                r,
                a0,
                sweep,
                ccw,
            } => (0..n)
                .map(|k| {
                    let t = sweep * k as f64 / n as f64;
                    let ang = if ccw { a0 + t } else { a0 - t };
                    c + Vec2::from_angle(ang) * r
                })
                .collect(),
        }
    }

    /// Is the path still a proper (non-degenerate, same-direction) version
    /// of `naive`?
    fn is_valid_like(&self, naive: &Path, tol: &Tolerance) -> bool {
        match (*self, *naive) {
            (Path::Line { a, b }, Path::Line { a: na, b: nb }) => {
                (b - a).dot((nb - na).normalize_or_zero()) > tol.linear
            }
            (Path::Arc { r, sweep, .. }, Path::Arc { sweep: nsweep, .. }) => {
                sweep > tol.linear / r && sweep <= nsweep + tol.linear / r
            }
            _ => false,
        }
    }
}

// ---------------------------------------------------------------------
// Chains
// ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Cv {
    id: EntityId,
    p0: Point2,
    p1: Point2,
}

/// A curve of a chain and the direction it is traversed in.
#[derive(Clone, Copy, Debug)]
struct Seg {
    id: EntityId,
    /// Index into the curve list.
    ix: usize,
    reversed: bool,
}

struct Chain {
    segs: Vec<Seg>,
    closed: bool,
}

/// Curve ends at `p`: `(curve index, is the end point)`.
fn incident(cvs: &[Cv], p: Point2, tol: &Tolerance) -> Vec<(usize, bool)> {
    let mut v = Vec::new();
    for (k, c) in cvs.iter().enumerate() {
        if tol.pt2_eq(c.p0, p) {
            v.push((k, false));
        }
        if tol.pt2_eq(c.p1, p) {
            v.push((k, true));
        }
    }
    v
}

fn seg_out(cvs: &[Cv], s: &Seg) -> Point2 {
    if s.reversed {
        cvs[s.ix].p0
    } else {
        cvs[s.ix].p1
    }
}

fn seg_in(cvs: &[Cv], s: &Seg) -> Point2 {
    if s.reversed {
        cvs[s.ix].p1
    } else {
        cvs[s.ix].p0
    }
}

/// Walks the chain through `first` (traversed start to end) in both
/// directions across vertices where exactly two curve ends meet.
fn build_chain(cvs: &[Cv], first: usize, used: &mut [bool], tol: &Tolerance) -> Chain {
    let mut segs = vec![Seg {
        id: cvs[first].id,
        ix: first,
        reversed: false,
    }];
    used[first] = true;
    let mut closed = false;
    loop {
        let last = segs[segs.len() - 1];
        let inc = incident(cvs, seg_out(cvs, &last), tol);
        if inc.len() != 2 {
            break;
        }
        let Some(&(k, at_end)) = inc.iter().find(|(k, _)| *k != last.ix) else {
            break;
        };
        if k == first {
            closed = !at_end && segs.len() > 1;
            break;
        }
        if used[k] {
            break;
        }
        used[k] = true;
        segs.push(Seg {
            id: cvs[k].id,
            ix: k,
            reversed: at_end,
        });
    }
    // An open chain also grows backwards from its first curve.
    let mut grow_back = !closed;
    while grow_back {
        let head = segs[0];
        let inc = incident(cvs, seg_in(cvs, &head), tol);
        let next = if inc.len() == 2 {
            inc.iter().find(|(k, _)| *k != head.ix).copied()
        } else {
            None
        };
        match next {
            Some((k, at_end)) if !used[k] => {
                used[k] = true;
                // The previous curve must leave through the vertex.
                segs.insert(
                    0,
                    Seg {
                        id: cvs[k].id,
                        ix: k,
                        reversed: !at_end,
                    },
                );
            }
            _ => grow_back = false,
        }
    }
    Chain { segs, closed }
}

// ---------------------------------------------------------------------
// Planning
// ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum Junction {
    /// The offsets join without help (tangent continuous original).
    Smooth,
    /// The offset curves overlap and are trimmed to their intersection.
    Inner,
    /// The offset curves leave a gap closed by an arc about the vertex.
    Outer {
        center: Point2,
        ccw: bool,
        from: Point2,
        to: Point2,
    },
}

struct ChainPlan {
    segs: Vec<Seg>,
    closed: bool,
    delta: f64,
    off: Vec<Path>,
    /// Junction after each segment (the last one only for closed chains).
    junctions: Vec<Junction>,
    /// Original end point entity at each junction.
    vertices: Vec<EntityId>,
}

fn chain_points(paths: &[Path]) -> Vec<Point2> {
    paths.iter().flat_map(|p| p.sample(16)).collect()
}

/// Signed distance to the left of the chain for the requested offset.
fn left_delta(chain: &Chain, orig: &[Path], opts: &OffsetOptions) -> f64 {
    let mag = opts.distance.abs();
    if chain.closed {
        let poly = chain_points(orig);
        let ccw = polygon_area(&poly) >= 0.0;
        let outward = match opts.toward {
            Some(tw) => !point_in_polygon(tw, &poly),
            None => opts.distance >= 0.0,
        };
        // Outwards is to the right of a counter-clockwise loop.
        if outward == ccw { -mag } else { mag }
    } else if let Some(tw) = opts.toward {
        let mut best = (f64::INFINITY, 1.0);
        for p in orig {
            let (d, left) = match *p {
                Path::Line { a, b } => {
                    let dir = (b - a).normalize_or_zero();
                    let t = (tw - a).dot(dir).clamp(0.0, a.distance(b));
                    (tw.distance(a + dir * t), dir.perp_dot(tw - a) >= 0.0)
                }
                Path::Arc { c, r, ccw, .. } => {
                    let inside = tw.distance(c) < r;
                    ((tw.distance(c) - r).abs(), inside == ccw)
                }
            };
            if d < best.0 {
                best = (d, if left { 1.0 } else { -1.0 });
            }
        }
        best.1 * mag
    } else {
        opts.distance
    }
}

fn plan_chain(
    sk: &Sketch,
    chain: Chain,
    opts: &OffsetOptions,
    tol: &Tolerance,
) -> ModifyResult<ChainPlan> {
    let n = chain.segs.len();
    let mut orig = Vec::with_capacity(n);
    for s in &chain.segs {
        let shape = Shape::of(sk, s.id)?;
        orig.push(
            Path::from_shape(&shape, s.reversed).ok_or_else(|| {
                ModifyError::Unsupported("circles are offset on their own".into())
            })?,
        );
    }
    let delta = left_delta(&chain, &orig, opts);
    let mut naive = Vec::with_capacity(n);
    for (p, s) in orig.iter().zip(&chain.segs) {
        naive.push(p.offset(delta, tol).ok_or_else(|| {
            ModifyError::NoSolution(format!(
                "the offset distance exceeds the radius of arc {}",
                s.id.0
            ))
        })?);
    }
    let mut off = naive.clone();
    let count = if chain.closed { n } else { n - 1 };
    let mut junctions = Vec::with_capacity(count);
    let mut vertices = Vec::with_capacity(count);
    let smooth_limit = 1e3 * tol.angular;
    for i in 0..count {
        let j = (i + 1) % n;
        let t_in = orig[i].end_tangent();
        let t_out = orig[j].start_tangent();
        let cross = t_in.perp_dot(t_out);
        let dot = t_in.dot(t_out);
        let vertex = orig[i].end();
        let (s_pt, e_pt) = sk
            .endpoints(chain.segs[i].id)
            .ok_or(ModifyError::UnknownEntity(chain.segs[i].id))?;
        vertices.push(if chain.segs[i].reversed { s_pt } else { e_pt });
        if cross.abs() <= smooth_limit {
            if dot < 0.0 {
                return Err(ModifyError::NoSolution(format!(
                    "curves {} and {} fold back on each other; they cannot be offset",
                    chain.segs[i].id.0, chain.segs[j].id.0
                )));
            }
            junctions.push(Junction::Smooth);
            continue;
        }
        let inner = cross * delta > 0.0;
        if inner {
            let (Some(la), Some(lb)) = (off[i].locus(), off[j].locus()) else {
                return Err(ModifyError::NoSolution("degenerate offset curve".into()));
            };
            let mid = (off[i].end() + off[j].start()) * 0.5;
            let x = locus_points(&la, &lb, tol)
                .into_iter()
                .min_by(|p, q| {
                    p.distance_squared(mid)
                        .partial_cmp(&q.distance_squared(mid))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .ok_or_else(|| {
                    ModifyError::NoSolution(format!(
                        "the offsets of curves {} and {} do not meet",
                        chain.segs[i].id.0, chain.segs[j].id.0
                    ))
                })?;
            off[i] = off[i].with_end(x);
            off[j] = off[j].with_start(x);
            junctions.push(Junction::Inner);
        } else {
            junctions.push(Junction::Outer {
                center: vertex,
                ccw: cross > 0.0,
                from: off[i].end(),
                to: off[j].start(),
            });
        }
    }
    for ((p, nv), s) in off.iter().zip(&naive).zip(&chain.segs) {
        if !p.is_valid_like(nv, tol) {
            return Err(ModifyError::NoSolution(format!(
                "the offset of curve {} collapses at distance {}; use a smaller distance",
                s.id.0,
                opts.distance.abs()
            )));
        }
    }
    Ok(ChainPlan {
        segs: chain.segs,
        closed: chain.closed,
        delta,
        off,
        junctions,
        vertices,
    })
}

// ---------------------------------------------------------------------
// Building
// ---------------------------------------------------------------------

/// A new offset curve with its end points in traversal order.
struct Made {
    curve: EntityId,
    pt_in: EntityId,
    pt_out: EntityId,
}

fn make_path(ed: &mut Edit, path: &Path) -> Made {
    match *path {
        Path::Line { a, b } => {
            let pt_in = ed.add_point(a);
            let pt_out = ed.add_point(b);
            let curve = ed.add_curve(Entity::Line {
                start: pt_in,
                end: pt_out,
            });
            Made {
                curve,
                pt_in,
                pt_out,
            }
        }
        Path::Arc { c, .. } => {
            let center = ed.add_point(c);
            let pt_in = ed.add_point(path.start());
            let pt_out = ed.add_point(path.end());
            let (start, end) = match path {
                Path::Arc { ccw: true, .. } => (pt_in, pt_out),
                _ => (pt_out, pt_in),
            };
            let curve = ed.add_curve(Entity::Arc { center, start, end });
            Made {
                curve,
                pt_in,
                pt_out,
            }
        }
    }
}

/// `Tangent` between two curves of which at most two are arcs, larger
/// circle first as the solver expects.
fn tangent(ed: &mut Edit, a: (EntityId, f64), b: (EntityId, f64)) {
    if a.1 >= b.1 {
        ed.constrain(ConstraintKind::Tangent(a.0, b.0));
    } else {
        ed.constrain(ConstraintKind::Tangent(b.0, a.0));
    }
}

fn build_chain_geometry(
    ed: &mut Edit,
    plan: &ChainPlan,
    opts: &OffsetOptions,
    pairs: &mut Vec<OffsetPair>,
) -> Vec<EntityId> {
    let n = plan.segs.len();
    let mag = plan.delta.abs();
    let mut made: Vec<Made> = Vec::with_capacity(n);
    let mut corners: Vec<Option<(EntityId, EntityId, EntityId)>> = vec![None; n];
    let mut order: Vec<EntityId> = Vec::new();
    for i in 0..n {
        let m = make_path(ed, &plan.off[i]);
        order.push(m.curve);
        made.push(m);
        if let Some(Junction::Outer {
            center,
            ccw,
            from,
            to,
        }) = plan.junctions.get(i).copied()
        {
            let c = ed.add_point(center);
            let pf = ed.add_point(from);
            let pt = ed.add_point(to);
            let (start, end) = if ccw { (pf, pt) } else { (pt, pf) };
            let arc = ed.add_curve(Entity::Arc {
                center: c,
                start,
                end,
            });
            order.push(arc);
            // (arc, point at the incoming side, point at the outgoing side)
            corners[i] = Some((arc, pf, pt));
        }
    }
    // Construction flags.
    for (m, s) in made.iter().zip(&plan.segs) {
        let flag = opts
            .construction
            .unwrap_or_else(|| ed.sk.is_construction(s.id));
        ed.sk.set_construction(m.curve, flag);
    }
    for (i, c) in corners.iter().enumerate() {
        if let Some((arc, _, _)) = c {
            let flag = opts
                .construction
                .unwrap_or_else(|| ed.sk.is_construction(plan.segs[i].id));
            ed.sk.set_construction(*arc, flag);
        }
    }
    // Which segments sit next to a smooth junction?
    let smooth_at = |i: usize| -> bool {
        let after = matches!(plan.junctions.get(i), Some(Junction::Smooth));
        let before = if i > 0 {
            matches!(plan.junctions.get(i - 1), Some(Junction::Smooth))
        } else if plan.closed {
            matches!(plan.junctions.get(n - 1), Some(Junction::Smooth))
        } else {
            false
        };
        after || before
    };
    for i in 0..n {
        let src = plan.segs[i].id;
        let m = &made[i];
        if plan.off[i].is_arc() {
            ed.constrain(ConstraintKind::Concentric(src, m.curve));
            // Next to a smooth junction the tangency gives the radius.
            if !smooth_at(i) {
                let parent = ed.sk.radius(src).unwrap_or(0.0);
                let side = if plan.off[i].radius() >= parent {
                    1.0
                } else {
                    -1.0
                };
                pairs.push(OffsetPair {
                    parent: src,
                    child: m.curve,
                    side,
                });
            }
        } else {
            ed.constrain(ConstraintKind::Parallel(src, m.curve));
            let side = match ed.sk.endpoints(src) {
                Some((a, b)) => {
                    let (a, b) = (point_of(ed.sk, a), point_of(ed.sk, b));
                    let q = point_of(ed.sk, m.pt_in);
                    match (a, b, q) {
                        (Ok(a), Ok(b), Ok(q)) if (b - a).perp_dot(q - a) < 0.0 => -1.0,
                        _ => 1.0,
                    }
                }
                None => 1.0,
            };
            pairs.push(OffsetPair {
                parent: src,
                child: m.curve,
                side,
            });
        }
    }
    for (i, junction) in plan.junctions.iter().enumerate() {
        let j = (i + 1) % n;
        let (a, b) = (&made[i], &made[j]);
        match junction {
            Junction::Smooth | Junction::Inner => {
                ed.constrain(ConstraintKind::Coincident(a.pt_out, b.pt_in));
                if matches!(junction, Junction::Smooth)
                    && (plan.off[i].is_arc() || plan.off[j].is_arc())
                {
                    tangent(
                        ed,
                        (a.curve, plan.off[i].radius()),
                        (b.curve, plan.off[j].radius()),
                    );
                }
            }
            Junction::Outer { .. } => {
                let Some((arc, pf, pt)) = corners[i] else {
                    continue;
                };
                // The corner arc is centred on the original vertex.
                let center = match ed.sk.entities.get(&arc) {
                    Some(Entity::Arc { center, .. }) => Some(*center),
                    _ => None,
                };
                if let Some(center) = center {
                    ed.constrain(ConstraintKind::Coincident(center, plan.vertices[i]));
                }
                ed.constrain(ConstraintKind::Coincident(a.pt_out, pf));
                ed.constrain(ConstraintKind::Coincident(pt, b.pt_in));
                tangent(ed, (a.curve, plan.off[i].radius()), (arc, mag));
                tangent(ed, (arc, mag), (b.curve, plan.off[j].radius()));
                pairs.push(OffsetPair {
                    parent: plan.vertices[i],
                    child: arc,
                    side: 1.0,
                });
            }
        }
    }
    order
}

fn circle_plan(
    sk: &Sketch,
    id: EntityId,
    opts: &OffsetOptions,
    tol: &Tolerance,
) -> ModifyResult<(Point2, f64)> {
    let Shape::Circle { c, r } = Shape::of(sk, id)? else {
        return Err(ModifyError::Invalid("not a circle".into()));
    };
    let mag = opts.distance.abs();
    let outward = match opts.toward {
        Some(tw) => tw.distance(c) > r,
        None => opts.distance >= 0.0,
    };
    let r2 = if outward { r + mag } else { r - mag };
    if r2 <= tol.linear {
        return Err(ModifyError::NoSolution(format!(
            "the offset distance exceeds the radius of circle {}",
            id.0
        )));
    }
    Ok((c, r2))
}

/// Offsets chains of connected lines and arcs, closed loops and circles.
///
/// `entities` are the curves to offset; with `opts.chain` the lines and arcs
/// connected to them are offset too (a chain stops where three or more curve
/// ends meet). Several unconnected chains are offset by the same distance.
/// The sign convention is described at [`OffsetOptions`]; offsets that
/// collapse (a distance larger than a segment or arc radius can take) are
/// rejected.
pub fn offset(
    sk: &mut Sketch,
    entities: &[EntityId],
    opts: &OffsetOptions,
    tol: &Tolerance,
) -> ModifyResult<OffsetResult> {
    if !opts.distance.is_finite() || opts.distance.abs() <= tol.linear {
        return Err(ModifyError::Invalid(
            "the offset distance must be non-zero".into(),
        ));
    }
    let mut selected: Vec<EntityId> = Vec::new();
    for id in entities {
        if !selected.contains(id) {
            selected.push(*id);
        }
    }
    if selected.is_empty() {
        return Err(ModifyError::Invalid("nothing to offset".into()));
    }
    // Validate the selection and gather chain candidates.
    let mut circles: Vec<EntityId> = Vec::new();
    for id in &selected {
        match Shape::of(sk, *id)? {
            Shape::Circle { .. } => circles.push(*id),
            Shape::Line { .. } | Shape::Arc { .. } => {}
        }
    }
    let mut cvs: Vec<Cv> = Vec::new();
    for id in sk.curves() {
        let wanted = selected.contains(&id) || (opts.chain && !sk.is_construction(id));
        if !wanted {
            continue;
        }
        if let Some((s, e)) = sk.endpoints(id) {
            cvs.push(Cv {
                id,
                p0: point_of(sk, s)?,
                p1: point_of(sk, e)?,
            });
        }
    }
    let mut used = vec![false; cvs.len()];
    let mut plans: Vec<ChainPlan> = Vec::new();
    for id in &selected {
        let Some(ix) = cvs.iter().position(|c| c.id == *id) else {
            continue;
        };
        if used[ix] {
            continue;
        }
        let chain = build_chain(&cvs, ix, &mut used, tol);
        plans.push(plan_chain(sk, chain, opts, tol)?);
    }
    let mut circle_plans = Vec::new();
    for id in &circles {
        circle_plans.push((*id, circle_plan(sk, *id, opts, tol)?));
    }

    let mut ed = Edit::new(sk, *tol);
    let mut chains: Vec<Vec<EntityId>> = Vec::new();
    let mut pairs: Vec<OffsetPair> = Vec::new();
    for plan in &plans {
        chains.push(build_chain_geometry(&mut ed, plan, opts, &mut pairs));
    }
    for (id, (c, r2)) in circle_plans {
        let center = ed.add_point(c);
        let curve = ed.add_curve(Entity::Circle { center, radius: r2 });
        let flag = opts
            .construction
            .unwrap_or_else(|| ed.sk.is_construction(id));
        ed.sk.set_construction(curve, flag);
        ed.constrain(ConstraintKind::Concentric(id, curve));
        let side = if r2 >= ed.sk.radius(id).unwrap_or(0.0) {
            1.0
        } else {
            -1.0
        };
        pairs.push(OffsetPair {
            parent: id,
            child: curve,
            side,
        });
        chains.push(vec![curve]);
    }
    let mut distance_constraints: Vec<ConstraintId> = Vec::new();
    if !pairs.is_empty() {
        let d = opts.distance.abs();
        distance_constraints.push(ed.constrain(ConstraintKind::Offset(pairs, d)));
    }
    let report = ed.finish();
    Ok(OffsetResult {
        chains,
        distance_constraints,
        report,
    })
}

/// The constraints besides the [`ConstraintKind::Offset`] constraint `cid`
/// that tie its offset curves to their originals, as [`offset`] made them:
/// the `Parallel` of an offset line and its original, the `Concentric` of
/// an offset arc or circle and its original, the `Coincident` of a rounded
/// corner's centre and the original vertex. Breaking the link (deleting
/// the offset constraint) deletes them too, so the offset curves no longer
/// follow the originals; the joints of the offset chain itself stay.
///
/// The offset side is every curve joined end to end (shared or coincident
/// end points) to a child of the offset constraint, the original side
/// every curve joined so to a parent; a constraint is a link when it is
/// one of those kinds between an entity of one side only (a curve or one
/// of its points) and an entity of the other side only. Empty when `cid`
/// is not an offset constraint.
pub fn offset_links(sk: &Sketch, cid: ConstraintId) -> Vec<ConstraintId> {
    let Some(ConstraintKind::Offset(pairs, _)) = sk.constraints.get(&cid).map(|c| &c.kind) else {
        return Vec::new();
    };
    let side = offset_sides(sk, pairs);
    let only = |e: &EntityId, child: bool| {
        side.get(e)
            .is_some_and(|&(c, p)| if child { c && !p } else { p && !c })
    };
    sk.constraints
        .iter()
        .filter(|(id, c)| {
            **id != cid
                && matches!(
                    c.kind,
                    ConstraintKind::Parallel(..)
                        | ConstraintKind::Concentric(..)
                        | ConstraintKind::Coincident(..)
                )
                && match c.kind.references().as_slice() {
                    [a, b] => {
                        (only(a, true) && only(b, false)) || (only(a, false) && only(b, true))
                    }
                    _ => false,
                }
        })
        .map(|(id, _)| *id)
        .collect()
}

/// The points that follow a rigid motion of the selection because they
/// belong to an offset of it: the points of the offset side of every
/// active offset constraint whose original side (its curves' points and
/// its vertices) lies wholly `inside` the motion, repeated for offsets of
/// offsets. Move/Copy places them with the motion (the offset of a moved
/// curve is the moved offset), so the solver does not have to drag a whole
/// offset chain across from where it was.
pub(crate) fn offset_followers(
    sk: &Sketch,
    inside: &std::collections::HashSet<EntityId>,
) -> Vec<EntityId> {
    let mut rigid = inside.clone();
    let mut out = Vec::new();
    loop {
        let mut grew = false;
        for c in sk.constraints.values().filter(|c| !c.suppressed) {
            let ConstraintKind::Offset(pairs, _) = &c.kind else {
                continue;
            };
            let side = offset_sides(sk, pairs);
            let is_point = |e: &EntityId| matches!(sk.entities.get(e), Some(Entity::Point { .. }));
            let original_moves = side
                .iter()
                .filter(|(e, (child, parent))| *parent && !*child && is_point(e))
                .all(|(e, _)| rigid.contains(e));
            if !original_moves {
                continue;
            }
            let mut points: Vec<EntityId> = side
                .iter()
                .filter(|(e, (child, parent))| *child && !*parent && is_point(e))
                .map(|(e, _)| *e)
                .filter(|e| !rigid.contains(e))
                .collect();
            points.sort();
            for p in points {
                rigid.insert(p);
                out.push(p);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    out
}

/// Which side of the offset `pairs` each entity is on: `(offset side,
/// original side)`, for every curve joined end to end (shared or coincident
/// end points) to a child, or to a parent, and for the points of those
/// curves; a vertex parent is on the original side.
fn offset_sides(
    sk: &Sketch,
    pairs: &[crate::constraint::OffsetPair],
) -> std::collections::HashMap<EntityId, (bool, bool)> {
    // Curves joined end to end, by a union-find over curve ids.
    let curves: Vec<EntityId> = sk
        .entities
        .iter()
        .filter(|(_, e)| !matches!(e, Entity::Point { .. }))
        .map(|(id, _)| *id)
        .collect();
    let index: std::collections::HashMap<EntityId, usize> =
        curves.iter().enumerate().map(|(i, c)| (*c, i)).collect();
    let mut parent: Vec<usize> = (0..curves.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let ends = |e: &Entity| -> Vec<EntityId> {
        match e {
            Entity::Line { start, end } | Entity::Arc { start, end, .. } => vec![*start, *end],
            Entity::Conic { start, end, .. } => vec![*start, *end],
            _ => Vec::new(),
        }
    };
    // End point → the curves ending there; coincident end points join.
    let mut at: std::collections::HashMap<EntityId, Vec<usize>> = Default::default();
    for (i, c) in curves.iter().enumerate() {
        for p in ends(&sk.entities[c]) {
            at.entry(p).or_default().push(i);
        }
    }
    let mut joins: Vec<(EntityId, EntityId)> = Vec::new();
    for c in sk.constraints.values() {
        if let ConstraintKind::Coincident(a, b) = c.kind
            && at.contains_key(&a)
            && at.contains_key(&b)
        {
            joins.push((a, b));
        }
    }
    for list in at.values() {
        for w in list.windows(2) {
            let (a, b) = (root(&mut parent, w[0]), root(&mut parent, w[1]));
            parent[a] = b;
        }
    }
    for (a, b) in joins {
        let (x, y) = (root(&mut parent, at[&a][0]), root(&mut parent, at[&b][0]));
        parent[x] = y;
    }
    let group_of = |parent: &mut [usize], e: EntityId| -> Vec<usize> {
        match index.get(&e) {
            Some(&i) => vec![root(parent, i)],
            // A point: the groups of the curves ending there.
            None => at
                .get(&e)
                .map(|l| l.iter().map(|&i| root(parent, i)).collect())
                .unwrap_or_default(),
        }
    };
    let mut child_groups = Vec::new();
    let mut parent_groups = Vec::new();
    for p in pairs {
        child_groups.extend(group_of(&mut parent, p.child));
        parent_groups.extend(group_of(&mut parent, p.parent));
    }
    // Which side an entity (a curve or a point of one) is on.
    let mut side: std::collections::HashMap<EntityId, (bool, bool)> = Default::default();
    for (i, c) in curves.iter().enumerate() {
        let g = root(&mut parent, i);
        let s = (child_groups.contains(&g), parent_groups.contains(&g));
        if s == (false, false) {
            continue;
        }
        for e in std::iter::once(*c).chain(sk.entities[c].points()) {
            let x = side.entry(e).or_default();
            x.0 |= s.0;
            x.1 |= s.1;
        }
    }
    // Vertex parents (rounded corners) are on the original side.
    for p in pairs {
        if matches!(sk.entities.get(&p.parent), Some(Entity::Point { .. })) {
            side.entry(p.parent).or_default().1 = true;
        }
    }
    side
}

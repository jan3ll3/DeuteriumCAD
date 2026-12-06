//! Move/Copy of sketch entities (translate, rotate, point to point; in place
//! or as copies) and the constraint-aware settling it shares with
//! [`super::scale`].
//!
//! **Moving** transforms the points of the selected entities, and the points
//! tied to them by `Coincident` constraints, so curves connected to the
//! selection stretch (points shared with other curves move too).
//! The sketch is then settled by the solver in two stages:
//!
//! 1. The moved points are held where the transform puts them (the motion is
//!    stepped, so geometry connected to the selection follows continuously)
//!    and the rest of the sketch adapts as far as it is free to.
//! 2. When the constraints do not allow that (a fixed point, a dimension to
//!    geometry that does not move), the moved sketch is settled freely: the
//!    constraints pull the selection back as far as they need to.
//!
//! Fixed points never move. The result reports whether the transform was
//! achieved completely, partially or not at all (then nothing changes),
//! what was achieved and which constraints held the selection back.
//!
//! Orientation-bound constraints among the moved geometry (horizontal and
//! vertical lines, horizontal/vertical point alignments and distances) only
//! survive rotations by half turns. Under other rotations the horizontal and
//! vertical lines are related to each other by `Parallel`/`Perpendicular`
//! constraints instead, so shapes keep their form, and the alignments and
//! horizontal/vertical distances are removed (when it copies
//! with a rotation). Under a half turn the distances keep their values with
//! their points swapped.
//!
//! **Copying** creates new entities with their own points, placed exactly,
//! that carry the constraints and dimensions among the selection which
//! survive the transform (fix constraints are not copied). A copied point
//! that lands on its source (a point on the centre of a rotation) is tied to
//! it by a `Coincident` constraint. Copies are not tied to anything else.

use super::copy::{Maps, Selection, copied_ids, copy_set, mapping_of, select};
use super::{Edit, ModifyError, ModifyReport, ModifyResult, map_refs, point_of, sketch_extent};
use crate::constraint::{Constraint, ConstraintId, ConstraintKind};
use crate::entity::{Entity, EntityId, Sketch};
use crate::solver::{SolveStatus, solve};
use cad_math::{Point2, Tolerance, Vec2, wrap_pi};
use indexmap::IndexSet;
use std::collections::HashSet;
use std::f64::consts::{FRAC_PI_4, PI, TAU};

/// A rigid motion of sketch geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    /// Translation by a vector (Move/Copy *Translate* and *Point to Point*).
    Translate(Vec2),
    /// Counter-clockwise rotation about a centre.
    Rotate {
        /// Centre of rotation.
        center: Point2,
        /// Angle in radians; negative turns clockwise.
        angle: f64,
    },
}

impl Motion {
    /// Image of a point.
    pub fn apply(&self, p: Point2) -> Point2 {
        Xf::Motion(*self).apply(p)
    }

    /// Angle the motion turns by (0 for translations).
    pub fn rotation(&self) -> f64 {
        match *self {
            Motion::Translate(_) => 0.0,
            Motion::Rotate { angle, .. } => angle,
        }
    }

    /// *Free Move* in the sketch plane as one motion: a turn by
    /// `angle` (radians, counter-clockwise) about `pivot`, then a
    /// translation by `delta` (the X and Y distances and the angle of the
    /// Move/Copy manipulator, which turns about its pivot and moves with
    /// it).
    ///
    /// A rigid motion of the plane that turns is a turn about the one point
    /// it leaves in place, so the result is a [`Motion::Rotate`] about that
    /// point, `c = pivot + delta / 2 + cot(angle / 2) / 2 · perp(delta)`;
    /// within `tol.angular` of a whole number of turns it is the
    /// translation by `delta`.
    pub fn free_move(pivot: Point2, angle: f64, delta: Vec2, tol: &Tolerance) -> Motion {
        let turn = wrap_pi(angle);
        if turn.abs() <= tol.angular {
            return Motion::Translate(delta);
        }
        let (sin, cos) = (0.5 * turn).sin_cos();
        let center = pivot + delta * 0.5 + delta.perp() * (0.5 * cos / sin);
        Motion::Rotate { center, angle }
    }
}

/// How completely a move or scale was carried out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransformStatus {
    /// Everything went where the transform put it.
    Complete,
    /// Constraints held part of the selection back; the sketch changed by
    /// less than was asked.
    Partial,
    /// The constraints allow no motion at all; the sketch is unchanged.
    Blocked,
}

impl TransformStatus {
    /// Lower-case name for reports.
    pub fn name(&self) -> &'static str {
        match self {
            TransformStatus::Complete => "complete",
            TransformStatus::Partial => "partial",
            TransformStatus::Blocked => "blocked",
        }
    }
}

/// Options of [`move_copy`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoveOptions {
    /// The motion.
    pub motion: Motion,
    /// Create transformed copies instead of moving the entities.
    pub copy: bool,
}

/// Result of [`move_copy`].
#[derive(Clone, Debug, PartialEq)]
pub struct MoveResult {
    /// How completely the motion was carried out (copies are always
    /// complete).
    pub status: TransformStatus,
    /// What was achieved: the motion itself when complete, otherwise the mean
    /// translation of the moved points, or their least-squares rotation about
    /// the centre.
    pub achieved: Motion,
    /// Largest distance between a point and where the motion would have put
    /// it.
    pub max_deviation: f64,
    /// Point entities whose position changed (the selection and whatever
    /// followed it).
    pub moved: Vec<EntityId>,
    /// Fixed points of the selection that stayed in place.
    pub held: Vec<EntityId>,
    /// Constraints that held the selection back.
    pub holding_constraints: Vec<ConstraintId>,
    /// The new entities of a copy, in the order of the selection.
    pub copies: Vec<EntityId>,
    /// `(source, copy)` for every copied entity.
    pub mapping: Vec<(EntityId, EntityId)>,
    /// `(source, copy)` for every copied constraint (dimensions included).
    pub constraint_mapping: Vec<(ConstraintId, ConstraintId)>,
    /// Everything that changed.
    pub report: ModifyReport,
}

// ---------------------------------------------------------------------
// Transforms and settling (shared with scale)
// ---------------------------------------------------------------------

/// Most steps a transform is settled in.
const MAX_STEPS: usize = 8;

/// A similarity transform, with its partial images for stepping.
#[derive(Clone, Copy, Debug)]
pub(super) enum Xf {
    /// A rigid motion.
    Motion(Motion),
    /// A uniform scale about a centre.
    Scale { center: Point2, factor: f64 },
}

impl Xf {
    /// Image of `p` after the fraction `s` (0 to 1) of the transform.
    /// Rotations take the shorter way round.
    pub(super) fn at(&self, p: Point2, s: f64) -> Point2 {
        match *self {
            Xf::Motion(Motion::Translate(d)) => p + d * s,
            Xf::Motion(Motion::Rotate { center, angle }) => {
                center + (p - center).rotate(Vec2::from_angle(wrap_pi(angle) * s))
            }
            Xf::Scale { center, factor } => center + (p - center) * (1.0 + (factor - 1.0) * s),
        }
    }

    /// Image of `p`.
    pub(super) fn apply(&self, p: Point2) -> Point2 {
        self.at(p, 1.0)
    }

    /// A circle radius after the fraction `s` of the transform.
    fn radius_at(&self, r: f64, s: f64) -> f64 {
        match *self {
            Xf::Scale { factor, .. } => r * (1.0 + (factor - 1.0) * s),
            Xf::Motion(_) => r,
        }
    }

    /// Steps to settle in: at most an eighth of a turn and half the sketch
    /// size per step.
    fn steps(&self, max_disp: f64, extent: f64) -> usize {
        let by_angle = match *self {
            Xf::Motion(Motion::Rotate { angle, .. }) => {
                (wrap_pi(angle).abs() / FRAC_PI_4).ceil() as usize
            }
            _ => 1,
        };
        let by_length = if extent > 0.0 {
            (max_disp / (0.5 * extent)).ceil() as usize
        } else {
            1
        };
        by_angle.max(by_length).clamp(1, MAX_STEPS)
    }
}

/// The points a transform of the selection carries: the points of the
/// selected curves, the selected loose points and, transitively, the points
/// tied to them by active `Coincident` constraints (so curves connected to
/// the selection stretch).
pub(super) fn carried_points(sk: &Sketch, sel: &Selection) -> IndexSet<EntityId> {
    let mut set: IndexSet<EntityId> = IndexSet::new();
    for c in &sel.curves {
        if let Some(e) = sk.entities.get(c) {
            set.extend(e.points());
        }
    }
    set.extend(sel.loose_points.iter().copied());
    let is_point = |id: &EntityId| matches!(sk.entities.get(id), Some(Entity::Point { .. }));
    loop {
        let mut grew = false;
        for c in sk.constraints.values() {
            if c.suppressed {
                continue;
            }
            if let ConstraintKind::Coincident(p, q) = c.kind {
                for (from, to) in [(p, q), (q, p)] {
                    if set.contains(&from) && !set.contains(&to) && is_point(&to) {
                        set.insert(to);
                        grew = true;
                    }
                }
            }
        }
        if !grew {
            break;
        }
    }
    set
}

/// Points held where they are: those of an active `Fix` constraint, the
/// points of a fixed curve (a fix pins every variable of its entity, so a
/// line fixed as a whole holds both ends) and reference (projected)
/// geometry, which the solver pins.
pub(super) fn fixed_points(sk: &Sketch) -> HashSet<EntityId> {
    let mut held = HashSet::new();
    for c in sk.constraints.values().filter(|c| !c.suppressed) {
        if let ConstraintKind::Fix(e) = c.kind {
            held.insert(e);
            if let Some(curve) = sk.entities.get(&e) {
                held.extend(curve.points());
            }
        }
    }
    held.extend(sk.points().map(|(p, _)| p).filter(|p| sk.is_reference(*p)));
    held
}

/// Does every entity the constraint refers to move with the transform? A
/// point must be `inside`; a curve must have all its points inside, and a
/// circle must also pass `circle_ok` (a scale only resizes the selected
/// circles).
pub(super) fn refs_inside(
    sk: &Sketch,
    kind: &ConstraintKind,
    inside: &dyn Fn(EntityId) -> bool,
    circle_ok: &dyn Fn(EntityId) -> bool,
) -> bool {
    kind.references()
        .into_iter()
        .all(|r| match sk.entities.get(&r) {
            None => false,
            Some(Entity::Point { .. }) => inside(r),
            Some(e @ Entity::Circle { .. }) => circle_ok(r) && e.points().into_iter().all(inside),
            Some(e) => e.points().into_iter().all(inside),
        })
}

/// Where a point was asked to go and where it went.
#[derive(Clone, Copy, Debug)]
pub(super) struct Track {
    /// Position before the transform.
    pub from: Point2,
    /// Where the transform puts it.
    pub target: Point2,
    /// Where it ended up.
    pub to: Point2,
}

/// Outcome of [`settle`].
pub(super) struct Settled {
    pub status: TransformStatus,
    /// The points that were to move (moving first, then held), in order.
    pub tracks: Vec<Track>,
    pub max_deviation: f64,
    /// Constraints that conflicted with holding the transform exactly.
    pub holding: Vec<ConstraintId>,
}

/// Puts the moving points and the resized circles at the fraction `s` of
/// the transform.
fn place(
    sk: &mut Sketch,
    xf: &Xf,
    start: &[(EntityId, Point2)],
    radii: &[(EntityId, f64)],
    s: f64,
) {
    for (p, from) in start {
        sk.set_point(*p, xf.at(*from, s));
    }
    for (c, r) in radii {
        if let Some(Entity::Circle { radius, .. }) = sk.entities.get_mut(c) {
            *radius = xf.radius_at(*r, s);
        }
    }
}

/// Copies point positions and circle radii from one version of a sketch to
/// another with the same entities.
fn copy_geometry(from: &Sketch, to: &mut Sketch) {
    for (id, e) in to.entities.iter_mut() {
        match (e, from.entities.get(id)) {
            (Entity::Point { pos }, Some(Entity::Point { pos: p })) => *pos = *p,
            (Entity::Circle { radius, .. }, Some(Entity::Circle { radius: r, .. })) => {
                *radius = *r;
            }
            _ => {}
        }
    }
}

fn circle_radius(sk: &Sketch, id: EntityId) -> Option<f64> {
    match sk.entities.get(&id) {
        Some(Entity::Circle { radius, .. }) => Some(*radius),
        _ => None,
    }
}

/// Applies the transform to the `moving` points and `circles` and settles
/// the sketch on its constraints (see the module documentation). `held` are
/// fixed points that the transform would move; they stay and count as
/// shortfall. `was_solvable` tells whether the sketch solved before: if it
/// did, a result that does not solve is refused (the transform is
/// blocked). The geometry of `work` is updated unless the transform is
/// blocked.
pub(super) fn settle(
    work: &mut Sketch,
    xf: &Xf,
    moving: &[EntityId],
    held: &[EntityId],
    circles: &[EntityId],
    followers: &[EntityId],
    was_solvable: bool,
    tol: &Tolerance,
) -> ModifyResult<Settled> {
    let mut start = Vec::with_capacity(moving.len());
    for &p in moving {
        start.push((p, point_of(work, p)?));
    }
    // Points that follow the motion (an offset of the selection): placed
    // with it on every step as where the solve starts from, not held.
    let mut follow = Vec::with_capacity(followers.len());
    for &p in followers {
        follow.push((p, point_of(work, p)?));
    }
    let radii: Vec<(EntityId, f64)> = circles
        .iter()
        .filter_map(|c| circle_radius(work, *c).map(|r| (*c, r)))
        .collect();
    let max_disp = start
        .iter()
        .map(|(_, p)| p.distance(xf.apply(*p)))
        .fold(0.0, f64::max);
    let steps = xf.steps(max_disp, sketch_extent(work));

    // Stage 1: hold the moving points on their way and let the rest follow.
    let mut holding = Vec::new();
    let mut trial = work.clone();
    let holds: Vec<ConstraintId> = moving
        .iter()
        .map(|p| trial.add_constraint(ConstraintKind::Fix(*p)))
        .collect();
    let mut done = Some(trial);
    for k in 1..=steps {
        let Some(t) = done.as_mut() else { break };
        place(t, xf, &start, &radii, k as f64 / steps as f64);
        place(t, xf, &follow, &[], k as f64 / steps as f64);
        let r = solve(t);
        if r.status != SolveStatus::Ok {
            holding = r
                .violated
                .into_iter()
                .filter(|c| !holds.contains(c))
                .collect();
            done = None;
        }
    }
    // Stage 2: settle the moved sketch freely.
    if done.is_none() {
        let mut free = work.clone();
        place(&mut free, xf, &start, &radii, 1.0);
        place(&mut free, xf, &follow, &[], 1.0);
        let r = solve(&mut free);
        if r.status == SolveStatus::Ok || !was_solvable {
            done = Some(free);
        }
    }

    let mut tracks = Vec::with_capacity(start.len() + held.len());
    for (p, from) in &start {
        let to = match &done {
            Some(d) => point_of(d, *p)?,
            None => *from,
        };
        tracks.push(Track {
            from: *from,
            target: xf.apply(*from),
            to,
        });
    }
    for &p in held {
        let from = point_of(work, p)?;
        let to = match &done {
            Some(d) => point_of(d, p)?,
            None => from,
        };
        tracks.push(Track {
            from,
            target: xf.apply(from),
            to,
        });
    }
    let mut radius_deviation: f64 = 0.0;
    let mut resized = false;
    for (c, r0) in &radii {
        let r = done
            .as_ref()
            .and_then(|d| circle_radius(d, *c))
            .unwrap_or(*r0);
        radius_deviation = radius_deviation.max((r - xf.radius_at(*r0, 1.0)).abs());
        resized |= !tol.eq(r, *r0);
    }
    let max_deviation = tracks
        .iter()
        .map(|t| t.to.distance(t.target))
        .fold(radius_deviation, f64::max);
    let moved_any = resized || tracks.iter().any(|t| !tol.pt2_eq(t.to, t.from));
    let status = if done.is_some() && max_deviation <= tol.linear {
        TransformStatus::Complete
    } else if done.is_none() || !moved_any {
        TransformStatus::Blocked
    } else {
        TransformStatus::Partial
    };
    match status {
        TransformStatus::Blocked => {
            for t in &mut tracks {
                t.to = t.from;
            }
        }
        _ => {
            if let Some(d) = &done {
                copy_geometry(d, work);
            }
        }
    }
    if status == TransformStatus::Complete {
        holding.clear();
    }
    Ok(Settled {
        status,
        tracks,
        max_deviation,
        holding,
    })
}

/// Curves and points whose geometry differs between two versions of a
/// sketch.
pub(super) fn changed(
    before: &Sketch,
    after: &Sketch,
    tol: &Tolerance,
) -> (Vec<EntityId>, Vec<EntityId>) {
    let moved = |id: EntityId| match (before.point(id), after.point(id)) {
        (Ok(a), Ok(b)) => !tol.pt2_eq(a, b),
        _ => false,
    };
    let points: Vec<EntityId> = after
        .points()
        .map(|(id, _)| id)
        .filter(|id| moved(*id))
        .collect();
    let curves = after
        .curves()
        .filter(|id| {
            let e = &after.entities[id];
            let resized = match (circle_radius(after, *id), circle_radius(before, *id)) {
                (Some(a), Some(b)) => !tol.eq(a, b),
                _ => false,
            };
            resized || e.points().into_iter().any(moved)
        })
        .collect();
    (curves, points)
}

/// Fixed points that stayed, the constraints that held the selection back
/// (their ids and names) and, for a blocked transform, that nothing changed.
pub(super) fn hold_notes(
    sk: &Sketch,
    settled: &Settled,
    held: &[EntityId],
    holding: &[ConstraintId],
    notes: &mut Vec<String>,
) {
    if !held.is_empty() {
        let ids: Vec<String> = held.iter().map(|p| p.0.to_string()).collect();
        notes.push(format!(
            "fixed point{} {} stayed in place",
            if held.len() == 1 { "" } else { "s" },
            ids.join(", ")
        ));
    }
    if !holding.is_empty() && settled.status != TransformStatus::Complete {
        let named: Vec<String> = holding
            .iter()
            .map(|c| match sk.constraints.get(c) {
                Some(k) => format!("{} ({})", c.0, k.kind.name()),
                None => c.0.to_string(),
            })
            .collect();
        notes.push(format!(
            "held back by constraint{} {}",
            if holding.len() == 1 { "" } else { "s" },
            named.join(", ")
        ));
    }
    if settled.status == TransformStatus::Blocked {
        notes.push("the constraints allow no movement; nothing was changed".into());
    }
}

/// The constraints that held the selection back: those that conflicted with
/// it and the fix constraints of the held points.
pub(super) fn holding_constraints(
    sk: &Sketch,
    settled: &Settled,
    held: &[EntityId],
) -> Vec<ConstraintId> {
    let mut out = settled.holding.clone();
    if settled.status != TransformStatus::Complete || !held.is_empty() {
        for (id, c) in &sk.constraints {
            if let ConstraintKind::Fix(p) = c.kind
                && !c.suppressed
                && held.contains(&p)
                && !out.contains(id)
            {
                out.push(*id);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------
// Orientation-bound constraints under rotation
// ---------------------------------------------------------------------

/// How a rotation treats directions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Turn {
    /// No rotation (or whole turns).
    None,
    /// A half turn: horizontal stays horizontal, distances change sign.
    Half,
    /// Any other angle.
    Other,
}

impl Turn {
    fn of(angle: f64, tol: &Tolerance) -> Turn {
        let a = wrap_pi(angle).abs();
        if a <= tol.angular {
            Turn::None
        } else if PI - a <= tol.angular {
            Turn::Half
        } else {
            Turn::Other
        }
    }
}

/// What becomes of a constraint among rotated geometry.
enum Reoriented {
    /// It still holds.
    Keep,
    /// An equivalent form holds.
    Replace(ConstraintKind),
    /// A horizontal (`true`) or vertical line: related to the other such
    /// lines instead.
    Line(EntityId, bool),
    /// It cannot hold any more.
    Drop,
}

fn reorient(kind: &ConstraintKind, turn: Turn) -> Reoriented {
    use ConstraintKind::*;
    match (turn, kind) {
        (Turn::Half, HorizontalDistance(a, b, d)) => {
            Reoriented::Replace(HorizontalDistance(*b, *a, *d))
        }
        (Turn::Half, VerticalDistance(a, b, d)) => {
            Reoriented::Replace(VerticalDistance(*b, *a, *d))
        }
        (Turn::Other, Horizontal(l)) => Reoriented::Line(*l, true),
        (Turn::Other, Vertical(l)) => Reoriented::Line(*l, false),
        (
            Turn::Other,
            HorizontalPoints(..)
            | VerticalPoints(..)
            | HorizontalDistance(..)
            | VerticalDistance(..),
        ) => Reoriented::Drop,
        _ => Reoriented::Keep,
    }
}

/// Relates rotated lines that were horizontal or vertical to the first of
/// them: parallel to it when they had the same orientation, perpendicular
/// otherwise. Returns the number of constraints added.
fn relate_lines(ed: &mut Edit, lines: &[(EntityId, bool)]) -> usize {
    let Some(&(first, h0)) = lines.first() else {
        return 0;
    };
    let mut added = 0;
    for &(l, h) in &lines[1..] {
        if l == first {
            continue;
        }
        let k = if h == h0 {
            ConstraintKind::Parallel(first, l)
        } else {
            ConstraintKind::Perpendicular(first, l)
        };
        if !ed.sk.constraints.values().any(|c| c.kind == k) {
            ed.constrain(k);
            added += 1;
        }
    }
    added
}

fn reorient_notes(lines: usize, related: usize, dropped: usize, swapped: usize) -> Vec<String> {
    let mut notes = Vec::new();
    if lines > 0 {
        notes.push(if related > 0 {
            format!(
                "the horizontal/vertical constraints of {lines} rotated line(s) were replaced by \
                 {related} parallel/perpendicular constraint(s) between them"
            )
        } else {
            format!("the horizontal/vertical constraints of {lines} rotated line(s) were removed")
        });
    }
    if dropped > 0 {
        notes.push(format!(
            "{dropped} horizontal/vertical alignment(s) or distance(s) were removed: they do not \
             survive the rotation"
        ));
    }
    if swapped > 0 {
        notes.push(format!(
            "{swapped} horizontal/vertical distance(s) now run between their points in reverse \
             order (half turn)"
        ));
    }
    notes
}

/// Adapts the orientation-bound constraints among the moved geometry
/// (`inside`) to a rotation.
fn reorient_in_place(ed: &mut Edit, inside: &dyn Fn(EntityId) -> bool, turn: Turn) {
    if turn == Turn::None {
        return;
    }
    let ids: Vec<ConstraintId> = ed.sk.constraints.keys().copied().collect();
    let mut lines = Vec::new();
    let (mut dropped, mut swapped) = (0, 0);
    for id in ids {
        let kind = ed.sk.constraints[&id].kind.clone();
        if !refs_inside(ed.sk, &kind, inside, &|_| true) {
            continue;
        }
        match reorient(&kind, turn) {
            Reoriented::Keep => {}
            Reoriented::Replace(k) => {
                if let Some(c) = ed.sk.constraints.get_mut(&id) {
                    c.kind = k;
                }
                swapped += 1;
            }
            Reoriented::Line(l, horizontal) => {
                ed.sk.remove_constraint(id);
                lines.push((l, horizontal));
            }
            Reoriented::Drop => {
                ed.sk.remove_constraint(id);
                dropped += 1;
            }
        }
    }
    let related = relate_lines(ed, &lines);
    let notes = reorient_notes(lines.len(), related, dropped, swapped);
    ed.notes.extend(notes);
}

/// Repeats the constraints among the copied entities on the copies, adapted
/// to the rotation. Fix constraints are not copied. Returns `(source, copy)`
/// pairs.
pub(super) fn copy_constraints(
    ed: &mut Edit,
    maps: &Maps,
    source: &[(ConstraintId, Constraint)],
    turn: Turn,
) -> Vec<(ConstraintId, ConstraintId)> {
    let mut out = Vec::new();
    let mut lines = Vec::new();
    let (mut fixes, mut dropped, mut swapped) = (0, 0, 0);
    for (id, c) in source {
        if !c.kind.references().iter().all(|r| maps.get(*r).is_some()) {
            continue;
        }
        let mapped = map_refs(&c.kind, &|e| maps.get(e).unwrap_or(e));
        if matches!(mapped, ConstraintKind::Fix(_)) {
            fixes += 1;
            continue;
        }
        let kind = match reorient(&mapped, turn) {
            Reoriented::Keep => mapped,
            Reoriented::Replace(k) => {
                swapped += 1;
                k
            }
            Reoriented::Line(l, horizontal) => {
                lines.push((l, horizontal));
                continue;
            }
            Reoriented::Drop => {
                dropped += 1;
                continue;
            }
        };
        let new = ed.constrain(kind);
        if let Some(n) = ed.sk.constraints.get_mut(&new) {
            // A copied driven dimension stays a reference dimension.
            n.suppressed = c.suppressed;
            n.driven = c.driven;
        }
        out.push((*id, new));
    }
    let related = relate_lines(ed, &lines);
    let mut notes = reorient_notes(lines.len(), related, dropped, swapped);
    if fixes > 0 {
        notes.push(format!(
            "{fixes} fix constraint(s) were not copied: the copies are free to move"
        ));
    }
    ed.notes.extend(notes);
    out
}

// ---------------------------------------------------------------------
// Move/Copy
// ---------------------------------------------------------------------

fn check_motion(m: &Motion, tol: &Tolerance) -> ModifyResult<()> {
    match *m {
        Motion::Translate(d) => {
            if !d.is_finite() {
                return Err(ModifyError::Invalid(
                    "the move vector must be finite".into(),
                ));
            }
            if d.length() <= tol.linear {
                return Err(ModifyError::Invalid("the move distance is zero".into()));
            }
        }
        Motion::Rotate { center, angle } => {
            if !center.is_finite() || !angle.is_finite() {
                return Err(ModifyError::Invalid(
                    "the rotation centre and angle must be finite".into(),
                ));
            }
            if wrap_pi(angle).abs() <= tol.angular {
                return Err(ModifyError::Invalid(
                    "the rotation angle is zero (or a whole number of turns)".into(),
                ));
            }
        }
    }
    Ok(())
}

/// Moves, rotates or copies sketch entities (Move/Copy for sketch
/// objects). See the module documentation for how constraints are treated.
///
/// `entities` are curves and points; the points of selected curves come
/// with them. With `opts.copy` the entities stay and transformed copies are
/// created; otherwise the entities move and the sketch is settled, and the
/// result tells how much of the motion was achieved. A blocked move leaves
/// the sketch unchanged and is not an error.
pub fn move_copy(
    sk: &mut Sketch,
    entities: &[EntityId],
    opts: &MoveOptions,
    tol: &Tolerance,
) -> ModifyResult<MoveResult> {
    check_motion(&opts.motion, tol)?;
    if entities.is_empty() {
        return Err(ModifyError::Invalid("no entities to move".into()));
    }
    let sel = select(sk, entities)?;
    if opts.copy {
        copy_moved(sk, &sel, opts.motion, tol)
    } else {
        move_in_place(sk, &sel, opts.motion, tol)
    }
}

fn copy_moved(
    sk: &mut Sketch,
    sel: &Selection,
    motion: Motion,
    tol: &Tolerance,
) -> ModifyResult<MoveResult> {
    // A copy that lands on its original would only duplicate it.
    let mut points: Vec<EntityId> = sel
        .curves
        .iter()
        .filter_map(|c| sk.entities.get(c))
        .flat_map(|e| e.points())
        .collect();
    points.extend(sel.loose_points.iter().copied());
    let mut moves = false;
    for p in points {
        let at = point_of(sk, p)?;
        moves |= !tol.pt2_eq(motion.apply(at), at);
    }
    if !moves {
        return Err(ModifyError::Invalid(
            "the copy would land on the original: nothing in the selection moves".into(),
        ));
    }
    let source: Vec<(ConstraintId, Constraint)> = sk
        .constraints
        .iter()
        .map(|(id, c)| (*id, c.clone()))
        .collect();
    let xf = move |p: Point2| motion.apply(p);
    let mut ed = Edit::new(sk, *tol);
    let maps = copy_set(&mut ed, sel, &xf, &|_| false, false)?;
    // Copies of points the motion leaves in place stay joined to them.
    let pairs: Vec<(EntityId, EntityId)> = maps.points.iter().map(|(a, b)| (*a, *b)).collect();
    let mut joined = 0;
    for (src, copy) in pairs {
        let at = point_of(ed.sk, src)?;
        if tol.pt2_eq(xf(at), at) {
            ed.constrain(ConstraintKind::Coincident(copy, src));
            joined += 1;
        }
    }
    if joined > 0 {
        ed.notes.push(format!(
            "{joined} copied point(s) on the centre of rotation are coincident with their \
             originals"
        ));
    }
    let constraint_mapping =
        copy_constraints(&mut ed, &maps, &source, Turn::of(motion.rotation(), tol));
    let copies = copied_ids(&maps, sel);
    let mapping = mapping_of(&maps);
    let report = ed.finish();
    Ok(MoveResult {
        status: TransformStatus::Complete,
        achieved: motion,
        max_deviation: 0.0,
        moved: Vec::new(),
        held: Vec::new(),
        holding_constraints: Vec::new(),
        copies,
        mapping,
        constraint_mapping,
        report,
    })
}

/// The achieved motion: the requested one when complete, nothing when
/// blocked, else the best fit of the moved points.
fn achieved_motion(motion: &Motion, settled: &Settled) -> Motion {
    match (settled.status, *motion) {
        (TransformStatus::Complete, m) => m,
        (TransformStatus::Blocked, Motion::Translate(_)) => Motion::Translate(Vec2::ZERO),
        (TransformStatus::Blocked, Motion::Rotate { center, .. }) => {
            Motion::Rotate { center, angle: 0.0 }
        }
        (TransformStatus::Partial, Motion::Translate(_)) => {
            let n = settled.tracks.len().max(1) as f64;
            let sum = settled
                .tracks
                .iter()
                .fold(Vec2::ZERO, |acc, t| acc + (t.to - t.from));
            Motion::Translate(sum / n)
        }
        (TransformStatus::Partial, Motion::Rotate { center, angle }) => {
            let (mut c, mut s) = (0.0, 0.0);
            for t in &settled.tracks {
                let (u, w) = (t.from - center, t.to - center);
                c += u.dot(w);
                s += u.perp_dot(w);
            }
            let fit = if c == 0.0 && s == 0.0 {
                0.0
            } else {
                s.atan2(c)
            };
            // Count whole turns like the requested angle does.
            let fit = fit + TAU * ((angle - fit) / TAU).round();
            Motion::Rotate { center, angle: fit }
        }
    }
}

fn move_in_place(
    sk: &mut Sketch,
    sel: &Selection,
    motion: Motion,
    tol: &Tolerance,
) -> ModifyResult<MoveResult> {
    let xf = Xf::Motion(motion);
    let carried = carried_points(sk, sel);
    let fixed = fixed_points(sk);
    let mut moving = Vec::new();
    let mut held = Vec::new();
    for &p in &carried {
        let at = point_of(sk, p)?;
        if tol.pt2_eq(xf.apply(at), at) {
            continue;
        }
        if fixed.contains(&p) {
            held.push(p);
        } else {
            moving.push(p);
        }
    }
    if moving.is_empty() && held.is_empty() {
        return Err(ModifyError::Invalid(
            "the selection does not move: it lies on the centre of the rotation".into(),
        ));
    }
    // Geometry moves rigidly with the selection when all its points are
    // carried or left in place by the motion.
    let mut inside: HashSet<EntityId> = carried.iter().copied().collect();
    for (id, at) in sk.points() {
        if tol.pt2_eq(xf.apply(at), at) {
            inside.insert(id);
        }
    }
    let was_solvable = solve(&mut sk.clone()).status == SolveStatus::Ok;
    let mut work = sk.clone();
    let mut ed = Edit::new(&mut work, *tol);
    reorient_in_place(
        &mut ed,
        &|e| inside.contains(&e),
        Turn::of(motion.rotation(), tol),
    );
    // An offset of what moves moves with it (offsets follow their
    // originals): its points start each step where the motion takes them.
    let followers: Vec<EntityId> = super::offset::offset_followers(ed.sk, &inside)
        .into_iter()
        .filter(|p| !fixed.contains(p))
        .collect();
    let settled = settle(
        ed.sk,
        &xf,
        &moving,
        &held,
        &[],
        &followers,
        was_solvable,
        tol,
    )?;
    let achieved = achieved_motion(&motion, &settled);
    let holding = holding_constraints(ed.sk, &settled, &held);
    let mut notes = std::mem::take(&mut ed.notes);
    if settled.status == TransformStatus::Partial {
        notes.extend(match (achieved, motion) {
            (Motion::Translate(got), Motion::Translate(want)) => Some(format!(
                "moved by ({:.6}, {:.6}) on average instead of ({:.6}, {:.6})",
                got.x, got.y, want.x, want.y
            )),
            (Motion::Rotate { angle: got, .. }, Motion::Rotate { angle: want, .. }) => {
                Some(format!(
                    "rotated by {:.6} degrees instead of {:.6}",
                    got.to_degrees(),
                    want.to_degrees()
                ))
            }
            _ => None,
        });
    }
    hold_notes(ed.sk, &settled, &held, &holding, &mut notes);
    if settled.status == TransformStatus::Blocked {
        return Ok(MoveResult {
            status: TransformStatus::Blocked,
            achieved,
            max_deviation: settled.max_deviation,
            moved: Vec::new(),
            held,
            holding_constraints: holding,
            copies: Vec::new(),
            mapping: Vec::new(),
            constraint_mapping: Vec::new(),
            report: ModifyReport {
                notes,
                ..ModifyReport::default()
            },
        });
    }
    let (curves, points) = changed(sk, ed.sk, tol);
    ed.modified.extend(curves);
    ed.notes = notes;
    let report = ed.finish();
    *sk = work;
    Ok(MoveResult {
        status: settled.status,
        achieved,
        max_deviation: settled.max_deviation,
        moved: points,
        held,
        holding_constraints: holding,
        copies: Vec::new(),
        mapping: Vec::new(),
        constraint_mapping: Vec::new(),
        report,
    })
}

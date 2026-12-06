//! Mirror and patterns: copies of sketch entities.
//!
//! Copies get their own points (a point that several selected curves share
//! is copied once, so shared corners stay shared). Mirrored copies are tied
//! to their source by `Symmetric` constraints; pattern copies repeat the
//! constraints among the selected entities that survive the move and are
//! tied to their source by `Equal` constraints on lengths and radii (and
//! `Parallel` for translated lines), so editing the source shape edits the
//! copies. Spacing is *not* constrained unless asked for.

use super::{Edit, ModifyError, ModifyReport, ModifyResult, point_of};
use crate::constraint::ConstraintKind;
use crate::entity::{Entity, EntityId, Sketch};
use crate::pattern::{
    PatternAxis, PatternCenter, PatternDir, PatternId, PatternInstance, PatternLayout,
    SketchPattern,
};
use crate::text::{SketchText, TextId, TextPlacement};
use cad_math::{Point2, Tolerance, Vec2};
use indexmap::IndexMap;

/// Result of [`mirror`] and the pattern tools.
#[derive(Clone, Debug, PartialEq)]
pub struct CopyResult {
    /// The new entities (curves and loose points) of each copy, in the order
    /// of the source entities. A mirror makes one copy.
    pub copies: Vec<Vec<EntityId>>,
    /// `(source, copy)` for every copied entity.
    pub mapping: Vec<(EntityId, EntityId)>,
    /// The pattern record of a pattern (`None` for a mirror).
    pub pattern: Option<PatternId>,
    /// Everything that changed.
    pub report: ModifyReport,
}

/// Entities selected for copying (or moving, or scaling).
pub(super) struct Selection {
    /// Selected curves, in selection order without repeats.
    pub curves: Vec<EntityId>,
    /// Selected points that do not belong to a selected curve.
    pub loose_points: Vec<EntityId>,
}

pub(super) fn select(sk: &Sketch, ids: &[EntityId]) -> ModifyResult<Selection> {
    let mut curves: Vec<EntityId> = Vec::new();
    let mut loose_points: Vec<EntityId> = Vec::new();
    for id in ids {
        match sk.entities.get(id) {
            None => return Err(ModifyError::UnknownEntity(*id)),
            Some(Entity::Point { .. }) => {
                if !loose_points.contains(id) {
                    loose_points.push(*id);
                }
            }
            Some(_) => {
                if !curves.contains(id) {
                    curves.push(*id);
                }
            }
        }
    }
    if curves.is_empty() && loose_points.is_empty() {
        return Err(ModifyError::Invalid("no entities to copy".into()));
    }
    // Points that belong to a selected curve are copied with it.
    loose_points.retain(|p| {
        !curves
            .iter()
            .any(|c| sk.entities.get(c).is_some_and(|e| e.points().contains(p)))
    });
    Ok(Selection {
        curves,
        loose_points,
    })
}

/// Which source entity became which copy.
#[derive(Default)]
pub(super) struct Maps {
    /// Source point to copied point.
    pub points: IndexMap<EntityId, EntityId>,
    /// Source curve to copied curve.
    pub curves: IndexMap<EntityId, EntityId>,
}

impl Maps {
    /// The copy of a curve or point, if it was copied.
    pub(super) fn get(&self, id: EntityId) -> Option<EntityId> {
        self.curves
            .get(&id)
            .or_else(|| self.points.get(&id))
            .copied()
    }
}

/// `src` is the sketch the entities are read from: `None` for the sketch
/// being edited, another sketch when copying between sketches.
fn copy_point(
    ed: &mut Edit,
    src: Option<&Sketch>,
    maps: &mut Maps,
    p: EntityId,
    xf: &dyn Fn(Point2) -> Point2,
    reuse: &dyn Fn(Point2) -> bool,
) -> ModifyResult<EntityId> {
    if let Some(q) = maps.points.get(&p) {
        return Ok(*q);
    }
    let pos = point_of(src.unwrap_or(&*ed.sk), p)?;
    let q = if reuse(pos) {
        p
    } else {
        let q = ed.add_point(xf(pos));
        ed.copy_construction_from(src, p, q);
        q
    };
    maps.points.insert(p, q);
    Ok(q)
}

/// Does the transformed curve land exactly on the source (a curve lying on
/// the mirror line, a circle centred on it)?
fn is_own_image(sk: &Sketch, ent: &Entity, xf: &dyn Fn(Point2) -> Point2, tol: &Tolerance) -> bool {
    let pos = |p: &EntityId| sk.point(*p).ok();
    match ent {
        Entity::Line { start, end } => match (pos(start), pos(end)) {
            // On the axis, or crossing it symmetrically (the ends swap).
            (Some(a), Some(b)) => {
                (tol.pt2_eq(xf(a), a) && tol.pt2_eq(xf(b), b))
                    || (tol.pt2_eq(xf(a), b) && tol.pt2_eq(xf(b), a))
            }
            _ => false,
        },
        Entity::Circle { center, .. } => pos(center).is_some_and(|c| tol.pt2_eq(xf(c), c)),
        Entity::Arc { center, start, end } => match (pos(center), pos(start), pos(end)) {
            (Some(c), Some(s), Some(e)) => {
                tol.pt2_eq(xf(c), c) && tol.pt2_eq(xf(s), e) && tol.pt2_eq(xf(e), s)
            }
            _ => false,
        },
        _ => false,
    }
}

/// Copies the selection through `xf`. With `mirrored` the orientation of arcs
/// is flipped so they stay counter-clockwise. Points for which `reuse` holds
/// are not duplicated (points on a mirror line).
pub(super) fn copy_set(
    ed: &mut Edit,
    sel: &Selection,
    xf: &dyn Fn(Point2) -> Point2,
    reuse: &dyn Fn(Point2) -> bool,
    mirrored: bool,
) -> ModifyResult<Maps> {
    copy_set_from(ed, None, sel, xf, reuse, mirrored)
}

/// [`copy_set`] reading the selected entities from `src` instead of from the
/// sketch being edited (`None`): the copies are made in `ed.sk`, so this
/// copies geometry from one sketch into another. `src` and `ed.sk` are
/// different sketches, so no point is reused (`reuse` and `mirrored` serve
/// copies within one sketch).
pub(super) fn copy_set_from(
    ed: &mut Edit,
    src: Option<&Sketch>,
    sel: &Selection,
    xf: &dyn Fn(Point2) -> Point2,
    reuse: &dyn Fn(Point2) -> bool,
    mirrored: bool,
) -> ModifyResult<Maps> {
    let mut maps = Maps::default();
    for &id in &sel.curves {
        let ent = src
            .unwrap_or(&*ed.sk)
            .entities
            .get(&id)
            .cloned()
            .ok_or(ModifyError::UnknownEntity(id))?;
        if mirrored && is_own_image(ed.sk, &ent, xf, &ed.tol) {
            ed.notes.push(format!(
                "entity {} is its own mirror image and was not copied",
                id.0
            ));
            continue;
        }
        let copy = match &ent {
            Entity::Line { start, end } => Entity::Line {
                start: copy_point(ed, src, &mut maps, *start, xf, reuse)?,
                end: copy_point(ed, src, &mut maps, *end, xf, reuse)?,
            },
            Entity::Circle { center, radius } => Entity::Circle {
                center: copy_point(ed, src, &mut maps, *center, xf, reuse)?,
                radius: *radius,
            },
            Entity::Arc { center, start, end } => {
                let c = copy_point(ed, src, &mut maps, *center, xf, reuse)?;
                let s = copy_point(ed, src, &mut maps, *start, xf, reuse)?;
                let e = copy_point(ed, src, &mut maps, *end, xf, reuse)?;
                if mirrored {
                    Entity::Arc {
                        center: c,
                        start: e,
                        end: s,
                    }
                } else {
                    Entity::Arc {
                        center: c,
                        start: s,
                        end: e,
                    }
                }
            }
            // The major-axis end is a point of the sketch, so the ellipse
            // keeps its direction and size under any of the transforms.
            Entity::Ellipse {
                center,
                major,
                minor,
            } => Entity::Ellipse {
                center: copy_point(ed, src, &mut maps, *center, xf, reuse)?,
                major: copy_point(ed, src, &mut maps, *major, xf, reuse)?,
                minor: *minor,
            },
            Entity::Spline {
                points,
                degree,
                closed,
                fit,
                knots,
                ..
            } => {
                let mut mapped = Vec::with_capacity(points.len());
                for p in points {
                    mapped.push(copy_point(ed, src, &mut maps, *p, xf, reuse)?);
                }
                // (Tangent handles stay with the original: their lines are
                // not part of the copy.)
                Entity::Spline {
                    points: mapped,
                    degree: *degree,
                    closed: *closed,
                    fit: *fit,
                    handles: Vec::new(),
                    curvature: Vec::new(),
                    knots: knots.clone(),
                }
            }
            Entity::Conic {
                start,
                end,
                apex,
                rho,
            } => Entity::Conic {
                start: copy_point(ed, src, &mut maps, *start, xf, reuse)?,
                end: copy_point(ed, src, &mut maps, *end, xf, reuse)?,
                apex: copy_point(ed, src, &mut maps, *apex, xf, reuse)?,
                rho: *rho,
            },
            Entity::Point { .. } => {
                return Err(ModifyError::Unsupported(
                    "a point is copied as a point, not as a curve".into(),
                ));
            }
        };
        let new_id = ed.add_curve(copy);
        ed.copy_construction_from(src, id, new_id);
        maps.curves.insert(id, new_id);
    }
    for &p in &sel.loose_points {
        let q = copy_point(ed, src, &mut maps, p, xf, reuse)?;
        // (Within one sketch a point that is its own copy was reused; the
        // ids of two sketches say nothing.)
        if src.is_some() || q != p {
            ed.created.push(q);
        }
    }
    copy_texts(ed, src, &maps);
    Ok(maps)
}

/// Copies the texts whose frame (all four lines and corners) or path was
/// copied: each gets a text of its own, bound to the copied frame or path
/// (a mirrored frame mirrors its text). The pairs `(text it was copied from,
/// the new text)` go to the edit's record.
fn copy_texts(ed: &mut Edit, src: Option<&Sketch>, maps: &Maps) {
    let texts: Vec<(TextId, SketchText)> = src
        .unwrap_or(&*ed.sk)
        .texts
        .iter()
        .map(|(id, t)| (*id, t.clone()))
        .collect();
    // A reused point (on a mirror line) is its own copy: the frame was not
    // copied as a whole.
    let same_sketch = src.is_none();
    let point = |p: EntityId| {
        maps.points
            .get(&p)
            .copied()
            .filter(|q| !same_sketch || *q != p)
    };
    let curve = |c: EntityId| maps.curves.get(&c).copied();
    for (tid, t) in texts {
        let placement = match &t.placement {
            TextPlacement::Frame { corners, lines } => {
                let cs = corners.map(point);
                let ls = lines.map(curve);
                if cs.iter().chain(ls.iter()).any(Option::is_none) {
                    continue;
                }
                TextPlacement::Frame {
                    corners: cs.map(|c| c.unwrap_or(EntityId(0))),
                    lines: ls.map(|l| l.unwrap_or(EntityId(0))),
                }
            }
            TextPlacement::Path {
                curve: c,
                above,
                fit,
            } => {
                let Some(new) = curve(*c) else { continue };
                TextPlacement::Path {
                    curve: new,
                    above: *above,
                    fit: *fit,
                }
            }
        };
        let id = ed.sk.add_text(SketchText { placement, ..t });
        ed.copied_texts.push((tid, id));
    }
}

pub(super) fn copied_ids(maps: &Maps, sel: &Selection) -> Vec<EntityId> {
    let mut v: Vec<EntityId> = sel
        .curves
        .iter()
        .filter_map(|c| maps.curves.get(c).copied())
        .collect();
    v.extend(
        sel.loose_points
            .iter()
            .filter_map(|p| maps.points.get(p).copied()),
    );
    v
}

pub(super) fn mapping_of(maps: &Maps) -> Vec<(EntityId, EntityId)> {
    maps.curves
        .iter()
        .chain(maps.points.iter())
        .filter(|(a, b)| a != b)
        .map(|(a, b)| (*a, *b))
        .collect()
}

// ---------------------------------------------------------------------
// Mirror
// ---------------------------------------------------------------------

/// Mirrors entities about a line of the sketch.
///
/// Every point of the selection gets a mirrored copy tied to it by a
/// `Symmetric` constraint about `axis` (points on the axis are not
/// duplicated); circles also get an `Equal` radius constraint. Curves that
/// coincide with their own mirror image (lying on the axis, a circle centred
/// on it) are skipped and noted in the report. Splines are mirrored through
/// their control points.
pub fn mirror(
    sk: &mut Sketch,
    entities: &[EntityId],
    axis: EntityId,
    tol: &Tolerance,
) -> ModifyResult<CopyResult> {
    let super::Shape::Line { a, dir, .. } = super::Shape::of(sk, axis)? else {
        return Err(ModifyError::Unsupported(
            "the mirror axis must be a line".into(),
        ));
    };
    let mut sel = select(sk, entities)?;
    sel.curves.retain(|c| *c != axis);
    let axis_points: Vec<EntityId> = sk
        .endpoints(axis)
        .map(|(s, e)| vec![s, e])
        .unwrap_or_default();
    sel.loose_points.retain(|p| !axis_points.contains(p));
    if sel.curves.is_empty() && sel.loose_points.is_empty() {
        return Err(ModifyError::Invalid(
            "the mirror line cannot be mirrored about itself".into(),
        ));
    }
    let n = dir.perp();
    let reflect = move |p: Point2| p - n * (2.0 * (p - a).dot(n));
    let on_axis = move |p: Point2| (p - a).dot(n).abs() <= tol.linear;
    let mut ed = Edit::new(sk, *tol);
    let maps = copy_set(&mut ed, &sel, &reflect, &on_axis, true)?;
    for (src, copy) in &maps.points {
        if src != copy {
            ed.constrain(ConstraintKind::Symmetric(*src, *copy, axis));
        }
    }
    for (src, copy) in &maps.curves {
        if matches!(ed.sk.entities.get(src), Some(Entity::Circle { .. })) {
            ed.constrain(ConstraintKind::Equal(*src, *copy));
        }
    }
    let copies = vec![copied_ids(&maps, &sel)];
    let mapping = mapping_of(&maps);
    let report = ed.finish();
    Ok(CopyResult {
        copies,
        mapping,
        pattern: None,
        report,
    })
}

/// A rectangular pattern: copies in one or two directions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectangularPattern {
    /// First direction (need not be normalised; with `line` it only picks
    /// the sense along the line).
    pub direction: Vec2,
    /// Number of instances along the first direction, the source included.
    pub count: usize,
    /// Distance between neighbouring instances (negative reverses).
    pub spacing: f64,
    /// Second direction (with `line2` it only picks the sense).
    pub direction2: Vec2,
    /// Number of instances along the second direction.
    pub count2: usize,
    /// Distance between neighbouring instances along the second direction.
    pub spacing2: f64,
    /// A sketch line the first direction follows (the Direction
    /// selection): the pattern turns with it. Without `line2` the second
    /// direction is then perpendicular to it.
    pub line: Option<EntityId>,
    /// A sketch line the second direction follows.
    pub line2: Option<EntityId>,
    /// The Distance Type Extent for each direction: the pattern keeps
    /// the distance from the first instance to the last when its quantity
    /// changes (the spacing is given either way).
    pub extent: [bool; 2],
    /// The Symmetric direction type: the instances spread on both
    /// sides of the source.
    pub symmetric: [bool; 2],
}

impl RectangularPattern {
    /// One-directional pattern along `direction`.
    pub fn line(direction: Vec2, count: usize, spacing: f64) -> Self {
        RectangularPattern {
            direction,
            count,
            spacing,
            direction2: direction.perp(),
            count2: 1,
            spacing2: 0.0,
            line: None,
            line2: None,
            extent: [false; 2],
            symmetric: [false; 2],
        }
    }
}

fn unit(v: Vec2, what: &str) -> ModifyResult<Vec2> {
    v.try_normalize()
        .ok_or_else(|| ModifyError::Invalid(format!("the {what} must not be zero")))
}

/// The unit direction of a line of the sketch.
fn line_dir(sk: &Sketch, line: EntityId) -> ModifyResult<Vec2> {
    match super::Shape::of(sk, line)? {
        super::Shape::Line { dir, .. } => Ok(dir),
        _ => Err(ModifyError::Invalid(format!(
            "entity {} is not a line and cannot give a pattern direction",
            line.0
        ))),
    }
}

/// Makes the pattern `layout` of `entities`: the record, then its instances
/// ([`sync_pattern`]).
fn make_pattern(
    sk: &mut Sketch,
    entities: &[EntityId],
    layout: PatternLayout,
    tol: &Tolerance,
) -> ModifyResult<CopyResult> {
    let sel = select(sk, entities)?;
    let mut sources = sel.curves.clone();
    sources.extend(&sel.loose_points);
    let pid = sk.add_pattern(SketchPattern {
        layout,
        sources,
        instances: Vec::new(),
    });
    let report = match sync_pattern(sk, pid, tol) {
        Ok(r) => r,
        Err(e) => {
            sk.patterns.shift_remove(&pid);
            return Err(e);
        }
    };
    let rec = &sk.patterns[&pid];
    let mut copies = Vec::new();
    let mut mapping = Vec::new();
    for inst in &rec.instances {
        let get = |s: &EntityId| inst.map.iter().find(|(a, _)| a == s).map(|(_, c)| *c);
        copies.push(
            sel.curves
                .iter()
                .chain(&sel.loose_points)
                .filter_map(get)
                .collect(),
        );
        mapping.extend(inst.map.iter().copied());
    }
    Ok(CopyResult {
        copies,
        mapping,
        pattern: Some(pid),
        report,
    })
}

/// Repeats entities in a grid, associatively (see [`crate::pattern`]). The
/// source stays at grid position (0, 0); the copies fill the other positions
/// row by row (along the first direction first).
pub fn pattern_rectangular(
    sk: &mut Sketch,
    entities: &[EntityId],
    pat: &RectangularPattern,
    tol: &Tolerance,
) -> ModifyResult<CopyResult> {
    if pat.count == 0 || pat.count2 == 0 || pat.count * pat.count2 < 2 {
        return Err(ModifyError::Invalid(
            "a pattern needs at least two instances".into(),
        ));
    }
    let d1 = unit(pat.direction, "pattern direction")?;
    let d2 = if pat.count2 > 1 {
        unit(pat.direction2, "second pattern direction")?
    } else {
        d1.perp()
    };
    let bad = |count: usize, spacing: f64| {
        count > 1 && (!spacing.is_finite() || spacing.abs() <= tol.linear)
    };
    if bad(pat.count, pat.spacing) || bad(pat.count2, pat.spacing2) {
        return Err(ModifyError::Invalid(
            "the pattern spacing must be non-zero".into(),
        ));
    }
    let dir1 = match pat.line {
        Some(l) => PatternDir::Line {
            line: l,
            flip: d1.dot(line_dir(sk, l)?) < 0.0,
        },
        None => PatternDir::Fixed(d1),
    };
    let dir2 = match (pat.line2, pat.line) {
        (Some(l), _) => PatternDir::Line {
            line: l,
            flip: d2.dot(line_dir(sk, l)?) < 0.0,
        },
        (None, Some(l)) => PatternDir::Across {
            line: l,
            flip: d2.dot(line_dir(sk, l)?.perp()) < 0.0,
        },
        (None, None) => PatternDir::Fixed(d2),
    };
    let axis = |dir, count: usize, spacing: f64, i: usize| {
        let extent = pat.extent[i] && count > 1;
        PatternAxis {
            dir,
            quantity: count,
            distance: if extent {
                spacing * (count - 1) as f64
            } else {
                spacing
            },
            extent,
            symmetric: pat.symmetric[i],
        }
    };
    let layout = PatternLayout::Rectangular {
        axes: [
            axis(dir1, pat.count, pat.spacing, 0),
            axis(dir2, pat.count2, pat.spacing2, 1),
        ],
    };
    make_pattern(sk, entities, layout, tol)
}

/// A circular pattern about a centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircularPattern {
    /// Centre of rotation.
    pub center: Point2,
    /// Number of instances, the source included.
    pub count: usize,
    /// Angle in radians: a full turn spreads the instances evenly round the
    /// circle, anything less is the angle between the first and the last
    /// instance. Negative turns clockwise.
    pub angle: f64,
    /// A point of the sketch at the centre (the Center Point): the
    /// pattern moves with it. Without one the centre stays at `center`.
    pub center_point: Option<EntityId>,
    /// Spread the instances over `angle` on both sides of the source
    /// (Angular Spacing Symmetric).
    pub symmetric: bool,
}

impl CircularPattern {
    /// `count` instances over `angle` about a fixed `center`.
    pub fn new(center: Point2, count: usize, angle: f64) -> Self {
        CircularPattern {
            center,
            count,
            angle,
            center_point: None,
            symmetric: false,
        }
    }
}

/// Rotates copies of the entities about the centre, associatively (see
/// [`crate::pattern`]).
pub fn pattern_circular(
    sk: &mut Sketch,
    entities: &[EntityId],
    pat: &CircularPattern,
    tol: &Tolerance,
) -> ModifyResult<CopyResult> {
    if pat.count < 2 {
        return Err(ModifyError::Invalid(
            "a pattern needs at least two instances".into(),
        ));
    }
    if !pat.angle.is_finite() || pat.angle.abs() <= tol.angular {
        return Err(ModifyError::Invalid(
            "the pattern angle must be non-zero".into(),
        ));
    }
    let center = match pat.center_point {
        Some(p) => {
            point_of(sk, p)?;
            PatternCenter::Point(p)
        }
        None => PatternCenter::Fixed(pat.center),
    };
    let layout = PatternLayout::Circular {
        center,
        quantity: pat.count,
        angle: pat.angle,
        symmetric: pat.symmetric,
    };
    make_pattern(sk, entities, layout, tol)
}

/// `ent` with its points passed through `map` (`None` when one has no
/// image).
fn mapped_entity(ent: &Entity, map: &dyn Fn(EntityId) -> Option<EntityId>) -> Option<Entity> {
    Some(match ent {
        Entity::Point { .. } => return None,
        Entity::Line { start, end } => Entity::Line {
            start: map(*start)?,
            end: map(*end)?,
        },
        Entity::Circle { center, radius } => Entity::Circle {
            center: map(*center)?,
            radius: *radius,
        },
        Entity::Arc { center, start, end } => Entity::Arc {
            center: map(*center)?,
            start: map(*start)?,
            end: map(*end)?,
        },
        Entity::Ellipse {
            center,
            major,
            minor,
        } => Entity::Ellipse {
            center: map(*center)?,
            major: map(*major)?,
            minor: *minor,
        },
        Entity::Spline {
            points,
            degree,
            closed,
            fit,
            knots,
            ..
        } => Entity::Spline {
            points: points.iter().map(|p| map(*p)).collect::<Option<Vec<_>>>()?,
            degree: *degree,
            closed: *closed,
            fit: *fit,
            handles: Vec::new(),
            curvature: Vec::new(),
            knots: knots.clone(),
        },
        Entity::Conic {
            start,
            end,
            apex,
            rho,
        } => Entity::Conic {
            start: map(*start)?,
            end: map(*end)?,
            apex: map(*apex)?,
            rho: *rho,
        },
    })
}

/// Brings the instances of a pattern in line with its layout: instances
/// that the layout no longer has are deleted, missing ones (and ones that
/// were unsuppressed) are copied from the source where the layout puts
/// them, suppressed ones keep no geometry, and the copies of curves take
/// over their source's shape (a closed spline, a conic's rho, a changed
/// degree). Sources that no longer exist are dropped; a pattern left with
/// none is removed. Deterministic: the same sketch gives the same ids.
pub fn sync_pattern(sk: &mut Sketch, id: PatternId, tol: &Tolerance) -> ModifyResult<ModifyReport> {
    let Some(mut rec) = sk.patterns.get(&id).cloned() else {
        return Err(ModifyError::Invalid(format!("no pattern {}", id.0)));
    };
    rec.sources.retain(|s| sk.entities.contains_key(s));
    if rec.sources.is_empty() {
        sk.patterns.shift_remove(&id);
        return Ok(Edit::new(sk, *tol).finish());
    }
    let sel = select(sk, &rec.sources)?;
    let wanted = rec.layout.indices();
    let mut ed = Edit::new(sk, *tol);
    let mut kept = Vec::new();
    for inst in std::mem::take(&mut rec.instances) {
        if wanted.contains(&inst.index) {
            kept.push(inst);
        } else {
            remove_copies(&mut ed, &inst);
        }
    }
    let mut instances = Vec::with_capacity(wanted.len());
    for idx in wanted {
        let old = kept
            .iter()
            .position(|i| i.index == idx)
            .map(|p| kept.remove(p));
        let mut inst = match old {
            Some(i) if i.suppressed => {
                remove_copies(&mut ed, &i);
                PatternInstance {
                    map: Vec::new(),
                    ..i
                }
            }
            Some(i) if !i.map.is_empty() => i,
            _ => {
                let xf = rec.transform(ed.sk, idx).ok_or_else(|| {
                    ModifyError::Invalid(
                        "the direction line or the centre of the pattern is missing".into(),
                    )
                })?;
                let maps = copy_set(&mut ed, &sel, &*xf, &|_| false, false)?;
                PatternInstance {
                    index: idx,
                    map: mapping_of(&maps),
                    suppressed: false,
                }
            }
        };
        inst.map
            .retain(|(s, c)| ed.sk.entities.contains_key(s) && ed.sk.entities.contains_key(c));
        // Every copied point goes where the layout puts it now, so the
        // solver has nothing to pull back (and never drags the source).
        if let Some(xf) = rec.transform(ed.sk, idx) {
            for (s, c) in &inst.map {
                if let (Ok(p), Ok(_)) = (ed.sk.point(*s), ed.sk.point(*c)) {
                    ed.sk.set_point(*c, xf(p));
                }
            }
        }
        // The copies take over their source's shape.
        let lookup: IndexMap<EntityId, EntityId> = inst.map.iter().copied().collect();
        for (s, c) in &inst.map {
            let (Some(src), Some(now)) = (ed.sk.entities.get(s), ed.sk.entities.get(c)) else {
                continue;
            };
            if matches!(src, Entity::Point { .. }) {
                continue;
            }
            if let Some(shape) = mapped_entity(src, &|p| lookup.get(&p).copied())
                && &shape != now
            {
                ed.sk.entities.insert(*c, shape);
                ed.modified.push(*c);
            }
            let flag = ed.sk.is_construction(*s);
            ed.sk.set_construction(*c, flag);
        }
        instances.push(inst);
    }
    rec.instances = instances;
    ed.sk.patterns.insert(id, rec);
    Ok(ed.finish())
}

/// Deletes the copies of an instance (curves first, then the points left).
fn remove_copies(ed: &mut Edit, inst: &PatternInstance) {
    for curves in [true, false] {
        for (_, c) in &inst.map {
            if ed.sk.entities.contains_key(c) && ed.sk.is_curve(*c) == curves {
                ed.remove_curve(*c);
            }
        }
    }
}

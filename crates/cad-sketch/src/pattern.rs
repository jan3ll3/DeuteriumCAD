//! Associative sketch patterns (rectangular and circular pattern
//! constraints).
//!
//! A pattern is stored as its definition ([`SketchPattern`]): the source
//! entities, the layout (directions, quantities and distances, or a centre,
//! quantity and angle) and the instances it made, each with the map from
//! source entity to copy. The solver ties every copied point to its source
//! point by the instance's translation or rotation (and the radius of every
//! copied circle or ellipse to its source's), so the copies follow the
//! source and the layout and add no degree of freedom. Changing the
//! quantity regenerates the instances ([`crate::modify::sync_pattern`]):
//! missing ones are copied from the source, surplus ones are deleted, and
//! suppressed ones are left out. Deleting a copy suppresses its instance;
//! deleting the whole source deletes the pattern (the copies stay as free
//! geometry).

use crate::entity::{Entity, EntityId, Sketch};
use cad_math::{Point2, Vec2};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

/// Identifier of a pattern in its sketch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PatternId(pub u32);

/// A direction of a rectangular pattern.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum PatternDir {
    /// A fixed unit direction.
    Fixed(Vec2),
    /// Along a sketch line (from its start to its end; the other way when
    /// `flip`): the pattern turns with the line.
    Line {
        /// The line.
        line: EntityId,
        /// Reversed.
        flip: bool,
    },
    /// Perpendicular to a sketch line (on its left; the right when `flip`),
    /// The default second direction when the first is a line.
    Across {
        /// The line.
        line: EntityId,
        /// Reversed.
        flip: bool,
    },
}

impl PatternDir {
    /// The unit direction in the current geometry of `sk`.
    pub fn unit(&self, sk: &Sketch) -> Option<Vec2> {
        let along = |line: &EntityId, flip: bool| {
            let (a, b) = sk.endpoints(*line)?;
            let d = (sk.point(b).ok()? - sk.point(a).ok()?).try_normalize()?;
            Some(if flip { -d } else { d })
        };
        match self {
            PatternDir::Fixed(u) => u.try_normalize(),
            PatternDir::Line { line, flip } => along(line, *flip),
            PatternDir::Across { line, flip } => along(line, *flip).map(|d| d.perp()),
        }
    }

    /// The line the direction follows, if any.
    pub fn line(&self) -> Option<EntityId> {
        match self {
            PatternDir::Fixed(_) => None,
            PatternDir::Line { line, .. } | PatternDir::Across { line, .. } => Some(*line),
        }
    }
}

/// One direction of a rectangular pattern.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PatternAxis {
    /// The direction.
    pub dir: PatternDir,
    /// Instances along it, the original included (1: the direction is
    /// unused).
    pub quantity: usize,
    /// Distance: the spacing of neighbouring instances, or with
    /// `extent` the distance from the first instance to the last. Negative
    /// goes the other way.
    pub distance: f64,
    /// `distance` is the extent rather than the spacing.
    pub extent: bool,
    /// The instances spread on both sides of the original (the
    /// Symmetric direction type).
    pub symmetric: bool,
}

impl PatternAxis {
    /// An unused direction (one instance).
    pub fn unused(dir: PatternDir) -> Self {
        PatternAxis {
            dir,
            quantity: 1,
            distance: 0.0,
            extent: false,
            symmetric: false,
        }
    }

    /// The distance between neighbouring instances.
    pub fn step(&self) -> f64 {
        if self.extent {
            if self.quantity > 1 {
                self.distance / (self.quantity - 1) as f64
            } else {
                0.0
            }
        } else {
            self.distance
        }
    }

    /// The instance indices along the direction (0 is the original).
    pub fn range(&self) -> std::ops::RangeInclusive<i32> {
        centred(self.quantity, self.symmetric)
    }
}

/// `quantity` indices: `0..quantity`, or centred on 0 when `symmetric`
/// (one more on the positive side for an even quantity).
fn centred(quantity: usize, symmetric: bool) -> std::ops::RangeInclusive<i32> {
    let q = quantity.max(1) as i32;
    let lo = if symmetric { -((q - 1) / 2) } else { 0 };
    lo..=lo + q - 1
}

/// The centre of a circular pattern.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum PatternCenter {
    /// A point of the sketch (the Center Point): the pattern moves
    /// with it.
    Point(EntityId),
    /// A fixed position.
    Fixed(Point2),
}

impl PatternCenter {
    /// Where the centre is in the current geometry of `sk`.
    pub fn position(&self, sk: &Sketch) -> Option<Point2> {
        match self {
            PatternCenter::Point(p) => sk.point(*p).ok(),
            PatternCenter::Fixed(c) => Some(*c),
        }
    }
}

/// How the instances of a pattern are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum PatternLayout {
    /// Copies in one or two directions.
    Rectangular {
        /// The first and the second direction.
        axes: [PatternAxis; 2],
    },
    /// Copies turned about a centre.
    Circular {
        /// The centre.
        center: PatternCenter,
        /// Instances, the original included.
        quantity: usize,
        /// Total Angle in radians: a full turn spreads the
        /// instances evenly round the circle, less is the angle between the
        /// first and the last (symmetric: spread on both sides of the
        /// original). Negative turns clockwise.
        angle: f64,
        /// Spread on both sides of the original (Angular Spacing Symmetric).
        symmetric: bool,
    },
}

impl PatternLayout {
    /// Every instance index but the original's, in order: along the first
    /// direction first, row by row; round the centre for a circular one.
    pub fn indices(&self) -> Vec<[i32; 2]> {
        let mut out = Vec::new();
        match self {
            PatternLayout::Rectangular { axes } => {
                for j in axes[1].range() {
                    for i in axes[0].range() {
                        if (i, j) != (0, 0) {
                            out.push([i, j]);
                        }
                    }
                }
            }
            PatternLayout::Circular {
                quantity,
                symmetric,
                ..
            } => {
                for k in centred(*quantity, *symmetric) {
                    if k != 0 {
                        out.push([k, 0]);
                    }
                }
            }
        }
        out
    }

    /// The angle between neighbouring instances of a circular pattern.
    pub fn angle_step(&self) -> f64 {
        match *self {
            PatternLayout::Circular {
                quantity,
                angle,
                symmetric,
                ..
            } => {
                let full = !symmetric && ((angle.abs() - TAU).abs() <= 1e-9);
                if full {
                    angle / quantity.max(1) as f64
                } else if quantity > 1 {
                    angle / (quantity - 1) as f64
                } else {
                    0.0
                }
            }
            PatternLayout::Rectangular { .. } => 0.0,
        }
    }

    /// The number of instances, the original included.
    pub fn count(&self) -> usize {
        self.indices().len() + 1
    }
}

/// A value of a pattern that an expression can drive (they become
/// model parameters).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PatternValue {
    /// The quantity of a direction (0 or 1) of a rectangular pattern, or of
    /// a circular pattern (0).
    Quantity(u8),
    /// The distance of a direction of a rectangular pattern (millimetres).
    Distance(u8),
    /// The total angle of a circular pattern (radians).
    Angle,
}

impl PatternValue {
    /// Is it a count (a plain number), a length or an angle?
    pub fn is_count(self) -> bool {
        matches!(self, PatternValue::Quantity(_))
    }

    /// The value in `layout` (a count as a number).
    pub fn get(self, layout: &PatternLayout) -> Option<f64> {
        match (self, layout) {
            (PatternValue::Quantity(i), PatternLayout::Rectangular { axes }) => {
                axes.get(i as usize).map(|a| a.quantity as f64)
            }
            (PatternValue::Distance(i), PatternLayout::Rectangular { axes }) => {
                axes.get(i as usize).map(|a| a.distance)
            }
            (PatternValue::Quantity(0), PatternLayout::Circular { quantity, .. }) => {
                Some(*quantity as f64)
            }
            (PatternValue::Angle, PatternLayout::Circular { angle, .. }) => Some(*angle),
            _ => None,
        }
    }

    /// Sets the value in `layout`; an error says why it cannot be.
    pub fn set(self, layout: &mut PatternLayout, v: f64) -> Result<(), String> {
        if !v.is_finite() {
            return Err("the value is not a number".into());
        }
        let count = || -> Result<usize, String> {
            if !(1.0..=5000.0).contains(&v) {
                Err(format!("a quantity of {v} is out of range (1 to 5000)"))
            } else {
                Ok(v.round() as usize)
            }
        };
        match (self, layout) {
            (PatternValue::Quantity(i), PatternLayout::Rectangular { axes }) if i < 2 => {
                let other = axes[1 - i as usize].quantity;
                let n = count()?;
                if n * other < 2 {
                    return Err("a pattern needs at least two instances".into());
                }
                axes[i as usize].quantity = n;
            }
            (PatternValue::Distance(i), PatternLayout::Rectangular { axes }) if i < 2 => {
                if v == 0.0 && axes[i as usize].quantity > 1 {
                    return Err("the pattern distance must be non-zero".into());
                }
                axes[i as usize].distance = v;
            }
            (PatternValue::Quantity(0), PatternLayout::Circular { quantity, .. }) => {
                let n = count()?;
                if n < 2 {
                    return Err("a pattern needs at least two instances".into());
                }
                *quantity = n;
            }
            (PatternValue::Angle, PatternLayout::Circular { angle, .. }) => {
                if v == 0.0 {
                    return Err("the pattern angle must be non-zero".into());
                }
                *angle = v;
            }
            _ => return Err("the pattern has no such value".into()),
        }
        Ok(())
    }
}

/// One instance of a pattern.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PatternInstance {
    /// Position in the pattern (`[i, j]` along the two directions, `[k, 0]`
    /// round the centre; `[0, 0]` is the original, which has no instance).
    pub index: [i32; 2],
    /// Source entity (curve or point) to its copy.
    pub map: Vec<(EntityId, EntityId)>,
    /// Suppressed: the instance has no geometry (the instance
    /// checkboxes; a deleted copy suppresses its instance).
    pub suppressed: bool,
}

/// A pattern of a sketch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SketchPattern {
    /// The layout.
    pub layout: PatternLayout,
    /// The patterned entities (curves and loose points), as selected.
    pub sources: Vec<EntityId>,
    /// The instances, in the order of [`PatternLayout::indices`].
    pub instances: Vec<PatternInstance>,
}

impl SketchPattern {
    /// Where instance `index` takes a point, in the current geometry of
    /// `sk` (`None` when a direction line or the centre is gone).
    pub fn transform(&self, sk: &Sketch, index: [i32; 2]) -> Option<Box<dyn Fn(Point2) -> Point2>> {
        match self.layout {
            PatternLayout::Rectangular { axes } => {
                let mut off = Vec2::ZERO;
                for (a, i) in axes.iter().zip(index) {
                    if i != 0 {
                        off += a.dir.unit(sk)? * (a.step() * i as f64);
                    }
                }
                Some(Box::new(move |p| p + off))
            }
            PatternLayout::Circular { center, .. } => {
                let c = center.position(sk)?;
                let rot = Vec2::from_angle(self.layout.angle_step() * index[0] as f64);
                Some(Box::new(move |p| c + (p - c).rotate(rot)))
            }
        }
    }

    /// The copies of every instance.
    pub fn copies(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.instances
            .iter()
            .flat_map(|i| i.map.iter().map(|(_, c)| *c))
    }

    /// Every entity the pattern depends on besides its copies: the sources
    /// and the direction lines or the centre point.
    pub fn references(&self) -> Vec<EntityId> {
        let mut r = self.sources.clone();
        match self.layout {
            PatternLayout::Rectangular { axes } => {
                r.extend(axes.iter().filter_map(|a| a.dir.line()))
            }
            PatternLayout::Circular {
                center: PatternCenter::Point(p),
                ..
            } => r.push(p),
            PatternLayout::Circular { .. } => {}
        }
        r
    }
}

impl Sketch {
    /// Adds a pattern record (its instances already made).
    pub fn add_pattern(&mut self, pattern: SketchPattern) -> PatternId {
        let id = PatternId(self.next_pattern);
        self.next_pattern += 1;
        self.patterns.insert(id, pattern);
        id
    }

    /// The pattern that made entity `id` (a copy) or patterns it (a
    /// source).
    pub fn pattern_of(&self, id: EntityId) -> Option<PatternId> {
        self.patterns.iter().find_map(|(pid, p)| {
            (p.sources.contains(&id) || p.copies().any(|c| c == id)).then_some(*pid)
        })
    }

    /// Forgets the references of the patterns to the entities in `gone`.
    /// A copy that went suppresses its instance once nothing of it is left;
    /// a pattern whose sources, direction line or centre went is dropped.
    /// Returns the copies of the sources that went (they go too).
    pub(crate) fn drop_patterns_using(&mut self, gone: &[EntityId]) -> Vec<EntityId> {
        let mut orphans = Vec::new();
        let mut dead = Vec::new();
        for (pid, p) in self.patterns.iter_mut() {
            let lost_link = match p.layout {
                PatternLayout::Rectangular { axes } => axes
                    .iter()
                    .filter_map(|a| a.dir.line())
                    .any(|l| gone.contains(&l)),
                PatternLayout::Circular {
                    center: PatternCenter::Point(c),
                    ..
                } => gone.contains(&c),
                PatternLayout::Circular { .. } => false,
            };
            p.sources.retain(|s| !gone.contains(s));
            for inst in &mut p.instances {
                let had = !inst.map.is_empty();
                for (s, c) in &inst.map {
                    if gone.contains(s) && !gone.contains(c) {
                        orphans.push(*c);
                    }
                }
                inst.map
                    .retain(|(s, c)| !gone.contains(s) && !gone.contains(c));
                if had && inst.map.is_empty() {
                    inst.suppressed = true;
                }
            }
            if p.sources.is_empty() || lost_link {
                dead.push(*pid);
            }
        }
        for pid in dead {
            self.patterns.shift_remove(&pid);
        }
        orphans
    }

    /// The equations of the patterns, as `(copy, source, instance
    /// transform)` triples of points and `(copy, source)` pairs of circles
    /// and ellipses whose radius (minor axis) is shared. Only instances
    /// that are not suppressed count.
    pub(crate) fn pattern_links(&self) -> Vec<PatternLink> {
        let mut out = Vec::new();
        for p in self.patterns.values() {
            for inst in &p.instances {
                if inst.suppressed {
                    continue;
                }
                for &(s, c) in &inst.map {
                    match (self.entities.get(&s), self.entities.get(&c)) {
                        (Some(Entity::Point { .. }), Some(Entity::Point { .. })) => {
                            out.push(PatternLink::Point {
                                source: s,
                                copy: c,
                                layout: p.layout,
                                index: inst.index,
                            });
                        }
                        (Some(Entity::Circle { .. }), Some(Entity::Circle { .. }))
                        | (Some(Entity::Ellipse { .. }), Some(Entity::Ellipse { .. })) => {
                            out.push(PatternLink::Size { source: s, copy: c })
                        }
                        _ => {}
                    }
                }
            }
        }
        out
    }
}

/// What the solver ties together for a pattern.
#[derive(Clone, Copy, Debug)]
pub(crate) enum PatternLink {
    /// The copy of a point sits where its instance takes the source point.
    Point {
        source: EntityId,
        copy: EntityId,
        layout: PatternLayout,
        index: [i32; 2],
    },
    /// A copied circle or ellipse keeps its source's radius (minor axis).
    Size { source: EntityId, copy: EntityId },
}

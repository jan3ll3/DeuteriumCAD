//! Cut, copy and paste of sketch geometry: [`Fragment::copy_from`] takes
//! entities out of a sketch, [`Fragment::paste_into`] puts them into a sketch
//! (the same one or another).
//!
//! A fragment is a small sketch of its own: the copied curves with their own
//! points, construction flags and the constraints and dimensions among them
//! (those that reach geometry outside the selection stay behind, and so do
//! fix constraints: pasted geometry is free to move). It is made and pasted
//! with the machinery of Move/Copy and the patterns, so a pasted copy is
//! exactly what `sketch.move` with `copy` makes: new points, shared corners
//! kept shared, every kind of curve, constraints and dimensions repeated with
//! their values. The fragment serialises with serde; its ids are its own and
//! the tables [`Fragment::sources`] and [`Fragment::constraint_sources`] say
//! where each came from.

use super::copy::{Maps, copied_ids, copy_set_from, select};
use super::transform::{Turn, copy_constraints};
use super::{Edit, ModifyError, ModifyReport, ModifyResult};
use crate::constraint::{Constraint, ConstraintId};
use crate::entity::{Entity, EntityId, Sketch};
use crate::text::TextId;
use cad_math::{Point2, Tolerance, Vec2};
use serde::{Deserialize, Serialize};

/// Sketch geometry taken out of a sketch: the clipboard's contents.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fragment {
    /// The copied geometry and the constraints among it, with ids of their
    /// own (the projected origin point is never part of it).
    pub sketch: Sketch,
    /// `(entity of the fragment, entity it was copied from)`, for the
    /// curves and for every point.
    pub sources: Vec<(EntityId, EntityId)>,
    /// `(constraint of the fragment, constraint it was copied from)`.
    pub constraint_sources: Vec<(ConstraintId, ConstraintId)>,
    /// Remarks made while copying (fix constraints that were left behind).
    #[serde(default)]
    pub notes: Vec<String>,
    /// `(text of the fragment, text it was copied from)`: the texts whose
    /// frame or path was copied come along (they are in `sketch.texts`).
    #[serde(default)]
    pub text_sources: Vec<(TextId, TextId)>,
}

/// What a fragment holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FragmentCounts {
    /// Points that belong to no curve.
    pub points: usize,
    /// Lines.
    pub lines: usize,
    /// Circles.
    pub circles: usize,
    /// Arcs.
    pub arcs: usize,
    /// Ellipses.
    pub ellipses: usize,
    /// Splines.
    pub splines: usize,
    /// Conics.
    pub conics: usize,
    /// Entities (curves and loose points) that are construction geometry.
    pub construction: usize,
    /// Texts.
    pub texts: usize,
    /// Constraints, dimensions included.
    pub constraints: usize,
    /// Dimensions (driving and driven).
    pub dimensions: usize,
}

impl FragmentCounts {
    /// Curves and loose points: the objects a user sees.
    pub fn entities(&self) -> usize {
        self.points + self.lines + self.circles + self.arcs + self.ellipses + self.splines
    }
}

/// Result of [`Fragment::paste_into`].
#[derive(Clone, Debug, PartialEq)]
pub struct PasteResult {
    /// The new curves and loose points, in the order of the fragment.
    pub copies: Vec<EntityId>,
    /// `(entity of the fragment, new entity)` for every pasted entity, the
    /// points of the curves included.
    pub mapping: Vec<(EntityId, EntityId)>,
    /// `(constraint of the fragment, new constraint)` for every pasted
    /// constraint, dimensions included.
    pub constraint_mapping: Vec<(ConstraintId, ConstraintId)>,
    /// Everything that changed.
    pub report: ModifyReport,
}

/// `(source, copy)` for every copied entity. (`mapping_of` leaves out the
/// pairs whose two ids are equal, which for copies within one sketch are the
/// points that were reused; ids of two sketches can be equal by chance.)
fn every_pair(maps: &Maps) -> Vec<(EntityId, EntityId)> {
    maps.curves
        .iter()
        .chain(maps.points.iter())
        .map(|(from, copy)| (*from, *copy))
        .collect()
}

impl Fragment {
    /// Copies entities out of a sketch. `entities` are curves and points; the
    /// points of the curves come with them, and so do the constraints and
    /// dimensions that relate only copied entities. Reference geometry
    /// (projected edges) is copied as ordinary geometry; the origin point
    /// cannot be copied.
    pub fn copy_from(
        sk: &Sketch,
        entities: &[EntityId],
        tol: &Tolerance,
    ) -> ModifyResult<Fragment> {
        let ids: Vec<EntityId> = entities
            .iter()
            .copied()
            .filter(|e| *e != Sketch::ORIGIN)
            .collect();
        if ids.is_empty() {
            return Err(ModifyError::Invalid(if entities.is_empty() {
                "no entities to copy".into()
            } else {
                "the origin point cannot be copied".into()
            }));
        }
        let sel = select(sk, &ids)?;
        let source: Vec<(ConstraintId, Constraint)> = sk
            .constraints
            .iter()
            .map(|(id, c)| (*id, c.clone()))
            .collect();
        let mut piece = Sketch::new();
        let mut ed = Edit::new(&mut piece, *tol);
        let maps = copy_set_from(&mut ed, Some(sk), &sel, &|p| p, &|_| false, false)?;
        let constraint_mapping = copy_constraints(&mut ed, &maps, &source, Turn::None);
        let notes = std::mem::take(&mut ed.notes);
        let mut text_sources: Vec<(TextId, TextId)> = std::mem::take(&mut ed.copied_texts)
            .into_iter()
            .map(|(from, copy)| (copy, from))
            .collect();
        text_sources.sort();
        let mut sources: Vec<(EntityId, EntityId)> = every_pair(&maps)
            .into_iter()
            .map(|(from, copy)| (copy, from))
            .collect();
        sources.sort();
        let mut constraint_sources: Vec<(ConstraintId, ConstraintId)> = constraint_mapping
            .into_iter()
            .map(|(from, copy)| (copy, from))
            .collect();
        constraint_sources.sort();
        Ok(Fragment {
            sketch: piece,
            sources,
            constraint_sources,
            notes,
            text_sources,
        })
    }

    /// The curves and the loose points: what a user would call the copied
    /// objects, curves first.
    pub fn top_level(&self) -> Vec<EntityId> {
        let ids: Vec<EntityId> = self.sketch.entities.keys().copied().collect();
        match select(&self.sketch, &ids) {
            Ok(sel) => sel.curves.into_iter().chain(sel.loose_points).collect(),
            Err(_) => Vec::new(),
        }
    }

    /// Is there nothing in the fragment?
    pub fn is_empty(&self) -> bool {
        self.sketch.entities.is_empty()
    }

    /// How many of each kind of thing the fragment holds.
    pub fn counts(&self) -> FragmentCounts {
        let sk = &self.sketch;
        let mut n = FragmentCounts::default();
        for id in self.top_level() {
            match sk.entities.get(&id) {
                Some(Entity::Point { .. }) => n.points += 1,
                Some(Entity::Line { .. }) => n.lines += 1,
                Some(Entity::Circle { .. }) => n.circles += 1,
                Some(Entity::Arc { .. }) => n.arcs += 1,
                Some(Entity::Ellipse { .. }) => n.ellipses += 1,
                Some(Entity::Spline { .. }) => n.splines += 1,
                Some(Entity::Conic { .. }) => n.conics += 1,
                None => {}
            }
            if sk.is_construction(id) {
                n.construction += 1;
            }
        }
        n.texts = sk.texts.len();
        n.constraints = sk.constraints.len();
        n.dimensions = sk
            .constraints
            .values()
            .filter(|c| c.kind.is_dimension())
            .count();
        n
    }

    /// The middle of the bounding box of the geometry (`None` for an empty
    /// or degenerate fragment). Pasting "at" a position puts this point
    /// there.
    pub fn center(&self) -> Option<Point2> {
        let b = self.sketch.bbox();
        let c = b.center();
        (!b.is_empty() && c.is_finite()).then_some(c)
    }

    /// Size of the bounding box of the geometry (width and height).
    pub fn size(&self) -> Option<Vec2> {
        let b = self.sketch.bbox();
        let s = b.max - b.min;
        (!b.is_empty() && s.is_finite()).then_some(s)
    }

    /// The `(min, max)` corners of the bounding box of the geometry.
    pub fn bounds(&self) -> Option<(Point2, Point2)> {
        let b = self.sketch.bbox();
        (!b.is_empty() && b.min.is_finite() && b.max.is_finite()).then_some((b.min, b.max))
    }

    /// Puts a copy of the fragment into a sketch, moved by `offset`. The new
    /// entities have points of their own, are not tied to anything in the
    /// sketch, and carry the fragment's constraints and dimensions (never a
    /// fix constraint). A failed paste leaves the sketch as it was.
    pub fn paste_into(
        &self,
        sk: &mut Sketch,
        offset: Vec2,
        tol: &Tolerance,
    ) -> ModifyResult<PasteResult> {
        if !offset.is_finite() {
            return Err(ModifyError::Invalid(
                "the paste offset must be finite".into(),
            ));
        }
        let ids: Vec<EntityId> = self.sketch.entities.keys().copied().collect();
        if ids.is_empty() {
            return Err(ModifyError::Invalid(
                "the clipboard holds no geometry".into(),
            ));
        }
        let sel = select(&self.sketch, &ids)?;
        let source: Vec<(ConstraintId, Constraint)> = self
            .sketch
            .constraints
            .iter()
            .map(|(id, c)| (*id, c.clone()))
            .collect();
        let mut work = sk.clone();
        let mut ed = Edit::new(&mut work, *tol);
        let xf = move |p: Point2| p + offset;
        let maps = copy_set_from(&mut ed, Some(&self.sketch), &sel, &xf, &|_| false, false)?;
        let constraint_mapping = copy_constraints(&mut ed, &maps, &source, Turn::None);
        let copies = copied_ids(&maps, &sel);
        let mapping = every_pair(&maps);
        let report = ed.finish();
        *sk = work;
        Ok(PasteResult {
            copies,
            mapping,
            constraint_mapping,
            report,
        })
    }
}

#[cfg(test)]
mod tests;

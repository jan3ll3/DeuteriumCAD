//! Colours of sketch geometry by its state, as they are drawn
//! (`docs/behaviour/sketch.md` 1.9):
//!
//! - a curve that can still move is drawn in the normal sketch colour, one
//!   whose position and size are fully determined in the dark
//!   [`SKETCH_FIXED`] (in the sketch being edited; the others keep the
//!   normal colour, which reads on the dark viewport); the state is per
//!   entity, from the solver's `under_constrained` list, not from the
//!   whole sketch;
//! - geometry pinned by a Fix constraint is green;
//! - projected and included geometry (and the projected origin point) is
//!   purple, and yellow when its source was lost (the sketch feature's
//!   warning "projection of entity N lost");
//! - construction geometry keeps its orange (and is dashed by the caller);
//! - points: a free end point of a curve shows as a white dot, an end point
//!   that is shared with another curve or held by constraints shows nothing;
//!   centres and lone points always show, in the colour of their state;
//!   spline points are grey.
//!
//! Selection and hover colours are applied by the caller on top. The
//! module re-exports the application's palette ([`crate::app::colors`]), so
//! `colors::X` in the sketcher names either.

pub use crate::app::colors::*;
use cad_doc::{SketchFeature, SolvedSketch};
use cad_sketch::{ConstraintKind, Entity, EntityId, Sketch, SolveStatus};
use egui::Color32;
use std::collections::{HashMap, HashSet};

/// Geometry pinned by a Fix constraint.
pub const FIXED: Color32 = Color32::from_rgb(90, 205, 110);
/// Projected or included (linked) geometry.
pub const PROJECTED: Color32 = Color32::from_rgb(185, 140, 255);
/// Projected geometry whose source is gone.
pub const LOST: Color32 = Color32::from_rgb(245, 210, 55);
/// A free end point, centre or lone point.
pub const FREE_POINT: Color32 = Color32::WHITE;
/// The points a spline is built on.
pub const SPLINE_POINT: Color32 = Color32::from_gray(150);

/// What decides the colour of an entity, in order of precedence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Projected geometry whose source was lost (yellow).
    Lost,
    /// Projected or included geometry, or the origin point (purple).
    Projected,
    /// Pinned by a Fix constraint (green).
    Fixed,
    /// Construction geometry (orange).
    Construction,
    /// Fully constrained: it can no longer move (dark).
    Constrained,
    /// It can still move (the normal sketch colour).
    Free,
}

impl State {
    /// The colour of a curve in this state.
    pub fn color(self) -> Color32 {
        match self {
            State::Lost => LOST,
            State::Projected => PROJECTED,
            State::Fixed => FIXED,
            State::Construction => CONSTRUCTION,
            State::Constrained => SKETCH_FIXED,
            State::Free => SKETCH,
        }
    }
}

/// What a point is to the curves of its sketch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Role {
    /// No curve uses it.
    Lone,
    /// A point a spline is built on, not one of its ends.
    SplinePoint,
    /// The centre of a circle, arc or ellipse, or an ellipse's major-axis
    /// point.
    Center,
    /// An end of a line, arc or spline.
    End,
}

/// The entities whose projection the sketch feature reported lost (or
/// whose projected kind changed, so they no longer follow their source),
/// from its regeneration messages.
pub fn lost_projections(messages: &[String]) -> Vec<EntityId> {
    messages
        .iter()
        .filter_map(|m| {
            let rest = m.strip_prefix("projection of entity ").or_else(|| {
                m.strip_prefix("projected entity ")
                    .filter(|r| r.contains("changed its kind"))
            })?;
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok().map(EntityId)
        })
        .collect()
}

/// The state of every entity of one solved sketch, worked out once per
/// frame.
#[derive(Clone, Debug, Default)]
pub struct SketchStates {
    /// The solve succeeded, so the per-entity constrained state means
    /// something.
    solved: bool,
    /// Entities that can still move, sorted.
    under: Vec<EntityId>,
    /// Entities with a Fix constraint of their own.
    fixed: HashSet<EntityId>,
    /// Projected entities (curves and their points) whose source is gone.
    lost: HashSet<EntityId>,
    /// How many curves use each point, and as what.
    uses: HashMap<EntityId, (usize, Role)>,
    /// Points joined to another point by a coincident constraint.
    coincident: HashSet<EntityId>,
}

impl SketchStates {
    /// The states of `solved`'s entities; `feature` (the sketch definition)
    /// and `messages` (its regeneration messages) name the lost projections.
    pub fn new(
        solved: &SolvedSketch,
        feature: Option<&SketchFeature>,
        messages: &[String],
    ) -> Self {
        let sk = &solved.sketch;
        let mut st = SketchStates {
            solved: solved.solve.status == SolveStatus::Ok,
            under: solved.solve.under_constrained.clone(),
            ..Default::default()
        };
        st.under.sort();
        for c in sk.constraints.values().filter(|c| !c.suppressed) {
            match c.kind {
                // A fixed curve pins its points too.
                ConstraintKind::Fix(e) => {
                    st.fixed.insert(e);
                    if let Some(curve) = sk.entities.get(&e) {
                        st.fixed.extend(curve.points());
                    }
                }
                ConstraintKind::Coincident(a, b) if a != b => {
                    st.coincident.insert(a);
                    st.coincident.insert(b);
                }
                _ => {}
            }
        }
        let lost = lost_projections(messages);
        for e in &lost {
            st.lost.insert(*e);
            if let Some(p) = feature.and_then(|f| f.projections.iter().find(|p| p.entity == *e)) {
                st.lost.extend(p.points.iter().copied());
            }
        }
        let mut used = |p: EntityId, role: Role| {
            let e = st.uses.entry(p).or_insert((0, role));
            e.0 += 1;
            e.1 = e.1.max(role);
        };
        for e in sk.entities.values() {
            match e {
                Entity::Point { .. } => {}
                Entity::Line { start, end } => {
                    used(*start, Role::End);
                    used(*end, Role::End);
                }
                Entity::Circle { center, .. } => used(*center, Role::Center),
                Entity::Arc { center, start, end } => {
                    used(*center, Role::Center);
                    used(*start, Role::End);
                    used(*end, Role::End);
                }
                Entity::Ellipse { center, major, .. } => {
                    used(*center, Role::Center);
                    used(*major, Role::Center);
                }
                Entity::Spline { points, .. } => {
                    let last = points.len().saturating_sub(1);
                    for (i, p) in points.iter().enumerate() {
                        let end = i == 0 || i == last;
                        used(*p, if end { Role::End } else { Role::SplinePoint });
                    }
                }
                Entity::Conic {
                    start, end, apex, ..
                } => {
                    used(*start, Role::End);
                    used(*end, Role::End);
                    used(*apex, Role::SplinePoint);
                }
            }
        }
        st
    }

    /// The state of entity `id` of `sk` (the sketch the states were made
    /// for).
    pub fn state(&self, sk: &Sketch, id: EntityId) -> State {
        if self.lost.contains(&id) {
            State::Lost
        } else if sk.is_reference(id) {
            State::Projected
        } else if self.fixed.contains(&id) {
            State::Fixed
        } else if sk.is_construction(id) || sk.is_centerline(id) {
            // Centerlines are orange like construction (drawn dash-dot).
            State::Construction
        } else if self.solved && self.under.binary_search(&id).is_err() {
            State::Constrained
        } else {
            State::Free
        }
    }

    /// The colour of curve `id` of `sk`. In a sketch that is not being
    /// edited (`active` false: the dimmed sketches in sketch mode, every
    /// sketch in model mode) fully constrained geometry keeps the normal
    /// colour, which reads on the dark viewport; the other states show as
    /// in the active sketch.
    pub fn curve_color(&self, sk: &Sketch, id: EntityId, active: bool) -> Color32 {
        match self.state(sk, id) {
            State::Constrained if !active => State::Free.color(),
            s => s.color(),
        }
    }

    /// Is the point shared with another curve or joined to another point?
    fn shared(&self, p: EntityId) -> bool {
        self.coincident.contains(&p) || self.uses.get(&p).is_some_and(|(n, _)| *n > 1)
    }

    /// The marker of point `id`, or `None` when it shows no marker. With
    /// `show_points` off only lone points (those no curve uses) show, as
    /// Show Points does.
    pub fn point_marker(&self, sk: &Sketch, id: EntityId, show_points: bool) -> Option<Color32> {
        let role = self.uses.get(&id).map_or(Role::Lone, |(_, r)| *r);
        if !show_points && role != Role::Lone {
            return None;
        }
        let state = self.state(sk, id);
        match state {
            State::Lost | State::Projected | State::Fixed => return Some(state.color()),
            _ => {}
        }
        match role {
            Role::End => (state != State::Constrained && !self.shared(id)).then_some(FREE_POINT),
            Role::SplinePoint => Some(SPLINE_POINT),
            Role::Center | Role::Lone => Some(match state {
                State::Free => FREE_POINT,
                other => other.color(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_math::Vec2;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    #[test]
    fn lost_projections_are_read_from_the_messages() {
        let m = vec![
            "projection of entity 12 lost: projected edge lost (no geometric hint)".to_string(),
            "projected entity 7 changed its kind; its last geometry was kept".to_string(),
            "projected edge re-resolved from its geometric hint".to_string(),
            "dimension 3 no longer exists".to_string(),
        ];
        assert_eq!(lost_projections(&m), vec![EntityId(12), EntityId(7)]);
        assert!(lost_projections(&[]).is_empty());
    }

    /// A solved sketch the way regeneration makes one.
    fn solved(mut sketch: Sketch) -> SolvedSketch {
        let solve = cad_sketch::solve(&mut sketch);
        SolvedSketch {
            sketch,
            frame: cad_doc::regen::world_plane(0),
            profiles: Default::default(),
            solve,
        }
    }

    #[test]
    fn states_follow_the_solver_per_entity() {
        let mut sk = Sketch::with_origin();
        // Fully constrained: from the origin, horizontal, 20 long.
        let a = sk.add_line(v(0.0, 0.0), v(20.0, 0.0));
        let (a0, a1) = sk.endpoints(a).unwrap();
        sk.add_constraint(ConstraintKind::Coincident(a0, Sketch::ORIGIN));
        sk.add_constraint(ConstraintKind::Horizontal(a));
        sk.add_constraint(ConstraintKind::Length(a, 20.0));
        // Free, continuing from the first line's end.
        let b = sk.add_line(v(20.0, 0.0), v(30.0, 10.0));
        let (b0, b1) = sk.endpoints(b).unwrap();
        sk.add_constraint(ConstraintKind::Coincident(b0, a1));
        // Fixed and construction.
        let c = sk.add_circle(v(50.0, 0.0), 5.0);
        sk.add_constraint(ConstraintKind::Fix(c));
        let d = sk.add_line(v(0.0, 30.0), v(10.0, 30.0));
        sk.set_construction(d, true);
        let lone = sk.add_point(v(-10.0, -10.0));
        let s = solved(sk);
        let st = SketchStates::new(&s, None, &[]);
        let sk = &s.sketch;
        assert_eq!(st.state(sk, a), State::Constrained);
        assert_eq!(st.state(sk, b), State::Free, "the rest stays free");
        assert_eq!(st.state(sk, c), State::Fixed);
        assert_eq!(st.state(sk, d), State::Construction);
        assert_eq!(st.state(sk, Sketch::ORIGIN), State::Projected);
        assert_eq!(State::Constrained.color(), SKETCH_FIXED);
        assert_eq!(State::Free.color(), SKETCH);
        // Dark only in the sketch being edited; the other states everywhere.
        assert_eq!(st.curve_color(sk, a, true), SKETCH_FIXED);
        assert_eq!(st.curve_color(sk, a, false), SKETCH);
        assert_eq!(st.curve_color(sk, c, false), FIXED);
        assert_eq!(st.curve_color(sk, d, false), CONSTRUCTION);
        // Points: the free end shows white, the shared joint and the held
        // ends show nothing, lone points and centres always show.
        assert_eq!(st.point_marker(sk, b1, true), Some(FREE_POINT));
        assert_eq!(st.point_marker(sk, b0, true), None, "shared joint");
        assert_eq!(st.point_marker(sk, a1, true), None, "shared joint");
        assert_eq!(st.point_marker(sk, a0, true), None, "held by the origin");
        assert_eq!(st.point_marker(sk, lone, true), Some(FREE_POINT));
        let centre = sk.center_of(c).unwrap();
        assert_eq!(
            st.state(sk, centre),
            State::Fixed,
            "a fixed circle pins its centre"
        );
        assert_eq!(st.point_marker(sk, centre, true), Some(FIXED));
        assert_eq!(st.point_marker(sk, Sketch::ORIGIN, true), Some(PROJECTED));
        // Show Points off: only the points no curve uses.
        assert_eq!(st.point_marker(sk, b1, false), None);
        assert_eq!(st.point_marker(sk, lone, false), Some(FREE_POINT));
    }

    #[test]
    fn a_failed_solve_shows_nothing_as_constrained() {
        let mut sk = Sketch::with_origin();
        // Held in place by its start, its direction and its length...
        let a = sk.add_line(v(0.0, 0.0), v(20.0, 0.0));
        let (p, q) = sk.endpoints(a).unwrap();
        sk.add_constraint(ConstraintKind::Coincident(p, Sketch::ORIGIN));
        sk.add_constraint(ConstraintKind::Horizontal(a));
        sk.add_constraint(ConstraintKind::Length(a, 20.0));
        let mut s = solved(sk);
        let st = SketchStates::new(&s, None, &[]);
        assert_eq!(st.state(&s.sketch, a), State::Constrained);
        // ...but while the solve fails nothing claims to be.
        s.solve.status = SolveStatus::Conflicting;
        let st = SketchStates::new(&s, None, &[]);
        for e in [a, p, q] {
            assert_eq!(st.state(&s.sketch, e), State::Free, "{e:?}");
        }
        // A fixed line pins its own points.
        let mut sk = Sketch::new();
        let b = sk.add_line(v(0.0, 0.0), v(20.0, 0.0));
        sk.add_constraint(ConstraintKind::Fix(b));
        let s = solved(sk);
        let st = SketchStates::new(&s, None, &[]);
        let (b0, b1) = s.sketch.endpoints(b).unwrap();
        for e in [b, b0, b1] {
            assert_eq!(st.state(&s.sketch, e), State::Fixed, "{e:?}");
        }
        assert_eq!(st.point_marker(&s.sketch, b0, true), Some(FIXED));
    }
}

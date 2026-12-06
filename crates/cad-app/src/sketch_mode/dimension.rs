//! The Sketch Dimension tool and the dimensions on the canvas
//! (`docs/behaviour/sketch.md` §6 and §7.4):
//!
//! - **Picking and placing** (6.1–6.3): the first pick selects a point,
//!   line, circle, arc or ellipse; a pick on another entity makes a
//!   two-entity dimension (point–point or point–line distance, the angle or
//!   the distance between two lines, the radial distance of concentric
//!   circles, distances to circle centres); a click in empty space places
//!   the dimension. Until then it previews at the cursor, which chooses
//!   horizontal / vertical / aligned for two points or a line and the sector
//!   of an angle ([`pending`]). The value box opens after placement
//!   ([`DimEdit`]); a dimension that would over-constrain the sketch asks
//!   whether to make it driven ([`Prompt`]).
//! - **Labels**: a dimension's text sits at an offset from its anchor
//!   ([`cad_sketch::ConstraintKind::label_anchor`]). Placed and dragged
//!   labels are stored in the sketch feature (`sketch.set_dimension
//!   {label}`); the others are laid out automatically ([`auto_label`]).
//! - **Graphics** (6.5, 6.6): extension lines, arrows and the value, `fx:`
//!   in front of a value an expression drives, parentheses around driven
//!   dimensions, the name (`d3 = 40`) on hover or with Show Dimension Names
//!   ([`layout`], [`label_text`]).
//! - **Editing**: click selects a dimension, double-click (or a click with
//!   the Dimension tool) opens its value box, dragging the text moves it,
//!   right-click offers Toggle Driven/Driving, Radius/Diameter and Rename;
//!   with the box open a click on another dimension inserts its name.
//! - **Scale entire sketch at first dimension** (6.7): with the palette
//!   option on, the first dimension of a sketch scales the whole sketch
//!   about the origin to the typed value.
//!
//! The layout and the choice of dimension are pure functions of the sketch
//! and the cursor so they can be tested without egui.

use super::menu::{MenuAction, MenuEntry};
use super::{SketchTool, active_frame, pal, to_screen, unit_per_point, uv_at};
use crate::app::{CadApp, colors};
use crate::sketch_glyphs::{self, Arrow, DimArc};
use crate::sketch_tools::{MAX_TYPED, Shape, inline_definition, left, polar};
use cad_doc::{FeatureId, SketchFeature, Unit};
use cad_geom::TessTol;
use cad_math::{DVec2, Frame, Tolerance, Vec2};
use cad_sketch::{ConstraintId, ConstraintKind, Entity, EntityId, Sketch};
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Stroke, vec2};
use serde_json::{Value, json};
use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};

// ---------------------------------------------------------------------
// State
// ---------------------------------------------------------------------

/// How a linear dimension measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    /// Along the line through the points.
    Aligned,
    /// Along the sketch X axis.
    Horizontal,
    /// Along the sketch Y axis.
    Vertical,
}

impl Orientation {
    /// The `orientation` argument of `sketch.constrain`.
    pub fn arg(self) -> &'static str {
        match self {
            Orientation::Aligned => "aligned",
            Orientation::Horizontal => "horizontal",
            Orientation::Vertical => "vertical",
        }
    }
}

/// Radius or diameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Radial {
    /// Radius.
    Radius,
    /// Diameter.
    Diameter,
}

impl Radial {
    /// The `kind` argument of `sketch.constrain` and `sketch.set_dimension`.
    pub fn arg(self) -> &'static str {
        match self {
            Radial::Radius => "radius",
            Radial::Diameter => "diameter",
        }
    }
}

/// Choices the right-click menu makes while placing, instead of the cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlaceOpts {
    /// Orientation of a linear dimension (`None`: by the cursor).
    pub orientation: Option<Orientation>,
    /// Radius or diameter (`None`: a diameter for circles, a radius for arcs).
    pub radial: Option<Radial>,
}

/// A label dragged with the Select tool.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelDrag {
    /// The dimension.
    pub constraint: ConstraintId,
    /// Label centre minus the pointer at the press (sketch units), so the
    /// text does not jump to the pointer.
    pub grab: Vec2,
    /// Where the label is now (sketch coordinates).
    pub at: Vec2,
    /// The pointer moved since the press.
    pub moved: bool,
}

/// The question when a new dimension would over-constrain the sketch:
/// the dimension was added as driven; OK keeps it, Cancel removes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prompt {
    /// The (driven) dimension.
    pub constraint: ConstraintId,
    /// Undo depth before it was added (Cancel goes back there).
    pub undo_depth: usize,
}

/// The small text input that renames a dimension's parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct Rename {
    /// The dimension.
    pub constraint: ConstraintId,
    /// The name being typed.
    pub text: String,
    /// Screen position.
    pub pos: Pos2,
    /// Needs focus (and its text selected).
    pub fresh: bool,
    /// Why the last name was refused.
    pub error: Option<String>,
}

/// State of the Dimension tool and of the dimensions on the canvas. The
/// first pick is [`super::SketchState::dim_first`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DimState {
    /// Second pick of the Dimension tool.
    pub second: Option<EntityId>,
    /// Choices of the placing menu.
    pub opts: PlaceOpts,
    /// Place the next dimension as a driven one (placing menu).
    pub driven: bool,
    /// Dimension label under the pointer.
    pub hover: Option<ConstraintId>,
    /// Label being dragged.
    pub drag: Option<LabelDrag>,
    /// Over-constraint question waiting for an answer.
    pub prompt: Option<Prompt>,
    /// Rename input.
    pub rename: Option<Rename>,
    /// Constraints selected by a click on their dimension label rather
    /// than on a glyph: deleting a selected offset picked this way removes
    /// only its dimension, the offset stays associative.
    pub label_picks: Vec<ConstraintId>,
}

impl DimState {
    /// Forgets the second pick and the placing choices (with the first
    /// pick, when the entity in progress is cancelled).
    pub fn cancel_pick(&mut self) {
        self.second = None;
        self.opts = PlaceOpts::default();
        self.driven = false;
    }

    /// Drops references to entities and constraints that no longer exist.
    pub fn sanitize(&mut self, sk: &Sketch) {
        if self.second.is_some_and(|e| !sk.entities.contains_key(&e)) {
            self.second = None;
        }
        let alive = |c: &ConstraintId| sk.constraints.contains_key(c);
        if self.hover.is_some_and(|c| !alive(&c)) {
            self.hover = None;
        }
        if self.drag.is_some_and(|d| !alive(&d.constraint)) {
            self.drag = None;
        }
        if self.prompt.is_some_and(|p| !alive(&p.constraint)) {
            self.prompt = None;
        }
        if self.rename.as_ref().is_some_and(|r| !alive(&r.constraint)) {
            self.rename = None;
        }
        self.label_picks.retain(alive);
    }

    /// Picks made so far (for the status bar's step).
    pub fn picks(&self, first: Option<EntityId>) -> usize {
        match (first, self.second) {
            (None, _) => 0,
            (Some(_), None) => 1,
            (Some(_), Some(_)) => 2,
        }
    }
}

/// A dimension's value box: the heads-up input after a placement or a
/// double-click.
#[derive(Clone, Debug, PartialEq)]
pub struct DimEdit {
    /// The dimension.
    pub constraint: ConstraintId,
    /// Text.
    pub text: String,
    /// Screen position.
    pub pos: Pos2,
    /// Needs focus (and its text selected).
    pub fresh: bool,
    /// Undo depth before the dimension was made, when the box opened on a
    /// new one: the value joins that undo step.
    pub created: Option<usize>,
    /// Scale the whole sketch to the value (Scale entire sketch at first
    /// dimension).
    pub scale_sketch: bool,
    /// Why the text cannot be applied (it shows red and Enter is refused).
    pub error: Option<String>,
    /// Take the focus back with the cursor at the end (a dimension name
    /// was inserted by clicking it).
    pub refocus: bool,
    /// The text was changed since the box opened.
    pub typed: bool,
}

/// The value box of an existing dimension, showing its expression or value.
pub(crate) fn open_dim_edit(app: &mut CadApp, sketch_id: FeatureId, cid: ConstraintId, pos: Pos2) {
    let Ok(sf) = app.session.document.sketch(sketch_id) else {
        return;
    };
    let Some(c) = sf.sketch.constraints.get(&cid) else {
        return;
    };
    if c.is_driven_dimension() {
        app.sketch
            .say("A driven dimension measures the geometry: right-click it to make it driving");
        return;
    }
    let text = match sf.dimension_expression(cid) {
        Some(e) => {
            if app.session.document.settings() == cad_doc::DocumentSettings::default() {
                e.to_string()
            } else {
                crate::document_settings::stored_expression(
                    e,
                    if c.kind.is_angle() {
                        Unit::Angle
                    } else {
                        Unit::Length
                    },
                    &app.session.document,
                )
            }
        }
        None => {
            let v = c.kind.value().unwrap_or(0.0);
            crate::document_settings::edit_value(
                app.session.document.settings(),
                cad_doc::Value {
                    value: v,
                    unit: if c.kind.is_angle() {
                        Unit::Angle
                    } else {
                        Unit::Length
                    },
                },
            )
        }
    };
    app.sketch.dim_edit = Some(DimEdit {
        constraint: cid,
        text,
        pos,
        fresh: true,
        created: None,
        scale_sketch: false,
        error: None,
        refocus: false,
        typed: false,
    });
}

// ---------------------------------------------------------------------
// What the picks make
// ---------------------------------------------------------------------

/// A dimension about to be placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    /// The dimension, with the value the geometry has now.
    pub kind: ConstraintKind,
    /// The `sketch.constrain` arguments (without label and `driven`).
    pub args: Value,
}

/// A picked entity.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    Point {
        id: EntityId,
        at: Vec2,
    },
    Line {
        id: EntityId,
        a: EntityId,
        b: EntityId,
        pa: Vec2,
        pb: Vec2,
    },
    Round {
        id: EntityId,
        center: EntityId,
        c: Vec2,
        r: f64,
        arc: bool,
    },
    Ellipse {
        id: EntityId,
        center: EntityId,
        major: EntityId,
        c: Vec2,
        m: Vec2,
        b: f64,
    },
}

impl Pick {
    /// The point a distance to this pick is measured from: the point itself
    /// or the centre (lines are not points).
    fn point(self) -> (EntityId, Vec2) {
        match self {
            Pick::Point { id, at } => (id, at),
            Pick::Round { center, c, .. } | Pick::Ellipse { center, c, .. } => (center, c),
            Pick::Line { a, pa, .. } => (a, pa),
        }
    }
}

fn pick_of(sk: &Sketch, id: EntityId) -> Option<Pick> {
    let pt = |p: &EntityId| sk.point(*p).ok();
    Some(match sk.entities.get(&id)? {
        Entity::Point { pos } => Pick::Point { id, at: *pos },
        Entity::Line { start, end } => Pick::Line {
            id,
            a: *start,
            b: *end,
            pa: pt(start)?,
            pb: pt(end)?,
        },
        Entity::Circle { center, radius } => Pick::Round {
            id,
            center: *center,
            c: pt(center)?,
            r: *radius,
            arc: false,
        },
        Entity::Arc { center, .. } => Pick::Round {
            id,
            center: *center,
            c: pt(center)?,
            r: sk.radius(id).ok()?,
            arc: true,
        },
        Entity::Ellipse {
            center,
            major,
            minor,
        } => Pick::Ellipse {
            id,
            center: *center,
            major: *major,
            c: pt(center)?,
            m: pt(major)?,
            b: *minor,
        },
        Entity::Spline { .. } | Entity::Conic { .. } => return None,
    })
}

/// Can the Dimension tool pick the entity? (Splines have no dimension.)
pub fn pickable(sk: &Sketch, id: EntityId) -> bool {
    pick_of(sk, id).is_some()
}

/// Is `p` an end point of the line `l`?
fn is_end_of(sk: &Sketch, p: EntityId, l: EntityId) -> bool {
    sk.endpoints(l).is_some_and(|(a, b)| a == p || b == p)
}

fn angle_of(v: Vec2) -> f64 {
    v.y.atan2(v.x).rem_euclid(TAU)
}

/// Where two lines cross and their unit directions; `None` when parallel.
fn vertex(a0: Vec2, a1: Vec2, b0: Vec2, b1: Vec2) -> Option<(Vec2, Vec2, Vec2)> {
    let da = (a1 - a0).try_normalize()?;
    let db = (b1 - b0).try_normalize()?;
    let denom = da.perp_dot(db);
    if denom.abs() < 1e-9 {
        return None;
    }
    let t = (b0 - a0).perp_dot(db) / denom;
    Some((a0 + da * t, da, db))
}

/// The sector between two lines that holds `cursor` (the placement
/// picks one of the four angles): whether it starts on a ray of the first
/// line (counter-clockwise), and its angle. `None` for parallel lines.
pub fn angle_sector(a0: Vec2, a1: Vec2, b0: Vec2, b1: Vec2, cursor: Vec2) -> Option<(bool, f64)> {
    let (x, da, db) = vertex(a0, a1, b0, b1)?;
    let mut rays: Vec<(f64, bool)> = [(da, true), (db, false), (-da, true), (-db, false)]
        .iter()
        .map(|(r, on_a)| (angle_of(*r), *on_a))
        .collect();
    rays.sort_by(|p, q| p.0.total_cmp(&q.0));
    let to = cursor - x;
    let tc = if to.length() > 0.0 {
        angle_of(to)
    } else {
        (rays[0].0 + rays[1].0) * 0.5
    };
    let i = rays.iter().rposition(|(t, _)| *t <= tc).unwrap_or(3);
    let (t0, on_a) = rays[i];
    let t1 = rays[(i + 1) % 4].0;
    Some((on_a, (t1 - t0).rem_euclid(TAU)))
}

/// The orientation the cursor asks for (spec 6.3): horizontal above or
/// below the span between the points, vertical beside it, aligned
/// elsewhere. Spans along an axis are always aligned (they measure the same
/// either way).
pub fn orientation_at(a: Vec2, b: Vec2, cursor: Vec2) -> Orientation {
    let tol = Tolerance::default();
    let d = b - a;
    let limit = tol.angular * d.length();
    if d.length() <= tol.linear || d.x.abs() <= limit || d.y.abs() <= limit {
        return Orientation::Aligned;
    }
    let within_x = (a.x.min(b.x)..=a.x.max(b.x)).contains(&cursor.x);
    let within_y = (a.y.min(b.y)..=a.y.max(b.y)).contains(&cursor.y);
    match (within_x, within_y) {
        (true, false) => Orientation::Horizontal,
        (false, true) => Orientation::Vertical,
        _ => Orientation::Aligned,
    }
}

/// A linear dimension between two points, or along the line `line` whose
/// ends they are.
fn linear(
    (a, pa): (EntityId, Vec2),
    (b, pb): (EntityId, Vec2),
    line: Option<EntityId>,
    cursor: Vec2,
    opts: PlaceOpts,
) -> Result<Pending, &'static str> {
    let tol = Tolerance::default();
    let orientation = opts
        .orientation
        .unwrap_or_else(|| orientation_at(pa, pb, cursor));
    let (name, entities) = match line {
        Some(l) => ("length", json!([l.0])),
        None => ("distance", json!([a.0, b.0])),
    };
    let args = json!({"kind": name, "entities": entities, "orientation": orientation.arg()});
    let kind = match orientation {
        Orientation::Aligned => {
            let d = pa.distance(pb);
            if d <= tol.linear {
                return Err("The points are at the same place");
            }
            match line {
                Some(l) => ConstraintKind::Length(l, d),
                None => ConstraintKind::Distance(a, b, d),
            }
        }
        o => {
            let horizontal = o == Orientation::Horizontal;
            let d = if horizontal { pb.x - pa.x } else { pb.y - pa.y };
            if d.abs() <= tol.linear {
                return Err(if horizontal {
                    "The points are above each other: there is no horizontal distance"
                } else {
                    "The points are level: there is no vertical distance"
                });
            }
            // Sizes, as the command makes them: the points in the order
            // that makes the value positive.
            let (a, b, d) = if d < 0.0 { (b, a, -d) } else { (a, b, d) };
            if horizontal {
                ConstraintKind::HorizontalDistance(a, b, d)
            } else {
                ConstraintKind::VerticalDistance(a, b, d)
            }
        }
    };
    Ok(Pending { kind, args })
}

fn radial_pending(id: EntityId, r: f64, diameter: bool) -> Pending {
    if diameter {
        Pending {
            kind: ConstraintKind::Diameter(id, 2.0 * r),
            args: json!({"kind": "diameter", "entities": [id.0]}),
        }
    } else {
        Pending {
            kind: ConstraintKind::Radius(id, r),
            args: json!({"kind": "radius", "entities": [id.0]}),
        }
    }
}

/// The dimension the picks make with the cursor at `cursor` (spec 6.2).
/// `second` is `None` (or `first`) for a single-entity dimension. The error
/// says why the picks make none.
pub fn pending(
    sk: &Sketch,
    first: EntityId,
    second: Option<EntityId>,
    cursor: Vec2,
    opts: PlaceOpts,
) -> Result<Pending, &'static str> {
    let a = pick_of(sk, first).ok_or("Splines cannot be dimensioned")?;
    match second.filter(|s| *s != first) {
        None => single(a, cursor, opts),
        Some(s) => {
            let b = pick_of(sk, s).ok_or("Splines cannot be dimensioned")?;
            pair(sk, a, b, cursor, opts)
        }
    }
}

/// Linear diameter: a point (or a line's end) and a centerline
/// dimension twice their distance, as across a part revolved about it.
fn linear_diameter(
    sk: &Sketch,
    p: EntityId,
    axis: EntityId,
    tol: &Tolerance,
) -> Result<Pending, &'static str> {
    let d = ConstraintKind::LinearDiameter(p, axis, 0.0)
        .measure(sk)
        .unwrap_or(0.0);
    if d <= tol.linear {
        return Err("The point lies on the centerline");
    }
    Ok(Pending {
        kind: ConstraintKind::LinearDiameter(p, axis, d),
        args: json!({"kind": "linear_diameter", "entities": [p.0, axis.0]}),
    })
}

fn single(a: Pick, cursor: Vec2, opts: PlaceOpts) -> Result<Pending, &'static str> {
    match a {
        Pick::Point { .. } => Err("Click a second point, a line or a circle"),
        Pick::Line { id, a, b, pa, pb } => linear((a, pa), (b, pb), Some(id), cursor, opts),
        Pick::Round { id, r, arc, .. } => {
            let diameter = match opts.radial {
                Some(Radial::Diameter) => true,
                Some(Radial::Radius) => false,
                // A circle gets a diameter, an arc a radius.
                None => !arc,
            };
            Ok(radial_pending(id, r, diameter))
        }
        Pick::Ellipse {
            id,
            center,
            major,
            c,
            m,
            b,
        } => {
            // The cursor along the major axis measures the major radius,
            // across it the minor one.
            let w = (m - c).try_normalize().unwrap_or(Vec2::X);
            let d = cursor - c;
            if opts.radial.is_none() && d.dot(w).abs() >= d.perp_dot(w).abs() {
                Ok(Pending {
                    kind: ConstraintKind::Distance(center, major, c.distance(m)),
                    args: json!({"kind": "distance", "entities": [center.0, major.0]}),
                })
            } else {
                Ok(radial_pending(id, b, opts.radial == Some(Radial::Diameter)))
            }
        }
    }
}

fn pair(
    sk: &Sketch,
    a: Pick,
    b: Pick,
    cursor: Vec2,
    opts: PlaceOpts,
) -> Result<Pending, &'static str> {
    let tol = Tolerance::default();
    match (a, b) {
        (
            Pick::Line {
                id: la,
                pa: a0,
                pb: a1,
                ..
            },
            Pick::Line {
                id: lb,
                a: e0,
                b: e1,
                pa: b0,
                pb: b1,
            },
        ) => match angle_sector(a0, a1, b0, b1, cursor) {
            Some((from_first, sweep)) => {
                let (s, e) = if from_first { (la, lb) } else { (lb, la) };
                Ok(Pending {
                    kind: ConstraintKind::Angle(s, e, sweep),
                    args: json!({
                        "kind": "angle",
                        "entities": [s.0, e.0],
                        "value": sweep.to_degrees(),
                    }),
                })
            }
            None => {
                // Parallel lines: their distance, from the end of the second
                // line nearer the middle of the first. With a centerline it
                // is a linear diameter, measured from the other line.
                if sk.is_centerline(la) || sk.is_centerline(lb) {
                    let (axis, other_pts) = if sk.is_centerline(la) {
                        (la, (e0, e1, b0, b1, a0, a1))
                    } else {
                        let (s0, s1) = sk.endpoints(la).ok_or("The line has no end points")?;
                        (lb, (s0, s1, a0, a1, b0, b1))
                    };
                    let (p0, p1, q0, q1, c0, c1) = other_pts;
                    let mid = (c0 + c1) * 0.5;
                    let p = if q0.distance(mid) <= q1.distance(mid) {
                        p0
                    } else {
                        p1
                    };
                    return linear_diameter(sk, p, axis, &tol);
                }
                let mid = (a0 + a1) * 0.5;
                let p = if b0.distance(mid) <= b1.distance(mid) {
                    e0
                } else {
                    e1
                };
                let d = ConstraintKind::PointLineDistance(p, la, 0.0)
                    .measure(sk)
                    .unwrap_or(0.0);
                if d <= tol.linear {
                    return Err("The lines are collinear");
                }
                Ok(Pending {
                    kind: ConstraintKind::PointLineDistance(p, la, d),
                    args: json!({"kind": "point_line_distance", "entities": [p.0, la.0]}),
                })
            }
        },
        (Pick::Line { id: l, .. }, other) | (other, Pick::Line { id: l, .. }) => {
            let (p, _) = other.point();
            if is_end_of(sk, p, l) {
                return Err("The point is an end of the line");
            }
            if sk.is_centerline(l) {
                return linear_diameter(sk, p, l, &tol);
            }
            let d = ConstraintKind::PointLineDistance(p, l, 0.0)
                .measure(sk)
                .unwrap_or(0.0);
            if d <= tol.linear {
                return Err("The point lies on the line");
            }
            Ok(Pending {
                kind: ConstraintKind::PointLineDistance(p, l, d),
                args: json!({"kind": "point_line_distance", "entities": [p.0, l.0]}),
            })
        }
        (
            Pick::Round {
                id: ia,
                center: ca,
                c: pa,
                r: ra,
                ..
            },
            Pick::Round {
                id: ib,
                center: cb,
                c: pb,
                r: rb,
                ..
            },
        ) if ca == cb || tol.pt2_eq(pa, pb) => {
            // Concentric circles: the radial distance, from the smaller out.
            if (ra - rb).abs() <= tol.linear {
                return Err("The circles have the same radius");
            }
            let (s, l, d) = if ra < rb {
                (ia, ib, rb - ra)
            } else {
                (ib, ia, ra - rb)
            };
            Ok(Pending {
                kind: ConstraintKind::ConcentricDistance(s, l, d),
                args: json!({"kind": "concentric_distance", "entities": [s.0, l.0]}),
            })
        }
        (a, b) => {
            let (pa, pb) = (a.point(), b.point());
            if pa.0 == pb.0 || tol.pt2_eq(pa.1, pb.1) {
                return Err("The points are at the same place");
            }
            linear(pa, pb, None, cursor, opts)
        }
    }
}

// ---------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------

/// Distance of an automatically placed linear dimension from its geometry,
/// in pixels.
const AUTO_OFFSET_PX: f64 = 30.0;
/// Distance of an automatic radius or diameter label outside the circle.
const RADIAL_PX: f64 = 26.0;
/// Radius of an automatically placed angle dimension.
const ANGLE_PX: f64 = 48.0;
/// Gap between the geometry and an extension line.
const GAP_PX: f64 = 3.0;
/// Overshoot of an extension line beyond the dimension line.
const EXT_PX: f64 = 6.0;
/// Length of an arrow head, for its direction on screen.
const ARROW_PX: f64 = 10.0;

/// Drawing instructions of one dimension in sketch coordinates: extension
/// and dimension lines, arcs (angles), arrow heads and the label centre.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// Straight lines.
    pub lines: Vec<[Vec2; 2]>,
    /// Arcs.
    pub arcs: Vec<DimArc>,
    /// Arrow heads.
    pub arrows: Vec<Arrow>,
    /// Where the text is centred.
    pub label: Vec2,
}

/// An extension line from the geometry at `p` to the dimension line at
/// `to`, with a small gap at the geometry and an overshoot beyond.
fn ext_line(p: Vec2, to: Vec2, px: f64) -> Option<[Vec2; 2]> {
    let d = to - p;
    let len = d.length();
    if len <= GAP_PX * px {
        return None;
    }
    let w = d / len;
    Some([p + w * (GAP_PX * px), to + w * (EXT_PX * px)])
}

/// The dimension line `a2`–`b2` with arrows at both ends, reaching on to a
/// label beyond either end.
fn dim_line(a2: Vec2, b2: Vec2, label: Vec2, fallback: Vec2, out: &mut Layout) {
    let d = b2 - a2;
    let len = d.length();
    let u = if len > f64::MIN_POSITIVE {
        d / len
    } else {
        fallback
    };
    out.lines.push([a2, b2]);
    let t = (label - a2).dot(u);
    if t < 0.0 {
        out.lines.push([a2 + u * t, a2]);
    } else if t > len {
        out.lines.push([b2, a2 + u * t]);
    }
    out.arrows.push(Arrow { tip: a2, dir: -u });
    out.arrows.push(Arrow { tip: b2, dir: u });
}

/// An aligned dimension between `a` and `b` whose text is at `label`: the
/// dimension line runs through the label, parallel to `a`–`b`.
fn aligned(a: Vec2, b: Vec2, label: Vec2, px: f64) -> Layout {
    let u = (b - a).try_normalize().unwrap_or(Vec2::X);
    let n = left(u);
    let off = (label - a).dot(n);
    let (a2, b2) = (a + n * off, b + n * off);
    let mut out = Layout {
        label,
        ..Default::default()
    };
    out.lines.extend(ext_line(a, a2, px));
    out.lines.extend(ext_line(b, b2, px));
    dim_line(a2, b2, label, u, &mut out);
    out
}

/// A horizontal (or vertical) distance: the dimension line is level with
/// (or beside) the label.
fn axis_aligned(a: Vec2, b: Vec2, horizontal: bool, label: Vec2, px: f64) -> Layout {
    let at = |p: Vec2| {
        if horizontal {
            Vec2::new(p.x, label.y)
        } else {
            Vec2::new(label.x, p.y)
        }
    };
    let (a2, b2) = (at(a), at(b));
    let mut out = Layout {
        label,
        ..Default::default()
    };
    out.lines.extend(ext_line(a, a2, px));
    out.lines.extend(ext_line(b, b2, px));
    let fallback = if horizontal { Vec2::X } else { Vec2::Y };
    dim_line(a2, b2, label, fallback, &mut out);
    out
}

/// The distance from `q` to the line `a`–`b`: a dimension line across the
/// line, moved along it to the label; the line is extended when the
/// dimension line misses it.
fn point_line(q: Vec2, a: Vec2, b: Vec2, label: Vec2, px: f64) -> Layout {
    let len = (b - a).length();
    let u = (b - a).try_normalize().unwrap_or(Vec2::X);
    let foot = a + u * (q - a).dot(u);
    let t = (label - q).dot(u);
    let (q2, f2) = (q + u * t, foot + u * t);
    let mut out = Layout {
        label,
        ..Default::default()
    };
    out.lines.extend(ext_line(q, q2, px));
    let s = (f2 - a).dot(u);
    if s < 0.0 {
        out.lines.extend(ext_line(a, f2, px));
    } else if s > len {
        out.lines.extend(ext_line(b, f2, px));
    }
    dim_line(q2, f2, label, left(u), &mut out);
    out
}

/// A radius (one arrow from the centre) or diameter (across the circle)
/// pointing at the label.
fn radial(sk: &Sketch, e: EntityId, diameter: bool, label: Vec2) -> Option<Layout> {
    let c = sk.point(sk.center_of(e)?).ok()?;
    let r = sk.radius(e).ok()?;
    let to = label - c;
    let mut dir = to
        .try_normalize()
        .unwrap_or(Vec2::new(FRAC_1_SQRT_2, FRAC_1_SQRT_2));
    // An ellipse's radius dimensions drive its minor radius.
    if let Some(Entity::Ellipse { major, .. }) = sk.entities.get(&e) {
        let w = (sk.point(*major).ok()? - c)
            .try_normalize()
            .unwrap_or(Vec2::X);
        let n = left(w);
        dir = if n.dot(to) < 0.0 { -n } else { n };
    }
    let rim = c + dir * r;
    let end = if to.dot(dir) > r {
        c + dir * to.dot(dir)
    } else {
        rim
    };
    let mut out = Layout {
        label,
        ..Default::default()
    };
    if diameter {
        let far = c - dir * r;
        out.lines.push([far, end]);
        out.arrows.push(Arrow { tip: rim, dir });
        out.arrows.push(Arrow {
            tip: far,
            dir: -dir,
        });
    } else {
        out.lines.push([c, end]);
        out.arrows.push(Arrow { tip: rim, dir });
    }
    Some(out)
}

/// The radial distance between two circles about the first one's centre.
fn concentric(sk: &Sketch, a: EntityId, b: EntityId, label: Vec2) -> Option<Layout> {
    let c = sk.point(sk.center_of(a)?).ok()?;
    let (ra, rb) = (sk.radius(a).ok()?, sk.radius(b).ok()?);
    let dir = (label - c)
        .try_normalize()
        .unwrap_or(Vec2::new(FRAC_1_SQRT_2, FRAC_1_SQRT_2));
    let mut out = Layout {
        label,
        ..Default::default()
    };
    dim_line(c + dir * ra, c + dir * rb, label, dir, &mut out);
    Some(out)
}

/// An angle between two lines: the arc through the label spans the sector
/// of the dimension's angle nearest to the label, from a ray of the first
/// line counter-clockwise to the second (the angle is measured that way,
/// up to a half turn); a label outside the sector is reached by the arc.
#[allow(clippy::too_many_arguments)]
fn angular(
    a0: Vec2,
    a1: Vec2,
    b0: Vec2,
    b1: Vec2,
    theta: f64,
    label: Vec2,
    px: f64,
) -> Option<Layout> {
    let (x, da, _) = vertex(a0, a1, b0, b1)?;
    let alpha = theta.rem_euclid(PI);
    if alpha <= 1e-9 || PI - alpha <= 1e-9 {
        return None;
    }
    let to = label - x;
    let tl = angle_of(to);
    let inside = |s: f64| (tl - s).rem_euclid(TAU) <= alpha;
    let starts = [angle_of(da), angle_of(-da)];
    let start = match starts.iter().find(|s| inside(**s)) {
        Some(s) => *s,
        None => {
            let off = |s: f64| {
                let d = (tl - (s + alpha * 0.5)).rem_euclid(TAU);
                d.min(TAU - d)
            };
            if off(starts[0]) <= off(starts[1]) {
                starts[0]
            } else {
                starts[1]
            }
        }
    };
    let r = to.length().max(8.0 * px);
    let mut out = Layout {
        label,
        ..Default::default()
    };
    out.arcs.push(DimArc {
        center: x,
        radius: r,
        start,
        sweep: alpha,
    });
    if !inside(start) {
        let past_end = (tl - (start + alpha)).rem_euclid(TAU);
        let before_start = (start - tl).rem_euclid(TAU);
        out.arcs.push(if past_end <= before_start {
            DimArc {
                center: x,
                radius: r,
                start: start + alpha,
                sweep: past_end,
            }
        } else {
            DimArc {
                center: x,
                radius: r,
                start: tl,
                sweep: before_start,
            }
        });
    }
    let (ra, rb) = (polar(start), polar(start + alpha));
    for ray in [ra, rb] {
        out.lines
            .push([x + ray * (GAP_PX * px), x + ray * (r + EXT_PX * px)]);
    }
    out.arrows.push(Arrow {
        tip: x + ra * r,
        dir: -left(ra),
    });
    out.arrows.push(Arrow {
        tip: x + rb * r,
        dir: left(rb),
    });
    Some(out)
}

/// End points of a line.
fn line_of(sk: &Sketch, l: EntityId) -> Option<(Vec2, Vec2)> {
    match sk.entities.get(&l)? {
        Entity::Line { start, end } => Some((sk.point(*start).ok()?, sk.point(*end).ok()?)),
        _ => None,
    }
}

/// How a dimension is drawn with its text at `label`; `px` is the size of
/// a pixel in sketch units. `None` without drawable geometry (an angle
/// between parallel lines).
pub fn layout(sk: &Sketch, kind: &ConstraintKind, label: Vec2, px: f64) -> Option<Layout> {
    use ConstraintKind::*;
    let pt = |id: &EntityId| sk.point(*id).ok();
    Some(match kind {
        Length(l, _) => {
            let (a, b) = line_of(sk, *l)?;
            aligned(a, b, label, px)
        }
        Distance(a, b, _) => aligned(pt(a)?, pt(b)?, label, px),
        HorizontalDistance(a, b, _) => axis_aligned(pt(a)?, pt(b)?, true, label, px),
        VerticalDistance(a, b, _) => axis_aligned(pt(a)?, pt(b)?, false, label, px),
        PointLineDistance(p, l, _) => {
            let (a, b) = line_of(sk, *l)?;
            point_line(pt(p)?, a, b, label, px)
        }
        LinearDiameter(p, l, _) => {
            // Across the centerline: from the point to its mirror image.
            let (a, b) = line_of(sk, *l)?;
            let q = pt(p)?;
            let mirror = mirror_across(q, a, b);
            aligned(q, mirror, label, px)
        }
        Radius(e, _) => radial(sk, *e, false, label)?,
        Diameter(e, _) => radial(sk, *e, true, label)?,
        ConcentricDistance(a, b, _) => concentric(sk, *a, *b, label)?,
        Angle(a, b, theta) => {
            let (a0, a1) = line_of(sk, *a)?;
            let (b0, b1) = line_of(sk, *b)?;
            angular(a0, a1, b0, b1, *theta, label, px)?
        }
        // The first offset curve and its original.
        Offset(pairs, _) => {
            let p = pairs.first()?;
            match sk.entities.get(&p.parent)? {
                Entity::Line { .. } => {
                    let (a, b) = line_of(sk, p.parent)?;
                    let (c0, c1) = line_of(sk, p.child)?;
                    point_line((c0 + c1) * 0.5, a, b, label, px)
                }
                Entity::Point { .. } => radial(sk, p.child, false, label)?,
                _ => concentric(sk, p.parent, p.child, label)?,
            }
        }
        _ => return None,
    })
}

/// The mirror image of `q` across the line through `a` and `b`.
fn mirror_across(q: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let d = b - a;
    let len2 = d.length_squared();
    if len2 <= f64::MIN_POSITIVE {
        return q;
    }
    let foot = a + d * ((q - a).dot(d) / len2);
    foot * 2.0 - q
}

/// Where the label of a dimension without a placed one goes: outside the
/// sketch (away from `centroid`) a fixed number of pixels from its geometry,
/// so it reads at any zoom.
pub fn auto_label(sk: &Sketch, kind: &ConstraintKind, centroid: Vec2, px: f64) -> Option<Vec2> {
    use ConstraintKind::*;
    let pt = |id: &EntityId| sk.point(*id).ok();
    let off = AUTO_OFFSET_PX * px;
    let outside = |a: Vec2, b: Vec2| {
        let u = (b - a).try_normalize().unwrap_or(Vec2::X);
        let mut n = left(u);
        if ((a + b) * 0.5 - centroid).dot(n) < 0.0 {
            n = -n;
        }
        (a + b) * 0.5 + n * off
    };
    Some(match kind {
        Length(l, _) => {
            let (a, b) = line_of(sk, *l)?;
            outside(a, b)
        }
        Distance(a, b, _) => outside(pt(a)?, pt(b)?),
        HorizontalDistance(a, b, _) => {
            let (a, b) = (pt(a)?, pt(b)?);
            let up = (a.y + b.y) * 0.5 >= centroid.y;
            let y = if up {
                a.y.max(b.y) + off
            } else {
                a.y.min(b.y) - off
            };
            Vec2::new((a.x + b.x) * 0.5, y)
        }
        VerticalDistance(a, b, _) => {
            let (a, b) = (pt(a)?, pt(b)?);
            let right = (a.x + b.x) * 0.5 >= centroid.x;
            let x = if right {
                a.x.max(b.x) + off
            } else {
                a.x.min(b.x) - off
            };
            Vec2::new(x, (a.y + b.y) * 0.5)
        }
        PointLineDistance(..) | Offset(..) => kind.label_anchor(sk)?,
        LinearDiameter(p, l, _) => {
            let (a, b) = line_of(sk, *l)?;
            let q = pt(p)?;
            outside(q, mirror_across(q, a, b))
        }
        Radius(e, _) | Diameter(e, _) => {
            let c = pt(&sk.center_of(*e)?)?;
            let r = sk.radius(*e).ok()?;
            let dir = match sk.entities.get(e)? {
                Entity::Arc { .. } => {
                    let g = sk.curve(*e)?;
                    let m = g.curve.eval((g.interval.t0 + g.interval.t1) * 0.5);
                    (m - c).try_normalize().unwrap_or(Vec2::X)
                }
                _ => (c - centroid)
                    .try_normalize()
                    .unwrap_or(Vec2::new(FRAC_1_SQRT_2, FRAC_1_SQRT_2)),
            };
            c + dir * (r + RADIAL_PX * px)
        }
        ConcentricDistance(a, b, _) => {
            let c = pt(&sk.center_of(*a)?)?;
            let r = sk.radius(*a).ok()?.max(sk.radius(*b).ok()?);
            c + Vec2::new(FRAC_1_SQRT_2, FRAC_1_SQRT_2) * (r + RADIAL_PX * px)
        }
        Angle(a, b, theta) => {
            let (a0, a1) = line_of(sk, *a)?;
            let (b0, b1) = line_of(sk, *b)?;
            let (x, da, db) = vertex(a0, a1, b0, b1)?;
            let alpha = theta.rem_euclid(PI);
            // The sector that covers the lines best: towards their far ends.
            let far = |p0: Vec2, p1: Vec2, d: Vec2| {
                let f = if p0.distance(x) >= p1.distance(x) {
                    p0
                } else {
                    p1
                };
                (f - x).try_normalize().unwrap_or(d)
            };
            let (fa, fb) = (far(a0, a1, da), far(b0, b1, db));
            let score = |r: Vec2| r.dot(fa) + polar(angle_of(r) + alpha).dot(fb);
            let ray = if score(da) >= score(-da) { da } else { -da };
            x + polar(angle_of(ray) + alpha * 0.5) * (ANGLE_PX * px)
        }
        _ => return None,
    })
}

/// Where a dimension's label is: being dragged, placed (anchor + offset) or
/// laid out automatically.
fn label_position(
    st: &DimState,
    sf: &SketchFeature,
    sk: &Sketch,
    cid: ConstraintId,
    kind: &ConstraintKind,
    centroid: Vec2,
    px: f64,
) -> Option<Vec2> {
    if let Some(d) = st.drag.filter(|d| d.constraint == cid) {
        return Some(d.at);
    }
    let placed = sf
        .dimension_label(cid)
        .and_then(|off| Some(kind.label_anchor(sk)? + off));
    placed
        .or_else(|| auto_label(sk, kind, centroid, px))
        // A dimension on geometry it cannot measure still shows, at the
        // first point it names.
        .or_else(|| kind.references().iter().find_map(|r| sk.point(*r).ok()))
}

/// The text of a dimension: its value (`Ø40`, `R20`, `30°`), with its name
/// in front when `name` is given (`d3 = 40`), `fx:` when an expression
/// drives it and in parentheses when it is driven.
#[cfg(test)]
pub fn label_text(
    kind: &ConstraintKind,
    value: f64,
    name: Option<&str>,
    bound: bool,
    driven: bool,
) -> String {
    label_text_settings(
        kind,
        value,
        name,
        bound,
        driven,
        cad_doc::DocumentSettings::default(),
    )
}

fn label_text_settings(
    kind: &ConstraintKind,
    value: f64,
    name: Option<&str>,
    bound: bool,
    driven: bool,
    settings: cad_doc::DocumentSettings,
) -> String {
    let prefix = match kind {
        ConstraintKind::Radius(..) => "R",
        ConstraintKind::Diameter(..) | ConstraintKind::LinearDiameter(..) => "Ø",
        _ => "",
    };
    let physical = cad_doc::Value {
        value,
        unit: if kind.is_angle() {
            Unit::Angle
        } else {
            Unit::Length
        },
    };
    let suffix = if kind.is_angle() {
        if settings.angle_unit == cad_doc::AngleUnit::Degree {
            "°".to_string()
        } else {
            format!(" {}", settings.angle_unit.symbol())
        }
    } else if settings.length_unit == cad_doc::LengthUnit::Millimeter {
        String::new()
    } else {
        format!(" {}", settings.length_unit.symbol())
    };
    let mut s = format!("{prefix}{}{suffix}", settings.format_number(physical));
    if let Some(n) = name {
        s = format!("{n} = {s}");
    }
    if bound {
        s = format!("fx: {s}");
    }
    if driven {
        s = format!("({s})");
    }
    s
}

// ---------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------

/// Colour of driven dimensions.
const DRIVEN: Color32 = Color32::from_rgb(150, 172, 158);

fn paint_layout(
    painter: &egui::Painter,
    project: &dyn Fn(Vec2) -> Option<Pos2>,
    lay: &Layout,
    col: Color32,
    px: f64,
) {
    let st = Stroke::new(1.0, col);
    for l in &lay.lines {
        if let (Some(a), Some(b)) = (project(l[0]), project(l[1])) {
            painter.line_segment([a, b], st);
        }
    }
    for arc in &lay.arcs {
        let (pts, _) = Shape::Arc {
            center: arc.center,
            radius: arc.radius,
            start: arc.start,
            sweep: arc.sweep,
        }
        .sample(96);
        let sp: Vec<Pos2> = pts.iter().filter_map(|p| project(*p)).collect();
        if sp.len() >= 2 {
            painter.add(egui::Shape::line(sp, st));
        }
    }
    for a in &lay.arrows {
        if let (Some(tip), Some(tail)) = (project(a.tip), project(a.tip - a.dir * (ARROW_PX * px)))
        {
            sketch_glyphs::paint_arrow(painter, tip, tip - tail, col);
        }
    }
}

/// Paints a label centred at `at` and returns its rectangle.
fn paint_label(
    painter: &egui::Painter,
    at: Pos2,
    text: String,
    col: Color32,
    framed: bool,
) -> Rect {
    let galley = painter.layout_no_wrap(text, FontId::proportional(12.0), col);
    let r = Rect::from_center_size(at, galley.size() + vec2(8.0, 3.0));
    painter.rect_filled(r, 3.0, Color32::from_rgba_premultiplied(20, 24, 28, 210));
    if framed {
        painter.rect_stroke(r, 3.0, Stroke::new(1.0, col), egui::StrokeKind::Inside);
    }
    painter.galley(r.min + vec2(4.0, 1.5), galley, col);
    r
}

/// Draws the dimensions of the active sketch and returns the rectangles of
/// their labels (hit testing in the next frame).
pub(super) fn draw_dimensions(
    app: &CadApp,
    painter: &egui::Painter,
    sketch_id: FeatureId,
    sk: &Sketch,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) -> Vec<(ConstraintId, Rect)> {
    let Ok(sf) = app.session.document.sketch(sketch_id) else {
        return Vec::new();
    };
    let px = unit_per_point(app, frame, ppp);
    let centroid = sketch_glyphs::sketch_centroid(sk);
    let project = |uv: Vec2| to_screen(app, frame, uv, rect, ppp);
    let st = &app.sketch.dim;
    let selected = &app.session.selection.sketch_constraints;
    let show_names = app.sketch.options.show_dimension_names;
    let mut labels = Vec::new();
    for (cid, c) in &sk.constraints {
        if c.suppressed {
            continue;
        }
        let Some(value) = c.kind.value() else {
            continue;
        };
        let Some(at) = label_position(st, sf, sk, *cid, &c.kind, centroid, px) else {
            continue;
        };
        let hovered = st.hover == Some(*cid) || st.drag.is_some_and(|d| d.constraint == *cid);
        let is_selected = selected.contains(cid);
        let col = if is_selected {
            colors::SKETCH_SELECTED
        } else if hovered {
            colors::SKETCH_HOVER
        } else if c.driven {
            DRIVEN
        } else {
            colors::DIMENSION
        };
        if let Some(lay) = layout(sk, &c.kind, at, px) {
            paint_layout(painter, &project, &lay, col, px);
        }
        let Some(sp) = project(at) else {
            continue;
        };
        let name = sf.dimension_name(*cid).filter(|_| hovered || show_names);
        let bound = sf.dimension_expression(*cid).is_some();
        let text = label_text_settings(
            &c.kind,
            value,
            name,
            bound,
            c.driven,
            app.session.document.settings(),
        );
        let r = paint_label(painter, sp, text, col, is_selected || hovered);
        labels.push((*cid, r));
    }
    // The geometry of the dimension under the pointer lights up.
    if let Some(c) = st.hover.and_then(|h| sk.constraints.get(&h)) {
        highlight(app, painter, sk, &c.kind.references(), frame, rect, ppp);
    }
    labels
}

/// Draws entities in the hover colour on top of the sketch.
fn highlight(
    app: &CadApp,
    painter: &egui::Painter,
    sk: &Sketch,
    ids: &[EntityId],
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) {
    let tess = TessTol {
        chord: app.camera.pixel_size_at(frame.origin) * 0.5,
        angle: 5f64.to_radians(),
        max_len: 0.0,
    };
    for id in ids {
        if sk.is_curve(*id) {
            let sp: Vec<Pos2> = sk
                .polyline(*id, &tess)
                .iter()
                .filter_map(|p| to_screen(app, frame, *p, rect, ppp))
                .collect();
            if sp.len() >= 2 {
                painter.add(egui::Shape::line(
                    sp,
                    Stroke::new(2.5, colors::SKETCH_HOVER),
                ));
            }
        } else if let Some(sp) = sk
            .point(*id)
            .ok()
            .and_then(|p| to_screen(app, frame, p, rect, ppp))
        {
            painter.rect_filled(
                Rect::from_center_size(sp, vec2(8.0, 8.0)),
                0.0,
                colors::SKETCH_HOVER,
            );
        }
    }
}

/// The Dimension tool's picks and the dimension it would place at the
/// cursor.
pub(super) fn draw_preview(
    app: &CadApp,
    painter: &egui::Painter,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) {
    if app.sketch.tool != SketchTool::Dimension {
        return;
    }
    let Some(sk) = app.sketch_ref() else {
        return;
    };
    let project = |uv: Vec2| to_screen(app, frame, uv, rect, ppp);
    let tess = TessTol {
        chord: app.camera.pixel_size_at(frame.origin) * 0.5,
        angle: 5f64.to_radians(),
        max_len: 0.0,
    };
    for e in [app.sketch.dim_first, app.sketch.dim.second]
        .into_iter()
        .flatten()
    {
        if sk.is_curve(e) {
            let sp: Vec<Pos2> = sk
                .polyline(e, &tess)
                .iter()
                .filter_map(|p| project(*p))
                .collect();
            if sp.len() >= 2 {
                painter.add(egui::Shape::line(
                    sp,
                    Stroke::new(3.0, colors::SKETCH_SELECTED),
                ));
            }
        } else if let Some(sp) = sk.point(e).ok().and_then(project) {
            painter.circle_stroke(sp, 7.0, Stroke::new(1.5, colors::DIMENSION));
        }
    }
    let st = &app.sketch.dim;
    let (Some(first), Some(uv)) = (app.sketch.dim_first, app.sketch.hover_uv) else {
        return;
    };
    if st.prompt.is_some() {
        return;
    }
    let Ok(p) = pending(sk, first, st.second, uv, st.opts) else {
        return;
    };
    let px = unit_per_point(app, frame, ppp);
    let col = pal::preview();
    if let Some(lay) = layout(sk, &p.kind, uv, px) {
        paint_layout(painter, &project, &lay, col, px);
    }
    if let Some(at) = project(uv) {
        let text = label_text_settings(
            &p.kind,
            p.kind.value().unwrap_or(0.0),
            None,
            false,
            st.driven,
            app.session.document.settings(),
        );
        paint_label(painter, at, text, col, true);
    }
}

// ---------------------------------------------------------------------
// The Dimension tool
// ---------------------------------------------------------------------

/// The Dimension tool (D): picks, then the placement click.
pub(super) fn tool(
    app: &mut CadApp,
    response: &egui::Response,
    hover_pos: Option<Pos2>,
    rect: Rect,
    sketch_id: FeatureId,
) {
    app.sketch.cursor = None;
    if app.sketch.dim_first.is_none() {
        app.sketch.dim.cancel_pick();
    }
    // The over-constraint question is answered first.
    if app.sketch.dim.prompt.is_some() || !response.clicked() {
        return;
    }
    let Some(uv) = app.sketch.hover_uv else {
        return;
    };
    let pos = hover_pos.unwrap_or(rect.center());
    let target = app.sketch.hover_point.or(app.sketch.hover_entity);
    click(app, sketch_id, uv, pos, target);
}

/// A click of the Dimension tool at `uv` (screen `pos`) on `target`.
fn click(app: &mut CadApp, sketch_id: FeatureId, uv: Vec2, pos: Pos2, target: Option<EntityId>) {
    let Some(sk) = app.sketch_ref().cloned() else {
        return;
    };
    match (app.sketch.dim_first, app.sketch.dim.second) {
        (None, _) => match target {
            Some(t) if pickable(&sk, t) => {
                app.sketch.dim_first = Some(t);
                app.sketch.dim.cancel_pick();
            }
            Some(_) => app.sketch.say("Splines cannot be dimensioned"),
            None => {}
        },
        (Some(first), None) => match target.filter(|t| *t != first) {
            // The end point of a picked line is a place for its label, not a
            // second pick.
            Some(t) if !is_end_of(&sk, t, first) => {
                if !pickable(&sk, t) {
                    app.sketch.say("Splines cannot be dimensioned");
                    return;
                }
                match pending(&sk, first, Some(t), uv, app.sketch.dim.opts) {
                    Ok(_) => app.sketch.dim.second = Some(t),
                    Err(why) => app.sketch.say(why),
                }
            }
            _ => place(app, sketch_id, &sk, uv, pos),
        },
        (Some(_), Some(_)) => place(app, sketch_id, &sk, uv, pos),
    }
}

/// Places the dimension of the picks with its label at `uv`.
fn place(app: &mut CadApp, sketch_id: FeatureId, sk: &Sketch, uv: Vec2, pos: Pos2) {
    let Some(first) = app.sketch.dim_first else {
        return;
    };
    let st = app.sketch.dim.clone();
    let p = match pending(sk, first, st.second, uv, st.opts) {
        Ok(p) => p,
        Err(why) => {
            app.sketch.say(why);
            return;
        }
    };
    // The tool stays active for the next dimension.
    app.sketch.dim_first = None;
    app.sketch.dim.cancel_pick();
    let mut args = p.args;
    args["label_at"] = json!([uv.x, uv.y]);
    if st.driven {
        // A driven dimension measures: it takes no value.
        if let Some(o) = args.as_object_mut() {
            o.remove("value");
        }
        args["driven"] = json!(true);
    } else {
        args["driven"] = json!("auto");
    }
    let depth = app.session.document.undo_depth();
    let r = match app.run("sketch.constrain", args) {
        Ok(r) => r,
        Err(e) => {
            app.sketch.say(e.to_string());
            return;
        }
    };
    let Some(cid) = r["constraint"].as_u64().map(|c| ConstraintId(c as u32)) else {
        return;
    };
    if r["over_constrained"] == true {
        app.sketch.dim.prompt = Some(Prompt {
            constraint: cid,
            undo_depth: depth,
        });
        return;
    }
    if r["driven"] == true {
        return;
    }
    if r["existing"] == true {
        open_dim_edit(app, sketch_id, cid, pos);
        return;
    }
    let scale_sketch = app.sketch.options.scale_first_dimension
        && app
            .sketch_ref()
            .is_some_and(|sk| scales_with_first_dimension(sk, cid));
    open_dim_edit(app, sketch_id, cid, pos);
    if let Some(de) = &mut app.sketch.dim_edit {
        de.created = Some(depth);
        de.scale_sketch = scale_sketch;
    }
}

/// Does the dimension `new` scale the whole sketch (Scale entire sketch at
/// first dimension)? Only a length dimension that is the sketch's first
/// driving one, in a sketch without fixed or projected geometry (the
/// recommendation of the spec, 6.7).
pub fn scales_with_first_dimension(sk: &Sketch, new: ConstraintId) -> bool {
    let is_length = sk
        .constraints
        .get(&new)
        .is_some_and(|c| c.kind.is_dimension() && !c.kind.is_angle() && !c.driven);
    let other_dimension = sk
        .constraints
        .iter()
        .any(|(id, c)| *id != new && !c.suppressed && c.kind.is_dimension() && !c.driven);
    let fixed = sk
        .constraints
        .values()
        .any(|c| !c.suppressed && matches!(c.kind, ConstraintKind::Fix(_)));
    let projected = sk
        .entities
        .keys()
        .any(|e| *e != Sketch::ORIGIN && sk.is_reference(*e));
    is_length && !other_dimension && !fixed && !projected
}

// ---------------------------------------------------------------------
// Labels: hover, select, edit, drag, right-click
// ---------------------------------------------------------------------

/// The label rectangle under `p`, topmost first.
fn label_at(app: &CadApp, p: Pos2) -> Option<ConstraintId> {
    app.sketch
        .dim_labels
        .iter()
        .rev()
        .find(|(_, r)| r.contains(p))
        .map(|(c, _)| *c)
}

/// Input on dimension labels, before the tool sees it: hovering, a click
/// (selects with the Select tool, opens the value box with the Dimension
/// tool, inserts the name into an open value box), a double-click (edit),
/// dragging the text with the Select tool and a right-click (selects the
/// dimension for the menu). Returns whether the input was used up.
#[allow(clippy::too_many_arguments)]
pub(super) fn label_input(
    app: &mut CadApp,
    ctx: &egui::Context,
    response: &egui::Response,
    sketch_id: FeatureId,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
    shift: bool,
) -> bool {
    // A label being dragged.
    if let Some(mut drag) = app.sketch.dim.drag {
        if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(uv) = app.sketch.hover_uv {
                let at = uv + drag.grab;
                drag.moved |= !Tolerance::default().pt2_eq(at, drag.at);
                drag.at = at;
            }
            app.sketch.dim.drag = Some(drag);
        } else {
            app.sketch.dim.drag = None;
            if drag.moved {
                drop_label(app, sketch_id, drag);
            }
        }
        return true;
    }
    app.sketch.dim.hover = None;
    let tool = app.sketch.tool;
    if !matches!(tool, SketchTool::Select | SketchTool::Dimension) || app.sketch.drag.is_some() {
        return false;
    }
    // The Select tool's Dimensions filter.
    if tool == SketchTool::Select && !app.sketch.select_filter.dimensions {
        return false;
    }
    // Dragging the text (Select tool), grabbed where the button went down.
    if tool == SketchTool::Select && response.drag_started_by(egui::PointerButton::Primary) {
        let origin = ctx.input(|i| i.pointer.press_origin());
        if let Some((cid, press)) = origin.and_then(|o| Some((label_at(app, o)?, o))) {
            let px = DVec2::new(
                ((press.x - rect.min.x) * ppp) as f64,
                ((press.y - rect.min.y) * ppp) as f64,
            );
            if let (Some(at), Some(press_uv)) = (
                current_label(app, sketch_id, cid, frame, ppp),
                uv_at(app, frame, px),
            ) {
                app.sketch.dim.drag = Some(LabelDrag {
                    constraint: cid,
                    grab: at - press_uv,
                    at,
                    moved: false,
                });
                return true;
            }
        }
    }
    let Some(pos) = response.hover_pos() else {
        return false;
    };
    let Some(cid) = label_at(app, pos) else {
        return false;
    };
    app.sketch.dim.hover = Some(cid);
    let picking = tool == SketchTool::Dimension && app.sketch.dim_first.is_some();
    if response.clicked() {
        // Clicking a dimension while typing a value uses its name.
        if let Some(edited) = app.sketch.dim_edit.as_ref().map(|d| d.constraint) {
            let name = app
                .session
                .document
                .dimension_name(sketch_id, cid)
                .map(str::to_string);
            if let (Some(name), Some(de)) =
                (name.filter(|_| edited != cid), &mut app.sketch.dim_edit)
            {
                // The name replaces the untouched (selected) value and
                // follows what was typed.
                let t = de.text.trim_end();
                de.text = if !de.typed || t.is_empty() {
                    name
                } else {
                    format!("{t}{name}")
                };
                de.typed = true;
                de.error = None;
            }
            if let Some(de) = &mut app.sketch.dim_edit {
                de.refocus = true;
            }
            return true;
        }
        if response.double_clicked() && !picking {
            open_dim_edit(app, sketch_id, cid, pos);
            return true;
        }
        match tool {
            SketchTool::Select => {
                let sel = &mut app.session.selection;
                if !shift {
                    sel.sketch_entities.clear();
                    sel.sketch_constraints.clear();
                }
                if let Some(i) = sel.sketch_constraints.iter().position(|c| *c == cid) {
                    sel.sketch_constraints.remove(i);
                } else {
                    sel.sketch_constraints.push(cid);
                    if !app.sketch.dim.label_picks.contains(&cid) {
                        app.sketch.dim.label_picks.push(cid);
                    }
                }
                app.session.revision += 1;
                return true;
            }
            _ if !picking => {
                open_dim_edit(app, sketch_id, cid, pos);
                return true;
            }
            // While picking, the click places the dimension.
            _ => return false,
        }
    }
    if response.secondary_clicked() && !picking {
        // The menu then offers what fits a dimension.
        let sel = &mut app.session.selection;
        if !sel.sketch_constraints.contains(&cid) {
            sel.sketch_entities.clear();
            sel.sketch_constraints = vec![cid];
            app.session.revision += 1;
        }
        if !app.sketch.dim.label_picks.contains(&cid) {
            app.sketch.dim.label_picks.push(cid);
        }
        return true;
    }
    false
}

/// Where a dimension's label is now, in sketch coordinates.
fn current_label(
    app: &CadApp,
    sketch_id: FeatureId,
    cid: ConstraintId,
    frame: &Frame,
    ppp: f32,
) -> Option<Vec2> {
    let sk = &app.session.document.solved_sketch(sketch_id)?.sketch;
    let sf = app.session.document.sketch(sketch_id).ok()?;
    let c = sk.constraints.get(&cid)?;
    let px = unit_per_point(app, frame, ppp);
    let centroid = sketch_glyphs::sketch_centroid(sk);
    label_position(&app.sketch.dim, sf, sk, cid, &c.kind, centroid, px)
}

/// A dragged label was dropped: it stays there (one undo step).
fn drop_label(app: &mut CadApp, sketch_id: FeatureId, drag: LabelDrag) {
    let anchor = app.session.document.solved_sketch(sketch_id).and_then(|s| {
        s.sketch
            .constraints
            .get(&drag.constraint)?
            .kind
            .label_anchor(&s.sketch)
    });
    let Some(anchor) = anchor else {
        return;
    };
    let off = drag.at - anchor;
    if let Err(e) = app.run(
        "sketch.set_dimension",
        json!({"constraint": drag.constraint.0, "label": [off.x, off.y]}),
    ) {
        app.sketch.say(e.to_string());
    }
}

/// Esc for the dimension interaction: answers the over-constraint question
/// with Cancel, closes the rename input, drops a label drag. Returns
/// whether it handled the key.
pub(super) fn escape(app: &mut CadApp) -> bool {
    if app.sketch.dim.prompt.is_some() {
        cancel_prompt(app);
        return true;
    }
    app.sketch.dim.rename.take().is_some() || app.sketch.dim.drag.take().is_some()
}

/// Cancel in the over-constraint question: the dimension goes, and does not
/// come back with a redo (when something else was done since, it is only
/// deleted).
fn cancel_prompt(app: &mut CadApp) {
    let Some(p) = app.sketch.dim.prompt.take() else {
        return;
    };
    if app.session.document.undo_depth() == p.undo_depth + 1 {
        app.session.document.rollback_to(p.undo_depth);
        app.session.regenerate();
    } else if let Err(e) = app.run(
        "sketch.delete",
        json!({"constraints": [p.constraint.0], "entities": []}),
    ) {
        app.sketch.say(e.to_string());
        return;
    }
    app.sketch.say("The dimension was not added");
}

// ---------------------------------------------------------------------
// Right-click menu
// ---------------------------------------------------------------------

/// What a dimension entry of the right-click menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DimAction {
    /// While placing: measure in this orientation.
    Orient(Orientation),
    /// While placing: a radius or a diameter.
    PlaceRadial(Radial),
    /// While placing: make the dimension driven (or driving again).
    PlaceDriven(bool),
    /// Open the value box of a dimension.
    Edit(ConstraintId),
    /// Driven to driving or back (Toggle Driven / Toggle Driving).
    ToggleDriven(ConstraintId),
    /// Switch a radius dimension to a diameter or back.
    SetRadial(ConstraintId, Radial),
    /// Rename the dimension's parameter.
    Rename(ConstraintId),
}

fn entry(label: impl Into<String>, action: DimAction) -> MenuEntry {
    MenuEntry {
        label: label.into(),
        shortcut: String::new(),
        action: Some(MenuAction::Dimension(action)),
        enabled: true,
        children: Vec::new(),
        separator: false,
    }
}

/// The dimension entries of the right-click menu: the placing choices while
/// the Dimension tool has picks, and the actions on one selected
/// dimension.
pub(super) fn menu_entries(app: &CadApp) -> Vec<MenuEntry> {
    let mut v = Vec::new();
    let Some(sk) = app.sketch_ref() else {
        return v;
    };
    if app.sketch.tool == SketchTool::Dimension
        && let Some(first) = app.sketch.dim_first
    {
        let st = &app.sketch.dim;
        let cursor = app
            .sketch
            .hover_uv
            .or_else(|| sk.point(first).ok())
            .unwrap_or_default();
        let kind = pending(sk, first, st.second, cursor, st.opts).map(|p| p.kind);
        match kind {
            Ok(
                ConstraintKind::Length(..)
                | ConstraintKind::Distance(..)
                | ConstraintKind::HorizontalDistance(..)
                | ConstraintKind::VerticalDistance(..),
            ) => {
                for (label, o) in [
                    ("Horizontal Dimension", Orientation::Horizontal),
                    ("Vertical Dimension", Orientation::Vertical),
                    ("Aligned Dimension", Orientation::Aligned),
                ] {
                    v.push(entry(label, DimAction::Orient(o)));
                }
            }
            Ok(ConstraintKind::Radius(..) | ConstraintKind::Diameter(..)) => {
                v.push(entry("Radius", DimAction::PlaceRadial(Radial::Radius)));
                v.push(entry("Diameter", DimAction::PlaceRadial(Radial::Diameter)));
            }
            _ => {}
        }
        v.push(if st.driven {
            entry("Place as Driving", DimAction::PlaceDriven(false))
        } else {
            entry("Place as Driven", DimAction::PlaceDriven(true))
        });
    } else if let [cid] = app.session.selection.sketch_constraints.as_slice()
        && let Some(c) = sk.constraints.get(cid).filter(|c| c.kind.is_dimension())
    {
        let name = app
            .session
            .active_sketch
            .and_then(|s| app.session.document.dimension_name(s, *cid))
            .unwrap_or("dimension")
            .to_string();
        v.push(MenuEntry {
            label: format!("Dimension {name}"),
            shortcut: String::new(),
            action: None,
            enabled: false,
            children: Vec::new(),
            separator: false,
        });
        if !c.driven {
            v.push(entry("Edit Dimension", DimAction::Edit(*cid)));
        }
        v.push(if c.driven {
            // The glyph menu puts a deleted offset dimension back.
            let label = if matches!(c.kind, ConstraintKind::Offset(..)) {
                "Add Offset Dimension"
            } else {
                "Toggle Driving"
            };
            entry(label, DimAction::ToggleDriven(*cid))
        } else {
            entry("Toggle Driven", DimAction::ToggleDriven(*cid))
        });
        match c.kind {
            ConstraintKind::Radius(..) => v.push(entry(
                "Diameter",
                DimAction::SetRadial(*cid, Radial::Diameter),
            )),
            ConstraintKind::Diameter(..) => {
                v.push(entry("Radius", DimAction::SetRadial(*cid, Radial::Radius)))
            }
            _ => {}
        }
        v.push(entry("Rename", DimAction::Rename(*cid)));
    }
    if let Some(e) = v.first_mut() {
        e.separator = true;
    }
    v
}

/// Screen position of a dimension's label from the last frame (or the
/// middle of the viewport).
fn label_screen_pos(app: &CadApp, cid: ConstraintId) -> Pos2 {
    app.sketch
        .dim_labels
        .iter()
        .find(|(c, _)| *c == cid)
        .map(|(_, r)| r.center())
        .unwrap_or(app.viewport_rect.center())
}

/// Runs a dimension entry of the right-click menu.
pub(super) fn apply_menu(app: &mut CadApp, action: DimAction) {
    let Some(sketch_id) = app.session.active_sketch else {
        return;
    };
    let say_err = |app: &mut CadApp, r: Result<Value, cad_api::ApiError>| {
        if let Err(e) = r {
            app.sketch.say(e.to_string());
        }
    };
    match action {
        DimAction::Orient(o) => app.sketch.dim.opts.orientation = Some(o),
        DimAction::PlaceRadial(r) => app.sketch.dim.opts.radial = Some(r),
        DimAction::PlaceDriven(d) => app.sketch.dim.driven = d,
        DimAction::Edit(cid) => {
            let pos = label_screen_pos(app, cid);
            open_dim_edit(app, sketch_id, cid, pos);
        }
        DimAction::ToggleDriven(cid) => {
            let driven = app
                .sketch_ref()
                .and_then(|sk| sk.constraints.get(&cid))
                .is_some_and(|c| c.driven);
            let r = app.run(
                "sketch.set_dimension",
                json!({"constraint": cid.0, "driven": !driven}),
            );
            say_err(app, r);
        }
        DimAction::SetRadial(cid, to) => {
            let r = app.run(
                "sketch.set_dimension",
                json!({"constraint": cid.0, "kind": to.arg()}),
            );
            say_err(app, r);
        }
        DimAction::Rename(cid) => {
            let text = app
                .session
                .document
                .dimension_name(sketch_id, cid)
                .unwrap_or_default()
                .to_string();
            app.sketch.dim.rename = Some(Rename {
                constraint: cid,
                text,
                pos: label_screen_pos(app, cid),
                fresh: true,
                error: None,
            });
        }
    }
}

// ---------------------------------------------------------------------
// Value box, rename input, over-constraint prompt
// ---------------------------------------------------------------------

/// The windows of the dimension interaction: the value box, the rename
/// input, the over-constraint question and the tooltip of the hovered
/// dimension.
pub(super) fn show_overlays(app: &mut CadApp, ctx: &egui::Context) {
    show_dim_edit(app, ctx);
    show_rename(app, ctx);
    show_prompt(app, ctx);
    show_tip(app, ctx);
}

/// Can a dimension take `text` (spec 6.4): a number (degrees for an
/// angle), an expression of parameters and dimensions, or `Name=expression`
/// for a new user parameter? `in_use` says whether a name is taken, `env`
/// gives parameter values, `own` is the dimension's own name (it cannot
/// refer to itself). Returns the value in millimetres or degrees, or why
/// the text is refused.
#[cfg(test)]
pub fn check_value(
    text: &str,
    angle: bool,
    signed: bool,
    own: Option<&str>,
    in_use: &dyn Fn(&str) -> bool,
    env: &dyn Fn(&str) -> Option<cad_doc::Value>,
) -> Result<f64, String> {
    check_value_with_settings(
        text,
        angle,
        signed,
        own,
        in_use,
        env,
        cad_doc::DocumentSettings::default(),
    )
}

fn check_value_with_settings(
    text: &str,
    angle: bool,
    signed: bool,
    own: Option<&str>,
    in_use: &dyn Fn(&str) -> bool,
    env: &dyn Fn(&str) -> Option<cad_doc::Value>,
    settings: cad_doc::DocumentSettings,
) -> Result<f64, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Type a value or an expression".into());
    }
    let rhs = match inline_definition(text) {
        Some((name, rhs)) => {
            if !cad_doc::model_params::is_valid_name(name) {
                return Err(format!("'{name}' cannot name a parameter"));
            }
            if in_use(name) {
                return Err(format!("'{name}' already exists: type {name} to use it"));
            }
            if rhs.is_empty() {
                return Err("Type a value after '='".into());
            }
            rhs
        }
        None => text,
    };
    let e = cad_doc::Expr::parse(rhs).map_err(|e| e.to_string())?;
    if let Some(own) = own
        && e.references().iter().any(|r| r == own)
    {
        return Err(format!("{own} cannot refer to itself"));
    }
    let val = settings
        .parse_input(rhs, if angle { Unit::Angle } else { Unit::Length }, env)
        .map_err(|e| e.to_string())?;
    let v = if angle {
        crate::document_settings::degrees(val.value)
    } else {
        val.value
    };
    if !v.is_finite() {
        return Err("Not a finite number".into());
    }
    if v.abs() >= MAX_TYPED {
        return Err(format!("Must be smaller than {MAX_TYPED:e}"));
    }
    if !angle && v.abs() <= Tolerance::default().linear {
        return Err("Must not be zero".into());
    }
    if !angle && !signed && v < 0.0 {
        return Err("A length must be positive".into());
    }
    Ok(v)
}

/// Checks the text of the value box against its dimension.
fn check_edit(app: &CadApp, de: &DimEdit) -> Result<f64, String> {
    let doc = &app.session.document;
    let sketch = app.session.active_sketch.ok_or("No active sketch")?;
    let sf = doc.sketch(sketch).map_err(|e| e.to_string())?;
    let c = sf
        .sketch
        .constraints
        .get(&de.constraint)
        .ok_or("The dimension is gone")?;
    let signed = matches!(
        c.kind,
        ConstraintKind::HorizontalDistance(..) | ConstraintKind::VerticalDistance(..)
    );
    let values = doc.parameter_values();
    let env = cad_doc::expr::map_env(values);
    check_value_with_settings(
        &de.text,
        c.kind.is_angle(),
        signed,
        sf.dimension_name(de.constraint),
        &|n| cad_doc::model_params::name_in_use(doc.def(), n),
        &env,
        doc.settings(),
    )
}

/// Applies the value box: scales the sketch first when it is the first
/// dimension and the option is on, then sets the value; a new dimension's
/// value joins the undo step that made it (when nothing else was done in
/// between). A refused value changes nothing.
fn apply_edit(app: &mut CadApp, de: &DimEdit, value: f64) -> Result<(), String> {
    let text = de.text.trim();
    let arg = json!(text);
    let before = app.session.document.undo_depth();
    let join = de.created.filter(|d| d + 1 == before);
    let scaled = de.scale_sketch && scale_sketch_to(app, de.constraint, value);
    let r = app.run(
        "sketch.set_dimension",
        json!({"constraint": de.constraint.0, "value": arg}),
    );
    match r {
        Ok(_) => {
            if let Some(d) = join {
                app.session.document.collapse_undo(d);
            }
            if scaled {
                fit_sketch_if_outside(app);
            }
            Ok(())
        }
        Err(e) => {
            if app.session.document.undo_depth() > before {
                app.session.document.rollback_to(before);
                app.session.regenerate();
            }
            Err(e.to_string())
        }
    }
}

/// Scales every entity of the active sketch about the origin so that the
/// dimension `cid` gets `target` (Scale entire sketch at first dimension).
/// Returns whether anything was scaled.
fn scale_sketch_to(app: &mut CadApp, cid: ConstraintId, target: f64) -> bool {
    let Some(sk) = app.sketch_ref() else {
        return false;
    };
    let Some(c) = sk.constraints.get(&cid) else {
        return false;
    };
    if c.kind.is_angle() || c.driven {
        return false;
    }
    let Some(now) = c.kind.value() else {
        return false;
    };
    let factor = target / now;
    if !factor.is_finite() || factor <= 0.0 || (factor - 1.0).abs() <= 1e-12 {
        return false;
    }
    let entities: Vec<u32> = sk
        .entities
        .keys()
        .filter(|e| !sk.is_reference(**e))
        .map(|e| e.0)
        .collect();
    match app.run(
        "sketch.scale",
        json!({"factor": factor, "point": [0.0, 0.0], "entities": entities}),
    ) {
        Ok(r) => r["status"] != "blocked",
        Err(e) => {
            app.sketch.say(e.to_string());
            false
        }
    }
}

/// Fits the view to the active sketch when part of it left the screen
/// (after it was scaled).
fn fit_sketch_if_outside(app: &mut CadApp) {
    let Some((sketch_id, frame)) = active_frame(app) else {
        return;
    };
    let Some(bb) = app
        .session
        .document
        .solved_sketch(sketch_id)
        .map(|s| s.sketch.bbox())
    else {
        return;
    };
    if bb.is_empty() {
        return;
    }
    let corners = [
        frame.uv_to_world(bb.min),
        frame.uv_to_world(bb.max),
        frame.uv_to_world(Vec2::new(bb.min.x, bb.max.y)),
        frame.uv_to_world(Vec2::new(bb.max.x, bb.min.y)),
    ];
    let vp = app.camera.viewport;
    let outside = corners.iter().any(|c| match app.camera.project(*c) {
        Some((p, _)) => p.x < 0.0 || p.y < 0.0 || p.x > vp.x || p.y > vp.y,
        None => true,
    });
    if outside {
        let b3 = cad_math::Aabb3::from_points(corners);
        app.camera.fit(b3.min, b3.max);
    }
}

fn show_dim_edit(app: &mut CadApp, ctx: &egui::Context) {
    use egui::text::{CCursor, CCursorRange};
    let Some(mut de) = app.sketch.dim_edit.take() else {
        return;
    };
    // An undo can take the dimension away.
    let alive = app
        .sketch_ref()
        .is_some_and(|sk| sk.constraints.contains_key(&de.constraint));
    if !alive {
        return;
    }
    let mut keep = true;
    let mut commit = false;
    let mut changed = false;
    let id = egui::Id::new("dim_edit_text");
    let red = Color32::from_rgb(255, 120, 100);
    egui::Area::new(egui::Id::new("dim_edit"))
        .fixed_pos(de.pos + vec2(8.0, -10.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let mut edit = egui::TextEdit::singleline(&mut de.text)
                        .id(id)
                        .desired_width(110.0)
                        .hint_text("value or expression");
                    if de.error.is_some() {
                        edit = edit.text_color(red);
                    }
                    let out = edit.show(ui);
                    if de.fresh || de.refocus {
                        // Focus the box; a new box has its text selected so
                        // typing replaces the old value, an inserted name
                        // leaves the cursor at the end.
                        out.response.request_focus();
                        let len = de.text.chars().count();
                        let mut st = out.state.clone();
                        let from = if de.fresh { 0 } else { len };
                        st.cursor.set_char_range(Some(CCursorRange::two(
                            CCursor::new(from),
                            CCursor::new(len),
                        )));
                        st.store(ui.ctx(), id);
                        de.fresh = false;
                        de.refocus = false;
                        ui.ctx().request_repaint();
                    }
                    changed = out.response.changed();
                    if out.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        commit = true;
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        keep = false;
                    }
                    if ui.small_button("\u{2714}").clicked() {
                        commit = true;
                    }
                });
                if let Some(e) = &de.error {
                    ui.label(RichText::new(e).small().color(red));
                }
            });
        });
    if changed {
        de.typed = true;
        de.error = check_edit(app, &de).err();
    }
    if commit && keep && !de.typed {
        // Nothing typed: the dimension keeps the value it has.
        keep = false;
    } else if commit && keep {
        match check_edit(app, &de) {
            Ok(value) => match apply_edit(app, &de, value) {
                Ok(()) => keep = false,
                Err(e) => {
                    app.sketch.say(e.clone());
                    de.error = Some(e);
                    de.refocus = true;
                }
            },
            Err(e) => {
                // Keep editing until the text is valid (DIM-12).
                de.error = Some(e);
                de.refocus = true;
            }
        }
    }
    if keep {
        app.sketch.dim_edit = Some(de);
    }
}

fn show_rename(app: &mut CadApp, ctx: &egui::Context) {
    use egui::text::{CCursor, CCursorRange};
    let Some(mut r) = app.sketch.dim.rename.take() else {
        return;
    };
    let mut keep = true;
    let mut commit = false;
    let id = egui::Id::new("dim_rename_text");
    egui::Area::new(egui::Id::new("dim_rename"))
        .fixed_pos(r.pos + vec2(8.0, -10.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Name").small());
                    let out = egui::TextEdit::singleline(&mut r.text)
                        .id(id)
                        .desired_width(90.0)
                        .show(ui);
                    if r.fresh {
                        out.response.request_focus();
                        let len = r.text.chars().count();
                        let mut st = out.state.clone();
                        st.cursor.set_char_range(Some(CCursorRange::two(
                            CCursor::new(0),
                            CCursor::new(len),
                        )));
                        st.store(ui.ctx(), id);
                        r.fresh = false;
                        ui.ctx().request_repaint();
                    }
                    if out.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        commit = true;
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        keep = false;
                    }
                    if ui.small_button("\u{2714}").clicked() {
                        commit = true;
                    }
                });
                if let Some(e) = &r.error {
                    ui.label(
                        RichText::new(e)
                            .small()
                            .color(Color32::from_rgb(255, 120, 100)),
                    );
                }
            });
        });
    if commit && keep {
        match app.run(
            "sketch.rename_dimension",
            json!({"constraint": r.constraint.0, "name": r.text.trim()}),
        ) {
            Ok(_) => keep = false,
            Err(e) => {
                r.error = Some(e.to_string());
                r.fresh = true;
            }
        }
    }
    if keep {
        app.sketch.dim.rename = Some(r);
    }
}

/// The text of the over-constraint question (spec 5.6, 6.5).
pub const OVER_CONSTRAINED: &str =
    "This dimension would over-constrain the sketch. Make it driven?";

fn show_prompt(app: &mut CadApp, ctx: &egui::Context) {
    if app.sketch.dim.prompt.is_none() {
        return;
    }
    let mut answer = None;
    egui::Window::new("Sketch Dimension")
        .id(egui::Id::new("dim_over_constrained"))
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.label(OVER_CONSTRAINED);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("OK").clicked() {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
            });
        });
    if answer.is_none()
        && !ctx.egui_wants_keyboard_input()
        && ctx.input(|i| super::key_down(i, egui::Key::Enter))
    {
        answer = Some(true);
    }
    match answer {
        Some(true) => {
            app.sketch.dim.prompt = None;
            app.sketch
                .say("Added as a driven dimension: it measures the geometry");
        }
        Some(false) => cancel_prompt(app),
        None => {}
    }
}

/// The tooltip of the dimension under the pointer: name, kind, value or
/// expression, driven or driving.
fn show_tip(app: &CadApp, ctx: &egui::Context) {
    let (Some(cid), Some(sketch_id)) = (app.sketch.dim.hover, app.session.active_sketch) else {
        return;
    };
    if app.sketch.dim.drag.is_some() {
        return;
    }
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let (Some(sk), Ok(sf)) = (app.sketch_ref(), app.session.document.sketch(sketch_id)) else {
        return;
    };
    let Some(c) = sk.constraints.get(&cid) else {
        return;
    };
    let value = label_text_settings(
        &c.kind,
        c.kind.value().unwrap_or(0.0),
        None,
        false,
        false,
        app.session.document.settings(),
    );
    let unit = if !c.kind.is_angle()
        && app.session.document.settings().length_unit == cad_doc::LengthUnit::Millimeter
    {
        " mm"
    } else {
        ""
    };
    let mut text = format!(
        "{} \u{b7} {}",
        sf.dimension_name(cid).unwrap_or("dimension"),
        c.kind.name()
    );
    match sf.dimension_expression(cid) {
        Some(e) => text.push_str(&format!("\n{e} = {value}{unit}")),
        None => text.push_str(&format!("\n{value}{unit}")),
    }
    if c.driven {
        text.push_str("\nDriven: measures the geometry");
    }
    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("dim_tip"));
    let painter = ctx.layer_painter(layer);
    let galley = painter.layout_no_wrap(text, FontId::proportional(12.0), Color32::WHITE);
    let p = pos + vec2(14.0, 18.0);
    let r = Rect::from_min_size(p, galley.size() + vec2(8.0, 4.0));
    painter.rect_filled(r, 3.0, Color32::from_rgba_premultiplied(20, 20, 24, 225));
    painter.galley(p + vec2(4.0, 2.0), galley, Color32::WHITE);
}

//! The constraint tools (`docs/behaviour/sketch.md` 5.1 to 5.3):
//! which entities each geometric constraint takes, in which order, and the
//! constraints a set of picks makes.
//!
//! [`evaluate`] judges the picks of a tool in the order they were made: they
//! need more picks, are complete (with the constraints to add and the picks
//! that stay still while the sketch is solved: the first pick is the
//! reference and later picks move, a midpoint goes to its curve), or cannot
//! be used, with the reason in words for the status bar. The command layer
//! (`sketch.constrain`) and the application's tools and menus share it, so a
//! constraint is offered exactly when the command takes it and a wrong pick
//! is refused with the same message everywhere.

use crate::constraint::ConstraintKind;
use crate::entity::{Entity, EntityId, Sketch};

/// A geometric constraint tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConstraintTool {
    /// Horizontal/Vertical: each line becomes horizontal or
    /// vertical, whichever is nearer its direction; of two points the second
    /// lines up with the first, horizontally or vertically.
    HorizontalVertical,
    /// Lines (or ellipse axes) horizontal, or two points at one height.
    Horizontal,
    /// Lines (or ellipse axes) vertical, or two points one above the other.
    Vertical,
    /// Two points become one, or a point goes onto a curve.
    Coincident,
    /// A point onto a curve (Coincident with a point and a curve).
    PointOnCurve,
    /// A line and an arc or circle, or two arcs or circles, touch.
    Tangent,
    /// The later picks take the length (lines) or the radius (arcs and
    /// circles) of the first.
    Equal,
    /// Two lines.
    Parallel,
    /// Two lines, or a line and an arc or circle (the line runs through its
    /// centre).
    Perpendicular,
    /// Fix/UnFix: the picks are locked where they are (the caller decides
    /// between fixing and releasing, see [`is_fixed`]).
    Fix,
    /// A point goes to the middle of a line or arc.
    Midpoint,
    /// The later circles, arcs and ellipses take the centre of the first.
    Concentric,
    /// The later lines go onto the line of the first.
    Collinear,
    /// Two points, lines or arcs/circles mirror each other about a line.
    Symmetry,
    /// Curvature (G2) continuity where a control point spline or a conic
    /// meets another curve end to end.
    Curvature,
}

/// What a set of picks amounts to.
#[derive(Clone, Debug, PartialEq)]
pub enum Picks {
    /// Usable so far; the hint asks for the next pick.
    More(&'static str),
    /// Complete.
    Done {
        /// The constraints to add.
        constraints: Vec<ConstraintKind>,
        /// The picks that should stay where they are while the sketch is
        /// solved (the references).
        anchors: Vec<EntityId>,
    },
    /// The last pick cannot be used: why.
    Refused(String),
}

impl Picks {
    /// Are the picks complete?
    pub fn is_done(&self) -> bool {
        matches!(self, Picks::Done { .. })
    }
}

impl ConstraintTool {
    /// The CONSTRAINTS panel, in its order (spec 5.1).
    pub const PANEL: [ConstraintTool; 12] = [
        ConstraintTool::HorizontalVertical,
        ConstraintTool::Coincident,
        ConstraintTool::Tangent,
        ConstraintTool::Equal,
        ConstraintTool::Parallel,
        ConstraintTool::Perpendicular,
        ConstraintTool::Fix,
        ConstraintTool::Midpoint,
        ConstraintTool::Concentric,
        ConstraintTool::Collinear,
        ConstraintTool::Symmetry,
        ConstraintTool::Curvature,
    ];

    /// The name of the tool shown to the user.
    pub fn name(self) -> &'static str {
        use ConstraintTool::*;
        match self {
            HorizontalVertical => "Horizontal/Vertical",
            Horizontal => "Horizontal",
            Vertical => "Vertical",
            Coincident => "Coincident",
            PointOnCurve => "Point on curve",
            Tangent => "Tangent",
            Equal => "Equal",
            Parallel => "Parallel",
            Perpendicular => "Perpendicular",
            Fix => "Fix/UnFix",
            Midpoint => "Midpoint",
            Concentric => "Concentric",
            Collinear => "Collinear",
            Symmetry => "Symmetry",
            Curvature => "Curvature",
        }
    }

    /// The `kind` of `sketch.constrain` that applies the tool.
    pub fn kind(self) -> &'static str {
        use ConstraintTool::*;
        match self {
            HorizontalVertical => "horizontal_vertical",
            Horizontal => "horizontal",
            Vertical => "vertical",
            Coincident => "coincident",
            PointOnCurve => "point_on_curve",
            Tangent => "tangent",
            Equal => "equal",
            Parallel => "parallel",
            Perpendicular => "perpendicular",
            Fix => "fix",
            Midpoint => "midpoint",
            Concentric => "concentric",
            Collinear => "collinear",
            Symmetry => "symmetric",
            Curvature => "curvature",
        }
    }

    /// The tool of a `sketch.constrain` kind (case, spaces, `-` and `/`
    /// do not matter; a few aliases are accepted). `None` for dimensions and
    /// unknown kinds.
    pub fn from_kind(kind: &str) -> Option<ConstraintTool> {
        use ConstraintTool::*;
        let k = kind
            .trim()
            .to_ascii_lowercase()
            .replace([' ', '-', '/'], "_");
        Some(match k.as_str() {
            "horizontal_vertical" | "hv" | "horizontal_or_vertical" => HorizontalVertical,
            "horizontal" => Horizontal,
            "vertical" => Vertical,
            "coincident" => Coincident,
            "point_on_curve" | "on_curve" => PointOnCurve,
            "tangent" => Tangent,
            "equal" => Equal,
            "parallel" => Parallel,
            "perpendicular" => Perpendicular,
            "fix" | "fixed" | "lock" => Fix,
            "midpoint" => Midpoint,
            "concentric" => Concentric,
            "collinear" | "colinear" => Collinear,
            "symmetric" | "symmetry" => Symmetry,
            "curvature" | "smooth" | "g2" => Curvature,
            _ => return None,
        })
    }

    /// What the tool takes, in the words of the spec's table (5.3).
    pub fn takes(self) -> &'static str {
        use ConstraintTool::*;
        match self {
            HorizontalVertical | Horizontal | Vertical => "a line, or two points",
            Coincident => "two points, or a point and a curve",
            PointOnCurve => "a point and a line, arc, circle or ellipse",
            Tangent => {
                "a line, arc or circle and an arc or circle it touches, or a spline or conic \
                 and a curve ending where it does"
            }
            Equal => {
                "lines (lengths) or arcs and circles (radii): the first, then the ones that take its size"
            }
            Parallel => "two lines",
            Perpendicular => "two lines, or a line and an arc or circle",
            Fix => "any sketch geometry",
            Midpoint => "a point, then a line or arc",
            Concentric => "two or more circles, arcs or ellipses",
            Collinear => "two or more lines",
            Symmetry => "two points, lines or arcs/circles, then the line of symmetry",
            Curvature => {
                "a control point spline or a conic and a line, arc, conic or control point \
                 spline that ends where it does"
            }
        }
    }

    /// Does the first pick stay the reference for every later pick? A tool
    /// run of Equal, Concentric or Collinear goes on with it after each
    /// constraint (spec 5.3, CST-03).
    pub fn keeps_reference(self) -> bool {
        matches!(
            self,
            ConstraintTool::Equal | ConstraintTool::Concentric | ConstraintTool::Collinear
        )
    }

    /// The hint for the first pick.
    pub fn first_hint(self) -> &'static str {
        use ConstraintTool::*;
        match self {
            HorizontalVertical | Horizontal | Vertical => "Click a line, or two points",
            Coincident => "Click a point, or a curve and then a point",
            PointOnCurve => "Click a point and a curve",
            Tangent => "Click a line, arc or circle",
            Equal => "Click the line, arc or circle whose size the others take",
            Parallel => "Click the first line",
            Perpendicular => "Click a line",
            Fix => "Click the geometry to fix or release",
            Midpoint => "Click a point, then a line or arc",
            Concentric => "Click the circle, arc or ellipse whose centre the others take",
            Collinear => "Click the line the others go onto",
            Symmetry => "Click the first point, line, arc or circle",
            Curvature => "Click a control point spline or a conic",
        }
    }
}

/// What a pick is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Point,
    Line,
    Circle,
    Arc,
    Ellipse,
    Spline,
    Conic,
}

impl Class {
    fn of(sk: &Sketch, id: EntityId) -> Option<Class> {
        Some(match sk.entities.get(&id)? {
            Entity::Point { .. } => Class::Point,
            Entity::Line { .. } => Class::Line,
            Entity::Circle { .. } => Class::Circle,
            Entity::Arc { .. } => Class::Arc,
            Entity::Ellipse { .. } => Class::Ellipse,
            Entity::Spline { .. } => Class::Spline,
            Entity::Conic { .. } => Class::Conic,
        })
    }

    /// A circle or an arc (the curves with a radius).
    fn round(self) -> bool {
        matches!(self, Class::Circle | Class::Arc)
    }

    /// A curve a point can lie on.
    fn carries_points(self) -> bool {
        matches!(
            self,
            Class::Line | Class::Circle | Class::Arc | Class::Ellipse
        )
    }

    fn word(self) -> &'static str {
        match self {
            Class::Point => "a point",
            Class::Line => "a line",
            Class::Circle => "a circle",
            Class::Arc => "an arc",
            Class::Ellipse => "an ellipse",
            Class::Spline => "a spline",
            Class::Conic => "a conic",
        }
    }
}

/// Is the entity fixed (a Fix/UnFix on the entity itself)?
pub fn is_fixed(sk: &Sketch, id: EntityId) -> bool {
    sk.constraints
        .values()
        .any(|c| !c.suppressed && c.kind == ConstraintKind::Fix(id))
}

/// `Name takes ... (not a circle)`.
fn refuse(tool: ConstraintTool, got: Class) -> Picks {
    Picks::Refused(format!(
        "{} takes {} (not {})",
        tool.name(),
        tool.takes(),
        got.word()
    ))
}

/// `Name takes ...`.
fn refuse_count(tool: ConstraintTool) -> Picks {
    Picks::Refused(format!("{} takes {}", tool.name(), tool.takes()))
}

fn done(constraints: Vec<ConstraintKind>, anchors: Vec<EntityId>) -> Picks {
    Picks::Done {
        constraints,
        anchors,
    }
}

/// Does `curve` own the point `p` (an end point or the centre)?
fn owns(sk: &Sketch, curve: EntityId, p: EntityId) -> bool {
    sk.entities
        .get(&curve)
        .is_some_and(|e| e.points().contains(&p))
}

/// The direction a line or an ellipse's major axis runs in.
fn axis_dir(sk: &Sketch, id: EntityId) -> Option<cad_math::Vec2> {
    match sk.entities.get(&id)? {
        Entity::Line { start, end } => Some(sk.point(*end).ok()? - sk.point(*start).ok()?),
        Entity::Ellipse { center, major, .. } => {
            Some(sk.point(*major).ok()? - sk.point(*center).ok()?)
        }
        _ => None,
    }
}

/// Judges the picks of `tool`, in the order they were made (see the module
/// documentation).
pub fn evaluate(sk: &Sketch, tool: ConstraintTool, picks: &[EntityId]) -> Picks {
    use ConstraintTool::*;
    let mut class = Vec::with_capacity(picks.len());
    for (i, p) in picks.iter().enumerate() {
        let Some(c) = Class::of(sk, *p) else {
            return Picks::Refused(format!("entity {} does not exist in the sketch", p.0));
        };
        if picks[..i].contains(p) {
            return Picks::Refused("That is picked already".into());
        }
        class.push(c);
    }
    if picks.is_empty() {
        return Picks::More(tool.first_hint());
    }
    match tool {
        HorizontalVertical | Horizontal | Vertical => horizontal_vertical(sk, tool, picks, &class),
        Coincident | PointOnCurve => coincident(sk, tool, picks, &class),
        Tangent => tangent(sk, tool, picks, &class),
        Equal => same_size(tool, picks, &class),
        Parallel => match class.as_slice() {
            [Class::Line] => Picks::More("Click the second line"),
            [Class::Line, Class::Line] => done(
                vec![ConstraintKind::Parallel(picks[0], picks[1])],
                vec![picks[0]],
            ),
            _ => first_wrong(tool, &class, |c| c == Class::Line),
        },
        Perpendicular => match class.as_slice() {
            [Class::Line] => Picks::More("Click the second line, or an arc or circle"),
            [c] if c.round() => Picks::More("Click the line"),
            [a, b]
                if (*a == Class::Line && (*b == Class::Line || b.round()))
                    || (a.round() && *b == Class::Line) =>
            {
                done(
                    vec![ConstraintKind::Perpendicular(picks[0], picks[1])],
                    vec![picks[0]],
                )
            }
            [a, b] if a.round() && b.round() => Picks::Refused(format!(
                "{} takes {} (not two arcs or circles)",
                tool.name(),
                tool.takes()
            )),
            _ => first_wrong(tool, &class, |c| c == Class::Line || c.round()),
        },
        Fix => {
            if let Some(p) = picks.iter().find(|p| sk.is_reference(**p)) {
                return Picks::Refused(format!(
                    "entity {} is projected geometry, which is fixed already",
                    p.0
                ));
            }
            done(
                picks.iter().map(|p| ConstraintKind::Fix(*p)).collect(),
                Vec::new(),
            )
        }
        Midpoint => midpoint(sk, tool, picks, &class),
        Concentric => {
            let fits = |c: Class| c.round() || c == Class::Ellipse;
            if let Some(c) = class.iter().find(|c| !fits(**c)) {
                return refuse(tool, *c);
            }
            if picks.len() == 1 {
                return Picks::More("Click the circles, arcs or ellipses that take its centre");
            }
            let centre = |e: EntityId| sk.center_of(e);
            if picks[1..].iter().any(|e| centre(*e) == centre(picks[0])) {
                return Picks::Refused("They share a centre already".into());
            }
            done(
                picks[1..]
                    .iter()
                    .map(|e| ConstraintKind::Concentric(picks[0], *e))
                    .collect(),
                vec![picks[0]],
            )
        }
        Collinear => {
            if let Some(c) = class.iter().find(|c| **c != Class::Line) {
                return refuse(tool, *c);
            }
            if picks.len() == 1 {
                return Picks::More("Click the lines that go onto its line");
            }
            done(
                picks[1..]
                    .iter()
                    .map(|e| ConstraintKind::Collinear(picks[0], *e))
                    .collect(),
                vec![picks[0]],
            )
        }
        Symmetry => symmetry(tool, picks, &class),
        Curvature => curvature(sk, tool, picks, &class),
    }
}

/// The refusal for the first pick that `fits` rejects, else for the number
/// of picks.
fn first_wrong(tool: ConstraintTool, class: &[Class], fits: impl Fn(Class) -> bool) -> Picks {
    match class.iter().find(|c| !fits(**c)) {
        Some(c) => refuse(tool, *c),
        None => refuse_count(tool),
    }
}

fn horizontal_vertical(
    sk: &Sketch,
    tool: ConstraintTool,
    picks: &[EntityId],
    class: &[Class],
) -> Picks {
    use ConstraintKind as K;
    let axial = |c: &Class| matches!(c, Class::Line | Class::Ellipse);
    if class.iter().all(axial) {
        let mut out = Vec::new();
        for &l in picks {
            let horizontal = match tool {
                ConstraintTool::Horizontal => true,
                ConstraintTool::Vertical => false,
                _ => axis_dir(sk, l).is_none_or(|d| d.x.abs() >= d.y.abs()),
            };
            out.push(if horizontal {
                K::Horizontal(l)
            } else {
                K::Vertical(l)
            });
        }
        return done(out, Vec::new());
    }
    match class {
        [Class::Point] => Picks::More("Click the second point"),
        [Class::Point, Class::Point] => {
            let (a, b) = (picks[0], picks[1]);
            let horizontal = match tool {
                ConstraintTool::Horizontal => true,
                ConstraintTool::Vertical => false,
                _ => match (sk.point(a), sk.point(b)) {
                    (Ok(pa), Ok(pb)) => (pb.x - pa.x).abs() >= (pb.y - pa.y).abs(),
                    _ => true,
                },
            };
            // The second point lines up with the first.
            let k = if horizontal {
                K::HorizontalPoints(a, b)
            } else {
                K::VerticalPoints(a, b)
            };
            done(vec![k], vec![a])
        }
        _ if class.iter().all(|c| *c == Class::Point) => refuse_count(tool),
        _ => match class.iter().find(|c| !axial(c) && **c != Class::Point) {
            Some(c) => refuse(tool, *c),
            None => Picks::Refused(format!(
                "{} takes lines, or two points (not lines and points together)",
                tool.name()
            )),
        },
    }
}

fn coincident(sk: &Sketch, tool: ConstraintTool, picks: &[EntityId], class: &[Class]) -> Picks {
    let on = |p: EntityId, c: EntityId| -> Picks {
        if owns(sk, c, p) {
            return Picks::Refused("The point belongs to that curve already".into());
        }
        done(vec![ConstraintKind::PointOnCurve(p, c)], vec![picks[0]])
    };
    match class {
        [Class::Spline] | [Class::Point, Class::Spline] | [Class::Spline, Class::Point] => {
            Picks::Refused("A point on a spline is not supported yet".into())
        }
        [Class::Point] if tool == ConstraintTool::PointOnCurve => Picks::More("Click the curve"),
        [Class::Point] => Picks::More("Click a second point, or a curve"),
        [c] if c.carries_points() => Picks::More("Click the point that goes onto it"),
        [Class::Point, Class::Point] if tool == ConstraintTool::PointOnCurve => Picks::Refused(
            format!("{} takes {} (not two points)", tool.name(), tool.takes()),
        ),
        [Class::Point, Class::Point] => done(
            vec![ConstraintKind::Coincident(picks[0], picks[1])],
            vec![picks[0]],
        ),
        [Class::Point, c] if c.carries_points() => on(picks[0], picks[1]),
        [c, Class::Point] if c.carries_points() => on(picks[1], picks[0]),
        [a, b] if *a != Class::Point && *b != Class::Point => Picks::Refused(format!(
            "{} takes {} (not two curves)",
            tool.name(),
            tool.takes()
        )),
        _ => refuse_count(tool),
    }
}

fn tangent(sk: &Sketch, tool: ConstraintTool, picks: &[EntityId], class: &[Class]) -> Picks {
    if let Some(i) = class
        .iter()
        .position(|c| matches!(c, Class::Spline | Class::Conic))
    {
        return spline_tangent(sk, tool, picks, class, i);
    }
    let curve = |c: Class| c == Class::Line || c.round();
    if let Some(c) = class.iter().find(|c| !curve(**c)) {
        return match c {
            Class::Ellipse | Class::Spline => {
                Picks::Refused("Tangent to an ellipse or a spline is not supported yet".into())
            }
            _ => refuse(tool, *c),
        };
    }
    match class {
        [_] => Picks::More("Click the curve it touches"),
        [Class::Line, Class::Line] => {
            Picks::Refused("Two lines cannot be tangent: click an arc or a circle".into())
        }
        [_, _] => done(
            vec![ConstraintKind::Tangent(picks[0], picks[1])],
            vec![picks[0]],
        ),
        _ => refuse_count(tool),
    }
}

/// Is the curve a conic or an open control point spline: a curve whose end
/// tangent and curvature the solver relates to its points?
fn shaped(sk: &Sketch, id: EntityId) -> bool {
    matches!(
        sk.entities.get(&id),
        Some(
            Entity::Conic { .. }
                | Entity::Spline {
                    fit: false,
                    closed: false,
                    ..
                }
        )
    )
}

fn is_fit(sk: &Sketch, id: EntityId) -> bool {
    matches!(sk.entities.get(&id), Some(Entity::Spline { fit: true, .. }))
}

fn is_closed(sk: &Sketch, id: EntityId) -> bool {
    matches!(
        sk.entities.get(&id),
        Some(Entity::Spline { closed: true, .. })
    )
}

/// Do an end of `a` and an end of `b` meet (the same point, or points held
/// together by a coincidence)?
fn meet_end_to_end(sk: &Sketch, a: EntityId, b: EntityId) -> bool {
    let (Some((a0, a1)), Some((b0, b1))) = (sk.curve_ends(a), sk.curve_ends(b)) else {
        return false;
    };
    [a0, a1]
        .into_iter()
        .any(|pa| [b0, b1].into_iter().any(|pb| sk.joined(pa, pb)))
}

const MEET_FIRST: &str = "The curves must meet end to end (make an end point of one coincident \
                          with an end point of the other first)";

/// Tangent with a spline or a conic. A fit point spline is tangent to a
/// line or arc that ends at its first or last point (the spline is
/// interpolated with the curve's direction there); a control point spline
/// or a conic is tangent to a line, arc, conic or control point spline it
/// meets end to end (the solver holds the joint).
fn spline_tangent(
    sk: &Sketch,
    tool: ConstraintTool,
    picks: &[EntityId],
    class: &[Class],
    spline_at: usize,
) -> Picks {
    if picks.iter().any(|p| is_closed(sk, *p)) {
        return Picks::Refused("A closed spline has no free end to make tangent".into());
    }
    match class {
        [_] => Picks::More("Click the curve that ends where it does"),
        [_, _] => {
            let spline = picks[spline_at];
            let other = picks[1 - spline_at];
            if is_fit(sk, spline) || is_fit(sk, other) {
                let (fit, o) = if is_fit(sk, spline) {
                    (spline, other)
                } else {
                    (other, spline)
                };
                if !matches!(Class::of(sk, o), Some(Class::Line | Class::Arc)) {
                    return Picks::Refused(
                        "A fit point spline can be tangent to a line or an arc that ends where \
                         it does"
                            .into(),
                    );
                }
                let ends = sk.spline_points(fit);
                let meets = [ends.first(), ends.last()]
                    .into_iter()
                    .flatten()
                    .any(|p| sk.tangent_where(o, *p).is_some());
                if !meets {
                    return Picks::Refused(MEET_FIRST.into());
                }
            } else {
                if !matches!(
                    class[1 - spline_at],
                    Class::Line | Class::Arc | Class::Conic | Class::Spline
                ) {
                    return Picks::Refused(
                        "A spline or conic can be tangent to a line, an arc, a conic or a spline \
                         that ends where it does"
                            .into(),
                    );
                }
                if !meet_end_to_end(sk, spline, other) {
                    return Picks::Refused(MEET_FIRST.into());
                }
            }
            done(
                vec![ConstraintKind::Tangent(picks[0], picks[1])],
                vec![picks[0]],
            )
        }
        _ => refuse_count(tool),
    }
}

/// Curvature (G2): a control point spline or a conic and a line, arc,
/// conic or control point spline that meet end to end, in either order.
/// The first pick is the reference.
fn curvature(sk: &Sketch, tool: ConstraintTool, picks: &[EntityId], class: &[Class]) -> Picks {
    let curve = |c: Class| matches!(c, Class::Line | Class::Arc | Class::Spline | Class::Conic);
    if let Some(c) = class.iter().find(|c| !curve(**c)) {
        return refuse(tool, *c);
    }
    if picks.iter().any(|p| is_fit(sk, *p)) {
        return Picks::Refused(
            "Curvature works with control point splines and conics; a fit point spline is not \
             supported yet"
                .into(),
        );
    }
    if picks.iter().any(|p| is_closed(sk, *p)) {
        return Picks::Refused("A closed spline has no free end to join".into());
    }
    match picks {
        [a] if shaped(sk, *a) => Picks::More("Click the curve that ends where it does"),
        [_] => Picks::More("Click the control point spline or conic it joins"),
        [a, b] => {
            if !shaped(sk, *a) && !shaped(sk, *b) {
                return Picks::Refused(
                    "Curvature joins a control point spline or a conic to another curve; lines \
                     and arcs cannot be curvature continuous"
                        .into(),
                );
            }
            if !meet_end_to_end(sk, *a, *b) {
                return Picks::Refused(MEET_FIRST.into());
            }
            done(vec![ConstraintKind::Curvature(*a, *b)], vec![*a])
        }
        _ => refuse_count(tool),
    }
}

/// Equal: lines or arcs and circles, the first one being the reference.
fn same_size(tool: ConstraintTool, picks: &[EntityId], class: &[Class]) -> Picks {
    let fits = |c: Class| c == Class::Line || c.round();
    if let Some(c) = class.iter().find(|c| !fits(**c)) {
        return refuse(tool, *c);
    }
    let lines = class[0] == Class::Line;
    if class.iter().any(|c| (*c == Class::Line) != lines) {
        return Picks::Refused(format!(
            "{} takes lines, or arcs and circles, not both",
            tool.name()
        ));
    }
    if picks.len() == 1 {
        return Picks::More(if lines {
            "Click the lines that take its length"
        } else {
            "Click the arcs or circles that take its radius"
        });
    }
    done(
        picks[1..]
            .iter()
            .map(|e| ConstraintKind::Equal(picks[0], *e))
            .collect(),
        vec![picks[0]],
    )
}

fn midpoint(sk: &Sketch, tool: ConstraintTool, picks: &[EntityId], class: &[Class]) -> Picks {
    let curve = |c: Class| matches!(c, Class::Line | Class::Arc);
    let make = |p: EntityId, c: EntityId| -> Picks {
        if owns(sk, c, p) {
            return Picks::Refused("A point of the curve cannot be its midpoint".into());
        }
        // The point goes to the middle of the curve (spec 5.3).
        done(vec![ConstraintKind::Midpoint(p, c)], vec![c])
    };
    match class {
        [Class::Point] => Picks::More("Click the line or arc"),
        [c] if curve(*c) => Picks::More("Click the point"),
        [Class::Point, c] if curve(*c) => make(picks[0], picks[1]),
        [c, Class::Point] if curve(*c) => make(picks[1], picks[0]),
        _ => match class.iter().find(|c| **c != Class::Point && !curve(**c)) {
            Some(c) => refuse(tool, *c),
            None => refuse_count(tool),
        },
    }
}

/// Symmetry: two points, two lines or two arcs/circles, then the line of
/// symmetry. A selection made in any order works when it holds one line and
/// two points or arcs/circles.
fn symmetry(tool: ConstraintTool, picks: &[EntityId], class: &[Class]) -> Picks {
    let family = |c: Class| match c {
        Class::Point => Some(0),
        Class::Line => Some(1),
        Class::Circle | Class::Arc => Some(2),
        _ => None,
    };
    if let Some(c) = class.iter().find(|c| family(**c).is_none()) {
        return match c {
            Class::Ellipse | Class::Spline => {
                Picks::Refused("Symmetry of ellipses and splines is not supported yet".into())
            }
            _ => refuse(tool, *c),
        };
    }
    let symmetric = |a: usize, b: usize, l: usize| {
        done(
            vec![ConstraintKind::Symmetric(picks[a], picks[b], picks[l])],
            vec![picks[a], picks[l]],
        )
    };
    match class {
        [Class::Point] => Picks::More("Click the second point"),
        [Class::Line] => Picks::More("Click the second line"),
        [_] => Picks::More("Click the second arc or circle"),
        [a, b] if family(*a) == family(*b) => Picks::More("Click the line of symmetry"),
        [_, _] => Picks::Refused(format!(
            "{} takes {} (two of the same kind)",
            tool.name(),
            tool.takes()
        )),
        [a, b, Class::Line] if family(*a) == family(*b) => symmetric(0, 1, 2),
        [x, y, z] => {
            // A selection in another order: one line among two of a kind.
            let others = |l: usize| -> Option<(usize, usize)> {
                let rest: Vec<usize> = (0..3).filter(|i| *i != l).collect();
                (class[l] == Class::Line
                    && class[rest[0]] != Class::Line
                    && family(class[rest[0]]) == family(class[rest[1]]))
                .then_some((rest[0], rest[1]))
            };
            match (0..3).find_map(|l| others(l).map(|(a, b)| (a, b, l))) {
                Some((a, b, l)) => symmetric(a, b, l),
                None if family(*x) == family(*y) => Picks::Refused(format!(
                    "The line of symmetry must be a line (not {})",
                    z.word()
                )),
                None => refuse_count(tool),
            }
        }
        _ => refuse_count(tool),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constraint::ConstraintKind as K;
    use cad_math::Vec2;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    struct Scene {
        sk: Sketch,
        /// A line at 10 degrees, one at 80 degrees, one at 30.
        flat: EntityId,
        steep: EntityId,
        other: EntityId,
        circle: EntityId,
        arc: EntityId,
        ellipse: EntityId,
        spline: EntityId,
        p: EntityId,
        q: EntityId,
    }

    fn scene() -> Scene {
        let mut sk = Sketch::with_origin();
        let dir = |deg: f64, len: f64| v(deg.to_radians().cos(), deg.to_radians().sin()) * len;
        let flat = sk.add_line(v(0.0, 0.0), dir(10.0, 20.0));
        let steep = sk.add_line(v(30.0, 0.0), v(30.0, 0.0) + dir(80.0, 20.0));
        let other = sk.add_line(v(0.0, 40.0), v(0.0, 40.0) + dir(30.0, 20.0));
        let circle = sk.add_circle(v(60.0, 10.0), 5.0);
        let arc = sk.add_arc(v(60.0, 40.0), v(66.0, 40.0), v(60.0, 46.0));
        let ellipse = sk
            .add_ellipse(v(90.0, 10.0), v(100.0, 12.0), 3.0)
            .unwrap()
            .curves[0];
        let spline = sk.add_spline(&[v(0.0, 80.0), v(10.0, 85.0), v(20.0, 80.0)], false);
        let p = sk.add_point(v(5.0, 60.0));
        let q = sk.add_point(v(25.0, 62.0));
        Scene {
            sk,
            flat,
            steep,
            other,
            circle,
            arc,
            ellipse,
            spline,
            p,
            q,
        }
    }

    fn constraints(p: Picks) -> Vec<ConstraintKind> {
        match p {
            Picks::Done { constraints, .. } => constraints,
            other => panic!("not complete: {other:?}"),
        }
    }

    fn refused(p: Picks) -> String {
        match p {
            Picks::Refused(why) => why,
            other => panic!("not refused: {other:?}"),
        }
    }

    #[test]
    fn kinds_names_and_the_panel() {
        for t in ConstraintTool::PANEL {
            assert_eq!(ConstraintTool::from_kind(t.kind()), Some(t), "{t:?}");
            assert!(!t.name().is_empty() && !t.takes().is_empty());
        }
        for t in [
            ConstraintTool::Horizontal,
            ConstraintTool::Vertical,
            ConstraintTool::PointOnCurve,
        ] {
            assert_eq!(ConstraintTool::from_kind(t.kind()), Some(t));
        }
        assert_eq!(ConstraintTool::PANEL[0].name(), "Horizontal/Vertical");
        assert_eq!(ConstraintTool::PANEL[11], ConstraintTool::Curvature);
        assert_eq!(
            ConstraintTool::from_kind("Horizontal/Vertical"),
            Some(ConstraintTool::HorizontalVertical)
        );
        assert_eq!(
            ConstraintTool::from_kind("symmetry"),
            Some(ConstraintTool::Symmetry)
        );
        assert_eq!(
            ConstraintTool::from_kind("length"),
            None,
            "dimensions are not tools"
        );
        assert_eq!(
            ConstraintTool::from_kind("G2"),
            Some(ConstraintTool::Curvature)
        );
    }

    /// A control point spline from (0, 0), a fit point spline from (0, 30),
    /// a conic, a line ending at the control spline's start and an arc
    /// ending at the conic's start (joined by coincidences), and a loose arc.
    struct Joints {
        sk: Sketch,
        control: EntityId,
        fit: EntityId,
        conic: EntityId,
        line: EntityId,
        arc: EntityId,
        loose: EntityId,
    }

    fn joints() -> Joints {
        let mut sk = Sketch::new();
        let control = sk
            .add_spline_control(&[v(0.0, 0.0), v(5.0, 4.0), v(10.0, 0.0)], false, 2)
            .unwrap()
            .curves[0];
        let fit = sk
            .add_spline_fit(&[v(0.0, 30.0), v(5.0, 34.0), v(10.0, 30.0)], false, 3)
            .unwrap()
            .curves[0];
        let made = sk
            .add_conic_checked(v(40.0, 0.0), v(60.0, 0.0), v(50.0, 10.0), 0.5, false)
            .unwrap();
        let conic = made.curves[0];
        let line = sk.add_line(v(-10.0, 0.0), v(0.0, 0.0));
        let arc = sk.add_arc(v(40.0, -10.0), v(50.0, -10.0), v(40.0, 0.0));
        let loose = sk.add_arc(v(80.0, 0.0), v(85.0, 0.0), v(80.0, 5.0));
        let ce = |sk: &Sketch, c: EntityId| sk.curve_ends(c).unwrap();
        let (_, l1) = ce(&sk, line);
        let (s0, _) = ce(&sk, control);
        sk.add_constraint(K::Coincident(l1, s0));
        let (_, a1) = ce(&sk, arc);
        let (c0, _) = ce(&sk, conic);
        sk.add_constraint(K::Coincident(a1, c0));
        Joints {
            sk,
            control,
            fit,
            conic,
            line,
            arc,
            loose,
        }
    }

    #[test]
    fn curvature_joins_a_control_spline_or_a_conic_end_to_end() {
        let j = joints();
        let g2 = ConstraintTool::Curvature;
        assert_eq!(evaluate(&j.sk, g2, &[]), Picks::More(g2.first_hint()));
        assert_eq!(
            evaluate(&j.sk, g2, &[j.control]),
            Picks::More("Click the curve that ends where it does")
        );
        // Either order; the first pick is the reference.
        for (a, b) in [(j.control, j.line), (j.line, j.control), (j.conic, j.arc)] {
            match evaluate(&j.sk, g2, &[a, b]) {
                Picks::Done {
                    constraints,
                    anchors,
                } => {
                    assert_eq!(constraints, vec![K::Curvature(a, b)]);
                    assert_eq!(anchors, vec![a]);
                }
                other => panic!("{other:?}"),
            }
            assert!(crate::solver::has_equations(&j.sk, &K::Curvature(a, b)));
        }
        assert!(refused(evaluate(&j.sk, g2, &[j.control, j.loose])).contains("end to end"));
        assert!(refused(evaluate(&j.sk, g2, &[j.line, j.arc])).contains("lines and arcs"));
        assert!(refused(evaluate(&j.sk, g2, &[j.fit])).contains("fit point"));
        let mut sk = j.sk.clone();
        let circle = sk.add_circle(v(0.0, 0.0), 3.0);
        assert!(refused(evaluate(&sk, g2, &[j.control, circle])).contains("not a circle"));
    }

    #[test]
    fn tangent_takes_control_splines_and_conics_end_to_end() {
        let j = joints();
        let t = ConstraintTool::Tangent;
        assert_eq!(
            constraints(evaluate(&j.sk, t, &[j.control, j.line])),
            vec![K::Tangent(j.control, j.line)]
        );
        assert_eq!(
            constraints(evaluate(&j.sk, t, &[j.arc, j.conic])),
            vec![K::Tangent(j.arc, j.conic)]
        );
        assert!(refused(evaluate(&j.sk, t, &[j.control, j.loose])).contains("end to end"));
        // A fit point spline goes with a line or an arc only.
        assert!(refused(evaluate(&j.sk, t, &[j.fit, j.conic])).contains("fit point"));
        assert!(refused(evaluate(&j.sk, t, &[j.fit, j.line])).contains("end to end"));
    }

    #[test]
    fn horizontal_vertical_takes_the_nearer_axis_and_lines_up_the_second_point() {
        let s = scene();
        let hv = ConstraintTool::HorizontalVertical;
        assert_eq!(
            constraints(evaluate(&s.sk, hv, &[s.flat])),
            vec![K::Horizontal(s.flat)]
        );
        assert_eq!(
            constraints(evaluate(&s.sk, hv, &[s.steep])),
            vec![K::Vertical(s.steep)]
        );
        // Several lines at once, each by its own direction.
        assert_eq!(
            constraints(evaluate(&s.sk, hv, &[s.flat, s.steep])),
            vec![K::Horizontal(s.flat), K::Vertical(s.steep)]
        );
        // Two points: the second lines up with the first, which stays.
        assert_eq!(
            evaluate(&s.sk, hv, &[s.p]),
            Picks::More("Click the second point")
        );
        match evaluate(&s.sk, hv, &[s.p, s.q]) {
            Picks::Done {
                constraints,
                anchors,
            } => {
                assert_eq!(constraints, vec![K::HorizontalPoints(s.p, s.q)]);
                assert_eq!(anchors, vec![s.p]);
            }
            other => panic!("{other:?}"),
        }
        // The explicit tools do what they say.
        assert_eq!(
            constraints(evaluate(&s.sk, ConstraintTool::Vertical, &[s.flat])),
            vec![K::Vertical(s.flat)]
        );
        assert_eq!(
            constraints(evaluate(&s.sk, ConstraintTool::Horizontal, &[s.ellipse])),
            vec![K::Horizontal(s.ellipse)]
        );
        // Wrong picks are refused with what the tool takes.
        let why = refused(evaluate(&s.sk, hv, &[s.circle]));
        assert_eq!(
            why,
            "Horizontal/Vertical takes a line, or two points (not a circle)"
        );
        assert!(refused(evaluate(&s.sk, hv, &[s.p, s.flat])).contains("not lines and points"));
        assert!(refused(evaluate(&s.sk, hv, &[s.p, s.q, Sketch::ORIGIN])).contains("two points"));
        assert!(refused(evaluate(&s.sk, hv, &[s.flat, s.flat])).contains("picked already"));
    }

    #[test]
    fn coincident_joins_points_or_puts_a_point_on_a_curve() {
        let s = scene();
        let c = ConstraintTool::Coincident;
        assert_eq!(
            constraints(evaluate(&s.sk, c, &[s.p, s.q])),
            vec![K::Coincident(s.p, s.q)]
        );
        // Either order makes a point on the curve.
        for picks in [[s.p, s.circle], [s.circle, s.p]] {
            assert_eq!(
                constraints(evaluate(&s.sk, c, &picks)),
                vec![K::PointOnCurve(s.p, s.circle)]
            );
        }
        assert_eq!(
            evaluate(&s.sk, c, &[s.flat]),
            Picks::More("Click the point that goes onto it")
        );
        assert!(refused(evaluate(&s.sk, c, &[s.flat, s.circle])).contains("not two curves"));
        assert!(refused(evaluate(&s.sk, c, &[s.p, s.spline])).contains("spline"));
        // A curve's own end point is on it already.
        let (a, _) = s.sk.endpoints(s.flat).unwrap();
        assert!(refused(evaluate(&s.sk, c, &[a, s.flat])).contains("belongs"));
        // Point on curve wants exactly a point and a curve.
        let on = ConstraintTool::PointOnCurve;
        assert!(refused(evaluate(&s.sk, on, &[s.p, s.q])).contains("not two points"));
        assert_eq!(
            constraints(evaluate(&s.sk, on, &[s.ellipse, s.q])),
            vec![K::PointOnCurve(s.q, s.ellipse)]
        );
    }

    #[test]
    fn tangent_equal_parallel_and_perpendicular_take_their_curves() {
        let s = scene();
        let t = ConstraintTool::Tangent;
        assert_eq!(
            constraints(evaluate(&s.sk, t, &[s.flat, s.circle])),
            vec![K::Tangent(s.flat, s.circle)]
        );
        assert_eq!(
            constraints(evaluate(&s.sk, t, &[s.arc, s.circle])),
            vec![K::Tangent(s.arc, s.circle)]
        );
        assert!(refused(evaluate(&s.sk, t, &[s.flat, s.steep])).contains("Two lines"));
        assert!(refused(evaluate(&s.sk, t, &[s.p])).contains("not a point"));
        assert!(refused(evaluate(&s.sk, t, &[s.ellipse])).contains("not supported"));
        // Equal: the first is the reference, any number of others follow.
        let e = ConstraintTool::Equal;
        match evaluate(&s.sk, e, &[s.flat, s.steep, s.other]) {
            Picks::Done {
                constraints,
                anchors,
            } => {
                assert_eq!(
                    constraints,
                    vec![K::Equal(s.flat, s.steep), K::Equal(s.flat, s.other)]
                );
                assert_eq!(anchors, vec![s.flat]);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            constraints(evaluate(&s.sk, e, &[s.circle, s.arc])),
            vec![K::Equal(s.circle, s.arc)]
        );
        assert!(refused(evaluate(&s.sk, e, &[s.flat, s.circle])).contains("not both"));
        assert!(refused(evaluate(&s.sk, e, &[s.p])).contains("not a point"));
        assert!(ConstraintTool::Equal.keeps_reference());
        // Parallel: two lines exactly.
        let par = ConstraintTool::Parallel;
        assert_eq!(
            evaluate(&s.sk, par, &[s.flat]),
            Picks::More("Click the second line")
        );
        assert_eq!(
            refused(evaluate(&s.sk, par, &[s.flat, s.circle])),
            "Parallel takes two lines (not a circle)"
        );
        assert!(refused(evaluate(&s.sk, par, &[s.flat, s.steep, s.other])).contains("two lines"));
        // Perpendicular: two lines, or a line and an arc or circle.
        let per = ConstraintTool::Perpendicular;
        assert_eq!(
            constraints(evaluate(&s.sk, per, &[s.circle, s.flat])),
            vec![K::Perpendicular(s.circle, s.flat)]
        );
        assert!(refused(evaluate(&s.sk, per, &[s.circle, s.arc])).contains("two arcs"));
        assert!(refused(evaluate(&s.sk, per, &[s.p])).contains("not a point"));
    }

    #[test]
    fn fix_midpoint_concentric_collinear_and_symmetry() {
        let mut s = scene();
        let fix = ConstraintTool::Fix;
        assert_eq!(
            constraints(evaluate(&s.sk, fix, &[s.flat, s.p])),
            vec![K::Fix(s.flat), K::Fix(s.p)]
        );
        assert!(refused(evaluate(&s.sk, fix, &[Sketch::ORIGIN])).contains("projected"));
        assert!(!is_fixed(&s.sk, s.flat));
        s.sk.add_constraint(K::Fix(s.flat));
        assert!(is_fixed(&s.sk, s.flat) && !is_fixed(&s.sk, s.steep));
        // Midpoint: a point and a line or arc, in either order; the curve
        // stays and the point moves.
        let mid = ConstraintTool::Midpoint;
        for picks in [[s.p, s.arc], [s.arc, s.p]] {
            match evaluate(&s.sk, mid, &picks) {
                Picks::Done {
                    constraints,
                    anchors,
                } => {
                    assert_eq!(constraints, vec![K::Midpoint(s.p, s.arc)]);
                    assert_eq!(anchors, vec![s.arc]);
                }
                other => panic!("{other:?}"),
            }
        }
        assert!(refused(evaluate(&s.sk, mid, &[s.p, s.circle])).contains("not a circle"));
        let (a, _) = s.sk.endpoints(s.flat).unwrap();
        assert!(refused(evaluate(&s.sk, mid, &[a, s.flat])).contains("cannot be its midpoint"));
        // Concentric: circles, arcs and ellipses, the first one's centre.
        let con = ConstraintTool::Concentric;
        assert_eq!(
            constraints(evaluate(&s.sk, con, &[s.circle, s.arc, s.ellipse])),
            vec![
                K::Concentric(s.circle, s.arc),
                K::Concentric(s.circle, s.ellipse)
            ]
        );
        assert!(refused(evaluate(&s.sk, con, &[s.circle, s.flat])).contains("not a line"));
        let c = s.sk.center_of(s.circle).unwrap();
        let ring = s.sk.add_circle_on(c, 9.0);
        assert!(refused(evaluate(&s.sk, con, &[s.circle, ring])).contains("share a centre"));
        // Collinear: lines.
        let col = ConstraintTool::Collinear;
        assert_eq!(
            constraints(evaluate(&s.sk, col, &[s.flat, s.other])),
            vec![K::Collinear(s.flat, s.other)]
        );
        assert!(refused(evaluate(&s.sk, col, &[s.flat, s.arc])).contains("not an arc"));
        // Symmetry: two of a kind, then the line.
        let sym = ConstraintTool::Symmetry;
        assert_eq!(
            evaluate(&s.sk, sym, &[s.p]),
            Picks::More("Click the second point")
        );
        assert_eq!(
            evaluate(&s.sk, sym, &[s.p, s.q]),
            Picks::More("Click the line of symmetry")
        );
        match evaluate(&s.sk, sym, &[s.p, s.q, s.other]) {
            Picks::Done {
                constraints,
                anchors,
            } => {
                assert_eq!(constraints, vec![K::Symmetric(s.p, s.q, s.other)]);
                assert_eq!(anchors, vec![s.p, s.other]);
            }
            other => panic!("{other:?}"),
        }
        // Lines and circles too; a selection in another order finds its line.
        assert_eq!(
            constraints(evaluate(&s.sk, sym, &[s.flat, s.steep, s.other])),
            vec![K::Symmetric(s.flat, s.steep, s.other)]
        );
        assert_eq!(
            constraints(evaluate(&s.sk, sym, &[s.other, s.circle, s.arc])),
            vec![K::Symmetric(s.circle, s.arc, s.other)]
        );
        assert!(refused(evaluate(&s.sk, sym, &[s.p, s.flat])).contains("two of the same kind"));
        assert!(refused(evaluate(&s.sk, sym, &[s.p, s.q, s.circle])).contains("must be a line"));
        assert!(refused(evaluate(&s.sk, sym, &[s.ellipse])).contains("not supported"));
    }
}

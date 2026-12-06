//! The on-canvas manipulators of the modify tools: the draggable
//! arrows and balls that set the value of the operation being made (the
//! fillet radius, the chamfer distances and angle, the distances of a
//! rectangular pattern, the angle of a circular pattern).
//!
//! A tool lays its handles out every frame from its preview ([`set`]), so
//! they sit on the geometry the command would make. [`step`] runs before
//! the tool looks at the frame's clicks: it hit-tests the handles drawn last
//! frame, starts, follows and ends drags, and writes the dragged value where
//! the tool reads it ([`set_knob`]), so the preview and the value box follow
//! the pointer. A press on a handle is not a click for the tool.
//!
//! * An **arrow** slides along its axis; the value changes by `rate` per
//!   sketch unit the pointer moves along it, and the arrow points the way
//!   the value grows.
//! * A **ball** turns about a centre; the value changes by `rate` per
//!   radian the pointer turns.
//!
//! Dragged lengths come in round steps that follow the zoom (`Ctrl` drags
//! freely), angles in whole degrees (`Shift`: 15°). `Esc` during a drag puts
//! the value back. Handles are sized in screen points like the Move/Copy
//! manipulator, so they keep their size while the view zooms.

use super::{Cx, Vec2, nice_below};
use crate::app::CadApp;
use crate::sketch_mode::gizmo::{self, HALO};
use crate::sketch_mode::{to_screen, uv_at};
use crate::sketch_tools::FieldId;
use cad_math::{DVec2, Frame, wrap_pi};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke};

/// Length of an arrow, in points.
pub const ARROW: f32 = 46.0;
/// Radius of a ball, in points.
pub const BALL: f32 = 6.5;
/// How far from a handle the pointer may be and still grab it, in points.
pub const PICK: f32 = 7.0;
/// Colour of the handles (the manipulators are blue).
pub const INK: Color32 = Color32::from_rgb(70, 132, 246);

/// What a handle sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Knob {
    /// The fillet radius.
    Radius,
    /// The (first) chamfer distance.
    ChamferDistance,
    /// The second chamfer distance.
    ChamferDistance2,
    /// The chamfer angle in degrees.
    ChamferAngle,
    /// The signed extent of the first direction of a rectangular pattern
    /// (from the original to the last copy; negative: flipped).
    PatternDir1,
    /// The same for the second direction.
    PatternDir2,
    /// The total angle of a circular pattern in degrees.
    PatternAngle,
}

impl Knob {
    /// The value box the knob drives, if the tool shows one.
    fn field(self) -> Option<FieldId> {
        match self {
            Knob::Radius => Some(FieldId::Radius),
            Knob::ChamferDistance => Some(FieldId::Distance),
            Knob::ChamferDistance2 => Some(FieldId::Distance2),
            Knob::ChamferAngle => Some(FieldId::Angle),
            Knob::PatternDir1 | Knob::PatternDir2 | Knob::PatternAngle => None,
        }
    }

    /// Is the value an angle in degrees?
    fn is_angle(self) -> bool {
        matches!(self, Knob::ChamferAngle | Knob::PatternAngle)
    }

    /// Can the value go below zero (a pattern turns round)?
    fn signed(self) -> bool {
        matches!(
            self,
            Knob::PatternDir1 | Knob::PatternDir2 | Knob::PatternAngle
        )
    }
}

/// How dragging a handle changes its value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    /// Along `axis` (a unit vector): `rate` per sketch unit.
    Slide {
        /// The direction the arrow points in.
        axis: Vec2,
        /// Value per sketch unit along `axis` (negative: the value shrinks
        /// the way the arrow points).
        rate: f64,
    },
    /// About `center`: `rate` per radian, counter-clockwise.
    Turn {
        /// The centre of the turn.
        center: Vec2,
        /// Value per radian.
        rate: f64,
    },
}

/// One handle of this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValueHandle {
    /// What it sets.
    pub knob: Knob,
    /// Where it sits (sketch coordinates): the foot of an arrow, the centre
    /// of a ball.
    pub at: Vec2,
    /// How a drag changes the value; a slide is drawn as an arrow along its
    /// axis, a turn as a ball.
    pub motion: Motion,
    /// The value now.
    pub value: f64,
    /// For a ball: the arc it travels on, drawn thin (centre, radius, from
    /// and to in radians from the sketch X axis).
    pub arc: Option<(Vec2, f64, f64, f64)>,
}

impl ValueHandle {
    /// An arrow at `at` that grows the value by `rate` per unit along
    /// `axis`. A negative rate turns the arrow round so it always points
    /// the way the value grows.
    pub fn arrow(knob: Knob, at: Vec2, axis: Vec2, rate: f64, value: f64) -> Option<Self> {
        let axis = axis.try_normalize()?;
        if !(rate.is_finite() && rate.abs() > 1e-12 && at.is_finite()) {
            return None;
        }
        let (axis, rate) = if rate < 0.0 {
            (-axis, -rate)
        } else {
            (axis, rate)
        };
        Some(Self {
            knob,
            at,
            motion: Motion::Slide { axis, rate },
            value,
            arc: None,
        })
    }

    /// A ball at `at` that turns about `center`, `rate` per radian.
    pub fn ball(knob: Knob, at: Vec2, center: Vec2, rate: f64, value: f64) -> Option<Self> {
        if !(rate.is_finite() && at.is_finite() && center.is_finite())
            || at.distance(center) <= 1e-12
        {
            return None;
        }
        Some(Self {
            knob,
            at,
            motion: Motion::Turn { center, rate },
            value,
            arc: None,
        })
    }
}

/// A drag of a handle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandleDrag {
    /// What is dragged.
    pub knob: Knob,
    /// The value when the drag started (`Esc` puts it back).
    pub value0: f64,
    /// How the value follows the pointer (fixed for the drag).
    pub motion: Motion,
    /// Where the button went down (sketch coordinates).
    pub from: Vec2,
    /// For a turn: the direction of the pointer at the last frame and how
    /// far it has turned since the press (radians).
    pub last: f64,
    /// See `last`.
    pub turned: f64,
}

/// What the handles did this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Outcome {
    /// The pointer is over a handle or drags one: a click belongs to the
    /// handle, not to the tool.
    pub over: bool,
    /// A drag changed this value (already written with [`set_knob`]).
    pub changed: Option<(Knob, f64)>,
}

/// The screen image of a handle.
struct Laid {
    /// Arrow: foot and tip. Ball: the centre twice.
    seg: [Pos2; 2],
    ball: bool,
}

/// Sketch length of one screen point at `at`.
pub(super) fn upp_at(app: &CadApp, frame: &Frame, at: Vec2, ppp: f32) -> f64 {
    app.camera.pixel_size_at(frame.uv_to_world(at)) * ppp as f64
}

fn lay(app: &CadApp, h: &ValueHandle, frame: &Frame, rect: Rect, ppp: f32) -> Option<Laid> {
    let foot = to_screen(app, frame, h.at, rect, ppp)?;
    match h.motion {
        Motion::Slide { axis, .. } => {
            let upp = upp_at(app, frame, h.at, ppp);
            let tip = to_screen(app, frame, h.at + axis * (ARROW as f64 * upp), rect, ppp)?;
            Some(Laid {
                seg: [foot, tip],
                ball: false,
            })
        }
        Motion::Turn { .. } => Some(Laid {
            seg: [foot, foot],
            ball: true,
        }),
    }
}

/// The handle under the screen point `p`: the nearest within reach.
fn hit(app: &CadApp, handles: &[ValueHandle], cx: &Cx, p: Pos2) -> Option<ValueHandle> {
    handles
        .iter()
        .filter_map(|h| {
            let l = lay(app, h, cx.frame, cx.rect, cx.ppp)?;
            let d = if l.ball {
                (p.distance(l.seg[0]) - BALL).max(0.0)
            } else {
                gizmo::segment_distance(p, l.seg[0], l.seg[1])
            };
            (d <= PICK).then_some((d, *h))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, h)| h)
}

/// Replaces the handles shown (and grabbed) from this frame on.
pub(super) fn set(app: &mut CadApp, handles: Vec<ValueHandle>) {
    app.sketch.modify.handles = handles;
}

/// The handle being dragged, if any.
pub(super) fn dragging(app: &CadApp) -> Option<Knob> {
    app.sketch.modify.handle_drag.map(|d| d.knob)
}

/// Writes a value where the tool reads it.
pub(super) fn set_knob(app: &mut CadApp, knob: Knob, v: f64) {
    let m = &mut app.sketch.modify;
    match knob {
        Knob::Radius => m.opts.fillet_radius = Some(v),
        Knob::ChamferDistance => m.opts.chamfer_distance = Some(v),
        Knob::ChamferDistance2 => m.opts.chamfer_distance2 = Some(v),
        Knob::ChamferAngle => m.opts.chamfer_angle = v,
        Knob::PatternDir1 | Knob::PatternDir2 | Knob::PatternAngle => {
            if let Some(d) = &mut m.pattern {
                super::pattern::set_knob(d, knob, v);
            }
        }
    }
}

/// Lets the value box of `knob` follow the value again: a drag overrides
/// what was typed.
fn release_box(app: &mut CadApp, knob: Knob) {
    let Some(id) = knob.field() else {
        return;
    };
    for f in app.sketch.boxes.fields.iter_mut().filter(|f| f.id == id) {
        f.lock = None;
        f.edited = false;
        f.error = None;
    }
    // Typing goes to the dragged value's box.
    if let Some(i) = app.sketch.boxes.fields.iter().position(|f| f.id == id) {
        app.sketch.boxes.active = i;
        app.sketch.boxes.select_all = Some(id);
    }
}

/// A dragged value in round steps: lengths by a step that follows the
/// zoom, angles by whole degrees (15° with `Shift`); `Ctrl` keeps it as it
/// is.
fn rounded(knob: Knob, v: f64, upp: f64, ctrl: bool, shift: bool) -> f64 {
    if ctrl {
        return v;
    }
    let step = if knob.is_angle() {
        if shift { 15.0 } else { 1.0 }
    } else {
        nice_below(upp * 4.0)
    };
    let r = (v / step).round() * step;
    if knob.signed() || r > 0.0 {
        r
    } else {
        // A length never rounds to nothing: the smallest step instead.
        step
    }
}

/// A length that follows the cursor (an offset distance, a scale factor
/// times its reach) in the round steps a drag takes: `upp` sketch units to
/// the point, `Ctrl` exact. Never below the smallest step.
pub(super) fn round_length(v: f64, upp: f64, ctrl: bool) -> f64 {
    rounded(Knob::Radius, v, upp, ctrl, false)
}

/// The value a drag has reached at the sketch point `raw`.
fn drag_value(drag: &mut HandleDrag, raw: Vec2) -> f64 {
    match drag.motion {
        Motion::Slide { axis, rate } => drag.value0 + rate * (raw - drag.from).dot(axis),
        Motion::Turn { center, rate } => {
            let arm = raw - center;
            if arm.length() > 1e-12 {
                let a = arm.to_angle();
                drag.turned += wrap_pi(a - drag.last);
                drag.last = a;
            }
            drag.value0 + rate * drag.turned
        }
    }
}

/// Follows the pointer over the handles shown last frame: hover, the start,
/// the steps and the end of a drag. Call it before the tool reads the
/// frame's clicks and lays out its handles.
pub(super) fn step(app: &mut CadApp, cx: &Cx) -> Outcome {
    let mut out = Outcome::default();
    let (ctrl, shift) = cx.ctx.input(|i| (i.modifiers.command, i.modifiers.shift));
    let primary = egui::PointerButton::Primary;
    if let Some(mut drag) = app.sketch.modify.handle_drag {
        if cx.response.dragged_by(primary) {
            out.over = true;
            if let Some(raw) = app.sketch.hover_uv {
                let v = drag_value(&mut drag, raw);
                let upp = upp_at(app, cx.frame, raw, cx.ppp);
                let v = rounded(drag.knob, v, upp, ctrl, shift);
                set_knob(app, drag.knob, v);
                out.changed = Some((drag.knob, v));
            }
            app.sketch.modify.handle_drag = Some(drag);
        } else {
            app.sketch.modify.handle_drag = None;
        }
    } else if cx.response.drag_started_by(primary) {
        let press = cx.ctx.input(|i| i.pointer.press_origin());
        let handles = app.sketch.modify.handles.clone();
        if let Some(p) = press
            && let Some(h) = hit(app, &handles, cx, p)
        {
            let px = DVec2::new(
                ((p.x - cx.rect.min.x) * cx.ppp) as f64,
                ((p.y - cx.rect.min.y) * cx.ppp) as f64,
            );
            let from = uv_at(app, cx.frame, px).unwrap_or(h.at);
            let last = match h.motion {
                Motion::Turn { center, .. } => (from - center).to_angle(),
                Motion::Slide { .. } => 0.0,
            };
            let mut drag = HandleDrag {
                knob: h.knob,
                value0: h.value,
                motion: h.motion,
                from,
                last,
                turned: 0.0,
            };
            release_box(app, h.knob);
            out.over = true;
            // A fast drag is away from the press already.
            if let Some(raw) = app.sketch.hover_uv {
                let v = drag_value(&mut drag, raw);
                let upp = upp_at(app, cx.frame, raw, cx.ppp);
                let v = rounded(drag.knob, v, upp, ctrl, shift);
                set_knob(app, drag.knob, v);
                out.changed = Some((drag.knob, v));
            }
            app.sketch.modify.handle_drag = Some(drag);
        }
    }
    let hover = if app.sketch.modify.handle_drag.is_none() {
        let handles = app.sketch.modify.handles.clone();
        cx.response
            .hover_pos()
            .and_then(|p| hit(app, &handles, cx, p))
            .map(|h| h.knob)
    } else {
        None
    };
    app.sketch.modify.handle_hover = hover;
    out.over |= hover.is_some();
    if app.sketch.modify.handle_drag.is_some() {
        cx.ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if hover.is_some() {
        cx.ctx.set_cursor_icon(egui::CursorIcon::Grab);
    }
    if out.over {
        // The handle is in front of the sketch.
        app.sketch.hover_entity = None;
        app.sketch.hover_point = None;
    }
    out
}

/// `Esc` during a drag: the value goes back to where the drag started.
/// Returns whether there was a drag.
pub(super) fn escape(app: &mut CadApp) -> bool {
    let Some(drag) = app.sketch.modify.handle_drag.take() else {
        return false;
    };
    set_knob(app, drag.knob, drag.value0);
    true
}

/// Paints the handles of this frame.
pub(super) fn draw(app: &CadApp, painter: &Painter, frame: &Frame, rect: Rect, ppp: f32) {
    let m = &app.sketch.modify;
    let hot = m.handle_drag.map(|d| d.knob).or(m.handle_hover);
    for h in &m.handles {
        let Some(l) = lay(app, h, frame, rect, ppp) else {
            continue;
        };
        let is_hot = hot == Some(h.knob);
        let ink = if is_hot {
            INK.lerp_to_gamma(Color32::WHITE, 0.45)
        } else {
            INK
        };
        if let Some((c, r, from, to)) = h.arc {
            paint_arc(app, painter, frame, rect, ppp, (c, r, from, to), ink);
        }
        if l.ball {
            let r = if is_hot { BALL + 1.0 } else { BALL };
            painter.circle_filled(l.seg[0], r + 1.5, HALO);
            painter.circle(
                l.seg[0],
                r,
                ink,
                Stroke::new(1.0, Color32::from_rgb(235, 240, 250)),
            );
        } else {
            gizmo::paint_arrow(painter, l.seg, ink, if is_hot { 3.6 } else { 2.4 });
            // A dot marks the foot, where the arrow sits on the geometry.
            painter.circle_filled(l.seg[0], 3.0, ink);
        }
    }
}

/// The thin arc a ball travels on.
fn paint_arc(
    app: &CadApp,
    painter: &Painter,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
    (c, r, from, to): (Vec2, f64, f64, f64),
    ink: Color32,
) {
    let steps = (((to - from).abs() / 3f64.to_radians()).ceil() as usize).clamp(2, 240);
    let pts: Vec<Pos2> = (0..=steps)
        .filter_map(|i| {
            let t = from + (to - from) * i as f64 / steps as f64;
            to_screen(app, frame, c + Vec2::from_angle(t) * r, rect, ppp)
        })
        .collect();
    if pts.len() >= 2 {
        painter.add(Shape::line(pts.clone(), Stroke::new(3.0, HALO)));
        painter.add(Shape::line(pts, Stroke::new(1.4, ink)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arrow_points_the_way_the_value_grows() {
        let h = ValueHandle::arrow(Knob::Radius, Vec2::ZERO, Vec2::X, -2.0, 5.0).unwrap();
        assert_eq!(
            h.motion,
            Motion::Slide {
                axis: -Vec2::X,
                rate: 2.0
            }
        );
        assert!(ValueHandle::arrow(Knob::Radius, Vec2::ZERO, Vec2::ZERO, 1.0, 1.0).is_none());
        assert!(ValueHandle::arrow(Knob::Radius, Vec2::ZERO, Vec2::X, 0.0, 1.0).is_none());
        assert!(ValueHandle::ball(Knob::PatternAngle, Vec2::ZERO, Vec2::ZERO, 1.0, 1.0).is_none());
    }

    #[test]
    fn drags_follow_the_pointer() {
        let mut slide = HandleDrag {
            knob: Knob::Radius,
            value0: 4.0,
            motion: Motion::Slide {
                axis: Vec2::Y,
                rate: 0.5,
            },
            from: Vec2::new(1.0, 1.0),
            last: 0.0,
            turned: 0.0,
        };
        assert!((drag_value(&mut slide, Vec2::new(9.0, 5.0)) - 6.0).abs() < 1e-12);
        // A turn counts whole revolutions.
        let mut turn = HandleDrag {
            knob: Knob::PatternAngle,
            value0: 90.0,
            motion: Motion::Turn {
                center: Vec2::ZERO,
                rate: 180.0 / std::f64::consts::PI,
            },
            from: Vec2::X,
            last: 0.0,
            turned: 0.0,
        };
        let mut v = 0.0;
        for deg in (0..=400).step_by(10) {
            v = drag_value(&mut turn, Vec2::from_angle((deg as f64).to_radians()));
        }
        assert!((v - 490.0).abs() < 1e-9, "{v}");
    }

    #[test]
    fn dragged_values_come_in_round_steps() {
        // 0.1 mm per point: steps of 0.2 mm.
        assert!((rounded(Knob::Radius, 3.4567, 0.1, false, false) - 3.4).abs() < 1e-12);
        assert_eq!(rounded(Knob::Radius, 3.4567, 0.1, true, false), 3.4567);
        // A length never rounds to zero, a signed extent may change sign.
        assert!((rounded(Knob::Radius, 0.01, 0.1, false, false) - 0.2).abs() < 1e-12);
        assert!((rounded(Knob::PatternDir1, -7.03, 0.1, false, false) + 7.0).abs() < 1e-12);
        assert_eq!(rounded(Knob::PatternAngle, 47.4, 0.1, false, false), 47.0);
        assert_eq!(rounded(Knob::PatternAngle, 47.4, 0.1, false, true), 45.0);
    }
}

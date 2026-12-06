//! Marking menu gestures (opt-in: Edit > Preferences > Marking menu
//! gestures, `preferences.set marking_gestures`).
//!
//! A wedge of the marking menu runs when the right button is pressed
//! and the pointer is flicked towards it before the button is released; the
//! ring is not even drawn when the motion is quick. DeuteriumCAD's right-drag
//! orbits, so the two are told apart by how the press begins:
//!
//! * the pointer travels [`FLICK_DISTANCE`] points from where the button went
//!   down within [`FLICK_TIME`] seconds of the press: a **flick**. Nothing
//!   orbits; on release the wedge the pointer points into (from the press
//!   position) runs, as a click in the ring would. A release closer than
//!   [`FLICK_DISTANCE`] to the press cancels it;
//! * the pointer is still short of that distance when the time is up (and
//!   travels it later): an **orbit**, as without the preference. The motion
//!   from the press is applied at that moment, so the view does not lag;
//! * the button is released before either: an ordinary right-click, which
//!   opens the marking menu (a small drag is applied as a small orbit).
//!
//! The orbit that egui starts after a few points of movement is held back
//! while the press is undecided. Middle-drag with Shift and Alt+left-drag
//! orbit whatever the preference says.

use crate::app::CadApp;
use egui::{Pos2, Vec2};

/// How far the pointer must travel from the press to decide a gesture, in
/// points. `[unverified]` in the specification; chosen to be a little more than the
/// dead centre of the ring.
pub const FLICK_DISTANCE: f32 = 24.0;
/// A flick covers [`FLICK_DISTANCE`] within this long of the press, in
/// seconds. `[unverified]` in the specification.
pub const FLICK_TIME: f64 = 0.30;

/// What the press has become.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Not far enough to tell.
    Undecided,
    /// A flick: runs a wedge on release.
    Flick,
    /// An orbit.
    Orbit,
}

/// A right-button press being watched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gesture {
    /// Where the button went down: the centre of the ring.
    pub origin: Pos2,
    /// When (egui time).
    pub t0: f64,
    /// What it has become.
    pub phase: Phase,
    /// Drag motion held back while undecided.
    held: Vec2,
}

/// Watches the right button over the viewport for a frame; returns the orbit
/// motion (points) to apply this frame in place of the drag's own. Call it
/// every frame while the preference is on.
pub fn frame(
    app: &mut CadApp,
    ctx: &egui::Context,
    response: &egui::Response,
    watching: bool,
) -> Vec2 {
    let (now, pos, pressed, down, released) = ctx.input(|i| {
        (
            i.time,
            i.pointer.latest_pos(),
            i.pointer.button_pressed(egui::PointerButton::Secondary),
            i.pointer.button_down(egui::PointerButton::Secondary),
            i.pointer.button_released(egui::PointerButton::Secondary),
        )
    });
    let drag = if response.dragged_by(egui::PointerButton::Secondary) {
        response.drag_delta()
    } else {
        Vec2::ZERO
    };
    if pressed
        && watching
        && app.marking.is_none()
        && response.is_pointer_button_down_on()
        && let Some(origin) = pos
    {
        app.gesture = Some(Gesture {
            origin,
            t0: now,
            phase: Phase::Undecided,
            held: Vec2::ZERO,
        });
    }
    let Some(mut g) = app.gesture else {
        return Vec2::ZERO;
    };
    if !watching || (!down && !released) {
        app.gesture = None;
        return Vec2::ZERO;
    }
    let mut orbit = Vec2::ZERO;
    let far = pos.is_some_and(|p| (p - g.origin).length() >= FLICK_DISTANCE);
    match g.phase {
        Phase::Undecided => {
            g.held += drag;
            if far {
                if now - g.t0 <= FLICK_TIME {
                    g.phase = Phase::Flick;
                    g.held = Vec2::ZERO;
                } else {
                    g.phase = Phase::Orbit;
                    orbit = std::mem::take(&mut g.held);
                }
            } else if released {
                orbit = std::mem::take(&mut g.held);
            }
        }
        Phase::Orbit => orbit = drag,
        Phase::Flick => {}
    }
    if g.phase == Phase::Flick
        && let Some(p) = pos
    {
        feedback(app, ctx, &g, p);
    }
    if released {
        app.gesture = None;
        if g.phase == Phase::Flick
            && let Some(p) = pos
            && (p - g.origin).length() >= FLICK_DISTANCE
            && let Some(w) = crate::marking_menu::wedge(g.origin, p)
        {
            crate::marking_menu::run_wedge(app, ctx, g.origin, w);
        }
    } else {
        app.gesture = Some(g);
    }
    orbit
}

/// The wedge a flick in progress would run, as a small label at the pointer.
fn feedback(app: &CadApp, ctx: &egui::Context, g: &Gesture, p: Pos2) {
    let Some(w) = crate::marking_menu::wedge(g.origin, p) else {
        return;
    };
    let item = crate::marking_menu::items(app, crate::marking_menu::Ring::First)[w];
    let on = crate::marking_menu::item_enabled(app, item);
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::new("marking_gesture"),
    ));
    let color = if on {
        ctx.global_style().visuals.text_color()
    } else {
        ctx.global_style().visuals.weak_text_color()
    };
    painter.line_segment(
        [g.origin, p],
        egui::Stroke::new(1.0, color.gamma_multiply(0.5)),
    );
    painter.text(
        p + egui::vec2(14.0, 14.0),
        egui::Align2::LEFT_TOP,
        item.label(),
        egui::FontId::proportional(13.0),
        color,
    );
}

#[cfg(test)]
mod tests;

//! The canvas manipulators of the feature dialogs (arrows, knobs
//! and angle arcs, `docs/behaviour/solid-create.md` 0.4 and MAN-xx in
//! `solid-modify-construct.md`): every numeric input of a modelling tool
//! that has a handle gets one in the viewport while the
//! tool's dialog is open — the extrude arrow, the fillet radius knob, the
//! chamfer distances, the offset plane arrow, the shell thickness, the
//! draft angle, the hole depth and diameter, the revolve angle, the
//! Move/Copy triad and its rotation, the pattern spacing and angle, and the
//! Offset arrow and Angle arc of Split Body and Split Face.
//!
//! Where a handle sits and how a drag maps to its value come from
//! `feature.handles` ([`cad_api::feature_handles`]): a 3D anchor, an axis
//! (or a rotation axis), a kind and the field it sets. Here they are laid
//! out on the screen at a fixed size in points, drawn over the model with
//! hover and drag colours, hit-tested, and dragged:
//!
//! * a press on a handle belongs to it once the pointer goes past the drag
//!   threshold (the viewport's press tracker,
//!   [`crate::model_select::gesture`], follows it, and the selection then
//!   draws no window and picks nothing); released where it went down it is
//!   a click like any other, on what lies under the handle (a selection
//!   field goes on taking its clicks); hovering a handle shows it hot;
//! * past the drag threshold the pointer's ray is projected onto the
//!   handle's axis (the closest point between the ray and the axis line),
//!   or for an arc onto its plane (the angle about its axis), and the
//!   change since the press, over the handle's scale, is the change of the
//!   value; Shift snaps a distance to the grid step and an angle to 5°;
//! * every new value goes into the dialog's field in document units at the
//!   display precision and through `feature.edit`, the path the field
//!   takes, so the preview follows the drag; the release makes the drag one
//!   undo step, Esc puts the value back and leaves no step.
//!
//! Typing in the field moves the handle: the handles are read again
//! whenever the document changes.

use crate::app::CadApp;
use crate::dialogs::{Dialog, FieldKind};
use crate::model_select::Gesture;
use cad_api::{FeatureHandle, HandleKind};
use cad_doc::{FeatureId, Unit};
use cad_math::{DVec2, DVec3, Ray3};
use egui::{Color32, Painter, Pos2, Shape, Stroke};
use serde_json::json;
use std::f64::consts::{PI, TAU};

/// Length of an arrow, in points.
pub const ARROW: f32 = 56.0;
/// Where a triad arrow's shaft starts, clear of the middle, in points.
const TRIAD_START: f32 = 12.0;
/// Length of an arrow's head, in points.
const HEAD: f32 = 16.0;
/// Half the width of an arrow's head, in points.
const HEAD_HALF: f32 = 7.0;
/// Radius of a knob, in points.
pub const KNOB: f32 = 6.5;
/// Half the length of a knob's guide line, in points.
const GUIDE: f32 = 18.0;
/// Radius of an angle arc drawn at a fixed size, in points.
pub const ARC: f32 = 64.0;
/// How far from a handle the pointer may be and still grab it, in points.
pub const PICK: f32 = 7.0;
/// Segments of a full turn of an arc.
const ARC_SEGMENTS: f64 = 72.0;
/// Shift snaps an angle to this step.
const ANGLE_SNAP: f64 = 5.0 * PI / 180.0;

/// An idle handle (white).
const IDLE: Color32 = Color32::from_rgb(226, 232, 242);
/// The handle under the pointer or being dragged (blue).
const ACTIVE: Color32 = Color32::from_rgb(70, 140, 255);
/// A dark rim under every part, so the handles stand out on any colour.
const HALO: Color32 = Color32::from_black_alpha(140);
/// The triad's arrows, X, Y and Z.
const TRIAD: [Color32; 3] = [
    Color32::from_rgb(230, 72, 62),
    Color32::from_rgb(74, 196, 92),
    Color32::from_rgb(70, 132, 246),
];

/// The handles of the open feature dialog and the drag in progress.
#[derive(Clone, Debug, Default)]
pub struct Manipulators {
    /// The handles of the dialog's fields, as `feature.handles` gives them.
    pub handles: Vec<FeatureHandle>,
    /// What they were read for: the feature and the session revision.
    read_for: Option<(FeatureId, u64)>,
    /// The handle under the pointer.
    pub hot: Option<usize>,
    /// The drag in progress.
    pub drag: Option<Drag>,
}

/// A handle being dragged.
#[derive(Clone, Debug)]
pub struct Drag {
    /// The handle (its index in [`Manipulators::handles`]).
    pub index: usize,
    /// The handle as it was at the press: the drag measures from it.
    pub handle: FeatureHandle,
    /// The feature the dialog edits.
    pub feature: FeatureId,
    /// The undo depth at the press: the drag is one step over it.
    pub undo_depth: usize,
    /// The field's text at the press (Esc puts it back).
    pub before: String,
    /// Where the button went down, in points.
    pub from: Pos2,
    /// The pointer went past the drag threshold: the value follows it.
    pub moved: bool,
    /// The pointer's place along the axis, or its angle about it, at the
    /// press (`None`: the axis is seen end on and cannot be dragged).
    start: Option<f64>,
    /// The last angle, unwrapped past a half turn.
    last_angle: f64,
    /// The text last put in the field.
    pub applied: Option<String>,
}

/// A handle laid out on the screen for one frame.
#[derive(Clone, Debug)]
pub struct Laid {
    /// The handle (its index).
    pub index: usize,
    /// The grip, in points.
    pub grip: Pos2,
    /// An arrow's shaft (base and tip), a knob's guide (two ends), an arc's
    /// sweep (a polyline from the angle zero to the grip).
    pub line: Vec<Pos2>,
    /// An arc's centre on the screen (a triad's middle).
    pub centre: Option<Pos2>,
    /// The whole turn of an arc whose angle can go round (a revolve, a
    /// rotation), drawn faint.
    pub ring: Vec<Pos2>,
}

/// The viewport rectangle and its pixels per point, as the camera sees them.
fn view(app: &CadApp) -> (egui::Rect, f32) {
    let rect = app.viewport_rect;
    let ppp = if rect.width() > 0.0 {
        (app.camera.viewport.x / rect.width() as f64) as f32
    } else {
        1.0
    };
    (rect, ppp.max(0.01))
}

/// A model point on the screen, in points.
fn to_screen(app: &CadApp, p: DVec3, rect: egui::Rect, ppp: f32) -> Option<Pos2> {
    let (px, _) = app.camera.project(p)?;
    let s = Pos2::new(
        rect.min.x + px.x as f32 / ppp,
        rect.min.y + px.y as f32 / ppp,
    );
    s.is_finite().then_some(s)
}

/// Model length of one point at `p`.
fn per_point(app: &CadApp, p: DVec3, ppp: f32) -> f64 {
    app.camera.pixel_size_at(p) * ppp as f64
}

/// The ray through a screen point.
fn ray_at(app: &CadApp, p: Pos2, rect: egui::Rect, ppp: f32) -> Ray3 {
    let px = DVec2::new(
        ((p.x - rect.min.x) * ppp) as f64,
        ((p.y - rect.min.y) * ppp) as f64,
    );
    app.camera.ray(px)
}

/// The radius an arc is drawn at: its own, or a fixed size on the screen.
fn arc_radius(app: &CadApp, h: &FeatureHandle, ppp: f32) -> f64 {
    if h.radius > 0.0 {
        h.radius
    } else {
        ARC as f64 * per_point(app, h.origin, ppp)
    }
}

/// Reads the dialog's handles again when its feature or the document
/// changed (not while one is dragged: the drag measures from the handle it
/// grabbed). No dialog, no handles.
pub fn sync(app: &mut CadApp) {
    if app.manipulator.drag.is_some() {
        return;
    }
    let id = match &app.dialog {
        Some(Dialog::FeatureEdit {
            id,
            awaiting_profiles: false,
            ..
        }) => *id,
        _ => {
            app.manipulator.handles.clear();
            app.manipulator.read_for = None;
            app.manipulator.hot = None;
            return;
        }
    };
    let key = (id, app.session.revision);
    if app.manipulator.read_for == Some(key) {
        return;
    }
    let handles = dialog_handles(app, id);
    app.manipulator.handles = handles;
    app.manipulator.read_for = Some(key);
    app.manipulator.hot = None;
}

/// The handles of feature `id` whose field the open dialog shows.
fn dialog_handles(app: &CadApp, id: FeatureId) -> Vec<FeatureHandle> {
    let Some(Dialog::FeatureEdit { fields, .. }) = &app.dialog else {
        return Vec::new();
    };
    let mut handles = cad_api::feature_handles(&app.session, id);
    handles.retain(|h| {
        fields.iter().any(|f| {
            f.key == h.key
                && match h.component {
                    None => f.kind == FieldKind::Expr,
                    Some(_) => f.kind == FieldKind::Vec3,
                }
        })
    });
    handles
}

/// Lays the handles out on the screen.
pub fn layout(app: &CadApp, rect: egui::Rect, ppp: f32) -> Vec<Laid> {
    let mut out = Vec::new();
    for (index, h) in app.manipulator.handles.iter().enumerate() {
        if let Some(l) = lay(app, index, h, rect, ppp) {
            out.push(l);
        }
    }
    out
}

fn lay(app: &CadApp, index: usize, h: &FeatureHandle, rect: egui::Rect, ppp: f32) -> Option<Laid> {
    let screen = |p: DVec3| to_screen(app, p, rect, ppp);
    match h.kind {
        HandleKind::Arrow => {
            let at = h.grip(0.0);
            let upp = per_point(app, at, ppp);
            // An arrow points away from where its value is zero: dragged
            // through zero it turns round.
            let dir = if h.value * h.scale < 0.0 {
                -h.axis
            } else {
                h.axis
            };
            let base = screen(at)?;
            let tip = screen(at + dir * (ARROW as f64 * upp))?;
            Some(Laid {
                index,
                grip: base,
                line: vec![base, tip],
                centre: None,
                ring: Vec::new(),
            })
        }
        HandleKind::Triad => {
            // The three arrows start clear of the triad's middle, where
            // they meet: each is grabbed by its shaft.
            let at = h.grip(0.0);
            let upp = per_point(app, at, ppp);
            let start = screen(at + h.axis * (TRIAD_START as f64 * upp))?;
            let tip = screen(at + h.axis * (ARROW as f64 * upp))?;
            Some(Laid {
                index,
                grip: start + (tip - start) * 0.5,
                line: vec![start, tip],
                centre: screen(at),
                ring: Vec::new(),
            })
        }
        HandleKind::Knob => {
            let at = h.grip(0.0);
            let upp = per_point(app, at, ppp);
            let grip = screen(at)?;
            let a = screen(at - h.axis * (GUIDE as f64 * upp))?;
            let b = screen(at + h.axis * (GUIDE as f64 * upp))?;
            Some(Laid {
                index,
                grip,
                line: vec![a, b],
                centre: None,
                ring: Vec::new(),
            })
        }
        HandleKind::Arc => {
            let r = arc_radius(app, h, ppp);
            let sweep = h.value * h.scale;
            let steps = ((sweep.abs() / TAU) * ARC_SEGMENTS).ceil().max(2.0) as usize;
            let line: Vec<Pos2> = (0..=steps)
                .filter_map(|i| screen(h.arc_point(sweep * i as f64 / steps as f64, r)))
                .collect();
            let round = h.max.is_none_or(|m| m >= TAU - 1e-9);
            let ring = if round {
                let n = ARC_SEGMENTS as usize;
                (0..n)
                    .filter_map(|i| screen(h.arc_point(TAU * i as f64 / n as f64, r)))
                    .collect()
            } else {
                Vec::new()
            };
            Some(Laid {
                index,
                grip: screen(h.arc_point(sweep, r))?,
                line,
                centre: screen(h.origin),
                ring,
            })
        }
    }
}

/// Distance from `p` to the segment `ab`.
fn segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    let t = if len2 > 0.0 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}

/// How far `p` is from a laid-out handle, in points (`None`: too far to
/// grab it).
fn reach(l: &Laid, kind: HandleKind, p: Pos2) -> Option<f32> {
    let grip = p.distance(l.grip);
    let d = match kind {
        HandleKind::Arrow | HandleKind::Triad => {
            let shaft = segment_distance(p, l.line[0], l.line[1]);
            // The head is wider than the shaft.
            let head = p.distance(l.line[1]) - HEAD_HALF;
            let d = shaft.min(head);
            if kind == HandleKind::Arrow {
                d.min(grip - KNOB)
            } else {
                d
            }
        }
        HandleKind::Knob => grip - KNOB,
        HandleKind::Arc => {
            let sweep = l
                .line
                .windows(2)
                .map(|w| segment_distance(p, w[0], w[1]))
                .fold(f32::INFINITY, f32::min);
            (grip - KNOB).min(sweep + 2.0)
        }
    };
    (d <= PICK).then_some(d.max(0.0))
}

/// The handle under `p`, the nearest when several are.
pub fn hit(app: &CadApp, laid: &[Laid], p: Pos2) -> Option<usize> {
    laid.iter()
        .filter_map(|l| {
            let h = app.manipulator.handles.get(l.index)?;
            reach(l, h.kind, p).map(|d| (d, l.index))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, i)| i)
}

/// Where the pointer's ray meets the handle: its parameter along an arrow's
/// or knob's axis line (the closest point between the ray and the line),
/// or its angle about an arc's axis in the arc's plane. `None` when the
/// axis (or the arc's plane) is seen end on.
fn pointer_place(h: &FeatureHandle, ray: &Ray3) -> Option<f64> {
    match h.kind {
        HandleKind::Arrow | HandleKind::Knob | HandleKind::Triad => {
            let (u, v) = (h.axis, ray.dir.normalize());
            let w0 = h.origin - ray.origin;
            let b = u.dot(v);
            let denom = 1.0 - b * b;
            if denom < 1e-6 {
                return None;
            }
            let (d, e) = (u.dot(w0), v.dot(w0));
            Some((b * e - d) / denom)
        }
        HandleKind::Arc => {
            let n = h.axis;
            let dn = ray.dir.normalize().dot(n);
            if dn.abs() < 0.03 {
                return None;
            }
            let t = (h.origin - ray.origin).dot(n) / dn;
            let p = ray.origin + ray.dir.normalize() * t;
            let v = p - h.origin;
            let side = n.cross(h.reference);
            let (x, y) = (v.dot(h.reference), v.dot(side));
            (x * x + y * y > 1e-18).then(|| y.atan2(x))
        }
    }
}

/// `a` wrapped into (−π, π].
fn wrap(a: f64) -> f64 {
    let w = (a + PI).rem_euclid(TAU) - PI;
    if w <= -PI { w + TAU } else { w }
}

/// The value of a handle as the field shows it: in document units at the
/// display precision ("12.5 mm", "30 deg"), and that value.
fn value_text(app: &CadApp, h: &FeatureHandle, v: f64) -> (String, f64) {
    let settings = app.session.document.settings();
    let unit = if h.unit == Unit::Angle {
        Unit::Angle
    } else {
        Unit::Length
    };
    let precision = if unit == Unit::Angle {
        settings.angle_precision
    } else {
        settings.length_precision
    }
    .min(9) as i32;
    let factor = match unit {
        Unit::Angle => settings.angle_unit.radians(),
        _ => settings.length_unit.millimeters(),
    };
    let step = 10f64.powi(-precision);
    let mut shown = (v / factor / step).round() * step;
    // A radius, a depth, a thickness stay above zero.
    if h.min == Some(0.0) && shown <= 0.0 {
        shown = step;
    }
    let value = cad_doc::Value {
        value: shown * factor,
        unit,
    };
    (settings.format(value), value.value)
}

/// The value at the pointer `p` for the drag `d`, snapped with Shift and
/// kept in range.
fn drag_value(app: &CadApp, d: &mut Drag, p: Pos2, shift: bool) -> Option<f64> {
    let (rect, ppp) = view(app);
    let ray = ray_at(app, p, rect, ppp);
    let h = &d.handle;
    let start = d.start?;
    let now = pointer_place(h, &ray)?;
    let moved = if h.kind == HandleKind::Arc {
        // Unwrapped: a drag on round past a half turn goes on growing.
        let a = d.last_angle + wrap(now - wrap(d.last_angle));
        d.last_angle = a;
        a - start
    } else {
        now - start
    };
    let mut v = h.value + moved / h.scale;
    if shift {
        let step = if h.unit == Unit::Angle {
            ANGLE_SNAP
        } else {
            app.session
                .document
                .settings()
                .snap_increment_mm
                .unwrap_or_else(|| app.grid_step())
        };
        if step > 0.0 {
            v = (v / step).round() * step;
        }
    }
    Some(h.clamp(v))
}

/// The text a dialog field shows for the handle's field.
fn field_text(app: &CadApp, h: &FeatureHandle) -> Option<String> {
    let Some(Dialog::FeatureEdit { fields, .. }) = &app.dialog else {
        return None;
    };
    fields
        .iter()
        .find(|f| f.key == h.key)
        .map(|f| f.value.clone())
}

/// Puts `text` in the dialog's field of the dragged handle and sends it
/// through `feature.edit`, as the field does when it is typed in.
fn apply(app: &mut CadApp, d: &Drag, text: &str) {
    let h = &d.handle;
    let blend = matches!(
        app.session.document.feature(d.feature).map(|f| &f.kind),
        Some(cad_doc::FeatureKind::Blend(_))
    );
    let before_text = field_text(app, h);
    let depth = app.session.document.undo_depth();
    let value = {
        let Some(Dialog::FeatureEdit { fields, .. }) = &mut app.dialog else {
            return;
        };
        let Some(f) = fields.iter_mut().find(|f| f.key == h.key) else {
            return;
        };
        match h.component {
            Some(c) => {
                let mut parts: Vec<String> =
                    f.value.split(',').map(|t| t.trim().to_string()).collect();
                if parts.len() != 3 || c > 2 {
                    return;
                }
                parts[c] = text.to_string();
                f.value = parts.join(", ");
                json!(parts)
            }
            None => {
                f.value = text.to_string();
                json!(text)
            }
        }
    };
    let mut changes = serde_json::Map::new();
    changes.insert(h.key.to_string(), value);
    let r = app.run(
        "feature.edit",
        json!({"id": d.feature.0, "changes": changes.clone()}),
    );
    if blend && r.is_err() {
        // A topology that cannot blend at any size still reports why,
        // while keeping the last valid preview visible during this drag.
        app.session.document.rollback_to(depth);
        app.session.regenerate();
        if let Some(Dialog::FeatureEdit { fields, .. }) = &mut app.dialog
            && let Some(f) = fields.iter_mut().find(|f| f.key == h.key)
            && let Some(old) = before_text
        {
            f.value = old;
        }
    } else if blend && let Some(Dialog::FeatureEdit { fields, .. }) = &mut app.dialog {
        crate::dialogs::sync_blend_limit_fields(&app.session, d.feature, fields);
    }
    if let Some(Dialog::FeatureEdit { error, tool, .. }) = &mut app.dialog {
        // The tool run keeps the value for a run of its command again
        // (a field of the tool's changed, `tool_dialog::rerun`).
        if r.is_ok()
            && let Some(t) = tool
        {
            t.edits.extend(changes);
        }
        *error = r.err().map(|e| e.to_string());
    }
}

/// One step of a drag: the pointer at `p`; `past` when the press tracker
/// already calls the press a drag (a swing out and back within a frame).
fn step(app: &mut CadApp, d: &mut Drag, p: Pos2, shift: bool, threshold: f32, past: bool) {
    if !d.moved {
        if p.distance(d.from) <= threshold && !past {
            return;
        }
        d.moved = true;
    }
    let Some(v) = drag_value(app, d, p, shift) else {
        return;
    };
    let (text, v) = value_text(app, &d.handle, v);
    if d.applied.as_deref() == Some(text.as_str()) {
        return;
    }
    apply(app, d, &text);
    d.applied = field_text(app, &d.handle).or(Some(text));
    // The grips of the field follow (both arrows of a symmetric extrude);
    // the others are read again from the document (the triad's other
    // arrows move with the body).
    let (key, component) = (d.handle.key, d.handle.component);
    let fresh = dialog_handles(app, d.feature);
    let blend = matches!(
        app.session.document.feature(d.feature).map(|f| &f.kind),
        Some(cad_doc::FeatureKind::Blend(_))
    );
    if blend
        && let Some(h) = fresh
            .iter()
            .find(|h| h.key == key && h.component == component)
        && h.max.is_some()
    {
        d.handle.max = h.max;
    }
    let m = &mut app.manipulator;
    for (i, h) in m.handles.iter_mut().enumerate() {
        if h.key == key && h.component == component {
            if blend
                && let Some(actual) = fresh
                    .iter()
                    .find(|f| f.key == key && f.component == component)
            {
                *h = actual.clone();
            } else {
                h.value = v;
            }
        } else if let Some(f) = fresh.get(i)
            && f.key == h.key
            && f.component == h.component
        {
            *h = f.clone();
        }
    }
}

/// The drag ended (released, or the button was lost): one undo step.
fn finish(app: &mut CadApp, d: Drag) {
    if d.moved && app.session.document.undo_depth() > d.undo_depth + 1 {
        app.session.document.collapse_undo(d.undo_depth);
    }
    if let Some(t) = &d.applied {
        let note = app
            .session
            .document
            .result(d.feature)
            .and_then(|r| r.messages.first());
        app.status = note.map_or_else(
            || format!("{}: {t}", d.handle.label),
            |m| format!("{}: {m}", d.handle.label),
        );
    }
    reread(app);
}

/// The handles are read again from the document at the next frame (they
/// stay drawn until then).
fn reread(app: &mut CadApp) {
    let m = &mut app.manipulator;
    m.read_for = m.read_for.map(|(f, _)| (f, u64::MAX));
}

/// Starts dragging handle `i`, pressed at `at`.
fn begin(app: &mut CadApp, i: usize, at: Pos2) {
    let Some(Dialog::FeatureEdit { id, .. }) = &app.dialog else {
        return;
    };
    let feature = *id;
    let Some(h) = app.manipulator.handles.get(i).cloned() else {
        return;
    };
    let (rect, ppp) = view(app);
    let ray = ray_at(app, at, rect, ppp);
    let start = pointer_place(&h, &ray);
    let before = field_text(app, &h).unwrap_or_default();
    app.manipulator.drag = Some(Drag {
        index: i,
        feature,
        undo_depth: app.session.document.undo_depth(),
        before,
        from: at,
        moved: false,
        start,
        last_angle: start.unwrap_or(0.0),
        applied: None,
        handle: h,
    });
    app.manipulator.hot = Some(i);
}

/// The primary button events of this frame: the press and the release
/// (where, and the keys held).
type ButtonEvent = Option<(Pos2, egui::Modifiers)>;

fn button_events(ctx: &egui::Context) -> (ButtonEvent, ButtonEvent) {
    ctx.input(|i| {
        let mut press = None;
        let mut release = None;
        for e in &i.events {
            if let egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers,
            } = e
            {
                if *pressed {
                    press = Some((*pos, *modifiers));
                } else {
                    release = Some((*pos, *modifiers));
                }
            }
        }
        (press, release)
    })
}

/// Does the open dialog still edit `feature`?
fn edits(app: &CadApp, feature: FeatureId) -> bool {
    matches!(&app.dialog, Some(Dialog::FeatureEdit { id, .. }) if *id == feature)
}

/// One frame of the manipulators in the viewport, after the press tracker
/// (`gesture`) has followed the left button. A press on a handle belongs
/// to the handle once the pointer goes past the drag threshold: returns
/// whether a handle is being dragged (or was let go after a drag) this
/// frame, and the selection then leaves the pointer alone (no window, no
/// pick). A press on a handle released where it went down is a click like
/// any other: it picks what lies under the handle (a selection field goes
/// on taking its clicks).
pub fn interact(app: &mut CadApp, response: &egui::Response, gesture: Gesture) -> bool {
    sync(app);
    let ctx = response.ctx.clone();
    let threshold = ctx.options(|o| o.input_options.max_click_dist);
    let (press, release) = button_events(&ctx);
    let (latest, shift_now, down) = ctx.input(|i| {
        (
            i.pointer.latest_pos(),
            i.modifiers.shift,
            i.pointer.primary_down(),
        )
    });
    // The tracker calls the press a drag: past the threshold.
    let past = matches!(gesture, Gesture::Drag { .. });
    if let Some(mut d) = app.manipulator.drag.take() {
        if !edits(app, d.feature) {
            // The dialog went (another tool took its place): the rest of
            // a drag is nobody's.
            if d.moved
                && let Some(p) = &mut app.model_select.press
            {
                p.cancelled = true;
            }
            reread(app);
            return d.moved;
        }
        let moved = if let Some((p, keys)) = release {
            step(app, &mut d, p, keys.shift, threshold, past);
            let moved = d.moved;
            finish(app, d);
            moved
        } else if !down {
            // The release never came (the window lost the pointer).
            let moved = d.moved;
            finish(app, d);
            moved
        } else {
            if let Some(p) = latest {
                step(app, &mut d, p, shift_now, threshold, past);
            }
            let moved = d.moved;
            app.manipulator.drag = Some(d);
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            moved
        };
        return moved;
    }
    if app.manipulator.handles.is_empty() {
        app.manipulator.hot = None;
        return false;
    }
    let (rect, ppp) = view(app);
    let laid = layout(app, rect, ppp);
    // A press on the canvas this frame (the tracker follows it), on a
    // handle: the handle follows the pointer once it goes past the drag
    // threshold.
    if let Some((at, _)) = press
        && app
            .model_select
            .press
            .is_some_and(|p| p.origin == at && !p.cancelled)
        && let Some(i) = hit(app, &laid, at)
    {
        begin(app, i, at);
        ctx.set_cursor_icon(egui::CursorIcon::Grab);
        return false;
    }
    // Another press is going on (a window being dragged across a handle):
    // the pointer is the selection's.
    if app.model_select.press.is_some() {
        app.manipulator.hot = None;
        return false;
    }
    app.manipulator.hot = response.hover_pos().and_then(|p| hit(app, &laid, p));
    if app.manipulator.hot.is_some() {
        ctx.set_cursor_icon(egui::CursorIcon::Grab);
    }
    false
}

/// Esc during a drag: the value goes back to what it was at the press, the
/// preview with it, and no undo step is left; the press ends (its release
/// does nothing). Returns whether a drag was given up.
pub fn cancel(app: &mut CadApp) -> bool {
    let Some(d) = app.manipulator.drag.take() else {
        return false;
    };
    if app.session.document.undo_depth() > d.undo_depth {
        app.session.document.rollback_to(d.undo_depth);
        app.session.regenerate();
    }
    if let Some(Dialog::FeatureEdit { fields, error, .. }) = &mut app.dialog
        && let Some(f) = fields.iter_mut().find(|f| f.key == d.handle.key)
    {
        f.value = d.before.clone();
        *error = None;
    }
    if let Some(p) = &mut app.model_select.press {
        p.cancelled = true;
    }
    reread(app);
    app.manipulator.hot = None;
    app.status = format!("{}: put back", d.handle.label);
    true
}

/// The grip of the handle that sets `key` (and `component`), on the screen
/// (the `n`-th such handle: a symmetric extrude has two).
#[cfg(test)]
pub fn grip(app: &CadApp, key: &str, component: Option<usize>, n: usize) -> Option<Pos2> {
    let (rect, ppp) = view(app);
    layout(app, rect, ppp)
        .into_iter()
        .filter(|l| {
            app.manipulator
                .handles
                .get(l.index)
                .is_some_and(|h| h.key == key && h.component == component)
        })
        .nth(n)
        .map(|l| l.grip)
}

/// The screen point `delta` along the handle's axis from its grip (an arc:
/// the grip turned by `delta` radians): where to drag it to change its
/// value by `delta / scale`.
#[cfg(test)]
pub fn grip_moved(
    app: &CadApp,
    key: &str,
    component: Option<usize>,
    n: usize,
    delta: f64,
) -> Option<Pos2> {
    let (rect, ppp) = view(app);
    let h = app
        .manipulator
        .handles
        .iter()
        .filter(|h| h.key == key && h.component == component)
        .nth(n)?;
    // Measured as a drag measures it: from where the ray through the grip
    // meets the handle.
    let at = grip(app, key, component, n)?;
    let place = pointer_place(h, &ray_at(app, at, rect, ppp))?;
    let p = match h.kind {
        HandleKind::Arc => h.arc_point(place + delta, arc_radius(app, h, ppp)),
        _ => h.origin + h.axis * (place + delta),
    };
    to_screen(app, p, rect, ppp)
}

/// Draws the handles over the model.
pub fn draw(app: &CadApp, painter: &Painter, rect: egui::Rect, ppp: f32) {
    let m = &app.manipulator;
    // Only for the dialog they were read for (it may have closed since).
    let current = match &app.dialog {
        Some(Dialog::FeatureEdit { id, .. }) => m.read_for.is_some_and(|(f, _)| f == *id),
        _ => false,
    };
    if m.handles.is_empty() || !(current || m.drag.is_some()) {
        return;
    }
    let dragging = m.drag.as_ref().map(|d| d.index);
    let active = dragging.or(m.hot);
    let laid = layout(app, rect, ppp);
    for l in &laid {
        let Some(h) = m.handles.get(l.index) else {
            continue;
        };
        let on = active == Some(l.index)
            || dragging.is_some_and(|i| {
                m.handles
                    .get(i)
                    .is_some_and(|d| d.key == h.key && d.component == h.component)
            });
        let base = match (h.kind, h.component) {
            (HandleKind::Triad, Some(c)) => TRIAD[c.min(2)],
            _ => IDLE,
        };
        let ink = match (on, h.kind) {
            (true, HandleKind::Triad) => base.lerp_to_gamma(Color32::WHITE, 0.4),
            (true, _) => ACTIVE,
            (false, _) => base,
        };
        let width = if on { 3.6 } else { 2.8 };
        match h.kind {
            HandleKind::Arrow => paint_arrow(painter, l, ink, width, true),
            HandleKind::Triad => {
                paint_arrow(painter, l, ink, width, false);
                if let Some(c) = l.centre {
                    painter.circle_filled(c, 4.5, HALO);
                    painter.circle_filled(c, 3.0, IDLE);
                }
            }
            HandleKind::Knob => {
                // The guide across the edge, its head where the value grows.
                let [a, b] = [l.line[0], l.line[1]];
                painter.line_segment([a, b], Stroke::new(3.5, HALO));
                painter.line_segment([a, b], Stroke::new(1.4, ink));
                let along = b - a;
                if along.length() > 6.0 {
                    let u = along / along.length();
                    let n = egui::vec2(-u.y, u.x);
                    let neck = b - u * 7.0;
                    let head = vec![b, neck + n * 3.5, neck - n * 3.5];
                    painter.add(Shape::convex_polygon(head, ink, Stroke::new(1.0, HALO)));
                }
                paint_knob(painter, l.grip, ink, on);
            }
            HandleKind::Arc => {
                if l.ring.len() >= 3 {
                    painter.add(Shape::closed_line(
                        l.ring.clone(),
                        Stroke::new(1.2, ink.gamma_multiply(0.45)),
                    ));
                }
                if let Some(c) = l.centre
                    && let Some(first) = l.line.first()
                {
                    painter.line_segment([c, *first], Stroke::new(1.0, ink.gamma_multiply(0.6)));
                }
                if l.line.len() >= 2 {
                    painter.add(Shape::line(l.line.clone(), Stroke::new(width + 2.5, HALO)));
                    painter.add(Shape::line(l.line.clone(), Stroke::new(width, ink)));
                }
                paint_knob(painter, l.grip, ink, on);
            }
        }
    }
    // The value of the handle under the pointer or being dragged, by it.
    if let Some(i) = active
        && let Some(l) = laid.iter().find(|l| l.index == i)
        && let Some(h) = m.handles.get(i)
    {
        let text = match &m.drag {
            Some(d) if d.applied.is_some() => d.applied.clone().unwrap_or_default(),
            _ => value_text(app, h, h.value).0,
        };
        let label = format!("{} {text}", h.label);
        let font = egui::FontId::proportional(12.0);
        let galley = painter.layout_no_wrap(label, font, Color32::WHITE);
        let at = l.grip + egui::vec2(14.0, -14.0 - galley.size().y);
        let bg = egui::Rect::from_min_size(at, galley.size()).expand(4.0);
        painter.rect_filled(bg, 4.0, Color32::from_black_alpha(200));
        painter.galley(at, galley, Color32::WHITE);
    }
}

/// An arrow along a laid-out shaft with a filled head (and a dot at its
/// base, the grip of a distance arrow).
fn paint_arrow(painter: &Painter, l: &Laid, ink: Color32, width: f32, dot: bool) {
    let [start, tip] = [l.line[0], l.line[1]];
    let along = tip - start;
    let len = along.length();
    if len < 3.0 {
        // Seen end on: a ring with a dot.
        painter.circle_stroke(start, KNOB + 1.0, Stroke::new(width + 2.5, HALO));
        painter.circle_stroke(start, KNOB + 1.0, Stroke::new(width, ink));
        painter.circle_filled(start, 2.5, ink);
        return;
    }
    let u = along / len;
    let n = egui::vec2(-u.y, u.x);
    let head = HEAD.min(len * 0.6);
    let neck = tip - u * head;
    let triangle = vec![tip, neck + n * HEAD_HALF, neck - n * HEAD_HALF];
    painter.line_segment([start, neck], Stroke::new(width + 2.5, HALO));
    painter.add(Shape::convex_polygon(
        triangle.clone(),
        HALO,
        Stroke::new(2.0, HALO),
    ));
    painter.line_segment([start, neck], Stroke::new(width, ink));
    painter.add(Shape::convex_polygon(triangle, ink, Stroke::NONE));
    if dot {
        painter.circle_filled(start, 3.5, HALO);
        painter.circle_filled(start, 2.5, ink);
    }
}

/// A knob: a ball with a dark rim (white-outlined while active).
fn paint_knob(painter: &Painter, at: Pos2, ink: Color32, on: bool) {
    painter.circle_filled(at, KNOB + 1.5, HALO);
    painter.circle_filled(at, KNOB, ink);
    if on {
        painter.circle_stroke(at, KNOB, Stroke::new(1.2, Color32::WHITE));
    }
}

#[cfg(test)]
mod tests;

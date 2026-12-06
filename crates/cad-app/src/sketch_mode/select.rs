//! Selection and dragging with the Select tool (click selection,
//! window / freeform / paint selection and dragging, spec 7.1 to 7.4).
//!
//! * **Click**: selects what is under the cursor, a point before a curve,
//!   and inside a closed profile where nothing else is, the profile (tinted
//!   in the selection colour, the one under the pointer in the hover colour).
//!   `Ctrl` (`Cmd` on a Mac) toggles it in or out of the selection, `Shift`
//!   adds it; a click on empty canvas clears the selection (a modifier keeps
//!   it), and so does `Esc`. A press is a click while the pointer stays
//!   within the drag threshold (6 points) of where the button went down,
//!   however long it is held, and a drag from there once it goes further;
//!   the keys count when held at the press, during it or at the release. The
//!   left button is followed as in model mode ([`follow`],
//!   [`crate::model_select::gesture`]), not through egui's click and drag
//!   flags (egui ends a click after 0.8 s, and its key state at the end of a
//!   frame has lost a key let go together with the button).
//! * **Window, Freeform and Paint selection** (keys `1`, `2`, `3`): a press on
//!   empty canvas dragged across it. A window dragged from left to right
//!   takes the entities it encloses completely (solid outline); dragged from
//!   right to left it also takes those it touches (dashed, "crossing"). A
//!   freeform lasso encloses when it runs clockwise and crosses when it runs
//!   counter-clockwise (the reference documentation is contradictory here, see the spec).
//!   Paint takes what the pointer passes over. With `Ctrl` or `Shift` held
//!   at the press the result is added to the selection (a window or a lasso
//!   also adds with a key pressed during it or held at its release).
//! * **Dragging** is not Move/Copy: what is dragged follows the cursor
//!   with the solver, the rest of the sketch keeping its constraints. A
//!   point follows the cursor, snaps, and a drop adds the constraints the
//!   snap implies. A circle or an arc dragged by its rim changes size, the
//!   usual way: a circle about its centre, an arc bulging
//!   between its end points (where the size is held the curve moves
//!   instead). A line, a spline or an ellipse, and any curve that is part of
//!   a larger selection (which then moves along), is translated by the
//!   cursor's motion through `sketch.move`'s kernel code: connected curves
//!   stretch and fixed geometry stays. A sketch that cannot follow is rolled
//!   back, and a drag is one undo step (none when nothing moved).
//!
//! Hit tests of the gestures are made in screen space, on the curves as
//! drawn, so they follow what the user sees whatever the camera does.

use super::{hover_targets, snap_cursor, to_screen, uv_at};
use crate::app::{CadApp, colors};
use crate::model_select::Gesture;
use crate::sketch_commit;
use crate::sketch_snap::{Snap, SnapKind};
use cad_doc::FeatureId;
use cad_geom::TessTol;
use cad_math::{DVec2, Frame, Vec2};
use cad_sketch::modify::{Motion, MoveOptions, move_copy};
use cad_sketch::{ConstraintKind, DragCache, Entity, EntityId, Sketch, SolveStatus};
use egui::{Color32, Pos2, Rect, Stroke, vec2};

// ---------------------------------------------------------------------
// State
// ---------------------------------------------------------------------

/// The Selection Filters (7.3) for the Select tool: what a click, a
/// hover or a window can take in the sketch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectFilter {
    /// Sketch Curves.
    pub curves: bool,
    /// Sketch Points.
    pub points: bool,
    /// Sketch Geometry Constraints (their glyphs).
    pub constraints: bool,
    /// Dimensions (their labels).
    pub dimensions: bool,
}

impl Default for SelectFilter {
    fn default() -> Self {
        Self {
            curves: true,
            points: true,
            constraints: true,
            dimensions: true,
        }
    }
}

impl SelectFilter {
    /// Can `id` of `sk` be selected?
    pub fn takes(&self, sk: &cad_sketch::Sketch, id: EntityId) -> bool {
        match sk.entities.get(&id) {
            Some(Entity::Point { .. }) => self.points,
            Some(_) => self.curves,
            None => false,
        }
    }
}

/// Modes of the Select tool (keys `1`, `2` and `3`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectMode {
    /// Drag a rectangle: left to right encloses, right to left crosses.
    #[default]
    Window,
    /// Draw a lasso: clockwise encloses, counter-clockwise crosses.
    Freeform,
    /// Drag over the entities to add them.
    Paint,
}

impl SelectMode {
    /// The modes, in the order of the keys.
    pub const ALL: [SelectMode; 3] = [SelectMode::Window, SelectMode::Freeform, SelectMode::Paint];

    /// The name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            SelectMode::Window => "Window Selection",
            SelectMode::Freeform => "Freeform Selection",
            SelectMode::Paint => "Paint Selection",
        }
    }

    /// The key that switches to the mode.
    pub fn key(self) -> &'static str {
        match self {
            SelectMode::Window => "1",
            SelectMode::Freeform => "2",
            SelectMode::Paint => "3",
        }
    }

    /// What dragging on empty canvas does in the mode.
    pub fn tip(self) -> &'static str {
        match self {
            SelectMode::Window => {
                "Drag a rectangle: left to right takes what it encloses, right to left also what it touches"
            }
            SelectMode::Freeform => {
                "Draw a lasso: clockwise takes what it encloses, counter-clockwise also what it touches"
            }
            SelectMode::Paint => "Drag across the entities to select them",
        }
    }
}

/// A selection gesture in progress: a press on empty canvas, dragged.
#[derive(Clone, Debug)]
pub struct Marquee {
    /// The selection mode it was started in.
    pub mode: SelectMode,
    /// The pointer path in screen points: where the button went down, then
    /// where the pointer went (a window keeps just the first and the last
    /// point).
    pub path: Vec<Pos2>,
    /// `Ctrl` or `Shift` was held at the press (with the Select tool also
    /// during the gesture or at its release; a paint has cleared the
    /// selection at its start without one): the result adds to the
    /// selection instead of replacing it.
    pub additive: bool,
    /// What the gesture would select if it ended now (paint selection adds
    /// to the selection right away and keeps this empty).
    pub pending: Vec<EntityId>,
}

impl Marquee {
    /// Does the gesture take what it touches and not only what it encloses?
    /// A window dragged right to left, a lasso run counter-clockwise.
    pub fn crossing(&self) -> bool {
        let (Some(first), Some(last)) = (self.path.first(), self.path.last()) else {
            return false;
        };
        match self.mode {
            SelectMode::Window => last.x < first.x,
            SelectMode::Freeform => signed_area(&self.path) < 0.0,
            SelectMode::Paint => false,
        }
    }

    /// The rectangle of a window gesture.
    pub fn rect(&self) -> Rect {
        match (self.path.first(), self.path.last()) {
            (Some(a), Some(b)) => Rect::from_two_pos(*a, *b),
            _ => Rect::NOTHING,
        }
    }

    /// The polygon that the gesture encloses: the window's rectangle or the
    /// lasso closed from its last point back to its first.
    fn polygon(&self) -> Vec<Pos2> {
        match self.mode {
            SelectMode::Window => {
                let r = self.rect();
                vec![
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                ]
            }
            _ => self.path.clone(),
        }
    }
}

/// What a drag with the Select tool moves.
#[derive(Clone, Debug)]
pub enum DragTarget {
    /// One point, with the solver, and the sketch when the drag started (a
    /// drag that changed nothing leaves no undo step), with what the
    /// solver keeps from one pointer move to the next.
    Point(EntityId, Box<Sketch>, Box<DragCache>),
    /// Curves (the selection they belong to), translated.
    Curves(Box<CurveDrag>),
    /// A circle or arc dragged by its rim: its size follows the cursor.
    Rim(Box<RimDrag>),
}

/// A circle or arc being resized by its rim.
#[derive(Clone, Debug)]
pub struct RimDrag {
    /// The circle or arc.
    pub curve: EntityId,
    /// The sketch when the drag started (a drag that changed nothing leaves
    /// no undo step).
    pub start: Sketch,
    /// What the solver keeps from one pointer move to the next.
    pub cache: DragCache,
}

/// A translation of curves in progress.
#[derive(Clone, Debug)]
pub struct CurveDrag {
    /// What moves: the dragged curve, or the selection that contains it.
    pub entities: Vec<EntityId>,
    /// The sketch when the drag started: every frame moves it afresh by the
    /// whole motion of the cursor, so a drag back to the start leaves no
    /// trace.
    pub start: Sketch,
    /// Where the button went down (sketch coordinates).
    pub from: Vec2,
    /// Did the sketch solve before the drag? (If it did, a result that does
    /// not is refused.)
    pub solvable: bool,
}

/// A drag with the Select tool.
#[derive(Clone, Debug)]
pub struct Drag {
    /// What is dragged.
    pub target: DragTarget,
    /// Undo depth before the drag, so the drag and its constraints are one
    /// undo step.
    pub undo_depth: usize,
    /// What a dragged point was last snapped to.
    pub snap: Option<Snap>,
}

impl super::SketchState {
    /// Switches the Select tool's mode (keys `1`, `2`, `3`) and says so.
    pub fn set_select_mode(&mut self, mode: SelectMode) {
        self.select_mode = mode;
        // A gesture of the old mode is over.
        self.marquee = None;
        self.say(format!("{}: {}", mode.label(), mode.tip()));
    }
}

// ---------------------------------------------------------------------
// The tool
// ---------------------------------------------------------------------

/// The left button on the canvas in one frame of sketch mode, as the Select
/// tool takes it ([`follow`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Button {
    /// What it did: a click, a drag, or nothing to act on yet.
    pub gesture: Gesture,
    /// The pointer went past the drag threshold this frame: a drag begins,
    /// from where the button went down.
    pub drag_began: bool,
    /// The button is still down on the press a drag or a window began with
    /// (also after `Esc` gave the press up).
    pub held: bool,
}

/// Follows the left button on the canvas (`response`) for one frame of
/// sketch mode: a press is a click while the pointer stays within the drag
/// threshold of where it went down, however long the button is held, and a
/// drag once it goes further, with the keys held at the press, during it or
/// at the release ([`crate::model_select::gesture`], which model mode uses;
/// the two never run in the same frame). Called every frame, whatever then
/// takes the frame, so a press is followed from its press to its release.
pub(super) fn follow(app: &mut CadApp, response: &egui::Response) -> Button {
    let was_drag = app.model_select.press.is_some_and(|p| p.dragged);
    let gesture = crate::model_select::gesture(app, response);
    let ended = matches!(gesture, Gesture::Drag { ended: true, .. });
    Button {
        gesture,
        drag_began: matches!(gesture, Gesture::Drag { .. }) && !was_drag,
        held: app.model_select.press.is_some() && !ended,
    }
}

/// One frame of the Select tool, with the left button as [`follow`] saw it.
pub(super) fn select_tool(
    app: &mut CadApp,
    response: &egui::Response,
    button: Button,
    sketch_id: FeatureId,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) {
    let ctx = &response.ctx;
    app.sketch.cursor = None;
    // Press and hold over overlapping entities: the Select Other list (the
    // release of the press that opened it selects nothing).
    if app.sketch.drag.is_none()
        && app.sketch.marquee.is_none()
        && super::select_other::step(app, ctx, response, frame, rect, ppp)
    {
        return;
    }
    // The keys of the press: held as it went down, since, or at the release.
    let (shift, ctrl) = button.gesture.keys().unwrap_or_default();
    if button.drag_began
        && let Gesture::Drag { from, .. } = button.gesture
    {
        begin_gesture(app, from, sketch_id, frame, rect, ppp, ctrl || shift);
    }
    if let Some(drag) = app.sketch.drag.take() {
        step_drag(app, button.held, sketch_id, frame, ppp, drag);
        return;
    }
    if let Some(m) = &mut app.sketch.marquee {
        m.additive |= ctrl || shift;
        step_marquee(app, ctx, button.held, frame, rect, ppp);
        return;
    }
    // PAT-02: a double-click on a pattern glyph reopens its dialog.
    if response.double_clicked()
        && let Some(pid) = app.sketch.hover_pattern
    {
        super::modify::pattern::edit(app, pid);
        return;
    }
    if let Gesture::Click { .. } = button.gesture {
        click(app, ctrl, shift);
    }
}

/// A click: selects, toggles or adds what is under the cursor, or clears.
fn click(app: &mut CadApp, ctrl: bool, shift: bool) {
    // Constraint glyphs.
    if let Some(cid) = app.sketch.hover_glyph {
        app.sketch.dim.label_picks.retain(|c| *c != cid);
        let sel = &mut app.session.selection;
        if !ctrl && !shift {
            sel.sketch_entities.clear();
            sel.sketch_constraints.clear();
        }
        match sel.sketch_constraints.iter().position(|c| *c == cid) {
            Some(i) if ctrl => {
                sel.sketch_constraints.remove(i);
            }
            Some(_) => {}
            None => sel.sketch_constraints.push(cid),
        }
        app.session.revision += 1;
        return;
    }
    let target = if app.sketch.hover_uv.is_some() {
        app.sketch.hover_point.or(app.sketch.hover_entity)
    } else {
        None
    };
    // A glyph picks its whole text.
    if target.is_none()
        && app.sketch.hover_uv.is_some()
        && let Some(t) = app.sketch.hover_text
    {
        super::text::select_text(app, t, ctrl, shift);
        return;
    }
    // Inside a closed profile where nothing else is: the profile.
    if target.is_none()
        && let Some(i) = app.sketch.hover_profile
    {
        select_profile(app, i, ctrl, shift);
        return;
    }
    select_target(app, target, ctrl, shift);
}

/// Applies a click inside profile `i` of the active sketch to the selection:
/// a plain click selects it alone, Shift adds it, Ctrl toggles it.
fn select_profile(app: &mut CadApp, i: usize, ctrl: bool, shift: bool) {
    let Some(p) = app
        .session
        .active_sketch
        .and_then(|s| app.session.document.solved_sketch(s))
        .and_then(|s| s.profiles.get(i).cloned())
    else {
        return;
    };
    let sel = &mut app.session.selection;
    let held = sel.sketch_profiles.iter().position(|q| p.contains(*q));
    match held {
        Some(k) if ctrl => {
            sel.sketch_profiles.remove(k);
        }
        Some(_) if shift => {}
        None if ctrl || shift => sel.sketch_profiles.push(p.interior_point),
        _ => {
            sel.sketch_entities.clear();
            sel.sketch_constraints.clear();
            sel.sketch_texts.clear();
            sel.sketch_profiles = vec![p.interior_point];
        }
    }
    app.session.revision += 1;
}

/// Applies a click on `target` (`None`: empty canvas) to the selection.
pub(super) fn select_target(app: &mut CadApp, target: Option<EntityId>, ctrl: bool, shift: bool) {
    let sel = &mut app.session.selection;
    match target {
        None if ctrl || shift => return,
        None => {
            sel.sketch_entities.clear();
            sel.sketch_constraints.clear();
            sel.sketch_texts.clear();
            sel.sketch_profiles.clear();
        }
        Some(t) if ctrl => match sel.sketch_entities.iter().position(|e| *e == t) {
            Some(i) => {
                sel.sketch_entities.remove(i);
            }
            None => sel.sketch_entities.push(t),
        },
        Some(t) if shift => {
            if !sel.sketch_entities.contains(&t) {
                sel.sketch_entities.push(t);
            }
        }
        Some(t) => {
            sel.sketch_entities = vec![t];
            sel.sketch_constraints.clear();
            sel.sketch_texts.clear();
            sel.sketch_profiles.clear();
        }
    }
    app.session.revision += 1;
}

/// The button went down on something at `press` and the pointer moved away
/// from it past the drag threshold: a point or a curve is dragged, empty
/// canvas starts a selection gesture.
fn begin_gesture(
    app: &mut CadApp,
    press: Pos2,
    sketch_id: FeatureId,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
    additive: bool,
) {
    // Constraint glyphs and dimension labels are not dragged.
    if app.sketch.glyphs.iter().any(|g| g.rect.contains(press))
        || app.sketch.dim_labels.iter().any(|(_, r)| r.contains(press))
    {
        return;
    }
    // What is where the button went down: a fast drag may already be far
    // from it.
    let press_uv = uv_at(app, frame, to_px(press, rect, ppp));
    let (point, curve) = match press_uv {
        Some(uv) => hover_targets(app, frame, uv, ppp),
        None => (app.sketch.hover_point, app.sketch.hover_entity),
    };
    // What the selection filters leave out is not dragged either.
    let f = app.sketch.select_filter;
    let (point, curve) = (point.filter(|_| f.points), curve.filter(|_| f.curves));
    if let Some(p) = point {
        begin_point_drag(app, sketch_id, p);
    } else if let Some(c) = curve {
        if rim_drag(app, c, additive) {
            begin_rim_drag(app, sketch_id, c, additive);
        } else if let Some(from) = press_uv.or(app.sketch.hover_uv) {
            begin_curve_drag(app, sketch_id, c, additive, from);
        }
    } else {
        begin_marquee(app, press, additive);
    }
}

fn to_px(p: Pos2, rect: Rect, ppp: f32) -> DVec2 {
    DVec2::new(
        ((p.x - rect.min.x) * ppp) as f64,
        ((p.y - rect.min.y) * ppp) as f64,
    )
}

// ---------------------------------------------------------------------
// Dragging
// ---------------------------------------------------------------------

fn begin_point_drag(app: &mut CadApp, sketch_id: FeatureId, point: EntityId) {
    let Ok(sf) = app.session.document.sketch(sketch_id) else {
        return;
    };
    let start = Box::new(sf.sketch.clone());
    // One undo step for the whole drag.
    let depth = app.session.document.undo_depth();
    let _ = app.session.document.edit_sketch(sketch_id, |_| {});
    app.sketch.drag = Some(Drag {
        target: DragTarget::Point(point, start, Box::default()),
        undo_depth: depth,
        snap: None,
    });
}

/// The selection a drag of `curve` works on: the curve joins it (so the
/// user sees what moves), replacing it unless a modifier adds.
fn drag_selection(app: &CadApp, curve: EntityId, additive: bool) -> Vec<EntityId> {
    let sel = &app.session.selection.sketch_entities;
    if sel.contains(&curve) {
        sel.clone()
    } else if additive {
        sel.iter().copied().chain([curve]).collect()
    } else {
        vec![curve]
    }
}

/// Is the drag of `curve` a resize by its rim: a circle or an arc that is
/// dragged on its own (a curve in a larger selection moves with it)?
fn rim_drag(app: &CadApp, curve: EntityId, additive: bool) -> bool {
    let round = app.sketch_ref().is_some_and(|sk| {
        matches!(
            sk.entities.get(&curve),
            Some(Entity::Circle { .. } | Entity::Arc { .. })
        )
    });
    round && drag_selection(app, curve, additive) == [curve]
}

/// Makes `curve` part of the selection the way a drag of it does.
fn select_for_drag(app: &mut CadApp, curve: EntityId, additive: bool) {
    let next = drag_selection(app, curve, additive);
    let sel = &mut app.session.selection;
    if sel.sketch_entities != next {
        if !sel.sketch_entities.contains(&curve) && !additive {
            sel.sketch_constraints.clear();
        }
        sel.sketch_entities = next;
        app.session.revision += 1;
    }
}

fn begin_rim_drag(app: &mut CadApp, sketch_id: FeatureId, curve: EntityId, additive: bool) {
    select_for_drag(app, curve, additive);
    let Ok(sf) = app.session.document.sketch(sketch_id) else {
        return;
    };
    let start = sf.sketch.clone();
    let depth = app.session.document.undo_depth();
    let _ = app.session.document.edit_sketch(sketch_id, |_| {});
    app.sketch.drag = Some(Drag {
        target: DragTarget::Rim(Box::new(RimDrag {
            curve,
            start,
            cache: DragCache::default(),
        })),
        undo_depth: depth,
        snap: None,
    });
}

fn begin_curve_drag(
    app: &mut CadApp,
    sketch_id: FeatureId,
    curve: EntityId,
    additive: bool,
    from: Vec2,
) {
    // The curve joins the selection (so the user sees what moves); a curve
    // that is part of the selection takes the rest of it along.
    select_for_drag(app, curve, additive);
    let Ok(sf) = app.session.document.sketch(sketch_id) else {
        return;
    };
    let start = sf.sketch.clone();
    let entities: Vec<EntityId> = app
        .session
        .selection
        .sketch_entities
        .iter()
        .copied()
        .filter(|e| start.entities.contains_key(e))
        .collect();
    let solvable = sketch_ok(app, sketch_id);
    let depth = app.session.document.undo_depth();
    let _ = app.session.document.edit_sketch(sketch_id, |_| {});
    app.sketch.drag = Some(Drag {
        target: DragTarget::Curves(Box::new(CurveDrag {
            entities,
            start,
            from,
            solvable,
        })),
        undo_depth: depth,
        snap: None,
    });
}

/// One frame of a drag; `dragging`: the button is still down (it ends
/// the drag when it comes up).
fn step_drag(
    app: &mut CadApp,
    dragging: bool,
    sketch_id: FeatureId,
    frame: &Frame,
    ppp: f32,
    drag: Drag,
) {
    let Drag {
        target,
        undo_depth,
        mut snap,
    } = drag;
    match target {
        DragTarget::Point(point, start, mut cache) => {
            if !dragging {
                finish_point_drag(app, sketch_id, point, snap, undo_depth, &start);
                return;
            }
            if let Some(raw) = app.sketch.hover_uv {
                let exclude = drag_exclusions(app, sketch_id, point);
                let snapped = snap_cursor(app, frame, sketch_id, ppp, raw, &exclude, None);
                // A sketch that solved stays solved: where the constraints
                // cannot follow the pointer (the solver leaves a conflicting
                // sketch behind) the point keeps its last position.
                let was_ok = sketch_ok(app, sketch_id);
                let backup = app
                    .session
                    .document
                    .sketch(sketch_id)
                    .ok()
                    .map(|f| f.sketch.clone());
                if let Ok(sk) = app.session.document.sketch_mut_no_snapshot(sketch_id) {
                    move_joint(sk, point, snapped.pos);
                    // The cache lives for the gesture: each move costs the
                    // Newton steps (it notices a change of the constraints).
                    let solve =
                        cad_sketch::solve_with_drag_cached(sk, point, snapped.pos, &mut cache);
                    // Only the sketch while dragging; the model follows on
                    // release (`finish_point_drag`).
                    app.session.preview_solved_sketch(sketch_id, solve);
                }
                if was_ok
                    && !sketch_ok(app, sketch_id)
                    && let Some(last) = backup
                    && let Ok(sk) = app.session.document.sketch_mut_no_snapshot(sketch_id)
                {
                    *sk = last;
                    app.session.preview_sketch(sketch_id);
                }
                app.sketch.cursor = Some(snapped.clone());
                snap = Some(snapped);
            }
            app.sketch.drag = Some(Drag {
                target: DragTarget::Point(point, start, cache),
                undo_depth,
                snap,
            });
        }
        DragTarget::Curves(cd) => {
            if !dragging {
                finish_curve_drag(app, sketch_id, &cd, undo_depth);
                return;
            }
            if let Some(now) = app.sketch.hover_uv {
                translate(app, sketch_id, &cd, now - cd.from);
            }
            app.sketch.drag = Some(Drag {
                target: DragTarget::Curves(cd),
                undo_depth,
                snap: None,
            });
        }
        DragTarget::Rim(mut rd) => {
            if !dragging {
                finish_rim_drag(app, sketch_id, &rd, undo_depth);
                return;
            }
            if let Some(now) = app.sketch.hover_uv {
                resize(app, sketch_id, rd.curve, now, &mut rd.cache);
            }
            app.sketch.drag = Some(Drag {
                target: DragTarget::Rim(rd),
                undo_depth,
                snap: None,
            });
        }
    }
}

/// One frame of a rim drag: the circle or arc is solved to pass through the
/// cursor (`cad_sketch::solve_with_rim_drag_cached`, with the gesture's
/// `cache`). A sketch that solved stays solved: where the constraints cannot
/// follow, the curve keeps its last place.
fn resize(
    app: &mut CadApp,
    sketch_id: FeatureId,
    curve: EntityId,
    at: Vec2,
    cache: &mut DragCache,
) {
    let was_ok = sketch_ok(app, sketch_id);
    let Ok(sk) = app.session.document.sketch_mut_no_snapshot(sketch_id) else {
        return;
    };
    let backup = sk.clone();
    if cad_sketch::solve_with_rim_drag_cached(sk, curve, at, cache).is_none() {
        return;
    }
    app.session.preview_sketch(sketch_id);
    if was_ok
        && !sketch_ok(app, sketch_id)
        && let Ok(sk) = app.session.document.sketch_mut_no_snapshot(sketch_id)
    {
        *sk = backup;
        app.session.preview_sketch(sketch_id);
    }
}

/// The rim was let go: the resize is one undo step, none when nothing
/// changed.
fn finish_rim_drag(app: &mut CadApp, sketch_id: FeatureId, rd: &RimDrag, depth: usize) {
    // The drag showed the sketch only: bring the model up to date.
    if app.session.document.is_dirty() {
        app.session.regenerate();
    }
    if changed_since(app, sketch_id, &rd.start) {
        app.session.document.collapse_undo(depth);
    } else {
        app.session.document.rollback_to(depth);
        app.session.regenerate();
    }
}

/// Puts the sketch where moving the dragged curves by `delta` from the
/// start of the drag leaves it, as `sketch.move` would.
fn translate(app: &mut CadApp, sketch_id: FeatureId, cd: &CurveDrag, delta: Vec2) {
    let tol = app.session.document.tol();
    let Ok(sk) = app.session.document.sketch_mut_no_snapshot(sketch_id) else {
        return;
    };
    *sk = cd.start.clone();
    let opts = MoveOptions {
        motion: Motion::Translate(delta),
        copy: false,
    };
    // A zero motion, or one the kernel refuses, leaves the sketch at the
    // start of the drag.
    let _ = move_copy(sk, &cd.entities, &opts, &tol);
    app.session.preview_sketch(sketch_id);
}

/// The curves were dropped: the drag stays one undo step; one that moved
/// nothing leaves no step, and a sketch that cannot follow is rolled back.
fn finish_curve_drag(app: &mut CadApp, sketch_id: FeatureId, cd: &CurveDrag, depth: usize) {
    // The drag showed the sketch only: bring the model up to date.
    if app.session.document.is_dirty() {
        app.session.regenerate();
    }
    if !changed_since(app, sketch_id, &cd.start) {
        app.session.document.rollback_to(depth);
        app.session.regenerate();
    } else if cd.solvable && !sketch_ok(app, sketch_id) {
        // Forgotten rather than undone: a redo must not bring it back.
        app.session.document.rollback_to(depth);
        app.session.regenerate();
        app.sketch.say("The sketch cannot follow that move");
    } else {
        app.session.document.collapse_undo(depth);
    }
}

/// What must not attract a dragged point: the point itself, the points
/// joined to it by coincident constraints (the other end of a line chain
/// joint moves with it, so snapping to it would stall the drag and pile up
/// duplicate constraints on release) and the curves that use any of them.
fn drag_exclusions(app: &CadApp, sketch_id: FeatureId, point: EntityId) -> Vec<EntityId> {
    let Ok(sf) = app.session.document.sketch(sketch_id) else {
        return vec![point];
    };
    let mut out = sketch_commit::coincident_cluster(&sf.sketch, point);
    let owners: Vec<EntityId> = sf
        .sketch
        .entities
        .iter()
        .filter(|(_, e)| e.points().iter().any(|p| out.contains(p)))
        .map(|(id, _)| *id)
        .collect();
    out.extend(owners);
    out
}

/// The points joined by coincident constraints (a corner of a line chain is
/// one end point per line) are one place: they move to the target together.
/// The solver alone would meet them half way, so a joint dragged with the
/// cursor would trail behind it. A joint with a fixed point stays where it
/// is (a fix pins the position the point has when the solver starts).
fn move_joint(sk: &mut Sketch, point: EntityId, target: Vec2) {
    let joint = sketch_commit::coincident_cluster(sk, point);
    let pinned = sk
        .constraints
        .values()
        .any(|c| !c.suppressed && matches!(c.kind, ConstraintKind::Fix(f) if joint.contains(&f)));
    if joint.len() > 1 && !pinned {
        for p in joint {
            sk.set_point(p, target);
        }
    }
}

/// A dragged point was dropped: constraints implied by where it landed are
/// added, as when drawing. A drop that would over-constrain the sketch only
/// keeps the move, and a drag that changed nothing (a point the constraints
/// hold) leaves no undo step.
fn finish_point_drag(
    app: &mut CadApp,
    sketch_id: FeatureId,
    point: EntityId,
    snap: Option<Snap>,
    undo_depth: usize,
    start: &Sketch,
) {
    // The drag showed the sketch alone (its solve status is current); the
    // model is brought up to date once, by the binding command or below.
    if let Some(mut snap) = snap {
        // Only point-like snaps constrain a dragged point.
        snap.align_h = None;
        snap.align_v = None;
        snap.hv = None;
        let constraining = matches!(
            snap.kind,
            Some(
                SnapKind::Origin
                    | SnapKind::Point
                    | SnapKind::EndPoint
                    | SnapKind::Center
                    | SnapKind::Midpoint
                    | SnapKind::OnCurve
                    | SnapKind::Intersection
            )
        );
        if constraining {
            let ok_before = sketch_ok(app, sketch_id);
            let before = app.session.document.undo_depth();
            sketch_commit::bind_point(app, point, &snap);
            if ok_before && !sketch_ok(app, sketch_id) {
                // Forgotten rather than undone: a redo must not bring the
                // constraints back.
                app.session.document.rollback_to(before);
                app.session.regenerate();
                app.sketch.say("That would over-constrain the sketch");
            }
        }
    }
    if changed_since(app, sketch_id, start) {
        app.session.document.collapse_undo(undo_depth);
    } else {
        app.session.document.rollback_to(undo_depth);
    }
    if app.session.document.is_dirty() {
        app.session.regenerate();
    }
}

/// Did a drag change the sketch since `start`: a constraint or an entity
/// added or removed, a point moved or a radius changed by more than the
/// linear tolerance? (A drag the constraints hold still leaves only the
/// solver's rounding.)
fn changed_since(app: &CadApp, sketch_id: FeatureId, start: &Sketch) -> bool {
    let Ok(sf) = app.session.document.sketch(sketch_id) else {
        return false;
    };
    let (sk, tol) = (&sf.sketch, cad_math::Tolerance::default());
    if !sk.constraints.keys().eq(start.constraints.keys())
        || !sk.entities.keys().eq(start.entities.keys())
    {
        return true;
    }
    sk.entities
        .values()
        .zip(start.entities.values())
        .any(|(now, then)| match (now, then) {
            (Entity::Point { pos: a }, Entity::Point { pos: b }) => !tol.pt2_eq(*a, *b),
            (Entity::Circle { radius: a, .. }, Entity::Circle { radius: b, .. })
            | (Entity::Ellipse { minor: a, .. }, Entity::Ellipse { minor: b, .. }) => {
                !tol.eq(*a, *b)
            }
            (a, b) => a != b,
        })
}

fn sketch_ok(app: &CadApp, sketch_id: FeatureId) -> bool {
    app.session
        .document
        .solved_sketch(sketch_id)
        .is_none_or(|s| s.solve.status == SolveStatus::Ok)
}

// ---------------------------------------------------------------------
// Window, freeform and paint selection
// ---------------------------------------------------------------------

pub(super) fn begin_marquee(app: &mut CadApp, press: Pos2, additive: bool) {
    // Painting adds as it goes, so the old selection goes first.
    if !additive && app.sketch.select_mode == SelectMode::Paint {
        let sel = &mut app.session.selection;
        sel.sketch_entities.clear();
        sel.sketch_constraints.clear();
        sel.sketch_profiles.clear();
        app.session.revision += 1;
    }
    app.sketch.marquee = Some(Marquee {
        mode: app.sketch.select_mode,
        path: vec![press],
        additive,
        pending: Vec::new(),
    });
}

/// One frame of a selection gesture; `dragging`: the button is still down
/// (what the gesture holds is selected when it comes up).
pub(super) fn step_marquee(
    app: &mut CadApp,
    ctx: &egui::Context,
    dragging: bool,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) {
    let Some(mut m) = app.sketch.marquee.take() else {
        return;
    };
    let now = ctx.input(|i| i.pointer.latest_pos());
    if let Some(now) = now {
        grow_path(&mut m, now);
        match m.mode {
            SelectMode::Paint => {
                if let [.., a, b] = m.path[..] {
                    paint(app, frame, rect, ppp, a, b);
                }
            }
            _ => m.pending = enclosed_by(app, frame, rect, ppp, &m),
        }
    }
    if dragging {
        app.sketch.marquee = Some(m);
        return;
    }
    // The button is up: what the gesture holds is selected.
    if m.mode != SelectMode::Paint {
        let sel = &mut app.session.selection;
        if !m.additive {
            sel.sketch_entities.clear();
            sel.sketch_constraints.clear();
            sel.sketch_profiles.clear();
        }
        for id in m.pending {
            if !sel.sketch_entities.contains(&id) {
                sel.sketch_entities.push(id);
            }
        }
    }
    app.session.revision += 1;
}

/// Extends the pointer path of a gesture to `now`.
fn grow_path(m: &mut Marquee, now: Pos2) {
    match m.mode {
        // A window is its first and its last point.
        SelectMode::Window => {
            m.path.truncate(1);
            m.path.push(now);
        }
        _ => {
            if m.path.last().is_none_or(|p| p.distance(now) >= MIN_STEP) {
                m.path.push(now);
            }
        }
    }
}

/// Shortest pointer move, in points, that adds a point to a lasso or a paint
/// stroke.
const MIN_STEP: f32 = 2.0;

/// Paint selection: adds the entities under the pointer between two samples
/// of its path (a point before a curve).
fn paint(app: &mut CadApp, frame: &Frame, rect: Rect, ppp: f32, a: Pos2, b: Pos2) {
    let steps = ((a.distance(b) / 3.0).ceil() as usize).max(1);
    let mut found: Vec<EntityId> = Vec::new();
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let p = a + (b - a) * t;
        let Some(uv) = uv_at(app, frame, to_px(p, rect, ppp)) else {
            continue;
        };
        let (point, curve) = hover_targets(app, frame, uv, ppp);
        for id in point.into_iter().chain(curve) {
            if !found.contains(&id) {
                found.push(id);
            }
        }
    }
    let sel = &mut app.session.selection;
    for id in found {
        if !sel.sketch_entities.contains(&id) {
            sel.sketch_entities.push(id);
            app.session.revision += 1;
        }
    }
}

// ---------------------------------------------------------------------
// Hit tests
// ---------------------------------------------------------------------

/// How an entity looks on the screen.
enum Shown {
    Point(Pos2),
    Curve(Vec<Pos2>),
}

/// The entities of the active sketch as drawn, in screen points.
fn shown_entities(app: &CadApp, frame: &Frame, rect: Rect, ppp: f32) -> Vec<(EntityId, Shown)> {
    let Some(sk) = app.sketch_ref() else {
        return Vec::new();
    };
    let tess = TessTol {
        chord: app.camera.pixel_size_at(frame.origin) * 0.5,
        angle: 5f64.to_radians(),
        max_len: 0.0,
    };
    let screen = |uv: Vec2| to_screen(app, frame, uv, rect, ppp);
    // What the palette hides is not taken by a window either, nor what the
    // selection filters leave out.
    let hidden = &app.sketch.hidden;
    let filter = app.sketch.select_filter;
    sk.entities
        .iter()
        .filter(|(id, _)| !super::is_hidden(hidden, **id) && filter.takes(sk, **id))
        .filter_map(|(id, e)| match e {
            Entity::Point { pos } => screen(*pos).map(|p| (*id, Shown::Point(p))),
            _ => {
                let pts: Vec<Pos2> = sk
                    .polyline(*id, &tess)
                    .into_iter()
                    .filter_map(screen)
                    .collect();
                (pts.len() >= 2).then_some((*id, Shown::Curve(pts)))
            }
        })
        .collect()
}

/// The entities a window or lasso gesture would select: those it encloses
/// completely, or (crossing) those it touches too.
fn enclosed_by(app: &CadApp, frame: &Frame, rect: Rect, ppp: f32, m: &Marquee) -> Vec<EntityId> {
    let poly = m.polygon();
    if poly.len() < 3 {
        return Vec::new();
    }
    let crossing = m.crossing();
    shown_entities(app, frame, rect, ppp)
        .into_iter()
        .filter(|(_, s)| match s {
            Shown::Point(p) => inside(&poly, *p),
            Shown::Curve(pts) => curve_picked(&poly, pts, crossing),
        })
        .map(|(id, _)| id)
        .collect()
}

/// Is a curve (a polyline) taken by the polygon: wholly inside it, or, when
/// crossing, touching it?
fn curve_picked(poly: &[Pos2], pts: &[Pos2], crossing: bool) -> bool {
    if crossing {
        pts.iter().any(|p| inside(poly, *p)) || crosses_boundary(poly, pts)
    } else {
        // (A concave lasso can leave a notch between two inside points.)
        pts.iter().all(|p| inside(poly, *p)) && !crosses_boundary(poly, pts)
    }
}

/// Does any segment of the polyline cross an edge of the polygon?
fn crosses_boundary(poly: &[Pos2], pts: &[Pos2]) -> bool {
    pts.windows(2).any(|w| {
        (0..poly.len()).any(|i| segments_meet(w[0], w[1], poly[i], poly[(i + 1) % poly.len()]))
    })
}

/// Is `p` inside the polygon (even-odd rule)?
fn inside(poly: &[Pos2], p: Pos2) -> bool {
    let mut inside = false;
    let mut j = poly.len().saturating_sub(1);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Do the segments `ab` and `cd` meet?
fn segments_meet(a: Pos2, b: Pos2, c: Pos2, d: Pos2) -> bool {
    let side = |p: Pos2, q: Pos2, r: Pos2| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
    let (d1, d2) = (side(a, b, c), side(a, b, d));
    let (d3, d4) = (side(c, d, a), side(c, d, b));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return true;
    }
    // Touching or collinear: a point of one segment on the other.
    let on = |p: Pos2, q: Pos2, r: Pos2| {
        side(p, q, r).abs() <= 1e-6
            && r.x >= p.x.min(q.x) - 1e-6
            && r.x <= p.x.max(q.x) + 1e-6
            && r.y >= p.y.min(q.y) - 1e-6
            && r.y <= p.y.max(q.y) + 1e-6
    };
    on(a, b, c) || on(a, b, d) || on(c, d, a) || on(c, d, b)
}

/// Twice the signed area of a polygon in screen points: positive when it
/// runs clockwise on the screen (y points down).
fn signed_area(path: &[Pos2]) -> f32 {
    (0..path.len())
        .map(|i| {
            let (a, b) = (path[i], path[(i + 1) % path.len()]);
            a.x * b.y - b.x * a.y
        })
        .sum()
}

// ---------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------

/// Draws the gesture in progress: the window or lasso, and what it would
/// select.
pub(super) fn draw_overlay(
    app: &CadApp,
    painter: &egui::Painter,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) {
    let Some(m) = &app.sketch.marquee else {
        return;
    };
    let crossing = m.crossing();
    let (fill, line) = if crossing {
        (
            Color32::from_rgba_unmultiplied(90, 200, 120, 34),
            Color32::from_rgb(110, 215, 140),
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(80, 140, 255, 34),
            Color32::from_rgb(110, 170, 255),
        )
    };
    let stroke = Stroke::new(1.2, line);
    match m.mode {
        SelectMode::Window => {
            let r = m.rect();
            if r.is_positive() {
                painter.rect_filled(r, 0.0, fill);
                let corners = vec![
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                    r.left_top(),
                ];
                if crossing {
                    painter.extend(egui::Shape::dashed_line(&corners, stroke, 6.0, 4.0));
                } else {
                    painter.add(egui::Shape::line(corners, stroke));
                }
            }
        }
        SelectMode::Freeform => {
            if m.path.len() >= 2 {
                painter.add(egui::Shape::line(m.path.clone(), stroke));
                // The lasso closes from the pointer back to where it began.
                let close = [m.path[m.path.len() - 1], m.path[0]];
                painter.extend(egui::Shape::dashed_line(&close, stroke, 5.0, 4.0));
            }
        }
        SelectMode::Paint => {
            if m.path.len() >= 2 {
                painter.add(egui::Shape::line(
                    m.path.clone(),
                    Stroke::new(3.0, Color32::from_rgba_unmultiplied(110, 170, 255, 150)),
                ));
            }
        }
    }
    // What the gesture would select now, as the selection looks.
    if m.pending.is_empty() {
        return;
    }
    let ink = colors::SKETCH_SELECTED;
    for (id, shown) in shown_entities(app, frame, rect, ppp) {
        if !m.pending.contains(&id) {
            continue;
        }
        match shown {
            Shown::Point(p) => {
                painter.rect_filled(Rect::from_center_size(p, vec2(8.0, 8.0)), 0.0, ink);
            }
            Shown::Curve(pts) => {
                painter.add(egui::Shape::line(pts, Stroke::new(2.5, ink)));
            }
        }
    }
}

// ---------------------------------------------------------------------
// The palette's FEATURE OPTIONS of the Select tool
// ---------------------------------------------------------------------

/// The three selection modes as rows of the sketch palette.
pub(crate) fn palette_options(ui: &mut egui::Ui, app: &mut CadApp) {
    use crate::ui::{MenuRow, mark, row_tip};
    for mode in SelectMode::ALL {
        let r = MenuRow {
            icon: None,
            text: mode.label(),
            note: None,
            shortcut: mode.key(),
            enabled: true,
            checked: app.sketch.select_mode == mode,
            submenu: false,
            full_width: true,
        }
        .show(ui, egui::Id::new(("palette_select_mode", mode.key())));
        let r = row_tip(r, mode.tip());
        mark(ui, ("palette", mode.label()), r.rect);
        if r.clicked() {
            app.sketch.select_mode = mode;
            app.sketch.marquee = None;
        }
    }
    // Selection Filters.
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new("Selection Filters")
            .small()
            .color(ui.visuals().weak_text_color()),
    );
    let f = &mut app.sketch.select_filter;
    for (value, text, tip) in [
        (
            &mut f.curves,
            "Sketch Curves",
            "Lines, arcs, circles, ellipses and splines",
        ),
        (
            &mut f.points,
            "Sketch Points",
            "Points and the ends and centres of curves",
        ),
        (
            &mut f.constraints,
            "Sketch Constraints",
            "The glyphs of the geometric constraints",
        ),
        (
            &mut f.dimensions,
            "Dimensions",
            "The labels of the dimensions",
        ),
    ] {
        let r = ui.checkbox(value, text).on_hover_text(tip);
        mark(ui, ("palette", text), r.rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f32, y: f32) -> Pos2 {
        egui::pos2(x, y)
    }

    fn square() -> Vec<Pos2> {
        vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0), p(0.0, 10.0)]
    }

    #[test]
    fn points_are_inside_or_outside_a_polygon() {
        let s = square();
        assert!(inside(&s, p(5.0, 5.0)));
        assert!(!inside(&s, p(15.0, 5.0)));
        assert!(!inside(&s, p(5.0, -1.0)));
        // A notch in a concave lasso.
        let c = vec![
            p(0.0, 0.0),
            p(10.0, 0.0),
            p(10.0, 10.0),
            p(6.0, 10.0),
            p(6.0, 4.0),
            p(4.0, 4.0),
            p(4.0, 10.0),
            p(0.0, 10.0),
        ];
        assert!(inside(&c, p(2.0, 8.0)));
        assert!(!inside(&c, p(5.0, 8.0)));
        assert!(inside(&c, p(5.0, 2.0)));
    }

    #[test]
    fn segments_meet_when_they_cross_or_touch() {
        assert!(segments_meet(
            p(0.0, 0.0),
            p(10.0, 10.0),
            p(0.0, 10.0),
            p(10.0, 0.0)
        ));
        assert!(!segments_meet(
            p(0.0, 0.0),
            p(4.0, 4.0),
            p(0.0, 10.0),
            p(10.0, 0.0)
        ));
        // End on end, end on the inside of the other, collinear overlap.
        assert!(segments_meet(
            p(0.0, 0.0),
            p(5.0, 5.0),
            p(5.0, 5.0),
            p(9.0, 1.0)
        ));
        assert!(segments_meet(
            p(0.0, 5.0),
            p(10.0, 5.0),
            p(5.0, 0.0),
            p(5.0, 5.0)
        ));
        assert!(segments_meet(
            p(0.0, 0.0),
            p(6.0, 0.0),
            p(4.0, 0.0),
            p(9.0, 0.0)
        ));
        assert!(!segments_meet(
            p(0.0, 0.0),
            p(3.0, 0.0),
            p(4.0, 0.0),
            p(9.0, 0.0)
        ));
    }

    #[test]
    fn a_curve_is_enclosed_crossed_or_missed() {
        let s = square();
        let inner = [p(2.0, 2.0), p(8.0, 8.0)];
        let across = [p(5.0, 5.0), p(20.0, 5.0)];
        let outside = [p(12.0, 2.0), p(20.0, 8.0)];
        let spans = [p(-5.0, 5.0), p(15.0, 5.0)];
        // Enclosing takes only the curve inside.
        assert!(curve_picked(&s, &inner, false));
        assert!(!curve_picked(&s, &across, false));
        assert!(!curve_picked(&s, &outside, false));
        assert!(!curve_picked(&s, &spans, false));
        // Crossing also takes the curves that touch the polygon, a curve
        // that passes through without a vertex inside included.
        assert!(curve_picked(&s, &inner, true));
        assert!(curve_picked(&s, &across, true));
        assert!(curve_picked(&s, &spans, true));
        assert!(!curve_picked(&s, &outside, true));
        // A line inside a notch of a lasso is not enclosed.
        let notch = vec![
            p(0.0, 0.0),
            p(10.0, 0.0),
            p(10.0, 10.0),
            p(6.0, 10.0),
            p(6.0, 4.0),
            p(4.0, 4.0),
            p(4.0, 10.0),
            p(0.0, 10.0),
        ];
        let bridge = [p(2.0, 8.0), p(8.0, 8.0)];
        assert!(!curve_picked(&notch, &bridge, false));
        assert!(curve_picked(&notch, &bridge, true));
    }

    #[test]
    fn a_lasso_run_clockwise_encloses_and_counter_clockwise_crosses() {
        let mut m = Marquee {
            mode: SelectMode::Freeform,
            path: vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0), p(0.0, 10.0)],
            additive: false,
            pending: Vec::new(),
        };
        // Across the top, down the right: clockwise on the screen.
        assert!(!m.crossing());
        m.path.reverse();
        assert!(m.crossing());
        // Windows go by the direction of the drag.
        m.mode = SelectMode::Window;
        m.path = vec![p(10.0, 5.0), p(0.0, 0.0)];
        assert!(m.crossing());
        m.path = vec![p(0.0, 0.0), p(10.0, 5.0)];
        assert!(!m.crossing());
        assert_eq!(m.rect(), Rect::from_min_max(p(0.0, 0.0), p(10.0, 5.0)));
    }
}

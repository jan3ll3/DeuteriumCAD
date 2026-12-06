//! Move/Copy of sketch objects (spec `sketch.md` 4.9
//! and `solid-modify-construct.md` 1.13): a floating dialog, the
//! manipulator of [`crate::sketch_mode::gizmo`] and a live preview.
//!
//! * **Dialog**: Move Object (Sketch Objects in a sketch), Selection (click
//!   curves and points to add or remove them, `Shift` only adds, a drag
//!   across empty canvas adds what the window takes), Move Type (Free Move,
//!   Translate, Rotate, Point to Point), the values of the type (X and Y
//!   Distance, Angle, or the Origin and Target Points), Set Pivot, Create
//!   Copy, OK and Cancel (`Enter` and `Esc`). `M`, the ribbon and the menus
//!   open it on the current selection; with nothing selected it waits for
//!   picks.
//! * **Manipulator**: at the pivot (the middle of the selection unless Set
//!   Pivot put it elsewhere), moved with the selection. The arrows move along
//!   the sketch X and Y axes with a value box at their tips, the ring turns
//!   the selection about the pivot (`Shift` snaps the angle to 15°) with an
//!   angle box, the square in the middle (or the selected geometry itself)
//!   moves freely; translations snap like the drawing tools (`Ctrl` turns
//!   snapping off). Free Move shows every part, Translate the arrows and the
//!   square, Rotate the ring. Typed values (in the boxes or the dialog) apply
//!   at once.
//! * **Preview**: the move as `sketch.move` makes it (the kernel's
//!   [`move_copy`] on the solved sketch: connected curves stretch, fixed
//!   geometry stays, the constraints hold) is put into the document behind
//!   one undo snapshot while the dialog is open, so the sketch, its
//!   dimensions, glyphs and profiles follow live. OK rolls the preview back
//!   and runs `sketch.move` (one undo step); Cancel rolls it back with
//!   `Document::rollback_to`, which leaves nothing to redo. Every other
//!   command steps the preview aside first ([`suspend_preview`], called by
//!   `CadApp::run`): it comes back when the command left the document
//!   alone, and the move starts over when the command changed it.
//!
//! [`start_move_with`] opens the dialog on given geometry (the placement of
//! pasted geometry); [`start_move_after`] also makes Cancel take the paste
//! back and OK one undo step with it.

use super::offset::ghosts_of;
use super::transform::centroid;
use super::{
    Cx, Draft, Entity, EntityId, MoveMode, Sketch, SketchTool, Vec2, command, field,
    hovered_target, id_list, run_spec, set_draft, stage_input, tol, uv,
};
use crate::app::CadApp;
use crate::sketch_mode::gizmo::{Gizmo, Handle, Look, Parts};
use crate::sketch_mode::{
    cursor_snap_options, hover_targets, select, snap_cursor, to_screen, uv_at,
};
use crate::sketch_snap::{self, Snap};
use crate::sketch_tools::{FieldId, inline_definition};
use cad_doc::FeatureId;
use cad_math::{DVec2, Frame, Tolerance, wrap_pi};
use cad_sketch::SolveStatus;
use cad_sketch::modify::{Motion, MoveOptions, MoveResult, TransformStatus, move_copy};
use egui::{Color32, Pos2, Rect, Stroke};
use serde_json::{Value, json};

mod dialog;

pub(super) use dialog::show_dialog;

// ---------------------------------------------------------------------
// State
// ---------------------------------------------------------------------

/// What a click in the viewport picks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Arm {
    /// The Selection: curves and points to move.
    #[default]
    Selection,
    /// Point to Point's Origin Point.
    Origin,
    /// Point to Point's Target Point.
    Target,
    /// Set Pivot: where the manipulator goes.
    Pivot,
}

/// What a drag in the viewport holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    /// A part of the manipulator.
    Handle(Handle),
    /// The selected geometry itself (Free Move and Translate move it, Rotate
    /// turns it).
    Geometry,
    /// The manipulator's square while Set Pivot is on: the pivot moves, the
    /// geometry stays.
    Pivot,
}

/// A drag of the manipulator or of the selection.
#[derive(Clone, Copy, Debug)]
pub struct MoveDrag {
    /// What is dragged.
    pub grab: Grab,
    /// The translation when the drag started (`Esc` goes back to it).
    pub delta0: Vec2,
    /// The angle in degrees when the drag started.
    pub angle0: f64,
    /// The pivot when the drag started, and whether it was placed.
    pub pivot0: (Option<Vec2>, bool),
    /// Where the button went down (sketch coordinates; for a drag of the
    /// geometry, snapped onto it).
    pub from: Vec2,
    /// Direction of the pointer from the manipulator at the press (radians).
    pub start: f64,
    /// Its direction at the last frame.
    pub last: f64,
    /// The turn of the pointer about the manipulator so far (radians, whole
    /// turns counted).
    pub turned: f64,
}

/// The values of the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Quantity {
    X,
    Y,
    Angle,
}

impl Quantity {
    fn index(self) -> usize {
        match self {
            Quantity::X => 0,
            Quantity::Y => 1,
            Quantity::Angle => 2,
        }
    }

    fn field(self) -> FieldId {
        match self {
            Quantity::X => FieldId::DeltaX,
            Quantity::Y => FieldId::DeltaY,
            Quantity::Angle => FieldId::Angle,
        }
    }

    /// The label shown to the user.
    fn label(self) -> &'static str {
        match self {
            Quantity::X => "X Distance",
            Quantity::Y => "Y Distance",
            Quantity::Angle => "Angle",
        }
    }

    fn handle(self) -> Handle {
        match self {
            Quantity::X => Handle::ArrowX,
            Quantity::Y => Handle::ArrowY,
            Quantity::Angle => Handle::Ring,
        }
    }
}

/// The values a Move Type shows, in the order of its boxes.
fn quantities(mode: MoveMode) -> &'static [Quantity] {
    match mode {
        MoveMode::FreeMove => &[Quantity::X, Quantity::Y, Quantity::Angle],
        MoveMode::Translate => &[Quantity::X, Quantity::Y],
        MoveMode::Rotate => &[Quantity::Angle],
        MoveMode::PointToPoint => &[],
    }
}

/// The values a drag of `grab` sets.
fn grabbed(grab: Grab, mode: MoveMode) -> &'static [Quantity] {
    match grab {
        Grab::Handle(Handle::ArrowX) => &[Quantity::X],
        Grab::Handle(Handle::ArrowY) => &[Quantity::Y],
        Grab::Handle(Handle::Ring) => &[Quantity::Angle],
        Grab::Geometry if mode == MoveMode::Rotate => &[Quantity::Angle],
        Grab::Handle(Handle::Center) | Grab::Geometry => &[Quantity::X, Quantity::Y],
        Grab::Pivot => &[],
    }
}

/// The sketch before the move: every preview starts from it.
#[derive(Clone, Debug)]
struct Base {
    /// The sketch feature.
    sketch: FeatureId,
    /// Its solved geometry, which `sketch.move` works on.
    solved: Sketch,
    /// Did it solve? (Then the moved sketch must solve too.)
    solvable: bool,
    /// Its definition, to notice changes made by others.
    def: Sketch,
    /// The undo depth.
    depth: usize,
}

/// What the preview in the document shows.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    entities: Vec<EntityId>,
    motion: Motion,
    copy: bool,
}

/// What the kernel made of the previewed move.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// Complete, partial or blocked.
    pub status: TransformStatus,
    /// What the constraints did (held back, replaced, ...).
    pub notes: Vec<String>,
    /// The new entities of a copy.
    pub copies: Vec<EntityId>,
    /// `(source, copy)` for every copied entity.
    pub mapping: Vec<(EntityId, EntityId)>,
}

impl Outcome {
    fn of(r: &MoveResult) -> Self {
        Self {
            status: r.status,
            notes: r.report.notes.clone(),
            copies: r.copies.clone(),
            mapping: r.mapping.clone(),
        }
    }
}

/// The open Move/Copy dialog.
#[derive(Clone, Debug, Default)]
pub struct MoveDialog {
    /// The sketch before the move (taken on the first frame).
    base: Option<Base>,
    /// What viewport clicks pick.
    pub arm: Arm,
    /// The manipulator's origin before the move (sketch coordinates): the
    /// point the angle turns about.
    pub pivot: Option<Vec2>,
    /// The pivot was placed (Set Pivot or the caller) and no longer follows
    /// the selection.
    pub pivot_set: bool,
    /// The pivot, translation and placed flag Set Pivot's Cancel goes back
    /// to.
    pivot_undo: Option<(Option<Vec2>, Vec2, bool)>,
    /// The translation (X and Y Distance, millimetres).
    pub delta: Vec2,
    /// The turn about the pivot (degrees, counter-clockwise).
    pub angle: f64,
    /// Point to Point's Origin Point.
    pub from: Option<Vec2>,
    /// Point to Point's Target Point.
    pub to: Option<Vec2>,
    /// The target under the cursor while the Target Point is picked.
    to_live: Option<Vec2>,
    /// A drag in progress.
    pub drag: Option<MoveDrag>,
    /// The part of the manipulator under the pointer.
    pub hover: Option<Handle>,
    /// The undo depth before the preview's snapshot, while a preview is in
    /// the document.
    pub preview_depth: Option<usize>,
    /// A command stepped the preview aside ([`suspend_preview`]).
    suspended: bool,
    /// What the preview shows.
    shown: Option<Shown>,
    /// What the kernel made of the previewed move.
    pub outcome: Option<Outcome>,
    /// Why the move cannot be shown.
    pub error: Option<String>,
    /// What moves (or is made) in the preview: the cursor does not snap to
    /// it while the selection is dragged.
    moving: Vec<EntityId>,
    /// The movable entities of the selection, last frame.
    pub entities: Vec<EntityId>,
    /// Cancel rolls the document back to this undo depth and OK makes
    /// everything since one undo step ([`start_move_after`]).
    pub undo_base: Option<usize>,
    /// The text of the dialog's value fields (X, Y, Angle).
    texts: [String; 3],
    /// Why a value field's text is not a value.
    text_errors: [Option<String>; 3],
}

impl MoveDialog {
    /// A dialog with nothing moved yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Is a move under way (being dragged, or previewed in the document)?
    pub fn busy(&self) -> bool {
        self.drag.is_some() || self.preview_depth.is_some()
    }

    fn get(&self, q: Quantity) -> f64 {
        match q {
            Quantity::X => self.delta.x,
            Quantity::Y => self.delta.y,
            Quantity::Angle => self.angle,
        }
    }

    fn set(&mut self, q: Quantity, v: f64) {
        match q {
            Quantity::X => self.delta.x = v,
            Quantity::Y => self.delta.y = v,
            Quantity::Angle => self.angle = v,
        }
    }

    /// The motion the values ask for; `None` when nothing moves.
    pub fn motion(&self, mode: MoveMode, tol: &Tolerance) -> Option<Motion> {
        match mode {
            MoveMode::PointToPoint => {
                let d = self.to.or(self.to_live)? - self.from?;
                (d.length() > tol.linear).then_some(Motion::Translate(d))
            }
            _ => {
                let turns = wrap_pi(self.angle.to_radians()).abs() > tol.angular;
                if !turns {
                    return (self.delta.length() > tol.linear)
                        .then_some(Motion::Translate(self.delta));
                }
                Some(Motion::free_move(
                    self.pivot?,
                    self.angle.to_radians(),
                    self.delta,
                    tol,
                ))
            }
        }
    }

    /// The arguments of the `sketch.move` that makes the move (`None` when
    /// nothing moves): `translate`, `rotate` or `free_move` by what the
    /// values hold, `point_to_point` for the picks.
    pub fn command_args(
        &self,
        mode: MoveMode,
        entities: &[EntityId],
        copy: bool,
        tol: &Tolerance,
    ) -> Option<Value> {
        if entities.is_empty() {
            return None;
        }
        let mut args = match mode {
            MoveMode::PointToPoint => {
                let (from, to) = (self.from?, self.to.or(self.to_live)?);
                if from.distance(to) <= tol.linear {
                    return None;
                }
                json!({"mode": "point_to_point", "from": uv(from), "to": uv(to)})
            }
            _ => {
                let turns = wrap_pi(self.angle.to_radians()).abs() > tol.angular;
                let shifts = self.delta.length() > tol.linear;
                match (turns, shifts) {
                    (false, false) => return None,
                    (false, true) => json!({"mode": "translate", "delta": uv(self.delta)}),
                    (true, false) => {
                        json!({"mode": "rotate", "center": uv(self.pivot?), "angle": self.angle})
                    }
                    (true, true) => json!({
                        "mode": "free_move",
                        "center": uv(self.pivot?),
                        "angle": self.angle,
                        "delta": uv(self.delta),
                    }),
                }
            }
        };
        args["entities"] = json!(id_list(entities));
        args["copy"] = json!(copy);
        Some(args)
    }

    /// Where the manipulator is: the pivot moved with the selection (there
    /// is none for Point to Point).
    pub fn origin(&self, mode: MoveMode) -> Option<Vec2> {
        match mode {
            MoveMode::PointToPoint => None,
            _ => Some(self.pivot? + self.delta),
        }
    }

    /// The parts of the manipulator a Move Type shows.
    fn parts(mode: MoveMode) -> Option<Parts> {
        match mode {
            MoveMode::FreeMove => Some(Parts::ALL),
            MoveMode::Translate => Some(Parts {
                arrows: true,
                ring: false,
                center: true,
            }),
            MoveMode::Rotate => Some(Parts {
                arrows: false,
                ring: true,
                center: false,
            }),
            MoveMode::PointToPoint => None,
        }
    }

    /// The status bar hint.
    pub fn hint(&self, mode: MoveMode) -> &'static str {
        if self.arm == Arm::Pivot {
            return "Click where the manipulator goes, or drag its square; Done (Enter) keeps it, \
                    Cancel (Esc) puts it back";
        }
        if self.entities.is_empty() {
            return "Click the curves and points to move (drag across empty space to add several)";
        }
        match (mode, self.arm) {
            (MoveMode::PointToPoint, Arm::Origin) => "Click the point to move from",
            (MoveMode::PointToPoint, Arm::Target) => "Click the point to move to",
            (MoveMode::PointToPoint, _) => {
                "OK or Enter moves the selection; click Origin Point or Target Point to pick again"
            }
            (MoveMode::FreeMove, _) => {
                "Drag an arrow, the ring or the square (or the selection), or type the values; OK \
                 or Enter applies"
            }
            (MoveMode::Translate, _) => {
                "Drag an arrow or the square (or the selection), or type X and Y; OK or Enter \
                 applies"
            }
            (MoveMode::Rotate, _) => {
                "Drag the ring or the selection to turn it (Shift snaps to 15\u{b0}), or type the \
                 angle; OK or Enter applies"
            }
        }
    }

    /// The source of a copy in the preview (what a click on it means), or
    /// the entity itself.
    fn source_of(&self, id: EntityId) -> EntityId {
        self.outcome
            .as_ref()
            .and_then(|o| o.mapping.iter().find(|(_, c)| *c == id))
            .map_or(id, |(s, _)| *s)
    }

    /// The selected entities that can move: those of the sketch before the
    /// move, projected geometry left out.
    fn movable(&self, app: &CadApp) -> Vec<EntityId> {
        let Some(b) = &self.base else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for e in &app.session.selection.sketch_entities {
            if b.solved.entities.contains_key(e) && !b.solved.is_reference(*e) && !out.contains(e) {
                out.push(*e);
            }
        }
        out
    }

    /// Takes the sketch as it is now as the start of the move; `reset` also
    /// forgets the values (the sketch changed under a preview).
    fn restart(&mut self, app: &mut CadApp, reset: bool) {
        self.base = capture(app);
        self.shown = None;
        self.outcome = None;
        self.error = None;
        self.suspended = false;
        self.moving.clear();
        if reset {
            self.delta = Vec2::ZERO;
            self.angle = 0.0;
            self.from = None;
            self.to = None;
            self.to_live = None;
            self.drag = None;
            if self.arm == Arm::Target {
                self.arm = Arm::Origin;
            }
            app.sketch.boxes.clear();
            app.sketch.say("The sketch changed: Move/Copy starts over");
        }
    }

    /// Set Pivot: puts the manipulator at `q` without moving the geometry
    /// (the pivot before the move is where the move takes `q` from, and the
    /// translation changes so the selection stays put).
    pub fn place_pivot(&mut self, q: Vec2) {
        let back = Vec2::from_angle(-self.angle.to_radians());
        let p = match self.pivot {
            Some(p) => p + (q - self.delta - p).rotate(back),
            None => q - self.delta,
        };
        self.delta = q - p;
        self.pivot = Some(p);
        self.pivot_set = true;
    }

    fn begin_pivot(&mut self) {
        if self.arm != Arm::Pivot {
            self.pivot_undo = Some((self.pivot, self.delta, self.pivot_set));
            self.arm = Arm::Pivot;
        }
    }

    fn pivot_done(&mut self) {
        self.pivot_undo = None;
        self.arm = Arm::Selection;
    }

    fn pivot_cancel(&mut self) {
        if let Some((p, d, set)) = self.pivot_undo.take() {
            self.pivot = p;
            self.delta = d;
            self.pivot_set = set;
        }
        self.arm = Arm::Selection;
    }
}

/// The sketch now, as the start of a move.
fn capture(app: &CadApp) -> Option<Base> {
    let id = app.session.active_sketch?;
    let doc = &app.session.document;
    let def = doc.sketch(id).ok()?.sketch.clone();
    let (solved, solvable) = match doc.solved_sketch(id) {
        Some(s) => (s.sketch.clone(), s.solve.status == SolveStatus::Ok),
        None => (def.clone(), true),
    };
    Some(Base {
        sketch: id,
        solved,
        solvable,
        def,
        depth: doc.undo_depth(),
    })
}

// ---------------------------------------------------------------------
// The preview in the document
// ---------------------------------------------------------------------

/// Why a move cannot be shown.
enum Refused {
    /// The constraints allow no movement.
    Blocked(Box<MoveResult>),
    /// The kernel refused it, or the result would not do.
    Other(String),
}

/// The sketch the move makes, as `sketch.move` makes it.
fn preview(base: &Base, shown: &Shown, tol: &Tolerance) -> Result<(Sketch, MoveResult), Refused> {
    let mut work = base.solved.clone();
    let opts = MoveOptions {
        motion: shown.motion,
        copy: shown.copy,
    };
    let r = move_copy(&mut work, &shown.entities, &opts, tol)
        .map_err(|e| Refused::Other(e.to_string()))?;
    if r.status == TransformStatus::Blocked {
        return Err(Refused::Blocked(Box::new(r)));
    }
    // As the command: absurd sizes are refused, and a sketch that solved
    // must still solve.
    let extent = |sk: &Sketch| {
        let bb = sk.bbox();
        if bb.is_empty() { 0.0 } else { bb.diagonal() }
    };
    let (before, after) = (extent(&base.solved), extent(&work));
    if !after.is_finite() || (after > 1.0e6 && after > 100.0 * before.max(1.0)) {
        return Err(Refused::Other(format!(
            "the result would be {after:.3e} mm across"
        )));
    }
    let solved = cad_sketch::solve(&mut work);
    if base.solvable && solved.status != SolveStatus::Ok {
        return Err(Refused::Other("the sketch cannot follow that move".into()));
    }
    Ok((work, r))
}

/// Puts `work` into the document as the preview (one undo snapshot for the
/// whole time the dialog is open).
fn put_preview(app: &mut CadApp, d: &mut MoveDialog, sketch: FeatureId, work: Sketch) {
    if d.preview_depth.is_none() {
        let depth = app.session.document.undo_depth();
        if app.session.document.edit_sketch(sketch, |_| {}).is_err() {
            return;
        }
        d.preview_depth = Some(depth);
    }
    if let Ok(sk) = app.session.document.sketch_mut_no_snapshot(sketch) {
        *sk = work;
    }
    app.session.regenerate();
}

/// Takes the preview out of the document, leaving nothing to redo.
fn drop_preview(app: &mut CadApp, d: &mut MoveDialog) {
    if let Some(depth) = d.preview_depth.take() {
        app.session.document.rollback_to(depth);
        app.session.regenerate();
    }
}

/// The entities that move with the selection or are made by the move, and
/// the selection with its points.
fn moving_of(
    base: &Sketch,
    after: Option<&Sketch>,
    entities: &[EntityId],
    tol: &Tolerance,
) -> Vec<EntityId> {
    let mut out: Vec<EntityId> = Vec::new();
    for id in entities {
        out.push(*id);
        if let Some(e) = base.entities.get(id) {
            out.extend(e.points());
        }
    }
    if let Some(after) = after {
        let moved = |id: EntityId| match (base.point(id), after.point(id)) {
            (Ok(a), Ok(b)) => !tol.pt2_eq(a, b),
            (Err(_), Ok(_)) => true,
            _ => false,
        };
        for (id, e) in &after.entities {
            let changed = match e {
                Entity::Point { .. } => moved(*id),
                _ => !base.entities.contains_key(id) || e.points().into_iter().any(moved),
            };
            if changed {
                out.push(*id);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Shows what the values ask for: recomputes the preview when the
/// selection, the motion or Create Copy changed.
fn update_preview(
    app: &mut CadApp,
    d: &mut MoveDialog,
    mode: MoveMode,
    copy: bool,
    tol: &Tolerance,
) {
    let motion = if d.entities.is_empty() {
        None
    } else {
        d.motion(mode, tol)
    };
    let key = motion.map(|motion| Shown {
        entities: d.entities.clone(),
        motion,
        copy,
    });
    if key == d.shown && (key.is_some() || d.preview_depth.is_none()) {
        return;
    }
    let Some(base) = d.base.take() else {
        return;
    };
    d.shown = key.clone();
    match key {
        None => {
            drop_preview(app, d);
            d.outcome = None;
            d.error = None;
            d.moving = moving_of(&base.solved, None, &d.entities, tol);
        }
        Some(shown) => match preview(&base, &shown, tol) {
            Ok((work, r)) => {
                d.moving = moving_of(&base.solved, Some(&work), &shown.entities, tol);
                put_preview(app, d, base.sketch, work);
                d.outcome = Some(Outcome::of(&r));
                d.error = None;
            }
            Err(refused) => {
                drop_preview(app, d);
                d.moving = moving_of(&base.solved, None, &d.entities, tol);
                match refused {
                    Refused::Blocked(r) => {
                        d.outcome = Some(Outcome::of(&r));
                        d.error = Some("The constraints allow no movement".into());
                    }
                    Refused::Other(e) => {
                        d.outcome = None;
                        d.error = Some(e);
                    }
                }
            }
        },
    }
    d.base = Some(base);
}

/// A Move/Copy preview steps aside for a command: it is rolled back (and a
/// preview a tool change left behind goes for good). On the next frame it
/// comes back if the command left the document alone; if the command
/// changed it, the move starts over. `CadApp::run` calls this before every
/// command, so commands never see (or save, or undo) an unfinished move.
pub fn suspend_preview(app: &mut CadApp) {
    if let Some(depth) = app.sketch.modify.rollback.take() {
        app.session.document.rollback_to(depth);
        app.session.regenerate();
    }
    let Some(d) = app.sketch.modify.mover.as_mut() else {
        return;
    };
    if let Some(depth) = d.preview_depth.take() {
        d.suspended = true;
        d.shown = None;
        app.session.document.rollback_to(depth);
        app.session.regenerate();
    }
}

/// The start of a sketch frame: the preview a tool change left behind
/// goes, and the open dialog checks that nothing changed the sketch under
/// it.
pub(super) fn before_frame(app: &mut CadApp) {
    if let Some(depth) = app.sketch.modify.rollback.take() {
        app.session.document.rollback_to(depth);
        app.session.regenerate();
    }
    if app.sketch.tool != SketchTool::Move {
        return;
    }
    let Some(mut d) = app.sketch.modify.mover.take() else {
        return;
    };
    validate(app, &mut d);
    app.sketch.modify.mover = Some(d);
}

fn validate(app: &mut CadApp, d: &mut MoveDialog) {
    let Some(id) = app.session.active_sketch else {
        return;
    };
    let depth = app.session.document.undo_depth();
    let first = d.base.is_none();
    let same_sketch = d.base.as_ref().is_some_and(|b| b.sketch == id);
    if let Some(p) = d.preview_depth {
        if depth == p + 1 && same_sketch {
            return;
        }
        // The history changed under the preview: it must not stay behind.
        if depth > p + 1 {
            app.session.document.rollback_to(p);
            app.session.regenerate();
        }
        d.preview_depth = None;
        d.restart(app, true);
        return;
    }
    let unchanged = same_sketch
        && d.base.as_ref().is_some_and(|b| {
            b.depth == depth
                && app
                    .session
                    .document
                    .sketch(id)
                    .is_ok_and(|f| f.sketch == b.def)
        });
    if unchanged {
        if std::mem::take(&mut d.suspended) {
            // Put the preview back.
            d.shown = None;
        }
        return;
    }
    // Changed by a command: the values only stay when nothing was shown yet
    // in this sketch.
    let had_preview = std::mem::take(&mut d.suspended);
    d.restart(app, !first && (had_preview || !same_sketch));
}

// ---------------------------------------------------------------------
// The tool
// ---------------------------------------------------------------------

/// Sketch length of one screen point at `at`.
fn upp_at(app: &CadApp, frame: &Frame, at: Vec2, ppp: f32) -> f64 {
    app.camera.pixel_size_at(frame.uv_to_world(at)) * ppp as f64
}

fn to_px(p: Pos2, rect: Rect, ppp: f32) -> DVec2 {
    DVec2::new(
        ((p.x - rect.min.x) * ppp) as f64,
        ((p.y - rect.min.y) * ppp) as f64,
    )
}

/// The manipulator for this frame (none without a selection or for Point
/// to Point).
fn gizmo_of(
    app: &CadApp,
    d: &MoveDialog,
    mode: MoveMode,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) -> Option<Gizmo> {
    if d.entities.is_empty() {
        return None;
    }
    let parts = MoveDialog::parts(mode)?;
    let origin = d.origin(mode)?;
    let upp = upp_at(app, frame, origin, ppp);
    let project = |p: Vec2| to_screen(app, frame, p, rect, ppp);
    Gizmo::new(origin, upp, parts, &project)
}

/// The part of the manipulator at `p` that can be grabbed now (only the
/// square while Set Pivot is on).
fn hit_at(gizmo: Option<&Gizmo>, arm: Arm, p: Option<Pos2>) -> Option<Handle> {
    let h = gizmo?.hit(p?)?;
    (arm != Arm::Pivot || h == Handle::Center).then_some(h)
}

/// The cursor snapped for a translation; `Ctrl` places it at the raw
/// cursor.
fn point_snap(app: &CadApp, cx: &Cx, raw: Vec2, exclude: &[EntityId], ctrl: bool) -> Snap {
    if ctrl {
        return Snap::free(raw);
    }
    snap_cursor(app, cx.frame, cx.sketch_id, cx.ppp, raw, exclude, None)
}

/// The cursor snapped for a point pick, as the drawing tools snap: `Shift`
/// takes the midpoint of the curve under the cursor, `Ctrl` the raw
/// cursor.
fn point_pick(
    app: &CadApp,
    cx: &Cx,
    raw: Vec2,
    exclude: &[EntityId],
    ctrl: bool,
    shift: bool,
) -> Snap {
    if ctrl {
        return Snap::free(raw);
    }
    if shift && let Some(solved) = app.session.document.solved_sketch(cx.sketch_id) {
        let opts = cursor_snap_options(app, cx.frame, cx.ppp, exclude, None);
        if let Some(m) = sketch_snap::midpoint_snap(&solved.sketch, raw, &opts) {
            return m;
        }
    }
    snap_cursor(app, cx.frame, cx.sketch_id, cx.ppp, raw, exclude, None)
}

/// The values the canvas boxes hold: what was typed in them wins.
fn read_boxes(app: &mut CadApp, d: &mut MoveDialog, mode: MoveMode) {
    for q in quantities(mode) {
        let Some(f) = app
            .sketch
            .boxes
            .fields
            .iter_mut()
            .find(|f| f.id == q.field())
        else {
            continue;
        };
        let Some(v) = f.lock else {
            continue;
        };
        if inline_definition(&f.text).is_some() {
            // A move makes no dimension, so it cannot define a parameter.
            f.lock = None;
            f.error = Some("this value cannot define a parameter".into());
            continue;
        }
        d.set(*q, v);
    }
}

/// Lets the boxes of `which` follow the values again (a drag or the dialog
/// changed them).
fn release_boxes(app: &mut CadApp, which: &[Quantity]) {
    for f in app.sketch.boxes.fields.iter_mut() {
        if which.iter().any(|q| q.field() == f.id) {
            f.lock = None;
            f.edited = false;
            f.error = None;
        }
    }
}

/// Typing goes to the box of `q` next.
fn focus_box(app: &mut CadApp, mode: MoveMode, q: Quantity) {
    if let Some(i) = quantities(mode).iter().position(|x| *x == q) {
        app.sketch.boxes.active = i;
        app.sketch.boxes.select_all = Some(q.field());
    }
}

/// The value boxes at the manipulator and the command OK would run.
fn draft_of(app: &CadApp, d: &MoveDialog, mode: MoveMode, cx: &Cx, copy: bool) -> Draft {
    let mut draft = Draft::default();
    if d.entities.is_empty() {
        return draft;
    }
    let tol = tol(app);
    draft.spec = d
        .command_args(mode, &d.entities, copy, &tol)
        .map(|args| command("sketch.move", args));
    draft.complete = true;
    let Some(origin) = d.origin(mode) else {
        return draft;
    };
    draft.end = origin;
    if d.arm == Arm::Pivot {
        return draft;
    }
    let upp = upp_at(app, cx.frame, origin, cx.ppp);
    let ring_at = (45.0 + d.angle).to_radians();
    for q in quantities(mode) {
        let (at, dir) = Gizmo::anchor(origin, upp, q.handle(), ring_at);
        draft.fields.push(field(q.field(), d.get(*q), at, dir));
    }
    draft
}

/// One frame of Move/Copy.
pub(super) fn move_tool(app: &mut CadApp, cx: &Cx) {
    let Some(mut d) = app.sketch.modify.mover.take() else {
        app.sketch.modify.mover = Some(MoveDialog::new());
        return;
    };
    if d.base.as_ref().is_none_or(|b| b.sketch != cx.sketch_id) && d.preview_depth.is_none() {
        d.restart(app, false);
    }
    if !frame(app, cx, &mut d) {
        app.sketch.modify.mover = Some(d);
    }
}

/// Runs the frame; returns whether the dialog closed (OK or Cancel).
fn frame(app: &mut CadApp, cx: &Cx, d: &mut MoveDialog) -> bool {
    let tol = tol(app);
    let mode = app.sketch.modify.opts.move_mode;
    let copy = app.sketch.modify.opts.copy;
    // The selection, and the pivot that follows it until it is placed.
    let entities = d.movable(app);
    if entities != d.entities {
        let was_empty = d.entities.is_empty();
        d.entities = entities;
        if !d.pivot_set && (d.pivot.is_none() || d.motion(mode, &tol).is_none()) {
            d.pivot = d
                .base
                .as_ref()
                .and_then(|b| centroid(&b.solved, &d.entities));
        }
        if mode == MoveMode::PointToPoint
            && was_empty
            && !d.entities.is_empty()
            && d.arm == Arm::Selection
            && d.from.is_none()
        {
            d.arm = Arm::Origin;
        }
    }
    app.sketch.modify.stage = match (d.entities.is_empty(), mode) {
        (true, _) => 0,
        (false, MoveMode::PointToPoint) => 1 + usize::from(d.from.is_some()),
        _ => 1,
    };
    let (ctrl, shift) = cx.ctx.input(|i| (i.modifiers.command, i.modifiers.shift));
    let pointer = cx.response.hover_pos();
    let gizmo = gizmo_of(app, d, mode, cx.frame, cx.rect, cx.ppp);
    app.sketch.cursor = None;

    // Drags: a part of the manipulator, the selection, or a window.
    if let Some(drag) = d.drag {
        if cx.response.dragged_by(egui::PointerButton::Primary) {
            drag_step(app, cx, d, drag, mode, ctrl, shift);
        } else {
            d.drag = None;
        }
    } else if cx.response.drag_started_by(egui::PointerButton::Primary) {
        drag_start(app, cx, d, gizmo.as_ref(), mode, ctrl);
        if let Some(drag) = d.drag {
            drag_step(app, cx, d, drag, mode, ctrl, shift);
        }
    }
    if app.sketch.marquee.is_some() && d.drag.is_none() {
        let dragging = cx.response.dragged_by(egui::PointerButton::Primary);
        select::step_marquee(app, cx.ctx, dragging, cx.frame, cx.rect, cx.ppp);
    }
    d.hover = if d.drag.is_none() && app.sketch.marquee.is_none() {
        hit_at(gizmo.as_ref(), d.arm, pointer)
    } else {
        None
    };
    if d.hover.is_some() || d.drag.is_some() {
        // The manipulator is in front of the sketch.
        app.sketch.hover_entity = None;
        app.sketch.hover_point = None;
    }

    // Point picks snap like the drawing tools; the target is previewed
    // under the cursor.
    let picking = matches!(d.arm, Arm::Origin | Arm::Target | Arm::Pivot)
        && d.drag.is_none()
        && d.hover.is_none()
        && !d.entities.is_empty();
    let snap = if picking {
        app.sketch.hover_uv.map(|raw| {
            let exclude = if d.arm == Arm::Target {
                d.moving.clone()
            } else {
                Vec::new()
            };
            point_pick(app, cx, raw, &exclude, ctrl, shift)
        })
    } else {
        None
    };
    if d.arm == Arm::Target
        && let Some(s) = &snap
    {
        d.to_live = Some(s.pos);
    }
    if snap.is_some() {
        app.sketch.cursor = snap.clone();
    }

    // Clicks.
    let input = stage_input(app, cx);
    if input.clicked && d.drag.is_none() {
        match hit_at(gizmo.as_ref(), d.arm, pointer) {
            Some(h) => {
                if let Some(q) = quantities(mode).iter().find(|q| q.handle() == h) {
                    focus_box(app, mode, *q);
                }
            }
            None => click(app, d, snap, ctrl, shift, &tol),
        }
    }

    read_boxes(app, d, mode);
    update_preview(app, d, mode, copy, &tol);
    let draft = draft_of(app, d, mode, cx, copy);
    set_draft(app, draft);
    // A copy is drawn in the preview colour over the sketch.
    if copy
        && d.preview_depth.is_some()
        && let Some(o) = &d.outcome
        && let Some(sk) = app.sketch_ref()
    {
        let ghosts = ghosts_of(sk, &o.copies);
        app.sketch.modify.ghosts.extend(ghosts);
    }

    if input.accept {
        if d.arm == Arm::Pivot {
            d.pivot_done();
        } else if let Some(p) = app.sketch.boxes.first_problem() {
            app.sketch.say(format!("Fix the value first - {p}"));
        } else {
            return commit(app, d);
        }
    }
    false
}

/// A click that missed the manipulator: picks what the armed field asks
/// for.
fn click(
    app: &mut CadApp,
    d: &mut MoveDialog,
    snap: Option<Snap>,
    ctrl: bool,
    shift: bool,
    tol: &Tolerance,
) {
    match d.arm {
        Arm::Selection => {
            let Some(t) = hovered_target(app) else {
                return;
            };
            let t = d.source_of(t);
            if d.base.as_ref().is_some_and(|b| b.solved.is_reference(t)) {
                app.sketch.say("Projected geometry stays where it is");
                return;
            }
            let sel = &mut app.session.selection;
            match sel.sketch_entities.iter().position(|e| *e == t) {
                // Shift only adds; a plain click or Ctrl takes it out again.
                Some(_) if shift && !ctrl => {}
                Some(i) => {
                    sel.sketch_entities.remove(i);
                }
                None => sel.sketch_entities.push(t),
            }
            sel.sketch_constraints.clear();
            app.session.revision += 1;
        }
        Arm::Origin => {
            if let Some(s) = snap {
                d.from = Some(s.pos);
                d.to = None;
                d.to_live = None;
                d.arm = Arm::Target;
            }
        }
        Arm::Target => {
            if let Some(s) = snap {
                if d.from.is_some_and(|f| f.distance(s.pos) <= tol.linear) {
                    app.sketch.say("Pick a different point to move to");
                } else {
                    d.to = Some(s.pos);
                    d.arm = Arm::Selection;
                }
            }
        }
        Arm::Pivot => {
            if let Some(s) = snap {
                d.place_pivot(s.pos);
            }
        }
    }
}

/// A drag begins: a part of the manipulator, the selection (geometry that
/// is not selected joins it), or a window selection on empty canvas.
fn drag_start(
    app: &mut CadApp,
    cx: &Cx,
    d: &mut MoveDialog,
    gizmo: Option<&Gizmo>,
    mode: MoveMode,
    ctrl: bool,
) {
    // Where the button went down: a fast drag is away from it already.
    let press = cx.ctx.input(|i| i.pointer.press_origin());
    let Some(at) = press
        .and_then(|p| uv_at(app, cx.frame, to_px(p, cx.rect, cx.ppp)))
        .or(app.sketch.hover_uv)
    else {
        return;
    };
    let grab = match (d.arm, hit_at(gizmo, d.arm, press)) {
        (Arm::Pivot, Some(Handle::Center)) => Grab::Pivot,
        (Arm::Pivot, _) => return,
        (_, Some(h)) => Grab::Handle(h),
        (Arm::Selection, None) => {
            let (point, curve) = hover_targets(app, cx.frame, at, cx.ppp);
            let target = point.or(curve).map(|t| d.source_of(t));
            let reference = |t: EntityId| d.base.as_ref().is_some_and(|b| b.solved.is_reference(t));
            match target {
                Some(t) if mode != MoveMode::PointToPoint && !reference(t) => {
                    if !d.moving.contains(&t) && !d.entities.contains(&t) {
                        app.session.selection.sketch_entities.push(t);
                        app.session.revision += 1;
                    }
                    Grab::Geometry
                }
                _ => {
                    if let Some(p) = press {
                        select::begin_marquee(app, p, true);
                    }
                    return;
                }
            }
        }
        _ => return,
    };
    let origin = d.origin(mode).or(d.pivot).unwrap_or(at);
    // Geometry is grabbed where the press snaps to it (a corner dragged onto
    // a point lands on it); the manipulator where the button went down.
    let from = match grab {
        Grab::Geometry if mode != MoveMode::Rotate => point_snap(app, cx, at, &[], ctrl).pos,
        _ => at,
    };
    let start = (at - origin).to_angle();
    d.drag = Some(MoveDrag {
        grab,
        delta0: d.delta,
        angle0: d.angle,
        pivot0: (d.pivot, d.pivot_set),
        from,
        start,
        last: start,
        turned: 0.0,
    });
    // The values the drag sets follow it, not what was typed.
    let which = grabbed(grab, mode);
    release_boxes(app, which);
    if let Some(q) = which.first() {
        focus_box(app, mode, *q);
    }
}

/// A drag goes on.
fn drag_step(
    app: &mut CadApp,
    cx: &Cx,
    d: &mut MoveDialog,
    mut drag: MoveDrag,
    mode: MoveMode,
    ctrl: bool,
    shift: bool,
) {
    let Some(raw) = app.sketch.hover_uv else {
        return;
    };
    let turning = matches!(grabbed(drag.grab, mode), [Quantity::Angle]);
    match drag.grab {
        Grab::Pivot => {
            let to = point_snap(app, cx, raw, &[], ctrl);
            d.place_pivot(to.pos);
            app.sketch.cursor = Some(to);
        }
        _ if turning => {
            let Some(o) = d.origin(mode) else {
                return;
            };
            let arm = raw - o;
            if arm.length() <= 1e-9 {
                return;
            }
            let a = arm.to_angle();
            drag.turned += wrap_pi(a - drag.last);
            drag.last = a;
            let mut degrees = drag.angle0 + drag.turned.to_degrees();
            if shift {
                degrees = (degrees / 15.0).round() * 15.0;
            }
            d.angle = degrees;
        }
        Grab::Handle(h @ (Handle::ArrowX | Handle::ArrowY)) => {
            // Along the axis by what the pointer did; with Snap to grid on,
            // in whole grid steps (`Ctrl` turns that off).
            let axis = h.axis().unwrap_or(Vec2::X);
            let mut along = (raw - drag.from).dot(axis);
            let step = app.grid_step();
            if app.sketch.options.snap_to_grid && !ctrl && step > 0.0 {
                along = (along / step).round() * step;
            }
            d.delta = drag.delta0 + axis * along;
        }
        Grab::Handle(Handle::Center) => {
            // The square lands where the cursor snaps.
            let to = point_snap(app, cx, raw, &d.moving, ctrl);
            if let Some(p) = d.pivot {
                d.delta = to.pos - p;
            }
            app.sketch.cursor = Some(to);
        }
        _ => {
            let to = point_snap(app, cx, raw, &d.moving, ctrl);
            d.delta = drag.delta0 + (to.pos - drag.from);
            app.sketch.cursor = Some(to);
        }
    }
    d.drag = Some(drag);
}

/// OK: the preview goes and `sketch.move` makes the move (one undo step).
/// Returns whether the dialog closed.
fn commit(app: &mut CadApp, d: &mut MoveDialog) -> bool {
    let mode = app.sketch.modify.opts.move_mode;
    let copy = app.sketch.modify.opts.copy;
    let tol = tol(app);
    if d.arm == Arm::Pivot {
        d.pivot_done();
    }
    if d.outcome
        .as_ref()
        .is_some_and(|o| o.status == TransformStatus::Blocked)
    {
        app.sketch
            .say("The constraints allow no movement: nothing to apply");
        return false;
    }
    let Some(args) = d.command_args(mode, &d.entities, copy, &tol) else {
        // Nothing moves: OK only closes the dialog.
        drop_preview(app, d);
        if let Some(depth) = d.undo_base {
            app.session.document.collapse_undo(depth);
        }
        app.sketch.set_tool(SketchTool::Select);
        return true;
    };
    drop_preview(app, d);
    d.shown = None;
    if run_spec(app, &command("sketch.move", args), &[]).is_none() {
        // The command said why; the preview comes back.
        return false;
    }
    if let Some(depth) = d.undo_base {
        app.session.document.collapse_undo(depth);
    }
    app.sketch.set_tool(SketchTool::Select);
    true
}

/// Cancel: the preview goes (and what [`start_move_after`] named).
fn cancel(app: &mut CadApp, d: &mut MoveDialog) {
    drop_preview(app, d);
    if let Some(depth) = d.undo_base {
        app.session.document.rollback_to(depth);
        app.session.regenerate();
    }
    app.sketch.set_tool(SketchTool::Select);
}

/// `Esc`: ends a drag where it started, or Set Pivot as Cancel does, or
/// cancels the move. Returns whether Move/Copy took the key.
pub(super) fn escape(app: &mut CadApp) -> bool {
    if app.sketch.tool != SketchTool::Move {
        return false;
    }
    let Some(mut d) = app.sketch.modify.mover.take() else {
        return false;
    };
    if let Some(drag) = d.drag.take() {
        d.delta = drag.delta0;
        d.angle = drag.angle0;
        (d.pivot, d.pivot_set) = drag.pivot0;
        app.sketch.modify.mover = Some(d);
        return true;
    }
    if app.sketch.marquee.take().is_some() {
        // A window selection in progress ends; the move goes on.
        app.sketch.modify.mover = Some(d);
        return true;
    }
    if d.arm == Arm::Pivot {
        d.pivot_cancel();
        app.sketch.modify.mover = Some(d);
        return true;
    }
    cancel(app, &mut d);
    true
}

/// Opens Move/Copy on `entities` (they become the selection), with the
/// manipulator at `pivot` (the middle of the entities when `None`). The
/// pasted geometry of Cut/Copy/Paste is placed this way.
pub fn start_move_with(app: &mut CadApp, entities: &[EntityId], pivot: Option<Vec2>) {
    let sel = &mut app.session.selection;
    sel.sketch_entities = entities.to_vec();
    sel.sketch_constraints.clear();
    app.session.revision += 1;
    app.sketch.set_tool(SketchTool::Move);
    if let Some(d) = app.sketch.modify.mover.as_mut()
        && pivot.is_some()
    {
        d.pivot = pivot;
        d.pivot_set = true;
    }
}

/// [`start_move_with`] for geometry that was just made (a paste): Cancel
/// (and `Esc`) also undo everything after `undo_depth`, the paste with it,
/// and OK makes the paste and the move one undo step. The entities move
/// themselves, whatever Create Copy was set to.
#[cfg_attr(not(test), allow(dead_code))]
pub fn start_move_after(
    app: &mut CadApp,
    entities: &[EntityId],
    pivot: Option<Vec2>,
    undo_depth: usize,
) {
    app.sketch.modify.opts.copy = false;
    start_move_with(app, entities, pivot);
    if let Some(d) = app.sketch.modify.mover.as_mut() {
        d.undo_base = Some(undo_depth);
    }
}

// ---------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------

/// Draws the manipulator, or the picks of Point to Point.
pub(super) fn draw(app: &CadApp, painter: &egui::Painter, frame: &Frame, rect: Rect, ppp: f32) {
    if app.sketch.tool != SketchTool::Move {
        return;
    }
    let Some(d) = &app.sketch.modify.mover else {
        return;
    };
    let mode = app.sketch.modify.opts.move_mode;
    let project = |p: Vec2| to_screen(app, frame, p, rect, ppp);
    if mode == MoveMode::PointToPoint {
        let ink = Color32::from_rgb(255, 200, 70);
        let from = d.from.and_then(project);
        let to = d.to.or(d.to_live).and_then(project);
        if let (Some(a), Some(b)) = (from, to) {
            painter.extend(egui::Shape::dashed_line(
                &[a, b],
                Stroke::new(1.2, ink),
                6.0,
                4.0,
            ));
        }
        for p in [from, to].into_iter().flatten() {
            painter.circle_stroke(p, 5.5, Stroke::new(2.0, ink));
            painter.circle_filled(p, 2.0, ink);
        }
        return;
    }
    let Some(g) = gizmo_of(app, d, mode, frame, rect, ppp) else {
        return;
    };
    let hot = match d.drag.map(|dr| dr.grab) {
        Some(Grab::Handle(h)) => Some(h),
        Some(Grab::Pivot) => Some(Handle::Center),
        Some(Grab::Geometry) => None,
        None => d.hover,
    };
    let sweep = d.drag.and_then(|dr| {
        matches!(grabbed(dr.grab, mode), [Quantity::Angle])
            .then(|| (dr.start, dr.start + (d.angle - dr.angle0).to_radians()))
    });
    let look = Look {
        hot,
        faded: d.arm == Arm::Pivot,
        sweep,
    };
    g.paint(painter, &look, &project);
}

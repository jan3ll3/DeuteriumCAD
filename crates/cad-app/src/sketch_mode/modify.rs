//! The modify tools of the sketcher (fillet, chamfer, trim, extend, break,
//! offset, mirror, the patterns, scale, move/copy and blend curve) and the tangent
//! circles: picking curves, live previews and the commands they run.
//!
//! Every tool is a small state machine over [`ModifyState`] and
//! `SketchState::curves` / `points`. The previews are computed with the same
//! `cad_sketch` code the commands run, on a clone of the solved sketch, so
//! what is drawn is what the command makes. A tool that asks for a value
//! (radius, distance, factor, ...) fills a [`Draft`] like the drawing tools
//! do, so the on-canvas value boxes, the lock handling and `Spec` commits
//! are shared with them. Fillet, chamfer and the patterns also lay out
//! draggable manipulators for their values (`handles`).

mod blend;
mod chamfer;
mod corner;
mod cut;
mod handles;
mod move_copy;
mod offset;
mod options;
pub(super) mod pattern;
mod transform;

// Paste (`sketch_mode/clipboard.rs`) places the pasted geometry with
// `start_move_with`; `start_move_after` would make the paste and its
// placement one undo step (only the tests use it so far).
#[cfg(test)]
pub use handles::{Knob, Motion as HandleMotion, ValueHandle};
#[cfg_attr(not(test), allow(unused_imports))]
pub use move_copy::start_move_after;
#[cfg(test)]
pub use move_copy::{Arm as MoveArm, Grab, MoveDialog};
pub use move_copy::{start_move_with, suspend_preview};
pub use options::{palette_options, tool_strip};
#[cfg(test)]
pub use pattern::{Arm, DistType, PatternDialog};

use crate::app::CadApp;
use crate::sketch_commit::{self, CommitOpts, CommitResult};
use crate::sketch_tools::{Draft, FieldId, FieldSpec, Lock, Shape, SketchTool, Spec};
use cad_doc::FeatureId;
use cad_geom::TessTol;
use cad_math::{Frame, Tolerance, Vec2};
use cad_sketch::{Entity, EntityId, Sketch};
use egui::{Color32, Context, Rect, Response};
use serde_json::{Value, json};

// ---------------------------------------------------------------------
// State
// ---------------------------------------------------------------------

/// Chamfer types, as `sketch.chamfer` calls them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChamferKind {
    /// Both distances equal.
    #[default]
    EqualDistance,
    /// Two independent distances.
    TwoDistances,
    /// One distance along the first line and an angle from it.
    DistanceAngle,
}

impl ChamferKind {
    /// All types, in the order of the selector.
    pub const ALL: [ChamferKind; 3] = [
        ChamferKind::EqualDistance,
        ChamferKind::TwoDistances,
        ChamferKind::DistanceAngle,
    ];

    /// The `type` argument of the command.
    pub fn arg(self) -> &'static str {
        match self {
            ChamferKind::EqualDistance => "equal_distance",
            ChamferKind::TwoDistances => "two_distances",
            ChamferKind::DistanceAngle => "distance_angle",
        }
    }

    /// Button label.
    pub fn label(self) -> &'static str {
        match self {
            ChamferKind::EqualDistance => "Equal distance",
            ChamferKind::TwoDistances => "Two distances",
            ChamferKind::DistanceAngle => "Distance and angle",
        }
    }
}

/// The Move Type of the Move/Copy dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MoveMode {
    /// Every handle of the manipulator: the arrows, the ring and the square
    /// (X and Y Distance and the Angle).
    #[default]
    FreeMove,
    /// The arrows and the square: X and Y Distance.
    Translate,
    /// The ring: the Angle about the pivot.
    Rotate,
    /// From an Origin Point to a Target Point.
    PointToPoint,
}

impl MoveMode {
    /// All types, in the specified order.
    pub const ALL: [MoveMode; 4] = [
        MoveMode::FreeMove,
        MoveMode::Translate,
        MoveMode::Rotate,
        MoveMode::PointToPoint,
    ];

    /// The name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            MoveMode::FreeMove => "Free Move",
            MoveMode::Translate => "Translate",
            MoveMode::Rotate => "Rotate",
            MoveMode::PointToPoint => "Point to Point",
        }
    }
}

/// Settings that outlive a tool run: the next fillet starts from the last
/// radius, and so on.
#[derive(Clone, Debug, PartialEq)]
pub struct ModifyOptions {
    /// Radius of the last fillet.
    pub fillet_radius: Option<f64>,
    /// Chamfer type.
    pub chamfer: ChamferKind,
    /// First (or only) chamfer distance.
    pub chamfer_distance: Option<f64>,
    /// Second chamfer distance.
    pub chamfer_distance2: Option<f64>,
    /// Chamfer angle in degrees.
    pub chamfer_angle: f64,
    /// Offset the curves connected to the picked one too.
    pub offset_chain: bool,
    /// Distance of the last offset.
    pub offset_distance: Option<f64>,
    /// Move/Copy mode.
    pub move_mode: MoveMode,
    /// Move/Copy makes copies and leaves the originals.
    pub copy: bool,
    /// Continuity of Blend Curve: Tangent (G1) or Curvature (G2).
    pub blend: cad_sketch::modify::Continuity,
}

impl Default for ModifyOptions {
    fn default() -> Self {
        Self {
            fillet_radius: None,
            chamfer: ChamferKind::default(),
            chamfer_distance: None,
            chamfer_distance2: None,
            chamfer_angle: 45.0,
            offset_chain: true,
            offset_distance: None,
            move_mode: MoveMode::default(),
            copy: false,
            blend: Default::default(),
        }
    }
}

/// Why a stretch of curve is drawn on top of the sketch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GhostKind {
    /// The part a trim would remove (red).
    Remove,
    /// The stretch an extend would add (dashed red).
    Add,
    /// Geometry the tool would create or move (the preview colour).
    Preview,
    /// A point the tool would act at.
    Marker,
}

/// A polyline drawn on top of the sketch for one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Ghost {
    /// Points in sketch coordinates (one point for a marker).
    pub pts: Vec<Vec2>,
    /// What it shows.
    pub kind: GhostKind,
}

/// A press-drag that trims or extends every curve it crosses.
#[derive(Clone, Debug)]
pub struct CutDrag {
    /// Undo depth before the drag, so it is one undo step.
    pub depth: usize,
    /// Where the pointer was at the last frame.
    pub last: Vec2,
    /// Curves that took part already (each at most once per drag).
    pub done: Vec<EntityId>,
    /// Curves the drag changed.
    pub changed: usize,
}

/// State of the modify tools.
#[derive(Clone, Debug, Default)]
pub struct ModifyState {
    /// Settings that survive tool changes.
    pub opts: ModifyOptions,
    /// Index of the step the tool is at (into the tool's hints).
    pub stage: usize,
    /// Where the curves in `SketchState::curves` were picked.
    pub picks: Vec<Vec2>,
    /// The corner point a fillet or chamfer was started from.
    pub corner: Option<EntityId>,
    /// The first break point of a circle.
    pub break_first: Option<(EntityId, Vec2)>,
    /// A trim or extend drag in progress.
    pub cut_drag: Option<CutDrag>,
    /// The session selection was taken over as the tool's picks.
    pub adopted: bool,
    /// Overlays of this frame.
    pub ghosts: Vec<Ghost>,
    /// The open pattern dialog.
    pub pattern: Option<pattern::PatternDialog>,
    /// The open Move/Copy dialog.
    pub mover: Option<move_copy::MoveDialog>,
    /// The undo depth a Move/Copy preview that was left behind (the tool
    /// changed) is rolled back to before anything else happens; the tool
    /// switch itself cannot reach the document.
    pub rollback: Option<usize>,
    /// The manipulators of the tool's value (fillet radius, chamfer
    /// distances, pattern extents), laid out from this frame's preview.
    pub handles: Vec<handles::ValueHandle>,
    /// A manipulator being dragged.
    pub handle_drag: Option<handles::HandleDrag>,
    /// The manipulator under the pointer.
    pub handle_hover: Option<handles::Knob>,
}

impl ModifyState {
    /// Forgets the unfinished work of the current tool (not the settings, and
    /// not the fact that the selection was taken over). A Move/Copy preview
    /// still in the document is rolled back on the next frame.
    pub fn cancel(&mut self) {
        self.stage = 0;
        self.picks.clear();
        self.corner = None;
        self.break_first = None;
        self.cut_drag = None;
        self.ghosts.clear();
        self.pattern = None;
        self.handles.clear();
        self.handle_drag = None;
        self.handle_hover = None;
        if let Some(depth) = self.mover.take().and_then(|d| d.preview_depth) {
            self.rollback = Some(self.rollback.map_or(depth, |d| d.min(depth)));
        }
    }

    /// Is something half done?
    pub fn in_progress(&self) -> bool {
        self.corner.is_some()
            || self.break_first.is_some()
            || self.cut_drag.is_some()
            || self.pattern.is_some()
            || self.handle_drag.is_some()
            || self.mover.as_ref().is_some_and(move_copy::MoveDialog::busy)
    }

    /// Starts a tool: patterns open their dialog, and the selection made
    /// before the tool started is taken over by the tools that work on it.
    pub fn begin(&mut self, tool: SketchTool) {
        self.cancel();
        self.adopted = false;
        match tool {
            SketchTool::RectangularPattern => {
                self.pattern = Some(pattern::PatternDialog::new(
                    pattern::PatternKind::Rectangular,
                ));
            }
            SketchTool::CircularPattern => {
                self.pattern = Some(pattern::PatternDialog::new(pattern::PatternKind::Circular));
            }
            SketchTool::Move => self.mover = Some(move_copy::MoveDialog::new()),
            _ => {}
        }
    }

    /// Does the open pattern dialog need a viewport click (its armed field)?
    pub fn dialog_open(&self) -> bool {
        self.pattern.is_some()
    }

    /// Drops references to entities that no longer exist.
    pub fn sanitize(&mut self, sk: &Sketch) {
        let exists = |e: &EntityId| sk.entities.contains_key(e);
        if self.corner.as_ref().is_some_and(|c| !exists(c)) {
            self.corner = None;
        }
        if self.break_first.as_ref().is_some_and(|(c, _)| !exists(c)) {
            self.break_first = None;
        }
        if let Some(p) = &mut self.pattern {
            p.sanitize(sk);
        }
    }

    /// The hint for the step the tool is at, when it depends on the settings
    /// (`None`: use the tool's static hints).
    pub fn hint(&self, tool: SketchTool) -> Option<&'static str> {
        match tool {
            SketchTool::Move => self.mover.as_ref().map(|d| d.hint(self.opts.move_mode)),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------

/// What a tool needs from the frame it runs in.
pub(super) struct Cx<'a> {
    /// The egui context.
    pub ctx: &'a Context,
    /// The viewport response.
    pub response: &'a Response,
    /// The active sketch.
    pub sketch_id: FeatureId,
    /// Its plane.
    pub frame: &'a Frame,
    /// The viewport rectangle.
    pub rect: Rect,
    /// Pixels per point.
    pub ppp: f32,
    /// Shift is held.
    pub shift: bool,
}

impl Cx<'_> {
    /// Did a click land on the viewport (not on a value box)?
    pub fn clicked(&self, app: &CadApp) -> bool {
        self.response.clicked() && !app.sketch.boxes.covers(self.ctx.pointer_hover_pos())
    }
}

/// What the user did this frame in a tool that shows value boxes.
pub(super) struct StageInput {
    /// A click on the viewport.
    pub clicked: bool,
    /// Enter in a box, or Enter with no box focused: apply the values.
    pub accept: bool,
}

pub(super) fn stage_input(app: &mut CadApp, cx: &Cx) -> StageInput {
    let commit_req = std::mem::take(&mut app.sketch.boxes.commit);
    let typing = cx.ctx.egui_wants_keyboard_input();
    let enter = cx.ctx.input(|i| i.key_pressed(egui::Key::Enter)) && !typing;
    StageInput {
        clicked: cx.clicked(app),
        accept: commit_req || enter,
    }
}

/// Shows `draft` (its boxes follow it) as the tool's pending shape.
pub(super) fn set_draft(app: &mut CadApp, draft: Draft) {
    app.sketch.boxes.settings = app.session.document.settings();
    app.sketch.boxes.sync(&draft.fields);
    app.sketch.draft = draft;
}

/// No pending shape, no boxes.
pub(super) fn clear_draft(app: &mut CadApp) {
    set_draft(app, Draft::default());
}

pub(super) fn tol(app: &CadApp) -> Tolerance {
    app.session.document.tol()
}

/// Tessellation tolerance of previews.
pub(super) fn preview_tol() -> TessTol {
    TessTol {
        chord: 0.01,
        angle: 4f64.to_radians(),
        max_len: 0.0,
    }
}

/// Polyline of a curve of `sk`.
pub(super) fn poly(sk: &Sketch, id: EntityId) -> Vec<Vec2> {
    sk.polyline(id, &preview_tol())
}

/// Draft shapes (solid polylines) for curves of `sk`.
pub(super) fn shapes_of(sk: &Sketch, ids: &[EntityId]) -> Vec<Shape> {
    ids.iter()
        .map(|id| poly(sk, *id))
        .filter(|p| p.len() >= 2)
        .map(Shape::Line)
        .collect()
}

/// Length of a line or arc (a circle's circumference), the length of the
/// polyline otherwise.
pub(super) fn curve_length(sk: &Sketch, id: EntityId) -> f64 {
    let p = poly(sk, id);
    p.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// A round number near `x` (1, 2 or 5 times a power of ten) that is not
/// larger than `x`.
pub(super) fn nice_below(x: f64) -> f64 {
    if !x.is_finite() || x <= 0.0 {
        return 1.0;
    }
    let p = 10f64.powf(x.log10().floor());
    [5.0, 2.0, 1.0]
        .into_iter()
        .map(|m| m * p)
        .find(|v| *v <= x * 1.0000001)
        .unwrap_or(p)
}

/// The entity under the cursor as a line or an arc, if it is one.
pub(super) fn hovered_curve(app: &CadApp) -> Option<EntityId> {
    let c = app.sketch.hover_entity?;
    app.sketch_ref()?.is_curve(c).then_some(c)
}

/// Is `id` a line?
pub(super) fn is_line(sk: &Sketch, id: EntityId) -> bool {
    matches!(sk.entities.get(&id), Some(Entity::Line { .. }))
}

/// Is `id` a line or an arc?
pub(super) fn is_line_or_arc(sk: &Sketch, id: EntityId) -> bool {
    matches!(
        sk.entities.get(&id),
        Some(Entity::Line { .. } | Entity::Arc { .. })
    )
}

pub(super) fn id_list(ids: &[EntityId]) -> Vec<u32> {
    ids.iter().map(|e| e.0).collect()
}

pub(super) fn uv(p: Vec2) -> Value {
    json!([p.x, p.y])
}

/// A value box for `id` that shows `live`, sits at `at` and is pushed away
/// from the geometry along `dir`.
pub(super) fn field(id: FieldId, live: f64, at: Vec2, dir: Vec2) -> FieldSpec {
    FieldSpec {
        id,
        live,
        at,
        dir,
        min: None,
    }
}

/// The smallest radius (millimetres) or scale factor the cursor can ask for:
/// hovering exactly at a corner or base point would otherwise preview
/// nothing at all.
pub(super) const SMALLEST_PICK: f64 = 1e-3;

/// Runs a spec through the commit code and reports what happened.
fn commit_spec(app: &mut CadApp, spec: &Spec, locks: &[Lock]) -> CommitResult {
    // New geometry follows the palette's construction switch.
    let opts = CommitOpts {
        construction: app.sketch.construction,
        centerline: app.sketch.centerline,
        chain: None,
    };
    let res = sketch_commit::commit(app, spec, &[], locks, &opts);
    super::report(app, &res);
    res
}

/// Runs a spec and returns its result when the command succeeded.
pub(super) fn run_spec(app: &mut CadApp, spec: &Spec, locks: &[Lock]) -> Option<CommitResult> {
    let res = commit_spec(app, spec, locks);
    (res.error.is_none() && res.unwired.is_none()).then_some(res)
}

/// Runs a spec and returns whether the attempt is over: the command ran, or
/// it is not registered (nothing more can be done with the picks, so the
/// tool starts over). A command that failed keeps the picks.
pub(super) fn run_spec_over(app: &mut CadApp, spec: &Spec, locks: &[Lock]) -> bool {
    commit_spec(app, spec, locks).error.is_none()
}

/// A command as a spec.
pub(super) fn command(name: &'static str, args: Value) -> Spec {
    Spec::Command {
        command: name,
        args,
    }
}

/// Toggles an entity in the session's sketch selection.
pub(super) fn toggle_selection(app: &mut CadApp, id: EntityId) {
    let sel = &mut app.session.selection.sketch_entities;
    if let Some(i) = sel.iter().position(|e| *e == id) {
        sel.remove(i);
    } else {
        sel.push(id);
    }
    app.session.selection.sketch_constraints.clear();
    app.session.revision += 1;
}

/// The entity to select under the cursor: points before curves.
pub(super) fn hovered_target(app: &CadApp) -> Option<EntityId> {
    app.sketch.hover_point.or(app.sketch.hover_entity)
}

/// The selected sketch entities that still exist.
pub(super) fn selection(app: &CadApp) -> Vec<EntityId> {
    let Some(sk) = app.sketch_ref() else {
        return Vec::new();
    };
    app.session
        .selection
        .sketch_entities
        .iter()
        .copied()
        .filter(|e| sk.entities.contains_key(e))
        .collect()
}

/// Colour of the part a trim removes.
pub(super) const REMOVE: Color32 = Color32::from_rgb(240, 80, 70);

/// Hover and picks for every frame: clears the overlays, runs the tool.
pub(super) fn interact(app: &mut CadApp, cx: &Cx) {
    app.sketch.modify.ghosts.clear();
    let tool = app.sketch.tool;
    if !uses_handles(tool) {
        let m = &mut app.sketch.modify;
        m.handles.clear();
        m.handle_drag = None;
        m.handle_hover = None;
    }
    match tool {
        SketchTool::Fillet | SketchTool::Chamfer => corner::corner_tool(app, cx),
        t if t.is_tangent_circle() => corner::tangent_circle_tool(app, cx),
        SketchTool::Trim | SketchTool::Extend => cut::cut_tool(app, cx),
        SketchTool::Break => cut::break_tool(app, cx),
        SketchTool::Offset => offset::offset_tool(app, cx),
        SketchTool::Mirror => offset::mirror_tool(app, cx),
        SketchTool::RectangularPattern | SketchTool::CircularPattern => {
            pattern::pattern_tool(app, cx)
        }
        SketchTool::Move => move_copy::move_tool(app, cx),
        SketchTool::Scale => transform::scale_tool(app, cx),
        SketchTool::Blend => blend::blend_tool(app, cx),
        _ => {}
    }
}

/// Does the tool show value manipulators?
fn uses_handles(tool: SketchTool) -> bool {
    matches!(
        tool,
        SketchTool::Fillet
            | SketchTool::Chamfer
            | SketchTool::RectangularPattern
            | SketchTool::CircularPattern
    )
}

/// Before anything else in a sketch frame: a Move/Copy preview left in the
/// document by a tool change goes, and an open Move/Copy dialog checks that
/// nothing changed the sketch under it (see [`suspend_preview`]).
pub(super) fn before_frame(app: &mut CadApp) {
    move_copy::before_frame(app);
}

/// Shows the open dialog of a pattern or of Move/Copy and applies its
/// buttons.
pub fn show_dialog(app: &mut CadApp, ctx: &Context) {
    pattern::show_dialog(app, ctx);
    move_copy::show_dialog(app, ctx);
}

/// Draws the Move/Copy manipulator (over the sketch, under the value
/// boxes).
pub(super) fn draw_gizmo(
    app: &CadApp,
    painter: &egui::Painter,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) {
    move_copy::draw(app, painter, frame, rect, ppp);
    if uses_handles(app.sketch.tool) {
        handles::draw(app, painter, frame, rect, ppp);
    }
}

/// Finishes what the tool has pending, as Enter does (the menu's OK).
/// Returns whether the tool had something to finish.
pub fn accept(app: &mut CadApp) -> bool {
    match app.sketch.tool {
        SketchTool::RectangularPattern | SketchTool::CircularPattern => pattern::accept(app),
        SketchTool::Break => cut::finish_break(app),
        t if t.is_modify() || t.is_tangent_circle() => {
            app.sketch.boxes.commit = true;
            true
        }
        _ => false,
    }
}

/// Esc: a dragged manipulator goes back; Move/Copy ends a drag, Set Pivot or the whole move; a circle break
/// finishes with its default second point; the pattern dialog closes
/// (leaving the tool). Returns whether it handled Esc.
pub fn escape(app: &mut CadApp) -> bool {
    if handles::escape(app) {
        return true;
    }
    if move_copy::escape(app) {
        return true;
    }
    if app.sketch.modify.break_first.is_some() {
        return cut::finish_break(app);
    }
    if app.sketch.modify.dialog_open() {
        app.sketch.set_tool(SketchTool::Select);
        return true;
    }
    false
}

/// Draws the overlays of this frame (hover previews, ghosts of what a move
/// or a pattern would make).
pub fn draw_ghosts(
    app: &CadApp,
    painter: &egui::Painter,
    project: &dyn Fn(Vec2) -> Option<egui::Pos2>,
) {
    use egui::{Stroke, vec2};
    for g in &app.sketch.modify.ghosts {
        let pts: Vec<egui::Pos2> = g.pts.iter().filter_map(|p| project(*p)).collect();
        match g.kind {
            GhostKind::Remove => {
                if pts.len() >= 2 {
                    painter.add(egui::Shape::line(pts, Stroke::new(3.5, REMOVE)));
                }
            }
            GhostKind::Add => {
                if pts.len() >= 2 {
                    painter.extend(egui::Shape::dashed_line(
                        &pts,
                        Stroke::new(2.5, REMOVE),
                        6.0,
                        4.0,
                    ));
                }
            }
            GhostKind::Preview => {
                if pts.len() >= 2 {
                    painter.add(egui::Shape::line(
                        pts,
                        Stroke::new(1.5, Color32::from_rgb(170, 215, 255)),
                    ));
                } else if let Some(p) = pts.first() {
                    painter.rect_filled(
                        Rect::from_center_size(*p, vec2(5.0, 5.0)),
                        0.0,
                        Color32::from_rgb(170, 215, 255),
                    );
                }
            }
            GhostKind::Marker => {
                if let Some(p) = pts.first() {
                    let st = Stroke::new(2.0, REMOVE);
                    painter.add(egui::Shape::closed_line(
                        vec![
                            *p + vec2(0.0, -6.0),
                            *p + vec2(6.0, 0.0),
                            *p + vec2(0.0, 6.0),
                            *p + vec2(-6.0, 0.0),
                        ],
                        st,
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;

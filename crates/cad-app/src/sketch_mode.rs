//! Sketch mode: tools, inference snapping, dimension input while drawing,
//! dragging with the solver, constraint glyphs and dimensions, and the 2D
//! overlay drawing of sketches.
//!
//! The pure parts live in [`crate::sketch_tools`] (tool geometry),
//! [`crate::sketch_snap`] (snapping), [`crate::sketch_commit`] (turning a
//! finished tool into commands) and [`crate::sketch_glyphs`] (layout of
//! glyphs and dimensions); this module wires them to egui.

use crate::app::CadApp;
use crate::pick;
use crate::sketch_boxes::{self, Boxes};
use crate::sketch_commit::{self, CommitOpts, CommitResult, SketchHost};
use crate::sketch_glyphs::{self, GlyphKind};
use crate::sketch_snap::{self, Axis, Snap, SnapKind, SnapOptions};
use crate::sketch_tools::{self, Draft, ModeMemory, ResolveCtx, SlotMode, Spec};
use cad_api::ApiError;
use cad_doc::FeatureId;
use cad_geom::TessTol;
use cad_math::{DVec2, Frame, Tolerance, Vec2};
use cad_sketch::{ConstraintId, EntityId, Sketch, SolveStatus};
use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, vec2};
use serde_json::Value;
use std::collections::HashSet;

pub use crate::sketch_tools::{
    ArcMode, CircleMode, LineMode, PolygonMode, ProjectMode, RectangleMode, SketchTool, SplineMode,
};

mod chain;
pub mod clipboard;
pub mod colors;
mod conic;
pub mod constrain;
mod dimension;
pub(crate) mod gizmo;
pub(crate) mod menu;
mod modify;
pub mod project;
mod select;
mod select_other;
pub mod spline_edit;
pub mod text;

#[cfg(test)]
pub use modify::MoveMode;

use dimension::open_dim_edit;
pub use dimension::{DimEdit, DimState};
pub use modify::suspend_preview as suspend_move_preview;
pub use modify::{ChamferKind, ModifyState};
pub use select::{Drag, Marquee, SelectMode};

// ---------------------------------------------------------------------
// State
// ---------------------------------------------------------------------

/// Screen rectangle of a constraint glyph from the last draw.
#[derive(Clone, Copy, Debug)]
pub struct GlyphHit {
    /// The constraint.
    pub constraint: ConstraintId,
    /// Where it was drawn.
    pub rect: Rect,
}

/// The SKETCH PALETTE options, and the Grid and Snaps settings.
#[derive(Clone, Debug, PartialEq)]
pub struct SketchOptions {
    /// Show the grid in sketch mode.
    pub show_grid: bool,
    /// Snap the cursor to the grid.
    pub snap_to_grid: bool,
    /// Draw point markers.
    pub show_points: bool,
    /// Draw dimensions.
    pub show_dimensions: bool,
    /// Show each dimension's parameter name with its value (`d3 = 40`).
    pub show_dimension_names: bool,
    /// The first dimension of a sketch scales the whole sketch to its value
    /// ("Scale entire sketch at first dimension").
    pub scale_first_dimension: bool,
    /// Draw constraint glyphs.
    pub show_constraints: bool,
    /// Lightly fill the closed profiles.
    pub show_profile: bool,
    /// Show construction geometry (Show Construction Geometries).
    pub show_construction: bool,
    /// Show geometry projected from the model or other sketches (Show
    /// Projected Geometries).
    pub show_projected: bool,
    /// Object snaps (Grid and Snaps menu); see [`crate::sketch_settings`].
    pub snaps: crate::sketch_settings::SnapSettings,
    /// Grid spacing (Grid and Snaps → Grid Settings).
    pub grid: crate::sketch_settings::GridSettings,
    /// AutoConstrain and Auto Dimension preferences (the palette's ⏷ menu).
    pub auto: crate::sketch_settings::AutoSettings,
}

impl Default for SketchOptions {
    fn default() -> Self {
        Self {
            show_grid: true,
            snap_to_grid: true,
            show_points: true,
            show_dimensions: true,
            show_dimension_names: false,
            scale_first_dimension: false,
            show_constraints: true,
            show_profile: true,
            show_construction: true,
            show_projected: true,
            snaps: Default::default(),
            grid: Default::default(),
            auto: Default::default(),
        }
    }
}

/// The polylines the curves of a solved sketch are drawn with, for one
/// zoom step: tessellated once instead of every frame (a sketch with an
/// imported drawing has thousands of curves).
#[derive(Clone, Debug)]
pub struct CurveCache {
    /// The solved sketch (held, so its address cannot be reused).
    pub solved: std::sync::Arc<cad_doc::SolvedSketch>,
    /// The chordal tolerance, a power of two of the pixel size.
    pub chord: f64,
    /// Polyline of each curve, in sketch coordinates, with the curve's
    /// geometry fingerprint: a new solved sketch reuses the polylines of
    /// the curves that did not move (a drag moves a few of thousands).
    pub polys: std::collections::HashMap<EntityId, (u64, Vec<Vec2>)>,
}

/// [`hidden_entities`] of one solved sketch (held, so its address cannot be
/// reused) for the Show Construction / Show Projected switches as they
/// were.
#[derive(Clone, Debug)]
pub struct HiddenCache {
    /// The solved sketch.
    pub solved: std::sync::Arc<cad_doc::SolvedSketch>,
    /// Show Construction Geometries, Show Projected Geometries.
    pub shows: (bool, bool),
    /// The entities, sorted by id.
    pub hidden: std::sync::Arc<Vec<EntityId>>,
}

/// Triangles of the profile fill, valid for one solved sketch.
#[derive(Clone, Debug)]
pub struct ProfileCache {
    /// Sketch the triangles belong to.
    pub sketch: FeatureId,
    /// The profiles they were computed from (new after a regeneration
    /// that changed them; the same while only the selection, the view or a
    /// drag preview changes); held so that their address cannot be reused.
    pub solved: Option<std::sync::Arc<Vec<cad_sketch::Profile>>>,
    /// The triangles.
    pub tris: Vec<[Vec2; 3]>,
    /// Triangles of each profile by its geometry fingerprint and the
    /// tolerance: after a regeneration only the profiles that changed are
    /// triangulated again (the fill of an imported drawing has hundreds).
    pub by_profile: std::collections::HashMap<u64, std::sync::Arc<Vec<[Vec2; 3]>>>,
    /// A large re-triangulation running in the background for these
    /// profiles; the fill shown meanwhile is the last one (a frame never
    /// waits for the fill of a huge profile).
    pub pending: Option<PendingFill>,
    /// The fill as last drawn on screen, with the key of the triangles,
    /// the view and the viewport it was projected for: redrawn as it is
    /// while nothing of that changes (a drag, the cursor moving).
    pub screen: Option<(u64, std::sync::Arc<egui::Mesh>)>,
    /// Changes whenever `tris` does.
    pub generation: u64,
}

/// Triangles of profiles computed on another thread.
#[derive(Clone, Debug)]
pub struct PendingFill {
    /// The profiles being filled.
    pub profiles: std::sync::Arc<Vec<cad_sketch::Profile>>,
    /// The triangles of the profiles that were missing, by fingerprint.
    pub rx: std::sync::Arc<std::sync::Mutex<std::sync::mpsc::Receiver<FillParts>>>,
}

/// Triangles of profiles by fingerprint.
pub type FillParts = Vec<(u64, std::sync::Arc<Vec<[Vec2; 3]>>)>;

/// Profile fills with more boundary segments than this to compute go to
/// another thread.
const BACKGROUND_FILL_SEGMENTS: usize = 3000;

/// A number that changes whenever a profile's geometry does.
fn profile_fingerprint(p: &cad_sketch::Profile, tol: f64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tol.to_bits().hash(&mut h);
    for (i, lp) in std::iter::once(&p.outer).chain(p.holes.iter()).enumerate() {
        i.hash(&mut h);
        for s in lp {
            s.reversed.hash(&mut h);
            cad_geom::region::curve_fingerprint(&s.curve, s.interval, &mut h);
        }
    }
    h.finish()
}

/// Sketch interaction state.
#[derive(Clone, Debug)]
pub struct SketchState {
    /// Active tool.
    pub tool: SketchTool,
    /// Last mode used per tool family.
    pub modes: ModeMemory,
    /// In-progress clicks (sketch coordinates, locks applied).
    pub points: Vec<Vec2>,
    /// How each in-progress click was snapped (free where the click does
    /// not coincide with a vertex of the entity).
    pub snapped: Vec<Snap>,
    /// Curves picked by tangent / modify tools.
    pub curves: Vec<EntityId>,
    /// The picks of the active constraint tool.
    pub constrain: constrain::ConstrainState,
    /// State of the modify tools (their settings and unfinished work).
    pub modify: ModifyState,
    /// The Project / Intersect / Include dialog and its picks.
    pub project: project::ProjectState,
    /// Cut, copy and paste: where the menu opened, text for the system clipboard.
    pub clip: clipboard::ClipUi,
    /// The last tool that was used (the right-click menu repeats it).
    pub last_tool: Option<SketchTool>,
    /// End point of the previous line (chaining).
    pub chain_point: Option<EntityId>,
    /// Start point of the first line of the chain: picking it again closes
    /// the chain.
    pub chain_start: Option<EntityId>,
    /// End points of the earlier segments of the chain, oldest first (so an
    /// undo can resume the chain where the previous segment ended).
    pub chain_trail: Vec<EntityId>,
    /// Cursor in sketch coordinates (before snapping).
    pub hover_uv: Option<Vec2>,
    /// Snapped cursor.
    pub cursor: Option<Snap>,
    /// Live geometry of the entity being drawn.
    pub draft: Draft,
    /// Hovered curve entity.
    pub hover_entity: Option<EntityId>,
    /// Hovered point entity.
    pub hover_point: Option<EntityId>,
    /// The text whose glyph is under the cursor (with the Select tool, when
    /// no point or curve is).
    pub hover_text: Option<cad_sketch::TextId>,
    /// Hovered constraint glyph.
    pub hover_glyph: Option<ConstraintId>,
    /// Pattern glyph under the pointer (Select tool).
    pub hover_pattern: Option<cad_sketch::PatternId>,
    /// The closed profile under the pointer (its index among the solved
    /// sketch's profiles) where nothing else is: the Select tool tints it
    /// and a click selects it.
    pub hover_profile: Option<usize>,
    /// Entities of the active sketch the palette hides (construction or
    /// projected geometry switched off), sorted by id: they are neither
    /// drawn nor picked nor snapped to. Shared with [`Self::hidden_cache`],
    /// so a frame of an unchanged sketch only copies the pointer.
    pub hidden: std::sync::Arc<Vec<EntityId>>,
    /// Dragged point or curves.
    pub drag: Option<Drag>,
    /// Mode of the Select tool (keys 1, 2 and 3).
    pub select_mode: SelectMode,
    /// A box, lasso or paint selection in progress.
    pub marquee: Option<Marquee>,
    /// The Select Other list (press and hold over overlapping entities).
    pub select_other: Option<select_other::SelectOther>,
    /// The Select tool's selection filters.
    pub select_filter: select::SelectFilter,
    /// Spline edits: a pending Insert Spline Point, the curvature combs.
    pub spline: spline_edit::SplineEdit,
    /// The Rho handle of a selected conic being dragged: the conic and the
    /// rho under the cursor.
    pub conic_drag: Option<(EntityId, f64)>,
    /// The Text dialog while the Text tool runs.
    pub text: Option<text::TextDialog>,
    /// A tangent arc being dragged out of the end of a line chain.
    pub arc_drag: Option<chain::ArcDrag>,
    /// Where the Check icon of the chain or spline in progress was drawn in
    /// the last frame (screen points), for clicking.
    pub check_icon: Option<Rect>,
    /// Degree of new control point splines (5 or 3).
    pub control_degree: usize,
    /// The sketch the camera was oriented to.
    pub frame_sketch: Option<FeatureId>,
    /// Dimension text being edited.
    pub dim_edit: Option<DimEdit>,
    /// First entity picked by the dimension tool.
    pub dim_first: Option<EntityId>,
    /// The rest of the dimension tool and the dimension interaction.
    pub dim: DimState,
    /// Dimension label rectangles from the last draw (for clicking).
    pub dim_labels: Vec<(ConstraintId, Rect)>,
    /// Pattern glyphs drawn this frame (the pattern glyph next to the
    /// original or at the centre; a double-click edits the pattern).
    pub pattern_glyphs: Vec<(cad_sketch::PatternId, Rect)>,
    /// Constraint glyph rectangles from the last draw.
    pub glyphs: Vec<GlyphHit>,
    /// Polygon side count.
    pub polygon_sides: u32,
    /// Palette options.
    pub options: SketchOptions,
    /// New geometry is construction geometry.
    pub construction: bool,
    /// New lines are centerlines (the palette's Linetype > Centerline with
    /// nothing selected).
    pub centerline: bool,
    /// Value boxes.
    pub boxes: Boxes,
    /// Previous sweep of a center-point arc (continuity).
    pub sweep_last: f64,
    /// Direction of the curve a tangent arc starts on.
    pub tangent: Option<Vec2>,
    /// Profile fill cache.
    pub profile_cache: Option<ProfileCache>,
    /// Triangles of the profiles tinted for hover and selection (in the
    /// active sketch and in a dialog picking profiles), by geometry
    /// fingerprint.
    pub tint_cache: std::collections::HashMap<u64, std::sync::Arc<Vec<[Vec2; 3]>>>,
    /// Curve polylines of the sketches drawn (see [`CurveCache`]).
    pub curve_cache: std::collections::HashMap<FeatureId, CurveCache>,
    /// The hidden entities of each sketch drawn, for the solved sketch and
    /// the two Show switches they were found for (see [`hidden_cached`]).
    pub hidden_cache: std::collections::HashMap<FeatureId, HiddenCache>,
    /// A message for the status bar and when it expires (egui time).
    pub notice: Option<(String, f64)>,
    /// Time of the current frame (egui time).
    pub now: f64,
}

impl Default for SketchState {
    fn default() -> Self {
        Self {
            tool: SketchTool::Select,
            modes: ModeMemory::default(),
            points: Vec::new(),
            snapped: Vec::new(),
            curves: Vec::new(),
            constrain: Default::default(),
            modify: ModifyState::default(),
            project: Default::default(),
            clip: Default::default(),
            last_tool: None,
            chain_point: None,
            chain_start: None,
            chain_trail: Vec::new(),
            hover_uv: None,
            cursor: None,
            draft: Draft::default(),
            hover_entity: None,
            hover_point: None,
            hover_text: None,
            hover_glyph: None,
            hover_pattern: None,
            hover_profile: None,
            pattern_glyphs: Vec::new(),
            hidden: Default::default(),
            drag: None,
            select_mode: SelectMode::default(),
            marquee: None,
            select_other: None,
            select_filter: Default::default(),
            spline: Default::default(),
            conic_drag: None,
            text: None,
            arc_drag: None,
            check_icon: None,
            control_degree: sketch_tools::DEFAULT_CONTROL_DEGREE,
            frame_sketch: None,
            dim_edit: None,
            dim_first: None,
            dim: DimState::default(),
            dim_labels: Vec::new(),
            glyphs: Vec::new(),
            polygon_sides: 6,
            options: SketchOptions::default(),
            construction: false,
            centerline: false,
            boxes: Boxes::default(),
            sweep_last: 0.0,
            tangent: None,
            profile_cache: None,
            tint_cache: Default::default(),
            curve_cache: Default::default(),
            hidden_cache: Default::default(),
            notice: None,
            now: 0.0,
        }
    }
}

impl SketchState {
    /// Switches tools, clearing in-progress input.
    pub fn set_tool(&mut self, tool: SketchTool) {
        self.modes.remember(tool);
        if tool != SketchTool::Select {
            self.last_tool = Some(tool);
        }
        self.tool = tool;
        self.cancel_entity();
        self.modify.begin(tool);
        self.dim_first = None;
        self.drag = None;
        self.cursor = None;
    }

    /// Activates a tool family with the mode used last (what the shortcuts
    /// and the palette do).
    pub fn activate(&mut self, tool: SketchTool) {
        let t = self.modes.recall(tool);
        self.set_tool(t);
    }

    /// Is an entity half drawn?
    pub fn in_progress(&self) -> bool {
        !self.points.is_empty()
            || !self.curves.is_empty()
            || !self.constrain.picks.is_empty()
            || self.chain_point.is_some()
            || self.dim_first.is_some()
            || self.marquee.is_some()
            || self.arc_drag.is_some()
            || self.modify.in_progress()
    }

    /// Cancels the entity in progress (a modify tool's first `Esc`; in a
    /// drawing tool `Esc` ends the tool, which cancels it too). Returns
    /// whether there was one.
    pub fn cancel_entity(&mut self) -> bool {
        let had = self.in_progress();
        self.points.clear();
        self.snapped.clear();
        self.curves.clear();
        self.constrain.clear();
        self.modify.cancel();
        self.chain_point = None;
        self.chain_start = None;
        self.chain_trail.clear();
        self.dim_first = None;
        self.marquee = None;
        self.select_other = None;
        self.arc_drag = None;
        self.spline.tangent_from = None;
        self.dim.cancel_pick();
        self.boxes.clear();
        self.draft = Draft::default();
        self.sweep_last = 0.0;
        self.tangent = None;
        had
    }

    /// Fresh state for another sketch: everything but the palette options,
    /// the remembered modes (the last mode of each tool family is kept
    /// for the whole session; only modes that work are ever remembered), the
    /// polygon side count, the settings of the modify tools, the last tool,
    /// the selection mode and the spline degree.
    pub fn reset(&mut self) {
        let keep = (
            self.options.clone(),
            self.modes,
            self.polygon_sides,
            self.modify.opts.clone(),
            self.last_tool,
            (self.select_mode, self.control_degree),
        );
        // The drawing caches check themselves against the solved sketch
        // they were made for, so they survive: entering a sketch does not
        // tessellate the other sketches on screen again.
        let caches = (
            std::mem::take(&mut self.curve_cache),
            std::mem::take(&mut self.hidden_cache),
        );
        *self = Self::default();
        self.options = keep.0;
        self.modes = keep.1;
        self.polygon_sides = keep.2;
        self.modify.opts = keep.3;
        self.last_tool = keep.4;
        (self.select_mode, self.control_degree) = keep.5;
        (self.curve_cache, self.hidden_cache) = caches;
    }

    /// Drops references to entities that no longer exist (undo, remote
    /// edits).
    pub fn sanitize(&mut self, sk: &Sketch) {
        let exists = |e: &EntityId| sk.entities.contains_key(e);
        if self.chain_point.as_ref().is_some_and(|c| !exists(c)) {
            // The last segment of the chain was undone. The rubber band
            // resumes where the segment before it ended; with none left the
            // chain is over (the first click went with its segment).
            self.chain_point = None;
            let resume = std::iter::from_fn(|| self.chain_trail.pop())
                .find(|p| exists(p))
                .and_then(|p| sk.point(p).ok().map(|pos| (p, pos)));
            match resume {
                Some((p, pos)) => {
                    self.chain_point = Some(p);
                    self.points = vec![pos];
                    self.snapped = vec![Snap::free(pos)];
                    self.boxes.clear();
                    self.draft = Draft::default();
                }
                None => {
                    self.cancel_entity();
                }
            }
        }
        if self.dim_first.as_ref().is_some_and(|c| !exists(c)) {
            self.dim_first = None;
        }
        if self.chain_start.as_ref().is_some_and(|c| !exists(c)) {
            self.chain_start = None;
        }
        self.dim.sanitize(sk);
        self.constrain.sanitize(sk);
        // The places the curves were picked at go with them.
        let alive: Vec<bool> = self.curves.iter().map(exists).collect();
        let mut i = 0;
        self.curves.retain(|_| {
            i += 1;
            alive[i - 1]
        });
        let mut j = 0;
        self.modify.picks.retain(|_| {
            j += 1;
            alive.get(j - 1).copied().unwrap_or(true)
        });
        for s in &mut self.snapped {
            if snap_refs(s).any(|e| !exists(&e)) {
                *s = Snap::free(s.pos);
            }
        }
        if self.points.len() != self.snapped.len() {
            let n = self.points.len();
            self.snapped.truncate(n);
            while self.snapped.len() < n {
                let p = self.points[self.snapped.len()];
                self.snapped.push(Snap::free(p));
            }
        }
        self.modify.sanitize(sk);
    }

    /// Text for the status bar.
    pub fn status(&self) -> String {
        let mut s = String::new();
        if let Some(n) = self.tool.clicks_needed().filter(|n| *n > 1) {
            s.push_str(&format!("Step {}/{n}: ", (self.placed() + 1).min(n)));
        }
        s.push_str(match self.tool {
            // What the picks so far ask for.
            SketchTool::Constraint(t) => self.constrain.hint.unwrap_or(t.first_hint()),
            _ => self
                .modify
                .hint(self.tool)
                .unwrap_or_else(|| self.tool.stage_hint(self.placed())),
        });
        if let Some(note) = &self.draft.note {
            s.push_str(" \u{b7} ");
            s.push_str(note);
        }
        if !self.tool.is_wired()
            && let Some((cmd, mode)) = self.tool.command()
        {
            s.push_str(&format!(" \u{b7} needs {cmd}"));
            if let Some(m) = mode {
                s.push_str(&format!(" mode {m}"));
            }
        }
        if let Some(k) = self.cursor.as_ref().and_then(|c| c.kind) {
            s.push_str(" \u{b7} ");
            s.push_str(k.label());
        }
        if self.construction && self.tool.is_drawing() {
            s.push_str(" \u{b7} construction");
        }
        s
    }

    /// Shows a message in the status bar for a few seconds.
    pub fn say(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), self.now + 6.0));
    }

    /// The status bar text: a recent message, else the hint for the next
    /// click.
    pub fn status_line(&mut self) -> String {
        if let Some((text, until)) = &self.notice {
            if self.now <= *until {
                return text.clone();
            }
            self.notice = None;
        }
        self.status()
    }

    /// Clicks or picks made so far: the step the tool is at. The tools that
    /// pick curves keep count themselves.
    pub fn placed(&self) -> usize {
        if self.tool.picks_curves() {
            self.modify.stage
        } else if self.tool == SketchTool::Dimension {
            self.dim.picks(self.dim_first)
        } else if matches!(self.tool, SketchTool::Constraint(_)) {
            self.constrain.picks.len()
        } else {
            self.points.len()
        }
    }
}

fn snap_refs(s: &Snap) -> impl Iterator<Item = EntityId> + '_ {
    use crate::sketch_snap::AlignRef;
    let align = |a: &Option<AlignRef>| match a {
        Some(AlignRef::Point(p)) => Some(*p),
        _ => None,
    };
    s.point
        .into_iter()
        .chain(s.curves.iter().flatten().copied())
        .chain(align(&s.align_h))
        .chain(align(&s.align_v))
}

/// Reference point for horizontal/vertical inference: where the segment
/// being drawn starts.
pub fn hv_reference(tool: SketchTool, placed: &[Vec2]) -> Option<Vec2> {
    match (tool, placed) {
        (SketchTool::Line(LineMode::TwoPoint), [.., last]) => Some(*last),
        (SketchTool::Line(LineMode::Midpoint), [a])
        | (SketchTool::Rectangle(RectangleMode::ThreePoint), [a])
        | (SketchTool::Circle(CircleMode::TwoPoint), [a])
        | (SketchTool::Polygon(PolygonMode::Edge), [a])
        | (SketchTool::Slot(SlotMode::CenterToCenter), [a])
        | (SketchTool::Slot(SlotMode::Overall), [a])
        | (SketchTool::Slot(SlotMode::CenterPoint), [a]) => Some(*a),
        _ => None,
    }
}

/// The inference line of the curve a line segment continues (spec 2.3):
/// the direction that makes the segment perpendicular to the previous line
/// of the chain, or tangent to the previous arc; also for the first segment
/// of a chain started on the end of an existing line or arc. The newest curve
/// ending on the point is the one continued.
fn chain_axis(app: &CadApp) -> Option<(Vec2, Axis)> {
    use cad_sketch::Entity;
    if app.sketch.tool != SketchTool::Line(LineMode::TwoPoint) {
        return None;
    }
    let st = &app.sketch;
    let from = st.chain_point.or_else(|| {
        let first = st.snapped.first()?;
        first.point.filter(|_| first.on_point())
    })?;
    let sk = app.sketch_ref()?;
    let (id, e) = sk
        .entities
        .iter()
        .filter(|(_, e)| match e {
            Entity::Line { start, end } | Entity::Arc { start, end, .. } => {
                *start == from || *end == from
            }
            _ => false,
        })
        .max_by_key(|(id, _)| id.0)?;
    // The direction the curve leaves the point in.
    let out = |p: Vec2, q: Vec2| (p - q).try_normalize();
    match e {
        Entity::Line { start, end } => {
            let (a, b) = (sk.point(*start).ok()?, sk.point(*end).ok()?);
            let t = if *end == from { out(b, a) } else { out(a, b) }?;
            Some((crate::sketch_tools::left(t), Axis::Perpendicular(*id)))
        }
        Entity::Arc { center, start, end } => {
            let c = sk.point(*center).ok()?;
            let t = if *end == from {
                crate::sketch_tools::left(sk.point(*end).ok()? - c)
            } else {
                -crate::sketch_tools::left(sk.point(*start).ok()? - c)
            };
            Some((t.try_normalize()?, Axis::Tangent(*id)))
        }
        _ => None,
    }
}

/// Offset of the n-th glyph attached to one entity, in glyph widths:
/// 0, +1, -1, +2, -2, ...
pub fn stack_offset(n: usize) -> f32 {
    let k = n.div_ceil(2) as f32;
    if n % 2 == 1 { k } else { -k }
}

impl SketchHost for CadApp {
    fn run(&mut self, name: &str, args: Value) -> Result<Value, ApiError> {
        CadApp::run(self, name, args)
    }

    fn sketch(&self) -> Option<&Sketch> {
        let id = self.session.active_sketch?;
        self.session
            .document
            .solved_sketch(id)
            .map(|s| &s.sketch)
            .or_else(|| self.session.document.sketch(id).ok().map(|f| &f.sketch))
    }

    fn undo_depth(&self) -> usize {
        self.session.document.undo_depth()
    }

    fn collapse_undo(&mut self, depth: usize) {
        self.session.document.collapse_undo(depth);
    }
}

impl CadApp {
    /// Geometry of the active sketch (solved).
    pub fn sketch_ref(&self) -> Option<&Sketch> {
        SketchHost::sketch(self)
    }
}

// ---------------------------------------------------------------------
// Frames and projection
// ---------------------------------------------------------------------

/// The entities the palette's Show Construction Geometries and Show
/// Projected Geometries switches hide: construction or projected curves
/// while their switch is off, construction points, and the points that only
/// such curves use (an end point shared with shown geometry stays, and so
/// does the sketch origin). Sorted by id, so [`is_hidden`] can look an
/// entity up by bisection (the list is consulted for every entity drawn,
/// hovered or snapped to).
pub(crate) fn hidden_entities(sk: &Sketch, o: &SketchOptions) -> Vec<EntityId> {
    if o.show_construction && o.show_projected {
        return Vec::new();
    }
    let hides = |id: EntityId| {
        (!o.show_construction && sk.is_construction(id))
            || (!o.show_projected && sk.is_reference(id))
    };
    let hidden_curves: HashSet<EntityId> = sk.curves().filter(|c| hides(*c)).collect();
    let mut shown_points: HashSet<EntityId> = HashSet::new();
    let mut used_points: HashSet<EntityId> = HashSet::new();
    for c in sk.curves() {
        let Some(e) = sk.entities.get(&c) else {
            continue;
        };
        let shown = !hidden_curves.contains(&c);
        for p in e.points() {
            used_points.insert(p);
            if shown {
                shown_points.insert(p);
            }
        }
    }
    let mut out: Vec<EntityId> = hidden_curves.into_iter().collect();
    for (p, _) in sk.points() {
        // The sketch origin always shows.
        if p == Sketch::ORIGIN {
            continue;
        }
        let only_hidden = used_points.contains(&p) && !shown_points.contains(&p);
        if only_hidden || (!o.show_construction && sk.is_construction(p)) {
            out.push(p);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// [`hidden_entities`] of sketch `id`, solved as `solved`, computed once per
/// solved sketch and Show switches (every frame asks: the hover, the snaps
/// and the drawing).
pub(crate) fn hidden_cached(
    app: &mut CadApp,
    id: FeatureId,
    solved: &std::sync::Arc<cad_doc::SolvedSketch>,
) -> std::sync::Arc<Vec<EntityId>> {
    let o = &app.sketch.options;
    let shows = (o.show_construction, o.show_projected);
    if let Some(c) = app.sketch.hidden_cache.get(&id)
        && c.shows == shows
        && std::sync::Arc::ptr_eq(&c.solved, solved)
    {
        return c.hidden.clone();
    }
    let hidden = std::sync::Arc::new(hidden_entities(&solved.sketch, o));
    // Sketches no longer drawn keep nothing alive.
    if app.sketch.hidden_cache.len() > 32 {
        app.sketch.hidden_cache.clear();
    }
    app.sketch.hidden_cache.insert(
        id,
        HiddenCache {
            solved: solved.clone(),
            shows,
            hidden: hidden.clone(),
        },
    );
    hidden
}

/// Is `id` in `hidden`, a list sorted by id as [`hidden_entities`] makes it?
pub(crate) fn is_hidden(hidden: &[EntityId], id: EntityId) -> bool {
    hidden.binary_search(&id).is_ok()
}

/// Frame of the active sketch.
pub fn active_frame(app: &CadApp) -> Option<(FeatureId, Frame)> {
    let id = app.session.active_sketch?;
    Some((id, app.session.document.plane_of(id)?))
}

pub(crate) fn uv_at(app: &CadApp, frame: &Frame, px: DVec2) -> Option<Vec2> {
    let ray = app.camera.ray(px);
    let p = pick::ray_plane(&ray, frame.origin, frame.z)?;
    Some(frame.world_to_uv(p))
}

fn to_screen(app: &CadApp, frame: &Frame, uv: Vec2, rect: Rect, ppp: f32) -> Option<Pos2> {
    screen_of(&app.camera.projector(), frame, uv, rect, ppp)
}

/// [`to_screen`] with the projection computed once, for loops over many
/// points.
fn screen_of(
    proj: &crate::camera::Projector,
    frame: &Frame,
    uv: Vec2,
    rect: Rect,
    ppp: f32,
) -> Option<Pos2> {
    let (p, _) = proj.project(frame.uv_to_world(uv))?;
    let pos = egui::pos2(rect.min.x + p.x as f32 / ppp, rect.min.y + p.y as f32 / ppp);
    // Absurd coordinates (a typed 1e300 mm) overflow `f32`: skip them
    // instead of handing egui NaN rectangles.
    pos.is_finite().then_some(pos)
}

/// Was `key` pressed this frame, not counting the repeats of a held key?
/// (`InputState::key_pressed` includes them, so a held `Enter` or `X` would
/// fire over and over.)
pub(crate) fn key_down(i: &egui::InputState, key: egui::Key) -> bool {
    i.events.iter().any(|e| {
        matches!(
            e,
            egui::Event::Key { key: k, pressed: true, repeat: false, .. } if *k == key
        )
    })
}

/// Sketch units per point (logical pixel) on screen.
fn unit_per_point(app: &CadApp, frame: &Frame, ppp: f32) -> f64 {
    app.camera.pixel_size_at(frame.origin) * ppp as f64
}

fn snap_radius_uv(app: &CadApp, frame: &Frame, ppp: f32) -> f64 {
    unit_per_point(app, frame, ppp) * 8.0
}

/// Nearest point / curve under the cursor.
fn hover_targets(
    app: &CadApp,
    frame: &Frame,
    uv: Vec2,
    ppp: f32,
) -> (Option<EntityId>, Option<EntityId>) {
    let Some(id) = app.session.active_sketch else {
        return (None, None);
    };
    let Some(solved) = app.session.document.solved_sketch(id) else {
        return (None, None);
    };
    let r = snap_radius_uv(app, frame, ppp);
    let sk = &solved.sketch;
    let hidden = &app.sketch.hidden;
    if hidden.is_empty() {
        let point = sk.nearest_point(uv, r).map(|(e, _)| e);
        let curve = sk.nearest_curve(uv, r).map(|(e, _, _)| e);
        return (point, curve);
    }
    // What the palette hides cannot be picked.
    let point = sk
        .points()
        .filter(|(id, _)| !is_hidden(hidden, *id))
        .map(|(id, p)| (id, p.distance(uv)))
        .filter(|(_, d)| *d <= r)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id);
    let curve = sk
        .curves()
        .filter(|id| !is_hidden(hidden, *id))
        .filter(|id| sk.curve_box(*id).is_none_or(|b| b.contains(uv, r)))
        .filter_map(|id| {
            let g = sk.curve(id)?;
            let (_, q) = cad_sketch::entity::closest_on(&g, uv);
            Some((id, q.distance(uv)))
        })
        .filter(|(_, d)| *d <= r)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id);
    (point, curve)
}

/// Snaps the cursor for the active sketch.
fn snap_cursor(
    app: &CadApp,
    frame: &Frame,
    sketch_id: FeatureId,
    ppp: f32,
    raw: Vec2,
    exclude: &[EntityId],
    hv_ref: Option<Vec2>,
) -> Snap {
    let Some(solved) = app.session.document.solved_sketch(sketch_id) else {
        return Snap::free(raw);
    };
    let opts = cursor_snap_options(app, frame, ppp, exclude, hv_ref);
    sketch_snap::find_snap(&solved.sketch, raw, &opts)
}

/// The snap options at the current zoom, with the Grid and Snaps settings
/// and the geometry outside the sketch.
fn cursor_snap_options<'a>(
    app: &'a CadApp,
    frame: &Frame,
    ppp: f32,
    exclude: &'a [EntityId],
    hv_ref: Option<Vec2>,
) -> SnapOptions<'a> {
    let upp = unit_per_point(app, frame, ppp);
    crate::sketch_settings::snap_options(
        app,
        SnapOptions {
            radius: upp * 8.0,
            grid: app.sketch.options.snap_to_grid.then(|| {
                app.session
                    .document
                    .settings()
                    .snap_increment_mm
                    .unwrap_or_else(|| app.grid_step())
            }),
            exclude,
            hidden: &app.sketch.hidden,
            hv_ref,
            chain_axis: hv_ref.and_then(|_| chain_axis(app)),
            hv_min_len: upp * 14.0,
            ..Default::default()
        },
    )
}

/// The snap of a drawing tool's next pick, with the modifier keys
/// (2.3): holding Shift snaps to the midpoint of the curve under the cursor,
/// holding Ctrl (Cmd on a Mac) places the point exactly at the cursor with
/// no snap and no inferred constraint.
fn pick_snap(
    app: &CadApp,
    ctx: &egui::Context,
    frame: &Frame,
    sketch_id: FeatureId,
    ppp: f32,
    raw: Vec2,
    hv_ref: Option<Vec2>,
) -> Snap {
    let (shift, ctrl) = ctx.input(|i| (i.modifiers.shift, i.modifiers.command));
    if ctrl {
        return Snap::free(raw);
    }
    if shift && let Some(solved) = app.session.document.solved_sketch(sketch_id) {
        let opts = cursor_snap_options(app, frame, ppp, &[], None);
        if let Some(m) = sketch_snap::midpoint_snap(&solved.sketch, raw, &opts) {
            return m;
        }
    }
    snap_cursor(app, frame, sketch_id, ppp, raw, &[], hv_ref)
}

// ---------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------

/// Handles viewport input in sketch mode.
pub fn interact(
    app: &mut CadApp,
    ctx: &egui::Context,
    response: &egui::Response,
    rect: Rect,
    ppp: f32,
) {
    let Some((sketch_id, frame)) = active_frame(app) else {
        return;
    };
    // A Move/Copy preview left behind goes before anything looks at the
    // sketch.
    modify::before_frame(app);
    app.sketch.now = ctx.input(|i| i.time);
    if let Some(solved) = app.session.document.solved_sketch(sketch_id).cloned() {
        app.sketch.sanitize(&solved.sketch);
        app.sketch.hidden = hidden_cached(app, sketch_id, &solved);
    }
    let to_px = |p: Pos2| {
        DVec2::new(
            ((p.x - rect.min.x) * ppp) as f64,
            ((p.y - rect.min.y) * ppp) as f64,
        )
    };
    let hover_pos = response.hover_pos();
    // The pointer over a value box still means "at the last cursor".
    let over_box = hover_pos.is_none()
        && !response.is_pointer_button_down_on()
        && app.sketch.boxes.covers(ctx.pointer_hover_pos());
    app.sketch.hover_uv = match hover_pos {
        Some(p) => uv_at(app, &frame, to_px(p)),
        None if over_box => app.sketch.hover_uv,
        None => None,
    };
    if let Some(uv) = app.sketch.hover_uv {
        let (p, c) = hover_targets(app, &frame, uv, ppp);
        // The Select tool's filters (other tools pick what they need).
        let f = app.sketch.select_filter;
        let select = app.sketch.tool == SketchTool::Select && app.measure.is_none();
        app.sketch.hover_point = p.filter(|_| !select || f.points);
        app.sketch.hover_entity = c.filter(|_| !select || f.curves);
        // A glyph under the cursor, where no point or curve is, picks its
        // whole text.
        app.sketch.hover_text =
            if select && app.sketch.hover_point.is_none() && app.sketch.hover_entity.is_none() {
                text::text_under(app, &frame, uv, ppp)
            } else {
                None
            };
    } else {
        app.sketch.hover_point = None;
        app.sketch.hover_entity = None;
        app.sketch.hover_text = None;
    }
    app.sketch.hover_glyph = None;
    app.sketch.hover_pattern = None;
    app.sketch.hover_profile = None;
    if app.sketch.tool == SketchTool::Select
        && let Some(pos) = hover_pos
        && app.sketch.drag.is_none()
    {
        app.sketch.hover_pattern = app
            .sketch
            .pattern_glyphs
            .iter()
            .rev()
            .find(|(_, r)| r.contains(pos))
            .map(|(p, _)| *p);
    }
    if app.sketch.tool == SketchTool::Select
        && app.sketch.select_filter.constraints
        && let Some(pos) = hover_pos
        && app.sketch.drag.is_none()
    {
        app.sketch.hover_glyph = app
            .sketch
            .glyphs
            .iter()
            .rev()
            .find(|g| g.rect.contains(pos))
            .map(|g| g.constraint);
    }
    let shift = ctx.input(|i| i.modifiers.shift);
    if app.dialog.is_none() {
        app.status = app.sketch.status_line();
    }
    // The left button, followed from its press to its release every frame
    // (whatever takes the frame below): the Select tool's clicks and drags.
    let button = select::follow(app, response);

    // A click while the marking menu is open only closes it.
    let closing_menu = app.marking.is_some() && response.clicked();
    // Measure takes the clicks while it runs.
    if app.measure.is_some() {
        if response.clicked() && !closing_menu {
            crate::measure::click_sketch(app);
        }
        open_marking_menu(app, ctx, response);
        return;
    }
    // Dimension labels: hover, select, edit, drag (see `dimension`).
    let on_label = !closing_menu
        && dimension::label_input(app, ctx, response, sketch_id, &frame, rect, ppp, shift);
    if !on_label && !closing_menu {
        // A right-click with the Select tool picks what is under it, so
        // the menu works on that.
        if response.secondary_clicked()
            && app.sketch.tool == SketchTool::Select
            && let Some(t) = app.sketch.hover_point.or(app.sketch.hover_entity)
            && !app.session.selection.sketch_entities.contains(&t)
        {
            app.session.selection.sketch_entities = vec![t];
            app.session.selection.sketch_constraints.clear();
            app.session.selection.sketch_texts.clear();
            app.session.revision += 1;
        } else if response.secondary_clicked()
            && app.sketch.tool == SketchTool::Select
            && app.sketch.hover_point.is_none()
            && app.sketch.hover_entity.is_none()
            && let Some(t) = app.sketch.hover_text
            && !app.session.selected_texts().contains(&t)
        {
            text::select_text(app, t, false, false);
        }
        // Insert Spline Point takes the next click.
        let taken = spline_edit::interact(app, response)
            || (app.sketch.tool == SketchTool::Select
                && conic::interact(app, ctx, response, &frame, rect, ppp))
            || text::interact(app, response);
        match app.sketch.tool {
            _ if taken => {}
            SketchTool::Select => {
                app.sketch.hover_profile = profile_hover(app, sketch_id);
                select::select_tool(app, response, button, sketch_id, &frame, rect, ppp)
            }
            SketchTool::Dimension => dimension::tool(app, response, hover_pos, rect, sketch_id),
            SketchTool::Project(_) => {
                project::interact(app, ctx, response, sketch_id, &frame, rect, ppp)
            }
            SketchTool::Constraint(t) => constrain::interact(app, ctx, response, t),
            // The tangent circles are Create tools that pick lines: Enter with
            // no typed value ends them as it ends the other drawing tools.
            t if t.is_tangent_circle() && plain_enter(app, ctx) => end_tool(app),
            t if t.picks_curves() => {
                let cx = modify::Cx {
                    ctx,
                    response,
                    sketch_id,
                    frame: &frame,
                    rect,
                    ppp,
                    shift,
                };
                modify::interact(app, &cx);
            }
            _ => drawing_tool(app, ctx, response, sketch_id, &frame, rect, ppp),
        }
        // The status line says where the tool's handling of this frame left
        // it (the cursor's snap, the step, a note on the shape), not where
        // the frame before did. Project adds what is under the cursor to
        // the line set above, so it keeps that one.
        if app.dialog.is_none() && !matches!(app.sketch.tool, SketchTool::Project(_)) {
            app.status = app.sketch.status_line();
        }
    }
    // The marking menu opens on a right-click anywhere in the viewport.
    open_marking_menu(app, ctx, response);
}

/// A right-click (not a right-drag, which orbits) opens the marking menu;
/// Paste in its overflow menu pastes where it was opened.
fn open_marking_menu(app: &mut CadApp, ctx: &egui::Context, response: &egui::Response) {
    clipboard::note_menu_position(app, response);
    if response.secondary_clicked()
        && let Some(p) = response.hover_pos().or(ctx.pointer_hover_pos())
    {
        crate::marking_menu::open(app, ctx, p);
    }
}

/// The sketch's context menu as the overflow of the marking menu; returns
/// whether an entry was chosen.
pub fn menu_overflow(app: &mut CadApp, ui: &mut egui::Ui) -> bool {
    menu::show(app, ui)
}

/// Tells the user what a commit did when it did not create geometry: the
/// command's error, or the command that is missing; and what became of the
/// typed values (a lock that would over-constrain the sketch is a driven
/// dimension).
fn report(app: &mut CadApp, res: &CommitResult) {
    if let Some(e) = &res.error {
        app.sketch.say(e.clone());
    } else if let Some((cmd, mode)) = res.unwired {
        let text = if mode.is_empty() {
            format!("needs {cmd}")
        } else {
            format!("needs {cmd} mode {mode}")
        };
        app.session.log(text.clone());
        app.sketch.say(text);
    } else if !res.notes.is_empty() {
        let text = res.notes.join("; ");
        app.session.log(text.clone());
        app.sketch.say(text);
    }
}

/// Esc, before the generic handling: a circle waiting for its second break
/// point is broken at the opposite point, a pattern dialog closes with its
/// tool, and the dimension prompts close (the over-constraint question is
/// answered with Cancel). Returns whether it handled the key.
pub fn escape_hook(app: &mut CadApp) -> bool {
    select_other::escape(&mut app.sketch)
        || spline_edit::escape(app)
        || text::escape(app)
        || modify::escape(app)
        || dimension::escape(app)
}

/// Finishes what the active tool is doing, as Enter does (the menu's OK): a
/// typed value places the point like a click; without one a drawing tool
/// ends ([`end_tool`]).
fn accept_tool(app: &mut CadApp) {
    match app.sketch.tool {
        SketchTool::Select | SketchTool::Dimension => {}
        SketchTool::Project(_) => {
            project::accept(app);
        }
        SketchTool::Constraint(_) => constrain::accept(app),
        t if t.is_tangent_circle() && !app.sketch.boxes.any_locked() => end_tool(app),
        t if t.picks_curves() => {
            modify::accept(app);
        }
        _ if app.sketch.boxes.any_locked() => app.sketch.boxes.commit = true,
        _ => end_tool(app),
    }
}

/// Was Enter pressed with no typed value pending (and not into a value box,
/// which has the key while it has the focus)? That ends a drawing tool.
fn plain_enter(app: &CadApp, ctx: &egui::Context) -> bool {
    !app.sketch.boxes.any_locked()
        && !app.sketch.boxes.commit
        && !ctx.egui_wants_keyboard_input()
        && ctx.input(|i| key_down(i, egui::Key::Enter))
}

/// Is the cursor on the first point of a fit point spline with three points
/// or more, so that a click there closes it (spec 3.9)? The first click is
/// no sketch point yet, so the test is by distance: within the snap radius
/// of the raw or the snapped cursor.
fn closes_spline(app: &CadApp, raw: Vec2, snapped: Vec2, radius: f64) -> bool {
    let st = &app.sketch;
    st.tool == SketchTool::Spline(SplineMode::FitPoint)
        && st.points.len() >= 3
        && raw
            .distance(st.points[0])
            .min(snapped.distance(st.points[0]))
            <= radius
}

fn drawing_tool(
    app: &mut CadApp,
    ctx: &egui::Context,
    response: &egui::Response,
    sketch_id: FeatureId,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) {
    let tool = app.sketch.tool;
    let Some(raw) = app.sketch.hover_uv else {
        app.sketch.cursor = None;
        app.sketch.draft = Draft::default();
        return;
    };
    // Cursor snapping (with Shift and Ctrl) and the live geometry.
    let hv_ref = hv_reference(tool, &app.sketch.points);
    let mut snap = pick_snap(app, ctx, frame, sketch_id, ppp, raw, hv_ref);
    // The third pick of a 3-point arc lands where the arc would be tangent
    // to a line or arc one of its ends continues (ARC-04), unless it found
    // geometry of its own (or Ctrl/Cmd asks for the raw cursor).
    if tool == SketchTool::Arc(ArcMode::ThreePoint)
        && matches!(
            snap.kind,
            None | Some(SnapKind::Grid) | Some(SnapKind::Alignment)
        )
        && !ctx.input(|i| i.modifiers.command)
        && let Some(t) = arc_tangent(app, raw, snap_radius_uv(app, frame, ppp))
    {
        snap = t;
    }
    // A tangent arc dragged out of the end of a line chain takes the frame.
    if chain::arc_gesture(app, ctx, response, frame, rect, ppp, &snap) {
        return;
    }
    // Over the first point of a fit point spline the cursor shows the end
    // point it closes on (not with Ctrl/Cmd held: then nothing snaps).
    let free = ctx.input(|i| i.modifiers.command);
    let closing = !free && closes_spline(app, raw, snap.pos, snap_radius_uv(app, frame, ppp));
    if closing {
        let start = app.sketch.points[0];
        snap = Snap {
            kind: Some(SnapKind::EndPoint),
            ..Snap::free(start)
        };
    }
    let locks = app.sketch.boxes.locks();
    let rc = ResolveCtx {
        sides: app.sketch.polygon_sides,
        sweep_prev: app.sketch.sweep_last,
        locks: &locks,
        tangent: app.sketch.tangent,
        degree: app.sketch.control_degree,
        closing,
    };
    let draft = sketch_tools::resolve(tool, &app.sketch.points, snap.pos, &rc);
    if let Some(s) = draft.sweep {
        app.sketch.sweep_last = s;
    }
    app.sketch.boxes.settings = app.session.document.settings();
    app.sketch.boxes.sync(&draft.fields);
    app.sketch.cursor = Some(snap);
    app.sketch.draft = draft;
    // A fit point spline dragged out of the end of a line or arc.
    if spline_edit::drag_out(app, ctx, response, frame, rect, ppp) {
        return;
    }

    // Enter in a value box asked for a commit.
    let commit_req = std::mem::take(&mut app.sketch.boxes.commit);
    let typing = ctx.egui_wants_keyboard_input();
    // The press of Enter, not the repeats of a held key.
    let enter = ctx.input(|i| key_down(i, egui::Key::Enter)) && !typing;
    // The Check icon ends the chain or the spline; the tool stays active.
    let pointer = ctx.pointer_hover_pos();
    if response.clicked() && chain::over_icon(app, pointer) {
        chain::click_icon(app);
        return;
    }
    let clicked = response.clicked() && !app.sketch.boxes.covers(pointer);
    // A fast third click also ends the chain (egui counts clicks within
    // 0.6 s as a triple click).
    let double = response.double_clicked() || response.triple_clicked();
    // With a typed value pending Enter accepts it and places the point, like
    // a click; with none it ends the tool.
    let ends = enter && !app.sketch.boxes.any_locked();
    match tool {
        SketchTool::Line(LineMode::TwoPoint) => {
            if double {
                app.sketch.cancel_entity();
            } else if ends {
                end_tool(app);
            } else if clicked || commit_req || enter {
                advance(app);
            }
        }
        SketchTool::Spline(_) => {
            if double {
                finish_spline(app, false);
            } else if ends {
                end_tool(app);
            } else if clicked && closing {
                finish_spline(app, true);
            } else if clicked || commit_req {
                advance(app);
            }
        }
        _ => {
            if ends {
                end_tool(app);
            } else if clicked || commit_req || enter {
                advance(app);
            }
        }
    }
}

/// The tangent inference of a 3-point arc's third pick at the cursor `raw`
/// (see [`sketch_snap::arc_tangent_snap`]): the curves its first two picks
/// snapped to the end points of.
fn arc_tangent(app: &CadApp, raw: Vec2, radius: f64) -> Option<Snap> {
    let st = &app.sketch;
    let [a, b] = st.points.as_slice() else {
        return None;
    };
    let sk = app.sketch_ref()?;
    let tangents: Vec<(usize, EntityId, Vec2)> = st
        .snapped
        .iter()
        .take(2)
        .enumerate()
        .filter(|(_, s)| s.on_point())
        .filter_map(|(i, s)| Some((i, s.point?)))
        .flat_map(|(i, p)| {
            sketch_snap::end_tangents(sk, p)
                .into_iter()
                .map(move |(c, t)| (i, c, t))
        })
        .collect();
    if tangents.is_empty() {
        return None;
    }
    sketch_snap::arc_tangent_snap([*a, *b], &tangents, raw, radius)
}

/// `Enter` with no typed value pending, or the menu's OK ("Enter
/// ends the tool"): a spline in progress is created first (Enter is the
/// tool's OK), any other shape in progress is dropped (the segments a line
/// chain already made stay), and the tool ends.
fn end_tool(app: &mut CadApp) {
    if matches!(app.sketch.tool, SketchTool::Spline(_)) {
        finish_spline(app, false);
    }
    app.sketch.set_tool(SketchTool::Select);
}

/// A click (or Enter) places the pending point: either the entity is
/// finished and created, or the click becomes the next in-progress point.
fn advance(app: &mut CadApp) {
    let tool = app.sketch.tool;
    let draft = app.sketch.draft.clone();
    let Some(cursor) = app.sketch.cursor.clone() else {
        return;
    };
    if app.sketch.boxes.has_error() {
        let problem = app.sketch.boxes.first_problem().unwrap_or_default();
        app.sketch.say(format!("Fix the value first - {problem}"));
        return;
    }
    // A click is only a vertex of the entity where it was not moved by a
    // locked value or a projection.
    let bind = if Tolerance::default().pt2_eq(draft.end, cursor.pos) {
        cursor
    } else {
        Snap::free(draft.end)
    };
    // A tangent arc starts on the end of an existing line or arc.
    if tool == SketchTool::Arc(ArcMode::Tangent) && app.sketch.points.is_empty() {
        let dir = bind.point.filter(|_| bind.on_point()).and_then(|p| {
            app.sketch_ref()
                .and_then(|sk| sketch_commit::tangent_start(sk, p))
                .map(|(_, t)| t)
        });
        let Some(dir) = dir else {
            app.sketch.say("Click the end point of a line or arc");
            return;
        };
        app.sketch.tangent = Some(dir);
    }
    if !draft.complete {
        // A point on top of an earlier one would leave a shape no later
        // click can define; refuse it and keep the shape as it is.
        if let Some(why) = sketch_tools::invalid_pick(tool, &app.sketch.points, draft.end) {
            app.sketch.say(why);
            return;
        }
        app.sketch.points.push(draft.end);
        app.sketch.snapped.push(bind);
        app.sketch.boxes.bank();
        return;
    }
    let Some(spec) = draft.spec.clone() else {
        app.sketch.say("Move the cursor to define the shape");
        return;
    };
    let mut snaps = app.sketch.snapped.clone();
    snaps.push(bind.clone());
    let locks = app.sketch.boxes.locks();
    let opts = CommitOpts {
        construction: app.sketch.construction,
        centerline: app.sketch.centerline,
        chain: app.sketch.chain_point,
    };
    let res = commit_projecting(app, &spec, &mut snaps, &locks, &opts);
    // The click as the commit saw it: a reference snap is now a snap on its
    // projection.
    let bind = snaps.last().cloned().unwrap_or(bind);
    app.sketch.boxes.clear();
    app.sketch.draft = Draft::default();
    app.sketch.sweep_last = 0.0;
    app.sketch.tangent = None;
    report(app, &res);
    if tool == SketchTool::Line(LineMode::TwoPoint) {
        // The end becomes the next start, unless it closed the chain.
        chain::after_segment(app, &res, &bind, draft.end);
    } else {
        app.sketch.points.clear();
        app.sketch.snapped.clear();
        app.sketch.chain_point = None;
        app.sketch.chain_trail.clear();
    }
}

/// A double-click, the Check icon or Enter finishes a spline; a click on
/// its first point finishes it `closed`.
fn finish_spline(app: &mut CadApp, closed: bool) {
    let pts = app.sketch.points.clone();
    if pts.len() >= 2 {
        let mut snaps = app.sketch.snapped.clone();
        let opts = CommitOpts {
            construction: app.sketch.construction,
            centerline: app.sketch.centerline,
            chain: None,
        };
        let control = match app.sketch.tool {
            SketchTool::Spline(SplineMode::ControlPoint) => Some(app.sketch.control_degree),
            _ => None,
        };
        let spec = Spec::Spline {
            points: pts,
            control,
            closed,
        };
        let depth = app.session.document.undo_depth();
        let res = commit_projecting(app, &spec, &mut snaps, &[], &opts);
        if !closed {
            spline_edit::tie_tangent(app, app.sketch.spline.tangent_from, &res.entities);
        }
        app.session.document.collapse_undo(depth);
        report(app, &res);
    }
    app.sketch.cancel_entity();
}

/// Commits a shape after projecting the geometry outside the sketch its
/// picks snapped to (Auto project edges on reference,
/// [`project::auto_project`]); projection and shape are one undo step, and a
/// shape that could not be made takes its projections with it.
fn commit_projecting(
    app: &mut CadApp,
    spec: &Spec,
    snaps: &mut [Snap],
    locks: &[sketch_tools::Lock],
    opts: &CommitOpts,
) -> CommitResult {
    let depth = app.session.document.undo_depth();
    let projected = project::auto_project(app, snaps);
    let res = sketch_commit::commit(app, spec, snaps, locks, opts);
    if projected > 0 && res.error.is_some() && res.entities.is_empty() {
        app.session.document.rollback_to(depth);
        app.session.regenerate();
    } else {
        app.session.document.collapse_undo(depth);
    }
    res
}

// ---------------------------------------------------------------------
// Keyboard routing for the value boxes
// ---------------------------------------------------------------------

/// Called before egui processes the raw input of a frame: `Tab` and the
/// first digits typed while a tool shows value boxes are taken out of the
/// events (so focus traversal and the one-key shortcuts do not see them)
/// and left for the boxes.
pub fn capture_raw_input(app: &mut CadApp, ctx: &egui::Context, raw: &mut egui::RawInput) {
    if app.session.active_sketch.is_none()
        || !app.sketch.boxes.visible
        || app.dialog.is_some()
        || app.palette.open
    {
        return;
    }
    let focused = ctx.memory(|m| m.focused());
    let on_box = focused.is_some_and(|id| app.sketch.boxes.owns(id));
    let cap = sketch_boxes::capture_events(
        &mut raw.events,
        focused.is_none() || on_box,
        focused.is_none(),
    );
    if let Some(back) = cap.tab {
        app.sketch.boxes.pending_tab = Some(back);
    }
    if !cap.text.is_empty() {
        app.sketch.boxes.pending_text.push_str(&cap.text);
    }
}

// ---------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------

mod pal {
    use egui::Color32;

    pub fn snap() -> Color32 {
        Color32::from_rgb(255, 200, 70)
    }
    pub fn guide() -> Color32 {
        Color32::from_rgba_unmultiplied(130, 190, 255, 200)
    }
    pub fn preview() -> Color32 {
        Color32::from_rgb(170, 215, 255)
    }
    pub fn aux() -> Color32 {
        Color32::from_rgba_unmultiplied(190, 200, 215, 150)
    }
    pub fn profile() -> Color32 {
        Color32::from_rgba_unmultiplied(80, 140, 255, 38)
    }
    pub fn glyph() -> Color32 {
        Color32::from_rgb(175, 205, 250)
    }
    pub fn badge() -> Color32 {
        Color32::from_rgba_unmultiplied(24, 28, 34, 210)
    }
}

/// Draws the active sketch and tool previews.
pub fn draw(app: &mut CadApp, ctx: &egui::Context, painter: &egui::Painter, rect: Rect, ppp: f32) {
    let Some((sketch_id, frame)) = active_frame(app) else {
        return;
    };
    app.sketch.dim_labels.clear();
    app.sketch.glyphs.clear();
    if app.sketch.options.show_profile {
        draw_profiles(app, painter, sketch_id, &frame, rect, ppp);
    }
    draw_profile_marks(app, painter, sketch_id, &frame, rect, ppp);
    draw_sketch(app, painter, sketch_id, &frame, rect, ppp, true);
    project::draw_picks(app, painter, rect, ppp);
    draw_preview(app, painter, &frame, rect, ppp);
    modify::draw_gizmo(app, painter, &frame, rect, ppp);
    dimension::draw_preview(app, painter, &frame, rect, ppp);
    select::draw_overlay(app, painter, &frame, rect, ppp);
    spline_edit::draw(app, painter, &frame, rect, ppp);
    conic::draw(app, painter, &frame, rect, ppp);
    text::draw(app, painter, &frame, rect, ppp);
    chain::update_icon(app, &frame, rect, ppp);
    chain::draw_icon(app, painter);
    show_value_boxes(app, ctx, &frame, rect, ppp);
    dimension::show_overlays(app, ctx);
    modify::show_dialog(app, ctx);
    project::show_dialog(app, ctx);
    text::show_dialog(app, ctx);
    modify::tool_strip(app, ctx, rect);
    draw_solve_status(app, painter, sketch_id, rect);
    draw_glyph_tip(app, painter, ctx);
    constrain::draw_cursor(
        app,
        painter,
        ctx.pointer_hover_pos().filter(|p| rect.contains(*p)),
    );
}

fn project_fn<'a>(
    app: &'a CadApp,
    frame: &'a Frame,
    rect: Rect,
    ppp: f32,
) -> impl Fn(Vec2) -> Option<Pos2> + 'a {
    move |uv| to_screen(app, frame, uv, rect, ppp)
}

fn stroke_shape(
    painter: &egui::Painter,
    pts: Vec<Pos2>,
    closed: bool,
    stroke: Stroke,
    dashed: bool,
) {
    if pts.len() < 2 {
        return;
    }
    if dashed {
        let mut path = pts;
        if closed && let Some(first) = path.first().copied() {
            path.push(first);
        }
        painter.extend(egui::Shape::dashed_line(&path, stroke, 5.0, 4.0));
    } else if closed {
        painter.add(egui::Shape::closed_line(pts, stroke));
    } else {
        painter.add(egui::Shape::line(pts, stroke));
    }
}

fn draw_preview(app: &CadApp, painter: &egui::Painter, frame: &Frame, rect: Rect, ppp: f32) {
    let project = project_fn(app, frame, rect, ppp);
    let st = &app.sketch;
    let tool = st.tool;
    let in_progress_color = if st.construction {
        colors::CONSTRUCTION
    } else {
        pal::preview()
    };
    if tool.is_drawing() || tool.picks_curves() {
        let solid = Stroke::new(1.5, in_progress_color);
        let aux = Stroke::new(1.0, pal::aux());
        let per_turn = 96;
        for s in &st.draft.aux {
            let (pts, closed) = s.sample(per_turn);
            let sp: Vec<Pos2> = pts.iter().filter_map(|p| project(*p)).collect();
            stroke_shape(painter, sp, closed, aux, true);
        }
        for s in &st.draft.solid {
            let (pts, closed) = s.sample(per_turn);
            let sp: Vec<Pos2> = pts.iter().filter_map(|p| project(*p)).collect();
            stroke_shape(painter, sp, closed, solid, st.construction);
        }
        for p in &st.points {
            if let Some(sp) = project(*p) {
                painter.circle_filled(sp, 3.0, colors::ACCENT);
            }
        }
    }
    // Picked curves of pick-driven tools.
    if let Some(sk) = app.sketch_ref() {
        let tess = TessTol::coarse();
        for c in &st.curves {
            let sp: Vec<Pos2> = sk
                .polyline(*c, &tess)
                .iter()
                .filter_map(|p| project(*p))
                .collect();
            if sp.len() >= 2 {
                painter.add(egui::Shape::line(
                    sp,
                    Stroke::new(3.0, colors::SKETCH_SELECTED),
                ));
            }
        }
    }
    // What a modify tool would change or make.
    modify::draw_ghosts(app, painter, &project);
    // Cursor: inference guides, snap glyph.
    let Some(cursor) = &st.cursor else { return };
    if st.hover_uv.is_none() {
        return;
    }
    for g in &cursor.guides {
        if let (Some(a), Some(b)) = (project(g.from), project(g.to)) {
            painter.extend(egui::Shape::dashed_line(
                &[a, b],
                Stroke::new(1.0, pal::guide()),
                6.0,
                4.0,
            ));
        }
    }
    let Some(hp) = project(cursor.pos) else {
        return;
    };
    match cursor.kind {
        Some(kind) => paint_snap(painter, hp, kind),
        None => {
            let c = Color32::from_gray(200);
            painter.line_segment(
                [hp + vec2(-6.0, 0.0), hp + vec2(6.0, 0.0)],
                Stroke::new(1.0, c),
            );
            painter.line_segment(
                [hp + vec2(0.0, -6.0), hp + vec2(0.0, 6.0)],
                Stroke::new(1.0, c),
            );
        }
    }
    if let Some(axis) = cursor.hv {
        let kind = match axis {
            Axis::Horizontal => GlyphKind::Horizontal,
            Axis::Vertical => GlyphKind::Vertical,
            Axis::Perpendicular(_) => GlyphKind::Perpendicular,
            Axis::Tangent(_) => GlyphKind::Tangent,
        };
        let c = hp + vec2(16.0, -16.0);
        painter.rect_filled(
            Rect::from_center_size(c, vec2(18.0, 18.0)),
            3.0,
            pal::badge(),
        );
        sketch_glyphs::paint_glyph(painter, c, kind, pal::snap(), 16.0);
    }
}

/// The snap glyph: square for points, triangle for midpoints, circle for
/// centres, cross for intersections, diamond for the nearest point on a
/// curve.
fn paint_snap(p: &egui::Painter, c: Pos2, kind: SnapKind) {
    let col = pal::snap();
    let st = Stroke::new(1.8, col);
    match kind {
        SnapKind::Origin | SnapKind::Point | SnapKind::EndPoint => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(11.0, 11.0)),
                0.0,
                st,
                egui::StrokeKind::Inside,
            );
        }
        SnapKind::Center => {
            p.circle_stroke(c, 6.5, st);
            p.circle_filled(c, 1.6, col);
        }
        SnapKind::Midpoint => {
            p.add(egui::Shape::closed_line(
                vec![c + vec2(0.0, -6.5), c + vec2(-6.0, 4.5), c + vec2(6.0, 4.5)],
                st,
            ));
        }
        SnapKind::Intersection => {
            p.line_segment([c + vec2(-6.0, -6.0), c + vec2(6.0, 6.0)], st);
            p.line_segment([c + vec2(-6.0, 6.0), c + vec2(6.0, -6.0)], st);
        }
        SnapKind::OnCurve => {
            p.add(egui::Shape::closed_line(
                vec![
                    c + vec2(0.0, -4.5),
                    c + vec2(4.5, 0.0),
                    c + vec2(0.0, 4.5),
                    c + vec2(-4.5, 0.0),
                ],
                Stroke::new(1.6, col),
            ));
        }
        SnapKind::Alignment => {
            p.line_segment([c + vec2(-5.0, 0.0), c + vec2(5.0, 0.0)], st);
            p.line_segment([c + vec2(0.0, -5.0), c + vec2(0.0, 5.0)], st);
        }
        SnapKind::Grid => {
            p.circle_filled(c, 2.4, col);
        }
        // Geometry outside the sketch: the point glyphs with a dot inside.
        SnapKind::RefPoint => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(11.0, 11.0)),
                0.0,
                st,
                egui::StrokeKind::Inside,
            );
            p.circle_filled(c, 1.8, col);
        }
        SnapKind::RefCurve => {
            p.add(egui::Shape::closed_line(
                vec![
                    c + vec2(0.0, -5.5),
                    c + vec2(5.5, 0.0),
                    c + vec2(0.0, 5.5),
                    c + vec2(-5.5, 0.0),
                ],
                Stroke::new(1.6, col),
            ));
            p.circle_filled(c, 1.5, col);
        }
    }
}

/// The profile of the active sketch under the pointer with the Select
/// tool, where no point, curve, text, glyph or gesture is.
fn profile_hover(app: &CadApp, sketch_id: FeatureId) -> Option<usize> {
    let s = &app.sketch;
    if s.hover_point.is_some()
        || s.hover_entity.is_some()
        || s.hover_text.is_some()
        || s.hover_glyph.is_some()
        || s.hover_pattern.is_some()
        || s.drag.is_some()
        || s.marquee.is_some()
    {
        return None;
    }
    let uv = s.hover_uv?;
    app.session
        .document
        .solved_sketch(sketch_id)?
        .profiles
        .iter()
        .rposition(|pr| pr.contains(uv))
}

/// The tolerance the fill of `sketch`'s profiles is triangulated at (a
/// thousandth of the sketch's size).
fn fill_tol(app: &CadApp, sketch: FeatureId) -> TessTol {
    let bb = app
        .session
        .document
        .solved_sketch(sketch)
        .map(|s| s.sketch.bbox())
        .unwrap_or_default();
    let size = if bb.is_empty() {
        1.0
    } else {
        bb.size().length().max(1e-3)
    };
    TessTol {
        chord: size * 1e-3,
        angle: 4f64.to_radians(),
        max_len: 0.0,
    }
}

/// The triangles of profile `p` of `sketch` for a tint: from the fill
/// already made for it, or made once and kept by its geometry.
fn profile_triangles(
    app: &mut CadApp,
    sketch: FeatureId,
    p: &cad_sketch::Profile,
) -> std::sync::Arc<Vec<[Vec2; 3]>> {
    let tol = fill_tol(app, sketch);
    let fp = profile_fingerprint(p, tol.chord);
    if let Some(t) = app
        .sketch
        .profile_cache
        .as_ref()
        .filter(|c| c.sketch == sketch)
        .and_then(|c| c.by_profile.get(&fp))
    {
        return t.clone();
    }
    if let Some(t) = app.sketch.tint_cache.get(&fp) {
        return t.clone();
    }
    let t = std::sync::Arc::new(crate::sketch_profile::triangulate(p, &tol));
    if app.sketch.tint_cache.len() > 64 {
        app.sketch.tint_cache.clear();
    }
    app.sketch.tint_cache.insert(fp, t.clone());
    t
}

/// Fills profile `p` of `sketch` (on `frame`) in `color`: the hover and
/// selection tints, translucent over the grid and the profile fill.
#[allow(clippy::too_many_arguments)]
fn paint_profile_tint(
    app: &mut CadApp,
    painter: &egui::Painter,
    sketch: FeatureId,
    p: &cad_sketch::Profile,
    frame: &Frame,
    color: Color32,
    rect: Rect,
    ppp: f32,
) {
    let tris = profile_triangles(app, sketch, p);
    let proj = app.camera.projector();
    let mut mesh = egui::Mesh::default();
    for t in tris.iter() {
        let (Some(a), Some(b), Some(c)) = (
            screen_of(&proj, frame, t[0], rect, ppp),
            screen_of(&proj, frame, t[1], rect, ppp),
            screen_of(&proj, frame, t[2], rect, ppp),
        ) else {
            continue;
        };
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(a, color);
        mesh.colored_vertex(b, color);
        mesh.colored_vertex(c, color);
        mesh.add_triangle(i, i + 1, i + 2);
    }
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// The selected profiles of the active sketch in the selection tint and
/// the one under the pointer in the hover tint (the profile
/// highlight), whether or not Show Profile fills them.
fn draw_profile_marks(
    app: &mut CadApp,
    painter: &egui::Painter,
    sketch_id: FeatureId,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) {
    let Some(profiles) = app
        .session
        .document
        .solved_sketch(sketch_id)
        .map(|s| s.profiles.clone())
    else {
        return;
    };
    let hl = app.appearance.theme.highlight();
    let picked = app.session.selection.sketch_profiles.clone();
    for (i, p) in profiles.iter().enumerate() {
        let selected = picked.iter().any(|q| p.contains(*q));
        let color = if selected {
            hl.profile_selected
        } else if app.sketch.hover_profile == Some(i) {
            hl.profile_hover
        } else {
            continue;
        };
        paint_profile_tint(app, painter, sketch_id, p, frame, color, rect, ppp);
    }
}

fn draw_profiles(
    app: &mut CadApp,
    painter: &egui::Painter,
    sketch_id: FeatureId,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) {
    let solved = app
        .session
        .document
        .solved_sketch(sketch_id)
        .map(|s| s.profiles.clone());
    let stale = app.sketch.profile_cache.as_ref().is_none_or(|c| {
        c.sketch != sketch_id
            || match (&c.solved, &solved) {
                (Some(a), Some(b)) => !std::sync::Arc::ptr_eq(a, b),
                (None, None) => false,
                _ => true,
            }
    });
    if stale && let Some(target) = solved.clone() {
        let ctx = painter.ctx().clone();
        let tol = fill_tol(app, sketch_id);
        let mut cache = app
            .sketch
            .profile_cache
            .take()
            .filter(|c| c.sketch == sketch_id)
            .unwrap_or(ProfileCache {
                sketch: sketch_id,
                solved: None,
                tris: Vec::new(),
                by_profile: Default::default(),
                pending: None,
                screen: None,
                generation: 0,
            });
        // Results of a background fill for these profiles.
        let mut fresh: FillParts = Vec::new();
        if let Some(p) = &cache.pending {
            if std::sync::Arc::ptr_eq(&p.profiles, &target) {
                if let Ok(rx) = p.rx.lock()
                    && let Ok(parts) = rx.try_recv()
                {
                    fresh = parts;
                }
            } else {
                // Superseded: its thread finishes into nothing.
                cache.pending = None;
            }
        }
        let fps: Vec<u64> = target
            .iter()
            .map(|p| profile_fingerprint(p, tol.chord))
            .collect();
        for (fp, t) in fresh {
            cache.by_profile.insert(fp, t);
            cache.pending = None;
        }
        let missing: Vec<usize> = (0..target.len())
            .filter(|i| !cache.by_profile.contains_key(&fps[*i]))
            .collect();
        let work: usize = missing
            .iter()
            .map(|&i| target[i].outer.len() + target[i].holes.iter().map(Vec::len).sum::<usize>())
            .sum();
        let background = cfg!(not(target_arch = "wasm32")) && work > BACKGROUND_FILL_SEGMENTS;
        if missing.is_empty() || !background {
            // Small enough (or all known): now, in parallel.
            use rayon::prelude::*;
            let parts: FillParts = missing
                .par_iter()
                .map(|&i| {
                    (
                        fps[i],
                        std::sync::Arc::new(crate::sketch_profile::triangulate(&target[i], &tol)),
                    )
                })
                .collect();
            for (fp, t) in parts {
                cache.by_profile.insert(fp, t);
            }
            let mut tris = Vec::new();
            for fp in &fps {
                if let Some(t) = cache.by_profile.get(fp) {
                    tris.extend(t.iter().copied());
                }
            }
            let keep: std::collections::HashSet<u64> = fps.iter().copied().collect();
            cache.by_profile.retain(|fp, _| keep.contains(fp));
            cache.tris = tris;
            cache.generation += 1;
            cache.solved = Some(target);
            cache.pending = None;
        } else if cache.pending.is_none() {
            // Large: on another thread; the last fill stays meanwhile.
            let (tx, rx) = std::sync::mpsc::channel();
            let profiles = target.clone();
            let jobs: Vec<(usize, u64)> = missing.iter().map(|&i| (i, fps[i])).collect();
            let repaint = ctx.clone();
            std::thread::spawn(move || {
                use rayon::prelude::*;
                let parts: FillParts = jobs
                    .par_iter()
                    .map(|&(i, fp)| {
                        (
                            fp,
                            std::sync::Arc::new(crate::sketch_profile::triangulate(
                                &profiles[i],
                                &tol,
                            )),
                        )
                    })
                    .collect();
                let _ = tx.send(parts);
                repaint.request_repaint();
            });
            cache.pending = Some(PendingFill {
                profiles: target,
                rx: std::sync::Arc::new(std::sync::Mutex::new(rx)),
            });
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        app.sketch.profile_cache = Some(cache);
    } else if stale {
        app.sketch.profile_cache = None;
    }
    let proj = app.camera.projector();
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        proj.key().hash(&mut h);
        app.sketch
            .profile_cache
            .as_ref()
            .map(|c| (c.sketch, c.generation))
            .hash(&mut h);
        for x in [rect.min.x, rect.min.y, rect.max.x, rect.max.y, ppp] {
            x.to_bits().hash(&mut h);
        }
        frame.origin.x.to_bits().hash(&mut h);
        frame.origin.y.to_bits().hash(&mut h);
        frame.origin.z.to_bits().hash(&mut h);
        h.finish()
    };
    if let Some((k, mesh)) = app
        .sketch
        .profile_cache
        .as_ref()
        .and_then(|c| c.screen.clone())
        && k == key
    {
        painter.add(egui::Shape::Mesh(mesh));
        return;
    }
    let Some(cache) = &app.sketch.profile_cache else {
        return;
    };
    let mut mesh = egui::Mesh::default();
    let col = pal::profile();
    for t in &cache.tris {
        let Some(a) = screen_of(&proj, frame, t[0], rect, ppp) else {
            continue;
        };
        let (Some(b), Some(c)) = (
            screen_of(&proj, frame, t[1], rect, ppp),
            screen_of(&proj, frame, t[2], rect, ppp),
        ) else {
            continue;
        };
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(a, col);
        mesh.colored_vertex(b, col);
        mesh.colored_vertex(c, col);
        mesh.add_triangle(i, i + 1, i + 2);
    }
    let mesh = std::sync::Arc::new(mesh);
    if !mesh.is_empty() {
        painter.add(egui::Shape::Mesh(mesh.clone()));
    }
    if let Some(c) = app.sketch.profile_cache.as_mut() {
        c.screen = Some((key, mesh));
    }
}

fn show_value_boxes(app: &mut CadApp, ctx: &egui::Context, frame: &Frame, rect: Rect, ppp: f32) {
    let specs = app.sketch.draft.fields.clone();
    app.sketch.boxes.visible = !specs.is_empty() && app.sketch.hover_uv.is_some();
    if !app.sketch.boxes.visible {
        app.sketch.boxes.rects.clear();
        return;
    }
    let upp = unit_per_point(app, frame, ppp);
    let places: Vec<sketch_boxes::BoxPlace> = {
        let project = project_fn(app, frame, rect, ppp);
        specs
            .iter()
            .filter_map(|s| sketch_boxes::place(&project, s.at, s.dir, upp * 10.0))
            .collect()
    };
    if places.len() != specs.len() {
        return;
    }
    // (The Check icon next to the last point of a chain stays clickable.)
    let rects =
        sketch_boxes::layout_boxes_avoiding(&places, rect, app.sketch.check_icon.as_slice());
    let sketch = &mut app.sketch;
    let params = app.session.document.parameters();
    let ev = sketch_boxes::show(ctx, &mut sketch.boxes, &rects, params);
    if let Some(n) = ev.sides {
        sketch.polygon_sides = n.clamp(3, 64);
    }
    if ev.accepted {
        sketch.boxes.commit = true;
        ctx.request_repaint();
    }
}

fn draw_solve_status(app: &CadApp, painter: &egui::Painter, sketch_id: FeatureId, rect: Rect) {
    let Some(s) = app.session.document.solved_sketch(sketch_id) else {
        return;
    };
    let text = match s.solve.status {
        SolveStatus::Ok if s.solve.dof == 0 => "Fully constrained".to_string(),
        SolveStatus::Ok => format!(
            "{} degree{} of freedom \u{b7} {} profile(s)",
            s.solve.dof,
            if s.solve.dof == 1 { "" } else { "s" },
            s.profiles.len()
        ),
        SolveStatus::Conflicting => {
            format!("Conflicting constraints ({})", s.solve.violated.len())
        }
        SolveStatus::NotConverged => "Solver did not converge".to_string(),
    };
    let col = match s.solve.status {
        SolveStatus::Ok => Color32::from_gray(210),
        _ => Color32::from_rgb(255, 120, 100),
    };
    painter.text(
        rect.left_bottom() + vec2(12.0, -12.0),
        Align2::LEFT_BOTTOM,
        text,
        FontId::proportional(13.0),
        col,
    );
}

/// Tooltip of the hovered constraint glyph.
fn draw_glyph_tip(app: &CadApp, painter: &egui::Painter, ctx: &egui::Context) {
    let Some(cid) = app.sketch.hover_glyph else {
        return;
    };
    let Some(sk) = app.sketch_ref() else { return };
    let Some(c) = sk.constraints.get(&cid) else {
        return;
    };
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let mut text = sketch_glyphs::glyph_tooltip(&c.kind);
    text.push_str(&format!("  (#{})", cid.0));
    let galley = painter.layout_no_wrap(text, FontId::proportional(12.0), Color32::WHITE);
    let p = pos + vec2(14.0, 18.0);
    let r = Rect::from_min_size(p, galley.size() + vec2(8.0, 4.0));
    painter.rect_filled(r, 3.0, Color32::from_rgba_premultiplied(20, 20, 24, 215));
    painter.galley(p + vec2(4.0, 2.0), galley, Color32::WHITE);
}

/// Draws sketches that are not being edited.
pub fn draw_inactive(app: &mut CadApp, painter: &egui::Painter, rect: Rect, ppp: f32) {
    // In sketch mode the other sketches stay visible (dimmed),
    // unless their light bulb is off; their geometry is also a snap target
    // (`crate::sketch_refsnap`).
    let active = app.session.active_sketch;
    let ids: Vec<FeatureId> = app
        .session
        .document
        .features()
        .iter()
        .filter(|f| matches!(f.kind, cad_doc::FeatureKind::Sketch(_)) && !f.suppressed)
        .filter(|f| Some(f.id) != active)
        // A sketch whose light bulb is off is not drawn (the active one, drawn
        // by `draw`, always is).
        .filter(|f| !app.session.document.is_feature_hidden(f.id))
        .map(|f| f.id)
        .collect();
    for id in ids {
        if let Some(frame) = app.session.document.plane_of(id) {
            draw_sketch(app, painter, id, &frame, rect, ppp, false);
        }
    }
    // Profiles selected for an extrude/revolve.
    if let Some(crate::dialogs::Dialog::FeatureEdit {
        id,
        picking_profiles: true,
        ..
    }) = &app.dialog
        && let Some(f) = app.session.document.feature(*id)
    {
        let (sketch, selectors) = match &f.kind {
            cad_doc::FeatureKind::Extrude(e) => (e.sketch, e.profiles.clone()),
            cad_doc::FeatureKind::Revolve(r) => (r.sketch, r.profiles.clone()),
            _ => return,
        };
        if let (Some(solved), Some(frame)) = (
            app.session.document.solved_sketch(sketch),
            app.session.document.plane_of(sketch),
        ) {
            // The profile under the pointer, the one a click would take
            // (innermost first, as the click picks it).
            let hovered = painter
                .ctx()
                .input(|i| i.pointer.hover_pos())
                .filter(|p| rect.contains(*p))
                .and_then(|p| {
                    let px = DVec2::new(
                        ((p.x - rect.min.x) * ppp) as f64,
                        ((p.y - rect.min.y) * ppp) as f64,
                    );
                    uv_at(app, &frame, px)
                })
                .and_then(|uv| solved.profiles.iter().rposition(|pr| pr.contains(uv)));
            if hovered.is_some() {
                painter
                    .ctx()
                    .set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            // Picked with Shift held, waiting for it to come up.
            let waiting_picks: Vec<Vec2> = crate::selector::shift::shown_profiles(app)
                .into_iter()
                .filter(|(s, _)| *s == sketch)
                .map(|(_, p)| p)
                .collect();
            let suppressed = f.suppressed;
            let solved = solved.clone();
            let hl = app.appearance.theme.highlight();
            // The tints first: the selected profiles in the selection
            // colour, the one under the pointer in the hover colour.
            for (i, p) in solved.profiles.iter().enumerate() {
                let selected = (selectors.is_empty() && !suppressed)
                    || selectors.iter().any(|s| p.contains(s.point))
                    || waiting_picks.iter().any(|q| p.contains(*q));
                let color = if selected {
                    hl.profile_selected
                } else if hovered == Some(i) {
                    hl.profile_hover
                } else {
                    continue;
                };
                paint_profile_tint(app, painter, sketch, p, &frame, color, rect, ppp);
            }
            for (i, p) in solved.profiles.iter().enumerate() {
                // A suppressed feature waits for its first profile: none is
                // picked yet.
                let selected = (selectors.is_empty() && !suppressed)
                    || selectors.iter().any(|s| p.contains(s.point))
                    || waiting_picks.iter().any(|q| p.contains(*q));
                let sp: Vec<Pos2> = p
                    .outer_polygon()
                    .iter()
                    .filter_map(|q| to_screen(app, &frame, *q, rect, ppp))
                    .collect();
                if sp.len() >= 3 {
                    let col = if selected {
                        colors::ACCENT
                    } else {
                        Color32::from_gray(140)
                    };
                    if hovered == Some(i) {
                        // What a click would add or remove.
                        painter.add(egui::Shape::closed_line(
                            sp.clone(),
                            Stroke::new(5.0, col.gamma_multiply(0.35)),
                        ));
                    }
                    painter.add(egui::Shape::closed_line(
                        sp,
                        Stroke::new(if selected { 2.5 } else { 1.0 }, col),
                    ));
                }
                if let Some(c) = to_screen(app, &frame, p.interior_point, rect, ppp) {
                    painter.text(
                        c,
                        Align2::CENTER_CENTER,
                        format!("{}", i + 1),
                        FontId::proportional(12.0),
                        if selected {
                            colors::ACCENT
                        } else {
                            Color32::from_gray(160)
                        },
                    );
                }
            }
        }
    }
    // A dialog waiting for its first profile (Extrude with no sketch to
    // extrude): the profile under the pointer in the hover tint, those
    // picked with Shift held in the selection tint.
    if let Some(crate::dialogs::Dialog::Pending(p)) = &app.dialog
        && p.selector().takes == crate::selector::Takes::Profiles
    {
        let hl = app.appearance.theme.highlight();
        let mut marks: Vec<(FeatureId, Vec2, Color32)> =
            crate::selector::shift::shown_profiles(app)
                .into_iter()
                .map(|(s, q)| (s, q, hl.profile_selected))
                .collect();
        if let Some(pos) = painter
            .ctx()
            .input(|i| i.pointer.hover_pos())
            .filter(|p| rect.contains(*p))
        {
            let px = DVec2::new(
                ((pos.x - rect.min.x) * ppp) as f64,
                ((pos.y - rect.min.y) * ppp) as f64,
            );
            if let Some((s, q)) = crate::selector::profile_under(app, px) {
                marks.push((s, q, hl.profile_hover));
            }
        }
        let mut done: Vec<(FeatureId, usize)> = Vec::new();
        for (sketch, q, color) in marks {
            let doc = &app.session.document;
            let (Some(solved), Some(frame)) =
                (doc.solved_sketch(sketch).cloned(), doc.plane_of(sketch))
            else {
                continue;
            };
            let Some(i) = solved.profiles.iter().rposition(|pr| pr.contains(q)) else {
                continue;
            };
            // A picked profile under the pointer stays in the selection tint.
            if done.contains(&(sketch, i)) {
                continue;
            }
            done.push((sketch, i));
            paint_profile_tint(
                app,
                painter,
                sketch,
                &solved.profiles[i],
                &frame,
                color,
                rect,
                ppp,
            );
        }
    }
}

fn draw_sketch(
    app: &mut CadApp,
    painter: &egui::Painter,
    sketch_id: FeatureId,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
    active: bool,
) {
    let Some(solved) = app.session.document.solved_sketch(sketch_id).cloned() else {
        return;
    };
    let sk = &solved.sketch;
    // Polylines at a chord of about half a pixel, rounded down to a power
    // of two so that zooming reuses them until the next step.
    let chord = {
        let c = app.camera.pixel_size_at(frame.origin) * 0.5;
        if c.is_finite() && c > 0.0 {
            2f64.powi(c.log2().floor() as i32)
        } else {
            c
        }
    };
    let fresh = app
        .sketch
        .curve_cache
        .get(&sketch_id)
        .is_some_and(|c| std::sync::Arc::ptr_eq(&c.solved, &solved) && c.chord == chord);
    if !fresh {
        let tess = TessTol {
            chord,
            angle: 5f64.to_radians(),
            max_len: 0.0,
        };
        let mut old = app
            .sketch
            .curve_cache
            .remove(&sketch_id)
            .filter(|c| c.chord == chord)
            .map(|c| c.polys)
            .unwrap_or_default();
        // The curves that moved (all of them on entering a sketch or after
        // a zoom step) tessellated in parallel, in curve order.
        use rayon::prelude::*;
        let ids: Vec<EntityId> = sk.curves().collect();
        let made: Vec<(u64, Option<Vec<Vec2>>)> = ids
            .par_iter()
            .map(|&id| {
                let fp = sk.geometry_fingerprint(id).unwrap_or(0);
                let reuse = old.get(&id).is_some_and(|(f, _)| *f == fp);
                (fp, (!reuse).then(|| sk.polyline(id, &tess)))
            })
            .collect();
        let polys = ids
            .into_iter()
            .zip(made)
            .map(|(id, (fp, poly))| {
                let poly = poly
                    .or_else(|| old.remove(&id).map(|(_, p)| p))
                    .unwrap_or_default();
                (id, (fp, poly))
            })
            .collect();
        // Sketches that are gone or no longer drawn keep nothing alive.
        if app.sketch.curve_cache.len() > 32 {
            app.sketch.curve_cache.clear();
        }
        app.sketch.curve_cache.insert(
            sketch_id,
            CurveCache {
                solved: solved.clone(),
                chord,
                polys,
            },
        );
    }
    let hidden = hidden_cached(app, sketch_id, &solved);
    let cache = app.sketch.curve_cache.remove(&sketch_id);
    // A set: everything may be selected (Ctrl+A on thousands of curves).
    let sel: HashSet<EntityId> = app
        .session
        .selection
        .sketch_entities
        .iter()
        .copied()
        .collect();
    let sel_constraints = app.session.selection.sketch_constraints.clone();
    let hover_e = app.sketch.hover_entity;
    let hover_p = app.sketch.hover_point;
    let tool = app.sketch.tool;
    let options = app.sketch.options.clone();
    let base_alpha = if active { 255 } else { 150 };
    let proj = app.camera.projector();
    let project = |uv: Vec2| screen_of(&proj, frame, uv, rect, ppp);
    // Colour by each entity's own state (spec 1.9).
    let doc = &app.session.document;
    let messages = doc.result(sketch_id).map(|r| r.messages.as_slice());
    let states = colors::SketchStates::new(
        &solved,
        doc.sketch(sketch_id).ok(),
        messages.unwrap_or_default(),
    );
    // Entities of the hovered / selected constraints are highlighted.
    let mut related: HashSet<EntityId> = HashSet::new();
    if active {
        for cid in sel_constraints
            .iter()
            .copied()
            .chain(app.sketch.hover_glyph)
        {
            if let Some(c) = sk.constraints.get(&cid) {
                related.extend(c.kind.references());
            }
        }
    }
    let hover_tool = matches!(
        tool,
        SketchTool::Select | SketchTool::Dimension | SketchTool::Constraint(_)
    ) || tool.picks_curves();
    // A constraint tool's picks look selected.
    let picks = &app.sketch.constrain.picks;
    // A drawing tool highlights what its cursor snapped to.
    let (snap_point, snap_curves) = match &app.sketch.cursor {
        Some(c) if tool.is_drawing() && app.sketch.hover_uv.is_some() => (c.point, c.curves),
        _ => (None, [None, None]),
    };
    for id in sk.curves() {
        if is_hidden(&hidden, id) {
            continue;
        }
        let construction = sk.is_construction(id);
        let centerline = sk.is_centerline(id);
        let Some((_, poly)) = cache.as_ref().and_then(|c| c.polys.get(&id)) else {
            continue;
        };
        let sp: Vec<Pos2> = poly.iter().filter_map(|p| project(*p)).collect();
        if sp.len() < 2 {
            continue;
        }
        let selected =
            active && (sel.contains(&id) || app.sketch.curves.contains(&id) || picks.contains(&id));
        let hovered =
            active && ((hover_e == Some(id) && hover_tool) || snap_curves.contains(&Some(id)));
        let highlighted = related.contains(&id);
        let mut color = if selected {
            colors::SKETCH_SELECTED
        } else if hovered || highlighted {
            colors::SKETCH_HOVER
        } else {
            states.curve_color(sk, id, active)
        };
        if !active {
            color = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), base_alpha);
        }
        let width = if selected || hovered || highlighted {
            2.5
        } else {
            1.5
        };
        if centerline {
            // The centerline: long dash, dot.
            painter.extend(egui::Shape::dashed_line_with_offset(
                &sp,
                Stroke::new(width, color),
                &[12.0, 2.0],
                &[3.0, 3.0],
                0.0,
            ));
        } else if construction {
            painter.extend(egui::Shape::dashed_line(
                &sp,
                Stroke::new(width, color),
                6.0,
                4.0,
            ));
        } else {
            painter.add(egui::Shape::line(sp, Stroke::new(width, color)));
        }
    }
    // Texts: their outlines, highlighted with their frame or path, or as a
    // whole when a glyph is hovered or picked.
    let picked_texts = app.session.selected_texts();
    for tid in sk.text_ids() {
        let refs = sk.texts[&tid].references();
        let selected =
            active && (picked_texts.contains(&tid) || refs.iter().any(|r| sel.contains(r)));
        let hovered = active
            && hover_tool
            && (app.sketch.hover_text == Some(tid) || hover_e.is_some_and(|h| refs.contains(&h)));
        let mut color = if selected {
            colors::SKETCH_SELECTED
        } else if hovered {
            colors::SKETCH_HOVER
        } else {
            colors::SKETCH
        };
        if !active {
            color = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), base_alpha);
        }
        let stroke = Stroke::new(if selected || hovered { 2.0 } else { 1.5 }, color);
        text::draw_text(painter, sk, tid, stroke, &project);
    }
    // Points.
    for (pid, pos) in sk.points() {
        if is_hidden(&hidden, pid) {
            continue;
        }
        let Some(sp) = project(pos) else { continue };
        let selected = active && (sel.contains(&pid) || picks.contains(&pid));
        let hovered = active && (hover_p == Some(pid) || snap_point == Some(pid));
        let highlighted = related.contains(&pid);
        let col = if selected {
            colors::SKETCH_SELECTED
        } else if hovered || highlighted {
            colors::SKETCH_HOVER
        } else if active && let Some(c) = states.point_marker(sk, pid, options.show_points) {
            c
        } else {
            continue;
        };
        let size = if hovered || selected || highlighted {
            4.0
        } else {
            2.5
        };
        painter.rect_filled(
            Rect::from_center_size(sp, vec2(size * 2.0, size * 2.0)),
            0.0,
            col,
        );
    }
    if let Some(c) = cache {
        app.sketch.curve_cache.insert(sketch_id, c);
    }
    if !active {
        return;
    }
    // Dimensions: extension lines, arrows and a label to click and drag.
    let labels = if options.show_dimensions || tool == SketchTool::Dimension {
        dimension::draw_dimensions(app, painter, sketch_id, sk, frame, rect, ppp)
    } else {
        Vec::new()
    };
    // Constraint glyphs.
    let glyph_hits = if options.show_constraints {
        draw_glyphs(app, painter, sk, frame, rect, ppp, &sel_constraints)
    } else {
        Vec::new()
    };
    let pattern_hits = if options.show_constraints {
        draw_pattern_glyphs(app, painter, sk, frame, rect, ppp)
    } else {
        Vec::new()
    };
    app.sketch.dim_labels = labels;
    app.sketch.glyphs = glyph_hits;
    app.sketch.pattern_glyphs = pattern_hits;
}

/// The pattern glyphs: next to the original of a rectangular pattern,
/// at the centre of a circular one.
fn draw_pattern_glyphs(
    app: &CadApp,
    painter: &egui::Painter,
    sk: &Sketch,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) -> Vec<(cad_sketch::PatternId, Rect)> {
    let mut hits = Vec::new();
    let size = 16.0;
    for (pid, at, kind) in sketch_glyphs::pattern_glyph_specs(sk) {
        let Some(a) = to_screen(app, frame, at, rect, ppp) else {
            continue;
        };
        let c = a + vec2(-(size * 0.5 + 9.0), -(size * 0.5 + 9.0));
        let r = Rect::from_center_size(c, vec2(size, size));
        let hovered = app.sketch.hover_pattern == Some(pid);
        let (stroke, color) = if hovered {
            (Stroke::new(1.2, Color32::WHITE), Color32::WHITE)
        } else {
            (
                Stroke::new(1.0, Color32::from_rgb(70, 80, 98)),
                pal::glyph(),
            )
        };
        painter.rect_filled(r.expand(1.0), 3.0, pal::badge());
        painter.rect_stroke(r.expand(1.0), 3.0, stroke, egui::StrokeKind::Inside);
        sketch_glyphs::paint_glyph(painter, c, kind, color, size);
        hits.push((pid, r.expand(1.0)));
    }
    hits
}

fn draw_glyphs(
    app: &CadApp,
    painter: &egui::Painter,
    sk: &Sketch,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
    selected: &[ConstraintId],
) -> Vec<GlyphHit> {
    let specs = sketch_glyphs::glyph_specs(sk);
    if specs.is_empty() {
        return Vec::new();
    }
    let upp = unit_per_point(app, frame, ppp);
    let hover = app.sketch.hover_glyph;
    let mut used: std::collections::HashMap<EntityId, usize> = std::collections::HashMap::new();
    let mut hits = Vec::with_capacity(specs.len());
    let size = 16.0;
    // The projection once for all the glyphs (thousands on a big sketch).
    let proj = app.camera.projector();
    for g in &specs {
        let Some(a) = screen_of(&proj, frame, g.at, rect, ppp) else {
            continue;
        };
        let side = screen_of(&proj, frame, g.at + g.side * (upp * 10.0), rect, ppp)
            .map(|b| b - a)
            .filter(|d| d.length() > 1e-3)
            .map(|d| d.normalized())
            .unwrap_or(vec2(0.0, -1.0));
        let n = used.entry(g.owner).or_insert(0);
        let along = vec2(-side.y, side.x) * (stack_offset(*n) * (size + 3.0));
        *n += 1;
        let c = a + side * (size * 0.5 + 7.0) + along;
        let r = Rect::from_center_size(c, vec2(size, size));
        let is_sel = selected.contains(&g.constraint);
        let is_hover = hover == Some(g.constraint);
        let (stroke, color) = if is_sel {
            (
                Stroke::new(1.5, colors::SKETCH_SELECTED),
                colors::SKETCH_SELECTED,
            )
        } else if is_hover {
            (Stroke::new(1.2, Color32::WHITE), Color32::WHITE)
        } else {
            (
                Stroke::new(1.0, Color32::from_rgb(70, 80, 98)),
                pal::glyph(),
            )
        };
        painter.rect_filled(r.expand(1.0), 3.0, pal::badge());
        painter.rect_stroke(r.expand(1.0), 3.0, stroke, egui::StrokeKind::Inside);
        sketch_glyphs::paint_glyph(painter, c, g.kind, color, size);
        hits.push(GlyphHit {
            constraint: g.constraint,
            rect: r.expand(1.0),
        });
    }
    hits
}

// ---------------------------------------------------------------------
// Mode row (the sketch palette's FEATURE OPTIONS for tools without a
// dropdown family; see `crate::sketch_settings`)
// ---------------------------------------------------------------------

/// The mode buttons of the active tool family. Reserves the row's height
/// for tools without modes.
pub fn mode_row(ui: &mut egui::Ui, app: &mut CadApp) {
    let tool = app.sketch.tool;
    let modes = tool.modes();
    ui.horizontal(|ui| {
        ui.set_min_height(24.0);
        for m in modes {
            let b = egui::Button::new(egui::RichText::new(m.label).size(12.0))
                .selected(tool == m.tool)
                .min_size(vec2(0.0, 22.0));
            let mut tip = m.tip.to_string();
            if !m.wired {
                tip.push_str(" (not wired yet)");
            }
            if ui.add(b).on_hover_text(tip).clicked() {
                app.sketch.set_tool(m.tool);
            }
        }
        if matches!(tool, SketchTool::Polygon(_)) {
            let mut n = app.sketch.polygon_sides.clamp(3, 64) as i32;
            if ui
                .add(egui::DragValue::new(&mut n).range(3..=64).prefix("sides "))
                .changed()
            {
                app.sketch.polygon_sides = n as u32;
            }
        }
    });
}

/// The FEATURE OPTIONS of the tools with settings of their own, as rows of
/// the sketch palette: the selection modes of the Select tool, the chamfer
/// type, the offset's chain selection, Move/Copy's mode and copy switch.
pub fn tool_options(ui: &mut egui::Ui, app: &mut CadApp) {
    if app.sketch.tool == SketchTool::Select {
        select::palette_options(ui, app);
    } else {
        modify::palette_options(ui, app);
    }
}

#[cfg(test)]
mod tests;

/// The labels of the right-click menu (tests).
#[cfg(test)]
pub fn menu_entries_for_test(app: &CadApp) -> Vec<String> {
    menu::entries(app).into_iter().map(|e| e.label).collect()
}

/// Explode Text on the selected text (tests).
#[cfg(test)]
pub fn text_explode_for_test(app: &mut CadApp) {
    menu::apply(app, menu::MenuAction::TextExplode);
}

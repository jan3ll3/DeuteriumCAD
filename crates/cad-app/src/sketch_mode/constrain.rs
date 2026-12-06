//! The constraint tools (`docs/behaviour/sketch.md` 5.2).
//!
//! * **Tool first**: a button of the CONSTRAINTS panel (or the command
//!   search) starts the tool; its icon follows the cursor; every pick is
//!   checked and a wrong one refused with what the constraint takes; once
//!   the picks are complete the constraint is applied, and the tool stays for
//!   the next ones until `Esc`. Equal, Concentric and Collinear keep their
//!   first pick as the reference, so A, then B, then C all take A's size.
//! * **Selection first**: with geometry selected that the constraint takes,
//!   the button, the right-click menu or the command search applies it at
//!   once; a selection that only begins the picks becomes the tool's first
//!   picks.
//!
//! What a tool takes, the order of its picks and the message for a pick it
//! cannot use come from [`cad_sketch::constraint_tools`], which
//! `sketch.constrain` uses too, so the tools, the menu and the command
//! agree. Every application is one `sketch.constrain` command, one undo
//! step, with `redundant: "refuse"`: a constraint the sketch cannot satisfy,
//! or one other constraints already imply, is refused and the reason stays
//! in the status bar (5.6).

use super::SketchTool;
use crate::app::CadApp;
use crate::icons::{self, Icon};
use cad_api::ApiError;
use cad_sketch::constraint_tools::{self, ConstraintTool, Picks};
use cad_sketch::{ConstraintKind, EntityId, Sketch};
use egui::{Color32, Pos2, Rect, vec2};
use serde_json::json;

/// The picks of the active constraint tool.
#[derive(Clone, Debug, Default)]
pub struct ConstrainState {
    /// The entities picked so far, in order.
    pub picks: Vec<EntityId>,
    /// What the tool asks for next (`None`: its first pick).
    pub hint: Option<&'static str>,
}

impl ConstrainState {
    /// Drops the picks.
    pub fn clear(&mut self) {
        self.picks.clear();
        self.hint = None;
    }

    /// Drops picks of entities that no longer exist (undo, remote edits).
    pub fn sanitize(&mut self, sk: &Sketch) {
        self.picks.retain(|p| sk.entities.contains_key(p));
        if self.picks.is_empty() {
            self.hint = None;
        }
    }
}

/// The ribbon icon of a constraint tool.
pub fn icon(tool: ConstraintTool) -> Icon {
    use ConstraintTool::*;
    match tool {
        HorizontalVertical => Icon::HorizontalVertical,
        Horizontal => Icon::Horizontal,
        Vertical => Icon::Vertical,
        Coincident | PointOnCurve => Icon::Coincident,
        Tangent => Icon::Tangent,
        Equal => Icon::Equal,
        Parallel => Icon::Parallel,
        Perpendicular => Icon::Perpendicular,
        Fix => Icon::Fix,
        Midpoint => Icon::Midpoint,
        Concentric => Icon::Concentric,
        Collinear => Icon::Collinear,
        Symmetry => Icon::Symmetry,
        Curvature => Icon::Curvature,
    }
}

/// The tooltip of a constraint tool's button.
pub fn tooltip(tool: ConstraintTool) -> String {
    format!("{} - takes {}", tool.name(), tool.takes())
}

/// The selected sketch entities, in the order they were selected.
fn selection(app: &CadApp) -> Vec<EntityId> {
    app.session.selection.sketch_entities.clone()
}

/// A button, the menu or the command search asked for `tool`: applied to
/// the selection when the selection is a complete set of picks, else the
/// tool starts (the selection, when it begins the picks well, as its first
/// picks).
pub fn start(app: &mut CadApp, tool: ConstraintTool) {
    let sel = selection(app);
    let judged = app
        .sketch_ref()
        .map(|sk| constraint_tools::evaluate(sk, tool, &sel));
    if !sel.is_empty() && judged.as_ref().is_some_and(Picks::is_done) {
        apply(app, tool, &sel);
        return;
    }
    app.sketch.set_tool(SketchTool::Constraint(tool));
    if !sel.is_empty() {
        if let Some(Picks::More(next)) = judged {
            app.sketch.constrain.picks = sel;
            app.sketch.constrain.hint = Some(next);
        }
        // The tool picks for itself from here on.
        let s = &mut app.session.selection;
        s.sketch_entities.clear();
        s.sketch_constraints.clear();
        app.session.revision += 1;
    }
}

/// The text of a refused command for the status bar.
fn reason(e: &ApiError) -> String {
    let text = match e {
        ApiError::InvalidParam(m) | ApiError::State(m) | ApiError::Failed(m) => m.clone(),
        other => other.to_string(),
    };
    let mut c = text.chars();
    match c.next() {
        Some(first) => first.to_uppercase().chain(c).collect(),
        None => text,
    }
}

/// Applies `tool` to `ents` (a complete set of picks): one `sketch.constrain`
/// command. Fix/UnFix releases the picks when all of them are fixed and
/// fixes the others otherwise. A refusal is said in the status bar; returns
/// whether the constraint went in.
pub fn apply(app: &mut CadApp, tool: ConstraintTool, ents: &[EntityId]) -> bool {
    let ids = |v: &[EntityId]| v.iter().map(|e| e.0).collect::<Vec<u32>>();
    let args = if tool == ConstraintTool::Fix {
        let fixed: Vec<bool> = match app.sketch_ref() {
            Some(sk) => ents
                .iter()
                .map(|e| constraint_tools::is_fixed(sk, *e))
                .collect(),
            None => return false,
        };
        if fixed.iter().all(|f| *f) {
            json!({"kind": "unfix", "entities": ids(ents)})
        } else {
            let free: Vec<EntityId> = ents
                .iter()
                .zip(&fixed)
                .filter(|(_, f)| !**f)
                .map(|(e, _)| *e)
                .collect();
            json!({"kind": "fix", "entities": ids(&free)})
        }
    } else {
        json!({"kind": tool.kind(), "entities": ids(ents), "redundant": "refuse"})
    };
    match app.run("sketch.constrain", args) {
        Ok(_) => true,
        Err(e) => {
            let why = reason(&e);
            app.sketch.say(why);
            false
        }
    }
}

/// One frame of a constraint tool: a click picks what is under the cursor
/// (a point before a curve, as the Select tool picks), `Enter` ends the
/// tool.
pub(super) fn interact(
    app: &mut CadApp,
    ctx: &egui::Context,
    response: &egui::Response,
    tool: ConstraintTool,
) {
    app.sketch.cursor = None;
    let typing = ctx.egui_wants_keyboard_input();
    if !typing && ctx.input(|i| super::key_down(i, egui::Key::Enter)) {
        accept(app);
        return;
    }
    if !response.clicked() {
        return;
    }
    if let Some(e) = app.sketch.hover_point.or(app.sketch.hover_entity) {
        pick(app, tool, e);
    }
}

/// Adds a pick to the tool's picks: refused with the reason, kept with the
/// hint for the next one, or, completing the set, applied. Equal,
/// Concentric and Collinear go on with their first pick; the others start
/// over.
pub fn pick(app: &mut CadApp, tool: ConstraintTool, e: EntityId) {
    let mut picks = app.sketch.constrain.picks.clone();
    picks.push(e);
    let Some(judged) = app
        .sketch_ref()
        .map(|sk| constraint_tools::evaluate(sk, tool, &picks))
    else {
        return;
    };
    match judged {
        Picks::Refused(why) => app.sketch.say(why),
        Picks::More(next) => {
            app.sketch.constrain.picks = picks;
            app.sketch.constrain.hint = Some(next);
        }
        Picks::Done { .. } => {
            apply(app, tool, &picks);
            app.sketch.constrain.clear();
            if tool.keeps_reference() {
                let reference = picks[0];
                let next = app
                    .sketch_ref()
                    .map(|sk| constraint_tools::evaluate(sk, tool, &[reference]));
                if let Some(Picks::More(next)) = next {
                    app.sketch.constrain.picks = vec![reference];
                    app.sketch.constrain.hint = Some(next);
                }
            }
        }
    }
}

/// `Enter` or the menu's OK: the tool ends (spec 2.1: "Enter ends the
/// tool"); picks in progress go with it.
pub(super) fn accept(app: &mut CadApp) {
    app.sketch.set_tool(SketchTool::Select);
}

/// The tool's icon next to the cursor (the icon follows the cursor).
pub(super) fn draw_cursor(app: &CadApp, painter: &egui::Painter, cursor: Option<Pos2>) {
    let (SketchTool::Constraint(tool), Some(at)) = (app.sketch.tool, cursor) else {
        return;
    };
    let r = Rect::from_center_size(at + vec2(18.0, 18.0), vec2(20.0, 20.0));
    painter.rect_filled(
        r.expand(2.0),
        4.0,
        Color32::from_rgba_unmultiplied(24, 28, 34, 210),
    );
    icons::paint(painter, r, icon(tool), Color32::from_rgb(175, 205, 250));
}

/// The point-to-point coincidences of the selected points (the Delete
/// Coincident, which separates them: 4.11, 5.4).
pub fn selected_coincidences(app: &CadApp) -> Vec<cad_sketch::ConstraintId> {
    let Some(sk) = app.sketch_ref() else {
        return Vec::new();
    };
    let sel = &app.session.selection.sketch_entities;
    sk.constraints
        .iter()
        .filter(|(_, c)| {
            matches!(c.kind, ConstraintKind::Coincident(a, b)
                if sel.contains(&a) || sel.contains(&b))
        })
        .map(|(id, _)| *id)
        .collect()
}

/// Delete Coincident: removes the point-to-point coincidences of the
/// selected points (one `sketch.delete` command), so they can separate.
pub fn delete_coincident(app: &mut CadApp) {
    let ids: Vec<u32> = selected_coincidences(app).iter().map(|c| c.0).collect();
    if ids.is_empty() {
        app.sketch
            .say("The selected points have no coincidence to delete");
        return;
    }
    if let Err(e) = app.run("sketch.delete", json!({"constraints": ids})) {
        app.sketch.say(reason(&e));
    }
}

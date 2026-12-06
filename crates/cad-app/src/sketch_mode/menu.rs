//! The right-click menu of sketch mode: the marking menu as an ordinary
//! context menu. It opens on a right-click anywhere in the viewport (a
//! right-drag still orbits) with the Select tool and with a tool active.
//!
//! The menu is a plain list of [`MenuEntry`] built from the state of the
//! sketch ([`entries`]); [`show`] draws it and [`apply`] runs what was
//! chosen. Keeping them apart lets the tests check what the menu offers in
//! each state without an egui pass.

use super::SketchTool;
use crate::app::CadApp;
use cad_sketch::constraint_tools::{self, ConstraintTool};

/// What a menu entry does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    /// Start the tool used last again.
    Repeat(SketchTool),
    /// Finish what the tool is doing (Enter).
    Ok,
    /// Cancel what the tool is doing (Esc).
    Cancel,
    /// Start a tool.
    Tool(SketchTool),
    /// Apply a constraint tool to the selection (Fix/UnFix fixes or
    /// releases it).
    Constrain(ConstraintTool),
    /// Delete Coincident: let the selected points separate.
    DeleteCoincident,
    /// Switch the selection (or new geometry) between normal and
    /// construction.
    ToggleConstruction,
    /// Switch the selected lines (or new lines) between normal and
    /// centerline.
    ToggleCenterline,
    /// Cut the selection to the clipboard.
    Cut,
    /// Copy the selection to the clipboard.
    Copy,
    /// Paste the clipboard where the menu was opened.
    Paste,
    /// Delete the selection.
    Delete,
    /// Look at the sketch plane.
    LookAt,
    /// Finish the sketch.
    Finish,
    /// A dimension entry (see [`super::dimension::menu_entries`]).
    Dimension(super::dimension::DimAction),
    /// Dimension the selection (or the whole sketch) until it is fully
    /// constrained.
    AutoDimension,
    /// Open/Close Spline Curve.
    SplineClose,
    /// Insert Spline Fit Point (or Control Point): the next click places it.
    SplineInsert,
    /// Toggle Curvature Display (the curvature comb).
    SplineCurvature,
    /// Activate/Deactivate Tangent Handle of the selected fit point.
    SplineHandle,
    /// Activate/Deactivate Curvature Handle of the selected fit point.
    SplineCurvatureHandle,
    /// Change Spline Degree of the selected control point spline.
    SplineDegree(usize),
    /// Convert to Control Point Spline / Convert to Fit Point Spline.
    SplineConvert,
    /// Edit Text: the Text dialog on the selected text.
    TextEdit,
    /// Explode Text: the selected text becomes curves.
    TextExplode,
}

/// One line of the menu.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuEntry {
    /// Text.
    pub label: String,
    /// Keyboard shortcut shown at the right.
    pub shortcut: String,
    /// What it does (`None` for headings).
    pub action: Option<MenuAction>,
    /// Can it be chosen?
    pub enabled: bool,
    /// A submenu's entries.
    pub children: Vec<MenuEntry>,
    /// A separator is drawn above the entry.
    pub separator: bool,
}

impl MenuEntry {
    pub(super) fn item(label: impl Into<String>, shortcut: &str, action: MenuAction) -> Self {
        Self {
            label: label.into(),
            shortcut: shortcut.into(),
            action: Some(action),
            enabled: true,
            children: Vec::new(),
            separator: false,
        }
    }

    fn tool(label: &str, tool: SketchTool) -> Self {
        Self::item(label, tool.shortcut(), MenuAction::Tool(tool))
    }

    pub(super) fn submenu(label: &str, children: Vec<MenuEntry>) -> Self {
        Self {
            label: label.into(),
            shortcut: String::new(),
            action: None,
            enabled: true,
            children,
            separator: false,
        }
    }

    fn heading(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            shortcut: String::new(),
            action: None,
            enabled: false,
            children: Vec::new(),
            separator: false,
        }
    }

    fn after_separator(mut self) -> Self {
        self.separator = true;
        self
    }

    fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }

    /// This entry and the entries below it, depth first.
    #[cfg(test)]
    pub fn flatten(&self) -> Vec<&MenuEntry> {
        let mut v = vec![self];
        for c in &self.children {
            v.extend(c.flatten());
        }
        v
    }
}

/// The constraints the selection is a complete set of picks for
/// (with geometry selected, the menu narrows to the constraints that apply,
/// 5.2 and CST-10), in the order of the CONSTRAINTS panel.
pub fn applicable_constraints(app: &CadApp) -> Vec<ConstraintTool> {
    let sel = &app.session.selection.sketch_entities;
    let Some(sk) = app.sketch_ref() else {
        return Vec::new();
    };
    if sel.is_empty() {
        return Vec::new();
    }
    ConstraintTool::PANEL
        .into_iter()
        .filter(|t| constraint_tools::evaluate(sk, *t, sel).is_done())
        .collect()
}

/// What the menu offers now: the last tool again, OK and Cancel while a
/// tool is active, the tools, the constraints that apply to the selection,
/// and the sketch actions.
pub fn entries(app: &CadApp) -> Vec<MenuEntry> {
    let tool = app.sketch.tool;
    let mut v = Vec::new();
    v.push(match app.sketch.last_tool {
        Some(t) => MenuEntry::item(format!("Repeat {}", t.name()), "", MenuAction::Repeat(t)),
        None => MenuEntry::item(
            "Repeat last command",
            "",
            MenuAction::Repeat(SketchTool::Line(Default::default())),
        )
        .disabled(),
    });
    if tool != SketchTool::Select {
        v.push(MenuEntry::item("OK", "Enter", MenuAction::Ok));
        v.push(MenuEntry::item("Cancel", "Esc", MenuAction::Cancel));
    }
    // The placing choices of the Dimension tool, or what a selected
    // dimension offers.
    v.extend(super::dimension::menu_entries(app));
    use super::{ArcMode, CircleMode, LineMode, PolygonMode, RectangleMode, SplineMode};
    use crate::sketch_tools::SlotMode;
    // The tools, create tools first.
    let mut first = true;
    for (label, t) in [
        ("Line", SketchTool::Line(Default::default())),
        ("Rectangle", SketchTool::Rectangle(RectangleMode::default())),
        ("Circle", SketchTool::Circle(CircleMode::default())),
        ("Arc", SketchTool::Arc(ArcMode::default())),
        ("Polygon", SketchTool::Polygon(PolygonMode::default())),
        ("Slot", SketchTool::Slot(SlotMode::default())),
        ("Spline", SketchTool::Spline(Default::default())),
        ("Point", SketchTool::Point),
    ] {
        let e = MenuEntry::tool(label, t);
        v.push(if std::mem::take(&mut first) {
            e.after_separator()
        } else {
            e
        });
    }
    v.push(MenuEntry::tool("Sketch Dimension", SketchTool::Dimension).after_separator());
    v.push(MenuEntry::item(
        "Auto Dimension",
        "",
        MenuAction::AutoDimension,
    ));
    // With geometry selected, Move/Copy is offered for the selection (below)
    // as the marking menu offers it.
    let n = app.session.selection.sketch_entities.len();
    let mut first = true;
    for (label, t) in [
        ("Fillet", SketchTool::Fillet),
        ("Trim", SketchTool::Trim),
        ("Extend", SketchTool::Extend),
        ("Offset", SketchTool::Offset),
        ("Move/Copy", SketchTool::Move),
    ] {
        if t == SketchTool::Move && n > 0 {
            continue;
        }
        let e = MenuEntry::tool(label, t);
        v.push(if std::mem::take(&mut first) {
            e.after_separator()
        } else {
            e
        });
    }
    v.push(MenuEntry::submenu(
        "More tools",
        vec![
            MenuEntry::tool("Midpoint Line", SketchTool::Line(LineMode::Midpoint)),
            MenuEntry::tool(
                "Control Point Spline",
                SketchTool::Spline(SplineMode::ControlPoint),
            ),
            MenuEntry::tool("Ellipse", SketchTool::Ellipse),
            MenuEntry::tool("Conic Curve", SketchTool::Conic),
            MenuEntry::tool("Text", SketchTool::Text),
            MenuEntry::tool("Chamfer", SketchTool::Chamfer),
            MenuEntry::tool("Break", SketchTool::Break),
            MenuEntry::tool("Blend Curve", SketchTool::Blend),
            MenuEntry::tool("Mirror", SketchTool::Mirror),
            MenuEntry::tool("Scale", SketchTool::Scale),
            MenuEntry::tool("Rectangular Pattern", SketchTool::RectangularPattern),
            MenuEntry::tool("Circular Pattern", SketchTool::CircularPattern),
            MenuEntry::tool("Project", SketchTool::Project(super::ProjectMode::Project)),
        ],
    ));
    // Move/Copy of the selection, the constraints that apply to it, and
    // Delete Coincident on points held together.
    if n > 0 {
        v.push(MenuEntry::heading(format!("{n} selected")).after_separator());
        v.push(MenuEntry::tool("Move/Copy", SketchTool::Move));
    }
    v.extend(super::spline_edit::menu_entries(app));
    v.extend(super::text::menu_entries(app));
    v.extend(
        applicable_constraints(app)
            .into_iter()
            .map(|t| MenuEntry::item(t.name(), "", MenuAction::Constrain(t))),
    );
    if !super::constrain::selected_coincidences(app).is_empty() {
        v.push(MenuEntry::item(
            "Delete Coincident",
            "",
            MenuAction::DeleteCoincident,
        ));
    }
    v.push(
        MenuEntry::item("Normal/Construction", "X", MenuAction::ToggleConstruction)
            .after_separator(),
    );
    v.push(MenuEntry::item(
        "Normal/Centerline",
        "",
        MenuAction::ToggleCenterline,
    ));
    // Cut, Copy and Paste (the context menu offers them on the sketch).
    let (can_copy, can_paste) = (app.can_copy(), app.can_paste());
    for (label, shortcut, action, enabled) in [
        ("Cut", "Ctrl+X", MenuAction::Cut, can_copy),
        ("Copy", "Ctrl+C", MenuAction::Copy, can_copy),
        ("Paste", "Ctrl+V", MenuAction::Paste, can_paste),
    ] {
        let mut e = MenuEntry::item(label, shortcut, action);
        e.enabled = enabled;
        v.push(if label == "Cut" {
            e.after_separator()
        } else {
            e
        });
    }
    let can_delete = n > 0 || !app.session.selection.sketch_constraints.is_empty();
    let mut delete = MenuEntry::item("Delete", "Del", MenuAction::Delete);
    delete.enabled = can_delete;
    v.push(delete);
    v.push(MenuEntry::item("Look At", "", MenuAction::LookAt).after_separator());
    v.push(MenuEntry::item("Finish Sketch", "", MenuAction::Finish));
    keys_from_keymap(app, &mut v);
    v
}

/// The tools' keys as the user set them (`crate::keymap`).
fn keys_from_keymap(app: &CadApp, entries: &mut [MenuEntry]) {
    for e in entries {
        if let Some(MenuAction::Tool(t)) = e.action
            && let Some(id) = crate::keymap::id_of(crate::ui::Action::Tool(t))
            && !t.shortcut().is_empty()
        {
            e.shortcut = app.keymap.label(&id);
        }
        keys_from_keymap(app, &mut e.children);
    }
}

fn render(ui: &mut egui::Ui, entries: &[MenuEntry], chosen: &mut Option<MenuAction>) {
    for e in entries {
        if e.separator {
            ui.separator();
        }
        if !e.children.is_empty() {
            ui.menu_button(&e.label, |ui| render(ui, &e.children, chosen));
        } else if e.action.is_none() {
            ui.label(egui::RichText::new(&e.label).weak());
        } else {
            let mut b = egui::Button::new(&e.label);
            if !e.shortcut.is_empty() {
                b = b.shortcut_text(&e.shortcut);
            }
            if ui.add_enabled(e.enabled, b).clicked() {
                *chosen = e.action;
                ui.close();
            }
        }
    }
}

/// Is the list (rows of height `row`, a little more for separators) taller
/// than `room`?
pub fn needs_scroll(entries: &[MenuEntry], row: f32, room: f32) -> bool {
    let needed: f32 = entries
        .iter()
        .map(|e| row + if e.separator { 8.0 } else { 0.0 })
        .sum::<f32>()
        + 16.0;
    needed > room
}

/// Draws the menu and runs the entry that was chosen; returns whether one
/// was. A window too small for the whole list scrolls it (a menu that fits
/// is placed so that it does, which a scroll area would prevent).
pub fn show(app: &mut CadApp, ui: &mut egui::Ui) -> bool {
    ui.set_min_width(190.0);
    let entries = entries(app);
    let mut chosen = None;
    let row = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
    let room = (ui.ctx().content_rect().height() - 24.0).max(120.0);
    if needs_scroll(&entries, row, room) {
        egui::ScrollArea::vertical()
            .max_height(room)
            .show(ui, |ui| render(ui, &entries, &mut chosen));
    } else {
        render(ui, &entries, &mut chosen);
    }
    if let Some(action) = chosen {
        apply(app, action);
        super::clipboard::flush(app, ui.ctx());
    }
    chosen.is_some()
}

/// Runs a menu action.
pub fn apply(app: &mut CadApp, action: MenuAction) {
    match action {
        MenuAction::Repeat(t) | MenuAction::Tool(t) => app.sketch.activate(t),
        MenuAction::Ok => super::accept_tool(app),
        MenuAction::Cancel => app.escape(),
        MenuAction::Constrain(tool) => {
            let sel = app.session.selection.sketch_entities.clone();
            super::constrain::apply(app, tool, &sel);
        }
        MenuAction::DeleteCoincident => super::constrain::delete_coincident(app),
        MenuAction::ToggleConstruction => app.sketch_toggle_construction(),
        MenuAction::ToggleCenterline => app.sketch_toggle_centerline(),
        MenuAction::Cut => {
            app.sketch_cut();
        }
        MenuAction::Copy => {
            app.sketch_copy();
        }
        MenuAction::Paste => {
            // Where the menu was opened; the menu's own entries are not
            // over the sketch, so the position was noted at the right-click.
            let at = app.sketch.clip.menu_at.take();
            app.sketch_paste(at);
        }
        MenuAction::Delete => app.delete_selection(),
        MenuAction::LookAt => app.look_at_sketch(),
        MenuAction::Finish => crate::dialogs::run_named(app, "sketch.finish"),
        MenuAction::Dimension(a) => super::dimension::apply_menu(app, a),
        MenuAction::AutoDimension => crate::sketch_settings::auto_dimension(app),
        MenuAction::SplineClose
        | MenuAction::SplineInsert
        | MenuAction::SplineCurvature
        | MenuAction::SplineHandle
        | MenuAction::SplineCurvatureHandle
        | MenuAction::SplineDegree(_)
        | MenuAction::SplineConvert => super::spline_edit::apply(app, action),
        MenuAction::TextEdit | MenuAction::TextExplode => super::text::apply(app, action),
    }
}

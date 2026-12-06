//! Where the tool-like windows stand, and which one `Esc` closes
//! (`docs/behaviour/design-workspace.md` 10.4).
//!
//! Every window that belongs to a tool or a utility (the tool dialogs,
//! Parameters, Measure, the analyses, Scripts and Add-Ins, the material
//! windows, Configurations, Feature Statistics, Selection Priority and
//! Filters, Motion Study, Edit Form, the command forms, the sketch dialogs,
//! Keyboard Shortcuts) opens at the top right of the viewport, under the
//! view buttons, where command dialogs open: clear of the ribbon,
//! the browser and the timeline. Two or more open at once stand in columns,
//! taken in the order they opened: each goes under the windows of the first
//! column it fits in (the right-hand one first), a gap between them; when
//! none has room it starts a new column to the left. So no window covers
//! another (until the viewport has no room for another column), and a
//! window moves only when one opened before it closes or changes size.
//! They do not move with the mouse, as the tool dialogs never did.
//!
//! `Esc` closes the window opened last, as its Cancel or close button
//! does (a tool dialog takes back what it previewed). A window whose `Esc`
//! belongs to its tool (the sketch dialogs, Insert SVG / DXF) is placed in
//! the column too, but `Esc` then goes to the tool as before. The centred
//! windows (Preferences, Document settings, the confirmations, the library
//! dialogs, Document recovery) stay centred; they count for `Esc` like the
//! others. Menus, the marking menu, tooltips and the command search are not
//! windows of this kind.

use crate::app::CadApp;
use egui::{Id, Pos2, Rect, Vec2};

/// What closes a window on `Esc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    /// The open dialog (`CadApp::dialog`): a tool's waiting or feature
    /// dialog, Parameters, a command form, Keyboard Shortcuts, Rename, and
    /// the centred Preferences, About, confirmations and library dialogs.
    Dialog,
    /// INSPECT > Measure.
    Measure,
    /// An analysis dialog (Zebra, Draft, Section…).
    Analysis,
    /// The Interference results.
    Interference,
    /// Physical Material, Appearance, Manage Materials.
    Materials,
    /// UTILITIES > Scripts and Add-Ins.
    Scripts,
    /// MODIFY > Configurations.
    Configurations,
    /// A feature's Dependencies.
    Dependencies,
    /// INSPECT > Feature Statistics.
    FeatureStats,
    /// SELECT > Selection Priority.
    SelectionPriority,
    /// SELECT > Selection Filters.
    SelectionFilters,
    /// ASSEMBLE > Motion Study.
    MotionStudy,
    /// FORM > Edit Form.
    EditForm,
    /// UTILITY > Document settings (centred).
    DocumentSettings,
    /// Document recovery at start (centred).
    Recovery,
    /// A SIMULATION study's window (Generative Design too).
    Study,
    /// UTILITIES > Render.
    Render,
    /// A window whose tool handles `Esc` itself (the sketch dialogs, Insert
    /// SVG / DXF).
    Tool,
}

/// One window shown last frame (or this one).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Entry {
    slot: Slot,
    /// The egui window's id (its rect gives the room it takes).
    id: Id,
    /// In the column (`false`: centred, it only counts for `Esc`).
    placed: bool,
}

/// The windows on screen, in the order they opened.
#[derive(Clone, Debug, Default)]
pub struct Dock {
    /// Shown last frame, oldest first.
    order: Vec<Entry>,
    /// Shown this frame.
    seen: Vec<Entry>,
}

/// The gap between two windows of the column, and between the column and
/// the viewport's edges.
const GAP: f32 = crate::app::VIEWPORT_MARGIN;

/// The size a window is taken to have before it was first shown.
const NEW: Vec2 = Vec2::new(320.0, 160.0);

impl Dock {
    fn note(&mut self, e: Entry) {
        if !self.seen.iter().any(|s| s.id == e.id) {
            self.seen.push(e);
        }
        if !self.order.iter().any(|s| s.id == e.id) {
            self.order.push(e);
        }
    }

    /// The windows on screen, oldest first.
    #[cfg(test)]
    pub fn slots(&self) -> Vec<Slot> {
        self.order.iter().map(|e| e.slot).collect()
    }
}

/// A column of windows: its right edge, where the next window would go and
/// how wide its widest window is.
struct Column {
    right: f32,
    top: f32,
    width: f32,
}

/// The top right corner of window `id` (closed by `slot`) this frame: under
/// the windows opened before it in the first column it fits, else in a new
/// column to their left. Call it every frame the window is shown, and give
/// the window `.pivot(egui::Align2::RIGHT_TOP).fixed_pos(...)`.
pub fn place(app: &mut CadApp, ctx: &egui::Context, slot: Slot, id: impl Into<Id>) -> Pos2 {
    let id = id.into();
    app.dock.note(Entry {
        slot,
        id,
        placed: true,
    });
    let corner = crate::tool_dialog::dialog_corner(app, ctx);
    let viewport = if app.viewport_rect.is_finite() && app.viewport_rect.is_positive() {
        app.viewport_rect
    } else {
        ctx.content_rect()
    };
    let bottom = viewport.bottom() - GAP;
    let size = |id: Id| -> Vec2 {
        ctx.memory(|m| m.area_rect(id))
            .filter(Rect::is_positive)
            .map_or(NEW, |r| r.size())
    };
    let mut columns = vec![Column {
        right: corner.x,
        top: corner.y,
        width: 0.0,
    }];
    for e in app.dock.order.iter().filter(|e| e.placed) {
        let s = size(e.id);
        let last = columns.len() - 1;
        // The first column it fits: an empty one, or one with room below
        // and as wide (the last, leftmost one may widen).
        let fits = |(i, c): &(usize, &Column)| {
            c.width == 0.0 || c.top + s.y <= bottom && (*i == last || s.x <= c.width)
        };
        let k = match columns.iter().enumerate().find(fits) {
            Some((k, _)) => k,
            None => {
                let c = &columns[last];
                let right = c.right - c.width - GAP;
                if right - s.x >= viewport.left() + GAP {
                    columns.push(Column {
                        right,
                        top: corner.y,
                        width: 0.0,
                    });
                    last + 1
                } else {
                    // No room for another column: under the one with the
                    // most room left.
                    (0..columns.len())
                        .min_by(|a, b| columns[*a].top.total_cmp(&columns[*b].top))
                        .unwrap_or(0)
                }
            }
        };
        let c = &mut columns[k];
        let at = egui::pos2(c.right, c.top);
        if e.id == id {
            return at;
        }
        c.top += s.y + GAP;
        c.width = c.width.max(s.x);
    }
    corner
}

/// A centred window that `Esc` closes like the others (it stays where it
/// is).
pub fn track(app: &mut CadApp, slot: Slot, id: impl Into<Id>) {
    app.dock.note(Entry {
        slot,
        id: id.into(),
        placed: false,
    });
}

/// The end of a frame: the windows not shown in it are gone.
pub fn end_frame(app: &mut CadApp) {
    let dock = &mut app.dock;
    let seen = std::mem::take(&mut dock.seen);
    dock.order.retain(|e| seen.iter().any(|s| s.id == e.id));
}

/// What `Esc` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Esc {
    /// It closed the window opened last.
    Closed,
    /// The window opened last belongs to a tool, which takes the `Esc`.
    Tool,
    /// No window of the dock is on screen.
    Nothing,
}

/// `Esc`: closes the window opened last, as its Cancel or close button
/// does.
pub fn escape(app: &mut CadApp) -> Esc {
    while let Some(e) = app.dock.order.last().copied() {
        match close(app, e.slot) {
            Closing::Closed => {
                app.dock.order.pop();
                return Esc::Closed;
            }
            Closing::Stays => return Esc::Closed,
            Closing::Tool => return Esc::Tool,
            // Already gone (closed this frame some other way).
            Closing::Gone => {
                app.dock.order.pop();
            }
        }
    }
    Esc::Nothing
}

/// What [`close`] did.
enum Closing {
    /// The window closed.
    Closed,
    /// Something inside it ended; the window stays (Draft's pull-direction
    /// pick).
    Stays,
    /// It belongs to a tool, which takes the `Esc`.
    Tool,
    /// There was no such window any more.
    Gone,
}

/// Closes the window of `slot` as its Cancel or close button does.
fn close(app: &mut CadApp, slot: Slot) -> Closing {
    let closed = |done: bool| {
        if done { Closing::Closed } else { Closing::Gone }
    };
    match slot {
        Slot::Dialog => {
            if app.dialog.is_some() && app.plane_pick == Some(crate::app::PlanePick::DraftPull) {
                // Draft's pull-direction pick ends first; the dialog stays.
                app.plane_pick = None;
                app.hover_plane = None;
                app.reset_status();
                return Closing::Stays;
            }
            match app.dialog.take() {
                Some(d) => {
                    d.cancel(app);
                    Closing::Closed
                }
                None => Closing::Gone,
            }
        }
        Slot::Measure => {
            let open = app.measure.take().is_some();
            if open {
                app.reset_status();
            }
            closed(open)
        }
        Slot::Analysis => match app.analysis_dialog.take() {
            Some(d) => {
                crate::analysis_ui::cancel(app, &d);
                Closing::Closed
            }
            None => Closing::Gone,
        },
        Slot::Interference => closed(app.interference.take().is_some()),
        Slot::Materials => closed(app.material_window.take().is_some()),
        Slot::Scripts => closed(app.script_window.take().is_some()),
        Slot::Configurations => closed(app.config_window.take().is_some()),
        Slot::Dependencies => closed(app.dependencies_of.take().is_some()),
        Slot::FeatureStats => closed(std::mem::take(&mut app.show_feature_stats)),
        Slot::SelectionPriority => closed(std::mem::take(&mut app.model_select.show_priority)),
        Slot::SelectionFilters => closed(std::mem::take(&mut app.model_select.show_filters)),
        Slot::MotionStudy => match app.motion_study.take() {
            Some(mut st) => {
                crate::assemble_ui::close_study(app, &mut st);
                Closing::Closed
            }
            None => Closing::Gone,
        },
        Slot::EditForm => closed(app.edit_form.take().is_some()),
        Slot::DocumentSettings => closed(crate::document_settings::close(app)),
        Slot::Recovery => closed(std::mem::take(&mut app.autosave.dialog_open)),
        Slot::Study => match app.sim_dialog.take() {
            // As its ×: a running study is cancelled.
            Some(mut d) => {
                crate::sim_ui::job::cancel(&mut d);
                app.reset_status();
                Closing::Closed
            }
            None => Closing::Gone,
        },
        Slot::Render => {
            let open = app.render_window.is_some();
            crate::render_ui::close(app);
            closed(open)
        }
        Slot::Tool => Closing::Tool,
    }
}

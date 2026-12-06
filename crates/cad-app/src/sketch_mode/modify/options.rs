//! The settings of the modify tools that are not value boxes: the chamfer
//! type, the offset's chain selection and the continuity of Blend Curve
//! (Tangent G1 or Curvature G2). They are the FEATURE OPTIONS of
//! the sketch palette ([`palette_options`]); while the palette is hidden the
//! viewport carries a small strip with the same controls ([`tool_strip`]).
//! (Move/Copy keeps its Move Type and Create Copy in its own dialog.)

use super::ChamferKind;
use crate::app::CadApp;
use crate::icons::Icon;
use crate::sketch_tools::SketchTool;
use crate::ui::{MenuRow, mark, row_tip};
use egui::{Align2, Id, RichText, Ui, vec2};

/// Where the controls are drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// A row of buttons (the strip over the viewport).
    Strip,
    /// A list of rows (the sketch palette).
    Palette,
}

/// One choice among several settings of a tool: a button in the strip, a row
/// of the palette. Returns whether it was clicked.
fn choice(
    ui: &mut Ui,
    place: Place,
    icon: Icon,
    label: &'static str,
    tip: &'static str,
    selected: bool,
) -> bool {
    match place {
        Place::Strip => {
            let b = egui::Button::new(RichText::new(label).size(12.0))
                .selected(selected)
                .min_size(vec2(0.0, 22.0));
            ui.add(b).on_hover_text(tip).clicked()
        }
        Place::Palette => {
            let r = MenuRow {
                icon: Some(icon),
                text: label,
                note: None,
                shortcut: "",
                enabled: true,
                checked: selected,
                submenu: false,
                full_width: true,
            }
            .show(ui, Id::new(("palette_option", label)));
            let r = row_tip(r, tip);
            mark(ui, ("palette", label), r.rect);
            r.clicked()
        }
    }
}

/// A switch of a tool: a checkbox in either place.
fn switch(ui: &mut Ui, value: &mut bool, label: &'static str, tip: &'static str) {
    let r = ui.checkbox(value, label).on_hover_text(tip);
    mark(ui, ("palette", label), r.rect);
}

/// The controls of the active tool's settings. Returns whether the tool has
/// any.
fn controls(ui: &mut Ui, app: &mut CadApp, place: Place) -> bool {
    if !app.sketch.tool.has_options() {
        return false;
    }
    match app.sketch.tool {
        SketchTool::Chamfer => {
            for kind in ChamferKind::ALL {
                let tip = match kind {
                    ChamferKind::EqualDistance => "Both sides cut back by the same distance",
                    ChamferKind::TwoDistances => "Each side cut back by its own distance",
                    ChamferKind::DistanceAngle => {
                        "A distance on the first line and the angle of the cut"
                    }
                };
                let current = app.sketch.modify.opts.chamfer == kind;
                if choice(ui, place, Icon::Chamfer, kind.label(), tip, current) {
                    app.sketch.modify.opts.chamfer = kind;
                }
            }
            true
        }
        SketchTool::Offset => {
            switch(
                ui,
                &mut app.sketch.modify.opts.offset_chain,
                "Chain selection",
                "Offset the curves connected to the picked one too",
            );
            true
        }
        SketchTool::Blend => {
            use cad_sketch::modify::Continuity;
            for (kind, label, tip) in [
                (
                    Continuity::Tangent,
                    "Tangent Blend Curve (G1)",
                    "A cubic tangent to both curves",
                ),
                (
                    Continuity::Curvature,
                    "Curvature Blend Curve (G2)",
                    "A quintic with the curvature of both curves where it meets them",
                ),
            ] {
                let current = app.sketch.modify.opts.blend == kind;
                if choice(ui, place, Icon::Blend, label, tip, current) {
                    app.sketch.modify.opts.blend = kind;
                }
            }
            true
        }
        _ => false,
    }
}

/// The settings of the active tool as the FEATURE OPTIONS of the sketch
/// palette.
pub fn palette_options(ui: &mut Ui, app: &mut CadApp) {
    controls(ui, app, Place::Palette);
}

/// A strip with the same controls at the top of the viewport, for when the
/// sketch palette is hidden.
pub fn tool_strip(app: &mut CadApp, ctx: &egui::Context, rect: egui::Rect) {
    let tool = app.sketch.tool;
    if crate::sketch_settings::palette_open(app, ctx) || !tool.has_options() {
        return;
    }
    egui::Area::new(Id::new("sketch_tool_strip"))
        .order(egui::Order::Foreground)
        .pivot(Align2::CENTER_TOP)
        .fixed_pos(rect.center_top() + vec2(0.0, 8.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tool.name()).strong());
                    controls(ui, app, Place::Strip);
                });
            });
        });
}

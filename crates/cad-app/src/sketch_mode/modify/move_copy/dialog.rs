//! The Move/Copy dialog: the fields in the specified order (Move Object,
//! Selection, Move Type, the values of the type, Set Pivot, Create Copy, OK
//! and Cancel), docked beside the sketch palette like the other sketch
//! dialogs.

use super::{Arm, MoveDialog, Quantity, cancel, commit, quantities, release_boxes};
use crate::app::CadApp;
use crate::sketch_mode::modify::MoveMode;
use crate::sketch_tools::{
    FieldError, FieldUnit, SketchTool, inline_definition, parse_field_with_settings,
};
use cad_math::Vec2;
use cad_sketch::modify::TransformStatus;
use egui::{Color32, ComboBox, Grid, Rect, RichText, TextEdit};

/// A Move Type was chosen: Point to Point starts from its picks, and the
/// geometry the picks moved stays where it is for the other types.
fn set_type(app: &mut CadApp, d: &mut MoveDialog, to: MoveMode) {
    let from = app.sketch.modify.opts.move_mode;
    if from == to {
        return;
    }
    if from == MoveMode::PointToPoint {
        if let (Some(a), Some(b)) = (d.from, d.to.or(d.to_live)) {
            d.delta = b - a;
            d.angle = 0.0;
        }
        d.from = None;
        d.to = None;
        d.to_live = None;
    }
    if to == MoveMode::PointToPoint {
        d.delta = Vec2::ZERO;
        d.angle = 0.0;
        d.pivot_undo = None;
        d.arm = if d.entities.is_empty() {
            Arm::Selection
        } else {
            Arm::Origin
        };
    } else if matches!(d.arm, Arm::Origin | Arm::Target) {
        d.arm = Arm::Selection;
    }
    d.drag = None;
    app.sketch.modify.opts.move_mode = to;
    app.sketch.boxes.clear();
}

/// What the dialog's buttons asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    Arm(Arm),
    ClearSelection,
    Type(MoveMode),
    SetPivot,
    PivotDone,
    PivotCancel,
    Ok,
    Cancel,
}

/// Shows the open dialog and applies what was done in it.
pub(in crate::sketch_mode::modify) fn show_dialog(app: &mut CadApp, ctx: &egui::Context) {
    if app.sketch.tool != SketchTool::Move || app.session.active_sketch.is_none() {
        return;
    }
    let Some(mut d) = app.sketch.modify.mover.take() else {
        return;
    };
    let mode = app.sketch.modify.opts.move_mode;
    let mut copy = app.sketch.modify.opts.copy;
    let count = d.entities.len();
    let mut asks: Vec<Ask> = Vec::new();
    let mut edited: Vec<Quantity> = Vec::new();
    let mark =
        |ui: &egui::Ui, name: &'static str, r: Rect| crate::ui::mark(ui, ("move_dialog", name), r);
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Tool, "sketch_move_dialog");
    egui::Window::new("Move/Copy")
        .id(egui::Id::new("sketch_move_dialog"))
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .default_width(270.0)
        .show(ctx, |ui| {
            Grid::new("sketch_move_fields")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Move Object");
                    ui.add_enabled(false, egui::Button::new("Sketch Objects"))
                        .on_disabled_hover_text("In a sketch Move/Copy moves sketch geometry");
                    ui.end_row();
                    ui.label("Selection");
                    ui.horizontal(|ui| {
                        let text = match count {
                            0 => "Select".to_string(),
                            n => format!("{n} selected"),
                        };
                        let r = ui
                            .selectable_label(d.arm == Arm::Selection, text)
                            .on_hover_text(
                                "Click curves and points in the sketch to add or remove them",
                            );
                        mark(ui, "Selection", r.rect);
                        if r.clicked() {
                            asks.push(Ask::Arm(Arm::Selection));
                        }
                        if count > 0
                            && ui
                                .small_button("\u{d7}")
                                .on_hover_text("Clear the selection")
                                .clicked()
                        {
                            asks.push(Ask::ClearSelection);
                        }
                    });
                    ui.end_row();
                    ui.label("Move Type");
                    let mut chosen = mode;
                    let r = ComboBox::from_id_salt("sketch_move_type")
                        .selected_text(mode.label())
                        .show_ui(ui, |ui| {
                            for t in MoveMode::ALL {
                                let r = ui.selectable_value(&mut chosen, t, t.label());
                                mark(ui, t.label(), r.rect);
                            }
                        });
                    mark(ui, "Move Type", r.response.rect);
                    if chosen != mode {
                        asks.push(Ask::Type(chosen));
                    }
                    ui.end_row();
                    for q in quantities(mode) {
                        value_row(ui, &mut d, *q, &mut edited, app.session.document.settings());
                    }
                    if mode == MoveMode::PointToPoint {
                        for (name, arm, at) in [
                            ("Origin Point", Arm::Origin, d.from),
                            ("Target Point", Arm::Target, d.to),
                        ] {
                            ui.label(name);
                            let text = match at {
                                Some(p) => format!("{:.3}, {:.3}", p.x, p.y),
                                None => "Select".to_string(),
                            };
                            let r = ui
                                .selectable_label(d.arm == arm, text)
                                .on_hover_text("Click, then click the point in the sketch");
                            mark(ui, name, r.rect);
                            if r.clicked() {
                                asks.push(Ask::Arm(arm));
                            }
                            ui.end_row();
                        }
                    } else {
                        ui.label("Set Pivot");
                        ui.horizontal(|ui| {
                            if d.arm == Arm::Pivot {
                                let done = ui
                                    .button("Done")
                                    .on_hover_text("Keep the manipulator where it is (Enter)");
                                mark(ui, "Done", done.rect);
                                if done.clicked() {
                                    asks.push(Ask::PivotDone);
                                }
                                let back = ui
                                    .button("Cancel")
                                    .on_hover_text("Put the manipulator back (Esc)");
                                mark(ui, "Pivot Cancel", back.rect);
                                if back.clicked() {
                                    asks.push(Ask::PivotCancel);
                                }
                            } else {
                                let r = ui
                                    .add_enabled(count > 0, egui::Button::new("Set Pivot"))
                                    .on_hover_text(
                                        "Click a point to move the manipulator there; the \
                                         geometry stays",
                                    );
                                mark(ui, "Set Pivot", r.rect);
                                if r.clicked() {
                                    asks.push(Ask::SetPivot);
                                }
                            }
                        });
                        ui.end_row();
                    }
                    ui.label("Create Copy");
                    let r = ui
                        .checkbox(&mut copy, "")
                        .on_hover_text("Move copies and leave the originals where they are");
                    mark(ui, "Create Copy", r.rect);
                    ui.end_row();
                });
            let red = Color32::from_rgb(255, 120, 100);
            for e in d.text_errors.iter().flatten() {
                ui.colored_label(red, e.as_str());
            }
            if let Some(e) = &d.error {
                ui.colored_label(red, e.as_str());
            }
            if let Some(o) = &d.outcome
                && o.status == TransformStatus::Partial
            {
                ui.label(
                    RichText::new("The constraints hold part of the selection back")
                        .color(Color32::from_rgb(255, 200, 100)),
                );
            }
            if let Some(o) = &d.outcome {
                for n in &o.notes {
                    ui.label(RichText::new(n).weak().small());
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                let ok = ui.button("OK");
                mark(ui, "OK", ok.rect);
                if ok.clicked() {
                    asks.push(Ask::Ok);
                }
                let cancel = ui.button("Cancel");
                mark(ui, "Cancel", cancel.rect);
                if cancel.clicked() {
                    asks.push(Ask::Cancel);
                }
                ui.label(RichText::new("live preview").weak().small());
            });
        });
    app.sketch.modify.opts.copy = copy;
    // Typed values apply at once; the box on the canvas follows them.
    let params = app.session.document.parameters();
    let mut released = Vec::new();
    for q in edited {
        let i = q.index();
        let text = d.texts[i].clone();
        let parsed = if q == Quantity::Angle && inline_definition(&text).is_some() {
            Err(FieldError::Invalid(
                "this value cannot define a parameter".into(),
            ))
        } else {
            parse_field_with_settings(q.field(), &text, params, app.session.document.settings())
        };
        match parsed {
            Ok(v) => {
                d.set(q, v);
                d.text_errors[i] = None;
                released.push(q);
            }
            Err(FieldError::Empty) => d.text_errors[i] = None,
            Err(FieldError::Invalid(m)) => d.text_errors[i] = Some(format!("{}: {m}", q.label())),
        }
    }
    release_boxes(app, &released);
    for ask in asks {
        match ask {
            Ask::Arm(Arm::Target) if d.from.is_none() => d.arm = Arm::Origin,
            Ask::Arm(arm) => {
                if d.arm == Arm::Pivot {
                    d.pivot_done();
                }
                d.arm = arm;
            }
            Ask::ClearSelection => {
                app.session.selection.sketch_entities.clear();
                app.session.selection.sketch_constraints.clear();
                app.session.revision += 1;
            }
            Ask::Type(t) => set_type(app, &mut d, t),
            Ask::SetPivot => d.begin_pivot(),
            Ask::PivotDone => d.pivot_done(),
            Ask::PivotCancel => d.pivot_cancel(),
            Ask::Ok => {
                if commit(app, &mut d) {
                    return;
                }
            }
            Ask::Cancel => {
                cancel(app, &mut d);
                return;
            }
        }
    }
    app.sketch.modify.mover = Some(d);
}

/// One value of the dialog: its label, the text (the value while the field
/// is not being edited) and the unit.
fn value_row(
    ui: &mut egui::Ui,
    d: &mut MoveDialog,
    q: Quantity,
    edited: &mut Vec<Quantity>,
    settings: cad_doc::DocumentSettings,
) {
    let i = q.index();
    ui.label(q.label());
    ui.horizontal(|ui| {
        let id = egui::Id::new(("sketch_move_value", i));
        let focused = ui.memory(|m| m.has_focus(id));
        let unit = match q.field().unit() {
            FieldUnit::Angle => FieldUnit::Angle,
            _ => FieldUnit::Length,
        };
        if !focused {
            d.texts[i] = crate::document_settings::edit_value(
                settings,
                if unit == FieldUnit::Angle {
                    cad_doc::Value::deg(d.get(q))
                } else {
                    cad_doc::Value::mm(d.get(q))
                },
            );
            d.text_errors[i] = None;
        }
        let r = ui.add(
            TextEdit::singleline(&mut d.texts[i])
                .id(id)
                .desired_width(90.0),
        );
        crate::ui::mark(ui, ("move_dialog", q.label()), r.rect);
        if r.changed() {
            edited.push(q);
        }
        ui.label(
            RichText::new(match unit {
                FieldUnit::Angle => settings.angle_unit.symbol(),
                _ => settings.length_unit.symbol(),
            })
            .weak(),
        );
    });
    ui.end_row();
}

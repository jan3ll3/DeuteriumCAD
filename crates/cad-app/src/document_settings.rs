//! Native document settings; all changes go through the shared command API.

use crate::app::CadApp;
use cad_doc::{AngleUnit, DocumentSettings, LengthUnit, Unit};
use serde_json::json;

#[derive(Default)]
pub struct Panel {
    open: bool,
    draft: DocumentSettings,
    grid: String,
    snap: String,
    error: Option<String>,
}

/// Closes the window as Cancel does (Esc, `crate::dock`); false when it was
/// not open.
pub fn close(app: &mut CadApp) -> bool {
    std::mem::take(&mut app.document_settings.open)
}

pub fn open(app: &mut CadApp) {
    let settings = app.session.document.settings();
    app.document_settings = Panel {
        open: true,
        draft: settings,
        grid: settings
            .grid_spacing_mm
            .map_or_else(String::new, |v| format!("{v}mm")),
        snap: settings
            .snap_increment_mm
            .map_or_else(String::new, |v| format!("{v}mm")),
        error: None,
    };
}

fn spacing(text: &str, settings: DocumentSettings) -> Result<Option<f64>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    settings
        .parse_input(text, Unit::Length, &|_| None)
        .map(|v| Some(v.value))
        .map_err(|e| e.to_string())
}

/// Editors retain full numerical precision; display precision belongs to
/// labels. The value is shown in document units when that is exact, and
/// otherwise with its own unit (`10mm` in an inch document), so confirming
/// an editor never moves what it holds.
pub fn edit_value(settings: DocumentSettings, value: cad_doc::Value) -> String {
    let magnitude = settings.display_value(value);
    let rounded = magnitude.round();
    let magnitude = if (magnitude - rounded).abs() <= 4.0 * f64::EPSILON * magnitude.abs() {
        rounded
    } else {
        magnitude
    };
    if settings == DocumentSettings::default() {
        return magnitude.to_string();
    }
    let factor = match value.unit {
        Unit::Length => settings.length_unit.millimeters(),
        Unit::Angle => settings.angle_unit.radians(),
        Unit::None => 1.0,
    };
    if value.unit == Unit::None || magnitude * factor == value.value {
        format!("{}{}", magnitude, settings.symbol(value.unit))
    } else if value.unit == Unit::Angle {
        format!("{}deg", degrees(value.value))
    } else {
        format!("{}mm", value.value)
    }
}

/// Remove conversion noise at integer degrees without rounding other angles.
pub fn degrees(radians: f64) -> f64 {
    let degrees = radians.to_degrees();
    let integer = degrees.round();
    if (degrees - integer).abs() <= 4.0 * f64::EPSILON * degrees.abs() {
        integer
    } else {
        degrees
    }
}

/// A physical numeric editor stores canonical mm/degrees and accepts every suffix.
pub fn number_editor(
    ui: &mut egui::Ui,
    value: &mut f64,
    unit: Unit,
    settings: DocumentSettings,
    speed: f64,
) -> egui::Response {
    ui.add(
        egui::DragValue::new(value)
            .speed(speed)
            .custom_parser(move |text| {
                settings.parse_input(text, unit, &|_| None).ok().map(|v| {
                    if unit == Unit::Angle {
                        degrees(v.value)
                    } else {
                        v.value
                    }
                })
            })
            .custom_formatter(move |value, _| {
                let text = edit_value(
                    settings,
                    cad_doc::Value {
                        value: if unit == Unit::Angle {
                            value.to_radians()
                        } else {
                            value
                        },
                        unit,
                    },
                );
                if settings == DocumentSettings::default() {
                    format!("{text} {}", settings.symbol(unit))
                } else {
                    text
                }
            }),
    )
}

/// Show a stored expression without reinterpreting a legacy bare value in new units.
pub fn stored_expression(text: &str, unit: Unit, doc: &cad_doc::Document) -> String {
    // A bare stored number is millimetres or degrees (the commands' canonical
    // units): the editor shows it in the document's units.
    if unit != Unit::None
        && let Ok(v) = text.trim().parse::<f64>()
    {
        let value = if unit == Unit::Angle {
            cad_doc::Value::deg(v)
        } else {
            cad_doc::Value::mm(v)
        };
        return edit_value(doc.settings(), value);
    }
    let env = cad_doc::expr::map_env(doc.parameter_values());
    if let Ok(value) = cad_doc::eval_expr(text, &env)
        && value.unit == Unit::None
        && unit != Unit::None
    {
        DocumentSettings::default()
            .input_expression(text, unit, &env)
            .unwrap_or_else(|_| text.to_string())
    } else {
        text.to_string()
    }
}

pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    if !app.document_settings.open {
        return;
    }
    let mut panel = std::mem::take(&mut app.document_settings);
    let mut open = panel.open;
    let mut apply = false;
    let mut cancel = false;
    // Centred; Esc closes it as Cancel does (`crate::dock`).
    crate::dock::track(
        app,
        crate::dock::Slot::DocumentSettings,
        "document_settings",
    );
    egui::Window::new("Document settings")
        .id(egui::Id::new("document_settings"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(420.0)
        .default_pos(ctx.content_rect().center() - egui::vec2(220.0, 230.0))
        .show(ctx, |ui| {
            ui.heading("Units & precision");
            ui.label("These defaults belong to this document and travel with saved copies.");
            ui.add_space(12.0);
            egui::Grid::new("document_units_fields")
                .num_columns(2)
                .spacing([24.0, 12.0])
                .show(ui, |ui| {
                    ui.label("Length unit");
                    egui::ComboBox::from_id_salt("document_length_unit")
                        .selected_text(panel.draft.length_unit.symbol())
                        .show_ui(ui, |ui| {
                            for unit in LengthUnit::ALL {
                                ui.selectable_value(
                                    &mut panel.draft.length_unit,
                                    unit,
                                    unit.symbol(),
                                );
                            }
                        });
                    ui.end_row();
                    ui.label("Angle unit");
                    egui::ComboBox::from_id_salt("document_angle_unit")
                        .selected_text(panel.draft.angle_unit.symbol())
                        .show_ui(ui, |ui| {
                            for unit in AngleUnit::ALL {
                                ui.selectable_value(
                                    &mut panel.draft.angle_unit,
                                    unit,
                                    unit.symbol(),
                                );
                            }
                        });
                    ui.end_row();
                    ui.label("Length decimal places");
                    ui.add(egui::DragValue::new(&mut panel.draft.length_precision).range(0..=9));
                    ui.end_row();
                    ui.label("Angle decimal places");
                    ui.add(egui::DragValue::new(&mut panel.draft.angle_precision).range(0..=9));
                    ui.end_row();
                });
            ui.add_space(14.0);
            ui.separator();
            ui.heading("Grid & snapping");
            egui::Grid::new("document_grid_fields")
                .num_columns(2)
                .spacing([24.0, 12.0])
                .show(ui, |ui| {
                    ui.label("Grid spacing");
                    ui.add(
                        egui::TextEdit::singleline(&mut panel.grid)
                            .hint_text("Automatic")
                            .desired_width(180.0),
                    );
                    ui.end_row();
                    ui.label("Snap increment");
                    ui.add(
                        egui::TextEdit::singleline(&mut panel.snap)
                            .hint_text("Follow grid")
                            .desired_width(180.0),
                    );
                    ui.end_row();
                });
            ui.add_space(12.0);
            ui.label(format!(
                "Bare length values use {}; bare angles use {}.",
                panel.draft.length_unit.symbol(),
                panel.draft.angle_unit.symbol()
            ));
            ui.label("Mix units freely: 1in · 25.4mm · 2 1/2in · 5ft 3in · 90deg");
            ui.weak(
                "Changing units or precision preserves the size and accuracy of existing geometry.",
            );
            if let Some(error) = &panel.error {
                ui.colored_label(egui::Color32::LIGHT_RED, error);
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                apply = ui.button("Apply").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
    if apply {
        let result = spacing(&panel.grid, panel.draft)
            .and_then(|grid| spacing(&panel.snap, panel.draft).map(|snap| (grid, snap)))
            .and_then(|(grid, snap)| {
                panel.draft.grid_spacing_mm = grid;
                panel.draft.snap_increment_mm = snap;
                app.run("document.set_settings", json!({"settings": panel.draft}))
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            });
        match result {
            Ok(()) => open = false,
            Err(error) => panel.error = Some(error),
        }
    }
    panel.open = open && !cancel;
    app.document_settings = panel;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spacing_uses_document_units_and_accepts_explicit_suffixes() {
        let settings = DocumentSettings {
            length_unit: LengthUnit::Inch,
            ..Default::default()
        };
        assert_eq!(spacing("", settings).unwrap(), None);
        assert_eq!(spacing("1", settings).unwrap(), Some(25.4));
        assert_eq!(spacing("10mm", settings).unwrap(), Some(10.0));
        assert!(spacing("90deg", settings).is_err());
    }

    #[test]
    fn legacy_expression_editor_preserves_existing_physical_size() {
        let (_, mut app) = crate::headless::new_app(1.0);
        app.run(
            "document.set_settings",
            json!({"settings": {"length_unit": "in", "angle_unit": "turn"}}),
        )
        .unwrap();
        let expression = stored_expression("10", Unit::Length, &app.session.document);
        assert_eq!(
            cad_doc::eval_expr(&expression, &|_| None).unwrap(),
            cad_doc::Value::mm(10.0)
        );
        let expression = stored_expression("90", Unit::Angle, &app.session.document);
        assert_eq!(
            cad_doc::eval_expr(&expression, &|_| None).unwrap(),
            cad_doc::Value::deg(90.0)
        );
        assert_eq!(
            stored_expression("1in", Unit::Length, &app.session.document),
            "1in"
        );
        // A value the commands stored in millimetres shows in document units
        // when that is exact, else with its own unit, never moving.
        assert_eq!(
            stored_expression("50.8", Unit::Length, &app.session.document),
            "2in"
        );
        for text in ["10", "0.1", "3.3"] {
            let shown = stored_expression(text, Unit::Length, &app.session.document);
            assert_eq!(
                cad_doc::eval_expr(&shown, &|_| None).unwrap(),
                cad_doc::Value::mm(text.parse().unwrap()),
                "{text} -> {shown}"
            );
        }
    }

    #[test]
    fn editing_keeps_precision_even_when_display_rounds_to_whole_units() {
        let settings = DocumentSettings {
            length_unit: LengthUnit::Inch,
            length_precision: 0,
            angle_unit: AngleUnit::Radian,
            angle_precision: 0,
            ..Default::default()
        };
        assert_eq!(settings.format_number(cad_doc::Value::mm(12.7)), "0");
        let text = edit_value(settings, cad_doc::Value::mm(12.7));
        assert_eq!(text, "0.5in");
        assert_eq!(
            settings
                .parse_input(&text, Unit::Length, &|_| None)
                .unwrap(),
            cad_doc::Value::mm(12.7)
        );
        let angle = cad_doc::Value::deg(30.0);
        let text = edit_value(settings, angle);
        assert_eq!(
            settings.parse_input(&text, Unit::Angle, &|_| None).unwrap(),
            angle
        );
    }

    #[test]
    fn preview_units() {
        let (mut harness, mut app) = crate::headless::new_app(1.0);
        app.run("document.set_settings", json!({"settings": {"length_unit": "in", "angle_unit": "rad", "length_precision": 4, "grid_spacing_mm": 6.35, "snap_increment_mm": 3.175}})).unwrap();
        open(&mut app);
        // Let window layout and its opening animation settle before capturing.
        harness.settle(&mut app, 40);
        let image = harness.app_frame(&mut app);
        if let Some(dir) = crate::headless::output_dir() {
            image.save_png(&dir.join("document-settings.png"), 1);
        }
    }
}

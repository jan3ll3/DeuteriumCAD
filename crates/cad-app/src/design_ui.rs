//! Design variants and dependencies in the application: the Configurations
//! window, the Sensors browser folder and the Dependencies window
//! (parents and children of a feature).

use crate::app::CadApp;
use cad_doc::FeatureId;
use serde_json::{Value, json};

/// The Configurations window's state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConfigWindow {
    /// Name for a new configuration.
    pub new_name: String,
    /// Error of the last action.
    pub error: Option<String>,
    /// The value being typed: (configuration, parameter, text). The cells
    /// show the stored values, so the text typed lives here until the cell
    /// is left.
    pub editing: Option<(String, String, String)>,
}

/// The configurations and parameter names (`config.list`).
fn listing(app: &mut CadApp) -> Value {
    cad_api::execute(&mut app.session, "config.list", &json!({})).unwrap_or(Value::Null)
}

/// The window. Returns false when it closes.
pub fn config_window(app: &mut CadApp, ctx: &egui::Context, w: &mut ConfigWindow) -> bool {
    let data = listing(app);
    let params: Vec<String> = data["parameters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().map(str::to_string))
        .collect();
    let active = data["active"].as_str().map(str::to_string);
    let mut open = true;
    let mut act: Option<(String, Value)> = None;
    let corner = crate::dock::place(
        app,
        ctx,
        crate::dock::Slot::Configurations,
        "configurations",
    );
    egui::Window::new("Configurations")
        .id(egui::Id::new("configurations"))
        .open(&mut open)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .default_width(420.0)
        .show(ctx, |ui| {
            ui.label(
                egui::RichText::new(
                    "Named sets of parameter values and suppressed features; activate one to \
                     switch the design.",
                )
                .weak(),
            );
            if params.is_empty() {
                ui.label("Add user parameters (MODIFY > Change Parameters) to vary them.");
            }
            egui::ScrollArea::both().max_height(300.0).show(ui, |ui| {
                egui::Grid::new("config_rows").striped(true).show(ui, |ui| {
                    ui.strong("");
                    ui.strong("Name");
                    for p in &params {
                        ui.strong(p);
                    }
                    ui.strong("Suppressed");
                    ui.end_row();
                    for c in data["configurations"].as_array().into_iter().flatten() {
                        let name = c["name"].as_str().unwrap_or("").to_string();
                        let is_active = active.as_deref() == Some(name.as_str());
                        let r = ui
                            .add_enabled(
                                !is_active,
                                egui::RadioButton::new(is_active, ""),
                            )
                            .on_hover_text("Activate");
                        crate::ui::mark(ui, ("config_activate", name.clone()), r.rect);
                        if r.clicked() {
                            act = Some(("config.activate".into(), json!({"name": name})));
                        }
                        ui.label(&name);
                        for p in &params {
                            let stored = c["parameters"][p].as_str().unwrap_or("").to_string();
                            // The text typed so far, else the stored value
                            // (rebuilt every frame, it would drop each key).
                            let mut v = match &w.editing {
                                Some((n, q, t)) if *n == name && q == p => t.clone(),
                                _ => stored.clone(),
                            };
                            let r = ui.add(egui::TextEdit::singleline(&mut v).desired_width(70.0));
                            crate::ui::mark(ui, ("config_value", name.clone(), p.clone()), r.rect);
                            if r.has_focus() {
                                w.editing = Some((name.clone(), p.clone(), v.clone()));
                            }
                            if r.lost_focus() {
                                w.editing = None;
                                if v.trim() != stored {
                                    act = Some((
                                        "config.set".into(),
                                        json!({"name": name, "parameter": p, "expression": v.trim()}),
                                    ));
                                }
                            }
                        }
                        let sup = c["suppressed"].as_array().map_or(0, |a| a.len());
                        ui.label(format!("{sup}"));
                        if ui.small_button("🗑").on_hover_text("Delete").clicked() {
                            act = Some(("config.delete".into(), json!({"name": name})));
                        }
                        ui.end_row();
                    }
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut w.new_name)
                        .hint_text("name")
                        .desired_width(140.0),
                );
                crate::ui::mark(ui, "config_new_name", r.rect);
                let r = ui
                    .button("New from current")
                    .on_hover_text("The current parameter values and suppressed features");
                crate::ui::mark(ui, "config_new", r.rect);
                if r.clicked() {
                    act = Some(("config.create".into(), json!({"name": w.new_name.trim()})));
                }
            });
            if let Some(e) = &w.error {
                ui.colored_label(egui::Color32::from_rgb(255, 120, 100), e);
            }
        });
    if let Some((cmd, args)) = act {
        match app.run(&cmd, args) {
            Ok(_) => {
                w.error = None;
                if cmd == "config.create" {
                    w.new_name.clear();
                }
            }
            Err(e) => w.error = Some(crate::wording::sentence(&e.to_string())),
        }
    }
    open
}

/// The sensors' values, recomputed when the design changes.
pub fn sensors(app: &mut CadApp) -> Vec<Value> {
    let rev = app.session.revision;
    if let Some((r, v)) = &app.sensor_cache
        && *r == rev
    {
        return v.clone();
    }
    let v: Vec<Value> = cad_api::execute(&mut app.session, "sensor.list", &json!({}))
        .ok()
        .and_then(|r| r["sensors"].as_array().cloned())
        .unwrap_or_default();
    app.sensor_cache = Some((rev, v.clone()));
    v
}

/// The Sensors browser folder: each sensor's value, red when out of its
/// limits.
pub fn sensors_folder(app: &mut CadApp, ui: &mut egui::Ui) {
    let list = sensors(app);
    if list.is_empty() {
        return;
    }
    let alerts = list.iter().filter(|s| s["alert"] == true).count();
    let title = if alerts > 0 {
        format!("Sensors ({}, {alerts} alert)", list.len())
    } else {
        format!("Sensors ({})", list.len())
    };
    egui::CollapsingHeader::new(title)
        .id_salt("browser_sensors")
        .default_open(true)
        .show(ui, |ui| {
            for s in list {
                let name = s["name"].as_str().unwrap_or("").to_string();
                let text = match s["value"].as_f64() {
                    Some(v) => format!("{name}: {v:.3} {}", s["unit"].as_str().unwrap_or("")),
                    None => format!("{name}: (body gone)"),
                };
                let mut rt = egui::RichText::new(text);
                if s["alert"] == true {
                    rt = rt.color(egui::Color32::from_rgb(255, 110, 90));
                }
                let r = ui.label(rt);
                let limits = match (s["min"].as_f64(), s["max"].as_f64()) {
                    (Some(a), Some(b)) => format!("limits {a} to {b}"),
                    (Some(a), None) => format!("at least {a}"),
                    (None, Some(b)) => format!("at most {b}"),
                    (None, None) => "no limits".into(),
                };
                let r = r.on_hover_text(limits);
                r.context_menu(|ui| {
                    if ui.button("Delete sensor").clicked() {
                        let _ = app.run("sensor.delete", json!({"name": name}));
                        ui.close();
                    }
                });
            }
        });
}

/// Runs a ribbon command of these tools; false for others.
pub fn run_named(app: &mut CadApp, name: &str) -> bool {
    // Sensor is a tool dialog: its bodies field and values
    // (`crate::tool_dialog`).
    if name != "sensor.add" {
        return false;
    }
    crate::tool_dialog::start(app, name);
    true
}

/// The Dependencies window: the parents and children of a feature.
pub fn dependencies_window(app: &mut CadApp, ctx: &egui::Context, id: FeatureId) -> bool {
    let data = cad_api::execute(
        &mut app.session,
        "feature.dependencies",
        &json!({"id": id.0}),
    )
    .unwrap_or(Value::Null);
    if data.is_null() {
        return false;
    }
    let name = app
        .session
        .document
        .feature(id)
        .map(|f| f.name.clone())
        .unwrap_or_default();
    let mut open = true;
    let mut select = None;
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Dependencies, "dependencies");
    egui::Window::new(format!("Dependencies of {name}"))
        .id(egui::Id::new("dependencies"))
        .open(&mut open)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .default_width(320.0)
        .show(ctx, |ui| {
            for (key, title) in [
                ("parents", "Parents (what it reads)"),
                ("children", "Children (what reads it)"),
            ] {
                ui.strong(title);
                let rows = data[key].as_array().cloned().unwrap_or_default();
                if rows.is_empty() {
                    ui.label(egui::RichText::new("none").weak());
                }
                for r in rows {
                    ui.horizontal(|ui| {
                        if ui.link(r["name"].as_str().unwrap_or("")).clicked() {
                            select = r["id"].as_u64();
                        }
                        ui.label(egui::RichText::new(r["why"].as_str().unwrap_or("")).weak());
                    });
                }
                ui.add_space(6.0);
            }
        });
    if let Some(f) = select {
        let _ = app.run("select.set", json!({"features": [f]}));
    }
    open
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogs::Dialog;
    use crate::headless::new_app;
    use crate::ui::run_action;
    use crate::ui_design as d;

    #[test]
    fn sensors_from_the_ribbon_and_their_cached_values() {
        let (_h, mut app) = new_app(1.0);
        run_action(&mut app, d::SENSOR.action);
        assert!(app.status.contains("select the body"), "{}", app.status);
        let r = app
            .run(
                "model.box",
                json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
            )
            .unwrap();
        let b = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
        app.session.selection.bodies = vec![b];
        run_action(&mut app, d::SENSOR.action);
        // Its dialog, the body in its field, the quantity a body has.
        match &app.dialog {
            Some(Dialog::Pending(p)) => {
                assert_eq!(p.inputs[0].held, vec![crate::tool_dialog::Item::Body(b)]);
                assert!(
                    p.fields
                        .iter()
                        .any(|(k, _, v)| *k == "quantity" && v == "mass")
                );
            }
            _ => panic!("no Sensor dialog: {}", app.status),
        }
        app.dialog = None;
        app.run("sensor.add", json!({"quantity": "volume", "max": 500}))
            .unwrap();
        let v = sensors(&mut app);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0]["alert"], true);
        // Cached until the design changes.
        assert!(app.sensor_cache.is_some());
    }

    #[test]
    fn the_configurations_window_toggles_from_modify() {
        let (_h, mut app) = new_app(1.0);
        run_action(&mut app, d::CONFIGURATIONS.action);
        assert!(app.config_window.is_some());
        run_action(&mut app, d::CONFIGURATIONS.action);
        assert!(app.config_window.is_none());
    }
}

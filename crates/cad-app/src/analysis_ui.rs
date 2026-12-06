//! The Analysis folder of the browser and the analysis dialogs
//! (`docs/behaviour/solid-modify-construct.md` 3.0): an INSPECT
//! command adds an analysis and opens its dialog; the dialog changes it live
//! (`inspect.analysis_edit`); OK keeps it, Cancel removes a new one or puts
//! an edited one back. Its Bodies field (`crate::tool_dialog`'s contract)
//! starts with the bodies of the selection (a face or an edge standing for
//! its body; none: every visible body); while it is open a click in the
//! viewport adds or removes a body, its × goes back to every body. The
//! folder lists the analyses with their light bulbs; right-click a row for
//! Edit and Delete.

use crate::app::CadApp;
use crate::ui::mark;
use crate::visibility::{Bulb, bulb_button};
use cad_doc::analysis::{Analysis, AnalysisId, AnalysisKind, CurvatureMode, IsoLines};
use egui::RichText;
use serde_json::{Value, json};

/// An open analysis dialog.
#[derive(Clone, Debug)]
pub struct AnalysisDialog {
    /// The analysis edited.
    pub id: AnalysisId,
    /// Made by this dialog (Cancel deletes it), else edited (Cancel puts
    /// `before` back).
    pub new: bool,
    /// The analysis as it was.
    pub before: Analysis,
    /// The latest numbers (`inspect.analysis_edit`'s answer).
    pub summary: Value,
    /// The undo depth before the dialog changed anything: OK folds what it
    /// did into one step, Cancel goes back to it without a trace.
    pub depth: usize,
}

/// Does analysis `a` take bodies (a Bodies field)? The comb takes edges.
fn takes_bodies(a: &Analysis) -> bool {
    !matches!(a.kind, AnalysisKind::CurvatureComb { .. })
}

/// Runs an INSPECT analysis command and opens its dialog: the bodies of the
/// selection (a face or an edge stands for its body) are what it analyses.
pub fn create(app: &mut CadApp, command: &str) {
    crate::dialogs::Dialog::commit_open(app);
    let depth = app.session.document.undo_depth();
    let owners: Vec<String> = app
        .session
        .selection
        .bodies_or_owners()
        .iter()
        .map(|b| cad_api::body_id_to_string(*b))
        .collect();
    let takes_bodies =
        cad_api::find_command(command).is_some_and(|c| c.params.iter().any(|p| p.name == "bodies"));
    let args = if takes_bodies && !owners.is_empty() {
        json!({ "bodies": owners })
    } else {
        json!({})
    };
    // An error is in the status bar (`run` put it there); an analysis whose
    // input the selection did not give opens its tool dialog for it.
    let r = app.run(command, args);
    if r.is_err() && crate::tool_dialog::table::spec(command).is_some() {
        crate::tool_dialog::start(app, command);
        return;
    }
    if let Ok(r) = r {
        let Some(id) = r["analysis"].as_u64().map(|n| AnalysisId(n as u32)) else {
            return;
        };
        if let Some(before) = app.session.document.analysis(id).cloned() {
            app.analysis_dialog = Some(AnalysisDialog {
                id,
                new: true,
                before,
                summary: r,
                depth,
            });
        }
    }
}

/// The analysis a tool dialog made on OK (`inspect.curvature_comb`,
/// `inspect.deviation` from their fields): its dialog opens as if the
/// command had run from the ribbon.
pub fn adopt(app: &mut CadApp, r: &Value) {
    let Some(id) = r["analysis"].as_u64().map(|n| AnalysisId(n as u32)) else {
        return;
    };
    let depth = app.session.document.undo_depth().saturating_sub(1);
    if let Some(before) = app.session.document.analysis(id).cloned() {
        app.analysis_dialog = Some(AnalysisDialog {
            id,
            new: true,
            before,
            summary: r.clone(),
            depth,
        });
    }
}

/// Opens the dialog of an existing analysis (Edit).
pub fn edit(app: &mut CadApp, id: AnalysisId) {
    if let Some(before) = app.session.document.analysis(id).cloned() {
        let depth = app.session.document.undo_depth();
        // The numbers it shows now (an edit with no changes; the dialog's
        // OK or Cancel clears its trace).
        let summary = app
            .run("inspect.analysis_edit", json!({"analysis": id.0}))
            .unwrap_or(Value::Null);
        app.analysis_dialog = Some(AnalysisDialog {
            id,
            new: false,
            before,
            summary,
            depth,
        });
    }
}

/// The Analysis folder of the browser (shown when it holds analyses).
pub fn browser_folder(app: &mut CadApp, ui: &mut egui::Ui) {
    let items: Vec<(AnalysisId, String, &'static str, bool)> = app
        .session
        .document
        .analyses()
        .iter()
        .map(|a| (a.id, a.name.clone(), a.kind.title(), a.visible))
        .collect();
    if items.is_empty() {
        return;
    }
    let id = ui.make_persistent_id(("browser_folder", "Analysis"));
    let state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, true);
    let mut toggle = false;
    let mut header = state.show_header(ui, |ui| {
        let all = Bulb::of_items(items.iter().map(|i| i.3));
        let r = bulb_button(ui, all, true);
        mark(ui, ("bulb", "folder:Analysis"), r.rect);
        if r.on_hover_text("Show or hide all analyses").clicked() {
            let show = all.click_shows();
            for (aid, ..) in &items {
                let _ = app.run(
                    "inspect.analysis_visibility",
                    json!({"analysis": aid.0, "visible": show}),
                );
            }
        }
        let title = ui.add(
            egui::Label::new(RichText::new(format!("Analysis ({})", items.len())).strong())
                .sense(egui::Sense::click()),
        );
        mark(ui, ("folder", "Analysis"), title.rect);
        toggle = title.clicked();
    });
    if toggle {
        header.toggle();
    }
    header.body(|ui| {
        for (aid, name, kind, visible) in items {
            ui.horizontal(|ui| {
                let r = bulb_button(ui, Bulb::shown(visible), true);
                mark(ui, ("bulb", format!("analysis:{name}")), r.rect);
                if r.on_hover_text(if visible { "Hide" } else { "Show" })
                    .clicked()
                {
                    let _ = app.run(
                        "inspect.analysis_visibility",
                        json!({"analysis": aid.0, "visible": !visible}),
                    );
                }
                let text = if visible {
                    RichText::new(&name)
                } else {
                    RichText::new(&name).weak()
                };
                let label = ui
                    .add(egui::Label::new(text).sense(egui::Sense::click()))
                    .on_hover_text(format!("{kind} analysis - double-click to edit"));
                mark(ui, ("row", format!("analysis:{name}")), label.rect);
                if label.double_clicked() {
                    edit(app, aid);
                }
                label.context_menu(|ui| {
                    if ui.button("Edit").clicked() {
                        edit(app, aid);
                        ui.close();
                    }
                    if ui.button("Delete").clicked() {
                        let _ = app.run("inspect.analysis_delete", json!({"analysis": aid.0}));
                        ui.close();
                    }
                });
            });
        }
    });
}

/// A click in the viewport while an analysis dialog is open: the body under
/// the pointer (a face or an edge stands for it) joins its Bodies field, or
/// leaves it when it was there (none left: every visible body).
pub fn click(app: &mut CadApp, hit: Option<crate::pick::Hit>) {
    let Some(h) = hit else {
        return;
    };
    let Some(d) = &app.analysis_dialog else {
        return;
    };
    let id = d.id;
    let Some(a) = app.session.document.analysis(id).cloned() else {
        return;
    };
    if !takes_bodies(&a) {
        return;
    }
    let mut bodies = a.bodies.clone();
    if let Some(i) = bodies.iter().position(|b| *b == h.body) {
        bodies.remove(i);
    } else {
        bodies.push(h.body);
    }
    let ids: Vec<String> = bodies
        .iter()
        .map(|b| cad_api::body_id_to_string(*b))
        .collect();
    if let Ok(r) = app.run(
        "inspect.analysis_edit",
        json!({"analysis": id.0, "bodies": ids}),
    ) && let Some(d) = &mut app.analysis_dialog
    {
        d.summary = r;
    }
    app.status = format!(
        "{}: {}",
        a.name,
        match bodies.len() {
            0 => "every visible body".to_string(),
            1 => app.session.body_name(bodies[0]),
            n => format!("{n} bodies"),
        }
    );
}

/// The bodies the open analysis dialog analyses, for the canvas to draw
/// as its selection.
pub fn held(app: &CadApp) -> Option<Vec<cad_doc::BodyId>> {
    let d = app.analysis_dialog.as_ref()?;
    let a = app.session.document.analysis(d.id)?;
    Some(if takes_bodies(a) {
        a.bodies.clone()
    } else {
        Vec::new()
    })
}

/// Cancels an analysis dialog: a new analysis is gone and an edited one is
/// as it was, with nothing left on the undo stack (it is forgotten, not
/// undone, so a redo cannot bring it back).
pub fn cancel(app: &mut CadApp, d: &AnalysisDialog) {
    app.session.document.rollback_to(d.depth);
    app.session.revision += 1;
    app.status = "Cancelled".into();
}

/// A slider row that sends `key` when it changes.
fn slider(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    suffix: &str,
    changes: &mut Vec<(String, Value)>,
    key: &str,
) {
    ui.label(label);
    if ui
        .add(egui::Slider::new(value, range).suffix(suffix))
        .changed()
    {
        changes.push((key.into(), json!(*value)));
    }
    ui.end_row();
}

fn direction_row(ui: &mut egui::Ui, dir: &[f64; 3], changes: &mut Vec<(String, Value)>, key: &str) {
    ui.label("Direction");
    ui.horizontal(|ui| {
        for (label, d) in [
            ("+Z", [0.0, 0.0, 1.0]),
            ("-Z", [0.0, 0.0, -1.0]),
            ("+X", [1.0, 0.0, 0.0]),
            ("+Y", [0.0, 1.0, 0.0]),
        ] {
            let on = dir.iter().zip(d).all(|(a, b)| (a - b).abs() < 1e-9);
            if ui.selectable_label(on, label).clicked() {
                changes.push((key.into(), json!(d)));
            }
        }
    });
    ui.end_row();
}

/// The dialog's fields for one analysis; returns the arguments to send.
/// `reference`: the name of a Deviation's reference body, as the browser
/// shows it.
fn fields(ui: &mut egui::Ui, a: &Analysis, reference: &str) -> Vec<(String, Value)> {
    let mut changes = Vec::new();
    let opacity_row = |ui: &mut egui::Ui, o: f64, changes: &mut Vec<(String, Value)>| {
        let mut pct = o * 100.0;
        slider(
            ui,
            "Opacity",
            &mut pct,
            0.0..=100.0,
            " %",
            changes,
            "opacity",
        );
    };
    egui::Grid::new("analysis_fields")
        .num_columns(2)
        .spacing([10.0, 6.0])
        .show(ui, |ui| match &a.kind {
            AnalysisKind::Zebra {
                horizontal,
                repeats,
                opacity,
                locked,
            } => {
                ui.label("Direction");
                ui.horizontal(|ui| {
                    for (h, label) in [(false, "Vertical"), (true, "Horizontal")] {
                        if ui.selectable_label(*horizontal == h, label).clicked() {
                            changes.push(("direction".into(), json!(label.to_lowercase())));
                        }
                    }
                });
                ui.end_row();
                ui.label("Repeats");
                let mut n = *repeats as f64;
                if ui.add(egui::Slider::new(&mut n, 1.0..=100.0)).changed() {
                    changes.push(("repeats".into(), json!(n.round() as i64)));
                }
                ui.end_row();
                opacity_row(ui, *opacity, &mut changes);
                ui.label("Lock Stripes");
                let mut l = *locked;
                if ui.checkbox(&mut l, "").changed() {
                    changes.push(("locked".into(), json!(l)));
                }
                ui.end_row();
            }
            AnalysisKind::Draft {
                direction,
                low,
                high,
                opacity,
            } => {
                direction_row(ui, direction, &mut changes, "direction");
                let (mut lo, mut hi) = (*low, *high);
                slider(
                    ui,
                    "Draft Angle (low)",
                    &mut lo,
                    -30.0..=0.0,
                    "°",
                    &mut changes,
                    "low",
                );
                slider(
                    ui,
                    "Draft Angle (high)",
                    &mut hi,
                    0.0..=30.0,
                    "°",
                    &mut changes,
                    "high",
                );
                opacity_row(ui, *opacity, &mut changes);
            }
            AnalysisKind::CurvatureMap {
                mode,
                scale,
                opacity,
            } => {
                ui.label("Type");
                egui::ComboBox::from_id_salt("curvature_type")
                    .selected_text(match mode {
                        CurvatureMode::Gaussian => "Gaussian",
                        CurvatureMode::PrincipalMinimum => "Principal Minimum",
                        CurvatureMode::PrincipalMaximum => "Principal Maximum",
                    })
                    .show_ui(ui, |ui| {
                        for (m, label, arg) in [
                            (CurvatureMode::Gaussian, "Gaussian", "gaussian"),
                            (
                                CurvatureMode::PrincipalMinimum,
                                "Principal Minimum",
                                "principal_minimum",
                            ),
                            (
                                CurvatureMode::PrincipalMaximum,
                                "Principal Maximum",
                                "principal_maximum",
                            ),
                        ] {
                            if ui.selectable_label(*mode == m, label).clicked() {
                                changes.push(("mode".into(), json!(arg)));
                            }
                        }
                    });
                ui.end_row();
                let mut s = *scale;
                let label = if *mode == CurvatureMode::Gaussian {
                    "Scale (1/mm²)"
                } else {
                    "Limit (1/mm)"
                };
                ui.label(label);
                if ui
                    .add(egui::Slider::new(&mut s, 1e-5..=1.0).logarithmic(true))
                    .changed()
                {
                    changes.push(("scale".into(), json!(s)));
                }
                ui.end_row();
                opacity_row(ui, *opacity, &mut changes);
            }
            AnalysisKind::Isocurve { lines, count } => {
                ui.label("Type");
                ui.horizontal(|ui| {
                    for (l, label, arg) in [
                        (IsoLines::Both, "U and V", "both"),
                        (IsoLines::U, "U", "u"),
                        (IsoLines::V, "V", "v"),
                    ] {
                        if ui.selectable_label(*lines == l, label).clicked() {
                            changes.push(("lines".into(), json!(arg)));
                        }
                    }
                });
                ui.end_row();
                ui.label("Isocurves");
                let mut n = *count as f64;
                if ui.add(egui::Slider::new(&mut n, 1.0..=50.0)).changed() {
                    changes.push(("count".into(), json!(n.round() as i64)));
                }
                ui.end_row();
            }
            AnalysisKind::CurvatureComb {
                edges,
                density,
                scale,
            } => {
                ui.label("Edges");
                ui.label(format!("{} selected", edges.len()));
                ui.end_row();
                ui.label("Density");
                let mut n = *density as f64;
                if ui.add(egui::Slider::new(&mut n, 2.0..=100.0)).changed() {
                    changes.push(("density".into(), json!(n.round() as i64)));
                }
                ui.end_row();
                let mut s = *scale;
                ui.label("Scale");
                if ui
                    .add(egui::Slider::new(&mut s, 0.1..=1000.0).logarithmic(true))
                    .changed()
                {
                    changes.push(("scale".into(), json!(s)));
                }
                ui.end_row();
            }
            AnalysisKind::Accessibility {
                direction,
                both,
                opacity,
            } => {
                direction_row(ui, direction, &mut changes, "direction");
                ui.label("Change Direction");
                ui.horizontal(|ui| {
                    for (b, label) in [(false, "Direction 1"), (true, "Both Directions")] {
                        if ui.selectable_label(*both == b, label).clicked() {
                            changes.push(("both".into(), json!(b)));
                        }
                    }
                });
                ui.end_row();
                opacity_row(ui, *opacity, &mut changes);
            }
            AnalysisKind::MinimumRadius { radius, opacity } => {
                let mut r = *radius;
                ui.label("Minimum Radius");
                if ui
                    .add(
                        egui::Slider::new(&mut r, 0.01..=100.0)
                            .logarithmic(true)
                            .suffix(" mm"),
                    )
                    .changed()
                {
                    changes.push(("radius".into(), json!(r)));
                }
                ui.end_row();
                opacity_row(ui, *opacity, &mut changes);
            }
            AnalysisKind::Deviation {
                tolerance, opacity, ..
            } => {
                ui.label("Reference");
                ui.label(reference);
                ui.end_row();
                let mut t = *tolerance;
                ui.label("Tolerance");
                if ui
                    .add(
                        egui::Slider::new(&mut t, 1e-4..=10.0)
                            .logarithmic(true)
                            .suffix(" mm"),
                    )
                    .changed()
                {
                    changes.push(("tolerance".into(), json!(t)));
                }
                ui.end_row();
                opacity_row(ui, *opacity, &mut changes);
            }
            AnalysisKind::Section {
                origin,
                normal,
                hatch,
            } => {
                ui.label("Cut Plane");
                ui.horizontal(|ui| {
                    for (label, n) in [
                        ("XY", [0.0, 0.0, 1.0]),
                        ("XZ", [0.0, 1.0, 0.0]),
                        ("YZ", [1.0, 0.0, 0.0]),
                    ] {
                        let on = normal
                            .iter()
                            .zip(n)
                            .all(|(a, b)| (a.abs() - b).abs() < 1e-9);
                        if ui.selectable_label(on, label).clicked() {
                            changes.push(("plane".into(), json!(label)));
                        }
                    }
                });
                ui.end_row();
                let n = cad_math::DVec3::from_array(*normal);
                let mut d = cad_math::DVec3::from_array(*origin).dot(n);
                ui.label("Distance");
                if ui
                    .add(egui::DragValue::new(&mut d).speed(0.5).suffix(" mm"))
                    .changed()
                {
                    let o = n * d;
                    changes.push(("origin".into(), json!([o.x, o.y, o.z])));
                }
                ui.end_row();
                ui.label("Flip");
                if ui.button("Flip").clicked() {
                    changes.push(("flip".into(), json!(true)));
                }
                ui.end_row();
                ui.label("Show Hatch");
                let mut h = *hatch;
                if ui.checkbox(&mut h, "").changed() {
                    changes.push(("hatch".into(), json!(h)));
                }
                ui.end_row();
            }
            AnalysisKind::CenterOfMass | AnalysisKind::EnvironmentMap => {
                ui.label("Bodies");
                ui.label(if a.bodies.is_empty() {
                    "all".to_string()
                } else {
                    format!("{} selected", a.bodies.len())
                });
                ui.end_row();
            }
        });
    changes
}

/// A line of the dialog for the numbers the analysis gives.
fn summary_text(v: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let Some(o) = v.as_object() else {
        return out;
    };
    let fmt = |x: &Value| match x.as_f64() {
        Some(f) => format!("{f:.4}"),
        None => x.to_string(),
    };
    for (k, label, unit) in [
        ("positive_draft_area", "Positive draft", " mm²"),
        ("insufficient_draft_area", "Insufficient draft", " mm²"),
        ("negative_draft_area", "Negative draft", " mm²"),
        ("min_curvature", "Smallest curvature", " /mm"),
        ("max_curvature", "Largest curvature", " /mm"),
        ("smallest_concave_radius", "Smallest concave radius", " mm"),
        (
            "area_tighter_than_radius",
            "Area tighter than the radius",
            " mm²",
        ),
        ("reachable_area", "Reachable", " mm²"),
        ("unreachable_area", "Not reachable", " mm²"),
        ("section_area", "Section area", " mm²"),
        ("volume", "Volume", " mm³"),
    ] {
        if let Some(x) = o.get(k)
            && !x.is_null()
        {
            out.push(format!("{label}: {}{unit}", fmt(x)));
        }
    }
    for (k, label) in [
        ("bodies_from_reference", "Bodies from the reference"),
        ("reference_from_bodies", "Reference from the bodies"),
    ] {
        if let Some(d) = o
            .get(k)
            .filter(|d| d["points"].as_u64().is_some_and(|n| n > 0))
        {
            out.push(format!(
                "{label}: max {} mm, mean {} mm, {:.1} % within {} mm",
                fmt(&d["max"]),
                fmt(&d["mean"]),
                d["within"].as_f64().unwrap_or(0.0) * 100.0,
                fmt(&o["tolerance"]),
            ));
        }
    }
    if let Some(c) = o.get("center_of_mass").and_then(|c| c.as_array()) {
        let p: Vec<String> = c.iter().map(fmt).collect();
        out.push(format!("Center of mass: ({}) mm", p.join(", ")));
    }
    out
}

/// The analysis dialog, and the Interference results.
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    show_interference(app, ctx);
    let Some(mut d) = app.analysis_dialog.take() else {
        return;
    };
    let Some(a) = app.session.document.analysis(d.id).cloned() else {
        return;
    };
    let (mut ok, mut cancel) = (false, false);
    let mut changes = Vec::new();
    let mut clear_bodies = false;
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Analysis, "analysis_dialog");
    let reference = match &a.kind {
        AnalysisKind::Deviation { reference, .. } => app.session.body_name(*reference),
        _ => String::new(),
    };
    egui::Window::new(a.kind.title().to_string() + " Analysis")
        .id(egui::Id::new("analysis_dialog"))
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .default_width(280.0)
        .show(ctx, |ui| {
            ui.label(RichText::new(&a.name).strong());
            if takes_bodies(&a) {
                egui::Grid::new("analysis_bodies")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        let text = match a.bodies.as_slice() {
                            [] => "All bodies".to_string(),
                            [one] => app.session.body_name(*one),
                            many => format!("{} bodies", many.len()),
                        };
                        let c = crate::tool_dialog::selection_row(
                            ui,
                            "bodies",
                            0,
                            "Bodies",
                            &text,
                            true,
                            !a.bodies.is_empty(),
                            "Click bodies in the viewport (a face of one will do) to add or \
                             remove them; none: every visible body",
                        );
                        if c.clear {
                            clear_bodies = true;
                        }
                    });
            }
            changes = fields(ui, &a, &reference);
            let lines = summary_text(&d.summary);
            if !lines.is_empty() {
                ui.separator();
                for l in lines {
                    ui.label(RichText::new(l).small());
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                let r = ui.button("OK");
                mark(ui, ("analysis_dialog", "OK"), r.rect);
                ok = r.clicked();
                let r = ui.button("Cancel");
                mark(ui, ("analysis_dialog", "Cancel"), r.rect);
                cancel = r.clicked();
            });
        });
    if clear_bodies {
        changes.push(("bodies".into(), json!([])));
    }
    if !changes.is_empty() {
        let mut args = json!({"analysis": d.id.0});
        for (k, v) in changes {
            args[k] = v;
        }
        if let Ok(r) = app.run("inspect.analysis_edit", args) {
            d.summary = r;
        }
    }
    if cancel {
        self::cancel(app, &d);
        return;
    }
    if ok {
        // Whatever the dialog changed is one step to undo; changing
        // nothing is no step.
        if !d.new && app.session.document.analysis(d.id) == Some(&d.before) {
            app.session.document.rollback_to(d.depth);
        } else {
            app.session.document.collapse_undo(d.depth);
        }
    } else {
        app.analysis_dialog = Some(d);
    }
}

/// The bodies of an Interference row by the names the browser shows ("Body1
/// / Body3"), not their ids.
fn body_names(app: &CadApp, ids: &[String]) -> String {
    ids.iter()
        .map(|n| {
            cad_api::parse_body_id(&json!(n))
                .map_or_else(|_| n.clone(), |b| app.session.body_name(b))
        })
        .collect::<Vec<_>>()
        .join(" / ")
}

fn show_interference(app: &mut CadApp, ctx: &egui::Context) {
    let Some(r) = app.interference.take() else {
        return;
    };
    let mut open = true;
    let mut keep = true;
    let mut rerun: Option<bool> = None;
    let corner = crate::dock::place(
        app,
        ctx,
        crate::dock::Slot::Interference,
        "interference_results",
    );
    egui::Window::new("Interference Results")
        .id(egui::Id::new("interference_results"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .show(ctx, |ui| {
            let groups = r["interferences"].as_array().cloned().unwrap_or_default();
            // Include Coincident Faces: run again over the same bodies.
            let mut coincident = r["coincident"].as_bool().unwrap_or(false);
            let r1 = ui.checkbox(&mut coincident, "Include Coincident Faces");
            mark(ui, ("interference", "Coincident"), r1.rect);
            if r1.changed() {
                rerun = Some(coincident);
            }
            let failed = r["failed"].as_array().cloned().unwrap_or_default();
            if groups.is_empty() && failed.is_empty() {
                ui.label("No interferences detected.");
            } else if !groups.is_empty() {
                egui::Grid::new("interference_grid")
                    .striped(true)
                    .show(ui, |ui| {
                        ui.strong("#");
                        ui.strong("Bodies");
                        ui.strong("Volume");
                        ui.end_row();
                        for (i, g) in groups.iter().enumerate() {
                            ui.label(format!("{}", i + 1));
                            let names: Vec<String> = g["bodies"]
                                .as_array()
                                .map(|b| {
                                    b.iter()
                                        .filter_map(|x| x.as_str())
                                        .map(|s| s.to_string())
                                        .collect()
                                })
                                .unwrap_or_default();
                            if ui
                                .link(body_names(app, &names))
                                .on_hover_text("Select the two bodies")
                                .clicked()
                            {
                                app.session.selection.clear();
                                for n in &names {
                                    if let Ok(b) = cad_api::parse_body_id(&json!(n)) {
                                        app.session.selection.bodies.push(b);
                                    }
                                }
                                app.session.revision += 1;
                            }
                            if g["coincident"] == true {
                                ui.label("coincident, 0 mm³");
                            } else {
                                ui.label(format!("{:.3} mm³", g["volume"].as_f64().unwrap_or(0.0)));
                            }
                            ui.end_row();
                        }
                    });
            }
            // Pairs the kernel could not intersect are never passed over as
            // clear of each other.
            if !failed.is_empty() {
                ui.separator();
                ui.colored_label(
                    egui::Color32::from_rgb(255, 200, 100),
                    format!("{} pair(s) could not be checked:", failed.len()),
                );
                for f in &failed {
                    let names: Vec<String> = f["bodies"]
                        .as_array()
                        .map(|b| {
                            b.iter()
                                .filter_map(|x| x.as_str())
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    ui.label(format!(
                        "{}: {}",
                        body_names(app, &names),
                        crate::wording::for_user(f["error"].as_str().unwrap_or(""))
                    ));
                }
            }
            if ui.button("Close").clicked() {
                keep = false;
            }
        });
    let r = match rerun {
        Some(coincident) => app
            .run(
                "inspect.interference",
                json!({"bodies": r["bodies"], "coincident": coincident}),
            )
            .unwrap_or(r),
        None => r,
    };
    if open && keep {
        app.interference = Some(r);
    }
}

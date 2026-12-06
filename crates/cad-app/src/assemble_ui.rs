//! ASSEMBLE in the application: the ribbon's starters, joint and joint
//! origin markers in the view, the Components and Joints browser folders
//! and the Motion Study window.

use crate::app::{CadApp, push_line};
use crate::dialogs::Dialog;
use crate::render::LineVertex;
use cad_doc::{FeatureId, FeatureKind};
use cad_math::DVec3;
use serde_json::json;

/// The components of the selected bodies (and faces), in order.
fn selected_components(app: &CadApp) -> Vec<u32> {
    let doc = &app.session.document;
    let sel = &app.session.selection;
    let mut out: Vec<u32> = Vec::new();
    for b in sel.bodies.iter().chain(sel.faces.iter().map(|f| &f.body)) {
        if let Some(c) = doc.component_of(*b)
            && !out.contains(&c.id)
        {
            out.push(c.id);
        }
    }
    out
}

/// The joints of the design that move (not rigid), in timeline order.
pub fn joints(app: &CadApp) -> Vec<(FeatureId, String)> {
    app.session
        .document
        .features()
        .iter()
        .filter(|f| matches!(&f.kind, FeatureKind::Joint(j) if j.kind != cad_doc::JointType::Rigid))
        .map(|f| (f.id, f.name.clone()))
        .collect()
}

/// The joints that can be driven: they move and follow no other joint.
pub fn drivable_joints(app: &CadApp) -> Vec<(FeatureId, String)> {
    let doc = &app.session.document;
    joints(app)
        .into_iter()
        .filter(|(id, _)| {
            matches!(doc.feature(*id).map(|f| &f.kind), Some(FeatureKind::Joint(j)) if j.link.is_none())
        })
        .collect()
}

/// The joint the selection names among `all`, else the last of them.
fn current_of(app: &CadApp, all: &[(FeatureId, String)]) -> Option<FeatureId> {
    app.session
        .selection
        .features
        .iter()
        .copied()
        .find(|f| all.iter().any(|(j, _)| j == f))
        .or_else(|| all.last().map(|(j, _)| *j))
}

/// Does the joint slide (its main value a distance)?
fn slides(app: &CadApp, id: FeatureId) -> bool {
    matches!(
        app.session.document.feature(id).map(|f| &f.kind),
        Some(FeatureKind::Joint(j))
            if matches!(j.kind, cad_doc::JointType::Slider | cad_doc::JointType::Planar)
    )
}

/// The status line after an ASSEMBLE command run from a dialog: where
/// the joint went, and why it stopped there.
pub fn after_command(app: &mut CadApp, name: &str, result: &serde_json::Value) {
    let joint = result["feature"]["name"].as_str().unwrap_or("Joint");
    let settings = app.session.document.settings();
    match name {
        "assemble.drive" => {
            let v = result["value"].as_f64().unwrap_or(0.0);
            let unit = if result["unit"] == "mm" {
                cad_doc::Unit::Length
            } else {
                cad_doc::Unit::Angle
            };
            let at = settings.format(cad_doc::Value { value: v, unit });
            app.status = if result["stopped_by_contact"] == true {
                format!("{joint}: stopped by contact at {at}")
            } else if result["held_at_limit"] == true {
                format!("{joint}: held at its limit, {at}")
            } else {
                format!("{joint}: driven to {at}")
            };
        }
        "assemble.motion_link" => {
            app.status = format!("{joint}: its motion follows the leading joint");
        }
        _ => {}
    }
}

/// Runs an ASSEMBLE ribbon command; returns false for one it does not
/// handle.
pub fn run_named(app: &mut CadApp, name: &str) -> bool {
    match name {
        // New Component, the joints and Rigid Group are tool dialogs
        // (`crate::tool_dialog`): they open at once with the selection in
        // their fields; a joint without two components to join says so in
        // its dialog.
        "component.create" | "assemble.as_built_joint" | "assemble.rigid_group" => {
            crate::tool_dialog::start(app, name);
        }
        "assemble.joint" => {
            crate::tool_dialog::start(app, name);
            if app.session.document.components().len() < 2
                && let Some(Dialog::Pending(p)) = &mut app.dialog
            {
                p.note =
                    Some("joints connect components: make two with New Component first".into());
                app.status = crate::tool_dialog::pending_status(p);
            }
        }
        "assemble.drive" | "assemble.motion_link" => {
            let drive = name == "assemble.drive";
            let all = if drive {
                drivable_joints(app)
            } else {
                joints(app)
            };
            let Some(mut j) = current_of(app, &all) else {
                app.status = if drive && !joints(app).is_empty() {
                    "Drive Joints: every joint that moves follows another (motion link); \
                     remove a link to drive it"
                        .into()
                } else {
                    "Make a joint that moves first (revolute, slider, ...)".into()
                };
                return true;
            };
            let Some(spec) = cad_api::find_command(name) else {
                return true;
            };
            // The lead comes before the joint that follows it in the
            // timeline: the joint before this one, else this one leads the
            // last joint.
            let pos = all.iter().position(|(f, _)| *f == j).unwrap_or(0);
            let mut lead = pos.checked_sub(1).map(|k| all[k].0);
            if !drive && lead.is_none() && all.len() > 1 {
                lead = Some(j);
                j = all[all.len() - 1].0;
            }
            if !drive && lead.is_none() {
                app.status = "Motion Link: it ties two joints; make another first".into();
                return true;
            }
            let values = spec
                .params
                .iter()
                .map(|p| {
                    let v = match p.name {
                        "joint" => j.0.to_string(),
                        "lead" => lead.map(|l| l.0.to_string()).unwrap_or_default(),
                        _ => String::new(),
                    };
                    (p.name.to_string(), v)
                })
                .collect();
            app.dialog = Some(Dialog::CommandForm {
                spec,
                values,
                error: None,
            });
        }
        _ => return false,
    }
    true
}

/// Enable Contact Sets: the components of the selected bodies stop each
/// other; with fewer than two selected, contact goes off (or on for every
/// component when there is nothing to choose).
pub fn toggle_contact_sets(app: &mut CadApp) {
    let comps = selected_components(app);
    let on = matches!(
        app.session.document.def().contact,
        Some(cad_doc::Contact::Sets(_))
    );
    let args = if comps.len() >= 2 {
        json!({"mode": "sets", "sets": [comps]})
    } else if on {
        json!({"mode": "off"})
    } else {
        app.status = "Enable Contact Sets: select bodies of the components that should stop each \
                      other"
            .into();
        return;
    };
    if app.run("assemble.contact", args).is_ok() {
        app.status = if comps.len() >= 2 {
            "Contact sets on: driven joints stop where these components meet"
        } else {
            "Contact sets off"
        }
        .into();
    }
}

/// Enable All Contact: every component stops every other.
pub fn toggle_all_contact(app: &mut CadApp) {
    let on = matches!(
        app.session.document.def().contact,
        Some(cad_doc::Contact::All)
    );
    let mode = if on { "off" } else { "all" };
    if app.run("assemble.contact", json!({"mode": mode})).is_ok() {
        app.status = if on {
            "All contact off"
        } else {
            "All contact on: driven joints stop where components meet"
        }
        .into();
    }
}

/// Is contact on (Sets or All)?
pub fn contact_mode(app: &CadApp) -> Option<&cad_doc::Contact> {
    app.session.document.def().contact.as_ref()
}

/// Markers of the joints (a ring about the axis and the axis) and joint
/// origins (their axes in red, green and blue).
pub fn lines(app: &CadApp, lines: &mut Vec<LineVertex>) {
    let doc = &app.session.document;
    let s = app.plane_display_size() * 0.06;
    for f in doc.features() {
        if f.suppressed || doc.is_feature_hidden(f.id) {
            continue;
        }
        if !matches!(f.kind, FeatureKind::Joint(_) | FeatureKind::JointOrigin(_)) {
            continue;
        }
        // Where its component is now (a later joint may have moved it).
        let Some(fr) = doc.assembly_frame(f.id) else {
            continue;
        };
        let selected = app.session.selection.features.contains(&f.id);
        match &f.kind {
            FeatureKind::Joint(_) => {
                let col = if selected {
                    [0.35, 0.7, 1.0, 1.0]
                } else {
                    [0.3, 0.85, 0.65, 1.0]
                };
                let n = 24;
                for i in 0..n {
                    let a = std::f64::consts::TAU * i as f64 / n as f64;
                    let b = std::f64::consts::TAU * (i + 1) as f64 / n as f64;
                    let p = |t: f64| fr.origin + (fr.x * t.cos() + fr.y * t.sin()) * s;
                    push_line(lines, p(a), p(b), col);
                }
                push_line(lines, fr.origin, fr.origin + fr.z * s * 2.0, col);
            }
            FeatureKind::JointOrigin(_) => {
                let len = s * 1.5;
                for (d, col) in [
                    (fr.x, [0.9, 0.3, 0.3, 1.0]),
                    (fr.y, [0.3, 0.85, 0.3, 1.0]),
                    (fr.z, [0.3, 0.5, 1.0, 1.0]),
                ] {
                    push_line(lines, fr.origin, fr.origin + d * len, col);
                }
                if selected {
                    for d in [DVec3::X, DVec3::Y, DVec3::Z] {
                        push_line(
                            lines,
                            fr.origin - d * s * 0.3,
                            fr.origin + d * s * 0.3,
                            [0.35, 0.7, 1.0, 1.0],
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

// ----- Motion Study -----

/// The Motion Study window: a joint swept over a range, played back.
#[derive(Clone, Debug)]
pub struct MotionStudy {
    /// The joint.
    pub joint: Option<FeatureId>,
    /// Start and end (degrees or mm).
    pub from: f64,
    /// See `from`.
    pub to: f64,
    /// Steps.
    pub steps: usize,
    /// The study's samples: value and contact.
    pub samples: Vec<(f64, bool)>,
    /// Unit of the values.
    pub unit: String,
    /// The step shown.
    pub at: usize,
    /// Playing.
    pub playing: bool,
    /// Frames since the last step.
    pub tick: u32,
    /// The definition of the joint being previewed, as it was before the
    /// study showed a step (closing puts it back; the preview records no
    /// undo step).
    pub original: Option<(FeatureId, FeatureKind)>,
    /// Error.
    pub error: Option<String>,
}

/// The default range of a study of joint `j`: its limits, else a turn
/// (0 to 360°) or 10 mm.
fn default_range(app: &CadApp, j: FeatureId) -> (f64, f64) {
    let slide = slides(app, j);
    let fallback = if slide { (0.0, 10.0) } else { (0.0, 360.0) };
    let Some(FeatureKind::Joint(jf)) = app.session.document.feature(j).map(|f| &f.kind) else {
        return fallback;
    };
    let Some([lo, hi]) = &jf.limits else {
        return fallback;
    };
    let env = cad_doc::expr::map_env(app.session.document.parameter_values());
    let value = |e: &str| -> Option<f64> {
        let v = cad_doc::eval_expr(e, &env).ok()?;
        Some(match (v.unit, slide) {
            (cad_doc::Unit::Angle, false) => v.value.to_degrees(),
            (cad_doc::Unit::None, _) | (cad_doc::Unit::Length, true) => v.value,
            _ => return None,
        })
    };
    match (value(lo), value(hi)) {
        (Some(a), Some(b)) if a < b => (a, b),
        _ => fallback,
    }
}

/// Opens the Motion Study window on the selected (or last) joint that can
/// be driven.
pub fn open_study(app: &mut CadApp) {
    // Open: the ribbon entry closes it (its preview goes back).
    if let Some(mut st) = app.motion_study.take() {
        close_study(app, &mut st);
        app.status = "Motion Study closed".into();
        return;
    }
    let Some(j) = current_of(app, &drivable_joints(app)) else {
        app.status = "Motion Study: make a joint that moves first".into();
        return;
    };
    let (from, to) = default_range(app, j);
    app.motion_study = Some(MotionStudy {
        joint: Some(j),
        from,
        to,
        steps: 24,
        samples: vec![],
        unit: String::new(),
        at: 0,
        playing: false,
        tick: 0,
        original: None,
        error: None,
    });
}

/// Runs the study: every step's value and contact.
pub fn run_study(app: &mut CadApp, st: &mut MotionStudy) {
    let Some(j) = st.joint else {
        return;
    };
    match app.run(
        "assemble.motion_study",
        json!({"joint": j.0, "from": st.from, "to": st.to, "steps": st.steps}),
    ) {
        Ok(r) => {
            st.unit = r["unit"].as_str().unwrap_or("").to_string();
            st.samples = r["steps"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|x| {
                            (
                                x["value"].as_f64().unwrap_or(0.0),
                                x["contact"].as_bool().unwrap_or(false),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            st.at = 0;
            st.error = None;
        }
        Err(e) => st.error = Some(crate::wording::sentence(&e.to_string())),
    }
}

/// Shows step `k` of the study in the view (a preview the window takes
/// back when it closes; it records no undo step).
pub fn show_step(app: &mut CadApp, st: &mut MotionStudy, k: usize) {
    let (Some(j), Some(&(v, _))) = (st.joint, st.samples.get(k)) else {
        return;
    };
    st.at = k;
    if st.original.as_ref().is_some_and(|(id, _)| *id != j) {
        restore(app, st);
    }
    if st.original.is_none()
        && let Some(f) = app.session.document.feature(j)
    {
        st.original = Some((j, f.kind.clone()));
    }
    let e = if st.unit == "deg" {
        format!("{v} deg")
    } else {
        format!("{v} mm")
    };
    let _ = app.session.document.edit_feature_no_snapshot(j, |f| {
        if let FeatureKind::Joint(jf) = &mut f.kind {
            match jf.kind {
                cad_doc::JointType::Slider | cad_doc::JointType::Planar => jf.slide = e,
                _ => jf.angle = e,
            }
        }
    });
    app.session.regenerate();
}

/// Puts the previewed joint back as it was.
fn restore(app: &mut CadApp, st: &mut MotionStudy) {
    if let Some((id, kind)) = st.original.take() {
        let _ = app
            .session
            .document
            .edit_feature_no_snapshot(id, |f| f.kind = kind);
        app.session.regenerate();
    }
}

/// Closes the study, putting the design back as it was.
pub fn close_study(app: &mut CadApp, st: &mut MotionStudy) {
    restore(app, st);
}

/// The window. Returns false when it closes.
pub fn study_window(app: &mut CadApp, ctx: &egui::Context, st: &mut MotionStudy) -> bool {
    let settings = app.session.document.settings();
    let mut open = true;
    let all = drivable_joints(app);
    let mut run = false;
    let mut switched = false;
    let mut goto: Option<usize> = None;
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::MotionStudy, "motion_study");
    egui::Window::new("Motion Study")
        .id(egui::Id::new("motion_study"))
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .open(&mut open)
        .show(ctx, |ui| {
            egui::Grid::new("study_fields")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("Joint");
                    let name = st
                        .joint
                        .and_then(|j| all.iter().find(|(f, _)| *f == j))
                        .map(|(_, n)| n.clone())
                        .unwrap_or_default();
                    egui::ComboBox::from_id_salt("study_joint")
                        .selected_text(name)
                        .show_ui(ui, |ui| {
                            for (f, n) in &all {
                                if ui.selectable_label(st.joint == Some(*f), n).clicked()
                                    && st.joint != Some(*f)
                                {
                                    st.joint = Some(*f);
                                    st.samples.clear();
                                    switched = true;
                                }
                            }
                        });
                    ui.end_row();
                    ui.label("From");
                    let unit = match st
                        .joint
                        .and_then(|id| app.session.document.feature(id))
                        .map(|f| &f.kind)
                    {
                        Some(FeatureKind::Joint(j))
                            if matches!(
                                j.kind,
                                cad_doc::JointType::Slider | cad_doc::JointType::Planar
                            ) =>
                        {
                            cad_doc::Unit::Length
                        }
                        _ => cad_doc::Unit::Angle,
                    };
                    crate::document_settings::number_editor(ui, &mut st.from, unit, settings, 1.0);
                    ui.end_row();
                    ui.label("To");
                    crate::document_settings::number_editor(ui, &mut st.to, unit, settings, 1.0);
                    ui.end_row();
                    ui.label("Steps");
                    ui.add(egui::DragValue::new(&mut st.steps).range(1..=360));
                    ui.end_row();
                });
            ui.horizontal(|ui| {
                if ui.button("Compute").clicked() {
                    run = true;
                }
                if !st.samples.is_empty() {
                    let label = if st.playing { "⏸ Pause" } else { "▶ Play" };
                    if ui.button(label).clicked() {
                        st.playing = !st.playing;
                    }
                }
            });
            if !st.samples.is_empty() {
                let mut k = st.at;
                let n = st.samples.len() - 1;
                if ui
                    .add(egui::Slider::new(&mut k, 0..=n).text("step"))
                    .changed()
                {
                    st.playing = false;
                    goto = Some(k);
                }
                let (v, contact) = st.samples[st.at.min(n)];
                // In the document's units.
                let value = if st.unit == "deg" {
                    cad_doc::Value {
                        value: v.to_radians(),
                        unit: cad_doc::Unit::Angle,
                    }
                } else {
                    cad_doc::Value {
                        value: v,
                        unit: cad_doc::Unit::Length,
                    }
                };
                ui.label(settings.format(value));
                if contact {
                    ui.colored_label(egui::Color32::from_rgb(255, 120, 100), "contact");
                }
                let hits = st.samples.iter().filter(|s| s.1).count();
                if hits > 0 {
                    ui.label(
                        egui::RichText::new(format!("{hits} of {} steps in contact", n + 1)).weak(),
                    );
                }
            }
            if let Some(e) = &st.error {
                ui.colored_label(egui::Color32::from_rgb(255, 120, 100), e);
            }
        });
    if switched {
        // The last joint goes back; the range is the new one's.
        restore(app, st);
        st.playing = false;
        if let Some(j) = st.joint {
            (st.from, st.to) = default_range(app, j);
        }
    }
    if run {
        restore(app, st);
        run_study(app, st);
        goto = Some(0);
    }
    if st.playing && !st.samples.is_empty() {
        st.tick += 1;
        if st.tick >= 4 {
            st.tick = 0;
            goto = Some((st.at + 1) % st.samples.len());
        }
        ctx.request_repaint();
    }
    if let Some(k) = goto {
        show_step(app, st, k);
    }
    if !open {
        close_study(app, st);
    }
    open
}

// ----- browser -----

/// The Components and Joints folders' rows (name, extra text, id).
pub fn component_rows(app: &CadApp) -> Vec<(u32, String, bool, bool)> {
    let doc = &app.session.document;
    doc.components()
        .iter()
        .map(|c| {
            (
                c.id,
                c.name.clone(),
                c.grounded,
                doc.def().active_component == Some(c.id),
            )
        })
        .collect()
}

/// Selects the bodies of a component.
pub fn select_component(app: &mut CadApp, id: u32) {
    let bodies = app.session.document.component_bodies(id);
    app.session.selection.clear();
    app.session.selection.bodies = bodies;
}

#[cfg(test)]
mod tests;

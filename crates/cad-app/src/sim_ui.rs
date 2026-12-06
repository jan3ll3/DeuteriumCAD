//! The SIMULATION tab: a study window that collects constraints and loads
//! through its selection fields and runs `simulate.*`, the result drawn as
//! a colour map on the body with a legend; and Generative Design
//! (`docs/behaviour/generative.md`), whose window sets up preserve
//! and obstacle geometry, fixed faces and loads, colour-coded on the
//! canvas, and designs the outcome on another thread with a progress bar
//! and Cancel before `generate.design` adds it to the timeline.

use crate::app::CadApp;
use crate::render::{FrameData, MeshUpload, MeshVertex};
use cad_doc::{BodyId, FeatureId, FeatureKind};
use egui::Color32;
use serde_json::{Value, json};
use std::hash::{Hash, Hasher};

pub mod canvas;
pub mod fields;
pub mod job;

pub use fields::Slot;

/// The kinds of study.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Study {
    /// Linear static stress.
    Static,
    /// Natural frequencies.
    Modal,
    /// Steady-state heat.
    Thermal,
    /// Topology (shape) optimisation.
    Shape,
    /// Generative design: material grown between preserve bodies.
    Generative,
}

impl Study {
    fn title(self) -> &'static str {
        match self {
            Study::Static => "Static Stress",
            Study::Modal => "Modal Frequencies",
            Study::Thermal => "Thermal",
            Study::Shape => "Shape Optimization",
            Study::Generative => "Generative Design",
        }
    }
    fn command(self) -> &'static str {
        match self {
            Study::Static => "simulate.static",
            Study::Modal => "simulate.modal",
            Study::Thermal => "simulate.thermal",
            Study::Shape => "simulate.topology",
            Study::Generative => "generate.design",
        }
    }
    /// Does it take structural loads (forces)?
    fn forces(self) -> bool {
        matches!(self, Study::Static | Study::Shape | Study::Generative)
    }
}

/// How a force is directed (the Direction Type).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Along {
    /// Normal to the loaded faces, pushing into them.
    #[default]
    Normal,
    /// Along a planar face's normal or a straight edge, 'body/name' (`None`
    /// until picked).
    Reference(Option<String>),
    /// By its components (`FaceSet::value`).
    Vectors,
}

/// A face set with a value (a load, a temperature …).
#[derive(Clone, Debug, Default)]
pub struct FaceSet {
    /// Faces as 'body/name'.
    pub faces: Vec<String>,
    /// Force components (N) with [`Along::Vectors`]; or a scalar in `x`
    /// (temperature, power, coefficient) and the ambient in `y`.
    pub value: [f64; 3],
    /// How a force is directed.
    pub along: Along,
    /// A force's magnitude (N), normal or along its reference.
    pub magnitude: f64,
    /// Reversed (Flip Direction).
    pub flip: bool,
}

impl FaceSet {
    /// A force of 100 N normal to `faces`, pushing into them (the
    /// default direction).
    pub fn force(faces: Vec<String>) -> FaceSet {
        FaceSet {
            faces,
            value: [0.0, 0.0, -100.0],
            along: Along::Normal,
            magnitude: 100.0,
            flip: false,
        }
    }

    /// A force given by its components.
    pub fn vector(faces: Vec<String>, value: [f64; 3]) -> FaceSet {
        FaceSet {
            along: Along::Vectors,
            value,
            ..FaceSet::force(faces)
        }
    }

    /// A scalar set (temperature, heat, convection).
    pub fn scalar(faces: Vec<String>, value: [f64; 3]) -> FaceSet {
        FaceSet {
            faces,
            value,
            ..Default::default()
        }
    }

    /// The load as the commands take it.
    fn force_json(&self) -> Value {
        match &self.along {
            Along::Vectors => json!({"faces": self.faces, "force": self.value}),
            Along::Normal => json!({"faces": self.faces, "magnitude": self.magnitude,
                                    "direction": "normal", "flip": self.flip}),
            Along::Reference(r) => json!({"faces": self.faces, "magnitude": self.magnitude,
                                          "direction": r, "flip": self.flip}),
        }
    }
}

/// The open study window.
#[derive(Debug)]
pub struct SimDialog {
    /// Study kind.
    pub study: Study,
    /// Fixed faces (static, modal, shape, generative).
    pub fixed: Vec<String>,
    /// Loads (static, shape, generative): a force per face set;
    /// temperatures (thermal).
    pub loads: Vec<FaceSet>,
    /// Heat inputs (thermal).
    pub heat: Vec<FaceSet>,
    /// Convection (thermal): coefficient in `value[0]`, ambient in `[1]`.
    pub convection: Vec<FaceSet>,
    /// Self-weight.
    pub gravity: bool,
    /// Elements along the longest side.
    pub resolution: f64,
    /// Volume to keep (shape, generative).
    pub volume_fraction: f64,
    /// Bodies to keep and connect (generative), as ids.
    pub preserves: Vec<String>,
    /// Bodies to keep material out of (generative).
    pub obstacles: Vec<String>,
    /// Box padding around the preserves, mm (generative; `None`: a fifth of
    /// their size).
    pub margin: Option<f64>,
    /// Material key (generative; `None`: the first preserve's).
    pub material: Option<String>,
    /// Optimisation iterations (generative).
    pub iterations: f64,
    /// The design space body of an edited study (kept as it is).
    pub space: Option<String>,
    /// The selection field taking the viewport's clicks.
    pub active: Option<Slot>,
    /// The generative study being designed.
    pub job: Option<job::Job>,
    /// The generative study the window edits (after its first Generate, or
    /// opened from the timeline): Generate edits it again.
    pub editing: Option<FeatureId>,
    /// The last outcome body.
    pub outcome: Option<BodyId>,
    /// Last answer or error.
    pub report: String,
}

/// The default resolution of a study window (elements along the longest
/// side).
pub const RESOLUTION: f64 = 32.0;

/// The default mass target of a generative study: the share of the design
/// space to fill (`generate.design`'s default).
pub const GENERATIVE_MASS_TARGET: f64 = 0.2;

/// Opens the study window. What is selected goes into its fields: bodies
/// into Preserve Geometry, faces into Fixed (for a generative study, those
/// on the preserves).
pub fn open(app: &mut CadApp, study: Study) {
    crate::dialogs::Dialog::commit_open(app);
    if let Some(mut d) = app.sim_dialog.take() {
        job::cancel(&mut d);
    }
    let mut d = SimDialog {
        study,
        fixed: Vec::new(),
        loads: Vec::new(),
        heat: Vec::new(),
        convection: Vec::new(),
        gravity: false,
        resolution: RESOLUTION,
        volume_fraction: if study == Study::Generative {
            GENERATIVE_MASS_TARGET
        } else {
            0.4
        },
        preserves: Vec::new(),
        obstacles: Vec::new(),
        margin: None,
        material: None,
        iterations: 25.0,
        space: None,
        active: None,
        job: None,
        editing: None,
        outcome: None,
        report: String::new(),
    };
    let sel = &app.session.selection;
    if study == Study::Generative {
        d.preserves = sel
            .bodies
            .iter()
            .filter(|b| {
                app.session
                    .document
                    .body(**b)
                    .is_some_and(|b| !b.is_sheet())
            })
            .map(|b| cad_api::body_id_to_string(*b))
            .collect();
    }
    d.fixed = sel
        .faces
        .iter()
        .filter(|f| study != Study::Generative || sel.bodies.contains(&f.body))
        .map(|f| fields::reference(f.body, f.name))
        .collect();
    let first = if study == Study::Generative && d.preserves.is_empty() {
        Slot::Preserves
    } else {
        Slot::Fixed
    };
    d.active = Some(first);
    app.status = format!("{}: {}", first.label(study), first.ask());
    app.sim_dialog = Some(d);
}

/// Opens the window on a generative study of the timeline (double-click,
/// Edit Feature): Generate designs it again on another thread and edits
/// it. Expressions show as their values.
pub fn open_edit(app: &mut CadApp, id: FeatureId) -> bool {
    let Some(FeatureKind::Generative(g)) = app.session.document.feature(id).map(|f| f.kind.clone())
    else {
        return false;
    };
    open(app, Study::Generative);
    let value = |e: &str| {
        let params = app.session.document.parameter_values();
        cad_doc::eval_expr(e, &|n: &str| params.get(n).copied())
            .map(|v| v.value)
            .unwrap_or(0.0)
    };
    let face = |f: &cad_doc::FaceSel| fields::reference(f.body.0, f.name);
    let Some(d) = &mut app.sim_dialog else {
        return false;
    };
    d.preserves = g
        .preserves
        .iter()
        .map(|b| cad_api::body_id_to_string(b.0))
        .collect();
    d.obstacles = g
        .obstacles
        .iter()
        .map(|b| cad_api::body_id_to_string(b.0))
        .collect();
    d.space = g.space.map(|b| cad_api::body_id_to_string(b.0));
    d.fixed = g.fixed.iter().map(face).collect();
    d.loads = g
        .loads
        .iter()
        .map(|l| {
            let faces = l.faces.iter().map(face).collect();
            match &l.direction {
                None => FaceSet::vector(faces, l.force.each_ref().map(|e| value(e))),
                Some(dir) => FaceSet {
                    magnitude: value(&dir.magnitude),
                    flip: dir.flip,
                    along: match &dir.along {
                        cad_doc::LoadAlong::Normal => Along::Normal,
                        cad_doc::LoadAlong::Vector(v) => {
                            let m = value(&dir.magnitude);
                            let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
                            let s = if dir.flip { -m } else { m } / len;
                            return FaceSet::vector(faces, v.map(|x| x * s));
                        }
                        cad_doc::LoadAlong::Reference(r) => Along::Reference(Some(face(r))),
                    },
                    ..FaceSet::force(faces)
                },
            }
        })
        .collect();
    d.margin = Some(value(&g.margin));
    d.material = Some(g.material.clone());
    d.volume_fraction = value(&g.volume_fraction);
    d.resolution = g.resolution as f64;
    d.iterations = g.iterations as f64;
    d.editing = Some(id);
    d.outcome = Some(BodyId::new(id, 0)).filter(|b| app.session.document.body(*b).is_some());
    d.active = None;
    app.status = "Generative Design: change the study, then Generate".into();
    true
}

/// The command arguments of a study.
pub fn args(d: &SimDialog) -> Value {
    let set = |s: &FaceSet| json!(s.faces);
    let mut a = json!({"resolution": d.resolution});
    if d.study != Study::Generative
        && let Some(b) = fields::study_body(d)
    {
        a["body"] = json!(cad_api::body_id_to_string(b));
    }
    match d.study {
        Study::Static | Study::Shape | Study::Modal | Study::Generative => {
            a["fixed"] = json!(d.fixed);
            if d.study != Study::Modal {
                a["loads"] = json!(d.loads.iter().map(FaceSet::force_json).collect::<Vec<_>>());
            }
            if d.study == Study::Static {
                a["gravity"] = json!(d.gravity);
            }
            if matches!(d.study, Study::Shape | Study::Generative) {
                a["volume_fraction"] = json!(d.volume_fraction);
            }
            if d.study == Study::Generative {
                a["preserves"] = json!(d.preserves);
                a["obstacles"] = json!(d.obstacles);
                a["iterations"] = json!(d.iterations.round());
                if let Some(m) = d.margin {
                    a["margin"] = json!(m);
                }
                if let Some(m) = &d.material {
                    a["material"] = json!(m);
                }
                if let Some(s) = &d.space {
                    a["space"] = json!(s);
                }
            }
        }
        Study::Thermal => {
            a["temperatures"] = json!(
                d.loads
                    .iter()
                    .map(|l| json!({"faces": set(l), "value": l.value[0]}))
                    .collect::<Vec<_>>()
            );
            a["heat"] = json!(
                d.heat
                    .iter()
                    .map(|l| json!({"faces": set(l), "power": l.value[0]}))
                    .collect::<Vec<_>>()
            );
            a["convection"] = json!(
                d.convection
                    .iter()
                    .map(|l| json!({"faces": set(l), "coefficient": l.value[0], "ambient": l.value[1]}))
                    .collect::<Vec<_>>()
            );
        }
    }
    a
}

/// What stops the study from running (the Pre-check errors), or
/// `Ok` with a warning to show (empty when it is ready).
pub fn precheck(app: &CadApp, d: &SimDialog) -> Result<String, String> {
    let doc = &app.session.document;
    let gen_ = d.study == Study::Generative;
    if gen_ {
        if d.preserves.is_empty() {
            return Err("Select Preserve Geometry: the bodies the design connects".into());
        }
        let gone = d.preserves.iter().chain(&d.obstacles).find(|b| {
            cad_api::parse_body_id(&json!(b))
                .ok()
                .and_then(|b| doc.body(b))
                .is_none()
        });
        if gone.is_some() {
            return Err("A preserve or obstacle body is gone: clear it and select again".into());
        }
    }
    if d.study != Study::Thermal && d.fixed.is_empty() {
        return Err(if gen_ {
            "Add a Fixed constraint: select faces of a preserve".into()
        } else {
            "Add a Fixed constraint: select the faces held fixed".into()
        });
    }
    if d.study.forces() {
        if d.loads.is_empty() {
            return Err("Add a load: + Force, then select the faces it acts on".into());
        }
        for (i, l) in d.loads.iter().enumerate() {
            let n = i + 1;
            if l.faces.is_empty() {
                return Err(format!(
                    "Load {n} has no faces: select the faces it acts on"
                ));
            }
            match &l.along {
                Along::Reference(None) => {
                    return Err(format!(
                        "Load {n} has no direction: select a planar face or a straight edge"
                    ));
                }
                Along::Vectors if l.value.iter().all(|x| *x == 0.0) => {
                    return Err(format!("Load {n} is zero: give it a force"));
                }
                Along::Normal | Along::Reference(_) if l.magnitude == 0.0 => {
                    return Err(format!("Load {n} is zero: give it a magnitude"));
                }
                _ => {}
            }
        }
    }
    if gen_ {
        let on_preserve = |r: &String| {
            fields::ref_body(r)
                .is_some_and(|b| d.preserves.contains(&cad_api::body_id_to_string(b)))
        };
        if !d.fixed.iter().all(on_preserve) {
            return Err(
                "A Fixed face is not on preserve geometry: clear it or keep its body".into(),
            );
        }
        if !d.loads.iter().flat_map(|l| &l.faces).all(on_preserve) {
            return Err(
                "A loaded face is not on preserve geometry: clear it or keep its body".into(),
            );
        }
        if d.preserves.len() == 1 {
            return Ok("One preserve: the design grows from it alone".into());
        }
    }
    Ok(String::new())
}

/// A number without trailing zeros ("1000", "2.5").
pub fn trim(x: f64) -> String {
    let s = format!("{x:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// A section heading of the window.
fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).small().strong().weak());
    ui.end_row();
}

/// The rows of a force: its direction type, magnitude or components, its
/// reference and Flip.
fn force_rows(
    ui: &mut egui::Ui,
    app: &CadApp,
    d: &mut SimDialog,
    i: usize,
    clicks: &mut Vec<(Slot, fields::RowClick)>,
) {
    let n = i + 1;
    ui.label("    Direction");
    ui.horizontal(|ui| {
        let l = &mut d.loads[i];
        let mut kind = match l.along {
            Along::Normal => 0,
            Along::Reference(_) => 1,
            Along::Vectors => 2,
        };
        let was = kind;
        for (k, text, tip) in [
            (0, "Normal", "normal to the loaded faces, pushing into them"),
            (
                1,
                "Along",
                "along a planar face's normal or a straight edge you select",
            ),
            (2, "Vectors", "by its X, Y and Z components (N)"),
        ] {
            let r = ui.selectable_value(&mut kind, k, text).on_hover_text(tip);
            crate::ui::mark(ui, ("sim_direction", n, text), r.rect);
        }
        if kind != was {
            // Keep the force: its components become the magnitude and the
            // other way round.
            let f = canvas::force_of(app, l);
            l.along = match kind {
                0 => Along::Normal,
                1 => Along::Reference(None),
                _ => Along::Vectors,
            };
            match (kind, f) {
                (2, Some(f)) => l.value = f.to_array(),
                (2, None) => l.value = [0.0, 0.0, -l.magnitude],
                (_, Some(f)) if was == 2 => {
                    l.magnitude = f.length();
                    l.flip = false;
                }
                _ => {}
            }
            if kind == 1 {
                d.active = Some(Slot::Direction(i));
            }
        }
        let l = &mut d.loads[i];
        if l.along != Along::Vectors {
            let r = ui
                .selectable_label(l.flip, "Flip")
                .on_hover_text("Reverse the direction");
            crate::ui::mark(ui, ("sim_flip", n), r.rect);
            if r.clicked() {
                l.flip = !l.flip;
            }
        }
    });
    ui.end_row();
    match d.loads[i].along {
        Along::Vectors => {
            ui.label("    Force (N)");
            ui.horizontal(|ui| {
                for (k, axis) in ["X", "Y", "Z"].iter().enumerate() {
                    ui.label(*axis);
                    let r = ui.add(egui::DragValue::new(&mut d.loads[i].value[k]).speed(1.0));
                    crate::ui::mark(ui, ("sim_force", n, k), r.rect);
                }
            });
            ui.end_row();
        }
        Along::Normal | Along::Reference(_) => {
            if matches!(d.loads[i].along, Along::Reference(_)) {
                let c = fields::row(
                    ui,
                    app,
                    d,
                    Slot::Direction(i),
                    "    Along",
                    "Click here, then a planar face (its normal) or a straight edge",
                );
                clicks.push((Slot::Direction(i), c));
            }
            ui.label("    Magnitude");
            let r = ui.add(
                egui::DragValue::new(&mut d.loads[i].magnitude)
                    .speed(1.0)
                    .range(0.0..=1e9)
                    .suffix(" N"),
            );
            crate::ui::mark(ui, ("sim_magnitude", n), r.rect);
            ui.end_row();
        }
    }
}

/// Shows the study window and the result legend.
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    legend(app, ctx);
    let Some(mut d) = app.sim_dialog.take() else {
        return;
    };
    if job::poll(app, &mut d) {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    let mut open = true;
    let mut run = false;
    let mut cancel = false;
    let mut convert = false;
    let mut clicks: Vec<(Slot, fields::RowClick)> = Vec::new();
    let check = precheck(app, &d);
    let running = d.job.is_some();
    // Where the tool dialogs stand: the top right of the canvas, under the
    // navigation gizmo, clear of the ribbon and the browser, in the column of the
    // windows open before it (`crate::dock`).
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Study, "sim_dialog");
    // The fields scroll; the footer (Pre-check, Generate or the progress, the
    // report and the outcome) stays on the screen.
    let room = (app.viewport_rect.bottom() - corner.y - 150.0).max(160.0);
    let window = egui::Window::new(d.study.title())
        .id(egui::Id::new("sim_dialog"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .default_width(340.0)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .max_height(room)
                .show(ui, |ui| {
                    ui.add_enabled_ui(!running, |ui| {
                        egui::Grid::new("sim_fields")
                            .num_columns(2)
                            .spacing([10.0, 6.0])
                            .show(ui, |ui| fields_grid(ui, app, &mut d, &mut clicks));
                    });
                });
            ui.separator();
            match &check {
                _ if running => {}
                Err(why) => {
                    ui.label(
                        egui::RichText::new(format!("⚠ {why}")).color(ui.visuals().warn_fg_color),
                    );
                }
                Ok(w) if !w.is_empty() => {
                    ui.label(egui::RichText::new(format!("⚠ {w}")).weak());
                }
                Ok(_) => {
                    ui.label(egui::RichText::new("✔ Ready").color(Color32::from_rgb(90, 190, 110)));
                }
            }
            if let Some(j) = &d.job {
                let bar = egui::ProgressBar::new(j.progress.fraction() as f32)
                    .text(j.status())
                    .animate(true);
                let r = ui.add(bar);
                crate::ui::mark(ui, ("sim_dialog", "progress"), r.rect);
                let r = ui
                    .button("Cancel")
                    .on_hover_text("Stop designing: nothing is added");
                crate::ui::mark(ui, ("sim_dialog", "cancel"), r.rect);
                cancel = r.clicked();
            } else {
                let label = match (d.study, d.editing) {
                    (Study::Generative, Some(_)) => "Generate again",
                    (Study::Generative, None) => "Generate",
                    _ => "Solve",
                };
                let r = ui
                    .add_enabled(check.is_ok(), egui::Button::new(label))
                    .on_disabled_hover_text(check.as_ref().err().cloned().unwrap_or_default());
                crate::ui::mark(ui, ("sim_dialog", "run"), r.rect);
                run = r.clicked();
            }
            if !d.report.is_empty() {
                ui.label(egui::RichText::new(&d.report).small());
            }
            if d.study == Study::Generative
                && d.job.is_none()
                && let Some(b) = d
                    .outcome
                    .filter(|b| app.session.document.body(*b).is_some())
            {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(format!("Outcome: {}", app.session.body_name(b)));
                    let r = ui.button("Convert to B-rep").on_hover_text(
                        "Make a smooth solid of B-spline faces from the outcome mesh \
                         (Mesh > Convert Mesh, subdivision)",
                    );
                    crate::ui::mark(ui, ("sim_dialog", "convert"), r.rect);
                    convert = r.clicked();
                });
            }
        });
    // Where it is, for the tests' clicks in the viewport.
    #[cfg(test)]
    if let Some(w) = &window {
        let rect = w.response.rect;
        ctx.data_mut(|m| m.insert_temp(egui::Id::new(("ui_mark", ("sim_dialog", "window"))), rect));
    }
    #[cfg(not(test))]
    let _ = window;
    for (slot, c) in clicks {
        fields::apply_row(app, &mut d, slot, c);
    }
    if cancel {
        job::cancel(&mut d);
    }
    if run {
        if d.study == Study::Generative {
            if let Err(e) = job::start(app, &mut d) {
                d.report = e.clone();
                app.status = format!("Generative Design: {e}");
            }
        } else {
            let a = args(&d);
            d.active = None;
            match app.run(d.study.command(), a) {
                Ok(v) => {
                    d.report = summary(&v);
                    app.status = format!("{}: {}", d.study.title(), d.report);
                }
                Err(e) => d.report = e.to_string(),
            }
        }
    }
    if convert && let Some(b) = d.outcome {
        let r = app.run(
            "mesh.convert",
            json!({"body": cad_api::body_id_to_string(b), "method": "subdivision"}),
        );
        match r {
            Ok(v) => {
                let solid = v["feature"]["created"][0]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                d.report = format!("Converted to a solid ({solid})");
                app.status = format!("Generative Design: outcome converted to {solid}");
            }
            Err(e) => {
                d.report = e.to_string();
                app.status = format!("Convert to B-rep: {e}");
            }
        }
    }
    if open {
        app.sim_dialog = Some(d);
    } else {
        job::cancel(&mut d);
        app.reset_status();
    }
}

/// The window's fields, by study.
fn fields_grid(
    ui: &mut egui::Ui,
    app: &CadApp,
    d: &mut SimDialog,
    clicks: &mut Vec<(Slot, fields::RowClick)>,
) {
    let mut row = |ui: &mut egui::Ui, d: &SimDialog, slot: Slot, label: &str, tip: &str| {
        let c = fields::row(ui, app, d, slot, label, tip);
        clicks.push((slot, c));
    };
    if d.study == Study::Generative {
        heading(ui, "DESIGN SPACE");
        row(
            ui,
            d,
            Slot::Preserves,
            "Preserve Geometry",
            "Click here, then the bodies the design must keep and connect (bolt pads, bosses): \
             a click adds a body, a click on a picked one removes it",
        );
        row(
            ui,
            d,
            Slot::Obstacles,
            "Obstacle Geometry",
            "Click here, then the bodies where material must not go (bolt and tool access, \
             clearance to other parts)",
        );
        // The automatic margin, as `generate.design` takes it: a fifteenth
        // of the preserves' size.
        let auto_margin = {
            let mut bb = cad_math::Aabb3::EMPTY;
            for b in d
                .preserves
                .iter()
                .filter_map(|b| cad_api::parse_body_id(&json!(b)).ok())
            {
                if let Some(body) = app.session.document.body(b) {
                    bb.add_box(&body.bbox());
                }
            }
            (!d.preserves.is_empty()).then(|| (bb.diagonal() / 15.0).max(1.0))
        };
        ui.label("Margin");
        ui.horizontal(|ui| {
            let mut auto = d.margin.is_none();
            let label = match auto_margin {
                Some(m) if auto => format!("Auto ({} mm)", trim((m * 10.0).round() / 10.0)),
                _ => "Auto".into(),
            };
            if ui
                .checkbox(&mut auto, label)
                .on_hover_text(
                    "The design space is the box around the preserves grown by the margin; \
                     auto is a fifteenth of their size",
                )
                .changed()
            {
                d.margin = if auto {
                    None
                } else {
                    Some(auto_margin.unwrap_or(5.0).round().max(1.0))
                };
            }
            if let Some(m) = &mut d.margin {
                ui.add(
                    egui::DragValue::new(m)
                        .speed(0.5)
                        .range(0.0..=1e4)
                        .suffix(" mm"),
                );
            }
        });
        ui.end_row();
        heading(ui, "LOAD CASE");
    }
    let mut remove = None;
    match d.study {
        Study::Static | Study::Modal | Study::Shape | Study::Generative => {
            row(
                ui,
                d,
                Slot::Fixed,
                "Fixed",
                "Click here, then the faces held fixed (Ux, Uy, Uz)",
            );
            if d.study != Study::Modal {
                ui.label("Structural Loads");
                let r = ui
                    .button("+ Force")
                    .on_hover_text("Add a force, then select the faces it acts on");
                crate::ui::mark(ui, ("sim_dialog", "add_force"), r.rect);
                if r.clicked() {
                    d.loads.push(FaceSet::force(Vec::new()));
                    clicks.push((
                        Slot::Load(d.loads.len() - 1),
                        fields::RowClick {
                            activate: true,
                            clear: false,
                        },
                    ));
                }
                ui.end_row();
                for i in 0..d.loads.len() {
                    let slot = Slot::Load(i);
                    let label = format!("Load {}", i + 1);
                    let c = fields::row(
                        ui,
                        app,
                        d,
                        slot,
                        &label,
                        "Click here, then the faces the force acts on",
                    );
                    clicks.push((slot, c));
                    force_rows(ui, app, d, i, clicks);
                    ui.label("");
                    let r = ui.small_button(format!("Remove load {}", i + 1));
                    crate::ui::mark(ui, ("sim_remove", i), r.rect);
                    if r.clicked() {
                        remove = Some(i);
                    }
                    ui.end_row();
                }
            }
            if d.study == Study::Static {
                ui.label("");
                ui.checkbox(&mut d.gravity, "Gravity");
                ui.end_row();
            }
        }
        Study::Thermal => {
            for (title, kind) in [("Temperature", 0), ("Heat (W)", 1), ("Convection", 2)] {
                ui.label(title);
                let r = ui.button("+ Add");
                crate::ui::mark(ui, ("sim_add", title), r.rect);
                if r.clicked() {
                    let (sets, init) = match kind {
                        0 => (&mut d.loads, [20.0, 0.0, 0.0]),
                        1 => (&mut d.heat, [10.0, 0.0, 0.0]),
                        _ => (&mut d.convection, [10.0, 20.0, 0.0]),
                    };
                    sets.push(FaceSet::scalar(Vec::new(), init));
                    let i = sets.len() - 1;
                    let slot = [Slot::Load(i), Slot::Heat(i), Slot::Convection(i)][kind];
                    clicks.push((
                        slot,
                        fields::RowClick {
                            activate: true,
                            clear: false,
                        },
                    ));
                }
                ui.end_row();
                let n = [d.loads.len(), d.heat.len(), d.convection.len()][kind];
                for i in 0..n {
                    let slot = [Slot::Load(i), Slot::Heat(i), Slot::Convection(i)][kind];
                    let c = fields::row(
                        ui,
                        app,
                        d,
                        slot,
                        &format!("    {}", slot.label(d.study)),
                        "Click here, then the faces",
                    );
                    clicks.push((slot, c));
                    let (set, labels): (&mut FaceSet, &[&str]) = match kind {
                        0 => (&mut d.loads[i], &["°C"]),
                        1 => (&mut d.heat[i], &["W"]),
                        _ => (&mut d.convection[i], &["W/m²K", "ambient °C"]),
                    };
                    ui.label("");
                    ui.horizontal(|ui| {
                        for (k, l) in labels.iter().enumerate() {
                            ui.add(egui::DragValue::new(&mut set.value[k]).speed(1.0));
                            ui.label(*l);
                        }
                    });
                    ui.end_row();
                }
            }
        }
    }
    if let Some(i) = remove {
        d.loads.remove(i);
        d.active = None;
    }
    if d.study == Study::Generative {
        heading(ui, "DESIGN CRITERIA");
        ui.label("Objective");
        ui.label("Maximize Stiffness").on_hover_text(
            "The stiffest shape for the mass target; the outcome reports its safety factor",
        );
        ui.end_row();
        ui.label("Mass target");
        let r = ui
            .add(egui::Slider::new(&mut d.volume_fraction, 0.1..=0.9).text("of the design space"));
        crate::ui::mark(ui, ("sim_dialog", "volume_fraction"), r.rect);
        ui.end_row();
        ui.label("Material");
        let from = d
            .preserves
            .first()
            .and_then(|b| cad_api::parse_body_id(&json!(b)).ok())
            .map(|b| app.session.document.body_material(b).name.clone());
        let shown = match &d.material {
            Some(k) => cad_doc::material::find(k).map_or(k.clone(), |m| m.name.clone()),
            None => format!(
                "From preserve ({})",
                from.clone().unwrap_or_else(|| "none".into())
            ),
        };
        egui::ComboBox::from_id_salt("sim_material")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut d.material, None, "From preserve");
                for m in cad_doc::material::library() {
                    ui.selectable_value(&mut d.material, Some(m.key.to_string()), &m.name);
                }
            });
        ui.end_row();
        ui.label("Manufacturing");
        ui.label("Unrestricted");
        ui.end_row();
    }
    let r = |ui: &mut egui::Ui, d: &mut SimDialog| {
        ui.label("Resolution");
        ui.add(egui::Slider::new(&mut d.resolution, 8.0..=96.0).text("elements"))
            .on_hover_text("Elements along the longest side: more is finer and slower");
        ui.end_row();
    };
    r(ui, d);
    if d.study == Study::Generative {
        ui.label("Iterations");
        ui.add(
            egui::DragValue::new(&mut d.iterations)
                .speed(1.0)
                .range(1.0..=200.0),
        );
        ui.end_row();
    }
}

/// A one-line report of a study's answer.
pub fn summary(v: &Value) -> String {
    let v = if v.get("optimization").is_some() {
        &v["optimization"]
    } else if v["feature"].get("metrics").is_some() {
        &v["feature"]["metrics"]
    } else {
        v
    };
    let mut parts = Vec::new();
    for (k, label, unit) in [
        ("mass_g", "mass", "g"),
        ("max_von_mises_mpa", "max stress", "MPa"),
        ("max_displacement_mm", "max displacement", "mm"),
        ("safety_factor", "safety factor", ""),
        ("min_temperature", "min", "°C"),
        ("max_temperature", "max", "°C"),
        ("volume_fraction", "volume kept", ""),
    ] {
        if let Some(x) = v[k].as_f64() {
            parts.push(format!("{label} {x:.4} {unit}").trim_end().to_string());
        }
    }
    if let Some(f) = v["frequencies_hz"].as_array() {
        let fs: Vec<String> = f
            .iter()
            .filter_map(Value::as_f64)
            .map(|x| format!("{x:.1}"))
            .collect();
        parts.push(format!("frequencies {} Hz", fs.join(", ")));
    }
    parts.join(" · ")
}

/// Blue → cyan → green → yellow → red.
fn rainbow(t: f64) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0) as f32;
    let stops = [
        [0.15, 0.25, 0.9],
        [0.1, 0.75, 0.95],
        [0.2, 0.8, 0.3],
        [0.95, 0.85, 0.15],
        [0.9, 0.15, 0.1],
    ];
    let x = t * 4.0;
    let i = (x.floor() as usize).min(3);
    let f = x - i as f32;
    let (a, b) = (stops[i], stops[i + 1]);
    [
        a[0] + (b[0] - a[0]) * f,
        a[1] + (b[1] - a[1]) * f,
        a[2] + (b[2] - a[2]) * f,
    ]
}

/// Draws the result on its body (replacing its mesh with a coloured one).
pub fn decorate(app: &mut CadApp, frame: &mut FrameData) {
    canvas::decorate(app, frame);
    let Some(view) = &app.session.simulation else {
        return;
    };
    let Some(c) = app.scene.bodies.get(&view.body) else {
        return;
    };
    if app.session.document.is_body_hidden(view.body) {
        return;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (c.ptr, c.key, &view.title, view.values.len()).hash(&mut h);
    view.min.to_bits().hash(&mut h);
    view.max.to_bits().hash(&mut h);
    let key = h.finish() | (1 << 63);
    if app.sim_uploaded != Some(key) {
        let span = (view.max - view.min).max(1e-30);
        let mut vertices = Vec::new();
        for f in &c.mesh.faces {
            for (p, n) in f.positions.iter().zip(&f.normals) {
                let v = view
                    .grid
                    .nearest_solid(*p)
                    .map_or(view.min, |e| view.values[e]);
                let col = rainbow((v - view.min) / span);
                vertices.push(MeshVertex {
                    pos: [p.x as f32, p.y as f32, p.z as f32],
                    normal: [n.x as f32, n.y as f32, n.z as f32],
                    color: [col[0], col[1], col[2], 1.0],
                });
            }
        }
        frame.uploads.push(MeshUpload {
            key,
            vertices,
            indices: c.indices.clone(),
            edges: Vec::new(),
        });
        app.sim_uploaded = Some(key);
    }
    frame.keep.push(key);
    let body_key = c.key;
    for d in frame.draws.iter_mut() {
        if d.key == body_key && d.range.is_none() {
            d.key = key;
        }
    }
}

/// The colour scale of the shown result, bottom left of the viewport.
fn legend(app: &mut CadApp, ctx: &egui::Context) {
    let Some(view) = &app.session.simulation else {
        return;
    };
    let (title, unit, min, max) = (view.title.clone(), view.unit, view.min, view.max);
    let rect = app.viewport_rect;
    if !rect.is_finite() || !rect.is_positive() {
        return;
    }
    let mut clear = false;
    egui::Area::new(egui::Id::new("sim_legend"))
        .fixed_pos(rect.left_bottom() + egui::vec2(16.0, -190.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.label(egui::RichText::new(&title).strong());
                let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 120.0), egui::Sense::hover());
                let steps = 24;
                for i in 0..steps {
                    let t0 = i as f32 / steps as f32;
                    let c = rainbow(1.0 - t0 as f64 - 0.5 / steps as f64);
                    let y0 = r.top() + t0 * r.height();
                    ui.painter().rect_filled(
                        egui::Rect::from_min_max(
                            egui::pos2(r.left(), y0),
                            egui::pos2(r.right(), y0 + r.height() / steps as f32 + 0.5),
                        ),
                        0.0,
                        egui::Color32::from_rgb(
                            (c[0] * 255.0) as u8,
                            (c[1] * 255.0) as u8,
                            (c[2] * 255.0) as u8,
                        ),
                    );
                }
                let font = egui::FontId::proportional(11.0);
                let text = ui.visuals().text_color();
                ui.painter().text(
                    r.right_top() + egui::vec2(6.0, 0.0),
                    egui::Align2::LEFT_TOP,
                    format!("{max:.4} {unit}"),
                    font.clone(),
                    text,
                );
                ui.painter().text(
                    r.right_bottom() + egui::vec2(6.0, 0.0),
                    egui::Align2::LEFT_BOTTOM,
                    format!("{min:.4} {unit}"),
                    font,
                    text,
                );
                if ui.small_button("Clear result").clicked() {
                    clear = true;
                }
            });
        });
    if clear {
        let _ = app.run("simulate.clear", json!({}));
    }
}

#[cfg(test)]
mod tests;

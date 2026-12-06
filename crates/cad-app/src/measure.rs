//! The Measure tool (INSPECT > Measure, key `I`): click one or two
//! things, read what they measure. In model mode a click takes a vertex
//! (near an edge's end), an edge or a face, Shift+click the whole body; in a
//! sketch it takes the sketch point or curve under the cursor. A third pick
//! starts a new measurement with it as the first selection.
//!
//! The numbers come from `inspect.measure` (`cad_api`, geometry in
//! `cad_brep::measure`). The Measure window shows each selection and the
//! results at the chosen precision; clicking a value copies it. A dashed
//! line joins the closest points on the canvas. It runs beside the other
//! tools: `Esc`, Close or `I` again end it.

use crate::app::CadApp;
use crate::pick::Hit;
use cad_api::{body_id_to_string, name_to_string};
use cad_math::{DVec2, DVec3};
use egui::{Color32, Pos2, Rect, RichText, Stroke};
use serde_json::{Value, json};

/// One pick.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    /// The selection as `inspect.measure` takes it.
    pub sel: Value,
    /// What it is, for the window.
    pub label: String,
}

/// The open Measure tool.
#[derive(Clone, Debug, PartialEq)]
pub struct MeasureState {
    /// The picks (at most two).
    pub picks: Vec<Pick>,
    /// The result of `inspect.measure` for them.
    pub result: Option<Value>,
    /// Why the picks could not be measured.
    pub error: Option<String>,
    /// Decimal places shown.
    pub precision: usize,
}

impl Default for MeasureState {
    fn default() -> Self {
        Self {
            picks: Vec::new(),
            result: None,
            error: None,
            precision: 3,
        }
    }
}

/// Starts the tool, or ends it when it runs (`I`, the ribbon button). What
/// is selected when it starts is measured (its first two faces, edges or
/// bodies), as a tool dialog takes its selection.
pub fn toggle(app: &mut CadApp) {
    if app.measure.take().is_none() {
        app.measure = Some(MeasureState {
            precision: app.session.document.settings().length_precision as usize,
            ..Default::default()
        });
        let s = &app.session.selection;
        let reference = |b: cad_doc::BodyId, n: cad_brep::TopoName| {
            format!("{}/{}", body_id_to_string(b), name_to_string(n))
        };
        let mut picks: Vec<Pick> = Vec::new();
        for f in &s.faces {
            picks.push(Pick {
                sel: json!({"face": reference(f.body, f.name)}),
                label: "Face".into(),
            });
        }
        for e in &s.edges {
            picks.push(Pick {
                sel: json!({"edge": reference(e.body, e.name)}),
                label: "Edge".into(),
            });
        }
        for b in &s.bodies {
            picks.push(Pick {
                sel: json!({"body": body_id_to_string(*b)}),
                label: format!("Body {}", app.session.body_name(*b)),
            });
        }
        picks.truncate(2);
        let any = !picks.is_empty();
        if let Some(m) = &mut app.measure {
            m.picks = picks;
        }
        if any {
            refresh(app);
        }
        app.status = "Measure: click one or two objects (Shift+click: a whole body)".into();
    } else {
        app.reset_status();
    }
}

/// Adds a pick: the second completes a measurement, a third starts anew.
pub fn add(app: &mut CadApp, pick: Pick) {
    let Some(m) = &mut app.measure else {
        return;
    };
    if m.picks.len() >= 2 {
        m.picks.clear();
    }
    m.picks.push(pick);
    refresh(app);
}

/// Runs `inspect.measure` for the picks.
pub fn refresh(app: &mut CadApp) {
    let Some(m) = &app.measure else {
        return;
    };
    let mut args = json!({});
    if let Some(a) = m.picks.first() {
        args["a"] = a.sel.clone();
    }
    if let Some(b) = m.picks.get(1) {
        args["b"] = b.sel.clone();
    }
    let out =
        (!m.picks.is_empty()).then(|| cad_api::execute(&mut app.session, "inspect.measure", &args));
    if let Some(m) = &mut app.measure {
        match out {
            Some(Ok(v)) => {
                m.result = Some(v);
                m.error = None;
            }
            Some(Err(e)) => {
                m.result = None;
                m.error = Some(e.to_string());
            }
            None => {
                m.result = None;
                m.error = None;
            }
        }
    }
}

/// A click in model mode: the vertex near the cursor on the edge hit, the
/// edge, the face, or with Shift the body.
pub fn click_model(app: &mut CadApp, hit: Option<Hit>, cursor: Option<DVec2>, shift: bool) {
    let Some(h) = hit else {
        return;
    };
    let Some(body) = app.session.document.body(h.body).cloned() else {
        return;
    };
    let b = body_id_to_string(h.body);
    if shift {
        add(
            app,
            Pick {
                sel: json!({"body": b}),
                label: format!("Body {}", app.session.body_name(h.body)),
            },
        );
        return;
    }
    if let Some(eid) = h.edge
        && let Some(edge) = body.edges.get(eid)
    {
        // An end of the edge within a few pixels is the vertex.
        let px = |p: DVec3| app.camera.project(p).map(|(s, _)| s);
        let near_end = [edge.start, edge.end].into_iter().find(|v| {
            let p = body.vertices[*v].point;
            match (px(p), cursor) {
                (Some(s), Some(c)) => s.distance(c) <= 8.0,
                _ => false,
            }
        });
        let pick = match near_end {
            Some(v) => Pick {
                sel: json!({"vertex": format!("{b}/{}", name_to_string(body.vertices[v].name))}),
                label: "Vertex".into(),
            },
            None => Pick {
                sel: json!({"edge": format!("{b}/{}", name_to_string(edge.name))}),
                label: "Edge".into(),
            },
        };
        add(app, pick);
        return;
    }
    if let Some(fid) = h.face
        && let Some(face) = body.faces.get(fid)
    {
        add(
            app,
            Pick {
                sel: json!({"face": format!("{b}/{}", name_to_string(face.name))}),
                label: "Face".into(),
            },
        );
    }
}

/// A click in a sketch: the sketch point or curve under the cursor.
pub fn click_sketch(app: &mut CadApp) {
    let Some(sketch) = app.session.active_sketch else {
        return;
    };
    let Some(id) = app.sketch.hover_point.or(app.sketch.hover_entity) else {
        return;
    };
    let kind = app
        .sketch_ref()
        .and_then(|sk| sk.entities.get(&id).map(|e| e.kind_name()))
        .unwrap_or("Entity");
    add(
        app,
        Pick {
            sel: json!({"entity": id.0, "sketch": sketch.0}),
            label: format!("Sketch {kind}"),
        },
    );
}

fn fmt(v: f64, precision: usize) -> String {
    format!("{v:.precision$}")
}

/// A value row: name and value; a click on the value copies it.
fn row(ui: &mut egui::Ui, name: &str, text: String) {
    ui.label(RichText::new(name).weak());
    let r = ui
        .add(egui::Label::new(RichText::new(&text).monospace()).sense(egui::Sense::click()))
        .on_hover_text("Click to copy");
    crate::ui::mark(ui, ("measure", name.to_string()), r.rect);
    if r.clicked() {
        ui.ctx().copy_text(text);
    }
    ui.end_row();
}

/// The rows of one selection's own measurements.
fn info_rows(ui: &mut egui::Ui, info: &Value, p: usize, settings: cad_doc::DocumentSettings) {
    let length = |value| length_text(value, p, settings);
    let num = |k: &str| info[k].as_f64();
    let pt = |k: &str| {
        info[k].as_array().map(|a| {
            let c = |i: usize| a.get(i).and_then(Value::as_f64).unwrap_or(0.0);
            (c(0), c(1), c(2))
        })
    };
    if let Some((x, y, z)) = pt("position") {
        row(ui, "X", length(x));
        row(ui, "Y", length(y));
        row(ui, "Z", length(z));
    }
    for (k, name, unit) in [
        ("length", "Length", "mm"),
        ("radius", "Radius", "mm"),
        ("diameter", "Diameter", "mm"),
        ("area", "Area", "mm²"),
        ("loop_length", "Loop Length", "mm"),
        ("volume", "Volume", "mm³"),
    ] {
        if let Some(v) = num(k) {
            let power = if unit == "mm²" {
                2
            } else if unit == "mm³" {
                3
            } else {
                1
            };
            let suffix = if power == 2 {
                "²"
            } else if power == 3 {
                "³"
            } else {
                ""
            };
            row(
                ui,
                name,
                format!(
                    "{} {}{suffix}",
                    fmt(v / settings.length_unit.millimeters().powi(power), p),
                    settings.length_unit.symbol()
                ),
            );
        }
    }
    if let Some((x, y, z)) = pt("center") {
        row(
            ui,
            "Center",
            format!(
                "{}, {}, {} {}",
                fmt(x / settings.length_unit.millimeters(), p),
                fmt(y / settings.length_unit.millimeters(), p),
                fmt(z / settings.length_unit.millimeters(), p),
                settings.length_unit.symbol()
            ),
        );
    }
}

/// The Measure window.
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut m) = app.measure.take() else {
        return;
    };
    let settings = app.session.document.settings();
    let mut open = true;
    let mut close = false;
    let mut clear = false;
    let mut drop: Option<usize> = None;
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Measure, "measure_window");
    egui::Window::new("Measure")
        .id(egui::Id::new("measure_window"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .default_width(260.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Precision");
                egui::ComboBox::from_id_salt("measure_precision")
                    .selected_text(format!("0.{}", "0".repeat(m.precision)))
                    .show_ui(ui, |ui| {
                        for p in 0..=9 {
                            let text = if p == 0 {
                                "0".to_string()
                            } else {
                                format!("0.{}", "0".repeat(p))
                            };
                            ui.selectable_value(&mut m.precision, p, text);
                        }
                    });
                let r = ui
                    .button("Clear Selection")
                    .on_hover_text("Start a new measurement");
                crate::ui::mark(ui, ("measure", "Clear Selection".to_string()), r.rect);
                if r.clicked() {
                    clear = true;
                }
            });
            // The two selections as fields: what each holds, its × clears
            // it.
            egui::Grid::new("measure_fields")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    for i in 0..2 {
                        let pick = m.picks.get(i);
                        let text = pick.map_or("Select".to_string(), |p| p.label.clone());
                        let c = crate::tool_dialog::selection_row(
                            ui,
                            if i == 0 { "a" } else { "b" },
                            i,
                            if i == 0 { "Selection 1" } else { "Selection 2" },
                            &text,
                            m.picks.len() == i || i == 1 && m.picks.len() == 2,
                            pick.is_some(),
                            "Click an object in the viewport (Shift+click: a whole body)",
                        );
                        if c.clear {
                            drop = Some(i);
                        }
                    }
                });
            ui.separator();
            let p = m.precision;
            let length = |value| length_text(value, p, settings);
            match &m.result {
                None if m.picks.is_empty() => {
                    ui.label(RichText::new("Click an object to measure").weak());
                }
                None => {}
                Some(r) => {
                    egui::Grid::new("measure_results")
                        .num_columns(2)
                        .spacing([12.0, 4.0])
                        .show(ui, |ui| {
                            if let Some(d) = r["distance"].as_f64() {
                                row(ui, "Distance", length(d));
                            }
                            if let Some(a) = r["angle"].as_f64() {
                                row(ui, "Angle", settings.format(cad_doc::Value::deg(a)));
                            }
                            for (k, name) in [
                                ("center_distance", "Center Distance"),
                                ("min_distance", "Min Distance"),
                                ("max_distance", "Max Distance"),
                            ] {
                                if let Some(v) = r[k].as_f64() {
                                    row(ui, name, length(v));
                                }
                            }
                            if let Some(d) = r["delta"].as_array() {
                                let c = |i: usize| d.get(i).and_then(Value::as_f64).unwrap_or(0.0);
                                row(ui, "Delta X", length(c(0)));
                                row(ui, "Delta Y", length(c(1)));
                                row(ui, "Delta Z", length(c(2)));
                            }
                        });
                    for (i, key) in ["a", "b"].into_iter().enumerate() {
                        let Some(pick) = m.picks.get(i) else { continue };
                        ui.separator();
                        ui.label(
                            RichText::new(format!("Selection {} · {}", i + 1, pick.label)).strong(),
                        );
                        egui::Grid::new(("measure_sel", i))
                            .num_columns(2)
                            .spacing([12.0, 4.0])
                            .show(ui, |ui| info_rows(ui, &r[key], p, settings));
                    }
                    if m.picks.len() == 1 {
                        ui.label(RichText::new("Click a second object").weak().small());
                    }
                }
            }
            if let Some(e) = &m.error {
                ui.colored_label(Color32::from_rgb(255, 120, 100), e.as_str());
            }
            ui.separator();
            let r = ui.button("Close");
            crate::ui::mark(ui, ("measure", "Close".to_string()), r.rect);
            if r.clicked() {
                close = true;
            }
        });
    if clear {
        m.picks.clear();
        m.result = None;
        m.error = None;
    }
    let dropped = drop.is_some_and(|i| i < m.picks.len());
    if let Some(i) = drop.filter(|i| *i < m.picks.len()) {
        m.picks.remove(i);
    }
    if open && !close {
        app.measure = Some(m);
        if dropped {
            refresh(app);
        }
    } else {
        app.reset_status();
    }
}

/// The dashed line between the closest points, with the distance.
pub fn draw(app: &CadApp, painter: &egui::Painter, rect: Rect, ppp: f32) {
    let Some(m) = &app.measure else {
        return;
    };
    let Some(r) = &m.result else {
        return;
    };
    let pts: Vec<Pos2> = r["points"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let c = |i: usize| p.get(i).and_then(Value::as_f64);
            let w = DVec3::new(c(0)?, c(1)?, c(2)?);
            let (s, _) = app.camera.project(w)?;
            let pos = egui::pos2(rect.min.x + s.x as f32 / ppp, rect.min.y + s.y as f32 / ppp);
            pos.is_finite().then_some(pos)
        })
        .collect();
    let ink = Color32::from_rgb(255, 200, 70);
    if let [a, b] = pts.as_slice() {
        painter.extend(egui::Shape::dashed_line(
            &[*a, *b],
            Stroke::new(1.5, ink),
            6.0,
            4.0,
        ));
        if let Some(d) = r["distance"].as_f64() {
            let mid = a.lerp(*b, 0.5);
            let text = length_text(d, m.precision, app.session.document.settings());
            let galley =
                painter.layout_no_wrap(text, egui::FontId::proportional(12.0), Color32::WHITE);
            let at = mid + egui::vec2(8.0, -galley.size().y - 4.0);
            painter.rect_filled(
                Rect::from_min_size(
                    at - egui::vec2(4.0, 2.0),
                    galley.size() + egui::vec2(8.0, 4.0),
                ),
                3.0,
                Color32::from_rgba_unmultiplied(24, 28, 34, 220),
            );
            painter.galley(at, galley, Color32::WHITE);
        }
    }
    for p in &pts {
        painter.circle_stroke(*p, 4.5, Stroke::new(2.0, ink));
    }
}

fn length_text(value: f64, precision: usize, settings: cad_doc::DocumentSettings) -> String {
    format!(
        "{} {}",
        fmt(value / settings.length_unit.millimeters(), precision),
        settings.length_unit.symbol()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{self, new_app};

    fn press(h: &mut headless::Headless, app: &mut CadApp, key: egui::Key) {
        let ev = |pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        h.app_frame_with(app, vec![ev(true)]);
        h.app_frame_with(app, vec![ev(false)]);
    }

    #[test]
    fn i_starts_measure_and_model_picks_measure_faces_edges_and_vertices() {
        let (mut h, mut app) = new_app(1.0);
        app.run(
            "model.box",
            json!({"corner": [0, 0, 0], "size": [10, 20, 30]}),
        )
        .unwrap();
        // The new box is selected: Measure would start measuring it.
        app.session.selection.clear();
        h.settle(&mut app, 2);
        press(&mut h, &mut app, egui::Key::I);
        assert!(app.measure.is_some(), "I starts Measure");
        let (bid, body) = app
            .session
            .document
            .bodies()
            .iter()
            .next()
            .map(|(k, v)| (*k, v.clone()))
            .unwrap();
        let face = |n: f64| {
            body.faces
                .iter()
                .find(|(_, f)| match &f.surface {
                    cad_geom::Surface::Plane(p) => {
                        let z = if f.same_sense { p.frame.z } else { -p.frame.z };
                        (z.z - n).abs() < 1e-9
                    }
                    _ => false,
                })
                .map(|(id, _)| id)
                .unwrap()
        };
        let hit = |face: Option<cad_brep::FaceId>, edge: Option<cad_brep::EdgeId>| {
            Some(Hit {
                body: bid,
                face,
                edge,
                point: DVec3::ZERO,
                t: 1.0,
            })
        };
        click_model(&mut app, hit(Some(face(1.0)), None), None, false);
        click_model(&mut app, hit(Some(face(-1.0)), None), None, false);
        let m = app.measure.clone().unwrap();
        assert_eq!(m.picks.len(), 2);
        let r = m.result.expect("measured");
        assert!((r["distance"].as_f64().unwrap() - 30.0).abs() < 1e-9, "{r}");
        h.settle(&mut app, 2);
        assert!(crate::ui::marked(&h.ctx, ("measure", "Distance".to_string())).is_some());
        assert!(crate::ui::marked(&h.ctx, ("measure", "Area".to_string())).is_some());
        // A third pick starts again: an edge, or its vertex when the cursor
        // is at its end; Shift takes the body.
        let (eid, edge) = body.edges.iter().next().unwrap();
        let end = app
            .camera
            .project(body.vertices[edge.start].point)
            .map(|(s, _)| s);
        click_model(&mut app, hit(None, Some(eid)), end, false);
        let m = app.measure.clone().unwrap();
        assert_eq!(m.picks.len(), 1);
        assert_eq!(m.picks[0].label, "Vertex");
        click_model(&mut app, hit(Some(face(1.0)), None), None, true);
        let r = app.measure.clone().unwrap().result.unwrap();
        assert!(
            (r["b"]["volume"].as_f64().unwrap() - 6000.0).abs() < 1e-6,
            "{r}"
        );
        // Clear Selection, then Esc ends the tool.
        h.settle(&mut app, 2);
        let clear = crate::ui::marked(&h.ctx, ("measure", "Clear Selection".to_string())).unwrap();
        for _ in 0..40 {
            h.app_frame_with(
                &mut app,
                vec![headless::pointer_move(clear.center().x, clear.center().y)],
            );
        }
        h.app_frame_with(
            &mut app,
            vec![headless::pointer_button(
                clear.center().x,
                clear.center().y,
                true,
            )],
        );
        h.app_frame_with(
            &mut app,
            vec![headless::pointer_button(
                clear.center().x,
                clear.center().y,
                false,
            )],
        );
        assert!(app.measure.as_ref().unwrap().picks.is_empty());
        app.escape();
        assert!(app.measure.is_none());
    }

    #[test]
    fn measure_in_a_sketch_takes_the_sketch_entities() {
        let (mut h, mut app) = new_app(1.0);
        headless::enter_sketch(&mut h, &mut app);
        let line = |app: &mut CadApp, a: [f64; 2], b: [f64; 2]| {
            app.run("sketch.line", json!({"start": a, "end": b}))
                .unwrap()["entities"][0]
                .as_u64()
                .unwrap()
        };
        let a = line(&mut app, [0.0, 0.0], [40.0, 0.0]);
        line(&mut app, [0.0, 15.0], [40.0, 15.0]);
        h.settle(&mut app, 2);
        press(&mut h, &mut app, egui::Key::I);
        assert!(app.measure.is_some());
        // The sketch tools are set aside: picks go to Measure.
        app.sketch.hover_entity = Some(cad_sketch::EntityId(a as u32));
        app.sketch.hover_point = None;
        click_sketch(&mut app);
        let m = app.measure.clone().unwrap();
        assert_eq!(m.picks[0].label, "Sketch Line");
        let r = m.result.unwrap();
        assert!(
            (r["a"]["length"].as_f64().unwrap() - 40.0).abs() < 1e-9,
            "{r}"
        );
        // I again ends it, and the sketch tool is still there.
        press(&mut h, &mut app, egui::Key::I);
        assert!(app.measure.is_none());
        assert!(app.session.active_sketch.is_some());
    }
}

//! MODIFY > Physical Material and Appearance: a library window beside the
//! viewport with a Bodies field (`crate::tool_dialog`'s contract: it starts
//! with the bodies of the selection, a face or an edge standing for its
//! body; while the window is open a click in the viewport adds or removes a
//! body; its × and Clear All empty it). Clicking an entry applies it to the
//! field's bodies through `material.assign` / `material.appearance` (one
//! undo step each).

use crate::app::CadApp;
use cad_doc::BodyId;
use cad_doc::material::{self, Appearance};
use serde_json::json;

/// The open material window.
#[derive(Clone, Debug, Default)]
pub struct MaterialWindow {
    /// Appearance (true) or Physical Material (false).
    pub appearance: bool,
    /// Search text.
    pub filter: String,
    /// The bodies an entry applies to (the window's Bodies field).
    pub bodies: Vec<BodyId>,
}

/// Opens the window (Physical Material or Appearance), its Bodies field
/// holding the bodies of the selection (a face or an edge stands for its
/// body).
pub fn open(app: &mut CadApp, appearance: bool) {
    crate::dialogs::Dialog::commit_open(app);
    let bodies = app.session.selection.bodies_or_owners();
    app.material_window = Some(MaterialWindow {
        appearance,
        filter: String::new(),
        bodies,
    });
    app.status = format!(
        "{}: click bodies in the viewport (a face of one will do), then an entry",
        if appearance {
            "Appearance"
        } else {
            "Physical Material"
        }
    );
}

/// A click in the viewport while the window is open: the body under the
/// pointer (a face or an edge stands for it) joins the Bodies field, or
/// leaves it when it was there.
pub fn click(app: &mut CadApp, hit: Option<crate::pick::Hit>) {
    let Some(h) = hit else {
        return;
    };
    let name = app.session.body_name(h.body);
    let Some(w) = &mut app.material_window else {
        return;
    };
    if let Some(i) = w.bodies.iter().position(|b| *b == h.body) {
        w.bodies.remove(i);
    } else {
        w.bodies.push(h.body);
    }
    let n = w.bodies.len();
    app.status = format!(
        "{name}: {} bod{} for the material",
        n,
        if n == 1 { "y" } else { "ies" }
    );
}

fn swatch(ui: &mut egui::Ui, a: &Appearance) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
    let c = |x: f32| (x.clamp(0.0, 1.0) * 255.0) as u8;
    let fill = egui::Color32::from_rgb(c(a.color[0]), c(a.color[1]), c(a.color[2]));
    ui.painter().rect_filled(r, 3.0, fill);
    if a.metallic > 0.5 {
        // A highlight stripe for metals.
        ui.painter().line_segment(
            [
                r.left_top() + egui::vec2(3.0, 12.0),
                r.left_top() + egui::vec2(12.0, 3.0),
            ],
            egui::Stroke::new(2.0, egui::Color32::from_white_alpha(140)),
        );
    }
}

/// Shows the window while it is open.
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut w) = app.material_window.take() else {
        return;
    };
    let mut open = true;
    let mut apply: Option<Option<String>> = None;
    let mut clear = false;
    // What the Bodies field holds (bodies gone since are dropped).
    w.bodies.retain(|b| app.session.document.body(*b).is_some());
    let bodies = w.bodies.clone();
    let field = match bodies.as_slice() {
        [] => "Select".to_string(),
        [one] => app.session.body_name(*one),
        many => format!("{} bodies", many.len()),
    };
    let title = if w.appearance {
        "Appearance"
    } else {
        "Physical Material"
    };
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Materials, "material_window");
    // The list scrolls within the room under the window's corner, so the
    // window stays inside the viewport.
    let bottom = if app.viewport_rect.is_positive() {
        app.viewport_rect.bottom()
    } else {
        ctx.content_rect().bottom()
    };
    // The rest of the window (title, bodies, fields, buttons) takes about
    // 240 points.
    let room = bottom - corner.y - crate::app::VIEWPORT_MARGIN - 240.0;
    let list = egui::ScrollArea::vertical().max_height(room.clamp(120.0, 420.0));
    egui::Window::new(title)
        .id(egui::Id::new("material_window"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .default_width(280.0)
        .show(ctx, |ui| {
            egui::Grid::new("material_fields")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    let c = crate::tool_dialog::selection_row(
                        ui,
                        "bodies",
                        0,
                        "Bodies",
                        &field,
                        true,
                        !bodies.is_empty(),
                        "Click bodies in the viewport (a face of one will do) to add or remove \
                         them",
                    );
                    clear |= c.clear;
                });
            ui.horizontal(|ui| {
                ui.label("Search");
                ui.text_edit_singleline(&mut w.filter);
            });
            let current = bodies.first().map(|b| {
                if w.appearance {
                    app.session
                        .document
                        .assigned_appearance(*b)
                        .map(str::to_string)
                        .unwrap_or_else(|| "(from material)".into())
                } else {
                    app.session.document.body_material(*b).name
                }
            });
            match current {
                Some(c) => ui.label(egui::RichText::new(format!("In use: {c}")).weak()),
                None => ui.label(
                    egui::RichText::new("Click bodies in the viewport, then an entry to apply it")
                        .weak(),
                ),
            };
            ui.separator();
            let needle = w.filter.trim().to_ascii_lowercase();
            let shown =
                |name: &str| needle.is_empty() || name.to_ascii_lowercase().contains(&needle);
            list.show(ui, |ui| {
                let mut row = |ui: &mut egui::Ui,
                               key: &str,
                               name: &str,
                               a: &Appearance,
                               tip: String| {
                    if !shown(name) {
                        return;
                    }
                    ui.horizontal(|ui| {
                        swatch(ui, a);
                        let r = ui
                            .add_enabled(!bodies.is_empty(), egui::Button::new(name).frame(false))
                            .on_hover_text(tip);
                        crate::ui::mark(ui, ("material", key.to_string()), r.rect);
                        if r.clicked() {
                            apply = Some(Some(key.to_string()));
                        }
                    });
                };
                if w.appearance {
                    ui.strong("Paints and finishes");
                    for (k, n, a) in material::paints() {
                        row(ui, k, n, a, String::new());
                    }
                    ui.add_space(6.0);
                    ui.strong("Materials");
                }
                let custom = app.session.document.custom_materials().to_vec();
                let mut categories: Vec<&str> = Vec::new();
                for m in material::library() {
                    if !categories.contains(&m.category.as_str()) {
                        categories.push(&m.category);
                    }
                }
                for cat in categories {
                    egui::CollapsingHeader::new(cat)
                        .default_open(true)
                        .show(ui, |ui| {
                            for m in material::library().iter().filter(|m| m.category == cat) {
                                let tip = format!(
                                    "{:.2} g/cm³ · E {:.0} MPa · yield {:.0} MPa",
                                    m.density, m.youngs_modulus, m.yield_strength
                                );
                                row(ui, &m.key, &m.name, &m.appearance, tip);
                            }
                        });
                }
                if !custom.is_empty() {
                    egui::CollapsingHeader::new("In this design")
                        .default_open(true)
                        .show(ui, |ui| {
                            for m in &custom {
                                row(ui, &m.key, &m.name, &m.appearance, String::new());
                            }
                        });
                }
            });
            ui.separator();
            if ui
                .add_enabled(!bodies.is_empty(), egui::Button::new("Reset to default"))
                .clicked()
            {
                apply = Some(None);
            }
        });
    if clear {
        w.bodies.clear();
    }
    if let Some(choice) = apply {
        let ids: Vec<String> = bodies
            .iter()
            .map(|b| cad_api::body_id_to_string(*b))
            .collect();
        let key = choice.unwrap_or_else(|| "default".into());
        let r = if w.appearance {
            app.run(
                "material.appearance",
                json!({"bodies": ids, "appearance": key}),
            )
        } else {
            app.run("material.assign", json!({"bodies": ids, "material": key}))
        };
        // `run` puts any error in the status bar.
        let _ = r;
    }
    if open {
        app.material_window = Some(w);
    }
}

#[cfg(test)]
mod tests {
    use crate::headless::{new_app, pointer_button, pointer_move};
    use crate::ui::{marked, run_action};
    use crate::ui_design as d;
    use serde_json::json;

    #[test]
    fn picking_a_material_assigns_it_and_the_body_renders_with_its_look() {
        let (mut h, mut app) = new_app(1.0);
        let r = app
            .run(
                "model.box",
                json!({"corner": [0.0, 0.0, 0.0], "size": [10, 10, 10]}),
            )
            .unwrap();
        let body = cad_api::parse_body_id(&r["feature"]["created"][0]).expect("the box's body id");
        app.session.selection.bodies = vec![body];
        run_action(&mut app, d::MATERIAL.action);
        h.settle(&mut app, 3);
        let entry =
            marked(&h.ctx, ("material", "aluminum_6061".to_string())).expect("Aluminum listed");
        let p = entry.center();
        h.app_frame_with(&mut app, vec![pointer_move(p.x, p.y)]);
        h.app_frame_with(&mut app, vec![pointer_button(p.x, p.y, true)]);
        h.app_frame_with(&mut app, vec![pointer_button(p.x, p.y, false)]);
        h.settle(&mut app, 2);
        assert_eq!(
            app.session.document.body_material(body).key,
            "aluminum_6061"
        );
        // Unselected, the body is drawn metallic with the material's colour.
        app.session.selection.clear();
        let frame = app.build_frame();
        let look = app.session.document.body_appearance(body).unwrap();
        assert!(frame.objects.iter().any(|o| o.extra[2] == 1.0
            && o.extra[3] == look.roughness
            && o.color[0] == look.color[0]));
        // The Appearance window lists paints.
        run_action(&mut app, d::APPEARANCE.action);
        h.settle(&mut app, 3);
        assert!(marked(&h.ctx, ("material", "paint_red".to_string())).is_some());
    }
}

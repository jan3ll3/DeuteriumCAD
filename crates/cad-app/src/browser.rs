//! The browser panel (left): the Origin, Bodies, Sketches and Construction
//! folders with light bulbs, and the Parameters entry.
//!
//! Every body, sketch, construction plane and origin item has a light bulb at
//! the left of its name and each folder has one on its row. A click shows or
//! hides the item; a folder's bulb shows or hides all its items and is dimmed
//! while they differ; the name of a hidden item is drawn dimmed. The bulbs go
//! through the commands `body.visibility`, `sketch.visibility` and
//! `feature.visibility` (saved with the document); the origin items are user
//! interface state ([`crate::visibility::OriginVisibility`]). The sketch being
//! edited is always shown, so its bulb is lit and cannot be clicked.
//!
//! A click on the name of a body, sketch, construction plane, canvas or decal
//! selects it, and with Shift or Ctrl adds it to the selection or takes it
//! out; a component's name selects its bodies. A press on a name is a click
//! however long the button is held, as long as the pointer stays within the
//! drag threshold, and the keys count when held at the press or the release
//! ([`crate::press::clicked`]).

use crate::app::CadApp;
use crate::dialogs::{Dialog, run_named};
use crate::ui::{feature_context_menu, mark};
use crate::visibility::{Bulb, ORIGIN_AXES, ORIGIN_PLANES, bulb_button};
use cad_api::body_id_to_string;
use cad_doc::{BodyId, FeatureId, FeatureKind};
use egui::RichText;
use serde_json::json;

fn name_text(ui: &egui::Ui, name: &str, dimmed: bool) -> RichText {
    RichText::new(name).color(if dimmed {
        ui.visuals().weak_text_color()
    } else {
        ui.visuals().text_color()
    })
}

/// Space between a row's light bulb and its name, beyond the item spacing.
const ROW_PAD: f32 = 3.0;

/// Rows whose names can be clicked (a selectable label has padding of its
/// own) keep the names of all rows in one column.
fn row_padding(ui: &mut egui::Ui) {
    ui.spacing_mut().button_padding.x = ROW_PAD;
}

/// Browser panel (left).
pub fn show(app: &mut CadApp, root: &mut egui::Ui) {
    if crate::appearance::dock_stub(root, "Browser", &mut app.appearance.browser, "left") {
        return;
    }
    egui::Panel::left("browser")
        .frame(crate::appearance::panel_frame(root))
        .resizable(true)
        .default_size(244.0)
        .min_size(180.0)
        .max_size(480.0)
        .show(root, |ui| {
            crate::appearance::panel_heading(
                ui,
                "Design browser",
                "Browser",
                &mut app.appearance.browser,
            );
            egui::ScrollArea::vertical().show(ui, |ui| {
                origin_folder(app, ui);
                bodies_folder(app, ui);
                sketches_folder(app, ui);
                construction_folder(app, ui);
                components_folder(app, ui);
                crate::design_ui::sensors_folder(app, ui);
                images_folder(app, ui, cad_doc::ImageKind::Canvas);
                images_folder(app, ui, cad_doc::ImageKind::Decal);
                crate::analysis_ui::browser_folder(app, ui);
                let n = app.session.document.parameters().len();
                if ui
                    .selectable_label(false, RichText::new(format!("Parameters ({n})")).strong())
                    .clicked()
                {
                    app.dialog = Some(Dialog::parameters(&app.session));
                }
            });
        });
}

/// What a folder row shows.
struct Folder {
    /// Stable id of the folder (keeps its open state).
    id: &'static str,
    /// Text of the row.
    title: String,
    /// Open the first time it is shown.
    default_open: bool,
    /// The folder's light bulb.
    bulb: Bulb,
    /// The bulb can be clicked (not in an empty folder).
    enabled: bool,
    /// The things in it, for the bulb's tooltip.
    what: &'static str,
}

/// A folder: an arrow, its light bulb and its name, with `rows` indented
/// below while it is open. A click on the bulb calls `on_bulb` with whether
/// to show (true) or hide everything in it.
fn folder(
    app: &mut CadApp,
    ui: &mut egui::Ui,
    f: Folder,
    on_bulb: impl FnOnce(&mut CadApp, bool),
    rows: impl FnOnce(&mut CadApp, &mut egui::Ui),
) {
    let id = ui.make_persistent_id(("browser_folder", f.id));
    let state = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        id,
        f.default_open,
    );
    let (mut bulb_clicked, mut title_clicked) = (false, false);
    let mut header = state.show_header(ui, |ui| {
        let r = bulb_button(ui, f.bulb, f.enabled);
        mark(ui, ("bulb", format!("folder:{}", f.id)), r.rect);
        let r = if f.enabled {
            let tip = if f.bulb.click_shows() {
                format!("Show all {}", f.what)
            } else {
                format!("Hide all {}", f.what)
            };
            r.on_hover_text(tip)
        } else {
            r
        };
        bulb_clicked = r.clicked();
        let title = egui::Label::new(RichText::new(&f.title).strong()).sense(egui::Sense::click());
        let title = ui.add(title);
        mark(ui, ("folder", f.id), title.rect);
        title_clicked = title.clicked();
    });
    if title_clicked {
        header.toggle();
    }
    if bulb_clicked {
        on_bulb(app, f.bulb.click_shows());
    }
    header.body(|ui| rows(app, ui));
}

fn origin_folder(app: &mut CadApp, ui: &mut egui::Ui) {
    let folder_row = Folder {
        id: "Origin",
        title: "Origin".into(),
        default_open: false,
        bulb: app.origin.bulb(),
        enabled: true,
        what: "origin planes and axes",
    };
    folder(
        app,
        ui,
        folder_row,
        |app, shown| app.origin.set_all(shown),
        |app, ui| {
            // The command layer calls the third plane "ZX".
            for (i, (name, plane)) in ORIGIN_PLANES.iter().zip(["XY", "YZ", "ZX"]).enumerate() {
                ui.horizontal(|ui| {
                    let shown = app.origin.planes[i];
                    let r = bulb_button(ui, Bulb::shown(shown), true);
                    mark(ui, ("bulb", format!("origin:{name}")), r.rect);
                    let tip = format!("{} the {name} plane", if shown { "Hide" } else { "Show" });
                    if r.on_hover_text(tip).clicked() {
                        app.origin.planes[i] = !shown;
                    }
                    ui.add_space(ROW_PAD);
                    ui.label(name_text(ui, &format!("{name} plane"), !shown));
                    if ui
                        .small_button("sketch")
                        .on_hover_text("New sketch on this plane")
                        .clicked()
                    {
                        let _ = app.run("sketch.create", json!({"plane": plane}));
                        app.enter_sketch_view();
                    }
                });
            }
            for (i, name) in ORIGIN_AXES.iter().enumerate() {
                ui.horizontal(|ui| {
                    let shown = app.origin.axes[i];
                    let r = bulb_button(ui, Bulb::shown(shown), true);
                    mark(ui, ("bulb", format!("origin:{name} axis")), r.rect);
                    let tip = format!("{} the {name} axis", if shown { "Hide" } else { "Show" });
                    if r.on_hover_text(tip).clicked() {
                        app.origin.axes[i] = !shown;
                    }
                    ui.add_space(ROW_PAD);
                    ui.label(name_text(ui, &format!("{name} axis"), !shown));
                });
            }
        },
    );
}

fn bodies_folder(app: &mut CadApp, ui: &mut egui::Ui) {
    // (id, name, hidden, faces, mesh triangles and face groups, surface)
    let bodies: Vec<(BodyId, String, bool, usize, Option<MeshCounts>, bool)> = app
        .session
        .document
        .bodies()
        .iter()
        .map(|(id, b)| {
            (
                *id,
                app.session.body_name(*id),
                app.session.document.is_body_hidden(*id),
                b.faces.len(),
                b.mesh.as_ref().map(|m| MeshCounts {
                    triangles: m.triangle_count(),
                    groups: b.mesh_groups.as_ref().map(|g| g.count),
                }),
                b.is_sheet(),
            )
        })
        .collect();
    let folder_row = Folder {
        id: "Bodies",
        title: format!("Bodies ({})", bodies.len()),
        default_open: true,
        bulb: Bulb::of_items(bodies.iter().map(|b| !b.2)),
        enabled: !bodies.is_empty(),
        what: "bodies",
    };
    folder(
        app,
        ui,
        folder_row,
        |app, shown| app.set_all_bodies_visible(shown),
        |app, ui| {
            for (id, name, hidden, faces, mesh, sheet) in bodies {
                body_row(app, ui, id, &name, hidden, faces, mesh, sheet);
            }
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn body_row(
    app: &mut CadApp,
    ui: &mut egui::Ui,
    id: BodyId,
    name: &str,
    hidden: bool,
    faces: usize,
    mesh: Option<MeshCounts>,
    sheet: bool,
) {
    ui.horizontal(|ui| {
        row_padding(ui);
        let r = bulb_button(ui, Bulb::shown(!hidden), true);
        mark(
            ui,
            ("bulb", format!("body:{}", body_id_to_string(id))),
            r.rect,
        );
        if r.on_hover_text(if hidden { "Show" } else { "Hide" })
            .clicked()
        {
            app.set_body_visible(id, hidden);
        }
        // Surface bodies get their own icon.
        if sheet {
            let (rect, r) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            crate::icons::paint(
                ui.painter(),
                rect,
                crate::icons::Icon::Patch,
                ui.visuals().text_color(),
            );
            mark(
                ui,
                ("surface_icon", format!("body:{}", body_id_to_string(id))),
                rect,
            );
            r.on_hover_text("Surface body (no volume)");
        }
        // While a tool dialog's body field is active the row shows whether
        // the field holds the body, and a click on it gives it to the field
        // (DLG-09), as a click on the body in the viewport does.
        let field = crate::tool_dialog::body_field(app);
        let selected = match &field {
            Some(held) => held.contains(&id),
            None => app.session.selection.bodies.contains(&id),
        };
        let label = ui.selectable_label(selected, name_text(ui, name, hidden));
        mark(
            ui,
            ("row", format!("body:{}", body_id_to_string(id))),
            label.rect,
        );
        let click = crate::press::clicked(&label);
        if field.is_some() && click.is_some() {
            crate::tool_dialog::give_body(app, id);
        } else if let Some(keys) = click {
            let extend = keys.extend();
            if !extend {
                app.session.selection.clear();
            }
            if selected && extend {
                app.session.selection.bodies.retain(|b| *b != id);
            } else {
                app.session.selection.bodies.push(id);
            }
            app.session.revision += 1;
        }
        label.context_menu(|ui| {
            if ui.button("Rename").clicked() {
                app.dialog = Some(Dialog::Rename {
                    feature: None,
                    body: Some(id),
                    text: name.to_string(),
                });
                ui.close();
            }
            if ui
                .button(if hidden { "Show" } else { "Hide" })
                .on_hover_text("The light bulb (V)")
                .clicked()
            {
                app.set_body_visible(id, hidden);
                ui.close();
            }
            if ui.button("Measure").clicked() {
                app.session.selection.clear();
                app.session.selection.bodies.push(id);
                run_named(app, "body.info");
                ui.close();
            }
            if ui.button("Export…").clicked() {
                app.session.selection.clear();
                app.session.selection.bodies.push(id);
                app.export_dialog();
                ui.close();
            }
            if mesh.is_some() {
                ui.separator();
                if ui
                    .button("Mesh Info")
                    .on_hover_text("Triangles, area, volume and holes")
                    .clicked()
                {
                    app.session.selection.clear();
                    app.session.selection.bodies.push(id);
                    run_named(app, "mesh.info");
                    ui.close();
                }
                if ui
                    .button("Generate Face Groups")
                    .on_hover_text("Divide the mesh into regions that Convert Mesh follows")
                    .clicked()
                {
                    app.session.selection.clear();
                    app.session.selection.bodies.push(id);
                    run_named(app, "mesh.face_groups");
                    ui.close();
                }
                if ui
                    .button("Convert Mesh")
                    .on_hover_text("A B-rep body from the mesh: prismatic or faceted")
                    .clicked()
                {
                    app.session.selection.clear();
                    app.session.selection.bodies.push(id);
                    run_named(app, "mesh.convert");
                    ui.close();
                }
            }
            if ui
                .add(egui::Button::new("Delete").shortcut_text("Del"))
                .clicked()
            {
                // The Delete key's path (`edit.delete`): a Remove feature.
                app.session.selection.clear();
                app.session.selection.bodies.push(id);
                app.delete_selection();
                ui.close();
            }
        });
        let count = match mesh {
            Some(m) => m.label(),
            None => format!("{faces} f"),
        };
        ui.label(RichText::new(count).weak().small());
    });
}

/// What the browser row of a mesh body shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MeshCounts {
    triangles: usize,
    /// Face groups, once Generate Face Groups has run.
    groups: Option<u32>,
}

impl MeshCounts {
    /// "mesh · 12 tris" and, with face groups, " · 6 groups".
    fn label(&self) -> String {
        let mut s = format!("mesh · {}", triangle_count_text(self.triangles));
        if let Some(g) = self.groups {
            s += &format!(" · {g} group{}", if g == 1 { "" } else { "s" });
        }
        s
    }
}

/// "12 tris", "176k tris", "4.2M tris".
pub fn triangle_count_text(t: usize) -> String {
    if t >= 1_000_000 {
        format!("{:.1}M tris", t as f64 / 1e6)
    } else if t >= 10_000 {
        format!("{}k tris", t / 1000)
    } else {
        format!("{t} tris")
    }
}

/// A click on the name of a sketch or construction plane selects it; with
/// Shift or Ctrl (`keys`, held at the press or the release) it joins the
/// selection (or leaves it), so `V` and the context menu can act on
/// several.
fn select_feature(app: &mut CadApp, id: FeatureId, keys: crate::press::Keys) {
    if keys.extend() {
        let features = &mut app.session.selection.features;
        match features.iter().position(|f| *f == id) {
            Some(i) => {
                features.remove(i);
            }
            None => features.push(id),
        }
        app.session.revision += 1;
    } else {
        let _ = app.run("select.set", json!({"features": [id.0]}));
    }
}

fn sketches_folder(app: &mut CadApp, ui: &mut egui::Ui) {
    // Name, suppressed, and shown (the sketch being edited always is).
    let sketches: Vec<(FeatureId, String, bool, bool)> = app
        .session
        .document
        .features()
        .iter()
        .filter(|f| matches!(f.kind, FeatureKind::Sketch(_)))
        .map(|f| {
            (
                f.id,
                f.name.clone(),
                f.suppressed,
                app.sketch_is_shown(f.id),
            )
        })
        .collect();
    let folder_row = Folder {
        id: "Sketches",
        title: format!("Sketches ({})", sketches.len()),
        default_open: true,
        bulb: Bulb::of_items(sketches.iter().map(|s| s.3)),
        enabled: !sketches.is_empty(),
        what: "sketches",
    };
    folder(
        app,
        ui,
        folder_row,
        |app, shown| app.set_all_sketches_visible(shown),
        |app, ui| {
            for (id, name, suppressed, shown) in sketches {
                sketch_row(app, ui, id, &name, suppressed, shown);
            }
        },
    );
}

fn sketch_row(
    app: &mut CadApp,
    ui: &mut egui::Ui,
    id: FeatureId,
    name: &str,
    suppressed: bool,
    shown: bool,
) {
    ui.horizontal(|ui| {
        row_padding(ui);
        let active = app.session.active_sketch == Some(id);
        let r = bulb_button(ui, Bulb::shown(shown), !active);
        mark(ui, ("bulb", format!("sketch:{}", id.0)), r.rect);
        let tip = if active {
            "Shown while it is being edited"
        } else if shown {
            "Hide"
        } else {
            "Show"
        };
        if r.on_hover_text(tip).clicked() {
            app.set_feature_visible(id, !shown);
        }
        let selected = app.session.selection.features.contains(&id);
        let r = ui.selectable_label(
            selected || active,
            name_text(ui, name, suppressed || !shown),
        );
        mark(ui, ("row", format!("sketch:{}", id.0)), r.rect);
        // An open Extrude or Revolve takes all the sketch's profiles
        // (PRO-04); otherwise the click selects the sketch.
        if let Some(keys) = crate::press::clicked(&r)
            && !crate::dialogs::sketch_pick(app, id)
        {
            select_feature(app, id, keys);
        }
        if r.double_clicked() {
            let _ = app.run("sketch.activate", json!({"id": id.0}));
            app.enter_sketch_view();
        }
        feature_context_menu(app, &r, id);
        // A fully constrained sketch is marked with a red lock.
        if fully_constrained(app, id) {
            let (rect, lock) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            crate::icons::paint(
                ui.painter(),
                rect,
                crate::icons::Icon::Fix,
                egui::Color32::from_rgb(225, 70, 60),
            );
            mark(ui, ("lock", format!("sketch:{}", id.0)), rect);
            lock.on_hover_text("Fully constrained");
        }
    });
}

/// Is the sketch fully constrained: solved, no degree of freedom left, and
/// some geometry of its own (not only the origin and projections)?
pub fn fully_constrained(app: &CadApp, id: FeatureId) -> bool {
    let Some(solved) = app.session.document.solved_sketch(id) else {
        return false;
    };
    let sk = &solved.sketch;
    solved.solve.status == cad_sketch::SolveStatus::Ok
        && solved.solve.dof == 0
        && sk.entities.keys().any(|e| !sk.is_reference(*e))
}

/// The Components folder: each component with its bulb (its bodies), a
/// pin when grounded and a dot when active; a click selects its bodies.
fn components_folder(app: &mut CadApp, ui: &mut egui::Ui) {
    let rows = crate::assemble_ui::component_rows(app);
    if rows.is_empty() {
        return;
    }
    let doc = &app.session.document;
    // Every component's bodies at once (a large assembly has hundreds).
    let mut by = doc.bodies_by_component();
    let bodies_of: Vec<Vec<cad_doc::BodyId>> = rows
        .iter()
        .map(|r| by.remove(&r.0).unwrap_or_default())
        .collect();
    let shown: Vec<bool> = bodies_of
        .iter()
        .map(|b| b.iter().any(|b| !doc.is_body_hidden(*b)))
        .collect();
    let folder_row = Folder {
        id: "Components",
        title: format!("Components ({})", rows.len()),
        default_open: true,
        bulb: Bulb::of_items(shown.iter().copied()),
        enabled: true,
        what: "components",
    };
    let ids: Vec<u32> = rows.iter().map(|r| r.0).collect();
    folder(
        app,
        ui,
        folder_row,
        move |app, on| {
            for id in &ids {
                for b in app.session.document.component_bodies(*id) {
                    app.set_body_visible(b, on);
                }
            }
        },
        |app, ui| {
            let selection: std::collections::HashSet<cad_doc::BodyId> =
                app.session.selection.bodies.iter().copied().collect();
            for (((id, name, grounded, active), on), bodies) in
                rows.into_iter().zip(shown).zip(bodies_of)
            {
                ui.horizontal(|ui| {
                    row_padding(ui);
                    let r = bulb_button(ui, Bulb::shown(on), true);
                    mark(ui, ("bulb", format!("component:{id}")), r.rect);
                    if r.on_hover_text(if on { "Hide" } else { "Show" }).clicked() {
                        for b in &bodies {
                            app.set_body_visible(*b, !on);
                        }
                    }
                    let mut text = name.clone();
                    if grounded {
                        text.push_str("  📌");
                    }
                    if active {
                        text.push_str("  ⏺");
                    }
                    let selected =
                        !bodies.is_empty() && bodies.iter().all(|b| selection.contains(b));
                    let r = ui.selectable_label(selected, name_text(ui, &text, !on));
                    mark(ui, ("row", format!("component:{id}")), r.rect);
                    if crate::press::clicked(&r).is_some() {
                        crate::assemble_ui::select_component(app, id);
                    }
                    r.context_menu(|ui| {
                        let act = if active {
                            "Activate Design"
                        } else {
                            "Activate Component"
                        };
                        if ui.button(act).clicked() {
                            let c = if active { json!(null) } else { json!(id) };
                            let _ = app.run("component.activate", json!({"component": c}));
                            ui.close();
                        }
                        let g = if grounded { "Unground" } else { "Ground" };
                        if ui.button(g).clicked() {
                            let _ = app.run(
                                "component.edit",
                                json!({"component": id, "grounded": !grounded}),
                            );
                            ui.close();
                        }
                        if ui.button("Delete Component").clicked() {
                            let _ = app.run("component.delete", json!({"component": id}));
                            ui.close();
                        }
                    });
                });
            }
        },
    );
}

/// The Canvases or Decals folder: one row per image with its bulb.
fn images_folder(app: &mut CadApp, ui: &mut egui::Ui, kind: cad_doc::ImageKind) {
    let doc = &app.session.document;
    let items: Vec<(FeatureId, String, bool)> = doc
        .def()
        .features
        .iter()
        .filter(|f| matches!(&f.kind, FeatureKind::Image(im) if im.kind == kind))
        .map(|f| (f.id, f.name.clone(), !doc.is_feature_hidden(f.id)))
        .collect();
    if items.is_empty() {
        return;
    }
    let (id, what) = match kind {
        cad_doc::ImageKind::Canvas => ("Canvases", "canvases"),
        cad_doc::ImageKind::Decal => ("Decals", "decals"),
    };
    let folder_row = Folder {
        id,
        title: format!("{id} ({})", items.len()),
        default_open: true,
        bulb: Bulb::of_items(items.iter().map(|p| p.2)),
        enabled: true,
        what,
    };
    let ids: Vec<FeatureId> = items.iter().map(|i| i.0).collect();
    folder(
        app,
        ui,
        folder_row,
        move |app, shown| {
            for id in &ids {
                app.set_feature_visible(*id, shown);
            }
        },
        |app, ui| {
            for (id, name, shown) in items {
                ui.horizontal(|ui| {
                    row_padding(ui);
                    let r = bulb_button(ui, Bulb::shown(shown), true);
                    mark(ui, ("bulb", format!("image:{}", id.0)), r.rect);
                    if r.on_hover_text(if shown { "Hide" } else { "Show" })
                        .clicked()
                    {
                        app.set_feature_visible(id, !shown);
                    }
                    let selected = app.session.selection.features.contains(&id);
                    let r = ui.selectable_label(selected, name_text(ui, &name, !shown));
                    mark(ui, ("row", format!("image:{}", id.0)), r.rect);
                    if let Some(keys) = crate::press::clicked(&r) {
                        select_feature(app, id, keys);
                    }
                    feature_context_menu(app, &r, id);
                });
            }
        },
    );
}

fn construction_folder(app: &mut CadApp, ui: &mut egui::Ui) {
    let planes: Vec<(FeatureId, String, bool)> = app
        .construction_ids()
        .into_iter()
        .filter_map(|id| {
            let f = app.session.document.feature(id)?;
            Some((
                id,
                f.name.clone(),
                !app.session.document.is_feature_hidden(id),
            ))
        })
        .collect();
    if planes.is_empty() {
        return;
    }
    let folder_row = Folder {
        id: "Construction",
        title: format!("Construction ({})", planes.len()),
        default_open: false,
        bulb: Bulb::of_items(planes.iter().map(|p| p.2)),
        enabled: true,
        what: "construction geometry",
    };
    folder(
        app,
        ui,
        folder_row,
        |app, shown| app.set_all_construction_visible(shown),
        |app, ui| {
            for (id, name, shown) in planes {
                ui.horizontal(|ui| {
                    row_padding(ui);
                    let r = bulb_button(ui, Bulb::shown(shown), true);
                    mark(ui, ("bulb", format!("plane:{}", id.0)), r.rect);
                    if r.on_hover_text(if shown { "Hide" } else { "Show" })
                        .clicked()
                    {
                        app.set_feature_visible(id, !shown);
                    }
                    let selected = app.session.selection.features.contains(&id);
                    let r = ui.selectable_label(selected, name_text(ui, &name, !shown));
                    mark(ui, ("row", format!("plane:{}", id.0)), r.rect);
                    if let Some(keys) = crate::press::clicked(&r) {
                        select_feature(app, id, keys);
                    }
                    feature_context_menu(app, &r, id);
                });
            }
        },
    );
}

//! Panels: menu bar, toolbar, browser, properties, timeline, status bar,
//! messages, the navigation gizmo and navigation bar hooks, and context menus.

use crate::app::{CadApp, DisplayMode, PlanePick};
use crate::camera::StandardView;
use crate::dialogs::{Dialog, run_named};
use crate::icons::{self, Icon};
use crate::sketch_mode::{ChamferKind, SketchState, SketchTool, constrain};
use crate::sketch_tools::{
    ArcMode, CircleMode, LineMode, PolygonMode, ProjectMode, RectangleMode, SlotMode, SplineMode,
};
use crate::visibility::Bulb;
use cad_doc::{BodyId, FeatureId, FeatureKind, FeatureStatus};
use cad_sketch::ConstraintTool;
use egui::{Color32, RichText};
use serde_json::json;

/// Remembers where a widget was drawn under `key`, so the headless tests can
/// find and click it ([`marked`]); does nothing outside the tests.
#[inline]
pub fn mark(ui: &egui::Ui, key: impl std::hash::Hash + std::fmt::Debug, rect: egui::Rect) {
    #[cfg(test)]
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(("ui_mark", key)), rect));
    #[cfg(not(test))]
    let _ = (ui, key, rect);
}

/// Where the widget marked with `key` was drawn last.
#[cfg(test)]
pub fn marked(
    ctx: &egui::Context,
    key: impl std::hash::Hash + std::fmt::Debug,
) -> Option<egui::Rect> {
    ctx.data(|d| d.get_temp(egui::Id::new(("ui_mark", key))))
}

fn feature_glyph(kind: &FeatureKind) -> (&'static str, Color32) {
    match kind {
        FeatureKind::Sketch(_) => ("S", Color32::from_rgb(120, 190, 120)),
        FeatureKind::Extrude(_) => ("E", Color32::from_rgb(90, 150, 255)),
        FeatureKind::Revolve(_) => ("R", Color32::from_rgb(90, 150, 255)),
        FeatureKind::Boolean(_) => ("C", Color32::from_rgb(220, 150, 80)),
        FeatureKind::Plane(_) => ("P", Color32::from_rgb(200, 200, 120)),
        FeatureKind::Axis(_) => ("A", Color32::from_rgb(200, 200, 120)),
        FeatureKind::Point(_) => ("·", Color32::from_rgb(200, 200, 120)),
        FeatureKind::Generative(_) => ("G", Color32::from_rgb(120, 200, 160)),
        FeatureKind::Primitive(_) => ("B", Color32::from_rgb(90, 150, 255)),
        FeatureKind::Transform(_) => ("M", Color32::from_rgb(200, 120, 220)),
        FeatureKind::Import(_) => ("I", Color32::from_rgb(150, 150, 150)),
        FeatureKind::ConvertMesh(_) => ("C", Color32::from_rgb(150, 170, 150)),
        FeatureKind::FaceGroups(_) => ("G", Color32::from_rgb(150, 170, 150)),
        FeatureKind::MeshEdit(_) => ("M", Color32::from_rgb(150, 170, 150)),
        FeatureKind::Surface(sf) => (
            match sf {
                cad_doc::SurfaceFeature::Loft { solid: true, .. } => "L",
                _ => "F",
            },
            Color32::from_rgb(240, 160, 70),
        ),
        FeatureKind::Blend(b) => (
            match b.kind {
                cad_doc::BlendKind::Fillet { .. } => "F",
                cad_doc::BlendKind::Chamfer { .. } => "C",
            },
            Color32::from_rgb(200, 120, 220),
        ),
        FeatureKind::Hole(_) => ("H", Color32::from_rgb(90, 150, 255)),
        FeatureKind::Thread(_) => ("T", Color32::from_rgb(90, 150, 255)),
        FeatureKind::BoundaryFill(_) => ("B", Color32::from_rgb(90, 150, 255)),
        FeatureKind::Thin(t) => (
            if t.web { "W" } else { "R" },
            Color32::from_rgb(90, 150, 255),
        ),
        FeatureKind::Joint(_) => ("J", Color32::from_rgb(110, 200, 170)),
        FeatureKind::JointOrigin(_) => ("O", Color32::from_rgb(110, 200, 170)),
        FeatureKind::RigidGroup(_) => ("G", Color32::from_rgb(110, 200, 170)),
        FeatureKind::Form(_) => ("F", Color32::from_rgb(170, 120, 230)),
        FeatureKind::Image(im) => (
            match im.kind {
                cad_doc::ImageKind::Canvas => "C",
                cad_doc::ImageKind::Decal => "D",
            },
            Color32::from_rgb(120, 190, 120),
        ),
        FeatureKind::SurfaceEdit(se) => (
            match se.kind {
                cad_doc::SurfaceEditKind::Ruled { .. } => "R",
                cad_doc::SurfaceEditKind::Extend { .. } => "E",
                cad_doc::SurfaceEditKind::Trim { .. } => "T",
                cad_doc::SurfaceEditKind::Untrim => "U",
                cad_doc::SurfaceEditKind::Fill => "F",
                cad_doc::SurfaceEditKind::DeleteFaces => "D",
            },
            Color32::from_rgb(240, 160, 70),
        ),
        FeatureKind::FaceEdit(fe) => (
            match fe.kind {
                cad_doc::FaceEditKind::Offset { .. } => "O",
                cad_doc::FaceEditKind::Shell { .. } => "H",
                cad_doc::FaceEditKind::Draft { .. } => "D",
                cad_doc::FaceEditKind::Replace { .. } => "R",
                cad_doc::FaceEditKind::Split { .. } => "S",
                cad_doc::FaceEditKind::Silhouette { .. } => "S",
                cad_doc::FaceEditKind::Emboss { .. } => "E",
            },
            Color32::from_rgb(200, 120, 220),
        ),
    }
}

fn status_color(ui: &egui::Ui, s: FeatureStatus) -> Color32 {
    match s {
        FeatureStatus::Ok => ui.visuals().text_color(),
        FeatureStatus::Warning => Color32::from_rgb(255, 200, 100),
        FeatureStatus::Error => Color32::from_rgb(255, 110, 100),
        FeatureStatus::Suppressed => Color32::from_gray(120),
        FeatureStatus::RolledBack => Color32::from_gray(110),
    }
}

/// Menu bar: the logo (the window's title bar names the application), the
/// menus, the workspace tabs, the document and the command search, in one
/// row.
pub fn menu_bar(app: &mut CadApp, root: &mut egui::Ui) {
    let ctx = root.ctx().clone();
    let frame = egui::Frame::new()
        .fill(root.visuals().extreme_bg_color)
        .inner_margin(egui::Margin::symmetric(10, 4));
    egui::Panel::top("menu").frame(frame).show(root, |ui| {
        // The bar is the window's title bar: its empty part moves the window.
        let bar = ui.max_rect().expand2(egui::vec2(10.0, 4.0));
        crate::window_frame::drag_area(ui, bar);
        egui::MenuBar::new().ui(ui, |ui| {
            crate::branding::logo(ui, 18.0);
            ui.separator();
            // Library toggle at the left of the application menus.
            crate::data_panel::toggle_button(app, ui);
            ui.menu_button("File", |ui| {
                if ui.button("Document settings…").clicked() {
                    crate::document_settings::open(app);
                    ui.close();
                }
                if ui.button("New").clicked() {
                    let _ = app.run("document.new", json!({}));
                    app.fit_view();
                    ui.close();
                }
                if ui.button("Open…").clicked() {
                    app.open_dialog();
                    ui.close();
                }
                if ui.button("Recover documents…").clicked() {
                    app.autosave.refresh();
                    app.autosave.dialog_open = true;
                    ui.close();
                }
                if ui
                    .add(egui::Button::new("Save").shortcut_text("Ctrl+S"))
                    .on_hover_text("A new version of the design (or its first save)")
                    .clicked()
                {
                    app.save(false);
                    ui.close();
                }
                if ui
                    .add(egui::Button::new("Save As…").shortcut_text("Ctrl+Shift+S"))
                    .on_hover_text("A new design in the library from this document")
                    .clicked()
                {
                    app.save(true);
                    ui.close();
                }
                if ui
                    .button("Save to File…")
                    .on_hover_text("A plain .cadt file outside the library")
                    .clicked()
                {
                    app.save_to_file();
                    ui.close();
                }
                if ui
                    .button("Upload…")
                    .on_hover_text("Upload .cadt documents into the Data Panel's project or folder")
                    .clicked()
                {
                    crate::data_panel::upload(app);
                    ui.close();
                }
                ui.separator();
                if ui.button("Import STEP / STL / OBJ / 3MF…").clicked() {
                    app.import_dialog();
                    ui.close();
                }
                if ui.button("Insert SVG…").clicked() {
                    crate::insert_drawing::start(app, Some(cad_io::drawing::Format::Svg));
                    ui.close();
                }
                if ui.button("Insert DXF…").clicked() {
                    crate::insert_drawing::start(app, Some(cad_io::drawing::Format::Dxf));
                    ui.close();
                }
                if ui.button("Export STEP / STL / OBJ…").clicked() {
                    app.export_dialog();
                    ui.close();
                }
                if ui.button("Screenshot…").clicked() {
                    run_named(app, "view.screenshot");
                    ui.close();
                }
                ui.separator();
                if ui.button("Quit").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Edit", |ui| {
                if ui
                    .add_enabled(
                        app.session.document.can_undo(),
                        egui::Button::new("Undo").shortcut_text("Ctrl+Z"),
                    )
                    .clicked()
                {
                    let _ = app.run("document.undo", json!({}));
                    ui.close();
                }
                if ui
                    .add_enabled(
                        app.session.document.can_redo(),
                        egui::Button::new("Redo").shortcut_text("Ctrl+Y"),
                    )
                    .clicked()
                {
                    let _ = app.run("document.redo", json!({}));
                    ui.close();
                }
                ui.separator();
                crate::sketch_mode::clipboard::edit_menu(app, ui);
                ui.separator();
                if ui.button("Parameters…").clicked() {
                    app.dialog = Some(Dialog::parameters(&app.session));
                    ui.close();
                }
                if ui.button("Modeling Mode…").clicked() {
                    run_named(app, "document.modeling_mode");
                    ui.close();
                }
                if ui.button("Delete selection").clicked() {
                    app.delete_selection();
                    ui.close();
                }
                ui.separator();
                ui.menu_button("Preferences", |ui| {
                    let mut hide = app.session.prefs.auto_hide_sketch;
                    if ui
                        .checkbox(&mut hide, "Auto hide sketch on feature creation")
                        .on_hover_text(
                            "The first extrude or revolve built on a sketch hides it",
                        )
                        .changed()
                    {
                        let _ = app.run("preferences.set", json!({"auto_hide_sketch": hide}));
                    }
                    ui.separator();
                    if ui.button("Appearance…").clicked() {
                        app.dialog = Some(Dialog::preferences(crate::dialogs::PrefsPage::Appearance));
                        ui.close();
                    }
                    if ui
                        .button("Library…")
                        .on_hover_text("The library hubs: the tabs of the Data Panel")
                        .clicked()
                    {
                        app.dialog = Some(Dialog::preferences(crate::dialogs::PrefsPage::Library));
                        ui.close();
                    }
                    if ui.button("All Preferences…").clicked() {
                        app.dialog = Some(Dialog::preferences(crate::dialogs::PrefsPage::General));
                        ui.close();
                    }
                });
            });
            ui.menu_button("View", |ui| {
                if ui.button("Fit (F)").clicked() {
                    app.fit_view();
                    ui.close();
                }
                for (name, v) in [
                    ("Home", StandardView::Iso),
                    ("Top", StandardView::Top),
                    ("Front", StandardView::Front),
                    ("Right", StandardView::Right),
                    ("Bottom", StandardView::Bottom),
                    ("Back", StandardView::Back),
                    ("Left", StandardView::Left),
                ] {
                    if ui.button(name).clicked() {
                        crate::view_gizmo::standard_view(app, v);
                        ui.close();
                    }
                }
                ui.separator();
                for (mode, name) in DisplayMode::ALL {
                    ui.radio_value(&mut app.display, mode, name);
                }
                ui.separator();
                ui.checkbox(&mut app.camera.ortho, "Orthographic");
                ui.checkbox(&mut app.show_grid, "Grid");
                let mut origin = app.origin.bulb() == Bulb::On;
                if ui
                    .checkbox(&mut origin, "Origin planes and axes")
                    .on_hover_text("All of them; each has its own light bulb in the browser")
                    .changed()
                {
                    app.origin.set_all(origin);
                }
                ui.separator();
                let mut data = app.data_panel.open && app.appearance.data != crate::appearance::DockMode::Hidden;
                if ui
                    .checkbox(&mut data, "Data Panel")
                    .on_hover_text("The library's projects, folders and designs (Ctrl+Alt+P)")
                    .changed()
                {
                    if data != app.data_panel.open {
                        app.data_panel.toggle();
                    }
                    if data {
                        app.appearance.data = crate::appearance::DockMode::Expanded;
                    }
                }
                ui.menu_button("Toolbar and panel layout", |ui| {
                    crate::appearance::layout_settings(app, ui);
                });
                ui.checkbox(&mut app.focus_canvas, "Focus canvas");
                crate::appearance::visibility_toggle(ui, &mut app.show_browser, &mut app.appearance.browser, "Browser");
                crate::appearance::visibility_toggle(ui, &mut app.show_properties, &mut app.appearance.inspector, "Properties");
                crate::appearance::visibility_toggle(ui, &mut app.show_palette, &mut app.appearance.inspector, "Sketch Palette")
                    .on_hover_text("The sketch palette in the side panel: tool and display options, Finish Sketch (sketch mode)");
                crate::appearance::visibility_toggle(ui, &mut app.show_timeline, &mut app.appearance.timeline, "Timeline");
                crate::appearance::visibility_toggle(ui, &mut app.show_messages, &mut app.appearance.messages, "Messages");
                if ui
                    .button("Reset Layout")
                    .on_hover_text(
                        "Show every panel and restore the panel widths",
                    )
                    .clicked()
                {
                    crate::ui_layout::reset(app, &ctx);
                    ui.close();
                }
            });
            ui.menu_button("Appearance", |ui| {
                for theme in crate::appearance::ThemePreset::ALL {
                    if ui.selectable_value(&mut app.appearance.theme, theme, theme.name()).changed() {
                        theme.apply(&ctx);
                    }
                }
                ui.separator();
                if ui.button("Theme and layout settings…").clicked() {
                    app.dialog = Some(Dialog::preferences(crate::dialogs::PrefsPage::Appearance));
                    ui.close();
                }
            });
            let focus = ui.selectable_label(app.focus_canvas, if app.focus_canvas { "Restore UI" } else { "Focus" });
            mark(ui, "focus_canvas", focus.rect);
            if focus.on_hover_text("Temporarily tuck away all toolbars and panels").clicked() {
                app.focus_canvas = !app.focus_canvas;
            }
            ui.menu_button("Help", |ui| {
                if ui.button("Keyboard shortcuts").clicked() {
                    app.dialog = Some(Dialog::Shortcuts);
                    ui.close();
                }
                if ui.button("About").clicked() {
                    app.dialog = Some(Dialog::About);
                    ui.close();
                }
            });
            ui.separator();
            // The workspace tabs (a sketch has its own ribbon and no tabs).
            if app.session.active_sketch.is_none() {
                if app.form.is_some() {
                    crate::form::tab_row(ui);
                } else {
                    ribbon_tabs(app, ui);
                }
                ui.separator();
            }
            let (title, place, out_of_date) = crate::data_panel::document_title(app);
            let r = ui.label(RichText::new(&title).strong());
            mark(ui, "document_title", r.rect);
            if out_of_date {
                ui.label(RichText::new("out of date").color(crate::data_panel::WARN))
                    .on_hover_text(
                        "An older version is open: Save offers Save As Latest, Save As makes a new design",
                    );
            }
            if let Some(p) = place {
                ui.label(RichText::new(p).weak().small());
            }
            crate::data_panel::sync_window_title(app, &ctx);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                crate::window_frame::caption_buttons(ui);
                ui.add_space(8.0);
                let r = ui.add(
                    egui::Button::new(RichText::new("Search commands").weak())
                        .frame(true)
                        .shortcut_text("Space")
                        .min_size(egui::vec2(180.0, 26.0)),
                );
                mark(ui, "header_search", r.rect);
                if r.clicked() {
                    app.palette.open_at(&app.session);
                }
            });
        });
    });
}

/// Height of a ribbon button: an icon above a small caption.
const RIBBON_BUTTON_HEIGHT: f32 = 54.0;
/// Edge of the square icon box.
const RIBBON_ICON_SIZE: f32 = 22.0;
/// Space above the icon.
const RIBBON_PAD_TOP: f32 = 8.0;
/// Space below the caption.
const RIBBON_PAD_BOTTOM: f32 = 7.0;
/// Caption size in points.
const RIBBON_LABEL_SIZE: f32 = 10.5;
/// Space left and right of the caption.
const RIBBON_PAD_X: f32 = 6.0;
/// Narrowest button, so short captions such as "Arc" stay easy targets.
const RIBBON_MIN_WIDTH: f32 = 44.0;

/// A ribbon button: a vector [`Icon`] above a small caption, with a tooltip
/// that appears as soon as the pointer rests on it (see `apply_theme`).
///
/// Most call sites use [`tool_button`]. Build the widget directly for buttons
/// that can be disabled (`ui.add_enabled(cond, RibbonButton::new(..))`) or that
/// need their own fill.
pub struct RibbonButton<'a> {
    icon: Icon,
    label: &'a str,
    tip: &'a str,
    selected: bool,
    fill: Option<Color32>,
}

impl<'a> RibbonButton<'a> {
    /// A button with `label` under `icon`; `tip` is the full description
    /// (with the shortcut, e.g. "Rectangle (R)") shown on hover.
    pub fn new(icon: Icon, label: &'a str, tip: &'a str) -> Self {
        Self {
            icon,
            label,
            tip,
            selected: false,
            fill: None,
        }
    }

    /// Highlights the button, e.g. as the active sketch tool.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Paints the button with a solid fill and light contents.
    pub fn fill(mut self, fill: Color32) -> Self {
        self.fill = Some(fill);
        self
    }
}

impl egui::Widget for RibbonButton<'_> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let enabled = ui.is_enabled();
        let galley = ui.painter().layout_no_wrap(
            self.label.to_owned(),
            egui::FontId::proportional(RIBBON_LABEL_SIZE),
            Color32::PLACEHOLDER,
        );
        let width = (galley.size().x + 2.0 * RIBBON_PAD_X)
            .max(RIBBON_MIN_WIDTH)
            .ceil();
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(width, RIBBON_BUTTON_HEIGHT),
            egui::Sense::click(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, self.selected, self.label)
        });
        if ui.is_rect_visible(rect) {
            let hovered = response.hovered();
            let pressed = response.is_pointer_button_down_on();
            let v = ui.style().interact_selectable(&response, self.selected);
            let (bg, fg) = match self.fill {
                Some(fill) if pressed => (Some(fill.gamma_multiply(0.85)), Color32::WHITE),
                Some(fill) if hovered => (
                    Some(fill.lerp_to_gamma(Color32::WHITE, 0.15)),
                    Color32::WHITE,
                ),
                Some(fill) => (Some(fill), Color32::WHITE),
                None if self.selected || pressed || hovered => (Some(v.bg_fill), v.fg_stroke.color),
                None => (None, v.fg_stroke.color),
            };
            let painter = ui.painter();
            let corner = egui::CornerRadius::same(6);
            if let Some(bg) = bg {
                painter.rect_filled(rect, corner, bg);
            }
            if self.selected && self.fill.is_none() {
                painter.rect_stroke(
                    rect,
                    corner,
                    egui::Stroke::new(1.0, ui.visuals().hyperlink_color),
                    egui::StrokeKind::Inside,
                );
            } else if response.has_focus() {
                painter.rect_stroke(
                    rect,
                    corner,
                    ui.visuals().selection.stroke,
                    egui::StrokeKind::Inside,
                );
            }
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(
                    rect.center().x,
                    rect.top() + RIBBON_PAD_TOP + RIBBON_ICON_SIZE / 2.0,
                ),
                egui::Vec2::splat(RIBBON_ICON_SIZE),
            );
            let icon_ink = if enabled && self.selected && self.fill.is_none() {
                ui.visuals().hyperlink_color
            } else {
                fg
            };
            icons::paint(painter, icon_rect, self.icon, icon_ink);
            let label_pos = egui::pos2(
                rect.center().x - galley.size().x / 2.0,
                rect.bottom() - RIBBON_PAD_BOTTOM - galley.size().y,
            );
            painter.galley(label_pos, galley, fg);
        }
        response
            .on_hover_text(self.tip)
            .on_disabled_hover_text(self.tip)
    }
}

/// Ribbon button that reports clicks; `selected` marks the active tool.
pub fn tool_button(ui: &mut egui::Ui, icon: Icon, label: &str, tip: &str, selected: bool) -> bool {
    ui.add(RibbonButton::new(icon, label, tip).selected(selected))
        .clicked()
}

/// Insert SVG and Insert DXF (the model ribbon's INSERT panel, labelled;
/// small icons in the sketch ribbon): a file chooser, then the placement
/// dialog (`insert_drawing`).
fn insert_drawing_buttons(app: &mut CadApp, ui: &mut egui::Ui, small: bool) {
    use cad_io::drawing::Format;
    let open = app.insert.as_ref().map(|s| s.format);
    let buttons = [
        (
            Format::Svg,
            Icon::InsertSvg,
            "Insert SVG",
            "Insert SVG - place an SVG drawing's curves in a sketch (exact lines, arcs, \
             ellipses and splines; units, scale, healing of gaps)",
        ),
        (
            Format::Dxf,
            Icon::InsertDxf,
            "Insert DXF",
            "Insert DXF - place a DXF drawing's curves in a sketch, by layer, with its units",
        ),
    ];
    let mut add = |ui: &mut egui::Ui, i: usize| {
        let (format, icon, label, tip) = buttons[i];
        let selected = open == Some(format);
        let r = if small {
            ui.add(SmallButton::new(icon, tip).selected(selected))
        } else {
            ui.add(RibbonButton::new(icon, label, tip).selected(selected))
        };
        mark(ui, ("ribbon", label), r.rect);
        if r.clicked() {
            crate::insert_drawing::start(app, Some(format));
        }
    };
    (0..2).for_each(|i| add(ui, i));
}

/// A row of ribbon buttons with its title underneath, followed by a divider
/// as tall as the group.
pub(crate) fn group(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    group_inner(ui, title, add, true);
}

/// The last group of a ribbon: no separator after it (it would only take
/// room at the window's edge).
pub(crate) fn last_group(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    group_inner(ui, title, add, false);
}

fn group_inner(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui), separator: bool) {
    let background = ui.painter().add(egui::Shape::Noop);
    let inner = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let row = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            add(ui);
        });
        let galley = ui.painter().layout_no_wrap(
            title.to_owned(),
            egui::FontId::proportional(9.0),
            Color32::PLACEHOLDER,
        );
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(
                row.response.rect.width().max(galley.size().x),
                galley.size().y,
            ),
            egui::Sense::hover(),
        );
        let pos = egui::pos2(rect.center().x - galley.size().x / 2.0, rect.top());
        ui.painter()
            .galley(pos, galley, ui.visuals().weak_text_color());
    });
    ui.painter().set(
        background,
        egui::Shape::rect_filled(
            inner.response.rect.expand(2.0),
            7.0,
            ui.visuals().faint_bg_color,
        ),
    );
    if !separator {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(9.0, inner.response.rect.height()),
        egui::Sense::hover(),
    );
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
}

/// Toolbar (ribbon).
pub fn toolbar(app: &mut CadApp, root: &mut egui::Ui) {
    if crate::appearance::dock_stub(root, "Ribbon", &mut app.appearance.ribbon, "top") {
        return;
    }
    let frame = egui::Frame::new()
        .fill(root.visuals().panel_fill)
        .inner_margin(egui::Margin::symmetric(8, 8));
    let response = egui::Panel::top("toolbar").frame(frame).show(root, |ui| {
        // Scrolls sideways (the mouse wheel included) instead of clipping when the
        // window is narrower than the ribbon.
        ui.style_mut().always_scroll_the_only_direction = true;
        // A solid bar under the ribbon: a floating one would lie over the
        // group titles and take their clicks.
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        egui::ScrollArea::horizontal()
            .id_salt("toolbar_scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if app.session.active_sketch.is_some() {
                        sketch_ribbon(app, ui);
                    } else if app.form.is_some() {
                        crate::ui_design::form_ribbon(app, ui);
                    } else {
                        match app.ribbon_tab {
                            RibbonTab::Solid => crate::ui_design::solid_ribbon(app, ui),
                            RibbonTab::Surface => crate::ui_design::surface_ribbon(app, ui),
                            RibbonTab::Mesh => crate::ui_design::mesh_ribbon(app, ui),
                            RibbonTab::Utilities => crate::ui_design::utilities_ribbon(app, ui),
                            RibbonTab::Simulation => crate::ui_design::simulation_ribbon(app, ui),
                        }
                    }
                });
            });
        ui.add_space(2.0);
    });
    response.response.context_menu(|ui| {
        for mode in crate::appearance::DockMode::ALL {
            ui.selectable_value(&mut app.appearance.ribbon, mode, mode.name());
        }
    });
}

/// Ribbon shown while a sketch is active: the CREATE and MODIFY panels
/// (tool families behind dropdown buttons, every tool in the panel menus),
/// the constraints and the sketch actions. The modes of the active tool are
/// in the floating sketch palette.
fn sketch_ribbon(app: &mut CadApp, ui: &mut egui::Ui) {
    group_menu(
        app,
        ui,
        "CREATE",
        |app, ui| {
            entry_button(app, ui, &SELECT);
            for family in FAMILIES {
                family_button(app, ui, family);
            }
            entry_button(app, ui, &POINT);
            family_button(app, ui, &PROJECT_FAMILY);
            entry_button(app, ui, &DIMENSION);
        },
        CREATE_MENU,
    );
    group_menu(
        app,
        ui,
        "MODIFY",
        |app, ui| {
            two_rows(ui, 6, MODIFY_BUTTONS.len(), |ui, i| {
                entry_small(app, ui, MODIFY_BUTTONS[i]);
            });
        },
        MODIFY_MENU,
    );
    group(ui, "CONSTRAINTS", |ui| {
        // The panel, in its order: each button applies its constraint
        // to a selection it fits, else starts the tool (pick the geometry,
        // the tool stays until Esc). Two rows of icons.
        // (Normal/Construction is the palette's Linetype, `X` and the
        // right-click menu.)
        let tools = ConstraintTool::PANEL;
        two_rows(ui, 6, tools.len(), |ui, i| {
            let t = tools[i];
            let tip = constrain::tooltip(t);
            let active = app.sketch.tool == SketchTool::Constraint(t);
            let r = ui.add(SmallButton::new(constrain::icon(t), &tip).selected(active));
            mark(ui, ("ribbon", t.name()), r.rect);
            if r.clicked() {
                constrain::start(app, t);
            }
        });
    });
    last_group(ui, "SKETCH", |ui| {
        // (Look At is in the palette's OPTIONS and the navigation bar.)
        // The INSPECT and INSERT panels share one block of
        // small buttons: Measure above, Insert SVG and Insert DXF below; a
        // panel of their own would not fit the default window.
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
            let r = ui.add(
                SmallButton::new(
                    Icon::Measure,
                    "Measure - distance, angle, length, radius between and of the objects you \
                     click (I)",
                )
                .selected(app.measure.is_some()),
            );
            mark(ui, ("ribbon", "Measure"), r.rect);
            if r.clicked() {
                crate::measure::toggle(app);
            }
            ui.horizontal(|ui| insert_drawing_buttons(app, ui, true));
        });
        if tool_button(
            ui,
            Icon::Extrude,
            "Extrude",
            "Extrude - turn the sketch profiles into a solid (E)",
            false,
        ) {
            app.start_extrude();
        }
        let finish = ui.add(
            RibbonButton::new(
                Icon::FinishSketch,
                "Finish Sketch",
                "Finish Sketch - leave sketch mode",
            )
            .fill(Color32::from_rgb(45, 110, 60)),
        );
        mark(ui, ("ribbon", "Finish Sketch"), finish.rect);
        if finish.clicked() {
            run_named(app, "sketch.finish");
        }
    });
}

// ---------------------------------------------------------------------
// Sketch tools as the ribbon presents them
// ---------------------------------------------------------------------

/// What a ribbon button, menu entry or palette row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Activates exactly this sketch tool (mode included).
    Tool(SketchTool),
    /// Activates the Chamfer tool with this type (its settings live in the
    /// modify options, not in the tool).
    Chamfer(ChamferKind),
    /// Opens the Parameters dialog (Change Parameters).
    Parameters,
    /// Runs a `cad-api` command the way the command palette does
    /// ([`crate::dialogs::run_named`]); unavailable while the command is not
    /// registered.
    Command(&'static str),
    /// An application action of the model ribbon.
    App(crate::ui_design::AppAction),
    /// A specified tool DeuteriumCAD does not have yet.
    Unavailable,
}

/// Whether an entry can be used, and the note shown when it cannot: tools
/// whose interaction is not wired to commands yet, and tools DeuteriumCAD lacks.
pub fn availability(action: Action) -> (bool, Option<&'static str>) {
    match action {
        Action::Tool(t) if t.is_wired() => (true, None),
        Action::Chamfer(_) if SketchTool::Chamfer.is_wired() => (true, None),
        Action::Tool(_) | Action::Chamfer(_) => (false, Some("(not wired yet)")),
        Action::Parameters => (true, None),
        Action::Command(name) if cad_api::find_command(name).is_some() => (true, None),
        Action::App(_) => (true, None),
        Action::Command(_) | Action::Unavailable => (false, Some("(not available yet)")),
    }
}

/// [`availability`] in the current state: the MESH tab's commands (those
/// whose only context is a mesh body) also wait for a mesh body, as the
/// mesh tools do.
pub fn availability_in(app: &CadApp, action: Action) -> (bool, Option<&'static str>) {
    let (ok, note) = availability(action);
    if ok
        && let Action::Command(name) = action
        && cad_api::find_command(name)
            .is_some_and(|c| c.contexts == [cad_api::Context::HasMeshBodies])
        && !app.session.document.bodies().values().any(|b| b.is_mesh())
    {
        return (false, Some("(needs a mesh body)"));
    }
    (ok, note)
}

/// Is the entry's tool running (its button shows pressed, its menu row
/// checked)?
pub fn action_active(app: &CadApp, action: Action) -> bool {
    match action {
        Action::Tool(t) => t.same_family(app.sketch.tool),
        Action::Command(name) => crate::ui_design::command_active(app, name),
        Action::App(a) => crate::ui_design::app_active(app, a),
        _ => false,
    }
}

/// Runs what an entry does.
pub fn run_action(app: &mut CadApp, action: Action) {
    match action {
        Action::Tool(t) => app.sketch.set_tool(t),
        Action::Chamfer(kind) => {
            app.sketch.modify.opts.chamfer = kind;
            app.sketch.set_tool(SketchTool::Chamfer);
        }
        Action::Parameters => app.dialog = Some(Dialog::parameters(&app.session)),
        Action::Command(name) => run_named(app, name),
        Action::App(a) => crate::ui_design::run_app(app, a),
        Action::Unavailable => {}
    }
}

/// A sketch tool as it is named and shown.
#[derive(Clone, Copy, Debug)]
pub struct ToolEntry {
    /// What it does.
    pub action: Action,
    /// Its icon.
    pub icon: Icon,
    /// The name, used in menus, the palette and tooltips.
    pub name: &'static str,
    /// Short caption under the ribbon icon.
    pub caption: &'static str,
    /// What to click (tooltip).
    pub tip: &'static str,
    /// Shortcut key, empty for none. Family variants show the family key on
    /// the variant the key activates instead.
    pub key: &'static str,
}

impl ToolEntry {
    const fn key(mut self, key: &'static str) -> Self {
        self.key = key;
        self
    }

    /// The entry with a shortcut key shown.
    pub(crate) const fn with_key(mut self, key: &'static str) -> Self {
        self.key = key;
        self
    }

    /// The tooltip: name, what to click, shortcut and why it is disabled.
    fn tooltip(&self, key: &str) -> String {
        let mut s = format!("{} - {}", self.name, self.tip);
        if !key.is_empty() {
            s.push_str(&format!(" ({key})"));
        }
        if let (_, Some(note)) = availability(self.action) {
            s.push(' ');
            s.push_str(note);
        }
        s
    }
}

const fn tool(
    t: SketchTool,
    icon: Icon,
    name: &'static str,
    caption: &'static str,
    tip: &'static str,
) -> ToolEntry {
    ToolEntry {
        action: Action::Tool(t),
        icon,
        name,
        caption,
        tip,
        key: "",
    }
}

/// A chamfer type: the Chamfer tool with that type chosen.
const fn chamfer_type(
    kind: ChamferKind,
    name: &'static str,
    caption: &'static str,
    tip: &'static str,
) -> ToolEntry {
    ToolEntry {
        action: Action::Chamfer(kind),
        icon: Icon::Chamfer,
        name,
        caption,
        tip,
        key: "",
    }
}

const fn missing(
    icon: Icon,
    name: &'static str,
    caption: &'static str,
    tip: &'static str,
) -> ToolEntry {
    ToolEntry {
        action: Action::Unavailable,
        icon,
        name,
        caption,
        tip,
        key: "",
    }
}

/// Variants of one tool behind a ribbon button with a dropdown.
#[derive(Debug)]
pub struct ToolFamily {
    /// Name of the family (submenu title).
    pub name: &'static str,
    /// Shortcut activating the variant used last, empty for none.
    pub key: &'static str,
    /// The variants in the specified order.
    pub variants: &'static [ToolEntry],
}

impl ToolFamily {
    /// Is `tool` one of the variants (mode ignored)?
    pub fn contains(&self, tool: SketchTool) -> bool {
        self.variants
            .iter()
            .any(|v| matches!(v.action, Action::Tool(t) if t.same_family(tool)))
    }

    /// The key to show next to `v`: the family key on the variant it
    /// activates (the one used last).
    #[cfg(test)]
    fn key_for(&'static self, sketch: &SketchState, v: &ToolEntry) -> &'static str {
        if std::ptr::eq(shown_variant(sketch, self), v) {
            self.key
        } else {
            ""
        }
    }
}

/// The variant on a family's ribbon button: the mode used last;
/// the button keeps the last flyout choice.
pub fn shown_variant(sketch: &SketchState, family: &'static ToolFamily) -> &'static ToolEntry {
    let first = family
        .variants
        .iter()
        .find(|v| matches!(v.action, Action::Tool(_)))
        .unwrap_or(&family.variants[0]);
    let Action::Tool(t) = first.action else {
        return first;
    };
    let remembered = sketch.modes.recall(t);
    family
        .variants
        .iter()
        .find(|v| v.action == Action::Tool(remembered))
        .unwrap_or(first)
}

/// The family the tool belongs to, if it has a dropdown.
pub fn family_of(tool: SketchTool) -> Option<&'static ToolFamily> {
    FAMILIES.into_iter().find(|f| f.contains(tool))
}

pub static SELECT: ToolEntry = tool(
    SketchTool::Select,
    Icon::Select,
    "Select",
    "Select",
    "pick and drag points and curves",
)
.key("Esc");
/// Point has no key (`P` is Project).
pub static POINT: ToolEntry = tool(
    SketchTool::Point,
    Icon::Point,
    "Point",
    "Point",
    "click to place a sketch point",
);
pub static DIMENSION: ToolEntry = tool(
    SketchTool::Dimension,
    Icon::Dimension,
    "Sketch Dimension",
    "Dimension",
    "size a line, circle or arc, or two points; type a value or an expression",
)
.key("D");

pub static LINE: ToolFamily = ToolFamily {
    name: "Line",
    key: "L",
    variants: &[
        tool(
            SketchTool::Line(LineMode::TwoPoint),
            Icon::Line,
            "Line",
            "Line",
            "click the start, then each end point; click the start again to close, or double-click or click the check mark to end the chain (Enter ends the tool); drag from the last point for a tangent arc",
        ),
        tool(
            SketchTool::Line(LineMode::Midpoint),
            Icon::MidpointLine,
            "Midpoint Line",
            "Line",
            "click the midpoint, then an end point",
        ),
    ],
};

pub static RECTANGLE: ToolFamily = ToolFamily {
    name: "Rectangle",
    key: "R",
    variants: &[
        tool(
            SketchTool::Rectangle(RectangleMode::TwoPoint),
            Icon::Rectangle,
            "2-Point Rectangle",
            "2-Point Rect",
            "click two opposite corners",
        ),
        tool(
            SketchTool::Rectangle(RectangleMode::ThreePoint),
            Icon::RectangleThreePoint,
            "3-Point Rectangle",
            "3-Point Rect",
            "click both ends of one edge, then a point for the other side",
        ),
        tool(
            SketchTool::Rectangle(RectangleMode::Center),
            Icon::RectangleCenter,
            "Center Rectangle",
            "Center Rect",
            "click the centre, then a corner",
        ),
    ],
};

pub static CIRCLE: ToolFamily = ToolFamily {
    name: "Circle",
    key: "C",
    variants: &[
        tool(
            SketchTool::Circle(CircleMode::CenterDiameter),
            Icon::Circle,
            "Center Diameter Circle",
            "Center Circle",
            "click the centre, then a point on the circle",
        ),
        tool(
            SketchTool::Circle(CircleMode::TwoPoint),
            Icon::CircleTwoPoint,
            "2-Point Circle",
            "2-Point Circle",
            "click both ends of a diameter",
        ),
        tool(
            SketchTool::Circle(CircleMode::ThreePoint),
            Icon::CircleThreePoint,
            "3-Point Circle",
            "3-Point Circle",
            "click three points on the circle",
        ),
        tool(
            SketchTool::Circle(CircleMode::TwoTangent),
            Icon::CircleTwoTangent,
            "2-Tangent Circle",
            "2-Tangent Circle",
            "click two lines, then a point for the radius",
        ),
        tool(
            SketchTool::Circle(CircleMode::ThreeTangent),
            Icon::CircleThreeTangent,
            "3-Tangent Circle",
            "3-Tangent Circle",
            "click three lines",
        ),
    ],
};

pub static ARC: ToolFamily = ToolFamily {
    name: "Arc",
    key: "",
    variants: &[
        tool(
            SketchTool::Arc(ArcMode::ThreePoint),
            Icon::Arc,
            "3-Point Arc",
            "3-Point Arc",
            "click the start, the end, then a point on the arc",
        ),
        tool(
            SketchTool::Arc(ArcMode::CenterPoint),
            Icon::ArcCenter,
            "Center Point Arc",
            "Center Arc",
            "click the centre, the start, then the end",
        ),
        tool(
            SketchTool::Arc(ArcMode::Tangent),
            Icon::ArcTangent,
            "Tangent Arc",
            "Tangent Arc",
            "click the end of a line or arc, then the end of the arc",
        ),
    ],
};

pub static POLYGON: ToolFamily = ToolFamily {
    name: "Polygon",
    key: "",
    variants: &[
        tool(
            SketchTool::Polygon(PolygonMode::Circumscribed),
            Icon::PolygonCircumscribed,
            "Circumscribed Polygon",
            "Circumscribed",
            "click the centre, then the middle of an edge",
        ),
        tool(
            SketchTool::Polygon(PolygonMode::Inscribed),
            Icon::Polygon,
            "Inscribed Polygon",
            "Inscribed",
            "click the centre, then a vertex",
        ),
        tool(
            SketchTool::Polygon(PolygonMode::Edge),
            Icon::PolygonEdge,
            "Edge Polygon",
            "Edge Polygon",
            "click both ends of one edge, then the side of it the polygon goes on",
        ),
    ],
};

pub static SLOT: ToolFamily = ToolFamily {
    name: "Slot",
    key: "",
    variants: &[
        tool(
            SketchTool::Slot(SlotMode::CenterToCenter),
            Icon::Slot,
            "Center to Center Slot",
            "Slot",
            "click both arc centres, then a point for the width",
        ),
        tool(
            SketchTool::Slot(SlotMode::Overall),
            Icon::SlotOverall,
            "Overall Slot",
            "Overall Slot",
            "click both ends, then a point for the width",
        ),
        tool(
            SketchTool::Slot(SlotMode::CenterPoint),
            Icon::SlotCenterPoint,
            "Center Point Slot",
            "Center Slot",
            "click the slot centre, one arc centre, then a point for the width",
        ),
        tool(
            SketchTool::Slot(SlotMode::ThreePointArc),
            Icon::SlotThreePointArc,
            "3-Point Arc Slot",
            "Arc Slot",
            "click both ends, a point on the arc, then a point for the width",
        ),
        tool(
            SketchTool::Slot(SlotMode::CenterPointArc),
            Icon::SlotCenterPointArc,
            "Center Point Arc Slot",
            "Center Arc Slot",
            "click the centre, both ends, then a point for the width",
        ),
    ],
};

pub static SPLINE: ToolFamily = ToolFamily {
    name: "Spline",
    key: "",
    variants: &[
        tool(
            SketchTool::Spline(SplineMode::FitPoint),
            Icon::Spline,
            "Fit Point Spline",
            "Fit Spline",
            "click the points the curve passes through; the first point again closes it, a double-click or the check mark finishes it (Enter also ends the tool)",
        ),
        tool(
            SketchTool::Spline(SplineMode::ControlPoint),
            Icon::SplineControl,
            "Control Point Spline",
            "CP Spline",
            "click the control points; a double-click or the check mark finishes (Enter also ends the tool)",
        ),
    ],
};

/// The families with a dropdown, in ribbon order.
pub static FAMILIES: [&ToolFamily; 7] =
    [&LINE, &RECTANGLE, &CIRCLE, &ARC, &POLYGON, &SLOT, &SPLINE];

pub static ELLIPSE: ToolEntry = tool(
    SketchTool::Ellipse,
    Icon::Ellipse,
    "Ellipse",
    "Ellipse",
    "click the centre, the end of the major axis, then a point on the ellipse",
);
pub static CONIC: ToolEntry = tool(
    SketchTool::Conic,
    Icon::Conic,
    "Conic Curve",
    "Conic",
    "click both ends, then the apex where the end tangents meet; Tab to type rho (0.5 is a parabola, less an ellipse, more a hyperbola); drag the rho handle of a selected conic to reshape it",
);
pub static TEXT: ToolEntry = tool(
    SketchTool::Text,
    Icon::Text,
    "Text",
    "Text",
    "opens the Text dialog: click two corners of the frame (or pick a curve for Text On Path), type the text and press OK; the text follows its frame or path, Explode Text in the right-click menu turns it into curves",
);
pub static MIRROR: ToolEntry = tool(
    SketchTool::Mirror,
    Icon::Mirror,
    "Mirror",
    "Mirror",
    "select curves, then the mirror line",
);
pub static CIRCULAR_PATTERN: ToolEntry = tool(
    SketchTool::CircularPattern,
    Icon::CircularPattern,
    "Circular Pattern",
    "Circ Pattern",
    "repeat curves around a centre",
);
pub static RECTANGULAR_PATTERN: ToolEntry = tool(
    SketchTool::RectangularPattern,
    Icon::Pattern,
    "Rectangular Pattern",
    "Rect Pattern",
    "repeat curves in rows and columns",
);
/// Project / Include: the first three are the projection tools with their
/// dialog (`crate::sketch_mode::project`).
pub static PROJECT: &[ToolEntry] = &[
    tool(
        SketchTool::Project(ProjectMode::Project),
        Icon::Project,
        "Project",
        "Project",
        "click model edges, vertices, faces, bodies or curves of other sketches to project \
         them onto the sketch plane as linked geometry",
    )
    .key("P"),
    tool(
        SketchTool::Project(ProjectMode::Intersect),
        Icon::Intersect,
        "Intersect",
        "Intersect",
        "click faces or bodies: curves where they cross the sketch plane",
    ),
    tool(
        SketchTool::Project(ProjectMode::Include),
        Icon::Include,
        "Include 3D Geometry",
        "Include 3D",
        "click model edges, vertices or faces lying in the sketch plane to bring them in as \
         they are",
    ),
    missing(
        Icon::Project,
        "Project To Surface",
        "To Surface",
        "curves projected onto a face",
    ),
    missing(
        Icon::Project,
        "Intersection Curve",
        "Intersection",
        "curves where faces cross",
    ),
    missing(
        Icon::Project,
        "Spun Profile",
        "Spun Profile",
        "the outline of a body turned about an axis",
    ),
    missing(
        Icon::Project,
        "Isoparametric Curve",
        "Isocurve",
        "a parameter line of a face",
    ),
];

/// Project / Include as a ribbon split button: Project on the button, the
/// whole family in its dropdown (as in the CREATE menu). Not one of
/// [`FAMILIES`]: the projection tools take their options in their dialog,
/// not in the palette.
pub static PROJECT_FAMILY: ToolFamily = ToolFamily {
    name: "Project / Include",
    key: "P",
    variants: PROJECT,
};

pub static FILLET: ToolEntry = tool(
    SketchTool::Fillet,
    Icon::Fillet,
    "Fillet",
    "Fillet",
    "click two curves that meet at a corner, then set the radius",
);
pub static CHAMFER: ToolEntry = tool(
    SketchTool::Chamfer,
    Icon::Chamfer,
    "Chamfer",
    "Chamfer",
    "click two lines that meet at a corner, then set the distances",
);
/// Chamfer types.
pub static CHAMFERS: &[ToolEntry] = &[
    chamfer_type(
        ChamferKind::EqualDistance,
        "Equal Distance Chamfer",
        "Equal Chamfer",
        "the same distance on both lines",
    ),
    chamfer_type(
        ChamferKind::DistanceAngle,
        "Distance And Angle Chamfer",
        "Angle Chamfer",
        "a distance and an angle",
    ),
    chamfer_type(
        ChamferKind::TwoDistances,
        "Two Distance Chamfer",
        "Two Distance",
        "a distance on each line",
    ),
];
pub static TRIM: ToolEntry = tool(
    SketchTool::Trim,
    Icon::Trim,
    "Trim",
    "Trim",
    "click the part of a curve to remove",
);
pub static EXTEND: ToolEntry = tool(
    SketchTool::Extend,
    Icon::Extend,
    "Extend",
    "Extend",
    "click near the end of a curve to lengthen it to the next curve",
);
pub static BREAK: ToolEntry = tool(
    SketchTool::Break,
    Icon::Break,
    "Break",
    "Break",
    "click a curve where it should be split",
);
pub static SCALE: ToolEntry = tool(
    SketchTool::Scale,
    Icon::Scale,
    "Sketch Scale",
    "Scale",
    "select curves, a base point and a scale factor",
);
pub static OFFSET: ToolEntry = tool(
    SketchTool::Offset,
    Icon::Offset,
    "Offset",
    "Offset",
    "click a curve or a chain, then set the distance",
);
pub static BLEND: ToolEntry = tool(
    SketchTool::Blend,
    Icon::Blend,
    "Blend Curve",
    "Blend",
    "click two curves near the ends to join them with a smooth spline, tangent (G1) or \
     curvature continuous (G2) as chosen in the palette",
);
pub static MOVE: ToolEntry = tool(
    SketchTool::Move,
    Icon::Move,
    "Move/Copy",
    "Move/Copy",
    "select curves, then move, rotate or copy them",
);
pub static CHANGE_PARAMETERS: ToolEntry = ToolEntry {
    action: Action::Parameters,
    icon: Icon::Parameters,
    name: "Change Parameters",
    caption: "Parameters",
    tip: "named values that drive dimensions and features",
    key: "",
};

/// The MODIFY group of the sketch ribbon.
pub static MODIFY_BUTTONS: [&ToolEntry; 12] = [
    &FILLET,
    &CHAMFER,
    &TRIM,
    &EXTEND,
    &BREAK,
    &OFFSET,
    &BLEND,
    &MOVE,
    &SCALE,
    &MIRROR,
    &RECTANGULAR_PATTERN,
    &CIRCULAR_PATTERN,
];

/// An entry of a panel menu.
#[derive(Clone, Copy, Debug)]
pub enum MenuEntry {
    /// One tool.
    Item(&'static ToolEntry),
    /// The variants of a family as entries of this menu.
    Inline(&'static ToolFamily),
    /// The variants of a family in a submenu.
    Family(&'static ToolFamily),
    /// Other tools in a submenu: icon, title, tools.
    Group(Icon, &'static str, &'static [ToolEntry]),
    /// A divider.
    Separator,
}

/// The Sketch > CREATE menu, in its order.
pub static CREATE_MENU: &[MenuEntry] = &[
    MenuEntry::Inline(&LINE),
    MenuEntry::Family(&RECTANGLE),
    MenuEntry::Family(&CIRCLE),
    MenuEntry::Family(&ARC),
    MenuEntry::Family(&POLYGON),
    MenuEntry::Item(&ELLIPSE),
    MenuEntry::Family(&SLOT),
    MenuEntry::Family(&SPLINE),
    MenuEntry::Item(&CONIC),
    MenuEntry::Item(&POINT),
    MenuEntry::Item(&TEXT),
    MenuEntry::Separator,
    MenuEntry::Item(&MIRROR),
    MenuEntry::Item(&CIRCULAR_PATTERN),
    MenuEntry::Item(&RECTANGULAR_PATTERN),
    MenuEntry::Separator,
    MenuEntry::Group(Icon::Project, "Project / Include", PROJECT),
    MenuEntry::Separator,
    MenuEntry::Item(&DIMENSION),
];

/// The Sketch > MODIFY menu, in its order.
pub static MODIFY_MENU: &[MenuEntry] = &[
    MenuEntry::Item(&FILLET),
    MenuEntry::Group(Icon::Chamfer, "Chamfer", CHAMFERS),
    MenuEntry::Item(&TRIM),
    MenuEntry::Item(&EXTEND),
    MenuEntry::Item(&BREAK),
    MenuEntry::Item(&SCALE),
    MenuEntry::Item(&OFFSET),
    MenuEntry::Item(&BLEND),
    MenuEntry::Item(&MOVE),
    MenuEntry::Separator,
    MenuEntry::Item(&CHANGE_PARAMETERS),
];

/// A row of a menu or of the palette: icon, text, why it cannot be used,
/// and the shortcut (or the arrow of a submenu).
pub struct MenuRow<'a> {
    /// Icon on the left.
    pub icon: Option<Icon>,
    /// The entry.
    pub text: &'a str,
    /// Shown after the text, dimmed (e.g. "(not wired yet)").
    pub note: Option<&'a str>,
    /// Shortcut on the right.
    pub shortcut: &'a str,
    /// Can it be clicked?
    pub enabled: bool,
    /// Highlights the current choice.
    pub checked: bool,
    /// Opens a submenu (an arrow instead of the shortcut).
    pub submenu: bool,
    /// Takes the whole width of the parent (outside menus, which size
    /// themselves to their widest row).
    pub full_width: bool,
}

/// Height of a [`MenuRow`].
const MENU_ROW_HEIGHT: f32 = 28.0;

impl MenuRow<'_> {
    /// Adds the row under the explicit `id`.
    pub fn show(self, ui: &mut egui::Ui, id: egui::Id) -> egui::Response {
        let font = egui::TextStyle::Button.resolve(ui.style());
        let small = egui::FontId::proportional(font.size * 0.85);
        let layout = |text: &str, font: &egui::FontId| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font.clone(), Color32::PLACEHOLDER)
        };
        let text = layout(self.text, &font);
        let note = self.note.map(|n| layout(n, &small));
        let right = if self.submenu {
            egui::containers::menu::SubMenuButton::RIGHT_ARROW
        } else {
            self.shortcut
        };
        let key = (!right.is_empty()).then(|| layout(right, &small));
        const PAD: f32 = 9.0;
        const ICON: f32 = 16.0;
        let mut width = PAD + ICON + 7.0 + text.size().x + PAD;
        if let Some(g) = &note {
            width += 6.0 + g.size().x;
        }
        if let Some(g) = &key {
            width += 18.0 + g.size().x;
        }
        let height = MENU_ROW_HEIGHT.max(text.size().y + 6.0);
        if self.full_width && !ui.is_sizing_pass() {
            width = width.max(ui.available_width());
        } else {
            width = width.max(220.0);
        }
        let (rect, _) = ui.allocate_at_least(egui::vec2(width, height), egui::Sense::hover());
        let sense = if self.enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let response = ui.interact(rect, id, sense);
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                self.enabled,
                self.checked,
                self.text,
            )
        });
        if ui.is_rect_visible(rect) {
            let visuals = ui.visuals();
            let painter = ui.painter();
            let hovered = self.enabled && (response.hovered() || response.has_focus());
            if hovered {
                painter.rect_filled(rect, 6.0, visuals.widgets.hovered.weak_bg_fill);
            } else if self.checked {
                painter.rect_filled(rect, 6.0, visuals.selection.bg_fill);
            }
            if self.checked {
                painter.rect_filled(
                    egui::Rect::from_min_size(rect.min, egui::vec2(2.5, rect.height())),
                    1.0,
                    visuals.hyperlink_color,
                );
            }
            // Button text colours: enabled entries read like buttons,
            // unavailable ones like weak text.
            let ink = if !self.enabled {
                visuals.weak_text_color().gamma_multiply(0.75)
            } else if hovered {
                visuals.widgets.hovered.fg_stroke.color
            } else {
                visuals.widgets.inactive.fg_stroke.color
            };
            let weak = visuals.weak_text_color();
            if let Some(icon) = self.icon {
                let c = egui::pos2(rect.left() + PAD + ICON / 2.0, rect.center().y);
                icons::paint(
                    painter,
                    egui::Rect::from_center_size(c, egui::Vec2::splat(ICON)),
                    icon,
                    ink,
                );
            }
            let mut x = rect.left() + PAD + ICON + 7.0;
            let text_w = text.size().x;
            painter.galley(
                egui::pos2(x, rect.center().y - text.size().y / 2.0),
                text,
                ink,
            );
            x += text_w + 6.0;
            if let Some(g) = note {
                painter.galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g, weak);
            }
            if let Some(g) = key {
                painter.galley(
                    egui::pos2(
                        rect.right() - PAD - g.size().x,
                        rect.center().y - g.size().y / 2.0,
                    ),
                    g,
                    weak,
                );
            }
        }
        response
    }
}

/// A menu row for `e`; a click runs it (and closes the menu).
fn entry_item(
    app: &mut CadApp,
    ui: &mut egui::Ui,
    id: egui::Id,
    e: &ToolEntry,
    key: &str,
) -> egui::Response {
    let (enabled, note) = availability_in(app, e.action);
    let checked = match e.action {
        Action::Tool(t) => t == app.sketch.tool,
        Action::Chamfer(kind) => {
            app.sketch.tool == SketchTool::Chamfer && app.sketch.modify.opts.chamfer == kind
        }
        a @ (Action::Command(_) | Action::App(_)) => action_active(app, a),
        _ => false,
    };
    let r = MenuRow {
        icon: Some(e.icon),
        text: e.name,
        note,
        shortcut: key,
        enabled,
        checked,
        submenu: false,
        full_width: false,
    }
    .show(ui, id);
    let r = row_tip(r, e.tip);
    mark(ui, id, r.rect);
    shortcut_menu(app, &r, e.action);
    if r.clicked() {
        run_action(app, e.action);
    }
    r
}

/// The key shown on an entry: the user's keymap (`crate::keymap`), or the
/// table's key for a tool that is not available.
pub(crate) fn entry_key(app: &CadApp, e: &ToolEntry) -> String {
    match crate::keymap::id_of(e.action) {
        Some(id) => app.keymap.label(&id),
        None => e.key.to_string(),
    }
}

/// The key shown on a family variant: only on the variant the key starts
/// (the mode used last).
fn family_key(app: &CadApp, f: &'static ToolFamily, v: &ToolEntry) -> String {
    if !std::ptr::eq(shown_variant(&app.sketch, f), v) {
        String::new()
    } else if crate::keymap::id_of(v.action).is_some() {
        entry_key(app, v)
    } else {
        f.key.to_string()
    }
}

/// Right-click on a tool: Change Shortcut…, Remove, Reset.
pub(crate) fn shortcut_menu(app: &mut CadApp, r: &egui::Response, action: Action) {
    if let Some(id) = crate::keymap::id_of(action) {
        r.context_menu(|ui| crate::keymap::context_menu(app, ui, &id));
    }
}

/// Where the tooltip of a row in a vertical list goes (menus, dropdowns, the
/// sketch palette): to the right of the row, or to the left where there is
/// no room, so it never covers the rows below the one the pointer is on.
const ROW_TIP_ALIGNS: [egui::RectAlign; 3] = [
    egui::RectAlign::RIGHT_END,
    egui::RectAlign::LEFT_START,
    egui::RectAlign::LEFT_END,
];

/// Shows `text` as the tooltip of a row of a list, beside the row and clear
/// of the menu or window the row is in; for a row that is enabled and for
/// one that is not.
pub fn row_tip(row: egui::Response, text: &str) -> egui::Response {
    // Level with the row, from one edge of its menu or window to the other.
    // A row of the side panel (on the background layer, which spans the
    // screen) goes by the panel's width, so the tooltip stays off the panel.
    let area = if row.layer_id.order == egui::Order::Background {
        row.ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(SIDE_PANEL_RECT)))
            .filter(|p| p.contains(row.rect.center()))
    } else {
        row.ctx.memory(|m| m.area_rect(row.layer_id.id))
    };
    let anchor = match area {
        Some(a) => egui::Rect::from_x_y_ranges(a.x_range(), row.rect.y_range()),
        None => row.rect,
    };
    let beside = |tooltip: egui::Tooltip<'_>| {
        let mut tooltip = tooltip;
        tooltip.popup = tooltip
            .popup
            .anchor(anchor)
            .align(egui::RectAlign::RIGHT_START)
            .align_alternatives(&ROW_TIP_ALIGNS);
        tooltip.show(|ui| {
            ui.set_max_width(ui.spacing().tooltip_width);
            ui.add(egui::Label::new(text));
        });
    };
    beside(egui::Tooltip::for_enabled(&row));
    beside(egui::Tooltip::for_disabled(&row));
    row
}

/// The rows of a panel menu; `salt` keeps the ids apart from other menus.
fn show_menu(app: &mut CadApp, ui: &mut egui::Ui, salt: &'static str, entries: &[MenuEntry]) {
    ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
    let area = egui::ScrollArea::vertical()
        .id_salt(("ribbon_menu_scroll", salt))
        .max_height((ui.ctx().content_rect().height() * 0.7).max(140.0))
        .show(ui, |ui| show_menu_rows(app, ui, salt, entries));
    mark(ui, ("ribbon_menu", salt), area.inner_rect);
}

fn show_menu_rows(app: &mut CadApp, ui: &mut egui::Ui, salt: &'static str, entries: &[MenuEntry]) {
    for e in entries {
        match *e {
            MenuEntry::Item(t) => {
                let key = entry_key(app, t);
                entry_item(app, ui, egui::Id::new((salt, t.name)), t, &key);
            }
            MenuEntry::Inline(f) => {
                for v in f.variants {
                    let key = family_key(app, f, v);
                    entry_item(app, ui, egui::Id::new((salt, v.name)), v, &key);
                }
            }
            MenuEntry::Family(f) => {
                let shown = shown_variant(&app.sketch, f);
                let id = egui::Id::new((salt, f.name));
                let r = MenuRow {
                    icon: Some(shown.icon),
                    text: f.name,
                    note: None,
                    shortcut: "",
                    enabled: true,
                    checked: f.contains(app.sketch.tool),
                    submenu: true,
                    full_width: false,
                }
                .show(ui, id);
                mark(ui, id, r.rect);
                egui::containers::menu::SubMenu::new().show(ui, &r, |ui| {
                    for v in f.variants {
                        let key = family_key(app, f, v);
                        entry_item(app, ui, egui::Id::new((salt, f.name, v.name)), v, &key);
                    }
                });
            }
            MenuEntry::Group(icon, name, items) => {
                let id = egui::Id::new((salt, name));
                let r = MenuRow {
                    icon: Some(icon),
                    text: name,
                    note: None,
                    shortcut: "",
                    enabled: true,
                    checked: false,
                    submenu: true,
                    full_width: false,
                }
                .show(ui, id);
                mark(ui, id, r.rect);
                egui::containers::menu::SubMenu::new().show(ui, &r, |ui| {
                    for t in items {
                        let key = entry_key(app, t);
                        entry_item(app, ui, egui::Id::new((salt, name, t.name)), t, &key);
                    }
                });
            }
            MenuEntry::Separator => {
                ui.separator();
            }
        }
    }
}

/// Width of the dropdown part of a split button and of a group's ▾ button.
const DROPDOWN_WIDTH: f32 = 13.0;

/// Paints a small ▾ centred at `c`.
fn paint_chevron(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    painter.add(egui::Shape::convex_polygon(
        vec![
            c + egui::vec2(-3.5, -1.8),
            c + egui::vec2(3.5, -1.8),
            c + egui::vec2(0.0, 2.2),
        ],
        color,
        egui::Stroke::NONE,
    ));
}

/// A ribbon button with a dropdown: the icon and caption of one variant
/// (a click activates it) and a ▾ strip on the right that opens the list.
struct SplitButton<'a> {
    icon: Icon,
    label: &'a str,
    tip: &'a str,
    more_tip: &'a str,
    selected: bool,
    min_width: f32,
}

impl SplitButton<'_> {
    /// Adds the button; returns the main part and the strip. `id` names
    /// both: `id.with("main")` and `id.with("drop")`.
    fn show(self, ui: &mut egui::Ui, id: egui::Id) -> (egui::Response, egui::Response) {
        let galley = ui.painter().layout_no_wrap(
            self.label.to_owned(),
            egui::FontId::proportional(RIBBON_LABEL_SIZE),
            Color32::PLACEHOLDER,
        );
        let main_w = (galley.size().x + 2.0 * RIBBON_PAD_X)
            .max(RIBBON_MIN_WIDTH)
            .max(self.min_width)
            .ceil();
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(main_w + DROPDOWN_WIDTH, RIBBON_BUTTON_HEIGHT),
            egui::Sense::hover(),
        );
        let main_rect = egui::Rect::from_min_size(rect.min, egui::vec2(main_w, rect.height()));
        let strip_rect =
            egui::Rect::from_min_max(egui::pos2(main_rect.right(), rect.top()), rect.max);
        let main = ui.interact(main_rect, id.with("main"), egui::Sense::click());
        let strip = ui.interact(strip_rect, id.with("drop"), egui::Sense::click());
        let enabled = ui.is_enabled();
        let label = self.label.to_owned();
        main.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, self.selected, &label)
        });
        strip.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, enabled, self.more_tip)
        });
        if ui.is_rect_visible(rect) {
            let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&strip));
            let painter = ui.painter();
            let v = ui.style().interact_selectable(&main, self.selected);
            let vs = ui
                .style()
                .interact_selectable(&strip, self.selected || open);
            let left = egui::CornerRadius {
                nw: 4,
                sw: 4,
                ne: 0,
                se: 0,
            };
            let right = egui::CornerRadius {
                nw: 0,
                sw: 0,
                ne: 4,
                se: 4,
            };
            let main_hot = main.hovered() || main.is_pointer_button_down_on();
            let strip_hot = strip.hovered() || strip.is_pointer_button_down_on() || open;
            if self.selected || main_hot {
                painter.rect_filled(main_rect, left, v.bg_fill);
            }
            if self.selected || strip_hot {
                painter.rect_filled(strip_rect, right, vs.bg_fill);
            }
            if self.selected {
                painter.rect_stroke(
                    rect,
                    egui::CornerRadius::same(4),
                    egui::Stroke::new(1.0, ui.visuals().hyperlink_color),
                    egui::StrokeKind::Inside,
                );
            }
            if self.selected || main_hot || strip_hot {
                painter.vline(
                    strip_rect.left(),
                    rect.y_range().shrink(5.0),
                    ui.visuals().widgets.noninteractive.bg_stroke,
                );
            }
            let fg = v.fg_stroke.color;
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(
                    main_rect.center().x,
                    rect.top() + RIBBON_PAD_TOP + RIBBON_ICON_SIZE / 2.0,
                ),
                egui::Vec2::splat(RIBBON_ICON_SIZE),
            );
            icons::paint(painter, icon_rect, self.icon, fg);
            let label_pos = egui::pos2(
                main_rect.center().x - galley.size().x / 2.0,
                rect.bottom() - RIBBON_PAD_BOTTOM - galley.size().y,
            );
            painter.galley(label_pos, galley, fg);
            paint_chevron(painter, strip_rect.center(), vs.fg_stroke.color);
        }
        (
            main.on_hover_text(self.tip),
            strip.on_hover_text(self.more_tip),
        )
    }
}

/// The widest caption among the variants that can be picked (and the one
/// shown), so the button keeps its width whichever of them it shows.
fn family_width(ui: &egui::Ui, family: &ToolFamily, shown: &ToolEntry) -> f32 {
    family
        .variants
        .iter()
        .filter(|v| availability(v.action).0 || std::ptr::eq(*v, shown))
        .map(|v| {
            ui.painter()
                .layout_no_wrap(
                    v.caption.to_owned(),
                    egui::FontId::proportional(RIBBON_LABEL_SIZE),
                    Color32::PLACEHOLDER,
                )
                .size()
                .x
                + 2.0 * RIBBON_PAD_X
        })
        .fold(0.0, f32::max)
}

/// The id of a family's split button (`.with("main")` / `.with("drop")`).
pub fn family_button_id(family: &ToolFamily) -> egui::Id {
    egui::Id::new(("ribbon_family", family.name))
}

/// The ribbon button of a tool family with its dropdown of variants.
fn family_button(app: &mut CadApp, ui: &mut egui::Ui, family: &'static ToolFamily) {
    let shown = shown_variant(&app.sketch, family);
    let tip = shown.tooltip(&entry_key(app, shown));
    let more_tip = format!("{} types", family.name);
    let (main, strip) = SplitButton {
        icon: shown.icon,
        label: shown.caption,
        tip: &tip,
        more_tip: &more_tip,
        selected: family.contains(app.sketch.tool),
        min_width: family_width(ui, family, shown),
    }
    .show(ui, family_button_id(family));
    shortcut_menu(app, &main, shown.action);
    if main.clicked() {
        run_action(app, shown.action);
    }
    egui::Popup::menu(&strip)
        .anchor(main.rect.union(strip.rect))
        .show(|ui| {
            for v in family.variants {
                let key = family_key(app, family, v);
                entry_item(
                    app,
                    ui,
                    egui::Id::new(("variant", family.name, v.name)),
                    v,
                    &key,
                );
            }
        });
}

/// Size of a [`SmallButton`]: two rows of them are as tall as a
/// [`RibbonButton`].
const SMALL_BUTTON: egui::Vec2 = egui::vec2(28.0, (RIBBON_BUTTON_HEIGHT - 2.0) / 2.0);

/// An icon-only ribbon button half as tall as a [`RibbonButton`], for the
/// panels shown as two rows of icons (modify tools, constraints); the
/// tooltip names it.
pub struct SmallButton<'a> {
    icon: Icon,
    tip: &'a str,
    selected: bool,
}

impl<'a> SmallButton<'a> {
    /// A button showing `icon`, described by `tip`.
    pub fn new(icon: Icon, tip: &'a str) -> Self {
        Self {
            icon,
            tip,
            selected: false,
        }
    }

    /// Highlights the button, e.g. as the active sketch tool.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

impl egui::Widget for SmallButton<'_> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let enabled = ui.is_enabled();
        let (rect, response) = ui.allocate_exact_size(SMALL_BUTTON, egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, self.selected, self.tip)
        });
        if ui.is_rect_visible(rect) {
            let v = ui.style().interact_selectable(&response, self.selected);
            let painter = ui.painter();
            if self.selected || response.hovered() || response.is_pointer_button_down_on() {
                painter.rect_filled(rect, 6.0, v.bg_fill);
            }
            if self.selected {
                painter.rect_stroke(
                    rect,
                    6.0,
                    egui::Stroke::new(1.0, ui.visuals().hyperlink_color),
                    egui::StrokeKind::Inside,
                );
            }
            icons::paint(
                painter,
                egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(18.0)),
                self.icon,
                if enabled && self.selected {
                    ui.visuals().hyperlink_color
                } else {
                    v.fg_stroke.color
                },
            );
        }
        response
            .on_hover_text(self.tip)
            .on_disabled_hover_text(self.tip)
    }
}

/// Lays out `n` small buttons in two rows, `first` of them in the top row.
pub(crate) fn two_rows(
    ui: &mut egui::Ui,
    first: usize,
    n: usize,
    mut add: impl FnMut(&mut egui::Ui, usize),
) {
    let first = first.min(n);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
        ui.horizontal(|ui| (0..first).for_each(|i| add(ui, i)));
        ui.horizontal(|ui| (first..n).for_each(|i| add(ui, i)));
    });
}

/// A small icon button for one tool; disabled when the tool cannot be used.
pub(crate) fn entry_small(app: &mut CadApp, ui: &mut egui::Ui, e: &'static ToolEntry) {
    let (enabled, _) = availability_in(app, e.action);
    let selected = action_active(app, e.action);
    let tip = e.tooltip(&entry_key(app, e));
    let r = ui.add_enabled(enabled, SmallButton::new(e.icon, &tip).selected(selected));
    mark(ui, ("ribbon", e.name), r.rect);
    shortcut_menu(app, &r, e.action);
    if r.clicked() {
        run_action(app, e.action);
    }
}

/// A ribbon button for one tool; disabled when the tool cannot be used.
pub(crate) fn entry_button(app: &mut CadApp, ui: &mut egui::Ui, e: &'static ToolEntry) {
    let (enabled, _) = availability_in(app, e.action);
    let selected = action_active(app, e.action);
    let tip = e.tooltip(&entry_key(app, e));
    let r = ui.add_enabled(
        enabled,
        RibbonButton::new(e.icon, e.caption, &tip).selected(selected),
    );
    mark(ui, ("ribbon", e.name), r.rect);
    shortcut_menu(app, &r, e.action);
    if r.clicked() {
        run_action(app, e.action);
    }
}

/// Like [`group`], with a panel dropdown: the title reads "TITLE ▾"
/// and, like the ▾ button at the right end of the row, opens a menu of every
/// tool of the panel.
pub(crate) fn group_menu(
    app: &mut CadApp,
    ui: &mut egui::Ui,
    title: &'static str,
    add: impl FnOnce(&mut CadApp, &mut egui::Ui),
    entries: &'static [MenuEntry],
) {
    let popup_id = group_menu_id(title);
    let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    let mut toggle = false;
    let mut anchor = egui::Rect::NOTHING;
    let background = ui.painter().add(egui::Shape::Noop);
    let inner = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let row = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            add(app, ui);
            let (rect, more) = ui.allocate_exact_size(
                egui::vec2(DROPDOWN_WIDTH, RIBBON_BUTTON_HEIGHT),
                egui::Sense::click(),
            );
            let more = more.on_hover_text(format!(
                "{} menu - every {} tool",
                title,
                title.to_lowercase()
            ));
            if ui.is_rect_visible(rect) {
                let v = ui.style().interact_selectable(&more, open);
                let painter = ui.painter();
                if more.hovered() || open {
                    painter.rect_filled(rect, 4.0, v.bg_fill);
                } else {
                    painter.vline(
                        rect.left(),
                        rect.y_range().shrink(10.0),
                        ui.visuals().widgets.noninteractive.bg_stroke,
                    );
                }
                // "More": three dots, unlike the chevron of the tool dropdowns.
                for dy in [-5.0, 0.0, 5.0] {
                    painter.circle_filled(
                        rect.center() + egui::vec2(1.0, dy),
                        1.4,
                        v.fg_stroke.color,
                    );
                }
            }
            mark(ui, ("group_more", title), rect);
            toggle |= more.clicked();
        });
        let galley = ui.painter().layout_no_wrap(
            title.to_owned(),
            egui::FontId::proportional(10.0),
            Color32::PLACEHOLDER,
        );
        // The title and a ▾ after it.
        let text_w = galley.size().x + 10.0;
        let (rect, label) = ui.allocate_exact_size(
            egui::vec2(row.response.rect.width().max(text_w), 18.0),
            egui::Sense::click(),
        );
        let color = if label.hovered() || open {
            ui.visuals().strong_text_color()
        } else {
            ui.visuals().weak_text_color()
        };
        let pos = egui::pos2(
            rect.center().x - text_w / 2.0,
            rect.center().y - galley.size().y / 2.0,
        );
        let chevron = egui::pos2(pos.x + galley.size().x + 6.0, rect.center().y);
        ui.painter().galley(pos, galley, color);
        paint_chevron(ui.painter(), chevron, color);
        mark(ui, ("group_title", title), rect);
        toggle |= label.clicked();
        anchor = rect;
    });
    ui.painter().set(
        background,
        egui::Shape::rect_filled(
            inner.response.rect.expand(2.0),
            7.0,
            ui.visuals().faint_bg_color,
        ),
    );
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(9.0, inner.response.rect.height()),
        egui::Sense::hover(),
    );
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
    egui::Popup::new(popup_id, ui.ctx().clone(), anchor, ui.layer_id())
        .kind(egui::PopupKind::Menu)
        .layout(egui::Layout::top_down_justified(egui::Align::Min))
        .style(egui::containers::menu::menu_style)
        .open_memory(toggle.then_some(egui::SetOpenCommand::Toggle))
        .show(|ui| show_menu(app, ui, title, entries));
}

/// The id of a group's panel menu.
pub fn group_menu_id(title: &str) -> egui::Id {
    egui::Id::new(("ribbon_group_menu", title))
}

/// A tab of the Design workspace ribbon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RibbonTab {
    /// Solid modelling: create, modify, construct, inspect, insert.
    #[default]
    Solid,
    /// Surface modelling: surfaces from sketches and edges, trim, stitch.
    Surface,
    /// Mesh bodies: insert, prepare, convert, inspect.
    Mesh,
    /// Utilities: 3D print, scripts and agents, preferences.
    Utilities,
    /// Simulation studies (the Simulation workspace, as a tab).
    Simulation,
}

impl RibbonTab {
    /// Every tab, left to right (in the specified order; SHEET METAL and PLASTIC
    /// are not shown while DeuteriumCAD has none of their tools).
    pub const ALL: [RibbonTab; 5] = [
        RibbonTab::Solid,
        RibbonTab::Surface,
        RibbonTab::Mesh,
        RibbonTab::Utilities,
        RibbonTab::Simulation,
    ];

    /// The caption.
    pub fn title(self) -> &'static str {
        match self {
            RibbonTab::Solid => "SOLID",
            RibbonTab::Surface => "SURFACE",
            RibbonTab::Mesh => "MESH",
            RibbonTab::Utilities => "UTILITIES",
            RibbonTab::Simulation => "SIMULATION",
        }
    }

    fn tip(self) -> &'static str {
        match self {
            RibbonTab::Solid => "Solid tools: sketch, extrude, modify, construct, inspect, insert",
            RibbonTab::Surface => {
                "Surface tools: surfaces from sketches and edges, patch, trim, extend, stitch"
            }
            RibbonTab::Mesh => {
                "Mesh tools: insert, face groups, reduce, remesh, smooth, convert to a B-rep body, deviation"
            }
            RibbonTab::Utilities => "Utilities: 3D print, scripts and agents, preferences",
            RibbonTab::Simulation => {
                "Simulation: static stress, modal frequencies, thermal, shape optimization"
            }
        }
    }
}

/// The tabs of the Design workspace ribbon, in the menu bar in model mode
/// (a sketch has its own ribbon).
fn ribbon_tabs(app: &mut CadApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for tab in RibbonTab::ALL {
            let on = app.ribbon_tab == tab;
            let caption = match tab {
                RibbonTab::Solid => "Solid",
                RibbonTab::Surface => "Surface",
                RibbonTab::Mesh => "Mesh",
                RibbonTab::Utilities => "Utilities",
                RibbonTab::Simulation => "Simulation",
            };
            let text = egui::RichText::new(caption).size(12.0);
            let text = if on {
                text.strong().color(ui.visuals().hyperlink_color)
            } else {
                text.color(ui.visuals().weak_text_color())
            };
            let r = ui
                .add(
                    egui::Button::new(text)
                        .selected(on)
                        .min_size(egui::vec2(56.0, TAB_HEIGHT)),
                )
                .on_hover_text(tab.tip());
            mark(ui, ("ribbon_tab", tab.title()), r.rect);
            if r.clicked() {
                app.ribbon_tab = tab;
            }
        }
    });
}

/// Height of a workspace tab in the menu bar.
pub(crate) const TAB_HEIGHT: f32 = 22.0;

/// Browser panel (left): see [`crate::browser`].
pub fn browser(app: &mut CadApp, root: &mut egui::Ui) {
    crate::browser::show(app, root);
}

/// The right-click menu of a feature in the browser and of its chip in the
/// timeline.
pub(crate) fn feature_context_menu(app: &mut CadApp, response: &egui::Response, id: FeatureId) {
    let Some(f) = app.session.document.feature(id).cloned() else {
        return;
    };
    let hidden = app.session.document.is_feature_hidden(id);
    response.context_menu(|ui| {
        if let FeatureKind::Sketch(_) = f.kind {
            if ui.button("Edit sketch").clicked() {
                let _ = app.run("sketch.activate", json!({"id": id.0}));
                app.enter_sketch_view();
                ui.close();
            }
            if ui
                .button("Redefine Sketch Plane")
                .on_hover_text("Pick a new plane or planar face for the sketch")
                .clicked()
            {
                app.begin_redefine_sketch_plane(id);
                ui.close();
            }
        } else if ui.button("Edit feature").clicked() {
            Dialog::commit_open(app);
            crate::form::edit_or_dialog(app, id);
            ui.close();
        }
        if ui.button("Rename").clicked() {
            app.dialog = Some(Dialog::Rename {
                feature: Some(id),
                body: None,
                text: f.name.clone(),
            });
            ui.close();
        }
        if f.has_visibility()
            && ui
                .button(if hidden { "Show" } else { "Hide" })
                .on_hover_text("The light bulb of the browser (V)")
                .clicked()
        {
            app.set_feature_visible(id, hidden);
            ui.close();
        }
        if ui
            .button(if f.suppressed {
                "Unsuppress"
            } else {
                "Suppress"
            })
            .clicked()
        {
            let _ = app.run(
                "feature.suppress",
                json!({"id": id.0, "suppressed": !f.suppressed}),
            );
            ui.close();
        }
        if ui.button("Roll back to here").clicked() {
            let idx = app.session.document.def().index_of(id).unwrap_or(0);
            let _ = app.run("document.rollback", json!({"count": idx + 1}));
            ui.close();
        }
        // The freeze bar: everything up to here keeps its result.
        if ui
            .button("Freeze up to here")
            .on_hover_text("These features keep their results and are not regenerated")
            .clicked()
        {
            let _ = app.run("timeline.freeze", json!({"feature": id.0}));
            ui.close();
        }
        if ui
            .button("Show dependencies")
            .on_hover_text("What it reads and what reads it")
            .clicked()
        {
            app.dependencies_of = Some(id);
            ui.close();
        }
        if app.session.document.def().frozen.is_some() && ui.button("Unfreeze all").clicked() {
            let _ = app.run("timeline.freeze", json!({"off": true}));
            ui.close();
        }
        if ui
            .add(egui::Button::new("Delete").shortcut_text("Del"))
            .clicked()
        {
            // The Delete key's path (`edit.delete`): the features that
            // depend on it are listed before anything goes.
            app.session.selection.clear();
            app.session.selection.features.push(id);
            app.delete_selection();
            ui.close();
        }
    });
}

/// Where the side panel was drawn this frame (for the tooltips of its rows).
const SIDE_PANEL_RECT: &str = "side_panel_rect";

/// Properties panel (right): selection details; in a sketch the SKETCH
/// panel with the sketch palette.
pub fn properties(app: &mut CadApp, root: &mut egui::Ui) {
    let has_feature = app.selected_feature().is_some();
    let has_body = !app.session.selection.bodies.is_empty();
    let in_sketch = app.session.active_sketch.is_some();
    // In a sketch the panel is the SKETCH panel: the tool, the sketch
    // palette (the SKETCH PALETTE, kept here so it never covers
    // the canvas) and what the sketch holds.
    let palette = in_sketch && app.show_palette;
    let shown = if in_sketch {
        app.show_properties || palette
    } else {
        app.show_properties && (has_feature || has_body)
    };
    if !shown {
        return;
    }
    if crate::appearance::dock_stub(root, "Inspector", &mut app.appearance.inspector, "right") {
        return;
    }
    egui::Panel::right("properties")
        .frame(crate::appearance::panel_frame(root))
        .resizable(true)
        .default_size(280.0)
        .min_size(220.0)
        .max_size(520.0)
        .show(root, |ui| {
            // Out to the panel's edges (its frame margin around the contents).
            let rect = ui.max_rect().expand2(egui::vec2(10.0, 0.0));
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new(SIDE_PANEL_RECT), rect));
            crate::appearance::panel_heading(
                ui,
                if in_sketch {
                    "Sketch inspector"
                } else {
                    "Properties"
                },
                "Inspector",
                &mut app.appearance.inspector,
            );
            if palette {
                // AutoConstrain, Auto Dimension and Finish Sketch stay in
                // reach at the bottom however long the options are.
                egui::Panel::bottom("sketch_palette_footer")
                    .show_separator_line(true)
                    .resizable(false)
                    .show(ui, |ui| crate::sketch_settings::palette_footer(app, ui));
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                if in_sketch {
                    sketch_header(app, ui);
                    if palette {
                        crate::sketch_settings::palette_sections(app, ui);
                    }
                }
                if !app.show_properties {
                    return;
                }
                if let Some(fid) = app.selected_feature()
                    && let Some(f) = app.session.document.feature(fid).cloned()
                {
                    let (glyph, col) = feature_glyph(&f.kind);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(glyph).color(col).strong());
                        ui.label(RichText::new(&f.name).strong());
                        ui.label(RichText::new(f.kind_label()).weak());
                    });
                    let status = app.session.document.status(fid);
                    ui.label(RichText::new(format!("{status:?}")).color(status_color(ui, status)));
                    if let Some(r) = app.session.document.result(fid) {
                        for m in &r.messages {
                            ui.label(
                                RichText::new(m)
                                    .color(Color32::from_rgb(255, 200, 100))
                                    .small(),
                            );
                        }
                        ui.label(
                            RichText::new(format!("{:.2} ms", r.elapsed_ms))
                                .weak()
                                .small(),
                        );
                        if !r.created.is_empty() {
                            ui.label(format!("creates {} body(ies)", r.created.len()));
                        }
                        if !r.modified.is_empty() {
                            ui.label(format!("modifies {} body(ies)", r.modified.len()));
                        }
                    }
                    ui.horizontal(|ui| {
                        if let FeatureKind::Sketch(_) = f.kind {
                            if ui.button("Edit sketch").clicked() {
                                let _ = app.run("sketch.activate", json!({"id": fid.0}));
                                app.enter_sketch_view();
                            }
                        } else if ui.button("Edit").clicked() {
                            Dialog::commit_open(app);
                            crate::form::edit_or_dialog(app, fid);
                        }
                        if ui
                            .button(if f.suppressed {
                                "Unsuppress"
                            } else {
                                "Suppress"
                            })
                            .clicked()
                        {
                            let _ = app.run(
                                "feature.suppress",
                                json!({"id": fid.0, "suppressed": !f.suppressed}),
                            );
                        }
                    });
                    ui.separator();
                }
                let bodies: Vec<BodyId> = app.session.selection.bodies.clone();
                for id in bodies {
                    let Some(b) = app.session.document.body(id).cloned() else {
                        continue;
                    };
                    ui.label(RichText::new(app.session.body_name(id)).strong());
                    let bb = b.bbox();
                    match &b.mesh {
                        Some(m) => {
                            let groups = b
                                .mesh_groups
                                .as_ref()
                                .map(|g| format!(" · {} face groups", g.count))
                                .unwrap_or_default();
                            ui.label(format!(
                                "mesh · {} triangles · {} vertices{groups}",
                                m.triangle_count(),
                                m.vertex_count()
                            ));
                        }
                        None => {
                            ui.label(format!(
                                "{} faces · {} edges · {} vertices",
                                b.faces.len(),
                                b.edges.len(),
                                b.vertices.len()
                            ));
                        }
                    }
                    if !bb.is_empty() {
                        let s = bb.size();
                        ui.label(format!("size {:.2} × {:.2} × {:.2} mm", s.x, s.y, s.z));
                    }
                    let faces: Vec<String> = app
                        .session
                        .selection
                        .faces
                        .iter()
                        .filter(|f| f.body == id)
                        .map(|f| cad_api::name_to_string(f.name))
                        .collect();
                    if !faces.is_empty() {
                        ui.label(format!("{} face(s) selected", faces.len()));
                        if ui.button("Sketch on face").clicked() {
                            app.begin_plane_pick(PlanePick::NewSketch);
                        }
                    }
                    if ui.button("Measure").clicked() {
                        app.session.selection.bodies = vec![id];
                        run_named(app, "body.info");
                    }
                    ui.separator();
                }
                if in_sketch {
                    let n = app.session.selection.sketch_entities.len();
                    if n > 0 {
                        ui.label(format!("{n} entities selected"));
                    }
                    if let Some(s) = app.session.active_sketch
                        && let Some(solved) = app.session.document.solved_sketch(s)
                    {
                        ui.label(format!(
                            "{} profile(s) · {} DOF",
                            solved.profiles.len(),
                            solved.solve.dof
                        ));
                        let constraints: Vec<(u32, String)> = solved
                            .sketch
                            .constraints
                            .iter()
                            .map(|(id, c)| (id.0, c.kind.name().to_string()))
                            .collect();
                        ui.collapsing(format!("Constraints ({})", constraints.len()), |ui| {
                            for (cid, name) in constraints {
                                ui.horizontal(|ui| {
                                    // Clicking a row selects the constraint (it is
                                    // highlighted on the sketch; Delete removes it).
                                    let id = cad_sketch::ConstraintId(cid);
                                    let selected =
                                        app.session.selection.sketch_constraints.contains(&id);
                                    let row = ui.selectable_label(
                                        selected,
                                        RichText::new(format!("{name} #{cid}")).small(),
                                    );
                                    if row.clicked() {
                                        app.session.selection.sketch_entities.clear();
                                        app.session.selection.sketch_constraints = vec![id];
                                        app.session.revision += 1;
                                    }
                                    if ui.small_button("🗑").on_hover_text("Delete").clicked() {
                                        let _ =
                                            app.run("sketch.delete", json!({"constraints": [cid]}));
                                    }
                                });
                            }
                        });
                    }
                }
            });
        });
}

/// The top of the SKETCH panel: the active tool and what it asks for next.
fn sketch_header(app: &mut CadApp, ui: &mut egui::Ui) {
    ui.label(RichText::new(app.sketch.tool.name()).strong())
        .on_hover_text(app.sketch.tool.hint());
    ui.label(
        RichText::new(app.sketch.tool.stage_hint(app.sketch.placed()))
            .weak()
            .small(),
    );
    if !app.show_palette
        && ui
            .small_button("Show Sketch Palette")
            .on_hover_text("Tool options, display options and Finish Sketch")
            .clicked()
    {
        app.show_palette = true;
    }
    ui.add_space(2.0);
}

mod timeline;
pub use timeline::timeline;

fn kind_label(k: &FeatureKind) -> &'static str {
    k.label()
}

/// Status bar.
pub fn status_bar(app: &mut CadApp, root: &mut egui::Ui) {
    if crate::appearance::dock_stub(root, "Status", &mut app.appearance.status, "bottom") {
        return;
    }
    egui::Panel::bottom("status")
        .exact_size(28.0)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                crate::appearance::dock_controls(ui, "Status", &mut app.appearance.status);
                ui.label(RichText::new(&app.status).small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{:.1} ms", app.frame_ms))
                            .weak()
                            .small(),
                    );
                    if let Some(r) = &app.remote {
                        ui.label(RichText::new(format!("MCP {}", r.addr())).weak().small())
                            .on_hover_text(
                                "Run `deuteriumcad-mcp` to drive this session from an agent",
                            );
                    }
                    let n = app.session.document.bodies().len();
                    ui.label(RichText::new(format!("{n} bodies")).weak().small());
                    // What is selected, at the lower right.
                    let summary = app.session.selection.summary();
                    if !summary.is_empty() {
                        let r = ui.label(RichText::new(&summary).small());
                        mark(ui, ("status", "selection"), r.rect);
                        ui.separator();
                    }
                    if ui
                        .small_button(if app.show_messages {
                            "Messages \u{23f7}"
                        } else {
                            "Messages \u{23f5}"
                        })
                        .clicked()
                    {
                        app.show_messages = !app.show_messages;
                        if app.show_messages {
                            app.appearance.messages = crate::appearance::DockMode::Expanded;
                        }
                    }
                    ui.separator();
                    crate::sketch_settings::status_controls(app, ui);
                });
            });
        });
}

/// Messages panel.
pub fn messages(app: &mut CadApp, root: &mut egui::Ui) {
    if crate::appearance::dock_stub(root, "Messages", &mut app.appearance.messages, "bottom") {
        return;
    }
    egui::Panel::bottom("messages")
        .resizable(true)
        .default_size(120.0)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Messages");
                crate::appearance::dock_controls(ui, "Messages", &mut app.appearance.messages);
                if ui.small_button("Clear").clicked() {
                    app.session.log.clear();
                }
            });
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for m in &app.session.log {
                        ui.label(RichText::new(m).monospace().small());
                    }
                });
        });
}

/// The navigation gizmo in the viewport's top-right corner, pinned by its
/// top-right corner `VIEWPORT_MARGIN` inside the viewport; see [`crate::view_gizmo`]. Its
/// rectangle goes into `app.view_gizmo_rect` for the windows that dock below
/// it (feature dialogs, the sketch palette).
pub fn view_gizmo(app: &mut CadApp, ui: &mut egui::Ui, rect: egui::Rect) {
    crate::view_gizmo::show(app, ui, rect);
}

/// The navigation bar at the bottom centre of the viewport (Orbit, Look
/// At, Pan, Zoom, Fit, Display Settings, Grid and Snaps); see
/// [`crate::navbar`]. Its rectangle goes into `app.nav_bar_rect`.
pub fn nav_bar(app: &mut CadApp, ui: &mut egui::Ui, rect: egui::Rect) {
    crate::navbar::show(app, ui, rect);
}

/// Right-click menu in the viewport (model mode).
pub fn viewport_context_menu(app: &mut CadApp, ui: &mut egui::Ui) -> bool {
    let mut done = false;
    ui.set_min_width(180.0);
    let has_face = !app.session.selection.faces.is_empty();
    let has_body = !app.session.selection.bodies.is_empty();
    if ui
        .add_enabled(has_face, egui::Button::new("Sketch on face"))
        .clicked()
    {
        app.begin_plane_pick(PlanePick::NewSketch);
        done = true;
        ui.close();
    }
    if ui.button("New sketch…").clicked() {
        app.begin_plane_pick(PlanePick::NewSketch);
        done = true;
        ui.close();
    }
    if ui.button("Extrude").clicked() {
        app.start_extrude();
        done = true;
        ui.close();
    }
    // Groups to select with what is selected (the selection helpers):
    // they add to the selection.
    let (has_edge, has_face) = (
        !app.session.selection.edges.is_empty(),
        !app.session.selection.faces.is_empty(),
    );
    if has_edge || has_face {
        ui.separator();
    }
    let helpers: [(&str, &str, bool, &str); 5] = [
        (
            "Select Tangent Chain",
            "select.chain",
            has_edge,
            "The edges that continue the selected ones smoothly",
        ),
        (
            "Select Loop",
            "select.loop",
            has_edge,
            "The ring of edges around a face of the first selected edge (double-click an edge)",
        ),
        (
            "Select Tangent Faces",
            "select.tangent_faces",
            has_face,
            "The faces that meet the selected ones smoothly",
        ),
        (
            "Select Feature Faces",
            "select.feature_faces",
            has_face,
            "Every face the feature of the selected face made",
        ),
        (
            "Select Body Faces",
            "select.body_faces",
            has_face,
            "Every face of the body",
        ),
    ];
    for (label, command, shown, tip) in helpers {
        if !shown {
            continue;
        }
        let r = ui.button(label).on_hover_text(tip);
        mark(ui, ("select_helper", command), r.rect);
        if r.clicked() {
            if app.run(command, json!({"mode": "add"})).is_ok() {
                app.say_selection();
            }
            done = true;
            ui.close();
        }
    }
    ui.separator();
    // Hide / Show for the selected bodies, sketches and construction planes.
    let targets = app.visibility_targets();
    let hide = targets.is_empty() || targets.any_shown(&app.session.document);
    if ui
        .add_enabled(
            !targets.is_empty(),
            egui::Button::new(if hide { "Hide" } else { "Show" }).shortcut_text("V"),
        )
        .clicked()
    {
        app.toggle_selection_visibility();
        done = true;
        ui.close();
    }
    if ui.button("Show all bodies").clicked() {
        app.set_all_bodies_visible(true);
        done = true;
        ui.close();
    }
    let sketches = !app.sketch_ids().is_empty();
    if ui
        .add_enabled(sketches, egui::Button::new("Show all sketches"))
        .clicked()
    {
        app.set_all_sketches_visible(true);
        done = true;
        ui.close();
    }
    if ui
        .add_enabled(sketches, egui::Button::new("Hide all sketches"))
        .clicked()
    {
        app.set_all_sketches_visible(false);
        done = true;
        ui.close();
    }
    if ui
        .add_enabled(has_body, egui::Button::new("Measure"))
        .clicked()
    {
        run_named(app, "body.info");
        done = true;
        ui.close();
    }
    // Delete by what is selected (`edit.delete`): Remove for bodies, the
    // faces of a surface, features with what depends on them.
    let anything = !app.session.selection.is_empty();
    if ui
        .add_enabled(anything, egui::Button::new("Delete").shortcut_text("Del"))
        .clicked()
    {
        app.delete_selection();
        done = true;
        ui.close();
    }
    ui.separator();
    if ui.button("Fit view").clicked() {
        app.fit_view();
        done = true;
        ui.close();
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{self, Headless, new_app, pointer_button, pointer_move};
    use egui::{Order, vec2};
    use std::cell::Cell;

    fn tooltip_visible(h: &Headless) -> bool {
        h.ctx.memory(|m| {
            m.areas()
                .visible_layer_ids()
                .iter()
                .any(|l| l.order == Order::Tooltip)
        })
    }

    /// Rests the pointer on a button at the top-left corner of the screen and
    /// reports whether a tooltip is showing after a few frames.
    fn tooltip_after_hover(h: &mut Headless, enabled: bool) -> bool {
        let button = |ui: &mut egui::Ui| {
            ui.add_enabled(enabled, RibbonButton::new(Icon::Line, "Line", "Line (L)"));
        };
        h.run_with(vec![], button);
        h.run_with(vec![pointer_move(20.0, 20.0)], button);
        h.run_with(vec![], button);
        h.run_with(vec![], button);
        tooltip_visible(h)
    }

    #[test]
    fn tooltips_appear_without_delay() {
        // Control: egui's own style makes the pointer wait for a tooltip.
        let mut plain = Headless::new(headless::SCREEN, 1.0);
        assert!(
            !tooltip_after_hover(&mut plain, true),
            "the default style should delay tooltips, so this test proves nothing"
        );
        // The application's theme shows them straight away, on disabled buttons too.
        for enabled in [true, false] {
            let (mut h, _app) = headless::app(headless::SCREEN, 1.0);
            assert!(tooltip_after_hover(&mut h, enabled), "enabled: {enabled}");
        }
    }

    #[test]
    fn tooltip_settings_hold_in_both_themes() {
        let (h, _app) = headless::app(headless::SCREEN, 1.0);
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let i = h.ctx.style_of(theme).interaction.clone();
            assert_eq!(i.tooltip_delay, 0.0, "{theme:?}");
            assert_eq!(i.tooltip_grace_time, 0.0, "{theme:?}");
            assert!(!i.show_tooltips_only_when_still, "{theme:?}");
        }
    }

    #[test]
    fn ribbon_buttons_report_clicks_and_disabled_ones_do_not() {
        let mut h = Headless::new(vec2(400.0, 120.0), 1.0);
        let clicks = [Cell::new(0), Cell::new(0), Cell::new(0)];
        let frame = |h: &mut Headless, events: Vec<egui::Event>| {
            h.run_with(events, |ui| {
                ui.horizontal(|ui| {
                    let first = tool_button(ui, Icon::Line, "Line", "Line (L)", true);
                    let disabled = ui
                        .add_enabled(false, RibbonButton::new(Icon::Fix, "Fix", "Fix"))
                        .clicked();
                    let filled = ui
                        .add(
                            RibbonButton::new(Icon::FinishSketch, "Finish", "Finish")
                                .fill(Color32::GREEN),
                        )
                        .clicked();
                    for (cell, hit) in clicks.iter().zip([first, disabled, filled]) {
                        cell.set(cell.get() + hit as u32);
                    }
                });
            });
        };
        let click = |h: &mut Headless, x: f32| {
            frame(h, vec![pointer_move(x, 20.0)]);
            frame(h, vec![pointer_button(x, 20.0, true)]);
            frame(h, vec![pointer_button(x, 20.0, false)]);
        };
        let counts = || clicks.iter().map(Cell::get).collect::<Vec<_>>();
        frame(&mut h, vec![]);
        // Buttons are at least 44 points wide and sit left to right from the
        // corner with the default 8 point spacing: 0..44, 52..96, 104..148.
        click(&mut h, 20.0);
        assert_eq!(counts(), [1, 0, 0], "first button");
        click(&mut h, 70.0);
        assert_eq!(counts(), [1, 0, 0], "a disabled button must not click");
        click(&mut h, 130.0);
        assert_eq!(counts(), [1, 0, 1], "filled button");
    }

    #[test]
    fn ribbon_button_is_compact_and_wide_enough() {
        let mut h = Headless::new(vec2(400.0, 120.0), 1.0);
        let mut sizes = Vec::new();
        h.run_with(vec![], |ui| {
            sizes.clear();
            for label in ["Arc", "Offset Plane", "Perpendicular"] {
                sizes.push(
                    ui.add(RibbonButton::new(Icon::Arc, label, "tip"))
                        .rect
                        .size(),
                );
            }
        });
        for s in &sizes {
            assert_eq!(s.y, 54.0);
            assert!(s.x >= 44.0, "{s:?}");
        }
        assert!(
            sizes[1].x > sizes[0].x && sizes[2].x > sizes[1].x,
            "{sizes:?}"
        );
    }

    fn click_at(h: &mut Headless, app: &mut CadApp, p: egui::Pos2) {
        h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
        h.app_frame_with(app, vec![pointer_button(p.x, p.y, true)]);
        h.app_frame_with(app, vec![pointer_button(p.x, p.y, false)]);
        h.settle(app, 2);
    }

    fn hover_at(h: &mut Headless, app: &mut CadApp, p: egui::Pos2) {
        for _ in 0..3 {
            h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
        }
    }

    fn rect_of(h: &Headless, id: egui::Id) -> egui::Rect {
        h.ctx.read_response(id).expect("widget shown").rect
    }

    fn sketch_app(ppp: f32) -> (Headless, CadApp) {
        let (mut h, mut app) = new_app(ppp);
        headless::enter_sketch(&mut h, &mut app);
        (h, app)
    }

    #[test]
    fn a_variant_picked_from_the_dropdown_is_activated_and_kept_on_the_button() {
        let (mut h, mut app) = sketch_app(1.0);
        let id = family_button_id(&CIRCLE);
        let width = rect_of(&h, id.with("main")).width();
        assert_eq!(shown_variant(&app.sketch, &CIRCLE).caption, "Center Circle");
        assert_eq!(CIRCLE.key_for(&app.sketch, &CIRCLE.variants[0]), "C");
        let popup = id.with("drop").with("popup");
        let at = rect_of(&h, id.with("drop")).center();
        click_at(&mut h, &mut app, at);
        assert!(egui::Popup::is_id_open(&h.ctx, popup), "the dropdown opens");
        let item = |h: &Headless, name: &str| {
            marked(&h.ctx, egui::Id::new(("variant", "Circle", name)))
                .unwrap_or_else(|| panic!("{name} listed"))
        };
        for v in CIRCLE.variants {
            item(&h, v.name);
        }
        let at = item(&h, "2-Point Circle").center();
        click_at(&mut h, &mut app, at);
        assert_eq!(app.sketch.tool, SketchTool::Circle(CircleMode::TwoPoint));
        assert!(
            !egui::Popup::is_id_open(&h.ctx, popup),
            "the dropdown closes"
        );
        // The button now shows that variant, keeps its width, and the
        // shortcut moved with it.
        let shown = shown_variant(&app.sketch, &CIRCLE);
        assert_eq!(
            (shown.caption, shown.icon),
            ("2-Point Circle", Icon::CircleTwoPoint)
        );
        assert_eq!(rect_of(&h, id.with("main")).width(), width);
        assert_eq!(CIRCLE.key_for(&app.sketch, &CIRCLE.variants[1]), "C");
        assert_eq!(CIRCLE.key_for(&app.sketch, &CIRCLE.variants[0]), "");
        // Its main part activates the variant shown.
        app.sketch.set_tool(SketchTool::Select);
        h.settle(&mut app, 1);
        let at = rect_of(&h, id.with("main")).center();
        click_at(&mut h, &mut app, at);
        assert_eq!(app.sketch.tool, SketchTool::Circle(CircleMode::TwoPoint));
        // Every variant can be picked: the tangent ones have their command.
        let at = rect_of(&h, id.with("drop")).center();
        click_at(&mut h, &mut app, at);
        let at = item(&h, "3-Tangent Circle").center();
        click_at(&mut h, &mut app, at);
        assert_eq!(
            app.sketch.tool,
            SketchTool::Circle(CircleMode::ThreeTangent)
        );
        app.sketch
            .set_tool(SketchTool::Circle(CircleMode::TwoPoint));
        h.settle(&mut app, 1);
        // Esc closes the dropdown and keeps the tool.
        let at = rect_of(&h, id.with("drop")).center();
        click_at(&mut h, &mut app, at);
        assert!(egui::Popup::is_id_open(&h.ctx, popup));
        let esc = |pressed| egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        h.app_frame_with(&mut app, vec![esc(true), esc(false)]);
        h.settle(&mut app, 1);
        assert!(!egui::Popup::is_id_open(&h.ctx, popup));
        assert_eq!(app.sketch.tool, SketchTool::Circle(CircleMode::TwoPoint));
        // The shortcut activates the variant on the button too.
        app.sketch.set_tool(SketchTool::Select);
        app.sketch
            .activate(SketchTool::Circle(CircleMode::default()));
        assert_eq!(app.sketch.tool, SketchTool::Circle(CircleMode::TwoPoint));
    }

    #[test]
    fn every_family_lists_its_variants_with_one_enabled() {
        for f in FAMILIES {
            assert!(f.variants.len() >= 2, "{}", f.name);
            assert!(
                f.variants.iter().any(|v| availability(v.action).0),
                "{}",
                f.name
            );
            for v in f.variants {
                if let Action::Tool(t) = v.action {
                    assert!(f.contains(t) && family_of(t).is_some_and(|g| std::ptr::eq(g, f)));
                }
            }
        }
        // The modes of every tool family are on the dropdowns.
        for f in FAMILIES {
            let Some(Action::Tool(t)) = f.variants.first().map(|v| v.action) else {
                continue;
            };
            for m in t.modes() {
                assert!(
                    f.variants.iter().any(|v| v.action == Action::Tool(m.tool)),
                    "{:?}",
                    m.tool
                );
            }
        }
        assert_eq!(family_of(SketchTool::Point).map(|f| f.name), None);
        assert_eq!(
            family_of(SketchTool::Slot(SlotMode::Overall)).map(|f| f.name),
            Some("Slot")
        );
    }

    /// Entry names of a menu, submenus as `Parent > Child`.
    fn names(entries: &[MenuEntry]) -> Vec<String> {
        let mut out = Vec::new();
        for e in entries {
            match e {
                MenuEntry::Item(t) => out.push(t.name.to_string()),
                MenuEntry::Inline(f) => out.extend(f.variants.iter().map(|v| v.name.to_string())),
                MenuEntry::Family(f) => out.extend(
                    f.variants
                        .iter()
                        .map(|v| format!("{} > {}", f.name, v.name)),
                ),
                MenuEntry::Group(_, name, items) => {
                    out.extend(items.iter().map(|t| format!("{name} > {}", t.name)))
                }
                MenuEntry::Separator => {}
            }
        }
        out
    }

    #[test]
    fn the_panel_menus_follow_the_specified_order() {
        let create = names(CREATE_MENU);
        let expect = [
            "Line",
            "Midpoint Line",
            "Rectangle > 2-Point Rectangle",
            "Rectangle > 3-Point Rectangle",
            "Rectangle > Center Rectangle",
            "Circle > Center Diameter Circle",
            "Circle > 2-Point Circle",
            "Circle > 3-Point Circle",
            "Circle > 2-Tangent Circle",
            "Circle > 3-Tangent Circle",
            "Arc > 3-Point Arc",
            "Arc > Center Point Arc",
            "Arc > Tangent Arc",
            "Polygon > Circumscribed Polygon",
            "Polygon > Inscribed Polygon",
            "Polygon > Edge Polygon",
            "Ellipse",
            "Slot > Center to Center Slot",
            "Slot > Overall Slot",
            "Slot > Center Point Slot",
            "Slot > 3-Point Arc Slot",
            "Slot > Center Point Arc Slot",
            "Spline > Fit Point Spline",
            "Spline > Control Point Spline",
            "Conic Curve",
            "Point",
            "Text",
            "Mirror",
            "Circular Pattern",
            "Rectangular Pattern",
            "Project / Include > Project",
            "Project / Include > Intersect",
            "Project / Include > Include 3D Geometry",
            "Project / Include > Project To Surface",
            "Project / Include > Intersection Curve",
            "Project / Include > Spun Profile",
            "Project / Include > Isoparametric Curve",
            "Sketch Dimension",
        ];
        assert_eq!(create, expect);
        let modify = names(MODIFY_MENU);
        let expect = [
            "Fillet",
            "Chamfer > Equal Distance Chamfer",
            "Chamfer > Distance And Angle Chamfer",
            "Chamfer > Two Distance Chamfer",
            "Trim",
            "Extend",
            "Break",
            "Sketch Scale",
            "Offset",
            "Blend Curve",
            "Move/Copy",
            "Change Parameters",
        ];
        assert_eq!(modify, expect);
        // Every sketch tool that has a ribbon button is in a panel menu (as an
        // entry or as a submenu).
        let all: Vec<String> = names(CREATE_MENU)
            .into_iter()
            .chain(names(MODIFY_MENU))
            .collect();
        let listed = |name: &str| {
            all.iter().any(|n| {
                n.rsplit(" > ").next() == Some(name) || n.starts_with(&format!("{name} > "))
            })
        };
        for e in MODIFY_BUTTONS.iter().chain([&&POINT, &&DIMENSION]) {
            assert!(listed(e.name), "{}", e.name);
        }
    }

    #[test]
    fn the_panel_menus_open_from_the_title_and_the_more_button() {
        let (mut h, mut app) = sketch_app(1.0);
        for title in ["CREATE", "MODIFY"] {
            let menu = group_menu_id(title);
            for key in [("group_title", title), ("group_more", title)] {
                let r = marked(&h.ctx, key).expect("shown");
                click_at(&mut h, &mut app, r.center());
                assert!(egui::Popup::is_id_open(&h.ctx, menu), "{key:?}");
                click_at(&mut h, &mut app, r.center());
                assert!(!egui::Popup::is_id_open(&h.ctx, menu), "{key:?} closes");
            }
        }
        // A family submenu of the CREATE menu activates a variant.
        let at = marked(&h.ctx, ("group_title", "CREATE")).unwrap().center();
        click_at(&mut h, &mut app, at);
        let row = marked(&h.ctx, egui::Id::new(("CREATE", "Rectangle"))).expect("Rectangle row");
        hover_at(&mut h, &mut app, row.center());
        h.settle(&mut app, 2);
        let item = marked(
            &h.ctx,
            egui::Id::new(("CREATE", "Rectangle", "3-Point Rectangle")),
        )
        .expect("submenu open");
        // Move along the row into the submenu, then click.
        hover_at(
            &mut h,
            &mut app,
            egui::pos2(item.left() + 4.0, row.center().y),
        );
        click_at(&mut h, &mut app, item.center());
        assert_eq!(
            app.sketch.tool,
            SketchTool::Rectangle(RectangleMode::ThreePoint)
        );
        // MODIFY > Change Parameters opens the parameter table.
        let at = marked(&h.ctx, ("group_title", "MODIFY")).unwrap().center();
        click_at(&mut h, &mut app, at);
        let item = marked(&h.ctx, egui::Id::new(("MODIFY", "Change Parameters"))).unwrap();
        click_at(&mut h, &mut app, item.center());
        assert!(matches!(app.dialog, Some(Dialog::Parameters { .. })));
    }

    #[test]
    fn modify_buttons_are_there_and_a_missing_command_disables_one() {
        let (mut h, mut app) = sketch_app(1.0);
        for e in MODIFY_BUTTONS {
            let r = marked(&h.ctx, ("ribbon", e.name)).unwrap_or_else(|| panic!("{}", e.name));
            let before = app.sketch.tool;
            click_at(&mut h, &mut app, r.center());
            match (availability(e.action), e.action) {
                ((true, _), Action::Tool(t)) => assert_eq!(app.sketch.tool, t, "{}", e.name),
                _ => assert_eq!(app.sketch.tool, before, "{} is disabled", e.name),
            }
            app.sketch.set_tool(SketchTool::Select);
        }
        // Chamfer, Scale and Move/Copy run commands that are registered, so
        // none of the buttons is disabled.
        for t in [SketchTool::Chamfer, SketchTool::Scale, SketchTool::Move] {
            assert!(t.is_wired(), "{t:?}");
        }
        assert!(MODIFY_BUTTONS.iter().all(|e| availability(e.action).0));
    }

    #[test]
    fn a_chamfer_type_from_the_modify_menu_starts_the_tool_with_that_type() {
        let (mut h, mut app) = sketch_app(1.0);
        assert_eq!(app.sketch.modify.opts.chamfer, ChamferKind::EqualDistance);
        // MODIFY > Chamfer > Two Distance Chamfer.
        let at = marked(&h.ctx, ("group_title", "MODIFY")).unwrap().center();
        click_at(&mut h, &mut app, at);
        let row = marked(&h.ctx, egui::Id::new(("MODIFY", "Chamfer"))).expect("Chamfer row");
        hover_at(&mut h, &mut app, row.center());
        h.settle(&mut app, 2);
        let item = marked(
            &h.ctx,
            egui::Id::new(("MODIFY", "Chamfer", "Two Distance Chamfer")),
        )
        .expect("submenu open");
        // Move along the row into the submenu, then click.
        hover_at(
            &mut h,
            &mut app,
            egui::pos2(item.left() + 4.0, row.center().y),
        );
        click_at(&mut h, &mut app, item.center());
        assert_eq!(app.sketch.tool, SketchTool::Chamfer);
        assert_eq!(app.sketch.modify.opts.chamfer, ChamferKind::TwoDistances);
        // The ribbon button and the shortcut-less entries keep that type.
        app.sketch.set_tool(SketchTool::Select);
        h.settle(&mut app, 1);
        let r = marked(&h.ctx, ("ribbon", "Chamfer")).expect("Chamfer button");
        click_at(&mut h, &mut app, r.center());
        assert_eq!(app.sketch.tool, SketchTool::Chamfer);
        assert_eq!(app.sketch.modify.opts.chamfer, ChamferKind::TwoDistances);
        for kind in ChamferKind::ALL {
            run_action(&mut app, Action::Chamfer(kind));
            assert_eq!(app.sketch.modify.opts.chamfer, kind);
            assert_eq!(app.sketch.tool, SketchTool::Chamfer);
        }
    }

    #[test]
    fn the_project_include_submenu_starts_the_projection_tools() {
        // Project, Intersect and Include 3D Geometry are tools with their
        // dialog; the rest of the family is still missing. Project has
        // its key.
        let tools: Vec<(&str, Option<SketchTool>, &str)> = PROJECT
            .iter()
            .map(|e| {
                let t = match e.action {
                    Action::Tool(t) => Some(t),
                    _ => None,
                };
                (e.name, t, e.key)
            })
            .collect();
        assert_eq!(
            tools[..3],
            [
                (
                    "Project",
                    Some(SketchTool::Project(ProjectMode::Project)),
                    "P"
                ),
                (
                    "Intersect",
                    Some(SketchTool::Project(ProjectMode::Intersect)),
                    ""
                ),
                (
                    "Include 3D Geometry",
                    Some(SketchTool::Project(ProjectMode::Include)),
                    ""
                ),
            ]
        );
        assert!(tools[3..].iter().all(|(_, t, _)| t.is_none()));
        assert!(PROJECT[..3].iter().all(|e| availability(e.action).0));
        assert_eq!(POINT.key, "", "Point has no key");
        // CREATE > Project / Include > Intersect.
        let (mut h, mut app) = sketch_app(1.0);
        let at = marked(&h.ctx, ("group_title", "CREATE")).unwrap().center();
        click_at(&mut h, &mut app, at);
        let row = marked(&h.ctx, egui::Id::new(("CREATE", "Project / Include")))
            .expect("Project / Include row");
        hover_at(&mut h, &mut app, row.center());
        h.settle(&mut app, 2);
        let item = marked(
            &h.ctx,
            egui::Id::new(("CREATE", "Project / Include", "Intersect")),
        )
        .expect("submenu open");
        hover_at(
            &mut h,
            &mut app,
            egui::pos2(item.left() + 4.0, row.center().y),
        );
        click_at(&mut h, &mut app, item.center());
        assert_eq!(app.sketch.tool, SketchTool::Project(ProjectMode::Intersect));
        h.settle(&mut app, 2);
        let dialog =
            egui::LayerId::new(egui::Order::Middle, egui::Id::new("sketch_project_dialog"));
        assert!(
            h.ctx
                .memory(|m| m.areas().visible_layer_ids().contains(&dialog)),
            "the Intersect dialog is open"
        );
        // It sits inside the viewport, clear of the side panel.
        let rect = h
            .ctx
            .memory(|m| m.area_rect(egui::Id::new("sketch_project_dialog")))
            .unwrap();
        assert!(app.viewport_rect.contains_rect(rect), "{rect:?}");
        // The ribbon's Project / Include button starts Project; its dropdown
        // holds the family.
        app.sketch.set_tool(SketchTool::Select);
        h.settle(&mut app, 2);
        assert_eq!(shown_variant(&app.sketch, &PROJECT_FAMILY).name, "Project");
        assert_eq!(
            PROJECT_FAMILY.key_for(&app.sketch, &PROJECT_FAMILY.variants[0]),
            "P"
        );
        let id = family_button_id(&PROJECT_FAMILY);
        let at = rect_of(&h, id.with("main")).center();
        click_at(&mut h, &mut app, at);
        assert_eq!(app.sketch.tool, SketchTool::Project(ProjectMode::Project));
        app.sketch.set_tool(SketchTool::Select);
        h.settle(&mut app, 1);
        let at = rect_of(&h, id.with("drop")).center();
        click_at(&mut h, &mut app, at);
        let item = marked(
            &h.ctx,
            egui::Id::new(("variant", "Project / Include", "Include 3D Geometry")),
        )
        .expect("the dropdown lists the family");
        click_at(&mut h, &mut app, item.center());
        assert_eq!(app.sketch.tool, SketchTool::Project(ProjectMode::Include));
    }

    #[test]
    fn the_sketch_ribbon_fits_the_default_window() {
        for ppp in [1.0, 1.5] {
            let (h, _app) = sketch_app(ppp);
            let finish = marked(&h.ctx, ("ribbon", "Finish Sketch")).unwrap();
            // Inside the toolbar's margin, so no scroll bar appears.
            assert!(
                finish.right() <= headless::SCREEN.x - 8.0,
                "Finish Sketch at {finish:?} needs scrolling"
            );
        }
    }

    /// In a window too narrow for the ribbon it scrolls, with the scroll bar
    /// under it: the group titles still open their menus.
    #[test]
    fn a_ribbon_that_scrolls_keeps_its_group_titles_clickable() {
        let (mut h, mut app) = headless::app(egui::vec2(1000.0, 800.0), 1.0);
        h.settle(&mut app, 3);
        headless::enter_sketch(&mut h, &mut app);
        for title in ["CREATE", "MODIFY"] {
            let Some(r) = marked(&h.ctx, ("group_title", title)) else {
                continue;
            };
            if r.right() > 1000.0 {
                continue;
            }
            click_at(&mut h, &mut app, r.center());
            assert!(
                egui::Popup::is_id_open(&h.ctx, group_menu_id(title)),
                "{title} opens in a narrow window"
            );
            click_at(&mut h, &mut app, r.center());
        }
    }

    /// Dumps pictures of the sketch ribbon menus, the sketch palette and
    /// the Grid and Snaps menu when `DEUTERIUMCAD_PREVIEW_DIR` is set.
    #[test]
    fn preview_sketch_ui() {
        let Some(dir) = headless::output_dir() else {
            return;
        };
        for ppp in [1.0f32, 1.5] {
            let px = |v: f32| (v * ppp) as usize;
            let (mut h, mut app) = sketch_app(ppp);
            for args in [
                json!({"start": [-30.0, -20.0], "end": [30.0, -20.0]}),
                json!({"start": [30.0, -20.0], "end": [30.0, 15.0]}),
            ] {
                app.run("sketch.line", args).unwrap();
            }
            app.run(
                "sketch.circle",
                json!({"center": [-10.0, 5.0], "radius": 12.0}),
            )
            .unwrap();
            app.sketch
                .activate(SketchTool::Rectangle(RectangleMode::default()));
            h.settle(&mut app, 3);
            let img = h.app_frame(&mut app);
            img.save_png(&dir.join(format!("sketch-window@{ppp}.png")), 1);
            // The side panel with the palette and the rectangle types.
            let palette = egui::PanelState::load(&h.ctx, egui::Id::new("properties"))
                .unwrap()
                .outer_rect;
            let r = palette.expand(4.0).intersect(h.ctx.content_rect());
            img.crop(px(r.left()), px(r.top()), px(r.width()), px(r.height()))
                .save_png(&dir.join(format!("palette@{ppp}.png")), 1);
            // Menus fade in: let them settle before taking the picture; Esc
            // closes them again.
            let esc = |h: &mut Headless, app: &mut CadApp| {
                let key = |pressed| egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                };
                h.app_frame_with(app, vec![key(true), key(false)]);
                h.settle(app, 2);
            };
            // The circle dropdown.
            let id = family_button_id(&CIRCLE);
            let at = rect_of(&h, id.with("drop")).center();
            click_at(&mut h, &mut app, at);
            let at = marked(
                &h.ctx,
                egui::Id::new(("variant", "Circle", "3-Point Circle")),
            )
            .unwrap()
            .center();
            hover_at(&mut h, &mut app, at);
            h.settle(&mut app, 20);
            let img = h.app_frame(&mut app);
            img.crop(0, 0, px(900.0), px(330.0))
                .save_png(&dir.join(format!("ribbon-dropdown@{ppp}.png")), 1);
            esc(&mut h, &mut app);
            // The CREATE menu with its Circle submenu.
            let at = marked(&h.ctx, ("group_title", "CREATE")).unwrap().center();
            click_at(&mut h, &mut app, at);
            let row = marked(&h.ctx, egui::Id::new(("CREATE", "Circle"))).unwrap();
            hover_at(&mut h, &mut app, row.center());
            h.settle(&mut app, 20);
            let img = h.app_frame(&mut app);
            img.crop(0, 0, px(760.0), px(720.0))
                .save_png(&dir.join(format!("ribbon-create-menu@{ppp}.png")), 1);
            esc(&mut h, &mut app);
            // The MODIFY menu.
            let title = marked(&h.ctx, ("group_title", "MODIFY")).unwrap();
            click_at(&mut h, &mut app, title.center());
            h.settle(&mut app, 20);
            let img = h.app_frame(&mut app);
            img.crop(px(title.left() - 20.0), 0, px(520.0), px(420.0))
                .save_png(&dir.join(format!("ribbon-modify-menu@{ppp}.png")), 1);
            esc(&mut h, &mut app);
            // Grid and Snaps in the status bar.
            let button = marked(&h.ctx, ("status", "grid_and_snaps")).unwrap();
            click_at(&mut h, &mut app, button.center());
            h.settle(&mut app, 20);
            let img = h.app_frame(&mut app);
            let (w, hgt) = (720.0, 420.0);
            img.crop(
                px(headless::SCREEN.x - w),
                px(headless::SCREEN.y - hgt),
                px(w),
                px(hgt),
            )
            .save_png(&dir.join(format!("grid-snaps-menu@{ppp}.png")), 1);
            // The smallest window: the palette scrolls below the view buttons.
            let (mut h, mut app) = headless::app(vec2(800.0, 500.0), ppp);
            h.settle(&mut app, 3);
            headless::enter_sketch(&mut h, &mut app);
            app.sketch.activate(SketchTool::Slot(SlotMode::default()));
            h.settle(&mut app, 3);
            h.app_frame(&mut app)
                .save_png(&dir.join(format!("sketch-narrow@{ppp}.png")), 1);
        }
    }

    /// Dumps pictures of the ribbon when `DEUTERIUMCAD_PREVIEW_DIR` is set.
    #[test]
    fn preview_ribbon() {
        let Some(dir) = headless::output_dir() else {
            return;
        };
        for ppp in [1.0f32, 1.5] {
            let (mut h, mut app) = new_app(ppp);
            let crop_h = (140.0 * ppp) as usize;
            let img = h.app_frame(&mut app);
            img.crop(0, 0, img.width, crop_h)
                .save_png(&dir.join(format!("ribbon-model@{ppp}.png")), 1);
            // A tooltip over the Revolve button (third in the first group).
            for _ in 0..3 {
                h.app_frame_with(&mut app, vec![pointer_move(130.0, 50.0)]);
            }
            h.app_frame(&mut app)
                .crop(0, 0, (700.0 * ppp) as usize, (200.0 * ppp) as usize)
                .save_png(&dir.join(format!("tooltip@{ppp}.png")), 2);
            h.app_frame_with(&mut app, vec![pointer_move(900.0, 600.0)]);
            headless::enter_sketch(&mut h, &mut app);
            let img = h.app_frame(&mut app);
            img.crop(0, 0, img.width, crop_h)
                .save_png(&dir.join(format!("ribbon-sketch@{ppp}.png")), 1);
            // Two entities selected enable most constraints; the polygon tool
            // adds its side-count field.
            let line = |end: [f64; 2]| json!({"start": [0.0, 0.0], "end": end});
            app.run("sketch.line", line([10.0, 0.0])).unwrap();
            app.run("sketch.line", line([0.0, 10.0])).unwrap();
            let sketch = app.session.active_sketch.unwrap();
            let ids: Vec<u32> = app
                .session
                .document
                .sketch(sketch)
                .unwrap()
                .sketch
                .entities
                .keys()
                .take(2)
                .map(|e| e.0)
                .collect();
            app.run("select.set", json!({"entities": ids})).unwrap();
            app.sketch.activate(SketchTool::Polygon(Default::default()));
            h.settle(&mut app, 3);
            h.app_frame(&mut app)
                .crop(0, 0, img.width, crop_h)
                .save_png(&dir.join(format!("ribbon-sketch-selection@{ppp}.png")), 1);
            // A narrow window: the sketch ribbon scrolls sideways.
            let (mut h, mut app) = headless::app(vec2(800.0, 500.0), ppp);
            h.settle(&mut app, 3);
            headless::enter_sketch(&mut h, &mut app);
            h.app_frame(&mut app)
                .crop(0, 0, (800.0 * ppp) as usize, crop_h)
                .save_png(&dir.join(format!("ribbon-narrow@{ppp}.png")), 1);
            // The feature dialog over the viewport.
            run_named(&mut app, "model.box");
            h.settle(&mut app, 3);
            h.app_frame(&mut app)
                .crop(0, 0, (800.0 * ppp) as usize, (420.0 * ppp) as usize)
                .save_png(&dir.join(format!("dialog@{ppp}.png")), 1);
        }
    }

    /// The rectangles of the tooltips showing now.
    fn tooltip_rects(h: &Headless) -> Vec<egui::Rect> {
        h.ctx.memory(|m| {
            m.areas()
                .visible_layer_ids()
                .into_iter()
                .filter(|l| l.order == Order::Tooltip)
                .filter_map(|l| m.area_rect(l.id))
                .collect()
        })
    }

    fn area_rect(h: &Headless, id: egui::Id) -> egui::Rect {
        h.ctx
            .memory(|m| m.area_rect(id))
            .unwrap_or_else(|| panic!("{id:?} is not shown"))
    }

    /// Rests the pointer on a row a while after the click that opened its
    /// menu (egui shows no tooltip right after a click).
    fn rest_on(h: &mut Headless, app: &mut CadApp, p: egui::Pos2) {
        h.settle(app, 14);
        hover_at(h, app, p);
        h.settle(app, 2);
    }

    #[test]
    fn the_tooltip_of_a_menu_row_sits_beside_the_row_and_not_over_the_rows_below() {
        let (mut h, mut app) = sketch_app(1.0);
        // The CREATE menu: a plain row.
        let at = marked(&h.ctx, ("group_title", "CREATE")).unwrap().center();
        click_at(&mut h, &mut app, at);
        let menu = area_rect(&h, group_menu_id("CREATE"));
        let row = marked(&h.ctx, egui::Id::new(("CREATE", "Ellipse"))).expect("row");
        rest_on(&mut h, &mut app, row.center());
        let tips = tooltip_rects(&h);
        assert_eq!(tips.len(), 1, "{tips:?}");
        let tip = tips[0];
        assert!(tip.left() >= row.right() - 0.5, "{tip:?} vs {row:?}");
        assert!(!tip.intersects(menu), "{tip:?} covers the menu {menu:?}");
        assert!(
            (tip.top() - row.top()).abs() < 8.0,
            "level with its row: {tip:?} vs {row:?}"
        );
        // The rows below are not covered.
        for below in ["Slot", "Spline", "Conic Curve", "Point"] {
            let r = marked(&h.ctx, egui::Id::new(("CREATE", below))).expect("row");
            assert!(!tip.intersects(r), "{tip:?} covers {below}: {r:?}");
        }
        // A row in a submenu: beside that submenu.
        let sub = marked(&h.ctx, egui::Id::new(("CREATE", "Rectangle"))).expect("row");
        hover_at(&mut h, &mut app, sub.center());
        h.settle(&mut app, 2);
        let item = marked(
            &h.ctx,
            egui::Id::new(("CREATE", "Rectangle", "3-Point Rectangle")),
        )
        .expect("submenu open");
        hover_at(
            &mut h,
            &mut app,
            egui::pos2(item.left() + 4.0, sub.center().y),
        );
        rest_on(&mut h, &mut app, item.center());
        let tips = tooltip_rects(&h);
        assert_eq!(tips.len(), 1, "{tips:?}");
        assert!(
            tips[0].left() >= item.right() - 0.5,
            "{:?} vs {item:?}",
            tips[0]
        );
        // A menu row that cannot be used has its tooltip too.
        let disabled = marked(&h.ctx, egui::Id::new(("CREATE", "Conic Curve"))).expect("row");
        rest_on(&mut h, &mut app, disabled.center());
        let tips = tooltip_rects(&h);
        assert_eq!(tips.len(), 1, "{tips:?}");
        assert!(tips[0].left() >= disabled.right() - 0.5);
    }

    #[test]
    fn the_tooltip_of_a_dropdown_row_sits_beside_the_dropdown() {
        let (mut h, mut app) = sketch_app(1.0);
        let id = family_button_id(&CIRCLE);
        let at = rect_of(&h, id.with("drop")).center();
        click_at(&mut h, &mut app, at);
        let popup =
            egui::Popup::default_response_id(&h.ctx.read_response(id.with("drop")).unwrap());
        let menu = area_rect(&h, popup);
        let row = marked(
            &h.ctx,
            egui::Id::new(("variant", "Circle", "3-Point Circle")),
        )
        .expect("row");
        rest_on(&mut h, &mut app, row.center());
        let tips = tooltip_rects(&h);
        assert_eq!(tips.len(), 1, "{tips:?}");
        assert!(
            tips[0].left() >= row.right() - 0.5,
            "{:?} vs {row:?}",
            tips[0]
        );
        assert!(!tips[0].intersects(menu), "{:?} covers {menu:?}", tips[0]);
    }

    #[test]
    fn the_tooltip_of_a_palette_row_does_not_cover_the_rows_of_the_palette() {
        let (mut h, mut app) = sketch_app(1.0);
        app.sketch.activate(SketchTool::Slot(SlotMode::default()));
        h.settle(&mut app, 3);
        let row = marked(&h.ctx, ("palette", "Overall Slot")).expect("row");
        let palette = egui::PanelState::load(&h.ctx, egui::Id::new("properties"))
            .unwrap()
            .outer_rect;
        rest_on(&mut h, &mut app, row.center());
        let tips = tooltip_rects(&h);
        assert_eq!(tips.len(), 1, "{tips:?}");
        let tip = tips[0];
        assert!(h.ctx.content_rect().contains_rect(tip));
        // (The palette sits at the right edge, so the tooltip goes left.)
        assert!(!tip.intersects(palette), "{tip:?} covers {palette:?}");
        // Beside the row: level with it, and none of the rows is covered.
        assert!((tip.top() - row.top()).abs() < 8.0, "{tip:?} vs {row:?}");
        for name in [
            "Center to Center Slot",
            "Overall Slot",
            "Center Point Slot",
            "3-Point Arc Slot",
            "Center Point Arc Slot",
        ] {
            let r = marked(&h.ctx, ("palette", name)).expect("row");
            assert!(!tip.intersects(r), "{tip:?} covers {name}: {r:?}");
        }
    }

    #[test]
    fn midpoint_line_and_control_point_spline_are_in_the_menus_and_start_their_tools() {
        let (mut h, mut app) = sketch_app(1.0);
        for action in [
            Action::Tool(SketchTool::Line(LineMode::Midpoint)),
            Action::Tool(SketchTool::Spline(SplineMode::ControlPoint)),
        ] {
            assert_eq!(availability(action), (true, None), "{action:?}");
        }
        // Line dropdown: the second entry.
        let id = family_button_id(&LINE);
        let at = rect_of(&h, id.with("drop")).center();
        click_at(&mut h, &mut app, at);
        let item =
            marked(&h.ctx, egui::Id::new(("variant", "Line", "Midpoint Line"))).expect("listed");
        click_at(&mut h, &mut app, item.center());
        assert_eq!(app.sketch.tool, SketchTool::Line(LineMode::Midpoint));
        // The button keeps the type and the key brings it back.
        assert_eq!(shown_variant(&app.sketch, &LINE).icon, Icon::MidpointLine);
        assert_eq!(LINE.key_for(&app.sketch, &LINE.variants[1]), "L");
        assert_eq!(LINE.key_for(&app.sketch, &LINE.variants[0]), "");
        app.sketch.set_tool(SketchTool::Select);
        h.settle(&mut app, 1);
        let at = rect_of(&h, id.with("main")).center();
        click_at(&mut h, &mut app, at);
        assert_eq!(app.sketch.tool, SketchTool::Line(LineMode::Midpoint));
        // CREATE menu: Spline > Control Point Spline.
        app.sketch.set_tool(SketchTool::Select);
        let at = marked(&h.ctx, ("group_title", "CREATE")).unwrap().center();
        click_at(&mut h, &mut app, at);
        let row = marked(&h.ctx, egui::Id::new(("CREATE", "Spline"))).expect("Spline row");
        hover_at(&mut h, &mut app, row.center());
        h.settle(&mut app, 2);
        let item = marked(
            &h.ctx,
            egui::Id::new(("CREATE", "Spline", "Control Point Spline")),
        )
        .expect("submenu open");
        hover_at(
            &mut h,
            &mut app,
            egui::pos2(item.left() + 4.0, row.center().y),
        );
        click_at(&mut h, &mut app, item.center());
        assert_eq!(
            app.sketch.tool,
            SketchTool::Spline(SplineMode::ControlPoint)
        );
        // Neither carries a "not available" note any more.
        for f in [&LINE, &SPLINE] {
            assert!(f.variants.iter().all(|v| availability(v.action).0));
        }
    }
}

//! Sketch settings and the controls that change them.
//!
//! - [`SnapSettings`] and [`GridSettings`]: the navigation-bar "Grid and
//!   Snaps" menu, shown in the status bar ([`status_controls`]); they live
//!   in [`crate::sketch_mode::SketchOptions`] and turn into
//!   [`SnapOptions`] in [`snap_options`].
//! - The SKETCH PALETTE, part of the side panel in sketch mode
//!   ([`palette_sections`], [`palette_footer`]; the panel itself is
//!   `ui::properties`): the active tool's FEATURE OPTIONS, the display
//!   OPTIONS, and pinned at the bottom AutoConstrain and Auto Dimension (their
//!   [`AutoSettings`] in the menu next to them) and Finish Sketch with Finish
//!   with AutoConstrain in the dropdown next to it. Unlike a floating
//!   palette it never covers the canvas or the command dialogs.

use crate::app::CadApp;
use crate::icons::{self, Icon};
use crate::sketch_mode::{SketchTool, SplineMode};
use crate::sketch_refsnap::RefGeometry;
use crate::sketch_snap::SnapOptions;
use crate::ui::{self, Action, MenuRow};
use egui::containers::menu::{MenuButton, MenuConfig};
use egui::{Color32, RichText};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Which geometric snaps and inferences are on (Grid and Snaps menu).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapSettings {
    /// Master switch: off disables every geometric snap and inference (the
    /// grid snap is separate).
    pub object_snap: bool,
    /// End points, free points and the sketch origin.
    pub points: bool,
    /// Midpoints of lines and arcs.
    pub midpoints: bool,
    /// Centres of circles and arcs.
    pub centers: bool,
    /// Intersections of two curves.
    pub intersections: bool,
    /// The nearest point on a curve.
    pub on_curve: bool,
    /// Horizontal / vertical alignment with points and the H/V inference of
    /// the segment being drawn.
    pub alignment: bool,
    /// Geometry of the other sketches and the model edges and vertices,
    /// projected onto the sketch plane ([`crate::sketch_refsnap`]).
    pub other_geometry: bool,
    /// The preference "Auto project edges on reference": a pick that
    /// snaps to that geometry projects it into the sketch (once per source)
    /// and ties the new point to the projection; off, the point is only
    /// placed there.
    pub auto_project: bool,
}

impl Default for SnapSettings {
    fn default() -> Self {
        Self {
            object_snap: true,
            points: true,
            midpoints: true,
            centers: true,
            intersections: true,
            on_curve: true,
            alignment: true,
            other_geometry: true,
            auto_project: true,
        }
    }
}

/// Grid spacing (Grid and Snaps → Grid Settings).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GridSettings {
    /// The spacing follows the zoom (about 60 pixels, rounded to 1, 2 or 5
    /// × 10ⁿ mm).
    pub adaptive: bool,
    /// Fixed spacing in millimetres.
    pub spacing: f64,
}

impl Default for GridSettings {
    fn default() -> Self {
        Self {
            adaptive: true,
            spacing: 10.0,
        }
    }
}

impl GridSettings {
    /// Smallest fixed spacing accepted, in millimetres.
    pub const MIN_SPACING: f64 = 1e-3;
    /// Largest fixed spacing accepted, in millimetres.
    pub const MAX_SPACING: f64 = 1e5;

    /// The grid step: `adaptive_step` or the fixed spacing.
    pub fn step(&self, adaptive_step: f64) -> f64 {
        if self.adaptive || !self.spacing.is_finite() {
            adaptive_step
        } else {
            self.spacing.clamp(Self::MIN_SPACING, Self::MAX_SPACING)
        }
    }
}

/// Preferences of AutoConstrain and Auto Dimension (the menu next to their
/// palette buttons): how far the geometry may be from a constraint for
/// AutoConstrain to add it (the Modify Geometry tolerance), and the
/// dimension scheme of Fully Define Sketch.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoSettings {
    /// Distance tolerance in mm: gaps and size differences to close.
    pub tolerance: f64,
    /// Angle tolerance in degrees: direction differences to close.
    pub angle: f64,
    /// Auto Dimension measures positions from the previous point (chain)
    /// instead of from the origin (baseline).
    pub chain: bool,
}

impl Default for AutoSettings {
    fn default() -> Self {
        Self {
            tolerance: cad_sketch::auto::DEFAULT_TOLERANCE,
            angle: cad_sketch::auto::DEFAULT_ANGLE_DEG,
            chain: false,
        }
    }
}

impl AutoSettings {
    /// Largest distance tolerance the palette offers, in mm.
    pub const MAX_TOLERANCE: f64 = 10.0;
    /// Largest angle tolerance, in degrees.
    pub const MAX_ANGLE: f64 = 45.0;

    /// The arguments of `sketch.auto_constrain`.
    pub fn constrain_args(&self) -> Value {
        let finite = |x: f64, max: f64, default: f64| {
            if x.is_finite() {
                x.clamp(0.0, max)
            } else {
                default
            }
        };
        let d = Self::default();
        json!({
            "tolerance": finite(self.tolerance, Self::MAX_TOLERANCE, d.tolerance),
            "angle": finite(self.angle, Self::MAX_ANGLE, d.angle),
        })
    }

    /// The arguments of `sketch.auto_dimension` for these entities (all
    /// when empty).
    pub fn dimension_args(&self, entities: &[cad_sketch::EntityId]) -> Value {
        let mut args = json!({"scheme": if self.chain { "chain" } else { "baseline" }});
        if !entities.is_empty() {
            args["entities"] = json!(entities.iter().map(|e| e.0).collect::<Vec<_>>());
        }
        args
    }
}

/// Runs AutoConstrain with the palette's tolerances and puts what it added
/// in the status bar and the log. With `finish` the sketch is finished
/// afterwards, also when nothing could be added (Finish with
/// AutoConstrain, which then says so: the messages panel opens); the
/// constraints are one undo step either way.
pub fn auto_constrain(app: &mut CadApp, finish: bool) {
    let args = app.sketch.options.auto.constrain_args();
    let (summary, failed) = match app.run("sketch.auto_constrain", args) {
        Ok(v) => (auto_constrain_summary(&v), false),
        Err(e) => (format!("AutoConstrain applied nothing: {e}"), true),
    };
    if finish {
        crate::dialogs::run_named(app, "sketch.finish");
        tell(app, format!("Finish with AutoConstrain: {summary}"));
        if failed {
            app.show_messages = true;
        }
    } else {
        tell(app, summary);
    }
}

/// Puts a message in the status bar (for a few seconds in sketch mode,
/// whose status line otherwise shows the tool's hint) and the log.
fn tell(app: &mut CadApp, msg: String) {
    app.session.log(msg.clone());
    if app.session.active_sketch.is_some() {
        app.sketch.say(msg.clone());
    }
    app.status = msg;
}

fn auto_constrain_summary(v: &Value) -> String {
    let added = v["added"].as_u64().unwrap_or(0);
    if added == 0 {
        return "AutoConstrain found nothing to add".into();
    }
    let kinds: Vec<String> = v["by_kind"]
        .as_object()
        .map(|m| {
            m.iter()
                .filter(|(_, n)| n.as_u64().unwrap_or(0) > 0)
                .map(|(k, n)| format!("{n} {}", k.replace('_', " ")))
                .collect()
        })
        .unwrap_or_default();
    format!(
        "AutoConstrain added {added} constraint{} ({}) · {} degree{} of freedom left",
        if added == 1 { "" } else { "s" },
        kinds.join(", "),
        v["dof"],
        if v["dof"].as_u64() == Some(1) {
            ""
        } else {
            "s"
        }
    )
}

/// Runs Auto Dimension (Fully Define Sketch) with the palette's scheme, on
/// the selected sketch entities when there are any, and puts the outcome in
/// the status bar.
pub fn auto_dimension(app: &mut CadApp) {
    let entities = app.session.selection.sketch_entities.clone();
    let args = app.sketch.options.auto.dimension_args(&entities);
    let msg = match app.run("sketch.auto_dimension", args) {
        Ok(v) => {
            let added = v["added"].as_u64().unwrap_or(0);
            let left = match v["dof"].as_u64() {
                Some(0) => "fully constrained".to_string(),
                Some(1) => "1 degree of freedom left".to_string(),
                Some(n) => format!("{n} degrees of freedom left"),
                None => String::new(),
            };
            format!(
                "Auto Dimension added {added} dimension{} · {left}",
                if added == 1 { "" } else { "s" }
            )
        }
        Err(e) => format!("Auto Dimension: {e}"),
    };
    tell(app, msg);
}

/// Applies the snap settings to the options the sketcher builds; `refs` is
/// the geometry outside the sketch, used when "Snap to other sketches and
/// model edges" is on.
pub fn apply<'a>(
    o: SnapOptions<'a>,
    s: &SnapSettings,
    refs: Option<&'a RefGeometry>,
) -> SnapOptions<'a> {
    if !s.object_snap {
        return SnapOptions {
            origin: false,
            curves: false,
            align: false,
            points: false,
            centers: false,
            midpoints: false,
            intersections: false,
            on_curve: false,
            hv_ref: None,
            chain_axis: None,
            refs: None,
            ..o
        };
    }
    SnapOptions {
        origin: o.origin && s.points,
        points: o.points && s.points,
        centers: o.centers && s.centers,
        midpoints: o.midpoints && s.midpoints,
        intersections: o.intersections && s.intersections,
        on_curve: o.on_curve && s.on_curve,
        align: o.align && s.alignment,
        hv_ref: o.hv_ref.filter(|_| s.alignment),
        chain_axis: o.chain_axis.filter(|_| s.alignment),
        refs: if s.other_geometry {
            refs.or(o.refs)
        } else {
            None
        },
        ..o
    }
}

/// The snap options of the active sketch: `base` (radius, grid, exclusions,
/// inference reference) with the Grid and Snaps settings and the cached
/// reference geometry applied.
pub fn snap_options<'a>(app: &'a CadApp, base: SnapOptions<'a>) -> SnapOptions<'a> {
    apply(
        base,
        &app.sketch.options.snaps,
        Some(&app.ref_snap.geometry),
    )
}

// ---------------------------------------------------------------------
// Grid and Snaps menu (status bar)
// ---------------------------------------------------------------------

/// A checkbox remembered for the headless tests under `key`.
fn check(
    ui: &mut egui::Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    value: &mut bool,
    text: &str,
    tip: &str,
) -> egui::Response {
    let r = ui
        .checkbox(value, text)
        .on_hover_text(tip)
        .on_disabled_hover_text(tip);
    ui::mark(ui, key, r.rect);
    r
}

/// Contents of the "Grid and Snaps" menu.
pub fn grid_and_snaps_menu(app: &mut CadApp, ui: &mut egui::Ui) {
    ui.set_min_width(260.0);
    check(
        ui,
        ("snaps", "layout_grid"),
        &mut app.show_grid,
        "Layout Grid",
        "Show the grid (on the sketch plane while sketching)",
    );
    check(
        ui,
        ("snaps", "grid"),
        &mut app.sketch.options.snap_to_grid,
        "Snap to Grid",
        "The cursor jumps to the grid while sketching (same as the palette's Snap)",
    );
    ui.menu_button("Grid Settings", |ui| {
        let settings = app.session.document.settings();
        if let Some(spacing) = settings.grid_spacing_mm {
            ui.label(format!(
                "Document grid: {}",
                settings.format(cad_doc::Value::mm(spacing))
            ));
        } else {
            grid_settings_ui(&mut app.sketch.options.grid, ui, settings);
        }
        if let Some(increment) = settings.snap_increment_mm {
            ui.label(format!(
                "Snap increment: {}",
                settings.format(cad_doc::Value::mm(increment))
            ));
        }
        if ui.button("Document settings…").clicked() {
            crate::document_settings::open(app);
            ui.close();
        }
    });
    ui.separator();
    let s = &mut app.sketch.options.snaps;
    check(
        ui,
        ("snaps", "object"),
        &mut s.object_snap,
        "Object Snap",
        "Snap to sketch geometry and infer constraints; off places points exactly at the cursor (the grid snap is separate)",
    );
    ui.add_enabled_ui(s.object_snap, |ui| {
        ui.indent("object_snaps", |ui| {
            for (key, value, text, tip) in [
                (
                    ("snaps", "points"),
                    &mut s.points,
                    "End points & points",
                    "End points of curves, free points and the sketch origin",
                ),
                (
                    ("snaps", "midpoints"),
                    &mut s.midpoints,
                    "Midpoints",
                    "Middle of lines and arcs",
                ),
                (
                    ("snaps", "centers"),
                    &mut s.centers,
                    "Centers",
                    "Centres of circles and arcs",
                ),
                (
                    ("snaps", "intersections"),
                    &mut s.intersections,
                    "Intersections",
                    "Where two curves cross",
                ),
                (
                    ("snaps", "on_curve"),
                    &mut s.on_curve,
                    "On curve",
                    "The nearest point on a curve",
                ),
                (
                    ("snaps", "alignment"),
                    &mut s.alignment,
                    "Horizontal/Vertical alignment",
                    "Line up with existing points (dashed guides) and make segments horizontal or vertical",
                ),
            ] {
                check(ui, key, value, text, tip);
            }
        });
        check(
            ui,
            ("snaps", "other"),
            &mut s.other_geometry,
            "Snap to other sketches and model edges",
            "Points and curves of the other sketches and the edges and corners of the bodies, \
             projected onto the sketch plane",
        );
        ui.add_enabled_ui(s.other_geometry, |ui| {
            ui.indent("auto_project", |ui| {
                check(
                    ui,
                    ("snaps", "auto_project"),
                    &mut s.auto_project,
                    AUTO_PROJECT,
                    AUTO_PROJECT_TIP,
                );
            });
        });
    });
}

/// The name of the preference.
const AUTO_PROJECT: &str = "Auto project edges on reference";
/// What it does.
const AUTO_PROJECT_TIP: &str = "A point placed on a model edge or corner, or on a curve or point \
     of another sketch, first projects that geometry into the sketch (purple, linked) and is \
     tied to the projection; off, the point is only placed there";

/// Grid Settings: adaptive or fixed spacing.
fn grid_settings_ui(
    grid: &mut GridSettings,
    ui: &mut egui::Ui,
    settings: cad_doc::DocumentSettings,
) {
    ui.set_min_width(190.0);
    ui.radio_value(&mut grid.adaptive, true, "Adaptive")
        .on_hover_text("The spacing follows the zoom");
    ui.radio_value(&mut grid.adaptive, false, "Fixed")
        .on_hover_text("The same spacing at every zoom");
    let speed = (grid.spacing * 0.01).max(0.001);
    ui.add_enabled_ui(!grid.adaptive, |ui| {
        ui.horizontal(|ui| {
            ui.label("Spacing");
            ui.add(
                egui::DragValue::new(&mut grid.spacing)
                    .custom_formatter(move |value, _| {
                        settings.format_number(cad_doc::Value::mm(value))
                    })
                    .custom_parser(move |text| {
                        settings
                            .parse_input(text, cad_doc::Unit::Length, &|_| None)
                            .ok()
                            .map(|v| v.value)
                    })
                    .range(GridSettings::MIN_SPACING..=GridSettings::MAX_SPACING)
                    .speed(speed)
                    .max_decimals(3)
                    .suffix(format!(" {}", settings.length_unit.symbol())),
            );
        });
    });
}

/// The snap controls of the status bar (the navigation-bar Grid and
/// Snaps menu): the menu and two quick switches. Call inside a right-to-left
/// layout; the menu ends up rightmost.
pub fn status_controls(app: &mut CadApp, ui: &mut egui::Ui) {
    let (r, _) = MenuButton::from_button(egui::Button::new(
        RichText::new("Grid and Snaps \u{23f7}").small(),
    ))
    .config(MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside))
    .ui(ui, |ui| grid_and_snaps_menu(app, ui));
    let r = r.on_hover_text("Grid display, grid spacing and the snaps used while sketching");
    ui::mark(ui, ("status", "grid_and_snaps"), r.rect);
    let o = &mut app.sketch.options;
    for (key, on, text, tip) in [
        (
            ("status", "object_snap"),
            &mut o.snaps.object_snap,
            "Object snap",
            "Snap to sketch geometry while sketching",
        ),
        (
            ("status", "grid_snap"),
            &mut o.snap_to_grid,
            "Grid snap",
            "Snap to the grid while sketching",
        ),
    ] {
        let r = ui
            .selectable_label(*on, RichText::new(text).small())
            .on_hover_text(tip);
        if r.clicked() {
            *on = !*on;
        }
        ui::mark(ui, key, r.rect);
    }
}

// ---------------------------------------------------------------------
// Sketch palette
// ---------------------------------------------------------------------

/// Is the palette showing in the side panel (not hidden from the View
/// menu)? When it is not, the settings of the modify tools move to a strip
/// over the viewport.
pub fn palette_open(app: &CadApp, _ctx: &egui::Context) -> bool {
    app.show_palette
        && app.session.active_sketch.is_some()
        && app.appearance.inspector == crate::appearance::DockMode::Expanded
        && !app.focus_canvas
}

/// The palette's sections in the side panel while a sketch is active: the
/// active tool's FEATURE OPTIONS and the display OPTIONS.
pub fn palette_sections(app: &mut CadApp, ui: &mut egui::Ui) {
    palette_contents(app, ui);
}

/// The palette's footer, pinned to the bottom of the side panel so it is
/// always in reach: AutoConstrain and Auto Dimension, then Finish Sketch.
pub fn palette_footer(app: &mut CadApp, ui: &mut egui::Ui) {
    ui.add_space(4.0);
    automate_row(app, ui);
    ui.add_space(4.0);
    finish_row(app, ui);
    ui.add_space(4.0);
}

/// A collapsible palette section.
fn section(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::CollapsingHeader::new(RichText::new(title).small().strong())
        .id_salt(("palette_section", title))
        .default_open(true)
        .show(ui, add);
}

fn palette_contents(app: &mut CadApp, ui: &mut egui::Ui) {
    ui.spacing_mut().item_spacing.y = 3.0;
    let tool = app.sketch.tool;
    if let Some(family) = ui::family_of(tool) {
        section(ui, "FEATURE OPTIONS", |ui| {
            for v in family.variants {
                let (enabled, note) = ui::availability(v.action);
                let current = matches!(v.action, Action::Tool(t) if t == tool);
                let r = MenuRow {
                    icon: Some(v.icon),
                    text: v.name,
                    note,
                    shortcut: "",
                    enabled,
                    checked: current,
                    submenu: false,
                    full_width: true,
                }
                .show(ui, egui::Id::new(("palette_variant", v.name)));
                let r = ui::row_tip(r, v.tip);
                ui::mark(ui, ("palette", v.name), r.rect);
                if r.clicked()
                    && let Action::Tool(t) = v.action
                {
                    app.sketch.set_tool(t);
                }
            }
            if matches!(tool, SketchTool::Polygon(_)) {
                ui.horizontal(|ui| {
                    ui.label("Sides");
                    let mut n = app.sketch.polygon_sides.clamp(3, 64) as i32;
                    if ui.add(egui::DragValue::new(&mut n).range(3..=64)).changed() {
                        app.sketch.polygon_sides = n as u32;
                    }
                });
            }
            if matches!(tool, SketchTool::Spline(SplineMode::ControlPoint)) {
                spline_degree_rows(ui, app);
            }
        });
    } else if tool == SketchTool::Select || tool.has_options() {
        // The selection modes, the chamfer type, the offset chain: the
        // settings that used to float over the viewport.
        section(ui, "FEATURE OPTIONS", |ui| {
            crate::sketch_mode::tool_options(ui, app);
            if tool == SketchTool::Select {
                change_degree_rows(ui, app);
            }
        });
    } else if !tool.modes().is_empty() {
        section(ui, "FEATURE OPTIONS", |ui| {
            crate::sketch_mode::mode_row(ui, app)
        });
    }
    section(ui, "OPTIONS", |ui| options_ui(app, ui));
}

/// Finish Sketch, with its dropdown next to it: Finish
/// with AutoConstrain (one row, so the palette stays short enough to move
/// around in the default window).
fn finish_row(app: &mut CadApp, ui: &mut egui::Ui) {
    const GREEN: Color32 = Color32::from_rgb(45, 110, 60);
    // Room to spare for the dropdown button, as in `automate_row`.
    let gap = ui.spacing().item_spacing.x;
    let width = (ui.available_width() - MENU_BUTTON_ROOM - gap)
        .floor()
        .max(60.0);
    ui.horizontal(|ui| {
        let finish = ui
            .add_sized(
                [width, 26.0],
                egui::Button::new(
                    RichText::new("Finish Sketch")
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(GREEN),
            )
            .on_hover_text("Finish Sketch - leave sketch mode");
        ui::mark(ui, ("palette", "Finish Sketch"), finish.rect);
        if finish.clicked() {
            crate::dialogs::run_named(app, "sketch.finish");
        }
        let (r, _) = MenuButton::from_button(
            egui::Button::new(RichText::new("\u{23f7}").color(Color32::WHITE))
                .fill(GREEN)
                .min_size(egui::vec2(24.0, 26.0)),
        )
        .ui(ui, |ui| {
            let with = ui.button("Finish with AutoConstrain").on_hover_text(
                "Add the constraints the geometry nearly satisfies (AutoConstrain, one undo \
                 step), then leave sketch mode",
            );
            ui::mark(ui, ("palette", "Finish with AutoConstrain"), with.rect);
            if with.clicked() {
                auto_constrain(app, true);
            }
        });
        let r = r.on_hover_text("Finish with AutoConstrain");
        ui::mark(ui, ("palette", "Finish Sketch menu"), r.rect);
    });
}

/// Width kept free for the menu button of [`automate_row`], in points.
const MENU_BUTTON_ROOM: f32 = 32.0;

/// AutoConstrain and Auto Dimension side by side, with their preferences in
/// the menu next to them (one row, so Finish Sketch stays in view).
fn automate_row(app: &mut CadApp, ui: &mut egui::Ui) {
    // Sized from the palette's width with room to spare for the menu button
    // (about 28 points): a row wider than the window would widen it a
    // little every frame.
    let gap = ui.spacing().item_spacing.x;
    let width = ((ui.available_width() - MENU_BUTTON_ROOM - 2.0 * gap) / 2.0)
        .floor()
        .max(40.0);
    ui.horizontal(|ui| {
        let r = ui
            .add_sized(
                [width, 22.0],
                egui::Button::new(RichText::new("AutoConstrain").small()),
            )
            .on_hover_text(
                "AutoConstrain - add the coincident, horizontal/vertical, parallel, \
                 perpendicular, tangent, equal, concentric, midpoint, collinear and symmetric \
                 constraints the geometry already satisfies within the tolerances (set in \
                 the \u{23f7} menu)",
            );
        ui::mark(ui, ("palette", "AutoConstrain"), r.rect);
        if r.clicked() {
            auto_constrain(app, false);
        }
        let r = ui
            .add_sized(
                [width, 22.0],
                egui::Button::new(RichText::new("Auto Dimension").small()),
            )
            .on_hover_text(
                "Auto Dimension - add dimensions until the sketch (or the selection) is fully \
                 constrained: sizes, then positions from the origin",
            );
        ui::mark(ui, ("palette", "Auto Dimension"), r.rect);
        if r.clicked() {
            auto_dimension(app);
        }
        let (r, _) =
            MenuButton::from_button(egui::Button::new("\u{23f7}").min_size(egui::vec2(24.0, 22.0)))
                .config(
                    MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
                )
                .ui(ui, |ui| automate_settings(app, ui));
        let r = r.on_hover_text("AutoConstrain tolerances and the Auto Dimension scheme");
        ui::mark(ui, ("palette", "AUTOMATE settings"), r.rect);
    });
}

/// The preferences of AutoConstrain and Auto Dimension.
fn automate_settings(app: &mut CadApp, ui: &mut egui::Ui) {
    ui.set_min_width(230.0);
    ui.label(RichText::new("AutoConstrain tolerances").small().strong());
    let settings = app.session.document.settings();
    let a = &mut app.sketch.options.auto;
    labelled(ui, "Angle", |ui| {
        let r = ui
            .add(
                egui::DragValue::new(&mut a.angle)
                    .custom_formatter(move |value, _| {
                        settings.format_number(cad_doc::Value::deg(value))
                    })
                    .custom_parser(move |text| {
                        settings
                            .parse_input(text, cad_doc::Unit::Angle, &|_| None)
                            .ok()
                            .map(|v| v.value.to_degrees())
                    })
                    .range(0.0..=AutoSettings::MAX_ANGLE)
                    .speed(0.05)
                    .max_decimals(2)
                    .suffix(format!(" {}", settings.angle_unit.symbol())),
            )
            .on_hover_text("Directions this close become horizontal, parallel, tangent, …");
        ui::mark(ui, ("palette", "AutoConstrain angle"), r.rect);
    });
    labelled(ui, "Distance", |ui| {
        let r = ui
            .add(
                egui::DragValue::new(&mut a.tolerance)
                    .custom_formatter(move |value, _| {
                        settings.format_number(cad_doc::Value::mm(value))
                    })
                    .custom_parser(move |text| {
                        settings
                            .parse_input(text, cad_doc::Unit::Length, &|_| None)
                            .ok()
                            .map(|v| v.value)
                    })
                    .range(0.0..=AutoSettings::MAX_TOLERANCE)
                    .speed(0.001)
                    .max_decimals(4)
                    .suffix(format!(" {}", settings.length_unit.symbol())),
            )
            .on_hover_text("Points this close become coincident, sizes this close equal, …");
        ui::mark(ui, ("palette", "AutoConstrain tolerance"), r.rect);
    });
    ui.separator();
    check(
        ui,
        ("palette", "Chain dimensions"),
        &mut a.chain,
        "Chain dimensions",
        "Auto Dimension measures each position from the previous point along the axis \
         instead of from the origin",
    );
}

/// The degree of a control point spline: 5 (the default, for
/// general modelling) and 3 (fewer points, for sculpting).
fn spline_degree_rows(ui: &mut egui::Ui, app: &mut CadApp) {
    ui.label(RichText::new("Spline Degree").small());
    for (degree, label, tip) in [
        (
            5,
            "Degree 5",
            "Degree 5: smoother, the default for general modelling",
        ),
        (
            3,
            "Degree 3",
            "Degree 3: fewer points, G2 continuous throughout",
        ),
    ] {
        let r = MenuRow {
            icon: None,
            text: label,
            note: None,
            shortcut: "",
            enabled: true,
            checked: app.sketch.control_degree == degree,
            submenu: false,
            full_width: true,
        }
        .show(ui, egui::Id::new(("palette_degree", degree)));
        let r = ui::row_tip(r, tip);
        ui::mark(ui, ("palette", label), r.rect);
        if r.clicked() {
            app.sketch.control_degree = degree;
        }
    }
}

/// Change Spline Degree in the palette, while a control point
/// spline is selected: Degree 3 and Degree 5, the current one checked.
fn change_degree_rows(ui: &mut egui::Ui, app: &mut CadApp) {
    let Some((spline, current)) = crate::sketch_mode::spline_edit::selected_control_spline(app)
    else {
        return;
    };
    ui.label(RichText::new("Change Spline Degree").small());
    for (degree, label) in crate::sketch_mode::spline_edit::DEGREES {
        let r = MenuRow {
            icon: None,
            text: label,
            note: None,
            shortcut: "",
            enabled: true,
            checked: current == degree,
            submenu: false,
            full_width: true,
        }
        .show(ui, egui::Id::new(("palette_change_degree", degree)));
        let r = ui::row_tip(
            r,
            "Raising the degree keeps the shape and adds control points; lowering it \
             removes control points and can change the shape",
        );
        ui::mark(ui, ("palette", "Change Spline Degree", label), r.rect);
        if r.clicked() && current != degree {
            crate::sketch_mode::spline_edit::change_degree(app, spline, degree);
        }
    }
}

/// Is the construction linetype on: for the selection when there is one,
/// otherwise for new geometry?
fn construction_on(app: &CadApp) -> bool {
    let sel = &app.session.selection.sketch_entities;
    if sel.is_empty() {
        return app.sketch.construction;
    }
    app.sketch_ref()
        .is_some_and(|sk| sel.iter().all(|e| sk.is_construction(*e)))
}

/// Is the centerline linetype on: for the selected lines when there are
/// some, otherwise for new lines?
fn centerline_on(app: &CadApp) -> bool {
    let sel = &app.session.selection.sketch_entities;
    if sel.is_empty() {
        return app.sketch.centerline;
    }
    app.sketch_ref()
        .is_some_and(|sk| sel.iter().all(|e| sk.is_centerline(*e)))
}

/// A small square button with an icon.
fn icon_button(ui: &mut egui::Ui, icon: Icon, selected: bool, enabled: bool) -> egui::Response {
    let size = egui::vec2(26.0, 22.0);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, r) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let v = ui.style().interact_selectable(&r, selected);
        let painter = ui.painter();
        if selected || r.hovered() {
            painter.rect_filled(rect, 3.0, v.bg_fill);
        }
        if selected {
            painter.rect_stroke(
                rect,
                3.0,
                egui::Stroke::new(1.0, ui.visuals().hyperlink_color),
                egui::StrokeKind::Inside,
            );
        }
        let ink = if enabled {
            v.fg_stroke.color
        } else {
            ui.visuals().weak_text_color().gamma_multiply(0.6)
        };
        icons::paint(
            painter,
            egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(16.0)),
            icon,
            ink,
        );
    }
    r
}

/// A label on the left and controls on the right.
fn labelled(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        // In the colour of the checkbox captions below.
        let color = ui.visuals().widgets.inactive.fg_stroke.color;
        ui.label(RichText::new(label).color(color));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
    });
}

fn options_ui(app: &mut CadApp, ui: &mut egui::Ui) {
    let construction = construction_on(app);
    labelled(ui, "Linetype", |ui| {
        let r = icon_button(ui, Icon::Centerline, centerline_on(app), true).on_hover_text(
            "Centerline - lines that bound profiles and serve as revolve and mirror axes; a \
             dimension to one is a linear diameter: converts the selected lines, or new lines \
             when nothing is selected",
        );
        ui::mark(ui, ("palette", "Centerline"), r.rect);
        if r.clicked() {
            app.sketch_toggle_centerline();
        }
        let r = icon_button(ui, Icon::Construction, construction, true).on_hover_text(
            "Construction - reference geometry that forms no profiles: converts the \
             selection, or new geometry when nothing is selected (X)",
        );
        ui::mark(ui, ("palette", "Construction"), r.rect);
        if r.clicked() {
            app.sketch_toggle_construction();
        }
    });
    labelled(ui, "Look At", |ui| {
        let r = icon_button(ui, Icon::LookAt, false, true)
            .on_hover_text("Look At - view the sketch plane head-on");
        ui::mark(ui, ("palette", "Look At"), r.rect);
        if r.clicked() {
            app.look_at_sketch();
        }
    });
    let o = &mut app.sketch.options;
    check(
        ui,
        ("palette", "Sketch Grid"),
        &mut o.show_grid,
        "Sketch Grid",
        "Show the grid on the sketch plane",
    );
    check(
        ui,
        ("palette", "Snap"),
        &mut o.snap_to_grid,
        "Snap",
        "Snap the cursor to the grid",
    );
    let unavailable = |ui: &mut egui::Ui, text: &str, tip: &str| {
        let mut off = false;
        ui.add_enabled_ui(false, |ui| {
            check(ui, ("palette", text), &mut off, text, tip);
        });
    };
    unavailable(
        ui,
        "Slice",
        "Hide the part of the model in front of the sketch plane (not available yet)",
    );
    for (value, text, tip) in [
        (
            &mut o.show_profile,
            "Show Profile",
            "Shade the closed profiles",
        ),
        (&mut o.show_points, "Show Points", "Show the sketch points"),
        (
            &mut o.show_dimensions,
            "Show Dimensions",
            "Show the dimensions",
        ),
        (
            &mut o.show_dimension_names,
            "Show Dimension Names",
            "Show the parameter name of every dimension with its value (d3 = 40); a dimension \
             under the pointer always shows it",
        ),
        (
            &mut o.scale_first_dimension,
            "Scale Sketch at First Dimension",
            "Scale entire sketch at first dimension: the first dimension of a sketch without \
             fixed or projected geometry scales the whole sketch about the origin to the value \
             typed",
        ),
        (
            &mut o.show_constraints,
            "Show Constraints",
            "Show the constraint glyphs",
        ),
        (
            &mut o.show_construction,
            "Show Construction Geometries",
            "Show the construction geometry (hidden geometry cannot be picked or snapped to)",
        ),
    ] {
        check(ui, ("palette", text), value, text, tip);
    }
    // A preference (General > Design); DeuteriumCAD keeps it with the
    // snaps, so the Grid and Snaps menu has it too.
    check(
        ui,
        ("palette", AUTO_PROJECT),
        &mut o.snaps.auto_project,
        AUTO_PROJECT,
        AUTO_PROJECT_TIP,
    );
    check(
        ui,
        ("palette", "Show Projected Geometries"),
        &mut o.show_projected,
        "Show Projected Geometries",
        "Show the geometry projected from the model or other sketches",
    );
    unavailable(
        ui,
        "3D Sketch",
        "Draw off the sketch plane (not available yet)",
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{self, Headless, enter_sketch, new_app, pointer_button, pointer_move};
    use crate::sketch_snap::{SnapKind, find_snap};
    use cad_math::Vec2;
    use cad_sketch::Sketch;
    use serde_json::json;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    #[test]
    fn object_snap_off_leaves_only_the_grid() {
        let mut sk = Sketch::new();
        sk.add_point(v(10.0, 10.0));
        sk.add_line(v(0.0, 0.0), v(20.0, 0.0));
        let base = || SnapOptions {
            radius: 0.5,
            hv_ref: Some(v(-30.0, 10.0)),
            ..Default::default()
        };
        let on = SnapSettings::default();
        assert_eq!(
            find_snap(&sk, v(10.1, 10.2), &apply(base(), &on, None)).kind,
            Some(SnapKind::Point)
        );
        let off = SnapSettings {
            object_snap: false,
            ..Default::default()
        };
        for cursor in [v(10.1, 10.2), v(10.0, 0.1), v(0.2, 0.1), v(5.0, 10.1)] {
            let s = find_snap(&sk, cursor, &apply(base(), &off, None));
            assert_eq!(s.kind, None, "{cursor:?}");
            assert_eq!(s.pos, cursor);
            assert!(s.hv.is_none() && s.guides.is_empty() && s.implied(&sk).is_empty());
        }
        // The grid snap is separate.
        let grid = SnapOptions {
            grid: Some(5.0),
            ..base()
        };
        let s = find_snap(&sk, v(10.1, 10.2), &apply(grid, &off, None));
        assert_eq!((s.kind, s.pos), (Some(SnapKind::Grid), v(10.0, 10.0)));
    }

    #[test]
    fn single_snaps_switch_off_one_kind() {
        let mut sk = Sketch::new();
        sk.add_line(v(0.0, 0.0), v(20.0, 0.0));
        sk.add_circle(v(40.0, 0.0), 5.0);
        let snap_with = |s: &SnapSettings, at: Vec2, align: bool| {
            let o = SnapOptions {
                radius: 0.5,
                origin: false,
                align,
                ..Default::default()
            };
            find_snap(&sk, at, &apply(o, s, None)).kind
        };
        let snap = |s: &SnapSettings, at: Vec2| snap_with(s, at, false);
        let all = SnapSettings::default();
        assert_eq!(snap(&all, v(0.1, 0.1)), Some(SnapKind::EndPoint));
        assert_eq!(snap(&all, v(10.1, 0.1)), Some(SnapKind::Midpoint));
        assert_eq!(snap(&all, v(40.1, 0.1)), Some(SnapKind::Center));
        assert_eq!(snap(&all, v(6.0, 0.2)), Some(SnapKind::OnCurve));
        let without = |f: fn(&mut SnapSettings)| {
            let mut s = SnapSettings::default();
            f(&mut s);
            s
        };
        assert_eq!(
            snap(&without(|s| s.points = false), v(0.1, 0.1)),
            Some(SnapKind::OnCurve)
        );
        assert_eq!(
            snap(&without(|s| s.midpoints = false), v(10.1, 0.1)),
            Some(SnapKind::OnCurve)
        );
        assert_eq!(snap(&without(|s| s.centers = false), v(40.1, 0.1)), None);
        assert_eq!(snap(&without(|s| s.on_curve = false), v(6.0, 0.2)), None);
        // Alignment: a point level with the end point.
        assert_eq!(
            snap_with(&all, v(-30.0, 0.2), true),
            Some(SnapKind::Alignment)
        );
        assert_eq!(
            snap_with(&without(|s| s.alignment = false), v(-30.0, 0.2), true),
            None
        );
    }

    #[test]
    fn fixed_grid_spacing_replaces_the_adaptive_step() {
        let mut g = GridSettings::default();
        assert_eq!(g.step(20.0), 20.0);
        g.adaptive = false;
        g.spacing = 2.5;
        assert_eq!(g.step(20.0), 2.5);
        g.spacing = 0.0;
        assert_eq!(g.step(20.0), GridSettings::MIN_SPACING);
        let (_, mut app) = new_app(1.0);
        let adaptive = app.grid_step();
        app.sketch.options.grid = GridSettings {
            adaptive: false,
            spacing: 7.0,
        };
        assert_eq!(app.grid_step(), 7.0);
        assert_ne!(adaptive, 7.0);
    }

    /// Screen position of sketch point `uv` of the active sketch.
    fn screen(app: &CadApp, h: &Headless, uv: Vec2) -> egui::Pos2 {
        let frame = app
            .session
            .document
            .plane_of(app.session.active_sketch.unwrap())
            .unwrap();
        let (px, _) = app.camera.project(frame.uv_to_world(uv)).unwrap();
        let ppp = h.ctx.pixels_per_point();
        let rect = app.viewport_rect;
        egui::pos2(
            rect.min.x + px.x as f32 / ppp,
            rect.min.y + px.y as f32 / ppp,
        )
    }

    #[test]
    fn disabling_object_snap_in_the_app_frees_the_cursor() {
        let (mut h, mut app) = new_app(1.0);
        enter_sketch(&mut h, &mut app);
        app.run("sketch.point", json!({"at": [5.0, 5.0]})).unwrap();
        app.sketch.options.snap_to_grid = false;
        app.sketch.activate(SketchTool::Point);
        let target = screen(&app, &h, v(5.0, 5.0));
        let near = target + egui::vec2(4.0, 3.0);
        let cursor = |h: &mut Headless, app: &mut CadApp| {
            for _ in 0..2 {
                h.app_frame_with(app, vec![pointer_move(near.x, near.y)]);
            }
            app.sketch
                .cursor
                .clone()
                .expect("the cursor is over the sketch")
        };
        let c = cursor(&mut h, &mut app);
        assert_eq!((c.kind, c.pos), (Some(SnapKind::Point), v(5.0, 5.0)));
        // Off from the status bar.
        let r = ui::marked(&h.ctx, ("status", "object_snap")).expect("status bar toggle");
        h.app_frame_with(&mut app, vec![pointer_move(r.center().x, r.center().y)]);
        h.app_frame_with(
            &mut app,
            vec![pointer_button(r.center().x, r.center().y, true)],
        );
        h.app_frame_with(
            &mut app,
            vec![pointer_button(r.center().x, r.center().y, false)],
        );
        assert!(!app.sketch.options.snaps.object_snap);
        let c = cursor(&mut h, &mut app);
        assert_eq!(c.kind, None, "{c:?}");
        assert!(c.pos.distance(v(5.0, 5.0)) > 1e-3);
        // A click puts a free point there: no constraint.
        h.app_frame_with(&mut app, vec![pointer_button(near.x, near.y, true)]);
        h.app_frame_with(&mut app, vec![pointer_button(near.x, near.y, false)]);
        h.settle(&mut app, 1);
        let sk = app.sketch_ref().unwrap();
        // Two placed points besides the sketch's own origin point.
        assert_eq!(
            sk.points().filter(|(id, _)| !sk.is_reference(*id)).count(),
            2
        );
        assert!(sk.constraints.is_empty(), "{:?}", sk.constraints);
    }

    fn click(h: &mut Headless, app: &mut CadApp, at: egui::Pos2) {
        h.app_frame_with(app, vec![pointer_move(at.x, at.y)]);
        h.app_frame_with(app, vec![pointer_button(at.x, at.y, true)]);
        h.app_frame_with(app, vec![pointer_button(at.x, at.y, false)]);
        h.settle(app, 1);
    }

    #[test]
    fn palette_toggles_change_the_sketch_options() {
        let (mut h, mut app) = new_app(1.0);
        enter_sketch(&mut h, &mut app);
        let before = app.sketch.options.clone();
        for key in [
            ("palette", "Sketch Grid"),
            ("palette", "Snap"),
            ("palette", "Show Profile"),
            ("palette", "Show Points"),
            ("palette", "Show Dimensions"),
            ("palette", "Show Constraints"),
            ("palette", AUTO_PROJECT),
        ] {
            let r = ui::marked(&h.ctx, key).unwrap_or_else(|| panic!("{key:?} not shown"));
            click(&mut h, &mut app, r.center());
        }
        let o = &app.sketch.options;
        assert_eq!(o.show_grid, !before.show_grid);
        assert_eq!(o.snap_to_grid, !before.snap_to_grid);
        assert_eq!(o.show_profile, !before.show_profile);
        assert_eq!(o.show_points, !before.show_points);
        assert_eq!(o.show_dimensions, !before.show_dimensions);
        assert_eq!(o.show_constraints, !before.show_constraints);
        assert!(before.snaps.auto_project, "on by default");
        assert!(!o.snaps.auto_project);
        // The unavailable options stay off and change nothing.
        let r = ui::marked(&h.ctx, ("palette", "Slice")).unwrap();
        let snapshot = app.sketch.options.clone();
        click(&mut h, &mut app, r.center());
        assert_eq!(app.sketch.options, snapshot);
        // Linetype: construction for new geometry.
        let r = ui::marked(&h.ctx, ("palette", "Construction")).unwrap();
        click(&mut h, &mut app, r.center());
        assert!(app.sketch.construction);
        // FEATURE OPTIONS of the rectangle family switch the mode.
        app.sketch
            .activate(SketchTool::Rectangle(Default::default()));
        h.settle(&mut app, 2);
        let r = ui::marked(&h.ctx, ("palette", "Center Rectangle")).expect("feature options");
        click(&mut h, &mut app, r.center());
        assert_eq!(
            app.sketch.tool,
            SketchTool::Rectangle(crate::sketch_tools::RectangleMode::Center)
        );
        // Finish Sketch.
        let r = ui::marked(&h.ctx, ("palette", "Finish Sketch")).unwrap();
        click(&mut h, &mut app, r.center());
        assert!(app.session.active_sketch.is_none());
    }

    #[test]
    fn the_palette_is_part_of_the_side_panel_and_finish_sketch_stays_in_reach() {
        for size in [headless::SCREEN, egui::vec2(800.0, 500.0)] {
            let (mut h, mut app) = headless::app(size, 1.0);
            h.settle(&mut app, 3);
            enter_sketch(&mut h, &mut app);
            // The slot types make the tallest palette.
            app.sketch.activate(SketchTool::Slot(Default::default()));
            h.settle(&mut app, 3);
            let panel = panel_rect(&h).expect("the side panel");
            let vp = app.viewport_rect;
            let overlap = panel.intersect(vp);
            assert!(
                overlap.width() < 1.0 || overlap.height() < 1.0,
                "{size:?}: {panel:?} over {vp:?}"
            );
            for key in [
                ("palette", "Overall Slot"),
                ("palette", "AutoConstrain"),
                ("palette", "Finish Sketch"),
            ] {
                let r = ui::marked(&h.ctx, key).unwrap_or_else(|| panic!("{key:?}"));
                assert!(
                    panel.contains_rect(r),
                    "{size:?} {key:?}: {r:?} in {panel:?}"
                );
            }
            // The footer is pinned: Finish Sketch is on screen in a short
            // window too.
            let finish = ui::marked(&h.ctx, ("palette", "Finish Sketch")).unwrap();
            assert!(h.ctx.content_rect().contains_rect(finish), "{size:?}");
            assert!(
                finish.bottom() > panel.bottom() - 80.0,
                "{size:?}: {finish:?}"
            );
        }
    }

    #[test]
    fn hiding_the_palette_keeps_the_sketch_panel_and_its_header() {
        let (mut h, mut app) = new_app(1.0);
        enter_sketch(&mut h, &mut app);
        assert!(ui::marked(&h.ctx, ("palette", "Finish Sketch")).is_some());
        // (Marks stay from earlier frames: forget it to see if it comes back.)
        let forget = |h: &Headless| {
            h.ctx.data_mut(|d| {
                d.remove::<egui::Rect>(egui::Id::new(("ui_mark", ("palette", "Finish Sketch"))))
            })
        };
        forget(&h);
        app.show_palette = false;
        h.settle(&mut app, 3);
        assert!(ui::marked(&h.ctx, ("palette", "Finish Sketch")).is_none());
        assert!(panel_rect(&h).is_some(), "the properties are still there");
        // Without properties and palette there is no panel at all.
        app.show_properties = false;
        h.settle(&mut app, 3);
        let vp = app.viewport_rect;
        assert!(
            (vp.right() - h.ctx.content_rect().right()).abs() < 2.0,
            "{vp:?}"
        );
        forget(&h);
        app.show_palette = true;
        h.settle(&mut app, 3);
        assert!(ui::marked(&h.ctx, ("palette", "Finish Sketch")).is_some());
    }

    /// Regression: a row of buttons as wide as the palette widened it a
    /// little every frame. The rows with a menu button (AutoConstrain and
    /// Auto Dimension, Finish Sketch) fit in the panel.
    #[test]
    fn the_automate_row_fits_the_panel_and_keeps_its_width() {
        let (mut h, mut app) = new_app(1.0);
        enter_sketch(&mut h, &mut app);
        let width = |h: &Headless| panel_rect(h).unwrap().width();
        let first = width(&h);
        h.settle(&mut app, 8);
        assert!((width(&h) - first).abs() < 0.5, "{first} -> {}", width(&h));
        let panel = panel_rect(&h).unwrap();
        for key in [
            "AutoConstrain",
            "Auto Dimension",
            "AUTOMATE settings",
            "Finish Sketch",
            "Finish Sketch menu",
        ] {
            let r = ui::marked(&h.ctx, ("palette", key)).unwrap();
            assert!(panel.contains_rect(r), "{key}: {r:?} in {panel:?}");
        }
    }

    /// The command dialogs of the sketch (the patterns, Move/Copy, Project)
    /// sit in the viewport, never over the side panel and its palette.
    #[test]
    fn sketch_command_dialogs_sit_in_the_viewport_beside_the_panel() {
        use crate::sketch_mode::SketchTool;
        for (tool, id) in [
            (SketchTool::RectangularPattern, "sketch_pattern_dialog"),
            (SketchTool::CircularPattern, "sketch_pattern_dialog"),
            (SketchTool::Move, "sketch_move_dialog"),
        ] {
            let (mut h, mut app) = new_app(1.0);
            enter_sketch(&mut h, &mut app);
            app.sketch.activate(tool);
            h.settle(&mut app, 4);
            let panel = panel_rect(&h).unwrap();
            let dialog = h
                .ctx
                .memory(|m| m.area_rect(egui::Id::new(id)))
                .unwrap_or_else(|| panic!("{tool:?}: no dialog"));
            assert!(
                !dialog.intersects(panel),
                "{tool:?}: {dialog:?} over {panel:?}"
            );
            assert!(app.viewport_rect.contains_rect(dialog), "{tool:?}");
        }
    }

    /// The side panel (properties and sketch palette) on screen.
    fn panel_rect(h: &Headless) -> Option<egui::Rect> {
        egui::PanelState::load(&h.ctx, egui::Id::new("properties")).map(|s| s.outer_rect)
    }

    /// Constraint kinds of the active sketch, by name.
    fn kind_count(app: &CadApp, name: &str) -> usize {
        app.sketch_ref()
            .unwrap()
            .constraints
            .values()
            .filter(|c| c.kind.name() == name)
            .count()
    }

    fn sketch_dof(app: &CadApp) -> usize {
        let id = app.session.active_sketch.unwrap();
        app.session.document.solved_sketch(id).unwrap().solve.dof
    }

    #[test]
    fn the_palette_runs_auto_constrain_auto_dimension_and_finish_with_auto_constrain() {
        let (mut h, mut app) = new_app(1.0);
        enter_sketch(&mut h, &mut app);
        // A rectangle drawn as four separate lines, corners a few microns
        // apart and sides a few tenths of a degree off the axes.
        for (a, b) in [
            ([10.0, 5.0], [50.0, 5.12]),
            ([50.003, 5.118], [50.1, 25.05]),
            ([50.096, 25.053], [9.92, 24.97]),
            ([9.922, 24.974], [9.997, 5.002]),
        ] {
            app.run("sketch.line", json!({"start": a, "end": b}))
                .unwrap();
        }
        h.settle(&mut app, 2);
        assert_eq!(sketch_dof(&app), 16);
        let depth = app.session.document.undo_depth();
        let press = |h: &mut Headless, app: &mut CadApp, key: &str| {
            let at = ui::marked(&h.ctx, ("palette", key))
                .unwrap_or_else(|| panic!("{key} not shown"))
                .center();
            click(h, app, at);
        };
        press(&mut h, &mut app, "AutoConstrain");
        assert_eq!(
            app.session.document.undo_depth(),
            depth + 1,
            "one undo step"
        );
        assert_eq!(kind_count(&app, "Coincident"), 4);
        assert_eq!(kind_count(&app, "Horizontal"), 2);
        assert_eq!(kind_count(&app, "Vertical"), 2);
        assert_eq!(sketch_dof(&app), 4);
        assert!(
            app.status.starts_with("AutoConstrain added 8 constraints"),
            "{}",
            app.status
        );
        // Auto Dimension fully defines it: width, height and the corner.
        press(&mut h, &mut app, "Auto Dimension");
        assert_eq!(sketch_dof(&app), 0);
        assert_eq!(kind_count(&app, "Horizontal distance"), 2);
        assert_eq!(kind_count(&app, "Vertical distance"), 2);
        assert!(app.status.contains("fully constrained"), "{}", app.status);
        // The preference: a line 0.8° off horizontal is left alone at the
        // default 0.5°, made horizontal at 1°.
        let tilted = app
            .run(
                "sketch.line",
                json!({"start": [0, 40], "end": [30, 40.0 + 30.0 * 0.8f64.to_radians().tan()]}),
            )
            .unwrap()["entities"][0]
            .as_u64()
            .unwrap() as u32;
        h.settle(&mut app, 1);
        let horizontal = |app: &CadApp| {
            app.sketch_ref().unwrap().constraints.values().any(|c| {
                c.kind == cad_sketch::ConstraintKind::Horizontal(cad_sketch::EntityId(tilted))
            })
        };
        press(&mut h, &mut app, "AutoConstrain");
        assert!(!horizontal(&app), "{}", app.status);
        app.sketch.options.auto.angle = 1.0;
        h.settle(&mut app, 1);
        press(&mut h, &mut app, "AutoConstrain");
        assert!(horizontal(&app), "{}", app.status);
        // The menu next to the buttons holds the preferences; its chain
        // switch is the dimension scheme.
        press(&mut h, &mut app, "AUTOMATE settings");
        press(&mut h, &mut app, "Chain dimensions");
        assert!(app.sketch.options.auto.chain);
        assert!(ui::marked(&h.ctx, ("palette", "AutoConstrain angle")).is_some());
        egui::Popup::close_all(&h.ctx);
        h.settle(&mut app, 2);
        assert_eq!(
            app.sketch.options.auto.dimension_args(&[])["scheme"],
            "chain"
        );
        // Finish with AutoConstrain: the free line end next to the origin
        // goes onto it, then the sketch is finished.
        app.run(
            "sketch.line",
            json!({"start": [0.004, 0.003], "end": [-20, -30]}),
        )
        .unwrap();
        h.settle(&mut app, 1);
        let sketch = app.session.active_sketch.unwrap();
        press(&mut h, &mut app, "Finish Sketch menu");
        press(&mut h, &mut app, "Finish with AutoConstrain");
        assert!(app.session.active_sketch.is_none());
        let said = app.session.log.last().cloned().unwrap_or_default();
        assert!(
            said.starts_with("Finish with AutoConstrain: AutoConstrain added 1 constraint"),
            "{said}"
        );
        assert!(!app.show_messages, "nothing failed");
        let sk = &app.session.document.sketch(sketch).unwrap().sketch;
        assert!(sk.constraints.values().any(|c| matches!(
            c.kind,
            cad_sketch::ConstraintKind::Coincident(_, b) if b == Sketch::ORIGIN
        )));
    }

    /// Is the strip of the modify tools' settings over the viewport shown?
    fn strip_shown(h: &Headless) -> bool {
        let id = egui::Id::new("sketch_tool_strip");
        h.ctx
            .memory(|m| m.areas().visible_layer_ids().iter().any(|l| l.id == id))
    }

    fn click_mark(h: &mut Headless, app: &mut CadApp, key: (&str, &str)) {
        let r = ui::marked(&h.ctx, key).unwrap_or_else(|| panic!("{key:?} not shown"));
        click(h, app, r.center());
    }

    #[test]
    fn the_select_tool_lists_the_selection_modes_in_the_palette() {
        use crate::sketch_mode::SelectMode;
        let (mut h, mut app) = new_app(1.0);
        enter_sketch(&mut h, &mut app);
        assert_eq!(app.sketch.tool, SketchTool::Select);
        for mode in SelectMode::ALL {
            assert!(
                ui::marked(&h.ctx, ("palette", mode.label())).is_some(),
                "{mode:?}"
            );
        }
        click_mark(&mut h, &mut app, ("palette", "Freeform Selection"));
        assert_eq!(app.sketch.select_mode, SelectMode::Freeform);
        click_mark(&mut h, &mut app, ("palette", "Paint Selection"));
        assert_eq!(app.sketch.select_mode, SelectMode::Paint);
        click_mark(&mut h, &mut app, ("palette", "Window Selection"));
        assert_eq!(app.sketch.select_mode, SelectMode::Window);
    }

    #[test]
    fn the_modify_tools_settings_are_palette_options_and_the_strip_is_the_fallback() {
        use crate::sketch_mode::ChamferKind;
        let (mut h, mut app) = new_app(1.0);
        enter_sketch(&mut h, &mut app);
        // Chamfer: the type is a choice among rows.
        app.sketch.activate(SketchTool::Chamfer);
        h.settle(&mut app, 3);
        for label in ["Equal distance", "Two distances", "Distance and angle"] {
            assert!(ui::marked(&h.ctx, ("palette", label)).is_some(), "{label}");
        }
        click_mark(&mut h, &mut app, ("palette", "Two distances"));
        assert_eq!(app.sketch.modify.opts.chamfer, ChamferKind::TwoDistances);
        click_mark(&mut h, &mut app, ("palette", "Distance and angle"));
        assert_eq!(app.sketch.modify.opts.chamfer, ChamferKind::DistanceAngle);
        assert!(!strip_shown(&h), "the palette shows them, not the viewport");
        // Offset: the chain selection switch.
        app.sketch.activate(SketchTool::Offset);
        h.settle(&mut app, 3);
        assert!(app.sketch.modify.opts.offset_chain);
        click_mark(&mut h, &mut app, ("palette", "Chain selection"));
        assert!(!app.sketch.modify.opts.offset_chain);
        assert!(!strip_shown(&h));
        // Move/Copy keeps its Move Type and Create Copy in its own dialog,
        // so nothing in the palette, no strip.
        app.sketch.activate(SketchTool::Move);
        h.settle(&mut app, 3);
        assert!(ui::marked(&h.ctx, ("palette", "Rotate")).is_none());
        click_mark(&mut h, &mut app, ("move_dialog", "Create Copy"));
        assert!(app.sketch.modify.opts.copy);
        assert!(!strip_shown(&h));
        app.show_palette = false;
        h.settle(&mut app, 3);
        assert!(!strip_shown(&h), "the dialog has the settings");
        app.show_palette = true;
        // With the palette hidden the strip over the viewport takes over.
        app.show_palette = false;
        app.sketch.activate(SketchTool::Chamfer);
        h.settle(&mut app, 3);
        assert!(strip_shown(&h), "the palette is hidden");
        app.show_palette = true;
        h.settle(&mut app, 3);
        assert!(!strip_shown(&h));
        app.appearance.inspector = crate::appearance::DockMode::Compact;
        h.settle(&mut app, 3);
        assert!(
            strip_shown(&h),
            "a minimized palette keeps tool settings reachable"
        );
        app.appearance.inspector = crate::appearance::DockMode::Hidden;
        h.settle(&mut app, 3);
        assert!(
            strip_shown(&h),
            "a docked hidden palette keeps tool settings reachable"
        );
        app.appearance.inspector = crate::appearance::DockMode::Expanded;
        // Tools without settings never show it.
        app.show_palette = false;
        app.sketch.activate(SketchTool::Fillet);
        h.settle(&mut app, 3);
        assert!(!strip_shown(&h));
    }

    #[test]
    fn the_line_and_spline_types_and_the_spline_degree_are_palette_options() {
        use crate::sketch_mode::{LineMode, SplineMode};
        let (mut h, mut app) = new_app(1.0);
        enter_sketch(&mut h, &mut app);
        app.sketch.activate(SketchTool::Line(LineMode::default()));
        h.settle(&mut app, 3);
        click_mark(&mut h, &mut app, ("palette", "Midpoint Line"));
        assert_eq!(app.sketch.tool, SketchTool::Line(LineMode::Midpoint));
        click_mark(&mut h, &mut app, ("palette", "Line"));
        assert_eq!(app.sketch.tool, SketchTool::Line(LineMode::TwoPoint));
        // Splines: the type, and the degree for the control point spline.
        app.sketch
            .activate(SketchTool::Spline(SplineMode::default()));
        h.settle(&mut app, 3);
        click_mark(&mut h, &mut app, ("palette", "Control Point Spline"));
        assert_eq!(
            app.sketch.tool,
            SketchTool::Spline(SplineMode::ControlPoint)
        );
        h.settle(&mut app, 3);
        assert_eq!(app.sketch.control_degree, 5, "the default");
        click_mark(&mut h, &mut app, ("palette", "Degree 3"));
        assert_eq!(app.sketch.control_degree, 3);
        click_mark(&mut h, &mut app, ("palette", "Degree 5"));
        assert_eq!(app.sketch.control_degree, 5);
        click_mark(&mut h, &mut app, ("palette", "Fit Point Spline"));
        assert_eq!(app.sketch.tool, SketchTool::Spline(SplineMode::FitPoint));
    }
}

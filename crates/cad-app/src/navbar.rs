//! The navigation bar at the bottom centre of the viewport: Orbit,
//! Look At, Pan, Zoom, Fit, Display Settings ▾ and Grid and Snaps ▾.
//!
//! - **Orbit**, **Pan** and **Zoom** are modal tools for mouse-only users:
//!   while one is active (`CadApp::nav_tool`) a left-drag in the viewport
//!   performs that navigation instead of selecting or sketching (Zoom: drag
//!   up to zoom in, about the point where the drag started). Esc or a second
//!   click on the button ends it; the other buttons keep working.
//! - **Look At** turns the view to look straight at the selected planar
//!   face, else at the active sketch plane; with neither it waits for a
//!   click on a planar face or a plane (Esc cancels).
//! - **Fit** frames the model, like `F`.
//! - **Display Settings** ▾: visual style, camera and object visibility.
//! - **Grid and Snaps** ▾: the menu of the status bar
//!   ([`crate::sketch_settings::grid_and_snaps_menu`]).
//!
//! The glyphs are drawn from painter primitives like the ribbon icons.

use crate::app::{CadApp, DisplayMode, VIEWPORT_MARGIN};
use crate::camera::{Pose, view_rotation};
use crate::icons::{self, Icon};
use crate::pick;
use crate::ui;
use cad_doc::{BodyId, PlaneRef};
use cad_geom::Surface;
use cad_math::{DVec2, DVec3};
use egui::{
    Align2, Color32, CursorIcon, Id, Painter, Pos2, Rect, RichText, Sense, Shape, Stroke,
    StrokeKind, Vec2, pos2, vec2,
};

/// A modal tool of the navigation bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavTool {
    /// Left-drag orbits.
    Orbit,
    /// Left-drag pans.
    Pan,
    /// Left-drag zooms: up zooms in, down zooms out.
    Zoom,
    /// The next click on a planar face or a plane looks straight at it.
    LookAt,
    /// Drag a rectangle: the view zooms to it.
    ZoomWindow,
}

impl NavTool {
    /// Name shown on the button.
    pub fn name(self) -> &'static str {
        match self {
            NavTool::Orbit => "Orbit",
            NavTool::Pan => "Pan",
            NavTool::Zoom => "Zoom",
            NavTool::LookAt => "Look At",
            NavTool::ZoomWindow => "Zoom Window",
        }
    }

    /// Status-bar hint while the tool is active.
    pub fn hint(self) -> &'static str {
        match self {
            NavTool::Orbit => "Orbit: drag to turn the view · Esc or Orbit again to finish",
            NavTool::Pan => "Pan: drag to move the view · Esc or Pan again to finish",
            NavTool::Zoom => {
                "Zoom: drag up to zoom in, down to zoom out · Esc or Zoom again to finish"
            }
            NavTool::LookAt => "Look At: click a planar face or a plane · Esc cancels",
            NavTool::ZoomWindow => {
                "Zoom Window: drag a rectangle around what to zoom to · Esc or Zoom Window again \
                 to finish"
            }
        }
    }

    fn cursor(self, dragging: bool) -> CursorIcon {
        match self {
            NavTool::Orbit if dragging => CursorIcon::Grabbing,
            NavTool::Orbit => CursorIcon::Grab,
            NavTool::Pan => CursorIcon::Move,
            NavTool::Zoom => CursorIcon::ZoomIn,
            NavTool::LookAt | NavTool::ZoomWindow => CursorIcon::Crosshair,
        }
    }
}

/// Starts `tool`, or ends it when it is the active one.
pub fn toggle(app: &mut CadApp, tool: NavTool) {
    if app.nav_tool == Some(tool) {
        end(app);
    } else {
        app.nav_tool = Some(tool);
        app.hover = None;
        app.status = tool.hint().into();
    }
}

/// Ends the active navigation tool; returns whether one was active.
pub fn end(app: &mut CadApp) -> bool {
    if app.nav_tool.take().is_some() {
        app.hover = None;
        app.reset_status();
        true
    } else {
        false
    }
}

// ---------------------------------------------------------------------
// Viewport input
// ---------------------------------------------------------------------

/// Viewport input while a navigation tool is active, instead of selecting
/// or sketching: left-drags navigate, Look At picks with a click. Middle and
/// right drags, the wheel and the navigation gizmo keep working as always.
pub fn drive(
    app: &mut CadApp,
    ctx: &egui::Context,
    response: &egui::Response,
    rect: Rect,
    ppp: f32,
) {
    let Some(tool) = app.nav_tool else {
        return;
    };
    let to_px = |p: Pos2| {
        DVec2::new(
            ((p.x - rect.min.x) * ppp) as f64,
            ((p.y - rect.min.y) * ppp) as f64,
        )
    };
    let dragging = response.dragged_by(egui::PointerButton::Primary);
    if response.hovered() || dragging {
        ctx.set_cursor_icon(tool.cursor(dragging));
    }
    if dragging {
        let d = response.drag_delta() * ppp;
        let d = DVec2::new(d.x as f64, d.y as f64);
        match tool {
            NavTool::Orbit => app.orbit_view(d),
            NavTool::Pan => app.camera.pan(d),
            NavTool::Zoom => {
                let at = ctx.input(|i| i.pointer.press_origin()).map(to_px);
                app.camera.zoom((-d.y * 0.005).exp(), at);
            }
            NavTool::LookAt | NavTool::ZoomWindow => {}
        }
    }
    if tool == NavTool::ZoomWindow {
        if response.drag_started_by(egui::PointerButton::Primary) {
            app.zoom_window_from = ctx.input(|i| i.pointer.press_origin()).map(to_px);
        }
        if let (Some(a), Some(p)) = (
            app.zoom_window_from,
            response.hover_pos().or(ctx.pointer_latest_pos()),
        ) {
            let b = to_px(p);
            if response.drag_stopped() {
                app.camera.zoom_window(a, b);
                app.zoom_window_from = None;
            } else {
                // The rectangle being dragged.
                let pt = |v: DVec2| {
                    egui::pos2(rect.min.x + v.x as f32 / ppp, rect.min.y + v.y as f32 / ppp)
                };
                ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("zoom_window"),
                ))
                .rect_stroke(
                    Rect::from_two_pos(pt(a), pt(b)),
                    0.0,
                    Stroke::new(
                        1.0,
                        app.appearance
                            .theme
                            .highlight()
                            .profile_selected
                            .to_opaque(),
                    ),
                    StrokeKind::Inside,
                );
            }
        }
    }
    if tool == NavTool::LookAt {
        // Light up the planar face under the pointer.
        app.hover = response.hover_pos().and_then(|p| {
            let hit = face_hit(app, to_px(p))?;
            planar_face(app, hit.body, hit.face?).map(|_| pick::Hit { edge: None, ..hit })
        });
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos().or(response.hover_pos())
        {
            if let Some((point, normal)) = plane_at(app, to_px(pos)) {
                look_at_plane(app, point, normal, None);
                end(app);
            } else {
                app.status = "Look At: click a planar face or a plane".into();
            }
        }
    }
}

/// The face of a visible body under a pixel.
fn face_hit(app: &CadApp, px: DVec2) -> Option<pick::Hit> {
    let hidden = |b: BodyId| app.session.document.is_body_hidden(b);
    pick::pick(&app.scene, &app.camera, px, &hidden, 0.0).filter(|h| h.face.is_some())
}

/// A point and the outward normal of a planar face.
fn planar_face(app: &CadApp, body: BodyId, face: cad_brep::FaceId) -> Option<(DVec3, DVec3)> {
    let b = app.session.document.body(body)?;
    let Surface::Plane(plane) = &b.faces.get(face)?.surface else {
        return None;
    };
    Some((
        plane.frame.origin,
        b.face_normal_at(face, cad_math::Vec2::ZERO),
    ))
}

/// The planar face or the shown plane under a pixel: a point on it and the
/// normal to look along (a face's outward normal; a plane's normal on the
/// camera side).
fn plane_at(app: &CadApp, px: DVec2) -> Option<(DVec3, DVec3)> {
    if !app.origin.planes.iter().any(|shown| *shown) {
        let hit = face_hit(app, px)?;
        return planar_face(app, hit.body, hit.face?).map(|(_, n)| (hit.point, n));
    }
    let (plane, t) = app.pick_plane(px)?;
    let ray = app.camera.ray(px);
    let point = ray.origin + ray.dir * t;
    let normal = match &plane {
        PlaneRef::Face {
            hint: Some((_, n)), ..
        } => *n,
        other => {
            let n = app
                .plane_handles()
                .into_iter()
                .find(|h| &h.plane == other)?
                .frame
                .z;
            if n.dot(app.camera.eye() - point) < 0.0 {
                -n
            } else {
                n
            }
        }
    };
    Some((point, normal))
}

/// Animates the camera to look along `-normal` at the plane through
/// `point`, the target moved onto the plane. With `right` (a sketch's x
/// axis) that axis points right; otherwise the view stays upright (+Z up),
/// and a horizontal plane is seen as in the top or bottom view.
pub fn look_at_plane(app: &mut CadApp, point: DVec3, normal: DVec3, right: Option<DVec3>) {
    let n = normal.normalize();
    let up = match right {
        Some(x) => n.cross(x),
        None if n.z.abs() < 0.999 => DVec3::Z,
        None if n.z > 0.0 => DVec3::Y,
        None => DVec3::NEG_Y,
    };
    let goal = app.camera.goal();
    let target = goal.target - n * (goal.target - point).dot(n);
    app.camera.animate_to(Pose {
        target,
        distance: goal.distance,
        rotation: view_rotation(-n, up),
    });
}

/// The selected face, when it is planar.
fn selected_planar_face(app: &CadApp) -> Option<(DVec3, DVec3)> {
    let f = app.session.selection.faces.first()?;
    let body = app.session.document.body(f.body)?;
    let id = body.face_by_name(f.name)?;
    planar_face(app, f.body, id)
}

/// The Look At button: the selected planar face, else the active sketch
/// plane, else a click in the viewport picks the face or plane.
pub fn look_at(app: &mut CadApp) {
    if app.nav_tool == Some(NavTool::LookAt) {
        end(app);
    } else if let Some((point, normal)) = selected_planar_face(app) {
        look_at_plane(app, point, normal, None);
    } else if let Some(s) = app.session.active_sketch
        && let Some(frame) = app.session.document.plane_of(s)
    {
        look_at_plane(app, frame.origin, frame.z, Some(frame.x));
    } else {
        toggle(app, NavTool::LookAt);
    }
}

// ---------------------------------------------------------------------
// The bar
// ---------------------------------------------------------------------

/// Id of the bar's area.
pub fn bar_id() -> Id {
    Id::new("nav_bar")
}

/// Shows the bar centred at the bottom of `viewport` and stores its
/// rectangle in `app.nav_bar_rect`.
///
/// The bar is on the layer of the floating windows: in a small viewport the
/// sketch palette or a feature dialog that opens over it comes on top, and
/// a click brings either forward again, as windows do.
pub fn show(app: &mut CadApp, ui: &mut egui::Ui, viewport: Rect) {
    app.nav_bar_rect = Rect::NOTHING;
    if app.appearance.navigation == crate::appearance::DockMode::Hidden {
        return;
    }
    let ctx = ui.ctx().clone();
    let shown = egui::Area::new(bar_id())
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(pos2(
            viewport.center().x,
            viewport.bottom() - VIEWPORT_MARGIN,
        ))
        .order(egui::Order::Middle)
        .fade_in(false)
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style())
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if app.appearance.navigation == crate::appearance::DockMode::Compact {
                            if ui
                                .small_button("Navigation »")
                                .on_hover_text("Expand navigation toolbar")
                                .clicked()
                            {
                                app.appearance.navigation = crate::appearance::DockMode::Expanded;
                            }
                        } else {
                            bar(app, ui);
                            ui.separator();
                            crate::appearance::dock_controls(
                                ui,
                                "Navigation",
                                &mut app.appearance.navigation,
                            );
                        }
                    });
                });
        });
    app.nav_bar_rect = shown.response.rect;
}

fn bar(app: &mut CadApp, ui: &mut egui::Ui) {
    modal(
        app,
        ui,
        NavTool::Orbit,
        Glyph::Orbit,
        "Orbit: drag with the left button to turn the view (Esc or a second click ends it)",
    );
    let r = ui.add(
        NavButton::new(
            Glyph::Chevron,
            "Orbit type: Free Orbit or Constrained Orbit",
        )
        .narrow(),
    );
    ui::mark(ui, ("nav", "Orbit type"), r.rect);
    egui::Popup::menu(&r)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
        .align(egui::RectAlign::TOP_START)
        .show(|ui| {
            ui.set_min_width(170.0);
            for (free, text, tip) in [
                (
                    true,
                    "Free Orbit",
                    "Turn about the screen's axes; the view can roll",
                ),
                (
                    false,
                    "Constrained Orbit",
                    "Turn about the vertical; Z stays up",
                ),
            ] {
                let r = ui.radio(app.free_orbit == free, text).on_hover_text(tip);
                ui::mark(ui, ("nav", text), r.rect);
                if r.clicked() {
                    app.free_orbit = free;
                    if app.nav_tool != Some(NavTool::Orbit) {
                        toggle(app, NavTool::Orbit);
                    }
                }
            }
        });
    let r = ui.add(
        NavButton::new(
            Glyph::LookAt,
            "Look At: look straight at the selected planar face or the sketch plane, \
             or click one",
        )
        .selected(app.nav_tool == Some(NavTool::LookAt)),
    );
    ui::mark(ui, ("nav", "Look At"), r.rect);
    if r.clicked() {
        look_at(app);
    }
    modal(
        app,
        ui,
        NavTool::Pan,
        Glyph::Pan,
        "Pan: drag with the left button to move the view (Esc or a second click ends it)",
    );
    modal(
        app,
        ui,
        NavTool::Zoom,
        Glyph::Zoom,
        "Zoom: drag up to zoom in, down to zoom out (Esc or a second click ends it)",
    );
    modal(
        app,
        ui,
        NavTool::ZoomWindow,
        Glyph::ZoomWindow,
        "Zoom Window: drag a rectangle around what to zoom to",
    );
    let r = ui.add(NavButton::new(Glyph::Fit, "Fit: frame the whole model (F)"));
    ui::mark(ui, ("nav", "Fit"), r.rect);
    if r.clicked() {
        crate::view_gizmo::fit(app, true);
    }
    ui.separator();
    let r = ui.add(
        NavButton::new(
            Glyph::Display,
            "Display Settings: visual style, camera, object visibility",
        )
        .dropdown(),
    );
    ui::mark(ui, ("nav", "Display Settings"), r.rect);
    egui::Popup::menu(&r)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::TOP_START)
        .show(|ui| display_menu(app, ui));
    let r = ui.add(
        NavButton::new(
            Glyph::Grid,
            "Grid and Snaps: grid display, grid spacing and the snaps used while sketching",
        )
        .dropdown(),
    );
    ui::mark(ui, ("nav", "Grid and Snaps"), r.rect);
    egui::Popup::menu(&r)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::TOP_START)
        .show(|ui| crate::sketch_settings::grid_and_snaps_menu(app, ui));
}

/// A button of a modal tool: highlighted while the tool is active.
fn modal(app: &mut CadApp, ui: &mut egui::Ui, tool: NavTool, glyph: Glyph, tip: &str) {
    let r = ui.add(NavButton::new(glyph, tip).selected(app.nav_tool == Some(tool)));
    ui::mark(ui, ("nav", tool.name()), r.rect);
    if r.clicked() {
        toggle(app, tool);
    }
}

/// A small grey heading inside a menu.
fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).small().weak());
}

/// The Display Settings menu, in the specified order: Visual Style, Object
/// Visibility and Camera (Environment, Effects and Viewports are not in
/// DeuteriumCAD yet).
fn display_menu(app: &mut CadApp, ui: &mut egui::Ui) {
    ui.set_min_width(260.0);
    heading(ui, "VISUAL STYLE");
    for (i, (mode, text)) in DisplayMode::ALL.into_iter().enumerate() {
        let r = ui.radio(app.display == mode, text);
        let r = match i {
            0 => r.on_hover_text("Shortcut: 1"),
            2 => r.on_hover_text("Shortcut: 2"),
            3 => r.on_hover_text("Shortcut: 3"),
            _ => r,
        };
        ui::mark(ui, ("display", text), r.rect);
        if r.clicked() {
            app.display = mode;
        }
    }
    ui.separator();
    heading(ui, "OBJECT VISIBILITY");
    object_visibility(app, ui);
    ui.separator();
    heading(ui, "CAMERA");
    for (ortho, faces, text) in [
        (true, false, "Orthographic"),
        (false, false, "Perspective"),
        (false, true, "Perspective with Ortho Faces"),
    ] {
        let on = app.camera.ortho == ortho && app.camera.ortho_faces == faces;
        let r = ui.radio(on, text);
        ui::mark(ui, ("display", text), r.rect);
        if r.clicked() {
            app.camera.ortho = ortho;
            app.camera.ortho_faces = faces;
        }
    }
}

/// The Object Visibility list: a checkbox per kind of object, each
/// showing or hiding all of them (their own light bulbs follow).
fn object_visibility(app: &mut CadApp, ui: &mut egui::Ui) {
    use cad_doc::FeatureKind;
    let doc = &app.session.document;
    let analyses: Vec<(cad_doc::AnalysisId, bool, bool)> = doc
        .analyses()
        .iter()
        .map(|a| {
            (
                a.id,
                a.visible,
                matches!(a.kind, cad_doc::AnalysisKind::CenterOfMass),
            )
        })
        .collect();
    let features: Vec<(cad_doc::FeatureId, bool, bool)> = doc
        .features()
        .iter()
        .filter(|f| f.has_visibility())
        .map(|f| {
            (
                f.id,
                !doc.is_feature_hidden(f.id),
                matches!(f.kind, FeatureKind::Sketch(_)),
            )
        })
        .collect();
    let bodies: Vec<(cad_doc::BodyId, bool, bool)> = doc
        .bodies()
        .iter()
        .map(|(id, b)| (*id, !doc.is_body_hidden(*id), b.is_mesh()))
        .collect();
    let all = |v: &mut dyn Iterator<Item = bool>| {
        let mut any = false;
        let mut every = true;
        for x in v {
            any = true;
            every &= x;
        }
        any && every
    };
    let row = |ui: &mut egui::Ui, text: &str, on: bool, enabled: bool| -> Option<bool> {
        let mut v = on;
        let r = ui.add_enabled(enabled, egui::Checkbox::new(&mut v, text));
        ui::mark(ui, ("display", text), r.rect);
        r.changed().then_some(v)
    };
    if let Some(v) = row(
        ui,
        "All Analysis",
        all(&mut analyses.iter().map(|a| a.1)),
        !analyses.is_empty(),
    ) {
        for a in &analyses {
            app.session.document.set_analysis_visible(a.0, v);
        }
    }
    let mut origin = app.origin.bulb() == crate::visibility::Bulb::On;
    let r = ui.checkbox(&mut origin, "Origins");
    ui::mark(ui, ("display", "Origin"), r.rect);
    if r.changed() {
        app.origin.set_all(origin);
    }
    let planes: Vec<_> = features.iter().filter(|f| !f.2).collect();
    if let Some(v) = row(
        ui,
        "Construction Planes",
        all(&mut planes.iter().map(|f| f.1)),
        !planes.is_empty(),
    ) {
        for f in planes {
            app.set_feature_visible(f.0, v);
        }
    }
    let sketches: Vec<_> = features.iter().filter(|f| f.2).collect();
    if let Some(v) = row(
        ui,
        "Sketches",
        all(&mut sketches.iter().map(|f| f.1)),
        !sketches.is_empty(),
    ) {
        for f in sketches {
            app.set_feature_visible(f.0, v);
        }
    }
    let r = ui.checkbox(&mut app.sketch.options.show_dimensions, "Sketch Dimensions");
    ui::mark(ui, ("display", "Sketch Dimensions"), r.rect);
    let solids: Vec<_> = bodies.iter().filter(|b| !b.2).collect();
    if let Some(v) = row(
        ui,
        "Bodies",
        all(&mut solids.iter().map(|b| b.1)),
        !solids.is_empty(),
    ) {
        for b in solids {
            app.set_body_visible(b.0, v);
        }
    }
    let meshes: Vec<_> = bodies.iter().filter(|b| b.2).collect();
    if let Some(v) = row(
        ui,
        "Mesh Bodies",
        all(&mut meshes.iter().map(|b| b.1)),
        !meshes.is_empty(),
    ) {
        for b in meshes {
            app.set_body_visible(b.0, v);
        }
    }
    let com: Vec<_> = analyses.iter().filter(|a| a.2).collect();
    if let Some(v) = row(
        ui,
        "Center of Mass",
        all(&mut com.iter().map(|a| a.1)),
        !com.is_empty(),
    ) {
        for a in com {
            app.session.document.set_analysis_visible(a.0, v);
        }
    }
    let r = ui.checkbox(&mut app.show_grid, "Layout Grid");
    ui::mark(ui, ("display", "Layout Grid"), r.rect);
}

// ---------------------------------------------------------------------
// Buttons and glyphs
// ---------------------------------------------------------------------

/// What a button of the bar shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Glyph {
    Orbit,
    LookAt,
    Pan,
    Zoom,
    Fit,
    Display,
    Grid,
    /// A dashed window and a magnifier.
    ZoomWindow,
    /// Only a ▾ (the Orbit type menu).
    Chevron,
}

/// Size of a bar button without a dropdown arrow, in points.
const BUTTON: Vec2 = vec2(28.0, 26.0);
/// Extra width of a button with a dropdown arrow.
const DROPDOWN: f32 = 11.0;

/// An icon button of the bar, optionally with a ▾ (it opens a menu).
struct NavButton<'a> {
    glyph: Glyph,
    tip: &'a str,
    selected: bool,
    dropdown: bool,
    narrow: bool,
}

impl<'a> NavButton<'a> {
    fn new(glyph: Glyph, tip: &'a str) -> Self {
        Self {
            glyph,
            tip,
            selected: false,
            dropdown: false,
            narrow: false,
        }
    }

    /// A narrow button showing only a ▾ (beside the button it belongs to).
    fn narrow(mut self) -> Self {
        self.narrow = true;
        self
    }

    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn dropdown(mut self) -> Self {
        self.dropdown = true;
        self
    }
}

impl egui::Widget for NavButton<'_> {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let size = if self.narrow {
            vec2(DROPDOWN + 2.0, BUTTON.y)
        } else {
            BUTTON + vec2(if self.dropdown { DROPDOWN } else { 0.0 }, 0.0)
        };
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                ui.is_enabled(),
                self.selected,
                self.tip,
            )
        });
        if ui.is_rect_visible(rect) {
            let v = ui.style().interact_selectable(&response, self.selected);
            let painter = ui.painter();
            if self.selected || response.hovered() || response.is_pointer_button_down_on() {
                painter.rect_filled(rect, 4.0, v.bg_fill);
            }
            if self.selected {
                painter.rect_stroke(
                    rect,
                    4.0,
                    Stroke::new(1.0, ui.visuals().hyperlink_color),
                    StrokeKind::Inside,
                );
            }
            if !self.narrow {
                let icon = Rect::from_center_size(
                    pos2(rect.left() + BUTTON.x / 2.0, rect.center().y),
                    Vec2::splat(18.0),
                );
                paint_glyph(painter, icon, self.glyph, v.fg_stroke.color);
            }
            if self.dropdown || self.narrow {
                let c = pos2(rect.right() - DROPDOWN / 2.0 - 1.0, rect.center().y + 1.0);
                painter.add(Shape::convex_polygon(
                    vec![
                        c + vec2(-3.0, -1.6),
                        c + vec2(3.0, -1.6),
                        c + vec2(0.0, 1.9),
                    ],
                    v.fg_stroke.color,
                    Stroke::NONE,
                ));
            }
        }
        response.on_hover_text(self.tip)
    }
}

/// A filled arrowhead with its tip at `tip`, pointing along `dir`.
fn head(painter: &Painter, tip: Pos2, dir: Vec2, len: f32, half: f32, ink: Color32) {
    let u = dir.normalized();
    let n = vec2(-u.y, u.x);
    let base = tip - u * len;
    painter.add(Shape::convex_polygon(
        vec![tip, base + n * half, base - n * half],
        ink,
        Stroke::NONE,
    ));
}

/// Paints a glyph of the bar in `rect` (about 18 × 18 points), designed on
/// a 20 × 20 grid.
fn paint_glyph(painter: &Painter, rect: Rect, glyph: Glyph, ink: Color32) {
    if glyph == Glyph::LookAt {
        icons::paint(painter, rect, Icon::LookAt, ink);
        return;
    }
    let ppp = painter.pixels_per_point().max(0.5);
    let k = rect.width() / 20.0;
    let p = |x: f32, y: f32| rect.min + vec2(x, y) * k;
    // Whole physical pixels, like the ribbon icons.
    let main_px = (1.5 * ppp).round().max(2.0);
    let main = Stroke::new(main_px / ppp, ink);
    let thin = Stroke::new((0.5 * main_px).round().max(1.0) / ppp, ink);
    let dim = ink.gamma_multiply(0.45);
    match glyph {
        Glyph::Orbit => {
            // A ball inside an orbit that ends in an arrow: the ring runs
            // from the bottom left over the top round to the bottom right.
            let pi = std::f32::consts::PI;
            painter.circle(p(10.0, 10.0), 2.8 * k, dim, thin);
            let ring = |t: f32| p(10.0 + 8.4 * t.cos(), 10.0 + 5.6 * t.sin());
            let (t0, t1) = (0.68 * pi, 2.2 * pi);
            let pts: Vec<Pos2> = (0..=36)
                .map(|i| ring(t0 + (t1 - t0) * i as f32 / 36.0))
                .collect();
            painter.add(Shape::line(pts, main));
            let tangent = ring(t1 + 0.02) - ring(t1 - 0.02);
            head(painter, ring(t1 + 0.3), tangent, 4.4 * k, 3.0 * k, ink);
        }
        Glyph::Pan => {
            let c = 10.0;
            painter.line_segment([p(c, 4.5), p(c, 15.5)], main);
            painter.line_segment([p(4.5, c), p(15.5, c)], main);
            for (tip, dir) in [
                (p(c, 1.0), vec2(0.0, -1.0)),
                (p(c, 19.0), vec2(0.0, 1.0)),
                (p(1.0, c), vec2(-1.0, 0.0)),
                (p(19.0, c), vec2(1.0, 0.0)),
            ] {
                head(painter, tip, dir, 4.0 * k, 3.2 * k, ink);
            }
        }
        Glyph::Zoom => {
            painter.circle_stroke(p(8.5, 8.5), 6.0 * k, main);
            painter.line_segment(
                [p(13.0, 13.0), p(18.5, 18.5)],
                Stroke::new(main.width + 1.0 / ppp, ink),
            );
            painter.line_segment([p(5.5, 8.5), p(11.5, 8.5)], thin);
            painter.line_segment([p(8.5, 5.5), p(8.5, 11.5)], thin);
        }
        Glyph::Fit => {
            // Corner brackets around a box: zoom to the extents.
            for (x, y, dx, dy) in [
                (2.0, 2.0, 1.0, 1.0),
                (18.0, 2.0, -1.0, 1.0),
                (18.0, 18.0, -1.0, -1.0),
                (2.0, 18.0, 1.0, -1.0),
            ] {
                painter.add(Shape::line(
                    vec![p(x, y + 5.0 * dy), p(x, y), p(x + 5.0 * dx, y)],
                    main,
                ));
            }
            painter.rect(
                Rect::from_min_max(p(6.5, 6.5), p(13.5, 13.5)),
                1.0,
                dim,
                thin,
                StrokeKind::Middle,
            );
        }
        Glyph::Display => {
            // A monitor.
            painter.rect_stroke(
                Rect::from_min_max(p(2.0, 3.0), p(18.0, 14.0)),
                1.5,
                main,
                StrokeKind::Middle,
            );
            painter.rect_filled(Rect::from_min_max(p(4.5, 5.5), p(15.5, 11.5)), 0.0, dim);
            painter.line_segment([p(10.0, 14.0), p(10.0, 17.0)], main);
            painter.line_segment([p(6.0, 17.5), p(14.0, 17.5)], main);
        }
        Glyph::Grid => {
            painter.rect_stroke(
                Rect::from_min_max(p(2.5, 2.5), p(17.5, 17.5)),
                0.0,
                main,
                StrokeKind::Middle,
            );
            for t in [7.5, 12.5] {
                painter.line_segment([p(t, 2.5), p(t, 17.5)], thin);
                painter.line_segment([p(2.5, t), p(17.5, t)], thin);
            }
        }
        Glyph::ZoomWindow => {
            let r = Rect::from_min_max(p(2.0, 2.5), p(13.0, 12.5));
            painter.extend(Shape::dashed_line(
                &[
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                    r.left_top(),
                ],
                thin,
                2.0 * k,
                1.5 * k,
            ));
            painter.circle_stroke(p(11.0, 11.0), 3.8 * k, main);
            painter.line_segment(
                [p(13.8, 13.8), p(18.0, 18.0)],
                Stroke::new(main.width + 1.0 / ppp, ink),
            );
        }
        Glyph::LookAt | Glyph::Chevron => {}
    }
}

#[cfg(test)]
mod tests;

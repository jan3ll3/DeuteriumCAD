//! Project / Include in the sketcher (`docs/behaviour/sketch.md`
//! 3.16, 9.2 and 9.3).
//!
//! - The tools Project (`P`), Intersect and Include 3D Geometry
//!   ([`SketchTool::Project`]) open a small floating dialog:
//!   the Geometry picked so far, the Selection Filter (Specified Entities or
//!   Bodies, for Project and Intersect), Projection Link, OK and Cancel.
//!   While it is open the viewport picks model vertices, edges, faces and
//!   bodies ([`crate::pick::pick`], plus the body vertices near the cursor)
//!   and the points and curves of the other sketches (the reference-snap
//!   geometry of [`crate::sketch_refsnap`]), even in sketch mode; what is
//!   under the cursor and what was picked are highlighted. OK or Enter runs
//!   `sketch.project`, `sketch.intersect` or `sketch.include` on the picks;
//!   with Projection Link off the result is unlinked with
//!   `sketch.break_link`, in the same undo step.
//! - [`auto_project`] is the "Auto project edges on reference": a pick
//!   of a drawing tool that snapped to a model vertex or edge, or to an
//!   entity of another sketch, projects that geometry first (once per
//!   source; an existing projection is reused) and the snap becomes a snap
//!   to the projection, so the new point is coincident with the projected
//!   point, lies on the projected curve or at its midpoint.

use super::SketchTool;
use crate::app::{CadApp, colors};
use crate::pick::{self, Hit};
use crate::sketch_refsnap::{self, RefGeometry, RefHit, RefRole, RefSource};
use crate::sketch_snap::{Snap, SnapKind};
use crate::sketch_tools::ProjectMode;
use cad_api::{body_id_to_string, name_to_string};
use cad_brep::TopoName;
use cad_doc::{BodyId, FeatureId, ProjectionSource};
use cad_math::{DVec2, DVec3, Frame};
use cad_sketch::{Entity, EntityId, Sketch};
use egui::{Color32, Pos2, Rect, RichText, Stroke};
use serde_json::{Value, json};

/// How near the cursor (in points) a vertex, an edge or a curve can be
/// picked.
const PICK_RADIUS: f32 = 7.0;

// ---------------------------------------------------------------------
// State
// ---------------------------------------------------------------------

/// What the dialog's Selection Filter lets the viewport pick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    /// Vertices, edges, faces and the curves of other sketches (the
    /// Specified Entities).
    #[default]
    Entities,
    /// Whole bodies: their outline for Project, their section for
    /// Intersect.
    Bodies,
}

impl Filter {
    /// The name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            Filter::Entities => "Specified Entities",
            Filter::Bodies => "Bodies",
        }
    }
}

/// Something picked for projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// A vertex of a body.
    Vertex {
        /// The body.
        body: BodyId,
        /// The vertex's persistent name.
        name: TopoName,
    },
    /// An edge of a body.
    Edge {
        /// The body.
        body: BodyId,
        /// The edge's persistent name.
        name: TopoName,
    },
    /// A face of a body (the edges around it).
    Face {
        /// The body.
        body: BodyId,
        /// The face's persistent name.
        name: TopoName,
    },
    /// A whole body.
    Body(BodyId),
    /// A point or curve of another sketch.
    Sketch {
        /// The sketch feature.
        sketch: FeatureId,
        /// The entity.
        entity: EntityId,
    },
}

impl Pick {
    /// The body the pick belongs to.
    fn body(&self) -> Option<BodyId> {
        match *self {
            Pick::Vertex { body, .. }
            | Pick::Edge { body, .. }
            | Pick::Face { body, .. }
            | Pick::Body(body) => Some(body),
            Pick::Sketch { .. } => None,
        }
    }

    /// `"feature:index/feature:tag"`, as the commands take it.
    fn topo(body: BodyId, name: TopoName) -> Value {
        json!(format!(
            "{}/{}",
            body_id_to_string(body),
            name_to_string(name)
        ))
    }

    /// What the status bar calls it.
    pub fn describe(&self, app: &CadApp) -> String {
        let body_name = |b: BodyId| app.session.body_name(b);
        match *self {
            Pick::Vertex { body, .. } => format!("vertex of {}", body_name(body)),
            Pick::Edge { body, .. } => format!("edge of {}", body_name(body)),
            Pick::Face { body, .. } => format!("face of {}", body_name(body)),
            Pick::Body(body) => body_name(body),
            Pick::Sketch { sketch, entity } => {
                let sketch_name = app
                    .session
                    .document
                    .feature(sketch)
                    .map_or_else(|| format!("sketch {}", sketch.0), |f| f.name.clone());
                let what = match app
                    .session
                    .document
                    .solved_sketch(sketch)
                    .and_then(|s| s.sketch.entities.get(&entity))
                {
                    Some(Entity::Point { .. }) => "point",
                    Some(Entity::Line { .. }) => "line",
                    Some(Entity::Circle { .. }) => "circle",
                    Some(Entity::Arc { .. }) => "arc",
                    Some(Entity::Ellipse { .. }) => "ellipse",
                    Some(Entity::Spline { .. }) => "spline",
                    Some(Entity::Conic { .. }) => "conic",
                    None => "entity",
                };
                format!("{what} of {sketch_name}")
            }
        }
    }
}

/// The open Project, Intersect or Include 3D Geometry dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectDialog {
    /// Which of the three.
    pub mode: ProjectMode,
    /// The Selection Filter.
    pub filter: Filter,
    /// Projection Link: the result follows its source.
    pub link: bool,
    /// The Geometry picked so far, in picking order.
    pub picks: Vec<Pick>,
}

/// What the viewport picks for a dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Wants {
    vertices: bool,
    edges: bool,
    faces: bool,
    sketches: bool,
    bodies: bool,
}

impl ProjectDialog {
    /// A dialog with the defaults: Specified Entities, linked.
    pub fn new(mode: ProjectMode) -> Self {
        Self {
            mode,
            filter: Filter::Entities,
            link: true,
            picks: Vec::new(),
        }
    }

    /// Does the dialog offer the Selection Filter (Project and Intersect)?
    pub fn has_filter(&self) -> bool {
        self.mode != ProjectMode::Include
    }

    /// The window title.
    pub fn title(&self) -> &'static str {
        SketchTool::Project(self.mode).name()
    }

    fn wants(&self) -> Wants {
        if self.has_filter() && self.filter == Filter::Bodies {
            return Wants {
                bodies: true,
                ..Default::default()
            };
        }
        match self.mode {
            ProjectMode::Project => Wants {
                vertices: true,
                edges: true,
                faces: true,
                sketches: true,
                bodies: false,
            },
            ProjectMode::Intersect => Wants {
                faces: true,
                ..Default::default()
            },
            ProjectMode::Include => Wants {
                vertices: true,
                edges: true,
                faces: true,
                ..Default::default()
            },
        }
    }

    /// What the viewport picks, for the dialog and the messages.
    pub fn what_to_pick(&self) -> &'static str {
        let w = self.wants();
        if w.bodies {
            "Click bodies in the viewport"
        } else if self.mode == ProjectMode::Intersect {
            "Click the faces the sketch plane cuts"
        } else if w.sketches {
            "Click edges, vertices or faces of the model, or curves of other sketches"
        } else {
            "Click edges, vertices or faces lying in the sketch plane"
        }
    }

    /// The command OK runs and its arguments.
    pub fn command(&self) -> (&'static str, Value) {
        let (mut edges, mut vertices, mut faces, mut bodies, mut entities) =
            (vec![], vec![], vec![], vec![], vec![]);
        for p in &self.picks {
            match *p {
                Pick::Vertex { body, name } => vertices.push(Pick::topo(body, name)),
                Pick::Edge { body, name } => edges.push(Pick::topo(body, name)),
                Pick::Face { body, name } => faces.push(Pick::topo(body, name)),
                Pick::Body(body) => bodies.push(json!(body_id_to_string(body))),
                Pick::Sketch { sketch, entity } => {
                    entities.push(json!({"sketch": sketch.0, "entity": entity.0}))
                }
            }
        }
        match self.mode {
            ProjectMode::Project => (
                "sketch.project",
                json!({
                    "edges": edges, "vertices": vertices, "faces": faces,
                    "bodies": bodies, "sketch_entities": entities
                }),
            ),
            ProjectMode::Intersect => (
                "sketch.intersect",
                json!({"bodies": bodies, "faces": faces}),
            ),
            ProjectMode::Include => (
                "sketch.include",
                json!({"edges": edges, "vertices": vertices, "faces": faces}),
            ),
        }
    }
}

/// State of the projection tools.
#[derive(Clone, Debug, Default)]
pub struct ProjectState {
    /// The open dialog (while a [`SketchTool::Project`] tool is active).
    pub dialog: Option<ProjectDialog>,
    /// What the cursor is over.
    pub hover: Option<Pick>,
    /// The other sketches' geometry on the sketch plane, for picking, with
    /// the session revision and the sketch it was gathered for.
    refs: Option<(u64, FeatureId, RefGeometry)>,
}

// ---------------------------------------------------------------------
// The tool
// ---------------------------------------------------------------------

/// The projection tools: the viewport picks what the dialog's filter lets
/// it, a click adds the pick to the Geometry (a second click removes it),
/// Enter applies the dialog.
pub(super) fn interact(
    app: &mut CadApp,
    ctx: &egui::Context,
    response: &egui::Response,
    sketch_id: FeatureId,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
) {
    let SketchTool::Project(mode) = app.sketch.tool else {
        return;
    };
    app.sketch.cursor = None;
    let mut d = match app.sketch.project.dialog.take() {
        Some(d) if d.mode == mode => d,
        _ => ProjectDialog::new(mode),
    };
    d.picks.retain(|p| still_there(app, p));
    app.sync_scene();
    if d.wants().sketches {
        refresh_refs(app, sketch_id, frame);
    }
    let hover = response
        .hover_pos()
        .and_then(|pos| pick_at(app, &d, frame, rect, ppp, pos));
    if response.clicked() {
        match hover {
            Some(p) => match d.picks.iter().position(|q| *q == p) {
                Some(i) => {
                    d.picks.remove(i);
                }
                None => d.picks.push(p),
            },
            None => app.sketch.say(d.what_to_pick()),
        }
    }
    if app.dialog.is_none()
        && let Some(p) = hover
    {
        app.status = format!("{} \u{b7} {}", app.status, p.describe(app));
    }
    app.sketch.project.hover = hover;
    let enter =
        ctx.input(|i| super::key_down(i, egui::Key::Enter)) && !ctx.egui_wants_keyboard_input();
    app.sketch.project.dialog = Some(d);
    if enter {
        accept(app);
    }
}

/// Does the picked geometry still exist (after an undo, say)?
fn still_there(app: &CadApp, p: &Pick) -> bool {
    let doc = &app.session.document;
    match *p {
        Pick::Sketch { sketch, entity } => doc
            .solved_sketch(sketch)
            .is_some_and(|s| s.sketch.entities.contains_key(&entity)),
        _ => p.body().is_some_and(|b| doc.body(b).is_some()),
    }
}

/// Gathers the other sketches' geometry for picking when the model changed.
fn refresh_refs(app: &mut CadApp, sketch_id: FeatureId, frame: &Frame) {
    let revision = app.session.revision;
    let fresh = app
        .sketch
        .project
        .refs
        .as_ref()
        .is_some_and(|(r, s, _)| *r == revision && *s == sketch_id);
    if !fresh {
        let g = sketch_refsnap::collect(&app.session.document, &app.scene, sketch_id, frame);
        app.sketch.project.refs = Some((revision, sketch_id, g));
    }
}

/// What the dialog can pick at screen position `pos`: points before
/// curves, model geometry before the other sketches' (vertices, then
/// sketch points, edges, sketch curves), faces when nothing else is near.
fn pick_at(
    app: &CadApp,
    d: &ProjectDialog,
    frame: &Frame,
    rect: Rect,
    ppp: f32,
    pos: Pos2,
) -> Option<Pick> {
    let px = DVec2::new(
        ((pos.x - rect.min.x) * ppp) as f64,
        ((pos.y - rect.min.y) * ppp) as f64,
    );
    let radius = (PICK_RADIUS * ppp) as f64;
    let w = d.wants();
    let doc = &app.session.document;
    let hidden = |b: BodyId| doc.is_body_hidden(b);
    let edge_px = if w.edges || w.bodies { radius } else { 0.0 };
    let hit = pick::pick(&app.scene, &app.camera, px, &hidden, edge_px);
    if w.bodies {
        return hit.map(|h| Pick::Body(h.body));
    }
    if w.vertices
        && let Some(v) = vertex_at(app, px, radius, hit.as_ref())
    {
        return Some(v);
    }
    if w.sketches
        && let Some(p) = sketch_at(app, frame, px, ppp, true)
    {
        return Some(p);
    }
    if w.edges
        && let Some(h) = &hit
        && let Some(e) = h.edge
        && let Some(edge) = doc.body(h.body).and_then(|b| b.edges.get(e))
        && !edge.degenerate
    {
        return Some(Pick::Edge {
            body: h.body,
            name: edge.name,
        });
    }
    if w.sketches
        && let Some(p) = sketch_at(app, frame, px, ppp, false)
    {
        return Some(p);
    }
    if w.faces
        && let Some(h) = hit
        && let Some(f) = h.face
        && let Some(face) = doc.body(h.body).and_then(|b| b.faces.get(f))
    {
        return Some(Pick::Face {
            body: h.body,
            name: face.name,
        });
    }
    None
}

/// The body vertex nearest to pixel `px` within `radius` pixels that is not
/// hidden behind the face under the cursor (the rule `pick::pick` applies
/// to edges).
fn vertex_at(app: &CadApp, px: DVec2, radius: f64, hit: Option<&Hit>) -> Option<Pick> {
    let doc = &app.session.document;
    let ray = app.camera.ray(px);
    let mut best: Option<(f64, Pick)> = None;
    for (id, body) in doc.bodies() {
        if doc.is_body_hidden(*id) {
            continue;
        }
        for (_, v) in body.vertices.iter() {
            let Some((s, _)) = app.camera.project(v.point) else {
                continue;
            };
            let d = s.distance(px);
            if d > radius {
                continue;
            }
            let t = (v.point - ray.origin).dot(ray.dir);
            if let Some(h) = hit
                && t > h.t + app.camera.pixel_size_at(v.point) * 3.0
            {
                continue;
            }
            if best.as_ref().is_none_or(|(bd, _)| d < *bd) {
                let pick = Pick::Vertex {
                    body: *id,
                    name: v.name,
                };
                best = Some((d, pick));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// A point (`points`) or curve of another sketch near pixel `px`, from the
/// geometry projected onto the sketch plane.
fn sketch_at(app: &CadApp, frame: &Frame, px: DVec2, ppp: f32, points: bool) -> Option<Pick> {
    let (_, _, refs) = app.sketch.project.refs.as_ref()?;
    let uv = super::uv_at(app, frame, px)?;
    let r = super::unit_per_point(app, frame, ppp) * PICK_RADIUS as f64;
    let in_sketch = |s: &RefSource| matches!(s, RefSource::Sketch { .. });
    let source = if points {
        // A curve's midpoint stands for the curve: picked as a curve.
        refs.nearest_point(uv, r, |p| {
            in_sketch(&p.source) && p.role != RefRole::Midpoint
        })
        .map(|(i, _)| refs.points[i].source)
    } else {
        refs.nearest_curve(uv, r, |c| in_sketch(&c.source))
            .map(|(i, _, _)| refs.curves[i].source)
    }?;
    match source {
        RefSource::Sketch { sketch, entity } => Some(Pick::Sketch { sketch, entity }),
        _ => None,
    }
}

/// Runs the open dialog: the command for its picks, then (Projection Link
/// off) `sketch.break_link` on what it made, as one undo step; the tool
/// ends. Returns whether it made something.
pub(super) fn accept(app: &mut CadApp) -> bool {
    let Some(d) = app.sketch.project.dialog.clone() else {
        return false;
    };
    if d.picks.is_empty() {
        app.sketch.say(format!("{} first", d.what_to_pick()));
        return false;
    }
    let (cmd, args) = d.command();
    let depth = app.session.document.undo_depth();
    let r = match app.run(cmd, args) {
        Ok(r) => r,
        Err(e) => {
            app.sketch.say(e.to_string());
            return false;
        }
    };
    let entities = r["entities"].clone();
    let n = entities.as_array().map_or(0, Vec::len);
    if !d.link
        && n > 0
        && let Err(e) = app.run("sketch.break_link", json!({"entities": entities}))
    {
        app.sketch
            .say(format!("Could not break the projection link: {e}"));
    }
    app.session.document.collapse_undo(depth);
    app.sketch.set_tool(SketchTool::Select);
    let what = if n == 1 { "curve" } else { "curves" };
    let linked = if d.link { "linked" } else { "not linked" };
    app.sketch
        .say(format!("{}: {n} {what} ({linked})", d.title()));
    true
}

// ---------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------

/// Shows the open dialog and applies its buttons. Closes it when the tool
/// is no longer a projection tool.
pub(super) fn show_dialog(app: &mut CadApp, ctx: &egui::Context) {
    if !matches!(app.sketch.tool, SketchTool::Project(_)) || app.session.active_sketch.is_none() {
        if app.sketch.project.dialog.is_some() || app.sketch.project.hover.is_some() {
            app.sketch.project = ProjectState::default();
        }
        return;
    }
    let Some(mut d) = app.sketch.project.dialog.take() else {
        return;
    };
    let (mut ok, mut cancel) = (false, false);
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Tool, "sketch_project_dialog");
    egui::Window::new(d.title())
        .id(egui::Id::new("sketch_project_dialog"))
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .default_width(250.0)
        .show(ctx, |ui| {
            egui::Grid::new("sketch_project_fields")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Geometry");
                    ui.horizontal(|ui| {
                        let text = match d.picks.len() {
                            0 => "Select".to_string(),
                            n => format!("{n} selected"),
                        };
                        let _ = ui
                            .selectable_label(true, text)
                            .on_hover_text(d.what_to_pick());
                        if !d.picks.is_empty()
                            && ui
                                .small_button("Clear")
                                .on_hover_text("Clear the selection")
                                .clicked()
                        {
                            d.picks.clear();
                        }
                    });
                    ui.end_row();
                    if d.has_filter() {
                        ui.label("Selection Filter");
                        let before = d.filter;
                        egui::ComboBox::from_id_salt("sketch_project_filter")
                            .selected_text(d.filter.label())
                            .show_ui(ui, |ui| {
                                for f in [Filter::Entities, Filter::Bodies] {
                                    ui.selectable_value(&mut d.filter, f, f.label());
                                }
                            });
                        if d.filter != before {
                            d.picks.clear();
                        }
                        ui.end_row();
                    }
                });
            ui.checkbox(&mut d.link, "Projection Link").on_hover_text(
                "Checked, the result follows the model when it changes; unchecked, it is \
                 ordinary sketch geometry",
            );
            ui.label(RichText::new(d.what_to_pick()).weak().small());
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!d.picks.is_empty(), egui::Button::new("OK"))
                    .clicked()
                {
                    ok = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
    app.sketch.project.dialog = Some(d);
    if cancel {
        app.sketch.set_tool(SketchTool::Select);
    } else if ok {
        accept(app);
    }
}

/// Colour of what was picked.
const PICKED: Color32 = colors::SKETCH_SELECTED;
/// Colour of what is under the cursor.
const HOVERED: Color32 = colors::SKETCH_HOVER;

/// Highlights the picks and what is under the cursor (drawn over the
/// sketch).
pub(super) fn draw_picks(app: &CadApp, painter: &egui::Painter, rect: Rect, ppp: f32) {
    if !matches!(app.sketch.tool, SketchTool::Project(_)) {
        return;
    }
    let Some(d) = &app.sketch.project.dialog else {
        return;
    };
    // The picks on top, so a hovered face does not hide a picked edge.
    if let Some(h) = &app.sketch.project.hover
        && !d.picks.contains(h)
    {
        draw_pick(app, painter, rect, ppp, h, HOVERED);
    }
    for p in &d.picks {
        draw_pick(app, painter, rect, ppp, p, PICKED);
    }
}

fn draw_pick(
    app: &CadApp,
    painter: &egui::Painter,
    rect: Rect,
    ppp: f32,
    p: &Pick,
    color: Color32,
) {
    let to_screen = |w: DVec3| {
        app.camera
            .project(w)
            .map(|(s, _)| egui::pos2(rect.min.x + s.x as f32 / ppp, rect.min.y + s.y as f32 / ppp))
            .filter(|q| q.is_finite())
    };
    let stroke = Stroke::new(3.0, color);
    let polyline = |pts: &[DVec3]| {
        let sp: Vec<Pos2> = pts.iter().filter_map(|w| to_screen(*w)).collect();
        if sp.len() >= 2 {
            painter.add(egui::Shape::line(sp, stroke));
        }
    };
    let marker = |w: DVec3| {
        if let Some(c) = to_screen(w) {
            painter.circle_stroke(c, 5.5, Stroke::new(2.0, color));
            painter.circle_filled(c, 2.0, color);
        }
    };
    let doc = &app.session.document;
    match *p {
        Pick::Vertex { body, name } => {
            if let Some(b) = doc.body(body)
                && let Some(v) = b.vertex_by_name(name)
            {
                marker(b.vertices[v].point);
            }
        }
        Pick::Edge { body, name } => {
            if let Some(c) = app.scene.bodies.get(&body)
                && let Some(e) = c.body.edge_by_name(name)
                && let Some((_, pl)) = c.edges.iter().find(|(id, _)| *id == e)
            {
                polyline(pl);
            }
        }
        Pick::Face { body, name } => {
            if let Some(c) = app.scene.bodies.get(&body)
                && let Some(f) = c.body.face_by_name(name)
            {
                fill_faces(painter, c, &[f], &to_screen, color);
                for e in c.body.face_edges(f) {
                    if let Some((_, pl)) = c.edges.iter().find(|(id, _)| *id == e) {
                        polyline(pl);
                    }
                }
            }
        }
        Pick::Body(body) => {
            if let Some(c) = app.scene.bodies.get(&body) {
                let faces: Vec<_> = c.faces.iter().map(|(f, _)| *f).collect();
                fill_faces(painter, c, &faces, &to_screen, color);
                for (_, pl) in &c.edges {
                    polyline(pl);
                }
            }
        }
        Pick::Sketch { sketch, entity } => {
            if let Some(s) = doc.solved_sketch(sketch) {
                let sk = &s.sketch;
                if let Ok(pos) = sk.point(entity) {
                    marker(s.frame.uv_to_world(pos));
                } else {
                    let tess = cad_geom::TessTol {
                        chord: app.camera.pixel_size_at(s.frame.origin) * 0.5,
                        angle: 5f64.to_radians(),
                        max_len: 0.0,
                    };
                    let pts: Vec<DVec3> = sk
                        .polyline(entity, &tess)
                        .into_iter()
                        .map(|q| s.frame.uv_to_world(q))
                        .collect();
                    polyline(&pts);
                }
            }
        }
    }
}

/// Fills faces of a tessellated body with a light tint of `color`.
fn fill_faces(
    painter: &egui::Painter,
    c: &crate::scene::CachedBody,
    faces: &[cad_brep::FaceId],
    to_screen: &dyn Fn(DVec3) -> Option<Pos2>,
    color: Color32,
) {
    let tint = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 70);
    let mut mesh = egui::Mesh::default();
    for (f, range) in &c.faces {
        if !faces.contains(f) {
            continue;
        }
        let idx = &c.indices[range.start as usize..range.end as usize];
        for tri in idx.as_chunks::<3>().0 {
            let corners = tri.map(|i| to_screen(c.positions[i as usize]));
            let [Some(a), Some(b), Some(d)] = corners else {
                continue;
            };
            let i = mesh.vertices.len() as u32;
            mesh.colored_vertex(a, tint);
            mesh.colored_vertex(b, tint);
            mesh.colored_vertex(d, tint);
            mesh.add_triangle(i, i + 1, i + 2);
        }
    }
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

// ---------------------------------------------------------------------
// Auto project edges on reference
// ---------------------------------------------------------------------

/// Is `p` the projection of `source`?
fn projects(p: &ProjectionSource, source: &RefSource) -> bool {
    match (p, source) {
        (ProjectionSource::Vertex { body, name, .. }, RefSource::Vertex { body: b, name: n })
        | (ProjectionSource::Edge { body, name, .. }, RefSource::Edge { body: b, name: n }) => {
            body.0 == *b && name == n
        }
        (
            ProjectionSource::SketchEntity { sketch, entity },
            RefSource::Sketch {
                sketch: s,
                entity: e,
            },
        ) => sketch == s && entity == e,
        _ => false,
    }
}

/// The projection of `source` in the sketch: the existing one, or one made
/// now with `sketch.project`. Returns its entity and whether it is new.
fn find_or_project(
    app: &mut CadApp,
    sketch_id: FeatureId,
    source: RefSource,
) -> Result<(EntityId, bool), String> {
    if let Ok(sf) = app.session.document.sketch(sketch_id)
        && let Some(p) = sf.projections.iter().find(|p| projects(&p.source, &source))
    {
        return Ok((p.entity, false));
    }
    let args = match source {
        RefSource::Vertex { body, name } => json!({"vertices": [Pick::topo(body, name)]}),
        RefSource::Edge { body, name } => json!({"edges": [Pick::topo(body, name)]}),
        RefSource::Sketch { sketch, entity } => {
            json!({"sketch_entities": [{"sketch": sketch.0, "entity": entity.0}]})
        }
    };
    let r = app.run("sketch.project", args).map_err(|e| e.to_string())?;
    let entity = r["entities"][0]
        .as_u64()
        .map(|n| EntityId(n as u32))
        .ok_or("the projection made nothing")?;
    Ok((entity, true))
}

/// Turns a snap to reference geometry into the snap to its projection
/// `entity` (points `points`) of `sk`: coincident with a projected point
/// or centre, at the midpoint of a projected line, on a projected curve.
/// A spot the projection cannot hold (the centre of a curve projected as a
/// spline) leaves a plain position.
fn snap_to_projection(sk: &Sketch, s: &mut Snap, hit: RefHit, entity: EntityId) {
    s.reference = None;
    s.point = None;
    s.curves = [None, None];
    let Some(e) = sk.entities.get(&entity) else {
        s.kind = None;
        return;
    };
    let on_curve = |s: &mut Snap| {
        s.kind = Some(SnapKind::OnCurve);
        s.curves[0] = Some(entity);
    };
    let midpoint = |s: &mut Snap| {
        s.kind = Some(SnapKind::Midpoint);
        s.curves[0] = Some(entity);
    };
    match (e, hit.role) {
        (Entity::Point { .. }, _) => {
            s.kind = Some(SnapKind::Point);
            s.point = Some(entity);
        }
        (
            Entity::Circle { center, .. }
            | Entity::Arc { center, .. }
            | Entity::Ellipse { center, .. },
            Some(RefRole::Center),
        ) => {
            s.kind = Some(SnapKind::Center);
            s.point = Some(*center);
        }
        // A circle seen edge-on is a line, its centre the line's middle.
        (Entity::Line { .. }, Some(RefRole::Center | RefRole::Midpoint)) => midpoint(s),
        (Entity::Arc { .. }, Some(RefRole::Midpoint)) => on_curve(s),
        (_, Some(RefRole::Center | RefRole::Midpoint)) => s.kind = None,
        (_, Some(RefRole::Vertex) | None) => on_curve(s),
    }
}

/// The "Auto project edges on reference" (9.3) for the snaps of one
/// pick: each snap that landed on a model vertex or edge or on another
/// sketch's entity gets the projection of that geometry (made now, or the
/// one the sketch has) and becomes a snap to it, so the constraints the
/// snap implies tie the new point to the projection. Off (the Grid and
/// Snaps or palette switch), or when the projection fails, a snap stays a
/// plain position. Returns how many projections were made; the caller
/// makes them one undo step with the shape.
pub(super) fn auto_project(app: &mut CadApp, snaps: &mut [Snap]) -> usize {
    let Some(sketch_id) = app.session.active_sketch else {
        return 0;
    };
    let enabled = app.sketch.options.snaps.auto_project;
    let mut made = 0;
    for s in snaps.iter_mut() {
        let Some(hit) = s.reference else {
            continue;
        };
        if !enabled {
            continue;
        }
        match find_or_project(app, sketch_id, hit.source) {
            Ok((entity, new)) => {
                made += usize::from(new);
                if let Some(solved) = app.session.document.solved_sketch(sketch_id) {
                    snap_to_projection(&solved.sketch, s, hit, entity);
                }
            }
            Err(e) => app
                .sketch
                .say(format!("Could not project the geometry: {e}")),
        }
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_math::Vec2;

    fn hit(role: Option<RefRole>) -> RefHit {
        RefHit {
            source: RefSource::Sketch {
                sketch: FeatureId(3),
                entity: EntityId(1),
            },
            role,
        }
    }

    #[test]
    fn snaps_to_reference_geometry_become_snaps_to_its_projection() {
        let mut sk = Sketch::new();
        let p = sk.add_point(Vec2::new(1.0, 1.0));
        let line = sk.add_line(Vec2::ZERO, Vec2::new(10.0, 0.0));
        let circle = sk.add_circle(Vec2::new(5.0, 5.0), 2.0);
        let arc = sk.add_arc(Vec2::ZERO, Vec2::new(3.0, 0.0), Vec2::new(0.0, 3.0));
        let spline = sk.add_spline(
            &[Vec2::ZERO, Vec2::new(5.0, 5.0), Vec2::new(10.0, 0.0)],
            false,
        );
        let snap = |entity: EntityId, role: Option<RefRole>| {
            let mut s = Snap::free(Vec2::new(1.0, 1.0));
            s.kind = Some(SnapKind::RefPoint);
            s.reference = Some(hit(role));
            snap_to_projection(&sk, &mut s, hit(role), entity);
            assert!(s.reference.is_none());
            s
        };
        let s = snap(p, Some(RefRole::Vertex));
        assert_eq!((s.kind, s.point), (Some(SnapKind::Point), Some(p)));
        let s = snap(circle, Some(RefRole::Center));
        assert_eq!(
            (s.kind, s.point),
            (Some(SnapKind::Center), sk.center_of(circle))
        );
        let s = snap(line, Some(RefRole::Midpoint));
        assert_eq!(
            (s.kind, s.curves[0]),
            (Some(SnapKind::Midpoint), Some(line))
        );
        let s = snap(line, Some(RefRole::Center));
        assert_eq!(s.kind, Some(SnapKind::Midpoint), "an edge-on circle");
        let s = snap(arc, Some(RefRole::Midpoint));
        assert_eq!((s.kind, s.curves[0]), (Some(SnapKind::OnCurve), Some(arc)));
        let s = snap(circle, None);
        assert_eq!(
            (s.kind, s.curves[0]),
            (Some(SnapKind::OnCurve), Some(circle))
        );
        let s = snap(spline, Some(RefRole::Center));
        assert_eq!(s.kind, None, "a spline has no centre to hold the point");
        // What the snaps imply once they are snaps to the projection.
        use crate::sketch_snap::Implied;
        assert_eq!(
            snap(p, Some(RefRole::Vertex)).implied(&sk),
            vec![Implied::Coincident(p)]
        );
        assert_eq!(
            snap(line, None).implied(&sk),
            vec![Implied::PointOnCurve(line)]
        );
    }

    #[test]
    fn the_dialog_builds_the_command_of_its_mode() {
        let body = BodyId::new(FeatureId(1), 0);
        let name = TopoName::new(1, 7);
        let mut d = ProjectDialog::new(ProjectMode::Project);
        assert!(d.link && d.filter == Filter::Entities && d.has_filter());
        d.picks = vec![
            Pick::Edge { body, name },
            Pick::Vertex { body, name },
            Pick::Face { body, name },
            Pick::Sketch {
                sketch: FeatureId(4),
                entity: EntityId(9),
            },
        ];
        let (cmd, args) = d.command();
        assert_eq!(cmd, "sketch.project");
        assert_eq!(args["edges"], json!(["1:0/1:7"]));
        assert_eq!(args["vertices"], json!(["1:0/1:7"]));
        assert_eq!(args["faces"], json!(["1:0/1:7"]));
        assert_eq!(args["sketch_entities"], json!([{"sketch": 4, "entity": 9}]));
        d.picks = vec![Pick::Body(body)];
        assert_eq!(d.command().1["bodies"], json!(["1:0"]));
        let mut i = ProjectDialog::new(ProjectMode::Intersect);
        i.picks = vec![Pick::Body(body), Pick::Face { body, name }];
        assert_eq!(
            i.command(),
            (
                "sketch.intersect",
                json!({"bodies": ["1:0"], "faces": ["1:0/1:7"]})
            )
        );
        let inc = ProjectDialog::new(ProjectMode::Include);
        assert!(!inc.has_filter());
        assert_eq!(inc.command().0, "sketch.include");
        assert_eq!(inc.title(), "Include 3D Geometry");
        // What each picks.
        assert!(d.wants().sketches && !d.wants().bodies);
        assert_eq!(
            i.wants(),
            Wants {
                faces: true,
                ..Default::default()
            }
        );
        i.filter = Filter::Bodies;
        assert!(i.wants().bodies && !i.wants().faces);
        let mut inc = inc;
        inc.filter = Filter::Bodies;
        assert!(!inc.wants().bodies, "Include has no Bodies filter");
    }
}

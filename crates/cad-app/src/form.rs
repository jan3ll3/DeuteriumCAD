//! The FORM environment (the freeform subdivision workspace, entered with Create
//! Form): the toolbar shows only the FORM tab until Finish Form. The cage of
//! the form being edited is drawn over its body; clicks pick its vertices,
//! edges and faces (Shift adds), a drag moves the picked ones in the view
//! plane, and the FORM tools run on that selection. Spec:
//! `docs/behaviour/form.md`.

use crate::app::{CadApp, push_line};
use crate::dialogs::Dialog;
use crate::render::LineVertex;
use crate::ui::{RibbonTab, mark};
use cad_api::ApiError;
use cad_doc::{FeatureId, FeatureKind};
use cad_math::{DVec2, DVec3};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::Arc;

/// How forms are drawn (UTILITIES > Display Mode).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FormDisplay {
    /// The cage only.
    Box,
    /// The cage over the surface.
    #[default]
    Frame,
    /// The surface only.
    Smooth,
}

impl FormDisplay {
    /// The name `form.display_mode` takes.
    pub fn name(self) -> &'static str {
        match self {
            FormDisplay::Box => "box",
            FormDisplay::Frame => "frame",
            FormDisplay::Smooth => "smooth",
        }
    }

    /// The mode a name stands for.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "box" => Some(FormDisplay::Box),
            "frame" | "control_frame" | "control frame" => Some(FormDisplay::Frame),
            "smooth" => Some(FormDisplay::Smooth),
            _ => None,
        }
    }

    /// The title shown for it.
    pub fn title(self) -> &'static str {
        match self {
            FormDisplay::Box => "Box Display",
            FormDisplay::Frame => "Control Frame Display",
            FormDisplay::Smooth => "Smooth Display",
        }
    }
}

/// A cage element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Elem {
    /// A vertex.
    Vertex(u32),
    /// An edge (smaller vertex first).
    Edge(u32, u32),
    /// A face.
    Face(u32),
}

/// A drag of the selection in the view plane.
#[derive(Clone, Debug)]
pub struct FormDrag {
    /// Undo depth before it.
    pub depth: usize,
    /// Where it started (pixels).
    pub from: DVec2,
    /// A point of the selection (the drag plane goes through it).
    pub anchor: DVec3,
    /// Only the cage follows the pointer; the surface is regenerated when
    /// the drag ends (a big form, or Enable Better Performance).
    pub preview: bool,
    /// The `form.edit` arguments of the move so far (a cage preview runs
    /// them as the command when the drag ends).
    pub last: Option<Value>,
}

/// Forms with more faces than this are dragged as a cage (the surface is
/// rebuilt when the drag ends): regenerating them every frame would make
/// the pointer lag.
pub const PREVIEW_FACES: usize = 1500;

/// The edges of the edited cage, kept while its faces stay the same
/// (picking and drawing need them every frame; a drag moves the vertices
/// only, so it keeps them).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EdgeCache {
    key: Option<(FeatureId, usize)>,
    quads: Vec<[u32; 4]>,
    edges: Arc<Vec<(u32, u32)>>,
}

/// The state of the FORM environment.
#[derive(Clone, Debug, PartialEq)]
pub struct FormState {
    /// The tab to return to on Finish Form.
    pub return_tab: RibbonTab,
    /// The Form feature being edited (made by the first shape).
    pub feature: Option<FeatureId>,
    /// Its body (cage) being edited.
    pub body: usize,
    /// Picked cage elements.
    pub selection: BTreeSet<Elem>,
    /// The element under the cursor.
    pub hover: Option<Elem>,
    /// Display mode.
    pub display: FormDisplay,
    /// Enable Better Performance: the surface is hidden while editing.
    pub fast: bool,
    /// The vertex and face counts the selection was made on.
    pub counts: Option<(usize, usize)>,
    /// The cage's edges.
    pub edges: RefCell<EdgeCache>,
}

impl PartialEq for FormDrag {
    fn eq(&self, other: &Self) -> bool {
        self.depth == other.depth && self.from == other.from
    }
}

/// Create Form: enters the FORM environment (editing the selected form, if
/// any).
pub fn enter(app: &mut CadApp) {
    if app.session.active_sketch.is_some() {
        app.status = "Finish the sketch before creating a form".into();
        return;
    }
    let selected = app.session.selection.features.iter().copied().find(|f| {
        matches!(
            app.session.document.feature(*f).map(|f| &f.kind),
            Some(FeatureKind::Form(_))
        )
    });
    app.form = Some(FormState {
        return_tab: app.ribbon_tab,
        feature: None,
        body: 0,
        selection: BTreeSet::new(),
        hover: None,
        display: FormDisplay::default(),
        fast: false,
        counts: None,
        edges: RefCell::new(EdgeCache::default()),
    });
    if let Some(id) = selected {
        set_feature(app, id);
    }
    app.form_drag = None;
    app.status = "FORM: create a shape (Box, Plane, Cylinder, Sphere...), pick its vertices, \
                  edges or faces and drag them or use the MODIFY tools, then Finish Form"
        .into();
}

/// Edit Feature on a Form feature (timeline, browser, double-click on its
/// body): the FORM environment on that form (Edit Form
/// Feature). Returns false for other features.
pub fn edit_feature(app: &mut CadApp, id: FeatureId) -> bool {
    if !matches!(
        app.session.document.feature(id).map(|f| &f.kind),
        Some(FeatureKind::Form(_))
    ) {
        return false;
    }
    if app.session.active_sketch.is_some() {
        app.status = "Finish the sketch before editing a form".into();
        return true;
    }
    if app.form.is_none() {
        enter(app);
    }
    set_feature(app, id);
    let name = app
        .session
        .document
        .feature(id)
        .map_or_else(String::new, |f| f.name.clone());
    app.status = format!("FORM: editing {name}; Finish Form when done");
    true
}

/// Edit Feature: the FORM environment for a Form feature, else the
/// feature's dialog.
pub fn edit_or_dialog(app: &mut CadApp, id: FeatureId) {
    // A generative study is edited in its study window, which designs in
    // the background (`crate::sim_ui::job`).
    if crate::sim_ui::open_edit(app, id) {
        return;
    }
    if !edit_feature(app, id) {
        app.dialog = Some(Dialog::feature_edit(&app.session, id, false));
    }
}

/// Finish Form: back to the tab the form was started from.
pub fn finish(app: &mut CadApp) {
    if let Some(f) = app.form.take() {
        app.ribbon_tab = f.return_tab;
    }
    app.form_drag = None;
    app.edit_form = None;
    app.reset_status();
}

/// The workspace tab while the environment is open (in the menu bar):
/// FORM alone, highlighted.
pub fn tab_row(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        let text = egui::RichText::new("Form")
            .size(12.0)
            .strong()
            .color(ui.visuals().hyperlink_color);
        let r = ui
            .add(
                egui::Button::new(text)
                    .selected(true)
                    .min_size(egui::vec2(56.0, crate::ui::TAB_HEIGHT)),
            )
            .on_hover_text("The FORM environment: Finish Form returns to the Design tabs");
        mark(ui, ("ribbon_tab", "FORM"), r.rect);
    });
}

/// The cage being edited, borrowed from the document.
pub fn cage_ref(app: &CadApp) -> Option<(FeatureId, usize, &cad_doc::FormCage)> {
    let st = app.form.as_ref()?;
    let id = st.feature?;
    let Some(FeatureKind::Form(fm)) = app.session.document.feature(id).map(|f| &f.kind) else {
        return None;
    };
    let body = st.body.min(fm.cages.len().checked_sub(1)?);
    Some((id, body, fm.cages.get(body)?))
}

/// The cage being edited, a copy (tests compare it before and after).
#[cfg(test)]
pub fn cage(app: &CadApp) -> Option<(FeatureId, usize, cad_doc::FormCage)> {
    cage_ref(app).map(|(id, b, c)| (id, b, c.clone()))
}

fn p3(p: [f64; 3]) -> DVec3 {
    DVec3::from_array(p)
}

/// The cage's edges, each once (smaller vertex first), sorted.
pub fn cage_edges(c: &cad_doc::FormCage) -> Vec<(u32, u32)> {
    let mut e: Vec<(u32, u32)> = c
        .quads
        .iter()
        .flat_map(|q| (0..4).map(move |k| (q[k].min(q[(k + 1) % 4]), q[k].max(q[(k + 1) % 4]))))
        .collect();
    e.sort_unstable();
    e.dedup();
    e
}

/// The edited cage's edges, from the cache while its faces are the same
/// (compared quad by quad: a copy is far cheaper than the edge list).
fn edges(app: &CadApp, id: FeatureId, body: usize, c: &cad_doc::FormCage) -> Arc<Vec<(u32, u32)>> {
    let Some(st) = &app.form else {
        return Arc::new(cage_edges(c));
    };
    let mut cache = st.edges.borrow_mut();
    if cache.key != Some((id, body)) || cache.quads != c.quads {
        cache.key = Some((id, body));
        cache.quads = c.quads.clone();
        cache.edges = Arc::new(cage_edges(c));
    }
    cache.edges.clone()
}

/// Does the environment hide this body (the edited form in Box mode, or
/// while Better Performance is on)?
pub fn hides_body(app: &CadApp, body: cad_doc::BodyId) -> bool {
    let Some(st) = &app.form else {
        return false;
    };
    let dragging_cage = app.form_drag.as_ref().is_some_and(|d| d.preview);
    (st.display == FormDisplay::Box || st.fast || dragging_cage) && st.feature == Some(body.feature)
}

/// The cage lines (and picked or hovered elements).
pub fn lines(app: &CadApp, out: &mut Vec<LineVertex>) {
    let Some(st) = &app.form else {
        return;
    };
    if st.display == FormDisplay::Smooth {
        return;
    }
    let Some((id, body, c)) = cage_ref(app) else {
        return;
    };
    let base = [0.55, 0.45, 0.95, 1.0];
    let pick = [0.35, 0.7, 1.0, 1.0];
    let hot = [1.0, 0.75, 0.3, 1.0];
    let frozen: BTreeSet<u32> = c.frozen.iter().copied().collect();
    let creases: BTreeSet<(u32, u32)> = c
        .creases
        .iter()
        .map(|[a, b]| ((*a).min(*b), (*a).max(*b)))
        .collect();
    let col_of = |e: Elem, normal: [f32; 4]| {
        if st.hover == Some(e) {
            hot
        } else if st.selection.contains(&e) {
            pick
        } else {
            normal
        }
    };
    let all = edges(app, id, body, c);
    out.reserve(all.len() * 2 + c.positions.len() * 6);
    for &(a, b) in all.iter() {
        let n = if creases.contains(&(a, b)) {
            [0.95, 0.35, 0.35, 1.0]
        } else {
            base
        };
        let col = col_of(Elem::Edge(a, b), n);
        push_line(
            out,
            p3(c.positions[a as usize]),
            p3(c.positions[b as usize]),
            col,
        );
    }
    // Faces picked or hovered: their diagonals.
    let marked_faces = st
        .selection
        .iter()
        .chain(st.hover.iter())
        .filter_map(|e| match e {
            Elem::Face(f) => Some(*f),
            _ => None,
        });
    for f in marked_faces {
        let Some(q) = c.quads.get(f as usize) else {
            continue;
        };
        let col = col_of(Elem::Face(f), base);
        let p = q.map(|v| p3(c.positions[v as usize]));
        push_line(out, p[0], p[2], col);
        push_line(out, p[1], p[3], col);
    }
    let s = app.plane_display_size() * 0.012;
    for (i, p) in c.positions.iter().enumerate() {
        let n = if frozen.contains(&(i as u32)) {
            [0.4, 0.75, 0.95, 1.0]
        } else {
            [0.9, 0.9, 0.95, 1.0]
        };
        let col = col_of(Elem::Vertex(i as u32), n);
        let p = p3(*p);
        for d in [DVec3::X, DVec3::Y, DVec3::Z] {
            push_line(out, p - d * s, p + d * s, col);
        }
    }
}

/// The cage element under the pixel: a vertex, else an edge, else a face.
pub fn element_at(app: &CadApp, px: DVec2) -> Option<Elem> {
    let (id, body, c) = cage_ref(app)?;
    // One projection per vertex (the projector is built once).
    let pr = app.camera.projector();
    let proj: Vec<Option<DVec2>> = c
        .positions
        .iter()
        .map(|p| pr.project(p3(*p)).map(|(q, _)| q))
        .collect();
    let near_v = proj
        .iter()
        .enumerate()
        .filter_map(|(i, q)| Some((i as u32, (*q)?.distance(px))))
        .filter(|(_, d)| *d < 8.0)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((v, _)) = near_v {
        return Some(Elem::Vertex(v));
    }
    let near_e = edges(app, id, body, c)
        .iter()
        .filter_map(|&(a, b)| {
            let (pa, pb) = (proj[a as usize]?, proj[b as usize]?);
            Some(((a, b), crate::pick::point_segment_distance(px, pa, pb).0))
        })
        .filter(|(_, d)| *d < 6.0)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some(((a, b), _)) = near_e {
        return Some(Elem::Edge(a, b));
    }
    // Faces: the nearest quad the view ray crosses.
    let ray = app.camera.ray(px);
    let mut best: Option<(f64, u32)> = None;
    for (i, q) in c.quads.iter().enumerate() {
        let p = q.map(|v| p3(c.positions[v as usize]));
        for t in [[p[0], p[1], p[2]], [p[0], p[2], p[3]]] {
            if let Some(d) = ray_triangle(ray.origin, ray.dir, &t)
                && best.is_none_or(|(b, _)| d < b)
            {
                best = Some((d, i as u32));
            }
        }
    }
    best.map(|(_, f)| Elem::Face(f))
}

/// Distance along the ray to the triangle, if it is hit.
fn ray_triangle(o: DVec3, d: DVec3, t: &[DVec3; 3]) -> Option<f64> {
    let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let s = o - t[0];
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = d.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let dist = e2.dot(q) * inv;
    (dist > 0.0).then_some(dist)
}

/// Drops picks the edited cage no longer has: all of them when its
/// numbering changed (an undo, a redo or an edit elsewhere), else those
/// out of range.
pub fn prune_selection(app: &mut CadApp) {
    let counts = cage_ref(app).map(|(_, _, c)| (c.positions.len(), c.quads.len()));
    let Some(st) = &mut app.form else {
        return;
    };
    if st.counts != counts {
        if st.counts.is_some() {
            st.selection.clear();
            st.hover = None;
        }
        st.counts = counts;
    }
    let Some((nv, nq)) = counts else {
        st.selection.clear();
        return;
    };
    let n = nv as u32;
    st.selection.retain(|e| match *e {
        Elem::Vertex(v) => v < n,
        Elem::Edge(a, b) => a < n && b < n,
        Elem::Face(f) => (f as usize) < nq,
    });
}

/// The command arguments of the selection: the form, its body and the
/// picked vertices, edges and faces.
pub fn selection_args(app: &CadApp) -> Value {
    let Some(st) = &app.form else {
        return json!({});
    };
    let mut v = Vec::new();
    let mut e = Vec::new();
    let mut f = Vec::new();
    for el in &st.selection {
        match el {
            Elem::Vertex(i) => v.push(*i),
            Elem::Edge(a, b) => e.push([*a, *b]),
            Elem::Face(i) => f.push(*i),
        }
    }
    let mut out = json!({"vertices": v, "edges": e, "faces": f});
    if let Some(id) = st.feature {
        out["form"] = json!(id.0);
        out["body"] = json!(st.body);
    }
    out
}

/// Viewport interaction while a form is edited. Returns true when the
/// pointer went to the cage (the model does not also get it).
pub fn interact(
    app: &mut CadApp,
    response: &egui::Response,
    to_px: &dyn Fn(egui::Pos2) -> DVec2,
    shift: bool,
) -> bool {
    if app.form.as_ref().is_none_or(|st| st.feature.is_none()) {
        return false;
    }
    if app.form_drag.is_none() {
        prune_selection(app);
    }
    let pos = response
        .hover_pos()
        .or_else(|| response.interact_pointer_pos());
    let px = pos.map(to_px);
    let hit = px.and_then(|p| element_at(app, p));
    if let Some(st) = &mut app.form {
        st.hover = hit;
    }
    // Dragging the selection: picked where the button went down (the
    // pointer has moved past the drag threshold by now).
    if response.drag_started_by(egui::PointerButton::Primary)
        && let Some(p) = response
            .ctx
            .input(|i| i.pointer.press_origin())
            .or_else(|| response.interact_pointer_pos())
            .map(to_px)
        && let Some(h) = element_at(app, p)
    {
        if let Some(st) = &mut app.form
            && !st.selection.contains(&h)
        {
            if !shift {
                st.selection.clear();
            }
            st.selection.insert(h);
        }
        if let Some((_, _, c)) = cage_ref(app) {
            let anchor = match h {
                Elem::Vertex(v) => p3(c.positions[v as usize]),
                Elem::Edge(a, _) => p3(c.positions[a as usize]),
                Elem::Face(f) => p3(c.positions[c.quads[f as usize][0] as usize]),
            };
            let preview =
                c.quads.len() > PREVIEW_FACES || app.form.as_ref().is_some_and(|st| st.fast);
            app.form_drag = Some(FormDrag {
                depth: app.session.document.undo_depth(),
                from: p,
                anchor,
                preview,
                last: None,
            });
        }
        return true;
    }
    if let Some(drag) = app.form_drag.clone() {
        if response.dragged_by(egui::PointerButton::Primary)
            && let Some(p) = response.interact_pointer_pos().map(to_px)
        {
            let n = app.camera.forward();
            let at = |q: DVec2| {
                let r = app.camera.ray(q);
                crate::pick::ray_plane(&r, drag.anchor, n)
            };
            if let (Some(a), Some(b)) = (at(drag.from), at(p)) {
                let d = b - a;
                // The move so far replaces the last frame's: one undo step,
                // none when the pointer came back to where it started.
                app.session.document.rollback_to(drag.depth);
                let mut last = None;
                if d.length() > 1e-9 {
                    let mut args = selection_args(app);
                    args["translate"] = json!([d.x, d.y, d.z]);
                    if drag.preview {
                        match cad_api::commands::form_preview_edit(&mut app.session, &args) {
                            Ok(()) => last = Some(args),
                            Err(e) => app.status = crate::app::status_for_error("form.edit", &e),
                        }
                    } else {
                        let _ = app.run("form.edit", args);
                    }
                } else if !drag.preview {
                    app.session.regenerate();
                } else {
                    app.session.revision += 1;
                }
                if let Some(d) = &mut app.form_drag {
                    d.last = last;
                }
            }
            return true;
        }
        if response.drag_stopped() || !response.dragged() {
            app.form_drag = None;
            finish_drag(app, drag);
            return true;
        }
    }
    if response.clicked() {
        let Some(h) = hit else {
            if !shift && let Some(st) = &mut app.form {
                st.selection.clear();
            }
            return false;
        };
        if let Some(st) = &mut app.form {
            if !shift {
                st.selection.clear();
                st.selection.insert(h);
            } else if !st.selection.remove(&h) {
                st.selection.insert(h);
            }
        }
        return true;
    }
    false
}

/// Esc in the FORM environment: a drag in progress goes back to where it
/// started (nothing to undo), else the cage picks are dropped. False when
/// there was neither.
pub fn escape(app: &mut CadApp) -> bool {
    if let Some(d) = app.form_drag.take() {
        app.session.document.rollback_to(d.depth);
        app.session.regenerate();
        app.status = "Edit Form: drag cancelled".into();
        return true;
    }
    match &mut app.form {
        Some(st) if !st.selection.is_empty() => {
            st.selection.clear();
            st.hover = None;
            true
        }
        _ => false,
    }
}

/// The end of a drag. A cage preview's move is run as `form.edit` (from
/// where the drag started), so the surface is rebuilt once and the move
/// is the command an agent would run: one undo step, the status, and the
/// cage put back with the reason when the form would not regenerate.
pub fn finish_drag(app: &mut CadApp, drag: FormDrag) {
    if !drag.preview {
        return;
    }
    app.session.document.rollback_to(drag.depth);
    match drag.last {
        Some(args) => run_on_selection(app, "form.edit", args),
        None => {
            app.session.regenerate();
        }
    }
}

/// Ends a cage drag whose button went up where the viewport did not see it
/// (the pointer left it, or another tool took the viewport).
pub fn end_released_drag(app: &mut CadApp, ctx: &egui::Context) {
    if app.form_drag.is_none() || ctx.input(|i| i.pointer.primary_down()) {
        return;
    }
    if let Some(d) = app.form_drag.take() {
        finish_drag(app, d);
    }
}

/// The FORM tools whose command runs on the selection as it is (the
/// tools without options).
const DIRECT: &[&str] = &[
    "form.crease",
    "form.uncrease",
    "form.delete",
    "form.fill_hole",
    "form.erase_fill",
    "form.unweld",
    "form.freeze",
    "form.unfreeze",
    "form.clear_symmetry",
    "form.isolate_symmetry",
    "form.repair",
];

/// The FORM tools with options: their parameters in a form, prefilled with
/// the selection.
const WITH_OPTIONS: &[&str] = &[
    "form.insert_edge",
    "form.insert_point",
    "form.subdivide",
    "form.weld",
    "form.merge_edge",
    "form.bridge",
    "form.bevel",
    "form.slide",
    "form.pull",
    "form.match",
    "form.flatten",
    "form.interpolate",
    "form.thicken",
    "form.make_uniform",
];

/// Sets Display Mode (`None`: the next one, Control Frame → Smooth →
/// Box).
pub fn set_display(app: &mut CadApp, mode: Option<FormDisplay>) -> Option<FormDisplay> {
    let st = app.form.as_mut()?;
    st.display = mode.unwrap_or(match st.display {
        FormDisplay::Frame => FormDisplay::Smooth,
        FormDisplay::Smooth => FormDisplay::Box,
        FormDisplay::Box => FormDisplay::Frame,
    });
    let d = st.display;
    app.status = format!("Display Mode: {}", d.title());
    Some(d)
}

/// `form.display_mode` and `form.performance` in the application (the
/// ribbon, the command search and agents over the bridge).
pub fn run_setting(app: &mut CadApp, name: &str, args: &Value) -> Result<Value, ApiError> {
    if app.form.is_none() {
        let title = cad_api::find_command(name).map_or(name, |c| c.title);
        return Err(ApiError::State(format!(
            "{title} is a setting of the FORM environment: open it with Create Form"
        )));
    }
    match name {
        "form.display_mode" => {
            let mode = match args.get("mode") {
                None | Some(Value::Null) => None,
                Some(Value::String(m)) => Some(FormDisplay::parse(m).ok_or_else(|| {
                    ApiError::InvalidParam(format!("'mode' is box, frame or smooth, not '{m}'"))
                })?),
                Some(_) => {
                    return Err(ApiError::InvalidParam(
                        "'mode' is box, frame or smooth".into(),
                    ));
                }
            };
            let d = set_display(app, mode).expect("in FORM");
            Ok(json!({"ok": true, "mode": d.name()}))
        }
        _ => {
            let st = app.form.as_mut().expect("in FORM");
            st.fast = match args.get("on") {
                Some(Value::Bool(b)) => *b,
                None | Some(Value::Null) => !st.fast,
                Some(_) => return Err(ApiError::InvalidParam("'on' is true or false".into())),
            };
            let on = st.fast;
            app.status = if on {
                "Better Performance: the surface is hidden while you edit the cage".into()
            } else {
                "Better Performance off".into()
            };
            Ok(json!({"ok": true, "on": on}))
        }
    }
}

/// Runs a FORM ribbon command; returns false for one it does not handle.
pub fn run_named(app: &mut CadApp, name: &str) -> bool {
    if !name.starts_with("form.") {
        return false;
    }
    let title = cad_api::find_command(name).map_or(name, |c| c.title);
    let editing = app.form.as_ref().and_then(|st| st.feature).is_some();
    match name {
        "form.display_mode" | "form.performance" => {
            if let Err(e) = run_setting(app, name, &json!({})) {
                app.status = crate::app::status_for_error(name, &e);
            }
        }
        "form.edit" => {
            if !editing || app.form.as_ref().is_some_and(|s| s.selection.is_empty()) {
                app.status = "Edit Form: pick vertices, edges or faces of the form first".into();
                return true;
            }
            app.edit_form = Some(EditForm::default());
        }
        n if DIRECT.contains(&n) => {
            if !editing {
                app.status = format!("{title}: create a form shape first");
                return true;
            }
            let args = selection_args(app);
            run_on_selection(app, name, args);
        }
        n if WITH_OPTIONS.contains(&n) && !editing => {
            app.status = format!("{title}: create a form shape first");
        }
        "form.convert" => {
            let mesh = app
                .session
                .selection
                .bodies
                .iter()
                .find(|b| app.session.document.body(**b).is_some_and(|b| b.is_mesh()))
                .copied();
            let args = match mesh {
                Some(m) => json!({"mesh": [cad_api::body_id_to_string(m)]}),
                None if editing => selection_args(app),
                None => {
                    app.status = "Convert: select a mesh body (or edit a form)".into();
                    return true;
                }
            };
            match app.run("form.convert", args) {
                Ok(r) => {
                    if let Some(id) = r["feature"]["id"].as_u64()
                        && mesh.is_some()
                    {
                        set_feature(app, FeatureId(id as u32));
                    }
                    app.status = if mesh.is_some() {
                        "Convert: the mesh is a form".into()
                    } else {
                        "Convert: the form's bodies are in a Base Feature".into()
                    };
                }
                Err(e) => app.status = crate::app::status_for_error(name, &e),
            }
        }
        _ => open_options(app, name),
    }
    true
}

/// A FORM tool's parameters in a form, prefilled with the edited form, the
/// picks, the selected sketches and target body.
fn open_options(app: &mut CadApp, name: &str) {
    let Some(spec) = cad_api::find_command(name) else {
        return;
    };
    let sel_sketches: Vec<u32> = app
        .session
        .selection
        .features
        .iter()
        .filter(|f| {
            matches!(
                app.session.document.feature(**f).map(|f| &f.kind),
                Some(FeatureKind::Sketch(_))
            )
        })
        .map(|f| f.0)
        .collect();
    let current = app.form.as_ref().and_then(|s| s.feature);
    let in_form = app.form.is_some();
    let body = app.form.as_ref().map_or(0, |s| s.body);
    let target = app
        .session
        .selection
        .bodies
        .iter()
        .find(|b| current != Some(b.feature))
        .copied();
    let picks = app
        .form
        .as_ref()
        .map(|s| s.selection.clone())
        .unwrap_or_default();
    let list = |f: &dyn Fn(&Elem) -> Option<String>| {
        picks.iter().filter_map(f).collect::<Vec<_>>().join(", ")
    };
    let values = spec
        .params
        .iter()
        .map(|p| {
            let v = match p.name {
                "form" => current.map(|f| f.0.to_string()).unwrap_or_default(),
                // Create Form starts a new Form feature until a shape makes one.
                "new" if in_form && current.is_none() => "true".into(),
                "body" if current.is_some() => body.to_string(),
                "vertices" => list(&|e| match e {
                    Elem::Vertex(v) => Some(v.to_string()),
                    _ => None,
                }),
                "edges" => list(&|e| match e {
                    Elem::Edge(a, b) => Some(format!("{a}-{b}")),
                    _ => None,
                }),
                "faces" if p.ty == "ids" => list(&|e| match e {
                    Elem::Face(f) => Some(f.to_string()),
                    _ => None,
                }),
                "target" => target.map(cad_api::body_id_to_string).unwrap_or_default(),
                "sketch" => sel_sketches
                    .first()
                    .map(|s| s.to_string())
                    .unwrap_or_default(),
                "path" => sel_sketches
                    .get(1)
                    .map(|s| s.to_string())
                    .unwrap_or_default(),
                "sections" => sel_sketches
                    .iter()
                    .map(|s| s.to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
                "plane" if name.contains("mirror") => "YZ".into(),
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

/// Runs a FORM command on the selection, keeping the selection only when
/// the cage kept its numbering.
fn run_on_selection(app: &mut CadApp, name: &str, args: Value) {
    match app.run(name, args) {
        Ok(r) => after_command(app, name, &r),
        Err(e) => app.status = crate::app::status_for_error(name, &e),
    }
}

/// After a FORM command (a direct tool or a form dialog): the form it made
/// or changed becomes the one edited, picks the cage no longer has go, and
/// the status says what happened.
pub fn after_command(app: &mut CadApp, name: &str, result: &Value) {
    if !name.starts_with("form.") {
        return;
    }
    if let Some(id) = result["feature"]["id"].as_u64() {
        set_feature(app, FeatureId(id as u32));
    }
    prune_selection(app);
    let title = cad_api::find_command(name).map_or(name, |c| c.title);
    if app.form.is_some() {
        app.status = match result["note"].as_str() {
            Some(n) => format!("{title}: {n}"),
            None => format!("{title} done"),
        };
    }
}

/// Edits form `id` (its last body).
pub fn set_feature(app: &mut CadApp, id: FeatureId) {
    let n = match app.session.document.feature(id).map(|f| &f.kind) {
        Some(FeatureKind::Form(fm)) => fm.cages.len(),
        _ => return,
    };
    if let Some(st) = &mut app.form {
        if st.feature != Some(id) || st.body >= n {
            st.selection.clear();
            st.counts = None;
        }
        st.feature = Some(id);
        st.body = n.saturating_sub(1);
    }
}

// ----- Edit Form window -----

/// The Edit Form window: numeric move, turn and scale of the selection.
#[derive(Clone, Debug, PartialEq)]
pub struct EditForm {
    /// Move.
    pub translate: [f64; 3],
    /// Turn (degrees) about `axis` (0 x, 1 y, 2 z).
    pub rotate: f64,
    /// Axis of the turn.
    pub axis: usize,
    /// Scale.
    pub scale: f64,
    /// Extrude the faces (or open edges) by this instead.
    pub extrude: f64,
}

impl Default for EditForm {
    fn default() -> Self {
        Self {
            translate: [0.0; 3],
            rotate: 0.0,
            axis: 2,
            scale: 1.0,
            extrude: 0.0,
        }
    }
}

impl EditForm {
    /// The `form.edit` arguments for Apply (`extrude`: the Extrude button)
    /// on the selection; `None` when the window asks for nothing.
    pub fn args(&self, app: &CadApp, extrude: bool) -> Option<Value> {
        let mut args = selection_args(app);
        if extrude {
            if self.extrude == 0.0 {
                return None;
            }
            args["extrude"] = json!(self.extrude);
            return Some(args);
        }
        let mut any = false;
        if self.translate != [0.0; 3] {
            args["translate"] = json!(self.translate);
            any = true;
        }
        if self.rotate != 0.0 {
            let mut ax = [0.0; 3];
            ax[self.axis.min(2)] = 1.0;
            args["rotate"] = json!(self.rotate);
            args["rotate_axis"] = json!(ax);
            any = true;
        }
        if (self.scale - 1.0).abs() > 1e-12 {
            args["scale"] = json!(self.scale);
            any = true;
        }
        any.then_some(args)
    }
}

/// The window. Returns false when it closes.
pub fn edit_window(app: &mut CadApp, ctx: &egui::Context, w: &mut EditForm) -> bool {
    let settings = app.session.document.settings();
    let mut open = true;
    let mut apply = false;
    let mut extrude = false;
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::EditForm, "edit_form");
    egui::Window::new("Edit Form")
        .id(egui::Id::new("edit_form"))
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .open(&mut open)
        .show(ctx, |ui| {
            let n = app.form.as_ref().map_or(0, |s| s.selection.len());
            ui.label(egui::RichText::new(format!("{n} picked")).weak());
            egui::Grid::new("edit_form_fields")
                .num_columns(2)
                .show(ui, |ui| {
                    for (k, l) in ["Move X", "Move Y", "Move Z"].iter().enumerate() {
                        ui.label(*l);
                        crate::document_settings::number_editor(
                            ui,
                            &mut w.translate[k],
                            cad_doc::Unit::Length,
                            settings,
                            0.5,
                        );
                        ui.end_row();
                    }
                    ui.label("Rotate");
                    ui.horizontal(|ui| {
                        crate::document_settings::number_editor(
                            ui,
                            &mut w.rotate,
                            cad_doc::Unit::Angle,
                            settings,
                            1.0,
                        );
                        for (k, a) in ["X", "Y", "Z"].iter().enumerate() {
                            ui.selectable_value(&mut w.axis, k, *a);
                        }
                    });
                    ui.end_row();
                    ui.label("Scale");
                    ui.add(
                        egui::DragValue::new(&mut w.scale)
                            .speed(0.01)
                            .range(0.01..=100.0),
                    );
                    ui.end_row();
                    ui.label("Extrude");
                    crate::document_settings::number_editor(
                        ui,
                        &mut w.extrude,
                        cad_doc::Unit::Length,
                        settings,
                        0.5,
                    );
                    ui.end_row();
                });
            ui.horizontal(|ui| {
                if ui.button("Apply").clicked() {
                    apply = true;
                }
                if ui
                    .button("Extrude")
                    .on_hover_text("New faces off the picked faces or open edges (Alt-drag)")
                    .clicked()
                {
                    extrude = true;
                }
            });
        });
    if apply || extrude {
        match w.args(app, extrude) {
            Some(args) => run_on_selection(app, "form.edit", args),
            None => {
                app.status = if extrude {
                    "Edit Form: give an Extrude distance first".into()
                } else {
                    "Edit Form: nothing to apply (move, rotate or scale first)".into()
                };
            }
        }
        *w = EditForm::default();
    }
    open
}

#[cfg(test)]
mod ribbon_tests;
#[cfg(test)]
mod tests;

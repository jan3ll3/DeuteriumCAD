//! The tool dialogs (`docs/behaviour/design-workspace.md` 10,
//! DLG-01 to DLG-16): one contract for every tool that takes a selection or
//! a value. A tool opens its dialog at once, whichever way it is started
//! (ribbon button, panel menu, keyboard shortcut, command search, right-click
//! menu: all of them come through [`start`]), even when it could run
//! straight away: the tool's title, a selection field per input (what it
//! holds, **Select** while empty, an × that clears it), **Clear All**, the
//! tool's values, **OK** (off until the required fields are filled),
//! **Cancel** and `Esc`. The status bar says what the active field wants.
//!
//! What is selected when the tool starts goes into the first field that
//! takes it ([`prefill`]): bodies into a body field, faces and edges into a
//! faces or edges field, sketches into a sketch field, a plane into a plane
//! field. A face or an edge stands for its body in a body field, as a click
//! on it does in the viewport. What fits nowhere is left out and the status
//! bar says so.
//!
//! While a tool dialog is open every click in the viewport goes to its
//! active field (`Dialog::viewport_click`), never to the selection. Once the
//! required fields are filled a previewing tool ([`Run::Preview`]) runs its
//! command: the waiting dialog (`selector::Pending`) becomes the feature's
//! dialog (`Dialog::FeatureEdit`), which carries the fields the feature
//! cannot change by itself ([`ToolRun`]); a change to one of those runs the
//! command again from where the dialog started, with the values typed since.
//! A tool that runs on OK ([`Run::OnOk`]: Remove, Delete, Interference)
//! waits for OK. OK keeps the result as one undo step, Cancel and `Esc` take
//! everything back.
//!
//! The command layer stays the source of truth: the fields are the
//! command's arguments, and it runs with the session selection cleared, so
//! it sees only what the dialog holds.

use crate::app::CadApp;
use crate::dialogs::Dialog;
use crate::pick::Hit;
use crate::selector::{BodyKind, Pending, Selector, Takes};
use cad_api::{body_id_to_string, name_to_string};
use cad_brep::TopoName;
use cad_doc::{BodyId, FeatureId, FeatureKind, PlaneRef};
use cad_math::{DVec2, DVec3, Vec2};
use serde_json::{Map, Value, json};

pub mod table;

/// When a tool's command runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    /// As soon as its required fields are filled, as a preview the
    /// feature's dialog then edits; OK keeps it.
    Preview,
    /// On OK (nothing to preview: Remove, Delete, Interference).
    OnOk,
}

/// One selection field of a tool: the command argument it fills and what
/// it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input {
    /// The command argument.
    pub key: &'static str,
    /// Its label in the dialog.
    pub label: &'static str,
    /// What it takes.
    pub takes: Takes,
    /// Several items (a list), or one.
    pub many: bool,
    /// OK waits for it.
    pub required: bool,
    /// Another field that can stand in for this one (Shell: faces or a
    /// body).
    pub or: Option<&'static str>,
    /// The fewest items it needs (Loft, Stitch: two).
    pub min: usize,
    /// What to select, for the status bar and the dialog ("select the body
    /// to split"); empty for the noun of what it takes.
    pub prompt: &'static str,
}

impl Input {
    /// A field taking several items.
    pub const fn many(
        key: &'static str,
        label: &'static str,
        takes: Takes,
        prompt: &'static str,
    ) -> Input {
        Input {
            key,
            label,
            takes,
            many: true,
            required: true,
            or: None,
            min: 1,
            prompt,
        }
    }

    /// A field taking one item.
    pub const fn one(
        key: &'static str,
        label: &'static str,
        takes: Takes,
        prompt: &'static str,
    ) -> Input {
        Input {
            many: false,
            ..Input::many(key, label, takes, prompt)
        }
    }

    /// Not needed for OK.
    pub const fn optional(mut self) -> Input {
        self.required = false;
        self
    }

    /// Filled when `other` is.
    pub const fn or(mut self, other: &'static str) -> Input {
        self.or = Some(other);
        self
    }

    /// Needs `n` items at least.
    pub const fn min(mut self, n: usize) -> Input {
        self.min = n;
        self
    }

    /// What to select, as the status bar says it ("select the body to
    /// split (a face or an edge of it will do)").
    pub fn ask(&self) -> String {
        let what = if self.prompt.is_empty() {
            format!("select {}", self.takes.noun())
        } else {
            self.prompt.to_string()
        };
        if matches!(self.takes, Takes::Bodies(k) if k != BodyKind::Mesh) {
            format!("{what} (a face or an edge of it will do)")
        } else {
            what
        }
    }
}

/// What a selection field holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A body.
    Body(BodyId),
    /// A face of a body.
    Face(BodyId, TopoName),
    /// An edge of a body.
    Edge(BodyId, TopoName),
    /// A face and the point clicked on it.
    FaceAt(BodyId, TopoName, DVec3),
    /// A sketch.
    Sketch(FeatureId),
    /// A closed profile of a sketch, by a point inside it.
    Profile(FeatureId, Vec2),
    /// An origin or construction plane, or a planar face.
    Plane(PlaneRef),
    /// A timeline feature (Delete).
    Feature(FeatureId),
    /// A construction or joint input as the command takes it, its label,
    /// and where it was clicked (Perpendicular Plane, Axis Perpendicular
    /// to Face).
    Arg(Value, String, Option<DVec3>),
}

impl Item {
    /// The body the item belongs to, if any.
    fn body(&self) -> Option<BodyId> {
        match self {
            Item::Body(b) | Item::Face(b, _) | Item::Edge(b, _) | Item::FaceAt(b, _, _) => Some(*b),
            Item::Plane(PlaneRef::Face { body, .. }) => Some(body.0),
            _ => None,
        }
    }
}

/// A selection field and what it holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// The field.
    pub input: Input,
    /// What it holds, in the order picked.
    pub held: Vec<Item>,
}

impl Field {
    /// An empty field.
    pub fn new(input: Input) -> Field {
        Field {
            input,
            held: Vec::new(),
        }
    }

    /// Does it hold enough?
    pub fn filled(&self) -> bool {
        self.held.len() >= self.input.min.max(1)
    }

    /// Can it take another item?
    fn room(&self) -> bool {
        self.input.many || self.held.is_empty()
    }
}

/// The run a tool dialog made: the waiting dialog it came from (its fields
/// as the run took them), the features the run added and the values
/// changed in the feature's dialog since (`feature.edit` changes, applied
/// again when a field change runs the command anew).
#[derive(Clone, Debug)]
pub struct ToolRun {
    /// The fields and values the command ran with.
    pub pending: Pending,
    /// The features the run added (the bodies before the first are those
    /// the fields pick on).
    pub created: Vec<FeatureId>,
    /// The changes made in the feature's dialog since the run.
    pub edits: Map<String, Value>,
    /// What the command selected (its results), for after OK; the session
    /// selection is left alone while the dialog is open.
    pub made: cad_api::Selection,
}

fn reference(body: BodyId, name: TopoName) -> String {
    format!("{}/{}", body_id_to_string(body), name_to_string(name))
}

// ---------------------------------------------------------------------
// Starting a tool
// ---------------------------------------------------------------------

/// The command of the open tool dialog: a waiting one's, or the tool run's
/// behind the feature's dialog.
pub fn open_command(app: &CadApp) -> Option<&'static str> {
    match &app.dialog {
        Some(Dialog::Pending(p)) => Some(p.command),
        Some(Dialog::FeatureEdit { tool: Some(t), .. }) => Some(t.pending.command),
        _ => None,
    }
}

/// Starts the tool `name` (a command, or a variant such as `deform.bend`)
/// the way every entry point does: its dialog opens with the selection in
/// its fields; filled, a previewing tool runs at once. Returns whether
/// `name` is such a tool.
pub fn start(app: &mut CadApp, name: &str) -> bool {
    let Some(spec) = table::spec(name) else {
        return false;
    };
    Dialog::commit_open(app);
    // A plane pick of another tool gives way.
    app.plane_pick = None;
    app.hover_plane = None;
    // Starting a tool changes edge priority/occlusion and the pick scene.
    // Re-evaluate a stationary pointer instead of retaining a face hover.
    app.last_pick_pos = None;
    let mut p = spec.pending(app);
    let left = prefill(app, &mut p);
    table::after_prefill(app, &mut p);
    p.active = first_open(&p);
    p.note = (!left.is_empty()).then(|| {
        why_left_out(app, &p, &left).unwrap_or_else(|| {
            format!(
                "left out {} ({} takes {})",
                describe(app, &left),
                p.title,
                takes_list(&p)
            )
        })
    });
    open(app, p);
    true
}

/// What the fields take, for the note on what was left out ("a body and a
/// plane, a planar face or a straight edge").
fn takes_list(p: &Pending) -> String {
    let parts: Vec<String> = p
        .inputs
        .iter()
        .map(|f| f.input.takes.noun().to_string())
        .collect();
    match parts.as_slice() {
        [] => "no selection".into(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Why the selection was left out when it was of a kind a field takes but
/// not one it can use (an open edge for a Fillet, a solid for a field of
/// surface bodies).
fn why_left_out(app: &CadApp, p: &Pending, left: &[Item]) -> Option<String> {
    let doc = &app.session.document;
    for f in &p.inputs {
        for it in left {
            match (f.input.takes, it) {
                (Takes::BlendEdges, Item::Edge(b, n))
                    if doc.body(*b).is_some_and(|body| {
                        body.edge_by_name(*n)
                            .is_some_and(|e| body.edges[e].coedges.len() < 2)
                    }) =>
                {
                    return Some("pick edges between two faces (an open edge has one)".into());
                }
                (Takes::Bodies(BodyKind::Sheet), Item::Body(b))
                    if doc.body(*b).is_some_and(|body| !body.is_sheet()) =>
                {
                    return Some(format!(
                        "{} is a solid: select surface bodies (solids are not changed by it)",
                        app.session.body_name(*b)
                    ));
                }
                (Takes::PlaneOrBody, Item::Body(b))
                    if doc.body(*b).is_some_and(|body| body.is_sheet()) =>
                {
                    return Some("the tool must be a solid body, a plane or a planar face".into());
                }
                (Takes::Bodies(BodyKind::Solid), Item::Body(b))
                    if doc.body(*b).is_some_and(|body| body.is_sheet()) =>
                {
                    return Some(format!(
                        "{} is a surface: select solid bodies",
                        app.session.body_name(*b)
                    ));
                }
                _ => {}
            }
        }
    }
    None
}

/// Opens the dialog of `p`: the feature's dialog when it is filled and
/// previews, else the waiting dialog.
pub fn open(app: &mut CadApp, mut p: Pending) {
    if p.run == Run::Preview
        && complete(&p)
        && let Some(d) = run(app, &mut p)
    {
        app.dialog = Some(d);
        say(app);
        return;
    }
    app.dialog = Some(Dialog::Pending(Box::new(p)));
    say(app);
}

/// The first field to fill: the first required one still empty, else the
/// first that takes several (more can be added), else the last.
pub fn first_open(p: &Pending) -> Option<usize> {
    if p.inputs.is_empty() {
        return None;
    }
    p.inputs
        .iter()
        .position(|f| f.input.required && !satisfied(p, f))
        .or_else(|| p.inputs.iter().position(|f| f.input.many))
        .or(Some(p.inputs.len() - 1))
}

/// Is field `f` of `p` filled, by itself or by the field that stands in
/// for it?
fn satisfied(p: &Pending, f: &Field) -> bool {
    f.filled()
        || f.input
            .or
            .is_some_and(|k| p.inputs.iter().any(|g| g.input.key == k && g.filled()))
}

/// Are the required fields of `p` filled?
pub fn complete(p: &Pending) -> bool {
    p.inputs
        .iter()
        .all(|f| !f.input.required || satisfied(p, f))
        && table::values_ready(p)
}

/// May the open dialog be confirmed (OK on, Enter confirms)? A waiting
/// dialog when its fields are filled and it runs on OK; the feature's
/// dialog unless it waits for a pick. (The windows decide the same way.)
#[cfg(test)]
pub fn ready(dialog: &Dialog) -> bool {
    match dialog {
        Dialog::Pending(p) => p.run == Run::OnOk && complete(p),
        Dialog::FeatureEdit {
            awaiting_profiles, ..
        } => !*awaiting_profiles,
        _ => true,
    }
}

// ---------------------------------------------------------------------
// The selection the tool starts with
// ---------------------------------------------------------------------

/// The selection as items, in the order a dialog's fields take them:
/// bodies, faces, edges, features, the active sketch's picked profiles.
fn selection_items(app: &CadApp) -> Vec<Item> {
    let s = &app.session.selection;
    let doc = &app.session.document;
    let mut out: Vec<Item> = Vec::new();
    out.extend(s.bodies.iter().map(|b| Item::Body(*b)));
    out.extend(s.faces.iter().map(|f| Item::Face(f.body, f.name)));
    out.extend(s.edges.iter().map(|e| Item::Edge(e.body, e.name)));
    for id in &s.features {
        let Some(f) = doc.feature(*id) else { continue };
        out.push(match f.kind {
            FeatureKind::Sketch(_) => Item::Sketch(*id),
            FeatureKind::Plane(_) => Item::Plane(PlaneRef::Plane(*id)),
            FeatureKind::Axis(_) | FeatureKind::Point(_) | FeatureKind::JointOrigin(_) => {
                Item::Arg(json!(id.0), f.name.clone(), None)
            }
            _ => Item::Feature(*id),
        });
    }
    if let Some(sk) = app.session.active_sketch {
        out.extend(s.sketch_profiles.iter().map(|q| Item::Profile(sk, *q)));
    }
    out
}

/// Is face `name` of `body` planar?
fn planar(app: &CadApp, body: BodyId, name: TopoName) -> bool {
    app.session.document.body(body).is_some_and(|b| {
        b.face_by_name(name)
            .is_some_and(|f| matches!(b.faces[f].surface, cad_geom::Surface::Plane(_)))
    })
}

/// Is edge `name` of `body` straight?
fn straight(app: &CadApp, body: BodyId, name: TopoName) -> bool {
    app.session.document.body(body).is_some_and(|b| {
        b.edge_by_name(name)
            .is_some_and(|e| matches!(b.edges[e].curve, cad_geom::Curve3::Line(_)))
    })
}

/// The kind a construction field sees in an item (`construct_ui::accepts`).
fn construct_kind(app: &CadApp, item: &Item) -> Option<crate::construct_ui::Want> {
    use crate::construct_ui::Want;
    let doc = &app.session.document;
    Some(match item {
        Item::Face(b, n) => {
            if planar(app, *b, *n) {
                Want::Plane
            } else {
                Want::Face
            }
        }
        Item::Edge(b, n) => {
            if straight(app, *b, *n) {
                Want::Line
            } else {
                Want::Round
            }
        }
        Item::Plane(_) => Want::Plane,
        Item::Arg(v, _, _) => {
            let id = FeatureId(v.as_u64()? as u32);
            match doc.feature(id)?.kind {
                FeatureKind::Axis(_) => Want::Line,
                FeatureKind::Point(_) => Want::Point,
                FeatureKind::JointOrigin(_) => Want::Origin,
                _ => return None,
            }
        }
        _ => return None,
    })
}

/// A construction field's argument for an item of the selection.
fn construct_arg(app: &CadApp, item: &Item) -> Option<Item> {
    Some(match item {
        Item::Face(b, n) => Item::Arg(json!({"face": reference(*b, *n)}), "Face".into(), None),
        Item::Edge(b, n) => Item::Arg(json!({"edge": reference(*b, *n)}), "Edge".into(), None),
        Item::Plane(PlaneRef::Plane(id)) => Item::Arg(
            json!(id.0),
            app.session
                .document
                .feature(*id)
                .map(|f| f.name.clone())
                .unwrap_or_default(),
            None,
        ),
        Item::Plane(p) => Item::Arg(CadApp::plane_arg(p), plane_label(app, p), None),
        Item::Arg(..) => item.clone(),
        _ => return None,
    })
}

/// What a field taking `takes` makes of an item of the selection as it is
/// (a face in a faces field, a body in a body field), if it takes it.
fn direct(app: &CadApp, takes: Takes, item: &Item) -> Option<Item> {
    let doc = &app.session.document;
    let blendable = |b: BodyId, n: TopoName| {
        doc.body(b).is_some_and(|body| {
            body.edge_by_name(n)
                .is_some_and(|e| body.edges[e].coedges.len() == 2)
        })
    };
    match (takes, item) {
        (Takes::Bodies(k), Item::Body(b)) => doc
            .body(*b)
            .is_some_and(|body| k.takes(body))
            .then(|| item.clone()),
        (Takes::BlendEdges, Item::Edge(b, n)) => blendable(*b, *n).then(|| item.clone()),
        (Takes::BlendEdges | Takes::Faces | Takes::FaceOrEdge, Item::Face(..))
        | (Takes::Edges | Takes::FaceOrEdge, Item::Edge(..))
        | (Takes::FaceEdgeOrPlane, Item::Face(..) | Item::Edge(..) | Item::Plane(_)) => {
            Some(item.clone())
        }
        (Takes::FacePoint, Item::Face(b, n)) => {
            let at = app
                .last_click_point
                .or_else(|| face_middle(app, *b, *n))
                .unwrap_or(DVec3::ZERO);
            Some(Item::FaceAt(*b, *n, at))
        }
        (Takes::Plane | Takes::PlaneOrLine | Takes::PlaneOrBody, Item::Plane(_)) => {
            Some(item.clone())
        }
        (Takes::Plane | Takes::PlaneOrLine | Takes::PlaneOrBody, Item::Face(b, n))
            if planar(app, *b, *n) =>
        {
            Some(Item::Plane(PlaneRef::Face {
                body: cad_doc::BodyRef(*b),
                name: *n,
                hint: None,
            }))
        }
        (Takes::PlaneOrLine, Item::Edge(b, n)) if straight(app, *b, *n) => Some(Item::Arg(
            json!({"edge": reference(*b, *n)}),
            "Edge".into(),
            None,
        )),
        (Takes::PlaneOrLine, Item::Arg(v, _, _)) => {
            let id = FeatureId(v.as_u64()? as u32);
            matches!(doc.feature(id)?.kind, FeatureKind::Axis(_)).then(|| item.clone())
        }
        (Takes::PlaneOrBody, Item::Body(b)) => doc
            .body(*b)
            .is_some_and(|body| !body.is_sheet() && !body.is_mesh())
            .then(|| item.clone()),
        (Takes::Profiles | Takes::SketchProfile, Item::Profile(..)) => Some(item.clone()),
        (Takes::Profiles, Item::Face(b, n)) if planar(app, *b, *n) => Some(item.clone()),
        (Takes::Sketch, Item::Sketch(_)) => Some(item.clone()),
        (Takes::Construct(w), _) => {
            let have = construct_kind(app, item)?;
            crate::construct_ui::accepts(w, have)
                .then(|| construct_arg(app, item))
                .flatten()
        }
        (Takes::Objects, Item::Body(_) | Item::Face(..) | Item::Feature(_) | Item::Sketch(_)) => {
            Some(item.clone())
        }
        (Takes::Objects, Item::Edge(b, _)) => Some(Item::Body(*b)),
        (Takes::Objects, Item::Plane(PlaneRef::Plane(id))) => Some(Item::Feature(*id)),
        (Takes::Objects, Item::Arg(v, _, _)) => Some(Item::Feature(FeatureId(v.as_u64()? as u32))),
        _ => None,
    }
}

/// The body of a face or an edge, for a body field taking `kind`.
fn as_body(app: &CadApp, kind: BodyKind, item: &Item) -> Option<BodyId> {
    let b = match item {
        Item::Face(b, _) | Item::Edge(b, _) | Item::FaceAt(b, _, _) => *b,
        _ => return None,
    };
    app.session
        .document
        .body(b)
        .is_some_and(|body| kind.takes(body))
        .then_some(b)
}

/// The middle of a face's box (where a Hole on a preselected face goes).
fn face_middle(app: &CadApp, body: BodyId, name: TopoName) -> Option<DVec3> {
    let b = app.session.document.body(body)?;
    let f = b.face_by_name(name)?;
    let mut bb = cad_math::Aabb3::EMPTY;
    for v in b.face_vertices(f) {
        bb.add_point(b.vertices[v].point);
    }
    (!bb.is_empty()).then(|| bb.center())
}

/// Puts the selection into the fields of `p`, in order: each field takes
/// what it accepts as it is; then a body field still with room takes the
/// faces and edges left over as their bodies (those a later field takes as
/// they are only when it would stay empty otherwise). Returns what fits
/// nowhere.
pub fn prefill(app: &CadApp, p: &mut Pending) -> Vec<Item> {
    let mut pool = selection_items(app);
    for i in 0..p.inputs.len() {
        let takes = p.inputs[i].input.takes;
        let mut j = 0;
        while j < pool.len() && p.inputs[i].room() {
            // Faces and edges of one body in a field (the others go on to
            // the next fields: Replace Face's target).
            let other_body = takes.is_topology()
                && p.inputs[i]
                    .held
                    .first()
                    .and_then(Item::body)
                    .is_some_and(|b| pool[j].body().is_some_and(|x| x != b));
            match direct(app, takes, &pool[j]).filter(|_| !other_body) {
                Some(item) => {
                    if !p.inputs[i].held.contains(&item) {
                        p.inputs[i].held.push(item);
                    }
                    pool.remove(j);
                }
                None => j += 1,
            }
        }
        let Takes::Bodies(kind) = takes else {
            continue;
        };
        let later: Vec<Takes> = p.inputs[i + 1..].iter().map(|f| f.input.takes).collect();
        let wanted_later = |item: &Item| later.iter().any(|t| direct(app, *t, item).is_some());
        let mut j = 0;
        while j < pool.len() && p.inputs[i].room() {
            match as_body(app, kind, &pool[j]) {
                Some(b) if !wanted_later(&pool[j]) => {
                    if !p.inputs[i].held.contains(&Item::Body(b)) {
                        p.inputs[i].held.push(Item::Body(b));
                    }
                    pool.remove(j);
                }
                _ => j += 1,
            }
        }
        if p.inputs[i].held.is_empty()
            && let Some(j) = pool.iter().position(|it| as_body(app, kind, it).is_some())
            && let Some(b) = as_body(app, kind, &pool[j])
        {
            // Nothing else for the field: the first face or edge's body,
            // and the other faces and edges of that body with it.
            p.inputs[i].held.push(Item::Body(b));
            pool.retain(|it| !(it.body() == Some(b) && as_body(app, kind, it).is_some()));
        }
    }
    pool
}

/// "2 faces, 1 edge".
fn describe(app: &CadApp, items: &[Item]) -> String {
    let mut counts: Vec<(&str, &str, usize)> = Vec::new();
    for it in items {
        let (one, many) = match it {
            Item::Body(_) => ("body", "bodies"),
            Item::Face(..) | Item::FaceAt(..) => ("face", "faces"),
            Item::Edge(..) => ("edge", "edges"),
            Item::Sketch(_) => ("sketch", "sketches"),
            Item::Profile(..) => ("profile", "profiles"),
            Item::Plane(_) => ("plane", "planes"),
            Item::Feature(_) => ("feature", "features"),
            Item::Arg(..) => ("construction feature", "construction features"),
        };
        match counts.iter_mut().find(|c| c.0 == one) {
            Some(c) => c.2 += 1,
            None => counts.push((one, many, 1)),
        }
    }
    let _ = app;
    counts
        .iter()
        .map(|(one, many, n)| format!("{n} {}", if *n == 1 { one } else { many }))
        .collect::<Vec<_>>()
        .join(", ")
}

// ---------------------------------------------------------------------
// What the fields show and the status bar says
// ---------------------------------------------------------------------

/// How the dialog names a plane.
pub fn plane_label(app: &CadApp, p: &PlaneRef) -> String {
    match p {
        PlaneRef::XY => "XY Plane".into(),
        PlaneRef::YZ => "YZ Plane".into(),
        PlaneRef::ZX => "XZ Plane".into(),
        PlaneRef::Plane(id) => app
            .session
            .document
            .feature(*id)
            .map_or_else(|| "Plane".into(), |f| f.name.clone()),
        PlaneRef::Face { .. } => "Face".into(),
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Whether a waiting Fillet or Chamfer rounds the tangent chains of the
/// edges it holds (its Tangent Chain box).
pub fn chains_blend_edges(p: &Pending) -> bool {
    matches!(p.command, "model.fillet" | "model.chamfer")
        && p.flags.iter().any(|f| f.0 == "tangent_chain" && f.2)
}

/// The edges the picks of a blend field stand for, as the command rounds
/// them: an edge, a face's edges between two faces, and with `chain` the
/// edges that continue them smoothly (`cad_brep::chains::tangent_chain`,
/// as `cad_model::blend_chains` expands them). `body` gives the bodies the
/// field picks on.
pub fn blend_field_edges<'a>(
    held: &[Item],
    chain: bool,
    body: impl Fn(BodyId) -> Option<&'a cad_brep::Body>,
) -> Vec<(BodyId, TopoName)> {
    let mut seeds: Vec<(BodyId, Vec<cad_brep::EdgeId>)> = Vec::new();
    for it in held {
        let (b, edges) = match it {
            Item::Edge(b, name) => (
                *b,
                body(*b)
                    .and_then(|x| x.edge_by_name(*name))
                    .into_iter()
                    .collect::<Vec<_>>(),
            ),
            Item::Face(b, name) => (
                *b,
                body(*b).map_or_else(Vec::new, |x| {
                    x.face_by_name(*name).map_or_else(Vec::new, |f| {
                        x.face_edges(f)
                            .into_iter()
                            .filter(|e| !x.edges[*e].degenerate && x.edges[*e].coedges.len() == 2)
                            .collect()
                    })
                }),
            ),
            _ => continue,
        };
        match seeds.iter_mut().find(|(k, _)| *k == b) {
            Some((_, list)) => list.extend(edges),
            None => seeds.push((b, edges)),
        }
    }
    let mut out = Vec::new();
    for (b, mut edges) in seeds {
        let Some(x) = body(b) else { continue };
        if chain {
            edges = cad_brep::chains::tangent_chain(x, &edges);
        }
        let mut seen = std::collections::HashSet::new();
        out.extend(
            edges
                .into_iter()
                .filter(|e| seen.insert(*e))
                .map(|e| (b, x.edges[e].name)),
        );
    }
    out
}

/// [`field_text`] for a field of the waiting tool `p`: a blend's edges
/// field counts the edges the command will round, its tangent chains
/// included while Tangent Chain is on (it said "1 edge" for a pick whose
/// chain runs round a whole outline). `before`: the field picks on the
/// bodies before the tool's feature (the pick scene), else on the
/// document's.
pub fn field_text_in(app: &CadApp, p: &Pending, f: &Field, before: bool) -> String {
    if f.input.takes != Takes::BlendEdges || f.held.is_empty() || !chains_blend_edges(p) {
        return field_text(app, f);
    }
    let n = if before {
        blend_field_edges(&f.held, true, |b| {
            app.pick_scene.bodies.get(&b).map(|c| &*c.body)
        })
        .len()
    } else {
        blend_field_edges(&f.held, true, |b| {
            app.session.document.body(b).map(|x| &**x)
        })
        .len()
    };
    count(n, "edge", "edges")
}

/// What a field shows: **Select** while empty, else what it holds (a
/// body's name, "3 faces", "XY Plane").
pub fn field_text(app: &CadApp, f: &Field) -> String {
    if f.held.is_empty() {
        return "Select".into();
    }
    let doc = &app.session.document;
    let n = f.held.len();
    let name_of = |id: FeatureId| doc.feature(id).map(|x| x.name.clone()).unwrap_or_default();
    match f.input.takes {
        Takes::Bodies(_) => match f.held.as_slice() {
            [Item::Body(b)] => app.session.body_name(*b),
            _ => count(n, "body", "bodies"),
        },
        Takes::Faces | Takes::FacePoint => count(n, "face", "faces"),
        Takes::Edges => count(n, "edge", "edges"),
        Takes::BlendEdges => {
            let edges: usize = f
                .held
                .iter()
                .map(|it| match it {
                    Item::Face(b, name) => doc.body(*b).map_or(0, |body| {
                        body.face_by_name(*name).map_or(0, |fid| {
                            body.face_edges(fid)
                                .into_iter()
                                .filter(|e| {
                                    !body.edges[*e].degenerate && body.edges[*e].coedges.len() == 2
                                })
                                .count()
                        })
                    }),
                    _ => 1,
                })
                .sum();
            count(edges, "edge", "edges")
        }
        Takes::Sketch => match f.held.as_slice() {
            [Item::Sketch(s)] => name_of(*s),
            _ => count(n, "sketch", "sketches"),
        },
        Takes::SketchProfile => count(n, "profile", "profiles"),
        Takes::Profiles => {
            let faces = f
                .held
                .iter()
                .filter(|i| matches!(i, Item::Face(..)))
                .count();
            if faces == n {
                count(n, "face", "faces")
            } else {
                count(n, "profile", "profiles")
            }
        }
        Takes::FaceOrEdge => {
            if matches!(f.held[0], Item::Edge(..)) {
                count(n, "edge", "edges")
            } else {
                count(n, "face", "faces")
            }
        }
        _ => match f.held.as_slice() {
            [one] => item_label(app, one),
            _ => format!("{n} selected"),
        },
    }
}

/// How the dialog names one item.
fn item_label(app: &CadApp, item: &Item) -> String {
    match item {
        Item::Body(b) => app.session.body_name(*b),
        Item::Face(..) | Item::FaceAt(..) => "Face".into(),
        Item::Edge(..) => "Edge".into(),
        Item::Sketch(s) | Item::Feature(s) => app
            .session
            .document
            .feature(*s)
            .map(|f| f.name.clone())
            .unwrap_or_default(),
        Item::Profile(..) => "Profile".into(),
        Item::Plane(p) => plane_label(app, p),
        Item::Arg(_, label, _) => label.clone(),
    }
}

/// What the status bar says for a waiting dialog: what its active field
/// (or the first field still empty) wants, and what the selection left out.
pub fn pending_status(p: &Pending) -> String {
    let field = p
        .active
        .and_then(|i| p.inputs.get(i))
        .filter(|f| !f.filled() || f.input.many)
        .or_else(|| {
            p.inputs
                .iter()
                .find(|f| f.input.required && !satisfied(p, f))
        });
    let ask = match field {
        Some(f) if p.run == Run::OnOk && complete(p) => format!("{}; OK runs it", f.input.ask()),
        _ if p.run == Run::OnOk && complete(p) => "OK runs it, Esc cancels".to_string(),
        Some(f) => f.input.ask(),
        None => "select in the viewport".to_string(),
    };
    match p.error.as_ref().or(p.note.as_ref()) {
        Some(why) => format!("{}: {why}; {ask}", p.title),
        None => format!("{}: {ask}", p.title),
    }
}

/// What the dialog says about a command's refusal: the message as the
/// status bar words it, without the command's title. The dialog took the
/// run back, so the command layer's "(feature N kept in the timeline …)",
/// true for an agent, is left out, and so is the name the feature would
/// have had (`crate::wording::rolled_back`).
fn error_text(command: &str, e: &cad_api::ApiError) -> String {
    let full = crate::app::status_for_error(command, e);
    let text = match cad_api::find_command(command) {
        Some(spec) => full
            .strip_prefix(spec.title)
            .and_then(|r| r.strip_prefix(": "))
            .map_or(full.clone(), str::to_string),
        None => full,
    };
    crate::wording::rolled_back(&text)
}

/// Puts what the open dialog wants in the status bar.
pub fn say(app: &mut CadApp) {
    let text = match &app.dialog {
        Some(Dialog::Pending(p)) => Some(pending_status(p)),
        Some(Dialog::FeatureEdit {
            id,
            tool,
            active,
            selectors,
            picking_profiles,
            ..
        }) => {
            let title = tool
                .as_ref()
                .map_or_else(|| feature_name(app, *id), |t| t.pending.title.to_string());
            let ask = if let Some(s) = active.and_then(|i| selectors.get(i)) {
                Some(format!(
                    "select {} (a click on a held one removes it)",
                    s.takes.noun()
                ))
            } else if *picking_profiles {
                Some("select a profile or a planar face".to_string())
            } else {
                tool.as_ref().and_then(|t| {
                    t.pending
                        .active
                        .and_then(|i| t.pending.inputs.get(i))
                        .map(|f| f.input.ask())
                })
            };
            // A feature the run made in error says why first.
            let doc = &app.session.document;
            let why = (doc.status(*id) == cad_doc::FeatureStatus::Error)
                .then(|| doc.result(*id).and_then(|r| r.messages.first().cloned()))
                .flatten()
                .map(|m| crate::wording::for_user(&m));
            ask.map(|a| match why {
                Some(w) => format!("{title}: {w}; {a}"),
                None => format!("{title}: {a}; OK keeps it, Esc cancels"),
            })
        }
        _ => None,
    };
    if let Some(t) = text {
        app.status = t;
    }
}

// ---------------------------------------------------------------------
// Clicks in the viewport
// ---------------------------------------------------------------------

/// Does a field taking `takes` pick through `crate::selector` (the faces
/// and edges of the feature dialogs, a pending tool's first faces or
/// edges, its profiles, a plane)?
pub fn picks_as_before(takes: Takes) -> bool {
    matches!(
        takes,
        Takes::BlendEdges
            | Takes::Edges
            | Takes::Faces
            | Takes::Plane
            | Takes::FaceOrEdge
            | Takes::Profiles
    )
}

/// The active field of the open tool dialog that picks here (not through
/// `crate::selector`): what it takes, and the feature whose bodies before
/// it the picks land on (`None`: the bodies as they are).
fn active_here(app: &CadApp) -> Option<(Takes, Option<FeatureId>)> {
    match &app.dialog {
        Some(Dialog::Pending(p)) => {
            let f = p.active.and_then(|i| p.inputs.get(i))?;
            (!picks_as_before(f.input.takes)).then_some((f.input.takes, None))
        }
        Some(Dialog::FeatureEdit {
            tool: Some(t),
            active: None,
            picking_profiles: false,
            ..
        }) => {
            let f = t.pending.active.and_then(|i| t.pending.inputs.get(i))?;
            let before = (!t.pending.moves)
                .then(|| t.created.first().copied())
                .flatten();
            Some((f.input.takes, before))
        }
        _ => None,
    }
}

/// Does the open dialog's active field (picking here) take planes? The
/// viewport then lights the plane under the pointer.
pub fn wants_plane(app: &CadApp) -> bool {
    use crate::construct_ui::Want;
    active_here(app).is_some_and(|(t, _)| {
        matches!(
            t,
            Takes::Plane
                | Takes::PlaneOrLine
                | Takes::PlaneOrBody
                | Takes::FaceEdgeOrPlane
                | Takes::Construct(Want::Plane | Want::PlaneAt)
        )
    })
}

/// The hover while a tool dialog is open: what a click on the active field
/// would take (a body field lights the whole body under the pointer), on
/// the bodies it picks on. `None` when the open dialog is not a tool dialog
/// or its active field picks through `crate::selector`; `Some(None)`:
/// nothing to light (no field is active).
pub fn hover(app: &mut CadApp, px: DVec2, edge_px: f64) -> Option<Option<Hit>> {
    if app.dialog.is_none() && (app.material_window.is_some() || app.analysis_dialog.is_some()) {
        // The Bodies field of the material window or of an analysis
        // dialog: the body under the pointer.
        let doc = &app.session.document;
        let hidden = |b: BodyId| doc.is_body_hidden(b);
        let hit = crate::pick::pick(&app.scene, &app.camera, px, &hidden, edge_px);
        return Some(hit.map(|mut h| {
            h.face = None;
            h.edge = None;
            h
        }));
    }
    let open = match &app.dialog {
        Some(Dialog::Pending(_)) => true,
        Some(Dialog::FeatureEdit {
            active,
            picking_profiles,
            ..
        }) => active.is_none() && !*picking_profiles,
        _ => false,
    };
    if !open {
        return None;
    }
    if crate::selector::active(app).is_some() {
        return None;
    }
    let Some((takes, before)) = active_here(app) else {
        return Some(None);
    };
    let before = before.is_some_and(|f| crate::selector::sync_pick_scene(app, f));
    let doc = &app.session.document;
    let hidden = |b: BodyId| doc.is_body_hidden(b);
    let scene = if before { &app.pick_scene } else { &app.scene };
    let edges = matches!(
        takes,
        Takes::FaceEdgeOrPlane | Takes::PlaneOrLine | Takes::Bodies(_)
    );
    let hit = crate::pick::pick(
        scene,
        &app.camera,
        px,
        &hidden,
        if edges { edge_px } else { 0.0 },
    );
    let body_of = |h: &Hit| scene.bodies.get(&h.body).map(|c| c.body.clone());
    Some(hit.and_then(|mut h| match takes {
        Takes::Bodies(k) => {
            let b = body_of(&h)?;
            k.takes(&b).then(|| {
                h.face = None;
                h.edge = None;
                h
            })
        }
        Takes::FacePoint => {
            h.edge = None;
            h.face.is_some().then_some(h)
        }
        Takes::FaceEdgeOrPlane => Some(h),
        Takes::PlaneOrLine => {
            // A straight edge lights; a face is a plane (lit as one).
            let b = body_of(&h)?;
            let line = h
                .edge
                .is_some_and(|e| matches!(b.edges[e].curve, cad_geom::Curve3::Line(_)));
            line.then(|| {
                h.face = None;
                h
            })
        }
        Takes::PlaneOrBody => {
            let b = body_of(&h)?;
            (!b.is_sheet() && !b.is_mesh()).then(|| {
                h.face = None;
                h.edge = None;
                h
            })
        }
        Takes::Objects => {
            let b = body_of(&h)?;
            let faces = b.is_sheet() || app.ribbon_tab == crate::ui::RibbonTab::Surface;
            h.edge = None;
            if !faces {
                h.face = None;
            }
            Some(h)
        }
        _ => None,
    }))
}

/// The sketch under pixel `px`: one whose profile holds the pointer, else
/// one whose curve passes within a few pixels.
pub fn sketch_under(app: &CadApp, px: DVec2) -> Option<FeatureId> {
    if let Some((s, _)) = crate::selector::profile_under(app, px) {
        return Some(s);
    }
    let doc = &app.session.document;
    let mut best: Option<(f64, FeatureId)> = None;
    for f in doc.features() {
        if !matches!(f.kind, FeatureKind::Sketch(_)) || f.suppressed || !app.sketch_is_shown(f.id) {
            continue;
        }
        let (Some(frame), Some(solved)) = (doc.plane_of(f.id), doc.solved_sketch(f.id)) else {
            continue;
        };
        for seg in cad_model::surface::sketch_segments(&solved.sketch, &[]) {
            let pts: Vec<DVec2> = (0..=24)
                .filter_map(|k| {
                    let uv = seg.curve.eval(seg.interval.lerp(k as f64 / 24.0));
                    app.camera.project(frame.uv_to_world(uv)).map(|(p, _)| p)
                })
                .collect();
            for w in pts.windows(2) {
                let d = crate::pick::point_segment_distance(px, w[0], w[1]).0;
                if d < 8.0 && best.is_none_or(|b| d < b.0) {
                    best = Some((d, f.id));
                }
            }
        }
    }
    best.map(|(_, s)| s)
}

/// What a click gives a field taking `takes`: the items, or why it gives
/// none. `hit` is the hover (on the bodies the field picks on, `before`:
/// those before the dialog's feature).
fn resolve(
    app: &mut CadApp,
    takes: Takes,
    hit: Option<Hit>,
    px: Option<DVec2>,
    before: bool,
) -> Result<Vec<Item>, String> {
    let scene_body = |app: &CadApp, h: &Hit| -> Option<std::sync::Arc<cad_brep::Body>> {
        let scene = if before { &app.pick_scene } else { &app.scene };
        scene.bodies.get(&h.body).map(|c| c.body.clone())
    };
    let face_of = |b: &cad_brep::Body, h: &Hit| h.face.and_then(|f| b.faces.get(f)).map(|f| f.name);
    let edge_of = |b: &cad_brep::Body, h: &Hit| h.edge.and_then(|e| b.edges.get(e)).map(|e| e.name);
    match takes {
        Takes::Bodies(k) => {
            let h = hit.ok_or_else(|| format!("click one of the {}", k.noun()))?;
            let b = scene_body(app, &h).ok_or("click a body")?;
            if !k.takes(&b) {
                return Err(match k {
                    BodyKind::Sheet => "that is a solid: this field takes surface bodies".into(),
                    BodyKind::Solid => "that is a surface: this field takes solid bodies".into(),
                    BodyKind::Mesh => "this field takes mesh bodies".into(),
                    _ => "a mesh body cannot be used here".into(),
                });
            }
            Ok(vec![Item::Body(h.body)])
        }
        Takes::FacePoint => {
            let h = hit.ok_or("click a face")?;
            let b = scene_body(app, &h).ok_or("click a face")?;
            let f = face_of(&b, &h).ok_or("click a face")?;
            Ok(vec![Item::FaceAt(h.body, f, h.point)])
        }
        Takes::Sketch => {
            let px = px.ok_or("click a sketch")?;
            let s = sketch_under(app, px)
                .ok_or("click a sketch's curves or a profile (or its row in the browser)")?;
            Ok(vec![Item::Sketch(s)])
        }
        Takes::FaceEdgeOrPlane => {
            if let Some(h) = hit
                && let Some(b) = scene_body(app, &h)
            {
                if let Some(e) = edge_of(&b, &h) {
                    return Ok(vec![Item::Edge(h.body, e)]);
                }
                if let Some(f) = face_of(&b, &h) {
                    return Ok(vec![Item::Face(h.body, f)]);
                }
            }
            let px = px.ok_or("click a face, an edge or a plane")?;
            let (p, _) = app
                .pick_plane(px)
                .ok_or("click a face, an edge or a plane")?;
            Ok(vec![Item::Plane(p)])
        }
        Takes::PlaneOrLine => {
            if let Some(h) = hit
                && let Some(b) = scene_body(app, &h)
                && let Some(e) = h.edge.and_then(|e| b.edges.get(e))
                && matches!(e.curve, cad_geom::Curve3::Line(_))
            {
                return Ok(vec![Item::Arg(
                    json!({"edge": reference(h.body, e.name)}),
                    "Edge".into(),
                    None,
                )]);
            }
            let px = px.ok_or("click a plane, a planar face or a straight edge")?;
            if let Some(id) = crate::construct_ui::feature_under(app, px)
                && matches!(
                    app.session.document.feature(id).map(|f| &f.kind),
                    Some(FeatureKind::Axis(_))
                )
            {
                let name = app
                    .session
                    .document
                    .feature(id)
                    .map(|f| f.name.clone())
                    .unwrap_or_default();
                return Ok(vec![Item::Arg(json!(id.0), name, None)]);
            }
            let (p, _) = app
                .pick_plane(px)
                .ok_or("click a plane, a planar face or a straight edge")?;
            Ok(vec![Item::Plane(p)])
        }
        Takes::PlaneOrBody => {
            if let Some(px) = px
                && let Some((p, _)) = app.pick_plane(px)
            {
                return Ok(vec![Item::Plane(p)]);
            }
            let h = hit.ok_or("click a plane, a planar face or a solid")?;
            let b = scene_body(app, &h).ok_or("click a solid")?;
            if b.is_sheet() || b.is_mesh() {
                return Err("the tool must be a solid body, a plane or a planar face".into());
            }
            Ok(vec![Item::Body(h.body)])
        }
        Takes::Objects => {
            let h = hit.ok_or("click what to delete")?;
            let b = scene_body(app, &h).ok_or("click what to delete")?;
            // A face is deleted as a face on the SURFACE tab and on a
            // surface; elsewhere a click takes its body.
            let faces = b.is_sheet() || app.ribbon_tab == crate::ui::RibbonTab::Surface;
            match face_of(&b, &h) {
                Some(f) if faces && h.edge.is_none() => Ok(vec![Item::Face(h.body, f)]),
                _ => Ok(vec![Item::Body(h.body)]),
            }
        }
        Takes::Construct(w) => {
            let px = px.ok_or("click in the viewport")?;
            let (v, label, at) = crate::construct_ui::candidate(app, w, hit, px)
                .ok_or_else(|| format!("select {}", w.noun()))?;
            Ok(vec![Item::Arg(v, label, at)])
        }
        Takes::Plane => {
            let px = px.ok_or("click a plane or a planar face")?;
            let (p, _) = app.pick_plane(px).ok_or("click a plane or a planar face")?;
            Ok(vec![Item::Plane(p)])
        }
        Takes::SketchProfile => {
            let px = px.ok_or("click inside a sketch profile")?;
            let (sketch, point) = crate::selector::profile_under(app, px)
                .ok_or("click inside a closed profile of a sketch")?;
            Ok(vec![Item::Profile(sketch, point)])
        }
        Takes::Profiles => {
            if let Some(px) = px
                && let Some((sketch, point)) = crate::selector::profile_under(app, px)
            {
                return Ok(vec![Item::Profile(sketch, point)]);
            }
            let h = hit.ok_or("click a profile or a planar face")?;
            let b = scene_body(app, &h).ok_or("click a profile or a planar face")?;
            let f = h
                .face
                .and_then(|f| b.faces.get(f))
                .ok_or("click a profile or a planar face")?;
            if !matches!(f.surface, cad_geom::Surface::Plane(_)) {
                return Err("Extrude takes planar faces; that face is curved".into());
            }
            Ok(vec![Item::Face(h.body, f.name)])
        }
        Takes::BlendEdges | Takes::Edges | Takes::Faces | Takes::FaceOrEdge => {
            let h = hit.ok_or_else(|| format!("click {}", takes.noun()))?;
            let b = scene_body(app, &h).ok_or_else(|| format!("click {}", takes.noun()))?;
            let (names, face) = crate::selector::picked_names(&b, &h, takes)?;
            let items: Vec<Item> = if face && takes != Takes::BlendEdges {
                names.into_iter().map(|n| Item::Face(h.body, n)).collect()
            } else if face {
                // A face in a Fillet's Edges field stands for its edges.
                face_of(&b, &h)
                    .map(|n| vec![Item::Face(h.body, n)])
                    .unwrap_or_default()
            } else {
                names.into_iter().map(|n| Item::Edge(h.body, n)).collect()
            };
            Ok(items)
        }
    }
}

/// Changes what field `f` holds by a click that gave `items`: a field of
/// one item takes it in place of what it held (a click on what it holds
/// clears it); a field of several adds what it does not hold and removes
/// what it does (Shift only adds).
fn change(f: &mut Field, items: Vec<Item>, shift: bool) -> Result<(), String> {
    if items.is_empty() {
        return Ok(());
    }
    if f.input.takes.is_topology()
        || matches!(f.input.takes, Takes::Profiles | Takes::SketchProfile)
    {
        // Faces and edges of one body, profiles of one sketch.
        let body = items[0].body();
        if body.is_some()
            && f.held
                .iter()
                .any(|h| h.body().is_some() && h.body() != body)
        {
            return Err(format!(
                "{} of one body at a time (click the held ones away first)",
                f.input.label.to_lowercase()
            ));
        }
        if f.input.takes == Takes::FaceOrEdge
            && let Some(first) = f.held.first()
            && matches!(first, Item::Edge(..)) != matches!(items[0], Item::Edge(..))
        {
            return Err("faces or edges, not both at once".into());
        }
    }
    if !f.input.many {
        if f.held.first() == items.first() && !shift {
            f.held.clear();
        } else {
            f.held = items.into_iter().take(1).collect();
        }
        return Ok(());
    }
    let all_held = items.iter().all(|i| f.held.contains(i));
    if all_held && !shift {
        f.held.retain(|h| !items.contains(h));
    } else {
        for i in items {
            if !f.held.contains(&i) {
                f.held.push(i);
            }
        }
    }
    Ok(())
}

/// After a pick: a field of one item that is filled hands the clicks to the
/// next field still empty (a satisfied single pick moves on).
fn advance(p: &mut Pending) {
    let Some(i) = p.active else { return };
    let Some(f) = p.inputs.get(i) else { return };
    if f.input.many || !f.filled() {
        return;
    }
    let next = (i + 1..p.inputs.len())
        .chain(0..i)
        .find(|j| !satisfied(p, &p.inputs[*j]));
    if let Some(j) = next {
        p.active = Some(j);
    }
}

/// A click in the viewport while waiting dialog `p` is open: its active
/// field takes what the click hits. Filled, a previewing tool runs and
/// the feature's dialog is returned (to replace `p`). With Shift held the
/// field only gathers; the command runs when Shift comes up
/// ([`apply_deferred`]).
pub fn pending_click(
    app: &mut CadApp,
    p: &mut Pending,
    hit: Option<Hit>,
    px: Option<DVec2>,
) -> Option<Dialog> {
    let Some(i) = p.active.filter(|i| *i < p.inputs.len()) else {
        app.status = format!("{}: click a field of the dialog first", p.title);
        return None;
    };
    let (shift, _ctrl) = app.click_mods;
    let takes = p.inputs[i].input.takes;
    let items = match resolve(app, takes, hit, px, false) {
        Ok(items) => items,
        Err(why) => {
            if hit.is_some() || !matches!(takes, Takes::Bodies(_)) {
                p.error = Some(why.clone());
                app.status = format!("{}: {why}", p.title);
            }
            return None;
        }
    };
    if let Err(why) = change(&mut p.inputs[i], items, shift) {
        app.status = format!("{}: {why}", p.title);
        p.error = Some(why);
        return None;
    }
    p.error = None;
    p.note = None;
    advance(p);
    if shift {
        p.deferred = true;
        app.status = format!(
            "{}: {} picked with Shift held; release Shift to apply",
            p.title,
            field_text_in(app, p, &p.inputs[i], false).to_lowercase()
        );
        return None;
    }
    app.status = pending_status(p);
    if p.run == Run::Preview && complete(p) {
        return run(app, p);
    }
    None
}

/// A click in the viewport on a field of the feature's dialog that the
/// feature cannot change by itself: the command runs again from where the
/// dialog started, with the field changed and the values typed since.
pub fn feature_click(app: &mut CadApp, d: &mut Dialog, hit: Option<Hit>, px: Option<DVec2>) {
    let Dialog::FeatureEdit {
        tool: Some(t),
        error,
        ..
    } = d
    else {
        return;
    };
    let Some(i) = t.pending.active.filter(|i| *i < t.pending.inputs.len()) else {
        return;
    };
    let (shift, _ctrl) = app.click_mods;
    let takes = t.pending.inputs[i].input.takes;
    let before = !t.pending.moves
        && t.created
            .first()
            .is_some_and(|f| crate::selector::sync_pick_scene(app, *f));
    let items = match resolve(app, takes, hit, px, before) {
        Ok(items) => items,
        Err(why) => {
            if hit.is_some() || !matches!(takes, Takes::Bodies(_)) {
                app.status = format!("{}: {why}", t.pending.title);
            }
            return;
        }
    };
    // A click on what the preview made (a copy, a half) is a click on what
    // was there before.
    let items: Vec<Item> = items
        .into_iter()
        .filter(|it| it.body().is_none_or(|b| !t.created.contains(&b.feature)))
        .collect();
    if items.is_empty() {
        return;
    }
    if let Err(why) = change(&mut t.pending.inputs[i], items, shift) {
        app.status = format!("{}: {why}", t.pending.title);
        *error = Some(why);
        return;
    }
    advance(&mut t.pending);
    if shift {
        t.pending.deferred = true;
        app.status = format!(
            "{}: picked with Shift held; release Shift to apply",
            t.pending.title
        );
        return;
    }
    rerun(app, d);
}

/// The active field of the open tool dialog, if a tool field: what it
/// takes.
fn active_takes(d: &Dialog) -> Option<Takes> {
    match d {
        Dialog::Pending(p) => p
            .active
            .and_then(|i| p.inputs.get(i))
            .map(|f| f.input.takes),
        Dialog::FeatureEdit {
            tool: Some(t),
            active: None,
            picking_profiles: false,
            ..
        } => t
            .pending
            .active
            .and_then(|i| t.pending.inputs.get(i))
            .map(|f| f.input.takes),
        _ => None,
    }
}

/// Puts `items` into the active field of dialog `d` as a click on them
/// would (a sketch picked in the browser, a plane picked elsewhere), then
/// runs the tool when it is filled (again, for the feature's dialog).
pub fn give_to(app: &mut CadApp, d: &mut Dialog, items: Vec<Item>) -> Result<(), String> {
    match d {
        Dialog::Pending(p) => {
            let i = p
                .active
                .filter(|i| *i < p.inputs.len())
                .ok_or("no field of the dialog takes the pick")?;
            change(&mut p.inputs[i], items, false)?;
            p.error = None;
            p.note = None;
            advance(p);
            app.status = pending_status(p);
            if p.run == Run::Preview
                && complete(p)
                && let Some(next) = run(app, p)
            {
                *d = next;
                say(app);
            }
            Ok(())
        }
        Dialog::FeatureEdit { tool: Some(t), .. } => {
            let i = t
                .pending
                .active
                .filter(|i| *i < t.pending.inputs.len())
                .ok_or("no field of the dialog takes the pick")?;
            change(&mut t.pending.inputs[i], items, false)?;
            advance(&mut t.pending);
            rerun(app, d);
            Ok(())
        }
        _ => Err("the dialog has no field taking the pick".into()),
    }
}

/// What the open tool dialog's active field takes, for a window, lasso or
/// paint drag to fill it: a field of the tool's (waiting or behind the
/// feature's dialog), or the feature's own faces or edges field.
pub fn region_takes(app: &CadApp) -> Option<Takes> {
    match app.dialog.as_ref()? {
        Dialog::FeatureEdit {
            active: Some(i),
            selectors,
            ..
        } => selectors
            .get(*i)
            .map(|s| s.takes)
            .filter(|t| t.is_topology()),
        d => active_takes(d),
    }
}

/// A window, lasso or paint drag while a tool dialog is open: what it took
/// that the active field takes joins the field (with `remove`, leaves it),
/// as one change: one preview.
pub fn take_region(
    app: &mut CadApp,
    bodies: Vec<BodyId>,
    faces: Vec<cad_api::FaceRef>,
    edges: Vec<cad_api::EdgeRef>,
    remove: bool,
) {
    let Some(mut d) = app.dialog.take() else {
        return;
    };
    let mut items: Vec<Item> = bodies.into_iter().map(Item::Body).collect();
    items.extend(faces.iter().map(|f| Item::Face(f.body, f.name)));
    items.extend(edges.iter().map(|e| Item::Edge(e.body, e.name)));
    if let Dialog::FeatureEdit {
        id,
        active: Some(i),
        selectors,
        ..
    } = &d
        && let Some(s) = selectors.get(*i).copied()
    {
        // The feature's own faces or edges field: the body most of them
        // are on, through the Shift-picks change (one preview).
        let mut best: Option<(BodyId, usize)> = None;
        for it in &items {
            if let Some(b) = it.body() {
                let n = items.iter().filter(|x| x.body() == Some(b)).count();
                if best.is_none_or(|(_, m)| n > m) {
                    best = Some((b, n));
                }
            }
        }
        if let (Some((b, _)), false) = (best, remove) {
            let names: Vec<TopoName> = items
                .iter()
                .filter(|x| x.body() == Some(b))
                .filter_map(|x| match x {
                    Item::Face(_, n) | Item::Edge(_, n) => Some(*n),
                    _ => None,
                })
                .collect();
            app.shift_picks = crate::selector::shift::ShiftPicks {
                owner: Some(crate::selector::shift::Owner::Field(*id, s.key)),
                body: Some(b),
                names,
                ..Default::default()
            };
            crate::selector::shift::apply(app, &mut d);
        }
    } else {
        let takes = active_takes(&d);
        let fits: Vec<Item> = items
            .into_iter()
            .filter_map(|it| {
                let t = takes?;
                direct(app, t, &it).or_else(|| match t {
                    Takes::Bodies(k) => as_body(app, k, &it).map(Item::Body),
                    _ => None,
                })
            })
            .fold(Vec::new(), |mut v, it| {
                if !v.contains(&it) {
                    v.push(it);
                }
                v
            });
        let field = match &mut d {
            Dialog::Pending(p) => p.active.and_then(|i| p.inputs.get_mut(i)),
            Dialog::FeatureEdit { tool: Some(t), .. } => {
                t.pending.active.and_then(|i| t.pending.inputs.get_mut(i))
            }
            _ => None,
        };
        if let Some(f) = field {
            if remove {
                f.held.retain(|h| !fits.contains(h));
            } else {
                for it in fits {
                    if !f.held.contains(&it) && f.room() {
                        f.held.push(it);
                    }
                }
            }
            match &mut d {
                Dialog::Pending(p) => {
                    app.status = pending_status(p);
                    if p.run == Run::Preview
                        && complete(p)
                        && let Some(next) = run(app, p)
                    {
                        d = next;
                        say(app);
                    }
                }
                _ => rerun(app, &mut d),
            }
        }
    }
    if app.dialog.is_none() {
        app.dialog = Some(d);
    }
    app.last_pick_pos = None;
}

/// Invert Selection while a tool dialog's body field takes the clicks: the
/// field holds the bodies it did not (of the kind it takes). Returns
/// whether a field took it.
pub fn invert_field(app: &mut CadApp) -> bool {
    fill_bodies(app, true)
}

/// Select All (`Ctrl+A`) while a tool dialog's body field takes the
/// clicks: the field holds every visible body of the kind it takes.
/// Returns whether a field took it.
pub fn select_all_field(app: &mut CadApp) -> bool {
    fill_bodies(app, false)
}

/// Gives the active body field every visible body of its kind (`invert`:
/// those it did not hold).
fn fill_bodies(app: &mut CadApp, invert: bool) -> bool {
    let Some(Takes::Bodies(kind)) = app.dialog.as_ref().and_then(active_takes) else {
        return false;
    };
    let all: Vec<BodyId> = app
        .session
        .document
        .bodies()
        .iter()
        .filter(|(b, body)| kind.takes(body) && !app.session.document.is_body_hidden(**b))
        .map(|(b, _)| *b)
        .collect();
    let Some(mut d) = app.dialog.take() else {
        return false;
    };
    let field = match &mut d {
        Dialog::Pending(p) => p.active.and_then(|i| p.inputs.get_mut(i)),
        Dialog::FeatureEdit { tool: Some(t), .. } => {
            t.pending.active.and_then(|i| t.pending.inputs.get_mut(i))
        }
        _ => None,
    };
    if let Some(f) = field {
        let held = std::mem::take(&mut f.held);
        f.held = all
            .into_iter()
            .map(Item::Body)
            .filter(|b| !invert || !held.contains(b))
            .take(if f.input.many { usize::MAX } else { 1 })
            .collect();
    }
    match &mut d {
        Dialog::Pending(p) => {
            app.status = pending_status(p);
            if p.run == Run::Preview
                && complete(p)
                && let Some(next) = run(app, p)
            {
                d = next;
            }
        }
        _ => rerun(app, &mut d),
    }
    if app.dialog.is_none() {
        app.dialog = Some(d);
    }
    say(app);
    true
}

/// The bodies the active body field of the open tool dialog (or the
/// material window's Bodies field) holds; `None` when no body field takes
/// the picks.
pub fn body_field(app: &CadApp) -> Option<Vec<BodyId>> {
    if app.dialog.is_none()
        && let Some(w) = &app.material_window
    {
        return Some(w.bodies.clone());
    }
    let d = app.dialog.as_ref()?;
    if !matches!(active_takes(d)?, Takes::Bodies(_) | Takes::Objects) {
        return None;
    }
    let f = match d {
        Dialog::Pending(p) => p.active.and_then(|i| p.inputs.get(i)),
        Dialog::FeatureEdit { tool: Some(t), .. } => {
            t.pending.active.and_then(|i| t.pending.inputs.get(i))
        }
        _ => None,
    }?;
    Some(f.held.iter().filter_map(Item::body).collect())
}

/// A body picked in the browser while a body field takes the picks: the
/// field takes it (or gives it up), as a click on it in the viewport does.
pub fn give_body(app: &mut CadApp, body: BodyId) {
    if app.dialog.is_none()
        && let Some(w) = &mut app.material_window
    {
        match w.bodies.iter().position(|b| *b == body) {
            Some(i) => {
                w.bodies.remove(i);
            }
            None => w.bodies.push(body),
        }
        return;
    }
    let ok = app
        .dialog
        .as_ref()
        .and_then(active_takes)
        .is_some_and(|t| match t {
            Takes::Bodies(k) => app.session.document.body(body).is_some_and(|b| k.takes(b)),
            _ => true,
        });
    if !ok {
        app.status = "That body is not of the kind the field takes".into();
        return;
    }
    let Some(mut d) = app.dialog.take() else {
        return;
    };
    if let Err(why) = give_to(app, &mut d, vec![Item::Body(body)]) {
        app.status = why;
    }
    if app.dialog.is_none() {
        app.dialog = Some(d);
    }
}

/// [`give_to`] the open dialog.
#[cfg(test)]
pub fn give(app: &mut CadApp, items: Vec<Item>) -> Result<(), String> {
    let Some(mut d) = app.dialog.take() else {
        return Err("no dialog is open".into());
    };
    let r = give_to(app, &mut d, items);
    if app.dialog.is_none() {
        app.dialog = Some(d);
    }
    r
}

/// A sketch picked in the browser or the timeline while the active field of
/// the open dialog takes a sketch: the field takes it. Returns whether it
/// did.
pub fn sketch_picked(app: &mut CadApp, d: &mut Dialog, sketch: FeatureId) -> bool {
    if active_takes(d) != Some(Takes::Sketch) {
        return false;
    }
    let _ = give_to(app, d, vec![Item::Sketch(sketch)]);
    true
}

/// Shift came up (or OK with it still down): a dialog that gathered picks
/// with Shift held runs once with all of them.
pub fn apply_deferred(app: &mut CadApp, d: &mut Dialog) {
    match d {
        Dialog::Pending(p) if p.deferred => {
            p.deferred = false;
            app.status = pending_status(p);
            if p.run == Run::Preview
                && complete(p)
                && let Some(next) = run(app, p)
            {
                *d = next;
                say(app);
            }
        }
        Dialog::FeatureEdit { tool: Some(t), .. } if t.pending.deferred => {
            t.pending.deferred = false;
            rerun(app, d);
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------
// Running the command
// ---------------------------------------------------------------------

/// The value a plane field gives argument `key` of `command`: a face as
/// `{"face": ...}` where the command takes any geometry, the command's
/// plane form elsewhere.
fn plane_value(command: &str, key: &str, p: &PlaneRef) -> Value {
    let geometry = cad_api::find_command(command)
        .and_then(|c| c.params.iter().find(|x| x.name == key))
        .is_some_and(|x| x.ty == "geometry");
    match p {
        PlaneRef::Face { body, name, .. } if geometry => {
            json!({"face": reference(body.0, *name)})
        }
        _ => CadApp::plane_arg(p),
    }
}

/// The command and arguments the fields and values of `p` make.
pub fn args_of(app: &CadApp, p: &Pending) -> (&'static str, Value) {
    let mut command = p.command;
    let mut a = match p.args() {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    // Empty values are left to the command's defaults, and values the
    // dialog does not show (a split's Angle with a plane) are left out.
    a.retain(|k, v| v.as_str().is_none_or(|s| !s.is_empty()) && table::shows_value(p, k));
    let geom = |it: &Item| -> Value {
        match it {
            Item::Face(b, n) | Item::FaceAt(b, n, _) => json!({"face": reference(*b, *n)}),
            Item::Edge(b, n) => json!({"edge": reference(*b, *n)}),
            Item::Plane(pl) => CadApp::plane_arg(pl),
            Item::Arg(v, _, _) => v.clone(),
            Item::Body(b) => json!(body_id_to_string(*b)),
            Item::Sketch(s) | Item::Feature(s) => json!(s.0),
            Item::Profile(s, _) => json!(s.0),
        }
    };
    for f in &p.inputs {
        if f.held.is_empty() {
            continue;
        }
        let key = f.input.key;
        let faces: Vec<String> = f
            .held
            .iter()
            .filter_map(|i| match i {
                Item::Face(b, n) | Item::FaceAt(b, n, _) => Some(reference(*b, *n)),
                _ => None,
            })
            .collect();
        let edges: Vec<String> = f
            .held
            .iter()
            .filter_map(|i| match i {
                Item::Edge(b, n) => Some(reference(*b, *n)),
                _ => None,
            })
            .collect();
        match f.input.takes {
            Takes::Bodies(_) => {
                let ids: Vec<String> = f
                    .held
                    .iter()
                    .filter_map(|i| i.body().map(body_id_to_string))
                    .collect();
                if f.input.many {
                    a.insert(key.into(), json!(ids));
                } else if let Some(b) = ids.first() {
                    a.insert(key.into(), json!(b));
                }
            }
            Takes::BlendEdges => {
                if !edges.is_empty() {
                    a.insert("edges".into(), json!(edges));
                }
                if !faces.is_empty() {
                    a.insert("faces".into(), json!(faces));
                }
            }
            Takes::Edges => {
                a.insert(key.into(), json!(edges));
            }
            Takes::Faces => {
                a.insert(key.into(), json!(faces));
            }
            Takes::FaceOrEdge if f.input.many => {
                // Press Pull: faces are an Offset Face, edges a Fillet.
                let d = a
                    .get("distance")
                    .and_then(Value::as_str)
                    .unwrap_or("1 mm")
                    .to_string();
                if faces.is_empty() {
                    command = "model.fillet";
                    a = Map::new();
                    a.insert("radius".into(), json!(d.trim_start_matches('-')));
                    a.insert("edges".into(), json!(edges));
                } else {
                    command = "model.offset_face";
                    a = Map::new();
                    a.insert("distance".into(), json!(d));
                    a.insert("faces".into(), json!(faces));
                }
            }
            Takes::FaceOrEdge | Takes::FaceEdgeOrPlane => {
                a.insert(key.into(), geom(&f.held[0]));
            }
            Takes::Profiles | Takes::SketchProfile => {
                let points: Vec<[f64; 2]> = f
                    .held
                    .iter()
                    .filter_map(|i| match i {
                        Item::Profile(_, q) => Some([q.x, q.y]),
                        _ => None,
                    })
                    .collect();
                if let Some(Item::Profile(s, _)) =
                    f.held.iter().find(|i| matches!(i, Item::Profile(..)))
                {
                    a.insert("sketch".into(), json!(s.0));
                    a.insert("profiles".into(), json!(points));
                }
                if !faces.is_empty() {
                    a.insert("faces".into(), json!(faces));
                }
            }
            Takes::Plane => {
                let planes: Vec<Value> = f
                    .held
                    .iter()
                    .filter_map(|i| match i {
                        Item::Plane(pl) => Some(plane_value(command, key, pl)),
                        _ => None,
                    })
                    .collect();
                if f.input.many {
                    a.insert(key.into(), json!(planes));
                } else if let Some(v) = planes.into_iter().next() {
                    a.insert(key.into(), v);
                }
            }
            Takes::PlaneOrLine => match &f.held[0] {
                Item::Plane(pl) => {
                    a.insert("plane".into(), plane_value(command, "plane", pl));
                }
                other => {
                    a.insert("line".into(), geom(other));
                }
            },
            Takes::PlaneOrBody => match &f.held[0] {
                Item::Plane(pl) => {
                    a.insert("plane".into(), plane_value(command, "plane", pl));
                }
                other => {
                    a.insert(key.into(), geom(other));
                }
            },
            Takes::FacePoint => {
                if let Item::FaceAt(b, n, at) = &f.held[0] {
                    a.insert(key.into(), json!({"face": reference(*b, *n)}));
                    a.insert("points".into(), json!([[at.x, at.y, at.z]]));
                }
            }
            Takes::Sketch => {
                let ids: Vec<u32> = f
                    .held
                    .iter()
                    .filter_map(|i| match i {
                        Item::Sketch(s) => Some(s.0),
                        _ => None,
                    })
                    .collect();
                if f.input.many {
                    a.insert(key.into(), json!(ids));
                } else if let Some(s) = ids.first() {
                    a.insert(key.into(), json!(s));
                }
            }
            // Delete deletes what its field holds as the selection
            // (`table::run_command`).
            Takes::Objects => {}
            Takes::Construct(w) => {
                let v = geom(&f.held[0]);
                if matches!(key, "points" | "planes") {
                    if let Some(l) = a.entry(key).or_insert_with(|| json!([])).as_array_mut() {
                        l.push(v);
                    }
                } else {
                    a.insert(key.into(), v);
                }
                if w == crate::construct_ui::Want::PlaneAt
                    && let Item::Arg(_, _, Some(at)) = &f.held[0]
                {
                    a.insert("at".into(), json!([at.x, at.y, at.z]));
                }
            }
        }
    }
    for (k, v) in table::hidden_args(app, p) {
        a.entry(k).or_insert(v);
    }
    (command, Value::Object(a))
}

/// Runs the command of `p` with its fields and values, with the session
/// selection cleared (the command sees only what the dialog holds): the
/// feature's dialog for what it made, carrying `p` along; `None` with the
/// error on `p` when it made nothing.
pub fn run(app: &mut CadApp, p: &mut Pending) -> Option<Dialog> {
    let (command, args) = args_of(app, p);
    let depth = app.session.document.undo_depth();
    let ids_before: Vec<FeatureId> = app
        .session
        .document
        .features()
        .iter()
        .map(|f| f.id)
        .collect();
    let before = ids_before.len();
    let kept = std::mem::take(&mut app.session.selection);
    let r = table::run_command(app, p, command, args);
    let made_selection = std::mem::replace(&mut app.session.selection, kept);
    let created: Vec<FeatureId> = app
        .session
        .document
        .features()
        .iter()
        .map(|f| f.id)
        .filter(|f| !ids_before.contains(f))
        .collect();
    let made = crate::dialogs::added_feature(app, &r, before);
    let (Some(id), Ok(_)) = (made, &r) else {
        // Nothing is left of a run that failed: the dialog keeps its fields
        // and says why.
        if app.session.document.undo_depth() > depth {
            app.session.document.rollback_to(depth);
            app.session.regenerate();
        }
        p.error = Some(match &r {
            Err(e) => error_text(command, e),
            Ok(_) => "nothing was made".into(),
        });
        app.status = pending_status(p);
        return None;
    };
    p.error = None;
    let id = FeatureId(id as u32);
    if app.session.document.status(id) == cad_doc::FeatureStatus::Error {
        let why = app
            .session
            .document
            .result(id)
            .and_then(|r| r.messages.first().cloned())
            .unwrap_or_else(|| "failed".into());
        app.status = format!("{}: {}", p.title, crate::wording::for_user(&why));
    }
    let mut d = Dialog::feature_edit(&app.session, id, true);
    attach(app, &mut d, p.clone(), created, depth);
    if let Dialog::FeatureEdit { tool: Some(t), .. } = &mut d {
        t.made = made_selection;
    }
    Some(d)
}

/// Gives the feature's dialog `d` the tool run it came from: the fields the
/// feature cannot change by itself, which field is active, and the undo
/// depth the dialog started at.
fn attach(app: &CadApp, d: &mut Dialog, mut p: Pending, created: Vec<FeatureId>, depth: usize) {
    let Dialog::FeatureEdit {
        undo_depth,
        selectors,
        active,
        picking_profiles,
        fields,
        tool,
        ..
    } = d
    else {
        return;
    };
    *undo_depth = depth;
    keep_fields(fields, &p, selectors);
    if let Some(f) = p.active.and_then(|i| p.inputs.get(i)) {
        match selectors.iter().position(|s| s.key == f.input.key) {
            Some(j) => {
                *active = Some(j);
                p.active = None;
            }
            // The profiles: the feature's dialog picks them itself.
            None if is_profiles(f.input.takes) => p.active = None,
            None => {
                *active = None;
                *picking_profiles = false;
            }
        }
    }
    let _ = app;
    p.deferred = false;
    p.error = None;
    *tool = Some(Box::new(ToolRun {
        pending: p,
        created,
        edits: Map::new(),
        made: cad_api::Selection::default(),
    }));
}

/// Leaves out of the feature's dialog the value fields the tool's own
/// selection fields stand for (Combine's target and tools lists, a mesh
/// tool's mesh body list).
fn keep_fields(fields: &mut Vec<crate::dialogs::Field>, p: &Pending, selectors: &[Selector]) {
    let hide = table::hidden_fields(p.command);
    fields.retain(|f| {
        !hide.contains(&f.key)
            && !p
                .inputs
                .iter()
                .any(|i| i.input.key == f.key && !selectors.iter().any(|s| s.key == f.key))
    });
}

/// The fields a feature's own selection fields hold, copied into the tool
/// run before it runs again (they changed through `feature.edit`).
fn sync_from_feature(app: &CadApp, d: &mut Dialog) {
    let Dialog::FeatureEdit {
        id,
        selectors,
        awaiting_profiles,
        cleared,
        tool: Some(t),
        ..
    } = d
    else {
        return;
    };
    for s in selectors.iter() {
        if !s.takes.is_topology() {
            continue;
        }
        let Some(f) = t.pending.inputs.iter_mut().find(|f| f.input.key == s.key) else {
            continue;
        };
        let waiting = *awaiting_profiles && (cleared.is_empty() || cleared.contains(&s.key));
        let h = crate::selector::held(app, *id, *s, waiting);
        let Some(b) = h.body else {
            f.held.clear();
            continue;
        };
        // The feature holds faces in a faces field, edges in an edges field
        // (a Fillet's faces stood for their edges).
        let faces = matches!(s.takes, Takes::Faces)
            || s.takes == Takes::FaceOrEdge
                && matches!(f.held.first(), Some(Item::Face(..) | Item::FaceAt(..)));
        f.held = h
            .names
            .iter()
            .map(|n| {
                if faces {
                    Item::Face(b, *n)
                } else {
                    Item::Edge(b, *n)
                }
            })
            .collect();
    }
}

/// Runs the tool of the feature's dialog `d` again after one of its fields
/// changed: back to where the dialog started, the command with the fields
/// as they are now, then the values changed in the dialog since. A
/// required field left empty turns the dialog back into the waiting one.
pub fn rerun(app: &mut CadApp, d: &mut Dialog) {
    sync_from_feature(app, d);
    let Dialog::FeatureEdit {
        undo_depth,
        active,
        picking_profiles,
        tool: Some(t),
        ..
    } = d
    else {
        return;
    };
    let depth = *undo_depth;
    let (native_active, profiles) = (*active, *picking_profiles);
    let mut edits = t.edits.clone();
    let mut p = t.pending.clone();
    table::keep_edits(&p, &mut edits);
    app.session.document.rollback_to(depth);
    app.session.regenerate();
    if !complete(&p) {
        if p.active.is_none() {
            p.active = first_open(&p);
        }
        app.status = pending_status(&p);
        *d = Dialog::Pending(Box::new(p));
        return;
    }
    let keep = p.active;
    match run(app, &mut p) {
        Some(mut next) => {
            if let Dialog::FeatureEdit {
                id,
                active,
                picking_profiles,
                tool: Some(t),
                fields,
                error,
                selectors,
                ..
            } = &mut next
            {
                if !edits.is_empty() {
                    // The values changed since, on the feature made again.
                    let r = app.run("feature.edit", json!({"id": id.0, "changes": edits}));
                    *error = r.err().map(|e| error_text("feature.edit", &e));
                    if let Dialog::FeatureEdit {
                        fields: mut fresh, ..
                    } = Dialog::feature_edit(&app.session, *id, true)
                    {
                        keep_fields(&mut fresh, &t.pending, selectors);
                        *fields = fresh;
                    }
                }
                t.edits = edits;
                t.pending.active = keep;
                *active = if keep.is_some() { None } else { native_active };
                *picking_profiles = keep.is_none() && profiles;
            }
            *d = next;
        }
        None => {
            *d = Dialog::Pending(Box::new(p));
        }
    }
    app.last_pick_pos = None;
    say(app);
}

/// OK in a waiting dialog that runs on OK: the command runs once, as one
/// undo step. Returns whether the dialog is done (it stays open with the
/// error otherwise).
pub fn run_on_ok(app: &mut CadApp, p: &mut Pending) -> bool {
    if !complete(p) {
        return false;
    }
    let (command, args) = args_of(app, p);
    let depth = app.session.document.undo_depth();
    let kept = std::mem::take(&mut app.session.selection);
    let r = table::run_command(app, p, command, args);
    if r.is_err() {
        app.session.selection = kept;
    }
    match r {
        Ok(v) => {
            if app.session.document.undo_depth() > depth + 1 {
                app.session.document.collapse_undo(depth);
            }
            let made = std::mem::take(&mut app.session.selection);
            table::after_ok(app, p, &v);
            settle_selection(app, &p.selection, &made);
            true
        }
        Err(e) => {
            if app.session.document.undo_depth() > depth {
                app.session.document.rollback_to(depth);
                app.session.regenerate();
            }
            p.error = Some(error_text(command, &e));
            app.status = pending_status(p);
            false
        }
    }
}

// ---------------------------------------------------------------------
// Clearing
// ---------------------------------------------------------------------

/// The × of field `i` of a waiting dialog: it is emptied and takes the
/// clicks.
pub fn clear_pending(p: &mut Pending, i: usize) {
    if let Some(f) = p.inputs.get_mut(i) {
        f.held.clear();
        p.active = Some(i);
        p.error = None;
        p.note = None;
    }
}

/// Clear All of a waiting dialog: every field emptied, the first takes the
/// clicks.
pub fn clear_all_pending(p: &mut Pending) {
    for f in &mut p.inputs {
        f.held.clear();
    }
    p.active = first_open(p);
    p.error = None;
    p.note = None;
}

/// A row of the feature's dialog: one of the feature's own selection
/// fields, a field of the tool run, or an Extrude's or Revolve's profiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowRef {
    /// `selectors[i]`.
    Native(usize),
    /// `tool.pending.inputs[i]`.
    Tool(usize),
    /// The profiles (and planar faces) of an Extrude or Revolve.
    Profiles,
}

/// The selection rows of the feature's dialog in dialog order: the tool's
/// fields in the tool's order (a field the feature changes itself as its
/// own row), then the feature's other fields, then the profiles.
pub fn rows(selectors: &[Selector], tool: Option<&ToolRun>, profiled: bool) -> Vec<RowRef> {
    let mut out = Vec::new();
    if let Some(t) = tool {
        for (i, f) in t.pending.inputs.iter().enumerate() {
            match selectors.iter().position(|s| s.key == f.input.key) {
                Some(j) => out.push(RowRef::Native(j)),
                // An Extrude's or Revolve's profiles are its own row.
                None if profiled && is_profiles(f.input.takes) => {
                    if !out.contains(&RowRef::Profiles) {
                        out.push(RowRef::Profiles);
                    }
                }
                None => out.push(RowRef::Tool(i)),
            }
        }
    }
    for j in 0..selectors.len() {
        if !out.contains(&RowRef::Native(j)) {
            out.push(RowRef::Native(j));
        }
    }
    if profiled && !out.contains(&RowRef::Profiles) {
        out.push(RowRef::Profiles);
    }
    out
}

/// Does a field take profiles (an Extrude's or Revolve's, which the
/// feature's dialog picks itself)?
fn is_profiles(t: Takes) -> bool {
    matches!(t, Takes::Profiles | Takes::SketchProfile)
}

/// Empties a row of the feature's dialog. A field of the feature itself
/// leaves the feature set aside, waiting for a pick (as clicking its last
/// item away does); a field of the tool run runs the command again without
/// it (or turns the dialog back into the waiting one when it is required).
pub fn clear_feature_row(app: &mut CadApp, d: &mut Dialog, row: RowRef) {
    match row {
        RowRef::Tool(i) => {
            if let Dialog::FeatureEdit { tool: Some(t), .. } = d
                && let Some(f) = t.pending.inputs.get_mut(i)
            {
                f.held.clear();
                t.pending.active = Some(i);
            }
            if let Dialog::FeatureEdit {
                active,
                picking_profiles,
                ..
            } = d
            {
                *active = None;
                *picking_profiles = false;
            }
            rerun(app, d);
        }
        RowRef::Native(j) => {
            let Dialog::FeatureEdit {
                id,
                selectors,
                awaiting_profiles,
                cleared,
                active,
                picking_profiles,
                tool,
                ..
            } = d
            else {
                return;
            };
            let Some(s) = selectors.get(j).copied() else {
                return;
            };
            if let Some(t) = tool {
                t.pending.active = None;
                if let Some(f) = t.pending.inputs.iter_mut().find(|f| f.input.key == s.key) {
                    f.held.clear();
                }
            }
            *active = Some(j);
            *picking_profiles = false;
            if !cleared.contains(&s.key) {
                cleared.push(s.key);
            }
            set_aside(app, *id, awaiting_profiles);
            let title = feature_name(app, *id);
            app.status = format!("{title}: select {}", s.takes.noun());
        }
        RowRef::Profiles => {
            let Dialog::FeatureEdit {
                id,
                awaiting_profiles,
                active,
                picking_profiles,
                ..
            } = d
            else {
                return;
            };
            *active = None;
            *picking_profiles = true;
            set_aside(app, *id, awaiting_profiles);
            app.status = format!(
                "{}: select a profile or a planar face",
                feature_name(app, *id)
            );
        }
    }
}

fn feature_name(app: &CadApp, id: FeatureId) -> String {
    app.session
        .document
        .feature(id)
        .map(|f| f.name.clone())
        .unwrap_or_default()
}

/// Sets the dialog's feature aside (suppressed, one undo step with the
/// dialog's) until a pick fills its fields again.
fn set_aside(app: &mut CadApp, id: FeatureId, waiting: &mut bool) {
    if !*waiting {
        let depth = app.session.document.undo_depth();
        let _ = app.run("feature.suppress", json!({"id": id.0, "suppressed": true}));
        app.session.document.collapse_undo(depth);
        *waiting = true;
    }
}

/// Clear All of the feature's dialog: every field emptied. With fields of a
/// tool run the dialog goes back to waiting for them (nothing computed);
/// else the feature waits, set aside, for its fields to be filled again.
pub fn clear_all_feature(app: &mut CadApp, d: &mut Dialog) {
    if let Dialog::FeatureEdit {
        tool: Some(t),
        undo_depth,
        ..
    } = d
    {
        let depth = *undo_depth;
        let mut p = t.pending.clone();
        clear_all_pending(&mut p);
        app.session.document.rollback_to(depth);
        app.session.regenerate();
        app.status = pending_status(&p);
        *d = Dialog::Pending(Box::new(p));
        return;
    }
    let Dialog::FeatureEdit {
        id,
        selectors,
        awaiting_profiles,
        cleared,
        active,
        picking_profiles,
        ..
    } = d
    else {
        return;
    };
    for s in selectors.iter() {
        if !cleared.contains(&s.key) {
            cleared.push(s.key);
        }
    }
    let profiled = matches!(
        app.session.document.feature(*id).map(|f| &f.kind),
        Some(FeatureKind::Extrude(_) | FeatureKind::Revolve(_))
    );
    if selectors.is_empty() && !profiled {
        return;
    }
    *active = (!selectors.is_empty()).then_some(0);
    *picking_profiles = selectors.is_empty() && profiled;
    set_aside(app, *id, awaiting_profiles);
    app.status = format!("{}: cleared; select again", feature_name(app, *id));
}

/// Does the feature's dialog hold anything Clear All would clear?
pub fn feature_has_picks(d: &Dialog) -> bool {
    match d {
        Dialog::FeatureEdit {
            tool,
            selectors,
            awaiting_profiles,
            ..
        } => {
            tool.as_ref()
                .is_some_and(|t| t.pending.inputs.iter().any(|f| !f.held.is_empty()))
                || (!selectors.is_empty() && !*awaiting_profiles)
        }
        Dialog::Pending(p) => p.inputs.iter().any(|f| !f.held.is_empty()),
        _ => false,
    }
}

// ---------------------------------------------------------------------
// The windows
// ---------------------------------------------------------------------

/// What a click on a selection row asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowClick {
    /// The field was clicked: it becomes the active one.
    pub activate: bool,
    /// Its × was clicked: it is emptied.
    pub clear: bool,
}

/// One selection row of a dialog (inside its grid): the label, the field
/// showing what it holds (highlighted while it takes the clicks) and, when
/// it holds something, the × that empties it. `index` tells rows with the
/// same key apart (three points).
#[allow(clippy::too_many_arguments)]
pub fn selection_row(
    ui: &mut egui::Ui,
    key: &'static str,
    index: usize,
    label: &str,
    text: &str,
    active: bool,
    filled: bool,
    tip: &str,
) -> RowClick {
    let mut out = RowClick::default();
    ui.label(label);
    ui.horizontal(|ui| {
        let txt = if active {
            egui::RichText::new(text).strong()
        } else {
            egui::RichText::new(text)
        };
        let r = ui.selectable_label(active, txt).on_hover_text(tip);
        crate::ui::mark(ui, ("selector", key), r.rect);
        crate::ui::mark(ui, ("selector_row", index), r.rect);
        if r.clicked() {
            out.activate = true;
        }
        if filled {
            let x = ui
                .small_button("×")
                .on_hover_text(format!("Clear {}", label.to_lowercase()));
            crate::ui::mark(ui, ("selector_clear", key), x.rect);
            crate::ui::mark(ui, ("selector_clear_row", index), x.rect);
            if x.clicked() {
                out.clear = true;
            }
        }
    });
    ui.end_row();
    out
}

/// What the buttons at the foot of a dialog were clicked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Footer {
    /// Clear All.
    pub clear_all: bool,
    /// OK.
    pub ok: bool,
    /// Cancel.
    pub cancel: bool,
}

/// The foot of a tool dialog: Clear All (when it holds picks), OK (on when
/// `ready`, with `why` as the reason when it is off) and Cancel.
pub fn footer(ui: &mut egui::Ui, picks: bool, ready: bool, why: &str, note: &str) -> Footer {
    let mut out = Footer::default();
    ui.horizontal(|ui| {
        let r = ui
            .add_enabled(picks, egui::Button::new("Clear All"))
            .on_hover_text("Deselect everything the dialog's fields hold");
        crate::ui::mark(ui, ("dialog", "clear_all"), r.rect);
        out.clear_all = r.clicked();
        let r = ui
            .add_enabled(
                ready,
                egui::Button::new(
                    egui::RichText::new("OK").color(ui.visuals().strong_text_color()),
                )
                .fill(ui.visuals().selection.bg_fill)
                .stroke(ui.visuals().selection.stroke)
                .min_size(egui::vec2(64.0, 28.0)),
            )
            .on_disabled_hover_text(why);
        crate::ui::mark(ui, ("dialog", "ok"), r.rect);
        out.ok = r.clicked();
        let r = ui.button("Cancel");
        crate::ui::mark(ui, ("dialog", "cancel"), r.rect);
        out.cancel = r.clicked();
        if !note.is_empty() {
            ui.label(egui::RichText::new(note).weak().small());
        }
    });
    out
}

/// Where the tool dialogs stand: inside the viewport, top right, below the
/// view buttons.
pub fn dialog_corner(app: &CadApp, ctx: &egui::Context) -> egui::Pos2 {
    let viewport = if app.viewport_rect.is_finite() && app.viewport_rect.is_positive() {
        app.viewport_rect
    } else {
        ctx.content_rect()
    };
    let below = if app.view_gizmo_rect.is_finite() && app.view_gizmo_rect.is_positive() {
        app.view_gizmo_rect.bottom()
    } else {
        viewport.top()
    };
    let margin = crate::app::VIEWPORT_MARGIN;
    egui::pos2(viewport.right() - margin, below + margin)
}

/// The name a blank Body Name or Split Body Name field of `p` stands for
/// (shown as its hint): the next `BodyN`; for Split Body, the body's own
/// name and the piece's `name-split1`. `None` for other fields.
pub fn name_hint(app: &CadApp, p: &Pending, key: &str) -> Option<String> {
    let doc = &app.session.document;
    let split = (p.command == "model.split_body")
        .then(|| p.inputs.iter().find(|f| f.input.key == "body"))
        .flatten()
        .and_then(|f| match f.held.first() {
            Some(Item::Body(b)) => Some(*b),
            _ => None,
        });
    let typed = p
        .fields
        .iter()
        .find(|f| f.0 == "body_name")
        .map(|f| f.2.trim())
        .filter(|t| !t.is_empty());
    match key {
        "body_name" if p.command == "model.split_body" => {
            Some(split.map(|b| doc.body_name(b)).unwrap_or_default())
        }
        "body_name" => Some(format!("Body{}", doc.def().last_body_number + 1)),
        "split_name" => Some(match (typed, split) {
            (Some(t), _) => format!("{t}-split1"),
            (None, Some(b)) => doc.def().split_name(b),
            (None, None) => String::new(),
        }),
        _ => None,
    }
}
/// The waiting dialog's window: its fields (the active one taking the
/// clicks), its values, the prompt of the active field, Clear All, OK (for
/// a tool that runs on OK, once its fields are filled) and Cancel. Returns
/// whether it stays open.
pub fn pending_window(app: &mut CadApp, ctx: &egui::Context, p: &mut Pending) -> bool {
    let mut keep = true;
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Dialog, "feature_dialog");
    // Export Mesh: the preset's numbers, the values not shown now and the
    // triangles of the result.
    crate::export_mesh::sync(p);
    let export_hidden = crate::export_mesh::hidden_values(p);
    let triangles = crate::export_mesh::count(app, ctx, p);
    let table_hidden = table::hidden_values(p);
    let chosen = table::chosen(p);
    let texts: Vec<String> = p
        .inputs
        .iter()
        .map(|f| field_text_in(app, p, f, false))
        .collect();
    let hints: Vec<Option<String>> = p.fields.iter().map(|f| name_hint(app, p, f.0)).collect();
    let mut clicks: Vec<RowClick> = Vec::new();
    let mut footer_clicks = Footer::default();
    let ready = p.run == Run::OnOk && complete(p);
    let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter))
        && !ctx.memory(|m| m.focused().is_some())
        && app.shift_picks.is_empty()
        && !p.deferred;
    let mut choose_file = false;
    let mut edited = false;
    let mut blend_flag_changed = None;
    egui::Window::new(p.title)
        .id(egui::Id::new("feature_dialog"))
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .default_width(320.0)
        .show(ctx, |ui| {
            if p.inputs
                .iter()
                .any(|f| matches!(f.input.takes, Takes::Construct(_)))
            {
                let group = if p.command.starts_with("assemble.") {
                    "Assemble"
                } else {
                    "Construction Geometry"
                };
                ui.label(egui::RichText::new(group).weak());
            }
            egui::Grid::new("pending_fields")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    for (i, f) in p.inputs.iter().enumerate() {
                        let tip = format!("Click here, then {} in the viewport", f.input.ask());
                        clicks.push(selection_row(
                            ui,
                            f.input.key,
                            i,
                            f.input.label,
                            &texts[i],
                            p.active == Some(i),
                            !f.held.is_empty(),
                            &tip,
                        ));
                    }
                    let two_lengths = p.command == "model.fillet" && p.flags.iter().any(|f| f.0 == "two_lengths" && f.2);
                    let hidden: Vec<&str> = p
                        .fields
                        .iter()
                        .map(|f| f.0)
                        .filter(|k| {
    !table::shows_value(p, k) || export_hidden.contains(k) || table_hidden.contains(k)
})
                        .collect();
                    for (i, (key, label, value)) in p.fields.iter_mut().enumerate() {
                        if p.command == "model.fillet" && *key == "length2" && !two_lengths { continue; }
                        if hidden.contains(key) {
                            continue;
                        }
                        ui.label(if two_lengths && *key == "radius" { "Length 1" } else { *label });
                        if let Some(options) = table::choices(p.command, key) {
                            let shown = options
                                .iter()
                                .find(|(v, _)| *v == value.as_str())
                                .map_or_else(|| value.clone(), |(_, l)| l.to_string());
                            let r = egui::ComboBox::from_id_salt(("pending_choice", *key))
                                .selected_text(shown)
                                .show_ui(ui, |ui| {
                                    for (v, l) in &options {
                                        let r = ui.selectable_value(value, v.to_string(), *l);
                                        crate::ui::mark(ui, ("option", *key, *v), r.rect);
                                    }
                                });
                            crate::ui::mark(ui, ("field", *key), r.response.rect);
                        } else if table::is_file(p.command, key) {
                            ui.horizontal(|ui| {
                                let shown = if value.is_empty() {
                                    "no file".to_string()
                                } else {
                                    std::path::Path::new(value.as_str())
                                        .file_name()
                                        .map_or(value.clone(), |n| n.to_string_lossy().into())
                                };
                                ui.label(shown);
                                let r = ui.button("Choose…");
                                crate::ui::mark(ui, ("field", *key), r.rect);
                                if r.clicked() {
                                    choose_file = true;
                                }
                            });
                        } else {
                            let mut edit = egui::TextEdit::singleline(value).desired_width(170.0);
                            if let Some(Some(hint)) = hints.get(i) {
                                edit = edit.hint_text(hint.as_str());
                            }
                            let r = ui.add(edit);
                            crate::ui::mark(ui, ("field", *key), r.rect);
                            edited |= r.lost_focus();
                        }
                        ui.end_row();
                    }
                    for (key, label, on) in p.flags.iter_mut() {
                        if p.command == "model.fillet" && ((*key == "flip" && !two_lengths) || (*key == "deform_beyond_limit" && two_lengths)) { continue; }
                        ui.label(*label);
                        let mut r = ui.checkbox(on, "");
                        if *key == "deform_beyond_limit" {
                            r = r.on_hover_text("Continue past the fitted radius with a tangent non-circular curve. Enables Auto Limit; geometry that cannot form a valid solid retains the capped round.");
                        }
                        if p.command == "model.fillet" && r.changed() {
                            blend_flag_changed = Some((*key, *on));
                        }
                        edited |= r.changed();
                        crate::ui::mark(ui, ("field", *key), r.rect);
                        ui.end_row();
                    }
                });
            if let Some((key, on)) = blend_flag_changed {
                let update = match (key, on) {
                    ("two_lengths", true) => Some(("deform_beyond_limit", false)),
                    ("deform_beyond_limit", true) => Some(("auto_limit", true)),
                    ("auto_limit", false) => Some(("deform_beyond_limit", false)),
                    _ => None,
                };
                if let Some((key, on)) = update && let Some(flag) = p.flags.iter_mut().find(|f| f.0 == key) { flag.2 = on; }
            }
            crate::export_mesh::show_count(ui, &triangles);
            let ask = p
                .active
                .and_then(|i| p.inputs.get(i))
                .map(|f| f.input.ask())
                .unwrap_or_default();
            if !ask.is_empty() {
                let mut c = ask.chars();
                let first = c.next().map(|x| x.to_uppercase().collect::<String>());
                ui.label(
                    egui::RichText::new(format!(
                        "{}{} in the viewport",
                        first.unwrap_or_default(),
                        c.as_str()
                    ))
                    .weak(),
                );
            }
            if let Some(n) = &p.note {
                ui.label(egui::RichText::new(crate::wording::sentence(n)).weak().small());
            }
            if let Some(e) = &p.error {
                ui.colored_label(
                    egui::Color32::from_rgb(255, 120, 100),
                    crate::wording::sentence(e),
                );
            }
            ui.separator();
            let why = if p.run == Run::Preview {
                "Fill the fields: the preview runs once they are"
            } else {
                "Fill the required fields first"
            };
            footer_clicks = footer(
                ui,
                p.inputs.iter().any(|f| !f.held.is_empty()),
                ready,
                why,
                "",
            );
        });
    if choose_file {
        edited |= table::choose_file(app, p);
    }
    // A choice made is an edit like a value typed.
    edited |= table::chosen(p) != chosen;
    for (i, c) in clicks.iter().enumerate() {
        if c.clear {
            clear_pending(p, i);
            app.status = pending_status(p);
        } else if c.activate {
            p.active = Some(i);
            app.status = pending_status(p);
        }
    }
    if footer_clicks.clear_all {
        clear_all_pending(p);
        app.status = pending_status(p);
    }
    if (footer_clicks.ok || enter && ready) && run_on_ok(app, p) {
        keep = false;
    }
    if footer_clicks.cancel {
        keep = false;
        cancel_pending(app, p);
    }
    // A value typed or a file chosen may complete a previewing tool.
    if keep && edited && p.run == Run::Preview && complete(p) && !p.deferred {
        keep = !try_run(app, p);
    }
    keep
}

/// Runs a previewing waiting dialog whose fields and values are filled:
/// the feature's dialog becomes the open one. Returns whether it ran.
pub fn try_run(app: &mut CadApp, p: &mut Pending) -> bool {
    if p.run != Run::Preview || !complete(p) {
        return false;
    }
    match run(app, p) {
        Some(d) => {
            app.dialog = Some(d);
            say(app);
            true
        }
        None => false,
    }
}

/// After OK: what the command selected (its results), else the selection
/// the tool started with (what of it still exists), as it was before the
/// dialog took it into its fields.
pub fn settle_selection(app: &mut CadApp, start: &cad_api::Selection, made: &cad_api::Selection) {
    let doc = &app.session.document;
    let mut s = if made.is_empty() {
        start.clone()
    } else {
        made.clone()
    };
    s.bodies.retain(|b| doc.body(*b).is_some());
    s.faces.retain(|f| {
        doc.body(f.body)
            .is_some_and(|b| b.face_by_name(f.name).is_some())
    });
    s.edges.retain(|e| {
        doc.body(e.body)
            .is_some_and(|b| b.edge_by_name(e.name).is_some())
    });
    s.features.retain(|f| doc.feature(*f).is_some());
    s.sketch_entities.clear();
    s.sketch_constraints.clear();
    s.sketch_texts.clear();
    s.sketch_profiles.clear();
    app.session.selection = s;
}

/// Cancel (or `Esc`) of a waiting dialog: nothing was made; the selection
/// the tool started with comes back.
pub fn cancel_pending(app: &mut CadApp, p: &Pending) {
    app.session.selection = p.selection.clone();
    app.status = "Cancelled".into();
}

// ---------------------------------------------------------------------
// Drawing what the dialog holds
// ---------------------------------------------------------------------

/// The selection the canvas draws while a tool dialog is open: what its
/// fields hold on the bodies as they are now (a waiting dialog's, those of
/// a tool whose inputs move with the preview), in place of the session's.
/// `None` when no tool dialog is open.
pub fn canvas_selection(app: &CadApp) -> Option<cad_api::Selection> {
    if app.dialog.is_none()
        && let Some(w) = &app.material_window
    {
        return Some(cad_api::Selection {
            bodies: w.bodies.clone(),
            ..Default::default()
        });
    }
    if app.dialog.is_none()
        && let Some(bodies) = crate::analysis_ui::held(app)
    {
        return Some(cad_api::Selection {
            bodies,
            ..Default::default()
        });
    }
    let fields: Vec<&Field> = match &app.dialog {
        Some(Dialog::Pending(p)) => p.inputs.iter().collect(),
        Some(Dialog::FeatureEdit { tool, .. }) => match tool {
            Some(t) if t.pending.moves => t.pending.inputs.iter().collect(),
            _ => Vec::new(),
        },
        _ => return None,
    };
    let mut s = cad_api::Selection::default();
    for f in fields {
        add_items(&mut s, &f.held);
    }
    Some(s)
}

fn add_items(s: &mut cad_api::Selection, items: &[Item]) {
    for it in items {
        match it {
            Item::Body(b) => {
                if !s.bodies.contains(b) {
                    s.bodies.push(*b)
                }
            }
            Item::Face(b, n) | Item::FaceAt(b, n, _) => {
                s.faces.push(cad_api::FaceRef { body: *b, name: *n })
            }
            Item::Plane(PlaneRef::Face { body, name, .. }) => s.faces.push(cad_api::FaceRef {
                body: body.0,
                name: *name,
            }),
            Item::Edge(b, n) => s.edges.push(cad_api::EdgeRef { body: *b, name: *n }),
            _ => {}
        }
    }
}

/// What the feature's dialog's tool fields hold, drawn on the bodies as
/// they were before its feature (`crate::selector::decorate`): the bodies
/// tinted whole, the faces and edges.
pub fn held_before(app: &CadApp) -> Option<(FeatureId, cad_api::Selection)> {
    let Some(Dialog::FeatureEdit { tool: Some(t), .. }) = &app.dialog else {
        return None;
    };
    if t.pending.moves {
        return None;
    }
    let first = *t.created.first()?;
    let mut s = cad_api::Selection::default();
    for f in &t.pending.inputs {
        add_items(&mut s, &f.held);
    }
    Some((first, s))
}

/// Does a tool field of the feature's dialog pick (and light the hover) on
/// the bodies before its feature?
pub fn hovers_before(app: &CadApp) -> bool {
    active_here(app).is_some_and(|(_, before)| before.is_some())
        && matches!(app.dialog, Some(Dialog::FeatureEdit { .. }))
}

#[cfg(test)]
mod tests;

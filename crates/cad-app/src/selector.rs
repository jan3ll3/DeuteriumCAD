//! The selection fields of the feature dialogs (the selection inputs,
//! `docs/behaviour/solid-modify-construct.md` 7.5): one component
//! for every dialog that takes edges, faces or a plane — Fillet and Chamfer,
//! Shell, Draft, Offset Face, Split Face, Silhouette Split, Emboss, Replace
//! Face, Offset Plane and the SURFACE tools — and for the dialogs that wait
//! for their first pick ([`Pending`]: Fillet, Chamfer, Shell, Offset Face,
//! Press Pull and Extrude started with nothing selected).
//!
//! A field shows what it holds ("Select", "3 edges") and is active or not;
//! clicking the field makes it the active one. The active field takes the
//! clicks in the viewport, on the bodies as they were before the feature:
//! the preview is drawn, but an edge it rounded away can still be clicked to
//! remove it. A click adds what it hits and a click on something held
//! removes it, Shift only adds, Ctrl toggles. A face picked in a Fillet's or
//! Chamfer's edges field stands for all its edges. Every change goes through
//! `feature.edit` (the first pick of a pending dialog through the tool's
//! command), so an agent gets the same feature; OK makes the command and its
//! changes one undo step.
//!
//! Held with Shift, the clicks are a selection mode ([`shift`]): they only
//! add, and the preview runs once for the set when Shift comes up. What a
//! field holds is drawn in the selection colour and what a click would take
//! in the hover colour ([`decorate`], `crate::highlight`).

use crate::app::CadApp;
use crate::dialogs::Dialog;
use crate::highlight::Mark;
use crate::pick::Hit;
use crate::render::{FrameData, MeshUpload, MeshVertex};
use cad_api::{body_id_to_string, name_to_string};
use cad_brep::TopoName;
use cad_doc::{BodyId, FeatureId, FeatureKind};
use cad_math::{DVec2, DVec3};
use serde_json::{Value, json};

/// What a selection field takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    /// Edges between two faces of one body; a face stands for all its edges
    /// (Fillet, Chamfer).
    BlendEdges,
    /// Edges of one body (SURFACE Extend and Ruled).
    Edges,
    /// Faces of one body.
    Faces,
    /// One plane: an origin or construction plane, or a planar face.
    Plane,
    /// Press Pull's first pick: a face (Offset Face) or an edge (Fillet);
    /// Align's From: a face or an edge of the body to move.
    FaceOrEdge,
    /// Extrude's first pick: a sketch profile or a planar face.
    Profiles,
    /// A closed profile of a sketch (Revolve).
    SketchProfile,
    /// Bodies of a kind: a click on a face or an edge takes its body
    /// (`crate::tool_dialog`).
    Bodies(BodyKind),
    /// A sketch: a click on its curves or inside one of its profiles, or its
    /// row in the browser or its chip in the timeline.
    Sketch,
    /// A splitting tool: a plane, a planar face, or a straight edge or
    /// construction axis to cut through at an angle (Split Body, Split
    /// Face).
    PlaneOrLine,
    /// Trim's tool: a plane, a planar face or a solid body.
    PlaneOrBody,
    /// Align's To: a face, an edge or a plane.
    FaceEdgeOrPlane,
    /// A face and the point clicked on it (Hole).
    FacePoint,
    /// What Delete deletes: bodies (a face or an edge stands for its body),
    /// a surface's faces on the SURFACE tab, timeline features.
    Objects,
    /// Construction geometry: what a construction or joint input takes
    /// (`crate::construct_ui::Want`).
    Construct(crate::construct_ui::Want),
}

/// Which bodies a body field takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    /// Solids and surfaces (not meshes).
    Any,
    /// Solid bodies.
    Solid,
    /// Surface bodies (sheets).
    Sheet,
    /// Mesh bodies.
    Mesh,
    /// Solids, surfaces and meshes.
    All,
}

impl BodyKind {
    /// Does a field of this kind take `b`?
    pub fn takes(self, b: &cad_brep::Body) -> bool {
        match self {
            BodyKind::Any => !b.is_mesh(),
            BodyKind::Solid => !b.is_mesh() && !b.is_sheet(),
            BodyKind::Sheet => b.is_sheet(),
            BodyKind::Mesh => b.is_mesh(),
            BodyKind::All => true,
        }
    }

    /// The bodies it takes, for the hints ("surface bodies").
    pub fn noun(self) -> &'static str {
        match self {
            BodyKind::Any | BodyKind::All => "bodies",
            BodyKind::Solid => "solid bodies",
            BodyKind::Sheet => "surface bodies",
            BodyKind::Mesh => "mesh bodies",
        }
    }
}

impl Takes {
    /// What to select, for the empty field's hint.
    pub fn noun(self) -> &'static str {
        match self {
            Takes::BlendEdges => "edges or faces",
            Takes::Edges => "edges",
            Takes::Faces => "faces",
            Takes::Plane => "a plane or planar face",
            Takes::FaceOrEdge => "a face or an edge",
            Takes::Profiles => "a sketch profile or a planar face",
            Takes::SketchProfile => "a sketch profile",
            Takes::Bodies(k) => k.noun(),
            Takes::Sketch => "a sketch (click its curves or a profile)",
            Takes::PlaneOrLine => "a plane, a planar face or a straight edge",
            Takes::PlaneOrBody => "a plane, a planar face or a solid body",
            Takes::FaceEdgeOrPlane => "a face, an edge or a plane",
            Takes::FacePoint => "a face (where you click)",
            Takes::Objects => "bodies, faces or features",
            Takes::Construct(w) => w.noun(),
        }
    }

    /// Does the field take faces and edges as they are (not as their
    /// bodies)?
    pub fn is_topology(self) -> bool {
        matches!(
            self,
            Takes::BlendEdges | Takes::Edges | Takes::Faces | Takes::FaceOrEdge
        )
    }
}

/// One selection field of a feature dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selector {
    /// The `feature.edit` key (and command argument) it fills.
    pub key: &'static str,
    /// Its label in the dialog.
    pub label: &'static str,
    /// What it takes.
    pub takes: Takes,
}

const fn sel(key: &'static str, label: &'static str, takes: Takes) -> Selector {
    Selector { key, label, takes }
}

const FACES: Selector = sel("faces", "Faces", Takes::Faces);

pub mod shift;

/// The selection fields of a feature's dialog, in dialog order.
pub fn selectors_for(kind: &FeatureKind) -> Vec<Selector> {
    use cad_doc::{FaceEditKind as F, PlaneFeature as P, SurfaceEditKind as S};
    match kind {
        FeatureKind::Blend(_) => vec![sel("edges", "Edges", Takes::BlendEdges)],
        FeatureKind::FaceEdit(fe) => match &fe.kind {
            F::Offset { .. } | F::Shell { .. } | F::Silhouette { .. } | F::Emboss { .. } => {
                vec![FACES]
            }
            // The pull direction keeps its own field (an origin plane or
            // Select, `PlanePick::DraftPull`).
            F::Draft { .. } => vec![FACES],
            F::Replace { .. } => vec![
                sel("faces", "Source Faces", Takes::Faces),
                sel("target", "Target Face", Takes::Plane),
            ],
            F::Split { .. } => vec![FACES, sel("tool", "Splitting Tool", Takes::Plane)],
        },
        FeatureKind::SurfaceEdit(se) => match se.kind {
            S::Ruled { .. } | S::Extend { .. } => vec![sel("edges", "Edges", Takes::Edges)],
            S::Untrim | S::DeleteFaces => vec![FACES],
            S::Trim { .. } | S::Fill => vec![],
        },
        FeatureKind::Plane(P::Offset { .. }) => vec![sel("base", "Reference", Takes::Plane)],
        _ => vec![],
    }
}

/// A tool dialog whose feature does not exist yet (`crate::tool_dialog`):
/// its selection fields and values, waiting for the required fields to be
/// filled. Filled (by the selection the tool started with, or by clicks),
/// a previewing tool runs its command and becomes the feature's dialog; a
/// tool that runs on OK (Remove, Interference) waits for OK.
#[derive(Clone, Debug)]
pub struct Pending {
    /// The tool's command.
    pub command: &'static str,
    /// The dialog title.
    pub title: &'static str,
    /// The command's value arguments, as the fields hold them.
    pub fields: Vec<(&'static str, &'static str, String)>,
    /// Its flags (check boxes).
    pub flags: Vec<(&'static str, &'static str, bool)>,
    /// The selection fields and what they hold.
    pub inputs: Vec<crate::tool_dialog::Field>,
    /// The field taking the viewport's clicks.
    pub active: Option<usize>,
    /// What went wrong with the last pick or run.
    pub error: Option<String>,
    /// When the command runs.
    pub run: crate::tool_dialog::Run,
    /// The inputs move with the preview (Move, Scale, Align): they are
    /// picked and drawn where they are now, not where they were.
    pub moves: bool,
    /// Picks taken with Shift held: the command runs when it comes up.
    pub deferred: bool,
    /// What the selection the tool started with left out.
    pub note: Option<String>,
    /// The selection when the tool started (Cancel puts it back).
    pub selection: cad_api::Selection,
    /// Arguments the tool takes from the selection in its own way (Draft's
    /// pull direction), passed as they are.
    pub extra: serde_json::Map<String, Value>,
}

impl Pending {
    /// A dialog for `command` waiting for its first pick in one field.
    pub fn new(
        command: &'static str,
        title: &'static str,
        selector: Selector,
        fields: Vec<(&'static str, &'static str, String)>,
    ) -> Pending {
        let many = selector.takes != Takes::Plane;
        let input = crate::tool_dialog::Input {
            key: selector.key,
            label: selector.label,
            takes: selector.takes,
            many,
            required: true,
            or: None,
            min: 1,
            prompt: "",
        };
        Pending {
            command,
            title,
            fields,
            flags: Vec::new(),
            inputs: vec![crate::tool_dialog::Field::new(input)],
            active: Some(0),
            error: None,
            run: crate::tool_dialog::Run::Preview,
            moves: false,
            deferred: false,
            note: None,
            selection: cad_api::Selection::default(),
            extra: serde_json::Map::new(),
        }
    }

    /// The active field as a selector (the first one when none is).
    pub fn selector(&self) -> Selector {
        let i = self
            .active
            .unwrap_or(0)
            .min(self.inputs.len().saturating_sub(1));
        match self.inputs.get(i) {
            Some(f) => Selector {
                key: f.input.key,
                label: f.input.label,
                takes: f.input.takes,
            },
            None => sel("", "", Takes::Faces),
        }
    }

    /// The value arguments (not the selections).
    pub(crate) fn args(&self) -> Value {
        let mut a = serde_json::Map::new();
        for (k, _, v) in &self.fields {
            a.insert((*k).into(), json!(v.trim()));
        }
        for (k, _, on) in &self.flags {
            a.insert((*k).into(), json!(on));
        }
        Value::Object(a)
    }
}

/// The active selection field: the feature it edits (`None` for a pending
/// dialog, whose feature does not exist yet) and the field.
pub fn active(app: &CadApp) -> Option<(Option<FeatureId>, Selector)> {
    match &app.dialog {
        Some(Dialog::FeatureEdit {
            id,
            selectors,
            active: Some(i),
            ..
        }) => selectors.get(*i).map(|s| (Some(*id), *s)),
        // A waiting tool's faces, edges, profiles or plane (its other
        // fields pick in `crate::tool_dialog`).
        Some(Dialog::Pending(p)) => {
            let s = p.selector();
            (p.active.is_some() && crate::tool_dialog::picks_as_before(s.takes))
                .then_some((None, s))
        }
        _ => None,
    }
}

/// Key space of the meshes of the bodies before a feature (the pick scene),
/// apart from the scene's own keys.
pub(crate) const PICK_KEYS: u64 = 1 << 62;

/// Brings the pick scene up to the bodies before `feature` and says whether
/// it holds them (a feature past the end of the active timeline has none).
pub(crate) fn sync_pick_scene(app: &mut CadApp, feature: FeatureId) -> bool {
    let rev = app.session.revision;
    if app.pick_scene_for == Some((feature, rev)) && !app.pick_scene.busy() {
        return true;
    }
    let doc = &app.session.document;
    let Some(at) = doc.def().index_of(feature) else {
        return false;
    };
    let before = doc.bodies_at(at);
    let tess = app.session.tess;
    app.pick_scene.sync(&before, &tess);
    app.pick_scene_for = Some((feature, rev));
    true
}

/// Is the pick scene (the bodies before the feature) the one to pick on?
fn uses_pick_scene(app: &mut CadApp) -> bool {
    match active(app) {
        Some((Some(f), _)) => sync_pick_scene(app, f),
        _ => false,
    }
}

/// The hover hit while a selection field is active: on the bodies before
/// the feature, of a kind the field takes (`None` inside: nothing to
/// highlight). `None` when no field is active: the caller picks as usual.
pub fn hover(app: &mut CadApp, px: DVec2, edge_px: f64) -> Option<Option<Hit>> {
    let (_, s) = active(app)?;
    // A plane field picks planes and planar faces (`CadApp::pick_plane`).
    if s.takes == Takes::Plane {
        return Some(None);
    }
    let picks_before = uses_pick_scene(app);
    let doc = &app.session.document;
    let hidden = |b: BodyId| doc.is_body_hidden(b);
    let scene = if picks_before {
        &app.pick_scene
    } else {
        &app.scene
    };
    let edges = !matches!(s.takes, Takes::Faces);
    let pick = if s.takes == Takes::BlendEdges {
        crate::pick::pick_blend_edges
    } else {
        crate::pick::pick
    };
    let hit = pick(
        scene,
        &app.camera,
        px,
        &hidden,
        if edges { edge_px } else { 0.0 },
    );
    Some(hit.and_then(|mut h| {
        match s.takes {
            Takes::Faces | Takes::Profiles => h.edge = None,
            Takes::Edges => h.face = None,
            _ => {}
        }
        (h.face.is_some() || h.edge.is_some()).then_some(h)
    }))
}

/// The body a hit refers to, in the scene the active field picks on.
pub(crate) fn hit_body(
    app: &CadApp,
    h: &Hit,
    before: bool,
) -> Option<std::sync::Arc<cad_brep::Body>> {
    let scene = if before { &app.pick_scene } else { &app.scene };
    scene.bodies.get(&h.body).map(|c| c.body.clone())
}

fn reference(body: BodyId, name: TopoName) -> String {
    format!("{}/{}", body_id_to_string(body), name_to_string(name))
}

/// What a field holds now: its body and the names, or a plane's label.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Held {
    /// The body of the faces or edges.
    pub body: Option<BodyId>,
    /// Their names.
    pub names: Vec<TopoName>,
    /// For a plane field: what it is set to.
    pub plane: Option<String>,
}

/// What field `s` of feature `id` holds (nothing while the feature waits
/// for its first pick).
pub fn held(app: &CadApp, id: FeatureId, s: Selector, waiting: bool) -> Held {
    if waiting {
        return Held::default();
    }
    let Some(f) = app.session.document.feature(id) else {
        return Held::default();
    };
    let topo = |body: BodyId, names: &[TopoName]| Held {
        body: Some(body),
        names: names.to_vec(),
        plane: None,
    };
    let plane = |label: String| Held {
        plane: Some(label),
        ..Held::default()
    };
    use cad_doc::{FaceEditKind as F, GeomRef, PlaneFeature as P};
    let geom_label = |g: &GeomRef| match g {
        GeomRef::Plane(p) => crate::dialogs::pull_label(p),
        GeomRef::Face { .. } => "face".to_string(),
        GeomRef::Edge { .. } => "edge".to_string(),
        GeomRef::Construction(c) => app
            .session
            .document
            .feature(*c)
            .map(|f| f.name.clone())
            .unwrap_or_default(),
        GeomRef::Axis(i) => ["X axis", "Y axis", "Z axis"][(*i as usize).min(2)].into(),
        _ => "picked".to_string(),
    };
    match (&f.kind, s.key) {
        (FeatureKind::Blend(b), "edges") => topo(b.body.0, &b.edges),
        (FeatureKind::FaceEdit(fe), "faces") => topo(fe.body.0, &fe.faces),
        (FeatureKind::FaceEdit(fe), "target") => match &fe.kind {
            F::Replace { target } => plane(geom_label(target)),
            _ => Held::default(),
        },
        (FeatureKind::FaceEdit(fe), "tool") => match &fe.kind {
            F::Split { tool, .. } => plane(geom_label(tool)),
            _ => Held::default(),
        },
        (FeatureKind::SurfaceEdit(se), "edges") => topo(se.body.0, &se.edges),
        (FeatureKind::SurfaceEdit(se), "faces") => topo(se.body.0, &se.faces),
        (FeatureKind::Plane(P::Offset { base, .. }), "base") => {
            plane(crate::dialogs::pull_label(base))
        }
        _ => Held::default(),
    }
}

/// The edges a Fillet or Chamfer will round: the held ones and, with
/// Tangent Chain, those that continue them smoothly (on the body before the
/// feature).
fn blend_edges(app: &CadApp, id: FeatureId, held: &Held) -> Vec<TopoName> {
    let Some(body) = held.body else {
        return held.names.clone();
    };
    let chain = matches!(
        app.session.document.feature(id).map(|f| &f.kind),
        Some(FeatureKind::Blend(b)) if b.tangent_chain
    );
    let Some(c) = app.pick_scene.bodies.get(&body) else {
        return held.names.clone();
    };
    if !chain {
        return held.names.clone();
    }
    let seeds: Vec<cad_brep::EdgeId> = held
        .names
        .iter()
        .filter_map(|n| c.body.edge_by_name(*n))
        .collect();
    cad_brep::chains::tangent_chain(&c.body, &seeds)
        .into_iter()
        .map(|e| c.body.edges[e].name)
        .collect()
}

/// What a field shows: "Select", or how many it holds ("3 edges").
pub fn field_text(app: &mut CadApp, id: FeatureId, s: Selector, waiting: bool) -> String {
    let h = held(app, id, s, waiting);
    if let Some(p) = h.plane {
        return p;
    }
    let n = if s.takes == Takes::BlendEdges && !h.names.is_empty() {
        sync_pick_scene(app, id);
        blend_edges(app, id, &h).len()
    } else {
        h.names.len()
    };
    // With the picks waiting for Shift to come up.
    let n = n + shift::added(app, id, s.key, &h.names);
    let (one, many) = match s.takes {
        Takes::Faces => ("face", "faces"),
        _ => ("edge", "edges"),
    };
    match n {
        0 => "Select".to_string(),
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// How a click changes a list: add what it hits, remove what it holds
/// (a plain click and Ctrl+click toggle); Shift only adds.
fn toggle(list: &mut Vec<TopoName>, picked: &[TopoName], shift: bool) {
    let all_held = picked.iter().all(|p| list.contains(p));
    if all_held && !shift {
        list.retain(|n| !picked.contains(n));
    } else {
        for p in picked {
            if !list.contains(p) {
                list.push(*p);
            }
        }
    }
}

/// The faces' and edges' names a click on `h` gives a field taking `takes`
/// (a face's edges for Fillet and Chamfer), or why it gives none.
pub(crate) fn picked_names(
    body: &cad_brep::Body,
    h: &Hit,
    takes: Takes,
) -> Result<(Vec<TopoName>, bool), &'static str> {
    let face = h.face.and_then(|f| body.faces.get(f).map(|x| (f, x)));
    let edge = h.edge.and_then(|e| body.edges.get(e));
    match takes {
        Takes::BlendEdges => {
            if let Some(e) = edge {
                if e.coedges.len() < 2 {
                    return Err("pick edges between two faces (an open edge has one)");
                }
                return Ok((vec![e.name], false));
            }
            if let Some((f, _)) = face {
                let names: Vec<TopoName> = body
                    .face_edges(f)
                    .into_iter()
                    .map(|e| &body.edges[e])
                    .filter(|e| !e.degenerate && e.coedges.len() == 2)
                    .map(|e| e.name)
                    .collect();
                return Ok((names, true));
            }
            Err("pick an edge or a face")
        }
        Takes::Edges => edge.map(|e| (vec![e.name], false)).ok_or("pick an edge"),
        Takes::Faces | Takes::Profiles => {
            face.map(|(_, f)| (vec![f.name], true)).ok_or("pick a face")
        }
        Takes::FaceOrEdge => {
            if let Some(e) = edge {
                Ok((vec![e.name], false))
            } else {
                face.map(|(_, f)| (vec![f.name], true))
                    .ok_or("pick a face or an edge")
            }
        }
        Takes::Plane => Err("pick a plane or planar face"),
        _ => Err("pick a face or an edge"),
    }
}

/// Runs `feature.edit` with `changes` as one undo step; the error text when
/// it is refused.
fn edit(app: &mut CadApp, id: FeatureId, changes: Value) -> Result<(), String> {
    let depth = app.session.document.undo_depth();
    let r = app.run("feature.edit", json!({"id": id.0, "changes": changes}));
    app.session.document.collapse_undo(depth);
    r.map(|_| ()).map_err(|e| e.to_string())
}

/// A click while field `s` of feature `id` is active. `waiting` is the
/// dialog's "nothing picked yet" (the feature is set aside until the first
/// pick); it is updated. Returns the error to show, if any.
pub fn click(
    app: &mut CadApp,
    id: FeatureId,
    s: Selector,
    waiting: &mut bool,
    hit: Option<Hit>,
    px: Option<DVec2>,
    (shift, _ctrl): (bool, bool),
) -> Option<String> {
    let title = app
        .session
        .document
        .feature(id)
        .map(|f| f.name.clone())
        .unwrap_or_default();
    if s.takes == Takes::Plane {
        let plane = px.and_then(|p| app.pick_plane(p)).map(|(p, _)| p)?;
        let arg = CadApp::plane_arg(&plane);
        return edit(app, id, json!({ s.key: arg })).err();
    }
    let h = hit?;
    // The dialog is out of `app` while it handles the click: the pick scene
    // is that of its feature.
    let before = sync_pick_scene(app, id);
    let body = hit_body(app, &h, before)?;
    let (picked, _face) = match picked_names(&body, &h, s.takes) {
        Ok(p) => p,
        Err(why) => {
            app.status = format!("{title}: {why}");
            return None;
        }
    };
    if picked.is_empty() {
        return None;
    }
    let was = held(app, id, s, *waiting);
    if was.body.is_some_and(|b| b != h.body) && !was.names.is_empty() {
        app.status = format!(
            "{title}: {} of one body at a time (Ctrl+click the held ones away first)",
            s.label.to_lowercase()
        );
        return None;
    }
    let mut list = was.names.clone();
    if s.takes == Takes::BlendEdges {
        // A chained edge goes with the held edge it continues.
        let shown = blend_edges(app, id, &was);
        if picked.len() == 1 && shown.contains(&picked[0]) && !list.contains(&picked[0]) && !shift {
            if let Some(c) = app.pick_scene.bodies.get(&h.body) {
                let seed: Vec<cad_brep::EdgeId> =
                    c.body.edge_by_name(picked[0]).into_iter().collect();
                let chain: Vec<TopoName> = cad_brep::chains::tangent_chain(&c.body, &seed)
                    .into_iter()
                    .map(|e| c.body.edges[e].name)
                    .collect();
                list.retain(|n| !chain.contains(n));
            }
        } else {
            toggle(&mut list, &picked, shift);
        }
    } else {
        toggle(&mut list, &picked, shift);
    }
    let refs: Vec<String> = list.iter().map(|n| reference(h.body, *n)).collect();
    let shell = matches!(
        app.session.document.feature(id).map(|f| &f.kind),
        Some(FeatureKind::FaceEdit(cad_doc::FaceEditFeature {
            kind: cad_doc::FaceEditKind::Shell { .. },
            ..
        }))
    );
    if list.is_empty() && !shell {
        // Nothing left: the feature waits, set aside, for a new pick.
        let depth = app.session.document.undo_depth();
        let _ = app.run("feature.suppress", json!({"id": id.0, "suppressed": true}));
        app.session.document.collapse_undo(depth);
        *waiting = true;
        app.status = format!("{title}: select {}", s.takes.noun());
        return None;
    }
    let mut changes = json!({ s.key: refs });
    if list.is_empty() {
        // A Shell with no open face hollows the body closed.
        changes["body"] = json!(body_id_to_string(h.body));
    }
    let r = edit(app, id, changes);
    if r.is_ok() && *waiting {
        let depth = app.session.document.undo_depth();
        let _ = app.run("feature.suppress", json!({"id": id.0, "suppressed": false}));
        app.session.document.collapse_undo(depth);
        *waiting = false;
    }
    if r.is_ok() {
        let text = field_text(app, id, s, *waiting);
        app.status = format!("{title}: {}", text.to_lowercase());
    }
    r.err()
}

/// A double-click while field `s` of feature `id` is active: an edge adds
/// its loop on the face under the pointer (`select.loop`'s ring), a face in
/// a Faces field adds the faces that meet it smoothly
/// (`select.tangent_faces`), as the canvas does outside the dialog. The
/// clicks before it have already toggled the entity itself. Returns the
/// error to show, if any.
pub fn double_click(
    app: &mut CadApp,
    id: FeatureId,
    s: Selector,
    waiting: &mut bool,
    hit: Option<Hit>,
    px: Option<DVec2>,
) -> Option<String> {
    if !matches!(s.takes, Takes::BlendEdges | Takes::Edges | Takes::Faces) {
        return None;
    }
    let h = hit?;
    let before = sync_pick_scene(app, id);
    let body = hit_body(app, &h, before)?;
    let names: Vec<TopoName> = match (h.edge, h.face) {
        (Some(e), _) if s.takes != Takes::Faces => {
            // The face under the pointer, when the edge bounds it.
            let face = px
                .and_then(|p| {
                    let doc = &app.session.document;
                    let hidden = |b: BodyId| doc.is_body_hidden(b);
                    let scene = if before { &app.pick_scene } else { &app.scene };
                    crate::pick::pick(scene, &app.camera, p, &hidden, 0.0)
                })
                .filter(|x| x.body == h.body)
                .and_then(|x| x.face);
            let loop_edges = if let Some(f) = face
                && s.takes == Takes::BlendEdges
                && !body.edge_faces(e).contains(&f)
            {
                // A hidden edge may project across a visible face's
                // interior. Double-click remains a face bulk gesture;
                // single clicks still prefer that hidden edge.
                body.face_edges(f)
            } else {
                cad_brep::chains::edge_loop(
                    &body,
                    e,
                    face.filter(|f| body.edge_faces(e).contains(f)),
                )?
            };
            loop_edges
                .into_iter()
                .map(|x| &body.edges[x])
                .filter(|x| s.takes != Takes::BlendEdges || x.coedges.len() == 2)
                .map(|x| x.name)
                .collect()
        }
        (_, Some(f)) if s.takes == Takes::Faces => cad_brep::chains::tangent_faces(&body, &[f])
            .into_iter()
            .map(|x| body.faces[x].name)
            .collect(),
        _ => return None,
    };
    let was = held(app, id, s, *waiting);
    if was.body.is_some_and(|b| b != h.body) && !was.names.is_empty() {
        return None;
    }
    let mut list = was.names;
    for n in names {
        if !list.contains(&n) {
            list.push(n);
        }
    }
    if list.is_empty() {
        return None;
    }
    let refs: Vec<String> = list.iter().map(|n| reference(h.body, *n)).collect();
    let r = edit(app, id, json!({ s.key: refs }));
    if r.is_ok() && *waiting {
        let depth = app.session.document.undo_depth();
        let _ = app.run("feature.suppress", json!({"id": id.0, "suppressed": false}));
        app.session.document.collapse_undo(depth);
        *waiting = false;
    }
    if r.is_ok() {
        let title = app
            .session
            .document
            .feature(id)
            .map(|f| f.name.clone())
            .unwrap_or_default();
        let text = field_text(app, id, s, *waiting);
        app.status = format!("{title}: {}", text.to_lowercase());
    }
    r.err()
}

/// A click on a planar face while an Extrude's profiles are picked: the
/// face is a profile too. Picked on the bodies before the extrude.
/// An extrude still waiting for its first profile is made again as an
/// extrude of the face (`depth`: the undo depth before it was made); one
/// that has profiles or faces gains or loses the face. Returns the dialog
/// that replaces the open one, if any.
pub fn extrude_face_click(
    app: &mut CadApp,
    id: FeatureId,
    depth: usize,
    created: bool,
    waiting: &mut bool,
    px: Option<DVec2>,
) -> Option<Dialog> {
    let px = px?;
    if !sync_pick_scene(app, id) {
        return None;
    }
    let doc = &app.session.document;
    let hidden = |b: BodyId| doc.is_body_hidden(b);
    let h = crate::pick::pick(&app.pick_scene, &app.camera, px, &hidden, 0.0)?;
    let body = hit_body(app, &h, true)?;
    let f = h.face.and_then(|f| body.faces.get(f))?;
    if !matches!(f.surface, cad_geom::Surface::Plane(_)) {
        app.status = "Extrude: take a planar face (that face is curved)".into();
        return None;
    }
    let face = reference(h.body, f.name);
    let (distance, faces, sketch) = match app.session.document.feature(id).map(|x| &x.kind) {
        Some(FeatureKind::Extrude(e)) => (e.distance.clone(), e.faces.clone(), e.sketch()),
        _ => return None,
    };
    if *waiting && created {
        // Nothing picked yet: start over as an extrude of the face.
        app.session.document.rollback_to(depth);
        app.session.regenerate();
        let before = app.session.document.features().len();
        let r = app.run(
            "model.extrude",
            json!({"faces": [face], "distance": distance}),
        );
        let new = crate::dialogs::added_feature(app, &r, before)?;
        return Some(Dialog::feature_edit(
            &app.session,
            FeatureId(new as u32),
            true,
        ));
    }
    let mut list: Vec<String> = faces.iter().map(|s| reference(s.body.0, s.name)).collect();
    if let Some(i) = list.iter().position(|r| *r == face) {
        list.remove(i);
    } else {
        list.push(face);
    }
    if list.is_empty() && sketch.is_none() {
        let d = app.session.document.undo_depth();
        let _ = app.run("feature.suppress", json!({"id": id.0, "suppressed": true}));
        app.session.document.collapse_undo(d);
        *waiting = true;
        app.status = "Extrude: select a profile or a planar face".into();
        return None;
    }
    if edit(app, id, json!({"faces": list})).is_ok() && *waiting {
        let d = app.session.document.undo_depth();
        let _ = app.run("feature.suppress", json!({"id": id.0, "suppressed": false}));
        app.session.document.collapse_undo(d);
        *waiting = false;
    }
    None
}

/// The sketch profile under pixel `px`: the sketch and a point inside the
/// innermost visible profile there.
pub(crate) fn profile_under(app: &CadApp, px: DVec2) -> Option<(FeatureId, cad_math::Vec2)> {
    let doc = &app.session.document;
    let ray = app.camera.ray(px);
    let mut best: Option<(f64, FeatureId, cad_math::Vec2)> = None;
    for f in doc.features() {
        if !matches!(f.kind, FeatureKind::Sketch(_)) || f.suppressed || !app.sketch_is_shown(f.id) {
            continue;
        }
        let (Some(frame), Some(solved)) = (doc.plane_of(f.id), doc.solved_sketch(f.id)) else {
            continue;
        };
        let Some(p) = crate::pick::ray_plane(&ray, frame.origin, frame.z) else {
            continue;
        };
        let t = (p - ray.origin).dot(ray.dir);
        if t <= 0.0 {
            continue;
        }
        let uv = frame.world_to_uv(p);
        if let Some(pr) = solved.profiles.iter().rev().find(|pr| pr.contains(uv))
            && best.is_none_or(|b| t < b.0)
        {
            best = Some((t, f.id, pr.interior_point));
        }
    }
    best.map(|(_, f, p)| (f, p))
}

/// Does the open dialog draw the selection, and the hover, itself (the
/// canvas's own highlights then stand aside)? An active selection field
/// draws what it holds and what a click would take ([`decorate`]); an
/// Extrude or Revolve picking profiles draws its profiles and planar faces
/// and leaves the hover to the canvas (its faces are picked there).
pub fn draws_selection(app: &CadApp) -> (bool, bool) {
    if active(app).is_some() {
        return (true, true);
    }
    // A study window's field shows what it holds in its own colours
    // (`crate::sim_ui::canvas`); the hover is the canvas's.
    if crate::sim_ui::fields::active(app).is_some() {
        return (true, false);
    }
    match &app.dialog {
        Some(Dialog::FeatureEdit {
            picking_profiles: true,
            ..
        }) => (true, false),
        // A tool dialog draws what its fields hold in place of the
        // selection (`crate::tool_dialog::canvas_selection`), and the hover
        // itself when its field picks on the bodies before its feature.
        Some(Dialog::FeatureEdit { .. }) => (true, crate::tool_dialog::hovers_before(app)),
        Some(Dialog::Pending(_)) => (true, false),
        _ => (false, false),
    }
}

/// What the open dialog shows on the bodies: the faces and edges it holds
/// (its active field's, an Extrude's planar faces) and those picked with
/// Shift held, on the bodies before its feature or on the scene, and
/// whether the hover is its own.
struct Shown {
    before: bool,
    held: Vec<(BodyId, TopoName)>,
    /// Bodies held whole (a tool's body fields).
    bodies: Vec<BodyId>,
    hover: bool,
}

/// The faces, edges and bodies a selection lists, as `Shown` keeps them.
/// [`listed`] for the fields of the tool behind a feature's dialog: a
/// Fillet or Chamfer with Tangent Chain on shows the edges that continue its
/// picks too, on the pick scene (the bodies before the feature).
fn tool_listed(app: &CadApp, s: &cad_api::Selection) -> (Vec<(BodyId, TopoName)>, Vec<BodyId>) {
    let (mut held, bodies) = listed(s);
    if let Some(Dialog::FeatureEdit { tool: Some(t), .. }) = &app.dialog
        && crate::tool_dialog::chains_blend_edges(&t.pending)
        && let Some(f) = t
            .pending
            .inputs
            .iter()
            .find(|f| f.input.takes == Takes::BlendEdges)
    {
        let chain = crate::tool_dialog::blend_field_edges(&f.held, true, |b| {
            app.pick_scene.bodies.get(&b).map(|c| &*c.body)
        });
        for x in chain {
            if !held.contains(&x) {
                held.push(x);
            }
        }
    }
    (held, bodies)
}

fn listed(s: &cad_api::Selection) -> (Vec<(BodyId, TopoName)>, Vec<BodyId>) {
    let mut held: Vec<(BodyId, TopoName)> = s.faces.iter().map(|f| (f.body, f.name)).collect();
    held.extend(s.edges.iter().map(|e| (e.body, e.name)));
    (held, s.bodies.clone())
}

fn shown(app: &mut CadApp) -> Option<Shown> {
    // The fields of the tool run behind the feature's dialog, on the bodies
    // before its first feature.
    let tool = crate::tool_dialog::held_before(app);
    if let Some((feature, s)) = active(app) {
        let before = feature.is_some_and(|f| sync_pick_scene(app, f));
        let mut held = Vec::new();
        if let (
            Some(id),
            Some(Dialog::FeatureEdit {
                awaiting_profiles,
                cleared,
                ..
            }),
        ) = (feature, &app.dialog)
        {
            // A field emptied with its x holds nothing while the feature
            // waits; the others keep what they hold.
            let waiting = *awaiting_profiles && (cleared.is_empty() || cleared.contains(&s.key));
            let h = self::held(app, id, s, waiting);
            let names = if s.takes == Takes::BlendEdges {
                blend_edges(app, id, &h)
            } else {
                h.names.clone()
            };
            if let Some(b) = h.body {
                held.extend(names.into_iter().map(|n| (b, n)));
            }
        }
        held.extend(shift::shown(app));
        // A waiting Fillet or Chamfer with Tangent Chain on: the edges that
        // continue its picks, as the command will round them (only the
        // picked edge was lit before the feature existed).
        if feature.is_none()
            && s.takes == Takes::BlendEdges
            && let Some(Dialog::Pending(p)) = &app.dialog
            && crate::tool_dialog::chains_blend_edges(p)
            && let Some(f) = p.inputs.iter().find(|f| f.input.takes == Takes::BlendEdges)
        {
            held.extend(crate::tool_dialog::blend_field_edges(&f.held, true, |b| {
                app.session.document.body(b).map(|x| &**x)
            }));
        }
        let mut bodies = Vec::new();
        if let Some((_, sel)) = &tool {
            let (h, b) = tool_listed(app, sel);
            held.extend(h);
            bodies = b;
        }
        return Some(Shown {
            before,
            held,
            bodies,
            hover: true,
        });
    }
    if !matches!(
        app.dialog,
        Some(Dialog::FeatureEdit {
            picking_profiles: true,
            ..
        })
    ) && let Some((first, sel)) = tool
    {
        let before = sync_pick_scene(app, first);
        let (held, bodies) = tool_listed(app, &sel);
        let hover = crate::tool_dialog::hovers_before(app);
        if held.is_empty() && bodies.is_empty() && !hover {
            return None;
        }
        return Some(Shown {
            before,
            held,
            bodies,
            hover,
        });
    }
    let Some(Dialog::FeatureEdit {
        id,
        picking_profiles: true,
        ..
    }) = &app.dialog
    else {
        return None;
    };
    let id = *id;
    let mut held: Vec<(BodyId, TopoName)> = match app.session.document.feature(id).map(|f| &f.kind)
    {
        Some(FeatureKind::Extrude(e)) => e.faces.iter().map(|f| (f.body.0, f.name)).collect(),
        _ => Vec::new(),
    };
    held.extend(shift::shown(app));
    if held.is_empty() {
        return None;
    }
    let before = sync_pick_scene(app, id);
    Some(Shown {
        before,
        held,
        bodies: Vec::new(),
        hover: false,
    })
}

/// Draws what the open dialog holds in the selection colour and what a
/// click would take in the hover colour, on the bodies it picks on: faces
/// tinted, edges as thick lines (`crate::highlight`). The preview keeps its
/// own colour, and the canvas's selection and hover highlights stand aside
/// meanwhile ([`draws_selection`]; their faces may be those of the preview).
pub fn decorate(app: &mut CadApp, frame: &mut FrameData) {
    let Some(shown) = shown(app) else {
        app.selector_meshes.clear();
        return;
    };
    let hl = app.appearance.theme.highlight();
    let through_edges = active(app).is_some_and(|(_, s)| s.takes == Takes::BlendEdges);
    let ppp = crate::highlight::pixels_per_point(app);
    let hover = if shown.hover { app.hover } else { None };
    let before = shown.before;
    let scene = if before { &app.pick_scene } else { &app.scene };
    let doc = &app.session.document;
    let uploaded = &mut app.selector_meshes;
    // The pick scene's meshes on the GPU stay there while the dialog picks
    // (a frame that tints none of a body's faces must not let the renderer
    // drop a mesh this set says it has); those of older versions go.
    uploaded.retain(|k| before && scene.bodies.values().any(|c| (c.key | PICK_KEYS) == *k));
    frame.keep.extend(uploaded.iter().copied());
    for (bid, c) in &scene.bodies {
        if doc.is_body_hidden(*bid) {
            continue;
        }
        let hover_here = hover.filter(|h| h.body == *bid);
        let body_held = shown.bodies.contains(bid);
        if hover_here.is_none() && !body_held && !shown.held.iter().any(|(b, _)| b == bid) {
            continue;
        }
        // A body field lights the whole body (held, or under the pointer).
        let whole = Mark::of(
            body_held,
            hover_here.is_some_and(|h| h.face.is_none() && h.edge.is_none()),
        );
        let is_held = |n: TopoName| shown.held.iter().any(|(b, x)| b == bid && *x == n);
        let mut faces: Vec<(std::ops::Range<u32>, Mark)> = Vec::new();
        for (fid, range) in &c.faces {
            let name = c.body.faces.get(*fid).map(|f| f.name);
            let hovered = hover_here.is_some_and(|h| h.face == Some(*fid));
            if let Some(m) = Mark::of(name.is_some_and(is_held), hovered) {
                faces.push((range.clone(), m));
            }
        }
        for (eid, pl) in &c.edges {
            let name = c.body.edges.get(*eid).map(|e| e.name);
            let hovered = hover_here.is_some_and(|h| h.edge == Some(*eid));
            if let Some(m) = Mark::of(name.is_some_and(is_held), hovered) {
                if through_edges {
                    crate::highlight::edge_through(frame, &hl, pl, m, ppp);
                } else {
                    crate::highlight::edge(frame, &hl, pl, m, ppp);
                }
            }
        }
        if faces.is_empty() && whole.is_none() {
            continue;
        }
        // The body's mesh under a key of its own (the pick scene's bodies
        // are not on the GPU otherwise), uploaded once per version.
        let key = if before { c.key | PICK_KEYS } else { c.key };
        if before && !uploaded.contains(&key) {
            let mut vertices = Vec::with_capacity(c.positions.len());
            for f in &c.mesh.faces {
                for (i, p) in f.positions.iter().enumerate() {
                    let n = f.normals.get(i).copied().unwrap_or(DVec3::Z);
                    vertices.push(MeshVertex {
                        pos: [p.x as f32, p.y as f32, p.z as f32],
                        normal: [n.x as f32, n.y as f32, n.z as f32],
                        color: [0.0; 4],
                    });
                }
            }
            frame.uploads.push(MeshUpload {
                key,
                vertices,
                indices: c.indices.clone(),
                edges: Vec::new(),
            });
            uploaded.insert(key);
            frame.keep.push(key);
        }
        if let Some(m) = whole {
            crate::highlight::tint(frame, &hl, key, None, m, 1.0);
        }
        for (range, m) in faces {
            crate::highlight::tint(frame, &hl, key, Some(range), m, 1.0);
        }
    }
}

#[cfg(test)]
mod tests;

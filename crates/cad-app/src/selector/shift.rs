//! Shift held in a dialog's selection field is a selection mode
//! (`docs/behaviour/solid-modify-construct.md` 7.5): while it
//! is down, clicks in the viewport only add to the field (drawn in the
//! selection colour) and nothing is computed; when it comes up the field
//! takes the whole set in one change, so the preview, or the command of a
//! dialog still waiting for its first pick, runs once. A plain click
//! previews at once as before, and so does a Ctrl+click (it toggles).
//!
//! The picks wait in [`CadApp::shift_picks`]: [`defer`] takes a Shift+click
//! instead of `Dialog::viewport_click`, [`apply`] runs the change when the
//! dialog is shown with Shift up (`dialogs::show_dialog`) or confirmed with
//! it still down. A plane field holds one plane, so it picks at once.

use super::*;
use cad_math::Vec2;

/// The dialog a set of Shift picks belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// The selection field `key` of the dialog of feature `id`.
    Field(FeatureId, &'static str),
    /// The profiles of an Extrude's or Revolve's dialog.
    Profiles(FeatureId),
    /// A dialog waiting for its first pick: its command and field.
    Pending(&'static str, &'static str),
}

/// Picks made with Shift held, waiting for it to come up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShiftPicks {
    /// The dialog they were made in.
    pub owner: Option<Owner>,
    /// The body of `names`.
    pub body: Option<BodyId>,
    /// Faces or edges of `body` in the order picked (a face in Fillet's or
    /// Chamfer's Edges field stands for its edges).
    pub names: Vec<TopoName>,
    /// Press Pull: the picks are faces (an Offset Face), not edges (a
    /// Fillet).
    pub faces: bool,
    /// Sketch profiles: their sketch and a point inside each.
    pub profiles: Vec<(FeatureId, Vec2)>,
    /// Planar faces taken as profiles (Extrude).
    pub planar: Vec<(BodyId, TopoName)>,
}

impl ShiftPicks {
    /// Nothing picked?
    pub fn is_empty(&self) -> bool {
        self.names.is_empty() && self.profiles.is_empty() && self.planar.is_empty()
    }

    /// How many picks wait.
    pub fn len(&self) -> usize {
        self.names.len() + self.profiles.len() + self.planar.len()
    }
}

/// Whose picks dialog `d` gathers with Shift held (`None`: none, its clicks
/// apply at once).
pub fn owner_of(d: &Dialog) -> Option<Owner> {
    match d {
        Dialog::FeatureEdit {
            id,
            selectors,
            active: Some(i),
            ..
        } => selectors
            .get(*i)
            .filter(|s| s.takes != Takes::Plane)
            .map(|s| Owner::Field(*id, s.key)),
        Dialog::FeatureEdit {
            id,
            picking_profiles: true,
            ..
        } => Some(Owner::Profiles(*id)),
        Dialog::Pending(p)
            if p.active.is_some()
                && crate::tool_dialog::picks_as_before(p.selector().takes)
                && p.selector().takes != Takes::Plane =>
        {
            Some(Owner::Pending(p.command, p.selector().key))
        }
        _ => None,
    }
}

/// The open dialog's waiting picks (empty when they belong to another).
fn mine(app: &CadApp) -> Option<&ShiftPicks> {
    let p = &app.shift_picks;
    (p.owner.is_some() && app.dialog.as_ref().and_then(owner_of) == p.owner).then_some(p)
}

/// The faces and edges the open dialog took with Shift held, by body, for
/// drawing them selected.
pub fn shown(app: &CadApp) -> Vec<(BodyId, TopoName)> {
    let Some(p) = mine(app) else {
        return Vec::new();
    };
    let mut out: Vec<(BodyId, TopoName)> = match p.body {
        Some(b) => p.names.iter().map(|n| (b, *n)).collect(),
        None => Vec::new(),
    };
    out.extend(p.planar.iter().copied());
    out
}

/// The sketch profiles the open dialog took with Shift held.
pub fn shown_profiles(app: &CadApp) -> Vec<(FeatureId, Vec2)> {
    mine(app).map(|p| p.profiles.clone()).unwrap_or_default()
}

/// How many of the names picked with Shift held for field `key` of feature
/// `id` are not among `held` (for the field's count).
pub fn added(app: &CadApp, id: FeatureId, key: &'static str, held: &[TopoName]) -> usize {
    let p = &app.shift_picks;
    if p.owner != Some(Owner::Field(id, key)) {
        return 0;
    }
    p.names.iter().filter(|n| !held.contains(n)).count()
}

/// The profile of `sketch` under pixel `px`, the innermost (as a click
/// picks it), on the sketch's plane.
pub fn profile_at(app: &CadApp, sketch: FeatureId, px: DVec2) -> Option<cad_sketch::Profile> {
    let doc = &app.session.document;
    let frame = doc.plane_of(sketch)?;
    let solved = doc.solved_sketch(sketch)?;
    let ray = app.camera.ray(px);
    let p = crate::pick::ray_plane(&ray, frame.origin, frame.z)?;
    let uv = frame.world_to_uv(p);
    solved
        .profiles
        .iter()
        .rev()
        .find(|pr| pr.contains(uv))
        .cloned()
}

/// A click with Shift held (and not Ctrl) while dialog `d` takes clicks:
/// what it hits joins the picks waiting for Shift to come up, and nothing
/// runs. Returns whether it was taken so (the caller then does nothing
/// more); a dialog that does not gather picks this way returns false.
pub fn defer(app: &mut CadApp, d: &mut Dialog, hit: Option<Hit>, px: Option<DVec2>) -> bool {
    let Some(owner) = owner_of(d) else {
        return false;
    };
    if app.shift_picks.owner != Some(owner) {
        app.shift_picks = ShiftPicks {
            owner: Some(owner),
            ..Default::default()
        };
    }
    match d {
        Dialog::Pending(p) => defer_pending(app, p, hit, px),
        Dialog::FeatureEdit {
            id,
            selectors,
            active: Some(i),
            awaiting_profiles,
            cleared,
            ..
        } => {
            let s = selectors[*i];
            let waiting = *awaiting_profiles && (cleared.is_empty() || cleared.contains(&s.key));
            defer_field(app, *id, s, waiting, hit);
            true
        }
        Dialog::FeatureEdit {
            id,
            awaiting_profiles,
            ..
        } => {
            defer_profiles(app, *id, *awaiting_profiles, px);
            true
        }
        _ => false,
    }
}

fn title_of(app: &CadApp, id: FeatureId) -> String {
    app.session
        .document
        .feature(id)
        .map(|f| f.name.clone())
        .unwrap_or_default()
}

/// The status line while picks wait.
fn say_waiting(app: &mut CadApp, title: &str) {
    let n = app.shift_picks.len();
    app.status = format!(
        "{title}: {n} picked with Shift held; release Shift to apply {}",
        if n == 1 { "it" } else { "them" }
    );
}

fn defer_field(app: &mut CadApp, id: FeatureId, s: Selector, waiting: bool, hit: Option<Hit>) {
    let title = title_of(app, id);
    // Shift on empty canvas leaves the field as it is.
    let Some(h) = hit else {
        return;
    };
    let before = sync_pick_scene(app, id);
    let Some(body) = hit_body(app, &h, before) else {
        return;
    };
    let picked = match picked_names(&body, &h, s.takes) {
        Ok((p, _)) => p,
        Err(why) => {
            app.status = format!("{title}: {why}");
            return;
        }
    };
    let was = held(app, id, s, waiting);
    let on = app
        .shift_picks
        .body
        .or(was.body.filter(|_| !was.names.is_empty()));
    if on.is_some_and(|b| b != h.body) {
        app.status = format!(
            "{title}: {} of one body at a time (Ctrl+click the held ones away first)",
            s.label.to_lowercase()
        );
        return;
    }
    let picks = &mut app.shift_picks;
    picks.body = Some(h.body);
    for n in picked {
        if !was.names.contains(&n) && !picks.names.contains(&n) {
            picks.names.push(n);
        }
    }
    say_waiting(app, &title);
}

/// The profiles (and planar faces) an Extrude or Revolve dialog holds:
/// none while it waits for the first or while it takes them all.
fn held_profiles(app: &CadApp, id: FeatureId, waiting: bool) -> Option<HeldProfiles> {
    let f = app.session.document.feature(id)?;
    let held = match &f.kind {
        FeatureKind::Extrude(e) => HeldProfiles {
            sketch: e.sketch,
            points: e.profiles.iter().map(|p| p.point).collect(),
            faces: e.faces.iter().map(|x| (x.body.0, x.name)).collect(),
            extrude: Some(json!(e.distance)),
        },
        FeatureKind::Revolve(r) => HeldProfiles {
            sketch: r.sketch,
            points: r.profiles.iter().map(|p| p.point).collect(),
            faces: Vec::new(),
            extrude: None,
        },
        _ => return None,
    };
    Some(if waiting {
        HeldProfiles {
            points: Vec::new(),
            faces: Vec::new(),
            ..held
        }
    } else {
        held
    })
}

struct HeldProfiles {
    sketch: FeatureId,
    /// Points inside the profiles held (empty: all of them, or none while
    /// the feature waits).
    points: Vec<Vec2>,
    faces: Vec<(BodyId, TopoName)>,
    /// An Extrude: its distance.
    extrude: Option<Value>,
}

fn defer_profiles(app: &mut CadApp, id: FeatureId, waiting: bool, px: Option<DVec2>) {
    let Some(px) = px else {
        return;
    };
    let Some(held) = held_profiles(app, id, waiting) else {
        return;
    };
    let title = title_of(app, id);
    if let Some(profile) = profile_at(app, held.sketch, px) {
        let picks = &mut app.shift_picks;
        let known = held.points.iter().any(|p| profile.contains(*p))
            || picks
                .profiles
                .iter()
                .any(|(s, q)| *s == held.sketch && profile.contains(*q));
        if !known {
            picks.profiles.push((held.sketch, profile.interior_point));
        }
        say_waiting(app, &title);
        return;
    }
    // Not in a profile: a planar face of a body before the extrude.
    if held.extrude.is_none() || !sync_pick_scene(app, id) {
        return;
    }
    let doc = &app.session.document;
    let hidden = |b: BodyId| doc.is_body_hidden(b);
    let Some(h) = crate::pick::pick(&app.pick_scene, &app.camera, px, &hidden, 0.0) else {
        return;
    };
    let Some(body) = hit_body(app, &h, true) else {
        return;
    };
    let Some(f) = h.face.and_then(|f| body.faces.get(f)) else {
        return;
    };
    if !matches!(f.surface, cad_geom::Surface::Plane(_)) {
        app.status = format!("{title}: take a planar face (that face is curved)");
        return;
    }
    let pick = (h.body, f.name);
    if !held.faces.contains(&pick) && !app.shift_picks.planar.contains(&pick) {
        app.shift_picks.planar.push(pick);
    }
    say_waiting(app, &title);
}

fn defer_pending(app: &mut CadApp, p: &mut Pending, hit: Option<Hit>, px: Option<DVec2>) -> bool {
    let selector = p.selector();
    match selector.takes {
        Takes::Plane => return false,
        Takes::Profiles => {
            if let Some(px) = px
                && let Some((sketch, point)) = profile_under(app, px)
            {
                let profile = app
                    .session
                    .document
                    .solved_sketch(sketch)
                    .and_then(|s| s.profiles.iter().find(|pr| pr.contains(point)).cloned());
                let picks = &mut app.shift_picks;
                if picks.profiles.first().is_some_and(|(s, _)| *s != sketch) {
                    p.error = Some("Pick the profiles of one sketch".into());
                    return true;
                }
                let known =
                    profile.is_some_and(|pr| picks.profiles.iter().any(|(_, q)| pr.contains(*q)));
                if !known {
                    picks.profiles.push((sketch, point));
                }
            } else if let Some(h) = hit
                && let Some(body) = hit_body(app, &h, false)
                && let Some(f) = h.face.and_then(|f| body.faces.get(f))
            {
                if !matches!(f.surface, cad_geom::Surface::Plane(_)) {
                    p.error = Some("Extrude takes planar faces; that face is curved".into());
                    return true;
                }
                let pick = (h.body, f.name);
                if !app.shift_picks.planar.contains(&pick) {
                    app.shift_picks.planar.push(pick);
                }
            } else {
                return true;
            }
        }
        takes => {
            let Some(h) = hit else {
                return true;
            };
            let Some(body) = hit_body(app, &h, false) else {
                return true;
            };
            let (names, face) = match picked_names(&body, &h, takes) {
                Ok(x) => x,
                Err(why) => {
                    p.error = Some(why.into());
                    return true;
                }
            };
            let picks = &mut app.shift_picks;
            if picks.body.is_some_and(|b| b != h.body) {
                p.error = Some(format!("{} of one body at a time", selector.takes.noun()));
                return true;
            }
            if takes == Takes::FaceOrEdge && !picks.names.is_empty() && picks.faces != face {
                p.error = Some("Press Pull takes faces or edges, not both at once".into());
                return true;
            }
            picks.body = Some(h.body);
            picks.faces = face;
            for n in names {
                if !picks.names.contains(&n) {
                    picks.names.push(n);
                }
            }
        }
    }
    p.error = None;
    say_waiting(app, p.title);
    true
}

/// Applies the picks dialog `d` took while Shift was held, as one change
/// (one preview, one undo step), and forgets them: a feature dialog's field
/// or profiles take them all, a pending dialog runs its command with all of
/// them and becomes the feature's dialog. Picks of another dialog are
/// dropped.
pub fn apply(app: &mut CadApp, d: &mut Dialog) {
    if app.shift_picks.owner.is_none() {
        return;
    }
    let picks = std::mem::take(&mut app.shift_picks);
    if picks.is_empty() || owner_of(d) != picks.owner {
        return;
    }
    match d {
        Dialog::Pending(p) => {
            if let Some(next) = apply_pending(app, p, &picks) {
                *d = next;
            }
        }
        Dialog::FeatureEdit {
            id,
            selectors,
            active: Some(i),
            awaiting_profiles,
            error,
            cleared,
            ..
        } => {
            let s = selectors[*i];
            // The field waits when it was emptied (`cleared`); filled again,
            // the feature comes back once no other field waits.
            let was = *awaiting_profiles && (cleared.is_empty() || cleared.contains(&s.key));
            let mut waiting = was;
            *error = apply_field(app, *id, s, &mut waiting, &picks);
            if was && !waiting {
                cleared.retain(|k| *k != s.key);
                if cleared.is_empty() {
                    *awaiting_profiles = false;
                } else {
                    let depth = app.session.document.undo_depth();
                    let _ = app.run("feature.suppress", json!({"id": id.0, "suppressed": true}));
                    app.session.document.collapse_undo(depth);
                }
            }
        }
        Dialog::FeatureEdit {
            id,
            undo_depth,
            created,
            awaiting_profiles,
            ..
        } => {
            let (id, depth, created) = (*id, *undo_depth, *created);
            if let Some(next) = apply_profiles(app, id, depth, created, awaiting_profiles, &picks) {
                *d = next;
            }
        }
        _ => {}
    }
    // What the hover picks on may have changed (a feature made, a preview
    // moved): pick again on the next frame even if the pointer stays.
    app.last_pick_pos = None;
}

fn apply_field(
    app: &mut CadApp,
    id: FeatureId,
    s: Selector,
    waiting: &mut bool,
    picks: &ShiftPicks,
) -> Option<String> {
    let body = picks.body?;
    let was = held(app, id, s, *waiting);
    if was.body.is_some_and(|b| b != body) && !was.names.is_empty() {
        return None;
    }
    let mut list = was.names.clone();
    for n in &picks.names {
        if !list.contains(n) {
            list.push(*n);
        }
    }
    if list == was.names && !*waiting {
        // Shift only adds: everything picked was held already.
        return None;
    }
    let refs: Vec<String> = list.iter().map(|n| reference(body, *n)).collect();
    let depth = app.session.document.undo_depth();
    let r = app.run(
        "feature.edit",
        json!({"id": id.0, "changes": { s.key: refs }}),
    );
    if r.is_ok() && *waiting {
        let _ = app.run("feature.suppress", json!({"id": id.0, "suppressed": false}));
        *waiting = false;
    }
    app.session.document.collapse_undo(depth);
    if r.is_ok() {
        let text = field_text(app, id, s, *waiting);
        app.status = format!("{}: {}", title_of(app, id), text.to_lowercase());
    }
    r.err().map(|e| e.to_string())
}

fn apply_profiles(
    app: &mut CadApp,
    id: FeatureId,
    depth: usize,
    created: bool,
    waiting: &mut bool,
    picks: &ShiftPicks,
) -> Option<Dialog> {
    let held = held_profiles(app, id, *waiting)?;
    let points: Vec<Vec2> = picks
        .profiles
        .iter()
        .filter(|(s, _)| *s == held.sketch)
        .map(|(_, p)| *p)
        .collect();
    let refs = |faces: &[(BodyId, TopoName)]| -> Vec<String> {
        faces.iter().map(|(b, n)| reference(*b, *n)).collect()
    };
    if let Some(distance) = &held.extrude
        && *waiting
        && created
        && points.is_empty()
        && !picks.planar.is_empty()
    {
        // Nothing picked before and only faces now: start over as an
        // extrude of the faces, as a plain click on a face does
        // (`extrude_face_click`).
        app.session.document.rollback_to(depth);
        app.session.regenerate();
        let before = app.session.document.features().len();
        let r = app.run(
            "model.extrude",
            json!({"faces": refs(&picks.planar), "distance": distance}),
        );
        let new = crate::dialogs::added_feature(app, &r, before)?;
        return Some(Dialog::feature_edit(
            &app.session,
            FeatureId(new as u32),
            true,
        ));
    }
    if points.is_empty() && picks.planar.is_empty() {
        return None;
    }
    // "All" (a live feature listing none) gives way to the picked ones; a
    // waiting feature holds none.
    let mut list = held.points.clone();
    list.extend(points);
    let pts: Vec<[f64; 2]> = list.iter().map(|p| [p.x, p.y]).collect();
    let mut changes = json!({ "profiles": pts });
    if !picks.planar.is_empty() {
        let mut faces = held.faces.clone();
        for f in &picks.planar {
            if !faces.contains(f) {
                faces.push(*f);
            }
        }
        changes["faces"] = json!(refs(&faces));
    }
    let undo = app.session.document.undo_depth();
    let r = app.run("feature.edit", json!({"id": id.0, "changes": changes}));
    if r.is_ok() && *waiting {
        let _ = app.run("feature.suppress", json!({"id": id.0, "suppressed": false}));
        *waiting = false;
    }
    // One change, one undo step.
    app.session.document.collapse_undo(undo);
    None
}

fn apply_pending(app: &mut CadApp, p: &mut Pending, picks: &ShiftPicks) -> Option<Dialog> {
    use crate::tool_dialog::Item;
    let i = p.active?;
    let f = p.inputs.get_mut(i)?;
    let mut add = |it: Item| {
        if !f.held.contains(&it) {
            f.held.push(it);
        }
    };
    match f.input.takes {
        Takes::Profiles => {
            if let Some((sketch, _)) = picks.profiles.first() {
                for (s, q) in picks.profiles.iter().filter(|(s, _)| s == sketch) {
                    add(Item::Profile(*s, *q));
                }
            }
            for (b, n) in &picks.planar {
                add(Item::Face(*b, *n));
            }
        }
        takes => {
            let body = picks.body?;
            // A face in Fillet's Edges field stood for its edges: the names
            // are edges then.
            let faces = match takes {
                Takes::Faces => true,
                Takes::FaceOrEdge => picks.faces,
                _ => false,
            };
            for n in &picks.names {
                add(if faces {
                    Item::Face(body, *n)
                } else {
                    Item::Edge(body, *n)
                });
            }
        }
    }
    if p.run != crate::tool_dialog::Run::Preview || !crate::tool_dialog::complete(p) {
        app.status = crate::tool_dialog::pending_status(p);
        return None;
    }
    crate::tool_dialog::run(app, p)
}

//! The study window's selection fields (the selection inputs, as the
//! feature dialogs have them, `crate::selector`): each shows what it holds
//! ("Select", "2 bodies", "1 face") with a colour swatch of how the canvas
//! draws it, and the active one takes the clicks in the viewport. A click
//! adds what it hits and a click on something held removes it; Shift only
//! adds, Ctrl toggles. Body fields (Preserve, Obstacle) take the body under
//! the pointer, whatever part of it is clicked; face fields (Fixed, a
//! load's faces) take the face; a load's direction field takes a planar
//! face or a straight edge. While a field is active the canvas selection
//! stands aside and Esc ends the picking.

use super::{Along, FaceSet, SimDialog, Study};
use crate::app::CadApp;
use crate::pick::Hit;
use cad_api::{body_id_to_string, name_to_string};
use cad_brep::TopoName;
use cad_doc::BodyId;
use cad_math::DVec2;
use egui::Color32;
use serde_json::json;

/// A selection field of the study window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// Preserve Geometry (bodies).
    Preserves,
    /// Obstacle Geometry (bodies).
    Obstacles,
    /// Fixed constraint faces.
    Fixed,
    /// The faces of load set `i` (a force, or a temperature).
    Load(usize),
    /// The direction reference of load `i` (a planar face or a straight
    /// edge).
    Direction(usize),
    /// The faces of heat input `i` (thermal).
    Heat(usize),
    /// The faces of convection `i` (thermal).
    Convection(usize),
}

/// What a field takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    /// Whole bodies.
    Bodies,
    /// Faces.
    Faces,
    /// One planar face or straight edge.
    Direction,
}

impl Slot {
    /// What it takes.
    pub fn takes(self) -> Takes {
        match self {
            Slot::Preserves | Slot::Obstacles => Takes::Bodies,
            Slot::Direction(_) => Takes::Direction,
            _ => Takes::Faces,
        }
    }

    /// Its name in messages ("Preserve Geometry", "Load 2").
    pub fn label(self, study: Study) -> String {
        match self {
            Slot::Preserves => "Preserve Geometry".into(),
            Slot::Obstacles => "Obstacle Geometry".into(),
            Slot::Fixed => "Fixed".into(),
            Slot::Load(i) if study == Study::Thermal => format!("Temperature {}", i + 1),
            Slot::Load(i) => format!("Load {}", i + 1),
            Slot::Direction(i) => format!("Load {} direction", i + 1),
            Slot::Heat(i) => format!("Heat {}", i + 1),
            Slot::Convection(i) => format!("Convection {}", i + 1),
        }
    }

    /// What to pick, for the status bar.
    pub fn ask(self) -> &'static str {
        match self {
            Slot::Preserves => {
                "click the bodies to keep (bolt pads, bosses): the design connects them"
            }
            Slot::Obstacles => "click the bodies where material must not go",
            Slot::Fixed => "click the faces held fixed",
            Slot::Load(_) | Slot::Heat(_) | Slot::Convection(_) => "click the faces it acts on",
            Slot::Direction(_) => "click a planar face (its normal) or a straight edge",
        }
    }

    /// The colour the canvas draws what it holds in (preserve
    /// green, obstacle red; loads blue arrows, fixed padlocks).
    pub fn color(self) -> Color32 {
        let c = match self {
            Slot::Preserves => super::canvas::PRESERVE,
            Slot::Obstacles => super::canvas::OBSTACLE,
            Slot::Fixed => super::canvas::FIXED,
            Slot::Load(_) | Slot::Direction(_) => super::canvas::LOAD,
            Slot::Heat(_) => super::canvas::HEAT,
            Slot::Convection(_) => super::canvas::CONVECTION,
        };
        Color32::from_rgb(
            (c[0] * 255.0) as u8,
            (c[1] * 255.0) as u8,
            (c[2] * 255.0) as u8,
        )
    }

    /// A key for the test marks.
    pub fn key(self) -> (&'static str, usize) {
        match self {
            Slot::Preserves => ("preserves", 0),
            Slot::Obstacles => ("obstacles", 0),
            Slot::Fixed => ("fixed", 0),
            Slot::Load(i) => ("load", i),
            Slot::Direction(i) => ("direction", i),
            Slot::Heat(i) => ("heat", i),
            Slot::Convection(i) => ("convection", i),
        }
    }
}

/// 'body/name' of a face or an edge.
pub fn reference(body: BodyId, name: TopoName) -> String {
    format!("{}/{}", body_id_to_string(body), name_to_string(name))
}

/// The body and name of a 'body/name' reference.
pub fn parse_ref(r: &str) -> Option<(BodyId, TopoName)> {
    let (b, n) = r.split_once('/')?;
    let body = cad_api::parse_body_id(&json!(b)).ok()?;
    let name = cad_api::parse_name(&json!(n)).ok()?;
    Some((body, name))
}

/// The body a 'body/name' reference is on.
pub fn ref_body(r: &str) -> Option<BodyId> {
    parse_ref(r).map(|(b, _)| b)
}

/// The face list a slot holds (the body fields hold body ids).
fn list_mut(d: &mut SimDialog, slot: Slot) -> Option<&mut Vec<String>> {
    match slot {
        Slot::Preserves => Some(&mut d.preserves),
        Slot::Obstacles => Some(&mut d.obstacles),
        Slot::Fixed => Some(&mut d.fixed),
        Slot::Load(i) => d.loads.get_mut(i).map(|s| &mut s.faces),
        Slot::Heat(i) => d.heat.get_mut(i).map(|s| &mut s.faces),
        Slot::Convection(i) => d.convection.get_mut(i).map(|s| &mut s.faces),
        Slot::Direction(_) => None,
    }
}

/// What a slot holds, as the window lists it.
pub fn held(d: &SimDialog, slot: Slot) -> Vec<String> {
    let set = |v: &Vec<FaceSet>, i: usize| v.get(i).map(|s| s.faces.clone()).unwrap_or_default();
    match slot {
        Slot::Preserves => d.preserves.clone(),
        Slot::Obstacles => d.obstacles.clone(),
        Slot::Fixed => d.fixed.clone(),
        Slot::Load(i) => set(&d.loads, i),
        Slot::Heat(i) => set(&d.heat, i),
        Slot::Convection(i) => set(&d.convection, i),
        Slot::Direction(i) => match d.loads.get(i).map(|l| &l.along) {
            Some(Along::Reference(Some(r))) => vec![r.clone()],
            _ => Vec::new(),
        },
    }
}

/// "Select", "1 body", "3 faces", "face" / "edge" for a direction.
pub fn text(app: &CadApp, d: &SimDialog, slot: Slot) -> String {
    let held = held(d, slot);
    let n = held.len();
    if n == 0 {
        return "Select".into();
    }
    match slot.takes() {
        Takes::Bodies if n == 1 => cad_api::parse_body_id(&json!(held[0]))
            .ok()
            .filter(|b| app.session.document.body(*b).is_some())
            .map_or("1 body".into(), |b| app.session.body_name(b)),
        Takes::Bodies => format!("{n} bodies"),
        Takes::Faces if n == 1 => "1 face".into(),
        Takes::Faces => format!("{n} faces"),
        Takes::Direction => {
            let edge = parse_ref(&held[0]).and_then(|(b, name)| {
                let body = app.session.document.body(b)?;
                Some(body.edge_by_name(name).is_some())
            });
            if edge == Some(true) {
                "edge".into()
            } else {
                "face".into()
            }
        }
    }
}

/// What a click on a field row did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowClick {
    /// The field was clicked: it becomes the active one.
    pub activate: bool,
    /// Its × was clicked: it is emptied.
    pub clear: bool,
}

/// A field row inside the window's grid: the swatch and label, the field
/// (highlighted while it takes the clicks) and its × when it holds
/// something.
pub fn row(
    ui: &mut egui::Ui,
    app: &CadApp,
    d: &SimDialog,
    slot: Slot,
    label: &str,
    tip: &str,
) -> RowClick {
    let mut out = RowClick::default();
    let active = d.active == Some(slot);
    let text = text(app, d, slot);
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 2.0, slot.color());
        ui.label(label);
    });
    ui.horizontal(|ui| {
        let txt = if active {
            egui::RichText::new(&text).strong()
        } else {
            egui::RichText::new(&text)
        };
        let r = ui.selectable_label(active, txt).on_hover_text(tip);
        crate::ui::mark(ui, ("sim_field", slot.key()), r.rect);
        if r.clicked() {
            out.activate = true;
        }
        if text != "Select" {
            let x = ui
                .small_button("×")
                .on_hover_text(format!("Clear {}", label.to_lowercase()));
            crate::ui::mark(ui, ("sim_clear", slot.key()), x.rect);
            if x.clicked() {
                out.clear = true;
            }
        }
    });
    ui.end_row();
    out
}

/// Applies a row click: makes the field active (and says what it wants)
/// or empties it.
pub fn apply_row(app: &mut CadApp, d: &mut SimDialog, slot: Slot, c: RowClick) {
    if c.clear {
        clear(d, slot);
        d.active = Some(slot);
    } else if c.activate {
        d.active = Some(slot);
    } else {
        return;
    }
    app.status = format!("{}: {}", slot.label(d.study), slot.ask());
}

/// Empties a field.
pub fn clear(d: &mut SimDialog, slot: Slot) {
    if let Slot::Direction(i) = slot {
        if let Some(l) = d.loads.get_mut(i) {
            l.along = Along::Reference(None);
        }
    } else if let Some(list) = list_mut(d, slot) {
        list.clear();
    }
}

/// The active field, when it takes the viewport's clicks (no other dialog
/// is open and no study is running).
pub fn active(app: &CadApp) -> Option<Slot> {
    let d = app.sim_dialog.as_ref()?;
    if app.dialog.is_some() || d.job.is_some() {
        return None;
    }
    d.active
}

/// The hover while a field is active: what a click would take (the whole
/// body for a body field, a face for a face field, a face or an edge for a
/// direction). `None` when no field is active: the canvas picks as usual.
pub fn hover(app: &mut CadApp, px: DVec2, edge_px: f64) -> Option<Option<Hit>> {
    let slot = active(app)?;
    let doc = &app.session.document;
    let hidden = |b: BodyId| doc.is_body_hidden(b);
    let edges = slot.takes() == Takes::Direction;
    let hit = crate::pick::pick(
        &app.scene,
        &app.camera,
        px,
        &hidden,
        if edges { edge_px } else { 0.0 },
    );
    Some(hit.map(|mut h| {
        match slot.takes() {
            Takes::Bodies => {
                h.face = None;
                h.edge = None;
            }
            Takes::Faces => h.edge = None,
            Takes::Direction => {
                if h.edge.is_some() {
                    h.face = None;
                }
            }
        }
        h
    }))
}

/// How a click changes a list: add what it hits, remove it when held (a
/// plain click and Ctrl+click toggle); Shift only adds.
fn toggle(list: &mut Vec<String>, item: String, shift: bool) -> bool {
    if let Some(i) = list.iter().position(|x| *x == item) {
        if !shift {
            list.remove(i);
        }
        false
    } else {
        list.push(item);
        true
    }
}

/// A click in the viewport while field `slot` is active. Says in the
/// status bar what happened or why nothing did.
pub fn click(app: &mut CadApp, hit: Option<Hit>, shift: bool) {
    let Some(slot) = active(app) else {
        return;
    };
    let Some(mut d) = app.sim_dialog.take() else {
        return;
    };
    let label = slot.label(d.study);
    let msg = click_into(app, &mut d, slot, hit, shift);
    app.status = format!("{label}: {msg}");
    app.sim_dialog = Some(d);
    app.session.revision += 1;
}

fn click_into(
    app: &CadApp,
    d: &mut SimDialog,
    slot: Slot,
    hit: Option<Hit>,
    shift: bool,
) -> String {
    let Some(h) = hit else {
        return slot.ask().into();
    };
    let doc = &app.session.document;
    let Some(body) = doc.body(h.body) else {
        return slot.ask().into();
    };
    let body_name = app.session.body_name(h.body);
    match slot.takes() {
        Takes::Bodies => {
            if body.is_sheet() {
                return format!("{body_name} is a surface: pick closed bodies");
            }
            let id = body_id_to_string(h.body);
            // A body is a preserve or an obstacle, not both.
            let other = if slot == Slot::Preserves {
                &mut d.obstacles
            } else {
                &mut d.preserves
            };
            let moved = other.iter().position(|b| *b == id).map(|i| other.remove(i));
            let list = list_mut(d, slot).expect("a body field");
            let added = toggle(list, id, shift);
            let n = list.len();
            let what = if added { "added" } else { "removed" };
            let moved = if moved.is_some() {
                format!(
                    " (no longer {})",
                    if slot == Slot::Preserves {
                        "an obstacle"
                    } else {
                        "a preserve"
                    }
                )
            } else {
                String::new()
            };
            format!(
                "{body_name} {what}{moved}; {n} bod{}",
                if n == 1 { "y" } else { "ies" }
            )
        }
        Takes::Faces => {
            let Some(name) = h.face.and_then(|f| body.faces.get(f)).map(|f| f.name) else {
                return "pick a face".into();
            };
            let r = reference(h.body, name);
            if d.study == Study::Generative && !d.preserves.contains(&body_id_to_string(h.body)) {
                return format!(
                    "{body_name} is not preserve geometry: constraints and loads go on the \
                     preserves (add it to Preserve Geometry first)"
                );
            }
            if d.study != Study::Generative
                && let Some(b) = study_body(d)
                && b != h.body
            {
                return format!(
                    "the study is on {}: pick faces of that body",
                    app.session.body_name(b)
                );
            }
            // A face takes a constraint or a load, not both.
            let mechanical = matches!(slot, Slot::Fixed | Slot::Load(_))
                && matches!(
                    d.study,
                    Study::Static | Study::Shape | Study::Generative | Study::Modal
                );
            if mechanical {
                if slot != Slot::Fixed && d.fixed.contains(&r) {
                    return "that face is fixed: a face takes a constraint or a load, not both"
                        .into();
                }
                if slot == Slot::Fixed && d.loads.iter().any(|l| l.faces.contains(&r)) {
                    return "that face is loaded: a face takes a constraint or a load, not both"
                        .into();
                }
            }
            let list = list_mut(d, slot).expect("a face field");
            let added = toggle(list, r, shift);
            let n = list.len();
            format!(
                "face {}; {n} face{}",
                if added { "added" } else { "removed" },
                if n == 1 { "" } else { "s" }
            )
        }
        Takes::Direction => {
            let Slot::Direction(i) = slot else {
                return String::new();
            };
            let picked = if let Some(e) = h.edge.and_then(|e| body.edges.get(e)) {
                if !matches!(e.curve, cad_geom::Curve3::Line(_)) {
                    return "pick a straight edge or a planar face".into();
                }
                Some(reference(h.body, e.name))
            } else if let Some(f) = h.face.and_then(|f| body.faces.get(f)) {
                if f.surface.as_plane().is_none() {
                    return "pick a planar face (its normal) or a straight edge".into();
                }
                Some(reference(h.body, f.name))
            } else {
                None
            };
            let Some(r) = picked else {
                return slot.ask().into();
            };
            if let Some(l) = d.loads.get_mut(i) {
                l.along = Along::Reference(Some(r));
            }
            // One pick fills it: back to the load's faces.
            d.active = None;
            "direction set (Flip reverses it)".into()
        }
    }
}

/// The body a non-generative study's faces are on (the first picked).
pub fn study_body(d: &SimDialog) -> Option<BodyId> {
    d.fixed
        .iter()
        .chain(d.loads.iter().flat_map(|l| l.faces.iter()))
        .chain(d.heat.iter().flat_map(|l| l.faces.iter()))
        .chain(d.convection.iter().flat_map(|l| l.faces.iter()))
        .find_map(|r| ref_body(r))
}

/// Esc while a field is active ends the picking (the window stays).
pub fn escape(app: &mut CadApp) -> bool {
    if active(app).is_none() {
        return false;
    }
    if let Some(d) = &mut app.sim_dialog {
        d.active = None;
    }
    app.reset_status();
    true
}

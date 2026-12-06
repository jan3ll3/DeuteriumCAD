//! The visibility model in the desktop application: the light bulbs of
//! the browser, the origin's per-item visibility, and Show / Hide of the
//! selection (the `V` key and the context menus).
//!
//! What is hidden lives in the document (bodies, sketches and construction
//! planes: `body.visibility`, `sketch.visibility`, `feature.visibility`) and
//! is saved with it. The origin planes and axes are user interface state kept
//! with the window layout ([`OriginVisibility`]); they are not part of the
//! model. A hidden sketch is not drawn and not snapped to, except while it is
//! the sketch being edited.

use crate::app::CadApp;
use crate::icons::{self, Icon};
use cad_api::body_id_to_string;
use cad_doc::{BodyId, Document, FeatureId, FeatureKind};
use egui::{Color32, Rect, Sense, vec2};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// The state of a light bulb: of one item, or of a folder of items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bulb {
    /// Lit: the item is shown (every item of the folder is).
    On,
    /// Off: the item is hidden (every item of the folder is, or it is empty).
    Off,
    /// Dimmed: some items of the folder are shown and some are hidden.
    Mixed,
}

impl Bulb {
    /// The bulb of one item.
    pub fn shown(shown: bool) -> Self {
        if shown { Bulb::On } else { Bulb::Off }
    }

    /// The bulb of a folder whose items are shown or hidden as listed.
    pub fn of_items(shown: impl IntoIterator<Item = bool>) -> Self {
        let (mut on, mut off) = (0usize, 0usize);
        for s in shown {
            if s {
                on += 1;
            } else {
                off += 1;
            }
        }
        match (on, off) {
            (0, _) => Bulb::Off,
            (_, 0) => Bulb::On,
            _ => Bulb::Mixed,
        }
    }

    /// What a click does: shows everything, unless everything is shown
    /// already, which hides it all.
    pub fn click_shows(self) -> bool {
        self != Bulb::On
    }
}

/// The origin planes, in the order of [`OriginVisibility::planes`] (the
/// third is the `ZX` plane of the command layer).
pub const ORIGIN_PLANES: [&str; 3] = ["XY", "YZ", "XZ"];
/// The origin axes, in the order of [`OriginVisibility::axes`].
pub const ORIGIN_AXES: [&str; 3] = ["X", "Y", "Z"];

/// Which items of the origin folder the viewport shows. It is user
/// interface state, remembered with the window layout rather than saved in
/// the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OriginVisibility {
    /// The XY, YZ and XZ planes.
    pub planes: [bool; 3],
    /// The X, Y and Z axes.
    pub axes: [bool; 3],
}

impl Default for OriginVisibility {
    fn default() -> Self {
        Self {
            planes: [true; 3],
            axes: [true; 3],
        }
    }
}

impl OriginVisibility {
    /// The bulb of the Origin folder.
    pub fn bulb(&self) -> Bulb {
        Bulb::of_items(self.planes.iter().chain(&self.axes).copied())
    }

    /// Shows or hides every item.
    pub fn set_all(&mut self, shown: bool) {
        self.planes = [shown; 3];
        self.axes = [shown; 3];
    }

    /// What a click on the folder's bulb does: shows all, or hides all if
    /// all are shown.
    pub fn toggle_all(&mut self) {
        let show = self.bulb().click_shows();
        self.set_all(show);
    }
}

/// Edge of a bulb button in points.
const BULB_BUTTON: f32 = 18.0;
/// Edge of the bulb drawn in it.
const BULB_ICON: f32 = 15.0;
/// Colour of a lit bulb.
const LIT: Color32 = Color32::from_rgb(255, 208, 84);

/// A light bulb button for the browser. The caller reacts to
/// [`egui::Response::clicked`]; a disabled bulb (the sketch being edited,
/// an empty folder) only shows its state.
pub fn bulb_button(ui: &mut egui::Ui, bulb: Bulb, enabled: bool) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(BULB_BUTTON, BULB_BUTTON), sense);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Checkbox,
            enabled,
            bulb == Bulb::On,
            "Visible",
        )
    });
    if ui.is_rect_visible(rect) {
        let hovered = enabled && response.hovered();
        if hovered {
            ui.painter()
                .rect_filled(rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
        }
        let (icon, color) = match bulb {
            Bulb::On => (Icon::Bulb, LIT),
            Bulb::Mixed => (Icon::Bulb, LIT.gamma_multiply(0.5)),
            Bulb::Off => (
                Icon::BulbOff,
                Color32::from_gray(if hovered { 170 } else { 120 }),
            ),
        };
        let color = if enabled {
            color
        } else {
            color.gamma_multiply(0.6)
        };
        let icon_rect = Rect::from_center_size(rect.center(), vec2(BULB_ICON, BULB_ICON));
        icons::paint(ui.painter(), icon_rect, icon, color);
    }
    response
}

/// What the selection can show or hide: bodies, and the features that have a
/// light bulb (sketches, construction planes).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Targets {
    /// Bodies.
    pub bodies: Vec<BodyId>,
    /// Sketches and construction planes.
    pub features: Vec<FeatureId>,
}

impl Targets {
    /// Is there nothing to show or hide?
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty() && self.features.is_empty()
    }

    /// Is any of them shown now?
    pub fn any_shown(&self, doc: &Document) -> bool {
        self.bodies.iter().any(|b| !doc.is_body_hidden(*b))
            || self.features.iter().any(|f| !doc.is_feature_hidden(*f))
    }

    /// Number of items.
    pub fn len(&self) -> usize {
        self.bodies.len() + self.features.len()
    }
}

impl CadApp {
    /// What the selection can show or hide: the selected bodies and the
    /// bodies of the selected faces and edges (a click selects a face, and
    /// `V` then hides its body), the selected sketches and planes.
    pub fn visibility_targets(&self) -> Targets {
        let doc = &self.session.document;
        Targets {
            bodies: self
                .session
                .selection
                .bodies_or_owners()
                .into_iter()
                .filter(|b| doc.body(*b).is_some())
                .collect(),
            features: self
                .session
                .selection
                .features
                .iter()
                .copied()
                .filter(|f| doc.feature(*f).is_some_and(|f| f.has_visibility()))
                .collect(),
        }
    }

    /// Shows or hides a sketch or construction plane through its command.
    pub fn set_feature_visible(&mut self, id: FeatureId, visible: bool) {
        let sketch = self
            .session
            .document
            .feature(id)
            .is_some_and(|f| matches!(f.kind, FeatureKind::Sketch(_)));
        let _ = if sketch {
            self.run(
                "sketch.visibility",
                json!({"sketch": id.0, "visible": visible}),
            )
        } else {
            self.run(
                "feature.visibility",
                json!({"id": id.0, "visible": visible}),
            )
        };
    }

    /// Shows or hides a body through its command.
    pub fn set_body_visible(&mut self, id: BodyId, visible: bool) {
        let _ = self.run(
            "body.visibility",
            json!({"body": body_id_to_string(id), "visible": visible}),
        );
    }

    /// Shows or hides every one of `targets`.
    pub fn set_visibility(&mut self, targets: &Targets, visible: bool) {
        for b in &targets.bodies {
            self.set_body_visible(*b, visible);
        }
        for f in &targets.features {
            self.set_feature_visible(*f, visible);
        }
        let what = match (targets.bodies.as_slice(), targets.features.as_slice()) {
            ([b], []) => self.session.body_name(*b),
            ([], [f]) => self
                .session
                .document
                .feature(*f)
                .map(|f| f.name.clone())
                .unwrap_or_default(),
            _ => format!("{} items", targets.len()),
        };
        self.status = format!("{} {what}", if visible { "Showed" } else { "Hid" });
    }

    /// Hide / Show (`V`): hides the selected bodies, sketches and
    /// construction planes, or shows them all if none is shown.
    pub fn toggle_selection_visibility(&mut self) {
        let targets = self.visibility_targets();
        if targets.is_empty() {
            self.status = "Select bodies, sketches or construction planes to show or hide".into();
            return;
        }
        let hide = targets.any_shown(&self.session.document);
        self.set_visibility(&targets, !hide);
    }

    /// Ids of the sketches, in timeline order.
    pub fn sketch_ids(&self) -> Vec<FeatureId> {
        self.feature_ids(|k| matches!(k, FeatureKind::Sketch(_)))
    }

    /// Ids of the construction planes, axes and points, in timeline order.
    pub fn construction_ids(&self) -> Vec<FeatureId> {
        self.feature_ids(|k| {
            matches!(
                k,
                FeatureKind::Plane(_) | FeatureKind::Axis(_) | FeatureKind::Point(_)
            )
        })
    }

    fn feature_ids(&self, of_kind: impl Fn(&FeatureKind) -> bool) -> Vec<FeatureId> {
        self.session
            .document
            .features()
            .iter()
            .filter(|f| of_kind(&f.kind))
            .map(|f| f.id)
            .collect()
    }

    /// Shows or hides every body.
    pub fn set_all_bodies_visible(&mut self, visible: bool) {
        let bodies: Vec<BodyId> = self.session.document.bodies().keys().copied().collect();
        for b in bodies {
            self.set_body_visible(b, visible);
        }
    }

    /// Shows or hides every sketch ("Show all sketches", "Hide all
    /// sketches").
    pub fn set_all_sketches_visible(&mut self, visible: bool) {
        for id in self.sketch_ids() {
            self.set_feature_visible(id, visible);
        }
    }

    /// Shows or hides every construction plane.
    pub fn set_all_construction_visible(&mut self, visible: bool) {
        for id in self.construction_ids() {
            self.set_feature_visible(id, visible);
        }
    }

    /// Is the sketch drawn? Not when its light bulb is off, unless it is the
    /// sketch being edited, which is always shown.
    pub fn sketch_is_shown(&self, id: FeatureId) -> bool {
        self.session.active_sketch == Some(id) || !self.session.document.is_feature_hidden(id)
    }
}

#[cfg(test)]
mod tests;

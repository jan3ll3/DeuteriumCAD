//! The Text tool and dialog (Create > Text): the dialog opens with
//! the tool; with Type Text two clicks on the canvas give the frame's
//! opposite corners, with Text On Path a click picks the curve. The text is
//! previewed as it is typed; OK runs `sketch.text` (or `sketch.text_edit`
//! when an existing text is edited). Edit Text and Explode Text are in the
//! right-click menu of a text's frame or path, and a double-click on a
//! frame line edits its text.

use super::menu::{MenuAction, MenuEntry};
use super::{Frame, Rect, SketchTool, colors, to_screen};
use crate::app::CadApp;
use cad_geom::TessTol;
use cad_math::Vec2;
use cad_sketch::text::{HAlign, SketchText, TextFont, TextId, TextPlacement, VAlign};
use cad_sketch::{EntityId, Sketch};
use egui::{Pos2, RichText, Stroke};
use serde_json::{Value, json};

/// The Text dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct TextDialog {
    /// Text On Path (else Text in a frame).
    pub on_path: bool,
    /// The text.
    pub content: String,
    /// Font.
    pub font: TextFont,
    /// Height as typed (millimetres or an expression).
    pub height: String,
    /// The height was typed (not taken from the frame).
    pub height_edited: bool,
    /// Character spacing, %.
    pub spacing: f64,
    /// Italic.
    pub italic: bool,
    /// Bold.
    pub bold: bool,
    /// Flips.
    pub flip_h: bool,
    /// Flips.
    pub flip_v: bool,
    /// Alignment.
    pub align: HAlign,
    /// Vertical alignment (frame).
    pub valign: VAlign,
    /// Above the path (else below).
    pub above: bool,
    /// Fit to Path.
    pub fit: bool,
    /// Frame corners clicked so far.
    pub corners: Vec<Vec2>,
    /// The path picked.
    pub path: Option<EntityId>,
    /// The text being edited (its frame or path stays).
    pub editing: Option<TextId>,
}

impl Default for TextDialog {
    fn default() -> Self {
        Self {
            on_path: false,
            content: String::new(),
            font: TextFont::Sans,
            height: "5".into(),
            height_edited: false,
            spacing: 0.0,
            italic: false,
            bold: false,
            flip_h: false,
            flip_v: false,
            align: HAlign::Left,
            valign: VAlign::Top,
            above: true,
            fit: false,
            corners: Vec::new(),
            path: None,
            editing: None,
        }
    }
}

impl TextDialog {
    /// The dialog for editing text `id` of `sk`.
    fn editing(sk: &Sketch, id: TextId) -> Option<Self> {
        let t = sk.texts.get(&id)?;
        let mut d = Self {
            content: t.content.clone(),
            font: t.font.clone(),
            height: trim(t.height),
            height_edited: true,
            spacing: t.spacing,
            italic: t.italic,
            bold: t.bold,
            flip_h: t.flip_h,
            flip_v: t.flip_v,
            align: t.align,
            valign: t.valign,
            editing: Some(id),
            ..Self::default()
        };
        if let TextPlacement::Path { curve, above, fit } = &t.placement {
            d.on_path = true;
            d.path = Some(*curve);
            d.above = *above;
            d.fit = *fit;
        }
        Some(d)
    }

    /// The height typed, in millimetres, if it is a plain positive number.
    fn height_mm(&self) -> Option<f64> {
        let v: f64 = self
            .height
            .trim()
            .trim_end_matches("mm")
            .trim()
            .parse()
            .ok()?;
        (v > 0.0 && v.is_finite()).then_some(v)
    }

    /// Is everything there for OK?
    fn ready(&self) -> bool {
        !self.content.trim().is_empty()
            && !self.height.trim().is_empty()
            && (self.editing.is_some()
                || if self.on_path {
                    self.path.is_some()
                } else {
                    self.corners.len() == 2
                })
    }

    /// What to do next, for the dialog's hint.
    fn hint(&self) -> &'static str {
        if self.editing.is_some() {
            "Change the text and press OK"
        } else if self.on_path {
            if self.path.is_none() {
                "Click the curve the text follows"
            } else {
                "Type the text and press OK"
            }
        } else {
            match self.corners.len() {
                0 => "Click a corner of the text frame",
                1 => "Click the opposite corner",
                _ => "Type the text and press OK",
            }
        }
    }

    /// The style arguments shared by `sketch.text` and `sketch.text_edit`.
    fn style_args(&self) -> Value {
        let mut a = json!({
            "content": self.content,
            "font": self.font.name(),
            "spacing": self.spacing,
            "italic": self.italic,
            "bold": self.bold,
            "flip_h": self.flip_h,
            "flip_v": self.flip_v,
            "align": format!("{:?}", self.align).to_lowercase(),
            "valign": format!("{:?}", self.valign).to_lowercase(),
            "above": self.above,
            "fit": self.fit,
        });
        a["height"] = match self.height_mm() {
            Some(v) => json!(v),
            None => json!(self.height.trim()),
        };
        a
    }

    /// The text as it would be made, on a copy of `sk` (for the preview).
    fn preview(&self, sk: &Sketch, cursor: Option<Vec2>) -> Option<(Sketch, TextId)> {
        let mut sk = sk.clone();
        let height = self.height_mm().unwrap_or(5.0);
        let placement = if let Some(id) = self.editing {
            sk.texts.get(&id)?.placement.clone()
        } else if self.on_path {
            TextPlacement::Path {
                curve: self.path?,
                above: self.above,
                fit: self.fit,
            }
        } else {
            let (a, b) = match (self.corners.as_slice(), cursor) {
                ([a, b], _) => (*a, *b),
                ([a], Some(c)) => (*a, c),
                _ => return None,
            };
            if (a.x - b.x).abs() < 1e-6 || (a.y - b.y).abs() < 1e-6 {
                return None;
            }
            let (corners, lines) = sk.add_text_frame(a, b);
            TextPlacement::Frame { corners, lines }
        };
        let content = if self.content.trim().is_empty() {
            "Text".to_string()
        } else {
            self.content.clone()
        };
        let mut t = SketchText::new(content, height, placement);
        t.font = self.font.clone();
        t.spacing = self.spacing;
        t.italic = self.italic;
        t.bold = self.bold;
        t.flip_h = self.flip_h;
        t.flip_v = self.flip_v;
        t.align = self.align;
        t.valign = self.valign;
        let id = match self.editing {
            Some(id) => {
                sk.texts.insert(id, t);
                id
            }
            None => sk.add_text(t),
        };
        Some((sk, id))
    }
}

fn trim(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The text under the cursor: the last one (the one drawn on top) with a glyph
/// there, or an outline within a few pixels.
pub(super) fn text_under(app: &CadApp, frame: &Frame, uv: Vec2, ppp: f32) -> Option<TextId> {
    let solved = app
        .session
        .document
        .solved_sketch(app.session.active_sketch?)?;
    let margin = super::snap_radius_uv(app, frame, ppp) * 0.5;
    solved
        .sketch
        .texts
        .keys()
        .rev()
        .copied()
        .find(|t| solved.sketch.text_hit(*t, uv, margin))
}

/// Selects a text as one object (a click on a glyph): the text and the lines
/// of its frame, or the curve it follows. With Shift it is added to the
/// selection, with Ctrl added or, when it is selected already, removed.
pub(super) fn select_text(app: &mut CadApp, id: TextId, ctrl: bool, shift: bool) {
    let Some(refs) =
        app.sketch_ref()
            .and_then(|sk| sk.texts.get(&id))
            .map(|t| match &t.placement {
                TextPlacement::Frame { lines, .. } => lines.to_vec(),
                TextPlacement::Path { curve, .. } => vec![*curve],
            })
    else {
        return;
    };
    let selected = app.session.selected_texts().contains(&id);
    let sel = &mut app.session.selection;
    if ctrl && selected {
        sel.sketch_texts.retain(|t| *t != id);
        sel.sketch_entities.retain(|e| !refs.contains(e));
    } else {
        if !ctrl && !shift {
            sel.sketch_entities.clear();
            sel.sketch_constraints.clear();
            sel.sketch_texts.clear();
        }
        for r in refs {
            if !sel.sketch_entities.contains(&r) {
                sel.sketch_entities.push(r);
            }
        }
        if !sel.sketch_texts.contains(&id) {
            sel.sketch_texts.push(id);
        }
    }
    app.session.revision += 1;
}

/// The text the selection stands for: the one text that was picked as a unit,
/// else a text whose frame line or corner, or whose path, is the one selected
/// entity.
pub(super) fn selected_text(app: &CadApp) -> Option<TextId> {
    if let [one] = app.session.selected_texts().as_slice() {
        return Some(*one);
    }
    let [one] = app.session.selection.sketch_entities.as_slice() else {
        return None;
    };
    let sk = app.sketch_ref()?;
    sk.texts
        .iter()
        .find(|(_, t)| t.references().contains(one))
        .map(|(id, _)| *id)
}

/// Edit Text and Explode Text, for a selected text.
pub(super) fn menu_entries(app: &CadApp) -> Vec<MenuEntry> {
    if selected_text(app).is_none() {
        return Vec::new();
    }
    vec![
        MenuEntry::item("Edit Text", "", MenuAction::TextEdit),
        MenuEntry::item("Explode Text", "", MenuAction::TextExplode),
    ]
}

/// Runs Edit Text or Explode Text.
pub(super) fn apply(app: &mut CadApp, action: MenuAction) {
    let Some(id) = selected_text(app) else {
        return;
    };
    match action {
        MenuAction::TextEdit => edit(app, id),
        MenuAction::TextExplode => match app.run("sketch.text_explode", json!({"text": id.0})) {
            Ok(_) => {
                app.session.selection.sketch_entities.clear();
                app.session.revision += 1;
            }
            Err(e) => app.sketch.say(e.to_string()),
        },
        _ => {}
    }
}

/// Opens the Text dialog on text `id`.
pub(super) fn edit(app: &mut CadApp, id: TextId) {
    let Some(d) = app.sketch_ref().and_then(|sk| TextDialog::editing(sk, id)) else {
        return;
    };
    app.sketch.set_tool(SketchTool::Text);
    app.sketch.text = Some(d);
}

/// Canvas input while the Text tool runs: the frame corners or the path.
/// With the Select tool, a double-click on a text's frame or path edits it.
/// Returns whether the input was taken.
pub(super) fn interact(app: &mut CadApp, response: &egui::Response) -> bool {
    if app.sketch.tool == SketchTool::Select {
        if response.double_clicked() {
            let hit = match app.sketch.hover_entity.or(app.sketch.hover_point) {
                Some(h) => app.sketch_ref().and_then(|sk| {
                    sk.texts
                        .iter()
                        .find(|(_, t)| t.references().contains(&h))
                        .map(|(id, _)| *id)
                }),
                None => app.sketch.hover_text,
            };
            if let Some(id) = hit {
                edit(app, id);
                return true;
            }
        }
        return false;
    }
    if app.sketch.tool != SketchTool::Text {
        return false;
    }
    let hover_curve = app.sketch.hover_entity;
    let Some(d) = app.sketch.text.as_mut() else {
        return true;
    };
    if !response.clicked() || d.editing.is_some() {
        return true;
    }
    if d.on_path {
        match hover_curve {
            Some(c) => d.path = Some(c),
            None => app.sketch.say("Click a line, arc, circle or spline"),
        }
        return true;
    }
    let Some(uv) = app.sketch.hover_uv else {
        return true;
    };
    if d.corners.len() >= 2 {
        d.corners.clear();
    }
    if let Some(a) = d.corners.first()
        && ((a.x - uv.x).abs() < 1e-6 || (a.y - uv.y).abs() < 1e-6)
    {
        app.sketch.say("The frame needs a width and a height");
        return true;
    }
    d.corners.push(uv);
    if d.corners.len() == 2 && !d.height_edited {
        // A first height from the frame: most of it for one line.
        let h = (d.corners[0].y - d.corners[1].y).abs() * 0.6;
        d.height = trim(((h * 2.0).round() / 2.0).max(0.5));
    }
    true
}

/// Esc closes the dialog (the tool ends with it).
pub(super) fn escape(app: &mut CadApp) -> bool {
    if app.sketch.tool == SketchTool::Text && app.sketch.text.is_some() {
        app.sketch.text = None;
        app.sketch.set_tool(SketchTool::Select);
        return true;
    }
    false
}

fn ok(app: &mut CadApp, d: &TextDialog) -> bool {
    let mut args = d.style_args();
    let r = if let Some(id) = d.editing {
        args["text"] = json!(id.0);
        app.run("sketch.text_edit", args)
    } else {
        if d.on_path {
            args["path"] = json!(d.path.map(|p| p.0));
        } else {
            let (a, b) = (d.corners[0], d.corners[1]);
            args["corner"] = json!([a.x, a.y]);
            args["corner2"] = json!([b.x, b.y]);
        }
        app.run("sketch.text", args)
    };
    match r {
        Ok(_) => true,
        Err(e) => {
            app.sketch.say(e.to_string());
            false
        }
    }
}

/// The Text dialog.
pub(super) fn show_dialog(app: &mut CadApp, ctx: &egui::Context) {
    if app.sketch.tool != SketchTool::Text || app.session.active_sketch.is_none() {
        app.sketch.text = None;
        return;
    }
    let mut d = app.sketch.text.take().unwrap_or_default();
    let (mut accept, mut cancel) = (false, false);
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Tool, "sketch_text_dialog");
    egui::Window::new(if d.editing.is_some() {
        "Edit Text"
    } else {
        "Text"
    })
    .id(egui::Id::new("sketch_text_dialog"))
    .collapsible(false)
    .resizable(false)
    .pivot(egui::Align2::RIGHT_TOP)
    .fixed_pos(corner)
    .default_width(270.0)
    .show(ctx, |ui| {
        egui::Grid::new("sketch_text_fields")
            .num_columns(2)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                ui.label("Type");
                ui.add_enabled_ui(d.editing.is_none(), |ui| {
                    egui::ComboBox::from_id_salt("sketch_text_type")
                        .selected_text(if d.on_path { "Text On Path" } else { "Text" })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut d.on_path, false, "Text");
                            ui.selectable_value(&mut d.on_path, true, "Text On Path");
                        });
                });
                ui.end_row();
                ui.label("Text");
                ui.add(
                    egui::TextEdit::multiline(&mut d.content)
                        .desired_rows(2)
                        .desired_width(160.0)
                        .hint_text("Type the text"),
                );
                ui.end_row();
                if d.on_path {
                    ui.label("Path");
                    let _ = ui.selectable_label(
                        d.path.is_none(),
                        if d.path.is_some() {
                            "1 selected"
                        } else {
                            "Select"
                        },
                    );
                    ui.end_row();
                }
                ui.label("Font");
                font_list(ui, &mut d.font);
                ui.end_row();
                ui.label("Typeface");
                ui.horizontal(|ui| {
                    ui.toggle_value(&mut d.bold, RichText::new("B").strong())
                        .on_hover_text("Bold");
                    ui.toggle_value(&mut d.italic, RichText::new("I").italics())
                        .on_hover_text("Italic");
                });
                ui.end_row();
                ui.label("Height");
                if ui
                    .add(egui::TextEdit::singleline(&mut d.height).desired_width(80.0))
                    .on_hover_text("Height of the capitals: mm or an expression")
                    .changed()
                {
                    d.height_edited = true;
                }
                ui.end_row();
                ui.label("Character Spacing");
                ui.add(
                    egui::DragValue::new(&mut d.spacing)
                        .range(-90.0..=1000.0)
                        .suffix(" %")
                        .speed(1.0),
                );
                ui.end_row();
                if d.on_path {
                    ui.label("Placement");
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut d.above, true, "Above");
                        ui.selectable_value(&mut d.above, false, "Below");
                    });
                    ui.end_row();
                    ui.label("Fit to Path");
                    ui.checkbox(&mut d.fit, "");
                    ui.end_row();
                }
                ui.label("Flip");
                ui.horizontal(|ui| {
                    ui.toggle_value(&mut d.flip_h, "Horizontal");
                    ui.toggle_value(&mut d.flip_v, "Vertical");
                });
                ui.end_row();
                ui.label("Alignment");
                ui.horizontal(|ui| {
                    for (a, label) in [
                        (HAlign::Left, "Left"),
                        (HAlign::Center, "Center"),
                        (HAlign::Right, "Right"),
                    ] {
                        ui.selectable_value(&mut d.align, a, label)
                            .on_hover_text(format!("Align {label}"));
                    }
                });
                ui.end_row();
                if !d.on_path {
                    ui.label("");
                    ui.horizontal(|ui| {
                        for (a, label) in [
                            (VAlign::Top, "Top"),
                            (VAlign::Middle, "Middle"),
                            (VAlign::Bottom, "Bottom"),
                        ] {
                            ui.selectable_value(&mut d.valign, a, label)
                                .on_hover_text(format!("Align {label}"));
                        }
                    });
                    ui.end_row();
                }
            });
        ui.label(RichText::new(d.hint()).weak().small());
        ui.separator();
        ui.horizontal(|ui| {
            if ui.add_enabled(d.ready(), egui::Button::new("OK")).clicked() {
                accept = true;
            }
            if ui.button("Cancel").clicked() {
                cancel = true;
            }
        });
    });
    // Switching the type starts the picks again.
    if d.on_path && !d.corners.is_empty() {
        d.corners.clear();
    }
    if !d.on_path && d.path.is_some() && d.editing.is_none() {
        d.path = None;
    }
    if cancel {
        app.sketch.set_tool(SketchTool::Select);
        return;
    }
    if accept && ok(app, &d) {
        app.sketch.set_tool(SketchTool::Select);
        return;
    }
    app.sketch.text = Some(d);
}

/// The Font list: the two fonts that come with the application, then the
/// installed ones (native builds that registered a provider; see
/// `cad_api::fonts`). A font the machine does not have shows by its name.
fn font_list(ui: &mut egui::Ui, font: &mut TextFont) {
    let label = if font.is_available() {
        font.name().to_string()
    } else {
        format!("{} (not installed)", font.name())
    };
    egui::ComboBox::from_id_salt("sketch_text_font")
        .selected_text(label)
        .width(170.0)
        .show_ui(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    for f in TextFont::ALL {
                        let name = f.name().to_string();
                        ui.selectable_value(font, f, name);
                    }
                    let installed = cad_sketch::text::font_families();
                    if !installed.is_empty() {
                        ui.separator();
                    }
                    for family in installed {
                        let f = TextFont::System(family.clone());
                        ui.selectable_value(font, f, family);
                    }
                });
        });
}

fn tess() -> TessTol {
    TessTol {
        chord: 0.01,
        angle: 10f64.to_radians(),
        max_len: 0.0,
    }
}

/// Draws the outlines of `id` in `sk`.
pub(super) fn draw_text(
    painter: &egui::Painter,
    sk: &Sketch,
    id: TextId,
    stroke: Stroke,
    project: &dyn Fn(Vec2) -> Option<Pos2>,
) {
    let tol = tess();
    for lp in sk.text_loops(id) {
        for g in lp {
            let pts: Vec<Pos2> = g
                .curve
                .tessellate(g.interval, &tol)
                .into_iter()
                .filter_map(|t| project(g.curve.eval(t)))
                .collect();
            if pts.len() >= 2 {
                painter.add(egui::Shape::line(pts, stroke));
            }
        }
    }
}

/// The preview of the text being made or edited, and the frame being
/// dragged out.
pub(super) fn draw(app: &CadApp, painter: &egui::Painter, frame: &Frame, rect: Rect, ppp: f32) {
    if app.sketch.tool != SketchTool::Text {
        return;
    }
    let (Some(d), Some(sk)) = (&app.sketch.text, app.sketch_ref()) else {
        return;
    };
    let project = |uv: Vec2| to_screen(app, frame, uv, rect, ppp);
    let Some((preview, id)) = d.preview(sk, app.sketch.hover_uv) else {
        return;
    };
    if let Some(TextPlacement::Frame { corners, .. }) =
        preview.texts.get(&id).map(|t| t.placement.clone())
        && d.editing.is_none()
    {
        let pts: Vec<Pos2> = corners
            .iter()
            .chain(corners.first())
            .filter_map(|c| preview.point(*c).ok().and_then(project))
            .collect();
        painter.extend(egui::Shape::dashed_line(
            &pts,
            Stroke::new(1.0, colors::CONSTRUCTION),
            6.0,
            4.0,
        ));
    }
    draw_text(
        painter,
        &preview,
        id,
        Stroke::new(1.5, colors::SKETCH_SELECTED),
        &project,
    );
}

//! The on-screen value boxes shown while drawing (the dimension
//! input): state, keyboard routing and the egui widgets.
//!
//! A box shows the live value of the entity being drawn. Typing a number or
//! an expression into it *locks* the value: the preview follows it and the
//! value becomes a dimension constraint once the entity is created. `Tab`
//! moves between boxes, `Enter` or the next click commits.

use crate::sketch_tools::{
    FieldError, FieldId, FieldSpec, FieldUnit, Lock, below, format_value, parse_field_with_settings,
};
use cad_doc::Parameters;
use cad_math::Vec2;
use egui::text::{CCursor, CCursorRange};
use egui::{Color32, Context, Event, FontId, Id, Key, Pos2, Rect, RichText, Stroke, vec2};

/// Size of a box in points.
pub const BOX_SIZE: egui::Vec2 = egui::vec2(132.0, 24.0);

/// One box.
#[derive(Clone, Debug, PartialEq)]
pub struct ValueField {
    settings: cad_doc::DocumentSettings,
    pinned: Option<String>,
    /// Which value.
    pub id: FieldId,
    /// Text in the box.
    pub text: String,
    /// Has the user typed in it (so the text no longer follows the live
    /// value)?
    pub edited: bool,
    /// The evaluated locked value.
    pub lock: Option<f64>,
    /// Why the text is not a valid value.
    pub error: Option<String>,
    /// The live value of the last frame.
    pub live: f64,
    /// The smallest magnitude the shape allows for a locked value right now
    /// and why (see [`FieldSpec::min`]).
    pub min: Option<(f64, &'static str)>,
}

impl ValueField {
    fn new(id: FieldId, live: f64) -> Self {
        Self {
            settings: Default::default(),
            pinned: None,
            id,
            text: format_value(id.unit(), live),
            edited: false,
            lock: None,
            error: None,
            live,
            min: None,
        }
    }

    /// Why the box cannot be accepted: its text is not a valid value, or
    /// the locked value is below what the shape allows (a radius shorter
    /// than half the chord it has to span).
    pub fn problem(&self) -> Option<String> {
        if let Some(e) = &self.error {
            return Some(e.clone());
        }
        let (lock, (min, why)) = (self.lock?, self.min?);
        below(lock.abs(), min).then(|| {
            let unit = match self.id.unit() {
                FieldUnit::Length => self.settings.length_unit.symbol(),
                FieldUnit::Angle => self.settings.angle_unit.symbol(),
                FieldUnit::Count | FieldUnit::Ratio => "",
            };
            format!(
                "must be at least {} {unit} ({why})",
                display_value(self.settings, self.id.unit(), min)
            )
        })
    }

    /// Re-evaluates the text after the user changed it.
    pub fn update_lock(&mut self, params: &Parameters) {
        match parse_field_with_settings(self.id, &self.text, params, self.settings) {
            Ok(v) => {
                self.lock = Some(v);
                let (name, rhs) = crate::sketch_tools::inline_definition(self.text.trim())
                    .map_or((None, self.text.trim()), |(name, rhs)| (Some(name), rhs));
                self.pinned = if rhs.parse::<f64>().is_ok() {
                    // A plain number is committed as its converted value (see
                    // `Lock::constraint_value`), so the dimension stays a value;
                    // an inline definition carries that value (mm or degrees).
                    name.map(|name| format!("{name}={v}"))
                } else {
                    // Freeze the meaning of an expression before the document's
                    // defaults can change or the lock is committed.
                    let unit = field_unit(self.id.unit());
                    let env = |name: &str| params.items.get(name).and_then(|p| p.value);
                    self.settings
                        .input_expression(rhs, unit, &env)
                        .ok()
                        .map(|expr| {
                            name.map_or_else(|| expr.clone(), |name| format!("{name}={expr}"))
                        })
                };
                self.error = None;
                self.edited = true;
            }
            Err(FieldError::Empty) => {
                self.lock = None;
                self.error = None;
                self.edited = false;
            }
            Err(FieldError::Invalid(m)) => {
                self.lock = None;
                self.error = Some(m);
                self.edited = true;
            }
        }
    }

    /// The lock this box holds, if any.
    pub fn as_lock(&self) -> Option<Lock> {
        if self.id == FieldId::Sides {
            // The side count is a tool setting, not a dimension.
            return None;
        }
        self.lock.map(|value| Lock {
            field: self.id,
            value,
            text: if self.settings.length_unit == cad_doc::LengthUnit::Millimeter
                && self.settings.angle_unit == cad_doc::AngleUnit::Degree
            {
                self.text.trim().to_string()
            } else {
                self.pinned
                    .clone()
                    .unwrap_or_else(|| self.text.trim().to_string())
            },
        })
    }
}

/// Id of the text widget of a field.
pub fn text_id(f: FieldId) -> Id {
    Id::new(("sketch_value_text", f))
}

fn area_id(f: FieldId) -> Id {
    Id::new(("sketch_value_box", f))
}

/// The boxes of the entity being drawn.
#[derive(Clone, Debug, Default)]
pub struct Boxes {
    /// Input and display defaults of the active document.
    pub settings: cad_doc::DocumentSettings,
    /// Canonical input saved alongside earlier-stage locks, used if units change.
    pub(crate) banked_inputs: Vec<(FieldId, cad_doc::DocumentSettings, String)>,
    /// Boxes of the current stage.
    pub fields: Vec<ValueField>,
    /// Locks of earlier stages of the same entity.
    pub banked: Vec<Lock>,
    /// Box that `Tab` / typing goes to.
    pub active: usize,
    /// `Tab` was pressed (true = with shift); set by the input hook.
    pub pending_tab: Option<bool>,
    /// Characters typed while no widget had focus; set by the input hook.
    pub pending_text: String,
    /// `Enter` was pressed in a box: commit on the next frame.
    pub commit: bool,
    /// Boxes were shown last frame.
    pub visible: bool,
    /// Screen rectangles of the boxes of the last frame.
    pub rects: Vec<Rect>,
    /// Select the whole text of this field when it is shown next.
    pub select_all: Option<FieldId>,
}

impl Boxes {
    /// Forgets everything (entity finished or cancelled).
    pub fn clear(&mut self) {
        self.fields.clear();
        self.banked.clear();
        self.banked_inputs.clear();
        self.active = 0;
        self.pending_tab = None;
        self.pending_text.clear();
        self.commit = false;
        self.rects.clear();
        self.select_all = None;
    }

    /// Moves the locks of the current stage to the earlier-stage list and
    /// clears the boxes (the next click starts a new stage).
    pub fn bank(&mut self) {
        let locks: Vec<Lock> = self.fields.iter().filter_map(ValueField::as_lock).collect();
        for field in &self.fields {
            if field.as_lock().is_some()
                && let Some(pinned) = &field.pinned
            {
                self.banked_inputs.retain(|(id, _, _)| *id != field.id);
                self.banked_inputs
                    .push((field.id, field.settings, pinned.clone()));
            }
        }
        for l in locks {
            self.banked.retain(|b| b.field != l.field);
            self.banked.push(l);
        }
        self.fields.clear();
        self.active = 0;
        self.select_all = None;
    }

    /// All locked values: earlier stages first.
    pub fn locks(&self) -> Vec<Lock> {
        let mut out = self.banked.clone();
        for l in self.fields.iter().filter_map(ValueField::as_lock) {
            out.retain(|b| b.field != l.field);
            out.push(l);
        }
        out
    }

    /// Is any current box holding an invalid value (unreadable text, or a
    /// value the shape cannot take)?
    pub fn has_error(&self) -> bool {
        self.fields.iter().any(|f| f.problem().is_some())
    }

    /// What is wrong with the first invalid box, named after the box.
    pub fn first_problem(&self) -> Option<String> {
        self.fields
            .iter()
            .find_map(|f| f.problem().map(|p| format!("{}: {p}", f.id.label())))
    }

    /// Is any value locked?
    pub fn any_locked(&self) -> bool {
        !self.banked.is_empty() || self.fields.iter().any(|f| f.as_lock().is_some())
    }

    /// Matches the boxes to the fields of the new draft, keeping what the
    /// user typed in boxes that stay.
    pub fn sync(&mut self, specs: &[FieldSpec]) {
        for (id, settings, pinned) in &mut self.banked_inputs {
            if (settings.length_unit != self.settings.length_unit
                || settings.angle_unit != self.settings.angle_unit)
                && let Some(lock) = self.banked.iter_mut().find(|lock| lock.field == *id)
            {
                lock.text = pinned.clone();
            }
            *settings = self.settings;
        }
        let mut next = Vec::with_capacity(specs.len());
        for s in specs {
            match self.fields.iter().position(|f| f.id == s.id) {
                Some(i) => {
                    let mut f = self.fields.swap_remove(i);
                    if f.edited
                        && (f.settings.length_unit != self.settings.length_unit
                            || f.settings.angle_unit != self.settings.angle_unit)
                    {
                        if let Some(pinned) = f.pinned.take() {
                            f.text = pinned;
                        } else if let Some(v) = f.lock {
                            // A plain number keeps its value, shown in the new units.
                            f.text = edit_text(self.settings, s.id.unit(), v);
                        }
                    }
                    f.settings = self.settings;
                    f.live = s.live;
                    f.min = s.min;
                    if !f.edited {
                        f.text = display_value(self.settings, s.id.unit(), s.live);
                    }
                    next.push(f);
                }
                None => {
                    let mut f = ValueField::new(s.id, s.live);
                    f.settings = self.settings;
                    f.text = display_value(self.settings, s.id.unit(), s.live);
                    f.min = s.min;
                    next.push(f);
                }
            }
        }
        self.fields = next;
        if self.active >= self.fields.len() {
            self.active = 0;
        }
    }

    /// Does the widget belong to a box?
    pub fn owns(&self, id: Id) -> bool {
        self.fields.iter().any(|f| text_id(f.id) == id)
    }

    /// Is the pointer over one of the boxes?
    pub fn covers(&self, p: Option<Pos2>) -> bool {
        p.is_some_and(|p| self.rects.iter().any(|r| r.contains(p)))
    }
}

/// What the input hook took out of the raw events.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Captured {
    /// `Tab` pressed; true with shift.
    pub tab: Option<bool>,
    /// Characters typed.
    pub text: String,
}

fn is_numeric_start(c: char) -> bool {
    c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | '(')
}

fn is_numeric_key(k: Key) -> bool {
    matches!(
        k,
        Key::Num0
            | Key::Num1
            | Key::Num2
            | Key::Num3
            | Key::Num4
            | Key::Num5
            | Key::Num6
            | Key::Num7
            | Key::Num8
            | Key::Num9
            | Key::Period
            | Key::Minus
            | Key::Plus
            | Key::Equals
    )
}

/// Removes `Tab` presses and numeric typing from the raw events so egui's
/// focus traversal and the one-key shortcuts never see them, and returns
/// what was taken. `tab` / `numeric` select what to capture.
pub fn capture_events(events: &mut Vec<Event>, tab: bool, numeric: bool) -> Captured {
    let mut cap = Captured::default();
    if !tab && !numeric {
        return cap;
    }
    let typed = numeric
        && events.iter().any(
            |e| matches!(e, Event::Text(t) if !t.is_empty() && t.chars().all(is_numeric_start)),
        );
    events.retain(|e| match e {
        Event::Key {
            key: Key::Tab,
            pressed,
            modifiers,
            ..
        } if tab && !modifiers.command && !modifiers.alt => {
            if *pressed {
                cap.tab = Some(modifiers.shift);
            }
            false
        }
        Event::Text(t) if numeric && !t.is_empty() && t.chars().all(is_numeric_start) => {
            cap.text.push_str(t);
            false
        }
        Event::Key { key, modifiers, .. }
            if typed && is_numeric_key(*key) && !modifiers.command && !modifiers.alt =>
        {
            false
        }
        _ => true,
    });
    cap
}

/// Fill colour of a box.
fn box_colors(f: &ValueField, focused: bool) -> (Color32, Stroke, Color32) {
    let (fill, text) = if f.problem().is_some() {
        (Color32::from_rgb(110, 42, 42), Color32::WHITE)
    } else if f.lock.is_some() {
        (Color32::from_rgb(45, 90, 160), Color32::WHITE)
    } else {
        (Color32::from_rgb(26, 28, 33), Color32::from_gray(225))
    };
    let stroke = if focused {
        Stroke::new(1.6, Color32::from_rgb(120, 180, 255))
    } else if f.lock.is_some() {
        Stroke::new(1.0, Color32::from_rgb(110, 160, 235))
    } else {
        Stroke::new(1.0, Color32::from_gray(80))
    };
    (fill, stroke, text)
}

/// Colour of the padlock a locked value shows (a gold lock).
const LOCK_GOLD: Color32 = Color32::from_rgb(236, 186, 70);

/// The padlock next to a locked value, drawn with painter shapes (the
/// default fonts may lack a lock glyph).
fn lock_icon(ui: &mut egui::Ui) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(9.0, 12.0), egui::Sense::hover());
    let p = ui.painter();
    let body = Rect::from_min_max(egui::pos2(rect.min.x, rect.min.y + 5.0), rect.max);
    p.rect_filled(body, 1.5, LOCK_GOLD);
    let c = egui::pos2(rect.center().x, rect.min.y + 5.0);
    let shackle: Vec<Pos2> = (0..=8)
        .map(|i| {
            let t = std::f32::consts::PI * i as f32 / 8.0;
            c + vec2(-3.0 * t.cos(), -4.0 * t.sin())
        })
        .collect();
    p.add(egui::Shape::line(shackle, Stroke::new(1.4, LOCK_GOLD)));
    r
}

/// Placement of one box: the screen anchor of its geometry and the screen
/// direction pointing away from it.
#[derive(Clone, Copy, Debug)]
pub struct BoxPlace {
    /// Anchor on screen.
    pub anchor: Pos2,
    /// Unit direction away from the geometry (screen).
    pub dir: egui::Vec2,
}

/// Screen rectangles for the boxes, pushed away from their geometry along
/// `dir`, kept inside `area` and nudged apart when they overlap.
#[cfg(test)]
pub fn layout_boxes(places: &[BoxPlace], area: Rect) -> Vec<Rect> {
    layout_boxes_avoiding(places, area, &[])
}

/// [`layout_boxes`] with rectangles the boxes must not cover (the Check icon
/// next to the last point of a chain, which has to stay clickable).
pub fn layout_boxes_avoiding(places: &[BoxPlace], area: Rect, avoid: &[Rect]) -> Vec<Rect> {
    let half = BOX_SIZE * 0.5;
    let mut rects: Vec<Rect> = Vec::with_capacity(places.len());
    for p in places {
        let d = if p.dir.length() > 1e-3 {
            p.dir.normalized()
        } else {
            vec2(0.0, -1.0)
        };
        let reach = d.x.abs() * half.x + d.y.abs() * half.y + 12.0;
        let center = p.anchor + d * reach;
        let mut r = Rect::from_center_size(center, BOX_SIZE);
        // Keep inside the viewport.
        let shift = vec2(
            (area.min.x + 4.0 - r.min.x).max(0.0) + (area.max.x - 4.0 - r.max.x).min(0.0),
            (area.min.y + 4.0 - r.min.y).max(0.0) + (area.max.y - 4.0 - r.max.y).min(0.0),
        );
        r = r.translate(shift);
        // Nudge below earlier boxes when they overlap.
        for _ in 0..4 {
            if let Some(o) = rects.iter().find(|o| o.intersects(r)) {
                r = r.translate(vec2(0.0, o.max.y + 4.0 - r.min.y));
            } else {
                break;
            }
        }
        // Slide off what must stay uncovered, the shortest way that stays in
        // the viewport.
        for a in avoid {
            if !a.intersects(r) {
                continue;
            }
            let inside = area.shrink(4.0);
            let best = [
                vec2(a.min.x - 4.0 - r.max.x, 0.0),
                vec2(a.max.x + 4.0 - r.min.x, 0.0),
                vec2(0.0, a.min.y - 4.0 - r.max.y),
                vec2(0.0, a.max.y + 4.0 - r.min.y),
            ]
            .into_iter()
            .filter(|d| inside.contains_rect(r.translate(*d)))
            .min_by(|p, q| p.length().total_cmp(&q.length()));
            if let Some(d) = best {
                r = r.translate(d);
            }
        }
        rects.push(r);
    }
    rects
}

/// What happened in the boxes this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoxEvents {
    /// `Enter` accepted a box: commit.
    pub accepted: bool,
    /// The polygon side count was edited.
    pub sides: Option<u32>,
}

/// Shows the boxes at the given screen rectangles and applies input.
pub fn show(ctx: &Context, boxes: &mut Boxes, rects: &[Rect], params: &Parameters) -> BoxEvents {
    let mut ev = BoxEvents::default();
    boxes.rects = rects.to_vec();
    let n = boxes.fields.len();
    if n == 0 {
        return ev;
    }
    // Typing without focus starts editing the active box.
    let mut typed_into: Option<FieldId> = None;
    if !boxes.pending_text.is_empty() {
        let text = std::mem::take(&mut boxes.pending_text);
        let i = boxes.active.min(n - 1);
        let id = boxes.fields[i].id;
        boxes.fields[i].text = text.clone();
        boxes.fields[i].update_lock(params);
        if id == FieldId::Sides {
            ev.sides = boxes.fields[i].lock.map(|v| v as u32);
        }
        let mut st = egui::TextEdit::load_state(ctx, text_id(id)).unwrap_or_default();
        st.cursor
            .set_char_range(Some(CCursorRange::one(CCursor::new(text.chars().count()))));
        st.store(ctx, text_id(id));
        ctx.memory_mut(|m| m.request_focus(text_id(id)));
        typed_into = Some(id);
    }
    // Tab moves to the next box.
    if let Some(back) = boxes.pending_tab.take() {
        let focused = boxes
            .fields
            .iter()
            .position(|f| ctx.memory(|m| m.has_focus(text_id(f.id))));
        let next = match focused {
            Some(i) if back => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
            None if back => n - 1,
            None => boxes.active.min(n - 1),
        };
        boxes.active = next;
        let id = boxes.fields[next].id;
        boxes.select_all = Some(id);
        ctx.memory_mut(|m| m.request_focus(text_id(id)));
    }
    for (i, rect) in rects.iter().enumerate().take(n) {
        let id = boxes.fields[i].id;
        let tid = text_id(id);
        let focused = ctx.memory(|m| m.has_focus(tid));
        if focused {
            boxes.active = i;
        }
        let (fill, stroke, text_color) = box_colors(&boxes.fields[i], focused || boxes.active == i);
        let mut text = std::mem::take(&mut boxes.fields[i].text);
        let unit = match id.unit() {
            FieldUnit::Length => boxes.settings.length_unit.symbol(),
            FieldUnit::Angle => boxes.settings.angle_unit.symbol(),
            FieldUnit::Count | FieldUnit::Ratio => "",
        };
        let label = id.label();
        let problem = boxes.fields[i].problem();
        // A typed value is locked: the preview keeps it, and it shows a lock.
        let locked = boxes.fields[i].as_lock().is_some();
        let mut changed = false;
        let mut gained = false;
        let mut accepted = false;
        egui::Area::new(area_id(id))
            .fixed_pos(rect.min)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(4)
                    .inner_margin(egui::Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.set_min_size(BOX_SIZE - vec2(12.0, 4.0));
                        ui.horizontal_centered(|ui| {
                            ui.label(RichText::new(label).small().color(Color32::from_gray(170)));
                            let out = egui::TextEdit::singleline(&mut text)
                                .id(tid)
                                .lock_focus(true)
                                .frame(egui::Frame::NONE)
                                .desired_width(if locked { 44.0 } else { 54.0 })
                                .font(FontId::monospace(12.5))
                                .text_color(text_color)
                                .show(ui);
                            changed = out.response.changed();
                            gained = out.response.gained_focus();
                            accepted = out.response.lost_focus()
                                && ui.input(|inp| inp.key_pressed(Key::Enter));
                            if let Some(p) = &problem {
                                egui::Response::clone(&out.response).on_hover_text(p);
                            }
                            ui.label(RichText::new(unit).small().color(Color32::from_gray(150)));
                            if locked {
                                let r = lock_icon(ui).on_hover_text(
                                    "Locked: the shape keeps this value and it becomes a \
                                     dimension (clear the box to unlock)",
                                );
                                crate::ui::mark(ui, ("value_lock", id), r.rect);
                            }
                        });
                    });
            });
        boxes.fields[i].text = text;
        if changed {
            boxes.fields[i].update_lock(params);
            if id == FieldId::Sides {
                ev.sides = boxes.fields[i].lock.map(|v| v as u32);
            }
        }
        // Whole text selected when the box is entered, so typing replaces it.
        let select = typed_into != Some(id)
            && (boxes.select_all == Some(id) || gained || (focused && !boxes.fields[i].edited));
        if select {
            let len = boxes.fields[i].text.chars().count();
            let mut st = egui::TextEdit::load_state(ctx, tid).unwrap_or_default();
            st.cursor
                .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(len))));
            st.store(ctx, tid);
            if boxes.select_all == Some(id) {
                boxes.select_all = None;
            }
        }
        // Only the box that had the focus when Enter was pressed accepts.
        if accepted && focused {
            if boxes.fields[i].problem().is_some() {
                // Keep editing until the text is valid.
                ctx.memory_mut(|m| m.request_focus(tid));
            } else {
                ev.accepted = true;
            }
        }
    }
    ev
}

/// Screen placement of a box through a projection of sketch coordinates;
/// `step` is a few pixels in sketch units, used to turn the direction into
/// a screen direction.
pub fn place(
    project: &dyn Fn(Vec2) -> Option<Pos2>,
    at: Vec2,
    dir: Vec2,
    step: f64,
) -> Option<BoxPlace> {
    let a = project(at)?;
    let unit = dir.try_normalize().unwrap_or(Vec2::Y);
    let screen_dir = project(at + unit * step)
        .map(|b| b - a)
        .filter(|d| d.length() > 1e-6)
        .map(|d| d.normalized())
        .unwrap_or(vec2(0.0, -1.0));
    Some(BoxPlace {
        anchor: a,
        dir: screen_dir,
    })
}

fn field_unit(unit: FieldUnit) -> cad_doc::Unit {
    match unit {
        FieldUnit::Length => cad_doc::Unit::Length,
        FieldUnit::Angle => cad_doc::Unit::Angle,
        FieldUnit::Count | FieldUnit::Ratio => cad_doc::Unit::None,
    }
}
/// A value (mm or degrees) as editor text in document units, at full
/// precision (see `document_settings::edit_value`).
fn edit_text(settings: cad_doc::DocumentSettings, unit: FieldUnit, value: f64) -> String {
    match unit {
        FieldUnit::Length => {
            crate::document_settings::edit_value(settings, cad_doc::Value::mm(value))
        }
        FieldUnit::Angle => {
            crate::document_settings::edit_value(settings, cad_doc::Value::deg(value))
        }
        FieldUnit::Count | FieldUnit::Ratio => format_value(unit, value),
    }
}

fn display_value(settings: cad_doc::DocumentSettings, unit: FieldUnit, value: f64) -> String {
    if matches!(unit, FieldUnit::Count | FieldUnit::Ratio) {
        return format_value(unit, value);
    }
    let value = if matches!(unit, FieldUnit::Angle) {
        value.to_radians()
    } else {
        value
    };
    settings.format_number(cad_doc::Value {
        value,
        unit: field_unit(unit),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Modifiers;

    fn key(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }
    }

    fn params() -> Parameters {
        let mut p = Parameters::new();
        p.set("width", "20 mm").unwrap();
        p.evaluate();
        p
    }

    fn spec(id: FieldId, live: f64) -> FieldSpec {
        FieldSpec {
            id,
            live,
            at: Vec2::ZERO,
            dir: Vec2::Y,
            min: None,
        }
    }

    #[test]
    fn document_units_convert_locks_and_survive_default_changes() {
        let mut boxes = Boxes {
            settings: cad_doc::DocumentSettings {
                length_unit: cad_doc::LengthUnit::Inch,
                angle_unit: cad_doc::AngleUnit::Turn,
                ..Default::default()
            },
            ..Default::default()
        };
        boxes.sync(&[spec(FieldId::Length, 25.4), spec(FieldId::Angle, 90.0)]);
        assert_eq!(boxes.fields[0].text, "1");
        assert_eq!(boxes.fields[1].text, "0.25");
        boxes.fields[0].text = "1/2in".into();
        boxes.fields[0].update_lock(&params());
        assert_eq!(boxes.fields[0].lock, Some(12.7));
        let frozen = boxes.locks()[0].text.clone();
        assert_eq!(
            cad_doc::eval_expr(&frozen, &|_| None).unwrap(),
            cad_doc::Value::mm(12.7)
        );
        boxes.fields[1].text = "0.25".into();
        boxes.fields[1].update_lock(&params());
        assert_eq!(boxes.fields[1].lock, Some(90.0));
        boxes.settings.length_unit = cad_doc::LengthUnit::Centimeter;
        boxes.sync(&[spec(FieldId::Length, 25.4), spec(FieldId::Angle, 90.0)]);
        assert_eq!(boxes.fields[0].lock, Some(12.7));
        boxes.fields[0].update_lock(&params());
        assert_eq!(boxes.fields[0].lock, Some(12.7));
        boxes.bank();
        assert_eq!(boxes.banked[0].value, 12.7);
    }

    #[test]
    fn a_plain_number_in_other_units_is_committed_as_its_converted_value() {
        let mut boxes = Boxes {
            settings: cad_doc::DocumentSettings {
                length_unit: cad_doc::LengthUnit::Inch,
                ..Default::default()
            },
            ..Default::default()
        };
        boxes.sync(&[spec(FieldId::Length, 25.4)]);
        // "2" means 2 in: the lock holds 50.8 mm and commits it as a number,
        // so the dimension is a value rather than an expression.
        boxes.fields[0].text = "2".into();
        boxes.fields[0].update_lock(&params());
        assert_eq!(boxes.fields[0].lock, Some(50.8));
        let locks = boxes.locks();
        assert_eq!(locks[0].text, "2");
        assert_eq!(locks[0].constraint_value(), serde_json::json!(50.8));
        // An inline definition carries the converted value.
        boxes.fields[0].text = "Span=2".into();
        boxes.fields[0].update_lock(&params());
        assert_eq!(boxes.locks()[0].text, "Span=50.8");
        // A later unit change shows the same value in the new units.
        boxes.fields[0].text = "2".into();
        boxes.fields[0].update_lock(&params());
        boxes.settings.length_unit = cad_doc::LengthUnit::Centimeter;
        boxes.sync(&[spec(FieldId::Length, 25.4)]);
        assert_eq!(boxes.fields[0].text, "5.08cm");
        assert_eq!(boxes.fields[0].lock, Some(50.8));
    }

    #[test]
    fn tab_is_taken_before_egui_sees_it() {
        let mut ev = vec![
            key(Key::Tab, true, Modifiers::NONE),
            key(Key::Tab, false, Modifiers::NONE),
            key(Key::A, true, Modifiers::NONE),
        ];
        let cap = capture_events(&mut ev, true, false);
        assert_eq!(cap.tab, Some(false));
        assert_eq!(ev.len(), 1);
        let mut ev = vec![key(Key::Tab, true, Modifiers::SHIFT)];
        assert_eq!(capture_events(&mut ev, true, false).tab, Some(true));
        assert!(ev.is_empty());
        // Ctrl+Tab and Alt+Tab belong to the system.
        let mut ev = vec![key(Key::Tab, true, Modifiers::COMMAND)];
        assert_eq!(capture_events(&mut ev, true, false).tab, None);
        assert_eq!(ev.len(), 1);
        // Not capturing leaves everything alone.
        let mut ev = vec![key(Key::Tab, true, Modifiers::NONE)];
        assert_eq!(capture_events(&mut ev, false, false), Captured::default());
        assert_eq!(ev.len(), 1);
    }

    #[test]
    fn typing_numbers_is_taken_but_letters_stay_shortcuts() {
        let mut ev = vec![
            key(Key::Num2, true, Modifiers::NONE),
            Event::Text("2".into()),
            key(Key::Num5, true, Modifiers::NONE),
            Event::Text("5".into()),
            key(Key::Period, true, Modifiers::NONE),
            Event::Text(".".into()),
            key(Key::L, true, Modifiers::NONE),
            Event::Text("l".into()),
        ];
        let cap = capture_events(&mut ev, false, true);
        assert_eq!(cap.text, "25.");
        // The digit key presses are gone (they would switch display
        // modes); the letter and its text stay.
        assert_eq!(ev.len(), 2);
        assert!(matches!(ev[0], Event::Key { key: Key::L, .. }));
        assert!(matches!(&ev[1], Event::Text(t) if t == "l"));
        // Ctrl+1 is not typing.
        let mut ev = vec![key(Key::Num1, true, Modifiers::COMMAND)];
        capture_events(&mut ev, false, true);
        assert_eq!(ev.len(), 1);
        // Expression starters.
        let mut ev = vec![Event::Text("(".into()), Event::Text("-".into())];
        assert_eq!(capture_events(&mut ev, false, true).text, "(-");
        // A key press without text is not captured.
        let mut ev = vec![key(Key::Num1, true, Modifiers::NONE)];
        assert_eq!(capture_events(&mut ev, false, true).text, "");
        assert_eq!(ev.len(), 1);
        // Letters never start typing.
        let mut ev = vec![Event::Text("w".into())];
        assert!(capture_events(&mut ev, false, true).text.is_empty());
        assert_eq!(ev.len(), 1);
    }

    #[test]
    fn boxes_follow_the_draft_and_keep_user_input() {
        let mut b = Boxes::default();
        b.sync(&[spec(FieldId::Length, 12.5), spec(FieldId::Angle, 30.0)]);
        assert_eq!(b.fields.len(), 2);
        assert_eq!(b.fields[0].text, "12.5");
        assert_eq!(b.fields[1].text, "30");
        assert!(b.locks().is_empty());
        // The user types a length.
        b.fields[0].text = "40".into();
        b.fields[0].update_lock(&params());
        assert_eq!(b.fields[0].lock, Some(40.0));
        assert!(b.fields[0].edited);
        // The live value changes: the locked box keeps its text, the other follows.
        b.sync(&[spec(FieldId::Length, 99.0), spec(FieldId::Angle, 45.0)]);
        assert_eq!(b.fields[0].text, "40");
        assert_eq!(b.fields[0].live, 99.0);
        assert_eq!(b.fields[1].text, "45");
        let locks = b.locks();
        assert_eq!(locks.len(), 1);
        assert_eq!(locks[0].field, FieldId::Length);
        assert_eq!(locks[0].value, 40.0);
        assert_eq!(locks[0].text, "40");
        assert!(b.any_locked());
        // Clearing the text unlocks.
        b.fields[0].text = "".into();
        b.fields[0].update_lock(&params());
        assert_eq!(b.fields[0].lock, None);
        assert!(!b.fields[0].edited);
        b.sync(&[spec(FieldId::Length, 7.0), spec(FieldId::Angle, 45.0)]);
        assert_eq!(b.fields[0].text, "7");
        // Fields that disappear are dropped.
        b.sync(&[spec(FieldId::Height, 3.0)]);
        assert_eq!(b.fields.len(), 1);
        assert_eq!(b.fields[0].id, FieldId::Height);
    }

    #[test]
    fn expressions_lock_and_invalid_text_is_flagged() {
        let mut b = Boxes::default();
        b.sync(&[spec(FieldId::Width, 5.0)]);
        b.fields[0].text = "width/2".into();
        b.fields[0].update_lock(&params());
        assert_eq!(b.fields[0].lock, Some(10.0));
        assert_eq!(b.locks()[0].text, "width/2");
        b.fields[0].text = "width/".into();
        b.fields[0].update_lock(&params());
        assert_eq!(b.fields[0].lock, None);
        assert!(b.fields[0].error.is_some() && b.has_error());
        assert!(b.locks().is_empty());
        b.fields[0].text = "0".into();
        b.fields[0].update_lock(&params());
        assert!(b.has_error());
        b.fields[0].text = "12".into();
        b.fields[0].update_lock(&params());
        assert!(!b.has_error() && b.fields[0].error.is_none());
    }

    #[test]
    fn a_value_below_what_the_shape_allows_is_a_problem() {
        let mut b = Boxes::default();
        let mut radius = spec(FieldId::Radius, 5.0);
        radius.min = Some((5.0, "half the chord"));
        b.sync(&[radius]);
        assert!(!b.has_error() && b.first_problem().is_none());
        b.fields[0].text = "3".into();
        b.fields[0].update_lock(&params());
        assert_eq!(b.fields[0].lock, Some(3.0));
        assert!(b.has_error());
        assert_eq!(
            b.first_problem().as_deref(),
            Some("Radius: must be at least 5 mm (half the chord)")
        );
        // The text itself is fine; the lock is kept for the preview.
        assert!(b.fields[0].error.is_none());
        assert_eq!(b.locks().len(), 1);
        // The bound follows the shape as the cursor moves.
        radius.min = Some((2.0, "half the chord"));
        b.sync(&[radius]);
        assert!(!b.has_error());
        // Exactly the bound, and a negative value of enough magnitude, pass.
        radius.min = Some((3.0, "half the chord"));
        b.sync(&[radius]);
        assert!(!b.has_error());
        b.fields[0].text = "-4".into();
        b.fields[0].update_lock(&params());
        assert!(!b.has_error());
        // Unparsable text is still reported first.
        b.fields[0].text = "abc".into();
        b.fields[0].update_lock(&params());
        assert!(b.has_error() && b.fields[0].error.is_some());
    }

    #[test]
    fn locks_of_earlier_stages_are_banked() {
        let mut b = Boxes::default();
        b.sync(&[spec(FieldId::Width, 10.0), spec(FieldId::Angle, 0.0)]);
        b.fields[0].text = "30".into();
        b.fields[0].update_lock(&params());
        b.bank();
        assert!(b.fields.is_empty());
        assert_eq!(b.banked.len(), 1);
        // The next stage's boxes add to them.
        b.sync(&[spec(FieldId::Height, 7.0)]);
        b.fields[0].text = "20".into();
        b.fields[0].update_lock(&params());
        let locks = b.locks();
        assert_eq!(locks.len(), 2);
        assert_eq!(locks[0].field, FieldId::Width);
        assert_eq!(locks[1].field, FieldId::Height);
        b.clear();
        assert!(b.locks().is_empty() && b.fields.is_empty() && b.banked.is_empty());
    }

    #[test]
    fn ids_are_stable_and_distinct() {
        assert_eq!(text_id(FieldId::Length), text_id(FieldId::Length));
        assert_ne!(text_id(FieldId::Length), text_id(FieldId::Angle));
        let mut b = Boxes::default();
        b.sync(&[spec(FieldId::Length, 1.0)]);
        assert!(b.owns(text_id(FieldId::Length)));
        assert!(!b.owns(text_id(FieldId::Angle)));
    }

    #[test]
    fn layout_keeps_boxes_apart_and_on_screen() {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let places = [
            BoxPlace {
                anchor: Pos2::new(400.0, 300.0),
                dir: vec2(0.0, -1.0),
            },
            BoxPlace {
                anchor: Pos2::new(400.0, 300.0),
                dir: vec2(0.0, -1.0),
            },
            BoxPlace {
                anchor: Pos2::new(2.0, 2.0),
                dir: vec2(-1.0, -1.0),
            },
        ];
        let r = layout_boxes(&places, area);
        assert_eq!(r.len(), 3);
        // Away from the anchor along the direction.
        assert!(r[0].center().y < 300.0);
        // The second box does not overlap the first.
        assert!(!r[0].intersects(r[1]));
        // All stay inside the viewport.
        for q in &r {
            assert!(area.contains_rect(*q), "{q:?}");
        }
        // A degenerate direction still gives a rectangle.
        let r = layout_boxes(
            &[BoxPlace {
                anchor: Pos2::new(100.0, 100.0),
                dir: egui::Vec2::ZERO,
            }],
            area,
        );
        assert_eq!(r[0].size(), BOX_SIZE);
    }

    #[test]
    fn boxes_keep_off_what_must_stay_clickable() {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let place_one = BoxPlace {
            anchor: Pos2::new(400.0, 300.0),
            dir: vec2(1.0, 0.0),
        };
        let free = layout_boxes(&[place_one], area)[0];
        // An icon where the box would go.
        let icon = Rect::from_center_size(free.center(), vec2(22.0, 22.0));
        assert!(free.intersects(icon));
        let moved = layout_boxes_avoiding(&[place_one], area, &[icon])[0];
        assert!(!moved.intersects(icon), "{moved:?} over {icon:?}");
        assert!(area.contains_rect(moved));
        // By the shortest way: it slid, it did not jump across the screen.
        assert!(moved.center().distance(free.center()) < BOX_SIZE.x + 30.0);
        // Other boxes are left alone.
        let far = Rect::from_center_size(Pos2::new(50.0, 50.0), vec2(22.0, 22.0));
        assert_eq!(layout_boxes_avoiding(&[place_one], area, &[far])[0], free);
    }

    #[test]
    fn covers_uses_the_last_rectangles() {
        let mut b = Boxes::default();
        assert!(!b.covers(Some(Pos2::new(1.0, 1.0))));
        b.rects = vec![Rect::from_min_size(Pos2::new(10.0, 10.0), vec2(50.0, 20.0))];
        assert!(b.covers(Some(Pos2::new(20.0, 20.0))));
        assert!(!b.covers(Some(Pos2::new(100.0, 100.0))));
        assert!(!b.covers(None));
    }

    #[test]
    fn placement_projects_the_direction() {
        // A flipped y axis (screen y grows downwards).
        let project = |p: Vec2| Some(Pos2::new(p.x as f32 * 10.0, -p.y as f32 * 10.0));
        let pl = place(&project, Vec2::new(1.0, 1.0), Vec2::new(0.0, 1.0), 0.5).unwrap();
        assert_eq!(pl.anchor, Pos2::new(10.0, -10.0));
        assert!(pl.dir.y < -0.99 && pl.dir.x.abs() < 1e-3);
        let none: &dyn Fn(Vec2) -> Option<Pos2> = &|_| None;
        assert!(place(none, Vec2::ZERO, Vec2::X, 0.5).is_none());
    }

    // -- headless egui runs ------------------------------------------------

    /// Runs one egui pass without a window.
    fn frame(ctx: &Context, events: Vec<Event>, f: impl FnOnce(&Context)) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            events,
            ..Default::default()
        };
        ctx.begin_pass(raw);
        f(ctx);
        ctx.end_pass().drop_without_applying_deltas();
    }

    fn two_boxes() -> (Boxes, Vec<Rect>) {
        let mut b = Boxes::default();
        b.sync(&[spec(FieldId::Length, 12.0), spec(FieldId::Angle, 30.0)]);
        let area = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let places = [
            BoxPlace {
                anchor: Pos2::new(300.0, 300.0),
                dir: vec2(0.0, -1.0),
            },
            BoxPlace {
                anchor: Pos2::new(500.0, 400.0),
                dir: vec2(1.0, 0.0),
            },
        ];
        let rects = layout_boxes(&places, area);
        (b, rects)
    }

    fn focused(ctx: &Context, f: FieldId) -> bool {
        ctx.memory(|m| m.has_focus(text_id(f)))
    }

    fn enter() -> Event {
        key(Key::Enter, true, Modifiers::NONE)
    }

    #[test]
    fn tab_moves_focus_between_boxes_and_selects_the_text() {
        let ctx = Context::default();
        let (mut b, rects) = two_boxes();
        let p = params();
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        assert!(!focused(&ctx, FieldId::Length) && !focused(&ctx, FieldId::Angle));
        // Tab with nothing focused goes to the active (first) box.
        b.pending_tab = Some(false);
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        assert!(focused(&ctx, FieldId::Length));
        // Its whole text is selected.
        let st = egui::TextEdit::load_state(&ctx, text_id(FieldId::Length)).unwrap();
        let r = st.cursor.char_range().expect("selection");
        assert_eq!(r.primary.index.0.abs_diff(r.secondary.index.0), 2, "{r:?}");
        // Typing replaces it and locks the value.
        frame(&ctx, vec![Event::Text("25".into())], |c| {
            show(c, &mut b, &rects, &p);
        });
        assert_eq!(b.fields[0].text, "25");
        assert_eq!(b.fields[0].lock, Some(25.0));
        assert!(b.fields[0].edited);
        // Tab again goes to the angle box, shift+Tab back.
        b.pending_tab = Some(false);
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        assert!(focused(&ctx, FieldId::Angle) && !focused(&ctx, FieldId::Length));
        assert_eq!(b.active, 1);
        b.pending_tab = Some(true);
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        assert!(focused(&ctx, FieldId::Length));
        // The locked text is selected on re-entry so retyping replaces it.
        b.pending_tab = Some(false);
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        b.pending_tab = Some(false);
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        assert!(focused(&ctx, FieldId::Length), "wraps around");
        frame(&ctx, vec![Event::Text("40".into())], |c| {
            show(c, &mut b, &rects, &p);
        });
        assert_eq!(b.fields[0].text, "40");
        assert_eq!(b.fields[0].lock, Some(40.0));
        // The other box was never edited.
        assert_eq!(b.fields[1].lock, None);
        assert_eq!(b.locks().len(), 1);
    }

    #[test]
    fn typing_without_focus_starts_the_active_box() {
        let ctx = Context::default();
        let (mut b, rects) = two_boxes();
        let p = params();
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        // The input hook collected digits typed while nothing had focus.
        b.pending_text = "7".into();
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        assert_eq!(b.fields[0].text, "7");
        assert_eq!(b.fields[0].lock, Some(7.0));
        assert!(focused(&ctx, FieldId::Length));
        // Further typing continues at the end of the text (no replacement).
        frame(&ctx, vec![Event::Text("5".into())], |c| {
            show(c, &mut b, &rects, &p);
        });
        assert_eq!(b.fields[0].text, "75");
        assert_eq!(b.fields[0].lock, Some(75.0));
        // Letters typed into a focused box make an expression.
        for ch in ["w", "i", "d", "t", "h", "/", "2"] {
            frame(&ctx, vec![Event::Text(ch.into())], |c| {
                show(c, &mut b, &rects, &p);
            });
        }
        // "75width/2" is not valid yet.
        assert!(b.fields[0].error.is_some());
        assert_eq!(b.fields[0].lock, None);
    }

    #[test]
    fn enter_accepts_a_valid_box_and_keeps_an_invalid_one() {
        let ctx = Context::default();
        let (mut b, rects) = two_boxes();
        let p = params();
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        b.pending_text = "30".into();
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        let mut accepted = false;
        frame(&ctx, vec![enter()], |c| {
            accepted = show(c, &mut b, &rects, &p).accepted;
        });
        assert!(accepted, "Enter in a valid box accepts");
        assert!(!focused(&ctx, FieldId::Length), "Enter leaves the box");
        assert_eq!(b.fields[0].lock, Some(30.0));
        // An invalid text is not accepted and keeps the focus.
        b.fields[1].text = "abc".into();
        b.fields[1].update_lock(&p);
        ctx.memory_mut(|m| m.request_focus(text_id(FieldId::Angle)));
        let mut accepted = true;
        frame(&ctx, vec![enter()], |c| {
            accepted = show(c, &mut b, &rects, &p).accepted;
        });
        assert!(!accepted);
        assert!(b.has_error());
        // Focus is requested again for the next pass.
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        assert!(focused(&ctx, FieldId::Angle));
    }

    #[test]
    fn the_polygon_side_box_reports_its_count_instead_of_locking() {
        let ctx = Context::default();
        let mut b = Boxes::default();
        b.sync(&[spec(FieldId::Radius, 10.0), spec(FieldId::Sides, 6.0)]);
        let area = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let rects = layout_boxes(
            &[
                BoxPlace {
                    anchor: Pos2::new(300.0, 300.0),
                    dir: vec2(0.0, -1.0),
                },
                BoxPlace {
                    anchor: Pos2::new(300.0, 400.0),
                    dir: vec2(0.0, 1.0),
                },
            ],
            area,
        );
        let p = params();
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        b.active = 1;
        b.pending_text = "8".into();
        let mut sides = None;
        frame(&ctx, vec![], |c| {
            sides = show(c, &mut b, &rects, &p).sides;
        });
        assert_eq!(sides, Some(8));
        // Out-of-range counts are rejected by the parser.
        b.fields[1].text = "2".into();
        b.fields[1].update_lock(&p);
        assert!(b.fields[1].error.is_some());
    }

    #[test]
    fn unedited_boxes_follow_the_live_value_even_when_focused() {
        let ctx = Context::default();
        let (mut b, rects) = two_boxes();
        let p = params();
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        b.pending_tab = Some(false);
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        assert!(focused(&ctx, FieldId::Length));
        b.sync(&[spec(FieldId::Length, 99.5), spec(FieldId::Angle, 30.0)]);
        assert_eq!(b.fields[0].text, "99.5");
        // Typing over the selection works on the refreshed text.
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        frame(&ctx, vec![Event::Text("3".into())], |c| {
            show(c, &mut b, &rects, &p);
        });
        assert_eq!(b.fields[0].text, "3");
        assert_eq!(b.fields[0].lock, Some(3.0));
    }

    #[test]
    fn the_rectangles_of_the_last_frame_cover_the_pointer() {
        let ctx = Context::default();
        let (mut b, rects) = two_boxes();
        let p = params();
        frame(&ctx, vec![], |c| {
            show(c, &mut b, &rects, &p);
        });
        assert_eq!(b.rects, rects);
        assert!(b.covers(Some(rects[0].center())));
        assert!(!b.covers(Some(Pos2::new(5.0, 5.0))));
    }
}

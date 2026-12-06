//! The headless application the interaction tests drive with synthetic
//! egui input: no window, no GPU.

use crate::app::CadApp;
use crate::sketch_mode::{self, SketchTool};
use cad_doc::FeatureId;
use cad_math::{DVec2, Vec2};
use cad_sketch::{ConstraintKind, Entity, EntityId, Sketch};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
use serde_json::json;

pub(super) const W: f32 = 1600.0;
pub(super) const H: f32 = 1200.0;

pub(super) fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

pub(super) struct Harness {
    pub(super) app: CadApp,
    pub(super) ctx: egui::Context,
    pub(super) rect: Rect,
    pub(super) time: f64,
    pub(super) sketch: FeatureId,
    pub(super) ppp: f32,
    /// Also lay out the panels around the viewport (toolbar, properties...).
    pub(super) panels: bool,
    /// Modifier keys held down (reported to egui when they change).
    pub(super) modifiers: Modifiers,
    pub(super) sent_modifiers: Modifiers,
    /// The text painted in the last frame, with where it was painted.
    pub(super) texts: Vec<(String, Rect)>,
    /// The triangle meshes painted in the last frame (fills, tints).
    pub(super) meshes: Vec<crate::headless::PaintedMesh>,
}

impl Harness {
    pub(super) fn new() -> Self {
        Self::with_ppp(1.0)
    }

    /// A harness on a screen with `ppp` pixels per point; the camera sees
    /// the same part of the plane whatever the scale.
    pub(super) fn with_ppp(ppp: f32) -> Self {
        let mut app = CadApp::headless();
        app.run("sketch.create", json!({"plane": "XY"})).unwrap();
        app.enter_sketch_view();
        app.camera.viewport = DVec2::new(W as f64, H as f64);
        app.camera.distance = 330.0;
        app.look_at_sketch();
        let sketch = app.session.active_sketch.expect("active sketch");
        let mut h = Self {
            app,
            ctx: egui::Context::default(),
            rect: Rect::from_min_size(Pos2::ZERO, vec2(W / ppp, H / ppp)),
            time: 0.0,
            sketch,
            ppp,
            panels: false,
            modifiers: Modifiers::NONE,
            sent_modifiers: Modifiers::NONE,
            texts: Vec::new(),
            meshes: Vec::new(),
        };
        h.frame(vec![]);
        assert_eq!(h.ctx.pixels_per_point(), ppp);
        assert_eq!(h.app.grid_step(), 10.0, "grid step of the test camera");
        h
    }

    /// One egui pass in the order of `CadApp::ui`.
    pub(super) fn frame(&mut self, mut events: Vec<Event>) {
        self.time += 0.03;
        if self.modifiers != self.sent_modifiers {
            events.insert(0, Event::ModifiersChanged(self.modifiers));
            self.sent_modifiers = self.modifiers;
        }
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(W / self.ppp, H / self.ppp),
            )),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut info = egui::ViewportInfo::default();
        info.native_pixels_per_point = Some(self.ppp);
        raw.viewports.insert(egui::ViewportId::ROOT, info);
        sketch_mode::capture_raw_input(&mut self.app, &self.ctx, &mut raw);
        let ctx = self.ctx.clone();
        let app = &mut self.app;
        let panels = self.panels;
        let mut rect = self.rect;
        let out = self.ctx.run_ui(raw, |ui| {
            app.handle_shortcuts(&ctx);
            if panels {
                crate::ui::menu_bar(app, ui);
                crate::ui::toolbar(app, ui);
                crate::ui::status_bar(app, ui);
                crate::ui::timeline(app, ui);
                crate::ui::browser(app, ui);
                crate::ui::properties(app, ui);
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    let ppp = ctx.pixels_per_point();
                    let (r, response) =
                        ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
                    rect = r;
                    app.camera.viewport =
                        DVec2::new((r.width() * ppp) as f64, (r.height() * ppp) as f64);
                    sketch_mode::interact(app, &ctx, &response, r, ppp);
                    let painter = ui.painter().with_clip_rect(r);
                    sketch_mode::draw(app, &ctx, &painter, r, ppp);
                });
            // The command search (Space), Measure and the marking menu, as
            // `CadApp::ui` shows them.
            crate::dialogs::show_palette(app, &ctx);
            crate::measure::show(app, &ctx);
            crate::marking_menu::show(app, &ctx);
            if app.session.document.is_dirty() && app.sketch.drag.is_none() {
                app.session.regenerate();
            }
        });
        self.texts = collect_texts(&out.shapes);
        self.meshes = crate::headless::painted_meshes(&out.shapes);
        out.drop_without_applying_deltas();
        self.rect = rect;
    }

    pub(super) fn pos(&self, uv: Vec2) -> Pos2 {
        let (_, frame) = sketch_mode::active_frame(&self.app).expect("active sketch");
        sketch_mode::to_screen(&self.app, &frame, uv, self.rect, self.ppp).expect("on screen")
    }

    /// The sketch position under a screen position (what the tools see).
    pub(super) fn uv(&self, p: Pos2) -> Vec2 {
        let (_, frame) = sketch_mode::active_frame(&self.app).expect("active sketch");
        let px = DVec2::new(
            ((p.x - self.rect.min.x) * self.ppp) as f64,
            ((p.y - self.rect.min.y) * self.ppp) as f64,
        );
        sketch_mode::uv_at(&self.app, &frame, px).expect("on the sketch plane")
    }

    /// Clicks the first text on screen that reads exactly `text` (a button
    /// label, a menu entry).
    pub(super) fn click_text(&mut self, text: &str) {
        let p = self
            .text_rect(text)
            .unwrap_or_else(|| {
                panic!(
                    "no {text:?} on screen; there is {:?}",
                    self.texts.iter().map(|t| t.0.as_str()).collect::<Vec<_>>()
                )
            })
            .center();
        self.time += 0.6;
        self.frame(vec![Event::PointerMoved(p)]);
        self.button(p, true);
        self.button(p, false);
        self.frame(vec![]);
    }

    /// Where `text` was painted in the last frame.
    pub(super) fn text_rect(&self, text: &str) -> Option<Rect> {
        self.texts.iter().find(|(t, _)| t == text).map(|(_, r)| *r)
    }

    /// Is `text` on screen?
    pub(super) fn shows(&self, text: &str) -> bool {
        self.text_rect(text).is_some()
    }

    /// A right-click at a place of the sketch (no drag in between).
    pub(super) fn right_click(&mut self, uv: Vec2) {
        self.time += 0.6;
        let p = self.pos(uv);
        self.frame(vec![Event::PointerMoved(p)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos: p,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.frame(vec![]);
        self.frame(vec![]);
    }

    pub(super) fn button(&mut self, p: Pos2, pressed: bool) {
        self.frame(vec![Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }

    pub(super) fn move_to(&mut self, uv: Vec2) {
        let p = self.pos(uv);
        self.frame(vec![Event::PointerMoved(p)]);
    }

    pub(super) fn click(&mut self, uv: Vec2) {
        // Clicks far apart in time are never a double-click.
        self.time += 0.6;
        let p = self.pos(uv);
        self.frame(vec![Event::PointerMoved(p)]);
        self.button(p, true);
        self.button(p, false);
        self.frame(vec![]);
    }

    /// A click at a screen position.
    pub(super) fn click_px(&mut self, p: Pos2) {
        self.time += 0.6;
        self.frame(vec![Event::PointerMoved(p)]);
        self.button(p, true);
        self.button(p, false);
        self.frame(vec![]);
    }

    pub(super) fn drag(&mut self, from: Vec2, to: Vec2) {
        let (a, b) = (self.pos(from), self.pos(to));
        self.drag_px(a, b);
    }

    /// A drag between two screen positions: press, six moves along the way,
    /// release.
    pub(super) fn drag_px(&mut self, a: Pos2, b: Pos2) {
        self.frame(vec![Event::PointerMoved(a)]);
        self.button(a, true);
        for i in 1..=6 {
            let t = i as f32 / 6.0;
            self.frame(vec![Event::PointerMoved(a + (b - a) * t)]);
        }
        self.button(b, false);
        self.frame(vec![]);
    }

    /// A click with modifier keys held down (`Modifiers::COMMAND` is Ctrl
    /// or Cmd).
    pub(super) fn click_with(&mut self, uv: Vec2, modifiers: Modifiers) {
        self.modifiers = modifiers;
        self.frame(vec![]);
        self.click(uv);
        self.modifiers = Modifiers::NONE;
        self.frame(vec![]);
    }

    /// A drag with modifier keys held down.
    pub(super) fn drag_with(&mut self, from: Vec2, to: Vec2, modifiers: Modifiers) {
        self.modifiers = modifiers;
        self.frame(vec![]);
        self.drag(from, to);
        self.modifiers = Modifiers::NONE;
        self.frame(vec![]);
    }

    /// A drag along a path of screen positions: the button goes down at the
    /// first one, the pointer moves through the others and the button goes
    /// up at the last.
    pub(super) fn drag_path(&mut self, path: &[Pos2]) {
        let (first, last) = (path[0], path[path.len() - 1]);
        self.frame(vec![Event::PointerMoved(first)]);
        self.button(first, true);
        for p in &path[1..] {
            self.frame(vec![Event::PointerMoved(*p)]);
        }
        self.button(last, false);
        self.frame(vec![]);
    }

    /// A drag along a path of sketch positions.
    pub(super) fn drag_uvs(&mut self, path: &[Vec2]) {
        let px: Vec<Pos2> = path.iter().map(|uv| self.pos(*uv)).collect();
        self.drag_path(&px);
    }

    /// The selected sketch entities.
    pub(super) fn selected(&self) -> Vec<EntityId> {
        self.app.session.selection.sketch_entities.clone()
    }

    pub(super) fn key_event(key: Key, pressed: bool) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    pub(super) fn key(&mut self, key: Key) {
        self.frame(vec![
            Self::key_event(key, true),
            Self::key_event(key, false),
        ]);
        self.frame(vec![]);
    }

    /// A key press with the command modifier (Ctrl, or Cmd on a Mac) held.
    pub(super) fn ctrl(&mut self, key: Key) {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        };
        self.modifiers = Modifiers::COMMAND;
        self.frame(vec![event(true), event(false)]);
        self.frame(vec![]);
        self.modifiers = Modifiers::NONE;
        self.frame(vec![]);
    }

    /// A key press the way a held key delivers it: `repeat` marks the
    /// auto-repeats that follow the first press.
    pub(super) fn key_repeat(&mut self, key: Key, repeat: bool) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: Modifiers::NONE,
        }]);
    }

    /// Typing digits the way the OS reports them: key presses plus text.
    pub(super) fn type_digits(&mut self, s: &str) {
        for c in s.chars() {
            let key = match c {
                '0' => Key::Num0,
                '1' => Key::Num1,
                '2' => Key::Num2,
                '3' => Key::Num3,
                '4' => Key::Num4,
                '5' => Key::Num5,
                '6' => Key::Num6,
                '7' => Key::Num7,
                '8' => Key::Num8,
                '9' => Key::Num9,
                '.' => Key::Period,
                _ => Key::Minus,
            };
            self.frame(vec![
                Self::key_event(key, true),
                Event::Text(c.to_string()),
                Self::key_event(key, false),
            ]);
        }
        self.frame(vec![]);
    }

    pub(super) fn text(&mut self, s: &str) {
        self.frame(vec![Event::Text(s.to_string())]);
        self.frame(vec![]);
    }

    pub(super) fn tool(&mut self, t: SketchTool) {
        self.app.sketch.set_tool(t);
        self.frame(vec![]);
    }

    /// No geometry beyond the sketch's own reference origin point.
    pub(super) fn no_user_entities(&self) -> bool {
        self.sk()
            .entities
            .keys()
            .all(|id| self.sk().is_reference(*id))
    }

    pub(super) fn sk(&self) -> &Sketch {
        &self
            .app
            .session
            .document
            .solved_sketch(self.sketch)
            .expect("solved sketch")
            .sketch
    }

    pub(super) fn kinds(&self) -> Vec<ConstraintKind> {
        self.sk()
            .constraints
            .values()
            .map(|c| c.kind.clone())
            .collect()
    }

    pub(super) fn lines(&self) -> Vec<(EntityId, Vec2, Vec2)> {
        self.sk()
            .entities
            .iter()
            .filter_map(|(id, e)| match e {
                Entity::Line { start, end } => Some((
                    *id,
                    self.sk().point(*start).unwrap(),
                    self.sk().point(*end).unwrap(),
                )),
                _ => None,
            })
            .collect()
    }

    pub(super) fn focused(&self) -> Option<egui::Id> {
        self.ctx.memory(|m| m.focused())
    }

    pub(super) fn undo_depth(&self) -> usize {
        self.app.session.document.undo_depth()
    }
}

/// Positions that went through the (f32) screen and back are good to
/// micrometres.
pub(super) fn close(a: Vec2, b: Vec2) -> bool {
    (a - b).length() < 1e-3
}

/// The strings painted by a frame, with their bounding boxes.
fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
    fn walk(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::epaint::Shape::Text(t) => {
                out.push((t.galley.text().to_string(), t.visual_bounding_rect()))
            }
            egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for s in shapes {
        walk(&s.shape, &mut out);
    }
    out
}

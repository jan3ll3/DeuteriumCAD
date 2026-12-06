//! Cut, copy and paste of sketch geometry in the application: the keys
//! (`Ctrl+X`, `Ctrl+C`, `Ctrl+V`), the entries of the Edit menu and of the
//! right-click menu, the notices in the status bar, and the Move/Copy tool
//! that starts on a pasted selection so the geometry can be dragged into
//! place.
//!
//! The commands `edit.cut`, `edit.copy` and `edit.paste` (cad-api) do the
//! work and keep the clipboard in the session; this module only says when to
//! run them and how to tell the user. The platform integration (winit) turns
//! the chords into [`egui::Event::Cut`], [`egui::Event::Copy`] and
//! [`egui::Event::Paste`] and never reports them as key presses, and it
//! raises `Paste` only while the system clipboard holds text. So a copy also
//! puts the clip, as JSON text, on the system clipboard: that is what makes
//! `Ctrl+V` arrive after a copy, and what pastes between two running
//! instances of the application. A key press with the command modifier is
//! understood as well, for the integrations that report one.

use super::modify::MoveMode;
use crate::app::CadApp;
use cad_api::Clip;
use cad_api::clipboard::{CLIP_FORMAT, LEGACY_CLIP_FORMAT};
use cad_math::Vec2;
use cad_sketch::Sketch;
use egui::{Event, Key};
use serde_json::json;

/// What the clipboard side of the interface remembers between frames.
#[derive(Clone, Debug, Default)]
pub struct ClipUi {
    /// Where the right-click menu was opened (sketch coordinates): its
    /// Paste entry puts the geometry there.
    pub menu_at: Option<Vec2>,
    /// Text for the system clipboard that egui has not been given yet.
    pub os_text: Option<String>,
}

/// A clipboard request made with the keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipKey {
    /// `Ctrl+X`.
    Cut,
    /// `Ctrl+C`.
    Copy,
    /// `Ctrl+V`, with the text the system clipboard held (empty when the
    /// platform reported a key press instead of text).
    Paste(String),
}

/// The clipboard requests among the input events of a frame: at most one of
/// each kind, in the order they came.
pub fn keys(i: &egui::InputState) -> Vec<ClipKey> {
    let mut out: Vec<ClipKey> = Vec::new();
    for e in &i.events {
        let key = match e {
            Event::Cut => ClipKey::Cut,
            Event::Copy => ClipKey::Copy,
            Event::Paste(text) => ClipKey::Paste(text.clone()),
            Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } if modifiers.command && !modifiers.shift && !modifiers.alt => match key {
                Key::X => ClipKey::Cut,
                Key::C => ClipKey::Copy,
                Key::V => ClipKey::Paste(String::new()),
                _ => continue,
            },
            _ => continue,
        };
        if !out
            .iter()
            .any(|k| std::mem::discriminant(k) == std::mem::discriminant(&key))
        {
            out.push(key);
        }
    }
    out
}

/// Runs the clipboard keys of this frame, unless a text box has the keyboard
/// (then they are the box's). Returns whether one was handled: the other
/// shortcuts of the frame are skipped then.
pub fn shortcuts(app: &mut CadApp, ctx: &egui::Context) -> bool {
    flush(app, ctx);
    if ctx.egui_wants_keyboard_input() {
        return false;
    }
    let keys = ctx.input(keys);
    for key in &keys {
        match key {
            ClipKey::Cut => {
                app.sketch_cut();
            }
            ClipKey::Copy => {
                app.sketch_copy();
            }
            ClipKey::Paste(text) => {
                app.adopt_clip_text(text);
                app.sketch_paste(None);
            }
        }
    }
    flush(app, ctx);
    !keys.is_empty()
}

/// Hands the text waiting for the system clipboard to egui.
pub fn flush(app: &mut CadApp, ctx: &egui::Context) {
    if let Some(text) = app.sketch.clip.os_text.take() {
        ctx.copy_text(text);
    }
}

/// Remembers where the right-click menu opened, so that its Paste entry can
/// put the geometry there.
pub fn note_menu_position(app: &mut CadApp, response: &egui::Response) {
    if response.secondary_clicked() {
        app.sketch.clip.menu_at = app.sketch.hover_uv;
    }
}

/// Cut, Copy and Paste in the Edit menu.
pub fn edit_menu(app: &mut CadApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    let (can_copy, can_paste) = (app.can_copy(), app.can_paste());
    let button = |label: &str, shortcut: &str| egui::Button::new(label).shortcut_text(shortcut);
    if ui.add_enabled(can_copy, button("Cut", "Ctrl+X")).clicked() {
        app.sketch_cut();
        ui.close();
    }
    if ui.add_enabled(can_copy, button("Copy", "Ctrl+C")).clicked() {
        app.sketch_copy();
        ui.close();
    }
    if ui
        .add_enabled(can_paste, button("Paste", "Ctrl+V"))
        .clicked()
    {
        app.sketch_paste(None);
        ui.close();
    }
    flush(app, &ctx);
}

fn entities(n: u64) -> String {
    format!("{n} {}", if n == 1 { "entity" } else { "entities" })
}

impl CadApp {
    /// Is there sketch geometry selected that Cut and Copy can take?
    pub fn can_copy(&self) -> bool {
        self.session.active_sketch.is_some()
            && self.sketch_ref().is_some_and(|sk| {
                self.session
                    .selection
                    .sketch_entities
                    .iter()
                    .any(|e| *e != Sketch::ORIGIN && sk.entities.contains_key(e))
            })
    }

    /// Can something be pasted: a clip is on the clipboard and a sketch is
    /// being edited?
    pub fn can_paste(&self) -> bool {
        self.session.active_sketch.is_some() && self.session.clipboard.is_some()
    }

    /// A message in the status bar (in a sketch for a few seconds, as the
    /// other notices).
    fn clip_notice(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.session.active_sketch.is_some() {
            self.sketch.say(text.clone());
        }
        self.status = text;
    }

    /// Copy the selected sketch geometry (`Ctrl+C`, Edit → Copy, the sketch
    /// menu). Returns whether something was copied.
    pub fn sketch_copy(&mut self) -> bool {
        self.clip_take("edit.copy", "Copied", "copy")
    }

    /// Cut the selected sketch geometry (`Ctrl+X`): a copy, then the
    /// deletion, as one undo step.
    pub fn sketch_cut(&mut self) -> bool {
        self.clip_take("edit.cut", "Cut", "cut")
    }

    /// Runs `edit.copy` or `edit.cut` on the selection and says what came
    /// of it (`done` for the notice, `todo` for the hint when nothing is
    /// selected).
    fn clip_take(&mut self, command: &str, done: &str, todo: &str) -> bool {
        // (Selected constraints are no geometry. Anything else that is
        // selected is for the command to refuse: bodies cannot be copied yet.)
        let sel = &self.session.selection;
        if sel.sketch_entities.is_empty()
            && sel.bodies.is_empty()
            && sel.faces.is_empty()
            && sel.edges.is_empty()
            && sel.features.is_empty()
        {
            self.clip_notice(format!("Select sketch geometry to {todo} first"));
            return false;
        }
        match self.run(command, json!({})) {
            Ok(v) => {
                let n = v["copied"].as_u64().or(v["cut"].as_u64()).unwrap_or(0);
                for note in v["notes"].as_array().into_iter().flatten() {
                    if let Some(t) = note.as_str() {
                        self.session.log(t.to_string());
                    }
                }
                // The system clipboard gets the clip as text (see above).
                self.sketch.clip.os_text = self.session.clipboard.as_ref().map(Clip::to_json);
                self.clip_notice(format!("{done} {}", entities(n)));
                true
            }
            Err(e) => {
                self.clip_notice(e.to_string());
                false
            }
        }
    }

    /// Takes a clip that arrived as text from the system clipboard (copied
    /// in another instance of the application) as the clipboard, unless it
    /// is the one this session copied itself or not a clip at all.
    pub fn adopt_clip_text(&mut self, text: &str) {
        let t = text.trim_start();
        if !t.starts_with('{') || !(t.contains(CLIP_FORMAT) || t.contains(LEGACY_CLIP_FORMAT)) {
            return;
        }
        let Ok(mut clip) = Clip::from_json(t) else {
            return;
        };
        if self
            .session
            .clipboard
            .as_ref()
            .is_some_and(|c| c.geometry == clip.geometry)
        {
            return;
        }
        clip.forget_origin();
        self.session.clipboard = Some(clip);
    }

    /// Paste the clipboard into the active sketch (`Ctrl+V`, Edit → Paste,
    /// the sketch menu), with the pasted geometry selected and the Move/Copy
    /// tool started on it so it can be dragged into place. `at` puts the
    /// middle of the geometry there (the menu's click position); without it
    /// the geometry lands where it was copied, except that it is moved aside
    /// by grid steps while it would land on top of geometry that is already
    /// there (a copy pasted onto its source, or a second paste).
    pub fn sketch_paste(&mut self, at: Option<Vec2>) -> bool {
        if self.session.active_sketch.is_none() {
            self.clip_notice("Pasting needs an active sketch");
            return false;
        }
        if self.session.clipboard.is_none() {
            self.clip_notice("Nothing to paste: copy or cut sketch geometry first");
            return false;
        }
        let args = match (at, self.paste_offset()) {
            (Some(p), _) => json!({"at": [p.x, p.y]}),
            (None, Some(o)) => json!({"offset": [o.x, o.y]}),
            (None, None) => json!({}),
        };
        match self.run("edit.paste", args) {
            Ok(v) => {
                for note in v["notes"].as_array().into_iter().flatten() {
                    if let Some(t) = note.as_str() {
                        self.session.log(t.to_string());
                    }
                }
                self.start_move_on_pasted();
                let n = v["pasted"].as_u64().unwrap_or(0);
                self.clip_notice(format!("Pasted {} - drag them into place", entities(n)));
                true
            }
            Err(e) => {
                self.clip_notice(e.to_string());
                false
            }
        }
    }

    /// Where `Ctrl+V` puts the clipboard relative to where it was copied
    /// (`None`: in place): the first grid step down and to the right, then
    /// the next, ... at which the copies do not land on geometry that is
    /// already there (a copy pasted onto its source, a second paste).
    fn paste_offset(&self) -> Option<Vec2> {
        let clip = self.session.clipboard.as_ref()?;
        let step = self.grid_step();
        let tol = self.session.document.tol().linear;
        let offset = clip.free_offset(self.sketch_ref()?, Vec2::new(step, -step), tol);
        (offset != Vec2::ZERO).then_some(offset)
    }

    /// Starts Move/Copy (translating, moving rather than copying) on the
    /// selection, which a paste has just made the pasted geometry.
    fn start_move_on_pasted(&mut self) {
        let opts = &mut self.sketch.modify.opts;
        opts.move_mode = MoveMode::Translate;
        opts.copy = false;
        let pasted = self.session.selection.sketch_entities.clone();
        super::modify::start_move_with(self, &pasted, None);
    }
}

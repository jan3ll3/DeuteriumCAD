//! Keyboard shortcuts the user can change ("Change Shortcut…" on
//! a tool's right-click menu, in the ribbon and in the command search).
//!
//! A binding ties a [`Chord`] to an id: a `cad-api` command name
//! (`model.extrude`, `sketch.line`), a command-search extra
//! (`extra:save_as`), a ribbon application action (`app:Appearance`) or one
//! of the sketch selection modes (`sketch.select_window`). The defaults are
//! the keys of `DEFAULTS`; the user's changes are kept as overrides per id and stored
//! with the window layout ([`crate::ui_layout::UiLayout`]).
//!
//! Space (the command search), Esc, Delete and the clipboard keys are fixed:
//! they are listed but cannot be changed.
//!
//! Ids live in one of two scopes: sketch ids (`sketch.*`, the sketch
//! constraints) act while a sketch is edited, every other id everywhere. A
//! key can carry one id of each scope (M is Move in a sketch and Move/Copy
//! in the model); assigning a key takes it away from the id of the same
//! scope that had it. In model mode a sketch tool's key asks for a plane
//! and starts the tool in the new sketch, unless the key also runs a model
//! command.

use crate::app::CadApp;
use std::collections::BTreeMap;

/// A key with its modifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Chord {
    /// Ctrl (Cmd on macOS).
    pub ctrl: bool,
    /// Alt (Option).
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// The key.
    pub key: egui::Key,
}

impl Chord {
    /// A key without modifiers.
    pub fn plain(key: egui::Key) -> Self {
        Self {
            ctrl: false,
            alt: false,
            shift: false,
            key,
        }
    }

    /// Parses "Ctrl+Shift+S", "Home", "Del", "1".
    pub fn parse(s: &str) -> Option<Self> {
        let mut c = Self::plain(egui::Key::A);
        let mut key = None;
        for part in s.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "cmd" | "command" => c.ctrl = true,
                "alt" | "option" => c.alt = true,
                "shift" => c.shift = true,
                "del" => key = Some(egui::Key::Delete),
                _ => key = Some(egui::Key::from_name(part)?),
            }
        }
        c.key = key?;
        Some(c)
    }

    /// "Ctrl+Shift+S", as menus and tooltips show it.
    pub fn label(&self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push_str("Ctrl+");
        }
        if self.alt {
            s.push_str("Alt+");
        }
        if self.shift {
            s.push_str("Shift+");
        }
        s.push_str(match self.key {
            egui::Key::Delete => "Del",
            egui::Key::Escape => "Esc",
            k => k.name(),
        });
        s
    }

    /// The chord pressed this frame, if any, and whether it is a repeat of
    /// a held key. Modifier keys alone are not chords.
    pub fn pressed(i: &egui::InputState) -> Option<(Chord, bool)> {
        i.events.iter().find_map(|e| match e {
            egui::Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } => Some((
                Chord {
                    ctrl: modifiers.command || modifiers.ctrl,
                    alt: modifiers.alt,
                    shift: modifiers.shift,
                    key: *key,
                },
                *repeat,
            )),
            _ => None,
        })
    }

    /// Keys the user cannot assign: Space (search), Esc, Delete,
    /// Backspace, Enter, Tab and the clipboard chords.
    pub fn reserved(&self) -> Option<&'static str> {
        let plain = !self.ctrl && !self.alt;
        match self.key {
            egui::Key::Space if plain => Some("Space opens the command search"),
            egui::Key::Escape => Some("Esc cancels"),
            egui::Key::Delete | egui::Key::Backspace if plain => Some("Delete deletes"),
            egui::Key::Enter | egui::Key::Tab if plain => {
                Some("Enter and Tab belong to dialogs and value boxes")
            }
            egui::Key::X | egui::Key::C | egui::Key::V if self.ctrl && !self.alt && !self.shift => {
                Some("Ctrl+X, Ctrl+C and Ctrl+V are cut, copy and paste")
            }
            _ => None,
        }
    }
}

/// The default shortcuts: `(id, chord)`, an id may have several keys (the
/// first is the one shown).
pub const DEFAULTS: &[(&str, &str)] = &[
    ("model.extrude", "E"),
    ("model.press_pull", "Q"),
    ("model.move", "M"),
    ("model.hole", "H"),
    ("inspect.measure", "I"),
    ("assemble.joint", "J"),
    ("assemble.as_built_joint", "Shift+J"),
    ("model.fillet", "F"),
    ("view.fit", "F6"),
    ("view.orient", "Home"),
    ("body.visibility", "V"),
    ("app:Appearance", "A"),
    ("document.undo", "Ctrl+Z"),
    ("document.redo", "Ctrl+Y"),
    ("document.redo", "Ctrl+Shift+Z"),
    ("document.save", "Ctrl+S"),
    ("extra:save_as", "Ctrl+Shift+S"),
    ("document.open", "Ctrl+O"),
    ("document.new", "Ctrl+N"),
    ("document.regenerate", "Ctrl+B"),
    ("select.all", "Ctrl+A"),
    ("extra:data_panel", "Ctrl+Alt+P"),
    ("sketch.line", "L"),
    ("sketch.rectangle", "R"),
    ("sketch.circle", "C"),
    ("sketch.project", "P"),
    ("sketch.set_dimension", "D"),
    ("sketch.trim", "T"),
    ("sketch.offset", "O"),
    ("sketch.move", "M"),
    ("sketch.construction", "X"),
    ("sketch.select_window", "1"),
    ("sketch.select_freeform", "2"),
    ("sketch.select_paint", "3"),
    ("form:box", "Ctrl+1"),
    ("form:frame", "Ctrl+2"),
    ("form:smooth", "Ctrl+3"),
];

/// Keys that cannot be changed, as the shortcut list shows them.
pub const FIXED: &[(&str, &str)] = &[
    ("Space", "Command search"),
    ("Esc", "Cancel the tool, dialog or selection"),
    ("Del", "Delete the selection"),
    ("Ctrl+X / Ctrl+C / Ctrl+V", "Sketch: cut / copy / paste"),
];

/// Ids that share the binding of another id (the same key does the same
/// thing on whatever is selected).
const ALIASES: &[(&str, &str)] = &[
    ("sketch.visibility", "body.visibility"),
    ("feature.visibility", "body.visibility"),
];

/// Ids whose key repeats while held.
const REPEATS: &[&str] = &["document.undo", "document.redo"];

/// Fixed labels of ids bound to fixed keys.
fn fixed_label(id: &str) -> Option<&'static str> {
    match id {
        "sketch.delete" | "feature.delete" | "body.delete" | "edit.delete" | "app:Delete" => {
            Some("Del")
        }
        "edit.cut" => Some("Ctrl+X"),
        "edit.copy" => Some("Ctrl+C"),
        "edit.paste" => Some("Ctrl+V"),
        "sketch.select" => Some("Esc"),
        _ => None,
    }
}

/// Where an id's key acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// While a sketch is edited (and, for a sketch tool, in model mode when
    /// no model id has the key: it starts a sketch).
    Sketch,
    /// Everywhere.
    Global,
}

/// The scope of an id.
pub fn scope(id: &str) -> Scope {
    if id.starts_with("sketch.") || id.starts_with("extra:constrain:") {
        Scope::Sketch
    } else {
        Scope::Global
    }
}

fn canonical(id: &str) -> &str {
    ALIASES
        .iter()
        .find(|(a, _)| *a == id)
        .map_or(id, |(_, to)| to)
}

/// The shortcuts: the defaults with the user's changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Keymap {
    /// Per id, the keys that replace its defaults (empty: no key).
    overrides: BTreeMap<String, Vec<Chord>>,
}

impl Keymap {
    /// The keys of an id, the shown one first.
    pub fn chords(&self, id: &str) -> Vec<Chord> {
        let id = canonical(id);
        if let Some(c) = self.overrides.get(id) {
            return c.clone();
        }
        default_chords(id)
    }

    /// The key shown for an id ("" when it has none).
    pub fn label(&self, id: &str) -> String {
        if let Some(l) = fixed_label(id) {
            return l.into();
        }
        self.chords(id)
            .first()
            .map(Chord::label)
            .unwrap_or_default()
    }

    /// Can the id's key be changed?
    pub fn editable(id: &str) -> bool {
        fixed_label(id).is_none()
    }

    /// Has the user changed the id's keys?
    pub fn is_custom(&self, id: &str) -> bool {
        self.overrides.contains_key(canonical(id))
    }

    /// Every id with a key or a change, in id order.
    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = DEFAULTS.iter().map(|(id, _)| id.to_string()).collect();
        ids.extend(self.overrides.keys().cloned());
        ids.sort();
        ids.dedup();
        ids
    }

    /// The ids bound to a chord, sketch ids first.
    pub fn ids_for(&self, chord: Chord) -> Vec<String> {
        let mut out: Vec<String> = self
            .ids()
            .into_iter()
            .filter(|id| self.chords(id).contains(&chord))
            .collect();
        out.sort_by_key(|id| scope(id) != Scope::Sketch);
        out
    }

    /// The ids that would lose `chord` if `id` took it: those of the same
    /// scope that have it.
    pub fn conflicts(&self, id: &str, chord: Chord) -> Vec<String> {
        let id = canonical(id);
        self.ids_for(chord)
            .into_iter()
            .filter(|other| other != id && scope(other) == scope(id))
            .collect()
    }

    /// Gives `id` the key `chord` (its only key), taking it from the ids of
    /// the same scope that had it. Returns those ids.
    pub fn assign(&mut self, id: &str, chord: Chord) -> Vec<String> {
        let id = canonical(id).to_string();
        let taken = self.conflicts(&id, chord);
        for other in &taken {
            let keep: Vec<Chord> = self
                .chords(other)
                .into_iter()
                .filter(|c| *c != chord)
                .collect();
            self.set(other, keep);
        }
        self.set(&id, vec![chord]);
        taken
    }

    /// Removes the id's keys.
    pub fn remove(&mut self, id: &str) {
        self.set(canonical(id), Vec::new());
    }

    /// Gives the id its default keys back (and takes them from ids of the
    /// same scope that were given them since).
    pub fn reset(&mut self, id: &str) {
        let id = canonical(id).to_string();
        self.overrides.remove(&id);
        for chord in default_chords(&id) {
            for other in self.conflicts(&id, chord) {
                let keep: Vec<Chord> = self
                    .chords(&other)
                    .into_iter()
                    .filter(|c| *c != chord)
                    .collect();
                self.set(&other, keep);
            }
        }
    }

    /// Back to the default keys.
    pub fn reset_all(&mut self) {
        self.overrides.clear();
    }

    fn set(&mut self, id: &str, chords: Vec<Chord>) {
        if chords == default_chords(id) {
            self.overrides.remove(id);
        } else {
            self.overrides.insert(id.to_string(), chords);
        }
    }

    /// The changes, for storage: id → labels (empty: no key).
    pub fn to_stored(&self) -> BTreeMap<String, Vec<String>> {
        self.overrides
            .iter()
            .map(|(id, c)| (id.clone(), c.iter().map(Chord::label).collect()))
            .collect()
    }

    /// The keymap of stored changes (unreadable keys are dropped).
    pub fn from_stored(stored: &BTreeMap<String, Vec<String>>) -> Self {
        let mut k = Self::default();
        for (id, labels) in stored {
            let chords = labels.iter().filter_map(|l| Chord::parse(l)).collect();
            k.set(id, chords);
        }
        k
    }
}

fn default_chords(id: &str) -> Vec<Chord> {
    DEFAULTS
        .iter()
        .filter(|(d, _)| *d == id)
        .filter_map(|(_, c)| Chord::parse(c))
        .collect()
}

/// The default key of an id ("" when it has none).
pub fn default_label(id: &str) -> String {
    Keymap::default().label(id)
}

/// The name of an id as the user knows it: the command's title, the
/// search entry's or the ribbon tool's name.
pub fn title(id: &str) -> String {
    match id {
        "sketch.select_window" => return "Window Selection".into(),
        "sketch.select_freeform" => return "Freeform Selection".into(),
        "sketch.select_paint" => return "Paint Selection".into(),
        "view.orient" => return "Home View".into(),
        "app:Parameters" => return "Change Parameters".into(),
        "form:box" => return "Box Display (Form)".into(),
        "form:frame" => return "Control Frame Display (Form)".into(),
        "form:smooth" => return "Smooth Display (Form)".into(),
        _ => {}
    }
    if let Some(action) = id.strip_prefix("extra:") {
        return crate::dialogs::extra_title(action).unwrap_or(action).into();
    }
    if let Some(a) = id.strip_prefix("app:") {
        return crate::ui_design::app_entry(id)
            .map(|e| e.name.to_string())
            .unwrap_or_else(|| a.to_string());
    }
    cad_api::find_command(id).map_or_else(|| id.to_string(), |c| c.title.to_string())
}

/// The id of a ribbon or menu action (`None`: it has no key of its own).
pub fn id_of(action: crate::ui::Action) -> Option<String> {
    use crate::sketch_mode::SketchTool;
    use crate::ui::Action;
    Some(match action {
        Action::Tool(SketchTool::Select) => "sketch.select".into(),
        Action::Tool(SketchTool::Dimension) => "sketch.set_dimension".into(),
        Action::Tool(t) => t.command()?.0.to_string(),
        Action::Chamfer(_) => "sketch.chamfer".into(),
        Action::Parameters => "app:Parameters".into(),
        Action::Command(name) => name.to_string(),
        Action::App(a) => app_id(a),
        Action::Unavailable => return None,
    })
}

/// The id of a ribbon application action.
pub fn app_id(a: crate::ui_design::AppAction) -> String {
    use crate::ui_design::AppAction;
    match a {
        AppAction::Extrude => "model.extrude".into(),
        AppAction::Measure => "inspect.measure".into(),
        AppAction::Delete => "body.delete".into(),
        other => format!("app:{other:?}"),
    }
}

impl CadApp {
    /// Runs the shortcut pressed this frame. Returns whether one ran.
    pub(crate) fn run_shortcut(&mut self, ctx: &egui::Context) -> bool {
        let Some((chord, repeat)) = ctx.input(Chord::pressed) else {
            return false;
        };
        let in_sketch = self.session.active_sketch.is_some();
        let mut ids = self.keymap.ids_for(chord);
        if !in_sketch {
            // Model ids first; a sketch tool's key then starts a sketch.
            ids.sort_by_key(|id| scope(id) == Scope::Sketch);
        }
        for id in ids {
            if repeat && !REPEATS.contains(&id.as_str()) {
                continue;
            }
            if self.run_binding(ctx, &id) {
                return true;
            }
        }
        false
    }

    /// Does what the key of `id` does; `false` when it does not apply now.
    pub(crate) fn run_binding(&mut self, ctx: &egui::Context, id: &str) -> bool {
        use crate::sketch_mode::SelectMode;
        use serde_json::json;
        let in_sketch = self.session.active_sketch.is_some();
        match id {
            "view.fit" => crate::view_gizmo::fit(self, true),
            "view.orient" => crate::view_gizmo::go_home(self, true),
            "inspect.measure" => crate::measure::toggle(self),
            "body.visibility" => {
                if in_sketch {
                    return false;
                }
                self.toggle_selection_visibility();
            }
            "document.undo" | "document.redo" => {
                let _ = self.run(id, json!({}));
            }
            "document.save" => self.save(false),
            "document.open" => self.open_dialog(),
            "document.new" => {
                let _ = self.run("document.new", json!({}));
                self.fit_view();
            }
            // In a tool dialog's body field: every visible body of its kind.
            "select.all" => {
                if !crate::tool_dialog::select_all_field(self) {
                    self.select_all();
                }
            }
            "app:Parameters" => crate::ui::run_action(self, crate::ui::Action::Parameters),
            // FORM > UTILITIES > Display Mode, while a form is edited.
            "form:box" | "form:frame" | "form:smooth" => {
                if self.form.is_none() {
                    return false;
                }
                let mode = crate::form::FormDisplay::parse(&id[5..]);
                crate::form::set_display(self, mode);
            }
            "model.extrude" => self.start_extrude(),
            // Fillet is a model tool: its key does nothing in a sketch.
            "model.fillet" if in_sketch => return false,
            "sketch.construction" if in_sketch => self.sketch_toggle_construction(),
            "sketch.select_window" if in_sketch => self.sketch.set_select_mode(SelectMode::Window),
            "sketch.select_freeform" if in_sketch => {
                self.sketch.set_select_mode(SelectMode::Freeform)
            }
            "sketch.select_paint" if in_sketch => self.sketch.set_select_mode(SelectMode::Paint),
            _ => {
                if let Some(tool) = sketch_tool(id) {
                    if !tool.is_wired() {
                        return false;
                    }
                    if in_sketch && matches!(id, "sketch.intersect" | "sketch.include") {
                        // Their own modes, not Project's family mode.
                        self.sketch.set_tool(tool);
                    } else if in_sketch {
                        self.sketch.activate(tool);
                    } else if self.dialog.is_none() {
                        // Spec 1.1: pick a plane, then the tool starts in
                        // the new sketch, in the mode used last.
                        let t = self.sketch.modes.recall(tool);
                        self.begin_sketch_with(t);
                    } else {
                        return false;
                    }
                } else if scope(id) == Scope::Sketch && !in_sketch {
                    return false;
                } else if let Some(action) = id.strip_prefix("extra:") {
                    crate::dialogs::run_extra(self, ctx, action);
                } else if id.starts_with("app:") {
                    let Some(e) = crate::ui_design::app_entry(id) else {
                        return false;
                    };
                    crate::ui::run_action(self, e.action);
                } else {
                    let Some(spec) = cad_api::find_command(id) else {
                        return false;
                    };
                    if !spec.applies(&self.session.contexts()) {
                        return false;
                    }
                    crate::dialogs::run_named(self, id);
                }
            }
        }
        true
    }
}

/// The sketch tool an id starts (the Dimension tool included).
fn sketch_tool(id: &str) -> Option<crate::sketch_mode::SketchTool> {
    use crate::sketch_mode::SketchTool;
    match id {
        "sketch.set_dimension" => Some(SketchTool::Dimension),
        _ => SketchTool::from_command(id),
    }
}

/// The Change Shortcut dialog: press a key to give the tool.
#[derive(Clone, Debug, PartialEq)]
pub struct ShortcutEditor {
    /// The id whose key changes.
    pub id: String,
    /// Its name.
    pub title: String,
    /// The chord pressed, waiting for Assign.
    pub captured: Option<Chord>,
    /// Why the pressed key cannot be used.
    pub refused: Option<&'static str>,
}

impl ShortcutEditor {
    /// The dialog for an id.
    pub fn new(id: &str) -> Self {
        Self {
            id: canonical(id).to_string(),
            title: title(id),
            captured: None,
            refused: None,
        }
    }

    /// Takes the key pressed this frame. Returns `true` when Esc was
    /// pressed (the dialog closes).
    pub fn capture(&mut self, i: &egui::InputState) -> bool {
        let Some((chord, _)) = Chord::pressed(i) else {
            return false;
        };
        if chord.key == egui::Key::Escape && !chord.ctrl && !chord.alt && !chord.shift {
            return true;
        }
        if chord.key == egui::Key::Enter && self.captured.is_some() {
            return false;
        }
        match chord.reserved() {
            Some(why) => {
                self.refused = Some(why);
                self.captured = None;
            }
            None => {
                self.refused = None;
                self.captured = Some(chord);
            }
        }
        false
    }
}

/// The right-click menu of a tool (ribbon button, menu row, search row):
/// Change Shortcut…, Remove Shortcut, Reset Shortcut.
pub fn context_menu(app: &mut CadApp, ui: &mut egui::Ui, id: &str) {
    let label = app.keymap.label(id);
    if !Keymap::editable(id) {
        ui.label(format!("Shortcut: {label} (fixed)"));
        return;
    }
    let text = if label.is_empty() {
        "Change Shortcut…".to_string()
    } else {
        format!("Change Shortcut…  ({label})")
    };
    let r = ui.button(text);
    crate::ui::mark(ui, ("shortcut_menu", "change"), r.rect);
    if r.clicked() {
        app.shortcut_editor = Some(ShortcutEditor::new(id));
        ui.close();
    }
    let r = ui.add_enabled(!label.is_empty(), egui::Button::new("Remove Shortcut"));
    crate::ui::mark(ui, ("shortcut_menu", "remove"), r.rect);
    if r.clicked() {
        app.keymap.remove(id);
        app.status = format!("{}: no shortcut", title(id));
        ui.close();
    }
    let r = ui.add_enabled(
        app.keymap.is_custom(id),
        egui::Button::new("Reset Shortcut"),
    );
    crate::ui::mark(ui, ("shortcut_menu", "reset"), r.rect);
    if r.clicked() {
        app.keymap.reset(id);
        let l = app.keymap.label(id);
        app.status = if l.is_empty() {
            format!("{}: no shortcut", title(id))
        } else {
            format!("{}: shortcut {l}", title(id))
        };
        ui.close();
    }
}

/// Applies the editor's choice.
pub fn assign(app: &mut CadApp, id: &str, chord: Chord) {
    let taken = app.keymap.assign(id, chord);
    let mut s = format!("{}: shortcut {}", title(id), chord.label());
    if !taken.is_empty() {
        let names: Vec<String> = taken.iter().map(|t| title(t)).collect();
        s.push_str(&format!(" (removed from {})", names.join(", ")));
    }
    app.status = s;
}

/// Draws the Change Shortcut dialog while it is open.
pub fn show_editor(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut ed) = app.shortcut_editor.take() else {
        return;
    };
    if ctx.input(|i| ed.capture(i)) {
        return;
    }
    let mut keep = true;
    let mut assign_now = ctx.input(|i| i.key_pressed(egui::Key::Enter)) && ed.captured.is_some();
    egui::Window::new("Change Shortcut")
        .id(egui::Id::new("change_shortcut"))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, -60.0])
        .show(ctx, |ui| {
            ui.label(egui::RichText::new(&ed.title).strong());
            let current = app.keymap.label(&ed.id);
            ui.label(format!(
                "Current: {}",
                if current.is_empty() { "none" } else { &current }
            ));
            ui.add_space(6.0);
            let shown = ed
                .captured
                .map(|c| c.label())
                .unwrap_or_else(|| "Press a key or a combination…".into());
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_min_width(260.0);
                ui.label(egui::RichText::new(shown).monospace().size(16.0));
            });
            if let Some(why) = ed.refused {
                ui.colored_label(egui::Color32::from_rgb(230, 120, 90), why);
            }
            if let Some(c) = ed.captured {
                let taken = app.keymap.conflicts(&ed.id, c);
                if !taken.is_empty() {
                    let names: Vec<String> = taken.iter().map(|t| title(t)).collect();
                    ui.colored_label(
                        egui::Color32::from_rgb(230, 190, 90),
                        format!(
                            "{} is used by {}; it moves here.",
                            c.label(),
                            names.join(", ")
                        ),
                    );
                }
                let other: Vec<String> = app
                    .keymap
                    .ids_for(c)
                    .into_iter()
                    .filter(|o| *o != ed.id && scope(o) != scope(&ed.id))
                    .map(|o| title(&o))
                    .collect();
                if !other.is_empty() {
                    let where_ = if scope(&ed.id) == Scope::Sketch {
                        "outside sketches"
                    } else {
                        "in sketches"
                    };
                    ui.label(
                        egui::RichText::new(format!(
                            "{} keeps it {where_}: {}",
                            c.label(),
                            other.join(", ")
                        ))
                        .weak(),
                    );
                }
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let r = ui.add_enabled(ed.captured.is_some(), egui::Button::new("Assign"));
                crate::ui::mark(ui, ("change_shortcut", "assign"), r.rect);
                assign_now |= r.clicked();
                let r = ui.button("Remove");
                crate::ui::mark(ui, ("change_shortcut", "remove"), r.rect);
                if r.clicked() {
                    app.keymap.remove(&ed.id);
                    app.status = format!("{}: no shortcut", ed.title);
                    keep = false;
                }
                let r = ui.add_enabled(app.keymap.is_custom(&ed.id), egui::Button::new("Reset"));
                crate::ui::mark(ui, ("change_shortcut", "reset"), r.rect);
                if r.clicked() {
                    app.keymap.reset(&ed.id);
                    keep = false;
                }
                let r = ui.button("Cancel");
                crate::ui::mark(ui, ("change_shortcut", "cancel"), r.rect);
                if r.clicked() {
                    keep = false;
                }
            });
        });
    if assign_now && let Some(c) = ed.captured {
        assign(app, &ed.id.clone(), c);
        keep = false;
    }
    if keep {
        app.shortcut_editor = Some(ed);
    }
}

/// Help > Keyboard Shortcuts: every key, each with Change…; the fixed
/// keys and the mouse below. Returns whether the window stays open.
pub fn shortcuts_window(app: &mut CadApp, ctx: &egui::Context) -> bool {
    let mut open = true;
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Dialog, "keyboard_shortcuts");
    egui::Window::new("Keyboard Shortcuts")
        .id(egui::Id::new("keyboard_shortcuts"))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .default_height(460.0)
        .show(ctx, |ui| {
            ui.label(
                egui::RichText::new(
                    "Right-click a tool in the ribbon, a menu or the command search to \
                     change its key.",
                )
                .weak(),
            );
            ui.horizontal(|ui| {
                let r = ui.add_enabled(
                    app.keymap != Keymap::default(),
                    egui::Button::new("Reset All to Default Keys"),
                );
                crate::ui::mark(ui, ("keyboard_shortcuts", "reset_all"), r.rect);
                if r.clicked() {
                    app.keymap.reset_all();
                    app.status = "Keyboard shortcuts reset".into();
                }
            });
            ui.separator();
            let mut rows: Vec<(String, String, String)> = app
                .keymap
                .ids()
                .into_iter()
                .map(|id| {
                    let keys: Vec<String> =
                        app.keymap.chords(&id).iter().map(Chord::label).collect();
                    (title(&id), keys.join(" / "), id)
                })
                .collect();
            rows.sort_by(|a, b| a.0.cmp(&b.0));
            egui::ScrollArea::vertical()
                .max_height(360.0)
                .show(ui, |ui| {
                    egui::Grid::new("shortcut_rows")
                        .num_columns(3)
                        .spacing([16.0, 4.0])
                        .striped(true)
                        .show(ui, |ui| {
                            for (name, keys, id) in &rows {
                                let where_ = if scope(id) == Scope::Sketch {
                                    "Sketch: "
                                } else {
                                    ""
                                };
                                ui.label(format!("{where_}{name}"));
                                let text = if keys.is_empty() { "none" } else { keys };
                                let mut t = egui::RichText::new(text).monospace();
                                if app.keymap.is_custom(id) {
                                    t = t.strong();
                                }
                                ui.label(t);
                                let r = ui.small_button("Change…");
                                crate::ui::mark(ui, ("keyboard_shortcuts", id.as_str()), r.rect);
                                if r.clicked() {
                                    app.shortcut_editor = Some(ShortcutEditor::new(id));
                                }
                                ui.end_row();
                            }
                            for (k, v) in FIXED.iter().chain(MOUSE) {
                                ui.label(*v);
                                ui.label(egui::RichText::new(*k).monospace().weak());
                                ui.label("");
                                ui.end_row();
                            }
                        });
                });
        });
    open
}

/// The mouse, as the shortcut list shows it.
const MOUSE: &[(&str, &str)] = &[
    ("Middle drag", "Pan"),
    ("Shift + middle drag, right drag", "Orbit"),
    ("Scroll", "Zoom"),
    ("Sketch: Tab / Enter", "Next value box / finish the entity"),
    (
        "Sketch: right-click",
        "Menu: repeat, OK / cancel, tools, constraints",
    ),
];

#[cfg(test)]
mod tests;

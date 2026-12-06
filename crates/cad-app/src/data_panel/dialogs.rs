//! The dialogs of the library (`docs/behaviour/data-panel.md` §3, §4,
//! §8): **Save** (Name and a Location tree with New Folder / New Project),
//! **Save Version** (Version Description and Milestone), **Save As Latest**
//! and **Promote** (a warning, then the same fields), **Create Milestone** /
//! **Edit Milestone**, and **Move** / **Copy To** (a location tree). Each
//! runs one `library.*` command on OK (or Enter); Cancel and Esc close it.
//! A refused name or a clash is the command's message, shown in the dialog.

use super::{InlineEdit, MILESTONE, WARN, hub_rows, list};
use crate::app::CadApp;
use crate::dialogs::Dialog;
use crate::icons::{self, Icon};
use crate::ui::mark;
use egui::RichText;
use serde_json::{Value, json};
use std::collections::HashMap;

/// A dialog of the library.
#[derive(Clone, Debug)]
pub enum LibraryDialog {
    /// Save (first save) and Save As.
    Save(SaveDialog),
    /// Save Version, Save As Latest, Promote.
    Version(VersionDialog),
    /// Create Milestone / Edit Milestone.
    Milestone(MilestoneDialog),
    /// Move / Copy To.
    MoveCopy(MoveCopyDialog),
}

/// A project or folder of a location tree.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Node {
    name: String,
    path: String,
    project: bool,
}

/// The projects and folders of a hub, opened lazily; one is selected.
#[derive(Clone, Debug)]
pub struct LocationTree {
    /// The hub.
    pub hub: String,
    /// The selected project or folder ("" when none).
    pub selected: String,
    /// A folder that may not be chosen, with everything in it (what is
    /// being moved).
    pub exclude: Option<String>,
    nodes: HashMap<String, Result<Vec<Node>, String>>,
    /// A new project or folder being named under the tree.
    pub creating: Option<(bool, InlineEdit)>,
}

impl LocationTree {
    /// The tree of `hub` with `selected` chosen (and its parents open).
    pub fn new(hub: &str, selected: &str, exclude: Option<String>) -> Self {
        Self {
            hub: hub.to_string(),
            selected: selected.to_string(),
            exclude,
            nodes: HashMap::new(),
            creating: None,
        }
    }

    /// Forgets what was read (after a new folder or project).
    pub fn invalidate(&mut self) {
        self.nodes.clear();
    }

    fn children(&mut self, app: &mut CadApp, path: &str) -> Result<Vec<Node>, String> {
        if let Some(n) = self.nodes.get(path) {
            return n.clone();
        }
        let exclude = self.exclude.clone();
        let r = list(app, &self.hub, path).map(|items| {
            items
                .into_iter()
                .filter(|i| !i.is_design())
                .filter(|i| {
                    exclude
                        .as_ref()
                        .is_none_or(|x| i.path != *x && !i.path.starts_with(&format!("{x}/")))
                })
                .map(|i| Node {
                    project: matches!(i.kind, super::ItemKind::Project { .. }),
                    name: i.name,
                    path: i.path,
                })
                .collect()
        });
        self.nodes.insert(path.to_string(), r.clone());
        r
    }

    /// The tree in a scroll area.
    pub fn show(&mut self, app: &mut CadApp, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            egui::ScrollArea::vertical()
                .max_height(200.0)
                .min_scrolled_height(120.0)
                .auto_shrink([false, true])
                .show(ui, |ui| match self.children(app, "") {
                    Err(e) => {
                        ui.label(RichText::new(e).color(WARN));
                    }
                    Ok(v) if v.is_empty() => {
                        ui.label(RichText::new("No projects yet: New Project makes one.").weak());
                    }
                    Ok(v) => {
                        for n in v {
                            self.node(app, ui, &n);
                        }
                    }
                });
        });
    }

    fn node(&mut self, app: &mut CadApp, ui: &mut egui::Ui, n: &Node) {
        let id = ui.make_persistent_id(("library_location", &self.hub, &n.path));
        // The selected location and its parents start open.
        let reveal = self.selected == n.path || self.selected.starts_with(&format!("{}/", n.path));
        let state =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, reveal);
        let mut clicked = false;
        let selected = self.selected == n.path;
        let header = state.show_header(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
            let ic = if n.project {
                Icon::LibraryProject
            } else {
                Icon::Folder
            };
            icons::paint(ui.painter(), rect, ic, ui.visuals().text_color());
            let r = ui.selectable_label(selected, &n.name);
            mark(ui, ("library_location", n.path.clone()), r.rect);
            clicked = r.clicked();
        });
        header.body(|ui| {
            if let Ok(kids) = self.children(app, &n.path) {
                for k in kids {
                    self.node(app, ui, &k);
                }
            }
        });
        if clicked {
            self.selected = n.path.clone();
        }
    }

    /// The **New Folder** and **New Project** buttons with their name field;
    /// a new item is selected. Returns an error to show.
    pub fn new_buttons(&mut self, app: &mut CadApp, ui: &mut egui::Ui) -> Option<String> {
        let mut error = None;
        ui.horizontal(|ui| {
            let r = ui.add_enabled(!self.selected.is_empty(), egui::Button::new("New Folder"));
            mark(ui, ("library_dialog", "new_folder".to_string()), r.rect);
            if r.on_hover_text("A new folder in the selected project or folder")
                .on_disabled_hover_text("Select a project or folder first")
                .clicked()
            {
                self.creating = Some((false, InlineEdit::new(&self.selected, "")));
            }
            let r = ui.button("New Project");
            mark(ui, ("library_dialog", "new_project".to_string()), r.rect);
            if r.clicked() {
                self.creating = Some((true, InlineEdit::new("", "")));
            }
        });
        if let Some((project, edit)) = &mut self.creating {
            let project = *project;
            let mut done = None;
            ui.horizontal(|ui| {
                ui.label(if project {
                    "Project name"
                } else {
                    "Folder name"
                });
                let r = ui.add(
                    egui::TextEdit::singleline(&mut edit.text)
                        .desired_width(160.0)
                        .id_salt("library_dialog_new"),
                );
                mark(ui, ("library_dialog", "new_name".to_string()), r.rect);
                if edit.focus {
                    r.request_focus();
                    edit.focus = false;
                }
                let (enter, esc) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::Enter),
                        i.key_pressed(egui::Key::Escape),
                    )
                });
                if r.lost_focus() && esc {
                    done = Some(false);
                } else if (r.lost_focus() && enter) || ui.button("Create").clicked() {
                    done = Some(true);
                }
            });
            match done {
                Some(true) => {
                    let name = edit.text.trim().to_string();
                    let (cmd, args) = if project {
                        (
                            "library.new_project",
                            json!({"hub": self.hub, "name": name}),
                        )
                    } else {
                        (
                            "library.new_folder",
                            json!({"hub": self.hub, "path": edit.path, "name": name}),
                        )
                    };
                    match app.run(cmd, args) {
                        Ok(v) => {
                            self.selected = v["entry"]["path"].as_str().unwrap_or_default().into();
                            self.creating = None;
                            self.invalidate();
                            app.data_panel.mark_stale();
                        }
                        Err(e) => {
                            error = Some(e.to_string());
                            edit.focus = true;
                        }
                    }
                }
                Some(false) => self.creating = None,
                None => {}
            }
        }
        error
    }

    /// Is a name being typed (Enter belongs to it, not to OK)?
    pub fn typing(&self) -> bool {
        self.creating.is_some()
    }
}

/// The Save dialog: a first save (`library.save`) or Save As
/// (`library.save_as`).
#[derive(Clone, Debug)]
pub struct SaveDialog {
    /// Save As (a new design from the open document).
    pub save_as: bool,
    /// The design name.
    pub name: String,
    /// Where it goes.
    pub tree: LocationTree,
    /// The hubs that can be used.
    pub hubs: Vec<String>,
    /// The last error.
    pub error: Option<String>,
    focus: bool,
}

/// What the Version dialog does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionMode {
    /// Save Version: `library.save`.
    Save,
    /// Save As Latest of an out-of-date document: `library.save_as_latest`.
    SaveAsLatest,
    /// Promote a version: `library.promote`.
    Promote {
        /// Hub.
        hub: String,
        /// Design.
        path: String,
        /// The version promoted.
        version: u32,
    },
}

/// Save Version, Save As Latest and Promote: a Version Description and an
/// optional Milestone with its name.
#[derive(Clone, Debug)]
pub struct VersionDialog {
    /// What OK does.
    pub mode: VersionMode,
    /// Version Description.
    pub description: String,
    /// Milestone check box.
    pub milestone: bool,
    /// Milestone name.
    pub milestone_name: String,
    /// The text above the fields.
    pub message: String,
    /// A warning (Save As Latest, Promote).
    pub warning: Option<String>,
    /// The last error.
    pub error: Option<String>,
    focus: bool,
}

/// Create Milestone / Edit Milestone on a version.
#[derive(Clone, Debug)]
pub struct MilestoneDialog {
    /// Hub.
    pub hub: String,
    /// Design.
    pub path: String,
    /// Version.
    pub version: u32,
    /// The version is a milestone already.
    pub editing: bool,
    /// Milestone name.
    pub name: String,
    /// Version description.
    pub description: String,
    /// The last error.
    pub error: Option<String>,
    focus: bool,
}

/// Move… / Copy… of a folder or design.
#[derive(Clone, Debug)]
pub struct MoveCopyDialog {
    /// Copy (else move).
    pub copy: bool,
    /// Hub.
    pub hub: String,
    /// What is moved or copied.
    pub path: String,
    /// The copy's name.
    pub name: String,
    /// The destination.
    pub tree: LocationTree,
    /// The last error.
    pub error: Option<String>,
}

fn parent_of(path: &str) -> &str {
    path.rsplit_once('/').map(|p| p.0).unwrap_or_default()
}

fn name_of(path: &str) -> &str {
    path.rsplit_once('/').map(|p| p.1).unwrap_or(path)
}

/// Opens the Save dialog (Save As when `save_as`).
pub fn open_save(app: &mut CadApp, save_as: bool) {
    let hubs: Vec<String> = hub_rows(app)
        .into_iter()
        .filter(|h| h.ok)
        .map(|h| h.name)
        .collect();
    let design = super::open_design(app);
    // The hub: the open design's, else the panel's tab, else the first.
    let hub = design
        .as_ref()
        .map(|d| d.0.clone())
        .filter(|h| hubs.contains(h))
        .or_else(|| app.data_panel.hub.clone().filter(|h| hubs.contains(h)))
        .or_else(|| hubs.first().cloned())
        .unwrap_or_default();
    // The location: where the panel is, else the open design's folder, else
    // the first project.
    let mut location = String::new();
    if app.data_panel.hub.as_deref() == Some(hub.as_str()) && !app.data_panel.location.is_empty() {
        location = app.data_panel.location_path();
    } else if let Some(d) = design.as_ref().filter(|d| d.0 == hub) {
        location = parent_of(&d.1).to_string();
    } else if !hub.is_empty()
        && let Ok(items) = list(app, &hub, "")
        && let Some(first) = items.first()
    {
        location = first.path.clone();
    }
    let base = match &design {
        Some(d) => name_of(&d.1).to_string(),
        None => app.session.document.name().to_string(),
    };
    let name = if save_as {
        format!("{base} copy")
    } else {
        base
    };
    app.dialog = Some(Dialog::Library(Box::new(LibraryDialog::Save(SaveDialog {
        save_as,
        name,
        tree: LocationTree::new(&hub, &location, None),
        hubs,
        error: None,
        focus: true,
    }))));
}

/// Opens Save Version, Save As Latest or Promote.
pub fn open_version(app: &mut CadApp, mode: VersionMode) {
    let d = app.session.library.design.clone();
    let (message, warning) = match &mode {
        VersionMode::Save => {
            let next = d.as_ref().map(|d| d.latest + 1).unwrap_or(1);
            let name = d.as_ref().map(|d| d.name().to_string()).unwrap_or_default();
            (format!("Saves {name} as v{next}."), None)
        }
        VersionMode::SaveAsLatest => {
            let (v, latest, name) = d
                .as_ref()
                .map(|d| (d.version, d.latest, d.name().to_string()))
                .unwrap_or_default();
            (
                format!(
                    "v{v} of {name} is open, but the latest version is v{latest}: saving makes what is open v{}.",
                    latest + 1
                ),
                Some(format!(
                    "The new version will not contain changes introduced by any newer versions (v{} to v{latest}).",
                    v + 1
                )),
            )
        }
        VersionMode::Promote { path, version, hub } => {
            let latest = super::versions(app, hub, path)
                .ok()
                .and_then(|v| v.first().map(|v| v.number))
                .unwrap_or(*version);
            (
                format!(
                    "Promote makes v{version} of {} the latest version, as v{}.",
                    name_of(path),
                    latest + 1
                ),
                Some(format!(
                    "The new version will not contain changes introduced by any newer versions (v{} to v{latest}); they stay in the history.",
                    version + 1
                )),
            )
        }
    };
    app.dialog = Some(Dialog::Library(Box::new(LibraryDialog::Version(
        VersionDialog {
            mode,
            description: String::new(),
            milestone: false,
            milestone_name: String::new(),
            message,
            warning,
            error: None,
            focus: true,
        },
    ))));
}

/// Opens Create Milestone (`milestone` is `None`) or Edit Milestone.
pub fn open_milestone(
    app: &mut CadApp,
    hub: String,
    path: String,
    version: u32,
    milestone: Option<String>,
    description: String,
) {
    app.dialog = Some(Dialog::Library(Box::new(LibraryDialog::Milestone(
        MilestoneDialog {
            hub,
            path,
            version,
            editing: milestone.is_some(),
            name: milestone.unwrap_or_default(),
            description,
            error: None,
            focus: true,
        },
    ))));
}

/// Opens Move… or Copy… for a folder or design.
pub fn open_move_copy(app: &mut CadApp, hub: String, path: String, copy: bool) {
    let parent = parent_of(&path).to_string();
    let name = if copy {
        format!("{} copy", name_of(&path))
    } else {
        name_of(&path).to_string()
    };
    let exclude = (!copy).then(|| path.clone());
    app.dialog = Some(Dialog::Library(Box::new(LibraryDialog::MoveCopy(
        MoveCopyDialog {
            copy,
            tree: LocationTree::new(&hub, &parent, exclude),
            hub,
            path,
            name,
            error: None,
        },
    ))));
}

fn window(
    ctx: &egui::Context,
    title: impl Into<egui::WidgetText>,
    id: &str,
) -> egui::Window<'static> {
    egui::Window::new(title)
        .id(egui::Id::new(("library_dialog", id)))
        .collapsible(false)
        .resizable(false)
        .default_width(380.0)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
}

/// OK and Cancel; returns (ok, cancel).
fn buttons(ui: &mut egui::Ui, ok_label: &str, ok_enabled: bool) -> (bool, bool) {
    let mut out = (false, false);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let r = ui.add_enabled(ok_enabled, egui::Button::new(ok_label));
        mark(ui, ("library_dialog", "ok".to_string()), r.rect);
        out.0 = r.clicked();
        let r = ui.button("Cancel");
        mark(ui, ("library_dialog", "cancel".to_string()), r.rect);
        out.1 = r.clicked();
    });
    out
}

fn error_line(ui: &mut egui::Ui, error: &Option<String>) {
    if let Some(e) = error {
        ui.colored_label(egui::Color32::from_rgb(255, 120, 100), e.as_str());
    }
}

/// Enter and Esc this frame.
fn keys(ui: &egui::Ui) -> (bool, bool) {
    ui.input(|i| {
        (
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
        )
    })
}

fn field(ui: &mut egui::Ui, text: &mut String, key: &str, focus: &mut bool) -> egui::Response {
    let r = ui.add(
        egui::TextEdit::singleline(text)
            .desired_width(240.0)
            .id_salt(("library_dialog_field", key.to_string())),
    );
    mark(ui, ("library_dialog", key.to_string()), r.rect);
    if std::mem::take(focus) {
        r.request_focus();
    }
    r
}

/// Shows a library dialog; false when it closed.
pub fn show(app: &mut CadApp, ctx: &egui::Context, d: &mut LibraryDialog) -> bool {
    match d {
        LibraryDialog::Save(s) => save_window(app, ctx, s),
        LibraryDialog::Version(v) => version_window(app, ctx, v),
        LibraryDialog::Milestone(m) => milestone_window(app, ctx, m),
        LibraryDialog::MoveCopy(m) => move_copy_window(app, ctx, m),
    }
}

fn save_window(app: &mut CadApp, ctx: &egui::Context, s: &mut SaveDialog) -> bool {
    let mut open = true;
    let (mut ok, mut cancel, mut to_file, mut prefs) = (false, false, false, false);
    let title = if s.save_as { "Save As" } else { "Save" };
    window(ctx, title, "save").open(&mut open).show(ctx, |ui| {
        if s.hubs.is_empty() {
            ui.label(RichText::new("No library hub can be used.").color(WARN));
            ui.label("Add a folder in Edit > Preferences > Library, or save to a plain file.");
            ui.horizontal(|ui| {
                prefs = ui.button("Preferences…").clicked();
                to_file = ui.button("Save to File…").clicked();
                cancel = ui.button("Cancel").clicked();
            });
            return;
        }
        egui::Grid::new("library_save")
            .num_columns(2)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                ui.label("Name");
                field(ui, &mut s.name, "name", &mut s.focus);
                ui.end_row();
                if s.hubs.len() > 1 {
                    ui.label("Hub");
                    let mut hub = s.tree.hub.clone();
                    egui::ComboBox::from_id_salt("library_save_hub")
                        .selected_text(&hub)
                        .show_ui(ui, |ui| {
                            for h in &s.hubs {
                                ui.selectable_value(&mut hub, h.clone(), h);
                            }
                        });
                    if hub != s.tree.hub {
                        s.tree = LocationTree::new(&hub, "", None);
                    }
                    ui.end_row();
                }
                ui.label("Location");
                ui.label(if s.tree.selected.is_empty() {
                    RichText::new("choose a project or folder").weak()
                } else {
                    RichText::new(&s.tree.selected).strong()
                });
                ui.end_row();
            });
        s.tree.show(app, ui);
        // Enter and Esc belong to a name being typed in the tree.
        let typing = s.tree.typing();
        if let Some(e) = s.tree.new_buttons(app, ui) {
            s.error = Some(e);
        }
        error_line(ui, &s.error);
        let ready = !s.name.trim().is_empty() && !s.tree.selected.is_empty();
        (ok, cancel) = buttons(ui, "Save", ready);
        let (enter, esc) = keys(ui);
        if enter && ready && !typing {
            ok = true;
        }
        if esc && !typing {
            cancel = true;
        }
        ui.horizontal(|ui| {
            to_file = ui
                .small_button("Save to File…")
                .on_hover_text("Save a plain .cadt file outside the library")
                .clicked();
        });
    });
    if prefs {
        app.dialog = Some(Dialog::preferences(crate::dialogs::PrefsPage::Library));
        return false;
    }
    if to_file {
        app.save_to_file();
        return false;
    }
    if cancel || !open {
        return false;
    }
    if !ok {
        return true;
    }
    let path = format!("{}/{}", s.tree.selected, s.name.trim());
    let cmd = if s.save_as {
        "library.save_as"
    } else {
        "library.save"
    };
    match app.run(cmd, json!({"hub": s.tree.hub, "path": path})) {
        Ok(v) => {
            saved(app, &v);
            false
        }
        Err(e) => {
            s.error = Some(e.to_string());
            // Back to the field, to fix what was refused.
            s.focus = true;
            true
        }
    }
}

/// After a save: the status bar and the panel.
fn saved(app: &mut CadApp, v: &Value) {
    let d = &v["design"];
    app.status = format!(
        "Saved {} {}",
        d["name"].as_str().unwrap_or_default(),
        v["version"]["label"].as_str().unwrap_or_default()
    );
    app.data_panel.mark_stale();
}

fn version_window(app: &mut CadApp, ctx: &egui::Context, v: &mut VersionDialog) -> bool {
    let mut open = true;
    let (mut ok, mut cancel) = (false, false);
    let (title, ok_label) = match &v.mode {
        VersionMode::Save => ("Save Version".to_string(), "Save"),
        VersionMode::SaveAsLatest => ("Save As Latest".to_string(), "Save As Latest"),
        VersionMode::Promote { version, .. } => (format!("Promote v{version}"), "Promote"),
    };
    window(ctx, title, "version")
        .open(&mut open)
        .show(ctx, |ui| {
            ui.label(&v.message);
            if let Some(w) = &v.warning {
                ui.label(RichText::new(w).color(WARN));
            }
            ui.add_space(4.0);
            egui::Grid::new("library_version")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Version Description");
                    field(ui, &mut v.description, "description", &mut v.focus);
                    ui.end_row();
                    ui.label("");
                    let r = ui.checkbox(&mut v.milestone, "Milestone");
                    mark(ui, ("library_dialog", "milestone".to_string()), r.rect);
                    ui.end_row();
                    ui.label("Milestone name");
                    ui.add_enabled_ui(v.milestone, |ui| {
                        let mut no_focus = false;
                        field(ui, &mut v.milestone_name, "milestone_name", &mut no_focus);
                    });
                    ui.end_row();
                });
            error_line(ui, &v.error);
            (ok, cancel) = buttons(ui, ok_label, true);
            let (enter, esc) = keys(ui);
            ok |= enter;
            cancel |= esc;
        });
    if cancel || !open {
        return false;
    }
    if !ok {
        return true;
    }
    let mut args = json!({"description": v.description.trim()});
    if v.milestone {
        args["milestone"] = json!(v.milestone_name.trim());
    }
    let cmd = match &v.mode {
        VersionMode::Save => "library.save",
        VersionMode::SaveAsLatest => "library.save_as_latest",
        VersionMode::Promote { hub, path, version } => {
            args["hub"] = json!(hub);
            args["path"] = json!(path);
            args["version"] = json!(version);
            "library.promote"
        }
    };
    match app.run(cmd, args) {
        Ok(r) => {
            if let VersionMode::Promote { path, version, .. } = &v.mode {
                app.status = format!(
                    "Promoted v{version} of {} as {}",
                    name_of(path),
                    r["version"]["label"].as_str().unwrap_or_default()
                );
                app.data_panel.mark_stale();
            } else {
                saved(app, &r);
            }
            false
        }
        Err(e) => {
            v.error = Some(e.to_string());
            // Back to the field, to fix what was refused.
            v.focus = true;
            true
        }
    }
}

fn milestone_window(app: &mut CadApp, ctx: &egui::Context, m: &mut MilestoneDialog) -> bool {
    let mut open = true;
    let (mut ok, mut cancel, mut remove) = (false, false, false);
    let title = if m.editing {
        "Edit Milestone"
    } else {
        "Create Milestone"
    };
    window(ctx, title, "milestone")
        .open(&mut open)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                icons::paint(ui.painter(), rect, Icon::Milestone, MILESTONE);
                ui.label(format!("v{} of {}", m.version, name_of(&m.path)));
            });
            egui::Grid::new("library_milestone")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Milestone name");
                    field(ui, &mut m.name, "milestone_name", &mut m.focus);
                    ui.end_row();
                    ui.label("Version Description");
                    let mut no_focus = false;
                    field(ui, &mut m.description, "description", &mut no_focus);
                    ui.end_row();
                });
            error_line(ui, &m.error);
            (ok, cancel) = buttons(ui, "OK", true);
            if m.editing {
                remove = ui
                    .small_button("Remove Milestone")
                    .on_hover_text("The version stays; only the flag goes")
                    .clicked();
            }
            let (enter, esc) = keys(ui);
            ok |= enter;
            cancel |= esc;
        });
    if cancel || !open {
        return false;
    }
    if !(ok || remove) {
        return true;
    }
    let mut args = json!({
        "hub": m.hub,
        "path": m.path,
        "version": m.version,
        "description": m.description.trim(),
    });
    if remove {
        args["clear"] = json!(true);
    } else {
        args["name"] = json!(m.name.trim());
    }
    match app.run("library.set_milestone", args) {
        Ok(_) => {
            app.status = if remove {
                format!("v{} is no longer a milestone", m.version)
            } else {
                format!("v{} is a milestone", m.version)
            };
            app.data_panel.mark_stale();
            false
        }
        Err(e) => {
            m.error = Some(e.to_string());
            true
        }
    }
}

fn move_copy_window(app: &mut CadApp, ctx: &egui::Context, m: &mut MoveCopyDialog) -> bool {
    let mut open = true;
    let (mut ok, mut cancel) = (false, false);
    let title = if m.copy {
        format!("Copy {} To", name_of(&m.path))
    } else {
        format!("Move {}", name_of(&m.path))
    };
    window(ctx, title, "move_copy")
        .open(&mut open)
        .show(ctx, |ui| {
            if m.copy {
                ui.horizontal(|ui| {
                    ui.label("Name");
                    let mut no_focus = false;
                    field(ui, &mut m.name, "name", &mut no_focus);
                });
            }
            ui.label(if m.tree.selected.is_empty() {
                RichText::new("Choose a project or folder").weak()
            } else {
                RichText::new(format!("To {}", m.tree.selected)).strong()
            });
            m.tree.show(app, ui);
            // Enter and Esc belong to a name being typed in the tree.
            let typing = m.tree.typing();
            if let Some(e) = m.tree.new_buttons(app, ui) {
                m.error = Some(e);
            }
            error_line(ui, &m.error);
            let ready = !m.tree.selected.is_empty() && (!m.copy || !m.name.trim().is_empty());
            (ok, cancel) = buttons(ui, if m.copy { "Copy" } else { "Move" }, ready);
            let (enter, esc) = keys(ui);
            if enter && ready && !typing {
                ok = true;
            }
            if esc && !typing {
                cancel = true;
            }
        });
    if cancel || !open {
        return false;
    }
    if !ok {
        return true;
    }
    let (cmd, mut args) = if m.copy {
        ("library.copy", json!({"name": m.name.trim()}))
    } else {
        ("library.move", json!({}))
    };
    args["hub"] = json!(m.hub);
    args["path"] = json!(m.path);
    args["to"] = json!(m.tree.selected);
    match app.run(cmd, args) {
        Ok(v) => {
            app.status = format!(
                "{} {} to {}",
                if m.copy { "Copied" } else { "Moved" },
                name_of(&m.path),
                m.tree.selected
            );
            app.data_panel.selected = v["entry"]["path"].as_str().map(str::to_string);
            app.data_panel.mark_stale();
            false
        }
        Err(e) => {
            m.error = Some(e.to_string());
            true
        }
    }
}

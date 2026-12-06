//! The Data Panel (`docs/behaviour/data-panel.md` §1, §8): a
//! slide-out panel at the left of the window, ahead of the browser, that
//! shows the library.
//!
//! One tab per hub (`library.hubs`; a hub that cannot be used shows its
//! problem in its tab). At a hub's root the panel lists the projects, pinned
//! first, with **Pin** / **Unpin** on hover and **New Project**; a
//! double-click enters a project. Inside a project: a back arrow and the
//! breadcrumbs (Home, project, folders), **New Folder** and **Upload**, the
//! folders and then the designs (name, `vN`, a milestone flag when the
//! latest version is one, an arrow that opens the version list), and the
//! project's **Trash** at the bottom. The search box filters by name: the
//! projects at the root, every folder and design of the project inside one.
//! Right-click menus offer Open, Rename (in place), Move…, Copy… and Move to
//! Trash; projects offer Pin, Rename and Move to Trash. Everything goes
//! through the `library.*` commands, so a refused name or a clash is the
//! command's message, shown at the bottom of the panel and in the status bar.
//!
//! Toggled by the grid icon at the left of the menu bar, View > Data Panel
//! and Ctrl+Alt+P; whether it is open and its width are part of
//! [`crate::ui_layout::UiLayout`]. The dialogs of the library (Save, Save
//! Version, Save As Latest, Promote, Milestone, Move / Copy To) are in
//! [`dialogs`].

pub mod dialogs;
#[cfg(test)]
mod tests;

use crate::app::{CadApp, colors};
use crate::icons::{self, Icon};
use crate::ui::mark;
use egui::{Color32, RichText};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;

/// Id of the panel (its width lives in egui's memory under it).
pub const PANEL_ID: &str = "data_panel";
/// Width of the panel the first time it opens.
pub const DEFAULT_WIDTH: f32 = 290.0;
/// Name of the hub made on first run.
pub const DEFAULT_HUB: &str = "Local";

/// Height of a one-line row.
const ROW_H: f32 = 24.0;
/// Height of a version or trash row (two lines).
const ROW2_H: f32 = 38.0;
/// Edge of a row's icon.
const ICON: f32 = 16.0;
/// Indent of the version rows under their design.
const VERSION_INDENT: f32 = 22.0;
/// How often the panel reads the library again on its own (other sessions
/// and agents may change it), in seconds.
const REFRESH_SECONDS: f64 = 3.0;
/// Most entries a search walks through.
const SEARCH_LIMIT: usize = 2000;

/// Colour of an error or warning.
pub const WARN: Color32 = Color32::from_rgb(255, 170, 90);
/// Colour of the milestone flag.
pub const MILESTONE: Color32 = Color32::from_rgb(240, 190, 70);

/// The folder of the hub made on first run: `DEUTERIUMCAD_LIBRARY` (or the
/// older `CADTOOL_LIBRARY`) when set, else `<home>/Documents/DeuteriumCAD
/// Library`, or the `cadtool Library` folder of an older build when only
/// that one exists.
pub fn default_library_dir() -> Option<PathBuf> {
    if let Some(p) =
        std::env::var_os("DEUTERIUMCAD_LIBRARY").or_else(|| std::env::var_os("CADTOOL_LIBRARY"))
    {
        return Some(PathBuf::from(p));
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let documents = PathBuf::from(home).join("Documents");
    let dir = documents.join("DeuteriumCAD Library");
    let legacy = documents.join("cadtool Library");
    Some(if !dir.exists() && legacy.is_dir() {
        legacy
    } else {
        dir
    })
}

/// A hub as `library.hubs` reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubRow {
    /// Tab name.
    pub name: String,
    /// Folder (a Google Drive hub: its root folder's name).
    pub path: String,
    /// `folder` or `gdrive`.
    pub kind: String,
    /// The Google account of a Drive hub.
    pub account: Option<String>,
    /// Can it be used?
    pub ok: bool,
    /// Why not.
    pub error: Option<String>,
}

/// What a listed entry is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ItemKind {
    /// A project (at the hub root).
    Project {
        /// Listed first.
        pinned: bool,
    },
    /// A folder.
    Folder,
    /// A design.
    Design {
        /// The latest version's number.
        latest: u32,
        /// Is the latest version a milestone?
        milestone: bool,
    },
}

/// One entry of a listing (`library.list`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Its name.
    pub name: String,
    /// `Project/Folder/Name`.
    pub path: String,
    /// What it is.
    pub kind: ItemKind,
    /// Last change, formatted.
    pub updated: String,
}

impl Item {
    fn of(v: &Value) -> Option<Item> {
        let kind = match v["kind"].as_str()? {
            "project" => ItemKind::Project {
                pinned: v["pinned"].as_bool().unwrap_or(false),
            },
            "folder" => ItemKind::Folder,
            "design" => ItemKind::Design {
                latest: v["latest"].as_u64().unwrap_or(0) as u32,
                milestone: v["milestone"].as_bool().unwrap_or(false),
            },
            _ => return None,
        };
        Some(Item {
            name: v["name"].as_str()?.to_string(),
            path: v["path"].as_str()?.to_string(),
            kind,
            updated: v["updated_text"].as_str().unwrap_or_default().to_string(),
        })
    }

    fn is_design(&self) -> bool {
        matches!(self.kind, ItemKind::Design { .. })
    }
}

/// One version of a design (`library.versions`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionRow {
    /// `v1` is 1.
    pub number: u32,
    /// Version description.
    pub description: String,
    /// Milestone name when it is a milestone.
    pub milestone: Option<String>,
    /// Who saved it.
    pub author: String,
    /// When, formatted.
    pub time: String,
    /// The version a promoted version repeats.
    pub promoted_from: Option<u32>,
    /// Bytes the version occupies in the hub (0 when the hub cannot say).
    pub size: u64,
}

impl VersionRow {
    fn of(v: &Value) -> Option<VersionRow> {
        Some(VersionRow {
            number: v["number"].as_u64()? as u32,
            description: v["description"].as_str().unwrap_or_default().to_string(),
            milestone: v["milestone"].as_str().map(str::to_string),
            author: v["author"].as_str().unwrap_or_default().to_string(),
            time: v["time_text"].as_str().unwrap_or_default().to_string(),
            promoted_from: v["promoted_from"].as_u64().map(|n| n as u32),
            size: v["size"].as_u64().unwrap_or(0),
        })
    }
}

/// One item of a project's trash (`library.trash_list`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashRow {
    /// The item.
    pub item: Item,
    /// Where it was (what Restore and Delete forever take).
    pub original: String,
    /// When it was trashed, formatted.
    pub trashed: String,
}

/// A name being typed in the panel: a rename in place, or a new project or
/// folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InlineEdit {
    /// The item renamed, or the parent of the new folder ("" for a project).
    pub path: String,
    /// The text typed.
    pub text: String,
    /// Give the field the keyboard on the next frame.
    pub focus: bool,
}

impl InlineEdit {
    fn new(path: &str, text: &str) -> Self {
        Self {
            path: path.to_string(),
            text: text.to_string(),
            focus: true,
        }
    }
}

/// State of the Data Panel.
#[derive(Debug)]
pub struct DataPanel {
    /// Shown.
    pub open: bool,
    /// Width in points (kept with the layout).
    pub width: f32,
    /// The tab: a hub name.
    pub hub: Option<String>,
    /// Where the panel is in the hub: empty for the project list, else the
    /// project and folders.
    pub location: Vec<String>,
    /// The search box.
    pub search: String,
    /// The project's trash is shown instead of its contents.
    pub show_trash: bool,
    /// Designs whose version list is open.
    pub expanded: BTreeSet<String>,
    /// The highlighted row.
    pub selected: Option<String>,
    /// A rename in place.
    pub rename: Option<InlineEdit>,
    /// A new project (`path` empty) or folder being named.
    pub creating: Option<InlineEdit>,
    /// A trashed item waiting for "Delete forever?" to be confirmed.
    pub confirm_delete: Option<String>,
    /// The last command's error.
    pub notice: Option<String>,
    hubs: Vec<HubRow>,
    entries: Result<Vec<Item>, String>,
    found: Vec<Item>,
    trash: Vec<TrashRow>,
    versions: HashMap<String, Vec<VersionRow>>,
    stale: bool,
    refreshed: f64,
    design_hub: Option<String>,
    title: String,
    /// What restores each Google Drive hub (kept with the hub list).
    pub drive: HashMap<String, DriveCreds>,
    /// A Google sign-in waiting for the browser.
    pub login: Option<DriveLogin>,
}

impl Default for DataPanel {
    fn default() -> Self {
        Self {
            open: false,
            width: DEFAULT_WIDTH,
            hub: None,
            location: Vec::new(),
            search: String::new(),
            show_trash: false,
            expanded: BTreeSet::new(),
            selected: None,
            rename: None,
            creating: None,
            confirm_delete: None,
            notice: None,
            hubs: Vec::new(),
            entries: Ok(Vec::new()),
            found: Vec::new(),
            trash: Vec::new(),
            versions: HashMap::new(),
            stale: true,
            refreshed: f64::NEG_INFINITY,
            design_hub: None,
            title: String::new(),
            drive: HashMap::new(),
            login: None,
        }
    }
}

impl DataPanel {
    /// Shows or hides the panel.
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.stale = true;
    }

    /// Reads the library again on the next frame.
    pub fn mark_stale(&mut self) {
        self.stale = true;
    }

    /// The hubs as last read.
    #[cfg(test)]
    pub fn hubs(&self) -> &[HubRow] {
        &self.hubs
    }

    /// The listing of the location as last read.
    #[cfg(test)]
    pub fn entries(&self) -> Result<&[Item], &str> {
        match &self.entries {
            Ok(v) => Ok(v),
            Err(e) => Err(e),
        }
    }

    /// The location as a library path.
    pub fn location_path(&self) -> String {
        self.location.join("/")
    }

    /// Goes to `location` of the current hub.
    pub fn go(&mut self, location: Vec<String>) {
        self.location = location;
        self.show_trash = false;
        self.search.clear();
        self.creating = None;
        self.rename = None;
        self.confirm_delete = None;
        self.stale = true;
    }

    /// Switches to the tab of `hub`, at its project list.
    pub fn select_hub(&mut self, hub: &str) {
        if self.hub.as_deref() != Some(hub) {
            self.hub = Some(hub.to_string());
            self.expanded.clear();
            self.selected = None;
            self.go(Vec::new());
        }
    }
}

/// Runs a command that only reads: no status bar message, nothing logged
/// when it fails.
fn query(app: &mut CadApp, name: &str, args: Value) -> Result<Value, String> {
    let log = app.session.log.len();
    let r = cad_api::execute(&mut app.session, name, &args).map_err(|e| e.to_string());
    app.session.log.truncate(log);
    r
}

/// The hubs of the session (`library.hubs`).
pub fn hub_rows(app: &mut CadApp) -> Vec<HubRow> {
    let Ok(v) = query(app, "library.hubs", json!({})) else {
        return Vec::new();
    };
    v["hubs"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|h| {
                    Some(HubRow {
                        name: h["name"].as_str()?.to_string(),
                        path: h["path"].as_str().unwrap_or_default().to_string(),
                        kind: h["kind"].as_str().unwrap_or("folder").to_string(),
                        account: h["account"]
                            .as_str()
                            .filter(|a| !a.is_empty())
                            .map(str::to_string),
                        ok: h["ok"].as_bool().unwrap_or(false),
                        error: h["error"].as_str().map(str::to_string),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The entries of `path` in `hub`.
fn list(app: &mut CadApp, hub: &str, path: &str) -> Result<Vec<Item>, String> {
    let v = query(app, "library.list", json!({"hub": hub, "path": path}))?;
    Ok(v["entries"]
        .as_array()
        .map(|a| a.iter().filter_map(Item::of).collect())
        .unwrap_or_default())
}

/// The versions of a design, newest first.
pub fn versions(app: &mut CadApp, hub: &str, path: &str) -> Result<Vec<VersionRow>, String> {
    let v = query(app, "library.versions", json!({"hub": hub, "path": path}))?;
    let mut rows: Vec<VersionRow> = v["versions"]
        .as_array()
        .map(|a| a.iter().filter_map(VersionRow::of).collect())
        .unwrap_or_default();
    rows.reverse();
    Ok(rows)
}

/// Runs a command that changes the library; its error goes to the panel's
/// notice (and, by [`CadApp::run`], to the status bar).
fn act(app: &mut CadApp, name: &str, args: Value) -> Option<Value> {
    let r = app.run(name, args);
    app.data_panel.stale = true;
    match r {
        Ok(v) => {
            app.data_panel.notice = None;
            Some(v)
        }
        Err(e) => {
            app.data_panel.notice = Some(e.to_string());
            None
        }
    }
}

/// The open document's place in the library: hub, path, version, latest.
pub fn open_design(app: &CadApp) -> Option<(String, String, u32, u32)> {
    app.session
        .library
        .design
        .as_ref()
        .map(|d| (d.hub.clone(), d.path.to_string(), d.version, d.latest))
}

/// Reads the hubs, the listing, the trash and the open version lists again.
pub fn refresh(app: &mut CadApp, now: f64) {
    let hubs = hub_rows(app);
    let design_hub = app.session.library.design.as_ref().map(|d| d.hub.clone());
    let design_parent = app
        .session
        .library
        .design
        .as_ref()
        .map(|d| d.path.parent().0)
        .unwrap_or_default();
    let dp = &mut app.data_panel;
    dp.stale = false;
    dp.refreshed = now;
    // The tab follows the open document when it moves to another hub (a
    // first save, an open from another tab).
    if design_hub != dp.design_hub {
        if let Some(h) = &design_hub
            && dp.hub.as_ref() != Some(h)
        {
            dp.hub = Some(h.clone());
            dp.expanded.clear();
            dp.go(design_parent);
            dp.stale = false;
        }
        dp.design_hub = design_hub;
    }
    if dp
        .hub
        .as_ref()
        .is_none_or(|h| !hubs.iter().any(|x| &x.name == h))
    {
        dp.hub = hubs.first().map(|h| h.name.clone());
        dp.location.clear();
        dp.expanded.clear();
        dp.show_trash = false;
    }
    dp.hubs = hubs;
    let Some(hub) = dp.hub.clone() else {
        dp.entries = Ok(Vec::new());
        return;
    };
    let row = dp.hubs.iter().find(|h| h.name == hub).cloned();
    if let Some(r) = row.filter(|r| !r.ok) {
        app.data_panel.entries = Err(r.error.unwrap_or_else(|| "cannot be used".into()));
        return;
    }
    let location = app.data_panel.location_path();
    let mut entries = list(app, &hub, &location);
    if entries.is_err() && !location.is_empty() {
        // The folder went away (renamed, moved, trashed elsewhere).
        app.data_panel.go(Vec::new());
        app.data_panel.stale = false;
        entries = list(app, &hub, "");
    }
    app.data_panel.entries = entries;
    // The project's trash.
    let project = app.data_panel.location.first().cloned();
    app.data_panel.trash = match (&project, app.data_panel.show_trash) {
        (Some(p), true) => query(app, "library.trash_list", json!({"hub": hub, "project": p}))
            .map(|v| {
                v["entries"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|t| {
                                Some(TrashRow {
                                    item: Item::of(t)?,
                                    original: t["original"].as_str()?.to_string(),
                                    trashed: t["trashed_text"]
                                        .as_str()
                                        .unwrap_or_default()
                                        .to_string(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    // The open version lists.
    let expanded: Vec<String> = app.data_panel.expanded.iter().cloned().collect();
    let mut lists = HashMap::new();
    for path in expanded {
        match versions(app, &hub, &path) {
            Ok(v) => {
                lists.insert(path, v);
            }
            Err(_) => {
                app.data_panel.expanded.remove(&path);
            }
        }
    }
    app.data_panel.versions = lists;
    // The search inside a project walks all of it.
    app.data_panel.found.clear();
    let query_text = app.data_panel.search.trim().to_lowercase();
    if let Some(p) = project
        && !query_text.is_empty()
    {
        let mut todo = vec![p];
        let mut seen = 0;
        while let Some(dir) = todo.pop() {
            let Ok(items) = list(app, &hub, &dir) else {
                continue;
            };
            for it in items {
                seen += 1;
                if it.kind == ItemKind::Folder {
                    todo.push(it.path.clone());
                }
                if it.name.to_lowercase().contains(&query_text) {
                    app.data_panel.found.push(it);
                }
            }
            if seen > SEARCH_LIMIT {
                break;
            }
        }
        app.data_panel.found.sort_by(|a, b| {
            a.is_design()
                .cmp(&b.is_design())
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
    }
}

/// Something the user asked for in the panel, carried out after it is
/// drawn.
#[derive(Clone, Debug)]
enum Act {
    Close,
    Refresh,
    SelectHub(String),
    Go(Vec<String>),
    Select(String),
    ShowTrash(bool),
    StartNew,
    NewProject(String),
    NewFolder(String, String),
    CancelNew,
    Upload,
    Pin(String, bool),
    StartRename(String, String),
    Rename(String, String),
    CancelRename,
    Trash(String),
    TrashProject(String),
    Restore(String),
    AskDelete(Option<String>),
    DeleteForever(String),
    Open(String, Option<u32>),
    ToggleVersions(String),
    Promote(String, u32),
    Milestone(String, u32, Option<String>, String),
    MoveCopy(String, bool),
    Preferences,
    SignIn(String),
    CancelSignIn,
}

/// Shows the panel.
pub fn show(app: &mut CadApp, root: &mut egui::Ui) {
    if crate::appearance::dock_stub(root, "Data", &mut app.appearance.data, "left") {
        return;
    }
    let now = root.input(|i| i.time);
    // A Google Drive tab is read again only when something changed (or on
    // the refresh button): its listings are network calls.
    let dp = &app.data_panel;
    let remote = dp
        .hubs
        .iter()
        .any(|h| Some(&h.name) == dp.hub.as_ref() && h.kind == "gdrive");
    if dp.stale || (!remote && now - dp.refreshed > REFRESH_SECONDS) {
        refresh(app, now);
    }
    let design = open_design(app);
    let dp = std::mem::take(&mut app.data_panel);
    let mut dp = dp;
    let mut acts = Vec::new();
    let r = egui::Panel::left(PANEL_ID)
        .resizable(true)
        .default_size(dp.width)
        .min_size(210.0)
        .max_size(560.0)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                crate::appearance::dock_controls(ui, "Data", &mut app.appearance.data);
            });
            panel(ui, &mut dp, design.as_ref(), &mut acts);
        });
    dp.width = r.response.rect.width();
    app.data_panel = dp;
    for a in acts {
        apply(app, a);
    }
}

/// A square icon.
fn icon(ui: &mut egui::Ui, icon: Icon, color: Color32) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ICON, ICON), egui::Sense::hover());
    icons::paint(ui.painter(), rect, icon, color);
    r
}

/// An icon that can be clicked, marked `("data_panel", key)` for the tests.
fn icon_button(ui: &mut egui::Ui, ic: Icon, tip: &str, key: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
    mark(ui, ("data_panel", key.to_string()), rect);
    if r.hovered() {
        ui.painter()
            .rect_filled(rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let color = ui.visuals().widgets.inactive.fg_stroke.color;
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), egui::vec2(ICON, ICON)),
        ic,
        color,
    );
    r.on_hover_text(tip)
}

/// A row as wide as the panel that can be clicked, double-clicked and
/// right-clicked; `add` draws its contents (told whether the pointer is over
/// it) on top, so buttons inside it still get their clicks.
fn row(
    ui: &mut egui::Ui,
    id: egui::Id,
    height: f32,
    indent: f32,
    selected: bool,
    add: impl FnOnce(&mut egui::Ui, bool),
) -> egui::Response {
    let rect = egui::Rect::from_min_size(
        ui.cursor().min,
        egui::vec2(ui.available_width().max(40.0), height),
    );
    let resp = ui.interact(rect, id, egui::Sense::click());
    let hovered = ui.rect_contains_pointer(rect);
    if selected {
        ui.painter().rect_filled(
            rect,
            3.0,
            ui.visuals().selection.bg_fill.gamma_multiply(0.6),
        );
    } else if hovered {
        ui.painter()
            .rect_filled(rect, 3.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let inner = egui::Rect::from_min_max(
        rect.min + egui::vec2(4.0 + indent, 0.0),
        rect.max - egui::vec2(4.0, 0.0),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    add(&mut child, hovered);
    ui.advance_cursor_after_rect(rect);
    resp
}

/// Text that does not take the pointer (so the row gets the clicks).
fn text(ui: &mut egui::Ui, t: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(egui::Label::new(t).selectable(false).truncate())
}

/// A name field in place; returns `Some(true)` on Enter, `Some(false)` on
/// Esc.
fn name_field(ui: &mut egui::Ui, edit: &mut InlineEdit, key: &str) -> Option<bool> {
    let r = ui.add(
        egui::TextEdit::singleline(&mut edit.text)
            .desired_width(ui.available_width().min(220.0))
            .id_salt(("data_panel_field", key.to_string())),
    );
    mark(ui, ("data_panel", key.to_string()), r.rect);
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
    if r.lost_focus() {
        if esc {
            return Some(false);
        }
        if enter {
            return Some(true);
        }
        // Clicked elsewhere: as Enter.
        return Some(true);
    }
    None
}

fn panel(
    ui: &mut egui::Ui,
    dp: &mut DataPanel,
    design: Option<&(String, String, u32, u32)>,
    acts: &mut Vec<Act>,
) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.strong("DATA PANEL");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .small_button("\u{d7}")
                .on_hover_text("Hide the Data Panel (Ctrl+Alt+P)")
                .clicked()
            {
                acts.push(Act::Close);
            }
            if ui
                .small_button("\u{27f3}")
                .on_hover_text("Read the library again")
                .clicked()
            {
                acts.push(Act::Refresh);
            }
        });
    });
    // One tab per hub.
    ui.horizontal_wrapped(|ui| {
        for h in &dp.hubs {
            let on = dp.hub.as_deref() == Some(h.name.as_str());
            let label = if h.ok {
                RichText::new(&h.name)
            } else {
                RichText::new(format!("\u{26a0} {}", h.name)).color(WARN)
            };
            let r = ui.selectable_label(on, label).on_hover_text(&h.path);
            mark(ui, ("data_panel_tab", h.name.clone()), r.rect);
            if r.clicked() && !on {
                acts.push(Act::SelectHub(h.name.clone()));
            }
        }
    });
    ui.separator();
    if dp.hubs.is_empty() {
        ui.label(RichText::new("No library hub is configured.").color(WARN));
        ui.label(
            RichText::new("Add a folder in Edit > Preferences > Library.")
                .weak()
                .small(),
        );
        if ui.button("Preferences…").clicked() {
            acts.push(Act::Preferences);
        }
        return;
    }
    if let Err(e) = &dp.entries {
        let path = dp
            .hubs
            .iter()
            .find(|h| Some(&h.name) == dp.hub.as_ref())
            .map(|h| h.path.clone())
            .unwrap_or_default();
        let hub = dp.hub.clone().unwrap_or_default();
        let drive = dp.hubs.iter().any(|h| h.name == hub && h.kind == "gdrive");
        ui.label(RichText::new("This hub cannot be used:").color(WARN));
        ui.label(RichText::new(e.as_str()).color(WARN).small());
        ui.label(RichText::new(path).weak().small());
        ui.horizontal(|ui| {
            if drive {
                if dp.login.as_ref().is_some_and(|l| l.name == hub) {
                    ui.spinner();
                    ui.label("Waiting for the browser…");
                    if ui.button("Cancel").clicked() {
                        acts.push(Act::CancelSignIn);
                    }
                } else if ui
                    .button("Sign in")
                    .on_hover_text("Sign in to Google Drive in the browser")
                    .clicked()
                {
                    acts.push(Act::SignIn(hub.clone()));
                }
            }
            if ui.button("Preferences…").clicked() {
                acts.push(Act::Preferences);
            }
        });
        return;
    }
    let at_root = dp.location.is_empty();
    // Buttons and search.
    ui.horizontal(|ui| {
        if at_root {
            if ui
                .button("New Project")
                .on_hover_text("A new project in this hub")
                .clicked()
            {
                acts.push(Act::StartNew);
            }
        } else if !dp.show_trash {
            if ui
                .button("New Folder")
                .on_hover_text("A new folder here")
                .clicked()
            {
                acts.push(Act::StartNew);
            }
            let r = ui
                .button("Upload")
                .on_hover_text("Upload .cadt documents here as new designs");
            if r.clicked() {
                acts.push(Act::Upload);
            }
        }
    });
    let hint = if at_root {
        "Filter projects"
    } else {
        "Search this project"
    };
    let r = ui.add(
        egui::TextEdit::singleline(&mut dp.search)
            .hint_text(hint)
            .desired_width(f32::INFINITY),
    );
    mark(ui, ("data_panel", "search".to_string()), r.rect);
    if r.changed() {
        dp.stale = true;
    }
    if !at_root {
        breadcrumbs(ui, dp, acts);
    }
    ui.separator();
    let hub = dp.hub.clone().unwrap_or_default();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .max_height(ui.available_height() - if dp.notice.is_some() { 40.0 } else { 0.0 })
        .show(ui, |ui| {
            if at_root {
                projects(ui, dp, acts);
            } else if dp.show_trash {
                trash(ui, dp, acts);
            } else {
                contents(ui, dp, &hub, design, acts);
            }
        });
    if let Some(n) = &dp.notice {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(n.as_str()).color(WARN).small());
        });
    }
}

fn breadcrumbs(ui: &mut egui::Ui, dp: &mut DataPanel, acts: &mut Vec<Act>) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let up = if dp.show_trash {
            None
        } else {
            Some(dp.location[..dp.location.len() - 1].to_vec())
        };
        if icon_button(ui, Icon::Back, "Back", "back").clicked() {
            match up {
                None => acts.push(Act::ShowTrash(false)),
                Some(up) => acts.push(Act::Go(up)),
            }
        }
        if icon_button(ui, Icon::Home, "Return to the project list", "home").clicked() {
            acts.push(Act::Go(Vec::new()));
        }
        let n = dp.location.len();
        for i in 0..n {
            ui.label(RichText::new("\u{203a}").weak());
            let last = i + 1 == n && !dp.show_trash;
            let name = dp.location[i].clone();
            let r = ui.add(
                egui::Button::new(if last {
                    RichText::new(&name).strong()
                } else {
                    RichText::new(&name)
                })
                .frame(false),
            );
            mark(ui, ("data_panel_crumb", name.clone()), r.rect);
            if r.clicked() && !last {
                acts.push(Act::Go(dp.location[..=i].to_vec()));
            }
        }
        if dp.show_trash {
            ui.label(RichText::new("\u{203a}").weak());
            ui.label(RichText::new("Trash").strong());
        }
    });
}

/// The inline field of a new project or folder.
fn new_item_row(ui: &mut egui::Ui, dp: &mut DataPanel, acts: &mut Vec<Act>, project: bool) {
    let Some(edit) = &mut dp.creating else {
        return;
    };
    ui.horizontal(|ui| {
        icon(
            ui,
            if project {
                Icon::LibraryProject
            } else {
                Icon::Folder
            },
            ui.visuals().text_color(),
        );
        match name_field(ui, edit, "new") {
            Some(true) => {
                let name = edit.text.trim().to_string();
                if name.is_empty() {
                    acts.push(Act::CancelNew);
                } else if project {
                    acts.push(Act::NewProject(name));
                } else {
                    acts.push(Act::NewFolder(edit.path.clone(), name));
                }
            }
            Some(false) => acts.push(Act::CancelNew),
            None => {}
        }
    });
}

fn projects(ui: &mut egui::Ui, dp: &mut DataPanel, acts: &mut Vec<Act>) {
    new_item_row(ui, dp, acts, true);
    let filter = dp.search.trim().to_lowercase();
    let items: Vec<Item> = dp
        .entries
        .clone()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| filter.is_empty() || i.name.to_lowercase().contains(&filter))
        .collect();
    if items.is_empty() && dp.creating.is_none() {
        ui.label(
            RichText::new(if filter.is_empty() {
                "No projects yet: New Project makes one."
            } else {
                "No project matches."
            })
            .weak(),
        );
    }
    for it in items {
        let ItemKind::Project { pinned } = it.kind else {
            continue;
        };
        let renaming = dp.rename.as_ref().is_some_and(|r| r.path == it.path);
        let selected = dp.selected.as_deref() == Some(it.path.as_str());
        let id = egui::Id::new(("data_panel_row", &it.path));
        let resp = row(ui, id, ROW_H, 0.0, selected, |ui, hovered| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if hovered && !renaming {
                    let label = if pinned { "Unpin" } else { "Pin" };
                    if ui.small_button(label).clicked() {
                        acts.push(Act::Pin(it.name.clone(), !pinned));
                    }
                } else {
                    text(ui, RichText::new(&it.updated).weak().small());
                }
                if pinned {
                    icon(ui, Icon::Pin, colors::ACCENT).on_hover_text("Pinned");
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    icon(ui, Icon::LibraryProject, ui.visuals().text_color());
                    rename_or_name(ui, dp, &it, acts, RichText::new(&it.name));
                });
            });
        });
        mark(ui, ("data_panel_row", it.path.clone()), resp.rect);
        if resp.clicked() {
            acts.push(Act::Select(it.path.clone()));
        }
        if resp.double_clicked() {
            acts.push(Act::Go(vec![it.name.clone()]));
        }
        resp.context_menu(|ui| {
            if ui.button("Open").clicked() {
                acts.push(Act::Go(vec![it.name.clone()]));
                ui.close();
            }
            if ui.button(if pinned { "Unpin" } else { "Pin" }).clicked() {
                acts.push(Act::Pin(it.name.clone(), !pinned));
                ui.close();
            }
            if ui.button("Rename").clicked() {
                acts.push(Act::StartRename(it.path.clone(), it.name.clone()));
                ui.close();
            }
            ui.separator();
            if ui.button("Move to Trash").clicked() {
                acts.push(Act::TrashProject(it.name.clone()));
                ui.close();
            }
        });
    }
}

/// The name of a row, or the rename field while it is renamed.
fn rename_or_name(
    ui: &mut egui::Ui,
    dp: &mut DataPanel,
    it: &Item,
    acts: &mut Vec<Act>,
    name: RichText,
) {
    match &mut dp.rename {
        Some(edit) if edit.path == it.path => match name_field(ui, edit, "rename") {
            Some(true) => {
                let new = edit.text.trim().to_string();
                if new.is_empty() || new == it.name {
                    acts.push(Act::CancelRename);
                } else {
                    acts.push(Act::Rename(it.path.clone(), new));
                }
            }
            Some(false) => acts.push(Act::CancelRename),
            None => {}
        },
        _ => {
            text(ui, name);
        }
    }
}

fn contents(
    ui: &mut egui::Ui,
    dp: &mut DataPanel,
    hub: &str,
    design: Option<&(String, String, u32, u32)>,
    acts: &mut Vec<Act>,
) {
    new_item_row(ui, dp, acts, false);
    let searching = !dp.search.trim().is_empty();
    let items: Vec<Item> = if searching {
        dp.found.clone()
    } else {
        dp.entries.clone().unwrap_or_default()
    };
    if items.is_empty() && dp.creating.is_none() {
        ui.label(
            RichText::new(if searching {
                "Nothing in this project matches."
            } else {
                "Empty: save a design here, or Upload one."
            })
            .weak(),
        );
    }
    for it in &items {
        let is_open = design.is_some_and(|d| d.0 == hub && d.1 == it.path);
        let selected = dp.selected.as_deref() == Some(it.path.as_str());
        let expanded = dp.expanded.contains(&it.path);
        let id = egui::Id::new(("data_panel_row", &it.path));
        let resp = row(ui, id, ROW_H, 0.0, selected, |ui, _hovered| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let ItemKind::Design { latest, milestone } = it.kind {
                    let arrow = ui
                        .add(
                            egui::Button::new(if expanded { "\u{23f7}" } else { "\u{23f5}" })
                                .frame(false)
                                .small(),
                        )
                        .on_hover_text(if expanded {
                            "Hide the versions"
                        } else {
                            "Show the versions"
                        });
                    mark(ui, ("data_panel_expand", it.path.clone()), arrow.rect);
                    if arrow.clicked() {
                        acts.push(Act::ToggleVersions(it.path.clone()));
                    }
                    if milestone {
                        icon(ui, Icon::Milestone, MILESTONE)
                            .on_hover_text("The latest version is a milestone");
                    }
                    text(ui, RichText::new(format!("v{latest}")).strong());
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let (ic, color) = match it.kind {
                        ItemKind::Folder => (Icon::Folder, ui.visuals().text_color()),
                        _ => (Icon::Box, colors::ACCENT),
                    };
                    icon(ui, ic, color);
                    let mut name = RichText::new(&it.name);
                    if is_open {
                        name = name.strong().color(colors::ACCENT);
                    }
                    rename_or_name(ui, dp, it, acts, name);
                    if searching {
                        let parent = it.path.rsplit_once('/').map(|p| p.0).unwrap_or_default();
                        text(ui, RichText::new(parent).weak().small());
                    }
                });
            });
        });
        mark(ui, ("data_panel_row", it.path.clone()), resp.rect);
        let tip = match it.kind {
            ItemKind::Design { .. } => format!("{} · updated {}", it.path, it.updated),
            _ => it.path.clone(),
        };
        let resp = resp.on_hover_text(tip);
        if resp.clicked() {
            acts.push(Act::Select(it.path.clone()));
        }
        let open = |acts: &mut Vec<Act>| {
            if it.is_design() {
                acts.push(Act::Open(it.path.clone(), None));
            } else {
                acts.push(Act::Go(it.path.split('/').map(str::to_string).collect()));
            }
        };
        if resp.double_clicked() {
            open(acts);
        }
        resp.context_menu(|ui| {
            if ui.button("Open").clicked() {
                open(acts);
                ui.close();
            }
            if ui.button("Rename").clicked() {
                acts.push(Act::StartRename(it.path.clone(), it.name.clone()));
                ui.close();
            }
            if ui.button("Move…").clicked() {
                acts.push(Act::MoveCopy(it.path.clone(), false));
                ui.close();
            }
            if ui.button("Copy…").clicked() {
                acts.push(Act::MoveCopy(it.path.clone(), true));
                ui.close();
            }
            if let ItemKind::Design { latest, .. } = it.kind {
                if ui.button("Create Milestone").clicked() {
                    acts.push(Act::Milestone(it.path.clone(), latest, None, String::new()));
                    ui.close();
                }
                if ui.button("Version History").clicked() {
                    if !expanded {
                        acts.push(Act::ToggleVersions(it.path.clone()));
                    }
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("Move to Trash").clicked() {
                acts.push(Act::Trash(it.path.clone()));
                ui.close();
            }
        });
        if expanded && let Some(vs) = dp.versions.get(&it.path) {
            version_rows(ui, &it.path, vs, design.filter(|d| d.0 == hub), acts);
        }
    }
    if !searching {
        ui.add_space(6.0);
        let id = egui::Id::new("data_panel_trash");
        let resp = row(ui, id, ROW_H, 0.0, false, |ui, _| {
            icon(ui, Icon::Trash, ui.visuals().weak_text_color());
            text(ui, RichText::new("Trash").weak());
        });
        mark(ui, ("data_panel", "trash".to_string()), resp.rect);
        if resp
            .on_hover_text("Items moved to the trash of this project")
            .clicked()
        {
            acts.push(Act::ShowTrash(true));
        }
    }
}

fn version_rows(
    ui: &mut egui::Ui,
    path: &str,
    vs: &[VersionRow],
    design: Option<&(String, String, u32, u32)>,
    acts: &mut Vec<Act>,
) {
    let latest = vs.first().map(|v| v.number).unwrap_or(0);
    // The design's total over its versions (what the hub stores for it).
    let total: u64 = vs.iter().map(|v| v.size).sum();
    ui.horizontal(|ui| {
        ui.add_space(VERSION_INDENT);
        let n = vs.len();
        let mut s = format!("{n} version{}", if n == 1 { "" } else { "s" });
        if total > 0 {
            s.push_str(&format!(" · {} in total", cad_library::format_size(total)));
        }
        text(ui, RichText::new(s).weak().small());
    });
    for v in vs {
        let open_here = design.is_some_and(|d| d.1 == path && d.2 == v.number);
        let id = egui::Id::new(("data_panel_version", path, v.number));
        let resp = row(ui, id, ROW2_H, VERSION_INDENT, open_here, |ui, hovered| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.horizontal(|ui| {
                    text(ui, RichText::new(format!("v{}", v.number)).strong());
                    if v.size > 0 {
                        text(
                            ui,
                            RichText::new(cad_library::format_size(v.size))
                                .weak()
                                .small(),
                        )
                        .on_hover_text(format!("{} bytes in the hub", v.size));
                    }
                    if let Some(m) = &v.milestone {
                        icon(ui, Icon::Milestone, MILESTONE).on_hover_text("Milestone");
                        if !m.is_empty() {
                            text(ui, RichText::new(m).color(MILESTONE));
                        }
                    }
                    let mut d = v.description.clone();
                    if d.is_empty()
                        && let Some(f) = v.promoted_from
                    {
                        d = format!("promoted from v{f}");
                    }
                    text(ui, RichText::new(d).weak());
                });
                ui.horizontal(|ui| {
                    if hovered {
                        if ui.small_button("Open").clicked() {
                            acts.push(Act::Open(path.to_string(), Some(v.number)));
                        }
                        if v.number != latest
                            && ui
                                .small_button("Promote")
                                .on_hover_text("Make this version the latest, as a new version")
                                .clicked()
                        {
                            acts.push(Act::Promote(path.to_string(), v.number));
                        }
                        let label = if v.milestone.is_some() {
                            "Edit Milestone"
                        } else {
                            "Create Milestone"
                        };
                        if ui.small_button(label).clicked() {
                            acts.push(Act::Milestone(
                                path.to_string(),
                                v.number,
                                v.milestone.clone(),
                                v.description.clone(),
                            ));
                        }
                    } else {
                        text(
                            ui,
                            RichText::new(format!("{} · {}", v.author, v.time))
                                .weak()
                                .small(),
                        );
                    }
                });
            });
        });
        mark(
            ui,
            ("data_panel_version", format!("{path}#{}", v.number)),
            resp.rect,
        );
        if resp.double_clicked() {
            acts.push(Act::Open(path.to_string(), Some(v.number)));
        }
    }
}

fn trash(ui: &mut egui::Ui, dp: &mut DataPanel, acts: &mut Vec<Act>) {
    if dp.trash.is_empty() {
        ui.label(RichText::new("The trash is empty.").weak());
    }
    for t in dp.trash.clone() {
        let id = egui::Id::new(("data_panel_trashed", &t.original));
        let confirming = dp.confirm_delete.as_deref() == Some(t.original.as_str());
        let resp = row(ui, id, ROW2_H, 0.0, false, |ui, _| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if confirming {
                    if ui.small_button("No").clicked() {
                        acts.push(Act::AskDelete(None));
                    }
                    if ui
                        .small_button(RichText::new("Delete").color(WARN))
                        .clicked()
                    {
                        acts.push(Act::DeleteForever(t.original.clone()));
                    }
                } else {
                    if ui
                        .small_button("Delete forever")
                        .on_hover_text("Remove it for good")
                        .clicked()
                    {
                        acts.push(Act::AskDelete(Some(t.original.clone())));
                    }
                    if ui
                        .small_button("Restore")
                        .on_hover_text("Put it back where it was")
                        .clicked()
                    {
                        acts.push(Act::Restore(t.original.clone()));
                    }
                }
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.horizontal(|ui| {
                        let ic = if t.item.is_design() {
                            Icon::Box
                        } else {
                            Icon::Folder
                        };
                        icon(ui, ic, ui.visuals().weak_text_color());
                        text(ui, &t.item.name);
                    });
                    let what = if confirming {
                        RichText::new("Delete forever?").color(WARN).small()
                    } else {
                        RichText::new(format!("from {} · {}", t.original, t.trashed))
                            .weak()
                            .small()
                    };
                    text(ui, what);
                });
            });
        });
        mark(ui, ("data_panel_trashed", t.original.clone()), resp.rect);
    }
}

/// Carries out what the user asked for.
fn apply(app: &mut CadApp, a: Act) {
    let hub = app.data_panel.hub.clone().unwrap_or_default();
    let dp = &mut app.data_panel;
    match a {
        Act::Close => dp.open = false,
        Act::Refresh => {
            dp.stale = true;
            dp.notice = None;
        }
        Act::SelectHub(h) => dp.select_hub(&h),
        Act::Go(loc) => dp.go(loc),
        Act::Select(p) => dp.selected = Some(p),
        Act::ShowTrash(on) => {
            dp.show_trash = on;
            dp.confirm_delete = None;
            dp.stale = true;
        }
        Act::StartNew => {
            let parent = dp.location_path();
            dp.creating = Some(InlineEdit::new(&parent, ""));
        }
        Act::CancelNew => dp.creating = None,
        Act::NewProject(name) => {
            if act(
                app,
                "library.new_project",
                json!({"hub": hub, "name": name}),
            )
            .is_some()
            {
                app.data_panel.creating = None;
                app.data_panel.selected = Some(name);
            } else if let Some(c) = &mut app.data_panel.creating {
                c.focus = true;
            }
        }
        Act::NewFolder(parent, name) => {
            if let Some(v) = act(
                app,
                "library.new_folder",
                json!({"hub": hub, "path": parent, "name": name}),
            ) {
                app.data_panel.creating = None;
                app.data_panel.selected = v["entry"]["path"].as_str().map(str::to_string);
            } else if let Some(c) = &mut app.data_panel.creating {
                c.focus = true;
            }
        }
        Act::Upload => upload(app),
        Act::Pin(project, pinned) => {
            act(
                app,
                "library.pin",
                json!({"hub": hub, "project": project, "pinned": pinned}),
            );
        }
        Act::StartRename(path, name) => dp.rename = Some(InlineEdit::new(&path, &name)),
        Act::CancelRename => dp.rename = None,
        Act::Rename(path, name) => {
            if let Some(v) = act(
                app,
                "library.rename",
                json!({"hub": hub, "path": path, "name": name}),
            ) {
                let dp = &mut app.data_panel;
                dp.rename = None;
                let new = v["entry"]["path"].as_str().unwrap_or_default().to_string();
                if dp.expanded.remove(&path) {
                    dp.expanded.insert(new.clone());
                }
                // A renamed project or folder on the way to the location.
                let segs: Vec<String> = path.split('/').map(str::to_string).collect();
                if dp.location.starts_with(&segs) {
                    let mut loc: Vec<String> = new.split('/').map(str::to_string).collect();
                    loc.extend(dp.location[segs.len()..].iter().cloned());
                    dp.location = loc;
                }
                dp.selected = Some(new);
            } else if let Some(r) = &mut app.data_panel.rename {
                r.focus = true;
            }
        }
        Act::Trash(path) => {
            if act(app, "library.trash", json!({"hub": hub, "path": path})).is_some() {
                app.data_panel.expanded.remove(&path);
                app.status = format!("Moved {path} to the trash");
            }
        }
        Act::TrashProject(project) => {
            if act(
                app,
                "library.trash_project",
                json!({"hub": hub, "project": project}),
            )
            .is_some()
            {
                app.status = format!("Moved the project {project} to the trash");
            }
        }
        Act::Restore(path) => {
            if act(app, "library.restore", json!({"hub": hub, "path": path})).is_some() {
                app.status = format!("Restored {path}");
            }
        }
        Act::AskDelete(p) => dp.confirm_delete = p,
        Act::DeleteForever(path) => {
            app.data_panel.confirm_delete = None;
            if act(app, "library.delete", json!({"hub": hub, "path": path})).is_some() {
                app.status = format!("Deleted {path} for good");
            }
        }
        Act::Open(path, version) => open(app, &hub, &path, version),
        Act::ToggleVersions(path) => {
            if !dp.expanded.remove(&path) {
                dp.expanded.insert(path);
            }
            dp.stale = true;
        }
        Act::Promote(path, version) => {
            dialogs::open_version(app, dialogs::VersionMode::Promote { hub, path, version })
        }
        Act::Milestone(path, version, milestone, description) => {
            dialogs::open_milestone(app, hub, path, version, milestone, description)
        }
        Act::MoveCopy(path, copy) => dialogs::open_move_copy(app, hub, path, copy),
        Act::Preferences => {
            app.dialog = Some(crate::dialogs::Dialog::preferences(
                crate::dialogs::PrefsPage::Library,
            ))
        }
        Act::SignIn(name) => match app.data_panel.drive.get(&name).cloned() {
            Some(creds) => {
                if let Err(e) = start_drive_login(app, &name, creds) {
                    app.data_panel.notice = Some(e);
                }
            }
            None => {
                // The client is not known here (the hub came from an agent):
                // the preferences ask for it.
                let mut d = crate::dialogs::Dialog::preferences(crate::dialogs::PrefsPage::Library);
                if let crate::dialogs::Dialog::Preferences { drive, .. } = &mut d {
                    *drive = Some(DriveForm {
                        name,
                        root_name: DEFAULT_DRIVE_ROOT.into(),
                        ..Default::default()
                    });
                }
                app.dialog = Some(d);
            }
        },
        Act::CancelSignIn => cancel_drive_login(app),
    }
}

/// Opens a design (its latest version, or `version`) as the document.
pub fn open(app: &mut CadApp, hub: &str, path: &str, version: Option<u32>) {
    let mut args = json!({"hub": hub, "path": path});
    if let Some(v) = version {
        args["version"] = json!(v);
    }
    if let Some(r) = act(app, "library.open", args) {
        app.fit_view();
        let d = &r["design"];
        app.status = if d["out_of_date"].as_bool().unwrap_or(false) {
            format!(
                "Opened {} v{} (out of date: the latest is v{}; Save offers Save As Latest)",
                d["name"].as_str().unwrap_or_default(),
                d["version"],
                d["latest"]
            )
        } else {
            format!(
                "Opened {} v{}",
                d["name"].as_str().unwrap_or_default(),
                d["version"]
            )
        };
    }
}

/// Where an upload goes: the panel's project or folder, else the folder of
/// the open design.
pub fn upload_target(app: &CadApp) -> Option<(String, String)> {
    let dp = &app.data_panel;
    if let Some(h) = &dp.hub
        && !dp.location.is_empty()
    {
        return Some((h.clone(), dp.location_path()));
    }
    app.session
        .library
        .design
        .as_ref()
        .map(|d| (d.hub.clone(), d.path.parent().to_string()))
        .filter(|(_, p)| !p.is_empty())
}

/// File > Upload… and the panel's Upload button: `.cadt` documents chosen
/// in a native file dialog become designs (v1) where the panel is.
pub fn upload(app: &mut CadApp) {
    let Some((hub, folder)) = upload_target(app) else {
        app.data_panel.open = true;
        app.data_panel.mark_stale();
        app.status = "Upload: open a project in the Data Panel first".into();
        return;
    };
    if !app.native_dialog_allowed("Upload") {
        return;
    }
    let Some(files) = rfd::FileDialog::new()
        .add_filter("DeuteriumCAD document", &[cad_io::NATIVE_EXTENSION])
        .pick_files()
    else {
        return;
    };
    for f in files {
        upload_file(app, &hub, &folder, &f);
    }
}

/// Uploads one file into `folder` of `hub` (`library.upload`).
pub fn upload_file(app: &mut CadApp, hub: &str, folder: &str, file: &std::path::Path) -> bool {
    let r = act(
        app,
        "library.upload",
        json!({"hub": hub, "path": folder, "file": file.display().to_string()}),
    );
    if let Some(v) = &r {
        app.status = format!("Uploaded {} as v1", v["path"].as_str().unwrap_or_default());
    }
    r.is_some()
}

/// The document's name for the menu bar: the design name and `vN` for a
/// design of the library (and whether it is out of date), else the
/// document's name and its file.
pub fn document_title(app: &CadApp) -> (String, Option<String>, bool) {
    match &app.session.library.design {
        Some(d) => (
            format!("{} v{}", d.name(), d.version),
            Some(format!("{} · {}", d.hub, d.path.parent())),
            d.out_of_date(),
        ),
        None => (
            app.session.document.name().to_string(),
            app.session.path.as_ref().map(|p| p.display().to_string()),
            false,
        ),
    }
}

/// Restore a minimized or hidden Data Panel before toggling its visibility.
pub fn toggle(app: &mut CadApp) {
    if app.data_panel.open && app.appearance.data != crate::appearance::DockMode::Expanded {
        app.appearance.data = crate::appearance::DockMode::Expanded;
    } else {
        app.data_panel.toggle();
        if app.data_panel.open {
            app.appearance.data = crate::appearance::DockMode::Expanded;
        }
    }
}

/// The grid icon at the left of the menu bar that shows or hides the panel.
pub fn toggle_button(app: &mut CadApp, ui: &mut egui::Ui) {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(24.0, 20.0), egui::Sense::click());
    mark(ui, ("data_panel", "toggle".to_string()), rect);
    let on = app.data_panel.open && app.appearance.data == crate::appearance::DockMode::Expanded;
    if on || r.hovered() {
        let fill = if on {
            ui.visuals().selection.bg_fill
        } else {
            ui.visuals().widgets.hovered.weak_bg_fill
        };
        ui.painter().rect_filled(rect, 3.0, fill);
    }
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), egui::vec2(16.0, 16.0)),
        Icon::DataPanel,
        ui.visuals().strong_text_color(),
    );
    let tip = if on {
        "Hide Data Panel (Ctrl+Alt+P)"
    } else {
        "Show Data Panel (Ctrl+Alt+P)"
    };
    if r.on_hover_text(tip).clicked() {
        toggle(app);
    }
}

/// Keeps the window title in step with the document (design name and
/// version, or the file).
pub fn sync_window_title(app: &mut CadApp, ctx: &egui::Context) {
    let (name, _, out_of_date) = document_title(app);
    let title = if out_of_date {
        format!("{name} (out of date) - {}", crate::branding::APP_NAME)
    } else {
        format!("{name} - {}", crate::branding::APP_NAME)
    };
    if app.data_panel.title != title {
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
        app.data_panel.title = title;
    }
}

// ----- Google Drive hubs ----------------------------------------------

/// Root folder of a Google Drive hub unless another is named.
pub const DEFAULT_DRIVE_ROOT: &str = "DeuteriumCAD Library";

/// What restores a Google Drive hub at startup: the application's OAuth
/// client (not the user's password) and the refresh token of the sign-in.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DriveCreds {
    /// OAuth client id (a Desktop app client of a Google Cloud project).
    pub client_id: String,
    /// Its secret.
    pub client_secret: String,
    /// The hub's folder under My Drive.
    pub root_name: String,
    /// The Google account, for the tab's tooltip.
    pub account: String,
    /// The refresh token of the last sign-in ("" before signing in).
    pub refresh_token: String,
}

/// The Add Google Drive form of Edit > Preferences > Library.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DriveForm {
    /// Tab name.
    pub name: String,
    /// OAuth client id.
    pub client_id: String,
    /// OAuth client secret.
    pub client_secret: String,
    /// Root folder name.
    pub root_name: String,
}

/// A Google sign-in in progress: the browser shows the consent page while a
/// background thread waits for its redirect (`library.drive_finish`).
#[derive(Debug)]
pub struct DriveLogin {
    /// The hub signing in.
    pub name: String,
    /// The consent page.
    pub url: String,
    creds: DriveCreds,
    rx: Option<std::sync::mpsc::Receiver<Result<Value, String>>>,
}

/// Seconds the sign-in waits for the browser.
const LOGIN_TIMEOUT: f64 = 300.0;

/// Starts a Google sign-in for the hub `name`: `library.drive_login`, the
/// consent page in the system browser, and `library.drive_finish` on a
/// background thread so the window stays responsive. Under the tests (no
/// native dialogs) no browser is started and nothing waits: the URL is
/// reported instead.
pub fn start_drive_login(app: &mut CadApp, name: &str, creds: DriveCreds) -> Result<(), String> {
    let v = app
        .run(
            "library.drive_login",
            json!({"name": name, "client_id": creds.client_id, "client_secret": creds.client_secret}),
        )
        .map_err(|e| e.to_string())?;
    let url = v["url"].as_str().unwrap_or_default().to_string();
    let mut login = DriveLogin {
        name: name.to_string(),
        url: url.clone(),
        creds,
        rx: None,
    };
    if app.allow_native_dialogs {
        if let Err(e) = open_browser(&url) {
            app.status = format!("Sign in: cannot start the browser ({e}); open {url}");
        } else {
            app.status = "Sign in to Google in the browser…".into();
        }
        let drive = std::sync::Arc::clone(&app.session.library.drive);
        let args = json!({
            "name": name,
            "timeout": LOGIN_TIMEOUT,
            "root_name": login.creds.root_name,
            "account": login.creds.account,
        });
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // A session of its own that shares the sign-in state: the wait
            // keeps the tokens there, the hub is (re)opened on the UI thread.
            let mut s = cad_api::Session::new();
            s.library.drive = drive;
            let r =
                cad_api::execute(&mut s, "library.drive_finish", &args).map_err(|e| e.to_string());
            let _ = tx.send(r);
        });
        login.rx = Some(rx);
    } else {
        app.status = format!("Sign in: opening a browser is off in this session; open {url}");
    }
    app.data_panel
        .drive
        .insert(name.to_string(), login.creds.clone());
    app.data_panel.login = Some(login);
    Ok(())
}

/// Gives up waiting for the browser.
pub fn cancel_drive_login(app: &mut CadApp) {
    if app.data_panel.login.take().is_some() {
        app.status = "Sign in cancelled".into();
    }
}

/// Picks up a finished sign-in: the hub is (re)added with its refresh token,
/// which is kept with the hub list.
pub fn poll_drive_login(app: &mut CadApp, ctx: &egui::Context) {
    let Some(login) = &app.data_panel.login else {
        return;
    };
    let Some(rx) = &login.rx else {
        return;
    };
    let r = match rx.try_recv() {
        Ok(r) => r,
        Err(std::sync::mpsc::TryRecvError::Empty) => {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
            return;
        }
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("the sign-in stopped".into()),
    };
    let Some(login) = app.data_panel.login.take() else {
        return;
    };
    match r {
        Ok(v) => {
            let mut creds = login.creds;
            creds.refresh_token = v["refresh_token"].as_str().unwrap_or_default().to_string();
            add_drive_hub(app, &login.name, &creds);
            app.status = format!("Signed in to Google Drive: {}", login.name);
        }
        Err(e) => {
            app.status = format!("Sign in failed: {e}");
            app.data_panel.notice = Some(app.status.clone());
        }
    }
    app.data_panel.mark_stale();
}

/// Adds (or reopens) a Google Drive hub from what restores it.
pub fn add_drive_hub(app: &mut CadApp, name: &str, creds: &DriveCreds) {
    let root = if creds.root_name.trim().is_empty() {
        DEFAULT_DRIVE_ROOT
    } else {
        creds.root_name.trim()
    };
    let _ = cad_api::execute(
        &mut app.session,
        "library.add_hub",
        &json!({
            "kind": "gdrive",
            "name": name,
            "client_id": creds.client_id,
            "client_secret": creds.client_secret,
            "refresh_token": creds.refresh_token,
            "root_name": root,
            "account": creds.account,
        }),
    );
    app.data_panel.drive.insert(name.to_string(), creds.clone());
    app.data_panel.mark_stale();
}

/// What restores the Drive hub `name` now (with the newest refresh token).
pub fn drive_creds(app: &mut CadApp, name: &str) -> DriveCreds {
    let mut c = app.data_panel.drive.get(name).cloned().unwrap_or_default();
    if let Ok(v) = query(app, "library.drive_tokens", json!({"name": name}))
        && let Some(t) = v["refresh_token"].as_str()
        && !t.is_empty()
    {
        c.refresh_token = t.to_string();
    }
    c
}

/// Opens `url` in the system browser.
fn open_browser(url: &str) -> std::io::Result<()> {
    let mut cmd = if cfg!(target_os = "windows") {
        let mut c = std::process::Command::new("cmd");
        c.args(["/c", "start", ""]).arg(url);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(url);
        c
    };
    cmd.spawn().map(|_| ())
}

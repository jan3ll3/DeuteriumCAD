//! Headless tests of the Data Panel and the library dialogs: the real
//! application driven with synthetic egui input on temporary hub folders
//! (`docs/behaviour/data-panel.md` LIB-01..LIB-14).

use super::*;
use crate::dialogs::{Dialog, PrefsPage};
use crate::headless::{self, Headless, PaintedText};
use crate::ui::marked;
use crate::ui_layout::{LibrarySettings, UiLayout};
use dialogs::{LibraryDialog, VersionMode};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static N: AtomicU32 = AtomicU32::new(0);

/// A fresh directory, removed at the end of the test.
struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let n = N.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!(
            "deuteriumcad-app-library-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// eframe storage in memory.
#[derive(Default)]
struct Memory(HashMap<String, String>);

impl eframe::Storage for Memory {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_owned(), value);
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
    fn flush(&mut self) {}
}

/// The application, what it painted last, and the hub folders.
struct T {
    h: Headless,
    app: CadApp,
    texts: Vec<PaintedText>,
    dirs: Vec<Temp>,
}

impl T {
    fn new() -> T {
        let (h, app) = headless::new_app(1.0);
        T {
            h,
            app,
            texts: Vec::new(),
            dirs: Vec::new(),
        }
    }

    /// A hub `name` on a fresh folder.
    fn hub(&mut self, name: &str) -> PathBuf {
        let t = Temp::new();
        let p = t.0.clone();
        self.dirs.push(t);
        self.app
            .run(
                "library.add_hub",
                json!({"name": name, "path": p.display().to_string()}),
            )
            .unwrap();
        self.app.data_panel.mark_stale();
        p
    }

    /// One hub `Local` with a project `P`, the panel open on it.
    fn with_project() -> (T, PathBuf) {
        let mut t = T::new();
        let root = t.hub("Local");
        t.run("library.new_project", json!({"name": "P"}));
        t.open_panel();
        (t, root)
    }

    fn run(&mut self, name: &str, args: Value) -> Value {
        let r = self.app.run(name, args).unwrap();
        self.app.data_panel.mark_stale();
        r
    }

    fn open_panel(&mut self) {
        self.app.data_panel.open = true;
        self.app.data_panel.mark_stale();
        self.settle(3);
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.texts = self.h.app_texts_with(&mut self.app, events);
    }

    fn settle(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(Vec::new());
        }
    }

    /// Where `text` was painted last (the topmost: menus and windows are
    /// painted after the panels).
    fn rect_of(&mut self, text: &str) -> Rect {
        self.frame(Vec::new());
        self.texts
            .iter()
            .rev()
            .find(|t| t.text == text)
            .map(|t| t.rect)
            .unwrap_or_else(|| {
                panic!(
                    "no {text:?} on screen; there is {:?}",
                    self.texts
                        .iter()
                        .map(|t| t.text.as_str())
                        .collect::<Vec<_>>()
                )
            })
    }

    fn shows(&mut self, text: &str) -> bool {
        self.frame(Vec::new());
        self.texts.iter().any(|t| t.text == text)
    }

    fn shows_containing(&mut self, part: &str) -> bool {
        self.frame(Vec::new());
        self.texts.iter().any(|t| t.text.contains(part))
    }

    fn spot(&mut self, key: impl std::hash::Hash + std::fmt::Debug + Clone) -> Pos2 {
        self.frame(Vec::new());
        marked(&self.h.ctx, key.clone())
            .unwrap_or_else(|| panic!("no {key:?} on screen"))
            .center()
    }

    fn button(&mut self, p: Pos2, button: PointerButton, pressed: bool) {
        self.frame(vec![Event::PointerButton {
            pos: p,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        }]);
    }

    fn hover(&mut self, p: Pos2) {
        self.frame(vec![Event::PointerMoved(p)]);
        self.settle(2);
    }

    fn click(&mut self, p: Pos2) {
        // Long enough after the last clicks not to make a double or triple click.
        self.settle(40);
        self.frame(vec![Event::PointerMoved(p)]);
        self.button(p, PointerButton::Primary, true);
        self.button(p, PointerButton::Primary, false);
        self.settle(2);
    }

    fn double_click(&mut self, p: Pos2) {
        self.settle(40);
        self.frame(vec![Event::PointerMoved(p)]);
        for _ in 0..2 {
            self.button(p, PointerButton::Primary, true);
            self.button(p, PointerButton::Primary, false);
        }
        self.settle(2);
    }

    fn right_click(&mut self, p: Pos2) {
        self.settle(40);
        self.frame(vec![Event::PointerMoved(p)]);
        self.button(p, PointerButton::Secondary, true);
        self.button(p, PointerButton::Secondary, false);
        self.settle(3);
    }

    fn click_text(&mut self, text: &str) {
        let p = self.rect_of(text).center();
        self.click(p);
    }

    fn click_mark(&mut self, key: impl std::hash::Hash + std::fmt::Debug + Clone) {
        let p = self.spot(key);
        self.click(p);
    }

    fn row(&mut self, path: &str) -> Pos2 {
        // The left part of the row: its name, clear of the buttons.
        let r = self.spot(("data_panel_row", path.to_string()));
        Pos2::new(r.x - 60.0, r.y)
    }

    fn type_text(&mut self, s: &str) {
        self.frame(vec![Event::Text(s.into())]);
        self.settle(1);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let ev = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        self.frame(vec![Event::ModifiersChanged(modifiers), ev(true)]);
        self.frame(vec![ev(false)]);
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        self.settle(2);
    }

    /// Replaces the text of the focused field.
    fn retype(&mut self, s: &str) {
        self.key(Key::A, Modifiers::COMMAND);
        self.type_text(s);
    }

    fn enter(&mut self) {
        self.key(Key::Enter, Modifiers::NONE);
    }

    fn ctrl_s(&mut self) {
        self.key(Key::S, Modifiers::COMMAND);
    }

    fn entries(&mut self) -> Vec<Item> {
        self.settle(1);
        self.app.data_panel.entries().unwrap().to_vec()
    }

    fn names(&mut self) -> Vec<String> {
        self.entries().into_iter().map(|e| e.name).collect()
    }

    fn versions(&mut self, path: &str) -> Value {
        cad_api::execute(
            &mut self.app.session,
            "library.versions",
            &json!({"path": path}),
        )
        .unwrap()
    }

    fn design(&self) -> Option<(String, String, u32, u32)> {
        open_design(&self.app)
    }

    /// A sketch, so that the next version differs.
    fn edit(&mut self) {
        self.run("sketch.create", json!({"plane": "XY"}));
        self.run("sketch.finish", json!({}));
    }

    /// `P/Plate` with versions v1..=n, open at the latest.
    fn plate(&mut self, n: u32) {
        self.run(
            "library.save",
            json!({"path": "P/Plate", "description": "v1"}),
        );
        for i in 2..=n {
            self.edit();
            self.run("library.save", json!({"description": format!("v{i}")}));
        }
        self.settle(2);
    }
}

fn restart(storage: &Memory) -> (Headless, CadApp) {
    let h = Headless::new(headless::SCREEN, 1.0);
    if let Some(mem) = eframe::get_value::<egui::Memory>(storage, "egui") {
        h.ctx.memory_mut(|m| *m = mem);
    }
    let mut cc = eframe::CreationContext::_new_kittest(h.ctx.clone());
    cc.storage = Some(storage as &dyn eframe::Storage);
    let app = CadApp::new(&cc, None, None, None);
    (h, app)
}

#[test]
fn the_panel_toggles_from_the_icon_the_keys_and_the_view_menu() {
    let mut t = T::new();
    assert!(!t.app.data_panel.open, "hidden by default");
    t.click_mark(("data_panel", "toggle"));
    assert!(t.app.data_panel.open);
    assert!(t.shows("DATA PANEL"));
    // No hub: the panel says where to add one.
    assert!(t.shows("No library hub is configured."));
    t.key(Key::P, Modifiers::COMMAND | Modifiers::ALT);
    assert!(!t.app.data_panel.open, "Ctrl+Alt+P hides it");
    assert!(!t.shows("DATA PANEL"));
    t.key(Key::P, Modifiers::COMMAND | Modifiers::ALT);
    assert!(t.app.data_panel.open);
    // View > Data Panel.
    t.click_text("View");
    t.click_text("Data Panel");
    assert!(!t.app.data_panel.open);
    // It is ahead of the browser, at the left edge.
    t.open_panel();
    let panel = t.rect_of("DATA PANEL");
    let browser = t.rect_of("Design browser");
    assert!(panel.left() < browser.left(), "{panel:?} {browser:?}");
}

#[test]
fn open_state_width_and_hubs_survive_a_restart() {
    let mut t = T::new();
    let a = t.hub("Local");
    let b = t.hub("Shared");
    t.open_panel();
    t.app.data_panel.width = 333.0;
    let mut storage = Memory::default();
    eframe::App::save(&mut t.app, &mut storage);
    let layout = UiLayout::load(&storage).unwrap();
    assert!(layout.data_panel);
    let hubs = LibrarySettings::load(&storage).unwrap();
    assert_eq!(hubs.hubs.len(), 2);
    assert_eq!(hubs.hubs[0].path, a.display().to_string());
    let (mut h, mut app) = restart(&storage);
    h.settle(&mut app, 3);
    assert!(app.data_panel.open);
    assert!((app.data_panel.width - 333.0).abs() < 1.0);
    let names: Vec<String> = hub_rows(&mut app).into_iter().map(|h| h.name).collect();
    assert_eq!(names, ["Local", "Shared"]);
    // A hub whose folder went away comes back with its problem (LIB-14).
    drop(t);
    assert!(!b.exists());
    let (mut h, mut app) = restart(&storage);
    h.settle(&mut app, 3);
    let rows = hub_rows(&mut app);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| !r.ok));
}

#[test]
fn a_default_hub_is_made_on_first_run_only() {
    let t = Temp::new();
    let dir = t.0.join("DeuteriumCAD Library");
    let mut app = CadApp::headless().with_default_library(Some(dir.clone()));
    assert!(
        dir.join(".deuteriumcad-hub.ron").exists(),
        "LIB-01: the marker"
    );
    let rows = hub_rows(&mut app);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, DEFAULT_HUB);
    // A session that has hubs keeps them.
    let other = t.0.join("other");
    let mut app = app.with_default_library(Some(other.clone()));
    assert_eq!(hub_rows(&mut app).len(), 1);
    assert!(!other.exists());
    // The default folder is overridable.
    assert!(default_library_dir().is_some());
}

#[test]
fn projects_and_folders_are_made_in_the_panel() {
    // LIB-01, LIB-02.
    let mut t = T::new();
    let root = t.hub("Local");
    t.open_panel();
    assert!(root.join(".deuteriumcad-hub.ron").exists());
    assert!(t.shows("No projects yet: New Project makes one."));
    t.click_text("New Project");
    t.type_text("Bracket");
    t.enter();
    assert!(root.join("Bracket").join("project.ron").exists());
    assert_eq!(t.names(), ["Bracket"]);
    assert!(t.shows("Bracket"));
    // A refused name: the command's message, and the field stays.
    t.click_text("New Project");
    t.type_text("bad:name");
    t.enter();
    assert!(
        t.app
            .data_panel
            .notice
            .as_ref()
            .unwrap()
            .contains("invalid name")
    );
    assert!(t.app.data_panel.creating.is_some());
    t.key(Key::Escape, Modifiers::NONE);
    assert!(t.app.data_panel.creating.is_none());
    // Double-click enters the project; New Folder makes a folder there.
    let p = t.row("Bracket");
    t.double_click(p);
    assert_eq!(t.app.data_panel.location, ["Bracket"]);
    t.click_text("New Folder");
    t.type_text("Parts");
    t.enter();
    assert!(root.join("Bracket").join("Parts").is_dir());
    assert_eq!(t.names(), ["Parts"]);
    // Into the folder and back by the breadcrumbs, the back arrow and Home.
    let p = t.row("Bracket/Parts");
    t.double_click(p);
    assert_eq!(t.app.data_panel.location, ["Bracket", "Parts"]);
    t.click_mark(("data_panel_crumb", "Bracket"));
    assert_eq!(t.app.data_panel.location, ["Bracket"]);
    t.click_mark(("data_panel", "back"));
    assert!(t.app.data_panel.location.is_empty());
    let p = t.row("Bracket");
    t.double_click(p);
    t.click_mark(("data_panel", "home"));
    assert!(t.app.data_panel.location.is_empty());
}

#[test]
fn pins_put_projects_first() {
    let (mut t, _root) = T::with_project();
    t.run("library.new_project", json!({"name": "Alpha"}));
    assert_eq!(t.names(), ["Alpha", "P"]);
    // Pin shows on hover.
    assert!(!t.shows("Pin"));
    let p = t.row("P");
    t.hover(p);
    t.click_text("Pin");
    assert_eq!(t.names(), ["P", "Alpha"]);
    assert_eq!(t.entries()[0].kind, ItemKind::Project { pinned: true });
    // The search box filters the projects.
    let s = t.spot(("data_panel", "search"));
    t.click(s);
    t.type_text("alp");
    assert!(t.shows("Alpha"));
    assert!(!t.shows("P"));
}

#[test]
fn the_first_save_asks_for_a_name_and_a_location() {
    // LIB-03.
    let (mut t, root) = T::with_project();
    t.ctrl_s();
    let Some(Dialog::Library(d)) = &t.app.dialog else {
        panic!("{:?}", t.app.dialog)
    };
    let LibraryDialog::Save(s) = d.as_ref() else {
        panic!()
    };
    assert!(!s.save_as);
    assert_eq!(s.tree.selected, "P", "the first project by default");
    assert!(t.shows("Save"));
    assert!(t.shows("Location"));
    t.retype("Plate");
    t.enter();
    assert!(t.app.dialog.is_none());
    assert!(root.join("P").join("Plate.cadtd").join("v1.cadt").exists());
    assert_eq!(t.design().unwrap().1, "P/Plate");
    assert!(
        t.shows("Plate v1"),
        "the title shows the design and its version"
    );
    let r = t.spot("document_title");
    assert!(r.y < 30.0);
    assert!(t.status_contains("Saved Plate v1"));
    // The panel shows the new design.
    let p = t.row("P");
    t.double_click(p);
    assert_eq!(
        t.entries()[0].kind,
        ItemKind::Design {
            latest: 1,
            milestone: false
        }
    );
}

impl T {
    fn status_contains(&self, s: &str) -> bool {
        self.app.status.contains(s)
    }
}

#[test]
fn the_save_dialog_makes_folders_and_projects_and_reports_clashes() {
    let (mut t, root) = T::with_project();
    t.ctrl_s();
    t.click_mark(("library_dialog", "new_folder"));
    t.type_text("Parts");
    t.enter();
    assert!(root.join("P").join("Parts").is_dir());
    t.click_mark(("library_dialog", "new_project"));
    t.type_text("Q");
    t.enter();
    assert!(root.join("Q").join("project.ron").exists());
    // The new project is selected: save there.
    let n = t.spot(("library_dialog", "name"));
    t.click(n);
    t.retype("Plate");
    t.click_mark(("library_dialog", "ok"));
    assert_eq!(t.design().unwrap().1, "Q/Plate");
    // Save As with the same name is refused in the dialog.
    t.key(Key::S, Modifiers::COMMAND | Modifiers::SHIFT);
    t.retype("Plate");
    t.enter();
    let Some(Dialog::Library(d)) = &t.app.dialog else {
        panic!("the dialog stays open")
    };
    let LibraryDialog::Save(s) = d.as_ref() else {
        panic!()
    };
    assert!(s.save_as);
    assert!(
        s.error.as_ref().unwrap().contains("already exists"),
        "{:?}",
        s.error
    );
    t.retype("Plate 2");
    t.enter();
    assert!(t.app.dialog.is_none());
    assert_eq!(t.design().unwrap().1, "Q/Plate 2");
    assert_eq!(t.versions("Q/Plate 2")["latest"], json!(1));
    // Esc closes the dialog without saving.
    t.key(Key::S, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(t.app.dialog.is_some());
    t.key(Key::Escape, Modifiers::NONE);
    assert!(t.app.dialog.is_none());
}

#[test]
fn save_version_asks_for_a_description_and_a_milestone() {
    // LIB-04.
    let (mut t, _root) = T::with_project();
    t.plate(1);
    t.edit();
    t.ctrl_s();
    assert!(t.shows("Save Version"));
    assert!(t.shows("Version Description"));
    t.type_text("added a sketch");
    t.click_mark(("library_dialog", "milestone"));
    t.click_mark(("library_dialog", "milestone_name"));
    t.type_text("Review");
    t.click_mark(("library_dialog", "ok"));
    assert!(t.app.dialog.is_none());
    let v = t.versions("P/Plate");
    assert_eq!(v["latest"], json!(2));
    assert_eq!(v["versions"][1]["description"], json!("added a sketch"));
    assert_eq!(v["versions"][1]["milestone"], json!("Review"));
    assert!(t.shows("Plate v2"));
    // The panel row: v2 with the flag.
    let p = t.row("P");
    t.double_click(p);
    assert_eq!(
        t.entries()[0].kind,
        ItemKind::Design {
            latest: 2,
            milestone: true
        }
    );
    assert!(t.shows("v2"));
    // Cancel writes nothing.
    t.ctrl_s();
    t.click_mark(("library_dialog", "cancel"));
    assert!(t.app.dialog.is_none());
    assert_eq!(t.versions("P/Plate")["latest"], json!(2));
}

#[test]
fn the_version_list_promotes_and_flags_milestones() {
    // LIB-05, LIB-06.
    let (mut t, _root) = T::with_project();
    t.plate(3);
    let p = t.row("P");
    t.double_click(p);
    t.click_mark(("data_panel_expand", "P/Plate"));
    // Newest first.
    let y = |t: &mut T, s: &str| t.rect_of(s).top();
    let (v3, v2, v1) = (y(&mut t, "v3"), y(&mut t, "v2"), y(&mut t, "v1"));
    assert!(v3 < v2 && v2 < v1, "{v3} {v2} {v1}");
    // Promote v2.
    let r = t.spot(("data_panel_version", "P/Plate#2"));
    t.hover(r);
    t.click_text("Promote");
    assert!(t.shows("Promote v2"));
    assert!(t.shows_containing("will not contain changes introduced by any newer versions"));
    t.type_text("back to v2");
    t.enter();
    let v = t.versions("P/Plate");
    assert_eq!(v["latest"], json!(4));
    assert_eq!(v["versions"][3]["promoted_from"], json!(2));
    assert_eq!(
        v["versions"][2]["description"],
        json!("v3"),
        "v3 is still listed"
    );
    let d = t.design().unwrap();
    assert_eq!((d.2, d.3), (4, 4), "the open document is v4");
    assert_eq!(t.app.session.document.features().len(), 1, "v2's content");
    // Create Milestone on v4: the flag shows on the version and the row.
    t.settle(2);
    let r = t.spot(("data_panel_version", "P/Plate#4"));
    t.hover(r);
    t.click_text("Create Milestone");
    assert!(t.shows("Create Milestone"));
    t.type_text("Release");
    t.enter();
    assert_eq!(
        t.versions("P/Plate")["versions"][3]["milestone"],
        json!("Release")
    );
    assert!(t.shows("Release"));
    assert_eq!(
        t.entries()[0].kind,
        ItemKind::Design {
            latest: 4,
            milestone: true
        }
    );
    // A later version without the flag: the row loses it; Create Milestone
    // on the later version (the right-click menu) moves it there.
    t.edit();
    t.run("library.save", json!({"description": "v5"}));
    assert_eq!(
        t.entries()[0].kind,
        ItemKind::Design {
            latest: 5,
            milestone: false
        }
    );
    let p = t.row("P/Plate");
    t.right_click(p);
    t.click_text("Create Milestone");
    t.type_text("Final");
    t.enter();
    assert_eq!(
        t.entries()[0].kind,
        ItemKind::Design {
            latest: 5,
            milestone: true
        }
    );
    // Edit Milestone renames it; Remove Milestone clears it.
    let r = t.spot(("data_panel_version", "P/Plate#5"));
    t.hover(r);
    t.click_text("Edit Milestone");
    assert!(t.shows("Edit Milestone"));
    t.click_text("Remove Milestone");
    assert_eq!(
        t.versions("P/Plate")["versions"][4]["milestone"],
        Value::Null
    );
}

#[test]
fn a_saved_version_shows_its_size_and_the_design_its_total() {
    let (mut t, root) = T::with_project();
    t.plate(2);
    let v = t.versions("P/Plate");
    let sizes: Vec<u64> = (0..2)
        .map(|i| v["versions"][i]["size"].as_u64().unwrap())
        .collect();
    assert!(sizes.iter().all(|&s| s > 0), "{sizes:?}");
    // The size is the file's size on disk.
    let file = root.join("P/Plate.cadtd/v2.cadt");
    assert_eq!(std::fs::metadata(file).unwrap().len(), sizes[1]);
    assert_eq!(v["total_size"].as_u64().unwrap(), sizes[0] + sizes[1]);
    // The panel shows each version's size and the total.
    let p = t.row("P");
    t.double_click(p);
    t.click_mark(("data_panel_expand", "P/Plate"));
    for s in &sizes {
        let shown = cad_library::format_size(*s);
        assert!(t.shows(&shown), "no {shown:?} on screen");
    }
    let total = cad_library::format_size(sizes[0] + sizes[1]);
    assert!(t.shows(&format!("2 versions · {total} in total")));
}

#[test]
fn an_older_version_is_out_of_date_until_saved_as_latest() {
    // LIB-07.
    let (mut t, _root) = T::with_project();
    t.plate(3);
    let p = t.row("P");
    t.double_click(p);
    t.click_mark(("data_panel_expand", "P/Plate"));
    let r = t.spot(("data_panel_version", "P/Plate#1"));
    t.hover(r);
    t.click_text("Open");
    let d = t.design().unwrap();
    assert_eq!((d.2, d.3), (1, 3));
    assert!(t.shows("Plate v1"));
    assert!(t.shows("out of date"));
    assert!(t.app.status.contains("out of date"), "{}", t.app.status);
    // Ctrl+S: Save As Latest with the warning.
    t.ctrl_s();
    let Some(Dialog::Library(dl)) = &t.app.dialog else {
        panic!()
    };
    let LibraryDialog::Version(v) = dl.as_ref() else {
        panic!()
    };
    assert_eq!(v.mode, VersionMode::SaveAsLatest);
    assert!(t.shows_containing("will not contain changes introduced by any newer versions"));
    t.type_text("v1 again");
    t.enter();
    let d = t.design().unwrap();
    assert_eq!((d.2, d.3), (4, 4));
    assert!(!t.shows("out of date"));
    assert!(t.shows("Plate v4"));
    // Double-click on a design opens its latest version.
    t.run("document.new", json!({}));
    assert!(t.design().is_none());
    let p = t.row("P/Plate");
    t.double_click(p);
    assert_eq!(t.design().unwrap().2, 4);
}

#[test]
fn rename_in_place_commits_on_enter_and_cancels_on_esc() {
    // LIB-09.
    let (mut t, root) = T::with_project();
    t.plate(2);
    let p = t.row("P");
    t.double_click(p);
    let p = t.row("P/Plate");
    t.right_click(p);
    t.click_text("Rename");
    assert!(t.app.data_panel.rename.is_some());
    t.retype("Nope");
    t.key(Key::Escape, Modifiers::NONE);
    assert!(t.app.data_panel.rename.is_none());
    assert_eq!(t.names(), ["Plate"]);
    let p = t.row("P/Plate");
    t.right_click(p);
    t.click_text("Rename");
    t.retype("Bracket");
    t.enter();
    assert_eq!(t.names(), ["Bracket"]);
    assert!(root.join("P").join("Bracket.cadtd").is_dir());
    assert_eq!(
        t.versions("P/Bracket")["versions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        t.design().unwrap().1,
        "P/Bracket",
        "the open document follows"
    );
    assert!(t.shows("Bracket v2"));
    // A refused name keeps the field with the message.
    let p = t.row("P/Bracket");
    t.right_click(p);
    t.click_text("Rename");
    t.retype("a|b");
    t.enter();
    assert!(t.app.data_panel.rename.is_some());
    assert!(t.app.data_panel.notice.is_some());
    // Projects rename too.
    t.key(Key::Escape, Modifiers::NONE);
    t.click_mark(("data_panel", "home"));
    let p = t.row("P");
    t.right_click(p);
    t.click_text("Rename");
    t.retype("Shop");
    t.enter();
    assert_eq!(t.names(), ["Shop"]);
}

#[test]
fn trash_restore_and_delete_forever() {
    // LIB-08.
    let (mut t, root) = T::with_project();
    t.plate(1);
    t.run("document.new", json!({}));
    let p = t.row("P");
    t.double_click(p);
    let p = t.row("P/Plate");
    t.right_click(p);
    t.click_text("Move to Trash");
    assert!(t.names().is_empty());
    t.click_mark(("data_panel", "trash"));
    assert!(t.app.data_panel.show_trash);
    assert!(t.shows("Plate"));
    assert!(t.shows_containing("from P/Plate"));
    t.click_text("Restore");
    t.click_mark(("data_panel", "back"));
    assert_eq!(t.names(), ["Plate"]);
    // Delete forever asks first.
    let p = t.row("P/Plate");
    t.right_click(p);
    t.click_text("Move to Trash");
    t.click_mark(("data_panel", "trash"));
    t.click_text("Delete forever");
    assert!(t.shows("Delete forever?"));
    t.click_text("Delete");
    assert!(t.shows("The trash is empty."));
    assert!(!root.join("P").join("Plate.cadtd").exists());
    // A project to the trash.
    t.click_mark(("data_panel", "home"));
    let p = t.row("P");
    t.right_click(p);
    t.click_text("Move to Trash");
    assert!(t.names().is_empty());
}

#[test]
fn copy_and_move_pick_a_location() {
    // LIB-10.
    let (mut t, _root) = T::with_project();
    t.run("library.new_folder", json!({"path": "P", "name": "Parts"}));
    t.plate(2);
    let p = t.row("P");
    t.double_click(p);
    let p = t.row("P/Plate");
    t.right_click(p);
    t.click_text("Copy…");
    assert!(t.shows("Copy Plate To"));
    t.click_mark(("library_location", "P/Parts"));
    t.click_mark(("library_dialog", "ok"));
    assert!(t.app.dialog.is_none());
    let copy = t.versions("P/Parts/Plate copy");
    assert_eq!(copy["versions"].as_array().unwrap().len(), 2);
    assert_eq!(
        t.versions("P/Plate")["latest"],
        json!(2),
        "the original is untouched"
    );
    // Move into the folder.
    let p = t.row("P/Plate");
    t.right_click(p);
    t.click_text("Move…");
    t.click_mark(("library_location", "P/Parts"));
    t.click_mark(("library_dialog", "ok"));
    let p = t.row("P/Parts");
    t.double_click(p);
    assert_eq!(t.names(), ["Plate", "Plate copy"]);
    assert_eq!(t.design().unwrap().1, "P/Parts/Plate");
    // The search finds designs in the folders of the project.
    t.click_mark(("data_panel", "back"));
    let s = t.spot(("data_panel", "search"));
    t.click(s);
    t.type_text("copy");
    t.settle(2);
    assert!(t.shows("Plate copy"));
    assert!(!t.shows("Parts"));
}

#[test]
fn two_hubs_are_two_tabs_and_the_open_documents_hub_is_shown() {
    // LIB-11.
    let mut t = T::new();
    t.hub("Local");
    t.hub("Shared");
    t.run("library.new_project", json!({"hub": "Shared", "name": "S"}));
    t.open_panel();
    assert!(marked(&t.h.ctx, ("data_panel_tab", "Local")).is_some());
    assert!(marked(&t.h.ctx, ("data_panel_tab", "Shared")).is_some());
    assert_eq!(t.app.data_panel.hubs().len(), 2);
    assert_eq!(t.app.data_panel.hub.as_deref(), Some("Local"));
    t.run("library.save", json!({"hub": "Shared", "path": "S/Plate"}));
    t.settle(2);
    assert_eq!(t.app.data_panel.hub.as_deref(), Some("Shared"));
    assert_eq!(t.app.data_panel.location, ["S"]);
    assert_eq!(t.names(), ["Plate"]);
    t.click_mark(("data_panel_tab", "Local"));
    assert_eq!(t.app.data_panel.hub.as_deref(), Some("Local"));
    assert!(t.names().is_empty());
    // Ctrl+S saves a version in the design's own hub.
    t.edit();
    t.ctrl_s();
    t.enter();
    let v = cad_api::execute(
        &mut t.app.session,
        "library.versions",
        &json!({"hub": "Shared", "path": "S/Plate"}),
    )
    .unwrap();
    assert_eq!(v["latest"], json!(2));
}

#[test]
fn a_broken_hub_shows_its_problem_and_the_others_still_work() {
    // LIB-14.
    let mut t = T::new();
    t.hub("Local");
    let gone =
        std::env::temp_dir().join(format!("deuteriumcad-app-missing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&gone);
    assert!(
        t.app
            .run(
                "library.add_hub",
                json!({"name": "Gone", "path": gone.display().to_string()}),
            )
            .is_err()
    );
    t.open_panel();
    t.click_mark(("data_panel_tab", "Gone"));
    assert!(t.shows("\u{26a0} Gone"));
    assert!(t.shows("This hub cannot be used:"));
    t.click_mark(("data_panel_tab", "Local"));
    assert!(t.shows("New Project"));
    assert!(t.app.data_panel.entries().is_ok());
}

#[test]
fn a_google_drive_hub_without_a_sign_in_shows_its_problem() {
    let mut t = T::new();
    t.hub("Local");
    let r = t.run(
        "library.add_hub",
        json!({"name": "Drive", "kind": "gdrive", "client_id": "id", "client_secret": "s"}),
    );
    assert_eq!(r["ok"], json!(false));
    t.open_panel();
    t.click_mark(("data_panel_tab", "Drive"));
    assert!(t.shows("This hub cannot be used:"));
    assert!(t.shows_containing("Google Drive"));
    assert!(t.shows("Sign in"));
    // The client is not known to the panel (an agent added the hub): Sign in
    // asks for it in the preferences.
    t.click_text("Sign in");
    let Some(Dialog::Preferences { page, drive, .. }) = &t.app.dialog else {
        panic!("{:?}", t.app.dialog)
    };
    assert_eq!(*page, PrefsPage::Library);
    assert_eq!(drive.as_ref().unwrap().name, "Drive");
    assert!(t.shows("Client id"));
    assert!(t.shows("Client secret"));
    assert!(t.shows("Root folder name"));
    // Kept with the hub list, restored as a Drive hub.
    t.app.data_panel.drive.insert(
        "Drive".into(),
        DriveCreds {
            client_id: "id".into(),
            client_secret: "s".into(),
            root_name: DEFAULT_DRIVE_ROOT.into(),
            ..Default::default()
        },
    );
    let mut storage = Memory::default();
    eframe::App::save(&mut t.app, &mut storage);
    let saved = LibrarySettings::load(&storage).unwrap();
    let d = saved.hubs.iter().find(|h| h.name == "Drive").unwrap();
    assert_eq!(d.kind, "gdrive");
    assert_eq!(d.drive.as_ref().unwrap().client_id, "id");
    let (_h, mut app) = restart(&storage);
    let rows = hub_rows(&mut app);
    let drive = rows.iter().find(|h| h.name == "Drive").unwrap();
    assert_eq!(drive.kind, "gdrive");
    assert!(!drive.ok);
    assert_eq!(app.data_panel.drive["Drive"].client_id, "id");
}

#[test]
fn preferences_add_and_remove_hubs() {
    let mut t = T::new();
    let dir = Temp::new();
    let path = dir.0.join("shop");
    t.click_text("Edit");
    t.click_text("Preferences");
    t.click_text("Library…");
    assert!(matches!(
        t.app.dialog,
        Some(Dialog::Preferences {
            page: PrefsPage::Library,
            ..
        })
    ));
    assert!(t.shows("No hub yet."));
    t.click_mark(("preferences", "hub_name"));
    t.type_text("Shop");
    t.click_mark(("preferences", "hub_path"));
    t.type_text(&path.display().to_string());
    t.click_mark(("preferences", "add"));
    assert!(
        path.join(".deuteriumcad-hub.ron").exists(),
        "created with the marker"
    );
    assert_eq!(hub_rows(&mut t.app)[0].name, "Shop");
    assert!(t.shows("Folder"));
    // Add Folder… is a guarded native dialog.
    t.click_text("Add Folder…");
    assert!(t.app.status.starts_with("Add Folder: "), "{}", t.app.status);
    // Add Google Drive… opens its form; Sign in starts the consent without a
    // browser here and waits for nothing.
    t.click_mark(("preferences", "add_drive"));
    t.click_mark(("preferences", "drive_name"));
    t.type_text("Drive");
    t.click_mark(("preferences", "drive_client_id"));
    t.type_text("client");
    t.click_mark(("preferences", "drive_sign_in"));
    let login = t
        .app
        .data_panel
        .login
        .as_ref()
        .expect("sign-in in progress");
    assert!(login.url.contains("accounts.google.com"), "{}", login.url);
    assert!(
        t.app.status.contains("opening a browser is off"),
        "{}",
        t.app.status
    );
    assert!(t.shows_containing("Waiting for the browser"));
    t.click_mark(("preferences", "drive_cancel"));
    assert!(t.app.data_panel.login.is_none());
    // Remove forgets the hub; its folder stays.
    t.click_mark(("preferences_remove", "Shop"));
    assert!(hub_rows(&mut t.app).is_empty());
    assert!(path.exists());
}

#[test]
fn upload_and_plain_files() {
    // LIB-12, LIB-13.
    let (mut t, _root) = T::with_project();
    let dir = Temp::new();
    let file = dir.0.join("loose.cadt");
    t.edit();
    t.run("document.save", json!({"path": file.display().to_string()}));
    // Ctrl+S on a document from a plain file writes the file.
    let before = cad_io::load_document(&file).unwrap().def().features.len();
    t.edit();
    t.ctrl_s();
    assert!(t.app.dialog.is_none());
    assert!(cad_io::load_document(&file).unwrap().def().features.len() > before);
    assert!(t.design().is_none());
    // Upload: the button is a guarded native dialog; the file goes in as v1.
    let p = t.row("P");
    t.double_click(p);
    t.click_text("Upload");
    assert!(t.app.status.starts_with("Upload: "), "{}", t.app.status);
    assert!(upload_file(&mut t.app, "Local", "P", &file));
    assert_eq!(t.names(), ["loose"]);
    let saved = std::fs::read(&file).unwrap();
    let v1 = std::fs::read(_root.join("P").join("loose.cadtd").join("v1.cadt")).unwrap();
    assert_eq!(v1, saved);
    assert!(!upload_file(&mut t.app, "Local", "P", &file), "a clash");
    assert!(
        t.app
            .data_panel
            .notice
            .as_ref()
            .unwrap()
            .contains("already exists")
    );
}

/// Writes pictures of the panel and the Save dialog when
/// `DEUTERIUMCAD_PREVIEW_DIR` is set.
#[test]
fn preview_data_panel() {
    let Some(dir) = headless::output_dir() else {
        return;
    };
    let (mut t, _root) = T::with_project();
    t.run("library.new_project", json!({"name": "Fixtures"}));
    t.run("library.pin", json!({"project": "P"}));
    t.run("library.new_folder", json!({"path": "P", "name": "Parts"}));
    t.plate(3);
    t.run(
        "library.set_milestone",
        json!({"path": "P/Plate", "version": 3, "name": "Review"}),
    );
    let root_img = {
        t.settle(3);
        t.h.app_frame(&mut t.app)
    };
    root_img.save_png(&dir.join("data_panel_projects.png"), 1);
    let p = t.row("P");
    t.double_click(p);
    t.click_mark(("data_panel_expand", "P/Plate"));
    let r = t.spot(("data_panel_version", "P/Plate#2"));
    t.hover(r);
    t.h.app_frame(&mut t.app)
        .save_png(&dir.join("data_panel.png"), 1);
    t.edit();
    t.ctrl_s();
    t.settle(3);
    t.h.app_frame(&mut t.app)
        .save_png(&dir.join("data_panel_save_version.png"), 1);
    t.key(Key::Escape, Modifiers::NONE);
    t.run("document.new", json!({}));
    t.ctrl_s();
    t.settle(3);
    t.h.app_frame(&mut t.app)
        .save_png(&dir.join("data_panel_save.png"), 1);
}

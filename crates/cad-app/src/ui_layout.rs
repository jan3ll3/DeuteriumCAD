//! The arrangement of the window that survives a restart: which panels are
//! shown (the sketch palette among them), the grid and snap settings,
//! which origin planes and axes are shown and the preferences of the
//! session. Window positions, panel widths and collapsed sections live in
//! egui's memory, which eframe stores next to it (the `persistence`
//! feature); both are written by [`eframe::App::save`] on exit and every 30
//! seconds.

use crate::app::CadApp;
use crate::sketch_settings::{AutoSettings, GridSettings, SnapSettings};
use crate::visibility::OriginVisibility;
use serde::{Deserialize, Serialize};

/// Key of [`UiLayout`] in the eframe storage.
pub const STORAGE_KEY: &str = "deuteriumcad_layout";
/// The layout key used before the rename to DeuteriumCAD; still read.
const LEGACY_STORAGE_KEY: &str = "cadtool_layout";

/// Panel visibility and sketch preferences kept between runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiLayout {
    /// Browser panel shown.
    pub browser: bool,
    /// Themes and dock states, with defaults for older saved layouts.
    pub appearance: crate::appearance::Appearance,
    /// Properties panel shown.
    pub properties: bool,
    /// Timeline shown.
    pub timeline: bool,
    /// Messages panel shown.
    pub messages: bool,
    /// Sketch palette shown in sketch mode.
    pub sketch_palette: bool,
    /// Layout grid shown.
    pub layout_grid: bool,
    /// Grid shown on the sketch plane.
    pub sketch_grid: bool,
    /// Snap to the grid while sketching.
    pub snap_to_grid: bool,
    /// Object snaps.
    pub snaps: SnapSettings,
    /// Grid spacing.
    pub grid: GridSettings,
    /// AutoConstrain and Auto Dimension preferences.
    pub auto: AutoSettings,
    /// Origin planes and axes shown in the viewport (the light bulbs of the
    /// browser's Origin folder).
    pub origin: OriginVisibility,
    /// Preference "Auto hide sketch on feature creation".
    pub auto_hide_sketch: bool,
    /// Preference "Marking menu gestures".
    pub marking_gestures: bool,
    /// Preference: what the marking menu's eight wedges run.
    pub marking_slots: Vec<String>,
    /// Data Panel shown.
    pub data_panel: bool,
    /// Width of the Data Panel in points.
    pub data_panel_width: f32,
    /// The keyboard shortcuts the user changed: id → keys (none: removed).
    pub shortcuts: std::collections::BTreeMap<String, Vec<String>>,
}

impl Default for UiLayout {
    fn default() -> Self {
        Self {
            browser: true,
            appearance: Default::default(),
            properties: true,
            timeline: true,
            messages: false,
            sketch_palette: true,
            layout_grid: true,
            sketch_grid: true,
            snap_to_grid: true,
            snaps: SnapSettings::default(),
            grid: GridSettings::default(),
            auto: AutoSettings::default(),
            origin: OriginVisibility::default(),
            auto_hide_sketch: cad_api::Preferences::default().auto_hide_sketch,
            marking_gestures: cad_api::Preferences::default().marking_gestures,
            marking_slots: cad_api::Preferences::default().marking_slots,
            data_panel: false,
            data_panel_width: crate::data_panel::DEFAULT_WIDTH,
            shortcuts: Default::default(),
        }
    }
}

/// The stored marking menu slots made usable: eight entries, each a built-in
/// id or a command that still exists (else the default item for that wedge).
fn valid_slots(stored: &[String]) -> Vec<String> {
    (0..8)
        .map(|i| {
            stored
                .get(i)
                .filter(|id| {
                    cad_api::MARKING_BUILTINS.contains(&id.as_str())
                        || cad_api::find_command(id).is_some()
                })
                .cloned()
                .unwrap_or_else(|| cad_api::MARKING_BUILTINS[i].to_string())
        })
        .collect()
}

impl UiLayout {
    /// The arrangement of `app` now.
    pub fn capture(app: &CadApp) -> Self {
        let o = &app.sketch.options;
        Self {
            browser: app.show_browser,
            appearance: app.appearance.clone(),
            properties: app.show_properties,
            timeline: app.show_timeline,
            messages: app.show_messages,
            sketch_palette: app.show_palette,
            layout_grid: app.show_grid,
            sketch_grid: o.show_grid,
            snap_to_grid: o.snap_to_grid,
            snaps: o.snaps,
            grid: o.grid,
            auto: o.auto,
            origin: app.origin,
            auto_hide_sketch: app.session.prefs.auto_hide_sketch,
            marking_gestures: app.session.prefs.marking_gestures,
            marking_slots: app.session.prefs.marking_slots.clone(),
            data_panel: app.data_panel.open,
            data_panel_width: app.data_panel.width,
            shortcuts: app.keymap.to_stored(),
        }
    }

    /// Gives `app` this arrangement.
    pub fn apply(&self, app: &mut CadApp) {
        app.show_browser = self.browser;
        app.appearance = self.appearance.clone();
        app.show_properties = self.properties;
        app.show_timeline = self.timeline;
        app.show_messages = self.messages;
        app.show_palette = self.sketch_palette;
        app.show_grid = self.layout_grid;
        let o = &mut app.sketch.options;
        o.show_grid = self.sketch_grid;
        o.snap_to_grid = self.snap_to_grid;
        o.snaps = self.snaps;
        o.grid = self.grid;
        o.auto = self.auto;
        app.origin = self.origin;
        app.session.prefs.auto_hide_sketch = self.auto_hide_sketch;
        app.session.prefs.marking_gestures = self.marking_gestures;
        app.session.prefs.marking_slots = valid_slots(&self.marking_slots);
        app.data_panel.open = self.data_panel;
        app.data_panel.width = self.data_panel_width;
        app.data_panel.mark_stale();
        app.keymap = crate::keymap::Keymap::from_stored(&self.shortcuts);
    }

    /// The arrangement saved in `storage`, if any (and readable).
    pub fn load(storage: &dyn eframe::Storage) -> Option<Self> {
        eframe::get_value(storage, STORAGE_KEY)
            .or_else(|| eframe::get_value(storage, LEGACY_STORAGE_KEY))
    }

    /// Saves the arrangement in `storage`.
    pub fn store(&self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, STORAGE_KEY, self);
    }
}

/// Key of [`LibrarySettings`] in the eframe storage.
pub const LIBRARY_KEY: &str = "deuteriumcad_library";
/// The library key used before the rename to DeuteriumCAD; still read.
const LEGACY_LIBRARY_KEY: &str = "cadtool_library";

/// One hub of Edit > Preferences > Library.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HubSetting {
    /// The tab name.
    pub name: String,
    /// `folder` (the default) or `gdrive`.
    pub kind: String,
    /// The folder of a folder hub.
    pub path: String,
    /// What restores a Google Drive hub.
    pub drive: Option<crate::data_panel::DriveCreds>,
}

/// The library hubs kept between runs (Edit > Preferences > Library). They
/// are re-added at startup; a hub whose folder has gone stays listed and its
/// tab shows the problem.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibrarySettings {
    /// The hubs in tab order.
    pub hubs: Vec<HubSetting>,
}

impl LibrarySettings {
    /// The hubs of `app`'s session now.
    pub fn capture(app: &mut CadApp) -> Self {
        let rows = crate::data_panel::hub_rows(app);
        let hubs = rows
            .into_iter()
            .map(|h| {
                if h.kind == "gdrive" {
                    let drive = crate::data_panel::drive_creds(app, &h.name);
                    HubSetting {
                        name: h.name,
                        kind: h.kind,
                        path: String::new(),
                        drive: Some(drive),
                    }
                } else {
                    HubSetting {
                        name: h.name,
                        kind: h.kind,
                        path: h.path,
                        drive: None,
                    }
                }
            })
            .collect();
        Self { hubs }
    }

    /// Adds these hubs to `app`'s session (a missing folder is not created:
    /// its tab reports it).
    pub fn apply(&self, app: &mut CadApp) {
        for h in &self.hubs {
            if h.kind == "gdrive" {
                let creds = h.drive.clone().unwrap_or_default();
                crate::data_panel::add_drive_hub(app, &h.name, &creds);
                continue;
            }
            let _ = cad_api::execute(
                &mut app.session,
                "library.add_hub",
                &serde_json::json!({"name": h.name, "path": h.path}),
            );
        }
        app.data_panel.mark_stale();
    }

    /// The hubs saved in `storage`, if any (and readable).
    pub fn load(storage: &dyn eframe::Storage) -> Option<Self> {
        eframe::get_value(storage, LIBRARY_KEY)
            .or_else(|| eframe::get_value(storage, LEGACY_LIBRARY_KEY))
    }

    /// Saves the hubs in `storage`.
    pub fn store(&self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, LIBRARY_KEY, self);
    }
}

/// View → Reset Layout: every panel shown (messages closed), windows back at
/// their default places and the side panels at their default widths. Grid,
/// snap and AutoConstrain settings, the origin's light bulbs and the
/// preferences are kept.
pub fn reset(app: &mut CadApp, ctx: &egui::Context) {
    let keep = UiLayout::capture(app);
    let mut appearance = keep.appearance.clone();
    appearance.reset_docks();
    app.focus_canvas = false;
    UiLayout {
        appearance,
        snaps: keep.snaps,
        grid: keep.grid,
        auto: keep.auto,
        layout_grid: keep.layout_grid,
        sketch_grid: keep.sketch_grid,
        snap_to_grid: keep.snap_to_grid,
        origin: keep.origin,
        auto_hide_sketch: keep.auto_hide_sketch,
        marking_gestures: keep.marking_gestures,
        marking_slots: keep.marking_slots,
        shortcuts: keep.shortcuts,
        ..UiLayout::default()
    }
    .apply(app);
    ctx.memory_mut(|m| m.reset_areas());
    ctx.data_mut(|d| {
        for id in ["browser", "properties", crate::data_panel::PANEL_ID] {
            d.remove::<egui::PanelState>(egui::Id::new(id));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{self, enter_sketch, new_app};
    use std::collections::HashMap;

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

    /// The application as eframe starts it with `storage`: egui memory
    /// restored first, then the app created.
    fn restart(storage: &Memory) -> (headless::Headless, CadApp) {
        let h = headless::Headless::new(headless::SCREEN, 1.0);
        if let Some(mem) = eframe::get_value::<egui::Memory>(storage, "egui") {
            h.ctx.memory_mut(|m| *m = mem);
        }
        let mut cc = eframe::CreationContext::_new_kittest(h.ctx.clone());
        cc.storage = Some(storage as &dyn eframe::Storage);
        let app = CadApp::new(&cc, None, None, None);
        (h, app)
    }

    fn save(h: &headless::Headless, app: &mut CadApp, storage: &mut Memory) {
        eframe::App::save(app, storage);
        h.ctx.memory(|m| eframe::set_value(storage, "egui", m));
    }

    #[test]
    fn layout_round_trips_through_the_storage() {
        let (h, mut app) = new_app(1.0);
        let changed = UiLayout {
            browser: false,
            appearance: crate::appearance::Appearance {
                theme: crate::appearance::ThemePreset::Cobalt,
                ribbon: crate::appearance::DockMode::Compact,
                navigation: crate::appearance::DockMode::Hidden,
                ..Default::default()
            },
            properties: false,
            timeline: false,
            messages: true,
            sketch_palette: false,
            layout_grid: false,
            sketch_grid: false,
            snap_to_grid: false,
            snaps: SnapSettings {
                object_snap: false,
                midpoints: false,
                other_geometry: false,
                ..Default::default()
            },
            grid: GridSettings {
                adaptive: false,
                spacing: 2.5,
            },
            auto: AutoSettings {
                tolerance: 0.05,
                angle: 1.0,
                chain: true,
            },
            origin: OriginVisibility {
                planes: [true, false, true],
                axes: [false, true, false],
            },
            auto_hide_sketch: false,
            marking_gestures: true,
            marking_slots: [
                "model.extrude",
                "press_pull",
                "redo",
                "hole",
                "sketch",
                "move",
                "undo",
                "sketch.finish",
            ]
            .map(String::from)
            .to_vec(),
            data_panel: true,
            data_panel_width: 333.0,
            shortcuts: [("sketch.line".to_string(), vec!["Ctrl+Shift+L".to_string()])].into(),
        };
        assert_ne!(changed, UiLayout::default());
        assert_eq!(UiLayout::capture(&app), UiLayout::default());
        changed.apply(&mut app);
        assert_eq!(UiLayout::capture(&app), changed);
        let mut storage = Memory::default();
        save(&h, &mut app, &mut storage);
        assert_eq!(UiLayout::load(&storage), Some(changed.clone()));
        let (_, restarted) = restart(&storage);
        assert_eq!(UiLayout::capture(&restarted), changed);
        // Nothing stored, or something unreadable: the defaults.
        let (_, fresh) = restart(&Memory::default());
        assert_eq!(UiLayout::capture(&fresh), UiLayout::default());
        let mut broken = Memory::default();
        eframe::Storage::set_string(&mut broken, STORAGE_KEY, "(not a layout".into());
        assert_eq!(UiLayout::load(&broken), None);
        // Fields added later read as their defaults.
        let mut partial = Memory::default();
        eframe::Storage::set_string(&mut partial, STORAGE_KEY, "(browser: false)".into());
        let l = UiLayout::load(&partial).unwrap();
        assert!(!l.browser && l.properties && l.snaps == SnapSettings::default());
    }

    #[test]
    fn marking_menu_preferences_survive_a_restart() {
        let (h, mut app) = new_app(1.0);
        assert!(!app.session.prefs.marking_gestures, "off by default");
        app.run(
            "preferences.set",
            serde_json::json!({
                "marking_gestures": true,
                "marking_slots": ["model.extrude", "press_pull", "redo", "hole",
                                  "sketch", "move", "undo", "delete"],
            }),
        )
        .unwrap();
        let mut storage = Memory::default();
        save(&h, &mut app, &mut storage);
        let (_, restarted) = restart(&storage);
        assert!(restarted.session.prefs.marking_gestures);
        assert_eq!(restarted.session.prefs.marking_slots[0], "model.extrude");
        assert_eq!(restarted.session.prefs.marking_slots[7], "delete");
        // A stored command that no longer exists, or a short list, falls
        // back to the default item for that wedge.
        let mut old = Memory::default();
        eframe::Storage::set_string(
            &mut old,
            STORAGE_KEY,
            "(marking_gestures: true, marking_slots: [\"gone.command\", \"undo\"])".into(),
        );
        let (_, restarted) = restart(&old);
        let slots = &restarted.session.prefs.marking_slots;
        assert_eq!(slots.len(), 8);
        assert_eq!((slots[0].as_str(), slots[1].as_str()), ("repeat", "undo"));
        assert_eq!(slots[7], "delete");
        // Reset Layout keeps them, as the other preferences.
        let (h2, mut app2) = restart(&storage);
        reset(&mut app2, &h2.ctx);
        assert!(app2.session.prefs.marking_gestures);
        assert_eq!(app2.session.prefs.marking_slots[0], "model.extrude");
    }

    #[test]
    fn panel_width_survives_a_restart() {
        let (mut h, mut app) = new_app(1.0);
        enter_sketch(&mut h, &mut app);
        // Widen the browser.
        let browser = egui::Id::new("browser");
        let width = |h: &headless::Headless| {
            h.ctx
                .data_mut(|d| d.get_persisted::<egui::PanelState>(browser))
                .map(|s| s.size().x)
        };
        let before = width(&h).expect("browser panel state");
        let edge = egui::pos2(before - 1.0, 400.0);
        h.app_frame_with(&mut app, vec![headless::pointer_move(edge.x, edge.y)]);
        h.app_frame_with(
            &mut app,
            vec![headless::pointer_button(edge.x, edge.y, true)],
        );
        for x in [edge.x + 20.0, edge.x + 50.0, edge.x + 80.0] {
            h.app_frame_with(&mut app, vec![headless::pointer_move(x, edge.y)]);
        }
        h.app_frame_with(
            &mut app,
            vec![headless::pointer_button(edge.x + 80.0, edge.y, false)],
        );
        h.settle(&mut app, 2);
        let wider = width(&h).unwrap();
        assert!((wider - (before + 80.0)).abs() < 2.0, "{before} -> {wider}");
        // Save, start again, reopen the sketch.
        let mut storage = Memory::default();
        save(&h, &mut app, &mut storage);
        let (mut h2, mut app2) = restart(&storage);
        h2.settle(&mut app2, 3);
        assert!((width(&h2).unwrap() - wider).abs() < 1.0);
        // Reset Layout restores the panel width.
        reset(&mut app2, &h2.ctx);
        h2.settle(&mut app2, 3);
        assert!((width(&h2).unwrap() - before).abs() < 1.0);
    }
}

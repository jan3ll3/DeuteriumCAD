//! Local recovery copies. Normal files and library versions are never overwritten.

use cad_doc::{Document, DocumentDef};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SETTINGS_KEY: &str = "deuteriumcad.local_recovery.v1";
/// The settings key used before the rename to DeuteriumCAD; still read.
const LEGACY_SETTINGS_KEY: &str = "cadtool.local_recovery.v1";
const MANIFEST: &str = "recovery.json";
static SERIAL: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub enabled: bool,
    pub interval_seconds: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_seconds: 60,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Record {
    version: u32,
    name: String,
    source: Option<PathBuf>,
    written_ms: u64,
    snapshot: String,
}

pub struct Recovery {
    folder: PathBuf,
    record: Option<Record>,
    error: Option<String>,
}

struct Slot {
    folder: PathBuf,
    // Held for the entire document lifetime, including background writes.
    _lock: File,
}

type WriteResult = Result<(DocumentDef, u64), String>;

pub struct Autosave {
    pub settings: Settings,
    root: Option<PathBuf>,
    baseline: Option<DocumentDef>,
    snapshot: Option<DocumentDef>,
    slot: Option<Slot>,
    claimed: Vec<Slot>,
    worker: Option<JoinHandle<WriteResult>>,
    last_attempt: Instant,
    pub last_saved_ms: Option<u64>,
    pub error: Option<String>,
    pub recoveries: Vec<Recovery>,
    pub dialog_open: bool,
    discard: Option<PathBuf>,
}

impl Default for Autosave {
    fn default() -> Self {
        // Test/headless applications never write to the user's disk.
        Self {
            settings: Settings::default(),
            root: None,
            baseline: None,
            snapshot: None,
            slot: None,
            claimed: Vec::new(),
            worker: None,
            last_attempt: Instant::now(),
            last_saved_ms: None,
            error: None,
            recoveries: Vec::new(),
            dialog_open: false,
            discard: None,
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn unique_id() -> String {
    format!(
        "{:x}-{:x}-{:x}",
        now_ms(),
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    )
}

/// Use per-user local storage, never the working directory or a cloud hub.
fn recovery_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let base =
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join("Library/Application Support"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|p| Path::new(p).is_absolute())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/state")));
    let base = base?;
    let dir = base.join("DeuteriumCAD/Recovery");
    // Before the rename the folder was spelled `dueteriumCAD`: move it over
    // once so unsaved work from an older build is still offered.
    let legacy = base.join("dueteriumCAD/Recovery");
    if !dir.exists() && legacy.is_dir() {
        let _ = fs::create_dir_all(base.join("DeuteriumCAD"));
        let _ = fs::rename(&legacy, &dir);
    }
    Some(dir)
}

fn lock(folder: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(folder.join(".lock"))?;
    file.try_lock().map_err(io::Error::other)?;
    Ok(file)
}

fn valid_snapshot(name: &str) -> bool {
    name.starts_with("snapshot-")
        && name.ends_with(".cadt")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        && !name.contains("..")
}

fn read_record(folder: &Path) -> Result<Record, String> {
    let bytes = fs::read(folder.join(MANIFEST)).map_err(|e| e.to_string())?;
    let record: Record = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if record.version != 1 || !valid_snapshot(&record.snapshot) {
        return Err("Unsupported recovery record".into());
    }
    Ok(record)
}

/// Publish the manifest last. An interrupted write leaves the old complete
/// snapshot discoverable; filenames are immutable and local to one session.
fn write_snapshot(folder: &Path, def: DocumentDef, source: Option<PathBuf>) -> WriteResult {
    let snapshot = format!("snapshot-{}.cadt", unique_id());
    let document = Document::from_def(def.clone());
    cad_io::native::save_document(&folder.join(&snapshot), &document).map_err(|e| e.to_string())?;
    let record = Record {
        version: 1,
        name: def.name.clone(),
        source,
        written_ms: now_ms(),
        snapshot,
    };
    let bytes = serde_json::to_vec_pretty(&record).map_err(|e| e.to_string())?;
    let temp = folder.join("recovery.json.saving");
    let mut file = File::create(&temp).map_err(|e| e.to_string())?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(&temp, folder.join(MANIFEST)).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    File::open(folder)
        .and_then(|f| f.sync_all())
        .map_err(|e| e.to_string())?;
    // Only prune after publication; a failed save cannot erase the prior copy.
    if let Ok(entries) = fs::read_dir(folder) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if valid_snapshot(&name) && name != record.snapshot {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok((def, record.written_ms))
}

impl Autosave {
    pub fn local(storage: Option<&dyn eframe::Storage>, document: &Document) -> Self {
        let mut state = Self::default();
        if let Some(storage) = storage {
            state.settings = eframe::get_value(storage, SETTINGS_KEY)
                .or_else(|| eframe::get_value(storage, LEGACY_SETTINGS_KEY))
                .unwrap_or_default();
        }
        state.settings.interval_seconds = state.settings.interval_seconds.clamp(30, 300);
        state.root = recovery_dir();
        state.baseline = Some(document.def().clone());
        if state.root.is_none() {
            state.error = Some("Local recovery storage is unavailable".into());
        }
        state.refresh();
        state.dialog_open = !state.recoveries.is_empty();
        state
    }

    pub fn store(&self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, SETTINGS_KEY, &self.settings);
    }

    pub fn refresh(&mut self) {
        self.recoveries.clear();
        let Some(root) = &self.root else {
            return;
        };
        let entries = match fs::read_dir(root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return,
            Err(e) => {
                self.error = Some(format!("Cannot scan recovery copies: {e}"));
                return;
            }
        };
        for entry in entries.flatten() {
            let folder = entry.path();
            if !entry.file_name().to_string_lossy().starts_with("session-")
                || !entry.file_type().is_ok_and(|t| t.is_dir())
                || !folder.join(MANIFEST).exists()
            {
                continue;
            }
            // Live documents (including another running application) stay hidden.
            let Ok(_guard) = lock(&folder) else {
                continue;
            };
            let (record, error) = match read_record(&folder) {
                Ok(record) => {
                    let error = if folder.join(&record.snapshot).is_file() {
                        None
                    } else {
                        Some("The recovery snapshot is missing".into())
                    };
                    (Some(record), error)
                }
                Err(e) => (None, Some(e)),
            };
            self.recoveries.push(Recovery {
                folder,
                record,
                error,
            });
        }
        self.recoveries
            .sort_by_key(|r| std::cmp::Reverse(r.record.as_ref().map_or(0, |r| r.written_ms)));
    }

    fn finish(&mut self, wait: bool) {
        if self
            .worker
            .as_ref()
            .is_some_and(|w| wait || w.is_finished())
        {
            let worker = self.worker.take().expect("worker exists");
            match worker
                .join()
                .unwrap_or_else(|_| Err("Recovery writer stopped unexpectedly".into()))
            {
                Ok((def, time)) => {
                    self.snapshot = Some(def);
                    self.last_saved_ms = Some(time);
                    self.error = None;
                }
                Err(e) => self.error = Some(format!("Autosave failed: {e}")),
            }
        }
    }

    pub fn due(&mut self) -> bool {
        self.finish(false);
        self.root.is_some()
            && self.settings.enabled
            && self.worker.is_none()
            && self.last_attempt.elapsed() >= Duration::from_secs(self.settings.interval_seconds)
    }

    fn start(&mut self, document: &Document, source: Option<PathBuf>) {
        if self.root.is_none() || !self.settings.enabled || self.worker.is_some() {
            return;
        }
        self.last_attempt = Instant::now();
        let def = document.def();
        if self.baseline.as_ref() == Some(def) {
            self.retire();
            return;
        }
        if self.snapshot.as_ref() == Some(def) {
            return;
        }
        if self.slot.is_none() {
            let folder = self
                .root
                .as_ref()
                .expect("root exists")
                .join(format!("session-{}", unique_id()));
            match fs::create_dir_all(&folder).and_then(|()| lock(&folder)) {
                Ok(guard) => {
                    self.slot = Some(Slot {
                        folder,
                        _lock: guard,
                    })
                }
                Err(e) => {
                    self.error = Some(format!("Cannot create recovery copy: {e}"));
                    return;
                }
            }
        }
        let folder = self.slot.as_ref().expect("slot exists").folder.clone();
        let def = def.clone();
        match std::thread::Builder::new()
            .name("local-autosave".into())
            .spawn(move || write_snapshot(&folder, def, source))
        {
            Ok(worker) => self.worker = Some(worker),
            Err(e) => self.error = Some(format!("Cannot start autosave: {e}")),
        }
    }

    pub fn tick(&mut self, document: &Document, source: Option<PathBuf>, ctx: &egui::Context) {
        self.start(document, source);
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    /// Switching documents and closing flush their latest committed edits.
    pub fn flush(&mut self, document: &Document, source: Option<PathBuf>) {
        self.finish(true);
        self.start(document, source);
        self.finish(true);
    }

    fn retire(&mut self) {
        self.finish(true);
        let slots: Vec<_> = self
            .slot
            .take()
            .into_iter()
            .chain(self.claimed.drain(..))
            .collect();
        for slot in slots {
            // Remove discoverability while still holding the document lock.
            if let Err(e) = fs::remove_file(slot.folder.join(MANIFEST))
                && e.kind() != io::ErrorKind::NotFound
            {
                self.error = Some(format!("Cannot retire recovery copy: {e}"));
                continue;
            }
            let folder = slot.folder.clone();
            drop(slot); // Windows cannot remove an open lock file.
            let _ = fs::remove_dir_all(folder);
        }
        self.snapshot = None;
        self.last_saved_ms = None;
    }

    pub fn saved(&mut self, document: &Document) {
        self.retire();
        self.baseline = Some(document.def().clone());
    }

    pub fn changed_document(&mut self, document: &Document) {
        self.finish(true);
        self.slot = None; // Keep the unsaved snapshot for recovery on next launch.
        self.claimed.clear();
        self.baseline = Some(document.def().clone());
        self.snapshot = None;
        self.last_saved_ms = None;
        self.last_attempt = Instant::now();
    }

    fn recover(&mut self, folder: &Path) -> Result<Document, String> {
        let guard = lock(folder).map_err(|e| format!("Recovery copy is in use: {e}"))?;
        let record = read_record(folder)?;
        let document = cad_io::native::load_document(&folder.join(&record.snapshot))
            .map_err(|e| e.to_string())?;
        // Recovery stays on disk and locked until a real save succeeds.
        self.changed_document(&document);
        self.baseline = None;
        self.snapshot = Some(document.def().clone());
        self.claimed.push(Slot {
            folder: folder.to_owned(),
            _lock: guard,
        });
        self.error = None;
        self.refresh();
        Ok(document)
    }

    fn discard(&mut self, folder: &Path) -> Result<(), String> {
        let guard = lock(folder).map_err(|e| format!("Recovery copy is in use: {e}"))?;
        fs::remove_file(folder.join(MANIFEST)).map_err(|e| e.to_string())?;
        drop(guard);
        fs::remove_dir_all(folder).map_err(|e| e.to_string())?;
        self.refresh();
        Ok(())
    }
}

fn age(time: u64) -> String {
    let seconds = now_ms().saturating_sub(time) / 1000;
    if seconds < 60 {
        "Just now".into()
    } else if seconds < 3600 {
        format!("{} minutes ago", seconds / 60)
    } else if seconds < 86400 {
        format!("{} hours ago", seconds / 3600)
    } else {
        format!("{} days ago", seconds / 86400)
    }
}

pub fn settings(app: &mut crate::app::CadApp, ui: &mut egui::Ui) {
    ui.separator();
    ui.strong("Local recovery");
    ui.checkbox(
        &mut app.autosave.settings.enabled,
        "Automatically save recovery copies",
    );
    ui.add_enabled_ui(app.autosave.settings.enabled, |ui| {
        ui.horizontal(|ui| {
            ui.label("Save every");
            egui::ComboBox::from_id_salt("autosave_interval")
                .selected_text(format!(
                    "{} seconds",
                    app.autosave.settings.interval_seconds
                ))
                .show_ui(ui, |ui| {
                    for seconds in [30, 60, 120, 300] {
                        ui.selectable_value(
                            &mut app.autosave.settings.interval_seconds,
                            seconds,
                            format!("{seconds} seconds"),
                        );
                    }
                });
        });
    });
    ui.small(
        "Recovery copies stay on this computer. Save still writes your file or library version.",
    );
    if let Some(time) = app.autosave.last_saved_ms {
        ui.small(format!("Last recovery copy: {}", age(time)));
    }
    if let Some(root) = &app.autosave.root {
        ui.small(root.display().to_string());
    }
    if let Some(error) = &app.autosave.error {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    if ui.button("Manage recovery documents…").clicked() {
        app.autosave.refresh();
        app.autosave.dialog_open = true;
    }
    ui.separator();
}

pub fn show_recovery(app: &mut crate::app::CadApp, ctx: &egui::Context) {
    if !app.autosave.dialog_open {
        return;
    }
    let mut open = true;
    let mut recover = None;
    let mut discard = None;
    // Centred; Esc closes it as its close button does (`crate::dock`).
    crate::dock::track(app, crate::dock::Slot::Recovery, "document_recovery");
    egui::Window::new("Document recovery")
        .id(egui::Id::new("document_recovery"))
        .open(&mut open).collapsible(false).resizable(true)
        .default_width(620.0).default_height(360.0)
        .pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center())
        .show(ctx, |ui| {
            ui.heading("Pick up where you left off");
            ui.label("Local recovery copies are waiting. Recover opens an unsaved copy; save it when you’re ready.");
            ui.add_space(12.0);
            egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
                if app.autosave.recoveries.is_empty() { ui.label("No recovery documents are waiting."); }
                for entry in &app.autosave.recoveries {
                    egui::Frame::group(ui.style()).inner_margin(12.0).show(ui, |ui| {
                        ui.set_min_width(560.0);
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.strong(entry.record.as_ref().map_or("Unreadable recovery", |r| &r.name));
                                if let Some(record) = &entry.record {
                                    ui.small(format!("Recovery copy · {}", age(record.written_ms)));
                                    ui.small(record.source.as_ref().map_or_else(|| "Unsaved design".into(), |p| p.display().to_string()));
                                }
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.button("Discard…").clicked() { app.autosave.discard = Some(entry.folder.clone()); }
                                let response = ui.add_enabled(entry.error.is_none(), egui::Button::new("Recover"));
                                crate::ui::mark(ui, ("recovery", "recover"), response.rect);
                                if response.clicked() { recover = Some(entry.folder.clone()); }
                            });
                        });
                        if let Some(error) = &entry.error { ui.colored_label(ui.visuals().error_fg_color, error); }
                        if app.autosave.discard.as_ref() == Some(&entry.folder) {
                            ui.separator();
                            ui.label("Permanently discard this recovery copy?");
                            ui.horizontal(|ui| {
                                if ui.button("Keep copy").clicked() { app.autosave.discard = None; }
                                if ui.button("Discard copy").clicked() { discard = Some(entry.folder.clone()); }
                            });
                        }
                    });
                    ui.add_space(8.0);
                }
            });
            if let Some(error) = &app.autosave.error { ui.colored_label(ui.visuals().error_fg_color, error); }
            ui.separator();
            if ui.button("Remind me later").clicked() { app.autosave.dialog_open = false; }
        });
    app.autosave.dialog_open &= open;
    if let Some(folder) = discard {
        app.autosave.discard = None;
        if let Err(e) = app.autosave.discard(&folder) {
            app.autosave.error = Some(e);
        }
    }
    if let Some(folder) = recover {
        crate::sketch_mode::suspend_move_preview(app);
        if app.sketch.drag.is_some() {
            app.autosave.error =
                Some("Finish the current sketch drag before recovering a document".into());
            return;
        }
        if let Some(dialog) = app.dialog.take() {
            dialog.cancel(app);
        }
        app.autosave
            .flush(&app.session.document, app.session.path.clone());
        match app.autosave.recover(&folder) {
            Ok(document) => {
                app.session.document = document;
                app.session.path = None;
                app.session.library.design = None;
                app.session.selection.clear();
                app.session.active_sketch = None;
                app.session.clipboard = None;
                app.sketch = Default::default();
                app.dialog = None;
                app.insert = None;
                app.session.regenerate();
                app.fit_view();
                app.status = "Recovered an unsaved copy — save it to keep your work".into();
                app.autosave.dialog_open = false;
            }
            Err(e) => app.autosave.error = Some(format!("Cannot recover document: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("deuteriumcad-recovery-test-{}", unique_id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn state(&self, document: &Document) -> Autosave {
            Autosave {
                root: Some(self.0.clone()),
                baseline: Some(document.def().clone()),
                ..Default::default()
            }
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn changed(document: &Document, name: &str) -> Document {
        let mut def = document.def().clone();
        def.name = name.into();
        Document::from_def(def)
    }

    #[test]
    fn clean_documents_do_not_create_recovery_files() {
        let root = Temp::new();
        let doc = Document::new("Untitled");
        let mut state = root.state(&doc);
        state.flush(&doc, None);
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 0);
    }

    #[test]
    fn restart_recovers_latest_copy_without_overwriting_original() {
        let root = Temp::new();
        let original = Document::new("Original");
        let source = root.0.join("original.cadt");
        cad_io::native::save_document(&source, &original).unwrap();
        let mut state = root.state(&original);
        let first = changed(&original, "First edit");
        state.flush(&first, Some(source.clone()));
        let latest = changed(&first, "Latest edit");
        state.flush(&latest, Some(source.clone()));
        assert!(state.error.is_none(), "{:?}", state.error);
        let mut another = root.state(&original);
        another.refresh();
        assert!(another.recoveries.is_empty(), "live instance was exposed");
        drop(state);
        another.refresh();
        assert_eq!(another.recoveries.len(), 1);
        let folder = another.recoveries[0].folder.clone();
        let recovered = another.recover(&folder).unwrap();
        assert_eq!(recovered.def(), latest.def());
        assert_eq!(
            cad_io::native::load_document(&source).unwrap().def(),
            original.def()
        );
        assert!(
            folder.join(MANIFEST).exists(),
            "recovery deleted before save"
        );
        another.saved(&recovered);
        assert!(!folder.exists());
    }

    #[test]
    fn failed_manual_save_keeps_recovery_successful_save_retires_it() {
        let root = Temp::new();
        let mut app = crate::app::CadApp::headless();
        app.autosave = root.state(&app.session.document);
        app.session.document = changed(&app.session.document, "Edited");
        app.autosave.flush(&app.session.document, None);
        let folder = app.autosave.slot.as_ref().unwrap().folder.clone();
        assert!(
            app.run(
                "document.save",
                serde_json::json!({"path": root.0.join("missing/failed.cadt")})
            )
            .is_err()
        );
        assert!(folder.join(MANIFEST).exists());
        app.run(
            "document.save",
            serde_json::json!({"path":root.0.join("saved.cadt")}),
        )
        .unwrap();
        assert!(!folder.exists());
    }

    #[test]
    fn switching_untitled_documents_retains_separate_recoveries() {
        let root = Temp::new();
        let mut app = crate::app::CadApp::headless();
        app.autosave = root.state(&app.session.document);
        app.session.document = changed(&app.session.document, "First");
        app.run("document.new", serde_json::json!({})).unwrap();
        app.session.document = changed(&app.session.document, "Second");
        app.autosave.flush(&app.session.document, None);
        drop(app);
        let mut state = root.state(&Document::new("Untitled"));
        state.refresh();
        assert_eq!(state.recoveries.len(), 2);
    }

    #[test]
    fn broken_record_does_not_hide_valid_recovery() {
        let root = Temp::new();
        let original = Document::new("Original");
        let mut state = root.state(&original);
        state.flush(&changed(&original, "Valid"), None);
        drop(state);
        let broken = root.0.join("session-broken");
        fs::create_dir(&broken).unwrap();
        fs::write(broken.join(MANIFEST), b"interrupted metadata").unwrap();
        let mut state = root.state(&original);
        state.refresh();
        assert_eq!(state.recoveries.len(), 2);
        assert_eq!(
            state
                .recoveries
                .iter()
                .filter(|r| r.error.is_some())
                .count(),
            1
        );
        state.discard(&broken).unwrap();
        assert_eq!(state.recoveries.len(), 1);
    }

    #[test]
    fn disabled_autosave_keeps_existing_recovery_and_writes_no_new_copy() {
        let root = Temp::new();
        let original = Document::new("Original");
        let mut state = root.state(&original);
        state.flush(&changed(&original, "Protected"), None);
        let folder = state.slot.as_ref().unwrap().folder.clone();
        state.settings.enabled = false;
        state.flush(&changed(&original, "Not autosaved"), None);
        assert_eq!(read_record(&folder).unwrap().name, "Protected");
        assert!(folder.exists());
    }

    #[test]
    fn unfinished_snapshot_does_not_replace_last_complete_copy() {
        let root = Temp::new();
        let original = Document::new("Original");
        let mut state = root.state(&original);
        state.flush(&changed(&original, "Complete"), None);
        let folder = state.slot.as_ref().unwrap().folder.clone();
        fs::write(folder.join("snapshot-unpublished.cadt"), b"partial write").unwrap();
        fs::write(folder.join("recovery.json.saving"), b"partial metadata").unwrap();
        drop(state);
        let mut state = root.state(&original);
        state.refresh();
        assert_eq!(state.recover(&folder).unwrap().def().name, "Complete");
    }

    #[test]
    fn closing_flushes_latest_edit_and_retains_it_for_next_launch() {
        let root = Temp::new();
        let mut app = crate::app::CadApp::headless();
        app.autosave = root.state(&app.session.document);
        app.session.document = changed(&app.session.document, "Edited before closing");
        eframe::App::on_exit(&mut app);
        drop(app);
        let mut next = root.state(&Document::new("Untitled"));
        next.refresh();
        assert_eq!(next.recoveries.len(), 1);
        let folder = next.recoveries[0].folder.clone();
        assert_eq!(
            next.recover(&folder).unwrap().def().name,
            "Edited before closing"
        );
    }

    #[test]
    fn undoing_to_saved_definition_retires_obsolete_recovery() {
        let root = Temp::new();
        let original = Document::new("Saved");
        let mut state = root.state(&original);
        state.flush(&changed(&original, "Edited"), None);
        let folder = state.slot.as_ref().unwrap().folder.clone();
        state.flush(&original, None);
        assert!(!folder.exists());
    }

    #[test]
    fn malformed_snapshot_path_cannot_escape_recovery_folder() {
        let root = Temp::new();
        let folder = root.0.join("session-invalid");
        fs::create_dir(&folder).unwrap();
        let record = Record {
            version: 1,
            name: "Invalid".into(),
            source: None,
            written_ms: now_ms(),
            snapshot: "../original.cadt".into(),
        };
        fs::write(folder.join(MANIFEST), serde_json::to_vec(&record).unwrap()).unwrap();
        assert!(read_record(&folder).is_err());
    }

    #[test]
    fn interval_writes_real_sketch_edits_and_recovery_is_an_unsaved_copy() {
        let root = Temp::new();
        let (mut h, mut app) = crate::headless::new_app(1.0);
        app.autosave = root.state(&app.session.document);
        app.run("sketch.create", serde_json::json!({"plane":"XY"}))
            .unwrap();
        app.run(
            "sketch.rectangle",
            serde_json::json!({"corner1":[0.0,0.0],"corner2":[40.0,20.0]}),
        )
        .unwrap();
        app.run("sketch.finish", serde_json::json!({})).unwrap();
        let expected = app.session.document.def().clone();
        app.autosave.last_attempt = Instant::now() - Duration::from_secs(61);
        h.app_frame(&mut app);
        app.autosave.finish(true);
        assert!(app.autosave.error.is_none(), "{:?}", app.autosave.error);
        let folder = app.autosave.slot.as_ref().unwrap().folder.clone();
        drop(app);
        let (mut h, mut app) = crate::headless::new_app(1.0);
        app.autosave = root.state(&app.session.document);
        app.autosave.refresh();
        app.autosave.dialog_open = true;
        h.settle(&mut app, 3);
        let at = crate::ui::marked(&h.ctx, ("recovery", "recover"))
            .unwrap()
            .center();
        h.app_frame_with(
            &mut app,
            vec![
                crate::headless::pointer_move(at.x, at.y),
                crate::headless::pointer_button(at.x, at.y, true),
            ],
        );
        h.app_frame_with(
            &mut app,
            vec![crate::headless::pointer_button(at.x, at.y, false)],
        );
        assert_eq!(app.session.document.def(), &expected);
        assert!(app.session.path.is_none());
        assert!(app.session.library.design.is_none());
        assert!(!app.autosave.dialog_open);
        assert!(folder.join(MANIFEST).exists());
    }

    #[test]
    fn closing_during_feature_preview_recovers_only_committed_work() {
        let root = Temp::new();
        let mut app = crate::app::CadApp::headless();
        app.autosave = root.state(&app.session.document);
        app.run("sketch.create", serde_json::json!({"plane":"XY"}))
            .unwrap();
        app.run(
            "sketch.rectangle",
            serde_json::json!({"corner1":[0.0,0.0],"corner2":[40.0,20.0]}),
        )
        .unwrap();
        app.run("sketch.finish", serde_json::json!({})).unwrap();
        let committed = app.session.document.def().clone();
        app.start_extrude();
        assert!(matches!(
            app.dialog,
            Some(crate::dialogs::Dialog::FeatureEdit { .. })
        ));
        eframe::App::on_exit(&mut app);
        drop(app);
        let mut next = root.state(&Document::new("Untitled"));
        next.refresh();
        let folder = next.recoveries[0].folder.clone();
        assert_eq!(next.recover(&folder).unwrap().def(), &committed);
    }

    #[test]
    fn preview_recovery() {
        let Some(dir) = crate::headless::output_dir() else {
            return;
        };
        let root = Temp::new();
        let original = Document::new("Untitled");
        for name in ["Motor mount", "Enclosure — revision B"] {
            let mut state = root.state(&original);
            state.flush(&changed(&original, name), None);
        }
        let (mut h, mut app) = crate::headless::new_app(1.0);
        app.autosave = root.state(&original);
        app.autosave.refresh();
        app.autosave.dialog_open = true;
        h.settle(&mut app, 12);
        h.app_frame(&mut app)
            .save_png(&dir.join("document-recovery.png"), 1);
        app.autosave.dialog_open = false;
        app.dialog = Some(crate::dialogs::Dialog::preferences(
            crate::dialogs::PrefsPage::General,
        ));
        h.settle(&mut app, 12);
        h.app_frame(&mut app)
            .save_png(&dir.join("autosave-settings.png"), 1);
    }
}

//! Application state and the per-frame update loop.

use crate::camera::{Camera, StandardView};
use crate::dialogs::{Dialog, Palette};
use crate::pick::{self, Hit};
use crate::render::{FrameData, LineVertex, MeshDraw, ObjectUniform, Renderer, ViewportCallback};
use crate::scene::Scene;
use crate::sketch_mode::SketchState;
use crate::visibility::OriginVisibility;
use cad_api::remote::RemoteServer;
use cad_api::{ApiError, Session, body_id_to_string, name_to_string};
use cad_doc::{BodyId, FeatureId, FeatureKind, PlaneRef};
use cad_geom::{Surface, TessTol};
use cad_math::{DVec2, DVec3, Frame};
use serde_json::{Value, json};
use std::path::PathBuf;

/// Shading of the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayMode {
    /// Shaded faces only.
    Shaded,
    /// Shaded faces, visible edges and the hidden ones faint.
    ShadedHiddenEdges,
    /// Shaded faces with their visible edges.
    ShadedEdges,
    /// Every edge, no faces.
    Wireframe,
    /// Edges, the hidden ones faint (the faces hide them).
    WireframeHiddenEdges,
    /// Visible edges only (the faces hide the others).
    WireframeVisibleEdges,
}

impl DisplayMode {
    /// The visual styles, in the menu's order, with their names.
    pub const ALL: [(DisplayMode, &'static str); 6] = [
        (DisplayMode::Shaded, "Shaded"),
        (DisplayMode::ShadedHiddenEdges, "Shaded with Hidden Edges"),
        (DisplayMode::ShadedEdges, "Shaded with Visible Edges Only"),
        (DisplayMode::Wireframe, "Wireframe"),
        (
            DisplayMode::WireframeHiddenEdges,
            "Wireframe with Hidden Edges",
        ),
        (
            DisplayMode::WireframeVisibleEdges,
            "Wireframe with Visible Edges Only",
        ),
    ];

    /// Are the faces shaded?
    pub fn shaded(self) -> bool {
        matches!(
            self,
            DisplayMode::Shaded | DisplayMode::ShadedHiddenEdges | DisplayMode::ShadedEdges
        )
    }

    /// Are edges drawn?
    pub fn edges(self) -> bool {
        self != DisplayMode::Shaded
    }

    /// Are hidden edges drawn (faintly)?
    pub fn hidden_edges(self) -> bool {
        matches!(
            self,
            DisplayMode::ShadedHiddenEdges | DisplayMode::WireframeHiddenEdges
        )
    }

    /// Do the faces hide edges without being drawn?
    pub fn depth_only_faces(self) -> bool {
        matches!(
            self,
            DisplayMode::WireframeHiddenEdges | DisplayMode::WireframeVisibleEdges
        )
    }
}

/// Why a plane is being picked in the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanePick {
    /// A new sketch goes on the picked plane.
    NewSketch,
    /// The plane of the new sketch an Insert SVG / DXF goes into.
    InsertDrawing,
    /// The pull direction (neutral plane) of the Draft in the open dialog:
    /// a plane or planar face.
    DraftPull,
    /// Redefine Sketch Plane: the sketch moves to the picked plane, with
    /// everything built on it (`feature.edit {plane}`).
    RedefineSketch(FeatureId),
}

/// A selectable plane in the viewport (origin planes, construction planes,
/// planar faces are picked separately).
#[derive(Clone, Debug)]
pub struct PlaneHandle {
    /// Reference.
    pub plane: PlaneRef,
    /// Frame.
    pub frame: Frame,
    /// Half size of the displayed square.
    pub half: f64,
    /// Label.
    pub label: String,
    /// Its light bulb is on: the viewport draws it. Hidden planes are drawn
    /// and picked only while the plane of a new sketch is being picked.
    pub visible: bool,
}

/// Meshes and images sent to the GPU with one frame.
#[derive(Default)]
pub(crate) struct Uploads {
    pub(crate) meshes: Vec<crate::render::MeshUpload>,
    pub(crate) images: Vec<crate::render::ImageUpload>,
}

/// The application.
pub struct CadApp {
    /// Modelling session.
    pub session: Session,
    /// Tessellated scene.
    pub scene: Scene,
    /// The bodies as they are before the feature whose dialog has an active
    /// selection field: clicks pick on them (`crate::selector`).
    pub pick_scene: Scene,
    /// The feature and session revision the pick scene was synced for.
    pub pick_scene_for: Option<(FeatureId, u64)>,
    /// Meshes of the pick scene sent to the GPU for its highlights.
    pub selector_meshes: std::collections::HashSet<u64>,
    /// The meshes and images this pass's frame sends to the GPU, and those
    /// of a pass egui discarded, sent again with the next frame
    /// ([`CadApp::end_pass`]).
    pub(crate) pass_uploads: Uploads,
    pub(crate) carried_uploads: Uploads,
    /// Shift and Ctrl at the last viewport click (for the dialogs).
    pub click_mods: (bool, bool),
    /// Picks a dialog's selection field took while Shift was held, applied
    /// when it comes up (`selector::shift`).
    pub shift_picks: crate::selector::shift::ShiftPicks,
    /// Camera.
    pub camera: Camera,
    /// Local command bridge for the MCP server.
    pub remote: Option<RemoteServer>,
    /// Sketch mode state.
    pub sketch: SketchState,
    /// Open dialog.
    pub dialog: Option<Dialog>,
    /// Command palette.
    pub palette: Palette,
    /// Settings saved with the current document.
    pub document_settings: crate::document_settings::Panel,
    /// What the cursor is over in the viewport.
    pub hover: Option<Hit>,
    /// Viewport rectangle in points.
    pub viewport_rect: egui::Rect,
    /// Rectangle of the navigation gizmo (with its arrows, home and menu
    /// buttons) in the viewport's top-right corner, in points, refreshed
    /// every frame; floating windows dock below it.
    pub view_gizmo_rect: egui::Rect,
    /// Navigation gizmo state: the home view and what is under the pointer.
    pub view_gizmo: crate::view_gizmo::ViewGizmoState,
    /// Rectangle of the navigation bar at the bottom of the viewport, in
    /// points, refreshed every frame.
    pub nav_bar_rect: egui::Rect,
    /// Modal tool of the navigation bar (Orbit, Pan, Zoom, Look At): while
    /// one is set, the left button navigates in the viewport.
    pub nav_tool: Option<crate::navbar::NavTool>,
    /// Orbit type (navigation bar Orbit ▾): Free Orbit turns about the
    /// screen axes, Constrained Orbit (default) keeps Z up.
    pub free_orbit: bool,
    /// Where a Zoom Window drag started (viewport pixels).
    pub zoom_window_from: Option<cad_math::DVec2>,
    /// The Measure tool, while it runs (`I`).
    pub measure: Option<crate::measure::MeasureState>,
    /// The marking menu, while it is open (right-click).
    pub marking: Option<crate::marking_menu::MarkingMenu>,
    /// A right-button press being watched for a marking menu gesture.
    pub gesture: Option<crate::marking_gesture::Gesture>,
    /// Display mode.
    pub display: DisplayMode,
    /// Show the grid.
    pub show_grid: bool,
    /// INSPECT > Display Mesh Face Groups: mesh bodies coloured by face
    /// group.
    pub show_face_groups: bool,
    /// Canvas and Decal images decoded for the view.
    pub images: crate::image_ui::ImageCache,
    /// INSPECT > Display Component Colors: a colour per component (a body
    /// outside any component is its own).
    pub component_colors: bool,
    /// Which origin planes and axes are shown (kept with the window layout).
    pub origin: OriginVisibility,
    /// Plane picking in progress.
    pub plane_pick: Option<PlanePick>,
    /// The sketch tool whose key started the plane pick of a new sketch: it
    /// starts once the sketch is made (L with no sketch asks for a
    /// plane, then draws lines).
    pub sketch_tool_after_pick: Option<crate::sketch_mode::SketchTool>,
    /// The sketch being edited when Redefine Sketch Plane started its pick:
    /// entered again when the pick completes or is cancelled.
    pub resume_sketch: Option<FeatureId>,
    /// Plane under the cursor while picking.
    pub hover_plane: Option<PlaneRef>,
    /// Status bar message.
    pub status: String,
    /// Screenshot requested to this path.
    pub screenshot: Option<PathBuf>,
    /// Exit after this many frames (smoke test).
    pub smoke: Option<u32>,
    /// Frames rendered.
    pub frame_count: u64,
    /// Session revision the scene was last synced to.
    pub synced_revision: u64,
    /// Messages panel open.
    pub show_messages: bool,
    /// Browser panel open.
    pub show_browser: bool,
    /// Properties panel allowed (it shows when something is selected or a
    /// sketch is active).
    pub show_properties: bool,
    /// The sketch palette shows in the side panel in sketch mode.
    pub show_palette: bool,
    /// Timeline shown.
    pub show_timeline: bool,
    /// The tab of the Design workspace ribbon.
    pub ribbon_tab: crate::ui::RibbonTab,
    /// The FORM environment, while it is open (Create Form).
    pub form: Option<crate::form::FormState>,
    /// A drag of form cage elements.
    pub form_drag: Option<crate::form::FormDrag>,
    /// FORM > Edit Form window.
    pub edit_form: Option<crate::form::EditForm>,
    /// Cached analysis results (colour maps, lines, section caps).
    pub analysis_cache: crate::analysis_view::Cache,
    /// The open analysis dialog.
    pub analysis_dialog: Option<crate::analysis_ui::AnalysisDialog>,
    /// The Render window (settings, the render on its way, the picture).
    pub render_window: Option<crate::render_ui::RenderWindow>,
    /// The simulation study window.
    pub sim_dialog: Option<crate::sim_ui::SimDialog>,
    /// Key of the uploaded simulation colour map.
    pub sim_uploaded: Option<u64>,
    /// The Physical Material / Appearance window.
    pub material_window: Option<crate::materials_ui::MaterialWindow>,
    /// SELECT in model mode: drag mode, priority and filters.
    pub model_select: crate::model_select::ModelSelect,
    /// The canvas manipulators of the open feature dialog.
    pub manipulator: crate::manipulator::Manipulators,
    /// UTILITIES > Scripts and Add-Ins, while open.
    pub script_window: Option<crate::script_ui::ScriptWindow>,
    /// INSPECT > Feature Statistics window open.
    pub show_feature_stats: bool,
    /// MODIFY > Configurations window.
    pub config_window: Option<crate::design_ui::ConfigWindow>,
    /// The sensors' values at a document revision.
    pub sensor_cache: Option<(u64, Vec<Value>)>,
    /// The feature whose Dependencies window is open.
    pub dependencies_of: Option<cad_doc::FeatureId>,
    /// ASSEMBLE > Motion Study, while it is open.
    pub motion_study: Option<crate::assemble_ui::MotionStudy>,
    /// Interference results on screen.
    pub interference: Option<serde_json::Value>,
    /// The tool-like windows on screen: where each stands and which one
    /// Esc closes (`crate::dock`).
    pub dock: crate::dock::Dock,
    /// Persisted UI theme and dock states.
    pub appearance: crate::appearance::Appearance,
    /// Temporarily hide chrome without changing its saved arrangement.
    pub focus_canvas: bool,
    /// Geometry outside the active sketch for snapping.
    pub ref_snap: crate::sketch_refsnap::RefCache,
    /// Frame time smoothing.
    pub frame_ms: f32,
    /// Whether the last pointer move already produced a pick.
    pub(crate) last_pick_pos: Option<egui::Pos2>,
    /// A sketch was active at the start of the previous frame.
    was_in_sketch: bool,
    /// Pending UI-only command requested through the bridge.
    pub pending_ui: Vec<(String, Value)>,
    /// May the application open native file dialogs (open, save, import,
    /// export, screenshot)? Off in tests and under the headless harness, so
    /// nothing that runs there can ever open a dialog on the user's
    /// machine; `main` switches it on ([`CadApp::with_native_dialogs`]).
    pub allow_native_dialogs: bool,
    /// The Data Panel: the library's hubs, projects, folders and designs.
    pub data_panel: crate::data_panel::DataPanel,
    /// The open Insert SVG / Insert DXF dialog.
    pub insert: Option<crate::insert_drawing::InsertDrawing>,
    /// The model point of the last click on a body.
    pub last_click_point: Option<cad_math::DVec3>,
    /// The keyboard shortcuts (the defaults with the user's changes).
    pub keymap: crate::keymap::Keymap,
    /// The Change Shortcut dialog, while open.
    pub shortcut_editor: Option<crate::keymap::ShortcutEditor>,
    pub autosave: crate::autosave::Autosave,
}

/// Gap in points between the viewport edge and the floating chrome inside it
/// (navigation gizmo, navigation bar, feature dialog).
pub const VIEWPORT_MARGIN: f32 = 8.0;

/// Status-bar hint shown in model mode when nothing else is going on.
pub const MODEL_HINT: &str =
    "Click to select · Shift+click adds · right-drag orbits · Space searches commands";

/// The application's colours.
pub mod colors {
    use egui::Color32;
    /// Default body colour.
    pub const BODY: [f32; 4] = [0.72, 0.76, 0.80, 1.0];
    /// Selection blue (opaque; the viewport lays it over faces as a tint,
    /// `appearance::Highlight`).
    pub const SELECTED: [f32; 4] = [0.20, 0.52, 1.0, 1.0];
    /// Pre-highlight light blue (opaque; see `SELECTED`).
    pub const HOVER: [f32; 4] = [0.42, 0.68, 1.0, 1.0];
    /// Viewport background (top of gradient).
    pub const BACKGROUND: [f32; 3] = [0.27, 0.30, 0.34];
    /// Sketch lines.
    pub const SKETCH: Color32 = Color32::from_rgb(235, 235, 240);
    /// Construction lines.
    pub const CONSTRUCTION: Color32 = Color32::from_rgb(190, 150, 70);
    /// Selected sketch geometry.
    pub const SKETCH_SELECTED: Color32 = Color32::from_rgb(90, 160, 255);
    /// Hovered sketch geometry.
    pub const SKETCH_HOVER: Color32 = Color32::from_rgb(160, 210, 255);
    /// Fully constrained geometry.
    pub const SKETCH_FIXED: Color32 = Color32::from_rgb(40, 40, 40);
    /// Dimensions.
    pub const DIMENSION: Color32 = Color32::from_rgb(120, 200, 140);
    /// Accent.
    pub const ACCENT: Color32 = Color32::from_rgb(70, 140, 255);
}

impl CadApp {
    /// Creates the application directly for headless tests.
    #[cfg(test)]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        open: Option<PathBuf>,
        port: Option<u16>,
        smoke: Option<u32>,
    ) -> Self {
        Self::initialize(
            &cc.egui_ctx,
            cc.wgpu_render_state.as_ref(),
            cc.storage,
            open,
            port,
            smoke,
        )
    }

    /// Initializes the workspace after the startup splash has been presented.
    pub fn initialize(
        ctx: &egui::Context,
        render_state: Option<&egui_wgpu::RenderState>,
        storage: Option<&dyn eframe::Storage>,
        open: Option<PathBuf>,
        port: Option<u16>,
        smoke: Option<u32>,
    ) -> Self {
        if let Some(rs) = render_state {
            let renderer = Renderer::new(&rs.device, rs.target_format);
            rs.renderer.write().callback_resources.insert(renderer);
        }
        apply_theme(ctx);
        let mut app = Self {
            session: Session::new(),
            scene: Scene::default(),
            pick_scene: Scene::default(),
            pick_scene_for: None,
            selector_meshes: Default::default(),
            pass_uploads: Uploads::default(),
            carried_uploads: Uploads::default(),
            click_mods: (false, false),
            shift_picks: Default::default(),
            camera: Camera::default(),
            remote: None,
            sketch: SketchState::default(),
            dialog: None,
            palette: Palette::default(),
            document_settings: Default::default(),
            hover: None,
            viewport_rect: egui::Rect::NOTHING,
            view_gizmo_rect: egui::Rect::NOTHING,
            view_gizmo: Default::default(),
            nav_bar_rect: egui::Rect::NOTHING,
            nav_tool: None,
            display: DisplayMode::ShadedEdges,
            show_grid: true,
            show_face_groups: true,
            images: Default::default(),
            component_colors: false,
            origin: OriginVisibility::default(),
            plane_pick: None,
            sketch_tool_after_pick: None,
            resume_sketch: None,
            measure: None,
            marking: None,
            gesture: None,
            hover_plane: None,
            status: String::new(),
            screenshot: None,
            smoke,
            frame_count: 0,
            synced_revision: u64::MAX,
            show_messages: false,
            show_browser: true,
            show_properties: true,
            show_palette: true,
            show_timeline: true,
            ribbon_tab: Default::default(),
            form: None,
            free_orbit: false,
            zoom_window_from: None,
            analysis_cache: Default::default(),
            analysis_dialog: None,
            material_window: None,
            sim_dialog: None,
            render_window: None,
            sim_uploaded: None,
            interference: None,
            appearance: Default::default(),
            focus_canvas: false,
            ref_snap: Default::default(),
            frame_ms: 0.0,
            last_pick_pos: None,
            was_in_sketch: false,
            pending_ui: Vec::new(),
            allow_native_dialogs: false,
            data_panel: Default::default(),
            insert: None,
            script_window: None,
            motion_study: None,
            form_drag: None,
            edit_form: None,
            show_feature_stats: false,
            config_window: None,
            sensor_cache: None,
            dependencies_of: None,
            dock: Default::default(),
            model_select: Default::default(),
            manipulator: Default::default(),
            last_click_point: None,
            keymap: Default::default(),
            shortcut_editor: None,
            autosave: Default::default(),
        };
        // Panels and sketch preferences of the last run (window positions and
        // panel widths come back with egui's memory).
        if let Some(storage) = storage
            && let Some(layout) = crate::ui_layout::UiLayout::load(storage)
        {
            layout.apply(&mut app);
        }
        app.appearance.theme.apply(ctx);
        // The library hubs of the last run (Edit > Preferences > Library).
        if let Some(storage) = storage
            && let Some(library) = crate::ui_layout::LibrarySettings::load(storage)
        {
            library.apply(&mut app);
        }
        app.session.tess = TessTol {
            chord: 0.01,
            angle: 10f64.to_radians(),
            max_len: 0.0,
        };
        if let Some(port) = port {
            match RemoteServer::start(port).or_else(|_| RemoteServer::start(0)) {
                Ok(s) => {
                    app.status = format!("MCP bridge listening on {}", s.addr());
                    app.remote = Some(s);
                }
                Err(e) => app.status = format!("MCP bridge unavailable: {e}"),
            }
        }
        if let Some(path) = open {
            app.open_path(&path);
        } else {
            app.session.regenerate();
        }
        app.sync_scene();
        app.fit_view();
        app
    }

    /// An application without a window or GPU, for tests (keep in sync with
    /// the struct literal in [`CadApp::initialize`]).
    #[cfg(test)]
    pub fn headless() -> Self {
        let mut app = Self {
            session: Session::new(),
            scene: Scene::default(),
            pick_scene: Scene::default(),
            pick_scene_for: None,
            selector_meshes: Default::default(),
            pass_uploads: Uploads::default(),
            carried_uploads: Uploads::default(),
            click_mods: (false, false),
            shift_picks: Default::default(),
            camera: Camera::default(),
            remote: None,
            sketch: SketchState::default(),
            dialog: None,
            palette: Palette::default(),
            document_settings: Default::default(),
            hover: None,
            viewport_rect: egui::Rect::NOTHING,
            display: DisplayMode::ShadedEdges,
            show_grid: true,
            show_face_groups: true,
            images: Default::default(),
            component_colors: false,
            origin: OriginVisibility::default(),
            plane_pick: None,
            sketch_tool_after_pick: None,
            resume_sketch: None,
            measure: None,
            marking: None,
            gesture: None,
            hover_plane: None,
            status: String::new(),
            screenshot: None,
            smoke: None,
            frame_count: 0,
            synced_revision: u64::MAX,
            show_messages: false,
            show_browser: true,
            show_properties: true,
            show_palette: true,
            show_timeline: true,
            ribbon_tab: Default::default(),
            form: None,
            free_orbit: false,
            zoom_window_from: None,
            analysis_cache: Default::default(),
            analysis_dialog: None,
            material_window: None,
            sim_dialog: None,
            render_window: None,
            sim_uploaded: None,
            interference: None,
            appearance: Default::default(),
            focus_canvas: false,
            ref_snap: Default::default(),
            frame_ms: 0.0,
            last_pick_pos: None,
            pending_ui: Vec::new(),
            view_gizmo_rect: egui::Rect::NOTHING,
            view_gizmo: Default::default(),
            nav_bar_rect: egui::Rect::NOTHING,
            nav_tool: None,
            was_in_sketch: false,
            allow_native_dialogs: false,
            data_panel: Default::default(),
            insert: None,
            script_window: None,
            motion_study: None,
            form_drag: None,
            edit_form: None,
            show_feature_stats: false,
            config_window: None,
            sensor_cache: None,
            dependencies_of: None,
            dock: Default::default(),
            model_select: Default::default(),
            manipulator: Default::default(),
            last_click_point: None,
            keymap: Default::default(),
            shortcut_editor: None,
            autosave: Default::default(),
        };
        app.session.regenerate();
        app
    }

    /// The application with native file dialogs allowed: what `main` runs.
    /// (Every other way of building one has them off.)
    pub fn with_native_dialogs(mut self) -> Self {
        self.allow_native_dialogs = true;
        self
    }

    pub fn with_local_recovery(mut self, storage: Option<&dyn eframe::Storage>) -> Self {
        self.autosave = crate::autosave::Autosave::local(storage, &self.session.document);
        self
    }

    /// Gives the session a hub at `dir` (created when missing) when it has
    /// none, so the Data Panel is never empty: what `main` does with the
    /// default library folder ([`crate::data_panel::default_library_dir`]).
    pub fn with_default_library(mut self, dir: Option<PathBuf>) -> Self {
        if self.session.library.hubs().is_empty()
            && let Some(dir) = dir
        {
            let _ = self.run(
                "library.add_hub",
                json!({"name": crate::data_panel::DEFAULT_HUB, "path": dir.display().to_string(), "create": true}),
            );
            self.data_panel.mark_stale();
        }
        self
    }

    /// May a native dialog open for `what`? If not, says so in the status
    /// bar and the message log, and the caller does nothing.
    pub(crate) fn native_dialog_allowed(&mut self, what: &str) -> bool {
        if !self.allow_native_dialogs {
            let msg = format!("{what}: file dialogs are off in this session");
            self.session.log(msg.clone());
            self.status = msg;
        }
        self.allow_native_dialogs
    }

    /// Opens a document or imports geometry from a path.
    pub fn open_path(&mut self, path: &std::path::Path) {
        let p = path.display().to_string();
        let r = match cad_io::FileFormat::from_path(path) {
            Some(cad_io::FileFormat::Native) => self.run("document.open", json!({"path": p})),
            Some(
                cad_io::FileFormat::Step
                | cad_io::FileFormat::Stl
                | cad_io::FileFormat::Obj
                | cad_io::FileFormat::ThreeMf,
            ) => self.run("io.import", json!({"path": p})),
            _ => Err(ApiError::Failed(format!("unknown file type: {p}"))),
        };
        if r.is_ok() {
            self.fit_view();
        }
    }

    /// Runs a command, handling UI-only ones here.
    pub fn run(&mut self, name: &str, args: Value) -> Result<Value, ApiError> {
        // A Move/Copy preview is not part of the document: it steps aside
        // for every command and comes back on the next frame when the
        // command left the document alone.
        crate::sketch_mode::suspend_move_preview(self);
        if name == "document.capture_direct"
            || (name == "document.modeling_mode" && args.get("mode").is_some())
        {
            Dialog::commit_open(self);
        }
        let promotes_open_design = name == "library.promote"
            && self.session.library.design.as_ref().is_some_and(|design| {
                !design.out_of_date()
                    && args
                        .get("hub")
                        .and_then(Value::as_str)
                        .is_none_or(|hub| hub == design.hub)
                    && args
                        .get("path")
                        .and_then(Value::as_str)
                        .is_none_or(|path| path == design.path.to_string())
            });
        let changes_document = matches!(name, "document.new" | "document.open" | "library.open")
            || promotes_open_design;
        if changes_document && let Some(dialog) = self.dialog.take() {
            // A document switch abandons the unfinished feature, rather than
            // recording its temporary preview as a recovery document.
            dialog.cancel(self);
        }
        if changes_document && self.sketch.drag.is_none() {
            self.autosave
                .flush(&self.session.document, self.session.path.clone());
        }
        let r = match name {
            "view.fit" => {
                self.fit_view();
                Ok(json!({"ok": true}))
            }
            "view.orient" => {
                let v = args
                    .get("view")
                    .and_then(Value::as_str)
                    .unwrap_or("iso")
                    .to_ascii_lowercase();
                match v.as_str() {
                    "iso" => self.camera.set_standard_view(StandardView::Iso),
                    "home" => crate::view_gizmo::go_home(self, false),
                    "top" => self.camera.set_standard_view(StandardView::Top),
                    "bottom" => self.camera.set_standard_view(StandardView::Bottom),
                    "front" => self.camera.set_standard_view(StandardView::Front),
                    "back" => self.camera.set_standard_view(StandardView::Back),
                    "right" => self.camera.set_standard_view(StandardView::Right),
                    "left" => self.camera.set_standard_view(StandardView::Left),
                    "sketch" => self.look_at_sketch(),
                    other => return Err(ApiError::InvalidParam(format!("unknown view '{other}'"))),
                }
                Ok(json!({"ok": true}))
            }
            "view.display" => {
                let m = args
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("edges")
                    .to_ascii_lowercase();
                self.display = match m.as_str() {
                    "shaded" => DisplayMode::Shaded,
                    "edges" | "shaded_edges" | "shaded with edges" => DisplayMode::ShadedEdges,
                    "wireframe" | "wire" => DisplayMode::Wireframe,
                    "shaded_hidden_edges" | "shaded with hidden edges" => {
                        DisplayMode::ShadedHiddenEdges
                    }
                    "wireframe_hidden_edges" | "wireframe with hidden edges" => {
                        DisplayMode::WireframeHiddenEdges
                    }
                    "wireframe_visible_edges" | "wireframe with visible edges only" => {
                        DisplayMode::WireframeVisibleEdges
                    }
                    other => {
                        return Err(ApiError::InvalidParam(format!(
                            "unknown display mode '{other}'"
                        )));
                    }
                };
                Ok(json!({"ok": true}))
            }
            "view.screenshot" => {
                let p = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| ApiError::InvalidParam("missing 'path'".into()))?;
                // Capture the view where it is heading, not halfway there.
                self.camera.finish_transition();
                self.screenshot = Some(PathBuf::from(p));
                Ok(json!({"path": p, "pending": true}))
            }
            "app.parameters" => {
                self.dialog = Some(Dialog::parameters(&self.session));
                Ok(json!({"ok": true}))
            }
            "app.quit" => {
                self.pending_ui.push(("quit".into(), Value::Null));
                Ok(json!({"ok": true}))
            }
            // FORM display settings belong to the application's FORM
            // environment (agents over the bridge set them too).
            "form.display_mode" | "form.performance" => crate::form::run_setting(self, name, &args),
            _ => {
                let deferred = self.session.defer_direct_capture;
                self.session.defer_direct_capture = true;
                let depth = self.session.document.undo_depth();
                let result = cad_api::execute(&mut self.session, name, &args);
                self.session.defer_direct_capture = deferred;
                if name == "document.capture_direct"
                    && result.as_ref().is_ok_and(|v| v["captured"] == true)
                {
                    self.session.document.collapse_undo(depth.saturating_sub(1));
                }
                result
            }
        };
        match &r {
            Ok(value) => {
                if matches!(
                    name,
                    "document.set_settings" | "document.undo" | "document.redo"
                ) && let Some(Dialog::Parameters { stale, .. }) = &mut self.dialog
                {
                    *stale = true;
                }
                if changes_document && (name != "library.promote" || value["reopened"] == true) {
                    self.autosave.changed_document(&self.session.document);
                } else if matches!(
                    name,
                    "document.save" | "library.save" | "library.save_as" | "library.save_as_latest"
                ) {
                    self.autosave.saved(&self.session.document);
                }
                if let Some(spec) = cad_api::find_command(name) {
                    self.status = spec.title.to_string();
                }
                // Starting over or leaving a sketch: show the model-mode hint.
                if matches!(name, "document.new" | "sketch.finish") {
                    self.reset_status();
                }
            }
            Err(e) => {
                self.status = status_for_error(name, e);
                self.session.log(format!("{name}: {e}"));
            }
        }
        r
    }

    /// Puts the idle hint for the current mode in the status bar: the active
    /// sketch tool's hint, or the model-mode hint.
    pub fn reset_status(&mut self) {
        self.status = if self.session.active_sketch.is_some() {
            self.sketch.tool.hint()
        } else {
            MODEL_HINT
        }
        .to_string();
    }

    /// Re-tessellates changed bodies.
    pub fn sync_scene(&mut self) {
        if self.synced_revision == self.session.revision
            && !self.scene.bodies.is_empty()
            && !self.scene.busy()
        {
            return;
        }
        let tess = self.session.tess;
        self.scene.sync(self.session.document.bodies(), &tess);
        self.synced_revision = self.session.revision;
    }

    /// Frames the model (at once; the navigation gizmo and the navigation bar
    /// animate it, see [`crate::view_gizmo::fit`]).
    pub fn fit_view(&mut self) {
        let (min, max) = self.fit_box();
        self.camera.fit(min, max);
    }

    /// The box Fit frames: the model, else the active sketch, else 100 mm
    /// around the origin. An empty model box is returned as it is, and
    /// framing it leaves the camera alone.
    pub fn fit_box(&mut self) -> (DVec3, DVec3) {
        self.sync_scene();
        let fallback = (DVec3::splat(-50.0), DVec3::splat(50.0));
        if let Some(bb) = self.scene.bbox() {
            return (bb.min, bb.max);
        }
        let Some(s) = self.session.active_sketch else {
            return fallback;
        };
        let bb = self
            .session
            .document
            .sketch(s)
            .map(|sk| sk.sketch.bbox())
            .ok();
        if let (Some(bb), Some(frame)) = (bb, self.session.document.plane_of(s))
            && !bb.is_empty()
        {
            let corners = [
                frame.uv_to_world(bb.min),
                frame.uv_to_world(bb.max),
                frame.uv_to_world(DVec2::new(bb.min.x, bb.max.y)),
                frame.uv_to_world(DVec2::new(bb.max.x, bb.min.y)),
            ];
            let b3 = cad_math::Aabb3::from_points(corners);
            (b3.min, b3.max)
        } else {
            fallback
        }
    }

    /// Looks straight at the active sketch plane.
    pub fn look_at_sketch(&mut self) {
        if let Some(s) = self.session.active_sketch
            && let Some(frame) = self.session.document.plane_of(s)
        {
            self.camera.look_at_plane(frame.origin, frame.x, frame.z);
        }
    }

    /// Every plane of the viewport: the origin planes and the construction
    /// planes, each with its light bulb.
    pub fn plane_handles(&self) -> Vec<PlaneHandle> {
        let size = self.plane_display_size();
        let mut out: Vec<PlaneHandle> = [PlaneRef::XY, PlaneRef::YZ, PlaneRef::ZX]
            .into_iter()
            .enumerate()
            .map(|(i, plane)| PlaneHandle {
                plane,
                frame: cad_doc::regen::world_plane(i),
                half: size,
                label: crate::visibility::ORIGIN_PLANES[i].into(),
                visible: self.origin.planes[i],
            })
            .collect();
        for f in self.session.document.features() {
            if let FeatureKind::Plane(_) = f.kind
                && let Some(frame) = self.session.document.plane_of(f.id)
            {
                out.push(PlaneHandle {
                    plane: PlaneRef::Plane(f.id),
                    frame,
                    half: size,
                    label: f.name.clone(),
                    visible: !self.session.document.is_feature_hidden(f.id),
                });
            }
        }
        out
    }

    /// The planes the viewport draws and lets the user pick: those whose
    /// light bulb is on. While the plane of a new sketch is being picked,
    /// every plane is listed, hidden ones included.
    pub fn visible_plane_handles(&self) -> Vec<PlaneHandle> {
        let all = self.plane_pick == Some(PlanePick::NewSketch);
        let mut handles = self.plane_handles();
        handles.retain(|h| all || h.visible);
        handles
    }

    /// Half size of displayed origin planes, from the model size.
    pub fn plane_display_size(&self) -> f64 {
        match self.scene.bbox() {
            Some(bb) if !bb.is_empty() => (bb.diagonal() * 0.35).max(10.0),
            _ => 25.0,
        }
    }

    /// Finds the plane under a pixel.
    pub fn pick_plane(&self, px: DVec2) -> Option<(PlaneRef, f64)> {
        let ray = self.camera.ray(px);
        let mut best: Option<(PlaneRef, f64)> = None;
        for h in self.visible_plane_handles() {
            let Some(p) = pick::ray_plane(&ray, h.frame.origin, h.frame.z) else {
                continue;
            };
            let uv = h.frame.world_to_uv(p);
            if uv.x.abs() <= h.half && uv.y.abs() <= h.half {
                let t = (p - ray.origin).dot(ray.dir);
                if t > 0.0 && best.as_ref().is_none_or(|b| t < b.1) {
                    best = Some((h.plane, t));
                }
            }
        }
        // Planar faces.
        if let Some(hit) = pick::pick(
            &self.scene,
            &self.camera,
            px,
            &|b| self.session.document.is_body_hidden(b),
            0.0,
        ) && let Some(fid) = hit.face
            && let Some(body) = self.session.document.body(hit.body)
            && let Some(face) = body.faces.get(fid)
            && let Surface::Plane(_) = &face.surface
            && best.as_ref().is_none_or(|b| hit.t < b.1)
        {
            let hint = (hit.point, body.face_normal_at(fid, cad_math::Vec2::ZERO));
            best = Some((
                PlaneRef::Face {
                    body: cad_doc::BodyRef(hit.body),
                    name: face.name,
                    hint: Some(hint),
                },
                hit.t,
            ));
        }
        best
    }

    /// Converts a plane reference to the command-layer string form.
    pub fn plane_arg(p: &PlaneRef) -> Value {
        match p {
            PlaneRef::XY => json!("XY"),
            PlaneRef::YZ => json!("YZ"),
            PlaneRef::ZX => json!("ZX"),
            PlaneRef::Plane(f) => json!(f.0),
            PlaneRef::Face { body, name, .. } => json!(format!(
                "{}/{}",
                body_id_to_string(body.0),
                name_to_string(*name)
            )),
        }
    }

    /// Starts plane picking (or applies the selected face immediately).
    pub fn begin_plane_pick(&mut self, purpose: PlanePick) {
        if purpose != PlanePick::NewSketch {
            self.sketch_tool_after_pick = None;
        }
        if !matches!(purpose, PlanePick::RedefineSketch(_)) {
            self.resume_sketch = None;
        }
        if let Some(f) = self.session.selection.faces.first().copied() {
            let plane = PlaneRef::Face {
                body: cad_doc::BodyRef(f.body),
                name: f.name,
                hint: None,
            };
            self.finish_plane_pick(purpose, plane);
            return;
        }
        self.plane_pick = Some(purpose);
        self.status = match (self.sketch_tool_after_pick, purpose) {
            (Some(t), PlanePick::NewSketch) => {
                format!("{}: select a plane or planar face for the sketch", t.name())
            }
            (_, PlanePick::RedefineSketch(id)) => {
                let name = self
                    .session
                    .document
                    .feature(id)
                    .map(|f| f.name.clone())
                    .unwrap_or_default();
                format!("Redefine Sketch Plane: select the new plane or planar face for {name}")
            }
            _ => "Select a plane or planar face".into(),
        };
    }

    /// Redefine Sketch Plane for sketch `id` (the browser's and the
    /// timeline's right-click entry). Chosen while a sketch is being edited,
    /// the pick happens outside it and that sketch is entered again when the
    /// pick completes or is cancelled.
    pub fn begin_redefine_sketch_plane(&mut self, id: FeatureId) {
        self.resume_sketch = self.session.active_sketch;
        if self.resume_sketch.is_some() {
            let _ = self.run("sketch.finish", json!({}));
        }
        self.session.selection.faces.clear();
        self.begin_plane_pick(PlanePick::RedefineSketch(id));
    }

    /// Enters again the sketch a Redefine Sketch Plane pick left; returns
    /// whether it did.
    fn resume_sketch_after_pick(&mut self) -> bool {
        if let Some(sk) = self.resume_sketch.take()
            && self.session.document.feature(sk).is_some()
            && self.run("sketch.activate", json!({"id": sk.0})).is_ok()
        {
            self.enter_sketch_view();
            return true;
        }
        false
    }

    /// A sketch tool's key with no sketch active: pick a plane for a new
    /// sketch, then start the tool in it.
    pub fn begin_sketch_with(&mut self, tool: crate::sketch_mode::SketchTool) {
        self.sketch_tool_after_pick = Some(tool);
        self.begin_plane_pick(PlanePick::NewSketch);
    }

    /// Completes plane picking.
    pub fn finish_plane_pick(&mut self, purpose: PlanePick, plane: PlaneRef) {
        // A pick that starts another feature confirms an open feature
        // dialog first; Draft's pull direction belongs to the open dialog.
        if !matches!(purpose, PlanePick::DraftPull) {
            Dialog::commit_open(self);
        }
        self.plane_pick = None;
        self.hover_plane = None;
        let arg = Self::plane_arg(&plane);
        match purpose {
            PlanePick::NewSketch => {
                let tool = self.sketch_tool_after_pick.take();
                if self.run("sketch.create", json!({"plane": arg})).is_ok() {
                    self.enter_sketch_view();
                    if let Some(t) = tool {
                        self.sketch.activate(t);
                    }
                }
            }
            PlanePick::InsertDrawing => crate::insert_drawing::plane_picked(self, plane),
            PlanePick::RedefineSketch(id) => {
                let name = self
                    .session
                    .document
                    .feature(id)
                    .map(|f| f.name.clone())
                    .unwrap_or_default();
                // The command refuses a plane the sketch cannot stand on (a
                // face of a body made later in the timeline, or from this
                // very sketch) and says why; nothing changes then.
                let done = self.run(
                    "feature.edit",
                    json!({"id": id.0, "changes": {"plane": arg}}),
                );
                let status = match done {
                    Ok(_) => format!("{name} is on the new plane"),
                    Err(e) => format!(
                        "Redefine Sketch Plane: {}",
                        crate::wording::for_user(&e.to_string())
                    ),
                };
                // Picked from inside the sketch: back into it, where the
                // sketch's status line shows the outcome for a while.
                if self.resume_sketch_after_pick() {
                    self.sketch.say(status.clone());
                }
                self.status = status;
            }
            PlanePick::DraftPull => {
                let Some(Dialog::FeatureEdit { id, fields, .. }) = &mut self.dialog else {
                    return;
                };
                let id = *id;
                // A face as {"face": "body/name"}; the origin planes and
                // construction planes as they are.
                let neutral = match &plane {
                    PlaneRef::Face { .. } => json!({ "face": arg }),
                    _ => arg,
                };
                let label = crate::dialogs::pull_label(&plane);
                for f in fields.iter_mut() {
                    if f.key == "neutral" {
                        f.value = label.clone();
                    }
                }
                match self.run(
                    "feature.edit",
                    json!({"id": id.0, "changes": {"neutral": neutral}}),
                ) {
                    Ok(_) => self.status = format!("Draft: pull direction {label}"),
                    Err(e) => {
                        self.status = format!("Draft: {}", crate::wording::for_user(&e.to_string()))
                    }
                }
            }
        }
    }

    /// Enters sketch mode visuals for the active sketch.
    pub fn enter_sketch_view(&mut self) {
        // Palette options and remembered tool modes carry over.
        self.sketch.reset();
        self.look_at_sketch();
        self.plane_pick = None;
        self.resume_sketch = None;
    }

    /// Selected feature when exactly one is selected.
    pub fn selected_feature(&self) -> Option<FeatureId> {
        match self.session.selection.features.as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }

    pub(crate) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // Cut, copy and paste: the platform reports Ctrl+X/C/V as events of
        // their own, not as key presses (see `sketch_mode::clipboard`).
        // The Insert SVG / DXF dialog has the keyboard while it is open.
        if crate::insert_drawing::shortcuts(self, ctx) {
            return;
        }
        if crate::sketch_mode::clipboard::shortcuts(self, ctx) {
            return;
        }
        if ctx.egui_wants_keyboard_input() || self.shortcut_editor.is_some() {
            return;
        }
        // The fixed keys: Space, Esc, Delete.
        let (space, esc, del) = ctx.input(|i| {
            let plain = !i.modifiers.command && !i.modifiers.alt;
            (
                plain && crate::sketch_mode::key_down(i, egui::Key::Space),
                crate::sketch_mode::key_down(i, egui::Key::Escape),
                plain && (i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)),
            )
        });
        if space && !self.palette.open {
            self.palette.open_at(&self.session);
            return;
        }
        if esc {
            // Esc on an open menu (ribbon dropdown, Grid and Snaps, context
            // menu) only closes it; egui does that itself.
            if !egui::Popup::is_any_open(ctx) {
                self.escape();
            }
            return;
        }
        if del {
            // A tool dialog shows its fields, not the selection: Del does not
            // delete what is hidden behind it.
            if self.session.active_sketch.is_none()
                && matches!(
                    self.dialog,
                    Some(Dialog::Pending(_) | Dialog::FeatureEdit { .. })
                )
            {
                self.status =
                    "Delete: OK or Cancel the dialog first (a field's × clears it)".into();
                return;
            }
            self.delete_selection();
            return;
        }
        // Everything else goes through the keymap (`crate::keymap`), which
        // the user changes from a tool's right-click menu.
        self.run_shortcut(ctx);
    }

    /// Escape: cancels tools, dialogs, picking, selection.
    pub fn escape(&mut self) {
        if crate::manipulator::cancel(self) {
            // A handle being dragged goes back first; the dialog stays.
        } else if crate::model_select::cancel(self) {
            // A window, lasso or paint being dragged is given up first.
        } else if self.palette.open {
            self.palette.open = false;
        } else if crate::insert_drawing::escape(self) {
            // The Insert SVG / DXF dialog: a drag, a pick, then the dialog.
        } else if crate::marking_menu::close(self) {
            // Esc closes the marking menu first.
        } else if crate::navbar::end(self) {
            // A navigation-bar tool (Orbit, Pan, Zoom, Look At) ends first.
        } else if crate::sim_ui::fields::escape(self) {
            // A study window's field stops taking clicks; the window stays.
        } else if let esc @ (crate::dock::Esc::Closed | crate::dock::Esc::Tool) =
            crate::dock::escape(self)
        {
            // The window opened last closes, as its Cancel does
            // (`crate::dock`); a sketch dialog's Esc goes to its tool.
            if esc == crate::dock::Esc::Tool {
                self.escape_tool();
            }
        } else if let Some(d) = self.analysis_dialog.take() {
            // Esc cancels an analysis dialog.
            crate::analysis_ui::cancel(self, &d);
        } else if self.interference.take().is_some() {
            // Esc closes the Interference results.
        } else if self.measure.is_some() {
            // Esc ends Measure first, leaving the tool under it alone.
            self.measure = None;
            self.reset_status();
        } else if self.plane_pick == Some(PlanePick::DraftPull) {
            // Esc ends the pull-direction pick first, the dialog stays.
            self.plane_pick = None;
            self.hover_plane = None;
            self.reset_status();
        } else if self.dialog.is_some() {
            let d = self.dialog.take();
            if let Some(d) = d {
                d.cancel(self);
            }
        } else {
            self.escape_tool();
        }
    }

    /// Esc past the windows: a plane pick ends, then the sketch tool, the
    /// FORM picks, and last the selection is cleared.
    fn escape_tool(&mut self) {
        if self.plane_pick.is_some() {
            self.plane_pick = None;
            self.sketch_tool_after_pick = None;
            self.hover_plane = None;
            self.reset_status();
            // A Redefine Sketch Plane started inside a sketch goes back to it.
            let _ = self.resume_sketch_after_pick();
        } else if self.session.active_sketch.is_some() {
            use crate::sketch_mode::SketchTool;
            // Esc first closes the dimension box. In a drawing tool
            // it then drops the shape in progress and ends the tool at once,
            // keeping what the tool made (2.1, MECH-02); in the other tools
            // the first Esc cancels the pick in progress and the next one
            // leaves the tool. With no tool the selection is cleared. (A
            // circle waiting for its second break point is broken at the
            // opposite point, and a pattern dialog closes with its tool.)
            if crate::sketch_mode::escape_hook(self) || self.sketch.dim_edit.take().is_some() {
            } else if self.sketch.tool.is_create() {
                self.sketch.set_tool(SketchTool::Select);
            } else if self.sketch.cancel_entity() {
            } else if self.sketch.tool != SketchTool::Select {
                self.sketch.set_tool(SketchTool::Select);
            } else {
                self.session.selection.clear();
                self.session.revision += 1;
            }
        } else if self.edit_form.take().is_some() {
            // Esc closes the Edit Form window.
        } else if crate::form::escape(self) {
            // FORM: a drag in progress goes back, then the cage picks go.
        } else {
            self.session.selection.clear();
            self.session.revision += 1;
        }
    }

    /// Deletes selected sketch entities, bodies or features.
    /// Orbits the view by pixel deltas with the chosen orbit type.
    pub fn orbit_view(&mut self, d: cad_math::DVec2) {
        if self.free_orbit {
            self.camera.orbit_free(d);
        } else {
            self.camera.orbit(d);
        }
    }

    /// The colour index Display Component Colors gives each body: its
    /// component's, a body outside components its own (after the
    /// components' colours). Found for every body at once, for a frame (an
    /// assembly has hundreds of bodies and components).
    pub fn component_color_keys(&self) -> std::collections::HashMap<cad_doc::BodyId, u32> {
        let doc = &self.session.document;
        let position: std::collections::HashMap<u32, u32> = doc
            .components()
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id, i as u32))
            .collect();
        let owner = doc.component_map();
        let n = doc.components().len();
        doc.bodies()
            .keys()
            .enumerate()
            .map(|(i, b)| {
                let k = owner
                    .get(b)
                    .and_then(|c| position.get(c))
                    .copied()
                    .unwrap_or((n + i) as u32);
                (*b, k)
            })
            .collect()
    }

    /// The Feature Statistics of the document (`inspect.feature_stats`).
    pub fn session_stats(&mut self) -> Result<Value, cad_api::ApiError> {
        cad_api::execute(&mut self.session, "inspect.feature_stats", &json!({}))
    }

    /// Invert Selection: the bodies that were not selected become the
    /// selection.
    pub fn invert_body_selection(&mut self) {
        if let Err(e) = self.run("select.invert", json!({})) {
            self.status = format!(
                "Invert Selection: {}",
                crate::wording::for_user(&e.to_string())
            );
        }
    }

    /// The Delete key (and Edit > Delete selection, the right-click Delete):
    /// `edit.delete`, which decides by the selection — sketch geometry in a
    /// sketch, Remove for bodies, the faces of a surface (any face on the
    /// SURFACE tab) without healing, features with what depends on them
    /// once the user agrees (the confirmation), never a solid's face on the
    /// SOLID tab or an edge (the status bar says why).
    pub fn delete_selection(&mut self) {
        if self.session.active_sketch.is_some() {
            if !self.session.selection.sketch_entities.is_empty()
                || !self.session.selection.sketch_constraints.is_empty()
                || !self.session.selected_texts().is_empty()
            {
                let _ = self.run("edit.delete", self.sketch_delete_args());
            }
            return;
        }
        let surface = self.ribbon_tab == crate::ui::RibbonTab::Surface;
        match self.run("edit.delete", json!({"surface": surface})) {
            Ok(v) => self.say_deleted(&v),
            Err(cad_api::ApiError::State(message)) if message.contains("'dependents'") => {
                // Ask before deleting what depends on the features.
                let question = message
                    .split(": pass")
                    .next()
                    .unwrap_or(&message)
                    .to_string();
                self.status = format!("Delete: {question}");
                self.dialog = Some(Dialog::ConfirmDelete {
                    message: format!("{question}. Delete them too?"),
                    surface,
                });
            }
            Err(_) => {}
        }
    }

    /// The confirmation of a Delete with dependents: everything goes, one
    /// undo step.
    pub fn delete_confirmed(&mut self, surface: bool) {
        if let Ok(v) = self.run(
            "edit.delete",
            json!({"surface": surface, "dependents": true}),
        ) {
            self.say_deleted(&v);
        }
    }

    fn say_deleted(&mut self, v: &Value) {
        let n = |k: &str| v[k].as_array().map_or(0, Vec::len);
        let (features, bodies, faces) = (n("features"), n("bodies"), n("face_features"));
        let mut parts = Vec::new();
        if features > 0 {
            parts.push(format!(
                "{features} feature{}",
                if features == 1 { "" } else { "s" }
            ));
        }
        if bodies > 0 {
            parts.push(format!(
                "removed {bodies} bod{}",
                if bodies == 1 { "y" } else { "ies" }
            ));
        }
        if faces > 0 {
            parts.push("deleted the faces".to_string());
        }
        if !parts.is_empty() {
            self.status = format!("Delete: {}", parts.join(", "));
        }
    }

    /// What Delete removes in the active sketch: the selection, except
    /// that an offset whose (driving) dimension label was picked loses only
    /// its dimension and stays associative; deleting its glyph
    /// (or a driven offset) breaks the link.
    fn sketch_delete_args(&self) -> serde_json::Value {
        let sel = &self.session.selection;
        let sk = self
            .session
            .active_sketch
            .and_then(|s| self.session.document.sketch(s).ok())
            .map(|s| &s.sketch);
        let frees = |cid: &cad_sketch::ConstraintId| {
            self.sketch.dim.label_picks.contains(cid)
                && sk.and_then(|sk| sk.constraints.get(cid)).is_some_and(|c| {
                    !c.driven && matches!(c.kind, cad_sketch::ConstraintKind::Offset(..))
                })
        };
        let (free, cons): (Vec<&cad_sketch::ConstraintId>, Vec<_>) =
            sel.sketch_constraints.iter().partition(|c| frees(c));
        if free.is_empty() {
            // The command takes the selection itself (texts picked as a
            // unit included).
            return json!({});
        }
        json!({
            "texts": self.session.selected_texts().iter().map(|t| t.0).collect::<Vec<_>>(),
            "entities": sel.sketch_entities.iter().map(|e| e.0).collect::<Vec<_>>(),
            "constraints": cons.iter().map(|c| c.0).collect::<Vec<_>>(),
            "free": free.iter().map(|c| c.0).collect::<Vec<_>>(),
        })
    }

    pub(crate) fn select_all(&mut self) {
        if let Err(e) = self.run("select.all", json!({})) {
            self.status = format!("Select All: {}", crate::wording::for_user(&e.to_string()));
        }
    }

    /// Toggles construction on the selected sketch entities.
    pub fn sketch_toggle_construction(&mut self) {
        let Some(s) = self.session.active_sketch else {
            return;
        };
        let ents: Vec<u32> = self
            .session
            .selection
            .sketch_entities
            .iter()
            .map(|e| e.0)
            .collect();
        if ents.is_empty() {
            // Nothing selected: X switches new geometry between normal and
            // construction.
            self.sketch.construction = !self.sketch.construction;
            if self.sketch.construction {
                self.sketch.centerline = false;
            }
            return;
        }
        let currently = self
            .session
            .document
            .sketch(s)
            .map(|sk| {
                ents.iter()
                    .all(|e| sk.sketch.is_construction(cad_sketch::EntityId(*e)))
            })
            .unwrap_or(false);
        let _ = self.run(
            "sketch.construction",
            json!({"entities": ents, "construction": !currently}),
        );
    }

    /// Normal/Centerline: the selected lines become centerlines (or normal
    /// lines when they all are); with nothing selected, new lines become
    /// centerlines until it is switched off.
    pub fn sketch_toggle_centerline(&mut self) {
        let Some(s) = self.session.active_sketch else {
            return;
        };
        let Some(sk) = self
            .session
            .document
            .sketch(s)
            .ok()
            .map(|f| f.sketch.clone())
        else {
            return;
        };
        let lines: Vec<u32> = self
            .session
            .selection
            .sketch_entities
            .iter()
            .filter(|e| matches!(sk.entities.get(*e), Some(cad_sketch::Entity::Line { .. })))
            .map(|e| e.0)
            .collect();
        if self.session.selection.sketch_entities.is_empty() {
            self.sketch.centerline = !self.sketch.centerline;
            if self.sketch.centerline {
                self.sketch.construction = false;
            }
            return;
        }
        if lines.is_empty() {
            self.sketch.say("Only lines can be centerlines");
            return;
        }
        let all = lines
            .iter()
            .all(|e| sk.is_centerline(cad_sketch::EntityId(*e)));
        let _ = self.run(
            "sketch.centerline",
            json!({"entities": lines, "centerline": !all}),
        );
    }

    /// Starts an extrude on the active or selected sketch.
    pub fn start_extrude(&mut self) {
        // A planar face selected (and no sketch active or selected):
        // the extrude takes the face's outline, joined to its body.
        let planar: Vec<String> = self
            .session
            .selection
            .faces
            .iter()
            .filter(|f| {
                self.session.document.body(f.body).is_some_and(|b| {
                    b.face_by_name(f.name).is_some_and(|id| {
                        matches!(b.faces[id].surface, cad_geom::Surface::Plane(_))
                    })
                })
            })
            .map(|f| format!("{}/{}", body_id_to_string(f.body), name_to_string(f.name)))
            .collect();
        if self.session.sketch_target(None).is_err() && !planar.is_empty() {
            Dialog::commit_open(self);
            let before = self.session.document.features().len();
            let r = self.run("model.extrude", json!({"faces": planar, "distance": "10"}));
            if let Some(id) = crate::dialogs::added_feature(self, &r, before) {
                self.dialog = Some(Dialog::feature_edit(
                    &self.session,
                    FeatureId(id as u32),
                    true,
                ));
            }
            return;
        }
        if self.session.sketch_target(None).is_err() && !self.session.selection.faces.is_empty() {
            self.status = "Extrude: take a planar face (the selected face is curved), or a \
                           sketch's profiles"
                .into();
            return;
        }
        let sketch = match self.session.sketch_target(None) {
            Ok(s) => s,
            Err(_) => {
                // Fall back to the last sketch feature with profiles (a
                // sketch of open lines made a failed extrude).
                let doc = &self.session.document;
                let last = doc
                    .features()
                    .iter()
                    .rev()
                    .find(|f| {
                        matches!(f.kind, FeatureKind::Sketch(_))
                            && doc
                                .solved_sketch(f.id)
                                .is_some_and(|s| !s.profiles.is_empty())
                    })
                    .map(|f| f.id);
                match last {
                    Some(s) => s,
                    None if !self.session.document.bodies().is_empty() => {
                        // No sketch: the dialog waits for a planar face (or
                        // a profile of a sketch made meanwhile).
                        crate::dialogs::start_pending(
                            self,
                            crate::selector::Pending::new(
                                "model.extrude",
                                "Extrude",
                                crate::selector::Selector {
                                    key: "faces",
                                    label: "Profiles",
                                    takes: crate::selector::Takes::Profiles,
                                },
                                vec![("distance", "Distance", "10".into())],
                            ),
                        );
                        return;
                    }
                    None => {
                        self.status = "Create a sketch first".into();
                        return;
                    }
                }
            }
        };
        let had_sketch = self.session.active_sketch.is_some();
        // Profiles selected in the sketch (clicked inside): the extrude takes
        // those.
        let picked: Vec<[f64; 2]> = if self.session.active_sketch == Some(sketch) {
            let p = &self.session.selection.sketch_profiles;
            p.iter().map(|q| [q.x, q.y]).collect()
        } else {
            Vec::new()
        };
        Dialog::commit_open(self);
        let depth = self.session.document.undo_depth();
        let before = self.session.document.features().len();
        let mut args = json!({"sketch": sketch.0, "distance": "10"});
        if !picked.is_empty() {
            args["profiles"] = json!(picked);
        }
        match self.run("model.extrude", args) {
            Ok(r) => {
                if let Some(id) = r["feature"]["id"].as_u64()
                    && picked.is_empty()
                {
                    self.wait_for_profiles(FeatureId(id as u32), sketch, depth);
                }
                if let Some(id) = r["feature"]["id"].as_u64() {
                    self.dialog = Some(Dialog::feature_edit(
                        &self.session,
                        FeatureId(id as u32),
                        true,
                    ));
                }
                if had_sketch {
                    self.camera.set_standard_view(StandardView::Iso);
                    self.fit_view();
                }
            }
            Err(_) => {
                // A failed feature that stays in the timeline opens for
                // editing so the user can fix its inputs; when nothing was
                // added the message in the status bar is all there is.
                let features = self.session.document.features();
                if features.len() > before
                    && let Some(f) = features.last().map(|f| f.id)
                {
                    self.dialog = Some(Dialog::feature_edit(&self.session, f, true));
                }
            }
        }
    }

    /// A new extrude or revolve of `sketch` (created at undo depth
    /// `depth`) starts with its profile picked only when the sketch has
    /// exactly one; with several it waits, suppressed, for the
    /// profiles to be clicked (`Dialog::FeatureEdit::awaiting_profiles`).
    /// The command itself keeps "no profiles listed means all of them".
    pub fn wait_for_profiles(&mut self, feature: FeatureId, sketch: FeatureId, depth: usize) {
        let profiles = self
            .session
            .document
            .solved_sketch(sketch)
            .map_or(0, |s| s.profiles.len());
        if profiles > 1
            && self
                .run(
                    "feature.suppress",
                    json!({"id": feature.0, "suppressed": true}),
                )
                .is_ok()
        {
            // Creating it and setting it aside are one undo step.
            self.session.document.collapse_undo(depth);
        }
    }

    /// File > Save (Ctrl+S) and File > Save As… (Ctrl+Shift+S):
    /// a design of the library gets the Save Version dialog (Save As
    /// Latest when an older version is open), a document opened from a
    /// plain `.cadt` file is written back to it, and a new document gets the
    /// Save dialog (name and location). Save As always opens the Save dialog
    /// for a new design.
    pub fn save(&mut self, save_as: bool) {
        use crate::data_panel::dialogs::{self, VersionMode};
        if save_as {
            dialogs::open_save(self, true);
            return;
        }
        if let Some(d) = &self.session.library.design {
            let mode = if d.out_of_date() {
                VersionMode::SaveAsLatest
            } else {
                VersionMode::Save
            };
            dialogs::open_version(self, mode);
            return;
        }
        if let Some(p) = self.session.path.clone() {
            let _ = self.run("document.save", json!({"path": p.display().to_string()}));
            return;
        }
        dialogs::open_save(self, false);
    }

    /// File > Save to File…: the document as a plain `.cadt` file outside
    /// the library (a native file dialog).
    pub fn save_to_file(&mut self) {
        if !self.native_dialog_allowed("Save to File") {
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("DeuteriumCAD document", &["cadt"])
            .set_file_name("model.cadt")
            .save_file()
        {
            let _ = self.run("document.save", json!({"path": p.display().to_string()}));
        }
    }

    /// Open dialog.
    pub fn open_dialog(&mut self) {
        if !self.native_dialog_allowed("Open") {
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("CAD files", &["cadt", "step", "stp", "stl", "obj", "3mf"])
            .pick_file()
        {
            self.open_path(&p);
        }
    }

    /// Export dialog.
    pub fn export_dialog(&mut self) {
        if !self.native_dialog_allowed("Export") {
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("STEP", &["step", "stp"])
            .add_filter("STL", &["stl"])
            .add_filter("OBJ", &["obj"])
            .add_filter("3MF", &["3mf"])
            .set_file_name("model.step")
            .save_file()
        {
            let _ = self.run("io.export", json!({"path": p.display().to_string()}));
        }
    }

    /// Import dialog: STEP and mesh files.
    pub fn import_dialog(&mut self) {
        if !self.native_dialog_allowed("Import") {
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .add_filter(
                "STEP / STL / OBJ / 3MF",
                &["step", "stp", "stl", "obj", "3mf"],
            )
            .add_filter("STEP", &["step", "stp"])
            .add_filter("Mesh (STL, OBJ, 3MF)", &["stl", "obj", "3mf"])
            .pick_file()
        {
            let _ = self.run("io.import", json!({"path": p.display().to_string()}));
            self.fit_view();
        }
    }

    /// Derive: a DeuteriumCAD design chooser.
    pub fn derive_dialog(&mut self) {
        if !self.native_dialog_allowed("Derive") {
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Derive")
            .add_filter("DeuteriumCAD design", &["cadt"])
            .pick_file()
        {
            let _ = self.run("model.derive", json!({"path": p.display().to_string()}));
            self.fit_view();
        }
    }

    /// Insert Mesh (MESH tab): a mesh file chooser.
    pub fn insert_mesh_dialog(&mut self) {
        if !self.native_dialog_allowed("Insert Mesh") {
            return;
        }
        if let Some(p) = rfd::FileDialog::new()
            .set_title("Insert Mesh")
            .add_filter("Mesh (STL, OBJ, 3MF)", &["stl", "obj", "3mf"])
            .add_filter("STL", &["stl"])
            .add_filter("OBJ", &["obj"])
            .add_filter("3MF", &["3mf"])
            .pick_file()
        {
            let _ = self.run("io.import", json!({"path": p.display().to_string()}));
            self.fit_view();
        }
    }

    /// Files dropped on the window: documents, STEP and mesh files open or
    /// import as the Open and Import commands do (SVG and DXF drawings go
    /// to Insert SVG / DXF instead). Returns how many were taken.
    pub fn open_dropped(&mut self, files: &[PathBuf]) -> usize {
        let mut taken = 0;
        for p in files {
            if cad_io::FileFormat::from_path(p).is_some() {
                self.open_path(p);
                taken += 1;
            }
        }
        taken
    }

    // ----- viewport ------------------------------------------------

    fn viewport(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) {
        let size = ui.available_size();
        // A fixed id: a drag must survive panels changing around the
        // viewport (a paint selection updates the browser as it goes).
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let response = ui.interact(
            rect,
            egui::Id::new("deuteriumcad_viewport"),
            egui::Sense::click_and_drag(),
        );
        self.viewport_rect = rect;
        let ppp = ctx.pixels_per_point();
        self.camera.viewport =
            DVec2::new((rect.width() * ppp) as f64, (rect.height() * ppp) as f64);
        let to_px = |p: egui::Pos2| {
            DVec2::new(
                ((p.x - rect.min.x) * ppp) as f64,
                ((p.y - rect.min.y) * ppp) as f64,
            )
        };
        let hover_pos = response.hover_pos();
        let (shift, scroll, alt, ctrl) = ctx.input(|i| {
            (
                i.modifiers.shift,
                i.smooth_scroll_delta,
                i.modifiers.alt,
                i.modifiers.command,
            )
        });

        // Camera navigation.
        if response.dragged_by(egui::PointerButton::Middle) {
            let d = response.drag_delta();
            let d = DVec2::new((d.x * ppp) as f64, (d.y * ppp) as f64);
            if shift {
                self.orbit_view(d);
            } else {
                self.camera.pan(d);
            }
        }
        // The right button orbits; with the marking menu gestures on, a quick
        // flick is a gesture instead (`marking_gesture`).
        let right_orbit = if self.session.prefs.marking_gestures {
            let watching = self.nav_tool.is_none();
            crate::marking_gesture::frame(self, ctx, &response, watching)
        } else {
            self.gesture = None;
            if response.dragged_by(egui::PointerButton::Secondary) {
                response.drag_delta()
            } else {
                egui::Vec2::ZERO
            }
        };
        let left_orbit = if alt && response.dragged_by(egui::PointerButton::Primary) {
            response.drag_delta()
        } else {
            egui::Vec2::ZERO
        };
        let d = right_orbit + left_orbit;
        if d != egui::Vec2::ZERO {
            self.camera
                .orbit(DVec2::new((d.x * ppp) as f64, (d.y * ppp) as f64));
        }
        if response.hovered() && scroll.y.abs() > 0.0 {
            let factor = (scroll.y as f64 * 0.0025).exp();
            self.camera.zoom(factor, hover_pos.map(to_px));
        }

        let in_sketch = self.session.active_sketch.is_some();
        let dragging_camera = response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Secondary);

        if self.nav_tool.is_some() {
            // A modal tool of the navigation bar: the left button navigates
            // instead of selecting or sketching.
            crate::navbar::drive(self, ctx, &response, rect, ppp);
        } else if crate::insert_drawing::takes_viewport(self) {
            // Insert SVG / DXF: the manipulator and reference picks.
            crate::insert_drawing::interact(self, ctx, &response, rect, ppp);
        } else if in_sketch {
            crate::sketch_refsnap::refresh(self);
            crate::sketch_mode::interact(self, ctx, &response, rect, ppp);
        } else {
            // The left button on the canvas: a click, or a drag once the
            // pointer goes past the drag threshold from the press, however
            // long the button is held (`model_select::gesture`).
            let gesture = crate::model_select::gesture(self, &response);
            // The keys it was made with, held at the press or the release
            // (the key state now may have lost a Shift let go with the
            // button).
            let (shift_k, ctrl_k) = gesture.keys().unwrap_or((shift, ctrl));
            // The manipulators of the open feature dialog take the pointer
            // first: a press on a handle that goes past the drag threshold
            // drags it, and the selection leaves that press alone (a still
            // press on a handle is a click on what lies under it;
            // `manipulator`).
            let handle_took = !alt
                && self.plane_pick.is_none()
                && self.measure.is_none()
                && crate::manipulator::interact(self, &response, gesture);
            if handle_took {
                self.hover = None;
                self.last_pick_pos = None;
            }
            // The cage of the form being edited takes the pointer next.
            let form_took = !alt
                && !handle_took
                && self.plane_pick.is_none()
                && crate::form::interact(self, &response, &to_px, shift);
            let dialog_picks = self
                .dialog
                .as_ref()
                .is_some_and(|d| d.wants_viewport_clicks());
            // A selection drag (Window, Freeform, Paint) on the canvas; in a
            // tool dialog it fills the active field (what it takes).
            let drag_fills = crate::tool_dialog::region_takes(self).is_some();
            if !alt
                && !form_took
                && !handle_took
                && self.plane_pick.is_none()
                && self.measure.is_none()
                && (!dialog_picks || drag_fills)
                && self.material_window.is_none()
                && self.analysis_dialog.is_none()
                && crate::sim_ui::fields::active(self).is_none()
            {
                crate::model_select::drag(self, gesture, &response, to_px);
            } else {
                self.model_select.drag = None;
            }
            // Where a click lands: where the button went down. While it is
            // down for a click the hover stays on what it pressed on.
            let press_at = match gesture {
                crate::model_select::Gesture::Click { at, .. } => Some(at),
                _ => crate::model_select::pressing_at(self),
            };
            let click_px = press_at.or(hover_pos).map(to_px);
            // Hover picking.
            if let Some(pos) = press_at.or(hover_pos)
                && !dragging_camera
                && !handle_took
                && self.last_pick_pos != Some(pos)
            {
                self.last_pick_pos = Some(pos);
                let px = to_px(pos);
                if self.plane_pick.is_some() {
                    self.hover_plane = self.pick_plane(px).map(|(p, _)| p);
                    self.hover = None;
                } else if let Some(h) = crate::tool_dialog::hover(self, px, 6.0 * ppp as f64) {
                    // A tool dialog's field: what it takes (a body field
                    // the whole body), the plane under the pointer for a
                    // field taking planes; nothing with no field active.
                    self.hover = h;
                    self.hover_plane = crate::tool_dialog::wants_plane(self)
                        .then(|| self.pick_plane(px).map(|(p, _)| p))
                        .flatten();
                } else if let Some(h) = crate::sim_ui::fields::hover(self, px, 6.0 * ppp as f64) {
                    // A study window's field: a body field the whole body,
                    // a face field the face.
                    self.hover = h;
                    self.hover_plane = None;
                } else if let Some(h) = crate::selector::hover(self, px, 6.0 * ppp as f64) {
                    // A dialog's selection field: what it takes, on the
                    // bodies before its feature (a plane field hovers
                    // planes).
                    self.hover = h;
                    self.hover_plane = crate::selector::active(self)
                        .filter(|(_, s)| s.takes == crate::selector::Takes::Plane)
                        .and_then(|_| self.pick_plane(px).map(|(p, _)| p));
                } else {
                    let hidden = |b: BodyId| self.session.document.is_body_hidden(b);
                    let hit = pick::pick(&self.scene, &self.camera, px, &hidden, 6.0 * ppp as f64);
                    // What is highlighted is what a click takes: the body
                    // under Select Body Priority, nothing of a kind the
                    // filters leave out.
                    self.hover = crate::model_select::filter_hit(self, hit);
                }
            }
            if hover_pos.is_none() && press_at.is_none() {
                self.hover = None;
                self.hover_plane = None;
                // Back at the same spot, the pointer picks again.
                self.last_pick_pos = None;
            }
            // A click while the marking menu is open only closes it.
            let clicked = matches!(gesture, crate::model_select::Gesture::Click { .. });
            if clicked && self.marking.is_none() && !form_took && !handle_took {
                // Where on the model the click landed (Hole places there).
                if let Some(h) = self.hover {
                    self.last_click_point = Some(h.point);
                }
                if let Some(purpose) = self.plane_pick {
                    if let Some(px) = click_px
                        && let Some((plane, _)) = self.pick_plane(px)
                    {
                        self.finish_plane_pick(purpose, plane);
                    }
                } else if self.measure.is_some() {
                    let hit = self.hover;
                    crate::measure::click_model(self, hit, click_px, shift_k);
                } else if let Some(d) = &mut self.dialog
                    && d.wants_viewport_clicks()
                {
                    let hit = self.hover;
                    self.click_mods = (shift_k, ctrl_k);
                    let mut d = self.dialog.take().unwrap();
                    d.viewport_click(self, hit, click_px);
                    if self.dialog.is_none() {
                        self.dialog = Some(d);
                    }
                    // The pick may have changed what the hover picks on (a
                    // pending tool's feature made, a preview moved): pick
                    // again on the next frame even if the pointer stays.
                    self.last_pick_pos = None;
                } else if crate::sim_ui::fields::active(self).is_some() {
                    // So does a study window's active field.
                    let hit = self.hover;
                    crate::sim_ui::fields::click(self, hit, shift_k);
                } else if self.material_window.is_some() {
                    // The material window's Bodies field takes the click.
                    let hit = self.hover;
                    crate::materials_ui::click(self, hit);
                } else if self.analysis_dialog.is_some() {
                    // So does an analysis dialog's.
                    let hit = self.hover;
                    crate::analysis_ui::click(self, hit);
                } else if let Some(px) = click_px
                    && let Some(id) = crate::construct_ui::feature_under(self, px)
                {
                    // A construction axis or point: Shift adds it, Ctrl
                    // removes it, a plain click selects it alone.
                    let sel = &mut self.session.selection;
                    match crate::model_select::Change::of(shift_k, ctrl_k) {
                        crate::model_select::Change::Replace => {
                            sel.clear();
                            sel.features.push(id);
                        }
                        crate::model_select::Change::Add => {
                            if !sel.features.contains(&id) {
                                sel.features.push(id);
                            }
                        }
                        crate::model_select::Change::Remove => sel.features.retain(|f| *f != id),
                    }
                    self.say_selection();
                } else {
                    let hit = crate::model_select::filter_hit(self, self.hover);
                    self.select_hit(hit, shift_k, ctrl_k);
                }
            }
            let dialog_picks = self
                .dialog
                .as_ref()
                .is_some_and(|d| d.wants_viewport_clicks());
            if response.double_clicked()
                && dialog_picks
                && !handle_took
                && self.plane_pick.is_none()
                && self.measure.is_none()
                && let Some(mut d) = self.dialog.take()
            {
                // In a dialog's selection field: the loop of an edge, the
                // tangent faces of a face, added to the field.
                let hit = self.hover;
                d.viewport_double_click(self, hit, click_px);
                if self.dialog.is_none() {
                    self.dialog = Some(d);
                }
                self.last_pick_pos = None;
            } else if response.double_clicked()
                && !dialog_picks
                && !handle_took
                && self.plane_pick.is_none()
                && self.measure.is_none()
                && let Some(h) = self.hover
            {
                if let Some(e) = h.edge {
                    // Double-click an edge: its loop on the face under the
                    // pointer (Shift adds it).
                    self.select_edge_loop(h.body, e, click_px, shift_k);
                } else {
                    // Double-click a body: edit the feature that created it.
                    let _ = self.run("select.set", json!({"features": [h.body.feature.0]}));
                    Dialog::commit_open(self);
                    crate::form::edit_or_dialog(self, h.body.feature);
                }
            }
            if response.secondary_clicked()
                && let Some(p) = hover_pos
            {
                crate::marking_menu::open(self, ctx, p);
            }
        }

        // A themed canvas also appears in CPU-only UI previews, where GPU
        // callbacks are deliberately skipped by the headless harness.
        let bg = self.appearance.theme.viewport();
        ui.painter().rect_filled(
            rect,
            0.0,
            egui::Color32::from_rgb(
                (bg[0] * 255.0) as u8,
                (bg[1] * 255.0) as u8,
                (bg[2] * 255.0) as u8,
            ),
        );
        // Render.
        let frame = self.build_frame();
        #[cfg(test)]
        crate::headless::viewport::capture(&frame);
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(
            rect,
            ViewportCallback { frame },
        ));
        let painter = ui.painter().with_clip_rect(rect);
        self.draw_overlay(ctx, &painter, rect, ppp);
        // The other sketches (dimmed), then the active one on top.
        crate::sketch_mode::draw_inactive(self, &painter, rect, ppp);
        if in_sketch {
            crate::sketch_mode::draw(self, ctx, &painter, rect, ppp);
        }
        crate::insert_drawing::draw(self, &painter, rect, ppp);
        crate::measure::draw(self, &painter, rect, ppp);
        crate::model_select::draw(self, &painter, rect, ppp);
        crate::sim_ui::canvas::draw(self, &painter, rect, ppp);
        if !in_sketch {
            crate::manipulator::draw(self, &painter, rect, ppp);
        }
        if !self.focus_canvas {
            crate::ui::view_gizmo(self, ui, rect);
            crate::ui::nav_bar(self, ui, rect);
        } else {
            self.view_gizmo_rect = egui::Rect::NOTHING;
            self.nav_bar_rect = egui::Rect::NOTHING;
        }
    }

    /// A click in model mode: what is under the pointer, after the
    /// priority and filters — the edge, else the face, else the body (a
    /// mesh, or Select Body Priority) — replaces the selection; Shift adds
    /// it, Ctrl removes it; a plain click on empty canvas clears the
    /// selection. Through `select.set`, as an agent selects.
    pub(crate) fn select_hit(&mut self, hit: Option<Hit>, shift: bool, ctrl: bool) {
        let mode = crate::model_select::Change::of(shift, ctrl).mode();
        let Some(h) = hit else {
            if mode == "replace" && !self.session.selection.is_empty() {
                let _ = self.run("select.clear", json!({}));
                self.reset_status();
            }
            return;
        };
        // The hit's faces and edges are those of the body the scene drew
        // (the same version as the document's once the frame synced it).
        let Some(body) = self.scene.bodies.get(&h.body).map(|c| c.body.clone()) else {
            return;
        };
        let reference = |name: cad_brep::TopoName| {
            format!(
                "{}/{}",
                body_id_to_string(h.body),
                cad_api::name_to_string(name)
            )
        };
        let args = if let Some(e) = h.edge.and_then(|e| body.edges.get(e)) {
            json!({"edges": [reference(e.name)], "mode": mode})
        } else if let Some(f) = h.face.and_then(|f| body.faces.get(f)) {
            json!({"faces": [reference(f.name)], "mode": mode})
        } else {
            json!({"bodies": [body_id_to_string(h.body)], "mode": mode})
        };
        if self.run("select.set", args).is_ok() {
            self.say_selection();
        }
    }

    /// Puts what is selected in the status bar ("1 face, 2 edges").
    pub fn say_selection(&mut self) {
        let summary = self.session.selection.summary();
        if summary.is_empty() {
            self.reset_status();
        } else {
            self.status = format!("Selected: {summary}");
        }
    }

    /// Double-click on edge `e` of `body`: the loop of the face under the
    /// pointer (`px`) that runs along the edge (`select.loop`).
    fn select_edge_loop(
        &mut self,
        body: BodyId,
        e: cad_brep::EdgeId,
        px: Option<DVec2>,
        add: bool,
    ) {
        let Some(b) = self.session.document.body(body).cloned() else {
            return;
        };
        let Some(edge) = b.edges.get(e) else {
            return;
        };
        // The face under the pointer, when the edge bounds it.
        let face = px
            .and_then(|p| {
                let hidden = |id: BodyId| self.session.document.is_body_hidden(id);
                pick::pick(&self.scene, &self.camera, p, &hidden, 0.0)
            })
            .filter(|h| h.body == body)
            .and_then(|h| h.face)
            .filter(|f| b.edge_faces(e).contains(f))
            .and_then(|f| b.faces.get(f))
            .map(|f| f.name);
        let mut args = json!({
            "edge": format!("{}/{}", body_id_to_string(body), cad_api::name_to_string(edge.name)),
            "mode": if add { "add" } else { "replace" },
        });
        if let Some(f) = face {
            args["face"] = json!(format!(
                "{}/{}",
                body_id_to_string(body),
                cad_api::name_to_string(f)
            ));
        }
        if self.run("select.loop", args).is_ok() {
            self.say_selection();
        }
    }

    /// Builds the GPU frame description.
    pub(crate) fn build_frame(&mut self) -> FrameData {
        self.sync_scene();
        let vp = self.camera.view_proj();
        let mut frame = FrameData {
            view_proj: mat_to_f32(&vp),
            eye: {
                let e = self.camera.eye();
                [e.x as f32, e.y as f32, e.z as f32]
            },
            light: {
                let l = (self.camera.forward() * -1.0
                    + self.camera.up() * 0.6
                    + self.camera.right() * 0.4)
                    .normalize();
                [l.x as f32, l.y as f32, l.z as f32]
            },
            forward: {
                let f = self.camera.forward();
                [f.x as f32, f.y as f32, f.z as f32]
            },
            ortho: self.camera.is_ortho(),
            background: self.appearance.theme.viewport(),
            shaded: self.display.shaded(),
            depth_faces: self.display.depth_only_faces(),
            hidden_edges: self.display.hidden_edges(),
            right: {
                let r = self.camera.right();
                [r.x as f32, r.y as f32, r.z as f32]
            },
            up: {
                let u = self.camera.up();
                [u.x as f32, u.y as f32, u.z as f32]
            },
            ..Default::default()
        };
        // Meshes and images sent in a pass egui discarded go again first.
        let carried = std::mem::take(&mut self.carried_uploads);
        frame.uploads = carried.meshes;
        frame.image_uploads = carried.images;
        frame.uploads.extend(self.scene.take_uploads());
        frame.objects.push(ObjectUniform {
            color: [1.0; 4],
            params: [0.0; 4],
            extra: [0.0; 4],
        });
        // While a dialog's selection field is active it draws what it holds
        // and what a click would take (`selector::decorate`); the canvas
        // selection and hover stand aside (an Extrude picking profiles keeps
        // the hover, its planar faces are picked from the canvas).
        let (own_selection, own_hover) = crate::selector::draws_selection(self);
        let no_selection = cad_api::Selection::default();
        // A tool dialog shows what its fields hold in place of the
        // selection (`tool_dialog::canvas_selection`).
        let dialog_selection = crate::tool_dialog::canvas_selection(self);
        let sel = match &dialog_selection {
            Some(s) => s,
            None if own_selection => &no_selection,
            None => &self.session.selection,
        };
        let in_sketch = self.session.active_sketch.is_some();
        // In a sketch the pointer picks sketch geometry: the last model
        // hover is stale there.
        let hover = if own_hover || in_sketch {
            None
        } else {
            self.hover
        };
        let dim_bodies = in_sketch;
        let hl = self.appearance.theme.highlight();
        let ppp = crate::highlight::pixels_per_point(self);
        frame.viewport_px = [self.camera.viewport.x as f32, self.camera.viewport.y as f32];
        let color_keys = self.component_colors.then(|| self.component_color_keys());
        for (id, c) in &self.scene.bodies {
            // A hidden body keeps its mesh on the GPU: the scene uploads a
            // body only when it changes, so a mesh dropped while hidden would
            // never come back when the body is shown again.
            frame.keep.push(c.key);
            if self.session.document.is_body_hidden(*id) || crate::form::hides_body(self, *id) {
                continue;
            }
            // A body keeps its colour (material, component, face groups)
            // when it is highlighted: the highlight is a tint over it.
            let mut color = colors::BODY;
            if dim_bodies {
                color[3] = 0.35;
            }
            let obj = frame.objects.len() as u32;
            let mut object = ObjectUniform::plain(color, 0.0);
            // A material appearance (physical material or override): its
            // colour and metallic/roughness.
            if let Some(a) = self.session.document.body_appearance(*id) {
                object.color = [
                    a.color[0],
                    a.color[1],
                    a.color[2],
                    a.opacity * if dim_bodies { 0.35 } else { 1.0 },
                ];
                object.extra[2] = a.metallic;
                object.extra[3] = a.roughness.max(0.02);
            }
            // Display Component Colors: the component's colour.
            if let Some(keys) = &color_keys {
                let k = keys.get(id).copied().unwrap_or(0);
                let mut col = crate::scene::group_color(k);
                col[3] = object.color[3];
                object.color = col;
            }
            frame.objects.push(object);
            if c.groups.is_empty() || !self.show_face_groups {
                frame.draws.push(MeshDraw {
                    key: c.key,
                    object: obj,
                    range: None,
                });
            } else {
                // A mesh body with face groups: each group in its own
                // colour. Groups beyond the frame's object budget share the
                // body colour (they are one range, the triangles being
                // ordered by group).
                let room = (crate::render::MAX_OBJECTS as usize)
                    .saturating_sub(frame.objects.len() + 64)
                    .min(c.groups.len());
                for (g, range) in c.groups.iter().enumerate().take(room) {
                    let mut col = crate::scene::group_color(g as u32);
                    col[3] = color[3];
                    let o = frame.objects.len() as u32;
                    frame.objects.push(ObjectUniform::plain(col, 0.0));
                    frame.draws.push(MeshDraw {
                        key: c.key,
                        object: o,
                        range: Some(range.clone()),
                    });
                }
                if room < c.groups.len() {
                    frame.draws.push(MeshDraw {
                        key: c.key,
                        object: obj,
                        range: Some(c.groups[room].start..c.groups[c.groups.len() - 1].end),
                    });
                }
            }
            if self.display.edges() {
                frame.edge_draws.push(c.key);
            }
            // The body, faces and edges selected or under the pointer.
            let strength = if dim_bodies { 0.6 } else { 1.0 };
            crate::highlight::canvas_body(&mut frame, &hl, c, *id, sel, hover, strength, ppp);
        }
        if self.show_grid && (!in_sketch || self.sketch.options.show_grid) {
            self.grid_lines(&mut frame.lines);
        }
        self.origin_lines(&mut frame.lines);
        crate::selector::decorate(self, &mut frame);
        crate::analysis_view::decorate(self, &mut frame);
        crate::deform_view::decorate(self, &mut frame);
        crate::sim_ui::decorate(self, &mut frame);
        crate::image_ui::frame_images(self, &mut frame);
        self.pass_uploads.meshes.clone_from(&frame.uploads);
        self.pass_uploads.images.clone_from(&frame.image_uploads);
        frame
    }

    /// Ends a UI pass. The meshes and images a frame sends to the GPU
    /// travel with its paint callback, and egui throws away the output of a
    /// pass it discards (a new `Grid` or a resized window asks for another
    /// pass). Their owners count them as sent once taken, so a body whose
    /// new mesh went out in a discarded pass stayed invisible until it
    /// changed again: a fillet's preview vanished the moment its dialog was
    /// rebuilt for the new feature. Those uploads go again with the next
    /// frame.
    pub(crate) fn end_pass(&mut self, discarded: bool) {
        if discarded {
            self.carried_uploads = std::mem::take(&mut self.pass_uploads);
        } else {
            self.pass_uploads = Uploads::default();
        }
    }

    /// Spacing of the grid (also the "Snap to grid" increment): adaptive, or
    /// the fixed spacing of Grid Settings.
    pub fn grid_step(&self) -> f64 {
        if let Some(spacing) = self.session.document.settings().grid_spacing_mm {
            return spacing;
        }
        self.sketch
            .options
            .grid
            .step(nice_number(self.camera.pixel_size() * 60.0))
    }

    fn grid_lines(&self, lines: &mut Vec<LineVertex>) {
        let (frame, extent_center) = match self
            .session
            .active_sketch
            .and_then(|s| self.session.document.plane_of(s))
        {
            Some(f) => (f, f.world_to_uv(self.camera.target)),
            None => (
                cad_doc::regen::world_plane(0),
                DVec2::new(self.camera.target.x, self.camera.target.y),
            ),
        };
        let mut spacing = self.grid_step();
        // A fixed spacing can be much finer than the screen: draw every tenth
        // line until they are a few pixels apart.
        let px = self.camera.pixel_size();
        for _ in 0..12 {
            if !(px > 0.0 && spacing / px < 6.0) {
                break;
            }
            spacing *= 10.0;
        }
        let n = 30i64;
        let cx = (extent_center.x / spacing).round() * spacing;
        let cy = (extent_center.y / spacing).round() * spacing;
        let minor = [0.5, 0.52, 0.56, 0.22];
        let major = [0.6, 0.62, 0.66, 0.35];
        for i in -n..=n {
            let x = cx + i as f64 * spacing;
            let y = cy + i as f64 * spacing;
            let is_major = ((x / spacing).round() as i64) % 5 == 0;
            let c = if is_major { major } else { minor };
            let a = frame.uv_to_world(DVec2::new(x, cy - n as f64 * spacing));
            let b = frame.uv_to_world(DVec2::new(x, cy + n as f64 * spacing));
            push_line(lines, a, b, c);
            let is_major_y = ((y / spacing).round() as i64) % 5 == 0;
            let c = if is_major_y { major } else { minor };
            let a = frame.uv_to_world(DVec2::new(cx - n as f64 * spacing, y));
            let b = frame.uv_to_world(DVec2::new(cx + n as f64 * spacing, y));
            push_line(lines, a, b, c);
        }
    }

    /// The origin axes that are shown, and the outlines of the planes that
    /// are (see [`CadApp::visible_plane_handles`]).
    pub(crate) fn origin_lines(&self, lines: &mut Vec<LineVertex>) {
        let s = self.plane_display_size();
        let axis_len = s * 1.2;
        let axes = [
            (DVec3::X, [0.9, 0.3, 0.3, 1.0]),
            (DVec3::Y, [0.3, 0.85, 0.3, 1.0]),
            (DVec3::Z, [0.3, 0.5, 1.0, 1.0]),
        ];
        for (shown, (dir, color)) in self.origin.axes.iter().zip(axes) {
            if *shown {
                push_line(lines, DVec3::ZERO, dir * axis_len, color);
            }
        }
        crate::construct_ui::lines(self, lines);
        crate::assemble_ui::lines(self, lines);
        crate::form::lines(self, lines);
        for h in self.visible_plane_handles() {
            let hovered = self.hover_plane.as_ref() == Some(&h.plane);
            let col = if hovered {
                [0.4, 0.7, 1.0, 1.0]
            } else {
                [0.75, 0.75, 0.8, 0.5]
            };
            let c = [
                h.frame.uv_to_world(DVec2::new(-h.half, -h.half)),
                h.frame.uv_to_world(DVec2::new(h.half, -h.half)),
                h.frame.uv_to_world(DVec2::new(h.half, h.half)),
                h.frame.uv_to_world(DVec2::new(-h.half, h.half)),
            ];
            for i in 0..4 {
                push_line(lines, c[i], c[(i + 1) % 4], col);
            }
        }
    }

    /// 2D overlay: labels for hovered items and picked planes.
    fn draw_overlay(
        &self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        rect: egui::Rect,
        ppp: f32,
    ) {
        let _ = ctx;
        let to_pt =
            |p: DVec2| egui::pos2(rect.min.x + p.x as f32 / ppp, rect.min.y + p.y as f32 / ppp);
        if self.plane_pick.is_some() {
            for h in self.visible_plane_handles() {
                let Some((p, _)) = self
                    .camera
                    .project(h.frame.uv_to_world(DVec2::new(h.half * 0.8, h.half * 0.8)))
                else {
                    continue;
                };
                let hovered = self.hover_plane.as_ref() == Some(&h.plane);
                painter.text(
                    to_pt(p),
                    egui::Align2::CENTER_CENTER,
                    &h.label,
                    egui::FontId::proportional(12.0),
                    if hovered {
                        colors::ACCENT
                    } else {
                        egui::Color32::from_gray(200)
                    },
                );
            }
            if let Some(PlaneRef::Face { .. }) = &self.hover_plane
                && let Some(pos) = ctx.input(|i| i.pointer.hover_pos())
            {
                painter.text(
                    pos + egui::vec2(14.0, 14.0),
                    egui::Align2::LEFT_TOP,
                    "planar face",
                    egui::FontId::proportional(12.0),
                    colors::ACCENT,
                );
            }
        } else if let Some(h) = self.hover
            && let Some(pos) = ctx.input(|i| i.pointer.hover_pos())
            && self.session.active_sketch.is_none()
            // A handle under the pointer shows its own value instead.
            && self.manipulator.hot.is_none()
            && self.manipulator.drag.is_none()
        {
            let body = self.session.body_name(h.body);
            let what = if let Some(e) = h.edge {
                self.session
                    .document
                    .body(h.body)
                    .and_then(|b| b.edges.get(e))
                    .map(|e| format!("edge · {:?}", kind_of_curve(&e.curve)))
                    .unwrap_or_default()
            } else if let Some(f) = h.face {
                self.session
                    .document
                    .body(h.body)
                    .and_then(|b| b.faces.get(f))
                    .map(|f| format!("{:?} face", f.surface.kind()))
                    .unwrap_or_default()
            } else if let Some(m) = self
                .session
                .document
                .body(h.body)
                .and_then(|b| b.mesh.as_ref())
            {
                format!(
                    "mesh · {}",
                    crate::browser::triangle_count_text(m.triangle_count())
                )
            } else {
                String::new()
            };
            let text = if what.is_empty() {
                body
            } else {
                format!("{body} · {what}")
            };
            let font = egui::FontId::proportional(12.0);
            let galley = painter.layout_no_wrap(text, font, egui::Color32::WHITE);
            let p = pos + egui::vec2(16.0, 18.0);
            let r = egui::Rect::from_min_size(p, galley.size() + egui::vec2(8.0, 4.0));
            painter.rect_filled(
                r,
                3.0,
                egui::Color32::from_rgba_premultiplied(20, 20, 24, 200),
            );
            painter.galley(p + egui::vec2(4.0, 2.0), galley, egui::Color32::WHITE);
        }
    }

    fn handle_screenshot_events(&mut self, ctx: &egui::Context) {
        if let Some(path) = self.screenshot.take() {
            // Request the capture; the image arrives in a later frame.
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(
                path.display().to_string(),
            )));
        }
        let shots: Vec<(egui::UserData, std::sync::Arc<egui::ColorImage>)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Screenshot {
                        user_data, image, ..
                    } => Some((user_data.clone(), image.clone())),
                    _ => None,
                })
                .collect()
        });
        for (data, image) in shots {
            let Some(path) = data
                .data
                .as_ref()
                .and_then(|d| d.downcast_ref::<String>())
                .cloned()
            else {
                continue;
            };
            match save_png(&path, &image) {
                Ok(()) => self.status = format!("Saved screenshot {path}"),
                Err(e) => self.status = format!("Screenshot failed: {e}"),
            }
        }
    }
}

/// A command's error as the status bar says it: the command's title, then
/// the message without the command layer's wording ("invalid parameter",
/// "(or pass 'x')"), which is for agents and scripts.
pub fn status_for_error(name: &str, e: &ApiError) -> String {
    let msg = match e {
        ApiError::InvalidParam(m) | ApiError::State(m) | ApiError::Failed(m) => m.clone(),
        other => other.to_string(),
    };
    // No "invalid parameter:" or "(or pass 'body')": words for an agent.
    let msg = crate::wording::for_user(&msg);
    match cad_api::find_command(name) {
        Some(spec) if !msg.starts_with(spec.title) => format!("{}: {msg}", spec.title),
        _ => crate::wording::sentence(&msg),
    }
}

fn kind_of_curve(c: &cad_geom::Curve3) -> &'static str {
    match c {
        cad_geom::Curve3::Line(_) => "line",
        cad_geom::Curve3::Circle(_) => "circle",
        cad_geom::Curve3::Ellipse(_) => "ellipse",
        cad_geom::Curve3::BSpline(_) => "spline",
        cad_geom::Curve3::Polyline(_) => "polyline",
    }
}

fn save_png(path: &str, image: &egui::ColorImage) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let w = std::io::BufWriter::new(file);
    let mut enc = png::Encoder::new(w, image.width() as u32, image.height() as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    let mut data = Vec::with_capacity(image.pixels.len() * 4);
    for p in &image.pixels {
        data.extend_from_slice(&p.to_srgba_unmultiplied());
    }
    writer.write_image_data(&data).map_err(|e| e.to_string())?;
    Ok(())
}

/// Rounds to 1, 2 or 5 × 10^k.
pub fn nice_number(v: f64) -> f64 {
    if v <= 0.0 || !v.is_finite() {
        return 1.0;
    }
    let exp = v.log10().floor();
    let base = 10f64.powf(exp);
    let m = v / base;
    let n = if m < 1.5 {
        1.0
    } else if m < 3.5 {
        2.0
    } else if m < 7.5 {
        5.0
    } else {
        10.0
    };
    n * base
}

fn mat_to_f32(m: &cad_math::DMat4) -> [[f32; 4]; 4] {
    let c = m.to_cols_array_2d();
    let mut out = [[0f32; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            out[i][j] = c[i][j] as f32;
        }
    }
    out
}

pub(crate) fn push_line(lines: &mut Vec<LineVertex>, a: DVec3, b: DVec3, color: [f32; 4]) {
    lines.push(LineVertex::new([a.x as f32, a.y as f32, a.z as f32], color));
    lines.push(LineVertex::new([b.x as f32, b.y as f32, b.z as f32], color));
}

pub(crate) fn push_polyline(lines: &mut Vec<LineVertex>, pl: &[DVec3], color: [f32; 4]) {
    for w in pl.windows(2) {
        push_line(lines, w[0], w[1], color);
    }
}

fn apply_theme(ctx: &egui::Context) {
    crate::appearance::ThemePreset::default().apply(ctx);
}

impl eframe::App for CadApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        // The panel arrangement and sketch preferences; eframe adds egui's
        // memory (window positions, panel widths) itself.
        crate::ui_layout::UiLayout::capture(self).store(storage);
        crate::ui_layout::LibrarySettings::capture(self).store(storage);
        self.autosave.store(storage);
    }

    fn on_exit(&mut self) {
        crate::sketch_mode::suspend_move_preview(self);
        if let Some(dialog) = self.dialog.take() {
            dialog.cancel(self);
        }
        if self.sketch.drag.is_none() {
            self.autosave
                .flush(&self.session.document, self.session.path.clone());
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        // Tab and the first digits typed while a sketch tool shows value
        // boxes belong to the boxes, not to focus traversal or shortcuts.
        crate::sketch_mode::capture_raw_input(self, ctx, raw_input);
    }

    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        let ctx = &ctx;
        let t0 = std::time::Instant::now();
        let theme_id = egui::Id::new("deuteriumcad_applied_theme");
        if ctx.data(|d| d.get_temp::<crate::appearance::ThemePreset>(theme_id))
            != Some(self.appearance.theme)
        {
            self.appearance.theme.apply(ctx);
            ctx.data_mut(|d| d.insert_temp(theme_id, self.appearance.theme));
        }
        self.frame_count += 1;
        self.sketch.boxes.settings = self.session.document.settings();
        if self.autosave.due()
            && self.sketch.drag.is_none()
            && !matches!(self.dialog, Some(Dialog::FeatureEdit { .. }))
        {
            crate::sketch_mode::suspend_move_preview(self);
            self.autosave
                .tick(&self.session.document, self.session.path.clone(), ctx);
        }
        // Autosave also runs when the bridge is off and the workspace is idle.
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        // View transitions (navigation gizmo, navigation bar, Home, F) move on.
        self.camera.tick(ctx.input(|i| i.time));
        // Commands from the MCP bridge.
        if let Some(remote) = self.remote.take() {
            if remote.poll_with(|name, args| self.run(name, args.clone())) > 0 {
                self.hover = None;
                ctx.request_repaint();
            }
            self.remote = Some(remote);
        }
        // Leaving sketch mode by any route (Finish Sketch, new or opened document, undo,
        // a remote command) must not leave the sketch tool hint in the status bar.
        let in_sketch = self.session.active_sketch.is_some();
        if self.was_in_sketch && !in_sketch {
            self.reset_status();
        }
        self.was_in_sketch = in_sketch;
        // Keep the active sketch camera consistent after remote edits.
        if self.session.active_sketch.is_some()
            && self.sketch.frame_sketch != self.session.active_sketch
        {
            self.sketch.frame_sketch = self.session.active_sketch;
            self.look_at_sketch();
        }
        // Insert SVG / DXF: dropped files, the background read.
        crate::insert_drawing::frame(self, ctx);
        // Dropped documents, STEP and mesh files.
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() {
            self.open_dropped(&dropped);
        }
        self.handle_shortcuts(ctx);
        self.handle_screenshot_events(ctx);
        crate::data_panel::poll_drive_login(self, ctx);
        for (cmd, _) in std::mem::take(&mut self.pending_ui) {
            if cmd == "quit" {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }

        crate::window_frame::resize_edges(ctx);
        crate::ui::menu_bar(self, root);
        if !self.focus_canvas {
            crate::ui::toolbar(self, root);
            crate::ui::status_bar(self, root);
            if self.show_timeline && !crate::modeling_ui::timeline(self, root) {
                crate::ui::timeline(self, root);
            }
            if self.data_panel.open {
                crate::data_panel::show(self, root);
            }
            if self.show_browser {
                crate::ui::browser(self, root);
            }
            crate::ui::properties(self, root);
            if self.show_messages {
                crate::ui::messages(self, root);
            }
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(root, |ui| self.viewport(ctx, ui));
        crate::dialogs::show_dialog(self, ctx);
        if self.dialog.is_none()
            && self.session.active_sketch.is_none()
            && self.form.is_none()
            && self.form_drag.is_none()
            && self.edit_form.is_none()
            && self.session.document.has_pending_direct_edits()
        {
            let _ = self.run("document.capture_direct", json!({}));
        }
        crate::document_settings::show(self, ctx);
        crate::insert_drawing::show(self, ctx);
        crate::dialogs::show_palette(self, ctx);
        crate::keymap::show_editor(self, ctx);
        crate::measure::show(self, ctx);
        crate::analysis_ui::show(self, ctx);
        crate::materials_ui::show(self, ctx);
        crate::script_ui::show(self, ctx);
        if let Some(mut w) = self.config_window.take()
            && crate::design_ui::config_window(self, ctx, &mut w)
        {
            self.config_window = Some(w);
        }
        if let Some(id) = self.dependencies_of
            && !crate::design_ui::dependencies_window(self, ctx, id)
        {
            self.dependencies_of = None;
        }
        if self.show_feature_stats {
            self.show_feature_stats = feature_stats_window(self, ctx);
        }
        if let Some(mut w) = self.edit_form.take()
            && crate::form::edit_window(self, ctx, &mut w)
        {
            self.edit_form = Some(w);
        }
        if let Some(mut st) = self.motion_study.take()
            && crate::assemble_ui::study_window(self, ctx, &mut st)
        {
            self.motion_study = Some(st);
        }
        crate::model_select::show(self, ctx);
        crate::sim_ui::show(self, ctx);
        crate::render_ui::show(self, ctx);
        crate::marking_menu::show(self, ctx);
        crate::autosave::show_recovery(self, ctx);
        // The windows not shown this frame have closed.
        crate::dock::end_frame(self);

        // Regenerate if a dialog or remote edit left the document dirty
        // (not during a sketch drag or a big form's cage drag: they show
        // the sketch or the cage alone and bring the model up to date on
        // release).
        crate::form::end_released_drag(self, ctx);
        if self.session.document.is_dirty()
            && self.sketch.drag.is_none()
            && !self.form_drag.as_ref().is_some_and(|d| d.preview)
        {
            self.session.regenerate();
        }
        let dt = t0.elapsed().as_secs_f32() * 1000.0;
        self.frame_ms = self.frame_ms * 0.9 + dt * 0.1;
        if self.camera.is_animating() {
            ctx.request_repaint();
        }
        // Bodies being tessellated in the background show up when done.
        if self.scene.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        if let Some(n) = self.smoke {
            if self.frame_count >= n as u64 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint();
        }
        // The bridge may deliver commands at any time: poll at a modest rate.
        if self.remote.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        self.end_pass(ctx.will_discard());
    }
}

/// INSPECT > Feature Statistics: regeneration time per feature, slowest
/// first; a click selects the feature. Returns false when closed.
fn feature_stats_window(app: &mut CadApp, ctx: &egui::Context) -> bool {
    let Ok(stats) = app.session_stats() else {
        return false;
    };
    let mut open = true;
    let mut select = None;
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::FeatureStats, "feature_stats");
    egui::Window::new("Feature Statistics")
        .id(egui::Id::new("feature_stats"))
        .open(&mut open)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .default_width(380.0)
        .show(ctx, |ui| {
            ui.label(format!(
                "Total {:.1} ms over {} features",
                stats["total_ms"].as_f64().unwrap_or(0.0),
                stats["features"].as_array().map_or(0, |a| a.len())
            ));
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    egui::Grid::new("stats_rows").striped(true).show(ui, |ui| {
                        ui.strong("Feature");
                        ui.strong("ms");
                        ui.strong("Status");
                        ui.end_row();
                        for f in stats["features"].as_array().into_iter().flatten() {
                            let name = f["name"].as_str().unwrap_or("");
                            let label = if f["frozen"] == true {
                                format!("❄ {name}")
                            } else {
                                name.to_string()
                            };
                            if ui.link(label).clicked() {
                                select = f["id"].as_u64();
                            }
                            ui.label(format!("{:.2}", f["elapsed_ms"].as_f64().unwrap_or(0.0)));
                            ui.label(f["status"].as_str().unwrap_or(""));
                            ui.end_row();
                        }
                    });
                });
        });
    if let Some(id) = select {
        let _ = app.run("select.set", json!({"features": [id]}));
    }
    open
}

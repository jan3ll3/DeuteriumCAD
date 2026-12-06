//! DeuteriumCAD desktop application.

#![forbid(unsafe_code)]
#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod analysis_ui;
#[cfg(test)]
mod analysis_ui_tests;
mod analysis_view;
mod app;
mod appearance;
mod assemble_ui;
mod autosave;
mod branding;
mod browser;
mod camera;
#[cfg(test)]
mod chrome_tests;
mod construct_ui;
#[cfg(test)]
mod construct_ui_tests;
mod data_panel;
mod deform_view;
#[cfg(test)]
mod design_audit_tests;
#[cfg(test)]
mod design_ribbon_tests;
mod design_ui;
mod dialogs;
mod dock;
mod document_settings;
mod export_mesh;
mod form;
#[cfg(test)]
mod headless;
mod highlight;
mod icons;
mod image_ui;
mod insert_drawing;
mod keymap;
mod licences;
mod manipulator;
mod marking_gesture;
mod marking_menu;
mod materials_ui;
mod measure;
#[cfg(test)]
mod mesh_only_tools_tests;
#[cfg(test)]
mod mesh_ui_tests;
#[cfg(test)]
mod mesh_view_tests;
mod model_select;
#[cfg(test)]
mod modeling_mode_tests;
mod modeling_ui;
#[cfg(test)]
mod modify_audit_tests;
mod navbar;
mod pick;
mod press;
#[cfg(test)]
mod recovery_tests;
mod render;
mod render_ui;
mod scene;
mod script_ui;
#[cfg(test)]
mod selection_tests;
mod selector;
mod sim_ui;
mod sketch_boxes;
mod sketch_commit;
mod sketch_glyphs;
mod sketch_mode;
mod sketch_profile;
mod sketch_refsnap;
mod sketch_settings;
mod sketch_snap;
mod sketch_tools;
mod startup;
#[cfg(test)]
mod surface_audit_tests;
mod tool_dialog;
mod ui;
mod ui_design;
mod ui_layout;
mod view_gizmo;
mod visibility;
mod window_frame;
#[cfg(test)]
mod window_tests;
mod wording;
#[cfg(test)]
mod wording_tests;

fn main() -> eframe::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    // Sketch text can use the installed fonts (read in the background).
    cad_api::fonts::install_system_fonts();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut open: Option<std::path::PathBuf> = None;
    let mut port: u16 = cad_api::remote::DEFAULT_PORT;
    let mut no_bridge = false;
    let mut smoke_frames: Option<u32> = None;
    let mut library = data_panel::default_library_dir();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--port" => {
                i += 1;
                port = args.get(i).and_then(|p| p.parse().ok()).unwrap_or(port);
            }
            "--no-bridge" => no_bridge = true,
            "--library" => {
                i += 1;
                library = args.get(i).map(std::path::PathBuf::from).or(library);
            }
            "--smoke" => {
                i += 1;
                smoke_frames = Some(args.get(i).and_then(|p| p.parse().ok()).unwrap_or(10));
            }
            "-h" | "--help" => {
                println!(
                    "usage: deuteriumcad [FILE] [--port N] [--no-bridge] [--smoke FRAMES] [--library DIR]"
                );
                return Ok(());
            }
            other => open = Some(std::path::PathBuf::from(other)),
        }
        i += 1;
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(branding::APP_NAME)
            .with_icon(branding::icon())
            .with_decorations(false)
            .with_inner_size([1480.0, 920.0])
            .with_min_inner_size([800.0, 500.0]),
        multisampling: render::MSAA_SAMPLES as u16,
        depth_buffer: 32,
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    branding::migrate_legacy_storage();
    eframe::run_native(
        branding::APP_ID,
        options,
        Box::new(move |_cc| {
            let document = open
                .as_ref()
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned());
            Ok(Box::new(startup::Desktop::new(
                move |ctx, frame| {
                    app::CadApp::initialize(
                        ctx,
                        frame.wgpu_render_state(),
                        frame.storage(),
                        open,
                        if no_bridge { None } else { Some(port) },
                        smoke_frames,
                    )
                    .with_native_dialogs()
                    .with_default_library(library)
                    .with_local_recovery(frame.storage())
                },
                document,
            )))
        }),
    )
}

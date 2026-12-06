//! Paint the launch screen before initializing the CAD application.

use crate::{app::CadApp, branding};
use egui::{Color32, RichText};
use std::time::Duration;

type Initializer = Box<dyn FnOnce(&egui::Context, &mut eframe::Frame) -> CadApp>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Splash,
    Ready,
    Running,
}

pub struct Desktop {
    initialize: Option<Initializer>,
    app: Option<CadApp>,
    phase: Phase,
    first_frame: Option<u64>,
    ready_frame: u64,
    shown_at: f64,
    message: String,
}

impl Desktop {
    pub fn new(
        initialize: impl FnOnce(&egui::Context, &mut eframe::Frame) -> CadApp + 'static,
        document: Option<String>,
    ) -> Self {
        Self {
            initialize: Some(Box::new(initialize)),
            app: None,
            phase: Phase::Splash,
            first_frame: None,
            ready_frame: 0,
            shown_at: 0.0,
            message: document.map_or_else(
                || "Preparing your workspace…".to_owned(),
                |name| format!("Opening {name}…"),
            ),
        }
    }
}

impl eframe::App for Desktop {
    fn ui(&mut self, root: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        let current_frame = ctx.cumulative_frame_nr();
        let now = ctx.input(|i| i.time);
        let first_frame = *self.first_frame.get_or_insert_with(|| {
            self.shown_at = now;
            current_frame
        });
        if self.phase != Phase::Running
            && ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        // egui may run several layout passes in one frame. Wait for a completed
        // frame so the splash is presented before shaders, settings and files load.
        if self.phase == Phase::Splash && current_frame > first_frame {
            let initialize = self.initialize.take().expect("startup runs once");
            self.app = Some(initialize(&ctx, frame));
            self.phase = Phase::Ready;
            self.ready_frame = current_frame;
        }
        // A short minimum display time avoids a distracting flash on fast starts.
        // Long initialization adds no further wait, apart from one ready frame.
        if self.phase == Phase::Ready
            && current_frame > self.ready_frame
            && now - self.shown_at >= 0.35
        {
            self.phase = Phase::Running;
            // The workspace draws its own title bar (`crate::window_frame`);
            // macOS gets its frame back.
            if !crate::window_frame::CUSTOM {
                ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(true));
            }
        }
        if self.phase == Phase::Running {
            eframe::App::ui(
                self.app.as_mut().expect("workspace initialized"),
                root,
                frame,
            );
        } else {
            let message = if self.phase == Phase::Ready {
                "Your workspace is ready"
            } else {
                &self.message
            };
            draw_splash(root, message, now - self.shown_at);
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some(app) = &mut self.app {
            eframe::App::logic(app, ctx, frame);
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if self.phase == Phase::Running
            && let Some(app) = &mut self.app
        {
            eframe::App::raw_input_hook(app, ctx, input);
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        // Closing the splash before initialization must not replace saved settings.
        if let Some(app) = &mut self.app {
            eframe::App::save(app, storage);
        }
    }

    fn on_exit(&mut self) {
        if let Some(app) = &mut self.app {
            eframe::App::on_exit(app);
        }
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self.phase == Phase::Running
            && let Some(app) = &self.app
        {
            eframe::App::clear_color(app, visuals)
        } else {
            Color32::from_rgb(8, 15, 29).to_normalized_gamma_f32()
        }
    }
}

pub fn draw_splash(root: &mut egui::Ui, message: &str, elapsed: f64) {
    let cyan = Color32::from_rgb(85, 215, 255);
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(Color32::from_rgb(8, 15, 29)))
        .show(root, |ui| {
            let bounds = ui.max_rect();
            let size = egui::vec2(
                (bounds.width() - 32.0).min(760.0),
                (bounds.height() - 32.0).min(480.0),
            );
            let card = egui::Rect::from_center_size(bounds.center(), size);
            ui.painter()
                .rect_filled(card, 16.0, Color32::from_rgb(13, 28, 51));
            ui.painter().rect_stroke(
                card,
                16.0,
                egui::Stroke::new(1.0, Color32::from_rgb(32, 72, 107)),
                egui::StrokeKind::Inside,
            );
            let top = card.min + egui::vec2(32.0, 28.0);
            ui.painter().text(
                top,
                egui::Align2::LEFT_TOP,
                "PRECISION / PARAMETRIC / POSSIBILITY",
                egui::FontId::proportional(10.0),
                Color32::from_rgb(124, 161, 194),
            );
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
                    card.min + egui::vec2(24.0, 65.0),
                    card.size() - egui::vec2(48.0, 90.0),
                )),
                |ui| {
                    ui.vertical_centered(|ui| {
                        branding::logo(ui, if card.height() >= 450.0 { 160.0 } else { 120.0 });
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new(branding::APP_NAME)
                                .size(38.0)
                                .color(Color32::WHITE),
                        );
                        ui.label(
                            RichText::new("Design with precision.")
                                .size(15.0)
                                .color(Color32::from_rgb(163, 186, 210)),
                        );
                        ui.add_space(28.0);
                        ui.label(
                            RichText::new(message)
                                .size(13.0)
                                .color(Color32::from_rgb(206, 224, 240)),
                        );
                        ui.add_space(10.0);
                        let (track, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width().min(340.0), 4.0),
                            egui::Sense::hover(),
                        );
                        ui.painter()
                            .rect_filled(track, 2.0, Color32::from_rgb(29, 57, 84));
                        let width = track.width() * 0.22;
                        let motion = ((elapsed * 2.2).sin() as f32 + 1.0) * 0.5;
                        let at = track.min + egui::vec2((track.width() - width) * motion, 0.0);
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(at, egui::vec2(width, 4.0)),
                            2.0,
                            cyan,
                        );
                    });
                },
            );
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
                    card.right_top() + egui::vec2(-40.0, 12.0),
                    egui::vec2(28.0, 28.0),
                )),
                |ui| {
                    if ui
                        .button(RichText::new("×").color(Color32::from_rgb(163, 186, 210)))
                        .on_hover_text("Close DeuteriumCAD")
                        .clicked()
                    {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                },
            );
            ui.painter().text(
                card.center_bottom() + egui::vec2(0.0, -20.0),
                egui::Align2::CENTER_BOTTOM,
                format!("DESKTOP CAD  •  v{}", env!("CARGO_PKG_VERSION")),
                egui::FontId::proportional(10.0),
                Color32::from_rgb(124, 161, 194),
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn splash_paints_before_initialization_then_enters_the_workspace_once() {
        let count = Arc::new(AtomicUsize::new(0));
        let called = count.clone();
        let mut desktop = Desktop::new(
            move |ctx, frame| {
                called.fetch_add(1, Ordering::Relaxed);
                CadApp::initialize(
                    ctx,
                    frame.wgpu_render_state(),
                    frame.storage(),
                    None,
                    None,
                    None,
                )
            },
            None,
        );
        let mut h = headless::Headless::new(headless::SCREEN, 1.0);
        let mut frame = eframe::Frame::_new_kittest();
        h.frame(|ui| {
            eframe::App::ui(&mut desktop, ui, &mut frame);
            ui.ctx().request_discard("exercise startup layout passes");
        });
        assert_eq!(count.load(Ordering::Relaxed), 0);
        assert!(desktop.app.is_none());
        for _ in 0..30 {
            h.run_with(Vec::new(), |ui| {
                eframe::App::ui(&mut desktop, ui, &mut frame)
            });
        }
        assert_eq!(count.load(Ordering::Relaxed), 1);
        assert!(desktop.phase == Phase::Running);
        assert!(!desktop.app.as_ref().unwrap().allow_native_dialogs);
    }

    #[test]
    fn closing_before_initialization_preserves_preferences() {
        struct Storage(usize);
        impl eframe::Storage for Storage {
            fn get_string(&self, _: &str) -> Option<String> {
                None
            }
            fn set_string(&mut self, _: &str, _: String) {
                self.0 += 1;
            }
            fn remove_string(&mut self, _: &str) {
                self.0 += 1;
            }
            fn flush(&mut self) {}
        }
        let mut desktop = Desktop::new(|_, _| panic!("startup must not run"), None);
        let mut storage = Storage(0);
        eframe::App::save(&mut desktop, &mut storage);
        assert_eq!(storage.0, 0);
    }

    #[test]
    fn preview_splash() {
        let Some(dir) = headless::output_dir() else {
            return;
        };
        let mut h = headless::Headless::new(headless::SCREEN, 1.0);
        h.frame(|ui| draw_splash(ui, "Preparing your workspace…", 0.0));
        h.frame(|ui| draw_splash(ui, "Preparing your workspace…", 0.4))
            .save_png(&dir.join("startup-splash.png"), 1);
    }
}

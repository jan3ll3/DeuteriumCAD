//! UTILITIES > Make > Render: a window that path traces the visible bodies
//! from the current view into memory, shows the picture as it refines, and
//! saves exactly those pixels as a PNG on request.
//!
//! The render runs on its own thread with its own rayon pool (one core is
//! left to the interface), in passes of doubling size
//! ([`cad_render::pass_schedule`]): a rough picture arrives at once and
//! sharpens. Closing the window or changing the settings cancels it
//! ([`cad_render::Control`]); the picture on show stays until a new render
//! replaces it.

use crate::app::CadApp;
use cad_api::render::{Control, Image, RenderScene, TraceOptions, View, material_of};
use cad_math::Vec3;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// The sizes the window offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizePreset {
    /// 1280 × 800.
    Wide,
    /// 1920 × 1080.
    FullHd,
    /// 3840 × 2160.
    Uhd,
    /// 1024 × 1024.
    Square,
    /// What the width and height fields say.
    Custom,
}

impl SizePreset {
    const ALL: [SizePreset; 5] = [
        SizePreset::Wide,
        SizePreset::FullHd,
        SizePreset::Uhd,
        SizePreset::Square,
        SizePreset::Custom,
    ];

    fn label(self) -> &'static str {
        match self {
            SizePreset::Wide => "1280 × 800",
            SizePreset::FullHd => "1920 × 1080 (Full HD)",
            SizePreset::Uhd => "3840 × 2160 (4K)",
            SizePreset::Square => "1024 × 1024 (square)",
            SizePreset::Custom => "Custom",
        }
    }

    fn pixels(self) -> Option<[usize; 2]> {
        match self {
            SizePreset::Wide => Some([1280, 800]),
            SizePreset::FullHd => Some([1920, 1080]),
            SizePreset::Uhd => Some([3840, 2160]),
            SizePreset::Square => Some([1024, 1024]),
            SizePreset::Custom => None,
        }
    }
}

/// How long a render takes and how clean it gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    /// A quick look.
    Draft,
    /// Clean enough for most pictures.
    Standard,
    /// Smooth shadows and reflections.
    High,
}

impl Quality {
    const ALL: [Quality; 3] = [Quality::Draft, Quality::Standard, Quality::High];

    fn label(self) -> &'static str {
        match self {
            Quality::Draft => "Draft",
            Quality::Standard => "Standard",
            Quality::High => "High",
        }
    }

    /// Samples per pixel.
    pub fn samples(self) -> usize {
        match self {
            Quality::Draft => 16,
            Quality::Standard => 96,
            Quality::High => 384,
        }
    }
}

/// Smallest and largest side of a picture, in pixels (the limits of
/// `render.image`).
const SIDE: std::ops::RangeInclusive<usize> = 16..=4096;

/// What the user picked in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choices {
    /// The size preset.
    pub size: SizePreset,
    /// Width and height of the Custom preset.
    pub custom: [usize; 2],
    /// The quality.
    pub quality: Quality,
    /// A ground under the bodies that catches shadows.
    pub ground: bool,
}

impl Default for Choices {
    fn default() -> Self {
        Choices {
            size: SizePreset::Wide,
            custom: [1280, 800],
            quality: Quality::Standard,
            ground: true,
        }
    }
}

impl Choices {
    /// What a render with these choices is made with.
    pub fn request(&self) -> Request {
        let [w, h] = self.size.pixels().unwrap_or(self.custom);
        Request {
            width: w.clamp(*SIDE.start(), *SIDE.end()),
            height: h.clamp(*SIDE.start(), *SIDE.end()),
            samples: self.quality.samples(),
            ground: self.ground,
        }
    }
}

/// What one render is made with, fixed when it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    /// Pixels.
    pub width: usize,
    /// Pixels.
    pub height: usize,
    /// Samples per pixel in the end.
    pub samples: usize,
    /// Ground with shadows.
    pub ground: bool,
}

/// The camera direction a picture was made from: forward and up.
type Look = (Vec3, Vec3);

fn same_look(a: Look, b: Look) -> bool {
    (a.0 - b.0).length() < 1e-9 && (a.1 - b.1).length() < 1e-9
}

/// What the render thread tells the window.
enum Msg {
    /// A picture holding `samples` samples per pixel.
    Pass { image: Image, samples: usize },
    /// The last word: all passes done, or cancelled.
    End { finished: bool, seconds: f64 },
}

/// A render on its way.
struct Job {
    rx: Receiver<Msg>,
    control: Arc<Control>,
    handle: Option<JoinHandle<()>>,
    request: Request,
    look: Look,
    started: Instant,
}

/// The picture on show.
struct Shot {
    image: Image,
    /// Samples per pixel it holds.
    samples: usize,
    request: Request,
    look: Look,
    seconds: f64,
    /// All passes done (otherwise it is a rough or stopped picture).
    finished: bool,
}

/// The open Render window.
pub struct RenderWindow {
    /// The settings.
    pub choices: Choices,
    job: Option<Job>,
    shot: Option<Shot>,
    texture: Option<egui::TextureHandle>,
    texture_stale: bool,
    note: String,
}

impl RenderWindow {
    fn new() -> Self {
        RenderWindow {
            choices: Choices::default(),
            job: None,
            shot: None,
            texture: None,
            texture_stale: false,
            note: String::new(),
        }
    }

    /// Is a render running?
    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    /// The picture on show: size, samples per pixel held, all passes done.
    #[cfg(test)]
    pub fn picture(&self) -> Option<(usize, usize, usize, bool)> {
        self.shot
            .as_ref()
            .map(|s| (s.image.width, s.image.height, s.samples, s.finished))
    }

    /// Takes what the render thread has sent. Returns a line for the
    /// status bar when the render ended.
    fn drain(&mut self) -> Option<String> {
        let mut said = None;
        while let Some(job) = &self.job {
            match job.rx.try_recv() {
                Ok(m) => said = self.apply(m).or(said),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.job = None;
                    self.note = "The render stopped without a picture".into();
                    said = Some("Render: the render thread stopped unexpectedly".into());
                }
            }
        }
        said
    }

    /// Takes one message; the status line when it ended the render.
    fn apply(&mut self, msg: Msg) -> Option<String> {
        match msg {
            Msg::Pass { image, samples } => {
                if let Some(job) = &self.job {
                    self.shot = Some(Shot {
                        image,
                        samples,
                        request: job.request,
                        look: job.look,
                        seconds: job.started.elapsed().as_secs_f64(),
                        finished: false,
                    });
                    self.texture_stale = true;
                }
                None
            }
            Msg::End { finished, seconds } => {
                self.job = None;
                if finished && let Some(s) = &mut self.shot {
                    s.finished = true;
                    s.seconds = seconds;
                    self.note.clear();
                    Some(format!(
                        "Render finished: {} × {} px, {} samples, {:.1} s",
                        s.image.width, s.image.height, s.samples, seconds
                    ))
                } else {
                    None
                }
            }
        }
    }

    /// Cancels the running render, keeping the latest picture it sent.
    /// Returns the render thread, which ends within a pixel's work.
    fn stop(&mut self) -> Option<JoinHandle<()>> {
        self.drain();
        let job = self.job.take()?;
        job.control.cancel();
        job.handle
    }

    /// Uploads the picture on show when it changed.
    fn refresh_texture(&mut self, ctx: &egui::Context) {
        if !self.texture_stale {
            return;
        }
        self.texture_stale = false;
        let Some(shot) = &self.shot else {
            return;
        };
        let side = ctx.input(|i| i.max_texture_side).clamp(256, 2048);
        let image = preview(&shot.image, side);
        match &mut self.texture {
            Some(t) => t.set(image, egui::TextureOptions::LINEAR),
            None => {
                self.texture =
                    Some(ctx.load_texture("render_preview", image, egui::TextureOptions::LINEAR));
            }
        }
    }
}

/// The picture as an egui image, shrunk by whole factors to fit a texture
/// of `max_side` pixels (a 4K render is far larger than the window shows).
fn preview(image: &Image, max_side: usize) -> egui::ColorImage {
    let (w, h) = (image.width, image.height);
    let k = w.max(h).div_ceil(max_side.max(1)).max(1);
    if k == 1 {
        return egui::ColorImage::from_rgba_unmultiplied([w, h], &image.rgba);
    }
    let (pw, ph) = (w.div_ceil(k), h.div_ceil(k));
    let mut rgba = Vec::with_capacity(pw * ph * 4);
    for py in 0..ph {
        for px in 0..pw {
            let mut sum = [0u32; 4];
            let mut n = 0u32;
            for y in py * k..((py + 1) * k).min(h) {
                for x in px * k..((px + 1) * k).min(w) {
                    let i = (y * w + x) * 4;
                    for (s, v) in sum.iter_mut().zip(&image.rgba[i..i + 4]) {
                        *s += *v as u32;
                    }
                    n += 1;
                }
            }
            rgba.extend(sum.map(|s| (s / n) as u8));
        }
    }
    egui::ColorImage::from_rgba_unmultiplied([pw, ph], &rgba)
}

/// Opens the Render window (it does not start a render: the size and
/// quality come first).
pub fn open(app: &mut CadApp) {
    if app.render_window.is_none() {
        app.render_window = Some(RenderWindow::new());
    }
    app.status = if has_visible_bodies(app) {
        "Render: pick a size and quality, then Render".into()
    } else {
        "Render: there is nothing to render, show a body first".into()
    };
}

/// Closes the window, cancelling a render that is running.
pub fn close(app: &mut CadApp) {
    if let Some(mut w) = app.render_window.take() {
        let was_running = w.running();
        w.stop();
        if was_running {
            app.status = "Render cancelled".into();
        }
    }
}

fn has_visible_bodies(app: &CadApp) -> bool {
    let doc = &app.session.document;
    app.scene.bodies.keys().any(|id| !doc.is_body_hidden(*id))
}

/// The visible bodies as the viewport shows them (its meshes), with their
/// appearances, in a fixed order.
fn scene_of(app: &CadApp) -> RenderScene {
    let doc = &app.session.document;
    let mut ids: Vec<_> = app
        .scene
        .bodies
        .keys()
        .copied()
        .filter(|id| !doc.is_body_hidden(*id))
        .collect();
    ids.sort();
    RenderScene::new(
        ids.into_iter()
            .map(|id| (app.scene.bodies[&id].mesh.clone(), material_of(doc, id)))
            .collect(),
    )
}

/// Starts a render with the window's settings from the current view.
pub fn start(app: &mut CadApp) -> bool {
    let Some(w) = &app.render_window else {
        return false;
    };
    let request = w.choices.request();
    start_request(app, request)
}

/// Starts a render of `request`, replacing a running one.
pub(crate) fn start_request(app: &mut CadApp, request: Request) -> bool {
    let scene = scene_of(app);
    if scene.is_empty() {
        app.status = "Render: there is nothing to render".into();
        return false;
    }
    let look = (app.camera.forward(), app.camera.up());
    let Some(w) = app.render_window.as_mut() else {
        return false;
    };
    w.stop();
    let control = Arc::new(Control::new());
    let (tx, rx) = channel();
    let opts = TraceOptions {
        width: request.width,
        height: request.height,
        view: View {
            forward: look.0,
            up: look.1,
        },
        samples: request.samples,
        ground: request.ground,
        ..Default::default()
    };
    let passes = cad_render::pass_schedule(request.samples);
    let c = control.clone();
    let spawned = std::thread::Builder::new()
        .name("render".into())
        .spawn(move || {
            let start = Instant::now();
            // One core stays free for the interface.
            let threads = std::thread::available_parallelism()
                .map_or(2, |n| n.get())
                .saturating_sub(1)
                .max(1);
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .ok();
            let run = || {
                scene.trace_progressive(&opts, &passes, &c, |image, samples| {
                    let _ = tx.send(Msg::Pass { image, samples });
                })
            };
            let finished = match &pool {
                Some(pool) => pool.install(run),
                None => run(),
            };
            let _ = tx.send(Msg::End {
                finished,
                seconds: start.elapsed().as_secs_f64(),
            });
        });
    match spawned {
        Ok(handle) => {
            w.job = Some(Job {
                rx,
                control,
                handle: Some(handle),
                request,
                look,
                started: Instant::now(),
            });
            w.note.clear();
            app.status = "Rendering…".into();
            true
        }
        Err(e) => {
            app.status = format!("Render: cannot start the render thread: {e}");
            false
        }
    }
}

/// Stops the running render, keeping its latest picture.
pub fn stop(app: &mut CadApp) {
    let Some(w) = app.render_window.as_mut() else {
        return;
    };
    if let Some(job) = &w.job {
        let samples = w.shot.as_ref().map_or(0, |s| s.samples);
        let total = job.request.samples;
        w.stop();
        w.note = format!("Stopped at {samples} of {total} samples");
        app.status = "Render stopped".into();
    }
}

/// Save PNG…: asks where, then writes the picture on show.
pub fn save(app: &mut CadApp) {
    if app
        .render_window
        .as_ref()
        .and_then(|w| w.shot.as_ref())
        .is_none()
    {
        app.status = "Render: there is no picture to save yet".into();
        return;
    }
    if !app.native_dialog_allowed("Save PNG") {
        return;
    }
    let Some(path) = rfd::FileDialog::new()
        .add_filter("PNG", &["png"])
        .set_file_name("render.png")
        .save_file()
    else {
        return;
    };
    save_to(app, &path);
}

/// Writes the picture on show to `path` as it is: the pixels the window
/// shows, not a new render.
pub(crate) fn save_to(app: &mut CadApp, path: &Path) -> bool {
    let Some(shot) = app.render_window.as_ref().and_then(|w| w.shot.as_ref()) else {
        app.status = "Render: there is no picture to save yet".into();
        return false;
    };
    let (w, h) = (shot.image.width, shot.image.height);
    match std::fs::write(path, shot.image.to_png()) {
        Ok(()) => {
            app.status = format!("Render saved to {} ({w} × {h})", path.display());
            true
        }
        Err(e) => {
            app.status = format!("Render: cannot write {}: {e}", path.display());
            false
        }
    }
}

/// What the window asks for, done once it is drawn.
enum Act {
    Render,
    Stop,
    Save,
    Close,
}

/// Shows the window (each frame) and picks up what the render thread sent.
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    let Some(mut w) = app.render_window.take() else {
        return;
    };
    if let Some(said) = w.drain() {
        app.status = said;
    }
    w.refresh_texture(ctx);
    let nothing = !has_visible_bodies(app);
    let look = (app.camera.forward(), app.camera.up());
    // Top right of the viewport, in the column of the windows open before
    // it (`crate::dock`).
    let corner = crate::dock::place(app, ctx, crate::dock::Slot::Render, "render_window");
    let before = w.choices.request();
    let mut open = true;
    let mut act = None;
    egui::Window::new("Render")
        .id(egui::Id::new("render_window"))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(560.0)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .show(ctx, |ui| w.ui(ui, nothing, look, &mut act));
    // A change of settings ends the render they no longer describe.
    if w.choices.request() != before && w.job.is_some() {
        w.stop();
        w.note = "Stopped: the settings changed. Render again to use them".into();
        app.status = "Render stopped: the settings changed".into();
    }
    if w.running() {
        ctx.request_repaint_after(Duration::from_millis(50));
    }
    app.render_window = Some(w);
    match act {
        Some(Act::Render) => {
            start(app);
        }
        Some(Act::Stop) => stop(app),
        Some(Act::Save) => save(app),
        Some(Act::Close) => close(app),
        None => {}
    }
    if !open {
        close(app);
    }
}

impl RenderWindow {
    fn ui(&mut self, ui: &mut egui::Ui, nothing: bool, look: Look, act: &mut Option<Act>) {
        egui::Grid::new("render_settings")
            .num_columns(2)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                ui.label("Size");
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("render_size")
                        .selected_text(self.choices.size.label())
                        .show_ui(ui, |ui| {
                            for p in SizePreset::ALL {
                                ui.selectable_value(&mut self.choices.size, p, p.label());
                            }
                        });
                    if self.choices.size == SizePreset::Custom {
                        for (i, side) in self.choices.custom.iter_mut().enumerate() {
                            if i == 1 {
                                ui.label("×");
                            }
                            ui.add(egui::DragValue::new(side).range(SIDE).suffix(" px"));
                        }
                    }
                });
                ui.end_row();
                ui.label("Quality");
                ui.horizontal(|ui| {
                    for q in Quality::ALL {
                        let r = ui
                            .selectable_value(&mut self.choices.quality, q, q.label())
                            .on_hover_text(format!("{} samples per pixel", q.samples()));
                        crate::ui::mark(ui, ("render_window", q.label()), r.rect);
                    }
                });
                ui.end_row();
                ui.label("Ground");
                ui.checkbox(&mut self.choices.ground, "Shadows on a ground plane")
                    .on_hover_text("A plane under the bodies that catches their shadows");
                ui.end_row();
            });
        ui.add_space(4.0);
        self.picture_area(ui);
        ui.add_space(2.0);
        self.status_lines(ui, nothing, look);
        ui.separator();
        ui.horizontal(|ui| {
            let running = self.running();
            let label = if running {
                "Stop"
            } else if self.shot.is_some() {
                "Re-render"
            } else {
                "Render"
            };
            let hover = if running {
                "Stop refining and keep the picture so far"
            } else {
                "Render the visible bodies from the current view"
            };
            let b = ui
                .add_enabled(running || !nothing, egui::Button::new(label))
                .on_hover_text(hover);
            crate::ui::mark(ui, ("render_window", "primary"), b.rect);
            if b.clicked() {
                *act = Some(if running { Act::Stop } else { Act::Render });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let c = ui.button("Close").on_hover_text("Close the window");
                crate::ui::mark(ui, ("render_window", "close"), c.rect);
                if c.clicked() {
                    *act = Some(Act::Close);
                }
                let s = ui
                    .add_enabled(self.shot.is_some(), egui::Button::new("Save PNG…"))
                    .on_hover_text("Save the picture shown here, exactly as it is");
                crate::ui::mark(ui, ("render_window", "save"), s.rect);
                if s.clicked() {
                    *act = Some(Act::Save);
                }
            });
        });
    }

    /// The picture (or a frame of its shape), scaled to fit.
    fn picture_area(&self, ui: &mut egui::Ui) {
        let ppp = ui.ctx().pixels_per_point();
        let avail = ui.available_width();
        let max_h = (ui.ctx().content_rect().height() * 0.5).clamp(200.0, 640.0);
        let (iw, ih) = match &self.shot {
            Some(s) => (s.image.width, s.image.height),
            None => {
                let r = self.choices.request();
                (r.width, r.height)
            }
        };
        let scale = (avail / iw as f32).min(max_h / ih as f32).min(1.0 / ppp);
        let size = egui::vec2(iw as f32 * scale, ih as f32 * scale);
        let (frame, _) = ui.allocate_exact_size(egui::vec2(avail, size.y), egui::Sense::hover());
        let painter = ui.painter_at(frame);
        painter.rect_filled(frame, 4.0, egui::Color32::from_gray(30));
        let rect = egui::Rect::from_center_size(frame.center(), size);
        crate::ui::mark(ui, ("render_window", "picture"), rect);
        match (&self.shot, &self.texture) {
            (Some(_), Some(t)) => {
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                painter.image(t.id(), rect, uv, egui::Color32::WHITE);
            }
            _ => {
                painter.rect_stroke(
                    rect,
                    2.0,
                    egui::Stroke::new(1.0, egui::Color32::from_gray(80)),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Press Render to see the picture here",
                    egui::FontId::proportional(13.0),
                    ui.visuals().weak_text_color(),
                );
            }
        }
    }

    /// Progress, what the picture is, and why it may be out of date.
    fn status_lines(&self, ui: &mut egui::Ui, nothing: bool, look: Look) {
        if let Some(job) = &self.job {
            let taken = self.shot.as_ref().map_or(0, |s| s.samples);
            ui.add(
                egui::ProgressBar::new(job.control.progress())
                    .show_percentage()
                    .text(format!(
                        "Rendering {} of {} samples, {:.0} s",
                        taken,
                        job.request.samples,
                        job.started.elapsed().as_secs_f64()
                    )),
            );
        } else if let Some(s) = &self.shot {
            let what = if s.finished {
                format!(
                    "{} × {} px, {} samples, {:.1} s",
                    s.image.width, s.image.height, s.samples, s.seconds
                )
            } else {
                format!(
                    "{} × {} px, stopped at {} of {} samples",
                    s.image.width, s.image.height, s.samples, s.request.samples
                )
            };
            ui.label(egui::RichText::new(what).weak());
            if s.request != self.choices.request() {
                ui.label(
                    egui::RichText::new("The settings have changed since this picture.")
                        .weak()
                        .small(),
                );
            } else if !same_look(s.look, look) {
                ui.label(
                    egui::RichText::new("The view has moved since this picture.")
                        .weak()
                        .small(),
                );
            }
        }
        if nothing {
            ui.colored_label(
                egui::Color32::from_rgb(255, 170, 60),
                "There is nothing to render: show a body first.",
            );
        }
        if !self.note.is_empty() {
            ui.label(egui::RichText::new(&self.note).weak().small());
        }
    }
}

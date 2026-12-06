//! Test-only headless harness for the egui user interface.
//!
//! [`Headless`] runs egui passes in a detached [`egui::Context`] (no window,
//! no GPU, no display), optionally feeding it input events, and rasterises
//! what was painted on the CPU so toolbar buttons, icons and whole frames of
//! the application can be inspected and saved as PNG. [`app`] builds the real
//! [`CadApp`] the same way, without a render state, so tests drive the actual
//! UI code. Vertex colours, feathered edges and image textures are honoured;
//! the result is close to what the wgpu backend shows without MSAA. GPU paint
//! callbacks (the 3D viewport itself) are skipped, unless a test turns on
//! [`draw_viewport`]: then the frames the application builds are captured
//! and drawn by a small CPU rasteriser ([`viewport`]: shaded bodies, the
//! highlight tints, edges and lines), close enough to see colours and
//! shapes.
//!
//! Tests that dump images do so only when `DEUTERIUMCAD_PREVIEW_DIR` names a
//! directory, e.g. `DEUTERIUMCAD_PREVIEW_DIR=target/preview cargo test -p cad-app preview`
//! (a relative path is taken from the workspace root).

use crate::app::CadApp;
use egui::epaint::{Mesh, Primitive};
use egui::{Color32, ImageData, Pos2, Rect, TextureId, Vec2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub mod viewport;
pub use viewport::draw_viewport;

/// Directory for image dumps, when requested through the environment.
pub fn output_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("DEUTERIUMCAD_PREVIEW_DIR")?);
    // Tests run in the crate directory; a relative path means "from the workspace root".
    let dir = if dir.is_relative() {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(dir)
    } else {
        dir
    };
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// An RGBA8 picture.
pub struct Image {
    /// Width in physical pixels.
    pub width: usize,
    /// Height in physical pixels.
    pub height: usize,
    /// Row-major RGBA bytes.
    pub rgba: Vec<u8>,
}

impl Image {
    /// Colour of one pixel.
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.width + x) * 4;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }

    /// The sub-image at `x`, `y` (physical pixels), clamped to the picture.
    pub fn crop(&self, x: usize, y: usize, width: usize, height: usize) -> Image {
        let (x, y) = (x.min(self.width), y.min(self.height));
        let (width, height) = (width.min(self.width - x), height.min(self.height - y));
        let mut rgba = Vec::with_capacity(width * height * 4);
        for row in y..y + height {
            let start = (row * self.width + x) * 4;
            rgba.extend_from_slice(&self.rgba[start..start + width * 4]);
        }
        Image {
            width,
            height,
            rgba,
        }
    }

    /// Writes a PNG, enlarging every pixel to `zoom` × `zoom`.
    pub fn save_png(&self, path: &Path, zoom: usize) {
        let zoom = zoom.max(1);
        let (w, h) = (self.width * zoom, self.height * zoom);
        let mut data = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let i = ((y / zoom) * self.width + x / zoom) * 4;
                data.extend_from_slice(&self.rgba[i..i + 4]);
            }
        }
        let file = std::fs::File::create(path).expect("create png");
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("png header");
        writer.write_image_data(&data).expect("png data");
    }
}

/// A CPU texture; the font atlas also holds the white texel solid shapes sample.
#[derive(Default)]
struct Atlas {
    size: [usize; 2],
    pixels: Vec<Color32>,
}

impl Atlas {
    fn apply(&mut self, image: &ImageData, pos: Option<[usize; 2]>) {
        let ImageData::Color(img) = image;
        match pos {
            None => {
                self.size = img.size;
                self.pixels = img.pixels.clone();
            }
            Some([x0, y0]) => {
                for row in 0..img.size[1] {
                    let dst = (y0 + row) * self.size[0] + x0;
                    let src = row * img.size[0];
                    self.pixels[dst..dst + img.size[0]]
                        .copy_from_slice(&img.pixels[src..src + img.size[0]]);
                }
            }
        }
    }

    /// Bilinear sample (premultiplied, 0..1) at normalised coordinates.
    fn sample(&self, uv: Pos2) -> [f32; 4] {
        let [w, h] = self.size;
        if w == 0 || h == 0 {
            return [1.0; 4];
        }
        let x = uv.x * w as f32 - 0.5;
        let y = uv.y * h as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let texel = |xi: f32, yi: f32| {
            let xi = (xi.max(0.0) as usize).min(w - 1);
            let yi = (yi.max(0.0) as usize).min(h - 1);
            premultiplied(self.pixels[yi * w + xi])
        };
        let (a, b, c, d) = (
            texel(x0, y0),
            texel(x0 + 1.0, y0),
            texel(x0, y0 + 1.0),
            texel(x0 + 1.0, y0 + 1.0),
        );
        std::array::from_fn(|i| {
            (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy
        })
    }
}

fn premultiplied(c: Color32) -> [f32; 4] {
    [
        c.r() as f32 / 255.0,
        c.g() as f32 / 255.0,
        c.b() as f32 / 255.0,
        c.a() as f32 / 255.0,
    ]
}

/// Premultiplied RGBA canvas, 0..1.
pub(crate) struct Canvas {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) px: Vec<[f32; 4]>,
}

impl Canvas {
    fn mesh(&mut self, clip: Rect, mesh: &Mesh, atlas: &Atlas, ppp: f32) {
        let edge = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
            (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
        };
        for tri in mesh.indices.as_chunks::<3>().0 {
            let v = [
                &mesh.vertices[tri[0] as usize],
                &mesh.vertices[tri[1] as usize],
                &mesh.vertices[tri[2] as usize],
            ];
            let p = v.map(|v| (v.pos.x * ppp, v.pos.y * ppp));
            let area = edge(p[0], p[1], p[2]);
            if area.abs() < 1e-9 {
                continue;
            }
            let lo = |f: fn(&(f32, f32)) -> f32, lim: f32| {
                p.iter().map(f).fold(f32::MAX, f32::min).max(lim * ppp)
            };
            let hi = |f: fn(&(f32, f32)) -> f32, lim: f32| {
                p.iter().map(f).fold(f32::MIN, f32::max).min(lim * ppp)
            };
            let x_range = (lo(|q| q.0, clip.min.x).floor().max(0.0) as usize)
                ..(hi(|q| q.0, clip.max.x).ceil().max(0.0) as usize).min(self.width);
            let y_range = (lo(|q| q.1, clip.min.y).floor().max(0.0) as usize)
                ..(hi(|q| q.1, clip.max.y).ceil().max(0.0) as usize).min(self.height);
            let colors = v.map(|v| premultiplied(v.color));
            for y in y_range {
                for x in x_range.clone() {
                    let c = (x as f32 + 0.5, y as f32 + 0.5);
                    let w0 = edge(p[1], p[2], c) / area;
                    let w1 = edge(p[2], p[0], c) / area;
                    let w2 = edge(p[0], p[1], c) / area;
                    if w0 < -1e-5 || w1 < -1e-5 || w2 < -1e-5 {
                        continue;
                    }
                    let uv = Pos2::new(
                        w0 * v[0].uv.x + w1 * v[1].uv.x + w2 * v[2].uv.x,
                        w0 * v[0].uv.y + w1 * v[1].uv.y + w2 * v[2].uv.y,
                    );
                    let tex = atlas.sample(uv);
                    let src: [f32; 4] = std::array::from_fn(|i| {
                        (w0 * colors[0][i] + w1 * colors[1][i] + w2 * colors[2][i]) * tex[i]
                    });
                    let dst = &mut self.px[y * self.width + x];
                    for (d, s) in dst.iter_mut().zip(src) {
                        *d = s + *d * (1.0 - src[3]);
                    }
                }
            }
        }
    }
}

/// A detached egui context that runs passes and rasterises them.
pub struct Headless {
    /// The context passes run in.
    pub ctx: egui::Context,
    size: Vec2,
    ppp: f32,
    bg: Color32,
    atlases: HashMap<TextureId, Atlas>,
    retired_textures: Vec<TextureId>,
    time: f64,
    /// The commands the passes sent to the window (close, maximize, drag…),
    /// oldest first; tests clear it.
    pub viewport_commands: Vec<egui::ViewportCommand>,
}

impl Headless {
    /// A context for a screen of `size` points at `ppp` pixels per point.
    pub fn new(size: Vec2, ppp: f32) -> Self {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(ppp);
        Self {
            ctx,
            size,
            ppp,
            bg: Color32::from_rgb(36, 38, 42),
            atlases: HashMap::new(),
            retired_textures: Vec::new(),
            time: 0.0,
            viewport_commands: Vec::new(),
        }
    }

    /// Sets the colour pictures start from (the application's panel colour by default).
    pub fn with_background(mut self, bg: Color32) -> Self {
        self.bg = bg;
        self
    }

    /// Runs one pass with `events` as input and returns what was painted.
    fn pass(
        &mut self,
        events: Vec<egui::Event>,
        mut add_contents: impl FnMut(&mut egui::Ui),
    ) -> egui::FullOutput {
        for id in self.retired_textures.drain(..) {
            self.atlases.remove(&id);
        }
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(input, |ui| add_contents(ui));
        for v in out.viewport_output.values() {
            self.viewport_commands.extend(v.commands.iter().cloned());
        }
        for (id, deltas) in std::mem::take(&mut out.textures_delta.set) {
            let atlas = self.atlases.entry(id).or_default();
            for delta in deltas {
                atlas.apply(&delta.image, delta.pos);
            }
        }
        self.retired_textures = std::mem::take(&mut out.textures_delta.free)
            .into_iter()
            .collect();
        out
    }

    /// Runs one pass without drawing a picture (faster; use between frames
    /// that only need to settle layout or deliver input).
    pub fn run_with(&mut self, events: Vec<egui::Event>, add_contents: impl FnMut(&mut egui::Ui)) {
        self.pass(events, add_contents)
            .drop_without_applying_deltas();
    }

    /// Runs one pass with `events` as input and returns the picture.
    pub fn frame_with(
        &mut self,
        events: Vec<egui::Event>,
        add_contents: impl FnMut(&mut egui::Ui),
    ) -> Image {
        let mut out = self.pass(events, add_contents);
        let prims = self
            .ctx
            .tessellate(std::mem::take(&mut out.shapes), out.pixels_per_point);
        out.drop_without_applying_deltas();
        let (width, height) = (
            (self.size.x * self.ppp).ceil() as usize,
            (self.size.y * self.ppp).ceil() as usize,
        );
        let mut canvas = Canvas {
            width,
            height,
            px: vec![premultiplied(self.bg); width * height],
        };
        for prim in &prims {
            match &prim.primitive {
                Primitive::Mesh(mesh) => {
                    if let Some(atlas) = self.atlases.get(&mesh.texture_id) {
                        canvas.mesh(prim.clip_rect, mesh, atlas, self.ppp);
                    }
                }
                // The 3D viewport, when this thread captures it
                // ([`draw_viewport`]).
                Primitive::Callback(cb) => viewport::paint(&mut canvas, cb.rect, self.ppp),
            }
        }
        let rgba = canvas
            .px
            .iter()
            .flat_map(|p| p.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8))
            .collect();
        Image {
            width,
            height,
            rgba,
        }
    }

    /// Runs one pass without input and returns the picture.
    pub fn frame(&mut self, add_contents: impl FnMut(&mut egui::Ui)) -> Image {
        self.frame_with(Vec::new(), add_contents)
    }

    /// Runs one pass of the real application UI.
    pub fn app_frame(&mut self, app: &mut CadApp) -> Image {
        self.app_frame_with(app, Vec::new())
    }

    /// Runs one pass of the real application UI with input events.
    pub fn app_frame_with(&mut self, app: &mut CadApp, events: Vec<egui::Event>) -> Image {
        let mut frame = eframe::Frame::_new_kittest();
        self.frame_with(events, |ui| eframe::App::ui(app, ui, &mut frame))
    }

    /// Runs one pass of the real application UI with input events and returns
    /// the strings it painted: for tests that read what a menu or a panel
    /// says, and in which colour.
    pub fn app_texts_with(
        &mut self,
        app: &mut CadApp,
        events: Vec<egui::Event>,
    ) -> Vec<PaintedText> {
        let mut frame = eframe::Frame::_new_kittest();
        let out = self.pass(events, |ui| eframe::App::ui(app, ui, &mut frame));
        let texts = painted_texts(&out.shapes);
        out.drop_without_applying_deltas();
        texts
    }

    /// Runs one pass of the real application UI with input events and returns
    /// the triangle meshes it painted (fills such as a sketch profile's
    /// hover and selection tints).
    pub fn app_meshes_with(
        &mut self,
        app: &mut CadApp,
        events: Vec<egui::Event>,
    ) -> Vec<PaintedMesh> {
        let mut frame = eframe::Frame::_new_kittest();
        let out = self.pass(events, |ui| eframe::App::ui(app, ui, &mut frame));
        let meshes = painted_meshes(&out.shapes);
        out.drop_without_applying_deltas();
        meshes
    }

    /// Runs `n` passes of the application UI (enough for areas and windows,
    /// which are sized from the previous frame, to settle).
    pub fn settle(&mut self, app: &mut CadApp, n: usize) {
        for _ in 0..n {
            let mut frame = eframe::Frame::_new_kittest();
            self.run_with(Vec::new(), |ui| eframe::App::ui(app, ui, &mut frame));
        }
    }
}

/// A string that a pass painted.
#[derive(Clone, Debug)]
pub struct PaintedText {
    /// What it says.
    pub text: String,
    /// Where it was painted, in points.
    pub rect: Rect,
    /// The colour of its glyphs.
    pub color: Color32,
}

/// The strings among `shapes`.
fn painted_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<PaintedText> {
    fn walk(shape: &egui::epaint::Shape, out: &mut Vec<PaintedText>) {
        match shape {
            egui::epaint::Shape::Text(t) => {
                let color = t.override_text_color.unwrap_or_else(|| {
                    match t.galley.job.sections.first().map(|s| s.format.color) {
                        Some(c) if c != Color32::PLACEHOLDER => c,
                        _ => t.fallback_color,
                    }
                });
                out.push(PaintedText {
                    text: t.galley.text().to_string(),
                    rect: t.visual_bounding_rect(),
                    color,
                });
            }
            egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for s in shapes {
        walk(&s.shape, &mut out);
    }
    out
}

/// A triangle mesh that a pass painted.
#[derive(Clone, Debug)]
pub struct PaintedMesh {
    /// The colour of its vertices, when they all have the same.
    pub color: Option<Color32>,
    /// Its bounding box, in points.
    pub rect: Rect,
    /// How many triangles it has.
    pub triangles: usize,
}

/// The triangle meshes among `shapes` (tessellated strokes and text are
/// other shapes).
pub fn painted_meshes(shapes: &[egui::epaint::ClippedShape]) -> Vec<PaintedMesh> {
    fn walk(shape: &egui::epaint::Shape, out: &mut Vec<PaintedMesh>) {
        match shape {
            egui::epaint::Shape::Mesh(m) => {
                let mut rect = Rect::NOTHING;
                for v in &m.vertices {
                    rect.extend_with(v.pos);
                }
                let first = m.vertices.first().map(|v| v.color);
                let color = first.filter(|c| m.vertices.iter().all(|v| v.color == *c));
                out.push(PaintedMesh {
                    color,
                    rect,
                    triangles: m.indices.len() / 3,
                });
            }
            egui::epaint::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for s in shapes {
        walk(&s.shape, &mut out);
    }
    out
}

/// The real application without a window or GPU render state, and the
/// headless context to run it in: `size` points at `ppp` pixels per point.
pub fn app(size: Vec2, ppp: f32) -> (Headless, CadApp) {
    let headless = Headless::new(size, ppp);
    let cc = eframe::CreationContext::_new_kittest(headless.ctx.clone());
    let app = CadApp::new(&cc, None, None, None);
    (headless, app)
}

/// Screen size the application is tested at: the default window.
pub const SCREEN: Vec2 = egui::vec2(1480.0, 920.0);

/// The application at `ppp` pixels per point on a [`SCREEN`]-sized screen,
/// after a few frames so that panels and windows have settled.
pub fn new_app(ppp: f32) -> (Headless, CadApp) {
    let (mut h, mut app) = app(SCREEN, ppp);
    h.settle(&mut app, 3);
    (h, app)
}

/// Starts a sketch on the XY plane, which also shows the properties panel.
pub fn enter_sketch(h: &mut Headless, app: &mut CadApp) {
    app.run("sketch.create", serde_json::json!({"plane": "XY"}))
        .unwrap();
    app.enter_sketch_view();
    h.settle(app, 3);
}

/// Pointer movement to a position in points.
pub fn pointer_move(x: f32, y: f32) -> egui::Event {
    egui::Event::PointerMoved(egui::pos2(x, y))
}

/// Primary button press or release at a position in points.
pub fn pointer_button(x: f32, y: f32, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: egui::pos2(x, y),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn image_texture_is_distinct_from_the_font_atlas() {
    let mut h = Headless::new(egui::vec2(100.0, 100.0), 1.0);
    let color = Color32::from_rgb(220, 30, 130);
    let texture = h.ctx.load_texture(
        "preview_image",
        egui::ColorImage::new([2, 2], vec![color; 4]),
        egui::TextureOptions::LINEAR,
    );
    let mut rect = Rect::NOTHING;
    let image = h.frame(|ui| {
        rect = ui.image((texture.id(), egui::vec2(32.0, 32.0))).rect;
        ui.label("Font atlas");
    });
    let at = rect.center();
    assert_eq!(image.pixel(at.x as usize, at.y as usize), color.to_array());
}

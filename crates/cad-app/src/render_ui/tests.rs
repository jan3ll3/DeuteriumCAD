//! The Render window, driven headless: the button opens it, a tiny render
//! completes (the tests wait on the render thread's own messages, never on
//! the clock), the window holds the picture, saving writes those pixels,
//! and closing or changing the settings cancels.

use super::*;
use crate::headless::{Headless, new_app, pointer_button, pointer_move};
use crate::ui::marked;
use serde_json::json;

fn app_with_box() -> (Headless, CadApp) {
    let (mut h, mut app) = new_app(1.0);
    app.run(
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [10, 10, 10]}),
    )
    .unwrap();
    h.settle(&mut app, 2);
    (h, app)
}

fn open_window(app: &mut CadApp) {
    crate::ui::run_action(app, crate::ui_design::RENDER.action);
}

fn window(app: &mut CadApp) -> &mut RenderWindow {
    app.render_window.as_mut().expect("the Render window")
}

fn tiny() -> Request {
    Request {
        width: 48,
        height: 32,
        samples: 2,
        ground: true,
    }
}

/// A render that cannot end before the test cancels it.
fn endless() -> Request {
    Request {
        width: 48,
        height: 32,
        samples: 1 << 20,
        ground: true,
    }
}

/// Takes the render thread's next message and applies it.
fn next_message(app: &mut CadApp) {
    let w = window(app);
    let msg = w
        .job
        .as_ref()
        .expect("a render is running")
        .rx
        .recv()
        .expect("the render thread ends with a message");
    if let Some(said) = w.apply(msg) {
        app.status = said;
    }
}

/// Waits for the render to end: the messages arrive in order, the last one
/// is `End`.
fn wait(app: &mut CadApp) {
    while window(app).job.is_some() {
        next_message(app);
    }
}

fn click(h: &mut Headless, app: &mut CadApp, key: &str) {
    let c = marked(&h.ctx, ("render_window", key))
        .unwrap_or_else(|| panic!("nothing marked {key}: {}", app.status))
        .center();
    h.app_frame_with(app, vec![pointer_move(c.x, c.y)]);
    h.app_frame_with(app, vec![pointer_button(c.x, c.y, true)]);
    h.app_frame_with(app, vec![pointer_button(c.x, c.y, false)]);
    h.settle(app, 2);
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "deuteriumcad-render-window-{name}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn painted(h: &mut Headless, app: &mut CadApp) -> Vec<String> {
    h.app_texts_with(app, vec![])
        .into_iter()
        .map(|t| t.text)
        .collect()
}

#[test]
fn the_render_button_opens_the_window_and_renders_nothing_yet() {
    let (mut h, mut app) = app_with_box();
    assert!(app.render_window.is_none());
    open_window(&mut app);
    assert!(app.render_window.is_some());
    assert!(!window(&mut app).running());
    assert!(window(&mut app).picture().is_none());
    // No file dialog: it is a window.
    assert!(!app.status.contains("file dialogs"), "{}", app.status);
    h.settle(&mut app, 3);
    let texts = painted(&mut h, &mut app);
    for want in ["Render", "Size", "Quality", "Ground", "Close", "Save PNG…"] {
        assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
    }
    // Pressing the button again leaves the window as it is.
    window(&mut app).choices.quality = Quality::High;
    open_window(&mut app);
    assert_eq!(window(&mut app).choices.quality, Quality::High);
}

#[test]
fn the_choices_make_the_request() {
    let mut c = Choices::default();
    assert_eq!(
        c.request(),
        Request {
            width: 1280,
            height: 800,
            samples: 96,
            ground: true
        }
    );
    c.size = SizePreset::Uhd;
    c.quality = Quality::High;
    c.ground = false;
    assert_eq!(
        c.request(),
        Request {
            width: 3840,
            height: 2160,
            samples: 384,
            ground: false
        }
    );
    c.size = SizePreset::Square;
    c.quality = Quality::Draft;
    assert_eq!((c.request().width, c.request().height), (1024, 1024));
    assert_eq!(c.request().samples, 16);
    c.size = SizePreset::Custom;
    c.custom = [5, 100_000];
    assert_eq!((c.request().width, c.request().height), (16, 4096));
}

#[test]
fn a_tiny_render_completes_and_the_window_holds_the_picture() {
    let (mut h, mut app) = app_with_box();
    open_window(&mut app);
    assert!(start_request(&mut app, tiny()));
    assert_eq!(app.status, "Rendering…");
    assert!(window(&mut app).running());
    wait(&mut app);
    assert!(!window(&mut app).running());
    // 48 × 32 pixels, both samples in, all passes done.
    assert_eq!(window(&mut app).picture(), Some((48, 32, 2, true)));
    assert!(app.status.starts_with("Render finished"), "{}", app.status);
    let shot = window(&mut app).shot.as_ref().unwrap();
    assert_eq!(shot.image.rgba.len(), 48 * 32 * 4);
    // The picture shows the box over the sky: the middle is not the corner.
    assert_ne!(shot.image.pixel(24, 16), shot.image.pixel(0, 0));
    // The window shows it as a texture of the same size.
    h.settle(&mut app, 2);
    let tex = window(&mut app).texture.as_ref().expect("a texture");
    assert_eq!(tex.size(), [48, 32]);
    assert!(marked(&h.ctx, ("render_window", "picture")).is_some());
}

#[test]
fn the_picture_refines_pass_by_pass_to_the_one_pass_picture() {
    let (_h, mut app) = app_with_box();
    open_window(&mut app);
    let request = Request {
        samples: 7,
        ..tiny()
    };
    assert!(start_request(&mut app, request));
    // The first message is the rough picture of one sample.
    next_message(&mut app);
    assert_eq!(window(&mut app).picture(), Some((48, 32, 1, false)));
    assert!(window(&mut app).running());
    wait(&mut app);
    assert_eq!(window(&mut app).picture(), Some((48, 32, 7, true)));
    // Same pixels as a render in one pass from the same view.
    let look = (app.camera.forward(), app.camera.up());
    let once = scene_of(&app).trace(&TraceOptions {
        width: 48,
        height: 32,
        view: View {
            forward: look.0,
            up: look.1,
        },
        samples: 7,
        ..Default::default()
    });
    assert!(window(&mut app).shot.as_ref().unwrap().image == once);
}

#[test]
fn render_again_replaces_the_picture_and_cancels_the_render_before() {
    let (_h, mut app) = app_with_box();
    open_window(&mut app);
    assert!(start_request(&mut app, endless()));
    next_message(&mut app);
    let first = window(&mut app).job.as_ref().unwrap().control.clone();
    let handle = window(&mut app)
        .job
        .as_mut()
        .unwrap()
        .handle
        .take()
        .unwrap();
    assert!(start_request(&mut app, tiny()));
    assert!(first.is_cancelled());
    handle.join().expect("the first render thread ends");
    wait(&mut app);
    assert_eq!(window(&mut app).picture(), Some((48, 32, 2, true)));
}

#[test]
fn save_with_native_dialogs_off_reports_in_the_status_bar() {
    let (_h, mut app) = app_with_box();
    assert!(!app.allow_native_dialogs);
    open_window(&mut app);
    // Nothing rendered yet: nothing to save.
    save(&mut app);
    assert!(app.status.contains("no picture"), "{}", app.status);
    assert!(start_request(&mut app, tiny()));
    wait(&mut app);
    save(&mut app);
    assert!(
        app.status.contains("file dialogs are off"),
        "{}",
        app.status
    );
    assert!(app.status.starts_with("Save PNG"), "{}", app.status);
}

#[test]
fn saving_writes_exactly_the_previewed_pixels() {
    let (_h, mut app) = app_with_box();
    open_window(&mut app);
    let dir = temp_dir("save");
    let path = dir.join("r.png");
    assert!(!save_to(&mut app, &path), "no picture yet");
    assert!(!path.exists());
    assert!(start_request(&mut app, tiny()));
    wait(&mut app);
    assert!(save_to(&mut app, &path));
    assert!(app.status.starts_with("Render saved"), "{}", app.status);
    let shot = window(&mut app).shot.as_ref().unwrap();
    // The file is the picture's PNG, byte for byte, and decodes to its pixels.
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(bytes, shot.image.to_png());
    let mut reader = png::Decoder::new(std::io::Cursor::new(&bytes))
        .read_info()
        .unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!((info.width, info.height), (48, 32));
    assert_eq!(&buf[..info.buffer_size()], &shot.image.rgba[..]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_buttons_render_stop_save_and_close() {
    let (mut h, mut app) = app_with_box();
    open_window(&mut app);
    {
        let w = window(&mut app);
        w.choices.size = SizePreset::Custom;
        w.choices.custom = [48, 32];
        w.choices.quality = Quality::Draft;
    }
    h.settle(&mut app, 2);
    // Render.
    click(&mut h, &mut app, "primary");
    assert!(window(&mut app).running() || window(&mut app).picture().is_some());
    wait(&mut app);
    assert_eq!(window(&mut app).picture(), Some((48, 32, 16, true)));
    // The same button now reads Re-render.
    h.settle(&mut app, 2);
    let texts = painted(&mut h, &mut app);
    assert!(texts.iter().any(|t| t == "Re-render"), "{texts:?}");
    // Save PNG… with the dialogs off says so.
    click(&mut h, &mut app, "save");
    assert!(
        app.status.contains("file dialogs are off"),
        "{}",
        app.status
    );
    // Re-render starts again.
    window(&mut app).choices.quality = Quality::High;
    window(&mut app).choices.size = SizePreset::Custom;
    window(&mut app).choices.custom = [48, 32];
    h.settle(&mut app, 2);
    click(&mut h, &mut app, "primary");
    assert!(window(&mut app).running() || window(&mut app).picture().is_some());
    wait(&mut app);
    // Close.
    click(&mut h, &mut app, "close");
    assert!(app.render_window.is_none());
}

#[test]
fn stop_keeps_the_picture_so_far() {
    let (mut h, mut app) = app_with_box();
    open_window(&mut app);
    assert!(start_request(&mut app, endless()));
    next_message(&mut app);
    let control = window(&mut app).job.as_ref().unwrap().control.clone();
    let handle = window(&mut app)
        .job
        .as_mut()
        .unwrap()
        .handle
        .take()
        .unwrap();
    h.settle(&mut app, 2);
    click(&mut h, &mut app, "primary");
    assert!(control.is_cancelled());
    handle.join().expect("the render thread ends");
    assert!(!window(&mut app).running());
    let (w, hh, samples, finished) = window(&mut app).picture().expect("the rough picture stays");
    assert_eq!((w, hh), (48, 32));
    assert!(samples >= 1 && !finished);
    assert_eq!(app.status, "Render stopped");
    assert!(window(&mut app).note.starts_with("Stopped at"));
    // It can still be saved.
    let dir = temp_dir("stop");
    assert!(save_to(&mut app, &dir.join("partial.png")));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn closing_cancels_the_render() {
    let (_h, mut app) = app_with_box();
    open_window(&mut app);
    assert!(start_request(&mut app, endless()));
    next_message(&mut app);
    let control = window(&mut app).job.as_ref().unwrap().control.clone();
    let handle = window(&mut app)
        .job
        .as_mut()
        .unwrap()
        .handle
        .take()
        .unwrap();
    assert!(!control.is_cancelled());
    close(&mut app);
    assert!(app.render_window.is_none());
    assert!(control.is_cancelled());
    assert_eq!(app.status, "Render cancelled");
    // The render thread notices and ends (the join would hang otherwise).
    handle.join().expect("the render thread ends");
}

#[test]
fn changing_the_settings_cancels_the_render() {
    let (mut h, mut app) = app_with_box();
    open_window(&mut app);
    h.settle(&mut app, 2);
    assert!(start_request(&mut app, endless()));
    next_message(&mut app);
    let control = window(&mut app).job.as_ref().unwrap().control.clone();
    let handle = window(&mut app)
        .job
        .as_mut()
        .unwrap()
        .handle
        .take()
        .unwrap();
    // A click on Draft changes the quality.
    assert_eq!(window(&mut app).choices.quality, Quality::Standard);
    click(&mut h, &mut app, "Draft");
    assert_eq!(window(&mut app).choices.quality, Quality::Draft);
    assert!(control.is_cancelled());
    assert!(!window(&mut app).running());
    assert!(window(&mut app).note.contains("settings changed"));
    handle.join().expect("the render thread ends");
    // The rough picture stays on show, and says the settings moved on.
    assert!(window(&mut app).picture().is_some());
    let texts = painted(&mut h, &mut app);
    assert!(
        texts.iter().any(|t| t.contains("settings have changed")),
        "{texts:?}"
    );
}

#[test]
fn a_moved_camera_is_noted_on_the_picture() {
    let (mut h, mut app) = app_with_box();
    open_window(&mut app);
    window(&mut app).choices = Choices {
        size: SizePreset::Custom,
        custom: [48, 32],
        quality: Quality::Draft,
        ground: true,
    };
    let request = window(&mut app).choices.request();
    assert!(start_request(&mut app, request));
    wait(&mut app);
    h.settle(&mut app, 2);
    let texts = painted(&mut h, &mut app);
    assert!(
        !texts.iter().any(|t| t.contains("view has moved")),
        "{texts:?}"
    );
    app.camera
        .set_standard_view(crate::camera::StandardView::Top);
    app.camera.finish_transition();
    h.settle(&mut app, 3);
    let texts = painted(&mut h, &mut app);
    assert!(
        texts.iter().any(|t| t.contains("view has moved")),
        "{texts:?}"
    );
}

#[test]
fn with_nothing_visible_nothing_renders() {
    let (mut h, mut app) = new_app(1.0);
    open_window(&mut app);
    assert!(app.render_window.is_some());
    assert!(app.status.contains("nothing to render"), "{}", app.status);
    assert!(!start_request(&mut app, tiny()));
    assert!(!window(&mut app).running());
    h.settle(&mut app, 3);
    let texts = painted(&mut h, &mut app);
    assert!(
        texts.iter().any(|t| t.contains("nothing to render")),
        "{texts:?}"
    );
}

#[test]
fn hidden_bodies_stay_out_of_the_picture() {
    let (mut h, mut app) = app_with_box();
    app.run(
        "model.box",
        json!({"corner": [20.0, 0.0, 0.0], "size": [10, 10, 10]}),
    )
    .unwrap();
    h.settle(&mut app, 2);
    assert_eq!(scene_of(&app).len(), 2);
    let id = *app.session.document.bodies().keys().next().unwrap();
    app.session.document.set_body_hidden(id, true);
    assert_eq!(scene_of(&app).len(), 1);
}

#[test]
fn big_pictures_are_shrunk_by_whole_factors_for_the_texture() {
    let (w, h) = (3000, 1000);
    let mut rgba = Vec::new();
    for _y in 0..h {
        for x in 0..w {
            rgba.extend_from_slice(&[(x % 256) as u8, 40, 200, 255]);
        }
    }
    let big = Image {
        width: w,
        height: h,
        rgba,
    };
    let p = preview(&big, 2048);
    assert_eq!(p.size, [1500, 500]);
    let small = Image {
        width: 48,
        height: 32,
        rgba: vec![9; 48 * 32 * 4],
    };
    assert_eq!(preview(&small, 2048).size, [48, 32]);
    // Odd sizes keep their partial last block.
    let odd = Image {
        width: 5,
        height: 3,
        rgba: vec![100; 5 * 3 * 4],
    };
    let p = preview(&odd, 2);
    assert_eq!(p.size, [2, 1]);
    assert_eq!(
        p.pixels[0],
        egui::Color32::from_rgba_unmultiplied(100, 100, 100, 100)
    );
}

/// A picture of the window with a finished render in it, when
/// `DEUTERIUMCAD_PREVIEW_DIR` is set.
#[test]
fn preview_render_window() {
    let Some(dir) = crate::headless::output_dir() else {
        return;
    };
    let (mut h, mut app) = app_with_box();
    app.run(
        "model.cylinder",
        json!({"base": [18.0, 5.0, 0.0], "radius": 4, "height": 16}),
    )
    .unwrap();
    app.run(
        "material.appearance",
        json!({"bodies": [cad_api::body_id_to_string(*app.session.document.bodies().keys().next().unwrap())],
               "appearance": "Paint - Enamel Glossy (Red)"}),
    )
    .ok();
    h.settle(&mut app, 2);
    open_window(&mut app);
    window(&mut app).choices = Choices {
        size: SizePreset::Custom,
        custom: [480, 300],
        quality: Quality::Draft,
        ground: true,
    };
    h.settle(&mut app, 3);
    let request = window(&mut app).choices.request();
    assert!(start_request(&mut app, request));
    wait(&mut app);
    h.settle(&mut app, 4);
    h.app_frame(&mut app)
        .save_png(&dir.join("render-window.png"), 1);
}

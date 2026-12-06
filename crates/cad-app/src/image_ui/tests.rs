//! Canvas and Decal in the headless application.

use super::*;
use crate::dialogs::Dialog;
use crate::headless::new_app;
use crate::tool_dialog::Item;
use crate::ui::run_action;
use crate::ui_design as d;
use cad_doc::PlaneRef;
use serde_json::json;

/// Puts `file` into the image field of the open Decal or Canvas dialog.
fn choose(app: &mut CadApp, file: &std::path::Path) {
    let Some(Dialog::Pending(p)) = &mut app.dialog else {
        panic!("no waiting dialog: {}", app.status);
    };
    for (k, _, v) in &mut p.fields {
        if *k == "path" {
            *v = file.display().to_string();
        }
    }
}

/// A `w` × `h` RGBA PNG.
fn png_bytes(w: u32, h: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().unwrap();
        let data: Vec<u8> = (0..w * h * 4).map(|i| (i % 255) as u8).collect();
        wr.write_image_data(&data).unwrap();
    }
    bytes
}

/// A PNG file in the temporary directory, unique per test.
fn png_file(tag: &str, w: u32, h: u32) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("deuteriumcad-{}-{tag}.png", std::process::id()));
    std::fs::write(&p, png_bytes(w, h)).unwrap();
    p
}

#[test]
fn png_decodes_and_big_pictures_are_reduced() {
    let d = decode(&png_bytes(3, 2)).unwrap();
    assert_eq!(d.size, [3, 2]);
    assert_eq!(&d.rgba[..4], &[0, 1, 2, 3]);
    let big = decode(&png_bytes(4100, 3)).unwrap();
    assert_eq!(big.size, [1366, 1]);
    assert_eq!(big.rgba.len(), 1366 * 4);
    assert!(decode(b"not an image").is_none());
}

#[test]
fn a_canvas_asks_for_a_plane_then_shows_as_a_textured_quad() {
    let (mut h, mut app) = new_app(1.0);
    let file = png_file("canvas", 4, 2);
    // Its dialog asks for the plane and the image; the plane picked with
    // the image chosen makes the canvas.
    run_action(&mut app, d::CANVAS.action);
    assert!(app.status.contains("select the plane"), "{}", app.status);
    choose(&mut app, &file);
    crate::tool_dialog::give(&mut app, vec![Item::Plane(PlaneRef::XY)]).unwrap();
    h.settle(&mut app, 1);
    assert!(
        matches!(app.dialog, Some(Dialog::FeatureEdit { created: true, .. })),
        "{}",
        app.status
    );
    // The frame `settle` drew sent the image; a fresh cache sends it again.
    app.images = ImageCache::default();
    let frame = app.build_frame();
    assert_eq!(frame.image_uploads.len(), 1);
    assert_eq!(frame.image_uploads[0].size, [4, 2]);
    assert_eq!(frame.image_draws.len(), 1);
    let quad = &frame.image_draws[0];
    assert_eq!(quad.indices.len(), 6);
    // 100 mm wide, 50 high, centred on the origin; opacity 50 %.
    let xs: Vec<f32> = quad.vertices.iter().map(|v| v.pos[0]).collect();
    let ys: Vec<f32> = quad.vertices.iter().map(|v| v.pos[1]).collect();
    assert_eq!(xs.iter().cloned().fold(f32::MIN, f32::max), 50.0);
    assert_eq!(ys.iter().cloned().fold(f32::MIN, f32::max), 25.0);
    assert!(quad.vertices.iter().all(|v| v.params == [0.5, 0.0]));
    // The image stays on the GPU: not sent again.
    let again = app.build_frame();
    assert!(again.image_uploads.is_empty());
    assert_eq!(again.image_keep.len(), 1);
    std::fs::remove_file(file).ok();
}

#[test]
fn a_decal_needs_a_face_and_lies_on_it() {
    let (mut h, mut app) = new_app(1.0);
    // From the ribbon with nothing selected: say what is needed.
    run_action(&mut app, d::DECAL.action);
    assert!(app.status.contains("select the face"), "{}", app.status);
    let r = app
        .run(
            "model.box",
            json!({"corner": [0.0, 0.0, 0.0], "size": [40, 40, 10]}),
        )
        .unwrap();
    let body = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
    let b = app.session.document.body(body).unwrap().clone();
    let top = b
        .faces
        .iter()
        .find(|(f, _)| b.face_normal_at(*f, cad_math::Vec2::ZERO).z > 0.9)
        .map(|(_, f)| f.name)
        .unwrap();
    app.session.selection.clear();
    app.session.selection.faces = vec![cad_api::FaceRef { body, name: top }];
    let file = png_file("decal", 2, 2);
    // The face selected goes into its field; the image chosen makes it.
    run_action(&mut app, d::DECAL.action);
    choose(&mut app, &file);
    let Some(Dialog::Pending(mut p)) = app.dialog.take() else {
        panic!("no Decal dialog: {}", app.status);
    };
    assert_eq!(p.inputs[0].held, vec![Item::Face(body, top)]);
    assert!(
        crate::tool_dialog::try_run(&mut app, &mut p),
        "{:?}",
        p.error
    );
    h.settle(&mut app, 1);
    let frame = app.build_frame();
    assert_eq!(frame.image_draws.len(), 1, "{}", app.status);
    let decal = &frame.image_draws[0];
    assert!(!decal.indices.is_empty());
    // On the top face, lit, opaque.
    assert!(
        decal
            .vertices
            .iter()
            .all(|v| (v.pos[2] - 10.0).abs() < 1e-4)
    );
    assert!(decal.vertices.iter().all(|v| v.params == [1.0, 1.0]));
    // Hiding the feature hides the decal.
    let id = app.session.document.def().features.last().unwrap().id;
    app.run("feature.visibility", json!({"id": id.0, "visible": false}))
        .unwrap();
    assert!(app.build_frame().image_draws.is_empty());
    std::fs::remove_file(file).ok();
}

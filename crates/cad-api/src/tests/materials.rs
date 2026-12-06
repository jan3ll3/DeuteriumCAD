//! Materials through the commands: the library, assignment, mass, custom
//! materials and appearances, undo.

use super::run;
use crate::{Session, execute};
use serde_json::json;

fn box_body(s: &mut Session) -> String {
    let r = run(
        s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [10, 10, 10]}),
    );
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

#[test]
fn bodies_are_steel_until_assigned_and_mass_follows_the_material() {
    let mut s = Session::new();
    let b = box_body(&mut s);
    let v = run(&mut s, "body.info", json!({"body": b}));
    assert_eq!(v["material"], "Steel");
    assert!((v["mass_g"].as_f64().unwrap() - 7.85).abs() < 1e-6, "{v}");
    run(
        &mut s,
        "material.assign",
        json!({"bodies": [b], "material": "Aluminum 6061-T6"}),
    );
    let v = run(&mut s, "body.info", json!({"body": b}));
    assert_eq!(v["material"], "Aluminum 6061-T6");
    assert!((v["mass_g"].as_f64().unwrap() - 2.70).abs() < 1e-6);
    // One undo step back to steel.
    run(&mut s, "document.undo", json!({}));
    assert_eq!(
        run(&mut s, "body.info", json!({"body": b}))["material"],
        "Steel"
    );
    assert!(
        execute(
            &mut s,
            "material.assign",
            &json!({"bodies": [b], "material": "unobtainium"})
        )
        .is_err()
    );
}

#[test]
fn library_lists_categories_and_appearances() {
    let mut s = Session::new();
    let all = run(&mut s, "material.list", json!({}));
    let n = all["materials"].as_array().unwrap().len();
    assert!(n >= 20, "{n}");
    let metals = run(&mut s, "material.list", json!({"category": "metal"}));
    let m = metals["materials"].as_array().unwrap();
    assert!(!m.is_empty() && m.len() < n);
    assert!(m.iter().all(|x| x["category"] == "Metal"));
    assert!(all["appearances"].as_array().unwrap().len() >= 10);
}

#[test]
fn custom_materials_and_appearance_overrides() {
    let mut s = Session::new();
    let b = box_body(&mut s);
    let m = run(
        &mut s,
        "material.define",
        json!({"name": "Foam", "base": "abs", "density": 0.05, "color": [0.2, 0.6, 0.3]}),
    );
    assert_eq!(m["key"], "foam");
    assert_eq!(m["youngs_modulus_mpa"], 2300.0);
    run(
        &mut s,
        "material.assign",
        json!({"bodies": [b], "material": "foam"}),
    );
    let v = run(&mut s, "body.info", json!({"body": b}));
    assert!((v["mass_g"].as_f64().unwrap() - 0.05).abs() < 1e-9);
    let look = s
        .document
        .body_appearance(crate::parse_body_id(&json!(b)).unwrap());
    assert_eq!(look.unwrap().color, [0.2, 0.6, 0.3]);
    run(
        &mut s,
        "material.appearance",
        json!({"bodies": [b], "appearance": "Chrome - Polished"}),
    );
    let id = crate::parse_body_id(&json!(b)).unwrap();
    assert_eq!(s.document.body_appearance(id).unwrap().metallic, 1.0);
    // The physical material stays.
    assert_eq!(
        run(&mut s, "body.info", json!({"body": b}))["material"],
        "Foam"
    );
    run(
        &mut s,
        "material.appearance",
        json!({"bodies": [b], "appearance": "default"}),
    );
    assert_eq!(
        s.document.body_appearance(id).unwrap().color,
        [0.2, 0.6, 0.3]
    );
    // Library keys are not redefined; bad values are refused.
    assert!(
        execute(
            &mut s,
            "material.define",
            &json!({"name": "x", "key": "steel"})
        )
        .is_err()
    );
    assert!(
        execute(
            &mut s,
            "material.define",
            &json!({"name": "x", "density": -1})
        )
        .is_err()
    );
    // A saved design keeps them.
    let text = cad_io::native::document_to_string(&s.document).unwrap();
    let back = cad_io::native::document_from_str(&text).unwrap();
    assert_eq!(back.body_material(id).name, "Foam");
}

#[test]
fn a_render_writes_a_png_with_the_bodys_colour() {
    let mut s = Session::new();
    let b = box_body(&mut s);
    run(
        &mut s,
        "material.appearance",
        json!({"bodies": [b], "appearance": "Paint - Enamel Glossy (Red)"}),
    );
    let dir = std::env::temp_dir().join(format!("deuteriumcad-render-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("red.png");
    let r = run(
        &mut s,
        "render.image",
        json!({"path": path.display().to_string(), "width": 64, "height": 48, "samples": 8}),
    );
    assert_eq!(r["width"], 64);
    let bytes = std::fs::read(&path).unwrap();
    let img = image_rgb(&bytes);
    // The centre shows the red box.
    let (w, h) = (img.0, img.1);
    let c = &img.2[((h / 2) * w + w / 2) * 4..][..3];
    assert!(c[0] > c[1] + 40 && c[0] > c[2] + 40, "{c:?}");
    // The corner shows the sky.
    let corner = &img.2[..3];
    assert!(corner[2] >= corner[0], "{corner:?}");
    std::fs::remove_dir_all(&dir).ok();
    assert!(
        execute(
            &mut s,
            "render.image",
            &json!({"path": "x.png", "view": "sideways"})
        )
        .is_err()
    );
}

/// The scene the Render window and `render.image` share: the visible
/// bodies with their appearances; passes end on the one-pass picture.
#[test]
fn the_render_scene_is_the_visible_bodies_and_passes_refine_to_one_picture() {
    use crate::render::{Control, DEFAULT_MATERIAL, RenderScene, TraceOptions, material_of};
    let mut s = Session::new();
    let red = box_body(&mut s);
    run(
        &mut s,
        "material.appearance",
        json!({"bodies": [red], "appearance": "Paint - Enamel Glossy (Red)"}),
    );
    run(
        &mut s,
        "model.box",
        json!({"corner": [20.0, 0.0, 0.0], "size": [10, 10, 10]}),
    );
    let scene = RenderScene::visible_bodies(&s);
    assert_eq!(scene.len(), 2);
    let ids: Vec<_> = s.document.bodies().keys().copied().collect();
    assert_ne!(material_of(&s.document, ids[0]), DEFAULT_MATERIAL);
    assert_eq!(material_of(&s.document, ids[1]), DEFAULT_MATERIAL);
    s.document.set_body_hidden(ids[1], true);
    assert_eq!(RenderScene::visible_bodies(&s).len(), 1);
    // Passes of 1, 2 and 4 samples end on the picture of 7 in one pass.
    let opts = TraceOptions {
        width: 20,
        height: 12,
        samples: 7,
        ..Default::default()
    };
    let once = scene.trace(&opts);
    let mut last = None;
    let finished = scene.trace_progressive(&opts, &[1, 2, 4], &Control::new(), |img, n| {
        last = Some((img, n));
    });
    assert!(finished);
    let (img, n) = last.unwrap();
    assert_eq!(n, 7);
    assert_eq!(img, once);
}

/// Decodes an RGBA PNG.
fn image_rgb(bytes: &[u8]) -> (usize, usize, Vec<u8>) {
    let dec = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = dec.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut buf).unwrap();
    (info.width as usize, info.height as usize, buf)
}

/// A showcase render of the generators, materials and the path tracer,
/// written only when `DEUTERIUMCAD_PREVIEW_DIR` is set.
#[test]
fn render_showcase() {
    let Ok(dir) = std::env::var("DEUTERIUMCAD_PREVIEW_DIR") else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::new();
    let made = |s: &mut Session, name: &str, args: serde_json::Value| -> String {
        run(s, name, args)["feature"]["created"][0]
            .as_str()
            .unwrap()
            .to_string()
    };
    let gear = made(
        &mut s,
        "generate.spur_gear",
        json!({"module": 2, "teeth": 24, "thickness": 8, "bore": 10}),
    );
    run(
        &mut s,
        "material.assign",
        json!({"bodies": [gear], "material": "brass"}),
    );
    let bolt = made(
        &mut s,
        "generate.bolt",
        json!({"size": "M10", "length": 40, "base": [45.0, 0.0, 6.4]}),
    );
    run(
        &mut s,
        "material.assign",
        json!({"bodies": [bolt], "material": "stainless_304"}),
    );
    let coil = made(
        &mut s,
        "model.coil",
        json!({"base": [-45.0, 0.0, 0.0], "diameter": 22, "pitch": 6, "turns": 5, "section": 3}),
    );
    run(
        &mut s,
        "material.appearance",
        json!({"bodies": [coil], "appearance": "chrome"}),
    );
    let block = made(
        &mut s,
        "model.box",
        json!({"corner": [-15.0, 30.0, 0.0], "size": [30, 20, 20]}),
    );
    run(
        &mut s,
        "material.appearance",
        json!({"bodies": [block], "appearance": "paint_blue"}),
    );
    let path = std::path::Path::new(&dir).join("render_showcase.png");
    run(
        &mut s,
        "render.image",
        json!({"path": path.display().to_string(), "width": 960, "height": 600, "samples": 96}),
    );
}

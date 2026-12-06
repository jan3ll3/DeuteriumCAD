//! INSERT > Canvas and Decal through the commands.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};

/// A `w` × `h` RGBA PNG, base64.
pub(super) fn png_base64(w: u32, h: u32) -> String {
    let mut bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().unwrap();
        let data: Vec<u8> = (0..w * h * 4).map(|i| (i * 37 % 251) as u8).collect();
        wr.write_image_data(&data).unwrap();
    }
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                out.push(A[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn near(v: &Value, want: f64) {
    let x = v.as_f64().unwrap();
    assert!((x - want).abs() < 1e-9, "{x} vs {want}");
}

#[test]
fn a_canvas_sits_on_its_plane_at_the_pictures_aspect() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "insert.canvas",
        json!({"base64": png_base64(4, 2), "name": "ref.png", "plane": "XY", "width": 80}),
    );
    let f = &r["feature"];
    assert_eq!(f["name"], "Canvas1", "{r}");
    near(&f["metrics"]["width"], 80.0);
    near(&f["metrics"]["height"], 40.0);
    // On XY: the normal is along z.
    near(&f["plane"]["normal"][2], 1.0);
    let id = f["id"].clone();
    let d = &run(&mut s, "feature.get", json!({"id": id}))["definition"]["Image"];
    assert_eq!(d["pixels"], json!([4, 2]), "{d}");
    assert_eq!(d["opacity"], json!(0.5));
    // Edit: offset, angle, opacity in percent.
    let r = run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"offset": [10, 5], "angle": "90 deg", "opacity": 75}}),
    );
    let _ = r;
    let fi = run(&mut s, "feature.get", json!({"id": id}));
    let fe = if fi.get("feature").is_some() {
        &fi["feature"]
    } else {
        &fi
    };
    assert_eq!(fe["definition"]["Image"]["opacity"], json!(0.75), "{fe}");
    // The centre moved to (10, 5, 0).
    near(&fe["plane"]["origin"][0], 10.0);
    near(&fe["plane"]["origin"][1], 5.0);
    // Turned 90°: the picture's x runs along y.
    near(&fe["plane"]["x"][1], 1.0);
    // Not an image.
    assert!(
        execute(
            &mut s,
            "insert.canvas",
            &json!({"base64": "aGVsbG8=", "plane": "XY"})
        )
        .is_err()
    );
}

#[test]
fn a_decal_needs_a_face_and_follows_it() {
    let mut s = Session::new();
    assert!(execute(&mut s, "insert.decal", &json!({"base64": png_base64(2, 2)})).is_err());
    let r = run(
        &mut s,
        "model.cylinder",
        json!({"base": [0.0, 0.0, 0.0], "radius": 10, "height": 30}),
    );
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let faces = run(&mut s, "body.faces", json!({"body": body}));
    let side = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["surface"] == "Cylinder")
        .unwrap_or_else(|| panic!("{faces}"));
    let face = format!("{body}/{}", side["name"].as_str().unwrap());
    let r = run(
        &mut s,
        "insert.decal",
        json!({"base64": png_base64(2, 2), "face": face, "width": 12}),
    );
    let f = &r["feature"];
    assert_eq!(f["name"], "Decal1", "{r}");
    near(&f["metrics"]["height"], 12.0);
    // The frame sits on the cylinder, its normal pointing out.
    let o = &f["plane"]["origin"];
    let (x, y) = (o[0].as_f64().unwrap(), o[1].as_f64().unwrap());
    assert!(((x * x + y * y).sqrt() - 10.0).abs() < 1e-6, "{f}");
    let n = &f["plane"]["normal"];
    let radial = (n[0].as_f64().unwrap() * x + n[1].as_f64().unwrap() * y) / 10.0;
    assert!(radial > 0.999, "{f}");
}

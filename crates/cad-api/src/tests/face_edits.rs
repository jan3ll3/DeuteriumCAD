//! SOLID > MODIFY > Press Pull, Offset Face, Shell, Draft and Replace Face
//! through the commands.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};

fn volume(s: &mut Session, body: &str) -> f64 {
    let v = run(s, "body.info", json!({"body": body}));
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v["volume"].as_f64().unwrap()
}

/// The 'body/name' of the face whose normal is nearest `n`.
fn face_along(s: &mut Session, body: &str, n: [f64; 3]) -> String {
    let v = run(s, "body.faces", json!({"body": body}));
    let dot = |f: &Value| -> f64 {
        (0..3)
            .map(|i| f["normal"][i].as_f64().unwrap() * n[i])
            .sum()
    };
    let f = v["faces"]
        .as_array()
        .unwrap()
        .iter()
        .max_by(|a, b| dot(a).total_cmp(&dot(b)))
        .unwrap();
    format!("{body}/{}", f["name"].as_str().unwrap())
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() / b.abs() < 2e-3, "{a} vs {b}");
}

fn new_box(s: &mut Session) -> String {
    let r = run(
        s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [20, 10, 5]}),
    );
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

#[test]
fn offset_face_is_a_feature_that_edits_and_regenerates() {
    let mut s = Session::new();
    let b = new_box(&mut s);
    let top = face_along(&mut s, &b, [0.0, 0.0, 1.0]);
    let r = run(
        &mut s,
        "model.offset_face",
        json!({"faces": [top], "distance": 3}),
    );
    assert_eq!(r["feature"]["name"], "OffsetFace1", "{r}");
    let id = r["feature"]["id"].clone();
    close(volume(&mut s, &b), 20.0 * 10.0 * 8.0);
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"distance": "-1 mm"}}),
    );
    close(volume(&mut s, &b), 20.0 * 10.0 * 4.0);
    // The box's size changes upstream: the offset follows.
    let boxf = run(&mut s, "feature.list", json!({}))["features"][0]["id"].clone();
    run(
        &mut s,
        "feature.edit",
        json!({"id": boxf, "changes": {"size": [30, 10, 5]}}),
    );
    close(volume(&mut s, &b), 30.0 * 10.0 * 4.0);
    // Undo is one step per command.
    run(&mut s, "document.undo", json!({}));
    close(volume(&mut s, &b), 20.0 * 10.0 * 4.0);
}

#[test]
fn press_pull_offsets_faces_and_fillets_edges() {
    let mut s = Session::new();
    let b = new_box(&mut s);
    let side = face_along(&mut s, &b, [1.0, 0.0, 0.0]);
    let r = run(
        &mut s,
        "model.press_pull",
        json!({"faces": [side], "distance": 2}),
    );
    assert_eq!(r["feature"]["name"], "OffsetFace1", "{r}");
    close(volume(&mut s, &b), 22.0 * 10.0 * 5.0);
    // Nothing selected: nothing to press pull.
    let e = execute(&mut s, "model.press_pull", &json!({"distance": 1})).unwrap_err();
    assert!(e.to_string().contains("select"), "{e}");
}

#[test]
fn shell_opens_the_selected_face() {
    let mut s = Session::new();
    let b = new_box(&mut s);
    let top = face_along(&mut s, &b, [0.0, 0.0, 1.0]);
    let r = run(
        &mut s,
        "model.shell",
        json!({"faces": [top], "thickness": 1}),
    );
    assert_eq!(r["feature"]["name"], "Shell1", "{r}");
    let id = r["feature"]["id"].clone();
    close(volume(&mut s, &b), 1000.0 - 18.0 * 8.0 * 4.0);
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"direction": "outside"}}),
    );
    close(volume(&mut s, &b), 22.0 * 12.0 * 6.0 - 1000.0);
    // A closed hollow from the body alone.
    let mut s = Session::new();
    let b = new_box(&mut s);
    run(&mut s, "model.shell", json!({"body": b, "thickness": 1}));
    close(volume(&mut s, &b), 1000.0 - 18.0 * 8.0 * 3.0);
}

#[test]
fn draft_tilts_the_walls_and_replace_face_matches_a_plane() {
    let mut s = Session::new();
    let b = new_box(&mut s);
    let walls: Vec<String> = [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]]
        .into_iter()
        .map(|n| face_along(&mut s, &b, n))
        .collect();
    let r = run(
        &mut s,
        "model.draft",
        json!({"faces": walls, "angle": "5 deg", "neutral": "XY"}),
    );
    assert_eq!(r["feature"]["name"], "Draft1", "{r}");
    let t = 5f64.to_radians().tan();
    // ∫ (20 - 2tz)·10 dz over 0..5.
    close(volume(&mut s, &b), 10.0 * (20.0 * 5.0 - t * 25.0));
    // Replace the top with an offset construction plane.
    let plane = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 8}),
    );
    let top = face_along(&mut s, &b, [0.0, 0.0, 1.0]);
    let r = run(
        &mut s,
        "model.replace_face",
        json!({"faces": [top], "target": plane["feature"]["id"]}),
    );
    assert_eq!(r["feature"]["name"], "ReplaceFace1", "{r}");
    close(volume(&mut s, &b), 10.0 * (20.0 * 8.0 - t * 64.0));
    // A missing target is reported.
    let e = execute(&mut s, "model.replace_face", &json!({"faces": [top]})).unwrap_err();
    assert!(e.to_string().contains("target"), "{e}");
}

#[test]
fn a_too_large_offset_fails_the_feature_with_a_reason() {
    let mut s = Session::new();
    let b = new_box(&mut s);
    let side = face_along(&mut s, &b, [1.0, 0.0, 0.0]);
    let r = execute(
        &mut s,
        "model.offset_face",
        &json!({"faces": [side], "distance": -25}),
    );
    let text = match r {
        Ok(v) => v.to_string(),
        Err(e) => e.to_string(),
    };
    assert!(
        text.contains("inside out") || text.contains("vanish"),
        "{text}"
    );
}

fn bbox(s: &mut Session, body: &str) -> ([f64; 3], [f64; 3]) {
    let v = run(s, "body.info", json!({"body": body}));
    let g = |k: &str| -> [f64; 3] {
        let a = &v["bbox"][k];
        [0, 1, 2].map(|i| a[i].as_f64().unwrap())
    };
    (g("min"), g("max"))
}

fn near(a: [f64; 3], b: [f64; 3]) {
    assert!((0..3).all(|i| (a[i] - b[i]).abs() < 1e-6), "{a:?} vs {b:?}");
}

#[test]
fn align_puts_a_face_on_a_face_and_follows_it() {
    let mut s = Session::new();
    let a = new_box(&mut s); // 20 × 10 × 5 at the origin
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [40.0, 40.0, 40.0], "size": [4, 4, 4]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let b_bottom = face_along(&mut s, &b, [0.0, 0.0, -1.0]);
    let a_top = face_along(&mut s, &a, [0.0, 0.0, 1.0]);
    let r = run(
        &mut s,
        "model.align",
        json!({"from": {"face": b_bottom}, "to": {"face": a_top}}),
    );
    assert_eq!(r["feature"]["name"], "Align1", "{r}");
    let id = r["feature"]["id"].clone();
    // Face to face: B sits on A, sideways where it was.
    near(bbox(&mut s, &b).0, [40.0, 40.0, 5.0]);
    near(bbox(&mut s, &b).1, [44.0, 44.0, 9.0]);
    // Flip: the faces point the same way, B hangs below A's top.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"flip": true}}),
    );
    near(bbox(&mut s, &b).0, [40.0, 40.0, 1.0]);
    // A grows: B follows A's top.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"flip": false}}),
    );
    let boxf = run(&mut s, "feature.list", json!({}))["features"][0]["id"].clone();
    run(
        &mut s,
        "feature.edit",
        json!({"id": boxf, "changes": {"size": [20, 10, 8]}}),
    );
    near(bbox(&mut s, &b).0, [40.0, 40.0, 8.0]);
    // A target on the moving body is refused.
    let e = execute(
        &mut s,
        "model.align",
        &json!({"from": {"face": b_bottom}, "to": {"face": b_bottom}}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("moves"), "{e}");
}

#[test]
fn align_a_point_to_a_point_and_an_edge_to_an_axis() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [5.0, 5.0, 5.0], "size": [2, 2, 2]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    // A point of the box to the origin.
    run(
        &mut s,
        "model.align",
        json!({"from": [5.0, 5.0, 5.0], "to": "origin", "bodies": [b]}),
    );
    near(bbox(&mut s, &b).0, [0.0, 0.0, 0.0]);
    near(bbox(&mut s, &b).1, [2.0, 2.0, 2.0]);
    // Its edge along X (y = z = 0 now) onto the Y axis: the box turns a
    // quarter about the edge's start.
    let edges = run(&mut s, "body.edges", json!({"body": b}));
    let e = edges["edges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| {
            let m = |i: usize| e["mid"][i].as_f64().unwrap();
            (m(0) - 1.0).abs() < 1e-6 && m(1).abs() < 1e-6 && m(2).abs() < 1e-6
        })
        .unwrap()["name"]
        .as_str()
        .unwrap()
        .to_string();
    run(
        &mut s,
        "model.align",
        json!({"from": {"edge": format!("{b}/{e}")}, "to": "Y"}),
    );
    let (lo, hi) = bbox(&mut s, &b);
    // On the Y axis: x and z extents still 2, the edge along Y.
    assert!((hi[1] - lo[1] - 2.0).abs() < 1e-6, "{lo:?} {hi:?}");
    assert!(lo[0].abs() < 1e-6 || hi[0].abs() < 1e-6, "{lo:?} {hi:?}");
    assert!(lo[2].abs() < 1e-6 || hi[2].abs() < 1e-6, "{lo:?} {hi:?}");
}

#[test]
fn split_face_adds_faces_and_keeps_the_volume() {
    let mut s = Session::new();
    let b = new_box(&mut s);
    let top = face_along(&mut s, &b, [0.0, 0.0, 1.0]);
    let faces = |s: &mut Session| run(s, "body.info", json!({"body": b}))["faces"].as_u64();
    let before = faces(&mut s).unwrap();
    // YZ (x = 0) only touches the box's side: the plane misses the top.
    let e = execute(
        &mut s,
        "model.split_face",
        &json!({"faces": [top], "plane": "YZ"}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("does not cross"), "{e}");
    run(&mut s, "document.undo", json!({}));
    let plane = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "YZ", "distance": 8}),
    );
    let r = run(
        &mut s,
        "model.split_face",
        json!({"faces": [top], "plane": plane["feature"]["id"]}),
    );
    assert_eq!(r["feature"]["name"], "SplitFace1", "{r}");
    assert_eq!(faces(&mut s).unwrap(), before + 1);
    close(volume(&mut s, &b), 1000.0);
}

#[test]
fn silhouette_split_of_a_lying_cylinder() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.cylinder",
        json!({"radius": 3, "height": 10, "base": [0.0, 0.0, 0.0], "axis": [1.0, 0.0, 0.0]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let n = run(&mut s, "body.info", json!({"body": b}))["faces"]
        .as_u64()
        .unwrap();
    let r = run(
        &mut s,
        "model.silhouette_split",
        json!({"body": b, "direction": "Z"}),
    );
    assert_eq!(r["feature"]["name"], "SilhouetteSplit1", "{r}");
    let m = run(&mut s, "body.info", json!({"body": b}))["faces"]
        .as_u64()
        .unwrap();
    assert!(m > n, "{n} -> {m}");
    // Seen along its own axis there is no outline to split.
    let e = execute(
        &mut s,
        "model.silhouette_split",
        &json!({"body": b, "direction": "X"}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("no sphere or cylinder"), "{e}");
}

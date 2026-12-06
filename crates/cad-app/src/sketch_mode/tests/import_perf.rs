//! How the app copes with an imported drawing of ~10 000 curves: frame
//! times while hovering and clicking (needs the user's worst-case SVG; an
//! ignored timing test).

use super::harness::*;
use crate::sketch_mode::SketchTool;
use serde_json::json;
use std::time::Instant;

#[test]
#[ignore = "timing with the user's worst-case SVG; run with --ignored --nocapture (release)"]
fn frames_with_a_big_import() {
    let path = r"C:\Users\jnlx16\Downloads\Pasted-20261009-142442.svg";
    if !std::path::Path::new(path).exists() {
        eprintln!("{path} not found; skipped");
        return;
    }
    let mut h = Harness::new();
    let t = Instant::now();
    let r = h
        .app
        .run(
            "sketch.import_drawing",
            json!({"path": path, "fit_width": 80, "anchor": "center", "at": [50, 40]}),
        )
        .unwrap();
    eprintln!(
        "import {:?}: {} curves, {} profiles",
        t.elapsed(),
        r["created"]["curves"],
        r["profiles"]
    );
    h.tool(SketchTool::Select);
    let first = r["created"]["curves"].as_u64().unwrap();
    let _ = first;
    let one = h.sk().curves().next().unwrap();
    h.app
        .run("select.set", json!({"entities": [one.0]}))
        .unwrap();
    let t = Instant::now();
    h.frame(vec![]);
    eprintln!("frame with one selected {:?}", t.elapsed());
    let t = Instant::now();
    let _ = crate::sketch_mode::menu::entries(&h.app);
    eprintln!("menu entries {:?}", t.elapsed());
    let t = Instant::now();
    let _ = crate::sketch_mode::menu::applicable_constraints(&h.app);
    eprintln!("applicable constraints {:?}", t.elapsed());
    h.app.session.selection.sketch_entities.clear();
    let mut times = Vec::new();
    for i in 0..20 {
        let t = Instant::now();
        h.move_to(v(30.0 + i as f64 * 2.0, 40.0));
        times.push(t.elapsed());
    }
    eprintln!("hover frames: {times:?}");
    let t = Instant::now();
    h.click(v(50.0, 40.0));
    eprintln!("click {:?}", t.elapsed());
    let t = Instant::now();
    h.app.session.selection.sketch_entities.clear();
    h.frame(vec![]);
    eprintln!("plain frame {:?}", t.elapsed());
}

#[test]
#[ignore = "timing with the user's worst-case SVG; run with --ignored --nocapture (release)"]
fn dragging_a_node_of_a_big_import_with_its_extrude() {
    let path = r"C:\Users\jnlx16\Downloads\Pasted-20261009-142442.svg";
    if !std::path::Path::new(path).exists() {
        eprintln!("{path} not found; skipped");
        return;
    }
    let mut h = Harness::new();
    h.app
        .run(
            "sketch.import_drawing",
            json!({"path": path, "fit_width": 80, "anchor": "center", "at": [50, 40]}),
        )
        .unwrap();
    // Extrude the biggest profile (the medallion's background).
    let at = {
        let solved = h.app.session.document.solved_sketch(h.sketch).unwrap();
        let p = solved
            .profiles
            .iter()
            .max_by(|a, b| a.area.total_cmp(&b.area))
            .unwrap();
        p.interior_point
    };
    let t = Instant::now();
    h.app
        .run(
            "model.extrude",
            json!({"distance": 3, "sketch": h.sketch.0, "profiles": [[at.x, at.y]]}),
        )
        .unwrap();
    eprintln!("extrude {:?}", t.elapsed());
    h.app
        .run("sketch.activate", json!({"id": h.sketch.0}))
        .unwrap();
    h.tool(SketchTool::Select);
    h.frame(vec![]);
    // A node of the drawing near the middle.
    let node = {
        let sk = h.sk();
        let (id, p) = sk
            .points()
            .min_by(|a, b| {
                a.1.distance(v(50.0, 40.0))
                    .total_cmp(&b.1.distance(v(50.0, 40.0)))
            })
            .unwrap();
        let _ = id;
        p
    };
    let a = h.pos(node);
    let b = a + egui::vec2(30.0, 10.0);
    h.frame(vec![egui::Event::PointerMoved(a)]);
    h.button(a, true);
    let mut times = Vec::new();
    for i in 1..=10 {
        let t = Instant::now();
        let p = a + (b - a) * (i as f32 / 10.0);
        h.frame(vec![egui::Event::PointerMoved(p)]);
        times.push(t.elapsed());
    }
    eprintln!("drag frames: {times:?}");
    let t = Instant::now();
    h.button(b, false);
    eprintln!("release (model regenerates) {:?}", t.elapsed());
    let t = Instant::now();
    h.frame(vec![]);
    eprintln!("next frame {:?}", t.elapsed());
}

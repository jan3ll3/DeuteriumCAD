//! The worst-case SVG through editing and extrusion (timings; needs the
//! user's file, so ignored by default).

use super::run;
use crate::{Session, execute};
use serde_json::json;
use std::time::Instant;

const PATH: &str = r"C:\Users\jnlx16\Downloads\Pasted-20261009-142442.svg";

#[test]
#[ignore = "timing with the user's worst-case SVG; run with --ignored --nocapture (release)"]
fn edit_and_extrude_the_worst_case() {
    if !std::path::Path::new(PATH).exists() {
        eprintln!("{PATH} not found; skipped");
        return;
    }
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({}));
    let t = Instant::now();
    let r = run(
        &mut s,
        "sketch.import_drawing",
        json!({"path": PATH, "fit_width": 200, "anchor": "center"}),
    );
    eprintln!("import {:?}: {} profiles", t.elapsed(), r["profiles"]);
    let sketch = s.active_sketch.unwrap();
    // Move one node.
    let (pid, pos) = {
        let sk = &s.document.sketch(sketch).unwrap().sketch;
        let (id, p) = sk.points().nth(500).unwrap();
        (id, p)
    };
    for k in 0..3 {
        let t = Instant::now();
        run(
            &mut s,
            "sketch.move_point",
            json!({"point": pid.0, "to": [pos.x + 0.1 * (k + 1) as f64, pos.y]}),
        );
        eprintln!("move point {k}: {:?}", t.elapsed());
    }
    // The biggest profiles, one extrude each.
    let profiles: Vec<(f64, [f64; 2])> = {
        let solved = s.document.solved_sketch(sketch).unwrap();
        let mut v: Vec<(f64, [f64; 2])> = solved
            .profiles
            .iter()
            .map(|p| (p.area, [p.interior_point.x, p.interior_point.y]))
            .collect();
        v.sort_by(|a, b| b.0.total_cmp(&a.0));
        v
    };
    for (area, at) in profiles.iter().take(5) {
        let t = Instant::now();
        let r = execute(
            &mut s,
            "model.extrude",
            &json!({"distance": 5, "sketch": sketch.0, "profiles": [at]}),
        );
        eprintln!(
            "extrude profile of area {area:.1}: {:?} -> {}",
            t.elapsed(),
            match &r {
                Ok(v) => format!("ok, status {}", v["feature"]["status"]),
                Err(e) => format!("error {e}"),
            }
        );
    }
    // What the app does with the new bodies: tessellate them for display.
    let bodies: Vec<_> = s.document.bodies().values().cloned().collect();
    let t = Instant::now();
    let mut tris = 0;
    let mut faces = 0;
    for b in &bodies {
        let (mesh, _) = cad_brep::tess::tessellate_with_cache(b, &cad_geom::TessTol::default());
        faces += b.faces.len();
        tris += mesh
            .faces
            .iter()
            .map(|f| f.indices.len() / 3)
            .sum::<usize>();
    }
    eprintln!(
        "tessellate {} bodies ({faces} faces, {tris} triangles): {:?}",
        bodies.len(),
        t.elapsed()
    );
    let t = Instant::now();
    let issues: Vec<_> = bodies
        .iter()
        .flat_map(|b| cad_brep::validate::validate(b))
        .collect();
    eprintln!(
        "validate: {} issues in {:?}: {issues:?}",
        issues.len(),
        t.elapsed()
    );
    // An edit with extrudes downstream: what each feature costs.
    let t = Instant::now();
    run(
        &mut s,
        "sketch.move_point",
        json!({"point": pid.0, "to": [pos.x + 0.5, pos.y], "sketch": sketch.0}),
    );
    eprintln!("move point with 5 extrudes: {:?}", t.elapsed());
    for f in s.document.features() {
        if let Some(r) = s.document.result(f.id) {
            eprintln!("  {} {:.1} ms", f.name, r.elapsed_ms);
        }
    }
    let t = Instant::now();
    s.regenerate();
    eprintln!("regenerate, nothing changed: {:?}", t.elapsed());
    let t = Instant::now();
    let r = execute(
        &mut s,
        "model.extrude",
        &json!({"distance": 3, "sketch": sketch.0}),
    );
    eprintln!(
        "extrude all: {:?} -> {}",
        t.elapsed(),
        match &r {
            Ok(v) => format!(
                "ok, {} bodies, {} ms in the feature",
                v["feature"]["created"].as_array().map_or(0, |a| a.len()),
                v["feature"]["elapsed_ms"]
            ),
            Err(e) => format!("error {e}"),
        }
    );
}

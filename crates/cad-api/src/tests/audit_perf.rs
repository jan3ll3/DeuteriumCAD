//! Timings of the CONSTRUCT / INSPECT / INSERT operations on realistic
//! models. They print numbers and are ignored by default:
//! `cargo test -p cad-api audit_perf -- --ignored --nocapture`
//! (a release build gives the figures worth quoting).

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};
use std::time::Instant;

/// `n` bodies on a grid: boxes, cylinders, spheres and tori that overlap
/// their neighbours.
fn grid(s: &mut Session, n: usize) -> Vec<String> {
    let side = (n as f64).sqrt().ceil() as usize;
    let mut ids = Vec::new();
    for i in 0..n {
        let (x, y) = ((i % side) as f64 * 18.0, (i / side) as f64 * 18.0);
        let r = match i % 4 {
            0 => run(
                s,
                "model.box",
                json!({"corner": [x, y, 0], "size": [20, 20, 20]}),
            ),
            1 => run(
                s,
                "model.cylinder",
                json!({"base": [x + 10.0, y + 10.0, 0], "radius": 10, "height": 20}),
            ),
            2 => run(
                s,
                "model.sphere",
                json!({"center": [x + 10.0, y + 10.0, 10.0], "radius": 10}),
            ),
            _ => run(
                s,
                "model.torus",
                json!({"center": [x + 10.0, y + 10.0, 10.0], "major": 7, "minor": 3}),
            ),
        };
        ids.push(r["feature"]["created"][0].as_str().unwrap().to_string());
    }
    s.selection.clear();
    ids
}

fn timed<T>(label: &str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    eprintln!("{label:<48} {:>10.2?}", t.elapsed());
    r
}

#[test]
#[ignore = "timings; run with --ignored --nocapture"]
fn timings_on_a_hundred_bodies() {
    let mut s = Session::new();
    let ids = timed("build 100 bodies (100 commands)", || grid(&mut s, 100));
    // Interference: the kernel's boolean takes seconds to a minute on a
    // pair of spheres or tori (see `timings_of_each_kind_of_overlapping_pair`),
    // so the check runs over the boxes and cylinders (50 bodies) and over
    // 100 boxes below.
    let prismatic: Vec<String> = ids
        .iter()
        .enumerate()
        .filter(|(i, _)| i % 4 < 2)
        .map(|(_, b)| b.clone())
        .collect();
    let r: Value = timed("inspect.interference, 50 boxes and cylinders", || {
        run(&mut s, "inspect.interference", json!({"bodies": prismatic}))
    });
    eprintln!(
        "  groups {} failed {} pairs checked {}",
        r["interferences"].as_array().unwrap().len(),
        r["failed"].as_array().unwrap().len(),
        r["pairs_checked"]
    );
    timed("inspect.interference, coincident on", || {
        run(
            &mut s,
            "inspect.interference",
            json!({"bodies": prismatic, "coincident": true}),
        )
    });
    // 100 boxes on a grid, neighbours overlapping.
    let mut boxes = Session::new();
    let mut box_ids = Vec::new();
    for i in 0..100 {
        let (x, y) = ((i % 10) as f64 * 18.0, (i / 10) as f64 * 18.0);
        let r = run(
            &mut boxes,
            "model.box",
            json!({"corner": [x, y, 0], "size": [20, 20, 20]}),
        );
        box_ids.push(r["feature"]["created"][0].as_str().unwrap().to_string());
    }
    let r = timed("inspect.interference, 100 boxes", || {
        run(
            &mut boxes,
            "inspect.interference",
            json!({"bodies": box_ids}),
        )
    });
    eprintln!(
        "  groups {} pairs checked {}",
        r["interferences"].as_array().unwrap().len(),
        r["pairs_checked"]
    );
    // Measure: every body to the next; first to last.
    timed("inspect.measure body-body x 99", || {
        for w in ids.windows(2) {
            run(
                &mut s,
                "inspect.measure",
                json!({"a": {"body": w[0]}, "b": {"body": w[1]}}),
            );
        }
    });
    timed("inspect.measure first body to last body", || {
        run(
            &mut s,
            "inspect.measure",
            json!({"a": {"body": ids[0]}, "b": {"body": ids[99]}}),
        )
    });
    let faces = run(&mut s, "body.faces", json!({"body": ids[2]}));
    let f = format!("{}/{}", ids[2], faces["faces"][0]["name"].as_str().unwrap());
    timed("inspect.measure sphere face to box body", || {
        run(
            &mut s,
            "inspect.measure",
            json!({"a": {"face": f}, "b": {"body": ids[0]}}),
        )
    });
    // Analyses over all 100.
    for cmd in [
        "inspect.draft",
        "inspect.curvature_map",
        "inspect.accessibility",
        "inspect.minimum_radius",
        "inspect.center_of_mass",
    ] {
        timed(&format!("{cmd}, 100 bodies"), || {
            run(&mut s, cmd, json!({}))
        });
    }
    timed("inspect.section, 100 bodies", || {
        run(
            &mut s,
            "inspect.section",
            json!({"plane": "XY", "offset": 10}),
        )
    });
    timed("inspect.validate, 100 bodies", || {
        run(&mut s, "inspect.validate", json!({}))
    });
    timed("inspect.compare, 2 bodies", || {
        run(&mut s, "inspect.compare", json!({"a": ids[0], "b": ids[1]}))
    });
    timed("sensor.add x 20 + sensor.list", || {
        for id in ids.iter().take(20) {
            run(
                &mut s,
                "sensor.add",
                json!({"quantity": "volume", "bodies": [id]}),
            );
        }
        run(&mut s, "sensor.list", json!({}))
    });
    timed("select.all + select.invert", || {
        run(&mut s, "select.all", json!({}));
        run(&mut s, "select.invert", json!({}))
    });
    timed("select.all faces, 100 bodies", || {
        run(&mut s, "select.all", json!({"kind": "faces"}))
    });
}

#[test]
#[ignore = "timings; run with --ignored --nocapture"]
fn timings_of_construction_on_a_model() {
    let mut s = Session::new();
    let ids = grid(&mut s, 16);
    let faces = run(&mut s, "body.faces", json!({"body": ids[0]}));
    let top = format!(
        "{}/{}",
        ids[0],
        faces["faces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["normal"][2].as_f64().unwrap() > 0.99)
            .unwrap()["name"]
            .as_str()
            .unwrap()
    );
    let calls: Vec<(&str, Value)> = vec![
        ("model.plane_offset", json!({"base": top, "distance": 3})),
        ("model.plane_midplane", json!({"a": "XY", "b": top})),
        (
            "model.plane_three_points",
            json!({"points": [[0, 0, 0], [1, 0, 0], [0, 1, 1]]}),
        ),
        (
            "model.plane_along_path",
            json!({"path": "X", "distance": 5}),
        ),
        (
            "model.axis_two_points",
            json!({"a": [0, 0, 0], "b": [1, 2, 3]}),
        ),
        (
            "model.point_three_planes",
            json!({"planes": ["XY", "YZ", "ZX"]}),
        ),
        (
            "model.ucs",
            json!({"origin": [1, 2, 3], "angles": [10, 20, 30]}),
        ),
    ];
    for (cmd, args) in calls {
        timed(cmd, || run(&mut s, cmd, args));
    }
    // A chain of 200 planes, each on the last, then an edit at the root.
    let mut last = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 1}),
    );
    let root = last["feature"]["id"].clone();
    timed("200 chained offset planes", || {
        for _ in 0..200 {
            last = run(
                &mut s,
                "model.plane_offset",
                json!({"base": last["feature"]["id"], "distance": 1}),
            );
        }
    });
    timed("edit the root of the chain (regenerates 200)", || {
        run(
            &mut s,
            "feature.edit",
            json!({"id": root, "changes": {"distance": 2}}),
        )
    });
    timed("document.undo of the last plane", || {
        run(&mut s, "document.undo", json!({}))
    });
}

/// A drawing of 2500 squares of four segments each.
fn squares_svg(n: usize) -> String {
    let mut d = String::from(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="500mm" height="500mm" viewBox="0 0 500 500"><path d=""#,
    );
    for i in 0..n {
        for j in 0..n {
            let (x, y) = (i as f64 * 10.0, j as f64 * 10.0);
            d += &format!("M{x} {y}h6v6h-6z");
        }
    }
    d += r#""/></svg>"#;
    d
}

#[test]
#[ignore = "timings; run with --ignored --nocapture"]
fn timings_of_a_ten_thousand_segment_drawing() {
    let svg = squares_svg(50);
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({}));
    let info = timed("sketch.inspect_drawing, 10 000 segments", || {
        run(
            &mut s,
            "sketch.inspect_drawing",
            json!({"data": svg, "format": "svg"}),
        )
    });
    eprintln!(
        "  {}",
        info.to_string().chars().take(160).collect::<String>()
    );
    let r = timed("sketch.import_drawing, 10 000 segments", || {
        run(
            &mut s,
            "sketch.import_drawing",
            json!({"data": svg, "format": "svg"}),
        )
    });
    eprintln!("  profiles {}", r["profiles"]);
    timed("document.undo of the import", || {
        run(&mut s, "document.undo", json!({}))
    });
    // The same, into a new sketch on a plane, with layers off.
    timed("sketch.import_drawing onto XY (new sketch)", || {
        let _ = execute(
            &mut s,
            "sketch.import_drawing",
            &json!({"data": svg, "format": "svg", "plane": "XY", "fit_width": 200}),
        );
    });
}

/// Which pairs of primitives make Interference slow: each kind of pair at
/// the grid's pitch, with a time limit.
#[test]
#[ignore = "timings; run with --ignored --nocapture"]
fn timings_of_each_kind_of_overlapping_pair() {
    let make = |s: &mut Session, kind: usize, x: f64| -> String {
        let r = match kind {
            0 => run(
                s,
                "model.box",
                json!({"corner": [x, 0, 0], "size": [20, 20, 20]}),
            ),
            1 => run(
                s,
                "model.cylinder",
                json!({"base": [x + 10.0, 10.0, 0], "radius": 10, "height": 20}),
            ),
            2 => run(
                s,
                "model.sphere",
                json!({"center": [x + 10.0, 10.0, 10.0], "radius": 10}),
            ),
            _ => run(
                s,
                "model.torus",
                json!({"center": [x + 10.0, 10.0, 10.0], "major": 7, "minor": 3}),
            ),
        };
        r["feature"]["created"][0].as_str().unwrap().to_string()
    };
    let names = ["box", "cylinder", "sphere", "torus"];
    for a in 0..4 {
        for b in a..4 {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut s = Session::new();
                let ia = make(&mut s, a, 0.0);
                let ib = make(&mut s, b, 18.0);
                let t = Instant::now();
                let r = run(&mut s, "inspect.interference", json!({"bodies": [ia, ib]}));
                let _ = tx.send((
                    t.elapsed(),
                    r["interferences"].as_array().unwrap().len(),
                    r["failed"].as_array().unwrap().len(),
                ));
            });
            match rx.recv_timeout(std::time::Duration::from_secs(20)) {
                Ok((t, groups, failed)) => eprintln!(
                    "{:>9} x {:<9} {t:>10.2?}  groups {groups} failed {failed}",
                    names[a], names[b]
                ),
                Err(_) => eprintln!("{:>9} x {:<9} TIMEOUT (20 s)", names[a], names[b]),
            }
        }
    }
}

/// Where the time of Measure and of the analyses goes, per kind of body.
#[test]
#[ignore = "timings; run with --ignored --nocapture"]
fn timings_of_tessellation_and_distance_by_kind() {
    use cad_brep::measure::{body_shape, min_distance};
    let mut s = Session::new();
    let ids = grid(&mut s, 8);
    let names = ["box", "cylinder", "sphere", "torus"];
    let bodies: Vec<_> = ids
        .iter()
        .map(|id| {
            s.document
                .body(crate::parse_body_id(&json!(id)).unwrap())
                .unwrap()
                .clone()
        })
        .collect();
    let fine = cad_geom::TessTol {
        chord: 1e-3,
        angle: 2f64.to_radians(),
        max_len: 0.0,
    };
    let coarse = cad_geom::TessTol {
        chord: 0.02,
        angle: 6f64.to_radians(),
        max_len: 0.0,
    };
    let mut meshes = Vec::new();
    for k in 0..4 {
        let b = &bodies[k];
        let t = Instant::now();
        let m = cad_brep::tessellate(b, &fine);
        let tf = t.elapsed();
        let t = Instant::now();
        let _ = cad_brep::tessellate(b, &coarse);
        let tc = t.elapsed();
        let t = Instant::now();
        let sh = body_shape(&m);
        let tsh = t.elapsed();
        eprintln!(
            "{:<9} tessellate fine {tf:>9.2?} ({} triangles), analysis tolerance {tc:>9.2?}, shape {tsh:.2?}",
            names[k],
            m.triangle_count()
        );
        meshes.push((m, sh));
    }
    for a in 0..4 {
        for b in a..4 {
            // The same kinds, one grid step apart (overlapping) and far.
            let sh_b = body_shape(&meshes[b].0);
            let t = Instant::now();
            let near = min_distance(&meshes[a].1, &sh_b).unwrap();
            let td = t.elapsed();
            eprintln!(
                "min_distance {:>9} x {:<9} {td:>10.2?}  d = {:.4}",
                names[a], names[b], near.distance
            );
        }
    }
}

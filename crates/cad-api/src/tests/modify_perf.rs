//! Timings of SOLID > MODIFY on realistic parts (ignored; the numbers go
//! in `docs/audits/audit-solid-modify.md`):
//!
//! `cargo test -p cad-api --release modify_perf -- --ignored --nocapture`

//! The file stands alone (no helpers of the audit), so the same timings
//! run on the code before the audit for the before/after numbers.

use super::run;
use crate::{Session, parse_body_id};
use cad_brep::{Body, Edge, Face};
use cad_geom::{Curve3, Surface, TessTol};
use cad_math::DVec3;
use serde_json::{Value, json};
use std::time::Instant;

fn created(r: &Value) -> Vec<String> {
    r["feature"]["created"]
        .as_array()
        .map(|a| a.iter().map(|b| b.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

fn first(r: &Value) -> String {
    created(r).into_iter().next().unwrap()
}

fn body<'a>(s: &'a Session, b: &str) -> &'a Body {
    s.document.body(parse_body_id(&json!(b)).unwrap()).unwrap()
}

fn vol(s: &Session, b: &str) -> f64 {
    cad_brep::mass_props(&cad_brep::tessellate(body(s, b), &TessTol::fine())).volume
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(1e-12)
}

fn name_of(b: &str, n: cad_brep::TopoName) -> String {
    format!("{b}/{}", crate::name_to_string(n))
}

fn edges_where(s: &Session, b: &str, pred: impl Fn(&Edge) -> bool) -> Vec<String> {
    body(s, b)
        .edges
        .iter()
        .filter(|(_, e)| pred(e))
        .map(|(_, e)| name_of(b, e.name))
        .collect()
}

fn faces_where(s: &Session, b: &str, pred: impl Fn(&Face) -> bool) -> Vec<String> {
    body(s, b)
        .faces
        .iter()
        .filter(|(_, f)| pred(f))
        .map(|(_, f)| name_of(b, f.name))
        .collect()
}

fn plane_face(s: &Session, b: &str, p: [f64; 3], n: [f64; 3]) -> String {
    let (p, n) = (DVec3::from(p), DVec3::from(n));
    faces_where(s, b, |f| match &f.surface {
        Surface::Plane(pl) => {
            let fn_ = if f.same_sense {
                pl.frame.z
            } else {
                -pl.frame.z
            };
            fn_.dot(n) > 0.999 && (p - pl.frame.origin).dot(pl.frame.z).abs() < 1e-6
        }
        _ => false,
    })
    .into_iter()
    .next()
    .unwrap()
}

fn line_edge(s: &Session, b: &str, p: [f64; 3]) -> String {
    let p = DVec3::from(p);
    edges_where(s, b, |e| {
        matches!(e.curve, Curve3::Line(_)) && e.curve.eval(e.interval.mid()).distance(p) < 1e-6
    })
    .into_iter()
    .next()
    .unwrap()
}

/// The audit's bracket: an 80 × 50 × 10 plate, bosses r 8 to z 25 at x 20
/// and 60, a through hole r 4 in the first.
fn bracket(s: &mut Session) -> String {
    let b = first(&run(
        s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [80, 50, 10]}),
    ));
    let c1 = first(&run(
        s,
        "model.cylinder",
        json!({"base": [20, 25, 0], "radius": 8, "height": 25}),
    ));
    let c2 = first(&run(
        s,
        "model.cylinder",
        json!({"base": [60, 25, 0], "radius": 8, "height": 25}),
    ));
    run(
        s,
        "model.combine",
        json!({"target": b, "tools": [c1, c2], "operation": "join"}),
    );
    let h = first(&run(
        s,
        "model.cylinder",
        json!({"base": [20, 25, -5], "radius": 4, "height": 40}),
    ));
    run(
        s,
        "model.combine",
        json!({"target": b, "tools": [h], "operation": "cut"}),
    );
    s.selection.clear();
    b
}

fn timed(label: &str, f: impl FnOnce() -> Value) -> (Value, f64) {
    let t = Instant::now();
    let v = f();
    let ms = t.elapsed().as_secs_f64() * 1e3;
    eprintln!("{label:<58} {ms:>10.1} ms");
    (v, ms)
}

/// A 200 × 200 × 10 plate with an n × n grid of r 2 holes 9 apart: n² + 6
/// faces (a perforated plate), lifted by `z`.
fn perforated(s: &mut Session, n: usize, z: f64, offset: f64) -> String {
    let sk = run(s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [200, 200]}),
    );
    let c = run(
        s,
        "sketch.circle",
        json!({"center": [6.0 + offset, 6.0 + offset], "radius": 2}),
    );
    let ids: Vec<u64> = c["entities"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default();
    run(
        s,
        "sketch.pattern_rectangular",
        json!({"entities": ids, "count": n, "spacing": 9, "count2": n, "spacing2": 9,
               "direction": [1, 0], "direction2": [0, 1]}),
    );
    run(s, "sketch.finish", json!({}));
    let b = first(&run(
        s,
        "model.extrude",
        json!({"sketch": sk, "distance": 10, "operation": "new"}),
    ));
    if z != 0.0 {
        run(
            s,
            "model.move",
            json!({"bodies": [b], "translation": [0, 0, z]}),
        );
    }
    s.selection.clear();
    b
}

fn faces(s: &Session, b: &str) -> usize {
    body(s, b).faces.len()
}

#[test]
#[ignore]
fn modify_perf() {
    let mut rows: Vec<(String, f64)> = Vec::new();
    let mut note = |label: &str, ms: f64| rows.push((label.to_string(), ms));

    // ---- Booleans between two ~500-face bodies ----
    for op in ["join", "cut", "intersect"] {
        let mut s = Session::new();
        let a = perforated(&mut s, 22, 0.0, 0.0);
        let b = perforated(&mut s, 22, 5.0, 4.5);
        let (fa, fb) = (faces(&s, &a), faces(&s, &b));
        let (r, ms) = timed(&format!("combine {op}: {fa} × {fb} faces"), || {
            run(
                &mut s,
                "model.combine",
                json!({"target": a, "tools": [b], "operation": op}),
            )
        });
        assert_eq!(r["feature"]["status"], "ok", "{r}");
        let v = run(&mut s, "body.info", json!({"body": a}));
        assert_eq!(v["validation_issues"], json!([]), "{op}");
        note(&format!("combine {op} ({fa} × {fb} faces)"), ms);
    }

    // ---- Fillet and chamfer of 200 edges ----
    // (DEUTERIUMCAD_PERF_EDGES=0 skips them.)
    if std::env::var("DEUTERIUMCAD_PERF_EDGES").as_deref() != Ok("0") {
        let mut s = Session::new();
        let a = perforated(&mut s, 10, 0.0, 0.0);
        let mut hole_edges = edges_where(
            &s,
            &a,
            |e| matches!(&e.curve, Curve3::Circle(c) if (c.radius - 2.0).abs() < 1e-9),
        );
        assert_eq!(hole_edges.len(), 200);
        // DEUTERIUMCAD_PERF_EDGES limits the edges (the code before the audit
        // takes ten minutes for 20).
        let n_edges: usize = std::env::var("DEUTERIUMCAD_PERF_EDGES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(200);
        hole_edges.truncate(n_edges);
        let n_edges = hole_edges.len();
        let v0 = vol(&s, &a);
        let (r, ms) = timed(&format!("fillet {n_edges} hole edges r 0.5"), || {
            run(
                &mut s,
                "model.fillet",
                json!({"edges": hole_edges, "radius": 0.5}),
            )
        });
        assert_eq!(r["feature"]["status"], "ok", "{r}");
        note(&format!("fillet {n_edges} edges (perforated plate)"), ms);
        // A hole's rim is a convex edge: each round takes off the corner
        // region r²(1 − π/4) revolved at R + r − r / (6 (1 − π/4)).
        let k = 1.0 - std::f64::consts::PI / 4.0;
        let per_edge = 2.0 * std::f64::consts::PI * (2.5 - 0.5 / (6.0 * k)) * 0.25 * k;
        let removed = v0 - vol(&s, &a);
        assert!(
            rel(removed, per_edge * n_edges as f64) < 3e-2,
            "removed {removed}, expected {}",
            per_edge * n_edges as f64
        );
        run(&mut s, "document.undo", json!({}));
        let (r, ms) = timed(&format!("chamfer {n_edges} hole edges 0.5"), || {
            run(
                &mut s,
                "model.chamfer",
                json!({"edges": hole_edges, "distance": 0.5}),
            )
        });
        assert_eq!(r["feature"]["status"], "ok", "{r}");
        note(&format!("chamfer {n_edges} edges (perforated plate)"), ms);
    }

    // ---- Shell of a ~300-face body ----
    {
        let mut s = Session::new();
        let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
        run(
            &mut s,
            "sketch.polygon",
            json!({"center": [0, 0], "radius": 50, "sides": 298}),
        );
        run(&mut s, "sketch.finish", json!({}));
        let a = first(&run(
            &mut s,
            "model.extrude",
            json!({"sketch": sk, "distance": 40}),
        ));
        let n = faces(&s, &a);
        let top = faces_where(
            &s,
            &a,
            |f| matches!(&f.surface, Surface::Plane(p) if (p.frame.origin.z - 40.0).abs() < 1e-9 && p.frame.z.z.abs() > 0.99),
        );
        let (r, ms) = timed(&format!("shell {n} faces, open top, 2 mm"), || {
            run(&mut s, "model.shell", json!({"faces": top, "thickness": 2}))
        });
        assert_eq!(r["feature"]["status"], "ok", "{r}");
        note(&format!("shell ({n} faces)"), ms);
    }

    // ---- Patterns and mirror of 100 instances ----
    {
        let mut s = Session::new();
        let b = bracket(&mut s);
        let (r, ms) = timed("rectangular pattern 100 brackets", || {
            run(
                &mut s,
                "model.pattern_linear",
                json!({"bodies": [b], "direction": [0, 1, 0], "spacing": 60, "count": 100}),
            )
        });
        assert_eq!(created(&r).len(), 99);
        note("rectangular pattern, 100 instances", ms);
        let all: Vec<String> = s
            .document
            .bodies()
            .keys()
            .map(|id| crate::body_id_to_string(*id))
            .collect();
        let (r, ms) = timed("mirror 100 brackets", || {
            run(
                &mut s,
                "model.mirror",
                json!({"bodies": all, "plane": "YZ"}),
            )
        });
        assert_eq!(created(&r).len(), 100);
        note("mirror, 100 bodies", ms);
    }
    {
        let mut s = Session::new();
        let b = bracket(&mut s);
        let (r, ms) = timed("circular pattern 100 brackets", || {
            run(
                &mut s,
                "model.pattern_circular",
                json!({"bodies": [b], "axis_origin": [-1000, 0, 0], "count": 100}),
            )
        });
        assert_eq!(created(&r).len(), 99);
        note("circular pattern, 100 instances", ms);
    }
    {
        // Joined: 100 overlapping copies into one body.
        let mut s = Session::new();
        let b = first(&run(
            &mut s,
            "model.box",
            json!({"corner": [0, 0, 0], "size": [10, 10, 5]}),
        ));
        let c = first(&run(
            &mut s,
            "model.cylinder",
            json!({"base": [5, 5, 0], "radius": 3, "height": 12}),
        ));
        run(
            &mut s,
            "model.combine",
            json!({"target": b, "tools": [c], "operation": "join"}),
        );
        let (r, ms) = timed("rectangular pattern 100 joined (overlapping)", || {
            run(
                &mut s,
                "model.pattern_linear",
                json!({"bodies": [b], "direction": [1, 0, 0], "spacing": 8, "count": 100, "join": true}),
            )
        });
        assert_eq!(r["feature"]["status"], "ok", "{r}");
        let v = vol(&s, &b);
        let want = (8.0 * 99.0 + 10.0) * 10.0 * 5.0 + 100.0 * std::f64::consts::PI * 9.0 * 7.0;
        assert!(rel(v, want) < 1e-3, "{v} vs {want}");
        note("rectangular pattern, 100 instances joined", ms);
        let v = run(&mut s, "body.info", json!({"body": b}));
        assert_eq!(v["validation_issues"], json!([]));
    }

    // ---- Every other MODIFY command on the bracket ----
    {
        let mut s = Session::new();
        let b = bracket(&mut s);
        let top = plane_face(&s, &b, [0.0, 0.0, 10.0], [0.0, 0.0, 1.0]);
        let corner = line_edge(&s, &b, [0.0, 0.0, 5.0]);
        let sides: Vec<String> = [
            ([0.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
            ([80.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ]
        .iter()
        .map(|(p, n)| plane_face(&s, &b, *p, *n))
        .collect();
        let k = first(&run(
            &mut s,
            "model.box",
            json!({"corner": [100, 0, 0], "size": [10, 10, 10]}),
        ));
        let kb = plane_face(&s, &k, [0.0, 0.0, 0.0], [0.0, 0.0, -1.0]);
        for (label, name, args) in [
            (
                "press pull (face)",
                "model.press_pull",
                json!({"faces": [top], "distance": 1}),
            ),
            (
                "fillet 1 edge",
                "model.fillet",
                json!({"edges": [corner], "radius": 2}),
            ),
            (
                "chamfer 1 edge",
                "model.chamfer",
                json!({"edges": [corner], "distance": 2}),
            ),
            (
                "offset face",
                "model.offset_face",
                json!({"faces": [top], "distance": 1}),
            ),
            (
                "draft 2 faces",
                "model.draft",
                json!({"faces": sides, "angle": 3}),
            ),
            (
                "shell (bracket, open top)",
                "model.shell",
                json!({"faces": [top], "thickness": 1}),
            ),
            ("scale", "model.scale", json!({"bodies": [b], "factor": 2})),
            (
                "move",
                "model.move",
                json!({"bodies": [b], "translation": [1, 2, 3], "angle": 30}),
            ),
            (
                "align",
                "model.align",
                json!({"from": {"face": kb}, "to": {"face": top}}),
            ),
            (
                "split face",
                "model.split_face",
                json!({"faces": [top], "plane": "YZ", "offset": 40}),
            ),
            (
                "split body",
                "model.split_body",
                json!({"body": b, "plane": "YZ", "offset": 40}),
            ),
            (
                "replace face",
                "model.replace_face",
                json!({"faces": [top], "target": "XY"}),
            ),
            (
                "combine cut (bracket − block)",
                "model.combine",
                json!({"target": b, "tools": [k], "operation": "cut", "keep_tools": true}),
            ),
            (
                "mirror join",
                "model.mirror",
                json!({"bodies": [b], "plane": "YZ", "join": true}),
            ),
            (
                "deform twist",
                "model.deform",
                json!({"bodies": [b], "type": "twist", "angle": 20}),
            ),
            (
                "deform bend",
                "model.deform",
                json!({"bodies": [b], "type": "bend", "angle": 30}),
            ),
            ("lattice 2×2×2", "model.lattice", json!({"bodies": [b]})),
            ("remove body", "body.delete", json!({"body": k})),
        ] {
            let d0 = s.document.undo_depth();
            let (r, ms) = timed(label, || match crate::execute(&mut s, name, &args) {
                Ok(v) => v,
                Err(e) => json!({"error": e.to_string()}),
            });
            note(
                &format!(
                    "{label}{}",
                    if r.get("error").is_some() {
                        " (refused)"
                    } else {
                        ""
                    }
                ),
                ms,
            );
            if s.document.undo_depth() > d0 {
                run(&mut s, "document.undo", json!({}));
            }
        }
    }
    eprintln!("\n| Operation | ms |\n|---|---|");
    for (l, ms) in &rows {
        eprintln!("| {l} | {ms:.1} |");
    }
}

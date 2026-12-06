//! Timings of the sketch creation area on big inputs (the performance part
//! of `docs/audits/audit-sketch-create.md`): the snap search under the
//! cursor and the profile extraction on a sketch of about 2800 curves, the
//! frames while a drawing tool hovers over it, and the first frames after
//! entering a sketch on a model with 400 holes and another big sketch beside
//! it. Where this audit changed an algorithm, the old one is timed beside
//! the new one on the same input. Ignored timing tests:
//! `cargo test -p cad-app perf_create -- --ignored --nocapture --test-threads 1`.

use super::harness::*;
use crate::sketch_mode::{SketchOptions, SketchTool};
use crate::sketch_snap::{self, SnapKind, SnapOptions};
use crate::sketch_tools::LineMode;
use cad_math::{Tolerance, Vec2};
use cad_sketch::{EntityId, Sketch};
use serde_json::json;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// A grid of 20 × 25 rectangles, every other one a centre rectangle with
/// its two construction diagonals (2500 lines, 500 of them construction),
/// with a circle in every other cell (250 circles), and ten long
/// construction and ten long normal lines across the grid: 2770 curves,
/// about 770 profiles.
pub(super) fn big_sketch(sk: &mut Sketch) {
    for i in 0..20 {
        for j in 0..25 {
            let (x, y) = (i as f64 * 12.0, j as f64 * 9.0);
            if (i + j) % 2 == 0 {
                sk.add_rectangle_2pt(v(x, y), v(x + 10.0, y + 7.0)).unwrap();
                sk.add_circle_center(v(x + 5.0, y + 3.5), 2.0).unwrap();
            } else {
                sk.add_rectangle_center(v(x + 5.0, y + 3.5), v(x + 10.0, y + 7.0))
                    .unwrap();
            }
        }
    }
    for k in 0..10 {
        let y = 4.0 + k as f64 * 22.0;
        let l = sk.add_line(v(-5.0, y), v(245.0, y + 3.0));
        sk.set_construction(l, true);
        sk.add_line(v(-5.0, y + 11.0), v(245.0, y + 6.0));
    }
}

fn stats(times: &[Duration]) -> String {
    let n = times.len().max(1) as f64;
    let mean = times.iter().map(Duration::as_secs_f64).sum::<f64>() / n;
    let max = times.iter().map(Duration::as_secs_f64).fold(0.0, f64::max);
    format!("mean {:.3} ms, max {:.3} ms", mean * 1e3, max * 1e3)
}

fn time<R>(what: &str, f: impl FnOnce() -> R) -> R {
    let t = Instant::now();
    let r = f();
    eprintln!("{what}: {:.3} ms", t.elapsed().as_secs_f64() * 1e3);
    r
}

/// Cursor positions over the grid: on corners, edges, midpoints, circles
/// and empty space.
fn cursor_path() -> Vec<Vec2> {
    (0..200)
        .map(|k| {
            let t = k as f64 * 0.37;
            v(
                (t * 7.3).rem_euclid(240.0),
                (t * 5.1 + (t * 0.9).sin() * 3.0).rem_euclid(225.0),
            )
        })
        .collect()
}

/// `hidden_entities` as it was before this audit (a `Vec::contains` per
/// curve and point): the baseline of the timing below.
fn hidden_entities_before(sk: &Sketch, o: &SketchOptions) -> Vec<EntityId> {
    let hides = |id: EntityId| {
        (!o.show_construction && sk.is_construction(id))
            || (!o.show_projected && sk.is_reference(id))
    };
    let mut out: Vec<EntityId> = sk.curves().filter(|c| hides(*c)).collect();
    let mut shown_points: HashSet<EntityId> = HashSet::new();
    let mut used_points: HashSet<EntityId> = HashSet::new();
    for c in sk.curves() {
        let Some(e) = sk.entities.get(&c) else {
            continue;
        };
        for p in e.points() {
            used_points.insert(p);
            if !out.contains(&c) {
                shown_points.insert(p);
            }
        }
    }
    for (p, _) in sk.points() {
        if p == Sketch::ORIGIN {
            continue;
        }
        let only_hidden = used_points.contains(&p) && !shown_points.contains(&p);
        if only_hidden || (!o.show_construction && sk.is_construction(p)) {
            out.push(p);
        }
    }
    out
}

#[test]
#[ignore = "timing; run with --ignored --nocapture"]
fn perf_create_snap_and_profiles_on_a_2000_curve_sketch() {
    let mut sk = Sketch::with_origin();
    big_sketch(&mut sk);
    let curves = sk.curves().count();
    eprintln!("sketch: {} entities, {curves} curves", sk.entities.len());

    // The snap search itself, as a drawing tool asks for it on every move
    // (radius: 8 points at the test camera, about 0.6 mm).
    let path = cursor_path();
    let opts = SnapOptions {
        radius: 0.6,
        hv_ref: Some(v(100.0, 100.0)),
        hv_min_len: 1.0,
        grid: Some(1.0),
        ..Default::default()
    };
    let mut times = Vec::new();
    let mut kinds = 0;
    for c in &path {
        let t = Instant::now();
        let s = std::hint::black_box(sketch_snap::find_snap(&sk, *c, &opts));
        times.push(t.elapsed());
        kinds += usize::from(!matches!(s.kind, None | Some(SnapKind::Grid)));
    }
    eprintln!(
        "find_snap ({} moves, {kinds} on geometry): {}",
        path.len(),
        stats(&times)
    );
    let (slow, _) = times.iter().enumerate().max_by_key(|(_, t)| **t).unwrap();
    let t = Instant::now();
    let s = sketch_snap::find_snap(&sk, path[slow], &opts);
    eprintln!(
        "slowest move at {:?} ({:?}), again: {:.3} ms",
        path[slow],
        s.kind,
        t.elapsed().as_secs_f64() * 1e3
    );

    // The constraint glyphs' specs (what a frame builds before painting
    // them), fastest of five.
    let mut best = Duration::MAX;
    let mut n = 0;
    for _ in 0..5 {
        let t = Instant::now();
        n = crate::sketch_glyphs::glyph_specs(&sk).len();
        best = best.min(t.elapsed());
    }
    eprintln!(
        "constraint glyph specs ({n} glyphs), fastest of 5: {:.3} ms",
        best.as_secs_f64() * 1e3
    );

    // Show Construction Geometries off: the hidden list, then the snap
    // search consulting it for every entity.
    let o = SketchOptions {
        show_construction: false,
        ..Default::default()
    };
    let before = time("hidden_entities before (Vec::contains)", || {
        hidden_entities_before(&sk, &o)
    });
    let hidden = time("hidden_entities now (set, sorted)", || {
        crate::sketch_mode::hidden_entities(&sk, &o)
    });
    let mut a = before.clone();
    a.sort_unstable();
    assert_eq!(a, hidden, "the same entities");
    eprintln!("hidden: {} entities", hidden.len());
    let ids: Vec<EntityId> = sk.entities.keys().copied().collect();
    time("one pass of the skip test, before (linear)", || {
        ids.iter().filter(|id| before.contains(id)).count()
    });
    time("one pass of the skip test, now (bisection)", || {
        ids.iter()
            .filter(|id| hidden.binary_search(id).is_ok())
            .count()
    });
    let opts_hidden = SnapOptions {
        hidden: &hidden,
        ..opts.clone()
    };
    let mut times = Vec::new();
    for c in &path {
        let t = Instant::now();
        std::hint::black_box(sketch_snap::find_snap(&sk, *c, &opts_hidden));
        times.push(t.elapsed());
    }
    eprintln!("find_snap, construction hidden: {}", stats(&times));

    // Profile extraction: cold (a fresh memo each time), and with the memo
    // after one point moved; the fastest of seven runs (the machine is
    // shared).
    let tol = Tolerance::default();
    let fastest = |f: &mut dyn FnMut() -> usize| -> (Duration, usize) {
        let mut best = Duration::MAX;
        let mut n = 0;
        for _ in 0..7 {
            let t = Instant::now();
            n = f();
            best = best.min(t.elapsed());
        }
        (best, n)
    };
    let (cold, n) = fastest(&mut || {
        let mut memo = cad_sketch::profile::ProfileMemo::default();
        cad_sketch::profile::extract_profiles_with(&sk, &tol, &mut memo).len()
    });
    eprintln!(
        "extract_profiles cold, fastest of 7: {:.3} ms ({n} profiles)",
        cold.as_secs_f64() * 1e3
    );
    let mut memo = cad_sketch::profile::ProfileMemo::default();
    let profiles = cad_sketch::profile::extract_profiles_with(&sk, &tol, &mut memo);
    time("exact areas of all profiles (loop_area)", || {
        profiles
            .iter()
            .map(|p| cad_sketch::profile::loop_area(&p.outer))
            .sum::<f64>()
    });
    let corner = sk.points().nth(5).unwrap();
    let mut k = 0.0;
    let (moved, n2) = fastest(&mut || {
        // A different spot each time, so the memo misses that corner.
        k += 1.0;
        sk.set_point(corner.0, corner.1 + v(0.03 * k, 0.02 * k));
        cad_sketch::profile::extract_profiles_with(&sk, &tol, &mut memo).len()
    });
    eprintln!(
        "extract_profiles after one point moved (memo), fastest of 7: {:.3} ms",
        moved.as_secs_f64() * 1e3
    );
    assert_eq!(n2, profiles.len());
}

#[test]
#[ignore = "timing; run with --ignored --nocapture"]
fn perf_create_frames_while_drawing_over_a_2000_curve_sketch() {
    let mut h = Harness::new();
    let id = h.sketch;
    h.app.session.document.edit_sketch(id, big_sketch).unwrap();
    time("regenerate (solve + profiles)", || {
        h.app.session.regenerate()
    });
    time("first frame", || h.frame(vec![]));
    let path = cursor_path();
    for (name, tool) in [
        ("Select", SketchTool::Select),
        ("Line", SketchTool::Line(LineMode::TwoPoint)),
    ] {
        h.tool(tool);
        if tool != SketchTool::Select {
            h.click(v(0.5, 0.5));
        }
        let mut times = Vec::new();
        for c in path.iter().take(60) {
            let t = Instant::now();
            h.move_to(*c);
            times.push(t.elapsed());
        }
        eprintln!("{name} hover frames: {}", stats(&times));
        h.key(egui::Key::Escape);
    }
    // Show Construction Geometries off.
    h.app.sketch.options.show_construction = false;
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    let mut times = Vec::new();
    for c in path.iter().take(60) {
        let t = Instant::now();
        h.move_to(*c);
        times.push(t.elapsed());
    }
    eprintln!("Line hover frames, construction hidden: {}", stats(&times));
    h.key(egui::Key::Escape);
    h.app.sketch.options.show_construction = true;
    // What the frame time is made of: the same hover with the constraint
    // glyphs, the points and the profile fill switched off in turn.
    for (name, set) in [
        ("no constraint glyphs", (false, true, true)),
        ("no points", (true, false, true)),
        ("no profile fill", (true, true, false)),
        ("none of the three", (false, false, false)),
    ] {
        let o = &mut h.app.sketch.options;
        (o.show_constraints, o.show_points, o.show_profile) = set;
        h.tool(SketchTool::Line(LineMode::TwoPoint));
        let mut times = Vec::new();
        for c in path.iter().take(40) {
            let t = Instant::now();
            h.move_to(*c);
            times.push(t.elapsed());
        }
        eprintln!("Line hover frames, {name}: {}", stats(&times));
        h.key(egui::Key::Escape);
    }
    let o = &mut h.app.sketch.options;
    (o.show_constraints, o.show_points, o.show_profile) = (true, true, true);
    // One rectangle drawn beside the grid: commit and regeneration.
    h.tool(SketchTool::Rectangle(Default::default()));
    h.click(v(250.0, 10.0));
    time("rectangle commit (with the regeneration)", || {
        h.click(v(260.0, 20.0))
    });
    time("frame after the commit", || h.frame(vec![]));
}

#[test]
#[ignore = "timing; run with --ignored --nocapture"]
fn perf_create_entering_a_sketch_on_a_big_model() {
    let (mut hl, mut app) = crate::headless::new_app(1.0);
    // A plate and 400 blocks standing on it (4800 block edges: the model
    // the reference snaps gather). (A plate with 400 holes cut in one
    // extrude would be the natural model, but that cut takes hours: an
    // open issue of the audit, see `cut_time_by_hole_count` in cad-api.)
    app.run(
        "model.box",
        json!({"corner": [-10, -10, -10], "size": [260, 245, 10]}),
    )
    .unwrap();
    time("400 blocks (400 model.box commands)", || {
        for i in 0..20 {
            for j in 0..20 {
                app.run(
                    "model.box",
                    json!({"corner": [i * 12, j * 11, 0], "size": [8, 7, 5]}),
                )
                .unwrap();
            }
        }
    });
    // A big finished sketch beside it (snapped to as reference geometry).
    app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    let other = app.session.active_sketch.unwrap();
    app.session.document.edit_sketch(other, big_sketch).unwrap();
    app.session.regenerate();
    app.run("sketch.finish", json!({})).unwrap();
    time("settling the model view", || hl.settle(&mut app, 2));
    let edges: usize = app
        .session
        .document
        .bodies()
        .values()
        .map(|b| b.edges.len())
        .sum();
    eprintln!(
        "model: {} bodies, {edges} edges",
        app.session.document.bodies().len()
    );
    // The reference geometry of the big sketch, gathered the old way (a
    // role query per point) and the new one.
    {
        let solved = app.session.document.solved_sketch(other).unwrap();
        let sk = &solved.sketch;
        time(
            "point roles of the other sketch, before (per point)",
            || {
                sk.points()
                    .filter(|(id, _)| sketch_snap::point_role(sk, *id) == SnapKind::Center)
                    .count()
            },
        );
        time("point roles of the other sketch, now (one pass)", || {
            let roles = sketch_snap::point_roles(sk);
            sk.points()
                .filter(|(id, _)| roles.get(id) == Some(&SnapKind::Center))
                .count()
        });
    }
    // The same model hovered without a sketch: the frame cost of the model
    // itself, the baseline of the sketch frames below.
    let mut times = Vec::new();
    for k in 0..20 {
        let ev = crate::headless::pointer_move(300.0 + k as f32 * 7.0, 300.0 + k as f32 * 3.0);
        let t = Instant::now();
        hl.app_texts_with(&mut app, vec![ev]);
        times.push(t.elapsed());
    }
    eprintln!("model hover frames, no sketch: {}", stats(&times));
    // A sketch on the plate's top face (z = 0, under the blocks).
    let plate = *app.session.document.bodies().keys().next().unwrap();
    let faces = app
        .run(
            "body.faces",
            json!({"body": cad_api::body_id_to_string(plate)}),
        )
        .unwrap();
    let top = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["normal"][2].as_f64().unwrap() > 0.99)
        .map(|f| f["name"].as_str().unwrap().to_string())
        .unwrap();
    let plane = format!("{}/{}", cad_api::body_id_to_string(plate), top);
    time("sketch.create on the face", || {
        app.run("sketch.create", json!({"plane": plane})).unwrap();
        app.enter_sketch_view();
    });
    for k in 0..3 {
        time(&format!("frame {k} after entering"), || {
            hl.settle(&mut app, 1)
        });
    }
    eprintln!(
        "reference geometry: {} points, {} curves",
        app.ref_snap.geometry.points.len(),
        app.ref_snap.geometry.curves.len()
    );
    // What the first frame is made of. The reference geometry, gathered on
    // one thread (as before the audit's second round) and on the pool: the
    // same result, timed as the fastest of five.
    {
        let active = app.session.active_sketch.unwrap();
        let frame = app.session.document.plane_of(active).unwrap();
        let (doc, meshes) = (&app.session.document, &app.scene.bodies);
        let best = |threads: Option<usize>| {
            let mut b = Duration::MAX;
            let mut g = None;
            for _ in 0..5 {
                let t = Instant::now();
                let r = match threads {
                    Some(n) => rayon::ThreadPoolBuilder::new()
                        .num_threads(n)
                        .build()
                        .unwrap()
                        .install(|| crate::sketch_refsnap::gather(doc, meshes, active, &frame)),
                    None => crate::sketch_refsnap::gather(doc, meshes, active, &frame),
                };
                b = b.min(t.elapsed());
                g = Some(r);
            }
            (b, g.unwrap())
        };
        let (serial, a) = best(Some(1));
        let (parallel, b) = best(None);
        assert_eq!(a, b, "the same geometry on one thread and many");
        eprintln!(
            "gathering the reference geometry, fastest of 5: one thread {:.3} ms, the pool ({} threads) {:.3} ms",
            serial.as_secs_f64() * 1e3,
            rayon::current_num_threads(),
            parallel.as_secs_f64() * 1e3
        );
    }
    // A frame that gathers it again (the cache dropped) against one that
    // finds it cached: the difference is the gathering inside a frame.
    let mut cold = Vec::new();
    let mut warm = Vec::new();
    for _ in 0..5 {
        app.ref_snap = Default::default();
        let t = Instant::now();
        hl.settle(&mut app, 1);
        cold.push(t.elapsed());
        let t = Instant::now();
        hl.settle(&mut app, 1);
        warm.push(t.elapsed());
    }
    eprintln!(
        "sketch frames with the reference geometry gathered in them: {}; cached: {}",
        stats(&cold),
        stats(&warm)
    );
    // The sketch state entering resets (`SketchState::reset`: the curve
    // polylines of the sketches drawn, the hidden lists, the profile fill),
    // with the reference geometry cached.
    let mut reset = Vec::new();
    for _ in 0..5 {
        app.sketch.reset();
        let t = Instant::now();
        hl.settle(&mut app, 1);
        reset.push(t.elapsed());
    }
    eprintln!(
        "sketch frames after the sketch state was reset: {}",
        stats(&reset)
    );
    let mut curves = Vec::new();
    for _ in 0..5 {
        app.sketch.curve_cache.clear();
        let t = Instant::now();
        hl.settle(&mut app, 1);
        curves.push(t.elapsed());
    }
    eprintln!(
        "sketch frames rebuilding the curve polylines only: {}",
        stats(&curves)
    );
    // The camera's move to the sketch (Look At) on its own: a model frame
    // from a new view, no sketch.
    app.run("sketch.finish", json!({})).unwrap();
    hl.settle(&mut app, 2);
    let mut moved = Vec::new();
    for k in 0..5 {
        app.camera.distance *= if k % 2 == 0 { 1.1 } else { 1.0 / 1.1 };
        let t = Instant::now();
        hl.settle(&mut app, 1);
        moved.push(t.elapsed());
    }
    eprintln!(
        "model frames after a camera move, no sketch: {}",
        stats(&moved)
    );
    app.run(
        "sketch.activate",
        json!({"id": app.session.document.features().last().unwrap().id.0}),
    )
    .unwrap();
    app.enter_sketch_view();
    hl.settle(&mut app, 2);
    // Hovering with the Line tool over the model (reference snaps).
    app.sketch.activate(SketchTool::Line(LineMode::TwoPoint));
    let mut times = Vec::new();
    for k in 0..40 {
        let ev = crate::headless::pointer_move(300.0 + k as f32 * 7.0, 300.0 + k as f32 * 3.0);
        let t = Instant::now();
        hl.app_texts_with(&mut app, vec![ev]);
        times.push(t.elapsed());
    }
    eprintln!("Line hover frames over the model: {}", stats(&times));
    app.sketch.options.snaps.other_geometry = false;
    let mut times = Vec::new();
    for k in 0..40 {
        let ev = crate::headless::pointer_move(300.0 + k as f32 * 7.0, 300.0 + k as f32 * 3.0);
        let t = Instant::now();
        hl.app_texts_with(&mut app, vec![ev]);
        times.push(t.elapsed());
    }
    eprintln!(
        "Line hover frames, no snaps to other geometry: {}",
        stats(&times)
    );
}

//! Blends round 3 (Janelle's tests of 2026-10-11): a figure-8 drawn as
//! one self-crossing closed fit spline, and large fillets on a hexagon
//! prism.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};

fn info(s: &mut Session, body: &str) -> Value {
    let v = run(s, "body.info", json!({"body": body}));
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v
}

/// The 'body/name' of every edge of `body` whose midpoint satisfies `at`.
fn edges_where(s: &mut Session, body: &str, at: impl Fn([f64; 3]) -> bool) -> Vec<String> {
    let v = run(s, "body.edges", json!({"body": body}));
    v["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| {
            let m = &e["mid"];
            at([
                m[0].as_f64().unwrap(),
                m[1].as_f64().unwrap(),
                m[2].as_f64().unwrap(),
            ])
        })
        .map(|e| format!("{body}/{}", e["name"].as_str().unwrap()))
        .collect()
}

/// FIL-16: the figure-8 drawn as one closed fit spline through points
/// around (±20, 0) and (0, ±8) that crosses itself at the origin makes
/// two profiles (the lobes); one Extrude makes two bodies touching along
/// the vertical line through the crossing; each lobe's top outline
/// (tangent chain) is rounded on its own side, loses material and
/// validates; the names survive a regeneration; a fillet on one lobe
/// leaves the other alone.
#[test]
fn a_figure8_spline_extrudes_to_two_lobes_that_round_on_their_own_sides() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({"plane": "xy"}));
    let r = run(
        &mut s,
        "sketch.spline",
        json!({"points": [[-20.0, 0.0], [-12.0, 8.0], [0.0, 0.0], [12.0, -8.0], [20.0, 0.0], [12.0, 8.0], [0.0, 0.0], [-12.0, -8.0]], "closed": true}),
    );
    assert_eq!(r["profiles"], 2, "{r}");
    let r = run(&mut s, "model.extrude", json!({"distance": 10}));
    let bodies: Vec<String> = r["feature"]["created"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(bodies.len(), 2, "{r}");
    let mut before = Vec::new();
    for b in &bodies {
        let v = info(&mut s, b);
        assert_eq!(v["faces"], 4, "{v}");
        assert_eq!(v["shells"], 1, "{v}");
        before.push(v["volume"].as_f64().unwrap());
        // The vertical edge through the crossing belongs to both bodies.
        let at_crossing = edges_where(&mut s, b, |m| m[0].abs() < 1e-6 && m[1].abs() < 1e-6);
        assert_eq!(at_crossing.len(), 1, "{b}");
    }
    // The outline of both lobes in one fillet is refused clearly (edges of
    // one body per fillet); each lobe on its own is rounded.
    let mut all_top = Vec::new();
    for b in &bodies {
        all_top.extend(edges_where(&mut s, b, |m| (m[2] - 10.0).abs() < 1e-6));
    }
    assert_eq!(all_top.len(), 4);
    let err = execute(
        &mut s,
        "model.fillet",
        &json!({"edges": all_top, "radius": 2, "tangent_chain": true}),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("one body"), "{err}");
    let mut fillets = Vec::new();
    for (i, b) in bodies.iter().enumerate() {
        let top = edges_where(&mut s, b, |m| (m[2] - 10.0).abs() < 1e-6);
        assert_eq!(top.len(), 2, "{b}");
        let r = run(
            &mut s,
            "model.fillet",
            json!({"edges": [top[0].clone()], "radius": 2, "tangent_chain": true}),
        );
        assert_eq!(r["feature"]["status"], "ok", "{r}");
        fillets.push(r["feature"]["id"].clone());
        let v = info(&mut s, b);
        assert_eq!(v["faces"], 6, "{v}");
        let after = v["volume"].as_f64().unwrap();
        assert!(after < before[i] - 10.0, "{b}: {} -> {after}", before[i]);
        before[i] = after;
    }
    // The first fillet left the second lobe alone: its volume was the
    // extrusion's until its own fillet.
    let v = info(&mut s, &bodies[1]);
    assert!((v["volume"].as_f64().unwrap() - before[1]).abs() < 1e-9);
    // A regeneration (the radius edited) finds the same edges again and
    // keeps both fillets.
    for f in &fillets {
        run(
            &mut s,
            "feature.edit",
            json!({"id": f, "changes": {"radius": "1.5 mm"}}),
        );
    }
    for (i, b) in bodies.iter().enumerate() {
        let v = info(&mut s, b);
        assert_eq!(v["faces"], 6, "{v}");
        let after = v["volume"].as_f64().unwrap();
        assert!(after > before[i], "{b}: a smaller round removes less");
    }
    let feats = run(&mut s, "feature.list", json!({}));
    let bad: Vec<&Value> = feats["features"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["status"] != "ok")
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}

/// FIL-17: Janelle's hexagon through the commands: a regular hexagon of
/// side 20 (`sketch.polygon`, circumradius 20) extruded 30, its six
/// vertical edges filleted. Below the inradius the body validates with
/// the analytic volume; edited to the inradius the body is the full
/// round, a cylinder; edited past it the feature fails at once naming
/// both edges, the face and the limit, and never leaves sheets behind;
/// edited back below the limit it regenerates.
#[test]
fn a_hexagon_prism_rounds_up_to_the_full_round_and_refuses_past_it() {
    let mut s = Session::new();
    run(&mut s, "sketch.create", json!({"plane": "xy"}));
    run(
        &mut s,
        "sketch.polygon",
        json!({"center": [0, 0], "radius": 20, "sides": 6}),
    );
    let r = run(&mut s, "model.extrude", json!({"distance": 30}));
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let v0 = info(&mut s, &b)["volume"].as_f64().unwrap();
    let vertical = edges_where(&mut s, &b, |m| (m[2] - 15.0).abs() < 1e-6);
    assert_eq!(vertical.len(), 6);
    let a = 20.0 * (60f64).to_radians().sin();
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": vertical, "radius": 5, "tangent_chain": true}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let fillet = r["feature"]["id"].clone();
    let removed = 6.0 * 25.0 * ((30f64).to_radians().tan() - std::f64::consts::PI / 6.0) * 30.0;
    let v = info(&mut s, &b)["volume"].as_f64().unwrap();
    assert!(
        (v - (v0 - removed)).abs() < 5e-3 * v0,
        "{v} vs {}",
        v0 - removed
    );
    // The full round.
    run(
        &mut s,
        "feature.edit",
        json!({"id": fillet, "changes": {"radius": format!("{a} mm")}}),
    );
    let v = info(&mut s, &b);
    assert_eq!(v["faces"], 3, "{v}");
    let want = std::f64::consts::PI * a * a * 30.0;
    let vol = v["volume"].as_f64().unwrap();
    assert!((vol - want).abs() < 5e-3 * want, "{vol} vs {want}");
    // Past it: refused at once, the body kept as it was before the fillet.
    let t = std::time::Instant::now();
    let r = execute(
        &mut s,
        "feature.edit",
        &json!({"id": fillet, "changes": {"radius": "18 mm", "auto_limit": false}}),
    );
    assert!(t.elapsed().as_millis() < 1000, "{:?}", t.elapsed());
    let err = match r {
        Ok(v) => v.to_string(),
        Err(e) => e.to_string(),
    };
    assert!(err.contains("meets the fillet of edge"), "{err}");
    assert!(err.contains("about 17.32"), "{err}");
    let v = info(&mut s, &b);
    assert_eq!(v["faces"], 8, "{v}");
    assert!((v["volume"].as_f64().unwrap() - v0).abs() < 1e-6 * v0);
    // Back below the limit.
    run(
        &mut s,
        "feature.edit",
        json!({"id": fillet, "changes": {"radius": "10 mm"}}),
    );
    let v = info(&mut s, &b);
    assert_eq!(v["faces"], 14, "{v}");
}

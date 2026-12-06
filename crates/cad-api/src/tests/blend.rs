//! `sketch.blend` (Blend Curve) and the `curvature` kind of
//! `sketch.constrain`: continuity measured at the joints of the solved
//! sketch, one undo step, refusals that change nothing.

use super::{entity_count, ids, info, new_sketch, run};
use crate::{Session, execute};
use cad_geom::Curve2;
use cad_math::Vec2;
use cad_sketch::{EntityId, Sketch};
use serde_json::{Value, json};

fn solved(s: &Session) -> Sketch {
    s.document
        .solved_sketch(s.active_sketch.unwrap())
        .unwrap()
        .sketch
        .clone()
}

fn first(r: &Value) -> u64 {
    ids(&r["entities"])[0]
}

/// The outward unit tangent (continuing the curve past `end`) and the
/// curvature vector of `curve` at its end point `end`.
fn end_frame(sk: &Sketch, curve: u64, end: u64) -> (Vec2, Vec2) {
    let (curve, end) = (EntityId(curve as u32), EntityId(end as u32));
    let (first, _) = sk.curve_ends(curve).unwrap();
    let g = sk.curve(curve).unwrap();
    let at_start = first == end;
    let t = if at_start {
        g.interval.t0
    } else {
        g.interval.t1
    };
    let tangent = g.curve.deriv(t).normalize();
    let k = match &g.curve {
        Curve2::Line(_) => Vec2::ZERO,
        Curve2::Circle(c) => {
            let p = g.curve.eval(t);
            (c.center - p) / (c.radius * c.radius)
        }
        Curve2::BSpline(n) => {
            let d = n.derivs(t, 2);
            let (d1, d2) = (d[1].truncate(), d[2].truncate());
            (d2 - tangent * d2.dot(tangent)) / d1.length_squared()
        }
        other => panic!("{other:?}"),
    };
    (if at_start { -tangent } else { tangent }, k)
}

/// Checks both joints of a blend: tangent (and with `g2` the same
/// curvature) where it meets each curve.
fn assert_smooth(s: &Session, r: &Value, curves: [u64; 2], g2: bool) {
    let sk = solved(s);
    let spline = r["spline"].as_u64().unwrap();
    let cps = ids(&r["control_points"]);
    let joined = ids(&r["joined"]);
    for (i, (curve, blend_end)) in [(curves[0], cps[0]), (curves[1], *cps.last().unwrap())]
        .into_iter()
        .enumerate()
    {
        let (tc, kc) = end_frame(&sk, curve, joined[i]);
        let (tb, kb) = end_frame(&sk, spline, blend_end);
        assert!((tc + tb).length() < 1e-7, "joint {i}: {tc:?} {tb:?}");
        if g2 {
            let scale = kc.length().max(kb.length()).max(1e-3);
            assert!(
                (kc - kb).length() < 1e-6 * scale,
                "joint {i}: {kc:?} {kb:?}"
            );
        }
    }
}

#[test]
fn a_tangent_blend_joins_two_lines_and_follows_them() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let a = first(&run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [10, 0]}),
    ));
    let b = first(&run(
        &mut s,
        "sketch.line",
        json!({"start": [30, 10], "end": [40, 10]}),
    ));
    let before = entity_count(&mut s);
    let r = run(&mut s, "sketch.blend", json!({"entities": [a, b]}));
    assert_eq!(r["continuity"], "g1");
    assert_eq!(ids(&r["control_points"]).len(), 4);
    assert_eq!(ids(&r["joints"]).len(), 4);
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
    // One spline more (its control points are points of the sketch).
    let spline = r["spline"].as_u64().unwrap();
    let e = info(&mut s)["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == spline)
        .cloned()
        .unwrap();
    assert_eq!(
        (e["kind"].as_str(), e["fit"].as_bool()),
        (Some("spline"), Some(false))
    );
    assert!(entity_count(&mut s) > before);
    assert_smooth(&s, &r, [a, b], false);
    // The joints hold when a line turns.
    let line_b = info(&mut s)["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == b)
        .cloned()
        .unwrap();
    let b_end = line_b["end"].as_u64().unwrap();
    run(
        &mut s,
        "sketch.move_point",
        json!({"point": b_end, "to": [38, 20]}),
    );
    assert_smooth(&s, &r, [a, b], false);
    // One undo step.
    run(&mut s, "document.undo", json!({}));
    run(&mut s, "document.undo", json!({}));
    assert_eq!(entity_count(&mut s), before);
}

#[test]
fn a_curvature_blend_matches_a_conic_and_a_control_point_spline() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let conic = first(&run(
        &mut s,
        "sketch.conic",
        json!({"start": [0, 0], "end": [20, 0], "apex": [8, 10], "rho": 0.4}),
    ));
    let spline = first(&run(
        &mut s,
        "sketch.spline",
        json!({"points": [[40, 5], [48, 15], [55, 2], [62, 9]], "mode": "control_point"}),
    ));
    // Picks near the conic's end (20, 0) and the spline's start (40, 5).
    let r = run(
        &mut s,
        "sketch.blend",
        json!({"entities": [conic, spline], "picks": [[19, 1], [41, 5]], "continuity": "g2"}),
    );
    assert_eq!(r["continuity"], "g2");
    assert_eq!(ids(&r["control_points"]).len(), 6);
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
    let kinds: Vec<String> = info(&mut s)["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["kind"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        kinds.iter().filter(|k| *k == "Curvature").count(),
        2,
        "{kinds:?}"
    );
    assert_smooth(&s, &r, [conic, spline], true);
    // The construction flag and the refusals.
    let r2 = run(
        &mut s,
        "sketch.blend",
        json!({"entities": [conic, spline], "picks": [[1, 0], [61, 9]], "construction": true}),
    );
    let made = r2["spline"].as_u64().unwrap();
    let e = info(&mut s)["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == made)
        .cloned()
        .unwrap();
    assert_eq!(e["construction"], true);
    let circle = first(&run(
        &mut s,
        "sketch.circle",
        json!({"center": [0, 40], "radius": 5}),
    ));
    let n = entity_count(&mut s);
    for bad in [
        json!({"entities": [conic]}),
        json!({"entities": [conic, circle]}),
        json!({"entities": [conic, spline], "continuity": "g3"}),
        json!({"entities": [conic, spline], "picks": [[0, 0]]}),
    ] {
        assert!(execute(&mut s, "sketch.blend", &bad).is_err(), "{bad}");
        assert_eq!(entity_count(&mut s), n, "{bad}");
    }
}

#[test]
fn the_curvature_kind_makes_a_spline_and_a_line_g2() {
    let mut s = Session::new();
    new_sketch(&mut s);
    let line = first(&run(
        &mut s,
        "sketch.line",
        json!({"start": [-20, 0], "end": [0, 0]}),
    ));
    let spline = first(&run(
        &mut s,
        "sketch.spline",
        json!({"points": [[0.5, 1], [6, 3], [12, 7], [20, 4]], "mode": "control_point"}),
    ));
    let sk = solved(&s);
    let (_, l1) = sk.curve_ends(EntityId(line as u32)).unwrap();
    let (s0, _) = sk.curve_ends(EntityId(spline as u32)).unwrap();
    // Apart, the curves have no joint: refused.
    let err = execute(
        &mut s,
        "sketch.constrain",
        &json!({"kind": "curvature", "entities": [spline, line]}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("end to end"), "{err}");
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "coincident", "entities": [l1.0, s0.0]}),
    );
    run(
        &mut s,
        "sketch.constrain",
        json!({"kind": "g2", "entities": [line, spline]}),
    );
    assert_eq!(info(&mut s)["solve"]["status"], "Ok");
    let sk = solved(&s);
    let (tl, kl) = end_frame(&sk, line, l1.0 as u64);
    let (ts, ks) = end_frame(&sk, spline, s0.0 as u64);
    assert!((tl + ts).length() < 1e-7, "{tl:?} {ts:?}");
    // A line has no curvature: the spline leaves the joint straight.
    assert!(kl.length() < 1e-9 && ks.length() < 1e-6, "{ks:?}");
}

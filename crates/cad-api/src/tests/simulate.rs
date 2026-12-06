//! Simulation studies through the commands.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};

/// A 100 × 10 × 10 steel bar along X and the names of its end faces.
fn bar(s: &mut Session) -> (String, String, String) {
    let r = run(
        s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [100, 10, 10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let faces = run(s, "body.faces", json!({"body": b}));
    let list = faces["faces"].as_array().unwrap();
    let by_normal = |x: f64| -> String {
        let f = list
            .iter()
            .find(|f| (f["normal"][0].as_f64().unwrap() - x).abs() < 1e-9)
            .unwrap();
        format!("{}/{}", b, f["name"].as_str().unwrap())
    };
    (b.clone(), by_normal(-1.0), by_normal(1.0))
}

fn num(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or_else(|| panic!("{k} in {v}"))
}

#[test]
fn static_stress_of_a_cantilever() {
    let mut s = Session::new();
    let (b, root, tip) = bar(&mut s);
    let r = run(
        &mut s,
        "simulate.static",
        json!({"body": b, "fixed": [root], "loads": [{"faces": [tip], "force": [0, 0, -100]}], "resolution": 40}),
    );
    // Euler–Bernoulli: 0.19 mm, 60 MPa at the root (bricks run stiff).
    let d = num(&r, "max_displacement_mm");
    assert!(d > 0.12 && d < 0.2, "{r}");
    let sigma = num(&r, "max_von_mises_mpa");
    assert!(sigma > 30.0 && sigma < 80.0, "{r}");
    assert!((num(&r, "safety_factor") - 250.0 / sigma).abs() < 0.01);
    assert!(
        (r["reaction_n"][2].as_f64().unwrap() - 100.0).abs() < 1.0,
        "{r}"
    );
    let view = s.simulation.as_ref().expect("a result to show");
    assert_eq!(view.title, "Von Mises stress");
    assert!((view.max - sigma).abs() < 1e-3);
    // Aluminium bends three times as much.
    run(
        &mut s,
        "material.assign",
        json!({"bodies": [b], "material": "aluminum_6061"}),
    );
    let r2 = run(
        &mut s,
        "simulate.static",
        json!({"body": b, "fixed": [root], "loads": [{"faces": [tip], "force": [0, 0, -100]}], "resolution": 40}),
    );
    let ratio = num(&r2, "max_displacement_mm") / d;
    assert!((ratio - 210.0 / 68.9).abs() < 0.05, "{ratio}");
    run(&mut s, "simulate.clear", json!({}));
    assert!(s.simulation.is_none());
    // Nothing fixed, or nothing loading: refused.
    assert!(execute(&mut s, "simulate.static", &json!({"body": b, "fixed": []})).is_err());
    assert!(
        execute(
            &mut s,
            "simulate.static",
            &json!({"body": b, "fixed": [root]})
        )
        .is_err()
    );
}

#[test]
fn modal_thermal_and_topology() {
    let mut s = Session::new();
    let (b, root, tip) = bar(&mut s);
    let m = run(
        &mut s,
        "simulate.modal",
        json!({"body": b, "fixed": [root], "modes": 2, "resolution": 30}),
    );
    let f = m["frequencies_hz"].as_array().unwrap();
    assert_eq!(f.len(), 2);
    let f1 = f[0].as_f64().unwrap();
    // Euler–Bernoulli: 1.875²/2π · √(EI/ρAL⁴) = 835 Hz.
    assert!(f1 > 800.0 && f1 < 1000.0, "{m}");
    let t = run(
        &mut s,
        "simulate.thermal",
        json!({"body": b, "temperatures": [{"faces": [root], "value": 20}], "heat": [{"faces": [tip], "power": 5}]}),
    );
    // ΔT = QL/kA with steel's 50 W/m·K: 100 K.
    let tmax = num(&t, "max_temperature");
    assert!((tmax - 120.0).abs() < 5.0, "{t}");
    let o = run(
        &mut s,
        "simulate.topology",
        json!({"body": b, "fixed": [root], "loads": [{"faces": [tip], "force": [0, 0, -100]}], "iterations": 6, "resolution": 24}),
    );
    let mesh = o["feature"]["created"][0].as_str().unwrap();
    let info = run(&mut s, "body.info", json!({"body": mesh}));
    assert_eq!(info["kind"], "mesh");
    assert_eq!(info["closed"], true, "{info}");
}

#[test]
fn parametric_optimisation_finds_the_lightest_safe_bar() {
    let mut s = Session::new();
    run(
        &mut s,
        "parameter.set",
        json!({"name": "t", "expression": "10"}),
    );
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": ["40", "t", "t"]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    // Lightest bar of at least 2000 mm³: a 40 mm long square bar of side
    // √50 ≈ 7.07 mm.
    let o = run(
        &mut s,
        "optimize.parameters",
        json!({
            "parameters": [{"name": "t", "min": 2, "max": 12}],
            "objective": {"metric": "mass", "body": b},
            "constraints": [{"metric": "volume", "body": b, "min": 2000}],
            "iterations": 60,
        }),
    );
    let t = o["parameters"]["t"].as_f64().unwrap();
    assert!((t - 50f64.sqrt()).abs() < 0.1, "{o}");
    assert_eq!(o["constraints"][0]["satisfied"], true, "{o}");
    // The parameter keeps the best value.
    let v = run(&mut s, "body.info", json!({"body": b}));
    assert!((v["volume"].as_f64().unwrap() - 40.0 * t * t).abs() < 1.0);
    assert!(
        execute(
            &mut s,
            "optimize.parameters",
            &json!({"parameters": [{"name": "nope", "min": 0, "max": 1}], "objective": {"metric": "mass", "body": b}})
        )
        .is_err()
    );
}

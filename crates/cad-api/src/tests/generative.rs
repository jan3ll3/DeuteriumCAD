//! Generative design through the commands.

use super::run;
use crate::{Session, execute, parse_body_id};
use serde_json::{Value, json};

/// The face of a body through `p` whose outward normal is `n`.
fn face(s: &Session, body: &str, p: [f64; 3], n: [f64; 3]) -> String {
    let b = s
        .document
        .body(parse_body_id(&json!(body)).unwrap())
        .unwrap();
    let pt = cad_math::Point3::new(p[0], p[1], p[2]);
    let n = cad_math::Vec3::new(n[0], n[1], n[2]);
    let (_, f) = b
        .faces
        .iter()
        .find(|(id, f)| {
            f.surface.distance(pt) < 1e-9
                && b.face_normal_at(*id, cad_math::Vec2::ZERO).dot(n) > 0.9
        })
        .unwrap();
    format!("{body}/{}", crate::name_to_string(f.name))
}

fn metric(r: &Value, k: &str) -> f64 {
    r["feature"]["metrics"][k]
        .as_f64()
        .unwrap_or_else(|| panic!("{k}: {r}"))
}

#[test]
fn a_bracket_between_two_pads() {
    let mut s = Session::new();
    let new_box = |s: &mut Session, x: f64| {
        let r = run(
            s,
            "model.box",
            json!({"corner": [x, 0.0, 0.0], "size": [4, 10, 10]}),
        );
        r["feature"]["created"][0].as_str().unwrap().to_string()
    };
    let a = new_box(&mut s, 0.0);
    let b = new_box(&mut s, 44.0);
    let fixed = face(&s, &a, [0.0, 5.0, 5.0], [-1.0, 0.0, 0.0]);
    let load = face(&s, &b, [48.0, 5.0, 5.0], [1.0, 0.0, 0.0]);
    let r = run(
        &mut s,
        "generate.design",
        json!({
            "preserves": [a, b],
            "fixed": [fixed],
            "loads": [{"faces": [load], "force": [0, 0, -500]}],
            "resolution": 24,
            "iterations": 10,
            "margin": 2
        }),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let outcome = r["feature"]["created"][0].as_str().unwrap().to_string();
    let info = run(&mut s, "body.info", json!({ "body": outcome }));
    assert_eq!(info["body_type"], "mesh", "{info}");
    let mass = metric(&r, "mass_g");
    assert!(mass > 6.0 && metric(&r, "safety_factor") > 1.0, "{r}");
    // More material: heavier and stronger.
    let id = r["feature"]["id"].clone();
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"volume_fraction": 0.5}}),
    );
    let got = run(&mut s, "feature.get", json!({ "id": id }));
    assert!(got["metrics"]["mass_g"].as_f64().unwrap() > mass, "{got}");
    // Missing inputs are named.
    let e = execute(
        &mut s,
        "generate.design",
        &json!({"preserves": [a], "fixed": []}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("loads"), "{e}");
}

#[test]
fn load_directions_through_the_command() {
    let mut s = Session::new();
    let new_box = |s: &mut Session, x: f64| {
        let r = run(
            s,
            "model.box",
            json!({"corner": [x, 0.0, 0.0], "size": [4, 10, 10]}),
        );
        r["feature"]["created"][0].as_str().unwrap().to_string()
    };
    let a = new_box(&mut s, 0.0);
    let b = new_box(&mut s, 44.0);
    let cyl = run(
        &mut s,
        "model.cylinder",
        json!({"base": [20.0, 30.0, 0.0], "radius": 3, "height": 5}),
    );
    let cyl = cyl["feature"]["created"][0].as_str().unwrap().to_string();
    let fixed = face(&s, &a, [0.0, 5.0, 5.0], [-1.0, 0.0, 0.0]);
    let load = face(&s, &b, [48.0, 5.0, 5.0], [1.0, 0.0, 0.0]);
    let top = face(&s, &b, [46.0, 5.0, 10.0], [0.0, 0.0, 1.0]);
    let study = |loads: Value| {
        json!({"preserves": [a, b], "fixed": [fixed], "loads": loads,
               "resolution": 24, "iterations": 10, "margin": 2, "volume_fraction": 0.3})
    };
    // The study the command would add, without adding it.
    let g = crate::generative_feature(
        &s,
        &study(json!([{"faces": [load], "magnitude": 300, "direction": top, "flip": true}])),
    )
    .unwrap();
    let d = g.loads[0].direction.as_ref().unwrap();
    assert_eq!((d.magnitude.as_str(), d.flip), ("300", true));
    assert!(matches!(d.along, cad_doc::LoadAlong::Reference(_)));
    let setup = s.document.generative_setup(&g, None).unwrap();
    assert!((setup.loads[0].force - cad_math::Vec3::new(0.0, 0.0, -300.0)).length() < 1e-9);
    assert_eq!(s.document.features().len(), 3, "nothing was added");
    // Normal (the default direction) runs.
    let r = run(
        &mut s,
        "generate.design",
        study(json!([{"faces": [load], "magnitude": 500}])),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    // Refusals name the problem.
    let refused = |s: &mut Session, loads: Value| {
        execute(s, "generate.design", &study(loads))
            .unwrap_err()
            .to_string()
    };
    let e = refused(
        &mut s,
        json!([{"faces": [load], "magnitude": 5, "direction": [0, 0, 0]}]),
    );
    assert!(e.contains("non-zero"), "{e}");
    let round = s
        .document
        .body(parse_body_id(&json!(cyl)).unwrap())
        .unwrap()
        .faces
        .iter()
        .find(|(_, f)| f.surface.as_plane().is_none())
        .map(|(_, f)| format!("{cyl}/{}", crate::name_to_string(f.name)))
        .unwrap();
    let e = refused(
        &mut s,
        json!([{"faces": [load], "magnitude": 5, "direction": round}]),
    );
    assert!(e.contains("planar face"), "{e}");
    let e = refused(&mut s, json!([{"faces": [load]}]));
    assert!(e.contains("magnitude"), "{e}");
    let e = execute(
        &mut s,
        "generate.design",
        &json!({"preserves": [a, b], "obstacles": [b], "fixed": [fixed],
                "loads": [{"faces": [load], "magnitude": 5}]}),
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("both a preserve and an obstacle"), "{e}");
}

#[test]
fn a_static_load_by_magnitude_and_direction() {
    let mut s = Session::new();
    let r = run(
        &mut s,
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": [100, 10, 10]}),
    );
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let fixed = face(&s, &b, [0.0, 5.0, 5.0], [-1.0, 0.0, 0.0]);
    let end = face(&s, &b, [100.0, 5.0, 5.0], [1.0, 0.0, 0.0]);
    let top = face(&s, &b, [50.0, 5.0, 10.0], [0.0, 0.0, 1.0]);
    let stress = |s: &mut Session, load: Value| {
        let v = run(
            s,
            "simulate.static",
            json!({"body": b, "fixed": [fixed], "loads": [load], "resolution": 20}),
        );
        v["max_von_mises_mpa"].as_f64().unwrap()
    };
    let by_force = stress(&mut s, json!({"faces": [end], "force": [0, 0, -100]}));
    let by_vector = stress(
        &mut s,
        json!({"faces": [end], "magnitude": 100, "direction": [0, 0, -2]}),
    );
    let by_face = stress(
        &mut s,
        json!({"faces": [end], "magnitude": 100, "direction": top, "flip": true}),
    );
    assert!((by_force - by_vector).abs() < 1e-9 * by_force.max(1.0));
    assert!((by_force - by_face).abs() < 1e-9 * by_force.max(1.0));
    // Normal pushes along the bar: far less stress than bending it.
    let axial = stress(&mut s, json!({"faces": [end], "magnitude": 100}));
    assert!(
        axial > 0.0 && axial < by_force * 0.5,
        "{axial} vs {by_force}"
    );
}

/// Builds a preview case's bodies and returns its study arguments.
type Case = Box<dyn Fn(&mut Session) -> Value>;

/// Ray-traced pictures of outcomes (only with `DEUTERIUMCAD_PREVIEW_DIR`).
#[test]
fn render_generative_outcomes() {
    let Ok(dir) = std::env::var("DEUTERIUMCAD_PREVIEW_DIR") else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    let only = std::env::var("DEUTERIUMCAD_PREVIEW_ONLY").ok();
    let new_box = |s: &mut Session, corner: [f64; 3], size: [f64; 3]| {
        let r = run(s, "model.box", json!({"corner": corner, "size": size}));
        r["feature"]["created"][0].as_str().unwrap().to_string()
    };
    // Each case: preserves, fixed faces, loads, obstacles, settings.
    let cases: Vec<(&str, Case)> = vec![
        (
            "generative_wall_bracket",
            Box::new(move |s: &mut Session| {
                // Two wall pads hold a boss 60 mm out that carries 1000 N.
                let low = new_box(s, [0.0, -12.0, 0.0], [4.0, 24.0, 10.0]);
                let high = new_box(s, [0.0, -12.0, 40.0], [4.0, 24.0, 10.0]);
                let boss = new_box(s, [60.0, -6.0, 18.0], [12.0, 12.0, 12.0]);
                json!({
                    "preserves": [low.clone(), high.clone(), boss.clone()],
                    "fixed": [
                        face(s, &low, [0.0, 0.0, 5.0], [-1.0, 0.0, 0.0]),
                        face(s, &high, [0.0, 0.0, 45.0], [-1.0, 0.0, 0.0])
                    ],
                    "loads": [{"faces": [face(s, &boss, [66.0, 0.0, 30.0], [0.0, 0.0, 1.0])], "force": [0, 0, -1000]}],
                    "volume_fraction": 0.2, "margin": 6, "material": "aluminum_6061"
                })
            }),
        ),
        (
            "generative_bridge",
            Box::new(move |s: &mut Session| {
                // Two feet on the ground, a load pad in the middle on top.
                let l = new_box(s, [0.0, -8.0, 0.0], [12.0, 16.0, 4.0]);
                let r = new_box(s, [88.0, -8.0, 0.0], [12.0, 16.0, 4.0]);
                let top = new_box(s, [44.0, -8.0, 30.0], [12.0, 16.0, 4.0]);
                json!({
                    "preserves": [l.clone(), r.clone(), top.clone()],
                    "fixed": [
                        face(s, &l, [6.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
                        face(s, &r, [94.0, 0.0, 0.0], [0.0, 0.0, -1.0])
                    ],
                    "loads": [{"faces": [face(s, &top, [50.0, 0.0, 34.0], [0.0, 0.0, 1.0])], "force": [0, 0, -2000]}],
                    "volume_fraction": 0.2, "margin": 4, "material": "steel"
                })
            }),
        ),
        (
            "generative_with_obstacle",
            Box::new(move |s: &mut Session| {
                // The two-pad bracket with a block in the straight path.
                let a = new_box(s, [0.0, 0.0, 0.0], [4.0, 16.0, 16.0]);
                let b = new_box(s, [56.0, 0.0, 0.0], [4.0, 16.0, 16.0]);
                let ob = new_box(s, [20.0, -6.0, 4.0], [20.0, 28.0, 8.0]);
                json!({
                    "preserves": [a.clone(), b.clone()],
                    "obstacles": [ob],
                    "fixed": [face(s, &a, [0.0, 8.0, 8.0], [-1.0, 0.0, 0.0])],
                    "loads": [{"faces": [face(s, &b, [60.0, 8.0, 8.0], [1.0, 0.0, 0.0])], "force": [0, 0, -800]}],
                    "volume_fraction": 0.25, "margin": 6, "material": "steel"
                })
            }),
        ),
    ];
    for (name, make) in cases {
        if only.as_deref().is_some_and(|o| o != name) {
            continue;
        }
        let mut s = Session::new();
        let mut args = make(&mut s);
        args["resolution"] = json!(40);
        args["iterations"] = json!(30);
        let inputs: Vec<String> = args["preserves"]
            .as_array()
            .unwrap()
            .iter()
            .chain(args["obstacles"].as_array().into_iter().flatten())
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        let r = run(&mut s, "generate.design", args);
        eprintln!("{name}: {}", r["feature"]["metrics"]);
        let outcome = r["feature"]["created"][0].as_str().unwrap().to_string();
        // The smooth solid (B-spline faces) made from the outcome mesh.
        let v = run(
            &mut s,
            "mesh.convert",
            json!({"body": outcome, "method": "subdivision"}),
        );
        let solid = v["feature"]["created"][0].as_str().unwrap().to_string();
        let info = run(&mut s, "body.info", json!({ "body": solid }));
        eprintln!(
            "{name}: solid with {} faces, issues {}",
            info["faces"], info["validation_issues"]
        );
        for b in inputs.iter().chain([&outcome]) {
            run(
                &mut s,
                "body.visibility",
                json!({"body": b, "visible": false}),
            );
        }
        run(
            &mut s,
            "material.appearance",
            json!({"bodies": [solid], "appearance": "paint_blue"}),
        );
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        run(
            &mut s,
            "render.image",
            json!({"path": path.display().to_string(), "width": 900, "height": 600, "samples": 48}),
        );
    }
}

#[test]
fn an_outcome_converts_to_a_smooth_solid() {
    let mut s = Session::new();
    let new_box = |s: &mut Session, x: f64| {
        let r = run(
            s,
            "model.box",
            json!({"corner": [x, 0.0, 0.0], "size": [4, 10, 10]}),
        );
        r["feature"]["created"][0].as_str().unwrap().to_string()
    };
    let a = new_box(&mut s, 0.0);
    let b = new_box(&mut s, 44.0);
    let fixed = face(&s, &a, [0.0, 5.0, 5.0], [-1.0, 0.0, 0.0]);
    let load = face(&s, &b, [48.0, 5.0, 5.0], [1.0, 0.0, 0.0]);
    let inputs = [a.clone(), b.clone()];
    let r = run(
        &mut s,
        "generate.design",
        json!({"preserves": [a, b], "fixed": [fixed], "loads": [{"faces": [load], "force": [0, 0, -500]}],
               "resolution": 32, "iterations": 20, "margin": 2}),
    );
    let outcome = r["feature"]["created"][0].as_str().unwrap().to_string();
    let mesh_volume = r["feature"]["metrics"]["volume_mm3"].as_f64().unwrap();
    // Smooth B-spline patches over a quad cage of the outcome.
    let v = run(
        &mut s,
        "mesh.convert",
        json!({"body": outcome, "method": "subdivision"}),
    );
    let solid = v["feature"]["created"][0].as_str().unwrap().to_string();
    let info = run(&mut s, "body.info", json!({ "body": solid }));
    assert_eq!(info["body_type"], "solid", "{info}");
    assert_eq!(info["validation_issues"], json!([]), "{info}");
    let vol = info["volume"].as_f64().unwrap();
    assert!(
        (vol - mesh_volume).abs() / mesh_volume < 0.06,
        "{vol} vs {mesh_volume}"
    );
    let id = parse_body_id(&json!(solid)).unwrap();
    let body = s.document.body(id).unwrap();
    let kinds: std::collections::BTreeMap<String, usize> =
        body.faces.iter().fold(Default::default(), |mut m, (_, f)| {
            *m.entry(format!("{:?}", f.surface.kind())).or_default() += 1;
            m
        });
    assert_eq!(kinds.keys().collect::<Vec<_>>(), ["BSpline"], "{kinds:?}");
    let mesh = s
        .document
        .body(parse_body_id(&json!(outcome)).unwrap())
        .unwrap()
        .mesh
        .clone()
        .unwrap();
    let topo = cad_mesh::MeshTopology::new(&mesh);
    assert_eq!(topo.component_count(), 1, "the outcome is one piece");
    // A picture of it, the inputs and the mesh hidden (only with
    // `DEUTERIUMCAD_PREVIEW_DIR`).
    if let Ok(dir) = std::env::var("DEUTERIUMCAD_PREVIEW_DIR") {
        for b in inputs.iter().chain([&outcome]) {
            run(
                &mut s,
                "body.visibility",
                json!({"body": b, "visible": false}),
            );
        }
        run(
            &mut s,
            "material.appearance",
            json!({"bodies": [solid], "appearance": "paint_blue"}),
        );
        let path = std::path::Path::new(&dir).join("generative_converted.png");
        run(
            &mut s,
            "render.image",
            json!({"path": path.display().to_string(), "width": 900, "height": 600, "samples": 48}),
        );
    }
}

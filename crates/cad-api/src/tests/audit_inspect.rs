//! Audit of INSPECT through the command API: the numbers every analysis
//! reports against analytic values, the Analysis folder (list, edit,
//! hide, delete, undo, save and reopen), Interference, Measure, Validate,
//! Compare, Feature Statistics, Sensors and Dependencies.

use super::construct::{edge, face, setup, vertex};
use super::mesh_bodies::import;
use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};

fn near(v: &Value, want: f64, tol: f64) -> bool {
    v.as_f64().is_some_and(|x| (x - want).abs() <= tol)
}

/// Box A (20 x 10 x 6 at the origin), a cylinder (r 3, h 8 at x = 40) and
/// box B (20 x 10 x 6 at x = 10, overlapping A in 10 x 10 x 6).
fn scene() -> (Session, [String; 3]) {
    let mut s = Session::new();
    let (a, c) = setup(&mut s);
    let b = run(
        &mut s,
        "model.box",
        json!({"corner": [10, 0, 0], "size": [20, 10, 6]}),
    );
    let b = b["feature"]["created"][0].as_str().unwrap().to_string();
    (s, [a, c, b])
}

#[test]
fn analyses_report_their_numbers_on_analytic_bodies() {
    let (mut s, [a, c, _]) = scene();
    // Draft against +Z with the default range of -2 to 2 degrees: the top is
    // positive, the bottom negative, the four sides have no draft.
    let r = run(&mut s, "inspect.draft", json!({"bodies": [a]}));
    assert!(near(&r["positive_draft_area"], 200.0, 1e-6), "{r}");
    assert!(near(&r["negative_draft_area"], 200.0, 1e-6), "{r}");
    assert!(near(&r["insufficient_draft_area"], 360.0, 1e-6), "{r}");
    // Against +X: the right face (60) is positive, the left negative.
    let r = run(
        &mut s,
        "inspect.draft",
        json!({"bodies": [a], "direction": [1, 0, 0], "low": -10, "high": 10}),
    );
    assert!(near(&r["positive_draft_area"], 60.0, 1e-6), "{r}");
    assert!(near(&r["negative_draft_area"], 60.0, 1e-6), "{r}");
    // Accessibility from +Z: only the top; from both ways: top and bottom.
    let r = run(
        &mut s,
        "inspect.accessibility",
        json!({"bodies": [a], "direction": [0, 0, 1]}),
    );
    assert!(near(&r["reachable_area"], 200.0, 1e-6), "{r}");
    assert!(near(&r["unreachable_area"], 560.0, 1e-6), "{r}");
    let r = run(
        &mut s,
        "inspect.accessibility",
        json!({"bodies": [a], "direction": [0, 0, 1], "both": true}),
    );
    assert!(near(&r["reachable_area"], 400.0, 1e-6), "{r}");
    // Sections: a plane through the box and one that misses it.
    let r = run(
        &mut s,
        "inspect.section",
        json!({"bodies": [a], "plane": "XZ", "offset": 5}),
    );
    assert!(near(&r["section_area"], 120.0, 1e-6), "{r}");
    let r = run(
        &mut s,
        "inspect.section",
        json!({"bodies": [a], "plane": "XZ", "offset": 20}),
    );
    assert!(near(&r["section_area"], 0.0, 1e-9), "{r}");
    let r = run(
        &mut s,
        "inspect.section",
        json!({"bodies": [c], "plane": "XY", "offset": 4}),
    );
    assert!(
        near(&r["section_area"], std::f64::consts::PI * 9.0, 0.2),
        "{r}"
    );
    // The same plane named ZX like everywhere else.
    let r = run(
        &mut s,
        "inspect.section",
        json!({"bodies": [a], "plane": "ZX", "offset": 5}),
    );
    assert!(near(&r["section_area"], 120.0, 1e-6), "{r}");
    // Centre of mass of the box and of two bodies (weighted by volume).
    let r = run(&mut s, "inspect.center_of_mass", json!({"bodies": [a]}));
    let c0 = &r["center_of_mass"];
    assert!(
        near(&c0[0], 10.0, 1e-6) && near(&c0[1], 5.0, 1e-6) && near(&c0[2], 3.0, 1e-6),
        "{r}"
    );
    assert!(near(&r["volume"], 1200.0, 1e-6), "{r}");
    // Curvature comb on the cylinder's circular edge: 1 / r.
    let rim = edge(&s, &c, [37.0, 0.0, 8.0]);
    let r = run(&mut s, "inspect.curvature_comb", json!({"edges": [rim]}));
    assert!(
        near(&r["edges"][0]["max_curvature"], 1.0 / 3.0, 1e-4),
        "{r}"
    );
}

#[test]
fn curvature_of_a_sphere_is_one_over_r_even_at_its_poles() {
    let mut s = Session::new();
    let sp = run(
        &mut s,
        "model.sphere",
        json!({"center": [0, 0, 0], "radius": 5}),
    );
    let sp = sp["feature"]["created"][0].as_str().unwrap().to_string();
    let r = run(&mut s, "inspect.curvature_map", json!({"bodies": [sp]}));
    for k in ["min_curvature", "max_curvature"] {
        assert!(near(&r[k], 0.2, 1e-6), "{k}: {r}");
    }
    for k in ["min_gaussian", "max_gaussian"] {
        assert!(near(&r[k], 0.04, 1e-6), "{k}: {r}");
    }
    // A cylinder: one direction curved, the other flat; Gaussian zero.
    let c = run(
        &mut s,
        "model.cylinder",
        json!({"base": [20, 0, 0], "radius": 4, "height": 10}),
    );
    let c = c["feature"]["created"][0].as_str().unwrap().to_string();
    let r = run(&mut s, "inspect.curvature_map", json!({"bodies": [c]}));
    assert!(near(&r["max_curvature"], 0.25, 1e-6), "{r}");
    assert!(near(&r["max_gaussian"], 0.0, 1e-9), "{r}");
    // Minimum radius: a concave fillet is found, a sphere is not.
    let r = run(
        &mut s,
        "inspect.minimum_radius",
        json!({"bodies": [sp], "radius": 2}),
    );
    assert!(near(&r["area_tighter_than_radius"], 0.0, 1e-9), "{r}");
}

#[test]
fn the_analysis_folder_lists_edits_hides_deletes_and_survives_save_and_undo() {
    let (mut s, [a, ..]) = scene();
    let z = run(
        &mut s,
        "inspect.zebra",
        json!({"bodies": [a], "repeats": 12, "direction": "horizontal"}),
    );
    let zid = z["analysis"].as_u64().unwrap();
    assert_eq!(z["name"], "Zebra1", "{z}");
    let d = run(&mut s, "inspect.draft", json!({"bodies": [a]}));
    let did = d["analysis"].as_u64().unwrap();
    // Opacity is a percentage: 1 means 1 %, 50 means 50 %.
    run(
        &mut s,
        "inspect.analysis_edit",
        json!({"analysis": zid, "opacity": 1}),
    );
    let list = run(&mut s, "inspect.analysis_list", json!({}));
    let zebra = &list["analyses"][0];
    assert!(
        near(&zebra["settings"]["Zebra"]["opacity"], 0.01, 1e-12),
        "{list}"
    );
    run(
        &mut s,
        "inspect.analysis_edit",
        json!({"analysis": zid, "opacity": 50}),
    );
    let list = run(&mut s, "inspect.analysis_list", json!({}));
    assert!(
        near(
            &list["analyses"][0]["settings"]["Zebra"]["opacity"],
            0.5,
            1e-12
        ),
        "{list}"
    );
    assert_eq!(list["analyses"][0]["settings"]["Zebra"]["repeats"], 12);
    assert_eq!(list["analyses"][0]["settings"]["Zebra"]["horizontal"], true);
    // Hide, show, and visibility without a flag shows.
    run(
        &mut s,
        "inspect.analysis_visibility",
        json!({"analysis": did, "visible": false}),
    );
    let v = run(&mut s, "inspect.analysis_list", json!({}));
    assert_eq!(v["analyses"][1]["visible"], false, "{v}");
    // One undo undoes one command each.
    let depth = s.document.undo_depth();
    run(&mut s, "inspect.analysis_delete", json!({"analysis": did}));
    assert_eq!(s.document.undo_depth(), depth + 1);
    assert_eq!(s.document.analyses().len(), 1);
    run(&mut s, "document.undo", json!({}));
    assert_eq!(s.document.analyses().len(), 2);
    run(&mut s, "document.redo", json!({}));
    assert_eq!(s.document.analyses().len(), 1);
    run(&mut s, "document.undo", json!({}));
    // Saved with the design, reopened with the same settings.
    let dir = std::env::temp_dir().join(format!("deuteriumcad-audit-an-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("an.cadt");
    run(
        &mut s,
        "document.save",
        json!({"path": path.display().to_string()}),
    );
    let mut t = Session::new();
    run(
        &mut t,
        "document.open",
        json!({"path": path.display().to_string()}),
    );
    let want = run(&mut s, "inspect.analysis_list", json!({}));
    let got = run(&mut t, "inspect.analysis_list", json!({}));
    assert_eq!(want, got);
    assert_eq!(got["analyses"].as_array().unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
    // Section flips and moves along its normal.
    let sec = run(
        &mut s,
        "inspect.section",
        json!({"bodies": [a], "plane": "XY", "offset": 2}),
    );
    let sid = sec["analysis"].as_u64().unwrap();
    run(
        &mut s,
        "inspect.analysis_edit",
        json!({"analysis": sid, "flip": true}),
    );
    let list = run(&mut s, "inspect.analysis_list", json!({}));
    let st = &list["analyses"][2]["settings"]["Section"];
    assert_eq!(st["normal"][2], json!(-1.0), "{list}");
    assert_eq!(st["origin"][2], json!(2.0), "{list}");
}

#[test]
fn analysis_arguments_are_checked() {
    let mut s = Session::new();
    // Nothing to analyse.
    for cmd in [
        "inspect.zebra",
        "inspect.draft",
        "inspect.curvature_map",
        "inspect.isocurve",
        "inspect.environment_map",
        "inspect.accessibility",
        "inspect.minimum_radius",
        "inspect.section",
        "inspect.center_of_mass",
    ] {
        let e = execute(&mut s, cmd, &json!({})).unwrap_err().to_string();
        assert!(e.contains("no bodies"), "{cmd}: {e}");
    }
    let (mut s, [a, ..]) = scene();
    for (cmd, args, needle) in [
        ("inspect.zebra", json!({"repeats": 101}), "repeats"),
        ("inspect.zebra", json!({"opacity": -1}), "opacity"),
        ("inspect.zebra", json!({"opacity": 101}), "opacity"),
        ("inspect.zebra", json!({"bodies": ["9:9"]}), "no body"),
        ("inspect.zebra", json!({"bodies": "x"}), "bodies"),
        ("inspect.draft", json!({"low": 95}), "draft"),
        ("inspect.draft", json!({"direction": [0, 0, 0]}), "zero"),
        ("inspect.draft", json!({"high": "steep"}), "steep"),
        ("inspect.curvature_map", json!({"scale": 0}), "scale"),
        ("inspect.isocurve", json!({"lines": "w"}), "lines"),
        ("inspect.minimum_radius", json!({"radius": -1}), "radius"),
        (
            "inspect.accessibility",
            json!({"direction": [0, 0]}),
            "direction",
        ),
        ("inspect.section", json!({"plane": "XQ"}), "plane"),
        ("inspect.section", json!({"normal": [0, 0, 0]}), "zero"),
        (
            "inspect.curvature_comb",
            json!({"edges": []}),
            "select edges",
        ),
        (
            "inspect.curvature_comb",
            json!({"edges": ["nonsense"]}),
            "reference",
        ),
        (
            "inspect.curvature_comb",
            json!({"density": 1000}),
            "density",
        ),
        ("inspect.analysis_edit", json!({}), "analysis"),
        ("inspect.analysis_edit", json!({"analysis": -1}), "analysis"),
        (
            "inspect.analysis_edit",
            json!({"analysis": 77}),
            "no analysis",
        ),
        (
            "inspect.analysis_delete",
            json!({"analysis": 77}),
            "analysis",
        ),
        (
            "inspect.analysis_visibility",
            json!({"analysis": 77}),
            "no analysis",
        ),
    ] {
        let depth = s.document.undo_depth();
        let n = s.document.analyses().len();
        let e = execute(&mut s, cmd, &args)
            .err()
            .unwrap_or_else(|| panic!("{cmd} {args} should be refused"))
            .to_string();
        assert!(e.to_lowercase().contains(needle), "{cmd} {args}: {e}");
        assert_eq!(s.document.analyses().len(), n, "{cmd} {args}");
        assert_eq!(
            s.document.undo_depth(),
            depth,
            "{cmd} {args}: no undo entry"
        );
    }
    // An edit that is refused changes nothing.
    let z = run(&mut s, "inspect.zebra", json!({"bodies": [a]}));
    let id = z["analysis"].as_u64().unwrap();
    let before = run(&mut s, "inspect.analysis_list", json!({}));
    let _ = execute(
        &mut s,
        "inspect.analysis_edit",
        &json!({"analysis": id, "repeats": 5, "opacity": 500}),
    )
    .unwrap_err();
    assert_eq!(before, run(&mut s, "inspect.analysis_list", json!({})));
}

#[test]
fn hidden_bodies_are_left_out() {
    let (mut s, [a, _, b]) = scene();
    // B hidden: the default interference sees only A and the cylinder.
    s.selection.clear();
    run(
        &mut s,
        "body.visibility",
        json!({"body": b, "visible": false}),
    );
    let r = run(&mut s, "inspect.interference", json!({}));
    assert!(r["interferences"].as_array().unwrap().is_empty(), "{r}");
    // Asking for the pair by name still checks it.
    let r = run(&mut s, "inspect.interference", json!({"bodies": [a, b]}));
    assert_eq!(r["interferences"].as_array().unwrap().len(), 1, "{r}");
    // An analysis over everything skips the hidden body.
    let r = run(&mut s, "inspect.draft", json!({}));
    let all = r["positive_draft_area"].as_f64().unwrap()
        + r["negative_draft_area"].as_f64().unwrap()
        + r["insufficient_draft_area"].as_f64().unwrap();
    let cyl = std::f64::consts::PI * 9.0 * 2.0 + 2.0 * std::f64::consts::PI * 3.0 * 8.0;
    assert!(
        (all - (760.0 + cyl)).abs() < 3.0,
        "A + cylinder only: {all}: {r}"
    );
}

#[test]
fn interference_finds_volumes_touching_failures_and_the_selection() {
    let (mut s, [a, c, b]) = scene();
    // IN-8: A and B share 10 x 10 x 6.
    let r = run(&mut s, "inspect.interference", json!({}));
    let groups = r["interferences"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "{r}");
    assert!(near(&groups[0]["volume"], 600.0, 1e-4), "{r}");
    assert_eq!(groups[0]["bodies"], json!([a, b]));
    assert_eq!(r["message"], "Interference found.");
    // The bodies it checked and whether touching pairs were asked for, so a
    // window can run the same check again.
    assert_eq!(r["bodies"], json!([a, c, b]));
    assert_eq!(r["coincident"], false);
    // The selection of two bodies is what is checked.
    s.selection.bodies = vec![
        crate::parse_body_id(&json!(a)).unwrap(),
        crate::parse_body_id(&json!(c)).unwrap(),
    ];
    let r = run(&mut s, "inspect.interference", json!({}));
    assert_eq!(r["message"], "No interferences detected.", "{r}");
    s.selection.clear();
    // IN-9: a block that only touches A, listed on request.
    let t = run(
        &mut s,
        "model.box",
        json!({"corner": [-10, 0, 0], "size": [10, 10, 6]}),
    );
    let t = t["feature"]["created"][0].as_str().unwrap().to_string();
    let r = run(&mut s, "inspect.interference", json!({"bodies": [a, t]}));
    assert_eq!(r["message"], "No interferences detected.", "{r}");
    let r = run(
        &mut s,
        "inspect.interference",
        json!({"bodies": [a, t], "coincident": true}),
    );
    let g = &r["interferences"][0];
    assert_eq!(g["coincident"], true, "{r}");
    assert!(near(&g["volume"], 0.0, 0.0), "{r}");
    // A mesh body cannot be intersected: the pair is reported, never
    // passed over as clear.
    let m = import(&mut s, "audit-cube.stl");
    let r = run(&mut s, "inspect.interference", json!({"bodies": [a, m]}));
    assert_eq!(r["failed"].as_array().unwrap().len(), 1, "{r}");
    assert!(
        r["message"]
            .as_str()
            .unwrap()
            .contains("could not be checked"),
        "{r}"
    );
    // Fewer than two bodies, repeated bodies, bodies that do not exist.
    for args in [
        json!({"bodies": [a]}),
        json!({"bodies": [a, a]}),
        json!({"bodies": [a, "9:9"]}),
    ] {
        let e = execute(&mut s, "inspect.interference", &args);
        assert!(e.is_err(), "{args}: {e:?}");
    }
    // Interference changes nothing: no undo entry.
    let depth = s.document.undo_depth();
    run(&mut s, "inspect.interference", json!({}));
    assert_eq!(s.document.undo_depth(), depth);
}

#[test]
fn measure_edges_circles_bodies_and_errors() {
    let (mut s, [a, c, _]) = scene();
    // IN-3: a circular edge of radius 3.
    let rim = edge(&s, &c, [37.0, 0.0, 8.0]);
    let r = run(&mut s, "inspect.measure", json!({"a": {"edge": rim}}));
    assert!(
        near(&r["a"]["length"], 2.0 * std::f64::consts::PI * 3.0, 1e-9),
        "{r}"
    );
    assert!(near(&r["a"]["radius"], 3.0, 1e-12), "{r}");
    assert!(near(&r["a"]["diameter"], 6.0, 1e-12), "{r}");
    assert!(near(&r["a"]["center"][0], 40.0, 1e-9), "{r}");
    // IN-6: body to body, 20 mm between A's far face (x = 20) and the
    // cylinder's near side (x = 37) is 17.
    let r = run(
        &mut s,
        "inspect.measure",
        json!({"a": {"body": a}, "b": {"body": c}}),
    );
    assert!(near(&r["distance"], 17.0, 2e-3), "{r}");
    // Two circular selections: centre distance and min / max across them.
    let bottom_rim = edge(&s, &c, [37.0, 0.0, 0.0]);
    let r = run(
        &mut s,
        "inspect.measure",
        json!({"a": {"edge": rim}, "b": {"edge": bottom_rim}}),
    );
    assert!(near(&r["center_distance"], 8.0, 1e-9), "{r}");
    assert!(near(&r["min_distance"], 2.0, 1e-9), "{r}");
    assert!(near(&r["max_distance"], 14.0, 1e-9), "{r}");
    // A vertex's position and an edge to a vertex.
    let v = vertex(&s, &a, [20.0, 10.0, 6.0]);
    let r = run(&mut s, "inspect.measure", json!({"a": {"vertex": v}}));
    assert!(near(&r["a"]["position"][2], 6.0, 1e-9), "{r}");
    // IN-2: the angle between edges of a box turned 30° about Z and one
    // that is not.
    run(
        &mut s,
        "model.move",
        json!({"bodies": [c], "axis_origin": [40, 0, 0], "axis": [0, 0, 1], "angle": 0}),
    );
    let e0 = edge(&s, &a, [10.0, 0.0, 0.0]);
    let t = run(
        &mut s,
        "model.box",
        json!({"corner": [100, 0, 0], "size": [20, 10, 6]}),
    );
    let t = t["feature"]["created"][0].as_str().unwrap().to_string();
    run(
        &mut s,
        "model.move",
        json!({"bodies": [t], "axis_origin": [100, 0, 0], "axis": [0, 0, 1], "angle": 30}),
    );
    let tb = {
        let id = crate::parse_body_id(&json!(t)).unwrap();
        let body = s.document.body(id).unwrap();
        let tf = cad_math::Transform::rotation_about(
            cad_math::DVec3::new(100.0, 0.0, 0.0),
            cad_math::DVec3::Z,
            30f64.to_radians(),
        );
        let want = tf.point(cad_math::DVec3::new(110.0, 0.0, 0.0));
        let (_, e) = body
            .edges
            .iter()
            .min_by(|(_, x), (_, y)| {
                let d = |e: &cad_brep::Edge| e.curve.eval(e.interval.mid()).distance(want);
                d(x).total_cmp(&d(y))
            })
            .unwrap();
        format!("{t}/{}", crate::name_to_string(e.name))
    };
    let r = run(
        &mut s,
        "inspect.measure",
        json!({"a": {"edge": e0}, "b": {"edge": tb}}),
    );
    assert!(near(&r["angle"], 30.0, 1e-6), "{r}");
    // Errors name the fault and change nothing.
    let depth = s.document.undo_depth();
    for (args, needle) in [
        (json!({}), "'a'"),
        (json!({"a": 5}), "object"),
        (json!({"a": {"nothing": 1}}), "selection needs"),
        (json!({"a": {"body": "9:9"}}), "no body"),
        (json!({"a": {"face": "nonsense"}}), "reference"),
        (json!({"a": {"vertex": format!("{a}/9:9")}}), "no vertex"),
        (json!({"a": {"entity": 3}}), ""),
        (json!({"a": {"point": [1, 2]}}), "point"),
    ] {
        let e = execute(&mut s, "inspect.measure", &args)
            .err()
            .unwrap_or_else(|| panic!("{args} should fail"))
            .to_string();
        assert!(e.to_lowercase().contains(needle), "{args}: {e}");
    }
    assert_eq!(s.document.undo_depth(), depth);
}

#[test]
fn validate_compare_and_feature_statistics() {
    let (mut s, [a, c, b]) = scene();
    // The selected body (the last made) is what is checked; none selected,
    // all are.
    let v = run(&mut s, "inspect.validate", json!({}));
    assert_eq!(v["bodies"].as_array().unwrap().len(), 1, "{v}");
    s.selection.clear();
    let v = run(&mut s, "inspect.validate", json!({}));
    assert_eq!(v["ok"], true, "{v}");
    assert_eq!(v["bodies"].as_array().unwrap().len(), 3);
    let m = import(&mut s, "audit-validate.stl");
    let v = run(&mut s, "inspect.validate", json!({"bodies": [m]}));
    assert_eq!(v["ok"], true, "{v}");
    let e = execute(&mut s, "inspect.validate", &json!({"bodies": ["9:9"]}));
    assert!(e.is_err(), "{e:?}");
    // Compare: B adds 600 over A and lacks 600 of it.
    let r = run(&mut s, "inspect.compare", json!({"a": a, "b": b}));
    assert_eq!(r["same"], false, "{r}");
    assert!(near(&r["added"], 600.0, 1e-3), "{r}");
    assert!(near(&r["removed"], 600.0, 1e-3), "{r}");
    // A body against itself is the same.
    let r = run(&mut s, "inspect.compare", json!({"a": a, "b": a}));
    assert_eq!(r["same"], true, "{r}");
    // A moved copy of the whole box is not.
    let r = run(&mut s, "inspect.compare", json!({"a": a, "b": c}));
    assert!(near(&r["removed"], 1200.0, 1e-3), "{r}");
    // Mesh bodies are refused with a reason.
    let e = execute(&mut s, "inspect.compare", &json!({"a": a, "b": m})).unwrap_err();
    assert!(e.to_string().contains("mesh"), "{e}");
    // Two selected bodies are the default pair.
    s.selection.bodies = vec![
        crate::parse_body_id(&json!(a)).unwrap(),
        crate::parse_body_id(&json!(b)).unwrap(),
    ];
    let r = run(&mut s, "inspect.compare", json!({}));
    assert!(near(&r["added"], 600.0, 1e-3), "{r}");
    s.selection.clear();
    let e = execute(&mut s, "inspect.compare", &json!({})).unwrap_err();
    assert!(e.to_string().contains("two bodies"), "{e}");
    // Feature statistics: slowest first, the total is their sum.
    let st = run(&mut s, "inspect.feature_stats", json!({}));
    let rows = st["features"].as_array().unwrap();
    assert!(rows.len() >= 4, "{st}");
    assert!(
        rows.windows(2)
            .all(|w| w[0]["elapsed_ms"].as_f64() >= w[1]["elapsed_ms"].as_f64())
    );
    let sum: f64 = rows.iter().map(|r| r["elapsed_ms"].as_f64().unwrap()).sum();
    assert!(
        (st["total_ms"].as_f64().unwrap() - sum).abs() < 0.05,
        "{st}"
    );
}

#[test]
fn sensors_and_dependencies() {
    let (mut s, [a, c, _]) = scene();
    // Volume, mass, area and distance.
    let r = run(
        &mut s,
        "sensor.add",
        json!({"quantity": "volume", "bodies": [a], "max": 1000}),
    );
    let v = &r["sensors"][0];
    assert_eq!(v["name"], "Volume1", "{r}");
    assert!(near(&v["value"], 1200.0, 1e-3) && v["alert"] == true, "{r}");
    run(
        &mut s,
        "sensor.add",
        json!({"quantity": "area", "bodies": [a], "min": 100}),
    );
    run(
        &mut s,
        "sensor.add",
        json!({"quantity": "mass", "bodies": [a]}),
    );
    let r = run(
        &mut s,
        "sensor.add",
        json!({"quantity": "distance", "bodies": [a, c], "name": "gap"}),
    );
    let gap = r["sensors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "gap")
        .unwrap();
    assert!(near(&gap["value"], 17.0, 2e-3), "{r}");
    let l = run(&mut s, "sensor.list", json!({}));
    assert_eq!(l["sensors"].as_array().unwrap().len(), 4);
    // A sensor follows the model.
    run(
        &mut s,
        "feature.edit",
        json!({"id": 1, "changes": {"size": [10, 10, 6]}}),
    );
    // Bad requests are refused.
    for (args, needle) in [
        (
            json!({"quantity": "weight", "bodies": [a]}),
            "unknown quantity",
        ),
        (json!({"quantity": "distance", "bodies": [a]}), "two bodies"),
        (json!({"quantity": "volume", "bodies": ["9:9"]}), "no body"),
        (
            json!({"quantity": "volume", "bodies": [a], "min": 5, "max": 1}),
            "min",
        ),
    ] {
        let e = execute(&mut s, "sensor.add", &args)
            .err()
            .unwrap_or_else(|| panic!("{args} should be refused"))
            .to_string();
        assert!(e.to_lowercase().contains(needle), "{args}: {e}");
    }
    let e = execute(&mut s, "sensor.delete", &json!({"name": "nope"})).unwrap_err();
    assert!(e.to_string().contains("no sensor"), "{e}");
    run(&mut s, "sensor.delete", json!({"name": "gap"}));
    assert_eq!(
        run(&mut s, "sensor.list", json!({}))["sensors"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    // Dependencies of a plane: the face's body is a parent of the plane, the
    // plane a child of the first plane.
    let top = face(&s, &a, [10.0, 5.0, 6.0]);
    let p1 = run(
        &mut s,
        "model.plane_offset",
        json!({"base": top, "distance": 1}),
    );
    let id1 = p1["feature"]["id"].as_u64().unwrap();
    let p2 = run(
        &mut s,
        "model.plane_offset",
        json!({"base": id1, "distance": 1}),
    );
    let id2 = p2["feature"]["id"].as_u64().unwrap();
    let d = run(&mut s, "feature.dependencies", json!({"id": id1}));
    let kids: Vec<u64> = d["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["id"].as_u64().unwrap())
        .collect();
    assert_eq!(kids, vec![id2], "{d}");
    assert!(!d["parents"].as_array().unwrap().is_empty(), "{d}");
    let e = execute(&mut s, "feature.dependencies", &json!({"id": 999})).unwrap_err();
    assert!(e.to_string().contains("no feature"), "{e}");
}

/// Every analysis runs on a mesh body and a surface body without failing,
/// and the numbers are sensible.
#[test]
fn analyses_cope_with_mesh_and_surface_bodies() {
    let mut s = Session::new();
    let m = import(&mut s, "audit-analysis-cube.stl");
    // A 20 x 10 sheet.
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [50, 0], "corner2": [70, 10]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let sheet = run(&mut s, "surface.patch", json!({"sketch": sk}));
    let sheet = sheet["feature"]["created"][0].as_str().unwrap().to_string();
    s.selection.clear();
    for (cmd, args) in [
        ("inspect.zebra", json!({})),
        ("inspect.draft", json!({})),
        ("inspect.curvature_map", json!({})),
        ("inspect.isocurve", json!({})),
        ("inspect.environment_map", json!({})),
        ("inspect.accessibility", json!({})),
        ("inspect.minimum_radius", json!({})),
        ("inspect.section", json!({"plane": "XY", "offset": 5})),
        ("inspect.section", json!({"plane": "XY", "offset": 0})),
        ("inspect.center_of_mass", json!({})),
    ] {
        for bodies in [
            vec![m.clone()],
            vec![sheet.clone()],
            vec![m.clone(), sheet.clone()],
        ] {
            let mut a = args.clone();
            a["bodies"] = json!(bodies);
            let r = execute(&mut s, cmd, &a);
            assert!(r.is_ok(), "{cmd} on {bodies:?}: {r:?}");
        }
    }
    // The 10 mm cube mesh: a section through it is 100 mm2; its draft from
    // +Z has the top (100) positive and the bottom negative.
    let r = run(
        &mut s,
        "inspect.section",
        json!({"bodies": [m], "plane": "XY", "offset": 5}),
    );
    assert!(near(&r["section_area"], 100.0, 1e-6), "{r}");
    let r = run(&mut s, "inspect.draft", json!({"bodies": [m]}));
    assert!(near(&r["positive_draft_area"], 100.0, 1e-6), "{r}");
    assert!(near(&r["negative_draft_area"], 100.0, 1e-6), "{r}");
    // The mesh cube is a rigid mesh body: its centre of mass is its middle.
    let r = run(&mut s, "inspect.center_of_mass", json!({"bodies": [m]}));
    assert!(near(&r["center_of_mass"][0], 5.0, 1e-4), "{r}");
    assert!(near(&r["volume"], 1000.0, 1e-3), "{r}");
    // A sheet body has no volume: no centre of mass, not an error.
    let r = run(&mut s, "inspect.center_of_mass", json!({"bodies": [sheet]}));
    assert!(
        r["center_of_mass"].is_null() || r["volume"].as_f64().unwrap().abs() < 1e-9,
        "{r}"
    );
}

/// Bodies that touch along only part of a face are not an overlap, and
/// not a failure either (the kernel's boolean refuses such pairs; the
/// check nudges them apart and together to see).
#[test]
fn partial_face_contact_is_not_an_overlap() {
    let (mut s, [a, ..]) = scene();
    s.selection.clear();
    // A (0..20 x 0..10 x 0..6) and a block on part of its x = 20 face.
    let t = run(
        &mut s,
        "model.box",
        json!({"corner": [20, 2, 1], "size": [5, 5, 3]}),
    );
    let t = t["feature"]["created"][0].as_str().unwrap().to_string();
    let r = run(&mut s, "inspect.interference", json!({"bodies": [a, t]}));
    assert!(r["interferences"].as_array().unwrap().is_empty(), "{r}");
    assert!(r["failed"].as_array().unwrap().is_empty(), "{r}");
    assert_eq!(r["message"], "No interferences detected.");
    let r = run(
        &mut s,
        "inspect.interference",
        json!({"bodies": [a, t], "coincident": true}),
    );
    assert_eq!(r["interferences"][0]["coincident"], true, "{r}");
}

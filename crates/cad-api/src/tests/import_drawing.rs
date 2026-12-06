//! `sketch.inspect_drawing` and `sketch.import_drawing`.

use super::run;
use crate::{Session, execute};
use serde_json::{Value, json};

fn close(a: &Value, b: f64) -> bool {
    a.as_f64().is_some_and(|a| (a - b).abs() < 1e-6)
}

/// A 100 × 50 mm SVG page with a 40 × 20 rectangle, a circle of radius 5
/// and an open path of four lines whose ends are 1 mm apart.
const SVG: &str = r##"<?xml version="1.0"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50">
  <rect id="r" x="10" y="10" width="40" height="20" fill="#000"/>
  <circle id="c" cx="75" cy="25" r="5" fill="#000"/>
  <path id="open" d="M 60 40 L 90 40 L 90 47 L 60 47 L 60 41" fill="none" stroke="#000"/>
</svg>"##;

/// Four DXF LINEs forming a 30 × 10 rectangle, the last one stopping
/// 0.004 short, in millimetres, on layer CUT; and a circle on layer ENGRAVE.
const DXF: &str = "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n\
0\nLINE\n8\nCUT\n10\n0\n20\n0\n11\n30\n21\n0\n\
0\nLINE\n8\nCUT\n10\n30\n20\n0\n11\n30\n21\n10\n\
0\nLINE\n8\nCUT\n10\n30\n20\n10\n11\n0\n21\n10\n\
0\nLINE\n8\nCUT\n10\n0\n20\n10\n11\n0\n21\n0.004\n\
0\nCIRCLE\n8\nENGRAVE\n10\n15\n20\n5\n40\n2\n\
0\nENDSEC\n0\nEOF\n";

fn sketch(s: &mut Session) {
    run(s, "sketch.create", json!({}));
}

#[test]
fn inspect_reports_units_size_and_problems_without_changing_anything() {
    let mut s = Session::new();
    sketch(&mut s);
    let depth = s.document.undo_depth();
    let r = run(&mut s, "sketch.inspect_drawing", json!({"data": SVG}));
    assert_eq!(s.document.undo_depth(), depth);
    assert_eq!(r["format"], "svg");
    assert!(close(&r["units"]["mm_per_unit"], 1.0), "{}", r["units"]);
    assert!(r["units"]["declared"].is_string(), "{}", r["units"]);
    assert_eq!(r["shapes"], 3);
    // The open path: two open ends, 1 mm apart, reported as a gap.
    assert_eq!(r["heal"]["open_ends"], 2);
    assert_eq!(r["heal"]["closed_loops"], 2);
    let gap = r["issues"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == "gap")
        .unwrap_or_else(|| panic!("{}", r["issues"]));
    assert!(close(&gap["size"], 1.0), "{gap}");
    assert_eq!(gap["source"], "path#open");
    // Placed about its centre: the box of everything is 80 wide.
    assert!(close(&r["bounds"]["size"][0], 80.0), "{}", r["bounds"]);
}

#[test]
fn import_makes_profiles_in_one_undo_step() {
    let mut s = Session::new();
    sketch(&mut s);
    let depth = s.document.undo_depth();
    let r = run(
        &mut s,
        "sketch.import_drawing",
        json!({"data": SVG, "anchor": "bottom_left", "join_tolerance": 1.5}),
    );
    assert_eq!(s.document.undo_depth(), depth + 1);
    assert_eq!(r["created"]["lines"], 4 + 4, "{}", r["created"]);
    assert_eq!(r["created"]["circles"], 1);
    // With a 1.5 mm tolerance the open path closed too.
    assert_eq!(r["heal"]["open_ends"], 0, "{}", r["heal"]);
    assert_eq!(r["profiles"], 3, "{r}");
    assert_eq!(r["solve"]["status"], "Ok");
    let info = run(&mut s, "sketch.info", json!({}));
    assert!(info["constraints"].as_array().unwrap().is_empty());
    assert_eq!(
        s.selection.sketch_entities.len(),
        r["created"]["curves"].as_u64().unwrap() as usize
    );
    run(&mut s, "document.undo", json!({}));
    let info = run(&mut s, "sketch.info", json!({}));
    assert_eq!(info["profiles"].as_array().unwrap().len(), 0);
}

#[test]
fn dxf_lines_heal_into_a_loop_and_layers_filter() {
    let mut s = Session::new();
    sketch(&mut s);
    let r = run(
        &mut s,
        "sketch.inspect_drawing",
        json!({"data": DXF, "format": "dxf"}),
    );
    assert_eq!(r["format"], "dxf");
    assert_eq!(r["layers"].as_array().unwrap().len(), 2, "{}", r["layers"]);
    assert_eq!(r["heal"]["closed_loops"], 2);
    assert_eq!(r["heal"]["gaps_closed"], 1);
    let r = run(
        &mut s,
        "sketch.import_drawing",
        json!({"data": DXF, "format": "dxf", "layers": ["cut"], "anchor": "origin"}),
    );
    assert_eq!(r["created"]["lines"], 4);
    assert_eq!(r["created"]["circles"], 0);
    assert_eq!(r["profiles"], 1);
    let err = execute(
        &mut s,
        "sketch.import_drawing",
        &json!({"data": DXF, "format": "dxf", "layers": ["nope"]}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("no layer"), "{err}");
}

#[test]
fn placement_fit_stretch_skew_and_units() {
    let mut s = Session::new();
    sketch(&mut s);
    let size = |s: &mut Session, extra: Value| {
        let mut args = json!({"data": DXF, "format": "dxf", "layers": ["CUT"]});
        for (k, v) in extra.as_object().unwrap() {
            args[k] = v.clone();
        }
        let r = run(s, "sketch.inspect_drawing", args);
        (
            r["bounds"]["size"][0].as_f64().unwrap(),
            r["bounds"]["size"][1].as_f64().unwrap(),
        )
    };
    let (w, h) = size(&mut s, json!({}));
    assert!((w - 30.0).abs() < 1e-6 && (h - 10.0).abs() < 1e-6);
    let (w, h) = size(&mut s, json!({"fit_width": 90}));
    assert!((w - 90.0).abs() < 1e-6 && (h - 30.0).abs() < 1e-6);
    let (w, h) = size(&mut s, json!({"stretch_x": 2, "stretch_y": 0.5}));
    assert!((w - 60.0).abs() < 1e-6 && (h - 5.0).abs() < 1e-6);
    let (w, _) = size(&mut s, json!({"skew_x": 45}));
    assert!((w - 40.0).abs() < 1e-6, "{w}");
    let (w, _) = size(&mut s, json!({"units": "in"}));
    assert!((w - 762.0).abs() < 1e-6);
    // Skewed and stretched circles stay exact (ellipses).
    let r = run(
        &mut s,
        "sketch.import_drawing",
        json!({"data": DXF, "format": "dxf", "layers": ["ENGRAVE"], "stretch_x": 2}),
    );
    assert_eq!(r["created"]["ellipses"], 1, "{}", r["created"]);
}

#[test]
fn bad_input_is_refused_with_a_reason() {
    let mut s = Session::new();
    sketch(&mut s);
    for (args, want) in [
        (json!({}), "give 'path'"),
        (json!({"data": SVG, "format": "pdf"}), "unknown format"),
        (json!({"data": SVG, "units": "furlong"}), "unknown unit"),
        (json!({"data": SVG, "scale": 0}), "scale"),
        (
            json!({"data": "<svg xmlns='http://www.w3.org/2000/svg'/>"}),
            "nothing to import",
        ),
        (json!({"path": "C:/does/not/exist.svg"}), "cannot read"),
    ] {
        let err = execute(&mut s, "sketch.import_drawing", &args).unwrap_err();
        assert!(err.to_string().contains(want), "{args}: {err}");
    }
}

#[test]
fn anchor_and_fit_follow_the_chosen_layers() {
    let mut s = Session::new();
    sketch(&mut s);
    // A line far away on a layer that is not inserted.
    let dxf = DXF.replace(
        "0\nENDSEC\n0\nEOF",
        "0\nLINE\n8\nFAR\n10\n500\n20\n500\n11\n600\n21\n500\n0\nENDSEC\n0\nEOF",
    );
    let r = run(
        &mut s,
        "sketch.inspect_drawing",
        json!({"data": dxf, "format": "dxf", "layers": ["CUT"], "anchor": "center", "fit_width": 60}),
    );
    let b = &r["bounds"];
    assert!(close(&b["size"][0], 60.0), "{b}");
    assert!(
        close(&b["min"][0], -30.0) && close(&b["min"][1], -10.0),
        "{b}"
    );
    let err = execute(
        &mut s,
        "sketch.import_drawing",
        &json!({"data": dxf, "format": "dxf", "layers": []}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("nothing is left"), "{err}");
}

#[test]
fn plane_makes_a_new_sketch_in_the_same_undo_step() {
    let mut s = Session::new();
    s.regenerate();
    let depth = s.document.undo_depth();
    let features = s.document.features().len();
    let r = run(
        &mut s,
        "sketch.import_drawing",
        json!({"data": DXF, "format": "dxf", "plane": "YZ", "layers": ["CUT"]}),
    );
    let id = r["sketch"].as_u64().unwrap() as u32;
    assert_eq!(s.document.features().len(), features + 1);
    assert_eq!(s.active_sketch.map(|f| f.0), Some(id));
    assert_eq!(r["created"]["lines"], 4);
    assert_eq!(s.document.undo_depth(), depth + 1);
    run(&mut s, "document.undo", json!({}));
    assert_eq!(s.document.features().len(), features);
    // Nothing to import: no sketch is left behind.
    let err = execute(
        &mut s,
        "sketch.import_drawing",
        &json!({"data": "<svg xmlns='http://www.w3.org/2000/svg'/>", "plane": "XY"}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("nothing to import"), "{err}");
    assert_eq!(s.document.features().len(), features);
    let err = execute(
        &mut s,
        "sketch.import_drawing",
        &json!({"data": DXF, "format": "dxf", "plane": "XY", "sketch": 1}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("not both"), "{err}");
}

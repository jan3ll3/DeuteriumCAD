//! Audit of the CONSTRUCT, INSPECT, INSERT and SELECT tools through the MCP
//! server (headless): every command of the area is listed with a schema
//! that matches the registry, runs with valid arguments, and is refused
//! with a message (`isError`) for bad ones, as an agent would meet them.

use cad_mcp::{McpServer, call_tool};
use serde_json::{Value, json};

/// The commands of the area.
const AREA: &[&str] = &[
    "model.plane_offset",
    "model.plane_angled",
    "model.plane_tangent",
    "model.plane_midplane",
    "model.plane_perpendicular",
    "model.plane_two_edges",
    "model.plane_three_points",
    "model.plane_along_path",
    "model.axis_cylinder",
    "model.axis_perpendicular",
    "model.axis_two_planes",
    "model.axis_two_points",
    "model.axis_edge",
    "model.point_vertex",
    "model.point_two_edges",
    "model.point_three_planes",
    "model.point_center",
    "model.point_edge_plane",
    "model.point_along_path",
    "model.ucs",
    "inspect.measure",
    "inspect.interference",
    "inspect.curvature_comb",
    "inspect.zebra",
    "inspect.draft",
    "inspect.curvature_map",
    "inspect.isocurve",
    "inspect.environment_map",
    "inspect.accessibility",
    "inspect.minimum_radius",
    "inspect.section",
    "inspect.center_of_mass",
    "inspect.analysis_list",
    "inspect.analysis_edit",
    "inspect.analysis_delete",
    "inspect.analysis_visibility",
    "inspect.feature_stats",
    "inspect.validate",
    "inspect.compare",
    "sensor.add",
    "sensor.list",
    "sensor.delete",
    "feature.dependencies",
    "insert.canvas",
    "insert.decal",
    "model.derive",
    "sketch.inspect_drawing",
    "sketch.import_drawing",
    "select.set",
    "select.get",
    "select.clear",
    "select.all",
    "select.invert",
];

fn call(s: &mut McpServer, tool: &str, args: Value) -> Value {
    call_tool(s, tool, args).unwrap_or_else(|e| panic!("{tool} failed: {e}"))
}

fn tool_list(s: &mut McpServer) -> Vec<Value> {
    let r = s
        .handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .unwrap();
    r["result"]["tools"].as_array().unwrap().clone()
}

/// A box 20 x 10 x 6, a cylinder (r 3, h 8) at x = 40 and a second box
/// overlapping the first by 10 x 10 x 6.
fn scene(s: &mut McpServer) -> Vec<String> {
    let mut ids = Vec::new();
    for (tool, args) in [
        (
            "model_box",
            json!({"corner": [0, 0, 0], "size": [20, 10, 6]}),
        ),
        (
            "model_cylinder",
            json!({"base": [40, 0, 0], "axis": [0, 0, 1], "radius": 3, "height": 8}),
        ),
        (
            "model_box",
            json!({"corner": [10, 0, 0], "size": [20, 10, 6]}),
        ),
    ] {
        let r = call(s, tool, args);
        ids.push(r["feature"]["created"][0].as_str().unwrap().to_string());
    }
    ids
}

/// `body/name` of the face of `body` whose point is nearest `p` among the
/// faces of kind `surface`.
fn face_near(s: &mut McpServer, body: &str, surface: &str, p: [f64; 3]) -> String {
    let r = call(s, "body_faces", json!({ "body": body }));
    let faces = r["faces"].as_array().unwrap();
    let dist = |f: &Value| -> f64 {
        (0..3)
            .map(|i| (f["point"][i].as_f64().unwrap() - p[i]).powi(2))
            .sum::<f64>()
    };
    let f = faces
        .iter()
        .filter(|f| f["surface"].as_str().unwrap().eq_ignore_ascii_case(surface))
        .min_by(|a, b| dist(a).total_cmp(&dist(b)))
        .unwrap_or_else(|| panic!("no {surface} face in {r}"));
    format!("{body}/{}", f["name"].as_str().unwrap())
}

fn edge_near(s: &mut McpServer, body: &str, kind: &str, p: [f64; 3]) -> String {
    let r = call(s, "body_edges", json!({ "body": body }));
    let edges = r["edges"].as_array().unwrap();
    let dist = |e: &Value| -> f64 {
        (0..3)
            .map(|i| (e["mid"][i].as_f64().unwrap() - p[i]).powi(2))
            .sum::<f64>()
    };
    let e = edges
        .iter()
        .filter(|e| e["curve"] == kind)
        .min_by(|a, b| dist(a).total_cmp(&dist(b)))
        .unwrap();
    format!("{body}/{}", e["name"].as_str().unwrap())
}

fn vertex_at(s: &mut McpServer, body: &str, p: [f64; 3]) -> String {
    let r = call(s, "body_edges", json!({ "body": body }));
    let v = r["vertices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| (0..3).all(|i| (v["point"][i].as_f64().unwrap() - p[i]).abs() < 1e-9))
        .unwrap();
    format!("{body}/{}", v["name"].as_str().unwrap())
}

#[test]
fn every_command_of_the_area_is_a_tool_that_matches_the_registry() {
    let mut s = McpServer::headless();
    let tools = tool_list(&mut s);
    for name in AREA {
        let tool = name.replace('.', "_");
        let t = tools
            .iter()
            .find(|t| t["name"] == tool)
            .unwrap_or_else(|| panic!("{name} is not an MCP tool"));
        let spec = cad_api::find_command(name).unwrap();
        // Title, a description that names the category, a JSON schema that
        // lists exactly the registered parameters and marks the required.
        assert!(!t["title"].as_str().unwrap().is_empty(), "{name}");
        let d = t["description"].as_str().unwrap();
        assert!(
            d.ends_with(&format!("[{}]", spec.category)) && d.len() > 20,
            "{name}: {d}"
        );
        let schema = &t["inputSchema"];
        assert_eq!(schema["type"], "object", "{name}");
        let props = schema["properties"].as_object().unwrap();
        for p in spec.params {
            let prop = props
                .get(p.name)
                .unwrap_or_else(|| panic!("{name}: no property {}", p.name));
            assert!(
                !prop["description"].as_str().unwrap_or("").is_empty(),
                "{name}.{}: no description",
                p.name
            );
        }
        assert_eq!(props.len(), spec.params.len(), "{name}");
        let required: Vec<&str> = schema["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r.as_str().unwrap())
            .collect();
        for p in spec.params {
            assert_eq!(required.contains(&p.name), p.required, "{name}.{}", p.name);
        }
        assert!(!spec.ui_only, "{name} must work headless");
    }
    // Parameters that take a list say so in their schema: a client that
    // checks arguments against it must not refuse the lists the commands
    // accept.
    let schema_of = |tool: &str, param: &str| -> Value {
        tools.iter().find(|t| t["name"] == tool).unwrap()["inputSchema"]["properties"][param]
            .clone()
    };
    for (tool, param) in [
        ("model_plane_three_points", "points"),
        ("model_point_three_planes", "planes"),
        ("select_set", "edges"),
        ("select_set", "faces"),
        ("inspect_interference", "bodies"),
    ] {
        assert_eq!(schema_of(tool, param)["type"], "array", "{tool}.{param}");
    }
    assert_eq!(schema_of("inspect_measure", "a")["type"], "object");
    // A canvas plane may be a name, an id or an object: its schema must
    // allow all three, not only the string it once declared.
    let plane = schema_of("insert_canvas", "plane");
    let kinds: Vec<&str> = plane["type"]
        .as_array()
        .unwrap_or_else(|| panic!("a list of types: {plane}"))
        .iter()
        .filter_map(|t| t.as_str())
        .collect();
    for want in ["string", "integer", "object"] {
        assert!(kinds.contains(&want), "{want} is not allowed: {plane}");
    }
}

#[test]
fn construction_tools_make_planes_axes_and_points() {
    let mut s = McpServer::headless();
    let ids = scene(&mut s);
    let (b, c) = (ids[0].clone(), ids[1].clone());
    let top = face_near(&mut s, &b, "Plane", [10.0, 5.0, 6.0]);
    let front = face_near(&mut s, &b, "Plane", [10.0, 0.0, 3.0]);
    let left = face_near(&mut s, &b, "Plane", [0.0, 5.0, 3.0]);
    let right = face_near(&mut s, &b, "Plane", [20.0, 5.0, 3.0]);
    let side = face_near(&mut s, &c, "Cylinder", [43.0, 0.0, 4.0]);
    let rim = edge_near(&mut s, &c, "circle", [43.0, 0.0, 8.0]);
    let bottom_front = edge_near(&mut s, &b, "line", [10.0, 0.0, 0.0]);
    let top_back = edge_near(&mut s, &b, "line", [10.0, 10.0, 6.0]);
    let corner = vertex_at(&mut s, &b, [20.0, 10.0, 6.0]);

    let plane_calls: Vec<(&str, Value)> = vec![
        (
            "model_plane_offset",
            json!({"base": top, "distance": "2 mm"}),
        ),
        (
            "model_plane_angled",
            json!({"line": bottom_front, "angle": 30}),
        ),
        ("model_plane_tangent", json!({"face": side, "angle": 90})),
        ("model_plane_midplane", json!({"a": left, "b": right})),
        (
            "model_plane_perpendicular",
            json!({"face": top, "at": [5, 5, 6], "plane_direction": "v"}),
        ),
        (
            "model_plane_two_edges",
            json!({"a": bottom_front, "b": top_back}),
        ),
        (
            "model_plane_three_points",
            json!({"points": [[0, 0, 0], [1, 0, 0], [0, 1, 0]]}),
        ),
        (
            "model_plane_along_path",
            json!({"path": bottom_front, "distance": 0.5}),
        ),
        ("model_ucs", json!({"origin": corner, "angles": [0, 0, 45]})),
    ];
    for (tool, args) in plane_calls {
        let r = call(&mut s, tool, args);
        assert_eq!(r["feature"]["status"], "ok", "{tool}: {r}");
        assert!(r["feature"]["plane"]["normal"].is_array(), "{tool}: {r}");
    }
    let axis_calls: Vec<(&str, Value)> = vec![
        ("model_axis_cylinder", json!({"face": side})),
        (
            "model_axis_perpendicular",
            json!({"face": top, "at": corner}),
        ),
        ("model_axis_two_planes", json!({"a": top, "b": front})),
        (
            "model_axis_two_points",
            json!({"a": [0, 0, 0], "b": [1, 2, 3]}),
        ),
        ("model_axis_edge", json!({"edge": bottom_front})),
    ];
    for (tool, args) in axis_calls {
        let r = call(&mut s, tool, args);
        assert!(r["feature"]["axis"]["direction"].is_array(), "{tool}: {r}");
    }
    let point_calls: Vec<(&str, Value)> = vec![
        ("model_point_vertex", json!({"point": corner})),
        (
            "model_point_two_edges",
            json!({"a": bottom_front, "b": edge_near(&mut s, &b, "line", [0.0, 5.0, 0.0])}),
        ),
        (
            "model_point_three_planes",
            json!({"planes": ["XY", "YZ", "ZX"]}),
        ),
        ("model_point_center", json!({"entity": rim})),
        (
            "model_point_edge_plane",
            json!({"edge": edge_near(&mut s, &b, "line", [20.0, 10.0, 3.0]), "plane": "XY"}),
        ),
        (
            "model_point_along_path",
            json!({"path": bottom_front, "distance": 5, "type": "physical"}),
        ),
    ];
    for (tool, args) in point_calls {
        let r = call(&mut s, tool, args);
        assert!(r["feature"]["point"].is_array(), "{tool}: {r}");
    }
    // The document lists them all, each its own timeline entry.
    let info = call(&mut s, "document_info", json!({}));
    let kinds: Vec<&str> = info["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.len() >= 3 + 9 + 5 + 6, "{kinds:?}");
    // One undo takes the last away; its reply says what is left.
    let n = info["features"].as_array().unwrap().len();
    call(&mut s, "document_undo", json!({}));
    let info = call(&mut s, "document_info", json!({}));
    assert_eq!(info["features"].as_array().unwrap().len(), n - 1);
}

#[test]
fn construction_errors_come_back_as_messages() {
    let mut s = McpServer::headless();
    scene(&mut s);
    for (tool, args, needle) in [
        ("model_plane_midplane", json!({}), "'a'"),
        (
            "model_plane_three_points",
            json!({"points": [[0, 0, 0], [1, 0, 0], [2, 0, 0]]}),
            "in line",
        ),
        (
            "model_axis_two_points",
            json!({"a": [1, 1, 1], "b": [1, 1, 1]}),
            "coincide",
        ),
        (
            "model_axis_two_planes",
            json!({"a": "XY", "b": "XY"}),
            "parallel",
        ),
        (
            "model_point_three_planes",
            json!({"planes": ["XY", "XY", "YZ"]}),
            "one point",
        ),
        (
            "model_plane_along_path",
            json!({"path": "X", "type": "bogus"}),
            "type",
        ),
        (
            "model_plane_offset",
            json!({"base": "XY", "distance": "3 deg"}),
            "",
        ),
        ("model_nonexistent", json!({}), "unknown tool"),
    ] {
        let resp = s
            .handle(&json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": tool, "arguments": args}}))
            .unwrap();
        if tool == "model_nonexistent" {
            assert_eq!(resp["error"]["code"], -32602, "{resp}");
            continue;
        }
        assert_eq!(resp["result"]["isError"], true, "{tool}: {resp}");
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(needle) && !text.is_empty(), "{tool}: {text}");
    }
}

#[test]
fn inspect_tools_answer_with_numbers() {
    let mut s = McpServer::headless();
    let ids = scene(&mut s);
    let (a, c, b2) = (ids[0].clone(), ids[1].clone(), ids[2].clone());
    // Measure: distance between the cylinder and the first box.
    let m = call(
        &mut s,
        "inspect_measure",
        json!({"a": {"body": a}, "b": {"body": c}}),
    );
    assert!((m["distance"].as_f64().unwrap() - 17.0).abs() < 1e-2, "{m}");
    let m = call(
        &mut s,
        "inspect_measure",
        json!({"a": {"point": [0, 0, 0]}, "b": {"point": [3, 4, 0]}}),
    );
    assert!((m["distance"].as_f64().unwrap() - 5.0).abs() < 1e-9, "{m}");
    // Interference of the two overlapping boxes: 10 x 10 x 6.
    let r = call(&mut s, "inspect_interference", json!({"bodies": [a, b2]}));
    let groups = r["interferences"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "{r}");
    assert!(
        (groups[0]["volume"].as_f64().unwrap() - 600.0).abs() < 1e-3,
        "{r}"
    );
    // Analyses.
    let all = [
        ("inspect_zebra", json!({"repeats": 12})),
        ("inspect_draft", json!({"direction": [0, 0, 1]})),
        ("inspect_curvature_map", json!({"mode": "gaussian"})),
        ("inspect_isocurve", json!({"lines": "u", "count": 4})),
        ("inspect_environment_map", json!({})),
        ("inspect_accessibility", json!({"direction": [0, 0, 1]})),
        ("inspect_minimum_radius", json!({"radius": 2})),
        ("inspect_section", json!({"plane": "XZ", "offset": 5})),
        ("inspect_center_of_mass", json!({"bodies": [a]})),
    ];
    for (tool, args) in all {
        let r = call(&mut s, tool, args);
        assert!(r["analysis"].is_u64(), "{tool}: {r}");
    }
    let list = call(&mut s, "inspect_analysis_list", json!({}));
    assert_eq!(list["analyses"].as_array().unwrap().len(), 9);
    let com = list["analyses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == "Center of Mass")
        .unwrap()["analysis"]
        .clone();
    let r = call(
        &mut s,
        "inspect_analysis_edit",
        json!({"analysis": com, "bodies": [a]}),
    );
    let c = r["center_of_mass"].as_array().unwrap();
    assert!((c[0].as_f64().unwrap() - 10.0).abs() < 1e-3, "{r}");
    call(
        &mut s,
        "inspect_analysis_visibility",
        json!({"analysis": com, "visible": false}),
    );
    call(&mut s, "inspect_analysis_delete", json!({"analysis": com}));
    let list = call(&mut s, "inspect_analysis_list", json!({}));
    assert_eq!(list["analyses"].as_array().unwrap().len(), 8);
    // Curvature comb needs edges.
    let rim = edge_near(&mut s, &c_body(&ids), "circle", [43.0, 0.0, 8.0]);
    let r = call(&mut s, "inspect_curvature_comb", json!({"edges": [rim]}));
    assert!(
        r["edges"][0]["max_curvature"].as_f64().unwrap() > 0.3,
        "{r}"
    );
    // Validate, compare, statistics.
    let v = call(&mut s, "inspect_validate", json!({}));
    assert_eq!(v["ok"], true, "{v}");
    let cmp = call(&mut s, "inspect_compare", json!({"a": a, "b": b2}));
    assert_eq!(cmp["same"], false, "{cmp}");
    assert!(
        (cmp["added"].as_f64().unwrap() - 600.0).abs() < 1e-3,
        "{cmp}"
    );
    let st = call(&mut s, "inspect_feature_stats", json!({}));
    assert!(st["features"].as_array().unwrap().len() >= 3, "{st}");
    // Sensors and dependencies.
    call(
        &mut s,
        "sensor_add",
        json!({"quantity": "volume", "bodies": [a], "max": 100}),
    );
    let l = call(&mut s, "sensor_list", json!({}));
    assert_eq!(l["sensors"][0]["alert"], true, "{l}");
    let name = l["sensors"][0]["name"].as_str().unwrap().to_string();
    call(&mut s, "sensor_delete", json!({"name": name}));
    let d = call(&mut s, "feature_dependencies", json!({"id": 1}));
    assert!(d["children"].is_array() && d["parents"].is_array(), "{d}");
}

fn c_body(ids: &[String]) -> String {
    ids[1].clone()
}

#[test]
fn analysis_errors_are_messages() {
    let mut s = McpServer::headless();
    // No bodies yet.
    for tool in ["inspect_zebra", "inspect_draft", "inspect_center_of_mass"] {
        let e = call_tool(&mut s, tool, json!({})).unwrap_err().to_string();
        assert!(e.contains("no bodies"), "{tool}: {e}");
    }
    let e = call_tool(&mut s, "inspect_interference", json!({})).unwrap_err();
    assert!(e.to_string().contains("two or more"), "{e}");
    scene(&mut s);
    for (tool, args, needle) in [
        ("inspect_zebra", json!({"repeats": 0}), "repeats"),
        (
            "inspect_zebra",
            json!({"direction": "diagonal"}),
            "direction",
        ),
        ("inspect_zebra", json!({"opacity": 120}), "opacity"),
        ("inspect_draft", json!({"low": 10, "high": -10}), "draft"),
        ("inspect_draft", json!({"direction": [0, 0, 0]}), "zero"),
        ("inspect_curvature_map", json!({"mode": "mean"}), "mode"),
        ("inspect_isocurve", json!({"count": 0}), "count"),
        ("inspect_minimum_radius", json!({"radius": 0}), "positive"),
        ("inspect_section", json!({"plane": "AB"}), "plane"),
        ("inspect_curvature_comb", json!({}), "select edges"),
        (
            "inspect_analysis_edit",
            json!({"analysis": 99}),
            "no analysis",
        ),
        ("inspect_analysis_delete", json!({"analysis": 99}), ""),
        ("inspect_measure", json!({}), "'a'"),
        ("inspect_measure", json!({"a": {"body": "9:9"}}), "no body"),
        (
            "inspect_measure",
            json!({"a": {"nothing": 1}}),
            "selection needs",
        ),
        ("inspect_compare", json!({}), "two bodies"),
    ] {
        let e = call_tool(&mut s, tool, args)
            .err()
            .unwrap_or_else(|| panic!("{tool} should fail"))
            .to_string();
        assert!(e.to_lowercase().contains(needle), "{tool}: {e}");
    }
}

#[test]
fn selection_tools_round_trip() {
    let mut s = McpServer::headless();
    let ids = scene(&mut s);
    let top = face_near(&mut s, &ids[0], "Plane", [10.0, 5.0, 6.0]);
    let edge = edge_near(&mut s, &ids[0], "line", [10.0, 0.0, 0.0]);
    let r = call(
        &mut s,
        "select_set",
        json!({"bodies": [ids[1]], "faces": [top], "edges": [edge]}),
    );
    assert_eq!(r["bodies"], json!([ids[1]]), "{r}");
    assert_eq!(r["faces"], json!([top]), "{r}");
    assert_eq!(r["edges"], json!([edge]), "{r}");
    let g = call(&mut s, "select_get", json!({}));
    assert_eq!(g, r);
    let all = call(&mut s, "select_all", json!({}));
    assert_eq!(all["bodies"].as_array().unwrap().len(), 3, "{all}");
    let inv = call(&mut s, "select_invert", json!({}));
    assert_eq!(inv["bodies"].as_array().unwrap().len(), 0, "{inv}");
    call(&mut s, "select_set", json!({"bodies": [ids[0]]}));
    let inv = call(&mut s, "select_invert", json!({}));
    assert_eq!(inv["bodies"], json!([ids[1], ids[2]]), "{inv}");
    let cleared = call(&mut s, "select_clear", json!({}));
    assert_eq!(cleared["bodies"], json!([]));
    // A selection feeds the commands that take it: the midplane of two
    // selected faces, a section of selected bodies, ...
    let left = face_near(&mut s, &ids[0], "Plane", [0.0, 5.0, 3.0]);
    let right = face_near(&mut s, &ids[0], "Plane", [20.0, 5.0, 3.0]);
    call(&mut s, "select_set", json!({"faces": [left, right]}));
    let r = call(&mut s, "model_plane_midplane", json!({}));
    assert!(
        (r["feature"]["plane"]["origin"][0].as_f64().unwrap() - 10.0).abs() < 1e-9,
        "{r}"
    );
    // Things that do not exist are refused, not dropped.
    for args in [
        json!({"bodies": ["9:9"]}),
        json!({"features": [999]}),
        json!({"faces": ["1:1/9:9"]}),
        json!({"edges": ["1:1/9:9"]}),
        json!({"faces": ["nonsense"]}),
    ] {
        let e = call_tool(&mut s, "select_set", args.clone());
        assert!(e.is_err(), "{args} should be refused: {e:?}");
    }
}

#[test]
fn insert_tools_through_the_server() {
    let mut s = McpServer::headless();
    let ids = scene(&mut s);
    // An SVG into a new sketch, inspected first.
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40mm" height="20mm" viewBox="0 0 40 20"><rect x="2" y="2" width="36" height="16" fill="none" stroke="black"/><circle cx="20" cy="10" r="4" fill="none" stroke="black"/></svg>"#;
    let info = call(
        &mut s,
        "sketch_inspect_drawing",
        json!({"data": svg, "format": "svg"}),
    );
    assert!(info.is_object(), "{info}");
    let r = call(
        &mut s,
        "sketch_import_drawing",
        json!({"data": svg, "format": "svg", "plane": "XY"}),
    );
    assert!(r.is_object(), "{r}");
    let info = call(&mut s, "document_info", json!({}));
    assert!(
        info["features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .contains("sketch")),
        "{info}"
    );
    // A canvas on a plane and a decal on a face from inline PNG bytes.
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAFElEQVR4nGP8z8Dwn4GBgYGJAQoAHxcCAr7p8bgAAAAASUVORK5CYII=";
    let r = call(
        &mut s,
        "insert_canvas",
        json!({"base64": png, "plane": "XY", "width": "30 mm", "opacity_percent": 40}),
    );
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let top = face_near(&mut s, &ids[0], "Plane", [10.0, 5.0, 6.0]);
    let r = call(&mut s, "insert_decal", json!({"base64": png, "face": top}));
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    // Bad inputs.
    for (tool, args) in [
        ("insert_canvas", json!({})),
        ("insert_canvas", json!({"base64": "***"})),
        ("insert_decal", json!({"base64": png})),
        ("sketch_import_drawing", json!({})),
        (
            "sketch_import_drawing",
            json!({"data": "not a drawing", "format": "svg"}),
        ),
    ] {
        let e = call_tool(&mut s, tool, args.clone());
        assert!(e.is_err(), "{tool} {args}");
    }
}

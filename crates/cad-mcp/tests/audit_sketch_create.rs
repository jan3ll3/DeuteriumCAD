//! The sketch creation commands through the MCP server
//! (`docs/audits/audit-sketch-create.md`): their tool names, schemas and
//! descriptions in `tools/list`, a modelling session driven only by
//! `tools/call`, and how refusals come back (`isError` with the reason, the
//! document untouched).

use cad_mcp::{McpServer, call_tool};
use serde_json::{Value, json};

/// The tools of the area and the arguments each requires.
const TOOLS: &[(&str, &[&str])] = &[
    ("sketch_create", &[]),
    ("sketch_activate", &["id"]),
    ("sketch_finish", &[]),
    ("sketch_point", &["at"]),
    ("sketch_line", &[]),
    ("sketch_rectangle", &[]),
    ("sketch_circle", &[]),
    ("sketch_arc", &[]),
    ("sketch_polyline", &["points"]),
    ("sketch_polygon", &["sides"]),
    ("sketch_spline", &["points"]),
    ("sketch_slot", &["width"]),
    ("sketch_ellipse", &["center", "major"]),
    ("sketch_conic", &["start", "end", "apex"]),
    ("sketch_text", &["content"]),
    ("sketch_project", &[]),
    ("sketch_intersect", &[]),
    ("sketch_include", &[]),
    ("sketch_break_link", &[]),
    ("sketch_info", &[]),
];

fn tools(server: &mut McpServer) -> Vec<Value> {
    let r = server
        .handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .unwrap();
    r["result"]["tools"].as_array().unwrap().clone()
}

#[test]
fn the_creation_tools_are_listed_with_their_schemas() {
    let mut server = McpServer::headless();
    let list = tools(&mut server);
    for (name, required) in TOOLS {
        let t = list
            .iter()
            .find(|t| t["name"] == *name)
            .unwrap_or_else(|| panic!("{name} is not listed"));
        assert!(t["description"].as_str().unwrap().len() > 10, "{name}: {t}");
        assert!(
            t["description"].as_str().unwrap().ends_with("[Sketch]"),
            "{name}"
        );
        let schema = &t["inputSchema"];
        assert_eq!(schema["type"], "object", "{name}");
        let req: Vec<&str> = schema["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(req, *required, "{name}: required arguments");
        for (key, prop) in schema["properties"].as_object().unwrap() {
            assert!(
                prop["description"].as_str().is_some_and(|d| !d.is_empty()),
                "{name}.{key} has no description"
            );
        }
    }
    // Sizes take numbers or text with units (the document's unit input):
    // the schema says so.
    let circle = list.iter().find(|t| t["name"] == "sketch_circle").unwrap();
    let radius = &circle["inputSchema"]["properties"]["radius"];
    assert_eq!(radius["type"], json!(["number", "string"]), "{radius}");
    assert!(radius["description"].as_str().unwrap().contains("10 mm"));
    for (tool, key) in [
        ("sketch_slot", "width"),
        ("sketch_polygon", "radius"),
        ("sketch_polygon", "rotation"),
        ("sketch_ellipse", "minor"),
    ] {
        let t = list.iter().find(|t| t["name"] == tool).unwrap();
        assert_eq!(
            t["inputSchema"]["properties"][key]["type"],
            json!(["number", "string"]),
            "{tool}.{key}"
        );
    }
}

#[test]
fn a_part_modelled_through_the_creation_tools() {
    let mut server = McpServer::headless();
    let sk = call_tool(&mut server, "sketch_create", json!({"plane": "XY"})).unwrap()["sketch"]
        .as_u64()
        .unwrap();
    // A plate with a slot, a hexagon, an ellipse and a hole.
    let r = call_tool(
        &mut server,
        "sketch_rectangle",
        json!({"mode": "center", "center": [0, 0], "corner1": [30, 20]}),
    )
    .unwrap();
    assert_eq!(r["entities"].as_array().unwrap().len(), 4);
    assert_eq!(r["construction"].as_array().unwrap().len(), 2);
    call_tool(
        &mut server,
        "sketch_slot",
        json!({"mode": "overall", "start": [-25, 10], "end": [-5, 10], "width": "6 mm"}),
    )
    .unwrap();
    call_tool(
        &mut server,
        "sketch_polygon",
        json!({"mode": "circumscribed", "center": [15, 8], "radius": 4, "sides": 6}),
    )
    .unwrap();
    call_tool(
        &mut server,
        "sketch_ellipse",
        json!({"center": [-15, -8], "major": [-7, -8], "minor": "0.125 in", "axis_lines": true}),
    )
    .unwrap();
    let r = call_tool(
        &mut server,
        "sketch_circle",
        json!({"center": [15, -8], "diameter": 8}),
    )
    .unwrap();
    assert_eq!(r["profiles"], 5, "{r}");
    let info = call_tool(&mut server, "sketch_info", json!({})).unwrap();
    assert_eq!(info["solve"]["status"], "Ok");
    // Extrude every profile of the plate's outline minus the holes: pick
    // the outer profile by a point inside it.
    let r = call_tool(
        &mut server,
        "model_extrude",
        json!({"distance": 5, "sketch": sk, "profiles": [[0, 15]]}),
    )
    .unwrap();
    assert_eq!(r["feature"]["status"], "ok", "{r}");
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let info = call_tool(&mut server, "body_info", json!({"body": body})).unwrap();
    let hex = 1.5 * 3f64.sqrt() * (4.0 / (std::f64::consts::PI / 6.0).cos()).powi(2);
    let holes = 6.0 * 14.0
        + std::f64::consts::PI * 9.0
        + hex
        + std::f64::consts::PI * 8.0 * 3.175
        + std::f64::consts::PI * 16.0;
    let expected = (60.0 * 40.0 - holes) * 5.0;
    let v = info["volume"].as_f64().unwrap();
    assert!((v - expected).abs() < expected * 2e-3, "{v} vs {expected}");
    let check = call_tool(&mut server, "inspect_validate", json!({})).unwrap();
    assert_eq!(check["ok"], true, "{check}");
}

#[test]
fn refusals_come_back_as_tool_errors_and_change_nothing() {
    let mut server = McpServer::headless();
    // No sketch yet.
    let err = call_tool(
        &mut server,
        "sketch_line",
        json!({"start": [0, 0], "end": [10, 0]}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("no sketch"), "{err}");
    call_tool(&mut server, "sketch_create", json!({})).unwrap();
    let depth = server.session().unwrap().document.undo_depth();
    for (tool, args, says) in [
        (
            "sketch_line",
            json!({"start": [0, 0], "end": [0, 0]}),
            "must differ",
        ),
        (
            "sketch_circle",
            json!({"center": [0, 0], "radius": "45 deg"}),
            "expected a length, got an angle",
        ),
        (
            "sketch_circle",
            json!({"center": [0, 0], "radius": "Missing / 2"}),
            "invalid parameter",
        ),
        (
            "sketch_rectangle",
            json!({"mode": "trapezoid", "corner1": [0, 0], "corner2": [1, 1]}),
            "unknown rectangle mode",
        ),
        (
            "sketch_polygon",
            json!({"center": [0, 0], "radius": 5, "sides": 2}),
            "sides",
        ),
        (
            "sketch_slot",
            json!({"start": [0, 0], "end": [10, 0]}),
            "missing 'width'",
        ),
        (
            "sketch_conic",
            json!({"start": [0, 0], "end": [10, 0], "apex": [5, 5], "rho": 1.5}),
            "rho",
        ),
    ] {
        let resp = server
            .handle(&json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": tool, "arguments": args}}))
            .unwrap();
        assert_eq!(resp["result"]["isError"], true, "{tool} {args}: {resp}");
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            text.contains(says),
            "{tool} {args}: '{text}' does not say '{says}'"
        );
        assert_eq!(
            server.session().unwrap().document.undo_depth(),
            depth,
            "{tool} {args}"
        );
    }
    // An unknown tool is a protocol error, not a tool error.
    let resp = server
        .handle(&json!({"jsonrpc": "2.0", "id": 10, "method": "tools/call", "params": {"name": "sketch_hexagon", "arguments": {}}}))
        .unwrap();
    assert_eq!(resp["error"]["code"], -32602, "{resp}");
}

fn call(server: &mut McpServer, name: &str, args: Value) -> Value {
    call_tool(server, name, args).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The entities of the active sketch by kind (references counted apart),
/// from `sketch_info`.
fn census(server: &mut McpServer) -> std::collections::BTreeMap<String, usize> {
    let info = call(server, "sketch_info", json!({}));
    let mut n = std::collections::BTreeMap::new();
    for e in info["entities"].as_array().unwrap() {
        let mut k = e["kind"].as_str().unwrap().to_string();
        if e["reference"] == true {
            k = format!("reference {k}");
        } else if e["construction"] == true {
            k = format!("construction {k}");
        }
        *n.entry(k).or_insert(0) += 1;
    }
    n
}

fn count(n: &std::collections::BTreeMap<String, usize>, k: &str) -> usize {
    n.get(k).copied().unwrap_or(0)
}

fn profiles(server: &mut McpServer) -> Vec<f64> {
    let info = call(server, "sketch_info", json!({}));
    info["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["area"].as_f64().unwrap())
        .collect()
}

/// The `body/name` references of the edges of `body` whose midpoints lie
/// at height `z`.
fn edges_at(server: &mut McpServer, body: &str, z: f64) -> Vec<String> {
    let edges = call(server, "body_edges", json!({"body": body}));
    edges["edges"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| (e["mid"][2].as_f64().unwrap() - z).abs() < 1e-9)
        .map(|e| format!("{body}/{}", e["name"].as_str().unwrap()))
        .collect()
}

/// The tools the part above does not use, each called through `tools/call`
/// with valid arguments: what it adds to the sketch and the profiles that
/// follow (Point, Polyline, the three Arc modes, Spline, Conic, Text with a
/// font that is not installed), then Project, Intersect, Include and Break
/// Link on a box.
#[test]
fn every_other_creation_tool_works_through_tools_call() {
    let mut server = McpServer::headless();
    call(&mut server, "sketch_create", json!({"plane": "XY"}));
    let base = census(&mut server);
    let r = call(&mut server, "sketch_point", json!({"at": [5, 5]}));
    assert_eq!(r["entities"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(r["profiles"], 0);
    // A closed triangle: three lines sharing their ends, one profile.
    let r = call(
        &mut server,
        "sketch_polyline",
        json!({"points": [[0, 0], [20, 0], [10, 15]], "closed": true}),
    );
    let lines: Vec<u64> = r["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect();
    assert_eq!(lines.len(), 3, "{r}");
    assert_eq!(r["profiles"], 1);
    let a = profiles(&mut server);
    assert!((a[0] - 150.0).abs() < 1e-9, "{a:?}");
    // Arcs: three-point, centre-point and tangent to the triangle's base.
    call(
        &mut server,
        "sketch_arc",
        json!({"start": [40, 0], "mid": [50, 10], "end": [60, 0]}),
    );
    call(
        &mut server,
        "sketch_arc",
        json!({"mode": "center_point", "center": [80, 0], "start": [85, 0], "end": [75, 0]}),
    );
    let r = call(
        &mut server,
        "sketch_arc",
        json!({"mode": "tangent", "curve": lines[0], "start": [20, 0], "end": [30, 10]}),
    );
    let kinds: Vec<String> = call(&mut server, "sketch_info", json!({}))["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| {
            c["entities"]
                .as_array()
                .unwrap()
                .contains(&r["entities"][0])
        })
        .map(|c| c["kind"].as_str().unwrap().to_string())
        .collect();
    assert!(kinds.iter().any(|k| k == "Tangent"), "{kinds:?}");
    // A closed fit point spline: a profile of its own.
    let r = call(
        &mut server,
        "sketch_spline",
        json!({"points": [[0, 40], [10, 50], [20, 40], [10, 30]], "closed": true}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(r["profiles"], 2);
    // A conic with its two construction guides.
    let r = call(
        &mut server,
        "sketch_conic",
        json!({"start": [40, 30], "end": [60, 30], "apex": [50, 45], "rho": 0.4}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 1, "{r}");
    let n = census(&mut server);
    assert_eq!(
        count(&n, "point"),
        count(&base, "point") + 1 + 3 + 6 + 3 + 4 + 3
    );
    assert_eq!(count(&n, "line"), count(&base, "line") + 3, "{n:?}");
    assert_eq!(count(&n, "arc"), count(&base, "arc") + 3, "{n:?}");
    assert_eq!(count(&n, "spline"), 1, "{n:?}");
    assert_eq!(count(&n, "conic"), 1, "{n:?}");
    assert_eq!(count(&n, "construction line"), 2, "{n:?}");
    // Text in a font that is not installed: set in the fallback, with a
    // warning, and a height parameter.
    let r = call(
        &mut server,
        "sketch_text",
        json!({"content": "MCP", "corner": [0, 60], "corner2": [30, 70], "height": "4 mm", "font": "No Such Font 123"}),
    );
    assert!(r["text"].is_u64(), "{r}");
    assert!(!r["warnings"].as_array().unwrap().is_empty(), "{r}");
    assert_eq!(r["parameter"], "TextHeight1", "{r}");
    assert_eq!(r["frame"].as_array().unwrap().len(), 4, "{r}");
    let info = call(&mut server, "sketch_info", json!({}));
    assert_eq!(info["solve"]["status"], "Ok", "{}", info["solve"]);
    call(&mut server, "sketch_finish", json!({}));

    // A 10 mm box, and a sketch on XY: its top edges projected down.
    let r = call(
        &mut server,
        "model_box",
        json!({"corner": [100, 0, 0], "size": [10, 10, 10]}),
    );
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    call(&mut server, "sketch_create", json!({"plane": "XY"}));
    let top = edges_at(&mut server, &body, 10.0);
    assert_eq!(top.len(), 4);
    let r = call(&mut server, "sketch_project", json!({"edges": top}));
    let projected = r["entities"].clone();
    assert_eq!(projected.as_array().unwrap().len(), 4, "{r}");
    assert_eq!(r["profiles"], 1);
    assert_eq!(count(&census(&mut server), "reference line"), 4);
    assert!((profiles(&mut server)[0] - 100.0).abs() < 1e-9);
    // Break Link: ordinary lines from now on.
    let r = call(
        &mut server,
        "sketch_break_link",
        json!({"entities": projected}),
    );
    assert_eq!(r["entities"].as_array().unwrap().len(), 4, "{r}");
    let n = census(&mut server);
    assert_eq!(count(&n, "reference line"), 0, "{n:?}");
    assert_eq!(count(&n, "line"), 4, "{n:?}");
    let info = call(&mut server, "sketch_info", json!({}));
    assert!(info["projections"].as_array().unwrap().is_empty());
    call(&mut server, "sketch_finish", json!({}));
    // Intersect: a plane through the middle of the box cuts its outline.
    let p = call(
        &mut server,
        "model_plane_offset",
        json!({"base": "XY", "distance": 5}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    call(&mut server, "sketch_create", json!({"plane": p}));
    let r = call(&mut server, "sketch_intersect", json!({"bodies": [body]}));
    assert_eq!(r["entities"].as_array().unwrap().len(), 4, "{r}");
    assert_eq!(r["profiles"], 1);
    assert_eq!(count(&census(&mut server), "reference line"), 4);
    call(&mut server, "sketch_finish", json!({}));
    // Include: the top face's edges, in a sketch on that face.
    let faces = call(&mut server, "body_faces", json!({"body": body}));
    let top_face = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["normal"][2].as_f64().unwrap() > 0.9)
        .map(|f| format!("{body}/{}", f["name"].as_str().unwrap()))
        .unwrap();
    call(&mut server, "sketch_create", json!({"plane": top_face}));
    let top_edges = edges_at(&mut server, &body, 10.0);
    let r = call(&mut server, "sketch_include", json!({"edges": top_edges}));
    assert_eq!(r["entities"].as_array().unwrap().len(), 4, "{r}");
    assert_eq!(r["profiles"], 1);
    let info = call(&mut server, "sketch_info", json!({}));
    assert_eq!(info["solve"]["dof"], 0, "included geometry is pinned");
    // Out of the sketch plane: refused, nothing changes.
    let depth = server.session().unwrap().document.undo_depth();
    let bottom = edges_at(&mut server, &body, 0.0);
    let err = call_tool(&mut server, "sketch_include", json!({"edges": bottom})).unwrap_err();
    assert!(err.to_string().contains("3D sketches"), "{err}");
    assert_eq!(server.session().unwrap().document.undo_depth(), depth);
}

/// Redefine Sketch Plane through MCP (`feature_edit` with `plane`): a face
/// of the body the sketch itself made is refused as a tool error and
/// changes nothing; an origin plane is accepted.
#[test]
fn redefine_sketch_plane_through_tools_call() {
    let mut server = McpServer::headless();
    let sk = call(&mut server, "sketch_create", json!({"plane": "XY"}))["sketch"]
        .as_u64()
        .unwrap();
    call(
        &mut server,
        "sketch_rectangle",
        json!({"corner1": [0, 0], "corner2": [20, 10]}),
    );
    let r = call(
        &mut server,
        "model_extrude",
        json!({"distance": 4, "sketch": sk}),
    );
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let faces = call(&mut server, "body_faces", json!({"body": body}));
    let top = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["normal"][2].as_f64().unwrap() > 0.9)
        .map(|f| format!("{body}/{}", f["name"].as_str().unwrap()))
        .unwrap();
    let depth = server.session().unwrap().document.undo_depth();
    let resp = server
        .handle(&json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "feature_edit", "arguments": {"id": sk, "changes": {"plane": top}}}}))
        .unwrap();
    assert_eq!(resp["result"]["isError"], true, "{resp}");
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("later in the timeline"), "{text}");
    let s = server.session().unwrap();
    assert_eq!(s.document.undo_depth(), depth);
    assert!(!s.document.can_redo());
    let f = s
        .document
        .features()
        .iter()
        .find(|f| u64::from(f.id.0) == sk)
        .unwrap();
    assert_eq!(format!("{:?}", s.document.status(f.id)), "Ok");
    // YZ is fine: the block now stands on it, 4 mm along X.
    call(
        &mut server,
        "feature_edit",
        json!({"id": sk, "changes": {"plane": "YZ"}}),
    );
    let info = call(&mut server, "body_info", json!({"body": body}));
    let (lo, hi) = (&info["bbox"]["min"], &info["bbox"]["max"]);
    let dx = hi[0].as_f64().unwrap() - lo[0].as_f64().unwrap();
    assert!((dx - 4.0).abs() < 1e-2, "{info}");
    assert_eq!(server.session().unwrap().document.undo_depth(), depth + 1);
}

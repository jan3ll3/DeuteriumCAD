//! The SURFACE tab through MCP (`docs/audits/audit-surface.md`): every
//! surface tool is listed with its schema, runs on a headless server with
//! the arguments an agent would send, and maps failures to tool errors.

use cad_mcp::{McpServer, call_tool};
use serde_json::{Value, json};

const TOOLS: &[&str] = &[
    "surface_extrude",
    "surface_revolve",
    "surface_sweep",
    "surface_loft",
    "surface_ruled",
    "surface_patch",
    "surface_offset",
    "surface_fill",
    "surface_thicken",
    "surface_trim",
    "surface_extend",
    "surface_stitch",
    "surface_unstitch",
    "surface_reverse_normal",
    "surface_untrim",
    "surface_pipe",
];

fn call(s: &mut McpServer, name: &str, args: Value) -> Value {
    call_tool(s, name, args.clone()).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

/// The raw `tools/call` response.
fn raw(s: &mut McpServer, name: &str, args: Value) -> Value {
    s.handle(&json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
        "params": {"name": name, "arguments": args}}))
        .unwrap()
}

fn created(r: &Value) -> Vec<String> {
    r["feature"]["created"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b.as_str().unwrap().to_string())
        .collect()
}

fn area(s: &mut McpServer, body: &str) -> f64 {
    let v = call(s, "body_info", json!({"body": body}));
    assert_eq!(v["validation_issues"], json!([]), "{v}");
    v["area"].as_f64().unwrap()
}

fn sketch(s: &mut McpServer, plane: &str) -> u64 {
    call(s, "sketch_create", json!({"plane": plane}))["sketch"]
        .as_u64()
        .unwrap()
}

fn edge_at(s: &mut McpServer, body: &str, p: [f64; 3]) -> String {
    let v = call(s, "body_edges", json!({"body": body}));
    let d = |e: &Value| -> f64 {
        (0..3)
            .map(|i| (e["mid"][i].as_f64().unwrap() - p[i]).powi(2))
            .sum()
    };
    let e = v["edges"]
        .as_array()
        .unwrap()
        .iter()
        .min_by(|a, b| d(a).total_cmp(&d(b)))
        .unwrap();
    format!("{body}/{}", e["name"].as_str().unwrap())
}

#[test]
fn every_surface_tool_is_listed_with_a_usable_schema() {
    let mut s = McpServer::headless();
    let list = s
        .handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .unwrap();
    let tools = list["result"]["tools"].as_array().unwrap();
    for name in TOOLS {
        let t = tools
            .iter()
            .find(|t| t["name"] == *name)
            .unwrap_or_else(|| panic!("{name} not listed"));
        assert!(!t["title"].as_str().unwrap().is_empty());
        let desc = t["description"].as_str().unwrap();
        assert!(desc.ends_with("[Surface]"), "{name}: {desc}");
        let schema = &t["inputSchema"];
        assert_eq!(schema["type"], "object");
        for r in schema["required"].as_array().unwrap() {
            assert!(schema["properties"].get(r.as_str().unwrap()).is_some());
        }
        // Every property says what it is.
        for (k, p) in schema["properties"].as_object().unwrap() {
            assert!(
                !p["description"].as_str().unwrap_or("").is_empty(),
                "{name}.{k}"
            );
        }
    }
    // Arguments that take ids or objects say so (a strict client must be
    // able to send a sketch id as a loft section or a sweep path, and a
    // face reference as a trim plane).
    let schema = |n: &str| {
        tools.iter().find(|t| t["name"] == n).unwrap()["inputSchema"]["properties"].clone()
    };
    // A property with no type at all would allow anything and tell an
    // agent nothing: each names the types it takes.
    let allows = |p: &Value, ty: &str| -> bool {
        let t = &p["type"];
        t == ty || t.as_array().is_some_and(|a| a.iter().any(|x| x == ty))
    };
    let sections = &schema("surface_loft")["sections"];
    assert!(allows(&sections["items"], "integer"), "{sections}");
    assert!(allows(&sections["items"], "object"), "{sections}");
    for n in ["surface_sweep", "surface_pipe"] {
        let path = &schema(n)["path"];
        assert!(
            allows(path, "integer") && allows(path, "object"),
            "{n}: {path}"
        );
    }
    for (n, k) in [("surface_trim", "plane"), ("surface_ruled", "direction")] {
        let p = &schema(n)[k];
        assert!(allows(p, "object") && allows(p, "string"), "{n}.{k}: {p}");
        // The description lists the forms.
        let d = p["description"].as_str().unwrap();
        assert!(
            d.contains("'body/name'") && d.contains("\"face\""),
            "{n}.{k}: {d}"
        );
    }
    for n in TOOLS {
        let t = tools.iter().find(|t| t["name"] == *n).unwrap();
        for (k, p) in t["inputSchema"]["properties"].as_object().unwrap() {
            assert!(!p["type"].is_null(), "{n}.{k} has no type: {p}");
        }
    }
}

#[test]
fn a_surface_model_built_through_mcp() {
    let mut s = McpServer::headless();
    // Extrude an open L, rule a strip on it, stitch, thicken a patch.
    let l = sketch(&mut s, "XY");
    call(
        &mut s,
        "sketch_polyline",
        json!({"points": [[0, 0], [10, 0], [10, 5]]}),
    );
    call(&mut s, "sketch_finish", json!({}));
    let r = call(
        &mut s,
        "surface_extrude",
        json!({"sketch": l, "distance": "4 mm"}),
    );
    let lsheet = created(&r)[0].clone();
    assert!((area(&mut s, &lsheet) - 60.0).abs() < 1e-6);
    let e = edge_at(&mut s, &lsheet, [5.0, 0.0, 4.0]);
    let strip = created(&call(
        &mut s,
        "surface_ruled",
        json!({"edges": [e], "distance": 2, "type": "tangent"}),
    ))[0]
        .clone();
    call(
        &mut s,
        "surface_stitch",
        json!({"bodies": [lsheet, strip], "tolerance": "0.01 mm"}),
    );
    assert!((area(&mut s, &lsheet) - 80.0).abs() < 1e-6);
    let e = edge_at(&mut s, &lsheet, [10.0, 2.5, 0.0]);
    call(
        &mut s,
        "surface_extend",
        json!({"edges": [e], "distance": 1, "type": "perpendicular"}),
    );
    call(
        &mut s,
        "surface_reverse_normal",
        json!({"bodies": [lsheet]}),
    );
    let r = call(
        &mut s,
        "surface_offset",
        json!({"body": lsheet, "distance": "0.5 mm"}),
    );
    let off = created(&r)[0].clone();
    // A plate with a hole: trim, untrim, then fill a tube.
    let ps = sketch(&mut s, "XY");
    call(
        &mut s,
        "sketch_rectangle",
        json!({"corner1": [20, 0], "corner2": [30, 6]}),
    );
    call(
        &mut s,
        "sketch_circle",
        json!({"center": [25, 3], "radius": 1}),
    );
    call(&mut s, "sketch_finish", json!({}));
    let plate = created(&call(
        &mut s,
        "surface_patch",
        json!({"sketch": ps, "profiles": [[20.5, 0.5]]}),
    ))[0]
        .clone();
    call(&mut s, "surface_untrim", json!({"body": plate}));
    assert!((area(&mut s, &plate) - 60.0).abs() < 1e-6);
    // Trim with a solid tool: what lies inside the box.
    let boxb = created(&call(
        &mut s,
        "model_box",
        json!({"corner": [20, -1, -1], "size": [4, 8, 2]}),
    ))[0]
        .clone();
    call(&mut s, "surface_trim", json!({"body": plate, "tool": boxb}));
    assert!((area(&mut s, &plate) - 24.0).abs() < 1e-6);
    let thick = created(&call(
        &mut s,
        "surface_thicken",
        json!({"bodies": [plate], "thickness": 1, "symmetric": true}),
    ))[0]
        .clone();
    let v = call(&mut s, "body_info", json!({"body": thick}));
    assert_eq!(v["body_type"], "solid");
    assert!((v["volume"].as_f64().unwrap() - 24.0).abs() < 1e-6);
    // Trim with a plane given as a face reference object, and a ruled
    // strip along an edge reference object.
    let ps2 = sketch(&mut s, "XY");
    call(
        &mut s,
        "sketch_rectangle",
        json!({"corner1": [60, 0], "corner2": [70, 6]}),
    );
    call(&mut s, "sketch_finish", json!({}));
    let plate2 = created(&call(&mut s, "surface_patch", json!({"sketch": ps2})))[0].clone();
    let box2 = created(&call(
        &mut s,
        "model_box",
        json!({"corner": [64, -1, -1], "size": [4, 8, 2]}),
    ))[0]
        .clone();
    let faces = call(&mut s, "body_faces", json!({"body": box2}));
    let side = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| (f["normal"][0].as_f64().unwrap() + 1.0).abs() < 1e-9)
        .unwrap()["name"]
        .as_str()
        .unwrap()
        .to_string();
    call(
        &mut s,
        "surface_trim",
        json!({"body": plate2, "plane": {"face": format!("{box2}/{side}")}}),
    );
    // The face at x = 64 looks along -X: x 60..64 stays.
    assert!((area(&mut s, &plate2) - 24.0).abs() < 1e-6);
    let far = edge_at(&mut s, &plate2, [62.0, 6.0, 0.0]);
    let up = edge_at(&mut s, &box2, [64.0, -1.0, 0.0]);
    let strip = created(&call(
        &mut s,
        "surface_ruled",
        json!({"edges": [far], "distance": 2, "direction": {"edge": up}}),
    ))[0]
        .clone();
    assert!((area(&mut s, &strip) - 8.0).abs() < 1e-6);
    // Unstitch several bodies in one call.
    let parts = created(&call(
        &mut s,
        "surface_unstitch",
        json!({"bodies": [box2, strip]}),
    ));
    assert_eq!(parts.len(), 7, "{parts:?}");
    // Unstitch the offset; a tube filled into a solid.
    let pieces = created(&call(&mut s, "surface_unstitch", json!({"body": off})));
    assert!(pieces.len() >= 3, "{pieces:?}");
    let ts = sketch(&mut s, "XY");
    call(
        &mut s,
        "sketch_rectangle",
        json!({"corner1": [40, 0], "corner2": [50, 6]}),
    );
    call(&mut s, "sketch_finish", json!({}));
    let tube = created(&call(
        &mut s,
        "surface_extrude",
        json!({"sketch": ts, "distance": 4}),
    ))[0]
        .clone();
    call(&mut s, "surface_fill", json!({"body": tube}));
    let v = call(&mut s, "body_info", json!({"body": tube}));
    assert_eq!(v["body_type"], "solid");
    assert!((v["volume"].as_f64().unwrap() - 240.0).abs() < 1e-6);
    // Loft, revolve, sweep and pipe with sketch ids as an agent sends them.
    let c0 = sketch(&mut s, "XY");
    call(
        &mut s,
        "sketch_circle",
        json!({"center": [0, 40], "radius": 3}),
    );
    call(&mut s, "sketch_finish", json!({}));
    let pl = call(
        &mut s,
        "model_plane_offset",
        json!({"base": "XY", "distance": 10}),
    )["feature"]["id"]
        .as_u64()
        .unwrap();
    let c1 = sketch(&mut s, &pl.to_string());
    call(
        &mut s,
        "sketch_circle",
        json!({"center": [0, 40], "radius": 2}),
    );
    call(&mut s, "sketch_finish", json!({}));
    let loft = created(&call(
        &mut s,
        "surface_loft",
        json!({"sections": [c0, {"sketch": c1}]}),
    ));
    assert_eq!(loft.len(), 1);
    // Sketch ids as strings, as some clients send every id.
    let loft2 = created(&call(
        &mut s,
        "surface_loft",
        json!({"sections": [c0.to_string(), c1.to_string()]}),
    ));
    assert!((area(&mut s, &loft2[0]) - area(&mut s, &loft[0])).abs() < 1e-6);
    let rev = created(&call(
        &mut s,
        "surface_revolve",
        json!({"sketch": c0, "angle": "90 deg", "axis_origin": [10, 0], "axis_dir": [0, 1]}),
    ));
    assert_eq!(rev.len(), 1);
    let path = sketch(&mut s, "YZ");
    call(
        &mut s,
        "sketch_line",
        json!({"start": [40, 0], "end": [40, 20]}),
    );
    call(&mut s, "sketch_finish", json!({}));
    let sw = created(&call(
        &mut s,
        "surface_sweep",
        json!({"sketch": c0, "path": path.to_string()}),
    ));
    assert_eq!(sw.len(), 1);
    // A circle of r 3 swept 20: its side, 2π·3·20.
    let side = 120.0 * std::f64::consts::PI;
    let a = area(&mut s, &sw[0]);
    assert!((a - side).abs() < side * 5e-3, "{a} vs {side}");
    let pipe = created(&call(
        &mut s,
        "surface_pipe",
        json!({"path": {"sketch": path}, "size": 2}),
    ));
    assert_eq!(pipe.len(), 1);
    let info = call(&mut s, "document_info", json!({}));
    assert!(
        info["features"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["status"] != "error"),
        "{info}"
    );
}

#[test]
fn surface_tool_errors_come_back_as_tool_errors() {
    let mut s = McpServer::headless();
    // Nothing to work on.
    for name in TOOLS {
        let r = raw(&mut s, name, json!({}));
        assert_eq!(r["result"]["isError"], true, "{name}: {r}");
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!text.is_empty(), "{name}");
    }
    // Wrong types and unknown options are refused with the reason.
    let ps = sketch(&mut s, "XY");
    call(
        &mut s,
        "sketch_rectangle",
        json!({"corner1": [0, 0], "corner2": [10, 6]}),
    );
    call(&mut s, "sketch_finish", json!({}));
    let plate = created(&call(&mut s, "surface_patch", json!({"sketch": ps})))[0].clone();
    for (name, args, words) in [
        (
            "surface_extrude",
            json!({"sketch": ps, "distance": [1]}),
            "number or expression",
        ),
        (
            "surface_loft",
            json!({"sections": "1, 2"}),
            "must be a list",
        ),
        (
            "surface_ruled",
            json!({"edges": "x", "distance": 1}),
            "'body/name'",
        ),
        (
            "surface_extend",
            json!({"edges": [format!("{plate}/1:1")], "type": "sideways"}),
            "unknown type",
        ),
        ("surface_stitch", json!({"bodies": [plate]}), "two or more"),
        (
            "surface_thicken",
            json!({"bodies": [plate], "thickness": "1 deg"}),
            "expected a length",
        ),
    ] {
        let r = raw(&mut s, name, args);
        assert_eq!(r["result"]["isError"], true, "{name}: {r}");
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(words), "{name}: {text}");
        if text.contains("kept in the timeline") {
            call(&mut s, "document_undo", json!({}));
        }
    }
    // The shared SOLID tools refuse a surface's open edges and faces with
    // the reason and add nothing (they used to leave failed features).
    let features = |s: &mut McpServer| {
        call(s, "document_info", json!({}))["features"]
            .as_array()
            .unwrap()
            .len()
    };
    let open = edge_at(&mut s, &plate, [10.0, 3.0, 0.0]);
    let face = call(&mut s, "body_faces", json!({"body": plate}))["faces"][0]["name"]
        .as_str()
        .unwrap()
        .to_string();
    let face = format!("{plate}/{face}");
    for (name, args, words) in [
        (
            "model_fillet",
            json!({"edges": [open], "radius": 1}),
            "between two faces",
        ),
        (
            "model_chamfer",
            json!({"edges": [open], "distance": 1}),
            "between two faces",
        ),
        (
            "model_offset_face",
            json!({"faces": [face], "distance": 1}),
            "surface body",
        ),
        (
            "model_press_pull",
            json!({"faces": [face], "distance": 1}),
            "surface body",
        ),
        (
            "model_draft",
            json!({"faces": [face], "angle": "5 deg"}),
            "surface body",
        ),
    ] {
        let n = features(&mut s);
        let r = raw(&mut s, name, args);
        assert_eq!(r["result"]["isError"], true, "{name}: {r}");
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(words), "{name}: {text}");
        assert!(!text.contains("kept in the timeline"), "{name}: {text}");
        assert_eq!(features(&mut s), n, "{name} added a feature");
    }
    // A failed feature stays in the timeline with its error, and says so.
    let r = raw(
        &mut s,
        "surface_offset",
        json!({"body": plate, "distance": 0}),
    );
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("kept in the timeline"), "{text}");
    call(&mut s, "document_undo", json!({}));
    let info = call(&mut s, "document_info", json!({}));
    assert!(
        info["features"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["status"] != "error"),
        "{info}"
    );
}

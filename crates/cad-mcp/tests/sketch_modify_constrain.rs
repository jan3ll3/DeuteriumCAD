//! Audit of the sketch modify tools, the constraints, the dimensions and the
//! named parameters through the MCP server (`docs/audits/audit-sketch-modify-constrain.md`):
//! every tool of the area is listed with a schema that declares and accepts
//! the arguments it is called with, a description, and errors that come
//! back as tool errors with the API's message; a model built and edited
//! only through MCP tool calls survives undo, redo, save and reopen.

use cad_mcp::{McpServer, call_tool};
use serde_json::{Value, json};

/// The commands of the area.
const AREA: &[&str] = &[
    "sketch.fillet",
    "sketch.chamfer",
    "sketch.trim",
    "sketch.extend",
    "sketch.break",
    "sketch.offset",
    "sketch.mirror",
    "sketch.pattern_rectangular",
    "sketch.pattern_circular",
    "sketch.pattern_edit",
    "sketch.move",
    "sketch.move_point",
    "sketch.scale",
    "sketch.blend",
    "sketch.auto_constrain",
    "sketch.auto_dimension",
    "sketch.constrain",
    "sketch.set_dimension",
    "sketch.rename_dimension",
    "sketch.delete",
    "sketch.info",
    "parameter.set",
    "parameter.rename",
    "parameter.remove",
    "parameter.list",
];

fn server() -> McpServer {
    let mut s = McpServer::headless();
    let init = s
        .handle(&json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "audit", "version": "0"}}}))
        .unwrap();
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    s
}

fn tool(name: &str) -> String {
    name.replace('.', "_")
}

fn call(s: &mut McpServer, name: &str, args: Value) -> Value {
    call_tool(s, &tool(name), args.clone()).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

/// The raw `tools/call` response.
fn raw(s: &mut McpServer, name: &str, args: Value) -> Value {
    s.handle(&json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": tool(name), "arguments": args}}))
        .unwrap()
}

fn tools(s: &mut McpServer) -> Vec<Value> {
    let r = s
        .handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .unwrap();
    r["result"]["tools"].as_array().unwrap().clone()
}

/// Does `v` have one of the JSON schema `type`s?
fn has_type(v: &Value, ty: &Value) -> bool {
    let one = |t: &str| match t {
        "number" => v.is_number(),
        "integer" => v.is_i64() || v.is_u64(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        "null" => v.is_null(),
        _ => true,
    };
    match ty {
        Value::String(t) => one(t),
        Value::Array(ts) => ts.iter().any(|t| t.as_str().is_some_and(one)),
        _ => true,
    }
}

/// Every argument is declared by the tool's schema and has a type the
/// schema allows; every required argument is there.
fn schema_problems(tools: &[Value], name: &str, args: &Value) -> Vec<String> {
    let Some(t) = tools.iter().find(|t| t["name"] == tool(name)) else {
        return vec![format!("{name}: not listed")];
    };
    let schema = &t["inputSchema"];
    let props = schema["properties"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for (k, v) in args.as_object().unwrap() {
        match props.get(k) {
            None => out.push(format!("{name}: argument '{k}' is not in the schema")),
            Some(p) => {
                if !p["type"].is_null() && !has_type(v, &p["type"]) {
                    out.push(format!(
                        "{name}: '{k}' = {v} does not have the schema type {}",
                        p["type"]
                    ));
                }
                if let (Some(items), Some(arr)) = (p.get("items"), v.as_array()) {
                    for x in arr {
                        if !items["type"].is_null() && !has_type(x, &items["type"]) {
                            out.push(format!("{name}: '{k}' item {x} is not {}", items["type"]));
                        }
                    }
                }
            }
        }
    }
    for r in schema["required"].as_array().into_iter().flatten() {
        let r = r.as_str().unwrap();
        if args.get(r).is_none() {
            out.push(format!("{name}: required '{r}' missing from the call"));
        }
    }
    out
}

fn ids(v: &Value) -> Vec<u64> {
    v["entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_u64)
        .collect()
}

#[test]
fn every_tool_of_the_area_is_listed_with_a_schema_and_a_description() {
    let mut s = server();
    let list = tools(&mut s);
    let mut problems = Vec::new();
    for name in AREA {
        let Some(t) = list.iter().find(|t| t["name"] == tool(name)) else {
            problems.push(format!("{name}: not listed"));
            continue;
        };
        let d = t["description"].as_str().unwrap_or("");
        if d.len() < 30 || !d.ends_with(']') {
            problems.push(format!("{name}: description '{d}'"));
        }
        if t["title"].as_str().is_none_or(str::is_empty) {
            problems.push(format!("{name}: no title"));
        }
        let schema = &t["inputSchema"];
        if schema["type"] != "object" {
            problems.push(format!("{name}: schema {schema}"));
        }
        for (k, p) in schema["properties"].as_object().into_iter().flatten() {
            if p["description"].as_str().is_none_or(str::is_empty) {
                problems.push(format!("{name}: '{k}' has no description"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_model_is_built_constrained_and_modified_through_mcp() {
    let mut s = server();
    let list = tools(&mut s);
    let mut problems = Vec::new();
    // Each call is checked against the schema first, then run.
    let mut go = |s: &mut McpServer, name: &str, args: Value| -> Value {
        problems.extend(schema_problems(&list, name, &args));
        call(s, name, args)
    };
    go(
        &mut s,
        "parameter.set",
        json!({"name": "W", "expression": "60 mm"}),
    );
    go(&mut s, "sketch.create", json!({"plane": "XY"}));
    let rect = ids(&go(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [60, 40]}),
    ));
    let d = go(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [rect[0]], "value": "W"}),
    );
    assert_eq!(d["name"], "d1", "{d}");
    go(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [rect[1]], "value": "Height=40"}),
    );
    let fillet = go(
        &mut s,
        "sketch.fillet",
        json!({"entities": [rect[0], rect[1]], "radius": "0.5 cm"}),
    );
    assert!(fillet["arc"].is_u64(), "{fillet}");
    let chamfer = go(
        &mut s,
        "sketch.chamfer",
        json!({"entities": [rect[2], rect[3]], "distance": 3, "type": "distance_angle", "angle": 30}),
    );
    assert!(chamfer["created"].as_array().is_some_and(|a| !a.is_empty()));
    let hole = ids(&go(
        &mut s,
        "sketch.circle",
        json!({"center": [10, 10], "radius": 2}),
    ))[0];
    go(
        &mut s,
        "sketch.constrain",
        json!({"kind": "diameter", "entities": [hole], "value": 4}),
    );
    let p = go(
        &mut s,
        "sketch.pattern_rectangular",
        json!({"entities": [hole], "count": 4, "spacing": "W/5", "count2": 2, "spacing2": 20}),
    );
    let pattern = p["pattern"].as_u64().expect("pattern id");
    go(
        &mut s,
        "sketch.pattern_edit",
        json!({"pattern": pattern, "count": 3}),
    );
    let axis = ids(&go(
        &mut s,
        "sketch.line",
        json!({"start": [30, -20], "end": [30, 60]}),
    ))[0];
    go(
        &mut s,
        "sketch.construction",
        json!({"entities": [axis], "construction": true}),
    );
    let c = ids(&go(
        &mut s,
        "sketch.circle",
        json!({"center": [80, 20], "radius": 3}),
    ))[0];
    go(
        &mut s,
        "sketch.pattern_circular",
        json!({"entities": [c], "center": [80, 0], "count": 3, "angle": 90}),
    );
    let m = ids(&go(
        &mut s,
        "sketch.circle",
        json!({"center": [40, 50], "radius": 1}),
    ))[0];
    go(
        &mut s,
        "sketch.mirror",
        json!({"entities": [m], "axis": axis}),
    );
    let a = ids(&go(
        &mut s,
        "sketch.line",
        json!({"start": [0, 80], "end": [60, 80]}),
    ))[0];
    let b = ids(&go(
        &mut s,
        "sketch.line",
        json!({"start": [20, 70], "end": [20, 90]}),
    ))[0];
    let cc = ids(&go(
        &mut s,
        "sketch.line",
        json!({"start": [40, 70], "end": [40, 90]}),
    ))[0];
    go(&mut s, "sketch.trim", json!({"entity": a, "at": [30, 80]}));
    go(&mut s, "sketch.break", json!({"entity": b, "at": [20, 85]}));
    let short = ids(&go(
        &mut s,
        "sketch.line",
        json!({"start": [45, 75], "end": [50, 75]}),
    ))[0];
    let _ = cc;
    let wall = ids(&go(
        &mut s,
        "sketch.line",
        json!({"start": [70, 60], "end": [70, 100]}),
    ))[0];
    let _ = wall;
    go(
        &mut s,
        "sketch.extend",
        json!({"entity": short, "at": [49, 75]}),
    );
    let sq = ids(&go(
        &mut s,
        "sketch.polyline",
        json!({"points": [[100, 100], [120, 100], [120, 120], [100, 120]], "closed": true}),
    ));
    go(
        &mut s,
        "sketch.offset",
        json!({"entities": [sq[0]], "distance": 2}),
    );
    go(
        &mut s,
        "sketch.move",
        json!({"entities": sq, "mode": "translate", "delta": [5, 0], "copy": true}),
    );
    go(
        &mut s,
        "sketch.scale",
        json!({"entities": [hole], "factor": 1.5, "point": [10, 10]}),
    );
    let l1 = ids(&go(
        &mut s,
        "sketch.line",
        json!({"start": [150, 0], "end": [170, 0]}),
    ))[0];
    let l2 = ids(&go(
        &mut s,
        "sketch.line",
        json!({"start": [180, 10], "end": [200, 10]}),
    ))[0];
    go(
        &mut s,
        "sketch.blend",
        json!({"entities": [l1, l2], "continuity": "g1"}),
    );
    go(
        &mut s,
        "sketch.auto_constrain",
        json!({"tolerance": 0.01, "angle": 0.5}),
    );
    let pt = ids(&go(&mut s, "sketch.point", json!({"at": [150, 50]})))[0];
    go(
        &mut s,
        "sketch.move_point",
        json!({"point": pt, "to": [151, 52]}),
    );
    let pt2 = ids(&go(&mut s, "sketch.point", json!({"at": [160, 40]})))[0];
    let dim = go(
        &mut s,
        "sketch.constrain",
        json!({"kind": "distance", "entities": [pt, pt2], "driven": true}),
    );
    let dim_id = dim["constraint"].as_u64().unwrap();
    go(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": dim_id, "label": [5, 5]}),
    );
    go(
        &mut s,
        "sketch.rename_dimension",
        json!({"constraint": dim_id, "name": "Probe"}),
    );
    go(
        &mut s,
        "parameter.rename",
        json!({"old": "W", "new": "Width"}),
    );
    let list_p = go(&mut s, "parameter.list", json!({}));
    assert!(
        list_p["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "Probe"),
        "{list_p}"
    );
    go(
        &mut s,
        "sketch.auto_dimension",
        json!({"scheme": "baseline"}),
    );
    let info = go(&mut s, "sketch.info", json!({}));
    assert_eq!(info["solve"]["status"], "Ok", "{}", info["solve"]);
    assert_eq!(info["solve"]["dof"], info["degrees_of_freedom"]);
    // Undo and redo the last command through MCP.
    let before = info["constraints"].as_array().unwrap().len();
    call(&mut s, "document.undo", json!({}));
    let undone = call(&mut s, "sketch.info", json!({}));
    assert!(undone["constraints"].as_array().unwrap().len() < before);
    call(&mut s, "document.redo", json!({}));
    let redone = call(&mut s, "sketch.info", json!({}));
    assert_eq!(redone["constraints"], info["constraints"]);
    // Save and reopen through MCP.
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let path = dir.join("audit_sketch_modify_constrain.cadt");
    call(
        &mut s,
        "document.save",
        json!({"path": path.display().to_string()}),
    );
    call(
        &mut s,
        "document.open",
        json!({"path": path.display().to_string()}),
    );
    let sketch = info["id"].as_u64().unwrap();
    let reopened = call(&mut s, "sketch.info", json!({ "sketch": sketch }));
    assert_eq!(reopened["entities"], info["entities"]);
    assert_eq!(reopened["constraints"], info["constraints"]);
    assert_eq!(reopened["solve"]["dof"], info["solve"]["dof"]);
    let _ = std::fs::remove_file(&path);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn errors_come_back_as_tool_errors_with_the_api_message() {
    let mut s = server();
    // No sketch at all.
    for (name, args) in [
        ("sketch.fillet", json!({"entities": [1, 2], "radius": 2})),
        (
            "sketch.constrain",
            json!({"kind": "horizontal", "entities": [1]}),
        ),
        ("sketch.set_dimension", json!({"constraint": 1, "value": 2})),
        ("sketch.auto_constrain", json!({})),
    ] {
        let r = raw(&mut s, name, args);
        assert_eq!(r["result"]["isError"], true, "{name}: {r}");
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("sketch"), "{name}: {text}");
    }
    call(&mut s, "sketch.create", json!({"plane": "XY"}));
    let l = ids(&call(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [10, 0]}),
    ))[0];
    let c = ids(&call(
        &mut s,
        "sketch.circle",
        json!({"center": [0, 20], "radius": 3}),
    ))[0];
    // Wrong entities: the message says what the constraint takes.
    let r = raw(
        &mut s,
        "sketch.constrain",
        json!({"kind": "parallel", "entities": [l, c]}),
    );
    assert_eq!(r["result"]["isError"], true);
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Parallel takes two lines"), "{text}");
    // Bad values: missing required arguments, bad expressions, bad units.
    for (name, args, needle) in [
        ("sketch.fillet", json!({"entities": [l, c]}), "radius"),
        (
            "sketch.constrain",
            json!({"kind": "length", "entities": [l], "value": "2*nope"}),
            "nope",
        ),
        (
            "sketch.constrain",
            json!({"kind": "length", "entities": [l], "value": "10 deg"}),
            "",
        ),
        (
            "sketch.offset",
            json!({"entities": [l], "distance": "3 deg"}),
            "angle",
        ),
        (
            "sketch.scale",
            json!({"entities": [l], "factor": 0, "point": [0, 0]}),
            "factor",
        ),
    ] {
        let r = raw(&mut s, name, args.clone());
        assert_eq!(r["result"]["isError"], true, "{name} {args}: {r}");
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!text.is_empty() && text.contains(needle), "{name}: {text}");
    }
    // Nothing of that left an undo step.
    let info = call(&mut s, "document.info", json!({}));
    assert_eq!(info["can_redo"], false);
    let sk = call(&mut s, "sketch.info", json!({}));
    assert_eq!(sk["constraints"], json!([]), "{sk}");
    // Drags that cannot move anything: a point on a fixed circle dragged to
    // its centre (the constraints cannot follow), the fixed centre itself,
    // the origin. Each is a tool error that changes nothing and leaves
    // nothing to undo or redo.
    let centre = sk["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == c)
        .and_then(|e| e["center"].as_u64())
        .unwrap();
    call(
        &mut s,
        "sketch.constrain",
        json!({"kind": "fix", "entities": [c]}),
    );
    let p = ids(&call(&mut s, "sketch.point", json!({"at": [3, 20]})))[0];
    call(
        &mut s,
        "sketch.constrain",
        json!({"kind": "point_on_curve", "entities": [p, c]}),
    );
    let before = call(&mut s, "sketch.info", json!({}));
    let undo_before = call(&mut s, "document.info", json!({}));
    for (args, needle) in [
        (json!({"point": p, "to": [0, 20]}), "cannot follow"),
        (json!({"point": centre, "to": [5, 5]}), "did not move"),
        // (the origin point is entity u32::MAX)
        (json!({"point": u32::MAX, "to": [5, 5]}), "did not move"),
        (json!({"point": l, "to": [5, 5]}), "not a point"),
    ] {
        let r = raw(&mut s, "sketch.move_point", args.clone());
        assert_eq!(r["result"]["isError"], true, "{args}: {r}");
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(needle), "{args}: {text}");
        let after = call(&mut s, "sketch.info", json!({}));
        assert_eq!(
            after["entities"], before["entities"],
            "{args}: nothing moved"
        );
        let d = call(&mut s, "document.info", json!({}));
        assert_eq!(d["can_redo"], false, "{args}");
        assert_eq!(d["can_undo"], undo_before["can_undo"], "{args}");
    }
    // A drag the constraints follow: the point goes round the circle.
    let r = call(
        &mut s,
        "sketch.move_point",
        json!({"point": p, "to": [0, 30]}),
    );
    assert_eq!(r["status"], "Ok", "{r}");
    let moved = call(&mut s, "sketch.info", json!({}));
    let at = moved["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == p)
        .unwrap()["at"]
        .clone();
    assert!(
        (at[0].as_f64().unwrap()).abs() < 1e-6 && (at[1].as_f64().unwrap() - 23.0).abs() < 1e-6,
        "{at}"
    );
    call(&mut s, "document.undo", json!({}));
    let undone = call(&mut s, "sketch.info", json!({}));
    assert_eq!(undone["entities"], before["entities"]);
    // An unknown tool is a protocol error, not a tool error.
    let r = s
        .handle(&json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": "sketch_frobnicate", "arguments": {}}}))
        .unwrap();
    assert_eq!(r["error"]["code"], -32602);
}

/// The clipboard (`edit_copy`, `edit_cut`, `edit_paste`, `edit_clipboard`),
/// projected geometry (`sketch_project`, `sketch_break_link`) and the two
/// ways to break an offset link (`sketch_delete`, plain and with `free`,
/// then `sketch_set_dimension` with `driven: false`) through MCP tool calls
/// only: every call is checked against its schema, every result is read,
/// every refusal is a tool error with the API's message that leaves the
/// document, the undo steps and the redo steps as they were, and
/// `document_undo` / `document_redo` restore each edit exactly. The model
/// survives a save and reopen.
#[test]
fn clipboard_projection_and_offset_links_work_through_mcp() {
    use std::cell::RefCell;

    /// What undo and redo must restore of the working sketch.
    fn state(s: &mut McpServer, sketch: u64) -> Value {
        let i = call(s, "sketch.info", json!({"sketch": sketch}));
        json!({
            "entities": i["entities"],
            "constraints": i["constraints"],
            "projections": i["projections"],
            "expressions": i["dimension_expressions"],
        })
    }
    fn entity(st: &Value, id: u64) -> Option<&Value> {
        st["entities"].as_array()?.iter().find(|e| e["id"] == id)
    }
    fn len(st: &Value, id: u64) -> f64 {
        let e = entity(st, id).unwrap_or_else(|| panic!("entity {id} in {st}"));
        let (a, b) = (&e["from"], &e["to"]);
        (a[0].as_f64().unwrap() - b[0].as_f64().unwrap())
            .hypot(a[1].as_f64().unwrap() - b[1].as_f64().unwrap())
    }
    fn count(st: &Value, key: &str) -> usize {
        st[key].as_array().map_or(0, Vec::len)
    }
    fn constraint(st: &Value, id: u64) -> Option<&Value> {
        st["constraints"].as_array()?.iter().find(|c| c["id"] == id)
    }

    let mut s = server();
    let list = tools(&mut s);
    let problems = RefCell::new(Vec::<String>::new());
    let fail = |m: String| problems.borrow_mut().push(m);
    // Each call is checked against its schema first, then run.
    let go = |s: &mut McpServer, name: &str, args: Value| -> Value {
        problems
            .borrow_mut()
            .extend(schema_problems(&list, name, &args));
        call(s, name, args)
    };
    // A call that must come back as a tool error with a message that says
    // `needle`, and change nothing: not the sketch, not whether there is
    // something to undo or to redo.
    let refused = |s: &mut McpServer, sketch: u64, name: &str, args: Value, needle: &str| {
        problems
            .borrow_mut()
            .extend(schema_problems(&list, name, &args));
        let doc = call(s, "document.info", json!({}));
        let before = state(s, sketch);
        let r = raw(s, name, args.clone());
        let text = r["result"]["content"][0]["text"].as_str().unwrap_or("");
        if r["result"]["isError"] != true {
            fail(format!("{name} {args}: not a tool error: {r}"));
        }
        if text.trim().is_empty() || !text.contains(needle) {
            fail(format!(
                "{name} {args}: the message '{text}' does not say '{needle}'"
            ));
        }
        let after_doc = call(s, "document.info", json!({}));
        if after_doc["can_undo"] != doc["can_undo"] || after_doc["can_redo"] != doc["can_redo"] {
            fail(format!(
                "{name} {args}: undo/redo availability changed: {} {} -> {} {}",
                doc["can_undo"], doc["can_redo"], after_doc["can_undo"], after_doc["can_redo"]
            ));
        }
        if state(s, sketch) != before {
            fail(format!("{name} {args}: the sketch changed"));
        }
    };
    // `document_undo` gives back `before`, `document_redo` gives back `after`.
    let exact = |s: &mut McpServer, sketch: u64, label: &str, before: &Value, after: &Value| {
        call(s, "document.undo", json!({}));
        if state(s, sketch) != *before {
            fail(format!("{label}: undo did not restore the sketch"));
        }
        if call(s, "document.info", json!({}))["can_redo"] != true {
            fail(format!("{label}: nothing to redo after the undo"));
        }
        call(s, "document.redo", json!({}));
        if state(s, sketch) != *after {
            fail(format!("{label}: redo did not bring the edit back"));
        }
        if call(s, "document.info", json!({}))["can_redo"] != false {
            fail(format!("{label}: redo steps left after the redo"));
        }
    };

    // ---- the model: a plate from a dimensioned sketch, and a working sketch ----
    go(
        &mut s,
        "parameter.set",
        json!({"name": "W", "expression": "60 mm"}),
    );
    go(
        &mut s,
        "parameter.set",
        json!({"name": "T", "expression": "4 mm"}),
    );
    let base = go(
        &mut s,
        "sketch.create",
        json!({"plane": "XY", "name": "Base"}),
    )["sketch"]
        .as_u64()
        .unwrap();
    let rect = ids(&go(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [60, 40]}),
    ));
    go(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [rect[0]], "value": "W"}),
    );
    go(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [rect[1]], "value": 40}),
    );
    go(&mut s, "sketch.finish", json!({}));
    let plate = go(
        &mut s,
        "model.extrude",
        json!({"sketch": base, "distance": 10}),
    );
    let body = plate["feature"]["created"][0].as_str().unwrap().to_string();
    let work = go(
        &mut s,
        "sketch.create",
        json!({"plane": "XY", "name": "Work"}),
    )["sketch"]
        .as_u64()
        .unwrap();
    let hole = ids(&go(
        &mut s,
        "sketch.circle",
        json!({"center": [-70, 30], "radius": 2.5}),
    ))[0];
    go(
        &mut s,
        "sketch.constrain",
        json!({"kind": "diameter", "entities": [hole], "value": 5}),
    );
    let lines = ids(&go(
        &mut s,
        "sketch.polyline",
        json!({"points": [[100, 100], [130, 100], [130, 120], [100, 120]], "closed": true}),
    ));
    assert_eq!(lines.len(), 4);
    let constraints_before = count(&state(&mut s, work), "constraints");
    for (kind, l) in [
        ("horizontal", lines[0]),
        ("vertical", lines[1]),
        ("horizontal", lines[2]),
        ("vertical", lines[3]),
    ] {
        go(
            &mut s,
            "sketch.constrain",
            json!({"kind": kind, "entities": [l]}),
        );
    }
    go(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [lines[0]], "value": "W/2"}),
    );
    go(
        &mut s,
        "sketch.constrain",
        json!({"kind": "length", "entities": [lines[1]], "value": 20}),
    );
    let on_polyline = count(&state(&mut s, work), "constraints") - constraints_before;
    assert!(on_polyline >= 6, "{on_polyline}");

    // ---- edit_clipboard of an empty clipboard, edit_copy ----
    let empty = go(&mut s, "edit.clipboard", json!({}));
    if empty["empty"] != true {
        fail(format!("a new clipboard is empty: {empty}"));
    }
    let start = state(&mut s, work);
    let copy = go(&mut s, "edit.copy", json!({"entities": lines}));
    let c = &copy["clipboard"];
    if copy["copied"] != 4
        || c["lines"] != 4
        || c["constraints"] != on_polyline
        || c["dimensions"] != 2
        || c["expressions"] != 1
        || c["cut"] != false
        || c["source"]["sketch"] != work
    {
        fail(format!("edit_copy: {copy}"));
    }
    if state(&mut s, work) != start {
        fail("edit_copy changed the sketch".into());
    }
    if go(&mut s, "edit.clipboard", json!({})) != *c {
        fail("edit_clipboard differs from the summary edit_copy returned".into());
    }
    let with_clip = go(&mut s, "edit.clipboard", json!({"json": true}));
    let clip = with_clip["clip"].clone();
    if clip["format"] != "deuteriumcad.sketch-clip" || clip["version"] != 1 {
        fail(format!("the clip: {with_clip}"));
    }
    refused(
        &mut s,
        work,
        "edit.copy",
        json!({"entities": [999_999]}),
        "999999",
    );
    refused(&mut s, work, "edit.copy", json!({}), "none selected");

    // ---- edit_paste: with offset, with undo and redo waiting, with at, with a clip ----
    let before = state(&mut s, work);
    let pasted = go(&mut s, "edit.paste", json!({"offset": [0, 30]}));
    let after = state(&mut s, work);
    let new = ids(&pasted);
    if pasted["pasted"] != 4
        || new.len() != 4
        || count(&after, "entities")
            != count(&before, "entities") + pasted["mapping"].as_array().unwrap().len()
        || count(&after, "constraints") != count(&before, "constraints") + on_polyline
        || new.iter().any(|n| lines.contains(n))
    {
        fail(format!("edit_paste with offset: {pasted}"));
    }
    if (len(&after, new[0]) - 30.0).abs() > 1e-6 {
        fail("the pasted horizontal line is 30 long (W/2)".into());
    }
    // Refused pastes change nothing and do not disturb the undo steps.
    let bad_clip = json!({"format": "something else"});
    let tweaked = |v: Value| {
        let mut c = clip.clone();
        c["version"] = v;
        c
    };
    for (args, needle) in [
        (json!({"offset": [1e300, 0]}), "check the distances"),
        (json!({"offset": [1]}), "must be [x, y]"),
        (json!({"at": [5, 5], "offset": [1, 1]}), "not both"),
        (json!({"clip": bad_clip.clone()}), "not a clip"),
        (json!({"clip": tweaked(json!(99))}), "version"),
        (json!({"offset": [0, 0], "sketch": 999_999}), "999999"),
    ] {
        refused(&mut s, work, "edit.paste", args, needle);
    }
    call(&mut s, "document.undo", json!({}));
    if state(&mut s, work) != before {
        fail("undo of the paste".into());
    }
    // ... also with a redo step waiting.
    for (args, needle) in [
        (json!({"offset": [1e300, 0]}), "check the distances"),
        (json!({"clip": bad_clip.clone()}), "not a clip"),
    ] {
        refused(&mut s, work, "edit.paste", args, needle);
    }
    call(&mut s, "document.redo", json!({}));
    if state(&mut s, work) != after {
        fail("redo of the paste after the refusals".into());
    }
    exact(&mut s, work, "edit_paste", &before, &after);

    let before = state(&mut s, work);
    let at = go(&mut s, "edit.paste", json!({"at": [200, 200]}));
    let after = state(&mut s, work);
    if at["pasted"] != 4 || at["offset"] != json!([85.0, 90.0]) {
        fail(format!("edit_paste with at: {at}"));
    }
    exact(&mut s, work, "edit_paste at", &before, &after);

    let before = state(&mut s, work);
    let from_clip = go(
        &mut s,
        "edit.paste",
        json!({"clip": clip, "offset": [0, 60]}),
    );
    let after = state(&mut s, work);
    if from_clip["pasted"] != 4 {
        fail(format!("edit_paste of a clip: {from_clip}"));
    }
    exact(&mut s, work, "edit_paste clip", &before, &after);

    // ---- edit_cut: the pasted copy goes, undo brings it back, paste puts it back ----
    let cut_ids = ids(&from_clip);
    let before = state(&mut s, work);
    let cut = go(&mut s, "edit.cut", json!({"entities": cut_ids}));
    let after = state(&mut s, work);
    if cut["cut"] != 4
        || cut["clipboard"]["cut"] != true
        || cut_ids.iter().any(|c| entity(&after, *c).is_some())
        || count(&after, "constraints") != count(&before, "constraints") - on_polyline
    {
        fail(format!("edit_cut: {cut}"));
    }
    exact(&mut s, work, "edit_cut", &before, &after);
    // Refused cuts: tool errors with the API's message, nothing to redo.
    refused(
        &mut s,
        work,
        "edit.cut",
        json!({"entities": [999_999]}),
        "999999",
    );
    refused(&mut s, work, "edit.cut", json!({}), "none selected");
    // What was cut can be pasted back where it was.
    let before = state(&mut s, work);
    call(&mut s, "document.undo", json!({}));
    call(&mut s, "document.redo", json!({}));
    let back = go(&mut s, "edit.paste", json!({}));
    if back["pasted"] != 4
        || count(&state(&mut s, work), "entities") != count(&before, "entities") + 8
    {
        fail(format!("edit_paste after edit_cut: {back}"));
    }

    // ---- sketch_project and sketch_break_link ----
    let edges = go(&mut s, "body.edges", json!({"body": body}));
    let mut horizontal: Vec<(f64, String)> = Vec::new();
    for e in edges["edges"].as_array().unwrap() {
        let z = |p: &Value| p[2].as_f64().unwrap().abs() < 1e-6;
        let dy = (e["start"][1].as_f64().unwrap() - e["end"][1].as_f64().unwrap()).abs();
        if z(&e["start"]) && z(&e["end"]) && dy < 1e-6 {
            horizontal.push((
                e["mid"][1].as_f64().unwrap(),
                format!("{body}/{}", e["name"].as_str().unwrap()),
            ));
        }
    }
    horizontal.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(horizontal.len(), 2, "{edges}");
    let (front, back_edge) = (horizontal[0].1.clone(), horizontal[1].1.clone());
    let before = state(&mut s, work);
    let proj = go(
        &mut s,
        "sketch.project",
        json!({"edges": [front, back_edge]}),
    );
    let after = state(&mut s, work);
    let (ea, eb) = (ids(&proj)[0], ids(&proj)[1]);
    if ids(&proj).len() != 2
        || count(&after, "projections") != 2
        || entity(&after, ea).is_none_or(|e| e["reference"] != true)
        || (len(&after, ea) - 60.0).abs() > 1e-6
    {
        fail(format!("sketch_project: {proj}"));
    }
    exact(&mut s, work, "sketch_project", &before, &after);
    // The model changes: both projections follow while they are linked.
    go(
        &mut s,
        "parameter.set",
        json!({"name": "W", "expression": "70 mm"}),
    );
    let linked = state(&mut s, work);
    if (len(&linked, ea) - 70.0).abs() > 1e-6 || (len(&linked, eb) - 70.0).abs() > 1e-6 {
        fail("the projections do not follow W".into());
    }
    // Refusals first: an ordinary entity, an unknown one, nothing named.
    let ordinary = lines[0];
    let none = "none of the entities is projected geometry";
    refused(
        &mut s,
        work,
        "sketch.break_link",
        json!({"entities": [ordinary]}),
        none,
    );
    refused(
        &mut s,
        work,
        "sketch.break_link",
        json!({"entities": [999_999]}),
        none,
    );
    // The pasted geometry is still the selection: ordinary, so refused too.
    refused(&mut s, work, "sketch.break_link", json!({}), none);
    go(&mut s, "select.clear", json!({}));
    refused(
        &mut s,
        work,
        "sketch.break_link",
        json!({}),
        "give the projected 'entities'",
    );
    call(&mut s, "document.undo", json!({}));
    refused(
        &mut s,
        work,
        "sketch.break_link",
        json!({"entities": [ordinary]}),
        none,
    );
    call(&mut s, "document.redo", json!({}));
    if state(&mut s, work) != linked {
        fail("redo of W = 70 after refused break_link calls".into());
    }
    let broke = go(&mut s, "sketch.break_link", json!({"entities": [ea]}));
    let unlinked = state(&mut s, work);
    if ids(&broke) != [ea]
        || entity(&unlinked, ea).is_none_or(|e| e["reference"] != false)
        || entity(&unlinked, eb).is_none_or(|e| e["reference"] != true)
        || count(&unlinked, "projections") != 1
        || (len(&unlinked, ea) - 70.0).abs() > 1e-6
    {
        fail(format!("sketch_break_link: {broke}"));
    }
    exact(&mut s, work, "sketch_break_link", &linked, &unlinked);
    refused(
        &mut s,
        work,
        "sketch.break_link",
        json!({"entities": [ea]}),
        none,
    );
    // It stays put when the model changes; the linked one follows.
    go(
        &mut s,
        "parameter.set",
        json!({"name": "W", "expression": "80 mm"}),
    );
    let later = state(&mut s, work);
    if (len(&later, ea) - 70.0).abs() > 1e-6 || (len(&later, eb) - 80.0).abs() > 1e-6 {
        fail(format!(
            "after W = 80 the unlinked edge is {} long (70) and the linked one {} (80)",
            len(&later, ea),
            len(&later, eb)
        ));
    }

    // ---- the offset link ----
    let sq = ids(&go(
        &mut s,
        "sketch.polyline",
        json!({"points": [[200, 100], [220, 100], [220, 120], [200, 120]], "closed": true}),
    ));
    let before = state(&mut s, work);
    let off = go(
        &mut s,
        "sketch.offset",
        json!({"entities": [sq[0]], "distance": "T/2"}),
    );
    let offset_state = state(&mut s, work);
    let dim = off["distance_constraints"][0].as_u64().unwrap();
    let offset_constraint = |st: &Value| constraint(st, dim).cloned();
    if off["associative"] != true
        || offset_constraint(&offset_state)
            .is_none_or(|c| c["kind"] != "Offset" || c["driven"] != false)
    {
        fail(format!("sketch_offset: {off}"));
    }
    exact(&mut s, work, "sketch_offset", &before, &offset_state);
    // Delete the dimension only: the offset stays, its dimension is driven.
    let other_dimension = offset_state["constraints"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"].is_string() && c["kind"] != "Offset")
        .map(|c| c["id"].as_u64().unwrap())
        .unwrap();
    refused(
        &mut s,
        work,
        "sketch.delete",
        json!({"free": [other_dimension]}),
        "is not an offset",
    );
    refused(
        &mut s,
        work,
        "sketch.delete",
        json!({"free": [999_999]}),
        "999999",
    );
    go(&mut s, "sketch.delete", json!({"free": [dim]}));
    let freed = state(&mut s, work);
    if offset_constraint(&freed).is_none_or(|c| c["kind"] != "Offset" || c["driven"] != true)
        || freed["entities"] != offset_state["entities"]
    {
        fail("sketch_delete with free: the offset stays, its dimension is driven".into());
    }
    exact(&mut s, work, "sketch_delete free", &offset_state, &freed);
    refused(
        &mut s,
        work,
        "sketch.set_dimension",
        json!({"constraint": dim, "value": 3}),
        "driven",
    );
    // Put the dimension back.
    go(
        &mut s,
        "sketch.set_dimension",
        json!({"constraint": dim, "driven": false}),
    );
    let driving = state(&mut s, work);
    if offset_constraint(&driving).is_none_or(|c| c["driven"] != false || c["value"] != 2.0) {
        fail(format!(
            "sketch_set_dimension driven false: {:?}",
            offset_constraint(&driving)
        ));
    }
    exact(
        &mut s,
        work,
        "sketch_set_dimension driven false",
        &freed,
        &driving,
    );
    // Delete the Offset constraint itself: the curves stay, the link is gone.
    go(&mut s, "sketch.delete", json!({"constraints": [dim]}));
    let unlinked_offset = state(&mut s, work);
    if constraint(&unlinked_offset, dim).is_some()
        || unlinked_offset["constraints"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["kind"] == "Offset")
        || unlinked_offset["entities"] != driving["entities"]
    {
        fail("sketch_delete of the Offset constraint: the curves stay, no Offset is left".into());
    }
    exact(
        &mut s,
        work,
        "sketch_delete constraint",
        &driving,
        &unlinked_offset,
    );

    // ---- save and reopen through MCP ----
    let last = state(&mut s, work);
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let path = dir.join("audit_sketch_clipboard_links.cadt");
    call(
        &mut s,
        "document.save",
        json!({"path": path.display().to_string()}),
    );
    call(
        &mut s,
        "document.open",
        json!({"path": path.display().to_string()}),
    );
    let reopened = state(&mut s, work);
    let _ = std::fs::remove_file(&path);
    if reopened["constraints"] != last["constraints"]
        || reopened["projections"] != last["projections"]
        || reopened["entities"].as_array().map(Vec::len)
            != last["entities"].as_array().map(Vec::len)
        || entity(&reopened, ea).is_none_or(|e| e["reference"] != false)
        || entity(&reopened, eb).is_none_or(|e| e["reference"] != true)
    {
        fail("the reopened sketch differs".into());
    }
    let doc = call(&mut s, "document.info", json!({}));
    if doc["problems"]
        .as_array()
        .is_none_or(|p| p.iter().any(|x| x["status"] == "error"))
    {
        fail(format!(
            "document problems after the reopen: {}",
            doc["problems"]
        ));
    }
    let problems = problems.into_inner();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

//! Model-mode selection and Delete through MCP
//! (`docs/behaviour/solid-modify-construct.md` 7.4-7.9): the group
//! selection tools, the selection modes, an extrude of a face and Delete by
//! context run on a headless server as an agent would call them, and a
//! refusal is a tool error that changes nothing.

use cad_mcp::{McpServer, call_tool};
use serde_json::{Value, json};

const TOOLS: &[&str] = &[
    "select_set",
    "select_get",
    "select_chain",
    "select_loop",
    "select_tangent_faces",
    "select_feature_faces",
    "select_body_faces",
    "edit_delete",
    "surface_delete_face",
];

fn call(s: &mut McpServer, name: &str, args: Value) -> Value {
    call_tool(s, name, args.clone()).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

fn raw(s: &mut McpServer, name: &str, args: Value) -> Value {
    s.handle(&json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
        "params": {"name": name, "arguments": args}}))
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

/// The planar face of `body` facing `n` at height `h` along it.
fn face_facing(s: &mut McpServer, body: &str, n: [f64; 3], h: f64) -> String {
    let v = call(s, "body_faces", json!({"body": body}));
    let f = v["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| {
            let dot: f64 = (0..3)
                .map(|i| f["normal"][i].as_f64().unwrap() * n[i])
                .sum();
            let at: f64 = (0..3).map(|i| f["point"][i].as_f64().unwrap() * n[i]).sum();
            dot > 0.999 && (at - h).abs() < 1e-6
        })
        .unwrap();
    format!("{body}/{}", f["name"].as_str().unwrap())
}

fn block(s: &mut McpServer) -> String {
    let r = call(
        s,
        "model_box",
        json!({"corner": [0, 0, 0], "size": [20, 20, 10]}),
    );
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

#[test]
fn the_selection_tools_are_listed_with_their_modes() {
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
        let schema = &t["inputSchema"];
        assert_eq!(schema["type"], "object", "{name}");
        for (k, p) in schema["properties"].as_object().unwrap() {
            assert!(
                !p["description"].as_str().unwrap_or("").is_empty(),
                "{name}.{k}"
            );
        }
    }
    let props = |n: &str| {
        tools.iter().find(|t| t["name"] == n).unwrap()["inputSchema"]["properties"].clone()
    };
    for n in [
        "select_set",
        "select_chain",
        "select_loop",
        "select_body_faces",
    ] {
        assert!(props(n).get("mode").is_some(), "{n} takes a mode");
    }
    assert!(props("edit_delete").get("surface").is_some());
    assert!(props("edit_delete").get("dependents").is_some());
    assert!(props("model_extrude").get("faces").is_some());
    assert!(props("model_fillet").get("tangent_chain").is_some());
}

#[test]
fn chains_faces_and_delete_through_mcp() {
    let mut s = McpServer::headless();
    let b = block(&mut s);
    let corner = edge_at(&mut s, &b, [20.0, 20.0, 5.0]);
    call(
        &mut s,
        "model_fillet",
        json!({"edges": [corner], "radius": 3, "tangent_chain": false}),
    );
    // The tangent chain of a top edge next to the round: three edges.
    let top_edge = edge_at(&mut s, &b, [8.5, 20.0, 10.0]);
    let v = call(&mut s, "select_chain", json!({"edges": [top_edge]}));
    assert_eq!(v["edges"].as_array().unwrap().len(), 3, "{v}");
    // The loop of the top face: five edges, added to the selection.
    let top = face_facing(&mut s, &b, [0.0, 0.0, 1.0], 10.0);
    let square = edge_at(&mut s, &b, [10.0, 0.0, 10.0]);
    let v = call(
        &mut s,
        "select_loop",
        json!({"edge": square, "face": top, "mode": "add"}),
    );
    assert_eq!(v["edges"].as_array().unwrap().len(), 5, "{v}");
    assert_eq!(v["summary"], "5 edges");
    // Only edges: Delete is refused, as a tool error, and nothing changes.
    let n = call(&mut s, "feature_list", json!({}))["features"]
        .as_array()
        .unwrap()
        .len();
    let r = raw(&mut s, "edit_delete", json!({}));
    assert_eq!(r["result"]["isError"], true, "{r}");
    // A solid's face: refused on the SOLID tab, deleted on the SURFACE tab.
    call(&mut s, "select_set", json!({"faces": [top]}));
    let r = raw(&mut s, "edit_delete", json!({}));
    assert_eq!(r["result"]["isError"], true, "{r}");
    let m = call(&mut s, "feature_list", json!({}))["features"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(n, m);
    call(&mut s, "edit_delete", json!({"surface": true}));
    let info = call(&mut s, "body_info", json!({"body": b}));
    assert_eq!(info["body_type"], "surface", "{info}");
    assert_eq!(info["faces"], 6, "seven faces less the top");
    // Undo, then extrude the top face: the block grows by area x 2.
    call(&mut s, "document_undo", json!({}));
    let before = call(&mut s, "body_info", json!({"body": b}))["volume"]
        .as_f64()
        .unwrap();
    let top = face_facing(&mut s, &b, [0.0, 0.0, 1.0], 10.0);
    call(
        &mut s,
        "model_extrude",
        json!({"faces": [top], "distance": 2}),
    );
    let after = call(&mut s, "body_info", json!({"body": b}))["volume"]
        .as_f64()
        .unwrap();
    let area = 400.0 - (1.0 - std::f64::consts::PI / 4.0) * 9.0;
    assert!(
        ((after - before) - area * 2.0).abs() < 0.05 * area,
        "{before} -> {after}"
    );
}

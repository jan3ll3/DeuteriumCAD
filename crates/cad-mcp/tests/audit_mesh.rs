//! The MESH tab's tools through the MCP server (headless): each is listed
//! with a schema that matches the registry, runs on an imported mesh, and
//! is refused with a message (`isError`) for bad settings, as an agent
//! would meet them (`docs/audits/audit-mesh.md`).

use cad_mcp::{McpServer, call_tool};
use serde_json::{Value, json};
use std::f32::consts::PI;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The commands of the MESH tab that exist.
const AREA: &[&str] = &[
    "mesh.convert",
    "mesh.face_groups",
    "mesh.reduce",
    "mesh.remesh",
    "mesh.smooth",
    "mesh.info",
    "inspect.deviation",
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

/// A closed UV sphere (radius 10 mm, `2 slices (stacks - 1)` triangles) as a
/// binary STL file of its own.
fn sphere_stl(stacks: u32, slices: u32) -> std::path::PathBuf {
    let p = |i: u32, j: u32| -> [f32; 3] {
        // The poles are single points (sin of f32 pi is not quite zero).
        if i == 0 || i == stacks {
            return [0.0, 0.0, if i == 0 { 10.0 } else { -10.0 }];
        }
        let th = PI * i as f32 / stacks as f32;
        let ph = 2.0 * PI * (j % slices) as f32 / slices as f32;
        [
            10.0 * th.sin() * ph.cos(),
            10.0 * th.sin() * ph.sin(),
            10.0 * th.cos(),
        ]
    };
    let mut triangles = Vec::new();
    for i in 0..stacks {
        for j in 0..slices {
            let (a, b, c, d) = (p(i, j), p(i, j + 1), p(i + 1, j), p(i + 1, j + 1));
            if i > 0 {
                triangles.push([a, c, b]);
            }
            if i + 1 < stacks {
                triangles.push([b, c, d]);
            }
        }
    }
    let mut bytes = vec![0u8; 80];
    bytes.extend_from_slice(&(triangles.len() as u32).to_le_bytes());
    for t in &triangles {
        bytes.extend_from_slice(&[0u8; 12]);
        for v in t {
            for x in v {
                bytes.extend_from_slice(&x.to_le_bytes());
            }
        }
        bytes.extend_from_slice(&[0u8; 2]);
    }
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let k = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("deuteriumcad-mcp-mesh-{}-{k}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sphere.stl");
    std::fs::write(&path, bytes).unwrap();
    path
}

/// Imports a sphere of 528 triangles and answers with its body.
fn import_sphere(s: &mut McpServer) -> String {
    let path = sphere_stl(12, 24);
    let r = call(s, "io_import", json!({"path": path.to_str().unwrap()}));
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

#[test]
fn every_mesh_command_is_a_tool_that_matches_the_registry() {
    let mut s = McpServer::headless();
    let tools = tool_list(&mut s);
    for name in AREA {
        let tool = name.replace('.', "_");
        let t = tools
            .iter()
            .find(|t| t["name"] == tool)
            .unwrap_or_else(|| panic!("{name} is not an MCP tool"));
        let spec = cad_api::find_command(name).unwrap();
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
}

#[test]
fn an_agent_can_reduce_smooth_remesh_and_convert_a_mesh() {
    let mut s = McpServer::headless();
    let body = import_sphere(&mut s);
    let i = call(&mut s, "mesh_info", json!({"body": body}));
    assert_eq!(i["triangles"], 528, "{i}");
    assert_eq!(i["closed"], true);
    assert_eq!(i["pieces"], 1);
    // Reduce, Smooth and Remesh keep the body and change its triangles.
    let r = call(&mut s, "mesh_reduce", json!({"body": body, "faces": 300}));
    let n = r["triangles"].as_u64().unwrap();
    assert!((200..=300).contains(&n), "{r}");
    assert_eq!(r["feature"]["modified"][0], body.as_str());
    let r = call(&mut s, "mesh_smooth", json!({"body": body}));
    assert_eq!(r["triangles"], n, "{r}");
    let r = call(&mut s, "mesh_remesh", json!({"body": body, "density": 1}));
    assert!(r["triangles"].as_u64().unwrap() > 2 * n, "{r}");
    assert_eq!(
        call(&mut s, "mesh_info", json!({"body": body}))["closed"],
        true
    );
    // Face groups, a conversion that reports its deviation, and the
    // Deviation analysis of it against the mesh.
    let g = call(
        &mut s,
        "mesh_face_groups",
        json!({"body": body, "angle": 30}),
    );
    assert!(g["groups"].as_u64().unwrap() >= 1, "{g}");
    let c = call(
        &mut s,
        "mesh_convert",
        json!({"body": body, "method": "faceted"}),
    );
    let solid = c["feature"]["created"][0].as_str().unwrap().to_string();
    assert_eq!(c["feature"]["metrics"]["deviation_max"], 0.0, "{c}");
    let d = call(&mut s, "inspect_deviation", json!({"bodies": [solid]}));
    assert_eq!(d["reference"], body.as_str(), "{d}");
    assert!(
        d["bodies_from_reference"]["max"].as_f64().unwrap() < 1e-6,
        "{d}"
    );
    assert_eq!(d["bodies_from_reference"]["within"], 1.0);
    // Each command is one undo step: the deviation, the conversion, the
    // face groups and the remesh go in four, which leaves the smoothed mesh.
    for _ in 0..4 {
        call(&mut s, "document_undo", json!({}));
    }
    let after = call(&mut s, "mesh_info", json!({"body": body}));
    assert_eq!(after["triangles"], n, "{after}");
}

#[test]
fn bad_mesh_settings_come_back_as_messages() {
    let mut s = McpServer::headless();
    let body = import_sphere(&mut s);
    let solid = call(
        &mut s,
        "model_box",
        json!({"corner": [30, 0, 0], "size": [5, 5, 5]}),
    )["feature"]["created"][0]
        .as_str()
        .unwrap()
        .to_string();
    for (tool, args, needle) in [
        ("mesh_reduce", json!({"body": body, "faces": 0}), "faces"),
        (
            "mesh_reduce",
            json!({"body": body, "proportion": 0}),
            "proportion",
        ),
        (
            "mesh_remesh",
            json!({"body": body, "density": 3}),
            "density",
        ),
        ("mesh_remesh", json!({"body": body, "length": -1}), "length"),
        (
            "mesh_smooth",
            json!({"body": body, "smoothness": 2}),
            "smoothness",
        ),
        (
            "mesh_convert",
            json!({"body": body, "method": "bogus"}),
            "unknown method",
        ),
        (
            "mesh_face_groups",
            json!({"body": body, "angle": 0}),
            "angle",
        ),
        ("mesh_reduce", json!({"body": solid}), "not a mesh body"),
        ("mesh_info", json!({"body": "9:9"}), "does not exist"),
        ("mesh_reduce", json!({}), "body"),
        ("inspect_deviation", json!({"tolerance": 0}), "tolerance"),
    ] {
        let resp = s
            .handle(&json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {"name": tool, "arguments": args}}))
            .unwrap();
        assert_eq!(resp["result"]["isError"], true, "{tool} {args}: {resp}");
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(needle), "{tool} {args}: {text}");
    }
    // Nothing was added by the refused calls.
    let list = call(&mut s, "feature_list", json!({}));
    let features = list["features"].as_array().unwrap();
    assert_eq!(features.len(), 2, "the import and the box: {list}");
}

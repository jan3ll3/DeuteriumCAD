//! Audit of SOLID > MODIFY through MCP (`docs/audits/audit-solid-modify.md`):
//! every command of the area is a tool with a schema that accepts the
//! arguments agents pass, answers like `cad_api::execute` does, and maps
//! refusals to `isError` results with the command's own message.

use cad_api::Session;
use cad_mcp::{McpServer, call_tool};
use serde_json::{Value, json};

/// The commands of SOLID > MODIFY (and the patterns and mirror of CREATE
/// it shares the audit with).
const AREA: &[&str] = &[
    "model.press_pull",
    "model.fillet",
    "model.chamfer",
    "model.shell",
    "model.draft",
    "model.scale",
    "model.combine",
    "model.offset_face",
    "model.replace_face",
    "model.split_face",
    "model.split_body",
    "model.silhouette_split",
    "model.move",
    "model.align",
    "body.delete",
    "model.deform",
    "model.lattice",
    "model.lattice_move",
    "model.pattern_linear",
    "model.pattern_circular",
    "model.pattern_path",
    "model.pattern_variable",
    "model.mirror",
    "material.list",
    "material.assign",
    "material.appearance",
    "material.define",
    "config.create",
    "config.list",
    "config.activate",
    "config.set",
    "config.suppress",
    "config.delete",
    "config.table",
    "config.import",
    "config.export",
    "app.parameters",
    "document.regenerate",
];

fn tools(server: &mut McpServer) -> Vec<Value> {
    let r = server
        .handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .unwrap();
    r["result"]["tools"].as_array().unwrap().clone()
}

/// Does `v` have one of the JSON types the schema `s` allows?
fn type_ok(s: &Value, v: &Value) -> bool {
    let allowed: Vec<&str> = match &s["type"] {
        Value::String(t) => vec![t.as_str()],
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        // No type: anything goes.
        _ => return true,
    };
    allowed.iter().any(|t| match *t {
        "string" => v.is_string(),
        "number" => v.is_number(),
        "integer" => v.is_u64() || v.is_i64(),
        "boolean" => v.is_boolean(),
        "array" => v.as_array().is_some_and(|a| {
            a.iter()
                .all(|x| s.get("items").is_none_or(|it| type_ok(it, x)))
        }),
        "object" => v.is_object(),
        "null" => v.is_null(),
        _ => false,
    })
}

/// The arguments must fit the tool's input schema: every required key is
/// there and every key given has an allowed type.
fn check_args(tools: &[Value], tool: &str, args: &Value) -> Result<(), String> {
    let t = tools
        .iter()
        .find(|t| t["name"] == tool)
        .ok_or_else(|| format!("no tool {tool}"))?;
    let schema = &t["inputSchema"];
    for r in schema["required"].as_array().unwrap() {
        let k = r.as_str().unwrap();
        if args.get(k).is_none() {
            return Err(format!("{tool}: required '{k}' missing in {args}"));
        }
    }
    for (k, v) in args.as_object().unwrap() {
        let Some(p) = schema["properties"].get(k) else {
            return Err(format!("{tool}: '{k}' is not in the schema"));
        };
        if !type_ok(p, v) {
            return Err(format!(
                "{tool}: '{k}' = {v} does not fit the schema type {}",
                p["type"]
            ));
        }
    }
    Ok(())
}

/// Runs the area's commands on a bracket through `call` and records what
/// each answered (feature name and status, the bodies' volumes, or the
/// error).
fn scenario(call: &mut dyn FnMut(&str, Value) -> Result<Value, String>) -> Vec<String> {
    let mut log = Vec::new();
    let ok = |call: &mut dyn FnMut(&str, Value) -> Result<Value, String>,
              log: &mut Vec<String>,
              name: &str,
              args: Value|
     -> Value {
        match call(name, args.clone()) {
            Ok(v) => {
                log.push(format!(
                    "{name}: {} {}",
                    v["feature"]["name"], v["feature"]["status"]
                ));
                v
            }
            Err(e) => panic!("{name} {args}: {e}"),
        }
    };
    let created = |v: &Value| v["feature"]["created"][0].as_str().unwrap().to_string();
    ok(
        call,
        &mut log,
        "parameter.set",
        json!({"name": "t", "expression": "10 mm"}),
    );
    let b = created(&ok(
        call,
        &mut log,
        "model.box",
        json!({"corner": [0, 0, 0], "size": ["80", "50", "t"]}),
    ));
    let c1 = created(&ok(
        call,
        &mut log,
        "model.cylinder",
        json!({"base": [20, 25, 0], "radius": 8, "height": 25}),
    ));
    let c2 = created(&ok(
        call,
        &mut log,
        "model.cylinder",
        json!({"base": [60, 25, 0], "radius": 8, "height": 25}),
    ));
    ok(
        call,
        &mut log,
        "model.combine",
        json!({"target": b, "tools": [c1, c2], "operation": "join"}),
    );
    // References through body_faces and body_edges, as an agent finds them.
    let faces = call("body.faces", json!({"body": b})).unwrap();
    let face = |n: [f64; 3], z: f64| -> String {
        let f = faces["faces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| {
                let fn_: Vec<f64> = f["normal"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x.as_f64().unwrap())
                    .collect();
                let p = f["point"][2].as_f64().unwrap();
                f["planar"] == true
                    && (0..3).all(|i| (fn_[i] - n[i]).abs() < 1e-9)
                    && (p - z).abs() < 1e-6
            })
            .unwrap_or_else(|| panic!("no face {n:?} at z {z}: {faces}"));
        format!("{b}/{}", f["name"].as_str().unwrap())
    };
    let top = face([0.0, 0.0, 1.0], 10.0);
    let bottom = face([0.0, 0.0, -1.0], 0.0);
    // The plate's back wall (y = 50).
    let back = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["planar"] == true && (f["normal"][1].as_f64().unwrap() - 1.0).abs() < 1e-9)
        .map(|f| format!("{b}/{}", f["name"].as_str().unwrap()))
        .unwrap();
    let edges = call("body.edges", json!({"body": b})).unwrap();
    let corner = |x: f64, y: f64| -> String {
        let e = edges["edges"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| {
                e["curve"] == "line"
                    && (e["mid"][0].as_f64().unwrap() - x).abs() < 1e-6
                    && (e["mid"][1].as_f64().unwrap() - y).abs() < 1e-6
            })
            .unwrap();
        format!("{b}/{}", e["name"].as_str().unwrap())
    };
    let c00 = corner(0.0, 0.0);
    let c80 = corner(80.0, 0.0);
    let steps: Vec<(&str, Value)> = vec![
        (
            "model.press_pull",
            json!({"faces": [top], "distance": "1 mm"}),
        ),
        (
            "model.draft",
            json!({"faces": [back], "angle": "2 deg", "neutral": {"face": bottom}}),
        ),
        ("model.fillet", json!({"edges": [c00], "radius": "2 mm"})),
        (
            "model.chamfer",
            json!({"edges": [c80], "distance": 2, "type": "two_distances", "distance2": "3 mm"}),
        ),
        (
            "model.offset_face",
            json!({"faces": [bottom], "distance": "-1"}),
        ),
        (
            "model.split_face",
            json!({"faces": [top], "plane": "YZ", "offset": "40 mm"}),
        ),
    ];
    for (name, args) in steps {
        ok(call, &mut log, name, args);
    }
    let k = created(&ok(
        call,
        &mut log,
        "model.box",
        json!({"corner": [100, 0, 0], "size": [10, 10, 10]}),
    ));
    let kf = call("body.faces", json!({"body": k})).unwrap();
    let k_bottom = kf["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["normal"][2].as_f64().unwrap() < -0.99)
        .map(|f| format!("{k}/{}", f["name"].as_str().unwrap()))
        .unwrap();
    let plane = ok(
        call,
        &mut log,
        "model.plane_offset",
        json!({"base": "XY", "distance": "t + 1"}),
    )["feature"]["id"]
        .clone();
    let steps: Vec<(&str, Value)> = vec![
        (
            "model.align",
            json!({"from": {"face": k_bottom}, "to": plane, "flip": false}),
        ),
        ("model.scale", json!({"bodies": [k], "factor": "0.5"})),
        (
            "model.move",
            json!({"bodies": [k], "translation": [0, 20, 0], "angle": "45 deg"}),
        ),
        (
            "model.combine",
            json!({"target": b, "tools": [k], "operation": "cut", "keep_tools": true}),
        ),
        (
            "model.split_body",
            json!({"body": b, "plane": "YZ", "offset": 40}),
        ),
        ("model.mirror", json!({"bodies": [k], "plane": "XZ"})),
        (
            "model.pattern_linear",
            json!({"bodies": [k], "direction": [0, 0, 1], "spacing": "30 mm", "count": 3}),
        ),
        (
            "model.pattern_circular",
            json!({"bodies": [k], "axis_origin": [0, 0, 0], "axis": [0, 0, 1], "count": 4, "total_angle": "360 deg"}),
        ),
        (
            "model.deform",
            json!({"bodies": [k], "type": "twist", "angle": 30}),
        ),
        (
            "model.lattice",
            json!({"bodies": [k], "divisions": [1, 1, 1]}),
        ),
        (
            "model.pattern_variable",
            json!({"bodies": [k], "count": 2, "translation": ["0", "0", "i * 50"]}),
        ),
        (
            "material.assign",
            json!({"bodies": [b], "material": "aluminum_6061"}),
        ),
        (
            "material.appearance",
            json!({"bodies": [b], "appearance": "paint_red"}),
        ),
        ("config.create", json!({"name": "Thin"})),
        (
            "config.set",
            json!({"name": "Thin", "parameter": "t", "expression": "6 mm"}),
        ),
        ("config.activate", json!({"name": "Thin"})),
        ("document.regenerate", json!({"full": true})),
    ];
    for (name, args) in steps {
        ok(call, &mut log, name, args);
    }
    let lattice = call("feature.list", json!({}))
        .unwrap()
        .get("features")
        .and_then(Value::as_array)
        .and_then(|a| {
            a.iter()
                .find(|f| f["name"].as_str().unwrap_or("").starts_with("Lattice"))
                .map(|f| f["id"].clone())
        });
    if let Some(id) = lattice {
        ok(
            call,
            &mut log,
            "model.lattice_move",
            json!({"feature": id, "moves": [{"index": [1, 1, 1], "offset": [1, 1, 1]}]}),
        );
    }
    ok(call, &mut log, "body.delete", json!({"body": k}));
    // The bodies at the end.
    let info = call("document.info", json!({})).unwrap();
    for bd in info["bodies"].as_array().unwrap() {
        let id = bd["id"].as_str().unwrap().to_string();
        let v = call("body.info", json!({"body": id})).unwrap();
        assert_eq!(v["validation_issues"], json!([]), "{id}: {v}");
        log.push(format!(
            "{id}: volume {:.6} mass {}",
            v["volume"].as_f64().unwrap(),
            v["mass"]
        ));
    }
    // Refusals.
    for (name, args) in [
        ("model.fillet", json!({"radius": 1})),
        (
            "model.combine",
            json!({"target": b, "tools": [], "operation": "join"}),
        ),
        (
            "model.shell",
            json!({"thickness": 1, "faces": [top], "direction": "sideways"}),
        ),
        ("model.chamfer", json!({"edges": ["x"], "distance": 1})),
        (
            "material.assign",
            json!({"bodies": [b], "material": "unobtainium"}),
        ),
    ] {
        match call(name, args) {
            Ok(v) => panic!("{name} accepted: {v}"),
            Err(e) => log.push(format!("{name} refused: {e}")),
        }
    }
    log
}

/// The success paths the bracket scenario does not take, each on bodies
/// of its own with the analytic result asserted (through whichever
/// `call` runs it): Shell, Replace Face, Silhouette Split, Pattern on Path,
/// Combine intersect, Move with Create Copy, a material defined and
/// assigned, configurations through CSV and exported, and Compute All.
fn more_scenario(call: &mut dyn FnMut(&str, Value) -> Result<Value, String>) -> Vec<String> {
    let mut log = Vec::new();
    let mut ok = |call: &mut dyn FnMut(&str, Value) -> Result<Value, String>,
                  name: &str,
                  args: Value|
     -> Value {
        match call(name, args.clone()) {
            Ok(v) => {
                log.push(format!(
                    "{name}: {} {}",
                    v["feature"]["name"], v["feature"]["status"]
                ));
                v
            }
            Err(e) => panic!("{name} {args}: {e}"),
        }
    };
    let created = |v: &Value| v["feature"]["created"][0].as_str().unwrap().to_string();
    let volume = |call: &mut dyn FnMut(&str, Value) -> Result<Value, String>, b: &str| {
        let v = call("body.info", json!({"body": b})).unwrap();
        assert_eq!(v["validation_issues"], json!([]), "{b}: {v}");
        v["volume"].as_f64().unwrap()
    };
    let close = |got: f64, want: f64, rel: f64, what: &str| {
        assert!(
            (got - want).abs() <= rel * want.abs(),
            "{what}: {got} vs {want}"
        );
    };
    // A face of `b` whose outward normal is `n`, through body_faces.
    let face =
        |call: &mut dyn FnMut(&str, Value) -> Result<Value, String>, b: &str, n: [f64; 3]| {
            let faces = call("body.faces", json!({"body": b})).unwrap();
            let f = faces["faces"]
                .as_array()
                .unwrap()
                .iter()
                .find(|f| {
                    f["planar"] == true
                        && (0..3).all(|i| (f["normal"][i].as_f64().unwrap() - n[i]).abs() < 1e-9)
                })
                .unwrap_or_else(|| panic!("no face along {n:?}: {faces}"));
            format!("{b}/{}", f["name"].as_str().unwrap())
        };
    ok(
        call,
        "parameter.set",
        json!({"name": "w", "expression": "40 mm"}),
    );
    // Shell open at the top: 40 × 30 × 20 with 2 mm walls.
    let a = created(&ok(
        call,
        "model.box",
        json!({"corner": [0, 0, 0], "size": ["w", 30, 20]}),
    ));
    let top = face(call, &a, [0.0, 0.0, 1.0]);
    ok(
        call,
        "model.shell",
        json!({"faces": [top], "thickness": "2 mm"}),
    );
    close(
        volume(call, &a),
        24000.0 - 36.0 * 26.0 * 18.0,
        1e-6,
        "shell",
    );
    // Replace Face: a 10 mm cube's top onto a plane at z 15.
    let c = created(&ok(
        call,
        "model.box",
        json!({"corner": [100, 0, 0], "size": [10, 10, 10]}),
    ));
    let plane = ok(
        call,
        "model.plane_offset",
        json!({"base": "XY", "distance": "15 mm"}),
    )["feature"]["id"]
        .clone();
    let ctop = face(call, &c, [0.0, 0.0, 1.0]);
    ok(
        call,
        "model.replace_face",
        json!({"faces": [ctop], "target": plane}),
    );
    close(volume(call, &c), 1500.0, 1e-6, "replace face");
    // Silhouette Split of a sphere along its axis: split at the equator,
    // the same ball.
    let sp = created(&ok(
        call,
        "model.sphere",
        json!({"center": [200, 0, 0], "radius": 10}),
    ));
    let n0 = call("body.faces", json!({"body": sp})).unwrap()["faces"]
        .as_array()
        .unwrap()
        .len();
    ok(
        call,
        "model.silhouette_split",
        json!({"body": sp, "direction": "Z"}),
    );
    let n1 = call("body.faces", json!({"body": sp})).unwrap()["faces"]
        .as_array()
        .unwrap()
        .len();
    assert!(n1 > n0, "{n0} -> {n1} faces");
    // body.info measures the display tessellation (a ball within 1 %).
    close(
        volume(call, &sp),
        4.0 / 3.0 * std::f64::consts::PI * 1000.0,
        1e-2,
        "split sphere",
    );
    // Pattern on Path: a 4 mm cube three times along a 100 mm line.
    let p = created(&ok(
        call,
        "model.box",
        json!({"corner": [-2, 98, -2], "size": [4, 4, 4]}),
    ));
    let sk = ok(call, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    ok(
        call,
        "sketch.line",
        json!({"start": [0, 100], "end": [100, 100]}),
    );
    ok(call, "sketch.finish", json!({}));
    let r = ok(
        call,
        "model.pattern_path",
        json!({"bodies": [p], "path": sk, "count": 3}),
    );
    let copies = r["feature"]["created"].as_array().unwrap().clone();
    assert_eq!(copies.len(), 2, "{r}");
    for b in &copies {
        close(volume(call, b.as_str().unwrap()), 64.0, 1e-9, "path copy");
    }
    // Combine intersect of two overlapping cubes, the tool kept.
    let i1 = created(&ok(
        call,
        "model.box",
        json!({"corner": [300, 0, 0], "size": [20, 20, 20]}),
    ));
    let i2 = created(&ok(
        call,
        "model.box",
        json!({"corner": [310, 10, 10], "size": [20, 20, 20]}),
    ));
    ok(
        call,
        "model.combine",
        json!({"target": i1, "tools": [i2], "operation": "intersect", "keep_tools": true}),
    );
    close(volume(call, &i1), 1000.0, 1e-9, "intersect");
    close(volume(call, &i2), 8000.0, 1e-9, "the kept tool");
    // Move with Create Copy: the cube stays, a copy 50 mm up.
    let r = ok(
        call,
        "model.move",
        json!({"bodies": [i2], "translation": [0, 0, 50], "copy": true}),
    );
    let copy = created(&r);
    assert_ne!(copy, i2);
    close(volume(call, &copy), 8000.0, 1e-9, "the copy");
    let info = call("body.info", json!({"body": copy})).unwrap();
    assert!(
        (info["bbox"]["min"][2].as_f64().unwrap() - 60.0).abs() < 1e-6,
        "the copy is 50 mm up: {info}"
    );
    // A material of this design: the mass follows its density.
    ok(
        call,
        "material.define",
        json!({"name": "Bronze 90", "density": 8.8}),
    );
    ok(
        call,
        "material.assign",
        json!({"bodies": [i1], "material": "Bronze 90"}),
    );
    let info = call("body.info", json!({"body": i1})).unwrap();
    close(
        info["mass_g"].as_f64().unwrap(),
        1000.0 * 8.8e-3,
        1e-6,
        "mass",
    );
    // Configurations from CSV: the shelled box narrower.
    ok(
        call,
        "config.import",
        json!({"csv": "name,w,suppressed\nNarrow,30 mm,\n"}),
    );
    ok(call, "config.activate", json!({"name": "Narrow"}));
    close(
        volume(call, &a),
        30.0 * 30.0 * 20.0 - 26.0 * 26.0 * 18.0,
        1e-6,
        "narrow shell",
    );
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "deuteriumcad-mcp-modify-configs-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let r = ok(
        call,
        "config.export",
        json!({"directory": dir.display().to_string(), "format": "stl"}),
    );
    assert_eq!(r["files"].as_array().map(Vec::len), Some(1), "{r}");
    std::fs::remove_dir_all(&dir).ok();
    // Compute All: every feature again, none reused.
    let n = call("feature.list", json!({})).unwrap()["features"]
        .as_array()
        .unwrap()
        .len();
    let r = ok(call, "document.regenerate", json!({"full": true}));
    assert_eq!(r["regeneration"]["evaluated"], n, "{r}");
    assert_eq!(r["regeneration"]["reused"], 0, "{r}");
    let r = ok(call, "document.regenerate", json!({}));
    assert_eq!(r["regeneration"]["evaluated"], 0, "{r}");
    close(
        volume(call, &a),
        30.0 * 30.0 * 20.0 - 26.0 * 26.0 * 18.0,
        1e-6,
        "after Compute All",
    );
    log
}

#[test]
fn more_modify_commands_succeed_through_mcp_as_through_the_api() {
    let mut s = Session::new();
    let api = more_scenario(&mut |name, args| {
        cad_api::execute(&mut s, name, &args).map_err(|e| e.to_string())
    });
    let mut server = McpServer::headless();
    let list = tools(&mut server);
    let mut schema_problems = Vec::new();
    let mcp = more_scenario(&mut |name, args| {
        let tool = name.replace('.', "_");
        if let Err(e) = check_args(&list, &tool, &args) {
            schema_problems.push(e);
        }
        call_tool(&mut server, &tool, args).map_err(|e| e.to_string())
    });
    assert!(
        schema_problems.is_empty(),
        "arguments the schemas refuse:\n{}",
        schema_problems.join("\n")
    );
    assert_eq!(api, mcp, "API and MCP differ");
}

/// Tool and parameter descriptions read as sentences: no runs of spaces
/// (a string continued without its backslash keeps the indentation).
#[test]
fn tool_descriptions_have_no_runs_of_spaces() {
    let mut server = McpServer::headless();
    let mut problems = Vec::new();
    for t in tools(&mut server) {
        let name = t["name"].as_str().unwrap_or("").to_string();
        if t["description"].as_str().unwrap_or("").contains("   ") {
            problems.push(format!("{name}: {}", t["description"]));
        }
        for (k, p) in t["inputSchema"]["properties"]
            .as_object()
            .into_iter()
            .flatten()
        {
            if p["description"].as_str().unwrap_or("").contains("   ") {
                problems.push(format!("{name}.{k}: {}", p["description"]));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_modify_command_is_a_tool_with_a_usable_schema() {
    let mut server = McpServer::headless();
    let list = tools(&mut server);
    let mut problems = Vec::new();
    for name in AREA {
        let spec = cad_api::find_command(name).unwrap_or_else(|| panic!("{name} not registered"));
        let tool = name.replace('.', "_");
        let Some(t) = list.iter().find(|t| t["name"] == tool) else {
            if !spec.ui_only {
                problems.push(format!("{name}: not listed"));
            }
            continue;
        };
        if spec.ui_only {
            problems.push(format!("{name}: ui-only but listed headless"));
        }
        let desc = t["description"].as_str().unwrap_or("");
        if desc.len() < 30 || !desc.contains(spec.category) {
            problems.push(format!("{name}: description '{desc}'"));
        }
        if t["title"].as_str().unwrap_or("").is_empty() {
            problems.push(format!("{name}: no title"));
        }
        let schema = &t["inputSchema"];
        for (k, p) in schema["properties"].as_object().unwrap() {
            if p.get("type").is_none() && !p["description"].as_str().unwrap_or("").contains("(") {
                problems.push(format!(
                    "{name}: '{k}' has no type and does not say what it takes"
                ));
            }
            if p["description"].as_str().unwrap_or("").is_empty() {
                problems.push(format!("{name}: '{k}' has no description"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn modify_commands_answer_through_mcp_as_through_the_api() {
    // Through the API.
    let mut s = Session::new();
    let api = scenario(&mut |name, args| {
        cad_api::execute(&mut s, name, &args).map_err(|e| e.to_string())
    });
    // Through MCP, checking every call against the tool's schema.
    let mut server = McpServer::headless();
    let list = tools(&mut server);
    let mut schema_problems = Vec::new();
    let mcp = scenario(&mut |name, args| {
        let tool = name.replace('.', "_");
        if let Err(e) = check_args(&list, &tool, &args) {
            schema_problems.push(e);
        }
        call_tool(&mut server, &tool, args).map_err(|e| e.to_string())
    });
    assert!(
        schema_problems.is_empty(),
        "arguments the schemas refuse:\n{}",
        schema_problems.join("\n")
    );
    assert_eq!(api.len(), mcp.len());
    for (a, m) in api.iter().zip(&mcp) {
        assert_eq!(a, m, "API and MCP differ");
    }
}

#[test]
fn refusals_are_tool_errors_with_the_reason() {
    let mut server = McpServer::headless();
    let r = server
        .handle(&json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": {"name": "model_fillet", "arguments": {"radius": 2}}}))
        .unwrap();
    assert_eq!(r["result"]["isError"], true, "{r}");
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("select edges"), "{text}");
    // A feature that fails is kept, and the error says how to fix it.
    call_tool(
        &mut server,
        "model_box",
        json!({"corner": [0, 0, 0], "size": [10, 10, 10]}),
    )
    .unwrap();
    let e = call_tool(
        &mut server,
        "model_scale",
        json!({"bodies": ["1:0"], "factor": "0"}),
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("positive") && e.contains("kept in the timeline"),
        "{e}"
    );
    // Unknown tools are protocol errors.
    let r = server
        .handle(&json!({"jsonrpc": "2.0", "id": 8, "method": "tools/call",
            "params": {"name": "model_fillet_all", "arguments": {}}}))
        .unwrap();
    assert_eq!(r["error"]["code"], -32602, "{r}");
}

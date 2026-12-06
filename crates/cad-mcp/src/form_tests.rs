//! The FORM tools over MCP (docs/audits/audit-form.md): every `form_*` tool
//! is listed with a usable schema, runs on a headless server and maps its
//! errors to `isError` results.

use super::*;

fn tools(s: &mut McpServer) -> Vec<Value> {
    s.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .unwrap()["result"]["tools"]
        .as_array()
        .unwrap()
        .clone()
}

fn call(s: &mut McpServer, name: &str, args: Value) -> Value {
    call_tool(s, name, args.clone()).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

fn info(s: &mut McpServer) -> Value {
    let b = call(s, "form_info", json!({}))["bodies"].clone();
    b[b.as_array().unwrap().len() - 1].clone()
}

#[test]
fn every_form_tool_is_listed_with_its_schema() {
    let mut s = McpServer::headless();
    let listed = tools(&mut s);
    let form: Vec<&cad_api::CommandSpec> = commands()
        .iter()
        .filter(|c| c.name.starts_with("form."))
        .collect();
    assert_eq!(form.len(), 46, "the FORM commands");
    for c in &form {
        let t = listed
            .iter()
            .find(|t| t["name"] == c.tool_name())
            .unwrap_or_else(|| panic!("{} is not listed", c.name));
        assert!(
            t["description"].as_str().unwrap().ends_with("[Form]"),
            "{t}"
        );
        assert!(!c.ui_only, "{} works headless", c.name);
        let props = &t["inputSchema"]["properties"];
        for p in c.params {
            let ps = &props[p.name];
            assert!(ps.is_object(), "{}.{}", c.name, p.name);
            assert!(
                ps["type"].is_string() || ps["type"].is_array(),
                "{}.{}: {ps}",
                c.name,
                p.name
            );
        }
    }
    // Edges are vertex pairs, Face's points are 3D.
    let edit = listed.iter().find(|t| t["name"] == "form_edit").unwrap();
    let edges = &edit["inputSchema"]["properties"]["edges"];
    assert_eq!(edges["type"], "array");
    assert_eq!(edges["items"]["minItems"], 2);
    assert_eq!(edges["items"]["items"]["type"], "integer");
    let face = listed.iter().find(|t| t["name"] == "form_face").unwrap();
    assert_eq!(face["inputSchema"]["required"], json!(["points"]));
    assert_eq!(
        face["inputSchema"]["properties"]["points"]["items"]["maxItems"],
        3
    );
    let ie = listed
        .iter()
        .find(|t| t["name"] == "form_insert_edge")
        .unwrap();
    assert!(ie["inputSchema"]["properties"]["other_side"].is_object());
    let b = listed.iter().find(|t| t["name"] == "form_box").unwrap();
    assert!(b["inputSchema"]["properties"]["form"].is_object());
    assert!(b["inputSchema"]["properties"]["symmetry"].is_object());
}

#[test]
fn every_form_tool_runs_over_mcp() {
    let mut s = McpServer::headless();
    // Sketches for the curve tools: an open polyline, a path, sections.
    let sk = call(&mut s, "sketch_create", json!({"plane": "XY"}))["sketch"].clone();
    call(
        &mut s,
        "sketch_line",
        json!({"start": [0, 0], "end": [20, 0]}),
    );
    call(
        &mut s,
        "sketch_line",
        json!({"start": [20, 0], "end": [20, 10]}),
    );
    call(&mut s, "sketch_finish", json!({}));
    let path = call(&mut s, "sketch_create", json!({"plane": "YZ"}))["sketch"].clone();
    call(
        &mut s,
        "sketch_line",
        json!({"start": [0, 0], "end": [0, 30]}),
    );
    call(&mut s, "sketch_finish", json!({}));
    let lofted = call(
        &mut s,
        "model_plane_offset",
        json!({"base": "XY", "distance": 15}),
    );
    let top = lofted["feature"]["id"].clone();
    let sk2 = call(&mut s, "sketch_create", json!({"plane": top}))["sketch"].clone();
    call(
        &mut s,
        "sketch_line",
        json!({"start": [0, 0], "end": [20, 5]}),
    );
    call(
        &mut s,
        "sketch_line",
        json!({"start": [20, 5], "end": [25, 10]}),
    );
    call(&mut s, "sketch_finish", json!({}));
    // CREATE.
    for (tool, args) in [
        ("form_box", json!({"size": [20, 20, 20]})),
        (
            "form_plane",
            json!({"length": "30 mm", "width": 20, "center": [60, 0, 0], "new": true}),
        ),
        (
            "form_cylinder",
            json!({"diameter": 10, "height": 20, "capped": true, "new": true}),
        ),
        ("form_sphere", json!({"diameter": "1 cm", "new": true})),
        (
            "form_torus",
            json!({"major_diameter": 40, "minor_diameter": 8, "new": true}),
        ),
        (
            "form_quadball",
            json!({"diameter": 12, "faces": 3, "new": true}),
        ),
        (
            "form_pipe",
            json!({"sketch": sk, "diameter": 3, "new": true}),
        ),
        (
            "form_face",
            json!({"points": [[0, 0, 50], [10, 0, 50], [10, 10, 50], [0, 10, 50]], "new": true}),
        ),
        (
            "form_extrude",
            json!({"sketch": sk, "distance": "5 mm", "new": true}),
        ),
        (
            "form_revolve",
            json!({"sketch": sk, "angle": 180, "axis_origin": [-10, 0, 0], "axis": [0, 1, 0], "new": true}),
        ),
        (
            "form_sweep",
            json!({"sketch": sk, "path": path, "new": true}),
        ),
        ("form_loft", json!({"sections": [sk, sk2], "new": true})),
    ] {
        let r = call(&mut s, tool, args);
        assert_eq!(r["feature"]["status"], "ok", "{tool}: {r}");
    }
    // MODIFY, SYMMETRY, UTILITIES on a fresh 2 × 2 × 2 box, each checked
    // for its effect on the cage (a tool that ignored its arguments over
    // MCP would fail here).
    let r = call(
        &mut s,
        "form_box",
        json!({"size": [20, 20, 20], "new": true}),
    );
    let form = r["feature"]["id"].clone();
    let body = r["feature"]["created"][0].clone();
    let n = |c: &Value, k: &str| c[k].as_array().unwrap().len();
    let p = |c: &Value, v: usize| [0, 1, 2].map(|k| c["vertices"][v][k].as_f64().unwrap());
    // The first face's first edge of the cage as it is when a step runs.
    let first_edge = |s: &mut McpServer| {
        let f = info(s)["faces"][0].clone();
        json!([[f[0], f[1]]])
    };
    let before = info(&mut s);
    call(
        &mut s,
        "form_edit",
        json!({"form": form, "vertices": [0], "translate": [0, 0, 2]}),
    );
    let c = info(&mut s);
    assert_eq!(
        p(&c, 0)[2],
        p(&before, 0)[2] + 2.0,
        "form_edit moved vertex 0"
    );
    let before = c;
    call(
        &mut s,
        "form_edit",
        json!({"form": form, "faces": [0], "extrude": 3}),
    );
    let c = info(&mut s);
    assert_eq!(
        n(&c, "faces"),
        n(&before, "faces") + 4,
        "extrude: four sides"
    );
    assert_eq!(n(&c, "vertices"), n(&before, "vertices") + 4);
    for tool in ["form_insert_edge", "form_insert_point", "form_bevel"] {
        let before = info(&mut s);
        let e = first_edge(&mut s);
        call(&mut s, tool, json!({"form": form, "edges": e}));
        let c = info(&mut s);
        assert!(n(&c, "faces") > n(&before, "faces"), "{tool} added faces");
    }
    let before = info(&mut s);
    call(
        &mut s,
        "form_subdivide",
        json!({"form": form, "mode": "simple"}),
    );
    let c = info(&mut s);
    assert_eq!(
        n(&c, "faces"),
        4 * n(&before, "faces"),
        "subdivide: four each"
    );
    let e = first_edge(&mut s);
    call(&mut s, "form_crease", json!({"form": form, "edges": e}));
    assert_eq!(n(&info(&mut s), "creases"), 1, "crease");
    call(&mut s, "form_uncrease", json!({"form": form, "edges": e}));
    assert_eq!(n(&info(&mut s), "creases"), 0, "uncrease");
    let before = info(&mut s);
    let e = first_edge(&mut s);
    call(
        &mut s,
        "form_slide",
        json!({"form": form, "edges": e, "amount": -0.2}),
    );
    let c = info(&mut s);
    assert_eq!(n(&c, "vertices"), n(&before, "vertices"));
    assert_ne!(c["vertices"], before["vertices"], "slide moved the edge");
    call(
        &mut s,
        "form_freeze",
        json!({"form": form, "vertices": [1]}),
    );
    assert_eq!(info(&mut s)["frozen"], json!([1]), "freeze");
    call(
        &mut s,
        "form_unfreeze",
        json!({"form": form, "vertices": [1]}),
    );
    assert_eq!(info(&mut s)["frozen"], json!([]), "unfreeze");
    // Flatten four vertices that are not on a plane: they are after.
    let c = info(&mut s);
    let four: Vec<u64> = {
        let lo = (0..n(&c, "vertices"))
            .min_by(|a, b| p(&c, *a)[2].total_cmp(&p(&c, *b)[2]))
            .unwrap();
        let mut v: Vec<u64> = (0..n(&c, "vertices") as u64)
            .filter(|v| *v as usize != lo)
            .take(3)
            .collect();
        v.push(lo as u64);
        v
    };
    let volume = |c: &Value, v: &[u64]| {
        let q = v.iter().map(|i| p(c, *i as usize)).collect::<Vec<_>>();
        let d = |a: [f64; 3], b: [f64; 3]| [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let (u, w, t) = (d(q[0], q[1]), d(q[0], q[2]), d(q[0], q[3]));
        (u[0] * (w[1] * t[2] - w[2] * t[1]) - u[1] * (w[0] * t[2] - w[2] * t[0])
            + u[2] * (w[0] * t[1] - w[1] * t[0]))
            .abs()
    };
    assert!(volume(&c, &four) > 1.0, "not flat to begin with");
    call(
        &mut s,
        "form_flatten",
        json!({"form": form, "vertices": four}),
    );
    assert!(
        volume(&info(&mut s), &four) < 1e-6,
        "flatten made them flat"
    );
    for tool in ["form_interpolate", "form_make_uniform"] {
        let before = info(&mut s);
        call(&mut s, tool, json!({"form": form}));
        let c = info(&mut s);
        assert_eq!(n(&c, "vertices"), n(&before, "vertices"), "{tool}");
        assert_ne!(c["vertices"], before["vertices"], "{tool} moved the cage");
    }
    call(&mut s, "form_mirror_internal", json!({"form": form}));
    assert!(info(&mut s)["symmetry"]["Mirror"].is_object(), "mirror");
    call(&mut s, "form_clear_symmetry", json!({"form": form}));
    assert!(info(&mut s)["symmetry"].is_null(), "clear");
    call(
        &mut s,
        "form_circular_internal",
        json!({"form": form, "count": 3}),
    );
    assert_eq!(info(&mut s)["symmetry"]["Circular"]["count"], 3, "circular");
    let r = call(&mut s, "form_isolate_symmetry", json!({"form": form}));
    assert!(info(&mut s)["symmetry"].is_null(), "isolate");
    assert!(r["note"].as_str().unwrap().contains("symmetry removed"));
    let r = call(&mut s, "form_repair", json!({"form": form}));
    assert_eq!(r["note"], "0 faces repaired", "a sound cage needs none");
    let before = info(&mut s);
    call(
        &mut s,
        "form_erase_fill",
        json!({"form": form, "faces": [0, 1]}),
    );
    let c = info(&mut s);
    assert_ne!(c["faces"], before["faces"], "erase and fill");
    assert_eq!(c["closed"], true, "the hole is filled");
    let r = call(&mut s, "form_display_mode", json!({"mode": "smooth"}));
    assert_eq!(r["mode"], "smooth");
    let r = call(&mut s, "form_performance", json!({"on": false}));
    assert_eq!(r["on"], false);
    // Pull and Match onto a box.
    let slab = call(
        &mut s,
        "model_box",
        json!({"corner": [-30, -30, 30], "size": [60, 60, 2]}),
    );
    let target = slab["feature"]["created"][0].clone();
    for tool in ["form_pull", "form_match"] {
        let r = call(
            &mut s,
            tool,
            json!({"form": form, "vertices": [0], "target": [target]}),
        );
        assert_eq!(r["note"], "1 vertices moved", "{tool}");
    }
    // Delete, fill, weld, unweld, bridge, thicken on a plane.
    let p = call(
        &mut s,
        "form_plane",
        json!({"faces_x": 2, "faces_y": 1, "new": true}),
    );
    let pf = p["feature"]["id"].clone();
    let c = info(&mut s);
    let mid: Vec<u64> = (0..c["vertices"].as_array().unwrap().len())
        .filter(|v| c["vertices"][*v][0].as_f64().unwrap().abs() < 1e-9)
        .map(|v| v as u64)
        .collect();
    let nv = |s: &mut McpServer| info(s)["vertices"].as_array().unwrap().len();
    assert_eq!(nv(&mut s), 6);
    call(
        &mut s,
        "form_unweld",
        json!({"form": pf, "edges": [[mid[0], mid[1]]]}),
    );
    assert_eq!(nv(&mut s), 8, "unweld split the two middle vertices");
    let r = call(
        &mut s,
        "form_merge_edge",
        json!({"form": pf, "tolerance": 0.01}),
    );
    assert_eq!(r["note"], "2 vertex pairs welded");
    assert_eq!(nv(&mut s), 6, "merge edge joined them again");
    let r = call(&mut s, "form_weld", json!({"form": pf, "tolerance": 0.01}));
    assert_eq!(r["note"], "0 vertex pairs welded", "nothing left to weld");
    call(
        &mut s,
        "form_thicken",
        json!({"form": pf, "thickness": "1 mm"}),
    );
    let c = info(&mut s);
    assert_eq!(c["closed"], true, "thicken closed the sheet");
    assert_eq!(c["vertices"].as_array().unwrap().len(), 12);
    call(&mut s, "form_delete", json!({"form": pf, "faces": [0]}));
    assert_eq!(info(&mut s)["closed"], false, "delete opened it");
    call(&mut s, "form_fill_hole", json!({"form": pf}));
    assert_eq!(info(&mut s)["closed"], true, "fill hole closed it");
    // Two openings bridged: a tube with its middle row of faces deleted.
    let t = call(
        &mut s,
        "form_cylinder",
        json!({"diameter": 10, "height": 30, "faces_height": 3, "new": true}),
    );
    let tf = t["feature"]["id"].clone();
    let c = info(&mut s);
    let z = |c: &Value, v: usize| c["vertices"][v][2].as_f64().unwrap();
    let middle: Vec<u64> = (0..c["faces"].as_array().unwrap().len())
        .filter(|f| {
            c["faces"][*f]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| (9.0..21.0).contains(&z(&c, v.as_u64().unwrap() as usize)))
        })
        .map(|f| f as u64)
        .collect();
    assert_eq!(middle.len(), 8);
    call(&mut s, "form_delete", json!({"form": tf, "faces": middle}));
    let c = info(&mut s);
    assert_eq!(c["open_edges"].as_array().unwrap().len(), 32);
    let on = |c: &Value, at: f64| {
        (0..c["vertices"].as_array().unwrap().len())
            .find(|v| {
                let p = &c["vertices"][*v];
                (p[2].as_f64().unwrap() - at).abs() < 1e-9
                    && p[1].as_f64().unwrap().abs() < 1e-9
                    && p[0].as_f64().unwrap() > 0.0
            })
            .unwrap()
    };
    let (a, b) = (on(&c, 10.0), on(&c, 20.0));
    call(
        &mut s,
        "form_bridge",
        json!({"form": tf, "vertices": [a, b], "faces": 2}),
    );
    let c = info(&mut s);
    assert_eq!(c["open_edges"].as_array().unwrap().len(), 16, "{c}");
    // Convert the box form into a Base Feature, and a mesh into a form.
    let r = call(&mut s, "form_convert", json!({"form": form}));
    assert!(r["feature"].is_object(), "{r}");
    // Mirror - Duplicate of a sheet beside the plane: one sheet twice as
    // wide; a form across the plane is refused.
    let e = call_tool(
        &mut s,
        "form_mirror_duplicate",
        json!({"form": pf, "plane": "YZ"}),
    )
    .unwrap_err();
    assert!(e.to_string().contains("one side"), "{e}");
    let half = call(
        &mut s,
        "form_plane",
        json!({"length": 20, "center": [10, 0, 0], "new": true}),
    );
    let hf = half["feature"]["id"].clone();
    let r = call(
        &mut s,
        "form_mirror_duplicate",
        json!({"form": hf, "plane": "YZ"}),
    );
    assert!(r["feature"].is_object());
    assert_eq!(info(&mut s)["open_edges"].as_array().unwrap().len(), 12);
    let r = call(
        &mut s,
        "form_circular_duplicate",
        json!({"form": tf, "count": 2, "origin": [40, 0, 0]}),
    );
    assert!(r["feature"].is_object());
    let _ = body;
}

#[test]
fn form_errors_come_back_as_tool_errors() {
    let mut s = McpServer::headless();
    // Nothing to edit yet.
    let e = call_tool(&mut s, "form_insert_edge", json!({"edges": [[0, 1]]})).unwrap_err();
    assert!(e.to_string().contains("there is no form"), "{e}");
    call(&mut s, "form_box", json!({}));
    for (tool, args, want) in [
        (
            "form_edit",
            json!({"vertices": [500], "translate": [1, 0, 0]}),
            "26 vertices",
        ),
        ("form_box", json!({"size": [1, 2]}), "[x, y, z]"),
        ("form_cylinder", json!({"diameter": "45 deg"}), "angle"),
        (
            "form_subdivide",
            json!({"mode": "fancy"}),
            "exact or simple",
        ),
        ("form_box", json!({"form": 42}), "not a form"),
        (
            "form_display_mode",
            json!({"mode": "neon"}),
            "box, frame or smooth",
        ),
    ] {
        let resp = s
            .handle(&json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": tool, "arguments": args}}))
            .unwrap();
        assert_eq!(resp["result"]["isError"], true, "{tool}: {resp}");
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(want), "{tool}: {text}");
    }
    // A failed call changed nothing: one box, 26 vertices.
    assert_eq!(info(&mut s)["vertices"].as_array().unwrap().len(), 26);
}

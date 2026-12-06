//! Model Context Protocol server for DeuteriumCAD.
//!
//! Speaks JSON-RPC 2.0 over stdio (one message per line) and exposes every
//! command of the [`cad_api`] registry as an MCP tool. By default it tries
//! to attach to a running desktop application through the local bridge
//! (see [`cad_api::remote`]) so an agent works on the model the user is
//! looking at; without one it runs a headless session of its own.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use cad_api::remote::{DEFAULT_PORT, RemoteClient};
use cad_api::{ApiError, Session, commands, find_command};
use serde_json::{Value, json};

/// Protocol versions this server understands.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// Where commands are executed.
pub enum Backend {
    /// A session owned by this process.
    Headless(Box<Session>),
    /// A running desktop application.
    Remote(RemoteClient),
}

/// The server state.
pub struct McpServer {
    backend: Backend,
    initialized: bool,
}

impl McpServer {
    /// Headless server.
    pub fn headless() -> Self {
        Self {
            backend: Backend::Headless(Box::new(Session::new())),
            initialized: false,
        }
    }

    /// Server bridged to a running application.
    pub fn remote(client: RemoteClient) -> Self {
        Self {
            backend: Backend::Remote(client),
            initialized: false,
        }
    }

    /// Connects to a running application if one listens on `addr`, else
    /// falls back to a headless session.
    pub fn auto(addr: Option<&str>) -> Self {
        let addr = addr
            .map(str::to_string)
            .unwrap_or_else(|| format!("127.0.0.1:{DEFAULT_PORT}"));
        if let Ok(mut c) = RemoteClient::connect(&addr)
            && c.ping()
        {
            log::info!("attached to the desktop application at {addr}");
            return Self::remote(c);
        }
        log::info!("no desktop application at {addr}; running headless");
        Self::headless()
    }

    /// Is this server driving a desktop application?
    pub fn is_remote(&self) -> bool {
        matches!(self.backend, Backend::Remote(_))
    }

    /// The headless session, if any.
    pub fn session(&self) -> Option<&Session> {
        match &self.backend {
            Backend::Headless(s) => Some(s),
            Backend::Remote(_) => None,
        }
    }

    fn execute(&mut self, name: &str, args: Value) -> Result<Value, String> {
        match &mut self.backend {
            Backend::Headless(s) => cad_api::execute(s, name, &args).map_err(|e| e.to_string()),
            Backend::Remote(c) => c.execute(name, args),
        }
    }

    /// Tool descriptors for `tools/list`.
    pub fn tools(&self) -> Vec<Value> {
        commands()
            .iter()
            .filter(|c| !c.ui_only || self.is_remote())
            .map(|c| {
                json!({
                    "name": c.tool_name(),
                    "title": c.title,
                    "description": format!("{} [{}]", c.description, c.category),
                    "inputSchema": c.schema(),
                })
            })
            .collect()
    }

    /// Handles one JSON-RPC message. Returns the response to send, or
    /// `None` for notifications.
    pub fn handle(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        if method.starts_with("notifications/") {
            if method == "notifications/initialized" {
                self.initialized = true;
            }
            return None;
        }
        let id = id?;
        let result: Result<Value, (i64, String)> = match method.as_str() {
            "initialize" => {
                let requested = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let version = if PROTOCOL_VERSIONS.contains(&requested) {
                    requested
                } else {
                    PROTOCOL_VERSIONS[PROTOCOL_VERSIONS.len() - 1]
                };
                let mode = if self.is_remote() {
                    "attached to the running DeuteriumCAD desktop application"
                } else {
                    "running a headless modelling session"
                };
                Ok(json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}, "resources": {"subscribe": false, "listChanged": false}, "prompts": {"listChanged": false}},
                    "serverInfo": {"name": "deuteriumcad", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": format!(
                        "DeuteriumCAD parametric CAD ({mode}). Workflow: sketch_create (plane XY/YZ/ZX, a plane feature id, or 'body/face' from body_faces) → sketch_rectangle/circle/line/polyline/arc/spline/polygon/slot/ellipse (rectangle, circle, arc, polygon, slot and spline take a 'mode', e.g. three_point, tangent, overall, circumscribed, control_point) → sketch_constrain / parameter_set for driving dimensions → model_extrude / model_revolve (operation new|join|cut|intersect; the first feature built on a sketch hides it: the result says hid_sketch, sketch_visibility shows it again, preferences_set auto_hide_sketch=false stops it, and a hidden sketch still drives the model) → model_combine, model_mirror, patterns. Lengths are millimetres; angles in degrees; expressions may reference parameters (e.g. '2*width') and sketch dimensions, which are model parameters named d1, d2, … (parameter_list; rename with sketch_rename_dimension). A dimension that would over-constrain a sketch is refused unless driven is true or \"auto\" (a driven reference dimension measures instead of driving). Body ids look like 'feature:index'. Use document_info to see the timeline, bodies and problems, body_faces to pick faces, feature_edit to change existing features (the model regenerates incrementally), document_undo to revert, io_export for STEP, STL (binary or ASCII), OBJ or 3MF (units, refinement low/medium/high or chord and angle; dry_run counts the triangles). Blends: model_fillet / model_chamfer take edges or faces (all their edges), follow tangent chains by default, and take any size: a round or chamfer larger than a corner arc meets the next one over the arc as at a sharp corner; check=true reports whether a size fits (and the largest that does), auto_limit applies the largest that fits, resolve_overlaps lets rounds that meet consume the face between them. Every command that makes bodies takes body_name (Split Body also split_name). Features check the bodies they make: the result's feature has valid and checks (per body: valid, solid, volume, problems). A wrong result (an empty body, an inside-out solid, a cut or intersection that made the body larger, a join that made it smaller, split pieces that do not add up or cross the plane) fails the feature with the reason and leaves the bodies as they were; other problems (parameter curves, topology, a face pointing into the material) keep the result with status warning and the problems listed. document_modeling_mode switches between parametric history and direct modelling. Simulation and generative design: simulate_static/modal/thermal/topology and generate_design (results as metrics; outcomes as mesh bodies, mesh_convert turns them into B-rep). render_image path-traces the visible bodies to a PNG. Mesh bodies: io_import keeps STL/OBJ/3MF as meshes; mesh_reduce/remesh/smooth/face_groups/info/convert work on them, and generate_lattice / generate_texture make mesh bodies from solids. Construction geometry: model_plane_*, model_axis_*, model_point_* and model_ucs take inputs as 'XY'/'YZ'/'ZX', 'X'/'Y'/'Z', 'origin', a construction feature id, 'body/name' (names from body_faces and body_edges), [x, y, z] or an object; an input left out comes from the selection (select_set takes bodies, faces, edges, features). A construction that cannot be built answers with the reason and leaves an error feature to edit or undo. Inspecting: inspect_measure (one or two selections), inspect_interference (pairs and shared volumes; 'coincident' for touching ones), the analyses inspect_zebra/draft/curvature_map/section/center_of_mass/... (each answers with numbers; inspect_analysis_list/edit/delete manage them), inspect_validate, inspect_compare, inspect_feature_stats, sensor_add/list/delete and feature_dependencies. Inserting: sketch_import_drawing (SVG/DXF, inspect first with sketch_inspect_drawing), insert_canvas, insert_decal, model_derive, io_import. Selecting: select_all, select_invert, select_clear, select_get."
                    ),
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": self.tools()})),
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                match find_command(&name) {
                    None => Err((-32602, format!("unknown tool '{name}'"))),
                    Some(spec) => match self.execute(spec.name, args) {
                        Ok(v) => Ok(
                            json!({"content": [{"type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default()}], "isError": false}),
                        ),
                        Err(e) => {
                            Ok(json!({"content": [{"type": "text", "text": e}], "isError": true}))
                        }
                    },
                }
            }
            "resources/list" => Ok(json!({"resources": [
                {"uri": "deuteriumcad://document", "name": "Document summary", "description": "Timeline, bodies, parameters, selection and problems as JSON", "mimeType": "application/json"},
                {"uri": "deuteriumcad://commands", "name": "Command reference", "description": "Every command with its parameters", "mimeType": "application/json"},
            ]})),
            "resources/read" => {
                let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
                match uri {
                    "deuteriumcad://document" => match self.execute("document.info", json!({})) {
                        Ok(v) => Ok(
                            json!({"contents": [{"uri": uri, "mimeType": "application/json", "text": serde_json::to_string_pretty(&v).unwrap_or_default()}]}),
                        ),
                        Err(e) => Err((-32000, e)),
                    },
                    "deuteriumcad://commands" => {
                        let list: Vec<Value> = commands().iter().map(|c| c.describe()).collect();
                        Ok(
                            json!({"contents": [{"uri": uri, "mimeType": "application/json", "text": serde_json::to_string_pretty(&list).unwrap_or_default()}]}),
                        )
                    }
                    _ => Err((-32002, format!("unknown resource '{uri}'"))),
                }
            }
            "resources/templates/list" => Ok(json!({"resourceTemplates": []})),
            "prompts/list" => Ok(json!({"prompts": []})),
            "logging/setLevel" => Ok(json!({})),
            other => Err((-32601, format!("method '{other}' not found"))),
        };
        Some(match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err((code, message)) => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
            }
        })
    }

    /// Handles a raw line, returning the serialized response if any.
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                return Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("parse error: {e}")}}).to_string());
            }
        };
        if let Some(batch) = msg.as_array() {
            let responses: Vec<Value> = batch.iter().filter_map(|m| self.handle(m)).collect();
            if responses.is_empty() {
                return None;
            }
            return Some(Value::Array(responses).to_string());
        }
        self.handle(&msg).map(|r| r.to_string())
    }
}

impl Default for McpServer {
    fn default() -> Self {
        Self::headless()
    }
}

/// Convenience for tests and embedding: run one tool call headlessly.
pub fn call_tool(server: &mut McpServer, name: &str, args: Value) -> Result<Value, ApiError> {
    let resp = server.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}}));
    let resp = resp.ok_or_else(|| ApiError::Failed("no response".into()))?;
    let content = &resp["result"]["content"][0]["text"];
    let text = content.as_str().unwrap_or("");
    if resp["result"]["isError"].as_bool().unwrap_or(false) {
        return Err(ApiError::Failed(text.to_string()));
    }
    serde_json::from_str(text).map_err(|e| ApiError::Failed(e.to_string()))
}

#[cfg(test)]
mod form_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_list_and_call() {
        let mut s = McpServer::headless();
        let init = s.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}})).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert!(
            s.handle(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
                .is_none()
        );
        let tools = s
            .handle(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}))
            .unwrap();
        let list = tools["result"]["tools"].as_array().unwrap();
        assert!(list.iter().any(|t| t["name"] == "model_extrude"));
        assert!(
            list.iter().all(|t| t["name"] != "view_fit"),
            "ui-only tools hidden headless"
        );
        let r = call_tool(
            &mut s,
            "model_box",
            json!({"corner": [0, 0, 0], "size": [1, 1, 1]}),
        )
        .unwrap();
        assert_eq!(r["feature"]["status"], "ok");
        // The bodies a feature makes are checked: the result says so.
        assert_eq!(r["feature"]["valid"], true, "{r}");
        assert_eq!(r["feature"]["checks"][0]["problems"], json!([]), "{r}");
        let err = call_tool(&mut s, "model_extrude", json!({"distance": 5})).unwrap_err();
        assert!(err.to_string().contains("no sketch"));
        let unknown = s.handle(&json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "nope", "arguments": {}}})).unwrap();
        assert_eq!(unknown["error"]["code"], -32602);
        let res = s.handle(&json!({"jsonrpc": "2.0", "id": 4, "method": "resources/read", "params": {"uri": "deuteriumcad://document"}})).unwrap();
        assert!(
            res["result"]["contents"][0]["text"]
                .as_str()
                .unwrap()
                .contains("bodies")
        );
        let bad = s.handle_line("{not json").unwrap();
        assert!(bad.contains("-32700"));
        assert!(s.handle_line("").is_none());
        assert_eq!(s.session().unwrap().document.bodies().len(), 1);
    }
}

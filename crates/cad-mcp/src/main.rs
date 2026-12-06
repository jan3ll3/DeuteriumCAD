//! `deuteriumcad-mcp`: MCP server over stdio.
//!
//! ```text
//! deuteriumcad-mcp [--headless] [--connect HOST:PORT] [--open FILE]
//! ```
//! Without `--headless` the server first tries to attach to a running
//! DeuteriumCAD desktop application (default `127.0.0.1:7391`).

use cad_mcp::McpServer;
use std::io::{BufRead, Write};

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .target(env_logger::Target::Stderr)
        .init();
    // Sketch text can use the installed fonts (read in the background).
    cad_api::fonts::install_system_fonts();
    let mut args = std::env::args().skip(1);
    let mut headless = false;
    let mut connect: Option<String> = None;
    let mut open: Option<String> = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--headless" => headless = true,
            "--connect" => connect = args.next(),
            "--open" => open = args.next(),
            "-h" | "--help" => {
                eprintln!(
                    "usage: deuteriumcad-mcp [--headless] [--connect HOST:PORT] [--open FILE]"
                );
                return;
            }
            other => eprintln!("ignoring unknown argument {other}"),
        }
    }
    let mut server = if headless {
        McpServer::headless()
    } else {
        McpServer::auto(connect.as_deref())
    };
    if let Some(path) = open {
        let resp = server.handle(&serde_json::json!({"jsonrpc": "2.0", "id": 0, "method": "tools/call", "params": {"name": "document_open", "arguments": {"path": path}}}));
        if let Some(r) = resp
            && r["result"]["isError"].as_bool().unwrap_or(false)
        {
            eprintln!(
                "could not open document: {}",
                r["result"]["content"][0]["text"]
            );
        }
    }
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if let Some(resp) = server.handle_line(&line) {
            if writeln!(out, "{resp}").is_err() {
                break;
            }
            let _ = out.flush();
        }
    }
}

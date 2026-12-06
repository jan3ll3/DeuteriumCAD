//! Local JSON-RPC bridge so an external process (the MCP server) can drive
//! a running desktop session. Newline-delimited JSON-RPC 2.0 over TCP on
//! the loopback interface. The application polls [`RemoteServer::poll`]
//! once per frame and executes requests on its own thread; the server
//! never touches the session itself.

use crate::{ApiError, Session};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

/// Default port of the bridge.
pub const DEFAULT_PORT: u16 = 7391;

/// A request received from a client.
struct Pending {
    name: String,
    args: Value,
    reply: Sender<Result<Value, ApiError>>,
}

/// Listener that queues command requests for the owning thread.
pub struct RemoteServer {
    rx: Receiver<Pending>,
    addr: String,
}

impl RemoteServer {
    /// Starts listening on `127.0.0.1:port` (port 0 picks a free port).
    pub fn start(port: u16) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let addr = listener.local_addr()?.to_string();
        let (tx, rx) = channel::<Pending>();
        thread::Builder::new()
            .name("cad-remote-accept".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { continue };
                    let tx = tx.clone();
                    thread::Builder::new()
                        .name("cad-remote-conn".into())
                        .spawn(move || serve_connection(stream, tx))
                        .ok();
                }
            })?;
        Ok(Self { rx, addr })
    }

    /// Address the server listens on.
    pub fn addr(&self) -> &str {
        &self.addr
    }

    /// Executes every queued request against the session. Returns the
    /// number of requests handled.
    pub fn poll(&self, session: &mut Session) -> usize {
        self.poll_with(|name, args| crate::execute(session, name, args))
    }

    /// Executes every queued request through `run`. The desktop application
    /// passes its own dispatcher here so UI-only commands (`view.*`,
    /// `app.*`) work over the bridge too. Returns the number of requests
    /// handled.
    pub fn poll_with(&self, mut run: impl FnMut(&str, &Value) -> Result<Value, ApiError>) -> usize {
        let mut n = 0;
        while let Ok(p) = self.rx.try_recv() {
            let r = run(&p.name, &p.args);
            let _ = p.reply.send(r);
            n += 1;
        }
        n
    }
}

fn serve_connection(stream: TcpStream, tx: Sender<Pending>) {
    let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
    let mut writer = stream;
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let _ = write_json(
                    &mut writer,
                    &json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": e.to_string()}}),
                );
                continue;
            }
        };
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or(Value::Null);
        let response = match method {
            "execute" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let args = params.get("args").cloned().unwrap_or(json!({}));
                let (reply_tx, reply_rx) = channel();
                if tx
                    .send(Pending {
                        name,
                        args,
                        reply: reply_tx,
                    })
                    .is_err()
                {
                    return;
                }
                match reply_rx.recv_timeout(Duration::from_secs(600)) {
                    Ok(Ok(v)) => json!({"jsonrpc": "2.0", "id": id, "result": v}),
                    Ok(Err(e)) => {
                        json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": e.to_string()}})
                    }
                    Err(_) => {
                        json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32001, "message": "timed out waiting for the application"}})
                    }
                }
            }
            "ping" => json!({"jsonrpc": "2.0", "id": id, "result": "pong"}),
            "commands" => {
                let list: Vec<Value> = crate::commands().iter().map(|c| c.describe()).collect();
                json!({"jsonrpc": "2.0", "id": id, "result": list})
            }
            _ => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("unknown method '{method}'")}})
            }
        };
        if write_json(&mut writer, &response).is_err() {
            return;
        }
    }
}

fn write_json(w: &mut TcpStream, v: &Value) -> std::io::Result<()> {
    let mut s = serde_json::to_string(v).unwrap_or_default();
    s.push('\n');
    w.write_all(s.as_bytes())?;
    w.flush()
}

/// Client side of the bridge.
pub struct RemoteClient {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    next_id: u64,
}

impl RemoteClient {
    /// Connects to a running application.
    pub fn connect(addr: &str) -> std::io::Result<Self> {
        let stream = TcpStream::connect(addr)?;
        stream.set_read_timeout(Some(Duration::from_secs(600)))?;
        Ok(Self {
            reader: BufReader::new(stream.try_clone()?),
            writer: stream,
            next_id: 1,
        })
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let req = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let mut s = serde_json::to_string(&req).map_err(|e| e.to_string())?;
        s.push('\n');
        self.writer
            .write_all(s.as_bytes())
            .map_err(|e| e.to_string())?;
        self.writer.flush().map_err(|e| e.to_string())?;
        let mut line = String::new();
        loop {
            line.clear();
            let n = self
                .reader
                .read_line(&mut line)
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("connection closed".into());
            }
            let v: Value = serde_json::from_str(line.trim()).map_err(|e| e.to_string())?;
            if v.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(err) = v.get("error") {
                return Err(err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("error")
                    .to_string());
            }
            return Ok(v.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// Executes a command in the remote session.
    pub fn execute(&mut self, name: &str, args: Value) -> Result<Value, String> {
        self.call("execute", json!({"name": name, "args": args}))
    }

    /// Checks the connection.
    pub fn ping(&mut self) -> bool {
        self.call("ping", Value::Null).is_ok()
    }
}

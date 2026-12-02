//! Minimal MCP stdio transport (newline-delimited JSON-RPC) shared by the native
//! local servers. Replaces the Python MCP SDK stdio loop used by `server.py` and
//! `live_server.py`. Requests run concurrently (bounded) and `notifications/cancelled`
//! aborts the matching in-flight request without a response, as the MCP spec requires.
//! UNVERIFIED: not compiled or run in this pass.
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    future::Future,
    io::{BufRead, Write},
    sync::{Arc, Mutex},
};
use tokio::task::AbortHandle;

/// Largest accepted inbound line; a trusted local host never needs more.
const MAX_LINE: usize = 262_144;
const MAX_IN_FLIGHT: usize = 16;

pub struct Info { pub name: &'static str, pub version: &'static str, pub instructions: &'static str }

fn emit(value: &Value) {
    let mut out = std::io::stdout().lock();
    // A closed pipe means the host is gone; the read loop ends on EOF.
    let _ = writeln!(out, "{value}").and_then(|_| out.flush());
}
fn reply(id: &Value, result: Value) { emit(&json!({"jsonrpc":"2.0","id":id,"result":result})) }
fn error(id: &Value, code: i64, message: &str) { emit(&json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})) }

/// Result object of `tools/call`: tool failures are results with `isError`, not protocol errors.
pub fn tool_result(outcome: Result<Value, String>) -> Value {
    match outcome {
        Ok(v) => json!({"content":[{"type":"text","text":v.to_string()}],"structuredContent":v,"isError":false}),
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    }
}

/// Pure request router for everything that needs no tool execution. `None` = not handled here.
pub fn route(info: &Info, tools: &[Value], method: &str, params: &Value) -> Option<Result<Value, (i64, &'static str)>> {
    Some(match method {
        "initialize" => {
            let requested = params["protocolVersion"].as_str().unwrap_or("");
            let protocol = if crate::PROTOCOLS.contains(&requested) { requested } else { crate::PROTOCOLS[2] };
            Ok(json!({"protocolVersion":protocol,"serverInfo":{"name":info.name,"version":info.version},
                      "capabilities":{"tools":{"listChanged":false}},"instructions":info.instructions}))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools":tools})),
        _ => return None,
    })
}

type Tasks = Arc<Mutex<HashMap<String, AbortHandle>>>;

/// Serve stdin/stdout until the host closes stdin. `call(name, arguments)` executes one tool.
pub async fn serve<F, Fut>(info: Info, tools: Vec<Value>, call: F) -> std::io::Result<()>
where
    F: Fn(String, Value) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Value, String>> + Send + 'static,
{
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(32);
    // Blocking stdin reads stay on a dedicated thread; the runtime never blocks.
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        loop {
            let mut line = String::new();
            match stdin.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => if tx.blocking_send(line).is_err() { break },
            }
        }
    });
    let call = Arc::new(call);
    let tasks: Tasks = Arc::default();
    while let Some(line) = rx.recv().await {
        if line.trim().is_empty() { continue; }
        if line.len() > MAX_LINE { error(&Value::Null, -32600, "Message too large"); continue; }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { error(&Value::Null, -32700, "Parse error"); continue };
        let method = msg["method"].as_str().unwrap_or("").to_owned();
        let Some(id) = msg.get("id").filter(|v| v.is_string() || v.is_number()).cloned() else {
            if method == "notifications/cancelled" {
                let key = msg["params"]["requestId"].to_string();
                if let Some(handle) = tasks.lock().ok().and_then(|mut t| t.remove(&key)) { handle.abort(); }
            }
            continue; // other notifications need no action
        };
        if msg["jsonrpc"] != "2.0" || method.is_empty() { error(&id, -32600, "Invalid request"); continue; }
        if let Some(done) = route(&info, &tools, &method, &msg["params"]) {
            match done { Ok(v) => reply(&id, v), Err((code, m)) => error(&id, code, m) }
            continue;
        }
        if method != "tools/call" { error(&id, -32601, "Method not found"); continue; }
        let name = msg["params"]["name"].as_str().unwrap_or("").to_owned();
        if !tools.iter().any(|t| t["name"] == name.as_str()) { error(&id, -32602, "Unknown tool"); continue; }
        let args = msg["params"].get("arguments").cloned().unwrap_or_else(|| json!({}));
        let key = id.to_string();
        let mut running = match tasks.lock() { Ok(t) => t, Err(_) => { error(&id, -32603, "Server unavailable"); continue } };
        if running.len() >= MAX_IN_FLIGHT || running.contains_key(&key) { error(&id, -32600, "Too many in-flight requests or duplicate id"); continue; }
        let (call, done, task_key, rid) = (call.clone(), tasks.clone(), key.clone(), id.clone());
        let handle = tokio::spawn(async move {
            let outcome = (*call)(name, args).await;
            // A cancelled request was removed (and aborted) before it could finish: reply only if still registered.
            if done.lock().ok().and_then(|mut t| t.remove(&task_key)).is_some() { reply(&rid, tool_result(outcome)); }
        });
        running.insert(key, handle.abort_handle());
    }
    // Host closed stdin: stop any work still waiting on a remote decision.
    if let Ok(t) = tasks.lock() { t.values().for_each(AbortHandle::abort); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn info() -> Info { Info { name: "t", version: "0", instructions: "i" } }
    #[test]
    fn initialize_negotiates_known_versions_and_never_echoes_unknown_ones() {
        let tools = vec![json!({"name":"a"})];
        let ok = route(&info(), &tools, "initialize", &json!({"protocolVersion":"2025-06-18"})).unwrap().unwrap();
        assert_eq!(ok["protocolVersion"], "2025-06-18");
        let other = route(&info(), &tools, "initialize", &json!({"protocolVersion":"1999-01-01"})).unwrap().unwrap();
        assert!(crate::PROTOCOLS.contains(&other["protocolVersion"].as_str().unwrap()));
        assert_eq!(ok["capabilities"]["tools"]["listChanged"], false);
        assert_eq!(route(&info(), &tools, "tools/list", &json!({})).unwrap().unwrap()["tools"], json!(tools));
        assert!(route(&info(), &tools, "tools/call", &json!({})).is_none());
    }
    #[test]
    fn tool_failures_are_results_not_protocol_errors() {
        assert_eq!(tool_result(Err("denied".into()))["isError"], true);
        let ok = tool_result(Ok(json!({"a":1})));
        assert_eq!(ok["isError"], false);
        assert_eq!(ok["structuredContent"], json!({"a":1}));
    }
}

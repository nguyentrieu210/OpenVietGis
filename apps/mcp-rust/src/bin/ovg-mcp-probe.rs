//! Operator probe, native replacement for `apps/mcp/live_probe.py`: launches the local
//! `ovg-mcp-live` stdio server with the pairing variables, calls ONE tool and prints only
//! `{"is_error":..,"structured_content":..}`. It never prints pairing secrets.
//! Usage: ovg-mcp-probe TOOL [JSON_OBJECT_ARGUMENTS]; env OVG_BRIDGE_BASE, OVG_BRIDGE_SESSION,
//! OVG_BRIDGE_TOKEN (+ OVG_BRIDGE_DEV=1 for the loopback fixture); OVG_MCP_LIVE_BIN overrides the
//! server path (default: `ovg-mcp-live` next to this executable). UNVERIFIED: not compiled or run.
use serde_json::{json, Value};
use std::{io::{BufRead, BufReader, Write}, process::{Command, Stdio}, sync::mpsc, time::Duration};

fn recv(rx: &mpsc::Receiver<String>, id: u64) -> Result<Value, Box<dyn std::error::Error>> {
    loop {
        // 43 s bridge wait + approval latency; a silent server is a failure, never a hang.
        let line = rx.recv_timeout(Duration::from_secs(90)).map_err(|_| "no response from ovg-mcp-live")?;
        let v: Value = serde_json::from_str(&line)?;
        if v["id"] == json!(id) { return Ok(v); }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let tool = args.next().ok_or("usage: ovg-mcp-probe TOOL [JSON_OBJECT_ARGUMENTS]")?;
    let arguments: Value = serde_json::from_str(&args.next().unwrap_or_else(|| "{}".into()))?;
    if !arguments.is_object() || args.next().is_some() { return Err("arguments must be one JSON object".into()); }
    let exe = match std::env::var_os("OVG_MCP_LIVE_BIN") {
        Some(p) => p.into(),
        None => std::env::current_exe()?.with_file_name(format!("ovg-mcp-live{}", std::env::consts::EXE_SUFFIX)),
    };
    let mut command = Command::new(exe);
    command.env_clear().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    for k in ["OVG_BRIDGE_BASE", "OVG_BRIDGE_SESSION", "OVG_BRIDGE_TOKEN"] {
        command.env(k, std::env::var(k).map_err(|_| format!("{k} is required"))?);
    }
    for k in ["OVG_BRIDGE_DEV", "PATH", "SystemRoot", "HOME"] {
        if let Ok(v) = std::env::var(k) { command.env(k, v); }
    }
    let mut child = command.spawn()?;
    let mut stdin = child.stdin.take().ok_or("stdin unavailable")?;
    let stdout = child.stdout.take().ok_or("stdout unavailable")?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || { for line in BufReader::new(stdout).lines().map_while(Result::ok) { if tx.send(line).is_err() { break; } } });
    let outcome = (|| -> Result<Value, Box<dyn std::error::Error>> {
        let send = |stdin: &mut std::process::ChildStdin, v: Value| -> std::io::Result<()> { writeln!(stdin, "{v}").and_then(|_| stdin.flush()) };
        send(&mut stdin, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"ovg-mcp-probe","version":env!("CARGO_PKG_VERSION")}}}))?;
        recv(&rx, 1)?;
        send(&mut stdin, json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
        send(&mut stdin, json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":tool,"arguments":arguments}}))?;
        let reply = recv(&rx, 2)?;
        if reply.get("error").is_some() { return Err(format!("protocol error {}", reply["error"]["code"]).into()); }
        Ok(json!({"is_error":reply["result"]["isError"]==true,"structured_content":reply["result"]["structuredContent"]}))
    })();
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    println!("{}", outcome?);
    Ok(())
}

//! Test-only process stub. Not included in the Desktop Tauri bundle.
use serde_json::{json, Value};
use std::io::{Read, Write};
fn main() {
    let mut input = std::io::stdin().lock();
    let mut out = std::io::stdout().lock();
    loop {
        let mut header = [0u8; 4];
        if input.read_exact(&mut header).is_err() {
            break;
        }
        let n = u32::from_be_bytes(header) as usize;
        if n > 65536 || n == 0 {
            break;
        }
        let mut body = vec![0; n];
        if input.read_exact(&mut body).is_err() {
            break;
        }
        let Ok(value) = serde_json::from_slice::<Value>(&body) else {
            break;
        };
        let id = value["id"].as_u64().unwrap_or(0);
        let kind = value["command"]["kind"].as_str().unwrap_or("");
        if std::env::var_os("OVG_BRIDGE_BAD_REPLY").is_some() {
            let bytes = serde_json::to_vec(
                &json!({"version":1,"id":id+1,"outcome":{"status":"ok","data":{"kind":"status"}}}),
            )
            .unwrap();
            out.write_all(&(bytes.len() as u32).to_be_bytes()).unwrap();
            out.write_all(&bytes).unwrap();
            out.flush().unwrap();
            continue;
        }
        let data = match kind {
            "status" => {
                json!({"kind":"status","can_edit":true,"layers":["00000000-0000-0000-0000-000000000001"]})
            }
            "inspect" => json!({"kind":"intent","intent":{"state":"queued","edits":[]}}),
            "close" | "lock" => json!({"kind":"closed"}),
            _ => json!({"kind":"done"}),
        };
        let bytes =
            serde_json::to_vec(&json!({"version":1,"id":id,"outcome":{"status":"ok","data":data}}))
                .unwrap();
        out.write_all(&(bytes.len() as u32).to_be_bytes()).unwrap();
        out.write_all(&bytes).unwrap();
        out.flush().unwrap();
        if matches!(kind, "close" | "lock") {
            break;
        }
    }
}

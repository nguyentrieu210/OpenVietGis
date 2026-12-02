//! Test-only process stub. Not included in the Desktop Tauri bundle.
use serde_json::{json, Value};
use std::io::{Read, Write};
use uuid::Uuid;
fn main() {
    let slot: Uuid = std::env::args()
        .nth(2)
        .and_then(|arg| arg.parse().ok())
        .unwrap_or_default();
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
        if slot.get_version_num() == 1 {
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
            "unlink" if slot.get_version_num() == 2 => json!({"kind":"done"}),
            "close" | "lock" | "unlink" => json!({"kind":"closed"}),
            _ => json!({"kind":"done"}),
        };
        let bytes =
            serde_json::to_vec(&json!({"version":1,"id":id,"outcome":{"status":"ok","data":data}}))
                .unwrap();
        out.write_all(&(bytes.len() as u32).to_be_bytes()).unwrap();
        out.write_all(&bytes).unwrap();
        out.flush().unwrap();
        if kind == "unlink" {
            // Model the host doing bounded cleanup after the parent closes the protocol pipes.
            let mut tail = [0u8; 1];
            if input.read(&mut tail).unwrap() == 0 {
                let marker = std::env::temp_dir().join(format!("ovg-bridge-unlink-{slot}"));
                std::fs::write(marker, b"finished").unwrap();
            }
            break;
        }
        if matches!(kind, "close" | "lock") {
            break;
        }
    }
}

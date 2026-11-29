use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const CAD_PIN: &str = "3e738a2447d0cccf196f3b0f81823cd6a3e1d62d";
const MAX_BINARY: u64 = 512 * 1024 * 1024;
const MAX_REPLY: usize = 4 * 1024 * 1024;
const MAX_STDERR: usize = 1024 * 1024;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    source_revision: String,
    sha256: String,
}

fn binary_name() -> &'static str {
    if cfg!(windows) {
        "OpenCADStudio.exe"
    } else {
        "OpenCADStudio"
    }
}

fn git(source: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(source)
        .args(args)
        .output()
        .map_err(|error| format!("run git: {error}"))?;
    if !output.status.success() {
        return Err(format!("git {} failed", args.join(" ")));
    }
    String::from_utf8(output.stdout)
        .map(|text| text.trim().to_owned())
        .map_err(|error| error.to_string())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file =
        fs::File::open(path).map_err(|error| format!("open {}: {error}", path.display()))?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(format!("{:x}", digest.finalize()))
}

pub fn package(source: &Path, binary: &Path, resource_root: &Path) -> Result<(), String> {
    if git(source, &["rev-parse", "HEAD"])? != CAD_PIN {
        return Err("CAD revision mismatch".to_owned());
    }
    if !git(source, &["status", "--porcelain", "--untracked-files=no"])?.is_empty() {
        return Err("CAD tracked source differs from pinned revision".to_owned());
    }
    let metadata =
        fs::symlink_metadata(binary).map_err(|error| format!("binary metadata: {error}"))?;
    if metadata.file_type().is_symlink()
        || !metadata.is_file()
        || metadata.len() == 0
        || metadata.len() > MAX_BINARY
    {
        return Err("invalid CAD binary".to_owned());
    }
    let output = resource_root.join("native-cad");
    fs::create_dir(&output).map_err(|error| format!("create {}: {error}", output.display()))?;
    let packaged = output.join(binary_name());
    fs::copy(binary, &packaged).map_err(|error| format!("copy CAD binary: {error}"))?;
    let manifest = Manifest {
        source_revision: CAD_PIN.to_owned(),
        sha256: sha256_file(&packaged)?,
    };
    let json = serde_json::to_vec(&manifest).map_err(|error| error.to_string())?;
    fs::write(
        output.join("manifest.json"),
        [json.as_slice(), b"\n"].concat(),
    )
    .map_err(|error| error.to_string())?;
    fs::copy(source.join("LICENSE"), output.join("LICENSE"))
        .map_err(|error| format!("copy CAD license: {error}"))?;
    fs::write(
        output.join("SOURCE.txt"),
        format!("https://github.com/nguyentrieu210/OpenVietCAD/tree/{CAD_PIN}\n"),
    )
    .map_err(|error| error.to_string())?;
    Ok(())
}

fn read_bounded<R: Read>(mut reader: R, limit: usize) -> io::Result<(Vec<u8>, bool)> {
    let mut bytes = Vec::new();
    let mut exceeded = false;
    let mut buffer = [0_u8; 8192];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        let remaining = limit.saturating_sub(bytes.len());
        bytes.extend_from_slice(&buffer[..count.min(remaining)]);
        exceeded |= count > remaining;
    }
    Ok((bytes, exceeded))
}

fn restricted_env(command: &mut Command, temp: &Path) {
    command.env_clear();
    for key in ["PATH", "SystemRoot", "WINDIR", "COMSPEC", "LANG", "LC_ALL"] {
        if let Some(value) = env::var_os(key) {
            command.env(key, value);
        }
    }
    for key in [
        "HOME",
        "USERPROFILE",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
        "TMPDIR",
    ] {
        command.env(key, temp);
    }
}

fn handshake(binary: &Path) -> Result<(), String> {
    let temp = tempfile::tempdir().map_err(|error| error.to_string())?;
    let mut command = Command::new(binary);
    command
        .arg("--serve")
        .current_dir(temp.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    restricted_env(&mut command, temp.path());
    let mut child = command
        .spawn()
        .map_err(|error| format!("launch CAD engine: {error}"))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "missing engine stdin".to_owned())?;
    stdin
        .write_all(b"{\"protocol\":1,\"op\":\"state\"}\n")
        .map_err(|error| error.to_string())?;
    drop(stdin);
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "missing engine stdout".to_owned())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "missing engine stderr".to_owned())?;
    let stdout_thread = thread::spawn(move || read_bounded(stdout, MAX_REPLY));
    let stderr_thread = thread::spawn(move || read_bounded(stderr, MAX_STDERR));

    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("CAD engine handshake timed out".to_owned());
        }
        thread::sleep(Duration::from_millis(25));
    };
    let (stdout, stdout_exceeded) = stdout_thread
        .join()
        .map_err(|_| "stdout reader panicked")?
        .map_err(|error| error.to_string())?;
    let _ = stderr_thread
        .join()
        .map_err(|_| "stderr reader panicked")?
        .map_err(|error| error.to_string())?;
    if !status.success() {
        return Err(format!("CAD engine exited with {status}"));
    }
    if stdout_exceeded {
        return Err("CAD engine reply exceeds 4 MiB".to_owned());
    }
    let lines: Vec<_> = stdout
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .collect();
    if lines.len() != 2 {
        return Err("CAD engine must emit exactly ready and state replies".to_owned());
    }
    let ready: serde_json::Value =
        serde_json::from_slice(lines[0]).map_err(|error| error.to_string())?;
    let state: serde_json::Value =
        serde_json::from_slice(lines[1]).map_err(|error| error.to_string())?;
    if ready.get("ok") != Some(&serde_json::Value::Bool(true))
        || ready.get("ready") != Some(&serde_json::Value::Bool(true))
        || state.get("ok") != Some(&serde_json::Value::Bool(true))
        || !state
            .get("document_id")
            .is_some_and(serde_json::Value::is_number)
    {
        return Err("CAD engine ready/state contract mismatch".to_owned());
    }
    Ok(())
}

pub fn verify(resource_root: &Path) -> Result<(), String> {
    let root = resource_root.join("native-cad");
    let manifest_path = root.join("manifest.json");
    let manifest: Manifest = serde_json::from_slice(
        &fs::read(&manifest_path)
            .map_err(|error| format!("read {}: {error}", manifest_path.display()))?,
    )
    .map_err(|error| format!("invalid CAD manifest: {error}"))?;
    if manifest.source_revision != CAD_PIN {
        return Err("CAD manifest revision mismatch".to_owned());
    }
    let binary_path = root.join(binary_name());
    let metadata = fs::symlink_metadata(&binary_path).map_err(|error| error.to_string())?;
    if metadata.file_type().is_symlink()
        || !metadata.is_file()
        || metadata.len() == 0
        || metadata.len() > MAX_BINARY
    {
        return Err("invalid packaged CAD binary".to_owned());
    }
    if sha256_file(&binary_path)? != manifest.sha256 {
        return Err("packaged CAD binary SHA-256 mismatch".to_owned());
    }
    if fs::metadata(root.join("LICENSE"))
        .map_err(|error| error.to_string())?
        .len()
        == 0
    {
        return Err("packaged CAD license is empty".to_owned());
    }
    let expected_source = format!("https://github.com/nguyentrieu210/OpenVietCAD/tree/{CAD_PIN}\n");
    if fs::read_to_string(root.join("SOURCE.txt")).map_err(|error| error.to_string())?
        != expected_source
    {
        return Err("packaged CAD source pointer mismatch".to_owned());
    }
    let binary = fs::canonicalize(binary_path).map_err(|error| error.to_string())?;
    handshake(&binary)
}

#[cfg(test)]
mod tests {
    use super::{Manifest, CAD_PIN, MAX_BINARY, MAX_REPLY};

    #[test]
    fn manifest_is_pinned_and_rejects_unknown_fields() {
        let manifest = serde_json::from_str::<Manifest>(&format!(
            r#"{{"source_revision":"{CAD_PIN}","sha256":"{}"}}"#,
            "a".repeat(64)
        ))
        .unwrap();
        assert_eq!(manifest.source_revision, CAD_PIN);
        assert!(serde_json::from_str::<Manifest>(
            r#"{"source_revision":"x","sha256":"y","extra":true}"#
        )
        .is_err());
    }

    #[test]
    fn protocol_budgets_are_bounded() {
        assert_eq!(MAX_BINARY, 512 * 1024 * 1024);
        assert_eq!(MAX_REPLY, 4 * 1024 * 1024);
    }
}

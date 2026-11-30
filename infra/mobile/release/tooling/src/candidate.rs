use crate::{inventory, valid_hex, Result};
use clap::{Args, ValueEnum};
use fs2::FileExt;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Clone, ValueEnum)]
enum Profile {
    DebugCandidate,
    ReleaseCandidate,
}
#[derive(Args)]
pub struct Candidate {
    #[arg(long)]
    apk: PathBuf,
    #[arg(long)]
    tools: PathBuf,
    #[arg(long)]
    commit: String,
    #[arg(long)]
    out: PathBuf,
    #[arg(long, value_enum)]
    kind: Profile,
    #[arg(long)]
    expected_cert: Option<String>,
}

fn sdk_output(mut cmd: Command) -> Result<String> {
    let mut log = tempfile::tempfile()?;
    cmd.stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log.try_clone()?));
    let status = cmd.status()?;
    log.rewind()?;
    let mut text = String::new();
    log.read_to_string(&mut text)?;
    if !status.success() {
        return Err(format!(
            "{} exited with {status}: {text}",
            cmd.get_program().to_string_lossy()
        )
        .into());
    }
    Ok(text.replace("\r\n", "\n"))
}
fn tool(tools: &Path, name: &str, args: &[&str], apk: &Path) -> Result<String> {
    #[cfg(windows)]
    let mut cmd = if name == "apksigner" {
        let java = std::env::var_os("JAVA_HOME")
            .map(|p| PathBuf::from(p).join("bin/java.exe"))
            .unwrap_or_else(|| "java.exe".into());
        let mut c = Command::new(java);
        c.arg("-jar").arg(tools.join("lib/apksigner.jar"));
        c
    } else {
        Command::new(tools.join(format!("{name}.exe")))
    };
    #[cfg(not(windows))]
    let mut cmd = Command::new(tools.join(name));
    cmd.args(args).arg(apk);
    sdk_output(cmd)
}
fn package(badging: &str) -> Result<(&str, &str)> {
    let line = badging
        .lines()
        .find_map(|l| l.strip_prefix("package: name='"))
        .ok_or("missing application ID")?;
    let (id, rest) = line
        .split_once("' versionCode='")
        .ok_or("invalid package")?;
    let (code, rest) = rest
        .split_once("' versionName='")
        .ok_or("missing version name")?;
    let (version, _) = rest.split_once('\'').ok_or("invalid version name")?;
    if id != inventory::PACKAGE || code.is_empty() || version.is_empty() {
        return Err("unexpected application ID or version".into());
    }
    Ok((code, version))
}
fn signers(signature: &str) -> Result<Vec<&str>> {
    let certs: Vec<_> = signature
        .lines()
        .filter_map(|s| {
            s.split_once("certificate SHA-256 digest: ")
                .map(|p| p.1.trim())
        })
        .collect();
    if certs.is_empty()
        || certs
            .iter()
            .any(|c| c.len() != 64 || !c.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err("missing or invalid signer digest".into());
    }
    Ok(certs)
}
fn publish(out: &Path, logs: [(&str, String); 5]) -> Result<()> {
    fs::create_dir_all(out)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(out.join(".apk-evidence.lock"))?;
    FileExt::lock_exclusive(&lock)?;
    let stage = tempfile::tempdir_in(out)?;
    for (name, body) in &logs {
        fs::write(stage.path().join(name), body)?;
    }
    // Readers use the JSON report as the commit marker. A failed write leaves
    // either the old intact set or no report claiming that a mixed set passed.
    match fs::remove_file(out.join("apk-report.json")) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    for (name, _) in logs {
        fs::rename(stage.path().join(name), out.join(name))?;
    }
    Ok(())
}
pub fn run(a: Candidate) -> Result<()> {
    if !valid_hex(&a.commit, 40) {
        return Err("invalid candidate commit".into());
    }
    let basename = a
        .apk
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or("invalid APK filename")?;
    if basename.contains(['\r', '\n']) {
        return Err("invalid APK filename".into());
    }
    let scratch = tempfile::tempdir()?;
    let apk = scratch.path().join(basename);
    let size = fs::copy(&a.apk, &apk)?;
    // Verify one immutable input copy with every SDK tool and the Rust reader.
    let alignment = tool(&a.tools, "zipalign", &["-c", "-P", "16", "-v", "4"], &apk)?;
    let signature = tool(
        &a.tools,
        "apksigner",
        &["verify", "--verbose", "--print-certs"],
        &apk,
    )?;
    let badging = tool(&a.tools, "aapt", &["dump", "badging"], &apk)?;
    let (version_code, version_name) = package(&badging)?;
    let certs = signers(&signature)?;
    let profile = match a.kind {
        Profile::DebugCandidate => "debug-candidate",
        Profile::ReleaseCandidate => {
            if certs.len() != 1
                || !a
                    .expected_cert
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(certs[0]))
                || badging.contains("application-debuggable")
            {
                return Err("release signer/debug mismatch".into());
            }
            "release-candidate"
        }
    };
    let mut digest = Sha256::new();
    io::copy(&mut File::open(&apk)?, &mut digest)?;
    let sha = format!("{:x}", digest.finalize());
    let inventory = inventory::inspect(&apk)?;
    let report = json!({
        "schema": 1, "candidate_sha": a.commit, "profile": profile,
        "release_authorized": false, "apk_sha256": sha, "apk_bytes": size,
        "package": inventory::PACKAGE, "version_code": version_code, "version_name": version_name,
        "signer_sha256": certs, "zipalign_16k": "PASS", "elf_load_alignment": "PASS",
        "runtime_4k_16k": "NOT_TESTED", "native": inventory.native,
        "payload": inventory.payload, "unpacked_bytes": inventory.unpacked_bytes
    });
    publish(
        &a.out,
        [
            ("signature.txt", signature),
            ("zipalign.txt", alignment),
            ("badging.txt", badging),
            ("SHA256SUMS", format!("{sha}  {basename}\n")),
            ("apk-report.json", serde_json::to_string_pretty(&report)?),
        ],
    )
}

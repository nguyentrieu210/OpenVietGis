//! Native replacement for `infra/release/{qualification,image_manifest,deployment_receipt}.py`
//! and the Python heredoc in `.github/workflows/release-images.yml` that assembles
//! `release-images.json` / `release-qualification.json`.
//!
//! UNVERIFIED: written without compiling. Evidence only; never release approval.
//! No registry, Docker daemon mutation, network or migration is initiated; the only
//! subprocess is the read-only `docker ps|inspect|image inspect` the Python tool ran.

use crate::args;
use ovg_pyjson::{self as pyjson, same, J};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

type Result<T> = std::result::Result<T, String>;

pub const ROLES: [&str; 4] = ["api", "web", "migrate", "postgres"];
const DOCKER_TIMEOUT: Duration = Duration::from_secs(30);

fn lower_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
}

pub fn is_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(lower_hex)
}

pub fn is_digest(value: &str) -> bool {
    value
        .strip_prefix("sha256:")
        .is_some_and(|hex| hex.len() == 64 && hex.bytes().all(lower_hex))
}

fn repo_part(value: &str) -> bool {
    let mut bytes = value.bytes();
    match bytes.next() {
        Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit() => {}
        _ => return false,
    }
    bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-'))
}

pub fn is_repository(value: &str) -> bool {
    value
        .split_once('/')
        .is_some_and(|(owner, name)| repo_part(owner) && repo_part(name))
}

pub fn is_project(value: &str) -> bool {
    let mut bytes = value.bytes();
    match bytes.next() {
        Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit() => {}
        _ => return false,
    }
    value.len() <= 63
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

fn interval_ok(started: i64, completed: i64) -> bool {
    started > 0
        && completed
            .checked_sub(started)
            .is_some_and(|span| (0..=86_400).contains(&span))
}

pub fn build_record(
    role: &str,
    source_sha: &str,
    digest: &str,
    started: i64,
    completed: i64,
    run_id: &str,
    attempt: i64,
) -> Result<J> {
    if !ROLES.contains(&role) {
        return Err("Unknown image role".into());
    }
    if !is_sha(source_sha) {
        return Err("Invalid source SHA".into());
    }
    if !is_digest(digest) {
        return Err("Invalid image digest".into());
    }
    if !interval_ok(started, completed) {
        return Err("Invalid build interval".into());
    }
    if run_id.is_empty()
        || run_id.len() > 24
        || !run_id.bytes().all(|b| b.is_ascii_digit())
        || attempt < 1
    {
        return Err("Invalid run identity".into());
    }
    Ok(J::obj(vec![
        ("schema", J::i(1)),
        ("phase", J::s("build_publish")),
        ("role", J::s(role)),
        ("source_sha", J::s(source_sha)),
        ("image_digest", J::s(digest)),
        ("started_unix", J::i(started)),
        ("completed_unix", J::i(completed)),
        ("duration_seconds", J::i(completed - started)),
        ("run_id", J::s(run_id)),
        ("attempt", J::i(attempt)),
        (
            "method",
            J::s("Wall time around the single BuildKit build-and-publish action; includes attestations."),
        ),
        ("release_approval", J::Bool(false)),
    ]))
}

/// `records` maps each role to its build record, in the order it should be re-emitted.
pub fn combine(manifest: &J, records: &J, run_id: &str, attempt: i64) -> Result<J> {
    let entries = records
        .as_object()
        .ok_or("Expected all role qualifications")?;
    if entries.len() != ROLES.len() || !ROLES.iter().all(|role| records.get(role).is_some()) {
        return Err("Expected all role qualifications".into());
    }
    let source_sha = manifest
        .get("source_sha")
        .and_then(J::as_str)
        .ok_or("Invalid manifest source SHA")?;
    for (role, row) in entries {
        let image_ref = manifest
            .get("images")
            .and_then(|images| images.get(role))
            .and_then(|image| image.get("ref"))
            .and_then(J::as_str)
            .ok_or("Invalid image reference in manifest")?;
        let digest = image_ref
            .split_once('@')
            .map(|(_, digest)| digest)
            .ok_or("Invalid image reference in manifest")?;
        let started = row
            .get("started_unix")
            .and_then(J::as_i64)
            .ok_or("Invalid build interval")?;
        let completed = row
            .get("completed_unix")
            .and_then(J::as_i64)
            .ok_or("Invalid build interval")?;
        let expected = build_record(
            role, source_sha, digest, started, completed, run_id, attempt,
        )?;
        if !same(row, &expected) {
            return Err("Qualification does not match this source, role and run".into());
        }
    }
    Ok(J::obj(vec![
        ("schema", J::i(1)),
        ("source_sha", J::s(source_sha)),
        ("roles", records.clone()),
        ("release_approval", J::Bool(false)),
    ]))
}

/// Validated `role -> digest-pinned reference`, in `ROLES` order.
pub type Images = Vec<(&'static str, String)>;

pub fn validate(manifest: &J, repository: &str, candidate: &str) -> Result<Images> {
    if !is_repository(repository) || !is_sha(candidate) {
        return Err("Invalid trusted repository or candidate SHA".into());
    }
    let mut keys = manifest.keys().ok_or("Invalid manifest fields")?;
    keys.sort_unstable();
    if keys != ["images", "platform", "repository", "schema", "source_sha"] {
        return Err("Invalid manifest fields".into());
    }
    if manifest.get("schema").and_then(J::as_i64) != Some(1)
        || manifest.get("source_sha").and_then(J::as_str) != Some(candidate)
        || manifest.get("repository").and_then(J::as_str) != Some(repository)
        || manifest.get("platform").and_then(J::as_str) != Some("linux/amd64")
    {
        return Err("Unexpected candidate, repository or platform".into());
    }
    let images = manifest
        .get("images")
        .ok_or("Expected exactly four image roles")?;
    let mut role_keys = images.keys().ok_or("Expected exactly four image roles")?;
    role_keys.sort_unstable();
    let mut expected_roles = ROLES.to_vec();
    expected_roles.sort_unstable();
    if role_keys != expected_roles {
        return Err("Expected exactly four image roles".into());
    }
    let mut result: Images = Vec::new();
    for role in ROLES {
        let row = images
            .get(role)
            .ok_or_else(|| format!("Invalid receipt for {role}"))?;
        let mut row_keys = row
            .keys()
            .ok_or_else(|| format!("Invalid receipt for {role}"))?;
        row_keys.sort_unstable();
        if row_keys != ["ref", "source_sha"] {
            return Err(format!("Invalid receipt for {role}"));
        }
        let prefix = format!("ghcr.io/{repository}-{role}@");
        let trusted = row.get("source_sha").and_then(J::as_str) == Some(candidate)
            && row.get("ref").and_then(J::as_str).is_some_and(|reference| {
                reference
                    .strip_prefix(prefix.as_str())
                    .is_some_and(is_digest)
            });
        if !trusted {
            return Err(format!("Untrusted or mutable image reference for {role}"));
        }
        let reference = row.get("ref").and_then(J::as_str).unwrap_or_default();
        result.push((role, reference.to_owned()));
    }
    let mut digests: Vec<&str> = result
        .iter()
        .filter_map(|(_, reference)| reference.split('@').nth(1))
        .collect();
    digests.sort_unstable();
    digests.dedup();
    if digests.len() != ROLES.len() {
        return Err("Duplicate role digests".into());
    }
    Ok(result)
}

fn image_of<'a>(images: &'a Images, role: &str) -> Option<&'a str> {
    images
        .iter()
        .find(|(name, _)| *name == role)
        .map(|(_, reference)| reference.as_str())
}

pub fn compose_env(images: &Images) -> String {
    images
        .iter()
        .map(|(role, reference)| format!("OVG_{}_IMAGE={reference}\n", role.to_uppercase()))
        .collect()
}

pub fn compose_override(images: &Images) -> String {
    let mut lines = vec![
        "# Generated digest-only candidate; not release approval.".to_owned(),
        "services:".to_owned(),
    ];
    for (role, reference) in images {
        lines.push(format!("  {role}:"));
        lines.push("    build: !reset null".to_owned());
        lines.push(format!("    image: {reference}"));
        lines.push("    pull_policy: never".to_owned());
    }
    lines.join("\n") + "\n"
}

pub fn verify_compose(config: &J, images: &Images) -> Result<()> {
    let services = config
        .get("services")
        .and_then(J::as_object)
        .ok_or("Expected Rust-live service roles in resolved Compose")?;
    if !ROLES
        .iter()
        .all(|role| services.iter().any(|(name, _)| name == role))
    {
        return Err("Expected Rust-live service roles in resolved Compose".into());
    }
    if services.iter().any(|(name, _)| name == "api-rust") {
        return Err("Hybrid fixture is not the Rust-live deployment profile".into());
    }
    for (role, service) in services {
        if service.as_object().is_none() || service.get("build").is_some_and(J::truthy) {
            return Err(format!("Local build is still enabled for {role}"));
        }
        if let Some(pinned) = image_of(images, role) {
            if service.get("image").and_then(J::as_str) != Some(pinned)
                || service.get("pull_policy").and_then(J::as_str) != Some("never")
            {
                return Err(format!("Resolved Compose does not pin {role}"));
            }
        }
    }
    Ok(())
}

/// Run a read-only command with a hard timeout; stdout only, stderr discarded.
fn run_capture(program: &str, arguments: &[String]) -> Result<(bool, String)> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("Unable to start {program}: {error}"))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or("Unable to capture command output")?;
    let reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = stdout.read_to_end(&mut buffer);
        buffer
    });
    let deadline = Instant::now() + DOCKER_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Command '{program}' timed out after 30 seconds"));
            }
            Err(error) => return Err(format!("Unable to wait for {program}: {error}")),
        }
    };
    let bytes = reader
        .join()
        .map_err(|_| "Command output reader failed".to_owned())?;
    Ok((
        status.success(),
        String::from_utf8_lossy(&bytes).into_owned(),
    ))
}

fn docker(arguments: &[&str]) -> Result<String> {
    let owned: Vec<String> = arguments.iter().map(|s| (*s).to_owned()).collect();
    let (ok, stdout) = run_capture("docker", &owned)?;
    if ok {
        Ok(stdout)
    } else {
        Err("Unable to inspect deployment metadata".into())
    }
}

fn label(value: &J) -> Option<&J> {
    value.get("Config").and_then(|config| config.get("Labels"))
}

fn single_local_image(reference: &str) -> Result<J> {
    let parsed = pyjson::parse(&docker(&["image", "inspect", reference])?)?;
    match parsed {
        J::Arr(mut items) if items.len() == 1 => Ok(items.remove(0)),
        _ => Err("Unexpected local image result".into()),
    }
}

fn repo_digest_present(image: &J, reference: &str) -> bool {
    image
        .get("RepoDigests")
        .and_then(J::as_array)
        .is_some_and(|digests| digests.iter().any(|d| d.as_str() == Some(reference)))
}

fn platform_and_revision_match(image: &J, candidate: &str) -> bool {
    image.get("Os").and_then(J::as_str) == Some("linux")
        && image.get("Architecture").and_then(J::as_str) == Some("amd64")
        && label(image)
            .and_then(|labels| labels.get("org.opencontainers.image.revision"))
            .and_then(J::as_str)
            == Some(candidate)
}

pub fn verify_local(images: &Images, candidate: &str) -> Result<()> {
    for (role, reference) in images {
        let item = match single_local_image(reference) {
            Ok(item) => item,
            Err(error) if error == "Unexpected local image result" => {
                return Err(format!("Unexpected local image result: {role}"))
            }
            Err(_) => return Err(format!("Required digest not present locally: {role}")),
        };
        if !repo_digest_present(&item, reference) || !platform_and_revision_match(&item, candidate)
        {
            return Err(format!("Digest, architecture or revision mismatch: {role}"));
        }
    }
    Ok(())
}

pub fn verify_running(images: &Images, candidate: &str, project: &str) -> Result<()> {
    if !is_project(project) {
        return Err("An explicit trusted Compose project is required".into());
    }
    let filter = format!("label=com.docker.compose.project={project}");
    let listing = docker(&[
        "ps",
        "--all",
        "--filter",
        filter.as_str(),
        "--format",
        "{{.ID}}",
    ])?;
    let ids: Vec<&str> = listing.lines().collect();
    if ids.is_empty()
        || ids.len() > 256
        || ids
            .iter()
            .any(|id| !(12..=64).contains(&id.len()) || !id.bytes().all(lower_hex))
    {
        return Err("Missing or unbounded deployment container inventory".into());
    }
    let mut inspect_args = vec!["inspect"];
    inspect_args.extend(ids.iter().copied());
    let containers = match pyjson::parse(&docker(&inspect_args)?)? {
        J::Arr(items) => items,
        _ => return Err("Malformed deployment container inventory".into()),
    };
    for role in ["api", "web"] {
        let matching: Vec<&J> = containers
            .iter()
            .filter(|container| {
                let labels = label(container);
                labels
                    .and_then(|l| l.get("com.docker.compose.project"))
                    .and_then(J::as_str)
                    == Some(project)
                    && labels
                        .and_then(|l| l.get("com.docker.compose.service"))
                        .and_then(J::as_str)
                        == Some(role)
            })
            .collect();
        if matching.len() != 1 {
            return Err(format!(
                "Expected exactly one retained container for {role}"
            ));
        }
        let container = matching[0];
        let state = container.get("State");
        let healthy = state.and_then(|s| s.get("Running")).is_some_and(J::is_true)
            && state.and_then(|s| s.get("Status")).and_then(J::as_str) == Some("running")
            && state
                .and_then(|s| s.get("Health"))
                .and_then(|h| h.get("Status"))
                .and_then(J::as_str)
                == Some("healthy");
        if !healthy {
            return Err(format!("No healthy running receipt for {role}"));
        }
        let pinned =
            image_of(images, role).ok_or_else(|| format!("Missing local digest for {role}"))?;
        let image =
            single_local_image(pinned).map_err(|_| format!("Missing local digest for {role}"))?;
        let same_image_id = match (
            container.get("Image").and_then(J::as_str),
            image.get("Id").and_then(J::as_str),
        ) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        let same_config_image = container
            .get("Config")
            .and_then(|c| c.get("Image"))
            .and_then(J::as_str)
            == Some(pinned);
        if !same_image_id
            || !same_config_image
            || !repo_digest_present(&image, pinned)
            || !platform_and_revision_match(&image, candidate)
        {
            return Err(format!("Running image/digest/source mismatch for {role}"));
        }
    }
    Ok(())
}

fn read_json_file(path: &Path) -> Result<J> {
    let text = fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    pyjson::parse(&text)
}

fn write_json_file(path: &Path, value: &J) -> Result<()> {
    fs::write(path, pyjson::dumps(value) + "\n")
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// `infra/release/qualification.py`
pub fn qualify(argv: &[String]) -> i32 {
    let run = || -> Result<()> {
        let parsed = args::parse(
            argv,
            &[
                "role",
                "source-sha",
                "digest",
                "run-id",
                "started",
                "attempt",
                "output",
            ],
            &[],
        )?;
        let record = build_record(
            parsed.req("role")?,
            parsed.req("source-sha")?,
            parsed.req("digest")?,
            parsed.req_i64("started")?,
            now_unix(),
            parsed.req("run-id")?,
            parsed.req_i64("attempt")?,
        )?;
        write_json_file(&parsed.req_path("output")?, &record)
    };
    match run() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("qualification failed: {error}");
            1
        }
    }
}

/// Replaces the heredoc in release-images.yml: assemble the manifest from the four
/// per-role receipts, write it, then combine and write the qualification evidence.
pub fn assemble(argv: &[String]) -> i32 {
    let run = || -> Result<()> {
        let parsed = args::parse(
            argv,
            &[
                "receipts-dir",
                "source-sha",
                "repository",
                "run-id",
                "attempt",
                "manifest-out",
                "qualification-out",
            ],
            &[],
        )?;
        let receipts = Path::new(parsed.opt("receipts-dir").unwrap_or("receipts"));
        let source_sha = parsed.req("source-sha")?;
        let mut images = Vec::new();
        let mut records = Vec::new();
        for role in ROLES {
            let folder = receipts.join(format!("receipt-{role}"));
            images.push((
                role.to_owned(),
                read_json_file(&folder.join("receipt.json"))?,
            ));
            records.push((
                role.to_owned(),
                read_json_file(&folder.join("qualification.json"))?,
            ));
        }
        let manifest = J::obj(vec![
            ("schema", J::i(1)),
            ("source_sha", J::s(source_sha)),
            (
                "repository",
                J::Str(parsed.req("repository")?.to_lowercase()),
            ),
            ("platform", J::s("linux/amd64")),
            ("images", J::Obj(images)),
        ]);
        write_json_file(
            Path::new(parsed.opt("manifest-out").unwrap_or("release-images.json")),
            &manifest,
        )?;
        let qualification = combine(
            &manifest,
            &J::Obj(records),
            parsed.req("run-id")?,
            parsed.req_i64("attempt")?,
        )?;
        write_json_file(
            Path::new(
                parsed
                    .opt("qualification-out")
                    .unwrap_or("release-qualification.json"),
            ),
            &qualification,
        )
    };
    match run() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("release assembly failed: {error}");
            1
        }
    }
}

/// `infra/release/image_manifest.py`
pub fn image_manifest(argv: &[String]) -> i32 {
    let parsed = match args::parse(argv, &["repository", "candidate", "format", "project"], &[]) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let (Some(manifest_path), Some(repository), Some(candidate)) = (
        parsed.positional.first(),
        parsed.opt("repository"),
        parsed.opt("candidate"),
    ) else {
        eprintln!("error: manifest, --repository and --candidate are required");
        return 2;
    };
    let format = parsed.opt("format").unwrap_or("compose");
    if ![
        "compose",
        "env",
        "refs",
        "verify-compose",
        "verify-local",
        "verify-running",
    ]
    .contains(&format)
    {
        eprintln!("error: argument --format: invalid choice: '{format}'");
        return 2;
    }
    let run = || -> Result<()> {
        let images = validate(
            &read_json_file(Path::new(manifest_path))?,
            repository,
            candidate,
        )?;
        match format {
            "compose" => print!("{}", compose_override(&images)),
            "env" => print!("{}", compose_env(&images)),
            "refs" => {
                let refs: Vec<&str> = images
                    .iter()
                    .map(|(_, reference)| reference.as_str())
                    .collect();
                println!("{}", refs.join("\n"));
            }
            "verify-compose" => {
                let mut text = String::new();
                std::io::stdin()
                    .read_to_string(&mut text)
                    .map_err(|error| error.to_string())?;
                verify_compose(&pyjson::parse(&text)?, &images)?;
                println!("Resolved Compose digest pins verified; no builds enabled.");
            }
            "verify-running" => {
                let project = parsed.opt("project").unwrap_or("");
                verify_running(&images, candidate, project)?;
                println!("Running API/web digest, source and container health verified; DB/identity unchanged.");
            }
            _ => {
                verify_local(&images, candidate)?;
                println!("Local image digest, platform and revision labels verified.");
            }
        }
        Ok(())
    };
    match run() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("Invalid image receipt: {error}");
            1
        }
    }
}

/// `infra/release/deployment_receipt.py` (operator-timed rollout observation).
pub fn deployment_observation(argv: &[String]) -> i32 {
    let parsed = match args::parse(
        argv,
        &[
            "repository",
            "candidate",
            "project",
            "started",
            "completed",
            "output",
        ],
        &[],
    ) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let Some(manifest_path) = parsed.positional.first() else {
        eprintln!("error: manifest is required");
        return 2;
    };
    let (Ok(repository), Ok(candidate), Ok(project), Ok(started), Ok(completed), Ok(output)) = (
        parsed.req("repository"),
        parsed.req("candidate"),
        parsed.req("project"),
        parsed.req_i64("started"),
        parsed.req_i64("completed"),
        parsed.req_path("output"),
    ) else {
        eprintln!("error: --repository, --candidate, --project, --started, --completed and --output are required");
        return 2;
    };
    if completed > now_unix() {
        eprintln!("error: Rollout completion cannot be in the future");
        return 2;
    }
    let run = || -> Result<()> {
        let manifest = read_json_file(Path::new(manifest_path))?;
        let images = validate(&manifest, repository, candidate)?;
        if !is_project(project) {
            return Err("Invalid trusted Compose project".into());
        }
        if !interval_ok(started, completed) {
            return Err("Invalid rollout observation interval".into());
        }
        verify_running(&images, candidate, project)?;
        let pinned = |role: &str| J::s(image_of(&images, role).unwrap_or_default());
        let record = J::obj(vec![
            ("schema", J::i(1)),
            ("phase", J::s("deployment_observation")),
            ("source_sha", J::s(candidate)),
            (
                "images",
                J::obj(vec![("api", pinned("api")), ("web", pinned("web"))]),
            ),
            ("started_unix", J::i(started)),
            ("completed_unix", J::i(completed)),
            ("duration_seconds", J::i(completed - started)),
            (
                "method",
                J::s(
                    "Operator-supplied rollout interval; local running digest and health verified.",
                ),
            ),
            ("release_approval", J::Bool(false)),
        ]);
        // Never replace a prior observation or the input manifest.
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&output)
            .map_err(|error| error.to_string())?;
        file.write_all((pyjson::dumps(&record) + "\n").as_bytes())
            .map_err(|error| error.to_string())
    };
    match run() {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("Deployment observation failed: {error}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    fn digest(n: u8) -> String {
        format!("sha256:{}", format!("{n:02x}").repeat(32))
    }

    fn manifest(repository: &str) -> J {
        let image = |role: &str, n: u8| {
            (
                role.to_owned(),
                J::obj(vec![
                    (
                        "ref",
                        J::Str(format!("ghcr.io/{repository}-{role}@{}", digest(n))),
                    ),
                    ("source_sha", J::s(SHA)),
                ]),
            )
        };
        J::obj(vec![
            ("schema", J::i(1)),
            ("source_sha", J::s(SHA)),
            ("repository", J::s(repository)),
            ("platform", J::s("linux/amd64")),
            (
                "images",
                J::Obj(vec![
                    image("api", 1),
                    image("web", 2),
                    image("migrate", 3),
                    image("postgres", 4),
                ]),
            ),
        ])
    }

    #[test]
    fn record_is_identification_only_and_bounded() {
        let record = build_record("api", SHA, &digest(1), 100, 160, "123456789", 1).unwrap();
        assert_eq!(record.get("duration_seconds").unwrap().as_i64(), Some(60));
        assert_eq!(record.get("release_approval"), Some(&J::Bool(false)));
        assert!(build_record("other", SHA, &digest(1), 100, 160, "1", 1).is_err());
        assert!(build_record("api", "abc", &digest(1), 100, 160, "1", 1).is_err());
        assert!(build_record("api", SHA, &digest(1), 100, 100 + 86_401, "1", 1).is_err());
        assert!(build_record("api", SHA, &digest(1), 100, 160, "12a", 1).is_err());
        assert!(build_record("api", SHA, &digest(1), 100, 160, "1", 0).is_err());
    }

    #[test]
    fn manifest_requires_trusted_prefix_exact_roles_and_unique_digests() {
        let value = manifest("owner/repo");
        let images = validate(&value, "owner/repo", SHA).unwrap();
        assert_eq!(images.len(), 4);
        assert!(compose_override(&images).contains("build: !reset null"));
        assert!(compose_env(&images).starts_with("OVG_API_IMAGE=ghcr.io/owner/repo-api@sha256:"));
        assert!(validate(&value, "other/repo", SHA).is_err());
        assert!(validate(&value, "owner/repo", &"f".repeat(40)).is_err());
    }

    #[test]
    fn combine_rejects_mixed_runs_and_missing_roles() {
        let value = manifest("owner/repo");
        let record = |role: &str, n: u8| {
            (
                role.to_owned(),
                build_record(role, SHA, &digest(n), 100, 160, "42", 1).unwrap(),
            )
        };
        let records = J::Obj(vec![
            record("api", 1),
            record("web", 2),
            record("migrate", 3),
            record("postgres", 4),
        ]);
        assert!(combine(&value, &records, "42", 1).is_ok());
        assert!(combine(&value, &records, "43", 1).is_err());
        let partial = J::Obj(vec![record("api", 1)]);
        assert!(combine(&value, &partial, "42", 1).is_err());
    }

    #[test]
    fn compose_verification_rejects_builds_and_hybrid_profile() {
        let images = validate(&manifest("owner/repo"), "owner/repo", SHA).unwrap();
        let service = |role: &str, build: J| {
            (
                role.to_owned(),
                J::obj(vec![
                    ("image", J::Str(image_of(&images, role).unwrap().to_owned())),
                    ("pull_policy", J::s("never")),
                    ("build", build),
                ]),
            )
        };
        let good = J::obj(vec![(
            "services",
            J::Obj(ROLES.iter().map(|role| service(role, J::Null)).collect()),
        )]);
        assert!(verify_compose(&good, &images).is_ok());
        let building = J::obj(vec![(
            "services",
            J::Obj(vec![
                service("api", J::obj(vec![("context", J::s("."))])),
                service("web", J::Null),
                service("migrate", J::Null),
                service("postgres", J::Null),
            ]),
        )]);
        assert!(verify_compose(&building, &images).is_err());
    }

    #[test]
    fn identifier_shapes() {
        assert!(is_repository("a/b-c_d.e"));
        assert!(!is_repository("A/b"));
        assert!(!is_repository("a/b/c"));
        assert!(is_project("ovg_1-x"));
        assert!(!is_project("-bad"));
        assert!(!is_project(&"a".repeat(64)));
    }
}

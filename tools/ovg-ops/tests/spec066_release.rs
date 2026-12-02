//! UNVERIFIED: written without compiling or running.
//!
//! Rust port of `tools/tests/test_spec066_{image_manifest,running_images,deployment_receipt,
//! observability}.py`. Those Python tests loaded `infra/release/*.py` through importlib; these
//! drive the `ovg-ops` binary (`image-manifest`, `deploy-observation`, `release-qualify`,
//! `release-assemble`), which is the native replacement. Pure-function coverage that already lives
//! in `src/release.rs` unit tests (record shape, validate, compose override, identifier shapes)
//! is not repeated; this file adds the CLI-level rejection matrices and the repository
//! structure checks (workflow, Compose, nginx, rules).
//!
//! The Python `monkeypatch(subprocess.run)` doubles become a stub `docker` first on `PATH`
//! (unix only): it logs every call and replays canned `ps`, `inspect` and `image inspect` output,
//! so "never inspects"/"never mutates" assertions read the call log.

use ovg_pyjson::{self as pyjson, J};
use regex::Regex;
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const REPO: &str = "example/openvietgis";
const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const ROLES: [&str; 4] = ["api", "web", "migrate", "postgres"];

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ovg-spec066-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

fn repo_file(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn ops(args: &[&str], stdin: Option<&str>, path_prefix: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ovg-ops"));
    command.args(args);
    if let Some(dir) = path_prefix {
        let old = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![dir.to_path_buf()];
        paths.extend(std::env::split_paths(&old));
        command.env("PATH", std::env::join_paths(paths).expect("PATH"));
    }
    command
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn ovg-ops");
    if let Some(text) = stdin {
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(text.as_bytes())
            .expect("write stdin");
    }
    child.wait_with_output().expect("wait ovg-ops")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn digit(index: usize) -> String {
    index.to_string().repeat(64)
}

fn image_ref(role: &str, index: usize) -> String {
    format!("ghcr.io/{REPO}-{role}@sha256:{}", digit(index))
}

/// Set (`Some`) or remove (`None`) the object member at `path`.
fn edit(value: &mut J, path: &[&str], new: Option<J>) {
    let J::Obj(entries) = value else {
        panic!("not an object")
    };
    if path.len() == 1 {
        match new {
            Some(v) => match entries.iter_mut().find(|(k, _)| k == path[0]) {
                Some(slot) => slot.1 = v,
                None => entries.push((path[0].to_owned(), v)),
            },
            None => entries.retain(|(k, _)| k != path[0]),
        }
        return;
    }
    let child = &mut entries
        .iter_mut()
        .find(|(k, _)| k == path[0])
        .expect("path")
        .1;
    edit(child, &path[1..], new);
}

fn receipt() -> J {
    J::obj(vec![
        ("schema", J::i(1)),
        ("source_sha", J::s(SHA)),
        ("repository", J::s(REPO)),
        ("platform", J::s("linux/amd64")),
        (
            "images",
            J::Obj(
                ROLES
                    .iter()
                    .enumerate()
                    .map(|(i, role)| {
                        (
                            (*role).to_owned(),
                            J::obj(vec![
                                ("ref", J::Str(image_ref(role, i + 1))),
                                ("source_sha", J::s(SHA)),
                            ]),
                        )
                    })
                    .collect(),
            ),
        ),
    ])
}

fn write_manifest(dir: &Path, value: &J) -> String {
    let path = dir.join("release-images.json");
    fs::write(&path, pyjson::dumps(value) + "\n").expect("write manifest");
    path.to_string_lossy().into_owned()
}

fn manifest_cli(manifest: &str, repository: &str, candidate: &str, format: &str) -> Vec<String> {
    [
        "image-manifest",
        manifest,
        "--repository",
        repository,
        "--candidate",
        candidate,
        "--format",
        format,
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect()
}

fn run_manifest(manifest: &str, format: &str, stdin: Option<&str>, stub: Option<&Path>) -> Output {
    let args = manifest_cli(manifest, REPO, SHA, format);
    let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
    ops(&borrowed, stdin, stub)
}

// ----------------------------------------------------------- test_spec066_image_manifest

#[test]
fn exact_digest_manifest_and_inert_compose_override() {
    let dir = scratch("compose");
    let manifest = write_manifest(&dir, &receipt());
    let output = run_manifest(&manifest, "compose", None, None);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    assert_eq!(text.matches("build: !reset null").count(), 4);
    assert_eq!(text.matches("pull_policy: never").count(), 4);
    for (i, role) in ROLES.iter().enumerate() {
        assert!(text.contains(&image_ref(role, i + 1)));
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn rejects_untrusted_mutable_inconsistent_receipts() {
    let dir = scratch("reject");
    let api_ref = format!("ghcr.io/{REPO}-api:latest");
    let other_registry = image_ref("api", 1).replace("ghcr.io", "other.test");
    let duplicate = format!("ghcr.io/{REPO}-api@sha256:{}", digit(2));
    let newline = format!("{}\n    command: evil", image_ref("api", 1));
    type Mutation<'a> = (&'a str, Vec<&'a str>, Option<J>);
    let cases: Vec<Mutation> = vec![
        ("tag", vec!["images", "api", "ref"], Some(J::Str(api_ref))),
        (
            "other_registry",
            vec!["images", "api", "ref"],
            Some(J::Str(other_registry)),
        ),
        ("other_repo", vec!["repository"], Some(J::s("other/repo"))),
        (
            "wrong_sha",
            vec!["images", "api", "source_sha"],
            Some(J::s(&"b".repeat(40))),
        ),
        ("missing_role", vec!["images", "migrate"], None),
        (
            "wrong_platform",
            vec!["platform"],
            Some(J::s("linux/arm64")),
        ),
        (
            "duplicate_digest",
            vec!["images", "api", "ref"],
            Some(J::Str(duplicate)),
        ),
        ("extra_field", vec!["approved"], Some(J::Bool(true))),
        (
            "newline",
            vec!["images", "api", "ref"],
            Some(J::Str(newline)),
        ),
    ];
    for (name, path, new) in cases {
        let mut value = receipt();
        edit(&mut value, &path, new);
        let manifest = write_manifest(&dir, &value);
        for format in ["compose", "env", "refs"] {
            let output = run_manifest(&manifest, format, None, None);
            assert_eq!(output.status.code(), Some(1), "{name}/{format}");
            assert!(
                stderr(&output).starts_with("Invalid image receipt:"),
                "{name}: {}",
                stderr(&output)
            );
            assert!(stdout(&output).is_empty(), "{name}/{format}");
        }
    }
    let _ = fs::remove_dir_all(dir);
}

fn resolved_config(extra: Option<(&str, J)>) -> J {
    let mut services: Vec<(String, J)> = ROLES
        .iter()
        .enumerate()
        .map(|(i, role)| {
            (
                (*role).to_owned(),
                J::obj(vec![
                    ("image", J::Str(image_ref(role, i + 1))),
                    ("pull_policy", J::s("never")),
                ]),
            )
        })
        .collect();
    if let Some((name, value)) = extra {
        services.push((name.to_owned(), value));
    }
    J::obj(vec![("services", J::Obj(services))])
}

#[test]
fn resolved_compose_rejects_hybrid_or_any_build() {
    let dir = scratch("verify-compose");
    let manifest = write_manifest(&dir, &receipt());
    let verify = |config: &J| {
        run_manifest(
            &manifest,
            "verify-compose",
            Some(&pyjson::dumps(config)),
            None,
        )
    };

    let good = verify(&resolved_config(None));
    assert!(good.status.success(), "{}", stderr(&good));
    assert_eq!(
        stdout(&good),
        "Resolved Compose digest pins verified; no builds enabled.\n"
    );

    let mut building = resolved_config(None);
    edit(
        &mut building,
        &["services", "web", "build"],
        Some(J::obj(vec![("context", J::s("."))])),
    );
    let output = verify(&building);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("build"), "{}", stderr(&output));

    let hybrid = resolved_config(Some(("api-rust", J::obj(vec![("image", J::s("old"))]))));
    let output = verify(&hybrid);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("Hybrid"), "{}", stderr(&output));

    let mut unpinned = resolved_config(None);
    edit(
        &mut unpinned,
        &["services", "api", "pull_policy"],
        Some(J::s("always")),
    );
    assert_eq!(verify(&unpinned).status.code(), Some(1));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn digest_env_contains_only_the_four_validated_image_pins() {
    let dir = scratch("env");
    let manifest = write_manifest(&dir, &receipt());
    let output = run_manifest(&manifest, "env", None, None);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = stdout(&output);
    let values: Vec<(&str, &str)> = text
        .lines()
        .map(|l| l.split_once('=').expect("KEY=VALUE"))
        .collect();
    let expected: Vec<(String, String)> = ROLES
        .iter()
        .enumerate()
        .map(|(i, role)| {
            (
                format!("OVG_{}_IMAGE", role.to_uppercase()),
                image_ref(role, i + 1),
            )
        })
        .collect();
    assert_eq!(values.len(), 4);
    for (key, value) in &expected {
        assert!(values.contains(&(key.as_str(), value.as_str())), "{key}");
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn release_workflow_is_manual_main_only_and_no_deploy() {
    let text = repo_file(".github/workflows/release-images.yml");
    let trigger = text.split_once("\non:\n").expect("on:").1;
    let keys: BTreeSet<&str> = trigger
        .lines()
        .take_while(|l| l.starts_with(' '))
        .filter(|l| l.starts_with("  ") && !l.starts_with("   "))
        .map(|l| l.trim().trim_end_matches(':'))
        .collect();
    assert_eq!(keys, BTreeSet::from(["workflow_dispatch"]));

    let jobs = text.split_once("\njobs:\n").expect("jobs:").1;
    let job_re = Regex::new(r"(?m)^  ([\w-]+):\s*$").unwrap();
    let ids: BTreeSet<&str> = job_re
        .captures_iter(jobs)
        .map(|c| c.get(1).unwrap().as_str())
        .collect();
    assert_eq!(ids, BTreeSet::from(["build", "receipt"]));
    assert_eq!(
        jobs.matches("\n    if: github.ref == 'refs/heads/main'\n")
            .count(),
        2,
        "both jobs are main-only"
    );

    let role_re = Regex::new(r"(?m)^\s+- role: (\w+)\s*$").unwrap();
    let roles: BTreeSet<&str> = role_re
        .captures_iter(jobs)
        .map(|c| c.get(1).unwrap().as_str())
        .collect();
    assert_eq!(roles, BTreeSet::from(ROLES));
    assert!(jobs.contains("\n    needs: build\n"));

    // The single build step (id: image) pushes with SBOM and max provenance for one platform.
    let step = jobs.split_once("id: image\n").expect("id: image").1;
    let step = step.split("\n      - name:").next().unwrap_or(step);
    for required in [
        "push: true",
        "sbom: true",
        "provenance: mode=max",
        "platforms: linux/amd64",
    ] {
        assert!(step.contains(required), "{required}");
    }
    let tags = step
        .lines()
        .find(|l| l.trim_start().starts_with("tags:"))
        .expect("tags");
    assert!(!tags.contains(":latest"));
}

#[test]
fn rust_release_compose_is_digest_only_and_keeps_db_private() {
    let compose = repo_file("infra/release/docker-compose.rust.yml");
    let start = compose.find("\nservices:\n").expect("services:") + "\nservices:\n".len();
    let end = compose[start..]
        .find("\nvolumes:\n")
        .map_or(compose.len(), |i| start + i);
    let mut blocks: Vec<(String, String)> = Vec::new();
    for line in compose[start..end].lines() {
        if line.starts_with("  ") && !line.starts_with("   ") && line.trim_end().ends_with(':') {
            blocks.push((
                line.trim().trim_end_matches(':').to_owned(),
                "\n".to_owned(),
            ));
        } else if let Some(last) = blocks.last_mut() {
            last.1.push_str(line);
            last.1.push('\n');
        }
    }
    let names: BTreeSet<&str> = blocks.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, BTreeSet::from(ROLES));
    let block = |name: &str| {
        blocks
            .iter()
            .find(|(n, _)| n == name)
            .expect("service")
            .1
            .as_str()
    };
    for (role, body) in &blocks {
        assert!(!body.contains("\n    build:"), "{role}");
        assert!(body.contains("\n    pull_policy: never\n"), "{role}");
        assert!(
            body.contains(&format!(
                "\n    image: ${{OVG_{}_IMAGE:?",
                role.to_uppercase()
            )),
            "{role}"
        );
        assert!(!body.contains("container_name"), "{role}");
        assert!(
            !body.lines().any(|l| l.trim_start().starts_with("- /")),
            "{role}: absolute host volume"
        );
        if role != "web" {
            assert!(!body.contains("\n    ports:"), "{role}");
        }
    }
    assert!(block("web").contains("\n    ports:\n      - \"127.0.0.1:"));
    assert!(block("api").contains("OPENVIETGIS_BIND_ADDR: 0.0.0.0:8000"));
    assert!(!block("api").contains("OPENVIETGIS_MIGRATION_DATABASE_URL"));
    assert!(block("migrate").contains("OPENVIETGIS_MIGRATION_DATABASE_URL"));
    assert!(block("api")
        .contains("\n      migrate:\n        condition: service_completed_successfully"));
    let volumes: BTreeSet<&str> = compose[end..]
        .lines()
        .skip(2) // the empty line before and the `volumes:` header
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|l| {
            assert!(
                l.trim_end().ends_with(':'),
                "named volume must have a null value: {l}"
            );
            l.trim().trim_end_matches(':')
        })
        .collect();
    assert_eq!(volumes, BTreeSet::from(["pgdata", "artifacts"]));
}

#[test]
fn public_proxy_does_not_expose_private_metrics() {
    let nginx = repo_file("infra/prod/nginx.conf");
    assert!(nginx.contains("location = /api/v1/ops/metrics {\n        return 404;"));
    assert!(nginx.contains("proxy_pass http://api:8000/api/;"));
    let docker = repo_file("infra/prod/Dockerfile.web");
    assert!(docker.contains("HEALTHCHECK") && docker.contains("http://127.0.0.1/index.html"));
}

// ------------------------------------------------- test_spec066_observability (build evidence)

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs() as i64
}

#[test]
fn qualification_has_only_identification_and_timing_fields() {
    let dir = scratch("qualify");
    let output_path = dir.join("q.json");
    let started = (now() - 60).to_string();
    let digest = format!("sha256:{}", "b".repeat(64));
    let run = |overrides: &[(&str, &str)]| {
        let mut values = vec![
            ("--role", "api".to_owned()),
            ("--source-sha", SHA.to_owned()),
            ("--digest", digest.clone()),
            ("--started", started.clone()),
            ("--run-id", "123456789".to_owned()),
            ("--attempt", "1".to_owned()),
        ];
        for (flag, value) in overrides {
            values.iter_mut().find(|(f, _)| f == flag).expect("flag").1 = (*value).to_owned();
        }
        let mut args = vec!["release-qualify".to_owned()];
        for (flag, value) in values {
            args.push(flag.to_owned());
            args.push(value);
        }
        args.push("--output".to_owned());
        args.push(output_path.to_string_lossy().into_owned());
        let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
        ops(&borrowed, None, None)
    };

    let ok = run(&[]);
    assert!(ok.status.success(), "{}", stderr(&ok));
    let record = pyjson::parse(&fs::read_to_string(&output_path).unwrap()).unwrap();
    let keys: BTreeSet<&str> = record.keys().unwrap().into_iter().collect();
    assert_eq!(
        keys,
        BTreeSet::from([
            "schema",
            "phase",
            "role",
            "source_sha",
            "image_digest",
            "started_unix",
            "completed_unix",
            "duration_seconds",
            "run_id",
            "attempt",
            "method",
            "release_approval",
        ])
    );
    assert_eq!(record.get("release_approval"), Some(&J::Bool(false)));
    assert!(record.get("duration_seconds").and_then(J::as_i64).unwrap() >= 60);

    let too_old = (now() - 100_000).to_string();
    let future = (now() + 3600).to_string();
    for overrides in [
        [("--source-sha", "main")],
        [("--digest", "api:latest")],
        [("--started", too_old.as_str())],
        [("--started", future.as_str())],
        [("--run-id", "https://token@example.test")],
        [("--attempt", "0")],
        [("--role", "identity")],
    ] {
        let _ = fs::remove_file(&output_path);
        let output = run(&overrides);
        assert_eq!(output.status.code(), Some(1), "{overrides:?}");
        assert!(stderr(&output).starts_with("qualification failed:"));
        assert!(
            !output_path.exists(),
            "{overrides:?} must not write evidence"
        );
    }
    let _ = fs::remove_dir_all(dir);
}

fn build_record(role: &str, digest: &str) -> J {
    J::obj(vec![
        ("schema", J::i(1)),
        ("phase", J::s("build_publish")),
        ("role", J::s(role)),
        ("source_sha", J::s(SHA)),
        ("image_digest", J::s(digest)),
        ("started_unix", J::i(1000)),
        ("completed_unix", J::i(1060)),
        ("duration_seconds", J::i(60)),
        ("run_id", J::s("123456789")),
        ("attempt", J::i(1)),
        (
            "method",
            J::s("Wall time around the single BuildKit build-and-publish action; includes attestations."),
        ),
        ("release_approval", J::Bool(false)),
    ])
}

fn assemble(dir: &Path, tamper: Option<(&str, Option<J>)>) -> Output {
    let receipts = dir.join("receipts");
    let digest = format!("sha256:{}", "b".repeat(64));
    for role in ROLES {
        let folder = receipts.join(format!("receipt-{role}"));
        fs::create_dir_all(&folder).unwrap();
        let reference = J::obj(vec![
            (
                "ref",
                J::Str(format!("ghcr.io/example/repo-{role}@{digest}")),
            ),
            ("source_sha", J::s(SHA)),
        ]);
        fs::write(folder.join("receipt.json"), pyjson::dumps(&reference)).unwrap();
        let mut record = build_record(role, &digest);
        if let (Some((field, value)), "api") = (&tamper, role) {
            edit(&mut record, &[*field], value.clone());
        }
        fs::write(folder.join("qualification.json"), pyjson::dumps(&record)).unwrap();
    }
    let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let argv = [
        "release-assemble".to_owned(),
        "--receipts-dir".to_owned(),
        receipts.to_string_lossy().into_owned(),
        "--source-sha".to_owned(),
        SHA.to_owned(),
        "--repository".to_owned(),
        "example/repo".to_owned(),
        "--run-id".to_owned(),
        "123456789".to_owned(),
        "--attempt".to_owned(),
        "1".to_owned(),
        "--manifest-out".to_owned(),
        path("release-images.json"),
        "--qualification-out".to_owned(),
        path("release-qualification.json"),
    ];
    let borrowed: Vec<&str> = argv.iter().map(String::as_str).collect();
    ops(&borrowed, None, None)
}

#[test]
fn combined_build_evidence_cannot_mix_sources_runs_or_roles() {
    let dir = scratch("assemble");
    let ok = assemble(&dir, None);
    assert!(ok.status.success(), "{}", stderr(&ok));
    let combined =
        pyjson::parse(&fs::read_to_string(dir.join("release-qualification.json")).unwrap())
            .unwrap();
    assert_eq!(combined.get("release_approval"), Some(&J::Bool(false)));

    let wrong_digest = format!("sha256:{}", "c".repeat(64));
    let tampers: Vec<(&str, J)> = vec![
        ("source_sha", J::s(&"c".repeat(40))),
        ("run_id", J::s("9")),
        ("role", J::s("web")),
        ("image_digest", J::Str(wrong_digest)),
        ("attempt", J::i(2)),
        ("release_approval", J::Bool(true)),
    ];
    for (field, wrong) in tampers {
        let dir = scratch(&format!("assemble-{field}"));
        let output = assemble(&dir, Some((field, Some(wrong))));
        assert_eq!(output.status.code(), Some(1), "{field}");
        assert!(
            stderr(&output).starts_with("release assembly failed:"),
            "{field}"
        );
        assert!(
            !dir.join("release-qualification.json").exists(),
            "{field}: no combined evidence may be written"
        );
        let _ = fs::remove_dir_all(dir);
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn observability_rules_and_build_workflow_preserve_aggregate_scope() {
    let rules = repo_file("infra/observability/spec066.rules.yml");
    for name in [
        "ovg:http_latency:p95_5m",
        "ovg:http_latency:p99_5m",
        "ovg:tile_cache:hit_ratio_5m",
        "ovg:api:resident_memory_bytes",
    ] {
        assert!(rules.contains(&format!("- record: {name}\n")), "{name}");
    }
    for sensitive in [
        "actor",
        "organization",
        "project_id",
        "token",
        "feature_id",
        "route=",
    ] {
        assert!(!rules.contains(sensitive), "{sensitive}");
    }
    let workflow = repo_file(".github/workflows/release-images.yml");
    assert_eq!(
        workflow
            .matches("uses: docker/build-push-action@v6")
            .count(),
        1
    );
    assert!(workflow.contains("sbom: true"));
    assert!(workflow.contains("provenance: mode=max"));
    let clock = workflow.split_once("id: clock\n").expect("id: clock").1;
    assert!(
        clock.trim_start().starts_with("run: "),
        "clock step has a run command"
    );
    // The evidence step is `python3 infra/release/qualification.py` until callers are rewired.
    assert!(
        workflow.contains("infra/release/qualification.py") || workflow.contains("release-qualify"),
        "qualification evidence step"
    );
}

// ------------------------------------------------------- docker-backed (stub on PATH), unix only

#[cfg(unix)]
mod docker_stub {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const SCRIPT: &str = r#"#!/bin/sh
d="$(dirname "$0")"
printf '%s\n' "$*" >> "$d/calls.log"
if [ "$1" = ps ]; then
  cat "$d/ps.txt"
elif [ "$1" = image ] && [ "$2" = inspect ]; then
  f="$d/image-$(printf '%s' "$3" | tr -c 'A-Za-z0-9' '_')"
  if [ -f "$f" ]; then cat "$f"; else exit 1; fi
elif [ "$1" = inspect ]; then
  cat "$d/containers.json"
else
  exit 1
fi
"#;

    pub struct Stub {
        pub dir: PathBuf,
    }

    fn sanitize(reference: &str) -> String {
        reference
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect()
    }

    impl Stub {
        pub fn new(name: &str) -> Stub {
            let dir = scratch(name).join("bin");
            fs::create_dir_all(&dir).unwrap();
            let script = dir.join("docker");
            fs::write(&script, SCRIPT).unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
            Stub { dir }
        }

        pub fn calls(&self) -> Option<String> {
            fs::read_to_string(self.dir.join("calls.log")).ok()
        }

        pub fn install(&self, containers: &[J], local: &[(String, J)]) {
            fs::write(self.dir.join("ps.txt"), "111111111111\n222222222222\n").unwrap();
            fs::write(
                self.dir.join("containers.json"),
                pyjson::dumps(&J::Arr(containers.to_vec())),
            )
            .unwrap();
            for (reference, image) in local {
                fs::write(
                    self.dir.join(format!("image-{}", sanitize(reference))),
                    pyjson::dumps(&J::Arr(vec![image.clone()])),
                )
                .unwrap();
            }
        }
    }

    pub fn running_fixture(project: &str, revision: &str) -> (Vec<J>, Vec<(String, J)>) {
        let mut containers = Vec::new();
        let mut local = Vec::new();
        for (index, role) in [(1usize, "api"), (2, "web")] {
            let reference = image_ref(role, index);
            let id = format!("sha256:{}", digit(index));
            containers.push(J::obj(vec![
                ("Image", J::s(&id)),
                (
                    "State",
                    J::obj(vec![
                        ("Running", J::Bool(true)),
                        ("Status", J::s("running")),
                        ("Health", J::obj(vec![("Status", J::s("healthy"))])),
                    ]),
                ),
                (
                    "Config",
                    J::obj(vec![
                        ("Image", J::s(&reference)),
                        ("Env", J::Arr(vec![J::s("TOKEN=must-never-print")])),
                        (
                            "Labels",
                            J::obj(vec![
                                ("com.docker.compose.project", J::s(project)),
                                ("com.docker.compose.service", J::s(role)),
                            ]),
                        ),
                    ]),
                ),
            ]));
            local.push((
                reference.clone(),
                J::obj(vec![
                    ("Id", J::s(&id)),
                    ("RepoDigests", J::Arr(vec![J::s(&reference)])),
                    ("Os", J::s("linux")),
                    ("Architecture", J::s("amd64")),
                    (
                        "Config",
                        J::obj(vec![(
                            "Labels",
                            J::obj(vec![("org.opencontainers.image.revision", J::s(revision))]),
                        )]),
                    ),
                ]),
            ));
        }
        (containers, local)
    }

    fn call_tokens(stub: &Stub) -> Vec<String> {
        stub.calls()
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    }

    fn all_four_local(revision: &str) -> Vec<(String, J)> {
        ROLES
            .iter()
            .enumerate()
            .map(|(i, role)| {
                let reference = image_ref(role, i + 1);
                let image = J::obj(vec![
                    ("RepoDigests", J::Arr(vec![J::s(&reference)])),
                    ("Os", J::s("linux")),
                    ("Architecture", J::s("amd64")),
                    (
                        "Config",
                        J::obj(vec![(
                            "Labels",
                            J::obj(vec![("org.opencontainers.image.revision", J::s(revision))]),
                        )]),
                    ),
                ]);
                (reference, image)
            })
            .collect()
    }

    #[test]
    fn local_inspection_checks_digest_platform_and_revision() {
        let dir = scratch("local");
        let manifest = write_manifest(&dir, &receipt());
        let stub = Stub::new("local-stub");
        stub.install(&[], &all_four_local(SHA));
        let ok = run_manifest(&manifest, "verify-local", None, Some(&stub.dir));
        assert!(ok.status.success(), "{}", stderr(&ok));
        assert_eq!(
            stdout(&ok),
            "Local image digest, platform and revision labels verified.\n"
        );
        let calls = stub.calls().unwrap();
        assert!(
            calls.lines().all(|l| l.starts_with("image inspect ")),
            "{calls}"
        );

        let stale = Stub::new("local-stale");
        stale.install(&[], &all_four_local(&"b".repeat(40)));
        let bad = run_manifest(&manifest, "verify-local", None, Some(&stale.dir));
        assert_eq!(bad.status.code(), Some(1));
        assert!(stderr(&bad).contains("revision"), "{}", stderr(&bad));

        let absent = Stub::new("local-absent");
        absent.install(&[], &[]);
        let missing = run_manifest(&manifest, "verify-local", None, Some(&absent.dir));
        assert_eq!(missing.status.code(), Some(1));
        let _ = fs::remove_dir_all(dir);
    }

    /// The Python test patched `subprocess.run` to raise `TimeoutExpired`; the native tool kills a
    /// command after 30 s, which needs a real 30 s hang, so this stays opt-in.
    #[test]
    #[ignore = "waits for the 30 second docker inspect timeout"]
    fn local_image_inspect_timeout_fails_closed() {
        let dir = scratch("timeout");
        let manifest = write_manifest(&dir, &receipt());
        let stub = Stub::new("timeout-stub");
        fs::write(stub.dir.join("docker"), "#!/bin/sh\nsleep 120\n").unwrap();
        let output = run_manifest(&manifest, "verify-local", None, Some(&stub.dir));
        assert_eq!(output.status.code(), Some(1));
        assert!(stderr(&output).contains("timed out") || stderr(&output).contains("not present"));
        let _ = fs::remove_dir_all(dir);
    }

    // ------------------------------------------------------- test_spec066_running_images

    const PROJECT: &str = "ovg-staging";

    fn verify_running(manifest: &str, project: Option<&str>, stub: &Stub) -> Output {
        let mut args = manifest_cli(manifest, REPO, SHA, "verify-running");
        if let Some(project) = project {
            args.push("--project".to_owned());
            args.push(project.to_owned());
        }
        let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
        ops(&borrowed, None, Some(&stub.dir))
    }

    #[test]
    fn verify_running_reads_only_app_images_and_never_echoes_env() {
        let dir = scratch("running");
        let manifest = write_manifest(&dir, &receipt());
        let stub = Stub::new("running-stub");
        let (containers, local) = running_fixture(PROJECT, SHA);
        stub.install(&containers, &local);
        let output = verify_running(&manifest, Some(PROJECT), &stub);
        assert!(output.status.success(), "{}", stderr(&output));
        assert_eq!(
            stdout(&output),
            "Running API/web digest, source and container health verified; DB/identity unchanged.\n"
        );
        assert!(!stdout(&output).contains("must-never-print"));
        assert!(!stderr(&output).contains("must-never-print"));
        let tokens = call_tokens(&stub);
        for action in ["up", "pull", "build", "rm", "exec"] {
            assert!(
                !tokens.iter().any(|t| t == action),
                "docker {action} must never run"
            );
        }
        let calls = stub.calls().unwrap();
        assert!(
            !calls.contains(&image_ref("postgres", 4)) && !calls.contains(&image_ref("migrate", 3))
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn running_receipt_rejects_mismatch_or_missing_health() {
        let wrong_digest = format!("sha256:{}", "f".repeat(64));
        let stale = "b".repeat(40);
        type Break = Box<dyn Fn(&mut Vec<J>, &mut Vec<(String, J)>)>;
        let cases: Vec<(&str, Break)> = vec![
            (
                "wrong_digest",
                Box::new(move |c: &mut Vec<J>, _: &mut Vec<(String, J)>| {
                    edit(&mut c[0], &["Image"], Some(J::s(&wrong_digest)))
                }) as Break,
            ),
            (
                "mutable_tag",
                Box::new(|c: &mut Vec<J>, _: &mut Vec<(String, J)>| {
                    edit(&mut c[0], &["Config", "Image"], Some(J::s("api:latest")))
                }) as Break,
            ),
            (
                "unhealthy",
                Box::new(|c: &mut Vec<J>, _: &mut Vec<(String, J)>| {
                    edit(
                        &mut c[0],
                        &["State", "Health", "Status"],
                        Some(J::s("unhealthy")),
                    )
                }) as Break,
            ),
            (
                "no_health",
                Box::new(|c: &mut Vec<J>, _: &mut Vec<(String, J)>| {
                    edit(&mut c[0], &["State", "Health"], None)
                }) as Break,
            ),
            (
                "wrong_source",
                Box::new(move |_: &mut Vec<J>, l: &mut Vec<(String, J)>| {
                    edit(
                        &mut l[0].1,
                        &["Config", "Labels", "org.opencontainers.image.revision"],
                        Some(J::s(&stale)),
                    )
                }) as Break,
            ),
            (
                "missing",
                Box::new(|c: &mut Vec<J>, _: &mut Vec<(String, J)>| drop(c.pop())) as Break,
            ),
            (
                "duplicate",
                Box::new(|c: &mut Vec<J>, _: &mut Vec<(String, J)>| {
                    let first = c[0].clone();
                    c.push(first)
                }) as Break,
            ),
            (
                "foreign_project",
                Box::new(|c: &mut Vec<J>, _: &mut Vec<(String, J)>| {
                    edit(
                        &mut c[0],
                        &["Config", "Labels", "com.docker.compose.project"],
                        Some(J::s("other")),
                    )
                }) as Break,
            ),
        ];
        for (name, mutate) in cases {
            let dir = scratch(&format!("running-{name}"));
            let manifest = write_manifest(&dir, &receipt());
            let stub = Stub::new(&format!("running-{name}-stub"));
            let (mut containers, mut local) = running_fixture(PROJECT, SHA);
            mutate(&mut containers, &mut local);
            stub.install(&containers, &local);
            let output = verify_running(&manifest, Some(PROJECT), &stub);
            assert_eq!(output.status.code(), Some(1), "{name}: {}", stdout(&output));
            assert!(
                stderr(&output).starts_with("Invalid image receipt:"),
                "{name}"
            );
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn running_verification_requires_explicit_project_before_docker() {
        let dir = scratch("project");
        let manifest = write_manifest(&dir, &receipt());
        let stub = Stub::new("project-stub");
        let (containers, local) = running_fixture(PROJECT, SHA);
        stub.install(&containers, &local);
        for project in [None, Some(""), Some("../live"), Some("live;echo secret")] {
            let output = verify_running(&manifest, project, &stub);
            assert_eq!(output.status.code(), Some(1), "{project:?}");
        }
        assert!(
            stub.calls().is_none(),
            "docker must not run without a trusted project"
        );
        let _ = fs::remove_dir_all(dir);
    }

    // ------------------------------------------------------- test_spec066_deployment_receipt

    fn observe(
        dir: &Path,
        manifest: &str,
        args: &[(&str, &str)],
        stub: &Stub,
    ) -> (Output, PathBuf) {
        let output_path = dir.join("observation.json");
        let _ = fs::remove_file(&output_path);
        let mut values = vec![
            ("--repository", REPO.to_owned()),
            ("--candidate", SHA.to_owned()),
            ("--project", "ovg".to_owned()),
            ("--started", "1000".to_owned()),
            ("--completed", "1060".to_owned()),
        ];
        for (flag, value) in args {
            values.iter_mut().find(|(f, _)| f == flag).expect("flag").1 = (*value).to_owned();
        }
        let mut argv = vec!["deploy-observation".to_owned(), manifest.to_owned()];
        for (flag, value) in values {
            argv.push(flag.to_owned());
            argv.push(value);
        }
        argv.push("--output".to_owned());
        argv.push(output_path.to_string_lossy().into_owned());
        let borrowed: Vec<&str> = argv.iter().map(String::as_str).collect();
        (ops(&borrowed, None, Some(&stub.dir)), output_path)
    }

    fn healthy_stub(name: &str) -> Stub {
        let stub = Stub::new(name);
        let (containers, local) = running_fixture("ovg", SHA);
        stub.install(&containers, &local);
        stub
    }

    #[test]
    fn observation_requires_live_verification() {
        let dir = scratch("observe");
        let manifest = write_manifest(&dir, &receipt());
        let stub = healthy_stub("observe-stub");
        let (output, path) = observe(&dir, &manifest, &[], &stub);
        assert!(output.status.success(), "{}", stderr(&output));
        assert!(stub.calls().is_some(), "live inspection must have run");
        let value = pyjson::parse(&fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(value.get("duration_seconds").and_then(J::as_i64), Some(60));
        assert_eq!(value.get("release_approval"), Some(&J::Bool(false)));
        assert_eq!(
            value.get("phase").and_then(J::as_str),
            Some("deployment_observation")
        );
        let image_roles: BTreeSet<&str> = value
            .get("images")
            .unwrap()
            .keys()
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(image_roles, BTreeSet::from(["api", "web"]));
        assert!(
            value.get("project").is_none(),
            "the Compose project name is not recorded"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_interval_never_inspects() {
        let dir = scratch("interval");
        let manifest = write_manifest(&dir, &receipt());
        let stub = healthy_stub("interval-stub");
        for (start, end) in [("0", "1"), ("2", "1"), ("1", "86402")] {
            let (output, path) = observe(
                &dir,
                &manifest,
                &[("--started", start), ("--completed", end)],
                &stub,
            );
            assert_eq!(output.status.code(), Some(1), "{start}..{end}");
            assert!(!path.exists());
        }
        assert!(stub.calls().is_none(), "unexpected inspect");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn failed_health_cannot_generate_observation() {
        let dir = scratch("unhealthy");
        let manifest = write_manifest(&dir, &receipt());
        let stub = Stub::new("unhealthy-stub");
        let (mut containers, local) = running_fixture("ovg", SHA);
        edit(
            &mut containers[0],
            &["State", "Health", "Status"],
            Some(J::s("unhealthy")),
        );
        stub.install(&containers, &local);
        let (output, path) = observe(&dir, &manifest, &[], &stub);
        assert_eq!(output.status.code(), Some(1));
        assert!(stderr(&output).starts_with("Deployment observation failed:"));
        assert!(
            !path.exists(),
            "no observation may be written for an unhealthy rollout"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn mismatched_candidate_never_inspects() {
        let dir = scratch("candidate");
        let manifest = write_manifest(&dir, &receipt());
        let stub = healthy_stub("candidate-stub");
        let (output, path) = observe(
            &dir,
            &manifest,
            &[("--candidate", "b".repeat(40).as_str())],
            &stub,
        );
        assert_eq!(output.status.code(), Some(1));
        assert!(!path.exists());
        assert!(stub.calls().is_none(), "unexpected inspect");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_project_never_inspects() {
        let dir = scratch("bad-project");
        let manifest = write_manifest(&dir, &receipt());
        let stub = healthy_stub("bad-project-stub");
        for project in ["", "../live", "bad;command"] {
            let (output, path) = observe(&dir, &manifest, &[("--project", project)], &stub);
            assert_eq!(output.status.code(), Some(1), "{project:?}");
            assert!(!path.exists());
        }
        assert!(stub.calls().is_none(), "unexpected inspect");
        let _ = fs::remove_dir_all(dir);
    }
}

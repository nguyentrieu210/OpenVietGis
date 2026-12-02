//! UNVERIFIED: not compiled or run.
//!
//! Native replacements for `tools/benchmark/spec066/{blocking-inventory,contract-inventory,
//! dependency-inventory,full-inventory,postgis-viewport,qualification_gate,runtime-retention,
//! workflow-inventory}.py`. Stdout, exit codes and JSON bytes follow the Python scripts
//! (`ovg-pyjson` reproduces CPython `json.dumps`). The commit-pinned inventories shell out to
//! `git` exactly as the Python did; `postgis-viewport` keeps the Python's `docker exec ... psql`
//! transport (the SQL fixture stays in `postgis-viewport.sql`); `runtime-retention` is the same
//! read-only `git`/`docker`/`du` inventory.
//!
//! shortcut: no `toml` or `yaml` crate is in Cargo.lock, so `mod toml` and `mod yaml` below parse
//! the subset Cargo/pyproject manifests and GitHub workflows use (no anchors, tags, multiple
//! documents or timestamps); upgrade by vendoring a real parser if a manifest needs more.

use crate::args;
use ovg_pyjson::{self as pyjson, Format, J};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::process::{Command, Stdio};

type Res<T> = Result<T, String>;

const COMPACT: Format = Format {
    indent: false,
    ascii: true,
    sort_keys: false,
};
const COMPACT_UTF8: Format = Format {
    indent: false,
    ascii: false,
    sort_keys: false,
};

// ---------------------------------------------------------------- shared helpers

fn re(pattern: &str) -> Res<Regex> {
    Regex::new(pattern).map_err(|error| error.to_string())
}

fn strs<I, T>(items: I) -> J
where
    I: IntoIterator<Item = T>,
    T: AsRef<str>,
{
    J::Arr(items.into_iter().map(|x| J::s(x.as_ref())).collect())
}

fn num(value: usize) -> J {
    J::i(value as i64)
}

fn opt_str(value: Option<&str>) -> J {
    value.map_or(J::Null, J::s)
}

/// Insert or overwrite while keeping the first insertion position (Python dict).
fn put(map: &mut Vec<(String, J)>, key: &str, value: J) {
    match map.iter_mut().find(|(k, _)| k == key) {
        Some(slot) => slot.1 = value,
        None => map.push((key.to_owned(), value)),
    }
}

fn get_or(value: &J, key: &str, default: J) -> J {
    value.get(key).cloned().unwrap_or(default)
}

fn finish(result: Res<String>) -> i32 {
    match result {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

/// Run a program; `(success, stdout)`. `inherit_stderr` mirrors `check_output` (true) versus
/// `capture_output=True` whose stderr is discarded (false).
fn capture(
    program: &str,
    arguments: &[&str],
    input: Option<&str>,
    inherit_stderr: bool,
) -> Res<(bool, String)> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(if inherit_stderr {
            Stdio::inherit()
        } else {
            Stdio::null()
        })
        .spawn()
        .map_err(|error| format!("Unable to start {program}: {error}"))?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin
            .write_all(text.as_bytes())
            .map_err(|error| format!("Unable to write to {program}: {error}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("Unable to wait for {program}: {error}"))?;
    Ok((
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    ))
}

fn git(arguments: &[&str]) -> Res<String> {
    let (ok, out) = capture("git", arguments, None, true)?;
    if ok {
        Ok(out)
    } else {
        Err(format!(
            "Command 'git {}' returned a non-zero exit status.",
            arguments.join(" ")
        ))
    }
}

/// A commit-pinned view of the repository (`git rev-parse --verify <ref>^{commit}`).
struct Repo {
    rev: String,
}

impl Repo {
    fn open(reference: Option<&String>) -> Res<Repo> {
        let spec = format!(
            "{}^{{commit}}",
            reference.map(String::as_str).unwrap_or("HEAD")
        );
        let rev = git(&["rev-parse", "--verify", &spec])?.trim().to_owned();
        Ok(Repo { rev })
    }

    fn paths(&self) -> Res<Vec<String>> {
        Ok(git(&["ls-tree", "-r", "--name-only", &self.rev])?
            .lines()
            .map(str::to_owned)
            .collect())
    }

    fn read(&self, path: &str) -> Res<String> {
        git(&["show", &format!("{}:{path}", self.rev)])
    }
}

// posixpath.dirname / join / normpath (the inventories resolve include_str! and import paths).
fn posix_dirname(path: &str) -> &str {
    let cut = path.rfind('/').map_or(0, |i| i + 1);
    let head = &path[..cut];
    if !head.is_empty() && !head.bytes().all(|b| b == b'/') {
        head.trim_end_matches('/')
    } else {
        head
    }
}

fn posix_join(base: &str, tail: &str) -> String {
    if tail.starts_with('/') || base.is_empty() {
        tail.to_owned()
    } else if base.ends_with('/') {
        format!("{base}{tail}")
    } else {
        format!("{base}/{tail}")
    }
}

fn posix_normpath(path: &str) -> String {
    if path.is_empty() {
        return ".".to_owned();
    }
    let leading = path.bytes().take_while(|b| *b == b'/').count();
    let slashes = if leading == 2 { 2 } else { leading.min(1) };
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part != ".." || (slashes == 0 && parts.is_empty()) || parts.last() == Some(&"..") {
            parts.push(part);
        } else if !parts.is_empty() {
            parts.pop();
        }
    }
    let joined = format!("{}{}", "/".repeat(slashes), parts.join("/"));
    if joined.is_empty() {
        ".".to_owned()
    } else {
        joined
    }
}

// ---------------------------------------------------------------- blocking-inventory

pub fn blocking_inventory(rest: &[String]) -> i32 {
    finish(blocking_report(rest))
}

fn blocking_report(rest: &[String]) -> Res<String> {
    let repo = Repo::open(rest.first())?;
    let mut paths: Vec<String> = repo
        .paths()?
        .into_iter()
        .filter(|p| {
            p.ends_with(".rs") && (p.starts_with("apps/api-rust/src/") || p.starts_with("crates/"))
        })
        .collect();
    paths.sort();
    let kinds = [
        ("spawn_blocking", re(r"\bspawn_blocking\s*\(")?),
        (
            "subprocess",
            re(r"(?:tokio::process::Command|std::process::Command|Command)::new\s*\(")?,
        ),
        ("semaphore", re(r"\bSemaphore(?:::new|::const_new|\s*<)")?),
        (
            "rayon",
            re(r"(?:ThreadPoolBuilder|par_iter|into_par_iter|rayon::)")?,
        ),
    ];
    let mut rows: Vec<Vec<J>> = vec![Vec::new(); kinds.len()];
    for path in &paths {
        let source = repo.read(path)?;
        for (index, (_, pattern)) in kinds.iter().enumerate() {
            let count = pattern.find_iter(&source).count();
            if count > 0 {
                rows[index].push(J::obj(vec![
                    ("file", J::s(path)),
                    ("occurrences", num(count)),
                ]));
            }
        }
    }
    let inventory = J::Obj(
        kinds
            .iter()
            .zip(rows)
            .map(|((kind, _), row)| ((*kind).to_owned(), J::Arr(row)))
            .collect(),
    );
    let pair = |entries: &[(&str, &str)]| {
        J::Obj(
            entries
                .iter()
                .map(|(k, v)| ((*k).to_owned(), J::s(v)))
                .collect(),
        )
    };
    let report = J::obj(vec![
        ("sha", J::Str(repo.rev.clone())),
        ("inventory", inventory),
        (
            "executor_defaults",
            J::obj(vec![
                ("max_concurrent_jobs", J::i(2)),
                ("max_queue_depth", J::i(16)),
                ("worker_threads", J::i(2)),
                ("default_timeout_seconds", J::i(60)),
            ]),
        ),
        (
            "known_worker_bounds",
            pair(&[
                ("cad_worker", "Semaphore(WORKERS)"),
                ("transfer_worker", "Semaphore(WORKERS)"),
                ("field_offline_snapshot", "Semaphore(2)"),
                ("field_worker", "Semaphore(2)"),
                ("provider_worker", "Semaphore(4)"),
                ("raster_compute", "Semaphore(1)"),
                ("collaboration_listener", "Semaphore(40)"),
                ("managed_sync_listener", "Semaphore(40)"),
            ]),
        ),
        ("evidence_links", strs(["evidence/wkb-benchmark.json"])),
        (
            "limitations",
            strs([
                "Static source inventory does not prove runtime saturation behavior; executor unit tests are required separately.",
                "Subprocess entries without a shared semaphore can still be bounded by request/operation-specific admission and timeout; review each consumer before changing concurrency.",
            ]),
        ),
    ]);
    Ok(pyjson::dumps_with(&report, COMPACT))
}

// ---------------------------------------------------------------- contract-inventory

pub fn contract_inventory(rest: &[String]) -> i32 {
    finish(contract_report(rest))
}

struct Route {
    path: String,
    methods: Vec<String>,
    file: String,
}

fn routes_json(routes: &[Route]) -> J {
    J::Arr(
        routes
            .iter()
            .map(|r| {
                J::obj(vec![
                    ("path", J::s(&r.path)),
                    ("methods", strs(&r.methods)),
                    ("file", J::s(&r.file)),
                ])
            })
            .collect(),
    )
}

fn route_keys(routes: &[Route]) -> BTreeSet<String> {
    routes
        .iter()
        .flat_map(|r| {
            r.methods
                .iter()
                .map(|m| format!("{} {}", m.to_uppercase(), r.path))
        })
        .collect()
}

fn contract_report(rest: &[String]) -> Res<String> {
    let repo = Repo::open(rest.first())?;
    let listing = repo.paths()?;
    let paths: BTreeSet<&str> = listing.iter().map(String::as_str).collect();

    let route_re = re(r##"\.route\(\s*"([^"]+)"\s*,"##)?;
    let method_re = re(r"\b(get|post|put|patch|delete|head)\s*\(")?;
    let mut rust = Vec::new();
    for path in paths
        .iter()
        .filter(|p| p.starts_with("apps/api-rust/src/") && p.ends_with(".rs"))
    {
        let source = repo.read(path)?;
        for found in route_re.captures_iter(&source) {
            let end = found.get(0).map_or(0, |m| m.end());
            let tail: String = source[end..].chars().take(360).collect();
            let mut methods: Vec<String> = method_re
                .captures_iter(&tail)
                .map(|c| c[1].to_owned())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            if methods.is_empty() {
                methods.push("unknown".to_owned());
            }
            rust.push(Route {
                path: found[1].to_owned(),
                methods,
                file: (*path).to_owned(),
            });
        }
    }

    let decorator_re =
        re(r##"@(?:\w+\.)?router\.(get|post|put|patch|delete|head)\(\s*"([^"]+)""##)?;
    let mut python = Vec::new();
    for path in paths
        .iter()
        .filter(|p| p.starts_with("apps/api/openvietgis_api/") && p.ends_with(".py"))
    {
        let source = repo.read(path)?;
        for found in decorator_re.captures_iter(&source) {
            python.push(Route {
                path: found[2].to_owned(),
                methods: vec![found[1].to_owned()],
                file: (*path).to_owned(),
            });
        }
    }
    let (rk, pk) = (route_keys(&rust), route_keys(&python));

    let contract = "apps/mcp-rust/contracts/workspace-tools.json";
    let mut mcp: Vec<J> = Vec::new();
    if paths.contains(contract) {
        match pyjson::parse(&repo.read(contract)?)? {
            J::Arr(items) => mcp = items,
            _ => return Err("workspace-tools.json is not a JSON array".to_owned()),
        }
    }
    let tools = "apps/mcp-rust/src/tools.rs";
    if paths.contains(tools) {
        let inline = re(r##"json!\(\{"name":"([^"]+)""##)?;
        for found in inline.captures_iter(&repo.read(tools)?) {
            let name = &found[1];
            if !mcp
                .iter()
                .any(|x| x.get("name").and_then(J::as_str) == Some(name))
            {
                mcp.push(J::obj(vec![
                    ("name", J::s(name)),
                    ("source", J::s("inline-rust")),
                ]));
            }
        }
    }
    let name_of = |x: &J| x.get("name").and_then(J::as_str).unwrap_or("").to_owned();
    mcp.sort_by_key(name_of);

    let def_re = re(r"(?m)^def\s+(gis_[A-Za-z0-9_]+)\s*\(")?;
    let mut legacy = Vec::new();
    for path in paths
        .iter()
        .filter(|p| p.starts_with("apps/mcp/") && p.ends_with(".py"))
    {
        for found in def_re.captures_iter(&repo.read(path)?) {
            legacy.push(J::obj(vec![
                ("name", J::s(&found[1])),
                ("file", J::s(path)),
            ]));
        }
    }

    let revision_re = re(r##"(?m)^revision\s*=\s*"([^"]+)""##)?;
    let down_re = re(r##"(?m)^down_revision\s*=\s*(?:"([^"]+)"|None)"##)?;
    let mut migrations = Vec::new();
    for path in paths
        .iter()
        .filter(|p| p.starts_with("apps/api/migrations/versions/") && p.ends_with(".py"))
    {
        let source = repo.read(path)?;
        migrations.push(J::obj(vec![
            ("file", J::s(path)),
            (
                "revision",
                opt_str(
                    revision_re
                        .captures(&source)
                        .and_then(|c| c.get(1))
                        .map(|m| m.as_str()),
                ),
            ),
            (
                "down_revision",
                opt_str(
                    down_re
                        .captures(&source)
                        .and_then(|c| c.get(1))
                        .map(|m| m.as_str()),
                ),
            ),
        ]));
    }

    let test_re = re(r"\.(?:test|spec)\.")?;
    let tests: Vec<&str> = paths
        .iter()
        .copied()
        .filter(|p| p.starts_with("tests/") || p.contains("/tests/") || test_re.is_match(p))
        .collect();
    let runtime: Vec<&str> = paths
        .iter()
        .copied()
        .filter(|p| {
            (p.starts_with("infra/") || p.starts_with("deploy/"))
                && (p.rsplit('/').next().unwrap_or("").contains("Dockerfile")
                    || p.to_lowercase().contains("compose")
                    || p.ends_with(".sh")
                    || p.ends_with(".yml")
                    || p.ends_with(".yaml"))
        })
        .collect();

    let common: Vec<&String> = rk.intersection(&pk).collect();
    let rust_only: Vec<&String> = rk.difference(&pk).collect();
    let python_only: Vec<&String> = pk.difference(&rk).collect();
    let report = J::obj(vec![
        ("sha", J::Str(repo.rev.clone())),
        (
            "http",
            J::obj(vec![
                ("rust", routes_json(&rust)),
                ("python", routes_json(&python)),
                ("rust_keys", strs(&rk)),
                ("python_keys", strs(&pk)),
                ("common", strs(common)),
                ("rust_only", strs(rust_only)),
                ("python_only", strs(python_only)),
            ]),
        ),
        (
            "mcp",
            J::obj(vec![
                ("rust_tools", J::Arr(mcp)),
                ("legacy_tool_functions", J::Arr(legacy)),
            ]),
        ),
        ("migrations", J::Arr(migrations)),
        (
            "tests",
            J::obj(vec![("count", num(tests.len())), ("files", strs(&tests))]),
        ),
        ("runtime_profiles", strs(&runtime)),
        (
            "unknowns",
            strs([
                "Axum nested prefixes and dynamically built routers may make literal route paths incomplete.",
                "Python routers can be mounted under prefixes not represented in decorator literals.",
                "MCP dynamic registrations outside the checked registry require protocol tests.",
                "Route-set difference is triage evidence, not automatic parity failure or deletion authorization.",
            ]),
        ),
    ]);
    Ok(pyjson::dumps_with(&report, COMPACT_UTF8))
}

// ---------------------------------------------------------------- manifests

/// `(name, workspace_members, local_dependencies)` of one Cargo.toml (dependency-inventory).
fn cargo_dependency_row(data: &J) -> J {
    let name = data
        .get("package")
        .and_then(|p| p.get("name"))
        .cloned()
        .unwrap_or(J::Null);
    let members = data
        .get("workspace")
        .and_then(|w| w.get("members"))
        .cloned()
        .unwrap_or(J::Arr(vec![]));
    let mut local: Vec<(String, J)> = Vec::new();
    if let Some(J::Obj(deps)) = data.get("dependencies") {
        for (dep_name, dep) in deps {
            if dep.as_object().is_some()
                && (dep.get("path").is_some() || dep.get("workspace").is_some_and(J::truthy))
            {
                put(&mut local, dep_name, dep.clone());
            }
        }
    }
    J::obj(vec![
        ("name", name),
        ("workspace_members", members),
        ("local_dependencies", J::Obj(local)),
    ])
}

fn is_workspace_ref(value: &J) -> bool {
    value.as_str().is_some_and(|s| {
        ["workspace:", "file:", "link:"]
            .iter()
            .any(|p| s.starts_with(p))
    })
}

/// `{name: spec}` for package.json dependency categories whose value is a local reference.
fn package_local_dependencies(data: &J) -> J {
    let mut local: Vec<(String, J)> = Vec::new();
    for category in ["dependencies", "devDependencies", "peerDependencies"] {
        if let Some(J::Obj(deps)) = data.get(category) {
            for (name, dep) in deps {
                if is_workspace_ref(dep) {
                    put(&mut local, name, dep.clone());
                }
            }
        }
    }
    J::Obj(local)
}

fn project_field(data: &J, key: &str, default: J) -> J {
    data.get("project")
        .and_then(|p| p.get(key))
        .cloned()
        .unwrap_or(default)
}

// ---------------------------------------------------------------- dependency-inventory

pub fn dependency_inventory(rest: &[String]) -> i32 {
    finish(dependency_report(rest))
}

fn dependency_report(rest: &[String]) -> Res<String> {
    let repo = Repo::open(rest.first())?;
    let mut listing = repo.paths()?;
    listing.sort();
    let tracked: BTreeSet<&str> = listing.iter().map(String::as_str).collect();

    let mut manifests: Vec<(String, J)> = Vec::new();
    for path in &listing {
        if path.ends_with("Cargo.toml") {
            let data = toml::parse(&repo.read(path)?)?;
            manifests.push((path.clone(), cargo_dependency_row(&data)));
        } else if path.ends_with("package.json") {
            let data = pyjson::parse(&repo.read(path)?)?;
            let mut scripts: Vec<String> = data
                .get("scripts")
                .and_then(J::keys)
                .map(|k| k.into_iter().map(str::to_owned).collect())
                .unwrap_or_default();
            scripts.sort();
            manifests.push((
                path.clone(),
                J::obj(vec![
                    ("name", get_or(&data, "name", J::Null)),
                    ("local_dependencies", package_local_dependencies(&data)),
                    ("script_names", strs(scripts)),
                ]),
            ));
        } else if path.ends_with("pyproject.toml") {
            let data = toml::parse(&repo.read(path)?)?;
            manifests.push((
                path.clone(),
                J::obj(vec![
                    ("name", project_field(&data, "name", J::Null)),
                    (
                        "dependencies",
                        project_field(&data, "dependencies", J::Arr(vec![])),
                    ),
                ]),
            ));
        }
    }

    let include_re = re(r##"include_(?:str|bytes)!\(\s*"([^"]+)""##)?;
    let mut embedded: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in listing.iter().filter(|p| p.ends_with(".rs")) {
        for found in include_re.captures_iter(&repo.read(path)?) {
            let dest = posix_normpath(&posix_join(posix_dirname(path), &found[1]));
            embedded.entry(dest).or_default().push(path.clone());
        }
    }

    let name_re = re(r"(?m)^name:\s*(.*)$")?;
    let job_re = re(r"(?m)^  ([\w-]+):\s*$")?;
    let concurrency_re = re(r"(?m)^concurrency:")?;
    let step_re = re(r"(?m)^\s+- name:\s*(.*)$")?;
    let mut workflows: Vec<(String, J)> = Vec::new();
    for path in listing.iter().filter(|p| {
        p.starts_with(".github/workflows/") && (p.ends_with(".yaml") || p.ends_with(".yml"))
    }) {
        let source = repo.read(path)?;
        let jobs = source
            .split_once("\njobs:\n")
            .map_or(source.as_str(), |(_, after)| after);
        let name = name_re
            .captures(&source)
            .ok_or_else(|| format!("{path}: no top-level name"))?[1]
            .to_owned();
        let trigger = source
            .split_once("\non:\n")
            .map_or(source.as_str(), |(_, a)| a);
        let trigger = trigger.split_once("\n\n").map_or(trigger, |(a, _)| a);
        let trigger = trigger
            .split_once("\npermissions:")
            .map_or(trigger, |(a, _)| a);
        let trigger = trigger.split_once("\njobs:").map_or(trigger, |(a, _)| a);
        let capture_all = |pattern: &Regex| -> Vec<String> {
            pattern
                .captures_iter(jobs)
                .map(|c| c[1].to_owned())
                .collect()
        };
        workflows.push((
            path.clone(),
            J::obj(vec![
                ("name", J::Str(name)),
                ("job_ids", strs(capture_all(&job_re))),
                ("trigger_block", J::s(trigger)),
                (
                    "concurrency_present",
                    J::Bool(concurrency_re.is_match(&source)),
                ),
                ("command_step_names", strs(capture_all(&step_re))),
            ]),
        ));
    }

    let report = J::obj(vec![
        ("sha", J::Str(repo.rev.clone())),
        ("manifests", J::Obj(manifests)),
        (
            "rust_embedded_files",
            J::Arr(
                embedded
                    .iter()
                    .map(|(path, consumers)| {
                        J::obj(vec![
                            ("path", J::s(path)),
                            ("tracked", J::Bool(tracked.contains(path.as_str()))),
                            ("consumers", strs(consumers)),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("workflows", J::Obj(workflows)),
        (
            "limitations",
            strs([
                "Static manifest and literal include inventory; not a complete import/route graph.",
                "Required branch rules and external deployment consumers must be verified separately.",
                "No deletion decision follows automatically from absence in this report.",
            ]),
        ),
    ]);
    Ok(pyjson::dumps_with(&report, pyjson::INDENT2_UTF8))
}

// ---------------------------------------------------------------- full-inventory

pub fn full_inventory(rest: &[String]) -> i32 {
    finish(full_report(rest))
}

fn owner_of(path: &str) -> &'static str {
    const OWNERS: [(&str, &str); 16] = [
        ("apps/api-rust/", "api-rust"),
        ("apps/api/", "api-python"),
        ("apps/web-next/", "web-canonical"),
        ("apps/web/", "web-legacy"),
        ("apps/mcp-rust/", "mcp-rust"),
        ("apps/mcp/", "mcp-python"),
        ("crates/", "rust-shared"),
        ("packages/", "js-shared"),
        ("modules/", "modules"),
        ("integrations/", "integrations"),
        (".github/", "ci"),
        ("infra/", "infra"),
        ("tools/", "tooling"),
        ("tests/", "tests"),
        ("specs/", "specs"),
        ("docs/", "docs"),
    ];
    OWNERS
        .iter()
        .find(|(prefix, _)| path.starts_with(prefix))
        .map_or("root/other", |(_, name)| name)
}

fn full_report(rest: &[String]) -> Res<String> {
    let repo = Repo::open(rest.first())?;
    let raw = git(&["ls-tree", "-rlz", &repo.rev])?;
    let mut rows: Vec<(String, J, u64)> = Vec::new(); // (path, row, bytes)
    for chunk in raw.split('\0').filter(|c| !c.is_empty()) {
        let (meta, path) = chunk
            .split_once('\t')
            .ok_or_else(|| format!("Unexpected ls-tree row: {chunk}"))?;
        let fields: Vec<&str> = meta.split_whitespace().collect();
        let [mode, kind, oid, size] = fields[..] else {
            return Err(format!("Unexpected ls-tree row: {chunk}"));
        };
        let bytes: u64 = if !size.is_empty() && size.bytes().all(|b| b.is_ascii_digit()) {
            size.parse().unwrap_or(0)
        } else {
            0
        };
        rows.push((
            path.to_owned(),
            J::obj(vec![
                ("path", J::s(path)),
                ("mode", J::s(mode)),
                ("type", J::s(kind)),
                ("oid", J::s(oid)),
                ("bytes", J::Int(bytes.to_string())),
            ]),
            bytes,
        ));
    }
    let paths: BTreeSet<&str> = rows.iter().map(|(p, _, _)| p.as_str()).collect();

    let exts = [".ts", ".tsx", ".js", ".mjs", ".cjs"];
    let from_re = re(r##"(?:from\s*|import\s*\()\s*["']([^"']+)["']"##)?;
    let bare_re = re(r##"import\s*["']([^"']+)["']"##)?;
    let mut edges: Vec<(String, String)> = Vec::new();
    let mut unresolved: Vec<(String, String)> = Vec::new();
    for path in paths
        .iter()
        .filter(|p| exts.iter().any(|e| p.ends_with(*e)))
    {
        let source = repo.read(path)?;
        let specs: BTreeSet<String> = from_re
            .captures_iter(&source)
            .chain(bare_re.captures_iter(&source))
            .map(|c| c[1].to_owned())
            .collect();
        for spec in specs {
            if !spec.starts_with('.') {
                continue;
            }
            let base = posix_normpath(&posix_join(posix_dirname(path), &spec));
            let mut candidates = vec![base.clone()];
            candidates.extend(exts.iter().map(|e| format!("{base}{e}")));
            candidates.extend(exts.iter().map(|e| posix_join(&base, &format!("index{e}"))));
            match candidates.into_iter().find(|c| paths.contains(c.as_str())) {
                Some(target) => edges.push(((*path).to_owned(), target)),
                None => unresolved.push(((*path).to_owned(), spec)),
            }
        }
    }

    let mut manifests: Vec<(String, J)> = Vec::new();
    for path in &paths {
        if path.ends_with("Cargo.toml") {
            let data = toml::parse(&repo.read(path)?)?;
            let mut path_deps: Vec<(String, J)> = Vec::new();
            for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
                if let Some(J::Obj(deps)) = data.get(section) {
                    for (name, dep) in deps {
                        if dep.as_object().is_some() && dep.get("path").is_some_and(J::truthy) {
                            put(&mut path_deps, name, get_or(dep, "path", J::Null));
                        }
                    }
                }
            }
            manifests.push((
                (*path).to_owned(),
                J::obj(vec![
                    ("kind", J::s("cargo")),
                    (
                        "name",
                        data.get("package")
                            .and_then(|p| p.get("name"))
                            .cloned()
                            .unwrap_or(J::Null),
                    ),
                    (
                        "workspace_members",
                        data.get("workspace")
                            .and_then(|w| w.get("members"))
                            .cloned()
                            .unwrap_or(J::Arr(vec![])),
                    ),
                    ("path_dependencies", J::Obj(path_deps)),
                ]),
            ));
        } else if path.ends_with("package.json") {
            let data = pyjson::parse(&repo.read(path)?)?;
            manifests.push((
                (*path).to_owned(),
                J::obj(vec![
                    ("kind", J::s("pnpm")),
                    ("name", get_or(&data, "name", J::Null)),
                    ("workspace_dependencies", package_local_dependencies(&data)),
                    ("scripts", get_or(&data, "scripts", J::Obj(vec![]))),
                ]),
            ));
        } else if path.ends_with("pyproject.toml") {
            let data = toml::parse(&repo.read(path)?)?;
            manifests.push((
                (*path).to_owned(),
                J::obj(vec![
                    ("kind", J::s("python")),
                    ("name", project_field(&data, "name", J::Null)),
                    (
                        "dependencies",
                        project_field(&data, "dependencies", J::Arr(vec![])),
                    ),
                ]),
            ));
        }
    }

    let mut reverse: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, to) in &edges {
        *reverse.entry(to.as_str()).or_default() += 1;
    }
    let mut buckets: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
    for (path, _, bytes) in &rows {
        let slot = buckets.entry(owner_of(path)).or_default();
        slot.0 += 1;
        slot.1 += bytes;
    }
    let total_bytes: u64 = rows.iter().map(|(_, _, b)| b).sum();

    let report = J::obj(vec![
        ("sha", J::Str(repo.rev.clone())),
        (
            "tracked",
            J::obj(vec![
                ("files", num(rows.len())),
                ("bytes", J::Int(total_bytes.to_string())),
                ("rows", J::Arr(rows.iter().map(|(_, row, _)| row.clone()).collect())),
            ]),
        ),
        (
            "owners",
            J::Obj(
                buckets
                    .iter()
                    .map(|(name, (files, bytes))| {
                        (
                            (*name).to_owned(),
                            J::obj(vec![("files", num(*files)), ("bytes", J::Int(bytes.to_string()))]),
                        )
                    })
                    .collect(),
            ),
        ),
        (
            "relative_import_edges",
            J::Arr(
                edges
                    .iter()
                    .map(|(from, to)| J::obj(vec![("from", J::s(from)), ("to", J::s(to))]))
                    .collect(),
            ),
        ),
        (
            "reverse_import_counts",
            J::Obj(reverse.iter().map(|(p, n)| ((*p).to_owned(), num(*n))).collect()),
        ),
        (
            "unresolved_relative_imports",
            J::Arr(
                unresolved
                    .iter()
                    .map(|(from, spec)| {
                        J::obj(vec![("from", J::s(from)), ("specifier", J::s(spec))])
                    })
                    .collect(),
            ),
        ),
        ("manifests", J::Obj(manifests)),
        (
            "limitations",
            strs([
                "Relative JS/TS static import resolution only; runtime/dynamic string construction is not proven absent.",
                "Cargo/pnpm/Python manifest graph is declarative and does not prove runtime use.",
                "A zero reverse-import count is not deletion authorization; Docker, include_str/include_bytes, tests, scripts and external consumers require separate inventory.",
            ]),
        ),
    ]);
    Ok(pyjson::dumps_with(&report, COMPACT_UTF8))
}

// ---------------------------------------------------------------- workflow-inventory

pub fn workflow_inventory(rest: &[String]) -> i32 {
    finish(workflow_report(rest))
}

fn workflow_report(rest: &[String]) -> Res<String> {
    let repo = Repo::open(rest.first())?;
    let mut listing = repo.paths()?;
    listing.sort();
    let root = pyjson::parse(&repo.read("package.json")?)?;
    let mut workflows: Vec<(String, J)> = Vec::new();
    for path in listing.iter().filter(|p| {
        p.starts_with(".github/workflows/") && (p.ends_with(".yml") || p.ends_with(".yaml"))
    }) {
        let data = yaml::parse(&repo.read(path)?).map_err(|e| format!("{path}: {e}"))?;
        if data.as_object().is_none() {
            return Err(format!("{path}: workflow is not a mapping"));
        }
        // PyYAML 1.1 reads the unquoted `on` key as True; this parser keeps the text key.
        let on = get_or(&data, "on", J::Obj(vec![]));
        let mut jobs: Vec<(String, J)> = Vec::new();
        if let Some(J::Obj(entries)) = data.get("jobs") {
            for (id, job) in entries {
                if job.as_object().is_none() {
                    return Err(format!("{path}: job {id} is not a mapping"));
                }
                let (mut commands, mut uses) = (Vec::new(), Vec::new());
                if let Some(J::Arr(steps)) = job.get("steps") {
                    for step in steps {
                        if let Some(run) = step.get("run") {
                            commands.push(J::obj(vec![
                                ("name", get_or(step, "name", J::Null)),
                                ("run", run.clone()),
                            ]));
                        }
                        if let Some(used) = step.get("uses") {
                            uses.push(J::obj(vec![
                                ("name", get_or(step, "name", J::Null)),
                                ("uses", used.clone()),
                            ]));
                        }
                    }
                }
                jobs.push((
                    id.clone(),
                    J::obj(vec![
                        ("name", get_or(job, "name", J::Null)),
                        ("needs", get_or(job, "needs", J::Null)),
                        ("if", get_or(job, "if", J::Null)),
                        ("commands", J::Arr(commands)),
                        ("uses", J::Arr(uses)),
                    ]),
                ));
            }
        }
        workflows.push((
            path.clone(),
            J::obj(vec![
                ("name", get_or(&data, "name", J::Null)),
                ("on", on),
                ("concurrency", get_or(&data, "concurrency", J::Null)),
                ("jobs", J::Obj(jobs)),
            ]),
        ));
    }
    let report = J::obj(vec![
        ("sha", J::Str(repo.rev.clone())),
        ("root_scripts", get_or(&root, "scripts", J::Obj(vec![]))),
        ("workflows", J::Obj(workflows)),
        (
            "notes",
            strs([
                "Branch/ruleset required checks are external repository configuration and recorded separately.",
                "This matrix preserves command bodies for duplicate/gate review; similarity is not proof that a job is redundant.",
            ]),
        ),
    ]);
    Ok(pyjson::dumps_with(&report, COMPACT_UTF8))
}

// ---------------------------------------------------------------- runtime-retention

pub fn runtime_retention(_rest: &[String]) -> i32 {
    finish(retention_report())
}

/// `subprocess.run(args, capture_output=True).stdout.strip()`; a missing program is an error.
fn run_stripped(program: &str, arguments: &[&str]) -> Res<String> {
    capture(program, arguments, None, false).map(|(_, out)| out.trim().to_owned())
}

fn du(path: &str) -> J {
    run_stripped("du", &["-sb", path])
        .ok()
        .and_then(|out| {
            out.split_whitespace()
                .next()
                .and_then(|n| n.parse::<i64>().ok())
        })
        .map_or(J::Null, J::i)
}

fn retention_report() -> Res<String> {
    let active = ["ovg-066-work", "ovg-065-work", "openvietgis.new"];
    let mut worktrees: Vec<J> = Vec::new();
    let porcelain = run_stripped("git", &["worktree", "list", "--porcelain"])?;
    let mut current: Vec<(String, J)> = Vec::new();
    for line in porcelain.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if !current.is_empty() {
                let path = current
                    .iter()
                    .find(|(k, _)| k == "worktree")
                    .and_then(|(_, v)| v.as_str())
                    .unwrap_or("")
                    .to_owned();
                put(&mut current, "bytes", du(&path));
                let protect = active.iter().any(|x| path.contains(x));
                put(
                    &mut current,
                    "retention",
                    J::s(if protect {
                        "protect-active"
                    } else {
                        "review-owner-before-delete"
                    }),
                );
                worktrees.push(J::Obj(std::mem::take(&mut current)));
            }
        } else {
            let (key, value) = match line.split_once(' ') {
                Some((k, v)) => (k, J::s(v)),
                None => (line, J::Bool(true)),
            };
            put(&mut current, key, value);
        }
    }

    let json_text = |value: &str| -> Res<String> {
        match pyjson::parse(value)? {
            J::Str(text) => Ok(text),
            other => Ok(pyjson::dumps_with(&other, COMPACT)),
        }
    };
    let mut containers = Vec::new();
    for cid in run_stripped("docker", &["ps", "-aq"])?
        .lines()
        .filter(|l| !l.is_empty())
    {
        let out = run_stripped(
            "docker",
            &[
                "inspect",
                "--format",
                "{{json .Name}}|{{json .Image}}|{{json .State.Status}}|{{json .Config.Image}}",
                cid,
            ],
        )?;
        if out.is_empty() {
            continue;
        }
        let fields: Vec<&str> = out.split('|').collect();
        let [name, image, status, image_ref] = fields[..] else {
            return Err(format!("Unexpected docker inspect output for {cid}"));
        };
        let name = json_text(name)?;
        let live = name.starts_with("/openvietgis-live");
        containers.push(J::obj(vec![
            ("name", J::Str(name)),
            ("image_id", J::Str(json_text(image)?)),
            ("status", J::Str(json_text(status)?)),
            ("image_ref", J::Str(json_text(image_ref)?)),
            (
                "retention",
                J::s(if live {
                    "protect-live"
                } else {
                    "review-owner-before-delete"
                }),
            ),
        ]));
    }

    let mut images = Vec::new();
    let listing = run_stripped(
        "docker",
        &[
            "image",
            "ls",
            "--no-trunc",
            "--format",
            "{{json .Repository}}|{{json .Tag}}|{{json .ID}}|{{json .Size}}",
        ],
    )?;
    for line in listing.lines().filter(|l| !l.is_empty()) {
        let fields: Vec<&str> = line.split('|').collect();
        let [repo, tag, id, size] = fields[..] else {
            return Err(format!("Unexpected docker image ls output: {line}"));
        };
        let repo = json_text(repo)?;
        let protect = repo.starts_with("openvietgis-live");
        images.push(J::obj(vec![
            ("ref", J::Str(format!("{repo}:{}", json_text(tag)?))),
            ("id", J::Str(json_text(id)?)),
            ("size", J::Str(json_text(size)?)),
            (
                "retention",
                J::s(if protect {
                    "protect-live-or-rollback"
                } else {
                    "review-owner-before-delete"
                }),
            ),
        ]));
    }

    let volumes: Vec<J> = run_stripped("docker", &["volume", "ls", "--format", "{{.Name}}"])?
        .lines()
        .filter(|l| !l.is_empty())
        .map(|name| {
            let live = name.starts_with("openvietgis-live");
            J::obj(vec![
                ("name", J::s(name)),
                (
                    "retention",
                    J::s(if live {
                        "protect-live-data"
                    } else {
                        "review-owner-before-delete"
                    }),
                ),
            ])
        })
        .collect();

    let mut opt_paths: Vec<std::path::PathBuf> = std::fs::read_dir("/opt")
        .map_err(|error| format!("/opt: {error}"))?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    opt_paths.sort();
    let mut opt = Vec::new();
    for path in opt_paths {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with("ovg") || name.starts_with("openvietgis") {
            let text = path.to_string_lossy().into_owned();
            opt.push(J::obj(vec![
                ("path", J::s(&text)),
                ("bytes", du(&text)),
                (
                    "retention",
                    J::s(if active.contains(&name.as_str()) {
                        "protect-active"
                    } else {
                        "review-owner-before-delete"
                    }),
                ),
            ]));
        }
    }

    let observed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let report = J::obj(vec![
        ("observed_unix", J::i(observed)),
        ("worktrees", J::Arr(worktrees)),
        ("containers", J::Arr(containers)),
        ("images", J::Arr(images)),
        ("volumes", J::Arr(volumes)),
        ("opt_candidates", J::Arr(opt)),
        ("docker_df", J::Str(run_stripped("docker", &["system", "df"])?)),
        (
            "policy",
            strs([
                "No deletion is authorized by this inventory.",
                "Protect all live containers, live/rollback images and live volumes.",
                "Protect active 065/066 worktrees and current deployment checkout.",
                "Unknown ownership or inactive-looking cache/artifact requires explicit owner review before deletion.",
            ]),
        ),
    ]);
    Ok(pyjson::dumps_with(&report, COMPACT_UTF8))
}

// ---------------------------------------------------------------- postgis-viewport

const CONTAINER: &str = "ovg066-postgis-fixture";
const TABLE: &str = "ovg066_fixture.features";
const ORG: &str = "00000000-0000-0000-0000-000000000001";
const PROJECT: &str = "00000000-0000-0000-0000-000000000002";
const BOX: &str = "ST_MakeEnvelope(105.51,20.51,105.52,20.52,4326)";
const DOMAIN: &str =
    "ST_CoveredBy(geometry, ST_MakeEnvelope(-180,-85.0511287798066,180,85.0511287798066,4326))";

fn valid_expression() -> String {
    format!(
        "content_revision=repeat('a',64) AND schema_revision=repeat('b',64) AND geometry_state='present' AND ST_SRID(geometry)=4326 AND ST_GeometryType(geometry)='ST_Point' AND {DOMAIN}"
    )
}

fn psql(sql: &str) -> Res<String> {
    let (ok, out) = capture(
        "docker",
        &[
            "exec",
            "-i",
            CONTAINER,
            "psql",
            "-X",
            "-qAt",
            "-v",
            "ON_ERROR_STOP=1",
            "-U",
            "postgres",
            "-d",
            "ovg066",
        ],
        Some(sql),
        true,
    )?;
    if ok {
        Ok(out.trim().to_owned())
    } else {
        Err("docker exec psql returned a non-zero exit status.".to_owned())
    }
}

fn scoped(sql: &str, mode: &str, org: &str) -> Res<String> {
    psql(&format!(
        "BEGIN READ ONLY; SET LOCAL ROLE openvietgis_runtime; SET LOCAL openvietgis.organization_id='{org}'; SET LOCAL openvietgis.project_id='{PROJECT}'; SET LOCAL ovg066.scope='{mode}'; SET LOCAL statement_timeout='15s'; {sql}; ROLLBACK;"
    ))
}

fn where_clause(scale: u64) -> String {
    format!(
        "organization_id='{ORG}' AND project_id='{PROJECT}' AND source_id='00000000-0000-0000-0000-{scale:012}'"
    )
}

fn viewport_query(scale: u64, mode: &str, candidate: bool, invalid: bool) -> String {
    let scope = where_clause(scale);
    let expected = if mode == "full" { scale } else { scale / 3 };
    let valid = if invalid {
        format!("({}) AND feature_id <> 'p00000003'", valid_expression())
    } else {
        valid_expression()
    };
    let summary = "summary AS MATERIALIZED (SELECT count(*) snapshot_count, coalesce(bool_and(valid IS TRUE),true) snapshot_valid FROM display)";
    let display = format!(
        "display AS {}MATERIALIZED (SELECT feature_id,geometry,({valid}) valid FROM {TABLE} WHERE {scope} LIMIT 50001)",
        if candidate { "NOT " } else { "" }
    );
    let matching = if candidate {
        format!(
            "SELECT feature_id,geometry,ST_NPoints(geometry) positions FROM {TABLE} CROSS JOIN summary WHERE {scope} AND geometry_state='present' AND snapshot_count={expected} AND snapshot_valid AND geometry && {BOX} AND ST_Intersects(geometry,{BOX})"
        )
    } else {
        format!(
            "SELECT feature_id,geometry,ST_NPoints(geometry) positions FROM display CROSS JOIN summary WHERE CASE WHEN snapshot_count={expected} AND snapshot_valid AND valid THEN ST_Intersects(geometry,{BOX}) ELSE false END"
        )
    };
    let mut sql = format!(
        "WITH {display}, {summary}, candidate AS MATERIALIZED ({matching} ORDER BY feature_id COLLATE \"C\" LIMIT 501) "
    );
    sql.push_str("SELECT snapshot_count,snapshot_valid,coalesce(array_agg(feature_id ORDER BY feature_id) FILTER (WHERE feature_id IS NOT NULL),'{}') AS ids FROM summary LEFT JOIN candidate ON true GROUP BY snapshot_count,snapshot_valid");
    sql
}

fn tile_query(scale: u64) -> String {
    format!(
        "SELECT feature_id FROM {TABLE} WHERE {} AND geometry_state='present' AND content_revision=repeat('a',64) AND schema_revision=repeat('b',64) AND ST_SRID(geometry)=4326 AND geometry && {BOX} AND ST_Intersects(geometry,{BOX}) ORDER BY feature_id COLLATE \"C\" LIMIT 10001",
        where_clause(scale)
    )
}

fn plan_indexes(plan: &J) -> Vec<String> {
    if let Some(name) = plan.get("Index Name") {
        return vec![name.as_str().unwrap_or_default().to_owned()];
    }
    plan.get("Plans")
        .and_then(J::as_array)
        .map(|children| children.iter().flat_map(plan_indexes).collect())
        .unwrap_or_default()
}

fn as_f64(value: &J) -> f64 {
    match value {
        J::Int(t) | J::Float(t) => t.parse().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

/// Five `EXPLAIN (ANALYZE,BUFFERS,FORMAT JSON)` runs; the median of an odd count is one sample.
fn measure(query: &str, mode: &str) -> Res<Vec<(String, J)>> {
    const COUNT: usize = 5;
    let mut plans = Vec::new();
    for _ in 0..COUNT {
        let text = scoped(
            &format!("EXPLAIN (ANALYZE,BUFFERS,FORMAT JSON) {query}"),
            mode,
            ORG,
        )?;
        match pyjson::parse(&text)? {
            J::Arr(mut items) if !items.is_empty() => plans.push(items.remove(0)),
            _ => return Err("EXPLAIN did not return a JSON plan array".to_owned()),
        }
    }
    let times: Vec<J> = plans
        .iter()
        .map(|p| get_or(p, "Execution Time", J::Null))
        .collect();
    let mut ordered = times.clone();
    ordered.sort_by(|a, b| as_f64(a).total_cmp(&as_f64(b)));
    let last = plans.last().cloned().unwrap_or(J::Null);
    let names: BTreeSet<String> = plan_indexes(&get_or(&last, "Plan", J::Null))
        .into_iter()
        .collect();
    Ok(vec![
        ("samples_ms".to_owned(), J::Arr(times)),
        ("median_ms".to_owned(), ordered[COUNT / 2].clone()),
        ("index_names".to_owned(), strs(names)),
        ("plan".to_owned(), last),
    ])
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn check(condition: bool, message: &str) -> Res<()> {
    if condition {
        Ok(())
    } else {
        Err(format!("AssertionError: {message}"))
    }
}

pub fn postgis_viewport(rest: &[String]) -> i32 {
    finish(postgis_report(rest))
}

fn postgis_report(rest: &[String]) -> Res<String> {
    if rest != ["--disposable-fixture"] {
        return Err("Explicit disposable fixture flag required".to_owned());
    }
    check(
        psql("SELECT current_database()")? == "ovg066",
        "database is not ovg066",
    )?;
    check(
        psql("SELECT count(*) FROM ovg066_fixture.features")? == "1230000",
        "fixture row count",
    )?;
    let database = psql("SELECT version() || ' / PostGIS ' || PostGIS_Lib_Version()")?;
    let mut tile: Vec<(String, J)> = Vec::new();
    let mut viewport: Vec<(String, J)> = Vec::new();
    let mut hashes: BTreeMap<String, String> = BTreeMap::new();
    // Compare the existing migration 0045 effect only inside this disposable DB.
    for leakproof in [false, true] {
        psql(&format!(
            "ALTER FUNCTION geometry_overlaps(geometry,geometry) {}",
            if leakproof {
                "LEAKPROOF"
            } else {
                "NOT LEAKPROOF"
            }
        ))?;
        for scale in [30_000u64, 100_000, 1_000_000] {
            for mode in ["full", "restricted"] {
                let key = format!(
                    "{scale}/{mode}/{}",
                    if leakproof { "True" } else { "False" }
                );
                let query = tile_query(scale);
                let mut entry = measure(&query, mode)?;
                let result = scoped(&query, mode, ORG)?;
                let hash = sha256_hex(result.as_bytes());
                let rows = if result.is_empty() {
                    0
                } else {
                    result.lines().count()
                };
                entry.push(("returned_rows".to_owned(), num(rows)));
                entry.push(("ordered_ids_sha256".to_owned(), J::s(&hash)));
                if leakproof {
                    let previous = hashes.get(&format!("{scale}/{mode}/False"));
                    check(previous == Some(&hash), "leakproof changed tile ordering")?;
                }
                hashes.insert(key.clone(), hash);
                tile.push((key, J::Obj(entry)));
            }
        }
        if leakproof {
            for mode in ["full", "restricted"] {
                let base = viewport_query(30_000, mode, false, false);
                let new = viewport_query(30_000, mode, true, false);
                check(
                    scoped(&base, mode, ORG)? == scoped(&new, mode, ORG)?,
                    "viewport result parity",
                )?;
                let invalid_base = scoped(&viewport_query(30_000, mode, false, true), mode, ORG)?;
                let invalid_new = scoped(&viewport_query(30_000, mode, true, true), mode, ORG)?;
                check(invalid_base == invalid_new, "invalid parity")?;
                check(invalid_base.ends_with("|f|{}"), &invalid_base)?;
                viewport.push((
                    mode.to_owned(),
                    J::obj(vec![
                        ("baseline", J::Obj(measure(&base, mode)?)),
                        ("candidate", J::Obj(measure(&new, mode)?)),
                    ]),
                ));
            }
        }
    }
    check(
        scoped(
            &tile_query(100_000),
            "full",
            "00000000-0000-0000-0000-000000000008",
        )?
        .is_empty(),
        "other tenant must be empty",
    )?;
    check(
        scoped(&tile_query(100_000), "full", "")?.is_empty(),
        "missing tenant must be empty",
    )?;
    // Restore the extension's original setting in this disposable database.
    psql("ALTER FUNCTION geometry_overlaps(geometry,geometry) NOT LEAKPROOF")?;
    let report = J::obj(vec![
        ("database", J::Str(database)),
        (
            "method",
            J::s("SQL only, five EXPLAIN ANALYZE executions per query, synthetic point data, 2 CPU/1GiB, simplified RLS; no HTTP/production claim"),
        ),
        ("tile", J::Obj(tile)),
        ("viewport", J::Obj(viewport)),
        (
            "checks",
            J::obj(vec![
                ("viewport_result_parity", J::Bool(true)),
                ("invalid_outside_bbox_fails_closed", J::Bool(true)),
                ("other_tenant_empty", J::Bool(true)),
                ("missing_tenant_empty", J::Bool(true)),
            ]),
        ),
    ]);
    Ok(pyjson::dumps_with(&report, pyjson::INDENT2))
}

// ---------------------------------------------------------------- qualification_gate

const SOAK_MISSING: &str = "A continuous 60-minute browser soak is missing";

/// A JSON int/float that is finite (`bool`, strings, NaN and infinities are rejected).
fn finite(value: &J) -> Option<f64> {
    match value {
        J::Int(_) | J::Float(_) => Some(as_f64(value)).filter(|v| v.is_finite()),
        _ => None,
    }
}

/// Fail-closed checks for browser lab samples; not release certification.
pub fn evaluate(report: &J, candidate: &str, require_soak: bool) -> Vec<String> {
    let mut failures: Vec<String> = Vec::new();
    if !crate::release::is_sha(candidate) {
        failures.push("Expected an exact 40-character candidate SHA".to_owned());
    }
    if report.as_object().is_none() {
        failures.push("Malformed browser report".to_owned());
        return failures;
    }
    if report.get("sha").and_then(J::as_str) != Some(candidate) {
        failures.push("Browser samples are not pinned to the expected candidate".to_owned());
    }
    if !matches!(report.get("failures"), Some(J::Arr(items)) if items.is_empty()) {
        failures.push("Browser workload contains failures or lacks a failure inventory".to_owned());
    }
    let Some(raw) = report.get("raw").filter(|r| r.as_object().is_some()) else {
        failures.push("Raw samples are missing".to_owned());
        return failures;
    };
    let metrics: [(&str, Option<u32>); 6] = [
        ("cold_shell_ms", None),
        ("cold_gis_ms", None),
        ("warm_shell_ms", Some(1000)),
        ("gis_to_cad_ms", Some(300)),
        ("cad_to_gis_ms", Some(300)),
        ("gis_to_3d_ms", Some(300)),
    ];
    for (metric, limit) in metrics {
        let values: Option<Vec<f64>> = raw
            .get(metric)
            .and_then(J::as_array)
            .filter(|items| items.len() >= 30)
            .and_then(|items| {
                items
                    .iter()
                    .map(|x| finite(x).filter(|v| *v >= 0.0))
                    .collect()
            });
        let Some(mut values) = values else {
            failures.push(format!(
                "{metric}: at least 30 finite independent/declared samples required"
            ));
            continue;
        };
        values.sort_by(f64::total_cmp);
        let index = (values.len() as f64 * 0.95).ceil() as usize - 1;
        let p95 = values[index];
        if let Some(limit) = limit {
            if p95 > f64::from(limit) {
                failures.push(format!("{metric}: p95 {p95:.3} ms exceeds {limit} ms"));
            }
        }
    }
    if require_soak {
        let Some(soak) = report.get("soak").filter(|s| s.as_object().is_some()) else {
            failures.push(SOAK_MISSING.to_owned());
            return failures;
        };
        let requested = soak.get("requested_seconds").and_then(finite);
        let elapsed = soak.get("elapsed_seconds").and_then(finite);
        let samples = soak
            .get("samples")
            .and_then(J::as_array)
            .filter(|s| s.len() >= 60);
        match (requested, elapsed, samples) {
            (Some(requested), Some(elapsed), Some(samples))
                if requested >= 3600.0 && elapsed >= 3600.0 =>
            {
                let times: Vec<Option<f64>> = samples
                    .iter()
                    .map(|s| s.get("elapsed_seconds").and_then(finite))
                    .collect();
                let broken = times.iter().any(|t| !matches!(t, Some(v) if *v >= 0.0)) || {
                    let t: Vec<f64> = times.iter().flatten().copied().collect();
                    let last = t[t.len() - 1];
                    t[0] > 30.0
                        || last < 3540.0
                        || last > elapsed
                        || t.windows(2)
                            .any(|w| !(w[1] - w[0] > 0.0 && w[1] - w[0] <= 90.0))
                };
                if broken {
                    failures.push("Soak sampling continuity is not proven".to_owned());
                }
            }
            _ => failures.push(SOAK_MISSING.to_owned()),
        }
    }
    failures
}

pub fn qualification_gate(rest: &[String]) -> i32 {
    // `args::Args::flag` is test-only, so the boolean is read from argv directly.
    let require_soak = rest.iter().any(|a| a == "--require-soak");
    let parsed = match args::parse(rest, &["candidate"], &["require-soak"]) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("error: {error}");
            return 2;
        }
    };
    let (Some(path), Ok(candidate)) = (parsed.positional.first(), parsed.req("candidate")) else {
        eprintln!("error: report and --candidate are required");
        return 2;
    };
    if parsed.positional.len() > 1 {
        eprintln!(
            "error: unrecognized arguments: {}",
            parsed.positional[1..].join(" ")
        );
        return 2;
    }
    let report = match std::fs::read_to_string(path)
        .map_err(|e| format!("{path}: {e}"))
        .and_then(|text| pyjson::parse(&text))
    {
        Ok(report) => report,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    let failures = evaluate(&report, candidate, require_soak);
    let out = J::obj(vec![
        (
            "scope",
            J::s("browser lab timing only; no process/GPU/RUM or release approval"),
        ),
        ("candidate", J::s(candidate)),
        ("passed", J::Bool(failures.is_empty())),
        ("failures", strs(&failures)),
    ]);
    println!("{}", pyjson::dumps(&out));
    i32::from(!failures.is_empty())
}

// ---------------------------------------------------------------- TOML subset

mod toml {
    use ovg_pyjson::J;

    type R<T> = Result<T, String>;

    struct P<'a> {
        s: &'a str,
        i: usize,
    }

    /// Navigate (creating tables) to the table at `keys`; arrays of tables resolve to their last element.
    fn table_mut<'a>(root: &'a mut J, keys: &[String]) -> R<&'a mut Vec<(String, J)>> {
        let mut node = root;
        for key in keys {
            let J::Obj(entries) = node else {
                return Err(format!("TOML: {key} is not inside a table"));
            };
            let index = match entries.iter().position(|(k, _)| k == key) {
                Some(index) => index,
                None => {
                    entries.push((key.clone(), J::Obj(vec![])));
                    entries.len() - 1
                }
            };
            node = &mut entries[index].1;
            if let J::Arr(items) = node {
                node = items
                    .last_mut()
                    .ok_or_else(|| "TOML: empty array of tables".to_owned())?;
            }
        }
        match node {
            J::Obj(entries) => Ok(entries),
            _ => Err("TOML: key is not a table".to_owned()),
        }
    }

    fn push_array_table(root: &mut J, keys: &[String]) -> R<()> {
        let (last, parents) = keys.split_last().ok_or("TOML: empty table header")?;
        let parent = table_mut(root, parents)?;
        match parent.iter_mut().find(|(k, _)| k == last) {
            None => parent.push((last.clone(), J::Arr(vec![J::Obj(vec![])]))),
            Some((_, J::Arr(items))) => items.push(J::Obj(vec![])),
            Some(_) => return Err(format!("TOML: {last} is not an array of tables")),
        }
        Ok(())
    }

    pub fn parse(text: &str) -> R<J> {
        let mut p = P { s: text, i: 0 };
        let mut root = J::Obj(vec![]);
        let mut current: Vec<String> = Vec::new();
        loop {
            p.skip_all();
            if p.i >= p.s.len() {
                return Ok(root);
            }
            if p.peek() == Some(b'[') {
                let array = p.s[p.i..].starts_with("[[");
                p.i += if array { 2 } else { 1 };
                let keys = p.key_path()?;
                p.skip_ws();
                let close = if array { "]]" } else { "]" };
                if !p.s[p.i..].starts_with(close) {
                    return Err(p.err("unterminated table header"));
                }
                p.i += close.len();
                if array {
                    push_array_table(&mut root, &keys)?;
                } else {
                    table_mut(&mut root, &keys)?;
                }
                current = keys;
            } else {
                let keys = p.key_path()?;
                p.skip_ws();
                if p.peek() != Some(b'=') {
                    return Err(p.err("expected '='"));
                }
                p.i += 1;
                p.skip_ws();
                let value = p.value()?;
                let (last, parents) = keys.split_last().ok_or("TOML: empty key")?;
                let mut full = current.clone();
                full.extend(parents.iter().cloned());
                let table = table_mut(&mut root, &full)?;
                if table.iter().any(|(k, _)| k == last) {
                    return Err(format!("TOML: duplicate key {last}"));
                }
                table.push((last.clone(), value));
            }
            p.skip_ws();
            p.skip_comment();
            if !matches!(p.peek(), None | Some(b'\n') | Some(b'\r')) {
                return Err(p.err("unexpected characters after value"));
            }
        }
    }

    impl P<'_> {
        fn peek(&self) -> Option<u8> {
            self.s.as_bytes().get(self.i).copied()
        }

        fn err(&self, message: &str) -> String {
            format!("TOML error at offset {}: {message}", self.i)
        }

        fn skip_ws(&mut self) {
            while matches!(self.peek(), Some(b' ' | b'\t')) {
                self.i += 1;
            }
        }

        fn skip_comment(&mut self) {
            if self.peek() == Some(b'#') {
                while !matches!(self.peek(), None | Some(b'\n')) {
                    self.i += 1;
                }
            }
        }

        fn skip_all(&mut self) {
            loop {
                self.skip_ws();
                self.skip_comment();
                if matches!(self.peek(), Some(b'\n' | b'\r')) {
                    self.i += 1;
                } else {
                    return;
                }
            }
        }

        fn key_path(&mut self) -> R<Vec<String>> {
            let mut keys = Vec::new();
            loop {
                self.skip_ws();
                match self.peek() {
                    Some(b'"' | b'\'') => keys.push(self.string()?),
                    _ => {
                        let start = self.i;
                        while matches!(self.peek(), Some(b) if b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                        {
                            self.i += 1;
                        }
                        if start == self.i {
                            return Err(self.err("expected a key"));
                        }
                        keys.push(self.s[start..self.i].to_owned());
                    }
                }
                self.skip_ws();
                if self.peek() == Some(b'.') {
                    self.i += 1;
                } else {
                    return Ok(keys);
                }
            }
        }

        fn string(&mut self) -> R<String> {
            let rest = &self.s[self.i..];
            let (quote, multi) = if rest.starts_with("\"\"\"") {
                ('"', true)
            } else if rest.starts_with("'''") {
                ('\'', true)
            } else if rest.starts_with('"') {
                ('"', false)
            } else {
                ('\'', false)
            };
            let open = if multi { 3 } else { 1 };
            let triple = quote.to_string().repeat(3);
            let body = &rest[open..];
            let mut j = 0;
            if multi {
                if body.starts_with("\r\n") {
                    j = 2;
                } else if body.starts_with('\n') {
                    j = 1;
                }
            }
            let mut out = String::new();
            loop {
                let Some(c) = body[j..].chars().next() else {
                    return Err(self.err("unterminated string"));
                };
                if multi && body[j..].starts_with(&triple) {
                    let mut extra = 0;
                    while extra < 2 && body[j + 3 + extra..].starts_with(quote) {
                        extra += 1;
                    }
                    out.push_str(&quote.to_string().repeat(extra));
                    j += 3 + extra;
                    break;
                }
                if !multi && c == quote {
                    j += 1;
                    break;
                }
                if !multi && c == '\n' {
                    return Err(self.err("newline in single-line string"));
                }
                if quote == '"' && c == '\\' {
                    j += 1;
                    let Some(e) = body[j..].chars().next() else {
                        return Err(self.err("bad escape"));
                    };
                    j += e.len_utf8();
                    match e {
                        'b' => out.push('\u{8}'),
                        't' => out.push('\t'),
                        'n' => out.push('\n'),
                        'f' => out.push('\u{c}'),
                        'r' => out.push('\r'),
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        'u' | 'U' => {
                            let width = if e == 'u' { 4 } else { 8 };
                            let hex = body
                                .get(j..j + width)
                                .ok_or_else(|| self.err("bad unicode escape"))?;
                            let ch = u32::from_str_radix(hex, 16)
                                .ok()
                                .and_then(char::from_u32)
                                .ok_or_else(|| self.err("bad unicode escape"))?;
                            out.push(ch);
                            j += width;
                        }
                        ' ' | '\t' | '\r' | '\n' if multi => {
                            // Line-ending backslash trims the following whitespace and newlines.
                            while matches!(body[j..].chars().next(), Some(' ' | '\t' | '\r' | '\n'))
                            {
                                j += 1;
                            }
                        }
                        _ => return Err(self.err("unknown escape")),
                    }
                    continue;
                }
                out.push(c);
                j += c.len_utf8();
            }
            self.i += open + j;
            Ok(out)
        }

        fn value(&mut self) -> R<J> {
            match self.peek() {
                Some(b'"' | b'\'') => Ok(J::Str(self.string()?)),
                Some(b'[') => {
                    self.i += 1;
                    let mut items = Vec::new();
                    loop {
                        self.skip_all();
                        if self.peek() == Some(b']') {
                            self.i += 1;
                            return Ok(J::Arr(items));
                        }
                        items.push(self.value()?);
                        self.skip_all();
                        match self.peek() {
                            Some(b',') => self.i += 1,
                            Some(b']') => {}
                            _ => return Err(self.err("expected ',' or ']'")),
                        }
                    }
                }
                Some(b'{') => {
                    self.i += 1;
                    let mut table = J::Obj(vec![]);
                    loop {
                        self.skip_ws();
                        if self.peek() == Some(b'}') {
                            self.i += 1;
                            return Ok(table);
                        }
                        let keys = self.key_path()?;
                        self.skip_ws();
                        if self.peek() != Some(b'=') {
                            return Err(self.err("expected '='"));
                        }
                        self.i += 1;
                        self.skip_ws();
                        let value = self.value()?;
                        let (last, parents) = keys.split_last().ok_or("TOML: empty key")?;
                        table_mut(&mut table, parents)?.push((last.clone(), value));
                        self.skip_ws();
                        match self.peek() {
                            Some(b',') => self.i += 1,
                            Some(b'}') => {}
                            _ => return Err(self.err("expected ',' or '}'")),
                        }
                    }
                }
                _ => {
                    let start = self.i;
                    while !matches!(
                        self.peek(),
                        None | Some(b' ' | b'\t' | b'\r' | b'\n' | b',' | b']' | b'}' | b'#')
                    ) {
                        self.i += 1;
                    }
                    classify(&self.s[start..self.i]).ok_or_else(|| self.err("expected a value"))
                }
            }
        }
    }

    fn classify(token: &str) -> Option<J> {
        match token {
            "" => return None,
            "true" => return Some(J::Bool(true)),
            "false" => return Some(J::Bool(false)),
            "inf" | "+inf" => return Some(J::Float("inf".to_owned())),
            "-inf" => return Some(J::Float("-inf".to_owned())),
            "nan" | "+nan" | "-nan" => return Some(J::Float("nan".to_owned())),
            _ => {}
        }
        let clean = token.replace('_', "");
        for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
            if let Some(digits) = clean.strip_prefix(prefix) {
                return i128::from_str_radix(digits, radix)
                    .ok()
                    .map(|v| J::Int(v.to_string()));
            }
        }
        if let Ok(value) = clean.parse::<i128>() {
            return Some(J::Int(value.to_string()));
        }
        if clean.parse::<f64>().is_ok() {
            return Some(J::Float(clean));
        }
        // shortcut: dates/times are kept as text (tomllib yields datetime objects no manifest output uses).
        Some(J::Str(token.to_owned()))
    }
}

// ---------------------------------------------------------------- YAML subset

mod yaml {
    use ovg_pyjson::J;

    type R<T> = Result<T, String>;

    struct P {
        lines: Vec<String>,
        at: usize,
    }

    pub fn parse(text: &str) -> R<J> {
        let mut p = P {
            lines: text.lines().map(str::to_owned).collect(),
            at: 0,
        };
        p.skip_blank();
        if p.lines.get(p.at).is_some_and(|l| l.trim_end() == "---") {
            p.at += 1;
        }
        let value = p.block(0)?;
        p.skip_blank();
        match p.lines.get(p.at) {
            Some(line) if line.trim_end() != "..." => Err(format!(
                "unsupported or misindented YAML at line {}: {}",
                p.at + 1,
                line.trim()
            )),
            _ => Ok(value),
        }
    }

    fn indent_of(line: &str) -> usize {
        line.bytes().take_while(|b| *b == b' ').count()
    }

    fn is_seq_item(body: &str) -> bool {
        body == "-" || body.starts_with("- ")
    }

    /// Mapping key and the text after its colon, when `body` is a block-mapping line.
    fn key_split(body: &str) -> Option<(String, &str)> {
        if body.starts_with('"') || body.starts_with('\'') {
            let (key, end) = quoted(body).ok().flatten()?;
            let after = body[end..].trim_start().strip_prefix(':')?;
            return (after.is_empty() || after.starts_with([' ', '\t']))
                .then(|| (key, after.trim_start()));
        }
        if body.starts_with(['[', '{', '&', '*', '!', '|', '>', '%', '@', '`', '#']) {
            return None;
        }
        let bytes = body.as_bytes();
        for (i, b) in bytes.iter().enumerate() {
            if *b == b':' && bytes.get(i + 1).is_none_or(|n| *n == b' ' || *n == b'\t') {
                let key = body[..i].trim_end();
                return (!key.is_empty()).then(|| (key.to_owned(), body[i + 1..].trim_start()));
            }
            if *b == b'#' && i > 0 && bytes[i - 1] == b' ' {
                return None;
            }
        }
        None
    }

    /// Parse a quoted scalar at the start of `text`; `Ok(None)` when the closing quote is missing.
    fn quoted(text: &str) -> R<Option<(String, usize)>> {
        let double = text.starts_with('"');
        let mut out = String::new();
        let mut chars = text.char_indices().skip(1).peekable();
        while let Some((i, c)) = chars.next() {
            match c {
                '"' if double => return Ok(Some((out, i + 1))),
                '\'' if !double => {
                    if matches!(chars.peek(), Some((_, '\''))) {
                        chars.next();
                        out.push('\'');
                    } else {
                        return Ok(Some((out, i + 1)));
                    }
                }
                '\\' if double => {
                    let Some((_, e)) = chars.next() else {
                        return Ok(None);
                    };
                    match e {
                        'n' => out.push('\n'),
                        't' | '\t' => out.push('\t'),
                        'r' => out.push('\r'),
                        '0' => out.push('\0'),
                        'a' => out.push('\u{7}'),
                        'b' => out.push('\u{8}'),
                        'e' => out.push('\u{1b}'),
                        'f' => out.push('\u{c}'),
                        'v' => out.push('\u{b}'),
                        ' ' | '"' | '/' | '\\' => out.push(e),
                        'N' => out.push('\u{85}'),
                        '_' => out.push('\u{a0}'),
                        'L' => out.push('\u{2028}'),
                        'P' => out.push('\u{2029}'),
                        'x' | 'u' | 'U' => {
                            let width = match e {
                                'x' => 2,
                                'u' => 4,
                                _ => 8,
                            };
                            let hex: String = (0..width)
                                .filter_map(|_| chars.next().map(|(_, c)| c))
                                .collect();
                            let ch = u32::from_str_radix(&hex, 16)
                                .ok()
                                .and_then(char::from_u32)
                                .ok_or("bad escape in double-quoted scalar")?;
                            out.push(ch);
                        }
                        '\n' => {
                            // Escaped line break: join without a space and drop next-line indentation.
                            while matches!(chars.peek(), Some((_, ' ' | '\t'))) {
                                chars.next();
                            }
                        }
                        other => return Err(format!("unknown escape \\{other}")),
                    }
                }
                '\n' => {
                    while out.ends_with([' ', '\t']) {
                        out.pop();
                    }
                    let mut breaks = 1;
                    while let Some((_, n)) = chars.peek() {
                        match n {
                            ' ' | '\t' => {
                                chars.next();
                            }
                            '\n' => {
                                breaks += 1;
                                chars.next();
                            }
                            _ => break,
                        }
                    }
                    if breaks == 1 {
                        out.push(' ');
                    } else {
                        out.push_str(&"\n".repeat(breaks - 1));
                    }
                }
                other => out.push(other),
            }
        }
        Ok(None)
    }

    /// Open `[`/`{` minus closed ones, ignoring quotes and comments.
    fn flow_depth(text: &str) -> i32 {
        let (mut depth, mut quote, mut prev) = (0, None::<char>, ' ');
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            match quote {
                Some(q) => {
                    if c == '\\' && q == '"' {
                        chars.next();
                    } else if c == q {
                        quote = None;
                    }
                }
                None => match c {
                    '"' | '\'' => quote = Some(c),
                    '#' if prev.is_whitespace() => {
                        for n in chars.by_ref() {
                            if n == '\n' {
                                break;
                            }
                        }
                    }
                    '[' | '{' => depth += 1,
                    ']' | '}' => depth -= 1,
                    _ => {}
                },
            }
            prev = c;
        }
        depth
    }

    fn cut_comment(text: &str) -> &str {
        let bytes = text.as_bytes();
        if bytes.first() == Some(&b'#') {
            return "";
        }
        for i in 1..bytes.len() {
            if bytes[i] == b'#' && (bytes[i - 1] == b' ' || bytes[i - 1] == b'\t') {
                return text[..i].trim_end();
            }
        }
        text.trim_end()
    }

    /// YAML 1.1 plain-scalar resolution as PyYAML's safe loader does (no timestamps).
    fn resolve(text: &str) -> J {
        match text {
            "" | "~" | "null" | "Null" | "NULL" => return J::Null,
            "yes" | "Yes" | "YES" | "true" | "True" | "TRUE" | "on" | "On" | "ON" => {
                return J::Bool(true)
            }
            "no" | "No" | "NO" | "false" | "False" | "FALSE" | "off" | "Off" | "OFF" => {
                return J::Bool(false)
            }
            ".inf" | ".Inf" | ".INF" | "+.inf" | "+.Inf" | "+.INF" => {
                return J::Float("inf".to_owned())
            }
            "-.inf" | "-.Inf" | "-.INF" => return J::Float("-inf".to_owned()),
            ".nan" | ".NaN" | ".NAN" => return J::Float("nan".to_owned()),
            _ => {}
        }
        let clean = text.replace('_', "");
        let unsigned = clean.trim_start_matches(['+', '-']);
        let negative = clean.starts_with('-');
        let digits = !unsigned.is_empty() && unsigned.bytes().all(|b| b.is_ascii_digit());
        if digits && (unsigned == "0" || !unsigned.starts_with('0')) {
            return J::Int(format!("{}{unsigned}", if negative { "-" } else { "" }));
        }
        let radix = if digits && unsigned.len() > 1 && unsigned.bytes().all(|b| b < b'8') {
            Some((unsigned, 8))
        } else if let Some(hex) = unsigned.strip_prefix("0x") {
            Some((hex, 16))
        } else {
            unsigned.strip_prefix("0b").map(|bin| (bin, 2))
        };
        if let Some((body, base)) = radix {
            if let Ok(value) = i128::from_str_radix(body, base) {
                return J::Int(format!("{}{value}", if negative { "-" } else { "" }));
            }
        }
        // PyYAML float: digits '.' digits? exponent? (a dot is required).
        let float_like = clean.contains('.')
            && clean
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'))
            && clean.bytes().any(|b| b.is_ascii_digit())
            && clean.parse::<f64>().is_ok();
        if float_like {
            return J::Float(clean);
        }
        J::Str(text.to_owned())
    }

    impl P {
        fn skip_blank(&mut self) {
            while self
                .lines
                .get(self.at)
                .is_some_and(|l| l.trim().is_empty() || l.trim_start().starts_with('#'))
            {
                self.at += 1;
            }
        }

        fn block(&mut self, min: usize) -> R<J> {
            self.skip_blank();
            let Some(line) = self.lines.get(self.at) else {
                return Ok(J::Null);
            };
            let n = indent_of(line);
            if n < min {
                return Ok(J::Null);
            }
            let body = line[n..].to_owned();
            if body.starts_with('\t') {
                return Err(format!("tab indentation at line {}", self.at + 1));
            }
            if is_seq_item(&body) {
                self.seq(n)
            } else if key_split(&body).is_some() {
                self.map(n)
            } else {
                self.at += 1;
                self.inline(&body, n as isize - 1)
            }
        }

        fn seq(&mut self, n: usize) -> R<J> {
            let mut items = Vec::new();
            loop {
                self.skip_blank();
                let Some(line) = self.lines.get(self.at) else {
                    break;
                };
                if indent_of(line) != n || !is_seq_item(&line[n..]) {
                    break;
                }
                let after = &line[n + 1..];
                let trimmed = after.trim_start();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    self.at += 1;
                    items.push(self.block(n + 1)?);
                } else {
                    // Re-read the item text as a block at its own column (`- key: v` compact maps).
                    let column = n + 1 + (after.len() - trimmed.len());
                    self.lines[self.at] = format!("{}{trimmed}", " ".repeat(column));
                    items.push(self.block(column)?);
                }
            }
            Ok(J::Arr(items))
        }

        fn map(&mut self, n: usize) -> R<J> {
            let mut entries: Vec<(String, J)> = Vec::new();
            loop {
                self.skip_blank();
                let Some(line) = self.lines.get(self.at) else {
                    break;
                };
                if indent_of(line) != n {
                    break;
                }
                let body = line[n..].to_owned();
                if is_seq_item(&body) {
                    break;
                }
                let Some((key, rest)) = key_split(&body) else {
                    break;
                };
                let rest = rest.to_owned();
                self.at += 1;
                let value = if cut_comment(&rest).is_empty() {
                    self.skip_blank();
                    // (indent, starts a sequence item) of the next content line.
                    let next = self.lines.get(self.at).map(|l| {
                        let m = indent_of(l);
                        (m, is_seq_item(&l[m..]))
                    });
                    match next {
                        Some((m, _)) if m > n => self.block(n + 1)?,
                        // A sequence may sit at the same indent as its parent key.
                        Some((m, true)) if m == n => self.seq(n)?,
                        _ => J::Null,
                    }
                } else {
                    self.inline(&rest, n as isize)?
                };
                match entries.iter_mut().find(|(k, _)| *k == key) {
                    Some(slot) => slot.1 = value,
                    None => entries.push((key, value)),
                }
            }
            Ok(J::Obj(entries))
        }

        /// A scalar or flow collection that starts on the current text; `parent` is the indent of
        /// the owning collection (continuation lines must be indented deeper).
        fn inline(&mut self, text: &str, parent: isize) -> R<J> {
            let t = text.trim();
            if t.starts_with('|') || t.starts_with('>') {
                return self.block_scalar(t, parent);
            }
            if t.starts_with('"') || t.starts_with('\'') {
                let mut buffer = t.to_owned();
                loop {
                    if let Some((value, end)) = quoted(&buffer)? {
                        let tail = buffer[end..].trim();
                        if !(tail.is_empty() || tail.starts_with('#')) {
                            return Err(format!("unexpected text after quoted scalar: {tail}"));
                        }
                        return Ok(J::Str(value));
                    }
                    let Some(next) = self.lines.get(self.at) else {
                        return Err("unterminated quoted scalar".to_owned());
                    };
                    buffer.push('\n');
                    buffer.push_str(next);
                    self.at += 1;
                }
            }
            if t.starts_with('[') || t.starts_with('{') {
                let mut buffer = t.to_owned();
                while flow_depth(&buffer) > 0 {
                    let Some(next) = self.lines.get(self.at) else {
                        return Err("unterminated flow collection".to_owned());
                    };
                    buffer.push('\n');
                    buffer.push_str(next);
                    self.at += 1;
                }
                let mut flow = Flow { s: &buffer, i: 0 };
                let value = flow.value()?;
                flow.skip_ws();
                return if flow.i >= buffer.len() {
                    Ok(value)
                } else {
                    Err(format!(
                        "unexpected text after flow collection: {}",
                        &buffer[flow.i..]
                    ))
                };
            }
            if t.starts_with(['&', '*', '!']) {
                return Err(format!("unsupported YAML anchor/alias/tag: {t}"));
            }
            let mut scalar = cut_comment(t).to_owned();
            // Plain scalars may continue on following, deeper-indented lines.
            loop {
                let mut look = self.at;
                while self.lines.get(look).is_some_and(|l| l.trim().is_empty()) {
                    look += 1;
                }
                let Some(next) = self.lines.get(look) else {
                    break;
                };
                if (indent_of(next) as isize) <= parent || next.trim_start().starts_with('#') {
                    break;
                }
                let blanks = look - self.at;
                scalar.push_str(&if blanks == 0 {
                    " ".to_owned()
                } else {
                    "\n".repeat(blanks)
                });
                scalar.push_str(cut_comment(next.trim()));
                self.at = look + 1;
            }
            Ok(resolve(&scalar))
        }

        fn block_scalar(&mut self, header: &str, parent: isize) -> R<J> {
            let folded = header.starts_with('>');
            let (mut chomp, mut explicit) = ('c', None::<usize>);
            for c in header[1..].chars() {
                match c {
                    '-' => chomp = '-',
                    '+' => chomp = '+',
                    '1'..='9' => explicit = Some(c as usize - '0' as usize),
                    ' ' | '\t' | '#' => break,
                    _ => return Err(format!("bad block scalar header: {header}")),
                }
            }
            let mut look = self.at;
            while self.lines.get(look).is_some_and(|l| l.trim().is_empty()) {
                look += 1;
            }
            let block_indent = match (explicit, self.lines.get(look)) {
                (Some(digit), _) => Some(parent.max(0) as usize + digit),
                (None, Some(first)) if (indent_of(first) as isize) > parent => {
                    Some(indent_of(first))
                }
                _ => None,
            };
            let mut raw: Vec<String> = Vec::new();
            if let Some(width) = block_indent {
                while let Some(line) = self.lines.get(self.at) {
                    if line.trim().is_empty() {
                        raw.push(line.get(width..).unwrap_or("").to_owned());
                    } else if indent_of(line) >= width {
                        raw.push(line[width..].to_owned());
                    } else {
                        break;
                    }
                    self.at += 1;
                }
            }
            let mut end = raw.len();
            while end > 0 && raw[end - 1].trim().is_empty() {
                end -= 1;
            }
            let trailing = raw.len() - end;
            let body = &raw[..end];
            let mut text = if folded { fold(body) } else { body.join("\n") };
            match chomp {
                '-' => {}
                '+' => {
                    if !body.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(&"\n".repeat(trailing));
                }
                _ => {
                    if !body.is_empty() {
                        text.push('\n');
                    }
                }
            }
            Ok(J::Str(text))
        }
    }

    fn fold(body: &[String]) -> String {
        let (mut out, mut pending, mut seen, mut prev_more) = (String::new(), 0usize, false, false);
        for line in body {
            if line.is_empty() {
                pending += 1;
                continue;
            }
            let more = line.starts_with([' ', '\t']);
            if !seen {
                out.push_str(&"\n".repeat(pending));
            } else if !more && !prev_more {
                out.push_str(&if pending == 0 {
                    " ".to_owned()
                } else {
                    "\n".repeat(pending)
                });
            } else {
                out.push_str(&"\n".repeat(pending + 1));
            }
            out.push_str(line);
            (pending, seen, prev_more) = (0, true, more);
        }
        out
    }

    /// Single-pass reader for `[...]` / `{...}` (newlines and comments count as whitespace).
    struct Flow<'a> {
        s: &'a str,
        i: usize,
    }

    impl Flow<'_> {
        fn peek(&self) -> Option<char> {
            self.s[self.i..].chars().next()
        }

        fn skip_ws(&mut self) {
            while let Some(c) = self.peek() {
                if c.is_whitespace() {
                    self.i += c.len_utf8();
                } else if c == '#'
                    && (self.i == 0 || self.s[..self.i].ends_with(char::is_whitespace))
                {
                    while let Some(skipped) = self.peek().filter(|c| *c != '\n') {
                        self.i += skipped.len_utf8();
                    }
                } else {
                    break;
                }
            }
        }

        fn scalar(&mut self, key: bool) -> R<J> {
            if matches!(self.peek(), Some('"' | '\'')) {
                let (value, end) =
                    quoted(&self.s[self.i..])?.ok_or("unterminated quoted scalar in flow")?;
                self.i += end;
                return Ok(J::Str(value));
            }
            let start = self.i;
            while let Some(c) = self.peek() {
                let rest = &self.s[self.i + c.len_utf8()..];
                let ends = matches!(c, ',' | ']' | '}' | '[' | '{')
                    || (c == ':'
                        && (rest.is_empty() || rest.starts_with([' ', '\n', ',', ']', '}'])))
                    || (c == '#' && self.s[..self.i].ends_with(char::is_whitespace));
                if ends {
                    break;
                }
                self.i += c.len_utf8();
            }
            let text = self.s[start..self.i]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            Ok(if key { J::Str(text) } else { resolve(&text) })
        }

        fn value(&mut self) -> R<J> {
            self.skip_ws();
            match self.peek() {
                Some('[') => {
                    self.i += 1;
                    let mut items = Vec::new();
                    loop {
                        self.skip_ws();
                        match self.peek() {
                            Some(']') => {
                                self.i += 1;
                                return Ok(J::Arr(items));
                            }
                            Some(',') => self.i += 1,
                            None => return Err("unterminated flow sequence".to_owned()),
                            _ => items.push(self.value()?),
                        }
                    }
                }
                Some('{') => {
                    self.i += 1;
                    let mut entries: Vec<(String, J)> = Vec::new();
                    loop {
                        self.skip_ws();
                        match self.peek() {
                            Some('}') => {
                                self.i += 1;
                                return Ok(J::Obj(entries));
                            }
                            Some(',') => self.i += 1,
                            None => return Err("unterminated flow mapping".to_owned()),
                            _ => {
                                let key = match self.scalar(true)? {
                                    J::Str(k) => k,
                                    _ => String::new(),
                                };
                                self.skip_ws();
                                let value = if self.peek() == Some(':') {
                                    self.i += 1;
                                    self.skip_ws();
                                    if matches!(self.peek(), Some(',' | '}')) {
                                        J::Null
                                    } else {
                                        self.value()?
                                    }
                                } else {
                                    J::Null
                                };
                                match entries.iter_mut().find(|(k, _)| *k == key) {
                                    Some(slot) => slot.1 = value,
                                    None => entries.push((key, value)),
                                }
                            }
                        }
                    }
                }
                Some(_) => self.scalar(false),
                None => Err("unexpected end of flow collection".to_owned()),
            }
        }
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn floats(count: usize, value: i64) -> J {
        J::Arr((0..count).map(|_| J::i(value)).collect())
    }

    fn report() -> J {
        let raw: Vec<(&str, J)> = [
            "cold_shell_ms",
            "cold_gis_ms",
            "warm_shell_ms",
            "gis_to_cad_ms",
            "cad_to_gis_ms",
            "gis_to_3d_ms",
        ]
        .iter()
        .map(|key| (*key, floats(30, 100)))
        .collect();
        J::obj(vec![
            ("sha", J::s(SHA)),
            ("failures", J::Arr(vec![])),
            ("raw", J::obj(raw)),
        ])
    }

    fn set(node: &mut J, path: &[&str], value: J) {
        let J::Obj(entries) = node else {
            panic!("not an object")
        };
        if path.len() == 1 {
            put(entries, path[0], value);
            return;
        }
        let child = &mut entries
            .iter_mut()
            .find(|(k, _)| k == path[0])
            .expect("key")
            .1;
        set(child, &path[1..], value);
    }

    fn soak(requested: J, elapsed: J, times: Vec<i64>) -> J {
        J::obj(vec![
            ("requested_seconds", requested),
            ("elapsed_seconds", elapsed),
            (
                "samples",
                J::Arr(
                    times
                        .into_iter()
                        .map(|t| J::obj(vec![("elapsed_seconds", J::i(t))]))
                        .collect(),
                ),
            ),
        ])
    }

    #[test]
    fn lab_gate_requires_actual_raw_samples_and_expected_source() {
        assert!(evaluate(&report(), SHA, false).is_empty());
        let mut bad = report();
        set(&mut bad, &["sha"], J::s(&"b".repeat(40)));
        assert!(!evaluate(&bad, SHA, false).is_empty());
        let mut bad = report();
        set(&mut bad, &["raw", "cold_gis_ms"], floats(5, 100));
        assert!(evaluate(&bad, SHA, false)
            .iter()
            .any(|f| f.contains("cold_gis_ms")));
    }

    #[test]
    fn invalid_samples_cannot_be_a_pass() {
        for bad_value in [
            J::Null,
            J::Bool(true),
            J::i(-1),
            J::Float("NaN".to_owned()),
            J::Float("Infinity".to_owned()),
            J::s("100"),
        ] {
            let mut bad = report();
            let mut samples = vec![bad_value];
            samples.extend((1..30).map(|_| J::i(100)));
            set(&mut bad, &["raw", "warm_shell_ms"], J::Arr(samples));
            assert!(!evaluate(&bad, SHA, false).is_empty());
        }
    }

    #[test]
    fn reported_summary_cannot_hide_slow_raw_samples() {
        let mut bad = report();
        let mut samples: Vec<J> = (0..27).map(|_| J::i(100)).collect();
        samples.extend((0..3).map(|_| J::i(1500)));
        set(&mut bad, &["raw", "gis_to_cad_ms"], J::Arr(samples));
        assert!(evaluate(&bad, SHA, false)
            .iter()
            .any(|f| f.contains("exceeds")));
    }

    #[test]
    fn soak_needs_a_full_continuous_interval() {
        let mut value = report();
        assert!(!evaluate(&value, SHA, true).is_empty());
        let minutes: Vec<i64> = (0..60).map(|n| n * 60).collect();
        set(
            &mut value,
            &["soak"],
            soak(J::i(3600), J::i(3600), minutes.clone()),
        );
        assert!(evaluate(&value, SHA, true).is_empty());
        let mut broken = minutes;
        broken[59] = 100;
        set(&mut value, &["soak"], soak(J::i(3600), J::i(3600), broken));
        assert!(!evaluate(&value, SHA, true).is_empty());
    }

    #[test]
    fn soak_duplicate_timestamps_and_nonfinite_duration_do_not_prove_coverage() {
        let mut value = report();
        set(
            &mut value,
            &["soak"],
            soak(J::i(3600), J::i(3600), vec![3540; 60]),
        );
        assert!(!evaluate(&value, SHA, true).is_empty());
        let minutes: Vec<i64> = (0..60).map(|n| n * 60).collect();
        set(
            &mut value,
            &["soak"],
            soak(J::Float("NaN".to_owned()), J::i(3600), minutes),
        );
        assert!(!evaluate(&value, SHA, true).is_empty());
        assert!(!evaluate(&report(), "main", false).is_empty());
    }

    #[test]
    fn malformed_soak_is_a_reported_failure() {
        for bad_soak in [
            J::Null,
            J::Arr(vec![]),
            J::Arr(vec![J::i(1)]),
            J::s("invalid"),
            J::i(1),
            J::Bool(true),
        ] {
            let mut value = report();
            set(&mut value, &["soak"], bad_soak);
            assert!(evaluate(&value, SHA, true)
                .iter()
                .any(|f| f.contains("soak")));
        }
    }

    #[test]
    fn gate_cli_rejects_missing_arguments_with_usage_status() {
        assert_eq!(qualification_gate(&[]), 2);
        assert_eq!(qualification_gate(&["r.json".to_owned()]), 2);
    }

    #[test]
    fn posix_path_helpers_match_posixpath() {
        assert_eq!(posix_dirname("a/b/c.rs"), "a/b");
        assert_eq!(posix_dirname("c.rs"), "");
        assert_eq!(posix_normpath("a/b/../c/./d"), "a/c/d");
        assert_eq!(posix_normpath("../x"), "../x");
        assert_eq!(posix_normpath("a/.."), ".");
        assert_eq!(
            posix_normpath(&posix_join("apps/x/src", "../assets/a.txt")),
            "apps/x/assets/a.txt"
        );
    }

    #[test]
    fn toml_subset_reads_cargo_manifest_shapes() {
        let data = toml::parse(
            "[package]\nname = \"demo\" # c\nversion.workspace = true\n\n[workspace]\nmembers = [\n  \"a\",\n  \"b\", # tail\n]\n\n[dependencies]\nlocal = { path = \"../local\", features = [\"x\"] }\nshared = { workspace = true }\nplain = \"1\"\n\n[[bin]]\nname = \"one\"\n[[bin]]\nname = \"two\"\n",
        )
        .unwrap();
        assert_eq!(
            data.get("package").unwrap().get("name").unwrap().as_str(),
            Some("demo")
        );
        let row = cargo_dependency_row(&data);
        let local = row.get("local_dependencies").unwrap().keys().unwrap();
        assert_eq!(local, vec!["local", "shared"]);
        assert_eq!(data.get("bin").unwrap().as_array().unwrap().len(), 2);
        assert!(toml::parse("a = 1\na = 2\n").is_err());
    }

    #[test]
    fn yaml_subset_reads_workflow_shapes() {
        let data = yaml::parse(
            "name: CI\non:\n  push:\n    branches: [main, 'dev']\n  workflow_dispatch:\nconcurrency:\n  group: g-${{ github.ref }}\n  cancel-in-progress: true\njobs:\n  build:\n    needs: [a, b]\n    if: github.ref == 'refs/heads/main'\n    steps:\n      - uses: actions/checkout@v4\n        with:\n          fetch-depth: 0\n      - name: Run\n        run: |\n          set -e\n          echo \"a: b\"  # kept\n\n          make\n      - name: Fold\n        run: >-\n          one\n          two\n",
        )
        .unwrap();
        let on = data.get("on").unwrap();
        assert_eq!(
            on.get("push")
                .unwrap()
                .get("branches")
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(on.get("workflow_dispatch"), Some(&J::Null));
        assert_eq!(
            data.get("concurrency").unwrap().get("cancel-in-progress"),
            Some(&J::Bool(true))
        );
        let steps = data
            .get("jobs")
            .unwrap()
            .get("build")
            .unwrap()
            .get("steps")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(steps.len(), 3);
        assert_eq!(
            steps[0].get("with").unwrap().get("fetch-depth"),
            Some(&J::i(0))
        );
        assert_eq!(
            steps[1].get("run").unwrap().as_str(),
            Some("set -e\necho \"a: b\"  # kept\n\nmake\n")
        );
        assert_eq!(steps[2].get("run").unwrap().as_str(), Some("one two"));
        assert!(yaml::parse("a: &x 1\n").is_err());
    }

    #[test]
    fn json_output_matches_python_dumps_shape() {
        let value = J::obj(vec![("a", J::Arr(vec![J::i(1), J::s("\u{e9}")]))]);
        assert_eq!(
            pyjson::dumps_with(&value, COMPACT),
            "{\"a\":[1,\"\\u00e9\"]}"
        );
        assert_eq!(
            pyjson::dumps_with(&value, COMPACT_UTF8),
            "{\"a\":[1,\"\u{e9}\"]}"
        );
    }

    /// Needs `git` and a checkout; the inventories run against this repository's HEAD.
    #[test]
    fn commit_pinned_inventories_run_against_head() {
        for text in [
            blocking_report(&[]).unwrap(),
            contract_report(&[]).unwrap(),
            workflow_report(&[]).unwrap(),
        ] {
            assert!(pyjson::parse(&text).unwrap().get("sha").is_some());
        }
    }
}

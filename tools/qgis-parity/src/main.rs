use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    env, fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
};

const SPEC: &str = "tests/fixtures/legacy-qgis";
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(serde::Deserialize)]
struct Manifest {
    rows: Vec<Value>,
}

fn present(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn check(root: &Path, rows: &[Value]) -> Result<Vec<String>> {
    let matrix = fs::read_to_string(root.join(SPEC).join("feature-matrix.md"))?;
    let tasks = fs::read_to_string(root.join(SPEC).join("tasks.md"))?;
    let matrix_ids: HashSet<_> = Regex::new(r"(?m)^\| ([A-Z]+-\d+) \|")?
        .captures_iter(&matrix)
        .map(|m| m[1].to_owned())
        .collect();
    let task_by_id: HashMap<_, _> = Regex::new(r"\b(T\d+) \[US\d+\] \[([A-Z]+-\d+)\]")?
        .captures_iter(&tasks)
        .map(|m| (m[2].to_owned(), m[1].to_owned()))
        .collect();
    let ids: HashSet<_> = rows
        .iter()
        .filter_map(|r| r["id"].as_str().map(str::to_owned))
        .collect();
    if ids.is_empty()
        || ids.len() != rows.len()
        || ids != matrix_ids
        || ids != task_by_id.keys().cloned().collect()
    {
        return Err("FAIL: matrix/task/evidence coverage mismatch".into());
    }
    let mut blocked = Vec::new();
    for row in rows {
        let id = row["id"].as_str().expect("row IDs checked above");
        if row["task"].as_str() != Some(task_by_id[id].as_str()) {
            return Err(format!("FAIL: task mapping mismatch {id}").into());
        }
        let paths = row["candidate_paths"]
            .as_array()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("FAIL: missing candidate source/test mapping {id}"))?;
        for value in paths {
            let path = value
                .as_str()
                .filter(|p| !p.is_empty() && !Path::new(p).is_absolute())
                .ok_or_else(|| format!("FAIL: invalid candidate path {id}"))?;
            if !root
                .join(path)
                .canonicalize()
                .is_ok_and(|p| p.starts_with(root))
            {
                return Err(format!("FAIL: missing/out-of-scope candidate {id}: {path}").into());
            }
        }
        match row["status"].as_str() {
            Some("verified") => {
                let fields = [
                    "candidate_commit",
                    "qgis_version",
                    "fixture_sha256",
                    "steps",
                    "expected",
                    "actual",
                    "test_ids",
                    "paired_screenshots",
                    "metrics",
                    "reviewer",
                ];
                if present(&row["blocker"]) || fields.iter().any(|k| !present(&row[*k])) {
                    return Err(format!("FAIL: incomplete acceptance {id}").into());
                }
            }
            Some("unverified" | "partial") if present(&row["blocker"]) => {
                blocked.push(id.to_owned())
            }
            Some("unverified" | "partial") => {
                return Err(format!("FAIL: missing blocker {id}").into())
            }
            _ => return Err(format!("FAIL: invalid status {id}").into()),
        }
    }
    Ok(blocked)
}

#[derive(Serialize)]
struct Occurrence {
    id: String,
    path: PathBuf,
    line: usize,
}

fn source_files(dir: &Path, ext: &str, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let path = entry.path();
        if ty.is_dir() {
            if !matches!(
                entry.file_name().to_str(),
                Some("node_modules" | "dist" | "target")
            ) {
                source_files(&path, ext, files)?;
            }
        } else if ty.is_file() && path.extension().is_some_and(|v| v == ext) {
            files.push(path);
        }
    }
    Ok(())
}

fn scan(root: &Path, dir: &str, ext: &str, patterns: [&str; 2]) -> Result<[Vec<Occurrence>; 2]> {
    let mut files = Vec::new();
    source_files(&root.join(dir), ext, &mut files)?;
    // pathlib sorts by path component and folds case on Windows.
    #[cfg(windows)]
    files.sort_by_cached_key(|p| {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
    });
    #[cfg(not(windows))]
    files.sort();
    let regexes = [Regex::new(patterns[0])?, Regex::new(patterns[1])?];
    let mut found = [Vec::new(), Vec::new()];
    for file in files {
        let path = file.strip_prefix(root)?;
        let source = fs::read_to_string(&file)?;
        for (n, line) in source.lines().enumerate() {
            for (regex, out) in regexes.iter().zip(&mut found) {
                out.extend(regex.captures_iter(line).map(|m| Occurrence {
                    id: m[1].to_owned(),
                    path: path.to_owned(),
                    line: n + 1,
                }));
            }
        }
    }
    Ok(found)
}

#[derive(Serialize)]
struct Candidate<'a> {
    id: &'a Value,
    task: &'a Value,
    status: &'a Value,
    paths: &'a Value,
    blocker: &'a Value,
}
#[derive(Serialize)]
struct Inventory<'a> {
    kind: &'static str,
    commands: Vec<Occurrence>,
    routes: Vec<Occurrence>,
    route_templates: Vec<Occurrence>,
    capability_references: Vec<Occurrence>,
    matrix_candidates: Vec<Candidate<'a>>,
}

fn inventory(root: &Path, rows: &[Value], out: &Path) -> Result<()> {
    let [commands, capability_references] = scan(
        root,
        "apps/web-next/src",
        "tsx",
        [
            r#"\balias\s*:\s*"([A-Z][A-Z_0-9]+)""#,
            r#"\.name\s*===\s*"([a-z_][a-z_0-9]+)""#,
        ],
    )?;
    let [routes, route_templates] = scan(
        root,
        "apps/api-rust/src",
        "rs",
        [
            r#"\.route\s*\(\s*"([^"]+)""#,
            r#"\.route\s*\(\s*&format!\(\s*"([^"]+)""#,
        ],
    )?;
    let mut matrix_candidates = Vec::new();
    for row in rows {
        let field = |key: &str| {
            row.get(key)
                .ok_or_else(|| format!("missing evidence field {key}"))
        };
        matrix_candidates.push(Candidate {
            id: field("id")?,
            task: field("task")?,
            status: field("status")?,
            paths: field("candidate_paths")?,
            blocker: field("blocker")?,
        });
    }
    let data = Inventory {
        kind: "static candidate inventory; reachability/permissions need runtime tests",
        commands,
        routes,
        route_templates,
        capability_references,
        matrix_candidates,
    };
    let json = serde_json::to_string_pretty(&data)? + "\n";
    #[cfg(windows)]
    let json = json.replace('\n', "\r\n");
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(out, json)?;
    println!(
        "Candidate inventory: {} command occurrences; {} literal route occurrences; {} matrix rows",
        data.commands.len(),
        data.routes.len() + data.route_templates.len(),
        rows.len()
    );
    Ok(())
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let usage = "Usage: qgis-parity check [--inventory-only] | inventory --out FILE (run in repository root)";
    if matches!(args.as_slice(), [s] if s == "--help" || s == "-h") {
        println!("{usage}");
        return Ok(());
    }
    let root = env::current_dir()?.canonicalize()?;
    let manifest: Manifest =
        serde_json::from_slice(&fs::read(root.join(SPEC).join("evidence/manifest.json"))?)?;
    match args.as_slice() {
        [cmd, flag, out] if cmd == "inventory" && flag == "--out" => {
            inventory(&root, &manifest.rows, Path::new(out))
        }
        [cmd] | [cmd, _]
            if cmd == "check" && (args.len() == 1 || args[1] == "--inventory-only") =>
        {
            let blocked = check(&root, &manifest.rows)?;
            println!(
                "Inventory: {} rows; {} not accepted",
                manifest.rows.len(),
                blocked.len()
            );
            if args.len() == 1 && !blocked.is_empty() {
                return Err(format!("BLOCKED: {}", blocked.join(", ")).into());
            }
            Ok(())
        }
        _ => Err(usage.into()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

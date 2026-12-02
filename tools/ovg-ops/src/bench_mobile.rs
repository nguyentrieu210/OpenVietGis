//! Native `tools/benchmark/mobile/collect_android.py` (`bench-mobile-collect-android`) and
//! `tools/benchmark/mobile/columnar/screen_formats.py` (`bench-mobile-screen-formats`).
//!
//! `collect_android` drives `adb` exactly as the script did: explicit disposable-device
//! evidence collection, raw captures only, never a performance pass. One deliberate change:
//! `candidate_sha` is read from the report up front, so a malformed report fails before the
//! 20 launches and the soak instead of after them.
//!
//! `screen_formats` measured GeoJSON / GPKG / FlatGeobuf through pyogrio (GDAL). There is no
//! GDAL binding in the locked crates, so the same GDAL engine is driven through its command
//! line tools (`ogr2ogr`, `ogrinfo`; override with `OGR2OGR` / `OGRINFO`):
//! - `write_s` converts a staged GeoJSON file to the target driver, so it includes the
//!   GeoJSON parse that pyogrio's in-memory write did not pay;
//! - `read_s` / `bbox_s` include process start and CSV serialisation of the result;
//! - `peak_rss_kib` is this worker process only (GDAL runs in child processes).
//!   Results are therefore host screening numbers, comparable across formats here but not
//!   with the retired pyogrio figures. Host-only, synthetic XY points, no mobile claims.
//!
//! shortcut: GDAL is an external engine (mandatory for GPKG/FlatGeobuf I/O); replace with
//! `gdal`/`geozero` once such a crate is in the lock.
//!
//! UNVERIFIED: not compiled or run.

use crate::args;
use ovg_pyjson::{self as pyjson, J};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const PACKAGE: &str = "org.openvietgis.openvietgis_mobile";

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let read = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// stdout and stderr merged (`stderr=STDOUT`), killed after `timeout`, failure on non-zero exit.
fn run_captured(program: &str, argv: &[&str], timeout: Duration) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(argv)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("{program}: {error}"))?;
    let mut stdout = child.stdout.take().ok_or("no stdout pipe")?;
    let mut stderr = child.stderr.take().ok_or("no stderr pipe")?;
    let read_out = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let read_err = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        bytes
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait().map_err(|error| error.to_string())? {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "Command '{program} {}' timed out after {} seconds",
                    argv.join(" "),
                    timeout.as_secs()
                ));
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let mut text = String::from_utf8_lossy(&read_out.join().unwrap_or_default()).into_owned();
    text.push_str(&String::from_utf8_lossy(
        &read_err.join().unwrap_or_default(),
    ));
    if status.success() {
        Ok(text)
    } else {
        Err(format!(
            "Command '{program} {}' returned non-zero exit status {status}.",
            argv.join(" ")
        ))
    }
}

struct Device {
    serial: String,
    out: PathBuf,
}

impl Device {
    fn adb(&self, argv: &[&str]) -> Result<String, String> {
        let mut full = vec!["-s", self.serial.as_str()];
        full.extend_from_slice(argv);
        run_captured("adb", &full, Duration::from_secs(45))
    }

    fn save(&self, name: &str, argv: &[&str]) -> Result<String, String> {
        let value = self.adb(argv)?;
        fs::write(self.out.join(name), &value).map_err(|error| format!("{name}: {error}"))?;
        Ok(value)
    }
}

fn collect_android_inner(parsed: &args::Args) -> Result<(), String> {
    let serial = parsed.req("serial")?.to_owned();
    let apk = parsed.req_path("apk")?;
    let report_path = parsed.req_path("report")?;
    let out = parsed.req_path("out")?;
    let tier = parsed.req("tier")?.to_owned();
    let fixture_sha = parsed.req("fixture-sha")?.to_owned();
    let features = parsed.req_i64("fixture-features")?;
    let soak: i64 = match parsed.opt("soak-minutes") {
        Some(text) => text
            .trim()
            .parse()
            .map_err(|_| "argument --soak-minutes: invalid int value".to_owned())?,
        None => 30,
    };
    if !matches!(tier.as_str(), "low" | "mid") {
        return Err("argument --tier: invalid choice (choose from 'low', 'mid')".to_owned());
    }
    if !matches!(features, 10_000 | 100_000 | 1_000_000) {
        return Err(
            "argument --fixture-features: invalid choice (choose from 10000, 100000, 1000000)"
                .to_owned(),
        );
    }
    if !(30..=120).contains(&soak) {
        return Err("soak minutes must be 30..120".to_owned());
    }
    let report = pyjson::parse(
        &fs::read_to_string(&report_path)
            .map_err(|error| format!("{}: {error}", report_path.display()))?,
    )?;
    let text = |key: &str| {
        report
            .get(key)
            .and_then(J::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("KeyError: {key}"))
    };
    let pkg = text("package")?;
    let apk_sha_expected = text("apk_sha256")?;
    let candidate_sha = text("candidate_sha")?;
    let sha = sha256_file(&apk)?;
    let sha_pattern = Regex::new("^[a-f0-9]{64}$").map_err(|error| error.to_string())?;
    if sha != apk_sha_expected || pkg != PACKAGE || !sha_pattern.is_match(&fixture_sha) {
        return Err("candidate/fixture mismatch".to_owned());
    }
    // exist_ok=False: an existing output directory is an error, never overwritten.
    if out.exists() {
        return Err(format!("FileExistsError: {}", out.display()));
    }
    fs::create_dir_all(&out).map_err(|error| format!("{}: {error}", out.display()))?;
    let device = Device { serial, out };

    if device.adb(&["get-state"])?.trim() != "device" {
        return Err("device unavailable".to_owned());
    }
    if device.adb(&["shell", "getprop", "ro.kernel.qemu"])?.trim() == "1"
        || device.adb(&["shell", "getprop", "ro.boot.qemu"])?.trim() == "1"
    {
        return Err("physical device required".to_owned());
    }
    let abi = device
        .adb(&["shell", "getprop", "ro.product.cpu.abi"])?
        .trim()
        .to_owned();
    let page: i64 = device
        .adb(&["shell", "getconf", "PAGE_SIZE"])?
        .trim()
        .parse()
        .map_err(|_| "invalid literal for int() in PAGE_SIZE".to_owned())?;
    if abi != "arm64-v8a" || ![4096, 16384].contains(&page) {
        return Err("wrong ABI/page size".to_owned());
    }
    let listing = device.adb(&["shell", "pm", "path", &pkg])?;
    let paths: Vec<&str> = listing.trim().lines().collect();
    if paths.len() != 1 {
        return Err("expected single installed APK; split qualification separate".to_owned());
    }
    // Verify installed package bytes rather than trusting a filename or version.
    let installed = paths[0].strip_prefix("package:").unwrap_or(paths[0]);
    let hash_line = device.adb(&["shell", "sha256sum", installed])?;
    if hash_line.split_whitespace().next().unwrap_or("") != sha {
        return Err("installed APK digest mismatch".to_owned());
    }
    let model = device
        .adb(&["shell", "getprop", "ro.product.model"])?
        .trim()
        .to_owned();
    let os_version = device
        .adb(&["shell", "getprop", "ro.build.version.release"])?
        .trim()
        .to_owned();
    device.save("display.txt", &["shell", "dumpsys", "display"])?;
    device.save("memory.txt", &["shell", "cat", "/proc/meminfo"])?;
    device.save("battery-before.txt", &["shell", "dumpsys", "battery"])?;
    device.save(
        "thermal-before.txt",
        &["shell", "dumpsys", "thermalservice"],
    )?;
    let resolved = device.adb(&[
        "shell",
        "cmd",
        "package",
        "resolve-activity",
        "--brief",
        &pkg,
    ])?;
    let component = resolved.trim().lines().last().unwrap_or("").to_owned();
    if !component.starts_with(&format!("{pkg}/")) {
        return Err("launcher not found".to_owned());
    }
    let total_time = Regex::new(r"TotalTime:\s+(\d+)").map_err(|error| error.to_string())?;
    let mut launch: Vec<J> = Vec::new();
    for i in 0..20 {
        // Process-cold only: force-stop, not filesystem cold or freshly installed.
        device.adb(&["shell", "am", "force-stop", &pkg])?;
        let raw = device.save(
            &format!("launch-{i:02}.txt"),
            &["shell", "am", "start", "-W", "-n", &component],
        )?;
        let millis = total_time
            .captures(&raw)
            .filter(|_| raw.contains("Status: ok"))
            .and_then(|caps| caps[1].parse::<i64>().ok())
            .ok_or("launch failed")?;
        launch.push(J::i(millis));
        std::thread::sleep(Duration::from_secs(1));
    }
    device.save(
        "gfx-before.txt",
        &["shell", "dumpsys", "gfxinfo", &pkg, "framestats"],
    )?;
    print!("On the disposable device, load the pinned fixture and begin the defined map/edit/track soak; press Enter when ready: ");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    let mut line = String::new();
    if std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|error| error.to_string())?
        == 0
    {
        return Err("EOFError: EOF when reading a line".to_owned());
    }
    let start = Instant::now();
    for i in 0..=soak {
        device.save(
            &format!("mem-{i:03}.txt"),
            &["shell", "dumpsys", "meminfo", &pkg],
        )?;
        device.save(
            &format!("gfx-{i:03}.txt"),
            &["shell", "dumpsys", "gfxinfo", &pkg, "framestats"],
        )?;
        if i < soak {
            let target = start + Duration::from_secs((i as u64 + 1) * 60);
            std::thread::sleep(target.saturating_duration_since(Instant::now()));
        }
    }
    device.save("battery-after.txt", &["shell", "dumpsys", "battery"])?;
    device.save("thermal-after.txt", &["shell", "dumpsys", "thermalservice"])?;
    let summary = J::obj(vec![
        ("candidate_sha", J::s(&candidate_sha)),
        ("apk_sha256", J::s(&sha)),
        ("model", J::s(&model)),
        ("os", J::s(&os_version)),
        ("abi", J::s(&abi)),
        ("page_size", J::i(page)),
        ("tier", J::s(&tier)),
        ("fixture_sha256", J::s(&fixture_sha)),
        ("fixture_features", J::i(features)),
        ("process_cold_launch_ms", J::Arr(launch)),
        ("soak_minutes", J::i(soak)),
        (
            "limitations",
            J::Arr(vec![
                J::s("am TotalTime is activity launch, not first usable map frame"),
                J::s("gfxinfo may omit native MapLibre GPU frames"),
                J::s("fixture load, gestures, snap, energy and RSS interpretation require independent review"),
            ]),
        ),
        ("status", J::s("RAW_ONLY")),
    ]);
    // write_text(json.dumps(...)): no trailing newline.
    fs::write(device.out.join("capture.json"), pyjson::dumps(&summary))
        .map_err(|error| format!("capture.json: {error}"))
}

pub fn collect_android(rest: &[String]) -> i32 {
    let parsed = match args::parse(
        rest,
        &[
            "serial",
            "apk",
            "report",
            "out",
            "tier",
            "fixture-sha",
            "fixture-features",
            "soak-minutes",
        ],
        &[],
    ) {
        Ok(parsed) if parsed.positional.is_empty() => parsed,
        Ok(_) | Err(_) => {
            eprintln!("usage: ovg-ops bench-mobile-collect-android --serial S --apk APK --report R --out DIR --tier low|mid --fixture-sha SHA --fixture-features 10000|100000|1000000 [--soak-minutes 30..120]");
            return 2;
        }
    };
    match collect_android_inner(&parsed) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("{message}");
            // argparse usage errors exit 2; every SystemExit(message) of the script exits 1.
            if message.starts_with("argument ") || message.starts_with("the following arguments") {
                2
            } else {
                1
            }
        }
    }
}

// ------------------------------------------------------------ screen formats

const FORMATS: [(&str, &str); 3] = [
    ("GeoJSON", "geojson"),
    ("GPKG", "gpkg"),
    ("FlatGeobuf", "fgb"),
];

fn tool(variable: &str, default: &str) -> String {
    std::env::var(variable).unwrap_or_else(|_| default.to_owned())
}

fn jr(value: f64) -> J {
    J::Float(format!("{value:.4}"))
}

fn peak_rss_kib() -> i64 {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("VmHWM:"))
                .and_then(|line| line.split_whitespace().nth(1)?.parse().ok())
        })
        .unwrap_or(0)
}

/// Synthetic XY points: x = 106 + (i % 1000) * 1e-4, y = 10 + (i / 1000) * 1e-4.
fn point_xy(i: usize) -> (f64, f64) {
    (
        106.0 + (i % 1000) as f64 * 0.0001,
        10.0 + (i / 1000) as f64 * 0.0001,
    )
}

fn geojson_collection(n: usize) -> String {
    let mut text = String::from(r#"{"type":"FeatureCollection","features":["#);
    for i in 0..n {
        let (x, y) = point_xy(i);
        if i > 0 {
            text.push(',');
        }
        text.push_str(&format!(
            r#"{{"type":"Feature","properties":{{"id":{i},"name":"sample"}},"geometry":{{"type":"Point","coordinates":[{x},{y}]}}}}"#
        ));
    }
    text.push_str("]}");
    text
}

/// X,Y,id,name rows of `ogr2ogr -f CSV /vsistdout/ ... -lco GEOMETRY=AS_XY`.
fn csv_rows(text: &str) -> Vec<(f64, i64)> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let mut cells = line.split(',');
            let x = cells.next()?.parse::<f64>().ok()?;
            cells.next()?;
            Some((x, cells.next()?.parse::<i64>().ok()?))
        })
        .collect()
}

fn screen_worker(n: usize, driver: &str, path: &str) -> Result<J, String> {
    let ogr2ogr = tool("OGR2OGR", "ogr2ogr");
    let ogrinfo = tool("OGRINFO", "ogrinfo");
    let limit = Duration::from_secs(900);
    let timed = |argv: &[&str]| -> Result<(String, f64), String> {
        let started = Instant::now();
        let text = run_captured(&ogr2ogr, argv, limit)?;
        Ok((text, started.elapsed().as_secs_f64()))
    };

    let started = Instant::now();
    let staged = geojson_collection(n);
    let generate = started.elapsed().as_secs_f64();
    let staging = format!("{path}.src.geojson");
    fs::write(&staging, staged).map_err(|error| format!("{staging}: {error}"))?;

    let mut write_args = vec!["-f", driver, "-a_srs", "EPSG:4326"];
    if driver.eq_ignore_ascii_case("GPKG") {
        // Keep the fixture's id attribute distinct from the GeoPackage row identifier.
        write_args.extend(["-lco", "FID=fid"]);
    }
    write_args.extend([path, staging.as_str()]);
    let (_, write) = timed(&write_args)?;
    let _ = fs::remove_file(&staging);
    let size = fs::metadata(path)
        .map_err(|error| format!("{path}: {error}"))?
        .len();

    let (everything, read) = timed(&["-f", "CSV", "/vsistdout/", path, "-lco", "GEOMETRY=AS_XY"])?;
    let rows = csv_rows(&everything);
    let mut seen = vec![false; n];
    for (_, id) in &rows {
        if let Some(slot) = usize::try_from(*id)
            .ok()
            .and_then(|index| seen.get_mut(index))
        {
            *slot = true;
        }
    }
    let last_x = rows
        .iter()
        .find(|(_, id)| *id == n as i64 - 1)
        .map(|(x, _)| *x);
    let info = run_captured(&ogrinfo, &["-ro", "-al", "-so", path], limit)?;
    if rows.len() != n || !seen.iter().all(|flag| *flag) || !info.contains("4326") {
        return Err(format!(
            "assertion failed: {driver} readback of {n} rows (count, ids, EPSG:4326)"
        ));
    }
    if !last_x.is_some_and(|x| (x - point_xy(n - 1).0).abs() < 1e-9) {
        return Err(format!(
            "assertion failed: {driver} last x differs from the written value"
        ));
    }

    let (clipped, bbox) = timed(&[
        "-f",
        "CSV",
        "/vsistdout/",
        path,
        "-lco",
        "GEOMETRY=AS_XY",
        "-spat",
        "106.0",
        "10.0",
        "106.01",
        "10.01",
    ])?;
    let bbox_rows = csv_rows(&clipped).len();
    if bbox_rows == 0 {
        return Err("assertion failed: bbox read returned no rows".to_owned());
    }
    let version = run_captured(&ogr2ogr, &["--version"], limit)?;
    let gdal = version
        .split_whitespace()
        .nth(1)
        .unwrap_or("unknown")
        .trim_end_matches(',')
        .to_owned();
    Ok(J::obj(vec![
        ("rows", J::i(n as i64)),
        ("driver", J::s(driver)),
        ("bytes", J::i(size as i64)),
        ("generate_s", jr(generate)),
        ("write_s", jr(write)),
        ("read_s", jr(read)),
        ("bbox_s", jr(bbox)),
        ("bbox_rows", J::i(bbox_rows as i64)),
        ("peak_rss_kib", J::i(peak_rss_kib())),
        ("gdal", J::s(&gdal)),
        ("engine", J::s("ogr2ogr-cli")),
    ]))
}

/// `json.dumps(flat_object)` with CPython's default `", "` / `": "` separators.
fn dumps_default_flat(value: &J) -> String {
    let body: Vec<String> = value
        .as_object()
        .map(|entries| {
            entries
                .iter()
                .map(|(key, item)| {
                    format!("{}: {}", pyjson::dumps(&J::s(key)), pyjson::dumps(item))
                })
                .collect()
        })
        .unwrap_or_default();
    format!("{{{}}}", body.join(", "))
}

fn screening_worker_directory(directory: &Path) -> Result<PathBuf, String> {
    #[cfg(not(windows))]
    let path = directory.to_path_buf();
    #[cfg(windows)]
    let path = {
        // GDAL needs ordinary Win32 paths, not Rust's verbatim canonical paths.
        let name = directory
            .to_str()
            .ok_or("invalid screening directory encoding")?;
        if let Some(unc) = name.strip_prefix(r"\\?\UNC\") {
            PathBuf::from(format!(r"\\{unc}"))
        } else if let Some(local) = name.strip_prefix(r"\\?\").filter(|path| {
            matches!(path.as_bytes(), [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic())
        }) {
            PathBuf::from(local)
        } else {
            directory.to_path_buf()
        }
    };
    if path
        .canonicalize()
        .map_err(|error| format!("{}: {error}", path.display()))?
        != directory
    {
        return Err("screening worker path does not resolve to the owned directory".to_owned());
    }
    Ok(path)
}

fn remove_screening_directory(temp_root: &Path, directory: &Path) -> Result<(), String> {
    let cleanup_error = |error| format!("cleanup {}: {error}", directory.display());
    let resolved = directory.canonicalize().map_err(&cleanup_error)?;
    if resolved != directory || resolved.parent() != Some(temp_root) {
        return Err(format!(
            "cleanup refused for unowned directory {}",
            directory.display()
        ));
    }
    fs::remove_dir_all(resolved).map_err(cleanup_error)
}

fn screen_formats_inner(rest: &[String]) -> Result<(), String> {
    let worker = rest.iter().any(|item| item == "--worker");
    let remaining: Vec<String> = rest
        .iter()
        .filter(|item| *item != "--worker")
        .cloned()
        .collect();
    let parsed = args::parse(&remaining, &["rows", "format", "path"], &[])?;
    if worker {
        let rows: usize = parsed
            .req("rows")?
            .trim()
            .parse()
            .map_err(|_| "argument --rows: invalid int value".to_owned())?;
        if rows == 0 {
            return Err("argument --rows: must be positive".to_owned());
        }
        let result = screen_worker(rows, parsed.req("format")?, parsed.req("path")?)?;
        println!("{}", dumps_default_flat(&result));
        return Ok(());
    }
    let me = std::env::current_exe().map_err(|error| error.to_string())?;
    let temp_root = std::env::temp_dir()
        .canonicalize()
        .map_err(|error| format!("screening temporary root: {error}"))?;
    let mut nonce = [0u8; 16];
    getrandom::getrandom(&mut nonce).map_err(|error| format!("OS entropy unavailable: {error}"))?;
    let directory = temp_root.join(format!(
        "ovg-screen-formats-{}-{}",
        std::process::id(),
        nonce.iter().map(|b| format!("{b:02x}")).collect::<String>()
    ));
    let mut builder = fs::DirBuilder::new();
    builder.recursive(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(&directory)
        .map_err(|error| format!("{}: {error}", directory.display()))?;
    let mut results: Vec<J> = Vec::new();
    let outcome = (|| -> Result<(), String> {
        let worker_directory = screening_worker_directory(&directory)?;
        for n in [10_000usize, 100_000] {
            for (driver, extension) in FORMATS {
                let target = worker_directory.join(format!("{n}.{extension}"));
                let (rows_text, target_text) =
                    (n.to_string(), target.to_string_lossy().into_owned());
                let output = Command::new(&me)
                    .args([
                        "bench-mobile-screen-formats",
                        "--worker",
                        "--rows",
                        rows_text.as_str(),
                        "--format",
                        driver,
                        "--path",
                        target_text.as_str(),
                    ])
                    .stderr(Stdio::inherit())
                    .output()
                    .map_err(|error| error.to_string())?;
                if !output.status.success() {
                    return Err(format!(
                        "worker for {driver} {n} rows failed ({})",
                        output.status
                    ));
                }
                let text = String::from_utf8_lossy(&output.stdout).into_owned();
                results.push(pyjson::parse(&text)?);
                println!("{}", text.trim());
            }
        }
        Ok(())
    })();
    match (outcome, remove_screening_directory(&temp_root, &directory)) {
        (Err(error), Err(cleanup)) => return Err(format!("{error}\n{cleanup}")),
        (Err(error), _) | (_, Err(error)) => return Err(error),
        (Ok(()), Ok(())) => {}
    }
    println!(
        "{}",
        pyjson::dumps(&J::obj(vec![
            ("results", J::Arr(results)),
            (
                "scope",
                J::s("host synthetic screening; single process per format; RSS includes imports; no mobile, columnar or copy count proof"),
            ),
        ]))
    );
    Ok(())
}

pub fn screen_formats(rest: &[String]) -> i32 {
    match screen_formats_inner(rest) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_points_follow_the_python_grid() {
        assert_eq!(point_xy(0), (106.0, 10.0));
        let (x, y) = point_xy(1001);
        assert!((x - 106.0001).abs() < 1e-12 && (y - 10.0001).abs() < 1e-12);
    }

    #[test]
    fn csv_rows_skip_the_header_and_parse_x_and_id() {
        let rows = csv_rows("X,Y,id,name\n106,10,0,sample\n106.0001,10,1,sample\n");
        assert_eq!(rows, vec![(106.0, 0), (106.0001, 1)]);
    }

    #[test]
    fn geojson_staging_file_is_valid_json_with_all_features() {
        let parsed = pyjson::parse(&geojson_collection(3)).unwrap();
        assert_eq!(
            parsed.get("features").and_then(J::as_array).map(Vec::len),
            Some(3)
        );
    }

    #[test]
    fn flat_dump_uses_cpython_default_separators() {
        let value = J::obj(vec![("a", J::i(1)), ("b", J::s("x"))]);
        assert_eq!(dumps_default_flat(&value), r#"{"a": 1, "b": "x"}"#);
    }

    #[test]
    fn collect_android_rejects_out_of_range_soak_before_touching_a_device() {
        let v = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let code = collect_android(&v(&[
            "--serial",
            "x",
            "--apk",
            "a",
            "--report",
            "r",
            "--out",
            "o",
            "--tier",
            "low",
            "--fixture-sha",
            "f",
            "--fixture-features",
            "10000",
            "--soak-minutes",
            "5",
        ]));
        assert_eq!(code, 1);
        assert_eq!(collect_android(&v(&[])), 2);
    }
}

//! Disposable PostGIS and native API fixture for HTTP acceptance tests.

use super::{
    assert_safe_admin_url, assert_safe_http_target, create_temp_bench_db, drop_temp_bench_db,
    repo_root, run_migrations, runtime_url_for, seed_benchmark_database, spawn_native_server,
    stop_server, urlparse, uuid4_hex_prefix, wait_for_ready, Cleanup, DEFAULT_ADMIN_PG_URL,
    DEFAULT_CSRF_SECRET,
};
use ovg_pyjson::J;
use std::fs;
use std::net::TcpListener;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::Path;
use tokio::runtime::Runtime;

pub(super) struct Fixture<'a> {
    pub(super) origin: &'a str,
    pub(super) owner: &'a str,
    pub(super) seed: &'a J,
}

pub(super) fn run(
    seed: i64,
    scales: &[String],
    edit_count: usize,
    checks: impl FnOnce(&Runtime, Fixture<'_>) -> Result<(), String>,
) {
    let root = repo_root(None).expect("repository root");
    let admin = std::env::var("OVG_PARITY_PG_ADMIN_URL")
        .unwrap_or_else(|_| DEFAULT_ADMIN_PG_URL.to_owned());
    assert_safe_admin_url(&admin).expect("isolated PostGIS admin URL");
    let parsed = urlparse(&admin);
    assert_eq!(parsed.port, Some(54330), "benchmark fixture port");
    assert_eq!(
        parsed.username.as_deref(),
        Some("openvietgis"),
        "fixture owner"
    );
    let suffix = uuid4_hex_prefix(12).expect("unique disposable fixture suffix");
    let database = format!("openvietgis_bench_parity_test_{suffix}");
    let temp_root = std::env::temp_dir()
        .canonicalize()
        .expect("fixture temp root");
    let artifacts = temp_root.join(format!("ovg-native-http-fixture-{suffix}"));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("fixture Tokio runtime");
    let mut cleanup = Cleanup::default();

    let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
        let (listener, port) = (18890..19000)
            .find_map(|port| {
                TcpListener::bind(("127.0.0.1", port))
                    .ok()
                    .map(|sock| (sock, port))
            })
            .ok_or("no available isolated benchmark API port")?;
        let origin = format!("http://127.0.0.1:{port}");
        assert_safe_http_target(&origin)?;
        let owner = rt.block_on(create_temp_bench_db(&admin, &database))?;
        cleanup.created_db = true;
        let runtime_url = runtime_url_for(&owner);
        run_migrations(&root, &owner, &runtime_url)?;
        let seed = rt.block_on(seed_benchmark_database(
            &owner,
            seed,
            scales,
            edit_count,
            DEFAULT_CSRF_SECRET,
        ))?;
        fs::create_dir(&artifacts).map_err(|err| err.to_string())?;
        cleanup.temp_dir = Some(artifacts.clone());
        drop(listener);
        spawn_native_server(&root, port, &runtime_url, &owner, &artifacts, &mut cleanup)?;
        wait_for_ready(&origin, 30.0)?;
        if let Some(status) = cleanup
            .server
            .as_mut()
            .expect("owned native API child")
            .try_wait()
            .map_err(|err| err.to_string())?
        {
            return Err(format!("native API exited during startup ({status})"));
        }
        checks(
            &rt,
            Fixture {
                origin: &origin,
                owner: &owner,
                seed: &seed,
            },
        )
    }));
    if let Some(mut server) = cleanup.server.take() {
        stop_server(&mut server);
    }
    let files = cleanup
        .temp_dir
        .map(|dir| remove_artifacts(&temp_root, &dir))
        .transpose();
    let database_removed = cleanup
        .created_db
        .then(|| rt.block_on(drop_temp_bench_db(&admin, &database)))
        .transpose();
    if let Err(err) = &files {
        eprintln!("fixture artifact cleanup failed: {err}");
    }
    if let Err(err) = &database_removed {
        eprintln!("fixture database cleanup failed: {err}");
    }
    outcome
        .unwrap_or_else(|panic| resume_unwind(panic))
        .expect("native HTTP fixture and checks");
    files.expect("remove the owned fixture artifact directory");
    database_removed.expect("drop the owned fixture database");
}

fn remove_artifacts(temp_root: &Path, dir: &Path) -> std::io::Result<()> {
    let resolved = dir.canonicalize()?;
    if resolved != dir || resolved.parent() != Some(temp_root) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "fixture artifact directory moved outside the owned path",
        ));
    }
    fs::remove_dir_all(resolved)
}

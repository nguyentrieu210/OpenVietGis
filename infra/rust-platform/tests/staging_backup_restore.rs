//! Exercises the staging backup command on Linux with local Docker and df fixtures.
//! The original two cases are preserved at 3d10cf34087548e6461a20d6cef02722c733d0be.

use std::env;
use std::fs::{self, DirBuilder};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

const SCRIPT: &str = "infra/rust-platform/staging-backup-restore.sh";

const DOCKER: &str = r#"#!/bin/bash
set -eu
printf '%s\n' "$*" >> "$MOCK_LOG"
if [[ "$1" == inspect ]]; then echo true; exit 0; fi
if [[ "$*" == *pg_size_pretty* ]]; then echo '1 byte'; exit 0; fi
if [[ "$*" == *pg_database_size* ]]; then echo 1; exit 0; fi
if [[ "$*" == *pg_dump* ]]; then echo mock-dump; exit 0; fi
if [[ "$*" == *psql* && "$*" == *' -d postgres '* ]]; then
  input="$(cat)"
  printf '%s\n' "$input" >> "$MOCK_LOG"
  if [[ "$input" == *'CREATE DATABASE'* ]]; then exit 1; fi
fi
cat >/dev/null
"#;

const DF: &str = r#"#!/bin/sh
printf 'Filesystem 1-blocks Used Available Capacity Mounted on\nmock 9000000000 0 9000000000 0%% /\n'
"#;

struct Rehearsal(PathBuf);

impl Rehearsal {
    fn new() -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = env::temp_dir().join(format!("ovg-e18-{}-{timestamp}", process::id()));
        DirBuilder::new()
            .mode(0o700)
            .create(&root)
            .expect("create private E18 fixture");
        let rehearsal = Self(root);
        for (name, body) in [("docker", DOCKER), ("df", DF)] {
            let file = rehearsal.0.join(name);
            fs::write(&file, body).expect("write rehearsal fixture command");
            fs::set_permissions(&file, fs::Permissions::from_mode(0o700))
                .expect("make rehearsal fixture command executable");
        }
        rehearsal
    }

    fn log(&self) -> PathBuf {
        self.0.join("docker.log")
    }

    fn run(&self, args: &[&str]) -> Output {
        let path = env::join_paths([self.0.as_path(), Path::new("/usr/bin"), Path::new("/bin")])
            .expect("assemble fixture PATH");
        Command::new("/usr/bin/timeout")
            .args(["--kill-after=1", "10", "/bin/bash", SCRIPT, "--backup-dir"])
            .arg(&self.0)
            .args(args)
            .env_clear()
            .env("PATH", path)
            .env("LC_ALL", "C")
            .env("MOCK_LOG", self.log())
            .output()
            .expect("execute staging backup fixture from the repository root")
    }
}

impl Drop for Rehearsal {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn rejects_unsafe_inputs_before_docker() {
    let rehearsal = Rehearsal::new();
    let overlong = format!("ovg_staging_{}", "a".repeat(70));
    for args in [
        &["--target-container", "hn019-preview-postgres"][..],
        &["--source-container", "hn019-preview-postgres"],
        &["--target-db", "openvietgis_test"],
        &["--target-db", overlong.as_str()],
        &[
            "--source-db",
            "ovg_staging_same",
            "--target-db",
            "ovg_staging_same",
        ],
    ] {
        let output = rehearsal.run(args);
        assert_eq!(output.status.code(), Some(10), "{args:?}: {output:?}");
        assert!(
            !rehearsal.log().try_exists().unwrap(),
            "{args:?} called Docker"
        );
    }
}

#[test]
fn create_collision_does_not_drop_or_terminate() {
    let rehearsal = Rehearsal::new();
    let output = rehearsal.run(&["--target-db", "ovg_rehearsal_collision"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let calls = fs::read_to_string(rehearsal.log()).expect("read fixture Docker calls");
    assert!(
        calls.contains("CREATE DATABASE \"ovg_rehearsal_collision\""),
        "{calls}"
    );
    let calls = calls.to_ascii_lowercase();
    assert!(!calls.contains("drop database"), "{calls}");
    assert!(!calls.contains("pg_terminate_backend"), "{calls}");
}

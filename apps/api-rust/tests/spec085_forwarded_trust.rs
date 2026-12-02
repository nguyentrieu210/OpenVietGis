//! UNVERIFIED (not compiled or run in the authoring pass).
//!
//! No caller-controlled header may set the audited client address, bypass an address-keyed
//! limit, or fake the scheme: forwarded headers are read in exactly one module, only from a
//! configured trusted proxy, and the shipped nginx configs overwrite them instead of appending.

use std::path::{Path, PathBuf};

use openvietgis_api_rust::config::AppConfig;
use openvietgis_api_rust::forwarded::TrustedProxies;

fn sources(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).expect("read src directory") {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn only_the_forwarded_module_reads_forwarded_headers() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files);
    let mut offenders = Vec::new();
    for file in files {
        if file.file_name().is_some_and(|name| name == "forwarded.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&file)
            .expect("read source")
            .to_ascii_lowercase();
        for header in ["x-forwarded-", "x-real-ip"] {
            if text.contains(header) {
                offenders.push(format!("{}: {header}", file.display()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "read forwarded headers through crate::forwarded only: {offenders:?}"
    );
}

#[test]
fn default_configuration_trusts_loopback_only() {
    let config = AppConfig::default();
    assert_eq!(config.trusted_proxies, TrustedProxies::loopback());
    assert!(!config.trusted_proxies.contains("10.0.0.7".parse().unwrap()));
}

fn infra(relative: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative);
    std::fs::read_to_string(path)
        .expect("read infra file")
        .replace("\r\n", "\n")
}

#[test]
fn gateways_extend_the_chain_only_for_the_pinned_edge_subnet() {
    for file in [
        "infra/rust-platform/native-gateway.conf",
        "infra/prod/nginx.conf",
    ] {
        let text = infra(file);
        // Appending is allowed only through the trusted-peer map; a bare append would let any
        // caller forge the chain, and the whole 172.16.0.0/12 range is far wider than the subnet.
        assert_eq!(text.matches("$proxy_add_x_forwarded_for").count(), 1);
        assert!(text.contains("1 $proxy_add_x_forwarded_for;\n    default $remote_addr;"));
        assert!(text.contains("proxy_set_header X-Forwarded-For $ovg_forwarded_for;"));
        assert!(!text.contains("172.16.0.0/12"));
        assert!(text.contains("proxy_set_header X-Real-IP $remote_addr;"));
        assert!(text.contains("proxy_set_header X-Forwarded-Proto $ovg_forwarded_proto;"));
    }
}

#[test]
fn compose_files_name_the_proxy_the_api_trusts() {
    for file in [
        "infra/rust-platform/docker-compose.native.yml",
        "infra/prod/docker-compose.prod.yml",
    ] {
        assert!(
            infra(file).contains("OPENVIETGIS_TRUSTED_PROXIES"),
            "{file} must set the trusted proxy network"
        );
    }
}

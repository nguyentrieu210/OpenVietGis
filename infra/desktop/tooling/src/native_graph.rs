use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};

const DENIED: &[&str] = &[
    "axum",
    "sqlx",
    "sqlx-core",
    "sqlx-postgres",
    "openvietgis-api-rust",
    "ovg-storage",
    "ovg-mobile-ffi",
    "flutter_rust_bridge",
    // Retired by SPEC 085 C5: DataFusion is the native analytics owner.
    "duckdb",
    "libduckdb-sys",
];

pub fn violations(metadata: &Value) -> Result<Vec<String>, String> {
    let packages = metadata
        .get("packages")
        .and_then(Value::as_array)
        .ok_or_else(|| "missing package list".to_owned())?;
    let nodes = metadata
        .get("resolve")
        .and_then(|value| value.get("nodes"))
        .and_then(Value::as_array)
        .filter(|nodes| !nodes.is_empty())
        .ok_or_else(|| "missing resolved dependency graph".to_owned())?;

    let mut package_names = HashMap::new();
    for package in packages {
        let id = package
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "package without id".to_owned())?;
        let name = package
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("package {id} without name"))?;
        package_names.insert(id.to_owned(), name.to_owned());
    }

    let mut active_names: HashMap<String, HashSet<String>> = HashMap::new();
    let mut failures = BTreeSet::new();
    for node in nodes {
        let id = node
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "resolved node without package id".to_owned())?;
        let name = package_names
            .get(id)
            .ok_or_else(|| format!("unresolved package id: {id}"))?;
        if DENIED.contains(&name.as_str()) {
            failures.insert(name.clone());
        }
        if name.starts_with("ovg-") {
            active_names
                .entry(name.clone())
                .or_default()
                .insert(id.to_owned());
        }
    }

    for (name, ids) in active_names {
        if ids.len() > 1 {
            failures.insert(format!("duplicate shared crate: {name}"));
        }
    }
    Ok(failures.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::violations;
    use serde_json::json;

    fn graph(packages: &[(&str, &str)]) -> serde_json::Value {
        json!({
            "packages": packages.iter().map(|(id, name)| json!({"id": id, "name": name})).collect::<Vec<_>>(),
            "resolve": {"nodes": packages.iter().map(|(id, _)| json!({"id": id})).collect::<Vec<_>>()}
        })
    }

    #[test]
    fn rejects_split_shared_crate_identity() {
        assert_eq!(
            violations(&graph(&[
                ("git#1", "ovg-spatial"),
                ("path#2", "ovg-spatial")
            ]))
            .unwrap(),
            ["duplicate shared crate: ovg-spatial"]
        );
    }

    #[test]
    fn rejects_server_and_flutter_dependencies() {
        assert_eq!(
            violations(&graph(&[("1", "axum"), ("2", "ovg-spatial")])).unwrap(),
            ["axum"]
        );
    }

    #[test]
    fn rejects_retired_native_analytics_runtime() {
        assert_eq!(
            violations(&graph(&[("1", "duckdb"), ("2", "libduckdb-sys"), ("3", "datafusion")])).unwrap(),
            ["duckdb", "libduckdb-sys"]
        );
    }

    #[test]
    fn accepts_a_clean_shared_native_graph() {
        assert!(
            violations(&graph(&[("1", "ovg-core"), ("2", "ovg-spatial")]))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn rejects_unresolved_ids_and_missing_graphs() {
        let unresolved =
            json!({"packages": [{"id":"1", "name":"ovg-core"}], "resolve":{"nodes":[{"id":"2"}]}});
        assert!(violations(&unresolved)
            .unwrap_err()
            .contains("unresolved package id"));
        assert!(violations(&json!({"packages": [], "resolve":{"nodes":[]}})).is_err());
    }
}

use std::path::PathBuf;

fn usage() -> &'static str {
    "usage:\n  ovg-desktop-tooling generate-icons [REPOSITORY_ROOT]\n  ovg-desktop-tooling check-native-graph METADATA.json\n  ovg-desktop-tooling package-cad-sidecar --source PATH --binary PATH --resource-root PATH\n  ovg-desktop-tooling verify-cad-package --resource-root PATH"
}

fn value(args: &[std::ffi::OsString], key: &str) -> Result<PathBuf, String> {
    let index = args
        .iter()
        .position(|arg| arg == key)
        .ok_or_else(|| format!("missing {key}"))?;
    args.get(index + 1)
        .map(PathBuf::from)
        .ok_or_else(|| format!("missing value for {key}"))
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let command = args
        .first()
        .and_then(|arg| arg.to_str())
        .ok_or_else(|| usage().to_owned())?;
    match command {
        "generate-icons" if args.len() <= 2 => {
            let root = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."));
            ovg_desktop_tooling::icons::generate(&root)?;
            println!("Generated deterministic Rust desktop development icons");
        }
        "check-native-graph" if args.len() == 2 => {
            let path = PathBuf::from(&args[1]);
            let bytes = std::fs::read(&path)
                .map_err(|error| format!("read {}: {error}", path.display()))?;
            let metadata: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
            let failures = ovg_desktop_tooling::native_graph::violations(&metadata)?;
            if !failures.is_empty() {
                return Err(format!(
                    "Forbidden native dependencies: {}",
                    failures.join(", ")
                ));
            }
            println!("Resolved graph excludes forbidden server/Flutter crates and duplicate OVG crate identities");
        }
        "package-cad-sidecar" => {
            let source = value(&args, "--source")?;
            let binary = value(&args, "--binary")?;
            let resource_root = value(&args, "--resource-root")?;
            ovg_desktop_tooling::sidecar::package(&source, &binary, &resource_root)?;
            println!("Pinned CAD sidecar packaged with integrity manifest");
        }
        "verify-cad-package" => {
            let resource_root = value(&args, "--resource-root")?;
            ovg_desktop_tooling::sidecar::verify(&resource_root)?;
            println!("Pinned packaged engine digest and stdio handshake PASS");
        }
        _ => return Err(usage().to_owned()),
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

"""Conservative changed-path classification for non-release development checks."""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tomllib
from pathlib import Path

SCOPES = ("rust", "web", "python", "mcp", "parity")


def classify(paths: list[str]) -> set[str]:
    if not paths:
        return set(SCOPES)
    scopes: set[str] = set()
    for path in paths:
        if path.startswith(("docs/", "specs/")) or path in (
            "README.md", "ROADMAP.md", "CLAUDE.md", "AGENTS.md", "LICENSE",
        ):
            continue
        if path in ("fixtures/qgis-parity/compare_processing.py", "fixtures/qgis-parity/test_compare_processing.py"):
            scopes.add("parity")
        elif path.startswith("tests/e17/"):
            scopes.add("web")
        elif path.startswith("apps/mcp-rust/"):
            scopes.add("mcp")
        elif path.startswith(("crates/", "apps/api-rust/")):
            scopes.add("rust")
        elif path.startswith(("apps/web-next/", "packages/")):
            scopes.add("web")
        elif path.startswith(("apps/api/", "apps/mcp/")):
            scopes.add("python")
        else:
            # Shared manifests, module changes, infrastructure, CI, and new
            # application families are unknown/cross-cutting: fail broad.
            scopes.update(SCOPES)
    return scopes


def changed_paths() -> list[str]:
    head = os.environ.get("HEAD")
    before = os.environ.get("BEFORE") or os.environ.get("BASE")
    if head and before:
        result = subprocess.run(
            ["git", "diff", "--name-only", "--no-renames", "-z", before, head],
            capture_output=True,
            check=False,
        )
        if result.returncode == 0 and result.stdout:
            return (
                result.stdout.decode("utf-8", "surrogateescape")
                .rstrip("\0")
                .split("\0")
            )
    return []


def rust_packages(paths: list[str], root: Path) -> list[str]:
    """Return direct workspace packages; empty means conservative workspace check."""
    if not paths:
        return []
    names: set[str] = set()
    for path in paths:
        if path.startswith(("docs/", "specs/", "apps/web-next/", "apps/mcp-rust/", "tests/e17/")) or path in (
            "fixtures/qgis-parity/compare_processing.py", "fixtures/qgis-parity/test_compare_processing.py",
        ):
            continue
        if path in ("README.md", "ROADMAP.md", "CLAUDE.md", "AGENTS.md", "LICENSE"):
            continue
        if not path.startswith(("crates/", "apps/api-rust/")):
            return []
        parent = Path(path).parent
        for directory in (parent, *parent.parents):
            if directory == Path("."):
                return []
            manifest = root / directory / "Cargo.toml"
            if manifest.is_file():
                with manifest.open("rb") as stream:
                    name = tomllib.load(stream).get("package", {}).get("name")
                if not isinstance(name, str) or not name:
                    return []
                names.add(name)
                break
        else:
            return []
    return sorted(names)


def affected_rust_packages(packages: list[str], metadata: dict) -> list[str]:
    """Reverse transitive workspace dependencies, including build/dev dependencies."""
    workspace = set(metadata["workspace_members"])
    members = [p for p in metadata["packages"] if p["id"] in workspace]
    names = {p["name"] for p in members}
    if not packages or not set(packages) <= names:
        return []
    affected = set(packages)
    while True:
        previous = set(affected)
        for pkg in members:
            if any(dep.get("path") and dep["name"] in affected for dep in pkg["dependencies"]):
                affected.add(pkg["name"])
        if previous == affected:
            return sorted(affected)


def main() -> None:
    paths = changed_paths()
    if sys.argv[1:] == ["--rust-check"]:
        packages = rust_packages(paths, Path.cwd())
        if packages:
            metadata = json.loads(subprocess.check_output(
                ["cargo", "metadata", "--locked", "--format-version", "1", "--no-deps"]
            ))
            packages = affected_rust_packages(packages, metadata)
        if not packages:
            subprocess.run(["cargo", "check", "--locked", "--workspace"], check=True)
        else:
            # Reverse dependencies included; real parity remains a full gate.
            cmd = ["cargo", "test", "--locked"]
            for package in packages:
                cmd.extend(["-p", package])
            subprocess.run(cmd, check=True)
        return
    if sys.argv[1:]:
        raise SystemExit("Usage: ci_focus.py [--rust-check]")
    scopes = classify(paths)
    with Path(os.environ["GITHUB_OUTPUT"]).open("a") as stream:
        for scope in SCOPES:
            print(f"{scope}={str(scope in scopes).lower()}", file=stream)


if __name__ == "__main__":
    main()

"""Conservative changed-path classification for non-release development checks."""
from __future__ import annotations

import os
import subprocess
import sys
import tomllib
from pathlib import Path

SCOPES = ("rust", "web", "python", "mcp")


def classify(paths: list[str]) -> set[str]:
    if not paths:
        return set(SCOPES)
    scopes: set[str] = set()
    for path in paths:
        if path.startswith(("docs/", "specs/")) or path in (
            "README.md", "ROADMAP.md", "CLAUDE.md", "AGENTS.md", "LICENSE",
        ):
            continue
        if path.startswith("apps/mcp-rust/"):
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
        if path.startswith(("docs/", "specs/", "apps/web-next/", "apps/mcp-rust/")):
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


def main() -> None:
    paths = changed_paths()
    if sys.argv[1:] == ["--rust-check"]:
        packages = rust_packages(paths, Path.cwd())
        if not packages:
            subprocess.run(["cargo", "check", "--locked", "--workspace"], check=True)
        else:
            # Direct packages only: full reverse dependency/parity gates are
            # still required on the integrated ready-for-review candidate.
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

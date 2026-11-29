"""Conservative changed-path classification for non-release development checks."""
from __future__ import annotations

import os
import subprocess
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


def main() -> None:
    head = os.environ.get("HEAD")
    before = os.environ.get("BEFORE") or os.environ.get("BASE")
    scopes = set(SCOPES)
    if head and before:
        result = subprocess.run(
            ["git", "diff", "--name-only", "--no-renames", "-z", before, head],
            capture_output=True,
            check=False,
        )
        if result.returncode == 0 and result.stdout:
            paths = result.stdout.decode("utf-8", "surrogateescape").rstrip("\0").split("\0")
            scopes = classify(paths)
    with Path(os.environ["GITHUB_OUTPUT"]).open("a") as stream:
        for scope in SCOPES:
            print(f"{scope}={str(scope in scopes).lower()}", file=stream)


if __name__ == "__main__":
    main()

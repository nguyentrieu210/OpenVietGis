"""Generate Flutter Rust host from the canonical checked-out FFI crate.

Keep the generated crate identity expected by Cargokit, but resolve all engine
dependencies from the same repository rather than an obsolete cross-PR pin.
"""
import json
import re
import shutil
import sys
import tomllib
from pathlib import Path

repo, host = (Path(x).resolve() for x in sys.argv[1:3])
native = repo / "crates" / "ovg-mobile-ffi"
manifest = host / "rust" / "Cargo.toml"
generated = tomllib.loads(manifest.read_text(encoding="utf-8"))
name = generated["package"]["name"]
if not re.fullmatch(r"[A-Za-z0-9_-]+", name):
    raise SystemExit("Unexpected generated crate identity")
text = (native / "Cargo.toml").read_text(encoding="utf-8")
text = text.replace('name = "ovg-mobile-ffi"', f'name = "{name}"', 1)
text = re.sub(
    r'path = "(\.\./ovg-[A-Za-z0-9_-]+)"',
    lambda m: "path = " + json.dumps((native / m.group(1)).resolve().as_posix()),
    text,
)
parsed = tomllib.loads(text)
if parsed["package"]["name"] != name or parsed["dependencies"]["flutter_rust_bridge"] != "=2.11.1":
    raise SystemExit("Unexpected FFI manifest")
for dependency in ("ovg-project-store", "ovg-managed-mobile", "ovg-mobile-engine", "ovg-local-storage"):
    target = Path(parsed["dependencies"][dependency]["path"])
    if target.parent != repo / "crates" or not (target / "Cargo.toml").is_file():
        raise SystemExit(f"Unresolved checkout dependency: {dependency}")
manifest.write_text(text, encoding="utf-8")
shutil.copytree(native / "src", host / "rust" / "src", dirs_exist_ok=True)
print("Generated native host uses canonical source and dependency manifest")

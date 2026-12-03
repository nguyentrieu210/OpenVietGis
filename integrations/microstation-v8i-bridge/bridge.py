"""OpenVietGIS MicroStation Bridge CLI: COM probe/scan here, contract checks in `ovg-ops v8i-bridge`."""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from windows_com import V8iProbeError, probe_running_v8i, scan_running_v8i


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="OpenVietGIS V8i bridge: read-only diagnostic and fixture validation")
    cmd = parser.add_subparsers(dest="cmd", required=True)
    cmd.add_parser("probe", help="attach to an already-running V8i COM session (Windows only)")
    scan = cmd.add_parser("scan", help="experimental, local-only active-model geometry preview (Windows)")
    scan.add_argument("--drawing-id", required=True)
    scan.add_argument("--model-id", required=True)
    scan.add_argument("--source-crs", required=True, help="explicit CRS code, never auto-detected")
    scan.add_argument("--output", required=True, help="new local JSON file; will not overwrite existing files")
    validate = cmd.add_parser("validate", help="validate source-CRS snapshot without network transfer")
    validate.add_argument("snapshot")
    compare = cmd.add_parser("diff", help="preview non-destructive revision changes")
    compare.add_argument("previous")
    compare.add_argument("current")
    args = parser.parse_args(argv)
    ops = os.environ.get("OVG_OPS_BIN", "")
    if args.cmd != "probe" and not (os.path.isabs(ops) and os.path.isfile(ops)):
        print("ERROR: OVG_OPS_BIN must be the absolute path of the ovg-ops binary", file=sys.stderr)
        return 2
    try:
        if args.cmd in ("validate", "diff"):
            files = [args.snapshot] if args.cmd == "validate" else [args.previous, args.current]
            return subprocess.run([ops, "v8i-bridge", args.cmd, *files], check=False).returncode
        if args.cmd == "probe":
            result = probe_running_v8i()
        else:
            scanned = scan_running_v8i(
                drawing_id=args.drawing_id, model_id=args.model_id, source_crs=args.source_crs
            )
            # Nothing reaches --output until the Rust contract has accepted the scan.
            with tempfile.TemporaryDirectory() as folder:
                candidate = Path(folder) / "snapshot.json"
                candidate.write_text(
                    json.dumps(scanned["snapshot"], ensure_ascii=False, separators=(",", ":")),
                    encoding="utf-8",
                )
                checked = subprocess.run(
                    [ops, "v8i-bridge", "validate", str(candidate)], stdout=subprocess.DEVNULL, check=False
                )
            if checked.returncode != 0:
                return 2
            # Use exclusive mode to avoid accidental overwrite of CAD exports.
            with Path(args.output).open("x", encoding="utf-8") as stream:
                json.dump(scanned["snapshot"], stream, ensure_ascii=False, indent=2)
                stream.write("\n")
            result = {
                "status": "experimental_scan_saved_locally",
                "geometry_extraction_verified_on_v8i": False,
                "coordinate_units_verified": False,
                "file_uploaded": False,
                "scan_stats": scanned["scan_stats"],
            }
        print(json.dumps(result, ensure_ascii=False, sort_keys=True, indent=2))
        return 0
    except (V8iProbeError, OSError, UnicodeError) as exc:
        # Never print raw DGN data or full local paths in diagnostics.
        detail = str(exc) if isinstance(exc, V8iProbeError) else "local file or ovg-ops failure"
        print(f"ERROR: {type(exc).__name__}: {detail}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())

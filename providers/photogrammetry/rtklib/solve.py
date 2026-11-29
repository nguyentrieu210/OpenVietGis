"""Offline RINEX-to-RTKLIB XYZ/GPST candidate.
Run only in a separately qualified, quota-backed, no-network provider container.
The fixed config must be reviewed for base position, processing options and
GPS-week/ECEF output. Rust gnss_ppk::read validates resulting epochs.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import stat
import subprocess

FILES = ("rover.obs", "base.obs", "nav.nav", "rtklib.conf")
MAX_INPUT = 4 * 1024**3
MAX_OUTPUT = 512 * 1024**2
BINARY = Path("/usr/local/bin/rnx2rtkp")

def digest(path, cap):
    m = path.lstat()
    if not stat.S_ISREG(m.st_mode) or not 0 < m.st_size <= cap:
        raise ValueError("input size/type")
    h = hashlib.sha256()
    n = 0
    with path.open("rb") as f:
        while chunk := f.read(65536):
            n += len(chunk)
            if n > m.st_size:
                raise ValueError("input changed")
            h.update(chunk)
    if n != m.st_size:
        raise ValueError("input changed")
    return h.hexdigest()

def run(a):
    if not 1 <= a.timeout <= 43200 or not a.output.is_dir():
        raise ValueError("limits")
    if a.input.resolve() == a.output.resolve() or any(a.output.iterdir()):
        raise ValueError("fresh private output required")
    if set(p.name for p in a.input.iterdir()) != set(FILES):
        raise ValueError("exact input inventory required")
    if sum((a.input / n).lstat().st_size for n in FILES) > MAX_INPUT:
        raise ValueError("input budget")
    hashes = {n: digest(a.input / n, MAX_INPUT) for n in FILES}
    if digest(BINARY, 128*1024**2) != a.binary_sha256 or hashes["rtklib.conf"] != a.config_sha256:
        raise ValueError("unapproved binary/config")
    pending = a.output / "solution.pending"
    cmd = [str(BINARY), "-k", str(a.input/"rtklib.conf"), "-o", str(pending),
           str(a.input/"rover.obs"), str(a.input/"base.obs"), str(a.input/"nav.nav")]
    # Output must be confined by the host's hard quota; a timeout is not a disk limit.
    try:
        subprocess.run(cmd, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                       stderr=subprocess.DEVNULL, cwd=a.output, env={"PATH":"/usr/bin:/bin","LC_ALL":"C"},
                       timeout=a.timeout, check=True)
        sha = digest(pending, MAX_OUTPUT)
        with pending.open("rb") as f:
            header = f.read(65536)
        if b"GPST" not in header or b"x-ecef(m)" not in header:
            raise ValueError("expected ECEF/GPST solution, check qualified config")
        if any(digest(a.input/n, MAX_INPUT) != h for n,h in hashes.items()):
            raise ValueError("input changed")
        with pending.open("rb") as f:
            os.fsync(f.fileno())
        os.link(pending, a.output/"solution.pos")
        receipt = {"version":1,"binary_sha256":a.binary_sha256,"inputs":hashes,
                   "solution_sha256":sha,"solution_bytes":pending.stat().st_size,
                   "status":"candidate_unqualified"}
        with (a.output/"receipt.json").open("x", encoding="utf-8") as f:
            json.dump(receipt,f,sort_keys=True); f.flush(); os.fsync(f.fileno())
    finally:
        pending.unlink(missing_ok=True)

if __name__ == "__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--input",type=Path,required=True)
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--binary-sha256",required=True)
    p.add_argument("--config-sha256",required=True)
    p.add_argument("--timeout",type=int,default=3600)
    run(p.parse_args())

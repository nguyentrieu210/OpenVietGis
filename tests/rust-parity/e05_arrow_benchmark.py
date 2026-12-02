#!/usr/bin/env python3
"""Compare HTTP viewport encodings on identical synthetic, isolated PostGIS.

The output is qualification evidence, not a production throughput claim.
Uses the existing e05_arrow harness, and records compressed-size estimates
separately from actual uncompressed HTTP response times.
"""
from __future__ import annotations

import argparse
import concurrent.futures
import gzip
import hashlib
import json
import math
import os
import statistics
import tempfile
import threading
import time
from pathlib import Path

from e05_arrow import MEDIA, decode
from e05_render import HANOI, _pins
from run import (
    SEED,
    baseline,
    configure_python,
    database,
    project_path,
    require,
    rust_client,
    session_headers,
    verify_database_role,
)


def process_id(binary):
    children = Path(f"/proc/self/task/{os.getpid()}/children")
    for child in children.read_text().split():
        try:
            if Path(f"/proc/{child}/exe").resolve() == binary:
                return int(child)
        except OSError:
            continue
    raise RuntimeError("isolated candidate PID not found")


def process_stats(pid):
    stat = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    ticks = os.sysconf("SC_CLK_TCK")
    cpu = (int(stat[11]) + int(stat[12])) / ticks
    rss = int(stat[21]) * os.sysconf("SC_PAGE_SIZE")
    return cpu, rss


def percentile(values, fraction):
    ordered = sorted(values)
    return ordered[max(0, math.ceil(len(ordered) * fraction) - 1)]


def trial(client, pid, url, params, headers, concurrency, count, expected_type):
    samples = []
    stop = threading.Event()
    peak_rss = [process_stats(pid)[1]]

    def monitor():
        while not stop.wait(0.02):
            peak_rss[0] = max(peak_rss[0], process_stats(pid)[1])

    def request(_):
        start = time.perf_counter()
        response = client.get(url, params=params, headers=headers)
        elapsed = (time.perf_counter() - start) * 1000
        require(response.status_code == 200, f"unexpected HTTP {response.status_code}")
        require(response.headers.get("content-type") == expected_type, "wrong content type")
        return elapsed, len(response.content)

    before = process_stats(pid)[0]
    wall = time.perf_counter()
    monitor_thread = threading.Thread(target=monitor, daemon=True)
    monitor_thread.start()
    try:
        with concurrent.futures.ThreadPoolExecutor(max_workers=concurrency) as pool:
            samples = list(pool.map(request, range(count)))
    finally:
        stop.set()
        monitor_thread.join()
    elapsed = time.perf_counter() - wall
    after, rss = process_stats(pid)
    times = [v[0] for v in samples]
    require(len({v[1] for v in samples}) == 1, "same fixture changed payload size")
    return {
        "requests": count, "concurrency": concurrency,
        "p50_ms": round(statistics.median(times), 3),
        "p95_ms": round(percentile(times, .95), 3),
        "p99_ms": round(percentile(times, .99), 3),
        "requests_per_sec": round(count / elapsed, 2),
        "server_cpu_sec": round(after - before, 3),
        "server_rss_peak_mib": round(max(peak_rss[0], rss) / 2**20, 2),
        "payload_bytes": samples[0][1],
    }


def compare(client, binary, fixture):
    pid = process_id(binary)
    root = project_path(fixture["org_a_id"], fixture["project_a_id"])
    layer = fixture["layers"]["epsg4326_1k"]
    url = f"{root}/layers/{layer['layer_id']}/viewport"
    owner = fixture["session_a_token"]
    headers = {
        "json": session_headers(owner, Accept="application/json"),
        "arrow": session_headers(owner, Accept=MEDIA),
    }
    content_types = {"json":"application/json", "arrow":MEDIA}
    result = []
    for label, limit in [("small",3),("large",1000)]:
        params = _pins(layer) | HANOI | {"limit": limit}
        a = client.get(url, params=params, headers=headers["json"])
        b = client.get(url, params=params, headers=headers["arrow"])
        require(a.status_code == 200 and decode(b) == a.json(), "benchmark input parity")
        row = {
            "profile":label, "features":len(a.json()["items"]),
            "json_bytes":len(a.content), "arrow_bytes":len(b.content),
            "json_gzip_bytes":len(gzip.compress(a.content, compresslevel=6, mtime=0)),
            "arrow_gzip_bytes":len(gzip.compress(b.content, compresslevel=6, mtime=0)),
            "trials":[],
        }
        for concurrency,count in [(1,20),(20,60)]:
            # Alternate order between profiles to reduce systematic warm-cache bias.
            order = ["json","arrow"] if concurrency == 1 else ["arrow","json"]
            for fmt in order:
                for _ in range(2):
                    require(client.get(url,params=params,headers=headers[fmt]).status_code == 200,"warmup")
                measured=trial(client,pid,url,params,headers[fmt],concurrency,count,content_types[fmt])
                row["trials"].append({"format":fmt,**measured})
                print(json.dumps({"profile":label,"format":fmt,**measured}),flush=True)
        result.append(row)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate",type=Path,required=True)
    args = parser.parse_args()
    binary = args.candidate.resolve()
    if not binary.is_file() or not os.access(binary,os.X_OK):
        parser.error("build the candidate first")
    with tempfile.TemporaryDirectory(prefix="openvietgis-arrow-benchmark-") as directory:
        work = Path(directory)
        with database(os.environ.get("OVG_PARITY_PG_ADMIN_URL", baseline.DEFAULT_ADMIN_PG_URL)) as (owner_url,runtime_url):
            artifacts = work / "artifacts"
            artifacts.mkdir()
            configure_python(owner_url,runtime_url,artifacts)
            baseline.run_alembic_upgrade(owner_url,runtime_url)
            fixture=baseline.seed_benchmark_database(owner_url,seed=SEED,scales=["1k"],csrf_secret=baseline.DEFAULT_CSRF_SECRET)
            verify_database_role(runtime_url)
            with rust_client(binary,runtime_url,work) as client:
                results=compare(client,binary,fixture)
    with binary.open("rb") as stream:
        sha=hashlib.file_digest(stream,"sha256").hexdigest()
    print(json.dumps({"candidate_sha256":sha,"db_pool":1,"timing":"warm HTTP body retrieval; gzip is offline size estimate","results":results},indent=2))


if __name__=="__main__":
    main()

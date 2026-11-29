"""Reproducible local Linux benchmark receipt; operator runs trusted argv.
Measures wall time and peak child RSS (Linux ru_maxrss, not total process-tree
or cgroup peak). NVIDIA device memory is sampled device-wide, not process VRAM.
Independent accuracy measurements must be supplied from a separate evaluator.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import resource
import subprocess
import threading
import time

def digest(p):
    h=hashlib.sha256()
    with p.open("rb") as f:
        while b:=f.read(65536): h.update(b)
    return h.hexdigest()

def main(a):
    if not a.command or not a.dataset.is_file() or a.output.exists():
        raise ValueError("trusted command, dataset manifest and fresh receipt required")
    stop=threading.Event();gpu={};samples=0
    def poll():
        nonlocal samples
        while not stop.is_set():
            try:
                q=subprocess.run(["nvidia-smi","--query-gpu=uuid,memory.used","--format=csv,noheader,nounits"],
                    capture_output=True,text=True,timeout=3,check=True)
                for row in q.stdout.splitlines():
                    uuid,used=(s.strip() for s in row.split(","))
                    gpu[uuid]=max(gpu.get(uuid,0),int(used))
                samples+=1
            except (OSError,ValueError,subprocess.SubprocessError): pass
            stop.wait(0.5)
    thread=threading.Thread(target=poll,daemon=True);thread.start()
    start=time.monotonic();result=None
    try:
        result=subprocess.run(a.command,timeout=a.timeout,check=False)
    finally:
        stop.set();thread.join()
    receipt={"schema":1,"engine":a.engine,"revision":a.revision,
      "dataset_manifest_sha256":digest(a.dataset),"wall_seconds":time.monotonic()-start,
      "peak_child_rss_kib":resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss,
      "device_wide_peak_vram_mib":gpu or None,"gpu_samples":samples,
      "host":{"platform":platform.platform(),"processor":platform.processor(),"cpu_count":os.cpu_count()},
      "exit_code":result.returncode,"accuracy":"not_measured"}
    with a.output.open("x",encoding="utf-8") as f: json.dump(receipt,f,indent=2,sort_keys=True)
    raise SystemExit(result.returncode)
if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("--engine",required=True);p.add_argument("--revision",required=True)
    p.add_argument("--dataset",type=Path,required=True);p.add_argument("--output",type=Path,required=True)
    p.add_argument("--timeout",type=int,default=43200);p.add_argument("command",nargs=argparse.REMAINDER)
    a=p.parse_args()
    if a.command and a.command[0]=="--":a.command.pop(0)
    main(a)

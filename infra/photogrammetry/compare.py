"""Compare real benchmark receipts and paired independent checkpoints.
CSV: id,expected_e,expected_n,expected_z,actual_e,actual_n,actual_z.
Operator verifies equal processing settings, datum, outputs and independent checks.
"""
import argparse
import csv
import json
import math
from pathlib import Path

def read_json(p):
    if p.stat().st_size>1024**2:raise ValueError("receipt too large")
    return json.loads(p.read_text(encoding="utf-8"))

def checkpoints(p):
    if p.stat().st_size>16*1024**2:raise ValueError("checkpoint file too large")
    result={}
    with p.open(newline="",encoding="utf-8-sig") as f:
        r=csv.DictReader(f)
        if r.fieldnames!=["id","expected_e","expected_n","expected_z","actual_e","actual_n","actual_z"]:
            raise ValueError("checkpoint columns")
        for row in r:
            k=row["id"]
            if not k or k in result or len(result)>=100000:raise ValueError("checkpoint IDs")
            nums=tuple(float(row[n]) for n in r.fieldnames[1:])
            if not all(map(math.isfinite,nums)):raise ValueError("nonfinite checkpoint")
            result[k]=(nums[:3],nums[3:])
    if len(result)<3:raise ValueError("three or more independent checkpoints required")
    return result

def quality(c):
    d=[tuple(y-x for x,y in zip(e,a)) for e,a in c.values()]
    n=len(d)
    return {"checkpoints":n,"xy_rmse_m":math.sqrt(sum(x*x+y*y for x,y,z in d)/n),
        "z_rmse_m":math.sqrt(sum(z*z for x,y,z in d)/n),
        "max_3d_m":max(math.hypot(*v) for v in d)}

def compare(a,b,x,y):
    if a["schema"]!=1 or b["schema"]!=1 or a["exit_code"]!=0 or b["exit_code"]!=0:
        raise ValueError("successful run receipts required")
    if a["dataset_manifest_sha256"]!=b["dataset_manifest_sha256"] or a["host"]!=b["host"]:
        raise ValueError("dataset or host mismatch")
    if set(x)!=set(y) or any(x[k][0]!=y[k][0] for k in x):
        raise ValueError("independent checkpoints differ")
    for r in (a,b):
        if not math.isfinite(r["wall_seconds"]) or r["wall_seconds"]<=0 or r["peak_child_rss_kib"]<=0:
            raise ValueError("invalid measurements")
    return {"schema":1,"baseline":a["engine"],"candidate":b["engine"],
        "baseline_revision":a["revision"],"candidate_revision":b["revision"],
        "wall_speed_ratio":a["wall_seconds"]/b["wall_seconds"],
        "peak_child_rss_ratio":a["peak_child_rss_kib"]/b["peak_child_rss_kib"],
        "baseline_device_wide_peak_vram_mib":a["device_wide_peak_vram_mib"],
        "candidate_device_wide_peak_vram_mib":b["device_wide_peak_vram_mib"],
        "baseline_quality":quality(x),"candidate_quality":quality(y),
        "qualification":"paired evidence; operator must confirm equal settings and independent checkpoints"}

if __name__=="__main__":
    p=argparse.ArgumentParser()
    for k in ("baseline","candidate","baseline-checks","candidate-checks","output"):
        p.add_argument("--"+k,type=Path,required=True)
    a=p.parse_args();q=compare(read_json(a.baseline),read_json(a.candidate),checkpoints(a.baseline_checks),checkpoints(a.candidate_checks))
    with a.output.open("x",encoding="utf-8") as f:json.dump(q,f,indent=2,sort_keys=True)

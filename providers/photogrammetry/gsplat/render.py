"""Single-view CUDA inference candidate, canonical 3DGS PLY.
No pickle or arbitrary shader loading. Not a persistent interactive renderer.
"""
import argparse
import importlib.metadata
import json
import math
import os
from pathlib import Path
import re
import numpy as np
import torch
from train import require, render, MAX_PIXELS

def load_model(path, cap, byte_cap):
    require(path.stat().st_size <= byte_cap, "model bytes")
    with path.open("rb") as f:
        header=[]; total=0
        while True:
            b=f.readline(4097)
            require(b.endswith(b"\n") and len(b)<=4096,"PLY header")
            total+=len(b)
            require(total<=65536,"header cap")
            line=b.decode("ascii").strip()
            if line.startswith("comment ") or line.startswith("obj_info "):
                continue
            header.append(line)
            if line=="end_header":
                break
        require(header[:2]==["ply","format binary_little_endian 1.0"],"PLY format")
        m=re.fullmatch(r"element vertex ([0-9]+)",header[2])
        require(m is not None,"vertex count")
        n=int(m.group(1))
        require(0<n<=cap,"primitive cap")
        props=header[3:-1]
        degree={17:0,26:1,41:2,62:3}.get(len(props))
        require(degree is not None,"SH degree")
        rest=3*((degree+1)**2-1)
        names=["x","y","z","nx","ny","nz"]+[f"f_dc_{i}" for i in range(3)]+[f"f_rest_{i}" for i in range(rest)]+["opacity"]+[f"scale_{i}" for i in range(3)]+[f"rot_{i}" for i in range(4)]
        require(props==["property float "+v for v in names],"PLY schema")
        require(path.stat().st_size==f.tell()+n*len(names)*4,"PLY length")
        rows=np.fromfile(f,dtype="<f4",count=n*len(names)).reshape(n,len(names))
    require(np.isfinite(rows).all(),"finite model")
    xyz=rows[:,:3].astype(np.float64)
    require(np.max(np.abs(xyz))<=1e6,"local frame")
    origin=xyz.mean(axis=0)
    scale=float(np.max(np.linalg.norm(xyz-origin,axis=1)))
    k=9+rest
    # A selected view can contain only one primitive or coincident centres.
    # Use a positive local scale based on its covariance when extent is zero.
    if scale<=1e-6:
        scale=float(np.exp(rows[:,k+1:k+4].astype(np.float64)).max())
    require(math.isfinite(scale) and scale>1e-12,"model extent")
    logscale=rows[:,k+1:k+4]-math.log(scale)
    require(np.all(logscale>=-30) and np.all(logscale<=5),"scale limits")
    require(np.all(np.abs(rows[:,6:k])<=100),"SH limits")
    q=rows[:,k+4:k+8]
    require(np.all(np.linalg.norm(q.astype(np.float64),axis=1)>1e-12),"quaternion")
    def tensor(v):
        return torch.tensor(v,dtype=torch.float32,device="cuda")
    params={
        "means":tensor((xyz-origin)/scale),
        "scales":tensor(logscale),
        "quats":tensor(q),
        "opacities":tensor(rows[:,k]),
        "sh0":tensor(rows[:,6:9])[:,None,:],
        "shN":tensor(rows[:,9:k].reshape(n,3,-1).transpose(0,2,1)),
    }
    return params,origin,scale,degree

def camera(path,origin,scale):
    require(path.stat().st_size<=16384,"camera bytes")
    return camera_object(json.loads(path.read_text()),origin,scale)

def camera_object(v,origin,scale):
    require(set(v)=={"version","width","height","rotation","center","K"} and v["version"]==1,"camera schema")
    w,h=v["width"],v["height"]
    require(type(w)is int and type(h)is int and 0<w<=8192 and 0<h<=8192 and w*h<=MAX_PIXELS,"image size")
    R=np.asarray(v["rotation"],dtype=np.float64)
    C=np.asarray(v["center"],dtype=np.float64)
    K=np.asarray(v["K"],dtype=np.float64)
    require(R.shape==(3,3) and C.shape==(3,) and K.shape==(3,3),"camera dimensions")
    require(np.isfinite(R).all() and np.isfinite(C).all() and np.isfinite(K).all(),"camera finite")
    require(np.max(np.abs(R@R.T-np.eye(3)))<1e-6 and abs(np.linalg.det(R)-1)<1e-6,"rotation")
    require(K[0,0]>0 and K[1,1]>0 and K[0,1]==0 and K[1,0]==0 and np.array_equal(K[2],[0,0,1]),"intrinsics")
    view=np.eye(4,dtype=np.float32)
    view[:3,:3]=R
    view[:3,3]=-R@((C-origin)/scale)
    require(np.isfinite(view).all(),"view matrix")
    return torch.from_numpy(view).cuda()[None],torch.tensor(K,dtype=torch.float32,device="cuda")[None],w,h

@torch.no_grad()
def main(args):
    require(importlib.metadata.version("gsplat")=="1.5.3","API version")
    require(torch.cuda.is_available() and torch.cuda.device_count()==1,"assigned GPU")
    require(0<args.max_gaussians<=500000 and 0<args.max_bytes<=256*1024**2,"resource caps")
    params,origin,scale,degree=load_model(args.model,args.max_gaussians,args.max_bytes)
    view,K,w,h=camera(args.camera,origin,scale)
    rgb,alpha,_=render(params,view,K,w,h,degree)
    require(bool(torch.isfinite(rgb).all()) and bool(torch.isfinite(alpha).all()),"invalid render")
    # gsplat black-background RGB is premultiplied; convert to straight alpha.
    a=alpha.clamp(0,1)
    straight=torch.where(a>1e-6,rgb/a.clamp_min(1e-6),torch.zeros_like(rgb))
    rgba=torch.cat((straight.clamp(0,1),a),dim=-1)
    out=(rgba*255).round().to(torch.uint8).cpu().numpy()
    require(out.shape==(h,w,4),"RGBA shape")
    tmp=args.output.with_suffix(".pending")
    with tmp.open("xb") as f:
        out.tofile(f);f.flush();os.fsync(f.fileno())
    os.link(tmp,args.output);tmp.unlink()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--model",type=Path,required=True)
    p.add_argument("--camera",type=Path,required=True)
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--max-gaussians",type=int,required=True)
    p.add_argument("--max-bytes",type=int,required=True)
    main(p.parse_args())

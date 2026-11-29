"""Experimental gsplat 1.5.3 provider. Fixed-count initial training lane.
All inputs are host-authorized immutable files. No downloads or pickle loads.
"""
import argparse
import importlib.metadata
import json
import math
import os
from pathlib import Path
import random
import re

import numpy as np
from PIL import Image
import torch
from gsplat import rasterization

SH0 = 0.28209479177387814
MAX_PIXELS = 4_194_304

def require(condition, message):
    if not condition:
        raise ValueError(message)

def load_cameras(path):
    require(path.stat().st_size <= 8 * 1024**2, "camera manifest too large")
    obj = json.loads(path.read_text())
    require(obj.get("version") == 1 and isinstance(obj.get("views"), list), "camera schema")
    views = obj["views"]
    require(5 <= len(views) <= 4094, "view count")
    names = set()
    for v in views:
        name = v["file"]
        require(isinstance(name, str) and re.fullmatch(r"[A-Za-z0-9_-]+\.jpg", name), "image name")
        require(name not in names and v["split"] in ("train", "test"), "split/duplicate")
        names.add(name)
        w, h = v["width"], v["height"]
        require(type(w) is int and type(h) is int and 0 < w <= 8192 and 0 < h <= 8192 and w*h <= MAX_PIXELS, "image extent")
        R = np.asarray(v["rotation"], dtype=np.float64)
        C = np.asarray(v["center"], dtype=np.float64)
        K = np.asarray(v["K"], dtype=np.float64)
        require(R.shape == (3,3) and C.shape == (3,) and K.shape == (3,3), "camera dimensions")
        require(np.isfinite(R).all() and np.isfinite(C).all() and np.isfinite(K).all(), "camera finite")
        require(np.max(np.abs(R@R.T-np.eye(3))) < 1e-6 and abs(np.linalg.det(R)-1)<1e-6, "rotation")
        require(K[0,0]>0 and K[1,1]>0 and K[0,1]==0 and K[1,0]==0 and np.array_equal(K[2],[0,0,1]), "intrinsics")
        require(np.max(np.abs(C)) <= 1e6, "local reconstruction frame required")
    train = [v for v in views if v["split"]=="train"]
    test = [v for v in views if v["split"]=="test"]
    require(len(train)>=4 and 1<=len(test)<=128, "independent held-out views required")
    return train, test

def read_seed(path, max_gaussians):
    # Strict binary little-endian XYZ+RGB only. No executable serialization.
    with path.open("rb") as f:
        header = []
        total = 0
        while True:
            b = f.readline(4097)
            require(b.endswith(b"\n") and len(b)<=4096, "seed header")
            total += len(b)
            require(total<=65536, "seed header limit")
            line = b.decode("ascii").strip()
            if line.startswith("comment "):
                continue
            header.append(line)
            if line=="end_header":
                break
        require(len(header)==10 and header[:2]==["ply","format binary_little_endian 1.0"], "seed format")
        match = re.fullmatch(r"element vertex ([0-9]+)",header[2])
        require(match is not None, "seed count")
        n = int(match.group(1))
        require(4<=n<=max_gaussians, "seed count cap")
        require(header[3:]==["property float x","property float y","property float z","property uchar red","property uchar green","property uchar blue","end_header"], "seed schema")
        dtype=np.dtype([("xyz","<f4",(3,)),("rgb","u1",(3,))])
        require(path.stat().st_size==f.tell()+n*dtype.itemsize,"seed length")
        arr=np.fromfile(f,dtype=dtype,count=n)
    xyz=arr["xyz"].copy()
    require(len(arr)==n and np.isfinite(xyz).all() and np.max(np.abs(xyz))<=1e6, "seed coordinates")
    return xyz, arr["rgb"].astype(np.float32)/255

def camera_image(root,v,origin,scale):
    path=root/v["file"]
    with Image.open(path) as im:
        require(im.format=="JPEG" and im.size==(v["width"],v["height"]), "JPEG dimensions")
        rgb=np.asarray(im.convert("RGB"),dtype=np.float32)/255.
    R=np.asarray(v["rotation"],dtype=np.float64)
    C=(np.asarray(v["center"],dtype=np.float64)-origin)/scale
    mat=np.eye(4,dtype=np.float32)
    mat[:3,:3]=R
    mat[:3,3]=-R@C
    return (torch.from_numpy(rgb).cuda(),torch.from_numpy(mat).cuda()[None],
            torch.tensor(v["K"],dtype=torch.float32,device="cuda")[None])

def render(params,view,K,w,h,degree):
    coeff=torch.cat((params["sh0"],params["shN"]),dim=1)
    image,alpha,info=rasterization(
        means=params["means"],quats=torch.nn.functional.normalize(params["quats"],dim=-1),
        scales=params["scales"].exp(),opacities=params["opacities"].sigmoid(),
        colors=coeff,viewmats=view,Ks=K,width=w,height=h,
        sh_degree=degree,packed=True,near_plane=0.001,far_plane=1000.,
        backgrounds=torch.zeros((1,3),device="cuda"))
    return image[0],alpha[0],info

def export(path,params,origin,scale,degree):
    def cpu(key):
        return params[key].detach().float().cpu().numpy()
    xyz=(cpu("means").astype(np.float64)*scale+origin).astype(np.float32)
    dc=cpu("sh0")[:,0,:]
    rest=cpu("shN").transpose(0,2,1).reshape(len(xyz),-1)
    logits=cpu("opacities")[:,None]
    scales=cpu("scales")+math.log(scale)
    q=torch.nn.functional.normalize(params["quats"].detach(),dim=-1).cpu().numpy()
    rows=np.concatenate([xyz,np.zeros_like(xyz),dc,rest,logits,scales,q],axis=1).astype("<f4")
    require(np.isfinite(rows).all(),"nonfinite model")
    names=["x","y","z","nx","ny","nz"]+[f"f_dc_{i}" for i in range(3)]+[f"f_rest_{i}" for i in range(3*((degree+1)**2-1))]+["opacity"]+[f"scale_{i}" for i in range(3)]+[f"rot_{i}" for i in range(4)]
    require(rows.shape[1]==len(names),"PLY layout")
    tmp=path.with_suffix(".pending")
    with tmp.open("xb") as f:
        f.write(("ply\nformat binary_little_endian 1.0\nelement vertex "+str(len(rows))+"\n"+"".join("property float "+n+"\n" for n in names)+"end_header\n").encode("ascii"))
        rows.tofile(f)
        f.flush()
        os.fsync(f.fileno())
    os.link(tmp,path)
    tmp.unlink()

def train(args):
    require(importlib.metadata.version("gsplat")=="1.5.3","qualified API version required")
    require(torch.cuda.is_available() and torch.cuda.device_count()==1,"exactly one assigned CUDA device")
    require(100<=args.iterations<=100000 and 4<=args.max_gaussians<=500000 and 0<=args.sh_degree<=3,"training limits")
    root=args.dataset.parent
    manifest=json.loads(args.dataset.read_text())
    train_views,test_views=load_cameras(root/"cameras.json")
    require(set(manifest["files"])=={"cameras.json","seed.ply"}|{v["file"] for v in train_views+test_views},"dataset inventory")
    xyz,rgb=read_seed(root/"seed.ply",args.max_gaussians)
    origin=np.mean(xyz,axis=0,dtype=np.float64)
    scale=float(np.max(np.linalg.norm(xyz.astype(np.float64)-origin,axis=1)))
    require(math.isfinite(scale) and scale>1e-6,"degenerate seed")
    n=len(xyz);device="cuda"
    random.seed(42);torch.manual_seed(42)
    means=torch.tensor((xyz.astype(np.float64)-origin)/scale,dtype=torch.float32,device=device)
    sh0=torch.tensor((rgb-0.5)/SH0,device=device)[:,None,:]
    # Uniform initial radius is a baseline, not nearest-neighbour initialization.
    radius=max(1e-5,min(0.05,0.5/n**(1/3)))
    q=torch.zeros((n,4),device=device);q[:,0]=1.
    params=torch.nn.ParameterDict({
      "means":torch.nn.Parameter(means),
      "scales":torch.nn.Parameter(torch.full((n,3),math.log(radius),device=device)),
      "quats":torch.nn.Parameter(q),
      "opacities":torch.nn.Parameter(torch.full((n,),-2.1972246,device=device)),
      "sh0":torch.nn.Parameter(sh0),
      "shN":torch.nn.Parameter(torch.zeros((n,(args.sh_degree+1)**2-1,3),device=device)),
    })
    rates={"means":1.6e-4,"scales":5e-3,"quats":1e-3,"opacities":5e-2,"sh0":2.5e-3,"shN":1.25e-4}
    optimizer=torch.optim.Adam([{"params":[v],"lr":rates[k]} for k,v in params.items()],eps=1e-8)
    for step in range(args.iterations):
        v=random.choice(train_views)
        target,view,K=camera_image(root,v,origin,scale)
        optimizer.zero_grad(set_to_none=True)
        image,_,_=render(params,view,K,v["width"],v["height"],args.sh_degree)
        loss=(image-target).abs().mean()
        require(bool(torch.isfinite(loss)),"nonfinite loss")
        loss.backward()
        optimizer.step()
        with torch.no_grad():
            params["scales"].clamp_(-12,0)
            params["opacities"].clamp_(-12,12)
            params["quats"].copy_(torch.nn.functional.normalize(params["quats"],dim=-1))
        if step%100==0:
            print(json.dumps({"iteration":step+1,"loss":float(loss.detach())}),flush=True)
    metrics=[]
    with torch.no_grad():
        for v in test_views:
            target,view,K=camera_image(root,v,origin,scale)
            image,alpha,_=render(params,view,K,v["width"],v["height"],args.sh_degree)
            mse=float((image.clamp(0,1)-target).square().mean())
            require(math.isfinite(mse),"invalid evaluation")
            metrics.append({"file":v["file"],"psnr_db":-10*math.log10(max(mse,1e-12)),"mean_alpha":float(alpha.mean())})
    export(args.output,params,origin,scale,args.sh_degree)
    report={"version":1,"train_views":len(train_views),"test_views":len(test_views),"gaussians":n,
            "iterations":args.iterations,"mean_psnr_db":sum(m["psnr_db"] for m in metrics)/len(metrics),"views":metrics}
    with (args.output.parent/"metrics.json").open("x") as f:
        json.dump(report,f,allow_nan=False)
        f.flush();os.fsync(f.fileno())

if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--dataset",type=Path,required=True)
    parser.add_argument("--output",type=Path,required=True)
    parser.add_argument("--iterations",type=int,required=True)
    parser.add_argument("--max-gaussians",type=int,required=True)
    parser.add_argument("--sh-degree",type=int,required=True)
    train(parser.parse_args())

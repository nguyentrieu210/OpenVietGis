"""Resident CUDA model and bounded binary frame protocol, version 1.
stdin newline JSON (4096 bytes), stdout fixed 20-byte little-endian header
and raw RGBA payload. stderr only for errors. A request failure ends session.
"""
import argparse
import importlib.metadata
import json
from pathlib import Path
import struct
import sys
import numpy as np
import torch
from render import load_model,camera_object
from train import require,render

MAX_LINE=4096
def frame(out,magic,seq,w,h,payload):
    out.write(struct.pack("<4sIIII",magic,seq,w,h,len(payload)))
    out.write(payload)
    out.flush()

@torch.no_grad()
def tiled(params,view,K,w,h,degree,side):
    # Translate principal point by tile origin. Same camera and full model
    # for each tile: no false culling of splats crossing boundaries.
    out=np.empty((h,w,4),dtype=np.uint8)
    for y in range(0,h,side):
        for x in range(0,w,side):
            tw,th=min(side,w-x),min(side,h-y)
            shifted=K.clone()
            shifted[:,0,2]-=x
            shifted[:,1,2]-=y
            rgb,alpha,_=render(params,view,shifted,tw,th,degree)
            require(bool(torch.isfinite(rgb).all()) and bool(torch.isfinite(alpha).all()),"nonfinite frame")
            a=alpha.clamp(0,1)
            rgb=torch.where(a>1e-6,rgb/a.clamp_min(1e-6),torch.zeros_like(rgb))
            rgba=torch.cat((rgb.clamp(0,1),a),dim=-1)
            out[y:y+th,x:x+tw]=(rgba*255).round().to(torch.uint8).cpu().numpy()
    return out.tobytes(order="C")

@torch.no_grad()
def main(a):
    require(importlib.metadata.version("gsplat")=="1.5.3","qualified API version")
    require(torch.cuda.is_available() and torch.cuda.device_count()==1,"assigned GPU")
    require(0<a.max_gaussians<=500000 and 0<a.max_bytes<=256*1024**2,"model caps")
    require(1<=a.max_frames<=10000 and a.tile_side in (256,512,1024),"session caps")
    require(1<=a.max_pixels<=4194304 and 1<=a.max_tiles<=64,"frame caps")
    params,origin,scale,degree=load_model(a.model,a.max_gaussians,a.max_bytes)
    inp,out=sys.stdin.buffer,sys.stdout.buffer
    frame(out,b"OVGR",0,0,0,b"")
    for seq in range(1,a.max_frames+1):
        line=inp.readline(MAX_LINE+1)
        if not line:
            return
        require(len(line)<=MAX_LINE and line.endswith(b"\n"),"request length")
        v=json.loads(line)
        require(isinstance(v,dict) and set(v)=={"version","id","camera"} and v["version"]==1 and type(v["id"]) is int and v["id"]==seq,"request sequence")
        view,K,w,h=camera_object(v["camera"],origin,scale)
        require(w*h<=a.max_pixels,"frame pixels")
        require(((w+a.tile_side-1)//a.tile_side)*((h+a.tile_side-1)//a.tile_side)<=a.max_tiles,"tile count")
        payload=tiled(params,view,K,w,h,degree,a.tile_side)
        frame(out,b"OVGF",seq,w,h,payload)

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--model",type=Path,required=True)
    p.add_argument("--max-gaussians",type=int,required=True)
    p.add_argument("--max-bytes",type=int,required=True)
    p.add_argument("--max-frames",type=int,required=True)
    p.add_argument("--tile-side",type=int,required=True)
    p.add_argument("--max-pixels",type=int,required=True)
    p.add_argument("--max-tiles",type=int,required=True)
    main(p.parse_args())

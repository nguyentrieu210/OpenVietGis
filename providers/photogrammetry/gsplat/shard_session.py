"""Persistent GPU spatial shard cache, protocol v2.
A trusted host supplies manifest digest and authorized read-only package.
Fixed scene normalization across camera updates. No executable serialization.
"""
import argparse
from collections import OrderedDict
import hashlib
import importlib.metadata
import json
import math
from pathlib import Path
import re
import sys
import numpy as np
import torch
from train import require
from render import camera_object
from session import frame,tiled

def exact_file(path,n):
    require(path.is_file() and not path.is_symlink() and path.stat().st_size==n,"object extent")
    with path.open("rb") as f:
        b=f.read(n+1)
    require(len(b)==n,"object length")
    return b

def load_manifest(root,expected):
    path=root/"shards.json"
    n=path.stat().st_size
    require(0<n<=32*1024**2,"manifest cap")
    raw=exact_file(path,n)
    require(hashlib.sha256(raw).hexdigest()==expected,"manifest digest")
    m=json.loads(raw)
    require(set(m)=={"version","model_sha256","degree","step","support_sigma","count","shards"} and m["version"]==1,"manifest schema")
    degree=m["degree"];step=m["step"];sigma=m["support_sigma"]
    require(type(degree)is int and 0<=degree<=3 and math.isfinite(step) and step>0 and 3<=sigma<=8,"codec")
    require(re.fullmatch("[a-f0-9]{64}",m["model_sha256"]) is not None,"model digest")
    ncoeff=3*(degree+1)**2;stride=44+2*ncoeff
    shards=m["shards"]
    require(0<len(shards)<=100000,"shard cap")
    count=0
    low=np.full(3,np.inf);high=np.full(3,-np.inf)
    for s in shards:
        require(set(s)=={"bucket","min","max","count","sha256","bytes"},"shard schema")
        require(type(s["count"])is int and 1<=s["count"]<=65536 and s["bytes"]==stride*s["count"],"shard size")
        require(re.fullmatch("[a-f0-9]{64}",s["sha256"]) is not None,"shard hash")
        lo=np.asarray(s["min"],dtype=np.float64);hi=np.asarray(s["max"],dtype=np.float64)
        require(lo.shape==(3,) and hi.shape==(3,) and np.isfinite(lo).all() and np.isfinite(hi).all() and (lo<=hi).all(),"bounds")
        require(np.max(np.abs([lo,hi]))<=1e9,"scene extent")
        low=np.minimum(low,lo);high=np.maximum(high,hi);count+=s["count"]
    require(count==m["count"] and 0<count<=100000000,"model count")
    origin=low*0.5+high*0.5
    scale=float(np.max(high-low))
    require(math.isfinite(scale) and scale>1e-12,"scene scale")
    return m,origin,scale,ncoeff

class Residency:
    def __init__(self,root,m,origin,scale,ncoeff,budget):
        self.root=root;self.m=m;self.origin=origin;self.scale=scale
        self.ncoeff=ncoeff;self.budget=budget;self.cache=OrderedDict();self.bytes=0
        # 3 position + 3 log scales + 4 quaternion + 1 opacity + all SH.
        self.row_bytes=4*(11+ncoeff)

    def load(self,i):
        s=self.m["shards"][i];n=s["count"]
        raw=exact_file(self.root/"objects"/s["sha256"],s["bytes"])
        require(hashlib.sha256(raw).hexdigest()==s["sha256"],"shard digest")
        dt=np.dtype([("geometry","<f4",(11,)),("sh","<i2",(self.ncoeff,))])
        a=np.frombuffer(raw,dtype=dt,count=n)
        g=a["geometry"].copy()
        sh=a["sh"].astype(np.float32)*self.m["step"]
        require(np.isfinite(g).all() and np.isfinite(sh).all() and np.max(np.abs(sh))<=100,"finite values")
        require(not np.any(a["sh"]==-32768),"reserved code")
        xyz=g[:,:3].astype(np.float64)
        logscale=g[:,4:7].astype(np.float64)-math.log(self.scale)
        q=g[:,7:11]
        require(np.all(logscale>=-30) and np.all(logscale<=5),"relative scale")
        require(np.all(np.linalg.norm(q.astype(np.float64),axis=1)>1e-12),"quaternion")
        # Verify decoded support is within the trusted shard bounds.
        radius=np.exp(g[:,4:7].astype(np.float64)).max(axis=1)*self.m["support_sigma"]
        lo=np.asarray(s["min"]);hi=np.asarray(s["max"])
        tol=1e-8*(1+np.maximum(np.abs(lo),np.abs(hi)))
        require(np.all(xyz-radius[:,None]>=lo-tol) and np.all(xyz+radius[:,None]<=hi+tol),"support bounds")
        def tensor(v):
            return torch.tensor(v,dtype=torch.float32,device="cuda")
        return {"means":tensor((xyz-self.origin)/self.scale),
                "opacities":tensor(g[:,3]),"scales":tensor(logscale),
                "quats":tensor(q),"sh0":tensor(sh[:,:3])[:,None,:],
                "shN":tensor(sh[:,3:].reshape(n,3,-1).transpose(0,2,1))}

    def prefetch(self,ids):
        # Never evict useful resident shards for speculation. Frame already
        # sent; this is idle prefetch, not overlapped asynchronous rasterization.
        spare=min(self.budget-self.bytes,self.budget//10,16*1024**2)
        for i in ids:
            if i in self.cache:
                continue
            size=self.m["shards"][i]["count"]*self.row_bytes
            if size>spare:
                continue
            self.cache[i]=self.load(i)
            self.bytes+=size
            spare-=size

    def prepare(self,ids):
        wanted=set(ids)
        need=sum(self.m["shards"][i]["count"]*self.row_bytes for i in ids)
        require(need<=self.budget,"visible parameter budget")
        misses=[i for i in ids if i not in self.cache]
        pending=sum(self.m["shards"][i]["count"]*self.row_bytes for i in misses)
        for i in list(self.cache):
            if self.bytes+pending<=self.budget:
                break
            if i not in wanted:
                self.bytes-=self.m["shards"][i]["count"]*self.row_bytes
                del self.cache[i]
        require(self.bytes+pending<=self.budget,"cache budget")
        for i in misses:
            self.cache[i]=self.load(i)
            self.bytes+=self.m["shards"][i]["count"]*self.row_bytes
        for i in ids:
            self.cache.move_to_end(i)
        if not ids:
            return None
        # A single merged parameter set preserves global depth ordering.
        # Extra concatenation and raster workspace are outside cache bytes.
        return {k:torch.cat([self.cache[i][k] for i in ids],dim=0)
                for k in self.cache[ids[0]]}

@torch.no_grad()
def main(a):
    require(importlib.metadata.version("gsplat")=="1.5.3","API version")
    require(torch.cuda.is_available() and torch.cuda.device_count()==1,"assigned GPU")
    require(1<=a.max_frames<=10000 and a.tile_side in (256,512,1024),"session caps")
    require(1<=a.max_pixels<=4194304 and 1<=a.max_tiles<=64 and 1<=a.max_points<=500000,"frame caps")
    require(1<=a.max_shards<=4096 and 1<=a.cache_bytes<=8*1024**3,"cache caps")
    m,origin,scale,ncoeff=load_manifest(a.package,a.manifest_sha)
    cache=Residency(a.package,m,origin,scale,ncoeff,a.cache_bytes)
    inp,out=sys.stdin.buffer,sys.stdout.buffer
    frame(out,b"OVSR",0,0,0,b"")
    for seq in range(1,a.max_frames+1):
        line=inp.readline(65537)
        if not line:
            return
        require(len(line)<=65536 and line.endswith(b"\n"),"request cap")
        v=json.loads(line)
        require(set(v) in ({"version","id","camera","shards"},{"version","id","camera","shards","prefetch"}) and v["version"]==2 and type(v["id"])is int and v["id"]==seq,"request")
        ids=v["shards"]
        require(isinstance(ids,list) and len(ids)<=a.max_shards and all(type(i)is int and 0<=i<len(m["shards"]) for i in ids),"shard ids")
        require(ids==sorted(set(ids)),"duplicate or unsorted ids")
        prefetch=v.get("prefetch",[])
        require(isinstance(prefetch,list) and len(prefetch)<=16 and all(type(i)is int and 0<=i<len(m["shards"]) for i in prefetch),"prefetch ids")
        require(len(set(prefetch))==len(prefetch) and not set(ids).intersection(prefetch),"prefetch overlap")
        points=sum(m["shards"][i]["count"] for i in ids)
        require(points<=a.max_points,"point budget")
        view,K,w,h=camera_object(v["camera"],origin,scale)
        require(w*h<=a.max_pixels and ((w+a.tile_side-1)//a.tile_side)*((h+a.tile_side-1)//a.tile_side)<=a.max_tiles,"frame cap")
        params=cache.prepare(ids)
        payload=bytes(w*h*4) if params is None else tiled(params,view,K,w,h,m["degree"],a.tile_side)
        del params
        frame(out,b"OVSF",seq,w,h,payload)
        cache.prefetch(prefetch)

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--package",type=Path,required=True)
    p.add_argument("--manifest-sha",required=True)
    for name in ("max-frames","tile-side","max-pixels","max-tiles","max-points","max-shards","cache-bytes"):
        p.add_argument("--"+name,type=int,required=True)
    main(p.parse_args())

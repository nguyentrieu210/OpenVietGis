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

def gpu_available(required, speculative=False):
    """Conservative advisory headroom check, not allocator enforcement.
    Do not count cached free PyTorch blocks as guaranteed contiguous space.
    """
    free,total=torch.cuda.mem_get_info()
    reserve=max(256*1024**2,total//20)
    if required+reserve<=free:
        return True
    if speculative:
        return False
    # Release unused allocator blocks once; in-flight/active tensors stay live.
    torch.cuda.empty_cache()
    free,total=torch.cuda.mem_get_info()
    return required+max(256*1024**2,total//20)<=free

class UploadQueue:
    """Two bounded in-flight pinned staging slots on one CUDA copy stream.
    Staging references stay alive until the corresponding CUDA event completes.
    """
    def __init__(self, torch_api=torch):
        self.torch=torch_api
        self.stream=torch_api.cuda.Stream()
        self.slots=[]

    def reap(self):
        self.slots=[(event, buffers) for event,buffers in self.slots if not event.query()]

    def available(self, demand):
        self.reap()
        if len(self.slots)>=2 and demand:
            self.slots[0][0].synchronize()
            self.reap()
        return len(self.slots)<2

    def submit(self, arrays):
        require(len(self.slots)<2,"upload slots exhausted")
        # Each shard is <=65,536 rows, at most 59 float32 values per row.
        pinned={k:self.torch.from_numpy(np.ascontiguousarray(v,dtype=np.float32)).pin_memory()
                for k,v in arrays.items()}
        gpu={}
        event=self.torch.cuda.Event()
        try:
            with self.torch.cuda.stream(self.stream):
                for k,src in pinned.items():
                    dst=self.torch.empty_like(src,device="cuda")
                    dst.copy_(src,non_blocking=True)
                    gpu[k]=dst
                event.record(self.stream)
        except BaseException:
            # Do not release pinned source memory with unfinished copies.
            self.stream.synchronize()
            raise
        self.slots.append((event,pinned))
        return gpu,event

    def close(self):
        self.stream.synchronize()
        self.slots.clear()

class Residency:
    def __init__(self,root,m,origin,scale,ncoeff,budget):
        self.root=root;self.m=m;self.origin=origin;self.scale=scale
        self.ncoeff=ncoeff;self.budget=budget;self.cache=OrderedDict();self.bytes=0
        # 3 position + 3 log scales + 4 quaternion + 1 opacity + all SH.
        self.row_bytes=4*(11+ncoeff)
        self.uploads=UploadQueue()

    def load(self,i,demand=True):
        if not self.uploads.available(demand):
            return None
        s=self.m["shards"][i];n=s["count"]
        if not gpu_available(n*self.row_bytes,speculative=not demand):
            if not demand:
                return None
            raise RuntimeError("insufficient GPU headroom for shard")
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
        return self.uploads.submit({"means":(xyz-self.origin)/self.scale,
                "opacities":g[:,3],"scales":logscale,
                "quats":q,"sh0":sh[:,:3][:,None,:],
                "shN":sh[:,3:].reshape(n,3,-1).transpose(0,2,1)})

    def prefetch(self,ids):
        # Never evict useful resident shards for speculation. Frame already
        # sent; enqueue nonblocking transfers into the dedicated copy stream.
        # At most two pinned staging slots are in flight.
        spare=min(self.budget-self.bytes,self.budget//10,16*1024**2)
        for i in ids:
            if i in self.cache:
                continue
            size=self.m["shards"][i]["count"]*self.row_bytes
            if size>spare:
                continue
            entry=self.load(i,demand=False)
            if entry is None:
                break
            self.cache[i]=entry
            self.bytes+=size
            spare-=size

    def prepare(self,ids,tile_pixels):
        wanted=set(ids)
        need=sum(self.m["shards"][i]["count"]*self.row_bytes for i in ids)
        require(need<=self.budget,"visible parameter budget")
        # Keep frame and temporary projection/SH work separate from parameter cache.
        # This is an estimate; gsplat tile-intersection buffers are scene dependent.
        misses=[i for i in ids if i not in self.cache]
        pending=sum(self.m["shards"][i]["count"]*self.row_bytes for i in misses)
        for i in list(self.cache):
            if self.bytes+pending<=self.budget:
                break
            if i not in wanted:
                self.bytes-=self.m["shards"][i]["count"]*self.row_bytes
                # Complete any outstanding transfer before freeing its entry.
                self.cache[i][1].synchronize()
                del self.cache[i]
        require(self.bytes+pending<=self.budget,"cache budget")
        for i in misses:
            entry=self.load(i)
            require(entry is not None,"demand upload unavailable")
            self.cache[i]=entry
            self.bytes+=self.m["shards"][i]["count"]*self.row_bytes
        for i in ids:
            self.cache.move_to_end(i)
        if not ids:
            return None
        # A single merged parameter set preserves global depth ordering.
        # Extra concatenation and raster workspace are outside cache bytes.
        # Account for merged tensors, SH concatenation, projection and tile
        # buffers. Cache residency is already reflected in CUDA free memory.
        temporary=need*3+sum(self.m["shards"][i]["count"] for i in ids)*128+tile_pixels*64
        require(gpu_available(temporary),"insufficient GPU render headroom")
        render_stream=torch.cuda.current_stream()
        for i in ids:
            tensors,event=self.cache[i]
            render_stream.wait_event(event)
            for tensor in tensors.values():
                tensor.record_stream(render_stream)
        # Keep cross-shard global compositing. Avoid concatenation for one shard.
        if len(ids)==1:
            return self.cache[ids[0]][0]
        return {k:torch.cat([self.cache[i][0][k] for i in ids],dim=0)
                for k in self.cache[ids[0]][0]}

    def close(self):
        self.uploads.close()
        self.cache.clear()
        self.bytes=0

@torch.no_grad()
def main(a):
    require(importlib.metadata.version("gsplat")=="1.5.3","API version")
    require(torch.cuda.is_available() and torch.cuda.device_count()==1,"assigned GPU")
    require(1<=a.max_frames<=10000 and a.tile_side in (256,512,1024),"session caps")
    require(1<=a.max_pixels<=4194304 and 1<=a.max_tiles<=64 and 1<=a.max_points<=500000,"frame caps")
    require(1<=a.max_shards<=4096 and 1<=a.cache_bytes<=8*1024**3,"cache caps")
    m,origin,scale,ncoeff=load_manifest(a.package,a.manifest_sha)
    cache=Residency(a.package,m,origin,scale,ncoeff,a.cache_bytes)
    try:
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
            params=cache.prepare(ids,min(w,a.tile_side)*min(h,a.tile_side))
            payload=bytes(w*h*4) if params is None else tiled(params,view,K,w,h,m["degree"],a.tile_side)
            del params
            frame(out,b"OVSF",seq,w,h,payload)
            cache.prefetch(prefetch)
    finally:
        cache.close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--package",type=Path,required=True)
    p.add_argument("--manifest-sha",required=True)
    for name in ("max-frames","tile-side","max-pixels","max-tiles","max-points","max-shards","cache-bytes"):
        p.add_argument("--"+name,type=int,required=True)
    main(p.parse_args())

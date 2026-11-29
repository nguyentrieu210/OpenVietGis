"""Experimental neural implicit surface from qualified signed-distance samples.
Offline pinned provider base must contain PyTorch, NumPy, scikit-image.
No conversion of unsigned cloud distance to signed distance. No claimed
survey accuracy. Sample format: little-endian float32 x,y,z,sdf in metres.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import stat
import numpy as np
import torch
from skimage.measure import marching_cubes

def main(a):
    if not 128<=a.samples<=2_000_000 or not 32<=a.grid<=128 or not 100<=a.steps<=10000 or not a.output.is_dir() or any(a.output.iterdir()):
        raise ValueError("limits/fresh output")
    st=a.input.lstat()
    if not stat.S_ISREG(st.st_mode) or st.st_size!=a.samples*16:
        raise ValueError("sample inventory")
    b=a.input.read_bytes()
    if len(b)!=a.samples*16 or hashlib.sha256(b).hexdigest()!=a.sha256:
        raise ValueError("sample digest")
    q=np.frombuffer(b,dtype="<f4").reshape(-1,4).copy()
    if not np.isfinite(q).all() or np.abs(q[:,:3]).max()>1e7:
        raise ValueError("sample values")
    lo=q[:,:3].min(0).astype(np.float64);hi=q[:,:3].max(0).astype(np.float64)
    origin=(lo+hi)/2;scale=float((hi-lo).max()/2)
    if not 1e-6<=scale<=1e5 or (hi-lo).min()<=scale*1e-5:
        raise ValueError("degenerate bounds")
    q[:,:3]=(q[:,:3]-origin)/scale;q[:,3]/=scale
    if not q[:,3].min()<0<q[:,3].max() or np.abs(q[:,3]).max()>10:
        raise ValueError("signed sample support")
    if a.device=="cuda" and (not torch.cuda.is_available() or torch.cuda.device_count()!=1):
        raise ValueError("exact assigned CUDA device required")
    torch.manual_seed(42)
    dev=torch.device(a.device);t=torch.tensor(q,device=dev)
    rng=np.random.default_rng(42);perm=rng.permutation(len(q));n=max(32,len(q)//10)
    train=torch.tensor(perm[n:],device=dev);hold=torch.tensor(perm[:n],device=dev)
    model=torch.nn.Sequential(torch.nn.Linear(3,64),torch.nn.Softplus(beta=10),
        torch.nn.Linear(64,64),torch.nn.Softplus(beta=10),torch.nn.Linear(64,64),
        torch.nn.Softplus(beta=10),torch.nn.Linear(64,1)).to(dev)
    opt=torch.optim.Adam(model.parameters(),lr=0.001)
    for _ in range(a.steps):
        ids=train[torch.randint(len(train),(min(4096,len(train)),),device=dev)]
        v=t[ids];pred=model(v[:,:3]).squeeze(-1)
        loss=torch.nn.functional.smooth_l1_loss(pred,v[:,3],beta=0.01)
        if not torch.isfinite(loss):raise ValueError("nonfinite training")
        opt.zero_grad();loss.backward();opt.step()
    with torch.no_grad():
        error=0.
        for ids in hold.split(4096):
            v=t[ids];error+=float((model(v[:,:3]).squeeze(-1)-v[:,3]).abs().sum().cpu())
        mae=error/len(hold)*scale
        if not np.isfinite(mae) or mae>a.max_mae_m:raise ValueError("held-out signed distance gate failed")
        axis=np.linspace(-1,1,a.grid,dtype=np.float32)
        vol=np.empty(a.grid**3,dtype=np.float32)
        for start in range(0,len(vol),65536):
            ids=np.arange(start,min(start+65536,len(vol)))
            xyz=np.stack((axis[ids//(a.grid*a.grid)],axis[(ids//a.grid)%a.grid],axis[ids%a.grid]),axis=1)
            vol[start:start+len(ids)]=model(torch.from_numpy(xyz).to(dev)).squeeze(-1).cpu().numpy()
    if not np.isfinite(vol).all() or not vol.min()<0<vol.max():raise ValueError("no zero surface")
    verts,faces,_,_=marching_cubes(vol.reshape((a.grid,)*3),level=0.,spacing=(2/(a.grid-1),)*3,allow_degenerate=False)
    if len(verts)>2_000_000 or len(faces)>4_000_000:raise ValueError("mesh budget")
    # Keep float32 positions local to avoid losing metric precision at UTM offsets.
    verts=((verts-1)*scale).astype("<f4")
    pending=a.output/"surface.pending"
    with pending.open("xb") as f:
        f.write(("ply\nformat binary_little_endian 1.0\nelement vertex %d\nproperty float x\nproperty float y\nproperty float z\nelement face %d\nproperty list uchar int vertex_indices\nend_header\n"%(len(verts),len(faces))).encode())
        f.write(verts.tobytes())
        rows=np.empty(len(faces),dtype=[("n","u1"),("idx","<i4",(3,))]);rows["n"]=3;rows["idx"]=faces
        f.write(rows.tobytes());f.flush();os.fsync(f.fileno())
    os.link(pending,a.output/"surface.ply");pending.unlink()
    with (a.output/"metrics.json").open("x",encoding="utf-8") as f:
        json.dump({"schema":1,"source_sha256":a.sha256,"origin":origin.tolist(),"units":"m","holdout_sdf_mae_m":mae,"vertices":len(verts),"faces":len(faces),"qualification":"candidate; holdout samples are not independent survey checkpoints"},f)

if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("--input",type=Path,required=True);p.add_argument("--output",type=Path,required=True)
    p.add_argument("--sha256",required=True);p.add_argument("--samples",type=int,required=True)
    p.add_argument("--grid",type=int,default=96);p.add_argument("--steps",type=int,default=2000)
    p.add_argument("--device",choices=["cpu","cuda"],default="cpu");p.add_argument("--max-mae-m",type=float,required=True)
    a=p.parse_args()
    if not np.isfinite(a.max_mae_m) or a.max_mae_m<=0:raise ValueError("explicit error gate required")
    main(a)

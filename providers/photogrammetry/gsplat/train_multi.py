"""Local multi-GPU fixed-count training candidate (2–8 NVIDIA GPUs).
Replicated Gaussian parameters, per-rank camera sampling and synchronous NCCL
gradient averaging. No model sharding or adaptive topology across ranks.
"""
import argparse
from datetime import timedelta
from pathlib import Path
import tempfile
import torch
import torch.distributed as dist
import torch.multiprocessing as mp
from train import train,require

def worker(rank,args,uri):
    torch.cuda.set_device(rank)
    # FileStore avoids a network listener for rendezvous; NCCL may still need
    # local IPC/socket support. Dedicated host qualification is mandatory.
    dist.init_process_group(backend="nccl",init_method=uri,rank=rank,
                            world_size=args.gpus,timeout=timedelta(seconds=120))
    try:
        train(args,rank,args.gpus)
    finally:
        dist.destroy_process_group()

def main(args):
    require(2<=args.gpus<=8 and torch.cuda.is_available() and torch.cuda.device_count()==args.gpus,
            "exact qualified GPU allocation")
    require(args.output.parent.is_dir() and not args.output.exists(),"fresh output")
    with tempfile.TemporaryDirectory(prefix="ovg-nccl-",dir=args.output.parent) as directory:
        rendezvous=(Path(directory)/"store").resolve().as_uri()
        mp.spawn(worker,args=(args,rendezvous),nprocs=args.gpus,join=True)

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--dataset",type=Path,required=True)
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--iterations",type=int,required=True)
    p.add_argument("--max-gaussians",type=int,required=True)
    p.add_argument("--sh-degree",type=int,required=True)
    p.add_argument("--gpus",type=int,required=True)
    main(p.parse_args())

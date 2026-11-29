"""Bounded one-request/one-response mutual TLS batch transport.
A local trusted handler reads the request file via stdin and writes response
bytes to stdout; request contents never become process arguments. Transport
does not qualify or dispatch dense jobs. Use a separate sandboxed handler.
"""
import argparse
import hashlib
import os
from pathlib import Path
import socket
import ssl
import struct
import subprocess
import tempfile
import time

HEADER=struct.Struct("!4sQ32s")
CHUNK=65536

def context(a, server):
    ctx=ssl.create_default_context(ssl.Purpose.CLIENT_AUTH if server else ssl.Purpose.SERVER_AUTH,cafile=str(a.ca))
    ctx.minimum_version=ssl.TLSVersion.TLSv1_3
    ctx.verify_mode=ssl.CERT_REQUIRED
    ctx.load_cert_chain(str(a.cert),str(a.key))
    return ctx

def verify(sock, expected):
    if len(expected)!=64 or hashlib.sha256(sock.getpeercert(binary_form=True)).hexdigest()!=expected:
        raise ValueError("peer certificate pin mismatch")

def timeout(sock,deadline):
    remaining=deadline-time.monotonic()
    if remaining<=0:raise TimeoutError("transport deadline")
    sock.settimeout(min(remaining,30))

def exact(sock,n,deadline):
    b=bytearray()
    while len(b)<n:
        timeout(sock,deadline);q=sock.recv(n-len(b))
        if not q:raise EOFError("truncated frame")
        b.extend(q)
    return bytes(b)

def send(sock,source,magic,limit,deadline):
    source.seek(0,2);n=source.tell();source.seek(0)
    if not 0<n<=limit:raise ValueError("payload limit")
    h=hashlib.sha256()
    while b:=source.read(CHUNK):h.update(b)
    source.seek(0);timeout(sock,deadline);sock.sendall(HEADER.pack(magic,n,h.digest()))
    remaining=n
    while remaining:
        b=source.read(min(CHUNK,remaining))
        if not b:raise EOFError("input changed")
        timeout(sock,deadline);sock.sendall(b);remaining-=len(b)

def receive(sock,dest,magic,limit,deadline):
    kind,n,expected=HEADER.unpack(exact(sock,HEADER.size,deadline))
    if kind!=magic or not 0<n<=limit:raise ValueError("invalid frame")
    h=hashlib.sha256()
    while n:
        b=exact(sock,min(CHUNK,n),deadline);h.update(b);dest.write(b);n-=len(b)
    if h.digest()!=expected:raise ValueError("payload digest mismatch")
    dest.flush();dest.seek(0)

def main(a):
    if not 1<=a.timeout<=43200 or not 1<=a.limit<=16*1024**3:raise ValueError("limits")
    if a.mode=="server":
        if not a.handler or not Path(a.handler).is_absolute() or not Path(a.handler).is_file() or not a.scratch or not a.scratch.is_dir():
            raise ValueError("trusted local handler and quota-backed scratch required")
        ctx=context(a,True)
        with socket.create_server((a.host,a.port),backlog=1) as listener:
            listener.settimeout(min(a.timeout,300))
            raw,_=listener.accept()
            with raw:
                raw.settimeout(30)
                with ctx.wrap_socket(raw,server_side=True) as sock:
                    verify(sock,a.peer_sha256);deadline=time.monotonic()+a.timeout
                    with tempfile.TemporaryFile(dir=a.scratch) as req,tempfile.TemporaryFile(dir=a.scratch) as reply:
                        receive(sock,req,b"OVRQ",a.limit,deadline)
                        # Trusted external handler requires quota and OS sandbox;
                        # this timeout does not contain a malicious subprocess tree.
                        subprocess.run([a.handler],stdin=req,stdout=reply,stderr=subprocess.DEVNULL,
                            env={"PATH":"/usr/bin:/bin","LC_ALL":"C"},cwd=a.scratch,
                            timeout=max(0.01,deadline-time.monotonic()),check=True)
                        send(sock,reply,b"OVRS",a.limit,deadline)
    else:
        if not a.input or not a.output or a.output.exists():raise ValueError("fresh output required")
        ctx=context(a,False)
        with socket.create_connection((a.host,a.port),timeout=30) as raw:
            with ctx.wrap_socket(raw,server_hostname=a.host) as sock:
                verify(sock,a.peer_sha256);deadline=time.monotonic()+a.timeout
                with a.input.open("rb") as src,tempfile.NamedTemporaryFile(dir=a.output.parent,delete=False) as dest:
                    tmp=Path(dest.name)
                    try:
                        send(sock,src,b"OVRQ",a.limit,deadline);receive(sock,dest,b"OVRS",a.limit,deadline)
                        os.fsync(dest.fileno());dest.close();os.link(tmp,a.output)
                    finally:
                        dest.close();tmp.unlink(missing_ok=True)

if __name__=="__main__":
    p=argparse.ArgumentParser();p.add_argument("mode",choices=["server","client"])
    p.add_argument("--host",required=True);p.add_argument("--port",type=int,required=True)
    for name in ("ca","cert","key"):p.add_argument("--"+name,type=Path,required=True)
    p.add_argument("--peer-sha256",required=True);p.add_argument("--handler")
    p.add_argument("--scratch",type=Path);p.add_argument("--input",type=Path);p.add_argument("--output",type=Path)
    p.add_argument("--timeout",type=int,default=60);p.add_argument("--limit",type=int,default=1024**3)
    main(p.parse_args())

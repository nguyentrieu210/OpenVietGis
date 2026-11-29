"""Generate minimal Tauri development icons from the candidate map mark.
Pure standard library, deterministic, no external downloads. Release packaging
continues to use tauri icon with candidate-icon.svg for its full icon set.
"""
from pathlib import Path
import math
import struct
import zlib

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "apps/desktop/src-tauri/icons"

def png(size):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xffffffff)
    def segment(x, y, a, b):
        ax, ay = a
        bx, by = b
        dx, dy = bx - ax, by - ay
        t = min(1, max(0, ((x-ax)*dx+(y-ay)*dy)/(dx*dx+dy*dy)))
        return math.hypot(x-ax-t*dx, y-ay-t*dy)
    pts = [(88,142),(200,102),(312,142),(424,102),(424,370),(312,410),(200,370),(88,410),(88,142)]
    lines = list(zip(pts, pts[1:]))
    rows = []
    for j in range(size):
        row = bytearray([0])
        for i in range(size):
            x,y=(i+.5)*512/size,(j+.5)*512/size
            edge=math.hypot(max(0,abs(x-256)-160),max(0,abs(y-256)-160))
            color=(22,78,99,255) if edge<=96 else (0,0,0,0)
            if color[3]:
                if any(segment(x,y,a,b)<=9 for a,b in lines) or segment(x,y,(200,102),(200,370))<=7 or segment(x,y,(312,142),(312,410))<=7:
                    color=(255,255,255,255)
                r=math.hypot(x-256,y-256)
                if r<=48: color=(255,255,255,255)
                if r<=36: color=(34,197,94,255)
            row.extend(color)
        rows.append(row)
    return b"\x89PNG\r\n\x1a\n"+chunk(b"IHDR",struct.pack(">IIBBBBB",size,size,8,6,0,0,0))+chunk(b"IDAT",zlib.compress(b"".join(rows),9))+chunk(b"IEND",b"")

def main():
    OUT.mkdir(parents=True,exist_ok=True)
    data=png(128)
    (OUT/"icon.png").write_bytes(data)
    # ICO embeds an RGBA PNG, used by Tauri's Windows context macro.
    (OUT/"icon.ico").write_bytes(struct.pack("<HHHBBBBHHII",0,1,1,128,128,0,0,1,32,len(data),22)+data)
    spike_icons = ROOT / "infra/desktop/wave0/tauri-spike/icons"
    spike_icons.mkdir(parents=True, exist_ok=True)
    (spike_icons / "icon.png").write_bytes(data)
    (spike_icons / "icon.ico").write_bytes((OUT / "icon.ico").read_bytes())
    print("Generated deterministic Tauri development PNG and ICO")

if __name__ == "__main__":
    main()

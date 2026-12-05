import {describe,it,expect} from "vitest";
import {decodePointChunk,pointWindow,streamPointWindow,cameraRegion,decodeSpatialPoints,readCameraPoints} from "./pointStream";
function data(n:number){const b=new ArrayBuffer(n*24),d=new DataView(b);for(let i=0;i<n;i++){d.setFloat64(i*24,106,true);d.setFloat64(i*24+8,11,true);d.setFloat64(i*24+16,42,true)}return b}
describe("bounded local scene windows",()=>{
 it("tail and caps",()=>{expect(pointWindow(4097,1,16)).toEqual([1,2]);expect(()=>pointWindow(4097,3,1)).toThrow();expect(()=>pointWindow(4097,0,17)).toThrow();expect(()=>decodePointChunk(data(2),1)).toThrow()});
 it("reads sequentially, validates final count, publishes first and last",async()=>{const batches:number[]=[];const reads:number[]=[];const n=await streamPointWindow(4097,0,16,new AbortController().signal,async i=>{reads.push(i);return data(i===2?1:2048)},p=>{batches.push(p.length)});expect(reads).toEqual([0,1,2]);expect(batches).toEqual([2048,4097]);expect(n).toBe(4097)});
 it("aborts before reading later chunks",async()=>{const c=new AbortController();let n=0;await expect(streamPointWindow(10000,0,4,c.signal,async()=>{n++;return data(2048)},()=>c.abort())).rejects.toThrow();expect(n).toBe(1)});
 it("rejects nonfinite coordinates",()=>{const b=data(1);new DataView(b).setFloat64(0,NaN,true);expect(()=>decodePointChunk(b,1)).toThrow()});
});

describe("COPC camera region",()=>{
 it("clamps bounds, quantizes and derives level",()=>{const a=cameraRegion({longitude:179.999,latitude:84.99,zoom:8});expect(a.bounds[3]).toBe(180);expect(a.bounds[4]).toBe(85);expect(a.bounds[3]-a.bounds[0]).toBeLessThanOrEqual(4);expect(cameraRegion({longitude:106,latitude:11,zoom:17}).level).toBe(10);expect(()=>cameraRegion({longitude:0,latitude:91,zoom:12})).toThrow()});
 it("validates binary counts including empty",()=>{expect(decodeSpatialPoints(new ArrayBuffer(0))).toEqual([]);expect(decodeSpatialPoints(data(2))).toHaveLength(2);expect(()=>decodeSpatialPoints(new ArrayBuffer(25))).toThrow();expect(()=>decodeSpatialPoints(data(2049))).toThrow()});
 it("coarsens density only",async()=>{const r=cameraRegion({longitude:106,latitude:11,zoom:9});const levels:number[]=[];const out=await readCameraPoints(r,new AbortController().signal,async(_,l)=>{levels.push(l);if(l>0)throw Error("POINT_DENSITY_LIMIT");return data(1)});expect(levels).toEqual([2,1,0]);expect(out.level).toBe(0);await expect(readCameraPoints(r,new AbortController().signal,async()=>{throw Error("INVALID_COPC")})).rejects.toThrow("INVALID_COPC")});
 it("never publishes an aborted query",async()=>{const c=new AbortController();await expect(readCameraPoints(cameraRegion({longitude:106,latitude:11,zoom:15}),c.signal,async()=>{c.abort();return data(1)})).rejects.toThrow()});
});

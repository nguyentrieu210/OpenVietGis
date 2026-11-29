import {describe,it,expect} from "vitest";
import {decodePointChunk,pointWindow,streamPointWindow} from "./pointStream";
function data(n:number){const b=new ArrayBuffer(n*24),d=new DataView(b);for(let i=0;i<n;i++){d.setFloat64(i*24,106,true);d.setFloat64(i*24+8,11,true);d.setFloat64(i*24+16,42,true)}return b}
describe("bounded local scene windows",()=>{
 it("tail and caps",()=>{expect(pointWindow(4097,1,16)).toEqual([1,2]);expect(()=>pointWindow(4097,3,1)).toThrow();expect(()=>pointWindow(4097,0,17)).toThrow();expect(()=>decodePointChunk(data(2),1)).toThrow()});
 it("reads sequentially, validates final count, publishes first and last",async()=>{const batches:number[]=[];const reads:number[]=[];const n=await streamPointWindow(4097,0,16,new AbortController().signal,async i=>{reads.push(i);return data(i===2?1:2048)},p=>{batches.push(p.length)});expect(reads).toEqual([0,1,2]);expect(batches).toEqual([2048,4097]);expect(n).toBe(4097)});
 it("aborts before reading later chunks",async()=>{const c=new AbortController();let n=0;await expect(streamPointWindow(10000,0,4,c.signal,async()=>{n++;return data(2048)},()=>c.abort())).rejects.toThrow();expect(n).toBe(1)});
 it("rejects nonfinite coordinates",()=>{const b=data(1);new DataView(b).setFloat64(0,NaN,true);expect(()=>decodePointChunk(b,1)).toThrow()});
});

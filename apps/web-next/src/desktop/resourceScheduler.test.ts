import {describe,it,expect,vi} from "vitest";
import {RenderScheduler,parseTile} from "./resourceScheduler";
const signal=()=>new AbortController();
const tick=()=>new Promise(r=>setTimeout(r,0));
describe("revision-scoped rendering",()=>{
 it("deduplicates and isolates cancellation and consumer buffers",async()=>{
  const s=new RenderScheduler(8,1,4,4);s.activate("a");
  let finish!:(b:ArrayBuffer)=>void;const load=vi.fn(()=>new Promise<ArrayBuffer>(r=>finish=r));
  const a=signal(),b=signal();const p=s.read("a","tile",a.signal,load),q=s.read("a","tile",b.signal,load);
  const rejected=expect(p).rejects.toMatchObject({name:"AbortError"});a.abort();await rejected;await tick();expect(load).toHaveBeenCalledTimes(1);
  finish(Uint8Array.of(5,6).buffer);const bytes=await q;new Uint8Array(bytes)[0]=99;await tick();
  expect(new Uint8Array(await s.read("a","tile",signal().signal,load))[0]).toBe(5);
 });
 it("invalidates pending, active and cached data without stale publication",async()=>{
  const s=new RenderScheduler(8,1,2,4);s.activate("a");
  let finish!:(b:ArrayBuffer)=>void;const a=s.read("a","x",signal().signal,()=>new Promise(r=>finish=r));
  const b=s.read("a","y",signal().signal,async()=>new ArrayBuffer(1));await tick();
  const checks=[expect(a).rejects.toMatchObject({name:"AbortError"}),expect(b).rejects.toMatchObject({name:"AbortError"})];s.activate("b");finish(new ArrayBuffer(3));await Promise.all(checks);await tick();expect(s.stats().bytes).toBe(0);
  await expect(s.read("a","x",signal().signal,async()=>new ArrayBuffer(1))).rejects.toMatchObject({name:"AbortError"});
 });
 it("enforces LRU byte budget and response limit",async()=>{
  const s=new RenderScheduler(5,1,2,4);s.activate("a");const l=vi.fn(async()=>new ArrayBuffer(3));
  await s.read("a","1",signal().signal,l);await s.read("a","2",signal().signal,l);expect(s.stats().bytes).toBe(3);
  await s.read("a","1",signal().signal,l);expect(l).toHaveBeenCalledTimes(3);
  await expect(s.read("a","3",signal().signal,async()=>new ArrayBuffer(5))).rejects.toThrow("RESOURCE_LIMIT");
 });
 it("bounds active work and queue capacity",async()=>{
  const s=new RenderScheduler(16,2,3,4);s.activate("a");const finish:Array<(b:ArrayBuffer)=>void>=[];
  const load=()=>new Promise<ArrayBuffer>(r=>finish.push(r));
  const a=s.read("a","1",signal().signal,load),b=s.read("a","2",signal().signal,load),c=s.read("a","3",signal().signal,load);
  await expect(s.read("a","4",signal().signal,load)).rejects.toThrow("RESOURCE_BUSY");await tick();
  expect(s.stats()).toMatchObject({active:2,pending:1});finish[0]!(new ArrayBuffer(1));await a;await tick();expect(finish.length).toBe(3);
  finish[1]!(new ArrayBuffer(1));finish[2]!(new ArrayBuffer(1));await Promise.all([b,c]);
 });
 it("dispatches higher priority first and bounds deduplicated subscribers",async()=>{
  const s=new RenderScheduler(64,1,32,4);s.activate("a");let release!:(b:ArrayBuffer)=>void;
  const a=s.read("a","active",signal().signal,()=>new Promise(r=>release=r));
  const order:string[]=[];const low=s.read("a","low",signal().signal,async()=>{order.push("low");return new ArrayBuffer(1)},0);
  const high=s.read("a","high",signal().signal,async()=>{order.push("high");return new ArrayBuffer(1)},3);
  await tick();release(new ArrayBuffer(1));await Promise.all([a,low,high]);expect(order).toEqual(["high","low"]);
  let done!:(b:ArrayBuffer)=>void;const requests=Array.from({length:16},()=>s.read("a","shared",signal().signal,()=>new Promise(r=>done=r)));
  await expect(s.read("a","shared",signal().signal,async()=>new ArrayBuffer(1))).rejects.toThrow("RESOURCE_BUSY");await tick();done(new ArrayBuffer(1));await Promise.all(requests);
  expect(s.stats().completed).toBe(4);
 });
 it("bounds zero-byte tile cache entry count",async()=>{
  const s=new RenderScheduler(16,1,4,4);s.activate("a");
  for(let i=0;i<2055;i++)await s.read("a",String(i),signal().signal,async()=>new ArrayBuffer(0));
  expect(s.stats().entries).toBe(2048);
 });
 it("reports a reproducible cold/warm scheduler microbenchmark",async()=>{
  const s=new RenderScheduler(64*1024*1024,4,64);s.activate("fixture");
  const sizes=Array.from({length:40},(_,i)=>65536+i*1024),load=vi.fn(async(n:number)=>new ArrayBuffer(sizes[n]!));
  const cold:number[]=[],warm:number[]=[];
  for(const [mode,times] of [["cold",cold],["warm",warm]] as const){
   for(let i=0;i<sizes.length;i++){const start=performance.now();await s.read("fixture",String(i),signal().signal,()=>load(i));times.push(performance.now()-start)}
   expect(times.length).toBe(40);
   const sorted=[...times].sort((a,b)=>a-b),pct=(p:number)=>sorted[Math.ceil(p*sorted.length)-1]!.toFixed(3);
   console.log("scheduler synthetic "+mode+" ms p50="+pct(.5)+" p95="+pct(.95)+" p99="+pct(.99));
  }
  expect(load).toHaveBeenCalledTimes(40);expect(s.stats().hits).toBe(40);expect(s.stats().bytes).toBe(sizes.reduce((a,b)=>a+b,0));
  console.log("scheduler synthetic bytes="+s.stats().bytes+" entries="+s.stats().entries);
 });
 it("parses only canonical UUID/revision/XYZ paths",()=>{
  const id="12345678-1234-1234-1234-123456789abc",base="ovgwork://v1/"+id+"/revisions/7/vector/"+id;
  expect(parseTile(base+"/3/2/1.mvt")).toMatchObject({revision:"7",z:3,x:2,y:1,format:"mvt"});
  expect(parseTile(base+"/3/2/1.mlt")).toMatchObject({revision:"7",z:3,x:2,y:1,format:"mlt"});
  expect(()=>parseTile(base.replace("/vector/","/raster/")+"/3/2/1.mlt")).toThrow("INVALID_TILE_URI");
  for(const suffix of ["/3/8/1.mvt","/23/0/0.mvt","/03/2/1.mvt","/3/2/1.png","/3/2/1.mvt?x=1","/3/%32/1.mvt"])expect(()=>parseTile(base+suffix)).toThrow("INVALID_TILE_URI");
 });
});

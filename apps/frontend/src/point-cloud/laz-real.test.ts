import {describe,it,expect} from "vitest";
import {readFileSync} from "node:fs";
import {createLazPerf} from "laz-perf";
import {decodeLazWith,decodeLazChunkWith,lazHeader,type LazModule} from "./laz-decoder";
import {readRemoteCopc} from "./remote-copc";
const fixtureRaw=(name:string)=>{const b=readFileSync(new URL("../fixtures/point-cloud/"+name,import.meta.url));return new Uint8Array(b).buffer};
const fixture=(name:string)=>{const copy=fixtureRaw(name);/* Upstream legacy count mirrors LAS 1.4 extended count for PDRF 7; normalize fixture only, not the strict reader. */const d=new DataView(copy);if(d.getUint8(25)===4&&(d.getUint8(104)&63)>=6&&BigInt(d.getUint32(107,true))===d.getBigUint64(247,true))d.setUint32(107,0,true);return copy};
const module=async()=>await (createLazPerf as unknown as ()=>Promise<LazModule>)();
describe("real LAZ and COPC fixtures",()=>{
 it("accepts consistent LAS 1.4 legacy counts and rejects conflicting counts",()=>{
  const bytes=fixtureRaw("ellipsoid-1.4.laz"),view=new DataView(bytes);
  expect(lazHeader(bytes).count).toBe(100000);
  view.setUint32(107,99999,true);
  expect(()=>lazHeader(bytes)).toThrow("Invalid LAZ count");
 });
 it("decodes lossless LAZ 1.4 and COPC using the locked native WASM codec",async()=>{
  const mod=await module();
  for(const name of ["ellipsoid-1.4.laz","ellipsoid.copc.laz"]){
   const bytes=fixture(name),header=lazHeader(bytes),cloud=decodeLazWith(bytes,3857,mod);
   expect(cloud.count).toBe(header.count);expect(cloud.count).toBeGreaterThan(0);
   expect(cloud.points.length).toBeGreaterThan(0);expect(cloud.points.every(p=>Number.isFinite(p.longitude)&&Number.isFinite(p.latitude)&&Number.isFinite(p.height))).toBe(true);
  }
 },30000);
 it("decodes only root chunk and then entire real COPC through exact ranges",async()=>{
  const bytes=fixture("ellipsoid.copc.laz"),mod=await module(),ranges:string[]=[];
  const fetcher:typeof fetch=async(_,init)=>{const range=new Headers(init?.headers).get("Range")!;ranges.push(range);const [a,b]=range.replace("bytes=","").split("-").map(Number);return new Response(bytes.slice(a,b!+1),{status:206,headers:{"Content-Range":"bytes "+a+"-"+b+"/"+bytes.byteLength,ETag:'"synthetic-fixture"'}})};
  const decode=async(b:ArrayBuffer,count:number,format:number,length:number)=>decodeLazChunkWith(b,count,format,length,mod);
  const root=await readRemoteCopc("https://data.example.org/ellipsoid.copc.laz",3857,0,new AbortController().signal,fetcher,decode);
  expect(root.datasetCount).toBe(100000);expect(root.count).toBe(66272);expect(root.complete).toBe(false);expect(root.nodeCount).toBe(1);
  expect(ranges).toContain("bytes=1432-359919");expect(ranges).not.toContain("bytes=359920-459452");
  const full=await readRemoteCopc("https://data.example.org/ellipsoid.copc.laz",3857,1,new AbortController().signal,fetcher,decode);
  expect(full.count).toBe(100000);expect(full.complete).toBe(true);expect(full.nodeCount).toBe(5);
  const local=decodeLazWith(bytes,3857,mod);
  expect(full.bounds).toEqual(local.bounds);
 },30000);
 it("returns a partial preview when metadata leaves fewer requests than chunks",async()=>{
  const prefix=fixture("ellipsoid.copc.laz"),offset=new DataView(prefix).getUint32(96,true);
  const nodes=128,evlrs=64,evlr=offset+nodes,firstPage=evlr+60*evlrs,pageStride=96;
  const bytes=new ArrayBuffer(firstPage+nodes*pageStride),view=new DataView(bytes);
  new Uint8Array(bytes).set(new Uint8Array(prefix,0,offset));
  view.setBigUint64(235,BigInt(evlr),true);
  view.setUint32(243,evlrs,true);
  view.setBigUint64(247,BigInt(nodes),true);
  view.setBigUint64(469,BigInt(firstPage),true);
  view.setBigUint64(477,BigInt(pageStride),true);
  const hierarchyEvlr=firstPage-60;
  new Uint8Array(bytes,hierarchyEvlr+2,4).set(new TextEncoder().encode("copc"));
  view.setUint16(hierarchyEvlr+18,1000,true);
  view.setBigUint64(hierarchyEvlr+20,BigInt(nodes*pageStride),true);

  // Two children per octree page. Each page owns one chunk and child page references.
  const children=(node:number)=>[2*node+1,2*node+2].filter(child=>child<nodes);
  const writeEntry=(at:number,node:number,start:number,length:number,count:number)=>{
   const depth=Math.floor(Math.log2(node+1));
   view.setInt32(at,depth,true);
   view.setInt32(at+4,node+1-2**depth,true);
   view.setBigUint64(at+16,BigInt(start),true);
   view.setInt32(at+24,length,true);
   view.setInt32(at+28,count,true);
  };
  for(let node=0;node<nodes;node++){
   const page=firstPage+node*pageStride;
   writeEntry(page,node,offset+node,1,1);
   children(node).forEach((child,i)=>writeEntry(page+32*(i+1),child,firstPage+child*pageStride,32*(1+children(child).length),-1));
  }

  let requests=0;
  const fetcher:typeof fetch=async(_,init)=>{
   const [start,end]=new Headers(init?.headers).get("Range")!.slice(6).split("-").map(Number) as [number,number];
   requests++;
   return new Response(bytes.slice(start,end+1),{status:206,headers:{"Content-Range":`bytes ${start}-${end}/${bytes.byteLength}`,ETag:'"copc-request-budget"'}});
  };
  const decode=async(_chunk:ArrayBuffer,count:number,_format:number,length:number)=>new ArrayBuffer(count*length);
  const result=await readRemoteCopc("https://data.example.org/budget.copc.laz",3857,7,new AbortController().signal,fetcher,decode);
  expect(requests).toBe(320);
  expect(result).toMatchObject({datasetCount:nodes,nodeCount:126,count:126,complete:false});
 });
});

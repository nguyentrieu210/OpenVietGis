import {describe,it,expect,vi} from "vitest";
import {copcMetadata,copcRequestRegion,decodeCopcFrame,CopcSceneSession} from "./copcScene";
import type {CopcSceneMetadata,CopcSceneRequest,UnifiedAsset} from "../platform/desktop";
const meta:CopcSceneMetadata={version:1,center:[105,10],zoom:18,has_rgb:true,source_epsg:32648,max_points:16384};
const asset={id:"cloud",kind:"copc",count:262145,epsg:32648,metadata:{copc_scene:meta}} as unknown as UnifiedAsset;
function frame(points:number[][],rgb=true,flags=0){
 const b=new ArrayBuffer(56+36*points.length),d=new DataView(b);
 d.setUint32(0,0x4f564743,false);d.setUint16(4,2,true);d.setUint16(6,56,true);
 d.setUint32(8,(rgb?2:0)|flags,true);d.setUint32(12,points.length,true);d.setUint32(16,4,true);
 d.setUint32(20,points.length?1:0,true);d.setUint32(24,points.length,true);d.setUint32(28,points.length,true);
 points.forEach((p,i)=>{const o=56+i*36;for(let k=0;k<3;k++){d.setFloat64(o+8*k,p[k]!,true);d.setUint16(o+24+2*k,p[3+k]!,true)}d.setUint16(o+30,p[6]??0,true);d.setUint8(o+32,p[7]??0);d.setUint8(o+33,p[8]??0)});
 return b;
}
describe("SPEC081 native COPC view",()=>{
 it("validates metadata, exact binary packet, RGB16, empty and malformed frames",()=>{
  expect(copcMetadata(asset)).toEqual(meta);
  expect(copcMetadata({...asset,epsg:32649})).toBeNull();
  const a=frame([[105,10,120,65535,257,0,300,6,1]],true,1);
  expect(decodeCopcFrame(a,true)).toMatchObject({limited:true,level:4,points:[{longitude:105,latitude:10,height:120,intensity:300,classification:6,returnNumber:1,rgb:[65535,257,0]}]});
  expect(decodeCopcFrame(frame([]),true).points).toEqual([]);
  expect(()=>decodeCopcFrame(a,false)).toThrow();
  expect(()=>decodeCopcFrame(a.slice(0,-1),true)).toThrow();
  expect(()=>decodeCopcFrame(frame([[NaN,10,0,0,0,0]]),true)).toThrow();
  expect(()=>decodeCopcFrame(frame([[105,10,0,1,0,0]],false),false)).toThrow();
  new DataView(a).setBigUint64(48,9n*1024n*1024n,true);
  expect(()=>decodeCopcFrame(a,true)).toThrow();
 });
 it("quantizes viewport size and rejects invalid values",()=>{
  const c={longitude:105,latitude:10,zoom:18};
  expect(copcRequestRegion(c,{width:1000,height:750}).requestKey).toEqual(copcRequestRegion(c,{width:1001,height:751}).requestKey);
  expect(()=>copcRequestRegion(c,{width:0,height:750})).toThrow();
 });
 it("cancels older camera work, rejects out-of-view points, applies empty frames, releases once",async()=>{
  const pending:Array<{request:CopcSceneRequest;signal:AbortSignal;resolve:(b:ArrayBuffer)=>void}>=[];
  const read=vi.fn((request:CopcSceneRequest,signal:AbortSignal)=>request.kind==="release"?Promise.resolve(new ArrayBuffer(0)):new Promise<ArrayBuffer>(resolve=>pending.push({request,signal,resolve})));
  const apply=vi.fn(),status=vi.fn(),s=new CopcSceneSession(meta,read,apply,status,()=>"fixture");
  const size={width:1024,height:768},a={longitude:105,latitude:10,zoom:18},b={longitude:106,latitude:11,zoom:18};
  const first=s.update(a,size),second=s.update(b,size);
  expect(pending[0]!.signal.aborted).toBe(true);
  pending[1]!.resolve(frame([[106,11,120,65535,0,0]]));await second;
  pending[0]!.resolve(frame([[105,10,120,0,65535,0]]));await first;
  expect(apply).toHaveBeenCalledTimes(1);
  expect(apply.mock.calls[0]![0].points[0].longitude).toBe(106);
  await s.update(b,size);expect(pending).toHaveLength(2);
  const third=s.update(a,size);pending[2]!.resolve(frame([[106,11,120,1,2,3]]));await third;
  expect(apply).toHaveBeenCalledTimes(1);expect(status).toHaveBeenLastCalledWith(expect.stringContaining("COPC_POINT_OUTSIDE_VIEW"));
  const fourth=s.update(a,size);pending[3]!.resolve(frame([]));await fourth;
  expect(apply.mock.calls[1]![0].points).toEqual([]);
  const fifth=s.update(b,size);s.dispose();s.dispose();
  expect(pending[4]!.signal.aborted).toBe(true);pending[4]!.resolve(frame([]));await fifth;
  expect(apply).toHaveBeenCalledTimes(2);
  expect(read.mock.calls.filter(([r])=>r.kind==="release")).toHaveLength(1);
 });
});

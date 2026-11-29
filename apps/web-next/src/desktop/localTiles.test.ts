import {describe,it,expect} from "vitest";
import {localManifest,selectLocalTiles,loadLocalTiles,type LocalManifest} from "./localTiles";
function triangle(){
 const json=new TextEncoder().encode(JSON.stringify({asset:{version:"2.0"},buffers:[{byteLength:36}],bufferViews:[{buffer:0,byteLength:36}],accessors:[{bufferView:0,componentType:5126,count:3,type:"VEC3"}],meshes:[{primitives:[{attributes:{POSITION:0}}]}],nodes:[{mesh:0}],scenes:[{nodes:[0]}],scene:0}));
 const n=Math.ceil(json.length/4)*4,b=new ArrayBuffer(28+n+36),d=new DataView(b),a=new Uint8Array(b);d.setUint32(0,0x46546c67,true);d.setUint32(4,2,true);d.setUint32(8,b.byteLength,true);d.setUint32(12,n,true);d.setUint32(16,0x4e4f534a,true);a.fill(32,20,20+n);a.set(json,20);d.setUint32(20+n,36,true);d.setUint32(24+n,0x004e4942,true);[0,0,0,1,0,0,0,1,0].forEach((v,i)=>d.setFloat32(28+n+i*4,v,true));return b;
}
function fixture():LocalManifest{
 const bytes=triangle().byteLength;
 return {anchor:[106,11,20],tiles:[{id:0,region:[105.99,10.99,106.01,11.01,0,100],error:100,offset:[0,0,0],bytes,children:[1,2]},{id:1,region:[105.99,10.99,106,11.01,0,100],error:0,offset:[2,3,4],bytes,children:[]},{id:2,region:[106,10.99,106.01,11.01,0,100],error:0,offset:[0,0,0],bytes,children:[]}]};
}
describe("bounded local 3D Tiles",()=>{
 it("chooses coarse or complete replacement cut and culls distant root",()=>{const m=localManifest(fixture());expect(selectLocalTiles(m,{longitude:106,latitude:11,zoom:5})).toEqual([0]);expect(selectLocalTiles(m,{longitude:106,latitude:11,zoom:20})).toEqual([1,2]);expect(selectLocalTiles(m,{longitude:100,latitude:11,zoom:20})).toEqual([])});
 it("retains parent when refinement exceeds byte budget",()=>{const m=fixture();m.tiles[0]!.children=[1,2,3,4,5];for(let i=3;i<=5;i++)m.tiles.push({...m.tiles[2]!,id:i});for(const t of m.tiles.slice(1))t.bytes=4*1024*1024;expect(selectLocalTiles(localManifest(m),{longitude:106,latitude:11,zoom:20})).toEqual([0])});
 it("decodes actual GLB and maps child ENU translation to Y-up coordinates",async()=>{const m=fixture();const out=await loadLocalTiles(m,[1],new AbortController().signal,async()=>triangle());expect(out[0]?.placement.model.triangles).toBe(1);expect(Array.from(out[0]!.placement.model.positions.slice(0,3))).toEqual([2,4,-3]);expect(out[0]?.placement.longitude).toBe(106)});
 it("rejects duplicate/cyclic manifest, invalid bytes and stale reads",async()=>{const m=fixture();m.tiles[1]!.children=[1];expect(()=>localManifest(m)).toThrow();await expect(loadLocalTiles(fixture(),[1],new AbortController().signal,async()=>new ArrayBuffer(2))).rejects.toThrow();const c=new AbortController();await expect(loadLocalTiles(fixture(),[1],c.signal,async()=>{c.abort();return triangle()})).rejects.toThrow()});
});

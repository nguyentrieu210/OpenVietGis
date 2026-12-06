import {describe,it,expect} from "vitest";
import {parseEpt} from "./local-ept";
const blob=(v:unknown)=>new Blob([JSON.stringify(v)]);
function fixture(){const meta={version:"1.1.0",dataType:"binary",hierarchyType:"json",points:2,bounds:[106,10,0,107,11,100],srs:{authority:"EPSG",horizontal:"4326"},schema:["X","Y","Z"].map((name,i)=>({name,type:"signed",size:4,scale:.01,offset:[106,10,0][i]}))};const record=(x:number,y:number,z:number)=>{const b=new ArrayBuffer(12),d=new DataView(b);d.setInt32(0,x,true);d.setInt32(4,y,true);d.setInt32(8,z,true);return new Blob([b])};return new Map<string,Blob>([["ept.json",blob(meta)],["ept-hierarchy/0-0-0-0.json",blob({"0-0-0-0":1,"1-1-1-1":-1})],["ept-hierarchy/1-1-1-1.json",blob({"1-1-1-1":1})],["ept-data/0-0-0-0.bin",record(10,10,100)],["ept-data/1-1-1-1.bin",record(90,90,6000)]])}
describe("bounded EPT",()=>{it("reads scaled points across hierarchy pages",async()=>{const d=await parseEpt(fixture(),4326);expect(d.count).toBe(2);expect(d.points[1]).toEqual({longitude:106.9,latitude:10.9,height:60,intensity:0})});it("rejects missing tiles, CRS mismatch and wrong counts",async()=>{const f=fixture();await expect(parseEpt(f,3857)).rejects.toThrow();f.delete("ept-data/1-1-1-1.bin");await expect(parseEpt(f,4326)).rejects.toThrow();const g=fixture();g.set("ept-hierarchy/1-1-1-1.json",blob({"1-1-1-1":2}));await expect(parseEpt(g,4326)).rejects.toThrow()})});
it("keeps EPT Classification and ReturnNumber dimensions",async()=>{
 const meta={version:"1.1.0",dataType:"binary",hierarchyType:"json",points:1,bounds:[106,10,0,107,11,100],schema:[...["X","Y","Z"].map((name,i)=>({name,type:"signed",size:4,scale:.01,offset:[106,10,0][i]})),{name:"Classification",type:"unsigned",size:1},{name:"ReturnNumber",type:"unsigned",size:1}]};
 const b=new ArrayBuffer(14),d=new DataView(b);d.setInt32(0,10,true);d.setInt32(4,10,true);d.setInt32(8,100,true);d.setUint8(12,9);d.setUint8(13,2);
 const c=await parseEpt(new Map<string,Blob>([["ept.json",blob(meta)],["ept-hierarchy/0-0-0-0.json",blob({"0-0-0-0":1})],["ept-data/0-0-0-0.bin",new Blob([b])]]),4326);
 expect(c.points[0]).toMatchObject({classification:9,returnNumber:2});
});

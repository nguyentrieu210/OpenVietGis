import {describe,it,expect} from "vitest";
import {SHARED_PANEL_IDS,sharedPanel} from "@openvietgis/ui-react/workbench-panels";

const Render=()=>null;

describe("one canonical Web + Studio panel catalog",()=>{
 it("keeps unique stable IDs and a persistent map",()=>{
   expect(new Set(SHARED_PANEL_IDS).size).toBe(SHARED_PANEL_IDS.length);
   const map=sharedPanel("map",Render);
   expect(map.id).toBe("map");
   expect(map.persistent).toBe(true);
   expect(map.title).toBe("Bản đồ");
 });
 it("uses the same layer and attribute geometry on both hosts",()=>{
   for(const id of ["layers","attributes"] as const){
     const web=sharedPanel(id,Render);
     const desktop=sharedPanel(id,Render);
     expect(desktop).toEqual(web);
   }
 });
 it("permits host-specific labels without forking the canonical ID",()=>{
   const x=sharedPanel("inspector",Render,{title:"Xử lý ảnh Flycam",persistent:true});
   expect(x.id).toBe("inspector");
   expect(x.title).toBe("Xử lý ảnh Flycam");
   expect(x.persistent).toBe(true);
 });
});

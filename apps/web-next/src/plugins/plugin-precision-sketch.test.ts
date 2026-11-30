import {it,expect} from "vitest";
import {sketchReview,sketchHistoryRequest} from "./plugin-precision-sketch";
const raw=JSON.stringify({operation:"precision_sketch",crs:3857,origin:[0,0],steps:[{kind:"polar",distance:10,bearing_deg:90}]});
const result={schema:"openvietgis.precision.sketch.v1",effect:"preview_only",crs:3857,points:[[0,0],[10,0]],length_map_units:10,can_undo:true,can_redo:false};
it("undo extends the exact successful request, rejects stale edits and unavailable redo",()=>{
 const r=sketchReview(result,raw,"preview")!;
 expect(JSON.parse(sketchHistoryRequest(r,raw,"undo")!).steps.at(-1)).toEqual({kind:"undo"});
 expect(sketchHistoryRequest(r,raw+" ","undo")).toBeNull();
 expect(sketchHistoryRequest(r,raw,"redo")).toBeNull();
 const undone=sketchReview({...result,points:[[0,0]],length_map_units:0,can_undo:false,can_redo:true},raw,"preview")!;
 expect(JSON.parse(sketchHistoryRequest(undone,raw,"redo")!).steps.at(-1)).toEqual({kind:"redo"});
});
it("rejects mismatched contract and inconsistent history or request budget",()=>{
 expect(sketchReview({...result,crs:3405},raw,"preview")).toBeNull();
 expect(sketchReview({...result,can_undo:false},raw,"preview")).toBeNull();
 expect(sketchReview(result,"{}","preview")).toBeNull();
 const long=JSON.stringify({...JSON.parse(raw),steps:Array.from({length:128},()=>({kind:"undo"}))});
 expect(sketchHistoryRequest(sketchReview(result,long,"preview")!,long,"undo")).toBeNull();
});

import {test} from "node:test";
import assert from "node:assert/strict";
import {gisLayerReference,cadDrawingReference,rasterReference,checkReference,parseCadPlacement,cadToDisplay,displayToCad,measurementCrs} from "../src/spatial-reference.ts";

const scope=Object.freeze({accountId:"acct-1",organizationId:"org-1",projectId:"prj-1"});
const cap=(name,available=true,actor_authorized=true)=>({name,available,actor_authorized});
const layer=(over={})=>({id:"layer-1",name:"Thửa đất",organization_id:"org-1",project_id:"prj-1",source_id:"src-1",lifecycle:"active",layer_revision:4,
 source:{id:"src-1",lifecycle:"active",validation_state:"ready",stored_crs:{code:5899,unit:"metre"},content_revision:"c".repeat(64),schema_revision:"s".repeat(64)},
 capabilities:[cap("render"),cap("feature_read"),cap("export",true,false)],...over});
const doc={id:"7f9a7c3e-1d1e-4d38-9a51-6a1a2a3b4c5d",filename:"mat-bang.dxf",format:"dxf",version:3,sha256:"a".repeat(64),byte_size:2048};
// Shape of ovg_core::cad_placement::Placement::metadata for a VN-2000 placement (web fit on top).
const placementMeta=(over={})=>({algorithm:"similarity-grid-2d-v1",cad_document_id:doc.id,cad_document_version:3,crs_code:3857,units:"millimeter",
 origin_m:[10,20],translation:[11800000,1200000],scale:1.0004,rotation_radians:0.3,rmse_grid_m:0.002,max_residual_grid_m:0.004,survey_grade:false,
 native_reference:{algorithm:"similarity-grid-2d-v1",crs_code:5899,units:"millimeter"},...over});

test("GIS layer reference keeps source identity, revisions, CRS and authorization",()=>{
 const r=gisLayerReference(scope,layer());assert.equal(r.ok,true);const ref=r.reference;
 assert.equal(ref.kind,"gis-vector");assert.equal(ref.source.id,"src-1");assert.equal(ref.source.layerId,"layer-1");
 assert.deepEqual(ref.revision,{content:"c".repeat(64),schema:"s".repeat(64)});assert.deepEqual(ref.crs,{code:5899,unit:"metre"});
 assert.equal(ref.readOnly,true);assert.equal(ref.access.export,false,"render/read does not imply export");
 assert.deepEqual([...ref.capabilities],["render","identify","measure"]);
 assert.throws(()=>{ref.capabilities.push("edit")},"capabilities are immutable");
});
test("GIS layer reference fails closed",()=>{
 assert.deepEqual(gisLayerReference(scope,layer({organization_id:"org-2"})),{ok:false,reason:"scope"});
 assert.deepEqual(gisLayerReference(scope,layer({lifecycle:"retired"})),{ok:false,reason:"retired"});
 assert.deepEqual(gisLayerReference(scope,layer({source:{...layer().source,validation_state:"invalid"}})),{ok:false,reason:"not_ready"});
 assert.deepEqual(gisLayerReference(scope,layer({capabilities:[cap("render",true,false),cap("feature_read")]})),{ok:false,reason:"denied"});
 assert.deepEqual(gisLayerReference(scope,layer({capabilities:[cap("render")]})),{ok:false,reason:"denied"});
 assert.deepEqual(gisLayerReference(scope,layer({source:{...layer().source,stored_crs:null}})),{ok:false,reason:"unsupported_crs"});
 assert.deepEqual(gisLayerReference(scope,layer({source:{...layer().source,stored_crs:{code:5899,unit:"degree"}}})),{ok:false,reason:"unsupported_crs"});
 assert.deepEqual(gisLayerReference(scope,layer({source:{...layer().source,stored_crs:{code:32650,unit:"metre"}}})),{ok:false,reason:"unsupported_crs"},"a grid the core does not support natively");
});
test("Web Mercator and geographic CRS never qualify for engineering measurement",()=>{
 for(const [code,unit] of [[3857,"metre"],[4326,"degree"]]){
  const r=gisLayerReference(scope,layer({source:{...layer().source,stored_crs:{code,unit}}}));
  assert.equal(r.ok,true);assert.ok(!r.reference.capabilities.includes("measure"));
  assert.deepEqual(checkReference(r.reference,scope,"measure"),{ok:false,reason:"unsupported_crs"});
 }
 assert.equal(measurementCrs({code:3857,unit:"metre"}),null);assert.equal(measurementCrs({code:3405,unit:"metre"}),3405);
 for(const code of [32648,32649]){const r=gisLayerReference(scope,layer({source:{...layer().source,stored_crs:{code,unit:"metre"}}}));assert.equal(r.ok,true);assert.ok(r.reference.capabilities.includes("measure"),"UTM "+code)}
});
test("CAD reference keeps the original version/sha and requires a reviewed placement",()=>{
 const r=cadDrawingReference(scope,doc,placementMeta(),{read:true});assert.equal(r.ok,true);const ref=r.reference;
 assert.equal(ref.key,"cad:"+doc.id+":3:"+"a".repeat(64));assert.equal(ref.revision.sha256,"a".repeat(64));
 assert.deepEqual(ref.crs,{code:5899,unit:"metre"});assert.equal(ref.units,"millimeter");assert.equal(ref.placement.displayCrs,3857);
 assert.ok(ref.capabilities.includes("handle-link"));assert.equal(ref.access.export,false);
 const web=cadDrawingReference(scope,doc,placementMeta({native_reference:undefined}),{read:true});
 assert.equal(web.ok,true);assert.ok(!web.reference.capabilities.includes("measure"),"3857-only placement is display-only");
});
test("CAD reference fails closed for DWG, missing/foreign placement, denial and bad identity",()=>{
 assert.deepEqual(cadDrawingReference(scope,{...doc,format:"dwg"},placementMeta(),{read:true}),{ok:false,reason:"unsupported_format"});
 assert.deepEqual(cadDrawingReference(scope,doc,null,{read:true}),{ok:false,reason:"missing_placement"});
 assert.deepEqual(cadDrawingReference(scope,doc,placementMeta({cad_document_version:2}),{read:true}),{ok:false,reason:"missing_placement"});
 assert.deepEqual(cadDrawingReference(scope,doc,placementMeta({crs_code:4326}),{read:true}),{ok:false,reason:"missing_placement"});
 assert.deepEqual(cadDrawingReference(scope,doc,placementMeta({survey_grade:true}),{read:true}),{ok:false,reason:"missing_placement"});
 assert.deepEqual(cadDrawingReference(scope,doc,placementMeta({native_reference:{algorithm:"similarity-grid-2d-v1",crs_code:4326,units:"millimeter"}}),{read:true}),{ok:false,reason:"missing_placement"});
 assert.deepEqual(cadDrawingReference(scope,doc,placementMeta(),{read:false}),{ok:false,reason:"denied"});
 assert.deepEqual(cadDrawingReference(scope,{...doc,sha256:"XYZ"},placementMeta(),{read:true}),{ok:false,reason:"invalid"});
 assert.deepEqual(cadDrawingReference(scope,{...doc,version:21},placementMeta(),{read:true}),{ok:false,reason:"invalid"});
});
test("placement display transform round-trips and honours mm vs m",()=>{
 const mm=parseCadPlacement(placementMeta()),m=parseCadPlacement(placementMeta({units:"meter",native_reference:{algorithm:"similarity-grid-2d-v1",crs_code:5899,units:"meter"}}));
 for(const p of [[10000,20000],[-25000.5,123456.25],[1e6,-3e5]]){const q=cadToDisplay(mm,p),back=displayToCad(mm,q);assert.ok(Math.hypot(back[0]-p[0],back[1]-p[1])<1e-6,"round trip "+p)}
 // 1000 mm from the origin equals 1 m from the origin (origin_m is in metres).
 const a=cadToDisplay(mm,[10000+1000,20000]),b=cadToDisplay(m,[10+1,20]);assert.ok(Math.hypot(a[0]-b[0],a[1]-b[1])<1e-9);
 const o=cadToDisplay(mm,[10000,20000]);assert.ok(Math.hypot(o[0]-11800000,o[1]-1200000)<1e-9,"origin maps to translation");
 assert.ok(Math.abs(Math.hypot(a[0]-o[0],a[1]-o[1])-1.0004)<1e-9,"scale applied once in metres");
 assert.throws(()=>cadToDisplay(mm,[NaN,0]));assert.throws(()=>displayToCad(mm,[Infinity,0]));
});
test("placement matches the Rust reference worker (cad_import/reference.rs analytic similarity)",()=>{
 const s=1.0004,t=.3,u=.001,q=(x,y)=>[11800000+s*u*(Math.cos(t)*x-Math.sin(t)*y),1200000+s*u*(Math.sin(t)*x+Math.cos(t)*y)];
 const p=parseCadPlacement(placementMeta({origin_m:[0,0],translation:[11800000,1200000],scale:s,rotation_radians:t}));
 const got=cadToDisplay(p,[2500,7500]),want=q(2500,7500);assert.ok(Math.hypot(got[0]-want[0],got[1]-want[1])<1e-6);
 const back=displayToCad(p,want);assert.ok(Math.hypot(back[0]-2500,back[1]-7500)<1e-6);
});
test("raster reference validates bounds, zoom and CRS; read access required",()=>{
 const raster={id:"r1",name:"Ảnh 2026",epsg:5899,bounds:[105.8,10.7,105.9,10.8],maxzoom:18,created_at:"2026-12-01T00:00:00Z",byte_size:1024};
 const r=rasterReference(scope,raster,{read:true});assert.equal(r.ok,true);assert.deepEqual([...r.reference.capabilities],["render","measure"]);
 assert.deepEqual(rasterReference(scope,raster,{read:false}),{ok:false,reason:"denied"});
 assert.deepEqual(rasterReference(scope,{...raster,bounds:[106,10,105,11]},{read:true}),{ok:false,reason:"invalid"});
 assert.deepEqual(rasterReference(scope,{...raster,maxzoom:30},{read:true}),{ok:false,reason:"invalid"});
 assert.deepEqual(rasterReference(scope,{...raster,epsg:9999},{read:true}),{ok:false,reason:"unsupported_crs"});
});
test("checkReference rejects other projects, missing capability, stale and revoked sources",()=>{
 const ref=gisLayerReference(scope,layer()).reference;
 assert.deepEqual(checkReference(ref,scope,"render"),{ok:true});
 assert.deepEqual(checkReference(ref,{...scope,projectId:"prj-2"},"render"),{ok:false,reason:"scope"});
 assert.deepEqual(checkReference(ref,scope,"handle-link"),{ok:false,reason:"denied"});
 const newer=gisLayerReference(scope,layer({layer_revision:5})).reference;
 assert.deepEqual(checkReference(ref,scope,"render",newer),{ok:false,reason:"stale"});
 assert.deepEqual(checkReference(ref,scope,"render",null),{ok:false,reason:"denied"});
});

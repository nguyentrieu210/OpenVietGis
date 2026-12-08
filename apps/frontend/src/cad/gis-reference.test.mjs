import assert from "node:assert/strict";
import test from "node:test";
import {cadToDisplay,displayToCad,gisLayerReference,parseCadPlacement} from "@openvietgis/spatial-workspace/spatial-reference";
import {checkGisPage,gisReferenceState,gisToDrawing} from "./gis-reference.ts";

const scope=Object.freeze({accountId:"acct-1",organizationId:"org-1",projectId:"prj-1"});
const meta=(over)=>({algorithm:"similarity-grid-2d-v1",cad_document_id:"doc-1",cad_document_version:2,crs_code:3857,units:"millimeter",origin_m:[10,20],translation:[11783000,2395000],scale:1.0004,rotation_radians:.3,rmse_grid_m:.002,max_residual_grid_m:.004,survey_grade:false,...over});
const mm=parseCadPlacement(meta()),m=parseCadPlacement(meta({units:"meter",origin_m:[500,-300],scale:.97,rotation_radians:-1.1}));
const cap=(name,ok=true)=>({name,available:true,actor_authorized:ok});
const layer=(over={},source={})=>({id:"layer-1",name:"Thửa",organization_id:"org-1",project_id:"prj-1",source_id:"src-1",lifecycle:"active",layer_revision:3,
 source:{id:"src-1",lifecycle:"active",validation_state:"ready",stored_crs:{code:5899,unit:"metre"},content_revision:"c1",schema_revision:"s1",...source},capabilities:[cap("render"),cap("feature_read")],...over});
const crs={authority:"EPSG",code:3857,coordinate_order:"xy",x_axis:"easting"};
const pts=d=>d.split(/[MLZ]/).filter(Boolean).map(s=>s.split(" ").map(Number));
const near=(a,b,tol=1e-6)=>assert.ok(Math.abs(a-b)<=tol,`${a} vs ${b}`);

test("GIS → drawing is the inverse of cadToDisplay with the SVG y flip (mm and m)",()=>{
 for(const p of [mm,m]){
  const drawing=[[10000,20000],[-2500.25,48000.5],[123456.789,-9876.5]].map(q=>p.units==="meter"?[q[0]/1000,q[1]/1000]:q);
  const r=gisToDrawing(p,[{feature_id:"f1",geometry:{type:"LineString",coordinates:drawing.map(q=>cadToDisplay(p,q)),coordinate_reference:crs}}]);
  assert.equal(r.ok,true);assert.equal(r.skipped,0);const [s]=r.shapes;assert.equal(s.kind,"path");assert.equal(s.closed,false);
  // 3857 easting ≈1.18e7 m has a 1.86e-9 m ulp (1.9e-6 mm): sub-1e-6 holds in metres, mm is bounded by that ulp.
  const tol=p.units==="meter"?1e-6:3e-6;
  pts(s.d).forEach(([x,y],i)=>{const exact=displayToCad(p,cadToDisplay(p,drawing[i]));assert.deepEqual([x,-y],exact);near(x,drawing[i][0],tol);near(-y,drawing[i][1],tol)});
 }
 const q=[11783012.5,2395020.25],[x,y]=displayToCad(mm,q),r=gisToDrawing(mm,[{feature_id:"p",geometry:{type:"Point",coordinates:q}}]);
 assert.deepEqual(r.shapes,[{id:"p",kind:"point",x,y:-y}]);
});

test("multi-geometries and polygons keep one feature id and close rings",()=>{
 const sq=(x,y)=>[[x,y],[x+10,y],[x+10,y+10],[x,y+10],[x,y]];
 const r=gisToDrawing(m,[
  {feature_id:"mp",geometry:{type:"MultiPoint",coordinates:[[11783000,2395000],[11783001,2395001]]}},
  {feature_id:"ml",geometry:{type:"MultiLineString",coordinates:[[[11783000,2395000],[11783010,2395000]],[[11783000,2395005],[11783010,2395005]]]}},
  {feature_id:"pg",geometry:{type:"Polygon",coordinates:[sq(11783000,2395000),sq(11783002,2395002)]}},
  {feature_id:"mpg",geometry:{type:"MultiPolygon",coordinates:[[sq(11783000,2395000)],[sq(11783100,2395100)]]}},
  {feature_id:"none",geometry:null},{feature_id:"gc",geometry:{type:"GeometryCollection",geometries:[]}}]);
 assert.equal(r.ok,true);assert.equal(r.skipped,2);
 assert.deepEqual(r.shapes.map(s=>[s.id,s.kind,s.closed]),[["mp","point",undefined],["mp","point",undefined],["ml","path",false],["pg","path",true],["mpg","path",true]]);
 assert.equal(r.shapes[2].d.match(/M/g).length,2);assert.equal(r.shapes[3].d.match(/Z/g).length,2);assert.equal(r.shapes[4].d.match(/Z/g).length,2);
 assert.ok(r.shapes[3].d.endsWith("Z"));
});

test("feature and vertex caps fail closed without truncation",()=>{
 const line={type:"LineString",coordinates:[[11783000,2395000],[11783010,2395000],[11783020,2395000]]};
 assert.equal(gisToDrawing(mm,Array.from({length:5000},(_,i)=>({feature_id:"f"+i,geometry:null}))).ok,true);
 assert.deepEqual(gisToDrawing(mm,Array.from({length:5001},(_,i)=>({feature_id:"f"+i,geometry:null}))),{ok:false,reason:"limit"});
 assert.deepEqual(gisToDrawing(mm,[{feature_id:"a",geometry:line},{feature_id:"b",geometry:line}],{maxFeatures:1}),{ok:false,reason:"limit"});
 assert.equal(gisToDrawing(mm,[{feature_id:"a",geometry:line},{feature_id:"b",geometry:line}],{maxVertices:6}).ok,true);
 assert.deepEqual(gisToDrawing(mm,[{feature_id:"a",geometry:line},{feature_id:"b",geometry:line}],{maxVertices:5}),{ok:false,reason:"limit"});
});

test("invalid geometry is refused, never partially drawn",()=>{
 const bad=[{type:"Point",coordinates:[NaN,1]},{type:"Point",coordinates:[Infinity,1]},{type:"Point",coordinates:["1",2]},{type:"Point",coordinates:[1]},
  {type:"LineString",coordinates:[[11783000,2395000]]},{type:"Polygon",coordinates:[[[0,0],[1,0],[0,0]]]},{type:"MultiPoint",coordinates:[]},{type:"Polygon",coordinates:"x"},
  {type:"Point",coordinates:[1e12,0]},{type:"Point",coordinates:[11783000,2395000],coordinate_reference:{...crs,code:4326}},"Point"];
 for(const geometry of bad)assert.deepEqual(gisToDrawing(mm,[{feature_id:"ok",geometry:{type:"Point",coordinates:[11783000,2395000]}},{feature_id:"x",geometry}]),{ok:false,reason:"invalid"},JSON.stringify(geometry));
 assert.deepEqual(gisToDrawing(mm,[{feature_id:"",geometry:null}]),{ok:false,reason:"invalid"});
 assert.deepEqual(gisToDrawing(mm,null),{ok:false,reason:"invalid"});
});

test("feature page must match the pinned layer revision exactly",()=>{
 const page=(c={},items=[{feature_id:"a"},{feature_id:"b"}])=>({context:{organization_id:"org-1",project_id:"prj-1",layer_id:"layer-1",source_id:"src-1",content_revision:"c1",schema_revision:"s1",geometry_included:true,response_crs:crs,transformation:null,...c},items,next_after_feature_id:null});
 assert.equal(checkGisPage(page(),layer(),scope),true);
 for(const c of [{organization_id:"org-2"},{project_id:"prj-2"},{layer_id:"layer-2"},{source_id:"src-2"},{content_revision:"c2"},{schema_revision:"s2"},{geometry_included:false},{response_crs:{...crs,code:4326}},{response_crs:null}])
  assert.equal(checkGisPage(page(c),layer(),scope),false,JSON.stringify(c));
 assert.equal(checkGisPage(page({},[{feature_id:"a"},{feature_id:"a"}]),layer(),scope),false);
 assert.equal(checkGisPage(page({},[{feature_id:""}]),layer(),scope),false);
 assert.equal(checkGisPage(page({},[null]),layer(),scope),false);
 assert.equal(checkGisPage({...page(),items:"x"},layer(),scope),false);
 for(const p of [null,undefined,1,"x",{items:[]}])assert.equal(checkGisPage(p,layer(),scope),false);
});

test("reference state: stale on revision change, denied when revoked or missing",()=>{
 const ref=gisLayerReference(scope,layer()).reference;
 assert.deepEqual(gisReferenceState(ref,layer(),scope),{ok:true});
 assert.deepEqual(gisReferenceState(ref,layer({},{content_revision:"c2"}),scope),{ok:false,reason:"stale"});
 assert.deepEqual(gisReferenceState(ref,layer({},{schema_revision:"s2"}),scope),{ok:false,reason:"stale"});
 assert.deepEqual(gisReferenceState(ref,layer({layer_revision:4}),scope),{ok:false,reason:"stale"});
 assert.deepEqual(gisReferenceState(ref,undefined,scope),{ok:false,reason:"denied"});
 assert.deepEqual(gisReferenceState(ref,layer({capabilities:[cap("render"),cap("feature_read",false)]}),scope),{ok:false,reason:"denied"});
 assert.deepEqual(gisReferenceState(ref,layer({capabilities:[cap("feature_read")]}),scope),{ok:false,reason:"denied"});
 assert.deepEqual(gisReferenceState(ref,layer({lifecycle:"retired"}),scope),{ok:false,reason:"retired"});
 assert.deepEqual(gisReferenceState(ref,layer(),{...scope,projectId:"prj-2"}),{ok:false,reason:"scope"});
 assert.deepEqual(gisReferenceState(ref,undefined,{...scope,accountId:"acct-2"}),{ok:false,reason:"scope"});
});

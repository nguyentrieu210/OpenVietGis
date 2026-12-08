import {test} from "node:test";
import assert from "node:assert/strict";
import {geographic3857,WEB_WORLD} from "@openvietgis/spatial-workspace/terrain";
import {cadReferenceEndpoint,parseCadReference,rejectionFromStatus,referenceMessage} from "./cad-reference.ts";

const scope=Object.freeze({accountId:"acct-1",organizationId:"org-1",projectId:"prj-1"});
const doc={id:"7f9a7c3e-1d1e-4d38-9a51-6a1a2a3b4c5d",filename:"mat-bang.dxf",format:"dxf",version:3,byte_size:2048,sha256:"a".repeat(64),created_at:"2026-12-07T00:00:00Z"};
// Shape of ovg_core::cad_placement::Placement::metadata (web fit with a VN-2000 native grid).
const placementMeta=(over={})=>({algorithm:"similarity-grid-2d-v1",cad_document_id:doc.id,cad_document_version:3,crs_code:3857,units:"millimeter",
 origin_m:[10,20],translation:[11800000,1200000],scale:1.0004,rotation_radians:0.3,rmse_grid_m:0.002,max_residual_grid_m:0.004,survey_grade:false,
 native_reference:{algorithm:"similarity-grid-2d-v1",crs_code:5899,units:"millimeter"},...over});
const pt=(handle,coordinates=[11800000,1200000])=>({handle,layer:"MOC",entity:"POINT",geometry:{type:"Point",coordinates}});
const line=(handle,n=2)=>({handle,layer:"DUONG",entity:"LINE",geometry:{type:"LineString",coordinates:Array.from({length:n},(_,i)=>[11800000+i,1200000])}});
const square=[[11800000,1200000],[11800010,1200000],[11800010,1200010],[11800000,1200000]];
const response=(over={})=>({ok:true,read_only:true,crs_code:3857,document_id:doc.id,version:3,sha256:doc.sha256,survey_grade:false,placement:placementMeta(),placement_source:"reviewed_conversion",
 units:"millimeter",published_family:"lines",loss_report:{unsupported_entities:{SPLINE:2},dropped_secondary_families:{points:1},requires_acknowledgement:true},
 features:[pt("1A"),line("2B"),{handle:"FF",layer:"THUA",entity:"LWPOLYLINE",geometry:{type:"Polygon",coordinates:[square]}}],...over});
const reason=(raw,d=doc)=>{const r=parseCadReference(raw,scope,d);assert.equal(r.ok,false);return r.reason};
const feature=f=>response({features:[f]});

test("valid reference keeps handles, converts EPSG:3857 to lon/lat and stays read-only",()=>{
 const r=parseCadReference(response(),scope,doc);assert.equal(r.ok,true);const {reference,collection,loss,featureCount}=r.layer;
 assert.equal(reference.kind,"cad-drawing");assert.equal(reference.readOnly,true);assert.equal(reference.access.export,false);assert.ok(Object.isFrozen(reference));
 assert.equal(reference.key,"cad:"+doc.id+":3:"+doc.sha256);assert.deepEqual(reference.crs,{code:5899,unit:"metre"});
 assert.equal(featureCount,3);assert.equal(collection.type,"FeatureCollection");
 assert.deepEqual(collection.features.map(f=>f.properties),[["1A","MOC","POINT"],["2B","DUONG","LINE"],["FF","THUA","LWPOLYLINE"]].map(([handle,cad_layer,cad_entity])=>({handle,cad_layer,cad_entity,reference_key:reference.key})));
 assert.ok(collection.features.every(f=>!("id" in f)),"no feature id: the handle is the identity");
 assert.deepEqual(collection.features[0].geometry,{type:"Point",coordinates:geographic3857(11800000,1200000)});
 assert.deepEqual(collection.features[1].geometry.coordinates,[geographic3857(11800000,1200000),geographic3857(11800001,1200000)]);
 assert.deepEqual(collection.features[2].geometry.coordinates,[square.map(([x,y])=>geographic3857(x,y))]);
 assert.deepEqual(loss,{unsupported:2,dropped:1,family:"lines",partial:true});
 const counts=parseCadReference(response({published_family:null,loss_report:{unsupported_entities:4,dropped_secondary_families:"x"}}),scope,doc);
 assert.deepEqual(counts.layer.loss,{unsupported:4,dropped:0,family:null,partial:false});
 const web=parseCadReference(response({placement:placementMeta({native_reference:undefined})}),scope,doc);
 assert.ok(!web.layer.reference.capabilities.includes("measure"),"Web Mercator placement never measures");
});

test("response envelope, identity and revision fail closed",()=>{
 for(const bad of [null,"x",[],response({ok:false}),response({read_only:false}),response({read_only:undefined}),response({crs_code:4326}),response({survey_grade:true})])assert.equal(reason(bad),"invalid");
 assert.equal(reason(response({document_id:"other"})),"scope");
 assert.equal(reason(response({version:2})),"scope");
 assert.equal(reason(response({version:"3"})),"scope");
 assert.equal(reason(response({sha256:"b".repeat(64)})),"stale");
});

test("placement and document are checked through the canonical contract",()=>{
 assert.equal(reason(response({placement:null})),"missing_placement");
 assert.equal(reason(response({placement:placementMeta({cad_document_version:2})})),"missing_placement");
 assert.equal(reason(response({placement:placementMeta({survey_grade:true})})),"missing_placement");
 assert.equal(reason(response({placement:placementMeta({scale:1.5})})),"missing_placement");
 assert.equal(reason(response(),{...doc,format:"dwg"}),"unsupported_format");
});

test("any malformed feature rejects the whole response",()=>{
 assert.equal(reason(response({features:undefined})),"invalid");
 assert.equal(reason(response({features:{}})),"invalid");
 for(const f of [null,pt("1a"),pt(""),pt("1".repeat(33)),pt("1G"),pt(26),{...pt("1A"),layer:"L".repeat(256)},{...pt("1A"),layer:7},{...pt("1A"),entity:"E".repeat(65)},{...pt("1A"),entity:undefined},
  pt("1A",[1,2,3]),pt("1A",[NaN,0]),pt("1A",[Infinity,0]),pt("1A",[WEB_WORLD+1,0]),pt("1A",[0,-WEB_WORLD-1]),pt("1A",["1",0]),line("1A",1),
  {...pt("1A"),geometry:{type:"Polygon",coordinates:[square.slice(0,3)]}},{...pt("1A"),geometry:{type:"Polygon",coordinates:[]}},
  {...pt("1A"),geometry:{type:"MultiPoint",coordinates:[[0,0]]}},{...pt("1A"),geometry:null}])assert.equal(reason(feature(f)),"invalid",JSON.stringify(f));
 assert.equal(parseCadReference(feature(pt("1".repeat(32),[WEB_WORLD,-WEB_WORLD])),scope,doc).ok,true,"bounds are inclusive");
});

test("feature and position caps are enforced",()=>{
 assert.equal(parseCadReference(response({features:Array.from({length:10000},(_,i)=>pt(i.toString(16).toUpperCase()))}),scope,doc).layer.featureCount,10000);
 assert.equal(reason(response({features:Array.from({length:10001},(_,i)=>pt(i.toString(16).toUpperCase()))})),"invalid");
 assert.equal(parseCadReference(response({features:[line("1",100000),line("2",100000)]}),scope,doc).ok,true);
 assert.equal(reason(response({features:[line("1",100000),line("2",100001)]})),"invalid","total positions across features");
});

test("route status maps to typed reasons with Vietnamese messages",()=>{
 assert.deepEqual([401,403,404,409,422,500,400,0].map(s=>rejectionFromStatus(s)),["denied","denied","scope","stale","unsupported_format","invalid","invalid","invalid"]);
 assert.equal(rejectionFromStatus(409,"CAD_PLACEMENT_REQUIRED"),"missing_placement");
 assert.equal(rejectionFromStatus(409,"STALE_CAD_REVISION"),"stale");
 assert.equal(rejectionFromStatus(422,"CAD_NATIVE_UNSUPPORTED"),"unsupported_format");
 for(const code of ["CAD_GEOREFERENCE_INVALID","CAD_ENTITY_LIMIT","INVALID_DXF"])assert.equal(rejectionFromStatus(422,code),"invalid",code);
 const reasons=["denied","stale","scope","retired","not_ready","unsupported_crs","unsupported_format","missing_placement","invalid"],messages=reasons.map(referenceMessage);
 assert.ok(messages.every(m=>typeof m==="string"&&m.length>0));assert.equal(new Set(messages).size,9);
 assert.match(referenceMessage("denied"),/GIS.*CAD/);
 assert.equal(referenceMessage("missing_placement"),"Phiên bản này chưa có định vị đã duyệt. Định vị bản vẽ trước.");
 assert.equal(referenceMessage("unsupported_format"),"Chỉ hỗ trợ DXF 2D đã lưu; bản gốc giữ nguyên.");
});

test("endpoint encodes every path segment",()=>{
 assert.equal(cadReferenceEndpoint("org 1","p/2",{id:"d?1",version:3}),"/organizations/org%201/projects/p%2F2/cad/documents/d%3F1/versions/3/reference");
});

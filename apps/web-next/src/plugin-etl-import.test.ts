import {expect,it} from "vitest";
import type {ImportInspectionResponse,TransferJob} from "@openvietgis/client-sdk";
import {parseLineImportReview,parseEtlReview,etlImportIntent,validEtlJob,canDispatchImport,validQueueJob} from "./plugin-etl-import";
const org="10000000-0000-0000-0000-000000000001",project="20000000-0000-0000-0000-000000000001",asset="30000000-0000-0000-0000-000000000001",op="40000000-0000-0000-0000-000000000001";
const sha="a".repeat(64);
const result={schema:"openvietgis.etl.review.v1",effect:"preview_only",schema_roundtrip_verified:true,target_crs:4326,row_count:1,field_schema:[{field_id:"cost",type:"decimal",nullable:false}],export_geojson:{type:"FeatureCollection",features:[{type:"Feature",id:"point_a",geometry:{type:"Point",coordinates:[1,0]},properties:{cost:"1.25"}}]}};
const inspection={asset:{id:asset,organization_id:org,project_id:project,sha256:sha,filename:"etl-points.geojson",detected_format:"geojson",byte_size:128,uploaded_by_display:"Fixture",created_at:"2026-01-01T00:00:00Z"},inspection:{asset_sha256:sha,inspection_fingerprint:"b".repeat(64),confirmable:true,sample_only:false,detected_format:"geojson",feature_count:1,geometry_family:"Point",dimensions:"XY",resolved_source_crs:4326,target_crs:4326,selected_member:"default",members:[],resolved_encoding:"UTF-8",requires_crs_resolution:false,requires_encoding_resolution:false,requires_member_selection:false,findings:[],conversions:[],fields:[{field_id:"cost",source_name:"cost",name:"cost",ordinal:0,type:"decimal",nullable:false}]}} as ImportInspectionResponse;
it("keeps exact asset and operation identity on rerun",()=>{
 const review=parseEtlReview(result)!;
 const body=etlImportIntent(review,inspection,org,project," ETL ",op,sha)!;
 expect(body).toEqual(etlImportIntent(review,inspection,org,project,"ETL",op,sha));
 expect(body).toMatchObject({source_asset_id:asset,operation_id:op,source_name:"ETL",target_crs:4326,approved_conversions:[]});
 const j={id:asset,organization_id:org,project_id:project,kind:"import",operation_id:op,source_asset_id:asset} as TransferJob;
 expect(validEtlJob(j,org,project,body)).toBe(true);
 expect(validEtlJob({...j,project_id:org},org,project,body)).toBe(false);
});
it("rejects altered inspection, schema drift, other tenant and unapproved conversion",()=>{
 const review=parseEtlReview(result)!;
 for(const patch of [{confirmable:false},{asset_sha256:"c".repeat(64)},{fields:[{...inspection.inspection.fields[0],type:"text"}]},{fields:[{...inspection.inspection.fields[0],nullable:true}]},{conversions:[{code:"LOSS",message:"loss",requires_approval:true}]}]){
  expect(etlImportIntent(review,{...inspection,inspection:{...inspection.inspection,...patch}} as ImportInspectionResponse,org,project,"ETL",op,sha)).toBeNull();
 }
 expect(etlImportIntent(review,inspection,project,org,"ETL",op,sha)).toBeNull();
 expect(parseEtlReview({...result,row_count:2})).toBeNull();
});

it("dispatches only due or stale/recoverable imports, never terminal or capped jobs",()=>{
 const now=Date.parse("2026-01-01T10:00:00Z");
 const j={kind:"import",status:"queued",attempt_count:0,scheduled_at:"2026-01-01T10:01:00Z",updated_at:"2026-01-01T10:00:00Z"} as TransferJob;
 expect(canDispatchImport(j,now)).toBe(false);
 expect(canDispatchImport(j,now+60000)).toBe(true);
 const active={...j,status:"active",attempt_count:1} as TransferJob;
 expect(canDispatchImport(active,now+899999)).toBe(false);
 expect(canDispatchImport(active,now+900000)).toBe(true);
 expect(canDispatchImport({...active,status:"recoverable_failed"},now)).toBe(true);
 expect(canDispatchImport({...active,status:"recoverable_failed",attempt_count:5},now)).toBe(false);
 expect(canDispatchImport({...active,status:"succeeded"},now+900000)).toBe(false);
 expect(canDispatchImport({...active,kind:"export"},now+900000)).toBe(false);
});

it("rejects a foreign or malformed durable job before redispatch",()=>{
 const j={id:asset,organization_id:org,project_id:project,operation_id:op,kind:"import",status:"queued",attempt_count:0,scheduled_at:"2026-01-01T10:00:00Z",updated_at:"2026-01-01T09:00:00Z"} as TransferJob;
 expect(validQueueJob(j,org,project,asset)).toBe(true);
 expect(validQueueJob(j,project,org,asset)).toBe(false);
 expect(validQueueJob(j,org,project,op)).toBe(false);
 expect(validQueueJob({...j,scheduled_at:"invalid"},org,project)).toBe(false);
 expect(validQueueJob({...j,attempt_count:-1},org,project)).toBe(false);
});

it("creates typed line import intent, rejecting Point inspection or tampered provenance",()=>{
 const fields=[{field_id:"length_map_units",type:"decimal",nullable:false},{field_id:"result_kind",type:"text",nullable:false},...["source_id","source_revision","source_schema_revision"].map(field_id=>({field_id,type:"text",nullable:false}))];
 const reviewData={schema:"openvietgis.vector.import.review.v1",effect:"preview_only",schema_roundtrip_verified:true,target_crs:4326,geometry_family:"LineString",result_kind:"network_route",row_count:1,length_precision_decimals:6,
 field_schema:fields,export_geojson:{type:"FeatureCollection",features:[{type:"Feature",id:"network_route",geometry:{type:"LineString",coordinates:[[1,0],[2,1],[3,2]]},properties:{length_map_units:"12.345679",result_kind:"network_route",source_id:"pin:"+asset,source_revision:"pin:"+sha,source_schema_revision:"pin:"+"b".repeat(64)}}]}};
 const r=parseLineImportReview(reviewData,"network_route")!;
 expect(r.geometryFamily).toBe("LineString");
 expect(etlImportIntent(r,inspection,org,project,"Route",op,sha)).toBeNull();
 const i={...inspection,inspection:{...inspection.inspection,geometry_family:"LineString",fields:fields.map((f,ordinal)=>({...f,source_name:f.field_id,name:f.field_id,ordinal}))}} as ImportInspectionResponse;
 expect(etlImportIntent(r,i,org,project,"Route",op,sha)).toMatchObject({operation_id:op,layer_name:"Route",target_crs:4326});
 expect(parseLineImportReview({...reviewData,field_schema:fields.slice(0,-1)},"network_route")).toBeNull();
 const f=reviewData.export_geojson.features[0];
 for(const coordinates of [[[179,0],[-179,0]],[[1,0],[1,0]],[[1,0,1],[2,1,2]]]){
  expect(parseLineImportReview({...reviewData,export_geojson:{...reviewData.export_geojson,features:[{...f,geometry:{type:"LineString",coordinates}}]}},"network_route")).toBeNull();
 }
 expect(parseLineImportReview(reviewData,"precision_sketch")).toBeNull();
});

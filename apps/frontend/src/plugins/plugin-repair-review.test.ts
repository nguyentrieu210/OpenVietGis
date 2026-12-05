import {describe,expect,it} from "vitest";
import type {PluginV2Runtime} from "@openvietgis/client-sdk";
import {repairDraft,repairRuntimeIdentity} from "./plugin-repair-review";
const layer="10000000-0000-0000-0000-000000000001",source="20000000-0000-0000-0000-000000000001",receipt="30000000-0000-0000-0000-000000000001",op="40000000-0000-0000-0000-000000000001";
const rev="a".repeat(64),schema="b".repeat(64);
const runtime={manifest_id:layer,release_digest:rev,activation_revision:1,lock_digest:schema,grant_revision:"1",catalog_epoch:2,granted:true} as PluginV2Runtime;
const raw=JSON.stringify({operation:"repair_feature",primary:{layer_id:layer,content_revision:rev,schema_revision:schema,feature_ids:["f1"]}});
const output={schema:"openvietgis.repair.review.v1",layer_id:layer,source_id:source,feature_id:"f1",content_revision:rev,schema_revision:schema,crs:4326,
 apply_eligible:true,effect:"preview_only",original_invalid:true,restore_invalid_original_supported:false,
 result:{valid:true,empty:false,type:"POLYGON",repaired:{type:"Polygon",coordinates:[[[0,0],[4,0],[4,4],[0,0]]]}}};
describe("repair review to trusted Core changeset",()=>{
 it("keeps the same operation ID and exact pins; never writes attributes",()=>{
  const d=repairDraft(output,raw,receipt,op,runtime)!;
  expect(d.sourceId).toBe(source);
  expect(d.body).toEqual({operation_id:op,base_content_revision:rev,base_schema_revision:schema,summary:"Geometry Repair · preview receipt "+receipt,operations:[{op_type:"update",feature_id:"f1",geometry:output.result.repaired}]});
  expect(repairDraft(output,raw,receipt,op,runtime)).toEqual(d);
  expect(repairRuntimeIdentity({...runtime,grant_revision:"2"})).not.toBe(d.runtimeIdentity);
 });
 it("rejects stale input, multipart, invalid output, unsupported restoration and ungranted runtime",()=>{
  for(const patch of [{feature_id:"foreign"},{content_revision:"c".repeat(64)},{apply_eligible:false},{crs:3857},{restore_invalid_original_supported:true},{result:{...output.result,type:"MULTIPOLYGON"}},{result:{...output.result,valid:false}}])
   expect(repairDraft({...output,...patch},raw,receipt,op,runtime)).toBeNull();
  expect(repairDraft(output,raw,receipt,op,{...runtime,granted:false})).toBeNull();
  expect(repairDraft(output,raw,receipt,"invalid",runtime)).toBeNull();
 });
 it("rejects unclosed rings, extra dimensions, antimeridian wrap and malformed payload",()=>{
  for(const coordinates of [[[[0,0],[1,0],[1,1],[2,2]]],[[[0,0,1],[1,0],[1,1],[0,0,1]]],[[[-179,0],[179,0],[179,1],[-179,0]]]]){
   expect(repairDraft({...output,result:{...output.result,repaired:{type:"Polygon",coordinates}}},raw,receipt,op,runtime)).toBeNull();
  }
  expect(repairDraft(output,"{",receipt,op,runtime)).toBeNull();
 });
});

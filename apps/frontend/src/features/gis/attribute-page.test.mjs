import test from "node:test";
import assert from "node:assert/strict";
import {verifyAttributePage} from "./attribute-page.ts";

const layer = {id:"layer",source_id:"source",project_id:"project",organization_id:"org",source:{content_revision:"2",schema_revision:"s2"}};
const context = {layer_id:"layer",source_id:"source",project_id:"project",organization_id:"org",content_revision:"2",schema_revision:"s2",
  response_crs:null,geometry_included:false};
const row = fid => ({feature_id:fid,attributes:{title:fid},geometry_state:"present"});
const page = {context,items:[row("a"),row("b")],next_after_feature_id:"b"};
test("an attribute page needs no geometry or CRS transformation",()=>assert.equal(verifyAttributePage(page,layer,2,[]),page));
test("deny mismatched tenant, layer, source, revision or representation",()=>{
  for(const [key,value] of Object.entries({...context,geometry_included:true,response_crs:{code:4326}}))
    assert.throws(()=>verifyAttributePage({...page,context:{...context,[key]:typeof value==="string"?"wrong":value}},layer,2,[]));
});
test("reject replay, duplicate rows, invalid continuation and oversized pages",()=>{
  assert.throws(()=>verifyAttributePage(page,layer,2,["b"]));
  assert.throws(()=>verifyAttributePage({...page,items:[row("b"),row("b")]},layer,2,[]));
  assert.throws(()=>verifyAttributePage({...page,next_after_feature_id:"c"},layer,2,[]));
  assert.throws(()=>verifyAttributePage(page,layer,1,[]));
});
